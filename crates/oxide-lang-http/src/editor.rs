//! A request file's editor, as IntelliJ's (D-802 to D-805):
//!
//! - **The toolbar** (D-803): Run All Requests in File, **Run with:** an
//!   environment (No Environment, then those the environment files
//!   define for the file; chosen per file and kept for the project), Add
//!   Request ▸, Convert cURL to HTTP Request, Open Log, and the
//!   environment files (made from IntelliJ's template when missing).
//! - **The gutter** (D-802): a `<>` reference with an older one below it
//!   has Compare with Previous.
//! - **Commands** (D-804): Convert to cURL and Copy, Convert cURL to HTTP
//!   Request (a form), Add Request ▸ IntelliJ's templates.
//! - **Paste** (D-804): a cURL command pasted becomes a request.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use oxide_ui::kit::Action;
use oxide_workbench::language::{
    CommandCx, CommandEdit, CommandRun, CommandsContribution, EditorCommand,
    EditorToolbarContribution, FormField, GutterLink, GutterLinkIcon, GutterLinksContribution,
    GutterTarget, PasteContribution, ToolbarClick, ToolbarItem,
};
use oxide_workbench::profile::RunRequest;

use crate::client::curl;
use crate::client::env::{Environments, PRIVATE, PUBLIC};
use crate::client::exec::prepare_unread;
use crate::client::parse::parse;
use crate::client::vars::Resolver;
use crate::run;

pub const EXTENSIONS: &[&str] = &["http", "rest"];

/// The commands' actions.
pub const COPY_AS_CURL: Action = Action::new("http.copyAsCurl");
pub const FROM_CURL: Action = Action::new("http.convertFromCurl");
pub const ADD_REQUEST: Action = Action::new("http.addRequest");
pub const FORGET_TOKENS: Action = Action::new("http.forgetOAuthTokens");
pub const MOVE_REQUESTS: Action = Action::new("http.moveRequests");
pub const CLEAR_COOKIES: Action = Action::new("http.clearCookies");

/// "No Environment", the choice of none.
pub const NO_ENV: &str = "No Environment";

/// Each project's files' chosen environments (D-803), by project root
/// (D-837: a window's choices never reach another's), each loaded from
/// and kept in that project's history folder.
type Choices = HashMap<PathBuf, HashMap<PathBuf, String>>;
static CHOSEN: Mutex<Option<Choices>> = Mutex::new(None);

fn choices_file(root: &Path) -> Option<PathBuf> {
    run::history_dir(root).map(|d| d.join("environments.json"))
}

fn load_chosen(root: &Path) -> HashMap<PathBuf, String> {
    // Tests never read the data folder.
    if cfg!(test) {
        return HashMap::new();
    }
    choices_file(root)
        .and_then(|f| std::fs::read_to_string(f).ok())
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .and_then(|v| {
            v.as_object().map(|o| {
                o.iter()
                    .filter_map(|(k, v)| Some((PathBuf::from(k), v.as_str()?.to_string())))
                    .collect()
            })
        })
        .unwrap_or_default()
}

/// The environment chosen for `file` in project `root` (its choices
/// read from the disk if they haven't been).
pub fn chosen_env_in(file: &Path, root: &Path) -> Option<String> {
    let mut g = CHOSEN.lock().unwrap_or_else(|e| e.into_inner());
    g.get_or_insert_with(HashMap::new)
        .entry(root.to_path_buf())
        .or_insert_with(|| load_chosen(root))
        .get(file)
        .cloned()
}

/// The environment chosen for `file` in whichever project's choices
/// are loaded and hold it (the deepest root that holds the file), for
/// the language server, which doesn't know the window's root.
pub fn chosen_env_for(file: &Path) -> Option<String> {
    let g = CHOSEN.lock().unwrap_or_else(|e| e.into_inner());
    g.as_ref()?
        .iter()
        .filter(|(_, files)| files.contains_key(file))
        .max_by_key(|(root, _)| {
            file.starts_with(root.as_path()) as usize * 10_000 + root.as_os_str().len()
        })
        .and_then(|(_, files)| files.get(file).cloned())
}

