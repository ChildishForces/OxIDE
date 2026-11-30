//! Change Signature (⌘F6, D-603), IntelliJ's: the function at the caret,
//! its name and parameters edited in a dialog (each parameter's text,
//! reordered, removed, added with a value for the calls), then the
//! declaration and every call the language server finds rewritten. The
//! language reads functions and calls (`SignatureContribution`); a
//! reference that isn't a call (the function passed as a value) keeps its
//! arguments and only takes a new name.

use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;

use oxide_ui::kit::view::{Component, State, View, ViewCx, ViewExt, button, label, text_field};
use oxide_ui::kit::widgets::Dialog;
use oxide_ui::kit::{WidgetId, WidgetTree};
use oxide_ui::{hstack, vstack};

use crate::language::{CallSite, Declaration};

/// At most this many parameters in the dialog.
pub const MAX_PARAMS: usize = 16;

/// A parameter as the dialog leaves it.
#[derive(Clone, Debug, PartialEq)]
pub struct NewParam {
    /// Which of the old parameters it was (`None`: added).
    pub origin: Option<usize>,
    /// As written (`count: usize`).
    pub text: String,
    /// For an added one: what calls pass.
    pub default: String,
}

/// A reference the server found: its file, its bytes, and the call there
/// if it is one.
#[derive(Clone, Debug)]
pub struct Reference {
    pub path: PathBuf,
    pub name: Range<usize>,
    pub call: Option<CallSite>,
}

/// The edits (bytes, new text) by file, and how many calls couldn't be
/// rewritten (fewer arguments than the declaration).
pub type Plan = (Vec<FileEdits>, usize);

pub use crate::language::FileEdits;

/// The edits that make `decl` (in `decl_path`) `name(params)`, and each
/// reference follow: its name, and a call's arguments reordered, dropped
/// or added. `text_of` reads a file's text, for an argument's text.
pub fn plan(
    decl_path: &std::path::Path,
    decl: &Declaration,
    name: &str,
    params: &[NewParam],
    ret: &str,
    refs: &[Reference],
    text_of: &dyn Fn(&std::path::Path) -> Option<String>,
) -> Plan {
    let mut by_file: Vec<FileEdits> = Vec::new();
    let mut push = |path: &std::path::Path, r: Range<usize>, t: String| match by_file
        .iter_mut()
        .find(|(p, _)| p == path)
    {
        Some((_, v)) => v.push((r, t)),
        None => by_file.push((path.to_path_buf(), vec![(r, t)])),
    };
    let renamed = name.trim();
    let decl_text = text_of(decl_path).unwrap_or_default();
    let old_name = decl_text.get(decl.name.clone()).unwrap_or("");
    let new_list: Vec<String> = params.iter().map(|p| p.text.trim().to_string()).collect();
    let mut decl_params = decl.receiver.iter().cloned().collect::<Vec<_>>();
    decl_params.extend(new_list);
    push(decl_path, decl.params.clone(), decl_params.join(", "));
    // The return type (D-607): changed, added or taken away.
    let ret = ret.trim();
    if ret != decl.ret.as_deref().unwrap_or("").trim() {
        let written = if ret.is_empty() {
            String::new()
        } else {
            decl.ret_format.replace("{}", ret)
        };
        push(decl_path, decl.ret_span.clone(), written);
    }
    if !renamed.is_empty() && renamed != old_name {
        push(decl_path, decl.name.clone(), renamed.to_string());
    }
    let mut skipped = 0;
    for r in refs {
        if r.path == decl_path && r.name == decl.name {
            continue; // the declaration itself
        }
        if !renamed.is_empty() && renamed != old_name {
            push(&r.path, r.name.clone(), renamed.to_string());
        }
        let Some(call) = &r.call else { continue };
        let Some(text) = text_of(&r.path) else {
            continue;
        };
        // A receiver passed first by a path call stays first.
        let pass_receiver = decl.receiver.is_some() && call.by_path;
        let args: Vec<&str> = call
            .list
            .iter()
            .map(|a| text.get(a.clone()).unwrap_or(""))
            .collect();
        let (first, rest) = if pass_receiver && !args.is_empty() {
            (Some(args[0]), &args[1..])
        } else {
            (None, &args[..])
        };
        if rest.len() < decl.list.len() {
            skipped += 1;
            continue;
        }
        let mut out: Vec<String> = first.iter().map(|s| s.to_string()).collect();
        for p in params {
            out.push(match p.origin {
                Some(i) => rest.get(i).map_or_else(String::new, |s| s.to_string()),
                None if p.default.trim().is_empty() => "todo!()".into(),
                None => p.default.trim().to_string(),
            });
        }
        push(&r.path, call.args.clone(), out.join(", "));
    }
    (by_file, skipped)
}

