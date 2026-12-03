//! EditorConfig (S21, IntelliJ's "Enable EditorConfig support"): a file's
//! code style from the `.editorconfig` files in its folder and the ones
//! above, nearer files winning, up to one with `root = true`.
//!
//! Applied when a file opens: `indent_style`, `indent_size` (or `tab`) and
//! `tab_width` over the settings' indent and its detection;
//! `trim_trailing_whitespace` and `insert_final_newline` when it's saved;
//! `max_line_length` as its right margin. `end_of_line` and `charset`
//! aren't applied to an existing file (OxIDE keeps what the file has).
//!
//! Sections are globs as the specification has them: `*` (not `/`),
//! `**`, `?`, `[abc]`, `[!abc]`, `{a,b}` and `{1..3}`; a glob without a `/`
//! matches the file's name in any folder below.

use std::collections::HashMap;
use std::path::Path;

/// What a file's EditorConfig says, as far as OxIDE applies it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Style {
    /// Tabs (`true`) or spaces.
    pub tabs: Option<bool>,
    pub indent_size: Option<usize>,
    pub trim_trailing_whitespace: Option<bool>,
    pub insert_final_newline: Option<bool>,
    pub max_line_length: Option<usize>,
}

/// The properties for `file`, from the `.editorconfig` files above it.
pub fn style_for(file: &Path) -> Style {
    let mut chain: Vec<(std::path::PathBuf, String)> = Vec::new();
    let mut dir = file.parent();
    while let Some(d) = dir {
        let p = d.join(".editorconfig");
        if let Ok(text) = std::fs::read_to_string(&p) {
            let root = is_root(&text);
            chain.push((d.to_path_buf(), text));
            if root {
                break;
            }
        }
        dir = d.parent();
    }
    // Farthest first, so nearer files' properties win.
    let mut props: HashMap<String, String> = HashMap::new();
    for (d, text) in chain.iter().rev() {
        let rel = file
            .strip_prefix(d)
            .unwrap_or(file)
            .to_string_lossy()
            .replace('\\', "/");
        for (k, v) in properties(text, &rel) {
            props.insert(k, v);
        }
    }
    style_of(&props)
}

fn is_root(text: &str) -> bool {
    for line in text.lines() {
        let l = line.trim();
        if l.starts_with('[') {
            return false;
        }
        if let Some((k, v)) = l.split_once('=')
            && k.trim().eq_ignore_ascii_case("root")
        {
            return v.trim().eq_ignore_ascii_case("true");
        }
    }
    false
}

/// The properties one file's sections give `rel` (a path from its folder,
/// with `/`), later sections winning; names and values lower-cased.
pub fn properties(text: &str, rel: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    let mut on = false;
    for line in text.lines() {
        let l = line.trim();
        if l.is_empty() || l.starts_with('#') || l.starts_with(';') {
            continue;
        }
        if let Some(section) = l.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            on = section_matches(section, rel);
            continue;
        }
        if !on {
            continue;
        }
        if let Some((k, v)) = l.split_once('=') {
            let (k, v) = (k.trim().to_lowercase(), v.trim().to_lowercase());
            out.retain(|(o, _)| *o != k);
            out.push((k, v));
        }
    }
    out
}

fn style_of(p: &HashMap<String, String>) -> Style {
    let flag = |k: &str| match p.get(k).map(String::as_str) {
        Some("true") => Some(true),
        Some("false") => Some(false),
        _ => None,
    };
    let num = |k: &str| {
        p.get(k)
            .and_then(|v| v.parse::<usize>().ok())
            .filter(|n| *n > 0)
    };
    let tabs = match p.get("indent_style").map(String::as_str) {
        Some("tab") => Some(true),
        Some("space") => Some(false),
        _ => None,
    };
    // `indent_size = tab` is the tab width.
    let indent_size = if p.get("indent_size").is_some_and(|v| v == "tab") {
        num("tab_width")
    } else {
        num("indent_size").or_else(|| (tabs == Some(true)).then(|| num("tab_width")).flatten())
    };
    Style {
        tabs,
        indent_size,
        trim_trailing_whitespace: flag("trim_trailing_whitespace"),
        insert_final_newline: flag("insert_final_newline"),
        max_line_length: num("max_line_length"),
    }
}

