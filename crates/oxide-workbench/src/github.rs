//! GitHub (S15), IntelliJ's GitHub plugin: accounts on github.com or a
//! GitHub Enterprise server, signed in with a token (D-880: pasted in, or
//! taken from an installed, signed-in GitHub CLI), each token kept in the
//! system's secret store (`keyring`: the macOS Keychain, Windows'
//! Credential Manager, the Secret Service) and never in OxIDE's files;
//! the REST API through OxIDE's HTTP client (D-767); and where a
//! repository's files are on the web (Open on GitHub).
//!
//! Every call here may block (the network, the secret store): off the UI
//! thread.

use std::path::Path;

use serde_json::Value;

/// The secret store's service name for the tokens.
const SERVICE: &str = "OxIDE GitHub";

/// A signed-in account: its server (`github.com`, an Enterprise host, or
/// in tests a `http://127.0.0.1:port` mock) and its login.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Account {
    pub server: String,
    pub login: String,
}

impl Account {
    /// What its token is kept under: `login@server`.
    pub fn key(&self) -> String {
        format!("{}@{}", self.login, self.server)
    }

    /// The REST API's base URL.
    pub fn api(&self) -> String {
        api_base(&self.server)
    }

    /// "octocat (github.com)".
    pub fn title(&self) -> String {
        format!("{} ({})", self.login, self.server)
    }
}

/// The REST API's base URL for `server`: api.github.com, an Enterprise
/// server's `/api/v3`, or a URL given whole (tests).
pub fn api_base(server: &str) -> String {
    if server.starts_with("http://") || server.starts_with("https://") {
        server.trim_end_matches('/').to_string()
    } else if server == "github.com" {
        "https://api.github.com".into()
    } else {
        format!("https://{server}/api/v3")
    }
}

/// A server as typed ("https://github.example.com/", "GitHub.com") made
/// plain: its host, lower case.
pub fn normalize_server(s: &str) -> String {
    let s = s.trim();
    if s.starts_with("http://127.0.0.1") || s.starts_with("http://localhost") {
        return s.trim_end_matches('/').to_string();
    }
    let s = s
        .trim_start_matches("https://")
        .trim_start_matches("http://")
        .trim_end_matches('/');
    let s = s.strip_prefix("api.").unwrap_or(s);
    if s.is_empty() {
        "github.com".into()
    } else {
        s.to_lowercase()
    }
}

/// The secret store's entry for an account's token (`service`: GitHub's
/// or, S24, GitLab's).
fn entry(service: &str, a: &Account) -> Result<keyring::Entry, String> {
    keyring::Entry::new(service, &a.key()).map_err(|e| e.to_string())
}

/// The tokens read or kept this run, by account: the secret store is
/// asked once (it may ask the user), and its answer kept in memory only.
static TOKENS: std::sync::Mutex<Option<std::collections::HashMap<String, String>>> =
    std::sync::Mutex::new(None);

fn cached(key: &str) -> Option<String> {
    TOKENS.lock().ok()?.as_ref()?.get(key).cloned()
}

fn cache(key: &str, token: Option<&str>) {
    if let Ok(mut t) = TOKENS.lock() {
        let map = t.get_or_insert_with(Default::default);
        match token {
            Some(v) => {
                map.insert(key.to_string(), v.to_string());
            }
            None => {
                map.remove(key);
            }
        }
    }
}

/// Passwords (S19, IntelliJ's Settings ▸ Passwords): kept in the
/// system's secret store (the Keychain on macOS), or for this run only.
static IN_MEMORY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Keep passwords for this run only (`true`), or in the secret store.
pub fn set_passwords_in_memory(on: bool) {
    IN_MEMORY.store(on, std::sync::atomic::Ordering::Relaxed);
}

fn in_memory() -> bool {
    IN_MEMORY.load(std::sync::atomic::Ordering::Relaxed)
}

/// Keep `token` for `a` in the secret store (or, with passwords kept in
/// memory, for this run only).
pub fn store_token(a: &Account, token: &str) -> Result<(), String> {
    store_token_in(SERVICE, a, token)
}

/// `store_token` under `service` (S24: GitLab's accounts).
pub fn store_token_in(service: &str, a: &Account, token: &str) -> Result<(), String> {
    if !in_memory() {
        entry(service, a)?
            .set_password(token)
            .map_err(|e| format!("Can't keep the token: {e}"))?;
    }
    cache(&format!("{service}/{}", a.key()), Some(token));
    Ok(())
}

/// `a`'s token, from the secret store (once a run).
pub fn token(a: &Account) -> Option<String> {
    token_in(SERVICE, a)
}

/// `token` under `service` (S24).
pub fn token_in(service: &str, a: &Account) -> Option<String> {
    let key = format!("{service}/{}", a.key());
    if let Some(t) = cached(&key) {
        return Some(t);
    }
    if in_memory() {
        return None;
    }
    let t = entry(service, a).ok()?.get_password().ok()?;
    cache(&key, Some(&t));
    Some(t)
}

/// Forget `a`'s token.
pub fn forget_token(a: &Account) {
    forget_token_in(SERVICE, a);
}

/// `forget_token` under `service` (S24).
pub fn forget_token_in(service: &str, a: &Account) {
    cache(&format!("{service}/{}", a.key()), None);
    if let Ok(e) = entry(service, a) {
        let _ = e.delete_credential();
    }
}