/// The changed lines as they'll read (D-607): `file:line  text`, a line
/// once, at most `max` (then how many more).
pub fn preview(
    edits: &[FileEdits],
    text_of: &dyn Fn(&std::path::Path) -> Option<String>,
    max: usize,
) -> Vec<String> {
    let mut out = Vec::new();
    for (path, list) in edits {
        let Some(text) = text_of(path) else { continue };
        let mut list = list.clone();
        list.sort_by_key(|(r, _)| (r.start, r.end));
        // Applied in order, each edit's new start.
        let mut new = String::with_capacity(text.len());
        let mut at = 0;
        let mut starts = Vec::new();
        for (r, t) in &list {
            if r.start < at {
                continue; // overlapping: skipped as the editor would refuse it
            }
            new.push_str(&text[at..r.start]);
            starts.push(new.len());
            new.push_str(t);
            at = r.end;
        }
        new.push_str(&text[at..]);
        let file = path
            .file_name()
            .map_or_else(String::new, |f| f.to_string_lossy().into_owned());
        let mut lines: Vec<usize> = starts
            .iter()
            .map(|&b| new[..b.min(new.len())].matches('\n').count())
            .collect();
        lines.dedup();
        for l in lines {
            let line = new.lines().nth(l).unwrap_or("").trim();
            let line = if line.is_empty() { "(removed)" } else { line };
            out.push(format!("{file}:{}  {line}", l + 1));
        }
    }
    if out.len() > max {
        let more = out.len() - max;
        out.truncate(max);
        out.push(format!("… and {more} more"));
    }
    out
}

/// What the dialog was left with.
#[derive(Clone, Debug, PartialEq)]
pub struct Answer {
    pub name: String,
    pub params: Vec<NewParam>,
    /// The return type as written (empty: none).
    pub ret: String,
}

/// A button pressed.
#[derive(Clone, Debug, PartialEq)]
pub enum Choice {
    Refactor(Answer),
    /// Show what would change, the dialog staying open.
    Preview(Answer),
    Cancel,
}

#[derive(Default)]
struct Handles {
    name: Option<State<String>>,
    origins: Option<State<Vec<Option<usize>>>>,
    /// Each row's name and type (D-609), and value in calls.
    texts: Vec<State<String>>,
    types: Vec<State<String>>,
    defaults: Vec<State<String>>,
    ret: Option<State<String>>,
    preview: Option<State<Vec<String>>>,
}

#[derive(Clone)]
struct Form {
    title: String,
    name: String,
    params: Vec<String>,
    ret: String,
    /// How the language splits a parameter into name and type, and joins
    /// them (D-609).
    split: fn(&str) -> (String, String),
    handles: Rc<RefCell<Handles>>,
}

impl PartialEq for Form {
    fn eq(&self, o: &Self) -> bool {
        Rc::ptr_eq(&self.handles, &o.handles)
    }
}

