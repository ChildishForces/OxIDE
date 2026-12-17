//! LightEdit (S23, IntelliJ's `idea -e`): `oxide -e FILE` opens files in
//! a window of their own without their project: the editor only, no tool
//! windows, nothing of a project run (language servers, version control,
//! build tools, agents) and nothing remembered. A banner over the editor
//! says so and offers to open the file's project; later `-e` files open
//! in the same window.

use oxide_ui::kit::{Action, WidgetTree};

use crate::Workbench;
use crate::profile::{Notice, NoticeLink};

/// The banner's Open Project: the active file's project in a window of
/// its own.
pub const OPEN_PROJECT: Action = Action::new("ide.lightEditOpenProject");

/// LightEdit's banner.
pub fn notice() -> Notice {
    Notice {
        text: "LightEdit mode: this file is open without its project, so code insight and the project's tools are off.".into(),
        links: vec![
            ("Open Project".into(), NoticeLink::Action(OPEN_PROJECT)),
            ("Read more".into(), NoticeLink::Doc("editor#lightedit")),
        ],
        warning: false,
    }
}

impl Workbench {
    /// This window in LightEdit: what a project would run held, the tool
    /// windows hidden, nothing remembered.
    pub(crate) fn enter_light_edit(&mut self, tree: &mut WidgetTree) {
        self.light_edit = true;
        self.persist = false;
        self.analysis.hold(true);
        self.git.hold(true);
        self.agents.held = true;
        for s in self.stripes {
            tree.set_hidden(s, true);
        }
        // Nothing to run: no configurations, no ▶ in the gutter.
        tree.set_hidden(self.run_widget, true);
        // Nor a companion: it keeps no state.
        self.companion.turned_on = None;
        self.run_markers.clear();
        for a in 0..self.areas.len() {
            if self.area_visible(tree, a) {
                self.areas[a].shown = None;
                self.set_area_visible(tree, a, false, false);
            }
        }
        self.notices_key = None;
        tree.set_needs_layout();
    }

    /// Whether this is a LightEdit window.
    pub fn in_light_edit(&self) -> bool {
        self.light_edit
    }

    /// Open Project (the banner's): the active file's project, where
    /// OxIDE finds it (as `oxide FILE` would).
    pub(crate) fn light_edit_open_project(&mut self) -> bool {
        let Some(path) = self.editors.active().map(|d| d.path.clone()) else {
            return false;
        };
        self.projects_to_open.push(path);
        true
    }
}
