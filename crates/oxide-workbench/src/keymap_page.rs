//! The Settings dialog's Keymap page (ADR 0008, D-162), IntelliJ's: every
//! action with its shortcuts, searchable by name or shortcut; select one to
//! add a shortcut (press it), remove one, or reset the action to the
//! default. A shortcut taken from another action is removed from it (the
//! page says so). Changes go to the dialog's draft as keymap overrides
//! (`settings.toml`'s `[keymap]`: an action's full list of keystrokes),
//! applied to the window's keymap on Apply/OK.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use oxide_render::{Quad, Rect, ShapedLine};
use oxide_ui::kit::taffy::{Dimension, FlexDirection, LengthPercentage, Style};
use oxide_ui::kit::widgets::{Button, Label, Panel, TextField, ui_style};
use oxide_ui::kit::{
    AccessCx, Action, DrawCx, Event, EventCx, Keymap, Keystroke, MeasureCx, Widget, WidgetId,
    WidgetTree, actions,
};
use oxide_ui::theme;

use crate::settings::Settings;

const ROW: f32 = 24.0;

/// What the page shows and edits.
#[derive(Clone)]
pub struct KeymapData {
    /// The keymap before any overrides.
    pub defaults: Keymap,
    /// Every action with a title, sorted by title.
    pub actions: Vec<(Action, String)>,
}

/// An action's shortcuts with `overrides` applied (an override is its
/// whole list).
pub fn effective(
    defaults: &Keymap,
    overrides: &BTreeMap<String, Vec<String>>,
    action: &Action,
) -> Vec<Keystroke> {
    match overrides.get(action.as_str()) {
        Some(keys) => keys.iter().filter_map(|k| Keystroke::parse(k)).collect(),
        None => defaults.keystrokes_for(action),
    }
}

/// `keymap` (the defaults) with `overrides` applied.
pub fn apply(keymap: &mut Keymap, overrides: &BTreeMap<String, Vec<String>>) {
    for (action, keys) in overrides {
        let a = Action(action.clone().into());
        keymap.unbind_action(&a);
        for k in keys.iter().filter_map(|k| Keystroke::parse(k)) {
            keymap.bind_keystroke(k, a.clone());
        }
    }
}

/// Add `k` to `action` in `overrides`, taking it from any other action
/// that has it. Returns the titles of those it was taken from.
pub fn assign(
    data: &KeymapData,
    overrides: &mut BTreeMap<String, Vec<String>>,
    action: &Action,
    k: &Keystroke,
) -> Vec<String> {
    let mut taken = Vec::new();
    for (other, title) in &data.actions {
        if other == action {
            continue;
        }
        let keys = effective(&data.defaults, overrides, other);
        if keys.contains(k) {
            let rest: Vec<String> = keys
                .iter()
                .filter(|x| *x != k)
                .map(|x| x.to_string())
                .collect();
            overrides.insert(other.as_str().to_string(), rest);
            taken.push(title.clone());
        }
    }
    let mut mine: Vec<String> = effective(&data.defaults, overrides, action)
        .iter()
        .map(|x| x.to_string())
        .collect();
    if !mine.contains(&k.to_string()) {
        mine.push(k.to_string());
    }
    overrides.insert(action.as_str().to_string(), mine);
    taken
}

/// The list: title, shortcuts (changed ones in blue, as IntelliJ).
struct KeymapList {
    data: Rc<KeymapData>,
    draft: Rc<RefCell<Settings>>,
    query: String,
    /// Indices into `data.actions` shown.
    rows: Vec<usize>,
    selected: Option<usize>,
    /// Waiting for a keystroke to add to the selected action.
    recording: bool,
    shaped: Vec<Option<(f32, ShapedLine, ShapedLine)>>,
    /// A message for the page (what a new shortcut displaced).
    note: Rc<RefCell<Option<String>>>,
}

