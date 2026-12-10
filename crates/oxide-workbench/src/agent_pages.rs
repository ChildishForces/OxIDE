//! The settings behind S11 (D-693, D-694): the IDE's MCP server for
//! clients outside it, and the MCP servers agents are given. Their pages
//! are built by the workbench (`settings_dialog::CUSTOM_PAGES`).

use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};

use crate::Workbench;
use crate::settings::SettingDef;
use crate::settings_dialog::{AGENT_MCP_PAGE, MCP_SERVER_PAGE};
use oxide_ui::kit::WidgetTree;

/// Settings ▸ Tools ▸ MCP Server: on or off.
pub const ENABLED_KEY: &str = "mcp.enabled";
/// The port it tries first.
pub const PORT_KEY: &str = "mcp.port";
/// Agents' MCP servers (D-694): JSON, as `{"mcpServers": {…}}`, global
/// and the project's.
pub const SERVERS_KEY: &str = "agents.mcp_servers";
pub const PROJECT_SERVERS_KEY: &str = "agents.mcp_servers_project";
/// The tools the MCP server doesn't offer clients: their names,
/// comma-separated (S19).
pub const DISABLED_TOOLS_KEY: &str = "mcp.disabled_tools";
/// Router mode (S19): the server lists only the most used tools, and
/// finds and calls the others through `find_tools` and `call_tool`.
pub const ROUTER_KEY: &str = "mcp.router";
/// The terminal banner suggesting a client be configured was turned off.
pub const BANNER_KEY: &str = "mcp.terminal_banner";

/// The settings these pages edit.
pub fn settings() -> Vec<SettingDef> {
    vec![
        SettingDef {
            help: "Lets MCP clients on this computer (coding agents' command-line tools and others) use the IDE's tools: its problems, symbols, refactorings, builds, runs, files, search and version control. Only clients with the server's token can connect.",
            ..SettingDef::bool(ENABLED_KEY, "Enable MCP Server", MCP_SERVER_PAGE, false)
        },
        SettingDef {
            help: "The port tried first (the next free one if it's taken).",
            ..SettingDef::int(
                PORT_KEY,
                "Port",
                MCP_SERVER_PAGE,
                crate::mcp_server::DEFAULT_PORT as i64,
                1024,
                65535,
            )
        },
        SettingDef {
            help: "Agents and MCP clients run shell commands and run configurations, push branches and create pull requests without asking first.",
            ..SettingDef::bool(
                crate::ide_tools::BRAVE_KEY,
                "Run shell commands and run configurations without confirmation (brave mode)",
                MCP_SERVER_PAGE,
                false,
            )
        },
        SettingDef {
            help: "When a client that isn't configured starts in the Terminal, suggest configuring it.",
            ..SettingDef::bool(
                BANNER_KEY,
                "Suggest configuring clients started in the Terminal",
                MCP_SERVER_PAGE,
                true,
            )
        },
        SettingDef::text(DISABLED_TOOLS_KEY, "Turned-off tools", MCP_SERVER_PAGE, ""),
        SettingDef {
            help: "List only the most used tools to clients, and let them find and call the rest through find_tools and call_tool: it saves the context each tool's description takes.",
            ..SettingDef::bool(
                ROUTER_KEY,
                "Router mode: list only the most used tools",
                MCP_SERVER_PAGE,
                false,
            )
        },
        SettingDef::text(SERVERS_KEY, "MCP servers", AGENT_MCP_PAGE, ""),
        SettingDef {
            help: "Where the agent registry is read from (empty: the ACP registry's).",
            ..SettingDef::text(
                crate::agent_registry::URL_KEY,
                "Registry",
                crate::settings_dialog::REGISTRY_PAGE,
                "",
            )
        },
        SettingDef {
            project: true,
            ..SettingDef::text(
                PROJECT_SERVERS_KEY,
                "The project's MCP servers",
                AGENT_MCP_PAGE,
                "",
            )
        },
    ]
}

/// The turned-off tools' names, from the setting.
pub fn disabled_tools(text: &str) -> std::collections::BTreeSet<String> {
    text.split(',')
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(String::from)
        .collect()
}

/// An MCP server an agent is given (D-694): run as a program (stdio) or
/// reached at a URL (HTTP, or SSE).
#[derive(Clone, Debug, PartialEq, Default)]
pub struct McpServerDef {
    pub name: String,
    pub command: String,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    pub url: String,
    /// `http` or `sse` for a URL.
    pub transport: String,
    pub headers: Vec<(String, String)>,
    pub enabled: bool,
}

impl McpServerDef {
    pub fn is_remote(&self) -> bool {
        !self.url.is_empty()
    }

    /// As ACP's `session/new` takes it.
    pub fn to_acp(&self) -> Value {
        let pairs = |v: &[(String, String)]| -> Vec<Value> {
            v.iter()
                .map(|(n, val)| json!({ "name": n, "value": val }))
                .collect()
        };
        if self.is_remote() {
            json!({
                "type": if self.transport == "sse" { "sse" } else { "http" },
                "name": self.name,
                "url": self.url,
                "headers": pairs(&self.headers),
            })
        } else {
            json!({
                "name": self.name,
                "command": self.command,
                "args": self.args,
                "env": pairs(&self.env),
            })
        }
    }

