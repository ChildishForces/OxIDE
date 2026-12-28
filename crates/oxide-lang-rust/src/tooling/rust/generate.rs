//! New Project's custom templates (S22): RustRover's cargo-generate
//! templates from a Git repository (or a folder), made by the user's own
//! `cargo generate`, which New Project offers to install when it isn't.

use std::path::Path;
use std::sync::{Arc, Mutex};

use oxide_workbench::language::{GenerateRequest, ProjectTemplate, TemplateAction, TemplateField};

type Waker = Arc<dyn Fn() + Send + Sync>;

/// The template.
pub fn template() -> ProjectTemplate {
    ProjectTemplate {
        group: "Rust",
        name: "Custom template (cargo-generate)",
        description: "A project from a cargo-generate template: a Git repository's URL, or a folder.",
        files: |_| Vec::new(),
        details: Some(details),
        actions: vec![TemplateAction {
            title: "Install cargo-generate",
            shown: || matches!(found(), Some(Found::Missing)),
            run: install,
        }],
        fields: vec![
            TemplateField {
                label: "Template repository",
                placeholder: "https://github.com/rust-github/template",
                required: true,
            },
            TemplateField {
                label: "Branch",
                placeholder: "The default branch",
                required: false,
            },
            TemplateField {
                label: "Subfolder",
                placeholder: "The repository's top",
                required: false,
            },
            TemplateField {
                label: "Values",
                placeholder: "name=value …, for the template's questions",
                required: false,
            },
        ],
        generate: Some(generate),
    }
}

/// What's known of cargo-generate.
#[derive(Clone, Debug, PartialEq)]
enum Found {
    Looking,
    Version(String),
    Missing,
    /// Being installed, or how that went.
    Installing,
    Failed(String),
}

fn state() -> &'static Mutex<Option<Found>> {
    static S: std::sync::OnceLock<Mutex<Option<Found>>> = std::sync::OnceLock::new();
    S.get_or_init(Mutex::default)
}

/// What's known now (never waits).
fn found() -> Option<Found> {
    state().lock().ok().and_then(|s| s.clone())
}

fn set(f: Found) {
    if let Ok(mut s) = state().lock() {
        *s = Some(f);
    }
}

/// cargo-generate's version, from `cargo generate --version`.
fn version() -> Option<String> {
    let o = std::process::Command::new("cargo")
        .args(["generate", "--version"])
        .stdin(std::process::Stdio::null())
        .output()
        .ok()?;
    // "cargo generate-generate 0.26.0": the version alone.
    let text = String::from_utf8_lossy(&o.stdout);
    let v = text.split_whitespace().last()?.to_string();
    o.status.success().then_some(v)
}

/// Look for it on a thread, once.
fn look(wake: Waker) {
    set(Found::Looking);
    let _ = std::thread::Builder::new()
        .name("cargo-generate".into())
        .spawn(move || {
            set(version().map_or(Found::Missing, Found::Version));
            wake();
        });
}

/// New Project's lines under the template.
fn details(wake: Waker) -> Option<Vec<(String, String)>> {
    let f = match found() {
        None => {
            look(wake);
            return None;
        }
        Some(Found::Looking) => return None,
        Some(f) => f,
    };
    Some(vec![(
        "cargo-generate".into(),
        match f {
            Found::Looking => unreachable!(),
            Found::Version(v) => v,
            Found::Missing => {
                "not installed: Install cargo-generate runs cargo install cargo-generate".into()
            }
            Found::Installing => "installing (cargo install cargo-generate)…".into(),
            Found::Failed(e) => format!("install failed: {e}"),
        },
    )])
}

/// Install cargo-generate (the button, pressed): `cargo install`.
fn install(wake: Waker) {
    set(Found::Installing);
    wake();
    let _ = std::thread::Builder::new()
        .name("cargo-generate".into())
        .spawn(move || {
            let o = std::process::Command::new("cargo")
                .args(["install", "cargo-generate"])
                .stdin(std::process::Stdio::null())
                .output();
            set(match o {
                Ok(o) if o.status.success() => version().map_or(Found::Missing, Found::Version),
                Ok(o) => Found::Failed(last_line(&o.stderr)),
                Err(e) => Found::Failed(e.to_string()),
            });
            wake();
        });
}

fn last_line(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    text.lines()
        .rev()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("it failed")
        .to_string()
}

