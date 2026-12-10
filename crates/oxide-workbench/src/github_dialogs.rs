//! Git ▸ GitHub ▸ Manage Accounts… (S15), IntelliJ's GitHub accounts: the
//! signed-in accounts (the default first), + to log in (with a token, or
//! with the GitHub CLI's account, D-880), − to log out (the token
//! forgotten), and Set as Default. Log In with Token asks the server
//! (github.com, or a GitHub Enterprise host) and the token, with
//! Generate… opening the server's page for a new token with the scopes
//! OxIDE needs; the workbench checks the token before keeping it, and a
//! refused one opens the form again with GitHub's reason.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use oxide_ui::kit::taffy::{Dimension, Style};
use oxide_ui::kit::widgets::{
    ContextMenu, Dialog, IconBar, Label, Link, ListView, MenuRow, Panel, StyledRow, TextField,
};
use oxide_ui::kit::{WidgetId, WidgetTree};

use crate::github::Account;

/// What the dialog asks of the workbench.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AccountsAsk {
    /// Check the token, then keep it with its account.
    Token {
        server: String,
        token: String,
    },
    /// The GitHub CLI's token for `server`.
    Cli {
        server: String,
    },
    Remove(Account),
    SetDefault(Account),
    /// A web page to open (Generate…).
    Open(String),
    Close,
}

/// The token scopes OxIDE asks for: repositories and their pull requests,
/// workflows (pushing changes to them), organizations (their
/// repositories), gists.
pub const SCOPES: &str = "repo,workflow,read:org,gist";

/// A new token's page on `server`, the scopes ticked.
pub fn new_token_url(server: &str) -> String {
    let host = if server.starts_with("http") {
        server.to_string()
    } else {
        format!("https://{server}")
    };
    format!("{host}/settings/tokens/new?scopes={SCOPES}&description=OxIDE")
}

/// Which hosting service the accounts are on (S24: GitHub or GitLab):
/// its name, its public server, a new token's page, and whether a CLI's
/// account can be taken.
#[derive(Clone, Copy)]
pub struct Forge {
    pub name: &'static str,
    pub server: &'static str,
    pub token_url: fn(&str) -> String,
    pub cli: Option<&'static str>,
}

pub const GITHUB: Forge = Forge {
    name: "GitHub",
    server: "github.com",
    token_url: new_token_url,
    cli: Some("Use GitHub CLI's Account"),
};

#[derive(Default)]
struct Shared {
    accounts: Vec<Account>,
    selected: Option<usize>,
    /// + (0), − (1), Set as Default (2); + under its button.
    pressed: Option<(usize, (f32, f32))>,
}

/// Log In with Token's form, open over the list.
struct TokenForm {
    overlay: WidgetId,
    choice: Rc<Cell<Option<usize>>>,
    server: Rc<RefCell<String>>,
    token: Rc<RefCell<String>>,
    generate: Rc<Cell<bool>>,
}

pub struct AccountsDialog {
    pub overlay: WidgetId,
    choice: Rc<Cell<Option<usize>>>,
    shared: Rc<RefCell<Shared>>,
    list: Rc<Cell<Option<WidgetId>>>,
    form: Option<TokenForm>,
    /// +'s menu.
    menu: Option<(WidgetId, Rc<Cell<Option<usize>>>)>,
    /// A login being checked: its server (the form opens again if it fails).
    checking: Option<String>,
    forge: Forge,
}

fn row(a: &Account, first: bool) -> StyledRow {
    let detail = format!(
        "    {}{}",
        a.server,
        if first { "  \u{b7}  default" } else { "" }
    );
    let text = format!("{}{detail}", a.login);
    StyledRow {
        spans: vec![(
            a.login.len()..text.len(),
            oxide_ui::theme::UI_TEXT_SECONDARY.get().into(),
        )],
        text,
        ..Default::default()
    }
}

impl AccountsDialog {
    pub fn show(tree: &mut WidgetTree, accounts: Vec<Account>) -> Self {
        Self::show_for(tree, accounts, GITHUB)
    }

