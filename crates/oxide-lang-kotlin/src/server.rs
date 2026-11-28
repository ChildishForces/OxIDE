//! Kotlin's language server (D-463): JetBrains' kotlin-lsp, standalone
//! (built on IntelliJ's platform, with its own runtime), downloaded on
//! first use with the user's consent, as Java's platform is. Started over
//! stdio with a system folder of its own per project (it allows one
//! process per folder), a 1 GB heap (4 GB resident without one, D-463) and
//! no telemetry. Rooted as Java's server is. Files only: nothing is run
//! here.

use std::path::{Path, PathBuf};

use oxide_workbench::language::{DownloadFile, ServerDownload};

/// kotlin-lsp 271.2085.0 for each platform (from its release's checksums).
pub fn download() -> ServerDownload {
    let file = |os, arch, name: &'static str, checksum, bytes| DownloadFile {
        os,
        arch,
        url: name,
        checksum,
        bytes,
    };
    ServerDownload {
        what: "kotlin-lsp 271.2085.0",
        folder: "kotlin-lsp-271.2085.0",
        files: vec![
            file(
                "macos",
                "aarch64",
                concat!(
                    "https://download.jetbrains.com/language-server/kotlin-server/271.2085.0",
                    "/kotlin-server-271.2085.0-aarch64.sit"
                ),
                "2d22388f58be6f4dfa7a8f18c1e231871164dcacc16e407559029d7232816b4a",
                364_034_034,
            ),
            file(
                "macos",
                "x86_64",
                concat!(
                    "https://download.jetbrains.com/language-server/kotlin-server/271.2085.0",
                    "/kotlin-server-271.2085.0.sit"
                ),
                "68457ab1825331e3eac85191b7c32737cbd8993867f5a9c50dfe012c5509e8f7",
                366_007_900,
            ),
            file(
                "linux",
                "x86_64",
                concat!(
                    "https://download.jetbrains.com/language-server/kotlin-server/271.2085.0",
                    "/kotlin-server-271.2085.0.tar.gz"
                ),
                "e398e799027f41749ea33faa57470307d13d40f910961858c7e30adbd778ae08",
                373_436_172,
            ),
            file(
                "linux",
                "aarch64",
                concat!(
                    "https://download.jetbrains.com/language-server/kotlin-server/271.2085.0",
                    "/kotlin-server-271.2085.0-aarch64.tar.gz"
                ),
                "877aee612a17dab48144466282a6414ec58ab428a10b97c7e13edd9b6b3dc96e",
                372_388_749,
            ),
            file(
                "windows",
                "x86_64",
                concat!(
                    "https://download.jetbrains.com/language-server/kotlin-server/271.2085.0",
                    "/kotlin-server-271.2085.0.win.zip"
                ),
                "da210a7d84a06f855b8b7b04c5bd54936d270e79f3ea13a9c6ddc2f1046b2a98",
                367_152_145,
            ),
            file(
                "windows",
                "aarch64",
                concat!(
                    "https://download.jetbrains.com/language-server/kotlin-server/271.2085.0",
                    "/kotlin-server-271.2085.0-aarch64.win.zip"
                ),
                "7cce2ebb1a28e2500e2093015f9f862f39c99c2a626073272604c57bb57ec23b",
                346_701_213,
            ),
        ],
        prune: Vec::new(),
    }
}

/// Its JVM options (read by its launcher from the environment).
pub const JAVA_OPTIONS: &str = "-Xmx1g -XX:ReservedCodeCacheSize=240m -XX:+UseSerialGC";

/// How to start it for `root`: once downloaded.
pub fn launch(root: &Path) -> Option<(String, Vec<String>)> {
    let d = download();
    let dir = d.dir().filter(|_| d.ready())?;
    let data = dir.parent()?.parent()?.to_path_buf();
    Some(command(&dir, &system_path(&data, root)))
}

/// Its system folder for `root`, under the data folder's `kotlin-lsp/`.
pub fn system_path(data: &Path, root: &Path) -> PathBuf {
    use std::hash::{Hash, Hasher};
    let name = root
        .file_name()
        .map_or_else(|| "project".into(), |n| n.to_string_lossy().into_owned());
    let mut h = std::collections::hash_map::DefaultHasher::new();
    root.hash(&mut h);
    data.join("kotlin-lsp")
        .join(format!("{name}-{:016x}", h.finish()))
}

pub fn command(dir: &Path, system: &Path) -> (String, Vec<String>) {
    let exe = dir.join(if cfg!(windows) {
        "bin/intellij-server.exe"
    } else {
        "bin/intellij-server"
    });
    (
        exe.to_string_lossy().into_owned(),
        vec![
            "--stdio".into(),
            format!("--system-path={}", system.to_string_lossy()),
            "--data-sharing=none".into(),
        ],
    )
}
