//! Inlay hints (D-101): text shown in a line that isn't in the file (a
//! variable's type, a parameter's name). A line with hints is drawn as a
//! display line with the labels spliced in. These map positions between
//! the buffer line and the display line.
//!
//! At a position where a hint sits:
//! - the text there comes after every hint at that position;
//! - the caret comes after a hint that belongs to the text after it (a
//!   parameter name), but before one that belongs to the text before it (a
//!   type).

use std::ops::Range;

use oxide_render::SpanStyle;

/// An inlay hint.
#[derive(Clone, Debug, PartialEq)]
pub struct Inlay {
    /// Where (chars in the buffer).
    pub at: usize,
    pub label: String,
    /// Shown before the text at `at` (a parameter name), rather than
    /// after the text before it (a type).
    pub before_next: bool,
    /// A space before or after the label (outside its background).
    pub pad_left: bool,
    pub pad_right: bool,
}

/// Hint text colour and background (IntelliJ Darcula's inlays).
pub const HINT_TEXT: oxide_ui::theme::Token = oxide_ui::theme::INLAY_TEXT;
pub const HINT_BG: oxide_ui::theme::Token = oxide_ui::theme::INLAY_BACKGROUND;

/// One hint in a display line.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Insert {
    /// Buffer byte it sits at.
    pub byte: usize,
    /// What's spliced in (label with its padding).
    pub text: String,
    /// The label's bytes within `text` (without padding).
    pub label: Range<usize>,
    pub before_next: bool,
    /// A special character's chip (S23): how many display bytes after
    /// `text` (the character's own, written over with the rest of its
    /// name) the chip goes on over.
    pub chip: usize,
    /// Unlabelled text drawn as the text before it is (a table's
    /// delimiter row padded with its dashes, D-1092).
    pub fill: bool,
    /// A table row's marker (D-1092): its room, the editor drawing the
    /// marker in it.
    pub handle: bool,
}

/// Characters that show nothing, or look like a space, and their names
/// as drawn (S23, IntelliJ's special characters): zero-width and joining
/// characters, direction marks and overrides, odd spaces and separators.
pub const SPECIAL_CHARS: &[(char, &str)] = &[
    ('\u{00A0}', "NBSP"),
    ('\u{00AD}', "SHY"),
    ('\u{034F}', "CGJ"),
    ('\u{061C}', "ALM"),
    ('\u{180E}', "MVS"),
    ('\u{200B}', "ZWSP"),
    ('\u{200C}', "ZWNJ"),
    ('\u{200D}', "ZWJ"),
    ('\u{200E}', "LRM"),
    ('\u{200F}', "RLM"),
    ('\u{2028}', "LSEP"),
    ('\u{2029}', "PSEP"),
    ('\u{202A}', "LRE"),
    ('\u{202B}', "RLE"),
    ('\u{202C}', "PDF"),
    ('\u{202D}', "LRO"),
    ('\u{202E}', "RLO"),
    ('\u{202F}', "NNBSP"),
    ('\u{2060}', "WJ"),
    ('\u{2066}', "LRI"),
    ('\u{2067}', "RLI"),
    ('\u{2068}', "FSI"),
    ('\u{2069}', "PDI"),
    ('\u{FEFF}', "ZWNBSP"),
];

/// A special character's name, if `c` is one.
pub fn special_name(c: char) -> Option<&'static str> {
    SPECIAL_CHARS.iter().find(|(s, _)| *s == c).map(|(_, n)| *n)
}

/// A buffer line with its hints spliced in.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Display {
    pub text: String,
    /// Sorted by byte; at the same byte, hints for the text before first.
    pub inserts: Vec<Insert>,
}

impl Display {
    /// `line` with `inserts` (any order).
    pub fn new(line: &str, mut inserts: Vec<Insert>) -> Self {
        inserts.retain(|i| i.byte <= line.len() && line.is_char_boundary(i.byte));
        inserts.sort_by_key(|i| (i.byte, i.before_next));
        let mut text = String::with_capacity(line.len() + 32);
        let mut from = 0;
        for i in &inserts {
            text.push_str(&line[from..i.byte]);
            text.push_str(&i.text);
            from = i.byte;
        }
        text.push_str(&line[from..]);
        Self { text, inserts }
    }

