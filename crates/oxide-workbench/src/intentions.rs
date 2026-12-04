//! ⌥Enter (D-095, D-506): IntelliJ's context actions at the caret, from
//! the language server's code actions and OxIDE's own intentions (D-505).
//!
//! **Order:** quick fixes (for a problem) first, the server's preferred
//! ones leading; then OxIDE's intentions; then the server's refactorings
//! and source actions in its order. Left out:
//! - actions the server marks disabled;
//! - kinds the language hides (`IntentionContribution::hide_kinds`);
//! - OxIDE's intentions the server already offers (by title, `duplicate`).
//!
//! **Preview** (IntelliJ's): beside the list, the code the selected entry
//! would leave, the changed lines highlighted as code.
//! - **OxIDE's** entries are worked out here.
//! - **A server's with its edit** too.
//! - **Others** are resolved for the preview (`Analysis::resolve_for_preview`),
//!   the previous request cancelled when the selection moves on.
//!
//! **Choosing** applies the edit: OxIDE's at once; a server's resolved
//! first if it has to be (and wasn't for its preview).

use std::cell::Cell;
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

use oxide_lsp::{CodeAction, FileChange};
use oxide_render::{Color, Rect};
use oxide_ui::kit::widgets::{CodeStyler, Popup, PopupItem, PopupList};
use oxide_ui::kit::{OverlayOptions, WidgetId, WidgetTree};

use crate::analysis::Analysis;
use crate::language::Intention;

/// One row of the list.
#[derive(Clone, Debug)]
pub enum Entry {
    Server(CodeAction),
    Native(Intention),
    /// The workbench's own (D-631).
    Command(Command),
}

/// A quick fix the workbench carries out itself (D-631: a failed test's
/// Run and Debug, IntelliJ's failed line inspection's): its title, icon,
/// what its preview says, and what the workbench knows it by.
#[derive(Clone, Debug)]
pub struct Command {
    pub title: String,
    pub icon: Option<oxide_render::Icon>,
    pub preview: String,
    pub tag: usize,
}

impl Entry {
    pub fn title(&self) -> &str {
        match self {
            Entry::Server(a) => &a.title,
            Entry::Native(i) => &i.title,
            Entry::Command(c) => &c.title,
        }
    }
}

/// What was chosen: a server's action, OxIDE's intention with the text
/// version it was found for, or one of the workbench's commands.
pub enum Chosen {
    Server(WidgetId, CodeAction),
    Native(WidgetId, u64, Intention),
    Command(usize),
}

struct List {
    popup: WidgetId,
    list: WidgetId,
    editor: WidgetId,
    /// The buffer version and text the list was made for.
    version: u64,
    text: String,
    uri: Option<String>,
    /// The file's language, for highlighting the preview.
    lang: String,
    entries: Vec<Entry>,
    chosen: Rc<Cell<Option<usize>>>,
    /// The row previewed, and its popup.
    previewed: Option<usize>,
    /// A server row selected that needs resolving for its preview, and
    /// since when (asked once it's stayed `SETTLE`: arrowing through the
    /// list doesn't ask for every row passed, D-515).
    settling: Option<(usize, std::time::Instant)>,
    preview: Option<WidgetId>,
    /// Server actions resolved for their previews, by row.
    resolved: HashMap<usize, CodeAction>,
    /// Each row's options (D-710: Fix all, Suppress, Disable inspection…),
    /// its submenu; the row and rect whose submenu was asked for; the
    /// submenu shown (its popup, list, row) and the option chosen there.
    options: Vec<Vec<Command>>,
    sub_asked: Rc<Cell<Option<(usize, Rect)>>>,
    sub: Option<(WidgetId, WidgetId, usize)>,
    sub_chosen: Rc<Cell<Option<usize>>>,
}

#[derive(Default)]
pub struct Intentions {
    list: Option<List>,
    /// Whether the selected row's preview shows (S19: ⌃J or F1 in the
    /// list toggles it; kept as a setting).
    pub preview_off: bool,
}

pub(crate) fn is_fix(a: &CodeAction) -> bool {
    a.kind.as_deref().is_some_and(|k| k.starts_with("quickfix"))
}

