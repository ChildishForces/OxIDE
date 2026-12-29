//! Git ▸ Manage Remotes… (S15), IntelliJ's Git Remotes dialog: the
//! repository's remotes (name and URL), with Add (+), Remove (−) and Edit
//! above them; Add and Edit open Define Remote (Name, URL), which the
//! repository checks (the URL tried) before saving, and
//! opens again with the error if it fails. Remove asks first.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use oxide_ui::kit::taffy::{Dimension, Style};
use oxide_ui::kit::widgets::{Dialog, IconBar, Label, ListView, Panel, StyledRow, TextField};
use oxide_ui::kit::{WidgetId, WidgetTree};
use oxide_vcs::RemoteAddress as Remote;

/// What the dialog asks of the workbench.
#[derive(Clone, Debug, PartialEq)]
pub enum RemotesAsk {
    Add {
        name: String,
        url: String,
    },
    Edit {
        old: Remote,
        name: String,
        url: String,
    },
    Remove(String),
    /// Closed (OK or Escape).
    Close,
}

#[derive(Default)]
struct Shared {
    remotes: Vec<Remote>,
    selected: Option<usize>,
    /// The toolbar's or a double-click's: 0 Add, 1 Remove, 2 Edit.
    pressed: Option<usize>,
}

/// Define Remote, open over the list: its overlay, answer and fields, and
/// the remote it edits (`None`: a new one).
struct Define {
    overlay: WidgetId,
    choice: Rc<Cell<Option<usize>>>,
    name: Rc<RefCell<String>>,
    url: Rc<RefCell<String>>,
    old: Option<Remote>,
}

/// Remove Remote's question: its overlay, answer and the remote.
type Confirm = (WidgetId, Rc<Cell<Option<usize>>>, String);

pub struct RemotesDialog {
    pub overlay: WidgetId,
    choice: Rc<Cell<Option<usize>>>,
    shared: Rc<RefCell<Shared>>,
    list: Rc<Cell<Option<WidgetId>>>,
    define: Option<Define>,
    confirm: Option<Confirm>,
    /// Define Remote's answer is being checked (the URL tried): the
    /// dialog waits for `checked`.
    checking: Option<(Option<Remote>, String, String)>,
}

fn row(r: &Remote) -> StyledRow {
    let text = format!("{}   {}", r.name, r.url);
    let at = r.name.len();
    StyledRow {
        spans: vec![(
            at..text.len(),
            oxide_ui::theme::UI_TEXT_SECONDARY.get().into(),
        )],
        text,
        ..Default::default()
    }
}

impl RemotesDialog {
    /// `system`'s name is the title's.
    pub fn show(tree: &mut WidgetTree, system: &str, remotes: Vec<Remote>) -> Self {
        let shared = Rc::new(RefCell::new(Shared {
            selected: (!remotes.is_empty()).then_some(0),
            remotes,
            ..Default::default()
        }));
        let list: Rc<Cell<Option<WidgetId>>> = Rc::default();
        let (sh, l) = (shared.clone(), list.clone());
        let (overlay, choice) = Dialog::show_with(
            tree,
            &format!("{system} Remotes"),
            &[],
            Some(Box::new(move |tree: &mut WidgetTree, body: WidgetId| {
                let frame = tree.add_child(
                    body,
                    Panel::new(Style {
                        flex_direction: oxide_ui::kit::taffy::FlexDirection::Column,
                        size: oxide_ui::kit::taffy::Size {
                            width: Dimension::length(560.0),
                            height: Dimension::length(220.0),
                        },
                        ..Default::default()
                    })
                    .focus_frame(),
                );
                let s0 = sh.clone();
                tree.add_child(
                    frame,
                    IconBar::new(vec![
                        (oxide_ui::icons::general_add().clone(), "Add".into()),
                        (oxide_ui::icons::general_remove().clone(), "Remove".into()),
                        (oxide_ui::icons::edit().clone(), "Edit".into()),
                    ])
                    .on_click(move |_, i| s0.borrow_mut().pressed = Some(i)),
                );
                let (s1, s2, s3) = (sh.clone(), sh.clone(), sh.clone());
                let n = sh.borrow().remotes.len();
                let id = tree.add_child(
                    frame,
                    ListView::styled(n, move |i| {
                        s1.borrow().remotes.get(i).map(row).unwrap_or_default()
                    })
                    .labeled("Remotes")
                    .on_select(move |_, i| s2.borrow_mut().selected = Some(i))
                    .on_activate(move |_, i| {
                        let mut s = s3.borrow_mut();
                        s.selected = Some(i);
                        s.pressed = Some(2);
                    }),
                );
                if let Some(v) = tree.get_mut::<ListView>(id) {
                    v.selected = (n > 0).then_some(0);
                }
                tree.set_focus(Some(id));
                l.set(Some(id));
            })),
            &["OK"],
            0,
            0,
        );
        Self {
            overlay,
            choice,
            shared,
            list,
            define: None,
            confirm: None,
            checking: None,
        }
    }

