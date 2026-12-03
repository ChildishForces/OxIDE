//! Settings ▸ Appearance & Behavior ▸ System Settings ▸ HTTP Proxy (S21),
//! IntelliJ's page: the proxy OxIDE's own requests go through (downloads,
//! schemas, the HTTP Client, GitHub, plugins).
//!
//! - **Auto-detect** (the default): the environment's `https_proxy`,
//!   `http_proxy`, `all_proxy` and `no_proxy`, as curl reads them. A PAC
//!   file isn't read (it needs a JavaScript engine).
//! - **No proxy.**
//! - **Manual:** an HTTP or SOCKS proxy's host and port, hosts reached
//!   directly, and a login whose password is kept in the system's
//!   keychain (or only this run, as Settings ▸ Passwords says).
//!
//! Programs OxIDE starts (git, language servers, builds) keep their own
//! settings: the environment and their configuration files.

use oxide_ui::kit::Action;

use crate::settings::{SettingDef, Settings};

pub const MODE: &str = "network.proxy";
pub const KIND: &str = "network.proxy_type";
pub const HOST: &str = "network.proxy_host";
pub const PORT: &str = "network.proxy_port";
pub const NO_PROXY: &str = "network.no_proxy";
pub const LOGIN: &str = "network.proxy_login";
const PASSWORD_BUTTON: &str = "network.proxy_password";
const CHECK_BUTTON: &str = "network.proxy_check";

pub const SET_PASSWORD: Action = Action::new("ide.proxyPassword");
pub const CHECK_CONNECTION: Action = Action::new("ide.checkProxyConnection");

const PAGE: &str = "Appearance & Behavior/System Settings/HTTP Proxy";
const SERVICE: &str = "OxIDE Proxy";

pub fn settings() -> Vec<SettingDef> {
    vec![
        SettingDef::choice(
            MODE,
            "Proxy",
            PAGE,
            &[
                ("env", "Auto-detect proxy settings (from the environment)"),
                ("none", "No proxy"),
                ("manual", "Manual proxy configuration"),
            ],
            "env",
        )
        .help("Auto-detect reads https_proxy, http_proxy, all_proxy and no_proxy as curl does. Programs OxIDE starts (git, language servers, builds) keep their own settings."),
        SettingDef::choice(
            KIND,
            "Type",
            PAGE,
            &[("http", "HTTP"), ("socks", "SOCKS")],
            "http",
        )
        .section("Manual proxy configuration"),
        SettingDef::text(HOST, "Host name", PAGE, "").section("Manual proxy configuration"),
        SettingDef::int(PORT, "Port number", PAGE, 8080, 1, 65535)
            .section("Manual proxy configuration"),
        SettingDef::text(NO_PROXY, "No proxy for", PAGE, "localhost, 127.0.0.1")
            .section("Manual proxy configuration")
            .help("Hosts reached directly, separated by commas: `example.com` covers its subdomains too, `*` every host."),
        SettingDef::text(LOGIN, "Login", PAGE, "")
            .section("Proxy authentication")
            .help("Empty: the proxy needs no login."),
        SettingDef::button(PASSWORD_BUTTON, "Set Password…", PAGE, SET_PASSWORD)
            .section("Proxy authentication")
            .help("For the login, host and port as applied: click Apply first after changing them."),
        SettingDef::button(CHECK_BUTTON, "Check Connection…", PAGE, CHECK_CONNECTION),
    ]
}

/// The keychain's entry for the proxy's login.
fn account(s: &Settings) -> String {
    format!(
        "{}@{}:{}",
        s.text(LOGIN).trim(),
        s.text(HOST).trim(),
        s.int(PORT)
    )
}

/// Passwords kept this run only (Settings ▸ Passwords: don't save), and
/// the ones read from the keychain, by account.
static PASSWORDS: std::sync::Mutex<Option<std::collections::HashMap<String, String>>> =
    std::sync::Mutex::new(None);

/// Keep the login's password: in the keychain unless `memory_only`.
pub fn set_password(s: &Settings, password: &str, memory_only: bool) -> Result<(), String> {
    let acc = account(s);
    if let Ok(mut p) = PASSWORDS.lock() {
        p.get_or_insert_default()
            .insert(acc.clone(), password.to_string());
    }
    if memory_only || cfg!(test) {
        return Ok(());
    }
    keyring::Entry::new(SERVICE, &acc)
        .and_then(|e| e.set_password(password))
        .map_err(|e| e.to_string())
}

