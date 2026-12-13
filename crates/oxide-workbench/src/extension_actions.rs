//! Contributed actions in the workbench (D-380, D-1797089937): their
//! events, their updates and where they show, and what they did applied.
//!
//! - **Events** are made on the UI thread from cheap parts (the editor's
//!   rope, its carets, the Project view's selection) and turned into text
//!   on a worker ([`extensions::EventSource`]).
//! - **Updates** (IntelliJ's `AnAction.update`) run off the UI thread on
//!   one updates' thread. The editor's context is updated whenever it
//!   changes (its file, text version or carets), for every place the
//!   editor's actions show in, so the main menu, the toolbar and Generate
//!   read a recent answer. A context menu waits for its own, up to
//!   [`MENU_WAIT`], as IntelliJ's menus wait for their background
//!   updates; then it shows with what came.
//! - **Running** an action updates it first on the worker and runs it only
//!   if that leaves it enabled. What it returns is checked (only files it
//!   was given, unchanged since; ranges in their text; new files inside
//!   the project that don't exist) and applied as one change per file.

use std::collections::HashMap;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use oxide_editor::EditorView;
use oxide_ui::kit::{Action, WidgetTree};

use crate::extensions::{
    self, Acted, ActionContribution, ActionPlace, Caret, EventSource, Presentation,
};
use crate::{CtxAct, Workbench};

/// How long a context menu waits for its actions' updates.
pub(crate) const MENU_WAIT: Duration = Duration::from_millis(150);

/// What the workbench keeps of actions' updates.
#[derive(Default)]
pub(crate) struct ActionStates {
    /// Each (action, place)'s last presentation, and the event key it was
    /// for.
    states: HashMap<(Action, ActionPlace), (u64, Presentation)>,
    /// The editor context last asked about.
    asked: Option<u64>,
    /// A context menu waiting for its updates.
    pub(crate) pending: Option<PendingMenu>,
    /// The actions of the main toolbar's buttons, in order.
    pub(crate) toolbar: Vec<Action>,
}

