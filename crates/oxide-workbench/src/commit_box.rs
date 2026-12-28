//! The Commit window's message box (D-651), as IntelliJ's: its history
//! (⌃M, `CommitMessageHistoryPopup`: the last 25 messages, newest first,
//! previewed in the box as they're selected), its inspections (problems
//! marked as you type, ⌥⏎'s fixes, ⌥⌘L's Reformat commit message), the
//! body's right margin and wrapping while typing, completion of the
//! changed files' names (⌃Space), the `commit.template`, and Commit
//! Options (the gear: Author, Sign-off commit, Run Git hooks). Its typos
//! are marked too, with the Typo inspection's fixes (D-727).

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use oxide_editor::EditorView;
use oxide_ui::kit::taffy::{Dimension, FlexDirection, LengthPercentage, Style};
use oxide_ui::kit::widgets::{Dialog, ListView, Panel, PopupItem, TextField, Toggle};
use oxide_ui::kit::{Action, Placement, Widget, WidgetId, WidgetTree, actions};

use crate::commit_message::{self, Checks, Fix};
use crate::{Workbench, git, workbench_actions};

/// A fix ⌥⏎ offers in the message: an inspection's, a typo's change
/// (bytes of the text, and the word), or saving a word (to the project's
/// dictionary or not).
#[derive(Clone, Debug, PartialEq)]
pub enum MessageFix {
    Message(Fix),
    Change(std::ops::Range<usize>, String),
    Save(String, bool),
}

impl MessageFix {
    fn title(&self) -> String {
        match self {
            MessageFix::Message(f) => f.title().to_string(),
            MessageFix::Change(_, w) => format!("Typo: Change to '{w}'"),
            MessageFix::Save(w, false) => format!("Save '{w}' to dictionary"),
            MessageFix::Save(w, true) => format!("Save '{w}' to project-level dictionary"),
        }
    }
}

/// The message's typos (bytes), when the Typo inspection is on and the
/// dictionary has loaded (never waited for on the UI thread).
fn message_typos(wb: &Workbench, text: &str) -> Vec<std::ops::Range<usize>> {
    let resolver = &wb.analysis.resolver;
    if !crate::spell::ready()
        || !resolver.defs.contains_key(crate::spell::TYPO)
        || !resolver.enabled(crate::spell::TYPO)
    {
        return Vec::new();
    }
    wb.spelling
        .typos(std::path::Path::new("COMMIT_EDITMSG.txt"), text)
        .into_iter()
        .map(|(r, _)| r)
        .collect()
}

/// The messages the history keeps (`VcsConfiguration.MAX_STORED_MESSAGES`).
pub const MAX_MESSAGES: usize = 25;

/// The Commit Options dialog, open: its overlay, the button pressed, and
/// its fields.
pub struct OptionsDialog {
    pub(crate) overlay: WidgetId,
    pub(crate) choice: Rc<Cell<Option<usize>>>,
    pub(crate) author: WidgetId,
    /// Each checkbox and the setting it sets.
    pub(crate) toggles: Vec<(String, WidgetId)>,
    /// Run Tests' configuration (S22).
    pub(crate) tests: Option<WidgetId>,
}

/// The options dialog's fields: Author, and the checkboxes.
type OptionIds = (WidgetId, Vec<(String, WidgetId)>);

/// A group of the dialog: its title and its checkboxes (setting, title).
type Group = (String, Vec<(String, String)>);

/// What a commit asks of the repository before its options show: the
/// template, the history's authors, and whether it has commit hooks.
pub struct Setup {
    pub template: Option<String>,
    pub authors: Vec<String>,
    pub hooks: bool,
}

impl Setup {
    /// Read off the UI thread (`Git::spawn`).
    pub fn load(root: &std::path::Path) -> Self {
        Self {
            template: oxide_git::cli::commit_template(root),
            authors: oxide_git::cli::known_authors(root, 1000),
            hooks: ["pre-commit", "commit-msg", "prepare-commit-msg"]
                .iter()
                .any(|h| oxide_git::cli::has_hook(root, h)),
        }
    }
}

