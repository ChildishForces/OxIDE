//! Settings ▸ Components (D-570): the tools the languages can install,
//! grouped by language. Each card says what the tool is for, where it
//! comes from, and whether it's installed (by OxIDE, at which version, or
//! found elsewhere), with Install, Update (when its project has published
//! a newer release, or a package manager's command to run again) and
//! Remove (OxIDE's own copy). Installing runs on a worker; the card shows
//! its progress or why it failed.

use std::cell::RefCell;
use std::rc::Rc;

use oxide_ui::kit::taffy::{
    AlignItems, Dimension, FlexDirection, LengthPercentage, LengthPercentageAuto, Rect, Size, Style,
};
use oxide_ui::kit::widgets::{Button, Label, Panel};
use oxide_ui::kit::{WidgetId, WidgetTree};
use oxide_ui::theme;

use crate::components::{self, Component, Job, Jobs};

#[derive(Clone, Debug, PartialEq)]
enum Req {
    Install(&'static str),
    Remove(&'static str),
    Open(&'static str),
}

/// What the page asks of the workbench.
#[derive(Clone, Debug, PartialEq)]
pub enum PageOutcome {
    /// This program was installed: start its servers that weren't found.
    Installed(&'static str),
}

/// What a card shows of its component: compared each frame to decide on
/// a rebuild (no disk access: what's found is looked up when it's built).
type Shown = Vec<(Option<Job>, Option<Result<String, String>>)>;

pub struct ComponentsPage {
    parent: WidgetId,
    components: Vec<Component>,
    reqs: Rc<RefCell<Vec<Req>>>,
    shown: Shown,
    status: Option<(String, bool)>,
}

fn px(v: f32) -> LengthPercentage {
    LengthPercentage::length(v)
}

fn column(gap: f32) -> Style {
    Style {
        flex_direction: FlexDirection::Column,
        gap: Size {
            width: px(0.0),
            height: px(gap),
        },
        ..Default::default()
    }
}

fn row(gap: f32) -> Style {
    Style {
        flex_direction: FlexDirection::Row,
        align_items: AlignItems::CENTER,
        gap: Size {
            width: px(gap),
            height: px(0.0),
        },
        ..Default::default()
    }
}

/// A component's state, in words, and whether it's an error.
fn state_line(
    c: &Component,
    found: Option<&std::path::Path>,
    ours: Option<&components::Installed>,
    job: Option<&Job>,
    latest: Option<&Result<String, String>>,
) -> (String, bool) {
    match job {
        Some(Job::Checking) => return ("Looking for the latest release…".into(), false),
        Some(Job::Downloading(Some(p))) => {
            return (format!("Downloading… {}%", (p * 100.0).round()), false);
        }
        Some(Job::Downloading(None)) => return ("Downloading…".into(), false),
        Some(Job::Running) => {
            return (
                format!("Running {}…", c.command_line().unwrap_or_default()),
                false,
            );
        }
        Some(Job::Failed(e)) => return (format!("Couldn't install it: {e}"), true),
        _ => {}
    }
    let mut s = match (ours, found) {
        (Some(i), _) => format!("Installed by OxIDE: {}", i.version),
        (None, Some(p)) => format!("Found at {}", crate::welcome::recent::tilde(p)),
        (None, None) => "Not installed".into(),
    };
    if let (Some(i), Some(Ok(v))) = (ours, latest)
        && *v != i.version
    {
        s.push_str(&format!(" · {v} is available"));
    }
    (s, false)
}

/// Where it comes from, in words.
fn source_line(c: &Component) -> String {
    match &c.source {
        components::Source::GitHub { repo, .. } => {
            format!(
                "From github.com/{repo}'s latest release, checked against its published SHA-256"
            )
        }
        components::Source::HashiCorp { product } => {
            format!("From releases.hashicorp.com/{product}, checked against its published SHA-256")
        }
        components::Source::Command { .. } => {
            format!("Installed with: {}", c.command_line().unwrap_or_default())
        }
    }
}

impl ComponentsPage {
    pub fn build(tree: &mut WidgetTree, parent: WidgetId, jobs: &Jobs) -> Self {
        let components = components::registered();
        let mut page = Self {
            parent,
            shown: Vec::new(),
            components,
            reqs: Rc::default(),
            status: None,
        };
        page.shown = page.snapshot(jobs);
        page.rebuild(tree, jobs);
        page
    }

    fn snapshot(&self, jobs: &Jobs) -> Shown {
        self.components
            .iter()
            .map(|c| (jobs.job(c.id), jobs.latest(c.id)))
            .collect()
    }

    fn rebuild(&mut self, tree: &mut WidgetTree, jobs: &Jobs) {
        for c in tree.children(self.parent).to_vec() {
            tree.remove(c);
        }
        let body = tree.add_child(
            self.parent,
            Panel::new(Style {
                padding: Rect {
                    left: px(0.0),
                    right: px(0.0),
                    top: px(4.0),
                    bottom: px(16.0),
                },
                ..column(10.0)
            }),
        );
        tree.add_child(
            body,
            Label::new(
                "Tools the languages use, such as language servers. OxIDE keeps what it downloads in its own folder and uses it first.",
            )
            .elide()
            .color(theme::UI_TEXT_SECONDARY),
        );
        if let Some((text, error)) = &self.status {
            tree.add_child(
                body,
                Label::new(text.clone()).elide().color(if *error {
                    theme::ERROR_TEXT
                } else {
                    theme::UI_TEXT_SECONDARY
                }),
            );
        }
        if self.components.is_empty() {
            tree.add_child(
                body,
                Label::new("No language offers a component.").color(theme::UI_TEXT_SECONDARY),
            );
        }
        let mut group = "";
        for c in self.components.clone() {
            if c.language != group {
                group = c.language;
                tree.add_child(
                    body,
                    Label::new(group).bold().color(theme::UI_TEXT_SECONDARY),
                );
            }
            self.card(tree, body, &c, jobs);
        }
    }

    fn card(&mut self, tree: &mut WidgetTree, body: WidgetId, c: &Component, jobs: &Jobs) {
        let ours = components::installed(c.id);
        let found = components::found(c);
        let job = jobs.job(c.id);
        let latest = jobs.latest(c.id);
        let busy = matches!(
            job,
            Some(Job::Checking | Job::Downloading(_) | Job::Running)
        );
        let card = tree.add_child(
            body,
            Panel::new(Style {
                padding: Rect {
                    left: px(12.0),
                    right: px(12.0),
                    top: px(10.0),
                    bottom: px(10.0),
                },
                margin: Rect {
                    left: LengthPercentageAuto::length(0.0),
                    right: LengthPercentageAuto::length(16.0),
                    top: LengthPercentageAuto::length(0.0),
                    bottom: LengthPercentageAuto::length(0.0),
                },
                ..column(4.0)
            })
            .background(theme::CARD)
            .rounded(8.0),
        );
        let head = tree.add_child(card, Panel::new(row(8.0)));
        tree.add_child(head, Label::new(c.name).bold());
        tree.add_child(
            head,
            Label::new(c.description)
                .size(12.0)
                .color(theme::UI_TEXT_SECONDARY),
        );
        tree.add_child(
            head,
            Panel::new(Style {
                flex_grow: 1.0,
                size: Size {
                    width: Dimension::auto(),
                    height: Dimension::length(1.0),
                },
                ..Default::default()
            }),
        );
        let r = self.reqs.clone();
        let home = c.home;
        tree.add_child(
            head,
            Button::new("Project Page").on_click(move |_| r.borrow_mut().push(Req::Open(home))),
        );
        let id = c.id;
        let update = match (&ours, &latest) {
            (Some(i), Some(Ok(v))) => *v != i.version,
            _ => false,
        };
        let action = if busy {
            None
        } else if ours.is_none() && found.is_none() {
            Some("Install")
        } else if update || (!c.downloads() && found.is_some()) {
            Some("Update")
        } else if ours.is_none() && c.downloads() {
            // Found elsewhere: OxIDE's own copy can still be had.
            Some("Install Here")
        } else {
            None
        };
        if let Some(title) = action {
            let r = self.reqs.clone();
            let mut b = Button::new(title).on_click(move |_| r.borrow_mut().push(Req::Install(id)));
            if title == "Install" || title == "Update" && c.downloads() {
                b = b.default_button();
            }
            tree.add_child(head, b);
        }
        if ours.is_some() && !busy {
            let r = self.reqs.clone();
            tree.add_child(
                head,
                Button::new("Remove").on_click(move |_| r.borrow_mut().push(Req::Remove(id))),
            );
        }
        let (state, error) = state_line(
            c,
            found.as_deref(),
            ours.as_ref(),
            job.as_ref(),
            latest.as_ref(),
        );
        tree.add_child(
            card,
            Label::new(state).elide().color(if error {
                theme::ERROR_TEXT
            } else {
                theme::UI_TEXT
            }),
        );
        tree.add_child(
            card,
            Label::new(source_line(c))
                .size(12.0)
                .elide()
                .color(theme::UI_TEXT_SECONDARY),
        );
    }

    /// Each frame while it shows: start what was asked; rebuild when a
    /// job or a latest version changed; what the workbench must do.
    pub fn sync(
        &mut self,
        tree: &mut WidgetTree,
        jobs: &mut Jobs,
        wake: impl Fn() + Send + Sync + Clone + 'static,
    ) -> Vec<PageOutcome> {
        jobs.check_latest(&self.components, wake.clone());
        let mut rebuild = false;
        let reqs: Vec<Req> = self.reqs.borrow_mut().drain(..).collect();
        for r in reqs {
            match r {
                Req::Install(id) => {
                    if let Some(c) = self.components.iter().find(|c| c.id == id) {
                        jobs.start(c, wake.clone());
                        self.status = None;
                    }
                }
                Req::Remove(id) => {
                    self.status = Some(match components::remove(id) {
                        Ok(()) => (format!("Removed OxIDE's copy of {id}."), false),
                        Err(e) => (format!("Couldn't remove {id}: {e}"), true),
                    });
                    jobs.forget(id);
                    rebuild = true;
                }
                Req::Open(url) => {
                    oxide_ui::open_url(url);
                }
            }
        }
        let now = self.snapshot(jobs);
        let mut out = Vec::new();
        if now != self.shown {
            for (c, ((was, _), (is, _))) in self.components.iter().zip(self.shown.iter().zip(&now))
            {
                if matches!(is, Some(Job::Done(_))) && !matches!(was, Some(Job::Done(_))) {
                    out.push(PageOutcome::Installed(c.command));
                }
            }
            self.shown = now;
            rebuild = true;
        }
        if rebuild {
            self.rebuild(tree, jobs);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tool(source: components::Source) -> Component {
        Component {
            id: "tool",
            name: "tool",
            description: "",
            language: "Test",
            command: "tool",
            source,
            home: "",
        }
    }

    #[test]
    fn says_where_it_is_and_whats_newer() {
        let c = tool(components::Source::GitHub {
            repo: "o/tool",
            assets: Vec::new(),
        });
        let ours = components::Installed {
            version: "1.0".into(),
            program: "/x/tool".into(),
        };
        let newer = Ok("1.1".to_string());
        assert_eq!(state_line(&c, None, None, None, None).0, "Not installed");
        assert_eq!(
            state_line(&c, None, Some(&ours), None, Some(&newer)).0,
            "Installed by OxIDE: 1.0 · 1.1 is available"
        );
        assert_eq!(
            state_line(&c, None, None, Some(&Job::Downloading(Some(0.5))), None).0,
            "Downloading… 50%"
        );
        let (e, error) = state_line(&c, None, None, Some(&Job::Failed("no".into())), None);
        assert!(error && e.contains("no"));
        let cmd = tool(components::Source::Command {
            program: "pm",
            args: vec!["install", "tool"],
        });
        assert_eq!(source_line(&cmd), "Installed with: pm install tool");
    }
}
