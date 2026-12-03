//! Settings ▸ Appearance & Behavior ▸ Scopes and File Colors (D-735,
//! D-736), IntelliJ's pages.
//!
//! - **Scopes:** the project's scopes, each local or shared; Add, Copy and
//!   Remove; the selected one's name, whether it's shared, and its
//!   pattern, checked as it's typed (how many files it holds, or what's
//!   wrong with it); the project's files as a tree, those in the scope
//!   coloured, with Include, Include Recursively, Exclude and Exclude
//!   Recursively to change the pattern from the selected file or folder.
//! - **File Colors:** whether file colours are on, in editor tabs and the
//!   Project view; the colours, each a scope and a colour, the first
//!   whose scope holds a file giving its colour; Add, Remove, Move Up and
//!   Move Down.
//!
//! Both edit a working copy of the project's scopes, kept by Apply or OK
//! and dropped by Cancel.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use oxide_ui::kit::taffy::{
    AlignItems, Dimension, FlexDirection, LengthPercentage, LengthPercentageAuto, Size, Style,
};
use oxide_ui::kit::widgets::{Button, Label, ListView, Panel, PopUpButton, TextField, Toggle};
use oxide_ui::kit::{WidgetId, WidgetTree};
use oxide_ui::theme;
use oxide_ui::tree::{FileTree, Node, TreeView};
use serde_json::Value;

use crate::scopes::{self, COLORS, Facts, FileColor, Matcher, ScopeDef, Scopes};
use crate::settings::Settings;
use crate::settings_dialog::{FILE_COLORS_PAGE, SCOPES_PAGE};

const BODY_H: f32 = 460.0;

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Req {
    Select(usize),
    Add,
    Copy,
    Remove,
    Up,
    Down,
    Name(String),
    Pattern(String),
    Shared(bool),
    /// Include (true) or Exclude the tree's selection, recursively or not.
    Include(bool, bool),
    /// A file colour's scope and colour, by index in their lists.
    ColorScope(usize),
    ColorName(usize),
    /// A File Colors setting, turned on or off.
    Setting(&'static str, bool),
}

/// Which page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Scopes,
    Colors,
}

/// An open Scopes or File Colors page.
pub struct Page {
    kind: Kind,
    /// The scopes and colours as the page has them.
    pub working: Rc<RefCell<Scopes>>,
    reqs: Rc<RefCell<Vec<Req>>>,
    list: WidgetId,
    form: WidgetId,
    selected: Option<usize>,
    facts: Arc<Facts>,
    /// The project's files, by path from the root.
    files: Vec<String>,
    root: PathBuf,
    draft: Option<Rc<RefCell<Settings>>>,
    /// The scope form's pattern status and tree.
    status: Option<WidgetId>,
    pattern: Option<WidgetId>,
    files_tree: Option<WidgetId>,
    buttons: Vec<WidgetId>,
    /// Why the name typed wasn't taken (D-738), shown in the status.
    name_error: Option<String>,
}

fn row(gap: f32) -> Style {
    Style {
        flex_direction: FlexDirection::Row,
        align_items: AlignItems::CENTER,
        gap: Size {
            width: LengthPercentage::length(gap),
            height: LengthPercentage::length(0.0),
        },
        ..Default::default()
    }
}

fn column(gap: f32) -> Style {
    Style {
        flex_direction: FlexDirection::Column,
        gap: Size {
            width: LengthPercentage::length(0.0),
            height: LengthPercentage::length(gap),
        },
        ..Default::default()
    }
}