impl Component for Form {
    fn body(&self, cx: &mut ViewCx) -> impl View {
        let name = cx.state(|| self.name.clone());
        let origins = cx.state(|| (0..self.params.len()).map(Some).collect::<Vec<_>>());
        // A fixed pool of fields, called in the same order every time.
        let split = self.split;
        let texts: Vec<State<String>> = (0..MAX_PARAMS)
            .map(|i| cx.state(|| self.params.get(i).map(|p| split(p).0).unwrap_or_default()))
            .collect();
        let types: Vec<State<String>> = (0..MAX_PARAMS)
            .map(|i| cx.state(|| self.params.get(i).map(|p| split(p).1).unwrap_or_default()))
            .collect();
        let defaults: Vec<State<String>> = (0..MAX_PARAMS).map(|_| cx.state(String::new)).collect();
        let ret = cx.state(|| self.ret.clone());
        let preview = cx.state(Vec::<String>::new);
        {
            let mut h = self.handles.borrow_mut();
            h.ret = Some(ret);
            h.preview = Some(preview);
            h.name = Some(name);
            h.origins = Some(origins);
            h.texts = texts.clone();
            h.types = types.clone();
            h.defaults = defaults.clone();
        }
        let rows_now = origins.get();
        let n = rows_now.len();
        // Swap rows `a` and `b`: their origins, texts and values.
        let pools = [texts.clone(), types.clone(), defaults.clone()];
        let swap = move |a: usize, b: usize| {
            origins.update(|o| o.swap(a, b));
            for p in &pools {
                let (x, y) = (p[a].get(), p[b].get());
                p[a].set(y);
                p[b].set(x);
            }
        };
        let rows: Vec<_> = (0..n)
            .map(|i| {
                let added = rows_now[i].is_none();
                let pools2 = [texts.clone(), types.clone(), defaults.clone()];
                let swap_up = swap.clone();
                let swap_down = swap.clone();
                hstack![
                    text_field("name", texts[i]).frame(Some(150.0), None),
                    text_field("Type", types[i]).frame(Some(170.0), None),
                    added.then(|| {
                        text_field("Value in calls", defaults[i]).frame(Some(130.0), None)
                    }),
                    // The column kept for others.
                    (!added).then(|| label("").frame(Some(130.0), None)),
                    button("↑").on_click(move || {
                        if i > 0 {
                            swap_up(i - 1, i);
                        }
                    }),
                    button("↓").on_click(move || {
                        if i + 1 < n {
                            swap_down(i, i + 1);
                        }
                    }),
                    button("Remove").on_click(move || {
                        // Close the gap: later rows move up one.
                        for p in &pools2 {
                            for j in i..n.saturating_sub(1) {
                                p[j].set(p[j + 1].get());
                            }
                            p[n - 1].set(String::new());
                        }
                        origins.update(|o| {
                            o.remove(i);
                        });
                    }),
                ]
                .spacing(6.0)
            })
            .collect();
        let pools3 = [texts.clone(), types.clone(), defaults.clone()];
        vstack![
            label(self.title.clone()).size(12.0).secondary(),
            hstack![
                label("Name"),
                text_field("Name", name).frame(Some(260.0), None)
            ]
            .spacing(8.0),
            label("Parameters").size(12.0).secondary(),
            // The table's header (D-609).
            hstack![
                label("Name")
                    .size(12.0)
                    .secondary()
                    .frame(Some(150.0), None),
                label("Type")
                    .size(12.0)
                    .secondary()
                    .frame(Some(170.0), None),
                label("Value in calls")
                    .size(12.0)
                    .secondary()
                    .frame(Some(130.0), None),
            ]
            .spacing(6.0),
            oxide_ui::kit::view::vstack(rows).spacing(6.0),
            button("Add Parameter").on_click(move || {
                if n < MAX_PARAMS {
                    for p in &pools3 {
                        p[n].set(String::new());
                    }
                    origins.update(|o| o.push(None));
                }
            }),
            hstack![
                label("Return type"),
                text_field("None", ret).frame(Some(260.0), None)
            ]
            .spacing(8.0),
            // The preview, once asked for (D-607).
            (!preview.get().is_empty()).then(|| {
                vstack![
                    label("Preview").size(12.0).secondary(),
                    oxide_ui::kit::view::vstack(
                        preview
                            .get()
                            .into_iter()
                            .map(|l| label(l).size(12.0))
                            .collect::<Vec<_>>()
                    )
                    .spacing(2.0),
                ]
                .spacing(4.0)
            }),
        ]
        .spacing(8.0)
        .padding(4.0)
        .frame(Some(760.0), None)
    }
}