/// Choose `env` for `file` (`NO_ENV`: none) in project `root`, kept in
/// its history folder.
pub fn choose_env(file: &Path, root: &Path, env: &str) {
    let mut g = CHOSEN.lock().unwrap_or_else(|e| e.into_inner());
    let map = g
        .get_or_insert_with(HashMap::new)
        .entry(root.to_path_buf())
        .or_insert_with(|| load_chosen(root));
    if env == NO_ENV || env.is_empty() {
        map.remove(file);
    } else {
        map.insert(file.to_path_buf(), env.to_string());
    }
    if let Some(f) = choices_file(root).filter(|_| !cfg!(test)) {
        let o: serde_json::Map<String, serde_json::Value> = map
            .iter()
            .map(|(k, v)| (k.display().to_string(), serde_json::json!(v)))
            .collect();
        if let Some(d) = f.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let _ = std::fs::write(f, serde_json::Value::Object(o).to_string());
    }
}

fn on_choose(file: &Path, root: &Path, option: &str) {
    choose_env(file, root, option);
}

/// IntelliJ's template for a new environment file.
const ENV_TEMPLATE: &str = "{\n  \"dev\": {\n    \"host\": \"http://localhost:8080\"\n  }\n}\n";
const PRIVATE_TEMPLATE: &str = "{\n  \"dev\": {\n    \"token\": \"\"\n  }\n}\n";

/// The toolbar in a request file's editor (D-803, D-832), asked on a
/// worker: it reads the environment files. A choice whose environment
/// is gone shows as No Environment, and the run uses none (D-837).
pub fn toolbar(file: &Path, root: &Path) -> Vec<ToolbarItem> {
    // A file with scripts: their engine compiled ahead of the first run.
    if std::fs::read_to_string(file)
        .is_ok_and(|t| t.contains("{%") || t.contains("> ./") || t.contains("< ./"))
    {
        crate::scripts::warm_up();
    }
    let envs = Environments::load(file, Some(root));
    let names = envs.names();
    let chosen = chosen_env_in(file, root).filter(|c| names.contains(c));
    let mut options = vec![NO_ENV.to_string()];
    options.extend(names.iter().cloned());
    let selected = chosen
        .as_ref()
        .and_then(|c| options.iter().position(|o| o == c))
        .unwrap_or(0);
    // Where a new environment file goes: beside the request file, in the
    // project (a scratch's: the project's root).
    let dir = if run::is_scratch(file) {
        root.to_path_buf()
    } else {
        file.parent().unwrap_or(root).to_path_buf()
    };
    let env_file = envs
        .files()
        .into_iter()
        .find(|f| f.file_name().is_some_and(|n| n == PUBLIC))
        .unwrap_or_else(|| dir.join(PUBLIC));
    let private_file = envs
        .files()
        .into_iter()
        .find(|f| f.file_name().is_some_and(|n| n == PRIVATE))
        .unwrap_or_else(|| env_file.with_file_name(PRIVATE));
    let mut items = vec![
        ToolbarItem {
            title: String::new(),
            icon: Some(|| oxide_ui::icons::run_run().clone()),
            tip: "Run All Requests in File".into(),
            click: ToolbarClick::Run(RunRequest {
                kind: run::KIND.into(),
                name: run::config_name(file, ""),
                values: run::values(file, ""),
            }),
        },
        ToolbarItem {
            title: "Run with".into(),
            icon: None,
            tip: "The environment requests run with: http-client.env.json and http-client.private.env.json".into(),
            click: ToolbarClick::Choice {
                options,
                selected,
                choose: on_choose,
            },
        },
        ToolbarItem {
            title: "Add Request".into(),
            icon: None,
            tip: "Add a request from a template".into(),
            click: ToolbarClick::Action(ADD_REQUEST),
        },
        ToolbarItem {
            title: "Convert cURL".into(),
            icon: None,
            tip: "Convert a cURL command to an HTTP request".into(),
            click: ToolbarClick::Action(FROM_CURL),
        },
    ];
    if let Some(log) = run::history_dir(root).map(|d| d.join(crate::client::history::LOG_FILE)) {
        items.push(ToolbarItem {
            title: "Open Log".into(),
            icon: None,
            tip: "The requests run lately and their responses".into(),
            click: ToolbarClick::Open(log, String::new()),
        });
    }
    items.push(ToolbarItem {
        title: "Environments".into(),
        icon: None,
        tip: format!("Open {} (made when missing)", env_file.display()),
        click: ToolbarClick::Open(env_file, ENV_TEMPLATE.into()),
    });
    items.push(ToolbarItem {
        title: "Private".into(),
        icon: None,
        tip: format!(
            "Open {} (made when missing): keep secrets here, out of version control",
            private_file.display()
        ),
        click: ToolbarClick::Open(private_file, PRIVATE_TEMPLATE.into()),
    });
    items
}