/// `old` turned into `new` as one edit (chars): what differs between
/// their common start and end, so the caret and undo see a small change.
pub fn smallest_edit(old: &str, new: &str) -> (std::ops::Range<usize>, String) {
    let a: Vec<char> = old.chars().collect();
    let b: Vec<char> = new.chars().collect();
    let start = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let end = a[start..]
        .iter()
        .rev()
        .zip(b[start..].iter().rev())
        .take_while(|(x, y)| x == y)
        .count();
    (
        start..a.len() - end,
        b[start..b.len() - end].iter().collect(),
    )
}

/// A row of the history: the message on one line, `⏎` between its lines.
fn history_label(message: &str) -> String {
    message.trim_end().lines().collect::<Vec<_>>().join(" ⏎ ")
}

/// The word before the caret that completion replaces: file names and
/// paths are made of these.
fn word_start(text: &[char], caret: usize) -> usize {
    let mut s = caret.min(text.len());
    while s > 0 && {
        let c = text[s - 1];
        c.is_alphanumeric() || "_-./".contains(c)
    } {
        s -= 1;
    }
    s
}

impl Workbench {
    /// The inspections as the settings have them.
    pub(crate) fn message_checks(&self) -> Checks {
        let margin = |k: &str| (self.settings.int(k).max(1)) as usize;
        Checks {
            blank_line: self.settings.bool("commit.inspect_blank_line"),
            subject: self
                .settings
                .bool("commit.inspect_subject")
                .then(|| margin("commit.subject_margin")),
            body: self
                .settings
                .bool("commit.inspect_body")
                .then(|| margin("commit.body_margin")),
        }
    }

    /// A message committed goes into the history (`saveCommitMessage`):
    /// once, the newest last, 25 at most.
    pub(crate) fn remember_message(&mut self, message: &str) {
        let m = message.trim_end();
        if m.is_empty() {
            return;
        }
        self.commit_messages.retain(|x| x != m);
        self.commit_messages.push(m.to_string());
        let over = self.commit_messages.len().saturating_sub(MAX_MESSAGES);
        self.commit_messages.drain(..over);
    }

    /// The message box's text and caret (chars).
    fn message_text(&self, tree: &mut WidgetTree) -> Option<(String, usize)> {
        let id = self.commit.message()?;
        let e = tree.get_mut_quiet::<EditorView>(id)?;
        Some((e.buffer.text(), e.buffer.caret()))
    }

    /// Put `text` in the message box as the smallest edit, the caret at
    /// `caret` (chars) if given.
    fn edit_message(&mut self, tree: &mut WidgetTree, text: &str, caret: Option<usize>) {
        let Some(id) = self.commit.message() else {
            return;
        };
        let Some(e) = tree.get_mut::<EditorView>(id) else {
            return;
        };
        let old = e.buffer.text();
        let mut rects = Vec::new();
        if old != text {
            let (range, with) = smallest_edit(&old, text);
            rects = e.apply_edits_keeping_caret(vec![(range, with)]);
        }
        if let Some(at) = caret {
            e.buffer.set_caret(at.min(e.buffer.len_chars()), false);
        }
        for r in rects {
            tree.invalidate(r);
        }
        let f = tree.frame(id);
        tree.invalidate(f);
    }

    /// Commit Message History (⌃M, the clock icon): the messages, newest
    /// first, searchable; the selected one previewed in the box, Escape
    /// putting back what was there.
    pub(crate) fn show_message_history(&mut self, tree: &mut WidgetTree) {
        let Some(id) = self.commit.message() else {
            return;
        };
        if self.commit_messages.is_empty() {
            self.notice = Some("No commit messages yet".into());
            return;
        }
        let rows: Vec<(PopupItem, String)> = self
            .commit_messages
            .iter()
            .rev()
            .map(|m| {
                (
                    PopupItem {
                        label: history_label(m),
                        ..Default::default()
                    },
                    m.clone(),
                )
            })
            .collect();
        self.message_before_preview = self.message_text(tree).map(|(t, _)| t);
        self.message_previewed = None;
        let f = tree.frame(id);
        let anchor = oxide_render::Rect::new(f.x, f.y, f.w.min(520.0), 1.0);
        self.message_history.show_searchable(
            tree,
            anchor,
            rows,
            Some(0),
            Placement::Above,
            "Search commit messages",
            0,
        );
    }

