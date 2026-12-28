//! Running a request file's requests (D-801), as IntelliJ's HTTP Client:
//! a ▶ beside each request (and Run All in the toolbar) makes an **HTTP
//! Request** configuration (the file, the request, the environment),
//! run in the process through `oxide-net` (a request isn't a tool: no
//! process is started), its answer shown in the Run window as IntelliJ
//! shows it: the request, the status line and headers, the body
//! formatted and highlighted by its type, where its response file went
//! (a link), and the summary line.
//!
//! Every response not marked `@no-log` is kept in the project's history
//! (`http-requests-log.http` and the response files, in the project's
//! folder in OxIDE's data folder, not in the project); a scratch's
//! request gets a `<> file` line under it, newest first, as IntelliJ
//! writes them in scratches.

use std::path::{Path, PathBuf};

use std::collections::HashMap;

use serde_json::{Map, Value, json};

use oxide_workbench::console::{RunTask, TaskOut};
use oxide_workbench::language::{Runnable, RunnableKind};
use oxide_workbench::profile::RunConfig;
use oxide_workbench::run_configs::{ConfigField, ConfigType, FieldKind, Values};
use oxide_workbench::test_runner::{Failure, TestEvent, TestOutput};

use crate::client::env::Environments;
use crate::client::exec::{Exchange, Prepared, prepare, send_cancellable, write_redirect};
use crate::client::format::{self, BodyKind};
use crate::client::history::{self, Stamp};
use crate::client::oauth;
use crate::client::parse::{BodyPart, HttpFile, RequestBlock, Script, parse};
use crate::client::vars::Resolver;
use crate::client::{cookies, ssl};
use crate::scripts;

/// The configuration type's id.
pub const KIND: &str = "http-request";
/// Its fields.
pub const FILE: &str = "file";
pub const REQUEST: &str = "request";
pub const ENVIRONMENT: &str = "environment";

/// The folder of a project's request history (D-801).
pub fn history_dir(root: &Path) -> Option<PathBuf> {
    oxide_workbench::state::project_files_dir(root, "httpRequests")
}

/// Whether `file` is a scratch (its responses are referenced in it).
pub fn is_scratch(file: &Path) -> bool {
    static DIR: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    // Asking makes nothing (a test, or a file run before any scratch).
    DIR.get_or_init(oxide_workbench::state::scratches_path)
        .as_ref()
        .is_some_and(|d| file.starts_with(d))
}

/// A file's ▶s: one per request, on its request line.
pub fn runnables(_path: &Path, text: &str) -> Vec<Runnable> {
    parse(text)
        .requests
        .iter()
        .map(|r| Runnable {
            line: r.method_line,
            kind: RunnableKind::Entry { name: r.title() },
        })
        .collect()
}

/// A configuration's name, IntelliJ's: `file | request`, or `All in
/// file` for all of them.
pub fn config_name(file: &Path, request: &str) -> String {
    let name = file
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    if request.is_empty() {
        format!("All in {name}")
    } else {
        let stem = file
            .file_stem()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        format!("{stem} | {request}")
    }
}

/// The values running `request` (empty: all) of `file`, with the
/// environment chosen in its editor's toolbar when it runs (as the ▶
/// runs with the toolbar's Run with:).
pub fn values(file: &Path, request: &str) -> Values {
    Values::from([
        (FILE.to_string(), file.display().to_string()),
        (REQUEST.to_string(), request.to_string()),
        (ENVIRONMENT.to_string(), String::new()),
    ])
}

/// The HTTP Request type.
pub fn config_type() -> ConfigType {
    ConfigType {
        id: KIND,
        name: "HTTP Request",
        icon: Some(crate::icon()),
        fields: vec![
            ConfigField {
                key: FILE,
                title: "File",
                kind: FieldKind::Text,
                default: "",
                placeholder: "A .http or .rest file",
                help: "",
            },
            ConfigField {
                key: REQUEST,
                title: "Request",
                kind: FieldKind::Text,
                default: "",
                placeholder: "All in the file",
                help: "Its name (`# @name`, or the text after `###`), or #N for the Nth",
            },
            ConfigField {
                key: ENVIRONMENT,
                title: "Environment",
                kind: FieldKind::Text,
                default: "",
                placeholder: "The one chosen in the editor (Run with:)",
                help: "From http-client.env.json and http-client.private.env.json; `No Environment` for none",
            },
        ],
        command: Box::new(command),
        debug: None,
        runnables: Some((
            "http",
            Box::new(|path: &Path, r: &Runnable| {
                let RunnableKind::Entry { name } = &r.kind else {
                    return None;
                };
                Some((config_name(path, name), values(path, name)))
            }),
        )),
        upgrade: None,
        detect: None,
        tests: Some(|v| {
            tests_in(v).then_some(|| Box::new(HttpTests::default()) as Box<dyn TestOutput>)
        }),
        for_tests: None,
        test_id: None,
        destination: None,
        build: None,
        coverage: None,
    }
}

fn command(root: &Path, v: &Values) -> Result<RunConfig, String> {
    let file = v.get(FILE).map(|f| f.trim()).unwrap_or("");
    if file.is_empty() {
        return Err("No request file".into());
    }
    let file = root.join(file);
    let request = v.get(REQUEST).cloned().unwrap_or_default();
    // Empty: the editor's choice when it runs; `No Environment`: none.
    let named = v.get(ENVIRONMENT).map(|e| e.trim()).unwrap_or("");
    let env_chosen = named.is_empty();
    let env = match named {
        "" => crate::editor::chosen_env_in(&file, root),
        e if e == crate::editor::NO_ENV => None,
        e => Some(e.to_string()),
    };
    let root = root.to_path_buf();
    let history = history_dir(&root);
    let scratch = is_scratch(&file);
    let tests = tests_in(v);
    let title = config_name(&file, &request);
    let task = {
        let file = file.clone();
        RunTask::new(move |out| {
            run(
                out,
                &Job {
                    file: &file,
                    request: &request,
                    env: env.as_deref(),
                    root: &root,
                    history: history.as_deref(),
                    scratch,
                    tests,
                    env_chosen,
                    cli: None,
                },
            )
        })
    };
    Ok(RunConfig {
        name: String::new(),
        program: title,
        cwd: file.parent().map_or_else(PathBuf::new, Path::to_path_buf),
        task: Some(task),
        ..Default::default()
    })
}

/// What a run is asked to do.
pub struct Job<'a> {
    pub file: &'a Path,
    /// A request's title; empty: all of them.
    pub request: &'a str,
    pub env: Option<&'a str>,
    pub root: &'a Path,
    /// Where responses are kept (`None`: not kept).
    pub history: Option<&'a Path>,
    /// The file is a scratch: its requests get `<>` references.
    pub scratch: bool,
    /// Its tests go to the Run window's test tree (else they're lines of
    /// output).
    pub tests: bool,
    /// `env` is the editor's choice (Run with:), not the configuration's:
    /// one that's gone from the files means none, as the toolbar shows.
    pub env_chosen: bool,
    /// The command line's options (`oxide http`, S26).
    pub cli: Option<&'a CliOptions>,
}

/// What `oxide http`'s options change (S26).
#[derive(Clone, Debug, Default)]
pub struct CliOptions {
    /// Variables over the environment's (`-V`, `-P`, `--env-file`'s).
    pub vars: Vec<(String, String)>,
    /// Environment files were named: the ones beside the request file
    /// aren't read.
    pub env_files_only: bool,
    pub insecure: bool,
    /// `localhost` and `127.0.0.1` as `host.docker.internal`.
    pub docker: bool,
    pub connect_timeout: Option<std::time::Duration>,
    pub timeout: Option<std::time::Duration>,
}

