//! Settings ▸ Plugins (ADR 0018 §7, D-381): the installed plugins, each
//! with what it contributes, any load error, a switch, and Remove; and
//! Install from Disk… for a `.oxideplugin` file. Changes apply on restart
//! (v1): the page says so and offers Restart OxIDE.
//!
//! The workbench doesn't know plugins: the app gives it a
//! [`PluginManager`] (`oxide-plugins` implements it).

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use oxide_ui::kit::taffy::{
    AlignItems, Dimension, FlexDirection, LengthPercentage, LengthPercentageAuto, Rect, Size, Style,
};
use oxide_ui::kit::widgets::{Button, Dialog, Label, Link, Panel, Toggle};
use oxide_ui::kit::{AccessCx, DrawCx, MeasureCx, Widget, WidgetId, WidgetTree};
use oxide_ui::theme;

/// A plugin as the page shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct PluginInfo {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    /// Who publishes it, its web page and its license (SPDX), if given.
    pub vendor: Option<String>,
    pub homepage: Option<String>,
    pub license: Option<String>,
    /// Its icon's SVG, if it has one (drawn at 32 px beside its name).
    pub icon: Option<Vec<u8>>,
    /// What it adds, in a line ("Zig language · zls · 2 actions").
    pub contributes: String,
    /// Why it can't load.
    pub error: Option<String>,
    pub enabled: bool,
    /// The plugins it requires (through chains of them) that are turned
    /// off (id, name): turning it on in Settings turns them on too, if
    /// they're still what its row showed. `None` when
    /// turning plugins on can't make it load (it, or one it requires, is
    /// missing, made for another OxIDE, or broken): then only its own
    /// switch changes.
    pub requires_off: Option<Vec<(String, String)>>,
    /// Installed in the data folder (not a development path): it can be
    /// removed.
    pub removable: bool,
    pub folder: PathBuf,
    /// Which install it is: the token Install from Disk writes into each
    /// install (else, for one installed otherwise, when its manifest was
    /// written), with a hash of the manifest text the row was made from.
    /// With its version and folder, tells this install from one put in the
    /// same folder since.
    pub installed: Option<String>,
}

/// Lists, switches, removes and installs plugins.
pub trait PluginManager {
    fn list(&self) -> Vec<PluginInfo>;
    /// The same rows without their icons: for asking what's installed and
    /// whether it loads, which shouldn't read any plugin's artwork.
    fn status(&self) -> Vec<PluginInfo> {
        self.list()
    }
    /// Turn one plugin on or off, and nothing else.
    fn set_enabled(&self, id: &str, enabled: bool) -> Result<(), String>;
    /// Turn on exactly these plugins, nothing they require besides: what a
    /// notice named, and the user agreed to.
    fn turn_on(&self, ids: &[String]) -> Result<(), String>;
    /// Whether turning on `ids` together would give two plugins the same
    /// full inspection or action id, so one of them couldn't load.
    fn would_clash(&self, _ids: &[String]) -> bool {
        false
    }
    /// Delete an installed plugin (and forget the answers about running its
    /// programs), only if it's still the install `still` accepts (checked
    /// as it's taken out, not before).
    fn remove(&self, id: &str, still: &dyn Fn(&PluginInfo) -> bool) -> Result<(), String>;
    /// Install a `.oxideplugin` file (replacing an installed plugin of its
    /// id); returns its name.
    fn install(&self, file: &Path) -> Result<String, String>;
}

/// What the page's controls asked for.
#[derive(Clone, Debug, PartialEq)]
enum Req {
    /// A plugin's switch, with the turned-off plugins its row said it
    /// requires (turned on with it, if that's still so).
    Toggle(String, bool, Vec<String>),
    /// Remove (id, name, and the install it was asked about), so another
    /// installed since isn't removed instead.
    Remove(String, String, Asked),
    Install,
    /// Enable All or Disable All (S19).
    All(bool),
    Restart,
    Apply,
    Reveal(PathBuf),
    /// Its homepage, in the browser.
    Open(String),
}

/// A plugin's icon, 32 px (IntelliJ's plugin icons are 40; the card's
/// row is tighter), named for screen readers.
struct PluginIcon {
    icon: oxide_render::Icon,
    name: String,
}