/// A context menu waiting for its actions' updates.
#[derive(Clone, Debug)]
pub(crate) struct PendingMenu {
    pub(crate) menu: MenuKind,
    pub(crate) at: (f32, f32),
    pub(crate) key: u64,
    pub(crate) place: ActionPlace,
    pub(crate) deadline: Instant,
    /// What had the focus when it was asked for.
    pub(crate) focus: Option<oxide_ui::kit::WidgetId>,
    /// The Project view's selection it was asked for (none for other
    /// menus).
    pub(crate) files: Vec<PathBuf>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum MenuKind {
    Editor(PathBuf),
    Project(PathBuf),
    /// Generate, in this editor.
    Generate(oxide_ui::kit::WidgetId),
}

/// A row for a contributed action: its title, icon, whether it's enabled,
/// and what choosing it does.
pub(crate) struct ActionRow {
    pub(crate) title: String,
    pub(crate) icon: Option<oxide_render::Icon>,
    pub(crate) enabled: bool,
    pub(crate) act: CtxAct,
}

/// Byte offsets in `text` as language servers' positions (line, UTF-16
/// column), in one pass over the text however many there are (an action
/// may return an edit for every line).
fn positions(text: &str, bytes: &[usize]) -> HashMap<usize, oxide_lsp::Position> {
    let mut wanted: Vec<usize> = bytes.to_vec();
    wanted.sort_unstable();
    wanted.dedup();
    let mut out = HashMap::with_capacity(wanted.len());
    let (mut line, mut character, mut at) = (0u32, 0u32, 0usize);
    let mut chars = text.char_indices().peekable();
    for b in wanted {
        while let Some(&(i, c)) = chars.peek() {
            if i >= b {
                break;
            }
            if c == '\n' {
                line += 1;
                character = 0;
            } else {
                character += c.len_utf16() as u32;
            }
            at = i + c.len_utf8();
            chars.next();
        }
        debug_assert!(at <= b);
        out.insert(b, oxide_lsp::Position { line, character });
    }
    out
}

/// Whether `rope` holds exactly `text`, compared chunk by chunk.
fn rope_is(rope: &oxide_syntax::Rope, text: &str) -> bool {
    if rope.len_bytes() != text.len() {
        return false;
    }
    let mut at = 0;
    rope.chunks().all(|c| {
        let same = text.as_bytes()[at..at + c.len()] == *c.as_bytes();
        at += c.len();
        same
    })
}

/// Whether `edits` lie in `text`, on character boundaries, apart: none
/// overlap and no two share a start (which of an insertion and a
/// replacement there goes first can't be told, and applying them would
/// replace the inserted text).
fn edits_fit(text: &str, edits: &[(Range<usize>, String)]) -> bool {
    let mut sorted: Vec<&Range<usize>> = edits.iter().map(|(r, _)| r).collect();
    sorted.sort_by_key(|r| (r.start, r.end));
    sorted.iter().all(|r| {
        r.start <= r.end
            && r.end <= text.len()
            && text.is_char_boundary(r.start)
            && text.is_char_boundary(r.end)
    }) && sorted
        .windows(2)
        .all(|w| w[0].end <= w[1].start && w[0].start < w[1].start)
}

/// An action's outcome as one change across files, checked against what
/// it was given: the files it edits must be ones it was given text for,
/// each edit inside that text; new files must be inside `root` (a
/// relative path is taken from there) and not exist.
pub(crate) fn outcome_edit(
    acted: &Acted,
    outcome: &extensions::ActionOutcome,
    root: &Path,
) -> Result<oxide_lsp::WorkspaceEdit, String> {
    let given = |path: &Path| {
        acted
            .event
            .file
            .iter()
            .chain(&acted.event.selected)
            .find(|f| f.path == path)
            .and_then(|f| f.text.as_deref())
    };
    let name = |p: &Path| p.strip_prefix(root).unwrap_or(p).display().to_string();
    let mut changes = Vec::new();
    // Each file's edits together, however many entries name it: checked
    // as one set and applied as one change.
    type Edits = Vec<(Range<usize>, String)>;
    let mut by_file: Vec<(&PathBuf, Edits)> = Vec::new();
    for (path, edits) in &outcome.edits {
        match by_file.iter_mut().find(|(p, _)| *p == path) {
            Some((_, all)) => all.extend(edits.iter().cloned()),
            None => by_file.push((path, edits.clone())),
        }
    }
    for (path, edits) in &by_file {
        let edits = edits.as_slice();
        if edits.is_empty() {
            continue;
        }
        // Changes go by URI: a name that wouldn't come back from one as
        // itself (not UTF-8) could reach another file.
        if oxide_lsp::uri_to_path(&oxide_lsp::path_to_uri(path)).as_deref() != Some(path.as_path())
        {
            return Err(format!(
                "OxIDE can't change {} by a plugin: its name isn't UTF-8",
                name(path)
            ));
        }
        let Some(text) = given(path) else {
            return Err(format!(
                "it tried to change {}, which it wasn't given",
                name(path)
            ));
        };
        if !edits_fit(text, edits) {
            return Err(format!(
                "its edits to {} are outside the text, overlap or share a start",
                name(path)
            ));
        }
        let at = positions(
            text,
            &edits
                .iter()
                .flat_map(|(r, _)| [r.start, r.end])
                .collect::<Vec<_>>(),
        );
        changes.push(oxide_lsp::FileChange::Edit {
            uri: oxide_lsp::path_to_uri(path),
            version: None,
            edits: edits
                .iter()
                .map(|(r, t)| {
                    (
                        oxide_lsp::Range {
                            start: at[&r.start],
                            end: at[&r.end],
                        },
                        t.clone(),
                    )
                })
                .collect(),
        });
    }
    let mut creating: Vec<PathBuf> = Vec::new();
    for (path, text) in &outcome.created {
        let path = root.join(path);
        // No `..` out of the project, and no link out of it either: the
        // folder it goes in, as far as it exists, must be the project's.
        if !path.starts_with(root)
            || path
                .components()
                .any(|c| matches!(c, std::path::Component::ParentDir))
            || !crate::workspace_edit::lands_inside(&path, root)
        {
            return Err(format!(
                "it tried to create {}, outside the project",
                path.display()
            ));
        }
        if path.symlink_metadata().is_ok() {
            return Err(format!("{} already exists", name(&path)));
        }
        if creating.contains(&path) {
            return Err(format!("it tried to create {} twice", name(&path)));
        }
        creating.push(path.clone());
        let uri = oxide_lsp::path_to_uri(&path);
        changes.push(oxide_lsp::FileChange::Create {
            uri: uri.clone(),
            overwrite: false,
            ignore_if_exists: false,
        });
        if !text.is_empty() {
            let start = oxide_lsp::Position {
                line: 0,
                character: 0,
            };
            changes.push(oxide_lsp::FileChange::Edit {
                uri,
                version: None,
                edits: vec![(oxide_lsp::Range { start, end: start }, text.clone())],
            });
        }
    }
    Ok(oxide_lsp::WorkspaceEdit {
        changes,
        ..Default::default()
    })
}

impl Workbench {
    /// The editor's context as an action event's source: the active
    /// editor's file, text, language and carets (none without an editor),
    /// with its text version.
    pub(crate) fn editor_event(
        &self,
        tree: &mut WidgetTree,
        place: ActionPlace,
    ) -> (EventSource, Vec<(PathBuf, u64)>) {
        let mut source = EventSource {
            place,
            root: self.root_dir.clone(),
            file: None,
            language: String::new(),
            carets: Vec::new(),
            selected: Vec::new(),
            stamps: Vec::new(),
        };
        let mut versions = Vec::new();
        if let Some(d) = self.editors.active()
            && let Some(e) = tree.get_mut_quiet::<EditorView>(d.editor)
        {
            let rope = e.buffer.rope().clone();
            source.carets = e
                .buffer
                .selections()
                .iter()
                .map(|s| {
                    let (a, b) = (s.anchor.min(s.head), s.anchor.max(s.head));
                    Caret {
                        offset: rope.char_to_byte(s.head),
                        selection: rope.char_to_byte(a)..rope.char_to_byte(b),
                    }
                })
                .collect();
            versions.push((d.path.clone(), e.buffer.version()));
            source.language = self
                .syntax
                .grammar_name(d.editor)
                .unwrap_or_default()
                .to_string();
            source.file = Some((d.path.clone(), rope));
        }
        (source, versions)
    }

