//! A language's toolbar in an editor (D-803, D-832), as IntelliJ's in a
//! request file's editor (Run All, Run with: an environment, …): a row
//! of buttons and choices at the top of the editor's frame, above its
//! text, which doesn't scroll with it. Each editor of a file whose
//! language has one has its own (split editors each show theirs). Its
//! items are asked of the language on a worker (they may read the disk)
//! when the file, the project, the settings or a choice change, or a
//! file the language watches changes on disk
//! (`language::EditorToolbarContribution`).

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::{Receiver, TryRecvError};

use oxide_render::{Quad, Rect, ShapedLine};
use oxide_ui::kit::taffy::{Dimension, Style};
use oxide_ui::kit::widgets::ui_style;
use oxide_ui::kit::{AccessCx, DrawCx, Event, EventCx, MeasureCx, Widget, WidgetId, WidgetTree};
use oxide_ui::theme;

use crate::language::{ToolbarClick, ToolbarItem};

/// Its height, a separator line included.
pub const H: f32 = 30.0;
const PAD: f32 = 6.0;
const ICON: f32 = 16.0;
const ITEM_PAD: f32 = 6.0;
const GAP: f32 = 4.0;

/// What's drawn of an item: its title, and whether it shows a choice.
#[derive(Clone, PartialEq)]
struct Shown {
    title: String,
    icon: bool,
    choice: bool,
    tip: String,
}

fn shown(items: &[ToolbarItem]) -> Vec<Shown> {
    items
        .iter()
        .map(|i| Shown {
            title: match &i.click {
                ToolbarClick::Choice {
                    options, selected, ..
                } => {
                    let o = options.get(*selected).map_or("", String::as_str);
                    if i.title.is_empty() {
                        o.to_string()
                    } else {
                        format!("{}: {o}", i.title)
                    }
                }
                _ => i.title.clone(),
            },
            icon: i.icon.is_some(),
            choice: matches!(i.click, ToolbarClick::Choice { .. }),
            tip: i.tip.clone(),
        })
        .collect()
}

/// Clicks on editors' toolbars: the editor, the item and its place.
pub type ToolbarClicks = Rc<Cell<Option<(WidgetId, usize, Rect)>>>;

/// An editor's toolbar: as high as it is from the start (its items come
/// from a worker), so the text below never jumps.
pub struct EditorToolbar {
    items: Vec<ToolbarItem>,
    shown: Vec<Shown>,
    shaped: Option<(f32, Vec<ShapedLine>)>,
    rects: Vec<Rect>,
    hover: Option<usize>,
    /// Its editor (the text view under it).
    editor: WidgetId,
    clicked: ToolbarClicks,
}

impl EditorToolbar {
    pub fn new(editor: WidgetId, clicked: ToolbarClicks) -> Self {
        Self {
            items: Vec::new(),
            shown: Vec::new(),
            shaped: None,
            rects: Vec::new(),
            hover: None,
            editor,
            clicked,
        }
    }

    /// Show `items`; whether what's drawn changed.
    pub fn set(&mut self, items: Vec<ToolbarItem>) -> bool {
        let s = shown(&items);
        let changed = s != self.shown;
        if changed {
            self.shaped = None;
            self.rects.clear();
            self.hover = None;
        }
        self.shown = s;
        self.items = items;
        changed
    }

    pub fn items(&self) -> &[ToolbarItem] {
        &self.items
    }
}

impl Widget for EditorToolbar {
    fn theme_changed(&mut self) {
        self.shaped = None;
    }

