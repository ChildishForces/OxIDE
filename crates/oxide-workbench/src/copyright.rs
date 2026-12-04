//! Copyright notices (S23, IntelliJ's Copyright plugin): profiles, each a
//! name and a notice (with variables: `$today.year`, `$today.month`,
//! `$today.day`, `$today`, `$file.fileName`, `$project.name`,
//! `$username`), kept for every project; the project's default profile;
//! **Update Copyright…** for the open file or the Project view's selected
//! files and folders (an existing copyright comment at the top replaced,
//! else the notice added there, as a comment in the file's language); and
//! the notice in new files. Settings ▸ Editor ▸ Copyright edits them
//! (`copyright_page.rs`).

use std::path::{Path, PathBuf};

use oxide_editor::{CommentTokens, EditorView};
use oxide_ui::kit::{Action, WidgetTree};
use serde_json::{Value, json};

use crate::Workbench;
use crate::settings::{SettingDef, Settings};

/// The page's place in Settings.
pub const PAGE: &str = "Editor/Copyright";
/// The profiles (every project's): `[{name, notice}]`.
pub const PROFILES_KEY: &str = "copyright.profiles";
/// The project's default profile, by name (empty: none).
pub const DEFAULT_KEY: &str = "copyright.default";
/// Whether new files get the notice.
pub const NEW_FILES_KEY: &str = "copyright.new_files";
/// Block comments where the language has them, else line comments.
pub const BLOCK_KEY: &str = "copyright.block";

/// Code ▸ Update Copyright….
pub const UPDATE: Action = Action::new("copyright.update");

/// At most this many files updated at once (a folder's).
const MAX_FILES: usize = 5000;

/// The notice IntelliJ starts a profile with.
pub const SAMPLE: &str = "Copyright (c) $today.year. All rights reserved.";

/// The settings behind the page.
pub fn settings() -> Vec<SettingDef> {
    vec![
        SettingDef::text(DEFAULT_KEY, "Default project copyright", PAGE, "").per_project(),
        SettingDef::bool(
            NEW_FILES_KEY,
            "Add the copyright notice to new files",
            PAGE,
            true,
        )
        .per_project(),
        SettingDef::bool(BLOCK_KEY, "Use block comments", PAGE, true),
    ]
}

/// A copyright profile.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Profile {
    pub name: String,
    pub notice: String,
}

