//! Git ▸ Pull…, Merge… and Rebase… (S15), IntelliJ's dialogs: what to
//! pull, merge or rebase onto, chosen from the branches, and options added
//! from **Modify options** (a menu of git's flags, each with what it does);
//! the chosen ones show as chips under the fields, each removed with its ✕.
//! Options that can't go together replace each other, as IntelliJ's do.
//! Some options bring fields of their own: Merge's `-m` a message,
//! Rebase's `--onto` the new base, and "Select another branch to rebase"
//! the branch.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use oxide_render::Rect;
use oxide_ui::kit::view::{
    self, Component, State, View, ViewCx, ViewExt, button, embed, label, picker, text_field,
};
use oxide_ui::kit::widgets::{ContextMenu, Dialog, Link, MenuEntry, MenuRow};
use oxide_ui::kit::{WidgetId, WidgetTree};
use oxide_ui::{hstack, vstack};

/// Which dialog.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpKind {
    Pull,
    Merge,
    Rebase,
}

/// An option: git's flag, what it does, and the flags it can't go with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OpOption {
    pub flag: &'static str,
    pub title: &'static str,
    pub excludes: &'static [&'static str],
}

const fn opt(
    flag: &'static str,
    title: &'static str,
    excludes: &'static [&'static str],
) -> OpOption {
    OpOption {
        flag,
        title,
        excludes,
    }
}

/// Rebase's "Select another branch to rebase" (not a flag: a field).
pub const OTHER_BRANCH: &str = "branch";
/// Rebase's interactive mode: OxIDE's own (D-663), not git's editor.
pub const INTERACTIVE: &str = "--interactive";
/// Merge's message (`-m`): a field.
pub const MESSAGE: &str = "-m";
pub const ONTO: &str = "--onto";
pub const ROOT: &str = "--root";

/// IntelliJ's `GitPullOption`s.
pub const PULL: &[OpOption] = &[
    opt(
        "--rebase",
        "Rebase the current branch on top of incoming changes",
        &["--ff-only", "--no-ff", "--squash", "--no-commit"],
    ),
    opt(
        "--ff-only",
        "Fast-forward only",
        &["--rebase", "--no-ff", "--squash"],
    ),
    opt(
        "--no-ff",
        "Create a merge commit even if fast-forward is possible",
        &["--rebase", "--ff-only", "--squash"],
    ),
    opt(
        "--squash",
        "Squash commits",
        &["--rebase", "--ff-only", "--no-ff", "--no-commit"],
    ),
    opt(
        "--no-commit",
        "Do not commit the merge",
        &["--rebase", "--squash"],
    ),
    opt(
        "--no-verify",
        "Bypass the pre-merge and commit-msg hooks",
        &[],
    ),
];

/// IntelliJ's `GitMergeOption`s.
pub const MERGE: &[OpOption] = &[
    opt(
        "--no-ff",
        "Create a merge commit even if fast-forward is possible",
        &["--ff-only", "--squash"],
    ),
    opt(
        "--ff-only",
        "Fast-forward only",
        &["--no-ff", "--squash", "-m", "--no-commit"],
    ),
    opt(
        "--squash",
        "Squash commits",
        &["--no-ff", "--ff-only", "-m", "--no-commit"],
    ),
    opt(
        "-m",
        "Edit the merge commit message",
        &["--ff-only", "--squash", "--no-commit"],
    ),
    opt(
        "--no-commit",
        "Do not commit the merge",
        &["--ff-only", "--squash", "-m"],
    ),
    opt(
        "--no-verify",
        "Bypass the pre-merge and commit-msg hooks",
        &[],
    ),
    opt(
        "--allow-unrelated-histories",
        "Allow merging unrelated histories",
        &[],
    ),
];

/// IntelliJ's `GitRebaseOption`s.
pub const REBASE: &[OpOption] = &[
    opt(
        ONTO,
        "Specify the new base: rebase only the commits after the old one",
        &[ROOT],
    ),
    opt(
        INTERACTIVE,
        "Edit the commits as they're rebased (interactive)",
        &["--rebase-merges", OTHER_BRANCH, ROOT],
    ),
    opt("--rebase-merges", "Keep the merge commits", &[INTERACTIVE]),
    opt("--keep-empty", "Keep commits that change nothing", &[]),
    opt(
        ROOT,
        "Rebase every commit back to the first (no upstream)",
        &[ONTO, INTERACTIVE],
    ),
    opt(
        "--update-refs",
        "Update the branches that point at the rebased commits",
        &[],
    ),
    opt(
        "--autosquash",
        "Move fixup! and squash! commits under the commits they name",
        &[],
    ),
    opt(
        OTHER_BRANCH,
        "Select another branch to rebase",
        &[INTERACTIVE],
    ),
];

