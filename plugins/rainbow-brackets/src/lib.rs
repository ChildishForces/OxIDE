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

fn closes(open: &str, close: &str) -> bool {
    matches!((open, close), ("(", ")") | ("[", "]") | ("{", "}"))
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
    let mut open: Vec<&str> = Vec::new();
    let mut out = Vec::with_capacity(tokens.len());
    for t in tokens {
        match t.kind.as_str() {
            "(" | "[" | "{" => {
                out.push(annotation(t, open.len()));
                open.push(t.kind.as_str());
            }
            close @ (")" | "]" | "}") => {
                if let Some(at) = open.iter().rposition(|o| closes(o, close)) {
                    open.truncate(at);
                    out.push(annotation(t, at));
                }
            }
            _ => {}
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