/// An open Change Signature dialog.
pub struct ChangeSignatureDialog {
    pub overlay: WidgetId,
    choice: Rc<Cell<Option<usize>>>,
    handles: Rc<RefCell<Handles>>,
    join: fn(&str, &str) -> String,
    #[cfg(test)]
    split: fn(&str) -> (String, String),
}

impl ChangeSignatureDialog {
    /// Show it for a function named `name` with `params` (as written).
    pub fn show(
        tree: &mut WidgetTree,
        name: &str,
        params: Vec<String>,
        ret: &str,
        split: fn(&str) -> (String, String),
        join: fn(&str, &str) -> String,
    ) -> Self {
        let handles: Rc<RefCell<Handles>> = Rc::default();
        let form = Form {
            title: format!("Change the signature of {name}"),
            name: name.to_string(),
            params,
            ret: ret.to_string(),
            split,
            handles: handles.clone(),
        };
        let (overlay, choice) = Dialog::show_with(
            tree,
            "Change Signature",
            &[],
            Some(Box::new(move |tree: &mut WidgetTree, body: WidgetId| {
                oxide_ui::kit::view::hosting(tree, body, form);
            })),
            &["Refactor", "Preview", "Cancel"],
            0,
            2,
        );
        Self {
            overlay,
            choice,
            handles,
            join,
            #[cfg(test)]
            split,
        }
    }

    /// Each frame: a button pressed, if one was. Refactor and Cancel
    /// close the dialog; Preview leaves it open.
    pub fn sync(&mut self, tree: &mut WidgetTree) -> Option<Choice> {
        let c = self.choice.take()?;
        if c == 1 {
            return Some(Choice::Preview(self.answer()));
        }
        tree.close_overlay(self.overlay);
        Some(if c == 0 {
            Choice::Refactor(self.answer())
        } else {
            Choice::Cancel
        })
    }

    /// Show the preview's lines in the dialog.
    pub fn set_preview(&self, lines: Vec<String>) {
        if let Some(p) = self.handles.borrow().preview {
            p.set(lines);
        }
    }

    /// The name, parameters and return type as they stand (empty
    /// parameters left out).
    pub fn answer(&self) -> Answer {
        let h = self.handles.borrow();
        let name = h.name.map(|s| s.get()).unwrap_or_default();
        let origins = h.origins.map(|s| s.get()).unwrap_or_default();
        let params = origins
            .iter()
            .enumerate()
            .filter_map(|(i, o)| {
                let name = h.texts.get(i).map(|s| s.get()).unwrap_or_default();
                let ty = h.types.get(i).map(|s| s.get()).unwrap_or_default();
                // A row without a name is left out.
                (!name.trim().is_empty()).then(|| NewParam {
                    origin: *o,
                    text: (self.join)(name.trim(), ty.trim()),
                    default: h.defaults.get(i).map(|s| s.get()).unwrap_or_default(),
                })
            })
            .collect();
        let ret = h.ret.map(|s| s.get()).unwrap_or_default();
        Answer { name, params, ret }
    }

    /// The preview's lines shown (tests).
    #[cfg(test)]
    pub fn preview_for_tests(&self) -> Vec<String> {
        self.handles
            .borrow()
            .preview
            .map(|p| p.get())
            .unwrap_or_default()
    }

    /// A row's name and type as shown (tests).
    #[cfg(test)]
    pub fn row_for_tests(&self, row: usize) -> (String, String) {
        let h = self.handles.borrow();
        (h.texts[row].get(), h.types[row].get())
    }

    /// Set a row's type as typing would (tests).
    #[cfg(test)]
    pub fn set_type_for_tests(&self, row: usize, ty: &str) {
        self.handles.borrow().types[row].set(ty.into());
    }

    /// Set the return type as typing would (tests).
    #[cfg(test)]
    pub fn set_ret_for_tests(&self, ret: &str) {
        if let Some(r) = self.handles.borrow().ret {
            r.set(ret.into());
        }
    }

