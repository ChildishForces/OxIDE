//! Docker's run configurations (ADR 0011, D-898), as RustRover's:
//!
//! - **Docker Compose:** `docker compose up` for a Compose file, all its
//!   services or some, in the Run window (Stop stops them). A ▶ on a
//!   Compose file's `services:` line, and on each service.
//! - **Dockerfile:** build an image from a Dockerfile (`docker build`),
//!   then, if asked, run a container from it. A ▶ on a Dockerfile's first
//!   `FROM`.
//! - **Docker Image:** a container from an image (`docker run`), its output
//!   in the Run window.
//!
//! The `docker` program is the Docker settings' (the tooling keeps it,
//! [`set_program`]), else the one on the `PATH`.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use oxide_workbench::language::{Runnable, RunnableKind};
use oxide_workbench::profile::RunConfig;
use oxide_workbench::run_configs::{CWD, ConfigField, ConfigType, FieldKind, Values, folder};

use crate::tooling::docker::cli;

static PROGRAM: Mutex<Option<(PathBuf, String)>> = Mutex::new(None);

/// The `docker` program and context the settings name (the tooling calls
/// it when they change).
pub fn set_program(program: Option<PathBuf>, context: &str) {
    *PROGRAM.lock().unwrap_or_else(|e| e.into_inner()) = program.map(|p| (p, context.to_string()));
}

/// `docker` and the arguments every command starts with (the context).
fn docker() -> (String, Vec<String>) {
    let set = PROGRAM.lock().unwrap_or_else(|e| e.into_inner()).clone();
    match set {
        Some((p, ctx)) => {
            let mut a = Vec::new();
            if !ctx.is_empty() {
                a.extend(["--context".to_string(), ctx]);
            }
            (p.display().to_string(), a)
        }
        None => (
            cli::find("").map_or_else(|| "docker".into(), |p| p.display().to_string()),
            Vec::new(),
        ),
    }
}

/// Compose files' names (Compose's own list, and the `.override` ones).
pub fn is_compose(path: &Path) -> bool {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
    let stem = name
        .strip_suffix(".yaml")
        .or_else(|| name.strip_suffix(".yml"))
        .unwrap_or("");
    stem == "compose"
        || stem == "docker-compose"
        || stem.starts_with("compose.")
        || stem.starts_with("docker-compose.")
}

/// A Compose file's ▶s: on `services:` (all of them) and on each service.
pub fn compose_runnables(path: &Path, text: &str) -> Vec<Runnable> {
    if !is_compose(path) {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut in_services = false;
    let mut indent: Option<usize> = None;
    for (i, line) in text.lines().enumerate() {
        let trimmed = line.trim_end();
        if trimmed.is_empty() || trimmed.trim_start().starts_with('#') {
            continue;
        }
        let lead = line.len() - line.trim_start().len();
        if lead == 0 {
            in_services = trimmed == "services:";
            indent = None;
            if in_services {
                out.push(Runnable {
                    line: i,
                    kind: RunnableKind::Entry {
                        name: String::new(),
                    },
                });
            }
            continue;
        }
        if !in_services {
            continue;
        }
        // A service is a key at the first indent under `services:`.
        let at = *indent.get_or_insert(lead);
        if lead == at
            && let Some(name) = trimmed.trim_start().strip_suffix(':')
            && !name.contains(' ')
        {
            out.push(Runnable {
                line: i,
                kind: RunnableKind::Entry {
                    name: name.trim_matches(['"', '\'']).to_string(),
                },
            });
        }
    }
    out
}

/// A Dockerfile's ▶: on its first `FROM`.
pub fn dockerfile_runnables(_path: &Path, text: &str) -> Vec<Runnable> {
    text.lines()
        .position(|l| {
            l.trim_start()
                .get(..5)
                .is_some_and(|w| w.eq_ignore_ascii_case("from "))
        })
        .map(|line| Runnable {
            line,
            kind: RunnableKind::Main,
        })
        .into_iter()
        .collect()
}

const FILES: &str = "files";
const SERVICES: &str = "services";
const BUILD: &str = "build";
const DOCKERFILE: &str = "dockerfile";
const CONTEXT: &str = "context";
const TAG: &str = "tag";
const RUN: &str = "run";
const NAME: &str = "name";
const OPTIONS: &str = "options";
const IMAGE: &str = "image";
const COMMAND: &str = "command";

fn text(
    key: &'static str,
    title: &'static str,
    placeholder: &'static str,
    help: &'static str,
) -> ConfigField {
    ConfigField {
        key,
        title,
        kind: FieldKind::Text,
        default: "",
        placeholder,
        help,
    }
}

fn toggle(
    key: &'static str,
    title: &'static str,
    default: &'static str,
    help: &'static str,
) -> ConfigField {
    ConfigField {
        key,
        title,
        kind: FieldKind::Toggle,
        default,
        placeholder: "",
        help,
    }
}

fn get<'a>(v: &'a Values, key: &str) -> &'a str {
    v.get(key).map_or("", |s| s.trim())
}

