//! Rust's language servers (D-1071): Rust Glancer by default, rust-analyzer
//! when chosen (Settings ▸ Languages & Frameworks ▸ Rust ▸ Language server).
//!
//! - **Rust Glancer** (`rust-glancer lsp`, MIT or Apache-2.0) keeps an
//!   index on disk (`target/rust_glancer`) and little in memory: under
//!   100 MB at rest for a realistic project, where rust-analyzer holds
//!   gigabytes. Younger and less complete: no macro expansion request, no
//!   build scripts run, type inference not finished. Its settings are its
//!   `initializationOptions` (`cfg`, `inlayHints`, and the Cargo profile's,
//!   `tooling::rust::glancer`), not `workspace/configuration`. Used from the PATH or a path given in
//!   the settings, else downloaded once (with consent) from its GitHub
//!   release, checked against the SHA-256 pinned here.
//! - **rust-analyzer**, as before (D-065): the user's rustup one, its
//!   settings answered over `workspace/configuration`.

use std::path::Path;

use oxide_workbench::language::{DownloadFile, LanguageServer, ServerDownload};
use oxide_workbench::settings::Settings;
use serde_json::json;

/// The setting choosing the server.
pub const SERVER: &str = "rust.server";
/// Its choices.
pub const GLANCER: &str = "rust-glancer";
pub const ANALYZER: &str = "rust-analyzer";
/// Rust Glancer's program, if not OxIDE's download: a name on the PATH or
/// a full path.
pub const GLANCER_PATH: &str = "rust.glancer.path";

/// Whether the settings choose rust-analyzer (else Rust Glancer).
pub fn analyzer_chosen(s: &Settings) -> bool {
    s.text(SERVER) == ANALYZER
}

/// Rust Glancer's release, one archive a platform, each with its program
/// at the top (`rust-glancer`, `rust-glancer.exe`).
pub fn download() -> ServerDownload {
    // An asset of the release.
    macro_rules! release {
        ($name:literal) => {
            concat!(
                "https://github.com/rust-glancer/rust-glancer/releases/download/v0.5.3/",
                $name
            )
        };
    }
    let file = |os, arch, url, checksum, bytes| DownloadFile {
        os,
        arch,
        url,
        checksum,
        bytes,
    };
    ServerDownload {
        what: "Rust Glancer 0.5.3",
        folder: "rust-glancer-0.5.3",
        files: vec![
            file(
                "macos",
                "aarch64",
                release!("rust-glancer-aarch64-apple-darwin.tar.gz"),
                "f78965aeed1ec2449107b8e3040546e0388edac114db1e56bafdbd9c91aeee04",
                13_233_799,
            ),
            file(
                "macos",
                "x86_64",
                release!("rust-glancer-x86_64-apple-darwin.tar.gz"),
                "b6db15cb29270af69243fe188349c14ed7bcba1cc5b3fa35aedf6e327f93a0d1",
                14_305_043,
            ),
            file(
                "linux",
                "x86_64",
                release!("rust-glancer-x86_64-unknown-linux-gnu.tar.gz"),
                "9b17cbfec5143d36540339d6dfcfaf935ae4b061fa4ecdcc6188f1f0db1633d9",
                14_838_086,
            ),
            file(
                "linux",
                "aarch64",
                release!("rust-glancer-aarch64-unknown-linux-gnu.tar.gz"),
                "f639d14ea04f6f269c6acc72635cc71d9a57e41562e6e7fc08e527d39877e9fd",
                13_856_740,
            ),
            file(
                "windows",
                "x86_64",
                release!("rust-glancer-x86_64-pc-windows-msvc.tar.gz"),
                "10051c9e39976bdcc1c32d3aa8834b86e6152041e7fba1eda6f91fae93c940b1",
                14_511_663,
            ),
        ],
        // Its licences, kept beside it.
        prune: Vec::new(),
    }
}

/// Rust Glancer's program in OxIDE's download, once it's there.
pub fn launch(_root: &Path) -> Option<(String, Vec<String>)> {
    let d = download();
    let dir = d.dir().filter(|_| d.ready())?;
    let exe = dir.join(if cfg!(windows) {
        "rust-glancer.exe"
    } else {
        "rust-glancer"
    });
    exe.is_file()
        .then(|| (exe.to_string_lossy().into_owned(), vec!["lsp".to_string()]))
}

/// Rust Glancer: what the Rust language starts unless rust-analyzer is
/// chosen.
pub fn glancer(semantic_capture: fn(&str, &[&str]) -> Option<&'static str>) -> LanguageServer {
    LanguageServer {
        language_id: "rust",
        extensions: vec!["rs"],
        command: GLANCER.into(),
        args: vec!["lsp"],
        npx_package: None,
        document_languages: Vec::new(),
        // `cargo install`'s folder, as an app started from the Dock has
        // no shell's PATH.
        home_dirs: vec![".cargo/bin"],
        program_for: None,
        // OxIDE's download, once there; `configure` drops it for one on
        // the PATH or given in the settings.
        launch_for: Some(launch),
        init_for: None,
        install_hint: None,
        // Its settings travel here, not over `workspace/configuration`;
        // the Cargo profile adds features, the target and checking on
        // save (`glancer_options`).
        init_options: Some(json!({
            "cfg": { "test": true },
            "inlayHints": { "maxLength": 25 },
        })),
        on_start: None,
        runtime_download: None,
        watch_files: oxide_workbench::language::FileWatch::Own,
        download: Some(download()),
        env: Vec::new(),
        reports_status: false,
        settings: serde_json::Value::Null,
        root_for: crate::workspace_root,
        semantic_capture,
        consent: None,
        companion: None,
        settings_for: None,
        icon: None,
        completion_detail: None,
        library_symbols: None,
        wanted: None,
    }
}

