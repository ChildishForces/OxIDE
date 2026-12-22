//! The phone's cache of messages' videos (D-1797941083): which chunks of
//! which videos it keeps, their sizes, when each was last played, and
//! what has to go so they stay under a cap. The app keeps the chunks
//! themselves, each the bytes of one `MediaRange` (a chunk of
//! [`MAX_CHUNK`]), as files in the Mac's cache folder (Data Protection
//! Complete, out of backups, erased with the rest of that Mac's cache),
//! and this index beside them as the bytes [`VideoCacheIndex::encode`]
//! gives. Swift stores; this decides.
//!
//! A video is known by its id in the transcript ([`crate::EntryMedia::id`],
//! the same each time for the same file on that Mac) and its size: a range
//! that says another size means the file changed, and what was kept of it
//! goes.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

use oxide_companion_proto::msg::MAX_CHUNK;
use serde::{Deserialize, Serialize};

use crate::CompanionError;

/// The index's file format's version.
const INDEX_VERSION: u32 = 1;
/// The most an index file may be, in bytes (a few hundred bytes a video).
const MAX_INDEX: usize = 4 << 20;
/// The chunk the cache keeps a video in: the protocol's range.
const CHUNK: u64 = MAX_CHUNK as u64;

/// The cap the app gives, in bytes: 512 MiB of videos for each Mac.
#[uniffi::export]
pub fn video_cache_cap() -> u64 {
    512 << 20
}

