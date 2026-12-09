//! Switching profiles live (D-345): the title bar's profile picker beside
//! the branch, and the switch itself.
//!
//! Every profile contributes to the project when it opens
//! (`profile::activate_each`); the project's choice (`profiles.active`:
//! Automatic, every profile that fits, or one profile alone) decides which
//! of them are live. Choosing another takes one set of contributions away
//! and puts the other's in, in place:
//! - **tool windows** are installed once and shown only while their
//!   profile is active (unavailable otherwise: the stripe button hides,
//!   an open one closes);
//! - **actions** and **background tasks** move in and out (a task keeps
//!   its state while parked, and starts the first time it's active);
//! - **settings** are declared or taken away (values kept);
//! - **excluded folders** (the Project view rescanned, search and the
//!   watcher restarted), **file icons**, **live previews**, **agents'
//!   environment**, and **language servers' settings and configuration**
//!   (servers whose command or settings changed restart);
//! - the app's own parts (the Project view's icons and views) follow
//!   through `on_switch`.

use std::path::PathBuf;

use oxide_ui::kit::widgets::PopUpButton;
use oxide_ui::kit::{Action, WidgetTree};

use crate::profile::{self, ProfileParts};
use crate::settings::{Scope, SettingDef};
use crate::{Workbench, language, live_preview};

/// The setting holding the project's choice.
pub const SETTING: &str = "profiles.active";

