//! A byte stream split into frames, in pieces of the sizes the input's
//! first byte picks.
#![no_main]

use libfuzzer_sys::fuzz_target;
use oxide_companion_proto::{FrameReader, ToMac, decode};

fuzz_target!(|data: &[u8]| {
    let Some((&chunk, rest)) = data.split_first() else {
        return;
    };
    let mut reader = FrameReader::new();
    for piece in rest.chunks(usize::from(chunk).max(1)) {
        if reader.push(piece).is_err() {
            return;
        }
        loop {
            match reader.next_frame() {
                Ok(Some(f)) => {
                    let _ = decode::<ToMac>(&f);
                }
                Ok(None) => break,
                Err(_) => return,
            }
        }
    }
});
