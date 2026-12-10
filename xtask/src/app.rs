//! OxIDE.app and its DMG for macOS (D-375): Apple Silicon, macOS 14+,
//! signed with the keychain's Developer ID Application certificate,
//! notarized and stapled. `make-app.sh`'s steps, ported in D-1130, plus
//! the update's archive (ADR 0024).

use crate::version::workspace_version;
use crate::{Args, Result, cargo, output, root, run as run_cmd, step, temp_dir};
use std::path::{Path, PathBuf};
use std::process::Command;

/// The steps, in the order every step runs.
const STEPS: [&str; 9] = [
    "build",
    "icon",
    "assemble",
    "sign",
    "notarize-app",
    "archive",
    "dmg",
    "notarize-dmg",
    "check",
];
/// Left out of every step by `--no-notarize`: an update's archive is
/// published only notarized.
const NOTARIZED_ONLY: [&str; 3] = ["notarize-app", "archive", "notarize-dmg"];
/// The platform the app is built for, as the update feed names it.
const PLATFORM: &str = "macos-aarch64";
/// The renderer's word-break dictionaries (D-1144): written by its build
/// script, loaded from the app's resources.
const DICTIONARIES: &str = "segmenter-dictionaries.bin";

struct App {
    root: PathBuf,
    version: String,
    build: String,
    profile: String,
    app: PathBuf,
    dmg: PathBuf,
    archive: PathBuf,
    /// Its own target folder: a deployment target rebuilds C dependencies,
    /// and shouldn't churn the development build.
    target: PathBuf,
    bin: PathBuf,
    icon: PathBuf,
}

/// `app [--build N] [--no-notarize] [STEP...]`.
pub fn run(args: &[String]) -> Result {
    let a = Args::parse(args, &["build"], &["no-notarize"])?;
    for s in &a.positional {
        if !STEPS.contains(&s.as_str()) {
            return Err(format!("no step {s:?}: the steps are {}", STEPS.join(", ")));
        }
    }
    let steps: Vec<&str> = if a.positional.is_empty() {
        STEPS
            .into_iter()
            .filter(|s| !a.flag("no-notarize") || !NOTARIZED_ONLY.contains(s))
            .collect()
    } else {
        a.positional.iter().map(String::as_str).collect()
    };
    let root = root();
    let version = workspace_version()?;
    let dist = root.join("dist");
    let target = root.join("target/app");
    let app = App {
        build: a.get("build").unwrap_or("1").to_string(),
        profile: std::env::var("OXIDE_NOTARY_PROFILE").unwrap_or_else(|_| "oxide-notary".into()),
        app: dist.join("OxIDE.app"),
        dmg: dist.join(format!("OxIDE-{version}.dmg")),
        archive: dist.join(format!("OxIDE-{version}-{PLATFORM}.tar.gz")),
        bin: target.join("aarch64-apple-darwin/release/oxide"),
        icon: target.join("icon"),
        target,
        version,
        root,
    };
    for s in steps {
        match s {
            "build" => app.build()?,
            "icon" => app.icon()?,
            "assemble" => app.assemble()?,
            "sign" => app.sign()?,
            "notarize-app" => app.notarize_app()?,
            "archive" => app.archive()?,
            "dmg" => app.dmg()?,
            "notarize-dmg" => app.notarize_dmg()?,
            "check" => app.check()?,
            _ => unreachable!(),
        }
    }
    Ok(())
}

/// Fails unless `path` is there, naming the step that makes it.
fn need(path: &Path, step: &str) -> Result {
    if path.exists() {
        Ok(())
    } else {
        Err(format!(
            "{} isn't there: run the {step} step first",
            path.display()
        ))
    }
}

fn cmd(program: &str) -> Command {
    Command::new(program)
}

fn io(what: &Path) -> impl Fn(std::io::Error) -> String + '_ {
    move |e| format!("{}: {e}", what.display())
}

