//! A modal dialog (D-126): a window-sized overlay (`Placement::Fill`) that
//! dims everything behind it and centres a box with a title, a message
//! and a row of buttons. While it's shown nothing else gets input:
//! clicks outside the box land on the scrim, and every action is
//! swallowed except the dialog's own (Enter presses the focused button,
//! Escape picks the cancel button, Tab and ⇧Tab move between buttons).
//!
//! The choice lands in a shared cell; the owner closes the dialog with
//! `WidgetTree::close_overlay`.

use std::cell::Cell;
use std::rc::Rc;

use oxide_render::Quad;
use taffy::{
    AlignItems, FlexDirection, FlexWrap, JustifyContent, LengthPercentage, LengthPercentageAuto,
    Style,
};

use crate::kit::widgets::{Button, IconBadge, Label, Panel, Popup, Toggle};
use crate::kit::{
    AccessCx, Action, DrawCx, Event, EventCx, OverlayOptions, Placement, Widget, WidgetId,
    WidgetTree, actions,
};
use crate::theme;

/// The widest a dialog's title and message run before they wrap.
const TEXT_WIDTH: f32 = 560.0;

/// Between an option and the buttons it's beside.
const OPTION_GAP: f32 = 24.0;

pub struct Dialog {
    choice: Rc<Cell<Option<usize>>>,
    buttons: Vec<WidgetId>,
    /// The buttons' row, and the option beside them ([`Dialog::option`]).
    row: Option<WidgetId>,
    option: Option<WidgetId>,
    /// The content's widgets Tab stops at ([`Dialog::set_stops`]).
    stops: Vec<WidgetId>,
    cancel: usize,
    /// Enter from anywhere in it presses this button (a form's OK; D-319),
    /// while it's enabled.
    default: usize,
    default_enabled: bool,
    title: String,
}

/// A dialog's opening: what it's about at a glance, its title, and a line
/// that says it in full.
pub struct DialogHeader<'a> {
    pub icon: &'a oxide_render::Icon,
    pub color: theme::Paint,
    pub title: &'a str,
    pub about: &'a str,
}

/// What goes between a dialog's message and its buttons (a form).
pub type DialogContent<'a> = Box<dyn FnOnce(&mut WidgetTree, WidgetId) + 'a>;

impl Dialog {
    /// Show a dialog: `title`, the `message` lines, and `buttons` left to
    /// right. A title or a line too long for the dialog wraps. `default` is
    /// focused (Enter presses it); Escape picks
    /// `cancel`. Returns the overlay and the cell the choice lands in.
    pub fn show(
        tree: &mut WidgetTree,
        title: &str,
        message: &[&str],
        buttons: &[&str],
        default: usize,
        cancel: usize,
    ) -> (WidgetId, Rc<Cell<Option<usize>>>) {
        Self::show_with(tree, title, message, None, buttons, default, cancel)
    }

    /// [`show`](Self::show) with `content` (a form) under the message;
    /// the focus is the default button's unless `content` takes it. Enter
    /// in the form presses the default button while it's enabled (D-319).
    pub fn show_with(
        tree: &mut WidgetTree,
        title: &str,
        message: &[&str],
        content: Option<DialogContent>,
        buttons: &[&str],
        default: usize,
        cancel: usize,
    ) -> (WidgetId, Rc<Cell<Option<usize>>>) {
        let opening = |tree: &mut WidgetTree, body: WidgetId| {
            tree.add_child(
                body,
                Label::new(title)
                    .size(14.0)
                    .color(theme::UI_TEXT)
                    .with_style(Style {
                        margin: taffy::Rect {
                            left: LengthPercentageAuto::length(0.0),
                            right: LengthPercentageAuto::length(0.0),
                            top: LengthPercentageAuto::length(0.0),
                            bottom: LengthPercentageAuto::length(10.0),
                        },
                        ..Default::default()
                    })
                    .wrap(TEXT_WIDTH),
            );
            for line in message {
                tree.add_child(
                    body,
                    Label::new(*line)
                        .color(theme::UI_TEXT_SECONDARY)
                        .wrap(TEXT_WIDTH),
                );
            }
        };
        Self::build(tree, title, opening, content, buttons, default, cancel)
    }

