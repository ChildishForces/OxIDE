//! The iOS companion app (ADR 0026) built for the App Store, signed, and
//! uploaded to App Store Connect, where TestFlight's testers get it and it
//! can be submitted for review (D-1797172324). The `ios-rc.yml` and
//! `ios-release.yml` workflows run it, through `ios-build.yml`
//! (D-1797406901).
//!
//! The Xcode project keeps no signing settings: no team, no style, no
//! identity, no profile. This task injects them for its own build, from
//! the App Store provisioning profile it's given, as an xcconfig passed to
//! `xcodebuild -xcconfig` (which wins over the project's and
//! `Config/Local.xcconfig`'s), with the version and the build number.

use crate::{Args, Result, output, root, run as run_cmd, step};
use std::path::{Path, PathBuf};
use std::process::Command;

const PROJECT: &str = "apps/ios/OxideCompanion.xcodeproj";
const SCHEME: &str = "OxideCompanion";
/// Where the project's own settings are, the bundle id among them.
const BASE_XCCONFIG: &str = "apps/ios/Config/Base.xcconfig";
/// The certificate the App Store's profiles are made for.
const IDENTITY: &str = "Apple Distribution";
/// Where Xcode (16 and later) keeps profiles, in the home folder.
const PROFILES: &str = "Library/Developer/Xcode/UserData/Provisioning Profiles";

/// `ios-app --version V [--build N] [--profile FILE] [--upload]`.
pub fn run(args: &[String]) -> Result {
    let a = Args::parse(args, &["version", "build", "profile"], &["upload"])?;
    if !a.positional.is_empty() {
        return Err("ios-app takes only --version, --build, --profile and --upload".into());
    }
    let given = a.need("version")?;
    let version = crate::version::normalize(given).ok_or_else(|| {
        format!("{given:?} isn't a version: give 1.2.3 (or 1.2.3-rc.1, or v1.2.3)")
    })?;
    let marketing = marketing_version(&version);
    let build = match a.get("build") {
        Some(b) if is_build_number(b) => b.to_string(),
        Some(b) => return Err(format!("--build {b:?} isn't a build number (digits)")),
        None => epoch_seconds().to_string(),
    };
    let profile_path = a
        .get("profile")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("OXIDE_IOS_PROFILE").map(PathBuf::from))
        .filter(|p| !p.as_os_str().is_empty())
        .ok_or("give the App Store provisioning profile: --profile FILE or OXIDE_IOS_PROFILE")?;
    // The key is checked before the build, so a missing one fails at once.
    let upload_key = if a.flag("upload") {
        Some(UploadKey::from_env()?)
    } else {
        None
    };

    let root = root();
    let base = std::fs::read_to_string(root.join(BASE_XCCONFIG))
        .map_err(|e| format!("{BASE_XCCONFIG}: {e}"))?;
    let bundle_id = setting(&base, "PRODUCT_BUNDLE_IDENTIFIER")
        .ok_or_else(|| format!("no PRODUCT_BUNDLE_IDENTIFIER in {BASE_XCCONFIG}"))?;

    let out = std::env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("target"))
        .join("ios-app");
    if out.exists() {
        std::fs::remove_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
    }
    std::fs::create_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;

    step("read the provisioning profile");
    let profile = Profile::read(&profile_path, &out)?;
    // xcodebuild prints the team; a public repository's log mustn't.
    if std::env::var_os("GITHUB_ACTIONS").is_some() && !profile.team.is_empty() {
        println!("::add-mask::{}", profile.team);
    }
    profile.check(&bundle_id, &crate::update::today())?;
    println!(
        "{} ({}), for {bundle_id}, until {}",
        profile.name,
        profile.uuid,
        &profile.expires[..10]
    );
    let home = std::env::var_os("HOME").ok_or("HOME isn't set")?;
    profile.install(&Path::new(&home).join(PROFILES))?;

    step(&format!(
        "archive OxIDE Companion {marketing} ({build}){}",
        if marketing == version {
            String::new()
        } else {
            format!(", from {version}")
        }
    ));
    let signing = out.join("Signing.xcconfig");
    write(&signing, &signing_xcconfig(&profile, &marketing, &build))?;
    let archive = out.join("OxideCompanion.xcarchive");
    run_cmd(
        Command::new("xcodebuild")
            .current_dir(&root)
            .args(["archive", "-project", PROJECT, "-scheme", SCHEME])
            .args(["-configuration", "Release"])
            .args(["-destination", "generic/platform=iOS"])
            .arg("-archivePath")
            .arg(&archive)
            .arg("-xcconfig")
            .arg(&signing),
    )?;

    step("export it for the App Store");
    let options = out.join("ExportOptions.plist");
    write(&options, &export_options(&profile, &bundle_id))?;
    let export = out.join("export");
    run_cmd(
        Command::new("xcodebuild")
            .current_dir(&root)
            .arg("-exportArchive")
            .arg("-archivePath")
            .arg(&archive)
            .arg("-exportPath")
            .arg(&export)
            .arg("-exportOptionsPlist")
            .arg(&options),
    )?;
    let exported = export.join("OxideCompanion.ipa");
    if !exported.is_file() {
        return Err(format!("the export made no {}", exported.display()));
    }
    let dist = root.join("dist");
    std::fs::create_dir_all(&dist).map_err(|e| format!("{}: {e}", dist.display()))?;
    let ipa = dist.join(format!("OxideCompanion-{version}-{build}.ipa"));
    std::fs::copy(&exported, &ipa).map_err(|e| format!("{}: {e}", ipa.display()))?;
    println!("wrote {}", ipa.display());

    if let Some(key) = upload_key {
        step("upload it to App Store Connect");
        run_cmd(
            Command::new("xcrun")
                // altool finds AuthKey_<id>.p8 in this folder. These flags
                // are the ones Xcode 26's and 27's altool both take.
                .env("API_PRIVATE_KEYS_DIR", &key.dir)
                .args(["altool", "--upload-app", "--type", "ios", "--file"])
                .arg(&ipa)
                .args(["--apiKey", &key.id, "--apiIssuer", &key.issuer]),
        )?;
        println!(
            "uploaded {marketing} ({build}): it reaches TestFlight once App Store Connect has processed it"
        );
    }
    Ok(())
}