fn copy(from: &Path, to: &Path) -> Result {
    std::fs::copy(from, to).map_err(io(from))?;
    Ok(())
}

/// The signing identity: OXIDE_SIGN_ID, else the keychain's first
/// Developer ID Application.
fn sign_id() -> Result<String> {
    if let Ok(id) = std::env::var("OXIDE_SIGN_ID")
        && !id.is_empty()
    {
        return Ok(id);
    }
    let list = output(cmd("security").args(["find-identity", "-v", "-p", "codesigning"]))?;
    list.lines()
        .find_map(|l| {
            let start = l.find("\"Developer ID Application: ")? + 1;
            let len = l[start..].find('"')?;
            Some(l[start..start + len].to_string())
        })
        .ok_or_else(|| "No Developer ID Application certificate in the keychain".into())
}

impl App {
    fn notarize(&self, file: &Path) -> Result {
        step(&format!(
            "Notarizing {}",
            file.file_name().unwrap().to_string_lossy()
        ));
        let mut c = cmd("xcrun");
        c.args(["notarytool", "submit"])
            .arg(file)
            .args(["--keychain-profile", &self.profile]);
        if let Some(k) = std::env::var_os("OXIDE_NOTARY_KEYCHAIN").filter(|k| !k.is_empty()) {
            c.arg("--keychain").arg(k);
        }
        run_cmd(c.arg("--wait"))
    }

    fn build(&self) -> Result {
        step(&format!(
            "Building {} ({}) for Apple Silicon, macOS 14+",
            self.version, self.build
        ));
        // Cargo's messages on stdout, for where build scripts wrote their
        // files; its progress and diagnostics still show on stderr.
        let messages = output(
            cargo()
                .current_dir(&self.root)
                .env("MACOSX_DEPLOYMENT_TARGET", "14.0")
                .env("CARGO_TARGET_DIR", &self.target)
                .args([
                    "build",
                    "--release",
                    "-p",
                    "oxide-app",
                    "--target",
                    "aarch64-apple-darwin",
                    "--message-format=json-render-diagnostics",
                ]),
        )?;
        // The word-break dictionaries the renderer reads from the app's
        // resources (D-1144), kept beside the binary for `assemble`.
        let out = out_dir(&messages, "oxide-render")
            .ok_or("cargo didn't say where oxide-render's build script wrote")?;
        copy(&out.join(DICTIONARIES), &self.dictionaries())
    }

    /// The renderer's dictionaries, as `build` leaves them.
    fn dictionaries(&self) -> PathBuf {
        self.bin.with_file_name(DICTIONARIES)
    }

    fn icon(&self) -> Result {
        step("Compiling the icon");
        if self.icon.exists() {
            std::fs::remove_dir_all(&self.icon).map_err(io(&self.icon))?;
        }
        std::fs::create_dir_all(&self.icon).map_err(io(&self.icon))?;
        output(
            cmd("xcrun")
                .arg("actool")
                .arg(self.root.join("packaging/macos/OxideLogo.icon"))
                .arg("--compile")
                .arg(&self.icon)
                .args([
                    "--platform",
                    "macosx",
                    "--minimum-deployment-target",
                    "14.0",
                    "--app-icon",
                    "OxideLogo",
                    "--output-partial-info-plist",
                ])
                .arg(self.icon.join("partial.plist")),
        )?;
        Ok(())
    }

