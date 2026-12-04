//! AI agents' instruction files analysed (S23, IntelliJ's): `AGENTS.md`
//! (the agents' shared instructions) and `SKILL.md` (an Agent Skill),
//! besides the spelling and grammar their prose gets as Markdown.
//!
//! - **Agent skill** (`SKILL.md`): the Agent Skills format's front matter:
//!   it's there (between `---` lines at the top), with a `name` (lower
//!   case letters, digits and hyphens, at most 64 characters, no leading,
//!   trailing or doubled hyphen, the same as its folder's name) and a
//!   `description` (not empty, at most 1,024 characters).
//! - **Agent instruction links** (both): a Markdown link or image to a
//!   file in the project that isn't there (relative to the file; web
//!   links, anchors and `mailto:` aren't checked).

use std::ops::Range;
use std::path::Path;
use std::sync::Arc;

use crate::inspections::{
    Fix, FixAction, Found, InspectionContribution, InspectionDef, Level, LocalRequest,
};

/// The inspections' ids.
pub const SKILL: &str = "AgentSkillFormat";
pub const LINKS: &str = "AgentInstructionLinks";

/// The files they're about.
pub const NAMES: [&str; 2] = ["AGENTS.md", "SKILL.md"];

fn catalogue() -> Vec<InspectionDef> {
    vec![
        InspectionDef {
            description: "Checks an Agent Skill's SKILL.md: its front matter is there, with a name (lower case letters, digits and hyphens, at most 64 characters, the same as its folder's) and a description (at most 1,024 characters) that tells an agent when to use it.".into(),
            level: Level::Warning,
            ..InspectionDef::new(SKILL, "Agent skill format", &["AI Agents"])
        },
        InspectionDef {
            description: "Finds links in AGENTS.md and SKILL.md to files that aren't there, so an agent isn't sent to read something missing.".into(),
            level: Level::Warning,
            ..InspectionDef::new(LINKS, "Broken links in agent instructions", &["AI Agents"])
        },
    ]
}

/// The contribution: both inspections, as a local pass over the files.
pub fn contribution() -> InspectionContribution {
    InspectionContribution {
        names: NAMES.to_vec(),
        catalogue: Some(catalogue),
        local: Some((
            "Agent files",
            Arc::new(|req: &LocalRequest| {
                let mut out = Vec::new();
                let name = req.path.file_name().and_then(|n| n.to_str()).unwrap_or("");
                if name == "SKILL.md" && (req.enabled)(SKILL) {
                    out.extend(skill_problems(req.path, req.text));
                }
                if (req.enabled)(LINKS) {
                    out.extend(link_problems(req.path, req.text));
                }
                out
            }),
        )),
        ..Default::default()
    }
}

/// The front matter: its text's range (between the `---` lines), if the
/// file starts with one.
fn front_matter(text: &str) -> Option<Range<usize>> {
    let first = text.lines().next()?;
    if first.trim_end() != "---" {
        return None;
    }
    let start = first.len() + 1;
    let mut at = start;
    for line in text.get(start..)?.split_inclusive('\n') {
        if line.trim_end() == "---" {
            return Some(start..at);
        }
        at += line.len();
    }
    None
}

/// A top-level `key: value` of the front matter: the value (unquoted) and
/// its place (the key's, for a missing value).
fn field(text: &str, fm: &Range<usize>, key: &str) -> Option<(String, Range<usize>)> {
    let mut at = fm.start;
    let lines: Vec<&str> = text[fm.clone()].split_inclusive('\n').collect();
    for (i, line) in lines.iter().enumerate() {
        if let Some(rest) = line.strip_prefix(&format!("{key}:")) {
            let mut value = rest.trim().to_string();
            // A folded or literal block (`>` or `|`): its indented lines.
            if value == ">" || value == "|" || value == ">-" || value == "|-" {
                let block: Vec<&str> = lines[i + 1..]
                    .iter()
                    .take_while(|l| l.starts_with(' ') || l.trim().is_empty())
                    .map(|l| l.trim())
                    .collect();
                value = block.join(" ").trim().to_string();
            }
            let value = value.trim_matches(|c| c == '"' || c == '\'').to_string();
            return Some((value, at..at + key.len()));
        }
        at += line.len();
    }
    None
}

fn problem(range: Range<usize>, id: &str, message: String) -> Found {
    Found {
        range,
        id: id.into(),
        message,
        fixes: Vec::new(),
    }
}

