//! Reference pages made from the registries (D-431): every action and its
//! keys, every setting, every language, every run configuration type. They
//! follow what's installed, so they can't go stale.

use super::{ActionTable, DocPage};
use crate::language::Language;
use crate::run_configs::ConfigType;
use crate::settings::{Kind, SettingDef};

/// Every action with a title: its keys and id, those with keys first.
pub fn actions(table: &ActionTable) -> DocPage {
    let mut rows: Vec<(&str, &str, &[String])> = table
        .actions
        .iter()
        .map(|(id, (title, keys))| (title.as_str(), id.as_str(), keys.as_slice()))
        .collect();
    rows.sort_by(|a, b| {
        a.0.to_lowercase()
            .cmp(&b.0.to_lowercase())
            .then(a.1.cmp(b.1))
    });
    let mut body = String::from(
        "Every command in OxIDE, with the shortcut it has now (yours, if you changed it) \
         and its id. Run any of them with {{action:ide.findAction}}: type part of its name. \
         Change a shortcut on the [Keymap](doc:keymap) page of Settings.\n",
    );
    for (heading, with_keys) in [
        ("Actions with shortcuts", true),
        ("Actions without shortcuts", false),
    ] {
        body += &format!("\n## {heading}\n\n| Action | Shortcut | Id |\n|---|---|---|\n");
        for (title, id, keys) in rows.iter().filter(|r| !r.2.is_empty() == with_keys) {
            let keys = keys
                .iter()
                .map(|k| format!("`{k}`"))
                .collect::<Vec<_>>()
                .join(", ");
            // A tool window's toggle has the window's name ("Debug"):
            // say which it is.
            let title = if id.starts_with("toolwindow.") {
                format!("{title} (tool window)")
            } else {
                title.to_string()
            };
            body += &format!("| {} | {keys} | `{id}` |\n", cell(&title));
        }
    }
    DocPage::new(
        "reference-actions",
        "Reference",
        200,
        "Actions and shortcuts",
        "Every action, its keyboard shortcut and its id.",
        body,
    )
}

/// Every setting by the Settings page it's on: title, key, what it does,
/// its default and values. The pages are headings in the Settings window's
/// tree (D-1047): `## Editor`, then `### Code Style`, then `#### Rust`; a
/// page's own settings come before the pages inside it.
pub fn settings(defs: &[SettingDef]) -> DocPage {
    let mut pages: Vec<&str> = Vec::new();
    for d in defs {
        if !pages.contains(&d.page) {
            pages.push(d.page);
        }
    }
    // By the tree's names, part by part (`Editor` before `Editor/General`).
    pages.sort_by(|a, b| a.split('/').cmp(b.split('/')));
    let mut body = String::from(
        "Every setting, by the page of the Settings window it's on ({{action:ide.settings}}), \
         under its place in the window's tree. Each one's key is its name in `settings.toml`; \
         those marked *per project* can be set for this project alone. See [Settings](doc:settings).\n",
    );
    // The headings written so far, as the path down to the last one.
    let mut open: Vec<&str> = Vec::new();
    for page in pages {
        let parts: Vec<&str> = page.split('/').collect();
        let same = open.iter().zip(&parts).take_while(|(a, b)| a == b).count();
        // The parts not yet headed, each a level deeper (`##` for the top).
        for (depth, part) in parts.iter().enumerate().skip(same) {
            let hashes = "#".repeat((depth + 2).min(super::SECTION_DEPTH));
            body += &format!("\n{hashes} {part}\n\n");
        }
        open = parts;
        for d in defs.iter().filter(|d| d.page == page) {
            body += &format!("- **{}** (`{}`)", d.title, d.key);
            if !d.help.is_empty() {
                body += &format!(": {}", d.help.trim_end_matches('.'));
            }
            body += ".";
            match &d.kind {
                Kind::Choice(options) => {
                    let values = options
                        .iter()
                        // An empty value is written as settings.toml has it.
                        .map(|(v, l)| match *v {
                            "" => format!("`\"\"` ({l})"),
                            v => format!("`{v}` ({l})"),
                        })
                        .collect::<Vec<_>>()
                        .join(", ");
                    body += &format!(" One of {values}.");
                }
                Kind::Int { min, max } => body += &format!(" From {min} to {max}."),
                Kind::List(oxide_ui::kit::widgets::ListItems::Folders) => {
                    body += " A list of folders (an array of paths; `~` is the home folder).";
                }
                Kind::List(oxide_ui::kit::widgets::ListItems::Text) => {
                    body += " A list (an array of strings).";
                }
                _ => {}
            }
            if !d.default.is_null()
                && d.default != serde_json::json!("")
                && d.default != serde_json::json!([])
            {
                body += &format!(" Default: `{}`.", d.default);
            }
            if d.project {
                body += " *Per project.*";
            }
            body += "\n";
        }
    }
    DocPage::new(
        "reference-settings",
        "Reference",
        201,
        "Settings",
        "Every setting: where it is in Settings, its key in settings.toml, its default and values.",
        body,
    )
}

