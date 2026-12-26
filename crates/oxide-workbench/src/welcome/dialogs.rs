//! New Project and Clone Repository (D-376): declarative forms (ADR 0003)
//! in the kit's modal `Dialog`, shown by the welcome screen and by a
//! project's File menu alike. Each ends with a folder to open, or nothing.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use oxide_ui::kit::view::{
    Component, State, View, ViewCx, ViewExt, button, label, picker, text_field, toggle,
};
use oxide_ui::kit::widgets::{Dialog, TextField};
use oxide_ui::kit::{WidgetId, WidgetTree};
use oxide_ui::{Cx, Waker, hstack, vstack};

use crate::language::ProjectTemplate;

/// Where new projects and clones go by default: the folder set in
/// Settings ▸ System Settings (S19), else beside the most recent project,
/// else the home folder.
pub fn default_location() -> PathBuf {
    let set = crate::settings::global_text(crate::settings::DEFAULT_PROJECT_DIR);
    if !set.trim().is_empty() {
        let p = expand(&set);
        if p.is_dir() {
            return p;
        }
    }
    crate::state::recent()
        .iter()
        .filter(|p| p.is_dir())
        .find_map(|p| p.parent().map(Path::to_path_buf))
        .or_else(|| std::env::var_os("HOME").map(PathBuf::from))
        .unwrap_or_else(|| PathBuf::from("/"))
}

/// `~/x` as the home folder's `x`.
fn expand(text: &str) -> PathBuf {
    let t = text.trim();
    if let Some(rest) = t.strip_prefix("~")
        && let Some(home) = std::env::var_os("HOME")
    {
        return PathBuf::from(home).join(rest.trim_start_matches('/'));
    }
    PathBuf::from(t)
}

/// What's wrong with making a project in `dir`, if anything: a folder
/// that exists already must be empty.
fn folder_error(dir: &Path) -> Option<String> {
    if dir.as_os_str().is_empty() || !dir.is_absolute() {
        return Some("Choose where it goes".into());
    }
    let full = std::fs::read_dir(dir).is_ok_and(|mut e| e.next().is_some());
    full.then(|| {
        format!(
            "{} already exists and isn't empty",
            super::recent::tilde(dir)
        )
    })
}

/// The first `T` under `id`, depth first.
fn find<T: oxide_ui::kit::Widget + 'static>(
    tree: &mut WidgetTree,
    id: WidgetId,
) -> Option<WidgetId> {
    if tree.get_mut_quiet::<T>(id).is_some() {
        return Some(id);
    }
    for c in tree.children(id).to_vec() {
        if let Some(f) = find::<T>(tree, c) {
            return Some(f);
        }
    }
    None
}

/// A "Choose…" button's folder sheet: asked for by the form, opened by the
/// dialog's owner (it needs the window), answered into `field`.
#[derive(Default)]
struct Chooser {
    asked: Cell<bool>,
    answer: Rc<RefCell<Option<PathBuf>>>,
}

impl Chooser {
    /// Open the sheet if asked; put its answer in `field`.
    fn sync(&self, cx: &Cx, field: Option<State<String>>) {
        if self.asked.take() {
            let (answer, waker) = (self.answer.clone(), cx.waker());
            oxide_ui::choose_folder(&cx.window, "Choose", move |p| {
                *answer.borrow_mut() = p;
                waker.wake();
            });
        }
        if let Some(p) = self.answer.borrow_mut().take()
            && let Some(f) = field
        {
            f.set(super::recent::tilde(&p));
        }
    }
}

// ── New Project ─────────────────────────────────────────────────────────

#[derive(Default)]
struct NewHandles {
    template: Option<State<String>>,
    name: Option<State<String>>,
    location: Option<State<String>>,
    git: Option<State<bool>>,
    /// The template's lines (D-755), once found: `label\tvalue` each.
    details: Option<State<String>>,
    /// A template's button pressed (S19): its index in its actions.
    pressed: Rc<Cell<Option<usize>>>,
    /// Its fields' values (S22), the first `fields.len()` of these.
    fields: Vec<State<String>>,
    /// The template whose remembered values the fields hold.
    filled: Option<String>,
    /// A template's tool making the project (S22): what it's doing.
    busy: Option<State<String>>,
}

/// The most fields a template has (S22).
const MAX_FIELDS: usize = 4;

