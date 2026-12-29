//! Version control's tools for agents that publish (D-1146): pushing a
//! branch and creating a pull request on GitHub, as Git ▸ Push and Create
//! Pull Request do, and listing the repository's pull requests, as the
//! Pull Requests window does. They use OxIDE's own machinery: the Push
//! dialog's (`oxide_git::push`: never forced, rejections told apart) and
//! the GitHub account signed in to OxIDE (no `gh` needed).
//!
//! Pushing and creating publish, so they're asked about first, as runs
//! are (D-700), unless brave mode is on, and in Safe Mode wait for the
//! project's trust (a push runs the repository's `pre-push` hook). What's
//! asked about is worked out first, off the UI thread (a [`GitPlan`]), and
//! what's then done is exactly that: the branch, the remote and branch it
//! goes to, the commits, the pull request's base, title and description.

use std::sync::mpsc::Receiver;

use oxide_ui::kit::WidgetTree;
use oxide_vcs::{PushError, PushInfo, PushRequest, Repository};
use serde_json::{Value, json};

use crate::Workbench;
use crate::agent_tools::{ToolCall, text};
use crate::git;
use crate::github;
use crate::github_dialogs::NewPr;

/// The title of the question before publishing.
pub(crate) const PUBLISH_TITLE: &str = "Publish on the Agent's Behalf?";

/// The tools' names that publish (asked about first).
pub(crate) const PUBLISHING: [&str; 2] = ["push_branch", "create_pull_request"];

fn tool(name: &str, description: &str, props: Value, required: &[&str], read_only: bool) -> Value {
    let mut t = json!({
        "name": name,
        "description": description,
        "inputSchema": { "type": "object", "properties": props, "required": required },
    });
    if read_only {
        t["annotations"] = json!({ "readOnlyHint": true });
    }
    t
}

/// The tools' descriptions, for `tools/list`.
pub fn tools() -> Vec<Value> {
    let branch = |what: &str| json!({ "type": "string", "description": what });
    vec![
        tool(
            "push_branch",
            "Push a local branch (default: the current one) to its remote, as Git ▸ Push does: to its upstream, or to `origin` under the same name with the upstream set. Never forced: a remote branch with commits the local one hasn't is refused (pull or rebase first). The user is asked first. Answers with what was pushed.",
            json!({ "branch": branch("The local branch (default: the current one).") }),
            &[],
            false,
        ),
        tool(
            "create_pull_request",
            "Create a pull request on GitHub of a branch (default: the current one) into a base (default: the repository's default branch), as Git ▸ Create Pull Request does, with the GitHub account signed in to OxIDE. The branch is pushed first if the remote doesn't have all of it. The user is asked first. Answers with the pull request's number and page; if the branch already has an open one, says which instead.",
            json!({
                "title": { "type": "string", "description": "The title: what the change gives, as a release note would say it." },
                "body": { "type": "string", "description": "The description (Markdown): what changed and why, and what was checked." },
                "base": branch("The branch to merge into (default: the repository's default branch)."),
                "head": branch("The local branch to propose (default: the current one)."),
                "draft": { "type": "boolean", "description": "Create it as a draft (default false)." },
            }),
            &["title"],
            false,
        ),
        tool(
            "list_pull_requests",
            "The repository's pull requests on GitHub, most recently updated first, as the Pull Requests window lists them: each one's number, title, status, author, branch, base and page.",
            json!({
                "state": { "type": "string", "enum": ["open", "closed", "all"], "description": "Default open." },
                "head": branch("Only those whose branch has this name."),
            }),
            &[],
            true,
        ),
    ]
}

/// What a push or pull request would do, worked out before it's asked
/// about, and done as it was shown.
#[derive(Clone, Debug)]
pub(crate) struct GitPlan {
    /// The dialog's lead line, and what it shows.
    pub first: String,
    pub rows: Vec<(String, String)>,
    /// The push (none: the remote has the branch already).
    pub push: Option<PushRequest>,
    /// The pull request: its repository, account, branch at the remote,
    /// and what it says.
    pub pr: Option<(github::Repo, github::Account, String, NewPr)>,
    /// Any other change to a repository, and the call that asked for it.
    pub act: Option<(
        crate::ide_tools_vcs::Act,
        Option<std::sync::Arc<crate::ide_tools_vcs::Ask>>,
    )>,
}

