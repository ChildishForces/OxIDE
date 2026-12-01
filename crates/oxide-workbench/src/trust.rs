//! Project trust and Safe Mode (D-750), as IntelliJ's: a project opened
//! from somewhere OxIDE hasn't been told to trust opens in Safe Mode, and
//! "Trust and Open Project?" asks whether to trust it, preview it, or not
//! open it. In Safe Mode nothing that could run the project's code runs:
//! no profile is active (no sync, no build tool), no language server
//! starts (they run build scripts and macros), the version control
//! integration is off, run configurations, builds, debugging and coding
//! agents wait for the project to be trusted, and so on (the workbench's
//! `safe_mode`).
//!
//! What's trusted: projects trusted one by one, kept in the data folder's
//! `trusted.json`, and Trusted Locations (folders whose projects are all
//! trusted), the global setting `trust.locations` (Settings ▸ Appearance &
//! Behavior ▸ Trusted Locations). A linked Git worktree
//! of a trusted repository is trusted (agents' worktrees, Git ▸ New
//! Worktree).

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

/// What's trusted.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Trusted {
    /// Projects trusted one by one (Trust Project).
    pub projects: Vec<PathBuf>,
    /// Folders whose projects are all trusted (Trusted Locations).
    pub locations: Vec<PathBuf>,
}

impl Trusted {
    /// Is the project at `root` trusted: itself, inside a trusted
    /// location, or a linked worktree of a trusted repository? A folder
    /// that can't be resolved (canonicalised) isn't (D-756).
    pub fn trusts(&self, root: &Path) -> bool {
        let Ok(root) = root.canonicalize() else {
            return false;
        };
        let direct = |r: &Path| {
            self.projects.iter().any(|p| normal(p) == r)
                || self.locations.iter().any(|l| r.starts_with(normal(l)))
        };
        direct(&root) || main_worktree(&root).is_some_and(|m| direct(&m))
    }
}

/// A trusted path as compared: canonical where it exists (`/tmp` is
/// `/private/tmp` on macOS), else as given with `.` and `..` resolved by
/// their text, so `a/b/..` never covers more than `a`.
fn normal(p: &Path) -> PathBuf {
    p.canonicalize().unwrap_or_else(|_| lexical(p))
}

/// `p` with `.` and `..` resolved by their text.
fn lexical(p: &Path) -> PathBuf {
    use std::path::Component;
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            c => out.push(c),
        }
    }
    out
}

/// The main working tree of the repository `root` is a linked worktree
/// of, read from the files as git writes them, running nothing (D-756).
/// Only a real one counts, and anything else is `None`:
/// - `root/.git` is a file whose `gitdir:` resolves (canonically) to
///   `<main>/.git/worktrees/<name>`, `<main>/.git` a real folder;
/// - that folder's `commondir`, if any, resolves to `<main>/.git`;
/// - its `gitdir` file (git's link back) resolves to `root/.git`, so a
///   project can't name another repository's worktree as its own.
pub fn main_worktree(root: &Path) -> Option<PathBuf> {
    let root = root.canonicalize().ok()?;
    let dot_git = root.join(".git");
    if !std::fs::symlink_metadata(&dot_git).ok()?.is_file() {
        return None;
    }
    let text = std::fs::read_to_string(&dot_git).ok()?;
    let gitdir = text.lines().find_map(|l| l.strip_prefix("gitdir:"))?.trim();
    let gitdir = root.join(gitdir).canonicalize().ok()?;
    if !gitdir.is_dir() {
        return None;
    }
    let worktrees = gitdir.parent()?;
    let common = worktrees.parent()?;
    if worktrees.file_name()? != "worktrees"
        || common.file_name()? != ".git"
        || !std::fs::symlink_metadata(common).ok()?.is_dir()
    {
        return None;
    }
    if let Ok(c) = std::fs::read_to_string(gitdir.join("commondir"))
        && gitdir.join(c.trim()).canonicalize().ok()? != common
    {
        return None;
    }
    let back = std::fs::read_to_string(gitdir.join("gitdir")).ok()?;
    let back = gitdir.join(back.trim()).canonicalize().ok()?;
    if back != dot_git {
        return None;
    }
    common.parent().map(Path::to_path_buf)
}