/// The file New Project keeps its templates' fields' last values in.
fn fields_file() -> Option<PathBuf> {
    crate::state::data_dir().map(|d| d.join("new-project.json"))
}

/// A template's key among the remembered values.
fn template_key(t: &ProjectTemplate) -> String {
    format!("{}/{}", t.group, t.name)
}

/// The last values a template's fields had (S22).
fn remembered(t: &ProjectTemplate) -> Vec<String> {
    let all: serde_json::Value = fields_file()
        .and_then(|f| std::fs::read_to_string(f).ok())
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    all[template_key(t)]
        .as_array()
        .map(|a| {
            a.iter()
                .map(|v| v.as_str().unwrap_or_default().to_string())
                .collect()
        })
        .unwrap_or_default()
}

fn remember(t: &ProjectTemplate, values: &[String]) {
    let Some(file) = fields_file() else { return };
    let mut all: serde_json::Value = std::fs::read_to_string(&file)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .filter(serde_json::Value::is_object)
        .unwrap_or_else(|| serde_json::json!({}));
    all[template_key(t)] = serde_json::json!(values);
    if let Some(dir) = file.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(&file, all.to_string());
}

#[derive(Clone)]
struct NewForm {
    templates: Rc<Vec<ProjectTemplate>>,
    location: String,
    handles: Rc<RefCell<NewHandles>>,
    chooser: Rc<Chooser>,
}

impl PartialEq for NewForm {
    fn eq(&self, o: &Self) -> bool {
        Rc::ptr_eq(&self.handles, &o.handles) && self.location == o.location
    }
}

impl NewForm {
    fn template(&self, value: &str) -> Option<&ProjectTemplate> {
        value
            .parse::<usize>()
            .ok()
            .and_then(|i| self.templates.get(i))
    }
}

/// A template's lines (D-755): `label: value` each, in a column.
fn details_view(text: String) -> impl View {
    let lines: Vec<(String, String)> = text
        .lines()
        .filter_map(|l| l.split_once('\t'))
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    oxide_ui::kit::view::vstack(
        lines
            .into_iter()
            .map(|(k, v)| label(format!("{k}: {v}")).size(12.0).secondary().wrap())
            .collect::<Vec<_>>(),
    )
    .spacing(2.0)
}

/// The folder a new project named `name` in `location` gets.
fn new_folder(location: &str, name: &str) -> PathBuf {
    expand(location).join(name.trim())
}

fn name_error(name: &str) -> Option<String> {
    let n = name.trim();
    if n.is_empty() {
        Some("Enter a name".into())
    } else if n.contains('/') || n.contains('\\') || n == "." || n == ".." {
        Some("A name can't contain / or \\".into())
    } else {
        None
    }
}

