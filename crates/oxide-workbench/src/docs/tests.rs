use super::*;

fn table() -> ActionTable {
    let mut t = ActionTable::default();
    t.actions.insert(
        "ide.gotoClass".into(),
        ("Go to Class…".into(), vec!["⌘O".into()]),
    );
    t.actions
        .insert("ide.pause".into(), ("Pause Program".into(), Vec::new()));
    t
}

fn cx(t: &ActionTable) -> Context<'_> {
    Context {
        actions: t,
        exe: "/Apps/OxIDE.app/Contents/MacOS/oxide".into(),
    }
}

const PAGE: &str = "---
id: nav
title: Navigation
group: Navigation
order: 31
summary: Moving around the code.
---
Get anywhere fast.

## Go to class

Press {{action:ide.gotoClass}} and type a name. The keys: {{keys:ide.gotoClass}}.

```text
## not a heading
```

## Pausing

{{action:ide.pause}} stops the program ({{keys:ide.pause}}). {{action:ide.nope}}.
";

#[test]
fn a_page_reads_its_front_matter() {
    let p = DocPage::parse(PAGE).unwrap();
    assert_eq!(
        (p.id.as_str(), p.title.as_str(), p.group.as_str(), p.order),
        ("nav", "Navigation", "Navigation", 31)
    );
    assert_eq!(p.summary, "Moving around the code.");
    assert!(p.body.starts_with("Get anywhere fast."));
    assert!(DocPage::parse("no front matter").is_err());
    assert!(DocPage::parse("---\nid: x\n---\nbody").is_err(), "no title");
    // An icon: a file's name, whose icon the sidebar shows (D-469).
    assert_eq!(p.icon, None);
    let own =
        DocPage::parse("---\nid: x\ntitle: X\ngroup: Languages\norder: 1\nicon: main.x\n---\nbody")
            .unwrap();
    assert_eq!(own.icon.as_deref(), Some("main.x"));
}

#[test]
fn placeholders_take_the_keys_in_effect() {
    let t = table();
    let mut unknown = Vec::new();
    let out = resolve(PAGE, &cx(&t), &mut unknown);
    assert!(out.contains("Press **Go to Class…** (`⌘O`) and type"));
    assert!(out.contains("The keys: `⌘O`."));
    assert!(out.contains("**Pause Program** stops the program (no shortcut)."));
    assert!(out.contains("`ide.nope`."), "an unknown id stays as code");
    assert_eq!(unknown, ["action:ide.nope"]);
    let mut none = Vec::new();
    assert_eq!(
        resolve("run {{oxide}} mcp", &cx(&t), &mut none),
        "run /Apps/OxIDE.app/Contents/MacOS/oxide mcp"
    );
}

#[test]
fn sections_are_cut_at_headings_outside_code() {
    let p = DocPage::parse(PAGE).unwrap();
    let s = sections_of(&p);
    let heads: Vec<&str> = s.iter().map(|s| s.heading.as_str()).collect();
    assert_eq!(heads, ["Navigation", "Go to class", "Pausing"]);
    assert_eq!(s[1].anchor, "go-to-class");
    assert!(s[1].text.contains("## not a heading"));
    assert_eq!(slug("  Multiple carets & more!"), "multiple-carets-more");
}

fn set() -> Docs {
    let t = table();
    let pages = vec![
        DocPage::parse(PAGE).unwrap(),
        DocPage::new(
            "git",
            "Version control",
            50,
            "Git",
            "Commits and branches.",
            "Intro.\n\n## Branches\n\nSwitch branches from the branch widget. Compare two branches with Compare.\n\n## Commit\n\nCommit your changes.",
        ),
        DocPage::new("welcome", "Start", 1, "Welcome", "Start here.", "Hello."),
    ];
    Docs::build(pages, &cx(&t))
}

/// Contextual help (S21): the best section's id for what's asked about,
/// from the platform's own pages.
#[test]
fn contextual_help_finds_its_section() {
    let t = table();
    let d = Docs::build(platform_pages(), &cx(&t));
    assert_eq!(
        d.best("Appearance & Behavior System Settings HTTP Proxy")
            .as_deref(),
        Some("settings#the-http-proxy")
    );
    assert!(d.find("terminal").is_some(), "a tool window's own page");
    assert!(d.find("problems").is_some());
    assert_eq!(d.best(""), None);
}

