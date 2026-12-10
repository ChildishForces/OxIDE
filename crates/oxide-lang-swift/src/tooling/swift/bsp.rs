//! OxIDE as sourcekit-lsp's build server for Xcode projects (ADR 0016,
//! D-341): `oxide --bsp <container>`, started by sourcekit-lsp from the
//! project's `buildServer.json` (written only when the maintainer agrees, see
//! [`write_config`]), speaking the Build Server Protocol over standard
//! input and output (LSP's framing).
//!
//! - **Arguments** per file come from `xcodebuild -showBuildSettingsForIndex
//!   -json build-for-testing` for each scheme (its test targets too; the
//!   plain question for a scheme without tests): what Xcode's own indexer
//!   uses, 1 to 2 s a scheme, no build. Cached under the user's cache folder, keyed by the
//!   container and its project files' times. A file no scheme builds (a
//!   test target only in a scheme's test action) borrows another target's
//!   arguments with its own module name and file, from the project model.
//! - **Prepare** (sourcekit-lsp asks before indexing a target) builds the
//!   target's scheme for this Mac (`platform=macOS`, as Run and previews
//!   do: a generic destination builds every architecture and rewrites
//!   their products, D-342) into the DerivedData folder Run uses
//!   (`crate::run::derived_data`), so the modules it imports
//!   exist.
//! - Targets are `xcode://<target name>`.

use std::collections::BTreeMap;
use std::io::{BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{Value, json};

/// The file sourcekit-lsp finds a build server through.
pub const FILE: &str = "buildServer.json";

/// Each file's target and compiler arguments, and each scheme's targets.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Index {
    pub files: BTreeMap<PathBuf, (String, Vec<String>)>,
    pub schemes: BTreeMap<String, Vec<String>>,
}

impl Index {
    fn to_json(&self) -> Value {
        json!({
            "files": self.files.iter().map(|(p, (t, a))| json!([p, t, a])).collect::<Vec<_>>(),
            "schemes": self.schemes,
        })
    }

    fn from_json(v: &Value) -> Option<Self> {
        let files = v["files"]
            .as_array()?
            .iter()
            .filter_map(|e| {
                let path = PathBuf::from(e[0].as_str()?);
                let target = e[1].as_str()?.to_string();
                let args = e[2]
                    .as_array()?
                    .iter()
                    .filter_map(|a| a.as_str().map(str::to_string))
                    .collect();
                Some((path, (target, args)))
            })
            .collect();
        let schemes = serde_json::from_value(v["schemes"].clone()).ok()?;
        Some(Self { files, schemes })
    }

    /// Add one scheme's `-showBuildSettingsForIndex -json`: `{ target:
    /// { file: { swiftASTCommandArguments, … } } }`.
    pub fn add(&mut self, scheme: &str, settings: &Value) {
        let Some(targets) = settings.as_object() else {
            return;
        };
        let names = self.schemes.entry(scheme.to_string()).or_default();
        for (target, files) in targets {
            if !names.contains(target) {
                names.push(target.clone());
            }
            for (file, info) in files.as_object().into_iter().flatten() {
                let args = info["swiftASTCommandArguments"]
                    .as_array()
                    .or_else(|| info["clangASTCommandArguments"].as_array());
                let Some(args) = args else {
                    continue;
                };
                let args: Vec<String> = args
                    .iter()
                    .filter_map(|a| a.as_str().map(str::to_string))
                    .collect();
                self.files
                    .entry(canonical(Path::new(file)))
                    .or_insert((target.clone(), args));
            }
        }
    }

    /// The arguments for `file`: its own, else (a file the schemes don't
    /// build) another target's with this file's module and itself.
    pub fn arguments(&self, file: &Path, module: Option<&str>) -> Option<Vec<String>> {
        if let Some((_, args)) = self.files.get(&canonical(file)) {
            return Some(args.clone());
        }
        let (_, base) = self.files.values().next()?;
        let mut out = Vec::new();
        let mut skip = false;
        for a in base {
            if skip {
                skip = false;
                out.push(module.unwrap_or("Main").to_string());
                continue;
            }
            if a == "-module-name" {
                skip = true;
                out.push(a.clone());
                continue;
            }
            // The base target's own sources.
            if a.ends_with(".swift") && Path::new(a).is_absolute() {
                continue;
            }
            out.push(a.clone());
        }
        out.push(file.to_string_lossy().into_owned());
        Some(out)
    }
}

