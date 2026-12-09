//! OxIDE's updates (ADR 0024): the feed each channel publishes, its
//! signature, and which release to offer.
//!
//! - A channel's feed is `<host>/updates/<channel>.json`, with its Ed25519
//!   signature beside it (`<channel>.json.sig`, the 64 bytes in base64).
//!   [`verify`] checks the signature against the keys the app holds
//!   ([`PUBLIC_KEYS`]) before anything in the feed is read, then that the
//!   feed is the channel's.
//! - Each release lists an artifact per platform: the whole app (`full`),
//!   or a patch from an earlier version (`patch`). Each artifact's SHA-256
//!   and size are in the signed feed, so the signature covers the
//!   downloads too ([`Artifact::check_file`]).
//! - [`Feed::update`] picks what to offer: the newest release newer than
//!   the running app with a full download for its platform, unless the user
//!   ignored it. A downgrade is never offered, and Stable never offers a
//!   prerelease.
//!
//! Publishing (the archive, adding a release, signing) is the repository's xtask's
//! work, through the same types.

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use ring::signature::{ED25519, UnparsedPublicKey};
use semver::Version;
use serde::{Deserialize, Serialize};
use std::io::Read;
use std::path::Path;

/// The public keys whose signatures the app accepts, base64 (32 bytes
/// each). A new key is added beside the old one for a release or more
/// before the feeds are signed with it, then the old one is dropped (key
/// rotation, ADR 0024).
///
/// Empty until the signing key is made (xtask's `update-key generate`):
/// with no key, every feed is refused.
pub const PUBLIC_KEYS: &[&str] = &[];

/// How many releases a feed keeps, newest first.
pub const MAX_RELEASES: usize = 20;

/// An update channel (ADR 0024 §C).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Channel {
    /// Published releases.
    Stable,
    /// The Early Access Program: release candidates, and every stable
    /// release too, so it never falls behind Stable.
    Eap,
}

impl Channel {
    pub const ALL: [Channel; 2] = [Channel::Stable, Channel::Eap];

    /// Its id, as in its feed's file name and in settings.
    pub fn id(self) -> &'static str {
        match self {
            Channel::Stable => "stable",
            Channel::Eap => "eap",
        }
    }

    pub fn from_id(id: &str) -> Option<Channel> {
        Channel::ALL.into_iter().find(|c| c.id() == id)
    }

    /// The feed's file name: `stable.json`.
    pub fn feed_file(self) -> String {
        format!("{}.json", self.id())
    }

    /// Whether a release of this version belongs on this channel.
    pub fn takes(self, version: &Version) -> bool {
        match self {
            Channel::Stable => version.pre.is_empty(),
            Channel::Eap => true,
        }
    }
}

/// A channel's feed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Feed {
    pub channel: Channel,
    /// Newest first.
    pub releases: Vec<Release>,
}

/// A release in a feed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Release {
    pub version: Version,
    /// When it was published, `YYYY-MM-DD`.
    pub date: String,
    /// The release notes, Markdown (What's New).
    pub notes: String,
    pub artifacts: Vec<Artifact>,
}

/// What an artifact holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// The whole app.
    Full,
    /// The changes from an earlier version ([`Artifact::from`]).
    Patch,
}

/// A download of a release, for one platform.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Artifact {
    /// `macos-aarch64`, `windows-x86_64`, `linux-x86_64` ([`platform`]).
    pub platform: String,
    pub kind: Kind,
    /// The version a patch applies to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<Version>,
    pub url: String,
    /// In bytes.
    pub size: u64,
    /// Lowercase hex.
    pub sha256: String,
    /// The oldest version of the OS it runs on (`14.0` for macOS).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_os: Option<String>,
}

/// What [`Feed::update`] offers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Update<'a> {
    pub release: &'a Release,
    /// The whole app.
    pub full: &'a Artifact,
    /// A patch from the running version, when the feed has one.
    pub patch: Option<&'a Artifact>,
}

/// Why a feed was refused.
#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    /// The app holds no key yet ([`PUBLIC_KEYS`] is empty).
    NoKeys,
    /// The signature isn't base64 of 64 bytes.
    BadSignature,
    /// No key the app holds signed this feed.
    NotSigned,
    /// Signed, but not a feed this app can read.
    Format(String),
    /// Another channel's feed, served in this one's place.
    WrongChannel { expected: Channel, found: Channel },
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::NoKeys => write!(f, "this build of OxIDE has no update key"),
            Error::BadSignature => write!(f, "the update feed's signature is malformed"),
            Error::NotSigned => write!(f, "the update feed isn't signed by OxIDE"),
            Error::Format(e) => write!(f, "the update feed can't be read: {e}"),
            Error::WrongChannel { expected, found } => write!(
                f,
                "the {} feed was served for the {} channel",
                found.id(),
                expected.id()
            ),
        }
    }
}

impl std::error::Error for Error {}

