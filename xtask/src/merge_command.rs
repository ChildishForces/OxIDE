//! `cargo xtask merge-command run|dismiss`: a repository admin's `/merge`
//! comment on a pull request merges it, for GitHub Mobile, which has no
//! admin bypass (D-1797945764, maintainer). The Merge Command workflow
//! (`.github/workflows/merge-command.yml`) runs it on every new comment.
//!
//! `run` checks that the comment is exactly `/merge` and that its author is
//! an admin, and that the pull request's head was pushed before the comment
//! was made (so a push in the seconds before the run isn't what gets merged).
//! It then approves that commit as `github-actions[bot]`, standing in for the
//! review `main`'s ruleset requires, waits for the ruleset's required checks
//! on it, and merges exactly that commit: squashed, or with a merge commit
//! while another open pull request shares its commits (a stack), which a
//! squash would leave in conflict (D-1798480300). If anything fails, the
//! head moves or the checks fail, it dismisses the approval again, so it
//! never counts for anything but the commit the admin asked for. After the
//! merge it starts PR Checks on `main`, which a merge made with the
//! workflow's token doesn't start by itself (D-1164's caches).
//!
//! Everything goes through `gh api` with the workflow's `GH_TOKEN`; the
//! comment's text comes through the environment, never a script.

use crate::{Result, output};
use std::process::Command;
use std::time::{Duration, Instant};

/// The command, alone in its comment.
const COMMAND: &str = "/merge";
/// The workflow's identity, whose approvals `dismiss` takes back.
const BOT: &str = "github-actions[bot]";
/// How long to wait for the required checks (the tests take about half an
/// hour on macOS); the workflow's own timeout is longer.
const CHECKS_TIMEOUT: Duration = Duration::from_secs(100 * 60);
const POLL: Duration = Duration::from_secs(30);

/// `merge-command run|dismiss`.
pub fn run(args: &[String]) -> Result {
    let ctx = Context::from_env()?;
    match args {
        [cmd] if cmd == "run" => ctx.run(),
        [cmd] if cmd == "dismiss" => ctx.dismiss("The `/merge` run didn't finish."),
        _ => Err("merge-command takes `run` or `dismiss`".into()),
    }
}

/// What the workflow passes in its environment.
struct Context {
    repo: String,
    pr: u64,
    comment_id: u64,
    author: String,
    body: String,
    created_at: String,
}

impl Context {
    fn from_env() -> Result<Context> {
        let var = |name: &str| std::env::var(name).map_err(|_| format!("{name} isn't set"));
        let number = |name: &str| -> Result<u64> {
            var(name)?
                .parse()
                .map_err(|_| format!("{name} isn't a number"))
        };
        Ok(Context {
            repo: var("REPO")?,
            pr: number("PR")?,
            comment_id: number("COMMENT_ID")?,
            author: var("COMMENT_AUTHOR")?,
            body: var("COMMENT_BODY")?,
            created_at: var("COMMENT_CREATED_AT")?,
        })
    }