fn on(v: &Values, key: &str) -> bool {
    get(v, key) == "true"
}

/// A configuration type's fields left to its defaults.
fn base(
    id: &'static str,
    name: &'static str,
    fields: Vec<ConfigField>,
    command: fn(&Path, &Values) -> Result<RunConfig, String>,
) -> ConfigType {
    ConfigType {
        id,
        name,
        icon: None,
        fields,
        command: Box::new(command),
        debug: None,
        runnables: None,
        upgrade: None,
        detect: None,
        tests: None,
        for_tests: None,
        test_id: None,
        destination: None,
        build: None,
        coverage: None,
    }
}

/// Docker Compose: `docker compose -f … up [--build] [services]`.
pub fn compose_type() -> ConfigType {
    let mut t = base(
        "docker-compose",
        "Docker Compose",
        vec![
            text(
                FILES,
                "Compose files",
                "compose.yaml",
                "Comma-separated, relative to the project; later files override earlier ones",
            ),
            text(
                SERVICES,
                "Services",
                "All of them",
                "Space-separated service names",
            ),
            toggle(
                BUILD,
                "Build images first",
                "false",
                "`--build`: images rebuilt before starting",
            ),
            text(CWD, "Working directory", "The Compose file's folder", ""),
        ],
        compose_command,
    );
    t.runnables = Some((
        "compose",
        Box::new(|file, r| {
            let RunnableKind::Entry { name } = &r.kind else {
                return None;
            };
            let file_name = file.file_name()?.to_string_lossy().into_owned();
            let dir = file.parent()?.to_string_lossy().into_owned();
            let title = if name.is_empty() {
                format!("{file_name}: Compose Deployment")
            } else {
                format!("{file_name}: {name}")
            };
            Some((
                title,
                Values::from([
                    (FILES.to_string(), file.to_string_lossy().into_owned()),
                    (SERVICES.to_string(), name.clone()),
                    (BUILD.to_string(), "false".to_string()),
                    (CWD.to_string(), dir),
                ]),
            ))
        }),
    ));
    t
}

fn compose_command(root: &Path, v: &Values) -> Result<RunConfig, String> {
    let files = cli::list(get(v, FILES));
    if files.is_empty() {
        return Err("No Compose file".into());
    }
    let (program, mut args) = docker();
    args.push("compose".into());
    for f in &files {
        args.extend(["-f".into(), root.join(f).display().to_string()]);
    }
    args.push("up".into());
    if on(v, BUILD) {
        args.push("--build".into());
    }
    let services = cli::words(get(v, SERVICES));
    args.extend(services.iter().cloned());
    let cwd = if get(v, CWD).is_empty() {
        root.join(&files[0])
            .parent()
            .map_or_else(|| root.to_path_buf(), Path::to_path_buf)
    } else {
        folder(root, v.get(CWD))
    };
    Ok(RunConfig {
        name: if services.is_empty() {
            "Compose Deployment".into()
        } else {
            services.join(" ")
        },
        program,
        args,
        cwd,
        env: Vec::new(),
        terminal: false,
        input: None,
        task: None,
    })
}