/// A `SKILL.md`'s format problems.
pub fn skill_problems(path: &Path, text: &str) -> Vec<Found> {
    let top = 0..text.find('\n').unwrap_or(text.len()).min(3);
    let Some(fm) = front_matter(text) else {
        let folder = path.parent().and_then(|p| p.file_name()).map_or_else(
            || "my-skill".to_string(),
            |n| n.to_string_lossy().into_owned(),
        );
        return vec![Found {
            range: top,
            id: SKILL.into(),
            message: "SKILL.md needs front matter with a name and a description".into(),
            fixes: vec![Fix {
                title: "Add front matter".into(),
                action: FixAction::Edits(vec![(
                    0..0,
                    format!(
                        "---\nname: {folder}\ndescription: What this skill does and when to use it.\n---\n\n"
                    ),
                )]),
            }],
        }];
    };
    let mut out = Vec::new();
    let head = 0..3;
    match field(text, &fm, "name") {
        None => out.push(problem(
            head.clone(),
            SKILL,
            "The front matter has no 'name'".into(),
        )),
        Some((name, at)) => {
            let valid = !name.is_empty()
                && name.len() <= 64
                && name
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
                && !name.starts_with('-')
                && !name.ends_with('-')
                && !name.contains("--");
            if !valid {
                out.push(problem(
                    at.clone(),
                    SKILL,
                    format!("'{name}' isn't a skill name: lower case letters, digits and single hyphens, at most 64 characters"),
                ));
            }
            let folder = path
                .parent()
                .and_then(|p| p.file_name())
                .map(|n| n.to_string_lossy().into_owned());
            if let Some(folder) = folder
                && valid
                && folder != name
            {
                out.push(Found {
                    range: at,
                    id: SKILL.into(),
                    message: format!("The skill's name '{name}' isn't its folder's, '{folder}'"),
                    fixes: Vec::new(),
                });
            }
        }
    }
    match field(text, &fm, "description") {
        None => out.push(problem(
            head,
            SKILL,
            "The front matter has no 'description'".into(),
        )),
        Some((d, at)) if d.trim().is_empty() => {
            out.push(problem(
                at,
                SKILL,
                "The skill's description is empty".into(),
            ));
        }
        Some((d, at)) if d.chars().count() > 1024 => out.push(problem(
            at,
            SKILL,
            format!(
                "The skill's description is {} characters; at most 1,024",
                d.chars().count()
            ),
        )),
        _ => {}
    }
    out
}

/// Links to files that aren't there.
pub fn link_problems(path: &Path, text: &str) -> Vec<Found> {
    let dir = path.parent().unwrap_or(Path::new(""));
    let mut out = Vec::new();
    let mut in_code = false;
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        if line.trim_start().starts_with("```") {
            in_code = !in_code;
        }
        if !in_code {
            let mut from = 0;
            while let Some(i) = line[from..].find("](") {
                let start = from + i + 2;
                let Some(len) = line[start..].find(')') else {
                    break;
                };
                let target = line[start..start + len].trim();
                // `path "title"`, `<path>`.
                let target = target.split_whitespace().next().unwrap_or("");
                let target = target.trim_start_matches('<').trim_end_matches('>');
                let file = target.split('#').next().unwrap_or("");
                let skip = file.is_empty()
                    || file.contains("://")
                    || file.starts_with("mailto:")
                    || file.starts_with('/');
                if !skip {
                    let decoded = file.replace("%20", " ");
                    if !dir.join(&decoded).exists() {
                        out.push(problem(
                            at + start..at + start + file.len(),
                            LINKS,
                            format!("'{file}' isn't there"),
                        ));
                    }
                }
                from = start + len;
            }
        }
        at += line.len();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn messages(f: &[Found]) -> Vec<String> {
        f.iter().map(|p| p.message.clone()).collect()
    }

    #[test]
    fn skill_front_matter() {
        let p = Path::new("/p/skills/pdf-tools/SKILL.md");
        let good = "---\nname: pdf-tools\ndescription: Fills PDF forms. Use when asked to edit PDFs.\n---\n\n# PDF\n";
        assert!(skill_problems(p, good).is_empty());
        let none = skill_problems(p, "# PDF\n");
        assert_eq!(
            messages(&none),
            ["SKILL.md needs front matter with a name and a description"]
        );
        assert!(
            matches!(&none[0].fixes[0].action, FixAction::Edits(e) if e[0].1.contains("name: pdf-tools"))
        );
        let bad = "---\nname: PDF_Tools\n---\n";
        assert_eq!(
            messages(&skill_problems(p, bad)),
            [
                "'PDF_Tools' isn't a skill name: lower case letters, digits and single hyphens, at most 64 characters",
                "The front matter has no 'description'"
            ]
        );
        let other = "---\nname: other\ndescription: >\n  Folded\n  text.\n---\n";
        assert_eq!(
            messages(&skill_problems(p, other)),
            ["The skill's name 'other' isn't its folder's, 'pdf-tools'"]
        );
        let long = format!(
            "---\nname: pdf-tools\ndescription: {}\n---\n",
            "x".repeat(1100)
        );
        assert_eq!(
            messages(&skill_problems(p, &long)),
            ["The skill's description is 1100 characters; at most 1,024"]
        );
    }

    #[test]
    fn broken_links() {
        // Its own folder: another test of this process uses
        // `oxide-agents-<pid>` and removes it.
        let dir = std::env::temp_dir().join(format!("oxide-agent-links-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("docs")).unwrap();
        std::fs::write(dir.join("docs/style.md"), "x").unwrap();
        let text = "See [style](docs/style.md#tabs), [gone](docs/gone.md), [web](https://x.y), [top](#a).\n```\n[code](not/checked.md)\n```\n";
        let found = link_problems(&dir.join("AGENTS.md"), text);
        assert_eq!(messages(&found), ["'docs/gone.md' isn't there"]);
        assert_eq!(&text[found[0].range.clone()], "docs/gone.md");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