/// A plan still being worked out.
pub(crate) type PlanRx = Receiver<Result<GitPlan, String>>;

/// "3 commits", "1 commit".
fn commits(n: usize) -> String {
    if n == 1 {
        "1 commit".into()
    } else {
        format!("{n} commits")
    }
}

/// The commits pushed, newest first, at most 20 shown.
fn commit_lines(info: &PushInfo) -> String {
    let mut s: Vec<String> = info
        .commits
        .iter()
        .take(20)
        .map(|c| format!("{} {}", &c.id[..c.id.len().min(8)], c.summary))
        .collect();
    if info.commits.len() > 20 {
        s.push(format!("… and {} more", info.commits.len() - 20));
    }
    s.join("\n")
}

/// The push `info` describes, or why there's none to make: a branch the
/// remote has moved on from is refused (never forced).
fn push_of(info: &PushInfo, branch: &str) -> Result<Option<PushRequest>, String> {
    let Some(remote) = info.remote.clone() else {
        return Err("The repository has no remote to push to.".into());
    };
    if info.diverged > 0 {
        return Err(format!(
            "{remote}/{} has {} this branch hasn't: pull or rebase first (pushes are never forced).",
            info.target,
            commits(info.diverged)
        ));
    }
    if info.target_exists && info.commits.is_empty() {
        return Ok(None);
    }
    Ok(Some(PushRequest {
        remote,
        branch: branch.to_string(),
        target: info.target.clone(),
        set_upstream: !info.has_upstream,
        force: None,
        tags: None,
        no_verify: false,
    }))
}

/// The dialog's row for a push.
fn push_row(info: &PushInfo, p: &PushRequest) -> (String, String) {
    let mut to = format!(
        "{} to {}/{}",
        commits(info.commits.len()),
        p.remote,
        p.target
    );
    if !info.target_exists {
        to.push_str(" (a new branch there)");
    }
    if p.set_upstream {
        to.push_str(", set as its upstream");
    }
    if info.pre_push_hook {
        to.push_str("; the repository's pre-push hook runs");
    }
    ("Push".into(), to)
}

/// `push_branch`'s plan, off the UI thread.
fn plan_push(vcs: &dyn Repository, branch: &str, who: &str) -> Result<GitPlan, String> {
    let info = git::remote(vcs)?.outgoing(Some(branch), None, None)?;
    let push = push_of(&info, branch)?;
    let Some(p) = push else {
        return Err(format!(
            "Nothing to push: {}/{} has all of {branch}.",
            info.remote.as_deref().unwrap_or("origin"),
            info.target
        ));
    };
    let rows = vec![
        ("Branch".into(), branch.to_string()),
        push_row(&info, &p),
        ("Commits".into(), commit_lines(&info)),
    ];
    Ok(GitPlan {
        first: format!("{who} wants to push a branch:"),
        rows,
        push: Some(p),
        pr: None,
        act: None,
    })
}

/// What creating a pull request asks for.
struct PrAsk {
    head: String,
    base: Option<String>,
    title: String,
    body: String,
    draft: bool,
}

