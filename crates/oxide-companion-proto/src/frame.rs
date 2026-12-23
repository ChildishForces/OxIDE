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
    // Written straight after the header, stopping at MAX_FRAME rather
    // than building a body that can't be sent (a page of 4,096 entries of
    // 256 KiB would be 1 GiB).
    let mut out = Limited::new(Some(vec![0; HEADER]));
    if let Err(e) = serde_json::to_writer(&mut out, msg) {
        return Err(match out.over {
            true => Error::TooLarge(out.len),
            false => Error::Malformed(e.to_string()),
        });
    }
    let len = out.len;
    let mut out = out.buf.expect("kept");
    if len == 0 {
        return Err(Error::TooLarge(0));
    }
    out[..HEADER].copy_from_slice(&(len as u32).to_be_bytes());
    Ok(out)
}

/// A frame's body as a message, refused unless it parses and keeps every
/// limit. What a newer side added is ignored, or reads as `Unknown`
/// ([`crate::PROTOCOL`]).
pub fn decode<T: DeserializeOwned + Serialize + Validate>(body: &[u8]) -> Result<T, Error> {
    if body.is_empty() || body.len() > MAX_FRAME {
        return Err(Error::FrameLength(body.len() as u64));
    }
    let msg: T = serde_json::from_slice(body).map_err(|e| Error::Malformed(e.to_string()))?;
    msg.validate()?;
    // What's accepted must write back within a frame. serde's derived
    // structs also accept the array form (`["p","s"]` for a SessionRef),
    // which writes back larger; counting is cheaper than refusing it type
    // by type, and catches any other way a message could grow.
    let mut count = Limited::new(None);
    if serde_json::to_writer(&mut count, &msg).is_err() {
        return Err(Error::Invalid(
            "larger than a frame when written back".into(),
        ));
    }
    Ok(msg)
}

/// A writer that stops at [`MAX_FRAME`] bytes, keeping them in `buf` if
/// it has one (after whatever `buf` started with) or only counting.
struct Limited {
    buf: Option<Vec<u8>>,
    len: usize,
    over: bool,
}

impl Limited {
    fn new(buf: Option<Vec<u8>>) -> Self {
        Self {
            buf,
            len: 0,
            over: false,
        }
    }
}

impl std::io::Write for Limited {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        if self.len + data.len() > MAX_FRAME {
            self.len += data.len();
            self.over = true;
            return Err(std::io::Error::other("larger than a frame"));
        }
        self.len += data.len();
        if let Some(buf) = &mut self.buf {
            buf.extend_from_slice(data);
        }
        Ok(data.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Splits a byte stream into frames' bodies. Bytes are pushed as they
/// arrive; [`FrameReader::next_frame`] gives each whole frame. After an
/// error it stays failed: the connection is to be closed.
#[derive(Default)]
pub struct FrameReader {
    buf: Vec<u8>,
    /// Where the bytes not yet given out start in `buf`. Frames are taken
    /// by moving it, and `push` drops what's before it, so a batch of many
    /// small frames is read in linear time, not shifted once per frame.
    start: usize,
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
        if self.pending() + bytes.len() > 2 * (HEADER + MAX_FRAME) {
            return self.fail(Error::FrameLength((self.pending() + bytes.len()) as u64));
        }
        self.buf.drain(..self.start);
        self.start = 0;
        self.buf.extend_from_slice(bytes);
        Ok(())
    }

    /// The next whole frame's body, or `None` until more bytes come.
    pub fn next_frame(&mut self) -> Result<Option<Vec<u8>>, Error> {
        self.check()?;
        let held = &self.buf[self.start..];
        if held.len() < HEADER {
            return Ok(None);
        }
        let len = u32::from_be_bytes(held[..HEADER].try_into().expect("4 bytes")) as usize;
        if len == 0 || len > MAX_FRAME {
            return self.fail(Error::FrameLength(len as u64));
        }
        if held.len() < HEADER + len {
            return Ok(None);
        }
        let body = held[HEADER..HEADER + len].to_vec();
        self.start += HEADER + len;
        if self.start == self.buf.len() {
            self.buf.clear();
            self.start = 0;
        }
        Ok(Some(body))
    }

    /// Bytes held that aren't a whole frame yet.
    pub fn pending(&self) -> usize {
        self.buf.len() - self.start
    }

    fn check(&self) -> Result<(), Error> {
        match &self.failed {
            Some(e) => Err(e.clone()),
            None => Ok(()),
        }
    }

    fn fail<T>(&mut self, e: Error) -> Result<T, Error> {
        self.buf = Vec::new();
        self.start = 0;
        self.failed = Some(e.clone());
        Err(e)
    }
}