/// Whether section `glob` covers `rel`: one without a `/` matches the
/// file's name in any folder; one with matches from the file's folder.
pub fn section_matches(glob: &str, rel: &str) -> bool {
    let glob = glob.trim();
    if glob.contains('/') {
        glob_match(glob.trim_start_matches('/'), rel)
    } else {
        let name = rel.rsplit('/').next().unwrap_or(rel);
        glob_match(glob, name)
    }
}

/// EditorConfig's globs: `*`, `**`, `?`, `[…]`, `{a,b}`, `{n1..n2}`.
pub fn glob_match(glob: &str, text: &str) -> bool {
    // Braces expanded into alternatives first.
    if let Some(alts) = expand_braces(glob) {
        return alts.iter().any(|g| glob_match(g, text));
    }
    let g: Vec<char> = glob.chars().collect();
    let t: Vec<char> = text.chars().collect();
    matches_from(&g, &t)
}

fn matches_from(g: &[char], t: &[char]) -> bool {
    match g.first() {
        None => t.is_empty(),
        Some('*') if g.get(1) == Some(&'*') => {
            let rest = &g[2..];
            (0..=t.len()).any(|i| matches_from(rest, &t[i..]))
        }
        Some('*') => {
            let rest = &g[1..];
            (0..=t.len())
                .take_while(|&i| i == 0 || t[i - 1] != '/')
                .any(|i| matches_from(rest, &t[i..]))
        }
        Some('?') => !t.is_empty() && t[0] != '/' && matches_from(&g[1..], &t[1..]),
        Some('[') => {
            let Some(close) = g.iter().position(|&c| c == ']') else {
                return !t.is_empty() && t[0] == '[' && matches_from(&g[1..], &t[1..]);
            };
            let Some(&c) = t.first() else { return false };
            let set = &g[1..close];
            let (neg, set) = match set.first() {
                Some('!') => (true, &set[1..]),
                _ => (false, set),
            };
            let mut hit = false;
            let mut i = 0;
            while i < set.len() {
                if i + 2 < set.len() && set[i + 1] == '-' {
                    hit |= set[i] <= c && c <= set[i + 2];
                    i += 3;
                } else {
                    hit |= set[i] == c;
                    i += 1;
                }
            }
            hit != neg && matches_from(&g[close + 1..], &t[1..])
        }
        Some('\\') if g.len() > 1 => {
            !t.is_empty() && t[0] == g[1] && matches_from(&g[2..], &t[1..])
        }
        Some(&c) => !t.is_empty() && t[0] == c && matches_from(&g[1..], &t[1..]),
    }
}

