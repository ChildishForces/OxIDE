//! Each release's notes for the people who use OxIDE, and the website's
//! changelog made from them (D-1798661549).
//!
//! `changelog notes` has a language model rewrite a release's pull requests
//! as New, Improved and Fixed, and puts that at the top of its GitHub
//! release, between [`START`] and [`END`]. The release is where the notes
//! live: edit them there. `changelog fetch` reads every release's into
//! `site/content/changelog.json`; one with no notes is listed by its pull
//! requests' titles.
//!
//! What pull requests say is anyone's text, and so is what a model makes of
//! it: the model has no tools, and its answer is checked ([`Notes::check`])
//! before it's published.

use crate::{Args, Result, output, root, run as run_cmd, site::CHANNEL, step, temp_dir};
use serde_json::{Value, json};
use std::process::Command;
use std::time::Duration;

const START: &str =
    "<!-- changelog: edit the notes between these marks; the website shows them -->";
const END: &str = "<!-- /changelog -->";
const PROMPT: &str = include_str!("changelog_prompt.md");
const HEADINGS: [(&str, &str); 3] = [("new", "New"), ("improved", "Improved"), ("fixed", "Fixed")];

pub fn run(args: &[String]) -> Result {
    match args.split_first() {
        Some((what, rest)) if what == "notes" => notes(rest),
        Some((what, [])) if what == "fetch" => fetch(),
        _ => Err("changelog takes notes TAG, or fetch: see `cargo xtask help`".into()),
    }
}

/// A release's notes: a summary, then its changes by heading.
#[derive(Debug, Clone, PartialEq, Default)]
struct Notes {
    summary: String,
    changes: Vec<(String, Vec<String>)>,
}

/// `changelog notes TAG [--replace] [--dry-run]`.
fn notes(args: &[String]) -> Result {
    let a = Args::parse(args, &[], &["replace", "dry-run"])?;
    let [tag] = &a.positional[..] else {
        return Err("changelog notes takes the release's tag".into());
    };
    let release = gh_json(&[&format!("repos/{{owner}}/{{repo}}/releases/tags/{tag}")])?;
    let body = text(&release, "body");
    if section(&body).is_some() && !a.flag("replace") && !a.flag("dry-run") {
        println!("{tag} has its notes already: --replace writes them again");
        return Ok(());
    }

    step("Reading the pull requests");
    let mut pulls = Vec::new();
    for n in pull_numbers(&body) {
        let pr = gh_json(&[&format!("repos/{{owner}}/{{repo}}/pulls/{n}")])?;
        let title = text(&pr, "title");
        pulls.push(json!({
            "internal": heading_of(&title).is_none(),
            "about": about(&text(&pr, "body")),
            "title": title,
        }));
    }
    if pulls.is_empty() {
        return Err(format!(
            "{tag}'s notes list no pull requests: use Generate release notes on GitHub"
        ));
    }

    step("Writing the notes");
    let var = |name: &str| {
        std::env::var(name)
            .ok()
            .filter(|v| !v.trim().is_empty())
            .ok_or_else(|| format!("{name} isn't set"))
    };
    let model = Model {
        url: var("CHANGELOG_API_URL")?,
        name: var("CHANGELOG_MODEL")?,
        key: var("CHANGELOG_API_KEY")?.trim().to_string(),
        pause: Duration::from_secs(20),
    };
    let notes = model.write(&pulls)?;
    println!("{}", notes.markdown());
    if a.flag("dry-run") {
        return Ok(());
    }

    let dir = temp_dir("notes")?;
    let file = dir.join("notes.md");
    std::fs::write(&file, with_section(&body, &notes))
        .map_err(|e| format!("{}: {e}", file.display()))?;
    run_cmd(
        Command::new("gh")
            .current_dir(root())
            .args(["release", "edit", tag, "--notes-file"])
            .arg(&file),
    )?;
    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}

/// `changelog fetch`: every full release's notes, newest first, as the
/// website reads them.
pub fn fetch() -> Result {
    let pages = gh_json(&[
        "--paginate",
        "--slurp",
        "repos/{owner}/{repo}/releases?per_page=100",
    ])?;
    let mut releases: Vec<&Value> = pages
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_array)
        .flatten()
        .filter(|r| r["draft"] == false && r["prerelease"] == false)
        .collect();
    releases.sort_by_key(|r| std::cmp::Reverse(text(r, "published_at")));
    let entries: Vec<Value> = releases.into_iter().map(entry).collect();
    let path = root().join("site/content/changelog.json");
    std::fs::write(&path, format!("{:#}\n", Value::Array(entries)))
        .map_err(|e| format!("{}: {e}", path.display()))
}

