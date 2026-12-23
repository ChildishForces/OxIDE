//! The mobile companion's protocol (ADR 0026): everything OxIDE and the
//! phone app must agree on, compiled into both (the app through UniFFI),
//! so it's written and fuzzed once.
//!
//! - [`tls`]: TLS 1.3 through rustls, both sides authenticated by P-256
//!   raw public keys pinned at pairing; no session resumption
//!   (D-1797173010).
//! - [`frame`]: a length and a JSON body, at most [`MAX_FRAME`] bytes.
//! - [`msg`]: the messages each way, a closed set, every string and list
//!   bounded ([`Validate`]).
//! - [`pairing`]: the QR code's invite, the proof that the phone scanned
//!   it, and the code both screens show.
//! - [`act`]: what the phone asks OxIDE to do, signed by a key that needs
//!   the owner's biometrics, over a nonce from the Mac.
//!
//! No I/O, no threads, no `unsafe`, and no agent or tool named (D-070).

#![forbid(unsafe_code)]

pub mod act;
mod b64;
pub mod frame;
pub mod msg;
pub mod pairing;
pub mod tls;

pub use act::{Act, ActKind, MediaRef, Scope, SignedAct};
pub use frame::{FrameReader, MAX_FRAME, decode, encode};
pub use msg::{ToMac, ToPhone, Validate};
pub use pairing::Invite;

/// The protocol's version. Only a change that breaks the other side is a
/// new one (D-1798054652); both sides say which they speak in
/// [`ToMac::Hello`] and [`ToPhone::Welcome`], and connect only when it's
/// the same.
///
/// These don't change it, as a side that doesn't know them does without:
/// - a new field that may be left out (`#[serde(default)]`), if ignoring
///   it misleads no one;
/// - a new message, [`msg::EntryBody`] or [`msg::ToolKind`];
/// - a new [`ActKind`], with its own tag in [`act::signed_bytes`]: an
///   older Mac refuses it as [`msg::Refusal::Unsupported`].
///
/// These do: a field or a kind removed, renamed or given another meaning or
/// type; a new field that's required, or in a type that's still
/// `deny_unknown_fields` (an act's, what the user approves); a new value of
/// any other enum; a lower limit, or a higher one the other side would
/// refuse; the framing and the signed bytes. `Hello` and `Welcome` can
/// never break: they're how two versions tell each other apart.
///
/// `tests/compat.rs` holds every message as this version writes it.
pub const PROTOCOL: u16 = 14;

/// Why a frame, a message, an invite or an act was refused. Any error on
/// a connection closes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// A frame's length is 0 or over [`MAX_FRAME`].
    FrameLength(u64),
    /// A message wouldn't encode within [`MAX_FRAME`].
    TooLarge(usize),
    /// Not a message of this protocol (bad JSON, a missing field, a wrong
    /// type, an unknown field where none may be).
    Malformed(String),
    /// A message that parses but breaks a limit or rule.
    Invalid(String),
    /// An invite that isn't one, or is for another version.
    BadInvite(String),
    /// An invite past its expiry.
    Expired,
    /// A key that isn't an uncompressed P-256 `SubjectPublicKeyInfo`.
    BadKey,
    /// An act's signature doesn't verify.
    BadSignature,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::FrameLength(n) => write!(f, "a frame of {n} bytes"),
            Error::TooLarge(n) => write!(f, "a message of at least {n} bytes is over the limit"),
            Error::Malformed(e) => write!(f, "malformed message: {e}"),
            Error::Invalid(e) => write!(f, "invalid message: {e}"),
            Error::BadInvite(e) => write!(f, "not a pairing invite: {e}"),
            Error::Expired => f.write_str("the pairing invite has expired"),
            Error::BadKey => f.write_str("not a P-256 public key"),
            Error::BadSignature => f.write_str("the signature doesn't verify"),
        }
    }
}

impl std::error::Error for Error {}

#[cfg(test)]
mod tests;