/// Run a job's requests in turn, writing to `out`; the exit code is 1 if
/// any failed to send.
pub fn run(out: &TaskOut, job: &Job) -> Option<i32> {
    let text = match std::fs::read_to_string(job.file) {
        Ok(t) => t,
        Err(e) => {
            out.err(&format!("Can't read {}: {e}\n", job.file.display()));
            return Some(1);
        }
    };
    let file = parse(&text);
    let blocks: Vec<&RequestBlock> = if job.request.is_empty() {
        file.requests.iter().collect()
    } else {
        match file.request_named(job.request) {
            Some(r) => vec![r],
            None => {
                out.err(&format!(
                    "There's no request '{}' in {}\n",
                    job.request,
                    job.file.display()
                ));
                return Some(1);
            }
        }
    };
    if blocks.is_empty() {
        out.err("There are no requests in the file\n");
        return Some(1);
    }
    let envs = Environments::load(job.file, Some(job.root));
    let mut env = job.env;
    if job.env_chosen
        && let Some(e) = env
        && !envs.names().iter().any(|n| n == e)
    {
        out.system(&format!(
            "The environment chosen in the editor, '{e}', isn't in the environment files any more: running with none.\n\n"
        ));
        env = None;
    }
    let job = &Job { env, ..*job };
    let files_only = job.cli.is_some_and(|c| c.env_files_only);
    if let Some(e) = job.env
        && !files_only
        && !envs.names().iter().any(|n| n == e)
    {
        out.err(&format!(
            "Environment '{e}' isn't defined in http-client.env.json or http-client.private.env.json\n"
        ));
        return Some(1);
    }
    let mut env_vars = if files_only {
        Vec::new()
    } else {
        envs.vars(job.env)
    };
    if let Some(c) = job.cli {
        for (k, v) in &c.vars {
            env_vars.retain(|(o, _)| o != k);
            env_vars.push((k.clone(), v.clone()));
        }
    }
    let env_collections = envs.collections(job.env);
    let base = job.file.parent().unwrap_or(job.root);
    // Modules scripts import: from the request file's folder or the
    // project's.
    let allowed = vec![base.to_path_buf(), job.root.to_path_buf()];
    let cx = Cx {
        job,
        file: &file,
        env_vars: &env_vars,
        env_collections: &env_collections,
        base,
        allowed: &allowed,
    };
    let mut failed = false;
    let mut first = true;
    for block in &blocks {
        if out.cancelled() {
            return None;
        }
        failed |= !run_block(out, &cx, block, &mut first)?;
    }
    Some(i32::from(failed))
}

/// What every request of a run shares.
struct Cx<'a> {
    job: &'a Job<'a>,
    file: &'a HttpFile,
    env_vars: &'a [(String, String)],
    env_collections: &'a [(String, Vec<Value>)],
    base: &'a Path,
    allowed: &'a [PathBuf],
}

impl Cx<'_> {
    /// A resolver for an iteration: the environment's values (a
    /// collection's element for this iteration), scripts' globals and
    /// the request's own variables.
    fn resolver(&self, env: Vec<(String, String)>, request: &Map<String, Value>) -> Resolver {
        let g = scripts::globals(self.job.root);
        let mut r = Resolver::new(self.file, env, Resolver::system_env())
            .with_auth_scope(self.auth_scope())
            .with("$projectRoot", self.job.root.display().to_string())
            .with_globals(
                g.vars
                    .iter()
                    .map(|(k, v)| (k.clone(), scripts::as_text(v)))
                    .collect(),
            );
        if let Some(h) = self.job.history {
            r = r.with("$historyFolder", h.display().to_string());
        }
        r.set_request_vars(
            request
                .iter()
                .map(|(k, v)| (k.clone(), scripts::as_text(v)))
                .collect(),
        );
        r
    }

    /// The project's cookie jar, unless the request says
    /// `@no-cookie-jar` (or there's no history folder to keep it in).
    fn jar(&self, block: &RequestBlock) -> Option<PathBuf> {
        if block.directives.no_cookie_jar {
            return None;
        }
        self.job.history.map(|h| h.join(cookies::FILE))
    }

    /// What OAuth 2.0 tokens are kept for: the project and environment.
    fn auth_scope(&self) -> String {
        oauth::scope(self.job.root, self.job.env)
    }

    /// Acquire (or refresh) the token a `$auth.token(…)` name asks for.
    fn auth_token(&self, out: &TaskOut, resolver: &Resolver, name: &str) -> Result<String, String> {
        let Some((id_token, id)) = oauth::reference(name) else {
            return Err(format!("Unresolved variable: {name}"));
        };
        let c = oauth::config(resolver.env_vars(), &id, &|s| resolver.resolve_known(s))?;
        let cancel = out.cancel_flag();
        let say = |s: &str| out.system(s);
        let open = |u: &str| oxide_ui::open_url(u);
        oauth::token(
            &self.auth_scope(),
            &c,
            id_token,
            &oauth::Ctx {
                cancel: &cancel,
                say: &say,
                open: &open,
            },
        )
    }

    /// The scripts of a list, read: the file's shared block first.
    fn sources(&self, list: &[Script]) -> Result<Vec<scripts::Source>, String> {
        let mut out = Vec::new();
        for (s, shared) in self
            .file
            .shared
            .iter()
            .map(|s| (s, true))
            .chain(list.iter().map(|s| (s, false)))
        {
            out.push(match s {
                Script::Inline { text, line, column } => scripts::Source {
                    text: text.clone(),
                    path: self.job.file.to_path_buf(),
                    line: *line as u32 + 1,
                    column: *column as u32 + 1,
                    shared,
                },
                Script::File { path, .. } => {
                    let p = self.base.join(path);
                    let text = std::fs::read_to_string(&p)
                        .map_err(|e| format!("Can't read the script {}: {e}", p.display()))?;
                    scripts::Source {
                        text,
                        path: p,
                        line: 1,
                        column: 1,
                        shared,
                    }
                }
            });
        }
        Ok(out)
    }
}