    /// The history popup, each frame it's open: the selection previewed,
    /// a choice kept, Escape undoing the preview.
    pub(crate) fn run_message_history(&mut self, tree: &mut WidgetTree) {
        // Open, or just closed (what it previewed to undo).
        if !self.message_history.is_open() && self.message_before_preview.is_none() {
            return;
        }
        if let Some(m) = self.message_history.chosen(tree) {
            let end = m.chars().count();
            self.edit_message(tree, &m, Some(end));
            self.message_before_preview = None;
            self.message_previewed = None;
            if let Some(id) = self.commit.message() {
                tree.set_focus(Some(id));
            }
            return;
        }
        if !self.message_history.is_open() {
            // Closed without a choice: what was there, back.
            if let Some(before) = self.message_before_preview.take() {
                let end = before.chars().count();
                self.edit_message(tree, &before, Some(end));
            }
            self.message_previewed = None;
            return;
        }
        let selected = self.message_history.selected(tree);
        if selected.is_some() && selected != self.message_previewed {
            if let Some(m) = &selected {
                let end = m.chars().count();
                let m = m.clone();
                self.edit_message(tree, &m, Some(end));
            }
            self.message_previewed = selected;
        }
    }

    /// The message box's actions, when it has the focus: its history,
    /// its fixes (⌥⏎), Reformat (⌥⌘L) and file-name completion (⌃Space).
    /// Whether `action` was one of them.
    pub(crate) fn message_box_action(&mut self, tree: &mut WidgetTree, action: &Action) -> bool {
        let Some(id) = self.commit.message() else {
            return false;
        };
        if tree.focused() != Some(id) {
            return false;
        }
        if *action == workbench_actions::SHOW_MESSAGE_HISTORY {
            self.show_message_history(tree);
            true
        } else if *action == actions::SHOW_INTENTION_ACTIONS {
            self.show_message_fixes(tree, id);
            true
        } else if *action == actions::REFORMAT_CODE {
            let Some((text, _)) = self.message_text(tree) else {
                return true;
            };
            let fixed = commit_message::apply(&text, Fix::Reformat, self.message_checks());
            self.edit_message(tree, &fixed, None);
            true
        } else if *action == actions::CODE_COMPLETION {
            self.complete_message(tree, id);
            true
        } else {
            false
        }
    }

    /// Where a popup at the message box's caret goes.
    fn caret_anchor(&self, tree: &mut WidgetTree, id: WidgetId) -> oxide_render::Rect {
        let f = tree.frame(id);
        tree.get_mut_quiet::<EditorView>(id)
            .and_then(|e| e.ime_cursor_rect())
            .unwrap_or(oxide_render::Rect::new(f.x, f.y, 1.0, 16.0))
    }

