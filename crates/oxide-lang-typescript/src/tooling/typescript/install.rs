//! Installing a project's packages (S19, IntelliJ's): a `package.json`
//! whose dependencies aren't installed offers `npm install` (or the
//! project's manager's), and an import of a package that has no type
//! declarations offers `@types/…`. Both run in the Build window's
//! Packages tab, the editors' notices asked again after.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use oxide_ui::kit::Action;
use oxide_workbench::profile::{BuildEvent, Notice, NoticeLink, OutputKind};

/// Install Dependencies, and Install `@types/<name>` (its prefix).
pub const INSTALL: Action = Action::new("javascript.installDependencies");
pub const INSTALL_TYPES: &str = "javascript.installTypes:";

/// Bumped when an install ends: the notices are asked again.
static GENERATION: AtomicU64 = AtomicU64::new(0);

pub fn generation() -> u64 {
    GENERATION.load(Ordering::Relaxed)
}

/// Whether `pkg`'s folder has dependencies to install that aren't.
fn needs_install(dir: &Path) -> bool {
    let Ok(text) = std::fs::read_to_string(dir.join("package.json")) else {
        return false;
    };
    let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) else {
        return false;
    };
    let any = ["dependencies", "devDependencies"]
        .iter()
        .any(|k| v[k].as_object().is_some_and(|o| !o.is_empty()));
    any && !dir.join("node_modules").is_dir()
}

/// The bare packages `text` imports (`import x from "pkg"`,
/// `require("pkg/sub")`, `from "@scope/pkg"`): their names.
pub fn imported(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for marker in ["from ", "require(", "import("] {
        for (i, _) in text.match_indices(marker) {
            let rest = text[i + marker.len()..].trim_start();
            let Some(q) = rest.chars().next().filter(|c| *c == '"' || *c == '\'') else {
                continue;
            };
            let spec = rest[1..].split(q).next().unwrap_or("");
            if spec.starts_with('.')
                || spec.starts_with('/')
                || spec.contains(':')
                || spec.is_empty()
            {
                continue;
            }
            let mut parts = spec.split('/');
            let name = match parts.next() {
                Some(s) if s.starts_with('@') => format!("{s}/{}", parts.next().unwrap_or("")),
                Some(s) => s.to_string(),
                None => continue,
            };
            if !out.contains(&name) {
                out.push(name);
            }
        }
    }
    out
}

/// Whether installed package `name` (in `modules`) comes without types
/// and has no `@types` package: what TypeScript's "Could not find a
/// declaration file" (TS7016) is about.
fn lacks_types(modules: &Path, name: &str) -> bool {
    let dir = modules.join(name);
    let Ok(text) = std::fs::read_to_string(dir.join("package.json")) else {
        return false;
    };
    let v: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
    let typed = v.get("types").is_some()
        || v.get("typings").is_some()
        || v["exports"].to_string().contains("\"types\"")
        || dir.join("index.d.ts").is_file();
    !typed && !modules.join(types_package(name)).is_dir()
}

/// `@types/x` for `x`, `@types/scope__x` for `@scope/x`.
pub fn types_package(name: &str) -> String {
    match name.strip_prefix('@') {
        Some(scoped) => format!("@types/{}", scoped.replacen('/', "__", 1)),
        None => format!("@types/{name}"),
    }
}

/// The notice over `file`'s editor, if one applies.
pub fn notice(root: &Path, file: &Path) -> Option<Notice> {
    let name = file.file_name()?.to_string_lossy();
    if name == "package.json" {
        let dir = file.parent()?;
        if needs_install(dir) {
            let m = crate::packages::chosen(root);
            let (program, args) = m.install();
            return Some(Notice {
                text: "This package's dependencies aren't installed.".into(),
                links: vec![(
                    format!("Run '{program} {}'", args.join(" ")),
                    NoticeLink::Action(INSTALL),
                )],
                warning: false,
            });
        }
        return None;
    }
    let ext = file.extension()?.to_str()?;
    if !matches!(ext, "ts" | "tsx" | "mts" | "cts") {
        return None;
    }
    // The nearest node_modules above the file.
    let modules = file
        .ancestors()
        .skip(1)
        .take_while(|d| d.starts_with(root))
        .map(|d| d.join("node_modules"))
        .find(|d| d.is_dir())?;
    let text = std::fs::read_to_string(file).ok()?;
    let missing = imported(&text)
        .into_iter()
        .find(|n| lacks_types(&modules, n))?;
    let types = types_package(&missing);
    Some(Notice {
        text: format!("'{missing}' has no type declarations."),
        links: vec![(
            format!("Install {types}"),
            NoticeLink::Action(Action(format!("{INSTALL_TYPES}{types}").into())),
        )],
        warning: false,
    })
}

/// Runs the installs in the Build window.
pub struct InstallTask {
    root: PathBuf,
    rx: Option<std::sync::mpsc::Receiver<BuildEvent>>,
    events: Vec<BuildEvent>,
}