    /// The accounts of `forge` (S24: GitLab's too).
    pub fn show_for(tree: &mut WidgetTree, accounts: Vec<Account>, forge: Forge) -> Self {
        let title = format!("{} Accounts", forge.name);
        let labeled = format!("{} accounts", forge.name);
        let shared = Rc::new(RefCell::new(Shared {
            selected: (!accounts.is_empty()).then_some(0),
            accounts,
            ..Default::default()
        }));
        let list: Rc<Cell<Option<WidgetId>>> = Rc::default();
        let (sh, l) = (shared.clone(), list.clone());
        let (overlay, choice) = Dialog::show_with(
            tree,
            &title,
            &[],
            Some(Box::new(move |tree: &mut WidgetTree, body: WidgetId| {
                let frame = tree.add_child(
                    body,
                    Panel::new(Style {
                        flex_direction: oxide_ui::kit::taffy::FlexDirection::Column,
                        size: oxide_ui::kit::taffy::Size {
                            width: Dimension::length(480.0),
                            height: Dimension::length(180.0),
                        },
                        ..Default::default()
                    })
                    .focus_frame(),
                );
                let s0 = sh.clone();
                tree.add_child(
                    frame,
                    IconBar::new(vec![
                        (oxide_ui::icons::general_add().clone(), "Add Account".into()),
                        (oxide_ui::icons::general_remove().clone(), "Log Out".into()),
                        (
                            oxide_ui::icons::actions_checked().clone(),
                            "Set as Default".into(),
                        ),
                    ])
                    .on_click(move |cx, i| {
                        let b = cx.bounds();
                        s0.borrow_mut().pressed = Some((i, (b.x, b.y + b.h + 2.0)));
                    }),
                );
                let (s1, s2) = (sh.clone(), sh.clone());
                let n = sh.borrow().accounts.len();
                let id = tree.add_child(
                    frame,
                    ListView::styled(n, move |i| {
                        s1.borrow()
                            .accounts
                            .get(i)
                            .map(|a| row(a, i == 0))
                            .unwrap_or_default()
                    })
                    .labeled(&labeled)
                    .on_select(move |_, i| s2.borrow_mut().selected = Some(i)),
                );
                if let Some(v) = tree.get_mut::<ListView>(id) {
                    v.selected = (n > 0).then_some(0);
                }
                tree.set_focus(Some(id));
                l.set(Some(id));
            })),
            &["OK"],
            0,
            0,
        );
        Self {
            overlay,
            choice,
            shared,
            list,
            form: None,
            menu: None,
            checking: None,
            forge,
        }
    }

    /// The accounts again (after a change); a new one selected.
    pub fn set_accounts(
        &mut self,
        tree: &mut WidgetTree,
        accounts: Vec<Account>,
        select: Option<&Account>,
    ) {
        let (n, sel) = {
            let mut s = self.shared.borrow_mut();
            s.accounts = accounts;
            let n = s.accounts.len();
            s.selected = select
                .and_then(|a| s.accounts.iter().position(|x| x == a))
                .or(s.selected.map(|i| i.min(n.saturating_sub(1))))
                .filter(|_| n > 0);
            (n, s.selected)
        };
        if let Some(id) = self.list.get()
            && let Some(v) = tree.get_mut::<ListView>(id)
        {
            v.set_rows(n);
            v.selected = sel;
            v.refresh();
        }
    }

    /// A login checked: done, or the form again with why it failed.
    pub fn logged_in(&mut self, tree: &mut WidgetTree, result: Result<(), String>) {
        let Some(server) = self.checking.take() else {
            return;
        };
        if let Err(e) = result {
            self.open_form(tree, &server, Some(&e));
        }
    }

    fn open_form(&mut self, tree: &mut WidgetTree, server: &str, error: Option<&str>) {
        let (sv, tk, gen_) = (
            Rc::new(RefCell::new(server.to_string())),
            Rc::new(RefCell::new(String::new())),
            Rc::new(Cell::new(false)),
        );
        let (s2, t2, g2) = (sv.clone(), tk.clone(), gen_.clone());
        let (server0, err) = (server.to_string(), error.map(str::to_string));
        let placeholder = self.forge.server;
        let content: oxide_ui::kit::widgets::DialogContent = Box::new(move |tree, body| {
            tree.add_child(body, Label::new("Server:"));
            let mut f = TextField::new(placeholder)
                .width(380.0)
                .on_change(move |_, t| *s2.borrow_mut() = t.to_string());
            f.set_text(&server0);
            tree.add_child(body, f);
            tree.add_child(body, Label::new("Token:"));
            let tf = tree.add_child(
                body,
                TextField::new("")
                    .secure()
                    .width(380.0)
                    .on_change(move |_, t| *t2.borrow_mut() = t.to_string()),
            );
            tree.add_child(body, Link::new("Generate…").on_click(move |_| g2.set(true)));
            if let Some(e) = &err {
                tree.add_child(
                    body,
                    Label::new(e.clone()).color(oxide_ui::theme::ERROR_TEXT),
                );
            }
            tree.set_focus(Some(tf));
        });
        let (overlay, choice) = Dialog::show_with(
            tree,
            "Log In with Token",
            &[],
            Some(content),
            &["Log In", "Cancel"],
            0,
            1,
        );
        self.form = Some(TokenForm {
            overlay,
            choice,
            server: sv,
            token: tk,
            generate: gen_,
        });
    }

