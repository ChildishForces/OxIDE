//! The mobile companion app's shared core (ADR 0026, milestone 5): what
//! the phone does on the network, in Rust, on `oxide-companion-proto`, so
//! the protocol, the TLS channel, the pairing proof and the signed acts
//! are the same code the Mac runs. The apps (SwiftUI in `apps/ios`, Jetpack
//! Compose in `apps/android`) call it through UniFFI and keep only the UI,
//! the keys and the storage.
//!
//! - [`Pairing`]: an invite from the Mac's QR code, the pairing exchange
//!   and the six-digit code to compare.
//! - [`Connection`]: a paired device's connection: the session list,
//!   transcripts, nonces and signed acts, pings, and a revocation's notice
//!   (D-1797200935), heard through a [`ConnectionListener`] on threads of
//!   its own.
//! - [`EnclaveKey`]: the phone's keys, implemented in Swift by the Secure
//!   Enclave. Private keys never enter Rust: it asks for signatures.
//! - [`VideoCacheIndex`]: which chunks of messages' videos the app keeps
//!   on disk, under a cap (D-1797941083).
//!
//! Everything the Mac sends is decoded and checked by the protocol crate
//! before the app sees it, and every text in it stays untrusted (T7).
//! Platform crate rules hold here too: no agent or tool is named (D-070).

// UniFFI's generated scaffolding is `extern "C"` code; nothing in this
// crate's own code is `unsafe`.
#![forbid(unsafe_code)]

pub mod fold;
mod net;
mod pairing;
mod session;
pub mod types;
mod video_cache;

#[cfg(test)]
mod tests;

use std::sync::Arc;

use oxide_companion_proto::msg::{self as pm, Validate};
use oxide_companion_proto::tls::{self, P256Key};

pub use pairing::{Pairing, PairingListener};
pub use session::{Connection, ConnectionListener};
pub use types::*;
pub use video_cache::{
    CachedVideo, VideoCacheIndex, VideoCachePlan, video_cache_cap, video_cache_chunk,
};

uniffi::setup_scaffolding!();

/// What went wrong, in words the app can show.
#[derive(Debug, Clone, PartialEq, uniffi::Error)]
pub enum CompanionError {
    /// Not an OxIDE pairing code, or one for another version.
    BadInvite { message: String },
    /// The pairing code has expired: pair again from the Mac.
    Expired,
    /// None of the Mac's addresses answered.
    Unreachable { message: String },
    /// Something answered, but not the Mac this phone pinned (or paired
    /// with): the connection was refused before anything was sent.
    WrongMac,
    /// The Mac broke the protocol, or a message was malformed.
    Protocol { message: String },
    /// The Mac's OxIDE speaks a newer version of the protocol: the app
    /// needs updating.
    MacTooNew,
    /// The Mac's OxIDE speaks an older version: OxIDE needs updating.
    MacTooOld,
    /// The Mac closed the connection, saying why.
    Closed { reason: ByeReason },
    /// The Mac revoked this device; the cache has been erased (see
    /// [`ConnectionListener::revoked`]). `acknowledged`: the Mac was told.
    Revoked { acknowledged: bool },
    /// A key the app gave can't be used.
    Key { message: String },
    /// Pairing was refused on the Mac.
    Refused,
    /// The app canceled it.
    Canceled,
    /// Waited too long for the Mac.
    TimedOut,
}

impl std::fmt::Display for CompanionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::BadInvite { message } => write!(f, "Not an OxIDE pairing code ({message})."),
            Self::Expired => {
                f.write_str("The pairing code has expired. Start pairing again on the Mac.")
            }
            Self::Unreachable { message } => write!(f, "Couldn't reach the Mac ({message})."),
            Self::WrongMac => {
                f.write_str("Something answered at the Mac's address, but it isn't the paired Mac.")
            }
            Self::Protocol { message } => {
                write!(f, "The connection broke the protocol ({message}).")
            }
            Self::MacTooNew => {
                f.write_str("The Mac's OxIDE is too new for this app. Update the app.")
            }
            Self::MacTooOld => {
                f.write_str("The Mac's OxIDE is too old for this app. Update OxIDE.")
            }
            Self::Closed { reason } => write!(f, "The Mac closed the connection ({reason:?})."),
            Self::Revoked { .. } => f.write_str("This device's access was revoked on the Mac."),
            Self::Key { message } => write!(f, "A key couldn't be used ({message})."),
            Self::Refused => f.write_str("Pairing was refused on the Mac."),
            Self::Canceled => f.write_str("Canceled."),
            Self::TimedOut => f.write_str("The Mac didn't answer in time."),
        }
    }
}