/// Every language: the files it reads, its language server, and the run
/// configuration types it brings.
pub fn languages(languages: &[&dyn Language]) -> DocPage {
    let mut langs: Vec<(&str, crate::language::LanguageContributions)> = languages
        .iter()
        .map(|l| (l.name(), l.contributions()))
        .collect();
    langs.sort_by_key(|(n, _)| n.to_lowercase());
    let mut body = String::from(
        "Every language OxIDE knows. A language is always on: it colors and folds its files, \
         lists their symbols and starts its language server when one of its files opens. \
         Its tools (build, test, project sync) come with a [profile](doc:languages-and-profiles).\n\n\
         | Language | Files | Language server |\n|---|---|---|\n",
    );
    let files = |c: &crate::language::LanguageContributions| {
        let mut exts: Vec<String> = c
            .grammars
            .iter()
            .flat_map(|g| g.extensions.iter())
            .chain(c.highlighters.iter().flat_map(|h| h.0.iter()))
            .chain(c.file_types.iter().map(|f| &f.extension))
            .filter(|e| !e.is_empty())
            .map(|e| format!("`.{e}`"))
            .collect();
        exts.extend(
            c.file_types
                .iter()
                .flat_map(|f| f.names.iter())
                .map(|n| format!("`{n}`")),
        );
        let mut seen = std::collections::HashSet::new();
        exts.retain(|e| seen.insert(e.clone()));
        exts
    };
    let servers = |c: &crate::language::LanguageContributions| {
        c.language_servers
            .iter()
            .filter(|s| s.companion.is_none())
            .map(|s| format!("`{}`", s.command))
            .collect::<Vec<_>>()
    };
    for (name, c) in &langs {
        let f = files(c);
        let shown = if f.len() > 6 {
            format!("{}, …", f[..6].join(", "))
        } else {
            f.join(", ")
        };
        let s = servers(c);
        body += &format!(
            "| {} | {} | {} |\n",
            cell(name),
            if shown.is_empty() {
                "—".into()
            } else {
                shown
            },
            if s.is_empty() {
                "—".into()
            } else {
                s.join(", ")
            }
        );
    }
    for (name, c) in &langs {
        body += &format!("\n## {name}\n\n");
        let f = files(c);
        if !f.is_empty() {
            body += &format!("- **Files:** {}\n", f.join(", "));
        }
        for s in &c.language_servers {
            // One beside the main server (D-519).
            if s.companion.is_some() {
                body += &format!("- **Beside it, where installed:** `{}`.\n", s.command);
                continue;
            }
            body += &format!("- **Language server:** `{}`", s.command);
            if let Some(pkg) = s.npx_package {
                body += &format!(" (fetched from the `{pkg}` package when it isn't installed)");
            }
            if let Some(hint) = s.install_hint {
                body += &format!(". {}", hint.trim_end_matches('.'));
            }
            body += ".\n";
        }
        if !c.debug_adapters.is_empty() {
            body += "- **Debugging:** yes.\n";
        }
        if !c.config_types.is_empty() {
            let names = c
                .config_types
                .iter()
                .map(|t| format!("**{}**", t.name))
                .collect::<Vec<_>>()
                .join(", ");
            body += &format!(
                "- **Run configurations:** {names} (see [run configuration types](doc:reference-run-types)).\n"
            );
        }
        if !c.runnables.is_empty() {
            body += "- **Run markers:** ▶ in the gutter beside what can run.\n";
        }
        if !c.hierarchy.is_empty() {
            body += "- **Implementation markers:** what implements and overrides what, in the \
                     gutter (see [implementation markers](doc:navigation#implementation-markers-in-the-gutter)).\n";
        }
        if !c.previews.is_empty() {
            body += "- **Preview:** beside the editor (see [previews](doc:file-previews)).\n";
        }
        if !c.tables.is_empty() {
            body += "- **Table view:** its files edit as a table too.\n";
        }
        if !c.diagrams.is_empty() {
            body += "- **Diagrams:** its code blocks in documents draw as pictures.\n";
        }
        if !c.project_templates.is_empty() {
            let names = c
                .project_templates
                .iter()
                .map(|t| format!("**{}**", t.name))
                .collect::<Vec<_>>()
                .join(", ");
            body += &format!("- **New Project templates:** {names}.\n");
        }
        if let Some(line) = c.comments.first().and_then(|cm| cm.line) {
            body += &format!("- **Line comment:** `{line}`.\n");
        }
    }
    DocPage::new(
        "reference-languages",
        "Reference",
        202,
        "Languages",
        "Every language: its files, its language server, debugging, run configurations and previews.",
        body,
    )
}

