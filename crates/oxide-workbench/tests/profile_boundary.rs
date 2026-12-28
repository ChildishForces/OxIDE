//! D-070: platform crates never name a language or its tools; those live in
//! language crates (`oxide-lang-*`), whose tooling (what were profiles) is in their `src/tooling/` (ADR 0021). This
//! fails if one does (comments and the LSP crate's end-to-end test against
//! a real server are allowed).
//!
//! ADR 0006: language crates hold what a language is, not its tooling.
//! They may name their language server and the files it loads projects
//! from, but never run a build tool or name its commands, with one
//! exception (D-174, the maintainer): their run configuration templates, in
//! `src/run.rs`, which run and debug the language's programs with its
//! tools.

use std::path::Path;

const PLATFORM: &[&str] = &[
    "oxide-render",
    "oxide-ui",
    "oxide-text",
    "oxide-editor",
    "oxide-lsp",
    "oxide-acp",
    "oxide-syntax",
    "oxide-git",
    "oxide-vcs",
    "oxide-dap",
    "oxide-index",
    "oxide-net",
    "oxide-workbench",
    "oxide-plugins",
    "oxide-voice",
    "oxide-update",
    "oxide-companion-proto",
    "oxide-companion",
];
const FORBIDDEN: &[&str] = &[
    "cargo",
    "Cargo.toml",
    "rust-analyzer",
    // Coding agents are contributions too (ADR 0014).
    "claude",
    "codex",
    "gemini",
    "opencode",
    "rust_like",
    "rustfmt",
    "tsserver",
    "typescript",
    // Swift (D-331).
    "swift",
    "sourcekit",
    "xcodebuild",
    "simctl",
    // Version control systems but Git, the first (ADR 0027).
    "oxide-vcs-lore",
    "oxide_vcs_lore",
    "\"lore\"",
    "oxide-vcs-jj",
    "oxide_vcs_jj",
    "\"jj\"",
];
const ALLOWED_FILES: &[&str] = &[
    "oxide-lsp/src/tests.rs",
    "oxide-workbench/tests/profile_boundary.rs",
];

/// Tools a language crate keeps to its run configuration templates
/// (`RUN_TEMPLATES`): running processes, and build tools' commands (as
/// string literals).
const NOT_IN_LANGUAGES: &[&str] = &[
    "std::process",
    "Command::new",
    "\"cargo\"",
    "clippy",
    "\"npm\"",
    "\"tsc\"",
    // Not `"swift"`: the tool is named as its language is (D-331).
    "xcodebuild",
    "simctl",
];

/// A forbidden word allowed in one file, and why.
const ALLOWED_IN_LANGUAGES: &[(&str, &str)] = &[
    // TypeScript 7's `tsc` is its language server (`tsc --lsp --stdio`),
    // which a language contributes; only finding it lives here, by its
    // files (D-371). Running it as a compiler stays a profile's.
    ("oxide-lang-typescript/src/server.rs", "\"tsc\""),
    // The package manager that fetches servers and agents is a setting
    // whose values name them; only the command line is built here, the
    // platform runs it (D-408).
    ("oxide-lang-typescript/src/packages.rs", "\"npm\""),
];

/// Where a language crate's run configuration templates live (D-174).
const RUN_TEMPLATES: &str = "src/run.rs";
/// Where a language crate's tooling lives (ADR 0021): what were profiles.
const TOOLING: &str = "src/tooling/";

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

/// The platform files that may run package runners (D-708): the ACP
/// registry's distribution kinds (`npx`, `uvx`), the same for every
/// agent, and the built-in agents' `npx` fallback. No other platform file
/// names one in code.
const PACKAGE_RUNNERS: &[&str] = &["\"npm\"", "\"npx\"", "\"uvx\""];
const RUNNERS_ALLOWED: &[&str] = &[
    "oxide-workbench/src/agent_registry.rs",
    "oxide-workbench/src/agents.rs",
];