    /// The Project view's selection as an action event's source, with
    /// the text of those open in an editor and their versions.
    pub(crate) fn project_event(
        &self,
        tree: &mut WidgetTree,
        files: &[PathBuf],
    ) -> (EventSource, Vec<(PathBuf, u64)>) {
        let docs = self.all_docs();
        let mut versions = Vec::new();
        let selected: Vec<(PathBuf, Option<oxide_syntax::Rope>)> = files
            .iter()
            .map(|p| {
                let rope = docs
                    .iter()
                    .find(|(_, q)| q == p)
                    .and_then(|(e, _)| tree.get_mut_quiet::<EditorView>(*e))
                    .map(|e| {
                        versions.push((p.clone(), e.buffer.version()));
                        e.buffer.rope().clone()
                    });
                (p.clone(), rope)
            })
            .collect();
        // Asked once, as the popup opens or the action runs (never each
        // frame).
        let stamps = selected
            .iter()
            .filter(|(_, rope)| rope.is_none())
            .map(|(p, _)| {
                std::fs::metadata(p).map_or((0, 0), |m| {
                    let modified = m
                        .modified()
                        .ok()
                        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                        .map_or(0, |d| d.as_nanos() as u64);
                    (modified, m.len())
                })
            })
            .collect();
        let source = EventSource {
            place: ActionPlace::ProjectViewPopup,
            root: self.root_dir.clone(),
            file: None,
            language: String::new(),
            carets: Vec::new(),
            selected,
            stamps,
        };
        (source, versions)
    }

    /// Whether `a` applies to `source`: its extensions match the editor's
    /// file or one of the selected files (any, if it names none).
    fn applies(a: &ActionContribution, source: &EventSource) -> bool {
        a.extensions.is_empty()
            || source
                .file
                .iter()
                .map(|(p, _)| p)
                .chain(source.selected.iter().map(|(p, _)| p))
                .any(|p| a.applies_to(p))
    }

