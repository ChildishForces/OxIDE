//! Trigrams: three bytes of text, ASCII letters folded to lower case, as
//! one `u32`. A search is line by line, so none spans a line break.

pub type Gram = u32;

/// The trigram of three bytes (folded).
pub fn gram(a: u8, b: u8, c: u8) -> Gram {
    ((a.to_ascii_lowercase() as u32) << 16)
        | ((b.to_ascii_lowercase() as u32) << 8)
        | c.to_ascii_lowercase() as u32
}

/// Every trigram of `s` (folded), in order, repeats included.
pub fn of_str(s: &[u8]) -> impl Iterator<Item = Gram> + '_ {
    s.windows(3)
        .filter(|w| !w.contains(&b'\n') && !w.contains(&b'\r'))
        .map(|w| gram(w[0], w[1], w[2]))
}

/// A reusable set of trigrams seen (2²⁴ bits, cleared after each use), so
/// a file's distinct trigrams cost no hashing.
pub struct Scratch {
    bits: Vec<u64>,
    touched: Vec<Gram>,
}

impl Default for Scratch {
    fn default() -> Self {
        Self {
            bits: vec![0; (1 << 24) / 64],
            touched: Vec::new(),
        }
    }
}

impl Scratch {
    /// `text`'s distinct trigrams, sorted.
    pub fn distinct(&mut self, text: &[u8]) -> Vec<Gram> {
        for g in of_str(text) {
            let (w, b) = ((g >> 6) as usize, g & 63);
            if self.bits[w] & (1 << b) == 0 {
                self.bits[w] |= 1 << b;
                self.touched.push(g);
            }
        }
        let mut out = std::mem::take(&mut self.touched);
        for &g in &out {
            self.bits[(g >> 6) as usize] = 0;
        }
        out.sort_unstable();
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distinct_folded_trigrams_not_across_lines() {
        let mut s = Scratch::default();
        let g = s.distinct(b"Fetch fetch\nab");
        let want: Vec<Gram> = {
            let mut v: Vec<Gram> = ["fet", "etc", "tch", "ch ", "h f", " fe"]
                .iter()
                .map(|t| {
                    let b = t.as_bytes();
                    gram(b[0], b[1], b[2])
                })
                .collect();
            v.sort();
            v
        };
        assert_eq!(
            g, want,
            "case folded, repeats once, none across the line break"
        );
        // The scratch set is clear again.
        assert_eq!(s.distinct(b"ab"), Vec::<Gram>::new());
        assert_eq!(s.distinct(b"fet").len(), 1);
    }
}
