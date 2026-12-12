//! Rainbow Brackets, an example OxIDE annotator plugin: each pair of
//! brackets gets a color by how deeply it nests, so matching pairs read
//! at a glance.
//!
//! The host hands `annotate` the file's bracket tokens from its syntax
//! tree (the kinds `plugin.toml` asks for), in document order. Brackets
//! inside strings and comments aren't tokens, so they're never colored.
//! The colors are the plugin's own keys (`rainbow-brackets.1` to `.6`),
//! with defaults for dark and light schemes in `plugin.toml`, editable in
//! Settings ▸ Editor ▸ Color Scheme.

// The generated export glue takes the context's fields flattened.
#![allow(clippy::too_many_arguments)]

wit_bindgen::generate!({
    world: "annotator",
    path: "../../wit",
});

use oxide::plugin::types::Token;

/// How many colors the depths cycle through (keys `rainbow-brackets.1`
/// to `.6`).
const LEVELS: usize = 6;

struct RainbowBrackets;

/// What closes an opening token: its trailing brackets mirrored, so a
/// grammar's own openers pair as written (`$(` and `(` with `)`, `${`
/// with `}`, Bash's `$((` and `((` with `))`, `[[` with `]]`). `None` for
/// a token that doesn't open.
fn closer(open: &str) -> Option<String> {
    let tail: String = open
        .chars()
        .rev()
        .take_while(|c| "([{".contains(*c))
        .map(|c| match c {
            '(' => ')',
            '[' => ']',
            _ => '}',
        })
        .collect();
    (!tail.is_empty()).then_some(tail)
}

fn is_closer(kind: &str) -> bool {
    !kind.is_empty() && kind.chars().all(|c| ")]}".contains(c))
}

fn style(depth: usize) -> String {
    format!("rainbow-brackets.{}", depth % LEVELS + 1)
}

fn annotation(t: &Token, depth: usize) -> Annotation {
    Annotation {
        start: t.start,
        end: t.end,
        style: style(depth),
    }
}

/// The pairs' colors: an opening bracket takes the depth it opens at, and
/// its closing bracket the same. A closing bracket that matches nothing
/// open stays uncolored; one that skips over unclosed openings (code being
/// typed) closes them too.
pub fn colors(tokens: &[Token]) -> Vec<Annotation> {
    // What each open bracket waits for.
    let mut open: Vec<String> = Vec::new();
    let mut out = Vec::with_capacity(tokens.len());
    for t in tokens {
        let kind = t.kind.as_str();
        if is_closer(kind) {
            if let Some(at) = open.iter().rposition(|c| c == kind) {
                open.truncate(at);
                out.push(annotation(t, at));
            }
        } else if let Some(close) = closer(kind) {
            out.push(annotation(t, open.len()));
            open.push(close);
        }
    }
    out
}

impl Guest for RainbowBrackets {
    fn annotate(annotator: String, context: AnnotateContext) -> Vec<Annotation> {
        if annotator != "brackets" {
            return Vec::new();
        }
        colors(&context.tokens)
    }
}

export!(RainbowBrackets);

#[cfg(test)]
mod tests {
    use super::*;

    fn token(start: usize, kind: &str) -> Token {
        Token {
            start: start as u32,
            end: (start + kind.len()) as u32,
            kind: kind.into(),
        }
    }

    /// Bash's openers (tree-sitter-bash): `$(` closes with `)` as `(` does,
    /// and `$((` with `))`; each closer goes with its own opener.
    #[test]
    fn a_grammars_own_openers_pair() {
        // (echo $(echo x))
        let t = [
            token(0, "("),
            token(6, "$("),
            token(14, ")"),
            token(15, ")"),
        ];
        let got: Vec<(u32, String)> = colors(&t).into_iter().map(|a| (a.start, a.style)).collect();
        assert_eq!(
            got,
            [
                (0, "rainbow-brackets.1".into()),
                (6, "rainbow-brackets.2".into()),
                (14, "rainbow-brackets.2".into()),
                (15, "rainbow-brackets.1".into()),
            ]
        );
        // $(( (1) )) and [[ ]]
        let t = [
            token(0, "$(("),
            token(4, "("),
            token(6, ")"),
            token(8, "))"),
        ];
        let d: Vec<String> = colors(&t).into_iter().map(|a| a.style).collect();
        assert_eq!(d[0], d[3]);
        assert_eq!(d[1], d[2]);
        assert_ne!(d[0], d[1]);
        assert_eq!(closer("[["), Some("]]".into()));
        assert_eq!(closer("ident"), None);
    }

    fn tokens(text: &str) -> Vec<Token> {
        text.char_indices()
            .filter(|(_, c)| "()[]{}".contains(*c))
            .map(|(i, c)| Token {
                start: i as u32,
                end: i as u32 + 1,
                kind: c.to_string(),
            })
            .collect()
    }

    fn depths(text: &str) -> Vec<(u32, String)> {
        colors(&tokens(text))
            .into_iter()
            .map(|a| (a.start, a.style))
            .collect()
    }

    #[test]
    fn pairs_share_their_depth() {
        let d = depths("f(a[b{c}])");
        let s: Vec<&str> = d.iter().map(|(_, s)| s.as_str()).collect();
        assert_eq!(
            s,
            [
                "rainbow-brackets.1",
                "rainbow-brackets.2",
                "rainbow-brackets.3",
                "rainbow-brackets.3",
                "rainbow-brackets.2",
                "rainbow-brackets.1",
            ]
        );
    }

    #[test]
    fn depths_cycle_and_strays_stay_plain() {
        let deep = "(((((((x)))))))";
        assert_eq!(depths(deep)[6].1, "rainbow-brackets.1");
        // A stray `)` is left alone; `]` closes the `(` it skips over.
        let d = depths(") [ ( ]");
        assert_eq!(d.iter().map(|(at, _)| *at).collect::<Vec<_>>(), [2, 4, 6]);
        assert_eq!(d[2].1, d[0].1);
    }
}
