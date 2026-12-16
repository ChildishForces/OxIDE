//! The Preview tool window (D-352): live previews (D-333) shown at the
//! right, sent there from the ▶ beside each preview in the gutter (as a
//! test is run). It keeps the preview it was sent (live: built again when
//! its file is saved or typing pauses), whichever file is in front; a
//! file closed keeps its preview as it was. Another preview of the same
//! file is picked in the same session; another file's starts a new one.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use oxide_editor::EditorView;
use oxide_ui::kit::taffy::{Dimension, FlexDirection, LengthPercentageAuto, Style};
use oxide_ui::kit::widgets::{Label, Panel, SurfaceInput, SurfaceView};
use oxide_ui::kit::{WidgetId, WidgetTree};
use oxide_ui::theme;

use crate::live_preview::{
    LivePreviewContribution, PreviewEvent, PreviewMarker, PreviewRequest, PreviewSession, Wake,
};

/// The tool window's id (its action is `toolwindow.preview`).
pub const ID: &str = "preview";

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

/// The tool window's state: its content, and the preview it shows.
pub struct PreviewPanel {
    pub root: WidgetId,
    /// "Nothing sent yet", until a preview is.
    empty: WidgetId,
    /// The pane, its widgets' parent, and the file it shows.
    shown: Option<(LivePane, WidgetId, PathBuf)>,
}

impl PreviewPanel {
    /// The tool window's content (not yet attached).
    pub fn new(tree: &mut WidgetTree) -> Self {
        let mut style = fill_column();
        style.size.height = Dimension::percent(1.0);
        let root = tree.add(Panel::new(style).background(theme::BG));
        let empty = tree.add_child(
            root,
            Label::new("Click ▶ beside a #Preview to show it here.")
                .color(theme::TEXT_MUTED)
                .with_style(Style {
                    margin: oxide_ui::kit::taffy::Rect {
                        left: LengthPercentageAuto::auto(),
                        right: LengthPercentageAuto::auto(),
                        top: LengthPercentageAuto::length(40.0),
                        bottom: LengthPercentageAuto::auto(),
                    },
                    ..Default::default()
                }),
        );
        Self {
            root,
            empty,
            shown: None,
        }
    }

    /// The file whose preview it shows.
    pub fn file(&self) -> Option<&Path> {
        self.shown.as_ref().map(|(_, _, p)| p.as_path())
    }

    #[cfg(test)]
    pub(crate) fn pane(&mut self) -> Option<&mut LivePane> {
        self.shown.as_mut().map(|(p, _, _)| p)
    }

    /// Show `file`'s preview `index` (its ▶ clicked): picked in the
    /// session showing that file, else a new pane for it (the last one's
    /// session stopped).
    pub fn send(
        &mut self,
        tree: &mut WidgetTree,
        file: &Path,
        index: usize,
        contribution: LivePreviewContribution,
    ) {
        if let Some((pane, _, path)) = &mut self.shown
            && path == file
        {
            pane.asked_preview.set(Some(index));
            return;
        }
        if let Some((_, holder, _)) = self.shown.take() {
            tree.remove(holder);
        }
        let mut style = fill_column();
        style.position = oxide_ui::kit::taffy::Position::Relative;
        let holder = tree.add_child(self.root, Panel::new(style));
        let mut pane = live_pane(tree, holder, contribution);
        pane.selected = index;
        tree.set_hidden(self.empty, true);
        self.shown = Some((pane, holder, file.to_path_buf()));
        tree.set_needs_layout();
    }

    /// What it shows and what its session is doing (D-368).
    pub fn status(&self) -> Option<PreviewStatus> {
        let (pane, _, file) = self.shown.as_ref()?;
        Some(PreviewStatus {
            file: file.clone(),
            previews: pane.markers.iter().map(|m| m.name.clone()).collect(),
            selected: pane.asked_preview.get().unwrap_or(pane.selected),
            devices: pane.devices.clone(),
            device: pane.device.clone(),
            dark: pane.asked_dark.get().unwrap_or(pane.dark),
            state: pane.state.clone(),
            generation: pane.generation,
        })
    }

