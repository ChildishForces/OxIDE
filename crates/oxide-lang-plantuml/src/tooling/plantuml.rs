//! Drawing with PlantUML: its jar (downloaded once you agree) run with a
//! Java on the machine, `-tsvg -pipe`, one diagram at a time on a worker;
//! each kept (in memory and in the cache folder) by its text and theme, so
//! a preview drawn again shows it at once.

use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use oxide_workbench::language::{self, DownloadFile, ServerDownload};

/// PlantUML 1.2026.10, its MIT edition (the GPL one draws more kinds of
/// diagram; MIT is enough for UML and keeps OxIDE's licensing simple).
pub fn download() -> ServerDownload {
    ServerDownload {
        what: "PlantUML 1.2026.10",
        folder: "plantuml-mit-1.2026.10",
        files: vec![DownloadFile {
            os: "any",
            arch: "any",
            url: "https://github.com/plantuml/plantuml/releases/download/v1.2026.10/plantuml-mit-1.2026.10.jar",
            checksum: "30a66b81a16127fd3ec560992f31964fe9ae3f1233c614ef4558a4558a21489e",
            bytes: 18_292_750,
        }],
        prune: Vec::new(),
    }
}

/// Diagrams drawn (by key), and those being drawn.
static DRAWN: Mutex<Option<HashMap<u64, Result<String, String>>>> = Mutex::new(None);
static DRAWING: Mutex<Option<HashSet<u64>>> = Mutex::new(None);

/// The diagram's text whole: `@startuml … @enduml` added if it has no
/// `@start…` line of its own.
fn whole(source: &str) -> String {
    let t = source.trim();
    if t.lines().any(|l| l.trim_start().starts_with("@start")) {
        format!("{t}\n")
    } else {
        format!("@startuml\n{t}\n@enduml\n")
    }
}

fn key(source: &str, dark: bool) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    source.hash(&mut h);
    dark.hash(&mut h);
    download().folder.hash(&mut h);
    h.finish()
}

fn cache_file(key: u64) -> Option<PathBuf> {
    oxide_workbench::state::cache_dir().map(|d| d.join("plantuml").join(format!("{key:016x}.svg")))
}

/// The diagram, drawn already, or what's happening.
pub fn render(source: &str, dark: bool) -> Result<String, String> {
    let text = whole(source);
    let k = key(&text, dark);
    if let Some(r) = DRAWN.lock().ok().and_then(|m| m.as_ref()?.get(&k).cloned()) {
        return r;
    }
    if let Some(svg) = cache_file(k).and_then(|f| std::fs::read_to_string(f).ok()) {
        remember(k, Ok(svg.clone()));
        return Ok(svg);
    }
    let d = download();
    if !d.ready() {
        if language::tool_declined(&d) {
            return Err(
                "PlantUML isn't downloaded (you chose Not Now); OxIDE asks again when it next starts"
                    .into(),
            );
        }
        language::request_tool("PlantUML diagrams", &d);
        return Err("Waiting for PlantUML to be downloaded…".into());
    }
    let Some(java) = find_java() else {
        return Err(
            "PlantUML needs Java: install a JDK (or set JAVA_HOME) to draw diagrams".into(),
        );
    };
    let Some(dir) = d.dir() else {
        return Err("there's no data folder for PlantUML".into());
    };
    // One worker per diagram, once.
    {
        let mut drawing = DRAWING.lock().map_err(|e| e.to_string())?;
        let set = drawing.get_or_insert_with(HashSet::new);
        if !set.insert(k) {
            return Err("Drawing the diagram…".into());
        }
    }
    let _ = std::thread::Builder::new()
        .name("plantuml".into())
        .spawn(move || {
            let r = draw(&java, &dir, &text, dark);
            if let (Ok(svg), Some(f)) = (&r, cache_file(k)) {
                if let Some(p) = f.parent() {
                    let _ = std::fs::create_dir_all(p);
                }
                let _ = std::fs::write(f, svg);
            }
            remember(k, r);
            if let Ok(mut d) = DRAWING.lock()
                && let Some(s) = d.as_mut()
            {
                s.remove(&k);
            }
            language::diagrams_changed();
        });
    Err("Drawing the diagram…".into())
}

fn remember(k: u64, r: Result<String, String>) {
    if let Ok(mut m) = DRAWN.lock() {
        m.get_or_insert_with(HashMap::new).insert(k, r);
    }
}

