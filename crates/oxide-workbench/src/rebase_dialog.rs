//! Interactively Rebase from Here (D-664), IntelliJ's rebase dialog: the
//! commits from one up to `HEAD`, newest first as in the log, each with
//! what the rebase does to it: Pick, Edit (stop to amend), Reword, Squash
//! or Fixup (into the commit before), or Drop; moved up and down to
//! reorder. `fixup!` and `squash!` commits start under their targets, as
//! `--autosquash` puts them. Start Rebasing runs it as OxIDE's rewrite
//! (D-663).

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use oxide_git::rewrite::Step;
use oxide_render::{Quad, Rect, ShapedLine};
use oxide_ui::kit::taffy::{AlignItems, Dimension, FlexDirection, LengthPercentage, Style};
use oxide_ui::kit::widgets::{Button, Dialog, Panel, ui_style};
use oxide_ui::kit::{
    AccessCx, Action, DrawCx, Event, EventCx, MeasureCx, Widget, WidgetId, WidgetTree, actions,
};
use oxide_ui::theme;

use crate::history_dialogs::MessageDialog;

/// What the rebase does to a commit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RebaseAction {
    Pick,
    Edit,
    Reword(String),
    Squash,
    Fixup,
    Drop,
}

impl RebaseAction {
    fn word(&self) -> &'static str {
        match self {
            RebaseAction::Pick => "Pick",
            RebaseAction::Edit => "Edit",
            RebaseAction::Reword(_) => "Reword",
            RebaseAction::Squash => "Squash",
            RebaseAction::Fixup => "Fixup",
            RebaseAction::Drop => "Drop",
        }
    }
}

/// A commit in the rebase.
#[derive(Clone, Debug, PartialEq)]
pub struct RebaseRow {
    pub id: String,
    pub subject: String,
    pub message: String,
    pub author: String,
    pub action: RebaseAction,
}

/// The rows for `commits` (oldest first), `fixup!`/`squash!` ones moved
/// under the commit they name, as `git rebase --autosquash`.
pub fn rows_for(commits: &[oxide_vcs::Commit]) -> Vec<RebaseRow> {
    let mut rows: Vec<RebaseRow> = commits
        .iter()
        .map(|c| RebaseRow {
            id: c.id.clone(),
            subject: c.summary.clone(),
            message: c.message.trim_end().to_string(),
            author: c.author.clone(),
            action: RebaseAction::Pick,
        })
        .collect();
    let mut k = 0;
    while k < rows.len() {
        let s = rows[k].subject.clone();
        let (action, target) = if let Some(t) = s.strip_prefix("fixup! ") {
            (RebaseAction::Fixup, t.to_string())
        } else if let Some(t) = s.strip_prefix("squash! ") {
            (RebaseAction::Squash, t.to_string())
        } else {
            k += 1;
            continue;
        };
        let found = rows[..k]
            .iter()
            .position(|r| r.subject == target || r.id.starts_with(&target));
        match found {
            Some(t) if rows[k].action == RebaseAction::Pick => {
                let mut row = rows.remove(k);
                row.action = action;
                // After the target and the fixups already under it.
                let mut at = t + 1;
                while at < rows.len()
                    && matches!(rows[at].action, RebaseAction::Fixup | RebaseAction::Squash)
                {
                    at += 1;
                }
                rows.insert(at, row);
                k += 1;
            }
            _ => k += 1,
        }
    }
    rows
}

