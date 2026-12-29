//! Changes rewritten from the log, in a system that can rewrite any of
//! them (ADR 0028; `oxide_vcs::Rewriting`): the rows of a change's menu
//! and of its files', and the dialogs they lead to. Changes after a
//! rewritten one go along, and what conflicts keeps its conflict, so
//! nothing stops part way, unlike Git's (`history_op`).

use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;

use oxide_ui::hstack;
use oxide_ui::kit::view::{
    self, Component, State, View, ViewCx, ViewExt, label, picker, text_field,
};
use oxide_ui::kit::widgets::Dialog;
use oxide_ui::kit::{WidgetId, WidgetTree};
use oxide_ui::vstack;
use oxide_vcs::{Commit, Moved, NewBranch, Place, Ref, RefKind, Repository, Rewriting};

use crate::log::CommitOp;
use crate::{HistoryDialog, HistoryEdit, HistoryThen, Workbench};

const NONE: &str = "This version control system can't rewrite its history";

fn rewriting(repo: &dyn Repository) -> Result<&dyn Rewriting, String> {
    repo.rewriting().ok_or_else(|| NONE.to_string())
}

/// What a change's menu in the log asks for. Changes are named by their
/// commits' ids.
#[derive(Clone, Debug, PartialEq)]
pub enum ChangeOp {
    /// The changes' own ids, oldest first.
    CopyId(Vec<String>),
    /// The Conflicts dialog, for the change's own.
    Resolve(String),
    Edit(String),
    /// A new change on these, newest first: a merge, of several.
    StartOn(Vec<String>),
    Describe(String),
    SquashDown(String),
    /// Into the oldest; oldest first, as those below.
    Squash(Vec<String>),
    SquashInto(Vec<String>),
    Rebase(Vec<String>),
    Duplicate(Vec<String>),
    /// Newest first.
    Reverse(Vec<String>),
    Abandon(Vec<String>),
    MoveBranch(String),
}

impl ChangeOp {
    /// A commit it's about.
    pub fn commit(&self) -> Option<&str> {
        match self {
            ChangeOp::CopyId(ids)
            | ChangeOp::StartOn(ids)
            | ChangeOp::Squash(ids)
            | ChangeOp::SquashInto(ids)
            | ChangeOp::Rebase(ids)
            | ChangeOp::Duplicate(ids)
            | ChangeOp::Reverse(ids)
            | ChangeOp::Abandon(ids) => ids.first().map(String::as_str),
            ChangeOp::Resolve(id)
            | ChangeOp::Edit(id)
            | ChangeOp::Describe(id)
            | ChangeOp::SquashDown(id)
            | ChangeOp::MoveBranch(id) => Some(id),
        }
    }
}

/// A row of a menu; `None`: a separator. One without an op is grey.
pub(crate) type Row = Option<(&'static str, Option<ChangeOp>)>;

/// The menu's rows for the changes `selected`, newest first; `loaded` has
/// those they're on, if the log does.
pub(crate) fn rows(selected: &[&Commit], loaded: &[Commit]) -> Vec<Row> {
    let ids: Vec<String> = selected.iter().map(|c| c.id.clone()).collect();
    let oldest_first: Vec<String> = ids.iter().rev().cloned().collect();
    let changes = || selected.iter().filter_map(|c| c.change.as_ref());
    let fixed = |id: &String| {
        let found = loaded.iter().find(|c| c.id == *id);
        found.is_some_and(|c| c.change.as_ref().is_some_and(|c| c.fixed))
    };
    let free = !ids.is_empty() && changes().all(|c| !c.fixed);
    let one = match selected {
        [one] => Some(*one),
        _ => None,
    };
    let current = changes().any(|c| c.current);
    let merges = selected.iter().any(|c| c.parents.len() > 1);
    let of_one = |ok: bool, op: fn(String) -> ChangeOp| {
        let one = one.filter(|_| ok)?;
        Some(op(one.id.clone()))
    };
    let when = |ok: bool, op: ChangeOp| ok.then_some(op);
    let down = one.is_some_and(|c| c.parents.len() == 1 && !fixed(&c.parents[0]));
    let start = match one {
        Some(_) => "New Change on This",
        None => "New Merge of These",
    };
    let mut rows = vec![
        Some((
            "Copy Change ID",
            when(!ids.is_empty(), ChangeOp::CopyId(oldest_first.clone())),
        )),
        None,
        Some(("Edit Change", of_one(free && !current, ChangeOp::Edit))),
        Some((start, when(!ids.is_empty(), ChangeOp::StartOn(ids.clone())))),
        None,
        Some(("Describe\u{2026}", of_one(free, ChangeOp::Describe))),
        match one {
            Some(_) => Some((
                "Squash into the Change Before\u{2026}",
                of_one(free && down, ChangeOp::SquashDown),
            )),
            None => Some((
                "Squash Changes\u{2026}",
                when(
                    free && !merges && ids.len() > 1,
                    ChangeOp::Squash(oldest_first.clone()),
                ),
            )),
        },
        Some((
            "Squash Into\u{2026}",
            when(free && !merges, ChangeOp::SquashInto(oldest_first.clone())),
        )),
        Some((
            "Rebase\u{2026}",
            when(free, ChangeOp::Rebase(oldest_first.clone())),
        )),
        Some((
            "Duplicate\u{2026}",
            when(!ids.is_empty(), ChangeOp::Duplicate(oldest_first.clone())),
        )),
        Some((
            "Revert with a New Change",
            when(!merges && !current, ChangeOp::Reverse(ids.clone())),
        )),
        Some(("Abandon", when(free, ChangeOp::Abandon(oldest_first)))),
        None,
        Some((
            "Move a Branch Here\u{2026}",
            of_one(true, ChangeOp::MoveBranch),
        )),
    ];
    // Only where there are any.
    if changes().any(|c| c.conflict) {
        let resolve = of_one(free, ChangeOp::Resolve);
        rows.splice(2..2, [Some(("Resolve Conflicts\u{2026}", resolve)), None]);
    }
    rows
}

/// What's done with some files of a change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FileOp {
    ToCurrent,
    Into,
    Extract,
    Drop,
}