/// Run a request (once per element of a collection it uses): its
/// pre-request scripts, the request, its response handlers. `Some(ok)`,
/// `None` when stopped.
fn run_block(out: &TaskOut, cx: &Cx, block: &RequestBlock, first: &mut bool) -> Option<bool> {
    let mut ok = true;
    let mut iteration = 0usize;
    let mut total = 1usize;
    let mut collections: Vec<(String, Vec<Value>)> = Vec::new();
    loop {
        if out.cancelled() {
            return None;
        }
        if !std::mem::take(first) {
            out.system("\n###\n\n");
        }
        let template_values: Vec<Value> = collections
            .iter()
            .map(|(_, a)| a.get(iteration).cloned().unwrap_or(Value::Null))
            .collect();
        // Pre-request scripts: they may set the request's variables.
        let mut request_vars = Map::new();
        if !block.pre_scripts.is_empty() {
            let resolver = cx.resolver(cx.env_vars.to_vec(), &request_vars);
            let state = json!({
                "kind": "pre",
                "iteration": iteration,
                "templateValues": template_values,
                "request": request_state(block, &resolver, None),
            });
            match run_scripts(
                out,
                cx,
                &block.pre_scripts,
                state,
                "Pre-request script",
                &block.title(),
            ) {
                ScriptRun::Stopped => return None,
                ScriptRun::Failed => return Some(false),
                ScriptRun::Done(vars, tests_ok) => {
                    request_vars = vars;
                    ok &= tests_ok;
                }
            }
        }
        // Collections the request uses: one request per element.
        let used = used_names(block);
        if iteration == 0 {
            collections = used
                .iter()
                .filter_map(|n| match request_vars.get(n) {
                    Some(Value::Array(a)) => Some((n.clone(), a.clone())),
                    Some(_) => None,
                    None => cx.env_collections.iter().find(|(k, _)| k == n).cloned(),
                })
                .collect();
            total = collections
                .iter()
                .map(|(_, a)| a.len())
                .min()
                .unwrap_or(1)
                .max(1);
            if collections.iter().any(|(_, a)| a.is_empty()) {
                out.system("A collection the request uses is empty: it's sent once, without it.\n");
            }
        }
        let template_values: Vec<Value> = collections
            .iter()
            .map(|(_, a)| a.get(iteration).cloned().unwrap_or(Value::Null))
            .collect();
        let mut env = cx.env_vars.to_vec();
        for (name, values) in &collections {
            let Some(v) = values.get(iteration) else {
                continue;
            };
            if request_vars.contains_key(name) {
                request_vars.insert(name.clone(), v.clone());
            } else {
                match env.iter_mut().find(|(k, _)| k == name) {
                    Some(e) => e.1 = scripts::as_text(v),
                    None => env.push((name.clone(), scripts::as_text(v))),
                }
            }
        }
        if total > 1 {
            out.system(&format!(
                "{} ({} of {total})\n",
                block.title(),
                iteration + 1
            ));
        }
        let mut resolver = cx.resolver(env, &request_vars);
        let mut prepared = prepare(block, cx.file, &resolver, cx.base);
        // OAuth 2.0 tokens it uses that aren't kept: acquired, then the
        // request put together again.
        let wanted = resolver.auth_wanted();
        if !wanted.is_empty() {
            for name in &wanted {
                match cx.auth_token(out, &resolver, name) {
                    Ok(t) => resolver.add(name, t),
                    Err(e) => {
                        if out.cancelled() {
                            return None;
                        }
                        out.err(&format!("{}: {e}\n", block.title()));
                        return Some(false);
                    }
                }
            }
            prepared = prepare(block, cx.file, &resolver, cx.base);
        }
        for note in resolver.take_notes() {
            out.system(&format!("{note}\n"));
        }
        let mut p = match prepared {
            Ok(p) => p,
            Err(e) => {
                out.err(&format!("{}: {e}\n", block.title()));
                return Some(false);
            }
        };
        // Headers scripts set for every request (`client.global.headers`),
        // unless the request sets its own.
        for (k, v) in scripts::globals(cx.job.root).headers {
            if p.header(&k).is_none() {
                p.headers.push((k, v));
            }
        }
        // The environment's client certificate and checking.
        match ssl::from_env(resolver.env_vars(), &[cx.base, cx.job.root]) {
            Ok(s) => {
                p.client_cert = s.client_cert;
                p.insecure = s.insecure;
            }
            Err(e) => {
                out.err(&format!("{}: {e}\n", block.title()));
                return Some(false);
            }
        }
        // The command line's options.
        if let Some(c) = cx.job.cli {
            p.insecure |= c.insecure;
            if c.docker {
                p.url = docker_url(&p.url);
            }
            if let Some(t) = c.connect_timeout
                && block.directives.connection_timeout.is_none()
            {
                p.connection_timeout = t;
            }
            if let Some(t) = c.timeout
                && block.directives.timeout.is_none()
            {
                p.timeout = t;
            }
        }
        // Cookies kept for the site, after the request's own.
        let jar = cx.jar(block);
        if let Some(j) = &jar
            && let Some(c) =
                cookies::with_jar(j, |jar| (jar.header_for(&p.url, cookies::now()), false))
        {
            match p
                .headers
                .iter_mut()
                .find(|(k, _)| k.eq_ignore_ascii_case("cookie"))
            {
                Some(h) => h.1 = format!("{}; {c}", h.1),
                None => p.headers.push(("Cookie".into(), c)),
            }
        }
        // `@delay`: waited, Stop ending it.
        if let Some(d) = block.directives.delay {
            let until = std::time::Instant::now() + d;
            while std::time::Instant::now() < until {
                if out.cancelled() {
                    return None;
                }
                std::thread::sleep(
                    std::time::Duration::from_millis(20).min(until - std::time::Instant::now()),
                );
            }
        }
        // WebSocket requests and GraphQL subscriptions talk until the
        // server closes or Stop; GraphQL over HTTP is a POST of its JSON.
        let stream = match p.method.as_str() {
            "WEBSOCKET" => Some(false),
            "GRAPHQL" if crate::streams::graphql_over_ws(&p) => Some(true),
            "GRAPHQL" => {
                crate::streams::graphql_post(&mut p);
                None
            }
            _ => None,
        };
        if let Some(graphql) = stream {
            out.styled(&format!("{} {}", block.method, p.url), "http");
            out.out("\n\n");
            let r = if graphql {
                crate::streams::graphql_ws(out, &p)?
            } else {
                crate::streams::websocket(out, &p)?
            };
            ok &= r;
            iteration += 1;
            if iteration >= total {
                return Some(ok);
            }
            continue;
        }
        out.styled(&format!("{} {}", p.method, p.url), "http");
        out.out("\n\n");
        // Stop returns at once, mid-request too; nothing is written for
        // a request stopped.
        let ex = match send_cancellable(&p, &out.cancel_flag()) {
            None => return None,
            Some(Err(e)) => {
                out.err(&format!("{e}\n"));
                return Some(false);
            }
            Some(Ok(ex)) => ex,
        };
        if out.cancelled() {
            return None;
        }
        if let Some(j) = &jar {
            let set: Vec<&str> = ex
                .headers
                .iter()
                .filter(|(k, _)| k.eq_ignore_ascii_case("set-cookie"))
                .map(|(_, v)| v.as_str())
                .collect();
            if !set.is_empty() {
                cookies::with_jar(j, |jar| ((), jar.store(&ex.url, &set, cookies::now())));
            }
        }
        show(out, cx.job, block, &ex);
        if !block.handlers.is_empty() {
            let state = json!({
                "kind": "handler",
                "iteration": iteration,
                "templateValues": template_values,
                "variables": request_vars,
                "request": request_state(block, &resolver, Some(&p)),
                "response": response_state(&ex),
            });
            match run_scripts(
                out,
                cx,
                &block.handlers,
                state,
                "Response handler",
                &block.title(),
            ) {
                ScriptRun::Stopped => return None,
                ScriptRun::Failed => ok = false,
                ScriptRun::Done(_, tests_ok) => ok &= tests_ok,
            }
        }
        iteration += 1;
        if iteration >= total {
            return Some(ok);
        }
    }
}

/// A URL with `localhost` (or a loopback address) as Docker's name for
/// the machine it runs on (`oxide http --docker-mode`).
pub fn docker_url(url: &str) -> String {
    let Some((scheme, rest)) = url.split_once("://") else {
        return url.to_string();
    };
    for h in ["localhost", "127.0.0.1", "[::1]"] {
        if let Some(after) = rest.strip_prefix(h)
            && (after.is_empty() || after.starts_with([':', '/', '?', '#']))
        {
            return format!("{scheme}://host.docker.internal{after}");
        }
    }
    url.to_string()
}

/// How a request's scripts ended.
enum ScriptRun {
    /// The request's variables they left, and whether their tests passed.
    Done(Map<String, Value>, bool),
    /// An error stopped them (said in the console).
    Failed,
    Stopped,
}