/// The rewrite's steps for `rows` (oldest first): squashes' messages
/// joined onto their target's. The oldest kept commit can't be squashed:
/// there's nothing before it.
pub fn steps(rows: &[RebaseRow]) -> Result<Vec<Step>, String> {
    let mut out: Vec<Step> = Vec::new();
    // The message a run of squashes ends with, and where its last one is.
    let mut target_message: Option<String> = None;
    let mut last_squash: Option<usize> = None;
    let flush = |out: &mut Vec<Step>, msg: &mut Option<String>, last: &mut Option<usize>| {
        if let (Some(i), Some(m)) = (last.take(), msg.as_ref())
            && let Step::Squash(id, _) = out[i].clone()
        {
            out[i] = Step::Squash(id, Some(m.clone()));
        }
        *msg = None;
    };
    let mut kept = false;
    for r in rows {
        match &r.action {
            RebaseAction::Squash | RebaseAction::Fixup => {
                if !kept {
                    return Err(format!(
                        "\"{}\" can't be squashed: there's no commit before it in the rebase",
                        r.subject
                    ));
                }
                if r.action == RebaseAction::Squash {
                    if let Some(m) = target_message.as_mut() {
                        m.push_str("\n\n");
                        m.push_str(&r.message);
                    }
                    out.push(Step::Squash(r.id.clone(), None));
                    last_squash = Some(out.len() - 1);
                } else {
                    out.push(Step::Fixup(r.id.clone()));
                }
            }
            RebaseAction::Drop => out.push(Step::Drop(r.id.clone())),
            a => {
                flush(&mut out, &mut target_message, &mut last_squash);
                kept = true;
                let message = match a {
                    RebaseAction::Reword(m) => m.clone(),
                    _ => r.message.clone(),
                };
                target_message = Some(message);
                out.push(match a {
                    RebaseAction::Edit => Step::Edit(r.id.clone()),
                    RebaseAction::Reword(m) => Step::Reword(r.id.clone(), m.clone()),
                    _ => Step::Pick(r.id.clone()),
                });
            }
        }
    }
    flush(&mut out, &mut target_message, &mut last_squash);
    Ok(out)
}

const ROW: f32 = 24.0;

/// The list: newest first, each row its action, hash, subject and author.
struct RebaseList {
    model: Rc<RefCell<Model>>,
    shaped: Vec<(ShapedLine, ShapedLine, ShapedLine, ShapedLine)>,
}

struct Model {
    /// Oldest first, as the rebase runs them.
    rows: Vec<RebaseRow>,
    original: Vec<RebaseRow>,
    /// The selected row, in the list's order (newest first).
    selected: usize,
    dirty: bool,
}

impl Model {
    /// The row shown at `i` (newest first).
    fn at(&self, i: usize) -> usize {
        self.rows.len() - 1 - i
    }
}

impl Widget for RebaseList {
    /// The selected row, for the scroll view it's laid out in to follow
    /// the keys (D-1141).
    fn selection_rect(&self) -> Option<oxide_render::Rect> {
        let m = self.model.borrow();
        (!m.rows.is_empty())
            .then(|| oxide_render::Rect::new(0.0, m.selected as f32 * ROW, 1.0, ROW))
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
        (560.0, self.model.borrow().rows.len().max(1) as f32 * ROW)
    }