impl PluginIcon {
    const SIZE: f32 = 32.0;

    fn new(icon: oxide_render::Icon, plugin: &str) -> Self {
        Self {
            icon,
            name: format!("{plugin} icon"),
        }
    }
}

impl Widget for PluginIcon {
    fn style(&self) -> Style {
        Style {
            flex_shrink: 0.0,
            size: Size {
                width: Dimension::length(Self::SIZE),
                height: Dimension::length(Self::SIZE),
            },
            ..Default::default()
        }
    }
    fn measure(&mut self, _cx: &mut MeasureCx, _w: Option<f32>) -> (f32, f32) {
        (Self::SIZE, Self::SIZE)
    }
    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        cx.text
            .paint_icon(cx.scene, &self.icon, (b.x, b.y), Self::SIZE, 1.0);
    }
    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Image);
        cx.node.set_label(self.name.as_str());
    }
    oxide_ui::impl_as_any!();
}

/// What the page asks of the workbench.
/// What [`PluginManager::remove`] answers when the plugin is no longer
/// the install it was asked to remove.
pub const CHANGED: &str = "changed since";

#[derive(Clone, Debug, PartialEq)]
pub enum PageOutcome {
    /// Restart OxIDE on the same project.
    Restart,
    /// Apply the changes now (S21): the window built again with the
    /// plugins as they are.
    Apply,
}

/// Which install of a plugin Remove asked about: its version, folder and
/// when it was installed.
#[derive(Clone, Debug, PartialEq)]
struct Asked {
    version: String,
    folder: PathBuf,
    installed: Option<String>,
}

impl Asked {
    fn of(p: &PluginInfo) -> Self {
        Self {
            version: p.version.clone(),
            folder: p.folder.clone(),
            installed: p.installed.clone(),
        }
    }

    /// Whether `p` is still that install.
    fn is(&self, p: &PluginInfo) -> bool {
        *self == Self::of(p)
    }
}

/// Remove's question on screen: the plugin (id, and the install asked
/// about), the dialog, the answer.
type Confirm = (
    (String, Asked),
    WidgetId,
    Rc<std::cell::Cell<Option<usize>>>,
);

pub struct PluginsPage {
    parent: WidgetId,
    reqs: Rc<RefCell<Vec<Req>>>,
    /// Something changed since the page opened: restart to apply.
    changed: bool,
    status: Option<(String, bool)>,
    /// Remove's confirmation: (plugin id, dialog, choice).
    confirm: Option<Confirm>,
    /// The file picker's answer.
    chosen: Rc<RefCell<Option<Vec<PathBuf>>>>,
}

fn px(v: f32) -> LengthPercentage {
    LengthPercentage::length(v)
}

fn column(gap: f32) -> Style {
    Style {
        flex_direction: FlexDirection::Column,
        gap: Size {
            width: px(0.0),
            height: px(gap),
        },
        ..Default::default()
    }
}

fn row(gap: f32) -> Style {
    Style {
        flex_direction: FlexDirection::Row,
        align_items: AlignItems::CENTER,
        gap: Size {
            width: px(gap),
            height: px(0.0),
        },
        ..Default::default()
    }
}

impl PluginsPage {
    pub fn build(tree: &mut WidgetTree, parent: WidgetId, manager: &dyn PluginManager) -> Self {
        let mut page = Self {
            parent,
            reqs: Rc::default(),
            changed: false,
            status: None,
            confirm: None,
            chosen: Rc::default(),
        };
        page.rebuild(tree, manager);
        page
    }

