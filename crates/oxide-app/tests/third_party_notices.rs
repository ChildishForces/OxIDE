//! THIRD-PARTY-NOTICES.txt is current (D-1102): it records the SHA-256 of
//! what it was written from (both lock files and the license files bundled
//! under `crates/`), computed as `tools/third-party-notices.py` does.

use sha2::Digest as _;
use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// A license or notice file, by name (the script's `LICENSE_NAME`).
fn is_license(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    [
        "license",
        "licence",
        "notice",
        "copying",
        "copyright",
        "unlicense",
    ]
    .iter()
    .any(|p| n.starts_with(p))
}

fn walk(dir: &Path, root: &Path, out: &mut Vec<String>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name().to_string_lossy().into_owned();
        let kind = entry.file_type().unwrap();
        if kind.is_dir() {
            if !["target", "node_modules", ".git"].contains(&name.as_str()) {
                walk(&entry.path(), root, out);
            }
        } else if kind.is_file() && is_license(&name) {
            let rel = entry.path().strip_prefix(root).unwrap().to_path_buf();
            let rel: Vec<_> = rel
                .iter()
                .map(|c| c.to_string_lossy().into_owned())
                .collect();
            out.push(rel.join("/"));
        }
    }
}

fn inputs_sha256(root: &Path) -> String {
    let mut files = Vec::new();
    walk(&root.join("crates"), root, &mut files);
    files.sort();
    let mut all = vec![
        "Cargo.lock".to_string(),
        "crates/oxide-lang-http/scripts/Cargo.lock".to_string(),
    ];
    all.extend(files);
    let mut h = sha2::Sha256::new();
    for rel in all {
        h.update(format!("{rel}\n"));
        h.update(std::fs::read(root.join(&rel)).unwrap());
    }
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

#[test]
fn third_party_notices_are_current() {
    let root = root();
    let notices = std::fs::read_to_string(root.join("THIRD-PARTY-NOTICES.txt")).unwrap();
    let recorded = notices
        .lines()
        .find_map(|l| l.strip_prefix("inputs_sha256: "))
        .expect("THIRD-PARTY-NOTICES.txt names its inputs' hash");
    assert_eq!(
        recorded,
        inputs_sha256(&root),
        "a dependency or a bundled license changed: run python3 tools/third-party-notices.py"
    );
}
