//! New Project's Rust templates (D-376): a package's files, written as
//! `cargo new` would, without running it.

use oxide_workbench::language::ProjectTemplate;

pub fn all() -> Vec<ProjectTemplate> {
    // The toolchain and standard library under each (D-755).
    let details = Some(crate::tooling::rust::toolchain::new_project_details as _);
    vec![
        ProjectTemplate {
            group: "Rust",
            name: "Binary (application)",
            description: "A package with src/main.rs.",
            files: binary,
            details,
            actions: crate::tooling::rust::toolchain::new_project_actions(),
            fields: Vec::new(),
            generate: None,
        },
        ProjectTemplate {
            group: "Rust",
            name: "Library",
            description: "A package with src/lib.rs and a test.",
            files: library,
            details,
            actions: crate::tooling::rust::toolchain::new_project_actions(),
            fields: Vec::new(),
            generate: None,
        },
        // RustRover's cargo-generate templates (D-755), written as they
        // write them: intellij-rust's procmacro quickstart and
        // rustwasm's wasm-pack template.
        ProjectTemplate {
            group: "Rust",
            name: "Procedural Macro",
            description: "A proc-macro crate with a derive macro, using syn and quote.",
            files: proc_macro,
            details,
            actions: crate::tooling::rust::toolchain::new_project_actions(),
            fields: Vec::new(),
            generate: None,
        },
        ProjectTemplate {
            group: "Rust",
            name: "WebAssembly Lib",
            description: "A library for wasm-pack, with wasm-bindgen and a browser test.",
            files: wasm_lib,
            details,
            actions: crate::tooling::rust::toolchain::new_project_actions(),
            fields: Vec::new(),
            generate: None,
        },
        // RustRover's custom templates (S22): cargo-generate's.
        crate::tooling::rust::generate::template(),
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

fn proc_macro(name: &str) -> Vec<(String, String)> {
    let manifest = format!(
        "[package]\nname = \"{}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[lib]\nproc-macro = true\n\n[dependencies]\nproc-macro2 = \"1\"\nquote = \"1\"\nsyn = {{ version = \"2\", features = [\"full\"] }}\n",
        package_name(name)
    );
    vec![
        ("Cargo.toml".into(), manifest),
        (
            "src/lib.rs".into(),
            r#"use proc_macro::TokenStream;
use quote::quote;
use syn::{DeriveInput, parse_macro_input};

/// `#[derive(HelloMacro)]` gives a type a `hello_macro()` that says its
/// name.
#[proc_macro_derive(HelloMacro)]
pub fn hello_macro_derive(input: TokenStream) -> TokenStream {
    let ast = parse_macro_input!(input as DeriveInput);
    let name = &ast.ident;
    let expanded = quote! {
        impl #name {
            pub fn hello_macro() {
                println!("Hello, Macro! My name is {}!", stringify!(#name));
            }
        }
    };
    expanded.into()
}
"#
            .into(),
        ),
        (".gitignore".into(), "/target\n".into()),
    ]
}

fn wasm_lib(name: &str) -> Vec<(String, String)> {
    let package = package_name(name);
    let manifest = format!(
        "[package]\nname = \"{package}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[lib]\ncrate-type = [\"cdylib\", \"rlib\"]\n\n[features]\ndefault = [\"console_error_panic_hook\"]\n\n[dependencies]\nwasm-bindgen = \"0.2\"\n# Panics' messages in the browser's console, in debug builds.\nconsole_error_panic_hook = {{ version = \"0.1\", optional = true }}\n\n[dev-dependencies]\nwasm-bindgen-test = \"0.3\"\n\n[profile.release]\n# Small code.\nopt-level = \"s\"\n"
    );
    vec![
        ("Cargo.toml".into(), manifest),
        (
            "src/lib.rs".into(),
            format!(
                "mod utils;\n\nuse wasm_bindgen::prelude::*;\n\n#[wasm_bindgen]\nextern \"C\" {{\n    fn alert(s: &str);\n}}\n\n#[wasm_bindgen]\npub fn greet() {{\n    alert(\"Hello, {package}!\");\n}}\n"
            ),
        ),
        (
            "src/utils.rs".into(),
            "pub fn set_panic_hook() {\n    // Panics' messages in the browser's console (the\n    // `console_error_panic_hook` feature, on by default).\n    #[cfg(feature = \"console_error_panic_hook\")]\n    console_error_panic_hook::set_once();\n}\n".into(),
        ),
        (
            "tests/web.rs".into(),
            "//! Tests in browsers: `wasm-pack test --headless --firefox`.\n\n#![cfg(target_arch = \"wasm32\")]\n\nuse wasm_bindgen_test::*;\n\nwasm_bindgen_test_configure!(run_in_browser);\n\n#[wasm_bindgen_test]\nfn pass() {\n    assert_eq!(1 + 1, 2);\n}\n".into(),
        ),
        (
            ".gitignore".into(),
            "/target\n**/*.rs.bk\nCargo.lock\nbin/\npkg/\nwasm-pack.log\n".into(),
        ),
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
        let pm = proc_macro("Derive It");
        assert!(pm[0].1.contains("name = \"derive-it\"") && pm[0].1.contains("proc-macro = true"));
        assert!(pm[1].1.contains("#[proc_macro_derive(HelloMacro)]"));
        let w = wasm_lib("web");
        assert!(w[0].1.contains("crate-type = [\"cdylib\", \"rlib\"]"));
        assert!(w[1].1.contains("alert(\"Hello, web!\")"));
        assert_eq!(all().len(), 5, "and cargo-generate's (S22)");
    }
}
