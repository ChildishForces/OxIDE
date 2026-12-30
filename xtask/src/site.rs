//! What the website (`site/`, ADR 0029) shows of a release: OxIDE's
//! documentation and the download. None of it is committed. A release's run
//! packs it from the disk image people download (`site pack`) and attaches
//! it to the release as [`ASSET`]; the site's build puts it in place
//! (`site fetch`).

use crate::{Args, Result, cargo, changelog, output, root, run as run_cmd, step, temp_dir, update};
use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};
use std::process::Command;

/// The archive attached to a release. No version in its name, so the newest
/// release's is always at `releases/latest/download/website-data.tar.gz`.
const ASSET: &str = "website-data.tar.gz";

/// What releases are called until OxIDE leaves alpha.
pub const CHANNEL: &str = "alpha";

/// The archive's files, and where each goes in `site/`.
const DOCS: (&str, &str) = ("docs.json", "content/docs.json");
const MODIFIED: (&str, &str) = ("modified.json", "content/modified.json");
const RELEASE: (&str, &str) = ("release.json", "content/release.json");
const SHOTS: (&str, &str) = ("screenshots", "public/screenshots/docs");

pub fn run(args: &[String]) -> Result {
    match args.split_first() {
        Some((what, rest)) => match what.as_str() {
            "pack" => pack(rest),
            "fetch" => fetch(rest),
            "unpack" => match rest {
                [file] => unpack(Path::new(file)),
                _ => Err("site unpack takes the file `site pack` made".into()),
            },
            "docs" if rest.is_empty() => docs(),
            _ => Err("site takes pack, fetch, unpack or docs: see `cargo xtask help`".into()),
        },
        None => Err("site takes pack, fetch, unpack or docs: see `cargo xtask help`".into()),
    }
}

fn io(path: &Path) -> impl Fn(std::io::Error) -> String {
    let path = path.display().to_string();
    move |e| format!("{path}: {e}")
}

/// `site pack`.
fn pack(args: &[String]) -> Result {
    let a = Args::parse(args, &["dmg", "rev", "url", "date", "channel", "out"], &[])?;
    if !a.positional.is_empty() {
        return Err(format!("site pack doesn't take {:?}", a.positional));
    }
    let dmg = PathBuf::from(a.need("dmg")?);
    let (rev, url) = (a.need("rev")?, a.need("url")?);
    let out = a
        .get("out")
        .map(PathBuf::from)
        .unwrap_or_else(|| root().join("dist").join(ASSET));

    let dir = temp_dir("site")?;
    let mount = Mount::new(&dmg, dir.join("dmg"))?;
    let app = mount.app()?;
    let data = dir.join("data");
    std::fs::create_dir_all(&data).map_err(io(&data))?;

    step("Exporting the documentation from the release's app");
    export(&app.join("Contents/MacOS/oxide"), &data)?;
    write_json(&data.join(MODIFIED.0), &modified(rev)?)?;

    step("Reading the download");
    let release = release(&dmg, &app, url, &a)?;
    println!("{release:#}");
    write_json(&data.join(RELEASE.0), &release)?;

    if let Some(parent) = out.parent() {
        std::fs::create_dir_all(parent).map_err(io(parent))?;
    }
    write_archive(&data, &out)?;
    drop(mount);
    std::fs::remove_dir_all(&dir).map_err(io(&dir))?;
    println!("wrote {}", out.display());
    Ok(())
}

/// A disk image mounted read-only, until dropped.
struct Mount(PathBuf);

impl Mount {
    fn new(dmg: &Path, at: PathBuf) -> Result<Mount> {
        std::fs::create_dir_all(&at).map_err(io(&at))?;
        run_cmd(
            Command::new("hdiutil")
                .args(["attach", "-quiet", "-readonly", "-nobrowse", "-noautoopen"])
                .arg("-mountpoint")
                .arg(&at)
                .arg(dmg),
        )?;
        Ok(Mount(at))
    }

    fn app(&self) -> Result<PathBuf> {
        let app = self.0.join("OxIDE.app");
        app.is_dir()
            .then_some(app)
            .ok_or_else(|| "the disk image has no OxIDE.app".into())
    }
}

impl Drop for Mount {
    fn drop(&mut self) {
        let _ = Command::new("hdiutil")
            .args(["detach", "-quiet"])
            .arg(&self.0)
            .status();
    }
}