#[test]
fn pages_are_ordered_by_group() {
    let d = set();
    let ids: Vec<&str> = d.pages.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(ids, ["welcome", "nav", "git"]);
    let groups: Vec<&str> = d.groups().iter().map(|g| g.0).collect();
    assert_eq!(groups, ["Start", "Navigation", "Version control"]);
    assert_eq!(
        d.unknown,
        [("nav".to_string(), "action:ide.nope".to_string())]
    );
}

#[test]
fn a_later_page_replaces_one_with_its_id() {
    let t = table();
    let d = Docs::build(
        vec![
            DocPage::new("a", "Start", 1, "Old", "", ""),
            DocPage::new("a", "Start", 1, "New", "", ""),
        ],
        &cx(&t),
    );
    assert_eq!(d.pages.len(), 1);
    assert_eq!(d.pages[0].title, "New");
}

#[test]
fn search_finds_sections_with_every_word() {
    let d = set();
    let hits = d.search("compare branches", 5);
    assert_eq!(hits.len(), 1);
    let h = &hits[0];
    assert_eq!(d.pages[h.page].id, "git");
    assert_eq!(
        d.sections(h.page).nth(h.section).unwrap().heading,
        "Branches"
    );
    assert!(h.snippet.contains("Compare two branches"), "{}", h.snippet);
    // A word's start and plural find it too; a word nowhere finds nothing.
    assert!(!d.search("branch", 5).is_empty());
    assert!(!d.search("commits", 5).is_empty());
    assert!(d.search("branches zebra", 5).is_empty());
    assert!(d.search("the", 5).is_empty(), "only stop words");
    // A heading beats a mention.
    let hits = d.search("commit", 5);
    assert_eq!(
        d.sections(hits[0].page)
            .nth(hits[0].section)
            .unwrap()
            .heading,
        "Commit"
    );
    assert_eq!(d.matching_pages("go to class"), [1]);
}

#[test]
fn agents_read_pages_sections_and_lists() {
    let d = set();
    let page = d.read_markdown("git", None).unwrap();
    assert!(page.starts_with("# Git\n"));
    assert!(page.contains("Commits and branches."));
    let s = d.read_markdown("git#branches", None).unwrap();
    assert!(s.starts_with("# Git ▸ Branches"));
    assert!(!s.contains("Commit your changes"));
    assert_eq!(
        d.read_markdown("doc:git", Some("Commit")).unwrap(),
        "# Git ▸ Commit\n\nCommit your changes.\n"
    );
    let e = d.read_markdown("git", Some("nope")).unwrap_err();
    assert!(e.contains("`branches`"), "{e}");
    assert!(d.read_markdown("nope", None).is_err());
    let list = d.index_markdown();
    assert!(list.contains("## Version control"));
    assert!(list.contains("- `git`: **Git**. Commits and branches."));
    let found = d.search_markdown("compare branches", 8);
    assert!(found.contains("(`git#branches`)"), "{found}");
    assert!(d.search_markdown("zebra", 8).starts_with("Nothing"));
}

