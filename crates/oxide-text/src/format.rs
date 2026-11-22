//! A file's format (D-146), as IntelliJ's status bar shows it: its line
//! separator, encoding and indent. Text is kept with `\n` line ends in
//! memory whatever the file uses; `decode` detects the format on reading
//! and `encode` restores it on saving, so a CRLF file stays CRLF and a
//! file with a byte-order mark keeps it.
//!
//! UTF-8 is read with or without a BOM, and UTF-16 (little- or big-endian)
//! when its BOM says so (D-150); other encodings fail to decode.

use std::path::Path;

/// A file's line separator.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LineEnding {
    #[default]
    Lf,
    CrLf,
    Cr,
}

impl LineEnding {
    /// As IntelliJ's status bar names it.
    pub fn label(self) -> &'static str {
        match self {
            LineEnding::Lf => "LF",
            LineEnding::CrLf => "CRLF",
            LineEnding::Cr => "CR",
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            LineEnding::Lf => "\n",
            LineEnding::CrLf => "\r\n",
            LineEnding::Cr => "\r",
        }
    }
}

/// How lines are indented: `width` spaces per level, or tabs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Indent {
    pub tabs: bool,
    /// Columns per level (a tab's width too).
    pub width: usize,
}

impl Default for Indent {
    fn default() -> Self {
        Self {
            tabs: false,
            width: crate::INDENT,
        }
    }
}

impl Indent {
    /// As IntelliJ's status bar names it: "4 spaces", "Tab".
    pub fn label(self) -> String {
        if self.tabs {
            "Tab".into()
        } else {
            format!("{} spaces", self.width)
        }
    }

    /// One level of indentation.
    pub fn unit(self) -> String {
        if self.tabs {
            "\t".into()
        } else {
            " ".repeat(self.width)
        }
    }
}

/// A file's encoding. UTF-16 files always carry their byte-order mark (it's
/// how they're recognised).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Encoding {
    #[default]
    Utf8,
    /// UTF-8 starting with a byte-order mark.
    Utf8Bom,
    Utf16Le,
    Utf16Be,
}

impl Encoding {
    pub const ALL: [Encoding; 4] = [
        Encoding::Utf8,
        Encoding::Utf8Bom,
        Encoding::Utf16Le,
        Encoding::Utf16Be,
    ];

    /// As IntelliJ's status bar names it.
    pub fn label(self) -> &'static str {
        match self {
            Encoding::Utf8 => "UTF-8",
            Encoding::Utf8Bom => "UTF-8 BOM",
            Encoding::Utf16Le => "UTF-16LE",
            Encoding::Utf16Be => "UTF-16BE",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FileFormat {
    pub line_ending: LineEnding,
    pub encoding: Encoding,
    pub indent: Indent,
}

impl FileFormat {
    pub fn encoding_label(&self) -> &'static str {
        self.encoding.label()
    }
}

const BOM: &str = "\u{feff}";

/// Why a file can't be read as text.
#[derive(Debug)]
pub struct DecodeError(pub &'static str);

impl std::fmt::Display for DecodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}

impl std::error::Error for DecodeError {}

/// UTF-16 code units from `bytes` (after the BOM), `le` or big-endian.
fn utf16(bytes: &[u8], le: bool) -> Result<String, DecodeError> {
    let (pairs, rest) = bytes.as_chunks::<2>();
    if !rest.is_empty() {
        return Err(DecodeError("not valid UTF-16 (odd length)"));
    }
    let units = pairs.iter().map(|&p| {
        if le {
            u16::from_le_bytes(p)
        } else {
            u16::from_be_bytes(p)
        }
    });
    char::decode_utf16(units)
        .collect::<Result<String, _>>()
        .map_err(|_| DecodeError("not valid UTF-16"))
}

/// The text with `\n` line ends, and the file's format. The line ending is
/// the most common one (LF for a file without any); the indent is
/// detected from the lines' leading whitespace.
pub fn decode(bytes: &[u8]) -> Result<(String, FileFormat), DecodeError> {
    let (encoding, owned) = match bytes {
        [0xff, 0xfe, rest @ ..] => (Encoding::Utf16Le, utf16(rest, true)?),
        [0xfe, 0xff, rest @ ..] => (Encoding::Utf16Be, utf16(rest, false)?),
        _ => {
            let text =
                std::str::from_utf8(bytes).map_err(|_| DecodeError("not UTF-8 or UTF-16 text"))?;
            match text.strip_prefix(BOM) {
                Some(rest) => (Encoding::Utf8Bom, rest.to_string()),
                None => (Encoding::Utf8, text.to_string()),
            }
        }
    };
    let text = owned.as_str();
    let crlf = text.matches("\r\n").count();
    let cr = text.matches('\r').count() - crlf;
    let lf = text.matches('\n').count() - crlf;
    let line_ending = if crlf > lf && crlf >= cr {
        LineEnding::CrLf
    } else if cr > lf && cr > crlf {
        LineEnding::Cr
    } else {
        LineEnding::Lf
    };
    let text = if crlf + cr > 0 {
        text.replace("\r\n", "\n").replace('\r', "\n")
    } else {
        text.to_string()
    };
    let indent = detect_indent(&text);
    Ok((
        text,
        FileFormat {
            line_ending,
            encoding,
            indent,
        },
    ))
}

/// The file's bytes for `text` (with `\n` line ends) in `format`.
pub fn encode(text: &str, format: &FileFormat) -> Vec<u8> {
    let mut out = String::with_capacity(text.len() + 3);
    if format.encoding != Encoding::Utf8 {
        out.push_str(BOM);
    }
    match format.line_ending {
        LineEnding::Lf => out.push_str(text),
        e => out.push_str(&text.replace('\n', e.as_str())),
    }
    match format.encoding {
        Encoding::Utf8 | Encoding::Utf8Bom => out.into_bytes(),
        Encoding::Utf16Le => out.encode_utf16().flat_map(u16::to_le_bytes).collect(),
        Encoding::Utf16Be => out.encode_utf16().flat_map(u16::to_be_bytes).collect(),
    }
}

/// Read a file as text: `\n` line ends, with its format. Not UTF-8 or
/// UTF-16 is an `InvalidData` error, as `std::fs::read_to_string`.
pub fn read_text(path: &Path) -> std::io::Result<(String, FileFormat)> {
    let bytes = std::fs::read(path)?;
    decode(&bytes).map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))
}