/// The rows for a change's files.
pub(crate) const FILE_OPS: [(FileOp, &str); 4] = [
    (
        FileOp::ToCurrent,
        "Move Selected Changes to the Current Change",
    ),
    (FileOp::Into, "Move Selected Changes Into\u{2026}"),
    (
        FileOp::Extract,
        "Extract Selected Changes to a New Change\u{2026}",
    ),
    (FileOp::Drop, "Drop Selected Changes"),
];

impl FileOp {
    /// Whether it can be done with `commit`'s files.
    pub fn can(self, commit: &Commit) -> bool {
        let Some(change) = &commit.change else {
            return false;
        };
        !change.fixed && commit.parents.len() < 2 && !(self == FileOp::ToCurrent && change.current)
    }
}

/// What a message is for.
pub(crate) enum Edit {
    Describe(String),
    /// The changes, and the one they go into.
    Squash(Vec<String>, String),
    Extract(String, Vec<PathBuf>),
}

/// What a question leads to.
pub(crate) enum Then {
    Abandon(Vec<String>),
    DropFiles(String, Vec<PathBuf>),
}

/// What a place is asked for.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Wanted {
    Rebase(Vec<String>),
    Duplicate(Vec<String>),
    SquashInto(Vec<String>),
    MoveFiles(String, Vec<PathBuf>),
}

impl Wanted {
    /// The dialog's title and its button.
    fn title(&self) -> (&'static str, &'static str) {
        match self {
            Wanted::Rebase(_) => ("Rebase Changes", "Rebase"),
            Wanted::Duplicate(_) => ("Duplicate Changes", "Duplicate"),
            Wanted::SquashInto(_) => ("Squash Into", "Next"),
            Wanted::MoveFiles(..) => ("Move Selected Changes", "Move"),
        }
    }

    /// Whether what's chosen is rewritten: only what can be is offered.
    fn rewrites(&self) -> bool {
        matches!(self, Wanted::SquashInto(_) | Wanted::MoveFiles(..))
    }

    fn ids(&self) -> &[String] {
        match self {
            Wanted::Rebase(ids) | Wanted::Duplicate(ids) | Wanted::SquashInto(ids) => ids,
            Wanted::MoveFiles(id, _) => std::slice::from_ref(id),
        }
    }
}

/// A place offered: the commit's id, and what it's called.
pub(crate) type Offered = Vec<(String, String)>;

/// The most changes offered: older ones are found through a branch.
const OFFERED: usize = 500;

/// The places for `wanted`: branches, then changes, newest first.
fn offered(wanted: &Wanted, commits: &[Commit], refs: &[Ref]) -> Offered {
    let ok = |c: &Commit| {
        let change = c.change.as_ref();
        !wanted.ids().contains(&c.id)
            && change
                .is_some_and(|change| !wanted.rewrites() || (!change.fixed && c.parents.len() < 2))
    };
    let mut out = Vec::new();
    if !wanted.rewrites() {
        for kind in [RefKind::Local, RefKind::Remote] {
            for r in refs.iter().filter(|r| r.kind == kind) {
                if let Some(c) = commits.iter().find(|c| c.id == r.commit && ok(c)) {
                    out.push((c.id.clone(), format!("{}: {}", r.name, c.summary)));
                }
            }
        }
    }
    for c in commits.iter().filter(|c| ok(c)).take(OFFERED) {
        let current = c.change.as_ref().is_some_and(|c| c.current);
        let mark = if current { " (current)" } else { "" };
        out.push((
            c.id.clone(),
            format!("{} {}{mark}", c.shown_id(), c.summary),
        ));
    }
    out
}

/// Those whose names have every word of `filter`.
fn found(offered: &Offered, filter: &str) -> Offered {
    let words: Vec<String> = filter.split_whitespace().map(str::to_lowercase).collect();
    let has = |name: &str| {
        let name = name.to_lowercase();
        words.iter().all(|w| name.contains(w))
    };
    offered.iter().filter(|(_, n)| has(n)).cloned().collect()
}

#[derive(Clone, Copy)]
struct Fields {
    moved: State<String>,
    side: State<String>,
    filter: State<String>,
    at: State<String>,
}

#[derive(Clone)]
struct PlaceForm {
    /// What's moved, as a line of text.
    what: String,
    wanted: Wanted,
    offered: Rc<Offered>,
    fields: Rc<Cell<Option<Fields>>>,
}

