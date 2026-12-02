//! Keyboard focus for the title bar and the status bar (D-915),
//! IntelliJ's: ⌥PgUp focuses the title bar's widgets (the project, the
//! branch, the profile, the run configuration and its buttons, the gear)
//! and ⌥PgDn the status bar's (the breadcrumbs, background tasks,
//! language services, the file's segments). Tab, Shift+Tab and the arrow
//! keys move between them, Enter or Space activates one (as a click
//! does), and Esc returns to where the focus was.
//!
//! A ring widget takes the keyboard focus and is drawn around the item;
//! screen readers hear the item's name from it.

use std::cell::RefCell;
use std::rc::Rc;

use oxide_render::{Quad, Rect};
use oxide_ui::kit::taffy::{Dimension, LengthPercentageAuto, Position, Style};
use oxide_ui::kit::{AccessCx, Action, DrawCx, Event, EventCx, Widget, WidgetId, WidgetTree};
use oxide_ui::theme;
use winit::keyboard::{Key as WKey, NamedKey};

pub const FOCUS_TITLE_BAR: Action = Action::new("ide.focusMainToolbar");
pub const FOCUS_STATUS_BAR: Action = Action::new("ide.focusStatusBar");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bar {
    Title,
    Status,
}

/// What the ring heard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Next,
    Prev,
    Activate,
    /// Esc: back to where the focus was.
    Leave,
    /// The focus went elsewhere (a click, a popup).
    Lost,
}

/// The ring around the focused item: it holds the keyboard focus.
struct Ring {
    rect: Rect,
    name: String,
    keys: Rc<RefCell<Vec<Key>>>,
}

/// The ring's width outside the item.
const OUT: f32 = 2.0;

impl Widget for Ring {
    fn style(&self) -> Style {
        Style {
            position: Position::Absolute,
            inset: oxide_ui::kit::taffy::Rect {
                left: LengthPercentageAuto::length(self.rect.x - OUT),
                top: LengthPercentageAuto::length(self.rect.y - OUT),
                right: LengthPercentageAuto::auto(),
                bottom: LengthPercentageAuto::auto(),
            },
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::length(self.rect.w + 2.0 * OUT),
                height: Dimension::length(self.rect.h + 2.0 * OUT),
            },
            ..Default::default()
        }
    }

    fn accepts_focus(&self) -> bool {
        true
    }

    /// Clicks reach the item under it.
    fn hit_testable(&self) -> bool {
        false
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        // As a focused control's border (D-276), around the item.
        cx.scene.quad(
            Quad::fill(cx.bounds(), oxide_render::Color::TRANSPARENT)
                .rounded(5.0)
                .border(2.0, theme::FOCUS_RING.get()),
        );
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        match event {
            // Space isn't a command; it arrives raw (as a button's).
            Event::KeyDown(k) if matches!(k.logical_key, WKey::Named(NamedKey::Space)) => {
                self.keys.borrow_mut().push(Key::Activate);
                cx.set_needs_display();
                true
            }
            Event::FocusLost => {
                self.keys.borrow_mut().push(Key::Lost);
                cx.set_needs_display();
                true
            }
            _ => false,
        }
    }

    fn perform(&mut self, cx: &mut EventCx, action: &Action) -> bool {
        use oxide_ui::kit::actions::*;
        let key = if *action == INSERT_TAB || *action == MOVE_RIGHT || *action == MOVE_DOWN {
            Key::Next
        } else if *action == INSERT_BACKTAB || *action == MOVE_LEFT || *action == MOVE_UP {
            Key::Prev
        } else if *action == INSERT_NEWLINE {
            Key::Activate
        } else if *action == CANCEL {
            Key::Leave
        } else {
            return false;
        };
        self.keys.borrow_mut().push(key);
        cx.set_needs_display();
        true
    }

    fn validate(&self, action: &Action) -> bool {
        use oxide_ui::kit::actions::*;
        [
            INSERT_TAB,
            INSERT_BACKTAB,
            MOVE_LEFT,
            MOVE_RIGHT,
            MOVE_UP,
            MOVE_DOWN,
            INSERT_NEWLINE,
            CANCEL,
        ]
        .contains(action)
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Button);
        cx.node.set_label(self.name.as_str());
        cx.node.add_action(accesskit::Action::Click);
    }

    fn accessibility_action(
        &mut self,
        cx: &mut EventCx,
        action: accesskit::Action,
        _virtual_child: Option<u32>,
    ) -> bool {
        if action == accesskit::Action::Click {
            self.keys.borrow_mut().push(Key::Activate);
            cx.set_needs_display();
            return true;
        }
        false
    }

    oxide_ui::impl_as_any!();
}