impl Component for NewForm {
    fn body(&self, cx: &mut ViewCx) -> impl View {
        let template = cx.state(|| "0".to_string());
        let name = cx.state(|| "untitled".to_string());
        let location = cx.state(|| self.location.clone());
        let git = cx.state(|| true);
        let details = cx.state(String::new);
        let fields: Vec<State<String>> = (0..MAX_FIELDS).map(|_| cx.state(String::new)).collect();
        let busy = cx.state(String::new);
        {
            let mut h = self.handles.borrow_mut();
            h.fields = fields.clone();
            h.busy = Some(busy);
            h.details = Some(details);
            h.template = Some(template);
            h.name = Some(name);
            h.location = Some(location);
            h.git = Some(git);
        }
        let options: Vec<(String, String)> = self
            .templates
            .iter()
            .enumerate()
            .map(|(i, t)| {
                let title = if t.group.is_empty() {
                    t.name.to_string()
                } else {
                    format!("{} — {}", t.group, t.name)
                };
                (i.to_string(), title)
            })
            .collect();
        let description = self
            .template(&template.get())
            .map(|t| t.description)
            .unwrap_or_default();
        let dir = new_folder(&location.get(), &name.get());
        let chosen = self.template(&template.get());
        let problem = name_error(&name.get())
            .or_else(|| folder_error(&dir))
            .or_else(|| chosen.and_then(|t| field_error(t, &fields)));
        // Its fields (S22: a template's Git URL).
        let field_views: Vec<oxide_ui::kit::view::AnyView> = chosen
            .map(|t| t.fields.clone())
            .unwrap_or_default()
            .into_iter()
            .zip(fields.iter().copied())
            .map(|(f, s)| {
                vstack![
                    label(format!("{}:", f.label)).size(12.0).secondary(),
                    text_field(f.placeholder, s).width(392.0),
                ]
                .spacing(8.0)
                .boxed()
            })
            .collect();
        let chooser = self.chooser.clone();
        // Its buttons that apply now (S19: Install Rustup…).
        let pressed = self.handles.borrow().pressed.clone();
        let buttons: Vec<oxide_ui::kit::view::AnyView> = self
            .template(&template.get())
            .map(|t| t.actions.clone())
            .unwrap_or_default()
            .into_iter()
            .enumerate()
            .filter(|(_, a)| (a.shown)())
            .map(|(i, a)| {
                let p = pressed.clone();
                button(a.title).on_click(move || p.set(Some(i))).boxed()
            })
            .collect();
        vstack![
            label("Template:").size(12.0).secondary(),
            picker(options, template).width(392.0),
            label(description).size(12.0).secondary().wrap(),
            // Its toolchain (D-755), as RustRover's New Project shows it.
            details_view(details.get()),
            oxide_ui::kit::view::hstack(buttons).spacing(8.0),
            oxide_ui::kit::view::vstack(field_views).spacing(8.0),
            label("Name:").size(12.0).secondary(),
            text_field("", name).width(392.0),
            label("Location:").size(12.0).secondary(),
            hstack![
                text_field("", location).width(300.0),
                button("Choose…").on_click(move || chooser.asked.set(true)),
            ]
            .spacing(8.0),
            toggle("Create Git repository", git),
            match problem {
                _ if !busy.get().is_empty() => label(busy.get()).size(12.0).secondary().wrap(),
                Some(e) => label(e)
                    .size(12.0)
                    .color(oxide_ui::theme::ERROR_TEXT)
                    .wrap(),
                None => label(format!("Creates {}", super::recent::tilde(&dir)))
                    .size(12.0)
                    .secondary()
                    .wrap(),
            },
        ]
        .spacing(8.0)
        .padding(4.0)
        .frame(Some(460.0), None)
    }
}

/// Why a template's fields can't be used yet: a required one empty.
fn field_error(t: &ProjectTemplate, fields: &[State<String>]) -> Option<String> {
    t.fields
        .iter()
        .zip(fields)
        .find(|(f, s)| f.required && s.get().trim().is_empty())
        .map(|(f, _)| format!("Enter the {}", f.label.to_lowercase()))
}

/// A template's tool at work (S22): its answer, once it's done.
type Generating = Arc<Mutex<Option<Result<(), String>>>>;

/// An open New Project dialog.
pub struct NewProjectDialog {
    pub overlay: WidgetId,
    choice: Rc<Cell<Option<usize>>>,
    handles: Rc<RefCell<NewHandles>>,
    templates: Rc<Vec<ProjectTemplate>>,
    chooser: Rc<Chooser>,
    error: Option<String>,
    /// A template's tool making the project (S22), and where.
    generating: Option<(Generating, PathBuf, bool)>,
}

impl NewProjectDialog {
    /// Show it with `templates` (an empty project first, then the
    /// languages').
    pub fn show(tree: &mut WidgetTree, templates: Vec<ProjectTemplate>) -> Self {
        let mut all = vec![ProjectTemplate {
            group: "",
            name: "Empty project",
            description: "An empty folder.",
            files: |_| Vec::new(),
            details: None,
            actions: Vec::new(),
            fields: Vec::new(),
            generate: None,
        }];
        all.extend(templates);
        let templates = Rc::new(all);
        let handles: Rc<RefCell<NewHandles>> = Rc::default();
        let chooser: Rc<Chooser> = Rc::default();
        let form = NewForm {
            templates: templates.clone(),
            location: super::recent::tilde(&default_location()),
            handles: handles.clone(),
            chooser: chooser.clone(),
        };
        let (overlay, choice) = Dialog::show_with(
            tree,
            "New Project",
            &[],
            Some(Box::new(move |tree: &mut WidgetTree, body: WidgetId| {
                let host = oxide_ui::kit::view::hosting(tree, body, form);
                // The name, selected to type over.
                if let Some(f) = find::<TextField>(tree, host) {
                    if let Some(t) = tree.get_mut::<TextField>(f) {
                        t.input.select_all();
                    }
                    tree.set_focus(Some(f));
                }
            })),
            &["Create", "Cancel"],
            0,
            1,
        );
        Self {
            overlay,
            choice,
            handles,
            templates,
            chooser,
            error: None,
            generating: None,
        }
    }