    /// Each frame: what's asked.
    pub fn sync(&mut self, tree: &mut WidgetTree) -> Vec<AccountsAsk> {
        let mut out = Vec::new();
        if let Some(f) = &self.form {
            if f.generate.take() {
                let server = crate::github::normalize_server(&f.server.borrow());
                out.push(AccountsAsk::Open((self.forge.token_url)(&server)));
            }
            let Some(c) = f.choice.take() else {
                return out;
            };
            let f = self.form.take().expect("open");
            tree.close_overlay(f.overlay);
            if c == 0 {
                let server = crate::github::normalize_server(&f.server.borrow());
                let token = f.token.borrow().trim().to_string();
                if token.is_empty() {
                    self.open_form(tree, &server, Some("Enter a token"));
                    return out;
                }
                self.checking = Some(server.clone());
                out.push(AccountsAsk::Token { server, token });
            }
            return out;
        }
        if let Some((o, picked)) = &self.menu {
            if let Some(i) = picked.take() {
                tree.close_overlay(*o);
                self.menu = None;
                if i == 0 {
                    self.open_form(tree, self.forge.server, None);
                } else {
                    self.checking = Some(self.forge.server.into());
                    out.push(AccountsAsk::Cli {
                        server: self.forge.server.into(),
                    });
                }
            } else if !tree.is_overlay(*o) {
                self.menu = None;
            }
            return out;
        }
        if self.checking.is_some() {
            return out;
        }
        if self.choice.take().is_some() {
            tree.close_overlay(self.overlay);
            out.push(AccountsAsk::Close);
            return out;
        }
        let pressed = self.shared.borrow_mut().pressed.take();
        let selected = {
            let s = self.shared.borrow();
            s.selected.and_then(|i| s.accounts.get(i).cloned())
        };
        match (pressed, selected) {
            (Some((0, at)), _) => {
                let picked: Rc<Cell<Option<usize>>> = Rc::default();
                let o = ContextMenu::show(
                    tree,
                    std::iter::once(MenuRow::new("Log In with Token…", 0).into())
                        .chain(self.forge.cli.map(|t| MenuRow::new(t, 1).into()))
                        .collect(),
                    at,
                    picked.clone(),
                );
                self.menu = Some((o, picked));
            }
            (Some((1, _)), Some(a)) => out.push(AccountsAsk::Remove(a)),
            (Some((2, _)), Some(a)) => out.push(AccountsAsk::SetDefault(a)),
            _ => {}
        }
        out
    }

    #[cfg(test)]
    pub fn login_for_tests(&mut self, tree: &mut WidgetTree, server: &str, token: &str) {
        self.open_form(tree, server, None);
        if let Some(f) = &self.form {
            *f.token.borrow_mut() = token.to_string();
            f.choice.set(Some(0));
        }
    }

    #[cfg(test)]
    pub fn cancel_form_for_tests(&self) {
        if let Some(f) = &self.form {
            f.choice.set(Some(1));
        }
    }

    #[cfg(test)]
    pub fn form_open_for_tests(&self) -> bool {
        self.form.is_some()
    }

    #[cfg(test)]
    pub fn press_for_tests(&self, i: usize, select: usize) {
        let mut s = self.shared.borrow_mut();
        s.selected = Some(select);
        s.pressed = Some((i, (0.0, 0.0)));
    }
}

/// Create Pull Request (S15), IntelliJ's: the branch to merge into (the
/// repository's default first), the title (the branch's first commit's)
/// and description (its commits' messages), and Draft. The current
/// branch is what's merged; it's pushed first if the remote hasn't got it.
pub struct CreatePrDialog {
    pub overlay: WidgetId,
    choice: Rc<Cell<Option<usize>>>,
    base: Rc<Cell<usize>>,
    bases: Vec<String>,
    title: Rc<RefCell<String>>,
    draft: Rc<Cell<bool>>,
    editor: Rc<Cell<Option<WidgetId>>>,
}

