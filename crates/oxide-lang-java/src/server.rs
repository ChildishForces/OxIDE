//! Java's language server (ADR 0019, D-463): IntelliJ Community's platform,
//! headless, with OxIDE's plugin (`servers/intellij-lsp`, its jar built in
//! and committed) serving LSP.
//!
//! - **The platform** is downloaded on first use with the user's consent
//!   ([`platform`]: IntelliJ Community 2026.3.0.1's published build, one
//!   archive for every OS), and parts Java never uses are pruned.
//! - **Started** from its `product-info.json` (the class path, JVM
//!   arguments and VM options of this OS's launch entry), headless, on a
//!   JDK 25 or newer that OxIDE found, with a 1 GB heap.
//! - **Per project**, its own config and system folders (the platform
//!   allows one process per folder) under the data folder's
//!   `intellij-lsp/projects/`, with statistics, update checks and Gradle's
//!   daily compatibility fetch off. The plugin is written to
//!   `intellij-lsp/plugins` when it differs.
//! - **JDKs:** every JDK found is given to it (`oxide.jdks`, so a build's
//!   toolchain finds its own), and the project's (`oxide.jdk`, the JDK
//!   setting).
//!
//! - **The debugger** (D-466): the same process serves IntelliJ's debugger
//!   over DAP once the project's open, saying where in its system folder
//!   ([`debugger_address_file`]); lsp4j's debug jars are copied from the
//!   platform beside the plugin.
//!
//! Files only: nothing is run here (the workbench starts the command).

use std::path::{Path, PathBuf};
use std::sync::RwLock;

use oxide_workbench::language::{DownloadFile, LanguageServer, ServerDownload};
use oxide_workbench::settings::Settings;

use crate::jdks;

/// The plugin, as `servers/intellij-lsp/build.sh` built it.
const PLUGIN_JAR: &[u8] = include_bytes!("../../../servers/intellij-lsp/dist/oxide-lsp.jar");

/// lsp4j's debug protocol, from the platform's `lib` (D-466).
const DEBUG_JARS: &[&str] = &[
    "intellij.libraries.eclipse.lsp4j.debug.jar",
    "intellij.libraries.eclipse.lsp4j.jsonrpc.debug.jar",
];

/// Where the server for `root` says its debugger listens (D-466): a file
/// in its system folder holding `127.0.0.1:<port>`, written once the
/// project's open and indexed. `None` without the platform.
pub fn debugger_address_file(root: &Path) -> Option<PathBuf> {
    let ide = platform().dir()?;
    let data = ide.parent()?.parent()?.to_path_buf();
    Some(
        Paths::new(&data, root)
            .project
            .join("system/oxide-dap.port"),
    )
}

/// IntelliJ Community's build the plugin is built against.
pub fn platform() -> ServerDownload {
    ServerDownload {
        what: "IntelliJ IDEA Community 2026.3.0.1",
        folder: "ideaIC-2026.3.0.1",
        files: vec![DownloadFile {
            os: "any",
            arch: "any",
            url: "https://cache-redirector.jetbrains.com/intellij-repository/releases/com/jetbrains/intellij/idea/ideaIC/2026.3.0.1/ideaIC-2026.3.0.1.zip",
            sha256: "5cd103545ac81ee0872cdbf2ac65401a66a1bf46ed4aef97823fa71098e52b56",
            bytes: 661_615_944,
        }],
        // Plugins a headless Java server never loads (D-463: 2.2 GB to
        // 1.6 GB; checked on plain, Gradle and Maven projects).
        prune: vec![
            "plugins/android-gradle-declarative-lang-ide",
            "plugins/android-gradle-dsl",
            "plugins/compose-ide-plugin",
            "plugins/copyright",
            "plugins/eclipse",
            "plugins/featuresTrainer",
            "plugins/grazie",
            "plugins/grid-plugin",
            "plugins/java-byteCodeViewer",
            "plugins/java-coverage",
            "plugins/java-decompiler",
            "plugins/javaFX",
            "plugins/jcef-plugin",
            "plugins/keymap-eclipse",
            "plugins/keymap-netbeans",
            "plugins/keymap-visualStudio",
            "plugins/markdown",
            "plugins/mcpserver-plugin",
            "plugins/mermaid",
            "plugins/performanceTesting",
            "plugins/platform-compose-plugin",
            "plugins/platform-images",
            "plugins/pty4j-plugin",
            "plugins/sh-plugin",
            "plugins/terminal",
            "plugins/textmate-plugin",
            "plugins/vcs-git",
            "plugins/vcs-git-commit-modal",
            "plugins/vcs-github",
            "plugins/vcs-gitlab",
            "plugins/webp",
        ],
    }
}

