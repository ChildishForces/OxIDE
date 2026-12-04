//! Issue navigation (S24, IntelliJ's Settings ▸ Version Control ▸ Issue
//! Navigation): rules, each a regular expression for an issue's id and
//! the link it goes to (`$0` the whole match, `$1`… its groups), turn ids
//! in commit messages into links: in the Git log's commit details and the
//! annotations' commit popups. Web addresses are links too, and with a
//! GitHub remote, `#123` goes to that issue.

use std::ops::Range;

use crate::settings::{SettingDef, Settings};

/// The rules, each `pattern<TAB>link`, per project as IntelliJ keeps them.
pub const KEY: &str = "vcs.issue_navigation";
pub const PAGE: &str = "Version Control/Issue Navigation";

pub fn settings() -> Vec<SettingDef> {
    vec![
        SettingDef::list(
            KEY,
            "Issue links",
            PAGE,
            oxide_ui::kit::widgets::ListItems::Text,
        )
        .per_project(),
    ]
}

/// A rule: an issue id's pattern and its link.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Rule {
    pub pattern: String,
    pub link: String,
}

impl Rule {
    fn stored(&self) -> String {
        format!("{}\t{}", self.pattern, self.link)
    }
}

/// The project's rules.
pub fn rules(settings: &Settings) -> Vec<Rule> {
    settings
        .list(KEY)
        .into_iter()
        .filter_map(|s| {
            let (p, l) = s.split_once('\t')?;
            Some(Rule {
                pattern: p.to_string(),
                link: l.to_string(),
            })
        })
        .collect()
}

/// The rules as stored.
pub fn stored(rules: &[Rule]) -> serde_json::Value {
    serde_json::Value::Array(
        rules
            .iter()
            .map(|r| serde_json::Value::from(r.stored()))
            .collect(),
    )
}

/// Rules compiled, ready to find links (bad patterns left out).
#[derive(Clone, Default)]
pub struct Linker {
    rules: Vec<(regex::Regex, String)>,
}

impl Linker {
    /// `rules`, then web addresses, then (with `github`, `owner/name`) a
    /// GitHub repository's `#123`.
    pub fn new(rules: &[Rule], github: Option<&str>) -> Self {
        let mut out: Vec<(regex::Regex, String)> = rules
            .iter()
            .filter(|r| !r.pattern.is_empty())
            .filter_map(|r| Some((regex::Regex::new(&r.pattern).ok()?, r.link.clone())))
            .collect();
        if let Ok(url) = regex::Regex::new(r#"https?://[^\s<>()"']+[^\s<>()"'.,;:!?]"#) {
            out.push((url, "$0".into()));
        }
        if let Some(repo) = github
            && let Ok(hash) = regex::Regex::new(r"\B#(\d+)\b")
        {
            out.push((hash, format!("https://github.com/{repo}/issues/$1")));
        }
        Self { rules: out }
    }

    /// The links in `text`: each match's range and its address, in order,
    /// none overlapping (the earlier rule wins a tie).
    pub fn links(&self, text: &str) -> Vec<(Range<usize>, String)> {
        let mut found: Vec<(Range<usize>, usize, String)> = Vec::new();
        for (k, (re, link)) in self.rules.iter().enumerate() {
            for caps in re.captures_iter(text) {
                let Some(m) = caps.get(0) else { continue };
                if m.is_empty() {
                    continue;
                }
                let mut url = String::new();
                caps.expand(link, &mut url);
                found.push((m.range(), k, url));
            }
        }
        found.sort_by_key(|(r, k, _)| (r.start, *k));
        let mut out: Vec<(Range<usize>, String)> = Vec::new();
        for (r, _, url) in found {
            if out.last().is_some_and(|(last, _)| r.start < last.end) {
                continue;
            }
            out.push((r, url));
        }
        out
    }

    /// `text` as Markdown with its links (for popups): each one
    /// `[text](address)`.
    pub fn markdown(&self, text: &str) -> String {
        let mut out = String::new();
        let mut at = 0;
        for (r, url) in self.links(text) {
            out.push_str(&text[at..r.start]);
            out.push_str(&format!("[{}]({url})", &text[r.clone()]));
            at = r.end;
        }
        out.push_str(&text[at..]);
        out
    }
}

/// IntelliJ's presets: a Jira project's and a YouTrack's.
pub fn jira(site: &str) -> Rule {
    Rule {
        pattern: r"\b[A-Z][A-Z0-9_]+-\d+\b".into(),
        link: format!("https://{site}/browse/$0"),
    }
}

pub fn youtrack(site: &str) -> Rule {
    Rule {
        pattern: r"\b[A-Z][A-Z0-9_]+-\d+\b".into(),
        link: format!("https://{site}/issue/$0"),
    }
}

impl crate::Workbench {
    /// Each frame: the links made again when the rules or the GitHub
    /// repository change.
    pub(crate) fn sync_issue_links(&mut self, tree: &mut oxide_ui::kit::WidgetTree) {
        let repo = self
            .github_repo
            .as_ref()
            .map(|r| format!("{}/{}", r.owner, r.name));
        let key = (self.settings.version(), repo);
        if self.linker_seen.as_ref() == Some(&key) {
            return;
        }
        let linker = Linker::new(&rules(&self.settings), key.1.as_deref());
        self.linker_seen = Some(key);
        {
            let mut l = self.git_log.linker.borrow_mut();
            l.0 += 1;
            l.1 = linker;
        }
        self.git_log.redraw_details(tree);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_in_messages() {
        let l = Linker::new(
            &[
                Rule {
                    pattern: r"\bOX-(\d+)\b".into(),
                    link: "https://tracker.example.com/t/$1".into(),
                },
                Rule {
                    pattern: "(".into(),
                    link: "bad".into(),
                },
            ],
            Some("acme/app"),
        );
        let text = "Fix OX-42 (see https://example.com/a?b=1.) and #7, not a#8";
        let got: Vec<(&str, String)> = l
            .links(text)
            .into_iter()
            .map(|(r, u)| (&text[r], u))
            .collect();
        assert_eq!(
            got,
            [
                ("OX-42", "https://tracker.example.com/t/42".to_string()),
                (
                    "https://example.com/a?b=1",
                    "https://example.com/a?b=1".into()
                ),
                ("#7", "https://github.com/acme/app/issues/7".into()),
            ]
        );
        assert_eq!(
            l.markdown("OX-1 done"),
            "[OX-1](https://tracker.example.com/t/1) done"
        );
    }
}