/// Run `list` (with the file's shared block) with `state`, its globals
/// and environment added; show what they logged, their errors and tests;
/// keep the globals they left.
fn run_scripts(
    out: &TaskOut,
    cx: &Cx,
    list: &[Script],
    mut state: Value,
    heading: &str,
    request: &str,
) -> ScriptRun {
    let sources = match cx.sources(list) {
        Ok(s) => s,
        Err(e) => {
            out.err(&format!("{e}\n"));
            return ScriptRun::Failed;
        }
    };
    let g = scripts::globals(cx.job.root);
    state["globals"] = Value::Object(g.vars.clone());
    state["globalHeaders"] = json!(g.headers);
    state["environment"] = Value::Object(
        cx.env_vars
            .iter()
            .map(|(k, v)| (k.clone(), Value::String(v.clone())))
            .collect(),
    );
    if state.get("variables").is_none() {
        state["variables"] = json!({});
    }
    let (tx, rx) = std::sync::mpsc::channel();
    let allowed = cx.allowed.to_vec();
    let spawned = std::thread::Builder::new()
        .name("http script".into())
        .spawn(move || {
            let _ = tx.send(scripts::run(&sources, state, &allowed));
        });
    if let Err(e) = spawned {
        out.err(&format!("{e}\n"));
        return ScriptRun::Failed;
    }
    // Stop returns at once; the script ends within its deadline.
    let result = loop {
        if out.cancelled() {
            return ScriptRun::Stopped;
        }
        match rx.recv_timeout(std::time::Duration::from_millis(25)) {
            Ok(r) => break r,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                break Err("The script's thread ended".to_string());
            }
        }
    };
    let o = match result {
        Ok(o) => o,
        Err(e) => {
            out.system(&format!("\n{heading}:\n"));
            out.err(&format!("{e}\n"));
            return ScriptRun::Failed;
        }
    };
    scripts::set_globals(
        cx.job.root,
        scripts::Globals {
            vars: o.globals.clone(),
            headers: o.global_headers.clone(),
        },
    );
    let mut tests_ok = true;
    let shows = o
        .events
        .iter()
        .any(|e| !matches!(e, scripts::Event::Test(_)) || !cx.job.tests);
    if shows {
        out.system(&format!("\n{heading}:\n"));
    }
    for e in &o.events {
        match e {
            scripts::Event::Log(t) => {
                out.out(t);
                out.out("\n");
            }
            scripts::Event::Error(e) => out.err(&format!("{}\n", describe_error(e))),
            scripts::Event::Test(t) => {
                tests_ok &= t.passed;
                if cx.job.tests {
                    out.out(&test_line(request, t));
                } else if t.passed {
                    out.system(&format!("Test '{}' passed\n", t.name));
                } else {
                    out.err(&format!(
                        "Test '{}' failed: {}\n",
                        t.name,
                        t.message.as_deref().unwrap_or("")
                    ));
                }
            }
        }
    }
    if o.error.is_some() {
        return ScriptRun::Failed;
    }
    ScriptRun::Done(o.variables, tests_ok)
}

fn describe_error(e: &scripts::ScriptError) -> String {
    match (&e.path, e.line) {
        (Some(p), Some(l)) => {
            let name = Path::new(p)
                .file_name()
                .map_or_else(|| p.clone(), |n| n.to_string_lossy().into_owned());
            format!("{} ({name}:{l})", e.message)
        }
        _ => e.message.clone(),
    }
}

/// The variables a request names (its URL, headers and body).
fn used_names(block: &RequestBlock) -> Vec<String> {
    let mut text = block.url.clone();
    for (k, v) in &block.headers {
        text.push_str(k);
        text.push_str(v);
    }
    for part in &block.body {
        match part {
            BodyPart::Text(t) => text.push_str(t),
            BodyPart::File { path, .. } => text.push_str(path),
        }
    }
    Resolver::names_in(&text)
}

/// `request` as scripts read it: as written, and with what's known
/// substituted (before it's sent); or as it was sent (`p`).
fn request_state(block: &RequestBlock, r: &Resolver, p: Option<&Prepared>) -> Value {
    let body_raw: Option<String> = (!block.body.is_empty()).then(|| {
        block
            .body
            .iter()
            .map(|b| match b {
                BodyPart::Text(t) => t.clone(),
                BodyPart::File { path, substitute } => {
                    format!("{} {path}", if *substitute { "<@" } else { "<" })
                }
            })
            .collect::<Vec<_>>()
            .join("\n")
    });
    match p {
        None => json!({
            "method": block.method,
            "urlRaw": block.url,
            "url": r.resolve_known(&block.url),
            "headers": block.headers.iter().map(|(k, v)| json!({
                "name": k, "raw": v, "value": r.resolve_known(v),
            })).collect::<Vec<_>>(),
            "bodyRaw": body_raw,
            "body": body_raw.as_deref().map(|b| r.resolve_known(b)),
        }),
        Some(p) => json!({
            "method": p.method,
            "urlRaw": block.url,
            "url": p.url,
            "headers": p.headers.iter().map(|(k, v)| json!({
                "name": k,
                "raw": block.headers.iter().find(|(n, _)| n == k).map_or(v.as_str(), |(_, raw)| raw.as_str()),
                "value": v,
            })).collect::<Vec<_>>(),
            "bodyRaw": body_raw,
            "body": p.body.as_ref().map(|b| String::from_utf8_lossy(b).into_owned()),
        }),
    }
}

/// `response` as scripts read it: its body JSON (parsed by the script's
/// side), XML (a DOM document), a stream (Server-Sent Events, NDJSON) or
/// text, as IntelliJ hands it over by its content type.
fn response_state(ex: &Exchange) -> Value {
    let ct = ex.content_type.as_deref().unwrap_or("");
    let mut parts = ct.split(';');
    let mime = parts.next().unwrap_or("").trim().to_ascii_lowercase();
    let charset = parts.find_map(|p| {
        let (k, v) = p.split_once('=')?;
        k.trim()
            .eq_ignore_ascii_case("charset")
            .then(|| v.trim().trim_matches('"').to_string())
    });
    let kind = if mime == "application/json" || mime.ends_with("+json") {
        "json"
    } else if mime == "application/xml" || mime == "text/xml" || mime.ends_with("+xml") {
        "xml"
    } else if mime == "text/event-stream" {
        "sse"
    } else if matches!(
        mime.as_str(),
        "application/x-ndjson"
            | "application/stream+json"
            | "application/jsonl"
            | "application/x-jsonlines"
    ) {
        "ndjson"
    } else {
        "text"
    };
    json!({
        "status": ex.status,
        "headers": ex.headers.iter().map(|(k, v)| json!([k, v])).collect::<Vec<_>>(),
        "contentType": { "mimeType": (!mime.is_empty()).then_some(mime.clone()), "charset": charset },
        "body": String::from_utf8_lossy(&ex.body),
        "bodyKind": kind,
    })
}

/// A test's line for the Run window's test tree (`TESTS`, read by
/// [`HttpTests`]).
fn test_line(request: &str, t: &scripts::TestResult) -> String {
    let v = json!({
        "request": request,
        "name": t.name,
        "passed": t.passed,
        "message": t.message,
        "at": t.at,
        "failedAt": t.failed_at,
    });
    format!("{TEST_MARK}{v}\n")
}

/// Marks a test's line in a run's output (never shown).
const TEST_MARK: &str = "\u{1}oxide-http-test ";
/// Between a test's request and its name in the tree's names.
const SEP: char = '\u{1f}';

/// Reads an HTTP run's tests (D-830): a node per request, its tests
/// under it, each knowing its `client.test` line.
#[derive(Default)]
pub struct HttpTests {
    places: HashMap<String, (PathBuf, usize)>,
}