    /// `a`'s presentation at `place` for the event keyed `key`: its last
    /// update's (`fresh` says whether that was for this event), or the
    /// manifest's for one without an update step.
    fn presentation(
        &self,
        a: &ActionContribution,
        place: ActionPlace,
        key: u64,
    ) -> (Presentation, bool) {
        if a.update.is_none() {
            return (Presentation::default(), true);
        }
        match self.action_states.states.get(&(a.action.clone(), place)) {
            Some((k, p)) => (p.clone(), *k == key),
            None => (Presentation::default(), false),
        }
    }

    /// Ask for the updates of the actions at `places` for `source`.
    fn ask_updates(&mut self, source: EventSource, key: u64, places: &[ActionPlace]) {
        let actions: Vec<_> = self
            .extensions
            .actions
            .iter()
            .filter(|a| Self::applies(a, &source))
            .flat_map(|a| {
                places
                    .iter()
                    .filter(|p| **p == ActionPlace::MainMenu || a.places.contains(p))
                    .filter_map(|p| Some((a.action.clone(), *p, a.update.clone()?)))
            })
            .collect();
        if actions.is_empty() {
            return;
        }
        let wake = self.waker.clone();
        self.runner.update(extensions::UpdateJob {
            key,
            source,
            actions,
            wake: Box::new(move || {
                if let Some(w) = &wake {
                    w.wake();
                }
            }),
        });
    }

    /// Each frame and wake: keep the editor context's updates current,
    /// take finished ones, and show a context menu whose updates came (or
    /// whose wait is over).
    pub(crate) fn run_action_updates(&mut self, tree: &mut WidgetTree) {
        let updated: Vec<extensions::Updated> = self
            .runner
            .updated
            .lock()
            .map(|mut v| v.drain(..).collect())
            .unwrap_or_default();
        for (action, place, key, p) in updated {
            self.action_states.states.insert((action, place), (key, p));
        }
        let updates = self.extensions.actions.iter().any(|a| a.update.is_some());
        let toolbar = self
            .extensions
            .actions
            .iter()
            .any(|a| a.places.contains(&ActionPlace::MainToolbar));
        if updates || toolbar {
            let (source, versions) = self.editor_event(tree, ActionPlace::MainMenu);
            let key = source.key(&versions);
            if updates && self.action_states.asked != Some(key) {
                self.action_states.asked = Some(key);
                self.ask_updates(
                    source.clone(),
                    key,
                    &[
                        ActionPlace::MainMenu,
                        ActionPlace::EditorPopup,
                        ActionPlace::Generate,
                        ActionPlace::MainToolbar,
                    ],
                );
            }
            self.sync_toolbar_actions(tree, &source, key);
        }
        if let Some(p) = self.action_states.pending.clone()
            && !self.menu_context_holds(tree, &p)
        {
            // Dismissed or moved on from (another tab, a click, a key):
            // the menu was for what's gone.
            self.action_states.pending = None;
        }
        if let Some(p) = self.action_states.pending.clone() {
            let ready = self
                .extensions
                .actions
                .iter()
                .filter(|a| a.update.is_some() && a.places.contains(&p.place))
                .all(|a| self.presentation(a, p.place, p.key).1);
            if ready || Instant::now() >= p.deadline {
                self.action_states.pending = None;
                match p.menu {
                    MenuKind::Editor(path) => self.show_editor_menu_now(tree, &path, p.at),
                    MenuKind::Project(path) => self.show_project_menu_now(tree, &path, p.at),
                    MenuKind::Generate(editor) => self.ask_refactor_now(
                        tree,
                        editor,
                        crate::intentions::Refactoring::Generate,
                    ),
                }
            } else {
                let r = tree.frame(self.status_left);
                tree.invalidate_at(r, p.deadline);
            }
        }
    }

    /// Whether what a waiting menu was asked for is still so: the same
    /// focus, and the same context (file, text, carets or selection).
    fn menu_context_holds(&mut self, tree: &mut WidgetTree, p: &PendingMenu) -> bool {
        if tree.focused() != p.focus {
            return false;
        }
        match &p.menu {
            MenuKind::Editor(_) | MenuKind::Generate(_) => {
                let (source, versions) = self.editor_event(tree, p.place);
                source.key(&versions) == p.key
            }
            // The selection, from the view alone: this runs each frame,
            // so it reads nothing from disk (a closed file changed while
            // the menu waits is caught when its action runs).
            MenuKind::Project(path) => p.files == self.project_menu_files(tree, path),
        }
    }

