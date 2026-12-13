//! Frames: a 4-byte big-endian length, then that many bytes of JSON. A
//! frame is at most [`MAX_FRAME`]; a longer one (or an empty one) is an
//! error, and the connection closes.

use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::Error;
use crate::msg::Validate;

/// A frame's body at most: 1 MiB. A transcript longer than that is sent
/// in pages; a diff is cut, and says so.
pub const MAX_FRAME: usize = 1 << 20;
const HEADER: usize = 4;

/// A message as one frame.
pub fn encode<T: Serialize + Validate>(msg: &T) -> Result<Vec<u8>, Error> {
    // What we send keeps the same rules as what we accept.
    msg.validate()?;
    let body = serde_json::to_vec(msg).map_err(|e| Error::Malformed(e.to_string()))?;
    if body.is_empty() || body.len() > MAX_FRAME {
        return Err(Error::TooLarge(body.len()));
    }
    let mut out = Vec::with_capacity(HEADER + body.len());
    out.extend_from_slice(&(body.len() as u32).to_be_bytes());
    out.extend_from_slice(&body);
    Ok(out)
}

/// A frame's body as a message, refused unless it parses exactly (no
/// unknown fields) and keeps every limit.
pub fn decode<T: DeserializeOwned + Validate>(body: &[u8]) -> Result<T, Error> {
    if body.is_empty() || body.len() > MAX_FRAME {
        return Err(Error::FrameLength(body.len() as u64));
    }
    let msg: T = serde_json::from_slice(body).map_err(|e| Error::Malformed(e.to_string()))?;
    msg.validate()?;
    Ok(msg)
}

/// Splits a byte stream into frames' bodies. Bytes are pushed as they
/// arrive; [`FrameReader::next_frame`] gives each whole frame. After an
/// error it stays failed: the connection is to be closed.
#[derive(Default)]
pub struct FrameReader {
    buf: Vec<u8>,
    failed: Option<Error>,
}

impl FrameReader {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds bytes read from the connection. At most one frame (and the
    /// next one's header) is held: push again only after
    /// [`next_frame`](Self::next_frame) has returned `None`.
    pub fn push(&mut self, bytes: &[u8]) -> Result<(), Error> {
        self.check()?;
        if self.buf.len() + bytes.len() > 2 * (HEADER + MAX_FRAME) {
            return self.fail(Error::FrameLength((self.buf.len() + bytes.len()) as u64));
        }
        self.buf.extend_from_slice(bytes);
        Ok(())
    }

    /// The next whole frame's body, or `None` until more bytes come.
    pub fn next_frame(&mut self) -> Result<Option<Vec<u8>>, Error> {
        self.check()?;
        if self.buf.len() < HEADER {
            return Ok(None);
        }
        let len = u32::from_be_bytes(self.buf[..HEADER].try_into().expect("4 bytes")) as usize;
        if len == 0 || len > MAX_FRAME {
            return self.fail(Error::FrameLength(len as u64));
        }
        if self.buf.len() < HEADER + len {
            return Ok(None);
        }
        let body = self.buf[HEADER..HEADER + len].to_vec();
        self.buf.drain(..HEADER + len);
        Ok(Some(body))
    }

    /// Bytes held that aren't a whole frame yet.
    pub fn pending(&self) -> usize {
        self.buf.len()
    }

    fn check(&self) -> Result<(), Error> {
        match &self.failed {
            Some(e) => Err(e.clone()),
            None => Ok(()),
        }
    }

    fn fail<T>(&mut self, e: Error) -> Result<T, Error> {
        self.buf = Vec::new();
        self.failed = Some(e.clone());
        Err(e)
    }
}
