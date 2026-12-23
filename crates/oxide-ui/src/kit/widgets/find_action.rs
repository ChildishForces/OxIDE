//! Find Action (IntelliJ's ⇧⌘A): search every registered action by name,
//! see its shortcut and whether it applies right now, and run it.
//!
//! Opened by the window's `ide.findAction` built-in (ADR 0002). On accept it
//! closes, gives focus back to where it came from, and dispatches the
//! action through the whole responder chain.

use std::ops::Range;

use oxide_render::{Color, Quad, Rect, ShapedLine};
use taffy::{Dimension, Style};
use winit::event::WindowEvent;

use crate::kit::widgets::basic::ui_style;
use crate::kit::{
    AccessCx, Action, ActionRegistry, DrawCx, Event, EventCx, Keymap, MeasureCx, OverlayOptions,
    Placement, Widget, WidgetId, WidgetTree, actions,
};
use crate::text_input::{InputResult, TextInput};
use crate::theme;
use crate::tree::match_ranges;

const WIDTH: f32 = 620.0;
const INPUT_H: f32 = 40.0;
const ROW: f32 = 26.0;
const MAX_ROWS: usize = 12;
const PAD: f32 = 6.0;
const SHADOW: f32 = 18.0;

#[derive(Clone, Debug)]
pub struct FindActionEntry {
    pub action: Action,
    pub title: String,
    /// e.g. `⌘D`; empty if unbound.
    pub shortcut: String,
    /// `validate_action` when the popup opened.
    pub enabled: bool,
}

/// Build the entry list: every registered action with its first shortcut
/// and whether something would handle it now.
pub fn entries(
    registry: &ActionRegistry,
    keymap: &Keymap,
    validate: impl Fn(&Action) -> bool,
) -> Vec<FindActionEntry> {
    registry
        .entries
        .iter()
        .filter(|e| e.action != actions::FIND_ACTION)
        .map(|e| FindActionEntry {
            action: e.action.clone(),
            title: e.title.to_string(),
            shortcut: keymap
                .shortcuts_for(&e.action)
                .first()
                .map(|k| k.display_mac())
                .unwrap_or_default(),
            enabled: validate(&e.action),
        })
        .collect()
}

/// Show Find Action centred near the top of a `window_width`-wide window,
/// take focus, and remember `restore_focus`. Returns the popup's id.
pub fn open(
    tree: &mut WidgetTree,
    entries: Vec<FindActionEntry>,
    window_width: f32,
    restore_focus: Option<WidgetId>,
) -> WidgetId {
    let x = ((window_width - WIDTH) / 2.0).max(0.0);
    let id = tree.show_overlay(
        FindAction::new(entries, restore_focus),
        Rect::new(x, 60.0, WIDTH, 0.0),
        OverlayOptions {
            placement: Placement::Below,
            gap: 0.0,
            takes_keys_first: false,
            dismiss_on_outside_click: true,
            window: Default::default(),
        },
    );
    tree.set_focus(Some(id));
    id
}

pub struct FindAction {
    entries: Vec<FindActionEntry>,
    input: TextInput,
    /// (entry index, matched byte ranges in its title), best first.
    matches: Vec<(usize, Vec<Range<usize>>)>,
    selected: usize,
    first: usize,
    restore_focus: Option<WidgetId>,
    bounds: Rect,
}

impl FindAction {
    pub fn new(entries: Vec<FindActionEntry>, restore_focus: Option<WidgetId>) -> Self {
        let mut this = Self {
            entries,
            input: TextInput::default(),
            matches: Vec::new(),
            selected: 0,
            first: 0,
            restore_focus,
            bounds: Rect::default(),
        };
        this.refilter();
        this
    }

    pub fn query(&self) -> &str {
        &self.input.text
    }

    /// Titles of the current matches, best first (for tests).
    pub fn match_titles(&self) -> Vec<&str> {
        self.matches
            .iter()
            .map(|(i, _)| self.entries[*i].title.as_str())
            .collect()
    }