    /// As one entry of the JSON (`"name": {…}`).
    pub fn to_json(&self) -> Value {
        let map = |v: &[(String, String)]| -> Value {
            Value::Object(
                v.iter()
                    .map(|(k, val)| (k.clone(), Value::String(val.clone())))
                    .collect(),
            )
        };
        let mut o = Map::new();
        if self.is_remote() {
            if self.transport == "sse" {
                o.insert("type".into(), json!("sse"));
            }
            o.insert("url".into(), json!(self.url));
            if !self.headers.is_empty() {
                o.insert("headers".into(), map(&self.headers));
            }
        } else {
            o.insert("command".into(), json!(self.command));
            if !self.args.is_empty() {
                o.insert("args".into(), json!(self.args));
            }
            if !self.env.is_empty() {
                o.insert("env".into(), map(&self.env));
            }
        }
        if !self.enabled {
            o.insert("disabled".into(), json!(true));
        }
        Value::Object(o)
    }

    /// What it runs or where it is, in a line.
    pub fn summary(&self) -> String {
        if self.is_remote() {
            format!("{} ({})", self.url, self.transport.to_uppercase())
        } else {
            std::iter::once(self.command.clone())
                .chain(self.args.iter().cloned())
                .collect::<Vec<_>>()
                .join(" ")
        }
    }
}

/// Read the servers' JSON: `{"mcpServers": {name: {…}}}` (Claude
/// Desktop's, Cursor's and AI Assistant's form), or the inner map alone.
pub fn parse_servers(text: &str) -> Result<Vec<McpServerDef>, String> {
    if text.trim().is_empty() {
        return Ok(Vec::new());
    }
    let v: Value = serde_json::from_str(text).map_err(|e| format!("not valid JSON: {e}"))?;
    let map = v
        .get("mcpServers")
        .or_else(|| v.get("servers"))
        .unwrap_or(&v)
        .as_object()
        .ok_or("expected an object of servers by name")?;
    let pairs = |v: &Value| -> Vec<(String, String)> {
        match v {
            Value::Object(o) => o
                .iter()
                .map(|(k, x)| {
                    (
                        k.clone(),
                        x.as_str().map_or_else(|| x.to_string(), str::to_string),
                    )
                })
                .collect(),
            Value::Array(a) => a
                .iter()
                .filter_map(|p| {
                    Some((
                        p["name"].as_str()?.to_string(),
                        p["value"].as_str().unwrap_or("").to_string(),
                    ))
                })
                .collect(),
            _ => Vec::new(),
        }
    };
    let mut out = Vec::new();
    for (name, s) in map {
        if !s.is_object() {
            return Err(format!("{name}: expected an object"));
        }
        let url = s["url"]
            .as_str()
            .or(s["serverUrl"].as_str())
            .unwrap_or("")
            .to_string();
        let command = s["command"].as_str().unwrap_or("").to_string();
        if url.is_empty() && command.is_empty() {
            return Err(format!("{name}: needs a \"command\" or a \"url\""));
        }
        let transport = match s["type"].as_str().or(s["transport"].as_str()) {
            Some("sse") => "sse",
            _ => "http",
        };
        out.push(McpServerDef {
            name: name.clone(),
            command,
            args: s["args"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default(),
            env: pairs(&s["env"]),
            url,
            transport: transport.into(),
            headers: pairs(&s["headers"]),
            enabled: !(s["disabled"].as_bool() == Some(true)
                || s["enabled"].as_bool() == Some(false)),
        });
    }
    Ok(out)
}

/// Write them back as JSON (`{"mcpServers": {…}}`, pretty).
pub fn servers_json(servers: &[McpServerDef]) -> String {
    if servers.is_empty() {
        return String::new();
    }
    let map: Map<String, Value> = servers
        .iter()
        .map(|s| (s.name.clone(), s.to_json()))
        .collect();
    serde_json::to_string_pretty(&json!({ "mcpServers": map })).unwrap_or_default()
}

/// The command that runs the stdio bridge to the IDE's server (`oxide
/// mcp`): this program, as it was started.
pub fn bridge_command() -> (String, Vec<String>) {
    let exe = std::env::current_exe()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|_| "oxide".into());
    (exe, vec!["mcp".into()])
}

/// The bridge for client `id` (D-777): `oxide mcp --client <id>`, which
/// sends that client's own token, read from OxIDE's data folder.
pub fn client_bridge_command(id: &str) -> (String, Vec<String>) {
    let (exe, mut args) = bridge_command();
    args.extend(["--client".to_string(), id.to_string()]);
    (exe, args)
}

/// The stdio server OxIDE gives its own agent sessions in place of the
/// IDE's when the agent can't take it over ACP (D-693): `oxide mcp
/// --session`, with OxIDE's internal token for this run in its
/// environment (D-867), never in a file. `None` without randomness.
pub fn session_bridge() -> Option<Value> {
    let token = crate::mcp_tokens::session_token()?;
    let (command, mut args) = bridge_command();
    args.push("--session".into());
    Some(json!({
        "name": crate::agent_tools::SERVER_NAME,
        "command": command,
        "args": args,
        "env": [{ "name": crate::mcp_tokens::SESSION_TOKEN_ENV, "value": token }],
    }))
}

