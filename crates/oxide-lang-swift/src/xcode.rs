//! Xcode containers in a project folder (ADR 0016, D-336; here since
//! D-338, for the Xcode run configurations): the folder is
//! the project; its `.xcworkspace`s and `.xcodeproj`s are build contexts,
//! one of them active.
//!
//! Found up to three folders deep, not inside bundles, hidden folders or
//! build output; workspaces before projects (a workspace holds them),
//! shallower before deeper, then by name. The active one is the project
//! setting `xcode.container` (its path in the folder), else the first.

use std::path::{Path, PathBuf};

/// The project setting naming the active container.
pub const CONTAINER: &str = "xcode.container";

/// The setting as the Swift profile last applied it (run configurations
/// don't see settings).
static ACTIVE: std::sync::RwLock<String> = std::sync::RwLock::new(String::new());

/// The profile tells the setting's value when it changes.
pub fn set_setting(value: &str) {
    if let Ok(mut a) = ACTIVE.write() {
        *a = value.to_string();
    }
}

/// The active container for the project at `root`, by the setting as
/// last applied.
pub fn active_now(root: &Path) -> Option<Container> {
    let setting = ACTIVE.read().map(|a| a.clone()).unwrap_or_default();
    active(root, &setting)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Container {
    pub path: PathBuf,
    pub workspace: bool,
}

impl Container {
    /// Its file name (`Notes.xcworkspace`).
    pub fn name(&self) -> String {
        self.path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
    }
}

/// What a container is, by its extension.
fn kind(path: &Path) -> Option<bool> {
    match path.extension()?.to_str()? {
        "xcworkspace" => Some(true),
        "xcodeproj" => Some(false),
        _ => None,
    }
}

/// Folders never searched: build output and dependencies.
const SKIP: &[&str] = &[".build", "DerivedData", "node_modules", "build", "Carthage"];

/// The containers in `root`, best first.
pub fn containers(root: &Path) -> Vec<Container> {
    let mut found: Vec<(usize, Container)> = Vec::new();
    let mut stack = vec![(root.to_path_buf(), 0usize)];
    while let Some((dir, depth)) = stack.pop() {
        for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let path = e.path();
            let name = e.file_name().to_string_lossy().into_owned();
            if !path.is_dir() || name.starts_with('.') || SKIP.contains(&name.as_str()) {
                continue;
            }
            match kind(&path) {
                Some(workspace) => found.push((depth, Container { path, workspace })),
                None if depth < 2 => stack.push((path, depth + 1)),
                None => {}
            }
        }
    }
    found.sort_by(|(da, a), (db, b)| {
        (!a.workspace, *da, a.name()).cmp(&(!b.workspace, *db, b.name()))
    });
    found.into_iter().map(|(_, c)| c).collect()
}

/// The active container: the one the setting names (a path in `root`),
/// else the first found.
pub fn active(root: &Path, setting: &str) -> Option<Container> {
    pick(&containers(root), root, setting)
}

/// [`active`] among containers already found.
pub fn pick(all: &[Container], root: &Path, setting: &str) -> Option<Container> {
    let chosen = (!setting.is_empty() && setting != "auto")
        .then(|| all.iter().find(|c| c.path == root.join(setting)))
        .flatten();
    chosen.or(all.first()).cloned()
}

/// The setting's choices: Automatic (and what it picks), then each
/// container by its path in the folder.
pub fn choices(root: Option<&Path>) -> Vec<(String, String)> {
    let Some(root) = root else {
        return vec![("auto".into(), "Automatic".into())];
    };
    let all = containers(root);
    let rel = |c: &Container| {
        c.path
            .strip_prefix(root)
            .unwrap_or(&c.path)
            .to_string_lossy()
            .into_owned()
    };
    let mut out = vec![(
        "auto".to_string(),
        match all.first() {
            Some(c) => format!("Automatic ({})", rel(c)),
            None => "Automatic".to_string(),
        },
    )];
    out.extend(all.iter().map(|c| (rel(c), rel(c))));
    out
}

/// Opening a container (Finder, command line): its folder, with it
/// active.
pub fn opens_as(path: &Path) -> Option<(PathBuf, String)> {
    kind(path)?;
    if !path.is_dir() {
        return None;
    }
    let root = path.parent()?.to_path_buf();
    let name = path.file_name()?.to_string_lossy().into_owned();
    Some((root, name))
}

/// The folder a file's Xcode project is in: the outermost folder above
/// it holding a container (a workspace at the top includes the projects
/// below it).
pub fn project_root(file: &Path) -> Option<PathBuf> {
    let mut found = None;
    let mut dir = file.parent();
    while let Some(d) = dir {
        let has = std::fs::read_dir(d)
            .into_iter()
            .flatten()
            .flatten()
            .any(|e| kind(&e.path()).is_some() && e.path().is_dir());
        if has {
            found = Some(d.to_path_buf());
        }
        dir = d.parent();
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/xcode-app")
            .canonicalize()
            .unwrap()
    }

    #[test]
    fn workspaces_first_then_projects() {
        let root = fixture();
        let all = containers(&root);
        let names: Vec<String> = all.iter().map(Container::name).collect();
        assert_eq!(names, ["Notes.xcworkspace", "Notes.xcodeproj"]);
        assert!(all[0].workspace && !all[1].workspace);
        assert_eq!(active(&root, "auto").unwrap().name(), "Notes.xcworkspace");
        assert_eq!(
            active(&root, "Notes.xcodeproj").unwrap().name(),
            "Notes.xcodeproj"
        );
        assert_eq!(
            active(&root, "Gone.xcodeproj").unwrap().name(),
            "Notes.xcworkspace",
            "a container no longer there: the first"
        );
        let labels: Vec<String> = choices(Some(&root)).into_iter().map(|(_, l)| l).collect();
        assert_eq!(
            labels,
            [
                "Automatic (Notes.xcworkspace)",
                "Notes.xcworkspace",
                "Notes.xcodeproj"
            ]
        );
    }

    #[test]
    fn a_container_opens_its_folder() {
        let root = fixture();
        assert_eq!(
            opens_as(&root.join("Notes.xcodeproj")),
            Some((root.clone(), "Notes.xcodeproj".into()))
        );
        assert_eq!(opens_as(&root.join("Notes")), None);
        assert_eq!(
            project_root(&root.join("Notes/ContentView.swift")),
            Some(root.clone())
        );
    }
}
