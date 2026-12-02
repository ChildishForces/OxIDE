//! Help ▸ Collect Logs and Diagnostic Data (S19), as IntelliJ's: a zip
//! of what a bug report needs, made in the temporary folder and shown in
//! the file manager. OxIDE keeps no log files, so it's the IDE's state
//! when asked: its version and the system's, the project's profiles, the
//! language servers and how they are, the settings changed from their
//! defaults (anything secret left out) and the notifications. No source
//! code goes in.

use std::io::Write;
use std::path::{Path, PathBuf};

use oxide_ui::kit::Action;
use serde_json::Value;

pub const COLLECT_LOGS: Action = Action::new("ide.collectLogs");
/// Help ▸ Submit a Bug Report… and Submit Feedback… (D-931): a new
/// issue on OxIDE's repository, its system filled in.
pub const SUBMIT_BUG: Action = Action::new("ide.submitBugReport");
pub const SUBMIT_FEEDBACK: Action = Action::new("ide.submitFeedback");

/// OxIDE's version, as the app gave it to the HTTP client (its
/// User-Agent); "unknown" before (in tests).
pub fn app_version() -> &'static str {
    oxide_net::user_agent()
        .strip_prefix("OxIDE/")
        .unwrap_or("unknown")
}

/// Where OxIDE's issues go.
pub const ISSUES_URL: &str = "https://github.com/ChildishForces/OxIDE/issues/new";

/// `s` as a URL query's value.
fn encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// The new issue's address: a bug report (`bug`) or feedback, its body
/// a template with `system` (see [`system_text`]) under it.
pub fn issue_url(bug: bool, system: &str) -> String {
    let (label, body) = if bug {
        (
            "bug",
            "## What happened\n\n\n## Steps to reproduce\n\n1. \n\n## What you expected\n\n\n",
        )
    } else {
        ("enhancement", "## Feedback\n\n\n")
    };
    let body = format!(
        "{body}## System\n\n```\n{}```\n\nIf it helps, attach the zip that Help ▸ Collect Logs and Diagnostic Data makes (look through it first).\n",
        system
    );
    format!("{ISSUES_URL}?labels={label}&body={}", encode(&body))
}

/// A file in the bundle: its name and text.
pub type Entry = (&'static str, String);

/// Whether a setting's value may be secret (a token, a password, a
/// header): it goes in as `<redacted>`.
pub fn is_secret(key: &str) -> bool {
    let k = key.to_lowercase();
    [
        "token",
        "secret",
        "password",
        "passwd",
        "auth",
        "credential",
        "header",
        "api_key",
        "apikey",
        "env",
    ]
    .iter()
    .any(|w| k.contains(w))
}

/// Settings as `key = value` lines, secrets redacted; under a heading.
pub fn settings_text(heading: &str, values: &[(String, Value)]) -> String {
    let mut out = format!("[{heading}]\n");
    if values.is_empty() {
        out.push_str("(none changed)\n");
    }
    for (k, v) in values {
        let shown = if is_secret(k) {
            "<redacted>".to_string()
        } else {
            v.to_string()
        };
        out.push_str(&format!("{k} = {shown}\n"));
    }
    out
}

/// The system: OxIDE's version, the OS and the machine.
pub fn system_text(version: &str, project: &Path, profiles: &[&str]) -> String {
    format!(
        "OxIDE {version}\nOS: {} ({})\nCPUs: {}\nProject: {}\nProfiles: {}\n",
        std::env::consts::OS,
        std::env::consts::ARCH,
        std::thread::available_parallelism().map_or(0, |n| n.get()),
        project.display(),
        if profiles.is_empty() {
            "none".to_string()
        } else {
            profiles.join(", ")
        },
    )
}

/// Local time `secs` (seconds since the epoch, offset already added) as
/// `YYYYMMDD-HHMMSS`.
pub fn stamp(secs: i64) -> String {
    let (days, rest) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    // Howard Hinnant's civil_from_days.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}{m:02}{d:02}-{:02}{:02}{:02}",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    )
}

/// The bundle's name: `oxide-diagnostics-<stamp>.zip`.
pub fn bundle_name(stamp: &str) -> String {
    format!("oxide-diagnostics-{stamp}.zip")
}

/// Write `entries` into a zip at `path`.
pub fn write_zip(path: &Path, entries: &[Entry]) -> Result<PathBuf, String> {
    let f = std::fs::File::create(path).map_err(|e| e.to_string())?;
    let mut z = zip::ZipWriter::new(f);
    let opts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    for (name, text) in entries {
        z.start_file(*name, opts).map_err(|e| e.to_string())?;
        z.write_all(text.as_bytes()).map_err(|e| e.to_string())?;
    }
    z.finish().map_err(|e| e.to_string())?;
    Ok(path.to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn secrets_stay_out_and_the_zip_reads_back() {
        assert!(is_secret("mcp.token") && is_secret("http.headers") && is_secret("run.env"));
        assert!(!is_secret("editor.font_size"));
        let t = settings_text(
            "Global",
            &[
                ("editor.font_size".into(), json!(14)),
                ("github.token".into(), json!("ghp_secret")),
            ],
        );
        assert!(t.contains("editor.font_size = 14"));
        assert!(t.contains("github.token = <redacted>") && !t.contains("ghp_secret"));
        assert!(settings_text("Project", &[]).contains("(none changed)"));
        assert_eq!(stamp(1_796_212_800 + 3661), "20261202-130101");
        let u = issue_url(true, "OxIDE 1.0\n");
        assert!(u.starts_with(
            "https://github.com/ChildishForces/OxIDE/issues/new?labels=bug&body=%23%23%20What%20happened"
        ));
        assert!(u.contains("OxIDE%201.0%0A") && !u.contains(' '));
        assert!(issue_url(false, "").contains("labels=enhancement&body=%23%23%20Feedback"));
        assert!(system_text("1.0", Path::new("/p"), &["one"]).contains("Profiles: one"));
        let dir = std::env::temp_dir().join(format!("oxide-diag-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(bundle_name("20261202-120000"));
        write_zip(
            &path,
            &[("system.txt", "OxIDE".into()), ("settings.txt", t)],
        )
        .unwrap();
        let mut z = zip::ZipArchive::new(std::fs::File::open(&path).unwrap()).unwrap();
        let mut names: Vec<String> = z.file_names().map(|n| n.unwrap().to_string()).collect();
        names.sort();
        assert_eq!(names, ["settings.txt", "system.txt"]);
        let mut s = String::new();
        std::io::Read::read_to_string(&mut z.by_name("system.txt").unwrap(), &mut s).unwrap();
        assert_eq!(s, "OxIDE");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