#[test]
fn the_export_reads_back() {
    let d = set();
    let dir = std::env::temp_dir().join(format!("oxide-docs-{}", std::process::id()));
    let path = dir.join("docs.json");
    export(&d.to_json(), &path).unwrap();
    let back = import(&path).unwrap();
    assert_eq!(back.pages, d.pages);
    assert_eq!(back.search("compare branches", 5).len(), 1);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Every platform page parses, has a group the sidebar knows, a unique
/// id, and links only to pages there are (that none names a language or
/// tool is `tests/profile_boundary.rs`'s).
#[test]
fn the_platform_pages_hold_together() {
    let pages = platform_pages();
    let mut ids: Vec<&str> = pages.iter().map(|p| p.id.as_str()).collect();
    ids.sort();
    let n = ids.len();
    ids.dedup();
    assert_eq!(ids.len(), n, "page ids are unique");
    // Pages others contribute or the references make.
    let elsewhere = [
        "reference-actions",
        "reference-settings",
        "reference-languages",
        "reference-run-types",
        "reference-mcp-tools",
        "plugins",
        "plugin-interface",
    ];
    for p in &pages {
        assert!(
            GROUPS.contains(&p.group.as_str()),
            "{}: group {}",
            p.id,
            p.group
        );
        assert!(!p.summary.is_empty(), "{}: a summary", p.id);
        let mut rest = p.body.as_str();
        while let Some(at) = rest.find("](doc:") {
            let tail = &rest[at + 6..];
            let end = tail.find(')').unwrap();
            let target = &tail[..end];
            let id = target.split('#').next().unwrap();
            assert!(
                ids.contains(&id) || elsewhere.contains(&id),
                "{}: a link to no page: {target}",
                p.id
            );
            rest = &tail[end..];
        }
    }
}

/// The settings reference (D-1047): its pages are headings in the Settings
/// window's tree, each part once, a page's own settings before the pages
/// inside it; a repeated name gets its own anchor; a page's place in the
/// tree is searched with it.
#[test]
fn the_settings_reference_is_a_tree() {
    use crate::settings::SettingDef;
    let defs = vec![
        SettingDef::bool("e.a", "Wrap", "Editor", false),
        SettingDef::bool("e.c.r", "Rust tabs", "Editor/Code Style/Rust", false),
        SettingDef::bool("e.c", "Hard wrap", "Editor/Code Style", false),
        SettingDef::bool("l.r", "Rust server", "Languages & Frameworks/Rust", false),
        SettingDef::bool("t", "Terminal", "Tools/Terminal", false),
    ];
    let page = reference::settings(&defs);
    let heads: Vec<&str> = page.body.lines().filter(|l| l.starts_with('#')).collect();
    assert_eq!(
        heads,
        [
            "## Editor",
            "### Code Style",
            "#### Rust",
            "## Languages & Frameworks",
            "### Rust",
            "## Tools",
            "### Terminal",
        ]
    );
    // Editor's own setting under its heading, before Code Style.
    let at = |s: &str| page.body.find(s).unwrap();
    assert!(at("## Editor") < at("`e.a`") && at("`e.a`") < at("### Code Style"));
    assert!(at("### Code Style") < at("`e.c`") && at("`e.c`") < at("#### Rust"));
    assert!(
        !page.body.contains('▸'),
        "no page's whole path in a heading"
    );
    // An empty choice is written as settings.toml has it.
    let empty = reference::settings(&[SettingDef::choice(
        "x.indent",
        "Indent with",
        "Editor/Code Style/X",
        &[("", "As in Code Style"), ("tabs", "Tabs")],
        "",
    )]);
    assert!(
        empty
            .body
            .contains("One of `\"\"` (As in Code Style), `tabs` (Tabs)."),
        "{}",
        empty.body
    );

    let t = table();
    let d = Docs::build(vec![page], &cx(&t));
    let i = d.find("reference-settings").unwrap();
    let anchors: Vec<(&str, &str, Vec<String>)> = d
        .sections(i)
        .map(|s| (s.heading.as_str(), s.anchor.as_str(), s.parents.clone()))
        .collect();
    assert!(
        anchors.contains(&("Rust", "rust", vec!["Editor".into(), "Code Style".into()])),
        "{anchors:?}"
    );
    assert!(
        anchors.contains(&("Rust", "rust-1", vec!["Languages & Frameworks".into()])),
        "{anchors:?}"
    );
    // Tools has only a page inside: kept, as the tree's node.
    assert!(anchors.iter().any(|a| a.0 == "Tools"), "{anchors:?}");
    // Settings' Help for a page finds its heading by the path's words.
    assert_eq!(
        d.best("Languages & Frameworks Rust").as_deref(),
        Some("reference-settings#rust-1")
    );
    assert_eq!(
        d.best("Editor Code Style Rust").as_deref(),
        Some("reference-settings#rust")
    );
}

#[test]
fn repeated_anchors_count_up() {
    let mut a = Anchors::default();
    assert_eq!(
        [
            a.next("rust"),
            a.next("json"),
            a.next("rust"),
            a.next("rust")
        ],
        ["rust", "json", "rust-1", "rust-2"]
    );
}

/// The MCP tools' reference (D-1147): every tool the server offers is in
/// a group (none falls to "Other tools"), every name a group lists is a
/// tool, every tool that asks first is one, and a tool's section has its
/// description, its marks and its parameters, required ones first.
#[test]
fn the_mcp_tools_reference_lists_every_tool() {
    let tools = crate::agent_tools::every_tool();
    let names: Vec<&str> = tools.iter().filter_map(|t| t["name"].as_str()).collect();
    let grouped: Vec<&str> = reference::MCP_GROUPS
        .iter()
        .flat_map(|g| g.2.iter().copied())
        .collect();
    for n in &names {
        assert!(grouped.contains(n), "{n} is in no group of the reference");
    }
    for n in &grouped {
        assert!(
            names.contains(n),
            "the reference groups {n}, which isn't a tool"
        );
    }
    for n in crate::ide_tools::ASKS_FIRST {
        assert!(names.contains(n), "{n} asks first but isn't a tool");
    }
    // Every parameter says what it is (agents read these too).
    for t in &tools {
        for (k, p) in t["inputSchema"]["properties"]
            .as_object()
            .into_iter()
            .flatten()
        {
            assert!(
                p["description"]
                    .as_str()
                    .is_some_and(|d| !d.trim().is_empty()),
                "{}'s {k} has no description",
                t["name"]
            );
        }
    }
    let page = reference::mcp_tools(&tools);
    assert!(!page.body.contains("## Other tools"));
    for n in &names {
        assert!(
            page.body.contains(&format!("\n### {n}\n")),
            "{n} has a section"
        );
    }
    let section = |n: &str| {
        let from = page.body.find(&format!("\n### {n}\n")).unwrap() + 1;
        let rest = &page.body[from..];
        let end = rest[4..].find("\n##").map_or(rest.len(), |e| e + 4);
        rest[..end].to_string()
    };
    let pr = section("create_pull_request");
    assert!(
        pr.contains("*Asks you first (unless brave mode is on); waits for trust in Safe Mode.*"),
        "{pr}"
    );
    assert!(pr.contains("| `title` | string | Yes |"), "{pr}");
    assert!(
        pr.find("`title`").unwrap() < pr.find("`base`").unwrap(),
        "required first: {pr}"
    );
    let list = section("list_pull_requests");
    assert!(list.contains("*Only reads.*"), "{list}");
    assert!(list.contains("One of `open`, `closed`, `all`."), "{list}");
    let lint = section("lint_files");
    assert!(
        lint.contains("| `filePaths` | array of strings | Yes |"),
        "{lint}"
    );
    assert!(section("git_status").contains("No parameters."));
    assert!(section("preview_show").contains("| `preview` | string or integer | No |"));
    // Assembled with the rest: found by search, and its links resolve.
    let docs = assemble(Vec::new(), &table(), &[]);
    assert!(docs.find("reference-mcp-tools").is_some());
    let read = docs
        .read_markdown("reference-mcp-tools", Some("create_pull_request"))
        .unwrap();
    assert!(read.contains("GitHub"), "{read}");
    assert!(
        docs.search_markdown("push branch", 5)
            .contains("reference-mcp-tools")
    );
    // Every link on it leads somewhere (with the platform's pages there).
    let docs = assemble(platform_pages(), &table(), &[]);
    let mut rest = page.body.as_str();
    while let Some(at) = rest.find("](doc:") {
        let tail = &rest[at + 6..];
        let end = tail.find(')').unwrap();
        let (id, section) = match tail[..end].split_once('#') {
            Some((id, s)) => (id, Some(s)),
            None => (&tail[..end], None),
        };
        assert!(
            docs.read_markdown(id, section).is_ok(),
            "doc:{} doesn't resolve",
            &tail[..end]
        );
        rest = &tail[end..];
    }
}