    /// `line` with `inserts`, and each tab drawn as spaces to the next
    /// stop of `width` columns (D-150): the tab itself becomes a space (one
    /// byte either way, so positions don't move) and the rest of its width
    /// is an unlabelled insert before it. The caret at a tab is drawn at
    /// its start, after it at the stop.
    pub fn with_tabs(line: &str, mut inserts: Vec<Insert>, width: usize) -> Self {
        let width = width.max(1);
        let mut col = 0;
        for (b, c) in line.char_indices() {
            if c == '\t' {
                let n = width - col % width;
                inserts.push(Insert {
                    byte: b,
                    text: " ".repeat(n - 1),
                    label: 0..0,
                    before_next: false,
                    chip: 0,
                    ..Insert::default()
                });
                col += n;
            } else {
                col += 1;
            }
        }
        let mut d = Self::new(line, inserts);
        if line.contains('\t') {
            d.text = d.text.replace('\t', " ");
        }
        d
    }

    /// `line` with `inserts`, tabs to stops of `tab_width` (as
    /// [`Display::with_tabs`]) and, with `specials`, each special
    /// character drawn as a chip with its name (S23): the start of the name
    /// an insert before it, the rest written over its own bytes (an ASCII
    /// name, so a byte a column), so positions after it don't move.
    pub fn build(line: &str, mut inserts: Vec<Insert>, tab_width: usize, specials: bool) -> Self {
        let mut over: Vec<(usize, String)> = Vec::new();
        if specials {
            for (b, c) in line.char_indices() {
                let Some(name) = special_name(c) else {
                    continue;
                };
                let n = c.len_utf8();
                // A name shorter than the character's bytes is padded.
                let name = format!("{name:<n$}");
                let split = name.len() - n;
                inserts.push(Insert {
                    byte: b,
                    text: name[..split].to_string(),
                    label: 0..split,
                    before_next: false,
                    chip: n,
                    ..Insert::default()
                });
                over.push((b, name[split..].to_string()));
            }
        }
        let mut d = if line.contains('\t') {
            Self::with_tabs(line, inserts, tab_width)
        } else {
            Self::new(line, inserts)
        };
        for (b, rest) in over {
            let at = d.text_pos(b);
            d.text.replace_range(at..at + rest.len(), &rest);
        }
        d
    }

    pub fn is_empty(&self) -> bool {
        self.inserts.is_empty()
    }

    fn shift(&self, b: usize, take: impl Fn(&Insert) -> bool) -> usize {
        b + self
            .inserts
            .iter()
            .filter(|i| take(i))
            .map(|i| i.text.len())
            .sum::<usize>()
    }

    /// Where the text at buffer byte `b` is drawn (after every hint at `b`).
    pub fn text_pos(&self, b: usize) -> usize {
        self.shift(b, |i| i.byte <= b)
    }

    /// Where a range ending at `b` ends (before any hint at `b`).
    pub fn end_pos(&self, b: usize) -> usize {
        self.shift(b, |i| i.byte < b)
    }

    /// Where the caret at `b` is drawn: after a parameter hint there,
    /// before a type hint.
    pub fn caret_pos(&self, b: usize) -> usize {
        self.shift(b, |i| i.byte < b || (i.byte == b && i.before_next))
    }

    /// The buffer byte at display byte `d` (inside a hint: where it sits).
    pub fn buffer_pos(&self, d: usize) -> usize {
        let b = self.buffer_pos_raw(d);
        // Inside a special character's bytes: at it.
        self.inserts
            .iter()
            .find(|i| i.chip > 0 && i.byte < b && b < i.byte + i.chip)
            .map_or(b, |i| i.byte)
    }

    fn buffer_pos_raw(&self, d: usize) -> usize {
        let mut shift = 0;
        for i in &self.inserts {
            let start = i.byte + shift;
            if d < start {
                return d - shift;
            }
            if d < start + i.text.len() {
                return i.byte;
            }
            shift += i.text.len();
        }
        d - shift
    }