/// The options of a kind.
pub fn options_of(kind: OpKind) -> &'static [OpOption] {
    match kind {
        OpKind::Pull => PULL,
        OpKind::Merge => MERGE,
        OpKind::Rebase => REBASE,
    }
}

/// `flag` toggled in `chosen`: added (the options it can't go with taken
/// out, and the ones that exclude it), or removed. Kept in the menu's
/// order.
pub fn toggle_option(kind: OpKind, chosen: &[String], flag: &str) -> Vec<String> {
    let all = options_of(kind);
    if chosen.iter().any(|c| c == flag) {
        return chosen.iter().filter(|c| *c != flag).cloned().collect();
    }
    let Some(o) = all.iter().find(|o| o.flag == flag) else {
        return chosen.to_vec();
    };
    all.iter()
        .filter(|x| {
            x.flag == flag
                || (chosen.iter().any(|c| c == x.flag)
                    && !o.excludes.contains(&x.flag)
                    && !x.excludes.contains(&flag))
        })
        .map(|x| x.flag.to_string())
        .collect()
}

/// What the dialog was opened with.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OpSetup {
    /// The current branch (shown in the title: "Pull to main").
    pub current: String,
    /// Pull: the remotes and each one's branches (short names).
    pub remotes: Vec<(String, Vec<String>)>,
    /// Merge and Rebase: the branches to choose from (local, then
    /// remote `origin/x`).
    pub branches: Vec<String>,
    /// The local branches (Rebase's other branch to rebase).
    pub local: Vec<String>,
    /// What's chosen at first: Pull's remote and branch; Merge's and
    /// Rebase's branch.
    pub remote: String,
    pub target: String,
}

/// The answer.
#[derive(Clone, Debug, PartialEq)]
pub struct OpRequest {
    pub kind: OpKind,
    /// Pull's remote.
    pub remote: String,
    /// Pull's branch, Merge's branch, Rebase's upstream (empty with
    /// `--root`).
    pub target: String,
    /// Git's flags, the fields' pseudo-options taken out.
    pub flags: Vec<String>,
    /// Merge's message (`-m`).
    pub message: Option<String>,
    /// Rebase's new base (`--onto`).
    pub onto: Option<String>,
    /// Rebase's other branch.
    pub branch: Option<String>,
    /// Rebase, interactively (OxIDE's dialog).
    pub interactive: bool,
}

#[derive(Clone, Default)]
struct Fields {
    remote: Option<State<String>>,
    target: Option<State<String>>,
    options: Option<State<Vec<String>>>,
    message: Option<State<String>>,
    onto: Option<State<String>>,
    branch: Option<State<String>>,
}

#[derive(Clone)]
struct OpForm {
    kind: OpKind,
    setup: Rc<OpSetup>,
    fields: Rc<RefCell<Fields>>,
    /// Modify options clicked: where (window px), for its menu.
    menu_at: Rc<Cell<Option<Rect>>>,
}

impl PartialEq for OpForm {
    fn eq(&self, o: &Self) -> bool {
        Rc::ptr_eq(&self.fields, &o.fields)
    }
}

fn pairs(v: &[String]) -> Vec<(String, String)> {
    v.iter().map(|s| (s.clone(), s.clone())).collect()
}

const FIELD: f32 = 240.0;