/// A path with its links resolved (sourcekit-lsp says `/private/tmp`
/// where `xcodebuild` says `/tmp`), else as it is.
fn canonical(p: &Path) -> PathBuf {
    std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf())
}

/// `buildServer.json` for the project at `root` with `container` active:
/// this program as the build server.
pub fn config(root: &Path, container: &Path) -> Value {
    let exe = std::env::current_exe()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|_| "oxide".into());
    let rel = container
        .strip_prefix(root)
        .unwrap_or(container)
        .to_string_lossy()
        .into_owned();
    json!({
        "name": "OxIDE",
        "version": "1",
        "bspVersion": "2.2.0",
        "languages": ["swift", "objective-c", "objective-cpp", "c", "cpp"],
        "argv": [exe, "--bsp", rel],
    })
}

/// Whether the project's `buildServer.json` is OxIDE's.
pub fn is_ours(root: &Path) -> bool {
    std::fs::read_to_string(root.join(FILE))
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .is_some_and(|v| v["name"] == "OxIDE")
}

/// Write the project's `buildServer.json` (maintainer said yes, or it's
/// OxIDE's already and needs the program or container brought up to
/// date). Returns whether the file changed.
pub fn write_config(root: &Path, container: &Path) -> std::io::Result<bool> {
    let text = serde_json::to_string_pretty(&config(root, container)).unwrap_or_default() + "\n";
    let path = root.join(FILE);
    if std::fs::read_to_string(&path).is_ok_and(|t| t == text) {
        return Ok(false);
    }
    std::fs::write(path, text)?;
    Ok(true)
}

/// Where answers to "Set up code insight?" are kept (outside the project).
fn decisions() -> Option<PathBuf> {
    Some(
        PathBuf::from(std::env::var_os("HOME")?)
            .join("Library/Caches/OxIDE/build-server-declined.txt"),
    )
}

/// Whether the maintainer said Not Now for `root`.
pub fn declined(root: &Path) -> bool {
    decisions()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .is_some_and(|t| t.lines().any(|l| Path::new(l) == root))
}

/// Remember Not Now for `root`.
pub fn decline(root: &Path) {
    let Some(p) = decisions() else {
        return;
    };
    let mut t = std::fs::read_to_string(&p).unwrap_or_default();
    t.push_str(&format!("{}\n", root.display()));
    if let Some(dir) = p.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(p, t);
}

// ── the server ─────────────────────────────────────────────────────────

struct Server {
    root: PathBuf,
    container: PathBuf,
    index: Option<Index>,
    /// Targets by name, from the project model: their files, for a target
    /// no scheme builds.
    model: BTreeMap<String, Vec<PathBuf>>,
}

/// `xcodebuild` arguments naming the container.
fn container_args(container: &Path) -> [String; 2] {
    let flag = if container.extension().is_some_and(|x| x == "xcworkspace") {
        "-workspace"
    } else {
        "-project"
    };
    [flag.into(), container.to_string_lossy().into_owned()]
}

/// A cache file name for the container, by its path and its project
/// files' modification times.
fn cache_key(container: &Path) -> String {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    container.hash(&mut h);
    let projects: Vec<PathBuf> = if container.extension().is_some_and(|x| x == "xcworkspace") {
        crate::tooling::swift::xcode_model::read_workspace(container).0
    } else {
        vec![container.to_path_buf()]
    };
    for p in projects {
        if let Ok(t) = std::fs::metadata(p.join("project.pbxproj")).and_then(|m| m.modified()) {
            t.hash(&mut h);
        }
    }
    format!("{:016x}", h.finish())
}

impl Server {
    fn new(root: PathBuf, container: PathBuf) -> Self {
        let mut model = BTreeMap::new();
        for p in crate::tooling::swift::xcode_model::projects_of(&container)
            .into_iter()
            .flatten()
        {
            for t in &p.targets {
                let mut files = Vec::new();
                for f in &t.folders {
                    if let Some(dir) = p.folder_paths.get(f) {
                        collect_swift(dir, &mut files);
                    }
                }
                model.insert(t.name.clone(), files);
            }
        }
        Self {
            root,
            container,
            index: None,
            model,
        }
    }