/// `create_pull_request`'s plan, off the UI thread: the base (the
/// default branch unless named), the push it needs, and no pull request
/// open for the branch already.
fn plan_pr(
    vcs: &dyn Repository,
    repo: &github::Repo,
    account: &github::Account,
    ask: PrAsk,
    who: &str,
) -> Result<GitPlan, String> {
    let token = github::token(account)
        .ok_or_else(|| format!("No token for {}: log in again.", account.title()))?;
    let api = account.api();
    let remote = crate::remote_of(repo).to_string();
    let base = match ask.base {
        Some(b) => b,
        None => github::default_branch(&api, &token, repo)?,
    };
    let info = git::remote(vcs)?.outgoing(Some(&ask.head), Some(&remote), None)?;
    if info.target == base {
        return Err(format!(
            "{} would go to {remote}/{base}, the base itself: create the pull request from another branch.",
            ask.head
        ));
    }
    let push = push_of(&info, &ask.head)?;
    // The pull request's commits: the branch's that the base hasn't.
    let ahead = git::hosting(vcs)?
        .proposed(&remote, &base, &ask.head)
        .map(|c| c.len())
        .map_err(|e| format!("Can't compare {} with {remote}/{base}: {e}", ask.head))?;
    if ahead == 0 {
        return Err(format!(
            "{} has no commits that {remote}/{base} hasn't: nothing to propose.",
            ask.head
        ));
    }
    let open = github::get(
        &api,
        &token,
        &format!(
            "repos/{}/pulls?state=open&head={}:{}",
            repo.full(),
            repo.owner,
            info.target
        ),
    )?;
    if let Some(pr) = open
        .as_array()
        .and_then(|a| a.iter().find_map(github::parse_pr))
    {
        return Err(format!(
            "{} already has an open pull request: #{} {} ({}). Push to update it (push_branch).",
            ask.head, pr.number, pr.title, pr.url
        ));
    }
    let mut rows = vec![
        (
            "Repository".into(),
            format!("{} on {}", repo.full(), repo.server),
        ),
        (
            "Branch".into(),
            format!("{} into {base} ({})", info.target, commits(ahead)),
        ),
    ];
    if let Some(p) = &push {
        rows.push(push_row(&info, p));
    }
    rows.push(("Title".into(), ask.title.clone()));
    if !ask.body.trim().is_empty() {
        rows.push(("Description".into(), ask.body.clone()));
    }
    if ask.draft {
        rows.push(("Draft".into(), "Yes".into()));
    }
    Ok(GitPlan {
        first: format!(
            "{who} wants to create a pull request on GitHub as {}:",
            account.login
        ),
        rows,
        push,
        pr: Some((
            repo.clone(),
            account.clone(),
            info.target,
            NewPr {
                base,
                title: ask.title,
                body: ask.body,
                draft: ask.draft,
            },
        )),
        act: None,
    })
}

/// Do what `plan` says, off the UI thread: the push, then the pull
/// request. The call's answer.
fn carry_out(vcs: &dyn Repository, plan: GitPlan) -> Value {
    let mut said = Vec::new();
    if let Some(p) = &plan.push {
        let pushed = git::remote(vcs).map_err(PushError::Other);
        match pushed.and_then(|r| r.push(p)) {
            Ok(s) => said.push(s),
            Err(PushError::Rejected(e)) => {
                return text(
                    format!(
                        "Push rejected: {}/{} has commits this branch hasn't (pull or rebase first).\n{e}",
                        p.remote, p.target
                    ),
                    true,
                );
            }
            Err(PushError::Other(e)) => return text(format!("Push failed: {e}"), true),
        }
    }
    if let Some((repo, account, head, new)) = plan.pr {
        let Some(token) = github::token(&account) else {
            return text(
                format!("No token for {}: log in again.", account.title()),
                true,
            );
        };
        match github::create_pr(&account.api(), &token, &repo, &head, &new) {
            Ok(url) => {
                let n = url.rsplit('/').next().unwrap_or("");
                said.push(format!("Created pull request #{n}: {url}"));
            }
            Err(e) => {
                said.push(format!("Creating the pull request failed: {e}"));
                return text(said.join("\n"), true);
            }
        }
    }
    text(said.join("\n"), false)
}

/// `list_pull_requests`' answer, off the UI thread.
fn list(repo: &github::Repo, account: &github::Account, state: &str, head: &str) -> Value {
    let Some(token) = github::token(account) else {
        return text(
            format!("No token for {}: log in again.", account.title()),
            true,
        );
    };
    match github::list_prs(&account.api(), &token, repo, state) {
        Ok(prs) => {
            let out: Vec<Value> = prs
                .iter()
                .filter(|p| head.is_empty() || p.head_ref == head)
                .map(|p| {
                    json!({
                        "number": p.number,
                        "title": p.title,
                        "status": p.status(),
                        "author": p.author,
                        "branch": p.head_ref,
                        "repository": p.head_repo,
                        "base": p.base_ref,
                        "updated": p.updated,
                        "url": p.url,
                    })
                })
                .collect();
            text(
                serde_json::to_string_pretty(&out).unwrap_or_default(),
                false,
            )
        }
        Err(e) => text(e, true),
    }
}

impl Workbench {
    /// The repository's GitHub and account for a tool, or why not.
    fn tool_github(&self) -> Result<(github::Repo, github::Account), String> {
        self.pr_context().map_err(|e| {
            if self.github_repo.is_some() {
                format!("{e} Log in with Git ▸ Manage GitHub Accounts….")
            } else {
                format!("{e} The repository has no remote on GitHub.")
            }
        })
    }

