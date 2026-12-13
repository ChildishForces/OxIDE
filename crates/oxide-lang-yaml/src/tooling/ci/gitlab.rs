//! GitLab CI/CD (S24, IntelliJ's): `.gitlab-ci.yml`.
//!
//! - **Completion:** job names in `needs:` (`- name` or `- job: name`),
//!   `dependencies:` and `extends:` (hidden `.templates` there too); stage
//!   names in `stage:` (the file's `stages:`, else GitLab's defaults).
//! - **Inspections:** a `needs:`, `dependencies:` or `extends:` naming a
//!   job that isn't in the file, a job needing itself, a `stage:` that
//!   isn't in `stages:`.
//! - **Go to Declaration:** from those to the job, or the stage in
//!   `stages:`.

use std::ops::Range;
use std::path::{Path, PathBuf};

use oxide_workbench::inspections::{Found, LocalRequest};
use oxide_workbench::profile::SourceItem;

use super::model::{Doc, line_col};

pub const JOB_UNKNOWN: &str = "GitLabCiUnknownJob";
pub const STAGE_UNKNOWN: &str = "GitLabCiUnknownStage";

/// Whether `path` is a GitLab CI file.
pub fn is_gitlab_ci(path: &Path) -> bool {
    matches!(
        path.file_name().and_then(|n| n.to_str()),
        Some(".gitlab-ci.yml" | ".gitlab-ci.yaml")
    )
}

/// Top-level keys that aren't jobs.
const RESERVED: [&str; 12] = [
    "default",
    "include",
    "stages",
    "variables",
    "workflow",
    "image",
    "services",
    "before_script",
    "after_script",
    "cache",
    "spec",
    "types",
];

/// Stages there are without `stages:`, and the two always there.
const DEFAULT_STAGES: [&str; 3] = ["build", "test", "deploy"];
const ALWAYS: [&str; 2] = [".pre", ".post"];

/// What a reference names.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Job,
    Stage,
}

/// The file: its jobs (name, key range, node), stages (name, range), and
/// every reference (what, the name, its range, the job it's in).
struct Pipeline {
    jobs: Vec<(String, Range<usize>, usize)>,
    stages: Vec<(String, Range<usize>)>,
    refs: Vec<(Kind, String, Range<usize>, String)>,
}

fn pipeline(text: &str) -> Pipeline {
    let d = Doc::parse(text);
    let mut jobs = Vec::new();
    let mut refs = Vec::new();
    for &n in &d.nodes[0].children {
        let Some(key) = d.nodes[n].key.clone() else {
            continue;
        };
        if RESERVED.contains(&key.as_str()) {
            continue;
        }
        jobs.push((key.clone(), d.nodes[n].key_range.clone(), n));
        for list in ["needs", "dependencies", "extends"] {
            let Some(l) = d.child(n, list) else { continue };
            let mut names = d.list(l);
            // `needs: - job: name` (with `artifacts:` and the like).
            for &item in &d.nodes[l].children {
                if let Some(j) = d.child(item, "job") {
                    names.push((d.nodes[j].value.clone(), d.nodes[j].value_range.clone()));
                }
            }
            for (name, r) in names {
                refs.push((Kind::Job, name, r, key.clone()));
            }
        }
        if let Some(s) = d.child(n, "stage")
            && !d.nodes[s].value.is_empty()
        {
            refs.push((
                Kind::Stage,
                d.nodes[s].value.clone(),
                d.nodes[s].value_range.clone(),
                key.clone(),
            ));
        }
    }
    let stages = d.at(&["stages"]).map(|s| d.list(s)).unwrap_or_default();
    Pipeline { jobs, stages, refs }
}

impl Pipeline {
    fn stage_names(&self) -> Vec<String> {
        let mut v: Vec<String> = if self.stages.is_empty() {
            DEFAULT_STAGES.iter().map(|s| s.to_string()).collect()
        } else {
            self.stages.iter().map(|(s, _)| s.clone()).collect()
        };
        v.extend(ALWAYS.iter().map(|s| s.to_string()));
        v
    }
}

fn item(label: &str, detail: &str, replace: Range<usize>) -> SourceItem {
    SourceItem {
        label: label.to_string(),
        detail: detail.to_string(),
        insert: label.to_string(),
        replace,
        kind: Some(10),
        sort: label.to_string(),
        ..Default::default()
    }
}

