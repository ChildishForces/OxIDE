//! OxIDE's build and release tasks, run the same way locally and on CI
//! (D-1130): `cargo xtask <task>` (the alias is in `.cargo/config.toml`).

mod android;
mod app;
mod changelog;
mod coverage;
mod ios;
mod ios_app;
mod merge_command;
mod notices;
mod pr_title;
mod site;
mod update;
mod version;

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

/// A task's failure, said in a sentence.
pub type Result<T = ()> = std::result::Result<T, String>;

const HELP: &str = "\
OxIDE's build and release tasks (D-1130).

cargo xtask app [--build N] [--no-notarize] [STEP...]
    Build OxIDE.app and its DMG for macOS (D-375): Apple Silicon, macOS 14+,
    signed, notarized and stapled. With no STEP, every step in order; a STEP
    runs just that one (the project's OxIDE.app pipelines run them one at a
    time). The steps:
      build         build the binary for Apple Silicon, macOS 14+
      icon          compile the icon (target/app/icon)
      assemble      put dist/OxIDE.app together, with LICENSE, NOTICE, the
                    About panel's credits and THIRD-PARTY-NOTICES.txt
      sign          sign it with the Developer ID certificate
      notarize-app  notarize it and staple the ticket
      archive       dist/OxIDE-<version>-macos-aarch64.tar.gz, the update's
                    download (ADR 0024), checked by unpacking it again
      dmg           make dist/OxIDE-<version>.dmg and sign it
      notarize-dmg  notarize the DMG and staple the ticket
      check         ask Gatekeeper about both
    --build sets CFBundleVersion (default 1). --no-notarize leaves out
    notarize-app, archive and notarize-dmg when running every step.
    Environment: OXIDE_SIGN_ID (the signing identity; default the keychain's
    first Developer ID Application), OXIDE_NOTARY_PROFILE (default
    oxide-notary), OXIDE_NOTARY_KEYCHAIN (the keychain holding that profile).

cargo xtask ios-core [--platform iphoneos|iphonesimulator]... [--release]
    Build the iOS companion app's Rust core (apps/core, ADR 0026) for
    devices and the simulator (or the platforms given, as the Xcode
    project's build phase does), as apps/ios/Generated/
    OxideCompanionCore.xcframework, with its Swift bindings (UniFFI) and
    the app's THIRD-PARTY-NOTICES.txt beside it.
cargo xtask ios-app --version V [--build N] [--profile FILE] [--upload]
    Archive the iOS companion app for the App Store at version V (0.3.0;
    a pre-release, 0.3.0-rc.1, is 0.3.0's candidate) and build N (default:
    the time in seconds), signed with the App Store provisioning profile
    FILE (or OXIDE_IOS_PROFILE) and the keychain's Apple Distribution
    certificate, injected as an xcconfig (the project keeps no signing), to
    dist/OxideCompanion-V-N.ipa. --upload sends it to App Store Connect
    (TestFlight) with the API key in OXIDE_ASC_KEY (its AuthKey_ID.p8),
    OXIDE_ASC_KEY_ID and OXIDE_ASC_ISSUER_ID.

cargo xtask android-core [--abi arm64-v8a|x86_64]... [--release]
    Build the Android companion app's Rust core (apps/core, ADR 0026) for
    phones and the emulator (or the ABIs given, as the Gradle build does),
    into apps/android/Generated/, with its Kotlin bindings (UniFFI), the
    agents' logos, the colors with a meaning and the font as Android
    resources, the launcher icon and the core's third-party notices. Needs Android's NDK
    (ANDROID_NDK_HOME, or the newest under ANDROID_HOME) and the Rust
    targets aarch64-linux-android and x86_64-linux-android.

cargo xtask notices [OUT]
    Write THIRD-PARTY-NOTICES.txt (default target/THIRD-PARTY-NOTICES.txt):
    the licenses of the crates the app links, of the HTTP Client's script
    engine, and of the files bundled under crates/ (D-1102).

cargo xtask coverage report --lcov FILE [--base REV] [--out FILE] [--run-url URL]
    Write a pull request's coverage comment (D-1154) from `cargo llvm-cov`'s
    lcov file: the workspace's line and function coverage against the floor,
    and with --base, how much of the lines changed since REV (its merge base
    with HEAD) the tests run, by file. To stdout unless --out.
cargo xtask coverage comment --pr N --file FILE
    Post FILE as the pull request's coverage comment, or edit the one posted
    before (through `gh api`; GH_TOKEN, GH_REPO).
cargo xtask coverage check --lcov FILE
    Fail when the workspace's line coverage is under the floor
    (`coverage::FLOOR`).

cargo xtask pr-title TITLE
    Check that a pull request's title is a Conventional Commit's header,
    `type(scope)!: description` (D-1153); the PR Title workflow runs it.
cargo xtask merge-command run|dismiss
    The Merge Command workflow's work (D-1797945764): for a repository
    admin's `/merge` comment, approve the pull request's head (pushed before
    the comment) as github-actions[bot], wait for main's required checks
    and merge exactly that commit (squashed, or with a merge commit while
    other open pull requests share its commits); `dismiss` takes the
    workflow's approvals back. Reads REPO, PR, COMMENT_ID, COMMENT_AUTHOR,
    COMMENT_BODY and COMMENT_CREATED_AT, and GH_TOKEN for `gh api`.

cargo xtask site pack --dmg FILE --rev REV --url URL [--date YYYY-MM-DD]
                 [--channel NAME] [--out FILE]
    Pack what the website (site/, ADR 0029) shows of a release (default
    dist/website-data.tar.gz): the documentation, exported by the OxIDE in
    the disk image FILE; when each page last changed, as of the commit REV;
    and the download, its version, size and SHA-256 read from FILE and its
    address URL. macOS only.
cargo xtask site fetch [TAG]
    Put a release's website data (the newest release's, unless TAG names
    one) into site/, and make the search index and the code's colors from
    it. Needs `gh`.
