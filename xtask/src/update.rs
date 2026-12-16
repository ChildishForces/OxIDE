//! The update feeds (ADR 0024): the signing key, adding a release's
//! download to a channel's feed, signing it, and checking a signed one.

use crate::{Args, Result};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use oxide_update::{Artifact, Channel, Feed, Kind, Release};
use ring::rand::SystemRandom;
use ring::signature::{Ed25519KeyPair, KeyPair};
use semver::Version;
use std::path::{Path, PathBuf};

/// `update-key generate OUT`.
pub fn key(args: &[String]) -> Result {
    let [action, out] = args else {
        return Err("usage: cargo xtask update-key generate OUT".into());
    };
    if action != "generate" {
        return Err(format!("update-key {action:?}: only `generate`"));
    }
    let out = Path::new(out);
    if out.exists() {
        return Err(format!(
            "{} is there already: a key isn't overwritten",
            out.display()
        ));
    }
    let doc =
        Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).map_err(|_| "couldn't make a key")?;
    let private = BASE64.encode(doc.as_ref());
    write_private(out, &format!("{private}\n"))?;
    let public = public_key(&private)?;
    println!(
        "The private key is in {} (base64 PKCS#8). Keep it in your password manager and in the\n\
         repository's UPDATE_SIGNING_KEY secret; never commit it.\n\
         The public key, for oxide-update's PUBLIC_KEYS:\n{public}",
        out.display()
    );
    Ok(())
}

#[cfg(unix)]
fn write_private(path: &Path, text: &str) -> Result {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    f.write_all(text.as_bytes())
        .map_err(|e| format!("{}: {e}", path.display()))
}

#[cfg(not(unix))]
fn write_private(path: &Path, text: &str) -> Result {
    std::fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))
}

/// The key pair in a private key's text (base64 PKCS#8).
fn key_pair(private: &str) -> Result<Ed25519KeyPair> {
    let der = BASE64
        .decode(private.trim())
        .map_err(|_| "the signing key isn't base64")?;
    Ed25519KeyPair::from_pkcs8(&der)
        .map_err(|_| "the signing key isn't an Ed25519 PKCS#8 key".into())
}

fn public_key(private: &str) -> Result<String> {
    Ok(BASE64.encode(key_pair(private)?.public_key().as_ref()))
}

/// `feed add|sign|verify …`.
pub fn feed(args: &[String]) -> Result {
    let Some((action, rest)) = args.split_first() else {
        return Err("usage: cargo xtask feed add|sign|verify FEED …".into());
    };
    match action.as_str() {
        "add" => add(rest),
        "sign" => sign(rest),
        "verify" => verify(rest),
        other => Err(format!("feed {other:?}: add, sign or verify")),
    }
}

/// The feed's path (the one positional argument) and channel (`--channel`,
/// else its file name: `stable.json`).
fn feed_path_and_channel(a: &Args) -> Result<(PathBuf, Channel)> {
    let [path] = a.positional.as_slice() else {
        return Err("give the feed's path".into());
    };
    let path = PathBuf::from(path);
    let id = match a.get("channel") {
        Some(c) => c.to_string(),
        None => path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default(),
    };
    let channel = Channel::from_id(&id).ok_or_else(|| {
        format!("no channel {id:?}: name the feed stable.json or eap.json, or give --channel")
    })?;
    Ok((path, channel))
}

fn read(path: &Path) -> Result<Vec<u8>> {
    std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))
}

fn sig_path(feed: &Path) -> PathBuf {
    let mut s = feed.as_os_str().to_owned();
    s.push(".sig");
    PathBuf::from(s)
}

fn parse_version(v: &str) -> Result<Version> {
    Version::parse(v.trim_start_matches('v')).map_err(|e| format!("{v:?} isn't a version: {e}"))
}