/// The pages and their pictures, as a fresh install shows them (D-1044).
fn export(oxide: &Path, to: &Path) -> Result {
    run_cmd(
        Command::new(oxide)
            .args(["docs", "export"])
            .arg(to.join(DOCS.0))
            .arg(to.join(SHOTS.0)),
    )
}

/// The download as the site shows it, read from the file itself so the page
/// can't disagree with what people get.
fn release(dmg: &Path, app: &Path, url: &str, a: &Args) -> Result<Value> {
    let plist = |key: &str| {
        output(
            Command::new("plutil")
                .args(["-extract", key, "raw"])
                .arg(app.join("Contents/Info.plist")),
        )
        .map(|s| s.trim().to_string())
    };
    let archs = output(
        Command::new("lipo")
            .arg("-archs")
            .arg(app.join("Contents/MacOS/oxide")),
    )?;
    let file = dmg
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or("the disk image's name isn't text")?;
    if !url.ends_with(&format!("/{file}")) {
        return Err(format!("{url} isn't {file}'s address"));
    }
    // Signed, notarized and stapled: what Gatekeeper opens without asking.
    let passes = |cmd: &mut Command| cmd.output().is_ok_and(|o| o.status.success());
    let notarized = passes(Command::new("xcrun").args(["stapler", "validate"]).arg(dmg))
        && passes(
            Command::new("spctl")
                .args(["--assess", "--type", "execute"])
                .arg(app),
        );
    let (sha256, size) =
        oxide_update::sha256(std::fs::File::open(dmg).map_err(io(dmg))?).map_err(io(dmg))?;
    Ok(json!({
        "version": plist("CFBundleShortVersionString")?,
        "date": a.get("date").map_or_else(update::today, str::to_string),
        "file": file,
        "url": url,
        "size": size,
        "sha256": sha256,
        "minimum_macos": plist("LSMinimumSystemVersion")?,
        "architecture": architecture(archs.trim()),
        "channel": a.get("channel").unwrap_or(CHANNEL),
        "notarized": notarized,
    }))
}

/// `lipo -archs`' answer, in words.
fn architecture(archs: &str) -> String {
    let (arm, intel) = (archs.contains("arm64"), archs.contains("x86_64"));
    match (arm, intel) {
        (true, true) => "Apple Silicon and Intel".into(),
        (true, false) => "Apple Silicon".into(),
        (false, true) => "Intel".into(),
        (false, false) => archs.into(),
    }
}

/// Each page's id and the day of the last commit, up to `rev`, that touched
/// its source. Pages OxIDE generates have none: the site gives them
/// `_exported`, the day of `rev`.
fn modified(rev: &str) -> Result<Value> {
    let git = |args: &[&str]| output(Command::new("git").arg("-C").arg(root()).args(args));
    // In a shallow clone, every file would seem to have changed in the
    // oldest commit it has.
    if git(&["rev-parse", "--is-shallow-repository"])?.trim() == "true" {
        return Err("the pages' dates need the whole history: git fetch --unshallow".into());
    }
    let day = |path: &str| -> Result<String> {
        let mut args = vec!["log", "-1", "--format=%cs", rev];
        if !path.is_empty() {
            args.extend(["--", path]);
        }
        Ok(git(&args)?.trim().to_string())
    };
    let mut out = Map::new();
    out.insert("_exported".into(), day("")?.into());
    let files = git(&["ls-tree", "-r", "--name-only", rev, "crates"])?;
    for file in files.lines().filter(|f| is_page(f)) {
        if let Some(id) = page_id(&git(&["show", &format!("{rev}:{file}")])?) {
            out.insert(id, day(file)?.into());
        }
    }
    // The plugin guide's pages, made from files elsewhere.
    out.insert("plugins".into(), day("docs/plugins.md")?.into());
    out.insert(
        "plugin-interface".into(),
        day("wit/oxide-plugin.wit")?.into(),
    );
    Ok(Value::Object(out))
}

/// Whether a file is a page's source: `crates/*/src/docs/pages/*.md` or
/// `crates/*/docs/*.md`.
fn is_page(path: &str) -> bool {
    let parts: Vec<&str> = path.split('/').collect();
    path.ends_with(".md")
        && matches!(
            parts[..],
            ["crates", _, "docs", _] | ["crates", _, "src", "docs", "pages", _]
        )
}