    /// Buffer spans moved onto the display line (split where a hint falls
    /// inside one), plus each hint's own style.
    pub fn spans(&self, spans: &[(Range<usize>, SpanStyle)]) -> Vec<(Range<usize>, SpanStyle)> {
        let mut out = Vec::new();
        for (r, style) in spans {
            let mut start = r.start;
            for i in self
                .inserts
                .iter()
                .filter(|i| r.start < i.byte && i.byte < r.end)
            {
                out.push((self.text_pos(start)..self.end_pos(i.byte), *style));
                start = i.byte;
            }
            out.push((self.text_pos(start)..self.end_pos(r.end), *style));
        }
        // A special character's bytes are its chip's, not the text's.
        for (c, _) in self.label_ranges().iter().filter(|(_, i)| i.chip > 0) {
            let mut cut = Vec::new();
            for (r, st) in out.drain(..) {
                if r.end <= c.start || r.start >= c.end {
                    cut.push((r, st));
                } else {
                    cut.push((r.start..c.start, st));
                    cut.push((c.end..r.end, st));
                }
            }
            out = cut;
        }
        for (r, _) in self.label_ranges() {
            out.push((
                r,
                SpanStyle {
                    color: HINT_TEXT.get(),
                    ..SpanStyle::default()
                },
            ));
        }
        // Fillers as the text before them (D-1092).
        for (at, i) in self.insert_starts() {
            if !i.fill || i.byte == 0 {
                continue;
            }
            if let Some((_, style)) = spans
                .iter()
                .find(|(r, _)| r.start < i.byte && i.byte <= r.end)
            {
                out.push((at..at + i.text.len(), *style));
            }
        }
        out.retain(|(r, _)| r.start < r.end);
        out.sort_by_key(|(r, _)| r.start);
        out
    }

    /// Where each insert starts in the display line, and the insert.
    pub fn insert_starts(&self) -> Vec<(usize, &Insert)> {
        let mut shift = 0;
        self.inserts
            .iter()
            .map(|i| {
                let at = i.byte + shift;
                shift += i.text.len();
                (at, i)
            })
            .collect()
    }

    /// Each hint's label in the display line (for its background), and
    /// the hint.
    pub fn label_ranges(&self) -> Vec<(Range<usize>, &Insert)> {
        let mut shift = 0;
        self.inserts
            .iter()
            .map(|i| {
                let at = i.byte + shift;
                shift += i.text.len();
                let end = if i.chip > 0 {
                    at + i.text.len() + i.chip
                } else {
                    at + i.label.end
                };
                (at + i.label.start..end, i)
            })
            .filter(|(r, _)| !r.is_empty())
            .collect()
    }
}

