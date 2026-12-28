//! The documentation's pages the app puts together (D-431): what languages,
//! profiles and agents contribute, the plugin guide and its interface, and
//! the references to languages and run configuration types; and
//! `oxide mcp`, the documentation as an MCP server over stdio for agents
//! outside the IDE.

use std::io::{BufRead, Write};

use oxide_ui::kit::{Action, ActionRegistry, Keymap};
use oxide_workbench::docs::{self, DocPage, reference};
use oxide_workbench::language::Language;
use oxide_workbench::profile::LanguageProfile;
use oxide_workbench::run_configs::ConfigType;
use serde_json::{Value, json};

/// Every page beside the platform's: languages', profiles' and agents'
/// own, the plugin guide, and the references made from the languages.
pub fn pages(
    languages: &[Box<dyn Language>],
    profiles: &[Box<dyn LanguageProfile>],
    config_types: &[ConfigType],
) -> Vec<DocPage> {
    let mut pages = Vec::new();
    for l in languages {
        pages.extend(l.contributions().docs);
    }
    for p in profiles {
        pages.extend(p.docs());
    }
    pages.extend(oxide_agent_claude::docs());
    pages.extend(oxide_keymaps::docs());
    pages.extend(oxide_import::docs());
    pages.push(docs::page("lore", oxide_vcs_lore::DOCS));
    pages.push(docs::page("jj", oxide_vcs_jj::DOCS));
    pages.extend(plugin_pages());
    let langs: Vec<&dyn Language> = languages.iter().map(|l| l.as_ref()).collect();
    pages.push(reference::languages(&langs));
    pages.push(reference::run_types(config_types));
    pages
}

/// The plugin guide (`docs/plugins.md`) and the interface plugins'
/// components implement (`wit/`).
fn plugin_pages() -> Vec<DocPage> {
    let guide = include_str!("../../../docs/plugins.md");
    // Its title is the page's; links into the repository mean nothing here.
    let body =
        guide.split_once('\n').map_or(
            guide,
            |(first, rest)| {
                if first.starts_with("# ") { rest } else { guide }
            },
        );
    let wit = include_str!("../../../wit/oxide-plugin.wit");
    vec![
        DocPage::new(
            "plugins",
            "Plugins",
            100,
            "Writing a plugin",
            "What a plugin can add (a language, inspections, actions, annotators and their colors), its manifest, grammars and queries, its WebAssembly component, and installing it.",
            local_links(body.trim()),
        ),
        DocPage::new(
            "plugin-interface",
            "Plugins",
            101,
            "The plugin interface (WIT)",
            "The WIT worlds a plugin's component implements: the calls OxIDE makes and the types they take.",
            format!(
                "A plugin's code is a WebAssembly component that implements one or both of these worlds (`wit/oxide-plugin.wit`). \
                 See [Writing a plugin](doc:plugins) for how to build one.\n\n## oxide-plugin.wit\n\n```wit\n{}\n```\n",
                wit.trim_end()
            ),
        ),
    ]
}

/// `[text](target)` with a target in the repository (no scheme, not an
/// anchor) becomes `text`.
fn local_links(md: &str) -> String {
    let mut out = String::with_capacity(md.len());
    let mut rest = md;
    while let Some(open) = rest.find('[') {
        let after = &rest[open..];
        let (Some(mid), true) = (after.find("]("), true) else {
            break;
        };
        let Some(close) = after[mid..].find(')') else {
            break;
        };
        let text = &after[1..mid];
        let target = &after[mid + 2..mid + close];
        out.push_str(&rest[..open]);
        if target.contains(':') || target.starts_with('#') || text.contains('[') {
            out.push_str(&after[..mid + close + 1]);
        } else {
            out.push_str(text);
        }
        rest = &after[mid + close + 1..];
    }
    out.push_str(rest);
    out
}