impl KeymapList {
    fn refilter(&mut self) {
        let q = self.query.trim().to_lowercase();
        let overrides = self.draft.borrow().keymap();
        self.rows = (0..self.data.actions.len())
            .filter(|&i| {
                if q.is_empty() {
                    return true;
                }
                let (a, title) = &self.data.actions[i];
                title.to_lowercase().contains(&q)
                    || a.as_str().to_lowercase().contains(&q)
                    || effective(&self.data.defaults, &overrides, a)
                        .iter()
                        .any(|k| {
                            k.display_mac().to_lowercase().contains(&q)
                                || k.to_string().contains(&q)
                        })
            })
            .collect();
        self.shaped = vec![None; self.rows.len()];
        self.selected = self.selected.filter(|&s| s < self.rows.len());
    }

    fn selected_action(&self) -> Option<Action> {
        let i = *self.rows.get(self.selected?)?;
        Some(self.data.actions[i].0.clone())
    }

    fn edit(&mut self, f: impl FnOnce(&KeymapData, &mut BTreeMap<String, Vec<String>>)) {
        let mut overrides = self.draft.borrow().keymap();
        f(&self.data, &mut overrides);
        self.draft.borrow_mut().set_keymap(overrides);
        self.shaped.iter_mut().for_each(|s| *s = None);
    }
}

impl Widget for KeymapList {
    /// Shaped in the old theme's colours (D-339).
    fn theme_changed(&mut self) {
        self.shaped.iter_mut().for_each(|s| *s = None);
    }