    fn run(&self) -> Result {
        if !is_command(&self.body) {
            println!("the comment isn't `{COMMAND}`; nothing to do");
            return Ok(());
        }
        self.react("eyes");
        let permission = self.api(&[
            &format!(
                "repos/{}/collaborators/{}/permission",
                self.repo, self.author
            ),
            "--jq",
            ".permission",
        ])?;
        if permission.trim() != "admin" {
            self.reply(&format!(
                "`{COMMAND}` is for the repository's admins; @{} has {} access.",
                self.author,
                permission.trim()
            ));
            return Ok(());
        }
        let pr = self.pull_request()?;
        if let Some(why) = pr.refusal() {
            self.reply(&format!("Not merging: {why}."));
            return Ok(());
        }
        match self.pushed_at(&pr)? {
            Some(pushed) if !after(&pushed, &self.created_at)? => {}
            Some(_) => {
                self.reply(&format!(
                    "Not merging: {} was pushed after the `{COMMAND}` comment. Comment again to merge it.",
                    short(&pr.sha)
                ));
                return Ok(());
            }
            None => {
                self.reply(&format!(
                    "Not merging: couldn't tell when {} was pushed, so it may be newer than the comment. Comment again to merge it.",
                    short(&pr.sha)
                ));
                return Ok(());
            }
        }
        let approved = self.api(&[
            "--method",
            "POST",
            &format!("repos/{}/pulls/{}/reviews", self.repo, self.pr),
            "-f",
            &format!("commit_id={}", pr.sha),
            "-f",
            "event=APPROVE",
            "-f",
            &format!(
                "body=Approved for @{}'s `{COMMAND}` ({}), for this commit only.",
                self.author,
                self.comment_url()
            ),
            "--silent",
        ]);
        if let Err(e) = approved {
            self.reply(
                "Not merging: GitHub Actions couldn't approve the pull request. An admin turns on \
                 Settings ▸ Actions ▸ General ▸ \"Allow GitHub Actions to create and approve pull requests\".",
            );
            return Err(e);
        }
        match self.merge_when_green(&pr) {
            Ok((method, merged)) => {
                self.react("rocket");
                self.reply(&method.report(&pr.sha, &merged));
                // The merge was made with the workflow's token, which starts
                // no workflows: start main's PR Checks run (D-1164).
                if let Err(e) = output(Command::new("gh").args([
                    "workflow",
                    "run",
                    "pr-checks.yml",
                    "--repo",
                    &self.repo,
                    "--ref",
                    "main",
                ])) {
                    eprintln!("warning: couldn't start PR Checks on main: {e}");
                }
                Ok(())
            }
            Err(why) => {
                let dismissed = self.dismiss(&format!("Not merged: {why}"));
                self.reply(&format!("Not merging: {why}. The approval is dismissed."));
                dismissed.and(Err(why))
            }
        }
    }

    /// Waits for the required checks on the approved commit, then merges
    /// exactly it; returns how, and the merge's commit.
    fn merge_when_green(&self, pr: &PullRequest) -> Result<(Method, String)> {
        let required = self.required_checks(&pr.base)?;
        let started = Instant::now();
        loop {
            let head = self.api(&[
                &format!("repos/{}/pulls/{}", self.repo, self.pr),
                "--jq",
                ".head.sha",
            ])?;
            if head.trim() != pr.sha {
                return Err(format!(
                    "the branch moved to {} while waiting for its checks",
                    short(head.trim())
                ));
            }
            let runs = self.api(&[
                "--paginate",
                &format!(
                    "repos/{}/commits/{}/check-runs?per_page=100",
                    self.repo, pr.sha
                ),
                "--jq",
                r#".check_runs[] | "\(.id)\t\(.name)\t\(.status)\t\(.conclusion)""#,
            ])?;
            match checks_state(&required, &parse_runs(&runs)) {
                Checks::Passed => break,
                Checks::Failed(name) => return Err(format!("the required check {name} failed")),
                Checks::Pending if started.elapsed() > CHECKS_TIMEOUT => {
                    return Err("the required checks didn't finish in time".into());
                }
                Checks::Pending => std::thread::sleep(POLL),
            }
        }
        // Asked only now: a pull request may have been stacked on this one
        // while its checks ran.
        let method = Method::for_stack(self.stacked_with()?);
        let merged = self.api(&[
            "--method",
            "PUT",
            &format!("repos/{}/pulls/{}/merge", self.repo, self.pr),
            "-f",
            &format!("merge_method={}", method.name()),
            "-f",
            &format!("sha={}", pr.sha),
            "-f",
            &format!("commit_title={} (#{})", pr.title, self.pr),
            "--jq",
            ".sha",
        ])?;
        Ok((method, merged.trim().to_string()))
    }

    /// The other open pull requests that share commits with this one: those
    /// built on it, or that it's built on.
    fn stacked_with(&self) -> Result<Vec<u64>> {
        let open = self.api(&[
            "--paginate",
            &format!("repos/{}/pulls?state=open&per_page=100", self.repo),
            "--jq",
            ".[].number",
        ])?;
        let ours = self.commits(self.pr)?;
        let mut others = Vec::new();
        for number in open.split_whitespace() {
            let number = number
                .parse()
                .map_err(|_| format!("{number:?} isn't a pull request's number"))?;
            if number != self.pr {
                others.push((number, self.commits(number)?));
            }
        }
        Ok(sharing(&ours, &others))
    }

    /// A pull request's commits that its base doesn't have (GitHub lists
    /// the first 250).
    fn commits(&self, pr: u64) -> Result<Vec<String>> {
        let shas = self.api(&[
            "--paginate",
            &format!("repos/{}/pulls/{pr}/commits?per_page=100", self.repo),
            "--jq",
            ".[].sha",
        ])?;
        Ok(shas.split_whitespace().map(String::from).collect())
    }

