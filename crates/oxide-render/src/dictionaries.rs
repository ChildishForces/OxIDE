//! Word-break dictionaries for scripts written without spaces (Chinese,
//! Japanese, Thai, Lao, Khmer, Myanmar), loaded from a file the first time
//! a layout has text in one of them (D-1144).
//!
//! parley needs them to find word boundaries and line breaks in such text;
//! compiled in (its `complex-scripts` feature) they would add about 3.8 MB
//! to the binary for text most users never lay out. `build.rs` writes them
//! from the data ICU4X bakes in; the app carries the file
//! (`Contents/Resources` on macOS, written there by `cargo xtask app`).
//! Without it, text lays out as before: without dictionary breaks.

use std::path::PathBuf;
use std::sync::OnceLock;

use icu_provider::prelude::*;
use icu_segmenter::provider::{
    SegmenterDictionaryAutoV1, SegmenterDictionaryExtendedV1, UCharDictionaryBreakData,
};
use zerovec::ZeroVec;

/// The file's name, in the app's resources or beside the program.
pub const FILE: &str = "segmenter-dictionaries.bin";

/// The dictionaries read from [`FILE`]: each a marker (0: auto, 1:
/// extended), its attribute and the trie. Immortal: read once, kept for
/// the program's life, so each layout borrows them for nothing.
pub struct Dictionaries {
    entries: Vec<(u8, &'static str, &'static UCharDictionaryBreakData<'static>)>,
}

/// The dictionaries, read the first time they're asked for; `None` if the
/// file isn't there or isn't one OxIDE wrote.
pub fn get() -> Option<&'static Dictionaries> {
    static DICTIONARIES: OnceLock<Option<Dictionaries>> = OnceLock::new();
    DICTIONARIES
        .get_or_init(|| {
            let bytes = candidates()
                .into_iter()
                .find_map(|p| std::fs::read(p).ok())?;
            parse(Box::leak(bytes.into_boxed_slice()))
        })
        .as_ref()
}

/// Where the file may be: the macOS bundle's resources, beside the
/// program, then where this build wrote it (development builds).
fn candidates() -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        let exe = std::fs::canonicalize(&exe).unwrap_or(exe);
        if let Some(dir) = exe.parent() {
            out.push(dir.join("../Resources").join(FILE));
            out.push(dir.join(FILE));
        }
    }
    out.push(PathBuf::from(concat!(
        env!("OUT_DIR"),
        "/segmenter-dictionaries.bin"
    )));
    out
}

/// Reads the format `build.rs` writes.
fn parse(bytes: &'static [u8]) -> Option<Dictionaries> {
    let mut rest = bytes.strip_prefix(b"OXSDICT1")?;
    let mut take = |n: usize| -> Option<&'static [u8]> {
        let (head, tail) = rest.split_at_checked(n)?;
        rest = tail;
        Some(head)
    };
    let u32_at = |b: &[u8]| u32::from_le_bytes(b.try_into().unwrap()) as usize;
    let count = u32_at(take(4)?);
    let mut entries = Vec::with_capacity(count);
    for _ in 0..count {
        let head = take(2)?;
        let (kind, attr_len) = (head[0], head[1] as usize);
        let attr = std::str::from_utf8(take(attr_len)?).ok()?;
        let len = u32_at(take(4)?);
        let trie_data = ZeroVec::<u16>::parse_bytes(take(len)?).ok()?;
        let data: &'static _ = Box::leak(Box::new(UCharDictionaryBreakData { trie_data }));
        entries.push((kind, attr, data));
    }
    Some(Dictionaries { entries })
}

impl Dictionaries {
    fn load<M>(&self, kind: u8, req: DataRequest) -> Result<DataResponse<M>, DataError>
    where
        M: DataMarker<DataStruct = UCharDictionaryBreakData<'static>>,
    {
        let want = req.id.marker_attributes.as_str();
        self.entries
            .iter()
            .find(|(k, attr, _)| {
                *k == kind
                    && (*attr == want
                        || req.metadata.attributes_prefix_match && attr.starts_with(want))
            })
            .map(|&(_, _, data)| DataResponse {
                metadata: Default::default(),
                payload: DataPayload::from_static_ref(data),
            })
            .ok_or_else(|| DataErrorKind::IdentifierNotFound.with_req(M::INFO, req))
    }
}

impl DataProvider<SegmenterDictionaryAutoV1> for Dictionaries {
    fn load(&self, req: DataRequest) -> Result<DataResponse<SegmenterDictionaryAutoV1>, DataError> {
        Dictionaries::load(self, 0, req)
    }
}

impl DataProvider<SegmenterDictionaryExtendedV1> for Dictionaries {
    fn load(
        &self,
        req: DataRequest,
    ) -> Result<DataResponse<SegmenterDictionaryExtendedV1>, DataError> {
        Dictionaries::load(self, 1, req)
    }
}

/// Whether `text` has a character of a script ICU4X breaks with a
/// dictionary (UAX #14's SA class and CJK ideographs and kana), so its
/// layout needs [`get`]'s dictionaries.
pub fn needed(text: &str) -> bool {
    !text.is_ascii()
        && text.chars().any(|c| {
            matches!(c as u32,
                0x0E00..=0x0EFF // Thai, Lao
                | 0x1000..=0x109F | 0xA9E0..=0xA9FF | 0xAA60..=0xAA7F // Myanmar
                | 0x1780..=0x17FF | 0x19E0..=0x19FF // Khmer
                | 0x3040..=0x30FF | 0x31F0..=0x31FF | 0xFF66..=0xFF9F // kana
                | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF // Han
                | 0x20000..=0x3FFFF)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_build_writes_every_dictionary() {
        let d = get().expect("the dictionaries this build wrote");
        let names: Vec<_> = d.entries.iter().map(|(k, a, _)| (*k, *a)).collect();
        assert_eq!(
            names,
            [
                (0, "cjdict"),
                (1, "thaidict"),
                (1, "laodict"),
                (1, "khmerdict"),
                (1, "burmesedict")
            ]
        );
        assert!(d.entries.iter().all(|(_, _, t)| t.trie_data.len() > 1000));
    }

    #[test]
    fn a_missing_dictionary_is_not_found_not_an_error() {
        let d = get().unwrap();
        let req = DataRequest {
            id: DataIdentifierBorrowed::for_marker_attributes(
                DataMarkerAttributes::try_from_str("nodict").unwrap(),
            ),
            ..Default::default()
        };
        let e = DataProvider::<SegmenterDictionaryExtendedV1>::load(d, req).unwrap_err();
        assert_eq!(e.kind, DataErrorKind::IdentifierNotFound);
    }

    #[test]
    fn a_damaged_file_reads_as_none() {
        assert!(parse(b"OXSDICT1\x01\x00\x00\x00\x01\x08thai").is_none());
        assert!(parse(b"not ours").is_none());
    }

    #[test]
    fn only_scripts_without_spaces_need_them() {
        assert!(!needed("fn main() { println!(\"héllo — ✓\"); }"));
        assert!(!needed("Привет, κόσμε"));
        assert!(needed("สวัสดีครับ"));
        assert!(needed("状态"));
        assert!(needed("ひらがな"));
        assert!(needed("ខ្មែរ"));
        assert!(needed("မြန်မာ"));
        assert!(needed("ພາສາລາວ"));
    }
}