    fn style(&self) -> Style {
        Style {
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::percent(1.0),
                height: Dimension::auto(),
            },
            ..Default::default()
        }
    }

    fn measure(&mut self, _cx: &mut MeasureCx, _w: Option<f32>) -> (f32, f32) {
        (300.0, self.rows.len().max(1) as f32 * ROW)
    }

    fn accepts_focus(&self) -> bool {
        true
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let s = cx.scale;
        let clip = cx.scene.current_clip().intersect(&b);
        let first = (((clip.y - b.y) / ROW).floor().max(0.0)) as usize;
        let last = ((((clip.y + clip.h) - b.y) / ROW).ceil() as usize).min(self.rows.len());
        let overrides = self.draft.borrow().keymap();
        let focused = cx.is_focused();
        for r in first..last {
            let y = b.y + r as f32 * ROW;
            if Some(r) == self.selected {
                let c = if focused {
                    theme::SELECTION
                } else {
                    oxide_ui::theme::FILL
                };
                cx.scene
                    .quad(Quad::fill(Rect::new(b.x, y, b.w, ROW), c.get()).rounded(4.0));
            }
            let (action, title) = &self.data.actions[self.rows[r]];
            let (t, k) = match &self.shaped[r] {
                Some((sc, t, k)) if *sc == s => (t.clone(), k.clone()),
                _ => {
                    let changed = overrides.contains_key(action.as_str());
                    let keys: Vec<String> = effective(&self.data.defaults, &overrides, action)
                        .iter()
                        .map(Keystroke::display_mac)
                        .collect();
                    let color = if changed {
                        oxide_ui::theme::INFO
                    } else {
                        theme::UI_TEXT
                    };
                    let t = cx
                        .text
                        .shape_line(title, &[], color.get(), &ui_style(13.0), s);
                    let k = cx.text.shape_line(
                        &keys.join(",  "),
                        &[],
                        theme::UI_TEXT_SECONDARY.get(),
                        &ui_style(13.0),
                        s,
                    );
                    self.shaped[r] = Some((s, t.clone(), k.clone()));
                    (t, k)
                }
            };
            let ty = y + (ROW - t.height / s) / 2.0;
            cx.scene
                .push_clip(Rect::new(b.x + 8.0, y, (b.w * 0.6 - 16.0).max(0.0), ROW));
            cx.text.paint_line(cx.scene, &t, (b.x + 8.0, ty));
            cx.scene.pop_clip();
            cx.text.paint_line(cx.scene, &k, (b.x + b.w * 0.6, ty));
            if self.recording && Some(r) == self.selected {
                let hint = cx.text.shape_line(
                    "Press a shortcut…",
                    &[],
                    oxide_ui::theme::NOTICE.get(),
                    &ui_style(13.0),
                    s,
                );
                cx.text
                    .paint_line(cx.scene, &hint, (b.x + b.w - hint.width / s - 8.0, ty));
            }
        }
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        match event {
            // Recording a shortcut: the one place a raw key event is
            // wanted for something other than text (ADR 0002's rule is
            // about commands, and this is choosing one).
            Event::KeyDown(key) if self.recording => {
                let Some(k) = Keystroke::from_event(key, cx.modifiers()) else {
                    return true;
                };
                if k.key == "escape" && !(k.cmd || k.ctrl || k.alt || k.shift) {
                    self.recording = false;
                    cx.set_needs_display();
                    return true;
                }
                if !(k.cmd || k.ctrl || k.alt) && k.key.chars().count() == 1 {
                    *self.note.borrow_mut() =
                        Some("A shortcut needs ⌘, ⌃ or ⌥ (or a function key)".into());
                    return true;
                }
                if let Some(a) = self.selected_action() {
                    let mut taken = Vec::new();
                    self.edit(|data, o| taken = assign(data, o, &a, &k));
                    *self.note.borrow_mut() = Some(if taken.is_empty() {
                        format!("Added {}", k.display_mac())
                    } else {
                        format!(
                            "Added {}; removed from {}",
                            k.display_mac(),
                            taken.join(", ")
                        )
                    });
                }
                self.recording = false;
                cx.set_needs_display();
                true
            }
            Event::MouseDown { pos, .. } => {
                let b = cx.bounds();
                let i = ((pos.1 - b.y) / ROW).floor();
                if i >= 0.0 && (i as usize) < self.rows.len() {
                    let me = cx.id();
                    cx.focus(me);
                    self.selected = Some(i as usize);
                    self.recording = false;
                    cx.set_needs_display();
                }
                true
            }
            Event::MouseUp { .. } | Event::MouseDragged { .. } => true,
            _ => false,
        }
    }

    fn perform(&mut self, cx: &mut EventCx, action: &Action) -> bool {
        // While recording, keys are the shortcut, not commands.
        if self.recording {
            return true;
        }
        let n = self.rows.len();
        if n == 0 {
            return false;
        }
        self.selected = Some(match self.selected {
            None => 0,
            Some(i) if *action == actions::MOVE_DOWN => (i + 1).min(n - 1),
            Some(i) if *action == actions::MOVE_UP => i.saturating_sub(1),
            _ => return false,
        });
        let b = cx.bounds();
        let i = self.selected.unwrap_or(0);
        cx.reveal_rect(Rect::new(b.x, b.y + i as f32 * ROW, b.w, ROW));
        cx.set_needs_display();
        true
    }

    fn validate(&self, action: &Action) -> bool {
        self.recording || *action == actions::MOVE_DOWN || *action == actions::MOVE_UP
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::List);
        cx.node.set_label("Keymap");
    }

    oxide_ui::impl_as_any!();
}

/// The page's widgets, for the workbench to drive each frame.
pub struct KeymapPage {
    list: WidgetId,
    search: WidgetId,
    note_label: WidgetId,
    note: Rc<RefCell<Option<String>>>,
    requests: Rc<RefCell<Vec<&'static str>>>,
}

