//! Reloading the project after its build files change (S22), as
//! IntelliJ's Settings ▸ Build, Execution, Deployment ▸ Build Tools:
//! "Reload project after changes in the build scripts" on any change, on
//! external changes only (the default), or never; otherwise the build
//! file's editors show a floating **Load Changes** button (⇧⌘I), as
//! IntelliJ's Load Cargo Changes. A profile names its project files and
//! the action that reloads (`profile::ProjectReload`).

use std::path::{Path, PathBuf};

use oxide_editor::{EditorView, FloatingButton};
use oxide_ui::kit::{Action, WidgetTree};

use crate::Workbench;

/// The policy: `any`, `external` or `never`.
pub const RELOAD: &str = "build_tools.reload";
/// Load the build files' changes now (IntelliJ's Load Changes, ⇧⌘I).
pub const LOAD_CHANGES: Action = Action::new("ide.loadBuildChanges");

/// When the project reloads by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Policy {
    Any,
    External,
    Never,
}

impl Policy {
    pub fn from_setting(v: &str) -> Self {
        match v {
            "any" => Self::Any,
            "never" => Self::Never,
            _ => Self::External,
        }
    }

    /// Whether a change reloads by itself, else waits for the button.
    pub fn reloads(self, external: bool) -> bool {
        match self {
            Self::Any => true,
            Self::External => external,
            Self::Never => false,
        }
    }
}

pub fn settings() -> Vec<crate::settings::SettingDef> {
    vec![
        crate::settings::SettingDef::choice(
            RELOAD,
            "Reload project after changes in the build scripts",
            "Build, Execution, Deployment/Build Tools",
            &[
                ("any", "Any changes"),
                ("external", "External changes"),
                ("never", "Never: show the Load Changes button"),
            ],
            "external",
        )
        .per_project()
        .help("External changes are those made outside OxIDE's editors (a pull, a checkout, another app). Changes that don't reload the project by themselves show a Load Changes button in the build file's editor (⇧⌘I)."),
    ]
}

impl Workbench {
    fn reload_policy(&self) -> Policy {
        Policy::from_setting(&self.settings.text(RELOAD))
    }

    /// Whether `path`'s change on disk came from outside OxIDE: no open
    /// editor of it was saved with what's on disk now.
    fn changed_outside(&self, tree: &mut WidgetTree, path: &Path) -> bool {
        let Ok((disk, _)) = oxide_text::read_text(path) else {
            return true;
        };
        let hash = oxide_text::hash_text(&disk);
        !self.all_docs().iter().any(|(id, p)| {
            p == path
                && tree
                    .get_mut_quiet::<EditorView>(*id)
                    .is_some_and(|e| e.buffer.saved_hash() == Some(hash))
        })
    }

    /// Files changed on disk (D-117): a build file's change reloads the
    /// project, or waits for Load Changes, as the policy says.
    pub(crate) fn reload_files_changed(&mut self, tree: &mut WidgetTree, paths: &[PathBuf]) {
        let Some(r) = self.project_reload.clone() else {
            return;
        };
        let changed: Vec<&PathBuf> = paths.iter().filter(|p| r.applies(p)).collect();
        if changed.is_empty() {
            return;
        }
        let external = changed.iter().any(|p| self.changed_outside(tree, p));
        if self.reload_policy().reloads(external) {
            self.reload_now(tree);
        } else {
            self.reload_pending = true;
        }
    }

    /// Build files edited in OxIDE (this frame's edits): the button shows
    /// until they're loaded, whatever the policy (IntelliJ's).
    pub(crate) fn reload_edited(&mut self, paths: &[PathBuf]) {
        if let Some(r) = &self.project_reload
            && paths.iter().any(|p| r.applies(p))
        {
            self.reload_pending = true;
        }
    }

    /// Load Changes: the build files' editors saved, then the profile's
    /// reload.
    pub(crate) fn reload_now(&mut self, tree: &mut WidgetTree) {
        let Some(r) = self.project_reload.clone() else {
            return;
        };
        let editors: Vec<_> = self
            .all_docs()
            .into_iter()
            .filter(|(_, p)| r.applies(p))
            .map(|(id, _)| id)
            .collect();
        for id in editors {
            if let Some(e) = tree.get_mut_quiet::<EditorView>(id)
                && e.is_dirty()
            {
                e.save();
            }
        }
        self.reload_pending = false;
        self.reloads += 1;
        if let Some(w) = &self.waker {
            let a = r.action.clone();
            for (t, _) in &mut self.tasks {
                if t.perform(&a, w) {
                    break;
                }
            }
        }
    }