    /// [`show_with`](Self::show_with), opened by a [`DialogHeader`]: for a
    /// dialog that's a place to work in, not a question.
    pub fn show_headed(
        tree: &mut WidgetTree,
        header: DialogHeader,
        content: DialogContent,
        buttons: &[&str],
        default: usize,
        cancel: usize,
    ) -> (WidgetId, Rc<Cell<Option<usize>>>) {
        let opening = |tree: &mut WidgetTree, body: WidgetId| {
            let px = LengthPercentage::length;
            let row = tree.add_child(
                body,
                Panel::new(Style {
                    align_items: AlignItems::CENTER,
                    gap: taffy::Size {
                        width: px(12.0),
                        height: px(0.0),
                    },
                    padding: taffy::Rect {
                        left: px(0.0),
                        right: px(0.0),
                        top: px(0.0),
                        bottom: px(16.0),
                    },
                    ..Default::default()
                }),
            );
            tree.add_child(row, IconBadge::new(header.icon, header.color));
            let words = tree.add_child(
                row,
                Panel::new(Style {
                    flex_direction: FlexDirection::Column,
                    flex_shrink: 1.0,
                    gap: taffy::Size {
                        width: px(0.0),
                        height: px(3.0),
                    },
                    ..Default::default()
                }),
            );
            let title = Label::new(header.title).size(15.0).bold();
            tree.add_child(words, title.color(theme::UI_TEXT).wrap(TEXT_WIDTH));
            if !header.about.is_empty() {
                let about = Label::new(header.about).size(12.0);
                tree.add_child(
                    words,
                    about.color(theme::UI_TEXT_SECONDARY).wrap(TEXT_WIDTH),
                );
            }
        };
        let content = Some(content);
        let title = header.title;
        Self::build(tree, title, opening, content, buttons, default, cancel)
    }

    fn build(
        tree: &mut WidgetTree,
        title: &str,
        opening: impl FnOnce(&mut WidgetTree, WidgetId),
        content: Option<DialogContent>,
        buttons: &[&str],
        default: usize,
        cancel: usize,
    ) -> (WidgetId, Rc<Cell<Option<usize>>>) {
        let choice: Rc<Cell<Option<usize>>> = Rc::default();
        let overlay = tree.show_overlay(
            Dialog {
                choice: choice.clone(),
                buttons: Vec::new(),
                row: None,
                option: None,
                stops: Vec::new(),
                cancel,
                default,
                default_enabled: true,
                title: crate::i18n::tr(title).into_owned(),
            },
            oxide_render::Rect::default(),
            OverlayOptions {
                placement: Placement::Fill,
                gap: 0.0,
                takes_keys_first: false,
                dismiss_on_outside_click: false,
                window: Default::default(),
            },
        );
        let pad = LengthPercentage::length;
        let body = tree.add_child(overlay, Popup { padding: 20.0 });
        opening(tree, body);
        let focused_before = tree.focused();
        if let Some(c) = content {
            c(tree, body);
        }
        let took_focus = tree.focused() != focused_before;
        let row = tree.add_child(
            body,
            Panel::new(Style {
                flex_direction: FlexDirection::Row,
                flex_wrap: FlexWrap::Wrap,
                justify_content: JustifyContent::FLEX_END,
                gap: taffy::Size {
                    width: pad(0.0),
                    height: pad(10.0),
                },
                padding: taffy::Rect {
                    left: pad(0.0),
                    right: pad(0.0),
                    top: pad(18.0),
                    bottom: pad(0.0),
                },
                ..Default::default()
            }),
        );
        let together = tree.add_child(
            row,
            Panel::new(Style {
                flex_direction: FlexDirection::Row,
                gap: taffy::Size {
                    width: pad(8.0),
                    height: pad(0.0),
                },
                ..Default::default()
            }),
        );
        let mut ids = Vec::new();
        for (i, title) in buttons.iter().enumerate() {
            let c = choice.clone();
            let mut b = Button::new(*title).on_click(move |_| c.set(Some(i)));
            if i == default {
                b = b.default_button();
            }
            ids.push(tree.add_child(together, b));
        }
        if let Some(d) = tree.get_mut_quiet::<Dialog>(overlay) {
            d.buttons = ids.clone();
            d.row = Some(row);
        }
        if !took_focus {
            tree.set_focus(ids.get(default).copied());
        }
        (overlay, choice)
    }