/// The server's actions to list, in order.
pub fn order(mut actions: Vec<CodeAction>) -> Vec<CodeAction> {
    actions.retain(|a| a.disabled.is_none());
    // Stable: the server's order within each group.
    actions.sort_by_key(|a| (!is_fix(a), !a.preferred));
    actions
}

/// What a refactoring action lists of the server's code actions (D-597):
/// Refactor This (⌃T) every refactoring; Generate (⌘N) what generates
/// code; the dedicated ones what does just that. Servers name their
/// actions differently, so these go by LSP's kinds (`refactor.extract`,
/// `refactor.inline`) and the words servers use in their titles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refactoring {
    This,
    Generate,
    ExtractVariable,
    ExtractConstant,
    ExtractMethod,
    Inline,
}

impl Refactoring {
    /// Whether it lists `a`.
    pub fn keeps(self, a: &CodeAction) -> bool {
        let k = a.kind.as_deref().unwrap_or("");
        let t = a.title.to_lowercase();
        let has = |words: &[&str]| words.iter().any(|w| t.contains(w));
        let extract = k.starts_with("refactor.extract");
        match self {
            Refactoring::This => k.starts_with("refactor"),
            Refactoring::Generate => {
                t.starts_with("generate")
                    || t.starts_with("implement")
                    || t.starts_with("add missing")
            }
            Refactoring::ExtractVariable => extract && has(&["variable", "local"]),
            Refactoring::ExtractConstant => extract && has(&["constant"]),
            Refactoring::ExtractMethod => extract && has(&["function", "method"]),
            Refactoring::Inline => k.starts_with("refactor.inline"),
        }
    }

    /// Whether a single match is applied at once (IntelliJ's: the
    /// dedicated refactorings run; the popups list).
    pub fn direct(self) -> bool {
        !matches!(self, Refactoring::This | Refactoring::Generate)
    }

    /// What the status bar says when there's nothing.
    pub fn empty(self) -> &'static str {
        match self {
            Refactoring::This => "No refactorings here",
            Refactoring::Generate => "Nothing to generate here",
            Refactoring::ExtractVariable => "Nothing to extract into a variable here",
            Refactoring::ExtractConstant => "Nothing to extract into a constant here",
            Refactoring::ExtractMethod => "Nothing to extract into a function here",
            Refactoring::Inline => "Nothing to inline here",
        }
    }
}

/// Whether a server's action titled `title` does what OxIDE's intention
/// `id` does (servers name them alike: "Invert if", "Invert 'if'
/// condition", "Apply De Morgan's law").
pub fn duplicate(id: &str, title: &str) -> bool {
    let t = title.to_lowercase();
    let any = |words: &[&str]| words.iter().any(|w| t.contains(w));
    match id {
        "invert-if" => any(&["invert if", "invert 'if'"]),
        "invert-ternary" => any(&["invert conditional", "invert '?:'", "invert ternary"]),
        "ternary-to-if" => any(&[
            "conditional expression with statements",
            "'?:' with 'if",
            "expand ternary",
            "ternary to if",
        ]),
        "merge-ifs" => any(&["merge nested", "merge 'if'"]),
        "if-to-ternary" => any(&["to conditional expression", "with '?:'", "to ternary"]),
        "flip-binary" => any(&["flip", "swap operands"]),
        "de-morgan" => any(&[
            "de morgan",
            "replace '&&' with '||'",
            "replace '||' with '&&'",
        ]),
        "to-template" => any(&["to template string"]),
        "to-arrow" => any(&["to arrow function"]),
        "to-function" => any(&["to named function", "to function declaration"]),
        "optional-chain" => any(&["optional chain"]),
        "require-to-import" => any(&["require to import"]),
        // A type hint written in (D-533), when the server has its own.
        "insert-hint" => any(&[
            "explicit type",
            "specify type",
            "type annotation",
            "annotate",
            "add type",
        ]),
        _ => false,
    }
}

/// The rows: the server's (without hidden kinds) and OxIDE's (without
/// those the server offers too), in ⌥Enter's order.
pub fn merge(server: Vec<CodeAction>, native: Vec<Intention>, hide: &[&str]) -> Vec<Entry> {
    merge_hiding(server, native, hide, &[])
}

