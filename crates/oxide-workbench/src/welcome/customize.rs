//! The welcome screen's Customize pane (S21), IntelliJ's: the settings a
//! new install wants first, without opening a project. Color theme (and
//! Sync with OS), Accessibility (Zoom IDE, red-green colours, contrast
//! scrollbars, screen readers), Keymap, then Import Settings… and All
//! settings…. Each change is saved to the global settings at once (open
//! projects' windows read them again) and the theme is applied here.

use std::cell::RefCell;
use std::rc::Rc;

use oxide_ui::kit::taffy::{
    AlignItems, Dimension, FlexDirection, LengthPercentage, Rect, Size, Style,
};
use oxide_ui::kit::widgets::{Label, Link, Panel, PopUpButton, Toggle};
use oxide_ui::kit::{Action, WidgetId, WidgetTree};
use oxide_ui::theme;
use serde_json::Value;

use crate::settings::{Scope, Settings};

/// Opens the Settings window from the welcome screen (S21).
pub const ALL_SETTINGS: Action = Action::new("welcome.allSettings");

#[derive(Clone, Debug, PartialEq)]
enum Req {
    Theme(usize),
    SyncOs(bool),
    Zoom(usize),
    RedGreen(bool),
    Contrast(bool),
    ScreenReaders(bool),
    Keymap(usize),
}

pub struct Customize {
    pub pane: WidgetId,
    reqs: Rc<RefCell<Vec<Req>>>,
    themes: Vec<String>,
    keymaps: Vec<String>,
}

fn px(v: f32) -> LengthPercentage {
    LengthPercentage::length(v)
}

fn column(gap: f32) -> Style {
    Style {
        flex_direction: FlexDirection::Column,
        gap: Size {
            width: px(0.0),
            height: px(gap),
        },
        ..Default::default()
    }
}

fn row() -> Style {
    Style {
        flex_direction: FlexDirection::Row,
        align_items: AlignItems::CENTER,
        gap: Size {
            width: px(10.0),
            height: px(0.0),
        },
        ..Default::default()
    }
}

fn heading(tree: &mut WidgetTree, parent: WidgetId, text: &str) {
    tree.add_child(parent, Label::new(text).bold().size(14.0));
}

impl Customize {
    /// Build the pane in `parent` (hidden until its tab is chosen) from
    /// `s`, the global settings.
    pub fn build(tree: &mut WidgetTree, parent: WidgetId, s: &Settings) -> Self {
        let pane = tree.add_child(
            parent,
            Panel::new(Style {
                padding: Rect {
                    left: px(4.0),
                    right: px(4.0),
                    top: px(8.0),
                    bottom: px(8.0),
                },
                size: Size {
                    width: Dimension::percent(1.0),
                    height: Dimension::auto(),
                },
                ..column(18.0)
            }),
        );
        let reqs: Rc<RefCell<Vec<Req>>> = Rc::default();
        let push = |r: &Rc<RefCell<Vec<Req>>>| {
            let r = r.clone();
            move |req: Req| r.borrow_mut().push(req)
        };
        // Color theme.
        let themes: Vec<String> = crate::themes::names(None)
            .into_iter()
            .map(|(v, _)| v)
            .collect();
        let group = tree.add_child(pane, Panel::new(column(8.0)));
        heading(tree, group, "Color theme");
        let line = tree.add_child(group, Panel::new(row()));
        let at = themes
            .iter()
            .position(|t| *t == s.text("appearance.theme"))
            .unwrap_or(0);
        let p = push(&reqs);
        tree.add_child(
            line,
            PopUpButton::new(themes.clone(), at).on_change(move |_, i| p(Req::Theme(i))),
        );
        let p = push(&reqs);
        tree.add_child(
            line,
            Toggle::new("Sync with OS", s.bool("appearance.sync_os"))
                .on_change(move |_, v| p(Req::SyncOs(v))),
        );
        // Accessibility.
        let group = tree.add_child(pane, Panel::new(column(8.0)));
        heading(tree, group, "Accessibility");
        let line = tree.add_child(group, Panel::new(row()));
        tree.add_child(line, Label::new("Zoom IDE:").color(theme::UI_TEXT_LABEL));
        let zooms: Vec<String> = crate::settings::ZOOMS
            .iter()
            .map(|(_, l)| l.to_string())
            .collect();
        let at = crate::settings::ZOOMS
            .iter()
            .position(|(v, _)| *v == s.text("appearance.zoom"))
            .unwrap_or(0);
        let p = push(&reqs);
        tree.add_child(
            line,
            PopUpButton::new(zooms, at).on_change(move |_, i| p(Req::Zoom(i))),
        );
        for (title, key, req) in [
            (
                "Adjust colors for red-green vision deficiency",
                crate::settings::RED_GREEN,
                Req::RedGreen as fn(bool) -> Req,
            ),
            (
                "Use contrast scrollbars",
                crate::settings::CONTRAST_SCROLLBARS,
                Req::Contrast,
            ),
            (
                "Support screen readers",
                crate::sounds::SCREEN_READERS,
                Req::ScreenReaders,
            ),
        ] {
            let p = push(&reqs);
            tree.add_child(
                group,
                Toggle::new(title, s.bool(key)).on_change(move |_, v| p(req(v))),
            );
        }
        // Keymap.
        let group = tree.add_child(pane, Panel::new(column(8.0)));
        heading(tree, group, "Keymap");
        let keymaps = crate::keymap_page::preset_names(None);
        let at = keymaps
            .iter()
            .position(|(id, _)| *id == s.text(crate::keymap_page::PRESET_SETTING))
            .unwrap_or(0);
        let p = push(&reqs);
        let line = tree.add_child(group, Panel::new(row()));
        tree.add_child(
            line,
            PopUpButton::new(keymaps.iter().map(|(_, n)| n.clone()).collect(), at)
                .on_change(move |_, i| p(Req::Keymap(i))),
        );
        // Then the rest.
        let line = tree.add_child(pane, Panel::new(row()));
        tree.add_child(
            line,
            Link::new("Import Settings…")
                .on_click(|cx| cx.dispatch_action(crate::workbench_actions::IMPORT_SETTINGS)),
        );
        tree.add_child(
            line,
            Link::new("All settings…").on_click(|cx| cx.dispatch_action(ALL_SETTINGS)),
        );
        tree.set_hidden(pane, true);
        Self {
            pane,
            reqs,
            themes,
            keymaps: keymaps.into_iter().map(|(id, _)| id).collect(),
        }
    }