/// A tree of `files` (paths from `root`), folders first, each level by
/// name, as the Project view's; nothing read from the disk.
pub fn files_tree(root: &Path, files: &[String]) -> FileTree {
    let name = root.file_name().map_or_else(
        || root.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    );
    let mut t = FileTree {
        root: root.to_path_buf(),
        nodes: vec![Node {
            name: name.into(),
            parent: 0,
            children: Vec::new(),
            is_dir: true,
            depth: 0,
            kind: None,
            unloaded: false,
            member: None,
            nested: false,
        }],
        mounts: Vec::new(),
    };
    for f in files {
        let mut at = 0u32;
        let parts: Vec<&str> = f.split('/').collect();
        for (i, part) in parts.iter().enumerate() {
            let is_dir = i + 1 < parts.len();
            let found = t.nodes[at as usize].children.iter().copied().find(|&c| {
                &*t.nodes[c as usize].name == *part && t.nodes[c as usize].is_dir == is_dir
            });
            at = match found {
                Some(c) => c,
                None => {
                    let id = t.nodes.len() as u32;
                    let depth = t.nodes[at as usize].depth + 1;
                    t.nodes.push(Node {
                        name: (*part).into(),
                        parent: at,
                        children: Vec::new(),
                        is_dir,
                        depth,
                        kind: None,
                        unloaded: false,
                        member: None,
                        nested: false,
                    });
                    t.nodes[at as usize].children.push(id);
                    id
                }
            };
        }
    }
    // Folders first, then by name (as a scan sorts).
    let keys: Vec<(bool, String)> = t
        .nodes
        .iter()
        .map(|n| (!n.is_dir, n.name.to_lowercase()))
        .collect();
    for n in &mut t.nodes {
        n.children
            .sort_by(|a, b| keys[*a as usize].cmp(&keys[*b as usize]));
    }
    t
}

impl Page {
    /// The page for `path` ([`SCOPES_PAGE`] or [`FILE_COLORS_PAGE`]) in
    /// `parent`, editing `working`.
    #[allow(clippy::too_many_arguments)]
    pub fn build(
        tree: &mut WidgetTree,
        parent: WidgetId,
        path: &str,
        working: Rc<RefCell<Scopes>>,
        facts: Arc<Facts>,
        files: Vec<String>,
        root: PathBuf,
        draft: Option<Rc<RefCell<Settings>>>,
    ) -> Self {
        let kind = if path == FILE_COLORS_PAGE {
            Kind::Colors
        } else {
            debug_assert_eq!(path, SCOPES_PAGE);
            Kind::Scopes
        };
        let reqs: Rc<RefCell<Vec<Req>>> = Rc::default();
        let push = |r: &Rc<RefCell<Vec<Req>>>| {
            let r = r.clone();
            move |q: Req| r.borrow_mut().push(q)
        };
        if kind == Kind::Colors {
            // The page's settings, on the draft (applied with the rest).
            for (key, title) in [
                ("file_colors.enabled", "Enable file colors"),
                ("file_colors.tabs", "Use in editor tabs"),
                ("file_colors.project_view", "Use in project view"),
            ] {
                let on = draft.as_ref().is_none_or(|d| d.borrow().bool(key));
                let p = push(&reqs);
                tree.add_child(
                    parent,
                    Toggle::new(title, on).on_change(move |_, v| p(Req::Setting(key, v))),
                );
            }
        }
        let top = tree.add_child(parent, Panel::new(row(8.0)));
        let mut buttons = Vec::new();
        let actions: &[(&str, Req)] = match kind {
            Kind::Scopes => &[
                ("Add", Req::Add),
                ("Copy", Req::Copy),
                ("Remove", Req::Remove),
            ],
            Kind::Colors => &[
                ("Add", Req::Add),
                ("Remove", Req::Remove),
                ("Move Up", Req::Up),
                ("Move Down", Req::Down),
            ],
        };
        for (title, req) in actions {
            let p = push(&reqs);
            let req = req.clone();
            buttons
                .push(tree.add_child(top, Button::new(*title).on_click(move |_| p(req.clone()))));
        }
        let body = tree.add_child(
            parent,
            Panel::new(Style {
                size: Size {
                    width: Dimension::percent(1.0),
                    height: Dimension::length(BODY_H),
                },
                flex_shrink: 0.0,
                // The list and the form as tall as the body.
                align_items: AlignItems::STRETCH,
                ..row(12.0)
            }),
        );
        let list_box = tree.add_child(
            body,
            Panel::new(Style {
                size: Size {
                    width: Dimension::length(240.0),
                    height: Dimension::percent(1.0),
                },
                flex_shrink: 0.0,
                ..Default::default()
            }),
        );
        let w = working.clone();
        let p = push(&reqs);
        let list = tree.add_child(
            list_box,
            ListView::new(0, move |i| {
                let s = w.borrow();
                match kind {
                    Kind::Scopes => s.scopes.get(i).map_or_else(String::new, |d| {
                        if d.shared {
                            format!("{}  (shared)", d.name)
                        } else {
                            d.name.clone()
                        }
                    }),
                    Kind::Colors => s.colors.get(i).map_or_else(String::new, |c| {
                        let shared = if c.shared { "  (shared)" } else { "" };
                        format!("{} — {}{shared}", c.scope, c.color)
                    }),
                }
            })
            .labeled(if kind == Kind::Scopes {
                "Scopes"
            } else {
                "File colors"
            })
            .on_select(move |_, i| p(Req::Select(i))),
        );
        let form = tree.add_child(
            body,
            Panel::new(Style {
                flex_grow: 1.0,
                min_size: Size {
                    width: LengthPercentageAuto::length(0.0),
                    height: LengthPercentageAuto::length(0.0),
                },
                ..column(8.0)
            }),
        );
        let mut page = Self {
            kind,
            working,
            reqs,
            list,
            form,
            selected: None,
            facts,
            files,
            root,
            draft,
            status: None,
            pattern: None,
            files_tree: None,
            buttons,
            name_error: None,
        };
        let n = page.count();
        page.selected = (n > 0).then_some(0);
        page.refresh_list(tree);
        page.build_form(tree);
        page
    }

