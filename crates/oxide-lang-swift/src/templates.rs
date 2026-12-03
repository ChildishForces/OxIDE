//! New Project's Swift templates (D-376): a package's files, as
//! `swift package init` writes them, without running it.

use oxide_workbench::language::ProjectTemplate;

pub fn all() -> Vec<ProjectTemplate> {
    vec![
        ProjectTemplate {
            group: "Swift",
            name: "Executable package",
            description: "A Swift package with an executable target.",
            files: executable,
            details: None,
            actions: Vec::new(),
            fields: Vec::new(),
            generate: None,
        },
        ProjectTemplate {
            group: "Swift",
            name: "Library package",
            description: "A Swift package with a library target and Swift Testing tests.",
            files: library,
            details: None,
            actions: Vec::new(),
            fields: Vec::new(),
            generate: None,
        },
    ]
}

/// A target name from a folder's: an identifier, words capitalised
/// (`my app` → `MyApp`).
pub fn target_name(name: &str) -> String {
    let mut out = String::new();
    let mut upper = true;
    for c in name.trim().chars() {
        if c.is_alphanumeric() || c == '_' {
            if upper {
                out.extend(c.to_uppercase());
            } else {
                out.push(c);
            }
            upper = false;
        } else {
            upper = true;
        }
    }
    match out.chars().next() {
        None => "App".into(),
        Some(c) if c.is_ascii_digit() => format!("App{out}"),
        _ => out,
    }
}

const TOOLS: &str = "// swift-tools-version: 6.0\n";

fn executable(name: &str) -> Vec<(String, String)> {
    let t = target_name(name);
    vec![
        (
            "Package.swift".into(),
            format!(
                "{TOOLS}import PackageDescription\n\nlet package = Package(\n    name: \"{t}\",\n    targets: [\n        .executableTarget(name: \"{t}\"),\n    ]\n)\n"
            ),
        ),
        (
            format!("Sources/{t}/main.swift"),
            "print(\"Hello, world!\")\n".into(),
        ),
        (".gitignore".into(), GITIGNORE.into()),
    ]
}

fn library(name: &str) -> Vec<(String, String)> {
    let t = target_name(name);
    vec![
        (
            "Package.swift".into(),
            format!(
                "{TOOLS}import PackageDescription\n\nlet package = Package(\n    name: \"{t}\",\n    products: [\n        .library(name: \"{t}\", targets: [\"{t}\"]),\n    ],\n    targets: [\n        .target(name: \"{t}\"),\n        .testTarget(name: \"{t}Tests\", dependencies: [\"{t}\"]),\n    ]\n)\n"
            ),
        ),
        (
            format!("Sources/{t}/{t}.swift"),
            "public func add(_ a: Int, _ b: Int) -> Int {\n    a + b\n}\n".into(),
        ),
        (
            format!("Tests/{t}Tests/{t}Tests.swift"),
            format!(
                "import Testing\n@testable import {t}\n\n@Test func adds() {{\n    #expect(add(2, 2) == 4)\n}}\n"
            ),
        ),
        (".gitignore".into(), GITIGNORE.into()),
    ]
}

const GITIGNORE: &str = ".DS_Store\n/.build\n/Packages\n.swiftpm/\n";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn target_names() {
        assert_eq!(target_name("my app"), "MyApp");
        assert_eq!(target_name("hello-world"), "HelloWorld");
        assert_eq!(target_name("2048"), "App2048");
        assert_eq!(target_name(""), "App");
        let files = executable("my app");
        assert!(files.iter().any(|(p, _)| p == "Sources/MyApp/main.swift"));
    }
}