/// The gutter's Compare with Previous on `<>` lines that have an older
/// one below (D-802).
pub fn gutter_links(file: &Path, text: &str, root: &Path) -> Vec<GutterLink> {
    let f = parse(text);
    let Some(history) = run::history_dir(root) else {
        return Vec::new();
    };
    let base = file.parent().unwrap_or(root).to_path_buf();
    let resolve = |name: &str| {
        if name.contains('/') || name.contains('\\') {
            base.join(name)
        } else {
            history.join(name)
        }
    };
    let mut out = Vec::new();
    for r in &f.requests {
        for pair in r.response_refs.windows(2) {
            let ((line, newer), (_, older)) = (&pair[0], &pair[1]);
            out.push(GutterLink {
                line: *line,
                icon: GutterLinkIcon::Compare,
                tip: format!("Compare with {older}"),
                target: GutterTarget::Compare {
                    older: resolve(older),
                    newer: resolve(newer),
                },
            });
        }
    }
    out
}

/// A pasted cURL command, converted (D-804).
pub fn paste(text: &str) -> Option<String> {
    if !curl::looks_like_curl(text) {
        return None;
    }
    curl::convert_pasted(text).ok().map(|r| {
        let mut r = r.trim_end().to_string();
        r.push('\n');
        r
    })
}

/// The request at the caret, as a cURL command (IntelliJ's Convert to
/// cURL and Copy), with the file's chosen environment in the window's
/// project (D-837). Bodies from files aren't read (`--data-binary @file`,
/// a multipart part's `-F "name=@file"`): nothing is read from the disk
/// but the environment files beside the request.
fn copy_as_curl(cx: &CommandCx) -> Result<(String, String), String> {
    let f = parse(cx.text);
    let line = cx.text[..cx.selection.start.min(cx.text.len())]
        .matches('\n')
        .count();
    let block = f
        .request_at_line(line)
        .ok_or_else(|| "Put the caret in a request to copy it as cURL".to_string())?;
    let root = if cx.root.as_os_str().is_empty() {
        cx.path.parent().unwrap_or(Path::new("/"))
    } else {
        cx.root
    };
    let env = chosen_env_in(cx.path, root);
    // The folders up to the root only (no scan of the project) unless
    // the chosen environment is defined elsewhere in it.
    let mut envs = Environments::load_near(cx.path, Some(root));
    if let Some(e) = &env
        && !envs.names().contains(e)
    {
        envs = Environments::load(cx.path, Some(root));
    }
    let env = env.filter(|e| envs.names().contains(e));
    // OAuth 2.0 tokens already kept (never signing in from here).
    let resolver = Resolver::new(&f, envs.vars(env.as_deref()), Resolver::system_env())
        .with_auth_scope(crate::client::oauth::scope(root, env.as_deref()));
    let base = cx.path.parent().unwrap_or(root);
    let p = prepare_unread(block, &f, &resolver, base)?;
    Ok((
        curl::to_curl(&p),
        "Copied the request as a cURL command".into(),
    ))
}