    fn rebuild(&mut self, tree: &mut WidgetTree, manager: &dyn PluginManager) {
        for c in tree.children(self.parent).to_vec() {
            tree.remove(c);
        }
        let body = tree.add_child(
            self.parent,
            Panel::new(Style {
                padding: Rect {
                    left: px(0.0),
                    right: px(0.0),
                    top: px(4.0),
                    bottom: px(16.0),
                },
                ..column(14.0)
            }),
        );
        // The bar: Install from Disk…, and the restart note.
        let bar = tree.add_child(body, Panel::new(row(10.0)));
        let r = self.reqs.clone();
        tree.add_child(
            bar,
            Button::new("Install from Disk…").on_click(move |_| r.borrow_mut().push(Req::Install)),
        );
        // Every plugin on or off at once (S19).
        for (title, on) in [("Enable All", true), ("Disable All", false)] {
            let r = self.reqs.clone();
            tree.add_child(
                bar,
                Button::new(title).on_click(move |_| r.borrow_mut().push(Req::All(on))),
            );
        }
        if self.changed {
            tree.add_child(
                bar,
                Label::new(
                    "Apply Now reloads this window with them; other windows when they open again.",
                )
                .color(theme::UI_TEXT_SECONDARY),
            );
            let r = self.reqs.clone();
            tree.add_child(
                bar,
                Button::new("Apply Now")
                    .default_button()
                    .on_click(move |_| r.borrow_mut().push(Req::Apply)),
            );
            let r = self.reqs.clone();
            tree.add_child(
                bar,
                Button::new("Restart OxIDE").on_click(move |_| r.borrow_mut().push(Req::Restart)),
            );
        }
        if let Some((text, error)) = &self.status {
            tree.add_child(
                body,
                Label::new(text.clone()).color(if *error {
                    theme::ERROR_TEXT
                } else {
                    theme::UI_TEXT_SECONDARY
                }),
            );
        }
        let plugins = manager.list();
        if plugins.is_empty() {
            tree.add_child(
                body,
                Label::new(
                    "No plugins installed. A plugin adds a language (highlighting, structure, a language server), inspections or actions.",
                )
                .color(theme::UI_TEXT_SECONDARY),
            );
        }
        for p in plugins {
            let card = tree.add_child(
                body,
                Panel::new(Style {
                    padding: Rect {
                        left: px(12.0),
                        right: px(12.0),
                        top: px(10.0),
                        bottom: px(10.0),
                    },
                    margin: Rect {
                        left: LengthPercentageAuto::length(0.0),
                        right: LengthPercentageAuto::length(16.0),
                        top: LengthPercentageAuto::length(0.0),
                        bottom: LengthPercentageAuto::length(0.0),
                    },
                    ..column(4.0)
                })
                .background(theme::CARD)
                .rounded(8.0),
            );
            let head = tree.add_child(card, Panel::new(row(8.0)));
            // Its own icon, else the generic one (as IntelliJ shows).
            let icon = p
                .icon
                .as_deref()
                .and_then(oxide_render::Icon::from_svg)
                .unwrap_or_else(|| oxide_ui::icons::plugin().clone());
            tree.add_child(head, PluginIcon::new(icon, &p.name));
            let r = self.reqs.clone();
            let id = p.id.clone();
            let shown: Vec<String> = p
                .requires_off
                .iter()
                .flatten()
                .map(|(id, _)| id.clone())
                .collect();
            tree.add_child(
                head,
                Toggle::new(p.name.clone(), p.enabled).on_change(move |_, on| {
                    r.borrow_mut()
                        .push(Req::Toggle(id.clone(), on, shown.clone()))
                }),
            );
            tree.add_child(
                head,
                Label::new(p.version.clone())
                    .size(12.0)
                    .color(theme::UI_TEXT_SECONDARY),
            );
            tree.add_child(
                head,
                Panel::new(Style {
                    flex_grow: 1.0,
                    size: Size {
                        width: Dimension::auto(),
                        height: Dimension::length(1.0),
                    },
                    ..Default::default()
                }),
            );
            let r = self.reqs.clone();
            let folder = p.folder.clone();
            tree.add_child(
                head,
                Button::new(if cfg!(target_os = "macos") {
                    "Show in Finder"
                } else {
                    "Show Folder"
                })
                .on_click(move |_| r.borrow_mut().push(Req::Reveal(folder.clone()))),
            );
            if p.removable {
                let r = self.reqs.clone();
                let (id, name, asked) = (p.id.clone(), p.name.clone(), Asked::of(&p));
                tree.add_child(
                    head,
                    Button::new("Remove").on_click(move |_| {
                        r.borrow_mut()
                            .push(Req::Remove(id.clone(), name.clone(), asked.clone()))
                    }),
                );
            }
            if !p.description.is_empty() {
                tree.add_child(card, Label::new(p.description.clone()));
            }
            // Who publishes it, its license and its web page.
            let byline: Vec<String> = [
                p.vendor.as_ref().map(|v| format!("By {v}")),
                p.license.as_ref().map(|l| format!("License: {l}")),
            ]
            .into_iter()
            .flatten()
            .collect();
            if !byline.is_empty() || p.homepage.is_some() {
                let line = tree.add_child(card, Panel::new(row(12.0)));
                if !byline.is_empty() {
                    tree.add_child(
                        line,
                        Label::new(byline.join(" · "))
                            .size(12.0)
                            .color(theme::UI_TEXT_SECONDARY),
                    );
                }
                if let Some(url) = &p.homepage {
                    let r = self.reqs.clone();
                    let url = url.clone();
                    tree.add_child(
                        line,
                        Link::new("Homepage")
                            .focusable()
                            .on_click(move |_| r.borrow_mut().push(Req::Open(url.clone()))),
                    );
                }
            }
            if !p.contributes.is_empty() {
                tree.add_child(
                    card,
                    Label::new(p.contributes.clone())
                        .size(12.0)
                        .color(theme::UI_TEXT_SECONDARY),
                );
            }
            if let Some(also) = also_turns_on(&p) {
                tree.add_child(
                    card,
                    Label::new(also).size(12.0).color(theme::UI_TEXT_SECONDARY),
                );
            }
            if let Some(e) = &p.error {
                tree.add_child(
                    card,
                    Label::new(format!("Can't load: {e}"))
                        .size(12.0)
                        .color(theme::ERROR_TEXT),
                );
            }
        }
    }

