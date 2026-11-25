//! An editor group: a tab bar over one editor per open document. Only the
//! selected editor is shown (`set_hidden`), so switching tabs keeps each
//! editor's caret, scroll and undo history. Splits (D-107) put several
//! groups side by side; a file open in two of them is two views of one
//! document.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use oxide_editor::{EditorView, Highlighter};
use oxide_ui::kit::taffy::{Dimension, FlexDirection, LengthPercentageAuto, Style};
use oxide_ui::kit::widgets::{Panel, SurfaceInput, SurfaceView, TabBar, TabItem};
use oxide_ui::kit::{WidgetId, WidgetTree};
use oxide_ui::theme;

use crate::live_preview::{
    LivePreviewContribution, PreviewEvent, PreviewMarker, PreviewRequest, PreviewSession, Wake,
};

/// An open document.
pub struct Document {
    pub path: PathBuf,
    pub editor: WidgetId,
    /// What the tab shows when that isn't the editor alone: the editor
    /// and its preview (D-316). Shown, hidden and removed in its place.
    pub host: Option<WidgetId>,
    /// Its preview, if its language has one.
    pub preview: Option<Preview>,
    /// Its tab's icon, over the file's (an agent's chat, D-262).
    pub icon: Option<oxide_render::Icon>,
    /// Something runs for it: a spinner on its tab (an agent working).
    pub working: bool,
}

/// How a previewed file's tab shows it (D-316), as IntelliJ's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreviewMode {
    Editor,
    Both,
    Preview,
}

impl PreviewMode {
    const ALL: [PreviewMode; 3] = [PreviewMode::Editor, PreviewMode::Both, PreviewMode::Preview];

    fn title(self) -> &'static str {
        match self {
            PreviewMode::Editor => "Editor",
            PreviewMode::Both => "Editor and Preview",
            PreviewMode::Preview => "Preview",
        }
    }
}

/// A file's preview beside its editor (D-316): the split, what it shows,
/// and the mode asked for (the view menu) and shown.
pub struct Preview {
    split: WidgetId,
    /// The view menu's holder, and how far from the right it sits (clear
    /// of the editor's minimap and scrollbar when the editor is alone).
    menu: WidgetId,
    menu_right: f32,
    asked: Rc<std::cell::Cell<Option<PreviewMode>>>,
    pub mode: PreviewMode,
    /// Half the tab's width given to the preview, once it's laid out.
    sized: bool,
    pub content: PreviewContent,
}

/// What a preview shows.
pub enum PreviewContent {
    /// The text rendered as Markdown (D-316), and the text's version last
    /// rendered.
    Markup {
        view: WidgetId,
        version: Option<u64>,
        to_markup: fn(&str) -> String,
    },
    /// A profile's live previews (D-333).
    Live(Box<LivePane>),
}

/// How long typing pauses before a live preview builds again.
const LIVE_PAUSE: std::time::Duration = std::time::Duration::from_secs(1);

/// A live preview's pane (D-333): a toolbar (the file's previews, light or
/// dark, Refresh, what's happening) over the canvas, and the session
/// making its frames, started once the pane shows.
pub struct LivePane {
    contribution: LivePreviewContribution,
    canvas: WidgetId,
    picker: WidgetId,
    /// The devices' picker (hidden with one place only) and its list.
    device_picker: WidgetId,
    devices: Vec<(String, String)>,
    /// The device shown on (`None`: the contribution's default).
    device: Option<String>,
    asked_device: Rc<std::cell::Cell<Option<usize>>>,
    status: WidgetId,
    markers: Vec<PreviewMarker>,
    /// The text version the markers are for.
    markers_for: Option<u64>,
    pub selected: usize,
    asked_preview: Rc<std::cell::Cell<Option<usize>>>,
    asked_dark: Rc<std::cell::Cell<Option<bool>>>,
    asked_refresh: Rc<std::cell::Cell<bool>>,
    dark: bool,
    inputs: Rc<RefCell<Vec<SurfaceInput>>>,
    /// The canvas size last told the session (points).
    canvas_sent: Option<(f32, f32)>,
    pub session: Option<Box<dyn PreviewSession>>,
    /// The text version last sent to the session, the one last seen and
    /// when it changed, and the saved text's hash last seen.
    sent: Option<u64>,
    seen: Option<(u64, std::time::Instant)>,
    saved: Option<u64>,
}

impl LivePane {
    pub fn markers(&self) -> &[PreviewMarker] {
        &self.markers
    }

    /// The devices' picker follows the contribution's list (it grows as
    /// the profile learns of more); choosing one starts the preview again
    /// there, and new panes start on it too (D-343).
    fn sync_devices(&mut self, tree: &mut WidgetTree, path: &Path) {
        let Some(devices) = self.contribution.devices else {
            return;
        };
        let list = devices(path);
        if list != self.devices {
            self.devices = list;
            if self.device.is_none() {
                self.device = crate::live_preview::chosen_device()
                    .filter(|d| self.devices.iter().any(|(id, _)| id == d));
            }
            let at = self
                .device
                .as_ref()
                .and_then(|d| self.devices.iter().position(|(id, _)| id == d))
                .unwrap_or(0);
            if let Some(b) = tree.get_mut::<oxide_ui::kit::widgets::PopUpButton>(self.device_picker)
            {
                b.set_options(self.devices.iter().map(|(_, l)| l.clone()).collect());
                b.set_selected(at);
            }
            tree.set_hidden(self.device_picker, self.devices.len() < 2);
            tree.set_needs_layout();
        }
        if let Some(i) = self.asked_device.take()
            && let Some((id, _)) = self.devices.get(i)
            && self.device.as_ref() != Some(id)
        {
            self.device = Some(id.clone());
            crate::live_preview::choose_device(self.device.clone());
            // Started again on it (the next sync, if shown).
            self.session = None;
            self.sent = None;
            if let Some(v) = tree.get_mut::<SurfaceView>(self.canvas) {
                v.set_surface(None);
                v.set_layer(None);
            }
        }
    }

    fn set_status(&self, tree: &mut WidgetTree, text: &str, color: oxide_ui::theme::Token) {
        if let Some(l) = tree.get_mut_quiet::<oxide_ui::kit::widgets::Label>(self.status)
            && (l.text() != text)
            && let Some(l) = tree.get_mut::<oxide_ui::kit::widgets::Label>(self.status)
        {
            l.set_text(text);
            l.set_color(color);
            tree.set_needs_layout();
        }
    }

