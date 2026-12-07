//! The documentation's code, coloured for the website (D-1046): each page's
//! fenced code blocks as tokens, by the grammar its fence names, coloured as
//! the Documentation window colours them, in the Light and the Dark theme.
//!
//! The export (`oxide docs export`) adds to each page `"code"`, its fenced
//! blocks in order (`null` for one no grammar answers to, such as `text`):
//!
//! ```json
//! { "lang": "wit", "lines": [[["interface", "s1"], [" lang ", null], …], …] }
//! ```
//!
//! and to the export `"code_styles"`, each class's look in either theme:
//!
//! ```json
//! { "s1": { "light": { "color": "#0033b3", "bold": true }, "dark": { "color": "#cc7832" } } }
//! ```
//!
//! and `"code_text"`, plain code's colour (the editor's text) in either.
//!
//! A token's class is the pair of looks it has in the two themes, so the
//! site shows exactly the IDE's colours whichever theme it shows.

use std::collections::HashMap;
use std::ops::Range;

use pulldown_cmark::{CodeBlockKind, Event, Parser, Tag, TagEnd};
use serde_json::{Value, json};

use crate::syntax::Syntax;
use crate::syntax_theme::{Highlight, layer_styles_in};

/// The fenced code blocks of a page's Markdown, in order: (language as the
/// fence writes it, the code). Indented blocks aren't fenced: they have no
/// language and aren't listed.
pub fn fenced_blocks(markdown: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut current: Option<(String, String)> = None;
    for e in Parser::new(markdown) {
        match e {
            Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(info))) => {
                let lang = info.split_whitespace().next().unwrap_or("").to_string();
                current = Some((lang, String::new()));
            }
            Event::Text(t) => {
                if let Some((_, code)) = &mut current {
                    code.push_str(&t);
                }
            }
            Event::End(TagEnd::CodeBlock) => {
                if let Some(block) = current.take() {
                    out.push(block);
                }
            }
            _ => {}
        }
    }
    out
}

/// A look as the site writes it.
fn look(h: &Highlight) -> Value {
    let mut m = serde_json::Map::new();
    if let Some(c) = h.color {
        let v = |x: f32| (x.clamp(0.0, 1.0) * 255.0).round() as u8;
        m.insert(
            "color".into(),
            json!(format!("#{:02x}{:02x}{:02x}", v(c.r), v(c.g), v(c.b))),
        );
    }
    for (k, on) in [
        ("bold", h.bold),
        ("italic", h.italic),
        ("underline", h.underline),
        ("strikethrough", h.strikethrough),
    ] {
        if on {
            m.insert(k.into(), json!(true));
        }
    }
    Value::Object(m)
}

/// The look covering byte `at` of a line, if any.
fn at(spans: &[(Range<usize>, Highlight)], at: usize) -> Option<&Highlight> {
    spans
        .iter()
        .rev()
        .find(|(r, _)| r.start <= at && at < r.end)
        .map(|(_, h)| h)
}

/// Classes, each a pair of looks (light, dark), numbered as they're met.
#[derive(Default)]
pub struct Styles {
    by_pair: HashMap<String, String>,
    table: serde_json::Map<String, Value>,
}

impl Styles {
    /// The class for a token's looks; `None` for one plain in both.
    fn class(&mut self, light: Option<&Highlight>, dark: Option<&Highlight>) -> Option<String> {
        let (l, d) = (light.map(look), dark.map(look));
        let plain = |v: &Option<Value>| {
            v.as_ref()
                .is_none_or(|v| v.as_object().is_some_and(|m| m.is_empty()))
        };
        if plain(&l) && plain(&d) {
            return None;
        }
        let (l, d) = (l.unwrap_or(json!({})), d.unwrap_or(json!({})));
        let key = format!("{l}|{d}");
        if let Some(c) = self.by_pair.get(&key) {
            return Some(c.clone());
        }
        let class = format!("s{}", self.table.len() + 1);
        self.table
            .insert(class.clone(), json!({ "light": l, "dark": d }));
        self.by_pair.insert(key, class.clone());
        Some(class)
    }

    pub fn into_json(self) -> Value {
        Value::Object(self.table)
    }
}

