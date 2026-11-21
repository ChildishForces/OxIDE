//! D-070: platform crates never name a language or its tools; those live in
//! Language Profiles. This fails if one does (comments and the LSP crate's
//! end-to-end test against a real server are allowed).

use std::path::Path;

const PLATFORM: &[&str] = &[
    "oxide-render",
    "oxide-ui",
    "oxide-text",
    "oxide-editor",
    "oxide-lsp",
    "oxide-syntax",
    "oxide-workbench",
];
const FORBIDDEN: &[&str] = &[
    "cargo",
    "Cargo.toml",
    "rust-analyzer",
    "rust_like",
    "rustfmt",
    "tsserver",
    "typescript",
];
const ALLOWED_FILES: &[&str] = &[
    "oxide-lsp/src/tests.rs",
    "oxide-workbench/tests/profile_boundary.rs",
];

fn sources(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() {
            sources(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

#[test]
fn platform_crates_name_no_language() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut found = Vec::new();
    for krate in PLATFORM {
        let mut files = Vec::new();
        sources(&crates.join(krate).join("src"), &mut files);
        sources(&crates.join(krate).join("tests"), &mut files);
        for f in files {
            let rel = f
                .strip_prefix(&crates)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            if ALLOWED_FILES.contains(&rel.as_str()) {
                continue;
            }
            for (n, line) in std::fs::read_to_string(&f).unwrap().lines().enumerate() {
                let code = line.split("//").next().unwrap_or("");
                for word in FORBIDDEN {
                    if code.to_lowercase().contains(&word.to_lowercase()) {
                        found.push(format!("{rel}:{}: `{word}`: {}", n + 1, line.trim()));
                    }
                }
            }
        }
    }
    assert!(
        found.is_empty(),
        "language-specific code in platform crates (move it to a profile):\n{}",
        found.join("\n")
    );
}
