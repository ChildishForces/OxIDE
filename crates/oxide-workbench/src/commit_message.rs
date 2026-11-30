//! The commit message's inspections and fixes (D-651), IntelliJ's
//! `SubjectBodySeparationInspection`, `SubjectLimitInspection` and
//! `BodyLimitInspection` (Version Control ▸ Commit ▸ Commit message
//! inspections, each off to start): their problems (the part past the
//! margin; any text on the second line), and their fixes (Add blank line,
//! Wrap line, Reformat commit message: every enabled one's).

/// The inspections as the settings have them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Checks {
    pub blank_line: bool,
    pub subject: Option<usize>,
    pub body: Option<usize>,
}

/// A fix offered for a problem.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fix {
    AddBlankLine,
    /// Wrap this line (0-based) at the body's margin.
    WrapLine(usize),
    /// Every enabled inspection's fix (`ReformatCommitMessageAction`).
    Reformat,
}

impl Fix {
    pub fn title(self) -> &'static str {
        match self {
            Fix::AddBlankLine => "Add blank line",
            Fix::WrapLine(_) => "Wrap line",
            Fix::Reformat => "Reformat commit message",
        }
    }
}

/// A problem: its line (0-based), the bytes of that line it covers, what
/// it says, and its fixes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    pub line: usize,
    pub range: std::ops::Range<usize>,
    pub message: String,
    pub fixes: Vec<Fix>,
}

/// The bytes of `line` from char `col` on (IntelliJ's margins count
/// characters).
fn past(line: &str, col: usize) -> Option<std::ops::Range<usize>> {
    let start = line.char_indices().nth(col).map(|(b, _)| b)?;
    Some(start..line.len())
}

/// The problems `text` has, by line.
pub fn problems(text: &str, c: Checks) -> Vec<Problem> {
    let lines: Vec<&str> = text.split('\n').collect();
    let mut out = Vec::new();
    if let (Some(m), Some(first)) = (c.subject, lines.first())
        && let Some(r) = past(first, m)
    {
        out.push(Problem {
            line: 0,
            range: r,
            message: format!("Subject cannot exceed {m} characters"),
            fixes: Vec::new(),
        });
    }
    if c.blank_line
        && lines.len() > 1
        && let Some(r) = past(lines[1], 0)
    {
        out.push(Problem {
            line: 1,
            range: r,
            message: "Missing blank line between subject and body".into(),
            fixes: vec![Fix::AddBlankLine, Fix::Reformat],
        });
    }
    if let Some(m) = c.body {
        for (i, l) in lines.iter().enumerate().skip(1) {
            if let Some(r) = past(l, m) {
                out.push(Problem {
                    line: i,
                    range: r,
                    message: format!("Body lines cannot exceed {m} characters"),
                    fixes: vec![Fix::WrapLine(i), Fix::Reformat],
                });
            }
        }
    }
    out
}

/// `text` with `fix` applied.
pub fn apply(text: &str, fix: Fix, c: Checks) -> String {
    match fix {
        Fix::AddBlankLine => add_blank_line(text),
        Fix::WrapLine(i) => match c.body {
            Some(m) => wrap_lines(text, i..i + 1, m),
            None => text.to_string(),
        },
        Fix::Reformat => {
            // Each enabled inspection with a problem: its fix
            // (`reformat`), the blank line first so the body is the body.
            let mut t = text.to_string();
            if c.blank_line
                && problems(
                    &t,
                    Checks {
                        subject: None,
                        body: None,
                        ..c
                    },
                )
                .iter()
                .any(|p| p.fixes.contains(&Fix::AddBlankLine))
            {
                t = add_blank_line(&t);
            }
            if let Some(m) = c.body {
                let n = t.split('\n').count();
                t = wrap_lines(&t, 1..n, m);
            }
            t
        }
    }
}

/// A blank line before the second line (`AddBlankLineQuickFix`).
fn add_blank_line(text: &str) -> String {
    match text.split_once('\n') {
        Some((first, rest)) if !rest.is_empty() => format!("{first}\n\n{rest}"),
        _ => text.to_string(),
    }
}