    /// ⌥⏎ in the message: the fixes for the problems on the caret's line.
    fn show_message_fixes(&mut self, tree: &mut WidgetTree, id: WidgetId) {
        let Some((text, caret)) = self.message_text(tree) else {
            return;
        };
        let line = text.chars().take(caret).filter(|c| *c == '\n').count();
        let mut fixes: Vec<Fix> = Vec::new();
        for p in commit_message::problems(&text, self.message_checks()) {
            if p.line == line {
                for f in p.fixes {
                    if !fixes.contains(&f) {
                        fixes.push(f);
                    }
                }
            }
        }
        // Reformat last, as IntelliJ lists the inspection's own fix first.
        fixes.sort_by_key(|f| matches!(f, Fix::Reformat));
        let mut all: Vec<MessageFix> = Vec::new();
        // The typo at the caret first (D-727).
        let byte = text
            .char_indices()
            .nth(caret)
            .map_or(text.len(), |(b, _)| b);
        for r in message_typos(self, &text) {
            if r.start <= byte && byte <= r.end {
                let word = text[r.clone()].to_string();
                for s in self.spelling.suggestions(&word) {
                    all.push(MessageFix::Change(r.clone(), s));
                }
                all.push(MessageFix::Save(word.to_lowercase(), false));
                all.push(MessageFix::Save(word.to_lowercase(), true));
            }
        }
        all.extend(fixes.into_iter().map(MessageFix::Message));
        if all.is_empty() {
            self.notice = Some("No fixes here".into());
            return;
        }
        let rows = all
            .into_iter()
            .map(|f| {
                (
                    PopupItem {
                        label: f.title(),
                        icon: Some(oxide_ui::icons::intention_bulb().clone()),
                        ..Default::default()
                    },
                    f,
                )
            })
            .collect();
        let anchor = self.caret_anchor(tree, id);
        self.message_fixes
            .show_items(tree, anchor, rows, Some(0), Placement::Below);
    }

    /// ⌃Space in the message: the changed files' names and paths that
    /// match the word before the caret (`CommitCompletionContributor`).
    fn complete_message(&mut self, tree: &mut WidgetTree, id: WidgetId) {
        let Some((text, caret)) = self.message_text(tree) else {
            return;
        };
        let chars: Vec<char> = text.chars().collect();
        let start = word_start(&chars, caret);
        let prefix: String = chars[start..caret.min(chars.len())].iter().collect();
        let lower = prefix.to_lowercase();
        let mut paths: Vec<&std::path::PathBuf> = self.git.status.keys().collect();
        paths.sort();
        let mut seen: Vec<String> = Vec::new();
        for p in paths {
            let rel = p
                .strip_prefix(&self.root_dir)
                .unwrap_or(p)
                .to_string_lossy()
                .replace('\\', "/");
            let name = p
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            for c in [name, rel] {
                if !c.is_empty()
                    && c.to_lowercase().contains(&lower)
                    && !seen.contains(&c)
                    && c != prefix
                {
                    seen.push(c);
                }
            }
        }
        if seen.is_empty() {
            self.notice = Some("No suggestions".into());
            return;
        }
        // Names that start with what's typed first.
        seen.sort_by_key(|c| !c.to_lowercase().starts_with(&lower));
        let rows = seen
            .into_iter()
            .map(|c| {
                (
                    PopupItem {
                        label: c.clone(),
                        icon: Some(oxide_ui::icons::text().clone()),
                        ..Default::default()
                    },
                    c,
                )
            })
            .collect();
        let anchor = self.caret_anchor(tree, id);
        self.message_completion
            .show_items(tree, anchor, rows, Some(0), Placement::Below);
    }

    /// The fixes' and completion's choices, applied.
    fn run_message_popups(&mut self, tree: &mut WidgetTree) {
        if self.message_fixes.is_open()
            && let Some(fix) = self.message_fixes.chosen(tree)
            && let Some((text, _)) = self.message_text(tree)
        {
            match fix {
                MessageFix::Message(fix) => {
                    let fixed = commit_message::apply(&text, fix, self.message_checks());
                    self.edit_message(tree, &fixed, None);
                }
                MessageFix::Change(r, w) => {
                    if text.get(r.clone()).is_some() {
                        let fixed = format!("{}{w}{}", &text[..r.start], &text[r.end..]);
                        self.edit_message(tree, &fixed, None);
                    }
                }
                MessageFix::Save(w, project) => {
                    self.spelling.save(&w, project);
                    // Marked again.
                    self.message_seen = (u64::MAX, u64::MAX);
                }
            }
        }
        if self.message_completion.is_open()
            && let Some(c) = self.message_completion.chosen(tree)
            && let Some((text, caret)) = self.message_text(tree)
        {
            let chars: Vec<char> = text.chars().collect();
            let start = word_start(&chars, caret);
            let mut next: String = chars[..start].iter().collect();
            next.push_str(&c);
            let at = next.chars().count();
            next.extend(&chars[caret.min(chars.len())..]);
            self.edit_message(tree, &next, Some(at));
        }
    }