impl Component for OpForm {
    fn body(&self, cx: &mut ViewCx) -> impl View {
        let s = &self.setup;
        let remote = cx.state(|| s.remote.clone());
        let target = cx.state(|| s.target.clone());
        let options = cx.state(Vec::<String>::new);
        let message = cx.state(String::new);
        let onto = cx.state(|| s.target.clone());
        let branch = cx.state(|| s.current.clone());
        *self.fields.borrow_mut() = Fields {
            remote: Some(remote),
            target: Some(target),
            options: Some(options),
            message: Some(message),
            onto: Some(onto),
            branch: Some(branch),
        };
        let chosen = options.get();
        let has = |f: &str| chosen.iter().any(|c| c == f);
        let heading = match self.kind {
            OpKind::Pull => format!("Pull to {}", s.current),
            OpKind::Merge => format!("Merge into {}", s.current),
            OpKind::Rebase if has(OTHER_BRANCH) => "Rebase".to_string(),
            OpKind::Rebase => format!("Rebase {}", s.current),
        };
        let at = self.menu_at.clone();
        let modify = embed(move || {
            let at = at.clone();
            Link::new("Modify options").on_click(move |cx| at.set(Some(cx.bounds())))
        });
        // The fields: Pull's remote and branch; Merge's branch; Rebase's
        // (other branch,) new base and upstream.
        let mut fields: Vec<view::AnyView> = Vec::new();
        match self.kind {
            OpKind::Pull => {
                let names: Vec<String> = s.remotes.iter().map(|(n, _)| n.clone()).collect();
                let of: Vec<String> = s
                    .remotes
                    .iter()
                    .find(|(n, _)| *n == remote.get())
                    .map(|(_, b)| b.clone())
                    .unwrap_or_default();
                fields.push(picker(pairs(&names), remote).width(140.0).boxed());
                fields.push(picker(pairs(&of), target).width(FIELD).boxed());
            }
            OpKind::Merge => {
                fields.push(picker(pairs(&s.branches), target).width(FIELD).boxed());
            }
            OpKind::Rebase => {
                if has(OTHER_BRANCH) {
                    fields.push(picker(pairs(&s.local), branch).width(160.0).boxed());
                }
                if has(ONTO) {
                    fields.push(label("onto").size(12.0).secondary().boxed());
                    fields.push(picker(pairs(&s.branches), onto).width(180.0).boxed());
                    fields.push(label("from").size(12.0).secondary().boxed());
                }
                if !has(ROOT) {
                    if !has(ONTO) {
                        fields.push(label("onto").size(12.0).secondary().boxed());
                    }
                    fields.push(picker(pairs(&s.branches), target).width(180.0).boxed());
                }
            }
        }
        let chips: Vec<view::AnyView> = chosen
            .iter()
            .map(|flag| {
                let (f, kind) = (flag.clone(), self.kind);
                let text = if flag == OTHER_BRANCH {
                    "another branch".to_string()
                } else {
                    flag.clone()
                };
                button(format!("{text}  \u{d7}"))
                    .compact()
                    .on_click(move || {
                        options.set(toggle_option(kind, &options.get(), &f));
                    })
                    .boxed()
            })
            .collect();
        vstack![
            hstack![label(heading), view::spacer(), modify]
                .spacing(8.0)
                .frame(Some(532.0), None),
            view::hstack(fields).spacing(8.0),
            (!chips.is_empty()).then(|| view::hstack(chips).spacing(6.0)),
            (self.kind == OpKind::Merge && has(MESSAGE)).then(|| text_field(
                "Merge commit message",
                message
            )
            .width(520.0)),
        ]
        .spacing(10.0)
        .padding(4.0)
        .frame(Some(540.0), None)
    }
}

/// A Pull, Merge or Rebase dialog, open.
pub struct OpDialog {
    pub kind: OpKind,
    pub overlay: WidgetId,
    choice: Rc<Cell<Option<usize>>>,
    form: OpForm,
    /// Modify options' menu, open: its overlay and answer.
    menu: Option<(WidgetId, Rc<Cell<Option<usize>>>)>,
}

impl OpDialog {
    pub fn show(tree: &mut WidgetTree, kind: OpKind, setup: OpSetup) -> Self {
        let form = OpForm {
            kind,
            setup: Rc::new(setup),
            fields: Rc::default(),
            menu_at: Rc::default(),
        };
        let f = form.clone();
        let (title, ok) = match kind {
            OpKind::Pull => ("Pull", "Pull"),
            OpKind::Merge => ("Merge", "Merge"),
            OpKind::Rebase => ("Rebase", "Rebase"),
        };
        let (overlay, choice) = Dialog::show_with(
            tree,
            title,
            &[],
            Some(Box::new(move |tree: &mut WidgetTree, body: WidgetId| {
                view::hosting(tree, body, f);
            })),
            &[ok, "Cancel"],
            0,
            1,
        );
        Self {
            kind,
            overlay,
            choice,
            form,
            menu: None,
        }
    }