    fn style(&self) -> Style {
        Style {
            flex_shrink: 0.0,
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::percent(1.0),
                height: Dimension::auto(),
            },
            ..Default::default()
        }
    }

    fn measure(&mut self, _cx: &mut MeasureCx, _w: Option<f32>) -> (f32, f32) {
        (0.0, H)
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let s = cx.scale;
        // The editor's background, a line under it (IntelliJ's editor
        // header).
        cx.scene.quad(Quad::fill(b, theme::BG.get()));
        let line = 1.0 / s;
        cx.scene.quad(Quad::fill(
            Rect::new(b.x, b.y + b.h - line, b.w, line),
            theme::BORDER.get(),
        ));
        let r = Rect::new(b.x, b.y, b.w, H - line);
        if self.shaped.as_ref().is_none_or(|(sc, _)| *sc != s) {
            let style = ui_style(theme::UI_FONT_SIZE);
            let lines = self
                .shown
                .iter()
                .map(|i| {
                    cx.text
                        .shape_line(&i.title, &[], theme::UI_TEXT.get(), &style, s)
                })
                .collect();
            self.shaped = Some((s, lines));
        }
        let Some((_, lines)) = &self.shaped else {
            return;
        };
        let mid = |h: f32| ((r.y + (r.h - h) / 2.0) * s).round() / s;
        let mut x = r.x + PAD;
        self.rects.clear();
        for (i, (item, line)) in self.items.iter().zip(lines).enumerate() {
            let w = ITEM_PAD
                + item
                    .icon
                    .map_or(0.0, |_| ICON + if line.width > 0.0 { GAP } else { 0.0 })
                + line.width / s
                + if self.shown[i].choice {
                    GAP + ICON
                } else {
                    0.0
                }
                + ITEM_PAD;
            let rect = Rect::new(x, r.y + 3.0, w, H - 6.0);
            if self.hover == Some(i) {
                cx.scene
                    .quad(Quad::fill(rect, theme::HOVER_STRONG.get()).rounded(4.0));
            }
            let mut ix = x + ITEM_PAD;
            if let Some(icon) = item.icon {
                cx.text
                    .paint_icon(cx.scene, &icon(), (ix, mid(ICON)), ICON, 1.0);
                ix += ICON + if line.width > 0.0 { GAP } else { 0.0 };
            }
            cx.text
                .paint_line(cx.scene, line, (ix, mid(line.height / s)));
            ix += line.width / s;
            if self.shown[i].choice {
                cx.text.paint_icon(
                    cx.scene,
                    oxide_ui::icons::chevron_down(),
                    (ix + GAP, mid(ICON)),
                    ICON,
                    1.0,
                );
            }
            self.rects.push(rect);
            x += w + GAP;
        }
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        if self.items.is_empty() {
            return false;
        }
        let at = |rects: &[Rect], p: (f32, f32)| {
            rects
                .iter()
                .position(|r| p.0 >= r.x && p.0 < r.x + r.w && p.1 >= r.y && p.1 < r.y + r.h)
        };
        match event {
            Event::MouseMoved { pos, .. } => {
                let over = at(&self.rects, *pos);
                if over != self.hover {
                    for i in [self.hover, over].into_iter().flatten() {
                        if let Some(r) = self.rects.get(i) {
                            cx.set_needs_display_in(*r);
                        }
                    }
                    self.hover = over;
                }
                true
            }
            Event::MouseExited => {
                if let Some(r) = self.hover.take().and_then(|i| self.rects.get(i)) {
                    cx.set_needs_display_in(*r);
                }
                true
            }
            Event::MouseDown { pos, .. } => {
                if let Some(i) = at(&self.rects, *pos) {
                    self.clicked.set(Some((self.editor, i, self.rects[i])));
                }
                true
            }
            Event::MouseUp { .. } | Event::MouseDragged { .. } => true,
            _ => false,
        }
    }

    fn tooltip(&self, pos: (f32, f32)) -> Option<String> {
        let i = self
            .rects
            .iter()
            .position(|r| pos.0 >= r.x && pos.0 < r.x + r.w && pos.1 >= r.y && pos.1 < r.y + r.h)?;
        let t = &self.shown.get(i)?.tip;
        (!t.is_empty()).then(|| t.clone())
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Toolbar);
        cx.node.set_label("Editor toolbar");
    }

    oxide_ui::impl_as_any!();
}