/// The App Store's version of a version: `X.Y.Z` alone (App Store Connect
/// takes no pre-release), so 0.3.0-rc.1 is 0.3.0's candidate.
fn marketing_version(version: &str) -> String {
    version.split('-').next().unwrap_or(version).to_string()
}

fn is_build_number(b: &str) -> bool {
    !b.is_empty() && b.bytes().all(|c| c.is_ascii_digit())
}

/// The default build number: the time, in seconds, which only grows, across
/// release candidates and releases alike (each upload of a version needs a
/// higher one), with no counter to keep.
fn epoch_seconds() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// An xcconfig's setting, as written on a line of its own (`NAME = value`,
/// no condition).
fn setting(xcconfig: &str, name: &str) -> Option<String> {
    xcconfig.lines().find_map(|l| {
        let (n, v) = l.split_once('=')?;
        (n.trim() == name).then(|| v.trim().to_string())
    })
}

fn write(path: &Path, text: &str) -> Result {
    std::fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))
}

/// The settings this build injects: manual signing with the profile, and
/// the version. The specifier is the profile's name: Xcode finds none by
/// UUID there.
fn signing_xcconfig(profile: &Profile, marketing: &str, build: &str) -> String {
    format!(
        "// Written by `cargo xtask ios-app` for one build: not kept.\n\
         CODE_SIGN_STYLE = Manual\n\
         DEVELOPMENT_TEAM = {team}\n\
         CODE_SIGN_IDENTITY = {IDENTITY}\n\
         PROVISIONING_PROFILE_SPECIFIER = {name}\n\
         MARKETING_VERSION = {marketing}\n\
         CURRENT_PROJECT_VERSION = {build}\n",
        team = profile.team,
        name = profile.name,
    )
}