/// [`merge`], also hiding the server's actions whose titles end with one
/// of `titles`.
pub fn merge_hiding(
    server: Vec<CodeAction>,
    native: Vec<Intention>,
    hide: &[&str],
    titles: &[&str],
) -> Vec<Entry> {
    let server: Vec<CodeAction> = order(server)
        .into_iter()
        .filter(|a| {
            let k = a.kind.as_deref().unwrap_or("");
            !hide.iter().any(|h| k.starts_with(h)) && !titles.iter().any(|t| a.title.ends_with(t))
        })
        .collect();
    let native: Vec<Intention> = native
        .into_iter()
        .filter(|i| {
            !server
                .iter()
                .any(|a| a.title.eq_ignore_ascii_case(&i.title) || duplicate(i.id, &a.title))
        })
        .collect();
    let fixes = server.iter().take_while(|a| is_fix(a)).count();
    let mut out: Vec<Entry> = Vec::new();
    let mut server = server.into_iter();
    out.extend(server.by_ref().take(fixes).map(Entry::Server));
    out.extend(native.into_iter().map(Entry::Native));
    out.extend(server.map(Entry::Server));
    out
}

/// A badge: fixes red (IntelliJ's red bulb), refactorings (OxIDE's
/// intentions among them) amber, source actions blue, others (generators:
/// no kind) green.
fn badge(e: &Entry) -> Option<(char, Color)> {
    let a = match e {
        // Surround With's and Unwrap's lists have none (IntelliJ's).
        Entry::Native(i) if matches!(i.id, "surround" | "unwrap" | "remove") => return None,
        Entry::Native(_) => return Some(('R', oxide_ui::theme::NOTICE.get())),
        // Its own icon instead (IntelliJ's executor's).
        Entry::Command(_) => return None,
        Entry::Server(a) => a,
    };
    let kind = a.kind.as_deref().unwrap_or("");
    Some(if is_fix(a) {
        ('!', oxide_ui::theme::ERROR.get())
    } else if kind.starts_with("refactor") {
        ('R', oxide_ui::theme::NOTICE.get())
    } else if kind.starts_with("source") {
        ('S', oxide_ui::theme::INFO.get())
    } else {
        ('+', oxide_ui::theme::POSITIVE.get())
    })
}

/// How long a server row stays selected before it's resolved for its
/// preview (D-515).
const SETTLE: std::time::Duration = std::time::Duration::from_millis(150);

/// At most this many lines of preview.
const PREVIEW_LINES: usize = 16;

/// The preview of `old` becoming `new`: the lines that changed, as they'd
/// be, common indent removed (a deletion: the lines either side). `None`
/// if nothing changed.
pub fn preview(old: &str, new: &str) -> Option<String> {
    let a: Vec<&str> = old.split('\n').collect();
    let b: Vec<&str> = new.split('\n').collect();
    let head = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    if head == a.len() && head == b.len() {
        return None;
    }
    let tail = a[head..]
        .iter()
        .rev()
        .zip(b[head..].iter().rev())
        .take_while(|(x, y)| x == y)
        .count();
    let (mut from, mut to) = (head, b.len() - tail);
    if from == to {
        // Only removed: the lines around where they were.
        from = from.saturating_sub(1);
        to = (to + 1).min(b.len());
    }
    // Tabs as spaces: the popup draws no tabs.
    let expanded: Vec<String> = b[from..to]
        .iter()
        .map(|l| l.replace('\t', "    "))
        .collect();
    let mut lines: Vec<&str> = expanded.iter().map(String::as_str).collect();
    let more = lines.len() > PREVIEW_LINES;
    lines.truncate(PREVIEW_LINES);
    let indent = lines
        .iter()
        .filter(|l| !l.trim().is_empty())
        .map(|l| l.len() - l.trim_start().len())
        .min()
        .unwrap_or(0);
    let mut out: Vec<String> = lines
        .iter()
        .map(|l| l.get(indent..).unwrap_or(l.trim_start()).to_string())
        .collect();
    if more {
        out.push("…".into());
    }
    Some(out.join("\n"))
}