/// Dockerfile: `docker build -t tag -f file context`, then `docker run`.
pub fn dockerfile_type() -> ConfigType {
    let mut t = base(
        "dockerfile",
        "Dockerfile",
        vec![
            text(
                DOCKERFILE,
                "Dockerfile",
                "Dockerfile",
                "Relative to the project",
            ),
            text(
                CONTEXT,
                "Context folder",
                "The Dockerfile's folder",
                "What the build can copy from",
            ),
            text(
                TAG,
                "Image tag",
                "Docker leaves it untagged if empty",
                "e.g. my-app:dev",
            ),
            toggle(RUN, "Run a container after building", "true", ""),
            text(NAME, "Container name", "Docker picks one if empty", ""),
            text(
                OPTIONS,
                "Run options",
                "-p 8080:80 -e KEY=value",
                "Added to `docker run`",
            ),
        ],
        dockerfile_command,
    );
    t.runnables = Some((
        "dockerfile",
        Box::new(|file, r| {
            if r.kind != RunnableKind::Main {
                return None;
            }
            let name = file.file_name()?.to_string_lossy().into_owned();
            let dir = file.parent()?;
            let folder = dir
                .file_name()
                .map_or_else(|| "app".into(), |n| n.to_string_lossy().to_lowercase());
            Some((
                name,
                Values::from([
                    (DOCKERFILE.to_string(), file.to_string_lossy().into_owned()),
                    (CONTEXT.to_string(), dir.to_string_lossy().into_owned()),
                    (TAG.to_string(), format!("{}:dev", folder.replace(' ', "-"))),
                    (RUN.to_string(), "true".to_string()),
                    (NAME.to_string(), String::new()),
                    (OPTIONS.to_string(), String::new()),
                ]),
            ))
        }),
    ));
    t
}

/// The command lines a Dockerfile configuration runs: the build, then the
/// container (if asked).
pub fn dockerfile_lines(root: &Path, v: &Values) -> Result<Vec<Vec<String>>, String> {
    let file = get(v, DOCKERFILE);
    if file.is_empty() {
        return Err("No Dockerfile".into());
    }
    let file = root.join(file);
    let context = if get(v, CONTEXT).is_empty() {
        file.parent()
            .map_or_else(|| root.to_path_buf(), Path::to_path_buf)
    } else {
        root.join(get(v, CONTEXT))
    };
    let tag = get(v, TAG).to_string();
    let mut build = vec!["build".to_string()];
    if !tag.is_empty() {
        build.extend(["-t".into(), tag.clone()]);
    }
    build.extend([
        "-f".into(),
        file.display().to_string(),
        context.display().to_string(),
    ]);
    let mut lines = vec![build];
    if on(v, RUN) {
        if tag.is_empty() {
            return Err("Running the image needs a tag".into());
        }
        let mut run = vec!["run".to_string(), "--rm".into()];
        if !get(v, NAME).is_empty() {
            run.extend(["--name".into(), get(v, NAME).to_string()]);
        }
        run.extend(cli::words(get(v, OPTIONS)));
        run.push(tag);
        lines.push(run);
    }
    Ok(lines)
}

/// Shell-quote one word for `sh -c`.
fn quote(w: &str) -> String {
    if !w.is_empty()
        && w.chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_./:=@,+".contains(c))
    {
        w.to_string()
    } else {
        format!("'{}'", w.replace('\'', "'\\''"))
    }
}

fn dockerfile_command(root: &Path, v: &Values) -> Result<RunConfig, String> {
    let lines = dockerfile_lines(root, v)?;
    let (program, pre) = docker();
    let name = Path::new(get(v, DOCKERFILE))
        .file_name()
        .map_or_else(|| "Dockerfile".into(), |n| n.to_string_lossy().into_owned());
    if lines.len() == 1 {
        let mut args = pre;
        args.extend(lines[0].iter().cloned());
        return Ok(RunConfig {
            name,
            program,
            args,
            cwd: root.to_path_buf(),
            env: Vec::new(),
            terminal: false,
            input: None,
            task: None,
        });
    }
    // Build, then run: one after the other, the run only if the build
    // worked (`exec`, so Stop reaches the container's `docker run`).
    let line = |l: &Vec<String>| {
        std::iter::once(quote(&program))
            .chain(pre.iter().map(|w| quote(w)))
            .chain(l.iter().map(|w| quote(w)))
            .collect::<Vec<_>>()
            .join(" ")
    };
    let script = format!("{} && exec {}", line(&lines[0]), line(&lines[1]));
    Ok(RunConfig {
        name,
        program: "/bin/sh".into(),
        args: vec!["-c".into(), script],
        cwd: root.to_path_buf(),
        env: Vec::new(),
        terminal: false,
        input: None,
        task: None,
    })
}

/// Docker Image: `docker run --rm [options] image [command]`.
pub fn image_type() -> ConfigType {
    base(
        "docker-image",
        "Docker Image",
        vec![
            text(
                IMAGE,
                "Image",
                "nginx:latest",
                "Pulled first if it isn't here",
            ),
            text(NAME, "Container name", "Docker picks one if empty", ""),
            text(
                OPTIONS,
                "Run options",
                "-p 8080:80 -e KEY=value -v /src:/app",
                "Added to `docker run`",
            ),
            text(COMMAND, "Command", "The image's own if empty", ""),
        ],
        image_command,
    )
}