    /// The index: the cache's, else asked of `xcodebuild` (each scheme's).
    fn index(&mut self) -> &Index {
        if self.index.is_none() {
            self.index = Some(load_index(&self.root, &self.container));
        }
        self.index.as_ref().expect("set above")
    }
}

/// The container's index: the cache's, else asked of `xcodebuild` and
/// cached (the build server's, and previews', D-342).
pub fn load_index(root: &Path, container: &Path) -> Index {
    let cache = std::env::var_os("HOME").map(|h| {
        PathBuf::from(h)
            .join("Library/Caches/OxIDE/build-server")
            .join(format!("{}.json", cache_key(container)))
    });
    let cached = cache
        .as_ref()
        .and_then(|c| std::fs::read_to_string(c).ok())
        .and_then(|t| serde_json::from_str(&t).ok())
        .and_then(|v| Index::from_json(&v));
    cached.unwrap_or_else(|| {
        let index = read_index(root, container);
        if let Some(c) = &cache {
            if let Some(dir) = c.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let _ = std::fs::write(c, index.to_json().to_string());
        }
        index
    })
}

/// `container_args` for a container (for previews).
pub fn xcodebuild_container(container: &Path) -> [String; 2] {
    container_args(container)
}

fn read_index(root: &Path, container: &Path) -> Index {
    let mut index = Index::default();
    let list = Command::new("xcodebuild")
        .arg("-list")
        .arg("-json")
        .args(container_args(container))
        .current_dir(root)
        .output()
        .ok()
        .and_then(|o| serde_json::from_slice::<Value>(&o.stdout).ok())
        .unwrap_or_default();
    let schemes: Vec<String> = list["workspace"]["schemes"]
        .as_array()
        .or_else(|| list["project"]["schemes"].as_array())
        .into_iter()
        .flatten()
        .filter_map(|s| s.as_str().map(str::to_string))
        .collect();
    for scheme in schemes {
        // For testing first: its test targets too (a scheme's tests
        // are only in its test action); a scheme without tests
        // answers only the plain question.
        for action in [Some("build-for-testing"), None] {
            let out = Command::new("xcodebuild")
                .args(container_args(container))
                .args(["-scheme", &scheme, "-configuration", "Debug"])
                .args(["-destination", "platform=macOS"])
                .arg("-derivedDataPath")
                .arg(crate::run::derived_data(root))
                .args(["-showBuildSettingsForIndex", "-json"])
                .args(action)
                .current_dir(root)
                .output();
            if let Ok(o) = out
                && let Ok(v) = serde_json::from_slice::<Value>(&o.stdout)
                && v.as_object().is_some_and(|m| !m.is_empty())
            {
                index.add(&scheme, &v);
                break;
            }
        }
    }
    index
}

impl Server {
    /// The target names: the index's, and the model's (all of them).
    fn targets(&mut self) -> Vec<String> {
        let mut names: Vec<String> = self.model.keys().cloned().collect();
        for (t, _) in self.index().files.values() {
            if !names.contains(t) {
                names.push(t.clone());
            }
        }
        names
    }

    fn sources(&mut self, target: &str) -> Vec<PathBuf> {
        let mut files: Vec<PathBuf> = self
            .index()
            .files
            .iter()
            .filter(|(_, (t, _))| t == target)
            .map(|(p, _)| p.clone())
            .collect();
        for f in self.model.get(target).into_iter().flatten() {
            if !files.contains(f) {
                files.push(f.clone());
            }
        }
        files
    }

    /// Build the scheme that builds `target` (else the first), so the
    /// modules it imports exist.
    fn prepare(&mut self, target: &str) {
        let scheme = {
            let index = self.index();
            index
                .schemes
                .iter()
                .find(|(_, ts)| ts.iter().any(|t| t == target))
                .or(index.schemes.iter().next())
                .map(|(s, _)| s.clone())
        };
        let Some(scheme) = scheme else {
            return;
        };
        let _ = Command::new("xcodebuild")
            .args(container_args(&self.container))
            .args(["-scheme", &scheme, "-configuration", "Debug"])
            .args(["-destination", "platform=macOS"])
            .arg("-derivedDataPath")
            .arg(crate::run::derived_data(&self.root))
            .args(["-quiet", "build"])
            .current_dir(&self.root)
            .output();
    }