    /// Each frame while the pane shows (or not: `shown`): the file's
    /// previews followed, the session started, fed and polled.
    fn sync(
        &mut self,
        tree: &mut WidgetTree,
        editor: WidgetId,
        path: &Path,
        shown: bool,
        wake: Option<&Wake>,
    ) {
        let Some(e) = tree.get_mut_quiet::<EditorView>(editor) else {
            return;
        };
        let version = e.buffer.version();
        let saved = e.buffer.saved_hash();
        let text = |tree: &mut WidgetTree| {
            tree.get_mut_quiet::<EditorView>(editor)
                .map(|e| e.buffer.text())
                .unwrap_or_default()
        };
        // The previews, for the picker.
        if self.markers_for != Some(version) {
            self.markers_for = Some(version);
            let found = (self.contribution.find)(path, &text(tree));
            if found != self.markers {
                let names: Vec<String> = if found.is_empty() {
                    vec!["No previews".into()]
                } else {
                    found.iter().map(|m| m.name.clone()).collect()
                };
                self.markers = found;
                self.selected = self.selected.min(self.markers.len().saturating_sub(1));
                if let Some(b) = tree.get_mut::<oxide_ui::kit::widgets::PopUpButton>(self.picker) {
                    b.set_options(names);
                    b.set_selected(self.selected);
                }
                tree.set_needs_layout();
            }
        }
        self.sync_devices(tree, path);
        if let Some(i) = self.asked_preview.take()
            && i < self.markers.len()
            && i != self.selected
        {
            self.selected = i;
            if let Some(s) = &mut self.session {
                s.select(i);
            }
        }
        if !shown {
            return;
        }
        if self.markers.is_empty() && self.session.is_none() {
            self.set_status(tree, "No previews in this file", theme::TEXT_MUTED);
            return;
        }
        // Started once it shows.
        if self.session.is_none()
            && let Some(wake) = wake
        {
            let session = (self.contribution.start)(PreviewRequest {
                file: path.to_path_buf(),
                text: text(tree),
                index: self.selected,
                dark: self.dark,
                device: self.device.clone(),
                layers: oxide_ui::kit::native::supported()
                    && std::env::var_os("OXIDE_PREVIEW_FRAMES").is_none(),
                wake: wake.clone(),
            });
            let id = session.surface();
            self.session = Some(session);
            self.canvas_sent = None;
            self.sent = Some(version);
            self.saved = saved;
            if let Some(v) = tree.get_mut::<SurfaceView>(self.canvas) {
                v.set_surface(Some(id));
            }
        }
        let Some(session) = self.session.as_mut() else {
            return;
        };
        if let Some(dark) = self.asked_dark.take()
            && dark != self.dark
        {
            self.dark = dark;
            session.set_dark(dark);
        }
        // The room it has (the canvas less the frame's margin).
        let c = tree.frame(self.canvas);
        let room = ((c.w - 16.0).max(1.0).floor(), (c.h - 16.0).max(1.0).floor());
        if self.canvas_sent != Some(room) {
            self.canvas_sent = Some(room);
            session.set_canvas(room.0, room.1);
        }
        for input in self.inputs.borrow_mut().drain(..) {
            session.input(&input);
        }
        // Built again after a save, Refresh, or a pause in typing.
        let now = std::time::Instant::now();
        if self.seen.is_none_or(|(v, _)| v != version) {
            self.seen = Some((version, now));
        }
        let paused = self.seen.is_some_and(|(_, at)| now >= at + LIVE_PAUSE);
        let refresh = self.asked_refresh.take()
            || (saved != self.saved)
            || (self.sent != Some(version) && paused);
        if refresh {
            self.saved = saved;
            self.sent = Some(version);
            let t = text(tree);
            if let Some(s) = self.session.as_mut() {
                s.refresh(&t);
            }
        } else if self.sent != Some(version)
            && let Some((_, at)) = self.seen
        {
            // Wake when the pause is over.
            let r = tree.frame(self.canvas);
            tree.invalidate_at(oxide_render::Rect::new(r.x, r.y, 1.0, 1.0), at + LIVE_PAUSE);
        }
        let events = self.session.as_mut().map(|s| s.poll()).unwrap_or_default();
        for ev in events {
            match ev {
                PreviewEvent::Frame {
                    width,
                    height,
                    scale,
                } => {
                    if let Some(v) = tree.get_mut::<SurfaceView>(self.canvas) {
                        v.frame_arrived(width, height, scale);
                    }
                }
                PreviewEvent::Layer { id, width, height } => {
                    if let Some(v) = tree.get_mut::<SurfaceView>(self.canvas) {
                        v.set_layer(Some((id, width, height)));
                    }
                }
                PreviewEvent::Working(what) => {
                    if let Some(v) = tree.get_mut::<SurfaceView>(self.canvas) {
                        v.set_dimmed(true);
                    }
                    self.set_status(tree, &what, theme::TEXT_MUTED);
                }
                PreviewEvent::Ready => {
                    if let Some(v) = tree.get_mut::<SurfaceView>(self.canvas) {
                        v.set_dimmed(false);
                    }
                    self.set_status(tree, "", theme::TEXT_MUTED);
                }
                PreviewEvent::Failed(why) => {
                    if let Some(v) = tree.get_mut::<SurfaceView>(self.canvas) {
                        v.set_dimmed(true);
                    }
                    let first = why.lines().next().unwrap_or("").to_string();
                    self.set_status(tree, &first, oxide_ui::theme::ERROR_TEXT);
                }
            }
        }
    }
}

/// What a preview pane is made of.
enum PaneKind {
    Markup(fn(&str) -> String),
    Live(LivePreviewContribution),
}

/// Tab clicks, queued by the tab bar's callbacks for the workbench.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TabRequest {
    Select(usize),
    Close(usize),
    /// A right-click: the tab's context menu, there (window px; D-230).
    Menu(usize, (f32, f32)),
    /// The split's close-all button (D-344).
    CloseAll,
    /// A tab dragged within its bar: from, to (D-344).
    Reorder(usize, usize),
    /// An editor tab dragged (it may go to another group, D-344).
    Drag(oxide_ui::kit::widgets::TabDrag),
}

/// Move item `from` to `to` in a tab model, and the selection with the tab
/// it was on (D-344).
pub fn move_tab<T>(
    items: &mut Vec<T>,
    selected: Option<usize>,
    from: usize,
    to: usize,
) -> Option<usize> {
    if from >= items.len() || to >= items.len() || from == to {
        return selected;
    }
    let item = items.remove(from);
    items.insert(to, item);
    selected.map(|s| {
        if s == from {
            to
        } else if from < s && s <= to {
            s - 1
        } else if to <= s && s < from {
            s + 1
        } else {
            s
        }
    })
}