/// Create Pull Request's answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewPr {
    pub base: String,
    pub title: String,
    pub body: String,
    pub draft: bool,
}

impl CreatePrDialog {
    pub fn show(
        tree: &mut WidgetTree,
        head: &str,
        bases: Vec<String>,
        title: &str,
        body: &str,
    ) -> Self {
        let (base, t, draft, editor) = (
            Rc::new(Cell::new(0)),
            Rc::new(RefCell::new(title.to_string())),
            Rc::new(Cell::new(false)),
            Rc::<Cell<Option<WidgetId>>>::default(),
        );
        let (b2, t2, d2, e2) = (base.clone(), t.clone(), draft.clone(), editor.clone());
        let (head, list, title0, body0) = (
            head.to_string(),
            bases.clone(),
            title.to_string(),
            body.to_string(),
        );
        let (overlay, choice) = Dialog::show_with(
            tree,
            "Create Pull Request",
            &[],
            Some(Box::new(move |tree: &mut WidgetTree, body: WidgetId| {
                use oxide_ui::kit::widgets::{PopUpButton, Toggle};
                tree.add_child(
                    body,
                    Label::new(format!("Merge {head} into:"))
                        .color(oxide_ui::theme::UI_TEXT_SECONDARY),
                );
                tree.add_child(
                    body,
                    PopUpButton::new(list.clone(), 0)
                        .width(300.0)
                        .on_change(move |_, i| b2.set(i)),
                );
                tree.add_child(body, Label::new("Title:"));
                let mut f = TextField::new("")
                    .width(520.0)
                    .on_change(move |_, s| *t2.borrow_mut() = s.to_string());
                f.set_text(&title0);
                let tf = tree.add_child(body, f);
                tree.add_child(body, Label::new("Description:"));
                let frame = tree.add_child(
                    body,
                    Panel::new(Style {
                        size: oxide_ui::kit::taffy::Size {
                            width: Dimension::length(520.0),
                            height: Dimension::length(160.0),
                        },
                        ..Default::default()
                    })
                    .focus_frame(),
                );
                let view = oxide_editor::EditorView::new(&body0, None, Box::new(|_| Vec::new()))
                    .plain("Description");
                e2.set(Some(tree.add_child(frame, view)));
                tree.add_child(
                    body,
                    Toggle::new("Create as draft", false).on_change(move |_, on| d2.set(on)),
                );
                tree.set_focus(Some(tf));
            })),
            &["Create Pull Request", "Cancel"],
            0,
            1,
        );
        Self {
            overlay,
            choice,
            base,
            bases,
            title: t,
            draft,
            editor,
        }
    }

    /// `Some(Some(pr))` once created, `Some(None)` cancelled.
    pub fn sync(&mut self, tree: &mut WidgetTree) -> Option<Option<NewPr>> {
        let empty = self.title.borrow().trim().is_empty();
        Dialog::set_default_enabled(tree, self.overlay, !empty);
        let c = self.choice.take()?;
        if c == 0 && empty {
            return None;
        }
        let body = self
            .editor
            .get()
            .and_then(|e| tree.get_mut_quiet::<oxide_editor::EditorView>(e))
            .map(|e| e.buffer.text())
            .unwrap_or_default();
        tree.close_overlay(self.overlay);
        if c != 0 {
            return Some(None);
        }
        Some(Some(NewPr {
            base: self.bases.get(self.base.get()).cloned().unwrap_or_default(),
            title: self.title.borrow().trim().to_string(),
            body: body.trim_end().to_string(),
            draft: self.draft.get(),
        }))
    }

    #[cfg(test)]
    pub fn create_for_tests(&self) {
        self.choice.set(Some(0));
    }
}

/// Request Reviews… (S15): the repository's collaborators, ticked to ask
/// them to review (those already asked ticked).
pub struct ReviewersDialog {
    pub overlay: WidgetId,
    choice: Rc<Cell<Option<usize>>>,
    people: Rc<RefCell<Vec<(String, bool)>>>,
}

impl ReviewersDialog {
    pub fn show(tree: &mut WidgetTree, people: Vec<(String, bool)>) -> Self {
        Self::show_titled(tree, "Request Reviews", "Reviewers", "Request", people)
    }