    fn assemble(&self) -> Result {
        need(&self.bin, "build")?;
        need(&self.icon.join("Assets.car"), "icon")?;
        step(&format!("Assembling {}", self.app.display()));
        if self.app.exists() {
            std::fs::remove_dir_all(&self.app).map_err(io(&self.app))?;
        }
        let contents = self.app.join("Contents");
        let macos = contents.join("MacOS");
        let resources = contents.join("Resources");
        for d in [&macos, &resources] {
            std::fs::create_dir_all(d).map_err(io(d))?;
        }
        let exe = macos.join("oxide");
        copy(&self.bin, &exe)?;
        // Symbols out of the shipped binary (line tables stay in target/app).
        run_cmd(cmd("strip").args(["-S", "-x"]).arg(&exe))?;
        for f in ["Assets.car", "OxideLogo.icns"] {
            copy(&self.icon.join(f), &resources.join(f))?;
        }
        // The license, its notice and third-party notices, and the About
        // panel's credits that point at them (D-1102).
        for f in ["LICENSE", "NOTICE", "packaging/macos/Credits.rtf"] {
            let from = self.root.join(f);
            copy(&from, &resources.join(from.file_name().unwrap()))?;
        }
        crate::notices::write(&self.root, &resources.join("THIRD-PARTY-NOTICES.txt"))?;
        need(&self.dictionaries(), "build")?;
        copy(&self.dictionaries(), &resources.join(DICTIONARIES))?;
        let template = self.root.join("packaging/macos/Info.plist");
        let plist = std::fs::read_to_string(&template)
            .map_err(io(&template))?
            .replace("@VERSION@", &self.version)
            .replace("@BUILD@", &self.build);
        let info = contents.join("Info.plist");
        std::fs::write(&info, plist).map_err(io(&info))?;
        output(cmd("plutil").arg("-lint").arg(&info))?;
        Ok(())
    }

    fn sign(&self) -> Result {
        need(&self.app, "assemble")?;
        let id = sign_id()?;
        step(&format!("Signing with {id}"));
        run_cmd(
            cmd("codesign")
                .args(["--force", "--options", "runtime", "--timestamp"])
                .arg("--entitlements")
                .arg(self.root.join("packaging/macos/OxIDE.entitlements"))
                .args(["--sign", &id])
                .arg(&self.app),
        )?;
        run_cmd(
            cmd("codesign")
                .args(["--verify", "--strict", "--verbose=2"])
                .arg(&self.app),
        )
    }

    fn notarize_app(&self) -> Result {
        need(&self.app, "assemble")?;
        let zip = self.app.with_file_name("OxIDE-notarize.zip");
        run_cmd(
            cmd("ditto")
                .args(["-c", "-k", "--keepParent"])
                .arg(&self.app)
                .arg(&zip),
        )?;
        self.notarize(&zip)?;
        std::fs::remove_file(&zip).map_err(io(&zip))?;
        run_cmd(cmd("xcrun").args(["stapler", "staple"]).arg(&self.app))
    }

    /// The update's download (ADR 0024): the app as `.tar.gz`, unpacked
    /// again with the same crates the updater unpacks it with, and the
    /// copy's signature checked.
    fn archive(&self) -> Result {
        need(&self.app, "assemble")?;
        step(&format!("Archiving {}", self.archive.display()));
        let started = std::time::Instant::now();
        write_archive(&self.app, &self.archive)?;
        let packed = started.elapsed();
        let check = temp_dir("archive")?;
        let file = std::fs::File::open(&self.archive).map_err(io(&self.archive))?;
        let started = std::time::Instant::now();
        let mut tar = tar::Archive::new(flate2::read::GzDecoder::new(file));
        tar.set_preserve_permissions(true);
        tar.unpack(&check).map_err(io(&self.archive))?;
        let unpacked = started.elapsed();
        let copy = check.join("OxIDE.app");
        let verified = run_cmd(
            cmd("codesign")
                .args(["--verify", "--strict", "--deep"])
                .arg(&copy),
        );
        std::fs::remove_dir_all(&check).map_err(io(&check))?;
        verified.map_err(|e| format!("the archive's app doesn't verify: {e}"))?;
        let file = std::fs::File::open(&self.archive).map_err(io(&self.archive))?;
        let (sha256, size) = oxide_update::sha256(file).map_err(io(&self.archive))?;
        println!(
            "{}: {:.1} MB, sha256 {sha256}\npacked in {:.1} s, unpacked in {:.1} s; the copy's signature verifies",
            self.archive.display(),
            size as f64 / 1e6,
            packed.as_secs_f64(),
            unpacked.as_secs_f64()
        );
        Ok(())
    }

