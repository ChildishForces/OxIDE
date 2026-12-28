//! ADR 0027: the workbench runs no `git` command of its own. What every
//! version control system can do goes through `oxide-vcs`; what only Git
//! does is a named function in `oxide-git`. This fails if product code
//! (not tests) runs a command line, or looks for a Git repository itself.

use std::path::{Path, PathBuf};

const FORBIDDEN: &[&str] = &[
    "cli::git(",
    "cli::git;",
    "cli::git as",
    "cli::git,",
    "cli::{git",
    "cli::git_raw",
    "cli::git_path",
    "cli::*",
    "Command::new(\"git\")",
    // Repositories are found through the systems `git.rs` lists.
    "oxide_git::Repo",
    "roots::detect",
];

fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            sources(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") && !path.ends_with("tests.rs") {
            out.push(path);
        }
    }
}

/// The file's lines up to its test module.
fn product(text: &str) -> impl Iterator<Item = (usize, &str)> {
    let lines: Vec<&str> = text.lines().collect();
    let tests = lines.windows(2).position(|w| {
        let test = w[0].starts_with("#[cfg(test)]") || w[0].starts_with("#[cfg(all(test");
        test && w[1].contains("mod ") && w[1].ends_with('{')
    });
    let end = tests.unwrap_or(lines.len());
    lines.into_iter().take(end).enumerate()
}

#[test]
fn the_workbench_runs_no_git_commands() {
    // Tests run in their crate's folder.
    let src = Path::new("src");
    let mut files = Vec::new();
    sources(src, &mut files);
    assert!(files.len() > 100, "found the sources");
    let mut found = Vec::new();
    for file in files {
        let text = std::fs::read_to_string(&file).unwrap();
        for (i, line) in product(&text) {
            let code = line.trim_start();
            if !code.starts_with("//") && FORBIDDEN.iter().any(|f| code.contains(f)) {
                let file = file.strip_prefix(src).unwrap().display();
                found.push(format!("{file}:{}: {code}", i + 1));
            }
        }
    }
    assert!(
        found.is_empty(),
        "Git used directly in the workbench (add a function to oxide-git, or \
         use oxide-vcs):\n{}",
        found.join("\n")
    );
}