    /// The same list for something else to tick (D-1148: a pull request's
    /// labels or assignees): its title, the list's name and the button.
    pub fn show_titled(
        tree: &mut WidgetTree,
        title: &str,
        list: &'static str,
        button: &str,
        people: Vec<(String, bool)>,
    ) -> Self {
        let people = Rc::new(RefCell::new(people));
        let p = people.clone();
        let (overlay, choice) = Dialog::show_with(
            tree,
            title,
            &[],
            Some(Box::new(move |tree: &mut WidgetTree, body: WidgetId| {
                let frame = tree.add_child(
                    body,
                    Panel::new(Style {
                        size: oxide_ui::kit::taffy::Size {
                            width: Dimension::length(360.0),
                            height: Dimension::length(220.0),
                        },
                        ..Default::default()
                    })
                    .focus_frame(),
                );
                let (p1, p2) = (p.clone(), p.clone());
                let n = p.borrow().len();
                let id = tree.add_child(
                    frame,
                    ListView::styled(n, move |i| {
                        p1.borrow()
                            .get(i)
                            .map(|(login, on)| StyledRow {
                                text: login.clone(),
                                check: Some(*on),
                                ..Default::default()
                            })
                            .unwrap_or_default()
                    })
                    .labeled(list)
                    .on_check(move |cx, i| {
                        if let Some(x) = p2.borrow_mut().get_mut(i) {
                            x.1 = !x.1;
                        }
                        cx.set_needs_display();
                    }),
                );
                tree.set_focus(Some(id));
            })),
            &[button, "Cancel"],
            0,
            1,
        );
        Self {
            overlay,
            choice,
            people,
        }
    }

    /// The logins ticked once asked (`Some(None)`: cancelled).
    pub fn sync(&mut self, tree: &mut WidgetTree) -> Option<Option<Vec<String>>> {
        let c = self.choice.take()?;
        tree.close_overlay(self.overlay);
        Some((c == 0).then(|| {
            self.people
                .borrow()
                .iter()
                .filter(|(_, on)| *on)
                .map(|(l, _)| l.clone())
                .collect()
        }))
    }

    #[cfg(test)]
    pub fn tick_for_tests(&self, login: &str) {
        for p in self.people.borrow_mut().iter_mut() {
            if p.0 == login {
                p.1 = true;
            }
        }
        self.choice.set(Some(0));
    }
}

/// What Grant GitHub Access asks of the workbench.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ScopesAsk {
    /// The code copied and GitHub's page for it opened.
    Approve(oxide_git::forge::DeviceCode),
    /// A web page to open (the token settings, when the CLI can't help).
    Open(String),
    /// Closed: the CLI stopped, its token as it was.
    Cancel,
}

/// Grant GitHub Access (D-1149): a scope GitHub said the token lacks,
/// added through the GitHub CLI's device flow. It shows the one-time code
/// `gh auth refresh` gives, Copy Code and Open GitHub, and waits for the
/// approval in the browser; the workbench then keeps the CLI's new token
/// for the account. Where the CLI can't (not installed, a different
/// account, `GH_TOKEN` set), it says why and offers the token settings.
pub struct ScopesDialog {
    pub overlay: WidgetId,
    choice: Rc<Cell<Option<usize>>>,
    ask: WidgetId,
    code: WidgetId,
    status: WidgetId,
    pub account: Account,
    pub scope: String,
    device: Option<oxide_git::forge::DeviceCode>,
    /// The CLI's refresh under way: stopped on Cancel.
    pub refresh: Option<std::sync::Arc<oxide_git::forge::GhRefresh>>,
    /// The CLI couldn't: the first button opens the token settings.
    failed: bool,
}