    /// Each frame: the popups, then (when the text or the settings
    /// changed) wrapping while typing, the problems, and the margin.
    pub(crate) fn run_commit_box(&mut self, tree: &mut WidgetTree) {
        self.run_message_history(tree);
        self.run_message_popups(tree);
        self.run_commit_options(tree);
        // The template, the authors and the hooks: once there's a
        // repository, and again after each commit.
        if self.git.git_root().is_some() && !self.commit_setup_asked {
            self.commit_setup_asked = true;
            self.git
                .spawn(|root| git::Done::CommitSetup(Setup::load(root)));
        }
        let Some(id) = self.commit.message() else {
            return;
        };
        let checks = self.message_checks();
        let Some(e) = tree.get_mut_quiet::<EditorView>(id) else {
            return;
        };
        // The dictionary's loading counts as a change (typos then).
        let key = (
            e.buffer.version(),
            self.settings.version() * 2 + u64::from(crate::spell::ready()),
        );
        if key == self.message_seen {
            return;
        }
        self.message_seen = key;
        let chars = e.buffer.len_chars();
        let typed_one = chars == self.message_chars + 1;
        self.message_chars = chars;
        // Wrap when typing reaches the right margin: a body line, as a
        // character is typed (not a paste, not the history's preview).
        // The body's margin (`BodyLimitSettings`): shown, and wrapped at
        // while typing, whether or not its inspection is on.
        let margin = self.settings.int("commit.body_margin").max(1) as usize;
        if typed_one
            && self.settings.bool("commit.wrap_typing")
            && !self.message_history.is_open()
            && let Some((wrapped, at)) =
                commit_message::wrap_typing(&e.buffer.text(), e.buffer.caret(), margin)
        {
            self.edit_message(tree, &wrapped, Some(at));
            let Some(e) = tree.get_mut_quiet::<EditorView>(id) else {
                return;
            };
            self.message_chars = e.buffer.len_chars();
            self.message_seen = (
                e.buffer.version(),
                self.settings.version() * 2 + u64::from(crate::spell::ready()),
            );
        }
        let Some(e) = tree.get_mut_quiet::<EditorView>(id) else {
            return;
        };
        let text = e.buffer.text();
        let mut marks: Vec<oxide_editor::EditorDiagnostic> =
            commit_message::problems(&text, checks)
                .into_iter()
                .map(|p| oxide_editor::EditorDiagnostic {
                    line: p.line,
                    start: p.range.start,
                    end: p.range.end,
                    message: p.message,
                    error: false,
                    runtime: false,
                    look: Default::default(),
                })
                .collect();
        // Typos (D-727), in the Typo inspection's look.
        let typos = message_typos(self, &text);
        let Some(e) = tree.get_mut_quiet::<EditorView>(id) else {
            return;
        };
        for r in typos {
            let line = text[..r.start].matches('\n').count();
            let line_start = text[..r.start].rfind('\n').map_or(0, |i| i + 1);
            marks.push(oxide_editor::EditorDiagnostic {
                line,
                start: r.start - line_start,
                end: r.end - line_start,
                message: format!("Typo: In word '{}'", &text[r]),
                error: false,
                runtime: false,
                look: oxide_editor::Look::Typo,
            });
        }
        let mut rects = e.set_extra_diagnostics(marks);
        // The body's margin, shown (`showRightMargin`); a problem's text
        // isn't drawn after its line in so small a box.
        let visuals = oxide_editor::Visuals {
            line_numbers: false,
            right_margin: self.settings.bool("commit.show_margin").then_some(margin),
            after_caret_line: oxide_editor::AfterCaretLine::Nothing,
            ..Default::default()
        };
        if e.set_visuals(visuals) {
            rects.push(tree.frame(id));
        }
        for r in rects {
            tree.invalidate(r);
        }
    }

