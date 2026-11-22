//! Language Profiles (D-070): everything language-specific reaches the
//! workbench as a contribution from a profile. The platform never names a
//! language; the Rust profile is the first implementation, TypeScript next.

use std::path::{Path, PathBuf};

use oxide_editor::Highlighter;
use oxide_ui::Waker;
use oxide_ui::kit::{Action, WidgetTree};

use crate::ToolWindow;

/// A language profile: detects whether it fits a project and contributes
/// features for it.
pub trait LanguageProfile {
    /// Stable id, e.g. `"rust"`.
    fn id(&self) -> &'static str;
    /// Shown in the profile switcher, e.g. `"Rust"`.
    fn name(&self) -> &'static str;
    /// Does this profile fit the project at `root`?
    fn detect(&self, root: &Path) -> bool;
    /// Contributions for that project, made when the profile is activated.
    fn activate(&self, root: &Path) -> Contributions;
    /// The project a file belongs to, if this profile can tell (e.g. its
    /// build tool's workspace), for opening a single file (D-127).
    fn project_root(&self, file: &Path) -> Option<PathBuf> {
        let _ = file;
        None
    }
}

/// The project to open for `path`: a folder is itself; for a file, the
/// first profile that knows its project, else the nearest folder above it
/// with `.git`, else its folder (D-127).
pub fn project_root(profiles: &[Box<dyn LanguageProfile>], path: &Path) -> PathBuf {
    if path.is_dir() {
        return path.to_path_buf();
    }
    if let Some(root) = profiles.iter().find_map(|p| p.project_root(path)) {
        return root;
    }
    let mut dir = path.parent();
    while let Some(d) = dir {
        if d.join(".git").exists() {
            return d.to_path_buf();
        }
        dir = d.parent();
    }
    path.parent().unwrap_or(Path::new(".")).to_path_buf()
}