/// Where a new request goes: after the request at the caret (or the
/// end), as its own section.
fn insert_request(cx: &CommandCx, request: &str) -> Option<CommandEdit> {
    let f = parse(cx.text);
    let line = cx.text[..cx.selection.start.min(cx.text.len())]
        .matches('\n')
        .count();
    let at = match f.request_at_line(line) {
        Some(r) => line_start(cx.text, r.end_line),
        None => cx.text.len(),
    };
    let before = &cx.text[..at];
    let mut text = String::new();
    if !before.is_empty() && !before.ends_with('\n') {
        text.push('\n');
    }
    if !before.trim().is_empty() {
        if !before.ends_with("\n\n") {
            text.push('\n');
        }
        text.push_str("###\n");
    }
    text.push_str(request.trim_end());
    text.push('\n');
    if at < cx.text.len() {
        text.push('\n');
    }
    let caret = at + text.len() - if at < cx.text.len() { 1 } else { 0 };
    Some(CommandEdit {
        edits: vec![(at..at, text)],
        selections: std::iter::once(caret..caret).collect(),
    })
}

fn line_start(text: &str, line: usize) -> usize {
    if line == 0 {
        return 0;
    }
    text.match_indices('\n')
        .nth(line - 1)
        .map_or(text.len(), |(i, _)| i + 1)
}

/// IntelliJ's Add Request templates.
const TEMPLATES: &[(&str, &str)] = &[
    (
        "GET Request",
        "GET http://localhost:80/api/item?id=99\nAccept: application/json\n",
    ),
    (
        "POST Request with a JSON Body",
        "POST http://localhost:80/api/item\nContent-Type: application/json\n\n{\n  \"id\": 999,\n  \"value\": \"content\"\n}\n",
    ),
    (
        "POST Request with a Text Body",
        "POST http://localhost:80/api/item\nContent-Type: text/plain\n\nHello, world!\n",
    ),
    (
        "POST Request with Parameters (Form)",
        "POST http://localhost:80/api/item\nContent-Type: application/x-www-form-urlencoded\n\nid=99&content=new-element\n",
    ),
    (
        "POST Multipart Request",
        "POST http://localhost:80/api/item\nContent-Type: multipart/form-data; boundary=WebAppBoundary\n\n--WebAppBoundary\nContent-Disposition: form-data; name=\"field-name\"\n\nfield-value\n--WebAppBoundary--\n",
    ),
    (
        "Request with Authorization",
        "GET http://localhost:80/api/item\nAuthorization: Basic {{username}} {{password}}\n",
    ),
    (
        "Request with Tests (Scripts)",
        "GET https://examples.http-client.intellij.net/status/200\n\n> {%\n    client.test(\"Request executed successfully\", function() {\n        client.assert(response.status === 200, \"Response status is not 200\");\n    });\n%}\n",
    ),
];

fn template_titles(_: &CommandCx) -> (Vec<&'static str>, Option<usize>) {
    (TEMPLATES.iter().map(|(t, _)| *t).collect(), None)
}

fn add_template(cx: &CommandCx, i: usize) -> Option<CommandEdit> {
    insert_request(cx, TEMPLATES.get(i)?.1)
}

fn curl_fields(cx: &CommandCx) -> Vec<FormField> {
    // The clipboard's command, if it holds one, as IntelliJ's dialog.
    let value = cx
        .clipboard
        .clone()
        .filter(|c| curl::looks_like_curl(c))
        .unwrap_or_default();
    vec![FormField {
        label: "cURL command",
        value,
        toggle: false,
    }]
}

fn from_curl(cx: &CommandCx, values: &[String]) -> Option<CommandEdit> {
    let cmd = values.first()?;
    let req = curl::from_curl(cmd).ok()?;
    insert_request(cx, &req)
}