/// The indent most lines use, as IntelliJ's "detect and use existing file
/// indents": tabs if more indented lines start with a tab than a space,
/// else the most common step between successive indented lines' widths (2,
/// 4 or 8). The default (4 spaces) when there's too little to tell.
pub fn detect_indent(text: &str) -> Indent {
    detected_indent(text).unwrap_or_default()
}

/// [`detect_indent`], or `None` when there's too little to tell (so a
/// configured default can apply; D-160).
pub fn detected_indent(text: &str) -> Option<Indent> {
    let (mut tab_lines, mut space_lines) = (0usize, 0usize);
    let mut steps = [0usize; 9];
    let mut prev = 0usize;
    for line in text.lines().take(10_000) {
        if line.trim().is_empty() {
            continue;
        }
        if line.starts_with('\t') {
            tab_lines += 1;
            continue;
        }
        let n = line.chars().take_while(|c| *c == ' ').count();
        if n > 0 {
            space_lines += 1;
        }
        let step = n.abs_diff(prev);
        if (1..=8).contains(&step) {
            steps[step] += 1;
        }
        prev = n;
    }
    if tab_lines > space_lines {
        return Some(Indent {
            tabs: true,
            width: crate::INDENT,
        });
    }
    let best = [2, 4, 8]
        .into_iter()
        .max_by_key(|&w| (steps[w], w == crate::INDENT))
        .unwrap_or(crate::INDENT);
    if steps[best] < 2 {
        return None;
    }
    Some(Indent {
        tabs: false,
        width: best,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_endings_round_trip() {
        for (bytes, ending) in [
            ("a\nb\n", LineEnding::Lf),
            ("a\r\nb\r\n", LineEnding::CrLf),
            ("a\rb\r", LineEnding::Cr),
            ("no line end", LineEnding::Lf),
        ] {
            let (text, f) = decode(bytes.as_bytes()).unwrap();
            assert_eq!(f.line_ending, ending, "{bytes:?}");
            assert!(!text.contains('\r'));
            assert_eq!(encode(&text, &f), bytes.as_bytes());
        }
    }

    #[test]
    fn a_bom_is_kept() {
        let bytes = "\u{feff}fn main() {}\r\n".as_bytes();
        let (text, f) = decode(bytes).unwrap();
        assert_eq!(f.encoding, Encoding::Utf8Bom);
        assert_eq!(f.encoding_label(), "UTF-8 BOM");
        assert_eq!(text, "fn main() {}\n");
        assert_eq!(encode(&text, &f), bytes);
        assert!(decode(&[0xc3, 0x28]).is_err(), "not UTF-8");
    }

    #[test]
    fn utf16_by_its_bom() {
        for (encoding, bom) in [
            (Encoding::Utf16Le, [0xff, 0xfe]),
            (Encoding::Utf16Be, [0xfe, 0xff]),
        ] {
            let text = "héllo 日本\r\nwörld 🦀\r\n";
            let units: Vec<u8> = text
                .encode_utf16()
                .flat_map(|u| match encoding {
                    Encoding::Utf16Le => u.to_le_bytes(),
                    _ => u.to_be_bytes(),
                })
                .collect();
            let bytes: Vec<u8> = bom.iter().copied().chain(units).collect();
            let (decoded, f) = decode(&bytes).unwrap();
            assert_eq!(f.encoding, encoding);
            assert_eq!(f.line_ending, LineEnding::CrLf);
            assert_eq!(decoded, "héllo 日本\nwörld 🦀\n");
            assert_eq!(encode(&decoded, &f), bytes, "round trip");
        }
        assert!(decode(&[0xff, 0xfe, 0x00]).is_err(), "odd length");
        assert!(
            decode(&[0xff, 0xfe, 0x00, 0xd8]).is_err(),
            "a lone surrogate"
        );
    }

    #[test]
    fn indents_are_detected() {
        let two = "a {\n  b {\n    c\n  }\n  d\n}\n";
        assert_eq!(detect_indent(two).label(), "2 spaces");
        let four = "fn a() {\n    if x {\n        y();\n    }\n    z();\n}\n";
        assert_eq!(detect_indent(four).label(), "4 spaces");
        let tabs = "fn a() {\n\tif x {\n\t\ty();\n\t}\n}\n";
        assert_eq!(detect_indent(tabs).label(), "Tab");
        assert_eq!(detect_indent("flat\ntext\n"), Indent::default());
    }
}