fn add(args: &[String]) -> Result {
    let a = Args::parse(
        args,
        &[
            "version", "notes", "platform", "url", "file", "from", "min-os", "date", "channel",
        ],
        &[],
    )?;
    let (path, channel) = feed_path_and_channel(&a)?;
    let mut feed = if path.exists() {
        let f = Feed::parse(&read(&path)?).map_err(|e| format!("{}: {e}", path.display()))?;
        if f.channel != channel {
            return Err(format!(
                "{} is the {} feed, not {}",
                path.display(),
                f.channel.id(),
                channel.id()
            ));
        }
        f
    } else {
        Feed::new(channel)
    };
    let version = parse_version(a.need("version")?)?;
    let notes_path = Path::new(a.need("notes")?);
    let notes = std::fs::read_to_string(notes_path).map_err(|e| {
        format!(
            "{}: {e} (each release needs its notes, docs/releases/<version>.md)",
            notes_path.display()
        )
    })?;
    let file = Path::new(a.need("file")?);
    let (sha256, size) = oxide_update::sha256(
        std::fs::File::open(file).map_err(|e| format!("{}: {e}", file.display()))?,
    )
    .map_err(|e| format!("{}: {e}", file.display()))?;
    let from = a.get("from").map(parse_version).transpose()?;
    let artifact = Artifact {
        platform: a.need("platform")?.to_string(),
        kind: if from.is_some() {
            Kind::Patch
        } else {
            Kind::Full
        },
        from,
        url: a.need("url")?.to_string(),
        size,
        sha256,
        min_os: a.get("min-os").map(str::to_string),
    };
    // A release already there keeps its other downloads.
    let mut release = feed
        .releases
        .iter()
        .find(|r| r.version == version)
        .cloned()
        .unwrap_or(Release {
            version: version.clone(),
            date: String::new(),
            notes: String::new(),
            artifacts: Vec::new(),
        });
    release.notes = notes;
    release.date = match a.get("date") {
        Some(d) => d.to_string(),
        None if release.date.is_empty() => today(),
        None => release.date,
    };
    release.artifacts.retain(|x| {
        !(x.platform == artifact.platform && x.kind == artifact.kind && x.from == artifact.from)
    });
    release.artifacts.push(artifact);
    feed.add(release)?;
    std::fs::write(&path, feed.to_json()).map_err(|e| format!("{}: {e}", path.display()))?;
    println!(
        "{}: {} {} on {}, {} release(s); sign it again (cargo xtask feed sign)",
        path.display(),
        version,
        if a.get("from").is_some() {
            "patch"
        } else {
            "download"
        },
        channel.id(),
        feed.releases.len()
    );
    Ok(())
}

fn sign(args: &[String]) -> Result {
    let a = Args::parse(args, &["key", "channel"], &[])?;
    let (path, channel) = feed_path_and_channel(&a)?;
    let private = match a.get("key") {
        Some(k) => std::fs::read_to_string(k).map_err(|e| format!("{k}: {e}"))?,
        None => std::env::var("UPDATE_SIGNING_KEY")
            .map_err(|_| "give the key: --key FILE, or UPDATE_SIGNING_KEY")?,
    };
    let pair = key_pair(&private)?;
    let bytes = read(&path)?;
    // Only a feed that reads is signed.
    let feed = Feed::parse(&bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    if feed.channel != channel {
        return Err(format!(
            "{} is the {} feed, not {}",
            path.display(),
            feed.channel.id(),
            channel.id()
        ));
    }
    let sig = BASE64.encode(pair.sign(&bytes).as_ref());
    let public = BASE64.encode(pair.public_key().as_ref());
    oxide_update::verify(&bytes, &sig, &[&public], channel).map_err(|e| e.to_string())?;
    let out = sig_path(&path);
    std::fs::write(&out, format!("{sig}\n")).map_err(|e| format!("{}: {e}", out.display()))?;
    println!("{}: signed by {public}", out.display());
    if !oxide_update::PUBLIC_KEYS.contains(&public.as_str()) {
        eprintln!(
            "warning: oxide-update's PUBLIC_KEYS doesn't hold this key: the app will refuse this feed"
        );
    }
    Ok(())
}

fn verify(args: &[String]) -> Result {
    let a = Args::parse(args, &["public-key", "channel"], &[])?;
    let (path, channel) = feed_path_and_channel(&a)?;
    let given = a.all("public-key");
    let keys: Vec<&str> = if given.is_empty() {
        oxide_update::PUBLIC_KEYS.to_vec()
    } else {
        given
    };
    let sig = std::fs::read_to_string(sig_path(&path))
        .map_err(|e| format!("{}: {e}", sig_path(&path).display()))?;
    let feed = oxide_update::verify(&read(&path)?, &sig, &keys, channel)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    println!("{}: signed, the {} feed", path.display(), channel.id());
    for r in &feed.releases {
        println!("  {} ({})", r.version, r.date);
        for x in &r.artifacts {
            let what = match &x.from {
                Some(f) => format!("patch from {f}"),
                None => "full".into(),
            };
            println!(
                "    {} {what}: {:.1} MB {}",
                x.platform,
                x.size as f64 / 1e6,
                x.url
            );
        }
    }
    Ok(())
}

/// Today's date (UTC), `YYYY-MM-DD`.
pub(crate) fn today() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    date_of_day((secs / 86_400) as i64)
}