/// What an editor tab's context menu does (D-230, D-231), to a tab's file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabMenu {
    Close,
    CloseOthers,
    CloseAll,
    CloseUnmodified,
    CloseLeft,
    CloseRight,
    CopyAbsolutePath,
    CopyProjectPath,
    CopyFileName,
    SplitRight,
    SplitMoveRight,
    SplitDown,
    SplitMoveDown,
    Reveal,
    LocalHistory,
    LocalHistoryRevert,
}

#[cfg(target_os = "macos")]
pub const FILE_MANAGER: &str = "Finder";
#[cfg(target_os = "windows")]
pub const FILE_MANAGER: &str = "Explorer";
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub const FILE_MANAGER: &str = "File Manager";

/// A path for showing: the home folder as `~` (a tab's tooltip, D-230).
pub fn shown_path(path: &Path) -> String {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    match home.as_deref().and_then(|h| path.strip_prefix(h).ok()) {
        Some(rel) => format!("~/{}", rel.display()),
        None => path.display().to_string(),
    }
}

pub struct EditorArea {
    pub container: WidgetId,
    pub tab_bar: WidgetId,
    deck: WidgetId,
    /// Shown when no document is open.
    pub(crate) empty: WidgetId,
    /// The last tab's view, closed but still shown (with its tab) until
    /// the next frame: if its group goes, it slides out with it, then
    /// goes with the group; a group that stays shows its hint instead
    /// (`finish_leaving`, each frame; D-344).
    pub(crate) leaving: Option<WidgetId>,
    pub docs: Vec<Document>,
    pub selected: Option<usize>,
    pub requests: Rc<RefCell<Vec<TabRequest>>>,
    /// Profiles' file icons, for the tabs (before the generic ones).
    pub icons: Rc<Vec<crate::language::FileIcon>>,
    /// Languages' previews (D-316), by extension.
    pub previews: Rc<Vec<crate::language::PreviewContribution>>,
    /// Profiles' live previews (D-333).
    pub live: Rc<Vec<LivePreviewContribution>>,
    /// Title colours by file (their Git status, D-152), shared by every
    /// group.
    pub colors: Rc<RefCell<std::collections::HashMap<PathBuf, oxide_ui::theme::Paint>>>,
}

fn fill_column() -> Style {
    Style {
        flex_direction: FlexDirection::Column,
        flex_grow: 1.0,
        min_size: oxide_ui::kit::taffy::Size {
            width: LengthPercentageAuto::length(0.0),
            height: LengthPercentageAuto::length(0.0),
        },
        size: oxide_ui::kit::taffy::Size {
            width: Dimension::percent(1.0),
            height: Dimension::auto(),
        },
        ..Default::default()
    }
}

/// The editor `view` in a host with its preview (D-316): a split, the
/// editor at the left and the rendered text scrolling at the right, and
/// the view menu floating at the top right. Returns the editor, the host
/// and the preview.
fn previewed(
    tree: &mut WidgetTree,
    deck: WidgetId,
    view: EditorView,
    kind: PaneKind,
) -> (WidgetId, WidgetId, Preview) {
    use oxide_ui::kit::taffy::{LengthPercentage, Position, Rect};
    use oxide_ui::kit::widgets::{Axis, DocPopup, PopUpButton, Side, SplitOptions};
    let mut host_style = fill_column();
    host_style.position = Position::Relative;
    let host = tree.add_child(deck, Panel::new(host_style));
    let editor = tree.add(view);
    let pane = tree.add(Panel::new(fill_column()).background(theme::BG));
    let content = match kind {
        // The text rendered, padded, scrolling.
        PaneKind::Markup(to_markup) => {
            let pad = LengthPercentage::length(20.0);
            let (_, doc) = oxide_ui::kit::widgets::scroll_view(
                tree,
                pane,
                Style {
                    padding: Rect {
                        left: pad,
                        right: pad,
                        top: LengthPercentage::length(40.0),
                        bottom: pad,
                    },
                    ..Default::default()
                },
            );
            let view = tree.add_child(doc, DocPopup::embedded("", None).document());
            PreviewContent::Markup {
                view,
                version: None,
                to_markup,
            }
        }
        PaneKind::Live(contribution) => {
            PreviewContent::Live(Box::new(live_pane(tree, pane, contribution)))
        }
    };
    let split = oxide_ui::kit::widgets::split(
        tree,
        host,
        editor,
        pane,
        SplitOptions {
            min: 120.0,
            line: theme::BORDER.get(),
            ..SplitOptions::new(Axis::Horizontal, Side::Trailing, 400.0)
        },
    );
    // The view menu, over the tab's top right.
    let asked: Rc<std::cell::Cell<Option<PreviewMode>>> = Rc::default();
    let a = asked.clone();
    let menu = tree.add_child(
        host,
        Panel::new(Style {
            position: Position::Absolute,
            inset: Rect {
                left: LengthPercentageAuto::auto(),
                right: LengthPercentageAuto::length(18.0),
                top: LengthPercentageAuto::length(6.0),
                bottom: LengthPercentageAuto::auto(),
            },
            ..Default::default()
        }),
    );
    tree.add_child(
        menu,
        PopUpButton::new(
            PreviewMode::ALL
                .iter()
                .map(|m| m.title().to_string())
                .collect(),
            1,
        )
        .chevron()
        .on_change(move |_, i| a.set(PreviewMode::ALL.get(i).copied())),
    );
    let preview = Preview {
        split,
        menu,
        menu_right: 18.0,
        asked,
        mode: PreviewMode::Both,
        sized: false,
        content,
    };
    (editor, host, preview)
}