impl InstallTask {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            rx: None,
            events: Vec::new(),
        }
    }

    fn spawn(
        &mut self,
        title: String,
        program: &'static str,
        args: Vec<String>,
        waker: oxide_ui::Waker,
    ) {
        let (tx, rx) = std::sync::mpsc::channel();
        let root = self.root.clone();
        let _ = std::thread::Builder::new()
            .name("js-install".into())
            .spawn(move || {
                let send = |e: BuildEvent| {
                    let _ = tx.send(e);
                    waker.wake();
                };
                send(BuildEvent::Started {
                    view: "Packages".into(),
                    title: title.clone(),
                    rerun: None,
                    stop: None,
                });
                send(BuildEvent::Step { id: 1, title });
                send(BuildEvent::Output {
                    text: format!("{program} {}\n", args.join(" ")),
                    kind: OutputKind::Command,
                });
                let t = std::time::Instant::now();
                let out = std::process::Command::new(program)
                    .args(&args)
                    .current_dir(&root)
                    .output();
                let ok = matches!(&out, Ok(o) if o.status.success());
                match &out {
                    Ok(o) => {
                        for (bytes, kind) in
                            [(&o.stdout, OutputKind::Out), (&o.stderr, OutputKind::Err)]
                        {
                            let text = String::from_utf8_lossy(bytes);
                            if !text.is_empty() {
                                send(BuildEvent::Output {
                                    text: text.into_owned(),
                                    kind,
                                });
                            }
                        }
                    }
                    Err(e) => send(BuildEvent::Output {
                        text: format!("can't run {program}: {e}\n"),
                        kind: OutputKind::Err,
                    }),
                }
                send(BuildEvent::StepDone {
                    id: 1,
                    ok,
                    ms: t.elapsed().as_secs_f32() * 1000.0,
                });
                GENERATION.fetch_add(1, Ordering::Relaxed);
                send(BuildEvent::Finished {
                    ok,
                    message: (!ok).then(|| format!("{program} failed")),
                });
            });
        self.rx = Some(rx);
    }
}

impl oxide_workbench::profile::BackgroundTask for InstallTask {
    fn start(&mut self, _waker: oxide_ui::Waker) {}

    fn poll(&mut self, _tree: &mut oxide_ui::kit::WidgetTree) -> Option<String> {
        while let Some(e) = self.rx.as_ref().and_then(|rx| rx.try_recv().ok()) {
            let done = matches!(e, BuildEvent::Finished { .. });
            self.events.push(e);
            if done {
                self.rx = None;
            }
        }
        None
    }

    fn build_events(&mut self) -> Vec<BuildEvent> {
        std::mem::take(&mut self.events)
    }

    fn perform(&mut self, action: &Action, waker: &oxide_ui::Waker) -> bool {
        let m = crate::packages::chosen(&self.root);
        if *action == INSTALL {
            let (program, args) = m.install();
            self.spawn("Install dependencies".into(), program, args, waker.clone());
            return true;
        }
        if let Some(types) = action.as_str().strip_prefix(INSTALL_TYPES) {
            let (program, args) = m.add_dev(types);
            self.spawn(format!("Install {types}"), program, args, waker.clone());
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn imports_and_their_types() {
        let text = "import x from 'lodash';\nimport { a } from \"@scope/pkg/sub\";\nconst y = require('./local');\nimport fs from 'node:fs';\n";
        assert_eq!(imported(text), ["lodash", "@scope/pkg"]);
        assert_eq!(types_package("lodash"), "@types/lodash");
        assert_eq!(types_package("@scope/pkg"), "@types/scope__pkg");
        let dir = std::env::temp_dir().join(format!("oxide-js-install-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let modules = dir.join("node_modules");
        std::fs::create_dir_all(modules.join("lodash")).unwrap();
        std::fs::create_dir_all(modules.join("typed")).unwrap();
        std::fs::write(modules.join("lodash/package.json"), "{\"main\":\"x.js\"}").unwrap();
        std::fs::write(modules.join("typed/package.json"), "{\"types\":\"x.d.ts\"}").unwrap();
        assert!(lacks_types(&modules, "lodash"));
        assert!(!lacks_types(&modules, "typed"));
        std::fs::create_dir_all(modules.join("@types/lodash")).unwrap();
        assert!(!lacks_types(&modules, "lodash"), "its @types is there");
        // package.json with dependencies and no node_modules: install.
        let pkg = dir.join("app");
        std::fs::create_dir_all(&pkg).unwrap();
        std::fs::write(pkg.join("package.json"), "{\"dependencies\":{\"a\":\"1\"}}").unwrap();
        let n = notice(&dir, &pkg.join("package.json")).unwrap();
        assert!(n.links[0].0.contains("install"));
        std::fs::create_dir_all(pkg.join("node_modules")).unwrap();
        assert!(notice(&dir, &pkg.join("package.json")).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
