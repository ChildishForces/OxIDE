//! What a query needs of a file: the trigrams any match must contain, as
//! an AND/OR tree (after Russ Cox's "Regular Expression Matching with a
//! Trigram Index", simplified).
//!
//! The query is parsed with `regex-syntax` (plain text escaped first), and
//! each part is summarised by the exact strings it can match, while there
//! are few of them, else by a query on its own. A concatenation of exact
//! parts is their product; an alternation, their union. Exact sets turn
//! into "any of these strings" over their trigrams. Repeats that may be
//! absent, wide classes and the like need nothing: they narrow nothing.
//!
//! Trigrams are case folded (ASCII), so a case-sensitive query asks for
//! its folded text: still a superset.

use std::collections::BTreeSet;

use regex_syntax::hir::{Class, Hir, HirKind};

use crate::grams::{Gram, of_str};

/// Which files can match.
#[derive(Clone, Debug, PartialEq)]
pub enum Q {
    /// Any file (nothing to narrow by).
    All,
    /// Files with every one of these trigrams.
    Grams(Vec<Gram>),
    And(Vec<Q>),
    Or(Vec<Q>),
}

/// At most this many exact strings per part, each at most this long.
const MAX_SET: usize = 32;
const MAX_LEN: usize = 64;
/// A class of at most this many characters is spelled out.
const MAX_CLASS: usize = 6;

/// The plan for a query: `pattern` as typed (a regex if `regex`), case
/// sensitive or not.
pub fn plan(pattern: &str, regex: bool, case_sensitive: bool) -> Q {
    let text = if regex {
        pattern.to_string()
    } else {
        regex_syntax::escape(pattern)
    };
    let Ok(hir) = regex_syntax::ParserBuilder::new()
        .case_insensitive(!case_sensitive)
        .build()
        .parse(&text)
    else {
        return Q::All;
    };
    simplify(to_q(analyze(&hir)))
}

/// A part: the exact strings it matches (if few), else what it needs.
struct Info {
    exact: Option<BTreeSet<Vec<u8>>>,
    q: Q,
}

fn exact(set: BTreeSet<Vec<u8>>) -> Info {
    Info {
        exact: Some(set),
        q: Q::All,
    }
}

fn empty() -> Info {
    exact([Vec::new()].into())
}

fn anything() -> Info {
    Info {
        exact: None,
        q: Q::All,
    }
}

/// Lower-case ASCII, as the index does.
fn fold(s: &[u8]) -> Vec<u8> {
    s.to_ascii_lowercase()
}

fn analyze(h: &Hir) -> Info {
    match h.kind() {
        HirKind::Empty | HirKind::Look(_) => empty(),
        HirKind::Literal(l) => exact([fold(&l.0)].into()),
        HirKind::Class(Class::Unicode(c)) => {
            let n: u32 = c
                .ranges()
                .iter()
                .map(|r| r.end() as u32 - r.start() as u32 + 1)
                .sum();
            if n as usize > MAX_CLASS {
                return anything();
            }
            let mut set = BTreeSet::new();
            for r in c.ranges() {
                for ch in r.start()..=r.end() {
                    let mut b = [0; 4];
                    set.insert(fold(ch.encode_utf8(&mut b).as_bytes()));
                }
            }
            exact(set)
        }
        HirKind::Class(Class::Bytes(c)) => {
            let n: usize = c
                .ranges()
                .iter()
                .map(|r| (r.end() - r.start()) as usize + 1)
                .sum();
            if n > MAX_CLASS {
                return anything();
            }
            let set = c
                .ranges()
                .iter()
                .flat_map(|r| r.start()..=r.end())
                .map(|b| vec![b.to_ascii_lowercase()])
                .collect();
            exact(set)
        }
        HirKind::Capture(c) => analyze(&c.sub),
        HirKind::Repetition(r) => {
            let sub = analyze(&r.sub);
            match (r.min, r.max) {
                (1, Some(1)) => sub,
                // Optional: it or nothing.
                (0, Some(1)) => match sub.exact {
                    Some(mut set) => {
                        set.insert(Vec::new());
                        exact(set)
                    }
                    None => anything(),
                },
                (0, _) => anything(),
                // At least once: what one needs.
                _ => Info {
                    exact: None,
                    q: to_q(sub),
                },
            }
        }
        HirKind::Concat(parts) => {
            // The run of exact parts so far (their product), and what the
            // parts before it need.
            let mut run: BTreeSet<Vec<u8>> = [Vec::new()].into();
            let mut needs = Vec::new();
            let mut all_exact = true;
            for p in parts {
                let i = analyze(p);
                match i.exact {
                    Some(set) => {
                        let fits = run.len() * set.len() <= MAX_SET
                            && run.iter().map(Vec::len).max().unwrap_or(0)
                                + set.iter().map(Vec::len).max().unwrap_or(0)
                                <= MAX_LEN;
                        if fits {
                            run = run
                                .iter()
                                .flat_map(|a| {
                                    set.iter().map(move |b| {
                                        let mut s = a.clone();
                                        s.extend_from_slice(b);
                                        s
                                    })
                                })
                                .collect();
                        } else {
                            all_exact = false;
                            needs.push(to_q(exact(std::mem::replace(&mut run, set))));
                        }
                    }
                    None => {
                        all_exact = false;
                        needs.push(to_q(exact(std::mem::replace(
                            &mut run,
                            [Vec::new()].into(),
                        ))));
                        needs.push(i.q);
                    }
                }
            }
            if all_exact {
                exact(run)
            } else {
                needs.push(to_q(exact(run)));
                Info {
                    exact: None,
                    q: Q::And(needs),
                }
            }
        }
        HirKind::Alternation(alts) => {
            let infos: Vec<Info> = alts.iter().map(analyze).collect();
            if infos.iter().all(|i| i.exact.is_some()) {
                let set: BTreeSet<Vec<u8>> = infos
                    .iter()
                    .flat_map(|i| i.exact.clone().unwrap())
                    .collect();
                if set.len() <= MAX_SET {
                    return exact(set);
                }
            }
            Info {
                exact: None,
                q: Q::Or(infos.into_iter().map(to_q).collect()),
            }
        }
    }
}

