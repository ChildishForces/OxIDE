use std::path::PathBuf;
use std::sync::Arc;

use oxide_syntax::{Languages, Rope, SyntaxDoc};

use super::*;

/// Run a plugin inspection's local pass on `text`, every inspection on.
fn inspect_with(
    c: &oxide_workbench::inspections::InspectionContribution,
    text: &str,
) -> Vec<oxide_workbench::inspections::Found> {
    inspect_in(c, "/p/a.rs", text)
}

/// `inspect_with` for a file at `path`.
fn inspect_in(
    c: &oxide_workbench::inspections::InspectionContribution,
    path: &str,
    text: &str,
) -> Vec<oxide_workbench::inspections::Found> {
    let (_, pass) = c.local.as_ref().expect("a local pass");
    pass(&oxide_workbench::inspections::LocalRequest {
        path: std::path::Path::new(path),
        text,
        root: std::path::Path::new("/p"),
        enabled: &|_| true,
        wake: Arc::new(|| {}),
        failed: &|_, _| {},
    })
}

/// An action event for an editor on `path` with `text` and one caret
/// selecting `sel`.
fn editor_event(
    path: &str,
    text: &str,
    sel: std::ops::Range<usize>,
) -> oxide_workbench::extensions::ActionEvent {
    use oxide_workbench::extensions::*;
    ActionEvent {
        place: ActionPlace::MainMenu,
        root: "/p".into(),
        file: Some(GivenFile {
            path: path.into(),
            text: Some(text.into()),
        }),
        language: String::new(),
        carets: vec![Caret {
            offset: sel.end,
            selection: sel,
        }],
        selected: Vec::new(),
    }
}

/// The example plugins in the repository (`plugins/`).
fn repo_plugins() -> PathBuf {
    // Tests run in the crate's folder.
    PathBuf::from("../../plugins")
}

fn zig() -> PluginLanguage {
    let plugins = discover(&[repo_plugins()], &State::default());
    let zig = plugins
        .iter()
        .find(|p| p.id() == "zig")
        .expect("the Zig example plugin");
    assert!(zig.manifest.is_ok(), "{:?}", zig.manifest);
    languages(&plugins)
        .into_iter()
        .find(|l| l.def.id == "zig")
        .expect("its language")
}

const SAMPLE: &str = r#"const std = @import("std");

/// Adds two numbers.
pub fn add(a: i32, b: i32) i32 {
    return a + b;
}

test "adds" {
    try std.testing.expect(add(2, 2) == 4);
}
"#;

/// The Zig pack: its grammar (WASM) loads with its Neovim-style queries,
/// and highlighting, symbols and comments come out as a built-in
/// language's would.
#[test]
fn a_language_pack_highlights_and_has_symbols() {
    let lang = zig();
    assert_eq!(lang.id(), "zig");
    let c = lang.contributions();
    assert_eq!(c.grammars[0].extensions, ["zig", "zon"]);
    assert_eq!(c.comments[0].line, Some("//"));
    assert_eq!(c.file_icons.len(), 1, "its icon loads");
    // Its server asks first, by the plugin's id and version.
    let server = &c.language_servers[0];
    assert_eq!(server.command, "zls");
    let consent = server.consent.as_ref().expect("a plugin's server asks");
    assert_eq!(consent.key, "zig@0.1.0");
    assert_eq!(consent.who, "The Zig plugin");
    let grammar = Arc::new((c.grammars[0].make)().expect("the grammar and queries load"));
    let rope = Rope::from_str(SAMPLE);
    let doc = SyntaxDoc::new(grammar.clone(), &Languages::none(), &rope);
    assert!(!doc.tree().unwrap().root_node().has_error());
    let names = grammar.capture_names();
    let lines = doc.highlight_lines(&rope, 0..rope.len_lines());
    let capture_at = |row: usize, text: &str| {
        let line = rope.line(row).to_string();
        let col = line.find(text).unwrap();
        lines[row]
            .iter()
            .find(|s| s.bytes.contains(&col))
            .map(|s| names[s.capture as usize])
    };
    assert_eq!(capture_at(3, "pub"), Some("keyword.modifier"));
    assert_eq!(capture_at(3, "add"), Some("function"));
    assert_eq!(capture_at(0, "@import"), Some("keyword.import"));
    assert!(capture_at(2, "Adds").is_some_and(|c| c.starts_with("comment")));
    // Neovim's precedence: the later, more specific pattern won.
    assert_eq!(capture_at(3, "i32"), Some("type.builtin"));
    let symbols = doc.symbol_children(&rope, None);
    let labels: Vec<&str> = symbols.iter().map(|s| s.label.as_str()).collect();
    assert!(labels.contains(&"add()"), "{labels:?}");
}

#[test]
fn disabled_plugins_contribute_nothing() {
    let mut state = State::default();
    state.disabled.insert("zig".into());
    let plugins = discover(&[repo_plugins()], &state);
    assert!(!plugins.iter().find(|p| p.id() == "zig").unwrap().enabled);
    assert!(languages(&plugins).iter().all(|l| l.def.id != "zig"));
}