    /// The main toolbar's buttons for the editor context keyed `key`, as
    /// their updates have them; the run widget changed only if they did.
    fn sync_toolbar_actions(&mut self, tree: &mut WidgetTree, source: &EventSource, key: u64) {
        let place = ActionPlace::MainToolbar;
        let mut actions = Vec::new();
        let buttons: Vec<crate::run_widget::ToolbarAction> = self
            .extensions
            .actions
            .iter()
            .filter(|a| a.places.contains(&place))
            .filter_map(|a| {
                let icon = a.icon.clone()?;
                let (p, _) = self.presentation(a, place, key);
                let applies = Self::applies(a, source);
                (p.visible && applies).then(|| {
                    actions.push(a.action.clone());
                    crate::run_widget::ToolbarAction {
                        icon,
                        title: p.title.clone().unwrap_or_else(|| a.title.clone()),
                        enabled: p.enabled,
                    }
                })
            })
            .collect();
        // Which action each button runs, whether or not they look the
        // same as before (two actions may look alike).
        self.action_states.toolbar = actions;
        let same = tree
            .get_mut_quiet::<crate::run_widget::RunWidget>(self.run_widget)
            .is_some_and(|w| w.extras() == buttons.as_slice());
        if same {
            return;
        }
        if let Some(w) = tree.get_mut::<crate::run_widget::RunWidget>(self.run_widget) {
            w.set_extras(buttons);
        }
        let f = tree.frame(self.run_widget);
        tree.invalidate(f);
    }

    /// Before a context menu shows: whether it waits for its actions'
    /// updates (asked now, shown by [`Workbench::run_action_updates`]).
    pub(crate) fn menu_waits(
        &mut self,
        tree: &mut WidgetTree,
        menu: MenuKind,
        place: ActionPlace,
        source: EventSource,
        versions: &[(PathBuf, u64)],
        at: (f32, f32),
    ) -> bool {
        let key = source.key(versions);
        let stale = self
            .extensions
            .actions
            .iter()
            .filter(|a| a.places.contains(&place) && Self::applies(a, &source))
            .any(|a| !self.presentation(a, place, key).1);
        if !stale {
            return false;
        }
        self.ask_updates(source, key, &[place]);
        let deadline = Instant::now() + MENU_WAIT;
        let files = match &menu {
            MenuKind::Project(path) => self.project_menu_files(tree, path),
            _ => Vec::new(),
        };
        self.action_states.pending = Some(PendingMenu {
            menu,
            at,
            key,
            place,
            deadline,
            focus: tree.focused(),
            files,
        });
        let r = tree.frame(self.status_left);
        tree.invalidate_at(r, deadline);
        true
    }

    /// Before Generate shows: whether it waits for its actions' updates
    /// for the caret as it is now (asked by the editor's context each
    /// frame), shown by [`Workbench::run_action_updates`].
    pub(crate) fn generate_waits(
        &mut self,
        tree: &mut WidgetTree,
        editor: oxide_ui::kit::WidgetId,
    ) -> bool {
        let place = ActionPlace::Generate;
        let (source, versions) = self.editor_event(tree, place);
        self.menu_waits(
            tree,
            MenuKind::Generate(editor),
            place,
            source,
            &versions,
            (0.0, 0.0),
        )
    }

    /// The rows of the actions at `place` for `source` (keyed `key`), as
    /// their updates have them: hidden ones left out.
    pub(crate) fn action_rows(
        &self,
        place: ActionPlace,
        source: &EventSource,
        key: u64,
        files: &[PathBuf],
    ) -> Vec<ActionRow> {
        self.extensions
            .actions
            .iter()
            .filter(|a| a.places.contains(&place) && Self::applies(a, source))
            .filter_map(|a| {
                let (p, _) = self.presentation(a, place, key);
                p.visible.then(|| ActionRow {
                    title: p.title.clone().unwrap_or_else(|| a.title.clone()),
                    icon: a.icon.clone(),
                    enabled: p.enabled,
                    act: CtxAct::ExtensionAction(a.action.clone(), place, files.to_vec()),
                })
            })
            .collect()
    }