    fn chosen(&self) -> Vec<String> {
        self.form
            .fields
            .borrow()
            .options
            .map(|o| o.get())
            .unwrap_or_default()
    }

    /// Modify options' menu: every option, the chosen ones ticked, its
    /// flag at the right.
    fn open_menu(&mut self, tree: &mut WidgetTree, at: Rect) {
        let chosen = self.chosen();
        let entries: Vec<MenuEntry> = options_of(self.kind)
            .iter()
            .enumerate()
            .map(|(i, o)| {
                let mut row = MenuRow::new(o.title, i);
                if o.flag != OTHER_BRANCH {
                    row = row.keys(o.flag);
                }
                if chosen.iter().any(|c| c == o.flag) {
                    row = row.icon(oxide_ui::icons::actions_checked());
                }
                row.into()
            })
            .collect();
        let picked: Rc<Cell<Option<usize>>> = Rc::default();
        let overlay = ContextMenu::show(tree, entries, (at.x, at.y + at.h + 2.0), picked.clone());
        self.menu = Some((overlay, picked));
    }

    /// Toggle an option (the menu's, a chip's ✕).
    fn toggle(&self, flag: &str) {
        if let Some(o) = self.form.fields.borrow().options {
            o.set(toggle_option(self.kind, &o.get(), flag));
        }
    }

    /// Each frame: `Some(Some(request))` once confirmed, `Some(None)`
    /// cancelled, `None` still open.
    pub fn sync(&mut self, tree: &mut WidgetTree) -> Option<Option<OpRequest>> {
        if let Some((overlay, picked)) = &self.menu {
            if let Some(i) = picked.take() {
                tree.close_overlay(*overlay);
                self.menu = None;
                if let Some(o) = options_of(self.kind).get(i) {
                    self.toggle(o.flag);
                    view::flush(tree);
                }
            } else if !tree.is_overlay(*overlay) {
                self.menu = None;
            }
            return None;
        }
        if let Some(at) = self.form.menu_at.take() {
            self.open_menu(tree, at);
            return None;
        }
        let c = self.choice.take()?;
        if c != 0 {
            tree.close_overlay(self.overlay);
            return Some(None);
        }
        let r = self.request();
        tree.close_overlay(self.overlay);
        Some(Some(r))
    }

    /// What's asked, from the fields.
    fn request(&self) -> OpRequest {
        let f = self.form.fields.borrow();
        let get =
            |s: Option<State<String>>| s.map(|v| v.get().trim().to_string()).unwrap_or_default();
        let chosen = self.chosen();
        let has = |x: &str| chosen.iter().any(|c| c == x);
        let flags: Vec<String> = chosen
            .iter()
            .filter(|c| ![OTHER_BRANCH, INTERACTIVE, MESSAGE, ONTO].contains(&c.as_str()))
            .cloned()
            .collect();
        let message = get(f.message);
        OpRequest {
            kind: self.kind,
            remote: get(f.remote),
            target: if has(ROOT) {
                String::new()
            } else {
                get(f.target)
            },
            flags,
            message: (has(MESSAGE) && !message.is_empty()).then_some(message),
            onto: has(ONTO).then(|| get(f.onto)),
            branch: has(OTHER_BRANCH).then(|| get(f.branch)),
            interactive: has(INTERACTIVE),
        }
    }

    /// Tests: options chosen and fields set, as the menu and pickers
    /// would.
    #[cfg(test)]
    pub fn choose_for_tests(&self, flag: &str) {
        self.toggle(flag);
    }

    #[cfg(test)]
    pub fn set_for_tests(&self, field: &str, value: &str) {
        let f = self.form.fields.borrow();
        let s = match field {
            "remote" => f.remote,
            "target" => f.target,
            "message" => f.message,
            "onto" => f.onto,
            _ => f.branch,
        };
        if let Some(s) = s {
            s.set(value.to_string());
        }
    }

    #[cfg(test)]
    pub fn confirm_for_tests(&self) {
        self.choice.set(Some(0));
    }