/// Actions only some projects register (profiles' actions and tool
/// windows): the docs name them whichever profile is active.
pub fn profile_actions(
    parts: &[oxide_workbench::profile::ProfileParts],
    windows: &[oxide_workbench::ToolWindow],
) -> Vec<(Action, String, Option<String>)> {
    let mut out: Vec<_> = parts
        .iter()
        .flat_map(|p| p.contributions.actions.iter().cloned())
        .collect();
    out.extend(
        windows
            .iter()
            .map(|tw| (tw.action(), tw.title.clone(), tw.keys.clone())),
    );
    out
}

/// Languages' requests of their servers (D-595): their titles, and keys
/// not already taken, as the workbench installs them.
fn install_requests(
    languages: &[Box<dyn Language>],
    keymap: &mut Keymap,
    registry: &mut ActionRegistry,
) {
    let all = oxide_workbench::language::contributions(languages);
    // Languages' editor commands (D-675): keys before the platform's.
    for c in all.commands.iter().flat_map(|c| c.commands.iter()) {
        if let Some(k) = c.keys {
            keymap.bind_first(k, c.action.clone());
        }
        if registry.title(&c.action).is_none() {
            registry.register_owned(c.action.clone(), c.title.to_string());
        }
    }
    for r in all.server_requests {
        if let Some(k) = r.keys
            && let Some(stroke) = oxide_ui::kit::Keystroke::parse(k)
            && keymap.lookup(&stroke).is_empty()
        {
            keymap.bind(k, r.action.clone());
        }
        if registry.title(&r.action).is_none() {
            registry.register_owned(r.action, r.title.to_string());
        }
    }
}

// ── oxide mcp ──────────────────────────────────────────────────────────

/// MCP revisions it answers in; it answers the client's own when it's one
/// of them (its tools are the same in all), else the newest.
const VERSIONS: &[&str] = &["2024-11-05", "2025-03-26", "2025-06-18", "2025-11-25"];

/// The docs to serve: those the IDE last exported (with the user's keys
/// and plugins), else built here with the default keys.
fn served(
    languages: &[Box<dyn Language>],
    profiles: &[Box<dyn LanguageProfile>],
    config_types: &[ConfigType],
) -> docs::Docs {
    if let Some(d) = docs::export_path().and_then(|p| docs::import(&p)) {
        return d;
    }
    let mut keymap = Keymap::default_macos();
    let mut registry = ActionRegistry::standard();
    oxide_workbench::install_builtin(&mut keymap, &mut registry);
    install_requests(languages, &mut keymap, &mut registry);
    let table = docs::ActionTable::new(&keymap, &registry);
    let mut settings = oxide_workbench::settings::platform();
    for l in languages {
        settings.extend(l.contributions().settings);
    }
    docs::assemble(pages(languages, profiles, config_types), &table, &settings)
}

