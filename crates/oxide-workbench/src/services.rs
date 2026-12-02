//! Language Services (D-123), like IntelliJ's status-bar widget for
//! language servers: a `{}` button beside the background tasks indicator,
//! with a dot for how the servers are doing (green ready, amber starting or
//! working, red failed). Clicking it, or Window ▸ Show Language Services,
//! opens a popup listing each server (its name and version, project and
//! state) with a Restart button, for when one gets stuck or exits.

use std::cell::Cell;
use std::rc::Rc;

use oxide_render::{Quad, Rect};
use oxide_ui::kit::taffy::{
    AlignItems, Dimension, FlexDirection, LengthPercentage, LengthPercentageAuto, Style,
};
use oxide_ui::kit::widgets::{Button, Label, Panel, Popup, ui_style};
use oxide_ui::kit::{
    AccessCx, DrawCx, Event, EventCx, OverlayOptions, Placement, Widget, WidgetId, WidgetTree,
};
use oxide_ui::theme;

use crate::analysis::{ServerInfo, ServerState};

const SIZE: f32 = 26.0;
const LIST_W: f32 = 420.0;

fn state_color(state: ServerState) -> oxide_ui::theme::Token {
    match state {
        ServerState::Ready => oxide_ui::theme::SUCCESS,
        ServerState::Starting | ServerState::Working => oxide_ui::theme::WARNING,
        ServerState::Failed => oxide_ui::theme::ERROR,
    }
}

/// The worst state among `servers`: what the button's dot shows.
fn overall(servers: &[ServerInfo]) -> Option<ServerState> {
    let rank = |s: ServerState| match s {
        ServerState::Ready => 0,
        ServerState::Starting | ServerState::Working => 1,
        ServerState::Failed => 2,
    };
    servers.iter().map(|s| s.state).max_by_key(|s| rank(*s))
}

/// The status-bar button.
pub struct ServicesButton {
    state: Option<ServerState>,
    clicked: Rc<Cell<bool>>,
}

impl Widget for ServicesButton {
    fn style(&self) -> Style {
        Style {
            flex_shrink: 0.0,
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::length(SIZE),
                height: Dimension::percent(1.0),
            },
            margin: oxide_ui::kit::taffy::Rect {
                left: LengthPercentageAuto::length(0.0),
                right: LengthPercentageAuto::length(10.0),
                top: LengthPercentageAuto::length(0.0),
                bottom: LengthPercentageAuto::length(0.0),
            },
            ..Default::default()
        }
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let s = cx.scale;
        if cx.is_hovered() {
            let r = Rect::new(b.x, b.y + 2.0, b.w, b.h - 4.0);
            cx.scene
                .quad(Quad::fill(r, oxide_ui::theme::FILL.get()).rounded(4.0));
        }
        let mut style = ui_style(12.0);
        style.family = theme::MONO_FONT.into();
        let line = cx
            .text
            .shape_line("{}", &[], theme::UI_TEXT_SECONDARY.get(), &style, s);
        let x = b.x + (b.w - line.width / s) / 2.0 - 1.0;
        let y = b.y + (b.h - line.height / s) / 2.0;
        cx.text
            .paint_line(cx.scene, &line, ((x * s).round() / s, (y * s).round() / s));
        if let Some(state) = self.state {
            let d = 5.0;
            let dot = Rect::new(b.x + b.w - d - 3.0, b.y + b.h / 2.0 + 1.0, d, d);
            cx.scene
                .quad(Quad::fill(dot, state_color(state).get()).rounded(d / 2.0));
        }
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        match event {
            Event::MouseEntered | Event::MouseExited => {
                cx.set_needs_display();
                true
            }
            Event::MouseDown { .. } => {
                self.clicked.set(true);
                cx.set_needs_display();
                true
            }
            _ => false,
        }
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Button);
        cx.node.set_label("Language Services");
    }

    oxide_ui::impl_as_any!();
}

/// `path` for display: the home folder as `~`.
fn shown(path: &std::path::Path) -> String {
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
    match home.as_deref().and_then(|h| path.strip_prefix(h).ok()) {
        Some(rel) => format!("~/{}", rel.display()),
        None => path.display().to_string(),
    }
}

/// The button, its popup and what they show.
pub struct Services {
    pub button: WidgetId,
    clicked: Rc<Cell<bool>>,
    /// A Restart click: the server's index.
    restart: Rc<Cell<Option<usize>>>,
    /// The open popup and its body.
    popup: Option<(WidgetId, WidgetId)>,
    shown: Vec<ServerInfo>,
}

impl Services {
    /// Add the (hidden) button to the status bar.
    pub fn new(tree: &mut WidgetTree, status_bar: WidgetId) -> Self {
        let clicked = Rc::new(Cell::new(false));
        let button = tree.add_child(
            status_bar,
            ServicesButton {
                state: None,
                clicked: clicked.clone(),
            },
        );
        tree.set_hidden(button, true);
        Self {
            button,
            clicked,
            restart: Rc::default(),
            popup: None,
            shown: Vec::new(),
        }
    }

    pub fn has_servers(&self) -> bool {
        !self.shown.is_empty()
    }

    #[cfg(test)]
    pub fn is_open(&self) -> bool {
        self.popup.is_some()
    }

    /// Open or close the popup on the next `sync` (as a click does).
    pub fn toggle(&self) {
        self.clicked.set(true);
    }