    fn count(&self) -> usize {
        let w = self.working.borrow();
        match self.kind {
            Kind::Scopes => w.scopes.len(),
            Kind::Colors => w.colors.len(),
        }
    }

    fn push_fn(&self) -> impl Fn(Req) + Clone + 'static {
        let r = self.reqs.clone();
        move |q: Req| r.borrow_mut().push(q)
    }

    fn refresh_list(&mut self, tree: &mut WidgetTree) {
        let n = self.count();
        if let Some(l) = tree.get_mut::<ListView>(self.list) {
            l.set_rows(n);
            l.refresh();
            l.selected = self.selected;
        }
        let f = tree.frame(self.list);
        tree.invalidate(f);
        let some = self.selected.is_some();
        for (i, b) in self.buttons.iter().enumerate() {
            if i > 0
                && let Some(b) = tree.get_mut::<Button>(*b)
            {
                b.set_enabled(some);
            }
        }
    }

    /// The selected item's form, built again.
    fn build_form(&mut self, tree: &mut WidgetTree) {
        for c in tree.children(self.form).to_vec() {
            tree.remove(c);
        }
        self.status = None;
        self.pattern = None;
        self.files_tree = None;
        self.name_error = None;
        let Some(i) = self.selected else {
            let text = match self.kind {
                Kind::Scopes => {
                    "No scopes. Add one: a name and a pattern such as file:src//*&&!file:*.md"
                }
                Kind::Colors => "No file colors. Add one: a scope and its color.",
            };
            tree.add_child(self.form, Label::new(text).color(theme::UI_TEXT_SECONDARY));
            return;
        };
        let push = self.push_fn();
        match self.kind {
            Kind::Scopes => {
                let Some(d) = self.working.borrow().scopes.get(i).cloned() else {
                    return;
                };
                let name_row = tree.add_child(self.form, Panel::new(row(8.0)));
                tree.add_child(name_row, Label::new("Name:"));
                let p = push.clone();
                let mut name =
                    TextField::new("Name").on_change(move |_, t| p(Req::Name(t.to_string())));
                name.set_text(d.name.clone());
                tree.add_child(name_row, name.width(260.0));
                let p = push.clone();
                tree.add_child(
                    self.form,
                    Toggle::new("Share through the project (.oxide/scopes.toml)", d.shared)
                        .on_change(move |_, v| p(Req::Shared(v))),
                );
                let pat_row = tree.add_child(self.form, Panel::new(row(8.0)));
                tree.add_child(pat_row, Label::new("Pattern:"));
                let p = push.clone();
                let mut pattern = TextField::new("file:src//*&&!file:*.md")
                    .on_change(move |_, t| p(Req::Pattern(t.to_string())));
                pattern.set_text(d.pattern.clone());
                self.pattern = Some(tree.add_child(pat_row, pattern.width(420.0)));
                self.status = Some(tree.add_child(self.form, Label::new("")));
                let actions = tree.add_child(self.form, Panel::new(row(8.0)));
                for (title, req) in [
                    ("Include", Req::Include(true, false)),
                    ("Include Recursively", Req::Include(true, true)),
                    ("Exclude", Req::Include(false, false)),
                    ("Exclude Recursively", Req::Include(false, true)),
                ] {
                    let p = push.clone();
                    tree.add_child(
                        actions,
                        Button::new(title).on_click(move |_| p(req.clone())),
                    );
                }
                let host = tree.add_child(
                    self.form,
                    Panel::new(Style {
                        flex_grow: 1.0,
                        min_size: Size {
                            width: LengthPercentageAuto::length(0.0),
                            height: LengthPercentageAuto::length(0.0),
                        },
                        ..column(0.0)
                    }),
                );
                let mut view = TreeView::new(files_tree(&self.root, &self.files));
                view.set_hide_root(false);
                self.files_tree = Some(tree.add_child(host, view));
                self.show_matches(tree);
            }
            Kind::Colors => {
                let Some(c) = self.working.borrow().colors.get(i).cloned() else {
                    return;
                };
                let names = self.working.borrow().names();
                let at = names.iter().position(|n| *n == c.scope).unwrap_or(0);
                let r = tree.add_child(self.form, Panel::new(row(8.0)));
                tree.add_child(r, Label::new("Scope:"));
                let p = push.clone();
                tree.add_child(
                    r,
                    PopUpButton::new(names, at).on_change(move |_, i| p(Req::ColorScope(i))),
                );
                let r = tree.add_child(self.form, Panel::new(row(8.0)));
                tree.add_child(r, Label::new("Color:"));
                let at = COLORS
                    .iter()
                    .position(|(n, _)| n.eq_ignore_ascii_case(&c.color))
                    .unwrap_or(0);
                let p = push.clone();
                tree.add_child(
                    r,
                    PopUpButton::new(COLORS.iter().map(|(n, _)| n.to_string()).collect(), at)
                        .on_change(move |_, i| p(Req::ColorName(i))),
                );
                let p = push.clone();
                tree.add_child(
                    self.form,
                    Toggle::new("Share through the project (.oxide/scopes.toml)", c.shared)
                        .on_change(move |_, v| p(Req::Shared(v))),
                );
                tree.add_child(
                    self.form,
                    Label::new("A file takes the colour of the first row whose scope holds it.")
                        .color(theme::UI_TEXT_SECONDARY),
                );
            }
        }
    }

    /// The selected scope's pattern checked: its file count or error,
    /// and its files coloured in the tree.
    fn show_matches(&mut self, tree: &mut WidgetTree) {
        let Some(i) = self.selected else { return };
        let Some(d) = self.working.borrow().scopes.get(i).cloned() else {
            return;
        };
        // Its own name refers to the pattern as it is now; references
        // round to itself are an error (D-738).
        let mut facts = (*self.facts).clone();
        facts.named = scopes::parse_all(&self.working.borrow().scopes);
        let cycle = facts.named.error(&d.name).cloned();
        let facts = Arc::new(facts);
        let checked = Matcher::pattern(&d.pattern, facts.clone()).and_then(|m| match cycle {
            Some(e) => Err(e),
            None => Ok(Matcher::named(&d.name, facts).unwrap_or(m)),
        });
        let (text, color, matcher) = match checked {
            _ if self.name_error.is_some() => (
                self.name_error.clone().unwrap_or_default(),
                theme::ERROR_TEXT,
                None,
            ),
            Ok(m) => {
                let n = self.files.iter().filter(|f| m.matches(f)).count();
                let text = format!("{n} file{} in the scope", if n == 1 { "" } else { "s" });
                (text, theme::UI_TEXT_SECONDARY, Some(m))
            }
            Err(e) if d.pattern.trim().is_empty() => {
                let _ = e;
                (
                    "Type a pattern, or Include files from the tree".to_string(),
                    theme::UI_TEXT_SECONDARY,
                    None,
                )
            }
            Err(e) => (
                format!("{} (at {})", e.message, e.at + 1),
                theme::ERROR_TEXT,
                None,
            ),
        };
        if let Some(s) = self.status
            && let Some(l) = tree.get_mut::<Label>(s)
        {
            l.set_text(text);
            l.set_color(color);
        }
        if let Some(t) = self.files_tree
            && let Some(v) = tree.get_mut_quiet::<TreeView>(t)
        {
            v.set_tints(matcher.map(|m| {
                let f: oxide_ui::tree::TintFor = Rc::new(move |rel: &str, is_dir: bool| {
                    (!is_dir && m.matches(rel)).then(|| theme::FILE_COLOR_GREEN.get())
                });
                f
            }));
            let f = tree.frame(t);
            tree.invalidate(f);
        }
    }

    /// A name not taken by another scope, which `$` can refer to
    /// (D-738): `Scope`, `Scope2`…
    fn free_name(&self, base: &str) -> String {
        let base = scopes::referable_name(base);
        let w = self.working.borrow();
        let taken =
            |n: &str| w.scopes.iter().any(|s| s.name == n) || scopes::PREDEFINED.contains(&n);
        if !taken(&base) {
            return base;
        }
        (2..)
            .map(|i| format!("{base}{i}"))
            .find(|n| !taken(n))
            .unwrap_or_default()
    }

    /// Why scope `i` can't be called `name`, if it can't: empty, a
    /// predefined scope's or another scope's name, or one other scopes'
    /// `$` references couldn't follow.
    fn name_problem(&self, i: usize, name: &str) -> Option<String> {
        let w = self.working.borrow();
        if name.is_empty() {
            return Some("A scope needs a name".into());
        }
        if scopes::PREDEFINED.contains(&name) {
            return Some(format!("'{name}' is a predefined scope"));
        }
        if w.scopes
            .iter()
            .enumerate()
            .any(|(k, s)| k != i && s.name == name)
        {
            return Some(format!("A scope named '{name}' already exists"));
        }
        let old = &w.scopes[i].name;
        let referred = w
            .scopes
            .iter()
            .enumerate()
            .any(|(k, s)| k != i && !rename_refs(&s.pattern, old, old).1);
        if referred && !scopes::referable(name) {
            return Some(format!(
                "Other scopes refer to ${old}, and $ can't refer to a name with spaces or operators"
            ));
        }
        None
    }

    /// Each frame: the page's requests done.
    pub fn sync(&mut self, tree: &mut WidgetTree) {
        let reqs: Vec<Req> = self.reqs.borrow_mut().drain(..).collect();
        for r in reqs {
            self.handle(tree, r);
        }
    }

    pub(crate) fn handle(&mut self, tree: &mut WidgetTree, r: Req) {
        let kind = self.kind;
        match r {
            Req::Select(i) => {
                if self.selected != Some(i) {
                    self.selected = Some(i);
                    self.build_form(tree);
                }
                self.refresh_list(tree);
            }
            Req::Add => {
                match kind {
                    Kind::Scopes => {
                        let name = self.free_name("Scope");
                        self.working.borrow_mut().scopes.push(ScopeDef {
                            name,
                            pattern: String::new(),
                            shared: false,
                        });
                    }
                    Kind::Colors => {
                        let scope = self
                            .working
                            .borrow()
                            .scopes
                            .first()
                            .map_or(scopes::PROJECT_FILES.to_string(), |s| s.name.clone());
                        self.working.borrow_mut().colors.push(FileColor {
                            scope,
                            color: COLORS[0].0.to_string(),
                            shared: false,
                        });
                    }
                }
                self.selected = Some(self.count() - 1);
                self.refresh_list(tree);
                self.build_form(tree);
            }
            Req::Copy => {
                let Some(i) = self.selected else { return };
                let Some(mut d) = self.working.borrow().scopes.get(i).cloned() else {
                    return;
                };
                d.name = self.free_name(&format!("{}Copy", d.name));
                self.working.borrow_mut().scopes.push(d);
                self.selected = Some(self.count() - 1);
                self.refresh_list(tree);
                self.build_form(tree);
            }
            Req::Remove => {
                let Some(i) = self.selected else { return };
                {
                    let mut w = self.working.borrow_mut();
                    match kind {
                        Kind::Scopes => {
                            w.scopes.remove(i);
                        }
                        Kind::Colors => {
                            w.colors.remove(i);
                        }
                    }
                }
                let n = self.count();
                self.selected = (n > 0).then(|| i.min(n - 1));
                self.refresh_list(tree);
                self.build_form(tree);
            }
            Req::Up | Req::Down => {
                let Some(i) = self.selected else { return };
                let j = if r == Req::Up {
                    i.checked_sub(1)
                } else {
                    (i + 1 < self.count()).then_some(i + 1)
                };
                let Some(j) = j else { return };
                self.working.borrow_mut().colors.swap(i, j);
                self.selected = Some(j);
                self.refresh_list(tree);
            }
            Req::Name(n) => {
                let Some(i) = self.selected else { return };
                let n = n.trim().to_string();
                // A name that can't be taken is shown as an error, the
                // scope keeping its name (D-738).
                self.name_error = self.name_problem(i, &n);
                if self.name_error.is_none() {
                    let mut w = self.working.borrow_mut();
                    let old = w.scopes[i].name.clone();
                    // Its colours, and other scopes' `$` references,
                    // follow the new name.
                    for c in w.colors.iter_mut().filter(|c| c.scope == old) {
                        c.scope = n.clone();
                    }
                    for (k, s) in w.scopes.iter_mut().enumerate() {
                        if k != i {
                            s.pattern = rename_refs(&s.pattern, &old, &n).0;
                        }
                    }
                    w.scopes[i].name = n;
                }
                self.refresh_list(tree);
                self.show_matches(tree);
            }
            Req::Pattern(p) => {
                let Some(i) = self.selected else { return };
                self.working.borrow_mut().scopes[i].pattern = p;
                self.show_matches(tree);
            }
            Req::Shared(on) => {
                let Some(i) = self.selected else { return };
                match kind {
                    Kind::Scopes => self.working.borrow_mut().scopes[i].shared = on,
                    Kind::Colors => self.working.borrow_mut().colors[i].shared = on,
                }
                self.refresh_list(tree);
            }
            Req::Include(include, recursive) => {
                let (Some(i), Some(t)) = (self.selected, self.files_tree) else {
                    return;
                };
                let Some((rel, is_dir)) = tree.get_mut_quiet::<TreeView>(t).map(|v| {
                    let n = v.selected_node();
                    (v.tree.path(n), v.tree.nodes[n as usize].is_dir)
                }) else {
                    return;
                };
                let part = if rel.is_empty() {
                    // The project itself.
                    if recursive {
                        "file:*/".to_string()
                    } else {
                        "file:*".to_string()
                    }
                } else {
                    scopes::pattern_for(&rel, is_dir, recursive)
                };
                let now = self.working.borrow().scopes[i].pattern.clone();
                let new = scopes::combine(&now, &part, include);
                self.working.borrow_mut().scopes[i].pattern = new.clone();
                if let Some(f) = self.pattern
                    && let Some(field) = tree.get_mut::<TextField>(f)
                {
                    field.set_text(new);
                }
                self.show_matches(tree);
            }
            Req::ColorScope(k) => {
                let Some(i) = self.selected else { return };
                let names = self.working.borrow().names();
                if let Some(n) = names.get(k) {
                    self.working.borrow_mut().colors[i].scope = n.clone();
                }
                self.refresh_list(tree);
            }
            Req::ColorName(k) => {
                let Some(i) = self.selected else { return };
                if let Some((n, _)) = COLORS.get(k) {
                    self.working.borrow_mut().colors[i].color = n.to_string();
                }
                self.refresh_list(tree);
            }
            Req::Setting(key, on) => {
                if let Some(d) = &self.draft {
                    d.borrow_mut()
                        .set(key, Some(Value::Bool(on)), crate::settings::Scope::Global);
                }
            }
        }
    }

    /// Ask as the page's controls would (tests).
    #[cfg(test)]
    pub(crate) fn ask_for_tests(&mut self, tree: &mut WidgetTree, r: Req) {
        self.handle(tree, r);
    }

    /// The scope form's status line (tests).
    #[cfg(test)]
    pub(crate) fn status_for_tests(&self, tree: &mut WidgetTree) -> String {
        self.status
            .and_then(|s| tree.get_mut_quiet::<Label>(s).map(|l| l.text().to_string()))
            .unwrap_or_default()
    }

    /// Select a row of the page's tree by path (tests).
    #[cfg(test)]
    pub(crate) fn select_file_for_tests(&mut self, tree: &mut WidgetTree, rel: &str) {
        if let Some(t) = self.files_tree
            && let Some(v) = tree.get_mut_quiet::<TreeView>(t)
            && let Some(n) = v.tree.find(&v.tree.root.join(rel))
        {
            v.select_node(n);
        }
    }
}

