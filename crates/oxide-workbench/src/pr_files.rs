//! A pull request's changed files as GitHub's Files changed shows them
//! (D-1150): each file's patch (REST's `pulls/{n}/files`), your Viewed
//! marks (GraphQL's), and the patch read into hunks and lines.

use serde_json::Value;

use crate::github::{Pr, Repo, get, graphql};

/// A changed file: its path (and the one it was renamed from), GitHub's
/// status word (`added`, `removed`, `modified`, `renamed`…), its counts,
/// its patch (none when it's binary or too big to show) and whether you've
/// marked it viewed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChangedFile {
    pub path: String,
    pub previous: Option<String>,
    pub status: String,
    pub additions: u64,
    pub deletions: u64,
    pub patch: Option<String>,
    pub viewed: bool,
}

impl ChangedFile {
    /// The status as the tree's letter: added, deleted or modified.
    pub fn letter(&self) -> char {
        match self.status.as_str() {
            "added" | "copied" => 'A',
            "removed" => 'D',
            _ => 'M',
        }
    }
}

/// The most pages of files read (GitHub lists at most 3,000).
const MAX_PAGES: usize = 30;

/// A pull request's changed files, in GitHub's order, with your Viewed
/// marks.
pub fn pr_files(api: &str, token: &str, repo: &Repo, pr: &Pr) -> Result<Vec<ChangedFile>, String> {
    let mut files = Vec::new();
    for page in 1..=MAX_PAGES {
        let v = get(
            api,
            token,
            &format!(
                "repos/{}/pulls/{}/files?per_page=100&page={page}",
                repo.full(),
                pr.number
            ),
        )?;
        let got = parse_files(&v);
        let n = got.len();
        files.extend(got);
        if n < 100 {
            break;
        }
    }
    let viewed = viewed(api, token, repo, pr.number).unwrap_or_default();
    for f in &mut files {
        f.viewed = viewed.contains(&f.path);
    }
    Ok(files)
}

/// REST's files.
pub fn parse_files(v: &Value) -> Vec<ChangedFile> {
    let s = |x: &Value| x.as_str().unwrap_or("").to_string();
    v.as_array()
        .into_iter()
        .flatten()
        .map(|f| ChangedFile {
            path: s(&f["filename"]),
            previous: f["previous_filename"].as_str().map(str::to_string),
            status: s(&f["status"]),
            additions: f["additions"].as_u64().unwrap_or(0),
            deletions: f["deletions"].as_u64().unwrap_or(0),
            patch: f["patch"].as_str().map(str::to_string),
            // Not REST's: a file's own (`OXIDE_PR_FILES`'s) mark.
            viewed: f["viewed"].as_bool().unwrap_or(false),
        })
        .collect()
}

const VIEWED_QUERY: &str = "query($o:String!,$r:String!,$n:Int!,$after:String){repository(owner:$o,name:$r){pullRequest(number:$n){\
files(first:100,after:$after){pageInfo{hasNextPage endCursor} nodes{path viewerViewedState}}}}}";

/// The files you've marked viewed.
fn viewed(api: &str, token: &str, repo: &Repo, n: u64) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    let mut after = Value::Null;
    for _ in 0..MAX_PAGES {
        let d = graphql(
            api,
            token,
            VIEWED_QUERY,
            serde_json::json!({ "o": repo.owner, "r": repo.name, "n": n, "after": after }),
        )?;
        let files = &d["repository"]["pullRequest"]["files"];
        out.extend(
            files["nodes"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|f| f["viewerViewedState"].as_str() == Some("VIEWED"))
                .filter_map(|f| f["path"].as_str().map(str::to_string)),
        );
        if !files["pageInfo"]["hasNextPage"].as_bool().unwrap_or(false) {
            break;
        }
        after = files["pageInfo"]["endCursor"].clone();
    }
    Ok(out)
}

/// A line of a patch: context, added or removed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Context,
    Added,
    Removed,
}

/// A patch's line: its kind, its numbers in the old and new versions
/// (1-based, where it's in them), its text, and whether the file has no
/// newline after it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub kind: Kind,
    pub old: Option<u32>,
    pub new: Option<u32>,
    pub text: String,
    pub no_newline: bool,
}

impl Line {
    /// The side and line a comment on it goes on: the new version's,
    /// except for a removed line.
    pub fn target(&self) -> (&'static str, u32) {
        match (self.kind, self.old, self.new) {
            (Kind::Removed, Some(o), _) => ("LEFT", o),
            (_, _, Some(n)) => ("RIGHT", n),
            (_, Some(o), _) => ("LEFT", o),
            _ => ("RIGHT", 0),
        }
    }
}

/// A hunk: its `@@` line and where it starts in each version.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Hunk {
    pub header: String,
    pub old_start: u32,
    pub new_start: u32,
    pub lines: Vec<Line>,
}

impl Hunk {
    /// The last line of the new version it shows (0 for none).
    pub fn new_end(&self) -> u32 {
        self.lines
            .iter()
            .filter_map(|l| l.new)
            .max()
            .unwrap_or(self.new_start.saturating_sub(1))
    }
}