    /// Whether a contributed action is enabled from the main menu, a key
    /// or Find Action: it applies to the active file and its last update
    /// has it enabled and shown.
    pub(crate) fn extension_action_enabled(&self, a: &ActionContribution) -> bool {
        // With no editor, only one that isn't for files and says, through
        // its update, when it applies; with one, only one for its file.
        let applies = match self.editors.active() {
            None => a.extensions.is_empty() && a.update.is_some(),
            Some(d) => a.applies_to(&d.path),
        };
        if !applies {
            return false;
        }
        // As its last update has it.
        match self
            .action_states
            .states
            .get(&(a.action.clone(), ActionPlace::MainMenu))
        {
            Some((_, p)) => p.enabled && p.visible,
            None => true,
        }
    }

    /// Run a contributed action from `place`; `files` are the Project
    /// view's selection for its menu. Whether `action` is one.
    pub(crate) fn run_extension_action(
        &mut self,
        tree: &mut WidgetTree,
        action: &Action,
        place: ActionPlace,
        files: &[PathBuf],
    ) -> bool {
        let extensions = self.extensions.clone();
        let Some(a) = extensions.actions.iter().find(|a| a.action == *action) else {
            return false;
        };
        let (source, versions) = if place == ActionPlace::ProjectViewPopup {
            self.project_event(tree, files)
        } else {
            self.editor_event(tree, place)
        };
        if !Self::applies(a, &source) {
            return true;
        }
        let wake = self.waker.clone();
        self.runner.run_action(a, source, versions, move || {
            if let Some(w) = &wake {
                w.wake();
            }
        });
        true
    }

    /// What finished actions did, applied: refused whole if it edits a
    /// file it wasn't given, or one changed since.
    pub(crate) fn apply_acted(&mut self, tree: &mut WidgetTree) {
        let acted: Vec<Acted> = self
            .runner
            .acted
            .lock()
            .map(|mut v| v.drain(..).collect())
            .unwrap_or_default();
        for a in acted {
            let outcome = match &a.outcome {
                // Its update had it off.
                None => continue,
                Some(Err(e)) => {
                    self.notice = Some(format!("{} failed: {e}", a.title));
                    continue;
                }
                Some(Ok(o)) => o,
            };
            if let Err(e) = self.apply_outcome(tree, &a, outcome) {
                self.notice = Some(format!("{}: {e}; nothing was changed", a.title));
                continue;
            }
            if let Some(m) = &outcome.message {
                self.notice = Some(m.clone());
            }
        }
    }