/// What an editor's toolbar items were asked for: the file, the
/// project, the settings' version and the toolbars' generation (a
/// choice made, a watched file changed).
pub(crate) type ToolbarKey = (PathBuf, PathBuf, u64, u64);

/// The editors' toolbars' state in the workbench.
#[derive(Default)]
pub(crate) struct Toolbars {
    pub clicks: ToolbarClicks,
    /// Bumped by a choice or a watched file's change: every toolbar asks
    /// again.
    pub generation: u64,
    /// Each toolbar's key, as asked (its items may still be coming).
    keys: std::collections::HashMap<WidgetId, ToolbarKey>,
    /// Items being worked out: the toolbar, its key, the answer.
    jobs: Vec<(WidgetId, ToolbarKey, Receiver<Vec<ToolbarItem>>)>,
}

impl Toolbars {
    pub fn new(clicks: ToolbarClicks) -> Self {
        Self {
            clicks,
            ..Default::default()
        }
    }
}

impl crate::Workbench {
    /// Every open editor with a toolbar: (toolbar, editor, file).
    fn editor_toolbars(&self) -> Vec<(WidgetId, WidgetId, PathBuf)> {
        std::iter::once(&self.editors)
            .chain(&self.other_groups)
            .flat_map(|g| &g.docs)
            .filter_map(|d| Some((d.toolbar?, d.editor, d.path.clone())))
            .collect()
    }

    /// Editors' toolbars (D-803, D-832): a click done; items asked again
    /// (on a worker, or at once without a waker: tests) for a toolbar
    /// whose file, project, settings or generation changed; answers put
    /// in. Nothing here reads the disk.
    pub(crate) fn sync_editor_toolbars(&mut self, tree: &mut WidgetTree) {
        if let Some((editor, i, rect)) = self.toolbars.clicks.take()
            && let Some((toolbar, _, path)) = self
                .editor_toolbars()
                .into_iter()
                .find(|(_, e, _)| *e == editor)
        {
            let item = tree
                .get_mut_quiet::<EditorToolbar>(toolbar)
                .and_then(|t| t.items().get(i).cloned());
            if let Some(item) = item {
                self.toolbar_click(tree, editor, &path, i, item, rect);
            }
        }
        // Answers.
        let mut done = Vec::new();
        self.toolbars
            .jobs
            .retain(|(id, key, rx)| match rx.try_recv() {
                Ok(items) => {
                    done.push((*id, key.clone(), items));
                    false
                }
                Err(TryRecvError::Empty) => true,
                Err(TryRecvError::Disconnected) => false,
            });
        for (id, key, items) in done {
            if self.toolbars.keys.get(&id) == Some(&key) {
                self.put_toolbar_items(tree, id, items);
            }
        }
        // Asks.
        let open = self.editor_toolbars();
        self.toolbars
            .keys
            .retain(|id, _| open.iter().any(|(t, _, _)| t == id));
        for (toolbar, _, path) in open {
            let key: ToolbarKey = (
                path.clone(),
                self.root_dir.clone(),
                self.settings.version(),
                self.toolbars.generation,
            );
            if self.toolbars.keys.get(&toolbar) == Some(&key) {
                continue;
            }
            self.toolbars.keys.insert(toolbar, key.clone());
            let makers: Vec<fn(&Path, &Path) -> Vec<ToolbarItem>> = {
                let ext = crate::language::file_ext(&path).unwrap_or_default();
                self.editor_toolbar_contribs
                    .iter()
                    .filter(|t| t.extensions.contains(&ext.as_str()))
                    .map(|t| t.items)
                    .collect()
            };
            let root = self.root_dir.clone();
            let make = move || -> Vec<ToolbarItem> {
                makers.iter().flat_map(|m| m(&path, &root)).collect()
            };
            match &self.waker {
                Some(w) => {
                    let (tx, rx) = std::sync::mpsc::channel();
                    let w = w.clone();
                    let spawned = std::thread::Builder::new()
                        .name("editor toolbar".into())
                        .spawn(move || {
                            let _ = tx.send(make());
                            w.wake();
                        });
                    if spawned.is_ok() {
                        self.toolbars.jobs.push((toolbar, key, rx));
                    }
                }
                None => {
                    let items = make();
                    self.put_toolbar_items(tree, toolbar, items);
                }
            }
        }
    }