    /// One of version control's publishing or listing tools.
    pub(crate) fn git_tool(&mut self, call: ToolCall) {
        let a = &call.arguments;
        let s = |k: &str| a[k].as_str().unwrap_or("").trim().to_string();
        let Some(vcs) = self.git.vcs().cloned() else {
            return self.tool_fail(&call, "The project isn't under version control.");
        };
        let branch = |key: &str| -> Result<String, String> {
            let b = s(key);
            if !b.is_empty() {
                return Ok(b);
            }
            self.git
                .branches
                .current
                .clone()
                .ok_or_else(|| "HEAD is detached: check out a branch, or name one.".into())
        };
        let who = self.caller_who(call.from);
        let work: Box<dyn FnOnce() -> Result<GitPlan, String> + Send> = match call.name.as_str() {
            "list_pull_requests" => {
                let (repo, account) = match self.tool_github() {
                    Ok(c) => c,
                    Err(e) => return self.tool_fail(&call, e),
                };
                let state = match s("state").as_str() {
                    "" => "open".to_string(),
                    st @ ("open" | "closed" | "all") => st.to_string(),
                    other => {
                        return self
                            .tool_fail(&call, format!("No state {other}: open, closed or all."));
                    }
                };
                let head = s("head");
                return self.answer_on_worker(call, move || list(&repo, &account, &state, &head));
            }
            "push_branch" => {
                let b = match branch("branch") {
                    Ok(b) => b,
                    Err(e) => return self.tool_fail(&call, e),
                };
                Box::new(move || plan_push(&*vcs, &b, &who))
            }
            _ => {
                let title = s("title");
                if title.is_empty() {
                    return self.tool_fail(&call, "Give the pull request a title (`title`).");
                }
                let (repo, account) = match self.tool_github() {
                    Ok(c) => c,
                    Err(e) => return self.tool_fail(&call, e),
                };
                let head = match branch("head") {
                    Ok(b) => b,
                    Err(e) => return self.tool_fail(&call, e),
                };
                let base = Some(s("base")).filter(|b| !b.is_empty());
                let ask = PrAsk {
                    head,
                    base,
                    title,
                    body: a["body"].as_str().unwrap_or("").to_string(),
                    draft: a["draft"].as_bool().unwrap_or(false),
                };
                Box::new(move || plan_pr(&*vcs, &repo, &account, ask, &who))
            }
        };
        self.work_out(call, work);
    }

    /// Work a plan out off the UI thread; it's asked about once it's here.
    pub(crate) fn work_out(
        &mut self,
        call: ToolCall,
        work: impl FnOnce() -> Result<GitPlan, String> + Send + 'static,
    ) {
        let (tx, rx) = std::sync::mpsc::channel();
        let wake = self.waker.clone();
        std::thread::spawn(move || {
            let _ = tx.send(work());
            if let Some(w) = wake {
                w.wake();
            }
        });
        self.tool_waits
            .push(crate::ide_tools::Wait::Plan { call, plan: rx });
    }

    /// A plan worked out: asked about (unless brave mode), or done.
    pub(crate) fn git_plan_ready(&mut self, tree: &mut WidgetTree, call: ToolCall, plan: GitPlan) {
        if self.settings.bool(crate::ide_tools::BRAVE_KEY) {
            return self.carry_out_plan(tree, call, plan);
        }
        let (title, label) = match &plan.act {
            Some((act, _)) => act.asked(),
            None if plan.pr.is_some() => (PUBLISH_TITLE, "Create Pull Request"),
            None => (PUBLISH_TITLE, "Push"),
        };
        let (overlay, choice, brave, shown) = crate::ide_tools::consent_dialog(
            tree,
            title,
            &plan.first,
            &plan.rows,
            &[label, "Cancel"],
        );
        self.tool_waits.push(crate::ide_tools::Wait::Confirm {
            call,
            overlay,
            choice,
            brave,
            shown,
            plan: Some(Box::new(plan)),
        });
    }