    /// The build files' editors show the button while changes wait (each
    /// frame; nothing done unless the state or the editors changed).
    pub(crate) fn sync_reload_buttons(&mut self, tree: &mut WidgetTree) {
        let docs = self.all_docs();
        let key = (
            self.reload_pending,
            docs.len(),
            self.project_reload.is_some(),
        );
        if self.reload_shown == Some(key) {
            return;
        }
        self.reload_shown = Some(key);
        let r = self.project_reload.clone();
        for (id, p) in docs {
            let button = r
                .as_ref()
                .filter(|r| self.reload_pending && r.applies(&p))
                .map(|r| FloatingButton {
                    icon: oxide_ui::icons::refresh().clone(),
                    tip: format!("{} (⇧⌘I)", r.title),
                    action: LOAD_CHANGES,
                });
            if let Some(e) = tree.get_mut_quiet::<EditorView>(id) {
                let rects = e.set_floating_button(button);
                for rect in rects {
                    tree.invalidate(rect);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_policy_decides() {
        assert!(Policy::from_setting("any").reloads(false));
        assert!(Policy::from_setting("external").reloads(true));
        assert!(!Policy::from_setting("external").reloads(false));
        assert!(!Policy::from_setting("never").reloads(true));
        assert_eq!(Policy::from_setting(""), Policy::External);
    }

    /// External changes reload; an edit in OxIDE shows the button until
    /// Load Changes saves and reloads; Never always waits.
    #[test]
    fn changes_reload_or_wait_for_the_button() {
        use crate::profile::ProjectReload;
        // (A task's perform needs a live window's waker: the reloads
        // started are counted instead.)
        let (mut tree, mut wb, dir) = crate::tests::bench_for_tests();
        wb.project_reload = Some(ProjectReload {
            names: vec!["build.manifest"],
            title: "Load Tool Changes",
            action: Action::new("tool.reload"),
        });
        let manifest = dir.join("build.manifest");
        std::fs::write(&manifest, "a\n").unwrap();
        // Changed outside (no editor saved it): reloaded.
        wb.reload_files_changed(&mut tree, std::slice::from_ref(&manifest));
        assert_eq!(wb.reloads, 1);
        assert!(!wb.reload_pending);
        // Edited and saved in OxIDE: the button, no reload.
        let i = wb.open(&mut tree, &manifest).unwrap();
        let editor = wb.editors.docs[i].editor;
        {
            let e = tree.get_mut_quiet::<EditorView>(editor).unwrap();
            e.buffer.insert("b");
            e.save();
        }
        wb.reload_edited(std::slice::from_ref(&manifest));
        wb.reload_files_changed(&mut tree, std::slice::from_ref(&manifest));
        assert_eq!(wb.reloads, 1);
        assert!(wb.reload_pending);
        wb.sync_reload_buttons(&mut tree);
        let tip = tree
            .get_mut_quiet::<EditorView>(editor)
            .and_then(|e| e.floating_button().map(|b| b.tip.clone()));
        assert_eq!(tip.as_deref(), Some("Load Tool Changes (⇧⌘I)"));
        // Load Changes: reloaded, the button gone.
        assert!(wb.perform_action_without_cx(&mut tree, &LOAD_CHANGES));
        assert_eq!(wb.reloads, 2);
        wb.sync_reload_buttons(&mut tree);
        assert!(
            tree.get_mut_quiet::<EditorView>(editor)
                .unwrap()
                .floating_button()
                .is_none()
        );
        // Never: even an outside change waits.
        wb.settings.set(
            RELOAD,
            Some(serde_json::json!("never")),
            crate::settings::Scope::Global,
        );
        std::fs::write(&manifest, "c\n").unwrap();
        wb.reload_files_changed(&mut tree, std::slice::from_ref(&manifest));
        assert_eq!(wb.reloads, 2);
        assert!(wb.reload_pending);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
