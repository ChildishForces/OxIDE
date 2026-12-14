//! What ⌥⏎ offers for a problem's inspection (D-710), IntelliJ's
//! submenu of a quick fix: **Fix all '…' problems in file**, **Suppress
//! for statement / function / module** (the language's attribute, else a
//! `noinspection` comment), **Disable inspection**, **Disable
//! highlighting, keep fix**, and **Edit inspection profile setting**; and
//! the fixes of OxIDE's own inspections at the caret.

use std::collections::HashMap;
use std::ops::Range;

use oxide_editor::EditorView;
use oxide_ui::kit::{WidgetId, WidgetTree};

use crate::inspections::{Fix, FixAction, Level};
use crate::{CtxCommand, Workbench, intentions, language};

/// A big text's suppression comments are still being found on a worker
/// (D-715), so its problems can't be fixed in bulk yet.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SuppressionsPending;

/// The longest a Fix All waits for a big file's suppression comments and
/// its own inspections of the text (D-1797190759).
pub(crate) const FIX_ALL_WAIT: std::time::Duration = std::time::Duration::from_secs(10);

/// An inspection command chosen in ⌥⏎.
#[derive(Clone)]
pub(crate) enum InspectionCommand {
    /// A local problem's fix, for the text version it was found in.
    LocalFix(WidgetId, u64, Fix),
    /// Every problem of the inspection in the file, fixed.
    FixAll(WidgetId, String),
    /// Edits (bytes) that suppress it, for the version.
    Suppress(WidgetId, u64, Vec<(Range<usize>, String)>),
    Disable(String),
    KeepFix(String),
    Edit(String),
}

/// ⌥⏎'s inspection rows for the caret: local fixes to list first (each
/// with its options), and each problem's options by its message (to go
/// under a server's fix for it, or a row of their own).
#[derive(Default)]
pub(crate) struct ProblemCommands {
    pub leading: Vec<intentions::Command>,
    pub options: HashMap<usize, Vec<intentions::Command>>,
    /// (message, line, inspection title, options).
    pub problems: Vec<(String, u32, String, Vec<intentions::Command>)>,
}

impl Workbench {
    fn ctx_command(&mut self, title: String, c: InspectionCommand) -> intentions::Command {
        let tag = self.ctx_commands.len();
        self.ctx_commands.push(CtxCommand::Inspection(c));
        intentions::Command {
            title,
            icon: None,
            preview: String::new(),
            tag,
        }
    }

    /// The inspection rows for `editor`'s caret.
    pub(crate) fn problem_commands(
        &mut self,
        tree: &mut WidgetTree,
        editor: WidgetId,
    ) -> ProblemCommands {
        let mut out = ProblemCommands::default();
        let Some(path) = self.path_of(editor) else {
            return out;
        };
        let Some(e) = tree.get_mut_quiet::<EditorView>(editor) else {
            return out;
        };
        let version = e.buffer.version();
        let caret = e.buffer.caret();
        let rope = e.buffer.rope().clone();
        let pos = e.buffer.utf16_position(caret);
        let byte = rope.char_to_byte(caret);
        let text = rope.to_string();
        let line_start = rope.line_to_byte(rope.char_to_line(caret));
        let resolver = self.analysis.resolver.clone();
        let at: Vec<oxide_lsp::Diagnostic> = self
            .analysis
            .diagnostics_of(editor)
            .iter()
            .filter(|d| {
                let (s, en) = (
                    (d.range.start.line, d.range.start.character),
                    (d.range.end.line, d.range.end.character),
                );
                s <= pos && pos <= en
            })
            .cloned()
            .collect();
        let comment = self.comment_prefix(&path);
        let locals = self.local_runner.at(editor, version, byte);
        let mut seen: Vec<String> = Vec::new();
        for d in &at {
            let Some(id) = resolver.id_of(&path, d) else {
                continue;
            };
            if seen.contains(&id) {
                continue;
            }
            seen.push(id.clone());
            let title = resolver
                .defs
                .get(&id)
                .map_or_else(|| id.clone(), |def| def.title.clone());
            // Only for fixes that need no choice (D-717: not a typo's).
            let batch = resolver.defs.get(&id).is_none_or(|d| d.batch);
            let mut options = Vec::new();
            if batch {
                options.push(self.ctx_command(
                    format!("Fix all '{title}' problems in file"),
                    InspectionCommand::FixAll(editor, id.clone()),
                ));
            }
            for s in resolver.suppressions(&path, &text, line_start, &id, comment.as_deref()) {
                let c = InspectionCommand::Suppress(editor, version, s.edits);
                options.push(self.ctx_command(s.title, c));
            }
            options.push(self.ctx_command(
                "Disable inspection".into(),
                InspectionCommand::Disable(id.clone()),
            ));
            if resolver.level_of_in(&id, &path).0 != Level::Information {
                options.push(self.ctx_command(
                    "Disable highlighting, keep fix".into(),
                    InspectionCommand::KeepFix(id.clone()),
                ));
            }
            options.push(self.ctx_command(
                "Edit inspection profile setting".into(),
                InspectionCommand::Edit(id.clone()),
            ));
            // The local fixes of this problem, with the options.
            let mut fixed = false;
            for lf in locals.iter().filter(|l| l.id == id) {
                for fix in &lf.fixes {
                    let mut c = self.ctx_command(
                        fix.title.clone(),
                        InspectionCommand::LocalFix(editor, version, fix.clone()),
                    );
                    // What it leaves, as a server fix's preview.
                    c.preview = match &fix.action {
                        FixAction::Edits(edits) => {
                            let i = language::Intention {
                                id: "inspection-fix",
                                title: fix.title.clone(),
                                edits: edits.clone(),
                                caret: None,
                            };
                            let after = intentions::apply_native(&text, &i);
                            let lang = language::file_ext(&path).unwrap_or_default();
                            intentions::preview(&text, &after)
                                .map(|code| format!("```{lang}\n{code}\n```"))
                                .unwrap_or_default()
                        }
                        _ => String::new(),
                    };
                    out.options.insert(c.tag, options.clone());
                    out.leading.push(c);
                    fixed = true;
                }
            }
            if !fixed {
                out.problems
                    .push((d.message.clone(), d.range.start.line, title, options));
            }
        }
        out
    }