/// A page's `id:`, from its front matter.
fn page_id(text: &str) -> Option<String> {
    let front = text.strip_prefix("---\n")?;
    front
        .lines()
        .take_while(|l| *l != "---")
        .find_map(|l| l.strip_prefix("id:"))
        .map(|id| id.trim().to_string())
}

fn write_json(path: &Path, value: &Value) -> Result {
    std::fs::write(path, format!("{value:#}\n")).map_err(io(path))
}

/// Writes the files of `data` into a `.tar.gz`, with no owners or times.
fn write_archive(data: &Path, out: &Path) -> Result {
    let file = std::fs::File::create(out).map_err(io(out))?;
    let gz = flate2::write::GzEncoder::new(file, flate2::Compression::default());
    let mut tar = tar::Builder::new(gz);
    tar.mode(tar::HeaderMode::Deterministic);
    for (name, _) in [DOCS, MODIFIED, RELEASE] {
        tar.append_path_with_name(data.join(name), name)
            .map_err(io(&data.join(name)))?;
    }
    tar.append_dir_all(SHOTS.0, data.join(SHOTS.0))
        .map_err(io(&data.join(SHOTS.0)))?;
    tar.into_inner()
        .and_then(|gz| gz.finish())
        .map_err(io(out))?;
    Ok(())
}

/// `site fetch [TAG]`.
fn fetch(args: &[String]) -> Result {
    let tag = match args {
        [] => None,
        [tag] => Some(tag),
        _ => return Err("site fetch takes one release's tag, or none for the newest".into()),
    };
    let dir = temp_dir("site-data")?;
    let mut gh = Command::new("gh");
    gh.current_dir(root()).args(["release", "download"]);
    gh.args(tag).args(["--pattern", ASSET, "--dir"]).arg(&dir);
    run_cmd(&mut gh).map_err(|e| {
        format!("{e}. If the release has no {ASSET}, the Website Data workflow makes it")
    })?;
    step("Reading the releases' notes");
    changelog::fetch()?;
    unpack(&dir.join(ASSET))?;
    std::fs::remove_dir_all(&dir).map_err(io(&dir))
}

/// `site unpack FILE`: the archive's files into `site/`, once they're all
/// there.
fn unpack(file: &Path) -> Result {
    let dir = temp_dir("site-unpack")?;
    let archive = std::fs::File::open(file).map_err(io(file))?;
    tar::Archive::new(flate2::read::GzDecoder::new(archive))
        .unpack(&dir)
        .map_err(io(file))?;
    install(
        &dir,
        &root().join("site"),
        &[DOCS, MODIFIED, RELEASE, SHOTS],
    )?;
    std::fs::remove_dir_all(&dir).map_err(io(&dir))?;
    // The site needs the file; `changelog fetch` fills it.
    let changelog = root().join("site/content/changelog.json");
    if !changelog.exists() {
        std::fs::write(&changelog, "[]\n").map_err(io(&changelog))?;
    }
    derive()
}

/// `site docs`: this checkout's documentation. The download stays the one
/// fetched, which the site needs too.
fn docs() -> Result {
    let release = root().join("site").join(RELEASE.1);
    if !release.is_file() {
        return Err("get a release's data first, for the download: cargo xtask site fetch".into());
    }
    step("Building OxIDE");
    run_cmd(
        cargo()
            .current_dir(root())
            .args(["build", "--release", "-p", "oxide-app"]),
    )?;
    let target =
        std::env::var_os("CARGO_TARGET_DIR").map_or_else(|| root().join("target"), PathBuf::from);
    let dir = temp_dir("site-docs")?;
    step("Exporting the documentation");
    export(&target.join("release/oxide"), &dir)?;
    write_json(&dir.join(MODIFIED.0), &modified("HEAD")?)?;
    install(&dir, &root().join("site"), &[DOCS, MODIFIED, SHOTS])?;
    std::fs::remove_dir_all(&dir).map_err(io(&dir))?;
    derive()
}

