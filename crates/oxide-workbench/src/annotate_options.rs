//! Annotate with Git Blame's options (S24, IntelliJ's, in the
//! annotations' menu): **Options** (Ignore Whitespaces, Detect Movements
//! Within File, Detect Movements Across Files: how lines are attributed)
//! and **View** (the Author, Date, Revision and Commit Message shown, the
//! author's **Names**, and **Show Commit Timestamp**). Each is a setting
//! (Settings ▸ Version Control ▸ Git ▸ Annotate); dates follow Settings ▸
//! Appearance's date format.

use oxide_ui::kit::WidgetTree;
use oxide_ui::kit::widgets::{MenuEntry, MenuRow};
use oxide_vcs::{BlameOptions, Movements};

use crate::Workbench;
use crate::settings::{Scope, SettingDef};

pub const WHITESPACE_KEY: &str = "git.annotate_ignore_whitespace";
pub const MOVEMENTS_KEY: &str = "git.annotate_movements";
pub const AUTHOR_KEY: &str = "git.annotate_show_author";
pub const DATE_KEY: &str = "git.annotate_show_date";
pub const REVISION_KEY: &str = "git.annotate_show_revision";
pub const MESSAGE_KEY: &str = "git.annotate_show_message";
pub const NAMES_KEY: &str = "git.annotate_names";
pub const COMMIT_TIME_KEY: &str = "git.annotate_commit_time";

const PAGE: &str = "Version Control/Git";

const NAMES: [(&str, &str); 5] = [
    ("first", "First Name"),
    ("last", "Last Name"),
    ("full", "Full Name"),
    ("initials", "Initials"),
    ("email", "Email"),
];

pub fn settings() -> Vec<SettingDef> {
    vec![
        SettingDef::bool(WHITESPACE_KEY, "Ignore whitespaces", PAGE, false)
            .section("Annotate")
            .help("Lines whose only change was whitespace stay the commit's before it."),
        SettingDef::choice(
            MOVEMENTS_KEY,
            "Detect movements",
            PAGE,
            &[
                ("none", "Off"),
                ("file", "Within the file"),
                ("files", "Across files"),
            ],
            "none",
        )
        .section("Annotate")
        .help("Lines moved or copied stay the commit's that first wrote them: from elsewhere in the file, or from other files changed in the same commit too."),
        SettingDef::bool(AUTHOR_KEY, "Show author", PAGE, true).section("Annotate"),
        SettingDef::bool(DATE_KEY, "Show date", PAGE, true).section("Annotate"),
        SettingDef::bool(REVISION_KEY, "Show revision", PAGE, false).section("Annotate"),
        SettingDef::bool(MESSAGE_KEY, "Show commit message", PAGE, false).section("Annotate"),
        SettingDef::choice(
            NAMES_KEY,
            "Author's name",
            PAGE,
            &[
                ("first", "First name"),
                ("last", "Last name"),
                ("full", "Full name"),
                ("initials", "Initials"),
                ("email", "Email"),
            ],
            "first",
        )
        .section("Annotate"),
        SettingDef::bool(COMMIT_TIME_KEY, "Show commit timestamp", PAGE, false)
            .section("Annotate")
            .help("The date shown is when the commit was made, rather than authored."),
    ]
}

/// The menu's option rows (`BlameAct::Option`).
pub(crate) const WHITESPACE: u8 = 0;
pub(crate) const WITHIN: u8 = 1;
pub(crate) const ACROSS: u8 = 2;
pub(crate) const AUTHOR: u8 = 10;
pub(crate) const DATE: u8 = 11;
pub(crate) const REVISION: u8 = 12;
pub(crate) const MESSAGE: u8 = 13;
pub(crate) const COMMIT_TIME: u8 = 14;
/// Names: this plus the name's place in `NAMES`.
pub(crate) const NAME: u8 = 20;

/// An author's name as View ▸ Names says.
pub fn name_as(author: &str, email: &str, how: &str) -> String {
    let words: Vec<&str> = author.split_whitespace().collect();
    match how {
        "last" => words.last().copied().unwrap_or("").to_string(),
        "full" => author.to_string(),
        "initials" => words
            .iter()
            .filter_map(|w| w.chars().next())
            .flat_map(char::to_uppercase)
            .collect(),
        "email" => email.to_string(),
        _ => words.first().copied().unwrap_or("").to_string(),
    }
}

impl Workbench {
    /// How lines are attributed, as the settings say.
    pub(crate) fn blame_options(&self) -> BlameOptions {
        BlameOptions {
            ignore_whitespace: self.settings.bool(WHITESPACE_KEY),
            movements: match self.settings.text(MOVEMENTS_KEY).as_str() {
                "file" => Movements::WithinFile,
                "files" => Movements::AcrossFiles,
                _ => Movements::None,
            },
            ..Default::default()
        }
    }