    fn accepts_focus(&self) -> bool {
        true
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let s = cx.scale;
        let style = ui_style(theme::UI_FONT_SIZE);
        let mut m = self.model.borrow_mut();
        if m.dirty || self.shaped.len() != m.rows.len() {
            m.dirty = false;
            self.shaped = (0..m.rows.len())
                .map(|i| {
                    let r = &m.rows[m.at(i)];
                    let dropped = r.action == RebaseAction::Drop;
                    let text = if dropped {
                        theme::UI_TEXT_SECONDARY.get()
                    } else {
                        theme::UI_TEXT.get()
                    };
                    let subject = match &r.action {
                        RebaseAction::Reword(m) => m.lines().next().unwrap_or("").to_string(),
                        _ => r.subject.clone(),
                    };
                    (
                        cx.text
                            .shape_line(r.action.word(), &[], theme::LINK.get(), &style, s),
                        cx.text.shape_line(
                            &r.id[..r.id.len().min(8)],
                            &[],
                            theme::UI_TEXT_SECONDARY.get(),
                            &style,
                            s,
                        ),
                        cx.text.shape_line(&subject, &[], text, &style, s),
                        cx.text.shape_line(
                            &r.author,
                            &[],
                            theme::UI_TEXT_SECONDARY.get(),
                            &style,
                            s,
                        ),
                    )
                })
                .collect();
        }
        let focused = cx.is_focused();
        for (i, (action, hash, subject, author)) in self.shaped.iter().enumerate() {
            let y = b.y + i as f32 * ROW;
            if i == m.selected {
                let c = if focused {
                    theme::TREE_SELECTION
                } else {
                    theme::TREE_SELECTION_INACTIVE
                };
                cx.scene.quad(
                    Quad::fill(Rect::new(b.x + 4.0, y + 1.0, b.w - 8.0, ROW - 2.0), c.get())
                        .rounded(4.0),
                );
            }
            let ty = ((y + (ROW - subject.height / s) / 2.0) * s).round() / s;
            cx.text.paint_line(cx.scene, action, (b.x + 12.0, ty));
            cx.text.paint_line(cx.scene, hash, (b.x + 80.0, ty));
            cx.scene
                .push_clip(Rect::new(b.x + 150.0, y, (b.w - 310.0).max(0.0), ROW));
            cx.text.paint_line(cx.scene, subject, (b.x + 150.0, ty));
            cx.scene.pop_clip();
            cx.scene
                .push_clip(Rect::new(b.x + b.w - 150.0, y, 140.0, ROW));
            cx.text
                .paint_line(cx.scene, author, (b.x + b.w - 150.0, ty));
            cx.scene.pop_clip();
        }
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        if let Event::MouseDown { pos, .. } = event {
            let b = cx.bounds();
            let i = ((pos.1 - b.y) / ROW).floor();
            let me = cx.id();
            cx.focus(me);
            let n = self.model.borrow().rows.len();
            if i >= 0.0 && (i as usize) < n {
                self.model.borrow_mut().selected = i as usize;
                cx.set_needs_display();
            }
            return true;
        }
        matches!(event, Event::MouseUp { .. } | Event::MouseDragged { .. })
    }

    fn perform(&mut self, cx: &mut EventCx, action: &Action) -> bool {
        let mut m = self.model.borrow_mut();
        let n = m.rows.len();
        if n == 0 {
            return false;
        }
        if *action == actions::MOVE_DOWN {
            m.selected = (m.selected + 1).min(n - 1);
        } else if *action == actions::MOVE_UP {
            m.selected = m.selected.saturating_sub(1);
        } else {
            return false;
        }
        cx.set_needs_display();
        true
    }

    fn validate(&self, action: &Action) -> bool {
        *action == actions::MOVE_DOWN || *action == actions::MOVE_UP
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::List);
        cx.node.set_label("Commits to rebase");
    }

    oxide_ui::impl_as_any!();
}

/// A button's ask.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ask {
    Set(&'static str),
    Reword,
    Up,
    Down,
    Reset,
}

/// The rebase dialog open.
pub struct RebaseDialog {
    pub overlay: WidgetId,
    choice: Rc<Cell<Option<usize>>>,
    model: Rc<RefCell<Model>>,
    asks: Rc<RefCell<Vec<Ask>>>,
    list: Rc<Cell<Option<WidgetId>>>,
    reword: Option<(MessageDialog, usize)>,
    pub base: Option<String>,
    /// Rebase… with `--onto` (S15): the commits after `base` go onto
    /// this instead.
    pub onto: Option<String>,
}

