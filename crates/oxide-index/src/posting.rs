//! A trigram's files: ascending ids, each stored as the varint of its
//! distance from the one before (the first from 0). Common trigrams'
//! lists are dense, so most ids take one byte.

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Posting {
    pub bytes: Vec<u8>,
    pub last: u32,
    pub len: u32,
}

fn put(out: &mut Vec<u8>, mut v: u32) {
    while v >= 0x80 {
        out.push(v as u8 | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

/// The varint at `at`, and the byte after it.
fn get(bytes: &[u8], mut at: usize) -> (u32, usize) {
    let (mut v, mut shift) = (0u32, 0);
    loop {
        let b = bytes[at];
        at += 1;
        v |= ((b & 0x7f) as u32) << shift;
        if b < 0x80 {
            return (v, at);
        }
        shift += 7;
    }
}

impl Posting {
    pub fn from_ids(ids: impl IntoIterator<Item = u32>) -> Self {
        let mut p = Self::default();
        for id in ids {
            p.push(id);
        }
        p
    }

    /// Add `id`, greater than every id so far.
    pub fn push(&mut self, id: u32) {
        debug_assert!(self.len == 0 || id > self.last);
        put(
            &mut self.bytes,
            if self.len == 0 { id } else { id - self.last },
        );
        self.last = id;
        self.len += 1;
    }

    pub fn iter(&self) -> impl Iterator<Item = u32> + '_ {
        let mut at = 0;
        let mut prev = 0u32;
        std::iter::from_fn(move || {
            (at < self.bytes.len()).then(|| {
                let (d, next) = get(&self.bytes, at);
                at = next;
                prev += d;
                prev
            })
        })
    }

    /// Add `other`'s ids, all greater than this one's.
    pub fn append(&mut self, other: &Posting) {
        if other.len == 0 {
            return;
        }
        if self.len == 0 {
            *self = other.clone();
            return;
        }
        let (first, rest) = get(&other.bytes, 0);
        debug_assert!(first > self.last);
        put(&mut self.bytes, first - self.last);
        self.bytes.extend_from_slice(&other.bytes[rest..]);
        self.last = other.last;
        self.len += other.len;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_round_trip_and_lists_join() {
        let ids = [0u32, 1, 5, 200, 70_000, 4_000_000_000];
        let p = Posting::from_ids(ids);
        assert_eq!(p.iter().collect::<Vec<_>>(), ids);
        assert_eq!(
            p.bytes.len(),
            1 + 1 + 1 + 2 + 3 + 5,
            "small gaps, small ids"
        );
        let mut a = Posting::from_ids([3, 9]);
        a.append(&Posting::from_ids([10, 300]));
        a.append(&Posting::default());
        assert_eq!(a.iter().collect::<Vec<_>>(), [3, 9, 10, 300]);
        assert_eq!((a.len, a.last), (4, 300));
        let mut e = Posting::default();
        e.append(&Posting::from_ids([7]));
        assert_eq!(e.iter().collect::<Vec<_>>(), [7]);
    }
}