    /// A language's line comment, for `noinspection` comments.
    fn comment_prefix(&self, path: &std::path::Path) -> Option<String> {
        let ext = language::file_ext(path).unwrap_or_default();
        self.comments
            .iter()
            .find(|c| c.extensions.contains(&ext.as_str()))
            .and_then(|c| c.line)
            .map(str::to_string)
    }

    /// An inspection command chosen.
    pub(crate) fn run_inspection_command(&mut self, tree: &mut WidgetTree, c: InspectionCommand) {
        match c {
            InspectionCommand::LocalFix(editor, version, fix) => {
                self.apply_local_fix(tree, editor, version, &fix);
            }
            InspectionCommand::FixAll(editor, id) => self.fix_all(tree, editor, &id),
            InspectionCommand::Suppress(editor, version, edits) => {
                self.apply_byte_edits(tree, editor, version, "Suppress", edits);
            }
            InspectionCommand::Disable(id) => {
                self.change_profile(tree, |p| p.set_enabled(&id, Some(false)));
            }
            InspectionCommand::KeepFix(id) => {
                self.change_profile(tree, |p| p.set_level(&id, Some(Level::Information)));
            }
            InspectionCommand::Edit(id) => self.show_inspection_settings(tree, Some(&id)),
        }
    }

    /// The current profile changed, saved and applied.
    pub(crate) fn change_profile(
        &mut self,
        tree: &mut WidgetTree,
        f: impl FnOnce(&mut crate::inspections::Profile),
    ) {
        let mut store = crate::inspections::Store::from_settings(&self.settings);
        f(store.profile_mut());
        store.write(&mut self.settings);
        self.save_settings();
        self.apply_settings(tree);
    }

    /// Settings ▸ Editor ▸ Inspections, at an inspection.
    pub(crate) fn show_inspection_settings(&mut self, tree: &mut WidgetTree, id: Option<&str>) {
        crate::inspections_page::select_next(id);
        self.settings_dialog.show(tree, &self.settings, true);
        self.settings_dialog
            .select_page(tree, crate::inspections::PAGE);
    }

