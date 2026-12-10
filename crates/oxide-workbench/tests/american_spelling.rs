//! The UI's text is written in American English, which English (UK)
//! respells (`ui_language/british.rs`). This fails if a string literal
//! outside tests uses a British spelling the pack would make (`colour`,
//! `cancelled`, `licence`), so it shows as written whichever English is
//! chosen. Comments may be in any English, and protocols' and data's
//! words (`ALLOWED`) are what they are.

use std::collections::HashSet;
use std::path::Path;

/// (File, the literal's text containing the word): words that aren't the
/// UI's.
const ALLOWED: &[(&str, &str)] = &[
    // GitHub Actions' function names and conclusions.
    ("oxide-lang-yaml/src/tooling/ci/github.rs", "cancelled"),
    // GitHub's GraphQL check conclusion.
    ("oxide-workbench/src/github_pr.rs", "CANCELLED"),
    // The Agent Client Protocol's outcome and stop reasons.
    ("oxide-acp/src/lib.rs", "cancelled"),
    ("oxide-workbench/src/agents.rs", "cancelled"),
    ("oxide-workbench/src/agents/log.rs", "cancelled"),
    // File names agents' logs recognise.
    ("oxide-workbench/src/agents/log.rs", "licence"),
    // File names the license icon recognizes (D-1128).
    ("oxide-ui/src/icons.rs", "licence"),
    // Names a shader's or a preview's colours go by.
    ("oxide-workbench/src/shader_pane.rs", "colour"),
    ("oxide-lang-shaders/src/glsl_es.rs", "colour"),
    ("oxide-workbench/src/preview_look.rs", "grey"),
    // Theme keys.
    ("oxide-ui/src/theme/tokens.rs", "console.grey"),
    ("oxide-ui/src/theme/tokens.rs", "text_grey"),
    // The Grammar dialect's help names both spellings.
    ("oxide-workbench/src/spell/grammar.rs", "color or colour"),
    // JSONPath's example data (a book's title).
    ("oxide-lang-http/scripts/src/jsonpath.rs", "Sword of Honour"),
    // The settings search finds pages by either English.
    ("oxide-workbench/src/settings_dialog.rs", "colours"),
];

/// The British words English (UK) makes: the pack's values.
fn british() -> HashSet<String> {
    let pack = include_str!("../src/ui_language/en-GB.toml");
    pack.lines()
        .filter_map(|l| l.split_once(" = \""))
        .map(|(_, v)| v.trim_end_matches('"').to_string())
        .collect()
}

/// Is `path` test code by its place (`tests.rs`, `*_tests.rs`, `tests/`,
/// `benches/`), or English (UK)'s own generator?
fn test_file(path: &Path) -> bool {
    let s = path.to_string_lossy();
    if s.ends_with("ui_language/british.rs") {
        return true;
    }
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy())
        .unwrap_or_default();
    name == "tests.rs"
        || name.ends_with("_tests.rs")
        || s.contains("/tests/")
        || s.contains("/benches/")
}

/// The string literals of `src` outside comments and `#[cfg(test)]`
/// items: (line, text).
fn literals(src: &str) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    // Inside a test item: the indent its closing `}` has.
    let mut skip_to: Option<usize> = None;
    let mut lines = src.lines().enumerate().peekable();
    while let Some((i, line)) = lines.next() {
        let t = line.trim_start();
        let indent = line.len() - t.len();
        if let Some(n) = skip_to {
            if indent == n && t.starts_with('}') {
                skip_to = None;
            }
            continue;
        }
        if t.starts_with("#[cfg(test)]") {
            // The item it marks: to its closing brace (rustfmt's
            // indentation), unless it's one line (`mod tests;`).
            let one_line = lines
                .peek()
                .is_some_and(|(_, l)| l.trim_end().ends_with(';'));
            if !one_line {
                skip_to = Some(indent);
            }
            continue;
        }
        if t.starts_with("//") {
            continue;
        }
        let code = line.split(" // ").next().unwrap_or(line);
        let b = code.as_bytes();
        let mut k = 0;
        while k < b.len() {
            if b[k] == b'\'' && k + 2 < b.len() && b[k + 2] == b'\'' {
                // A char literal ('"').
                k += 3;
                continue;
            }
            if b[k] == b'"' {
                let start = k + 1;
                k += 1;
                while k < b.len() && b[k] != b'"' {
                    if b[k] == b'\\' {
                        k += 1;
                    }
                    k += 1;
                }
                out.push((i + 1, code[start..k.min(code.len())].to_string()));
            }
            k += 1;
        }
    }
    out
}