    fn apply_outcome(
        &mut self,
        tree: &mut WidgetTree,
        a: &Acted,
        outcome: &extensions::ActionOutcome,
    ) -> Result<(), String> {
        let edit = outcome_edit(a, outcome, &self.root_dir)?;
        // Changed since it was given: an open file's version, a closed
        // one's text.
        let docs = self.all_docs();
        // The files it changes, and the editor's file when it moves the
        // carets there: a caret's offset is in the text it was given.
        let caret_file = outcome
            .carets
            .as_ref()
            .and(a.event.file.as_ref())
            .map(|f| f.path.clone());
        // Each once, however many entries name it.
        let mut touched: Vec<&PathBuf> = Vec::new();
        for p in outcome
            .edits
            .iter()
            .filter(|(_, e)| !e.is_empty())
            .map(|(p, _)| p)
            .chain(caret_file.as_ref())
        {
            if !touched.contains(&p) {
                touched.push(p);
            }
        }
        for path in touched {
            let was = a.versions.iter().find(|(p, _)| p == path).map(|(_, v)| *v);
            // The text it was given for the file.
            let given = a
                .event
                .file
                .iter()
                .chain(&a.event.selected)
                .find(|f| f.path == *path)
                .and_then(|f| f.text.as_deref());
            // The version, and the text too (compared in place, not
            // copied): a file closed and opened again meanwhile starts at
            // version 0 with what's on disk.
            let open = docs
                .iter()
                .find(|(_, p)| p == path)
                .and_then(|(e, _)| tree.get_mut_quiet::<EditorView>(*e))
                .map(|e| {
                    let rope = e.buffer.rope();
                    let text = given.is_some_and(|g| rope_is(&rope, g));
                    (e.buffer.version(), text)
                });
            let same = match (open, was) {
                (Some((now, text)), Some(then)) => now == then && text,
                (Some(_), None) => false,
                (None, Some(_)) => false,
                (None, None) => oxide_text::read_text(path)
                    .ok()
                    .is_some_and(|(t, _)| Some(t.as_str()) == given),
            };
            if !same {
                let name = path.strip_prefix(&self.root_dir).unwrap_or(path);
                return Err(format!("{} changed while it ran", name.display()));
            }
        }
        // All or nothing: a file that can't be made or written undoes the
        // rest, and then no carets move and no message says it worked.
        if !edit.changes.is_empty() {
            self.try_apply_edit(tree, &edit)?;
        }
        // The carets afterwards, in the editor's new text.
        if let Some(carets) = &outcome.carets
            && let Some(file) = &a.event.file
            && let Some((editor, _)) = docs.iter().find(|(_, p)| *p == file.path)
            && let Some(e) = tree.get_mut_quiet::<EditorView>(*editor)
        {
            let rope = e.buffer.rope().clone();
            let text = rope.to_string();
            let char_at = |b: usize| {
                (b <= text.len() && text.is_char_boundary(b)).then(|| rope.byte_to_char(b))
            };
            let all: Option<Vec<oxide_text::Selection>> = carets
                .iter()
                .map(|c| {
                    let head = char_at(c.offset)?;
                    let (s, t) = (char_at(c.selection.start)?, char_at(c.selection.end)?);
                    let anchor = if head == s { t } else { s };
                    Some(oxide_text::Selection { anchor, head })
                })
                .collect();
            if let Some(all) = all.filter(|v| !v.is_empty()) {
                for r in e.set_selections(&all) {
                    tree.invalidate(r);
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::extensions::{ActionEvent, ActionOutcome, GivenFile};

    fn acted(root: &Path, text: &str) -> Acted {
        Acted {
            title: "T".into(),
            event: ActionEvent {
                place: ActionPlace::MainMenu,
                root: root.to_path_buf(),
                file: Some(GivenFile {
                    path: root.join("a.txt"),
                    text: Some(text.into()),
                }),
                language: String::new(),
                carets: Vec::new(),
                selected: vec![GivenFile {
                    path: root.join("dir"),
                    text: None,
                }],
            },
            versions: vec![(root.join("a.txt"), 1)],
            outcome: None,
        }
    }

    /// Edits become positions in the text given; files it wasn't given,
    /// edits outside the text or overlapping, and new files outside the
    /// project are refused.
    #[test]
    fn an_outcome_is_checked_against_what_was_given() {
        let dir = std::env::temp_dir().join(format!("oxide-outcome-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let root = &dir.canonicalize().unwrap();
        let a = acted(root, "ab\né x\n");
        let o = ActionOutcome {
            edits: vec![(root.join("a.txt"), vec![(5..6, "y".into())])],
            created: vec![("new/b.txt".into(), "hi".into())],
            ..Default::default()
        };
        let e = outcome_edit(&a, &o, root).unwrap();
        assert_eq!(e.changes.len(), 3);
        let oxide_lsp::FileChange::Edit { edits, .. } = &e.changes[0] else {
            panic!()
        };
        // Line 1, after "é" (two bytes, one UTF-16 unit).
        assert_eq!((edits[0].0.start.line, edits[0].0.start.character), (1, 1));
        assert!(
            matches!(&e.changes[1], oxide_lsp::FileChange::Create { uri, .. } if uri.ends_with("/new/b.txt"))
        );

        let bad = |o: ActionOutcome| outcome_edit(&a, &o, root).unwrap_err();
        assert!(
            bad(ActionOutcome {
                edits: vec![(root.join("other.txt"), vec![(0..0, "x".into())])],
                ..Default::default()
            })
            .contains("wasn't given")
        );
        // A folder it was given has no text.
        assert!(
            bad(ActionOutcome {
                edits: vec![(root.join("dir"), vec![(0..0, "x".into())])],
                ..Default::default()
            })
            .contains("wasn't given")
        );
        // Splitting "é".
        assert!(
            bad(ActionOutcome {
                edits: vec![(root.join("a.txt"), vec![(4..4, "x".into())])],
                ..Default::default()
            })
            .contains("outside")
        );
        assert!(
            bad(ActionOutcome {
                edits: vec![(
                    root.join("a.txt"),
                    vec![(0..2, "x".into()), (1..3, "y".into())]
                )],
                ..Default::default()
            })
            .contains("overlap")
        );
        assert!(
            bad(ActionOutcome {
                created: vec![("../x.txt".into(), String::new())],
                ..Default::default()
            })
            .contains("outside the project")
        );
        assert!(
            bad(ActionOutcome {
                created: vec![("/etc/x.txt".into(), String::new())],
                ..Default::default()
            })
            .contains("outside the project")
        );
        // Two entries for one file are one set of edits: checked together
        // (these two overlap) and made one change.
        assert!(
            bad(ActionOutcome {
                edits: vec![
                    (root.join("a.txt"), vec![(0..2, "x".into())]),
                    (root.join("a.txt"), vec![(1..3, "y".into())]),
                ],
                ..Default::default()
            })
            .contains("overlap")
        );
        // An insertion and a replacement at one start, in two entries.
        assert!(
            bad(ActionOutcome {
                edits: vec![
                    (root.join("a.txt"), vec![(0..0, "X".into())]),
                    (root.join("a.txt"), vec![(0..1, "Y".into())]),
                ],
                ..Default::default()
            })
            .contains("overlap")
        );
        let two = outcome_edit(
            &a,
            &ActionOutcome {
                edits: vec![
                    (root.join("a.txt"), vec![(0..1, "XX".into())]),
                    (root.join("a.txt"), vec![(2..3, "Y".into())]),
                ],
                ..Default::default()
            },
            root,
        )
        .unwrap();
        assert_eq!(two.changes.len(), 1);
        // One new file twice; one where a file is in the way; one through
        // a link out of the project.
        assert!(
            bad(ActionOutcome {
                created: vec![("c.txt".into(), "1".into()), ("c.txt".into(), "2".into())],
                ..Default::default()
            })
            .contains("twice")
        );
        std::fs::write(root.join("blocker"), "").unwrap();
        assert!(
            bad(ActionOutcome {
                created: vec![("blocker/new.txt".into(), String::new())],
                ..Default::default()
            })
            .contains("outside the project")
        );
        #[cfg(unix)]
        {
            let outside =
                std::env::temp_dir().join(format!("oxide-outside-{}", std::process::id()));
            std::fs::create_dir_all(&outside).unwrap();
            std::os::unix::fs::symlink(&outside, root.join("link")).unwrap();
            assert!(
                bad(ActionOutcome {
                    created: vec![("link/new.txt".into(), String::new())],
                    ..Default::default()
                })
                .contains("outside the project")
            );
            let _ = std::fs::remove_dir_all(&outside);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Positions found in one pass match counting from the start, UTF-16
    /// columns included.
    #[test]
    fn positions_are_lines_and_utf16_columns() {
        let text = "ab\né😀x\n\nz";
        let at = positions(text, &[0, 3, 5, 9, 10, 12, 13, 3]);
        let p = |b: usize| (at[&b].line, at[&b].character);
        assert_eq!(p(0), (0, 0));
        assert_eq!(p(3), (1, 0));
        assert_eq!(p(5), (1, 1));
        assert_eq!(p(9), (1, 3));
        assert_eq!(p(10), (1, 4));
        assert_eq!(p(12), (3, 0));
        assert_eq!(p(13), (3, 1));
    }

    /// A file whose name isn't UTF-8 can't be changed: changes go by URI,
    /// and its name wouldn't come back from one as itself.
    #[cfg(unix)]
    #[test]
    fn a_name_that_isn_t_utf8_is_refused() {
        use std::os::unix::ffi::OsStrExt;
        let root = Path::new("/p");
        let odd = root.join(std::ffi::OsStr::from_bytes(b"a\xff.txt"));
        let mut a = acted(root, "abc");
        a.event.file.as_mut().unwrap().path = odd.clone();
        let o = ActionOutcome {
            edits: vec![(odd, vec![(0..1, "x".into())])],
            ..Default::default()
        };
        assert!(
            outcome_edit(&a, &o, root)
                .unwrap_err()
                .contains("isn't UTF-8")
        );
    }
}