fn file() -> Option<PathBuf> {
    // Tests never touch the store (theirs are scratch files).
    if cfg!(test) {
        return None;
    }
    crate::state::data_dir().map(|d| d.join("trusted.json"))
}

fn paths(v: &Value) -> Vec<PathBuf> {
    v.as_array()
        .map(|a| {
            a.iter()
                .filter_map(|p| p.as_str().map(PathBuf::from))
                .collect()
        })
        .unwrap_or_default()
}

fn read_in(f: &Path) -> Trusted {
    let v: Value = std::fs::read_to_string(f)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or(Value::Null);
    Trusted {
        projects: paths(&v["projects"]),
        locations: Vec::new(),
    }
}

fn write_in(f: &Path, t: &Trusted) -> std::io::Result<()> {
    if let Some(d) = f.parent() {
        std::fs::create_dir_all(d)?;
    }
    let text = |ps: &[PathBuf]| -> Vec<String> {
        ps.iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect()
    };
    let v = json!({
        "version": 1,
        "projects": text(&t.projects),
    });
    let tmp = f.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(&v)?)?;
    std::fs::rename(tmp, f)
}

/// The setting holding the Trusted Locations: folders separated by `;`.
pub const LOCATIONS: &str = "trust.locations";

/// The Trusted Locations in the setting's text (`~` is the home folder).
pub fn parse_locations(text: &str) -> Vec<PathBuf> {
    text.split([';', '\n'])
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(|p| match p.strip_prefix('~') {
            Some(rest) => std::env::var_os("HOME")
                .map(PathBuf::from)
                .unwrap_or_default()
                .join(rest.trim_start_matches('/')),
            None => PathBuf::from(p),
        })
        .collect()
}

/// The setting's text with `folder` added (as `~/…` under the home
/// folder), unless a location there covers it already.
pub fn add_location(text: &str, folder: &Path) -> String {
    let folder = normal(folder);
    if parse_locations(text)
        .iter()
        .any(|l| folder.starts_with(normal(l)))
    {
        return text.to_string();
    }
    let shown = display(&folder);
    if text.trim().is_empty() {
        shown
    } else {
        format!("{};{shown}", text.trim().trim_end_matches(';'))
    }
}

/// What's trusted now: the projects, and the Trusted Locations from the
/// global settings.
pub fn load() -> Trusted {
    let mut t = file().map(|f| read_in(&f)).unwrap_or_default();
    if !cfg!(test)
        && let Some(dir) = crate::state::data_dir()
    {
        let mut s = crate::settings::Settings::new(crate::settings::platform());
        s.load(&dir.join("settings.toml"));
        t.locations = parse_locations(&s.text(LOCATIONS));
    }
    t
}

/// Is the project at `root` trusted?
pub fn is_trusted(root: &Path) -> bool {
    load().trusts(root)
}

/// Trust the project at `root` (Trust Project; a project New Project
/// made).
pub fn trust_project(root: &Path) -> std::io::Result<()> {
    let Some(f) = file() else { return Ok(()) };
    trust_project_in(&f, root)
}

fn trust_project_in(f: &Path, root: &Path) -> std::io::Result<()> {
    let mut t = read_in(f);
    let root = normal(root);
    if !t.projects.iter().any(|p| normal(p) == root) {
        t.projects.push(root);
    }
    write_in(f, &t)
}

/// A folder as the dialog's checkbox and the settings page show it:
/// `~/Development` under the home folder.
pub fn display(p: &Path) -> String {
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from)
        && let Ok(rest) = p.strip_prefix(&home)
    {
        return if rest.as_os_str().is_empty() {
            "~".into()
        } else {
            format!("~/{}", rest.display())
        };
    }
    p.display().to_string()
}

