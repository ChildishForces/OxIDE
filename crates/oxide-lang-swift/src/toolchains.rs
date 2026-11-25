//! Swift toolchains on this machine (D-331), found by reading the file
//! system only (a language crate runs no tools outside `run.rs`):
//! - **Xcode:** each `/Applications/Xcode*.app`, its version from
//!   `Contents/version.plist`; the one `xcode-select` chose
//!   (`/var/db/xcode_select_link`) is marked;
//! - **bundles:** `*.xctoolchain` in `~/Library/Developer/Toolchains` and
//!   `/Library/Developer/Toolchains` (swift.org's installers and swiftly
//!   put them there), named by their `Info.plist` `DisplayName`; swiftly's
//!   own names (`6.2.3`, `main-snapshot-2026-01-09`) are derived from the
//!   folder name to match `.swift-version` and swiftly's `inUse`;
//! - **swiftly on Linux:** `~/.local/share/swiftly/toolchains/<name>`.
//!
//! A setting value is `auto`, `xcode:<app>`, or `path:<toolchain root>`.

use std::path::{Path, PathBuf};

/// Where to look (the real places, or a test's fake tree).
#[derive(Clone, Debug)]
pub struct Places {
    pub home: Option<PathBuf>,
    /// `/Applications`.
    pub applications: PathBuf,
    /// The system's `/Library`.
    pub library: PathBuf,
    /// `xcode-select`'s link (`/var/db/xcode_select_link`).
    pub xcode_select: PathBuf,
}

impl Places {
    pub fn system() -> Self {
        Self {
            home: std::env::var_os("HOME").map(PathBuf::from),
            applications: PathBuf::from("/Applications"),
            library: PathBuf::from("/Library"),
            xcode_select: PathBuf::from("/var/db/xcode_select_link"),
        }
    }

    fn swiftly_config(&self) -> Option<PathBuf> {
        let home = self.home.as_ref()?;
        [
            home.join(".swiftly/config.json"),
            home.join(".local/share/swiftly/config.json"),
        ]
        .into_iter()
        .find(|p| p.is_file())
    }

    /// swiftly's proxies (`swift`, `sourcekit-lsp`… choosing the
    /// toolchain by `.swift-version`, else its `inUse`).
    pub fn swiftly_bin(&self) -> Option<PathBuf> {
        let home = self.home.as_ref()?;
        [
            home.join(".swiftly/bin"),
            home.join(".local/share/swiftly/bin"),
        ]
        .into_iter()
        .find(|p| p.join("swift").is_file())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    /// An Xcode's default toolchain; `selected` by `xcode-select`.
    Xcode { selected: bool },
    /// A toolchain bundle or folder; `swiftly` is swiftly's name for it,
    /// `in_use` whether it's swiftly's current one.
    Toolchain {
        swiftly: Option<String>,
        in_use: bool,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Toolchain {
    /// The setting's value for it.
    pub id: String,
    /// As the picker shows it.
    pub name: String,
    pub kind: Kind,
    /// Its `usr/bin` (`swift`, `sourcekit-lsp`, `lldb-dap`).
    pub bin: PathBuf,
    /// A bundle's identifier, for `TOOLCHAINS=` (xcrun's choice).
    pub bundle_id: Option<String>,
}

/// Every toolchain found: Xcodes first (the selected one first), then
/// bundles by name, newest first.
pub fn scan(places: &Places) -> Vec<Toolchain> {
    let mut out = Vec::new();
    let selected = std::fs::canonicalize(&places.xcode_select).ok();
    let mut xcodes: Vec<PathBuf> = std::fs::read_dir(&places.applications)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("Xcode") && n.ends_with(".app"))
                && p.join("Contents/Developer").is_dir()
        })
        .collect();
    xcodes.sort();
    for app in xcodes {
        let developer = app.join("Contents/Developer");
        let is_selected = selected
            .as_ref()
            .is_some_and(|s| std::fs::canonicalize(&developer).ok().as_ref() == Some(s));
        let version = std::fs::read_to_string(app.join("Contents/version.plist"))
            .ok()
            .and_then(|t| plist_string(&t, "CFBundleShortVersionString"));
        let name = match version {
            Some(v) => format!("Xcode {v}"),
            None => app
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default(),
        };
        out.push(Toolchain {
            id: format!("xcode:{}", app.display()),
            name,
            kind: Kind::Xcode {
                selected: is_selected,
            },
            bin: developer.join("Toolchains/XcodeDefault.xctoolchain/usr/bin"),
            bundle_id: Some("com.apple.dt.toolchain.XcodeDefault".into()),
        });
    }
    out.sort_by_key(|t| !matches!(t.kind, Kind::Xcode { selected: true }));

