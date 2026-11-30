//! Auto-import (D-601), IntelliJ's "Add unambiguous imports on the fly"
//! and imports for pasted code. A name the language server can't resolve
//! (a semantic token the language maps to `error.unresolved`) is asked
//! about: the server's quick fixes there, kept to those whose title starts
//! with one of the language's add-an-import prefixes. If exactly one is
//! offered, it's applied (resolved first if the server makes edits
//! lazily). On the fly, only names the caret has left; pasted names
//! whether or not. Each name is asked about once per file while it's
//! open; answers for text that changed meanwhile are dropped.

use std::collections::HashSet;

use oxide_lsp::{CodeAction, Range, RequestId, WorkspaceEdit};
use oxide_ui::kit::WidgetId;
use serde_json::{Value, json};

use crate::analysis::Analysis;

/// At most this many names asked about per update.
const MAX_ASKS: usize = 8;

struct Ask {
    server: usize,
    id: RequestId,
    editor: WidgetId,
    version: u64,
    name: String,
    pasted: bool,
    /// Waiting for the chosen action's edit.
    resolving: bool,
}

#[derive(Default)]
pub struct AutoImport {
    /// (editor, name) asked about already.
    tried: HashSet<(WidgetId, String)>,
    /// Pasted names whose answer came for older text (another import
    /// went in first): still pasted when asked again.
    pasted: HashSet<(WidgetId, String)>,
    pending: Vec<Ask>,
}

/// One name the server can't resolve, as found in a document.
#[derive(Clone, Debug, PartialEq)]
pub struct Unresolved {
    pub name: String,
    pub range: Range,
    /// In pasted code.
    pub pasted: bool,
    /// The caret is in it or right after it (still being typed).
    pub at_caret: bool,
}

/// Which names to ask about: pasted ones if `on_paste`, others the caret
/// has left if `on_the_fly`; each once (`tried`), at most `MAX_ASKS`.
pub fn to_ask(
    found: &[Unresolved],
    on_the_fly: bool,
    on_paste: bool,
    tried: &dyn Fn(&str) -> bool,
) -> Vec<Unresolved> {
    let mut seen = HashSet::new();
    found
        .iter()
        .filter(|u| {
            if u.pasted {
                on_paste
            } else {
                on_the_fly && !u.at_caret
            }
        })
        .filter(|u| !tried(&u.name) && seen.insert(u.name.clone()))
        .take(MAX_ASKS)
        .cloned()
        .collect()
}

/// The one action adding an import among `actions` (titles starting with
/// one of `prefixes`, the same title counted once), if there's exactly
/// one.
pub fn the_import(actions: Vec<CodeAction>, prefixes: &[&str]) -> Option<CodeAction> {
    let mut found: Vec<CodeAction> = actions
        .into_iter()
        .filter(|a| a.disabled.is_none() && prefixes.iter().any(|p| a.title.starts_with(p)))
        .collect();
    found.dedup_by(|a, b| a.title == b.title);
    (found.len() == 1).then(|| found.remove(0))
}

impl AutoImport {
    /// Ask about `names` in `editor` (whose text is at `version`).
    pub fn ask(
        &mut self,
        analysis: &mut Analysis,
        editor: WidgetId,
        version: u64,
        uri: &str,
        names: Vec<Unresolved>,
    ) {
        let Some(server) = analysis.server_of(editor) else {
            return;
        };
        for u in names {
            self.tried.insert((editor, u.name.clone()));
            let r = |p: oxide_lsp::Position| json!({ "line": p.line, "character": p.character });
            let params = json!({
                "textDocument": { "uri": uri },
                "range": { "start": r(u.range.start), "end": r(u.range.end) },
                "context": { "diagnostics": [], "only": ["quickfix"] },
            });
            if let Some(id) = analysis.ask(server, "textDocument/codeAction", params) {
                self.pending.push(Ask {
                    server,
                    id,
                    editor,
                    version,
                    name: u.name,
                    pasted: u.pasted,
                    resolving: false,
                });
            }
        }
    }

    /// Whether `name` was pasted into `editor` and is still to import.
    pub fn was_pasted(&self, editor: WidgetId, name: &str) -> bool {
        self.pasted.contains(&(editor, name.to_string()))
    }

    /// Whether `name` was asked about in `editor` already.
    pub fn tried(&self, editor: WidgetId, name: &str) -> bool {
        self.tried.contains(&(editor, name.to_string()))
    }