    fn refilter(&mut self) {
        let q = self.input.text.trim();
        let mut m: Vec<(usize, Vec<Range<usize>>)> = if q.is_empty() {
            (0..self.entries.len()).map(|i| (i, Vec::new())).collect()
        } else {
            self.entries
                .iter()
                .enumerate()
                .filter_map(|(i, e)| match_ranges(&e.title, q).map(|r| (i, r)))
                .collect()
        };
        // Contiguous matches first, then enabled, then shorter titles.
        m.sort_by_key(|(i, r)| {
            let e = &self.entries[*i];
            (r.len() > 1, !e.enabled, e.title.len(), e.title.clone())
        });
        self.matches = m;
        self.selected = 0;
        self.first = 0;
    }

    fn rows(&self) -> usize {
        self.matches.len().min(MAX_ROWS)
    }

    fn row_rect(&self, row: usize) -> Rect {
        let b = self.bounds;
        let y = b.y + INPUT_H + PAD + (row - self.first.min(row)) as f32 * ROW;
        Rect::new(b.x + PAD, y, b.w - 2.0 * PAD, ROW)
    }

    fn select(&mut self, cx: &mut EventCx, row: usize) {
        if self.matches.is_empty() || row == self.selected {
            return;
        }
        let old = self.selected;
        self.selected = row;
        let first = self.first;
        if row < self.first {
            self.first = row;
        } else if row >= self.first + MAX_ROWS {
            self.first = row + 1 - MAX_ROWS;
        }
        if self.first != first {
            cx.set_needs_display();
        } else {
            cx.set_needs_display_in(self.row_rect(old));
            cx.set_needs_display_in(self.row_rect(row));
        }
        cx.accessibility_changed();
    }

    fn close(&mut self, cx: &mut EventCx) {
        cx.close_overlay(cx.id());
        if let Some(f) = self.restore_focus {
            cx.focus(f);
        }
    }

    fn accept(&mut self, cx: &mut EventCx) {
        let Some((i, _)) = self.matches.get(self.selected) else {
            return;
        };
        let entry = &self.entries[*i];
        if !entry.enabled {
            return;
        }
        let action = entry.action.clone();
        self.close(cx);
        cx.dispatch_action(action);
    }

    fn edited(&mut self, cx: &mut EventCx, result: InputResult) -> bool {
        if result == InputResult::Ignored {
            return false;
        }
        if result == InputResult::Edited {
            self.refilter();
            // The popup's height follows the number of matches.
            cx.set_needs_layout();
            cx.accessibility_changed();
        }
        cx.set_needs_display();
        true
    }
}

impl Widget for FindAction {
    /// The I-beam over its field.
    fn mouse_cursor(&self, frame: Rect, pos: (f32, f32)) -> Option<winit::window::CursorIcon> {
        (pos.1 < frame.y + INPUT_H).then_some(winit::window::CursorIcon::Text)
    }

    fn style(&self) -> Style {
        Style {
            size: taffy::Size {
                width: Dimension::length(WIDTH),
                height: Dimension::auto(),
            },
            ..Default::default()
        }
    }