/// The platform this build runs on, as artifacts name it.
pub fn platform() -> &'static str {
    if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        "macos-aarch64"
    } else if cfg!(target_os = "macos") {
        "macos-x86_64"
    } else if cfg!(all(target_os = "windows", target_arch = "aarch64")) {
        "windows-aarch64"
    } else if cfg!(target_os = "windows") {
        "windows-x86_64"
    } else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
        "linux-aarch64"
    } else {
        "linux-x86_64"
    }
}

/// Checks a feed's signature (`sig`, the `.sig` file's text) against
/// `keys` (base64 public keys; the app passes [`PUBLIC_KEYS`]), then reads
/// it and checks that it's `channel`'s.
pub fn verify(feed: &[u8], sig: &str, keys: &[&str], channel: Channel) -> Result<Feed, Error> {
    if keys.is_empty() {
        return Err(Error::NoKeys);
    }
    let sig = BASE64
        .decode(sig.trim())
        .ok()
        .filter(|s| s.len() == 64)
        .ok_or(Error::BadSignature)?;
    let signed = keys.iter().any(|k| {
        BASE64.decode(k.trim()).is_ok_and(|k| {
            UnparsedPublicKey::new(&ED25519, k)
                .verify(feed, &sig)
                .is_ok()
        })
    });
    if !signed {
        return Err(Error::NotSigned);
    }
    let parsed = Feed::parse(feed).map_err(Error::Format)?;
    if parsed.channel != channel {
        return Err(Error::WrongChannel {
            expected: channel,
            found: parsed.channel,
        });
    }
    Ok(parsed)
}

/// Lowercase hex SHA-256 of what `r` reads, and its size.
pub fn sha256(mut r: impl Read) -> std::io::Result<(String, u64)> {
    let mut ctx = ring::digest::Context::new(&ring::digest::SHA256);
    let mut buf = vec![0u8; 1 << 16];
    let mut size = 0u64;
    loop {
        let n = r.read(&mut buf)?;
        if n == 0 {
            break;
        }
        ctx.update(&buf[..n]);
        size += n as u64;
    }
    let hex = ctx
        .finish()
        .as_ref()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    Ok((hex, size))
}

impl Feed {
    /// An empty feed.
    pub fn new(channel: Channel) -> Feed {
        Feed {
            channel,
            releases: Vec::new(),
        }
    }

    /// Reads a feed's JSON (unchecked: [`verify`] is how the app reads one).
    pub fn parse(json: &[u8]) -> Result<Feed, String> {
        serde_json::from_slice(json).map_err(|e| e.to_string())
    }

    /// The feed as published: pretty JSON with a final newline.
    pub fn to_json(&self) -> String {
        let mut s = serde_json::to_string_pretty(self).expect("a feed serializes");
        s.push('\n');
        s
    }

    /// Adds a release (replacing one of the same version), keeping the
    /// newest first and at most [`MAX_RELEASES`]. A prerelease is refused
    /// on Stable.
    pub fn add(&mut self, release: Release) -> Result<(), String> {
        if !self.channel.takes(&release.version) {
            return Err(format!(
                "{} is a prerelease: it goes on EAP, not {}",
                release.version,
                self.channel.id()
            ));
        }
        self.releases.retain(|r| r.version != release.version);
        self.releases.push(release);
        self.releases.sort_by(|a, b| b.version.cmp(&a.version));
        self.releases.truncate(MAX_RELEASES);
        Ok(())
    }

    /// What to offer an app at `current` on `platform`: the newest release
    /// newer than it (and than `ignored`, the release the user chose to
    /// ignore) with a full download for the platform, and its patch from
    /// `current` if there is one.
    pub fn update(
        &self,
        current: &Version,
        platform: &str,
        ignored: Option<&Version>,
    ) -> Option<Update<'_>> {
        self.releases
            .iter()
            .filter(|r| &r.version > current)
            .filter(|r| ignored.is_none_or(|i| &r.version > i))
            .filter(|r| self.channel.takes(&r.version))
            .filter_map(|r| {
                let mine = r.artifacts.iter().filter(|a| a.platform == platform);
                let full = mine.clone().find(|a| a.kind == Kind::Full)?;
                let patch = mine
                    .clone()
                    .find(|a| a.kind == Kind::Patch && a.from.as_ref() == Some(current));
                Some(Update {
                    release: r,
                    full,
                    patch,
                })
            })
            .max_by(|a, b| a.release.version.cmp(&b.release.version))
    }
}

impl Artifact {
    /// Whether the file at `path` is this artifact: its size and SHA-256.
    pub fn check_file(&self, path: &Path) -> std::io::Result<bool> {
        let (hash, size) = sha256(std::fs::File::open(path)?)?;
        Ok(size == self.size && hash.eq_ignore_ascii_case(&self.sha256))
    }
}

#[cfg(test)]
mod tests;
