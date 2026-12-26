//! Change Signature's dialog (⌘F6, D-603, D-610), RustRover's
//! (`RsChangeSignatureDialog`): Visibility (an editable choice, hidden where
//! it can't change), Name and Return type across the top; the parameters
//! as a table of Pattern, Type and Default value (the receiver isn't a
//! row), with rows added (`p0`, `p1`…), removed and moved; Async and Unsafe;
//! the signature as it would read; the language's check, its message shown
//! and Refactor and Preview off while it fails. The language does the rest
//! (`SignatureContribution`).

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use oxide_ui::kit::view::{
    Component, State, View, ViewCx, ViewExt, button, label, picker, text_field, toggle,
};
use oxide_ui::kit::widgets::{Button, Dialog};
use oxide_ui::kit::{WidgetId, WidgetTree};
use oxide_ui::{hstack, vstack};

use crate::language::{SigParam, SignatureConfig, SignatureInfo};

/// At most this many parameters in the dialog.
pub const MAX_PARAMS: usize = 32;

/// A button pressed.
#[derive(Clone, Debug, PartialEq)]
pub enum Choice {
    Refactor(SignatureConfig),
    /// The usages listed first, to refactor from there.
    Preview(SignatureConfig),
    Cancel,
}

#[derive(Default)]
struct Handles {
    visibility: Option<State<String>>,
    name: Option<State<String>>,
    ret: Option<State<String>>,
    is_async: Option<State<bool>>,
    is_unsafe: Option<State<bool>>,
    /// Each row's original parameter (`None`: added).
    origins: Option<State<Vec<Option<usize>>>>,
    patterns: Vec<State<String>>,
    types: Vec<State<String>>,
    defaults: Vec<State<String>>,
    /// Items picked from the type fields' completion (D-648).
    imports: Rc<RefCell<Vec<String>>>,
}

impl Handles {
    fn config(&self) -> SignatureConfig {
        let get = |s: &Option<State<String>>| s.map(|s| s.get()).unwrap_or_default();
        let origins = self.origins.map(|o| o.get()).unwrap_or_default();
        SignatureConfig {
            name: get(&self.name),
            visibility: get(&self.visibility),
            ret: get(&self.ret),
            is_async: self.is_async.is_some_and(|s| s.get()),
            is_unsafe: self.is_unsafe.is_some_and(|s| s.get()),
            params: origins
                .iter()
                .enumerate()
                .map(|(i, o)| SigParam {
                    origin: *o,
                    pattern: self.patterns.get(i).map(|s| s.get()).unwrap_or_default(),
                    ty: self.types.get(i).map(|s| s.get()).unwrap_or_default(),
                    default: self.defaults.get(i).map(|s| s.get()).unwrap_or_default(),
                })
                .collect(),
            imports: self.imports.borrow().clone(),
        }
    }
}

/// The type fields' list (D-648): the language's types for the word
/// typed, each `(name, path to import it by, kind)`.
pub type TypeList = Rc<dyn Fn(&str) -> Vec<crate::language::TypeCandidate>>;

#[derive(Clone)]
struct Form {
    /// The type fields' completions, if the language has them.
    completions: Option<oxide_ui::kit::widgets::Completions>,
    info: SignatureInfo,
    validate: fn(&SignatureConfig) -> Option<String>,
    signature: fn(&SignatureInfo, &SignatureConfig) -> String,
    handles: Rc<RefCell<Handles>>,
}

impl PartialEq for Form {
    fn eq(&self, o: &Self) -> bool {
        Rc::ptr_eq(&self.handles, &o.handles)
    }
}