/// The name clients know the IDE's server by (D-693): not the in-IDE
/// server's `oxide`, so an agent given both doesn't see one name twice.
pub const CLIENT_SERVER_NAME: &str = "oxide-ide";

/// Set `name` in a JSON config's object at `path` (made if missing) to
/// `value`, or remove it (`None`); other content is kept. For clients'
/// configuration files.
pub fn json_set(
    existing: &str,
    path: &[&str],
    name: &str,
    value: Option<Value>,
) -> Result<String, String> {
    let mut root: Value = if existing.trim().is_empty() {
        json!({})
    } else {
        serde_json::from_str(existing)
            .map_err(|e| format!("its configuration isn't valid JSON: {e}"))?
    };
    let mut at = &mut root;
    for key in path {
        if !at.is_object() {
            return Err(format!("its configuration's {key} isn't an object"));
        }
        at = at
            .as_object_mut()
            .expect("an object")
            .entry(key.to_string())
            .or_insert_with(|| json!({}));
    }
    let obj = at
        .as_object_mut()
        .ok_or("its servers' entry isn't an object")?;
    match value {
        Some(v) => {
            obj.insert(name.to_string(), v);
        }
        None => {
            obj.remove(name);
        }
    }
    Ok(serde_json::to_string_pretty(&root).unwrap_or_default() + "\n")
}

/// Whether a JSON config has `name` at `path`.
pub fn json_has(existing: &str, path: &[&str], name: &str) -> bool {
    let Ok(mut v) = serde_json::from_str::<Value>(existing) else {
        return false;
    };
    for key in path {
        v = v[*key].take();
    }
    v.get(name).is_some()
}

/// The user's home folder.
pub fn home() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
}

/// Configure (`on`) or unconfigure a client: its file read, changed and
/// written back (D-709): only a missing file counts as empty (one that
/// can't be read stops it); what it was is kept beside it once
/// (`<name>.oxide-backup`); it's read again just before writing and the
/// change made to what's there then (the client may have rewritten it
/// meanwhile), and written to a temporary file renamed over it, so it's
/// never half-written. A link is written through, to what it names. The
/// file written.
///
/// Configuring gives the client its own token (D-777), kept in OxIDE's
/// data folder, and its configuration names the client to the bridge
/// (`oxide mcp --client <id>`); removing revokes the token first.
pub fn configure_client(
    client: &crate::agents::McpClient,
    home: &Path,
    on: bool,
) -> Result<PathBuf, String> {
    let data = crate::state::data_dir().ok_or("there's no data folder")?;
    configure_client_in(client, home, &data, on)
}

/// [`configure_client`], its tokens kept in `data`.
pub fn configure_client_in(
    client: &crate::agents::McpClient,
    home: &Path,
    data: &Path,
    on: bool,
) -> Result<PathBuf, String> {
    use crate::mcp_tokens;
    if !on {
        // Revoked first: even if its file can't be changed, it can't
        // connect.
        mcp_tokens::forget(data, client.id)?;
        return write_client_config(client, home, false);
    }
    let had = mcp_tokens::load(data)
        .get(client.id)
        .is_some_and(|c| c.token.is_some());
    mcp_tokens::issue(data, client.id, client.name, mcp_tokens::Kind::Auto)?;
    let written = write_client_config(client, home, true);
    if written.is_err() && !had {
        let _ = mcp_tokens::forget(data, client.id);
    }
    written
}

/// What retiring the shared token did (D-866): the clients moved to
/// tokens of their own, and those that couldn't be, with why.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Retired {
    pub moved: Vec<&'static str>,
    pub failed: Vec<(&'static str, String)>,
}

