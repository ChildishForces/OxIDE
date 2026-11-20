//! Synthetic Rust-like source and a toy highlighter for the render spike.

use std::ops::Range;

use oxide_render::Color;

pub mod palette {
    use oxide_render::Color;
    // Approximation of the JetBrains Darcula scheme.
    pub const BG: Color = Color::hex(0x2b2b2b);
    pub const PANEL: Color = Color::hex(0x3c3f41);
    pub const GUTTER: Color = Color::hex(0x313335);
    pub const CURRENT_LINE: Color = Color::hex(0x323232);
    pub const BORDER: Color = Color::hex(0x515658);
    pub const TEXT: Color = Color::hex(0xa9b7c6);
    pub const LINE_NUMBER: Color = Color::hex(0x606366);
    pub const KEYWORD: Color = Color::hex(0xcc7832);
    pub const STRING: Color = Color::hex(0x6a8759);
    pub const NUMBER: Color = Color::hex(0x6897bb);
    pub const COMMENT: Color = Color::hex(0x808080);
    pub const FUNCTION: Color = Color::hex(0xffc66d);
    pub const TYPE: Color = Color::hex(0x769aa5);
    pub const SELECTION: Color = Color::hex(0x214283);
}

const TEMPLATES: &[&str] = &[
    "/// Computes the {name} for the given input, caching intermediate results.",
    "pub fn {name}(input: &[u8], limit: usize) -> Result<Vec<u32>, Error> {",
    "    let mut acc = Vec::with_capacity(limit * 2 + 17);",
    "    for (i, byte) in input.iter().enumerate().take(limit) {",
    "        if *byte == b'\\n' { acc.push(i as u32); continue; }",
    "        let label = format!(\"{name}-{}: {:?}\", i, byte); // trace",
    "        acc.extend(label.bytes().map(u32::from).filter(|b| b % 3 == 0));",
    "    }",
    "    Ok(acc)",
    "}",
    "",
    "#[derive(Debug, Clone, PartialEq)]",
    "pub struct {Name}Config { pub retries: u8, pub timeout_ms: u64, pub name: String }",
    "impl {Name}Config {",
    "    pub const DEFAULT_TIMEOUT: u64 = 30_000; // Unicode: naïve café — ≠ ≤ ≥ → λ",
    "    pub fn new(name: impl Into<String>) -> Self { Self { retries: 3, timeout_ms: Self::DEFAULT_TIMEOUT, name: name.into() } }",
    "}",
    "// status: ✅ shipped 🚀 — 日本語のコメント, emoji 👩‍💻 and CJK must render",
    "",
];

const NAMES: &[&str] = &[
    "checksum",
    "tokenize",
    "resolve",
    "index",
    "highlight",
    "complete",
    "format",
    "refactor",
];

pub fn generate(lines: usize) -> Vec<String> {
    let mut out = Vec::with_capacity(lines);
    let mut block = 0;
    while out.len() < lines {
        let name = NAMES[block % NAMES.len()];
        let mut cap = name.to_string();
        cap[..1].make_ascii_uppercase();
        let suffix = format!("{name}_{block}");
        for t in TEMPLATES {
            if out.len() == lines {
                break;
            }
            out.push(t.replace("{name}", &suffix).replace("{Name}", &cap));
        }
        block += 1;
    }
    out
}

/// Rows for the mock completion popup.
pub const COMPLETIONS: &[&str] = &[
    "resolve_path(path: &Path) -> Option<ModuleId>",
    "resolve_imports(module: ModuleId) -> Vec<Import>",
    "resolve_macro_call(call: &MacroCall) -> Expansion",
    "resolve_method(receiver: Ty, name: &Name) -> Option<FnId>",
    "resolve_field(ty: Ty, name: &Name) -> Option<FieldId>",
    "resolved_type(expr: ExprId) -> Ty",
    "resolver_for_scope(scope: ScopeId) -> Resolver",
    "resolve_assoc_item(ty: Ty, name: &Name) -> Option<AssocItem>",
];

const KEYWORDS: &[&str] = &[
    "pub", "fn", "let", "mut", "for", "in", "if", "continue", "struct", "impl", "const", "as",
    "Self", "self", "return", "use", "mod",
];

/// Byte-range color spans for one line.
pub fn highlight(line: &str) -> Vec<(Range<usize>, Color)> {
    let mut spans = Vec::new();
    let b = line.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c == b'/' && b.get(i + 1) == Some(&b'/') {
            spans.push((i..b.len(), palette::COMMENT));
            break;
        } else if c == b'"' {
            let start = i;
            i += 1;
            while i < b.len() && b[i] != b'"' {
                if b[i] == b'\\' {
                    i += 1;
                }
                i += 1;
            }
            i = (i + 1).min(b.len());
            spans.push((start..i, palette::STRING));
        } else if c.is_ascii_digit() {
            let start = i;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                i += 1;
            }
            spans.push((start..i, palette::NUMBER));
        } else if c.is_ascii_alphabetic() || c == b'_' {
            let start = i;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                i += 1;
            }
            let word = &line[start..i];
            let color = if KEYWORDS.contains(&word) {
                Some(palette::KEYWORD)
            } else if b.get(i) == Some(&b'(') {
                Some(palette::FUNCTION)
            } else if word.as_bytes()[0].is_ascii_uppercase() {
                Some(palette::TYPE)
            } else {
                None
            };
            if let Some(color) = color {
                spans.push((start..i, color));
            }
        } else {
            i += 1;
        }
    }
    spans
}