    fn measure(&mut self, _cx: &mut MeasureCx, _width: Option<f32>) -> (f32, f32) {
        let rows = self.rows().max(1) as f32;
        (WIDTH, INPUT_H + 2.0 * PAD + rows * ROW)
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        self.bounds = b;
        let s = cx.scale;
        cx.scene.quad(
            Quad::fill(
                Rect::new(b.x, b.y + 4.0, b.w, b.h),
                theme::SHADOW_STRONG.get(),
            )
            .rounded(10.0)
            .blur(SHADOW * 0.7),
        );
        cx.scene.quad(
            Quad::fill(b, theme::POPUP.get())
                .rounded(10.0)
                .border(1.0, theme::MENU_BORDER.get()),
        );

        // Search field.
        let style = ui_style(14.0);
        let field = Rect::new(b.x, b.y, b.w, INPUT_H);
        cx.scene.quad(Quad::fill(
            Rect::new(field.x + 1.0, field.y + INPUT_H - 1.0, field.w - 2.0, 1.0),
            theme::MENU_BORDER.get(),
        ));
        let ty = field.y + 11.0;
        if self.input.text.is_empty() && self.input.preedit.is_none() {
            let hint = cx
                .text
                .shape_line("Find action", &[], theme::TEXT_MUTED.get(), &style, s);
            cx.text.paint_line(cx.scene, &hint, (field.x + 14.0, ty));
            self.input.caret_rect = Rect::new(field.x + 14.0, ty + 2.0, 1.5, 16.0);
            cx.scene
                .quad(Quad::fill(self.input.caret_rect, theme::CARET.get()));
        } else {
            self.input.paint(
                cx.scene,
                cx.text,
                s,
                (field.x + 14.0, ty),
                &style,
                theme::TEXT.get(),
            );
        }

        // Results.
        let row_style = ui_style(theme::UI_FONT_SIZE);
        if self.matches.is_empty() {
            let none =
                cx.text
                    .shape_line("Nothing found", &[], theme::TEXT_MUTED.get(), &row_style, s);
            let r = self.row_rect(0);
            cx.text.paint_line(cx.scene, &none, (r.x + 10.0, r.y + 5.0));
        }
        let end = (self.first + MAX_ROWS).min(self.matches.len());
        for row in self.first..end {
            let (i, ranges) = &self.matches[row];
            let e = &self.entries[*i];
            let r = self.row_rect(row);
            if row == self.selected {
                cx.scene
                    .quad(Quad::fill(r, theme::SELECTION.get()).rounded(4.0));
            }
            let color = if e.enabled {
                theme::TEXT
            } else {
                theme::TEXT_MUTED
            };
            let spans: Vec<(Range<usize>, Color)> = ranges
                .iter()
                .map(|rg| (rg.clone(), theme::syntax_fg("function")))
                .collect();
            let title: ShapedLine =
                cx.text
                    .shape_line(&e.title, &spans, color.get(), &row_style, s);
            let y = r.y + (ROW - title.height / s) / 2.0;
            cx.text.paint_line(cx.scene, &title, (r.x + 10.0, y));
            let detail = if e.enabled {
                e.shortcut.clone()
            } else {
                format!("{}  (not available)", e.shortcut)
            };
            let sc = cx
                .text
                .shape_line(detail.trim(), &[], theme::TEXT_MUTED.get(), &row_style, s);
            cx.text
                .paint_line(cx.scene, &sc, (r.x + r.w - 10.0 - sc.width / s, y));
        }
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        self.bounds = cx.bounds();
        match event {
            Event::KeyDown(key) => {
                let m = cx.modifiers();
                if m.super_key() || m.control_key() {
                    return false;
                }
                let we = WindowEvent::KeyboardInput {
                    device_id: winit::event::DeviceId::dummy(),
                    event: key.clone(),
                    is_synthetic: false,
                };
                let r = self.input.handle(&we);
                self.edited(cx, r)
            }
            Event::Ime(ime) => {
                let r = self.input.handle(&WindowEvent::Ime(ime.clone()));
                self.edited(cx, r)
            }
            Event::MouseDown { pos, .. } => {
                for row in self.first..(self.first + MAX_ROWS).min(self.matches.len()) {
                    let r = self.row_rect(row);
                    if pos.1 >= r.y && pos.1 < r.y + r.h {
                        self.select(cx, row);
                        self.accept(cx);
                        break;
                    }
                }
                true
            }
            Event::MouseUp { .. } | Event::MouseDragged { .. } => true,
            _ => false,
        }
    }

    fn perform(&mut self, cx: &mut EventCx, action: &Action) -> bool {
        self.bounds = cx.bounds();
        let n = self.matches.len();
        let a = action;
        if *a == actions::MOVE_DOWN && n > 0 {
            self.select(cx, (self.selected + 1) % n);
        } else if *a == actions::MOVE_UP && n > 0 {
            self.select(cx, (self.selected + n - 1) % n);
        } else if *a == actions::PAGE_DOWN && n > 0 {
            self.select(cx, (self.selected + MAX_ROWS).min(n - 1));
        } else if *a == actions::PAGE_UP && n > 0 {
            self.select(cx, self.selected.saturating_sub(MAX_ROWS));
        } else if *a == actions::INSERT_NEWLINE {
            self.accept(cx);
        } else if *a == actions::CANCEL {
            self.close(cx);
        } else {
            let r = self.input.perform(a);
            return self.edited(cx, r);
        }
        true
    }

    fn validate(&self, action: &Action) -> bool {
        [
            actions::MOVE_DOWN,
            actions::MOVE_UP,
            actions::PAGE_DOWN,
            actions::PAGE_UP,
            actions::INSERT_NEWLINE,
            actions::CANCEL,
        ]
        .contains(action)
            || TextInput::validates(action)
    }