/// Every run configuration type: what it runs and its fields.
pub fn run_types(types: &[ConfigType]) -> DocPage {
    let mut body = String::from(
        "The kinds of [run configuration](doc:run-configurations) there are. Languages bring \
         their own; **Program** runs any program.\n",
    );
    for t in types {
        body += &format!("\n## {}\n\n", t.name);
        body += &format!(
            "Id `{}` (its `type` in `.oxide/run.toml`).{}{}\n\n",
            t.id,
            if t.debug.is_some() {
                " Can run under the debugger."
            } else {
                ""
            },
            if t.tests.is_some() {
                " Shows test results in the test runner."
            } else {
                ""
            },
        );
        if !t.fields.is_empty() {
            body += "| Field | Key | Default | About |\n|---|---|---|---|\n";
            for f in &t.fields {
                body += &format!(
                    "| {} | `{}` | {} | {} |\n",
                    cell(f.title),
                    f.key,
                    if f.default.is_empty() {
                        "—".to_string()
                    } else {
                        format!("`{}`", f.default)
                    },
                    cell(if f.help.is_empty() {
                        f.placeholder
                    } else {
                        f.help
                    }),
                );
            }
        }
    }
    DocPage::new(
        "reference-run-types",
        "Reference",
        203,
        "Run configuration types",
        "Every kind of run configuration: what it runs and the fields it has.",
        body,
    )
}

