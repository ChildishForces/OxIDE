//! THIRD-PARTY-NOTICES.txt: the licenses of everything OxIDE ships that
//! isn't its own (D-1102, D-1106; the shell script of D-1103, ported in
//! D-1130 with the same output).
//!
//! It covers:
//! - the crates the `oxide` binary links, on every platform: `cargo tree -p
//!   oxide-app` over normal dependencies, so features resolve as `cargo
//!   build -p oxide-app` (the app's build step) resolves them;
//! - the crates in the HTTP Client's script engine (oxide-lang-http/scripts,
//!   a WASM component built into the binary), from its own manifest;
//! - the files OxIDE bundles from other projects (grammars, highlight
//!   queries, icons, keymaps, schemas, fonts): every LICENSE*, NOTICE* and
//!   COPYING* file under crates/, with the folder it covers.
//!
//! A crate's license, notice and copying files are read from cargo's
//! registry (or its git checkouts), fetched first (`cargo fetch`, every
//! platform's). Identical texts are written once, with what they apply to.
//! A crate without a license file of its own gets its license's standard
//! text from another crate's (one named for it, as LICENSE-MIT, or the only
//! file of a crate under that license alone).

use crate::{Result, cargo, output, root, run as run_cmd};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

const SCRIPTS: &str = "crates/oxide-lang-http/scripts/Cargo.toml";
const RULE: &str = "==============================================================================";
const DASH: &str = "------------------------------------------------------------------------------";

/// `notices [OUT]`.
pub fn run(args: &[String]) -> Result {
    let root = root();
    let out = match args {
        [] => root.join("target/THIRD-PARTY-NOTICES.txt"),
        [out] => PathBuf::from(out),
        _ => return Err("notices takes at most the output's path".into()),
    };
    write(&root, &out)
}

/// A shipped crate.
struct Crate {
    section: &'static str,
    name: String,
    version: String,
    license: String,
    repo: String,
    dir: PathBuf,
}

/// A text to include: for listing line `line`, described as `who`, read
/// from `path` (or `std:<id>`, a license's standard text, resolved later).
struct Entry {
    line: usize,
    who: String,
    path: String,
}

/// What a notices file covers: the product it's for, the task that
/// writes it, the `cargo tree` arguments of each section of crates, the
/// manifests to fetch first, and which folders of files bundled from other
/// projects ship too.
pub struct Spec {
    pub product: &'static str,
    pub by: &'static str,
    pub sections: &'static [(&'static str, &'static [&'static str])],
    pub manifests: &'static [Option<&'static str>],
    /// The folders (relative to the root) whose license files are listed
    /// as bundled: `crates` for everything, none for nothing.
    pub bundled: &'static [&'static str],
    /// Licenses' standard texts in the repository, by license id, for
    /// crates that ship none of their own and whose license no other
    /// crate's file gives.
    pub std_files: &'static [(&'static str, &'static str)],
}

/// The `oxide` binary's.
pub const OXIDE: Spec = Spec {
    product: "OxIDE",
    by: "cargo xtask notices",
    sections: &[
        ("Rust crates in the oxide binary", &["-p", "oxide-app"]),
        (
            "Rust crates in the HTTP Client's script engine",
            &["--manifest-path", SCRIPTS],
        ),
    ],
    manifests: &[None, Some(SCRIPTS)],
    bundled: &["crates"],
    std_files: &[],
};

/// The iOS companion app's (ADR 0026): the crates its Rust core links, and
/// the desktop's icons and Inter, which it bundles too (`ios::assets`).
pub const COMPANION: Spec = Spec {
    product: "OxIDE Companion",
    by: "cargo xtask ios-core",
    sections: &[(
        "Rust crates in the app's core",
        &["-p", "oxide-companion-client"],
    )],
    manifests: &[None],
    bundled: &["crates/oxide-render/fonts", "crates/oxide-ui/icons"],
    // UniFFI's crates ship no license file; its repository's is MPL 2.0's.
    std_files: &[("MPL-2.0", "apps/core/licenses/MPL-2.0.txt")],
};

/// The Android companion app's Rust core and what it bundles from the
/// desktop: the same as iOS's. Its Gradle build adds its libraries'.
pub const COMPANION_ANDROID: Spec = Spec {
    by: "cargo xtask android-core",
    ..COMPANION
};

/// Writes the `oxide` binary's notices to `out`.
pub fn write(root: &Path, out: &Path) -> Result {
    write_for(root, out, &OXIDE)
}