/// `text` with OxIDE's byte-range edits applied.
pub(crate) fn apply_native(text: &str, i: &Intention) -> String {
    crate::intentions_query::apply(text, &i.edits)
}

/// `text` (the file `uri`) with a server's edit applied, and how many
/// other files it changes; `None` without an edit.
fn apply_server(text: &str, uri: Option<&str>, a: &CodeAction) -> Option<(String, usize)> {
    let edit = a.edit.as_ref()?;
    let mut here = None;
    let mut others = 0;
    for c in &edit.changes {
        match c {
            FileChange::Edit { uri: u, edits, .. } if Some(u.as_str()) == uri => {
                here = Some(crate::workspace_edit::apply_to_text(text, edits));
            }
            _ => others += 1,
        }
    }
    Some((here.unwrap_or_else(|| text.to_string()), others))
}

impl Intentions {
    /// List `entries` (already merged) under the caret, for the text
    /// they were found in.
    #[allow(clippy::too_many_arguments)]
    pub fn show(
        &mut self,
        tree: &mut WidgetTree,
        editor: WidgetId,
        version: u64,
        text: String,
        uri: Option<String>,
        lang: String,
        entries: Vec<Entry>,
        options: Vec<Vec<Command>>,
        anchor: Rect,
    ) {
        self.close(tree);
        let items = entries
            .iter()
            .enumerate()
            .map(|(i, e)| PopupItem {
                label: e.title().to_string(),
                badge: badge(e),
                icon: match e {
                    Entry::Command(c) => c.icon.clone(),
                    _ => None,
                },
                submenu: options.get(i).is_some_and(|o| !o.is_empty()),
                ..Default::default()
            })
            .collect();
        let popup = tree.show_overlay(
            Popup::default(),
            anchor,
            OverlayOptions {
                takes_keys_first: true,
                ..Default::default()
            },
        );
        let chosen: Rc<Cell<Option<usize>>> = Rc::default();
        let c = chosen.clone();
        let sub_asked: Rc<Cell<Option<(usize, Rect)>>> = Rc::default();
        let asked = sub_asked.clone();
        let mut list = PopupList::new(items, 0)
            .on_accept(move |_, i| c.set(Some(i)))
            .on_submenu(move |_, i, r| asked.set(Some((i, r))));
        list.overlay = Some(popup);
        let list = tree.add_child(popup, list);
        self.list = Some(List {
            popup,
            list,
            editor,
            version,
            text,
            uri,
            lang,
            entries,
            chosen,
            previewed: None,
            settling: None,
            preview: None,
            resolved: HashMap::new(),
            options,
            sub_asked,
            sub: None,
            sub_chosen: Rc::default(),
        });
    }

    /// A row's submenu asked for (→ or its chevron): its options listed
    /// beside it; one closed by ← or Escape forgotten.
    fn sync_submenu(&mut self, tree: &mut WidgetTree) {
        let Some(l) = self.list.as_mut() else {
            return;
        };
        if let Some((popup, ..)) = l.sub
            && !tree.is_overlay(popup)
        {
            l.sub = None;
        }
        let Some((row, r)) = l.sub_asked.take() else {
            return;
        };
        let Some(options) = l.options.get(row).filter(|o| !o.is_empty()) else {
            return;
        };
        if let Some((popup, ..)) = l.sub.take() {
            tree.close_overlay(popup);
        }
        if let Some(p) = l.preview.take() {
            tree.close_overlay(p);
        }
        let items: Vec<PopupItem> = options
            .iter()
            .map(|c| PopupItem {
                label: c.title.clone(),
                icon: c.icon.clone(),
                ..Default::default()
            })
            .collect();
        let popup = tree.show_overlay_from(
            l.popup,
            Popup::default(),
            r,
            OverlayOptions {
                takes_keys_first: true,
                placement: oxide_ui::kit::Placement::Cascade,
                gap: -4.0,
                ..Default::default()
            },
        );
        let chosen = l.sub_chosen.clone();
        let tags: Vec<usize> = options.iter().map(|c| c.tag).collect();
        let mut list = PopupList::new(items, 0)
            .left_closes()
            .on_accept(move |_, i| chosen.set(tags.get(i).copied()));
        list.overlay = Some(popup);
        let list = tree.add_child(popup, list);
        l.sub = Some((popup, list, row));
    }