    /// The repository's template, authors and hooks, read (`Setup`): an
    /// empty message box gets the template.
    pub(crate) fn commit_setup_loaded(&mut self, tree: &mut WidgetTree, setup: Setup) {
        let fill = setup.template.clone().filter(|t| {
            !t.trim().is_empty()
                && self
                    .message_text(tree)
                    .is_some_and(|(m, _)| m.trim().is_empty())
        });
        self.commit_template = setup.template;
        self.commit_authors = setup.authors;
        self.commit_hooks = setup.hooks;
        if let Some(t) = fill
            && !self.settings.bool("commit.clear_initial_message")
        {
            self.edit_message(tree, &t, Some(0));
        }
    }

    /// Commit Options (the gear), IntelliJ's: **Git** (Author, the
    /// history's authors listed under it, a click putting one in;
    /// Sign-off commit; Run Git hooks when the repository has hooks),
    /// **Commit Checks** (Reformat code, Optimize imports, the profiles'
    /// checks; Analyze code and Check TODO too unless they run after the
    /// commit) and **Advanced Commit Checks** (Run advanced checks after a
    /// commit is done, and those two when it's on).
    pub(crate) fn show_commit_options(&mut self, tree: &mut WidgetTree) {
        let system = self.git.system();
        if self.commit_options.is_some() {
            return;
        }
        let author_now = self.commit_author.clone().unwrap_or_default();
        let authors = Rc::new(self.commit_authors.clone());
        // Only Git commits as someone else.
        let git = !self.git.only_shared();
        let groups = self.option_groups();
        let values: Vec<Vec<bool>> = groups
            .iter()
            .map(|(_, t)| t.iter().map(|(k, _)| self.settings.bool(k)).collect())
            .collect();
        let ids: Rc<RefCell<Option<OptionIds>>> = Rc::default();
        let out = ids.clone();
        // Run Tests' choice of configuration (S22).
        let mut test_configs: Vec<String> = self
            .run_configs
            .list
            .iter()
            .map(|c| c.name.clone())
            .collect();
        if test_configs.is_empty() {
            test_configs.push("No configurations".into());
        }
        let test_config = self.settings.text("commit.check.tests_config");
        let tests_popup: Rc<RefCell<Option<WidgetId>>> = Rc::default();
        let popup_out = tests_popup.clone();
        let (overlay, choice) = Dialog::show_with(
            tree,
            "Commit Options",
            &[],
            Some(Box::new(move |tree: &mut WidgetTree, body: WidgetId| {
                let col = tree.add_child(
                    body,
                    Panel::new(Style {
                        flex_direction: FlexDirection::Column,
                        gap: oxide_ui::kit::taffy::Size {
                            width: LengthPercentage::length(0.0),
                            height: LengthPercentage::length(8.0),
                        },
                        size: oxide_ui::kit::taffy::Size {
                            width: Dimension::length(380.0),
                            height: Dimension::auto(),
                        },
                        ..Default::default()
                    }),
                );
                tree.add_child(col, oxide_ui::kit::widgets::Label::new(system).bold());
                // Author: the label, then the field (`Name <email>`).
                let row = tree.add_child(
                    col,
                    Panel::new(Style {
                        flex_direction: FlexDirection::Row,
                        align_items: oxide_ui::kit::taffy::AlignItems::CENTER,
                        gap: oxide_ui::kit::taffy::Size {
                            width: LengthPercentage::length(8.0),
                            height: LengthPercentage::length(0.0),
                        },
                        ..Default::default()
                    }),
                );
                tree.add_child(row, oxide_ui::kit::widgets::Label::new("Author:"));
                let mut field = TextField::new("Name <email>").width(320.0);
                field.set_text(author_now);
                let field = tree.add_child(row, field);
                tree.set_hidden(row, !git);
                if git && !authors.is_empty() {
                    let list_box = tree.add_child(
                        col,
                        Panel::new(Style {
                            size: oxide_ui::kit::taffy::Size {
                                width: Dimension::percent(1.0),
                                height: Dimension::length(
                                    (authors.len().min(6) as f32) * 22.0 + 4.0,
                                ),
                            },
                            ..Default::default()
                        }),
                    );
                    let (shown, picked) = (authors.clone(), authors.clone());
                    tree.add_child(
                        list_box,
                        ListView::new(authors.len(), move |i| {
                            shown.get(i).cloned().unwrap_or_default()
                        })
                        .labeled("Known authors")
                        .on_select(move |cx, i| {
                            let Some(a) = picked.get(i).cloned() else {
                                return;
                            };
                            if let Some(t) = cx.widget_mut::<TextField>(field) {
                                let end = a.len();
                                t.set_text(a);
                                t.select(end..end);
                            }
                            if let Some(r) = cx.widget_frame(field) {
                                cx.invalidate(r);
                            }
                        }),
                    );
                }
                let mut toggles = Vec::new();
                for (g, (title, items)) in groups.iter().enumerate() {
                    if g > 0 {
                        tree.add_child(
                            col,
                            oxide_ui::kit::widgets::Label::new(title.clone()).bold(),
                        );
                    }
                    for (i, (key, label)) in items.iter().enumerate() {
                        let on = values[g][i];
                        // Run Tests (S22): its configuration chosen beside it.
                        if key == "commit.check.tests" {
                            let row = tree.add_child(
                                col,
                                Panel::new(Style {
                                    flex_direction: FlexDirection::Row,
                                    align_items: oxide_ui::kit::taffy::AlignItems::CENTER,
                                    gap: oxide_ui::kit::taffy::Size {
                                        width: LengthPercentage::length(8.0),
                                        height: LengthPercentage::length(0.0),
                                    },
                                    ..Default::default()
                                }),
                            );
                            let t = tree.add_child(row, Toggle::new(label.clone(), on));
                            toggles.push((key.clone(), t));
                            let at = test_configs
                                .iter()
                                .position(|n| *n == test_config)
                                .unwrap_or(0);
                            let p = tree.add_child(
                                row,
                                oxide_ui::kit::widgets::PopUpButton::new(test_configs.clone(), at),
                            );
                            *tests_popup.borrow_mut() = Some(p);
                            continue;
                        }
                        let t = tree.add_child(col, Toggle::new(label.clone(), on));
                        toggles.push((key.clone(), t));
                    }
                }
                if git {
                    tree.set_focus(Some(field));
                }
                *out.borrow_mut() = Some((field, toggles));
            })),
            &["Cancel", "OK"],
            1,
            0,
        );
        let (author, toggles) = ids.borrow_mut().take().expect("the options were built");
        let tests = popup_out.borrow_mut().take();
        self.commit_options = Some(OptionsDialog {
            overlay,
            choice,
            author,
            toggles,
            tests,
        });
    }

