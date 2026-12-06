//! The Maven profile (D-070, ADR 0006, D-465): Maven builds, as IntelliJ
//! has them. The languages (Java, Kotlin; their servers and the Maven run
//! configuration type) are their own crates; this detects a `pom.xml` and
//! adds:
//! - a **Maven** tool window on the right: each module (its packaging and
//!   Java release), its lifecycle (double-click a phase to run it), its
//!   plugins and their goals (run the same way), and its dependencies;
//! - **sync**: the effective POM (`help:effective-pom`, every module with
//!   its parents, profiles and properties applied) run by the build's own
//!   Maven, written to a temporary file and read; nothing is resolved or
//!   built. Plugins' goals come from their descriptors in the local
//!   repository, when they're there. On start, on demand, and when a POM or
//!   `.mvn`'s configuration changes from what the last sync read; its step
//!   in the Build window's Sync tab;
//! - `target` excluded.

mod window;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::time::Instant;

use oxide_ui::Waker;
use oxide_ui::kit::{Action, WidgetTree};
use oxide_workbench::profile::{
    BackgroundTask, BuildEvent, Contributions, LanguageProfile, OutputKind, RunRequest,
    TaskProgress, run_cancellable,
};
use oxide_workbench::settings::{SettingDef, Settings};
use oxide_workbench::{Anchor, ToolWindow};

/// IntelliJ's "Reload All Maven Projects".
pub const SYNC: Action = Action::new("maven.sync");
pub const SYNC_STOP: Action = Action::new("maven.syncStop");

const PAGE: &str = "Languages & Frameworks/Java/Maven";

/// The lifecycle phases IntelliJ's Maven window lists.
pub(crate) const LIFECYCLE: &[&str] = &[
    "clean", "validate", "compile", "test", "package", "verify", "install", "site", "deploy",
];

fn icon(svg: &[u8]) -> oxide_render::Icon {
    oxide_render::Icon::from_svg(svg).expect("bundled icon is valid SVG")
}

pub struct MavenProfile;

impl LanguageProfile for MavenProfile {
    fn docs(&self) -> Vec<oxide_workbench::docs::DocPage> {
        vec![
            oxide_workbench::docs::page(
                "profile-maven",
                include_str!("../../../docs/profile-maven.md"),
            )
            .with_screenshots(crate::doc_shots::SCREENSHOTS),
        ]
    }