/// The MCP tools' groups, in the page's order: each one's heading, what
/// it's for (prose), and its tools, in the order they're listed.
pub(crate) const MCP_GROUPS: &[(&str, &str, &[&str])] = &[
    (
        "Code intelligence",
        "What the editor knows about the code, from the file's language server: the problems it shows, a symbol's documentation and declaration, declarations by name, a function's callers and callees. A file no editor has open is opened out of sight so its server analyzes it, so these work on any file in the project. An agent checks its work with `get_file_problems` (or `lint_files` for several files) after changing code, instead of guessing whether it compiles. `rename_refactoring`, `reformat_file` and `optimize_imports` change code as the IDE's own commands do, and save the files they change.",
        &[
            "get_file_problems",
            "lint_files",
            "get_symbol_info",
            "search_symbol",
            "analyze_calls",
            "rename_refactoring",
            "reformat_file",
            "optimize_imports",
        ],
    ),
    (
        "Building and running",
        "The project as its build tool sees it, and running things in it. `build_project` builds as **Build ▸ Build Project** does and answers with the compiler's errors and warnings; `execute_run_configuration` runs one of the project's [run configurations](doc:run-configurations) (or a file's run point, its gutter's ▶) in the Run window; `execute_terminal_command` runs a shell command in a [Terminal](doc:terminal) tab. Each waits until what it started ends, or its time is up, and answers with the exit code and output. Running and building ask you first, unless brave mode is on, and wait for your trust in Safe Mode (see [Running things: brave mode](doc:mcp-server#running-things-brave-mode)).",
        &[
            "build_project",
            "get_project_modules",
            "get_project_dependencies",
            "get_run_configurations",
            "execute_run_configuration",
            "execute_terminal_command",
        ],
    ),
    (
        "Files and the editor",
        "Reading and changing the project's files as the editor has them: text you haven't saved is what these read, and changes go through your open editors, so you see them as they're made and can undo them. [Local History](doc:local-history) keeps what each file was. Paths are absolute or relative to the project; the tools read only the project's files (and files you have open), and write only inside the project. `get_all_open_file_paths` and `open_file_in_editor` show and change what you're looking at.",
        &[
            "read_file",
            "create_new_file",
            "replace_text_in_file",
            "apply_patch",
            "list_directory_tree",
            "get_all_open_file_paths",
            "open_file_in_editor",
        ],
    ),
    (
        "Search",
        "The project's files searched through Find in Files' index, including text you haven't saved: by text, by regular expression, and files by name.",
        &["search_text", "search_regex", "search_file"],
    ),
    (
        "Version control",
        "What the Commit window, the log, the branches and the version control menu do, in whichever system the project is in, and publishing work from it. `get_repositories` tells an agent which system that is and which of these tools work in it; one that doesn't says so. The tools that only read, and `vcs_fetch`, don't ask you. Those that change something ask first (**Change the Repository on the Agent's Behalf?**, showing the files, commits and branches it's about) unless brave mode is on; if the repository changes while you're being asked, so that it would no longer do what was shown, nothing is done. `push_branch` and `create_pull_request` publish, so they ask you first (**Publish on the Agent's Behalf?**, showing the branch, where it goes, the commits and the pull request's text) unless brave mode is on. `create_pull_request` and `list_pull_requests` use the GitHub account you've logged in to OxIDE with (**Git ▸ Manage GitHub Accounts…**). A usual round: commit on a branch of its own, `create_pull_request` with a title that says what the change gives (it pushes the branch first), then `push_branch` for each follow-up commit; `list_pull_requests` with the branch's name finds its pull request again.",
        &[
            "get_repositories",
            "git_status",
            "vcs_log",
            "vcs_show_commit",
            "vcs_diff",
            "vcs_file_at_revision",
            "vcs_annotate",
            "vcs_branches",
            "vcs_conflicts",
            "vcs_locks",
            "vcs_operations",
            "vcs_stashes",
            "vcs_worktrees",
            "vcs_fetch",
            "vcs_commit",
            "vcs_change",
            "vcs_stage",
            "vcs_rollback",
            "vcs_update",
            "vcs_checkout",
            "vcs_branch",
            "vcs_merge",
            "vcs_rebase",
            "vcs_apply_commits",
            "vcs_rewrite_commits",
            "vcs_reset",
            "vcs_resolve_conflict",
            "vcs_operation",
            "vcs_lock",
            "vcs_undo",
            "vcs_tag",
            "vcs_stash",
            "vcs_worktree",
            "vcs_remote",
            "vcs_init",
            "push_branch",
            "create_pull_request",
            "list_pull_requests",
        ],
    ),
    (
        "Debugger",
        "The [debugger](doc:debugger), driven as you would drive it, with everything showing in the Debug window as it happens: breakpoints in the editor's gutter, a configuration debugged (asked first, as a run is), the stopped program's stack and variables, expressions evaluated in a frame, and stepping. Calls that let the program run wait until it stops again or ends.",
        &[
            "xdebug_list_breakpoints",
            "xdebug_add_breakpoint",
            "xdebug_remove_breakpoint",
            "xdebug_start_debug_session",
            "xdebug_get_state",
            "xdebug_evaluate",
            "xdebug_control",
        ],
    ),
    (
        "Preview",
        "The Preview tool window, which renders a source file's previews (the preview blocks a language's UI framework defines) live, on a device or the computer itself. After changing a view, an agent shows its preview to check that it builds and renders; you see it update as the agent works.",
        &[
            "preview_list",
            "preview_show",
            "preview_configure",
            "preview_refresh",
            "preview_status",
        ],
    ),
    (
        "Documentation",
        "This documentation, with your own shortcuts in it, so an agent answers questions about OxIDE from what it says rather than from memory (see [Ask your agent about OxIDE](doc:agents-and-docs)). They work even when OxIDE isn't running: `oxide mcp` serves them on its own then.",
        &["docs_search", "docs_read", "docs_list"],
    ),
    (
        "Showing you pictures",
        "Pictures and videos shown in the chat, on the agent's side, and on your phone: a screenshot or recording of what an agent changed, say (see [Coding agents](doc:coding-agents)). Only agents in one of OxIDE's chats have it: other clients have no chat to show them in.",
        &["show_media"],
    ),
    (
        "Router mode",
        "With **Router mode: list only the most used tools** on (**Settings ▸ Tools ▸ MCP Server**), clients are offered only the tools agents reach for most, and these two, which find the others and call them. Every tool's description takes room in a client's context; router mode saves it. Tools you've turned off stay out of `find_tools` too.",
        &["find_tools", "call_tool"],
    ),
];

