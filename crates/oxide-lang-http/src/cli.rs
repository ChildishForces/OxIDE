//! `oxide http` (S26, IntelliJ's HTTP Client CLI, `ijhttp`): request
//! files run without a window, as the editor runs them (environments,
//! variables, scripts and their tests, OAuth 2.0, cookies), for scripts
//! and CI. Output as the Run window shows it (`--log-level VERBOSE`, the
//! default) or one line per request (`BASIC`); `--report` writes a JUnit
//! XML report of the requests and their tests. The exit status is 1 when
//! a request couldn't be sent or a test failed.

use std::path::{Path, PathBuf};
use std::time::Instant;

use oxide_workbench::console::{Chunk, TaskOut};
use oxide_workbench::test_runner::{TestEvent, TestOutput};

use crate::run::{CliOptions, HttpTests, Job, run};

pub const USAGE: &str = "Usage: oxide http [options] FILE…

Runs the requests in .http and .rest files, as the editor runs them.

Options:
  -e, --env NAME                 the environment to use (from http-client.env.json)
      --env-file FILE            an environment file instead of those beside the request file
      --private-env-file FILE    a private environment file, over it
  -V, --env-variables NAME=VALUE a variable (repeatable), over the environment's
  -P, --private-env-variables NAME=VALUE  the same, for secrets
  -L, --log-level LEVEL          BASIC (a line per request) or VERBOSE (all; the default)
  -r, --report [DIR]             write a JUnit XML report into DIR (default: reports)
  -D, --docker-mode              localhost and 127.0.0.1 as host.docker.internal
      --insecure                 don't check servers' certificates
      --connect-timeout SECONDS  to connect (default 30)
      --socket-timeout SECONDS   between packets (default 60)
  -h, --help                     this
";

/// What the command line asks.
#[derive(Debug, Default, PartialEq)]
pub struct Args {
    pub files: Vec<PathBuf>,
    pub env: Option<String>,
    pub env_file: Option<PathBuf>,
    pub private_env_file: Option<PathBuf>,
    pub vars: Vec<(String, String)>,
    pub basic: bool,
    pub report: Option<PathBuf>,
    pub docker: bool,
    pub insecure: bool,
    pub connect_timeout: Option<u64>,
    pub socket_timeout: Option<u64>,
    pub help: bool,
}

pub fn parse_args(args: &[String]) -> Result<Args, String> {
    let mut a = Args::default();
    let mut it = args.iter().peekable();
    let value = |it: &mut std::iter::Peekable<std::slice::Iter<String>>, flag: &str| {
        it.next()
            .cloned()
            .ok_or_else(|| format!("{flag} needs a value"))
    };
    while let Some(arg) = it.next() {
        // `--flag=value` too.
        let (flag, inline) = match arg.split_once('=') {
            Some((f, v)) if f.starts_with("--") => (f.to_string(), Some(v.to_string())),
            _ => (arg.clone(), None),
        };
        let take = |it: &mut std::iter::Peekable<std::slice::Iter<String>>| match &inline {
            Some(v) => Ok(v.clone()),
            None => value(it, &flag),
        };
        match flag.as_str() {
            "-h" | "--help" => a.help = true,
            "-e" | "--env" => a.env = Some(take(&mut it)?),
            "--env-file" => a.env_file = Some(PathBuf::from(take(&mut it)?)),
            "--private-env-file" => a.private_env_file = Some(PathBuf::from(take(&mut it)?)),
            "-V" | "--env-variables" | "-P" | "--private-env-variables" => {
                let v = take(&mut it)?;
                let (k, val) = v
                    .split_once('=')
                    .ok_or_else(|| format!("{flag} takes NAME=VALUE, not {v}"))?;
                a.vars.push((k.trim().to_string(), val.to_string()));
            }
            "-L" | "--log-level" => {
                let v = take(&mut it)?;
                a.basic = match v.to_ascii_uppercase().as_str() {
                    "BASIC" => true,
                    "VERBOSE" | "HEADERS" => false,
                    _ => return Err(format!("--log-level is BASIC or VERBOSE, not {v}")),
                };
            }
            "-r" | "--report" => {
                let dir = match &inline {
                    Some(v) => v.clone(),
                    None => match it.peek() {
                        Some(n) if !n.starts_with('-') && !is_request_file(n) => {
                            it.next().unwrap().clone()
                        }
                        _ => "reports".into(),
                    },
                };
                a.report = Some(PathBuf::from(dir));
            }
            "-D" | "--docker-mode" => a.docker = true,
            "--insecure" => a.insecure = true,
            "--connect-timeout" | "--socket-timeout" => {
                let v = take(&mut it)?;
                let n: u64 = v
                    .parse()
                    .map_err(|_| format!("{flag} takes seconds, not {v}"))?;
                if flag == "--connect-timeout" {
                    a.connect_timeout = Some(n);
                } else {
                    a.socket_timeout = Some(n);
                }
            }
            f if f.starts_with('-') && f.len() > 1 => return Err(format!("unknown option {f}")),
            _ => a.files.push(PathBuf::from(arg)),
        }
    }
    if a.files.is_empty() && !a.help {
        return Err("name the request files to run".into());
    }
    Ok(a)
}