/// `cargo generate`'s arguments for `r`: its repository (a folder by
/// `--path`), branch and subfolder, into the project's folder as New
/// Project names it (`--init`, made first) with the package named from
/// it as the other templates name theirs, no questions (`--silent`: the
/// values given, else the template's defaults), and no repository (New
/// Project makes it).
pub fn arguments(r: &GenerateRequest) -> Vec<String> {
    let value = |i: usize| r.values.get(i).map(|v| v.trim()).unwrap_or_default();
    let source = value(0);
    let mut args: Vec<String> = vec!["generate".into()];
    if Path::new(source).is_dir() {
        args.extend(["--path".into(), source.into()]);
    } else {
        args.extend(["--git".into(), source.into()]);
        if !value(1).is_empty() {
            args.extend(["--branch".into(), value(1).into()]);
        }
    }
    args.extend([
        "--name".into(),
        crate::templates::package_name(&r.name),
        "--destination".into(),
        r.dir.display().to_string(),
        "--init".into(),
        "--silent".into(),
        "--vcs".into(),
        "none".into(),
    ]);
    for d in value(3).split_whitespace() {
        args.extend(["--define".into(), d.into()]);
    }
    if !value(2).is_empty() {
        args.push(value(2).into());
    }
    args
}

/// Make the project (on New Project's thread).
fn generate(r: &GenerateRequest) -> Result<(), String> {
    if matches!(found(), Some(Found::Missing | Found::Failed(_))) {
        return Err("cargo-generate isn't installed: press Install cargo-generate".into());
    }
    let made = !r.dir.exists();
    std::fs::create_dir_all(&r.dir).map_err(|e| format!("Can't make {}: {e}", r.dir.display()))?;
    // A failure leaves no half-made folder of ours behind.
    let undo = |e: String| {
        if made {
            let _ = std::fs::remove_dir_all(&r.dir);
        }
        e
    };
    let o = std::process::Command::new("cargo")
        .args(arguments(r))
        .current_dir(&r.dir)
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| undo(format!("Can't run cargo generate: {e}")))?;
    if !o.status.success() {
        return Err(undo(format!(
            "cargo generate failed: {}",
            last_line(&o.stderr)
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(values: &[&str]) -> GenerateRequest {
        GenerateRequest {
            location: "/work".into(),
            dir: "/work/My App".into(),
            name: "My App".into(),
            values: values.iter().map(|v| v.to_string()).collect(),
        }
    }

    #[test]
    fn arguments_for_a_repository() {
        assert_eq!(
            arguments(&request(&[
                "https://github.com/a/t",
                "dev",
                "web",
                "x=1 y=two"
            ])),
            [
                "generate",
                "--git",
                "https://github.com/a/t",
                "--branch",
                "dev",
                "--name",
                "my-app",
                "--destination",
                "/work/My App",
                "--init",
                "--silent",
                "--vcs",
                "none",
                "--define",
                "x=1",
                "--define",
                "y=two",
                "web"
            ]
        );
        assert_eq!(
            arguments(&request(&["https://github.com/a/t", "", "", ""])),
            [
                "generate",
                "--git",
                "https://github.com/a/t",
                "--name",
                "my-app",
                "--destination",
                "/work/My App",
                "--init",
                "--silent",
                "--vcs",
                "none"
            ]
        );
    }

    #[test]
    fn a_folder_is_a_path() {
        let dir = std::env::temp_dir();
        let a = arguments(&request(&[&dir.display().to_string()]));
        assert_eq!(a[1], "--path");
    }

    #[test]
    fn the_template_asks_for_its_repository() {
        let t = template();
        assert!(t.generate.is_some());
        assert_eq!(t.fields.len(), 4);
        assert!(t.fields[0].required && !t.fields[1].required);
    }

    /// A real run, from a template folder, where cargo-generate is
    /// installed (skipped elsewhere).
    #[test]
    fn makes_a_project_from_a_folder() {
        if version().is_none() {
            return;
        }
        let base = std::env::temp_dir().join(format!(
            "oxide-cg-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&base);
        let tpl = base.join("tpl");
        std::fs::create_dir_all(tpl.join("src")).unwrap();
        std::fs::write(
            tpl.join("Cargo.toml"),
            "[package]\nname = \"{{project-name}}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n# {{who}}\n",
        )
        .unwrap();
        std::fs::write(tpl.join("src/main.rs"), "fn main() {}\n").unwrap();
        std::fs::write(
            tpl.join("cargo-generate.toml"),
            "[placeholders.who]\ntype = \"string\"\nprompt = \"Who?\"\ndefault = \"nobody\"\n",
        )
        .unwrap();
        let r = GenerateRequest {
            location: base.clone(),
            dir: base.join("My App"),
            name: "My App".into(),
            values: vec![
                tpl.display().to_string(),
                String::new(),
                String::new(),
                "who=someone".into(),
            ],
        };
        generate(&r).unwrap();
        let m = std::fs::read_to_string(base.join("My App/Cargo.toml")).unwrap();
        assert!(
            m.contains("name = \"my-app\"") && m.contains("# someone"),
            "{m}"
        );
        // A template that isn't there: the folder isn't left behind.
        let bad = GenerateRequest {
            dir: base.join("Other"),
            values: vec![base.join("nowhere").display().to_string()],
            ..r
        };
        assert!(generate(&bad).is_err());
        assert!(!base.join("Other").exists());
        let _ = std::fs::remove_dir_all(&base);
    }
}