impl TestOutput for HttpTests {
    fn line(&mut self, line: &str) -> Option<Vec<TestEvent>> {
        let v: Value = serde_json::from_str(line.strip_prefix(TEST_MARK)?).ok()?;
        let name = format!(
            "{}{SEP}{}",
            v["request"].as_str().unwrap_or(""),
            v["name"].as_str().unwrap_or("")
        );
        if let (Some(p), Some(l)) = (v["at"][0].as_str(), v["at"][1].as_u64()) {
            self.places.insert(
                name.clone(),
                (PathBuf::from(p), (l as usize).saturating_sub(1)),
            );
        }
        let mut events = vec![TestEvent::Started(name.clone())];
        if v["passed"].as_bool().unwrap_or(false) {
            events.push(TestEvent::Passed {
                name,
                secs: None,
                output: String::new(),
            });
        } else {
            let mut output = format!("{}\n", v["message"].as_str().unwrap_or("Failed"));
            if let (Some(p), Some(l)) = (v["failedAt"][0].as_str(), v["failedAt"][1].as_u64()) {
                output.push_str(&format!("\tat {p}:{l}\n"));
            }
            events.push(TestEvent::Failed {
                name,
                secs: None,
                output,
            });
        }
        Some(events)
    }

    fn failure(&self, _name: &str, output: &str, _cwd: &Path) -> Option<Failure> {
        let message = output.lines().next().unwrap_or("").to_string();
        let at = output.lines().find_map(|l| {
            let (p, line) = l.trim().strip_prefix("at ")?.rsplit_once(':')?;
            Some((p.to_string(), line.parse().ok()?, 1))
        });
        Some(Failure {
            at,
            message,
            ..Default::default()
        })
    }

    fn segments(&self, name: &str) -> Vec<String> {
        name.split(SEP).map(str::to_string).collect()
    }

    fn location(&self, name: &str) -> Option<(PathBuf, usize)> {
        self.places.get(name).cloned()
    }
}

/// Whether a configuration's run reports tests (its file is named in
/// full: the ▶'s and Run All's are).
fn tests_in(v: &Values) -> bool {
    let file = v.get(FILE).map(|f| f.trim()).unwrap_or("");
    Path::new(file).is_absolute()
        && has_tests(Path::new(file), v.get(REQUEST).map_or("", String::as_str))
}

/// Whether running `request` (empty: all) of `file` reports tests: a
/// request with a response handler (its tests show in a tree, as
/// IntelliJ's Tests tab).
pub fn has_tests(file: &Path, request: &str) -> bool {
    let Ok(text) = std::fs::read_to_string(file) else {
        return false;
    };
    let f = parse(&text);
    let base = file.parent().unwrap_or(Path::new(""));
    let tests_in = |s: &Script| match s {
        Script::Inline { text, .. } => text.contains("client.test"),
        Script::File { path, .. } => {
            std::fs::read_to_string(base.join(path)).is_ok_and(|t| t.contains("client.test"))
        }
    };
    f.requests
        .iter()
        .filter(|r| request.is_empty() || r.title() == request)
        .any(|r| r.handlers.iter().chain(&r.pre_scripts).any(tests_in))
}

/// How much of a response's body the Run window shows (D-838); the
/// response file holds all of it.
pub const SHOWN_MAX: usize = 1 << 20;