impl PartialEq for PlaceForm {
    fn eq(&self, o: &Self) -> bool {
        Rc::ptr_eq(&self.fields, &o.fields)
    }
}

fn options(of: &[(&str, &str)]) -> Vec<(String, String)> {
    let pair = |(v, t): &(&str, &str)| (v.to_string(), t.to_string());
    of.iter().map(pair).collect()
}

fn explain(side: &str) -> &'static str {
    match side {
        "after" => "What's after that change now goes on top of what's put there.",
        "before" => "That change, and what's after it, goes on top of what's put there.",
        _ => "This starts a new line there: what's on that change already stays as it is.",
    }
}

const WIDE: f32 = 440.0;

impl Component for PlaceForm {
    fn body(&self, cx: &mut ViewCx) -> impl View {
        let fields = Fields {
            moved: cx.state(|| "alone".to_string()),
            side: cx.state(|| "on".to_string()),
            filter: cx.state(String::new),
            at: cx.state(String::new),
        };
        self.fields.set(Some(fields));
        let places = found(&self.offered, &fields.filter.get());
        let several = self.wanted.ids().len() > 1;
        let moved = matches!(self.wanted, Wanted::Rebase(_)).then(|| {
            let of = match several {
                false => options(&[
                    ("alone", "Only this change"),
                    ("later", "It and what's after it"),
                    ("line", "The whole line it's on"),
                ]),
                true => options(&[
                    ("alone", "Only these changes"),
                    ("later", "They and what's after them"),
                    ("line", "The whole lines they're on"),
                ]),
            };
            hstack![
                label("Move").size(12.0).secondary().frame(Some(60.0), None),
                picker(of, fields.moved).width(260.0),
            ]
            .spacing(8.0)
        });
        let side = (!self.wanted.rewrites()).then(|| {
            let of = options(&[
                ("on", "On top of"),
                ("after", "Right after"),
                ("before", "Right before"),
            ]);
            hstack![
                label("Put").size(12.0).secondary().frame(Some(60.0), None),
                picker(of, fields.side).width(260.0),
            ]
            .spacing(8.0)
        });
        let none = places.is_empty();
        vstack![
            label(self.what.clone()).wrap(),
            moved,
            side,
            text_field("Filter by branch, ID or description", fields.filter).width(WIDE),
            (!none).then(|| picker(places, fields.at).width(WIDE)),
            none.then(|| label("No changes match").size(12.0).secondary()),
            (!self.wanted.rewrites()).then(|| label(explain(&fields.side.get()))
                .size(12.0)
                .secondary()
                .wrap()),
        ]
        .spacing(10.0)
        .padding(4.0)
        .frame(Some(WIDE + 8.0), None)
    }
}

/// Where changes go: asked for in a dialog.
pub(crate) struct PlaceDialog {
    overlay: WidgetId,
    choice: Rc<Cell<Option<usize>>>,
    form: PlaceForm,
}

impl PlaceDialog {
    fn show(tree: &mut WidgetTree, wanted: Wanted, what: String, offered: Offered) -> Self {
        let (title, ok) = wanted.title();
        let form = PlaceForm {
            what,
            wanted,
            offered: Rc::new(offered),
            fields: Rc::default(),
        };
        let f = form.clone();
        let body = move |tree: &mut WidgetTree, body: WidgetId| {
            view::hosting(tree, body, f);
        };
        let buttons = [ok, "Cancel"];
        let (overlay, choice) =
            Dialog::show_with(tree, title, &[], Some(Box::new(body)), &buttons, 0, 1);
        Self {
            overlay,
            choice,
            form,
        }
    }

    /// The place chosen: the picker shows the first of those found until
    /// another of them is.
    fn place(&self) -> Option<(Moved, Place)> {
        let fields = self.form.fields.get()?;
        let places = found(&self.form.offered, &fields.filter.get());
        let at = fields.at.get();
        let at = places
            .iter()
            .find(|(id, _)| *id == at)
            .or(places.first())?
            .0
            .clone();
        let moved = match fields.moved.get().as_str() {
            "later" => Moved::WithLater,
            "line" => Moved::Line,
            _ => Moved::Alone,
        };
        Some((
            moved,
            match fields.side.get().as_str() {
                "after" => Place::After(at),
                "before" => Place::Before(at),
                _ => Place::On(at),
            },
        ))
    }

    /// Each frame: what was asked for and the answer (`None`: canceled),
    /// once there's one.
    #[allow(clippy::type_complexity)]
    pub fn sync(&mut self, tree: &mut WidgetTree) -> Option<(Wanted, Option<(Moved, Place)>)> {
        let place = self.place();
        Dialog::set_default_enabled(tree, self.overlay, place.is_some());
        let chosen = self.choice.take()?;
        if chosen == 0 && place.is_none() {
            return None;
        }
        tree.close_overlay(self.overlay);
        Some((self.form.wanted.clone(), place.filter(|_| chosen == 0)))
    }

    /// Fields set and the button pressed (tests).
    #[cfg(test)]
    pub fn answer_for_tests(&self, moved: &str, side: &str, filter: &str) {
        let fields = self.form.fields.get().unwrap();
        fields.moved.set(moved.into());
        fields.side.set(side.into());
        fields.filter.set(filter.into());
        self.choice.set(Some(0));
    }
}