impl Retired {
    /// The notification it's reported in, once: a title line, then what
    /// was done and how to reconnect what wasn't.
    pub fn notice(&self) -> String {
        let mut out = String::from("The shared MCP token is retired\n");
        let list = |names: &[&str]| match names {
            [] => String::new(),
            [one] => one.to_string(),
            [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
        };
        if !self.moved.is_empty() {
            out.push_str(&format!(
                "{} {} now connected with {} own token: restart {} to reconnect. ",
                list(&self.moved),
                if self.moved.len() == 1 { "is" } else { "are" },
                if self.moved.len() == 1 {
                    "its"
                } else {
                    "their"
                },
                if self.moved.len() == 1 { "it" } else { "them" },
            ));
        }
        for (name, why) in &self.failed {
            out.push_str(&format!(
                "Couldn't move {name} ({why}): connect it again with Auto-Configure in Settings ▸ Tools ▸ MCP Server. "
            ));
        }
        out.push_str(
            "A client you set up by hand with the shared token (Copy Stdio Config or Copy HTTP Stream Config) needs its configuration copied again there.",
        );
        out
    }
}

/// Retire the token clients shared before per-app tokens (D-866, the maintainer's
/// D-860), if it's still kept in `data`: each client in `clients`
/// configured with it (its file in `home` names the IDE's server, and the
/// client has no token, or its entry isn't what Auto-Configure writes
/// now) is configured again as Auto-Configure does (its own token issued
/// first, then its file rewritten whole with the backup kept), and then
/// the shared token is removed. `None` if there was none.
///
/// Safe to stop anywhere and run again: until the shared token goes,
/// both it and each new token are accepted, so no client's file names a
/// token the server refuses; a client already moved isn't moved again
/// (its token is kept, its file already says so), and a revoked one is
/// left revoked.
pub fn retire_shared_token(
    clients: &[crate::agents::McpClient],
    home: Option<&Path>,
    data: &Path,
) -> Result<Option<Retired>, String> {
    use crate::mcp_tokens;
    if !mcp_tokens::has_legacy(data) {
        return Ok(None);
    }
    let mut r = Retired::default();
    let tokens = mcp_tokens::load(data);
    for c in clients {
        let Some(home) = home else { break };
        let text = match read_config(&(c.config_path)(home)) {
            Ok(t) => t,
            Err(e) => {
                r.failed.push((c.name, e));
                continue;
            }
        };
        if !(c.has)(&text, CLIENT_SERVER_NAME) {
            continue;
        }
        let token = tokens.get(c.id);
        if token.is_some_and(|t| t.token.is_none()) {
            // Revoked by the user: left so.
            continue;
        }
        if token.is_some() {
            let (command, args) = client_bridge_command(c.id);
            let entry = crate::agents::McpEntry {
                name: CLIENT_SERVER_NAME.into(),
                command,
                args,
            };
            if (c.edit)(&text, Some(&entry)).is_ok_and(|t| t == text) {
                // Already on its own token.
                continue;
            }
        }
        match configure_client_in(c, home, data, true) {
            Ok(_) => r.moved.push(c.name),
            Err(e) => r.failed.push((c.name, e)),
        }
    }
    mcp_tokens::retire_legacy(data)?;
    Ok(Some(r))
}

/// The shared token's retirement's notice, once it's done (D-866): taken
/// by whichever window wakes first.
static RETIRE_NOTICE: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);
/// Whether this run has started retiring it (once per run of the app).
static RETIRE_STARTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The notice of the shared token's retirement, if it's waiting.
pub(crate) fn take_retire_notice() -> Option<String> {
    RETIRE_NOTICE.lock().ok()?.take()
}

fn write_client_config(
    client: &crate::agents::McpClient,
    home: &Path,
    on: bool,
) -> Result<PathBuf, String> {
    let path = (client.config_path)(home);
    let (command, args) = client_bridge_command(client.id);
    let entry = crate::agents::McpEntry {
        name: CLIENT_SERVER_NAME.into(),
        command,
        args,
    };
    let existing = read_config(&path)?;
    // Checked once on what's there now (an invalid file stops it here).
    let first = (client.edit)(&existing, on.then_some(&entry))?;
    if first == existing {
        return Ok(path);
    }
    // Written through a link to its file (dotfiles kept elsewhere).
    let target = std::fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
    if let Some(d) = target.parent() {
        std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    if !existing.is_empty() {
        let backup = backup_path(&target);
        if !backup.exists() {
            write_atomic(&backup, &existing)?;
        }
    }
    // Read again just before writing: what the client wrote meanwhile
    // is kept, only our entry changed.
    let now = read_config(&path)?;
    let text = if now == existing {
        first
    } else {
        (client.edit)(&now, on.then_some(&entry))?
    };
    write_atomic(&target, &text)?;
    Ok(path)
}

/// A client's configuration's text: empty if there's no file; an error
/// if there is one that can't be read (never taken as empty, D-709).
fn read_config(path: &Path) -> Result<String, String> {
    match std::fs::read_to_string(path) {
        Ok(t) => Ok(t),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(format!("can't read {}: {e}", path.display())),
    }
}

/// Where a client's configuration is kept as it was before OxIDE first
/// changed it.
pub fn backup_path(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".oxide-backup");
    path.with_file_name(name)
}

/// Write `text` to `path` whole or not at all: a temporary file beside
/// it (its permissions, if it exists), flushed, renamed over it.
pub fn write_atomic(path: &Path, text: &str) -> Result<(), String> {
    use std::io::Write;
    let dir = path.parent().ok_or("no folder to write in")?;
    let mut name = std::ffi::OsString::from(".");
    name.push(path.file_name().unwrap_or_default());
    name.push(format!(".oxide-{}.tmp", std::process::id()));
    let tmp = dir.join(name);
    let write = || -> std::io::Result<()> {
        let mut f = std::fs::File::create(&tmp)?;
        if let Ok(m) = std::fs::metadata(path) {
            f.set_permissions(m.permissions())?;
        }
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
        std::fs::rename(&tmp, path)
    };
    write().map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("can't write {}: {e}", path.display())
    })
}

/// Whether a client's configuration names the IDE's server.
pub fn client_configured(client: &crate::agents::McpClient, home: &Path) -> bool {
    std::fs::read_to_string((client.config_path)(home))
        .is_ok_and(|t| (client.has)(&t, CLIENT_SERVER_NAME))
}