/// A live preview's pane in `pane`: its toolbar (clear of the view menu
/// at the right) and its canvas.
fn live_pane(
    tree: &mut WidgetTree,
    pane: WidgetId,
    contribution: LivePreviewContribution,
) -> LivePane {
    use oxide_ui::kit::taffy::{AlignItems, LengthPercentage, Rect};
    use oxide_ui::kit::widgets::{Button, Label, PopUpButton};
    let bar = tree.add_child(
        pane,
        Panel::new(Style {
            flex_direction: FlexDirection::Row,
            align_items: AlignItems::CENTER,
            flex_shrink: 0.0,
            gap: oxide_ui::kit::taffy::Size {
                width: LengthPercentage::length(8.0),
                height: LengthPercentage::length(0.0),
            },
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::auto(),
                height: Dimension::length(40.0),
            },
            padding: Rect {
                left: LengthPercentage::length(12.0),
                right: LengthPercentage::length(180.0),
                top: LengthPercentage::length(0.0),
                bottom: LengthPercentage::length(0.0),
            },
            ..Default::default()
        }),
    );
    let asked_preview: Rc<std::cell::Cell<Option<usize>>> = Rc::default();
    let a = asked_preview.clone();
    let picker = tree.add_child(
        bar,
        PopUpButton::new(vec!["No previews".into()], 0)
            .flat()
            .on_change(move |_, i| a.set(Some(i))),
    );
    let asked_device: Rc<std::cell::Cell<Option<usize>>> = Rc::default();
    let a = asked_device.clone();
    let device_picker = tree.add_child(
        bar,
        PopUpButton::new(vec!["Device".into()], 0)
            .flat()
            .on_change(move |_, i| a.set(Some(i))),
    );
    tree.set_hidden(device_picker, true);
    let asked_dark: Rc<std::cell::Cell<Option<bool>>> = Rc::default();
    let a = asked_dark.clone();
    tree.add_child(
        bar,
        PopUpButton::new(vec!["Dark".into(), "Light".into()], 0)
            .flat()
            .on_change(move |_, i| a.set(Some(i == 0))),
    );
    let asked_refresh: Rc<std::cell::Cell<bool>> = Rc::default();
    let a = asked_refresh.clone();
    tree.add_child(
        bar,
        Button::new("Refresh")
            .icon(oxide_ui::icons::refresh().clone())
            .on_click(move |_| a.set(true)),
    );
    // Shrinks and is cut with "…" before reaching the view menu.
    let status = tree.add_child(
        bar,
        Label::new("")
            .color(theme::TEXT_MUTED)
            .elide()
            .with_style(Style {
                flex_shrink: 1.0,
                flex_grow: 1.0,
                min_size: oxide_ui::kit::taffy::Size {
                    width: LengthPercentageAuto::length(0.0),
                    height: LengthPercentageAuto::auto(),
                },
                ..Default::default()
            }),
    );
    let inputs: Rc<RefCell<Vec<SurfaceInput>>> = Rc::default();
    let i = inputs.clone();
    let canvas = tree.add_child(
        pane,
        SurfaceView::new()
            .label("Preview")
            .on_input(move |input| i.borrow_mut().push(input.clone())),
    );
    LivePane {
        contribution,
        canvas,
        picker,
        device_picker,
        devices: Vec::new(),
        device: None,
        asked_device,
        status,
        markers: Vec::new(),
        markers_for: None,
        selected: 0,
        asked_preview,
        asked_dark,
        asked_refresh,
        dark: true,
        inputs,
        canvas_sent: None,
        session: None,
        sent: None,
        seen: None,
        saved: None,
    }
}

/// Show `to` instead of `from`: the editor alone hides the preview; the
/// preview alone hides the editor (the preview fills the split).
fn apply_mode(tree: &mut WidgetTree, split: WidgetId, from: PreviewMode, to: PreviewMode) {
    use oxide_ui::kit::widgets::{set_flex_visible, set_pane_visible};
    if from == PreviewMode::Preview {
        set_flex_visible(tree, split, true, false);
    }
    match to {
        PreviewMode::Editor => set_pane_visible(tree, split, false, false),
        PreviewMode::Both => set_pane_visible(tree, split, true, false),
        PreviewMode::Preview => {
            set_pane_visible(tree, split, true, false);
            set_flex_visible(tree, split, false, false);
        }
    }
    tree.set_needs_layout();
}

impl EditorArea {
    /// Build the area (not yet attached to a parent).
    pub fn new(tree: &mut WidgetTree) -> Self {
        let requests: Rc<RefCell<Vec<TabRequest>>> = Rc::default();
        // Shares its row or column with the other groups equally.
        let container = tree.add(
            Panel::new(Style {
                flex_direction: FlexDirection::Column,
                flex_grow: 1.0,
                flex_basis: Dimension::length(0.0),
                min_size: oxide_ui::kit::taffy::Size {
                    width: LengthPercentageAuto::length(0.0),
                    height: LengthPercentageAuto::length(0.0),
                },
                ..Default::default()
            })
            .background(theme::BG)
            .island(theme::metrics().island_radius, theme::SHELL),
        );
        let (sel, close, menu, all, drag) = (
            requests.clone(),
            requests.clone(),
            requests.clone(),
            requests.clone(),
            requests.clone(),
        );
        let tab_bar = tree.add_child(
            container,
            TabBar::new()
                .on_select(move |_, i| sel.borrow_mut().push(TabRequest::Select(i)))
                .on_close(move |_, i| close.borrow_mut().push(TabRequest::Close(i)))
                .on_menu(move |_, i, pos| menu.borrow_mut().push(TabRequest::Menu(i, pos)))
                .on_close_all(move |_| all.borrow_mut().push(TabRequest::CloseAll))
                .on_drag(move |_, d| drag.borrow_mut().push(TabRequest::Drag(d))),
        );
        tree.set_hidden(tab_bar, true);
        let deck = tree.add_child(container, Panel::new(fill_column()));
        let empty = tree.add_child(
            deck,
            oxide_ui::kit::widgets::Label::new("Open a file from the Project tool window (⌘1)")
                .color(theme::TEXT_MUTED)
                .with_style(Style {
                    margin: oxide_ui::kit::taffy::Rect {
                        left: LengthPercentageAuto::auto(),
                        right: LengthPercentageAuto::auto(),
                        top: LengthPercentageAuto::auto(),
                        bottom: LengthPercentageAuto::auto(),
                    },
                    ..Default::default()
                }),
        );
        Self {
            container,
            tab_bar,
            deck,
            empty,
            leaving: None,
            docs: Vec::new(),
            selected: None,
            requests,
            icons: Rc::default(),
            previews: Rc::default(),
            live: Rc::default(),
            colors: Rc::default(),
        }
    }

    pub fn active(&self) -> Option<&Document> {
        self.selected.and_then(|i| self.docs.get(i))
    }

    pub fn position(&self, path: &Path) -> Option<usize> {
        self.docs.iter().position(|d| d.path == path)
    }

    /// Open `path` (or select it if already open). Returns its index.
    pub fn open(
        &mut self,
        tree: &mut WidgetTree,
        path: &Path,
        highlighter: Highlighter,
    ) -> std::io::Result<usize> {
        if let Some(i) = self.position(path) {
            self.select(tree, i);
            return Ok(i);
        }
        // `\n` line ends in memory; the file's own on saving (D-146).
        let (text, format) = oxide_text::read_text(path)?;
        let mut view = EditorView::new(&text, Some(path.to_path_buf()), highlighter);
        view.buffer.set_format(format);
        // Language servers and the syntax layer read its edits (D-076/77).
        view.buffer.track_changes();
        // What's on disk, for telling our own saves from other apps' (the
        // file watcher, D-117).
        view.buffer.mark_saved();
        Ok(self.add_view(tree, path, view))
    }