/// Tests: the mock secret store, never the real one.
#[cfg(test)]
pub fn use_mock_store() {
    keyring::set_default_credential_builder(keyring::mock::default_credential_builder());
}

/// An API call: `method` on `path` (relative to the API's base, or a
/// whole URL), with `body` as JSON. The answer's JSON, or GitHub's
/// message.
pub fn call(
    api: &str,
    token: &str,
    method: &str,
    path: &str,
    body: Option<&Value>,
) -> Result<Value, String> {
    let url = if path.starts_with("http") {
        path.to_string()
    } else {
        format!("{api}/{}", path.trim_start_matches('/'))
    };
    let mut r = oxide_net::Request::new(method, url)
        .header("Authorization", format!("Bearer {token}"))
        .header("Accept", "application/vnd.github+json")
        .header("X-GitHub-Api-Version", "2022-11-28")
        .timeout(Some(std::time::Duration::from_secs(30)));
    if let Some(b) = body {
        r = r
            .header("Content-Type", "application/json")
            .body(b.to_string().into_bytes());
    }
    let resp = r.send().map_err(|e| e.to_string())?;
    let json: Value = if resp.body.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&resp.body).unwrap_or(Value::Null)
    };
    if resp.ok() {
        Ok(json)
    } else {
        let msg = json["message"]
            .as_str()
            .map(str::to_string)
            .unwrap_or_else(|| format!("{} {}", resp.status, resp.reason));
        Err(match resp.status {
            401 => format!("The token was refused: {msg}"),
            _ => msg,
        })
    }
}

pub fn get(api: &str, token: &str, path: &str) -> Result<Value, String> {
    call(api, token, "GET", path, None)
}

/// Log In with Token: the account the token belongs to (`GET /user`).
pub fn whoami(server: &str, token: &str) -> Result<Account, String> {
    let server = normalize_server(server);
    let u = get(&api_base(&server), token, "user")?;
    let login = u["login"]
        .as_str()
        .ok_or("GitHub didn't say whose token it is")?
        .to_string();
    Ok(Account { server, login })
}

/// Share Project on GitHub (S24): a new repository of the account's,
/// `POST /user/repos`. Its clone URL and its page.
pub fn create_repo(
    api: &str,
    token: &str,
    name: &str,
    private: bool,
    description: &str,
) -> Result<(String, String), String> {
    let body = serde_json::json!({
        "name": name,
        "private": private,
        "description": description,
    });
    let v = call(api, token, "POST", "user/repos", Some(&body))?;
    let clone = v["clone_url"]
        .as_str()
        .ok_or("GitHub didn't give the repository's address")?
        .to_string();
    let page = v["html_url"].as_str().unwrap_or(&clone).to_string();
    Ok((clone, page))
}