/// "“Sort notes by name”", or "3 changes".
fn named(commits: &[Commit], ids: &[String]) -> String {
    match ids {
        [id] => match commits.iter().find(|c| c.id == *id) {
            Some(c) => format!("\u{201c}{}\u{201d}", c.summary),
            None => "The change".into(),
        },
        ids => format!("{} changes", ids.len()),
    }
}

/// The descriptions of `ids`, in their order, as one.
fn joined(commits: &[Commit], ids: &[String]) -> String {
    let mut out: Vec<&str> = Vec::new();
    for id in ids {
        let found = commits.iter().find(|c| c.id == *id);
        let text = found.map_or("", |c| c.message.trim_end());
        if !text.is_empty() && !out.contains(&text) {
            out.push(text);
        }
    }
    out.join("\n\n")
}

fn count(n: usize, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}

impl Workbench {
    /// The log's commits of the repository in use, and its branches.
    fn log_here(&mut self, tree: &mut WidgetTree) -> (Vec<Commit>, Vec<Ref>) {
        let (mut commits, refs) = self.git_log.loaded(tree);
        if let Some(root) = &self.history_root {
            commits.retain(|c| self.git.commit_root(&c.id).as_ref() == Some(root));
        }
        (commits, refs)
    }

    fn rewrite(
        &mut self,
        tree: &mut WidgetTree,
        title: &str,
        op: impl FnOnce(&dyn Rewriting) -> Result<String, String> + Send + 'static,
    ) {
        let root = self.rewrites_in(tree);
        self.git
            .run_repo(&root, title, move |repo| op(rewriting(repo)?));
    }

    /// [`rewrite`](Self::rewrite), and once it's done, `said` in a
    /// notification with Undo.
    fn rewrite_undoably(
        &mut self,
        tree: &mut WidgetTree,
        title: &str,
        said: String,
        op: impl FnOnce(&dyn Rewriting) -> Result<String, String> + Send + 'static,
    ) {
        let root = self.rewrites_in(tree);
        self.run_undoable(&root, title, said, move |repo| op(rewriting(repo)?));
    }

    /// The repository to rewrite, with what's typed in the current change.
    fn rewrites_in(&mut self, tree: &mut WidgetTree) -> PathBuf {
        self.save_everything(tree);
        let root = self.history_root.clone();
        root.unwrap_or_else(|| self.root_dir.clone())
    }

    /// Do what takes something out of the history: at once if it can be
    /// undone, else once the question is answered.
    fn ask_or_do(&mut self, tree: &mut WidgetTree, [title, ask, ok]: [&str; 3], then: Then) {
        let root = self.history_root.clone();
        let root = root.unwrap_or_else(|| self.root_dir.clone());
        let repo = self.git.repository(&root);
        if repo.is_some_and(|r| r.operations().is_some()) {
            return self.change_confirmed(tree, then);
        }
        self.history_ask(tree, title, ask, ok, HistoryThen::Change(then));
    }

    /// A row of a change's menu.
    pub(crate) fn change_op(&mut self, tree: &mut WidgetTree, op: ChangeOp) {
        match op {
            ChangeOp::CopyId(ids) => {
                let (commits, _) = self.log_here(tree);
                let id = |id: &String| {
                    let found = commits.iter().find(|c| c.id == *id)?;
                    Some(found.change.as_ref()?.id.clone())
                };
                let ids: Vec<String> = ids.iter().filter_map(id).collect();
                oxide_ui::clipboard::set(&ids.join(" "));
                self.notice = Some(match ids.len() {
                    1 => "Change ID copied".into(),
                    n => format!("{n} change IDs copied"),
                });
            }
            ChangeOp::Resolve(id) => {
                let root = self.history_root.clone();
                let root = root.unwrap_or_else(|| self.root_dir.clone());
                self.save_everything(tree);
                self.conflicts_of = Some(crate::conflicts::Kept { root, id });
                self.list_conflicts();
            }
            ChangeOp::Edit(id) => self.rewrite(tree, "Edit Change", move |r| r.edit(&id)),
            ChangeOp::StartOn(ids) => {
                self.rewrite(tree, "New Change on This", move |r| r.start_on(&ids));
            }
            ChangeOp::Describe(id) => {
                let (commits, _) = self.log_here(tree);
                let text = joined(&commits, std::slice::from_ref(&id));
                self.change_message(tree, "Describe Change", &text, Edit::Describe(id));
            }
            ChangeOp::SquashDown(id) => {
                let (commits, _) = self.log_here(tree);
                let found = commits.iter().find(|c| c.id == id);
                let Some(into) = found.and_then(|c| c.parents.first().cloned()) else {
                    self.notice = Some("The log no longer has this change".into());
                    return;
                };
                self.squash_into(tree, &commits, vec![id], into);
            }
            ChangeOp::Squash(mut ids) => {
                let (commits, _) = self.log_here(tree);
                let into = ids.remove(0);
                self.squash_into(tree, &commits, ids, into);
            }
            ChangeOp::SquashInto(ids) => self.ask_place(tree, Wanted::SquashInto(ids)),
            ChangeOp::Rebase(ids) => self.ask_place(tree, Wanted::Rebase(ids)),
            ChangeOp::Duplicate(ids) => self.ask_place(tree, Wanted::Duplicate(ids)),
            ChangeOp::Reverse(ids) => {
                self.rewrite(tree, "Revert", move |r| r.reverse(&ids));
            }
            ChangeOp::Abandon(ids) => {
                let (commits, _) = self.log_here(tree);
                let ask = format!(
                    "Take {} out of the history? What's after goes on what's before.",
                    named(&commits, &ids)
                );
                self.ask_or_do(
                    tree,
                    ["Abandon Changes", &ask, "Abandon"],
                    Then::Abandon(ids),
                );
            }
            ChangeOp::MoveBranch(id) => self.ask_branch_here(tree, id),
        }
    }

