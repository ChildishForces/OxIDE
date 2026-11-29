//! An Xcode container's model (ADR 0016, D-337), read from its files:
//! a workspace's `contents.xcworkspacedata` (its projects and packages),
//! and each project's `project.pbxproj`, an old-style property list
//! (`{ key = value; }`, `( a, b )`, quoted or bare strings, comments).
//!
//! From a project: its navigator (the main group's groups, files and
//! synchronized folders, paths resolved), its targets (kind, synchronized
//! folders with their exceptions, the files their build phases list) and
//! its package dependencies. Membership (which targets build a file) is
//! asked of the model.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// An old-style property list value.
#[derive(Clone, Debug, PartialEq)]
pub enum Plist {
    Str(String),
    Array(Vec<Plist>),
    Dict(BTreeMap<String, Plist>),
}

impl Plist {
    pub fn str(&self) -> Option<&str> {
        match self {
            Plist::Str(s) => Some(s),
            _ => None,
        }
    }

    pub fn get(&self, key: &str) -> Option<&Plist> {
        match self {
            Plist::Dict(d) => d.get(key),
            _ => None,
        }
    }

    pub fn get_str(&self, key: &str) -> Option<&str> {
        self.get(key).and_then(Plist::str)
    }

    /// An array of strings (ids), else nothing.
    pub fn strs(&self, key: &str) -> Vec<&str> {
        match self.get(key) {
            Some(Plist::Array(a)) => a.iter().filter_map(Plist::str).collect(),
            _ => Vec::new(),
        }
    }
}

/// Parse an old-style property list.
pub fn parse(text: &str) -> Result<Plist, String> {
    let mut p = Parser {
        s: text.as_bytes(),
        i: 0,
    };
    let v = p.value()?;
    Ok(v)
}

struct Parser<'a> {
    s: &'a [u8],
    i: usize,
}

impl Parser<'_> {
    fn skip(&mut self) {
        loop {
            while self.i < self.s.len() && self.s[self.i].is_ascii_whitespace() {
                self.i += 1;
            }
            if self.s[self.i..].starts_with(b"//") {
                while self.i < self.s.len() && self.s[self.i] != b'\n' {
                    self.i += 1;
                }
            } else if self.s[self.i..].starts_with(b"/*") {
                match self.s[self.i + 2..].windows(2).position(|w| w == b"*/") {
                    Some(end) => self.i += end + 4,
                    None => self.i = self.s.len(),
                }
            } else {
                return;
            }
        }
    }

    fn peek(&mut self) -> Option<u8> {
        self.skip();
        self.s.get(self.i).copied()
    }

    fn expect(&mut self, c: u8) -> Result<(), String> {
        if self.peek() == Some(c) {
            self.i += 1;
            Ok(())
        } else {
            Err(format!("expected '{}' at byte {}", c as char, self.i))
        }
    }

    fn value(&mut self) -> Result<Plist, String> {
        match self.peek() {
            Some(b'{') => {
                self.i += 1;
                let mut d = BTreeMap::new();
                while self.peek() != Some(b'}') {
                    let Plist::Str(k) = self.string()? else {
                        unreachable!()
                    };
                    self.expect(b'=')?;
                    let v = self.value()?;
                    self.expect(b';')?;
                    d.insert(k, v);
                }
                self.i += 1;
                Ok(Plist::Dict(d))
            }
            Some(b'(') => {
                self.i += 1;
                let mut a = Vec::new();
                while self.peek() != Some(b')') {
                    a.push(self.value()?);
                    if self.peek() == Some(b',') {
                        self.i += 1;
                    }
                }
                self.i += 1;
                Ok(Plist::Array(a))
            }
            Some(_) => self.string(),
            None => Err("unexpected end".into()),
        }
    }

    fn string(&mut self) -> Result<Plist, String> {
        match self.peek() {
            Some(b'"') => {
                self.i += 1;
                let mut out = String::new();
                let start = self.i;
                let mut bytes = Vec::new();
                while self.i < self.s.len() && self.s[self.i] != b'"' {
                    if self.s[self.i] == b'\\' && self.i + 1 < self.s.len() {
                        self.i += 1;
                        match self.s[self.i] {
                            b'n' => bytes.push(b'\n'),
                            b't' => bytes.push(b'\t'),
                            c => bytes.push(c),
                        }
                    } else {
                        bytes.push(self.s[self.i]);
                    }
                    self.i += 1;
                }
                if self.i >= self.s.len() {
                    return Err(format!("unterminated string at byte {start}"));
                }
                self.i += 1;
                out.push_str(&String::from_utf8_lossy(&bytes));
                Ok(Plist::Str(out))
            }
            Some(_) => {
                let start = self.i;
                while self.i < self.s.len() {
                    let c = self.s[self.i];
                    if c.is_ascii_alphanumeric() || b"_$+/:.-<>".contains(&c) {
                        self.i += 1;
                    } else {
                        break;
                    }
                }
                if self.i == start {
                    return Err(format!(
                        "unexpected '{}' at byte {}",
                        self.s[start] as char, start
                    ));
                }
                Ok(Plist::Str(
                    String::from_utf8_lossy(&self.s[start..self.i]).into_owned(),
                ))
            }
            None => Err("unexpected end".into()),
        }
    }
}

