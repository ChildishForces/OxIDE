//! Fetching programs with the user's package manager (D-408): a language
//! server or agent that isn't installed is fetched and run from npm's
//! registry, as `npx` does, through the package manager chosen in
//! Settings ▸ Languages & Frameworks ▸ JavaScript Runtime ▸ Engine.
//!
//! - **Automatic** goes by the project's lockfile (`pnpm-lock.yaml`,
//!   `bun.lock`/`bun.lockb`, `yarn.lock`, `package-lock.json`), else npm.
//! - **A manager that isn't installed** gives way to one that is (npm,
//!   pnpm, Bun, Yarn, in that order), so a server still starts.
//! - **The commands:** `npx -y --package=<pkg> <bin>`, `pnpm
//!   --package=<pkg> dlx <bin>`, `yarn dlx -p <pkg> <bin>` (Yarn 2 and
//!   later; Yarn 1 has no `dlx`) and `bunx --package <pkg> <bin>`, each
//!   then the program's arguments.
//!
//! This only builds the command line; the platform runs it (language
//! crates run no tools, D-174). It's a language's, not the JavaScript
//! profile's, so it holds in every project: a Python project's pyright
//! is fetched the same way.

use std::path::{Path, PathBuf};
use std::sync::RwLock;

use oxide_workbench::agents::{AgentCommand, Fetch, command_at, find_program_in};
use oxide_workbench::language::LanguageServer;
use oxide_workbench::settings::{SettingDef, Settings};

pub const KEY: &str = "javascript.package_manager";
const PAGE: &str = "Languages & Frameworks/JavaScript Runtime";

/// The package managers, by their setting value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Manager {
    Npm,
    Pnpm,
    Yarn,
    Bun,
}

impl Manager {
    fn of(value: &str) -> Option<Manager> {
        Some(match value {
            "npm" => Manager::Npm,
            "pnpm" => Manager::Pnpm,
            "yarn" => Manager::Yarn,
            "bun" => Manager::Bun,
            _ => return None,
        })
    }

    /// The program that fetches and runs a package.
    fn runner(self) -> &'static str {
        match self {
            Manager::Npm => "npx",
            Manager::Pnpm => "pnpm",
            Manager::Yarn => "yarn",
            Manager::Bun => "bunx",
        }
    }

    /// Its arguments before the program's own.
    fn fetch_args(self, fetch: &Fetch) -> Vec<String> {
        let pkg = fetch.package.to_string();
        let bin = fetch.bin.map(str::to_string);
        match (self, bin) {
            (Manager::Npm, Some(b)) => vec!["-y".into(), format!("--package={pkg}"), b],
            (Manager::Npm, None) => vec!["-y".into(), pkg],
            (Manager::Pnpm, Some(b)) => vec![format!("--package={pkg}"), "dlx".into(), b],
            (Manager::Pnpm, None) => vec!["dlx".into(), pkg],
            (Manager::Yarn, Some(b)) => vec!["dlx".into(), "-p".into(), pkg, b],
            (Manager::Yarn, None) => vec!["dlx".into(), pkg],
            (Manager::Bun, Some(b)) => vec!["--package".into(), pkg, b],
            (Manager::Bun, None) => vec![pkg],
        }
    }
}

/// The setting's value, kept when settings change (`configure`).
static CHOICE: RwLock<String> = RwLock::new(String::new());

pub fn setting() -> SettingDef {
    SettingDef::choice(
        KEY,
        "Package manager",
        PAGE,
        &[
            ("auto", "Automatic"),
            ("npm", "npm"),
            ("pnpm", "pnpm"),
            ("yarn", "Yarn"),
            ("bun", "Bun"),
        ],
        "auto",
    )
    .help("Fetches and runs language servers and coding agents that aren't installed. Automatic: the project's lockfile's (pnpm, Bun, Yarn, npm), else npm. One that isn't installed gives way to one that is.")
    .per_project()
    .section("Engine")
}

/// Settings changed: keep the choice for [`fetch`].
pub fn configure(s: &Settings, _: &mut LanguageServer) {
    *CHOICE.write().unwrap_or_else(|e| e.into_inner()) = s.text(KEY);
}

/// The manager a project's lockfile names.
fn by_lockfile(root: &Path) -> Option<Manager> {
    root.ancestors().find_map(|d| {
        [
            ("pnpm-lock.yaml", Manager::Pnpm),
            ("bun.lock", Manager::Bun),
            ("bun.lockb", Manager::Bun),
            ("yarn.lock", Manager::Yarn),
            ("package-lock.json", Manager::Npm),
        ]
        .into_iter()
        .find(|(f, _)| d.join(f).is_file())
        .map(|(_, m)| m)
    })
}

/// The project's manager as chosen now (S19: installing its packages).
pub fn chosen(root: &Path) -> Manager {
    let choice = CHOICE.read().unwrap_or_else(|e| e.into_inner()).clone();
    wanted(&choice, Some(root))
}

