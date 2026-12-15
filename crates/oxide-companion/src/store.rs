//! What the Mac keeps: its channel key in the system's store (D-887) and
//! the paired devices in the data folder, sealed by a key derived from the
//! channel key, so a device list edited outside OxIDE (adding a key of
//! someone else's) is refused rather than trusted.

use std::fmt;
use std::io::Write;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use base64::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use oxide_companion_proto::msg::Scopes;
use ring::{hkdf, hmac};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::platform;

/// The devices' file in the data folder.
pub const DEVICES_FILE: &str = "companion-devices.json";
/// Addresses remembered per device, for "connected from a new address".
pub const MAX_ADDRESSES: usize = 16;

/// A paired device, by its channel key's fingerprint (the pin).
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct DeviceId(pub [u8; 32]);

impl DeviceId {
    /// The first eight hex digits, for logs and the devices page.
    pub fn short(&self) -> String {
        self.to_string()[..8].to_string()
    }
}

impl fmt::Display for DeviceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|b| write!(f, "{b:02x}"))
    }
}

impl fmt::Debug for DeviceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "DeviceId({})", self.short())
    }
}

impl Serialize for DeviceId {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.to_string())
    }
}

impl<'de> Deserialize<'de> for DeviceId {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let text = String::deserialize(d)?;
        let bad = || serde::de::Error::custom("a device id is 64 hex digits");
        if text.len() != 64 || !text.is_ascii() {
            return Err(bad());
        }
        let mut out = [0u8; 32];
        for (i, b) in out.iter_mut().enumerate() {
            *b = u8::from_str_radix(&text[2 * i..2 * i + 2], 16).map_err(|_| bad())?;
        }
        Ok(DeviceId(out))
    }
}

/// Which projects a device sees, by the workbench's project ids.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectScope {
    #[default]
    All,
    Only(Vec<String>),
}

impl ProjectScope {
    pub fn allows(&self, project: &str) -> bool {
        match self {
            ProjectScope::All => true,
            ProjectScope::Only(ids) => ids.iter().any(|p| p == project),
        }
    }
}

