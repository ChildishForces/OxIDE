//! Pairing (ADR 0026): the QR code's [`Invite`], the phone's [`proof`]
//! that it scanned it, and the [`code`] both screens show.
//!
//! The invite holds the Mac's key fingerprint (the phone pins it), where
//! to connect, a single-use 128-bit secret and an expiry. The phone
//! connects (the Mac accepting any P-256 key, as it's pairing), proves the
//! secret with an HMAC over this connection's TLS exporter and both of its
//! keys, and the user compares the six-digit code on both screens before
//! approving on the Mac. The secret never crosses the network, and a proof
//! is useless on any other connection or for any other keys.

use std::net::SocketAddr;

use ring::hmac;
use ring::rand::{SecureRandom, SystemRandom};

use crate::Error;
use crate::b64;

/// What the QR code's text starts with.
pub const PREFIX: &str = "oxide-companion:pair?";
/// The invite's version (`v=`).
pub const VERSION: u32 = 1;
/// How long an invite is good for, in seconds.
pub const VALIDITY_SECS: u64 = 120;
/// How far the phone's clock may be from the Mac's when it checks expiry.
/// The Mac enforces the real expiry: the secret is gone from its memory.
pub const CLOCK_SKEW_SECS: u64 = 300;
/// An invite's text at most, in bytes.
pub const MAX_INVITE: usize = 512;
/// Addresses in an invite at most.
pub const MAX_ADDRS: usize = 8;
/// TLS exporter labels (RFC 5705).
pub const PROOF_LABEL: &[u8] = b"EXPORTER-oxide-companion-pairing";
pub const CODE_LABEL: &[u8] = b"EXPORTER-oxide-companion-code";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Invite {
    /// The Mac's channel key fingerprint ([`crate::tls::fingerprint`]).
    pub mac: [u8; 32],
    pub secret: [u8; 16],
    pub addrs: Vec<SocketAddr>,
    /// Seconds since the Unix epoch.
    pub expires: u64,
}

impl Invite {
    /// A new invite with a fresh secret, good for [`VALIDITY_SECS`].
    /// Refused if its text would be longer than [`MAX_INVITE`] (eight long
    /// IPv6 addresses with scopes), which [`Invite::parse`] wouldn't read.
    pub fn new(mac: [u8; 32], addrs: Vec<SocketAddr>, now: u64) -> Result<Self, Error> {
        if addrs.is_empty() || addrs.len() > MAX_ADDRS {
            return Err(Error::BadInvite("one to eight addresses".into()));
        }
        let Some(expires) = now.checked_add(VALIDITY_SECS) else {
            return Err(Error::BadInvite("a bad time".into()));
        };
        let mut secret = [0u8; 16];
        SystemRandom::new()
            .fill(&mut secret)
            .map_err(|_| Error::BadInvite("no randomness".into()))?;
        let invite = Self {
            mac,
            secret,
            addrs,
            expires,
        };
        if invite.to_text().len() > MAX_INVITE {
            return Err(Error::BadInvite("too many long addresses".into()));
        }
        Ok(invite)
    }

    /// The QR code's text.
    pub fn to_text(&self) -> String {
        let mut out = format!(
            "{PREFIX}v={VERSION}&k={}&s={}&e={}",
            b64::encode(&self.mac),
            b64::encode(&self.secret),
            self.expires
        );
        for a in &self.addrs {
            out.push_str("&a=");
            out.push_str(&a.to_string());
        }
        out
    }