    /// Each frame: `Some(Some(folder))` once made, `Some(None)` if
    /// cancelled.
    pub fn sync(&mut self, tree: &mut WidgetTree, cx: &Cx) -> Option<Option<PathBuf>> {
        let (template, name, location, git) = {
            let h = self.handles.borrow();
            (h.template?, h.name?, h.location?, h.git?)
        };
        self.chooser.sync(cx, Some(location));
        // The template's lines (D-755): worked out off the UI thread,
        // the window woken when they're found.
        if let Some(details) = self.handles.borrow().details {
            let t = template
                .get()
                .parse::<usize>()
                .ok()
                .and_then(|i| self.templates.get(i))
                .and_then(|t| t.details);
            let text = t.map_or_else(String::new, |f| {
                let w = cx.waker();
                let wake: std::sync::Arc<dyn Fn() + Send + Sync> =
                    std::sync::Arc::new(move || w.wake());
                f(wake).map_or_else(
                    || "Toolchain\tLooking…".to_string(),
                    |lines| {
                        lines
                            .iter()
                            .map(|(k, v)| format!("{k}\t{v}"))
                            .collect::<Vec<_>>()
                            .join("\n")
                    },
                )
            });
            if details.get() != text {
                details.set(text);
            }
            // A button pressed (S19): its work started.
            let action = self.handles.borrow().pressed.take().and_then(|i| {
                template
                    .get()
                    .parse::<usize>()
                    .ok()
                    .and_then(|t| self.templates.get(t))
                    .and_then(|t| t.actions.get(i).copied())
            });
            if let Some(a) = action {
                let w = cx.waker();
                (a.run)(std::sync::Arc::new(move || w.wake()));
            }
        }
        let chosen = template
            .get()
            .parse::<usize>()
            .ok()
            .and_then(|i| self.templates.get(i))
            .cloned();
        let (fields, busy) = {
            let h = self.handles.borrow();
            (h.fields.clone(), h.busy?)
        };
        // A template chosen: its fields' last values (S22).
        if let Some(t) = &chosen {
            let key = template_key(t);
            if self.handles.borrow().filled.as_ref() != Some(&key) {
                self.handles.borrow_mut().filled = Some(key);
                let last = remembered(t);
                for (i, s) in fields.iter().enumerate() {
                    let v = last.get(i).cloned().unwrap_or_default();
                    if s.get() != v {
                        s.set(v);
                    }
                }
            }
        }
        // A template's tool at work (S22): done, or still going.
        if let Some((done, dir, git)) = &self.generating {
            let answer = done.lock().ok().and_then(|mut d| d.take());
            match answer {
                None => {
                    Dialog::set_default_enabled(tree, self.overlay, false);
                    // Cancel: the tool finishes on its own; its folder
                    // is left as it makes it.
                    if self.choice.take().is_some_and(|c| c != 0) {
                        tree.close_overlay(self.overlay);
                        return Some(None);
                    }
                    return None;
                }
                Some(result) => {
                    let (dir, git) = (dir.clone(), *git);
                    self.generating = None;
                    busy.set(String::new());
                    return match result {
                        Ok(()) => {
                            if git && !dir.join(".git").exists() {
                                let _ = oxide_git::cli::git(&dir, &["init", "-q"]);
                            }
                            let _ = crate::trust::trust_project(&dir);
                            tree.close_overlay(self.overlay);
                            Some(Some(dir))
                        }
                        Err(e) => {
                            self.error = Some(e);
                            None
                        }
                    };
                }
            }
        }
        let dir = new_folder(&location.get(), &name.get());
        let ok = name_error(&name.get()).is_none()
            && folder_error(&dir).is_none()
            && chosen
                .as_ref()
                .is_none_or(|t| field_error(t, &fields).is_none());
        Dialog::set_default_enabled(tree, self.overlay, ok);
        let c = self.choice.take()?;
        if c != 0 {
            tree.close_overlay(self.overlay);
            return Some(None);
        }
        let t = chosen?;
        let values: Vec<String> = fields
            .iter()
            .take(t.fields.len())
            .map(|s| s.get().trim().to_string())
            .collect();
        if !t.fields.is_empty() {
            remember(&t, &values);
        }
        // A tool makes it (S22): on a thread, the dialog saying so.
        if let Some(generate) = t.generate {
            let request = crate::language::GenerateRequest {
                location: expand(&location.get()),
                dir: dir.clone(),
                name: name.get().trim().to_string(),
                values,
            };
            let done: Generating = Arc::default();
            let (d, w) = (done.clone(), cx.waker());
            busy.set(format!(
                "Making {} with {}…",
                super::recent::tilde(&dir),
                t.name
            ));
            let _ = std::thread::Builder::new()
                .name("new-project".into())
                .spawn(move || {
                    let r = generate(&request);
                    if let Ok(mut d) = d.lock() {
                        *d = Some(r);
                    }
                    w.wake();
                });
            self.generating = Some((done, dir, git.get()));
            Dialog::set_default_enabled(tree, self.overlay, false);
            return None;
        }
        match create(&dir, &t, &name.get(), git.get()) {
            Ok(()) => {
                // A project OxIDE made is trusted (D-750), as IntelliJ's.
                let _ = crate::trust::trust_project(&dir);
                tree.close_overlay(self.overlay);
                Some(Some(dir))
            }
            Err(e) => {
                self.error = Some(e);
                None
            }
        }
    }

