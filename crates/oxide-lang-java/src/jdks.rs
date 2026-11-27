//! The JDKs on this machine (D-462), found as IntelliJ's JDK detection
//! does: macOS's `JavaVirtualMachines` folders (the system's and the
//! user's, where IntelliJ downloads them), Homebrew's `openjdk`s, SDKMAN's,
//! Gradle's downloaded toolchains, mise's and asdf's, `/usr/lib/jvm` on
//! Linux, Windows' usual folders, and `JAVA_HOME`. Each is read from its
//! `release` file (version and vendor). Files only: nothing is run.
//!
//! A project's own wish comes from `.java-version` (jenv), `.sdkmanrc`
//! (SDKMAN) or `.tool-versions` (asdf, mise): its major version picks the
//! newest JDK of that version for Automatic.

use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq)]
pub struct Jdk {
    /// Its home (canonical): the setting's value for it.
    pub home: PathBuf,
    /// `JAVA_VERSION` from `release`, e.g. `17.0.20.1`.
    pub version: String,
    /// `IMPLEMENTOR`, e.g. `Azul Systems, Inc.` (empty if unsaid).
    pub vendor: String,
}

impl Jdk {
    /// Its major version (`1.8.0_392` is 8, `17.0.2` is 17).
    pub fn major(&self) -> u32 {
        major(&self.version)
    }

    /// As the JDK picker shows it: `17 · Azul Systems 17.0.20.1`.
    pub fn label(&self) -> String {
        let vendor = self
            .vendor
            .trim_end_matches(", Inc.")
            .trim_end_matches(" Inc.");
        if vendor.is_empty() {
            format!("{} · {}", self.major(), self.version)
        } else {
            format!("{} · {vendor} {}", self.major(), self.version)
        }
    }
}

/// A version's major number: `1.8.0_392` is 8, `17.0.2` is 17, `25` 25.
pub fn major(version: &str) -> u32 {
    let mut parts = version
        .split(|c: char| !c.is_ascii_digit())
        .filter(|p| !p.is_empty());
    match parts.next().and_then(|p| p.parse().ok()) {
        Some(1) => parts.next().and_then(|p| p.parse().ok()).unwrap_or(1),
        Some(n) => n,
        None => 0,
    }
}

/// Where to look (the real places, or a test's folders).
pub struct Places {
    /// Folders whose entries may be JDKs.
    pub parents: Vec<PathBuf>,
    /// Folders that may be JDKs themselves (`JAVA_HOME`, Homebrew's).
    pub homes: Vec<PathBuf>,
}

impl Places {
    pub fn system() -> Self {
        let home = std::env::var_os("HOME").map(PathBuf::from);
        let mut parents: Vec<PathBuf> = vec![
            "/Library/Java/JavaVirtualMachines".into(),
            "/usr/lib/jvm".into(),
            "C:\\Program Files\\Java".into(),
            "C:\\Program Files\\Eclipse Adoptium".into(),
            "C:\\Program Files\\Zulu".into(),
            "C:\\Program Files\\Microsoft".into(),
        ];
        if let Some(h) = &home {
            for p in [
                "Library/Java/JavaVirtualMachines",
                ".jdks",
                ".sdkman/candidates/java",
                ".gradle/jdks",
                ".local/share/mise/installs/java",
                ".asdf/installs/java",
            ] {
                parents.push(h.join(p));
            }
        }
        let mut homes: Vec<PathBuf> = std::env::var_os("JAVA_HOME")
            .map(PathBuf::from)
            .into_iter()
            .collect();
        // Homebrew's `openjdk`, `openjdk@17`…, under both prefixes.
        for prefix in ["/opt/homebrew/opt", "/usr/local/opt"] {
            for e in std::fs::read_dir(prefix).into_iter().flatten().flatten() {
                if e.file_name().to_string_lossy().starts_with("openjdk") {
                    homes.push(e.path());
                }
            }
        }
        Self { parents, homes }
    }
}