/// Writes `spec`'s notices to `out`.
pub fn write_for(root: &Path, out: &Path, spec: &Spec) -> Result {
    let cargo_home = std::env::var_os("CARGO_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| Path::new(&h).join(".cargo")))
        .ok_or("neither CARGO_HOME nor HOME is set")?;
    for &manifest in spec.manifests {
        let mut c = cargo();
        c.current_dir(root).args(["fetch", "--locked", "--quiet"]);
        if let Some(m) = manifest {
            c.args(["--manifest-path", m]);
        }
        run_cmd(&mut c)?;
    }
    let bundled = bundled(root, spec.bundled)?;
    let mut crates = Vec::new();
    for (section, args) in spec.sections {
        crates.extend(shipped(root, &cargo_home, section, args)?);
    }

    // The listing (line, text; a heading's text starts with "="), and the
    // texts for each line.
    let mut listing: Vec<(usize, String)> = Vec::new();
    let mut entries: Vec<Entry> = Vec::new();
    // Standard texts, by license id: the only file of a crate under one
    // license alone, then files named for their license.
    let mut std_texts: Vec<(String, String)> = Vec::new();
    let mut line = 0;
    let mut section = "";
    for c in &crates {
        if c.section != section {
            section = c.section;
            line += 1;
            listing.push((line, format!("={section}")));
        }
        line += 1;
        listing.push((
            line,
            format!("{} {}  {}  {}", c.name, c.version, c.license, c.repo),
        ));
        let mut found = Vec::new();
        for (name, path) in list_dir(&c.dir)? {
            if path.is_file() && is_license(&name) {
                entries.push(Entry {
                    line,
                    who: format!("{} {} ({name})", c.name, c.version),
                    path: path_str(&path)?,
                });
                found.push(path);
            }
        }
        let single = !c.license.is_empty() && !c.license.contains([' ', '/']);
        if single && found.len() == 1 {
            std_texts.push((c.license.clone(), path_str(&found[0])?));
        }
        if found.is_empty() {
            entries.push(Entry {
                line,
                who: format!("{} {} (no license)", c.name, c.version),
                path: "std:".into(),
            });
            for id in c.license.split(['/', '(', ')', ' ', '\t', '\n']) {
                if id.is_empty() || matches!(id, "OR" | "AND" | "WITH") {
                    continue;
                }
                entries.push(Entry {
                    line,
                    who: format!("{} {} ({id}, standard text)", c.name, c.version),
                    path: format!("std:{id}"),
                });
            }
        }
    }
    if !bundled.is_empty() {
        line += 1;
        listing.push((
            line,
            "=Files bundled from other projects (in OxIDE's source tree)".into(),
        ));
    }
    let mut folder = "";
    for f in &bundled {
        let dir = f.rsplit_once('/').map_or(f.as_str(), |(d, _)| d);
        if dir != folder {
            folder = dir;
            line += 1;
            listing.push((line, format!("{folder}/")));
        }
        entries.push(Entry {
            line,
            who: f.clone(),
            path: f.clone(),
        });
    }
    for e in &entries {
        if let Some(id) = named_standard(&e.path) {
            std_texts.push((id.into(), e.path.clone()));
        }
    }
    for (id, path) in spec.std_files {
        std_texts.push((id.to_string(), path.to_string()));
    }
    let mut standard: HashMap<&str, &str> = HashMap::new();
    for (id, path) in &std_texts {
        standard.entry(id.as_str()).or_insert(path.as_str());
    }

    // Each standard text resolved; a listing line left with no text is an
    // error.
    let mut have: BTreeMap<usize, usize> = BTreeMap::new();
    let mut resolved: Vec<(usize, &str, String)> = Vec::new();
    for e in &entries {
        let path = match e.path.strip_prefix("std:") {
            Some(id) => match standard.get(id) {
                Some(p) => p.to_string(),
                None => {
                    have.entry(e.line).or_insert(0);
                    continue;
                }
            },
            None => e.path.clone(),
        };
        *have.entry(e.line).or_insert(0) += 1;
        resolved.push((e.line, &e.who, path));
    }
    let missing: Vec<String> = have
        .iter()
        .filter(|(_, n)| **n == 0)
        .map(|(l, _)| {
            let text = listing.iter().find(|(n, _)| n == l).map_or("", |(_, t)| t);
            format!("{l} ({text})")
        })
        .collect();
    if !missing.is_empty() {
        return Err(format!(
            "no license text for listing line(s) {}",
            missing.join(", ")
        ));
    }

    // The texts, each once, numbered in order of first use.
    let mut numbers: HashMap<Vec<u8>, usize> = HashMap::new();
    let mut texts: Vec<Vec<u8>> = Vec::new();
    let mut users: Vec<String> = Vec::new();
    let mut refs: HashMap<usize, Vec<String>> = HashMap::new();
    for (line, who, path) in &resolved {
        let full = root.join(path);
        let bytes = std::fs::read(&full).map_err(|e| format!("{}: {e}", full.display()))?;
        let text = normalize(&bytes);
        let n = *numbers.entry(text.clone()).or_insert_with(|| {
            texts.push(text);
            users.push(String::new());
            texts.len()
        });
        refs.entry(*line).or_default().push(format!("#{n}"));
        users[n - 1].push_str(&format!("  {who}\n"));
    }

    let (product, by) = (spec.product, spec.by);
    let mut s = format!(
        "{product}: third-party notices\n\n\
         {product} is licensed under the Apache License, Version 2.0 (LICENSE, NOTICE).\n\
         It includes the third-party software listed below, under the licenses\n\
         that follow. Written by `{by}`; do not edit by hand.\n\n",
    );
    for (line, text) in &listing {
        match text.strip_prefix('=') {
            Some(title) => s.push_str(&format!("\n{RULE}\n{title}\n{RULE}\n\n")),
            None => {
                let r = refs.get(line).map(|r| r.join(", ")).unwrap_or_default();
                s.push_str(&format!("{text}  [{r}]\n"));
            }
        }
    }
    s.push_str(&format!("\n{RULE}\nLicense texts\n{RULE}\n"));
    let mut out_bytes = s.into_bytes();
    for (i, text) in texts.iter().enumerate() {
        out_bytes.extend_from_slice(
            format!("\n{DASH}\n#{}, for:\n{}{DASH}\n\n", i + 1, users[i]).as_bytes(),
        );
        out_bytes.extend_from_slice(text);
    }
    if let Some(dir) = out.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let tmp = out.with_extension("txt.tmp");
    std::fs::write(&tmp, &out_bytes).map_err(|e| format!("{}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, out).map_err(|e| format!("{}: {e}", out.display()))?;
    let mut folders: Vec<&str> = bundled
        .iter()
        .map(|f| f.rsplit_once('/').map_or(f.as_str(), |(d, _)| d))
        .collect();
    folders.dedup();
    println!(
        "wrote {}: {} crates, {} bundled folders, {} distinct texts, {} KiB",
        out.display(),
        crates.len(),
        folders.len(),
        texts.len(),
        out_bytes.len() / 1024
    );
    Ok(())
}

/// A license-like file name: LICENSE, LICENCE, NOTICE, COPYING, COPYRIGHT
/// or UNLICENSE, any case, anything after.
fn is_license(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    [
        "license",
        "licence",
        "notice",
        "copying",
        "copyright",
        "unlicense",
    ]
    .iter()
    .any(|p| lower.starts_with(p))
}

/// The license a file named for one holds (LICENSE-MIT, LICENSE.apache,
/// UNLICENSE), if it is one.
fn named_standard(path: &str) -> Option<&'static str> {
    let (_, name) = path.rsplit_once('/')?;
    let lower = name.to_ascii_lowercase();
    let named = lower.strip_prefix("licen").is_some_and(|rest| {
        let rest = rest
            .strip_prefix("se")
            .or_else(|| rest.strip_prefix("ce"))
            .unwrap_or("");
        let rest = rest.strip_prefix(['-', '_', '.']).unwrap_or(rest);
        ["mit", "apache", "zlib"]
            .iter()
            .any(|l| rest.starts_with(l))
    }) || lower.starts_with("unlicense");
    if !named {
        return None;
    }
    let upper = name.to_ascii_uppercase();
    Some(if upper.contains("MIT") {
        "MIT"
    } else if upper.contains("APACHE") {
        "Apache-2.0"
    } else if upper.contains("ZLIB") {
        "Zlib"
    } else {
        "Unlicense"
    })
}

/// A text as written: lines without their carriage returns, and no blank
/// lines at either end.
fn normalize(bytes: &[u8]) -> Vec<u8> {
    let mut lines: Vec<&[u8]> = bytes.split(|&b| b == b'\n').collect();
    // A final newline ends the last line rather than starting another.
    if lines.last().is_some_and(|l| l.is_empty()) {
        lines.pop();
    }
    let lines: Vec<&[u8]> = lines
        .into_iter()
        .map(|l| l.strip_suffix(b"\r").unwrap_or(l))
        .collect();
    let start = lines
        .iter()
        .position(|l| !l.is_empty())
        .unwrap_or(lines.len());
    let end = lines
        .iter()
        .rposition(|l| !l.is_empty())
        .map_or(start, |e| e + 1);
    let mut out = Vec::new();
    for l in &lines[start..end] {
        out.extend_from_slice(l);
        out.push(b'\n');
    }
    out
}

/// The license files bundled under `folders`, relative to the root, sorted
/// bytewise. Folders named target, node_modules or .git are skipped.
fn bundled(root: &Path, folders: &[&str]) -> Result<Vec<String>> {
    fn walk(root: &Path, rel: &str, out: &mut Vec<String>) -> Result {
        let dir = root.join(rel);
        let rd = std::fs::read_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        for e in rd {
            let e = e.map_err(|e| format!("{}: {e}", dir.display()))?;
            let name = e.file_name().to_string_lossy().into_owned();
            let path = format!("{rel}/{name}");
            let ty = e.file_type().map_err(|e| format!("{path}: {e}"))?;
            if matches!(name.as_str(), "target" | "node_modules" | ".git") {
                continue;
            }
            if ty.is_dir() {
                walk(root, &path, out)?;
            } else if ty.is_file() && is_license(&name) {
                out.push(path);
            }
        }
        Ok(())
    }
    let mut out = Vec::new();
    for folder in folders {
        walk(root, folder, &mut out)?;
    }
    out.sort();
    Ok(out)
}

/// The crates `cargo tree` lists for `args`, not the workspace's own,
/// sorted bytewise by their line.
fn shipped(
    root: &Path,
    cargo_home: &Path,
    section: &'static str,
    args: &[&str],
) -> Result<Vec<Crate>> {
    let text = output(cargo().current_dir(root).arg("tree").args(args).args([
        "-e",
        "normal",
        "--target",
        "all",
        "--prefix",
        "none",
        "--locked",
        "--format",
        "{p}|{l}|{r}",
    ]))?;
    let mut lines: Vec<String> = text
        .lines()
        .filter(|l| !l.is_empty())
        .map(|l| {
            let l = l.strip_suffix(" (*)").unwrap_or(l);
            l.replacen(" (proc-macro)|", "|", 1)
        })
        .collect();
    lines.sort();
    lines.dedup();
    let own = format!("({}/", root.display());
    let mut out = Vec::new();
    for l in lines {
        let mut fields = l.splitn(3, '|');
        let p = fields.next().unwrap_or("");
        let license = fields.next().unwrap_or("").to_string();
        let repo = fields.next().unwrap_or("").to_string();
        let name = p.split(' ').next().unwrap_or(p);
        let rest = p.split_once(" v").map_or(p, |(_, r)| r);
        let version = rest.split(' ').next().unwrap_or("");
        let src = if rest.contains(" (") {
            rest.split_once(' ').map_or("", |(_, s)| s)
        } else {
            ""
        };
        if src.starts_with(&own) {
            continue;
        }
        let dir = crate_dir(cargo_home, name, version, src)?;
        out.push(Crate {
            section,
            name: name.to_string(),
            version: version.to_string(),
            license,
            repo,
            dir,
        });
    }
    Ok(out)
}

/// Where a crate's sources are: in the registry (no source), or in a git
/// checkout (`(url#rev)`).
fn crate_dir(cargo_home: &Path, name: &str, version: &str, src: &str) -> Result<PathBuf> {
    let missing = || format!("no sources for {name} {version} {src}: fetch them (cargo fetch)");
    if src.is_empty() {
        let pattern = ["registry", "src", "*", &format!("{name}-{version}")];
        return glob(cargo_home, &pattern)
            .into_iter()
            .find(|d| d.is_dir())
            .ok_or_else(missing);
    }
    let Some((_, rev)) = src.rsplit_once('#') else {
        return Err(missing());
    };
    let rev: String = rev.chars().take(7).collect();
    let wanted = format!("name = \"{name}\"");
    let patterns: [&[&str]; 3] = [
        &["git", "checkouts", "*", &rev, "Cargo.toml"],
        &["git", "checkouts", "*", &rev, "*", "Cargo.toml"],
        &["git", "checkouts", "*", &rev, "*", "*", "Cargo.toml"],
    ];
    for pattern in patterns {
        for m in glob(cargo_home, pattern) {
            let names_it = std::fs::read_to_string(&m)
                .is_ok_and(|t| t.lines().any(|l| l.starts_with(&wanted)));
            if m.is_file() && names_it {
                return Ok(m.parent().unwrap().to_path_buf());
            }
        }
    }
    Err(missing())
}

/// The paths under `base` matching `segments` (`*`: any name not starting
/// with a dot), sorted bytewise as a shell sorts a glob's matches.
fn glob(base: &Path, segments: &[&str]) -> Vec<PathBuf> {
    let mut found = vec![base.to_path_buf()];
    for seg in segments {
        let mut next = Vec::new();
        for p in &found {
            if *seg == "*" {
                if let Ok(entries) = list_dir(p) {
                    next.extend(entries.into_iter().map(|(_, path)| path));
                }
            } else {
                let q = p.join(seg);
                if q.symlink_metadata().is_ok() {
                    next.push(q);
                }
            }
        }
        found = next;
    }
    found.sort_by(|a, b| a.as_os_str().cmp(b.as_os_str()));
    found
}

/// A folder's entries that a shell's `*` matches (not starting with a dot),
/// sorted bytewise by name.
fn list_dir(dir: &Path) -> Result<Vec<(String, PathBuf)>> {
    let rd = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut out: Vec<(String, PathBuf)> = rd
        .flatten()
        .map(|e| (e.file_name().to_string_lossy().into_owned(), e.path()))
        .filter(|(n, _)| !n.starts_with('.'))
        .collect();
    out.sort();
    Ok(out)
}

fn path_str(p: &Path) -> Result<String> {
    p.to_str()
        .map(str::to_string)
        .ok_or_else(|| format!("{} isn't UTF-8", p.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn license_like_names() {
        for yes in [
            "LICENSE",
            "license-mit",
            "Licence.txt",
            "NOTICE",
            "COPYING.LESSER",
            "UNLICENSE",
            "copyright",
        ] {
            assert!(is_license(yes), "{yes}");
        }
        for no in ["README", "xLICENSE", "Cargo.toml"] {
            assert!(!is_license(no), "{no}");
        }
        // Anything after counts, as the shell's `license*` did.
        assert!(is_license("LICENSES") && is_license("license.rs"));
    }

    #[test]
    fn files_named_for_their_license() {
        assert_eq!(named_standard("/r/x/LICENSE-MIT"), Some("MIT"));
        assert_eq!(
            named_standard("crates/a/license_apache.txt"),
            Some("Apache-2.0")
        );
        assert_eq!(named_standard("/r/LICENCE.zlib"), Some("Zlib"));
        assert_eq!(named_standard("/r/LICENSEMIT"), Some("MIT"));
        assert_eq!(named_standard("/r/UNLICENSE"), Some("Unlicense"));
        assert_eq!(named_standard("/r/LICENSE"), None);
        assert_eq!(named_standard("/r/LICENSE-BSD"), None);
        assert_eq!(named_standard("/r/COPYING-MIT"), None);
        assert_eq!(named_standard("std:MIT"), None);
    }

    #[test]
    fn texts_lose_carriage_returns_and_blank_ends() {
        assert_eq!(normalize(b"\n\r\nA\r\n\nB\n\n\n"), b"A\n\nB\n");
        assert_eq!(normalize(b"no newline"), b"no newline\n");
        assert_eq!(normalize(b" \nx\n"), b" \nx\n");
        assert_eq!(normalize(b""), b"");
        assert_eq!(normalize(b"\n\n"), b"");
    }

    #[test]
    fn globs_sort_as_a_shell_does() {
        let dir = crate::temp_dir("glob").unwrap();
        for p in ["b/x/f", "a-b/x/f", "a/x/f", ".h/x/f", "a/y/g"] {
            let path = dir.join(p);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "").unwrap();
        }
        let found: Vec<String> = glob(&dir, &["*", "x", "f"])
            .iter()
            .map(|p| p.strip_prefix(&dir).unwrap().display().to_string())
            .collect();
        assert_eq!(found, ["a-b/x/f", "a/x/f", "b/x/f"]);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