    fn id(&self) -> &'static str {
        "maven"
    }

    fn name(&self) -> &'static str {
        "Maven"
    }

    fn detect(&self, root: &Path) -> bool {
        root.join("pom.xml").is_file()
    }

    /// A file opens its build (the outermost `pom.xml` above it).
    fn project_root(&self, file: &Path) -> Option<PathBuf> {
        crate::run::maven_root(file)
    }

    fn activate(&self, root: &Path) -> Contributions {
        let view: Rc<window::View> = Rc::default();
        *view.root.borrow_mut() = root.to_path_buf();
        let shown = view.clone();
        Contributions {
            // Build files (D-703): an agent's write of one makes the next
            // check on saving ask first. Maven's project files and its extensions.
            build_files: vec![
                "pom.xml",
                ".mvn/extensions.xml",
                ".mvn/maven.config",
                ".mvn/wrapper/maven-wrapper.properties",
            ],
            excluded_dirs: vec!["target"],
            settings: vec![SettingDef::bool(
                "maven.sync_on_change",
                "Reload when POMs change",
                PAGE,
                true,
            )],
            tool_windows: vec![ToolWindow {
                controls: oxide_workbench::Controls {
                    custom: vec![
                        oxide_workbench::ToolControl {
                            icon: oxide_ui::icons::refresh().clone(),
                            title: "Reload All Maven Projects".into(),
                            action: SYNC,
                        },
                        oxide_workbench::ToolControl {
                            icon: oxide_ui::icons::general_expand_all().clone(),
                            title: "Expand All  ⌘=".into(),
                            action: oxide_ui::kit::actions::EXPAND_ALL,
                        },
                        oxide_workbench::ToolControl {
                            icon: oxide_ui::icons::general_collapse_all().clone(),
                            title: "Collapse All  ⌘-".into(),
                            action: oxide_ui::kit::actions::COLLAPSE_ALL,
                        },
                    ],
                    ..Default::default()
                },
                id: "maven".into(),
                title: "Maven".into(),
                anchor: Anchor::Right,
                icon: Some(icon(include_bytes!("../../../icons/mavenToolWindow.svg"))),
                stripe_label: "M".into(),
                keys: None,
                open: false,
                title_accessory: None,
                title_widget: None,
                content: Box::new(move |tree: &mut WidgetTree, _| {
                    window::content(tree, shown.clone())
                }),
            }],
            actions: vec![(SYNC, "Reload All Maven Projects".into(), None)],
            tasks: vec![Box::new(MavenSync::new(root.to_path_buf(), view))],
            ..Default::default()
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct MavenProject {
    pub group: String,
    pub artifact: String,
    pub version: String,
    /// `jar`, `pom`, `war`…
    pub packaging: String,
    /// Its `<name>`, if it has one.
    pub name: Option<String>,
    pub dir: PathBuf,
    /// The Java release it compiles for (`maven.compiler.release`, else
    /// `.source`).
    pub java: Option<String>,
    pub modules: Vec<String>,
    pub dependencies: Vec<Dependency>,
    pub plugins: Vec<Plugin>,
}

impl MavenProject {
    pub fn pom(&self) -> PathBuf {
        self.dir.join("pom.xml")
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Dependency {
    pub group: String,
    pub artifact: String,
    pub version: Option<String>,
    /// `compile` when it says none.
    pub scope: String,
}

impl Dependency {
    /// `org.junit.jupiter:junit-jupiter:5.11.4`.
    pub fn label(&self) -> String {
        match &self.version {
            Some(v) => format!("{}:{}:{v}", self.group, self.artifact),
            None => format!("{}:{}", self.group, self.artifact),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Plugin {
    pub group: String,
    pub artifact: String,
    pub version: Option<String>,
    /// What its goals are run as (`surefire` in `surefire:test`).
    pub prefix: String,
    /// Its goals: from its descriptor if it's in the local repository,
    /// else those its executions bind.
    pub goals: Vec<String>,
}

/// A plugin's prefix from its name, as Maven derives it:
/// `maven-surefire-plugin` and `spotless-maven-plugin` are `surefire` and
/// `spotless`.
fn prefix_of(artifact: &str) -> String {
    artifact
        .strip_prefix("maven-")
        .and_then(|a| a.strip_suffix("-plugin"))
        .or_else(|| artifact.strip_suffix("-maven-plugin"))
        .unwrap_or(artifact)
        .to_string()
}

fn child<'a, 'i>(n: roxmltree::Node<'a, 'i>, name: &str) -> Option<roxmltree::Node<'a, 'i>> {
    n.children().find(|c| c.tag_name().name() == name)
}

fn children<'a, 'i>(
    n: roxmltree::Node<'a, 'i>,
    name: &'a str,
) -> impl Iterator<Item = roxmltree::Node<'a, 'i>> + 'a {
    n.children().filter(move |c| c.tag_name().name() == name)
}

fn text(n: roxmltree::Node, name: &str) -> Option<String> {
    child(n, name)
        .and_then(|c| c.text())
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty())
}

/// The modules in an effective POM (`help:effective-pom`'s file: one
/// `<project>`, or several in `<projects>`), the build's root first.
pub(crate) fn parse_effective(xml: &str, root: &Path) -> Result<Vec<MavenProject>, String> {
    let doc =
        roxmltree::Document::parse(xml).map_err(|e| format!("the effective POM as XML: {e}"))?;
    let top = doc.root_element();
    let projects: Vec<roxmltree::Node> = match top.tag_name().name() {
        "projects" => children(top, "project").collect(),
        "project" => vec![top],
        other => return Err(format!("the effective POM has <{other}>")),
    };
    let mut out: Vec<MavenProject> = projects
        .into_iter()
        .map(|p| {
            let parent = child(p, "parent");
            let group = text(p, "groupId")
                .or_else(|| parent.and_then(|x| text(x, "groupId")))
                .unwrap_or_default();
            let build = child(p, "build");
            // Its folder: the build directory's parent (`…/core/target`).
            let dir = build
                .and_then(|b| text(b, "directory"))
                .map(PathBuf::from)
                .and_then(|d| d.parent().map(Path::to_path_buf))
                .unwrap_or_else(|| root.to_path_buf());
            let props = child(p, "properties");
            let java = props.and_then(|x| {
                text(x, "maven.compiler.release").or_else(|| text(x, "maven.compiler.source"))
            });
            let dependencies = child(p, "dependencies")
                .into_iter()
                .flat_map(|d| children(d, "dependency"))
                .map(|d| Dependency {
                    group: text(d, "groupId").unwrap_or_default(),
                    artifact: text(d, "artifactId").unwrap_or_default(),
                    version: text(d, "version"),
                    scope: text(d, "scope").unwrap_or_else(|| "compile".into()),
                })
                .collect();
            let plugins = build
                .and_then(|b| child(b, "plugins"))
                .into_iter()
                .flat_map(|ps| children(ps, "plugin"))
                .map(|pl| {
                    let artifact = text(pl, "artifactId").unwrap_or_default();
                    let mut goals: Vec<String> = child(pl, "executions")
                        .into_iter()
                        .flat_map(|e| children(e, "execution"))
                        .filter_map(|e| child(e, "goals"))
                        .flat_map(|g| children(g, "goal"))
                        .filter_map(|g| g.text().map(|t| t.trim().to_string()))
                        .collect();
                    goals.sort();
                    goals.dedup();
                    Plugin {
                        group: text(pl, "groupId")
                            .unwrap_or_else(|| "org.apache.maven.plugins".into()),
                        prefix: prefix_of(&artifact),
                        artifact,
                        version: text(pl, "version"),
                        goals,
                    }
                })
                .collect();
            MavenProject {
                artifact: text(p, "artifactId").unwrap_or_default(),
                version: text(p, "version")
                    .or_else(|| parent.and_then(|x| text(x, "version")))
                    .unwrap_or_default(),
                packaging: text(p, "packaging").unwrap_or_else(|| "jar".into()),
                name: text(p, "name"),
                modules: child(p, "modules")
                    .into_iter()
                    .flat_map(|m| children(m, "module"))
                    .filter_map(|m| m.text().map(|t| t.trim().to_string()))
                    .collect(),
                group,
                dir,
                java,
                dependencies,
                plugins,
            }
        })
        .collect();
    let root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let is_root = |p: &MavenProject| p.dir.canonicalize().unwrap_or_else(|_| p.dir.clone()) == root;
    out.sort_by(|a, b| (!is_root(a)).cmp(&!is_root(b)).then(a.dir.cmp(&b.dir)));
    Ok(out)
}

/// The local repository: `~/.m2/settings.xml`'s `<localRepository>`, else
/// `~/.m2/repository`.
fn local_repository() -> Option<PathBuf> {
    let m2 = PathBuf::from(std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"))?)
        .join(".m2");
    let configured = std::fs::read_to_string(m2.join("settings.xml"))
        .ok()
        .and_then(|xml| {
            let doc = roxmltree::Document::parse(&xml).ok()?;
            text(doc.root_element(), "localRepository")
        })
        .map(PathBuf::from);
    Some(configured.unwrap_or_else(|| m2.join("repository")))
}

/// A plugin's prefix and goals from its descriptor
/// (`META-INF/maven/plugin.xml` in its jar in the local repository).
fn descriptor(repo: &Path, p: &Plugin) -> Option<(String, Vec<String>)> {
    let version = p.version.as_ref()?;
    let jar = repo
        .join(p.group.replace('.', "/"))
        .join(&p.artifact)
        .join(version)
        .join(format!("{}-{version}.jar", p.artifact));
    let mut zip = zip::ZipArchive::new(std::fs::File::open(jar).ok()?).ok()?;
    let mut xml = String::new();
    std::io::Read::read_to_string(
        &mut zip.by_name("META-INF/maven/plugin.xml").ok()?,
        &mut xml,
    )
    .ok()?;
    parse_descriptor(&xml)
}

pub(crate) fn parse_descriptor(xml: &str) -> Option<(String, Vec<String>)> {
    let doc = roxmltree::Document::parse(xml).ok()?;
    let top = doc.root_element();
    let prefix = text(top, "goalPrefix")?;
    let mut goals: Vec<String> = child(top, "mojos")
        .into_iter()
        .flat_map(|m| children(m, "mojo"))
        .filter_map(|m| text(m, "goal"))
        .collect();
    goals.sort();
    Some((prefix, goals))
}

/// Whether a changed file is one a sync reads.
fn is_build_file(path: &Path) -> bool {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
    name == "pom.xml"
        || (path.parent().is_some_and(|d| {
            // `.mvn` or `.mvn/wrapper` (components, not an extension).
            d.components().any(|c| c.as_os_str() == ".mvn")
        }) && matches!(
            name,
            "maven.config" | "jvm.config" | "extensions.xml" | "maven-wrapper.properties"
        ))
}

/// The build's files a sync reads: each module's POM and `.mvn`'s.
fn build_files(root: &Path, projects: &[MavenProject]) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = vec![
        root.join("pom.xml"),
        root.join(".mvn/maven.config"),
        root.join(".mvn/jvm.config"),
        root.join(".mvn/extensions.xml"),
        root.join(".mvn/wrapper/maven-wrapper.properties"),
    ];
    out.extend(projects.iter().map(MavenProject::pom));
    out.retain(|p| p.is_file());
    out.sort();
    out.dedup();
    out
}

/// A goal or phase's arguments for a module: `test` in the build's root,
/// `test -pl core -am` in a module (with what it needs from the build).
pub(crate) fn goal_args(root: &Path, p: &MavenProject, goal: &str) -> String {
    match p.dir.strip_prefix(root) {
        Ok(rel) if !rel.as_os_str().is_empty() => {
            format!(
                "{goal} -pl {} -am",
                rel.to_string_lossy().replace('\\', "/")
            )
        }
        _ => goal.to_string(),
    }
}

enum SyncMsg {
    Event(BuildEvent),
    Done(Result<(Vec<MavenProject>, HashMap<PathBuf, String>), String>),
}

struct MavenSync {
    sync_on_change: bool,
    root: PathBuf,
    view: Rc<window::View>,
    rx: Option<Receiver<SyncMsg>>,
    events: Vec<BuildEvent>,
    cancel: Arc<AtomicBool>,
    /// The build files the last sync read, by their canonical paths.
    read: HashMap<PathBuf, String>,
}

impl MavenSync {
    fn new(root: PathBuf, view: Rc<window::View>) -> Self {
        Self {
            sync_on_change: true,
            root,
            view,
            rx: None,
            events: Vec::new(),
            cancel: Default::default(),
            read: HashMap::new(),
        }
    }

    fn spawn(&mut self, waker: Waker) {
        self.cancel.store(true, Ordering::Relaxed);
        let cancel: Arc<AtomicBool> = Default::default();
        self.cancel = cancel.clone();
        let (tx, rx) = channel();
        let root = self.root.clone();
        let name = root
            .file_name()
            .map_or_else(|| "build".into(), |n| n.to_string_lossy().into_owned());
        std::thread::Builder::new()
            .name("maven-sync".into())
            .spawn(move || {
                let send = |e: BuildEvent| {
                    let _ = tx.send(SyncMsg::Event(e));
                    waker.wake();
                };
                send(BuildEvent::Started {
                    view: "Sync".into(),
                    title: format!("Sync {name}"),
                    rerun: Some(SYNC),
                    stop: Some(SYNC_STOP),
                });
                let result = (|| {
                    let out_file = {
                        use std::hash::{Hash, Hasher};
                        let mut h = std::collections::hash_map::DefaultHasher::new();
                        root.hash(&mut h);
                        std::env::temp_dir()
                            .join("oxide-maven")
                            .join(format!("effective-{:016x}.xml", h.finish()))
                    };
                    std::fs::create_dir_all(out_file.parent().unwrap_or(&root))
                        .map_err(|e| e.to_string())?;
                    let _ = std::fs::remove_file(&out_file);
                    let (program, mut args, shown) = crate::run::maven(&root);
                    let shown_from = args.len();
                    args.extend([
                        "-q".to_string(),
                        "-B".into(),
                        "help:effective-pom".into(),
                        format!("-Doutput={}", out_file.to_string_lossy()),
                    ]);
                    send(BuildEvent::Step {
                        id: 1,
                        title: "Reading the effective POM".into(),
                    });
                    send(BuildEvent::Output {
                        text: format!("{shown} {}\n", args[shown_from..].join(" ")),
                        kind: OutputKind::Command,
                    });
                    let mut cmd = std::process::Command::new(&program);
                    cmd.args(&args).current_dir(&root);
                    if let Some(home) = crate::run::java_home(&root) {
                        cmd.env("JAVA_HOME", home);
                    }
                    let t = Instant::now();
                    let out = run_cancellable(&mut cmd, &cancel);
                    let ok = matches!(&out, Ok(o) if o.status.success());
                    match &out {
                        Ok(o) if !ok => {
                            // `-q` leaves only errors, on stdout.
                            let mut text = String::from_utf8_lossy(&o.stdout).into_owned();
                            text.push_str(&String::from_utf8_lossy(&o.stderr));
                            send(BuildEvent::Output {
                                text,
                                kind: OutputKind::Err,
                            });
                        }
                        Ok(_) => {}
                        Err(e) => send(BuildEvent::Output {
                            text: format!("can't run {program}: {e}\n"),
                            kind: OutputKind::Err,
                        }),
                    }
                    if cancel.load(Ordering::Relaxed) {
                        send(BuildEvent::StepDone {
                            id: 1,
                            ok: false,
                            ms: t.elapsed().as_secs_f32() * 1000.0,
                        });
                        return Err("stopped".to_string());
                    }
                    let xml = if ok {
                        std::fs::read_to_string(&out_file).map_err(|e| e.to_string())
                    } else {
                        Err("Maven couldn't read the build".into())
                    };
                    let _ = std::fs::remove_file(&out_file);
                    let mut projects = xml.and_then(|x| parse_effective(&x, &root));
                    if let (Ok(projects), Some(repo)) = (projects.as_mut(), local_repository()) {
                        for pl in projects.iter_mut().flat_map(|p| p.plugins.iter_mut()) {
                            if let Some((prefix, goals)) = descriptor(&repo, pl) {
                                pl.prefix = prefix;
                                pl.goals = goals;
                            }
                        }
                    }
                    send(BuildEvent::StepDone {
                        id: 1,
                        ok: projects.is_ok(),
                        ms: t.elapsed().as_secs_f32() * 1000.0,
                    });
                    let projects = projects?;
                    let plugins: usize = projects.iter().map(|p| p.plugins.len()).sum();
                    send(BuildEvent::Output {
                        text: format!(
                            "{} {}, {plugins} plugins\n",
                            projects.len(),
                            if projects.len() == 1 {
                                "module"
                            } else {
                                "modules"
                            }
                        ),
                        kind: OutputKind::Out,
                    });
                    let read = build_files(&root, &projects)
                        .into_iter()
                        .filter_map(|p| {
                            let text = std::fs::read_to_string(&p).ok()?;
                            Some((p.canonicalize().unwrap_or(p), text))
                        })
                        .collect();
                    Ok((projects, read))
                })();
                send(BuildEvent::Finished {
                    ok: result.is_ok(),
                    message: result.as_ref().err().cloned(),
                });
                let _ = tx.send(SyncMsg::Done(result));
                waker.wake();
            })
            .expect("spawn maven-sync");
        self.rx = Some(rx);
    }

    /// Whether `paths` change a build file from what the last sync read.
    fn build_changed(&self, paths: &[PathBuf]) -> bool {
        paths.iter().any(|p| {
            if !is_build_file(p) || !p.starts_with(&self.root) {
                return false;
            }
            if p.components()
                .any(|c| c.as_os_str().to_str() == Some("target"))
            {
                return false;
            }
            let key = p.canonicalize().unwrap_or_else(|_| p.clone());
            std::fs::read_to_string(p).ok() != self.read.get(&key).cloned()
        })
    }
}

impl BackgroundTask for MavenSync {
    fn start(&mut self, waker: Waker) {
        self.spawn(waker);
    }

    fn poll(&mut self, tree: &mut WidgetTree) -> Option<String> {
        let mut result = None;
        while let Some(msg) = self.rx.as_ref().and_then(|rx| rx.try_recv().ok()) {
            match msg {
                SyncMsg::Event(e) => self.events.push(e),
                SyncMsg::Done(r) => {
                    result = Some(r);
                    self.rx = None;
                }
            }
        }
        if let Some(r) = result {
            let r = r.map(|(projects, read)| {
                self.read = read;
                projects
            });
            *self.view.projects.borrow_mut() = Some(r);
            self.view.dirty.set(true);
        }
        window::sync(tree, &self.view);
        None
    }

    fn take_opens(&mut self) -> Vec<PathBuf> {
        std::mem::take(&mut *self.view.opens.borrow_mut())
    }

    /// Phases and goals double-clicked in the window, run with the Maven
    /// type (named as IntelliJ names them: `core [test]`).
    fn take_runs(&mut self) -> Vec<RunRequest> {
        std::mem::take(&mut *self.view.runs.borrow_mut())
            .into_iter()
            .map(|(name, args)| RunRequest {
                kind: "maven".into(),
                name,
                values: oxide_workbench::run_configs::Values::from([
                    ("args".to_string(), args),
                    (
                        oxide_workbench::run_configs::CWD.to_string(),
                        self.root.to_string_lossy().into_owned(),
                    ),
                ]),
            })
            .collect()
    }

    fn build_events(&mut self) -> Vec<BuildEvent> {
        std::mem::take(&mut self.events)
    }

    fn progress(&self) -> Option<TaskProgress> {
        self.rx.is_some().then(|| TaskProgress {
            title: "Reloading Maven projects".into(),
            detail: None,
            fraction: None,
        })
    }

    fn settings_changed(&mut self, settings: &Settings) {
        self.sync_on_change = settings.bool("maven.sync_on_change");
    }

    fn files_changed(&mut self, paths: &[PathBuf], waker: &Waker) {
        if self.sync_on_change && self.build_changed(paths) {
            self.spawn(waker.clone());
        }
    }

    fn perform(&mut self, action: &Action, waker: &Waker) -> bool {
        if *action == SYNC {
            self.spawn(waker.clone());
            return true;
        }
        if *action == SYNC_STOP {
            self.cancel.store(true, Ordering::Relaxed);
            return self.rx.is_some();
        }
        false
    }
}

#[cfg(test)]
mod tests;