    /// Byte edits to `editor`'s text, if it's still `version`: one undo
    /// step, the caret kept.
    pub(crate) fn apply_byte_edits(
        &mut self,
        tree: &mut WidgetTree,
        editor: WidgetId,
        version: u64,
        title: &str,
        edits: Vec<(Range<usize>, String)>,
    ) -> bool {
        let rects = match tree.get_mut_quiet::<EditorView>(editor) {
            Some(e) if e.buffer.version() == version => {
                let i = language::Intention {
                    id: "inspection-fix",
                    title: title.to_string(),
                    edits,
                    caret: None,
                };
                let edits = intentions::char_edits(&e.buffer.rope(), &i);
                e.apply_edits_keeping_caret(edits)
            }
            _ => {
                self.notice = Some(format!("The file changed: “{title}” not applied"));
                return false;
            }
        };
        for r in rects {
            tree.invalidate(r);
        }
        true
    }

    fn apply_local_fix(
        &mut self,
        tree: &mut WidgetTree,
        editor: WidgetId,
        version: u64,
        fix: &Fix,
    ) {
        match &fix.action {
            FixAction::Edits(edits) => {
                self.apply_byte_edits(tree, editor, version, &fix.title, edits.clone());
            }
            FixAction::Run(f) => {
                f();
                self.local_runner.again();
            }
            FixAction::Rename(range, name) => {
                let Some(e) = tree.get_mut_quiet::<EditorView>(editor) else {
                    return;
                };
                if e.buffer.version() != version {
                    return;
                }
                let rope = e.buffer.rope().clone();
                let at = rope.byte_to_char(range.start.min(rope.len_bytes()));
                let at = e.buffer.utf16_position(at);
                self.analysis.rename(tree, editor, at, name);
            }
        }
    }

    /// Fix All: a local inspection's problems fixed at once (each one's
    /// first fix that edits); a server's asked for their fixes, applied
    /// when they come (`finish_fix_all`).
    fn fix_all(&mut self, tree: &mut WidgetTree, editor: WidgetId, id: &str) {
        let Some(e) = tree.get_mut_quiet::<EditorView>(editor) else {
            return;
        };
        let version = e.buffer.version();
        match self.fix_local_all(tree, editor, None, version, id) {
            Ok(Some(n)) => {
                self.notice = Some(match n {
                    0 => "No fixes to apply".to_string(),
                    1 => "Fixed 1 problem".to_string(),
                    n => format!("Fixed {n} problems"),
                });
                return;
            }
            // Asked again when they're in (`fix_all_when_suppressions_in`).
            Err(SuppressionsPending) => {
                let path = self.path_of(editor);
                // One waits at a time: an earlier one is canceled, and
                // says so.
                let replaced = self
                    .fix_all_waiting
                    .take()
                    .is_some_and(|(e, i, ..)| e != editor || i != id);
                let since = std::time::Instant::now();
                self.fix_all_waiting = path.map(|p| (editor, id.to_string(), p, since));
                // A frame at its deadline, should nothing else come.
                tree.invalidate_at(
                    oxide_render::Rect::new(0.0, 0.0, 1.0, 1.0),
                    since + FIX_ALL_WAIT,
                );
                self.notice = Some(if replaced {
                    "The earlier Fix all was canceled; reading this file's noinspection comments first…"
                        .into()
                } else {
                    "Reading the file's noinspection comments first…".into()
                });
                return;
            }
            Ok(None) => {}
        }
        let Some(path) = self.path_of(editor) else {
            return;
        };
        let resolver = self.analysis.resolver.clone();
        let problems: Vec<oxide_lsp::Diagnostic> = self
            .analysis
            .diagnostics_of(editor)
            .iter()
            .filter(|d| resolver.id_of(&path, d).as_deref() == Some(id))
            .cloned()
            .collect();
        if problems.is_empty() || !self.analysis.fix_all(tree, editor, &problems) {
            self.notice = Some("No fixes to apply".into());
        }
    }