/// A hint's spliced text: its label with a space for each padding side.
pub fn insert(byte: usize, inlay: &Inlay) -> Insert {
    let left = if inlay.pad_left { " " } else { "" };
    let right = if inlay.pad_right { " " } else { "" };
    Insert {
        byte,
        text: format!("{left}{}{right}", inlay.label),
        label: left.len()..left.len() + inlay.label.len(),
        before_next: inlay.before_next,
        chip: 0,
        ..Insert::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Tabs (D-150): drawn as spaces to the next stop; positions in the
    /// buffer line map across them.
    #[test]
    fn tabs_expand_to_stops() {
        let d = Display::with_tabs("\tab\tc", Vec::new(), 4);
        assert_eq!(d.text, "    ab  c");
        assert_eq!(d.caret_pos(0), 0, "before the first tab: its start");
        assert_eq!(d.caret_pos(1), 4, "after it: the stop");
        assert_eq!(d.caret_pos(3), 6);
        assert_eq!(d.caret_pos(4), 8, "c, after the second tab");
        assert_eq!(d.buffer_pos(2), 0, "inside a tab: at it");
        assert!(d.label_ranges().is_empty(), "no hint backgrounds");
        assert_eq!(Display::with_tabs("ab\t", Vec::new(), 2).text, "ab  ");
    }

    /// Special characters (S23): a chip with the name, the positions
    /// around it as the text's; inside it, at the character.
    #[test]
    fn special_characters_become_named_chips() {
        let line = "a\u{200B}b\u{A0}c\u{2060}d";
        let d = Display::build(line, Vec::new(), 4, true);
        assert_eq!(d.text, "aZWSPbNBSPcWJ d");
        let chips: Vec<&str> = d
            .label_ranges()
            .iter()
            .map(|(r, _)| &d.text[r.clone()])
            .collect();
        assert_eq!(chips, ["ZWSP", "NBSP", "WJ "]);
        assert_eq!(d.caret_pos(1), 1, "before the chip");
        assert_eq!(d.caret_pos(4), 5, "after it");
        assert_eq!(&d.text[d.text_pos(4)..], "bNBSPcWJ d");
        for inside in 1..5 {
            assert_eq!(d.buffer_pos(inside), 1, "inside the chip: at it");
        }
        assert_eq!(d.buffer_pos(5), 4);
        // Its bytes aren't the text's colour; the chip's are.
        let spans = d.spans(&[(0..line.len(), SpanStyle::default())]);
        assert!(
            spans
                .iter()
                .all(|(r, st)| !(r.start < 5 && 1 < r.end) || st.color == HINT_TEXT.get())
        );
        // Off, or none: as before.
        assert_eq!(Display::build(line, Vec::new(), 4, false).text, line);
        assert!(Display::build("plain", Vec::new(), 4, true).is_empty());
    }

    fn hint(label: &str, before_next: bool) -> Inlay {
        Inlay {
            at: 0,
            label: label.into(),
            before_next,
            pad_left: false,
            pad_right: before_next,
        }
    }

    #[test]
    fn splices_hints_and_maps_positions_both_ways() {
        // `let x = f(1);` with `: i32` after `x` and `n:` before `1`.
        let line = "let x = f(1);";
        let d = Display::new(
            line,
            vec![
                insert(10, &hint("n:", true)),
                insert(5, &hint(": i32", false)),
            ],
        );
        assert_eq!(d.text, "let x: i32 = f(n: 1);");
        // Text after a hint is drawn after it.
        assert_eq!(&d.text[d.text_pos(5)..], " = f(n: 1);");
        assert_eq!(&d.text[d.text_pos(10)..], "1);");
        // The caret: before a type hint, after a parameter hint.
        assert_eq!(&d.text[..d.caret_pos(5)], "let x");
        assert_eq!(&d.text[..d.caret_pos(10)], "let x: i32 = f(n: ");
        // Clicking inside a hint lands where it sits.
        let inside = d.text.find("i32").unwrap();
        assert_eq!(d.buffer_pos(inside), 5);
        assert_eq!(d.buffer_pos(d.text.find('=').unwrap()), 6);
        assert_eq!(d.buffer_pos(d.text.len()), line.len());
        // Labels for backgrounds, without padding.
        let labels: Vec<&str> = d
            .label_ranges()
            .iter()
            .map(|(r, _)| &d.text[r.clone()])
            .collect();
        assert_eq!(labels, [": i32", "n:"]);
    }

    #[test]
    fn spans_move_and_split_around_hints() {
        let line = "let x = f(1);";
        let d = Display::new(line, vec![insert(5, &hint(": i32", false))]);
        let kw = SpanStyle {
            bold: true,
            ..SpanStyle::default()
        };
        // `let` stays; a span over `x = f` is split around the hint.
        let spans = d.spans(&[(0..3, kw), (4..9, kw)]);
        let texts: Vec<&str> = spans.iter().map(|(r, _)| &d.text[r.clone()]).collect();
        assert_eq!(texts, ["let", "x", ": i32", " = f"]);
        assert_eq!(spans[2].1.color, HINT_TEXT.get());
        // No hints: nothing moves.
        let plain = Display::new(line, Vec::new());
        assert!(plain.is_empty());
        assert_eq!(plain.caret_pos(7), 7);
    }
}