    /// Each frame while it shows: handle what was asked (`tree` is the
    /// Settings window's: the file picker is a sheet on it).
    pub fn sync(
        &mut self,
        tree: &mut WidgetTree,
        manager: &dyn PluginManager,
        wake: impl Fn() + 'static,
    ) -> Option<PageOutcome> {
        let mut rebuild = false;
        let mut out = None;
        let mut wake = Some(wake);
        if let Some((id, overlay, choice)) = &self.confirm
            && let Some(c) = choice.take()
        {
            let ((id, asked), overlay) = (id.clone(), *overlay);
            tree.close_overlay(overlay);
            self.confirm = None;
            // Still the one asked about: another window may have replaced
            // it meanwhile (the manager checks again as it takes it out).
            if c == 1 {
                self.status = Some(match manager.remove(&id, &|p| asked.is(p)) {
                    Ok(()) => {
                        self.changed = true;
                        ("Removed.".into(), false)
                    }
                    Err(e) if e == CHANGED => (
                        "It was changed since you were asked; nothing was removed.".into(),
                        true,
                    ),
                    Err(e) => (format!("Couldn't remove it: {e}"), true),
                });
                rebuild = true;
            }
        }
        if let Some(files) = self.chosen.borrow_mut().take() {
            for f in files {
                self.status = Some(match manager.install(&f) {
                    Ok(name) => {
                        self.changed = true;
                        (format!("Installed {name}."), false)
                    }
                    Err(e) => (format!("Couldn't install {}: {e}", f.display()), true),
                });
            }
            rebuild = true;
        }
        let reqs: Vec<Req> = self.reqs.borrow_mut().drain(..).collect();
        for r in reqs {
            match r {
                Req::Toggle(id, on, shown) => {
                    // A new switch: the last one's message goes.
                    self.status = None;
                    if on && !shown.is_empty() {
                        // What it requires, only when they're still what
                        // its row showed and turning them on makes it load:
                        // then it and they in one save.
                        let now = manager
                            .status()
                            .into_iter()
                            .find(|p| p.id == id)
                            .and_then(|p| p.requires_off);
                        let mut now: Option<Vec<String>> =
                            now.map(|n| n.into_iter().map(|(id, _)| id).collect());
                        let mut shown = shown;
                        shown.sort();
                        if let Some(n) = &mut now {
                            n.sort();
                        }
                        if now.as_ref() == Some(&shown) {
                            let mut all = vec![id.clone()];
                            all.extend(shown);
                            if let Err(e) = manager.turn_on(&all) {
                                self.status = Some((e, true));
                            }
                        } else if let Err(e) = manager.set_enabled(&id, true) {
                            self.status = Some((e, true));
                        } else {
                            self.status = Some((
                                "What it requires changed since; only it was turned on.".into(),
                                true,
                            ));
                        }
                    } else if let Err(e) = manager.set_enabled(&id, on) {
                        self.status = Some((e, true));
                    }
                    self.changed = true;
                    rebuild = true;
                }
                Req::All(on) => {
                    for p in manager.list().into_iter().filter(|p| p.enabled != on) {
                        if let Err(e) = manager.set_enabled(&p.id, on) {
                            self.status = Some((e, true));
                        }
                        self.changed = true;
                    }
                    rebuild = true;
                }
                Req::Remove(id, name, asked) => {
                    let (overlay, choice) = Dialog::show(
                        tree,
                        &format!("Remove {name}?"),
                        &["Its folder is deleted, and OxIDE forgets what you allowed it to run."],
                        &["Cancel", "Remove"],
                        0,
                        0,
                    );
                    self.confirm = Some(((id, asked), overlay, choice));
                }
                Req::Install => {
                    if let Some(w) = tree.native_window()
                        && let Some(wake) = wake.take()
                    {
                        let chosen = self.chosen.clone();
                        oxide_ui::choose_files(w, "Install", &["oxideplugin"], move |files| {
                            *chosen.borrow_mut() = Some(files);
                            wake();
                        });
                    }
                }
                Req::Restart => out = Some(PageOutcome::Restart),
                Req::Apply => out = Some(PageOutcome::Apply),
                Req::Reveal(folder) => {
                    oxide_ui::reveal_in_file_manager(&folder);
                }
                Req::Open(url) => {
                    oxide_ui::open_url(&url);
                }
            }
        }
        if rebuild {
            self.rebuild(tree, manager);
        }
        out
    }
}