    /// Why the last Create failed.
    pub fn take_error(&mut self) -> Option<String> {
        self.error.take()
    }
}

/// Make the project: its folder, `template`'s files, and a Git repository
/// if asked (a failed `git init` leaves the project without one).
pub fn create(dir: &Path, template: &ProjectTemplate, name: &str, git: bool) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("Can't make {}: {e}", dir.display()))?;
    for (rel, text) in (template.files)(name.trim()) {
        let path = dir.join(&rel);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("Can't make {rel}: {e}"))?;
        }
        std::fs::write(&path, text).map_err(|e| format!("Can't write {rel}: {e}"))?;
    }
    if git {
        let _ = oxide_git::cli::git(dir, &["init", "-q"]);
    }
    Ok(())
}

// ── Clone Repository ────────────────────────────────────────────────────

#[derive(Default)]
struct CloneHandles {
    url: Option<State<String>>,
    dir: Option<State<String>>,
    status: Option<State<String>>,
    failed: Option<State<bool>>,
    /// Shallow clone (S15): the last commit only.
    shallow: Option<State<bool>>,
    /// Your GitHub accounts' repositories (S15): name and clone URL, and
    /// the one chosen (its URL).
    repos: Option<State<Vec<(String, String)>>>,
    picked: Option<State<String>>,
}

#[derive(Clone)]
struct CloneForm {
    handles: Rc<RefCell<CloneHandles>>,
    chooser: Rc<Chooser>,
}

impl PartialEq for CloneForm {
    fn eq(&self, o: &Self) -> bool {
        Rc::ptr_eq(&self.handles, &o.handles)
    }
}

impl Component for CloneForm {
    fn body(&self, cx: &mut ViewCx) -> impl View {
        let url = cx.state(String::new);
        let dir = cx.state(String::new);
        let status = cx.state(String::new);
        let failed = cx.state(|| false);
        let shallow = cx.state(|| false);
        let repos = cx.state(Vec::<(String, String)>::new);
        let picked = cx.state(String::new);
        {
            let mut h = self.handles.borrow_mut();
            h.url = Some(url);
            h.dir = Some(dir);
            h.status = Some(status);
            h.failed = Some(failed);
            h.shallow = Some(shallow);
            h.repos = Some(repos);
            h.picked = Some(picked);
        }
        let list = repos.get();
        let options: Vec<(String, String)> =
            std::iter::once((String::new(), "Choose…".to_string()))
                .chain(list.iter().map(|(n, u)| (u.clone(), n.clone())))
                .collect();
        let chooser = self.chooser.clone();
        let text = status.get();
        vstack![
            (!list.is_empty()).then(|| label("Your repositories on GitHub and GitLab:")
                .size(12.0)
                .secondary()),
            (!list.is_empty()).then(|| picker(options, picked).width(392.0)),
            label("URL:").size(12.0).secondary(),
            text_field("https://github.com/user/repository.git", url).width(392.0),
            label("Directory:").size(12.0).secondary(),
            hstack![
                text_field("", dir).width(300.0),
                button("Choose…").on_click(move || chooser.asked.set(true)),
            ]
            .spacing(8.0),
            toggle("Shallow clone (the last commit only)", shallow),
            (!text.is_empty()).then(|| {
                let l = label(text).size(12.0).wrap();
                if failed.get() {
                    l.color(oxide_ui::theme::ERROR_TEXT)
                } else {
                    l.secondary()
                }
            }),
        ]
        .spacing(8.0)
        .padding(4.0)
        .frame(Some(400.0), None)
    }
}