    /// The answers that came: each a single import to apply now (with its
    /// editor), once its edit is known and the text hasn't changed.
    /// `version` gives an editor's text version now; `prefixes` its
    /// language's add-an-import titles.
    pub fn answered(
        &mut self,
        analysis: &mut Analysis,
        version: &dyn Fn(WidgetId) -> Option<u64>,
        prefixes: &dyn Fn(WidgetId) -> &'static [&'static str],
    ) -> Vec<(WidgetId, WorkspaceEdit)> {
        let mut out: Vec<(WidgetId, WorkspaceEdit)> = Vec::new();
        let mine: Vec<(usize, RequestId, Option<Value>)> = analysis
            .answers
            .extract_if(.., |(s, id, _)| {
                self.pending.iter().any(|p| (p.server, p.id) == (*s, *id))
            })
            .collect();
        for (s, id, answer) in mine {
            let i = self
                .pending
                .iter()
                .position(|p| (p.server, p.id) == (s, id))
                .expect("ours");
            let ask = self.pending.remove(i);
            // One import per document at a time: another's places are for
            // the text before it.
            let taken = out.iter().any(|(e, _)| *e == ask.editor);
            if taken || version(ask.editor) != Some(ask.version) {
                // The text changed meanwhile (typing, or another import):
                // its places are out of date, so ask again next time.
                self.tried.remove(&(ask.editor, ask.name.clone()));
                if ask.pasted {
                    self.pasted.insert((ask.editor, ask.name));
                }
                continue;
            }
            self.pasted.remove(&(ask.editor, ask.name.clone()));
            let Some(answer) = answer else { continue };
            let action = if ask.resolving {
                oxide_lsp::code_action(&answer)
            } else {
                let actions = answer
                    .as_array()
                    .map(|a| a.iter().filter_map(oxide_lsp::code_action).collect())
                    .unwrap_or_default();
                the_import(actions, prefixes(ask.editor))
            };
            let Some(action) = action else { continue };
            match action.edit {
                Some(edit) => out.push((ask.editor, edit)),
                None if !ask.resolving => {
                    if let Some(id) = analysis.ask(s, "codeAction/resolve", action.raw) {
                        self.pending.push(Ask {
                            id,
                            resolving: true,
                            ..ask
                        });
                    }
                }
                None => {}
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxide_lsp::Position;

    fn u(name: &str, pasted: bool, at_caret: bool) -> Unresolved {
        let p = Position {
            line: 0,
            character: 0,
        };
        Unresolved {
            name: name.into(),
            range: Range { start: p, end: p },
            pasted,
            at_caret,
        }
    }

    fn action(title: &str) -> CodeAction {
        CodeAction {
            title: title.into(),
            kind: Some("quickfix".into()),
            preferred: false,
            disabled: None,
            edit: None,
            raw: Value::Null,
            server: 0,
        }
    }

    /// On the fly: names the caret has left; pasted ones whatever the
    /// caret; each once; settings honoured.
    #[test]
    fn which_names_are_asked_about() {
        let found = [
            u("HashSet", false, false),
            u("HashSet", false, false),
            u("Arc", false, true),
            u("BTreeMap", true, true),
            u("Done", false, false),
        ];
        let names = |v: Vec<Unresolved>| v.into_iter().map(|u| u.name).collect::<Vec<_>>();
        let tried = |n: &str| n == "Done";
        assert_eq!(
            names(to_ask(&found, true, true, &tried)),
            ["HashSet", "BTreeMap"]
        );
        assert_eq!(names(to_ask(&found, false, true, &tried)), ["BTreeMap"]);
        assert_eq!(names(to_ask(&found, true, false, &tried)), ["HashSet"]);
    }

    /// Answers: one import per document a round; one for text that has
    /// changed is dropped and its name asked about again, still pasted.
    #[test]
    fn answers_apply_once_per_document_and_retry_stale_ones() {
        use oxide_ui::kit::{WidgetTree, widgets::Label};
        let mut tree = WidgetTree::new();
        let editor = tree.add(Label::new("x"));
        let other = tree.add(Label::new("y"));
        let mut analysis = Analysis::new(Vec::new());
        let mut ai = AutoImport::default();
        let with_edit = |title: &str| json!([{ "title": title, "kind": "quickfix", "edit": { "changes": {} } }]);
        for (id, e, name, pasted, version) in [
            (1, editor, "VecDeque", true, 7),
            (2, editor, "BTreeMap", true, 7),
            (3, other, "Arc", false, 6),
        ] {
            ai.tried.insert((e, name.to_string()));
            ai.pending.push(Ask {
                server: 0,
                id,
                editor: e,
                version,
                name: name.into(),
                pasted,
                resolving: false,
            });
            analysis
                .answers
                .push((0, id, Some(with_edit(&format!("Import `x::{name}`")))));
        }
        // `other` was edited since it was asked.
        let versions = |e: WidgetId| Some(if e == editor { 7 } else { 9 });
        let out = ai.answered(&mut analysis, &versions, &|_| &["Import `"]);
        assert_eq!(out.len(), 1, "one for `editor`, none for `other`");
        assert!(ai.tried(editor, "VecDeque"));
        assert!(!ai.tried(editor, "BTreeMap") && ai.was_pasted(editor, "BTreeMap"));
        assert!(!ai.tried(other, "Arc") && !ai.was_pasted(other, "Arc"));
        assert!(analysis.answers.is_empty() && ai.pending.is_empty());
    }

    /// Only a single import is chosen; other fixes don't count.
    #[test]
    fn only_an_unambiguous_import() {
        let p: &[&str] = &["Import `"];
        let one = vec![
            action("Import `std::collections::HashSet`"),
            action("Qualify `HashSet`"),
        ];
        assert_eq!(
            the_import(one, p).map(|a| a.title),
            Some("Import `std::collections::HashSet`".into())
        );
        let two = vec![action("Import `a::Error`"), action("Import `b::Error`")];
        assert!(the_import(two, p).is_none());
        assert!(the_import(vec![action("Qualify `X`")], p).is_none());
        let mut off = action("Import `a::X`");
        off.disabled = Some("no".into());
        assert!(the_import(vec![off], p).is_none());
    }
}