    /// The remotes again (after a change), the selection on `name` if
    /// given, else kept in range.
    pub fn set_remotes(&mut self, tree: &mut WidgetTree, remotes: Vec<Remote>, name: Option<&str>) {
        let (n, sel) = {
            let mut s = self.shared.borrow_mut();
            s.remotes = remotes;
            let n = s.remotes.len();
            s.selected = name
                .and_then(|nm| s.remotes.iter().position(|r| r.name == nm))
                .or_else(|| s.selected.map(|i| i.min(n.saturating_sub(1))))
                .filter(|_| n > 0);
            (n, s.selected)
        };
        if let Some(id) = self.list.get()
            && let Some(v) = tree.get_mut::<ListView>(id)
        {
            v.set_rows(n);
            v.selected = sel;
            v.refresh();
        }
    }

    /// Define Remote, for a new remote (`old` none) or to edit `old`;
    /// `error` (a failed check) under the fields.
    fn open_define(
        &mut self,
        tree: &mut WidgetTree,
        old: Option<Remote>,
        name: &str,
        url: &str,
        error: Option<&str>,
    ) {
        let (n, u) = (
            Rc::new(RefCell::new(name.to_string())),
            Rc::new(RefCell::new(url.to_string())),
        );
        let (n2, u2) = (n.clone(), u.clone());
        let (name0, url0, err) = (name.to_string(), url.to_string(), error.map(str::to_string));
        let content: oxide_ui::kit::widgets::DialogContent = Box::new(move |tree, body| {
            tree.add_child(body, Label::new("Name:"));
            let mut f = TextField::new("")
                .width(420.0)
                .on_change(move |_, t| *n2.borrow_mut() = t.to_string());
            f.set_text(&name0);
            let name_field = tree.add_child(body, f);
            tree.add_child(body, Label::new("URL:"));
            let mut f = TextField::new("")
                .width(420.0)
                .on_change(move |_, t| *u2.borrow_mut() = t.to_string());
            f.set_text(&url0);
            let url_field = tree.add_child(body, f);
            if let Some(e) = &err {
                tree.add_child(
                    body,
                    Label::new(e.clone())
                        .color(oxide_ui::theme::ERROR_TEXT)
                        .wrap(420.0),
                );
            }
            tree.set_focus(Some(if name0.is_empty() {
                name_field
            } else {
                url_field
            }));
        });
        let title = if old.is_some() {
            "Edit Remote"
        } else {
            "Define Remote"
        };
        let (overlay, choice) =
            Dialog::show_with(tree, title, &[], Some(content), &["OK", "Cancel"], 0, 1);
        self.define = Some(Define {
            overlay,
            choice,
            name: n,
            url: u,
            old,
        });
    }

    /// A change finished: on success the list again; a failed Define
    /// Remote opens again with the error, any other failure (Remove) is
    /// returned for the workbench to show.
    pub fn checked(
        &mut self,
        tree: &mut WidgetTree,
        result: Result<Vec<Remote>, String>,
    ) -> Option<String> {
        let Some((old, name, url)) = self.checking.take() else {
            return match result {
                Ok(r) => {
                    self.set_remotes(tree, r, None);
                    None
                }
                Err(e) => Some(format!("Could not remove the remote: {e}")),
            };
        };
        match result {
            Ok(remotes) => self.set_remotes(tree, remotes, Some(&name)),
            Err(e) => self.open_define(tree, old, &name, &url, Some(&e)),
        }
        None
    }

