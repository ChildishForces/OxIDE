//! A language's toolbar over the editor (D-803), as IntelliJ's over a
//! request file (Run All, Run with: an environment, …): a row of buttons
//! and choices above the editors for the active file, 0 high when its
//! language has none. Its items are asked of the language only when the
//! active file or the settings change, or after a choice
//! (`language::EditorToolbarContribution`).

use std::cell::Cell;
use std::path::Path;
use std::rc::Rc;

use oxide_render::{Quad, Rect, ShapedLine};
use oxide_ui::kit::taffy::{Dimension, Style};
use oxide_ui::kit::widgets::ui_style;
use oxide_ui::kit::{AccessCx, DrawCx, Event, EventCx, MeasureCx, Widget, WidgetTree};
use oxide_ui::theme;

use crate::language::{ToolbarClick, ToolbarItem};

const H: f32 = 30.0;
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

/// The toolbar: hidden without items.
pub struct EditorToolbar {
    items: Vec<ToolbarItem>,
    shown: Vec<Shown>,
    shaped: Option<(f32, Vec<ShapedLine>)>,
    rects: Vec<Rect>,
    hover: Option<usize>,
    /// The item clicked and its place.
    clicked: Rc<Cell<Option<(usize, Rect)>>>,
}

impl EditorToolbar {
    pub fn new(clicked: Rc<Cell<Option<(usize, Rect)>>>) -> Self {
        Self {
            items: Vec::new(),
            shown: Vec::new(),
            shaped: None,
            rects: Vec::new(),
            hover: None,
            clicked,
        }
    }

    /// Show `items`; whether its height changed (it's laid out again).
    pub fn set(&mut self, items: Vec<ToolbarItem>) -> bool {
        let was = !self.items.is_empty();
        let s = shown(&items);
        if s != self.shown {
            self.shaped = None;
            self.rects.clear();
            self.hover = None;
        }
        self.shown = s;
        self.items = items;
        was != !self.items.is_empty()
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
        if self.items.is_empty() {
            (0.0, 0.0)
        } else {
            (0.0, H + theme::metrics().island_gap)
        }
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        if self.items.is_empty() {
            return;
        }
        let b = cx.bounds();
        let s = cx.scale;
        let r = Rect::new(b.x, b.y, b.w, H);
        cx.scene
            .quad(Quad::fill(r, theme::BG.get()).rounded(theme::metrics().island_radius));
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
                    self.clicked.set(Some((i, self.rects[i])));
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

impl crate::Workbench {
    /// The toolbar over the editors (D-803): the active file's
    /// language's items, asked again when the file, the settings or a
    /// choice change; a click done.
    pub(crate) fn sync_editor_toolbar(&mut self, tree: &mut WidgetTree) {
        if let Some((i, rect)) = self.toolbar_clicks.take() {
            let item = tree
                .get_mut_quiet::<EditorToolbar>(self.editor_toolbar)
                .and_then(|t| t.items().get(i).cloned());
            let path = self.editors.active().map(|d| d.path.clone());
            if let (Some(item), Some(path)) = (item, path) {
                self.toolbar_click(tree, &path, i, item, rect);
            }
        }
        let active = self.editors.active().map(|d| d.path.clone());
        let key = (active, self.settings.version(), self.toolbar_generation);
        if self.toolbar_key.as_ref() == Some(&key) {
            return;
        }
        let items = key
            .0
            .as_deref()
            .map(|p| self.toolbar_items(p))
            .unwrap_or_default();
        self.toolbar_key = Some(key);
        if let Some(t) = tree.get_mut::<EditorToolbar>(self.editor_toolbar)
            && t.set(items)
        {
            tree.set_needs_layout();
        }
    }

    /// The languages' toolbar items for `path`.
    pub(crate) fn toolbar_items(&self, path: &Path) -> Vec<ToolbarItem> {
        let ext = crate::language::file_ext(path).unwrap_or_default();
        self.editor_toolbars
            .iter()
            .filter(|t| t.extensions.contains(&ext.as_str()))
            .flat_map(|t| (t.items)(path, &self.root_dir))
            .collect()
    }

    /// What a toolbar item does when clicked.
    pub(crate) fn toolbar_click(
        &mut self,
        tree: &mut WidgetTree,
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
                if let Some(d) = self.editors.active() {
                    tree.set_focus(Some(d.editor));
                }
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

    /// A toolbar choice made: the language told, the toolbar asked again.
    pub(crate) fn toolbar_choose(
        &mut self,
        tree: &mut WidgetTree,
        path: &Path,
        option: &str,
        item: usize,
    ) {
        let choose = tree
            .get_mut_quiet::<EditorToolbar>(self.editor_toolbar)
            .and_then(|t| match t.items().get(item).map(|i| &i.click) {
                Some(ToolbarClick::Choice { choose, .. }) => Some(*choose),
                _ => None,
            });
        if let Some(choose) = choose {
            choose(path, option);
        }
        self.toolbar_generation += 1;
    }
}
