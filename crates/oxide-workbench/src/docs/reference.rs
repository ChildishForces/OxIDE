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
        "Every language OxIDE knows. A language is always on: it colours and folds its files, \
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

/// Text for a table's cell: no `|` or line breaks.
fn cell(s: &str) -> String {
    s.replace('|', "\\|").replace('\n', " ")
}
