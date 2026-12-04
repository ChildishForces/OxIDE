//! Which TypeScript serves a project (D-371): TypeScript 7 and later, and
//! the TypeScript before it, both supported.
//!
//! - **TypeScript 7+** (the native port: npm's `typescript` 7, or the
//!   preview `@typescript/native-preview`) is a language server itself:
//!   its binary with `--lsp --stdio`. The binary is run directly from its
//!   platform package (`@typescript/typescript-darwin-arm64/lib/tsc`), not
//!   through `bin/tsc`, a Node script that needs `node` on PATH (an app
//!   started from the Dock or Finder rarely has it). If the platform
//!   package isn't there, `bin/tsc` it is.
//! - **TypeScript 6 and before** have no LSP of their own:
//!   `typescript-language-server` drives their `tsserver`, finding the
//!   project's TypeScript itself. It can't drive 7 (no `tsserver.js`).
//!
//! **Which:** the project's TypeScript first, the nearest
//! `node_modules/typescript` (or `node_modules/@typescript/native-preview`)
//! at or above the server's root. Without one, a global install, found
//! by its `tsc` (or `tsgo`) where programs are looked for and followed
//! back to its package (npm, nvm, Homebrew; Volta's image folder). An
//! older TypeScript, or none, leaves it to `typescript-language-server`.
//! Files are only read here (D-174: language crates run no tools).
//!
//! **TypeScript 6 beside 7** (D-519): TypeScript 7's server has no
//! refactorings yet. Where a project served by 7 also has TypeScript 6
//! installed side by side as Microsoft describes (`@typescript/typescript6`,
//! which holds it as `node_modules/@typescript/old`),
//! `typescript-language-server` drives that one's `tsserver` beside 7, for
//! its refactorings and fixes (no problems: 7's are the ones shown).

use std::path::{Path, PathBuf};

/// TypeScript's packages: npm's, then the native preview's, each with its
/// binary's name.
const PACKAGES: &[(&str, &str)] = &[
    ("typescript", "tsc"),
    ("@typescript/native-preview", "tsgo"),
];

/// A TypeScript install: its package folder, the binary's name, and its
/// major version.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Install {
    pub package: PathBuf,
    pub bin: &'static str,
    pub major: u32,
}

impl Install {
    /// Whether it serves LSP itself (7 and later).
    pub fn is_native(&self) -> bool {
        self.major >= 7
    }

    /// How to run it as a server: its platform package's binary, else
    /// its `bin` script (which needs `node`).
    pub fn server(&self) -> Option<(String, Vec<String>)> {
        let args = vec!["--lsp".to_string(), "--stdio".to_string()];
        let exe = native_binary(&self.package, self.bin)
            .or_else(|| Some(self.package.join("bin").join(self.bin)).filter(|p| p.is_file()))?;
        Some((exe.to_string_lossy().into_owned(), args))
    }
}

/// The platform package's name suffix (`darwin-arm64`), as npm's
/// `process.platform` and `process.arch` name them.
fn platform() -> String {
    let os = match std::env::consts::OS {
        "macos" => "darwin",
        "windows" => "win32",
        other => other,
    };
    let arch = match std::env::consts::ARCH {
        "aarch64" => "arm64",
        "x86_64" => "x64",
        other => other,
    };
    format!("{os}-{arch}")
}

/// The native binary for the TypeScript package at `package`: its
/// platform package's `lib/<bin>`, next to it (hoisted) or inside it.
fn native_binary(package: &Path, bin: &str) -> Option<PathBuf> {
    let name = package.file_name()?.to_string_lossy().into_owned();
    let platform_package = format!("{name}-{}", platform());
    let exe = if cfg!(windows) {
        format!("{bin}.exe")
    } else {
        bin.to_string()
    };
    // `node_modules/typescript` → `node_modules/@typescript/typescript-…`;
    // `node_modules/@typescript/native-preview` → its sibling.
    let scope_dir = if package
        .parent()?
        .file_name()
        .is_some_and(|n| n == "@typescript")
    {
        package.parent()?.to_path_buf()
    } else {
        package.parent()?.join("@typescript")
    };
    [
        scope_dir.join(&platform_package),
        package
            .join("node_modules/@typescript")
            .join(&platform_package),
    ]
    .into_iter()
    .map(|p| p.join("lib").join(&exe))
    .find(|p| p.is_file())
}