    /// Add `view` (e.g. another view of a document open in another group)
    /// as a tab and select it. Returns its index.
    pub fn add_view(&mut self, tree: &mut WidgetTree, path: &Path, view: EditorView) -> usize {
        self.finish_leaving(tree);
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
        let live = self.live.iter().find(|c| c.handles(path)).cloned();
        // A file with live previews opens with them showing (Xcode's
        // canvas); without, with the editor alone until it has some.
        let has_previews = live
            .as_ref()
            .is_some_and(|c| !(c.find)(path, &view.buffer.text()).is_empty());
        let kind = live.map(PaneKind::Live).or_else(|| {
            self.previews
                .iter()
                .find(|p| p.extensions.iter().any(|x| x.eq_ignore_ascii_case(ext)))
                .map(|p| PaneKind::Markup(p.to_markup))
        });
        let (editor, host, preview) = match kind {
            Some(kind) => {
                let is_live = matches!(kind, PaneKind::Live(_));
                let (editor, host, mut preview) = previewed(tree, self.deck, view, kind);
                if is_live && !has_previews {
                    apply_mode(tree, preview.split, PreviewMode::Both, PreviewMode::Editor);
                    preview.mode = PreviewMode::Editor;
                    for c in tree.children(preview.menu).to_vec() {
                        if let Some(b) =
                            tree.get_mut_quiet::<oxide_ui::kit::widgets::PopUpButton>(c)
                        {
                            b.set_selected(0);
                        }
                    }
                }
                (editor, Some(host), Some(preview))
            }
            None => (tree.add_child(self.deck, view), None, None),
        };
        self.docs.push(Document {
            path: path.to_path_buf(),
            editor,
            host,
            preview,
            icon: None,
            working: false,
        });
        let i = self.docs.len() - 1;
        self.refresh_tabs(tree);
        self.select(tree, i);
        i
    }

    /// Add `widget` (built elsewhere, e.g. a diff) as a tab titled by
    /// `path`'s file name, and select it. Returns its index.
    pub fn add_widget(&mut self, tree: &mut WidgetTree, path: &Path, widget: WidgetId) -> usize {
        self.finish_leaving(tree);
        let n = tree.children(self.deck).len();
        tree.insert_at(self.deck, n, widget);
        self.docs.push(Document {
            path: path.to_path_buf(),
            editor: widget,
            host: None,
            preview: None,
            icon: None,
            working: false,
        });
        let i = self.docs.len() - 1;
        self.refresh_tabs(tree);
        self.select(tree, i);
        i
    }

    /// Take tab `i` out (not closed: its widget kept, detached) to put in
    /// another group (D-340). Selects a neighbour.
    pub fn take(&mut self, tree: &mut WidgetTree, i: usize) -> Option<Document> {
        if i >= self.docs.len() {
            return None;
        }
        let doc = self.docs.remove(i);
        let shown = doc.host.unwrap_or(doc.editor);
        tree.detach(shown);
        tree.set_hidden(shown, false);
        self.refresh_tabs(tree);
        let next = match self.selected {
            Some(s) if s > i => Some(s - 1),
            Some(s) if s == i => (!self.docs.is_empty()).then(|| i.min(self.docs.len() - 1)),
            other => other.or((!self.docs.is_empty()).then_some(0)),
        };
        self.selected = None;
        match next {
            Some(n) => self.select(tree, n),
            None => tree.set_hidden(self.empty, false),
        }
        Some(doc)
    }

    /// Put a tab taken from another group (`take`) here, and select it.
    pub fn put(&mut self, tree: &mut WidgetTree, doc: Document) -> usize {
        let end = self.docs.len();
        self.put_at(tree, doc, end)
    }

    /// Put a tab taken from another group at `at` among the tabs (a tab
    /// dropped there, D-344), and select it.
    pub fn put_at(&mut self, tree: &mut WidgetTree, doc: Document, at: usize) -> usize {
        self.finish_leaving(tree);
        let n = tree.children(self.deck).len();
        tree.insert_at(self.deck, n, doc.host.unwrap_or(doc.editor));
        let i = at.min(self.docs.len());
        self.docs.insert(i, doc);
        self.selected = self.selected.map(|s| if s >= i { s + 1 } else { s });
        self.refresh_tabs(tree);
        self.select(tree, i);
        i
    }

    /// Move tab `from` to `to` (dragged within the bar, D-344).
    pub fn move_doc(&mut self, tree: &mut WidgetTree, from: usize, to: usize) {
        if from >= self.docs.len() || to >= self.docs.len() || from == to {
            return;
        }
        let selected = move_tab(&mut self.docs, Some(from), from, to);
        self.refresh_tabs(tree);
        self.selected = None;
        if let Some(s) = selected {
            self.select(tree, s);
        }
    }

    /// Where a tab dropped would go (D-344), as the bar shows it.
    pub fn set_drop_slot(&self, tree: &mut WidgetTree, slot: Option<(usize, f32)>) {
        if let Some(b) = tree.get_mut_quiet::<TabBar>(self.tab_bar) {
            let r = b.set_drop_slot(slot);
            tree.invalidate(r);
        }
    }

    /// The close-all button at the tab bar's right: shown while there are
    /// several groups (D-344).
    pub fn show_close_all(&self, tree: &mut WidgetTree, shown: bool) {
        if let Some(b) = tree.get_mut_quiet::<TabBar>(self.tab_bar)
            && b.shows_close_all() != shown
        {
            let r = b.set_close_all(shown);
            tree.invalidate(r);
        }
    }

    /// Hide the empty group's hint (the group sliding out, D-340).
    pub fn hide_placeholder(&self, tree: &mut WidgetTree) {
        tree.set_hidden(self.empty, true);
    }

    /// The last tab closed and the group stays: its view and tab go, the
    /// hint shows (D-344). A group that went keeps them while it slides.
    pub fn finish_leaving(&mut self, tree: &mut WidgetTree) {
        let Some(w) = self.leaving.take() else {
            return;
        };
        tree.remove(w);
        self.selected = None;
        self.refresh_tabs(tree);
        if self.docs.is_empty() {
            tree.set_hidden(self.empty, false);
        }
        tree.set_needs_layout();
    }