/// The profiles in `settings`.
pub fn profiles(settings: &Settings) -> Vec<Profile> {
    settings
        .global_value(PROFILES_KEY)
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|p| {
                    Some(Profile {
                        name: p.get("name")?.as_str()?.to_string(),
                        notice: p.get("notice")?.as_str().unwrap_or("").to_string(),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Write `list` to `settings`.
pub fn set_profiles(settings: &mut Settings, list: &[Profile]) {
    let v: Vec<Value> = list
        .iter()
        .map(|p| json!({ "name": p.name, "notice": p.notice }))
        .collect();
    settings.set_global_value(PROFILES_KEY, (!v.is_empty()).then_some(Value::Array(v)));
}

/// The project's default profile, if it has one.
pub fn default_profile(settings: &Settings) -> Option<Profile> {
    let name = settings.text(DEFAULT_KEY);
    profiles(settings).into_iter().find(|p| p.name == name)
}

/// What the variables stand for.
pub struct Vars<'a> {
    pub file: &'a Path,
    pub project: &'a str,
    /// Year, month, day.
    pub today: (i32, u32, u32),
    pub user: &'a str,
}

/// `notice` with its variables filled in.
pub fn expand(notice: &str, v: &Vars) -> String {
    let (y, m, d) = v.today;
    let file = v
        .file
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    // Longest first: `$today.year` before `$today`.
    notice
        .replace("$today.year", &y.to_string())
        .replace("$today.month", &format!("{m:02}"))
        .replace("$today.day", &format!("{d:02}"))
        .replace("$today", &format!("{y}-{m:02}-{d:02}"))
        .replace("$file.fileName", &file)
        .replace("$project.name", v.project)
        .replace("$username", v.user)
}

/// `text` as a comment in a language with `tokens`: a block (`/* … */`,
/// its lines starting ` * ` when it opens with `/*`) if `block` and the
/// language has block comments, else a line comment a line. `None` for
/// a language without comments.
pub fn commented(text: &str, tokens: &CommentTokens, block: bool) -> Option<String> {
    let lines: Vec<&str> = text.trim_end().lines().collect();
    let by_lines = |t: &str| -> String {
        lines
            .iter()
            .map(|l| {
                if l.trim().is_empty() {
                    t.to_string()
                } else {
                    format!("{t} {l}")
                }
            })
            .collect::<Vec<_>>()
            .join("\n")
    };
    match (&tokens.block, &tokens.line) {
        (Some((open, close)), _) if block || tokens.line.is_none() => {
            if open == "/*" {
                let mut out = vec!["/*".to_string()];
                out.extend(lines.iter().map(|l| {
                    if l.trim().is_empty() {
                        " *".to_string()
                    } else {
                        format!(" * {l}")
                    }
                }));
                out.push(" */".to_string());
                Some(out.join("\n"))
            } else {
                Some(format!("{open}\n{}\n{close}", lines.join("\n")))
            }
        }
        (_, Some(line)) => Some(by_lines(line)),
        _ => None,
    }
}

/// The comment at the top of `text` (after a `#!` line and blank lines),
/// in bytes, if there's one: a block comment, or a run of line comments.
fn top_comment(text: &str, tokens: &CommentTokens) -> (usize, Option<std::ops::Range<usize>>) {
    let mut at = 0;
    if text.starts_with("#!") {
        at = text.find('\n').map_or(text.len(), |i| i + 1);
    }
    let start_of_code = at;
    // Blank lines before it.
    let mut s = at;
    while let Some(line_end) = text[s..].find('\n').map(|i| s + i) {
        if text[s..line_end].trim().is_empty() {
            s = line_end + 1;
        } else {
            break;
        }
    }
    let rest = &text[s..];
    if let Some((open, close)) = &tokens.block
        && rest.starts_with(open.as_str())
        && let Some(end) = rest[open.len()..].find(close.as_str())
    {
        let end = s + open.len() + end + close.len();
        return (start_of_code, Some(s..end));
    }
    if let Some(line) = &tokens.line {
        let mut e = s;
        let mut any = false;
        loop {
            let line_end = text[e..].find('\n').map_or(text.len(), |i| e + i);
            if text[e..line_end].trim_start().starts_with(line.as_str()) {
                any = true;
                e = line_end;
                if e >= text.len() {
                    break;
                }
                e += 1;
            } else {
                break;
            }
        }
        if any {
            let end = if text[..e].ends_with('\n') { e - 1 } else { e };
            return (start_of_code, Some(s..end));
        }
    }
    (start_of_code, None)
}

/// `text` with `header` (a comment) as its copyright notice: replacing a
/// comment at the top that mentions copyright, else added at the top
/// (after a `#!` line) with a blank line after it. `None` when that's
/// what it has already.
pub fn update(text: &str, header: &str, tokens: &CommentTokens) -> Option<String> {
    let (start, top) = top_comment(text, tokens);
    let new = match top {
        Some(r) if text[r.clone()].to_lowercase().contains("copyright") => {
            format!("{}{header}{}", &text[..r.start], &text[r.end..])
        }
        _ => {
            let rest = &text[start..];
            let gap = if rest.is_empty() { "\n" } else { "\n\n" };
            format!("{}{header}{gap}{rest}", &text[..start])
        }
    };
    (new != text).then_some(new)
}

/// Today's date, local.
fn today() -> (i32, u32, u32) {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |t| t.as_secs() as i64)
        + i64::from(oxide_ui::local_utc_offset());
    civil(secs.div_euclid(86_400))
}

/// The date `days` after 1970-01-01 (Howard Hinnant's algorithm).
fn civil(days: i64) -> (i32, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = (yoe + era * 400 + i64::from(m <= 2)) as i32;
    (y, m, d)
}

impl Workbench {
    /// The notice for `path` as a comment in its language, from the
    /// default profile; `None` without a profile or comments.
    pub(crate) fn copyright_header(&self, path: &Path) -> Option<String> {
        let p = default_profile(&self.settings)?;
        let tokens = crate::language::comment_tokens(&self.comments, path);
        let project = self
            .root_dir
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        let user = std::env::var("USER").unwrap_or_default();
        let text = expand(
            &p.notice,
            &Vars {
                file: path,
                project: &project,
                today: today(),
                user: &user,
            },
        );
        commented(&text, &tokens, self.settings.bool(BLOCK_KEY))
    }

    /// Update Copyright…: the Project view's selection if it has the
    /// focus, else the open file.
    pub(crate) fn update_copyright(&mut self, tree: &mut WidgetTree) {
        if default_profile(&self.settings).is_none() {
            self.notice =
                Some("No copyright profile for the project: Settings ▸ Editor ▸ Copyright".into());
            return;
        }
        let targets: Vec<PathBuf> = match self.project_tree_selection(tree) {
            Some((path, selected)) => {
                if selected.contains(&path) {
                    selected
                } else {
                    vec![path]
                }
            }
            None => self
                .editors
                .active()
                .map(|d| vec![d.path.clone()])
                .unwrap_or_default(),
        };
        self.update_copyright_in(tree, targets);
    }

    /// Update Copyright on `targets` (files and folders).
    pub(crate) fn update_copyright_in(&mut self, tree: &mut WidgetTree, targets: Vec<PathBuf>) {
        if default_profile(&self.settings).is_none() {
            self.notice =
                Some("No copyright profile for the project: Settings ▸ Editor ▸ Copyright".into());
            return;
        }
        let files = self.copyright_files(&targets);
        let mut changed = 0;
        for f in &files {
            if self.copyright_file(tree, f) {
                changed += 1;
            }
        }
        self.notice = Some(match changed {
            0 => "The copyright is up to date".to_string(),
            1 => "Copyright updated in 1 file".to_string(),
            n => format!("Copyright updated in {n} files"),
        });
    }

    /// The files under `targets` a notice can go in: not in excluded or
    /// hidden folders, with a language that has comments.
    pub(crate) fn copyright_files(&self, targets: &[PathBuf]) -> Vec<PathBuf> {
        let mut out = Vec::new();
        let mut stack: Vec<PathBuf> = targets.to_vec();
        while let Some(p) = stack.pop() {
            if out.len() >= MAX_FILES {
                break;
            }
            if p.is_dir() {
                let name = p
                    .file_name()
                    .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
                let skip =
                    p != self.root_dir && (name.starts_with('.') || self.excluded.contains(&name));
                if skip {
                    continue;
                }
                let mut children: Vec<PathBuf> = std::fs::read_dir(&p)
                    .map(|d| d.flatten().map(|e| e.path()).collect())
                    .unwrap_or_default();
                children.sort();
                stack.extend(children.into_iter().rev());
            } else {
                let t = crate::language::comment_tokens(&self.comments, &p);
                if t.line.is_some() || t.block.is_some() {
                    out.push(p);
                }
            }
        }
        out
    }

    /// One file's notice: in its editor if it's open (one undo step),
    /// else on disk. Whether it changed.
    pub(crate) fn copyright_file(&mut self, tree: &mut WidgetTree, path: &Path) -> bool {
        let Some(header) = self.copyright_header(path) else {
            return false;
        };
        let tokens = crate::language::comment_tokens(&self.comments, path);
        let open = self
            .all_docs()
            .into_iter()
            .find(|(_, p)| p == path)
            .map(|(e, _)| e);
        if let Some(editor) = open
            && let Some(e) = tree.get_mut_quiet::<EditorView>(editor)
        {
            let old = e.buffer.text();
            let Some(new) = update(&old, &header, &tokens) else {
                return false;
            };
            let (r, t) = crate::change_signature::minimal_edit(&old, &new);
            let rope = e.buffer.rope().clone();
            let chars = rope.byte_to_char(r.start)..rope.byte_to_char(r.end);
            for rect in e.apply_edits_keeping_caret(vec![(chars, t)]) {
                tree.invalidate(rect);
            }
            return true;
        }
        let Ok((old, _)) = oxide_text::read_text(path) else {
            return false;
        };
        let Some(new) = update(&old, &header, &tokens) else {
            return false;
        };
        std::fs::write(path, new).is_ok()
    }

    /// A new file's notice (written before it opens), if the project adds
    /// one to new files.
    pub(crate) fn copyright_new_file(&self, path: &Path) {
        if !self.settings.bool(NEW_FILES_KEY) {
            return;
        }
        let Some(header) = self.copyright_header(path) else {
            return;
        };
        let tokens = crate::language::comment_tokens(&self.comments, path);
        let old = std::fs::read_to_string(path).unwrap_or_default();
        if let Some(new) = update(&old, &header, &tokens) {
            let _ = std::fs::write(path, new);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rust() -> CommentTokens {
        CommentTokens {
            line: Some("//".into()),
            block: Some(("/*".into(), "*/".into())),
            line_wrap: None,
        }
    }

    fn shell() -> CommentTokens {
        CommentTokens {
            line: Some("#".into()),
            block: None,
            line_wrap: None,
        }
    }

    #[test]
    fn notices_are_expanded_and_commented() {
        let v = Vars {
            file: Path::new("/p/src/main.rs"),
            project: "demo",
            today: (2026, 3, 9),
            user: "me",
        };
        assert_eq!(
            expand(
                "(c) $today.year $project.name, $file.fileName ($today) $username",
                &v
            ),
            "(c) 2026 demo, main.rs (2026-03-09) me"
        );
        assert_eq!(
            commented("Copyright A\n\nLine two", &rust(), true).unwrap(),
            "/*\n * Copyright A\n *\n * Line two\n */"
        );
        assert_eq!(
            commented("Copyright A", &rust(), false).unwrap(),
            "// Copyright A"
        );
        assert_eq!(
            commented("Copyright A", &shell(), true).unwrap(),
            "# Copyright A"
        );
        assert_eq!(
            commented("C", &CommentTokens::default(), true),
            None,
            "no comments"
        );
        assert_eq!(civil(0), (1970, 1, 1));
        assert_eq!(civil(20_521), (2026, 3, 9));
    }

    #[test]
    fn a_notice_replaces_the_old_or_goes_on_top() {
        let h = "// Copyright 2026";
        // None: added on top.
        assert_eq!(
            update("fn main() {}\n", h, &rust()).unwrap(),
            "// Copyright 2026\n\nfn main() {}\n"
        );
        // An old one replaced, whatever its form.
        assert_eq!(
            update("/* Copyright 2020 */\nfn main() {}\n", h, &rust()).unwrap(),
            "// Copyright 2026\nfn main() {}\n"
        );
        assert_eq!(
            update("// Copyright 2020\n// Me\n\nuse x;\n", h, &rust()).unwrap(),
            "// Copyright 2026\n\nuse x;\n"
        );
        // A comment that isn't a notice stays; the notice goes above it.
        assert_eq!(
            update("//! The crate.\n", h, &rust()).unwrap(),
            "// Copyright 2026\n\n//! The crate.\n"
        );
        // Already there: nothing.
        assert_eq!(update("// Copyright 2026\n\nfn f() {}\n", h, &rust()), None);
        // After a #! line.
        assert_eq!(
            update("#!/bin/sh\necho hi\n", "# Copyright 2026", &shell()).unwrap(),
            "#!/bin/sh\n# Copyright 2026\n\necho hi\n"
        );
        // An empty file.
        assert_eq!(update("", h, &rust()).unwrap(), "// Copyright 2026\n");
    }
}
