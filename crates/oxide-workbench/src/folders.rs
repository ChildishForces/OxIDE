//! What a project's folders are (D-382), as IntelliJ's Mark Directory as:
//! sources, test sources, resources, test resources, generated sources,
//! or excluded. Three sources, the later winning:
//!
//! - **profiles** name folders to exclude (`target`, `node_modules`,
//!   `.build`) and tell other kinds from a folder's name and the names
//!   beside it (`src` beside a package manifest is a sources root);
//! - **the user's marks** (the Project view's Mark Directory as ▸), kept
//!   in the project's workspace state, by path from the root: a kind, or
//!   unmarked over what a profile said.
//!
//! Excluded folders show in the Project view (orange, read when expanded)
//! and are left out of search, Find in Files' index, Go to File and the
//! file watcher. `.git` and the like never show.

use std::collections::BTreeMap;

use oxide_ui::tree::{FolderKind, KindOf, MembersOf, NestingRule, ScanRules, SortBy};
use serde_json::{Value, json};

/// Never shown: version control's and other IDEs' folders, with those of
/// the systems the app adds ([`hidden`]).
const HIDDEN: &[&str] = &[".git", ".hg", ".svn", ".idea"];

/// Whether a folder of this name is never shown.
fn hidden(name: &str) -> bool {
    HIDDEN.contains(&name) || crate::git::is_folder(name)
}

#[derive(Clone, Default)]
pub struct Folders {
    /// Folder names to exclude (the platform's and the active profiles'),
    /// and bundle extensions written `*.ext` (D-336).
    pub names: Vec<String>,
    /// The active profiles' kinds.
    pub kinds: Vec<KindOf>,
    /// The user's marks, by path from the root (`a/b`); `None`: unmarked.
    pub marks: BTreeMap<String, Option<FolderKind>>,
    /// Ignored names (D-732, Settings ▸ Editor ▸ File Types): files and
    /// folders left out everywhere, `*` and `?` wildcards.
    pub ignored: Vec<String>,
    /// The Project view's appearance (S22): Sort By, Folders Always on
    /// Top (off: mixed), Show Excluded Files (off: hidden), File Nesting
    /// and Show Members.
    pub sort: SortBy,
    pub folders_mixed: bool,
    pub hide_excluded: bool,
    pub nesting: Vec<NestingRule>,
    pub members: Option<MembersOf>,
}

/// IntelliJ's Ignored Files and Folders, as it ships them (D-732).
pub const IGNORED_DEFAULT: &str = "*.pyc;*.pyo;*.rbc;*.yarb;*~;.DS_Store;.git;.hg;.svn;CVS;__pycache__;_svn;vssver.scc;vssver2.scc;";

/// The setting's patterns: `;`-separated, blanks dropped.
pub fn ignored_patterns(setting: &str) -> Vec<String> {
    setting
        .split(';')
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(str::to_string)
        .collect()
}

impl Folders {
    /// How the Project view reads the folders.
    pub fn rules(&self) -> ScanRules {
        let (bundles, names): (Vec<&String>, Vec<&String>) =
            self.names.iter().partition(|n| n.starts_with("*."));
        ScanRules {
            hidden: names
                .iter()
                .filter(|n| hidden(n))
                .map(|n| n.to_string())
                .collect(),
            excluded: names
                .iter()
                .filter(|n| !hidden(n))
                .map(|n| n.to_string())
                .collect(),
            bundles: bundles
                .iter()
                .map(|b| b.trim_start_matches("*.").to_string())
                .collect(),
            kind_of: self.kinds.clone(),
            marks: self.marks.clone(),
            ignored: self.ignored.clone(),
            sort: self.sort,
            folders_mixed: self.folders_mixed,
            hide_excluded: self.hide_excluded,
            nesting: self.nesting.clone(),
            members: self.members.clone(),
        }
    }

