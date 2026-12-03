//! New Project's JavaScript and TypeScript templates (D-376): a Node
//! package's files. Nothing is installed: the engine's package manager
//! does that when the project opens or the user runs it.

use oxide_workbench::language::ProjectTemplate;

pub fn all() -> Vec<ProjectTemplate> {
    vec![
        ProjectTemplate {
            group: "TypeScript",
            name: "Application",
            description: "A package with src/index.ts and a tsconfig.json; Node 23.6 or later runs it as it is.",
            files: typescript,
            details: None,
            actions: Vec::new(),
            fields: Vec::new(),
            generate: None,
        },
        ProjectTemplate {
            group: "JavaScript",
            name: "Application",
            description: "A package with src/index.js, as an ES module.",
            files: javascript,
            details: None,
            actions: Vec::new(),
            fields: Vec::new(),
            generate: None,
        },
    ]
}

/// An npm package name from a folder's: lower case, words joined by `-`.
pub fn package_name(name: &str) -> String {
    let mut out = String::new();
    for c in name.trim().chars() {
        if c.is_ascii_alphanumeric() || c == '_' || c == '.' {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    let out = out.trim_matches(['-', '.', '_']).to_string();
    if out.is_empty() { "app".into() } else { out }
}

fn typescript(name: &str) -> Vec<(String, String)> {
    let package = format!(
        r#"{{
  "name": "{}",
  "version": "0.1.0",
  "private": true,
  "type": "module",
  "scripts": {{
    "start": "node src/index.ts",
    "build": "tsc -p .",
    "test": "node --test"
  }},
  "devDependencies": {{
    "@types/node": "^24.0.0",
    "typescript": "^5.9.0"
  }}
}}
"#,
        package_name(name)
    );
    let tsconfig = r#"{
  "compilerOptions": {
    "target": "es2024",
    "module": "nodenext",
    "moduleResolution": "nodenext",
    "strict": true,
    "erasableSyntaxOnly": true,
    "verbatimModuleSyntax": true,
    "rewriteRelativeImportExtensions": true,
    "outDir": "dist",
    "rootDir": "src",
    "skipLibCheck": true
  },
  "include": ["src"]
}
"#;
    vec![
        ("package.json".into(), package),
        ("tsconfig.json".into(), tsconfig.into()),
        (
            "src/index.ts".into(),
            "const greeting: string = \"Hello, world!\";\nconsole.log(greeting);\n".into(),
        ),
        (".gitignore".into(), "node_modules/\ndist/\n".into()),
    ]
}

fn javascript(name: &str) -> Vec<(String, String)> {
    let package = format!(
        r#"{{
  "name": "{}",
  "version": "0.1.0",
  "private": true,
  "type": "module",
  "scripts": {{
    "start": "node src/index.js",
    "test": "node --test"
  }}
}}
"#,
        package_name(name)
    );
    vec![
        ("package.json".into(), package),
        (
            "src/index.js".into(),
            "console.log(\"Hello, world!\");\n".into(),
        ),
        (".gitignore".into(), "node_modules/\n".into()),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_json() {
        assert_eq!(package_name("My App"), "my-app");
        assert_eq!(package_name("--"), "app");
        for t in all() {
            for (path, text) in (t.files)("My App") {
                if path.ends_with(".json") {
                    serde_json::from_str::<serde_json::Value>(&text).expect(&path);
                }
            }
        }
    }
}