/// The install at `package`, if it's a TypeScript package.
fn install_at(package: &Path, bin: &'static str) -> Option<Install> {
    let text = std::fs::read_to_string(package.join("package.json")).ok()?;
    let v: serde_json::Value = serde_json::from_str(&text).ok()?;
    let major = v["version"].as_str()?.split('.').next()?.parse().ok()?;
    Some(Install {
        package: package.to_path_buf(),
        bin,
        major,
    })
}

/// The project's TypeScript: the nearest at or above `root`.
pub(crate) fn project_install(root: &Path) -> Option<Install> {
    let mut dir = Some(root);
    while let Some(d) = dir {
        for (name, bin) in PACKAGES {
            if let Some(i) = install_at(&d.join("node_modules").join(name), bin) {
                return Some(i);
            }
        }
        dir = d.parent();
    }
    None
}

/// A global TypeScript: a `tsc` or `tsgo` among `dirs`, followed through
/// its links to the package it belongs to (Volta's shims to its image).
pub(crate) fn global_install(dirs: &[PathBuf], home: Option<&Path>) -> Option<Install> {
    for (name, bin) in PACKAGES {
        for dir in dirs {
            let program = dir.join(bin);
            if !program.is_file() {
                continue;
            }
            let real = std::fs::canonicalize(&program).unwrap_or(program.clone());
            // Up from the binary to the package that has it.
            let found = real
                .ancestors()
                .skip(1)
                .find_map(|a| install_at(a, bin).filter(|_| a.ends_with(name)));
            if let Some(i) = found {
                return Some(i);
            }
            // Volta: a shim; the package is in its image folder.
            if let Some(home) = home
                && (program.starts_with(home.join(".volta"))
                    || real.starts_with(home.join(".volta")))
                && let Some(i) = install_at(
                    &home
                        .join(".volta/tools/image/packages")
                        .join(name)
                        .join("lib/node_modules")
                        .join(name),
                    bin,
                )
            {
                return Some(i);
            }
        }
    }
    None
}

/// The server for a project rooted at `root`: a TypeScript 7+ that
/// serves itself, the project's first, else a global one; `None` leaves it
/// to `typescript-language-server` (an older TypeScript, or none).
pub(crate) fn native_server_in(
    root: &Path,
    dirs: &[PathBuf],
    home: Option<&Path>,
) -> Option<(String, Vec<String>)> {
    match project_install(root) {
        // The project's decides, 7 or not.
        Some(i) => i.is_native().then(|| i.server()).flatten(),
        None => global_install(dirs, home)
            .filter(Install::is_native)
            .and_then(|i| i.server()),
    }
}

/// [`native_server_in`] with where programs are looked for.
pub(crate) fn native_server(root: &Path) -> Option<(String, Vec<String>)> {
    // A package chosen in the settings (S25): it, whatever the project's.
    if let Some(pkg) = crate::tooling::typescript::service::chosen_package() {
        let bin = if pkg.ends_with("native-preview") {
            "tsgo"
        } else {
            "tsc"
        };
        return install_at(&pkg, bin).filter(Install::is_native)?.server();
    }
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let mut dirs = oxide_workbench::agents::program_dirs();
    if let Some(h) = &home {
        dirs.extend(
            [".volta/bin", ".bun/bin", ".npm-global/bin"]
                .iter()
                .map(|d| h.join(d)),
        );
    }
    native_server_in(root, &dirs, home.as_deref())
}

/// TypeScript 6's `tsserver.js` from `@typescript/typescript6` (its
/// `@typescript/old`), at or above `root`.
pub(crate) fn tsserver6_in(root: &Path) -> Option<PathBuf> {
    root.ancestors()
        .map(|d| d.join("node_modules/@typescript/old/lib/tsserver.js"))
        .find(|p| p.is_file())
}

/// The root for TypeScript 6's server beside 7 (D-519): where 7 serves the
/// project and 6 is installed beside it.
pub(crate) fn beside_root(path: &Path) -> Option<PathBuf> {
    let root = oxide_workbench::language::repository_root(path)?;
    (tsserver6_in(&root).is_some() && native_server(&root).is_some()).then_some(root)
}