/// The chunk a video is kept in, in bytes: the protocol's range
/// (`Connection::media_chunk`). A chunk's file is named by its offset over
/// this.
#[uniffi::export]
pub fn video_cache_chunk() -> u64 {
    CHUNK
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Video {
    /// The file's size on the Mac when its chunks came.
    size: u64,
    /// The chunks kept: `offset / CHUNK`.
    chunks: BTreeSet<u64>,
    /// When it was last played or stored, in seconds since the Unix epoch.
    used: u64,
}

impl Video {
    /// How many bytes chunk `index` of it holds.
    fn chunk_len(&self, index: u64) -> u64 {
        self.size.saturating_sub(index * CHUNK).min(CHUNK)
    }

    fn bytes(&self) -> u64 {
        self.chunks.iter().map(|&i| self.chunk_len(i)).sum()
    }

    fn valid(&self) -> bool {
        self.size > 0 && self.chunks.iter().all(|&i| i < self.size.div_ceil(CHUNK))
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Index {
    v: u32,
    videos: BTreeMap<u64, Video>,
}

/// What the app does with a range that came: write it or not, and which
/// videos' files to delete first.
#[derive(Clone, Debug, Default, PartialEq, uniffi::Record)]
pub struct VideoCachePlan {
    /// Write the range as its chunk's file.
    pub keep: bool,
    /// Videos whose kept chunks all go (their folders): evicted to stay
    /// under the cap, or this one when it changed or is gone from the Mac.
    pub delete: Vec<u64>,
}

/// A video kept, for the app to clear away files the index doesn't list
/// (left by a write the app was stopped in).
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct CachedVideo {
    pub media: u64,
    pub chunks: Vec<u64>,
}

/// One Mac's cached videos: which chunks are kept, kept under a cap by
/// letting the least recently played videos go, whole.
#[derive(uniffi::Object)]
pub struct VideoCacheIndex {
    index: Mutex<Index>,
    cap: u64,
}

#[uniffi::export]
impl VideoCacheIndex {
    /// The index as the app last wrote it (`encode`), or empty when there's
    /// none or it can't be read (the app then deletes the files it doesn't
    /// list: `videos`). Videos past `cap` go at once, least recently played
    /// first; their files are among those `videos` doesn't list.
    #[uniffi::constructor]
    pub fn new(bytes: Vec<u8>, cap: u64) -> Arc<Self> {
        let index = Self::decode(&bytes).unwrap_or_default();
        let this = Self {
            index: Mutex::new(index),
            cap,
        };
        this.evict(&mut this.lock(), None, 0);
        Arc::new(this)
    }

    /// The bytes to write for the index, as `new` reads them.
    pub fn encode(&self) -> Vec<u8> {
        let mut index = self.lock();
        index.v = INDEX_VERSION;
        serde_json::to_vec(&*index).unwrap_or_default()
    }

    /// The videos kept and their chunks.
    pub fn videos(&self) -> Vec<CachedVideo> {
        self.lock()
            .videos
            .iter()
            .map(|(&media, v)| CachedVideo {
                media,
                chunks: v.chunks.iter().copied().collect(),
            })
            .collect()
    }

    /// Bytes kept, all videos together.
    pub fn total(&self) -> u64 {
        self.lock().videos.values().map(Video::bytes).sum()
    }

    /// The size of the video if chunk `chunk` of it is kept (the app then
    /// reads the chunk's file), and marks the video played at `now`.
    pub fn lookup(&self, media: u64, chunk: u64, now: u64) -> Option<u64> {
        let mut index = self.lock();
        let video = index.videos.get_mut(&media)?;
        if !video.chunks.contains(&chunk) {
            return None;
        }
        video.used = video.used.max(now);
        Some(video.size)
    }

    /// A chunk listed couldn't be read: it's no longer kept.
    pub fn missing(&self, media: u64, chunk: u64) {
        let mut index = self.lock();
        if let Some(video) = index.videos.get_mut(&media) {
            video.chunks.remove(&chunk);
            if video.chunks.is_empty() {
                index.videos.remove(&media);
            }
        }
    }

    /// A range of a video came from the Mac (`ConnectionListener::
    /// media_range`): `len` bytes from `offset` of a file of `size` bytes.
    /// Says whether to keep it, and which videos' files go first; the index
    /// already counts it when `keep` is true. Only whole chunks are kept:
    /// from a chunk's start to the chunk's end or the file's.
    pub fn store(
        &self,
        media: u64,
        offset: u64,
        size: u64,
        len: u64,
        now: u64,
    ) -> Result<VideoCachePlan, CompanionError> {
        let mut index = self.lock();
        let mut plan = VideoCachePlan::default();
        if size == 0 {
            // Gone from the Mac, or unreadable there: nothing of it stays.
            if index.videos.remove(&media).is_some() {
                plan.delete.push(media);
            }
            return Ok(plan);
        }
        let chunk = offset / CHUNK;
        let whole = Video {
            size,
            ..Video::default()
        }
        .chunk_len(chunk);
        if !offset.is_multiple_of(CHUNK) || offset >= size || len != whole {
            return Err(CompanionError::Protocol {
                message: "not a whole chunk of a video".into(),
            });
        }
        if index.videos.get(&media).is_some_and(|v| v.size != size) {
            // The file changed on the Mac: its old chunks don't fit it.
            index.videos.remove(&media);
            plan.delete.push(media);
        }
        if let Some(video) = index.videos.get_mut(&media)
            && video.chunks.contains(&chunk)
        {
            video.used = now;
            return Ok(plan);
        }
        let own = index.videos.get(&media).map_or(0, Video::bytes);
        if own + len > self.cap {
            // This one alone is past the cap: what's kept of it stays.
            return Ok(plan);
        }
        plan.delete.extend(self.evict(&mut index, Some(media), len));
        let video = index.videos.entry(media).or_insert_with(|| Video {
            size,
            ..Video::default()
        });
        video.chunks.insert(chunk);
        video.used = now;
        plan.keep = true;
        Ok(plan)
    }

    /// Videos not played for `max_age` seconds before `now` go; returns
    /// them, for the app to delete their files.
    pub fn expire(&self, now: u64, max_age: u64) -> Vec<u64> {
        let mut index = self.lock();
        let old: Vec<u64> = index
            .videos
            .iter()
            .filter(|(_, v)| now.saturating_sub(v.used) > max_age)
            .map(|(&m, _)| m)
            .collect();
        for m in &old {
            index.videos.remove(m);
        }
        old
    }
}

impl VideoCacheIndex {
    fn lock(&self) -> std::sync::MutexGuard<'_, Index> {
        self.index.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn decode(bytes: &[u8]) -> Option<Index> {
        if bytes.is_empty() || bytes.len() > MAX_INDEX {
            return None;
        }
        let index: Index = serde_json::from_slice(bytes).ok()?;
        (index.v == INDEX_VERSION && index.videos.values().all(Video::valid)).then_some(index)
    }

    /// Lets the least recently played videos go, other than `keeping`,
    /// until `more` bytes fit under the cap; returns those that went.
    fn evict(&self, index: &mut Index, keeping: Option<u64>, more: u64) -> Vec<u64> {
        let mut total: u64 = index.videos.values().map(Video::bytes).sum();
        let mut by_age: Vec<(u64, u64)> = index
            .videos
            .iter()
            .filter(|(m, _)| Some(**m) != keeping)
            .map(|(&m, v)| (v.used, m))
            .collect();
        by_age.sort_unstable();
        let mut gone = Vec::new();
        for (_, m) in by_age {
            if total + more <= self.cap {
                break;
            }
            if let Some(v) = index.videos.remove(&m) {
                total -= v.bytes();
                gone.push(m);
            }
        }
        gone
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIB: u64 = 1 << 20;

    /// Stores every chunk of a video of `size` bytes, as they'd come.
    fn store_all(c: &VideoCacheIndex, media: u64, size: u64, now: u64) -> Vec<VideoCachePlan> {
        (0..size.div_ceil(CHUNK))
            .map(|i| {
                let len = (size - i * CHUNK).min(CHUNK);
                c.store(media, i * CHUNK, size, len, now).unwrap()
            })
            .collect()
    }

    #[test]
    fn a_stored_video_is_found_again_after_the_index_is_written_and_read() {
        let c = VideoCacheIndex::new(Vec::new(), video_cache_cap());
        let size = 3 * CHUNK + 100;
        let plans = store_all(&c, 7, size, 10);
        assert!(plans.iter().all(|p| p.keep && p.delete.is_empty()));
        assert_eq!(c.total(), size);
        for i in 0..4 {
            assert_eq!(c.lookup(7, i, 20), Some(size));
        }
        assert_eq!(c.lookup(7, 4, 20), None);
        assert_eq!(c.lookup(8, 0, 20), None);

        let again = VideoCacheIndex::new(c.encode(), video_cache_cap());
        assert_eq!(again.lookup(7, 3, 30), Some(size));
        assert_eq!(
            again.videos(),
            vec![CachedVideo {
                media: 7,
                chunks: vec![0, 1, 2, 3]
            }]
        );
    }

    #[test]
    fn a_chunk_already_kept_is_not_written_again() {
        let c = VideoCacheIndex::new(Vec::new(), video_cache_cap());
        assert!(c.store(1, 0, CHUNK * 2, CHUNK, 1).unwrap().keep);
        assert_eq!(
            c.store(1, 0, CHUNK * 2, CHUNK, 2).unwrap(),
            VideoCachePlan::default()
        );
        assert_eq!(c.total(), CHUNK);
    }

    #[test]
    fn only_whole_chunks_are_kept() {
        let c = VideoCacheIndex::new(Vec::new(), video_cache_cap());
        // Not at a chunk's start, short of its end, past the file's end.
        assert!(c.store(1, 10, 4 * CHUNK, CHUNK, 1).is_err());
        assert!(c.store(1, 0, 4 * CHUNK, CHUNK - 1, 1).is_err());
        assert!(c.store(1, 4 * CHUNK, 4 * CHUNK, 0, 1).is_err());
        // The last chunk is as long as what's left of the file.
        assert!(c.store(1, 3 * CHUNK, 3 * CHUNK + 5, 5, 1).unwrap().keep);
        assert_eq!(c.total(), 5);
    }

    #[test]
    fn a_video_whose_size_changed_on_the_mac_starts_again() {
        let c = VideoCacheIndex::new(Vec::new(), video_cache_cap());
        store_all(&c, 1, 2 * CHUNK, 1);
        let plan = c.store(1, CHUNK, 3 * CHUNK, CHUNK, 2).unwrap();
        assert_eq!(
            plan,
            VideoCachePlan {
                keep: true,
                delete: vec![1]
            }
        );
        assert_eq!(c.lookup(1, 0, 3), None);
        assert_eq!(c.lookup(1, 1, 3), Some(3 * CHUNK));
        assert_eq!(c.total(), CHUNK);
    }

    #[test]
    fn a_video_gone_from_the_mac_goes_from_the_cache() {
        let c = VideoCacheIndex::new(Vec::new(), video_cache_cap());
        store_all(&c, 1, CHUNK, 1);
        assert_eq!(
            c.store(1, 0, 0, 0, 2).unwrap(),
            VideoCachePlan {
                keep: false,
                delete: vec![1]
            }
        );
        assert_eq!(c.lookup(1, 0, 3), None);
        // Nothing kept: nothing to delete.
        assert_eq!(c.store(2, 0, 0, 0, 2).unwrap(), VideoCachePlan::default());
    }

    #[test]
    fn the_least_recently_played_videos_go_to_stay_under_the_cap() {
        let c = VideoCacheIndex::new(Vec::new(), 4 * MIB);
        store_all(&c, 1, MIB, 1);
        store_all(&c, 2, MIB, 2);
        store_all(&c, 3, MIB, 3);
        // Played again: now the most recent.
        assert!(c.lookup(1, 0, 4).is_some());
        store_all(&c, 4, MIB, 5);
        assert_eq!(c.total(), 4 * MIB);
        // A fifth pushes out the one played longest ago, 2, whole.
        let plans = store_all(&c, 5, MIB, 6);
        assert_eq!(plans[0].delete, vec![2]);
        assert!(plans.iter().all(|p| p.keep));
        assert!(plans[1..].iter().all(|p| p.delete.is_empty()));
        assert_eq!(c.total(), 4 * MIB);
        assert_eq!(c.lookup(2, 0, 7), None);
        assert!(c.lookup(1, 0, 7).is_some());
        assert!(c.lookup(3, 0, 7).is_some());
    }

    #[test]
    fn a_video_bigger_than_the_cap_keeps_what_fits_and_never_evicts_itself() {
        let c = VideoCacheIndex::new(Vec::new(), 2 * MIB);
        store_all(&c, 1, MIB, 1);
        let plans = store_all(&c, 2, 3 * MIB, 2);
        // The other video goes for it, then it stops at the cap.
        assert_eq!(
            plans
                .iter()
                .flat_map(|p| p.delete.clone())
                .collect::<Vec<_>>(),
            vec![1]
        );
        assert_eq!(
            plans.iter().filter(|p| p.keep).count() as u64,
            2 * MIB / CHUNK
        );
        assert_eq!(c.total(), 2 * MIB);
        assert!(c.lookup(2, 0, 3).is_some());
    }

    #[test]
    fn a_smaller_cap_on_reading_evicts_at_once() {
        let c = VideoCacheIndex::new(Vec::new(), 4 * MIB);
        store_all(&c, 1, MIB, 1);
        store_all(&c, 2, MIB, 2);
        let small = VideoCacheIndex::new(c.encode(), MIB);
        assert_eq!(
            small.videos(),
            vec![CachedVideo {
                media: 2,
                chunks: vec![0, 1]
            }]
        );
    }

    #[test]
    fn videos_not_played_for_the_expiry_go() {
        let c = VideoCacheIndex::new(Vec::new(), video_cache_cap());
        store_all(&c, 1, CHUNK, 100);
        store_all(&c, 2, CHUNK, 100);
        assert!(c.lookup(2, 0, 150).is_some());
        assert_eq!(c.expire(160, 30), vec![1]);
        assert_eq!(c.expire(160, 30), Vec::<u64>::new());
        assert!(c.lookup(2, 0, 160).is_some());
    }

    #[test]
    fn a_chunk_that_couldnt_be_read_is_forgotten() {
        let c = VideoCacheIndex::new(Vec::new(), video_cache_cap());
        store_all(&c, 1, 2 * CHUNK, 1);
        c.missing(1, 0);
        assert_eq!(c.lookup(1, 0, 2), None);
        assert!(c.lookup(1, 1, 2).is_some());
        c.missing(1, 1);
        assert!(c.videos().is_empty());
    }

    #[test]
    fn an_index_that_cant_be_read_is_empty() {
        for bytes in [
            b"".to_vec(),
            b"not json".to_vec(),
            br#"{"v":2,"videos":{}}"#.to_vec(),
            // A chunk past the file's end.
            br#"{"v":1,"videos":{"1":{"size":10,"chunks":[1],"used":0}}}"#.to_vec(),
            br#"{"v":1,"videos":{"1":{"size":0,"chunks":[],"used":0}}}"#.to_vec(),
            br#"{"v":1,"videos":{},"more":1}"#.to_vec(),
        ] {
            let c = VideoCacheIndex::new(bytes, video_cache_cap());
            assert!(c.videos().is_empty());
        }
        let ok = br#"{"v":1,"videos":{"1":{"size":10,"chunks":[0],"used":0}}}"#.to_vec();
        assert_eq!(
            VideoCacheIndex::new(ok, video_cache_cap()).lookup(1, 0, 1),
            Some(10)
        );
    }
}
