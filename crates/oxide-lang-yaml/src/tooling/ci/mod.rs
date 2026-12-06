//! CI files' tooling (S24, ADR 0021): GitHub Actions workflows and GitLab
//! CI/CD files, as IntelliJ's: completion, inspections and Go to
//! Declaration for what the files define (jobs, steps, stages, an
//! action's inputs), beside the YAML server's schemas. Active in a
//! project that has either.

pub mod github;
pub mod gitlab;
pub mod model;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use oxide_workbench::inspections::{InspectionContribution, InspectionDef, Level, LocalRequest};
use oxide_workbench::profile::{
    CompletionSource, Contributions, DefinitionSource, LanguageProfile,
};

pub struct CiProfile;

/// The project's folder for a workflow (`<root>/.github/workflows/x.yml`).
fn workflow_root(path: &Path) -> Option<PathBuf> {
    Some(path.parent()?.parent()?.parent()?.to_path_buf())
}

fn catalogue() -> Vec<InspectionDef> {
    let def = |id: &str, title: &str, group: &str, what: &str, level: Level| InspectionDef {
        description: what.into(),
        level,
        ..InspectionDef::new(id, title, &["CI", group])
    };
    vec![
        def(
            github::NEEDS_UNKNOWN,
            "Undefined job in needs",
            "GitHub Actions",
            "Finds a job's `needs` naming a job the workflow doesn't have, or the job itself.",
            Level::Error,
        ),
        def(
            github::REF_UNKNOWN,
            "Undefined step or job in an expression",
            "GitHub Actions",
            "Finds `steps.<id>` naming no step of the job, and `needs.<job>` naming a job it doesn't need.",
            Level::Warning,
        ),
        def(
            github::INPUTS,
            "Action inputs",
            "GitHub Actions",
            "Finds inputs under `with:` that the action doesn't have, and required ones that are missing (the action's action.yml: a local one, or a public repository's).",
            Level::Warning,
        ),
        def(
            gitlab::JOB_UNKNOWN,
            "Undefined job",
            "GitLab CI/CD",
            "Finds `needs`, `dependencies` and `extends` naming a job the file doesn't have, or the job itself.",
            Level::Warning,
        ),
        def(
            gitlab::STAGE_UNKNOWN,
            "Undefined stage",
            "GitLab CI/CD",
            "Finds a job's `stage` that isn't in the file's `stages` (or GitLab's default ones).",
            Level::Error,
        ),
    ]
}

fn inspections() -> InspectionContribution {
    InspectionContribution {
        extensions: vec!["yml", "yaml"],
        catalogue: Some(catalogue),
        local: Some((
            "CI files",
            Arc::new(|req: &LocalRequest| {
                if github::is_workflow(req.path) {
                    github::problems(req)
                } else if gitlab::is_gitlab_ci(req.path) {
                    gitlab::problems(req)
                } else {
                    Vec::new()
                }
            }),
        )),
        ..Default::default()
    }
}

fn completion() -> CompletionSource {
    CompletionSource {
        names: Vec::new(),
        extensions: vec!["yml", "yaml"],
        complete: Arc::new(|path, text, at| {
            if github::is_workflow(path) {
                github::complete(workflow_root(path).as_deref(), text, at)
            } else if gitlab::is_gitlab_ci(path) {
                gitlab::complete(text, at)
            } else {
                None
            }
        }),
        adds: false,
    }
}

fn definitions() -> DefinitionSource {
    DefinitionSource {
        names: Vec::new(),
        extensions: vec!["yml", "yaml"],
        find: Arc::new(|path, text, at| {
            if github::is_workflow(path) {
                github::definition(path, workflow_root(path).as_deref(), text, at)
            } else if gitlab::is_gitlab_ci(path) {
                gitlab::definition(path, text, at)
            } else {
                None
            }
        }),
    }
}

impl LanguageProfile for CiProfile {
    fn id(&self) -> &'static str {
        "ci"
    }

    fn name(&self) -> &'static str {
        "CI Files"
    }

    /// A workflow folder or a GitLab CI file.
    fn detect(&self, root: &Path) -> bool {
        root.join(".github/workflows").is_dir()
            || root.join(".gitlab-ci.yml").is_file()
            || root.join(".gitlab-ci.yaml").is_file()
    }

    fn docs(&self) -> Vec<oxide_workbench::docs::DocPage> {
        vec![
            oxide_workbench::docs::page("profile-ci", include_str!("../../../docs/profile-ci.md"))
                .with_screenshots(crate::doc_shots::SCREENSHOTS),
        ]
    }

    fn activate(&self, _root: &Path) -> Contributions {
        Contributions {
            inspections: vec![inspections()],
            completions: vec![completion()],
            definitions: vec![definitions()],
            ..Default::default()
        }
    }
}

/// New ▸ GitHub Workflow: `<name>.yml` in the folder if it's a workflows
/// folder, else in its `.github/workflows`.
pub fn new_workflow(dir: &Path, name: &str, _kind: usize) -> Result<Vec<PathBuf>, String> {
    let name = name
        .trim()
        .trim_end_matches(".yml")
        .trim_end_matches(".yaml");
    if name.is_empty() {
        return Err("Give the workflow a name".into());
    }
    let folder = if dir.ends_with(".github/workflows") {
        dir.to_path_buf()
    } else {
        dir.join(".github/workflows")
    };
    std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    let file = folder.join(format!("{name}.yml"));
    if file.exists() {
        return Err(format!("{} exists already", file.display()));
    }
    std::fs::write(&file, github::TEMPLATE).map_err(|e| e.to_string())?;
    Ok(vec![file])
}