    /// A line's annotation: what View shows of its commit (`committed`:
    /// its commit time, when known).
    pub(crate) fn annotation_label(&self, c: &oxide_vcs::Commit, committed: Option<i64>) -> String {
        let s = &self.settings;
        let mut parts: Vec<String> = Vec::new();
        if s.bool(REVISION_KEY) {
            parts.push(c.short().to_string());
        }
        if s.bool(DATE_KEY) {
            let time = committed
                .filter(|_| s.bool(COMMIT_TIME_KEY))
                .unwrap_or(c.time);
            parts.push(oxide_vcs::Commit { time, ..c.clone() }.date());
        }
        if s.bool(AUTHOR_KEY) {
            parts.push(name_as(&c.author, &c.email, &s.text(NAMES_KEY)));
        }
        if s.bool(MESSAGE_KEY) {
            let subject: String = c.summary.chars().take(40).collect();
            parts.push(subject);
        }
        parts.retain(|p| !p.is_empty());
        if parts.is_empty() {
            // Nothing chosen: the revision, so the column isn't blank.
            return c.short().to_string();
        }
        parts.join(" ")
    }

    /// The annotations' menu's Options and View submenus: each row's
    /// option and the entry, through `push` (which gives a row its id).
    pub(crate) fn annotate_option_entries(
        &self,
        push: &mut dyn FnMut(u8) -> usize,
    ) -> Vec<MenuEntry> {
        let s = &self.settings;
        let mut row = |title: &str, opt: u8, on: bool| -> MenuEntry {
            let r = MenuRow::new(title, push(opt));
            if on {
                r.icon(oxide_ui::icons::actions_checked()).into()
            } else {
                r.into()
            }
        };
        let moves = s.text(MOVEMENTS_KEY);
        let options = vec![
            row("Ignore Whitespaces", WHITESPACE, s.bool(WHITESPACE_KEY)),
            row("Detect Movements Within File", WITHIN, moves == "file"),
            row("Detect Movements Across Files", ACROSS, moves == "files"),
        ];
        let names_now = s.text(NAMES_KEY);
        let names: Vec<MenuEntry> = NAMES
            .iter()
            .enumerate()
            .map(|(i, (v, t))| row(t, NAME + i as u8, names_now == *v))
            .collect();
        let view = vec![
            row("Author", AUTHOR, s.bool(AUTHOR_KEY)),
            row("Date", DATE, s.bool(DATE_KEY)),
            row("Revision", REVISION, s.bool(REVISION_KEY)),
            row("Commit Message", MESSAGE, s.bool(MESSAGE_KEY)),
            MenuEntry::Separator,
            MenuRow::submenu("Names", names).into(),
            row(
                "Show Commit Timestamp",
                COMMIT_TIME,
                s.bool(COMMIT_TIME_KEY),
            ),
        ];
        vec![
            MenuRow::submenu("Options", options).into(),
            MenuRow::submenu("View", view).into(),
        ]
    }

    /// An option chosen: its setting changed, every annotation blamed
    /// again (Options) or labelled again (View).
    pub(crate) fn annotate_option(&mut self, tree: &mut WidgetTree, opt: u8) {
        let flip = |wb: &mut Workbench, key: &str| {
            let on = !wb.settings.bool(key);
            wb.settings
                .set(key, Some(serde_json::Value::from(on)), Scope::Global);
        };
        let set = |wb: &mut Workbench, key: &str, v: &str| {
            wb.settings
                .set(key, Some(serde_json::Value::from(v)), Scope::Global);
        };
        let reblame = match opt {
            WHITESPACE => {
                flip(self, WHITESPACE_KEY);
                true
            }
            WITHIN | ACROSS => {
                let want = if opt == WITHIN { "file" } else { "files" };
                let now = self.settings.text(MOVEMENTS_KEY);
                set(self, MOVEMENTS_KEY, if now == want { "none" } else { want });
                true
            }
            AUTHOR => {
                flip(self, AUTHOR_KEY);
                false
            }
            DATE => {
                flip(self, DATE_KEY);
                false
            }
            REVISION => {
                flip(self, REVISION_KEY);
                false
            }
            MESSAGE => {
                flip(self, MESSAGE_KEY);
                false
            }
            COMMIT_TIME => {
                flip(self, COMMIT_TIME_KEY);
                false
            }
            n if (NAME..NAME + NAMES.len() as u8).contains(&n) => {
                set(self, NAMES_KEY, NAMES[(n - NAME) as usize].0);
                false
            }
            _ => return,
        };
        self.save_settings();
        let editors: Vec<oxide_ui::kit::WidgetId> = self.blame_views.keys().copied().collect();
        for e in editors {
            if reblame {
                self.spawn_blame_view(e);
            } else {
                self.apply_annotations(tree, e);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::name_as;

    #[test]
    fn names() {
        let n = |how| name_as("Ada King Lovelace", "ada@example.com", how);
        assert_eq!(
            ["first", "last", "full", "initials", "email"].map(n),
            [
                "Ada",
                "Lovelace",
                "Ada King Lovelace",
                "AKL",
                "ada@example.com"
            ]
        );
    }
}