/// Its options: drive TypeScript 6's `tsserver`, not one it finds itself.
pub(crate) fn beside_init(root: &Path) -> Result<Option<serde_json::Value>, String> {
    let path = tsserver6_in(root).ok_or("TypeScript 6 isn't installed beside 7")?;
    Ok(Some(
        serde_json::json!({ "tsserver": { "path": path.to_string_lossy() } }),
    ))
}

/// `typescript-language-server` from the project's own
/// `node_modules/.bin` (the root or a folder above it); else `None`, and
/// it's looked for on PATH and in the usual folders.
pub(crate) fn project_program(command: &str, root: &Path) -> Option<String> {
    let mut dir: Option<&Path> = Some(root);
    while let Some(d) = dir {
        let p: PathBuf = d.join("node_modules").join(".bin").join(command);
        if p.is_file() {
            return Some(p.to_string_lossy().into_owned());
        }
        dir = d.parent();
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fresh folder for a test.
    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("oxide-ts-server-{name}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A package `name` at `version` in `modules`, with its `bin` script
    /// and, if `native`, its platform package's binary.
    fn package(modules: &Path, name: &str, bin: &str, version: &str, native: bool) -> PathBuf {
        let p = modules.join(name);
        std::fs::create_dir_all(p.join("bin")).unwrap();
        std::fs::write(
            p.join("package.json"),
            format!(r#"{{ "version": "{version}" }}"#),
        )
        .unwrap();
        std::fs::write(p.join("bin").join(bin), "#!/usr/bin/env node\n").unwrap();
        if native {
            let base = name.rsplit('/').next().unwrap();
            let lib = modules
                .join("@typescript")
                .join(format!("{base}-{}", platform()))
                .join("lib");
            std::fs::create_dir_all(&lib).unwrap();
            std::fs::write(lib.join(bin), "").unwrap();
        }
        p
    }

    /// TypeScript 6 beside 7 (D-519): found from a package below the
    /// project's root, and only wanted where 7 serves the project.
    #[test]
    fn typescript_6_beside_7() {
        let dir = scratch("beside");
        std::fs::create_dir_all(dir.join("packages/app")).unwrap();
        let modules = dir.join("node_modules");
        assert_eq!(tsserver6_in(&dir.join("packages/app")), None);
        let old = modules.join("@typescript/old/lib");
        std::fs::create_dir_all(&old).unwrap();
        std::fs::write(old.join("tsserver.js"), "").unwrap();
        assert_eq!(
            tsserver6_in(&dir.join("packages/app")),
            Some(old.join("tsserver.js"))
        );
        let init = beside_init(&dir).unwrap().unwrap();
        assert_eq!(
            init["tsserver"]["path"],
            old.join("tsserver.js").to_string_lossy().as_ref()
        );
        // Wanted beside 7 only: 6 itself is the main server otherwise.
        package(&modules, "typescript", "tsc", "7.0.2", true);
        assert!(native_server_in(&dir, &[], None).is_some());
        package(&modules, "typescript", "tsc", "6.0.2", false);
        assert!(native_server_in(&dir, &[], None).is_none());
    }

    /// The project's TypeScript 7 serves itself through its native binary,
    /// not its Node script; TypeScript 5 leaves it to
    /// `typescript-language-server`; the preview package (`tsgo`) counts.
    #[test]
    fn the_projects_typescript_decides() {
        let dir = scratch("project");
        std::fs::create_dir_all(dir.join("packages/app")).unwrap();
        let modules = dir.join("node_modules");
        package(&modules, "typescript", "tsc", "7.0.2", true);
        let (program, args) =
            native_server_in(&dir.join("packages/app"), &[], None).expect("7 serves itself");
        assert_eq!(
            PathBuf::from(program),
            modules
                .join("@typescript")
                .join(format!("typescript-{}", platform()))
                .join("lib/tsc"),
            "the native binary, no node needed"
        );
        assert_eq!(args, ["--lsp", "--stdio"]);
        // No platform package: its script.
        std::fs::remove_dir_all(modules.join("@typescript")).unwrap();
        let (program, _) = native_server_in(&dir, &[], None).unwrap();
        assert_eq!(PathBuf::from(program), modules.join("typescript/bin/tsc"));
        // TypeScript 5: the other server, even with a global 7 about.
        package(&modules, "typescript", "tsc", "5.9.3", false);
        let global = scratch("project-global");
        package(
            &global.join("lib/node_modules"),
            "typescript",
            "tsc",
            "7.0.2",
            true,
        );
        std::fs::create_dir_all(global.join("bin")).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(
            global.join("lib/node_modules/typescript/bin/tsc"),
            global.join("bin/tsc"),
        )
        .unwrap();
        assert_eq!(
            native_server_in(&dir, &[global.join("bin")], None),
            None,
            "the project's 5 decides"
        );
        // The native preview package.
        std::fs::remove_dir_all(&modules).unwrap();
        package(
            &modules,
            "@typescript/native-preview",
            "tsgo",
            "7.0.0-dev.20260101",
            true,
        );
        let (program, _) = native_server_in(&dir, &[], None).unwrap();
        assert_eq!(
            PathBuf::from(program),
            modules
                .join("@typescript")
                .join(format!("native-preview-{}", platform()))
                .join("lib/tsgo")
        );
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&global);
    }

    /// Without one in the project, a global TypeScript 7 (npm's or nvm's
    /// layout: `bin/tsc` linking into `lib/node_modules/typescript`)
    /// serves; a global 5 doesn't; nothing, nothing.
    #[cfg(unix)]
    #[test]
    fn a_global_typescript_7_serves_projects_without_one() {
        let project = scratch("bare");
        let prefix = scratch("prefix");
        let modules = prefix.join("lib/node_modules");
        package(&modules, "typescript", "tsc", "7.1.0", true);
        std::fs::create_dir_all(prefix.join("bin")).unwrap();
        std::os::unix::fs::symlink(modules.join("typescript/bin/tsc"), prefix.join("bin/tsc"))
            .unwrap();
        let dirs = [PathBuf::from("/nonexistent"), prefix.join("bin")];
        let (program, args) = native_server_in(&project, &dirs, None).expect("global 7");
        assert_eq!(
            std::fs::canonicalize(program).unwrap(),
            std::fs::canonicalize(
                modules
                    .join("@typescript")
                    .join(format!("typescript-{}", platform()))
                    .join("lib/tsc")
            )
            .unwrap()
        );
        assert_eq!(args, ["--lsp", "--stdio"]);
        package(&modules, "typescript", "tsc", "5.4.0", false);
        assert_eq!(native_server_in(&project, &dirs, None), None, "global 5");
        assert_eq!(native_server_in(&project, &[], None), None, "none");
        let _ = std::fs::remove_dir_all(&project);
        let _ = std::fs::remove_dir_all(&prefix);
    }

    /// Volta: `~/.volta/bin/tsc` is a shim; the package is in its image.
    #[cfg(unix)]
    #[test]
    fn voltas_typescript_is_found_in_its_image() {
        let home = scratch("volta-home");
        let project = scratch("volta-project");
        std::fs::create_dir_all(home.join(".volta/bin")).unwrap();
        std::fs::write(home.join(".volta/bin/tsc"), "shim").unwrap();
        package(
            &home.join(".volta/tools/image/packages/typescript/lib/node_modules"),
            "typescript",
            "tsc",
            "7.0.2",
            true,
        );
        let found = native_server_in(&project, &[home.join(".volta/bin")], Some(&home));
        assert!(found.is_some(), "Volta's 7");
        let _ = std::fs::remove_dir_all(&home);
        let _ = std::fs::remove_dir_all(&project);
    }

    /// `typescript-language-server` is found in the project's
    /// `node_modules/.bin`, or one above it.
    #[test]
    fn the_older_server_is_found_in_node_modules() {
        let dir = scratch("tls");
        let bin = dir.join("node_modules/.bin");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::create_dir_all(dir.join("packages/app")).unwrap();
        std::fs::write(bin.join("typescript-language-server"), "").unwrap();
        let found = project_program("typescript-language-server", &dir.join("packages/app"));
        assert_eq!(
            found.map(PathBuf::from),
            Some(bin.join("typescript-language-server"))
        );
        assert_eq!(project_program("nothing-here", &dir), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