/// The accounts, from their file (the tokens aren't in it).
pub fn load_accounts(file: &Path) -> Vec<Account> {
    let v: Value = std::fs::read_to_string(file)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or(Value::Null);
    v.as_array()
        .map(|a| {
            a.iter()
                .filter_map(|x| {
                    Some(Account {
                        server: x["server"].as_str()?.to_string(),
                        login: x["login"].as_str()?.to_string(),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

pub fn save_accounts(file: &Path, accounts: &[Account]) -> Result<(), String> {
    if let Some(d) = file.parent() {
        std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    let v: Vec<Value> = accounts
        .iter()
        .map(|a| serde_json::json!({ "server": a.server, "login": a.login }))
        .collect();
    let text = serde_json::to_string_pretty(&v).map_err(|e| e.to_string())?;
    std::fs::write(file, text).map_err(|e| e.to_string())
}

/// A repository on a GitHub server, from a remote's URL (https, `git@`
/// or `ssh://`): its server, owner and name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Repo {
    pub server: String,
    pub owner: String,
    pub name: String,
    /// The git remote it's at (`origin`), when known.
    pub remote: String,
}

impl Repo {
    /// `owner/name`.
    pub fn full(&self) -> String {
        format!("{}/{}", self.owner, self.name)
    }

    /// Its page: `https://server/owner/name`.
    pub fn web(&self) -> String {
        format!("https://{}/{}/{}", self.server, self.owner, self.name)
    }
}

pub fn repo_of(url: &str) -> Option<Repo> {
    let url = url.trim();
    let (host, path) = if let Some(rest) = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        .or_else(|| url.strip_prefix("ssh://"))
        .or_else(|| url.strip_prefix("git://"))
    {
        let rest = rest.rsplit_once('@').map_or(rest, |(_, r)| r);
        let (host, path) = rest.split_once('/')?;
        // `host:port` (ssh's port) isn't part of the web address.
        (host.split(':').next()?.to_string(), path.to_string())
    } else {
        // `git@host:owner/name.git`
        let rest = url.split_once('@').map_or(url, |(_, r)| r);
        let (host, path) = rest.split_once(':')?;
        (host.to_string(), path.to_string())
    };
    let path = path.trim_end_matches('/').trim_end_matches(".git");
    let mut parts = path.split('/');
    let (owner, name) = (parts.next()?, parts.next()?);
    if owner.is_empty() || name.is_empty() || host.is_empty() {
        return None;
    }
    let host = host.to_lowercase();
    let server = host.strip_prefix("ssh.").unwrap_or(&host).to_string();
    Some(Repo {
        server,
        owner: owner.to_string(),
        name: name.to_string(),
        remote: String::new(),
    })
}

/// Open on GitHub: a file at a commit, its lines (`#L3` or `#L3-L7`,
/// 1-based) when given; a folder as a tree.
pub fn blob_url(
    repo: &Repo,
    commit: &str,
    rel: &str,
    folder: bool,
    lines: Option<(usize, usize)>,
) -> String {
    let kind = if folder { "tree" } else { "blob" };
    let rel: String = rel
        .split('/')
        .map(|s| {
            s.bytes()
                .map(|b| match b {
                    b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                        (b as char).to_string()
                    }
                    _ => format!("%{b:02X}"),
                })
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("/");
    let mut url = format!("{}/{kind}/{commit}/{rel}", repo.web());
    match lines {
        Some((a, b)) if b > a => url.push_str(&format!("#L{a}-L{b}")),
        Some((a, _)) => url.push_str(&format!("#L{a}")),
        None => {}
    }
    url
}

/// A commit's page.
pub fn commit_url(repo: &Repo, commit: &str) -> String {
    format!("{}/commit/{commit}", repo.web())
}

/// A pull request, as the Pull Requests window shows it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pr {
    pub number: u64,
    pub title: String,
    /// `open` or `closed`.
    pub state: String,
    pub draft: bool,
    pub merged: bool,
    pub author: String,
    /// Its branch, and the repository it's in (`owner/name`: a fork's, or
    /// this one's).
    pub head_ref: String,
    pub head_repo: String,
    pub head_sha: String,
    pub base_ref: String,
    pub body: String,
    /// ISO 8601.
    pub updated: String,
    pub url: String,
    pub labels: Vec<String>,
    pub reviewers: Vec<String>,
    /// GraphQL's id (review threads, viewed marks), and the base's commit.
    pub node_id: String,
    pub base_sha: String,
}

impl Pr {
    /// "Open", "Draft", "Merged", "Closed".
    pub fn status(&self) -> &'static str {
        if self.merged {
            "Merged"
        } else if self.state == "closed" {
            "Closed"
        } else if self.draft {
            "Draft"
        } else {
            "Open"
        }
    }
}

fn strs(v: &Value, key: &str) -> Vec<String> {
    v.as_array()
        .map(|a| {
            a.iter()
                .filter_map(|x| x[key].as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

/// A pull request from the API's JSON.
pub fn parse_pr(v: &Value) -> Option<Pr> {
    let s = |x: &Value| x.as_str().unwrap_or("").to_string();
    Some(Pr {
        number: v["number"].as_u64()?,
        title: s(&v["title"]),
        state: s(&v["state"]),
        draft: v["draft"].as_bool().unwrap_or(false),
        merged: !v["merged_at"].is_null() || v["merged"].as_bool().unwrap_or(false),
        author: s(&v["user"]["login"]),
        head_ref: s(&v["head"]["ref"]),
        head_repo: s(&v["head"]["repo"]["full_name"]),
        head_sha: s(&v["head"]["sha"]),
        base_ref: s(&v["base"]["ref"]),
        body: s(&v["body"]),
        updated: s(&v["updated_at"]),
        url: s(&v["html_url"]),
        labels: strs(&v["labels"], "name"),
        reviewers: strs(&v["requested_reviewers"], "login"),
        node_id: s(&v["node_id"]),
        base_sha: s(&v["base"]["sha"]),
    })
}

/// The pull requests in `state` (`open`, `closed`, `all`), most recently
/// updated first.
pub fn list_prs(api: &str, token: &str, repo: &Repo, state: &str) -> Result<Vec<Pr>, String> {
    let v = get(
        api,
        token,
        &format!(
            "repos/{}/pulls?state={state}&sort=updated&direction=desc&per_page=100",
            repo.full()
        ),
    )?;
    Ok(v.as_array()
        .map(|a| a.iter().filter_map(parse_pr).collect())
        .unwrap_or_default())
}

/// A pull request's conversation as Markdown, oldest first: its
/// description, comments, reviews (approved, changes requested) and
/// review comments on lines.
pub fn timeline(api: &str, token: &str, repo: &Repo, pr: &Pr) -> Result<String, String> {
    let r = repo.full();
    let n = pr.number;
    let comments = get(
        api,
        token,
        &format!("repos/{r}/issues/{n}/comments?per_page=100"),
    )?;
    let reviews = get(
        api,
        token,
        &format!("repos/{r}/pulls/{n}/reviews?per_page=100"),
    )?;
    let lines = get(
        api,
        token,
        &format!("repos/{r}/pulls/{n}/comments?per_page=100"),
    )?;
    let mut items: Vec<(String, String)> = Vec::new();
    let s = |x: &Value| x.as_str().unwrap_or("").to_string();
    for c in comments.as_array().into_iter().flatten() {
        items.push((
            s(&c["created_at"]),
            format!(
                "**{}** commented · {}\n\n{}",
                s(&c["user"]["login"]),
                day(&s(&c["created_at"])),
                s(&c["body"])
            ),
        ));
    }
    for c in reviews.as_array().into_iter().flatten() {
        let what = match c["state"].as_str().unwrap_or("") {
            "APPROVED" => "approved these changes",
            "CHANGES_REQUESTED" => "requested changes",
            "DISMISSED" => "had a review dismissed",
            "PENDING" => continue,
            _ => "reviewed",
        };
        let body = s(&c["body"]);
        items.push((
            s(&c["submitted_at"]),
            format!(
                "**{}** {what} · {}{}",
                s(&c["user"]["login"]),
                day(&s(&c["submitted_at"])),
                if body.is_empty() {
                    String::new()
                } else {
                    format!("\n\n{body}")
                }
            ),
        ));
    }
    for c in lines.as_array().into_iter().flatten() {
        let line = c["line"]
            .as_u64()
            .or(c["original_line"].as_u64())
            .unwrap_or(0);
        items.push((
            s(&c["created_at"]),
            format!(
                "**{}** commented on `{}:{line}` · {}\n\n{}",
                s(&c["user"]["login"]),
                s(&c["path"]),
                day(&s(&c["created_at"])),
                s(&c["body"])
            ),
        ));
    }
    items.sort_by(|a, b| a.0.cmp(&b.0));
    let mut md = format!(
        "# {} #{}\n\n{} · **{}** wants to merge `{}` into `{}`\n\n",
        pr.title,
        pr.number,
        pr.status(),
        pr.author,
        pr.head_ref,
        pr.base_ref
    );
    if !pr.labels.is_empty() {
        md.push_str(&format!("Labels: {}\n\n", pr.labels.join(", ")));
    }
    if !pr.reviewers.is_empty() {
        md.push_str(&format!(
            "Review requested from: {}\n\n",
            pr.reviewers.join(", ")
        ));
    }
    md.push_str(if pr.body.trim().is_empty() {
        "*No description provided.*"
    } else {
        pr.body.trim()
    });
    for (_, item) in items {
        md.push_str("\n\n---\n\n");
        md.push_str(&item);
    }
    Ok(md)
}

/// One pull request, as it is now.
/// Sync Fork (S19, IntelliJ's): the fork's original as the `upstream`
/// remote (added, or the one there reused), fetched, and the current
/// branch rebased onto the original's default branch.
pub fn sync_fork(
    root: &std::path::Path,
    api: &str,
    token: &str,
    repo: &Repo,
) -> Result<String, String> {
    let v = get(api, token, &format!("/repos/{}", repo.full()))?;
    let parent = &v["parent"];
    if v["fork"] != Value::Bool(true) || parent.is_null() {
        return Err(format!("{} isn't a fork", repo.full()));
    }
    let url = parent["clone_url"]
        .as_str()
        .ok_or("GitHub gave no address for the original")?;
    let branch = parent["default_branch"].as_str().unwrap_or("main");
    sync_fork_with(root, url, branch)
}

/// [`sync_fork`]'s Git part: `upstream` at `url`, `branch` rebased onto.
pub fn sync_fork_with(root: &std::path::Path, url: &str, branch: &str) -> Result<String, String> {
    use oxide_git::cli::git;
    match git(root, &["remote", "get-url", "upstream"]) {
        Ok(_) => {}
        Err(_) => {
            git(root, &["remote", "add", "upstream", url])?;
        }
    }
    git(root, &["fetch", "upstream"])?;
    git(root, &["rebase", &format!("upstream/{branch}")])
        .map(|o| format!("Synced with upstream/{branch}\n{o}"))
}

pub fn get_pr(api: &str, token: &str, repo: &Repo, n: u64) -> Result<Pr, String> {
    let v = get(api, token, &format!("repos/{}/pulls/{n}", repo.full()))?;
    parse_pr(&v).ok_or_else(|| format!("No pull request #{n}"))
}

/// The repository's default branch (`main`).
pub fn default_branch(api: &str, token: &str, repo: &Repo) -> Result<String, String> {
    let v = get(api, token, &format!("repos/{}", repo.full()))?;
    Ok(v["default_branch"].as_str().unwrap_or("main").to_string())
}

/// Create a pull request of `head` into `base`; its page.
pub fn create_pr(
    api: &str,
    token: &str,
    repo: &Repo,
    head: &str,
    new: &crate::github_dialogs::NewPr,
) -> Result<String, String> {
    let v = call(
        api,
        token,
        "POST",
        &format!("repos/{}/pulls", repo.full()),
        Some(&serde_json::json!({
            "title": new.title,
            "head": head,
            "base": new.base,
            "body": new.body,
            "draft": new.draft,
        })),
    )?;
    Ok(v["html_url"].as_str().unwrap_or("").to_string())
}

/// Merge a pull request: `merge`, `squash` or `rebase`.
pub fn merge_pr(
    api: &str,
    token: &str,
    repo: &Repo,
    n: u64,
    method: &str,
) -> Result<String, String> {
    let v = call(
        api,
        token,
        "PUT",
        &format!("repos/{}/pulls/{n}/merge", repo.full()),
        Some(&serde_json::json!({ "merge_method": method })),
    )?;
    Ok(v["message"].as_str().unwrap_or("Merged").to_string())
}

/// Close (`closed`) or reopen (`open`) a pull request.
pub fn set_pr_state(
    api: &str,
    token: &str,
    repo: &Repo,
    n: u64,
    state: &str,
) -> Result<String, String> {
    call(
        api,
        token,
        "PATCH",
        &format!("repos/{}/pulls/{n}", repo.full()),
        Some(&serde_json::json!({ "state": state })),
    )
    .map(|_| String::new())
}

/// The people who can review: the repository's collaborators.
pub fn collaborators(api: &str, token: &str, repo: &Repo) -> Result<Vec<String>, String> {
    let v = get(
        api,
        token,
        &format!("repos/{}/collaborators?per_page=100", repo.full()),
    )?;
    Ok(strs(&v, "login"))
}

/// Ask `logins` to review.
pub fn request_reviewers(
    api: &str,
    token: &str,
    repo: &Repo,
    n: u64,
    logins: &[String],
) -> Result<String, String> {
    call(
        api,
        token,
        "POST",
        &format!("repos/{}/pulls/{n}/requested_reviewers", repo.full()),
        Some(&serde_json::json!({ "reviewers": logins })),
    )
    .map(|_| String::new())
}

/// Comment on a pull request's conversation.
pub fn comment(api: &str, token: &str, repo: &Repo, n: u64, body: &str) -> Result<String, String> {
    call(
        api,
        token,
        "POST",
        &format!("repos/{}/issues/{n}/comments", repo.full()),
        Some(&serde_json::json!({ "body": body })),
    )
    .map(|_| String::new())
}

/// Delete a branch on the server.
pub fn delete_branch(api: &str, token: &str, repo: &Repo, branch: &str) -> Result<String, String> {
    call(
        api,
        token,
        "DELETE",
        &format!("repos/{}/git/refs/heads/{branch}", repo.full()),
        None,
    )
    .map(|_| String::new())
}

/// The account's repositories (its own, its organizations', those it
/// collaborates on), most recently pushed first: `owner/name` and the
/// HTTPS clone URL.
pub fn user_repos(api: &str, token: &str) -> Result<Vec<(String, String)>, String> {
    let v = get(
        api,
        token,
        "user/repos?per_page=100&sort=pushed&affiliation=owner,collaborator,organization_member",
    )?;
    Ok(v.as_array()
        .map(|a| {
            a.iter()
                .filter_map(|r| {
                    Some((
                        r["full_name"].as_str()?.to_string(),
                        r["clone_url"].as_str()?.to_string(),
                    ))
                })
                .collect()
        })
        .unwrap_or_default())
}

/// GraphQL's endpoint for an API base: `…/graphql`, an Enterprise
/// server's `/api/graphql`.
pub fn graphql_url(api: &str) -> String {
    match api.strip_suffix("/api/v3") {
        Some(host) => format!("{host}/api/graphql"),
        None => format!("{}/graphql", api.trim_end_matches('/')),
    }
}

/// Before Grant GitHub Access asks the GitHub CLI (D-1149): whether its
/// account on `a`'s server is `a`, since its token is what OxIDE keeps.
pub fn check_cli_account(a: &Account) -> Result<(), String> {
    // Tests never ask the user's own GitHub CLI (or GitHub).
    if cfg!(test) {
        return Err("The GitHub CLI isn't asked in tests.".into());
    }
    let t = oxide_git::forge::gh_token(&a.server).ok_or_else(|| {
        format!(
            "The GitHub CLI isn't installed or isn't signed in to {} (gh auth login).",
            a.server
        )
    })?;
    let who = whoami(&a.server, &t)?;
    if who.login != a.login {
        return Err(format!(
            "The GitHub CLI is signed in as {}, not {} (gh auth switch).",
            who.login, a.login
        ));
    }
    Ok(())
}

/// After the CLI's refresh: its new token kept for `a`.
pub fn keep_cli_token(a: &Account) -> Result<Account, String> {
    check_cli_account(a)?;
    let t = oxide_git::forge::gh_token(&a.server).ok_or("The GitHub CLI has no token.")?;
    store_token(a, &t)?;
    Ok(a.clone())
}

/// The scope GitHub said a token lacks, from its refusal ("… requires one
/// of the following scopes: ['read:org', 'read:discussion'], but your token
/// has only been granted …"): the first it names.
pub fn missing_scope(e: &str) -> Option<String> {
    let list = e.split_once("following scopes:")?.1;
    let list = &list[..list.find(']')?];
    let first = list.split(',').next()?;
    let scope = first
        .trim()
        .trim_start_matches('[')
        .trim()
        .trim_matches(['\'', '"']);
    (!scope.is_empty()).then(|| scope.to_string())
}

/// A GraphQL query or mutation: its `data`, or GitHub's first error.
pub fn graphql(api: &str, token: &str, query: &str, vars: Value) -> Result<Value, String> {
    let v = call(
        api,
        token,
        "POST",
        &graphql_url(api),
        Some(&serde_json::json!({ "query": query, "variables": vars })),
    )?;
    if let Some(e) = v["errors"].as_array().and_then(|a| a.first()) {
        return Err(e["message"].as_str().unwrap_or("GraphQL error").to_string());
    }
    Ok(v["data"].clone())
}

/// A comment in a review thread.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReviewComment {
    /// REST's id (replies, reactions).
    pub id: u64,
    pub author: String,
    pub body: String,
    pub created: String,
}

/// A review thread on a line: GraphQL's id (resolve), resolved or not,
/// the file, the line (1-based) and side (`RIGHT`: the new version,
/// `LEFT`: the old), its comments, oldest first.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Thread {
    pub id: String,
    pub resolved: bool,
    pub path: String,
    pub line: usize,
    pub side: String,
    pub comments: Vec<ReviewComment>,
}

/// A changed file in a pull request, and whether you've marked it viewed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PrFile {
    pub path: String,
    pub additions: u64,
    pub deletions: u64,
    /// `ADDED`, `DELETED`, `MODIFIED`, `RENAMED`…
    pub change: String,
    pub viewed: bool,
}

const REVIEW_QUERY: &str = "query($o:String!,$r:String!,$n:Int!){repository(owner:$o,name:$r){pullRequest(number:$n){\
reviewThreads(first:100){nodes{id isResolved path line originalLine diffSide comments(first:100){nodes{databaseId author{login} body createdAt}}}}\
files(first:100){nodes{path additions deletions changeType viewerViewedState}}}}}";

/// A pull request's files (with your viewed marks) and review threads.
pub fn review(
    api: &str,
    token: &str,
    repo: &Repo,
    n: u64,
) -> Result<(Vec<PrFile>, Vec<Thread>), String> {
    let d = graphql(
        api,
        token,
        REVIEW_QUERY,
        serde_json::json!({ "o": repo.owner, "r": repo.name, "n": n }),
    )?;
    let pr = &d["repository"]["pullRequest"];
    let s = |x: &Value| x.as_str().unwrap_or("").to_string();
    let files = pr["files"]["nodes"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|f| PrFile {
            path: s(&f["path"]),
            additions: f["additions"].as_u64().unwrap_or(0),
            deletions: f["deletions"].as_u64().unwrap_or(0),
            change: s(&f["changeType"]),
            viewed: f["viewerViewedState"].as_str() == Some("VIEWED"),
        })
        .collect();
    let threads = pr["reviewThreads"]["nodes"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|t| Thread {
            id: s(&t["id"]),
            resolved: t["isResolved"].as_bool().unwrap_or(false),
            path: s(&t["path"]),
            line: t["line"]
                .as_u64()
                .or(t["originalLine"].as_u64())
                .unwrap_or(1) as usize,
            side: s(&t["diffSide"]),
            comments: t["comments"]["nodes"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|c| ReviewComment {
                    id: c["databaseId"].as_u64().unwrap_or(0),
                    author: s(&c["author"]["login"]),
                    body: s(&c["body"]),
                    created: s(&c["createdAt"]),
                })
                .collect(),
        })
        .collect();
    Ok((files, threads))
}

/// A comment on a line, kept for the review until it's submitted (or
/// sent at once: Add Single Comment).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewComment {
    pub path: String,
    /// 1-based, in the side's version.
    pub line: usize,
    pub side: String,
    pub body: String,
}

/// Add Single Comment: a comment on a line, posted now.
pub fn comment_line(
    api: &str,
    token: &str,
    repo: &Repo,
    pr: &Pr,
    c: &NewComment,
) -> Result<String, String> {
    call(
        api,
        token,
        "POST",
        &format!("repos/{}/pulls/{}/comments", repo.full(), pr.number),
        Some(&serde_json::json!({
            "body": c.body,
            "commit_id": pr.head_sha,
            "path": c.path,
            "line": c.line,
            "side": c.side,
        })),
    )
    .map(|_| String::new())
}

/// Reply in a thread (to its first comment).
pub fn reply(
    api: &str,
    token: &str,
    repo: &Repo,
    n: u64,
    to: u64,
    body: &str,
) -> Result<String, String> {
    call(
        api,
        token,
        "POST",
        &format!("repos/{}/pulls/{n}/comments/{to}/replies", repo.full()),
        Some(&serde_json::json!({ "body": body })),
    )
    .map(|_| String::new())
}

/// Resolve a thread, or unresolve it.
pub fn resolve_thread(
    api: &str,
    token: &str,
    thread: &str,
    resolve: bool,
) -> Result<String, String> {
    let m = if resolve {
        "mutation($id:ID!){resolveReviewThread(input:{threadId:$id}){thread{isResolved}}}"
    } else {
        "mutation($id:ID!){unresolveReviewThread(input:{threadId:$id}){thread{isResolved}}}"
    };
    graphql(api, token, m, serde_json::json!({ "id": thread })).map(|_| String::new())
}

/// React to a review comment (`+1`, `-1`, `laugh`, `confused`, `heart`,
/// `hooray`, `rocket`, `eyes`).
pub fn react(
    api: &str,
    token: &str,
    repo: &Repo,
    comment: u64,
    content: &str,
) -> Result<String, String> {
    call(
        api,
        token,
        "POST",
        &format!("repos/{}/pulls/comments/{comment}/reactions", repo.full()),
        Some(&serde_json::json!({ "content": content })),
    )
    .map(|_| String::new())
}

/// Mark a file viewed in the pull request, or not.
pub fn mark_viewed(
    api: &str,
    token: &str,
    pr: &Pr,
    path: &str,
    viewed: bool,
) -> Result<String, String> {
    let m = if viewed {
        "mutation($id:ID!,$p:String!){markFileAsViewed(input:{pullRequestId:$id,path:$p}){clientMutationId}}"
    } else {
        "mutation($id:ID!,$p:String!){unmarkFileAsViewed(input:{pullRequestId:$id,path:$p}){clientMutationId}}"
    };
    graphql(
        api,
        token,
        m,
        serde_json::json!({ "id": pr.node_id, "p": path }),
    )
    .map(|_| String::new())
}

/// Submit a review: `APPROVE`, `REQUEST_CHANGES` or `COMMENT`, its text
/// and the comments kept for it.
pub fn submit_review(
    api: &str,
    token: &str,
    repo: &Repo,
    pr: &Pr,
    event: &str,
    body: &str,
    comments: &[NewComment],
) -> Result<String, String> {
    let comments: Vec<Value> = comments
        .iter()
        .map(|c| serde_json::json!({ "path": c.path, "line": c.line, "side": c.side, "body": c.body }))
        .collect();
    call(
        api,
        token,
        "POST",
        &format!("repos/{}/pulls/{}/reviews", repo.full(), pr.number),
        Some(&serde_json::json!({
            "commit_id": pr.head_sha,
            "event": event,
            "body": body,
            "comments": comments,
        })),
    )
    .map(|_| String::new())
}

/// The suggested lines in a comment (its ```` ```suggestion ```` block),
/// if it has one.
pub fn suggestion(body: &str) -> Option<String> {
    let start = body.find("```suggestion")?;
    let rest = &body[start..];
    let nl = rest.find('\n')?;
    let inner = &rest[nl + 1..];
    let end = inner.find("```")?;
    Some(inner[..end].to_string())
}

/// "2026-11-30" of an ISO 8601 time.
pub fn day(iso: &str) -> String {
    iso.get(..10).unwrap_or(iso).to_string()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A temporary repository with a commit on `main`, its own author.
    fn repo(dir: &std::path::Path) {
        std::fs::create_dir_all(dir).unwrap();
        let g = |a: &[&str]| oxide_git::cli::git(dir, a).unwrap();
        g(&["init", "-q", "-b", "main"]);
        g(&["config", "user.name", "T"]);
        g(&["config", "user.email", "t@t"]);
        g(&["config", "commit.gpgsign", "false"]);
        std::fs::write(dir.join("a.txt"), "one\n").unwrap();
        g(&["add", "."]);
        g(&["commit", "-qm", "first"]);
    }

    /// Sync Fork (S19), its Git part: `upstream` added the first time and
    /// reused after, fetched, and the branch rebased onto it.
    #[test]
    fn a_refusal_names_the_scope_missing() {
        let e = "Your token has not been granted the required scopes to execute this query. \
The 'name' field requires one of the following scopes: ['read:org', 'read:discussion'], \
but your token has only been granted the: ['repo', 'user', 'workflow', 'write:packages'] scopes.";
        assert_eq!(missing_scope(e).as_deref(), Some("read:org"));
        assert_eq!(missing_scope("Not Found"), None);
        assert_eq!(missing_scope("following scopes: []"), None);
    }

    #[test]
    fn a_fork_syncs_with_its_original() {
        let base = std::env::temp_dir().join(format!("oxide-sync-fork-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let (orig, fork) = (base.join("orig"), base.join("fork"));
        repo(&orig);
        oxide_git::cli::git(&base, &["clone", "-q", &orig.to_string_lossy(), "fork"]).unwrap();
        for (k, v) in [
            ("user.name", "T"),
            ("user.email", "t@t"),
            ("commit.gpgsign", "false"),
        ] {
            oxide_git::cli::git(&fork, &["config", k, v]).unwrap();
        }
        std::fs::write(orig.join("b.txt"), "new\n").unwrap();
        oxide_git::cli::git(&orig, &["add", "."]).unwrap();
        oxide_git::cli::git(&orig, &["commit", "-qm", "upstream work"]).unwrap();
        let url = orig.to_string_lossy().into_owned();
        sync_fork_with(&fork, &url, "main").unwrap();
        assert!(fork.join("b.txt").is_file(), "rebased onto it");
        assert_eq!(
            oxide_git::cli::git(&fork, &["remote", "get-url", "upstream"])
                .unwrap()
                .trim(),
            url
        );
        // Again: the remote reused.
        sync_fork_with(&fork, &url, "main").unwrap();
        let _ = std::fs::remove_dir_all(&base);
    }

    /// Passwords kept in memory (S19): a token is kept for the run only,
    /// never asked of the system's store.
    #[test]
    fn tokens_in_memory_stay_out_of_the_keychain() {
        set_passwords_in_memory(true);
        let a = Account {
            server: "github.example.test".into(),
            login: format!("oxide-test-{:?}", std::thread::current().id()),
        };
        assert_eq!(token(&a), None);
        store_token(&a, "secret").unwrap();
        assert_eq!(token(&a).as_deref(), Some("secret"));
        cache(&format!("{SERVICE}/{}", a.key()), None);
        assert_eq!(token(&a), None, "not in the keychain");
    }

    #[test]
    fn remotes_servers_and_urls() {
        let r = repo_of("git@github.com:octo/hello.git").unwrap();
        assert_eq!(
            (r.server.as_str(), r.full().as_str()),
            ("github.com", "octo/hello")
        );
        let r = repo_of("https://user@GHE.example.com/team/app").unwrap();
        assert_eq!(r.server, "ghe.example.com");
        assert_eq!(
            repo_of("ssh://git@ghe.example.com:2222/a/b.git")
                .unwrap()
                .full(),
            "a/b"
        );
        assert_eq!(repo_of("/local/path"), None);
        assert_eq!(api_base("github.com"), "https://api.github.com");
        assert_eq!(
            api_base("ghe.example.com"),
            "https://ghe.example.com/api/v3"
        );
        assert_eq!(
            normalize_server("https://GHE.example.com/"),
            "ghe.example.com"
        );
        assert_eq!(normalize_server(" "), "github.com");
        assert_eq!(normalize_server("api.github.com"), "github.com");
        let r = repo_of("https://github.com/octo/hello.git").unwrap();
        assert_eq!(
            blob_url(&r, "abc", "src/a b.rs", false, Some((3, 7))),
            "https://github.com/octo/hello/blob/abc/src/a%20b.rs#L3-L7"
        );
        assert_eq!(
            blob_url(&r, "abc", "src", true, None),
            "https://github.com/octo/hello/tree/abc/src"
        );
        assert_eq!(
            commit_url(&r, "abc"),
            "https://github.com/octo/hello/commit/abc"
        );
    }

    /// A local stand-in for GitHub's API: answers each request with the
    /// first route whose method and path match (`(method, path, status,
    /// json)`), recording what was asked. Its base URL.
    pub fn mock(
        routes: Vec<(&'static str, &'static str, u16, String)>,
    ) -> (String, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
        use std::io::{Read, Write};
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", l.local_addr().unwrap());
        let seen: std::sync::Arc<std::sync::Mutex<Vec<String>>> = Default::default();
        let log = seen.clone();
        std::thread::spawn(move || {
            for s in l.incoming() {
                let Ok(mut s) = s else { continue };
                let mut buf = Vec::new();
                let mut chunk = [0u8; 8192];
                // Headers, then the body by Content-Length.
                loop {
                    let n = s.read(&mut chunk).unwrap_or(0);
                    if n == 0 {
                        break;
                    }
                    buf.extend_from_slice(&chunk[..n]);
                    let text = String::from_utf8_lossy(&buf).to_string();
                    if let Some(end) = text.find("\r\n\r\n") {
                        let len = text[..end]
                            .lines()
                            .find_map(|l| {
                                l.to_lowercase()
                                    .strip_prefix("content-length:")
                                    .map(|v| v.trim().parse::<usize>().unwrap_or(0))
                            })
                            .unwrap_or(0);
                        if buf.len() >= end + 4 + len {
                            break;
                        }
                    }
                }
                let text = String::from_utf8_lossy(&buf).to_string();
                let first = text.lines().next().unwrap_or("").to_string();
                let mut it = first.split(' ');
                let (m, p) = (it.next().unwrap_or(""), it.next().unwrap_or(""));
                let body = text
                    .split_once("\r\n\r\n")
                    .map_or("", |(_, b)| b)
                    .to_string();
                log.lock()
                    .unwrap()
                    .push(format!("{m} {p} {body}").trim().to_string());
                let path = p.split('?').next().unwrap_or(p);
                let (status, json) = routes
                    .iter()
                    .find(|(rm, rp, _, _)| *rm == m && *rp == path)
                    .map_or(
                        (404, r#"{"message":"Not Found"}"#.to_string()),
                        |(_, _, st, j)| (*st, j.clone()),
                    );
                let _ = write!(
                    s,
                    "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{json}",
                    json.len()
                );
            }
        });
        (base, seen)
    }

    #[test]
    fn pull_requests_and_their_timeline() {
        let pr = r#"{"number":7,"title":"Add x","state":"open","draft":false,"merged_at":null,
            "user":{"login":"ann"},"head":{"ref":"feat","sha":"abc","repo":{"full_name":"octo/hello"}},
            "base":{"ref":"main"},"body":"Does x.","updated_at":"2026-11-30T10:00:00Z",
            "html_url":"https://github.com/octo/hello/pull/7","labels":[{"name":"bug"}],
            "requested_reviewers":[{"login":"bob"}]}"#;
        let (api, _) = mock(vec![
            ("GET", "/repos/octo/hello/pulls", 200, format!("[{pr}]")),
            (
                "GET",
                "/repos/octo/hello/issues/7/comments",
                200,
                r#"[{"user":{"login":"bob"},"created_at":"2026-11-30T11:00:00Z","body":"Nice."}]"#.into(),
            ),
            (
                "GET",
                "/repos/octo/hello/pulls/7/reviews",
                200,
                r#"[{"user":{"login":"bob"},"state":"APPROVED","submitted_at":"2026-11-30T12:00:00Z","body":""}]"#.into(),
            ),
            ("GET", "/repos/octo/hello/pulls/7/comments", 200, "[]".into()),
        ]);
        let repo = repo_of("git@github.com:octo/hello.git").unwrap();
        let prs = list_prs(&api, "t", &repo, "open").unwrap();
        assert_eq!(prs.len(), 1);
        let p = &prs[0];
        assert_eq!(
            (p.number, p.status(), p.author.as_str()),
            (7, "Open", "ann")
        );
        assert_eq!(
            (p.labels.clone(), p.reviewers.clone()),
            (vec!["bug".to_string()], vec!["bob".to_string()])
        );
        let md = timeline(&api, "t", &repo, p).unwrap();
        assert!(md.starts_with("# Add x #7"), "{md}");
        let (c, a) = (
            md.find("**bob** commented").unwrap(),
            md.find("approved").unwrap(),
        );
        assert!(c < a, "oldest first");
    }

    #[test]
    fn tokens_are_checked_and_kept() {
        use_mock_store();
        let (base, _) = mock(vec![("GET", "/user", 200, r#"{"login":"octo"}"#.into())]);
        let a = whoami(&base, "t0k").unwrap();
        assert_eq!(a.login, "octo");
        store_token(&a, "t0k").unwrap();
        assert_eq!(token(&a).as_deref(), Some("t0k"));
        forget_token(&a);
        let (bad, _) = mock(vec![(
            "GET",
            "/user",
            401,
            r#"{"message":"Bad credentials"}"#.into(),
        )]);
        assert_eq!(
            whoami(&bad, "nope").unwrap_err(),
            "The token was refused: Bad credentials"
        );
        let dir = std::env::temp_dir().join(format!("oxide-gh-acc-{}", std::process::id()));
        let file = dir.join("accounts.json");
        save_accounts(&file, std::slice::from_ref(&a)).unwrap();
        assert_eq!(load_accounts(&file), [a]);
        assert!(
            !std::fs::read_to_string(&file).unwrap().contains("t0k"),
            "no token in files"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