#[test]
fn package_runners_stay_with_agent_distribution() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut found = Vec::new();
    for krate in PLATFORM {
        let mut files = Vec::new();
        sources(&crates.join(krate).join("src"), &mut files);
        for f in files {
            let rel = f
                .strip_prefix(&crates)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            if RUNNERS_ALLOWED.contains(&rel.as_str()) {
                continue;
            }
            let text = std::fs::read_to_string(&f).unwrap();
            // Tests' sample data (a server's JSON) may name them.
            let code = text.split("#[cfg(test)]").next().unwrap_or("");
            for (n, line) in code.lines().enumerate() {
                let code = line.split("//").next().unwrap_or("");
                for word in PACKAGE_RUNNERS {
                    if code.contains(word) {
                        found.push(format!("{rel}:{}: {word}: {}", n + 1, line.trim()));
                    }
                }
            }
        }
    }
    assert!(
        found.is_empty(),
        "package runners outside the agents' distribution (D-708):\n{}",
        found.join("\n")
    );
}

/// The platform's documentation pages (D-431) name no language or tool
/// either: those go in a profile's (or agent's) own pages.
#[test]
fn platform_docs_name_no_language() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/docs/pages");
    let mut found = Vec::new();
    for e in std::fs::read_dir(&dir).unwrap().flatten() {
        let p = e.path();
        if p.extension().is_none_or(|x| x != "md") {
            continue;
        }
        let name = p.file_name().unwrap().to_string_lossy().into_owned();
        for (n, line) in std::fs::read_to_string(&p).unwrap().lines().enumerate() {
            let lower = line.to_lowercase();
            for word in FORBIDDEN.iter().chain(&["xcode", "npm", "rust-"]) {
                if lower.contains(&word.to_lowercase()) {
                    found.push(format!("{name}:{}: `{word}`", n + 1));
                }
            }
        }
    }
    assert!(
        found.is_empty(),
        "platform docs naming a language or tool:\n{}",
        found.join("\n")
    );
}

/// The platform's own word list for the spellchecker (D-723) names no
/// language or tool either: a language's words come with it
/// (`LanguageContributions::dictionary`). (The English dictionary has
/// "cargo" and "swift" as the words they are; it isn't checked.)
#[test]
fn platform_dictionary_names_no_language() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/spell/programming.dic");
    let extra = [
        "rust",
        "rustc",
        "rustup",
        "rustdoc",
        "clippy",
        "serde",
        "usize",
        "isize",
        "javascript",
        "tsx",
        "jdk",
        "jvm",
        "kotlin",
        "python",
        "py",
        "golang",
        "csharp",
        "dotnet",
        "docker",
        "dockerfile",
        "constexpr",
        "npm",
        "xcode",
    ];
    let mut found = Vec::new();
    for (n, line) in std::fs::read_to_string(&path).unwrap().lines().enumerate() {
        let word = line.trim().to_lowercase();
        if FORBIDDEN.iter().any(|f| f.to_lowercase() == word) || extra.contains(&word.as_str()) {
            found.push(format!("programming.dic:{}: `{word}`", n + 1));
        }
    }
    assert!(
        found.is_empty(),
        "the platform's dictionary naming a language or tool (move it to the language's):\n{}",
        found.join("\n")
    );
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

#[test]
fn language_crates_bring_no_tooling() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut found = Vec::new();
    let mut checked = 0;
    for e in std::fs::read_dir(&crates).unwrap().flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if !name.starts_with("oxide-lang-") {
            continue;
        }
        checked += 1;
        let mut files = Vec::new();
        sources(&e.path().join("src"), &mut files);
        for f in files {
            let rel = f
                .strip_prefix(&crates)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            if rel == format!("{name}/{RUN_TEMPLATES}")
                || rel.starts_with(&format!("{name}/{TOOLING}"))
            {
                continue;
            }
            for (n, line) in std::fs::read_to_string(&f).unwrap().lines().enumerate() {
                let code = line.split("//").next().unwrap_or("");
                // Its own id runs nothing (tests name their folders by it).
                let code = code.replace("std::process::id()", "");
                for word in NOT_IN_LANGUAGES {
                    if ALLOWED_IN_LANGUAGES.contains(&(rel.as_str(), *word)) {
                        continue;
                    }
                    if code.to_lowercase().contains(&word.to_lowercase()) {
                        found.push(format!("{rel}:{}: `{word}`: {}", n + 1, line.trim()));
                    }
                }
            }
        }
    }
    assert!(checked > 0, "no language crates found");
    assert!(
        found.is_empty(),
        "tooling in language crates (only their run configuration templates, src/run.rs, \
         and their tooling, src/tooling/, may run tools; ADR 0021):\n{}",
        found.join("\n")
    );
}