    /// The dialog's groups after Author, as IntelliJ orders them.
    fn option_groups(&self) -> Vec<Group> {
        let item = |k: &str, t: &str| (k.to_string(), t.to_string());
        // Another system has neither.
        let mut git = match self.git.only_shared() {
            true => Vec::new(),
            false => vec![item("git.signoff", "Sign-off commit")],
        };
        if self.hooks_shown() && !self.git.only_shared() {
            git.push(item("git.run_hooks", "Run Git hooks"));
        }
        let mut checks = vec![
            item("commit.check.reformat", "Reformat code"),
            item("commit.check.imports", "Optimize imports"),
            item("commit.check.cleanup", "Cleanup"),
        ];
        checks.extend(
            self.profile_commit_checks
                .iter()
                .map(|c| item(c.setting, c.title)),
        );
        let advanced = vec![
            item("commit.check.analyze", "Analyze code"),
            item("commit.check.todo", "Check TODO"),
            // With its configuration beside it (S22).
            item("commit.check.tests", "Run Tests:"),
        ];
        let mut out = vec![(self.git.system().to_string(), git)];
        if self.settings.bool("commit.postpone_slow_checks") {
            out.push(("Commit Checks".into(), checks));
            let mut post = vec![item(
                "commit.postpone_slow_checks",
                "Run advanced checks after a commit is done",
            )];
            post.extend(advanced);
            out.push(("Advanced Commit Checks".into(), post));
        } else {
            checks.extend(advanced);
            checks.push(item(
                "commit.postpone_slow_checks",
                "Run advanced checks after a commit is done",
            ));
            out.push(("Commit Checks".into(), checks));
        }
        out
    }