    fn dmg(&self) -> Result {
        need(&self.app, "assemble")?;
        let id = sign_id()?;
        step(&format!("Making {}", self.dmg.display()));
        let stage = temp_dir("dmg")?;
        let result = (|| {
            run_cmd(cmd("cp").arg("-R").arg(&self.app).arg(&stage))?;
            std::os::unix::fs::symlink("/Applications", stage.join("Applications"))
                .map_err(io(&stage))?;
            copy(
                &self.root.join("packaging/macos/README-alpha.txt"),
                &stage.join("Read Me.txt"),
            )?;
            copy(&self.root.join("LICENSE"), &stage.join("License.txt"))?;
            if self.dmg.exists() {
                std::fs::remove_file(&self.dmg).map_err(io(&self.dmg))?;
            }
            // hdiutil now and then fails with "Resource busy" (on CI's
            // runners most): try again.
            let volume = format!("OxIDE {}", self.version);
            for attempt in 1..=3 {
                let made = output(
                    cmd("hdiutil")
                        .args(["create", "-volname", &volume, "-srcfolder"])
                        .arg(&stage)
                        .args(["-ov", "-format", "UDZO"])
                        .arg(&self.dmg),
                );
                match made {
                    Ok(_) => break,
                    Err(e) if attempt == 3 => return Err(e),
                    Err(_) => {
                        eprintln!("hdiutil failed; trying again");
                        std::thread::sleep(std::time::Duration::from_secs(10));
                    }
                }
            }
            Ok(())
        })();
        std::fs::remove_dir_all(&stage).map_err(io(&stage))?;
        result?;
        run_cmd(
            cmd("codesign")
                .args(["--force", "--timestamp", "--sign", &id])
                .arg(&self.dmg),
        )
    }

    fn notarize_dmg(&self) -> Result {
        need(&self.dmg, "dmg")?;
        self.notarize(&self.dmg)?;
        run_cmd(cmd("xcrun").args(["stapler", "staple"]).arg(&self.dmg))
    }

    /// Gatekeeper's verdicts, reported, not failing the run (an app that
    /// isn't notarized is rejected, as a release candidate's is).
    fn check(&self) -> Result {
        step("Checking with Gatekeeper");
        let _ = run_cmd(
            cmd("spctl")
                .args(["--assess", "--type", "execute", "--verbose=2"])
                .arg(&self.app),
        );
        if self.dmg.exists() {
            let _ = run_cmd(
                cmd("spctl")
                    .args([
                        "--assess",
                        "--type",
                        "open",
                        "--context",
                        "context:primary-signature",
                        "--verbose=2",
                    ])
                    .arg(&self.dmg),
            );
            let size = std::fs::metadata(&self.dmg).map_err(io(&self.dmg))?.len();
            println!("{}: {:.1} MB", self.dmg.display(), size as f64 / 1e6);
        }
        Ok(())
    }
}

/// Where `package`'s build script wrote its files (`OUT_DIR`), from cargo's
/// JSON messages: its `build-script-executed` line's `out_dir`.
fn out_dir(messages: &str, package: &str) -> Option<PathBuf> {
    let id = format!("/{package}#");
    let line = messages.lines().find(|l| {
        l.contains("\"reason\":\"build-script-executed\"")
            && l.split("\"package_id\":\"")
                .nth(1)
                .and_then(|r| r.split('"').next())
                .is_some_and(|p| p.contains(&id))
    })?;
    let rest = line.split("\"out_dir\":\"").nth(1)?;
    let (mut path, mut chars) = (String::new(), rest.chars());
    while let Some(c) = chars.next() {
        match c {
            '"' => return Some(PathBuf::from(path)),
            '\\' => path.push(chars.next()?),
            c => path.push(c),
        }
    }
    None
}