/// The server's config for a client set up by hand (D-777): the stdio
/// bridge naming client `id`, or the HTTP endpoint with `token`, the
/// client's own.
pub fn manual_config(stdio: bool, id: &str, token: &str) -> String {
    let v = if stdio {
        let (command, args) = client_bridge_command(id);
        json!({ "mcpServers": { CLIENT_SERVER_NAME: { "type": "stdio", "command": command, "args": args } } })
    } else {
        let port = crate::mcp_server::running_port()
            .or_else(|| crate::mcp_server::read_info().map(|i| i.port))
            .unwrap_or(crate::mcp_server::DEFAULT_PORT);
        json!({ "mcpServers": { CLIENT_SERVER_NAME: {
            "type": "http",
            "url": format!("http://127.0.0.1:{port}/mcp"),
            "headers": { "Authorization": format!("Bearer {token}") },
        } } })
    };
    serde_json::to_string_pretty(&v).unwrap_or_default()
}

impl Workbench {
    /// The MCP server started or stopped as the settings say (D-693).
    /// Only a window that keeps its state runs it (not a headless
    /// snapshot's).
    pub(crate) fn apply_mcp_settings(&mut self) {
        if !self.persist || self.waker.is_none() {
            return;
        }
        self.retire_shared_token();
        let want = (
            self.settings.bool(ENABLED_KEY),
            self.settings.int(PORT_KEY).clamp(1024, 65535) as u16,
        );
        crate::mcp_server::set_exposure(
            disabled_tools(&self.settings.text(DISABLED_TOOLS_KEY)),
            self.settings.bool(ROUTER_KEY),
        );
        if self.mcp_applied == Some(want) {
            return;
        }
        // A new port: stopped first, then started on it.
        if self
            .mcp_applied
            .is_some_and(|(on, port)| on && port != want.1)
        {
            let _ = crate::mcp_server::ensure(false, 0);
        }
        self.mcp_applied = Some(want);
        if let Err(e) = crate::mcp_server::ensure(want.0, want.1) {
            self.notice = Some(format!("Can't start the MCP server: {e}"));
        }
    }

    /// The shared token retired (D-866), once a run, on a worker (it
    /// reads and writes clients' files, which may be big): its notice
    /// comes on a wake. Only a window that keeps its state does it.
    fn retire_shared_token(&mut self) {
        use std::sync::atomic::Ordering;
        let Some(data) = self.client_data.clone().or_else(crate::state::data_dir) else {
            return;
        };
        if RETIRE_STARTED.swap(true, Ordering::SeqCst) {
            return;
        }
        if !crate::mcp_tokens::has_legacy(&data) {
            return;
        }
        let (clients, home) = self.mcp_clients();
        let waker = self.waker.clone();
        let _ = std::thread::Builder::new()
            .name("mcp-retire".into())
            .spawn(move || {
                let notice = match retire_shared_token(&clients, home.as_deref(), &data) {
                    Ok(Some(r)) => r.notice(),
                    Ok(None) => return,
                    Err(e) => format!("Couldn't retire the shared MCP token: {e}"),
                };
                if let Ok(mut n) = RETIRE_NOTICE.lock() {
                    *n = Some(notice);
                }
                if let Some(w) = waker {
                    w.wake();
                }
            });
    }

    /// The Terminal's banner (D-693), as IntelliJ's: a client that isn't
    /// configured started in a tab (looked for when what runs there
    /// changes); Configure (the setting turned on first, through its
    /// page), Not Now (not again for it this run) or Don't Ask Again.
    pub(crate) fn run_mcp_banner(&mut self, tree: &mut WidgetTree, changed: bool) {
        let (clients, home) = self.mcp_clients();
        if let Some((i, k)) = self.terminal.take_banner_answer(tree)
            && let Some(c) = clients.get(i)
        {
            self.banner_dismissed.insert(c.name);
            match k {
                0 if !self.settings.bool(ENABLED_KEY) => {
                    self.settings_dialog.show(tree, &self.settings, true);
                    self.settings_dialog.select_page(tree, MCP_SERVER_PAGE);
                }
                0 => {
                    if let Some(h) = &home {
                        self.notice = Some(match configure_client(c, h, true) {
                            Ok(_) => {
                                format!("{} is configured: restart it to use OxIDE's tools", c.name)
                            }
                            Err(e) => format!("Couldn't configure {}: {e}", c.name),
                        });
                    }
                }
                2 => {
                    self.settings.set(
                        BANNER_KEY,
                        Some(Value::Bool(false)),
                        crate::settings::Scope::Global,
                    );
                    self.save_settings();
                }
                _ => {}
            }
        }
        if !changed || !self.settings.bool(BANNER_KEY) {
            return;
        }
        let Some(home) = home else { return };
        let running = self.terminal.running_programs(tree);
        let found = clients.iter().enumerate().find(|(_, c)| {
            !self.banner_dismissed.contains(c.name)
                && running.iter().any(|t| {
                    let word = t.split_whitespace().next().unwrap_or("");
                    let base = word.rsplit('/').next().unwrap_or(word);
                    c.programs.contains(&base)
                })
                && !client_configured(c, &home)
        });
        if let Some((i, c)) = found {
            let text = format!(
                "{} is running. Connect it to OxIDE's MCP server, so it can use the IDE's tools?",
                c.name
            );
            self.terminal.show_banner(tree, i, &text);
        }
    }