/// A revoked device's notice, as the devices page says it (ADR 0026,
/// D-1797200935). None says the phone was wiped: an acknowledgment proves
/// the app got the notice, not what it erased.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum RevocationState {
    /// Revoked; the phone hasn't connected since.
    Pending,
    /// The notice went out on a revoked connection (seconds since the
    /// epoch); no acknowledgment came. A resting state, not an error.
    Sent { at: u64 },
    /// The phone acknowledged the notice.
    Received { at: u64 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Revocation {
    /// When it was revoked, in seconds since the epoch.
    pub revoked: u64,
    pub state: RevocationState,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Device {
    /// Its channel key's fingerprint: what it's pinned by.
    pub id: DeviceId,
    pub name: String,
    /// The act key (a P-256 `SubjectPublicKeyInfo`) its acts are signed
    /// with, behind the owner's biometrics.
    #[serde(with = "b64")]
    pub act_key: Vec<u8>,
    pub scopes: Scopes,
    pub projects: ProjectScope,
    /// When it was paired, in seconds since the epoch.
    pub paired: u64,
    #[serde(default)]
    pub last_seen: Option<u64>,
    /// The addresses it has connected from, most recent last.
    #[serde(default)]
    pub addresses: Vec<IpAddr>,
    /// Set once revoked; the key is kept until the device is forgotten,
    /// so a phone that connects late is still told.
    #[serde(default)]
    pub revocation: Option<Revocation>,
}

impl Device {
    pub fn is_revoked(&self) -> bool {
        self.revocation.is_some()
    }
}

mod b64 {
    use super::*;

    pub fn serialize<S: Serializer>(v: &[u8], s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&B64.encode(v))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<u8>, D::Error> {
        B64.decode(String::deserialize(d)?)
            .map_err(serde::de::Error::custom)
    }
}

/// Where the Mac's channel key (PKCS#8) is kept. Never a file.
pub trait MacKeyStore: Send + Sync {
    fn load(&self) -> Result<Option<Vec<u8>>, String>;
    fn save(&self, pkcs8: &[u8]) -> Result<(), String>;
}

/// The system's store: the macOS Keychain, Windows' Credential Manager,
/// the Secret Service on Linux (`keyring`, D-887).
pub struct KeychainKey {
    service: String,
    account: String,
}

impl KeychainKey {
    pub const SERVICE: &'static str = "OxIDE Mobile Companion";
    pub const ACCOUNT: &'static str = "mac-channel-key";

    pub fn new() -> Self {
        Self {
            service: Self::SERVICE.into(),
            account: Self::ACCOUNT.into(),
        }
    }

    fn entry(&self) -> Result<keyring::Entry, String> {
        keyring::Entry::new(&self.service, &self.account).map_err(|e| e.to_string())
    }
}

impl Default for KeychainKey {
    fn default() -> Self {
        Self::new()
    }
}

impl MacKeyStore for KeychainKey {
    fn load(&self) -> Result<Option<Vec<u8>>, String> {
        match self.entry()?.get_secret() {
            Ok(k) => Ok(Some(k)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(e.to_string()),
        }
    }

    fn save(&self, pkcs8: &[u8]) -> Result<(), String> {
        self.entry()?.set_secret(pkcs8).map_err(|e| e.to_string())
    }
}

/// A key kept in memory: for tests and tools, never the app.
#[derive(Default)]
pub struct MemoryKey(Mutex<Option<Vec<u8>>>);

impl MemoryKey {
    pub fn new() -> Self {
        Self::default()
    }
}

impl MacKeyStore for MemoryKey {
    fn load(&self) -> Result<Option<Vec<u8>>, String> {
        Ok(self.0.lock().unwrap().clone())
    }

    fn save(&self, pkcs8: &[u8]) -> Result<(), String> {
        *self.0.lock().unwrap() = Some(pkcs8.to_vec());
        Ok(())
    }
}

/// Why the devices' file wasn't read.
#[derive(Debug, PartialEq, Eq)]
pub enum LoadError {
    /// Its seal doesn't match: changed outside OxIDE, or sealed by another
    /// channel key (the Keychain's was lost or replaced).
    Unsealed,
    /// Not a devices' file.
    Corrupt(String),
    Io(String),
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LoadError::Unsealed => f.write_str(
                "the paired devices were changed outside OxIDE or by another key; pair them again",
            ),
            LoadError::Corrupt(e) => {
                write!(f, "the paired devices can't be read ({e}); pair them again")
            }
            LoadError::Io(e) => write!(f, "the paired devices can't be read: {e}"),
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct DevicesFile {
    version: u32,
    devices: Vec<Device>,
}

/// The devices' file: `<base64 HMAC-SHA256>\n<JSON>`, the HMAC keyed by
/// HKDF of the channel key, written owner-only through a temporary file.
pub(crate) struct DeviceFile {
    path: PathBuf,
    seal: hmac::Key,
}

struct HmacLen;

impl hkdf::KeyType for HmacLen {
    fn len(&self) -> usize {
        32
    }
}

impl DeviceFile {
    pub(crate) fn new(dir: &Path, channel_pkcs8: &[u8]) -> Self {
        let salt = hkdf::Salt::new(hkdf::HKDF_SHA256, b"oxide-companion devices v1");
        let prk = salt.extract(channel_pkcs8);
        let mut key = [0u8; 32];
        prk.expand(&[b"seal"], HmacLen)
            .and_then(|okm| okm.fill(&mut key))
            .expect("HKDF of 32 bytes");
        Self {
            path: dir.join(DEVICES_FILE),
            seal: hmac::Key::new(hmac::HMAC_SHA256, &key),
        }
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    pub(crate) fn load(&self) -> Result<Vec<Device>, LoadError> {
        let bytes = match std::fs::read(&self.path) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(LoadError::Io(e.to_string())),
        };
        let Some(split) = bytes.iter().position(|&b| b == b'\n') else {
            return Err(LoadError::Corrupt("no seal".into()));
        };
        let tag = B64
            .decode(&bytes[..split])
            .map_err(|_| LoadError::Corrupt("a bad seal".into()))?;
        let body = &bytes[split + 1..];
        hmac::verify(&self.seal, body, &tag).map_err(|_| LoadError::Unsealed)?;
        let file: DevicesFile =
            serde_json::from_slice(body).map_err(|e| LoadError::Corrupt(e.to_string()))?;
        if file.version != 1 {
            return Err(LoadError::Corrupt(format!("version {}", file.version)));
        }
        Ok(file.devices)
    }

    pub(crate) fn save(&self, devices: &[Device]) -> Result<(), String> {
        let body = serde_json::to_vec_pretty(&DevicesFile {
            version: 1,
            devices: devices.to_vec(),
        })
        .map_err(|e| e.to_string())?;
        let tag = hmac::sign(&self.seal, &body);
        let mut out = B64.encode(tag.as_ref()).into_bytes();
        out.push(b'\n');
        out.extend_from_slice(&body);
        let tmp = self.path.with_extension("json.tmp");
        let write = || -> std::io::Result<()> {
            let mut f = platform::private_file(&tmp, false)?;
            f.write_all(&out)?;
            f.sync_all()?;
            std::fs::rename(&tmp, &self.path)
        };
        write().map_err(|e| e.to_string())
    }

    /// Moves an unreadable file aside (`.rejected`), so it's neither
    /// trusted nor lost.
    pub(crate) fn set_aside(&self) {
        let _ = std::fs::rename(&self.path, self.path.with_extension("json.rejected"));
    }
}