    /// Add a checkbox about the question itself ("Don't ask again") to the
    /// dialog shown as `overlay`: on its buttons' line, at the left, as
    /// IntelliJ's. Returns whether it's ticked. An option about what the
    /// button does belongs in the content instead. Keep the title short: the
    /// buttons go under it where they don't both fit.
    pub fn option(tree: &mut WidgetTree, overlay: WidgetId, title: &str) -> Rc<Cell<bool>> {
        let ticked: Rc<Cell<bool>> = Rc::default();
        let Some(row) = tree.get_mut_quiet::<Dialog>(overlay).and_then(|d| d.row) else {
            return ticked;
        };
        // Takes the room the buttons leave. Where they don't both fit (a
        // narrow window), the buttons go under it together.
        let slot = tree.add(Panel::new(Style {
            flex_grow: 1.0,
            align_items: AlignItems::CENTER,
            margin: taffy::Rect {
                left: LengthPercentageAuto::length(0.0),
                right: LengthPercentageAuto::length(OPTION_GAP),
                top: LengthPercentageAuto::length(0.0),
                bottom: LengthPercentageAuto::length(0.0),
            },
            ..Default::default()
        }));
        tree.insert_at(row, 0, slot);
        let t = ticked.clone();
        let toggle = tree.add_child(
            slot,
            Toggle::new(title, false).on_change(move |_, on| t.set(on)),
        );
        if let Some(d) = tree.get_mut_quiet::<Dialog>(overlay) {
            d.option = Some(toggle);
        }
        ticked
    }

    /// Enable or disable the default button of the dialog shown as
    /// `overlay` (a form's OK while its input is invalid).
    pub fn set_default_enabled(tree: &mut WidgetTree, overlay: WidgetId, on: bool) {
        let Some(d) = tree.get_mut_quiet::<Dialog>(overlay) else {
            return;
        };
        d.default_enabled = on;
        let Some(&b) = d.buttons.get(d.default) else {
            return;
        };
        if tree.get_mut::<Button>(b).is_some_and(|b| b.set_enabled(on)) {
            let f = tree.frame(b);
            tree.invalidate(f);
        }
    }

    /// Draw the default button of the dialog shown as `overlay` as any
    /// other: where the default is the way out (Cancel, Don't Pair), which
    /// Enter presses but blue shouldn't recommend.
    pub fn plain_default(tree: &mut WidgetTree, overlay: WidgetId) {
        let Some(&b) = tree
            .get_mut_quiet::<Dialog>(overlay)
            .and_then(|d| d.buttons.get(d.default).copied())
            .as_ref()
        else {
            return;
        };
        if let Some(b) = tree.get_mut::<Button>(b) {
            b.set_default(false);
        }
    }

    /// Button `i` of the dialog shown as `overlay` (to enable it as a
    /// form's input becomes valid).
    pub fn button(tree: &mut WidgetTree, overlay: WidgetId, i: usize) -> Option<WidgetId> {
        tree.get_mut_quiet::<Dialog>(overlay)
            .and_then(|d| d.buttons.get(i).copied())
    }

    /// The widgets in the content of the dialog shown as `overlay` that Tab
    /// goes through before its buttons (a list, a text to scroll).
    pub fn set_stops(tree: &mut WidgetTree, overlay: WidgetId, stops: Vec<WidgetId>) {
        if let Some(d) = tree.get_mut_quiet::<Dialog>(overlay) {
            d.stops = stops;
        }
    }