/// `xcodebuild -exportArchive`'s options: an App Store Connect export,
/// signed manually with the profile, written to disk (uploaded after).
fn export_options(profile: &Profile, bundle_id: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>method</key>
	<string>app-store-connect</string>
	<key>destination</key>
	<string>export</string>
	<key>teamID</key>
	<string>{team}</string>
	<key>signingStyle</key>
	<string>manual</string>
	<key>signingCertificate</key>
	<string>{IDENTITY}</string>
	<key>provisioningProfiles</key>
	<dict>
		<key>{bundle_id}</key>
		<string>{uuid}</string>
	</dict>
	<key>uploadSymbols</key>
	<true/>
	<key>manageAppVersionAndBuildNumber</key>
	<false/>
</dict>
</plist>
"#,
        team = xml_escape(&profile.team),
        uuid = xml_escape(&profile.uuid),
        bundle_id = xml_escape(bundle_id),
    )
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// What the build needs of a provisioning profile.
struct Profile {
    file: PathBuf,
    uuid: String,
    name: String,
    team: String,
    /// `TEAM.bundle.id`.
    app_id: String,
    /// `YYYY-MM-DDTHH:MM:SSZ`.
    expires: String,
    /// Whether it lists devices: a development or ad hoc profile does, an
    /// App Store one doesn't.
    has_devices: bool,
}

impl Profile {
    /// Reads a `.mobileprovision` (a CMS-signed plist), decoded into `dir`.
    fn read(file: &Path, dir: &Path) -> Result<Profile> {
        let plist = dir.join("profile.plist");
        run_cmd(
            Command::new("security")
                .args(["cms", "-D", "-i"])
                .arg(file)
                .arg("-o")
                .arg(&plist),
        )
        .map_err(|e| format!("{} isn't a provisioning profile: {e}", file.display()))?;
        let get = |key: &str| -> Result<String> {
            output(
                Command::new("plutil")
                    .args(["-extract", key, "raw", "-o", "-"])
                    .arg(&plist),
            )
            .map(|s| s.trim().to_string())
            .map_err(|_| format!("the profile has no {key}"))
        };
        let has_devices = Command::new("plutil")
            .args(["-extract", "ProvisionedDevices", "raw", "-o", "-"])
            .arg(&plist)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
        Ok(Profile {
            file: file.to_path_buf(),
            uuid: get("UUID")?,
            name: get("Name")?,
            team: get("TeamIdentifier.0")?,
            app_id: get("Entitlements.application-identifier")?,
            expires: get("ExpirationDate")?,
            has_devices,
        })
    }

    /// Fails unless it's an App Store profile for the app, not expired by
    /// `today` (`YYYY-MM-DD`).
    fn check(&self, bundle_id: &str, today: &str) -> Result {
        let wanted = format!("{}.{bundle_id}", self.team);
        if self.app_id != wanted {
            return Err(format!(
                "the profile {:?} is for {}, not {wanted}: make an App Store profile for {bundle_id}",
                self.name, self.app_id
            ));
        }
        if self.has_devices {
            return Err(format!(
                "the profile {:?} lists devices (a development or ad hoc profile): give an App Store one",
                self.name
            ));
        }
        if self.expires.len() < 10 || &self.expires[..10] <= today {
            return Err(format!(
                "the profile {:?} expired on {}: make it again in the developer portal",
                self.name, self.expires
            ));
        }
        if self.uuid.is_empty()
            || !self
                .uuid
                .bytes()
                .all(|b| b.is_ascii_hexdigit() || b == b'-')
        {
            return Err(format!("the profile's UUID {:?} isn't one", self.uuid));
        }
        Ok(())
    }