fn is_request_file(s: &str) -> bool {
    s.ends_with(".http") || s.ends_with(".rest")
}

/// An environment file's environment `env`'s variables (`$shared`'s
/// first), as JSON text for objects.
fn env_file_vars(path: &Path, env: Option<&str>) -> Result<Vec<(String, String)>, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let envs = crate::client::env::parse_env(&text)
        .ok_or_else(|| format!("{} isn't an environment file (JSON)", path.display()))?;
    let mut out: Vec<(String, String)> = Vec::new();
    for name in [Some(crate::client::env::SHARED), env]
        .into_iter()
        .flatten()
    {
        for (n, vars) in &envs {
            if n == name {
                for (k, v) in vars {
                    out.retain(|(o, _)| o != k);
                    out.push((k.clone(), v.clone()));
                }
            }
        }
    }
    Ok(out)
}

/// One test or request's result, for the report.
struct Case {
    suite: String,
    name: String,
    failure: Option<String>,
    secs: f64,
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// The JUnit XML report.
fn junit(cases: &[Case]) -> String {
    let mut suites: Vec<&str> = Vec::new();
    for c in cases {
        if !suites.contains(&c.suite.as_str()) {
            suites.push(&c.suite);
        }
    }
    let failed = cases.iter().filter(|c| c.failure.is_some()).count();
    let mut out = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<testsuites name=\"HTTP requests\" tests=\"{}\" failures=\"{failed}\">\n",
        cases.len()
    );
    for s in suites {
        let mine: Vec<&Case> = cases.iter().filter(|c| c.suite == s).collect();
        let f = mine.iter().filter(|c| c.failure.is_some()).count();
        let time: f64 = mine.iter().map(|c| c.secs).sum();
        out.push_str(&format!(
            "  <testsuite name=\"{}\" tests=\"{}\" failures=\"{f}\" time=\"{time:.3}\">\n",
            xml_escape(s),
            mine.len()
        ));
        for c in mine {
            out.push_str(&format!(
                "    <testcase classname=\"{}\" name=\"{}\" time=\"{:.3}\"",
                xml_escape(&c.suite),
                xml_escape(&c.name),
                c.secs
            ));
            match &c.failure {
                Some(m) => out.push_str(&format!(
                    ">\n      <failure message=\"{}\">{}</failure>\n    </testcase>\n",
                    xml_escape(m.lines().next().unwrap_or("")),
                    xml_escape(m)
                )),
                None => out.push_str("/>\n"),
            }
        }
        out.push_str("  </testsuite>\n");
    }
    out.push_str("</testsuites>\n");
    out
}

