//! GitHub Actions workflows (S24, IntelliJ's): `.github/workflows/*.yml`.
//!
//! - **Completion:** job ids in `needs:`; in `${{ }}`, the contexts and
//!   functions, then what each holds (`github.`, `runner.`, `env.` the
//!   variables set, `secrets.`, `inputs.` the workflow's, `matrix.` the
//!   job's, `steps.` the job's step ids and their `outputs`, `outcome`,
//!   `conclusion`, `needs.` the job's needs and their `outputs` and
//!   `result`, `jobs.` in a reusable workflow's outputs); under a step's
//!   `with:`, the inputs of the action it `uses` (a local one's
//!   `action.yml`, or a GitHub repository's, fetched and kept).
//! - **Inspections:** a `needs:` naming a job that isn't there, a job
//!   needing itself, `steps.<id>` or `needs.<job>` in an expression that
//!   the job doesn't have, and an action's inputs: unknown, or required
//!   and missing.
//! - **Go to Declaration:** from a `needs:` entry or `needs.<job>` to the
//!   job, from `steps.<id>` to the step, from `uses: ./path` to its
//!   `action.yml`.

use std::collections::HashMap;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use oxide_workbench::inspections::{Found, LocalRequest};
use oxide_workbench::profile::SourceItem;

use super::model::{Doc, line_col};

pub const NEEDS_UNKNOWN: &str = "GitHubWorkflowUnknownJob";
pub const REF_UNKNOWN: &str = "GitHubWorkflowUnknownReference";
pub const INPUTS: &str = "GitHubWorkflowActionInputs";

/// Whether `path` is a workflow.
pub fn is_workflow(path: &Path) -> bool {
    let s = path.to_string_lossy().replace('\\', "/");
    s.contains("/.github/workflows/") && (s.ends_with(".yml") || s.ends_with(".yaml"))
}

/// An action's inputs: each name, whether it's required, its description.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ActionInputs(pub Vec<(String, bool, String)>);

/// `action.yml`'s inputs.
pub fn inputs_of(action_yml: &str) -> ActionInputs {
    let d = Doc::parse(action_yml);
    let Some(inputs) = d.at(&["inputs"]) else {
        return ActionInputs::default();
    };
    ActionInputs(
        d.nodes[inputs]
            .children
            .iter()
            .filter_map(|c| {
                let name = d.nodes[*c].key.clone()?;
                let required = d
                    .child(*c, "required")
                    .is_some_and(|r| d.nodes[r].value == "true");
                // Required with a default isn't required of the workflow.
                let has_default = d.child(*c, "default").is_some();
                let desc = d
                    .child(*c, "description")
                    .map(|r| d.nodes[r].value.clone())
                    .unwrap_or_default();
                Some((name, required && !has_default, desc))
            })
            .collect(),
    )
}

/// Actions' inputs fetched or read, by what `uses:` says.
fn cache() -> &'static Mutex<HashMap<String, Option<ActionInputs>>> {
    static C: OnceLock<Mutex<HashMap<String, Option<ActionInputs>>>> = OnceLock::new();
    C.get_or_init(Default::default)
}

/// Fetches an address's text (tests put a stand-in here).
pub type Fetch = fn(&str) -> Option<String>;

fn fetch_web(url: &str) -> Option<String> {
    let r = oxide_net::Request::get(url)
        .timeout(Some(std::time::Duration::from_secs(5)))
        .send()
        .ok()?;
    (r.status == 200).then(|| String::from_utf8_lossy(&r.body).into_owned())
}

static FETCH: OnceLock<Mutex<Fetch>> = OnceLock::new();

fn fetcher() -> Fetch {
    *FETCH.get_or_init(|| Mutex::new(fetch_web)).lock().unwrap()
}

/// Tests: fetch through `f` instead of the web.
pub fn set_fetch(f: Fetch) {
    *FETCH.get_or_init(|| Mutex::new(fetch_web)).lock().unwrap() = f;
    cache().lock().unwrap().clear();
}