    /// What search, the index and the watcher leave out
    /// (`oxide_index::is_excluded`'s form): names anywhere, `/paths`
    /// marked excluded, `!/paths` unmarked (over a name).
    pub fn excluded(&self) -> Vec<String> {
        let mut out: Vec<String> = self
            .names
            .iter()
            .filter(|n| !n.starts_with("*."))
            .cloned()
            .collect();
        for (path, kind) in &self.marks {
            match kind {
                Some(FolderKind::Excluded) => out.push(format!("/{path}")),
                _ => out.push(format!("!/{path}")),
            }
        }
        out.extend(self.ignored.iter().map(|p| format!("={p}")));
        out
    }

    /// Mark the folder at `rel` (from the root) `kind`; `None` unmarks it.
    /// `profile_kind` is what the profiles alone make it: unmarking a
    /// folder they mark keeps an explicit "none", else the mark goes.
    pub fn mark(&mut self, rel: &str, kind: Option<FolderKind>, profile_kind: Option<FolderKind>) {
        if kind == profile_kind {
            self.marks.remove(rel);
        } else {
            self.marks.insert(rel.to_string(), kind);
        }
    }

    /// What the profiles alone make the folder `rel` (`siblings`: the
    /// names beside it).
    pub fn profile_kind(&self, rel: &str, siblings: &[&str]) -> Option<FolderKind> {
        let mut without = self.clone();
        without.marks.clear();
        let name = rel.rsplit('/').next().unwrap_or(rel);
        if oxide_index::is_excluded(rel, &without.excluded()) {
            return Some(FolderKind::Excluded);
        }
        self.kinds.iter().find_map(|f| f(name, siblings))
    }

    /// The marks as kept in the workspace state.
    pub fn marks_json(&self) -> Value {
        self.marks
            .iter()
            .map(|(p, k)| (p.clone(), json!(k.map_or("none", |k| k.key()))))
            .collect::<serde_json::Map<_, _>>()
            .into()
    }

    pub fn set_marks_json(&mut self, v: &Value) {
        self.marks = v
            .as_object()
            .map(|m| {
                m.iter()
                    .filter_map(|(p, k)| {
                        let k = k.as_str()?;
                        Some((
                            p.clone(),
                            if k == "none" {
                                None
                            } else {
                                Some(FolderKind::from_key(k)?)
                            },
                        ))
                    })
                    .collect()
            })
            .unwrap_or_default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn by_manifest(name: &str, siblings: &[&str]) -> Option<FolderKind> {
        (name == "src" && siblings.contains(&"project.manifest")).then_some(FolderKind::Sources)
    }

    fn folders() -> Folders {
        Folders {
            names: vec![".git".into(), "target".into(), "*.xcodeproj".into()],
            kinds: vec![by_manifest],
            marks: BTreeMap::new(),
            ignored: Vec::new(),
            ..Default::default()
        }
    }

    #[test]
    fn rules_split_hidden_excluded_and_bundles() {
        let r = folders().rules();
        assert_eq!(r.hidden, [".git"]);
        assert_eq!(r.excluded, ["target"]);
        assert_eq!(r.bundles, ["xcodeproj"]);
    }

    /// Marking: a kind over the profiles', unmarking what they mark, and
    /// marking back to what they'd say drops the mark.
    #[test]
    fn marks_override_profiles() {
        let mut f = folders();
        assert_eq!(f.profile_kind("target", &[]), Some(FolderKind::Excluded));
        assert_eq!(
            f.profile_kind("src", &["project.manifest"]),
            Some(FolderKind::Sources)
        );
        f.mark("gen", Some(FolderKind::Excluded), None);
        f.mark("target", None, Some(FolderKind::Excluded));
        assert_eq!(f.marks.len(), 2);
        let ex = f.excluded();
        assert!(oxide_index::is_excluded("gen", &ex));
        assert!(!oxide_index::is_excluded("target", &ex), "unmarked");
        assert!(oxide_index::is_excluded("a/target", &ex), "only that one");
        f.mark(
            "target",
            Some(FolderKind::Excluded),
            Some(FolderKind::Excluded),
        );
        assert!(!f.marks.contains_key("target"));
        // Kept and read back.
        let mut g = Folders::default();
        g.set_marks_json(&f.marks_json());
        assert_eq!(g.marks, f.marks);
    }
}