/// The commands (D-804).
pub fn commands() -> CommandsContribution {
    CommandsContribution {
        extensions: EXTENSIONS.to_vec(),
        commands: vec![
            EditorCommand {
                action: COPY_AS_CURL,
                title: "Convert to cURL and Copy",
                keys: None,
                icon: None,
                toolbar: None,
                insert: false,
                run: CommandRun::Copy(copy_as_curl),
                applies: Some(|cx| {
                    let line = cx.text[..cx.selection.start.min(cx.text.len())]
                        .matches('\n')
                        .count();
                    parse(cx.text).request_at_line(line).is_some()
                }),
                menu: oxide_workbench::language::CommandMenu::None,
            },
            EditorCommand {
                action: FROM_CURL,
                title: "Convert cURL to HTTP Request",
                keys: None,
                icon: None,
                toolbar: None,
                insert: true,
                run: CommandRun::Form("Convert cURL to HTTP Request", curl_fields, from_curl),
                applies: None,
                menu: oxide_workbench::language::CommandMenu::None,
            },
            EditorCommand {
                action: ADD_REQUEST,
                title: "Add Request",
                keys: None,
                icon: None,
                toolbar: None,
                insert: true,
                run: CommandRun::Choice(template_titles, add_template),
                applies: None,
                menu: oxide_workbench::language::CommandMenu::None,
            },
            EditorCommand {
                action: MOVE_REQUESTS,
                title: "Move HTTP Requests…",
                keys: None,
                icon: None,
                toolbar: None,
                insert: false,
                run: CommandRun::FormFiles(
                    "Move HTTP Requests",
                    crate::move_requests::fields,
                    crate::move_requests::run,
                ),
                applies: Some(|cx| {
                    !crate::move_requests::chosen(&parse(cx.text), cx.text, &cx.selection)
                        .is_empty()
                }),
                menu: oxide_workbench::language::CommandMenu::Refactor,
            },
            EditorCommand {
                action: CLEAR_COOKIES,
                title: "Clear HTTP Client Cookies",
                keys: None,
                icon: None,
                toolbar: None,
                insert: false,
                run: CommandRun::Notice(|cx| match crate::run::history_dir(cx.root) {
                    Some(d) => {
                        crate::client::cookies::clear(&d.join(crate::client::cookies::FILE));
                        "Cleared the project's cookies".into()
                    }
                    None => "There's no cookie jar for this project".into(),
                }),
                applies: None,
                menu: oxide_workbench::language::CommandMenu::None,
            },
            EditorCommand {
                action: FORGET_TOKENS,
                title: "Forget OAuth 2.0 Tokens",
                keys: None,
                icon: None,
                toolbar: None,
                insert: false,
                run: CommandRun::Notice(|_| match crate::client::oauth::forget_all() {
                    0 => "No OAuth 2.0 tokens were kept".into(),
                    1 => "Forgot 1 OAuth 2.0 token: the next request acquires it again".into(),
                    n => {
                        format!("Forgot {n} OAuth 2.0 tokens: the next requests acquire them again")
                    }
                }),
                applies: None,
                menu: oxide_workbench::language::CommandMenu::None,
            },
        ],
        hide_toolbar: None,
    }
}

pub fn toolbars() -> EditorToolbarContribution {
    EditorToolbarContribution {
        extensions: EXTENSIONS.to_vec(),
        items: toolbar,
        // Its Run with: follows the environment files (D-837).
        watch: vec![PUBLIC, PRIVATE],
    }
}

pub fn links() -> GutterLinksContribution {
    GutterLinksContribution {
        extensions: EXTENSIONS.to_vec(),
        find: gutter_links,
    }
}