/// The inputs of the action `uses` names: a local one (`./path`, under
/// the project's `root`) read; `owner/repo[/path]@ref` fetched from
/// GitHub once (public repositories); `docker://` ones have none.
pub fn action_inputs(root: Option<&Path>, uses: &str) -> Option<ActionInputs> {
    if let Some(local) = uses.strip_prefix("./") {
        let dir = root?.join(local);
        let text = ["action.yml", "action.yaml"]
            .iter()
            .find_map(|f| std::fs::read_to_string(dir.join(f)).ok())?;
        return Some(inputs_of(&text));
    }
    if uses.starts_with("docker://") {
        return None;
    }
    if let Some(hit) = cache().lock().unwrap().get(uses) {
        return hit.clone();
    }
    let (name, rev) = uses.split_once('@')?;
    let mut parts = name.splitn(3, '/');
    let (owner, repo) = (parts.next()?, parts.next()?);
    let sub = parts.next().map(|s| format!("{s}/")).unwrap_or_default();
    let fetch = fetcher();
    let found = ["action.yml", "action.yaml"].iter().find_map(|f| {
        fetch(&format!(
            "https://raw.githubusercontent.com/{owner}/{repo}/{rev}/{sub}{f}"
        ))
    });
    let inputs = found.map(|t| inputs_of(&t));
    cache()
        .lock()
        .unwrap()
        .insert(uses.to_string(), inputs.clone());
    inputs
}

/// A job: its id and where, its needs, its steps (id, its range, uses,
/// with's keys and their ranges, the step node), its outputs, matrix keys.
#[derive(Debug, Default)]
struct Job {
    id: String,
    key: Range<usize>,
    node: usize,
    needs: Vec<(String, Range<usize>)>,
    steps: Vec<Step>,
    outputs: Vec<String>,
    matrix: Vec<String>,
}

#[derive(Debug, Default)]
struct Step {
    id: Option<(String, Range<usize>)>,
    uses: Option<(String, Range<usize>)>,
    with: Vec<(String, Range<usize>)>,
}

struct Workflow {
    doc: Doc,
    jobs: Vec<Job>,
    inputs: Vec<String>,
    env: Vec<String>,
}