    fn put_toolbar_items(
        &mut self,
        tree: &mut WidgetTree,
        toolbar: WidgetId,
        items: Vec<ToolbarItem>,
    ) {
        if let Some(t) = tree.get_mut_quiet::<EditorToolbar>(toolbar)
            && t.set(items)
        {
            let f = tree.frame(toolbar);
            tree.invalidate(f);
        }
    }

    /// Files a toolbar's language watches changed on disk (its
    /// environment files): every toolbar asks again.
    pub(crate) fn toolbar_files_changed(&mut self, paths: &[PathBuf]) {
        let watched = paths.iter().any(|p| {
            let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
            self.editor_toolbar_contribs
                .iter()
                .any(|t| t.watch.contains(&name))
        });
        if watched {
            self.toolbars.generation += 1;
        }
    }

    /// What a toolbar item does when clicked (in `editor`, showing
    /// `path`).
    pub(crate) fn toolbar_click(
        &mut self,
        tree: &mut WidgetTree,
        editor: WidgetId,
        path: &Path,
        index: usize,
        item: ToolbarItem,
        rect: Rect,
    ) {
        match item.click {
            ToolbarClick::Run(r) => {
                let name = self.run_configs.temporary(&r.kind, &r.name, r.values);
                self.run_configuration(&name);
            }
            ToolbarClick::Action(a) => {
                // The command is the clicked editor's.
                tree.set_focus(Some(editor));
                if tree.perform_action(&a).is_none() {
                    self.perform_action_without_cx(tree, &a);
                }
            }
            ToolbarClick::Open(p, text) => {
                if !p.exists() {
                    if let Some(dir) = p.parent() {
                        let _ = std::fs::create_dir_all(dir);
                    }
                    if let Err(e) = std::fs::write(&p, text) {
                        self.notice = Some(format!("Couldn't make {}: {e}", p.display()));
                        return;
                    }
                    // A file it watches made: asked again at once.
                    self.toolbar_files_changed(std::slice::from_ref(&p));
                }
                if let Err(e) = self.open(tree, &p) {
                    self.notice = Some(format!("Can't open {}: {e}", p.display()));
                }
            }
            ToolbarClick::Choice {
                options, selected, ..
            } => {
                use oxide_ui::kit::widgets::{MenuEntry, MenuRow};
                let mut acts = Vec::new();
                let entries: Vec<MenuEntry> = options
                    .iter()
                    .enumerate()
                    .map(|(i, o)| {
                        acts.push(crate::CtxAct::ToolbarChoice(
                            path.to_path_buf(),
                            o.clone(),
                            index,
                        ));
                        let row = MenuRow::new(o, acts.len() - 1);
                        if i == selected {
                            row.icon(oxide_ui::icons::actions_checked()).into()
                        } else {
                            row.into()
                        }
                    })
                    .collect();
                self.show_ctx_menu(tree, entries, acts, (rect.x, rect.y + rect.h));
            }
        }
    }

    /// A toolbar choice made: the language told (with the file and the
    /// project), every toolbar asked again.
    pub(crate) fn toolbar_choose(
        &mut self,
        tree: &mut WidgetTree,
        path: &Path,
        option: &str,
        item: usize,
    ) {
        let choose = self
            .editor_toolbars()
            .into_iter()
            .filter(|(_, _, p)| p == path)
            .find_map(|(t, _, _)| {
                tree.get_mut_quiet::<EditorToolbar>(t).and_then(|t| {
                    match t.items().get(item).map(|i| &i.click) {
                        Some(ToolbarClick::Choice { choose, .. }) => Some(*choose),
                        _ => None,
                    }
                })
            });
        if let Some(choose) = choose {
            choose(path, &self.root_dir, option);
        }
        self.toolbars.generation += 1;
    }
}