/// Your GitHub repositories as they're read (name, clone URL).
type RepoList = Arc<Mutex<Option<Vec<(String, String)>>>>;

/// A clone on its thread.
struct Cloning {
    cancel: Arc<AtomicBool>,
    progress: Arc<Mutex<String>>,
    done: Arc<Mutex<Option<Result<(), String>>>>,
    dest: PathBuf,
}

/// An open Clone Repository dialog.
pub struct CloneDialog {
    pub overlay: WidgetId,
    choice: Rc<Cell<Option<usize>>>,
    handles: Rc<RefCell<CloneHandles>>,
    chooser: Rc<Chooser>,
    location: PathBuf,
    /// The directory as last suggested from the URL: while the field
    /// still says it, a new URL suggests another.
    suggested: String,
    cloning: Option<Cloning>,
    /// Your GitHub repositories, being read (S15); and the one last
    /// chosen, whose URL went into the field.
    repos: Option<RepoList>,
    picked: String,
}

impl CloneDialog {
    pub fn show(tree: &mut WidgetTree) -> Self {
        let handles: Rc<RefCell<CloneHandles>> = Rc::default();
        let chooser: Rc<Chooser> = Rc::default();
        let form = CloneForm {
            handles: handles.clone(),
            chooser: chooser.clone(),
        };
        let (overlay, choice) = Dialog::show_with(
            tree,
            "Clone Repository",
            &[],
            Some(Box::new(move |tree: &mut WidgetTree, body: WidgetId| {
                let host = oxide_ui::kit::view::hosting(tree, body, form);
                if let Some(f) = find::<TextField>(tree, host) {
                    tree.set_focus(Some(f));
                }
            })),
            &["Clone", "Cancel"],
            0,
            1,
        );
        Self {
            overlay,
            choice,
            handles,
            chooser,
            location: default_location(),
            suggested: String::new(),
            cloning: None,
            repos: None,
            picked: String::new(),
        }
    }

    /// Your GitHub accounts' repositories, read on a thread (S15).
    fn read_repos(waker: Waker) -> RepoList {
        let out: RepoList = Arc::default();
        let o = out.clone();
        let accounts = crate::state::data_dir()
            .map(|d| crate::github::load_accounts(&d.join("github-accounts.json")))
            .unwrap_or_default();
        // And GitLab's projects (S24).
        let gitlab = crate::state::data_dir()
            .map(|d| crate::gitlab::load_accounts(&d.join("gitlab-accounts.json")))
            .unwrap_or_default();
        if accounts.is_empty() && gitlab.is_empty() {
            return out;
        }
        std::thread::Builder::new()
            .name("github-repos".into())
            .spawn(move || {
                let mut all = Vec::new();
                for a in accounts {
                    let Some(token) = crate::github::token(&a) else {
                        continue;
                    };
                    for (name, url) in
                        crate::github::user_repos(&a.api(), &token).unwrap_or_default()
                    {
                        let name = if a.server == "github.com" {
                            name
                        } else {
                            format!("{name} ({})", a.server)
                        };
                        all.push((name, url));
                    }
                }
                for a in gitlab {
                    let Some(token) = crate::gitlab::token(&a) else {
                        continue;
                    };
                    for (name, url) in crate::gitlab::user_projects(&crate::gitlab::api(&a), &token)
                        .unwrap_or_default()
                    {
                        all.push((format!("{name} ({})", a.server), url));
                    }
                }
                if let Ok(mut o) = o.lock() {
                    *o = Some(all);
                }
                waker.wake();
            })
            .ok();
        out
    }