    /// Each frame: previews follow their view menus and their texts
    /// (D-316), rendered again only when the text changed while shown.
    pub fn sync_previews(&mut self, tree: &mut WidgetTree, wake: Option<&Wake>) {
        for d in &mut self.docs {
            let (Some(p), Some(host)) = (d.preview.as_mut(), d.host) else {
                continue;
            };
            let width = tree.frame(host).w;
            if !p.sized && width > 0.0 {
                p.sized = true;
                oxide_ui::kit::widgets::set_pane_size(tree, p.split, (width / 2.0).round());
            }
            if let Some(mode) = p.asked.take()
                && mode != p.mode
            {
                apply_mode(tree, p.split, p.mode, mode);
                p.mode = mode;
                if mode == PreviewMode::Editor {
                    tree.set_focus(Some(d.editor));
                }
            }
            // The menu clear of the editor's minimap and scrollbar when
            // the editor is at the right.
            let right = 18.0
                + if p.mode == PreviewMode::Editor {
                    tree.get_mut_quiet::<EditorView>(d.editor)
                        .map_or(0.0, |e| e.right_columns_w())
                } else {
                    0.0
                };
            if right != p.menu_right
                && let Some(m) = tree.get_mut_quiet::<Panel>(p.menu)
            {
                m.style.inset.right = LengthPercentageAuto::length(right);
                p.menu_right = right;
                tree.set_needs_layout();
            }
            let shown = p.mode != PreviewMode::Editor && !tree.is_hidden(host);
            let (view, version_seen, to_markup) = match &mut p.content {
                PreviewContent::Live(live) => {
                    live.sync(tree, d.editor, &d.path, shown, wake);
                    // No previews in it, the editor alone: no view menu.
                    let idle = live.markers().is_empty() && p.mode == PreviewMode::Editor;
                    if tree.is_hidden(p.menu) != idle {
                        tree.set_hidden(p.menu, idle);
                        tree.set_needs_layout();
                    }
                    continue;
                }
                PreviewContent::Markup {
                    view,
                    version,
                    to_markup,
                } => (*view, version, *to_markup),
            };
            if !shown {
                continue;
            }
            let Some(e) = tree.get_mut_quiet::<EditorView>(d.editor) else {
                continue;
            };
            let version = e.buffer.version();
            if *version_seen == Some(version) {
                continue;
            }
            *version_seen = Some(version);
            let markup = to_markup(&e.buffer.text());
            if let Some(v) = tree.get_mut::<oxide_ui::kit::widgets::DocPopup>(view) {
                v.set_markdown(&markup, None);
            }
            tree.set_needs_layout();
        }
    }

    /// Show the live preview `index` of the document `editor` shows (its
    /// gutter marker clicked), the pane opened if it was closed. Whether
    /// it's this group's.
    pub fn show_live_preview(
        &mut self,
        tree: &mut WidgetTree,
        editor: WidgetId,
        index: usize,
    ) -> bool {
        let Some(d) = self.docs.iter_mut().find(|d| d.editor == editor) else {
            return false;
        };
        let Some(p) = d.preview.as_mut() else {
            return false;
        };
        let PreviewContent::Live(live) = &mut p.content else {
            return false;
        };
        live.asked_preview.set(Some(index));
        if p.mode == PreviewMode::Editor {
            p.asked.set(Some(PreviewMode::Both));
            for c in tree.children(p.menu).to_vec() {
                if let Some(b) = tree.get_mut::<oxide_ui::kit::widgets::PopUpButton>(c) {
                    b.set_selected(1);
                }
            }
        }
        true
    }

    pub fn contains(&self, editor: WidgetId) -> bool {
        self.docs.iter().any(|d| d.editor == editor)
    }

    /// Show document `i`, hide the others, and focus its editor.
    pub fn select(&mut self, tree: &mut WidgetTree, i: usize) {
        if i >= self.docs.len() {
            return;
        }
        for (j, d) in self.docs.iter().enumerate() {
            tree.set_hidden(d.host.unwrap_or(d.editor), j != i);
        }
        tree.set_hidden(self.empty, true);
        self.selected = Some(i);
        if let Some(bar) = tree.get_mut_quiet::<TabBar>(self.tab_bar) {
            let rects = bar.set_selected(Some(i));
            for r in rects {
                tree.invalidate(r);
            }
        }
        tree.set_focus(Some(self.docs[i].editor));
    }

    /// Close document `i`, saving it first (IntelliJ autosaves; closing
    /// never loses edits). Selects a neighbour.
    pub fn close(&mut self, tree: &mut WidgetTree, i: usize) {
        if i >= self.docs.len() {
            return;
        }
        let doc = self.docs.remove(i);
        if let Some(e) = tree.get_mut_quiet::<EditorView>(doc.editor)
            && e.is_dirty()
        {
            e.save();
        }
        let shown = doc.host.unwrap_or(doc.editor);
        if self.docs.is_empty() {
            // Kept, with its tab, until the next frame (D-344).
            self.finish_leaving(tree);
            self.leaving = Some(shown);
            self.selected = None;
            return;
        }
        tree.remove(shown);
        self.refresh_tabs(tree);
        {
            let next = match self.selected {
                Some(s) if s > i => s - 1,
                Some(s) if s == i => i.min(self.docs.len() - 1),
                Some(s) => s,
                None => 0,
            };
            self.selected = None;
            self.select(tree, next);
        }
    }

    /// Select the next (or previous) tab, wrapping around.
    pub fn cycle(&mut self, tree: &mut WidgetTree, forward: bool) {
        let n = self.docs.len();
        if n == 0 {
            return;
        }
        let s = self.selected.unwrap_or(0);
        let next = if forward {
            (s + 1) % n
        } else {
            (s + n - 1) % n
        };
        self.select(tree, next);
    }

    /// Rebuild the tab list (after open/close).
    pub fn refresh_tabs(&mut self, tree: &mut WidgetTree) {
        let items = self.tab_items(tree);
        tree.set_hidden(self.tab_bar, items.is_empty());
        if let Some(bar) = tree.get_mut_quiet::<TabBar>(self.tab_bar) {
            let r = bar.set_tabs(items, self.selected);
            tree.invalidate(r);
        }
    }