fn image_command(root: &Path, v: &Values) -> Result<RunConfig, String> {
    let image = get(v, IMAGE);
    if image.is_empty() {
        return Err("No image".into());
    }
    let (program, mut args) = docker();
    args.extend(["run".into(), "--rm".into()]);
    if !get(v, NAME).is_empty() {
        args.extend(["--name".into(), get(v, NAME).to_string()]);
    }
    args.extend(cli::words(get(v, OPTIONS)));
    args.push(image.to_string());
    args.extend(cli::words(get(v, COMMAND)));
    Ok(RunConfig {
        name: image.to_string(),
        program,
        args,
        cwd: root.to_path_buf(),
        env: Vec::new(),
        terminal: false,
        input: None,
        task: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compose_files_and_their_markers() {
        assert!(is_compose(Path::new("/p/compose.yaml")));
        assert!(is_compose(Path::new("/p/docker-compose.override.yml")));
        assert!(!is_compose(Path::new("/p/config.yaml")));
        let text = "name: app\nservices:\n  web:\n    image: nginx\n    ports:\n      - \"8080:80\"\n  db:\n    image: postgres\nvolumes:\n  data:\n";
        let r = compose_runnables(Path::new("/p/compose.yaml"), text);
        let got: Vec<(usize, String)> = r
            .iter()
            .map(|r| match &r.kind {
                RunnableKind::Entry { name } => (r.line, name.clone()),
                _ => (r.line, "?".into()),
            })
            .collect();
        assert_eq!(
            got,
            [(1, String::new()), (2, "web".into()), (6, "db".into())]
        );
        assert!(compose_runnables(Path::new("/p/config.yaml"), text).is_empty());
        set_program(Some(PathBuf::from("/usr/bin/docker")), "remote");
        let c = compose_command(
            Path::new("/p"),
            &Values::from([
                (FILES.into(), "compose.yaml".into()),
                (SERVICES.into(), "web db".into()),
                (BUILD.into(), "true".into()),
            ]),
        )
        .unwrap();
        assert_eq!(c.program, "/usr/bin/docker");
        assert_eq!(
            c.args,
            [
                "--context",
                "remote",
                "compose",
                "-f",
                "/p/compose.yaml",
                "up",
                "--build",
                "web",
                "db"
            ]
        );
        assert_eq!(c.cwd, Path::new("/p"));
        set_program(None, "");
    }

    #[test]
    fn dockerfile_and_image() {
        assert_eq!(
            dockerfile_runnables(
                Path::new("/p/Dockerfile"),
                "# syntax=docker/dockerfile:1\nFROM rust:1 AS build\nFROM alpine\n"
            )
            .iter()
            .map(|r| r.line)
            .collect::<Vec<_>>(),
            [1]
        );
        let v = Values::from([
            (DOCKERFILE.into(), "app/Dockerfile".into()),
            (TAG.into(), "app:dev".into()),
            (RUN.into(), "true".into()),
            (OPTIONS.into(), "-p 8080:80".into()),
        ]);
        let lines = dockerfile_lines(Path::new("/p"), &v).unwrap();
        assert_eq!(
            lines[0],
            [
                "build",
                "-t",
                "app:dev",
                "-f",
                "/p/app/Dockerfile",
                "/p/app"
            ]
        );
        assert_eq!(lines[1], ["run", "--rm", "-p", "8080:80", "app:dev"]);
        let c = dockerfile_command(Path::new("/p"), &v).unwrap();
        assert_eq!(c.program, "/bin/sh");
        assert!(c.args[1].contains(" && exec "), "{}", c.args[1]);
        let mut no_tag = v.clone();
        no_tag.insert(TAG.into(), String::new());
        assert!(dockerfile_lines(Path::new("/p"), &no_tag).is_err());
        no_tag.insert(RUN.into(), "false".into());
        assert_eq!(dockerfile_lines(Path::new("/p"), &no_tag).unwrap().len(), 1);
        let c = image_command(
            Path::new("/p"),
            &Values::from([
                (IMAGE.into(), "alpine:3".into()),
                (OPTIONS.into(), "-e A=1".into()),
                (COMMAND.into(), "echo 'hi there'".into()),
            ]),
        )
        .unwrap();
        assert!(c.args.ends_with(&[
            "run".into(),
            "--rm".into(),
            "-e".into(),
            "A=1".into(),
            "alpine:3".into(),
            "echo".into(),
            "hi there".into()
        ]));
        assert_eq!(quote("it's"), r"'it'\''s'");
    }
}