cargo xtask site unpack FILE
    The same from a file `site pack` made.
cargo xtask site docs
    Put this checkout's documentation into site/ instead, to see a change
    to it on the site before it's released. Builds OxIDE.

cargo xtask changelog notes TAG [--replace] [--dry-run]
    Have a language model rewrite a release's pull requests for the people
    who use OxIDE, and put that at the top of its GitHub release. One that
    has notes keeps them unless --replace; --dry-run only prints them.
    Reads CHANGELOG_API_URL (a chat completions address), CHANGELOG_MODEL
    and CHANGELOG_API_KEY. Needs `gh`.
cargo xtask changelog fetch
    Read every release's notes into site/content/changelog.json, for the
    website; `site fetch` does it too.

cargo xtask version
    Print the workspace's version.
cargo xtask set-version VERSION
    Set the workspace's version (a release's tag: v0.3.0, 0.3.0-rc.1; a
    leading v dropped), its crates' entries in Cargo.lock too, and print it
    (D-1115).
cargo xtask commit-version VERSION --branch BRANCH [--remote REMOTE]
    Commit the version to BRANCH's newest commit on REMOTE (default origin),
    with [skip ci], and push it; the release's run does (D-1131). Works in a
    worktree of its own: the checkout it runs in is left alone. Nothing is
    committed when the branch has the version already.

cargo xtask update-key generate OUT
    Make the update feeds' signing key (ADR 0024): its private half, base64
    PKCS#8, to OUT (readable by you alone); its public half printed, for
    oxide-update's PUBLIC_KEYS.
cargo xtask feed add FEED --version V --notes FILE --platform P --url URL
                 --file FILE [--from V] [--min-os V] [--date YYYY-MM-DD]
                 [--channel stable|eap]
    Add a release's download to a channel's feed (made if missing): a full
    download, or with --from a patch from that version. The channel is the
    feed's file name (stable.json) unless given.
cargo xtask feed sign FEED [--key FILE]
    Sign a feed into FEED.sig, with the key in FILE or UPDATE_SIGNING_KEY.
cargo xtask feed verify FEED [--public-key KEY...] [--channel C]
    Check a feed's signature (against oxide-update's keys unless given) and
    print what it holds.
";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some((task, rest)) = args.split_first() else {
        eprint!("{HELP}");
        return ExitCode::from(2);
    };
    let result = match task.as_str() {
        "app" => app::run(rest),
        "notices" => notices::run(rest),
        "ios-core" => ios::run(rest),
        "ios-app" => ios_app::run(rest),
        "android-core" => android::run(rest),
        "coverage" => coverage::run(rest),
        "pr-title" => pr_title::run(rest),
        "merge-command" => merge_command::run(rest),
        "changelog" => changelog::run(rest),
        "site" => site::run(rest),
        "version" => version::print(),
        "set-version" => version::set(rest),
        "commit-version" => version::commit(rest),
        "update-key" => update::key(rest),
        "feed" => update::feed(rest),
        "help" | "--help" | "-h" => {
            print!("{HELP}");
            Ok(())
        }
        other => Err(format!("no task {other:?}: `cargo xtask help` lists them")),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            // An annotation on GitHub Actions, shown on the run's page.
            if std::env::var_os("GITHUB_ACTIONS").is_some() {
                eprintln!("::error::{e}");
            } else {
                eprintln!("error: {e}");
            }
            ExitCode::FAILURE
        }
    }
}