    /// Set a row as typing would, or add one (tests).
    #[cfg(test)]
    pub fn edit_for_tests(&self, row: usize, text: &str, default: &str) {
        let h = self.handles.borrow();
        if let Some(o) = h.origins
            && row >= o.get().len()
        {
            o.update(|v| v.push(None));
        }
        let (name, ty) = (self.split)(text);
        h.texts[row].set(name);
        h.types[row].set(ty);
        h.defaults[row].set(default.into());
    }

    /// Choose a button as a click would (tests).
    #[cfg(test)]
    pub fn choose_for_tests(&self, button: usize) {
        self.choice.set(Some(button));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    /// The table (D-609): each parameter split into name and type; the
    /// answer joins them again, a row without a name left out.
    #[test]
    fn the_table_splits_and_joins() {
        let mut tree = WidgetTree::new();
        let root = tree.add(oxide_ui::kit::widgets::Panel::new(Default::default()));
        tree.set_root(root);
        let split = |p: &str| match p.split_once(':') {
            Some((n, t)) => (n.trim().to_string(), t.trim().to_string()),
            None => (p.to_string(), String::new()),
        };
        let join = |n: &str, t: &str| format!("{n}: {t}");
        let d = ChangeSignatureDialog::show(
            &mut tree,
            "f",
            vec!["a: u8".into(), "b: Vec<String>".into()],
            "",
            split,
            join,
        );
        tree.layout((1200.0, 800.0), 1.0, &mut oxide_render::TextSystem::new());
        oxide_ui::kit::view::flush(&mut tree);
        assert_eq!(d.row_for_tests(1), ("b".into(), "Vec<String>".into()));
        d.set_type_for_tests(0, "u64");
        d.edit_for_tests(2, "", "");
        let texts: Vec<String> = d.answer().params.into_iter().map(|p| p.text).collect();
        assert_eq!(texts, ["a: u64", "b: Vec<String>"]);
    }

    /// A return type taken away, or changed; the same one leaves it.
    #[test]
    fn return_types_change() {
        let a = "fn f(x: u8) -> u32 { 0 }\n";
        let decl = Declaration {
            name: 3..4,
            params: 5..10,
            receiver: None,
            list: vec!["x: u8".into()],
            ret_span: 11..18,
            ret: Some("u32".into()),
            ret_format: " -> {}",
        };
        let keep = [NewParam {
            origin: Some(0),
            text: "x: u8".into(),
            default: String::new(),
        }];
        let text_of = |_: &std::path::Path| Some(a.to_string());
        let run = |ret: &str| {
            let (e, _) = plan(Path::new("a.rs"), &decl, "f", &keep, ret, &[], &text_of);
            let mut out = a.to_string();
            let mut list = e[0].1.clone();
            list.sort_by_key(|(r, _)| std::cmp::Reverse(r.start));
            for (r, t) in list {
                out.replace_range(r, &t);
            }
            out
        };
        assert_eq!(run(""), "fn f(x: u8) { 0 }\n");
        assert_eq!(run("u64"), "fn f(x: u8) -> u64 { 0 }\n");
        assert_eq!(run(" u32 "), a);
    }

    /// The preview: each changed line as it'll read, once, capped.
    #[test]
    fn preview_lists_changed_lines() {
        let a = "fn f(a: u8) {}\nfn g() {\n    f(1);\n    f(2);\n}\n";
        let at = |s: &str, nth: usize| a.match_indices(s).nth(nth).unwrap().0;
        let edits = vec![(
            PathBuf::from("/p/a.rs"),
            vec![
                (
                    at("a: u8", 0)..at("a: u8", 0) + 5,
                    "a: u8, b: bool".to_string(),
                ),
                (at("1", 0)..at("1", 0) + 1, "1, true".to_string()),
                (at("2", 0)..at("2", 0) + 1, "2, true".to_string()),
            ],
        )];
        let text_of = |_: &std::path::Path| Some(a.to_string());
        assert_eq!(
            preview(&edits, &text_of, 10),
            [
                "a.rs:1  fn f(a: u8, b: bool) {}",
                "a.rs:3  f(1, true);",
                "a.rs:4  f(2, true);"
            ]
        );
        assert_eq!(preview(&edits, &text_of, 2)[2], "… and 1 more");
    }

    /// The declaration rewritten; calls reordered, an added argument
    /// given its value, a removed one dropped; a path call keeps its
    /// receiver first; a reference that isn't a call only renamed; a call
    /// with too few arguments counted.
    #[test]
    fn plan_rewrites_declaration_and_calls() {
        let a = "impl S { fn add(&self, a: u32, b: &str) {} }\n";
        let b = "fn m() { s.add(1, \"x\"); S::add(&s, 2, \"y\"); let f = S::add; s.add(); }\n";
        let text_of = |p: &Path| Some(if p == Path::new("a.rs") { a } else { b }.to_string());
        let at = |t: &str, s: &str, nth: usize| t.match_indices(s).nth(nth).unwrap().0;
        let span = |t: &str, s: &str, nth: usize| at(t, s, nth)..at(t, s, nth) + s.len();
        let decl = Declaration {
            name: span(a, "add", 0),
            params: span(a, "&self, a: u32, b: &str", 0),
            receiver: Some("&self".into()),
            list: vec!["a: u32".into(), "b: &str".into()],
            ret_span: at(a, ") {}", 0) + 1..at(a, ") {}", 0) + 1,
            ret: None,
            ret_format: " -> {}",
        };
        let call = |args: Range<usize>, list: Vec<Range<usize>>, by_path| CallSite {
            args,
            list,
            by_path,
        };
        let refs = vec![
            Reference {
                path: "a.rs".into(),
                name: decl.name.clone(),
                call: None,
            },
            Reference {
                path: "b.rs".into(),
                name: span(b, "add", 0),
                call: Some(call(
                    span(b, "1, \"x\"", 0),
                    vec![span(b, "1", 0), span(b, "\"x\"", 0)],
                    false,
                )),
            },
            Reference {
                path: "b.rs".into(),
                name: span(b, "add", 1),
                call: Some(call(
                    span(b, "&s, 2, \"y\"", 0),
                    vec![span(b, "&s", 0), span(b, "2", 0), span(b, "\"y\"", 0)],
                    true,
                )),
            },
            Reference {
                path: "b.rs".into(),
                name: span(b, "add", 2),
                call: None,
            },
            Reference {
                path: "b.rs".into(),
                name: span(b, "add", 3),
                call: Some(call(
                    at(b, "add()", 0) + 4..at(b, "add()", 0) + 4,
                    vec![],
                    false,
                )),
            },
        ];
        // `b` first, `a` dropped, `c: bool` added (false in calls).
        let params = [
            NewParam {
                origin: Some(1),
                text: "b: &str".into(),
                default: String::new(),
            },
            NewParam {
                origin: None,
                text: "c: bool".into(),
                default: "false".into(),
            },
        ];
        let (edits, skipped) = plan(
            Path::new("a.rs"),
            &decl,
            "plus",
            &params,
            "bool",
            &refs,
            &text_of,
        );
        assert_eq!(skipped, 1, "`s.add()` has too few arguments");
        let apply = |t: &str, file: &str| {
            let mut e = edits
                .iter()
                .find(|(p, _)| p == Path::new(file))
                .map(|(_, e)| e.clone())
                .unwrap();
            e.sort_by_key(|(r, _)| std::cmp::Reverse(r.start));
            let mut out = t.to_string();
            for (r, s) in e {
                out.replace_range(r, &s);
            }
            out
        };
        assert_eq!(
            apply(a, "a.rs"),
            "impl S { fn plus(&self, b: &str, c: bool) -> bool {} }\n"
        );
        assert_eq!(
            apply(b, "b.rs"),
            "fn m() { s.plus(\"x\", false); S::plus(&s, \"y\", false); let f = S::plus; s.plus(); }\n"
        );
    }
}