impl Component for Form {
    fn body(&self, cx: &mut ViewCx) -> impl View {
        let start = &self.info.config;
        let visibility = cx.state(|| start.visibility.clone());
        // The visibility's list, and the last choice put in the field.
        let pick = cx.state(|| start.visibility.clone());
        let picked = cx.state(|| start.visibility.clone());
        let name = cx.state(|| start.name.clone());
        let ret = cx.state(|| start.ret.clone());
        let is_async = cx.state(|| start.is_async);
        let is_unsafe = cx.state(|| start.is_unsafe);
        let origins = cx.state(|| start.params.iter().map(|p| p.origin).collect::<Vec<_>>());
        // Fixed pools of fields, called in the same order every time.
        let mut pool = |f: fn(&SigParam) -> String| -> Vec<State<String>> {
            (0..MAX_PARAMS)
                .map(|i| cx.state(|| start.params.get(i).map(f).unwrap_or_default()))
                .collect()
        };
        let patterns = pool(|p| p.pattern.clone());
        let types = pool(|p| p.ty.clone());
        let defaults = pool(|p| p.default.clone());
        {
            let mut h = self.handles.borrow_mut();
            h.visibility = Some(visibility);
            h.name = Some(name);
            h.ret = Some(ret);
            h.is_async = Some(is_async);
            h.is_unsafe = Some(is_unsafe);
            h.origins = Some(origins);
            h.patterns = patterns.clone();
            h.types = types.clone();
            h.defaults = defaults.clone();
        }
        // A choice made in the list goes into the field.
        if pick.get() != picked.get() {
            picked.set(pick.get());
            visibility.set(pick.get());
        }
        let config = self.handles.borrow().config();
        let error = (self.validate)(&config);
        let preview = (self.signature)(&self.info, &config);

        let rows_now = origins.get();
        let n = rows_now.len();
        let all = [patterns.clone(), types.clone(), defaults.clone()];
        let swap = move |a: usize, b: usize| {
            origins.update(|o| o.swap(a, b));
            for p in &all {
                let (x, y) = (p[a].get(), p[b].get());
                p[a].set(y);
                p[b].set(x);
            }
        };
        let rows: Vec<_> = (0..n)
            .map(|i| {
                let pools = [patterns.clone(), types.clone(), defaults.clone()];
                let (up, down) = (swap.clone(), swap.clone());
                hstack![
                    text_field("", patterns[i]).frame(Some(170.0), None),
                    with_types(text_field("", types[i]), &self.completions)
                        .frame(Some(200.0), None),
                    text_field("", defaults[i]).frame(Some(170.0), None),
                    button("↑").on_click(move || {
                        if i > 0 {
                            up(i - 1, i);
                        }
                    }),
                    button("↓").on_click(move || {
                        if i + 1 < n {
                            down(i, i + 1);
                        }
                    }),
                    button("−").on_click(move || {
                        for p in &pools {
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
        let add = [patterns.clone(), types.clone(), defaults.clone()];
        // The visibility's list: as written, none, and the usual ones.
        let mut options: Vec<(String, String)> = Vec::new();
        for v in [
            start.visibility.as_str(),
            "",
            "pub",
            "pub(crate)",
            "pub(super)",
        ] {
            if !options.iter().any(|(x, _)| x == v) {
                let title = if v.is_empty() {
                    " ".to_string()
                } else {
                    v.to_string()
                };
                options.push((v.to_string(), title));
            }
        }
        vstack![
            hstack![
                self.info.allows_visibility.then(|| {
                    vstack![
                        label("Visibility:").size(12.0),
                        hstack![
                            text_field("", visibility).frame(Some(130.0), None),
                            picker(options, pick).width(40.0),
                        ]
                        .spacing(4.0),
                    ]
                    .spacing(4.0)
                }),
                vstack![
                    label("Name:").size(12.0),
                    text_field("", name).frame(Some(200.0), None)
                ]
                .spacing(4.0),
                vstack![
                    label("Return type:").size(12.0),
                    with_types(text_field("", ret), &self.completions).frame(Some(240.0), None)
                ]
                .spacing(4.0),
            ]
            .spacing(12.0),
            label("Parameters").size(12.0).secondary(),
            hstack![
                label("Pattern:")
                    .size(12.0)
                    .secondary()
                    .frame(Some(170.0), None),
                label("Type")
                    .size(12.0)
                    .secondary()
                    .frame(Some(200.0), None),
                label("Default value")
                    .size(12.0)
                    .secondary()
                    .frame(Some(170.0), None),
            ]
            .spacing(6.0),
            oxide_ui::kit::view::vstack(rows).spacing(6.0),
            button("+").on_click(move || {
                if n < MAX_PARAMS {
                    add[0][n].set(format!("p{n}"));
                    add[1][n].set(String::new());
                    add[2][n].set(String::new());
                    origins.update(|o| o.push(None));
                }
            }),
            hstack![
                toggle("Async", is_async),
                // Only where the language has it (Rust's).
                self.info.allows_unsafe.then(|| toggle("Unsafe", is_unsafe)),
            ]
            .spacing(16.0),
            label("Signature Preview").size(12.0).secondary(),
            label(preview).size(13.0).wrap(),
            error.map(|e| label(e)
                .size(12.0)
                .color(oxide_ui::theme::EDITOR_ERROR)
                .wrap()),
        ]
        .spacing(8.0)
        .padding(4.0)
        .frame(Some(860.0), None)
    }
}

/// A type field: completing from the language's types (D-648).
fn with_types(
    f: oxide_ui::kit::view::TextFieldView,
    c: &Option<oxide_ui::kit::widgets::Completions>,
) -> oxide_ui::kit::view::TextFieldView {
    match c {
        Some(c) => f.completions(c.clone()),
        None => f,
    }
}

/// The type fields' completions from the language's list: each type, its
/// kind and (when it isn't in scope) where it's from; picking one that
/// isn't in scope records its import, as RustRover's fields auto-import.
fn type_completions(
    list: TypeList,
    imports: Rc<RefCell<Vec<String>>>,
) -> oxide_ui::kit::widgets::Completions {
    Rc::new(move |word: &str| {
        list(word)
            .into_iter()
            .map(|t| {
                let from = t
                    .path
                    .as_deref()
                    .and_then(|p| p.rsplit_once("::"))
                    .map(|(m, _)| m.to_string())
                    .unwrap_or_default();
                let on_pick: Option<Rc<dyn Fn()>> = t.path.clone().map(|p| {
                    let imports = imports.clone();
                    Rc::new(move || {
                        let mut v = imports.borrow_mut();
                        if !v.contains(&p) {
                            v.push(p.clone());
                        }
                    }) as Rc<dyn Fn()>
                });
                oxide_ui::kit::widgets::Completion {
                    item: oxide_ui::kit::widgets::PopupItem {
                        label: t.name.clone(),
                        label_detail: if from.is_empty() {
                            String::new()
                        } else {
                            format!(" ({from})")
                        },
                        detail: t.kind.clone(),
                        ..Default::default()
                    },
                    insert: t.name,
                    on_pick,
                }
            })
            .collect()
    })
}

/// An open Change Signature dialog.
pub struct ChangeSignatureDialog {
    pub overlay: WidgetId,
    choice: Rc<Cell<Option<usize>>>,
    handles: Rc<RefCell<Handles>>,
    validate: fn(&SignatureConfig) -> Option<String>,
}

impl ChangeSignatureDialog {
    /// Show it for a function as `info` reads it.
    pub fn show(
        tree: &mut WidgetTree,
        info: SignatureInfo,
        validate: fn(&SignatureConfig) -> Option<String>,
        signature: fn(&SignatureInfo, &SignatureConfig) -> String,
        types: Option<TypeList>,
    ) -> Self {
        let handles: Rc<RefCell<Handles>> = Rc::default();
        let imports = handles.borrow().imports.clone();
        let form = Form {
            completions: types.map(|t| type_completions(t, imports)),
            info,
            validate,
            signature,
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
            validate,
        }
    }

    /// Each frame: Refactor and Preview on only while the signature is
    /// valid; a button pressed, if one was (the dialog closes).
    pub fn sync(&mut self, tree: &mut WidgetTree) -> Option<Choice> {
        let config = self.answer();
        let valid = (self.validate)(&config).is_none();
        for i in [0, 1] {
            if let Some(b) = Dialog::button(tree, self.overlay, i)
                && tree
                    .get_mut::<Button>(b)
                    .is_some_and(|b| b.set_enabled(valid))
            {
                let f = tree.frame(b);
                tree.invalidate(f);
            }
        }
        let c = self.choice.take()?;
        if c != 2 && !valid {
            return None;
        }
        tree.close_overlay(self.overlay);
        Some(match c {
            0 => Choice::Refactor(config),
            1 => Choice::Preview(config),
            _ => Choice::Cancel,
        })
    }

    /// The signature as it stands.
    pub fn answer(&self) -> SignatureConfig {
        self.handles.borrow().config()
    }

    /// Edit the signature as typing would (tests).
    #[cfg(test)]
    pub fn edit_for_tests(&self, f: impl FnOnce(&mut SignatureConfig)) {
        let mut c = self.answer();
        f(&mut c);
        let h = self.handles.borrow();
        let set = |s: &Option<State<String>>, v: &str| {
            if let Some(s) = s {
                s.set(v.to_string());
            }
        };
        set(&h.name, &c.name);
        set(&h.visibility, &c.visibility);
        set(&h.ret, &c.ret);
        if let Some(s) = h.is_async {
            s.set(c.is_async);
        }
        if let Some(s) = h.is_unsafe {
            s.set(c.is_unsafe);
        }
        if let Some(o) = h.origins {
            o.set(c.params.iter().map(|p| p.origin).collect());
        }
        for (i, p) in c.params.iter().enumerate() {
            h.patterns[i].set(p.pattern.clone());
            h.types[i].set(p.ty.clone());
            h.defaults[i].set(p.default.clone());
        }
    }

    /// Press a button (tests).
    #[cfg(test)]
    pub fn choose_for_tests(&self, button: usize) {
        self.choice.set(Some(button));
    }
}

/// The edit turning `old` into `new`: the part between what they share at
/// the start and at the end.
pub fn minimal_edit(old: &str, new: &str) -> (std::ops::Range<usize>, String) {
    let mut pre = old
        .bytes()
        .zip(new.bytes())
        .take_while(|(a, b)| a == b)
        .count();
    while !old.is_char_boundary(pre) || !new.is_char_boundary(pre) {
        pre -= 1;
    }
    let max = old.len().min(new.len()) - pre;
    let mut suf = old
        .bytes()
        .rev()
        .zip(new.bytes().rev())
        .take(max)
        .take_while(|(a, b)| a == b)
        .count();
    while !old.is_char_boundary(old.len() - suf) || !new.is_char_boundary(new.len() - suf) {
        suf -= 1;
    }
    (pre..old.len() - suf, new[pre..new.len() - suf].to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn minimal_edits() {
        assert_eq!(
            minimal_edit("fn a(x: u8) {}", "fn a(y: u8) {}"),
            (5..6, "y".into())
        );
        assert_eq!(minimal_edit("abc", "abc"), (3..3, String::new()));
        assert_eq!(minimal_edit("aXa", "aa"), (1..2, String::new()));
        assert_eq!(minimal_edit("é1é", "é2é"), (2..3, "2".into()));
    }

    /// The dialog: the function's signature to start; Refactor refused
    /// while the check fails, then its answer.
    #[test]
    fn the_dialog_reads_and_checks() {
        let mut tree = WidgetTree::new();
        let root = tree.add(oxide_ui::kit::widgets::Panel::new(Default::default()));
        tree.set_root(root);
        let info = SignatureInfo {
            config: SignatureConfig {
                name: "foo".into(),
                visibility: "pub".into(),
                params: vec![SigParam {
                    origin: Some(0),
                    pattern: "a".into(),
                    ty: "u32".into(),
                    default: String::new(),
                }],
                ..Default::default()
            },
            allows_visibility: true,
            ..Default::default()
        };
        let validate = |c: &SignatureConfig| {
            c.params
                .iter()
                .position(|p| p.ty.is_empty())
                .map(|i| format!("Please enter type for parameter {i}"))
        };
        let sig = |_: &SignatureInfo, c: &SignatureConfig| {
            format!("{} fn {}({} params)", c.visibility, c.name, c.params.len())
        };
        // The type fields' list (D-648): one type in scope, one not.
        let types: TypeList = Rc::new(|word: &str| {
            [
                ("Span", None),
                ("Spam", Some("crate::foo::Spam".to_string())),
            ]
            .into_iter()
            .filter(|(n, _)| n.starts_with(word))
            .map(|(n, p)| crate::language::TypeCandidate {
                name: n.into(),
                path: p,
                kind: "struct".into(),
            })
            .collect()
        });
        let mut d = ChangeSignatureDialog::show(&mut tree, info, validate, sig, Some(types));
        tree.layout((1400.0, 900.0), 1.0, &mut oxide_render::TextSystem::new());
        oxide_ui::kit::view::flush(&mut tree);
        assert_eq!(d.answer().name, "foo");
        d.edit_for_tests(|c| {
            c.params.push(SigParam {
                origin: None,
                pattern: "p1".into(),
                ..Default::default()
            })
        });
        oxide_ui::kit::view::flush(&mut tree);
        d.choose_for_tests(0);
        assert_eq!(d.sync(&mut tree), None, "invalid: nothing");
        d.edit_for_tests(|c| c.params[1].ty = "bool".into());
        d.choose_for_tests(0);
        let Some(Choice::Refactor(c)) = d.sync(&mut tree) else {
            panic!("refactored")
        };
        assert_eq!(c.params.len(), 2);
        assert_eq!(c.params[1].origin, None);
    }

    /// A type field completes from the language's types (D-648): typing
    /// lists them, Enter puts the chosen one in, and one not in scope is
    /// recorded to import.
    #[test]
    fn type_fields_complete_and_record_imports() {
        use oxide_ui::kit::widgets::TextField;
        let mut tree = WidgetTree::new();
        let root = tree.add(oxide_ui::kit::widgets::Panel::new(Default::default()));
        tree.set_root(root);
        let info = SignatureInfo {
            config: SignatureConfig {
                name: "foo".into(),
                ..Default::default()
            },
            ..Default::default()
        };
        let types: TypeList = Rc::new(|word: &str| {
            [
                ("Span", None),
                ("Spam", Some("crate::foo::Spam".to_string())),
            ]
            .into_iter()
            .filter(|(n, _)| n.starts_with(word))
            .map(|(n, p)| crate::language::TypeCandidate {
                name: n.into(),
                path: p,
                kind: "struct".into(),
            })
            .collect()
        });
        let d = ChangeSignatureDialog::show(
            &mut tree,
            info,
            |_| None,
            |_, _| String::new(),
            Some(types),
        );
        tree.layout((1400.0, 900.0), 1.0, &mut oxide_render::TextSystem::new());
        oxide_ui::kit::view::flush(&mut tree);
        // The fields in order: Name, then Return type (no visibility here).
        let mut fields = Vec::new();
        let mut stack = vec![d.overlay];
        while let Some(w) = stack.pop() {
            if tree.get_mut_quiet::<TextField>(w).is_some() {
                fields.push(w);
            }
            let kids = tree.children(w).to_vec();
            stack.extend(kids.into_iter().rev());
        }
        let ret = fields[1];
        tree.set_focus(Some(ret));
        tree.key_event(&oxide_ui::kit::Event::Ime(winit::event::Ime::Commit(
            "Sp".into(),
        )));
        oxide_ui::kit::view::flush(&mut tree);
        // Spam is listed second: ↓ then Enter.
        tree.perform_action(&oxide_ui::kit::actions::MOVE_DOWN);
        tree.perform_action(&oxide_ui::kit::actions::INSERT_NEWLINE);
        oxide_ui::kit::view::flush(&mut tree);
        let c = d.answer();
        assert_eq!(c.ret, "Spam");
        assert_eq!(c.imports, ["crate::foo::Spam"]);
    }
}