    /// Move a Branch Here…: which.
    fn ask_branch_here(&mut self, tree: &mut WidgetTree, id: String) {
        use oxide_ui::kit::widgets::MenuRow;
        let root = self.history_root.clone();
        let root = root.unwrap_or_else(|| self.root_dir.clone());
        let branches = self.git.branches_of(&root).cloned().unwrap_or_default();
        if branches.local.is_empty() {
            self.notice = Some("There are no branches: make one with New Branch\u{2026}".into());
            return;
        }
        let mut acts = Vec::new();
        let mut entries = Vec::new();
        for name in branches.local {
            entries.push(MenuRow::new(name.clone(), acts.len()).into());
            let op = CommitOp::BranchTo {
                name,
                id: id.clone(),
            };
            acts.push(crate::CtxAct::Commit(op));
        }
        let at = self.git_log.menu_at(tree);
        self.show_ctx_menu(tree, entries, acts, at);
    }

    /// A branch put at a commit.
    pub(crate) fn branch_to(&mut self, name: String, id: String) {
        let root = self.history_root.clone();
        let root = root.unwrap_or_else(|| self.root_dir.clone());
        let title = format!("Move branch {name}");
        self.git.run_branches(&root, &title, move |branches| {
            let made = branches.create(&NewBranch {
                name,
                from: Some(id),
                checkout: false,
                overwrite: true,
            });
            made.map(|_| String::new())
        });
    }

    /// "Abandoned “About it”".
    fn said(&mut self, tree: &mut WidgetTree, done: &str, ids: &[String]) -> String {
        let (commits, _) = self.log_here(tree);
        format!("{done} {}", named(&commits, ids))
    }

    fn said_of_files(&mut self, tree: &mut WidgetTree, done: &str, id: &str, n: usize) -> String {
        let of = self.said(tree, "of", &[id.to_string()]);
        format!("{done} the changes to {} {of}", count(n, "file"))
    }

    fn squash_into(
        &mut self,
        tree: &mut WidgetTree,
        commits: &[Commit],
        ids: Vec<String>,
        into: String,
    ) {
        let all: Vec<String> = [std::slice::from_ref(&into), &ids[..]].concat();
        let text = joined(commits, &all);
        self.change_message(tree, "Squash Changes", &text, Edit::Squash(ids, into));
    }

    /// A description to edit: it may be empty.
    fn change_message(&mut self, tree: &mut WidgetTree, title: &str, text: &str, edit: Edit) {
        self.history_message(tree, title, text, HistoryEdit::Change(edit));
        if let Some(HistoryDialog::Message(d, _)) = &mut self.history_dialog {
            d.may_be_empty = true;
        }
    }

    fn ask_place(&mut self, tree: &mut WidgetTree, wanted: Wanted) {
        let (commits, refs) = self.log_here(tree);
        let offered = offered(&wanted, &commits, &refs);
        if offered.is_empty() {
            self.notice = Some("There's no other change it could go to".into());
            return;
        }
        let what = match &wanted {
            Wanted::MoveFiles(id, files) => format!(
                "{} of {}",
                count(files.len(), "file"),
                named(&commits, std::slice::from_ref(id))
            ),
            wanted => named(&commits, wanted.ids()),
        };
        let dialog = PlaceDialog::show(tree, wanted, what, offered);
        self.history_dialog = Some(HistoryDialog::Place(dialog));
    }

    /// A place chosen.
    pub(crate) fn placed(
        &mut self,
        tree: &mut WidgetTree,
        wanted: Wanted,
        moved: Moved,
        to: Place,
    ) {
        match wanted {
            Wanted::Rebase(ids) => {
                let said = self.said(tree, "Rebased", &ids);
                self.rewrite_undoably(tree, "Rebase", said, move |r| r.rebase(&ids, moved, &to));
            }
            Wanted::Duplicate(ids) => {
                self.rewrite(tree, "Duplicate", move |r| r.duplicate(&ids, &to));
            }
            Wanted::SquashInto(ids) => {
                let (commits, _) = self.log_here(tree);
                self.squash_into(tree, &commits, ids, to.at().to_string());
            }
            Wanted::MoveFiles(id, files) => {
                let said = self.said_of_files(tree, "Moved", &id, files.len());
                self.rewrite_undoably(tree, "Move Changes", said, move |r| {
                    r.move_files(&id, &files, to.at())
                });
            }
        }
    }