/// The login's password: this run's, else the keychain's (asked once).
fn password(s: &Settings) -> Option<String> {
    let acc = account(s);
    if let Some(p) = PASSWORDS.lock().ok()?.as_ref()?.get(&acc) {
        return Some(p.clone());
    }
    if cfg!(test) {
        return None;
    }
    let p = keyring::Entry::new(SERVICE, &acc)
        .and_then(|e| e.get_password())
        .ok()?;
    if let Ok(mut m) = PASSWORDS.lock() {
        m.get_or_insert_default().insert(acc, p.clone());
    }
    Some(p)
}

/// `s` with `%`-escapes where a URL's user part needs them.
fn userinfo(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// The proxy the settings describe, its password `password` when there's
/// a login.
pub fn app_proxy(s: &Settings, password: Option<&str>) -> oxide_net::AppProxy {
    match s.text(MODE).as_str() {
        "none" => oxide_net::AppProxy::Direct,
        "manual" if !s.text(HOST).trim().is_empty() => {
            let scheme = if s.text(KIND) == "socks" {
                "socks5"
            } else {
                "http"
            };
            let login = s.text(LOGIN);
            let user = if login.trim().is_empty() {
                String::new()
            } else {
                format!(
                    "{}{}@",
                    userinfo(login.trim()),
                    password.map_or(String::new(), |p| format!(":{}", userinfo(p)))
                )
            };
            oxide_net::AppProxy::Manual {
                url: format!("{scheme}://{user}{}:{}", s.text(HOST).trim(), s.int(PORT)),
                no_proxy: s.text(NO_PROXY),
            }
        }
        _ => oxide_net::AppProxy::Env,
    }
}

/// What applying depends on (applied again only when it changes).
pub fn key(s: &Settings) -> String {
    [MODE, KIND, HOST, NO_PROXY, LOGIN]
        .iter()
        .map(|k| s.text(k))
        .chain([s.int(PORT).to_string()])
        .collect::<Vec<_>>()
        .join("\u{1}")
}

/// Apply the settings to OxIDE's requests (the password read only for a
/// manual proxy with a login).
pub fn apply(s: &Settings) {
    let pw = (s.text(MODE) == "manual" && !s.text(LOGIN).trim().is_empty())
        .then(|| password(s))
        .flatten();
    oxide_net::set_app_proxy(app_proxy(s, pw.as_deref()));
}

/// Check Connection: a GET of `url` through the proxy, on a worker.
pub fn check(url: &str) -> Result<String, String> {
    let r = oxide_net::Request::get(url)
        .timeout(Some(std::time::Duration::from_secs(15)))
        .send()
        .map_err(|e| e.to_string())?;
    Ok(format!(
        "Connection successful: {url} answered {}",
        r.status
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_settings_make_the_proxy() {
        let mut s = Settings::new(settings());
        let set = |s: &mut Settings, k: &str, v: serde_json::Value| {
            s.set(k, Some(v), crate::settings::Scope::Global)
        };
        assert_eq!(app_proxy(&s, None), oxide_net::AppProxy::Env);
        set(&mut s, MODE, "none".into());
        assert_eq!(app_proxy(&s, None), oxide_net::AppProxy::Direct);
        set(&mut s, MODE, "manual".into());
        // No host yet: the environment's still.
        assert_eq!(app_proxy(&s, None), oxide_net::AppProxy::Env);
        set(&mut s, HOST, "proxy.corp".into());
        set(&mut s, PORT, 3128.into());
        assert_eq!(
            app_proxy(&s, None),
            oxide_net::AppProxy::Manual {
                url: "http://proxy.corp:3128".into(),
                no_proxy: "localhost, 127.0.0.1".into()
            }
        );
        set(&mut s, KIND, "socks".into());
        set(&mut s, LOGIN, "me@corp".into());
        let p = app_proxy(&s, Some("p:w/d"));
        assert_eq!(
            p,
            oxide_net::AppProxy::Manual {
                url: "socks5://me%40corp:p%3Aw%2Fd@proxy.corp:3128".into(),
                no_proxy: "localhost, 127.0.0.1".into()
            }
        );
        // This run's password is the one applied.
        set_password(&s, "secret", true).unwrap();
        assert_eq!(password(&s).as_deref(), Some("secret"));
        let k = key(&s);
        set(&mut s, PORT, 3129.into());
        assert_ne!(key(&s), k);
    }
}
