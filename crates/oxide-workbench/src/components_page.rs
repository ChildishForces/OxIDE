//! Settings ▸ Components (D-570, D-575): a card per language, its bundle:
//! the tools it uses (servers, debuggers) and what they need (a runtime,
//! a tool installer). A card says whether its bundle is ready or what's
//! missing, with Install All; Show Parts lists each part with what it is,
//! where it is (installed by OxIDE, at which version, or found elsewhere)
//! and where it comes from, with Install, Update or Install Here, Remove
//! (OxIDE's own copy) and its project's page. Installing runs on a
//! worker, what's required first; the buttons that started it spin
//! (D-573) and the part says how it's going or why it failed.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;

use oxide_ui::kit::taffy::{
    AlignItems, Dimension, FlexDirection, LengthPercentage, LengthPercentageAuto, Rect, Size, Style,
};
use oxide_ui::kit::widgets::{Button, ButtonSize, Hairline, Label, Panel};
use oxide_ui::kit::{WidgetId, WidgetTree};
use oxide_ui::theme;

use crate::components::{self, Component, Job, Jobs, Source};

#[derive(Clone, Debug, PartialEq)]
enum Req {
    Install(&'static str),
    InstallAll(&'static str),
    Remove(&'static str),
    Open(&'static str),
    Toggle(&'static str),
}

/// What the page asks of the workbench.
#[derive(Clone, Debug, PartialEq)]
pub enum PageOutcome {
    /// This program was installed: start its servers that weren't found.
    Installed(&'static str),
}

/// The jobs and latest versions shown, compared each frame to decide on
/// a look at the disk (no disk access otherwise).
type Shown = Vec<(Option<Job>, Option<Result<String, String>>)>;

/// What's on the disk of a part, looked up when the jobs change.
#[derive(Clone, Debug, PartialEq)]
struct Facts {
    found: Option<PathBuf>,
    ours: Option<components::Installed>,
    /// What it needs that's installed by hand and missing (Nix, for
    /// nil): it can't be installed until that is.
    blocked: Option<&'static str>,
}

/// A language's bundle.
struct Bundle {
    language: &'static str,
    parts: Vec<Component>,
}

/// The widgets a card updates in place.
#[derive(Default)]
struct CardIds {
    summary: Option<WidgetId>,
    all: Option<WidgetId>,
    /// Each part's action button and state line, by id.
    parts: HashMap<&'static str, (Option<WidgetId>, WidgetId)>,
}

pub struct ComponentsPage {
    parent: WidgetId,
    all: Vec<Component>,
    bundles: Vec<Bundle>,
    reqs: Rc<RefCell<Vec<Req>>>,
    shown: Shown,
    facts: HashMap<&'static str, Facts>,
    expanded: HashSet<&'static str>,
    /// What the cards were built with (which buttons, which expanded):
    /// a change rebuilds them; anything else updates them in place.
    structure: Vec<String>,
    cards: Vec<CardIds>,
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

fn spacer() -> Panel {
    Panel::new(Style {
        flex_grow: 1.0,
        size: Size {
            width: Dimension::auto(),
            height: Dimension::length(1.0),
        },
        ..Default::default()
    })
}

fn busy(job: Option<&Job>) -> bool {
    matches!(
        job,
        Some(Job::Waiting | Job::Checking | Job::Downloading(_) | Job::Running)
    )
}

/// Whether its command installs into OxIDE's folder (`{bin}`).
fn into_ours(c: &Component) -> bool {
    match &c.source {
        Source::Command { args, env, .. } => args
            .iter()
            .chain(env.iter().map(|(_, v)| v))
            .any(|a| a.contains("{bin}")),
        _ => false,
    }
}

/// A part's state, in words, and whether it's an error.
fn state_line(
    c: &Component,
    facts: &Facts,
    job: Option<&Job>,
    latest: Option<&Result<String, String>>,
) -> (String, bool) {
    match job {
        Some(Job::Waiting) => return ("Waiting for what it needs…".into(), false),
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
    let mut s = match (&facts.ours, &facts.found) {
        (Some(i), _) if i.version.is_empty() => "Installed by OxIDE".to_string(),
        (Some(i), _) => format!("Installed by OxIDE: {}", i.version),
        (None, Some(p)) => format!("Found at {}", crate::welcome::recent::tilde(p)),
        (None, None) if !c.installable() => "Not installed: install it from its page".into(),
        (None, None) if facts.blocked.is_some() => format!(
            "Not installed: it needs {} first",
            facts.blocked.unwrap_or_default()
        ),
        (None, None) => "Not installed".into(),
    };
    if let (Some(i), Some(Ok(v))) = (&facts.ours, latest)
        && !i.version.is_empty()
        && *v != i.version
    {
        s.push_str(&format!(" · {v} is available"));
    }
    (s, false)
}

/// Where it comes from, in words.
fn source_line(c: &Component) -> String {
    let needs = if c.requires.is_empty() {
        String::new()
    } else {
        let names: Vec<String> = c
            .requires
            .iter()
            .map(|r| components::by_id(r).map_or(r.to_string(), |rc| rc.name.to_string()))
            .collect();
        format!(" · Needs {}", names.join(", "))
    };
    let from = match &c.source {
        Source::GitHub { repo, .. } => {
            format!(
                "From github.com/{repo}'s latest release, checked against its published SHA-256"
            )
        }
        Source::HashiCorp { product } => {
            format!("From releases.hashicorp.com/{product}, checked against its published SHA-256")
        }
        Source::Latest { .. } => {
            let host = c.home.split("://").nth(1).unwrap_or(c.home);
            let host = host.split('/').next().unwrap_or(host);
            format!("From {host}'s latest release, checked against its published SHA-256")
        }
        Source::Command { .. } if into_ours(c) => format!(
            "Installed into OxIDE's folder with: {}",
            c.command_line().unwrap_or_default()
        ),
        Source::Command { .. } | Source::Package { .. } => match c.command_line() {
            Some(l) => format!("Installed with: {l}"),
            None => "There's no package for this system".into(),
        },
        Source::Manual { url } => format!("Installed by hand (it needs an administrator): {url}"),
    };
    from + &needs
}

/// A part's button, if any: its title and whether it's the default.
fn action(
    c: &Component,
    facts: &Facts,
    latest: Option<&Result<String, String>>,
) -> Option<&'static str> {
    let found = facts.found.is_some();
    if !c.installable() {
        return (!found).then_some("Get It…");
    }
    if !found {
        return facts.blocked.is_none().then_some("Install");
    }
    // A runtime or tool found elsewhere is used as it is: no copy of
    // OxIDE's is offered.
    let here = !matches!(c.kind, components::Kind::Runtime | components::Kind::Tool);
    match &c.source {
        _ if c.downloads() => match (&facts.ours, latest) {
            (Some(i), Some(Ok(v))) if *v != i.version => Some("Update"),
            (Some(_), _) => None,
            (None, _) => here.then_some("Install Here"),
        },
        Source::Command { .. } if into_ours(c) => match facts.ours {
            Some(_) => Some("Update"),
            None => here.then_some("Install Here"),
        },
        Source::Command { .. } => Some("Update"),
        _ => None,
    }
}

/// A bundle's summary: ready, or what's missing (or under way).
fn summary(
    parts: &[Component],
    facts: &HashMap<&'static str, Facts>,
    jobs: &Jobs,
) -> (String, bool) {
    if let Some(c) = parts.iter().find(|c| {
        matches!(
            jobs.job(c.id),
            Some(Job::Checking | Job::Downloading(_) | Job::Running)
        )
    }) {
        let pct = match jobs.job(c.id) {
            Some(Job::Downloading(Some(p))) => format!(" {}%", (p * 100.0).round()),
            _ => String::new(),
        };
        return (format!("Installing {}…{pct}", c.name), false);
    }
    if let Some(c) = parts
        .iter()
        .find(|c| matches!(jobs.job(c.id), Some(Job::Failed(_))))
    {
        return (format!("{} couldn't be installed", c.name), true);
    }
    let missing: Vec<&Component> = parts
        .iter()
        .filter(|c| facts.get(c.id).is_none_or(|f| f.found.is_none()))
        .collect();
    if missing.is_empty() {
        return ("Ready".into(), false);
    }
    let names: Vec<&str> = missing.iter().map(|c| c.name).collect();
    let mut s = format!("Missing {}", names.join(", "));
    if let Some(m) = missing.iter().find(|c| !c.installable()) {
        s.push_str(&format!(" · {} is installed by hand", m.name));
    }
    (s, false)
}

impl ComponentsPage {
    pub fn build(tree: &mut WidgetTree, parent: WidgetId, jobs: &Jobs) -> Self {
        let all = components::registered();
        let mut languages: Vec<&'static str> = all.iter().map(|c| c.language).collect();
        languages.sort();
        languages.dedup();
        let bundles = languages
            .into_iter()
            .map(|language| Bundle {
                language,
                parts: components::bundle(language, &all),
            })
            .collect();
        let mut page = Self {
            parent,
            all,
            bundles,
            reqs: Rc::default(),
            shown: Vec::new(),
            facts: HashMap::new(),
            expanded: HashSet::new(),
            structure: Vec::new(),
            cards: Vec::new(),
            status: None,
        };
        page.shown = page.snapshot(jobs);
        page.look(jobs);
        page.rebuild(tree, jobs);
        page
    }

    fn snapshot(&self, jobs: &Jobs) -> Shown {
        self.all
            .iter()
            .map(|c| (jobs.job(c.id), jobs.latest(c.id)))
            .collect()
    }

    /// Ask the disk where each part is.
    fn look(&mut self, _jobs: &Jobs) {
        let found: HashMap<&'static str, Option<PathBuf>> = self
            .all
            .iter()
            .map(|c| (c.id, components::found(c)))
            .collect();
        self.facts = self
            .all
            .iter()
            .map(|c| {
                // A missing requirement installed by hand, however deep.
                let blocked = components::plan(c, &self.all).into_iter().find_map(|r| {
                    (r.id != c.id
                        && !r.installable()
                        && found.get(r.id).is_none_or(|f| f.is_none()))
                    .then_some(r.name)
                });
                (
                    c.id,
                    Facts {
                        found: found.get(c.id).cloned().flatten(),
                        ours: components::installed(c.id),
                        blocked,
                    },
                )
            })
            .collect();
    }

    fn facts(&self, id: &str) -> Facts {
        self.facts.get(id).cloned().unwrap_or(Facts {
            found: None,
            ours: None,
            blocked: None,
        })
    }

    /// What the cards are built from, besides text and spinners.
    fn structure(&self, jobs: &Jobs) -> Vec<String> {
        self.bundles
            .iter()
            .map(|b| {
                let mut s = format!("{}:{}", b.language, self.expanded.contains(b.language));
                s.push_str(&format!(":{}", self.install_all(b).is_some()));
                for c in &b.parts {
                    let f = self.facts(c.id);
                    s.push_str(&format!(
                        "|{:?}{}",
                        action(c, &f, jobs.latest(c.id).as_ref()),
                        f.ours.is_some()
                    ));
                }
                s
            })
            .collect()
    }

    /// Install All's parts, when the bundle has something to install.
    fn install_all(&self, b: &Bundle) -> Option<()> {
        b.parts
            .iter()
            .any(|c| {
                let f = self.facts(c.id);
                c.installable() && f.found.is_none() && f.blocked.is_none()
            })
            .then_some(())
    }

    fn rebuild(&mut self, tree: &mut WidgetTree, jobs: &Jobs) {
        for c in tree.children(self.parent).to_vec() {
            tree.remove(c);
        }
        self.structure = self.structure(jobs);
        self.cards.clear();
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
                "Each language's tools, and what they need. OxIDE keeps what it installs in its own folder and uses it first.",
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
        if self.bundles.is_empty() {
            tree.add_child(
                body,
                Label::new("No language offers a component.").color(theme::UI_TEXT_SECONDARY),
            );
        }
        for i in 0..self.bundles.len() {
            let ids = self.card(tree, body, i, jobs);
            self.cards.push(ids);
        }
    }

    fn card(&self, tree: &mut WidgetTree, body: WidgetId, i: usize, jobs: &Jobs) -> CardIds {
        let b = &self.bundles[i];
        let mut ids = CardIds::default();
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
                ..column(8.0)
            })
            .background(theme::CARD)
            .rounded(8.0),
        );
        let head = tree.add_child(card, Panel::new(row(8.0)));
        tree.add_child(head, Label::new(b.language).bold());
        let (text, error) = summary(&b.parts, &self.facts, jobs);
        ids.summary = Some(tree.add_child(
            head,
            Label::new(text).size(12.0).elide().color(if error {
                theme::ERROR_TEXT
            } else {
                theme::UI_TEXT_SECONDARY
            }),
        ));
        tree.add_child(head, spacer());
        let open = self.expanded.contains(b.language);
        let language = b.language;
        let r = self.reqs.clone();
        let n = b.parts.len();
        tree.add_child(
            head,
            Button::new(if open {
                "Hide Parts".to_string()
            } else if n == 1 {
                "Show Part".to_string()
            } else {
                format!("Show {n} Parts")
            })
            .size(ButtonSize::Compact)
            .outlined()
            .on_click(move |_| r.borrow_mut().push(Req::Toggle(language))),
        );
        if self.install_all(b).is_some() {
            let r = self.reqs.clone();
            let running = b.parts.iter().any(|c| busy(jobs.job(c.id).as_ref()));
            ids.all = Some(
                tree.add_child(
                    head,
                    Button::new("Install All")
                        .default_button()
                        .loading(running)
                        .on_click(move |_| r.borrow_mut().push(Req::InstallAll(language))),
                ),
            );
        }
        if !open {
            return ids;
        }
        for c in &b.parts {
            tree.add_child(card, Hairline(theme::SHELL.into()));
            let ids_part = self.part(tree, card, c, jobs);
            ids.parts.insert(c.id, ids_part);
        }
        ids
    }

    fn part(
        &self,
        tree: &mut WidgetTree,
        card: WidgetId,
        c: &Component,
        jobs: &Jobs,
    ) -> (Option<WidgetId>, WidgetId) {
        let facts = self.facts(c.id);
        let job = jobs.job(c.id);
        let latest = jobs.latest(c.id);
        let part = tree.add_child(card, Panel::new(column(4.0)));
        let head = tree.add_child(part, Panel::new(row(8.0)));
        tree.add_child(head, Label::new(c.name).bold());
        tree.add_child(
            head,
            Label::new(c.kind.title())
                .size(12.0)
                .color(theme::UI_TEXT_SECONDARY),
        );
        tree.add_child(head, spacer());
        let r = self.reqs.clone();
        let home = c.home;
        tree.add_child(
            head,
            Button::new("Project Page")
                .size(ButtonSize::Compact)
                .on_click(move |_| r.borrow_mut().push(Req::Open(home))),
        );
        let id = c.id;
        let mut action_id = None;
        if let Some(title) = action(c, &facts, latest.as_ref()) {
            let r = self.reqs.clone();
            let req = match &c.source {
                Source::Manual { url } => Req::Open(url),
                _ => Req::Install(id),
            };
            let b = Button::new(title)
                .size(ButtonSize::Compact)
                .loading(busy(job.as_ref()))
                .on_click(move |_| r.borrow_mut().push(req.clone()));
            action_id = Some(tree.add_child(head, b));
        }
        if facts.ours.is_some() {
            let r = self.reqs.clone();
            tree.add_child(
                head,
                Button::new("Remove")
                    .size(ButtonSize::Compact)
                    .on_click(move |_| r.borrow_mut().push(Req::Remove(id))),
            );
        }
        let (state, error) = state_line(c, &facts, job.as_ref(), latest.as_ref());
        let state_id = tree.add_child(
            part,
            Label::new(state).elide().color(if error {
                theme::ERROR_TEXT
            } else {
                theme::UI_TEXT
            }),
        );
        tree.add_child(
            part,
            Label::new(format!("{}. {}", c.description, source_line(c)))
                .size(12.0)
                .elide()
                .color(theme::UI_TEXT_SECONDARY),
        );
        (action_id, state_id)
    }

    /// The cards' text and spinners, in place.
    fn refresh(&self, tree: &mut WidgetTree, jobs: &Jobs) {
        for (b, ids) in self.bundles.iter().zip(&self.cards) {
            if let Some(s) = ids.summary
                && let Some(l) = tree.get_mut::<Label>(s)
            {
                let (text, error) = summary(&b.parts, &self.facts, jobs);
                l.set_text(text);
                l.set_color(if error {
                    theme::ERROR_TEXT
                } else {
                    theme::UI_TEXT_SECONDARY
                });
            }
            if let Some(a) = ids.all {
                let running = b.parts.iter().any(|c| busy(jobs.job(c.id).as_ref()));
                if tree
                    .get_mut_quiet::<Button>(a)
                    .is_some_and(|x| x.is_loading() != running)
                {
                    tree.get_mut::<Button>(a).map(|x| x.set_loading(running));
                }
            }
            for c in &b.parts {
                let Some((action, state)) = ids.parts.get(c.id) else {
                    continue;
                };
                let job = jobs.job(c.id);
                if let Some(a) = action {
                    let on = busy(job.as_ref());
                    if tree
                        .get_mut_quiet::<Button>(*a)
                        .is_some_and(|x| x.is_loading() != on)
                    {
                        tree.get_mut::<Button>(*a).map(|x| x.set_loading(on));
                    }
                }
                let (text, error) = state_line(
                    c,
                    &self.facts(c.id),
                    job.as_ref(),
                    jobs.latest(c.id).as_ref(),
                );
                if let Some(l) = tree.get_mut::<Label>(*state) {
                    l.set_text(text);
                    l.set_color(if error {
                        theme::ERROR_TEXT
                    } else {
                        theme::UI_TEXT
                    });
                }
            }
        }
    }

    /// Each frame while it shows: start what was asked; when a job or a
    /// latest version changed, look at the disk again and rebuild what
    /// changed shape, or update the rest in place; what the workbench
    /// must do.
    pub fn sync(
        &mut self,
        tree: &mut WidgetTree,
        jobs: &mut Jobs,
        wake: impl Fn() + Send + Sync + Clone + 'static,
    ) -> Vec<PageOutcome> {
        let downloads: Vec<Component> =
            self.all.iter().filter(|c| c.downloads()).cloned().collect();
        jobs.check_latest(&downloads, wake.clone());
        let mut rebuild = false;
        let reqs: Vec<Req> = self.reqs.borrow_mut().drain(..).collect();
        for r in reqs {
            match r {
                Req::Install(id) => {
                    if let Some(c) = self.all.iter().find(|c| c.id == id).cloned() {
                        jobs.start(&c, &self.all, wake.clone());
                        self.status = None;
                    }
                }
                Req::InstallAll(language) => {
                    if let Some(b) = self.bundles.iter().find(|b| b.language == language) {
                        jobs.start_all(&b.parts, wake.clone());
                        self.status = None;
                    }
                }
                Req::Remove(id) => {
                    self.status = Some(match components::remove(id) {
                        Ok(()) => (format!("Removed OxIDE's copy of {id}."), false),
                        Err(e) => (format!("Couldn't remove {id}: {e}"), true),
                    });
                    jobs.forget(id);
                    self.look(jobs);
                    rebuild = true;
                }
                Req::Open(url) => {
                    oxide_ui::open_url(url);
                }
                Req::Toggle(language) => {
                    if !self.expanded.remove(language) {
                        self.expanded.insert(language);
                    }
                    rebuild = true;
                }
            }
        }
        let now = self.snapshot(jobs);
        let mut out = Vec::new();
        if now != self.shown {
            let mut finished = false;
            for (c, ((was, _), (is, _))) in self.all.iter().zip(self.shown.iter().zip(&now)) {
                let done = |j: &Option<Job>| matches!(j, Some(Job::Done(_) | Job::Failed(_)));
                if done(is) && !done(was) {
                    finished = true;
                    if matches!(is, Some(Job::Done(_))) {
                        out.push(PageOutcome::Installed(c.command));
                    }
                }
            }
            // The disk changes only when a job ends (or a version's
            // known): look then, not on each progress tick.
            let versions_changed = self.shown.iter().zip(&now).any(|((_, a), (_, b))| a != b);
            self.shown = now;
            if finished || versions_changed {
                self.look(jobs);
            }
            if self.structure(jobs) != self.structure {
                rebuild = true;
            } else if !rebuild {
                self.refresh(tree, jobs);
            }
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

    fn tool(source: Source) -> Component {
        Component {
            id: "tool",
            name: "tool",
            language: "Test",
            command: "tool",
            source,
            ..Default::default()
        }
    }

    fn facts(found: bool, ours: Option<&str>) -> Facts {
        Facts {
            blocked: None,
            found: found.then(|| PathBuf::from("/x/tool")),
            ours: ours.map(|v| components::Installed {
                version: v.into(),
                program: "/x/tool".into(),
            }),
        }
    }

    #[test]
    fn says_where_it_is_and_whats_newer() {
        let c = tool(Source::GitHub {
            repo: "o/tool",
            assets: Vec::new(),
        });
        let newer = Ok("1.1".to_string());
        assert_eq!(
            state_line(&c, &facts(false, None), None, None).0,
            "Not installed"
        );
        assert_eq!(
            state_line(&c, &facts(true, Some("1.0")), None, Some(&newer)).0,
            "Installed by OxIDE: 1.0 · 1.1 is available"
        );
        assert_eq!(
            state_line(
                &c,
                &facts(false, None),
                Some(&Job::Downloading(Some(0.5))),
                None
            )
            .0,
            "Downloading… 50%"
        );
        let (e, error) = state_line(
            &c,
            &facts(false, None),
            Some(&Job::Failed("no".into())),
            None,
        );
        assert!(error && e.contains("no"));
        let cmd = tool(Source::Command {
            program: "pm",
            args: vec!["install", "tool"],
            env: Vec::new(),
        });
        assert_eq!(source_line(&cmd), "Installed with: pm install tool");
    }

    /// Each kind of source offers what it can: a download Install, Update
    /// when newer, Install Here when found elsewhere; a command into
    /// OxIDE's folder the same; one installed by hand Get It….
    #[test]
    fn offers_what_each_source_can() {
        let gh = tool(Source::GitHub {
            repo: "o/tool",
            assets: Vec::new(),
        });
        let newer = Ok("2".to_string());
        assert_eq!(action(&gh, &facts(false, None), None), Some("Install"));
        assert_eq!(
            action(&gh, &facts(true, Some("1")), Some(&newer)),
            Some("Update")
        );
        assert_eq!(action(&gh, &facts(true, Some("2")), Some(&newer)), None);
        assert_eq!(action(&gh, &facts(true, None), None), Some("Install Here"));
        let ours = tool(Source::Command {
            program: "pm",
            args: vec!["install", "--into", "{bin}"],
            env: Vec::new(),
        });
        assert_eq!(
            action(&ours, &facts(true, None), None),
            Some("Install Here")
        );
        assert_eq!(action(&ours, &facts(true, Some("")), None), Some("Update"));
        assert_eq!(
            state_line(&ours, &facts(true, Some("")), None, None).0,
            "Installed by OxIDE"
        );
        let blocked = Facts {
            blocked: Some("Nix"),
            ..facts(false, None)
        };
        assert_eq!(action(&ours, &blocked, None), None, "not until Nix is");
        assert_eq!(
            state_line(&ours, &blocked, None, None).0,
            "Not installed: it needs Nix first"
        );
        let manual = tool(Source::Manual { url: "https://x" });
        assert_eq!(action(&manual, &facts(false, None), None), Some("Get It…"));
        assert_eq!(action(&manual, &facts(true, None), None), None);
    }
}
