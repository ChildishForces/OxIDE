//! GitLab (S24), IntelliJ's GitLab plugin's: accounts on gitlab.com or a
//! self-managed server, signed in with a personal access token kept in the
//! system's secret store as GitHub's are (D-880's store, its own service
//! name); its REST API (v4) through OxIDE's HTTP client (D-767); where a
//! project's files are on the web (Open on GitLab); new projects (Share
//! Project on GitLab), your projects (Clone), snippets.
//!
//! Every call here may block (the network, the secret store): off the UI
//! thread.

use std::path::Path;

use serde_json::Value;

use crate::github::{self, Account};

/// The secret store's service name for the tokens.
pub const SERVICE: &str = "OxIDE GitLab";

/// The REST API's base URL: `https://server/api/v4`, or a URL given whole
/// (tests).
pub fn api_base(server: &str) -> String {
    if server.starts_with("http://") || server.starts_with("https://") {
        server.trim_end_matches('/').to_string()
    } else {
        format!("https://{server}/api/v4")
    }
}

/// A server as typed, plain (`gitlab.com` when empty).
pub fn normalize_server(s: &str) -> String {
    let n = github::normalize_server(s);
    if s.trim().is_empty() {
        "gitlab.com".into()
    } else {
        n
    }
}

/// A new token's page, the `api` scope ticked.
pub fn new_token_url(server: &str) -> String {
    let host = if server.starts_with("http") {
        server.to_string()
    } else {
        format!("https://{server}")
    };
    format!("{host}/-/user_settings/personal_access_tokens?name=OxIDE&scopes=api,write_repository")
}

/// The accounts dialog's GitLab.
pub const FORGE: crate::github_dialogs::Forge = crate::github_dialogs::Forge {
    name: "GitLab",
    server: "gitlab.com",
    token_url: new_token_url,
    cli: None,
};

pub fn api(a: &Account) -> String {
    api_base(&a.server)
}

pub fn store_token(a: &Account, token: &str) -> Result<(), String> {
    github::store_token_in(SERVICE, a, token)
}

pub fn token(a: &Account) -> Option<String> {
    github::token_in(SERVICE, a)
}

pub fn forget_token(a: &Account) {
    github::forget_token_in(SERVICE, a)
}

/// Log In with Token: whose token it is (`GET /user`).
pub fn whoami(server: &str, token: &str) -> Result<Account, String> {
    let server = normalize_server(server);
    let u = github::call(&api_base(&server), token, "GET", "user", None)?;
    let login = u["username"]
        .as_str()
        .ok_or("GitLab didn't say whose token it is")?
        .to_string();
    Ok(Account { server, login })
}

/// The accounts, from their file (the tokens aren't in it).
pub fn load_accounts(file: &Path) -> Vec<Account> {
    github::load_accounts(file)
}

pub fn save_accounts(file: &Path, accounts: &[Account]) -> Result<(), String> {
    github::save_accounts(file, accounts)
}

/// Share Project on GitLab: a new project in the account's namespace
/// (`POST /projects`). Its clone URL and its page.
pub fn create_project(
    api: &str,
    token: &str,
    name: &str,
    private: bool,
    description: &str,
) -> Result<(String, String), String> {
    let body = serde_json::json!({
        "name": name,
        "visibility": if private { "private" } else { "public" },
        "description": description,
    });
    let v = github::call(api, token, "POST", "projects", Some(&body))?;
    let clone = v["http_url_to_repo"]
        .as_str()
        .ok_or("GitLab didn't give the project's address")?
        .to_string();
    let page = v["web_url"].as_str().unwrap_or(&clone).to_string();
    Ok((clone, page))
}

/// Your projects (Clone): each one's path and clone URL, recently active
/// first.
pub fn user_projects(api: &str, token: &str) -> Result<Vec<(String, String)>, String> {
    let v = github::call(
        api,
        token,
        "GET",
        "projects?membership=true&per_page=100&order_by=last_activity_at",
        None,
    )?;
    Ok(v.as_array()
        .map(|a| {
            a.iter()
                .filter_map(|p| {
                    Some((
                        p["path_with_namespace"].as_str()?.to_string(),
                        p["http_url_to_repo"].as_str()?.to_string(),
                    ))
                })
                .collect()
        })
        .unwrap_or_default())
}