/// What a part needs: its exact strings' trigrams (any one string's
/// all), or its query.
fn to_q(i: Info) -> Q {
    match i.exact {
        Some(set) => {
            let mut alts = Vec::new();
            for s in set {
                if s.len() < 3 {
                    return Q::All;
                }
                let mut g: Vec<Gram> = of_str(&s).collect();
                g.sort_unstable();
                g.dedup();
                alts.push(Q::Grams(g));
            }
            Q::Or(alts)
        }
        None => i.q,
    }
}

/// Flatten nested ANDs and ORs and drop what doesn't narrow.
fn simplify(q: Q) -> Q {
    match q {
        Q::And(parts) => {
            let mut grams = Vec::new();
            let mut rest = Vec::new();
            for p in parts.into_iter().map(simplify) {
                match p {
                    Q::All => {}
                    Q::Grams(g) => grams.extend(g),
                    Q::And(more) => rest.extend(more),
                    other => rest.push(other),
                }
            }
            grams.sort_unstable();
            grams.dedup();
            if !grams.is_empty() {
                rest.insert(0, Q::Grams(grams));
            }
            match rest.len() {
                0 => Q::All,
                1 => rest.pop().unwrap(),
                _ => Q::And(rest),
            }
        }
        Q::Or(parts) => {
            let mut out = Vec::new();
            for p in parts.into_iter().map(simplify) {
                match p {
                    Q::All => return Q::All,
                    Q::Or(more) => out.extend(more),
                    other => out.push(other),
                }
            }
            out.dedup();
            match out.len() {
                0 => Q::All,
                1 => out.pop().unwrap(),
                _ => Q::Or(out),
            }
        }
        Q::Grams(g) if g.is_empty() => Q::All,
        other => other,
    }
}

/// Does a file with `grams` (sorted) meet `q`?
pub fn meets(q: &Q, grams: &[Gram]) -> bool {
    match q {
        Q::All => true,
        Q::Grams(g) => g.iter().all(|x| grams.binary_search(x).is_ok()),
        Q::And(parts) => parts.iter().all(|p| meets(p, grams)),
        Q::Or(parts) => parts.iter().any(|p| meets(p, grams)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grams::gram;

    fn g(s: &str) -> Vec<Gram> {
        let mut v: Vec<Gram> = of_str(s.as_bytes()).collect();
        v.sort();
        v.dedup();
        v
    }

    fn tri(s: &str) -> Gram {
        let b = s.as_bytes();
        gram(b[0], b[1], b[2])
    }

    #[test]
    fn plain_text_needs_its_trigrams() {
        assert_eq!(plan("fetch", false, true), Q::Grams(g("fetch")));
        assert_eq!(plan("Fetch", false, true), Q::Grams(g("fetch")), "folded");
        assert_eq!(plan("ab", false, true), Q::All, "too short");
        assert_eq!(
            plan("a.b(c)", false, true),
            Q::Grams(g("a.b(c)")),
            "escaped"
        );
    }

    #[test]
    fn case_insensitive_text_allows_unicode_folds() {
        // `k` also matches the Kelvin sign: either spelling will do.
        match plan("kit", false, false) {
            Q::Or(alts) => {
                assert!(alts.contains(&Q::Grams(g("kit"))));
                assert_eq!(alts.len(), 2);
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(plan("fetch", false, false), Q::Grams(g("fetch")));
    }

    #[test]
    fn regexes_need_their_literal_parts() {
        // Concatenation around a wide class: each side's trigrams.
        assert_eq!(
            plan(r"fn \w+_damage", true, true),
            Q::Grams({
                let mut v = g("fn ");
                v.extend(g("_damage"));
                v.sort();
                v.dedup();
                v
            })
        );
        // Alternation: either.
        assert_eq!(
            plan("fetch|store", true, true),
            Q::Or(vec![Q::Grams(g("fetch")), Q::Grams(g("store"))])
        );
        // A small class spells out.
        assert_eq!(
            plan("ab[cd]e", true, true),
            Q::Or(vec![Q::Grams(g("abce")), Q::Grams(g("abde"))])
        );
        // Optional parts, `\w+` and friends narrow nothing.
        assert_eq!(plan(r"\w+", true, true), Q::All);
        assert_eq!(plan("x*", true, true), Q::All);
        assert_eq!(
            plan("(foo)?bar", true, true),
            Q::Or(vec![Q::Grams(g("bar")), Q::Grams(g("foobar"))]),
            "with or without the optional part"
        );
        assert_eq!(
            plan("ab+cd", true, true),
            Q::All,
            "no three known bytes in a row"
        );
        // Whole words wrap it in `\b`: no change.
        assert_eq!(plan(r"\bfetch\b", true, true), Q::Grams(g("fetch")));
        // A bad pattern narrows nothing (the search reports it).
        assert_eq!(plan("(", true, true), Q::All);
        assert!(meets(&Q::Grams(vec![tri("fet")]), &g("fetch")));
    }
}