/// The bars' keyboard focus.
#[derive(Default)]
pub struct BarFocus {
    ring: Option<WidgetId>,
    keys: Rc<RefCell<Vec<Key>>>,
    /// The bar, its items as last asked, the one focused, and where the
    /// focus was before.
    on: Option<On>,
}

struct On {
    bar: Bar,
    items: Vec<(Rect, String)>,
    index: usize,
    back_to: Option<WidgetId>,
}

/// What the workbench does next.
#[derive(Debug, PartialEq)]
pub enum Outcome {
    /// Click the item at this point (the ring is gone already).
    Click((f32, f32)),
    None,
}

impl BarFocus {
    /// Which bar has the focus.
    pub fn bar(&self) -> Option<Bar> {
        self.on.as_ref().map(|o| o.bar)
    }

    /// Focus the first of `items` in `bar` (again: the next bar's, or
    /// the same's first).
    pub fn start(&mut self, tree: &mut WidgetTree, bar: Bar, items: Vec<(Rect, String)>) {
        if items.is_empty() {
            return;
        }
        let back_to = match self.on.take() {
            Some(on) => on.back_to,
            None => tree.focused().filter(|f| Some(*f) != self.ring),
        };
        self.on = Some(On {
            bar,
            items,
            index: 0,
            back_to,
        });
        self.show(tree);
    }

    fn show(&mut self, tree: &mut WidgetTree) {
        let Some(on) = &self.on else { return };
        let (rect, name) = on.items[on.index].clone();
        let ring = match self.ring {
            Some(r) if tree.contains(r) => {
                if let Some(w) = tree.get_mut::<Ring>(r) {
                    w.rect = rect;
                    w.name = name;
                }
                r
            }
            _ => {
                let Some(root) = tree.root() else { return };
                let r = tree.add_child(
                    root,
                    Ring {
                        rect,
                        name,
                        keys: self.keys.clone(),
                    },
                );
                self.ring = Some(r);
                r
            }
        };
        tree.set_hidden(ring, false);
        tree.set_needs_layout();
        if tree.focused() != Some(ring) {
            tree.set_focus(Some(ring));
        }
        // Moving the focus from the ring to the ring loses nothing.
        self.keys.borrow_mut().retain(|k| *k != Key::Lost);
    }

    fn hide(&mut self, tree: &mut WidgetTree) {
        if let Some(r) = self.ring.filter(|r| tree.contains(*r)) {
            tree.set_hidden(r, true);
            tree.set_needs_layout();
        }
    }