    /// Dismisses the workflow's approvals on the pull request.
    fn dismiss(&self, message: &str) -> Result {
        let ids = self.api(&[
            "--paginate",
            &format!("repos/{}/pulls/{}/reviews", self.repo, self.pr),
            "--jq",
            &format!(r#".[] | select(.user.login == "{BOT}" and .state == "APPROVED") | .id"#),
        ])?;
        for id in ids.split_whitespace() {
            self.api(&[
                "--method",
                "PUT",
                &format!(
                    "repos/{}/pulls/{}/reviews/{id}/dismissals",
                    self.repo, self.pr
                ),
                "-f",
                &format!("message={message}"),
                "-f",
                "event=DISMISS",
                "--silent",
            ])?;
        }
        Ok(())
    }

    fn pull_request(&self) -> Result<PullRequest> {
        let fields = self.api(&[
            &format!("repos/{}/pulls/{}", self.repo, self.pr),
            "--jq",
            r#""\(.state)\n\(.draft)\n\(.head.sha)\n\(.head.ref)\n\(.head.repo.full_name)\n\(.base.ref)\n\(.title)""#,
        ])?;
        PullRequest::parse(&fields).ok_or_else(|| format!("couldn't read pull request {}", self.pr))
    }

    /// When the pull request's head commit was pushed to its branch, from
    /// the head repository's activity (pushes and force pushes).
    fn pushed_at(&self, pr: &PullRequest) -> Result<Option<String>> {
        let times = self.api(&[
            &format!(
                "repos/{}/activity?ref=refs/heads/{}&per_page=100",
                pr.head_repo, pr.head_ref
            ),
            "--jq",
            &format!(r#".[] | select(.after == "{}") | .timestamp"#, pr.sha),
        ])?;
        // The newest push of that commit is the one that made it the head.
        Ok(times
            .lines()
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .max()
            .map(String::from))
    }

    /// The contexts `branch`'s rules require to pass.
    fn required_checks(&self, branch: &str) -> Result<Vec<String>> {
        let names = self.api(&[
            &format!("repos/{}/rules/branches/{branch}", self.repo),
            "--jq",
            r#".[] | select(.type == "required_status_checks") | .parameters.required_status_checks[].context"#,
        ])?;
        Ok(names
            .lines()
            .map(|l| l.trim().to_string())
            .filter(|l| !l.is_empty())
            .collect())
    }

    fn comment_url(&self) -> String {
        format!(
            "https://github.com/{}/pull/{}#issuecomment-{}",
            self.repo, self.pr, self.comment_id
        )
    }

    /// Replies on the pull request; a failure is only printed.
    fn reply(&self, text: &str) {
        let posted = self.api(&[
            "--method",
            "POST",
            &format!("repos/{}/issues/{}/comments", self.repo, self.pr),
            "-f",
            &format!("body={text}"),
            "--silent",
        ]);
        if let Err(e) = posted {
            eprintln!("warning: couldn't reply ({e}): {text}");
        }
    }

    /// Reacts to the comment; a failure is only printed.
    fn react(&self, content: &str) {
        let posted = self.api(&[
            "--method",
            "POST",
            &format!(
                "repos/{}/issues/comments/{}/reactions",
                self.repo, self.comment_id
            ),
            "-f",
            &format!("content={content}"),
            "--silent",
        ]);
        if let Err(e) = posted {
            eprintln!("warning: couldn't react: {e}");
        }
    }

    fn api(&self, args: &[&str]) -> Result<String> {
        output(Command::new("gh").arg("api").args(args))
    }
}

/// How a pull request is merged.
#[derive(Debug, PartialEq)]
enum Method {
    /// One commit on `main`.
    Squash,
    /// A merge commit, keeping the commits these open pull requests share
    /// with it: squashed, their copies would conflict with `main`'s.
    Merge(Vec<u64>),
}

impl Method {
    fn for_stack(stacked: Vec<u64>) -> Method {
        if stacked.is_empty() {
            Method::Squash
        } else {
            Method::Merge(stacked)
        }
    }

    /// GitHub's `merge_method`.
    fn name(&self) -> &'static str {
        match self {
            Method::Squash => "squash",
            Method::Merge(_) => "merge",
        }
    }

    /// The reply once it's merged.
    fn report(&self, head: &str, merged: &str) -> String {
        let (head, merged) = (short(head), short(merged));
        match self {
            Method::Squash => format!("Squash-merged {head} as {merged}."),
            Method::Merge(stacked) => {
                let stacked: Vec<String> = stacked.iter().map(|n| format!("#{n}")).collect();
                format!(
                    "Merged {head} as {merged}, with a merge commit: open pull requests share its \
                     commits ({}), and a squash would leave them in conflict.",
                    stacked.join(", ")
                )
            }
        }
    }
}

/// The pull requests in `others` with any of the commits `ours`.
fn sharing(ours: &[String], others: &[(u64, Vec<String>)]) -> Vec<u64> {
    others
        .iter()
        .filter(|(_, commits)| commits.iter().any(|c| ours.contains(c)))
        .map(|(number, _)| *number)
        .collect()
}

struct PullRequest {
    state: String,
    draft: bool,
    sha: String,
    head_ref: String,
    head_repo: String,
    base: String,
    title: String,
}

impl PullRequest {
    /// From `pull_request`'s jq: one field a line, the title last.
    fn parse(fields: &str) -> Option<PullRequest> {
        let mut lines = fields.splitn(7, '\n');
        let mut next = || lines.next().map(|l| l.trim_end_matches('\n').to_string());
        Some(PullRequest {
            state: next()?,
            draft: next()? == "true",
            sha: next()?,
            head_ref: next()?,
            head_repo: next()?,
            base: next()?,
            title: next()?.trim().to_string(),
        })
    }