    /// A description accepted.
    pub(crate) fn change_described(&mut self, tree: &mut WidgetTree, edit: Edit, text: String) {
        match edit {
            Edit::Describe(id) => {
                self.rewrite(tree, "Describe", move |r| r.reword(&id, &text));
            }
            Edit::Squash(ids, into) => {
                let said = self.said(tree, "Squashed", &ids);
                self.rewrite_undoably(tree, "Squash", said, move |r| {
                    r.squash_into(&ids, &into, &text)
                });
            }
            Edit::Extract(id, files) => {
                let said = self.said_of_files(tree, "Extracted", &id, files.len());
                self.rewrite_undoably(tree, "Extract Changes", said, move |r| {
                    r.extract_files(&id, &files, &text)
                });
            }
        }
    }

    /// A question answered with yes.
    pub(crate) fn change_confirmed(&mut self, tree: &mut WidgetTree, then: Then) {
        match then {
            Then::Abandon(ids) => {
                let said = self.said(tree, "Abandoned", &ids);
                self.rewrite_undoably(tree, "Abandon", said, move |r| r.drop(&ids));
            }
            Then::DropFiles(id, files) => {
                let said = self.said_of_files(tree, "Dropped", &id, files.len());
                self.rewrite_undoably(tree, "Drop Changes", said, move |r| {
                    r.drop_files(&id, &files)
                });
            }
        }
    }