    /// Act on what the ring heard; `items` asks the bar's items again
    /// (they may have moved).
    pub fn sync(
        &mut self,
        tree: &mut WidgetTree,
        mut items: impl FnMut(&mut WidgetTree, Bar) -> Vec<(Rect, String)>,
    ) -> Outcome {
        let keys: Vec<Key> = self.keys.borrow_mut().drain(..).collect();
        let mut out = Outcome::None;
        for k in keys {
            let Some(on) = self.on.as_mut() else { break };
            match k {
                Key::Next | Key::Prev => {
                    on.items = items(tree, on.bar);
                    if on.items.is_empty() {
                        self.leave(tree, false);
                        continue;
                    }
                    let n = on.items.len();
                    on.index = if k == Key::Next {
                        (on.index + 1) % n
                    } else {
                        (on.index + n - 1) % n
                    };
                    self.show(tree);
                }
                Key::Activate => {
                    let r = on.items[on.index.min(on.items.len() - 1)].0;
                    self.leave(tree, true);
                    out = Outcome::Click((r.x + r.w / 2.0, r.y + r.h / 2.0));
                }
                Key::Leave => self.leave(tree, true),
                Key::Lost => {
                    if tree.focused() != self.ring {
                        self.leave(tree, false);
                    }
                }
            }
        }
        out
    }

    /// Back to where the focus was (`restore`), or leave it where it went.
    fn leave(&mut self, tree: &mut WidgetTree, restore: bool) {
        let Some(on) = self.on.take() else { return };
        self.hide(tree);
        if restore {
            tree.set_focus(on.back_to.filter(|w| tree.contains(*w)));
        }
        self.keys.borrow_mut().clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxide_ui::kit::widgets::Panel;

    #[test]
    fn moves_activates_and_returns() {
        let mut tree = WidgetTree::new();
        let root = tree.add(Panel::new(Style::default()));
        tree.set_root(root);
        let field = tree.add_child(root, oxide_ui::kit::widgets::TextField::new(""));
        tree.set_focus(Some(field));
        let items = |_: &mut WidgetTree, _: Bar| {
            vec![
                (Rect::new(10.0, 0.0, 20.0, 20.0), "Project: app".to_string()),
                (
                    Rect::new(40.0, 0.0, 20.0, 20.0),
                    "Git branch: main".to_string(),
                ),
            ]
        };
        let mut f = BarFocus::default();
        let it = items(&mut tree, Bar::Title);
        f.start(&mut tree, Bar::Title, it);
        assert_eq!(f.bar(), Some(Bar::Title));
        let ring = f.ring.unwrap();
        assert_eq!(tree.focused(), Some(ring));
        assert_eq!(
            tree.accessibility_label(ring).as_deref(),
            Some("Project: app")
        );
        tree.perform_action(&oxide_ui::kit::actions::INSERT_TAB);
        assert_eq!(f.sync(&mut tree, items), Outcome::None);
        assert_eq!(
            tree.accessibility_label(ring).as_deref(),
            Some("Git branch: main")
        );
        // Wraps around, both ways.
        tree.perform_action(&oxide_ui::kit::actions::MOVE_RIGHT);
        f.sync(&mut tree, items);
        assert_eq!(
            tree.accessibility_label(ring).as_deref(),
            Some("Project: app")
        );
        tree.perform_action(&oxide_ui::kit::actions::MOVE_LEFT);
        f.sync(&mut tree, items);
        assert_eq!(
            tree.accessibility_label(ring).as_deref(),
            Some("Git branch: main")
        );
        // Enter: clicked at its centre, the ring gone.
        tree.perform_action(&oxide_ui::kit::actions::INSERT_NEWLINE);
        assert_eq!(f.sync(&mut tree, items), Outcome::Click((50.0, 10.0)));
        assert_eq!(f.bar(), None);
        assert!(tree.is_hidden(ring));
        assert_eq!(tree.focused(), Some(field));
        // Esc: back where it was.
        let it = items(&mut tree, Bar::Status);
        f.start(&mut tree, Bar::Status, it);
        tree.perform_action(&oxide_ui::kit::actions::CANCEL);
        f.sync(&mut tree, items);
        assert_eq!(f.bar(), None);
        assert_eq!(tree.focused(), Some(field));
        // Another focus taken (a click elsewhere) ends it there.
        let it = items(&mut tree, Bar::Title);
        f.start(&mut tree, Bar::Title, it);
        tree.set_focus(Some(field));
        f.sync(&mut tree, items);
        assert_eq!(f.bar(), None);
    }
}