    /// A local inspection's problems in `editor` all fixed (each one's
    /// first fix that edits, leaving out overlaps), as one edit: how many,
    /// or `None` when it has none there (D-713: Code Cleanup's too).
    /// `path` is the editor's file when the caller knows it (Code
    /// Cleanup's hidden editors, which `path_of` doesn't find); else it's
    /// looked up.
    pub(crate) fn fix_local_all(
        &mut self,
        tree: &mut WidgetTree,
        editor: WidgetId,
        path: Option<&std::path::Path>,
        version: u64,
        id: &str,
    ) -> Result<Option<usize>, SuppressionsPending> {
        let mut local = self.local_runner.all_of(editor, version, id);
        // Not those a `noinspection` comment suppresses: only what the
        // editor and Problems show is fixed (as `analysis::resolve` drops
        // them, and a server's Fix all takes only those shown). The
        // suppressor looks for the comments in the whole text (a marker
        // may straddle the rope's chunks) and is cached by it.
        if !local.is_empty()
            && let Some(path) = path
                .map(std::path::Path::to_path_buf)
                .or_else(|| self.path_of(editor))
            && let Some(e) = tree.get_mut_quiet::<EditorView>(editor)
            && e.buffer.version() == version
        {
            let rope = e.buffer.rope().clone();
            // A big text's are found on a worker (D-715): until they're
            // in, nothing is fixed (not by an older text's).
            let later = self.analysis.resuppress_later(&path);
            let Some(s) = self
                .analysis
                .resolver
                .suppressor_exact(&path, &rope, |w| w == id, later)
            else {
                return Err(SuppressionsPending);
            };
            local.retain(|lf| {
                let line = rope.byte_to_line(lf.range.start.min(rope.len_bytes()));
                !s.suppressed(line, id)
            });
        }
        if local.is_empty() {
            return Ok(None);
        }
        // Fixes that ask (a typo's word) aren't applied in bulk (D-717).
        if self
            .analysis
            .resolver
            .defs
            .get(id)
            .is_some_and(|d| !d.batch)
        {
            return Ok(Some(0));
        }
        let mut edits: Vec<(Range<usize>, String)> = Vec::new();
        let mut n = 0;
        for lf in &local {
            let Some(FixAction::Edits(ed)) = lf
                .fixes
                .iter()
                .map(|f| &f.action)
                .find(|a| matches!(a, FixAction::Edits(_)))
            else {
                continue;
            };
            if ed
                .iter()
                .any(|(r, _)| edits.iter().any(|(o, _)| clash(r, o)))
            {
                continue;
            }
            edits.extend(ed.iter().cloned());
            n += 1;
        }
        if n == 0 {
            return Ok(Some(0));
        }
        edits.sort_by_key(|(r, _)| r.start);
        if self.apply_byte_edits(tree, editor, version, "Fix all", edits) {
            Ok(Some(n))
        } else {
            Ok(Some(0))
        }
    }

    /// A Fix All that waited for a big file's suppression comments (D-715):
    /// run once the worker finding them is done (it wakes the window), on
    /// the text as it is then. Given up if the editor closed, or its file
    /// moved meanwhile: what was found for the old path isn't the new
    /// one's (a fix may depend on where the file is).
    pub(crate) fn fix_all_when_suppressions_in(&mut self, tree: &mut WidgetTree) {
        let Some((editor, _, asked, since)) = &self.fix_all_waiting else {
            return;
        };
        // Bounded: with no inspections coming (Power Save Mode), or a
        // worker that never answers, it's canceled.
        if since.elapsed() >= FIX_ALL_WAIT {
            self.fix_all_waiting = None;
            self.notice =
                Some("Fix all was canceled: the file's inspections weren't ready in time".into());
            return;
        }
        let Some(path) = self.path_of(*editor) else {
            self.fix_all_waiting = None;
            return;
        };
        if path != *asked {
            self.fix_all_waiting = None;
            self.notice = Some("The file moved, so Fix all was canceled".into());
            return;
        }
        if self.analysis.resolver.finding_suppressions(&path) {
            return;
        }
        // The text edited meanwhile: its own inspections' results for it
        // first (none yet isn't none found). Their run wakes the window.
        let editor = *editor;
        if self.local_runner.inspects(&path) && !self.local_runner.current(tree, editor) {
            return;
        }
        if let Some((editor, id, _, since)) = self.fix_all_waiting.take() {
            self.fix_all(tree, editor, &id);
            // Waiting again (the text changed): still from when it was
            // asked, so the deadline holds.
            if let Some(w) = self.fix_all_waiting.as_mut()
                && w.0 == editor
                && w.1 == id
            {
                w.3 = since;
            }
        }
    }