    pub(crate) fn tab_items(&self, tree: &mut WidgetTree) -> Vec<TabItem> {
        // Same-named files get their parent folder appended, like IntelliJ.
        let name = |p: &Path| {
            p.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default()
        };
        self.docs
            .iter()
            .map(|d| {
                let mut title = name(&d.path);
                if self.docs.iter().filter(|o| name(&o.path) == title).count() > 1
                    && let Some(parent) = d.path.parent().and_then(|p| p.file_name())
                {
                    title = format!("{title} — {}", parent.to_string_lossy());
                }
                let modified = tree
                    .get_mut_quiet::<EditorView>(d.editor)
                    .is_some_and(|e| e.is_dirty());
                let name = d
                    .path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let icon = d.icon.clone().unwrap_or_else(|| {
                    crate::language::file_icon(&self.icons, &name)
                        .unwrap_or_else(|| oxide_ui::icons::for_file(&name).clone())
                });
                TabItem {
                    title,
                    modified,
                    icon: Some(icon),
                    working: d.working,
                    color: self.colors.borrow().get(&d.path).copied(),
                    tooltip: Some(shown_path(&d.path)),
                }
            })
            .collect()
    }

    /// Each frame: keep the tabs' modified dots current (repaints only a
    /// tab whose state changed).
    pub fn sync_modified(&mut self, tree: &mut WidgetTree) {
        let items = self.tab_items(tree);
        let mut damage = Vec::new();
        if let Some(bar) = tree.get_mut_quiet::<TabBar>(self.tab_bar) {
            for (i, item) in items.into_iter().enumerate() {
                let r = bar.set_tab(i, item);
                if r.w > 0.0 {
                    damage.push(r);
                }
            }
        }
        for r in damage {
            tree.invalidate(r);
        }
    }

    /// Files moved (D-248): each tab whose file `moved` gives a new path
    /// for shows it from there, its editor saving there; the tabs' titles
    /// follow. Its text, caret and undo stay.
    pub fn retarget(&mut self, tree: &mut WidgetTree, moved: &dyn Fn(&Path) -> Option<PathBuf>) {
        let mut changed = false;
        for d in &mut self.docs {
            if let Some(to) = moved(&d.path) {
                if let Some(e) = tree.get_mut_quiet::<EditorView>(d.editor) {
                    e.path = Some(to.clone());
                }
                d.path = to;
                changed = true;
            }
        }
        if changed {
            self.refresh_tabs(tree);
        }
    }

    /// Save the modified documents at or under `path`.
    pub fn save_under(&mut self, tree: &mut WidgetTree, path: &Path) {
        for d in self.docs.iter().filter(|d| d.path.starts_with(path)) {
            if let Some(e) = tree.get_mut_quiet::<EditorView>(d.editor)
                && e.is_dirty()
            {
                e.save();
            }
        }
    }

