//! An error's related places at the caret (S21, L98): the places a
//! language server names for a problem (`relatedInformation`) drawn in its
//! file while the caret is on it, each with what the server says of it and
//! a bracket in the margin from the first to the last. For a borrow error
//! that's the borrow's lifetime: where it's borrowed, the conflicting use,
//! where it's used later (RustRover's lifetime visualisation).
//!
//! The caret may be on the problem itself or on one of its places: servers
//! that also report each place as a hint pointing back (rust-analyzer does)
//! lead to the problem they belong to.

use std::path::Path;

use oxide_lsp::{Diagnostic, Range, Severity};

/// A place to mark: its range (UTF-16, as the server's), its label, and
/// whether it's the problem's own.
pub type Mark = (Range, String, bool);

fn contains(r: &Range, at: (u32, u32)) -> bool {
    let p = |q: &oxide_lsp::Position| (q.line, q.character);
    p(&r.start) <= at && at <= p(&r.end)
}

/// The marks for the caret at `at` in the file `path`, whose problems are
/// `diags` (none when it's on no problem with places in this file).
pub fn marks(diags: &[Diagnostic], at: (u32, u32), path: &Path) -> Vec<Mark> {
    let here = |d: &&Diagnostic| d.related.iter().any(|r| r.path == path);
    // The problem under the caret with places, errors first.
    let mut on: Vec<&Diagnostic> = diags
        .iter()
        .filter(|d| contains(&d.range, at))
        .filter(here)
        .collect();
    on.sort_by_key(|d| match d.severity {
        Severity::Error => 0,
        Severity::Warning => 1,
        _ => 2,
    });
    let Some(mut d) = on.first().copied() else {
        return Vec::new();
    };
    // A place reported as a hint of its own: the problem it points to.
    if !matches!(d.severity, Severity::Error | Severity::Warning)
        && let Some(primary) = d.related.iter().find_map(|r| {
            diags.iter().find(|p| {
                p.range == r.range
                    && r.path == path
                    && matches!(p.severity, Severity::Error | Severity::Warning)
                    && p.related.iter().any(|q| q.path == path)
            })
        })
    {
        d = primary;
    }
    let mut out: Vec<Mark> = vec![(d.range, String::new(), true)];
    for r in d.related.iter().filter(|r| r.path == path) {
        if r.range == d.range {
            // The problem's own place, labelled.
            out[0].1 = r.message.clone();
        } else {
            out.push((r.range, r.message.clone(), false));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxide_lsp::{Position, Related};

    fn r(l0: u32, c0: u32, l1: u32, c1: u32) -> Range {
        Range {
            start: Position {
                line: l0,
                character: c0,
            },
            end: Position {
                line: l1,
                character: c1,
            },
        }
    }

    fn diag(range: Range, severity: Severity, msg: &str, related: Vec<Related>) -> Diagnostic {
        Diagnostic {
            range,
            severity,
            message: msg.into(),
            code: None,
            source: None,
            data: None,
            unnecessary: false,
            deprecated: false,
            href: None,
            related,
        }
    }

    /// rustc's E0502 as rust-analyzer sends it: the error at the mutable
    /// borrow with the other places related, and each place as a hint
    /// pointing back.
    #[test]
    fn a_borrow_and_its_uses() {
        let file = Path::new("/p/src/main.rs");
        let rel = |range, m: &str| Related {
            path: file.into(),
            range,
            message: m.into(),
        };
        let (borrow, push, later) = (r(2, 12, 2, 14), r(3, 4, 3, 13), r(4, 19, 4, 24));
        let diags = vec![
            diag(
                push,
                Severity::Error,
                "cannot borrow `v` as mutable because it is also borrowed as immutable",
                vec![
                    rel(borrow, "immutable borrow occurs here"),
                    rel(later, "immutable borrow later used here"),
                ],
            ),
            diag(
                borrow,
                Severity::Hint,
                "immutable borrow occurs here",
                vec![rel(push, "original diagnostic")],
            ),
            diag(r(9, 0, 9, 3), Severity::Warning, "unused", Vec::new()),
        ];
        let want = vec![
            (push, String::new(), true),
            (borrow, "immutable borrow occurs here".to_string(), false),
            (later, "immutable borrow later used here".to_string(), false),
        ];
        // On the error, and on a place: the same picture.
        assert_eq!(marks(&diags, (3, 6), file), want);
        assert_eq!(marks(&diags, (2, 13), file), want);
        // On a problem without places, or nothing: none.
        assert!(marks(&diags, (9, 1), file).is_empty());
        assert!(marks(&diags, (6, 0), file).is_empty());
        // Places in another file aren't drawn here.
        assert!(marks(&diags, (3, 6), Path::new("/p/src/lib.rs")).is_empty());
    }
}