    /// The server's fixes for Fix All came back: each problem's (its only
    /// quick fix, else its preferred one, else the one most problems
    /// share) applied together, leaving out any that overlap.
    pub(crate) fn finish_fix_all(&mut self, tree: &mut WidgetTree) {
        let Some((editor, version, per_problem)) = self.analysis.fix_all_result.take() else {
            return;
        };
        let current = tree
            .get_mut_quiet::<EditorView>(editor)
            .is_some_and(|e| e.buffer.version() == version);
        if !current {
            self.notice = Some("The file changed: Fix all not applied".into());
            return;
        }
        let edit = merge_fixes(&per_problem);
        let n = edit.as_ref().map_or(0, |(_, n)| *n);
        match edit {
            Some((edit, n)) if n > 0 => {
                self.apply_edit(tree, &edit);
                self.notice = Some(format!(
                    "Fixed {n} problem{}",
                    if n == 1 { "" } else { "s" }
                ));
            }
            _ => self.notice = Some(format!("No fixes to apply ({n})")),
        }
    }
}

/// Whether a server's action fixes the problem with `message` on `line`:
/// one of its problems is that one, or (a quick fix) on that line (a
/// compiler's suggestion comes as a note of its own beside the problem).
/// A quick fix that doesn't say which problems it fixes is taken for the
/// caret's first problem's (`first`).
pub(crate) fn fixes_problem(
    a: &oxide_lsp::CodeAction,
    message: &str,
    line: u32,
    first: bool,
) -> bool {
    let quickfix = a.kind.as_deref().is_some_and(|k| k.starts_with("quickfix"));
    let said = a.raw.get("diagnostics").and_then(|d| d.as_array());
    if said.is_none_or(|d| d.is_empty()) {
        return quickfix && first;
    }
    said.is_some_and(|d| {
        d.iter().any(|x| {
            x.get("message").and_then(|m| m.as_str()) == Some(message)
                || quickfix
                    && x.pointer("/range/start/line").and_then(|l| l.as_u64()) == Some(line as u64)
        })
    })
}

/// Fix All's choice per problem: quick fixes only (with their edit, or
/// one to resolve); a problem's only one, else its preferred one, else
/// the title most problems offer.
pub(crate) fn choose_fixes(
    per_problem: &[Vec<oxide_lsp::CodeAction>],
) -> Vec<Option<oxide_lsp::CodeAction>> {
    let fixes = |list: &[oxide_lsp::CodeAction]| -> Vec<oxide_lsp::CodeAction> {
        list.iter()
            .filter(|a| a.disabled.is_none())
            .filter(|a| a.edit.is_some() || a.raw.get("data").is_some())
            .filter(|a| a.kind.as_deref().is_none_or(|k| k.starts_with("quickfix")))
            .cloned()
            .collect()
    };
    let mut titles: HashMap<String, usize> = HashMap::new();
    for list in per_problem {
        for a in fixes(list) {
            *titles.entry(a.title.clone()).or_default() += 1;
        }
    }
    per_problem
        .iter()
        .map(|list| {
            let mut list = fixes(list);
            if list.len() == 1 {
                list.pop()
            } else if let Some(p) = list.iter().position(|a| a.preferred) {
                Some(list.swap_remove(p))
            } else {
                list.into_iter()
                    .max_by_key(|a| titles.get(&a.title).copied().unwrap_or(0))
            }
        })
        .collect()
}

/// Whether two fixes' edits can't be applied together: they overlap, or
/// start at one place (applied together, an insertion there and a
/// replacement from there would replace the inserted text). As
/// [`merge_fixes`] has it for a server's.
fn clash(a: &Range<usize>, b: &Range<usize>) -> bool {
    a.start == b.start || a.start < b.end && b.start < a.end
}