    /// Why it can't be merged, if it can't.
    fn refusal(&self) -> Option<String> {
        if self.state != "open" {
            Some(format!("the pull request is {}", self.state))
        } else if self.draft {
            Some("the pull request is a draft".into())
        } else {
            None
        }
    }
}

/// Whether a comment is the command: `/merge` alone, spaces around it
/// allowed.
fn is_command(body: &str) -> bool {
    body.trim() == COMMAND
}

/// A check run: its id (later runs of a check have larger ones), name,
/// status and conclusion.
#[derive(Debug, PartialEq)]
struct Run {
    id: u64,
    name: String,
    status: String,
    conclusion: String,
}

fn parse_runs(text: &str) -> Vec<Run> {
    text.lines()
        .filter_map(|line| {
            let mut f = line.split('\t');
            Some(Run {
                id: f.next()?.parse().ok()?,
                name: f.next()?.to_string(),
                status: f.next()?.to_string(),
                conclusion: f.next()?.to_string(),
            })
        })
        .collect()
}

#[derive(Debug, PartialEq)]
enum Checks {
    Passed,
    Pending,
    Failed(String),
}

/// The required checks' state on a commit, from its newest run of each.
fn checks_state(required: &[String], runs: &[Run]) -> Checks {
    let mut pending = false;
    for name in required {
        let latest = runs.iter().filter(|r| &r.name == name).max_by_key(|r| r.id);
        match latest {
            None => pending = true,
            Some(r) if r.status != "completed" => pending = true,
            Some(r) if matches!(r.conclusion.as_str(), "success" | "neutral" | "skipped") => {}
            Some(_) => return Checks::Failed(name.clone()),
        }
    }
    if pending {
        Checks::Pending
    } else {
        Checks::Passed
    }
}

/// Whether time `a` is after `b`, both GitHub's ISO 8601 UTC times
/// (`2026-12-22T10:00:00Z`, fractions of a second and `+00:00` allowed).
fn after(a: &str, b: &str) -> Result<bool> {
    Ok(seconds(a)? > seconds(b)?)
}

/// An ISO 8601 UTC time as whole seconds, comparable with another.
fn seconds(t: &str) -> Result<u64> {
    let bad = || format!("{t:?} isn't a UTC time");
    let t = t.trim();
    let t = t
        .strip_suffix('Z')
        .or_else(|| t.strip_suffix("+00:00"))
        .ok_or_else(bad)?;
    let t = t.split('.').next().ok_or_else(bad)?;
    let digits: String = t.chars().filter(char::is_ascii_digit).collect();
    if digits.len() != 14 {
        return Err(bad());
    }
    digits.parse().map_err(|_| bad())
}

fn short(sha: &str) -> &str {
    sha.get(..7).unwrap_or(sha)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_merge_alone_is_the_command() {
        assert!(is_command("/merge"));
        assert!(is_command("  /merge\n"));
        assert!(!is_command("/merge now"));
        assert!(!is_command("please /merge"));
        assert!(!is_command("/Merge"));
    }

    #[test]
    fn times_compare_by_the_second() {
        assert!(after("2026-12-22T10:00:01Z", "2026-12-22T10:00:00Z").unwrap());
        assert!(!after("2026-12-22T10:00:00.900Z", "2026-12-22T10:00:00Z").unwrap());
        assert!(!after("2026-12-21T23:59:59+00:00", "2026-12-22T00:00:00Z").unwrap());
        assert!(after("2026-12-22T10:00:00", "2026-12-22T09:00:00Z").is_err());
    }

    fn run(id: u64, name: &str, status: &str, conclusion: &str) -> Run {
        Run {
            id,
            name: name.into(),
            status: status.into(),
            conclusion: conclusion.into(),
        }
    }

    #[test]
    fn the_newest_run_of_each_required_check_decides() {
        let required = vec!["Clippy".to_string(), "Tests".to_string()];
        let mut runs = vec![
            run(1, "Clippy", "completed", "failure"),
            run(2, "Tests", "in_progress", "null"),
        ];
        assert_eq!(
            checks_state(&required, &runs),
            Checks::Failed("Clippy".into())
        );
        runs.push(run(3, "Clippy", "completed", "success"));
        assert_eq!(checks_state(&required, &runs), Checks::Pending);
        runs.push(run(4, "Tests", "completed", "skipped"));
        runs.push(run(5, "Coverage", "completed", "failure"));
        assert_eq!(checks_state(&required, &runs), Checks::Passed);
        assert_eq!(
            checks_state(&required, &runs[..1]),
            Checks::Failed("Clippy".into())
        );
        assert_eq!(checks_state(&required, &[]), Checks::Pending);
    }

    #[test]
    fn check_runs_are_read_from_tab_separated_lines() {
        assert_eq!(
            parse_runs("7\tFormatting\tcompleted\tsuccess\nnot a run\n"),
            vec![run(7, "Formatting", "completed", "success")]
        );
    }

    #[test]
    fn a_pull_requests_fields_are_read_with_the_title_last() {
        let pr = PullRequest::parse(
            "open\nfalse\nabc1234def\nmy-branch\nowner/repo\nmain\nfeat: a title: with colons\n",
        )
        .unwrap();
        assert_eq!(pr.sha, "abc1234def");
        assert_eq!(pr.head_repo, "owner/repo");
        assert_eq!(pr.title, "feat: a title: with colons");
        assert!(pr.refusal().is_none());
        let draft = PullRequest::parse("open\ntrue\na\nb\nc\nmain\nt").unwrap();
        assert!(draft.refusal().is_some());
    }

    #[test]
    fn a_stack_is_merged_with_a_merge_commit_and_the_rest_squashed() {
        let shas = |s: &str| s.split(' ').map(String::from).collect::<Vec<_>>();
        // 2 is built on 1, which gained `d` since; 3 is on its own.
        let (one, two, three) = (shas("a d"), shas("a b"), shas("c"));
        let of_one = sharing(&one, &[(2, two.clone()), (3, three.clone())]);
        assert_eq!(of_one, [2]);
        assert_eq!(Method::for_stack(of_one).name(), "merge");
        // 1 merged, so no longer open: the last of the stack is squashed.
        let of_two = sharing(&two, &[(3, three)]);
        assert_eq!(Method::for_stack(of_two), Method::Squash);
        assert_eq!(Method::Squash.name(), "squash");
        assert!(
            Method::Merge(vec![2, 5])
                .report("abc1234def", "1234567890")
                .starts_with("Merged abc1234 as 1234567, with a merge commit: open pull requests share its commits (#2, #5)")
        );
    }

    #[test]
    fn the_workflow_passes_the_comment_through_the_environment() {
        let workflow =
            std::fs::read_to_string(crate::root().join(".github/workflows/merge-command.yml"))
                .unwrap();
        // Anyone can comment: their text must never be pasted into a script.
        for line in workflow.lines().filter(|l| l.contains("run:")) {
            assert!(
                !line.contains("${{"),
                "a run step expands an expression: {line}"
            );
        }
        assert!(workflow.contains("COMMENT_BODY: ${{ github.event.comment.body }}"));
        // It runs main's code, never the pull request's.
        assert!(!workflow.contains("ref:"));
    }
}
