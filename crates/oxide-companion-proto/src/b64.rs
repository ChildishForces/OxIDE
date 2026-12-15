//! Bytes in JSON as unpadded base64url strings, with their length checked
//! as they're read.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::{Deserialize, Deserializer, Serializer};

pub(crate) fn encode(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

pub(crate) fn decode(text: &str, max: usize) -> Result<Vec<u8>, String> {
    // Four characters carry three bytes: refuse long input before decoding.
    if text.len() > max.div_ceil(3) * 4 {
        return Err("too long".into());
    }
    let bytes = URL_SAFE_NO_PAD
        .decode(text)
        .map_err(|e| format!("bad base64: {e}"))?;
    if bytes.len() > max {
        return Err("too long".into());
    }
    Ok(bytes)
}

/// `[u8; N]` fields.
pub(crate) mod fixed {
    use super::*;

    pub fn serialize<S: Serializer, const N: usize>(v: &[u8; N], s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&encode(v))
    }

    pub fn deserialize<'de, D: Deserializer<'de>, const N: usize>(
        d: D,
    ) -> Result<[u8; N], D::Error> {
        let text = <std::borrow::Cow<'de, str>>::deserialize(d)?;
        let bytes = decode(&text, N).map_err(serde::de::Error::custom)?;
        bytes
            .try_into()
            .map_err(|_| serde::de::Error::custom(format!("expected {N} bytes")))
    }
}

/// `Vec<u8>` fields of at most [`MAX_BYTES`] (a key or a signature).
pub(crate) mod var {
    use super::*;

    pub const MAX_BYTES: usize = 256;

    /// Refuses what [`deserialize`] would: what's sent keeps the limits
    /// of what's read.
    pub fn serialize<S: Serializer>(v: &[u8], s: S) -> Result<S::Ok, S::Error> {
        if v.len() > MAX_BYTES {
            return Err(serde::ser::Error::custom(format!(
                "{} bytes, more than {MAX_BYTES}",
                v.len()
            )));
        }
        s.serialize_str(&encode(v))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<u8>, D::Error> {
        let text = <std::borrow::Cow<'de, str>>::deserialize(d)?;
        decode(&text, MAX_BYTES).map_err(serde::de::Error::custom)
    }
}

/// An upload's chunk: `Vec<u8>` of at most [`crate::msg::MAX_CHUNK`].
pub(crate) mod chunk {
    use super::*;
    use crate::msg::MAX_CHUNK;

    pub fn serialize<S: Serializer>(v: &[u8], s: S) -> Result<S::Ok, S::Error> {
        if v.len() > MAX_CHUNK {
            return Err(serde::ser::Error::custom(format!(
                "{} bytes, more than {MAX_CHUNK}",
                v.len()
            )));
        }
        s.serialize_str(&encode(v))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<u8>, D::Error> {
        let text = <std::borrow::Cow<'de, str>>::deserialize(d)?;
        decode(&text, MAX_CHUNK).map_err(serde::de::Error::custom)
    }
}