    /// Puts it in `dir`, where Xcode looks for profiles. One that's there
    /// already is left alone: it may be the very file we were given, and
    /// copying a file onto itself empties it.
    fn install(&self, dir: &Path) -> Result {
        let bytes =
            std::fs::read(&self.file).map_err(|e| format!("{}: {e}", self.file.display()))?;
        let to = dir.join(format!("{}.mobileprovision", self.uuid));
        if std::fs::read(&to).is_ok_and(|there| there == bytes) {
            return Ok(());
        }
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        std::fs::write(&to, bytes).map_err(|e| format!("{}: {e}", to.display()))
    }
}

/// An App Store Connect API key, for the upload: `OXIDE_ASC_KEY` (the
/// path of its `.p8` file, named `AuthKey_<id>.p8` as Apple names it),
/// `OXIDE_ASC_KEY_ID`, `OXIDE_ASC_ISSUER_ID`.
struct UploadKey {
    dir: PathBuf,
    id: String,
    issuer: String,
}

impl UploadKey {
    fn from_env() -> Result<UploadKey> {
        let var = |name: &str| std::env::var(name).ok().filter(|v| !v.trim().is_empty());
        let path = var("OXIDE_ASC_KEY")
            .map(PathBuf::from)
            .ok_or("--upload needs OXIDE_ASC_KEY, the App Store Connect API key's .p8 file")?;
        if !path.is_file() {
            return Err(format!("OXIDE_ASC_KEY: no file {}", path.display()));
        }
        let id = var("OXIDE_ASC_KEY_ID").ok_or("--upload needs OXIDE_ASC_KEY_ID, the key's ID")?;
        let issuer = var("OXIDE_ASC_ISSUER_ID").ok_or(
            "--upload needs OXIDE_ASC_ISSUER_ID, the Team Keys' Issuer ID (an Individual key can't upload)",
        )?;
        let id = id.trim().to_string();
        let path = path
            .canonicalize()
            .map_err(|e| format!("{}: {e}", path.display()))?;
        let name = format!("AuthKey_{id}.p8");
        if path.file_name().is_none_or(|n| n != name.as_str()) {
            return Err(format!(
                "OXIDE_ASC_KEY's file must be named {name}, as Apple names it"
            ));
        }
        Ok(UploadKey {
            dir: path.parent().unwrap_or(Path::new("/")).to_path_buf(),
            id,
            issuer: issuer.trim().to_string(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile() -> Profile {
        Profile {
            file: PathBuf::from("p.mobileprovision"),
            uuid: "0a1b2c3d-0000-4000-8000-123456789abc".into(),
            name: "OxIDE Companion App Store".into(),
            team: "ABCDE12345".into(),
            app_id: "ABCDE12345.com.example.app".into(),
            expires: "2027-06-01T10:00:00Z".into(),
            has_devices: false,
        }
    }

    #[test]
    fn a_release_candidate_is_its_versions_candidate() {
        assert_eq!(marketing_version("0.3.0-rc.1"), "0.3.0");
        assert_eq!(marketing_version("0.3.0-companion.2"), "0.3.0");
        assert_eq!(marketing_version("1.2.3"), "1.2.3");
    }

    #[test]
    fn build_numbers_are_digits() {
        assert!(is_build_number("1797400000"));
        assert!(!is_build_number(""));
        assert!(!is_build_number("1.2"));
        assert!(!is_build_number("12a"));
    }

    #[test]
    fn the_bundle_id_is_read_from_its_own_line() {
        let x = "// PRODUCT_BUNDLE_IDENTIFIER in a comment\n\
                 PRODUCT_NAME = OxideCompanion\n\
                 PRODUCT_BUNDLE_IDENTIFIER = com.example.app\n";
        assert_eq!(
            setting(x, "PRODUCT_BUNDLE_IDENTIFIER").as_deref(),
            Some("com.example.app")
        );
        assert_eq!(setting(x, "DEVELOPMENT_TEAM"), None);
    }

    #[test]
    fn the_projects_own_settings_hold_no_signing() {
        let base = std::fs::read_to_string(root().join(BASE_XCCONFIG)).unwrap();
        for name in [
            "DEVELOPMENT_TEAM",
            "CODE_SIGN_STYLE",
            "CODE_SIGN_IDENTITY",
            "PROVISIONING_PROFILE",
            "PROVISIONING_PROFILE_SPECIFIER",
        ] {
            assert_eq!(setting(&base, name), None, "{name} is in {BASE_XCCONFIG}");
        }
        let project =
            std::fs::read_to_string(root().join(PROJECT).join("project.pbxproj")).unwrap();
        for name in [
            "DEVELOPMENT_TEAM",
            "DevelopmentTeam",
            "CODE_SIGN_STYLE",
            "CODE_SIGN_IDENTITY",
            "PROVISIONING_PROFILE",
            "ProvisioningStyle",
        ] {
            assert!(!project.contains(name), "{name} is in {PROJECT}");
        }
        assert!(setting(&base, "PRODUCT_BUNDLE_IDENTIFIER").is_some());
    }

    #[test]
    fn the_app_answers_export_compliance_itself() {
        // App Store Connect asks for each build unless the app says
        // (D-1797943911).
        let plist = std::fs::read_to_string(root().join("apps/ios/Config/Info.plist")).unwrap();
        assert!(
            plist.contains("<key>ITSAppUsesNonExemptEncryption</key>\n\t<false/>"),
            "apps/ios/Config/Info.plist must answer ITSAppUsesNonExemptEncryption"
        );
    }

    #[test]
    fn only_an_app_store_profile_for_the_app_in_date_passes() {
        let p = profile();
        assert!(p.check("com.example.app", "2026-12-16").is_ok());
        assert!(p.check("com.example.other", "2026-12-16").is_err());
        assert!(p.check("com.example.app", "2027-06-01").is_err());
        let adhoc = Profile {
            has_devices: true,
            ..profile()
        };
        assert!(adhoc.check("com.example.app", "2026-12-16").is_err());
    }

    #[test]
    fn the_injected_settings_sign_manually_with_the_profile() {
        let x = signing_xcconfig(&profile(), "0.3.0", "1797400000");
        assert_eq!(setting(&x, "CODE_SIGN_STYLE").as_deref(), Some("Manual"));
        assert_eq!(
            setting(&x, "DEVELOPMENT_TEAM").as_deref(),
            Some("ABCDE12345")
        );
        assert_eq!(
            setting(&x, "PROVISIONING_PROFILE_SPECIFIER").as_deref(),
            Some("OxIDE Companion App Store")
        );
        assert_eq!(setting(&x, "MARKETING_VERSION").as_deref(), Some("0.3.0"));
        assert_eq!(
            setting(&x, "CURRENT_PROJECT_VERSION").as_deref(),
            Some("1797400000")
        );
        let o = export_options(&profile(), "com.example.app");
        assert!(o.contains("<key>com.example.app</key>"));
        assert!(o.contains("<string>app-store-connect</string>"));
        assert!(o.contains("<string>ABCDE12345</string>"));
    }

    #[test]
    fn installing_an_installed_profile_keeps_it() {
        let dir = crate::temp_dir("profiles").unwrap();
        let given = dir.join("given.mobileprovision");
        std::fs::write(&given, b"profile").unwrap();
        let installed = dir.join("in/0a1b2c3d-0000-4000-8000-123456789abc.mobileprovision");
        let mut p = profile();
        p.file = given;
        p.install(&dir.join("in")).unwrap();
        assert_eq!(std::fs::read(&installed).unwrap(), b"profile");
        // Given the installed file itself.
        p.file = installed.clone();
        p.install(&dir.join("in")).unwrap();
        assert_eq!(std::fs::read(&installed).unwrap(), b"profile");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