impl RebaseDialog {
    /// For `commits` (oldest first) after `base`, on `branch`.
    pub fn show(
        tree: &mut WidgetTree,
        branch: &str,
        base: Option<String>,
        commits: &[oxide_vcs::Commit],
    ) -> Self {
        let rows = rows_for(commits);
        let model = Rc::new(RefCell::new(Model {
            original: rows.clone(),
            rows,
            selected: 0,
            dirty: true,
        }));
        let asks: Rc<RefCell<Vec<Ask>>> = Rc::default();
        let list: Rc<Cell<Option<WidgetId>>> = Rc::default();
        let (m, a, l) = (model.clone(), asks.clone(), list.clone());
        let title = format!(
            "Rebasing {} commit{} on {branch}",
            commits.len(),
            if commits.len() == 1 { "" } else { "s" }
        );
        let (overlay, choice) = Dialog::show_with(
            tree,
            &title,
            &[],
            Some(Box::new(move |tree: &mut WidgetTree, body: WidgetId| {
                let bar = tree.add_child(
                    body,
                    Panel::new(Style {
                        flex_direction: FlexDirection::Row,
                        align_items: AlignItems::CENTER,
                        gap: oxide_ui::kit::taffy::Size {
                            width: LengthPercentage::length(6.0),
                            height: LengthPercentage::length(0.0),
                        },
                        ..Default::default()
                    }),
                );
                for (title, ask) in [
                    ("Pick", Ask::Set("pick")),
                    ("Edit", Ask::Set("edit")),
                    ("Reword…", Ask::Reword),
                    ("Squash", Ask::Set("squash")),
                    ("Fixup", Ask::Set("fixup")),
                    ("Drop", Ask::Set("drop")),
                    ("Up", Ask::Up),
                    ("Down", Ask::Down),
                    ("Reset", Ask::Reset),
                ] {
                    let a = a.clone();
                    tree.add_child(
                        bar,
                        Button::new(title).on_click(move |_| a.borrow_mut().push(ask)),
                    );
                }
                let frame = tree.add_child(
                    body,
                    Panel::new(Style {
                        size: oxide_ui::kit::taffy::Size {
                            width: Dimension::length(640.0),
                            height: Dimension::length(300.0),
                        },
                        ..Default::default()
                    })
                    .focus_frame(),
                );
                let (_, doc) = oxide_ui::kit::widgets::scroll_view(tree, frame, Style::default());
                let id = tree.add_child(
                    doc,
                    RebaseList {
                        model: m,
                        shaped: Vec::new(),
                    },
                );
                tree.set_focus(Some(id));
                l.set(Some(id));
            })),
            &["Start Rebasing", "Cancel"],
            0,
            1,
        );
        Self {
            overlay,
            choice,
            model,
            asks,
            list,
            reword: None,
            base,
            onto: None,
        }
    }

    fn changed(&self, tree: &mut WidgetTree) {
        self.model.borrow_mut().dirty = true;
        if let Some(l) = self.list.get() {
            let f = tree.frame(l);
            tree.invalidate(f);
            tree.set_needs_layout();
        }
    }

    fn apply(&mut self, tree: &mut WidgetTree, ask: Ask) {
        let mut m = self.model.borrow_mut();
        if m.rows.is_empty() {
            return;
        }
        let k = m.at(m.selected);
        match ask {
            Ask::Set(w) => {
                m.rows[k].action = match w {
                    "edit" => RebaseAction::Edit,
                    "squash" => RebaseAction::Squash,
                    "fixup" => RebaseAction::Fixup,
                    "drop" => RebaseAction::Drop,
                    _ => RebaseAction::Pick,
                };
            }
            Ask::Up if m.selected > 0 => {
                // Up the list is later in the rebase.
                m.rows.swap(k, k + 1);
                m.selected -= 1;
            }
            Ask::Down if k > 0 => {
                m.rows.swap(k, k - 1);
                m.selected += 1;
            }
            Ask::Reset => {
                m.rows = m.original.clone();
                m.selected = 0;
            }
            Ask::Reword => {
                let message = match &m.rows[k].action {
                    RebaseAction::Reword(msg) => msg.clone(),
                    _ => m.rows[k].message.clone(),
                };
                drop(m);
                let d = MessageDialog::show(tree, "Reword", &message, "OK");
                self.reword = Some((d, k));
                return;
            }
            _ => {}
        }
        drop(m);
        self.changed(tree);
    }