/// Lines `lines` wrapped at `margin` characters, between words
/// (`LineWrappingUtil.doWrapLongLinesIfNecessary`): each break at the
/// last space that keeps the line within the margin, a word longer than
/// the margin left whole.
pub fn wrap_lines(text: &str, lines: std::ops::Range<usize>, margin: usize) -> String {
    let mut out: Vec<String> = Vec::new();
    for (i, l) in text.split('\n').enumerate() {
        if !lines.contains(&i) || l.chars().count() <= margin {
            out.push(l.to_string());
            continue;
        }
        let mut rest = l.to_string();
        while rest.chars().count() > margin {
            let limit = rest
                .char_indices()
                .nth(margin)
                .map_or(rest.len(), |(b, _)| b);
            // The last space at or before the margin, else the first after.
            let cut = rest[..=limit.min(rest.len() - 1)]
                .rfind(' ')
                .filter(|&b| b > 0)
                .or_else(|| rest[limit..].find(' ').map(|b| b + limit));
            let Some(cut) = cut else { break };
            out.push(rest[..cut].trim_end().to_string());
            rest = rest[cut..].trim_start().to_string();
        }
        out.push(rest);
    }
    out.join("\n")
}

/// Wrap while typing (`WRAP_WHEN_TYPING_REACHES_RIGHT_MARGIN`, an editor
/// setting, so any line): the line the caret's on, past the margin,
/// wrapped; the new text and the caret (chars) after, or `None` if
/// nothing wraps.
pub fn wrap_typing(text: &str, caret: usize, margin: usize) -> Option<(String, usize)> {
    let before: String = text.chars().take(caret).collect();
    let line = before.matches('\n').count();
    let l = text.split('\n').nth(line)?;
    if l.chars().count() <= margin {
        return None;
    }
    let wrapped = wrap_lines(text, line..line + 1, margin);
    if wrapped == text {
        return None;
    }
    // The caret stays after the same character: count the non-newline
    // chars before it and find that many in the new text.
    // (A space the wrap took isn't counted: it became the break.)
    let kept: usize = before.chars().filter(|c| *c != '\n').count();
    let mut seen = 0;
    let mut at = wrapped.chars().count();
    for (i, ch) in wrapped.chars().enumerate() {
        if seen == kept {
            at = i;
            break;
        }
        if ch != '\n' {
            seen += 1;
        }
    }
    Some((wrapped, at))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: Checks = Checks {
        blank_line: true,
        subject: Some(10),
        body: Some(12),
    };

    #[test]
    fn problems_as_intellij_marks_them() {
        let p = problems("A long subject\nbody line that is long", ALL);
        let summary: Vec<(usize, std::ops::Range<usize>, &str)> = p
            .iter()
            .map(|p| (p.line, p.range.clone(), p.message.as_str()))
            .collect();
        assert_eq!(
            summary,
            [
                (0, 10..14, "Subject cannot exceed 10 characters"),
                (1, 0..22, "Missing blank line between subject and body"),
                (1, 12..22, "Body lines cannot exceed 12 characters"),
            ]
        );
        assert!(problems("Short\n\nok", ALL).is_empty());
        let off = Checks {
            blank_line: false,
            subject: None,
            body: None,
        };
        assert!(problems("A long subject\nbody line that is long", off).is_empty());
    }

    #[test]
    fn fixes_add_wrap_and_reformat() {
        assert_eq!(apply("Subj\nbody", Fix::AddBlankLine, ALL), "Subj\n\nbody");
        assert_eq!(
            apply("S\n\none two three four", Fix::WrapLine(2), ALL),
            "S\n\none two\nthree four"
        );
        assert_eq!(
            apply("S\none two three four five", Fix::Reformat, ALL),
            "S\n\none two\nthree four\nfive"
        );
        // A word longer than the margin stays whole.
        assert_eq!(
            wrap_lines("x\nabcdefghijklmnop q", 1..2, 5),
            "x\nabcdefghijklmnop\nq"
        );
    }

    #[test]
    fn typing_past_the_margin_wraps_the_body() {
        let (t, _) = wrap_typing("one two three", 13, 8).unwrap();
        assert_eq!(t, "one two\nthree");
        assert_eq!(wrap_typing("one two", 7, 8), None);
        let (t, caret) = wrap_typing("S\n\none two three", 15, 8).unwrap();
        assert_eq!(t, "S\n\none two\nthree");
        assert_eq!(caret, t.chars().count());
    }
}
