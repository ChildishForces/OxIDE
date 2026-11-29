//! Go's toolchain as a component (D-575): go.dev's listing of releases
//! (`/dl/?mode=json`), the newest stable one's archive for this machine
//! and its SHA-256.

use oxide_workbench::components::{self, Release};

/// The newest stable Go for `os` and `arch` (Rust's names).
pub fn latest(os: &str, arch: &str) -> Result<Release, String> {
    pick(&components::json("https://go.dev/dl/?mode=json")?, os, arch)
}

fn pick(v: &serde_json::Value, os: &str, arch: &str) -> Result<Release, String> {
    let (gos, garch) = (
        match os {
            "macos" => "darwin",
            o => o,
        },
        match arch {
            "aarch64" => "arm64",
            "x86_64" => "amd64",
            a => a,
        },
    );
    let release = v
        .as_array()
        .and_then(|l| l.iter().find(|r| r["stable"].as_bool() == Some(true)))
        .ok_or("go.dev lists no stable release")?;
    let version = release["version"]
        .as_str()
        .ok_or("the release has no version")?;
    let file = release["files"]
        .as_array()
        .and_then(|f| {
            f.iter().find(|f| {
                f["os"].as_str() == Some(gos)
                    && f["arch"].as_str() == Some(garch)
                    && f["kind"].as_str() == Some("archive")
            })
        })
        .ok_or_else(|| format!("there's no {version} for this machine ({os} {arch})"))?;
    let name = file["filename"].as_str().ok_or("the file has no name")?;
    let sha256 = file["sha256"]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("go.dev publishes no checksum for {name}"))?;
    Ok(Release {
        version: version.trim_start_matches("go").to_string(),
        url: format!("https://go.dev/dl/{name}"),
        file: name.to_string(),
        sha256: sha256.to_string(),
        size: file["size"].as_u64().unwrap_or(0),
        bin: if gos == "windows" {
            "go/bin/go.exe"
        } else {
            "go/bin/go"
        }
        .to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The newest stable release's archive for the machine (not an
    /// unstable one, not the installer), its digest and where go is in it.
    #[test]
    fn picks_the_newest_stable_archive() {
        let v = serde_json::json!([
            { "version": "go1.28rc1", "stable": false, "files": [] },
            { "version": "go1.27.4", "stable": true, "files": [
                { "filename": "go1.27.4.darwin-arm64.pkg", "os": "darwin", "arch": "arm64",
                  "kind": "installer", "sha256": "aa", "size": 1 },
                { "filename": "go1.27.4.darwin-arm64.tar.gz", "os": "darwin", "arch": "arm64",
                  "kind": "archive", "sha256": "bb", "size": 2 },
                { "filename": "go1.27.4.windows-amd64.zip", "os": "windows", "arch": "amd64",
                  "kind": "archive", "sha256": "cc", "size": 3 }
            ]}
        ]);
        let r = pick(&v, "macos", "aarch64").unwrap();
        assert_eq!(
            (
                r.version.as_str(),
                r.file.as_str(),
                r.sha256.as_str(),
                r.bin.as_str()
            ),
            ("1.27.4", "go1.27.4.darwin-arm64.tar.gz", "bb", "go/bin/go")
        );
        assert_eq!(r.url, "https://go.dev/dl/go1.27.4.darwin-arm64.tar.gz");
        assert_eq!(pick(&v, "windows", "x86_64").unwrap().bin, "go/bin/go.exe");
        assert!(pick(&v, "linux", "x86_64").is_err());
    }
}
