//! Git ▸ Manage Remotes… (S15), IntelliJ's Git Remotes dialog: the
//! repository's remotes (name and URL), with Add (+), Remove (−) and Edit
//! above them; Add and Edit open Define Remote (Name, URL), which the
//! repository checks (the URL tried) before saving, and
//! opens again with the error if it fails. Remove asks first.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use oxide_ui::icons;
use oxide_ui::kit::taffy::{Dimension, LengthPercentageAuto, Rect, Size, Style};
use oxide_ui::kit::widgets::{
    CardRow, Dialog, DialogHeader, IconBar, Lead, ListView, Panel, Tag, TextField,
};
use oxide_ui::kit::{WidgetId, WidgetTree};
use oxide_ui::theme;
use oxide_vcs::RemoteAddress as Remote;

use crate::mcp_pages::column;
use crate::vcs_cards;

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

/// The server an address is at: "github.com", of `https://github.com/a/b`
/// and `git@github.com:a/b`. None for a folder's.
fn host(url: &str) -> Option<&str> {
    let (scheme, rest) = match url.split_once("://") {
        Some((scheme, rest)) => (scheme, rest),
        // A Windows folder has a colon after its one letter.
        None => ("", url.split_once(':').filter(|(at, _)| at.len() > 1)?.0),
    };
    let at = rest.split('/').next()?;
    let at = at.rsplit('@').next()?;
    let at = at.split(':').next()?;
    (scheme != "file" && !at.is_empty() && !rest.starts_with('/')).then_some(at)
}

fn card(r: &Remote, at: usize) -> CardRow {
    let letter = r.name.chars().next().unwrap_or('?');
    let letter = letter.to_uppercase().next().unwrap_or(letter);
    let color = theme::GRAPH[at % theme::GRAPH.len()];
    let tag = host(&r.url).map(|host| Tag::new(host, theme::UI_TEXT_SECONDARY));
    CardRow {
        lead: Lead::Tile(letter, color.into()),
        title: r.name.clone(),
        tags: tag.into_iter().collect(),
        detail: r.url.clone(),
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
        let content = move |tree: &mut WidgetTree, body: WidgetId| {
            let size = (Dimension::length(560.0), Dimension::length(230.0));
            let frame = tree.add_child(body, vcs_cards::frame(size.0, size.1));
            let s0 = sh.clone();
            let bar = IconBar::new(vec![
                (icons::general_add().clone(), "Add".into()),
                (icons::general_remove().clone(), "Remove".into()),
                (icons::edit().clone(), "Edit".into()),
            ]);
            tree.add_child(
                frame,
                bar.on_click(move |_, i| s0.borrow_mut().pressed = Some(i)),
            );
            let line = Panel::new(Style {
                flex_shrink: 0.0,
                size: Size {
                    width: Dimension::percent(1.0),
                    height: Dimension::length(1.0),
                },
                margin: Rect {
                    left: LengthPercentageAuto::length(0.0),
                    right: LengthPercentageAuto::length(0.0),
                    top: LengthPercentageAuto::length(3.0),
                    bottom: LengthPercentageAuto::length(4.0),
                },
                ..Default::default()
            });
            tree.add_child(frame, line.background(theme::BORDER));
            let (s1, s2, s3) = (sh.clone(), sh.clone(), sh.clone());
            let n = sh.borrow().remotes.len();
            let of = move |i: usize| {
                let s = s1.borrow();
                s.remotes.get(i).map(|r| card(r, i)).unwrap_or_default()
            };
            let mut view = ListView::cards(n, of)
                .labeled("Remotes")
                .empty_text("No remotes yet")
                .on_select(move |_, i| s2.borrow_mut().selected = Some(i))
                .on_activate(move |_, i| {
                    let mut s = s3.borrow_mut();
                    s.selected = Some(i);
                    s.pressed = Some(2);
                });
            view.selected = (n > 0).then_some(0);
            let id = tree.add_child(frame, view);
            tree.set_focus(Some(id));
            l.set(Some(id));
        };
        let title = format!("{system} Remotes");
        let header = DialogHeader {
            icon: icons::vcs_fetch(),
            color: theme::GRAPH_4.into(),
            title: &title,
            about: "Where this repository is pushed to and pulled from.",
        };
        let (overlay, choice) =
            Dialog::show_headed(tree, header, Box::new(content), &["Done"], 0, 0);
        if let Some(id) = list.get() {
            Dialog::set_stops(tree, overlay, vec![id]);
        }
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
        let fields: Rc<Cell<Vec<WidgetId>>> = Rc::default();
        let stops = fields.clone();
        let content = move |tree: &mut WidgetTree, body: WidgetId| {
            let all = tree.add_child(body, Panel::new(column(14.0)));
            let mut field = |label: &str, hint: &str, text: &str, into: Rc<RefCell<String>>| {
                let both = tree.add_child(all, Panel::new(column(6.0)));
                vcs_cards::caption(tree, both, label);
                let field = TextField::new(hint).width(440.0);
                let mut field = field.on_change(move |_, t| *into.borrow_mut() = t.to_string());
                field.set_text(text);
                tree.add_child(both, field)
            };
            let name_field = field("Name", "origin", &name0, n2);
            let url_field = field("URL", "https://example.com/team/project", &url0, u2);
            if let Some(e) = &err {
                vcs_cards::error(tree, all, e);
            }
            stops.set(vec![name_field, url_field]);
            tree.set_focus(Some(match name0.is_empty() {
                true => name_field,
                false => url_field,
            }));
        };
        let (icon, title, ok) = match old {
            Some(_) => (icons::edit(), "Edit Remote", "Save"),
            None => (icons::general_add(), "Define Remote", "Add"),
        };
        let header = DialogHeader {
            icon,
            color: theme::GRAPH_4.into(),
            title,
            about: "The URL is tried before it's saved.",
        };
        let buttons = [ok, "Cancel"];
        let (overlay, choice) =
            Dialog::show_headed(tree, header, Box::new(content), &buttons, 0, 1);
        Dialog::set_stops(tree, overlay, fields.take());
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_server_of_an_address() {
        for (url, at) in [
            ("https://github.com/a/b.git", Some("github.com")),
            ("https://me:key@example.com:8443/a", Some("example.com")),
            ("git@github.com:a/b.git", Some("github.com")),
            ("ssh://git@host/a", Some("host")),
            ("/srv/a", None),
            ("../a", None),
            ("C:\\a", None),
            ("file:///srv/a", None),
        ] {
            assert_eq!(host(url), at, "{url}");
        }
    }
}