pub fn pastes() -> PasteContribution {
    PasteContribution {
        extensions: EXTENSIONS.to_vec(),
        convert: paste,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cx<'a>(
        path: &'a Path,
        text: &'a str,
        at: usize,
        s: &'a oxide_workbench::settings::Settings,
    ) -> CommandCx<'a> {
        CommandCx {
            root: Path::new("/p"),
            path,
            text,
            selection: at..at,
            clipboard: None,
            settings: s,
        }
    }

    #[test]
    fn templates_go_in_as_their_own_request() {
        let s = oxide_workbench::settings::Settings::default();
        let p = Path::new("/p/a.http");
        let text = "GET http://a/1\n";
        let e = add_template(&cx(p, text, 0, &s), 0).unwrap();
        let (r, t) = &e.edits[0];
        let mut out = text.to_string();
        out.replace_range(r.clone(), t);
        assert_eq!(parse(&out).requests.len(), 2, "{out}");
        assert!(
            out.contains("\n###\nGET http://localhost:80/api/item?id=99"),
            "{out}"
        );
        // Into an empty file: no separator.
        let e = add_template(&cx(p, "", 0, &s), 1).unwrap();
        assert!(e.edits[0].1.starts_with("POST "));
    }

    #[test]
    fn curl_pastes_and_converts() {
        assert!(paste("hello").is_none());
        let r = paste("curl -X POST https://x.test/a -H 'A: b' -d 'q=1'").unwrap();
        let f = parse(&r);
        assert_eq!(f.requests.len(), 1, "{r}");
        assert_eq!(f.requests[0].method, "POST");
        let s = oxide_workbench::settings::Settings::default();
        let p = Path::new("/p/a.http");
        let e = from_curl(&cx(p, "", 0, &s), &["curl https://x.test/b".into()]).unwrap();
        assert!(
            e.edits[0].1.contains("GET https://x.test/b"),
            "{:?}",
            e.edits
        );
    }

    #[test]
    fn copy_as_curl_resolves_the_request_at_the_caret() {
        let s = oxide_workbench::settings::Settings::default();
        let p = Path::new("/nowhere/a.http");
        let text =
            "@h = https://x.test\n\nGET {{h}}/a\nAccept: text/plain\n\n###\nPOST {{h}}/b\n\nbody\n";
        let at = text.find("POST").unwrap();
        let (curl, _) = copy_as_curl(&cx(p, text, at, &s)).unwrap();
        assert!(
            curl.starts_with("curl -X POST --location \"https://x.test/b\""),
            "{curl}"
        );
        assert!(copy_as_curl(&cx(p, "# nothing\n", 0, &s)).is_err());
    }

    /// A multipart request copies as curl's `-F` parts, its file named
    /// and not read (it needn't exist), its form's Content-Type left to
    /// curl (D-837).
    #[test]
    fn multipart_copies_as_form_parts_without_reading_files() {
        let s = oxide_workbench::settings::Settings::default();
        let p = Path::new("/nowhere/a.http");
        let text = "POST http://x/up\nContent-Type: multipart/form-data; boundary=WebAppBoundary\n\n--WebAppBoundary\nContent-Disposition: form-data; name=\"field\"\n\nvalue\n--WebAppBoundary\nContent-Disposition: form-data; name=\"data\"; filename=\"data.json\"\nContent-Type: application/json\n\n< ./missing.json\n--WebAppBoundary--\n";
        let (curl, _) = copy_as_curl(&cx(p, text, 0, &s)).unwrap();
        assert_eq!(
            curl,
            "curl -X POST --location \"http://x/up\" \\\n    -F \"field=value\" \\\n    -F \"data=@/nowhere/./missing.json;filename=data.json;type=application/json\""
        );
        // A body from one file: named, not read.
        let text = "POST http://x/up\nContent-Type: application/json\n\n< ./missing.json\n";
        let (curl, _) = copy_as_curl(&cx(p, text, 0, &s)).unwrap();
        assert!(
            curl.ends_with("--data-binary \"@/nowhere/./missing.json\""),
            "{curl}"
        );
    }

    /// Choices are kept per project (D-837): one made in a window's
    /// project is never another's.
    #[test]
    fn environment_choices_are_per_project() {
        let f = Path::new("/shared/scratch.http");
        let (a, b) = (Path::new("/projects/a"), Path::new("/projects/b"));
        choose_env(f, a, "dev");
        assert_eq!(chosen_env_in(f, a).as_deref(), Some("dev"));
        assert_eq!(chosen_env_in(f, b), None);
        choose_env(f, b, "prod");
        assert_eq!(chosen_env_in(f, a).as_deref(), Some("dev"));
        assert_eq!(chosen_env_in(f, b).as_deref(), Some("prod"));
        choose_env(f, a, NO_ENV);
        assert_eq!(chosen_env_in(f, a), None);
        assert_eq!(toolbars().watch, [PUBLIC, PRIVATE]);
    }

    #[test]
    fn older_responses_are_compared() {
        let text =
            "GET http://x/\n\n<> 2024-01-02T000000.200.json\n<> 2024-01-01T000000.200.json\n";
        let links = gutter_links(Path::new("/p/a.http"), text, Path::new("/p"));
        if let Some(l) = links.first() {
            assert_eq!(links.len(), 1);
            assert_eq!(l.line, 2);
            let GutterTarget::Compare { older, newer } = &l.target else {
                panic!();
            };
            assert!(older.ends_with("2024-01-01T000000.200.json"));
            assert!(newer.ends_with("2024-01-02T000000.200.json"));
        }
    }
}