/// The JDK setting, as the server's configuration last saw it.
static CHOSEN_JDK: RwLock<String> = RwLock::new(String::new());

/// The JDK setting (`auto` or a JDK's home), for the build tools' runs.
pub fn chosen_jdk() -> String {
    CHOSEN_JDK.read().map(|c| c.clone()).unwrap_or_default()
}

/// The settings' part of the server (`ServerConfig`): its JDK.
pub fn configure(settings: &Settings, _: &mut LanguageServer) {
    if let Ok(mut c) = CHOSEN_JDK.write() {
        *c = settings.text(crate::JDK);
    }
}

/// How to start the server for `root`; `None` until the platform's
/// downloaded, or without a JDK 25+ to run it.
pub fn launch(root: &Path) -> Option<(String, Vec<String>)> {
    let ide = platform().dir().filter(|_| platform().ready())?;
    let data = ide.parent()?.parent()?.to_path_buf();
    let all = jdks::scan(&jdks::Places::system());
    let chosen = CHOSEN_JDK.read().map(|c| c.clone()).unwrap_or_default();
    let project = jdks::resolve(&all, &chosen, Some(root));
    let runtime = runtime(&all, project)?;
    command(&Paths::new(&data, root), &ide, runtime, project, &all).ok()
}

/// The JDK the platform runs on: the project's if it's 25 or newer, else
/// the newest that is.
fn runtime<'a>(all: &'a [jdks::Jdk], project: Option<&'a jdks::Jdk>) -> Option<&'a jdks::Jdk> {
    project
        .filter(|j| j.major() >= 25)
        .or_else(|| all.iter().find(|j| j.major() >= 25))
}

/// The server's folders for a project.
pub struct Paths {
    /// Its config, system and log folders' parent, for this project.
    pub project: PathBuf,
    /// Where the plugin goes (shared).
    pub plugins: PathBuf,
}

impl Paths {
    pub fn new(data: &Path, root: &Path) -> Self {
        let name = root
            .file_name()
            .map_or_else(|| "project".into(), |n| n.to_string_lossy().into_owned());
        let key = {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            root.hash(&mut h);
            h.finish()
        };
        let base = data.join("intellij-lsp");
        Self {
            project: base.join("projects").join(format!("{name}-{key:016x}")),
            plugins: base.join("plugins"),
        }
    }
}

