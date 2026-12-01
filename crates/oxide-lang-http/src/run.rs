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

use oxide_workbench::console::{RunTask, TaskOut};
use oxide_workbench::language::{Runnable, RunnableKind};
use oxide_workbench::profile::RunConfig;
use oxide_workbench::run_configs::{ConfigField, ConfigType, FieldKind, Values};

use crate::client::env::Environments;
use crate::client::exec::{Exchange, prepare, send, write_redirect};
use crate::client::format::{self, BodyKind};
use crate::client::history::{self, Stamp};
use crate::client::parse::{RequestBlock, parse};
use crate::client::vars::Resolver;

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
    DIR.get_or_init(oxide_workbench::state::scratches_dir)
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
        tests: None,
        for_tests: None,
        test_id: None,
        destination: None,
        build: None,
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
    let env = match v.get(ENVIRONMENT).map(|e| e.trim()).unwrap_or("") {
        "" => crate::editor::chosen_env_in(&file, root),
        e if e == crate::editor::NO_ENV => None,
        e => Some(e.to_string()),
    };
    let root = root.to_path_buf();
    let history = history_dir(&root);
    let scratch = is_scratch(&file);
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
    if let Some(e) = job.env
        && !envs.names().iter().any(|n| n == e)
    {
        out.err(&format!(
            "Environment '{e}' isn't defined in http-client.env.json or http-client.private.env.json\n"
        ));
        return Some(1);
    }
    let mut resolver = Resolver::new(&file, envs.vars(job.env), Resolver::system_env())
        .with("$projectRoot", job.root.display().to_string());
    if let Some(h) = job.history {
        resolver = resolver.with("$historyFolder", h.display().to_string());
    }
    let base = job.file.parent().unwrap_or(job.root);
    let mut failed = false;
    for (n, block) in blocks.iter().enumerate() {
        if out.cancelled() {
            return None;
        }
        if n > 0 {
            out.system("\n###\n\n");
        }
        if block.has_scripts {
            out.system(
                "This request's scripts (> {% %}, < {% %}) are JavaScript, which OxIDE doesn't run: they were skipped.\n\n",
            );
        }
        let p = match prepare(block, &file, &resolver, base) {
            Ok(p) => p,
            Err(e) => {
                out.err(&format!("{}: {e}\n", block.title()));
                failed = true;
                continue;
            }
        };
        out.styled(&format!("{} {}", p.method, p.url), "http");
        out.out("\n\n");
        match send(&p) {
            Err(e) => {
                out.err(&format!("{e}\n"));
                failed = true;
            }
            Ok(ex) => show(out, job, block, &ex),
        }
    }
    Some(i32::from(failed))
}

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
    match kind {
        BodyKind::Binary => out.system(&format!(
            "(binary, {})\n",
            format::size(ex.body.len() as u64)
        )),
        _ if ex.body.is_empty() => out.system("<Response body is empty>\n"),
        BodyKind::Text => {
            out.out(&String::from_utf8_lossy(&ex.body));
            out.out("\n");
        }
        k => {
            let body = format::pretty(k, &String::from_utf8_lossy(&ex.body));
            out.styled(body.trim_end(), format::extension(k));
            out.out("\n");
        }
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
            format!("{:?}", std::thread::current().id()).replace(|c: char| !c.is_ascii_digit(), "")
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