impl std::error::Error for CompanionError {}

/// Why the Mac said `Bye` instead of `Welcome`. Our `Hello` is always
/// well formed, so a protocol error in answer to it is the Mac not
/// speaking our version (D-1797498590), and that's how a Mac before
/// protocol 14 says it: later ones say their version ([`other_version`]).
pub(crate) fn hello_refused(reason: oxide_companion_proto::msg::ByeReason) -> CompanionError {
    use oxide_companion_proto::msg::ByeReason;
    match reason {
        ByeReason::ProtocolError => CompanionError::MacTooOld,
        ByeReason::PairingRefused => CompanionError::Refused,
        other => CompanionError::Closed {
            reason: other.into(),
        },
    }
}

/// The Mac's `Welcome` was for `protocol`, which isn't ours.
pub(crate) fn other_version(protocol: u16) -> CompanionError {
    if protocol > oxide_companion_proto::PROTOCOL {
        CompanionError::MacTooNew
    } else {
        CompanionError::MacTooOld
    }
}

impl From<oxide_companion_proto::Error> for CompanionError {
    fn from(e: oxide_companion_proto::Error) -> Self {
        match e {
            oxide_companion_proto::Error::BadInvite(m) => Self::BadInvite { message: m },
            oxide_companion_proto::Error::Expired => Self::Expired,
            other => Self::Protocol {
                message: other.to_string(),
            },
        }
    }
}

/// Why a key didn't sign.
#[derive(Debug, Clone, PartialEq, uniffi::Error)]
pub enum KeyError {
    /// The user canceled the biometric prompt.
    Canceled,
    Failed {
        message: String,
    },
}

impl std::fmt::Display for KeyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Canceled => f.write_str("canceled"),
            Self::Failed { message } => f.write_str(message),
        }
    }
}

impl std::error::Error for KeyError {}

impl From<uniffi::UnexpectedUniFFICallbackError> for KeyError {
    fn from(e: uniffi::UnexpectedUniFFICallbackError) -> Self {
        Self::Failed { message: e.reason }
    }
}

/// A P-256 key the app holds (in the Secure Enclave on a device): its
/// public point, and signatures over messages. Its private half never
/// enters Rust.
#[uniffi::export(callback_interface)]
pub trait EnclaveKey: Send + Sync {
    /// The public key: an uncompressed P-256 point, 65 bytes (`04 ‖ x ‖ y`,
    /// `SecKeyCopyExternalRepresentation`'s form).
    fn point(&self) -> Vec<u8>;
    /// ECDSA P-256 with SHA-256 over `message`, DER-encoded
    /// (`ecdsaSignatureMessageX962SHA256`). The act key asks for the
    /// owner's biometrics here, so this may wait for the user: it's never
    /// called on the app's main thread.
    fn sign(&self, message: Vec<u8>) -> Result<Vec<u8>, KeyError>;
}

/// An [`EnclaveKey`] as the protocol's [`P256Key`]: its point read and
/// checked once.
pub(crate) struct Key {
    inner: Box<dyn EnclaveKey>,
    point: [u8; 65],
}

impl Key {
    pub(crate) fn new(inner: Box<dyn EnclaveKey>) -> Result<Arc<Self>, CompanionError> {
        let point: [u8; 65] = inner.point().try_into().map_err(|_| CompanionError::Key {
            message: "not an uncompressed P-256 point".into(),
        })?;
        if point[0] != 0x04 {
            return Err(CompanionError::Key {
                message: "not an uncompressed P-256 point".into(),
            });
        }
        Ok(Arc::new(Self { inner, point }))
    }

    pub(crate) fn spki(&self) -> Vec<u8> {
        tls::spki(&self.point)
    }

    pub(crate) fn fingerprint(&self) -> [u8; 32] {
        tls::fingerprint(&self.spki())
    }

    pub(crate) fn sign_raw(&self, message: &[u8]) -> Result<Vec<u8>, KeyError> {
        self.inner.sign(message.to_vec())
    }
}

impl std::fmt::Debug for Key {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("EnclaveKey")
    }
}