/// Serve the docs over stdin and stdout (newline-delimited JSON-RPC) until
/// stdin closes. The docs are read again when the IDE exports new ones.
pub fn serve_mcp(
    languages: Vec<Box<dyn Language>>,
    profiles: Vec<Box<dyn LanguageProfile>>,
    config_types: Vec<ConfigType>,
) {
    let stamp = || {
        docs::export_path()
            .and_then(|p| std::fs::metadata(p).ok())
            .and_then(|m| m.modified().ok())
    };
    let mut seen = stamp();
    let mut current = served(&languages, &profiles, &config_types);
    let stdin = std::io::stdin();
    let mut out = std::io::stdout().lock();
    // Started by an agent the IDE runs (D-693): its session has the IDE's
    // tools already, so this offers none (unless the IDE asked for it as
    // the session's own server, `--session`).
    let in_session = std::env::var_os(oxide_workbench::agents::SESSION_ENV).is_some()
        && !std::env::args().any(|a| a == "--session");
    let project = std::env::current_dir().unwrap_or_default();
    // The client it's for (D-777): `--client <id>`, whose own token it
    // sends, read for each message (a regenerated one is picked up);
    // `--session`, OxIDE's own sessions', whose internal token OxIDE put
    // in its environment (D-867); none for a client configured before
    // per-app tokens (the old token, until it's retired, D-866).
    let args: Vec<String> = std::env::args().collect();
    let client = oxide_workbench::mcp_server::bridge_client(&args);
    let data = oxide_workbench::state::data_dir();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        if in_session {
            let reply = serde_json::from_str::<Value>(&line)
                .ok()
                .and_then(|m| empty_answer(&m));
            if let Some(r) = reply
                && (writeln!(out, "{r}").is_err() || out.flush().is_err())
            {
                break;
            }
            continue;
        }
        // The IDE running with its MCP server on (D-693): the line goes
        // to it, and its answer back; else the documentation is served
        // here.
        if let Some(info) = oxide_workbench::mcp_server::read_info()
            && oxide_workbench::mcp_server::reachable(&info)
        {
            let sent = data
                .as_deref()
                .ok_or_else(|| "there's no data folder".to_string())
                .and_then(|d| oxide_workbench::mcp_tokens::bridge_token(d, client.as_deref()))
                .and_then(|token| {
                    oxide_workbench::mcp_server::forward(&info, &token, &project, &line)
                });
            match sent {
                Ok(Some(r)) => {
                    if writeln!(out, "{r}").is_err() || out.flush().is_err() {
                        break;
                    }
                    continue;
                }
                Ok(None) => continue,
                Err(e) => {
                    let id = serde_json::from_str::<Value>(&line)
                        .ok()
                        .and_then(|m| m.get("id").cloned());
                    if let Some(id) = id {
                        let r = json!({
                            "jsonrpc": "2.0", "id": id,
                            "error": { "code": -32603, "message": format!("OxIDE: {e}") },
                        });
                        if writeln!(out, "{r}").is_err() || out.flush().is_err() {
                            break;
                        }
                    }
                    continue;
                }
            }
        }
        let now = stamp();
        if now != seen {
            seen = now;
            current = served(&languages, &profiles, &config_types);
        }
        let reply = match serde_json::from_str::<Value>(&line) {
            Ok(msg) => answer(&current, &msg),
            Err(e) => Some(json!({
                "jsonrpc": "2.0",
                "id": null,
                "error": { "code": -32700, "message": format!("Parse error: {e}") },
            })),
        };
        if let Some(r) = reply
            && (writeln!(out, "{r}").is_err() || out.flush().is_err())
        {
            break;
        }
    }
}

/// The answer in an agent session the IDE runs (D-693): a server with no
/// tools, its session having them.
pub fn empty_answer(msg: &Value) -> Option<Value> {
    let id = msg.get("id")?.clone();
    let result = match msg["method"].as_str().unwrap_or("") {
        "initialize" => {
            let asked = msg["params"]["protocolVersion"].as_str().unwrap_or("");
            let version = if VERSIONS.contains(&asked) {
                asked
            } else {
                VERSIONS[VERSIONS.len() - 1]
            };
            json!({
                "protocolVersion": version,
                "capabilities": { "tools": {} },
                "serverInfo": { "name": "oxide-ide", "version": env!("CARGO_PKG_VERSION") },
                "instructions": "This session runs in OxIDE, whose tools it has through its `oxide` server.",
            })
        }
        "tools/list" => json!({ "tools": [] }),
        "ping" => json!({}),
        m => {
            return Some(json!({
                "jsonrpc": "2.0", "id": id,
                "error": { "code": -32601, "message": format!("Method not found: {m}") },
            }));
        }
    };
    Some(json!({ "jsonrpc": "2.0", "id": id, "result": result }))
}