/// Writes `app` (a bundle) into a `.tar.gz` at `out`, as `<name>.app/…`:
/// symlinks kept as links, no owners or times (the same bytes for the same
/// app), executables' modes kept.
fn write_archive(app: &Path, out: &Path) -> Result {
    let tmp = out.with_extension("gz.tmp");
    let file = std::fs::File::create(&tmp).map_err(io(&tmp))?;
    let gz = flate2::write::GzEncoder::new(file, flate2::Compression::default());
    let mut tar = tar::Builder::new(gz);
    tar.mode(tar::HeaderMode::Deterministic);
    tar.follow_symlinks(false);
    tar.append_dir_all(app.file_name().unwrap(), app)
        .map_err(io(app))?;
    tar.into_inner()
        .and_then(|gz| gz.finish())
        .map_err(io(&tmp))?;
    std::fs::rename(&tmp, out).map_err(io(out))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A package's `OUT_DIR` from cargo's messages, as cargo prints them,
    /// not another package's whose name it ends with.
    #[test]
    fn out_dir_is_read_from_cargo_messages() {
        let messages = concat!(
            r#"{"reason":"compiler-artifact","package_id":"path+file:///w/crates/oxide-render#0.2.1"}"#,
            "\n",
            r#"{"reason":"build-script-executed","package_id":"path+file:///w/crates/not-oxide-render#0.2.1","out_dir":"/wrong"}"#,
            "\n",
            r#"{"reason":"build-script-executed","package_id":"path+file:///w/crates/oxide-render#0.2.1","linked_libs":[],"env":[],"out_dir":"/w/target/release/build/oxide-render/b9\"x/out"}"#,
        );
        assert_eq!(
            out_dir(messages, "oxide-render"),
            Some(PathBuf::from(
                "/w/target/release/build/oxide-render/b9\"x/out"
            ))
        );
        assert_eq!(out_dir(messages, "oxide-ui"), None);
    }

    /// A bundle with an executable, a plain file and a symlink comes back
    /// as it went in.
    #[test]
    fn an_archive_unpacks_to_the_same_bundle() {
        use std::os::unix::fs::PermissionsExt;
        let dir = temp_dir("archive-test").unwrap();
        let app = dir.join("T.app");
        let macos = app.join("Contents/MacOS");
        std::fs::create_dir_all(&macos).unwrap();
        std::fs::write(macos.join("t"), b"#!/bin/sh\n").unwrap();
        std::fs::set_permissions(macos.join("t"), std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::write(app.join("Contents/Info.plist"), b"<plist/>").unwrap();
        std::os::unix::fs::symlink("MacOS/t", app.join("Contents/link")).unwrap();
        let out = dir.join("t.tar.gz");
        write_archive(&app, &out).unwrap();
        let first = std::fs::read(&out).unwrap();
        write_archive(&app, &out).unwrap();
        assert_eq!(std::fs::read(&out).unwrap(), first, "the same bytes again");

        let back = dir.join("back");
        let mut tar = tar::Archive::new(flate2::read::GzDecoder::new(
            std::fs::File::open(&out).unwrap(),
        ));
        tar.set_preserve_permissions(true);
        tar.unpack(&back).unwrap();
        let t = back.join("T.app/Contents/MacOS/t");
        assert_eq!(std::fs::read(&t).unwrap(), b"#!/bin/sh\n");
        assert_eq!(
            std::fs::metadata(&t).unwrap().permissions().mode() & 0o777,
            0o755
        );
        assert_eq!(
            std::fs::read_link(back.join("T.app/Contents/link")).unwrap(),
            Path::new("MacOS/t")
        );
        assert_eq!(
            std::fs::read(back.join("T.app/Contents/Info.plist")).unwrap(),
            b"<plist/>"
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn every_step_leaves_out_notarizing_when_asked() {
        let kept: Vec<&str> = STEPS
            .into_iter()
            .filter(|s| !NOTARIZED_ONLY.contains(s))
            .collect();
        assert_eq!(kept, ["build", "icon", "assemble", "sign", "dmg", "check"]);
    }
}