    let in_use = swiftly_in_use(places);
    let mut bundles = Vec::new();
    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Some(home) = &places.home {
        dirs.push(home.join("Library/Developer/Toolchains"));
    }
    dirs.push(places.library.join("Developer/Toolchains"));
    for dir in dirs {
        for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let path = e.path();
            // `swift-latest.xctoolchain` links to one listed anyway.
            if path.is_symlink() || path.extension().is_none_or(|x| x != "xctoolchain") {
                continue;
            }
            let folder = path
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            let info = std::fs::read_to_string(path.join("Info.plist")).unwrap_or_default();
            let swiftly = swiftly_name(&folder);
            bundles.push(Toolchain {
                id: format!("path:{}", path.display()),
                name: plist_string(&info, "DisplayName").unwrap_or_else(|| folder.clone()),
                kind: Kind::Toolchain {
                    in_use: swiftly.is_some() && swiftly == in_use,
                    swiftly,
                },
                bin: path.join("usr/bin"),
                bundle_id: plist_string(&info, "CFBundleIdentifier"),
            });
        }
    }
    // swiftly on Linux: plain folders named as swiftly names them.
    if let Some(home) = &places.home {
        let dir = home.join(".local/share/swiftly/toolchains");
        for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            bundles.push(Toolchain {
                id: format!("path:{}", e.path().display()),
                name: format!("Swift {name}"),
                kind: Kind::Toolchain {
                    in_use: in_use.as_deref() == Some(name.as_str()),
                    swiftly: Some(name),
                },
                bin: e.path().join("usr/bin"),
                bundle_id: None,
            });
        }
    }
    bundles.sort_by_key(|t| std::cmp::Reverse(version_key(&t.name)));
    out.extend(bundles);
    out
}

/// The toolchain a setting value names, if it's still there.
pub fn find<'t>(all: &'t [Toolchain], id: &str) -> Option<&'t Toolchain> {
    all.iter().find(|t| t.id == id)
}

/// The picker's choices: Automatic, then every toolchain found.
pub fn choices(all: &[Toolchain]) -> Vec<(String, String)> {
    let mut out = vec![("auto".to_string(), "Automatic".to_string())];
    out.extend(all.iter().map(|t| {
        let note = match &t.kind {
            Kind::Xcode { selected: true } => " (xcode-select)",
            Kind::Toolchain { in_use: true, .. } => " (swiftly)",
            _ => "",
        };
        (t.id.clone(), format!("{}{note}", t.name))
    }));
    out
}

/// swiftly's current toolchain, by its name.
fn swiftly_in_use(places: &Places) -> Option<String> {
    let text = std::fs::read_to_string(places.swiftly_config()?).ok()?;
    let v: serde_json::Value = serde_json::from_str(&text).ok()?;
    v["inUse"].as_str().map(str::to_string)
}

/// swiftly's name for a swift.org toolchain folder: `swift-6.2.3-RELEASE`
/// is `6.2.3`, `swift-6.3-DEVELOPMENT-SNAPSHOT-2026-01-16-a` is
/// `6.3-snapshot-2026-01-16`, `swift-DEVELOPMENT-SNAPSHOT-2026-01-09-a`
/// is `main-snapshot-2026-01-09`.
pub fn swiftly_name(folder: &str) -> Option<String> {
    let rest = folder.strip_prefix("swift-")?;
    if let Some(v) = rest.strip_suffix("-RELEASE") {
        return Some(v.to_string());
    }
    let (branch, date) = match rest.split_once("DEVELOPMENT-SNAPSHOT-") {
        Some(("", d)) => ("main".to_string(), d),
        Some((b, d)) => (b.trim_end_matches('-').to_string(), d),
        None => return None,
    };
    let date = date.rsplit_once('-').map_or(date, |(d, _)| d);
    Some(format!("{branch}-snapshot-{date}"))
}

/// The `.swift-version` that applies to `dir` (it or a folder above).
pub fn swift_version_file(dir: &Path) -> Option<String> {
    let mut d = Some(dir);
    while let Some(x) = d {
        if let Ok(t) = std::fs::read_to_string(x.join(".swift-version")) {
            let v = t.trim();
            if !v.is_empty() {
                return Some(v.to_string());
            }
        }
        d = x.parent();
    }
    None
}