    /// Move the focus to the next (or previous) of the content's stops, the
    /// option and the buttons, wrapping.
    fn cycle(&self, cx: &mut EventCx, forward: bool) {
        let stops: Vec<WidgetId> = self
            .stops
            .iter()
            .chain(&self.option)
            .chain(&self.buttons)
            .copied()
            .collect();
        let n = stops.len();
        if n == 0 {
            return;
        }
        let at = cx
            .focused_widget()
            .and_then(|f| stops.iter().position(|b| *b == f))
            .unwrap_or(0);
        let next = if forward {
            (at + 1) % n
        } else {
            (at + n - 1) % n
        };
        cx.focus(stops[next]);
    }
}

impl Widget for Dialog {
    fn style(&self) -> Style {
        Style {
            flex_direction: FlexDirection::Column,
            justify_content: JustifyContent::CENTER,
            align_items: AlignItems::CENTER,
            ..Default::default()
        }
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        cx.scene.quad(Quad::fill(b, theme::SCRIM.get()));
    }

    /// Clicks and scrolls outside the box stop here.
    fn event(&mut self, _cx: &mut EventCx, event: &Event) -> bool {
        !matches!(event, Event::MouseEntered | Event::MouseExited)
    }

    fn perform(&mut self, cx: &mut EventCx, action: &Action) -> bool {
        if *action == actions::CANCEL {
            self.choice.set(Some(self.cancel));
        } else if *action == actions::INSERT_NEWLINE {
            // From a form's field: the default button, if it's enabled.
            if self.default_enabled {
                self.choice.set(Some(self.default));
            }
        } else if *action == actions::INSERT_TAB {
            self.cycle(cx, true);
        } else if *action == actions::INSERT_BACKTAB {
            self.cycle(cx, false);
        }
        // Modal: nothing behind it acts while it's up.
        true
    }