fn workflow(text: &str) -> Workflow {
    let doc = Doc::parse(text);
    let mut jobs = Vec::new();
    if let Some(js) = doc.at(&["jobs"]) {
        for &j in &doc.nodes[js].children {
            let Some(id) = doc.nodes[j].key.clone() else {
                continue;
            };
            let needs = doc
                .child(j, "needs")
                .map(|n| doc.list(n))
                .unwrap_or_default();
            let steps = doc
                .child(j, "steps")
                .map(|s| {
                    doc.nodes[s]
                        .children
                        .iter()
                        .map(|&st| Step {
                            id: doc.child(st, "id").map(|n| {
                                (doc.nodes[n].value.clone(), doc.nodes[n].value_range.clone())
                            }),
                            uses: doc.child(st, "uses").map(|n| {
                                (doc.nodes[n].value.clone(), doc.nodes[n].value_range.clone())
                            }),
                            with: doc
                                .child(st, "with")
                                .map(|w| {
                                    doc.nodes[w]
                                        .children
                                        .iter()
                                        .filter_map(|c| {
                                            Some((
                                                doc.nodes[*c].key.clone()?,
                                                doc.nodes[*c].key_range.clone(),
                                            ))
                                        })
                                        .collect()
                                })
                                .unwrap_or_default(),
                        })
                        .collect()
                })
                .unwrap_or_default();
            let outputs = doc
                .child(j, "outputs")
                .map(|o| doc.keys(o).into_iter().map(str::to_string).collect())
                .unwrap_or_default();
            let matrix = doc
                .child(j, "strategy")
                .and_then(|s| doc.child(s, "matrix"))
                .map(|m| {
                    doc.keys(m)
                        .into_iter()
                        .filter(|k| *k != "include" && *k != "exclude")
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default();
            jobs.push(Job {
                id,
                key: doc.nodes[j].key_range.clone(),
                node: j,
                needs,
                steps,
                outputs,
                matrix,
            });
        }
    }
    let mut inputs = Vec::new();
    for trigger in ["workflow_dispatch", "workflow_call"] {
        if let Some(i) = doc.at(&["on", trigger, "inputs"]) {
            inputs.extend(doc.keys(i).into_iter().map(str::to_string));
        }
    }
    let mut env: Vec<String> = Vec::new();
    for (i, n) in doc.nodes.iter().enumerate() {
        if n.key.as_deref() == Some("env") {
            env.extend(doc.keys(i).into_iter().map(str::to_string));
        }
    }
    env.sort();
    env.dedup();
    Workflow {
        doc,
        jobs,
        inputs,
        env,
    }
}

impl Workflow {
    /// The job the node `n` is in.
    fn job_of(&self, n: usize) -> Option<&Job> {
        let mut cur = Some(n);
        while let Some(i) = cur {
            if let Some(j) = self.jobs.iter().find(|j| j.node == i) {
                return Some(j);
            }
            cur = self.doc.nodes[i].parent;
        }
        None
    }

    fn job(&self, id: &str) -> Option<&Job> {
        self.jobs.iter().find(|j| j.id == id)
    }
}

/// The `${{ … }}` expressions: their insides' ranges.
fn expressions(text: &str) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(i) = text[from..].find("${{") {
        let start = from + i + 3;
        let end = text[start..].find("}}").map_or(text.len(), |e| start + e);
        out.push(start..end);
        from = end;
    }
    out
}

/// The dotted names in an expression (`steps.ver.outputs.v`), each with
/// its range.
fn references(text: &str, inside: Range<usize>) -> Vec<(String, Range<usize>)> {
    let s = &text[inside.clone()];
    let mut out = Vec::new();
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let c = b[i] as char;
        if c.is_ascii_alphabetic() || c == '_' {
            let start = i;
            while i < b.len()
                && ((b[i] as char).is_ascii_alphanumeric() || matches!(b[i], b'_' | b'-' | b'.'))
            {
                i += 1;
            }
            out.push((
                s[start..i].to_string(),
                inside.start + start..inside.start + i,
            ));
        } else if c == '\'' {
            // A string literal.
            i += 1;
            while i < b.len() && b[i] != b'\'' {
                i += 1;
            }
            i += 1;
        } else {
            i += 1;
        }
    }
    out
}

const CONTEXTS: [(&str, &str); 11] = [
    ("github", "The workflow run and the event that triggered it"),
    ("env", "Variables set in the workflow, job or step"),
    (
        "vars",
        "Configuration variables of the repository, environment or organization",
    ),
    ("job", "The job running now"),
    ("jobs", "A reusable workflow's jobs (in its outputs)"),
    ("steps", "This job's steps that have an id"),
    ("runner", "The runner running the job"),
    ("secrets", "The secrets available to the run"),
    ("strategy", "The job's matrix strategy"),
    ("matrix", "The matrix values of this job's run"),
    ("needs", "The jobs this one needs"),
];

const MORE_CONTEXTS: [(&str, &str); 1] = [("inputs", "The workflow's inputs")];

const FUNCTIONS: [(&str, &str); 12] = [
    ("contains", "contains(search, item)"),
    ("startsWith", "startsWith(searchString, searchValue)"),
    ("endsWith", "endsWith(searchString, searchValue)"),
    ("format", "format(string, replaceValue0, …)"),
    ("join", "join(array, separator)"),
    ("toJSON", "toJSON(value)"),
    ("fromJSON", "fromJSON(value)"),
    ("hashFiles", "hashFiles(path, …)"),
    ("success", "success(): true when no step before has failed"),
    ("always", "always(): true always, even when cancelled"),
    (
        "cancelled",
        "cancelled(): true when the workflow was cancelled",
    ),
    ("failure", "failure(): true when a step before has failed"),
];