/// A broken manifest is listed with its error, not dropped.
#[test]
fn a_broken_plugin_is_listed() {
    let dir = std::env::temp_dir().join(format!("oxide-plugins-broken-{}", line!()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("bad")).unwrap();
    std::fs::write(dir.join("bad/plugin.toml"), "id = \"bad\"\n").unwrap();
    let plugins = discover(std::slice::from_ref(&dir), &State::default());
    assert_eq!(plugins.len(), 1);
    assert_eq!(plugins[0].id(), "bad");
    assert!(plugins[0].manifest.is_err());
    let _ = std::fs::remove_dir_all(&dir);
}

fn text_tools() -> oxide_workbench::extensions::Extensions {
    let plugins = discover(&[repo_plugins()], &State::default());
    let p = plugins.iter().find(|p| p.id() == "text-tools").unwrap();
    assert!(p.manifest.is_ok(), "{:?}", p.manifest);
    let only: Vec<Plugin> = vec![p.clone()];
    // Not the real data folder's cache.
    extensions_cached_in(&only, None)
}

/// The Text Tools component: its inspection finds TODOs (byte ranges in
/// the text), its actions edit, and a runaway call is stopped by the
/// deadline without taking the plugin down.
#[test]
fn a_component_inspects_and_acts() {
    use oxide_workbench::extensions::*;
    let ext = text_tools();
    assert_eq!(ext.inspections.len(), 1);
    assert_eq!(ext.actions.len(), 4);
    assert_eq!(
        ext.actions[0].action.as_str(),
        "plugin.text-tools.sort-lines"
    );
    assert_eq!(ext.actions[0].menu, MenuPlace::Edit);

    let text = "fn main() {\n    // TODO: tidy up\n    let x = 1; # not a comment TODO\n}\n";
    let t = std::time::Instant::now();
    // In the catalogue, under Plugins ▸ its plugin, at its level.
    let def = &ext.inspections[0].defs[0];
    assert_eq!(def.id, "plugin.text-tools.todo");
    assert_eq!(def.group, ["Plugins", "Text Tools"]);
    assert_eq!(def.level, oxide_workbench::inspections::Level::WeakWarning);
    let found = inspect_with(&ext.inspections[0], text);
    eprintln!(
        "first inspection (compiles or loads the component): {:?}",
        t.elapsed()
    );
    assert_eq!(found.len(), 2);
    assert_eq!(&text[found[0].range.clone()], "TODO: tidy up");
    assert_eq!(found[0].id, "plugin.text-tools.todo");
    // Its quick fixes (the world `inspector`, 1.3): a comment that is
    // its whole line is removed with it; one after code has no fix (where
    // it starts can't be told without the language), though it's found.
    let edits = |f: &oxide_workbench::inspections::Found| {
        assert_eq!(f.fixes.len(), 1);
        assert_eq!(f.fixes[0].title, "Remove the comment");
        match &f.fixes[0].action {
            oxide_workbench::inspections::FixAction::Edits(e) => e.clone(),
            _ => panic!("edits"),
        }
    };
    assert_eq!(edits(&found[0]), [(12..33, String::new())]);
    assert_eq!(&text[12..33], "    // TODO: tidy up\n");
    assert!(found[1].fixes.is_empty());
    let tricky = "i--; // TODO later\nlet s = \"http://x\"; // TODO later\nlet x = 1; /* TODO explain */ use_value(x);\n#include  // TODO later\n--count; // TODO later\n; x = 1 ; TODO\n";
    let found = inspect_with(&ext.inspections[0], tricky);
    assert_eq!(found.len(), 6);
    assert!(found.iter().all(|f| f.fixes.is_empty()));
    // A block comment alone on its line, closed there: removed; one that
    // goes on to the next line: kept.
    let blocks = "/* TODO a */\n/* TODO b\n */\n<!-- TODO c -->\n";
    let found = inspect_with(&ext.inspections[0], blocks);
    assert_eq!(found.len(), 3);
    assert_eq!(edits(&found[0]), [(0..13, String::new())]);
    assert!(found[1].fixes.is_empty());
    // Only the file type's own markers are comments: `<!--` isn't Rust's.
    assert!(found[2].fixes.is_empty());
    let html = "<!-- TODO c -->\n";
    let found = inspect_in(&ext.inspections[0], "/p/a.html", html);
    assert_eq!(edits(&found[0]), [(0..16, String::new())]);
    // Markdown's `#` is a heading, not a comment; Python's is one; a
    // type it doesn't know gets no fix.
    let heading = "# TODO: intro\n";
    let found = inspect_in(&ext.inspections[0], "/p/README.md", heading);
    assert_eq!(found.len(), 1);
    assert!(found[0].fixes.is_empty());
    let found = inspect_in(&ext.inspections[0], "/p/a.py", heading);
    assert_eq!(edits(&found[0]), [(0..14, String::new())]);
    let found = inspect_in(&ext.inspections[0], "/p/Makefile", heading);
    assert_eq!(edits(&found[0]), [(0..14, String::new())]);
    // GraphQL's comments are `#` too, `//` isn't one.
    let found = inspect_in(&ext.inspections[0], "/p/schema.graphql", heading);
    assert_eq!(edits(&found[0]), [(0..14, String::new())]);
    let found = inspect_in(&ext.inspections[0], "/p/q.gql", "// TODO x\n");
    assert!(found.is_empty() || found[0].fixes.is_empty());
    let found = inspect_in(&ext.inspections[0], "/p/notes.txt", "// TODO x\n");
    assert_eq!(found.len(), 1);
    assert!(found[0].fixes.is_empty());
    // Fix All, not Code Cleanup, unless the manifest says otherwise.
    assert!(def.batch);
    assert!(!def.cleanup);
    let t = std::time::Instant::now();
    inspect_with(&ext.inspections[0], text);
    eprintln!("a later inspection: {:?}", t.elapsed());

    let sort = &ext.actions[0];
    let out = (sort.run)(&editor_event("/p/list.txt", "c\nb\na\nz\n", 0..5)).unwrap();
    assert_eq!(
        out.edits,
        [("/p/list.txt".into(), vec![(0..6, "a\nb\nc\n".to_string())])]
    );
    let dedupe = &ext.actions[1];
    let out = (dedupe.run)(&editor_event("/p/list.txt", "a\nb\na\n", 0..0)).unwrap();
    assert_eq!(
        out.edits,
        [("/p/list.txt".into(), vec![(0..6, "a\nb\n".to_string())])]
    );
    assert_eq!(out.message.as_deref(), Some("Removed 1 duplicate line"));

    // A runaway call: interrupted at its deadline (2 s), then the plugin
    // works again with a fresh instance.
    let t = std::time::Instant::now();
    assert!(inspect_with(&ext.inspections[0], "__OXIDE_SPIN__").is_empty());
    let took = t.elapsed();
    // Interrupted rather than left spinning: generous, for a loaded CI
    // runner (9.3 s on one, instrumented for coverage, its cores shared).
    assert!(took < std::time::Duration::from_secs(30), "{took:?}");
    assert_eq!(inspect_with(&ext.inspections[0], "// TODO x").len(), 1);
    // Turned off in the profile: not run.
    let (_, pass) = ext.inspections[0].local.as_ref().unwrap();
    let off = pass(&oxide_workbench::inspections::LocalRequest {
        path: std::path::Path::new("/p/a.rs"),
        text: "// TODO x",
        root: std::path::Path::new("/p"),
        enabled: &|id| id != "plugin.text-tools.todo",
        wake: Arc::new(|| {}),
        failed: &|_, _| {},
    });
    assert!(off.is_empty());
}

/// A plugin's `[language.hierarchy]` (D-501): its query on the plugin's
/// WASM grammar becomes the language's hierarchy finder, loaded on first
/// use, with the strategies it names.
#[test]
fn a_language_pack_gives_hierarchy_markers() {
    let mut lang = zig();
    let dir = std::env::temp_dir().join(format!("oxide-hierarchy-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let query = dir.join("hierarchy.scm");
    std::fs::write(
        &query,
        "(variable_declaration (identifier) @name (struct_declaration)) @type\n\
         (struct_declaration (function_declaration name: (identifier) @name) @member.overridable)\n",
    )
    .unwrap();
    lang.def.hierarchy = Some(manifest::HierarchyDef {
        query: query.to_string_lossy().into_owned(),
        up: None,
        down: Some(manifest::HierarchyDown::References),
    });
    let c = lang.contributions();
    let h = &c.hierarchy[0];
    assert_eq!(h.extensions, vec!["zig", "zon"]);
    assert_eq!(h.down, oxide_workbench::language::DownStrategy::References);
    assert_eq!(h.up, oxide_workbench::language::UpStrategy::SupersByName);
    let found: Vec<(usize, String)> = (h.find)(
        "const Shape = struct {\n    fn area(self: Shape) f64 {\n        return 0;\n    }\n};\n",
    )
    .into_iter()
    .map(|i| (i.line, i.name))
    .collect();
    assert_eq!(found, vec![(0, "Shape".into()), (1, "area".into())]);
    std::fs::remove_dir_all(&dir).ok();
}

/// A plugin's `[language.intentions]` (D-513): its query on the plugin's
/// WASM grammar, written with its syntax, loaded on first use; Surround
/// With's templates and Unwrap from the same query.
#[test]
fn a_language_pack_gives_intentions() {
    let mut lang = zig();
    let dir = std::env::temp_dir().join(format!(
        "oxide-intentions-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let query = dir.join("intentions.scm");
    std::fs::write(
        &query,
        "(if_statement condition: (_) @if.condition body: (block_expression) @if.then \
           (else_clause alternative: (labeled_statement) @if.else)) @if\n\
         (binary_expression left: (_) @binary.left operator: _ @binary.operator right: (_) @binary.right) @binary\n\
         (if_statement body: (block_expression (block) @unwrap.body)) @unwrap\n",
    )
    .unwrap();
    lang.def.intentions = Some(manifest::IntentionsDef {
        query: query.to_string_lossy().into_owned(),
        and: Some(vec!["and".into()]),
        or: Some(vec!["or".into()]),
        surround: vec![manifest::SurroundDef {
            title: "if".into(),
            head: "if ($0) {".into(),
            tail: "}".into(),
        }],
        ..Default::default()
    });
    let c = lang.contributions();
    let i = &c.intentions[0];
    let text = "fn f(a: i32, b: i32) i32 {\n    if (a < b) {\n        return 1;\n    } else {\n        return 2;\n    }\n}\n";
    let at = text.find("if").unwrap();
    let found = (i.find)(text, at..at);
    let invert = found.iter().find(|x| x.id == "invert-if").expect("invert");
    assert_eq!(
        oxide_workbench::intentions_query::apply(text, &invert.edits),
        "fn f(a: i32, b: i32) i32 {\n    if (a >= b) {\n        return 2;\n    } else {\n        return 1;\n    }\n}\n"
    );
    let at = text.find("return 1").unwrap();
    let u = (i.unwrap.as_ref().unwrap())(text, at..at);
    assert_eq!(u[0].title, "Unwrap 'if...'");
    assert_eq!(i.surround[0].head, "if ($0) {");
    std::fs::remove_dir_all(&dir).ok();
}

/// The Rainbow Brackets component through the world `annotator` (1.1,
/// D-1797046249): its manifest reads, its colors are named for it, and
/// pairs get their depth's key; a component without the world is an error.
#[test]
fn an_annotator_colors_brackets_by_depth() {
    use oxide_workbench::extensions::*;
    let plugins = discover(&[repo_plugins()], &State::default());
    let p = plugins
        .iter()
        .find(|p| p.id() == "rainbow-brackets")
        .unwrap();
    assert!(p.manifest.is_ok(), "{:?}", p.manifest);
    let colors = colors(std::slice::from_ref(p));
    assert_eq!(colors.len(), 1);
    assert_eq!(colors[0].0, "rainbow-brackets");
    assert_eq!(colors[0].1.len(), 6);
    assert_eq!(colors[0].2.len(), 6);
    let ext = extensions_cached_in(std::slice::from_ref(p), None);
    assert_eq!(ext.annotators.len(), 1);
    let a = &ext.annotators[0];
    assert!(a.tokens.iter().any(|t| t == "{"));
    let text = "f(a[b]) { g() }";
    let tokens = text
        .char_indices()
        .filter(|(_, c)| "()[]{}".contains(*c))
        .map(|(i, c)| (i..i + 1, c.to_string()))
        .collect();
    let t = std::time::Instant::now();
    let found = (a.annotate)(&AnnotateInput {
        path: "/p/a.rs".into(),
        language: "rust".into(),
        text: text.into(),
        tokens,
    })
    .unwrap();
    eprintln!(
        "first annotation (compiles the component): {:?}",
        t.elapsed()
    );
    let got: Vec<(&str, &str)> = found
        .iter()
        .map(|a| (&text[a.bytes.clone()], a.style.as_str()))
        .collect();
    assert_eq!(
        got,
        [
            ("(", "rainbow-brackets.1"),
            ("[", "rainbow-brackets.2"),
            ("]", "rainbow-brackets.2"),
            (")", "rainbow-brackets.1"),
            ("{", "rainbow-brackets.1"),
            ("(", "rainbow-brackets.2"),
            (")", "rainbow-brackets.2"),
            ("}", "rainbow-brackets.1"),
        ]
    );
    // A component without the world: an error, not a crash.
    let tt = plugins.iter().find(|p| p.id() == "text-tools").unwrap();
    let code = host::Code::new("text-tools", tt.component.clone().unwrap(), None);
    let ctx = host::AnnotateContext {
        path: String::new(),
        language: String::new(),
        text: String::new(),
        tokens: Vec::new(),
    };
    assert!(code.annotate("x", &ctx).is_err());
    assert!(
        code.inspect("todo", std::path::Path::new("/p/a.rs"), "// TODO")
            .is_ok()
    );
}

/// Text Tools' actions through the world `actions` (1.4): places and
/// icons from the manifest, an update step deciding whether Trim Trailing
/// Whitespace is enabled and what it's called, edits to several files,
/// every caret, and the carets afterwards.
#[test]
fn actions_update_and_act_on_carets_and_files() {
    use oxide_workbench::extensions::*;
    let ext = text_tools();
    let by = |id: &str| {
        ext.actions
            .iter()
            .find(|a| a.action.as_str() == format!("plugin.text-tools.{id}"))
            .unwrap()
    };
    let (sort, trim, lorem) = (
        by("sort-lines"),
        by("trim-trailing-whitespace"),
        by("lorem-ipsum"),
    );
    assert_eq!(sort.places, [ActionPlace::EditorPopup]);
    assert!(sort.update.is_none());
    assert_eq!(
        trim.places,
        [
            ActionPlace::EditorPopup,
            ActionPlace::ProjectViewPopup,
            ActionPlace::MainToolbar
        ]
    );
    assert!(trim.icon.is_some());
    assert_eq!(trim.menu, MenuPlace::Tools);
    assert_eq!(lorem.places, [ActionPlace::Generate]);

    // Update: enabled only with whitespace to trim.
    let update = trim.update.as_ref().unwrap();
    let clean = editor_event("/p/a.txt", "a\nb\n", 0..0);
    assert!(!update(&clean).unwrap().enabled);
    let dirty = editor_event("/p/a.txt", "a  \nb\t\n", 0..0);
    assert!(update(&dirty).unwrap().enabled);
    let out = (trim.run)(&dirty).unwrap();
    assert_eq!(
        out.edits,
        [(
            "/p/a.txt".into(),
            vec![(1..3, String::new()), (5..6, String::new())]
        )]
    );
    assert_eq!(out.message.as_deref(), Some("Trimmed 2 lines"));

    // From the Project view: the selected text files, a folder left out,
    // the title saying how many.
    let mut project = clean.clone();
    project.place = ActionPlace::ProjectViewPopup;
    project.file = None;
    project.selected = vec![
        GivenFile {
            path: "/p/x.txt".into(),
            text: Some("x \n".into()),
        },
        GivenFile {
            path: "/p/y.txt".into(),
            text: Some("y\t\n".into()),
        },
        GivenFile {
            path: "/p/dir".into(),
            text: None,
        },
    ];
    let p = update(&project).unwrap();
    assert!(p.enabled && p.visible);
    assert_eq!(
        p.title.as_deref(),
        Some("Trim Trailing Whitespace in 2 Files")
    );
    let out = (trim.run)(&project).unwrap();
    assert_eq!(out.edits.len(), 2);
    assert_eq!(out.message.as_deref(), Some("Trimmed 2 lines in 2 files"));
    // Nothing to trim it's given: hidden.
    project.selected.clear();
    assert!(!update(&project).unwrap().visible);

    // Every caret: two carets in separate blocks, each sorted.
    let mut two = editor_event("/p/a.txt", "b\na\n\nd\nc\n", 0..3);
    two.carets.push(Caret {
        offset: 9,
        selection: 5..9,
    });
    let out = (sort.run)(&two).unwrap();
    assert_eq!(
        out.edits[0].1,
        [(0..4, "a\nb\n".to_string()), (5..9, "c\nd\n".to_string())]
    );

    // Generate's Lorem Ipsum at both carets, the carets after each.
    let mut carets = editor_event("/p/a.txt", "x\ny\n", 0..0);
    carets.carets.push(Caret {
        offset: 2,
        selection: 2..2,
    });
    let out = (lorem.run)(&carets).unwrap();
    assert_eq!(out.edits[0].1.len(), 2);
    let n = "Lorem ipsum dolor sit amet, consectetur adipiscing elit.".len();
    let after: Vec<usize> = out.carets.unwrap().iter().map(|c| c.offset).collect();
    assert_eq!(after, [n, 2 + 2 * n]);
    // The primary caret after a secondary one stays first.
    let mut later = editor_event("/p/a.txt", "x\ny\n", 2..2);
    later.carets.push(Caret {
        offset: 0,
        selection: 0..0,
    });
    let after: Vec<usize> = (lorem.run)(&later)
        .unwrap()
        .carets
        .unwrap()
        .iter()
        .map(|c| c.offset)
        .collect();
    assert_eq!(after, [2 + 2 * n, n]);
}

/// A component built against 1.0 (Text Tools before it took the world
/// `inspector`) still links against this host, and its inspections run
/// through `inspect`: problems without fixes.
#[test]
fn a_1_0_component_still_inspects() {
    let bytes =
        host::ComponentBytes::read(std::path::Path::new("tests/fixtures/text_tools_1_0.wasm"));
    let code = host::Code::new("text-tools", bytes, None);
    let context = host::InspectContext {
        path: "/p/a.rs".into(),
        text: "x // TODO later\n".into(),
    };
    let found = code.inspect_file("todo", &context).unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!((found[0].start, found[0].end), (5, 15));
    assert!(found[0].fixes.is_empty());
    // And again, the world's absence remembered.
    assert_eq!(code.inspect_file("todo", &context).unwrap().len(), 1);
    // Its actions run through `run-action` on the editor's file and first
    // caret, enabled wherever they apply.
    assert!(!code.has_actions());
    let event = host::ActionEvent {
        place: host::ActionPlace::MainMenu,
        root: "/p".into(),
        file: Some(host::GivenFile {
            path: "/p/l.txt".into(),
            text: Some("b\na\n".into()),
        }),
        language: String::new(),
        carets: vec![host::Caret {
            offset: 0,
            start: 0,
            end: 0,
        }],
        selected: Vec::new(),
    };
    assert!(code.update_action("sort-lines", &event).unwrap().enabled);
    let out = code.perform_action("sort-lines", &event).unwrap();
    assert_eq!(out.edits[0].path, "/p/l.txt");
    assert_eq!(out.edits[0].edits[0].text, "a\nb\n");
    let none = host::ActionEvent {
        file: None,
        ..event
    };
    assert!(code.perform_action("sort-lines", &none).is_err());
}

/// A component runs as it was when its plugin was found: replacing the
/// folder afterwards (Install from Disk over it) changes nothing for any
/// window built from that list, until Apply Now finds the plugins again.
#[test]
fn code_is_what_was_activated() {
    let dir = std::env::temp_dir().join(format!("oxide-activated-{}", std::process::id()));
    let folder = dir.join("text-tools");
    std::fs::create_dir_all(&folder).unwrap();
    for f in ["plugin.toml", "text_tools.wasm"] {
        std::fs::copy(repo_plugins().join("text-tools").join(f), folder.join(f)).unwrap();
    }
    let plugins = discover(std::slice::from_ref(&dir), &State::default());
    std::fs::write(folder.join("text_tools.wasm"), b"not a component").unwrap();
    // Two windows built after the replacement both run what was found.
    for _ in 0..2 {
        let ext = extensions_cached_in(&plugins, None);
        assert_eq!(inspect_with(&ext.inspections[0], "// TODO").len(), 1);
    }
    // Found again (Apply Now): the new bytes aren't a component, so the
    // plugin can't load, says why, and contributes nothing.
    let again = discover(std::slice::from_ref(&dir), &State::default());
    assert!(
        again[0]
            .unavailable
            .as_deref()
            .is_some_and(|w| w.contains("not a WebAssembly component"))
    );
    assert!(extensions_cached_in(&again, None).inspections.is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

/// Dependencies (IntelliJ's `<depends>`): a plugin whose required plugin
/// is missing, off or can't load doesn't load either, through chains,
/// with the reason; optional ones don't stop it; and each loads after
/// what it depends on.
#[test]
fn dependencies_settle_who_loads_and_in_what_order() {
    let dir = std::env::temp_dir().join(format!("oxide-depends-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let plugin = |id: &str, extra: &str| {
        std::fs::create_dir_all(dir.join(id)).unwrap();
        std::fs::write(
            dir.join(id).join("plugin.toml"),
            format!(
                "id = \"{id}\"\nname = \"{}\"\nversion = \"1\"\n{extra}",
                id.to_uppercase()
            ),
        )
        .unwrap();
    };
    // Found in folder order: "a-top" first, though it needs "base".
    plugin("a-top", "depends = [\"mid\"]\n");
    plugin("base", "");
    plugin("loner", "depends = [\"gone\"]\n");
    plugin("mid", "depends = [\"base\"]\n");
    plugin("opt", "optional_depends = [\"gone\", \"base\"]\n");
    let ids = |ps: &[Plugin]| ps.iter().map(Plugin::id).collect::<Vec<_>>();
    let why = |ps: &[Plugin], id: &str| {
        ps.iter()
            .find(|p| p.id() == id)
            .unwrap()
            .unavailable
            .clone()
    };

    let all = discover(std::slice::from_ref(&dir), &State::default());
    assert_eq!(ids(&all), ["base", "mid", "a-top", "loner", "opt"]);
    assert_eq!(why(&all, "a-top"), None);
    assert_eq!(why(&all, "opt"), None, "optional ones don't stop it");
    assert_eq!(
        why(&all, "loner").as_deref(),
        Some("needs the plugin gone, which isn't installed")
    );

    // "base" off: "mid" can't load, so neither can "a-top".
    let state = State {
        disabled: ["base".to_string()].into(),
    };
    let off = discover(std::slice::from_ref(&dir), &state);
    assert_eq!(
        why(&off, "mid").as_deref(),
        Some("needs BASE, which is turned off")
    );
    assert_eq!(
        why(&off, "a-top").as_deref(),
        Some("needs MID, which can't load")
    );
    assert!(off.iter().filter(|p| p.active()).all(|p| p.id() != "mid"));
    // The order is what's installed's, whatever is on: the same as with
    // all on, so turning one off changes no other's place (which loaded
    // plugin is first to give a key).
    assert_eq!(ids(&off), ids(&all));
    // Stopped only by what it requires: turning that on may help.
    let by_dep = |ps: &[Plugin], id: &str| ps.iter().find(|p| p.id() == id).unwrap().by_dependency;
    assert!(by_dep(&off, "mid") && by_dep(&off, "a-top"));
    // Turning "a-top" on turns on what it requires, through the chain.
    assert_eq!(required_off(&off, "a-top"), ["base"]);
    assert!(required_off(&all, "a-top").is_empty());

    // "base"'s component isn't one: it can't load, so neither can what
    // requires it, and those optionally after it still do.
    plugin("base", "component = \"base.wasm\"\n");
    std::fs::write(dir.join("base/base.wasm"), b"not wasm").unwrap();
    let broken = discover(std::slice::from_ref(&dir), &State::default());
    assert!(
        why(&broken, "base")
            .unwrap()
            .starts_with("its component can't load: ")
    );
    assert_eq!(
        why(&broken, "mid").as_deref(),
        Some("needs BASE, which can't load")
    );
    assert_eq!(why(&broken, "opt"), None);
    // Its own failure isn't a dependency's: turning things on won't help.
    assert!(!by_dep(&broken, "base") && by_dep(&broken, "mid"));
    assert!(broken.iter().all(|p| p.component.is_none()));
    let _ = std::fs::remove_dir_all(&dir);
}

/// Plugins that name each other (a cycle) keep the order they were found
/// in, after what the cycle depends on, so the first found still owns a
/// key both give.
#[test]
fn a_dependency_cycle_keeps_the_order_found() {
    let deps = |e: &[&[usize]]| dependency_order(&e.iter().map(|d| d.to_vec()).collect::<Vec<_>>());
    // 0 ⇄ 1: found order.
    assert_eq!(deps(&[&[1], &[0]]), [0, 1]);
    // 0 → 1 → 2 → 1, and 1 → 3: 3 first, the cycle {1, 2} in order, then 0.
    assert_eq!(deps(&[&[1], &[2, 3], &[1], &[]]), [3, 1, 2, 0]);
    // A chain: dependencies first.
    assert_eq!(deps(&[&[1], &[2], &[]]), [2, 1, 0]);
    // Independent ones keep the order found.
    assert_eq!(deps(&[&[], &[], &[0]]), [0, 1, 2]);
}

/// A FIFO or folder at a component's path is refused without opening it
/// (opening a FIFO waits for a writer, which would hold the Plugins page).
#[cfg(unix)]
#[test]
fn a_special_file_is_no_component_and_is_not_opened() {
    let dir = std::env::temp_dir().join(format!("oxide-fifo-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("folder")).unwrap();
    let fifo = dir.join("pipe.wasm");
    let made = std::process::Command::new("mkfifo")
        .arg(&fifo)
        .status()
        .unwrap();
    assert!(made.success());
    for path in [fifo, dir.join("folder")] {
        let why = crate::host::ComponentBytes::check(&path).unwrap();
        assert!(why.ends_with("not a regular file"), "{why}");
        let read = crate::host::ComponentBytes::read(&path);
        assert!(read.error().unwrap().ends_with("not a regular file"));
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A fix's edits apply together only if none overlaps the next and no two
/// share a start (an insertion before a replacement there).
#[test]
fn a_fix_s_edits_are_apart() {
    let e = |a: usize, b: usize| (a..b, String::from("x"));
    assert!(edits_apart(&[e(0, 1), e(1, 2)]));
    assert!(edits_apart(&[e(0, 0), e(1, 1)]));
    assert!(!edits_apart(&[e(0, 2), e(1, 3)]), "overlap");
    assert!(
        !edits_apart(&[e(0, 0), e(0, 1)]),
        "an insertion at a replacement's start"
    );
    assert!(
        !edits_apart(&[e(3, 3), e(3, 3)]),
        "two insertions at one place"
    );
}

/// An action's edit names a file it was given as it was given, though
/// the interface had the name as a string (a name that isn't UTF-8 came
/// to it changed); another name is taken from the project's folder.
#[cfg(unix)]
#[test]
fn an_edit_names_the_file_it_was_given() {
    use std::os::unix::ffi::OsStrExt;
    let odd = PathBuf::from(std::ffi::OsStr::from_bytes(b"/p/a\xff.txt"));
    let mut e = editor_event("/p/b.txt", "", 0..0);
    e.file.as_mut().unwrap().path = odd.clone();
    assert_eq!(edited_path(&e, &odd.to_string_lossy()), odd);
    assert_eq!(edited_path(&e, "c.txt"), PathBuf::from("/p/c.txt"));
    assert_eq!(edited_path(&e, "/q/d.txt"), PathBuf::from("/q/d.txt"));
}

/// Inspection and action ids may have dots, but two plugins can't make
/// one full id: plugin "a.b"'s "c" and plugin "a"'s "b.c" are both
/// `plugin.a.b.c`, so the one found later can't load, saying why.
#[test]
fn a_full_id_belongs_to_one_plugin() {
    let base = std::env::temp_dir().join(format!("oxide-clash-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let write = |dir: &str, id: &str, inner: &str| {
        let d = base.join(dir);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("c.wasm"), b"\0asm\x0d\x00\x01\x00").unwrap();
        std::fs::write(
            d.join("plugin.toml"),
            format!(
                "id = \"{id}\"\nname = \"{id}\"\nversion = \"1\"\ncomponent = \"c.wasm\"\n\
                 [[inspection]]\nid = \"{inner}\"\nname = \"N\"\n"
            ),
        )
        .unwrap();
    };
    write("1", "a.b", "c");
    write("2", "a", "b.c");
    write("3", "z", "b.c");
    let found = discover(
        &[base.join("1"), base.join("2"), base.join("3")],
        &State::default(),
    );
    let by = |id: &str| found.iter().find(|p| p.id() == id).unwrap();
    assert!(by("a.b").active());
    assert!(!by("a").active());
    assert!(
        by("a")
            .unavailable
            .as_deref()
            .is_some_and(|w| w.contains("plugin.a.b.c") && w.contains("a.b")),
        "{:?}",
        by("a").unavailable
    );
    assert!(by("z").active(), "its own dotted id");
    let _ = std::fs::remove_dir_all(&base);
}

/// Turning plugins on is checked against what would load then, enabled
/// dependents waiting on them included: discovering "a.b" (on, needing
/// "base", off) before "a" (off, needing "a.b"), turning on "a" and "base"
/// would wake "a.b", whose "c" is `plugin.a.b.c` as "a"'s "b.c" is.
#[test]
fn a_clash_counts_dependents_that_would_wake() {
    let base = std::env::temp_dir().join(format!("oxide-wake-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let write = |dir: &str, id: &str, extra: &str, inner: &str| {
        let d = base.join(dir);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("c.wasm"), b"\0asm\x0d\x00\x01\x00").unwrap();
        std::fs::write(
            d.join("plugin.toml"),
            format!(
                "id = \"{id}\"\nname = \"{id}\"\nversion = \"1\"\ncomponent = \"c.wasm\"\n{extra}\
                 [[inspection]]\nid = \"{inner}\"\nname = \"N\"\n"
            ),
        )
        .unwrap();
    };
    write("1", "a.b", "depends = [\"base\"]\n", "c");
    write("2", "a", "depends = [\"a.b\"]\n", "b.c");
    write("3", "base", "", "own");
    let state = State {
        disabled: ["a".to_string(), "base".to_string()].into_iter().collect(),
    };
    let found = discover(&[base.join("1"), base.join("2"), base.join("3")], &state);
    let on = |ids: &[&str]| ids.iter().map(|s| s.to_string()).collect();
    assert!(would_clash(&found, &on(&["a", "base"])));
    // Without the dependent's clash, turning "base" on alone is fine.
    assert!(!would_clash(&found, &on(&["base"])));
    let _ = std::fs::remove_dir_all(&base);
}

/// A language's `file_names` and `interpreters` make files its own
/// everywhere extensions are asked (D-396), not only for their icon: one
/// with no extensions goes by its id, which its grammar, comments and
/// server answer to.
#[test]
fn file_names_and_interpreters_give_a_language_its_files() {
    let mut lang = zig();
    lang.def.id = "zigbuild".into();
    lang.def.extensions.clear();
    lang.def.file_names = vec!["Zigfile".into(), "Zigfile.*".into()];
    lang.def.interpreters = vec!["zigrun".into()];
    let c = lang.contributions();
    assert_eq!(c.grammars[0].extensions, ["zigbuild"]);
    assert_eq!(c.grammars[0].names, ["zigbuild"], "its id, once");
    assert_eq!(c.comments[0].extensions, ["zigbuild"]);
    assert_eq!(c.language_servers[0].extensions, ["zigbuild"]);
    assert_eq!(c.file_icons[0].names, ["Zigfile", "Zigfile.*"]);
    let [t] = &c.file_types[..] else {
        panic!("one file type: {:?}", c.file_types)
    };
    assert_eq!(t.extension, "zigbuild");
    oxide_workbench::language::register_file_types(c.file_types.clone());
    use oxide_workbench::language::{file_ext, note_first_line};
    let ext = |p: &str| file_ext(std::path::Path::new(p));
    assert_eq!(ext("/p/Zigfile").as_deref(), Some("zigbuild"));
    assert_eq!(ext("/p/Zigfile.release").as_deref(), Some("zigbuild"));
    assert_eq!(ext("/p/Other").as_deref(), None);
    note_first_line(std::path::Path::new("/p/script"), "#!/usr/bin/env zigrun\n");
    assert_eq!(ext("/p/script").as_deref(), Some("zigbuild"));

    // With extensions, its names take the first.
    let mut lang = zig();
    lang.def.file_names = vec!["build.zig.zon".into()];
    let c = lang.contributions();
    assert_eq!(c.grammars[0].names, ["zig", "zon"]);
    assert_eq!(c.file_types[0].extension, "zig");
    // None of either: no file type.
    assert!(zig().contributions().file_types.is_empty());
}

/// A file name must be a name, with one `*` at most; a language needs
/// extensions, names or interpreters.
#[test]
fn a_language_s_file_names_are_checked() {
    let parse = |lang: &str| {
        crate::manifest::Manifest::parse(&format!(
            "id = \"p\"\nname = \"P\"\nversion = \"0.1.0\"\n[[language]]\nid = \"l\"\nname = \"L\"\ngrammar = \"g.wasm\"\nhighlights = \"h.scm\"\n{lang}"
        ))
    };
    assert!(parse("interpreters = [\"l\"]").is_ok());
    assert!(parse("file_names = [\"Lfile.*\"]").is_ok());
    for bad in [
        "",
        "file_names = [\"a/Lfile\"]",
        "file_names = [\"*.*\"]",
        "file_names = [\"\"]",
    ] {
        assert!(parse(bad).is_err(), "{bad:?}");
    }
}