/// The command for the platform at `ide`: writes the project's
/// `idea.properties` and the plugin (if it differs), and reads the launch
/// entry of `product-info.json` for this OS.
pub fn command(
    paths: &Paths,
    ide: &Path,
    runtime: &jdks::Jdk,
    project: Option<&jdks::Jdk>,
    all: &[jdks::Jdk],
) -> Result<(String, Vec<String>), String> {
    let p = &paths.project;
    for d in ["config", "system", "log"] {
        std::fs::create_dir_all(p.join(d)).map_err(|e| e.to_string())?;
    }
    let jar = paths.plugins.join("oxide-lsp/lib/oxide-lsp.jar");
    if std::fs::read(&jar).ok().as_deref() != Some(PLUGIN_JAR) {
        std::fs::create_dir_all(jar.parent().unwrap_or(&paths.plugins))
            .map_err(|e| e.to_string())?;
        std::fs::write(&jar, PLUGIN_JAR).map_err(|e| e.to_string())?;
    }
    // The debugger's protocol library (D-466): in the platform, but not
    // where a plugin sees it; copied beside the plugin.
    for name in DEBUG_JARS {
        let to = jar.with_file_name(name);
        let from = ide.join("lib").join(name);
        let same = std::fs::metadata(&to)
            .ok()
            .zip(std::fs::metadata(&from).ok())
            .is_some_and(|(a, b)| a.len() == b.len());
        if !same && from.is_file() {
            std::fs::copy(&from, &to).map_err(|e| e.to_string())?;
        }
    }
    let path = |d: &Path| d.to_string_lossy().replace('\\', "/");
    let properties = format!(
        "idea.config.path={}\nidea.system.path={}\nidea.log.path={}\nidea.plugins.path={}\n\
         ide.no.platform.update=true\nidea.updates.url=http://127.0.0.1:9/\n\
         idea.initially.ask.config=never\njb.consents.confirmation.enabled=false\n",
        path(&p.join("config")),
        path(&p.join("system")),
        path(&p.join("log")),
        path(&paths.plugins),
    );
    let props_file = p.join("idea.properties");
    std::fs::write(&props_file, properties).map_err(|e| e.to_string())?;

    let info: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(ide.join("product-info.json")).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    let (os, arch) = match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", a) => ("macOS", a),
        ("windows", a) => ("Windows", a),
        (_, a) => ("Linux", a),
    };
    let arch = if arch == "x86_64" { "amd64" } else { arch };
    let entries = info["launch"].as_array().ok_or("no launch entries")?;
    let entry = entries
        .iter()
        .find(|l| l["os"] == os && l["arch"] == arch)
        .or_else(|| entries.iter().find(|l| l["os"] == os))
        .ok_or_else(|| format!("no launch entry for {os}"))?;
    let home = path(ide);
    let jars: Vec<PathBuf> = entry["bootClassPathJarNames"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|j| j.as_str())
        .map(|j| ide.join("lib").join(j))
        .collect();
    let cp = std::env::join_paths(&jars)
        .map_err(|e| e.to_string())?
        .to_string_lossy()
        .into_owned();
    let mut args: Vec<String> = Vec::new();
    // Its VM options, then its own arguments, then ours (later wins).
    if let Some(file) = entry["vmOptionsFilePath"].as_str()
        && let Ok(text) = std::fs::read_to_string(ide.join(file))
    {
        args.extend(
            text.lines()
                .map(str::trim)
                .filter(|l| !l.is_empty() && !l.starts_with('#'))
                .map(str::to_string),
        );
    }
    args.extend(
        entry["additionalJvmArguments"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|a| a.as_str())
            .filter(|a| *a != "-Dsplash=true")
            .map(|a| a.replace("$APP_PACKAGE", &home).replace("$IDE_HOME", &home)),
    );
    let homes: Vec<PathBuf> = all.iter().map(|j| j.home.clone()).collect();
    let jdk_list = std::env::join_paths(&homes)
        .map_err(|e| e.to_string())?
        .to_string_lossy()
        .into_owned();
    args.extend([
        "-Xmx1g".to_string(),
        "-XX:ReservedCodeCacheSize=240m".into(),
        "-XX:+UseSerialGC".into(),
        "-Djava.awt.headless=true".into(),
        format!("-Didea.properties.file={}", path(&props_file)),
        "-Didea.trust.all.projects=true".into(),
        "-Dide.browser.jcef.enabled=false".into(),
        // Gradle's daily compatibility table, fetched otherwise (D-461).
        "-Dgradle.compatibility.config.url=http://127.0.0.1:9/".into(),
        format!("-Doxide.jdks={jdk_list}"),
    ]);
    if let Some(j) = project {
        args.push(format!("-Doxide.jdk={}", path(&j.home)));
    }
    args.extend([
        "-cp".into(),
        cp,
        entry["mainClass"]
            .as_str()
            .unwrap_or("com.intellij.idea.Main")
            .to_string(),
        "oxide-lsp".into(),
    ]);
    let java = runtime.home.join(if cfg!(windows) {
        "bin/java.exe"
    } else {
        "bin/java"
    });
    Ok((java.to_string_lossy().into_owned(), args))
}