/// `pattern` with its `$old` references made `$new`, and whether it
/// had none.
fn rename_refs(pattern: &str, old: &str, new: &str) -> (String, bool) {
    let target = format!("${old}");
    let mut out = String::new();
    let mut rest = pattern;
    let mut none = true;
    while let Some(at) = rest.find(&target) {
        let after = &rest[at + target.len()..];
        // The whole name, not the start of a longer one.
        let whole = after
            .chars()
            .next()
            .is_none_or(|c| !scopes::referable(&c.to_string()));
        out.push_str(&rest[..at]);
        if whole {
            out.push('$');
            out.push_str(new);
            none = false;
        } else {
            out.push_str(&target);
        }
        rest = after;
    }
    out.push_str(rest);
    (out, none)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renaming_follows_references() {
        assert_eq!(
            rename_refs("$Old||$Older&&!($Old)", "Old", "New"),
            ("$New||$Older&&!($New)".to_string(), false)
        );
        assert!(rename_refs("file:*", "Old", "New").1);
    }

    #[test]
    fn a_tree_from_paths_puts_folders_first() {
        let t = files_tree(
            Path::new("/p"),
            &[
                "b.txt".into(),
                "src/main.rs".into(),
                "src/a/x.rs".into(),
                "a.txt".into(),
            ],
        );
        let names = |id: u32| -> Vec<String> {
            t.nodes[id as usize]
                .children
                .iter()
                .map(|&c| t.nodes[c as usize].name.to_string())
                .collect()
        };
        assert_eq!(names(0), ["src", "a.txt", "b.txt"]);
        let src = t.find(Path::new("/p/src")).unwrap();
        assert_eq!(names(src), ["a", "main.rs"]);
        assert_eq!(
            t.path(t.find(Path::new("/p/src/a/x.rs")).unwrap()),
            "src/a/x.rs"
        );
    }
}