    /// Keep the preview on the selected row: worked out, or asked of the
    /// server. Called each frame the list is up.
    /// The preview of an action the server carries out when it's chosen.
    pub const NO_PREVIEW: &str =
        "*No preview: the language server makes this change when it runs.*";

    pub fn sync_preview(
        &mut self,
        tree: &mut WidgetTree,
        analysis: &mut Analysis,
        styler: &CodeStyler,
        waker: Option<&oxide_ui::Waker>,
    ) {
        let Some(l) = self.list.as_mut() else {
            return;
        };
        if self.preview_off {
            if let Some(p) = l.preview.take() {
                tree.close_overlay(p);
            }
            l.previewed = None;
            return;
        }
        // A row that has stayed selected long enough: ask now.
        if let Some((row, since)) = l.settling
            && since.elapsed() >= SETTLE
        {
            l.settling = None;
            if let Some(Entry::Server(a)) = l.entries.get(row)
                && l.previewed == Some(row)
            {
                analysis.resolve_for_preview(l.editor, a, row as u64);
            }
        }
        if let Some((tag, a)) = analysis.preview_resolved.take() {
            let row = tag as usize;
            l.resolved.insert(row, a);
            if l.previewed == Some(row) {
                l.previewed = None; // shown again, now with its edit
            }
        }
        let Some(row) = tree
            .get_mut_quiet::<PopupList>(l.list)
            .and_then(|p| p.selected_item())
        else {
            return;
        };
        if l.previewed == Some(row) {
            return;
        }
        l.previewed = Some(row);
        if let Some(p) = l.preview.take() {
            tree.close_overlay(p);
        }
        // A command's change exists only once it runs (D-520): say so,
        // rather than show nothing.
        let runs = |a: &CodeAction| a.edit.is_none() && a.command().is_some();
        if let Entry::Server(a) = &l.entries[row] {
            let resolved = l.resolved.get(&row);
            let command_only = match resolved {
                Some(r) => runs(r),
                None => runs(a) && a.raw.get("data").is_none(),
            };
            if command_only {
                l.preview = Some(oxide_ui::kit::widgets::doc_popup::show_passive(
                    tree,
                    Self::NO_PREVIEW,
                    Some(styler),
                    l.popup,
                ));
                return;
            }
        }
        // A command says what it does (IntelliJ's HTML preview); one with
        // nothing to say shows none.
        if let Entry::Command(c) = &l.entries[row] {
            if c.preview.is_empty() {
                return;
            }
            l.preview = Some(oxide_ui::kit::widgets::doc_popup::show_passive(
                tree,
                &c.preview,
                Some(styler),
                l.popup,
            ));
            return;
        }
        let shown = match &l.entries[row] {
            Entry::Command(_) => None,
            Entry::Native(i) => Some((apply_native(&l.text, i), 0)),
            Entry::Server(a) => {
                let resolved = l.resolved.get(&row);
                match apply_server(&l.text, l.uri.as_deref(), resolved.unwrap_or(a)) {
                    Some(s) => Some(s),
                    // Asked once: a resolved action without an edit has
                    // no preview (asking again would loop).
                    None if resolved.is_some() => None,
                    None => {
                        // Asked once the selection settles here.
                        l.settling = Some((row, std::time::Instant::now()));
                        match waker {
                            Some(w) => {
                                let w = w.clone();
                                std::thread::spawn(move || {
                                    std::thread::sleep(SETTLE);
                                    w.wake();
                                });
                            }
                            // Tests: at once.
                            None => {
                                l.settling = None;
                                analysis.resolve_for_preview(l.editor, a, row as u64);
                            }
                        }
                        None
                    }
                }
            }
        };
        let Some((new, others)) = shown else {
            return;
        };
        let mut md = match preview(&l.text, &new) {
            Some(code) => format!("```{}\n{code}\n```", l.lang),
            None if others > 0 => String::new(),
            None => return,
        };
        if others > 0 {
            let files = if others == 1 { "file" } else { "files" };
            md.push_str(&format!("\n\n+{others} other {files}"));
        }
        l.preview = Some(oxide_ui::kit::widgets::doc_popup::show_passive(
            tree,
            &md,
            Some(styler),
            l.popup,
        ));
    }