/// A release as the website's changelog has it (`src/lib/changelog.ts`).
fn entry(release: &Value) -> Value {
    let body = text(release, "body");
    let notes = section(&body)
        .and_then(Notes::parse)
        .unwrap_or_else(|| from_titles(&body));
    json!({
        "version": text(release, "tag_name").trim_start_matches('v'),
        "date": text(release, "published_at").get(..10).unwrap_or_default(),
        "channel": CHANNEL,
        "summary": notes.summary,
        "changes": notes
            .changes
            .iter()
            .map(|(heading, items)| json!({ "heading": heading, "items": items }))
            .collect::<Vec<_>>(),
    })
}

fn gh_json(args: &[&str]) -> Result<Value> {
    let out = output(Command::new("gh").current_dir(root()).arg("api").args(args))?;
    serde_json::from_str(&out).map_err(|e| format!("gh api {}: {e}", args.join(" ")))
}

fn text(v: &Value, key: &str) -> String {
    v[key].as_str().unwrap_or_default().to_string()
}

/// The notes in a release's body, between the marks.
fn section(body: &str) -> Option<&str> {
    let (_, rest) = body.split_once(START)?;
    rest.split_once(END).map(|(notes, _)| notes)
}

/// The body with `notes` at its top, in place of any it had.
fn with_section(body: &str, notes: &Notes) -> String {
    let rest = match (body.split_once(START), body.split_once(END)) {
        (Some((before, _)), Some((_, after))) => format!("{}{}", before.trim_start(), after.trim()),
        _ => body.trim().to_string(),
    };
    format!("{START}\n{}\n{END}\n\n{rest}\n", notes.markdown())
}

/// The pull requests GitHub's generated notes list, in their order.
fn pull_numbers(body: &str) -> Vec<u64> {
    let mut out = Vec::new();
    for rest in body.split("/pull/").skip(1) {
        let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
        if let Ok(n) = digits.parse()
            && !out.contains(&n)
        {
            out.push(n);
        }
    }
    out
}

/// The heading a pull request's title puts it under, by its type; none for
/// what users don't see.
fn heading_of(title: &str) -> Option<&'static str> {
    let kind = title.split([':', '(', '!']).next().unwrap_or_default();
    match kind.trim() {
        "feat" => Some("New"),
        "fix" => Some("Fixed"),
        "test" | "ci" | "build" | "chore" | "refactor" | "style" | "docs" => None,
        _ => Some("Improved"),
    }
}

/// What a pull request's description says it does: the template's "What and
/// why", or how it starts, without the template's comments.
fn about(body: &str) -> String {
    let mut plain = String::new();
    let mut rest = body;
    while let Some((before, after)) = rest.split_once("<!--") {
        plain.push_str(before);
        rest = after.split_once("-->").map_or("", |(_, r)| r);
    }
    plain.push_str(rest);
    let what = plain
        .split_once("## What and why")
        .map_or(plain.as_str(), |(_, s)| {
            s.split("\n## ").next().unwrap_or(s)
        });
    what.trim().chars().take(4000).collect()
}

/// Notes made from the pull requests' titles, for a release with none.
fn from_titles(body: &str) -> Notes {
    let mut changes: Vec<(String, Vec<String>)> = Vec::new();
    for (_, heading) in HEADINGS {
        let items: Vec<String> = body
            .lines()
            .filter(|l| l.contains("/pull/"))
            .filter_map(|l| l.trim().strip_prefix("* ")?.rsplit_once(" by @"))
            .map(|(title, _)| title)
            .filter(|t| heading_of(t) == Some(heading))
            .map(sentence)
            .collect();
        if !items.is_empty() {
            changes.push((heading.into(), items));
        }
    }
    let summary = if changes.is_empty() {
        "A maintenance release."
    } else {
        "What changed in this release."
    };
    Notes {
        summary: summary.into(),
        changes,
    }
}

/// `fix(vcs): the hint shows` as "The hint shows."
fn sentence(title: &str) -> String {
    let words = title.split_once(": ").map_or(title, |(_, w)| w).trim();
    let mut chars = words.chars();
    let first = chars.next().map(|c| c.to_uppercase().to_string());
    format!(
        "{}{}.",
        first.unwrap_or_default(),
        chars.as_str().trim_end_matches('.')
    )
}