impl P256Key for Key {
    fn point(&self) -> [u8; 65] {
        self.point
    }

    fn sign(&self, message: &[u8]) -> Result<Vec<u8>, String> {
        self.sign_raw(message).map_err(|e| e.to_string())
    }
}

/// What a pairing invite says, for the app to show before connecting.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct InviteInfo {
    /// The Mac's key fingerprint (32 bytes), pinned from here on.
    pub mac_fingerprint: Vec<u8>,
    pub addresses: Vec<String>,
    /// Seconds since the Unix epoch.
    pub expires: u64,
}

pub(crate) fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Parses an invite (scanned or pasted; spaces around it are ignored) and
/// checks it hasn't expired.
pub(crate) fn read_invite(text: &str) -> Result<oxide_companion_proto::Invite, CompanionError> {
    let invite = oxide_companion_proto::Invite::parse(text.trim_ascii())?;
    invite.check_time(now())?;
    Ok(invite)
}

/// Reads a pairing invite: the text of the Mac's QR code.
#[uniffi::export]
pub fn parse_invite(text: String) -> Result<InviteInfo, CompanionError> {
    let invite = read_invite(&text)?;
    Ok(InviteInfo {
        mac_fingerprint: invite.mac.to_vec(),
        addresses: invite.addrs.iter().map(|a| a.to_string()).collect(),
        expires: invite.expires,
    })
}

/// A key fingerprint for people: hex in groups of four.
#[uniffi::export]
pub fn format_fingerprint(fingerprint: Vec<u8>) -> String {
    let hex: Vec<String> = fingerprint.iter().map(|b| format!("{b:02X}")).collect();
    hex.chunks(2)
        .map(|c| c.concat())
        .collect::<Vec<_>>()
        .join(" ")
}

/// The fingerprint the Mac knows a key by (SHA-256 of its
/// `SubjectPublicKeyInfo`), from its 65-byte point.
#[uniffi::export]
pub fn key_fingerprint(point: Vec<u8>) -> Result<Vec<u8>, CompanionError> {
    let point: [u8; 65] = point.try_into().map_err(|_| CompanionError::Key {
        message: "not an uncompressed P-256 point".into(),
    })?;
    Ok(tls::fingerprint(&tls::spki(&point)).to_vec())
}

/// The cache's file format's version.
const CACHE_VERSION: u32 = 1;
/// A cached transcript at most, in bytes.
const MAX_CACHE: usize = 64 << 20;

/// A transcript as the cache stores it (the app writes the bytes to its
/// protected storage). Each entry passes the protocol's checks.
#[uniffi::export]
pub fn encode_transcript(entries: Vec<Entry>) -> Result<Vec<u8>, CompanionError> {
    let entries: Vec<pm::Entry> = entries.into_iter().map(Into::into).collect();
    for e in &entries {
        e.validate()?;
    }
    let mut out = format!("{{\"v\":{CACHE_VERSION},\"entries\":").into_bytes();
    serde_json_to(&mut out, &entries)?;
    out.push(b'}');
    if out.len() > MAX_CACHE {
        return Err(CompanionError::Protocol {
            message: "the transcript is too long to cache".into(),
        });
    }
    Ok(out)
}

/// Reads a cached transcript back, through the same checks as one from
/// the network.
#[uniffi::export]
pub fn decode_transcript(bytes: Vec<u8>) -> Result<Vec<Entry>, CompanionError> {
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Cached {
        v: u32,
        entries: Vec<pm::Entry>,
    }
    if bytes.len() > MAX_CACHE {
        return Err(CompanionError::Protocol {
            message: "the cached transcript is too long".into(),
        });
    }
    let cached: Cached = serde_json::from_slice(&bytes).map_err(|e| CompanionError::Protocol {
        message: e.to_string(),
    })?;
    if cached.v != CACHE_VERSION {
        return Err(CompanionError::Protocol {
            message: "a cache of another version".into(),
        });
    }
    for e in &cached.entries {
        e.validate()?;
    }
    Ok(cached.entries.into_iter().map(Into::into).collect())
}

fn serde_json_to(out: &mut Vec<u8>, entries: &[pm::Entry]) -> Result<(), CompanionError> {
    serde_json::to_writer(out, entries).map_err(|e| CompanionError::Protocol {
        message: e.to_string(),
    })
}