    /// A row of the menu of a change's files.
    pub(crate) fn change_files(
        &mut self,
        tree: &mut WidgetTree,
        op: FileOp,
        id: String,
        files: Vec<PathBuf>,
    ) {
        self.history_root = self.git.commit_root(&id);
        let (commits, _) = self.log_here(tree);
        match op {
            FileOp::ToCurrent => {
                let current = |c: &&Commit| c.change.as_ref().is_some_and(|c| c.current);
                let Some(into) = commits.iter().find(current).map(|c| c.id.clone()) else {
                    self.notice = Some("The log doesn't show the current change".into());
                    return;
                };
                let said = self.said_of_files(tree, "Moved", &id, files.len());
                self.rewrite_undoably(tree, "Move Changes", said, move |r| {
                    r.move_files(&id, &files, &into)
                });
            }
            FileOp::Into => self.ask_place(tree, Wanted::MoveFiles(id, files)),
            FileOp::Extract => self.change_message(
                tree,
                "Extract Selected Changes to a New Change",
                "",
                Edit::Extract(id, files),
            ),
            FileOp::Drop => {
                let ask = format!(
                    "Take the changes to {} out of {}?",
                    count(files.len(), "file"),
                    named(&commits, std::slice::from_ref(&id))
                );
                self.ask_or_do(
                    tree,
                    ["Drop Selected Changes", &ask, "Drop"],
                    Then::DropFiles(id, files),
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use oxide_vcs::LogChange;

    use super::*;
    use crate::change_view::tests::{Bench, bench};

    fn change(id: &str, on: &[&str], fixed: bool) -> Commit {
        Commit {
            id: id.into(),
            parents: on.iter().map(|p| p.to_string()).collect(),
            summary: format!("About {id}"),
            change: Some(LogChange {
                id: format!("k{id}"),
                fixed,
                current: id == "d",
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    /// Only what can be done with the changes selected.
    #[test]
    fn what_a_menu_offers() {
        let log = [
            change("d", &["c"], false),
            change("m", &["c", "a"], false),
            change("c", &["b"], false),
            change("b", &["a"], false),
            change("a", &[], true),
        ];
        let on = |picked: &[usize]| -> Vec<&'static str> {
            let picked: Vec<&Commit> = picked.iter().map(|i| &log[*i]).collect();
            let rows = rows(&picked, &log).into_iter().flatten();
            let on = rows.filter(|(_, op)| op.is_some());
            on.map(|(title, _)| title.trim_end_matches('\u{2026}'))
                .collect()
        };
        assert_eq!(
            on(&[2]),
            [
                "Copy Change ID",
                "Edit Change",
                "New Change on This",
                "Describe",
                "Squash into the Change Before",
                "Squash Into",
                "Rebase",
                "Duplicate",
                "Revert with a New Change",
                "Abandon",
                "Move a Branch Here"
            ]
        );
        let current = on(&[0]);
        assert!(!current.contains(&"Edit Change") && current.contains(&"Rebase"));
        assert!(!on(&[3]).contains(&"Squash into the Change Before"));
        assert_eq!(
            on(&[4]),
            [
                "Copy Change ID",
                "New Change on This",
                "Duplicate",
                "Revert with a New Change",
                "Move a Branch Here"
            ]
        );
        let merge = on(&[1]);
        assert!(merge.contains(&"Rebase") && !merge.iter().any(|t| t.starts_with("Squash")));
        assert_eq!(
            on(&[2, 3]),
            [
                "Copy Change ID",
                "New Merge of These",
                "Squash Changes",
                "Squash Into",
                "Rebase",
                "Duplicate",
                "Revert with a New Change",
                "Abandon"
            ]
        );
        assert!(!on(&[2, 4]).contains(&"Rebase"), "one of them is fixed");
        let mut conflicted = change("x", &["a"], false);
        conflicted.change.as_mut().unwrap().conflict = true;
        let titles = |picked: &[&Commit]| -> Vec<_> {
            let rows = rows(picked, &log).into_iter().flatten();
            rows.map(|(t, op)| (t, op.is_some())).collect()
        };
        assert_eq!(
            titles(&[&conflicted])[1],
            ("Resolve Conflicts\u{2026}", true)
        );
        assert!(!titles(&[&conflicted, &log[2]])[1].1, "one at a time");
        assert!(
            titles(&[&log[2]])
                .iter()
                .all(|(t, _)| !t.starts_with("Resolve"))
        );
    }

    #[test]
    fn where_changes_can_go() {
        let log = [
            change("d", &["c"], false),
            change("c", &["a"], false),
            change("a", &[], true),
        ];
        let named = |name: &str, commit: &str| Ref {
            name: name.into(),
            commit: commit.into(),
            kind: RefKind::Local,
        };
        let refs = [named("mine", "c"), named("main", "a")];
        let rebase = offered(&Wanted::Rebase(vec!["c".into()]), &log, &refs);
        let names: Vec<&str> = rebase.iter().map(|(_, n)| n.as_str()).collect();
        assert_eq!(
            names,
            ["main: About a", "kd About d (current)", "ka About a"]
        );
        assert_eq!(found(&rebase, "A Main").len(), 1);
        assert_eq!(found(&rebase, "about").len(), 3);
        let squash = offered(&Wanted::SquashInto(vec!["c".into()]), &log, &refs);
        assert_eq!(squash.len(), 1, "what's fixed isn't: {squash:?}");
    }

    impl Bench {
        fn ask(&mut self, op: ChangeOp) {
            self.wb.commit_op(&mut self.tree, CommitOp::Change(op));
        }

        /// What was done, once it is.
        #[track_caller]
        fn done(&mut self) -> String {
            let told = self.told.clone();
            self.until("the change to the history", move |b| {
                b.wb.run_history_dialog(&mut b.tree);
                !told.steps.lock().unwrap().is_empty()
            });
            self.steps().join("; ")
        }

        #[track_caller]
        fn message(&mut self, text: Option<&str>) -> String {
            let Some(HistoryDialog::Message(d, _)) = &self.wb.history_dialog else {
                panic!("no message asked for: {:?}", self.wb.notice);
            };
            let was = d.text_for_tests(&mut self.tree);
            d.answer_for_tests(&mut self.tree, text.unwrap_or(&was));
            was
        }

        #[track_caller]
        fn place(&mut self, moved: &str, side: &str, filter: &str) {
            view::flush(&mut self.tree);
            let Some(HistoryDialog::Place(d)) = &self.wb.history_dialog else {
                panic!("no place asked for: {:?}", self.wb.notice);
            };
            d.answer_for_tests(moved, side, filter);
        }

        #[track_caller]
        fn yes(&mut self) {
            let Some(HistoryDialog::Ask(_, choice, _)) = &self.wb.history_dialog else {
                panic!("nothing asked: {:?}", self.wb.notice);
            };
            choice.set(Some(0));
        }
    }

    /// Each row of the menu, through its dialog, to the system.
    #[test]
    fn the_log_rewrites_changes_through_its_dialogs() {
        let mut b = bench("log");
        let window = b.wb.git_log.tool_window(
            b.wb.root_dir.clone(),
            std::rc::Rc::new(|_: &str| oxide_ui::icons::folder().clone()),
        );
        let content = (window.content)(&mut b.tree, &crate::WorkbenchHandle::default());
        let _ = content;
        b.wb.git.log();
        b.until("the log", |b| b.wb.git_log.loaded(&mut b.tree).0.len() == 4);
        let one = |id: &str| vec![id.to_string()];

        b.ask(ChangeOp::Edit("r2".into()));
        assert_eq!(b.done(), "edit r2");
        b.ask(ChangeOp::StartOn(vec!["r3".into(), "r1".into()]));
        assert_eq!(b.done(), "new on r3 r1");
        b.ask(ChangeOp::Reverse(one("r1")));
        assert_eq!(b.done(), "reverse r1");

        b.ask(ChangeOp::Describe("r2".into()));
        assert_eq!(b.message(Some("")), "About r2");
        assert_eq!(b.done(), "reword r2 \"\"", "a description may be empty");
        b.ask(ChangeOp::SquashDown("r3".into()));
        assert_eq!(b.message(None), "About r2\n\nAbout r3");
        assert_eq!(b.done(), "squash r3 into r2 \"About r2\\n\\nAbout r3\"");
        b.ask(ChangeOp::Squash(vec![
            "r2".into(),
            "r3".into(),
            "r4".into(),
        ]));
        b.message(Some("All"));
        assert_eq!(b.done(), "squash r3 r4 into r2 \"All\"");
        b.ask(ChangeOp::SquashInto(one("r2")));
        b.place("alone", "on", "current");
        b.wb.run_history_dialog(&mut b.tree);
        assert_eq!(b.message(Some("Both")), "About r4\n\nAbout r2");
        assert_eq!(b.done(), "squash r2 into r4 \"Both\"");

        b.ask(ChangeOp::Rebase(one("r2")));
        b.place("later", "before", "about r3");
        assert_eq!(b.done(), "rebase r2 WithLater Before(\"r3\")");
        b.ask(ChangeOp::Duplicate(one("r1")));
        b.place("alone", "after", "r3");
        assert_eq!(b.done(), "duplicate r1 After(\"r3\")");
        // Nowhere found: it can't be answered.
        b.ask(ChangeOp::Rebase(one("r2")));
        b.place("line", "on", "no such change");
        b.wb.run_history_dialog(&mut b.tree);
        assert!(b.wb.history_dialog.is_some());
        b.place("line", "on", "current");
        assert_eq!(b.done(), "rebase r2 Line On(\"r4\")");

        b.ask(ChangeOp::Abandon(one("r3")));
        b.yes();
        assert_eq!(b.done(), "drop r3");

        let files = vec![b.wb.root_dir.join("a.txt")];
        let of = |b: &mut Bench, op, id: &str| {
            b.wb.change_files(&mut b.tree, op, id.into(), files.clone());
        };
        of(&mut b, FileOp::ToCurrent, "r2");
        assert_eq!(b.done(), "move 1 files of r2 into r4");
        of(&mut b, FileOp::Into, "r2");
        b.place("alone", "on", "r3");
        assert_eq!(b.done(), "move 1 files of r2 into r3");
        of(&mut b, FileOp::Extract, "r2");
        b.message(Some("Apart"));
        assert_eq!(b.done(), "extract 1 files of r2 \"Apart\"");
        of(&mut b, FileOp::Drop, "r2");
        b.yes();
        assert_eq!(b.done(), "drop 1 files of r2");
    }

    /// A change's conflicts, from its menu: settled in it, with nothing on
    /// disk changed.
    #[test]
    fn a_changes_conflicts_are_settled_in_it() {
        use crate::merge::Side;
        let mut b = bench("kept");
        *b.told.kept.lock().unwrap() = Some(vec!["bin", "words.txt", "b.txt", "n.txt", "a.txt"]);
        let disk = |b: &Bench| std::fs::read_to_string(b.wb.root_dir.join("a.txt")).unwrap();
        let before = disk(&b);
        let files = |b: &Bench| {
            let d = b.wb.conflicts_dialog.as_ref();
            d.map(|d| d.files_for_tests()).unwrap_or_default()
        };
        b.ask(ChangeOp::Resolve("r2".into()));
        b.until("the dialog", |b| b.wb.conflicts_dialog.is_some());
        assert_eq!(files(&b), ["bin", "words.txt", "b.txt", "n.txt", "a.txt"]);
        let text = format!("{:?}", b.tree.accessibility("t"));
        for said in [
            "Conflicts in r2",
            "Left: \u{201c}One\u{201d}",
            "Accept Right",
            "Right: Modified",
        ] {
            assert!(text.contains(said), "{said}: {text}");
        }
        // Accept Left on the file selected, Resolve simple conflicts.
        b.wb.conflicts_dialog.as_ref().unwrap().press_for_tests(0);
        assert_eq!(b.done(), "settle bin of r2: Ours");
        b.until("the list again", |b| files(b).len() == 4);
        b.wb.conflicts_dialog.as_ref().unwrap().simple_for_tests();
        assert_eq!(b.done(), "settle words.txt of r2: \"g(a, B)\\n\"");
        b.until("the list again", |b| files(b).len() == 3);
        // Merge…: its tab, and back to the dialog once it's applied.
        b.wb.conflicts_dialog.as_ref().unwrap().press_for_tests(2);
        b.until("the merge tool", |b| !b.wb.merges.is_empty());
        assert!(b.wb.conflicts_dialog.is_none());
        let text = format!("{:?}", b.tree.accessibility("t"));
        assert!(
            text.contains("\u{201c}One\u{201d}  \u{b7}  b.txt"),
            "{text}"
        );
        b.wb.merges[0].apply_for_tests(Side::Theirs);
        assert_eq!(b.done(), "settle b.txt of r2: \"two\\n\"");
        b.until("the dialog again", |b| files(b) == ["n.txt", "a.txt"]);
        assert!(b.wb.merges.is_empty());
        // With a program of the user's: what it writes.
        #[cfg(unix)]
        {
            use crate::external_diff::{MERGE_ARGS, MERGE_ON, MERGE_PATH};
            let set = |b: &mut Bench, args: &str| {
                let values = [
                    (MERGE_ON, serde_json::json!(true)),
                    (MERGE_PATH, "cp".into()),
                    (MERGE_ARGS, args.into()),
                ];
                for (key, value) in values {
                    let here = crate::settings::Scope::Global;
                    b.wb.settings.set(key, Some(value), here);
                }
            };
            set(&mut b, "/dev/null %4");
            b.wb.conflicts_dialog.as_ref().unwrap().press_for_tests(2);
            b.until("no result", |b| {
                b.wb.notice
                    .as_ref()
                    .is_some_and(|n| n.contains("no result"))
            });
            b.until("the dialog again", |b| files(b).len() == 2);
            set(&mut b, "%2 %4");
            b.wb.conflicts_dialog.as_ref().unwrap().press_for_tests(2);
            assert_eq!(b.done(), "settle n.txt of r2: \"two\\n\"");
            b.until("the dialog again", |b| files(b) == ["a.txt"]);
        }
        assert_eq!(disk(&b), before);
        b.wb.conflicts_dialog.as_ref().unwrap().press_for_tests(1);
        let left = usize::from(cfg!(not(unix)));
        b.until("the last one settled", |b| files(b).len() == left);
        // Resolve Conflicts… is about the files on disk again.
        b.wb.open_conflicts();
        assert_eq!(b.wb.conflicts_of, None);
    }
}
