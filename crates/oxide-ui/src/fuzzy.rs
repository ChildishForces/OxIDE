//! Fuzzy matching for search popups (D-081), in the spirit of IntelliJ's
//! `MinusculeMatcher`: the query's characters must appear in order, and
//! matches are ranked by *where* they land.
//!
//! - Case-insensitive, but a query capital matching a capital scores more.
//! - Word starts score most: the text's start, after a separator
//!   (`_ - . / \ : space`), a lowercase→uppercase camel hump, or a
//!   letter↔digit change. So `se` finds **S**earch**E**verywhere and `gtf`
//!   finds **g**o_**t**o_**f**ile.
//! - Runs of consecutive matches score more; skipped characters cost a
//!   little; shorter texts win ties.
//!
//! The best alignment is found by dynamic programming over (text, query)
//! positions, O(text × query), after a cheap in-order check rejects most
//! texts.

use std::ops::Range;

/// A successful match: higher `score` is better; `ranges` are the matched
/// bytes of the text (merged into runs) for highlighting.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FuzzyMatch {
    pub score: i32,
    pub ranges: Vec<Range<usize>>,
}

const WORD_START: i32 = 16;
const FIRST_CHAR: i32 = 8;
const CONSECUTIVE: i32 = 6;
const CASE: i32 = 1;
const MATCH: i32 = 1;
const GAP: i32 = 1;

fn is_separator(c: char) -> bool {
    matches!(c, '_' | '-' | '.' | '/' | '\\' | ':' | ' ')
}

/// Match `query` against `text`. An empty query matches nothing.
pub fn fuzzy_match(text: &str, query: &str) -> Option<FuzzyMatch> {
    let lower = |c: char| {
        if c.is_ascii() {
            c.to_ascii_lowercase()
        } else {
            c.to_lowercase().next().unwrap_or(c)
        }
    };
    let q: Vec<char> = query.chars().collect();
    if q.is_empty() {
        return None;
    }
    let ql: Vec<char> = q.iter().map(|&c| lower(c)).collect();
    // In order at all? (Most texts fail here; no allocation.)
    let mut j = 0;
    for c in text.chars() {
        if lower(c) == ql[j] {
            j += 1;
            if j == ql.len() {
                break;
            }
        }
    }
    if j < ql.len() {
        return None;
    }
    let t: Vec<(usize, char)> = text.char_indices().collect();
    let (n, m) = (t.len(), q.len());
    // Bonus for matching at each text position.
    let bonus: Vec<i32> = (0..n)
        .map(|i| {
            let c = t[i].1;
            let prev = i.checked_sub(1).map(|p| t[p].1);
            match prev {
                None => WORD_START + FIRST_CHAR,
                Some(p) if is_separator(p) => WORD_START,
                Some(p) if p.is_lowercase() && c.is_uppercase() => WORD_START,
                Some(p) if p.is_alphabetic() != c.is_alphabetic() && !is_separator(c) => {
                    WORD_START / 2
                }
                _ => 0,
            }
        })
        .collect();
    // best[j][i]: best score with q[..=j] matched and q[j] at text i.
    // from[j][i]: where q[j-1] matched on that best path.
    const NONE: i32 = i32::MIN / 2;
    // Flat (m × n) tables: best[j * n + i].
    let mut best = vec![NONE; n * m];
    let mut from = vec![u32::MAX; n * m];
    let at = |j: usize, i: usize| j * n + i;
    for j in 0..m {
        // Running best of (best[j-1][k] + GAP * k) for k < i, so a jump
        // from k to i costs GAP per skipped character.
        let mut run: (i32, usize) = (NONE, usize::MAX);
        for i in 0..n {
            if j > 0 && i > 0 {
                let k = i - 1;
                let v = best[at(j - 1, k)];
                if v > NONE && v + GAP * k as i32 > run.0 {
                    run = (v + GAP * k as i32, k);
                }
            }
            let c = t[i].1;
            if lower(c) != ql[j] {
                continue;
            }
            let here = MATCH
                + bonus[i]
                + if c == q[j] && c.is_uppercase() {
                    CASE
                } else {
                    0
                };
            if j == 0 {
                // Characters skipped before the first match cost a little.
                best[at(0, i)] = here - (i as i32).min(8);
                continue;
            }
            // Jump from an earlier match…
            let mut v = NONE;
            let mut f = usize::MAX;
            if run.0 > NONE {
                v = run.0 - GAP * (i as i32 - 1) + here;
                f = run.1;
            }
            // …or continue a run.
            if i > 0 && best[at(j - 1, i - 1)] > NONE {
                let c2 = best[at(j - 1, i - 1)] + here + CONSECUTIVE;
                if c2 >= v {
                    v = c2;
                    f = i - 1;
                }
            }
            if f != usize::MAX {
                best[at(j, i)] = v;
                from[at(j, i)] = f as u32;
            }
        }
    }
    let (mut i, score) = (0..n)
        .map(|i| (i, best[at(m - 1, i)]))
        .max_by_key(|&(i, s)| (s, std::cmp::Reverse(i)))?;
    if score <= NONE {
        return None;
    }
    // Walk back to collect positions.
    let mut positions = vec![0; m];
    for j in (0..m).rev() {
        positions[j] = i;
        if j > 0 {
            i = from[at(j, i)] as usize;
        }
    }
    let byte_end = |i: usize| t.get(i + 1).map_or(text.len(), |&(b, _)| b);
    let mut ranges: Vec<Range<usize>> = Vec::new();
    for p in positions {
        let (b, e) = (t[p].0, byte_end(p));
        match ranges.last_mut() {
            Some(r) if r.end == b => r.end = e,
            _ => ranges.push(b..e),
        }
    }
    // Shorter texts win ties.
    Some(FuzzyMatch {
        score: score * 4 - n as i32,
        ranges,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ranges(text: &str, q: &str) -> Vec<String> {
        let m = fuzzy_match(text, q).unwrap();
        m.ranges
            .iter()
            .map(|r| text[r.clone()].to_string())
            .collect()
    }

    #[test]
    fn matches_in_order_case_insensitively() {
        assert!(fuzzy_match("SearchEverywhere", "sev").is_some());
        assert!(fuzzy_match("SearchEverywhere", "ves").is_none());
        assert!(fuzzy_match("abc", "").is_none());
        assert!(fuzzy_match("ab", "abc").is_none());
    }

    #[test]
    fn prefers_word_starts_and_humps() {
        assert_eq!(ranges("SearchEverywhere", "se"), ["S", "E"]);
        assert_eq!(ranges("go_to_file.rs", "gtf"), ["g", "t", "f"]);
        assert_eq!(ranges("src/routes/todos.rs", "todos"), ["todos"]);
    }

    #[test]
    fn ranks_better_matches_higher() {
        let s = |t: &str, q: &str| fuzzy_match(t, q).unwrap().score;
        // A word-start run beats scattered letters.
        assert!(s("main.rs", "main") > s("domain_index.rs", "main"));
        // Humps beat mid-word.
        assert!(s("SearchEverywhere.rs", "se") > s("reserve.rs", "se"));
        // Ties go to the shorter text.
        assert!(s("lib.rs", "lib") > s("library.rs", "lib"));
        // A prefix beats the same letters later on.
        assert!(s("state.rs", "st") > s("test.rs", "st"));
    }

    #[test]
    fn handles_non_ascii() {
        assert_eq!(ranges("日本語_file", "f"), ["f"]);
        assert_eq!(ranges("Größe", "gr"), ["Gr"]);
    }
}