    /// Each frame: `Some(Some(folder))` once cloned, `Some(None)` if
    /// cancelled.
    pub fn sync(&mut self, tree: &mut WidgetTree, cx: &Cx) -> Option<Option<PathBuf>> {
        let (url, dir, status, failed, shallow, repos, picked) = {
            let h = self.handles.borrow();
            (
                h.url?, h.dir?, h.status?, h.failed?, h.shallow?, h.repos?, h.picked?,
            )
        };
        // Your GitHub repositories (S15): read once; one chosen is the URL.
        if self.repos.is_none() {
            self.repos = Some(Self::read_repos(cx.waker()));
        }
        if let Some(r) = &self.repos
            && let Some(list) = r.lock().ok().and_then(|mut l| l.take())
        {
            repos.set(list);
        }
        let p = picked.get();
        if p != self.picked {
            self.picked = p.clone();
            if !p.is_empty() {
                url.set(p);
            }
        }
        self.chooser.sync(cx, Some(dir));
        // The directory follows the URL until it's edited.
        let u = url.get();
        if dir.get() == self.suggested {
            let name = oxide_git::cli::repository_name(&u);
            let s = if name.is_empty() {
                String::new()
            } else {
                super::recent::tilde(&self.location.join(name))
            };
            if s != self.suggested {
                dir.set(s.clone());
                self.suggested = s;
            }
        }
        if let Some(c) = &self.cloning {
            let line = c.progress.lock().map(|p| p.clone()).unwrap_or_default();
            if !line.is_empty() && status.get() != line {
                status.set(line);
            }
            let done = c.done.lock().ok().and_then(|mut d| d.take());
            match done {
                Some(Ok(())) => {
                    let dest = c.dest.clone();
                    tree.close_overlay(self.overlay);
                    return Some(Some(dest));
                }
                Some(Err(e)) => {
                    self.cloning = None;
                    status.set(e);
                    failed.set(true);
                }
                None => {}
            }
        }
        let dest = expand(&dir.get());
        let ok = self.cloning.is_none() && !u.trim().is_empty() && folder_error(&dest).is_none();
        Dialog::set_default_enabled(tree, self.overlay, ok);
        let c = self.choice.take()?;
        if c != 0 {
            if let Some(c) = self.cloning.take() {
                c.cancel.store(true, Ordering::Relaxed);
            }
            tree.close_overlay(self.overlay);
            return Some(None);
        }
        if !ok {
            return None;
        }
        failed.set(false);
        status.set("Cloning…".into());
        let depth = shallow.get().then_some(1);
        self.cloning = Some(start_clone(u.trim().to_string(), dest, depth, cx.waker()));
        None
    }
}

fn start_clone(url: String, dest: PathBuf, depth: Option<u32>, waker: Waker) -> Cloning {
    let c = Cloning {
        cancel: Arc::default(),
        progress: Arc::default(),
        done: Arc::default(),
        dest: dest.clone(),
    };
    let (cancel, progress, done) = (c.cancel.clone(), c.progress.clone(), c.done.clone());
    std::thread::Builder::new()
        .name("clone".into())
        .spawn(move || {
            let mut last = std::time::Instant::now();
            let r = oxide_git::cli::clone_with(&url, &dest, depth, &cancel, |line| {
                if let Ok(mut p) = progress.lock() {
                    *p = line.to_string();
                }
                // At most ~10 wakes a second for progress.
                if last.elapsed().as_millis() > 100 {
                    last = std::time::Instant::now();
                    waker.wake();
                }
            });
            if let Ok(mut d) = done.lock() {
                *d = Some(r);
            }
            waker.wake();
        })
        .ok();
    c
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creates_a_project_from_a_template() {
        let dir = std::env::temp_dir().join(format!("oxide-new-project-{}", line!()));
        let _ = std::fs::remove_dir_all(&dir);
        let t = ProjectTemplate {
            group: "Test",
            name: "App",
            description: "",
            files: |name| vec![("src/main.txt".into(), format!("hello {name}"))],
            details: None,
            actions: Vec::new(),
            fields: Vec::new(),
            generate: None,
        };
        assert_eq!(folder_error(&dir), None);
        create(&dir, &t, " demo ", true).unwrap();
        assert_eq!(
            std::fs::read_to_string(dir.join("src/main.txt")).unwrap(),
            "hello demo"
        );
        assert!(dir.join(".git").is_dir());
        assert!(folder_error(&dir).unwrap().contains("isn't empty"));
        assert!(name_error("a/b").is_some());
        assert!(name_error("  ").is_some());
        assert_eq!(name_error("demo"), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn tilde_paths_expand() {
        let home = std::env::var("HOME").unwrap();
        assert_eq!(expand("~/x"), PathBuf::from(&home).join("x"));
        assert_eq!(expand("/a/b"), PathBuf::from("/a/b"));
    }
}