/// The answer to one message (`None` for a notification).
pub fn answer(d: &docs::Docs, msg: &Value) -> Option<Value> {
    let id = msg.get("id")?.clone();
    let method = msg["method"].as_str().unwrap_or("");
    let ok = |result: Value| Some(json!({ "jsonrpc": "2.0", "id": id, "result": result }));
    match method {
        "initialize" => {
            let asked = msg["params"]["protocolVersion"].as_str().unwrap_or("");
            let version = if VERSIONS.contains(&asked) {
                asked
            } else {
                VERSIONS[VERSIONS.len() - 1]
            };
            ok(json!({
                "protocolVersion": version,
                "capabilities": { "tools": {} },
                "serverInfo": { "name": "oxide-docs", "version": env!("CARGO_PKG_VERSION") },
                "instructions": oxide_workbench::agent_tools::DOCS_INSTRUCTIONS,
            }))
        }
        "ping" => ok(json!({})),
        "tools/list" => ok(json!({ "tools": oxide_workbench::agent_tools::docs_tools() })),
        "tools/call" => {
            let (name, args) = oxide_workbench::agent_tools::call_of(&msg["params"]);
            match oxide_workbench::agent_tools::docs_call(d, &name, &args) {
                Some(r) => ok(r),
                None => Some(json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "error": { "code": -32602, "message": format!("Unknown tool: {name}") },
                })),
            }
        }
        _ => Some(json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": { "code": -32601, "message": format!("Method not found: {method}") },
        })),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repository_links_become_text() {
        assert_eq!(
            local_links("See [ADR 0018](adr/0018.md), [web](https://x.y) and [here](#a)."),
            "See ADR 0018, [web](https://x.y) and [here](#a)."
        );
    }

    #[test]
    fn the_server_answers_mcp() {
        let d = docs::Docs::build(
            vec![DocPage::new(
                "git",
                "Version control",
                50,
                "Git",
                "Commits.",
                "## Branches\n\nCompare branches.",
            )],
            &docs::Context {
                actions: &docs::ActionTable::default(),
                exe: "oxide".into(),
            },
        );
        let init = answer(
            &d,
            &json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}),
        )
        .unwrap();
        assert_eq!(init["result"]["protocolVersion"], "2025-06-18");
        assert!(
            answer(
                &d,
                &json!({"jsonrpc":"2.0","method":"notifications/initialized"})
            )
            .is_none()
        );
        let list = answer(&d, &json!({"jsonrpc":"2.0","id":2,"method":"tools/list"})).unwrap();
        assert_eq!(list["result"]["tools"].as_array().unwrap().len(), 3);
        let found = answer(
            &d,
            &json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"docs_search","arguments":{"query":"compare branches"}}}),
        )
        .unwrap();
        let text = found["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("`git#branches`"), "{text}");
        let bad = answer(&d, &json!({"jsonrpc":"2.0","id":4,"method":"nope"})).unwrap();
        assert_eq!(bad["error"]["code"], -32601);
    }

    /// Every page the app makes, with the platform's and the IDE's real
    /// actions: each parses, and every placeholder names an action.
    #[test]
    fn every_page_names_real_actions() {
        let mut keymap = Keymap::default_macos();
        let mut registry = ActionRegistry::standard();
        oxide_workbench::install_builtin(&mut keymap, &mut registry);
        // Tool windows the workbench and the app make, and every profile's
        // actions.
        let root = std::env::temp_dir();
        let (parts, windows, _) =
            oxide_workbench::profile::activate_each(&crate::profiles(), &root);
        for (a, t, k) in profile_actions(&parts, &windows) {
            if let Some(k) = k {
                keymap.bind(&k, a.clone());
            }
            registry.register_owned(a, t);
        }
        for id in [
            "project",
            "commit",
            "terminal",
            "problems",
            "find",
            "structure",
            "bookmarks",
            "documentation",
            "run",
            "debug",
            "build",
            "notifications",
            "agents",
            "preview",
            "git",
            "pullRequests",
            "services",
            "endpoints",
        ] {
            registry.register_owned(Action(format!("toolwindow.{id}").into()), id.into());
        }
        let langs = crate::languages();
        install_requests(&langs, &mut keymap, &mut registry);
        let table = docs::ActionTable::new(&keymap, &registry);
        let profiles = crate::profiles();
        let t = std::time::Instant::now();
        let contributed = pages(
            &langs,
            &profiles,
            &[
                oxide_workbench::run_configs::program_type(),
                oxide_workbench::run_configs::compound_type(),
                oxide_workbench::run_configs::pipeline_type(),
            ],
        );
        let made = t.elapsed();
        let t = std::time::Instant::now();
        let d = docs::assemble(contributed, &table, &oxide_workbench::settings::platform());
        let built = t.elapsed();
        let t = std::time::Instant::now();
        let hits = d.search("compare branches", 8).len();
        eprintln!(
            "docs: {} pages, {} KB; contributed pages {made:?}, built {built:?}, a search {:?} ({hits} hits)",
            d.pages.len(),
            d.pages.iter().map(|p| p.body.len()).sum::<usize>() / 1024,
            t.elapsed()
        );
        assert!(d.unknown.is_empty(), "unknown actions: {:?}", d.unknown);
        let ids: Vec<&str> = d.pages.iter().map(|p| p.id.as_str()).collect();
        for want in [
            "welcome",
            "plugins",
            "plugin-interface",
            "reference-actions",
            "profile-rust",
        ] {
            assert!(ids.contains(&want), "no page {want}");
        }
        // A page's own icon (D-469) is a language's files': a name some
        // language gives an icon, not the generic file's.
        let icons = oxide_workbench::language::contributions(&langs).file_icons;
        for p in &d.pages {
            if let Some(name) = &p.icon {
                assert!(
                    oxide_workbench::language::file_icon(&icons, name).is_some(),
                    "{}: no language's icon for {name}",
                    p.id
                );
            }
        }
        assert!(d.pages.iter().filter(|p| p.icon.is_some()).count() >= 7);
        // Every link goes to a page there is.
        for p in &d.pages {
            let mut rest = p.body.as_str();
            while let Some(at) = rest.find("](doc:") {
                let tail = &rest[at + 6..];
                let end = tail.find(')').unwrap();
                let id = tail[..end].split('#').next().unwrap();
                assert!(ids.contains(&id), "{}: a link to no page: {id}", p.id);
                rest = &tail[end..];
            }
        }
    }

    /// The documentation's screenshots (D-1045), across every crate's
    /// pages: each `screenshot:` a page names is one of its own, each one
    /// a page has is named by it, names are unique, both themes' pictures
    /// are PNGs of the same size, at 2x (even sides), and a shot with a
    /// video has it in both themes in the repository (D-1064).
    #[test]
    fn every_screenshot_is_named_and_whole() {
        use oxide_workbench::docs::screenshot;
        let mut pages = docs::platform_pages();
        pages.extend(pages_of_languages());
        let mut names = std::collections::HashSet::new();
        let mut problems = Vec::new();
        for p in &pages {
            let named = screenshot::named_in(&p.body);
            for n in &named {
                if !p.screenshots.iter().any(|s| s.name == n) {
                    problems.push(format!("{}: names {n}, which it doesn't have", p.id));
                }
            }
            for s in &p.screenshots {
                if !names.insert(s.name) {
                    problems.push(format!("{}: {} is another page's name too", p.id, s.name));
                }
                if !named.iter().any(|n| n == s.name) {
                    problems.push(format!("{}: has {}, never shown", p.id, s.name));
                }
                let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
                for dark in [false, true] {
                    if let Some(video) = s.video_path(&root, dark)
                        && !video.is_file()
                    {
                        problems.push(format!("{}: {}: no {}", p.id, s.name, video.display()));
                    }
                }
                let (light, dark) = (screenshot::png_size(s.light), screenshot::png_size(s.dark));
                match (light, dark) {
                    (Some(l), Some(d)) if l == d && l.0 % 2 == 0 && l.1 % 2 == 0 => {}
                    _ => problems.push(format!(
                        "{}: {}: light {light:?}, dark {dark:?}",
                        p.id, s.name
                    )),
                }
            }
        }
        assert!(problems.is_empty(), "{}", problems.join("\n"));
        assert!(names.len() >= 20, "{} screenshots", names.len());
    }

    /// The documentation's code, coloured for the website (D-1046): a
    /// fence's language finds its grammar, its tokens get each theme's
    /// look, a `text` block stays plain, and every fenced block in the
    /// real pages that names a language is coloured.
    #[test]
    fn the_docs_code_is_coloured_in_both_themes() {
        use oxide_workbench::docs::code;
        let grammars = oxide_workbench::language::contributions(&crate::languages()).grammars;
        let syntax = oxide_workbench::syntax::Syntax::new(grammars);
        let mut export = json!({ "pages": [{ "id": "p", "body":
            "```wit\ninterface lang {\n  parse: func(text: string) -> list<u8>;\n}\n```\n\n```text\nplain\n```\n" }] });
        code::colour(&mut export, &syntax);
        let blocks = &export["pages"][0]["code"];
        assert!(blocks[1].is_null(), "text is plain");
        let first = blocks[0]["lines"][0].as_array().unwrap();
        assert_eq!(first[0][0], "interface");
        let class = first[0][1].as_str().expect("a keyword is coloured");
        let look = &export["code_styles"][class];
        assert!(
            look["light"]["color"].is_string() && look["light"] != look["dark"],
            "{look}"
        );
        // The lines put back together are the code.
        let text: Vec<String> = blocks[0]["lines"]
            .as_array()
            .unwrap()
            .iter()
            .map(|l| {
                l.as_array()
                    .unwrap()
                    .iter()
                    .map(|t| t[0].as_str().unwrap())
                    .collect()
            })
            .collect();
        assert_eq!(
            text.join("\n"),
            "interface lang {\n  parse: func(text: string) -> list<u8>;\n}"
        );

        // Every page's fences that name a language have its grammar.
        let mut pages = docs::platform_pages();
        pages.extend(pages_of_languages());
        pages.extend(plugin_pages());
        let mut missing = Vec::new();
        for p in &pages {
            for (lang, body) in code::fenced_blocks(&p.body) {
                if lang.is_empty() || lang == "text" {
                    continue;
                }
                if syntax.snippet_layers(&lang, &body).is_none() {
                    missing.push(format!("{}: ```{lang}", p.id));
                }
            }
        }
        assert!(missing.is_empty(), "no grammar for: {missing:?}");
    }

    /// Languages' and profiles' own pages.
    fn pages_of_languages() -> Vec<DocPage> {
        let mut out = Vec::new();
        for l in crate::languages() {
            out.extend(l.contributions().docs);
        }
        for p in crate::profiles() {
            out.extend(p.docs());
        }
        out
    }
}