impl Notes {
    fn markdown(&self) -> String {
        let mut s = self.summary.clone();
        for (heading, items) in &self.changes {
            s.push_str(&format!("\n\n### {heading}\n"));
            for item in items {
                s.push_str(&format!("\n- {item}"));
            }
        }
        s
    }

    /// Reads [`Notes::markdown`]'s form back, as someone may have edited it
    /// on GitHub. The website shows plain text, so code marks are dropped.
    fn parse(section: &str) -> Option<Notes> {
        let mut notes = Notes::default();
        let join = |to: &mut String, words: &str| {
            if !to.is_empty() {
                to.push(' ');
            }
            to.push_str(words);
        };
        for line in section.lines().map(str::trim).filter(|l| !l.is_empty()) {
            let line = match line.strip_prefix("* ") {
                Some(item) => format!("- {item}"),
                None => line.to_string(),
            };
            let line = line.replace(['`', '*'], "");
            let line = line.trim();
            if let Some(h) = line.strip_prefix('#') {
                let heading = h.trim_start_matches('#').trim().to_string();
                notes.changes.push((heading, Vec::new()));
            } else if let Some((_, items)) = notes.changes.last_mut() {
                match (line.strip_prefix("- "), items.last_mut()) {
                    (Some(item), _) => items.push(item.trim().to_string()),
                    (None, Some(last)) => join(last, line),
                    (None, None) => items.push(line.to_string()),
                }
            } else {
                join(&mut notes.summary, line);
            }
        }
        notes.changes.retain(|(_, items)| !items.is_empty());
        (!notes.summary.is_empty()).then_some(notes)
    }

    /// The model's answer, if it's what was asked for.
    fn from_answer(answer: &str) -> Result<Notes> {
        let v: Value = serde_json::from_str(answer).map_err(|e| format!("not JSON: {e}"))?;
        let tidy = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
        let mut notes = Notes {
            summary: tidy(v["summary"].as_str().ok_or("no summary")?),
            changes: Vec::new(),
        };
        for (key, heading) in HEADINGS {
            let items = v[key].as_array().ok_or_else(|| format!("no {key} list"))?;
            let items = items
                .iter()
                .map(|i| i.as_str().map(tidy).ok_or("an item isn't text"))
                .collect::<std::result::Result<Vec<_>, _>>()?;
            if !items.is_empty() {
                notes.changes.push((heading.into(), items));
            }
        }
        notes.check()?;
        Ok(notes)
    }

    /// Refuses what the notes never need and a pull request could have
    /// talked the model into: links, HTML, names to notify, walls of text.
    fn check(&self) -> Result {
        let items = self.changes.iter().flat_map(|(_, items)| items);
        if items.clone().count() > 60 {
            return Err("over 60 items".into());
        }
        for (s, most) in std::iter::once((&self.summary, 800)).chain(items.map(|i| (i, 500))) {
            let lower = s.to_lowercase();
            let mut pairs = s.chars().zip(s.chars().skip(1));
            let why = if s.is_empty() {
                "it's empty"
            } else if s.chars().count() > most {
                "it's too long"
            } else if ["http:", "https:", "www.", "]("]
                .iter()
                .any(|l| lower.contains(l))
            {
                "it has a link"
            } else if pairs.any(|(a, b)| {
                (a == '<' && (b.is_alphabetic() || "/!".contains(b)))
                    || (a == '@' && b.is_alphanumeric())
            }) {
                "it has HTML or an @name"
            } else {
                continue;
            };
            return Err(format!("{why}: {s:?}"));
        }
        Ok(())
    }
}

/// A model behind a chat completions API (Mistral's; others' are alike).
struct Model {
    url: String,
    name: String,
    key: String,
    /// The wait before asking again.
    pause: Duration,
}

impl Model {
    /// Asks up to three times: the service may be busy, or the answer
    /// refused.
    fn write(&self, pulls: &[Value]) -> Result<Notes> {
        let mut last = String::new();
        for attempt in 1..=3 {
            if attempt > 1 {
                std::thread::sleep(self.pause);
            }
            match self.ask(pulls).and_then(|a| Notes::from_answer(&a)) {
                Ok(notes) => return Ok(notes),
                Err(e) => {
                    eprintln!("attempt {attempt}: {e}");
                    last = e;
                }
            }
        }
        Err(format!("{} wrote no usable notes: {last}", self.name))
    }