impl KeymapPage {
    /// Build the page into `parent`.
    pub fn build(
        tree: &mut WidgetTree,
        parent: WidgetId,
        data: KeymapData,
        draft: Rc<RefCell<Settings>>,
    ) -> Self {
        let pad = LengthPercentage::length(12.0);
        let col = tree.add_child(
            parent,
            Panel::new(Style {
                flex_direction: FlexDirection::Column,
                gap: oxide_ui::kit::taffy::Size {
                    width: pad,
                    height: LengthPercentage::length(8.0),
                },
                padding: oxide_ui::kit::taffy::Rect {
                    left: pad,
                    right: pad,
                    top: pad,
                    bottom: pad,
                },
                ..Default::default()
            }),
        );
        let bar = tree.add_child(
            col,
            Panel::new(Style {
                flex_direction: FlexDirection::Row,
                gap: oxide_ui::kit::taffy::Size {
                    width: LengthPercentage::length(6.0),
                    height: pad,
                },
                ..Default::default()
            }),
        );
        let search = tree.add_child(
            bar,
            TextField::new("Search actions or shortcuts").width(260.0),
        );
        let requests: Rc<RefCell<Vec<&'static str>>> = Rc::default();
        for (title, what) in [
            ("Add Shortcut…", "add"),
            ("Remove Shortcuts", "remove"),
            ("Reset", "reset"),
        ] {
            let r = requests.clone();
            tree.add_child(
                bar,
                Button::new(title).on_click(move |_| r.borrow_mut().push(what)),
            );
        }
        let note: Rc<RefCell<Option<String>>> = Rc::default();
        let note_label = tree.add_child(
            col,
            Label::new("Select an action, then Add Shortcut… and press the keys.")
                .color(theme::TEXT_MUTED),
        );
        let mut list = KeymapList {
            data: Rc::new(data),
            draft,
            query: String::new(),
            rows: Vec::new(),
            selected: None,
            recording: false,
            shaped: Vec::new(),
            note: note.clone(),
        };
        list.refilter();
        let list = tree.add_child(col, list);
        Self {
            list,
            search,
            note_label,
            note,
            requests,
        }
    }

    /// Each frame: the search, the buttons, and the note.
    pub fn sync(&mut self, tree: &mut WidgetTree) {
        let q = tree
            .get_mut_quiet::<TextField>(self.search)
            .map(|f| f.text().to_string())
            .unwrap_or_default();
        let reqs: Vec<&str> = self.requests.borrow_mut().drain(..).collect();
        let mut focus_list = false;
        if let Some(l) = tree.get_mut::<KeymapList>(self.list)
            && (q != l.query || !reqs.is_empty())
        {
            if q != l.query {
                l.query = q;
                l.refilter();
            }
            for r in reqs {
                let Some(a) = l.selected_action() else {
                    *self.note.borrow_mut() = Some("Select an action first".into());
                    continue;
                };
                match r {
                    "add" => {
                        l.recording = true;
                        focus_list = true;
                    }
                    "remove" => {
                        l.edit(|_, o| {
                            o.insert(a.as_str().to_string(), Vec::new());
                        });
                        *self.note.borrow_mut() = Some("Shortcuts removed".into());
                    }
                    _ => {
                        l.edit(|_, o| {
                            o.remove(a.as_str());
                        });
                        *self.note.borrow_mut() = Some("Back to the default".into());
                    }
                }
            }
        }
        if focus_list {
            tree.set_focus(Some(self.list));
            tree.set_needs_layout();
        }
        if let Some(n) = self.note.borrow_mut().take()
            && let Some(l) = tree.get_mut::<Label>(self.note_label)
        {
            l.set_text(n);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data() -> KeymapData {
        let mut defaults = Keymap::default();
        defaults.bind("cmd+l", Action::new("editor.gotoLine"));
        defaults.bind("cmd+k", Action::new("git.commit"));
        KeymapData {
            defaults,
            actions: vec![
                (Action::new("git.commit"), "Commit…".into()),
                (Action::new("editor.gotoLine"), "Line/Column…".into()),
            ],
        }
    }

    #[test]
    fn a_shortcut_moves_from_the_action_that_had_it() {
        let d = data();
        let mut o = BTreeMap::new();
        let goto = Action::new("editor.gotoLine");
        let taken = assign(&d, &mut o, &goto, &Keystroke::parse("cmd+k").unwrap());
        assert_eq!(taken, ["Commit…"]);
        assert_eq!(o["git.commit"], Vec::<String>::new());
        assert_eq!(o["editor.gotoLine"], ["cmd+l", "cmd+k"]);
        // Applied to a keymap.
        let mut km = d.defaults.clone();
        apply(&mut km, &o);
        assert_eq!(
            km.lookup(&Keystroke::parse("cmd+k").unwrap()),
            std::slice::from_ref(&goto)
        );
        assert!(km.keystrokes_for(&Action::new("git.commit")).is_empty());
        assert_eq!(km.keystrokes_for(&goto).len(), 2);
    }
}