/// Other editors' keymaps (D-902) name only OxIDE's actions (a tool
/// window's by its `toolwindow.` id), so none of their keys goes nowhere.
#[cfg(test)]
mod keymap_presets {
    #[test]
    fn predefined_keymaps_name_real_actions() {
        let mut keymap = oxide_ui::kit::Keymap::default_macos();
        let mut registry = oxide_ui::kit::ActionRegistry::standard();
        oxide_workbench::install_builtin(&mut keymap, &mut registry);
        let known: std::collections::HashSet<&str> =
            registry.entries.iter().map(|e| e.action.as_str()).collect();
        let windows = [
            "project",
            "commit",
            "git",
            "debug",
            "run",
            "find",
            "terminal",
            "problems",
            "structure",
            "bookmarks",
            "documentation",
            "services",
            "build",
        ];
        let mut unknown = Vec::new();
        for k in oxide_keymaps::keymaps() {
            for action in k.keys.keys() {
                let window = action
                    .strip_prefix("toolwindow.")
                    .is_some_and(|w| windows.contains(&w));
                if !known.contains(action.as_str()) && !window {
                    unknown.push(format!("{}: {action}", k.id));
                }
            }
        }
        assert!(unknown.is_empty(), "unknown actions: {unknown:?}");
    }
}