/// Create Snippet: `POST /snippets`. Its page.
pub fn create_snippet(
    api: &str,
    token: &str,
    files: &[(String, String)],
    title: &str,
    private: bool,
) -> Result<String, String> {
    let files: Vec<Value> = files
        .iter()
        .map(|(n, t)| serde_json::json!({ "file_path": n, "content": t }))
        .collect();
    let body = serde_json::json!({
        "title": if title.is_empty() { "Snippet" } else { title },
        "visibility": if private { "private" } else { "public" },
        "files": files,
    });
    let v = github::call(api, token, "POST", "snippets", Some(&body))?;
    v["web_url"]
        .as_str()
        .map(str::to_string)
        .ok_or_else(|| "GitLab didn't give the snippet's address".into())
}

/// A project on a GitLab server, from a remote's URL: its server and its
/// path (groups and subgroups, then the project).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Project {
    pub server: String,
    pub path: String,
    pub remote: String,
}

impl Project {
    pub fn web(&self) -> String {
        format!("https://{}/{}", self.server, self.path)
    }
}

/// The project a remote URL is (https, `git@host:path` or `ssh://`).
pub fn project_of(url: &str) -> Option<Project> {
    let url = url.trim();
    let (host, path) = if let Some(rest) = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        .or_else(|| url.strip_prefix("ssh://"))
    {
        let rest = rest.rsplit_once('@').map_or(rest, |(_, r)| r);
        rest.split_once('/')?
    } else {
        let (_, rest) = url.split_once('@')?;
        rest.split_once(':')?
    };
    // `host:port` for ssh.
    let host = host.split(':').next()?.to_lowercase();
    let path = path
        .trim_end_matches('/')
        .trim_end_matches(".git")
        .to_string();
    (path.contains('/')).then_some(Project {
        server: host,
        path,
        remote: String::new(),
    })
}

/// Open on GitLab: a file at a commit, its lines (`#L3` or `#L3-7`);
/// a folder as a tree.
pub fn blob_url(
    p: &Project,
    commit: &str,
    rel: &str,
    folder: bool,
    lines: Option<(usize, usize)>,
) -> String {
    // GitHub's encoding of the path, then GitLab's `/-/` and line marks.
    let gh = github::Repo {
        server: String::new(),
        owner: String::new(),
        name: String::new(),
        remote: String::new(),
    };
    let encoded = github::blob_url(&gh, commit, rel, folder, None);
    let tail = encoded
        .split_once(&format!("/{commit}/"))
        .map_or("", |(_, t)| t);
    let kind = if folder { "tree" } else { "blob" };
    let mut url = format!("{}/-/{kind}/{commit}/{tail}", p.web());
    match lines {
        Some((a, b)) if b > a => url.push_str(&format!("#L{a}-{b}")),
        Some((a, _)) => url.push_str(&format!("#L{a}")),
        None => {}
    }
    url
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn projects_and_urls() {
        let p = project_of("git@gitlab.com:group/sub/app.git").unwrap();
        assert_eq!(
            (p.server.as_str(), p.path.as_str()),
            ("gitlab.com", "group/sub/app")
        );
        let q = project_of("https://oauth2:tok@gitlab.example.com/team/app").unwrap();
        assert_eq!(q.web(), "https://gitlab.example.com/team/app");
        assert_eq!(project_of("https://gitlab.com/app"), None);
        assert_eq!(
            blob_url(&p, "abc", "src/main file.rs", false, Some((3, 7))),
            "https://gitlab.com/group/sub/app/-/blob/abc/src/main%20file.rs#L3-7"
        );
        assert_eq!(
            blob_url(&p, "abc", "src", true, None),
            "https://gitlab.com/group/sub/app/-/tree/abc/src"
        );
        assert_eq!(api_base("gitlab.com"), "https://gitlab.com/api/v4");
        assert!(new_token_url("gitlab.com").starts_with("https://gitlab.com/-/user_settings/"));
    }
}