/// A navigator item.
#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    Group {
        name: String,
        path: Option<PathBuf>,
        children: Vec<Item>,
    },
    File {
        name: String,
        path: PathBuf,
        id: String,
    },
    /// A synchronized folder: what's in it on disk is what it holds.
    Folder {
        name: String,
        path: PathBuf,
        id: String,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Target {
    pub name: String,
    /// `application`, `framework`, `unit-test`, `ui-testing`, …
    pub kind: String,
    /// Its synchronized folders (ids) and the paths left out of them.
    pub folders: Vec<String>,
    pub exceptions: Vec<PathBuf>,
    /// The file references its build phases list.
    pub files: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Package {
    pub name: String,
    /// A local package's folder, else its URL.
    pub location: String,
    pub local: Option<PathBuf>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Project {
    /// The `.xcodeproj`.
    pub path: PathBuf,
    pub name: String,
    pub navigator: Vec<Item>,
    pub targets: Vec<Target>,
    pub packages: Vec<Package>,
    /// Synchronized folders by id, their paths.
    pub folder_paths: BTreeMap<String, PathBuf>,
}

impl Project {
    /// The targets that build `path` (a file, or anything in a
    /// synchronized folder), by name.
    pub fn membership(&self, path: &Path, id: Option<&str>) -> Vec<&str> {
        self.targets
            .iter()
            .filter(|t| {
                id.is_some_and(|id| t.files.iter().any(|f| f == id))
                    || t.folders.iter().any(|f| {
                        self.folder_paths
                            .get(f)
                            .is_some_and(|dir| path.starts_with(dir))
                    }) && !t.exceptions.iter().any(|e| path.starts_with(e))
            })
            .map(|t| t.name.as_str())
            .collect()
    }
}

/// Read the project at `xcodeproj`.
pub fn read_project(xcodeproj: &Path) -> Result<Project, String> {
    let text = std::fs::read_to_string(xcodeproj.join("project.pbxproj"))
        .map_err(|e| format!("{}: {e}", xcodeproj.display()))?;
    let root = parse(&text)?;
    let objects = root.get("objects").ok_or("no objects")?;
    let obj = |id: &str| objects.get(id);
    let proj_id = root.get_str("rootObject").ok_or("no rootObject")?;
    let proj = obj(proj_id).ok_or("no project object")?;
    let source_root = xcodeproj.parent().unwrap_or(Path::new("")).to_path_buf();
    let mut folder_paths = BTreeMap::new();

    // The navigator: the main group's children, paths resolved.
    fn item(
        objects: &Plist,
        id: &str,
        parent_dir: &Path,
        source_root: &Path,
        folders: &mut BTreeMap<String, PathBuf>,
    ) -> Option<Item> {
        let o = objects.get(id)?;
        let isa = o.get_str("isa")?;
        let path = o.get_str("path");
        let dir = |p: &str| match o.get_str("sourceTree").unwrap_or("<group>") {
            "<group>" => Some(parent_dir.join(p)),
            "SOURCE_ROOT" => Some(source_root.join(p)),
            "<absolute>" => Some(PathBuf::from(p)),
            _ => None,
        };
        let name = o
            .get_str("name")
            .or(path.and_then(|p| p.rsplit('/').next()))
            .unwrap_or("")
            .to_string();
        match isa {
            "PBXGroup" | "PBXVariantGroup" => {
                let here = match path {
                    Some(p) => dir(p)?,
                    None => parent_dir.to_path_buf(),
                };
                let children = o
                    .strs("children")
                    .into_iter()
                    .filter_map(|c| item(objects, c, &here, source_root, folders))
                    .collect();
                Some(Item::Group {
                    name,
                    path: path.map(|_| here),
                    children,
                })
            }
            "PBXFileSystemSynchronizedRootGroup" => {
                let p = dir(path?)?;
                folders.insert(id.to_string(), p.clone());
                Some(Item::Folder {
                    name,
                    path: p,
                    id: id.to_string(),
                })
            }
            "PBXFileReference" => Some(Item::File {
                name,
                path: dir(path?)?,
                id: id.to_string(),
            }),
            _ => None,
        }
    }
    let main = proj.get_str("mainGroup").ok_or("no mainGroup")?;
    let products = proj.get_str("productRefGroup");
    let navigator: Vec<Item> = obj(main)
        .map(|g| {
            g.strs("children")
                .into_iter()
                .filter(|c| Some(*c) != products)
                .filter_map(|c| item(objects, c, &source_root, &source_root, &mut folder_paths))
                .collect()
        })
        .unwrap_or_default();

    let targets = proj
        .strs("targets")
        .into_iter()
        .filter_map(|id| obj(id).map(|t| (id, t)))
        .map(|(target_id, t)| {
            let kind = t
                .get_str("productType")
                .map(|k| {
                    k.trim_start_matches("com.apple.product-type.")
                        .trim_start_matches("bundle.")
                        .to_string()
                })
                .unwrap_or_else(|| "aggregate".into());
            let folders: Vec<String> = t
                .strs("fileSystemSynchronizedGroups")
                .into_iter()
                .map(str::to_string)
                .collect();
            // Exceptions: paths in a folder this target leaves out.
            let mut exceptions = Vec::new();
            for f in &folders {
                if let Some(g) = obj(f) {
                    for e in g.strs("exceptions").into_iter().filter_map(obj) {
                        let mine = e.get_str("target") == Some(target_id);
                        if mine && let Some(dir) = folder_paths.get(f) {
                            exceptions.extend(
                                e.strs("membershipExceptions")
                                    .into_iter()
                                    .map(|p| dir.join(p)),
                            );
                        }
                    }
                }
            }
            let files = t
                .strs("buildPhases")
                .into_iter()
                .filter_map(obj)
                .flat_map(|ph| ph.strs("files"))
                .filter_map(obj)
                .filter_map(|bf| bf.get_str("fileRef").map(str::to_string))
                .collect();
            Target {
                name: t.get_str("name").unwrap_or("").to_string(),
                kind,
                folders,
                exceptions,
                files,
            }
        })
        .collect();

    let packages = proj
        .strs("packageReferences")
        .into_iter()
        .filter_map(obj)
        .map(|p| {
            let local = p.get_str("relativePath").map(|r| source_root.join(r));
            let location = p
                .get_str("repositoryURL")
                .map(str::to_string)
                .or_else(|| p.get_str("relativePath").map(str::to_string))
                .unwrap_or_default();
            let name = location
                .trim_end_matches('/')
                .trim_end_matches(".git")
                .rsplit('/')
                .next()
                .unwrap_or("")
                .to_string();
            Package {
                name,
                location,
                local,
            }
        })
        .collect();

    Ok(Project {
        path: xcodeproj.to_path_buf(),
        name: xcodeproj
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default(),
        navigator,
        targets,
        packages,
        folder_paths,
    })
}

/// A workspace's projects and packages, from its
/// `contents.xcworkspacedata` (`FileRef`s in nested `Group`s; locations
/// `group:`, `container:`, `absolute:`, `self:`).
pub fn read_workspace(xcworkspace: &Path) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let text =
        std::fs::read_to_string(xcworkspace.join("contents.xcworkspacedata")).unwrap_or_default();
    let base = xcworkspace.parent().unwrap_or(Path::new("")).to_path_buf();
    let mut dirs = vec![base.clone()];
    let (mut projects, mut packages) = (Vec::new(), Vec::new());
    let resolve = |loc: &str, dir: &Path| -> Option<PathBuf> {
        let (kind, p) = loc.split_once(':')?;
        Some(match kind {
            "group" => dir.join(p),
            "container" => base.join(p),
            "absolute" => PathBuf::from(p),
            _ => return None,
        })
    };
    let mut rest = text.as_str();
    while let Some(i) = rest.find('<') {
        rest = &rest[i + 1..];
        let end = rest.find('>').unwrap_or(rest.len());
        let tag = &rest[..end];
        let location = tag
            .split("location = \"")
            .nth(1)
            .and_then(|l| l.split('"').next());
        if tag.starts_with("Group") {
            let dir = dirs.last().cloned().unwrap_or(base.clone());
            dirs.push(location.and_then(|l| resolve(l, &dir)).unwrap_or(dir));
        } else if tag.starts_with("/Group") {
            dirs.pop();
        } else if tag.starts_with("FileRef")
            && let Some(p) = location.and_then(|l| resolve(l, dirs.last().unwrap_or(&base)))
        {
            if p.extension().is_some_and(|x| x == "xcodeproj") {
                projects.push(p);
            } else if p.join("Package.swift").is_file() {
                packages.push(p);
            }
        }
        rest = &rest[end.min(rest.len())..];
    }
    (projects, packages)
}

/// The projects a container holds: a workspace's, or the project itself.
pub fn projects_of(container: &Path) -> Vec<Result<Project, String>> {
    if container.extension().is_some_and(|x| x == "xcworkspace") {
        read_workspace(container)
            .0
            .iter()
            .map(|p| read_project(p))
            .collect()
    } else {
        vec![read_project(container)]
    }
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
    fn parses_old_style_plists() {
        let v = parse(
            r#"// !$*UTF8*$!
            { a = 1; /* c */ b = ( x, "y z", ); c = { "d e" = "q\"uote"; }; path = "<group>"; f = "$(SRCROOT)/x"; g = x-y_z.swift; }"#,
        )
        .unwrap();
        assert_eq!(v.get_str("a"), Some("1"));
        assert_eq!(v.strs("b"), ["x", "y z"]);
        assert_eq!(v.get("c").unwrap().get_str("d e"), Some("q\"uote"));
        assert_eq!(v.get_str("path"), Some("<group>"));
        assert_eq!(v.get_str("f"), Some("$(SRCROOT)/x"));
        assert_eq!(v.get_str("g"), Some("x-y_z.swift"));
        assert!(parse("{ a = ; }").is_err());
    }

    #[test]
    fn reads_the_fixture_project() {
        let root = fixture();
        let p = read_project(&root.join("Notes.xcodeproj")).unwrap();
        assert_eq!(p.name, "Notes");
        let names: Vec<(&str, &str)> = p
            .targets
            .iter()
            .map(|t| (t.name.as_str(), t.kind.as_str()))
            .collect();
        assert_eq!(
            names,
            [
                ("Notes", "application"),
                ("NotesTests", "unit-test"),
                ("NotesKit", "framework")
            ]
        );
        // The navigator: synchronized folders and a group with its file.
        let top: Vec<String> = p
            .navigator
            .iter()
            .map(|i| match i {
                Item::Group { name, .. } | Item::File { name, .. } | Item::Folder { name, .. } => {
                    name.clone()
                }
            })
            .collect();
        assert_eq!(top, ["Notes", "NotesKit", "NotesTests"]);
        let Item::Group { children, path, .. } = &p.navigator[1] else {
            panic!("a group");
        };
        assert_eq!(path.as_deref(), Some(root.join("NotesKit").as_path()));
        let Item::File { path: file, id, .. } = &children[0] else {
            panic!("a file");
        };
        assert_eq!(file, &root.join("NotesKit/NoteFormatter.swift"));
        // Membership: by build phase, and by synchronized folder.
        assert_eq!(p.membership(file, Some(id)), ["NotesKit"]);
        assert_eq!(
            p.membership(&root.join("Notes/ContentView.swift"), None),
            ["Notes"]
        );
        assert_eq!(p.packages[0].name, "Shared");
        assert_eq!(p.packages[0].local, Some(root.join("Packages/Shared")));
    }

    #[test]
    fn reads_the_fixture_workspace() {
        let root = fixture();
        let (projects, packages) = read_workspace(&root.join("Notes.xcworkspace"));
        assert_eq!(projects, [root.join("Notes.xcodeproj")]);
        assert!(packages.is_empty());
        assert_eq!(projects_of(&root.join("Notes.xcworkspace")).len(), 1);
    }

    /// Chris's own projects parse (read only; skipped where absent).
    #[test]
    fn reads_real_projects_if_present() {
        let Some(home) = std::env::var_os("HOME") else {
            return;
        };
        for p in [
            "Development/Watcher/Watcher.xcodeproj",
            "Development/Noise Machine/Noise Machine.xcodeproj",
        ] {
            let path = Path::new(&home).join(p);
            if path.is_dir() {
                let project = read_project(&path).unwrap();
                assert!(!project.targets.is_empty(), "{p}");
            }
        }
    }
}