/// The first `{…}` group's alternatives, the glob written once for each
/// (`{1..3}` a number range); `None` without one.
fn expand_braces(glob: &str) -> Option<Vec<String>> {
    let open = glob.find('{')?;
    let mut depth = 0;
    let mut close = None;
    for (i, c) in glob[open..].char_indices() {
        match c {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    close = Some(open + i);
                    break;
                }
            }
            _ => {}
        }
    }
    let close = close?;
    let (head, inner, tail) = (&glob[..open], &glob[open + 1..close], &glob[close + 1..]);
    if let Some((a, b)) = inner.split_once("..")
        && let (Ok(a), Ok(b)) = (a.parse::<i64>(), b.parse::<i64>())
    {
        let (lo, hi) = (a.min(b), a.max(b));
        if hi - lo > 10_000 {
            return None;
        }
        return Some((lo..=hi).map(|n| format!("{head}{n}{tail}")).collect());
    }
    // Alternatives split at top-level commas.
    let mut alts = Vec::new();
    let (mut depth, mut start) = (0, 0);
    for (i, c) in inner.char_indices() {
        match c {
            '{' => depth += 1,
            '}' => depth -= 1,
            ',' if depth == 0 => {
                alts.push(&inner[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    alts.push(&inner[start..]);
    if alts.len() < 2 {
        // `{single}` is literal braces.
        return Some(vec![format!("{head}\\{{{inner}\\}}{tail}")]);
    }
    Some(
        alts.into_iter()
            .map(|a| format!("{head}{a}{tail}"))
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Code Style ▸ By language (S21): by extension or whole name.
    #[test]
    fn indents_by_language() {
        let entries = [
            "go: tabs 4".to_string(),
            "*.md: spaces 2".into(),
            "Makefile: tabs".into(),
        ];
        let at = |p: &str| crate::language_indent(&entries, Path::new(p));
        assert_eq!(at("/p/main.go"), Some((true, 4)));
        assert_eq!(at("/p/README.MD"), Some((false, 2)));
        assert_eq!(at("/p/Makefile"), Some((true, 4)));
        assert_eq!(at("/p/a.rs"), None);
    }

    #[test]
    fn globs_as_the_specification_has_them() {
        assert!(glob_match("*.rs", "main.rs") && !glob_match("*.rs", "main.rsx"));
        assert!(glob_match("*.{js,ts}", "a.ts") && !glob_match("*.{js,ts}", "a.md"));
        assert!(glob_match("[Mm]akefile", "makefile"));
        assert!(!glob_match("[!a]*", "abc"));
        assert!(
            glob_match("file{1..3}.txt", "file2.txt") && !glob_match("file{1..3}.txt", "file4.txt")
        );
        assert!(glob_match("src/**/*.go", "src/a/b/c.go") && !glob_match("src/*.go", "src/a/c.go"));
        assert!(glob_match("?.c", "a.c") && !glob_match("?.c", "ab.c"));
        // No `/`: the name anywhere below; with one, from the folder.
        assert!(section_matches("*.py", "pkg/mod/a.py"));
        assert!(
            section_matches("lib/*.py", "lib/a.py") && !section_matches("lib/*.py", "x/lib/a.py")
        );
        assert!(section_matches("{package.json,*.yml}", "ci/x.yml"));
    }

    #[test]
    fn nearer_files_win_up_to_the_root() {
        let dir = std::env::temp_dir().join(format!("oxide-ec-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("proj/sub")).unwrap();
        // Above the root: never read.
        std::fs::write(dir.join(".editorconfig"), "[*]\nmax_line_length = 10\n").unwrap();
        std::fs::write(
            dir.join("proj/.editorconfig"),
            "root = true\n[*]\nindent_style = space\nindent_size = 4\ninsert_final_newline = true\n\n[*.go]\nindent_style = tab\nindent_size = tab\ntab_width = 8\n[Makefile]\nindent_style = tab\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("proj/sub/.editorconfig"),
            "# nearer\n[*.md]\nindent_size = 2\ntrim_trailing_whitespace = false\nmax_line_length = 100\n",
        )
        .unwrap();
        let s = style_for(&dir.join("proj/sub/README.md"));
        assert_eq!(
            s,
            Style {
                tabs: Some(false),
                indent_size: Some(2),
                trim_trailing_whitespace: Some(false),
                insert_final_newline: Some(true),
                max_line_length: Some(100),
            }
        );
        let go = style_for(&dir.join("proj/main.go"));
        assert_eq!((go.tabs, go.indent_size), (Some(true), Some(8)));
        let make = style_for(&dir.join("proj/Makefile"));
        assert_eq!((make.tabs, make.indent_size), (Some(true), Some(4)));
        assert_eq!(
            style_for(&dir.join("elsewhere.rs")).max_line_length,
            Some(10)
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