    /// Whether Run Git hooks shows: the repository has commit hooks.
    fn hooks_shown(&self) -> bool {
        self.commit_hooks
    }

    /// A project setting set, and saved.
    fn set_project_bool(&mut self, key: &str, on: bool) {
        self.settings.set(
            key,
            Some(serde_json::Value::Bool(on)),
            crate::settings::Scope::Project,
        );
        self.save_settings();
    }

    /// The options dialog, answered: OK keeps the author for the next
    /// commit (as IntelliJ's, it's cleared after it) and sets the
    /// checkboxes' settings for the project.
    fn run_commit_options(&mut self, tree: &mut WidgetTree) {
        let Some(d) = &self.commit_options else {
            return;
        };
        let choice = d.choice.get();
        if choice.is_none() && tree.is_overlay(d.overlay) {
            return;
        }
        let Some(d) = self.commit_options.take() else {
            return;
        };
        // Read before the dialog goes (its fields with it).
        if choice == Some(1) {
            let author = tree
                .get_mut_quiet::<TextField>(d.author)
                .map(|t| t.text().trim().to_string())
                .unwrap_or_default();
            self.commit_author = (!author.is_empty()).then_some(author);
            for (key, id) in &d.toggles {
                let on = tree.get_mut_quiet::<Toggle>(*id).is_some_and(|t| t.is_on());
                if on != self.settings.bool(key) {
                    self.set_project_bool(key, on);
                }
            }
            // Run Tests' configuration (S22).
            let picked = d.tests.and_then(|p| {
                tree.get_mut_quiet::<oxide_ui::kit::widgets::PopUpButton>(p)
                    .map(|b| b.selected_title().to_string())
            });
            if let Some(name) = picked.filter(|n| self.run_configs.get(n).is_some())
                && name != self.settings.text("commit.check.tests_config")
            {
                self.settings.set(
                    "commit.check.tests_config",
                    Some(serde_json::Value::from(name)),
                    crate::settings::Scope::Project,
                );
                self.save_settings();
            }
        }
        if tree.is_overlay(d.overlay) {
            tree.close_overlay(d.overlay);
        }
        if let Some(id) = self.commit.message() {
            tree.set_focus(Some(id));
        }
    }

    /// The options for the commit about to be made.
    pub(crate) fn commit_options_now(&self, amend: bool) -> oxide_vcs::CommitOptions {
        // Its settings and another author are Git's.
        if self.git.only_shared() {
            return oxide_vcs::CommitOptions {
                amend,
                ..Default::default()
            };
        }
        oxide_vcs::CommitOptions {
            amend,
            signoff: self.settings.bool("git.signoff"),
            author: self.commit_author.clone(),
            no_verify: self.commit_hooks && !self.settings.bool("git.run_hooks"),
            amend_target: None,
        }
    }

    /// After a commit: the author was for it alone; the authors and the
    /// template read again.
    pub(crate) fn after_commit(&mut self) {
        self.commit_author = None;
        self.commit_setup_asked = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edits_are_the_smallest_change() {
        assert_eq!(
            smallest_edit("one two three", "one two\nthree"),
            (7..8, "\n".to_string())
        );
        assert_eq!(smallest_edit("abc", "abc"), (3..3, String::new()));
        assert_eq!(smallest_edit("", "x"), (0..0, "x".to_string()));
    }

    #[test]
    fn history_rows_and_words() {
        assert_eq!(history_label("Fix it\n\nBody\n"), "Fix it ⏎  ⏎ Body");
        let t: Vec<char> = "see src/lib.rs".chars().collect();
        assert_eq!(word_start(&t, t.len()), 4);
    }
}