    /// Another of the file's previews, by its place in the status's list.
    pub fn select(&self, index: usize) {
        if let Some((pane, _, _)) = &self.shown {
            pane.asked_preview.set(Some(index));
        }
    }

    /// Show on the device at `index` of the status's list (rebuilt there).
    pub fn choose_device(&self, index: usize) {
        if let Some((pane, _, _)) = &self.shown {
            pane.asked_device.set(Some(index));
        }
    }

    /// Light or dark.
    pub fn set_dark(&self, dark: bool) {
        if let Some((pane, _, _)) = &self.shown {
            pane.asked_dark.set(Some(dark));
        }
    }

    /// Rebuild from scratch (its Refresh button).
    pub fn refresh(&self) {
        if let Some((pane, _, _)) = &self.shown {
            pane.asked_refresh.set(true);
        }
    }

    /// Take a picture of what shows, once what's been asked of it is done
    /// ([`PreviewPanel::take_picture`] has it later).
    pub fn ask_picture(&self) {
        if let Some((pane, _, _)) = &self.shown {
            pane.asked_picture.set(true);
        }
    }

    /// The picture asked for, when it has come: width, height, RGBA8.
    pub fn take_picture(&mut self) -> Option<(u32, u32, std::sync::Arc<[u8]>)> {
        self.shown.as_mut()?.0.picture.take()
    }

    /// Each frame: the pane synced (its file's editor if it's open, the
    /// session running while the window shows).
    pub fn sync(
        &mut self,
        tree: &mut WidgetTree,
        editor: Option<WidgetId>,
        shown: bool,
        wake: Option<&Wake>,
    ) {
        if let Some((pane, _, path)) = &mut self.shown {
            let path = path.clone();
            pane.sync(tree, editor, &path, shown, wake);
        }
    }
}

/// How long typing pauses before a live preview builds again.
const LIVE_PAUSE: std::time::Duration = std::time::Duration::from_millis(400);

/// A live preview's pane (D-333; in the Preview tool window since D-352): a
/// toolbar (the file's previews, the device, light or dark, Refresh,
/// what's happening) over the canvas, and the session making its frames,
/// started once the pane shows.
pub(crate) struct LivePane {
    contribution: LivePreviewContribution,
    pub(crate) canvas: WidgetId,
    picker: WidgetId,
    /// The devices' picker (hidden with one place only) and its list.
    pub(crate) device_picker: WidgetId,
    devices: Vec<(String, String)>,
    /// The device shown on (`None`: the contribution's default).
    device: Option<String>,
    pub(crate) asked_device: Rc<std::cell::Cell<Option<usize>>>,
    status: WidgetId,
    /// What's being built (D-355): a spinner and the step, under the
    /// toolbar, over the canvas's margin (so the preview doesn't move).
    progress: WidgetId,
    progress_label: WidgetId,
    markers: Vec<PreviewMarker>,
    /// The text version the markers are for.
    markers_for: Option<u64>,
    pub selected: usize,
    pub(crate) asked_preview: Rc<std::cell::Cell<Option<usize>>>,
    pub(crate) asked_dark: Rc<std::cell::Cell<Option<bool>>>,
    pub(crate) asked_refresh: Rc<std::cell::Cell<bool>>,
    asked_picture: std::cell::Cell<bool>,
    picture: Option<(u32, u32, std::sync::Arc<[u8]>)>,
    dark: bool,
    pub(crate) inputs: Rc<RefCell<Vec<SurfaceInput>>>,
    /// The canvas size last told the session (points).
    canvas_sent: Option<(f32, f32)>,
    pub session: Option<Box<dyn PreviewSession>>,
    /// The text version last sent to the session, the one last seen and
    /// when it changed, and the saved text's hash last seen.
    sent: Option<u64>,
    seen: Option<(u64, std::time::Instant)>,
    saved: Option<u64>,
    /// What its session last said, and how many times it has (D-368: the
    /// agents' tools wait on it).
    state: PaneState,
    generation: u64,
}