/// A block's lines as tokens: `[[text, class or null], …]` a line, cut
/// wherever either theme's look changes. `None` if no grammar answers to
/// `lang`.
pub fn tokens(
    syntax: &Syntax,
    styles: &mut Styles,
    themes: (&oxide_ui::theme::Theme, &oxide_ui::theme::Theme),
    lang: &str,
    code: &str,
) -> Option<Value> {
    if lang.is_empty() {
        return None;
    }
    let (layers, rows) = syntax.snippet_layers(lang, code)?;
    let light = layer_styles_in(themes.0, layers.clone(), rows);
    let dark = layer_styles_in(themes.1, layers, rows);
    let text = code.strip_suffix('\n').unwrap_or(code);
    let mut lines = Vec::new();
    for (i, line) in text.split('\n').enumerate() {
        let (l, d) = (
            light.get(i).map_or(&[][..], Vec::as_slice),
            dark.get(i).map_or(&[][..], Vec::as_slice),
        );
        // Where a look starts or ends, in either theme.
        let mut cuts: Vec<usize> = vec![0, line.len()];
        for (r, _) in l.iter().chain(d) {
            cuts.extend([r.start.min(line.len()), r.end.min(line.len())]);
        }
        cuts.sort_unstable();
        cuts.dedup();
        let mut row: Vec<(String, Option<String>)> = Vec::new();
        for w in cuts.windows(2) {
            let (a, b) = (w[0], w[1]);
            if a >= b || !line.is_char_boundary(a) || !line.is_char_boundary(b) {
                continue;
            }
            let class = styles.class(at(l, a), at(d, a));
            match row.last_mut() {
                Some((t, c)) if *c == class => t.push_str(&line[a..b]),
                _ => row.push((line[a..b].to_string(), class)),
            }
        }
        lines.push(Value::Array(
            row.into_iter().map(|(t, c)| json!([t, c])).collect(),
        ));
    }
    Some(json!({ "lang": lang, "lines": lines }))
}

/// The export with its code coloured: `"code"` on each page, `"code_styles"`
/// on the whole (see the module's docs).
pub fn colour(export: &mut Value, syntax: &Syntax) {
    let light = oxide_ui::theme::builtin("Light").expect("built-in");
    let dark = oxide_ui::theme::builtin("Dark").expect("built-in");
    let mut styles = Styles::default();
    if let Some(pages) = export["pages"].as_array_mut() {
        for page in pages {
            let body = page["body"].as_str().unwrap_or("").to_string();
            let code: Vec<Value> = fenced_blocks(&body)
                .iter()
                .map(|(lang, code)| {
                    tokens(syntax, &mut styles, (light, dark), lang, code).unwrap_or(Value::Null)
                })
                .collect();
            page["code"] = Value::Array(code);
        }
    }
    export["code_styles"] = styles.into_json();
    // Plain code's colour: the editor's code colour in each theme (D-1079).
    let text = |t: &oxide_ui::theme::Theme| {
        t.color("editor.code")
            .map(|c| {
                look(&Highlight {
                    color: Some(c),
                    ..Default::default()
                })["color"]
                    .clone()
            })
            .unwrap_or(Value::Null)
    };
    export["code_text"] = json!({ "light": text(light), "dark": text(dark) });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_fenced_blocks_in_order() {
        let md = "Text.\n\n```sh\noxide .\n```\n\n    indented\n\n- In a list:\n\n  ```toml\n  a = 1\n  ```\n\n```\nplain\n```\n";
        assert_eq!(
            fenced_blocks(md),
            [
                ("sh".to_string(), "oxide .\n".to_string()),
                ("toml".to_string(), "a = 1\n".to_string()),
                (String::new(), "plain\n".to_string()),
            ]
        );
    }

    /// A pair of looks is one class however often it's met; plain in both
    /// themes is no class.
    #[test]
    fn classes_are_pairs_of_looks() {
        let red = Highlight {
            color: Some(oxide_render::Color::hex(0xcc0000)),
            bold: true,
            ..Default::default()
        };
        let blue = Highlight {
            color: Some(oxide_render::Color::hex(0x0000cc)),
            ..Default::default()
        };
        let mut s = Styles::default();
        assert_eq!(s.class(Some(&red), Some(&blue)).as_deref(), Some("s1"));
        assert_eq!(s.class(Some(&red), Some(&blue)).as_deref(), Some("s1"));
        assert_eq!(s.class(Some(&blue), Some(&red)).as_deref(), Some("s2"));
        assert_eq!(s.class(None, Some(&Highlight::default())), None);
        let v = s.into_json();
        assert_eq!(
            v["s1"]["light"],
            json!({ "color": "#cc0000", "bold": true })
        );
        assert_eq!(v["s1"]["dark"], json!({ "color": "#0000cc" }));
    }
}