    /// The target a file is in, by the model, for one the index lacks.
    fn model_target(&self, file: &Path) -> Option<String> {
        let file = canonical(file);
        self.model
            .iter()
            .find(|(_, files)| files.iter().any(|f| canonical(f) == file))
            .map(|(t, _)| t.clone())
    }

    /// An answer to `request` (`None` for a notification).
    fn handle(&mut self, method: &str, params: &Value) -> Option<Value> {
        let uri = |t: &str| format!("xcode://{t}");
        let target_of = |v: &Value| {
            v["uri"]
                .as_str()
                .and_then(|u| u.strip_prefix("xcode://"))
                .map(str::to_string)
        };
        Some(match method {
            "build/initialize" => {
                let dd = crate::run::derived_data(&self.root);
                json!({
                    "displayName": "OxIDE",
                    "version": "1",
                    "bspVersion": "2.2.0",
                    "capabilities": { "languageIds": ["swift", "objective-c", "c", "cpp", "objective-cpp"] },
                    "dataKind": "sourceKit",
                    "data": {
                        "indexDatabasePath": dd.join("Index.noindex/OxIDEDatabase"),
                        "indexStorePath": dd.join("Index.noindex/DataStore"),
                        "prepareProvider": true,
                        "sourceKitOptionsProvider": true,
                    },
                })
            }
            "workspace/buildTargets" => {
                let targets: Vec<Value> = self
                    .targets()
                    .iter()
                    .map(|t| {
                        json!({
                            "id": { "uri": uri(t) },
                            "displayName": t,
                            "baseDirectory": oxide_lsp::path_to_uri(&self.root),
                            "tags": [],
                            "languageIds": ["swift"],
                            "dependencies": [],
                            "capabilities": {},
                        })
                    })
                    .collect();
                json!({ "targets": targets })
            }
            "buildTarget/sources" => {
                let items: Vec<Value> = params["targets"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(target_of)
                    .map(|t| {
                        let sources: Vec<Value> = self
                            .sources(&t)
                            .iter()
                            .map(|f| {
                                json!({
                                    "uri": oxide_lsp::path_to_uri(f),
                                    "kind": 1,
                                    "generated": false,
                                    "dataKind": "sourceKit",
                                    "data": { "language": "swift", "kind": "source" },
                                })
                            })
                            .collect();
                        json!({ "target": { "uri": uri(&t) }, "sources": sources })
                    })
                    .collect();
                json!({ "items": items })
            }
            "textDocument/sourceKitOptions" => {
                let file = params["textDocument"]["uri"]
                    .as_str()
                    .and_then(oxide_lsp::uri_to_path);
                let Some(file) = file else {
                    return Some(Value::Null);
                };
                let module = target_of(&params["target"]).or_else(|| self.model_target(&file));
                match self.index().arguments(&file, module.as_deref()) {
                    Some(args) => json!({
                        "compilerArguments": args,
                        "workingDirectory": self.root,
                    }),
                    None => Value::Null,
                }
            }
            "buildTarget/prepare" => {
                for t in params["targets"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(target_of)
                {
                    self.prepare(&t);
                }
                Value::Null
            }
            "workspace/waitForBuildSystemUpdates" | "build/shutdown" => Value::Null,
            "workspace/didChangeWatchedFiles" => {
                // A project file changed: read the index again.
                let changed = params["changes"].as_array().into_iter().flatten().any(|c| {
                    c["uri"]
                        .as_str()
                        .is_some_and(|u| u.ends_with("project.pbxproj"))
                });
                if changed {
                    self.index = None;
                }
                return None;
            }
            _ => return None,
        })
    }
}

/// The `.swift` files under `dir`.
fn collect_swift(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        let name = e.file_name();
        if name.to_string_lossy().starts_with('.') {
            continue;
        }
        if p.is_dir() && p.extension().is_none() {
            collect_swift(&p, out);
        } else if p.extension().is_some_and(|x| x == "swift") {
            out.push(p);
        }
    }
}

/// Serve sourcekit-lsp: `oxide --bsp <container>` in the project's folder.
pub fn serve(root: PathBuf, container: &str) -> std::io::Result<()> {
    let container = root.join(container);
    let mut server = Server::new(root, container);
    let mut input = BufReader::new(std::io::stdin().lock());
    let mut output = std::io::stdout().lock();
    while let Some(msg) = oxide_lsp::read_message(&mut input)? {
        let method = msg["method"].as_str().unwrap_or("");
        // `OXIDE_BSP_LOG=file`: each request, for finding out what
        // sourcekit-lsp asks.
        if let Some(log) = std::env::var_os("OXIDE_BSP_LOG")
            && let Ok(mut f) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(log)
        {
            let p = msg["params"].to_string();
            let _ = writeln!(f, "{method} {}", &p[..p.len().min(300)]);
        }
        if method == "build/exit" {
            break;
        }
        let answer = server.handle(method, &msg["params"]);
        if let Some(id) = msg.get("id") {
            let reply =
                json!({ "jsonrpc": "2.0", "id": id, "result": answer.unwrap_or(Value::Null) });
            oxide_lsp::write_message(&mut output, &reply)?;
            output.flush()?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings() -> Value {
        json!({
            "Notes": {
                "/w/Notes/ContentView.swift": { "swiftASTCommandArguments": ["-module-name", "Notes", "-Onone", "/w/Notes/ContentView.swift", "/w/Notes/NotesApp.swift", "-sdk", "/SDK"] },
                "/w/Notes/NotesApp.swift": { "swiftASTCommandArguments": ["-module-name", "Notes", "-Onone", "/w/Notes/ContentView.swift", "/w/Notes/NotesApp.swift", "-sdk", "/SDK"] }
            }
        })
    }

    #[test]
    fn files_get_their_arguments_or_borrowed_ones() {
        let mut index = Index::default();
        index.add("Notes", &settings());
        assert_eq!(index.schemes["Notes"], ["Notes"]);
        let own = index
            .arguments(Path::new("/w/Notes/NotesApp.swift"), None)
            .unwrap();
        assert!(own.contains(&"-sdk".to_string()) && own.len() == 7);
        // A test file no scheme builds: Notes's flags, its own module and
        // itself, not Notes's sources.
        let borrowed = index
            .arguments(Path::new("/w/NotesTests/T.swift"), Some("NotesTests"))
            .unwrap();
        assert_eq!(
            borrowed,
            [
                "-module-name",
                "NotesTests",
                "-Onone",
                "-sdk",
                "/SDK",
                "/w/NotesTests/T.swift"
            ]
        );
        // The cache round-trips.
        assert_eq!(Index::from_json(&index.to_json()), Some(index));
    }

    #[test]
    fn the_server_answers_sourcekit_lsp() {
        let mut index = Index::default();
        index.add("Notes", &settings());
        let mut s = Server {
            root: PathBuf::from("/w"),
            container: PathBuf::from("/w/Notes.xcodeproj"),
            index: Some(index),
            model: BTreeMap::from([(
                "NotesTests".to_string(),
                vec![PathBuf::from("/w/NotesTests/T.swift")],
            )]),
        };
        let init = s.handle("build/initialize", &json!({})).unwrap();
        assert_eq!(init["data"]["sourceKitOptionsProvider"], true);
        let targets = s.handle("workspace/buildTargets", &json!({})).unwrap();
        let ids: Vec<&str> = targets["targets"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["id"]["uri"].as_str().unwrap())
            .collect();
        assert_eq!(ids, ["xcode://NotesTests", "xcode://Notes"]);
        let sources = s
            .handle(
                "buildTarget/sources",
                &json!({ "targets": [{ "uri": "xcode://Notes" }] }),
            )
            .unwrap();
        assert_eq!(sources["items"][0]["sources"].as_array().unwrap().len(), 2);
        let opts = s
            .handle(
                "textDocument/sourceKitOptions",
                &json!({ "textDocument": { "uri": "file:///w/NotesTests/T.swift" }, "target": { "uri": "xcode://NotesTests" }, "language": "swift" }),
            )
            .unwrap();
        assert_eq!(opts["compilerArguments"][1], "NotesTests");
        assert!(s.handle("build/initialized", &json!({})).is_none());
    }

    #[test]
    fn the_config_names_this_program() {
        let c = config(Path::new("/w"), Path::new("/w/Notes.xcworkspace"));
        assert_eq!(c["name"], "OxIDE");
        assert_eq!(c["argv"][1], "--bsp");
        assert_eq!(c["argv"][2], "Notes.xcworkspace");
    }
}