fn walk(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            if p.file_name().is_some_and(|n| n == "target") {
                continue;
            }
            walk(&p, out);
        } else if p.extension().is_some_and(|e| e == "rs") {
            out.push(p);
        }
    }
}

#[test]
fn the_ui_s_text_is_american_english() {
    let british = british();
    assert!(british.len() > 2000);
    // Tests run in the crate's folder.
    let crates = Path::new("..");
    let mut files = Vec::new();
    walk(crates, &mut files);
    let mut found = Vec::new();
    for f in files.iter().filter(|f| !test_file(f)) {
        let rel = f
            .strip_prefix(crates)
            .unwrap()
            .to_string_lossy()
            .to_string();
        let Ok(src) = std::fs::read_to_string(f) else {
            continue;
        };
        for (line, lit) in literals(&src) {
            let allowed = ALLOWED
                .iter()
                .any(|(file, text)| rel == *file && lit.contains(text));
            if allowed {
                continue;
            }
            for w in lit.split(|c: char| !c.is_ascii_alphabetic()) {
                if british.contains(&w.to_ascii_lowercase()) {
                    found.push(format!("{rel}:{line}: {w} in \"{lit}\""));
                }
            }
        }
    }
    assert!(
        found.is_empty(),
        "British spellings in the UI's text (write American English; English (UK) respells it):\n{}",
        found.join("\n")
    );
}

/// The documentation pages' prose (outside code), which the
/// documentation window respells as the UI's English.
#[test]
fn the_documentation_is_american_english() {
    let british = british();
    // Tests run in the crate's folder.
    let crates = Path::new("..");
    let mut files = Vec::new();
    walk_md(crates, &mut files);
    assert!(files.len() > 50, "{}", files.len());
    let mut found = Vec::new();
    for f in &files {
        let rel = f
            .strip_prefix(crates)
            .unwrap()
            .to_string_lossy()
            .to_string();
        let Ok(src) = std::fs::read_to_string(f) else {
            continue;
        };
        let mut fence = false;
        for (i, line) in src.lines().enumerate() {
            if line.trim_start().starts_with("```") {
                fence = !fence;
                continue;
            }
            if fence {
                continue;
            }
            // Prose: outside `code`, and not links' targets.
            for (k, part) in line.split('`').enumerate() {
                if k % 2 == 1 {
                    continue;
                }
                for w in part.split(|c: char| !c.is_ascii_alphabetic()) {
                    if british.contains(&w.to_ascii_lowercase()) {
                        found.push(format!("{rel}:{}: {w}", i + 1));
                    }
                }
            }
        }
    }
    assert!(
        found.is_empty(),
        "British spellings in the documentation (write American English):\n{}",
        found.join("\n")
    );
}

/// The documentation's pages: the platform's (`src/docs/pages`) and the
/// languages' (`docs/`).
fn walk_md(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            if p.file_name()
                .is_some_and(|n| n == "target" || n == "grammar")
            {
                continue;
            }
            walk_md(&p, out);
        } else if p.extension().is_some_and(|e| e == "md") {
            let s = p.to_string_lossy();
            if s.contains("/src/docs/pages/") || s.contains("/docs/") {
                out.push(p);
            }
        }
    }
}
