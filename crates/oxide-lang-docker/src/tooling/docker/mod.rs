//! The Docker profile (D-892, D-895, D-896): always on where the `docker`
//! CLI is installed (RustRover's Docker connection is the machine's, not
//! a project's), it puts Docker in the Services window: the connection
//! (its context and version), containers, images, networks and volumes,
//! each with its actions and details. Settings ▸ Build, Execution,
//! Deployment ▸ Docker names the `docker` program and the context.

pub mod cli;
mod provider;
pub mod registry;

use std::path::Path;

use oxide_workbench::profile::{Contributions, LanguageProfile};
use oxide_workbench::settings::SettingDef;

pub use provider::{DockerProvider, PAGE};

pub struct DockerProfile;

impl LanguageProfile for DockerProfile {
    fn id(&self) -> &'static str {
        "docker"
    }

    fn name(&self) -> &'static str {
        "Docker"
    }

    /// The `docker` CLI is installed (looked for, not run).
    fn detect(&self, _root: &Path) -> bool {
        cli::find("").is_some()
    }

    fn always(&self) -> bool {
        true
    }

    fn docs(&self) -> Vec<oxide_workbench::docs::DocPage> {
        vec![
            oxide_workbench::docs::page(
                "profile-docker",
                include_str!("../../../docs/profile-docker.md"),
            )
            .with_screenshots(crate::doc_shots::SCREENSHOTS),
        ]
    }

    fn activate(&self, _root: &Path) -> Contributions {
        Contributions {
            settings: vec![
                SettingDef::text("docker.path", "Docker executable", PAGE, "")
                    .help("The `docker` program. Empty: the one on the PATH, else where Docker Desktop, OrbStack or Homebrew installs it."),
                SettingDef::list(
                    "docker.registries",
                    "Registries",
                    PAGE,
                    oxide_ui::kit::widgets::ListItems::Text,
                )
                .help("Registries to show in the Services window (`ghcr.io`, `registry.gitlab.com`, `localhost:5000`, `docker.io` for Docker Hub), with their repositories and tags. Those you've logged in to show anyway."),
                SettingDef::text("docker.context", "Context", PAGE, "")
                    .help("The Docker context to connect to (`docker context ls`): the local daemon, or another machine's over SSH or TCP. Empty: the current one."),
            ],
            services: vec![Box::new(DockerProvider::new())],
            ..Default::default()
        }
    }
}