    #[cfg(test)]
    pub fn request_for_tests(&self) -> OpRequest {
        self.request()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_replace_the_ones_they_cant_go_with() {
        let v = |x: &[&str]| x.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let c = toggle_option(OpKind::Pull, &[], "--no-commit");
        let c = toggle_option(OpKind::Pull, &c, "--no-verify");
        assert_eq!(c, v(&["--no-commit", "--no-verify"]));
        // --rebase takes --no-commit's place; the order is the menu's.
        let c = toggle_option(OpKind::Pull, &c, "--rebase");
        assert_eq!(c, v(&["--rebase", "--no-verify"]));
        let c = toggle_option(OpKind::Pull, &c, "--rebase");
        assert_eq!(c, v(&["--no-verify"]));
        // Rebase: interactive and another branch can't go together.
        let c = toggle_option(OpKind::Rebase, &[], OTHER_BRANCH);
        assert_eq!(
            toggle_option(OpKind::Rebase, &c, INTERACTIVE),
            v(&[INTERACTIVE])
        );
    }
}

/// Update Project (⌘T, S15), IntelliJ's dialog: how to bring in what
/// arrived (merge or rebase) and how to clean the working tree first
/// (stash or shelve), both remembered; "Don't show again" updates at once
/// next time (Settings brings the dialog back).
/// The update type, the way to clean the tree, and Don't show again.
type UpdateFields = (State<String>, State<String>, State<bool>);

#[derive(Clone, Default)]
struct UpdateForm {
    method: String,
    save: String,
    fields: Rc<RefCell<Option<UpdateFields>>>,
}

impl PartialEq for UpdateForm {
    fn eq(&self, o: &Self) -> bool {
        Rc::ptr_eq(&self.fields, &o.fields)
    }
}

impl Component for UpdateForm {
    fn body(&self, cx: &mut ViewCx) -> impl View {
        let method = cx.state(|| self.method.clone());
        let save = cx.state(|| self.save.clone());
        let hide = cx.state(|| false);
        *self.fields.borrow_mut() = Some((method, save, hide));
        let pair = |a: &str, b: &str| (a.to_string(), b.to_string());
        vstack![
            label("Update type").size(12.0).secondary(),
            picker(
                vec![
                    pair("merge", "Merge incoming changes into the current branch"),
                    pair(
                        "rebase",
                        "Rebase the current branch on top of incoming changes"
                    ),
                ],
                method
            )
            .width(420.0),
            label("Clean working tree before update")
                .size(12.0)
                .secondary(),
            picker(
                vec![pair("stash", "Using stash"), pair("shelve", "Using shelve")],
                save
            )
            .width(420.0),
            view::toggle("Don't show again", hide),
        ]
        .spacing(8.0)
        .padding(4.0)
        .frame(Some(440.0), None)
    }
}

/// What Update Project was asked: the method, the way to save local
/// changes, and whether to show the dialog next time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateChoice {
    pub method: String,
    pub save: String,
    pub hide: bool,
}

pub struct UpdateDialog {
    pub overlay: WidgetId,
    choice: Rc<Cell<Option<usize>>>,
    form: UpdateForm,
}

impl UpdateDialog {
    pub fn show(tree: &mut WidgetTree, method: &str, save: &str) -> Self {
        let form = UpdateForm {
            method: method.to_string(),
            save: save.to_string(),
            fields: Rc::default(),
        };
        let f = form.clone();
        let (overlay, choice) = Dialog::show_with(
            tree,
            "Update Project",
            &[],
            Some(Box::new(move |tree: &mut WidgetTree, body: WidgetId| {
                view::hosting(tree, body, f);
            })),
            &["OK", "Cancel"],
            0,
            1,
        );
        Self {
            overlay,
            choice,
            form,
        }
    }

    /// `Some(Some(choice))` once confirmed, `Some(None)` cancelled.
    pub fn sync(&mut self, tree: &mut WidgetTree) -> Option<Option<UpdateChoice>> {
        let c = self.choice.take()?;
        tree.close_overlay(self.overlay);
        if c != 0 {
            return Some(None);
        }
        let (m, s, h) = (*self.form.fields.borrow())?;
        Some(Some(UpdateChoice {
            method: m.get(),
            save: s.get(),
            hide: h.get(),
        }))
    }

    #[cfg(test)]
    pub fn answer_for_tests(&self, method: &str, save: &str, hide: bool) {
        if let Some((m, s, h)) = *self.form.fields.borrow() {
            m.set(method.to_string());
            s.set(save.to_string());
            h.set(hide);
        }
        self.choice.set(Some(0));
    }
}