/// Fix All's choice per problem ([`choose_fixes`]), merged into one edit
/// (and how many problems it fixes), leaving out those that overlap and
/// those without their edit.
pub(crate) fn merge_fixes(
    per_problem: &[Vec<oxide_lsp::CodeAction>],
) -> Option<(oxide_lsp::WorkspaceEdit, usize)> {
    let mut changes: Vec<(String, Vec<(oxide_lsp::Range, String)>)> = Vec::new();
    let mut n = 0;
    let overlaps = |a: &oxide_lsp::Range, b: &oxide_lsp::Range| {
        let (a0, a1) = (
            (a.start.line, a.start.character),
            (a.end.line, a.end.character),
        );
        let (b0, b1) = (
            (b.start.line, b.start.character),
            (b.end.line, b.end.character),
        );
        a0 < b1 && b0 < a1 || (a0 == a1 && a0 == b0) || (b0 == b1 && b0 == a0)
    };
    for chosen in choose_fixes(per_problem) {
        let Some(edit) = chosen.and_then(|a| a.edit) else {
            continue;
        };
        if edit.unsupported {
            continue;
        }
        let mut mine: Vec<(String, Vec<(oxide_lsp::Range, String)>)> = Vec::new();
        for c in &edit.changes {
            if let oxide_lsp::FileChange::Edit { uri, edits, .. } = c {
                mine.push((uri.clone(), edits.clone()));
            }
        }
        let clash = mine.iter().any(|(uri, edits)| {
            changes.iter().filter(|(u, _)| u == uri).any(|(_, have)| {
                edits
                    .iter()
                    .any(|(r, _)| have.iter().any(|(h, _)| overlaps(r, h)))
            })
        });
        if clash || mine.is_empty() {
            continue;
        }
        for (uri, edits) in mine {
            match changes.iter_mut().find(|(u, _)| *u == uri) {
                Some((_, have)) => have.extend(edits),
                None => changes.push((uri, edits)),
            }
        }
        n += 1;
    }
    if changes.is_empty() {
        return None;
    }
    Some((
        oxide_lsp::WorkspaceEdit {
            changes: changes
                .into_iter()
                .map(|(uri, edits)| oxide_lsp::FileChange::Edit {
                    uri,
                    version: None,
                    edits,
                })
                .collect(),
            unsupported: false,
            cursor: None,
        },
        n,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn action(title: &str, line: u32, preferred: bool) -> oxide_lsp::CodeAction {
        let p = |c| oxide_lsp::Position { line, character: c };
        oxide_lsp::CodeAction {
            title: title.into(),
            kind: Some("quickfix".into()),
            preferred,
            disabled: None,
            edit: Some(oxide_lsp::WorkspaceEdit {
                changes: vec![oxide_lsp::FileChange::Edit {
                    uri: "file:///a.rs".into(),
                    version: None,
                    edits: vec![(
                        oxide_lsp::Range {
                            start: p(0),
                            end: p(1),
                        },
                        String::new(),
                    )],
                }],
                unsupported: false,
                cursor: None,
            }),
            raw: serde_json::Value::Null,
            server: 0,
        }
    }

    /// D-719: a quick fix that comes without its edit (the client
    /// resolves lazily) is still the one chosen, for its edit to be
    /// resolved; one that can't be resolved isn't.
    #[test]
    fn fixes_without_edits_are_chosen_for_resolving() {
        let mut lazy = action("Remove unnecessary braces", 1, false);
        lazy.edit = None;
        lazy.raw = serde_json::json!({ "data": { "id": "x" } });
        let mut dead = action("Nothing", 2, false);
        dead.edit = None;
        let chosen = choose_fixes(&[vec![lazy.clone()], vec![dead]]);
        assert_eq!(
            chosen[0].as_ref().map(|a| a.title.as_str()),
            Some("Remove unnecessary braces")
        );
        assert!(chosen[1].is_none());
        // Unresolved, nothing to merge; resolved, merged.
        assert!(merge_fixes(&[vec![lazy]]).is_none());
        assert_eq!(
            merge_fixes(&[vec![action("Remove", 1, false)]]).unwrap().1,
            1
        );
    }

    #[test]
    fn local_fixes_clash_when_they_overlap_or_share_a_start() {
        // An insertion at 0 and a replacement of 0..1, from two findings.
        assert!(clash(&(0..0), &(0..1)));
        assert!(clash(&(0..1), &(0..0)));
        assert!(clash(&(2..2), &(2..2)));
        assert!(clash(&(0..3), &(1..2)));
        // Touching isn't clashing.
        assert!(!clash(&(0..1), &(1..2)));
        assert!(!clash(&(0..1), &(1..1)));
    }

    #[test]
    fn fix_all_takes_one_fix_per_problem_and_skips_overlaps() {
        let per = vec![
            vec![action("Remove", 1, false)],
            vec![action("Rename", 2, false), action("Remove", 2, false)],
            vec![action("Other", 3, true), action("Remove", 3, false)],
            // The same place again: left out.
            vec![action("Remove", 1, false)],
            Vec::new(),
        ];
        let (edit, n) = merge_fixes(&per).unwrap();
        assert_eq!(n, 3);
        let oxide_lsp::FileChange::Edit { edits, .. } = &edit.changes[0] else {
            panic!()
        };
        let lines: Vec<u32> = edits.iter().map(|(r, _)| r.start.line).collect();
        assert_eq!(lines, vec![1, 2, 3]);
    }
}
