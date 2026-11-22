//! A file's format (D-146), as IntelliJ's status bar shows it: its line
//! separator, encoding and indent. Text is kept with `\n` line ends in
//! memory whatever the file uses; `decode` detects the format on reading
//! and `encode` restores it on saving, so a CRLF file stays CRLF and a
//! file with a byte-order mark keeps it.
//!
//! Only UTF-8 is read (with or without a BOM); other encodings fail to
//! decode, as before.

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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FileFormat {
    pub line_ending: LineEnding,
    /// The file starts with a UTF-8 byte-order mark.
    pub bom: bool,
    pub indent: Indent,
}

impl FileFormat {
    /// "UTF-8", or "UTF-8 BOM".
    pub fn encoding_label(&self) -> &'static str {
        if self.bom { "UTF-8 BOM" } else { "UTF-8" }
    }
}

const BOM: &str = "\u{feff}";

/// The text with `\n` line ends, and the file's format. The line ending is
/// the most common one (LF for a file without any); the indent is
/// detected from the lines' leading whitespace.
pub fn decode(bytes: &[u8]) -> Result<(String, FileFormat), std::str::Utf8Error> {
    let text = std::str::from_utf8(bytes)?;
    let (bom, text) = match text.strip_prefix(BOM) {
        Some(rest) => (true, rest),
        None => (false, text),
    };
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
            bom,
            indent,
        },
    ))
}

/// The file's bytes for `text` (with `\n` line ends) in `format`.
pub fn encode(text: &str, format: &FileFormat) -> Vec<u8> {
    let mut out = String::with_capacity(text.len() + 3);
    if format.bom {
        out.push_str(BOM);
    }
    match format.line_ending {
        LineEnding::Lf => out.push_str(text),
        e => out.push_str(&text.replace('\n', e.as_str())),
    }
    out.into_bytes()
}

/// Read a file as text: `\n` line ends, with its format. Not UTF-8 is an
/// `InvalidData` error, as `std::fs::read_to_string`.
pub fn read_text(path: &Path) -> std::io::Result<(String, FileFormat)> {
    let bytes = std::fs::read(path)?;
    decode(&bytes).map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))
}

/// The indent most lines use, as IntelliJ's "detect and use existing file
/// indents": tabs if more indented lines start with a tab than a space,
/// else the most common step between successive indented lines' widths (2,
/// 4 or 8). The default (4 spaces) when there's too little to tell.
pub fn detect_indent(text: &str) -> Indent {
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
        return Indent {
            tabs: true,
            width: crate::INDENT,
        };
    }
    let best = [2, 4, 8]
        .into_iter()
        .max_by_key(|&w| (steps[w], w == crate::INDENT))
        .unwrap_or(crate::INDENT);
    if steps[best] < 2 {
        return Indent::default();
    }
    Indent {
        tabs: false,
        width: best,
    }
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
        assert!(f.bom);
        assert_eq!(f.encoding_label(), "UTF-8 BOM");
        assert_eq!(text, "fn main() {}\n");
        assert_eq!(encode(&text, &f), bytes);
        assert!(decode(&[0xff, 0xfe, 0x00]).is_err(), "not UTF-8");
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