    fn validate(&self, action: &Action) -> bool {
        [
            actions::CANCEL,
            actions::INSERT_TAB,
            actions::INSERT_BACKTAB,
        ]
        .contains(action)
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Dialog);
        cx.node.set_modal();
        cx.node.set_label(self.title.as_str());
    }

    crate::impl_as_any!();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buttons_escape_and_tab_and_nothing_gets_past() {
        let mut tree = WidgetTree::new();
        let root = tree.add(crate::kit::widgets::TextField::new("behind"));
        tree.set_root(root);
        let mut text = oxide_render::TextSystem::new();
        tree.layout((800.0, 600.0), 1.0, &mut text);
        let (overlay, choice) = Dialog::show(
            &mut tree,
            "Conflict",
            &["Something changed."],
            &["Load", "Keep"],
            1,
            1,
        );
        tree.layout((800.0, 600.0), 1.0, &mut text);
        assert_eq!(tree.frame(overlay).w, 800.0, "fills the window");
        // Enter presses the focused (default) button.
        tree.perform_action(&actions::INSERT_NEWLINE);
        assert_eq!(choice.take(), Some(1));
        // Tab moves to the other button; Enter presses it.
        tree.perform_action(&actions::INSERT_TAB);
        tree.perform_action(&actions::INSERT_NEWLINE);
        assert_eq!(choice.take(), Some(0));
        tree.perform_action(&actions::CANCEL);
        assert_eq!(choice.take(), Some(1));
        // Anything else is swallowed: it never reaches what's behind.
        assert!(tree.perform_action(&actions::SELECT_ALL).is_some());
        // A click outside the box lands on the scrim.
        assert_eq!(tree.hit_test((5.0, 5.0)), Some(overlay));
    }

    /// A default that's the way out: not blue, and Enter still presses it.
    #[test]
    fn a_plain_default_is_still_the_default() {
        let mut tree = WidgetTree::new();
        let root = tree.add(Panel::new(Style::default()));
        tree.set_root(root);
        let (overlay, choice) =
            Dialog::show(&mut tree, "Pair?", &[], &["Pair", "Don't Pair"], 1, 1);
        Dialog::plain_default(&mut tree, overlay);
        let b = Dialog::button(&mut tree, overlay, 1);
        assert_eq!(tree.focused(), b);
        tree.perform_action(&actions::INSERT_NEWLINE);
        assert_eq!(choice.take(), Some(1));
    }

    /// "Don't ask again" is on the buttons' line, at the left, clear of
    /// them; the buttons go under it where they don't both fit, and the box
    /// stays in the window. A click ticks it, and Tab reaches it.
    #[test]
    fn an_option_sits_beside_the_buttons() {
        for (window, title, beside) in [
            (800.0, "Don't ask again", true),
            (420.0, "Don't ask again", true),
            (
                420.0,
                "Remember the answer and don't ask about it again",
                false,
            ),
        ] {
            let mut tree = WidgetTree::new();
            let root = tree.add(Panel::new(Style::default()));
            tree.set_root(root);
            let (overlay, choice) = Dialog::show(
                &mut tree,
                "Add File to Git",
                &["Do you want to add src/main.rs to Git?"],
                &["Add", "Cancel"],
                0,
                1,
            );
            let ticked = Dialog::option(&mut tree, overlay, title);
            let mut text = oxide_render::TextSystem::new();
            tree.layout((window, 600.0), 1.0, &mut text);
            let body = tree.frame(tree.children(overlay)[0]);
            let toggle = tree
                .get_mut_quiet::<Dialog>(overlay)
                .and_then(|d| d.option)
                .unwrap();
            let t = tree.frame(toggle);
            let add = Dialog::button(&mut tree, overlay, 0).unwrap();
            let cancel = Dialog::button(&mut tree, overlay, 1).unwrap();
            let (a, c) = (tree.frame(add), tree.frame(cancel));
            assert!(body.x >= 0.0 && body.x + body.w <= window, "{body:?}");
            assert_eq!(t.x, body.x + 20.0, "at the left");
            assert!((c.x + c.w - (body.x + body.w - 20.0)).abs() <= 1.0, "{c:?}");
            let middle = |r: oxide_render::Rect| r.y + r.h / 2.0;
            if beside {
                assert!(t.x + t.w <= a.x - OPTION_GAP, "{t:?} clear of {a:?}");
                assert!((middle(t) - middle(a)).abs() <= 1.0, "{t:?}, {a:?}");
            } else {
                assert!(a.y >= t.y + t.h, "{a:?} under {t:?}");
            }
            assert_eq!(a.y, c.y);
            assert_eq!(a.h, c.h);
            // The focus stays the default button's; Tab goes round all three.
            assert_eq!(tree.focused(), Some(add));
            tree.perform_action(&actions::INSERT_BACKTAB);
            assert_eq!(tree.focused(), Some(toggle));
            assert!(!ticked.get());
            tree.perform_action(&actions::INSERT_TAB);
            assert_eq!(tree.focused(), Some(add));
            // A click on it ticks it, and answers nothing.
            let at = (t.x + 5.0, t.y + t.h / 2.0);
            assert_eq!(tree.hit_test(at), Some(toggle));
            tree.mouse_down(at, crate::kit::MouseButton::Left, 1);
            tree.mouse_up(at, crate::kit::MouseButton::Left);
            assert!(ticked.get());
            assert_eq!(choice.take(), None);
            // Enter with the option focused still answers.
            tree.set_focus(Some(toggle));
            tree.perform_action(&actions::INSERT_NEWLINE);
            assert_eq!(choice.take(), Some(0));
        }
    }

    /// Every widget under `id` with its frame.
    fn under(tree: &WidgetTree, id: WidgetId) -> Vec<WidgetId> {
        let mut out = vec![id];
        let mut i = 0;
        while i < out.len() {
            out.extend(tree.children(out[i]).iter().copied());
            i += 1;
        }
        out
    }

    /// A long title, message, path and option stay in the box (they wrap),
    /// and the box in the window; a short message stays one line.
    #[test]
    fn long_text_wraps_in_the_box() {
        let path = "a/very/long/folder/".repeat(12) + &"name".repeat(60);
        for window in [900.0, 420.0] {
            let mut tree = WidgetTree::new();
            let root = tree.add(Panel::new(Style::default()));
            tree.set_root(root);
            let long = path.clone();
            let (overlay, _) = Dialog::show_with(
                &mut tree,
                &format!("Add {path}"),
                &["Short.", &format!("Do you want to add {path} to Git?")],
                Some(Box::new(move |tree: &mut WidgetTree, body: WidgetId| {
                    tree.add_child(body, crate::kit::widgets::Toggle::new(long, false));
                })),
                &["Add", "Cancel"],
                0,
                1,
            );
            let mut text = oxide_render::TextSystem::new();
            tree.layout((window, 900.0), 1.0, &mut text);
            let body = tree.children(overlay)[0];
            let b = tree.frame(body);
            assert!(b.x >= 0.0 && b.x + b.w <= window, "{b:?} in {window}");
            for id in under(&tree, body).into_iter().skip(1) {
                let f = tree.frame(id);
                assert!(
                    f.x >= b.x + 19.0 && f.x + f.w <= b.x + b.w - 19.0,
                    "{f:?} in {b:?}"
                );
            }
            let kids = tree.children(body).to_vec();
            let h = |i: usize| tree.frame(kids[i]).h;
            assert!(h(1) < 20.0, "one line: {}", h(1));
            assert!(h(0) > 40.0 && h(2) > 40.0 && h(3) > 40.0, "wrapped");
            // What follows starts under the whole of it.
            for w in kids.windows(2) {
                let (a, b) = (tree.frame(w[0]), tree.frame(w[1]));
                assert!(b.y >= a.y + a.h - 1.0, "{a:?} then {b:?}");
            }
        }
    }

    /// A form of a fixed width (`kit::view`): its wrapping labels stay in
    /// it, in a column and beside a caption in a row, and what's under them
    /// moves down.
    #[test]
    fn a_forms_labels_wrap_in_its_width() {
        use crate::kit::view::{Component, View, ViewCx, ViewExt, hosting, label, toggle};
        #[derive(Clone, PartialEq)]
        struct Form(String);
        impl Component for Form {
            fn body(&self, cx: &mut ViewCx) -> impl View {
                let on = cx.state(|| false);
                crate::vstack![
                    label(self.0.clone()).size(12.0).wrap(),
                    crate::hstack![
                        label("From:").frame(Some(44.0), None),
                        label(self.0.clone()).wrap().frame(Some(350.0), None)
                    ],
                    toggle(self.0.clone(), on),
                    label("under"),
                ]
                .padding(4.0)
                .frame(Some(420.0), None)
            }
        }
        let path = "services/a_long_folder_name/".repeat(8);
        let mut tree = WidgetTree::new();
        let root = tree.add(Panel::new(Style::default()));
        tree.set_root(root);
        let (overlay, _) = Dialog::show_with(
            &mut tree,
            "Add File to Git",
            &[],
            Some(Box::new(move |tree: &mut WidgetTree, body: WidgetId| {
                hosting(
                    tree,
                    body,
                    Form(format!("Do you want to add {path} to Git?")),
                );
            })),
            &["Add", "Cancel"],
            0,
            1,
        );
        let mut text = oxide_render::TextSystem::new();
        tree.layout((1100.0, 700.0), 1.0, &mut text);
        let b = tree.frame(tree.children(overlay)[0]);
        assert_eq!(b.w, 460.0);
        let mut bottom = 0.0f32;
        for id in under(&tree, overlay).into_iter().skip(1) {
            let f = tree.frame(id);
            assert!(f.x >= b.x && f.x + f.w <= b.x + b.w, "{f:?} in {b:?}");
            let shown = tree
                .get_mut_quiet::<Label>(id)
                .map(|l| l.text().to_string());
            match shown.as_deref() {
                Some("under") => assert!(f.y >= bottom, "{f:?} under {bottom}"),
                Some(t) if t.starts_with("Do you") => {
                    assert!(f.h > 40.0, "{f:?}");
                    bottom = f.y + f.h;
                }
                _ => {}
            }
        }
        assert!(bottom > 0.0);
    }
}