/// Every MCP tool (D-1147): how to call them, then each group's tools
/// with what each does, its parameters, and whether it only reads, asks
/// first, or waits for trust in Safe Mode. `tools` are the tools'
/// descriptions as `tools/list` gives them.
pub fn mcp_tools(tools: &[serde_json::Value]) -> DocPage {
    let mut body = String::from(
        "Every tool OxIDE's [MCP server](doc:mcp-server) offers coding agents, inside OxIDE and to MCP clients outside it: what each does, what it answers, and its parameters. Agents read the same descriptions from the server; this page is made from them, so it lists what this OxIDE has.\n\
         \n\
         ## Calling the tools\n\
         \n\
         Clients call a tool with MCP's `tools/call`, giving its name and its arguments as a JSON object:\n\
         \n\
         ```json\n\
         {\"jsonrpc\": \"2.0\", \"id\": 1, \"method\": \"tools/call\",\n \"params\": {\"name\": \"search_text\", \"arguments\": {\"q\": \"TODO\"}}}\n\
         ```\n\
         \n\
         - **Answers** are text (often JSON in the text), marked as an error when the call failed, with what went wrong: a file that isn't in the project, a symbol that wasn't found, a run you didn't allow.\n\
         - **Paths** are absolute, or relative to the project's folder. **Lines and columns** count from 1, and columns are characters.\n\
         - **Clients outside OxIDE** can pass `projectPath` to any tool, naming the open project it's for; it's needed only when the client doesn't run in an open project's folder and several projects are open.\n\
         - **Long calls** (a build, a run, a language server still starting) answer when they're done or their time is up. Most take a `timeout` in milliseconds.\n\
         - **Asking first:** tools marked *asks you first* show what they would do and wait for you to allow it, unless brave mode is on; tools marked *waits for trust in Safe Mode* wait until you trust a project opened in [Safe Mode](doc:project-security#safe-mode). See [Running things: brave mode](doc:mcp-server#running-things-brave-mode).\n\
         - **Turned off** tools (**Settings ▸ Tools ▸ MCP Server**) aren't offered, and calling one is refused. In **router mode** clients see only the most used tools, plus `find_tools` and `call_tool` (below) to reach the rest.\n",
    );
    let name = |t: &serde_json::Value| t["name"].as_str().unwrap_or("").to_string();
    let mut groups: Vec<(&str, &str, Vec<&serde_json::Value>)> = MCP_GROUPS
        .iter()
        .map(|(h, about, names)| {
            let mut ts: Vec<&serde_json::Value> = tools
                .iter()
                .filter(|t| names.contains(&name(t).as_str()))
                .collect();
            ts.sort_by_key(|t| names.iter().position(|n| *n == name(t)));
            (*h, *about, ts)
        })
        .collect();
    let placed: Vec<String> = groups
        .iter()
        .flat_map(|g| g.2.iter().map(|t| name(t)))
        .collect();
    let rest: Vec<&serde_json::Value> = tools
        .iter()
        .filter(|t| !placed.contains(&name(t)))
        .collect();
    if !rest.is_empty() {
        groups.push(("Other tools", "", rest));
    }
    for (heading, about, ts) in groups {
        if ts.is_empty() {
            continue;
        }
        body += &format!("\n## {heading}\n\n");
        if !about.is_empty() {
            body += &format!("{about}\n");
        }
        for t in ts {
            body += &mcp_tool(t);
        }
    }
    DocPage::new(
        "reference-mcp-tools",
        "Reference",
        204,
        "MCP tools",
        "Every tool the MCP server offers coding agents: what it does, what it answers, its parameters, and whether it asks you first.",
        body,
    )
}