/// File extensions (without the dot) and the highlighter for them.
pub type HighlighterContribution = (Vec<&'static str>, fn() -> Highlighter);

/// A tree-sitter grammar for some file extensions (D-077). `make` loads it
/// (compiling its queries) the first time a matching file opens or another
/// grammar injects it.
pub struct GrammarContribution {
    /// Language names it answers to in injections (D-080), e.g.
    /// `["rust", "rs"]`: an `injection.language` or a Markdown code
    /// block's info string. Matched without case.
    pub names: Vec<&'static str>,
    /// File extensions it highlights (none for grammars only injected).
    pub extensions: Vec<&'static str>,
    pub make: fn() -> Result<oxide_syntax::Grammar, String>,
}

/// What a profile adds to the workbench.
#[derive(Default)]
pub struct Contributions {
    pub tool_windows: Vec<ToolWindow>,
    /// File extensions (without the dot) → highlighter (a line-based
    /// fallback for languages without a grammar).
    pub highlighters: Vec<HighlighterContribution>,
    /// tree-sitter grammars (preferred over `highlighters`).
    pub grammars: Vec<GrammarContribution>,
    /// Language servers to run for matching files (used from D-075 on).
    pub language_servers: Vec<LanguageServer>,
    /// Actions with a title and optional keys; handled by a task's
    /// `perform`.
    pub actions: Vec<(Action, String, Option<String>)>,
    /// Background work (e.g. project sync), started on the first frame.
    pub tasks: Vec<Box<dyn BackgroundTask>>,
    /// Folder names to leave out of the project view and search (build
    /// output, e.g. `target`).
    pub excluded_dirs: Vec<&'static str>,
    /// File icons (D-112): the language's source files and well-known
    /// project files, ahead of the platform's generic ones.
    pub file_icons: Vec<FileIcon>,
    /// Run markers (D-142): for files with these extensions, the places
    /// that can be run (a `main`, a test) and what runs.
    pub run_markers: Vec<(Vec<&'static str>, RunMarkers)>,
}

/// A command to run: a run configuration (D-142).
#[derive(Clone, Debug, PartialEq)]
pub struct RunConfig {
    /// Shown on its Run tab, e.g. "Test parses_metadata".
    pub name: String,
    pub program: String,
    pub args: Vec<String>,
    /// The folder it runs in.
    pub cwd: PathBuf,
}

/// A line that can be run (a ▶ in the gutter) and what runs.
#[derive(Clone, Debug, PartialEq)]
pub struct RunMarker {
    /// 0-based.
    pub line: usize,
    pub config: RunConfig,
}

/// Finds a file's run markers from its path and text.
pub type RunMarkers = Box<dyn Fn(&Path, &str) -> Vec<RunMarker>>;

/// An icon for files with these exact names or extensions.
#[derive(Clone)]
pub struct FileIcon {
    pub names: Vec<&'static str>,
    pub extensions: Vec<&'static str>,
    pub icon: oxide_render::Icon,
}

/// The contributed icon for a file named `name`, if any: exact names
/// first, then extensions.
pub fn file_icon(icons: &[FileIcon], name: &str) -> Option<oxide_render::Icon> {
    let ext = name.rsplit_once('.').map(|(_, e)| e);
    icons
        .iter()
        .find(|i| i.names.contains(&name))
        .or_else(|| {
            icons
                .iter()
                .find(|i| ext.is_some_and(|e| i.extensions.contains(&e)))
        })
        .map(|i| i.icon.clone())
}

/// A language server a profile provides.
pub struct LanguageServer {
    /// LSP `languageId`, e.g. `"rust"`.
    pub language_id: &'static str,
    pub extensions: Vec<&'static str>,
    /// Executable, e.g. `"rust-analyzer"`.
    pub command: String,
    pub settings: serde_json::Value,
    /// The server's workspace root for a file (e.g. its Cargo workspace).
    pub root_for: fn(&Path) -> Option<PathBuf>,
    /// The highlight capture (tree-sitter names, e.g. `function.method`)
    /// for a semantic token's type and modifiers, or `None` to keep the
    /// grammar's colour. Servers add their own types to LSP's standard
    /// ones; map those first and fall back to
    /// [`standard_semantic_capture`].
    pub semantic_capture: fn(ty: &str, modifiers: &[&str]) -> Option<&'static str>,
}

/// Captures for LSP's standard semantic token types and modifiers (LSP
/// 3.17). Operators and unknown types keep the grammar's colour.
pub fn standard_semantic_capture(ty: &str, modifiers: &[&str]) -> Option<&'static str> {
    let has = |m| modifiers.contains(&m);
    Some(match ty {
        // Static members in italics, read-only variables as constants.
        "variable" | "property" if has("static") => "constant.static",
        "variable" if has("readonly") => "constant",
        "namespace" => "module",
        "type" | "class" | "enum" | "struct" => "type",
        "interface" => "type.interface",
        "typeParameter" => "type.parameter",
        "parameter" => "variable.parameter",
        "variable" => "variable",
        "property" | "event" => "property",
        "enumMember" => "constant",
        "function" => "function",
        "method" => "function.method",
        "macro" => "function.macro",
        "keyword" | "modifier" => "keyword",
        // The grammar colours comments, and injections their contents
        // (Markdown in doc comments); a token over the whole comment would
        // hide those.
        "comment" => return None,
        "string" => "string",
        "regexp" => "string.regexp",
        "number" => "number",
        "decorator" => "attribute",
        _ => return None,
    })
}

/// A long-running task, as the background tasks indicator shows it
/// (D-118).
#[derive(Clone, Debug, PartialEq)]
pub struct TaskProgress {
    pub title: String,
    /// What it's on now (e.g. a crate being indexed).
    pub detail: Option<String>,
    /// 0 to 1, or `None` if it can't tell (an indeterminate bar).
    pub fraction: Option<f32>,
}

/// Work a profile runs off the UI thread (e.g. `cargo metadata`).
pub trait BackgroundTask {
    /// Start, on the first frame. Call `waker.wake()` when results are
    /// ready; `poll` then runs on the UI thread.
    fn start(&mut self, waker: Waker);
    /// Apply results to the UI (UI thread). Returns status-bar text, if
    /// the task has some to show.
    fn poll(&mut self, tree: &mut WidgetTree) -> Option<String>;
    /// Handle one of the profile's actions. Returns true if handled.
    fn perform(&mut self, action: &Action, waker: &Waker) -> bool {
        let _ = (action, waker);
        false
    }
    /// What it's doing, while it runs: shown by the background tasks
    /// indicator (D-118).
    fn progress(&self) -> Option<TaskProgress> {
        None
    }
    /// Files in the project changed on disk (created, changed or removed;
    /// D-117), e.g. a manifest to re-sync from.
    fn files_changed(&mut self, paths: &[PathBuf], waker: &Waker) {
        let _ = (paths, waker);
    }
}

/// Pick the profiles that fit `root`, and merge their contributions.
pub fn activate(
    profiles: &[Box<dyn LanguageProfile>],
    root: &Path,
) -> (Vec<&'static str>, Contributions) {
    let mut ids = Vec::new();
    let mut all = Contributions::default();
    for p in profiles.iter().filter(|p| p.detect(root)) {
        ids.push(p.name());
        let c = p.activate(root);
        all.tool_windows.extend(c.tool_windows);
        all.highlighters.extend(c.highlighters);
        all.grammars.extend(c.grammars);
        all.language_servers.extend(c.language_servers);
        all.actions.extend(c.actions);
        all.tasks.extend(c.tasks);
        all.excluded_dirs.extend(c.excluded_dirs);
        all.file_icons.extend(c.file_icons);
        all.run_markers.extend(c.run_markers);
    }
    (ids, all)
}

/// The highlighter for `path` from contributions, or plain text.
pub fn highlighter_for(highlighters: &[HighlighterContribution], path: &Path) -> Highlighter {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
    highlighters
        .iter()
        .find(|(exts, _)| exts.contains(&ext))
        .map_or_else(
            || Box::new(|_: &str| Vec::new()) as Highlighter,
            |(_, make)| make(),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A profile whose projects are folders holding `project.marker`.
    struct Marker;
    impl LanguageProfile for Marker {
        fn id(&self) -> &'static str {
            "marker"
        }
        fn name(&self) -> &'static str {
            "Marker"
        }
        fn detect(&self, root: &Path) -> bool {
            root.join("project.marker").is_file()
        }
        fn activate(&self, _: &Path) -> Contributions {
            Contributions::default()
        }
        fn project_root(&self, file: &Path) -> Option<PathBuf> {
            file.ancestors()
                .skip(1)
                .find(|d| d.join("project.marker").is_file())
                .map(Path::to_path_buf)
        }
    }

    #[test]
    fn a_file_opens_its_profiles_project_else_the_git_folder() {
        let tmp = std::env::temp_dir().join(format!("oxide-root-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let repo = tmp.join("repo");
        let project = repo.join("tools/project");
        std::fs::create_dir_all(project.join("src")).unwrap();
        std::fs::create_dir_all(repo.join(".git")).unwrap();
        std::fs::create_dir_all(repo.join("docs")).unwrap();
        std::fs::write(project.join("project.marker"), "").unwrap();
        std::fs::write(project.join("src/a.txt"), "").unwrap();
        std::fs::write(repo.join("docs/b.txt"), "").unwrap();
        std::fs::write(tmp.join("loose.txt"), "").unwrap();
        let profiles: Vec<Box<dyn LanguageProfile>> = vec![Box::new(Marker)];
        assert_eq!(project_root(&profiles, &project.join("src/a.txt")), project);
        assert_eq!(project_root(&profiles, &repo.join("docs/b.txt")), repo);
        assert_eq!(project_root(&profiles, &tmp.join("loose.txt")), tmp);
        assert_eq!(
            project_root(&profiles, &project.join("src")),
            project.join("src")
        );
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