    /// Each frame: the buttons' asks; the steps once Start Rebasing is
    /// pressed (`Some(None)`: cancelled). Squashing the oldest is refused
    /// with a message, the dialog staying.
    pub fn sync(&mut self, tree: &mut WidgetTree) -> Option<Result<Option<Vec<Step>>, String>> {
        if let Some((d, k)) = self.reword.as_mut() {
            match d.sync(tree) {
                Some(Some(msg)) => {
                    let k = *k;
                    self.model.borrow_mut().rows[k].action = RebaseAction::Reword(msg);
                    self.reword = None;
                    self.changed(tree);
                }
                Some(None) => self.reword = None,
                None => {}
            }
            return None;
        }
        let asks: Vec<Ask> = self.asks.borrow_mut().drain(..).collect();
        for a in asks {
            self.apply(tree, a);
        }
        let c = self.choice.take()?;
        if c != 0 {
            tree.close_overlay(self.overlay);
            return Some(Ok(None));
        }
        let rows = self.model.borrow().rows.clone();
        match steps(&rows) {
            Ok(s) => {
                tree.close_overlay(self.overlay);
                Some(Ok(Some(s)))
            }
            Err(e) => Some(Err(e)),
        }
    }

    /// Select the row showing `id` and press `title`'s button (tests).
    #[cfg(test)]
    pub fn press_for_tests(&mut self, tree: &mut WidgetTree, id: &str, ask: &str) {
        {
            let mut m = self.model.borrow_mut();
            let k = m.rows.iter().position(|r| r.id == id).unwrap();
            m.selected = m.rows.len() - 1 - k;
        }
        let a = match ask {
            "up" => Ask::Up,
            "down" => Ask::Down,
            "reset" => Ask::Reset,
            w => Ask::Set(match w {
                "edit" => "edit",
                "squash" => "squash",
                "fixup" => "fixup",
                "drop" => "drop",
                _ => "pick",
            }),
        };
        self.apply(tree, a);
    }

    /// The rows' ids and actions, oldest first (tests).
    #[cfg(test)]
    pub fn rows_for_tests(&self) -> Vec<(String, RebaseAction)> {
        self.model
            .borrow()
            .rows
            .iter()
            .map(|r| (r.id.clone(), r.action.clone()))
            .collect()
    }

    /// Start Rebasing pressed (tests).
    #[cfg(test)]
    pub fn start_for_tests(&self) {
        self.choice.set(Some(0));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn commit(id: &str, subject: &str) -> oxide_vcs::Commit {
        oxide_vcs::Commit {
            id: id.into(),
            parents: Vec::new(),
            author: "T".into(),
            email: String::new(),
            time: 0,
            offset: 0,
            summary: subject.into(),
            message: subject.into(),
            change: None,
        }
    }

    /// `fixup!` and `squash!` commits go under their targets; steps join
    /// squashes' messages and refuse squashing the oldest.
    #[test]
    fn autosquash_and_steps() {
        let rows = rows_for(&[
            commit("a", "add a"),
            commit("b", "add b"),
            commit("c", "fixup! add a"),
            commit("d", "squash! add a"),
        ]);
        let got: Vec<(&str, RebaseAction)> = rows
            .iter()
            .map(|r| (r.id.as_str(), r.action.clone()))
            .collect();
        assert_eq!(
            got,
            [
                ("a", RebaseAction::Pick),
                ("c", RebaseAction::Fixup),
                ("d", RebaseAction::Squash),
                ("b", RebaseAction::Pick)
            ]
        );
        assert_eq!(
            steps(&rows).unwrap(),
            [
                Step::Pick("a".into()),
                Step::Fixup("c".into()),
                Step::Squash("d".into(), Some("add a\n\nsquash! add a".into())),
                Step::Pick("b".into()),
            ]
        );
        let mut bad = rows.clone();
        bad[0].action = RebaseAction::Squash;
        assert!(steps(&bad).is_err());
        // A dropped oldest: the next can't be squashed either.
        let mut bad = rows;
        bad[0].action = RebaseAction::Drop;
        assert!(steps(&bad).is_err());
    }
}