/// Called after a switch with the active profiles' ids: for the app's own
/// parts (its Project view).
pub type OnSwitch = Box<dyn FnMut(&mut WidgetTree, &[&'static str])>;

/// What the switch keeps: every profile's parts, and the languages' (the
/// base every profile's are added to).
#[derive(Default)]
pub struct State {
    pub parts: Vec<ProfileParts>,
    pub base_excluded: Vec<String>,
    pub base_icons: Vec<language::FileIcon>,
    /// The languages' servers, before profiles' settings are merged in.
    pub base_servers: Vec<language::LanguageServer>,
    pub base_configs: Vec<language::ServerConfig>,
    /// The choice applied, and the profiles it made active.
    pub applied: Option<String>,
    pub active: Vec<&'static str>,
    /// Which profile each of the workbench's tasks belongs to.
    pub task_owner: Vec<&'static str>,
    /// Tool windows of inactive profiles.
    pub hidden_windows: Vec<Action>,
    pub on_switch: Option<OnSwitch>,
}

/// The languages' contributions, which profiles add to.
pub struct Base {
    pub excluded: Vec<String>,
    pub icons: Vec<language::FileIcon>,
    pub servers: Vec<language::LanguageServer>,
    pub configs: Vec<language::ServerConfig>,
}

impl Workbench {
    /// The project's profiles (D-345), every one's parts, and the
    /// languages' base; the choice is applied (Automatic until the
    /// project's remembered choice is read, then that one).
    pub fn set_profiles(
        &mut self,
        tree: &mut WidgetTree,
        parts: Vec<ProfileParts>,
        base: Base,
        on_switch: OnSwitch,
    ) {
        profile::set_choice_options(&parts);
        self.settings.declare(vec![
            SettingDef::choice_with(
                SETTING,
                "Profile",
                "Languages & Frameworks",
                profile::choice_options,
                "auto",
            )
            .per_project()
            .help("Which language profiles are active: those that fit the project, or one alone."),
        ]);
        let state = &mut self.profile_state;
        state.parts = parts;
        state.base_excluded = base.excluded;
        state.base_icons = base.icons;
        state.base_servers = base.servers;
        state.base_configs = base.configs;
        state.on_switch = Some(on_switch);
        let labels = profile::choice_options(None)
            .into_iter()
            .map(|(_, l)| l)
            .collect();
        if let Some(b) = tree.get_mut::<PopUpButton>(self.profile_picker) {
            b.set_options(labels);
        }
        // Only always-on profiles (D-896): nothing to choose.
        let none = self.profile_state.parts.iter().all(|p| p.always);
        tree.set_hidden(self.profile_picker, none);
        self.apply_profiles(tree, "auto");
    }

    /// The ids of the active profiles.
    pub fn active_profiles(&self) -> &[&'static str] {
        &self.profile_state.active
    }

    /// Each frame: the picker's choice saved, and a new choice (from the
    /// picker, Settings, or the project's remembered state) applied.
    pub(crate) fn run_profiles(&mut self, tree: &mut WidgetTree) {
        if self.profile_state.parts.is_empty() {
            return;
        }
        if let Some(i) = self.profile_asked.take()
            && let Some((id, _)) = profile::choice_options(None).get(i)
        {
            self.settings
                .set(SETTING, Some(serde_json::json!(id)), Scope::Project);
        }
        let choice = self.settings.text(SETTING);
        if self.profile_state.applied.as_deref() != Some(choice.as_str()) {
            self.apply_profiles(tree, &choice);
        }
    }

    /// Make `choice`'s profiles the active ones, in place.
    pub(crate) fn apply_profiles(&mut self, tree: &mut WidgetTree, choice: &str) {
        // In Safe Mode no profile is active (D-750): no sync, no build
        // tool, nothing it would run.
        let ids = if self.safe.on {
            Vec::new()
        } else {
            profile::chosen(&self.profile_state.parts, choice)
        };
        let first = self.profile_state.applied.is_none();
        self.profile_state.applied = Some(choice.to_string());
        let changed = first || ids != self.profile_state.active;
        // The picker shows the choice.
        let at = profile::choice_options(None)
            .iter()
            .position(|(id, _)| id == choice)
            .unwrap_or(0);
        if let Some(b) = tree.get_mut_quiet::<PopUpButton>(self.profile_picker)
            && b.selected() != at
            && let Some(b) = tree.get_mut::<PopUpButton>(self.profile_picker)
        {
            b.set_selected(at);
            tree.set_needs_layout();
        }
        if !changed {
            return;
        }
        self.profile_state.active = ids.clone();
        let active = |id: &str| ids.contains(&id);

        // Tasks: an inactive profile's are parked in its parts.
        let tasks = std::mem::take(&mut self.tasks);
        let owners = std::mem::take(&mut self.profile_state.task_owner);
        // (A task without a profile, if any, stays.)
        let owners = owners.into_iter().chain(std::iter::repeat(""));
        for (task, owner) in tasks.into_iter().zip(owners) {
            match self.profile_state.parts.iter_mut().find(|p| p.id == owner) {
                Some(p) if !ids.contains(&owner) => p.contributions.tasks.push(task.0),
                _ => {
                    self.tasks.push(task);
                    self.profile_state.task_owner.push(owner);
                }
            }
        }
        let waker = self.waker.clone();
        // Services (D-896): an inactive profile's providers parked too.
        for p in &mut self.profile_state.parts {
            if active(p.id) {
                let providers = std::mem::take(&mut p.contributions.services);
                self.service_window
                    .add(providers, p.id, waker.as_ref(), &self.settings);
            } else {
                let parked = self.service_window.remove(p.id);
                p.contributions.services.extend(parked);
            }
        }
        for p in &mut self.profile_state.parts {
            if !active(p.id) {
                continue;
            }
            for mut t in std::mem::take(&mut p.contributions.tasks) {
                if let Some(w) = &waker
                    && !p.started
                {
                    // The settings first, as a task started on the first
                    // frame has them (D-160).
                    t.settings_changed(&self.settings);
                    t.start(w.clone());
                }
                self.tasks.push((t, None));
                self.profile_state.task_owner.push(p.id);
            }
            // Started now, or on the first frame with the others.
            p.started |= waker.is_some();
        }

        // Settings: declared while active (values kept either way).
        for p in &self.profile_state.parts {
            let defs = p.contributions.settings.clone();
            if active(p.id) {
                self.settings.declare(defs);
            } else {
                let keys: Vec<&str> = defs.iter().map(|d| d.key).collect();
                self.settings.undeclare(&keys);
            }
        }

        let parts: Vec<&ProfileParts> = self
            .profile_state
            .parts
            .iter()
            .filter(|p| active(p.id))
            .collect();
        self.profile_actions = parts
            .iter()
            .flat_map(|p| p.contributions.actions.iter().cloned())
            .collect();
        self.agent_env = parts
            .iter()
            .flat_map(|p| p.contributions.agent_env.iter().cloned())
            .collect();
        // Gutter checkboxes and status bar choices (D-602).
        self.gutter_toggles = parts
            .iter()
            .flat_map(|p| p.contributions.gutter_toggles.iter().cloned())
            .collect();
        self.repls = parts
            .iter()
            .flat_map(|p| p.contributions.repls.iter().cloned())
            .collect();
        self.status_choices = parts
            .iter()
            .flat_map(|p| p.contributions.status_choices.iter().cloned())
            .collect();
        self.status_labels = None;
        // How the project builds, and Run Anything's commands (D-614,
        // D-618).
        self.project_builds = parts
            .iter()
            .filter_map(|p| p.contributions.build.clone())
            .collect();
        // Libraries for the Project view (S25), read again from them.
        self.library_sources = parts
            .iter()
            .filter_map(|p| p.contributions.libraries.clone())
            .collect();
        self.scratches.libraries_gen += 1;
        self.run_anything = parts
            .iter()
            .flat_map(|p| p.contributions.run_anything.iter().cloned())
            .collect();
        // What the Terminal's Run Commands using IDE runs (S21).
        self.terminal.set_ide_commands(
            self.run_anything
                .iter()
                .map(|r| (r.word, r.configuration))
                .collect(),
        );
        self.tests_in = parts
            .iter()
            .filter_map(|p| p.contributions.tests_in)
            .collect();
        // New ▸'s items (D-752): the languages', then the profiles'.
        self.new_items = self
            .language_new_items
            .iter()
            .cloned()
            .chain(
                parts
                    .iter()
                    .flat_map(|p| p.contributions.new_items.iter().cloned()),
            )
            .collect();
        // The Project view's rows for files (D-753), and the profiles'
        // environment (D-754).
        self.file_actions = parts
            .iter()
            .flat_map(|p| p.contributions.file_actions.iter().cloned())
            .collect();
        self.profile_env = parts
            .iter()
            .filter_map(|p| p.contributions.run_env)
            .collect();
        // Notifications over the editors (D-753).
        self.editor_notices = parts
            .iter()
            .flat_map(|p| p.contributions.editor_notices.iter().cloned())
            .collect();
        self.notices_key = None;
        // Commit checks (D-652): Rust's Run rustfmt.
        self.profile_commit_checks = parts
            .iter()
            .flat_map(|p| p.contributions.commit_checks.iter().cloned())
            .collect();
        // Formatters ahead of the language servers (D-1075).
        self.profile_formatters = parts
            .iter()
            .flat_map(|p| p.contributions.formatters.iter().cloned())
            .collect();
        // The project's model, for agents (D-692), and its build files
        // (D-703).
        self.project_models = parts
            .iter()
            .filter_map(|p| p.contributions.project_model)
            .collect();
        self.build_files = parts
            .iter()
            .flat_map(|p| p.contributions.build_files.iter().copied())
            .collect();
        // Inspections (D-710): the resolver made again on the next frame.
        self.profile_inspections = parts
            .iter()
            .flat_map(|p| p.contributions.inspections.iter().cloned())
            .collect();
        self.inspections_dirty = true;
        // Completion and Go to Declaration in the tools' files (D-720).
        self.analysis.completion_sources = parts
            .iter()
            .flat_map(|p| p.contributions.completions.iter().cloned())
            .chain(self.postfix_sources.iter().cloned())
            .collect();
        self.problem_tabs = parts
            .iter()
            .flat_map(|p| p.contributions.problem_tabs.iter().cloned())
            .collect();
        self.problems.set_contributed(
            self.problem_tabs
                .iter()
                .map(|t| t.title.to_string())
                .collect(),
        );
        self.paste_checks.checks = parts
            .iter()
            .flat_map(|p| p.contributions.paste_checks.iter().cloned())
            .collect();
        self.definition_sources = parts
            .iter()
            .flat_map(|p| p.contributions.definitions.iter().cloned())
            .collect();
        let live: Vec<live_preview::LivePreviewContribution> = parts
            .iter()
            .flat_map(|p| p.contributions.live_previews.iter().cloned())
            .collect();
        let mut icons: Vec<language::FileIcon> = parts
            .iter()
            .flat_map(|p| p.contributions.file_icons.iter().cloned())
            .collect();
        icons.extend(self.profile_state.base_icons.iter().cloned());
        let kinds: Vec<oxide_ui::tree::KindOf> = parts
            .iter()
            .flat_map(|p| p.contributions.folder_kinds.iter().copied())
            .collect();
        // Their project files' reload (S22).
        self.project_reload = parts
            .iter()
            .find_map(|p| p.contributions.project_reload.clone());
        self.reload_shown = None;
        // File nesting's rules of the active profiles (S22).
        self.profile_nesting = parts
            .iter()
            .flat_map(|p| p.contributions.nested_files.iter().map(|r| r.to_string()))
            .collect();
        let mut excluded = self.profile_state.base_excluded.clone();
        excluded.extend(
            parts
                .iter()
                .flat_map(|p| p.contributions.excluded_dirs.iter().map(|d| d.to_string())),
        );
        let server_settings: Vec<(&'static str, serde_json::Value)> = parts
            .iter()
            .flat_map(|p| p.contributions.server_settings.iter().cloned())
            .collect();
        let mut configs = self.profile_state.base_configs.clone();
        configs.extend(
            parts
                .iter()
                .flat_map(|p| p.contributions.server_config.iter().copied()),
        );
        self.profiles = parts.iter().map(|p| p.name).collect();
        let hidden: Vec<Action> = self
            .profile_state
            .parts
            .iter()
            .filter(|p| !active(p.id))
            .flat_map(|p| p.windows.iter().cloned())
            .collect();
        let windows: Vec<Action> = self
            .profile_state
            .parts
            .iter()
            .flat_map(|p| p.windows.iter().cloned())
            .collect();

        self.set_live_previews(live);
        self.set_file_icons(icons);
        // Language servers: the profiles' settings over the languages'.
        let mut servers = self.profile_state.base_servers.clone();
        language::tune_servers(&mut servers, &server_settings);
        self.server_configs = configs;
        self.base_servers = servers;
        let specs = language::configured(&self.base_servers, &self.server_configs, &self.settings);
        self.analysis.reconfigure(specs, self.waker.as_ref());
        // Tool windows: an inactive profile's hide.
        self.profile_state.hidden_windows = hidden;
        for w in &windows {
            self.sync_available(tree, w);
        }
        // The Preview tool window follows the live previews (D-352), and
        // Services its providers (D-896).
        self.sync_available(tree, &Self::preview_action());
        self.sync_available(tree, &crate::services_window::action());
        // Excluded folders: the Project view, search, the index and the
        // watcher without (or with) them.
        let kinds_changed = kinds.len() != self.folders.kinds.len()
            || kinds
                .iter()
                .zip(&self.folders.kinds)
                .any(|(a, b)| !std::ptr::fn_addr_eq(*a, *b));
        if excluded != self.folders.names || kinds_changed {
            self.folders.kinds = kinds;
            self.set_excluded(excluded.clone());
            if !first {
                self.rescan_project(tree);
            }
        }
        // Their file nesting (S22), arranged into the tree.
        self.apply_project_view_appearance(tree);
        // The profiles' environment for the servers (D-754).
        self.sync_env();
        let ids = self.profile_state.active.clone();
        if let Some(f) = self.profile_state.on_switch.as_mut() {
            f(tree, &ids);
        }
        tree.set_needs_layout();
        let f = tree.frame(self.title_row);
        tree.invalidate(f);
    }

    /// The Project view and file list scanned again (excluded folders
    /// changed), and the watcher restarted with them.
    pub(crate) fn rescan_project(&mut self, tree: &mut WidgetTree) {
        let root: PathBuf = self.root_dir.clone();
        if let Ok(t) = oxide_ui::tree::FileTree::scan_rules(&root, &self.folders.rules()) {
            let files = crate::search::walk(&root, &self.excluded);
            self.apply_rescan(tree, t, files);
        }
        if let Some(w) = self.waker.clone()
            && self.watch.is_some()
        {
            let ww = w.clone();
            self.watch = crate::watch::Watch::start(
                &root,
                self.excluded.clone(),
                self.folders.rules(),
                self.watch_wanted.clone(),
                move || ww.wake(),
            )
            .ok();
        }
    }

    /// Whether this tool window's profile is active (others' are hidden).
    pub(crate) fn profile_window_shown(&self, action: &Action) -> bool {
        !self.profile_state.hidden_windows.contains(action)
    }
}
