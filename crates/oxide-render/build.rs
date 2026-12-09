//! Writes ICU4X's word-break dictionaries (Chinese and Japanese, Thai,
//! Lao, Khmer, Myanmar) to `OUT_DIR/segmenter-dictionaries.bin`, from the
//! data `icu_segmenter` bakes in, so they ship as a file the app loads
//! the first time a layout needs one, rather than in the binary (D-1144).
//!
//! The format, read by `src/dictionaries.rs`: `OXSDICT1`, a `u32` count,
//! then per dictionary a kind byte (0: `SegmenterDictionaryAutoV1`, 1:
//! `SegmenterDictionaryExtendedV1`), the attribute's length (`u8`) and
//! bytes, the trie's length in bytes (`u32`) and its `u16`s, little-endian.
//! Integers are little-endian.

use icu_provider::prelude::*;
use icu_segmenter::provider::{
    Baked, SegmenterDictionaryAutoV1, SegmenterDictionaryExtendedV1, UCharDictionaryBreakData,
};

/// Each dictionary: its marker (0 auto, 1 extended) and attribute.
const DICTIONARIES: [(u8, &str); 5] = [
    (0, "cjdict"),
    (1, "thaidict"),
    (1, "laodict"),
    (1, "khmerdict"),
    (1, "burmesedict"),
];

fn request(attr: &str) -> DataRequest<'_> {
    DataRequest {
        id: DataIdentifierBorrowed::for_marker_attributes(
            DataMarkerAttributes::try_from_str(attr).expect("a valid attribute"),
        ),
        ..Default::default()
    }
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let mut out = b"OXSDICT1".to_vec();
    out.extend_from_slice(&(DICTIONARIES.len() as u32).to_le_bytes());
    for (kind, attr) in DICTIONARIES {
        let push = |out: &mut Vec<u8>, data: &UCharDictionaryBreakData| {
            let bytes = data.trie_data.as_bytes();
            out.push(kind);
            out.push(attr.len() as u8);
            out.extend_from_slice(attr.as_bytes());
            out.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
            out.extend_from_slice(bytes);
        };
        if kind == 0 {
            let r: DataResponse<SegmenterDictionaryAutoV1> =
                Baked.load(request(attr)).expect("baked dictionary");
            push(&mut out, r.payload.get());
        } else {
            let r: DataResponse<SegmenterDictionaryExtendedV1> =
                Baked.load(request(attr)).expect("baked dictionary");
            push(&mut out, r.payload.get());
        }
    }
    let path =
        std::path::Path::new(&std::env::var("OUT_DIR").unwrap()).join("segmenter-dictionaries.bin");
    std::fs::write(&path, out).expect("writing the dictionaries");
}