/// Copies `files` from `from` to their places in `site`, replacing what's
/// there; nothing is touched unless all of them are in `from`.
fn install(from: &Path, site: &Path, files: &[(&str, &str)]) -> Result {
    if let Some((missing, _)) = files.iter().find(|(name, _)| !from.join(name).exists()) {
        return Err(format!("the website's data has no {missing}"));
    }
    for (name, place) in files {
        let (src, dst) = (from.join(name), site.join(place));
        if dst.is_dir() {
            std::fs::remove_dir_all(&dst).map_err(io(&dst))?;
        }
        copy(&src, &dst)?;
    }
    Ok(())
}

fn copy(src: &Path, dst: &Path) -> Result {
    if src.is_dir() {
        std::fs::create_dir_all(dst).map_err(io(dst))?;
        for entry in std::fs::read_dir(src).map_err(io(src))? {
            let entry = entry.map_err(io(src))?;
            copy(&entry.path(), &dst.join(entry.file_name()))?;
        }
        return Ok(());
    }
    if let Some(parent) = dst.parent() {
        std::fs::create_dir_all(parent).map_err(io(parent))?;
    }
    std::fs::copy(src, dst).map(drop).map_err(io(src))
}

/// The files the site makes from the documentation: the search index and
/// the code's colors.
fn derive() -> Result {
    step("Making the search index and the code's colors");
    let site = root().join("site");
    for (bin, place) in [
        ("search-index", "public/search-index.json"),
        ("code-css", "src/styles/code.css"),
    ] {
        // The site's own toolchain (its rust-toolchain.toml), not xtask's.
        let text = output(
            Command::new("cargo")
                .current_dir(&site)
                .env_remove("RUSTUP_TOOLCHAIN")
                .args([
                    "run",
                    "--quiet",
                    "--locked",
                    "-p",
                    "oxide-site-content",
                    "--bin",
                    bin,
                ]),
        )?;
        let path = site.join(place);
        std::fs::write(&path, text).map_err(io(&path))?;
    }
    println!("site/ has its content");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_and_their_ids() {
        assert!(is_page("crates/oxide-workbench/src/docs/pages/git.md"));
        assert!(is_page("crates/oxide-lang-rust/docs/rust.md"));
        assert!(!is_page("crates/oxide-lang-rust/docs/images/a.png"));
        assert!(!is_page("crates/oxide-lang-rust/icons/README.md"));
        assert_eq!(
            page_id("---\nid: git\ntitle: Git\n---\nid: no\n").as_deref(),
            Some("git")
        );
        assert_eq!(page_id("---\ntitle: Git\n---\nid: no\n"), None);
        assert_eq!(page_id("# A README\n"), None);
    }

    #[test]
    fn architectures_in_words() {
        assert_eq!(architecture("arm64"), "Apple Silicon");
        assert_eq!(architecture("x86_64 arm64"), "Apple Silicon and Intel");
    }

    #[test]
    fn an_archive_goes_into_the_site_whole_or_not_at_all() {
        let dir = temp_dir("site-test").unwrap();
        let (data, back, site) = (dir.join("data"), dir.join("back"), dir.join("site"));
        std::fs::create_dir_all(data.join("screenshots")).unwrap();
        for f in [
            "docs.json",
            "modified.json",
            "release.json",
            "screenshots/a.png",
        ] {
            std::fs::write(data.join(f), f).unwrap();
        }
        let file = dir.join(ASSET);
        write_archive(&data, &file).unwrap();
        tar::Archive::new(flate2::read::GzDecoder::new(
            std::fs::File::open(&file).unwrap(),
        ))
        .unpack(&back)
        .unwrap();

        // A picture the last release had and this one doesn't goes.
        let shots = site.join("public/screenshots/docs");
        std::fs::create_dir_all(&shots).unwrap();
        std::fs::write(shots.join("old.png"), "").unwrap();
        let all = [DOCS, MODIFIED, RELEASE, SHOTS];
        install(&back, &site, &all).unwrap();
        assert!(!shots.join("old.png").exists());
        assert!(shots.join("a.png").exists());
        assert_eq!(
            std::fs::read_to_string(site.join("content/release.json")).unwrap(),
            "release.json"
        );

        std::fs::remove_file(back.join("release.json")).unwrap();
        std::fs::write(back.join("docs.json"), "new").unwrap();
        assert!(install(&back, &site, &all).is_err());
        assert_eq!(
            std::fs::read_to_string(site.join("content/docs.json")).unwrap(),
            "docs.json"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
