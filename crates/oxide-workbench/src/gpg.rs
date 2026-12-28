//! Signing commits with GPG (S24, IntelliJ's): **Configure GPG Key…**
//! (Settings ▸ Version Control ▸ Git, Commit) chooses whether the
//! repository's commits are signed and with which of GnuPG's secret keys
//! (`commit.gpgsign` and `user.signingkey` in its config); the log marks
//! signed commits and a commit's details say whose signature it is.

use std::cell::Cell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;

use oxide_git::signing::{SecretKey, SigningConfig};
use oxide_ui::kit::view::{Component, State, View, ViewCx, ViewExt, label, picker, toggle};
use oxide_ui::kit::widgets::Dialog;
use oxide_ui::kit::{Action, WidgetId, WidgetTree};
use oxide_ui::vstack;

use crate::Workbench;
use crate::settings::SettingDef;

/// Configure GPG Key…
pub const CONFIGURE: Action = Action::new("git.configureGpgKey");
const BUTTON_KEY: &str = "git.gpg_key";

pub fn settings() -> Vec<SettingDef> {
    vec![
        SettingDef::button(
            BUTTON_KEY,
            "Configure GPG Key…",
            "Version Control/Git",
            CONFIGURE,
        )
        .section("Commit")
        .help("Whether this repository's commits are signed, and with which GPG key."),
    ]
}

/// The dialog's form: Sign commits, and the key.
#[derive(Clone)]
struct Form {
    keys: Vec<SecretKey>,
    start: SigningConfig,
    sign: Rc<Cell<Option<State<bool>>>>,
    key: Rc<Cell<Option<State<String>>>>,
}

impl PartialEq for Form {
    fn eq(&self, o: &Self) -> bool {
        Rc::ptr_eq(&self.sign, &o.sign)
    }
}

impl Component for Form {
    fn body(&self, cx: &mut ViewCx) -> impl View {
        let start = self.start.clone();
        let first = self.keys.first().map(|k| k.id.clone()).unwrap_or_default();
        let sign = cx.state(|| start.sign);
        let key = cx.state(|| start.key.clone().unwrap_or(first));
        self.sign.set(Some(sign));
        self.key.set(Some(key));
        let mut options: Vec<(String, String)> = self
            .keys
            .iter()
            .map(|k| (k.id.clone(), format!("{}  {}", k.id, k.user)))
            .collect();
        // A key set in git's config that GnuPG didn't list: kept.
        if let Some(k) = &self.start.key
            && !options.iter().any(|(id, _)| id == k)
        {
            options.insert(0, (k.clone(), format!("{k}  (not found)")));
        }
        let note = if options.is_empty() {
            "No GPG secret keys found: make one with gpg --full-generate-key."
        } else {
            "Sets commit.gpgsign and user.signingkey in this repository's config."
        };
        vstack![
            toggle("Sign commits with GPG key", sign),
            label("Signing key:").size(12.0),
            picker(options, key).width(420.0),
            label(note).size(11.0).wrap(),
        ]
        .spacing(8.0)
        .padding(4.0)
        .frame(Some(440.0), None)
    }
}

/// The dialog open: its answer, the form's values, and the repository.
pub(crate) struct Configuring {
    overlay: WidgetId,
    choice: Rc<Cell<Option<usize>>>,
    sign: Rc<Cell<Option<State<bool>>>>,
    key: Rc<Cell<Option<State<String>>>>,
    root: PathBuf,
}

impl Workbench {
    /// Configure GPG Key…: GnuPG's keys and the repository's config read
    /// off the UI thread, then the dialog.
    pub(crate) fn configure_gpg_key(&mut self) {
        if self.git.git_root().is_none() {
            self.notice = Some("Configure GPG Key: the project isn't in a Git repository".into());
            return;
        }
        self.git.spawn(|root| {
            let config = oxide_git::signing::signing_config(root);
            // No GnuPG: no keys, and the dialog says how to make one.
            let keys = oxide_git::signing::secret_keys(root).unwrap_or_default();
            crate::git::Done::GpgKeys(root.to_path_buf(), keys, config)
        });
    }

    /// GnuPG's keys read: the dialog.
    pub(crate) fn show_gpg_dialog(
        &mut self,
        tree: &mut WidgetTree,
        root: PathBuf,
        keys: Vec<SecretKey>,
        config: SigningConfig,
    ) {
        let form = Form {
            keys,
            start: config,
            sign: Rc::default(),
            key: Rc::default(),
        };
        let (sign, key) = (form.sign.clone(), form.key.clone());
        let (overlay, choice) = Dialog::show_with(
            tree,
            "Configure GPG Key",
            &[],
            Some(Box::new(move |tree: &mut WidgetTree, body: WidgetId| {
                oxide_ui::kit::view::hosting(tree, body, form);
            })),
            &["OK", "Cancel"],
            0,
            1,
        );
        self.gpg_dialog = Some(Configuring {
            overlay,
            choice,
            sign,
            key,
            root,
        });
    }

    /// Each frame: the dialog's answer, written to the repository's config.
    pub(crate) fn run_gpg_dialog(&mut self, tree: &mut WidgetTree) {
        let Some(d) = self.gpg_dialog.take() else {
            return;
        };
        let Some(c) = d.choice.get() else {
            if tree.is_overlay(d.overlay) {
                self.gpg_dialog = Some(d);
            }
            return;
        };
        tree.close_overlay(d.overlay);
        if c != 0 {
            return;
        }
        let sign = d.sign.get().is_some_and(|s| s.get());
        let key = d.key.get().map(|k| k.get()).filter(|k| !k.is_empty());
        if sign && key.is_none() {
            self.notice = Some("Configure GPG Key: there's no key to sign with".into());
            return;
        }
        self.git.run_at(&d.root, "Configure GPG Key", move |root| {
            oxide_git::signing::set_signing(root, sign, key.as_deref())
        });
    }

    /// The log's commits: which are signed (S24), for those not yet
    /// checked, each in its repository, off the UI thread.
    pub(crate) fn check_signatures(&mut self, ids: Vec<String>) {
        let fresh: Vec<String> = ids
            .into_iter()
            .filter(|id| self.signatures_checked.insert(id.clone()))
            .collect();
        if fresh.is_empty() {
            return;
        }
        let mut by_root: HashMap<PathBuf, Vec<String>> = HashMap::new();
        for id in fresh {
            let root = self
                .git
                .commit_root(&id)
                .unwrap_or_else(|| self.root_dir.clone());
            by_root.entry(root).or_default().push(id);
        }
        for (root, ids) in by_root {
            self.git.spawn_at(&root, move |root| {
                crate::git::Done::SignatureMarks(
                    oxide_git::signing::signature_marks(root, &ids).unwrap_or_default(),
                )
            });
        }
    }

    /// A commit selected: its signature, for its details.
    pub(crate) fn check_signature(&mut self, at: &std::path::Path, id: String) {
        self.git
            .spawn_at(at, move |root| crate::git::Done::Signature {
                result: oxide_git::signing::signature(root, &id),
                commit: id,
            });
    }

    /// Answer the dialog (tests): sign or not, the key, OK.
    #[cfg(test)]
    pub(crate) fn answer_gpg_for_tests(&self, sign: bool, key: &str) {
        if let Some(d) = &self.gpg_dialog {
            if let Some(s) = d.sign.get() {
                s.set(sign);
            }
            if let Some(k) = d.key.get() {
                k.set(key.to_string());
            }
            d.choice.set(Some(0));
        }
    }
}