    /// Show `servers`; open or close the popup on a click. Returns a
    /// server to restart, if its Restart button was clicked.
    pub fn sync(&mut self, tree: &mut WidgetTree, servers: Vec<ServerInfo>) -> Option<usize> {
        let dismissed = self.popup.is_some_and(|(p, _)| !tree.is_overlay(p));
        if dismissed {
            self.popup = None;
        }
        if servers != self.shown {
            if servers.is_empty() != self.shown.is_empty() {
                tree.set_hidden(self.button, servers.is_empty());
            }
            let state = overall(&servers);
            if tree
                .get_mut_quiet::<ServicesButton>(self.button)
                .is_some_and(|b| b.state != state)
                && let Some(b) = tree.get_mut::<ServicesButton>(self.button)
            {
                b.state = state;
            }
            self.shown = servers;
            if let Some((_, body)) = self.popup {
                self.fill(tree, body);
            }
        }
        if self.clicked.take() && !dismissed {
            if let Some((p, _)) = self.popup.take() {
                tree.close_overlay(p);
            } else if !self.shown.is_empty() {
                self.open(tree);
            }
        }
        self.restart.take()
    }

    fn open(&mut self, tree: &mut WidgetTree) {
        let at = tree.frame(self.button);
        // Right-aligned with the button.
        let anchor = Rect::new(at.x + at.w - LIST_W, at.y, LIST_W, 0.0);
        let popup = tree.show_overlay(
            Popup { padding: 6.0 },
            anchor,
            OverlayOptions {
                placement: Placement::Above,
                gap: 4.0,
                takes_keys_first: false,
                dismiss_on_outside_click: true,
                window: Default::default(),
            },
        );
        let body = tree.add_child(
            popup,
            Panel::new(Style {
                flex_direction: FlexDirection::Column,
                size: oxide_ui::kit::taffy::Size {
                    width: Dimension::length(LIST_W),
                    height: Dimension::auto(),
                },
                ..Default::default()
            }),
        );
        self.fill(tree, body);
        self.popup = Some((popup, body));
    }

    /// (Re)build the popup's rows.
    fn fill(&mut self, tree: &mut WidgetTree, body: WidgetId) {
        for c in tree.children(body).to_vec() {
            tree.remove(c);
        }
        let pad = |v: f32| LengthPercentage::length(v);
        tree.add_child(
            body,
            Label::new("Language Services")
                .size(12.0)
                .color(theme::UI_TEXT_SECONDARY)
                .with_style(Style {
                    margin: oxide_ui::kit::taffy::Rect {
                        left: LengthPercentageAuto::length(10.0),
                        right: LengthPercentageAuto::length(10.0),
                        top: LengthPercentageAuto::length(4.0),
                        bottom: LengthPercentageAuto::length(2.0),
                    },
                    ..Default::default()
                }),
        );
        for (i, s) in self.shown.iter().enumerate() {
            let row = tree.add_child(
                body,
                Panel::new(Style {
                    flex_direction: FlexDirection::Row,
                    align_items: AlignItems::CENTER,
                    padding: oxide_ui::kit::taffy::Rect {
                        left: pad(10.0),
                        right: pad(10.0),
                        top: pad(6.0),
                        bottom: pad(6.0),
                    },
                    ..Default::default()
                }),
            );
            let text = tree.add_child(
                row,
                Panel::new(Style {
                    flex_direction: FlexDirection::Column,
                    flex_grow: 1.0,
                    flex_shrink: 1.0,
                    min_size: oxide_ui::kit::taffy::Size {
                        width: LengthPercentageAuto::length(0.0),
                        height: LengthPercentageAuto::auto(),
                    },
                    ..Default::default()
                }),
            );
            tree.add_child(text, Label::new(s.name.clone()).color(theme::UI_TEXT));
            tree.add_child(
                text,
                Label::new(format!("●  {}", s.detail))
                    .size(12.0)
                    .color(state_color(s.state)),
            );
            tree.add_child(
                text,
                Label::new(shown(&s.root))
                    .size(11.5)
                    .color(theme::UI_TEXT_SECONDARY),
            );
            let restart = self.restart.clone();
            tree.add_child(
                row,
                Button::new("Restart").on_click(move |_| restart.set(Some(i))),
            );
        }
        tree.set_needs_layout();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn server(state: ServerState) -> ServerInfo {
        ServerInfo {
            name: "server".into(),
            root: "/p".into(),
            state,
            detail: "Ready".into(),
        }
    }

    #[test]
    fn the_dot_shows_the_worst_state_and_the_popup_restarts() {
        let mut tree = WidgetTree::new();
        let bar = tree.add(Panel::new(Style::default()));
        tree.set_root(bar);
        let mut sv = Services::new(&mut tree, bar);
        let mut text = oxide_render::TextSystem::new();
        tree.layout((1200.0, 800.0), 1.0, &mut text);
        assert!(tree.is_hidden(sv.button));
        sv.sync(
            &mut tree,
            vec![server(ServerState::Ready), server(ServerState::Failed)],
        );
        assert!(!tree.is_hidden(sv.button));
        let state = |tree: &mut WidgetTree, sv: &Services| {
            tree.get_mut_quiet::<ServicesButton>(sv.button)
                .unwrap()
                .state
        };
        assert_eq!(state(&mut tree, &sv), Some(ServerState::Failed));
        sv.toggle();
        sv.sync(&mut tree, vec![server(ServerState::Ready)]);
        assert!(sv.is_open());
        assert_eq!(state(&mut tree, &sv), Some(ServerState::Ready));
        // Restart is reported once.
        sv.restart.set(Some(0));
        assert_eq!(
            sv.sync(&mut tree, vec![server(ServerState::Ready)]),
            Some(0)
        );
        assert_eq!(sv.sync(&mut tree, vec![server(ServerState::Ready)]), None);
        sv.toggle();
        sv.sync(&mut tree, vec![server(ServerState::Ready)]);
        assert!(!sv.is_open());
    }
}