    /// Apply what was changed to `s`: whether anything was (then saved by
    /// the caller, and the theme applied).
    pub fn sync(&mut self, s: &mut Settings) -> bool {
        let reqs: Vec<Req> = self.reqs.borrow_mut().drain(..).collect();
        let mut changed = false;
        for r in reqs {
            let (key, v): (&str, Value) = match r {
                Req::Theme(i) => match self.themes.get(i) {
                    Some(t) => ("appearance.theme", t.clone().into()),
                    None => continue,
                },
                Req::SyncOs(on) => ("appearance.sync_os", on.into()),
                Req::Zoom(i) => match crate::settings::ZOOMS.get(i) {
                    Some((v, _)) => ("appearance.zoom", (*v).into()),
                    None => continue,
                },
                Req::RedGreen(on) => (crate::settings::RED_GREEN, on.into()),
                Req::Contrast(on) => (crate::settings::CONTRAST_SCROLLBARS, on.into()),
                Req::ScreenReaders(on) => (crate::sounds::SCREEN_READERS, on.into()),
                Req::Keymap(i) => match self.keymaps.get(i) {
                    Some(id) => (crate::keymap_page::PRESET_SETTING, id.clone().into()),
                    None => continue,
                },
            };
            changed |= s.set(key, Some(v), Scope::Global);
        }
        changed
    }

    #[cfg(test)]
    fn push_for_tests(&self, r: Req) {
        self.reqs.borrow_mut().push(r);
    }
}

/// The theme the settings name, adjusted as they say, made current.
pub fn apply_theme(s: &Settings) {
    let name = match theme::system_dark().filter(|_| s.bool("appearance.sync_os")) {
        Some(true) => s.text("appearance.theme_dark"),
        Some(false) => s.text("appearance.theme_light"),
        None => s.text("appearance.theme"),
    };
    theme::set_current(theme::adjusted(
        crate::themes::find(&name),
        s.bool(crate::settings::RED_GREEN),
        s.bool(crate::settings::CONTRAST_SCROLLBARS),
    ));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_go_to_the_settings() {
        let mut tree = WidgetTree::new();
        let root = tree.add(Panel::new(Style::default()));
        tree.set_root(root);
        let mut s = Settings::new(crate::settings::platform());
        let mut c = Customize::build(&mut tree, root, &s);
        assert!(tree.is_hidden(c.pane));
        let hc = c.themes.iter().position(|t| t == "High Contrast").unwrap();
        c.push_for_tests(Req::Theme(hc));
        c.push_for_tests(Req::RedGreen(true));
        c.push_for_tests(Req::Zoom(0));
        assert!(c.sync(&mut s));
        assert_eq!(s.text("appearance.theme"), "High Contrast");
        assert!(s.bool(crate::settings::RED_GREEN));
        assert_eq!(s.text("appearance.zoom"), crate::settings::ZOOMS[0].0);
        assert!(!c.sync(&mut s), "nothing more");
    }
}