    /// The entry chosen, once (closing the list).
    pub fn chosen(&mut self, tree: &mut WidgetTree) -> Option<Chosen> {
        self.sync_submenu(tree);
        let l = self.list.as_ref()?;
        if let Some(tag) = l.sub_chosen.take() {
            self.close(tree);
            return Some(Chosen::Command(tag));
        }
        // The submenu up: the list stays until it's done.
        if l.sub.is_some_and(|(p, ..)| tree.is_overlay(p)) {
            return None;
        }
        if let Some(i) = l.chosen.get() {
            let picked = l.entries.get(i).map(|e| match e {
                Entry::Command(c) => Chosen::Command(c.tag),
                Entry::Native(n) => Chosen::Native(l.editor, l.version, n.clone()),
                Entry::Server(a) => {
                    Chosen::Server(l.editor, l.resolved.get(&i).unwrap_or(a).clone())
                }
            });
            self.close(tree);
            return picked;
        }
        if !tree.is_overlay(l.popup) {
            self.close(tree); // dismissed
        }
        None
    }

    pub fn close(&mut self, tree: &mut WidgetTree) {
        if let Some(l) = self.list.take() {
            if let Some((p, ..)) = l.sub {
                tree.close_overlay(p);
            }
            tree.close_overlay(l.popup);
            if let Some(p) = l.preview {
                tree.close_overlay(p);
            }
        }
    }

    pub fn is_open(&self) -> bool {
        self.list.is_some()
    }

    /// The rows shown and each one's options (tests).
    #[cfg(test)]
    pub fn rows_for_tests(&self) -> Vec<(String, Vec<Command>)> {
        self.list.as_ref().map_or_else(Vec::new, |l| {
            l.entries
                .iter()
                .zip(&l.options)
                .map(|(e, o)| (e.title().to_string(), o.clone()))
                .collect()
        })
    }
}