/// An answer, as IntelliJ shows it.
fn show(out: &TaskOut, job: &Job, block: &RequestBlock, ex: &Exchange) {
    let mut head = format!("{} {} {}", ex.version, ex.status, ex.reason)
        .trim_end()
        .to_string();
    for (k, v) in &ex.headers {
        head.push_str(&format!("\n{k}: {v}"));
    }
    out.styled(&head, "http");
    out.out("\n\n");
    let kind = format::kind(ex.content_type.as_deref(), &ex.body);
    // A big body shows its first part (D-838): all of it is in the
    // response file.
    let shown = |text: &str| -> (String, bool) {
        if text.len() <= SHOWN_MAX {
            return (text.to_string(), false);
        }
        let mut end = SHOWN_MAX;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        let end = text[..end].rfind('\n').unwrap_or(end);
        (text[..end].to_string(), true)
    };
    let cut = match kind {
        BodyKind::Binary => {
            out.system(&format!(
                "(binary, {})\n",
                format::size(ex.body.len() as u64)
            ));
            false
        }
        _ if ex.body.is_empty() => {
            out.system("<Response body is empty>\n");
            false
        }
        BodyKind::Text => {
            let (text, cut) = shown(&String::from_utf8_lossy(&ex.body));
            out.out(&text);
            out.out("\n");
            cut
        }
        k => {
            let body = format::pretty(k, &String::from_utf8_lossy(&ex.body));
            let (text, cut) = shown(body.trim_end());
            out.styled(&text, format::extension(k));
            out.out("\n");
            cut
        }
    };
    if cut {
        out.system(&format!(
            "…\nThe response is {}: its first {} are shown. All of it is in the response file.\n",
            format::size(ex.body.len() as u64),
            format::size(SHOWN_MAX as u64)
        ));
    }
    // `>> file`: the body written there too.
    if let Some(target) = &ex.request.redirect {
        match write_redirect(target, &ex.body) {
            Ok(p) => {
                out.system("\nRedirecting output to ");
                out.link(&p.display().to_string(), &format!("open:{}", p.display()));
                out.system("\n");
            }
            Err(e) => out.err(&format!("\nCouldn't write {}: {e}\n", target.0.display())),
        }
    }
    // The history, unless `@no-log`.
    if !ex.request.no_log
        && let Some(dir) = job.history
    {
        let now = Stamp::now(oxide_ui::local_utc_offset());
        match history::save_response(dir, ex, now) {
            Ok(name) => {
                let _ = history::append_log(dir, ex, Some(&name), now);
                out.system("\nResponse file saved.\n");
                out.link(
                    &format!("> {name}"),
                    &format!("open:{}", dir.join(&name).display()),
                );
                out.system("\n");
                if job.scratch {
                    let index = block.index;
                    out.edit(job.file.to_path_buf(), move |text| {
                        history::insert_ref(text, index, &name)
                    });
                }
            }
            Err(e) => out.err(&format!("\nCouldn't save the response: {e}\n")),
        }
    }
    out.system(&format!(
        "\n{}\n",
        format::summary(ex.status, &ex.reason, ex.elapsed, ex.body.len() as u64)
    ));
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxide_workbench::console::Chunk;
    use std::io::{BufRead, BufReader, Read, Write};

    /// A server answering every request with the same JSON.
    fn serve(body: &'static str) -> String {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", l.local_addr().unwrap());
        std::thread::spawn(move || {
            for c in l.incoming() {
                let Ok(mut c) = c else { continue };
                let mut r = BufReader::new(c.try_clone().unwrap());
                let mut len = 0usize;
                loop {
                    let mut line = String::new();
                    if r.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                        break;
                    }
                    if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        len = v.trim().parse().unwrap_or(0);
                    }
                }
                let mut b = vec![0u8; len];
                let _ = r.read_exact(&mut b);
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = c.write_all(resp.as_bytes());
            }
        });
        base
    }

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "oxide-http-run-{name}-{}",
            format!("{}-{:?}", std::process::id(), std::thread::current().id())
                .replace(|c: char| !c.is_ascii_digit(), "")
        ));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// A request run end to end against a local server: shown as
    /// IntelliJ shows it (the request, the status and headers, the body
    /// formatted as JSON, the response file's link, the summary), kept in
    /// the history, and referenced under the request in a scratch.
    #[test]
    fn a_request_runs_and_is_kept() {
        let base = serve("{\"a\":1,\"b\":[true]}");
        let dir = tmp("e2e");
        let history = dir.join("history");
        let file = dir.join("scratch.http");
        let text =
            format!("@host = {base}\n\n### One\nGET {{{{host}}}}/x\nAccept: application/json\n");
        std::fs::write(&file, &text).unwrap();
        let (out, rx) = TaskOut::channel();
        let code = run(
            &out,
            &Job {
                file: &file,
                request: "One",
                env: None,
                root: &dir,
                history: Some(&history),
                scratch: true,
                tests: false,
                env_chosen: false,
                cli: None,
            },
        );
        assert_eq!(code, Some(0));
        let chunks: Vec<Chunk> = rx.try_iter().collect();
        let styled: Vec<(String, String)> = chunks
            .iter()
            .filter_map(|c| match c {
                Chunk::Styled(t, e) => Some((t.clone(), e.clone())),
                _ => None,
            })
            .collect();
        assert_eq!(styled[0], (format!("GET {base}/x"), "http".into()));
        assert!(
            styled[1]
                .0
                .starts_with("HTTP/1.1 200 OK\nContent-Type: application/json"),
            "{styled:?}"
        );
        assert_eq!(
            styled[2],
            (
                "{\n  \"a\": 1,\n  \"b\": [\n    true\n  ]\n}".into(),
                "json".into()
            )
        );
        let link = chunks
            .iter()
            .find_map(|c| match c {
                Chunk::Link(t, target) => Some((t.clone(), target.clone())),
                _ => None,
            })
            .unwrap();
        assert!(
            link.0.starts_with("> ") && link.0.ends_with(".200.json"),
            "{link:?}"
        );
        let saved = PathBuf::from(link.1.strip_prefix("open:").unwrap());
        assert_eq!(
            std::fs::read_to_string(&saved).unwrap(),
            "{\"a\":1,\"b\":[true]}"
        );
        assert!(history.join(crate::client::history::LOG_FILE).is_file());
        let edit = chunks
            .iter()
            .find_map(|c| match c {
                Chunk::Edit(p, f) => Some((p.clone(), f.clone())),
                _ => None,
            })
            .unwrap();
        assert_eq!(edit.0, file);
        let (r, ins) = (edit.1.0)(&text).unwrap();
        let mut after = text.clone();
        after.replace_range(r, &ins);
        assert!(
            after.contains(&format!("\n{}", link.0.replace("> ", "<> "))),
            "{after}"
        );
        let system: String = chunks
            .iter()
            .filter_map(|c| match c {
                Chunk::System(s) => Some(s.as_str()),
                _ => None,
            })
            .collect();
        assert!(system.contains("Response file saved."), "{system}");
        assert!(
            system.contains("Response code: 200 (OK); Time: "),
            "{system}"
        );
        // A missing environment, a missing request: errors, no request.
        let (out, rx) = TaskOut::channel();
        let job = Job {
            file: &file,
            request: "Nope",
            env: None,
            root: &dir,
            history: None,
            scratch: false,
            tests: false,
            env_chosen: false,
            cli: None,
        };
        assert_eq!(run(&out, &job), Some(1));
        assert!(rx.try_iter().any(|c| matches!(c, Chunk::Err(_))));
        let (out, _) = TaskOut::channel();
        let job = Job {
            env: Some("prod"),
            request: "",
            ..job
        };
        assert_eq!(run(&out, &job), Some(1));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The crate's tests write nothing to the real data folder: this
    /// binary's tests run again with a scratch `HOME`, which must stay
    /// empty (making a configuration made the scratches folder there).
    #[test]
    fn tests_leave_the_data_folder_alone() {
        if std::env::var_os("OXIDE_HTTP_TEST_HOME").is_some() {
            return;
        }
        let home = tmp("home");
        let st = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--test-threads=1", "run::tests::requests_have"])
            .env("HOME", &home)
            .env("APPDATA", &home)
            .env("OXIDE_HTTP_TEST_HOME", "1")
            .env_remove("OXIDE_STATE_DIR")
            .env_remove("XDG_DATA_HOME")
            .output()
            .unwrap();
        assert!(
            st.status.success(),
            "{}",
            String::from_utf8_lossy(&st.stdout)
        );
        let made: Vec<_> = std::fs::read_dir(&home)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .collect();
        assert!(made.is_empty(), "{made:?}");
        let _ = std::fs::remove_dir_all(&home);
    }

    /// Stop ends a run whose server trickles its answer, at once, and
    /// nothing of the request is written (no history, no `>>` file, no
    /// reference in the scratch).
    #[test]
    fn stop_ends_a_request_in_flight_and_writes_nothing() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", l.local_addr().unwrap());
        std::thread::spawn(move || {
            for c in l.incoming() {
                let Ok(mut c) = c else { continue };
                std::thread::spawn(move || {
                    let _ = c.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 1000\r\n\r\n");
                    for _ in 0..1000 {
                        if c.write_all(b"x").is_err() {
                            return;
                        }
                        std::thread::sleep(std::time::Duration::from_millis(100));
                    }
                });
            }
        });
        let dir = tmp("stop");
        let history = dir.join("history");
        let file = dir.join("scratch.http");
        std::fs::write(&file, format!("GET {base}/slow\n\n>> out.txt\n")).unwrap();
        let (out, rx) = TaskOut::channel();
        let flag = out.cancel_flag();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(300));
            flag.store(true, std::sync::atomic::Ordering::Release);
        });
        let t = std::time::Instant::now();
        let code = run(
            &out,
            &Job {
                file: &file,
                request: "",
                env: None,
                root: &dir,
                history: Some(&history),
                scratch: true,
                tests: false,
                env_chosen: false,
                cli: None,
            },
        );
        assert_eq!(code, None);
        assert!(
            t.elapsed() < std::time::Duration::from_secs(3),
            "{:?}",
            t.elapsed()
        );
        assert!(!history.exists());
        assert!(!dir.join("out.txt").exists());
        assert!(!rx.try_iter().any(|c| matches!(c, Chunk::Edit(..))));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A big response (3.5 MB of JSON) is shown in part, with a note;
    /// its highlighting is worked out off the UI thread and applied to
    /// the console's lines, and a theme change maps the kept layers to
    /// colours again without parsing.
    #[test]
    fn big_responses_are_cut_and_highlighted_elsewhere() {
        let item = "{\"id\": 12345, \"name\": \"something long enough\", \"ok\": true},";
        let body: &'static str =
            Box::leak(format!("[{}{{}}]", item.repeat(3_500_000 / item.len())).into_boxed_str());
        let base = serve(body);
        let dir = tmp("big");
        let file = dir.join("big.http");
        std::fs::write(&file, format!("GET {base}/big\n")).unwrap();
        let (out, rx) = TaskOut::channel();
        let t = std::time::Instant::now();
        let job = Job {
            file: &file,
            request: "",
            env: None,
            root: &dir,
            history: None,
            scratch: false,
            tests: false,
            env_chosen: false,
            cli: None,
        };
        assert_eq!(run(&out, &job), Some(0));
        let chunks: Vec<Chunk> = rx.try_iter().collect();
        let styled = chunks
            .iter()
            .find_map(|c| match c {
                Chunk::Styled(t, e) if e == "json" => Some(t.clone()),
                _ => None,
            })
            .unwrap();
        assert!(styled.len() <= SHOWN_MAX && styled.len() > SHOWN_MAX - 200);
        let system: String = chunks
            .iter()
            .filter_map(|c| match c {
                Chunk::System(s) => Some(s.as_str()),
                _ => None,
            })
            .collect();
        assert!(system.contains("its first 1.05 MB are shown"), "{system}");
        // The workbench's part: plain at once, colours from the layers.
        let grammar = std::sync::Arc::new(crate::grammar().unwrap());
        let mut doc = oxide_workbench::console::ConsoleDoc::default();
        let region = doc.write_styled_later("GET http://x/y", "http");
        assert!(
            doc.line_colors(0)
                .iter()
                .all(|(_, c)| *c == doc.line_colors(0)[0].1)
        );
        let rope = oxide_syntax::Rope::from_str("GET http://x/y");
        let sdoc = oxide_syntax::SyntaxDoc::new(grammar, &oxide_syntax::Languages::none(), &rope);
        doc.apply_layers(region, sdoc.highlight_layers(&rope, 0..1));
        let colors = doc.line_colors(0);
        assert!(colors.len() > 1, "{colors:?}");
        assert!(
            t.elapsed() < std::time::Duration::from_secs(30),
            "{:?}",
            t.elapsed()
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A server answering with what it was asked: `{"path", "auth"}`.
    fn echo() -> String {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", l.local_addr().unwrap());
        std::thread::spawn(move || {
            for c in l.incoming() {
                let Ok(mut c) = c else { continue };
                let mut r = BufReader::new(c.try_clone().unwrap());
                let mut head = String::new();
                loop {
                    let mut line = String::new();
                    if r.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                        break;
                    }
                    head.push_str(&line);
                }
                let path = head.split(' ').nth(1).unwrap_or("").to_string();
                let auth = head
                    .lines()
                    .find_map(|l| {
                        l.to_ascii_lowercase()
                            .strip_prefix("x-token: ")
                            .map(str::to_string)
                    })
                    .unwrap_or_default();
                let body =
                    serde_json::json!({"path": path, "auth": auth, "token": "t0k"}).to_string();
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = c.write_all(resp.as_bytes());
            }
        });
        base
    }

    /// Scripts end to end (D-830): a pre-request script's variables (a
    /// collection: one request per element), a handler's tests (to the
    /// test tree's reader, with their lines), logs and globals, a global
    /// header and variable used by the next request, and an error.
    #[test]
    fn scripts_run_around_requests() {
        let base = echo();
        let dir = tmp("scripts");
        let file = dir.join("api.http");
        let text = format!(
            "### login\nGET {base}/login\n\n> {{%\n  client.global.set(\"token\", response.body.token);\n  client.global.headers.set(\"X-Token\", response.body.token);\n  client.test(\"logged in\", () => client.assert(response.status === 200));\n%}}\n\n### items\n< {{% request.variables.set(\"id\", [1, 2]) %}}\nGET {base}/items/{{{{id}}}}?t={{{{token}}}}\n\n> {{%\n  client.log(\"item\", request.iteration(), response.body.path, response.body.auth);\n  client.test(\"has auth\", () => {{\n    client.assert(response.body.auth === \"nope\", \"no auth\");\n  }});\n%}}\n\n### broken\nGET {base}/x\n\n> {{% client.log(1); notAFunction(); %}}\n"
        );
        std::fs::write(&file, &text).unwrap();
        assert!(has_tests(&file, ""));
        assert!(!has_tests(&file, "broken"));
        let (out, rx) = TaskOut::channel();
        let code = run(
            &out,
            &Job {
                file: &file,
                request: "",
                env: None,
                root: &dir,
                history: None,
                scratch: false,
                tests: true,
                env_chosen: false,
                cli: None,
            },
        );
        assert_eq!(code, Some(1), "a test failed and a script broke");
        let chunks: Vec<Chunk> = rx.try_iter().collect();
        let outs: String = chunks
            .iter()
            .filter_map(|c| match c {
                Chunk::Out(b) => Some(String::from_utf8_lossy(b).into_owned()),
                _ => None,
            })
            .collect();
        let styled: Vec<String> = chunks
            .iter()
            .filter_map(|c| match c {
                Chunk::Styled(t, e) if e == "http" && !t.starts_with("HTTP/") => Some(t.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(
            styled,
            [
                format!("GET {base}/login"),
                format!("GET {base}/items/1?t=t0k"),
                format!("GET {base}/items/2?t=t0k"),
                format!("GET {base}/x"),
            ]
        );
        assert!(outs.contains("item 0 /items/1?t=t0k t0k\n"), "{outs}");
        assert!(outs.contains("item 1 /items/2?t=t0k t0k\n"), "{outs}");
        let errs: String = chunks
            .iter()
            .filter_map(|c| match c {
                Chunk::Err(b) => Some(String::from_utf8_lossy(b).into_owned()),
                _ => None,
            })
            .collect();
        assert!(
            errs.contains("notAFunction is not defined (api.http:"),
            "{errs}"
        );
        // The tests, as the tree reads them.
        let mut reader = HttpTests::default();
        let events: Vec<TestEvent> = outs
            .lines()
            .filter_map(|l| reader.line(l))
            .flatten()
            .collect();
        let passed: Vec<&str> = events
            .iter()
            .filter_map(|e| match e {
                TestEvent::Passed { name, .. } => Some(name.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(passed, ["login\u{1f}logged in"]);
        let failed: Vec<(&str, &str)> = events
            .iter()
            .filter_map(|e| match e {
                TestEvent::Failed { name, output, .. } => Some((name.as_str(), output.as_str())),
                _ => None,
            })
            .collect();
        assert_eq!(failed.len(), 2);
        assert_eq!(failed[0].0, "items\u{1f}has auth");
        assert!(
            failed[0].1.starts_with("AssertionError: no auth\n\tat "),
            "{failed:?}"
        );
        let f = reader.failure(failed[0].0, failed[0].1, &dir).unwrap();
        assert_eq!(f.at.as_ref().map(|a| a.1), Some(17));
        assert_eq!(
            reader.location("login\u{1f}logged in"),
            Some((file.clone(), 6))
        );
        assert_eq!(
            reader.segments("items\u{1f}has auth"),
            ["items", "has auth"]
        );
        // Globals live on for the session.
        assert_eq!(
            scripts::globals(&dir).vars.get("token"),
            Some(&serde_json::json!("t0k"))
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The editor's choice of an environment that's no longer in the
    /// files runs with none, as the toolbar then shows (D-837); one the
    /// configuration names still must exist.
    /// `{{$auth.token("id")}}`: the environment's OAuth 2.0 configuration
    /// (its secret from the private file) acquires a token before the
    /// request, and the next run uses the one kept.
    #[test]
    fn oauth_tokens_are_acquired_then_kept() {
        let base = serve("{\"access_token\":\"T1\",\"expires_in\":3600}");
        let dir = tmp("oauth");
        std::fs::write(
            dir.join("http-client.env.json"),
            format!(
                r#"{{"dev": {{"Security": {{"Auth": {{"api": {{"Type": "OAuth2", "Grant Type": "Client Credentials", "Token URL": "{base}/token", "Client ID": "me"}}}}}}}}}}"#
            ),
        )
        .unwrap();
        std::fs::write(
            dir.join("http-client.private.env.json"),
            r#"{"dev": {"Security": {"Auth": {"api": {"Client Secret": "s"}}}}}"#,
        )
        .unwrap();
        let file = dir.join("a.http");
        std::fs::write(
            &file,
            format!("GET {base}/x\nAuthorization: Bearer {{{{$auth.token(\"api\")}}}}\n"),
        )
        .unwrap();
        let job = Job {
            file: &file,
            request: "",
            env: Some("dev"),
            root: &dir,
            history: None,
            scratch: false,
            tests: false,
            env_chosen: false,
            cli: None,
        };
        let text = |rx: std::sync::mpsc::Receiver<Chunk>| -> String {
            rx.try_iter()
                .map(|c| match c {
                    Chunk::System(s) => s,
                    Chunk::Err(b) => String::from_utf8_lossy(&b).into_owned(),
                    _ => String::new(),
                })
                .collect()
        };
        let (out, rx) = TaskOut::channel();
        assert_eq!(run(&out, &job), Some(0));
        let said = text(rx);
        assert!(
            said.contains("OAuth 2.0 'api': acquiring a token"),
            "{said}"
        );
        let (out, rx) = TaskOut::channel();
        assert_eq!(run(&out, &job), Some(0));
        let said = text(rx);
        assert!(!said.contains("acquiring"), "kept: {said}");
        // The private file's secret joined the public configuration.
        let envs = Environments::load(&file, Some(&dir));
        let c = oauth::config(&envs.vars(Some("dev")), "api", &|s| s.to_string()).unwrap();
        assert_eq!(
            (c.client_id.as_str(), c.client_secret.as_str()),
            ("me", "s")
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A server answering each request with what it was sent: the
    /// method, the `Cookie` header and the body; it sets a cookie.
    fn mirror() -> String {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", l.local_addr().unwrap());
        std::thread::spawn(move || {
            for c in l.incoming() {
                let Ok(mut c) = c else { continue };
                let mut r = BufReader::new(c.try_clone().unwrap());
                let (mut len, mut cookie, mut first) = (0usize, String::new(), String::new());
                loop {
                    let mut line = String::new();
                    if r.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                        break;
                    }
                    if first.is_empty() {
                        first = line.trim().to_string();
                    }
                    let low = line.to_ascii_lowercase();
                    if let Some(v) = low.strip_prefix("content-length:") {
                        len = v.trim().parse().unwrap_or(0);
                    }
                    if low.starts_with("cookie:") {
                        cookie = line[7..].trim().to_string();
                    }
                }
                let mut b = vec![0u8; len];
                let _ = r.read_exact(&mut b);
                let body = format!("{first}|{cookie}|{}", String::from_utf8_lossy(&b));
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nSet-Cookie: s=42; Path=/; Max-Age=600\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = c.write_all(resp.as_bytes());
            }
        });
        base
    }

    fn all_text(rx: std::sync::mpsc::Receiver<Chunk>) -> String {
        rx.try_iter()
            .map(|c| match c {
                Chunk::System(s) => s,
                Chunk::Styled(s, _) => s,
                Chunk::Out(b) | Chunk::Err(b) => String::from_utf8_lossy(&b).into_owned(),
                _ => String::new(),
            })
            .collect()
    }

    /// Cookies a server set are sent back on the next run (not with
    /// `@no-cookie-jar`); `@delay` waits; GraphQL goes as a POST of JSON.
    #[test]
    fn cookies_delay_and_graphql() {
        let base = mirror();
        let dir = tmp("cookies");
        let history = dir.join("history");
        let file = dir.join("a.http");
        std::fs::write(
            &file,
            format!("### one\nGET {base}/a\n\n### two\n# @delay 150\nGET {base}/b\n\n### three\n# @no-cookie-jar\nGET {base}/c\n\n### gql\nGRAPHQL {base}/graphql\n\nquery {{ me {{ name }} }}\n\n{{\"x\": 1}}\n"),
        )
        .unwrap();
        let job = Job {
            file: &file,
            request: "",
            env: None,
            root: &dir,
            history: Some(&history),
            scratch: false,
            tests: false,
            env_chosen: false,
            cli: None,
        };
        let (out, rx) = TaskOut::channel();
        let start = std::time::Instant::now();
        assert_eq!(run(&out, &job), Some(0));
        assert!(start.elapsed() >= std::time::Duration::from_millis(150));
        let text = all_text(rx);
        assert!(text.contains("GET /a HTTP/1.1||"), "{text}");
        assert!(text.contains("GET /b HTTP/1.1|s=42|"), "{text}");
        assert!(text.contains("GET /c HTTP/1.1||"), "{text}");
        assert!(text.contains("POST /graphql HTTP/1.1|s=42|"), "{text}");
        assert!(
            text.contains("\"query\": \"query { me { name } }\""),
            "{text}"
        );
        assert!(text.contains("\"x\": 1"), "{text}");
        // Kept in the history folder.
        let jar = std::fs::read_to_string(history.join(crate::client::cookies::FILE)).unwrap();
        assert!(jar.contains("\ts\t42\t"), "{jar}");
        crate::client::cookies::clear(&history.join(crate::client::cookies::FILE));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A WEBSOCKET request: its messages sent (the second after the
    /// server's), what comes back shown, until the server closes.
    #[test]
    fn websocket_requests_talk() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("ws://{}/ws", l.local_addr().unwrap());
        std::thread::spawn(move || {
            let (s, _) = l.accept().unwrap();
            let mut ws = tungstenite::accept(s).unwrap();
            let mut n = 0;
            while let Ok(m) = ws.read() {
                if let tungstenite::Message::Text(t) = m {
                    n += 1;
                    ws.send(tungstenite::Message::text(format!("got {t}")))
                        .unwrap();
                    if n == 2 {
                        let _ = ws.close(None);
                        let _ = ws.flush();
                        break;
                    }
                }
            }
        });
        let dir = tmp("ws");
        let file = dir.join("a.http");
        std::fs::write(
            &file,
            format!("WEBSOCKET {url}\n\n===\n{{\"a\": 1}}\n=== wait-for-server\nsecond\n"),
        )
        .unwrap();
        let job = Job {
            file: &file,
            request: "",
            env: None,
            root: &dir,
            history: None,
            scratch: false,
            tests: false,
            env_chosen: false,
            cli: None,
        };
        let (out, rx) = TaskOut::channel();
        assert_eq!(run(&out, &job), Some(0));
        let text = all_text(rx);
        let sent = text.find("→ {\"a\": 1}").expect(&text);
        let got = text.find("got {\"a\": 1}").expect(&text);
        let second = text.find("→ second").expect(&text);
        assert!(sent < got && got < second, "{text}");
        assert!(text.contains("got second"), "{text}");
        assert!(text.contains("The server closed the connection"), "{text}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn docker_urls() {
        assert_eq!(
            docker_url("http://localhost:8080/a"),
            "http://host.docker.internal:8080/a"
        );
        assert_eq!(
            docker_url("https://127.0.0.1/x"),
            "https://host.docker.internal/x"
        );
        assert_eq!(
            docker_url("http://localhost.example.org/"),
            "http://localhost.example.org/"
        );
        assert_eq!(
            docker_url("http://api.org/localhost"),
            "http://api.org/localhost"
        );
    }

    #[test]
    fn a_vanished_choice_runs_with_no_environment() {
        let base = serve("{}");
        let dir = tmp("vanished");
        let file = dir.join("a.http");
        std::fs::write(&file, format!("GET {base}/x\n")).unwrap();
        let job = Job {
            file: &file,
            request: "",
            env: Some("gone"),
            root: &dir,
            history: None,
            scratch: false,
            tests: false,
            env_chosen: true,
            cli: None,
        };
        let (out, rx) = TaskOut::channel();
        assert_eq!(run(&out, &job), Some(0));
        let system: String = rx
            .try_iter()
            .filter_map(|c| match c {
                Chunk::System(s) => Some(s),
                _ => None,
            })
            .collect();
        assert!(
            system.contains("'gone', isn't in the environment files"),
            "{system}"
        );
        let (out, _) = TaskOut::channel();
        assert_eq!(
            run(
                &out,
                &Job {
                    env_chosen: false,
                    cli: None,
                    ..job
                }
            ),
            Some(1)
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn requests_have_runnables_and_names() {
        let text = "### Get one\nGET http://x/1\n\n###\nPOST http://x/2\n";
        let r = runnables(Path::new("/p/api.http"), text);
        assert_eq!(r.len(), 2);
        assert_eq!(r[0].line, 1);
        assert_eq!(
            r[0].kind,
            RunnableKind::Entry {
                name: "Get one".into()
            }
        );
        assert_eq!(
            config_name(Path::new("/p/api.http"), "Get one"),
            "api | Get one"
        );
        assert_eq!(config_name(Path::new("/p/api.http"), ""), "All in api.http");
        let t = config_type();
        let (from, f) = t.runnables.as_ref().unwrap();
        assert_eq!(*from, "http");
        let (name, v) = f(Path::new("/p/api.http"), &r[1]).unwrap();
        assert_eq!(name, "api | #2");
        assert_eq!(v[REQUEST], "#2");
        let cmd = (t.command)(Path::new("/p"), &v).unwrap();
        assert!(cmd.task.is_some());
    }
}