impl Manager {
    /// The program and arguments that install a package's dependencies
    /// (S19).
    pub fn install(self) -> (&'static str, Vec<String>) {
        match self {
            Manager::Npm => ("npm", vec!["install".into()]),
            Manager::Pnpm => ("pnpm", vec!["install".into()]),
            Manager::Yarn => ("yarn", vec!["install".into()]),
            Manager::Bun => ("bun", vec!["install".into()]),
        }
    }

    /// The program and arguments that add `pkg` as a development
    /// dependency (S19: `@types/…`).
    pub fn add_dev(self, pkg: &str) -> (&'static str, Vec<String>) {
        match self {
            Manager::Npm => (
                "npm",
                vec!["install".into(), "--save-dev".into(), pkg.into()],
            ),
            Manager::Pnpm => ("pnpm", vec!["add".into(), "-D".into(), pkg.into()]),
            Manager::Yarn => ("yarn", vec!["add".into(), "-D".into(), pkg.into()]),
            Manager::Bun => ("bun", vec!["add".into(), "-d".into(), pkg.into()]),
        }
    }
}

/// Which manager to use: the chosen one, else the lockfile's, else npm.
pub fn wanted(choice: &str, root: Option<&Path>) -> Manager {
    Manager::of(choice)
        .or_else(|| root.and_then(by_lockfile))
        .unwrap_or(Manager::Npm)
}

/// The fetcher contributed to the platform (`LanguageContributions::fetcher`).
pub fn fetch(
    dirs: &[PathBuf],
    root: Option<&Path>,
    fetch: &Fetch,
) -> Option<Result<AgentCommand, String>> {
    let choice = CHOICE.read().unwrap_or_else(|e| e.into_inner()).clone();
    Some(command(dirs, wanted(&choice, root), fetch))
}

/// `fetch` run with `want`, or the first installed manager after it.
pub fn command(dirs: &[PathBuf], want: Manager, fetch: &Fetch) -> Result<AgentCommand, String> {
    let order = [Manager::Npm, Manager::Pnpm, Manager::Bun, Manager::Yarn];
    let (m, runner) = std::iter::once(want)
        .chain(order.into_iter().filter(|m| *m != want))
        .find_map(|m| find_program_in(dirs, m.runner()).map(|p| (m, p)))
        .ok_or("needs a JavaScript package manager (npm, pnpm, Bun or Yarn) to fetch it")?;
    let mut args = m.fetch_args(fetch);
    args.extend(fetch.args.iter().map(|a| a.to_string()));
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    Ok(command_at(&runner, &args))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fresh folder under the temporary folder.
    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "oxide-packages-{}-{name}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn dir_with(name: &str, programs: &[&str]) -> Vec<PathBuf> {
        let d = temp(name);
        for p in programs {
            std::fs::write(d.join(p), "").unwrap();
        }
        vec![d]
    }

    const SERVER: Fetch = Fetch {
        package: "@scope/server",
        bin: Some("serve-it"),
        args: &["--stdio"],
    };

    #[test]
    fn each_manager_fetches_its_way() {
        let dirs = dir_with("all", &["npx", "pnpm", "yarn", "bunx"]);
        let args = |m| command(&dirs, m, &SERVER).unwrap().args;
        assert_eq!(
            args(Manager::Npm),
            ["-y", "--package=@scope/server", "serve-it", "--stdio"]
        );
        assert_eq!(
            args(Manager::Pnpm),
            ["--package=@scope/server", "dlx", "serve-it", "--stdio"]
        );
        assert_eq!(
            args(Manager::Yarn),
            ["dlx", "-p", "@scope/server", "serve-it", "--stdio"]
        );
        assert_eq!(
            args(Manager::Bun),
            ["--package", "@scope/server", "serve-it", "--stdio"]
        );
        let own = Fetch {
            package: "agent",
            bin: None,
            args: &[],
        };
        assert_eq!(
            command(&dirs, Manager::Pnpm, &own).unwrap().args,
            ["dlx", "agent"]
        );
    }

    /// Automatic: the lockfile's; a manager that isn't there gives way.
    #[test]
    fn automatic_and_fallback() {
        let root = temp("project");
        assert_eq!(wanted("auto", Some(&root)), Manager::Npm);
        std::fs::write(root.join("pnpm-lock.yaml"), "").unwrap();
        assert_eq!(wanted("auto", Some(&root)), Manager::Pnpm);
        assert_eq!(wanted("bun", Some(&root)), Manager::Bun, "a choice wins");
        let dirs = dir_with("bun-only", &["bunx"]);
        let c = command(&dirs, Manager::Pnpm, &SERVER).unwrap();
        assert!(c.program.ends_with("bunx"), "{}", c.program);
        let none = dir_with("none", &[]);
        assert!(command(&none, Manager::Npm, &SERVER).is_err());
    }
}
