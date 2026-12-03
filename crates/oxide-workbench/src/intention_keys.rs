//! Shortcuts for intentions (S23, IntelliJ's): ⌥⏎'s **Assign Shortcut…**
//! on a row's submenu makes that intention an action of its own
//! (`intention:<title>`, listed on the Keymap page as "Intention: …") and
//! records keys for it. Pressed, the keys ask for the caret's context
//! actions as ⌥⏎ does and apply the one with that title, without the
//! list; where it isn't offered, a notice says so.
//!
//! Most intentions are a language server's code actions, which come and
//! go with the caret, so an intention is known by its title: one whose
//! title names what's at the caret ("Import `Foo`") only matches there.

use oxide_ui::kit::{Action, ActionRegistry, WidgetTree};

use crate::{Workbench, settings, settings_dialog};

/// The actions' prefix; the rest is the intention's title.
pub const PREFIX: &str = "intention:";

/// The action for the intention titled `title`.
pub fn action(title: &str) -> Action {
    Action(format!("{PREFIX}{title}").into())
}

/// Its title on the Keymap page and in Find Action.
pub fn action_title(title: &str) -> String {
    format!("Intention: {title}")
}

/// Every action with a title, sorted by title, for the Keymap page.
pub(crate) fn keymap_actions(registry: &ActionRegistry) -> Vec<(Action, String)> {
    let mut actions: Vec<(Action, String)> = registry
        .entries
        .iter()
        .map(|e| (e.action.clone(), e.title.to_string()))
        .collect();
    actions.sort_by_key(|a| a.1.to_lowercase());
    actions.dedup_by(|a, b| a.0 == b.0);
    actions
}

impl Workbench {
    /// The intentions given actions, registered when the list changes.
    pub(crate) fn install_intention_actions(&mut self, registry: &mut ActionRegistry) -> bool {
        let titles = self.settings.list(settings::INTENTION_ACTIONS);
        if self.intention_actions_installed.as_ref() == Some(&titles) {
            return false;
        }
        self.intention_actions_installed = Some(titles.clone());
        registry
            .entries
            .retain(|e| !e.action.as_str().starts_with(PREFIX));
        for t in &titles {
            registry.register_owned(action(t), action_title(t));
        }
        if let Some(d) = &mut self.keymap_data {
            d.actions = keymap_actions(registry);
        }
        self.keymap_applied = None;
        true
    }

    /// ⌥⏎'s Assign Shortcut… on the row titled `title`: it becomes an
    /// action (kept in the settings), and the Keymap page opens at it,
    /// recording.
    pub(crate) fn assign_intention_shortcut(&mut self, tree: &mut WidgetTree, title: &str) {
        let mut titles = self.settings.list(settings::INTENTION_ACTIONS);
        if !titles.iter().any(|t| t == title) {
            titles.push(title.to_string());
            self.settings.set(
                settings::INTENTION_ACTIONS,
                Some(serde_json::Value::from(titles)),
                settings::Scope::Global,
            );
            self.save_settings();
        }
        // On the page at once, before the registry follows next frame.
        let a = action(title);
        if let Some(d) = &mut self.keymap_data
            && !d.actions.iter().any(|(x, _)| *x == a)
        {
            d.actions.push((a.clone(), action_title(title)));
            d.actions.sort_by_key(|x| x.1.to_lowercase());
        }
        self.assign_shortcut = Some(a);
        self.settings_dialog.show(tree, &self.settings, true);
        self.settings_dialog
            .select_page(tree, settings_dialog::KEYMAP_PAGE);
    }

    /// An intention's action performed: the caret's context actions
    /// asked for, and the one titled `title` applied when they come.
    pub(crate) fn perform_intention_action(&mut self, title: &str) -> bool {
        let Some(editor) = self.editors.active().map(|d| d.editor) else {
            self.notice = Some(format!("“{title}” needs an editor"));
            return true;
        };
        self.wanted_intention = Some(title.to_string());
        self.pending_actions = Some(editor);
        true
    }
}