const GITHUB: [&str; 24] = [
    "action",
    "action_path",
    "actor",
    "actor_id",
    "api_url",
    "base_ref",
    "event",
    "event_name",
    "event_path",
    "graphql_url",
    "head_ref",
    "job",
    "ref",
    "ref_name",
    "ref_protected",
    "ref_type",
    "repository",
    "repository_owner",
    "run_attempt",
    "run_id",
    "run_number",
    "server_url",
    "sha",
    "workspace",
];
const RUNNER: [&str; 6] = ["arch", "debug", "name", "os", "temp", "tool_cache"];
const JOB: [&str; 3] = ["container", "services", "status"];
const STRATEGY: [&str; 4] = ["fail-fast", "job-index", "job-total", "max-parallel"];

fn item(label: &str, detail: &str, replace: Range<usize>, kind: u32) -> SourceItem {
    SourceItem {
        label: label.to_string(),
        detail: detail.to_string(),
        documentation: (!detail.is_empty()).then(|| detail.to_string()),
        insert: label.to_string(),
        replace,
        kind: Some(kind),
        sort: label.to_string(),
        ..Default::default()
    }
}

const K_FIELD: u32 = 5;
const K_FUNCTION: u32 = 3;
const K_MODULE: u32 = 9;
const K_PROPERTY: u32 = 10;