/// PlantUML's SVG for `text`, from the jar unpacked in `dir`.
pub fn draw(java: &Path, dir: &Path, text: &str, dark: bool) -> Result<String, String> {
    let mut cmd = Command::new(java);
    cmd.arg("-Djava.awt.headless=true")
        .arg("-cp")
        .arg(dir)
        .arg("net.sourceforge.plantuml.Run")
        .args(["-tsvg", "-pipe", "-charset", "UTF-8"]);
    if dark {
        cmd.arg("-darkmode");
    }
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("can't start Java: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(text.as_bytes())
            .map_err(|e| e.to_string())?;
    }
    let mut out = child.stdout.take().ok_or("no output")?;
    let reader = std::thread::spawn(move || {
        let mut s = Vec::new();
        let _ = out.read_to_end(&mut s);
        s
    });
    // A minute at most (Java's first start is the slow part).
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if start.elapsed() > Duration::from_secs(60) => {
                let _ = child.kill();
                return Err("PlantUML took too long".into());
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(e) => return Err(e.to_string()),
        }
    }
    let svg = String::from_utf8_lossy(&reader.join().unwrap_or_default()).into_owned();
    // A diagram with a mistake comes back as PlantUML's picture of the
    // mistake (and a failing status): shown, as IntelliJ's plugin does.
    let start = svg.find("<svg").ok_or_else(|| {
        let mut err = String::new();
        if let Some(mut e) = child.stderr.take() {
            let _ = e.read_to_string(&mut err);
        }
        let first = err
            .lines()
            .find(|l| !l.trim().is_empty())
            .unwrap_or("no picture came back");
        format!("PlantUML: {first}")
    })?;
    Ok(svg[start..].to_string())
}

/// A `java` to run PlantUML with: `JAVA_HOME`'s, macOS's chosen JDK, one
/// on the `PATH`, or a runtime OxIDE downloaded (Java's language server's).
pub fn find_java() -> Option<PathBuf> {
    let exe = if cfg!(windows) { "java.exe" } else { "java" };
    if let Some(h) = std::env::var_os("JAVA_HOME") {
        let j = PathBuf::from(h).join("bin").join(exe);
        if j.is_file() {
            return Some(j);
        }
    }
    if cfg!(target_os = "macos") {
        // `/usr/bin/java` is only a stub asking to install one.
        let out = Command::new("/usr/libexec/java_home")
            .stderr(Stdio::null())
            .output()
            .ok()
            .filter(|o| o.status.success())?;
        let home = String::from_utf8_lossy(&out.stdout).trim().to_string();
        let j = PathBuf::from(home).join("bin/java");
        if j.is_file() {
            return Some(j);
        }
    } else if let Some(paths) = std::env::var_os("PATH") {
        for d in std::env::split_paths(&paths) {
            let j = d.join(exe);
            if j.is_file() {
                return Some(j);
            }
        }
    }
    downloaded_runtime(exe)
}

/// A Java runtime in OxIDE's downloads (`jbr…` folders).
fn downloaded_runtime(exe: &str) -> Option<PathBuf> {
    let dir = oxide_workbench::state::data_dir()?.join("downloads");
    std::fs::read_dir(dir).ok()?.flatten().find_map(|e| {
        let name = e.file_name().to_string_lossy().to_ascii_lowercase();
        if !(name.starts_with("jbr") || name.contains("jdk")) {
            return None;
        }
        [
            e.path().join("Contents/Home/bin").join(exe),
            e.path().join("bin").join(exe),
        ]
        .into_iter()
        .find(|p| p.is_file())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diagrams_made_whole_and_keyed() {
        assert_eq!(whole("A -> B"), "@startuml\nA -> B\n@enduml\n");
        assert_eq!(
            whole("@startuml\nA -> B\n@enduml"),
            "@startuml\nA -> B\n@enduml\n"
        );
        assert_ne!(key("a", true), key("a", false));
        assert_eq!(download().file().map(|f| f.bytes), Some(18_292_750));
    }

    /// The real thing, given PlantUML unpacked in a folder of the test's
    /// own (`OXIDE_TEST_PLANTUML`) and a Java; else nothing to check.
    #[test]
    fn draws_with_the_jar() {
        let (Some(java), Some(dir)) = (
            find_java(),
            std::env::var_os("OXIDE_TEST_PLANTUML").map(PathBuf::from),
        ) else {
            return;
        };
        let svg = draw(&java, &dir, &whole("Alice -> Bob: hi"), false).unwrap();
        assert!(svg.starts_with("<svg") && svg.contains("Alice"), "{svg}");
        let dark = draw(&java, &dir, &whole("Alice -> Bob: hi"), true).unwrap();
        assert_ne!(svg, dark, "dark mode");
        // A mistake: PlantUML's picture of it.
        let bad = draw(&java, &dir, &whole("Alice -> : ("), false).unwrap();
        assert!(bad.starts_with("<svg"));
    }
}