/// The repository's root, with no symlinks in it (as cargo reports the
/// workspace's own crates).
pub fn root() -> PathBuf {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf())
}

/// The cargo that runs us, for the tasks that run it again, without the
/// variables it set for running xtask: build scripts that track one (ring's
/// tracks `CARGO_MANIFEST_DIR`) would otherwise rebuild everything above
/// them whenever the app is built from a shell instead, and back.
pub fn cargo() -> Command {
    let mut c = Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
    for (name, _) in std::env::vars_os() {
        if name.to_str().is_some_and(set_for_xtask) {
            c.env_remove(&name);
        }
    }
    c
}

/// Whether cargo sets the variable for the package it runs (xtask), as
/// opposed to the user's own (`CARGO_HOME`, `CARGO_TARGET_DIR`…).
fn set_for_xtask(name: &str) -> bool {
    name.starts_with("CARGO_PKG_")
        || matches!(
            name,
            "CARGO_MANIFEST_DIR"
                | "CARGO_MANIFEST_PATH"
                | "CARGO_CRATE_NAME"
                | "CARGO_BIN_NAME"
                | "CARGO_PRIMARY_PACKAGE"
        )
}

/// Runs a command, its output going to ours; fails if it does.
pub fn run(cmd: &mut Command) -> Result {
    let status = cmd
        .status()
        .map_err(|e| format!("couldn't run {}: {e}", show(cmd)))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("{} failed ({status})", show(cmd)))
    }
}

/// Runs a command and returns what it printed; fails if it does.
pub fn output(cmd: &mut Command) -> Result<String> {
    let out = cmd
        .stderr(std::process::Stdio::inherit())
        .output()
        .map_err(|e| format!("couldn't run {}: {e}", show(cmd)))?;
    if !out.status.success() {
        return Err(format!("{} failed ({})", show(cmd), out.status));
    }
    String::from_utf8(out.stdout).map_err(|_| format!("{} printed non-UTF-8 text", show(cmd)))
}

/// A command as typed, for messages.
fn show(cmd: &Command) -> String {
    let mut s = cmd.get_program().to_string_lossy().into_owned();
    for a in cmd.get_args() {
        s.push(' ');
        s.push_str(&a.to_string_lossy());
    }
    s
}

/// Prints a step's heading.
pub fn step(what: &str) {
    println!("\n== {what}");
}

/// Splits `--name value` options from the rest; `flags` take no value.
/// Options may repeat.
pub struct Args {
    pub options: Vec<(String, String)>,
    pub flags: Vec<String>,
    pub positional: Vec<String>,
}

impl Args {
    pub fn parse(args: &[String], with_value: &[&str], flags: &[&str]) -> Result<Args> {
        let mut out = Args {
            options: Vec::new(),
            flags: Vec::new(),
            positional: Vec::new(),
        };
        let mut it = args.iter();
        while let Some(a) = it.next() {
            if let Some(name) = a.strip_prefix("--") {
                if with_value.contains(&name) {
                    let v = it.next().ok_or_else(|| format!("{a} needs a value"))?;
                    out.options.push((name.to_string(), v.clone()));
                } else if flags.contains(&name) {
                    out.flags.push(name.to_string());
                } else {
                    return Err(format!("unknown option {a}"));
                }
            } else {
                out.positional.push(a.clone());
            }
        }
        Ok(out)
    }

    /// The option's last value.
    pub fn get(&self, name: &str) -> Option<&str> {
        self.options
            .iter()
            .rev()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    }

    /// Every value given for the option, in order.
    pub fn all(&self, name: &str) -> Vec<&str> {
        self.options
            .iter()
            .filter(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
            .collect()
    }

    pub fn need(&self, name: &str) -> Result<&str> {
        self.get(name).ok_or_else(|| format!("--{name} is needed"))
    }

    pub fn flag(&self, name: &str) -> bool {
        self.flags.iter().any(|f| f == name)
    }
}

/// A new, empty temporary folder of ours.
pub fn temp_dir(what: &str) -> Result<PathBuf> {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!("oxide-{what}-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(&dir).map_err(|e| format!("couldn't make {}: {e}", dir.display()))?;
    Ok(dir)
}