    /// Push and create as `plan` says (the IDE's branches are refreshed
    /// when it's done, in `run_tool_waits`).
    pub(crate) fn carry_out_plan(&mut self, tree: &mut WidgetTree, call: ToolCall, plan: GitPlan) {
        if plan.act.is_some() {
            return self.carry_out_act(tree, call, plan);
        }
        let Some(vcs) = self.git.vcs().cloned() else {
            return self.tool_fail(&call, "The project isn't under version control.");
        };
        self.answer_on_worker(call, move || carry_out(&*vcs, plan));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn g(d: &Path, a: &[&str]) -> String {
        oxide_git::cli::git(d, a).unwrap()
    }

    /// A clone of a bare remote, on `main` with one commit pushed, and
    /// `feat` with one more not pushed.
    fn repo(name: &str) -> (std::path::PathBuf, std::path::PathBuf) {
        let base =
            std::env::temp_dir().join(format!("oxide-gittools-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        g(&base, &["init", "-q", "--bare", "-b", "main", "up.git"]);
        g(&base, &["clone", "-q", "up.git", "work"]);
        let dir = base.join("work").canonicalize().unwrap();
        g(&dir, &["config", "user.email", "t@t"]);
        g(&dir, &["config", "user.name", "T"]);
        g(&dir, &["symbolic-ref", "HEAD", "refs/heads/main"]);
        std::fs::write(dir.join("a.txt"), "a\n").unwrap();
        g(&dir, &["add", "."]);
        g(&dir, &["commit", "-qm", "one"]);
        g(&dir, &["push", "-q", "-u", "origin", "main"]);
        g(&dir, &["switch", "-q", "-c", "feat"]);
        std::fs::write(dir.join("f.txt"), "f\n").unwrap();
        g(&dir, &["add", "."]);
        g(&dir, &["commit", "-qm", "Feature"]);
        (base, dir)
    }

    /// A new branch's push: to origin under its name, its upstream set,
    /// its commit shown; done, then nothing left to push.
    #[test]
    fn a_push_is_planned_then_done_as_shown() {
        let (base, dir) = repo("push");
        let plan = plan_push(&*git::find(&dir).unwrap(), "feat", "An agent").unwrap();
        let p = plan.push.clone().unwrap();
        assert_eq!((p.remote.as_str(), p.target.as_str()), ("origin", "feat"));
        assert!(p.set_upstream && p.force.is_none() && !p.no_verify);
        let rows: String = plan
            .rows
            .iter()
            .map(|(l, t)| format!("{l}: {t}\n"))
            .collect();
        assert!(
            rows.contains("1 commit to origin/feat (a new branch there), set as its upstream"),
            "{rows}"
        );
        assert!(rows.contains("Feature"), "{rows}");
        let v = carry_out(&*git::find(&dir).unwrap(), plan);
        assert_eq!(v["isError"], json!(false), "{v}");
        assert_eq!(
            g(&base.join("up.git"), &["log", "-1", "--format=%s", "feat"]),
            "Feature"
        );
        let e = plan_push(&*git::find(&dir).unwrap(), "feat", "An agent").unwrap_err();
        assert!(e.starts_with("Nothing to push"), "{e}");
        let _ = std::fs::remove_dir_all(&base);
    }

    /// A remote branch with commits the local one hasn't: refused before
    /// anything is asked, never forced.
    #[test]
    fn a_diverged_branch_is_refused() {
        let (base, dir) = repo("diverged");
        g(&dir, &["push", "-q", "-u", "origin", "feat"]);
        g(&dir, &["reset", "-q", "--hard", "main"]);
        std::fs::write(dir.join("g.txt"), "g\n").unwrap();
        g(&dir, &["add", "."]);
        g(&dir, &["commit", "-qm", "Other"]);
        let e = plan_push(&*git::find(&dir).unwrap(), "feat", "An agent").unwrap_err();
        assert!(
            e.contains("origin/feat has 1 commit this branch hasn't"),
            "{e}"
        );
        let _ = std::fs::remove_dir_all(&base);
    }

    /// A pull request against a mock of GitHub's API: the default branch
    /// as its base, the branch pushed first, created as shown; a branch
    /// with one open already is told so.
    #[test]
    fn a_pull_request_is_planned_then_created() {
        github::use_mock_store();
        let (base, dir) = repo("pr");
        let (api, log) = github::tests::mock(vec![
            (
                "GET",
                "/repos/octo/hello",
                200,
                r#"{"default_branch":"main"}"#.into(),
            ),
            ("GET", "/repos/octo/hello/pulls", 200, "[]".into()),
            (
                "POST",
                "/repos/octo/hello/pulls",
                201,
                r#"{"html_url":"https://github.com/octo/hello/pull/12"}"#.into(),
            ),
        ]);
        let account = github::Account {
            server: api.clone(),
            login: "me".into(),
        };
        github::store_token(&account, "t").unwrap();
        let repo = github::Repo {
            server: api.clone(),
            owner: "octo".into(),
            name: "hello".into(),
            remote: "origin".into(),
        };
        let ask = || PrAsk {
            head: "feat".into(),
            base: None,
            title: "Features".into(),
            body: "Adds f.".into(),
            draft: false,
        };
        let plan = plan_pr(
            &*git::find(&dir).unwrap(),
            &repo,
            &account,
            ask(),
            "An MCP client",
        )
        .unwrap();
        assert!(
            plan.first
                .starts_with("An MCP client wants to create a pull request")
        );
        let rows: String = plan
            .rows
            .iter()
            .map(|(l, t)| format!("{l}: {t}\n"))
            .collect();
        assert!(rows.contains("Branch: feat into main (1 commit)"), "{rows}");
        assert!(rows.contains("Push: 1 commit to origin/feat"), "{rows}");
        assert!(
            rows.contains("Title: Features") && rows.contains("Description: Adds f."),
            "{rows}"
        );
        let v = carry_out(&*git::find(&dir).unwrap(), plan);
        let said = v["content"][0]["text"].as_str().unwrap_or("").to_string();
        assert_eq!(v["isError"], json!(false), "{said}");
        assert!(
            said.contains("Created pull request #12: https://github.com/octo/hello/pull/12"),
            "{said}"
        );
        assert!(said.contains("Pushed feat to origin/feat"), "{said}");
        let asked = log.lock().unwrap().clone();
        assert!(
            asked
                .iter()
                .any(|l| l.starts_with("POST /repos/octo/hello/pulls ")
                    && l.contains(r#""head":"feat""#)
                    && l.contains(r#""base":"main""#)
                    && l.contains(r#""title":"Features""#)),
            "{asked:?}"
        );
        assert!(
            asked.iter().any(|l| l.contains("head=octo:feat")),
            "{asked:?}"
        );
        // The base itself, or a branch with nothing new: refused.
        let mut on_main = ask();
        on_main.head = "main".into();
        let e = plan_pr(&*git::find(&dir).unwrap(), &repo, &account, on_main, "x").unwrap_err();
        assert!(e.contains("the base itself"), "{e}");
        let _ = std::fs::remove_dir_all(&base);
    }

    /// A branch that already has an open pull request: named, nothing
    /// asked.
    #[test]
    fn an_open_pull_request_is_named() {
        github::use_mock_store();
        let (base, dir) = repo("open");
        let pr = r#"{"number":7,"title":"Feature","state":"open","draft":false,"merged_at":null,
            "user":{"login":"ann"},"head":{"ref":"feat","sha":"x","repo":{"full_name":"octo/hello"}},
            "base":{"ref":"main"},"body":"","updated_at":"2026-11-30T10:00:00Z",
            "html_url":"https://github.com/octo/hello/pull/7","labels":[],"requested_reviewers":[]}"#;
        let (api, _) = github::tests::mock(vec![(
            "GET",
            "/repos/octo/hello/pulls",
            200,
            format!("[{pr}]"),
        )]);
        let account = github::Account {
            server: api.clone(),
            login: "me".into(),
        };
        github::store_token(&account, "t").unwrap();
        let repo = github::Repo {
            server: api,
            owner: "octo".into(),
            name: "hello".into(),
            remote: "origin".into(),
        };
        let ask = PrAsk {
            head: "feat".into(),
            base: Some("main".into()),
            title: "x".into(),
            body: String::new(),
            draft: false,
        };
        let e = plan_pr(&*git::find(&dir).unwrap(), &repo, &account, ask, "x").unwrap_err();
        assert!(
            e.contains("already has an open pull request: #7 Feature"),
            "{e}"
        );
        let listed = list(&repo, &account, "open", "feat");
        let t = listed["content"][0]["text"].as_str().unwrap();
        assert!(
            t.contains("\"number\": 7") && t.contains("\"status\": \"Open\""),
            "{t}"
        );
        let none = list(&repo, &account, "open", "other");
        assert_eq!(none["content"][0]["text"].as_str().unwrap(), "[]");
        let _ = std::fs::remove_dir_all(&base);
    }
}