/// The trust dialog's words (IntelliJ's `untrusted.project.open.dialog.*`
/// with OxIDE's tools): title and lines.
pub fn open_question(name: &str) -> (String, Vec<String>) {
    (
        format!("Trust and Open Project '{name}'?"),
        vec![
            "OxIDE provides features that may run code from the project: build tools (and build scripts and macros run by them), language servers, run configurations, tasks, version control and coding agents.".into(),
            "Trust the project only if it comes from a source you trust. Preview in Safe Mode opens it to read, with nothing of it run.".into(),
        ],
    )
}

/// What's asked when something in Safe Mode would run the project's code
/// (a configuration run, a build, a session started).
pub fn run_question(what: &str) -> (String, Vec<String>) {
    (
        "Trust Project?".into(),
        vec![
            format!(
                "{what} needs the project trusted: it\u{2019}s open in Safe Mode, where OxIDE runs none of its code."
            ),
            "Trust it only if it comes from a source you trust.".into(),
        ],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("oxide-trust-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d.canonicalize().unwrap()
    }

    /// A project is trusted by itself, by a location above it, or as a
    /// linked worktree of a trusted repository; nothing else is.
    #[test]
    fn projects_locations_and_worktrees() {
        let d = tmp("store");
        let f = d.join("trusted.json");
        let dev = d.join("dev");
        let a = dev.join("a");
        let b = d.join("elsewhere/b");
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        assert!(!read_in(&f).trusts(&a));
        trust_project_in(&f, &b).unwrap();
        trust_project_in(&f, &b).unwrap();
        let t = read_in(&f);
        assert_eq!(t.projects, vec![b.clone()]);
        assert!(t.trusts(&b));
        assert!(!t.trusts(&a));
        // A trusted project's subfolder is another project.
        assert!(!t.trusts(&b.join("sub")));
        let mut t = read_in(&f);
        t.locations = parse_locations(&add_location("", &dev));
        assert!(t.trusts(&a));
        std::fs::create_dir_all(dev.join("new/deep")).unwrap();
        assert!(t.trusts(&dev.join("new/deep")));
        // A linked worktree of `b`, as git writes it.
        let wt = d.join("wt");
        let admin = b.join(".git/worktrees/wt");
        std::fs::create_dir_all(&admin).unwrap();
        std::fs::create_dir_all(&wt).unwrap();
        link_worktree(&admin, &wt);
        assert_eq!(main_worktree(&wt), Some(b.clone()));
        assert!(t.trusts(&wt));
        // A worktree of an untrusted repository isn't.
        let c = d.join("c");
        let admin = c.join(".git/worktrees/wt2");
        std::fs::create_dir_all(&admin).unwrap();
        let wt2 = d.join("wt2");
        std::fs::create_dir_all(&wt2).unwrap();
        link_worktree(&admin, &wt2);
        assert!(!t.trusts(&wt2));
        let _ = std::fs::remove_dir_all(&d);
    }

    /// A linked worktree as `git worktree add` writes it: the admin
    /// folder's `commondir` and `gitdir` (back to the worktree's `.git`),
    /// and the worktree's `.git` file naming the admin folder.
    fn link_worktree(admin: &Path, wt: &Path) {
        std::fs::create_dir_all(admin).unwrap();
        std::fs::write(admin.join("commondir"), "../..\n").unwrap();
        std::fs::write(
            admin.join("gitdir"),
            format!("{}\n", wt.join(".git").display()),
        )
        .unwrap();
        std::fs::write(wt.join(".git"), format!("gitdir: {}\n", admin.display())).unwrap();
    }

    /// A project can't make itself trusted with a `.git` file (D-756): not
    /// by a `commondir` naming a trusted repository from a folder of its
    /// own, not by `..` past a trusted folder to one that doesn't exist,
    /// not by naming a trusted repository's real worktree (its `gitdir`
    /// points back at that worktree, not here), and not by a symlinked
    /// admin folder.
    #[test]
    fn spoofed_worktrees_are_not_trusted() {
        let d = tmp("spoof");
        let trusted = d.join("trusted");
        std::fs::create_dir_all(trusted.join(".git/objects")).unwrap();
        let t = Trusted {
            projects: vec![trusted.clone()],
            locations: vec![d.join("dev")],
        };
        // The reviewer's spoof: `.git` = `gitdir: meta`, `meta/commondir`
        // = the trusted repository's `.git`.
        let evil = d.join("evil");
        std::fs::create_dir_all(evil.join("meta")).unwrap();
        std::fs::write(evil.join(".git"), "gitdir: meta\n").unwrap();
        std::fs::write(
            evil.join("meta/commondir"),
            format!("{}\n", trusted.join(".git").display()),
        )
        .unwrap();
        std::fs::write(
            evil.join("meta/gitdir"),
            format!("{}\n", evil.join(".git").display()),
        )
        .unwrap();
        assert_eq!(main_worktree(&evil), None);
        assert!(!t.trusts(&evil));
        // An admin folder of its own, laid out as `<x>/.git/worktrees/w`,
        // whose `commondir` names the trusted repository.
        let evil2 = d.join("evil2");
        let admin = evil2.join("x/.git/worktrees/w");
        link_worktree(&admin, &evil2);
        std::fs::write(
            admin.join("commondir"),
            format!("{}\n", trusted.join(".git").display()),
        )
        .unwrap();
        assert_eq!(main_worktree(&evil2), None);
        assert!(!t.trusts(&evil2));
        // `..` from inside a trusted location to somewhere that doesn't
        // exist: as text it starts with the location; it isn't trusted.
        let evil3 = d.join("evil3");
        std::fs::create_dir_all(&evil3).unwrap();
        std::fs::write(
            evil3.join(".git"),
            format!(
                "gitdir: {}/dev/p/../../nowhere/.git/worktrees/w\n",
                d.display()
            ),
        )
        .unwrap();
        assert_eq!(main_worktree(&evil3), None);
        assert!(!t.trusts(&evil3));
        // A location's `..` is resolved by its text, not compared as text.
        assert_eq!(lexical(&d.join("dev/p/../../x")), d.join("x"));
        // The trusted repository's real worktree, claimed by another
        // folder: git's link back names the real one.
        let real = d.join("real-wt");
        std::fs::create_dir_all(&real).unwrap();
        let admin = trusted.join(".git/worktrees/real-wt");
        link_worktree(&admin, &real);
        assert_eq!(main_worktree(&real), Some(trusted.clone()));
        let claim = d.join("claim");
        std::fs::create_dir_all(&claim).unwrap();
        std::fs::write(claim.join(".git"), format!("gitdir: {}\n", admin.display())).unwrap();
        assert_eq!(main_worktree(&claim), None);
        assert!(!t.trusts(&claim));
        // A `.git` folder is a repository, not a worktree.
        assert_eq!(main_worktree(&trusted), None);
        // A missing project folder isn't trusted, even inside a location.
        assert!(!t.trusts(&d.join("dev/missing")));
        #[cfg(unix)]
        {
            // A symlinked `.git` (to a trusted worktree's file) is refused.
            let evil4 = d.join("evil4");
            std::fs::create_dir_all(&evil4).unwrap();
            std::os::unix::fs::symlink(real.join(".git"), evil4.join(".git")).unwrap();
            assert_eq!(main_worktree(&evil4), None);
            assert!(!t.trusts(&evil4));
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn locations_read_and_add() {
        let home = PathBuf::from(std::env::var("HOME").unwrap());
        assert_eq!(
            parse_locations("~/dev; /opt/x ;;"),
            vec![home.join("dev"), PathBuf::from("/opt/x")]
        );
        let d = tmp("loc");
        let text = add_location("/opt/x", &d);
        assert_eq!(text, format!("/opt/x;{}", display(&d)));
        // Covered already: unchanged.
        assert_eq!(add_location(&text, &d.join("sub")), text);
        let _ = std::fs::remove_dir_all(&d);
    }
}