impl ScopesDialog {
    pub fn show(tree: &mut WidgetTree, account: Account, scope: &str) -> Self {
        let ids: Rc<Cell<Option<(WidgetId, WidgetId, WidgetId)>>> = Rc::default();
        let ids2 = ids.clone();
        let lines = [
            format!(
                "GitHub turned down a request: the token for {} lacks the {scope} scope.",
                account.login
            ),
            "The GitHub CLI can add it to its token, which OxIDE then uses.".to_string(),
        ];
        let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
        let (overlay, choice) = Dialog::show_with(
            tree,
            "Grant GitHub Access",
            &lines,
            Some(Box::new(move |tree: &mut WidgetTree, body: WidgetId| {
                let pad = oxide_ui::kit::taffy::LengthPercentageAuto::length;
                let ask = tree.add_child(
                    body,
                    Label::new("Enter this code on GitHub to approve it:")
                        .color(oxide_ui::theme::UI_TEXT_SECONDARY),
                );
                let code = tree.add_child(
                    body,
                    Label::new("…")
                        .size(24.0)
                        .bold()
                        .color(oxide_ui::theme::UI_TEXT)
                        .with_style(Style {
                            margin: oxide_ui::kit::taffy::Rect {
                                left: pad(0.0),
                                right: pad(0.0),
                                top: pad(14.0),
                                bottom: pad(10.0),
                            },
                            ..Default::default()
                        }),
                );
                let status = tree.add_child(
                    body,
                    Label::new("Asking the GitHub CLI for a code…")
                        .color(oxide_ui::theme::UI_TEXT_SECONDARY),
                );
                ids2.set(Some((ask, code, status)));
            })),
            &["Copy Code and Open GitHub", "Cancel"],
            0,
            1,
        );
        Dialog::set_default_enabled(tree, overlay, false);
        let (ask, code, status) = ids.get().expect("the dialog's body is built");
        Self {
            overlay,
            ask,
            choice,
            code,
            status,
            account,
            scope: scope.to_string(),
            device: None,
            refresh: None,
            failed: false,
        }
    }

    fn say(&self, tree: &mut WidgetTree, text: &str, error: bool) {
        if let Some(l) = tree.get_mut::<Label>(self.status) {
            l.set_text(text);
            l.set_color(if error {
                oxide_ui::theme::ERROR_TEXT
            } else {
                oxide_ui::theme::UI_TEXT_SECONDARY
            });
        }
    }

    /// The CLI couldn't: why, and the token settings offered instead.
    pub fn failed(&mut self, tree: &mut WidgetTree, why: &str) {
        self.refresh = None;
        self.failed = true;
        if let Some(l) = tree.get_mut::<Label>(self.ask) {
            l.set_text(
                "The GitHub CLI can't add it: add the scope to the token on GitHub instead.",
            );
        }
        tree.set_hidden(self.code, true);
        self.say(tree, why.trim(), true);
        if let Some(b) = Dialog::button(tree, self.overlay, 0)
            && let Some(b) = tree.get_mut::<oxide_ui::kit::widgets::Button>(b)
        {
            b.set_title("Open Token Settings");
        }
        Dialog::set_default_enabled(tree, self.overlay, true);
    }

    /// The CLI's code, or why there's none.
    pub fn code_ready(
        &mut self,
        tree: &mut WidgetTree,
        r: Result<
            (
                std::sync::Arc<oxide_git::forge::GhRefresh>,
                oxide_git::forge::DeviceCode,
            ),
            String,
        >,
    ) {
        match r {
            Ok((refresh, device)) => {
                if let Some(l) = tree.get_mut::<Label>(self.code) {
                    l.set_text(device.code.clone());
                }
                self.say(tree, "Waiting for you to approve it on GitHub…", false);
                self.refresh = Some(refresh);
                self.device = Some(device);
                Dialog::set_default_enabled(tree, self.overlay, true);
            }
            Err(e) => self.failed(tree, &e),
        }
    }

    /// The button pressed, if one was.
    pub fn sync(&mut self, tree: &mut WidgetTree) -> Option<ScopesAsk> {
        match self.choice.take()? {
            0 if self.failed => Some(ScopesAsk::Open(token_settings_url(&self.account.server))),
            0 => self.device.clone().map(ScopesAsk::Approve),
            _ => {
                if let Some(r) = self.refresh.take() {
                    r.cancel();
                }
                tree.close_overlay(self.overlay);
                Some(ScopesAsk::Cancel)
            }
        }
    }

    #[cfg(test)]
    pub fn press_for_tests(&self, i: usize) {
        self.choice.set(Some(i));
    }

    #[cfg(test)]
    pub fn status_for_tests(&self, tree: &mut WidgetTree) -> (String, String) {
        let mut text = |id| {
            tree.get_mut_quiet::<Label>(id)
                .map(|l| l.text().to_string())
                .unwrap_or_default()
        };
        (text(self.code), text(self.status))
    }
}

/// `server`'s page of personal access tokens (to add a scope by hand).
pub fn token_settings_url(server: &str) -> String {
    let host = if server.starts_with("http") {
        server.trim_end_matches('/').to_string()
    } else {
        format!("https://{server}")
    };
    format!("{host}/settings/tokens")
}