/// For a plugin that's off, every plugin its switch turns on with it
/// (through chains of them, not only those it names), so none is turned on
/// unseen.
fn also_turns_on(p: &PluginInfo) -> Option<String> {
    let names: Vec<&str> = p
        .requires_off
        .iter()
        .flatten()
        .map(|(_, name)| name.as_str())
        .collect();
    (!p.enabled && !names.is_empty())
        .then(|| format!("Turning it on also turns on {}", names.join(", ")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[derive(Default)]
    struct Fake {
        plugins: RefCell<Vec<PluginInfo>>,
        calls: RefCell<Vec<String>>,
    }

    impl PluginManager for Fake {
        fn list(&self) -> Vec<PluginInfo> {
            self.plugins.borrow().clone()
        }
        fn set_enabled(&self, id: &str, enabled: bool) -> Result<(), String> {
            self.calls
                .borrow_mut()
                .push(format!("enable {id} {enabled}"));
            for p in self.plugins.borrow_mut().iter_mut().filter(|p| p.id == id) {
                p.enabled = enabled;
            }
            Ok(())
        }
        fn turn_on(&self, ids: &[String]) -> Result<(), String> {
            // One save.
            self.calls
                .borrow_mut()
                .push(format!("turn on {}", ids.join(" ")));
            for p in self.plugins.borrow_mut().iter_mut() {
                if ids.contains(&p.id) {
                    p.enabled = true;
                }
            }
            Ok(())
        }
        fn remove(&self, id: &str, still: &dyn Fn(&PluginInfo) -> bool) -> Result<(), String> {
            if !self.plugins.borrow().iter().any(|p| p.id == id && still(p)) {
                return Err(CHANGED.into());
            }
            self.calls.borrow_mut().push(format!("remove {id}"));
            self.plugins.borrow_mut().retain(|p| p.id != id);
            Ok(())
        }
        fn install(&self, file: &Path) -> Result<String, String> {
            self.calls
                .borrow_mut()
                .push(format!("install {}", file.display()));
            Ok("New".into())
        }
    }

    fn labels(tree: &mut WidgetTree, id: WidgetId, out: &mut Vec<String>) {
        if let Some(l) = tree.get_mut_quiet::<Label>(id) {
            out.push(l.text().to_string());
        }
        if let Some(b) = tree.get_mut_quiet::<Button>(id) {
            out.push(format!("[{}]", b.title()));
        }
        if let Some(l) = tree.get_mut_quiet::<Link>(id) {
            out.push(format!("<{}>", l.text()));
        }
        for c in tree.children(id).to_vec() {
            labels(tree, c, out);
        }
    }

    fn has_icon(tree: &mut WidgetTree, id: WidgetId) -> bool {
        tree.get_mut_quiet::<PluginIcon>(id).is_some()
            || tree
                .children(id)
                .to_vec()
                .into_iter()
                .any(|c| has_icon(tree, c))
    }

    /// Switching a plugin off, removing one (after asking) and installing
    /// one each reach the manager; the page then offers a restart.
    #[test]
    fn the_page_manages_plugins() {
        let fake = Fake::default();
        fake.plugins.borrow_mut().push(PluginInfo {
            id: "zig".into(),
            name: "Zig".into(),
            version: "0.1.0".into(),
            description: "Zig support".into(),
            vendor: Some("Acme".into()),
            homepage: Some("https://acme.dev/zig".into()),
            license: Some("MIT".into()),
            icon: Some(
                br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><rect width="16" height="16" fill="#f7a41d"/></svg>"##
                    .to_vec(),
            ),
            contributes: "Zig language, with zls".into(),
            error: None,
            enabled: true,
            requires_off: Some(Vec::new()),
            removable: true,
            folder: "/p/zig".into(),
            installed: None,
        });
        let mut tree = WidgetTree::new();
        let root = tree.add(Panel::new(Style::default()));
        tree.set_root(root);
        let mut page = PluginsPage::build(&mut tree, root, &fake);
        let mut text = Vec::new();
        labels(&mut tree, root, &mut text);
        assert!(
            text.contains(&"Zig language, with zls".to_string()),
            "{text:?}"
        );
        assert!(text.contains(&"[Remove]".to_string()));
        assert!(
            text.contains(&"By Acme · License: MIT".to_string()),
            "{text:?}"
        );
        assert!(text.contains(&"<Homepage>".to_string()), "{text:?}");
        assert!(has_icon(&mut tree, root), "the plugin's icon is shown");
        assert!(!text.iter().any(|t| t.contains("Restart")));

        page.reqs
            .borrow_mut()
            .push(Req::Toggle("zig".into(), false, Vec::new()));
        assert_eq!(page.sync(&mut tree, &fake, || {}), None);
        assert_eq!(fake.calls.borrow().as_slice(), ["enable zig false"]);
        // Enable All (S19): only what's off; Disable All, what's on.
        page.reqs.borrow_mut().push(Req::All(true));
        page.sync(&mut tree, &fake, || {});
        assert_eq!(fake.calls.borrow().last().unwrap(), "enable zig true");
        page.reqs.borrow_mut().push(Req::All(true));
        page.sync(&mut tree, &fake, || {});
        assert_eq!(fake.calls.borrow().len(), 2, "nothing to change");
        page.reqs.borrow_mut().push(Req::All(false));
        page.sync(&mut tree, &fake, || {});
        assert_eq!(fake.calls.borrow().last().unwrap(), "enable zig false");
        let mut text = Vec::new();
        labels(&mut tree, root, &mut text);
        assert!(text.contains(&"[Restart OxIDE]".to_string()), "{text:?}");
        assert!(text.contains(&"[Apply Now]".to_string()), "{text:?}");

        // Asked about 0.0.9, but 0.1.0 is there now; or about 0.1.0 as
        // installed earlier, reinstalled since: nothing removed.
        let asked = |version: &str, installed| Asked {
            version: version.into(),
            folder: "/p/zig".into(),
            installed,
        };
        let earlier = Some("an earlier install".to_string());
        for a in [asked("0.0.9", None), asked("0.1.0", earlier)] {
            page.reqs
                .borrow_mut()
                .push(Req::Remove("zig".into(), "Zig".into(), a));
            page.sync(&mut tree, &fake, || {});
            let (_, _, choice) = page.confirm.clone().expect("it asks first");
            choice.set(Some(1));
            page.sync(&mut tree, &fake, || {});
            assert!(!fake.calls.borrow().iter().any(|c| c.starts_with("remove")));
            assert_eq!(fake.plugins.borrow().len(), 1);
        }
        page.reqs.borrow_mut().push(Req::Remove(
            "zig".into(),
            "Zig".into(),
            asked("0.1.0", None),
        ));
        page.sync(&mut tree, &fake, || {});
        let (_, _, choice) = page.confirm.clone().expect("it asks first");
        choice.set(Some(1));
        page.sync(&mut tree, &fake, || {});
        assert_eq!(fake.calls.borrow().last().unwrap(), "remove zig");
        assert!(fake.plugins.borrow().is_empty());

        *page.chosen.borrow_mut() = Some(vec!["/d/new.oxideplugin".into()]);
        page.sync(&mut tree, &fake, || {});
        assert_eq!(
            fake.calls.borrow().last().unwrap(),
            "install /d/new.oxideplugin"
        );
        let mut text = Vec::new();
        labels(&mut tree, root, &mut text);
        assert!(text.contains(&"Installed New.".to_string()), "{text:?}");

        page.reqs.borrow_mut().push(Req::Restart);
        assert_eq!(
            page.sync(&mut tree, &fake, || {}),
            Some(PageOutcome::Restart)
        );
        // Apply Now (S21): the window built again.
        page.reqs.borrow_mut().push(Req::Apply);
        assert_eq!(page.sync(&mut tree, &fake, || {}), Some(PageOutcome::Apply));
    }

    /// A plugin's switch turns on what its row said it requires, only
    /// while that's still what it requires; otherwise only it.
    #[test]
    fn a_switch_turns_on_what_its_row_showed_it_requires() {
        let fake = Fake::default();
        let info = |id: &str, enabled: bool, needs: &[&str]| PluginInfo {
            id: id.into(),
            name: id.into(),
            version: "1.0.0".into(),
            description: String::new(),
            vendor: None,
            homepage: None,
            license: None,
            icon: None,
            contributes: String::new(),
            error: None,
            enabled,
            requires_off: Some(
                needs
                    .iter()
                    .map(|n| (n.to_string(), n.to_string()))
                    .collect(),
            ),
            removable: true,
            folder: format!("/p/{id}").into(),
            installed: None,
        };
        fake.plugins
            .borrow_mut()
            .extend([info("child", false, &["base"]), info("base", false, &[])]);
        let mut tree = WidgetTree::new();
        let root = tree.add(Panel::new(Style::default()));
        tree.set_root(root);
        let mut page = PluginsPage::build(&mut tree, root, &fake);
        page.reqs
            .borrow_mut()
            .push(Req::Toggle("child".into(), true, vec!["base".into()]));
        page.sync(&mut tree, &fake, || {});
        // It and what it requires in one save.
        assert_eq!(fake.calls.borrow().as_slice(), ["turn on child base"]);
        // Replaced meanwhile by one that requires something else.
        fake.calls.borrow_mut().clear();
        *fake.plugins.borrow_mut() = vec![info("child", false, &["other"])];
        page.reqs
            .borrow_mut()
            .push(Req::Toggle("child".into(), true, vec!["base".into()]));
        page.sync(&mut tree, &fake, || {});
        assert_eq!(fake.calls.borrow().as_slice(), ["enable child true"]);
        assert!(page.status.as_ref().is_some_and(|(_, error)| *error));
        // Off, then on again with what it now requires: that message goes.
        *fake.plugins.borrow_mut() =
            vec![info("child", false, &["other"]), info("other", false, &[])];
        page.reqs
            .borrow_mut()
            .push(Req::Toggle("child".into(), true, vec!["other".into()]));
        page.sync(&mut tree, &fake, || {});
        assert_eq!(page.status, None);
        // Its row names all it turns on, the chain's end too.
        let mut top = info("top", false, &["mid", "base"]);
        assert_eq!(
            also_turns_on(&top).as_deref(),
            Some("Turning it on also turns on mid, base")
        );
        top.enabled = true;
        assert_eq!(also_turns_on(&top), None);
        assert_eq!(also_turns_on(&info("base", false, &[])), None);
    }
}