/// Completion at `offset`, or `None` (the server's then).
pub fn complete(text: &str, offset: usize) -> Option<Vec<SourceItem>> {
    let p = pipeline(text);
    let d = Doc::parse(text);
    let path = d.path_at(text, offset);
    let keys = d.keys_of(&path);
    let line_start = text[..offset].rfind('\n').map_or(0, |i| i + 1);
    let before = &text[line_start..offset];
    let word = before
        .chars()
        .rev()
        .take_while(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.'))
        .map(char::len_utf8)
        .sum::<usize>();
    let replace = offset - word..offset;
    let this = keys.first().copied().unwrap_or("");
    let in_value = |key: &str| {
        keys.contains(&key)
            && (!before.trim_start().starts_with(&format!("{key}:")) || before.contains(':'))
    };
    if in_value("stage") && keys.len() == 2 {
        return Some(
            p.stage_names()
                .iter()
                .map(|s| item(s, "Stage", replace.clone()))
                .collect(),
        );
    }
    let extends = keys.get(1) == Some(&"extends") && in_value("extends");
    let needs = matches!(keys.get(1), Some(&"needs") | Some(&"dependencies"))
        && (in_value("needs") || in_value("dependencies") || keys.last() == Some(&"job"));
    if extends || needs {
        return Some(
            p.jobs
                .iter()
                .filter(|(n, ..)| n != this && (extends || !n.starts_with('.')))
                .map(|(n, ..)| {
                    item(
                        n,
                        if n.starts_with('.') {
                            "Template"
                        } else {
                            "Job"
                        },
                        replace.clone(),
                    )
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
    let p = pipeline(req.text);
    let stages = p.stage_names();
    let mut out = Vec::new();
    for (kind, name, r, job) in &p.refs {
        match kind {
            Kind::Job if (req.enabled)(JOB_UNKNOWN) => {
                if name == job {
                    out.push(found(
                        r.clone(),
                        JOB_UNKNOWN,
                        format!("Job '{name}' can't refer to itself"),
                    ));
                } else if !p.jobs.iter().any(|(n, ..)| n == name) {
                    out.push(found(
                        r.clone(),
                        JOB_UNKNOWN,
                        format!("There's no job '{name}' in this file"),
                    ));
                }
            }
            Kind::Stage if (req.enabled)(STAGE_UNKNOWN) && !stages.contains(name) => {
                out.push(found(
                    r.clone(),
                    STAGE_UNKNOWN,
                    format!("Stage '{name}' isn't in stages"),
                ));
            }
            _ => {}
        }
    }
    out.sort_by_key(|f| f.range.start);
    out
}

/// Go to Declaration at `offset`.
pub fn definition(path: &Path, text: &str, offset: usize) -> Option<(PathBuf, usize, usize)> {
    let p = pipeline(text);
    let (kind, name, ..) = p
        .refs
        .iter()
        .find(|(_, _, r, _)| r.start <= offset && offset <= r.end)?;
    let at = match kind {
        Kind::Job => p.jobs.iter().find(|(n, ..)| n == name)?.1.start,
        Kind::Stage => p.stages.iter().find(|(n, _)| n == name)?.1.start,
    };
    let (l, c) = line_col(text, at);
    Some((path.to_path_buf(), l, c))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    const CI: &str = "stages:
  - build
  - test
variables:
  A: 1
.base:
  image: alpine
build:
  stage: build
  extends: .base
  script:
    - make
test:
  stage: tests
  needs:
    - build
    - job: gone
  dependencies: [build, test]
";

    #[test]
    fn completion_problems_and_declarations() {
        let labels = |items: Option<Vec<SourceItem>>| -> Vec<String> {
            items
                .unwrap_or_default()
                .into_iter()
                .map(|i| i.label)
                .collect()
        };
        let o = CI.find("stage: tests").unwrap() + 9;
        assert_eq!(labels(complete(CI, o)), ["build", "test", ".pre", ".post"]);
        let o = CI.find("    - build\n    - job").unwrap() + 8;
        assert_eq!(labels(complete(CI, o)), ["build"]);
        let o = CI.find("extends: .base").unwrap() + 11;
        assert_eq!(labels(complete(CI, o)), [".base", "test"]);
        let req = LocalRequest {
            path: Path::new("/p/.gitlab-ci.yml"),
            text: CI,
            root: Path::new("/p"),
            enabled: &|_| true,
            wake: Arc::new(|| {}),
            failed: &|_, _| {},
        };
        let msgs: Vec<String> = problems(&req).into_iter().map(|f| f.message).collect();
        assert_eq!(
            msgs,
            [
                "Stage 'tests' isn't in stages",
                "There's no job 'gone' in this file",
                "Job 'test' can't refer to itself",
            ]
        );
        let p = Path::new("/p/.gitlab-ci.yml");
        assert!(is_gitlab_ci(p));
        let o = CI.find("extends: .base").unwrap() + 10;
        assert_eq!(definition(p, CI, o), Some((p.to_path_buf(), 5, 0)));
        let o = CI.find("stage: build").unwrap() + 8;
        assert_eq!(definition(p, CI, o), Some((p.to_path_buf(), 1, 4)));
    }
}