/// Completion at `offset`, or `None` (the server's then).
pub fn complete(root: Option<&Path>, text: &str, offset: usize) -> Option<Vec<SourceItem>> {
    let w = workflow(text);
    // The word being typed.
    let line_start = text[..offset].rfind('\n').map_or(0, |i| i + 1);
    let before = &text[line_start..offset];
    let word_len = before
        .chars()
        .rev()
        .take_while(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.'))
        .map(char::len_utf8)
        .sum::<usize>();
    // Inside `${{ }}`.
    if let Some(open) = before.rfind("${{")
        && !before[open..].contains("}}")
    {
        let typed = &before[before.len() - word_len..];
        let (head, last) = match typed.rfind('.') {
            Some(i) => (&typed[..i], &typed[i + 1..]),
            None => ("", typed),
        };
        let replace = offset - last.len()..offset;
        let path = w.doc.path_at(text, offset);
        let job = path.last().and_then(|n| w.job_of(*n));
        let names: Vec<(String, String, u32)> = match head.split('.').collect::<Vec<_>>()[..] {
            [""] => CONTEXTS
                .iter()
                .chain(MORE_CONTEXTS.iter())
                .map(|(n, d)| (n.to_string(), d.to_string(), K_MODULE))
                .chain(
                    FUNCTIONS
                        .iter()
                        .map(|(n, d)| (n.to_string(), d.to_string(), K_FUNCTION)),
                )
                .collect(),
            ["github"] => GITHUB
                .iter()
                .map(|n| (n.to_string(), String::new(), K_FIELD))
                .collect(),
            ["runner"] => RUNNER
                .iter()
                .map(|n| (n.to_string(), String::new(), K_FIELD))
                .collect(),
            ["job"] => JOB
                .iter()
                .map(|n| (n.to_string(), String::new(), K_FIELD))
                .collect(),
            ["strategy"] => STRATEGY
                .iter()
                .map(|n| (n.to_string(), String::new(), K_FIELD))
                .collect(),
            ["secrets"] => vec![("GITHUB_TOKEN".into(), "The run's token".into(), K_FIELD)],
            ["env"] => w
                .env
                .iter()
                .map(|n| (n.clone(), String::new(), K_FIELD))
                .collect(),
            ["inputs"] => w
                .inputs
                .iter()
                .map(|n| (n.clone(), "Workflow input".into(), K_FIELD))
                .collect(),
            ["matrix"] => job
                .map(|j| {
                    j.matrix
                        .iter()
                        .map(|n| (n.clone(), String::new(), K_FIELD))
                        .collect()
                })
                .unwrap_or_default(),
            ["steps"] => job
                .map(|j| {
                    j.steps
                        .iter()
                        .filter_map(|s| s.id.as_ref())
                        .map(|(id, _)| (id.clone(), "Step".into(), K_PROPERTY))
                        .collect()
                })
                .unwrap_or_default(),
            ["steps", _] => ["outputs", "outcome", "conclusion"]
                .iter()
                .map(|n| (n.to_string(), String::new(), K_FIELD))
                .collect(),
            ["needs"] => job
                .map(|j| {
                    j.needs
                        .iter()
                        .map(|(n, _)| (n.clone(), "Job".into(), K_PROPERTY))
                        .collect()
                })
                .unwrap_or_default(),
            ["needs", _] | ["jobs", _] => ["outputs", "result"]
                .iter()
                .map(|n| (n.to_string(), String::new(), K_FIELD))
                .collect(),
            ["needs", j, "outputs"] | ["jobs", j, "outputs"] => w
                .job(j)
                .map(|j| {
                    j.outputs
                        .iter()
                        .map(|n| (n.clone(), "Output".into(), K_FIELD))
                        .collect()
                })
                .unwrap_or_default(),
            ["jobs"] => w
                .jobs
                .iter()
                .map(|j| (j.id.clone(), "Job".into(), K_PROPERTY))
                .collect(),
            _ => return Some(Vec::new()),
        };
        return Some(
            names
                .into_iter()
                .map(|(n, d, k)| item(&n, &d, replace.clone(), k))
                .collect(),
        );
    }
    let path = w.doc.path_at(text, offset);
    let keys = w.doc.keys_of(&path);
    let replace = offset - word_len..offset;
    // `needs:`: the other jobs.
    if let Some(at) = keys.iter().position(|k| *k == "needs")
        && at >= 2
        && keys[0] == "jobs"
    {
        let this = keys[1];
        let line_has_key = before.trim_start().starts_with("needs:");
        let in_value = !line_has_key || before.contains(':');
        if in_value {
            return Some(
                w.jobs
                    .iter()
                    .filter(|j| j.id != this)
                    .map(|j| item(&j.id, "Job", replace.clone(), K_PROPERTY))
                    .collect(),
            );
        }
    }
    // A step's `with:`: its action's inputs.
    if keys.len() >= 5
        && keys[0] == "jobs"
        && keys[2] == "steps"
        && keys[4] == "with"
        && !before.contains(':')
    {
        let step = path[3];
        let uses = w
            .doc
            .child(step, "uses")
            .map(|u| w.doc.nodes[u].value.clone())?;
        let inputs = action_inputs(root, &uses)?;
        return Some(
            inputs
                .0
                .iter()
                .map(|(n, req, d)| {
                    let mut it = item(
                        n,
                        if *req { "required" } else { "" },
                        replace.clone(),
                        K_PROPERTY,
                    );
                    it.documentation = (!d.is_empty()).then(|| d.clone());
                    it.insert = format!("{n}: ");
                    it
                })
                .collect(),
        );
    }
    None
}

fn found(range: Range<usize>, id: &str, message: String) -> Found {
    Found {
        range,
        id: id.into(),
        message,
        fixes: Vec::new(),
    }
}

/// The inspections' problems.
pub fn problems(req: &LocalRequest) -> Vec<Found> {
    let text = req.text;
    let w = workflow(text);
    let mut out = Vec::new();
    let ids: Vec<&str> = w.jobs.iter().map(|j| j.id.as_str()).collect();
    if (req.enabled)(NEEDS_UNKNOWN) {
        for j in &w.jobs {
            for (n, r) in &j.needs {
                if n == &j.id {
                    out.push(found(
                        r.clone(),
                        NEEDS_UNKNOWN,
                        format!("Job '{n}' can't need itself"),
                    ));
                } else if !ids.contains(&n.as_str()) {
                    out.push(found(
                        r.clone(),
                        NEEDS_UNKNOWN,
                        format!("There's no job '{n}'"),
                    ));
                }
            }
        }
    }
    if (req.enabled)(REF_UNKNOWN) {
        for e in expressions(text) {
            let path = w.doc.path_at(text, e.start);
            let Some(job) = path.last().and_then(|n| w.job_of(*n)) else {
                continue;
            };
            for (name, r) in references(text, e) {
                let parts: Vec<&str> = name.split('.').collect();
                let first = r.start + parts[0].len() + 1;
                match parts[..] {
                    ["steps", id, ..]
                        if !job
                            .steps
                            .iter()
                            .any(|s| s.id.as_ref().is_some_and(|(i, _)| i == id)) =>
                    {
                        out.push(found(
                            first..first + id.len(),
                            REF_UNKNOWN,
                            format!("Job '{}' has no step with id '{id}'", job.id),
                        ));
                    }
                    ["needs", n, ..] if !job.needs.iter().any(|(x, _)| x == n) => {
                        out.push(found(
                            first..first + n.len(),
                            REF_UNKNOWN,
                            format!("'{n}' isn't in job '{}''s needs", job.id),
                        ));
                    }
                    _ => {}
                }
            }
        }
    }
    if (req.enabled)(INPUTS) {
        for j in &w.jobs {
            for s in &j.steps {
                let Some((uses, ur)) = &s.uses else { continue };
                let Some(inputs) = action_inputs(Some(req.root), uses) else {
                    continue;
                };
                for (k, r) in &s.with {
                    if !inputs.0.iter().any(|(n, ..)| n == k) {
                        out.push(found(
                            r.clone(),
                            INPUTS,
                            format!("'{uses}' has no input '{k}'"),
                        ));
                    }
                }
                for (n, required, _) in &inputs.0 {
                    if *required && !s.with.iter().any(|(k, _)| k == n) {
                        out.push(found(
                            ur.clone(),
                            INPUTS,
                            format!("'{uses}' needs input '{n}'"),
                        ));
                    }
                }
            }
        }
    }
    out
}

/// Go to Declaration at `offset`: the file, line and column.
pub fn definition(
    path: &Path,
    root: Option<&Path>,
    text: &str,
    offset: usize,
) -> Option<(PathBuf, usize, usize)> {
    let w = workflow(text);
    let here = |at: usize| {
        let (l, c) = line_col(text, at);
        Some((path.to_path_buf(), l, c))
    };
    let at = |r: &Range<usize>| r.start <= offset && offset <= r.end;
    // A `needs:` entry.
    for j in &w.jobs {
        if let Some((n, _)) = j.needs.iter().find(|(_, r)| at(r)) {
            return here(w.job(n)?.key.start);
        }
        for s in &j.steps {
            if let Some((u, r)) = &s.uses
                && at(r)
                && let Some(local) = u.strip_prefix("./")
            {
                let dir = root?.join(local);
                let file = ["action.yml", "action.yaml"]
                    .iter()
                    .map(|f| dir.join(f))
                    .find(|f| f.exists())?;
                return Some((file, 0, 0));
            }
        }
    }
    // `steps.<id>` and `needs.<job>` in an expression.
    for e in expressions(text) {
        if !at(&e) {
            continue;
        }
        let path_nodes = w.doc.path_at(text, e.start);
        let job = path_nodes.last().and_then(|n| w.job_of(*n));
        for (name, r) in references(text, e.clone()) {
            if !at(&r) {
                continue;
            }
            let parts: Vec<&str> = name.split('.').collect();
            match parts[..] {
                ["steps", id, ..] => {
                    let s = job?
                        .steps
                        .iter()
                        .find(|s| s.id.as_ref().is_some_and(|(i, _)| i == id))?;
                    return here(s.id.as_ref()?.1.start);
                }
                ["needs", n, ..] | ["jobs", n, ..] => return here(w.job(n)?.key.start),
                _ => {}
            }
        }
    }
    None
}

/// New ▸ GitHub Workflow's text.
pub const TEMPLATE: &str = "name: CI

on:
  push:
    branches: [ main ]
  pull_request:

jobs:
  build:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v4
      - name: Build
        run: echo \"Build here\"
";

#[cfg(test)]
mod tests {
    use super::*;

    const WF: &str = "on:
  workflow_dispatch:
    inputs:
      level:
env:
  MODE: x
jobs:
  build:
    outputs:
      ver: ${{ steps.v.outputs.ver }}
    strategy:
      matrix:
        os: [a, b]
    steps:
      - id: v
        run: echo
      - uses: ./local
        with:
          name: n
          bogus: 1
  test:
    needs: [build, nope]
    steps:
      - run: echo ${{ needs.build.outputs.ver }} ${{ steps.zzz.outputs.a }} ${{ needs.lint.result }}
";

    fn labels(items: Option<Vec<SourceItem>>) -> Vec<String> {
        items
            .unwrap_or_default()
            .into_iter()
            .map(|i| i.label)
            .collect()
    }

    fn at(text: &str, mark: &str) -> (String, usize) {
        let i = text.find(mark).unwrap();
        (text.replacen(mark, "", 1), i)
    }

    #[test]
    fn completion() {
        let (t, o) = at(WF, "nope");
        assert_eq!(labels(complete(None, &t, o)), ["build"]);
        let t = WF.replace("${{ steps.v.outputs.ver }}", "${{ steps. }}");
        let o = t.find("steps. }}").unwrap() + 6;
        assert_eq!(labels(complete(None, &t, o)), ["v"]);
        let t = WF.replace(
            "${{ needs.build.outputs.ver }}",
            "${{ needs.build.outputs. }}",
        );
        let o = t.find("outputs. }}").unwrap() + 8;
        assert_eq!(labels(complete(None, &t, o)), ["ver"]);
        let t = WF.replace("${{ steps.v.outputs.ver }}", "${{ matrix. }}");
        let o = t.find("matrix. }}").unwrap() + 7;
        assert_eq!(labels(complete(None, &t, o)), ["os"]);
        let t = WF.replace("${{ steps.v.outputs.ver }}", "${{ inputs. }}");
        let o = t.find("inputs. }}").unwrap() + 7;
        assert_eq!(labels(complete(None, &t, o)), ["level"]);
        let t = WF.replace("${{ steps.v.outputs.ver }}", "${{ env.M }}");
        let o = t.find("env.M }}").unwrap() + 5;
        let items = complete(None, &t, o).unwrap();
        assert_eq!(items[0].label, "MODE");
        assert_eq!(&t[items[0].replace.clone()], "M");
    }

    #[test]
    fn action_inputs_and_problems() {
        let dir = std::env::temp_dir().join(format!("oxide-gha-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("local")).unwrap();
        std::fs::write(
            dir.join("local/action.yml"),
            "inputs:\n  name:\n    description: Who\n    required: true\n  token:\n    required: true\n  depth:\n    required: true\n    default: 1\n",
        )
        .unwrap();
        let req = LocalRequest {
            path: &dir.join(".github/workflows/ci.yml"),
            text: WF,
            root: &dir,
            enabled: &|_| true,
            wake: std::sync::Arc::new(|| {}),
            failed: &|_, _| {},
        };
        let msgs: Vec<String> = problems(&req).into_iter().map(|f| f.message).collect();
        assert_eq!(
            msgs,
            [
                "There's no job 'nope'",
                "Job 'test' has no step with id 'zzz'",
                "'lint' isn't in job 'test''s needs",
                "'./local' has no input 'bogus'",
                "'./local' needs input 'token'",
            ]
        );
        // `with:`'s completion: the inputs.
        let t = WF.replace("          bogus: 1\n", "          \n");
        let o = t.find("name: n\n").unwrap() + 18;
        assert_eq!(
            labels(complete(Some(&dir), &t, o)),
            ["name", "token", "depth"]
        );
        // A remote action, fetched once.
        fn fake(url: &str) -> Option<String> {
            url.ends_with("/octo/act/v1/action.yml")
                .then(|| "inputs:\n  path:\n".to_string())
        }
        set_fetch(fake);
        assert_eq!(
            action_inputs(None, "octo/act@v1"),
            Some(ActionInputs(vec![("path".into(), false, String::new())]))
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn declarations() {
        let p = Path::new("/p/.github/workflows/ci.yml");
        assert!(is_workflow(p));
        let o = WF.find("[build").unwrap() + 2;
        assert_eq!(definition(p, None, WF, o), Some((p.to_path_buf(), 7, 2)));
        let o = WF.find("steps.v.").unwrap() + 7;
        assert_eq!(definition(p, None, WF, o), Some((p.to_path_buf(), 14, 12)));
        let o = WF.find("needs.build").unwrap() + 8;
        assert_eq!(definition(p, None, WF, o), Some((p.to_path_buf(), 7, 2)));
    }
}