    /// Reads a QR code's text, refusing anything that isn't exactly an
    /// invite of this version: unknown or repeated keys, a missing one,
    /// bad lengths, no addresses or too many.
    pub fn parse(text: &str) -> Result<Self, Error> {
        let bad = |what: &str| Err(Error::BadInvite(what.to_string()));
        if text.len() > MAX_INVITE {
            return bad("too long");
        }
        let Some(query) = text.strip_prefix(PREFIX) else {
            return bad("not an OxIDE pairing code");
        };
        let (mut v, mut k, mut s, mut e) = (None, None, None, None);
        let mut addrs = Vec::new();
        for pair in query.split('&') {
            let Some((key, value)) = pair.split_once('=') else {
                return bad("a field without a value");
            };
            let slot = match key {
                "v" => &mut v,
                "k" => &mut k,
                "s" => &mut s,
                "e" => &mut e,
                "a" => {
                    if addrs.len() == MAX_ADDRS {
                        return bad("too many addresses");
                    }
                    // Only as `to_text` writes it, so an accepted invite
                    // never grows past MAX_INVITE when it's written back.
                    match value.parse::<SocketAddr>() {
                        Ok(a) if a.to_string() == value => addrs.push(a),
                        _ => return bad("a bad address"),
                    }
                    continue;
                }
                _ => return bad("an unknown field"),
            };
            if slot.replace(value).is_some() {
                return bad("a repeated field");
            }
        }
        let (Some(v), Some(k), Some(s), Some(e)) = (v, k, s, e) else {
            return bad("a missing field");
        };
        if v != VERSION.to_string() {
            return bad("another version");
        }
        if addrs.is_empty() {
            return bad("no address");
        }
        let fixed = |text: &str, n: usize| -> Result<Vec<u8>, Error> {
            match b64::decode(text, n) {
                Ok(b) if b.len() == n => Ok(b),
                _ => Err(Error::BadInvite("a bad key or secret".into())),
            }
        };
        let expires = if !e.is_empty() && e.bytes().all(|b| b.is_ascii_digit()) && e.len() <= 20 {
            e.parse::<u64>()
                .map_err(|_| Error::BadInvite("a bad expiry".into()))?
        } else {
            return bad("a bad expiry");
        };
        Ok(Self {
            mac: fixed(k, 32)?.try_into().expect("32 bytes"),
            secret: fixed(s, 16)?.try_into().expect("16 bytes"),
            addrs,
            expires,
        })
    }

    /// Whether the phone should refuse it: past its expiry, or claiming to
    /// last longer than an invite can (allowing for clocks that differ).
    pub fn check_time(&self, now: u64) -> Result<(), Error> {
        // Saturating: an expiry or a clock near u64::MAX is refused, not
        // an overflow.
        let latest = now.saturating_add(VALIDITY_SECS + CLOCK_SKEW_SECS);
        if self.expires.saturating_add(CLOCK_SKEW_SECS) <= now || self.expires > latest {
            return Err(Error::Expired);
        }
        Ok(())
    }
}

fn proof_key(secret: &[u8; 16]) -> hmac::Key {
    hmac::Key::new(hmac::HMAC_SHA256, secret)
}

fn proof_message(exporter: &[u8; 32], channel_key: &[u8], act_key: &[u8]) -> Vec<u8> {
    let mut m = Vec::with_capacity(32 + 16 + channel_key.len() + act_key.len());
    m.extend_from_slice(exporter);
    for k in [channel_key, act_key] {
        m.extend_from_slice(&(k.len() as u64).to_be_bytes());
        m.extend_from_slice(k);
    }
    m
}

/// The phone's proof: HMAC-SHA256 keyed by the invite's secret over the
/// connection's [`PROOF_LABEL`] exporter and the phone's two keys
/// (`SubjectPublicKeyInfo`s), so the act key is vouched for too.
pub fn proof(
    secret: &[u8; 16],
    exporter: &[u8; 32],
    channel_key: &[u8],
    act_key: &[u8],
) -> [u8; 32] {
    hmac::sign(
        &proof_key(secret),
        &proof_message(exporter, channel_key, act_key),
    )
    .as_ref()
    .try_into()
    .expect("32 bytes")
}

/// The Mac's check of [`proof`], in constant time.
pub fn verify_proof(
    secret: &[u8; 16],
    exporter: &[u8; 32],
    channel_key: &[u8],
    act_key: &[u8],
    proof: &[u8; 32],
) -> bool {
    hmac::verify(
        &proof_key(secret),
        &proof_message(exporter, channel_key, act_key),
        proof,
    )
    .is_ok()
}

/// The six-digit code both screens show, from the connection's
/// [`CODE_LABEL`] exporter.
pub fn code(exporter: &[u8; 32]) -> u32 {
    // 2^32 isn't a multiple of 10^6: drawing from 8 bytes makes the bias
    // negligible (under 2^-40).
    (u64::from_be_bytes(exporter[..8].try_into().expect("8 bytes")) % 1_000_000) as u32
}

/// The code as the screens show it: `123 456`.
pub fn format_code(code: u32) -> String {
    format!("{:03} {:03}", code / 1000 % 1000, code % 1000)
}