/// A `<key>k</key><string>v</string>` value from an XML property list.
fn plist_string(xml: &str, key: &str) -> Option<String> {
    let at = xml.find(&format!("<key>{key}</key>"))?;
    let rest = &xml[at..];
    let start = rest.find("<string>")? + "<string>".len();
    let end = rest[start..].find("</string>")?;
    Some(rest[start..start + end].trim().to_string())
}

/// Sort key for "newest first": the numbers in the name.
fn version_key(name: &str) -> Vec<u32> {
    name.split(|c: char| !c.is_ascii_digit())
        .filter_map(|p| p.parse().ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A name no other test run uses at the same time.
    fn unique() -> u128 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    }

    fn write(p: &Path, text: &str) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }

    fn plist(pairs: &[(&str, &str)]) -> String {
        let body: String = pairs
            .iter()
            .map(|(k, v)| format!("<key>{k}</key>\n<string>{v}</string>\n"))
            .collect();
        format!("<?xml version=\"1.0\"?><plist><dict>{body}</dict></plist>")
    }

    #[test]
    fn swiftly_names_follow_the_folders() {
        assert_eq!(
            swiftly_name("swift-6.2.3-RELEASE").as_deref(),
            Some("6.2.3")
        );
        assert_eq!(
            swiftly_name("swift-6.3-DEVELOPMENT-SNAPSHOT-2026-01-16-a").as_deref(),
            Some("6.3-snapshot-2026-01-16")
        );
        assert_eq!(
            swiftly_name("swift-DEVELOPMENT-SNAPSHOT-2026-01-09-a").as_deref(),
            Some("main-snapshot-2026-01-09")
        );
        assert_eq!(swiftly_name("custom"), None);
    }

    #[test]
    fn finds_xcodes_bundles_and_swiftly() {
        let root = std::env::temp_dir().join(format!("oxide-swift-tc-{}", unique()));
        let _ = std::fs::remove_dir_all(&root);
        let apps = root.join("Applications");
        for (app, v) in [("Xcode-27.2.0.app", "27.2"), ("Xcode-26.4.app", "26.4")] {
            write(
                &apps.join(app).join("Contents/version.plist"),
                &plist(&[("CFBundleShortVersionString", v)]),
            );
            std::fs::create_dir_all(apps.join(app).join("Contents/Developer")).unwrap();
        }
        let link = root.join("xcode_select_link");
        #[cfg(unix)]
        std::os::unix::fs::symlink(apps.join("Xcode-27.2.0.app/Contents/Developer"), &link)
            .unwrap();
        let home = root.join("home");
        let tc = home.join("Library/Developer/Toolchains");
        write(
            &tc.join("swift-6.2.3-RELEASE.xctoolchain/Info.plist"),
            &plist(&[
                ("CFBundleIdentifier", "org.swift.623"),
                ("DisplayName", "Swift 6.2.3 Release"),
            ]),
        );
        write(
            &tc.join("swift-DEVELOPMENT-SNAPSHOT-2026-01-09-a.xctoolchain/Info.plist"),
            &plist(&[("DisplayName", "Swift Development Snapshot 2026-01-09")]),
        );
        write(
            &home.join(".swiftly/config.json"),
            r#"{ "installedToolchains": ["6.2.3"], "inUse": "6.2.3" }"#,
        );
        let places = Places {
            home: Some(home.clone()),
            applications: apps,
            library: root.join("Library"),
            xcode_select: link,
        };
        let all = scan(&places);
        let names: Vec<&str> = all.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "Xcode 27.2",
                "Xcode 26.4",
                "Swift Development Snapshot 2026-01-09",
                "Swift 6.2.3 Release"
            ]
        );
        assert_eq!(all[0].kind, Kind::Xcode { selected: true });
        assert!(all[0].bin.ends_with("XcodeDefault.xctoolchain/usr/bin"));
        let release = &all[3];
        assert_eq!(
            release.kind,
            Kind::Toolchain {
                swiftly: Some("6.2.3".into()),
                in_use: true
            }
        );
        assert_eq!(release.bundle_id.as_deref(), Some("org.swift.623"));
        let labels: Vec<String> = choices(&all).into_iter().map(|(_, l)| l).collect();
        assert_eq!(labels[1], "Xcode 27.2 (xcode-select)");
        assert_eq!(labels[4], "Swift 6.2.3 Release (swiftly)");
        assert_eq!(find(&all, &release.id), Some(release));

        write(&home.join("proj/.swift-version"), "6.2.3\n");
        std::fs::create_dir_all(home.join("proj/Sources/App")).unwrap();
        assert_eq!(
            swift_version_file(&home.join("proj/Sources/App")).as_deref(),
            Some("6.2.3")
        );
        let _ = std::fs::remove_dir_all(&root);
    }
}
