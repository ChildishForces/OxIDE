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

/// One file's edits: (bytes, new text).
pub type FileEdits = (PathBuf, Vec<(Range<usize>, String)>);

/// The edits that make `decl` (in `decl_path`) `name(params)`, and each
/// reference follow: its name, and a call's arguments reordered, dropped
/// or added. `text_of` reads a file's text, for an argument's text.
pub fn plan(
    decl_path: &std::path::Path,
    decl: &Declaration,
    name: &str,
    params: &[NewParam],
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

#[derive(Default)]
struct Handles {
    name: Option<State<String>>,
    origins: Option<State<Vec<Option<usize>>>>,
    texts: Vec<State<String>>,
    defaults: Vec<State<String>>,
}

#[derive(Clone)]
struct Form {
    title: String,
    name: String,
    params: Vec<String>,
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
        let texts: Vec<State<String>> = (0..MAX_PARAMS)
            .map(|i| cx.state(|| self.params.get(i).cloned().unwrap_or_default()))
            .collect();
        let defaults: Vec<State<String>> = (0..MAX_PARAMS).map(|_| cx.state(String::new)).collect();
        {
            let mut h = self.handles.borrow_mut();
            h.name = Some(name);
            h.origins = Some(origins);
            h.texts = texts.clone();
            h.defaults = defaults.clone();
        }
        let rows_now = origins.get();
        let n = rows_now.len();
        // Swap rows `a` and `b`: their origins, texts and values.
        let (ts, ds) = (texts.clone(), defaults.clone());
        let swap = move |a: usize, b: usize| {
            origins.update(|o| o.swap(a, b));
            let (ta, tb) = (ts[a].get(), ts[b].get());
            ts[a].set(tb);
            ts[b].set(ta);
            let (da, db) = (ds[a].get(), ds[b].get());
            ds[a].set(db);
            ds[b].set(da);
        };
        let rows: Vec<_> = (0..n)
            .map(|i| {
                let added = rows_now[i].is_none();
                let (texts2, defaults2) = (texts.clone(), defaults.clone());
                let swap_up = swap.clone();
                let swap_down = swap.clone();
                hstack![
                    text_field("name: Type", texts[i]).frame(Some(240.0), None),
                    added.then(|| {
                        text_field("Value in calls", defaults[i]).frame(Some(130.0), None)
                    }),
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
                        for j in i..n.saturating_sub(1) {
                            texts2[j].set(texts2[j + 1].get());
                            defaults2[j].set(defaults2[j + 1].get());
                        }
                        texts2[n - 1].set(String::new());
                        defaults2[n - 1].set(String::new());
                        origins.update(|o| {
                            o.remove(i);
                        });
                    }),
                ]
                .spacing(6.0)
            })
            .collect();
        let (texts3, defaults3) = (texts.clone(), defaults.clone());
        vstack![
            label(self.title.clone()).size(12.0).secondary(),
            hstack![
                label("Name"),
                text_field("Name", name).frame(Some(260.0), None)
            ]
            .spacing(8.0),
            label("Parameters").size(12.0).secondary(),
            oxide_ui::kit::view::vstack(rows).spacing(6.0),
            button("Add Parameter").on_click(move || {
                if n < MAX_PARAMS {
                    texts3[n].set(String::new());
                    defaults3[n].set(String::new());
                    origins.update(|o| o.push(None));
                }
            }),
        ]
        .spacing(8.0)
        .padding(4.0)
        .frame(Some(680.0), None)
    }
}

/// An open Change Signature dialog.
pub struct ChangeSignatureDialog {
    pub overlay: WidgetId,
    choice: Rc<Cell<Option<usize>>>,
    handles: Rc<RefCell<Handles>>,
}

impl ChangeSignatureDialog {
    /// Show it for a function named `name` with `params` (as written).
    pub fn show(tree: &mut WidgetTree, name: &str, params: Vec<String>) -> Self {
        let handles: Rc<RefCell<Handles>> = Rc::default();
        let form = Form {
            title: format!("Change the signature of {name}"),
            name: name.to_string(),
            params,
            handles: handles.clone(),
        };
        let (overlay, choice) = Dialog::show_with(
            tree,
            "Change Signature",
            &[],
            Some(Box::new(move |tree: &mut WidgetTree, body: WidgetId| {
                oxide_ui::kit::view::hosting(tree, body, form);
            })),
            &["Refactor", "Cancel"],
            0,
            1,
        );
        Self {
            overlay,
            choice,
            handles,
        }
    }

    /// Each frame: the answer once given (`Some(None)`: cancelled).
    pub fn sync(&mut self, tree: &mut WidgetTree) -> Option<Option<(String, Vec<NewParam>)>> {
        let c = self.choice.take()?;
        tree.close_overlay(self.overlay);
        if c != 0 {
            return Some(None);
        }
        Some(Some(self.answer()))
    }

    /// The name and parameters as they stand (empty ones left out).
    pub fn answer(&self) -> (String, Vec<NewParam>) {
        let h = self.handles.borrow();
        let name = h.name.map(|s| s.get()).unwrap_or_default();
        let origins = h.origins.map(|s| s.get()).unwrap_or_default();
        let params = origins
            .iter()
            .enumerate()
            .map(|(i, o)| NewParam {
                origin: *o,
                text: h.texts.get(i).map(|s| s.get()).unwrap_or_default(),
                default: h.defaults.get(i).map(|s| s.get()).unwrap_or_default(),
            })
            .filter(|p| !p.text.trim().is_empty())
            .collect();
        (name, params)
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
        h.texts[row].set(text.into());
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
        let (edits, skipped) = plan(Path::new("a.rs"), &decl, "plus", &params, &refs, &text_of);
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
            "impl S { fn plus(&self, b: &str, c: bool) {} }\n"
        );
        assert_eq!(
            apply(b, "b.rs"),
            "fn m() { s.plus(\"x\", false); S::plus(&s, \"y\", false); let f = S::plus; s.plus(); }\n"
        );
    }
}