    /// Whether a change is being checked (tests).
    #[cfg(test)]
    pub fn is_checking(&self) -> bool {
        self.checking.is_some()
    }

    /// Each frame: what's asked of the workbench.
    pub fn sync(&mut self, tree: &mut WidgetTree) -> Vec<RemotesAsk> {
        let mut out = Vec::new();
        if let Some(d) = &self.define {
            let Some(c) = d.choice.take() else {
                return out;
            };
            let d = self.define.take().expect("open");
            tree.close_overlay(d.overlay);
            if c == 0 {
                let name = d.name.borrow().trim().to_string();
                let url = d.url.borrow().trim().to_string();
                if name.is_empty() || url.is_empty() {
                    let e = "Enter the remote's name and URL";
                    self.open_define(tree, d.old, &name, &url, Some(e));
                    return out;
                }
                if d.old
                    .as_ref()
                    .is_some_and(|o| o.name == name && o.url == url)
                {
                    return out;
                }
                self.checking = Some((d.old.clone(), name.clone(), url.clone()));
                out.push(match d.old {
                    Some(old) => RemotesAsk::Edit { old, name, url },
                    None => RemotesAsk::Add { name, url },
                });
            }
            return out;
        }
        if let Some((o, c, _)) = &self.confirm {
            if let Some(answer) = c.take() {
                tree.close_overlay(*o);
                if let Some((_, _, name)) = self.confirm.take()
                    && answer == 0
                {
                    out.push(RemotesAsk::Remove(name));
                }
            }
            return out;
        }
        if self.checking.is_some() {
            return out;
        }
        if self.choice.take().is_some() {
            tree.close_overlay(self.overlay);
            out.push(RemotesAsk::Close);
            return out;
        }
        let pressed = self.shared.borrow_mut().pressed.take();
        let selected = {
            let s = self.shared.borrow();
            s.selected.and_then(|i| s.remotes.get(i).cloned())
        };
        match (pressed, selected) {
            (Some(0), _) => {
                // The first remote is origin, as IntelliJ suggests.
                let name = if self.shared.borrow().remotes.is_empty() {
                    "origin"
                } else {
                    ""
                };
                self.open_define(tree, None, name, "", None);
            }
            (Some(1), Some(r)) => {
                let msg = format!("Remove remote '{}' ({})?", r.name, r.url);
                let (o, ch) =
                    Dialog::show(tree, "Remove Remote", &[&msg], &["Remove", "Cancel"], 0, 1);
                self.confirm = Some((o, ch, r.name));
            }
            (Some(2), Some(r)) => {
                let (n, u) = (r.name.clone(), r.url.clone());
                self.open_define(tree, Some(r), &n, &u, None);
            }
            _ => {}
        }
        out
    }

    /// Press the toolbar's button (tests): 0 Add, 1 Remove, 2 Edit.
    #[cfg(test)]
    pub fn press_for_tests(&self, button: usize) {
        self.shared.borrow_mut().pressed = Some(button);
    }

    /// Answer Define Remote (tests).
    #[cfg(test)]
    pub fn define_for_tests(&self, name: &str, url: &str) {
        if let Some(d) = &self.define {
            *d.name.borrow_mut() = name.to_string();
            *d.url.borrow_mut() = url.to_string();
            d.choice.set(Some(0));
        }
    }

    #[cfg(test)]
    pub fn confirm_for_tests(&self) {
        if let Some((_, c, _)) = &self.confirm {
            c.set(Some(0));
        }
    }

    #[cfg(test)]
    pub fn select_for_tests(&self, i: usize) {
        self.shared.borrow_mut().selected = Some(i);
    }

    #[cfg(test)]
    pub fn defining_for_tests(&self) -> bool {
        self.define.is_some()
    }

    #[cfg(test)]
    pub fn remotes_for_tests(&self) -> Vec<Remote> {
        self.shared.borrow().remotes.clone()
    }
}