    /// The MCP servers agents are given (D-694): the global ones, then
    /// the project's (one of the same name replaces the global one),
    /// those turned on.
    pub(crate) fn agent_mcp_servers(&self) -> Vec<McpServerDef> {
        let global = parse_servers(&self.settings.text(SERVERS_KEY)).unwrap_or_default();
        let project = self
            .settings
            .get_in(PROJECT_SERVERS_KEY, crate::settings::Scope::Project)
            .and_then(|v| v.as_str().map(str::to_string))
            .map(|t| parse_servers(&t).unwrap_or_default())
            .unwrap_or_default();
        let mut all: Vec<McpServerDef> = global
            .into_iter()
            .filter(|g| !project.iter().any(|p| p.name == g.name))
            .collect();
        all.extend(project);
        all.retain(|s| s.enabled);
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn servers_read_and_write_as_desktop_apps_json() {
        let text = r#"{"mcpServers": {
            "fs": {"command": "npx", "args": ["-y", "@modelcontextprotocol/server-filesystem", "/tmp"], "env": {"A": "1"}},
            "web": {"url": "https://example.com/mcp", "headers": {"Authorization": "Bearer x"}},
            "old": {"type": "sse", "url": "http://localhost:9/sse", "disabled": true}
        }}"#;
        let s = parse_servers(text).unwrap();
        assert_eq!(s.len(), 3);
        let fs = s.iter().find(|x| x.name == "fs").unwrap();
        assert_eq!(
            fs.summary(),
            "npx -y @modelcontextprotocol/server-filesystem /tmp"
        );
        assert_eq!(fs.to_acp()["env"][0], json!({ "name": "A", "value": "1" }));
        let web = s.iter().find(|x| x.name == "web").unwrap();
        assert_eq!(web.to_acp()["type"], "http");
        assert_eq!(web.to_acp()["headers"][0]["value"], "Bearer x");
        let old = s.iter().find(|x| x.name == "old").unwrap();
        assert!(!old.enabled);
        assert_eq!(old.to_acp()["type"], "sse");
        // Round trip.
        assert_eq!(parse_servers(&servers_json(&s)).unwrap(), s);
        assert!(parse_servers("{\"x\": {}}").is_err());
        assert!(parse_servers("nope").is_err());
        assert!(parse_servers("").unwrap().is_empty());
    }

    /// OxIDE's sessions' bridge (D-867): `oxide mcp --session`, OxIDE's
    /// internal token in its environment, accepted by the server, and
    /// the bridge's client OxIDE's sessions.
    #[test]
    fn sessions_get_the_internal_token_in_their_environment() {
        let s = session_bridge().unwrap();
        let args: Vec<String> = serde_json::from_value(s["args"].clone()).unwrap();
        assert_eq!(&args[args.len() - 2..], ["mcp", "--session"]);
        assert_eq!(
            crate::mcp_server::bridge_client(&args).as_deref(),
            Some(crate::mcp_tokens::SESSION_CLIENT)
        );
        assert_eq!(s["env"][0]["name"], crate::mcp_tokens::SESSION_TOKEN_ENV);
        let token = s["env"][0]["value"].as_str().unwrap();
        assert_eq!(Some(token), crate::mcp_tokens::session_token());
        let dir = std::env::temp_dir().join(format!("oxide-session-{}", std::process::id()));
        let v = crate::mcp_tokens::Verifier::new(dir.clone());
        assert_eq!(v.check(token).unwrap().who(), "An agent");
        assert!(!dir.exists(), "nothing written");
    }

    /// Auto-Configure and Remove on a client in a scratch home.
    #[test]
    fn clients_are_configured_and_unconfigured() {
        let home = std::env::temp_dir().join(format!("oxide-home-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).unwrap();
        std::fs::write(home.join("client.json"), r#"{"keep": 1}"#).unwrap();
        let c = crate::agents::McpClient {
            id: "client",
            name: "Client",
            programs: &["client"],
            config_path: |h| h.join("client.json"),
            installed: |_| true,
            edit: |t, e| {
                let v = e.map(|e| json!({ "command": e.command, "args": e.args }));
                json_set(t, &["mcpServers"], CLIENT_SERVER_NAME, v)
            },
            has: |t, n| json_has(t, &["mcpServers"], n),
        };
        assert!(!client_configured(&c, &home));
        let data = home.join("data");
        configure_client_in(&c, &home, &data, true).unwrap();
        assert!(client_configured(&c, &home));
        let v: Value =
            serde_json::from_str(&std::fs::read_to_string(home.join("client.json")).unwrap())
                .unwrap();
        assert_eq!(v["keep"], 1);
        // The bridge names the client; its token stays in OxIDE's folder.
        assert_eq!(
            v["mcpServers"][CLIENT_SERVER_NAME]["args"],
            json!(["mcp", "--client", "client"])
        );
        let token = crate::mcp_tokens::token_for(&data, Some("client")).unwrap();
        assert!(
            !std::fs::read_to_string(home.join("client.json"))
                .unwrap()
                .contains(&token)
        );
        // Configured again: the same token.
        configure_client_in(&c, &home, &data, true).unwrap();
        assert_eq!(
            crate::mcp_tokens::token_for(&data, Some("client")).unwrap(),
            token
        );
        // Removed: unconfigured and revoked.
        configure_client_in(&c, &home, &data, false).unwrap();
        assert!(!client_configured(&c, &home));
        assert!(crate::mcp_tokens::token_for(&data, Some("client")).is_err());
        let stdio: Value = serde_json::from_str(&manual_config(true, "cursor", "x")).unwrap();
        assert_eq!(
            stdio["mcpServers"][CLIENT_SERVER_NAME]["args"],
            json!(["mcp", "--client", "cursor"])
        );
        let http: Value = serde_json::from_str(&manual_config(false, "cursor", "tok")).unwrap();
        assert_eq!(
            http["mcpServers"][CLIENT_SERVER_NAME]["headers"]["Authorization"],
            "Bearer tok"
        );
        let _ = std::fs::remove_dir_all(&home);
    }

    /// The shared token retired (D-866): a client configured with it is
    /// moved to its own token (its file rewritten as Auto-Configure
    /// writes it, the backup kept), one moved halfway before (its token
    /// issued, its file not yet rewritten) is finished with the same
    /// token, a revoked or unconfigured one is left alone, one whose file
    /// can't be written is reported; then the shared token is refused
    /// and gone, and running it again does nothing.
    #[cfg(unix)]
    #[test]
    fn the_shared_token_is_retired() {
        use crate::mcp_tokens::{self, Kind, LEGACY_FILE, Verifier};
        use std::os::unix::fs::PermissionsExt;
        let home = std::env::temp_dir().join(format!("oxide-home-retire-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(home.join("locked")).unwrap();
        let data = home.join("data");
        std::fs::create_dir_all(&data).unwrap();
        macro_rules! client {
            ($id:literal, $name:literal, $file:literal) => {
                crate::agents::McpClient {
                    id: $id,
                    name: $name,
                    programs: &[],
                    config_path: |h| h.join($file),
                    installed: |_| true,
                    edit: |t, e| {
                        let v = e.map(|e| json!({ "command": e.command, "args": e.args }));
                        json_set(t, &["mcpServers"], CLIENT_SERVER_NAME, v)
                    },
                    has: |t, n| json_has(t, &["mcpServers"], n),
                }
            };
        }
        let clients = [
            client!("app-a", "App A", "a.json"),
            client!("app-b", "App B", "locked/b.json"),
            client!("app-c", "App C", "c.json"),
            client!("app-d", "App D", "d.json"),
            client!("app-e", "App E", "e.json"),
        ];
        let shared =
            r#"{"keep": 1, "mcpServers": {"oxide-ide": {"command": "oxide", "args": ["mcp"]}}}"#;
        for f in ["a.json", "locked/b.json", "e.json"] {
            std::fs::write(home.join(f), shared).unwrap();
        }
        // App D was moved and then revoked by the user.
        let d_file = r#"{"mcpServers": {"oxide-ide": {"command": "oxide", "args": ["mcp", "--client", "app-d"]}}}"#;
        std::fs::write(home.join("d.json"), d_file).unwrap();
        mcp_tokens::issue(&data, "app-d", "App D", Kind::Auto).unwrap();
        mcp_tokens::revoke(&data, "app-d").unwrap();
        // App E: a run stopped after its token was issued.
        let e = mcp_tokens::issue(&data, "app-e", "App E", Kind::Auto).unwrap();
        let old = "ab".repeat(24);
        std::fs::write(data.join(LEGACY_FILE), &old).unwrap();
        let v = Verifier::new(data.clone());
        // Halfway, both work: nothing names a token that's refused.
        assert!(v.check(&old).is_some() && v.check(&e).is_some());
        std::fs::set_permissions(home.join("locked"), std::fs::Permissions::from_mode(0o555))
            .unwrap();

        let r = retire_shared_token(&clients, Some(&home), &data)
            .unwrap()
            .expect("retired");
        std::fs::set_permissions(home.join("locked"), std::fs::Permissions::from_mode(0o755))
            .unwrap();
        assert_eq!(r.moved, ["App A", "App E"]);
        assert_eq!(r.failed.len(), 1);
        assert_eq!(r.failed[0].0, "App B");
        let n = r.notice();
        assert!(n.starts_with("The shared MCP token is retired\n"), "{n}");
        assert!(
            n.contains("App A and App E are now connected") && n.contains("Couldn't move App B")
        );
        assert!(n.contains("Auto-Configure") && !n.contains(&old));
        // The shared token: refused, gone.
        assert!(v.check(&old).is_none());
        assert!(!data.join(LEGACY_FILE).exists());
        // App A: its own token, accepted, its file rewritten with it named.
        let a = mcp_tokens::token_for(&data, Some("app-a")).unwrap();
        assert!(v.check(&a).is_some_and(|c| c.id == "app-a"));
        let text = std::fs::read_to_string(home.join("a.json")).unwrap();
        let json: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(json["keep"], 1);
        assert_eq!(
            json["mcpServers"][CLIENT_SERVER_NAME]["args"],
            json!(["mcp", "--client", "app-a"])
        );
        assert!(!text.contains(&a), "no token in the client's file");
        assert_eq!(
            std::fs::read_to_string(home.join("a.json.oxide-backup")).unwrap(),
            shared
        );
        // App E: finished with the token it had.
        assert_eq!(mcp_tokens::token_for(&data, Some("app-e")).unwrap(), e);
        assert!(
            std::fs::read_to_string(home.join("e.json"))
                .unwrap()
                .contains("app-e")
        );
        // App B: unchanged, no token left half-made.
        assert_eq!(
            std::fs::read_to_string(home.join("locked/b.json")).unwrap(),
            shared
        );
        assert!(mcp_tokens::load(&data).get("app-b").is_none());
        // App C untouched; App D still revoked, its file as it was.
        assert!(!home.join("c.json").exists());
        assert!(
            mcp_tokens::load(&data)
                .get("app-d")
                .unwrap()
                .token
                .is_none()
        );
        assert_eq!(
            std::fs::read_to_string(home.join("d.json")).unwrap(),
            d_file
        );
        // Again: nothing to do.
        assert_eq!(retire_shared_token(&clients, Some(&home), &data), Ok(None));
        let _ = std::fs::remove_dir_all(&home);
    }

    /// Auto-Configure never loses a client's file (D-709): one that
    /// can't be read isn't taken as empty, one that isn't valid is left
    /// alone, what it was is kept once, a write leaves no temporary file,
    /// and a link is written through.
    #[cfg(unix)]
    #[test]
    fn client_configs_are_written_safely() {
        use std::os::unix::fs::PermissionsExt;
        let home = std::env::temp_dir().join(format!("oxide-home-safe-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(home.join("dotfiles")).unwrap();
        let c = crate::agents::McpClient {
            id: "client",
            name: "Client",
            programs: &["client"],
            config_path: |h| h.join("client.json"),
            installed: |_| true,
            edit: |t, e| {
                let v = e.map(|e| json!({ "command": e.command, "args": e.args }));
                json_set(t, &["mcpServers"], CLIENT_SERVER_NAME, v)
            },
            has: |t, n| json_has(t, &["mcpServers"], n),
        };
        // Not valid: left as it is.
        std::fs::write(home.join("client.json"), "{ broken").unwrap();
        assert!(configure_client_in(&c, &home, &home.join("data"), true).is_err());
        assert_eq!(
            std::fs::read_to_string(home.join("client.json")).unwrap(),
            "{ broken"
        );
        // Can't be read (a folder in its place): an error, nothing made.
        std::fs::remove_file(home.join("client.json")).unwrap();
        std::fs::create_dir(home.join("client.json")).unwrap();
        assert!(configure_client_in(&c, &home, &home.join("data"), true).is_err());
        std::fs::remove_dir(home.join("client.json")).unwrap();
        // Through a link to the real file, which keeps its permissions.
        let real = home.join("dotfiles/client.json");
        std::fs::write(&real, r#"{"keep": 1}"#).unwrap();
        std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o600)).unwrap();
        std::os::unix::fs::symlink(&real, home.join("client.json")).unwrap();
        configure_client_in(&c, &home, &home.join("data"), true).unwrap();
        assert!(
            std::fs::symlink_metadata(home.join("client.json"))
                .unwrap()
                .file_type()
                .is_symlink()
        );
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&real).unwrap()).unwrap();
        assert_eq!(v["keep"], 1);
        assert!(v["mcpServers"][CLIENT_SERVER_NAME].is_object());
        assert_eq!(
            std::fs::metadata(&real).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert_eq!(
            std::fs::read_to_string(backup_path(&real)).unwrap(),
            r#"{"keep": 1}"#
        );
        let leftovers: Vec<_> = std::fs::read_dir(home.join("dotfiles"))
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
            .collect();
        assert!(leftovers.is_empty());
        // Removing keeps the first backup as it was.
        configure_client_in(&c, &home, &home.join("data"), false).unwrap();
        assert_eq!(
            std::fs::read_to_string(backup_path(&real)).unwrap(),
            r#"{"keep": 1}"#
        );
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn client_configs_keep_what_else_they_hold() {
        let before = r#"{"theme": "dark", "mcpServers": {"other": {"command": "x"}}}"#;
        let after = json_set(
            before,
            &["mcpServers"],
            "oxide-ide",
            Some(json!({"command": "/a/oxide", "args": ["mcp"]})),
        )
        .unwrap();
        let v: Value = serde_json::from_str(&after).unwrap();
        assert_eq!(v["theme"], "dark");
        assert_eq!(v["mcpServers"]["other"]["command"], "x");
        assert_eq!(v["mcpServers"]["oxide-ide"]["args"][0], "mcp");
        assert!(json_has(&after, &["mcpServers"], "oxide-ide"));
        let removed = json_set(&after, &["mcpServers"], "oxide-ide", None).unwrap();
        assert!(!json_has(&removed, &["mcpServers"], "oxide-ide"));
        // A missing file: made.
        let fresh = json_set("", &["mcp"], "oxide-ide", Some(json!({"type": "local"}))).unwrap();
        assert!(json_has(&fresh, &["mcp"], "oxide-ide"));
        assert!(json_set("[1]", &["mcpServers"], "x", None).is_err());
    }
}