/// OxIDE's intention's byte-range edits as char ranges of `text`'s rope.
pub fn char_edits(rope: &oxide_syntax::Rope, i: &Intention) -> Vec<(Range<usize>, String)> {
    i.edits
        .iter()
        .map(|(r, t)| {
            (
                rope.byte_to_char(r.start)..rope.byte_to_char(r.end),
                t.clone(),
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn action(title: &str, kind: &str, preferred: bool, disabled: bool) -> CodeAction {
        CodeAction {
            title: title.into(),
            kind: Some(kind.into()),
            preferred,
            disabled: disabled.then(|| "no".to_string()),
            edit: None,
            raw: serde_json::Value::Null,
            server: 0,
        }
    }

    fn native(id: &'static str, title: &str) -> Intention {
        Intention {
            id,
            title: title.into(),
            edits: Vec::new(),
            caret: None,
        }
    }

    /// Refactoring actions keep their kinds and titles, from several
    /// servers' wording (D-597).
    #[test]
    fn refactorings_keep_their_actions() {
        use Refactoring::*;
        let all = [
            action("Extract into variable", "refactor.extract", false, false),
            action(
                "Extract to local variable",
                "refactor.extract",
                false,
                false,
            ),
            action("Extract into function", "refactor.extract", false, false),
            action("Extract to method", "refactor.extract", false, false),
            action("Extract into constant", "refactor.extract", false, false),
            action("Inline variable", "refactor.inline", false, false),
            action("Generate `Default` impl", "refactor", false, false),
            action("Implement missing members", "quickfix", false, false),
            action("Import `HashMap`", "quickfix", false, false),
            action("Flip comma", "refactor.rewrite", false, false),
        ];
        let kept = |r: Refactoring| -> Vec<&str> {
            all.iter()
                .filter(|a| r.keeps(a))
                .map(|a| a.title.as_str())
                .collect()
        };
        assert_eq!(
            kept(ExtractVariable),
            ["Extract into variable", "Extract to local variable"]
        );
        assert_eq!(
            kept(ExtractMethod),
            ["Extract into function", "Extract to method"]
        );
        assert_eq!(kept(ExtractConstant), ["Extract into constant"]);
        assert_eq!(kept(Inline), ["Inline variable"]);
        assert_eq!(
            kept(Generate),
            ["Generate `Default` impl", "Implement missing members"]
        );
        assert_eq!(kept(This).len(), 8, "every refactor kind, not quick fixes");
        assert!(ExtractVariable.direct() && !This.direct() && !Generate.direct());
    }

    #[test]
    fn fixes_first_preferred_leading_disabled_dropped() {
        let ordered = order(vec![
            action("Extract", "refactor.extract", false, false),
            action("Qualify", "quickfix", false, false),
            action("Disabled", "refactor", false, true),
            action("Import", "quickfix", true, false),
            action("Inline", "refactor.inline", false, false),
        ]);
        let titles: Vec<_> = ordered.iter().map(|a| a.title.as_str()).collect();
        assert_eq!(titles, ["Import", "Qualify", "Extract", "Inline"]);
        assert_eq!(badge(&Entry::Server(ordered[0].clone())).unwrap().0, '!');
        assert_eq!(badge(&Entry::Server(ordered[2].clone())).unwrap().0, 'R');
    }

    #[test]
    fn oxides_come_after_fixes_unless_the_server_has_them_and_hidden_kinds_go() {
        let rows = merge(
            vec![
                action("Extract variable", "refactor.extract", false, false),
                action("Add import", "quickfix", false, false),
                action(
                    "Invert 'if' condition",
                    "refactor.rewrite.invertIf",
                    false,
                    false,
                ),
                action("Browse assembly", "source.assembly", false, false),
            ],
            vec![
                native("invert-if", "Invert 'if' condition"),
                native("de-morgan", "Apply De Morgan's law"),
            ],
            &["source.assembly"],
        );
        let titles: Vec<_> = rows.iter().map(|e| e.title()).collect();
        assert_eq!(
            titles,
            [
                "Add import",
                "Apply De Morgan's law",
                "Extract variable",
                "Invert 'if' condition"
            ]
        );
        assert!(matches!(rows[3], Entry::Server(_)), "the server's kept");
    }

    #[test]
    fn titles_say_what_servers_offer() {
        assert!(duplicate("invert-if", "Invert if"));
        assert!(duplicate("invert-if", "Invert 'if' condition"));
        assert!(duplicate(
            "de-morgan",
            "Apply De Morgan's law, converting …"
        ));
        assert!(duplicate("flip-binary", "Swap operands to >"));
        assert!(duplicate("invert-ternary", "Invert conditional"));
        assert!(!duplicate("invert-if", "Replace if with match"));
        assert!(duplicate("to-template", "Convert to template string"));
        assert!(duplicate(
            "optional-chain",
            "Convert to optional chain expression"
        ));
        assert!(duplicate(
            "insert-hint",
            "Insert explicit type `Vec<String>`"
        ));
        assert!(duplicate("insert-hint", "Add type annotation"));
        assert!(!duplicate("insert-hint", "Inline variable"));
    }

    #[test]
    fn previews_show_the_changed_lines_dedented() {
        let old = "fn f() {\n    if a {\n        x();\n    } else {\n        y();\n    }\n}\n";
        let new = "fn f() {\n    if !a {\n        y();\n    } else {\n        x();\n    }\n}\n";
        assert_eq!(
            preview(old, new).unwrap(),
            "if !a {\n    y();\n} else {\n    x();"
        );
        assert_eq!(
            preview("a\nb\nc\n", "a\nc\n").unwrap(),
            "a\nc",
            "around a deletion"
        );
        assert_eq!(preview("same", "same"), None);
        assert_eq!(
            preview("\tif a {\n\t\tx()\n", "\tif !a {\n\t\tx()\n").unwrap(),
            "if !a {"
        );
        assert_eq!(preview("a\n", "\tb\n\t\tc\n").unwrap(), "b\n    c");
        let long_old = "x\n".repeat(40);
        let long_new = "y\n".repeat(40);
        assert!(preview(&long_old, &long_new).unwrap().ends_with('…'));
    }
}