/// rust-analyzer, when chosen: the user's (rustup's), its settings
/// answered over `workspace/configuration` (D-065, D-160).
pub fn analyzer(semantic_capture: fn(&str, &[&str]) -> Option<&'static str>) -> LanguageServer {
    LanguageServer {
        language_id: "rust",
        extensions: vec!["rs"],
        command: ANALYZER.into(),
        args: Vec::new(),
        npx_package: None,
        document_languages: Vec::new(),
        home_dirs: Vec::new(),
        program_for: None,
        launch_for: None,
        init_for: None,
        install_hint: None,
        init_options: None,
        // Its `experimental/serverStatus` says when it's loaded.
        on_start: None,
        runtime_download: None,
        watch_files: oxide_workbench::language::FileWatch::Own,
        download: None,
        env: Vec::new(),
        reports_status: true,
        settings: json!({
            "cachePriming": { "enable": true },
            // Checking on save runs the build tool: off unless a
            // profile turns it on (the Rust profile runs Clippy,
            // D-125).
            "checkOnSave": false,
            "diagnostics": { "experimental": { "enable": false } },
            // Search Everywhere's Symbols tab wants functions too,
            // not only types (D-081).
            "workspace": { "symbol": { "search": { "kind": "all_symbols" } } },
            // Inlay hints as RustRover shows them (D-101): types,
            // parameter names and chains; no `// fn name` after
            // long blocks' closing braces.
            "inlayHints": { "closingBraceHints": { "enable": false } },
        }),
        root_for: crate::workspace_root,
        semantic_capture,
        consent: None,
        companion: None,
        settings_for: None,
        // Search Everywhere's "Include non-project items" (D-904):
        // rust-analyzer's own `workspace/symbol` scope, which
        // leaves dependencies out unless asked.
        icon: None,
        completion_detail: None,
        library_symbols: Some(json!({
            "searchScope": "workspaceAndDependencies"
        })),
        wanted: None,
    }
}

/// Rust Glancer's program as the settings have it: a path or name given,
/// else `rust-glancer` where programs are installed (PATH, `~/.cargo/bin`),
/// else OxIDE's download (`None`).
pub fn glancer_program(s: &Settings, home: Option<&Path>) -> Option<String> {
    let given = s.text(GLANCER_PATH);
    let given = given.trim();
    if !given.is_empty() {
        return Some(given.to_string());
    }
    let mut dirs = oxide_workbench::agents::program_dirs();
    if let Some(h) = home {
        dirs.push(h.join(".cargo/bin"));
    }
    let exe = if cfg!(windows) {
        "rust-glancer.exe"
    } else {
        "rust-glancer"
    };
    dirs.iter()
        .map(|d| d.join(exe))
        .find(|p| p.is_file())
        .map(|p| p.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxide_workbench::settings::Scope;

    /// Each platform's archive is pinned: a SHA-256 and a size.
    #[test]
    fn the_download_is_pinned_for_each_platform() {
        let d = download();
        for (os, arch) in [
            ("macos", "aarch64"),
            ("macos", "x86_64"),
            ("linux", "x86_64"),
            ("linux", "aarch64"),
            ("windows", "x86_64"),
        ] {
            let f = d
                .files
                .iter()
                .find(|f| f.os == os && f.arch == arch)
                .unwrap_or_else(|| panic!("{os} {arch}"));
            assert_eq!(f.checksum.len(), 64);
            assert!(f.checksum.chars().all(|c| c.is_ascii_hexdigit()));
            assert!(f.url.starts_with(
                "https://github.com/rust-glancer/rust-glancer/releases/download/v0.5.3/"
            ));
            assert!(f.url.ends_with(".tar.gz") && f.bytes > 1_000_000);
        }
    }

    /// Its program: the one given, else one installed (`~/.cargo/bin`),
    /// else none (OxIDE's download).
    #[test]
    fn its_program_is_the_one_given_or_installed() {
        let lang = crate::Rust;
        let mut s = Settings::default();
        s.declare(oxide_workbench::language::Language::contributions(&lang).settings);
        let home = std::env::temp_dir().join(format!(
            "oxide-glancer-home-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(home.join(".cargo/bin")).unwrap();
        // Nothing in this home; the machine's PATH may have one.
        let found = glancer_program(&s, Some(&home));
        assert!(found.is_none_or(|p| p.ends_with("rust-glancer")));
        std::fs::write(home.join(".cargo/bin/rust-glancer"), "").unwrap();
        assert!(glancer_program(&s, Some(&home)).is_some_and(|p| p.ends_with("rust-glancer")));
        s.set(GLANCER_PATH, Some(json!(" /opt/rg ")), Scope::Global);
        assert_eq!(glancer_program(&s, Some(&home)).as_deref(), Some("/opt/rg"));
        assert!(!analyzer_chosen(&s), "Rust Glancer by default");
        s.set(SERVER, Some(json!(ANALYZER)), Scope::Global);
        assert!(analyzer_chosen(&s));
        let _ = std::fs::remove_dir_all(&home);
    }
}
