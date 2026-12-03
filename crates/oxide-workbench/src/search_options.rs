//! Settings as Search Everywhere's options (S23, IntelliJ's): listed with
//! the actions, a switch flipped from the list, any other setting's page
//! opened.

use oxide_ui::kit::WidgetTree;

use crate::{Workbench, search, settings};

impl Workbench {
    /// Every setting with a page, as Search Everywhere's options (S23):
    /// its title, its page (`Editor ▸ General`), a switch's state now.
    pub(crate) fn search_options(&self) -> Vec<search::OptionEntry> {
        self.settings
            .defs()
            .iter()
            .filter(|d| !d.page.is_empty() && !d.title.is_empty())
            .filter(|d| !matches!(d.kind, settings::Kind::Info(_)))
            .map(|d| search::OptionEntry {
                key: d.key,
                title: d.title.to_string(),
                page: d.page.replace('/', " ▸ "),
                on: (d.kind == settings::Kind::Bool).then(|| self.settings.bool(d.key)),
            })
            .collect()
    }

    /// An option chosen in Search Everywhere (S23): a switch flips (as
    /// IntelliJ's, and says so); any other setting's page opens.
    pub(crate) fn choose_option(&mut self, tree: &mut WidgetTree, key: &str) -> bool {
        let Some(d) = self.settings.def(key).cloned() else {
            return false;
        };
        if d.kind == settings::Kind::Bool {
            let on = !self.settings.bool(d.key);
            self.settings.set(
                d.key,
                Some(serde_json::Value::from(on)),
                settings::Scope::Global,
            );
            self.save_settings();
            self.apply_settings(tree);
            self.notice = Some(format!("{}: {}", d.title, if on { "on" } else { "off" }));
        } else {
            self.settings_dialog.show(tree, &self.settings, true);
            self.settings_dialog.select_page(tree, d.page);
        }
        true
    }
}