/// What a preview pane is doing (D-368).
#[derive(Clone, Debug, Default, PartialEq)]
pub enum PaneState {
    /// Nothing started (the window hasn't shown, or no previews).
    #[default]
    Idle,
    /// Building or starting: the step.
    Working(String),
    Ready,
    /// Why it failed (a compile error, a crash), whole.
    Failed(String),
}

/// What the Preview window shows (D-368), for the agents' tools.
#[derive(Clone, Debug, PartialEq)]
pub struct PreviewStatus {
    pub file: PathBuf,
    /// The file's previews' names, and the one shown.
    pub previews: Vec<String>,
    pub selected: usize,
    /// The devices there are (ids and names), and the one shown on
    /// (`None`: the first, or the only place).
    pub devices: Vec<(String, String)>,
    pub device: Option<String>,
    pub dark: bool,
    pub state: PaneState,
    /// Bumped with each thing the session says.
    pub generation: u64,
}

impl LivePane {
    #[cfg(test)]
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
                // Square until the new device says otherwise.
                v.set_corner_radius(0.0);
            }
        }
    }

    /// The build's step shown with the spinner, or the row hidden.
    fn set_progress(&self, tree: &mut WidgetTree, step: Option<&str>) {
        if tree.is_hidden(self.progress) != step.is_none() {
            tree.set_hidden(self.progress, step.is_none());
            tree.set_needs_layout();
        }
        if let Some(text) = step
            && let Some(l) = tree.get_mut_quiet::<Label>(self.progress_label)
            && l.text() != text
            && let Some(l) = tree.get_mut::<Label>(self.progress_label)
        {
            l.set_text(text);
            tree.set_needs_layout();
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

    /// Each frame (shown or not: `shown`): the file's previews followed
    /// (from its editor while it's open: `editor`), the session started,
    /// fed and polled. A file no longer open keeps its preview as it was.
    pub(crate) fn sync(
        &mut self,
        tree: &mut WidgetTree,
        editor: Option<WidgetId>,
        path: &Path,
        shown: bool,
        wake: Option<&Wake>,
    ) {
        let open = editor.and_then(|e| tree.get_mut_quiet::<EditorView>(e));
        let (version, saved) = match open {
            Some(e) => (e.buffer.version(), e.buffer.saved_hash()),
            // Not open: as last seen (nothing to build again).
            None => (self.markers_for.unwrap_or(0), self.saved),
        };
        let text = |tree: &mut WidgetTree| {
            editor
                .and_then(|e| tree.get_mut_quiet::<EditorView>(e))
                .map(|e| e.buffer.text())
                .or_else(|| std::fs::read_to_string(path).ok())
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
            self.state = PaneState::Working("Starting".into());
            self.generation += 1;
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
        let m = 2.0 * oxide_ui::kit::widgets::SURFACE_MARGIN;
        let room = ((c.w - m).max(1.0).floor(), (c.h - m).max(1.0).floor());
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
        let asked = self.asked_refresh.take();
        let refresh = asked || (saved != self.saved) || (self.sent != Some(version) && paused);
        if refresh {
            self.saved = saved;
            self.sent = Some(version);
            let t = text(tree);
            if let Some(s) = self.session.as_mut() {
                if asked {
                    s.rebuild(&t);
                } else {
                    s.refresh(&t);
                }
            }
        } else if self.sent != Some(version)
            && let Some((_, at)) = self.seen
        {
            // Wake when the pause is over.
            let r = tree.frame(self.canvas);
            tree.invalidate_at(oxide_render::Rect::new(r.x, r.y, 1.0, 1.0), at + LIVE_PAUSE);
        }
        if self.asked_picture.take()
            && let Some(s) = self.session.as_mut()
        {
            s.picture();
        }
        let events = self.session.as_mut().map(|s| s.poll()).unwrap_or_default();
        for ev in events {
            match ev {
                PreviewEvent::Frame {
                    width,
                    height,
                    scale,
                    staged,
                } => {
                    if let Some(v) = tree.get_mut::<SurfaceView>(self.canvas) {
                        v.frame_arrived(width, height, scale);
                        v.set_staged(staged);
                    }
                }
                PreviewEvent::Picture {
                    width,
                    height,
                    pixels,
                } => self.picture = Some((width, height, pixels)),
                PreviewEvent::Screen { corner_radius } => {
                    if let Some(v) = tree.get_mut::<SurfaceView>(self.canvas) {
                        v.set_corner_radius(corner_radius);
                    }
                }
                PreviewEvent::Layer { id, width, height } => {
                    if let Some(v) = tree.get_mut::<SurfaceView>(self.canvas) {
                        v.set_layer(Some((id, width, height)));
                    }
                }
                PreviewEvent::Working(what) => {
                    self.state = PaneState::Working(what.clone());
                    self.generation += 1;
                    if let Some(v) = tree.get_mut::<SurfaceView>(self.canvas) {
                        v.set_dimmed(true);
                    }
                    self.set_status(tree, "", theme::TEXT_MUTED);
                    self.set_progress(tree, Some(&what));
                }
                PreviewEvent::Ready => {
                    self.state = PaneState::Ready;
                    self.generation += 1;
                    if let Some(v) = tree.get_mut::<SurfaceView>(self.canvas) {
                        v.set_dimmed(false);
                    }
                    self.set_status(tree, "", theme::TEXT_MUTED);
                    self.set_progress(tree, None);
                }
                PreviewEvent::Failed(why) => {
                    self.state = PaneState::Failed(why.clone());
                    self.generation += 1;
                    if let Some(v) = tree.get_mut::<SurfaceView>(self.canvas) {
                        v.set_dimmed(true);
                    }
                    self.set_progress(tree, None);
                    let first = why.lines().next().unwrap_or("").to_string();
                    self.set_status(tree, &first, oxide_ui::theme::ERROR_TEXT);
                }
            }
        }
    }
}

/// A live preview's pane in `pane`: its toolbar and its canvas.
fn live_pane(
    tree: &mut WidgetTree,
    pane: WidgetId,
    contribution: LivePreviewContribution,
) -> LivePane {
    use oxide_ui::kit::taffy::{AlignItems, LengthPercentage, Rect};
    use oxide_ui::kit::widgets::{Label, PopUpButton};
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
                right: LengthPercentage::length(12.0),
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
    // Refresh: an icon button, its name the tooltip (D-355).
    tree.add_child(
        bar,
        oxide_ui::kit::widgets::IconBar::new(vec![(
            oxide_ui::icons::refresh().clone(),
            "Refresh".into(),
        )])
        .on_click(move |_, _| a.set(true)),
    );
    // Shrinks and is cut with "…" at the panel's edge.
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
    // What's being built (D-355): over the canvas's top margin, under
    // the toolbar, while it builds.
    let progress = tree.add_child(
        pane,
        Panel::new(Style {
            position: oxide_ui::kit::taffy::Position::Absolute,
            inset: Rect {
                left: LengthPercentageAuto::length(14.0),
                right: LengthPercentageAuto::length(14.0),
                top: LengthPercentageAuto::length(40.0),
                bottom: LengthPercentageAuto::auto(),
            },
            flex_direction: FlexDirection::Row,
            align_items: AlignItems::CENTER,
            gap: oxide_ui::kit::taffy::Size {
                width: LengthPercentage::length(6.0),
                height: LengthPercentage::length(0.0),
            },
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::auto(),
                height: Dimension::length(22.0),
            },
            ..Default::default()
        }),
    );
    tree.add_child(progress, oxide_ui::kit::widgets::Spinner::new());
    let progress_label = tree.add_child(
        progress,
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
    tree.set_hidden(progress, true);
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
        progress,
        progress_label,
        markers: Vec::new(),
        markers_for: None,
        selected: 0,
        asked_preview,
        asked_dark,
        asked_refresh,
        asked_picture: Default::default(),
        picture: None,
        dark: true,
        inputs,
        canvas_sent: None,
        session: None,
        sent: None,
        seen: None,
        saved: None,
        state: PaneState::Idle,
        generation: 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::live_preview::test_session::{Log, TestSession};

    fn contribution(log: Rc<RefCell<Log>>) -> LivePreviewContribution {
        LivePreviewContribution {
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
            start: Rc::new(move |_| Box::new(TestSession::new(log.clone(), (80, 40)))),
        }
    }

    /// A preview sent from the gutter (D-352): the session starts once the
    /// window shows, its frames reach the canvas, the canvas's input
    /// reaches it, another of the file's previews is picked in the same
    /// session, Refresh sends the text, and another file's preview
    /// replaces it (the first session stopped).
    /// What the agents' tools read and set (D-368): the file, its
    /// previews, the state and its generation; refresh and appearance.
    #[test]
    fn the_panel_reports_its_state_for_agents() {
        let log: Rc<RefCell<Log>> = Rc::default();
        let mut tree = WidgetTree::new();
        let mut panel = PreviewPanel::new(&mut tree);
        tree.set_root(panel.root);
        assert!(panel.status().is_none(), "nothing sent");
        let text = "@preview(\"One\") {}\n@preview(\"Two\") {}\n";
        let editor = tree.add_child(
            panel.root,
            EditorView::new(
                text,
                Some(PathBuf::from("/p/a.pv")),
                Box::new(|_| Vec::new()),
            ),
        );
        let wake: Wake = std::sync::Arc::new(|| {});
        panel.send(
            &mut tree,
            Path::new("/p/a.pv"),
            1,
            contribution(log.clone()),
        );
        panel.sync(&mut tree, Some(editor), true, Some(&wake));
        let s = panel.status().unwrap();
        assert_eq!(s.file, PathBuf::from("/p/a.pv"));
        assert_eq!(s.previews, ["One", "Two"]);
        assert_eq!(s.selected, 1);
        assert!(s.generation > 0, "started: {s:?}");
        assert!(s.dark);
        panel.set_dark(false);
        assert!(!panel.status().unwrap().dark, "asked shows at once");
        panel.refresh();
        panel.sync(&mut tree, Some(editor), true, Some(&wake));
        assert_eq!(log.borrow().dark, [false]);
        assert_eq!(log.borrow().texts.len(), 1, "rebuilt once");
    }

    #[test]
    fn sent_previews_run_in_the_panel() {
        let log: Rc<RefCell<Log>> = Rc::default();
        let mut tree = WidgetTree::new();
        let mut panel = PreviewPanel::new(&mut tree);
        tree.set_root(panel.root);
        let text = "struct A {}\n@preview(\"One\") {}\n@preview(\"Two\") {}\n";
        let editor = tree.add_child(
            panel.root,
            EditorView::new(
                text,
                Some(PathBuf::from("/p/a.pv")),
                Box::new(|_| Vec::new()),
            ),
        );
        let wake: Wake = std::sync::Arc::new(|| {});
        assert!(!tree.is_hidden(panel.empty), "nothing sent yet");
        panel.send(
            &mut tree,
            Path::new("/p/a.pv"),
            0,
            contribution(log.clone()),
        );
        assert!(tree.is_hidden(panel.empty));
        // Hidden: nothing runs.
        panel.sync(&mut tree, Some(editor), false, Some(&wake));
        assert!(panel.pane().unwrap().session.is_none());
        panel.sync(&mut tree, Some(editor), true, Some(&wake));
        let pane = panel.pane().unwrap();
        assert_eq!(
            pane.markers()
                .iter()
                .map(|m| m.name.as_str())
                .collect::<Vec<_>>(),
            ["One", "Two"]
        );
        assert!(pane.session.is_some(), "started once shown");
        let canvas = pane.canvas;
        assert_eq!(
            tree.get_mut_quiet::<SurfaceView>(canvas)
                .unwrap()
                .frame_points(),
            (40.0, 20.0),
            "its first frame, at 2x"
        );
        panel
            .pane()
            .unwrap()
            .inputs
            .borrow_mut()
            .push(SurfaceInput::MouseDown {
                x: 5.0,
                y: 5.0,
                button: 0,
                clicks: 1,
            });
        panel.sync(&mut tree, Some(editor), true, Some(&wake));
        assert_eq!(log.borrow().inputs.len(), 1);
        // The second ▶ of the same file: picked, same session.
        panel.send(
            &mut tree,
            Path::new("/p/a.pv"),
            1,
            contribution(log.clone()),
        );
        panel.sync(&mut tree, Some(editor), true, Some(&wake));
        assert_eq!(log.borrow().selected, [1]);
        assert_eq!(panel.pane().unwrap().selected, 1);
        panel.pane().unwrap().asked_refresh.set(true);
        panel.sync(&mut tree, Some(editor), true, Some(&wake));
        assert!(log.borrow().texts[0].contains("@preview(\"Two\")"));
        panel.pane().unwrap().asked_dark.set(Some(false));
        panel.sync(&mut tree, Some(editor), true, Some(&wake));
        assert_eq!(log.borrow().dark, [false]);
        // The file closed: it stays, as it was.
        tree.remove(editor);
        panel.sync(&mut tree, None, true, Some(&wake));
        assert!(panel.pane().unwrap().session.is_some());
        // Another file's preview: a new pane; the first session stopped.
        let before = Rc::strong_count(&log);
        panel.send(
            &mut tree,
            Path::new("/p/b.pv"),
            0,
            contribution(log.clone()),
        );
        assert_eq!(panel.file(), Some(Path::new("/p/b.pv")));
        assert!(panel.pane().unwrap().session.is_none());
        assert!(Rc::strong_count(&log) < before, "the first session dropped");
    }

    #[test]
    fn devices_restart_the_session_there() {
        let log: Rc<RefCell<Log>> = Rc::default();
        let l = log.clone();
        let asked: Rc<RefCell<Vec<Option<String>>>> = Rc::default();
        let a = asked.clone();
        let mut tree = WidgetTree::new();
        let mut panel = PreviewPanel::new(&mut tree);
        tree.set_root(panel.root);
        let editor = tree.add_child(
            panel.root,
            EditorView::new(
                "@preview\n",
                Some(PathBuf::from("/p/a.pv")),
                Box::new(|_| Vec::new()),
            ),
        );
        let c = LivePreviewContribution {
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
        };
        crate::live_preview::choose_device(None);
        let wake: Wake = std::sync::Arc::new(|| {});
        panel.send(&mut tree, Path::new("/p/a.pv"), 0, c);
        panel.sync(&mut tree, Some(editor), true, Some(&wake));
        let picker = panel.pane().unwrap().device_picker;
        assert!(!tree.is_hidden(picker), "two devices: a picker");
        assert_eq!(*asked.borrow(), [None], "the default first");
        panel.pane().unwrap().asked_device.set(Some(1));
        panel.sync(&mut tree, Some(editor), true, Some(&wake));
        assert_eq!(*asked.borrow(), [None, Some("there".to_string())]);
        assert_eq!(
            crate::live_preview::chosen_device().as_deref(),
            Some("there"),
            "remembered for the next pane"
        );
        crate::live_preview::choose_device(None);
    }
}