    fn accepts_focus(&self) -> bool {
        true
    }

    fn accepts_text_input(&self) -> bool {
        true
    }

    fn ime_cursor_rect(&self) -> Option<Rect> {
        Some(self.input.caret_rect)
    }

    fn clips_to_bounds(&self) -> bool {
        false
    }

    fn overdraw(&self) -> f32 {
        SHADOW + 6.0
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        self.bounds = cx.bounds;
        cx.node.set_role(accesskit::Role::Dialog);
        cx.node.set_label("Find Action");
        let mut field = accesskit::Node::new(accesskit::Role::SearchInput);
        field.set_label("Find action");
        field.set_value(self.input.display().0);
        cx.add_virtual_child(u32::MAX, field);
        for row in self.first..(self.first + MAX_ROWS).min(self.matches.len()) {
            let e = &self.entries[self.matches[row].0];
            let mut n = accesskit::Node::new(accesskit::Role::ListBoxOption);
            n.set_label(format!("{} {}", e.title, e.shortcut));
            n.set_selected(row == self.selected);
            if !e.enabled {
                n.set_disabled();
            }
            n.set_bounds(cx.rect(self.row_rect(row)));
            cx.add_virtual_child(row as u32, n);
        }
        cx.set_virtual_focus(u32::MAX);
    }

    crate::impl_as_any!();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kit::Keymap;
    use winit::event::Ime;

    fn tree_with_find_action() -> (WidgetTree, WidgetId) {
        let mut tree = WidgetTree::new();
        let root = tree.add(crate::kit::widgets::Panel::new(Style::default()));
        tree.set_root(root);
        let keymap = Keymap::default_macos();
        let registry = ActionRegistry::standard();
        let entries = entries(&registry, &keymap, |a| *a != actions::UNDO);
        let id = open(&mut tree, entries, 1200.0, None);
        tree.layout((1200.0, 800.0), 1.0, &mut oxide_render::TextSystem::new());
        (tree, id)
    }

    #[test]
    fn filters_shows_shortcuts_and_runs_the_choice() {
        let (mut tree, id) = tree_with_find_action();
        assert_eq!(tree.focused(), Some(id), "takes focus");
        tree.key_event(&Event::Ime(Ime::Commit("dup".into())));
        let fa = tree.get_mut_quiet::<FindAction>(id).unwrap();
        assert_eq!(fa.match_titles()[0], "Duplicate Line or Selection");
        let e = &fa.entries[fa.matches[0].0];
        assert_eq!(e.shortcut, "⌘D");
        // Enter: close, then dispatch through the whole chain.
        tree.perform_action(&actions::INSERT_NEWLINE);
        assert!(tree.overlays().is_empty());
        assert_eq!(tree.take_pending_actions(), vec![actions::DUPLICATE_LINE]);
    }

    #[test]
    fn subsequence_matches_rank_after_contiguous_and_disabled_do_not_run() {
        let (mut tree, id) = tree_with_find_action();
        tree.key_event(&Event::Ime(Ime::Commit("undo".into())));
        let fa = tree.get_mut_quiet::<FindAction>(id).unwrap();
        assert_eq!(fa.match_titles()[0], "Undo");
        // Undo is disabled in this test: Enter does nothing.
        tree.perform_action(&actions::INSERT_NEWLINE);
        assert!(tree.take_pending_actions().is_empty());
        assert_eq!(tree.overlays(), vec![id]);
        // Escape closes.
        tree.perform_action(&actions::CANCEL);
        assert!(tree.overlays().is_empty());
    }

    #[test]
    fn arrows_move_the_selection_and_backspace_edits_the_query() {
        let (mut tree, id) = tree_with_find_action();
        tree.key_event(&Event::Ime(Ime::Commit("move caret".into())));
        tree.perform_action(&actions::MOVE_DOWN);
        assert_eq!(tree.get_mut_quiet::<FindAction>(id).unwrap().selected, 1);
        tree.perform_action(&actions::DELETE_BACKWARD);
        assert_eq!(
            tree.get_mut_quiet::<FindAction>(id).unwrap().query(),
            "move care"
        );
    }
}