/// One tool's section.
fn mcp_tool(t: &serde_json::Value) -> String {
    let name = t["name"].as_str().unwrap_or("");
    let mut s = format!("\n### {name}\n\n");
    s += t["description"].as_str().unwrap_or("").trim();
    s += "\n\n";
    let mut marks = Vec::new();
    if t["annotations"]["readOnlyHint"].as_bool() == Some(true) {
        marks.push("only reads");
    }
    if crate::ide_tools::ASKS_FIRST.contains(&name) {
        marks.push("asks you first (unless brave mode is on)");
    }
    if crate::safe_mode::held_tool(name) {
        marks.push("waits for trust in Safe Mode");
    }
    if !marks.is_empty() {
        let mut m = marks.join("; ");
        if let Some(first) = m.get(..1) {
            m = first.to_uppercase() + &m[1..];
        }
        s += &format!("*{m}.*\n\n");
    }
    let schema = &t["inputSchema"];
    let required: Vec<&str> = schema["required"]
        .as_array()
        .map(|r| r.iter().filter_map(|v| v.as_str()).collect())
        .unwrap_or_default();
    let Some(props) = schema["properties"].as_object().filter(|p| !p.is_empty()) else {
        s += "No parameters.\n";
        return s;
    };
    // Required ones first, then the rest, each in the schema's order.
    let mut keys: Vec<&String> = props.keys().collect();
    keys.sort_by_key(|k| !required.contains(&k.as_str()));
    s += "| Parameter | Type | Required | About |\n|---|---|---|---|\n";
    for k in keys {
        let p = &props[k];
        let mut about = p["description"].as_str().unwrap_or("").trim().to_string();
        if let Some(values) = p["enum"].as_array() {
            let values: Vec<String> = values
                .iter()
                .map(|v| format!("`{}`", v.as_str().map_or(v.to_string(), str::to_string)))
                .collect();
            if !about.is_empty() && !about.ends_with('.') {
                about.push('.');
            }
            if !about.is_empty() {
                about.push(' ');
            }
            about += &format!("One of {}.", values.join(", "));
        }
        s += &format!(
            "| `{k}` | {} | {} | {} |\n",
            schema_type(p),
            if required.contains(&k.as_str()) {
                "Yes"
            } else {
                "No"
            },
            cell(if about.is_empty() { "—" } else { &about }),
        );
    }
    s
}

/// A parameter's type as the page says it: "string", "array of strings",
/// "object".
fn schema_type(p: &serde_json::Value) -> String {
    // Several types: "string or integer".
    if let Some(tys) = p["type"].as_array() {
        let tys: Vec<&str> = tys.iter().filter_map(|t| t.as_str()).collect();
        return tys.join(" or ");
    }
    let ty = p["type"].as_str().unwrap_or("any");
    match ty {
        "array" => match p["items"]["type"].as_str() {
            Some(item) => format!("array of {item}s"),
            None => "array".into(),
        },
        _ => ty.to_string(),
    }
}

/// Text for a table's cell: no `|` or line breaks.
fn cell(s: &str) -> String {
    s.replace('|', "\\|").replace('\n', " ")
}