/// Run the command; the process's exit status.
pub fn main(args: &[String]) -> i32 {
    let a = match parse_args(args) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("oxide http: {e}\n\n{USAGE}");
            return 2;
        }
    };
    if a.help {
        print!("{USAGE}");
        return 0;
    }
    let mut status = 0;
    let mut cases: Vec<Case> = Vec::new();
    for file in &a.files {
        let file = std::fs::canonicalize(file).unwrap_or_else(|_| file.clone());
        let root = crate::client::env::project_root_of(&file);
        let mut vars = Vec::new();
        for f in [&a.env_file, &a.private_env_file].into_iter().flatten() {
            match env_file_vars(f, a.env.as_deref()) {
                Ok(v) => {
                    for (k, val) in v {
                        vars.retain(|(o, _): &(String, String)| *o != k);
                        vars.push((k, val));
                    }
                }
                Err(e) => {
                    eprintln!("oxide http: {e}");
                    return 2;
                }
            }
        }
        vars.extend(a.vars.iter().cloned());
        let opts = CliOptions {
            vars,
            env_files_only: a.env_file.is_some() || a.private_env_file.is_some(),
            insecure: a.insecure,
            docker: a.docker,
            connect_timeout: a.connect_timeout.map(std::time::Duration::from_secs),
            timeout: a.socket_timeout.map(std::time::Duration::from_secs),
        };
        let suite = file
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        let job = Job {
            file: &file,
            request: "",
            env: a.env.as_deref(),
            root: &root,
            history: None,
            scratch: false,
            tests: true,
            env_chosen: false,
            cli: Some(&opts),
        };
        let (out, rx) = TaskOut::channel();
        let start = Instant::now();
        let code = std::thread::scope(|s| {
            let h = s.spawn(|| run(&out, &job));
            let mut tests = HttpTests::default();
            let mut line = String::new();
            let mut print = |c: Chunk, line: &mut String| match c {
                Chunk::Out(b) => {
                    line.push_str(&String::from_utf8_lossy(&b));
                    while let Some(i) = line.find('\n') {
                        let l: String = line.drain(..=i).collect();
                        let l = l.trim_end_matches('\n');
                        match tests.line(l) {
                            Some(events) => {
                                for e in events {
                                    match e {
                                        TestEvent::Passed { name, .. } => {
                                            let n = tests.segments(&name).join(" › ");
                                            println!("✓ {n}");
                                            cases.push(Case {
                                                suite: suite.clone(),
                                                name: n,
                                                failure: None,
                                                secs: 0.0,
                                            });
                                        }
                                        TestEvent::Failed { name, output, .. } => {
                                            let n = tests.segments(&name).join(" › ");
                                            println!(
                                                "✗ {n}: {}",
                                                output.lines().next().unwrap_or("")
                                            );
                                            cases.push(Case {
                                                suite: suite.clone(),
                                                name: n,
                                                failure: Some(output),
                                                secs: 0.0,
                                            });
                                        }
                                        _ => {}
                                    }
                                }
                            }
                            None if !a.basic => println!("{l}"),
                            None => {}
                        }
                    }
                }
                Chunk::Err(b) => eprint!("{}", String::from_utf8_lossy(&b)),
                Chunk::System(t) => {
                    if !a.basic {
                        print!("{t}");
                    } else if t.trim_start().starts_with("Response code") {
                        println!("{}", t.trim());
                    }
                }
                Chunk::Styled(t, ext) => {
                    if !a.basic || ext == "http" && !t.contains('\n') {
                        print!("{t}");
                        if a.basic {
                            print!("  ");
                        }
                    }
                }
                Chunk::Link(t, _) if !a.basic => print!("{t}"),
                _ => {}
            };
            loop {
                match rx.recv_timeout(std::time::Duration::from_millis(50)) {
                    Ok(c) => print(c, &mut line),
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                        if h.is_finished() {
                            for c in rx.try_iter() {
                                print(c, &mut line);
                            }
                            break;
                        }
                    }
                    Err(_) => break,
                }
            }
            h.join().ok().flatten()
        });
        let ok = code == Some(0);
        let tests_failed = cases
            .iter()
            .any(|c| c.suite == suite && c.failure.is_some());
        if !ok && !tests_failed {
            status = 1;
            cases.push(Case {
                suite: suite.clone(),
                name: "requests".into(),
                failure: Some("A request failed: see the output".into()),
                secs: start.elapsed().as_secs_f64(),
            });
        } else if !ok {
            status = 1;
        } else if !cases.iter().any(|c| c.suite == suite) {
            cases.push(Case {
                suite: suite.clone(),
                name: "requests".into(),
                failure: None,
                secs: start.elapsed().as_secs_f64(),
            });
        }
    }
    if cases.iter().any(|c| c.failure.is_some()) {
        status = 1;
    }
    if let Some(dir) = &a.report {
        let path = dir.join("report.xml");
        match std::fs::create_dir_all(dir).and_then(|_| std::fs::write(&path, junit(&cases))) {
            Ok(()) => println!("Report: {}", path.display()),
            Err(e) => {
                eprintln!("oxide http: can't write {}: {e}", path.display());
                status = 1;
            }
        }
    }
    status
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn arguments() {
        let a = parse_args(&s(&[
            "-e",
            "dev",
            "-V",
            "host=http://x",
            "--private-env-variables=token=a=b",
            "-L",
            "basic",
            "--report",
            "a.http",
            "-D",
            "--insecure",
            "--connect-timeout",
            "5",
            "b.rest",
        ]))
        .unwrap();
        assert_eq!(a.env.as_deref(), Some("dev"));
        assert_eq!(
            a.vars,
            [
                ("host".into(), "http://x".into()),
                ("token".into(), "a=b".into())
            ]
        );
        assert!(a.basic && a.docker && a.insecure);
        assert_eq!(a.report, Some(PathBuf::from("reports")));
        assert_eq!(a.connect_timeout, Some(5));
        assert_eq!(a.files, [PathBuf::from("a.http"), PathBuf::from("b.rest")]);
        assert!(parse_args(&s(&["--nope", "a.http"])).is_err());
        assert!(parse_args(&s(&[])).is_err());
        assert!(
            parse_args(&s(&["-r", "out", "a.http"])).unwrap().report == Some(PathBuf::from("out"))
        );
    }

    #[test]
    fn junit_report() {
        let x = junit(&[
            Case {
                suite: "a.http".into(),
                name: "Get › ok".into(),
                failure: None,
                secs: 0.5,
            },
            Case {
                suite: "a.http".into(),
                name: "Get › <bad>".into(),
                failure: Some("Expected 200\n\tat a.http:3".into()),
                secs: 0.0,
            },
        ]);
        assert!(
            x.contains("<testsuites name=\"HTTP requests\" tests=\"2\" failures=\"1\">"),
            "{x}"
        );
        assert!(
            x.contains("<testcase classname=\"a.http\" name=\"Get › &lt;bad&gt;\""),
            "{x}"
        );
        assert!(x.contains("<failure message=\"Expected 200\">"), "{x}");
    }

    /// Run end to end against a local server: a test passes, the report
    /// is written, a variable from the command line is used.
    #[test]
    fn runs_files_and_reports() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        std::thread::spawn(move || {
            use std::io::{Read, Write};
            for c in l.incoming() {
                let Ok(mut c) = c else { continue };
                let mut b = [0u8; 4096];
                let _ = c.read(&mut b);
                let body = "{\"ok\":true}";
                let _ = write!(
                    c,
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
            }
        });
        let dir =
            std::env::temp_dir().join(format!("oxide-http-cli-{}", crate::client::cookies::now()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("a.http");
        std::fs::write(
            &file,
            "### Get\nGET http://{{host}}/x\n\n> {%\n  client.test(\"ok\", () => client.assert(response.body.ok, \"not ok\"))\n  client.test(\"fails\", () => client.assert(false, \"no\"))\n%}\n",
        )
        .unwrap();
        let report = dir.join("reports");
        let code = main(&s(&[
            "-V",
            &format!("host={addr}"),
            "--report",
            &report.to_string_lossy(),
            &file.to_string_lossy(),
        ]));
        assert_eq!(code, 1, "a test failed");
        let x = std::fs::read_to_string(report.join("report.xml")).unwrap();
        assert!(x.contains("name=\"Get › ok\""), "{x}");
        assert!(
            x.contains("<failure message=\"AssertionError: no\">"),
            "{x}"
        );
        assert!(!x.contains("name=\"requests\""), "{x}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
