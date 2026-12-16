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
use taffy::{AlignItems, FlexDirection, JustifyContent, LengthPercentage, Style};

use crate::kit::widgets::{Button, Label, Panel, Popup};
use crate::kit::{
    AccessCx, Action, DrawCx, Event, EventCx, OverlayOptions, Placement, Widget, WidgetId,
    WidgetTree, actions,
};
use crate::theme;

pub struct Dialog {
    choice: Rc<Cell<Option<usize>>>,
    buttons: Vec<WidgetId>,
    cancel: usize,
    /// Enter from anywhere in it presses this button (a form's OK; D-319),
    /// while it's enabled.
    default: usize,
    default_enabled: bool,
    title: String,
}

/// What goes between a dialog's message and its buttons (a form).
pub type DialogContent<'a> = Box<dyn FnOnce(&mut WidgetTree, WidgetId) + 'a>;

impl Dialog {
    /// Show a dialog: `title`, the `message` lines, and `buttons` left to
    /// right. `default` is focused (Enter presses it); Escape picks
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
        let choice: Rc<Cell<Option<usize>>> = Rc::default();
        let overlay = tree.show_overlay(
            Dialog {
                choice: choice.clone(),
                buttons: Vec::new(),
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
        tree.add_child(
            body,
            Label::new(title)
                .size(14.0)
                .color(theme::UI_TEXT)
                .with_style(Style {
                    margin: taffy::Rect {
                        left: taffy::LengthPercentageAuto::length(0.0),
                        right: taffy::LengthPercentageAuto::length(0.0),
                        top: taffy::LengthPercentageAuto::length(0.0),
                        bottom: taffy::LengthPercentageAuto::length(10.0),
                    },
                    ..Default::default()
                }),
        );
        for line in message {
            tree.add_child(body, Label::new(*line).color(theme::UI_TEXT_SECONDARY));
        }
        let focused_before = tree.focused();
        if let Some(c) = content {
            c(tree, body);
        }
        let took_focus = tree.focused() != focused_before;
        let row = tree.add_child(
            body,
            Panel::new(Style {
                flex_direction: FlexDirection::Row,
                justify_content: JustifyContent::FLEX_END,
                gap: taffy::Size {
                    width: pad(8.0),
                    height: pad(0.0),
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
        let mut ids = Vec::new();
        for (i, title) in buttons.iter().enumerate() {
            let c = choice.clone();
            let mut b = Button::new(*title).on_click(move |_| c.set(Some(i)));
            if i == default {
                b = b.default_button();
            }
            ids.push(tree.add_child(row, b));
        }
        if let Some(d) = tree.get_mut_quiet::<Dialog>(overlay) {
            d.buttons = ids.clone();
        }
        if !took_focus {
            tree.set_focus(ids.get(default).copied());
        }
        (overlay, choice)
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

    /// Move the focus to the next (or previous) button, wrapping.
    fn cycle(&self, cx: &mut EventCx, forward: bool) {
        let n = self.buttons.len();
        if n == 0 {
            return;
        }
        let at = cx
            .focused_widget()
            .and_then(|f| self.buttons.iter().position(|b| *b == f))
            .unwrap_or(0);
        let next = if forward {
            (at + 1) % n
        } else {
            (at + n - 1) % n
        };
        cx.focus(self.buttons[next]);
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
}