/// The JDK at `dir`, if it's one: itself, or its macOS bundle's
/// `Contents/Home`, or Homebrew's `libexec/openjdk.jdk/Contents/Home`.
pub fn jdk_at(dir: &Path) -> Option<Jdk> {
    let candidates = [
        dir.to_path_buf(),
        dir.join("Contents/Home"),
        dir.join("libexec/openjdk.jdk/Contents/Home"),
    ];
    let home = candidates.into_iter().find(|h| {
        h.join("release").is_file()
            && (h.join("bin/java").is_file() || h.join("bin/java.exe").is_file())
    })?;
    let release = std::fs::read_to_string(home.join("release")).ok()?;
    let value = |key: &str| {
        release.lines().find_map(|l| {
            let (k, v) = l.split_once('=')?;
            (k.trim() == key).then(|| v.trim().trim_matches('"').to_string())
        })
    };
    let version = value("JAVA_VERSION")?;
    Some(Jdk {
        home: home.canonicalize().unwrap_or(home),
        version,
        vendor: value("IMPLEMENTOR").unwrap_or_default(),
    })
}

/// Every JDK found, newest first, each once (by its real home).
pub fn scan(places: &Places) -> Vec<Jdk> {
    let mut found: Vec<Jdk> = Vec::new();
    let mut add = |j: Option<Jdk>| {
        if let Some(j) = j
            && !found.iter().any(|f| f.home == j.home)
        {
            found.push(j);
        }
    };
    for h in &places.homes {
        add(jdk_at(h));
    }
    for parent in &places.parents {
        let mut entries: Vec<PathBuf> = std::fs::read_dir(parent)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .collect();
        entries.sort();
        for e in entries {
            add(jdk_at(&e));
        }
    }
    found.sort_by_key(|j| std::cmp::Reverse(version_key(&j.version)));
    found
}

fn version_key(v: &str) -> Vec<u32> {
    let mut key = vec![major(v)];
    key.extend(
        v.split(|c: char| !c.is_ascii_digit())
            .filter_map(|p| p.parse::<u32>().ok())
            .skip(1),
    );
    key
}

/// The setting's choices: Automatic, then each JDK.
pub fn choices(all: &[Jdk]) -> Vec<(String, String)> {
    let mut out = vec![("auto".to_string(), "Automatic".to_string())];
    out.extend(
        all.iter()
            .map(|j| (j.home.to_string_lossy().into_owned(), j.label())),
    );
    out
}

/// The major version a project asks for: `.java-version` (`17`,
/// `temurin64-17.0.2`), `.sdkmanrc` (`java=17.0.2-tem`), `.tool-versions`
/// (`java temurin-17.0.2+8`). The nearest file at or above `dir`.
pub fn wanted_major(dir: &Path) -> Option<u32> {
    for d in dir.ancestors() {
        if let Ok(t) = std::fs::read_to_string(d.join(".java-version")) {
            return version_in(t.trim());
        }
        if let Ok(t) = std::fs::read_to_string(d.join(".sdkmanrc")) {
            let v = t
                .lines()
                .find_map(|l| l.trim().strip_prefix("java="))?
                .to_string();
            return version_in(&v);
        }
        if let Ok(t) = std::fs::read_to_string(d.join(".tool-versions")) {
            let v = t
                .lines()
                .find_map(|l| l.trim().strip_prefix("java "))?
                .to_string();
            return version_in(v.trim());
        }
    }
    None
}

/// The version in a tool's spelling: the `-`-separated part that starts
/// with a digit (`temurin64-17.0.2` is 17, `21.0.2-tem` 21, `zulu-1.8.0`
/// 8), else the first run of digits.
fn version_in(s: &str) -> Option<u32> {
    let s = s
        .split('-')
        .find(|p| p.starts_with(|c: char| c.is_ascii_digit()))
        .unwrap_or(s);
    let start = s.find(|c: char| c.is_ascii_digit())?;
    let rest = &s[start..];
    let end = rest
        .find(|c: char| !(c.is_ascii_digit() || c == '.' || c == '_'))
        .unwrap_or(rest.len());
    Some(major(&rest[..end])).filter(|m| *m > 0)
}

/// The JDK a project uses: the one chosen (by its home), else for
/// Automatic the newest of the version the project asks for, else the
/// newest.
pub fn resolve<'a>(all: &'a [Jdk], chosen: &str, root: Option<&Path>) -> Option<&'a Jdk> {
    if chosen != "auto" && !chosen.is_empty() {
        let chosen = Path::new(chosen);
        if let Some(j) = all.iter().find(|j| j.home == chosen) {
            return Some(j);
        }
    }
    if let Some(want) = root.and_then(wanted_major)
        && let Some(j) = all.iter().find(|j| j.major() == want)
    {
        return Some(j);
    }
    all.first()
}