/// A unified diff's hunks.
pub fn parse_patch(patch: &str) -> Vec<Hunk> {
    let mut hunks: Vec<Hunk> = Vec::new();
    let (mut old, mut new) = (0u32, 0u32);
    for raw in patch.lines() {
        if let Some(rest) = raw.strip_prefix("@@") {
            let (o, n) = hunk_starts(rest);
            old = o;
            new = n;
            hunks.push(Hunk {
                header: raw.to_string(),
                old_start: o,
                new_start: n,
                lines: Vec::new(),
            });
            continue;
        }
        let Some(h) = hunks.last_mut() else { continue };
        if raw.starts_with('\\') {
            if let Some(l) = h.lines.last_mut() {
                l.no_newline = true;
            }
            continue;
        }
        let (kind, text) = match raw.as_bytes().first() {
            Some(b'+') => (Kind::Added, &raw[1..]),
            Some(b'-') => (Kind::Removed, &raw[1..]),
            Some(b' ') => (Kind::Context, &raw[1..]),
            _ => (Kind::Context, raw),
        };
        let (o, n) = match kind {
            Kind::Added => {
                new += 1;
                (None, Some(new - 1))
            }
            Kind::Removed => {
                old += 1;
                (Some(old - 1), None)
            }
            Kind::Context => {
                old += 1;
                new += 1;
                (Some(old - 1), Some(new - 1))
            }
        };
        h.lines.push(Line {
            kind,
            old: o,
            new: n,
            text: text.to_string(),
            no_newline: false,
        });
    }
    hunks
}

/// `-12,7 +12,9 @@ fn x()` → (12, 12).
fn hunk_starts(rest: &str) -> (u32, u32) {
    let mut old = 0;
    let mut new = 0;
    for part in rest.split_whitespace() {
        if part.starts_with("@@") {
            break;
        }
        let num = |p: &str| {
            p.split(',')
                .next()
                .and_then(|x| x.parse::<u32>().ok())
                .unwrap_or(0)
        };
        if let Some(p) = part.strip_prefix('-') {
            old = num(p);
        } else if let Some(p) = part.strip_prefix('+') {
            new = num(p);
        }
    }
    (old, new)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_patch_reads_into_numbered_lines() {
        let p = "@@ -1,3 +1,4 @@ fn main()\n one\n-two\n+zwei\n+drei\n three\n\\ No newline at end of file\n@@ -10,2 +11,2 @@\n ten\n-eleven\n+elf";
        let h = parse_patch(p);
        assert_eq!(h.len(), 2);
        assert_eq!((h[0].old_start, h[0].new_start), (1, 1));
        let l = &h[0].lines;
        assert_eq!(l.len(), 5);
        assert_eq!((l[0].old, l[0].new), (Some(1), Some(1)));
        assert_eq!(
            (l[1].kind, l[1].old, l[1].new),
            (Kind::Removed, Some(2), None)
        );
        assert_eq!((l[2].kind, l[2].new), (Kind::Added, Some(2)));
        assert_eq!((l[3].kind, l[3].new), (Kind::Added, Some(3)));
        assert_eq!((l[4].old, l[4].new), (Some(3), Some(4)));
        assert!(l[4].no_newline);
        assert_eq!(h[0].new_end(), 4);
        assert_eq!((h[1].old_start, h[1].new_start), (10, 11));
        assert_eq!(h[1].lines[2].target(), ("RIGHT", 12));
        assert_eq!(h[1].lines[1].target(), ("LEFT", 11));
        // A new file's hunk.
        let h = parse_patch("@@ -0,0 +1,2 @@\n+a\n+b");
        assert_eq!(h[0].lines[1].new, Some(2));
    }

    #[test]
    fn files_and_viewed_marks_are_read() {
        let files = serde_json::json!([
            { "filename": "src/a.rs", "status": "modified", "additions": 2, "deletions": 1,
              "patch": "@@ -1 +1,2 @@\n-a\n+b\n+c" },
            { "filename": "logo.png", "status": "added", "additions": 0, "deletions": 0 },
            { "filename": "src/new.rs", "previous_filename": "src/old.rs", "status": "renamed",
              "additions": 0, "deletions": 0 }
        ]);
        let viewed = serde_json::json!({ "data": { "repository": { "pullRequest": { "files": {
            "pageInfo": { "hasNextPage": false },
            "nodes": [ { "path": "src/a.rs", "viewerViewedState": "VIEWED" },
                       { "path": "logo.png", "viewerViewedState": "UNVIEWED" } ] } } } } });
        let (api, log) = crate::github::tests::mock(vec![
            (
                "GET",
                "/repos/octo/hello/pulls/7/files",
                200,
                files.to_string(),
            ),
            ("POST", "/graphql", 200, viewed.to_string()),
        ]);
        let repo = Repo {
            server: "https://github.com".into(),
            owner: "octo".into(),
            name: "hello".into(),
            remote: "origin".into(),
        };
        let pr = Pr {
            number: 7,
            ..Default::default()
        };
        let f = pr_files(&api, "t", &repo, &pr).unwrap();
        assert_eq!(f.len(), 3);
        assert!(f[0].viewed && !f[1].viewed);
        assert_eq!(f[1].patch, None);
        assert_eq!(f[1].letter(), 'A');
        assert_eq!(f[2].previous.as_deref(), Some("src/old.rs"));
        assert!(log.lock().unwrap()[0].contains("per_page=100&page=1"));
    }
}