/// The civil date of a day counted from 1970-01-01 (Howard Hinnant's
/// `civil_from_days`).
fn date_of_day(days: i64) -> String {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn dates() {
        assert_eq!(date_of_day(0), "1970-01-01");
        assert_eq!(date_of_day(11_016), "2000-02-29");
        assert_eq!(date_of_day(20_796), "2026-12-09");
    }

    /// A key made, two downloads added to a feed, signed, and verified; the
    /// stable feed refuses a release candidate.
    #[test]
    fn key_feed_sign_verify() {
        let dir = crate::temp_dir("feed-test").unwrap();
        let p = |n: &str| dir.join(n).display().to_string();
        key(&s(&["generate", &p("key")])).unwrap();
        assert!(
            key(&s(&["generate", &p("key")])).is_err(),
            "not overwritten"
        );
        let private = std::fs::read_to_string(dir.join("key")).unwrap();
        let public = public_key(&private).unwrap();
        std::fs::write(dir.join("notes.md"), "# 0.3.0\n").unwrap();
        std::fs::write(dir.join("app.tar.gz"), b"abc").unwrap();
        std::fs::write(dir.join("patch"), b"ab").unwrap();
        let add_args = |extra: &[&str]| {
            let mut v = s(&[
                "add",
                &p("stable.json"),
                "--version",
                "v0.3.0",
                "--notes",
                &p("notes.md"),
                "--platform",
                "macos-aarch64",
                "--date",
                "2026-12-09",
            ]);
            v.extend(s(extra));
            v
        };
        feed(&add_args(&[
            "--url",
            "https://h/full",
            "--file",
            &p("app.tar.gz"),
            "--min-os",
            "14.0",
        ]))
        .unwrap();
        feed(&add_args(&[
            "--url",
            "https://h/patch",
            "--file",
            &p("patch"),
            "--from",
            "0.2.1",
        ]))
        .unwrap();
        // The same full download again replaces it.
        feed(&add_args(&[
            "--url",
            "https://h/full2",
            "--file",
            &p("app.tar.gz"),
        ]))
        .unwrap();
        let mut rc = add_args(&["--url", "https://h/rc", "--file", &p("app.tar.gz")]);
        rc[3] = "0.3.1-rc.1".into();
        assert!(feed(&rc).is_err());

        let json = std::fs::read(dir.join("stable.json")).unwrap();
        let f = Feed::parse(&json).unwrap();
        assert_eq!(f.releases.len(), 1);
        let r = &f.releases[0];
        assert_eq!(r.notes, "# 0.3.0\n");
        assert_eq!(r.artifacts.len(), 2);
        let patch = r.artifacts.iter().find(|a| a.kind == Kind::Patch).unwrap();
        assert_eq!(patch.from, Some(Version::new(0, 2, 1)));
        assert_eq!(patch.size, 2);
        let full = r.artifacts.iter().find(|a| a.kind == Kind::Full).unwrap();
        assert_eq!(full.url, "https://h/full2");
        assert_eq!(full.min_os, None);

        feed(&s(&["sign", &p("stable.json"), "--key", &p("key")])).unwrap();
        feed(&s(&["verify", &p("stable.json"), "--public-key", &public])).unwrap();
        // Not as the EAP feed, and not with another key.
        assert!(
            feed(&s(&[
                "verify",
                &p("stable.json"),
                "--public-key",
                &public,
                "--channel",
                "eap"
            ]))
            .is_err()
        );
        let other = BASE64.encode([7u8; 32]);
        assert!(feed(&s(&["verify", &p("stable.json"), "--public-key", &other])).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
