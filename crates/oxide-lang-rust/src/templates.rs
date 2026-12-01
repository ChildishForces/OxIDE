//! New Project's Rust templates (D-376): a package's files, written as
//! `cargo new` would, without running it.

use oxide_workbench::language::ProjectTemplate;

pub fn all() -> Vec<ProjectTemplate> {
    vec![
        ProjectTemplate {
            group: "Rust",
            name: "Binary (application)",
            description: "A package with src/main.rs.",
            files: binary,
        },
        ProjectTemplate {
            group: "Rust",
            name: "Library",
            description: "A package with src/lib.rs and a test.",
            files: library,
        },
    ]
}

/// A package name from a folder's: lower case, words joined by `-`.
pub fn package_name(name: &str) -> String {
    let mut out = String::new();
    for c in name.trim().chars() {
        if c.is_ascii_alphanumeric() || c == '_' {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    let out = out.trim_end_matches('-').to_string();
    match out.chars().next() {
        None => "app".into(),
        Some(c) if c.is_ascii_digit() => format!("app-{out}"),
        _ => out,
    }
}

fn manifest(name: &str) -> String {
    format!(
        "[package]\nname = \"{}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[dependencies]\n",
        package_name(name)
    )
}

pub(crate) fn binary(name: &str) -> Vec<(String, String)> {
    vec![
        ("Cargo.toml".into(), manifest(name)),
        (
            "src/main.rs".into(),
            "fn main() {\n    println!(\"Hello, world!\");\n}\n".into(),
        ),
        (".gitignore".into(), "/target\n".into()),
    ]
}

pub(crate) fn library(name: &str) -> Vec<(String, String)> {
    vec![
        ("Cargo.toml".into(), manifest(name)),
        (
            "src/lib.rs".into(),
            "pub fn add(left: u64, right: u64) -> u64 {\n    left + right\n}\n\n#[cfg(test)]\nmod tests {\n    use super::*;\n\n    #[test]\n    fn it_works() {\n        assert_eq!(add(2, 2), 4);\n    }\n}\n"
                .into(),
        ),
        (".gitignore".into(), "/target\n".into()),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn package_names() {
        assert_eq!(package_name("My App"), "my-app");
        assert_eq!(package_name("hello_world"), "hello_world");
        assert_eq!(package_name("2048"), "app-2048");
        assert_eq!(package_name("  "), "app");
        assert!(binary("My App")[0].1.contains("name = \"my-app\""));
    }
}