    /// Save every modified document (⌘S, Save All).
    pub fn save_all(&mut self, tree: &mut WidgetTree) {
        for d in &self.docs {
            if let Some(e) = tree.get_mut_quiet::<EditorView>(d.editor)
                && e.is_dirty()
            {
                e.save();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxide_ui::kit::widgets::{DocPopup, is_flex_visible, is_pane_visible};

    fn plain(tree: &mut WidgetTree, p: &Preview) -> String {
        let PreviewContent::Markup { view, .. } = &p.content else {
            panic!("a Markdown preview");
        };
        tree.get_mut_quiet::<DocPopup>(*view).unwrap().plain_text()
    }

    /// A file whose language previews it opens with the preview beside it
    /// (D-316): rendered at once, again after an edit; the view menu shows
    /// the editor alone (no re-render while hidden) or the preview alone.
    /// Other files open as before.
    #[test]
    fn a_previewed_file_opens_beside_its_preview() {
        let mut tree = WidgetTree::new();
        let mut area = EditorArea::new(&mut tree);
        area.previews = Rc::new(vec![crate::language::PreviewContribution {
            extensions: vec!["md"],
            to_markup: str::to_string,
        }]);
        let view = |text: &str, path: &str| {
            EditorView::new(text, Some(PathBuf::from(path)), Box::new(|_| Vec::new()))
        };
        let i = area.add_view(
            &mut tree,
            Path::new("/p/a.md"),
            view("# Title\n\nBody\n", "/p/a.md"),
        );
        let rs = area.add_view(
            &mut tree,
            Path::new("/p/b.rs"),
            view("fn b() {}\n", "/p/b.rs"),
        );
        assert!(area.docs[rs].host.is_none() && area.docs[rs].preview.is_none());
        area.select(&mut tree, i);
        area.sync_previews(&mut tree, None);
        let d = &area.docs[i];
        let (host, editor) = (d.host.unwrap(), d.editor);
        assert!(
            tree.get_mut_quiet::<EditorView>(editor).is_some(),
            "the editor stays the doc's"
        );
        assert!(!tree.is_hidden(host) && tree.is_hidden(area.docs[rs].editor));
        let p = area.docs[i].preview.as_ref().unwrap();
        assert_eq!(p.mode, PreviewMode::Both);
        assert_eq!(plain(&mut tree, p), "Title\nBody");
        // Typing: rendered again.
        let e = tree.get_mut::<EditorView>(editor).unwrap();
        let end = e.buffer.len_chars();
        e.buffer.apply_edits(vec![(end..end, "More\n".into())], end);
        area.sync_previews(&mut tree, None);
        let p = area.docs[i].preview.as_ref().unwrap();
        assert_eq!(plain(&mut tree, p), "Title\nBody More");
        // Preview alone: the editor's side hidden.
        p.asked.set(Some(PreviewMode::Preview));
        area.sync_previews(&mut tree, None);
        let split = area.docs[i].preview.as_ref().unwrap().split;
        assert!(!is_flex_visible(&mut tree, split) && is_pane_visible(&mut tree, split));
        // The editor alone: the preview hidden, and not rendered while so.
        let p = area.docs[i].preview.as_ref().unwrap();
        p.asked.set(Some(PreviewMode::Editor));
        area.sync_previews(&mut tree, None);
        assert!(is_flex_visible(&mut tree, split) && !is_pane_visible(&mut tree, split));
        let e = tree.get_mut::<EditorView>(editor).unwrap();
        e.buffer.apply_edits(vec![(0..0, "x".into())], 0);
        area.sync_previews(&mut tree, None);
        let p = area.docs[i].preview.as_ref().unwrap();
        assert_eq!(plain(&mut tree, p), "Title\nBody More");
        // Closed: the host goes with it.
        area.close(&mut tree, i);
        assert!(tree.get_mut_quiet::<Panel>(host).is_none() && area.docs.len() == 1);
    }

    /// A file's live previews (D-333): it opens with the pane when it has
    /// some (the editor alone when not), the session starts once the pane
    /// shows, its frames reach the canvas, the canvas's input reaches it,
    /// the gutter's marker picks a preview, Refresh sends the text, and
    /// closing the tab drops the session (its surface goes).
    #[test]
    fn live_previews_start_show_frames_and_take_input() {
        use crate::live_preview::test_session::{Log, TestSession};
        use crate::live_preview::{LivePreviewContribution, PreviewMarker};
        let log: Rc<RefCell<Log>> = Rc::default();
        let l = log.clone();
        let mut tree = WidgetTree::new();
        let mut area = EditorArea::new(&mut tree);
        area.live = Rc::new(vec![LivePreviewContribution {
            extensions: vec!["pv"],
            find: |_, text| {
                text.lines()
                    .enumerate()
                    .filter(|(_, l)| l.starts_with("@preview"))
                    .map(|(line, l)| PreviewMarker {
                        line,
                        name: l.split('"').nth(1).unwrap_or("Preview").to_string(),
                    })
                    .collect()
            },
            devices: None,
            start: Rc::new(move |_| Box::new(TestSession::new(l.clone(), (80, 40)))),
        }]);
        let view = |text: &str, path: &str| {
            EditorView::new(text, Some(PathBuf::from(path)), Box::new(|_| Vec::new()))
        };
        let plain = area.add_view(
            &mut tree,
            Path::new("/p/b.pv"),
            view("struct B {}\n", "/p/b.pv"),
        );
        assert_eq!(
            area.docs[plain].preview.as_ref().unwrap().mode,
            PreviewMode::Editor
        );
        let i = area.add_view(
            &mut tree,
            Path::new("/p/a.pv"),
            view(
                "struct A {}\n@preview(\"One\") {}\n@preview(\"Two\") {}\n",
                "/p/a.pv",
            ),
        );
        assert_eq!(
            area.docs[i].preview.as_ref().unwrap().mode,
            PreviewMode::Both
        );
        let wake: crate::live_preview::Wake = std::sync::Arc::new(|| {});
        area.sync_previews(&mut tree, Some(&wake));
        let editor = area.docs[i].editor;
        fn live_of(area: &mut EditorArea, i: usize) -> &mut LivePane {
            match &mut area.docs[i].preview.as_mut().unwrap().content {
                PreviewContent::Live(l) => l,
                _ => panic!("a live preview"),
            }
        }
        assert_eq!(
            live_of(&mut area, i)
                .markers()
                .iter()
                .map(|m| m.name.as_str())
                .collect::<Vec<_>>(),
            ["One", "Two"]
        );
        let canvas = live_of(&mut area, i).canvas;
        assert!(
            live_of(&mut area, i).session.is_some(),
            "started once shown"
        );
        assert_eq!(
            tree.get_mut_quiet::<SurfaceView>(canvas)
                .unwrap()
                .frame_points(),
            (40.0, 20.0),
            "its first frame, at 2x"
        );
        // The canvas's input reaches the session.
        live_of(&mut area, i)
            .inputs
            .borrow_mut()
            .push(SurfaceInput::MouseDown {
                x: 5.0,
                y: 5.0,
                button: 0,
                clicks: 1,
            });
        area.sync_previews(&mut tree, Some(&wake));
        assert_eq!(log.borrow().inputs.len(), 1);
        // The gutter's second marker: that preview.
        assert!(area.show_live_preview(&mut tree, editor, 1));
        area.sync_previews(&mut tree, Some(&wake));
        assert_eq!(log.borrow().selected, [1]);
        assert_eq!(live_of(&mut area, i).selected, 1);
        // Refresh: the text goes again.
        live_of(&mut area, i).asked_refresh.set(true);
        area.sync_previews(&mut tree, Some(&wake));
        assert_eq!(log.borrow().texts.len(), 1);
        assert!(log.borrow().texts[0].contains("@preview(\"Two\")"));
        // Dark to light.
        live_of(&mut area, i).asked_dark.set(Some(false));
        area.sync_previews(&mut tree, Some(&wake));
        assert_eq!(log.borrow().dark, [false]);
        // Closed: the session (and its surface) go.
        let id = live_of(&mut area, i).session.as_ref().unwrap().surface();
        area.close(&mut tree, i);
        let mut scene = oxide_render::Scene::new(1.0);
        scene.surface(id, oxide_render::Rect::new(0.0, 0.0, 1.0, 1.0), 1.0, 0.0);
        assert_eq!(
            Rc::strong_count(&log),
            2,
            "the session dropped (the closure keeps one)"
        );
    }
    #[test]
    fn live_preview_devices_restart_the_session_there() {
        use crate::live_preview::test_session::{Log, TestSession};
        use crate::live_preview::{LivePreviewContribution, PreviewMarker};
        let log: Rc<RefCell<Log>> = Rc::default();
        let l = log.clone();
        let asked: Rc<RefCell<Vec<Option<String>>>> = Rc::default();
        let a = asked.clone();
        let mut tree = WidgetTree::new();
        let mut area = EditorArea::new(&mut tree);
        area.live = Rc::new(vec![LivePreviewContribution {
            extensions: vec!["pv"],
            find: |_, _| {
                vec![PreviewMarker {
                    line: 0,
                    name: "One".into(),
                }]
            },
            devices: Some(|_| {
                vec![
                    ("here".to_string(), "Here".to_string()),
                    ("there".to_string(), "There".to_string()),
                ]
            }),
            start: Rc::new(move |req| {
                a.borrow_mut().push(req.device.clone());
                Box::new(TestSession::new(l.clone(), (8, 4)))
            }),
        }]);
        crate::live_preview::choose_device(None);
        let editor = EditorView::new(
            "@preview\n",
            Some(PathBuf::from("/p/a.pv")),
            Box::new(|_| Vec::new()),
        );
        let i = area.add_view(&mut tree, Path::new("/p/a.pv"), editor);
        let wake: crate::live_preview::Wake = std::sync::Arc::new(|| {});
        area.sync_previews(&mut tree, Some(&wake));
        let PreviewContent::Live(live) = &mut area.docs[i].preview.as_mut().unwrap().content else {
            panic!("a live preview");
        };
        assert!(!tree.is_hidden(live.device_picker), "two devices: a picker");
        assert_eq!(*asked.borrow(), [None], "the default first");
        live.asked_device.set(Some(1));
        area.sync_previews(&mut tree, Some(&wake));
        assert_eq!(*asked.borrow(), [None, Some("there".to_string())]);
        assert_eq!(
            crate::live_preview::chosen_device().as_deref(),
            Some("there"),
            "remembered for the next pane"
        );
        crate::live_preview::choose_device(None);
    }
}