    fn ask(&self, pulls: &[Value]) -> Result<String> {
        let list = json!({ "type": "array", "items": { "type": "string" } });
        let request = json!({
            "model": self.name,
            "messages": [
                { "role": "system", "content": PROMPT },
                { "role": "user", "content": Value::from(pulls).to_string() },
            ],
            // No temperature: Mistral 5 Nano refuses one.
            // It thinks first: 20 pull requests took 11,000 in all, the notes
            // about 800 of them.
            "max_tokens": 40_000,
            "response_format": { "type": "json_schema", "json_schema": {
                "name": "notes",
                "strict": true,
                "schema": {
                    "type": "object",
                    "properties": {
                        "summary": { "type": "string" },
                        "new": list, "improved": list, "fixed": list,
                    },
                    "required": ["summary", "new", "improved", "fixed"],
                    "additionalProperties": false,
                },
            }},
        });
        let response = oxide_net::Request::new("POST", &self.url)
            .header("Content-Type", "application/json")
            .header("Accept", "application/json")
            .header("Authorization", format!("Bearer {}", self.key))
            .follow_redirects(false)
            .timeout(Some(Duration::from_secs(300)))
            .body(request.to_string().into_bytes())
            .send()
            .map_err(|e| format!("couldn't ask {}: {e}", self.name))?;
        let body = response.text();
        if !response.ok() {
            let said: String = body.chars().take(300).collect();
            return Err(format!("{} answered {}: {said}", self.url, response.status));
        }
        let v: Value = serde_json::from_str(&body).map_err(|e| format!("not JSON: {e}"))?;
        if let Some(used) = v.get("usage") {
            println!(
                "tokens: {} in, {} out",
                used["prompt_tokens"], used["completion_tokens"]
            );
        }
        let choice = &v["choices"][0];
        if choice["finish_reason"] != "stop" {
            return Err(format!("it stopped early: {}", choice["finish_reason"]));
        }
        // Text, or a list of chunks: its thinking, then its text.
        let content = &choice["message"]["content"];
        let answer = match content {
            Value::String(s) => s.clone(),
            Value::Array(chunks) => chunks
                .iter()
                .filter(|c| c["type"] == "text")
                .filter_map(|c| c["text"].as_str())
                .collect(),
            _ => String::new(),
        };
        Ok(answer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    const BODY: &str = "## What's Changed\r\n\
        * feat(vcs): Jujutsu (jj) repositories open by @a in https://github.com/o/r/pull/224\r\n\
        * fix(settings): settings aren't overwritten by @a in https://github.com/o/r/pull/232\r\n\
        * perf(editor): smoother scrolling by @a in https://github.com/o/r/pull/235\r\n\
        * ci: caches by @a in https://github.com/o/r/pull/236\r\n\r\n\
        **Full Changelog**: https://github.com/o/r/compare/v1...v2";

    fn sample() -> Notes {
        Notes {
            summary: "Jujutsu repositories open in OxIDE.".into(),
            changes: vec![
                ("New".into(), vec!["Open them.".into(), "Undo it.".into()]),
                ("Fixed".into(), vec!["Settings stay.".into()]),
            ],
        }
    }

    #[test]
    fn notes_go_at_the_top_and_read_back() {
        let once = with_section(BODY, &sample());
        assert!(once.starts_with(START) && once.contains("## What's Changed"));
        assert_eq!(section(&once).and_then(Notes::parse), Some(sample()));
        // Written again, they replace the old ones; the rest is kept.
        let mut other = sample();
        other.summary = "Another.".into();
        let twice = with_section(&once, &other);
        assert_eq!(twice.matches(START).count(), 1);
        assert_eq!(section(&twice).and_then(Notes::parse), Some(other));
        assert_eq!(pull_numbers(&twice), [224, 232, 235, 236]);
    }

    #[test]
    fn notes_edited_on_github_still_read() {
        let edited = "\r\nTwo\r\nlines.\r\n\r\n## New\r\n* Run `oxide`.\r\n- Wrapped\r\n  item.\r\n### Fixed\r\n";
        assert_eq!(
            Notes::parse(edited),
            Some(Notes {
                summary: "Two lines.".into(),
                changes: vec![(
                    "New".into(),
                    vec!["Run oxide.".into(), "Wrapped item.".into()]
                )],
            })
        );
        assert_eq!(Notes::parse("\n\n"), None);
    }

    #[test]
    fn a_release_without_notes_lists_its_titles() {
        let e = entry(&json!({
            "tag_name": "v0.4.0", "published_at": "2027-01-02T03:04:05Z", "body": BODY,
        }));
        assert_eq!(e["version"], "0.4.0");
        assert_eq!(e["date"], "2027-01-02");
        assert_eq!(
            e["changes"],
            json!([
                { "heading": "New", "items": ["Jujutsu (jj) repositories open."] },
                { "heading": "Improved", "items": ["Smoother scrolling."] },
                { "heading": "Fixed", "items": ["Settings aren't overwritten."] },
            ])
        );
        assert_eq!(from_titles("").summary, "A maintenance release.");
    }

    #[test]
    fn a_description_is_its_what_and_why() {
        let body = "<!-- how to -->\n## What and why\n\n<!-- say -->It opens.\n\n## How\n\nWork.";
        assert_eq!(about(body), "It opens.");
        assert_eq!(about("Just words."), "Just words.");
        assert_eq!(about("a<!-- never closed"), "a");
    }

    #[test]
    fn an_answer_that_could_do_harm_is_refused() {
        let answer = |item: &str| {
            json!({ "summary": "S.", "new": [item], "improved": [], "fixed": [] }).to_string()
        };
        assert!(Notes::from_answer(&answer("Compare a < b, and Vec's ▸ menu.")).is_ok());
        for bad in [
            "See https://evil.example.",
            "[Click](x)",
            "<img src=x>",
            "Thanks @someone.",
            "",
            &"x".repeat(501),
        ] {
            assert!(Notes::from_answer(&answer(bad)).is_err(), "{bad}");
        }
        assert!(Notes::from_answer("{}").is_err());
        assert!(Notes::from_answer("Sure! Here").is_err());
    }

    /// A stand-in for the API, giving `answers` in turn; the requests it got.
    fn serve(answers: Vec<(u16, String)>) -> (String, std::thread::JoinHandle<Vec<String>>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!(
            "http://{}/v1/chat/completions",
            listener.local_addr().unwrap()
        );
        let server = std::thread::spawn(move || {
            let mut got = Vec::new();
            for (status, body) in answers {
                let (mut s, _) = listener.accept().unwrap();
                let mut data = Vec::new();
                let mut buf = [0; 4096];
                loop {
                    let n = s.read(&mut buf).unwrap();
                    data.extend_from_slice(&buf[..n]);
                    let text = String::from_utf8_lossy(&data).into_owned();
                    let Some((head, body)) = text.split_once("\r\n\r\n") else {
                        continue;
                    };
                    let length = head
                        .lines()
                        .find_map(|l| {
                            l.to_lowercase()
                                .strip_prefix("content-length:")?
                                .trim()
                                .parse()
                                .ok()
                        })
                        .unwrap_or(0);
                    if n == 0 || body.len() >= length {
                        got.push(text);
                        break;
                    }
                }
                write!(
                    s,
                    "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .unwrap();
            }
            got
        });
        (url, server)
    }

    fn reply(content: Value, finish: &str) -> (u16, String) {
        let v =
            json!({ "choices": [{ "message": { "content": content }, "finish_reason": finish }] });
        (200, v.to_string())
    }

    fn model(url: String) -> Model {
        Model {
            url,
            name: "m".into(),
            key: "secret".into(),
            pause: Duration::ZERO,
        }
    }

    #[test]
    fn a_busy_service_and_a_refused_answer_are_asked_again() {
        let good =
            json!({ "summary": "S.", "new": ["N."], "improved": [], "fixed": [] }).to_string();
        let (url, server) = serve(vec![
            (429, "busy".into()),
            reply(json!(good.replace("N.", "www.evil.example")), "stop"),
            reply(
                json!([{ "type": "thinking", "thinking": [] }, { "type": "text", "text": good }]),
                "stop",
            ),
        ]);
        let notes = model(url).write(&[json!({ "title": "feat: n" })]).unwrap();
        assert_eq!(notes.markdown(), "S.\n\n### New\n\n- N.");
        let got = server.join().unwrap();
        assert!(got[0].starts_with("POST /v1/chat/completions"));
        assert!(
            got[0]
                .to_lowercase()
                .contains("authorization: bearer secret")
        );
        assert!(got[0].contains("json_schema") && got[0].contains("feat: n"));
    }

    #[test]
    fn it_gives_up_after_three_without_saying_the_key() {
        let (url, server) = serve(vec![
            (401, "no".into()),
            reply(json!("{}"), "length"),
            (500, String::new()),
        ]);
        let e = model(url).write(&[]).unwrap_err();
        assert!(e.contains("500") && !e.contains("secret"), "{e}");
        assert_eq!(server.join().unwrap().len(), 3);
    }
}
