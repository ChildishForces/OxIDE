//! A session's pictures and videos over the window (D-1797942146), as the
//! phone's gallery shows them (`apps/ios`, `MediaGallery.swift`): a click
//! on a message's thumbnail opens it at that one, large (fitted to the
//! window, never past its own size), over a dark scrim. ← and → (and the
//! buttons either side) go through every picture and video in the
//! session's messages, oldest first, sliding across the window as the
//! phone's swipe does; "3 of 7" says where you are. A
//! video plays in place, as on the phone (AVFoundation's player): play or
//! pause, where it is, a scrubber and what's left. Esc, the close button
//! or a click outside the picture close it, the focus going back to where
//! it was. Its top bar opens the file in an editor tab (a picture the
//! image viewer reads), in the system's app for it, or shows it in the
//! file manager: what a click on a thumbnail did before.
//!
//! It opens out of the thumbnail clicked, which grows into the picture's
//! place as the scrim comes up, and closes back into the thumbnail of the
//! one then shown (D-1797979686); with none in sight it fades.
//!
//! It's one widget, its controls drawn and hit-tested by it (as the
//! thumbnails' strip is), each a virtual child for accessibility.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use oxide_render::{Quad, Rect, ShapedLine};
use oxide_ui::anim::Spring;
use oxide_ui::kit::{
    AccessCx, Action, Composite, DrawCx, Event, EventCx, OverlayOptions, OverlayWindow, Placement,
    Widget, WidgetId, WidgetTree, actions,
};
use oxide_ui::theme::{self, motion};

use super::media::{self, Kind};

/// What the gallery asks of the chat that opened it.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Act {
    /// In an editor tab (the image viewer).
    OpenInEditor(PathBuf),
    /// In the system's app for it.
    OpenExternally(PathBuf),
    /// Shown in the file manager.
    Reveal(PathBuf),
}

/// Its controls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Control {
    OpenInEditor,
    OpenExternally,
    Reveal,
    Close,
    Previous,
    Next,
    Play,
    Scrubber,
}

impl Control {
    fn name(self, playing: bool) -> &'static str {
        match self {
            Control::OpenInEditor => "Open in Editor",
            Control::OpenExternally => "Open in Default App",
            Control::Reveal if cfg!(target_os = "macos") => "Show in Finder",
            Control::Reveal => "Show in Folder",
            Control::Close => "Close",
            Control::Previous => "Previous",
            Control::Next => "Next",
            Control::Play if playing => "Pause",
            Control::Play => "Play",
            Control::Scrubber => "Position",
        }
    }

    fn icon(self, playing: bool) -> &'static oxide_render::Icon {
        match self {
            Control::OpenInEditor => oxide_ui::icons::editor_only(),
            Control::OpenExternally => oxide_ui::icons::export(),
            Control::Reveal => oxide_ui::icons::folder(),
            Control::Close => oxide_ui::icons::close_small(),
            Control::Previous => oxide_ui::icons::general_left(),
            Control::Next => oxide_ui::icons::general_right(),
            Control::Play if playing => oxide_ui::icons::run_pause(),
            Control::Play | Control::Scrubber => oxide_ui::icons::run_run(),
        }
    }

    /// Its accessibility child's id.
    fn local(self) -> u32 {
        10 + self as u32
    }

    const ALL: [Control; 8] = [
        Control::OpenInEditor,
        Control::OpenExternally,
        Control::Reveal,
        Control::Close,
        Control::Previous,
        Control::Next,
        Control::Play,
        Control::Scrubber,
    ];
}

/// Around everything, and between a bar and the picture (logical px).
const MARGIN: f32 = 16.0;
/// A bar's height: a pill of buttons.
const BAR: f32 = 36.0;
/// A button in a bar.
const BUTTON: f32 = 28.0;
/// The round previous and next buttons.
const SIDE: f32 = 40.0;
const ICON: f32 = 16.0;
/// The video's bar at most this wide.
const VIDEO_BAR_W: f32 = 560.0;
const TRACK: f32 = 4.0;
const KNOB: f32 = 12.0;
/// A file that can't be shown: a tile with its name.
const TILE: (f32, f32) = (320.0, 120.0);
/// After a video opens or seeks, frames are looked for this long while
/// it's paused (the one to show comes a moment later).
const FRAME_WAIT: Duration = Duration::from_secs(1);

/// Its spring's value when it's open: about the px a picture travels, so
/// it stops moving when that can't be seen.
const OPEN: f32 = 1000.0;

/// Where everything goes, worked out as it's drawn.
#[derive(Clone, Debug, Default)]
struct Parts {
    /// The window's title bar, kept clear: its buttons are over the
    /// gallery, and it still drags the window (D-1797976759).
    title_bar: Rect,
    /// The picture's area and the picture in it.
    stage: Rect,
    media: Rect,
    /// The name and "3 of 7".
    title: Rect,
    /// The buttons at the top right.
    actions: Rect,
    /// The video's bar, and its scrubber's track.
    video: Option<Rect>,
    track: Rect,
    /// What the pictures cross as they slide: the window's width, from
    /// under the top bar down.
    strip: Rect,
    controls: Vec<(Control, Rect)>,
}

pub(super) struct Gallery {
    items: Vec<PathBuf>,
    at: usize,
    /// Focused again as it closes.
    back: Option<WidgetId>,
    on_act: Box<dyn FnMut(Act)>,
    /// The video shown, playing in place, and its frames.
    player: Option<oxide_ui::VideoPlayer>,
    frames: oxide_render::Surface,
    /// The latest frame's size (px), once one came.
    frame_size: Option<(f32, f32)>,
    /// How far (logical px) the picture shown is from its place, on its
    /// way there: turning to another moves the strip of them.
    slide: Spring,
    /// The video turned from, its last frame and that frame's size, while
    /// it slides away.
    left: Option<(usize, oxide_render::Surface, (f32, f32))>,
    /// Frames looked for until then while paused (opened, sought).
    wait_frames: Option<Instant>,
    playing: bool,
    /// The second shown by the clock, and the duration.
    clock: (i64, i64),
    scrubbing: bool,
    hovered: Option<Control>,
    parts: Parts,
    /// How far it's open, 0 to [`OPEN`]: the picture on its way between
    /// its thumbnail and its place, and the scrim and the bars fading.
    open: Spring,
    /// The thumbnail it comes from or goes back to while it's on its way
    /// (`None`: the whole gallery fades), looked for once it has `begun`.
    tile: Option<media::Tile>,
    begun: bool,
    /// The strip clicked: gone back to when it has the picture.
    origin: Option<WidgetId>,
    /// Closed, and on its way out: nothing reaches it any more.
    closing: bool,
    /// Shaped text, by what it says.
    text: Vec<(String, ShapedLine)>,
}

impl Gallery {
    /// Show `items` at `at` over the window, focused; `back` is focused
    /// again as it closes.
    pub(super) fn show(
        tree: &mut WidgetTree,
        items: Vec<PathBuf>,
        at: usize,
        back: Option<WidgetId>,
        on_act: impl FnMut(Act) + 'static,
    ) -> WidgetId {
        let at = at.min(items.len().saturating_sub(1));
        // One still on its way out goes at once.
        if let Some(old) = media::gallery_up() {
            tree.close_overlay(old);
            media::none_lifted(tree);
        }
        let id = tree.show_overlay(
            Gallery {
                items,
                at,
                back,
                on_act: Box::new(on_act),
                player: None,
                frames: oxide_render::Surface::new(),
                frame_size: None,
                slide: motion::SPRING_PAGE.spring(0.0),
                left: None,
                wait_frames: None,
                playing: false,
                clock: (-1, -1),
                scrubbing: false,
                hovered: None,
                parts: Parts::default(),
                open: motion::SPRING_LIFT.spring(0.0),
                tile: None,
                begun: false,
                origin: media::take_pressed(),
                closing: false,
                text: Vec::new(),
            },
            Rect::default(),
            OverlayOptions {
                placement: Placement::Fill,
                gap: 0.0,
                takes_keys_first: false,
                dismiss_on_outside_click: false,
                // Over the window's content, not in a window of its own.
                window: OverlayWindow::InWindow,
            },
        );
        tree.set_focus(Some(id));
        if let Some(g) = tree.get_mut_quiet::<Gallery>(id) {
            g.shown(id);
            g.open.target = OPEN;
            if motion::instant() {
                g.open.value = OPEN;
            }
        }
        tree.start_animation(id);
        id
    }

    #[cfg(test)]
    pub(super) fn items_for_test(&self) -> (Vec<PathBuf>, usize) {
        (self.items.clone(), self.at)
    }

    /// Its Open in Editor button, where it was last drawn.
    #[cfg(test)]
    pub(super) fn open_in_editor_for_test(&self) -> Option<Rect> {
        self.parts
            .controls
            .iter()
            .find(|(c, _)| *c == Control::OpenInEditor)
            .map(|(_, r)| *r)
    }

    /// Where its picture goes (window px), drawn again as a picture comes.
    pub(super) fn stage(&self) -> Rect {
        self.parts.stage
    }

    fn path(&self) -> &Path {
        &self.items[self.at]
    }

    fn video(&self) -> bool {
        self.is_video(self.at)
    }

    fn is_video(&self, k: usize) -> bool {
        media::kind(&self.items[k]) == Some(Kind::Video)
    }

    /// The picture shown can open in an editor tab: one the image viewer
    /// reads, or an SVG.
    fn opens_in_editor(&self) -> bool {
        let p = self.path();
        p.extension().is_some_and(|e| e.eq_ignore_ascii_case("svg"))
            || crate::viewers::kind_by_name(p) == Some(crate::viewers::Kind::Image)
    }

    /// Item `at` is shown: its pictures asked for, a video's player made
    /// and started.
    fn shown(&mut self, id: WidgetId) {
        media::gallery_wants(Some(id), &self.items, self.at);
        self.player = None;
        self.frames = oxide_render::Surface::new();
        self.frame_size = None;
        self.playing = false;
        self.scrubbing = false;
        self.clock = (-1, -1);
        if self.video() && self.path().exists() {
            self.player = oxide_ui::VideoPlayer::open(self.path());
            if let Some(p) = &self.player {
                // It plays as it's turned to, as on the phone.
                p.play();
                self.playing = true;
                self.wait_frames = Some(Instant::now() + FRAME_WAIT);
            }
        }
    }

    /// Item `to`, if there's one.
    fn go(&mut self, cx: &mut EventCx, to: usize) {
        if to >= self.items.len() || to == self.at {
            return;
        }
        if let Some(size) = self.frame_size.take() {
            self.left = Some((self.at, std::mem::take(&mut self.frames), size));
        }
        if motion::instant() {
            self.left = None;
        } else {
            // The strip stays where it is and heads for `to`: turned again
            // on the way, it carries on from there at its speed.
            self.slide.value += (to as f32 - self.at as f32) * self.parts.strip.w;
        }
        self.at = to;
        self.shown(cx.id());
        cx.request_animation();
        // Turned while still opening: it's open now.
        self.put_back(cx);
        self.open.value = OPEN;
        self.open.velocity = 0.0;
        // Everything but the scrim changes.
        cx.set_needs_display();
        cx.accessibility_changed();
    }

    /// Close it: the focus goes back at once, and the picture to its
    /// thumbnail in the chat if that's in sight.
    fn close(&mut self, cx: &mut EventCx) {
        if self.closing {
            return;
        }
        self.closing = true;
        self.hovered = None;
        self.scrubbing = false;
        if let Some(p) = &self.player {
            p.pause();
        }
        if let Some(b) = self.back {
            cx.focus(b);
        }
        if motion::instant() {
            self.gone(cx);
            return;
        }
        self.open.target = 0.0;
        self.aim(cx);
        cx.request_animation();
        cx.set_needs_display();
        cx.accessibility_changed();
    }

    /// Off the screen.
    fn gone(&mut self, cx: &mut EventCx) {
        self.put_back(cx);
        self.player = None;
        media::gallery_gone(cx.id());
        cx.close_overlay(cx.id());
    }

    /// Find the thumbnail of the picture shown, where it is now (the chat
    /// may scroll under the gallery), and leave its place empty.
    fn aim(&mut self, cx: &mut EventCx) {
        let first = self.tile.map(|t| t.strip).or(self.origin);
        let found = media::tile_of(cx, self.path(), first);
        if let Some(t) = found {
            if self.tile.is_some_and(|old| old.strip != t.strip) {
                self.put_back(cx);
            }
            media::lift(cx, t, true);
            self.tile = Some(t);
        }
        self.open.stiffness = if self.tile.is_some() {
            motion::SPRING_LIFT.stiffness
        } else {
            // A fade: as menus come and go.
            motion::SPRING_POPUP.stiffness
        };
    }

    fn put_back(&mut self, cx: &mut EventCx) {
        if let Some(t) = self.tile.take() {
            media::lift(cx, t, false);
        }
    }

    /// Move it on its way in or out. `false` once it's gone.
    fn step_open(&mut self, cx: &mut EventCx, dt: f32) -> bool {
        if self.open.value == self.open.target && !self.closing {
            return true;
        }
        if !self.begun || self.tile.is_some() {
            self.begun = true;
            self.aim(cx);
        }
        self.open.step(dt);
        if self.open.is_settled() {
            self.open.value = self.open.target;
            if self.closing {
                self.gone(cx);
                return false;
            }
            self.put_back(cx);
        }
        cx.set_needs_display();
        true
    }

    fn act(&mut self, cx: &mut EventCx, act: Act) {
        // Shown behind it, or in front of the window: it goes first, at
        // once.
        self.closing = true;
        if let Some(b) = self.back {
            cx.focus(b);
        }
        if let Some(p) = &self.player {
            p.pause();
        }
        self.gone(cx);
        (self.on_act)(act);
    }

    fn toggle(&mut self, cx: &mut EventCx) {
        let Some(p) = &self.player else { return };
        if self.playing {
            p.pause();
        } else {
            p.play();
        }
        self.playing = !self.playing;
        cx.request_animation();
        self.repaint_video_bar(cx);
        cx.accessibility_changed();
    }

    fn seek_to(&mut self, cx: &mut EventCx, x: f32, exact: bool) {
        let Some(p) = &self.player else { return };
        let d = p.duration();
        let t = self.parts.track;
        if d <= 0.0 || t.w <= 0.0 {
            return;
        }
        let f = ((x - t.x) / t.w).clamp(0.0, 1.0) as f64;
        p.seek(f * d, exact);
        self.wait_frames = Some(Instant::now() + FRAME_WAIT);
        cx.request_animation();
        self.repaint_video_bar(cx);
    }

    fn repaint_video_bar(&self, cx: &mut EventCx) {
        if let Some(r) = self.parts.video {
            cx.set_needs_display_in(r);
        }
    }

    fn control_at(&self, pos: (f32, f32)) -> Option<Control> {
        self.parts
            .controls
            .iter()
            .find(|(_, r)| contains(r, pos))
            .map(|(c, _)| *c)
    }

    fn enabled(&self, c: Control) -> bool {
        match c {
            Control::Previous => self.at > 0,
            Control::Next => self.at + 1 < self.items.len(),
            Control::Play | Control::Scrubber => self.player.is_some(),
            _ => true,
        }
    }

    fn press(&mut self, cx: &mut EventCx, c: Control) {
        if !self.enabled(c) {
            return;
        }
        let path = self.path().to_path_buf();
        match c {
            Control::OpenInEditor => self.act(cx, Act::OpenInEditor(path)),
            Control::OpenExternally => self.act(cx, Act::OpenExternally(path)),
            Control::Reveal => self.act(cx, Act::Reveal(path)),
            Control::Close => self.close(cx),
            Control::Previous => self.go(cx, self.at.wrapping_sub(1)),
            Control::Next => self.go(cx, self.at + 1),
            Control::Play => self.toggle(cx),
            Control::Scrubber => {}
        }
    }

    /// "3 of 7".
    fn position(&self) -> String {
        format!("{} of {}", self.at + 1, self.items.len())
    }

    fn name(&self) -> String {
        name(self.path())
    }

    /// `s` shaped (kept while it says the same).
    fn shaped(
        &mut self,
        cx: &mut DrawCx,
        key: &str,
        s: &str,
        color: oxide_render::Color,
    ) -> ShapedLine {
        let k = format!("{key}\u{0}{s}");
        if let Some((_, l)) = self.text.iter().find(|(t, _)| *t == k) {
            return l.clone();
        }
        let l = cx.text.shape_line(
            s,
            &[],
            color,
            &oxide_ui::kit::widgets::ui_style(13.0),
            cx.scale,
        );
        self.text
            .retain(|(t, _)| !t.starts_with(&format!("{key}\u{0}")));
        self.text.push((k, l.clone()));
        l
    }

    /// Item `k`'s own size (px) as it'll be shown.
    fn media_size(&self, k: usize) -> Option<(f32, f32)> {
        if let Some((_, size)) = self.frame_of(k) {
            return Some(size);
        }
        let mut size = None;
        media::picture_of(&self.items[k], |p| size = p.map(|(_, s, _)| s));
        size
    }

    /// Where everything goes in `b` (window px), with the title `title_w`
    /// wide.
    fn lay_out(&self, b: Rect, title_w: f32, scale: f32) -> Parts {
        let snap = |v: f32| (v * scale).round() / scale;
        let mut controls = Vec::new();
        // The top bar, under the window's title bar, whose buttons are
        // drawn over everything (at the left on macOS, the right
        // elsewhere): the name at the left, the buttons at the right.
        let title_bar = Rect::new(b.x, b.y, b.w, theme::metrics().header);
        let top = title_bar.y + title_bar.h;
        let title = Rect::new(
            b.x + MARGIN,
            top,
            (title_w + 32.0).min((b.w / 2.0 - MARGIN).max(0.0)),
            BAR,
        );
        let mut buttons = vec![Control::OpenExternally, Control::Reveal, Control::Close];
        if self.opens_in_editor() {
            buttons.insert(0, Control::OpenInEditor);
        }
        let pad = (BAR - BUTTON) / 2.0;
        let actions_w = buttons.len() as f32 * BUTTON + 2.0 * pad;
        let actions = Rect::new(b.x + b.w - MARGIN - actions_w, top, actions_w, BAR);
        for (k, c) in buttons.into_iter().enumerate() {
            controls.push((
                c,
                Rect::new(
                    actions.x + pad + k as f32 * BUTTON,
                    top + pad,
                    BUTTON,
                    BUTTON,
                ),
            ));
        }
        // The video's bar at the bottom.
        let video = self.video().then(|| {
            let w = (b.w - 2.0 * MARGIN).clamp(0.0, VIDEO_BAR_W);
            Rect::new(
                snap(b.x + (b.w - w) / 2.0),
                b.y + b.h - MARGIN - BAR,
                w,
                BAR,
            )
        });
        let mut track = Rect::default();
        if let Some(v) = video {
            controls.push((
                Control::Play,
                Rect::new(v.x + pad, v.y + pad, BUTTON, BUTTON),
            ));
            // The clocks either side of the track: 48 px each.
            let x0 = v.x + pad + BUTTON + 8.0 + 48.0;
            let x1 = v.x + v.w - 16.0 - 48.0;
            track = Rect::new(x0, v.y, (x1 - x0).max(0.0), BAR);
            controls.push((Control::Scrubber, track));
        }
        // The picture between the bars, and the round buttons either side.
        let stage_top = top + BAR + MARGIN;
        let side = self.items.len() > 1;
        let stage = self.stage_in(b, stage_top, self.at);
        if side {
            // The same place beside a picture and a video, whose area is
            // shorter: they stay still as the pictures slide.
            let h = b.y + b.h - MARGIN - stage_top;
            let y = snap(stage_top + (h - SIDE) / 2.0);
            controls.push((Control::Previous, Rect::new(b.x + MARGIN, y, SIDE, SIDE)));
            controls.push((
                Control::Next,
                Rect::new(b.x + b.w - MARGIN - SIDE, y, SIDE, SIDE),
            ));
        }
        let media = self.media_in(stage, self.at, scale);
        Parts {
            title_bar,
            stage,
            media,
            title,
            actions,
            video,
            track,
            strip: Rect::new(b.x, stage_top, b.w, (b.y + b.h - stage_top).max(0.0)),
            controls,
        }
    }

    /// Item `k`'s area in `b` (window px), from `top` down: over the bar a
    /// video has, and between the round buttons either side.
    fn stage_in(&self, b: Rect, top: f32, k: usize) -> Rect {
        let bottom = if self.is_video(k) {
            MARGIN + BAR + MARGIN
        } else {
            MARGIN
        };
        let inset = if self.items.len() > 1 {
            MARGIN + SIDE + MARGIN
        } else {
            MARGIN
        };
        Rect::new(
            b.x + inset,
            top,
            (b.w - 2.0 * inset).max(0.0),
            (b.y + b.h - bottom - top).max(0.0),
        )
    }

    /// Item `k` fitted in `stage`; a tile when there's nothing of it to
    /// show.
    fn media_in(&self, stage: Rect, k: usize, scale: f32) -> Rect {
        let snap = |v: f32| (v * scale).round() / scale;
        match self.media_size(k) {
            Some((w, h)) => fit((w, h), stage, scale, self.is_video(k)),
            None => {
                let (w, h) = (TILE.0.min(stage.w), TILE.1.min(stage.h));
                Rect::new(
                    snap(stage.x + (stage.w - w) / 2.0),
                    snap(stage.y + (stage.h - h) / 2.0),
                    w,
                    h,
                )
            }
        }
    }

    /// Item `k`'s latest video frame, if one came: the video shown's, or
    /// the one turned from while it slides away.
    fn frame_of(&self, k: usize) -> Option<(oxide_render::SurfaceId, (f32, f32))> {
        if let Some(size) = self.frame_size.filter(|_| k == self.at) {
            return Some((self.frames.id(), size));
        }
        self.left
            .as_ref()
            .filter(|l| l.0 == k)
            .map(|(_, frames, size)| (frames.id(), *size))
    }

    /// The picture shown, `f` of the way from `tile` to `to` in the window
    /// `b`: the thumbnail turning into the large one, with the edge and the
    /// play mark it has in the chat fading.
    fn draw_lifted(&mut self, cx: &mut DrawCx, tile: media::Tile, to: Rect, b: Rect, f: f32) {
        let m = between(tile.rect, to, f);
        let away = 1.0 - f;
        let radius = media::RADIUS * away;
        let faded = |c: oxide_render::Color, by: f32| c.with_alpha(c.a * by);
        // Under the chat's edges until it's clear of them.
        cx.scene.push_clip(between(tile.clip, b, f));
        cx.scene
            .quad(Quad::fill(m, faded(theme::FILL_SUBTLE.get(), away)).rounded(radius));
        let large = self.frame_of(self.at).map(|(id, _)| id).or_else(|| {
            let mut id = None;
            media::picture_of(self.path(), |p| id = p.map(|(_, _, s)| s.id()));
            id
        });
        if let Some(id) = large {
            cx.scene.surface(id, m, 1.0, radius);
        }
        // The thumbnail over it near its place: small, it's the sharper of
        // the two, and a video's isn't the frame it's at.
        let thumb = (1.0 - 2.0 * f).max(0.0);
        if let Some(id) = media::thumbnail_of(self.path()).filter(|_| thumb > 0.0) {
            cx.scene.surface(id, m, thumb, radius);
        }
        cx.scene.push_layer();
        if self.video() {
            let d = 32.0f32.min(m.w - 8.0).min(m.h - 8.0).max(0.0);
            let c = Rect::new(m.x + (m.w - d) / 2.0, m.y + (m.h - d) / 2.0, d, d);
            cx.scene
                .quad(Quad::fill(c, faded(theme::MEDIA_BADGE.get(), away)).rounded(d / 2.0));
            let i = (d * 0.5).round();
            cx.text.paint_icon(
                cx.scene,
                oxide_ui::icons::run_run(),
                (c.x + (d - i) / 2.0 + 1.0, c.y + (d - i) / 2.0),
                i,
                away,
            );
        }
        cx.scene.quad(
            Quad::fill(m, oxide_render::Color::TRANSPARENT)
                .rounded(radius)
                .border(1.0, faded(theme::BORDER.get(), away)),
        );
        cx.scene.pop_clip();
    }

    /// Item `k` in `m`: the video's frame, else the picture decoded large,
    /// else its thumbnail (scaled up until the large one comes), else a
    /// tile saying why there's none. Out of sight (`!visible`), only its
    /// pixels.
    fn draw_item(&mut self, cx: &mut DrawCx, k: usize, m: Rect, visible: bool) {
        let s = cx.scale;
        if let Some((frames, _)) = self.frame_of(k) {
            cx.scene.surface(frames, m, 1.0, 0.0);
            return;
        }
        let path = self.items[k].clone();
        let mut drawn = false;
        let scene = &mut *cx.scene;
        let known = media::picture_of(&path, |p| {
            if let Some((_, _, surface)) = p {
                scene.surface(surface.id(), m, 1.0, 0.0);
                drawn = true;
            }
        });
        if drawn || !visible {
            return;
        }
        if !known {
            // Still decoding.
            cx.scene
                .quad(Quad::fill(m, theme::FILL_SUBTLE.get()).rounded(6.0));
            return;
        }
        pill_tile(cx, m);
        let video = self.is_video(k);
        let icon = if video {
            oxide_ui::icons::run_run()
        } else {
            oxide_ui::icons::picture()
        };
        let why = if !path.exists() {
            "It isn't there any more."
        } else if video {
            "This video can't be played here."
        } else {
            "This picture can't be shown."
        };
        let line = self.shaped(cx, &format!("why{k}"), why, theme::UI_TEXT_SECONDARY.get());
        let iy = ((m.y + m.h / 2.0 - ICON - 6.0) * s).round() / s;
        cx.text.paint_icon(
            cx.scene,
            icon,
            (((m.x + (m.w - ICON) / 2.0) * s).round() / s, iy),
            ICON,
            1.0,
        );
        let tx = ((m.x + (m.w - line.width / s) / 2.0) * s).round() / s;
        cx.text.paint_line(
            cx.scene,
            &line,
            (tx, ((m.y + m.h / 2.0 + 4.0) * s).round() / s),
        );
    }

    /// How far it's open, 0 to 1.
    fn opened(&self) -> f32 {
        (self.open.value / OPEN).clamp(0.0, 1.0)
    }
}

/// A snapshot's gallery (`OXIDE_SNAPSHOT_GALLERY`, files separated by
/// commas), shown once at the first file: to look at it without an agent's
/// session. Nothing outside snapshots.
pub(super) fn snapshot(tree: &mut WidgetTree) {
    thread_local! {
        static DONE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }
    if DONE.with(|d| d.replace(true)) || std::env::var_os("OXIDE_SNAPSHOT_WAIT").is_none() {
        return;
    }
    let Ok(list) = std::env::var("OXIDE_SNAPSHOT_GALLERY") else {
        return;
    };
    let items: Vec<PathBuf> = list
        .split(',')
        .filter(|p| !p.trim().is_empty())
        .map(|p| PathBuf::from(p.trim()))
        .collect();
    if !items.is_empty() {
        let back = tree.focused();
        Gallery::show(tree, items, 0, back, |_| {});
    }
}

/// `size` (px) fitted in `stage`, centred, keeping its shape: a picture
/// never past its own size (at the screen's `scale`), a video as large as
/// fits.
fn fit(size: (f32, f32), stage: Rect, scale: f32, video: bool) -> Rect {
    let (w, h) = (size.0.max(1.0) / scale, size.1.max(1.0) / scale);
    let mut k = (stage.w / w).min(stage.h / h);
    if !video {
        k = k.min(1.0);
    }
    let (fw, fh) = (
        (w * k * scale).round() / scale,
        (h * k * scale).round() / scale,
    );
    let snap = |v: f32| (v * scale).round() / scale;
    Rect::new(
        snap(stage.x + (stage.w - fw) / 2.0),
        snap(stage.y + (stage.h - fh) / 2.0),
        fw,
        fh,
    )
}

/// `f` of the way from `a` to `b`.
fn between(a: Rect, b: Rect, f: f32) -> Rect {
    let at = |a: f32, b: f32| a + (b - a) * f;
    Rect::new(at(a.x, b.x), at(a.y, b.y), at(a.w, b.w), at(a.h, b.h))
}

fn contains(r: &Rect, (x, y): (f32, f32)) -> bool {
    x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h
}

fn name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    )
}

/// 0:07, 12:34, 1:02:03.
fn clock(seconds: f64) -> String {
    let s = if seconds.is_finite() {
        seconds.max(0.0) as i64
    } else {
        0
    };
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

/// A pill: the popups' colour and border, round ends.
fn pill(cx: &mut DrawCx, r: Rect) {
    cx.scene.quad(
        Quad::fill(r, theme::POPUP.get())
            .rounded(r.h.min(r.w) / 2.0)
            .border(1.0, theme::POPUP_BORDER.get()),
    );
}

impl Widget for Gallery {
    fn accepts_focus(&self) -> bool {
        true
    }

    /// Closed, it lets the mouse through while it's on its way out.
    fn hit_testable(&self) -> bool {
        !self.closing
    }

    fn composite(&self) -> Option<Composite> {
        // With a thumbnail to come from, the picture doesn't fade: `draw`
        // fades what's around it.
        let f = self.opened();
        (f < 1.0 && self.tile.is_none()).then_some(Composite {
            opacity: f,
            offset: (0.0, 0.0),
        })
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let s = cx.scale;
        let name = self.name();
        let position = self.position();
        let title = self.shaped(cx, "name", &name, theme::UI_TEXT.get());
        let pos = self.shaped(cx, "position", &position, theme::UI_TEXT_SECONDARY.get());
        let title_w = (title.width + pos.width) / s + 12.0;
        self.parts = self.lay_out(b, title_w, s);
        let parts = self.parts.clone();

        // On its way between its thumbnail (0) and its place (1).
        let tile = self.tile.filter(|_| self.opened() < 1.0);
        let f = if tile.is_some() { self.opened() } else { 1.0 };
        let faded = |c: oxide_render::Color, by: f32| c.with_alpha(c.a * by);

        cx.scene
            .quad(Quad::fill(b, faded(theme::GALLERY_SCRIM.get(), f)));
        // The strip of pictures: the one shown and, while it moves, those
        // it passes. The ones either side are drawn at rest too, past the
        // window's edges: their pixels are on the GPU before they move.
        let shift = self.slide.value;
        for k in 0..self.items.len() {
            let x = shift + (k as f32 - self.at as f32) * b.w;
            let passing = x.abs() < b.w;
            if passing || k.abs_diff(self.at) == 1 {
                let r = self.media_in(self.stage_in(b, parts.strip.y, k), k, s);
                let x = ((r.x + x) * s).round() / s;
                let r = Rect::new(x, r.y, r.w, r.h);
                match tile {
                    None => self.draw_item(cx, k, r, passing),
                    // Its neighbours aren't in the chat's picture.
                    Some(t) if k == self.at => self.draw_lifted(cx, t, r, b, f),
                    Some(_) => {}
                }
            }
        }
        cx.scene.push_layer();
        let m = Rect::new(
            ((parts.media.x + shift) * s).round() / s,
            parts.media.y,
            parts.media.w,
            parts.media.h,
        );
        if f < 1.0 {
            cx.scene.push_group(b, f, (0.0, 0.0));
        }
        // A video's play mark over it while it's paused.
        if self.player.is_some() && !self.playing && !self.scrubbing && tile.is_none() {
            let d = 56.0f32.min(m.w - 8.0).min(m.h - 8.0).max(0.0);
            let c = Rect::new(
                ((m.x + (m.w - d) / 2.0) * s).round() / s,
                ((m.y + (m.h - d) / 2.0) * s).round() / s,
                d,
                d,
            );
            cx.scene
                .quad(Quad::fill(c, theme::MEDIA_BADGE.get()).rounded(d / 2.0));
            let i = (d * 0.45).round();
            cx.text.paint_icon(
                cx.scene,
                oxide_ui::icons::run_run(),
                (c.x + (d - i) / 2.0 + 2.0, c.y + (d - i) / 2.0),
                i,
                1.0,
            );
        }

        // The top bar.
        let t = parts.title;
        pill(cx, t);
        let ty = ((t.y + (t.h - title.height / s) / 2.0) * s).round() / s;
        cx.scene
            .push_clip(Rect::new(t.x + 16.0, t.y, (t.w - 32.0).max(0.0), t.h));
        cx.text.paint_line(cx.scene, &title, (t.x + 16.0, ty));
        cx.text
            .paint_line(cx.scene, &pos, (t.x + 16.0 + title.width / s + 12.0, ty));
        cx.scene.pop_clip();
        pill(cx, parts.actions);
        if let Some(v) = parts.video {
            pill(cx, v);
        }
        for &(c, r) in &parts.controls {
            if c == Control::Scrubber {
                continue;
            }
            if matches!(c, Control::Previous | Control::Next) {
                pill(cx, r);
            }
            let enabled = self.enabled(c);
            if enabled && self.hovered == Some(c) {
                let fill = if matches!(c, Control::Previous | Control::Next) {
                    r
                } else {
                    Rect::new(r.x + 2.0, r.y + 2.0, r.w - 4.0, r.h - 4.0)
                };
                cx.scene.quad(
                    Quad::fill(fill, theme::ICON_HOVER.get()).rounded(fill.h.min(fill.w) / 2.0),
                );
            }
            let at = (
                ((r.x + (r.w - ICON) / 2.0) * s).round() / s,
                ((r.y + (r.h - ICON) / 2.0) * s).round() / s,
            );
            cx.text.paint_icon(
                cx.scene,
                c.icon(self.playing),
                at,
                ICON,
                if enabled { 1.0 } else { 0.35 },
            );
        }
        // The video's clocks and scrubber.
        if let (Some(v), Some(p)) = (parts.video, &self.player) {
            let (now, d) = (p.position(), p.duration());
            let left = self.shaped(cx, "time", &clock(now), theme::UI_TEXT_SECONDARY.get());
            let right = self.shaped(
                cx,
                "left",
                &format!("-{}", clock((d - now).max(0.0))),
                theme::UI_TEXT_SECONDARY.get(),
            );
            let ty = ((v.y + (v.h - left.height / s) / 2.0) * s).round() / s;
            let tr = parts.track;
            cx.text.paint_line(
                cx.scene,
                &left,
                (((tr.x - 8.0 - left.width / s) * s).round() / s, ty),
            );
            cx.text.paint_line(
                cx.scene,
                &right,
                (((tr.x + tr.w + 8.0) * s).round() / s, ty),
            );
            let y = tr.y + (tr.h - TRACK) / 2.0;
            let f = if d > 0.0 {
                (now / d).clamp(0.0, 1.0) as f32
            } else {
                0.0
            };
            cx.scene.quad(
                Quad::fill(Rect::new(tr.x, y, tr.w, TRACK), theme::CHECKBOX.get())
                    .rounded(TRACK / 2.0),
            );
            let mid = ((tr.x + tr.w * f) * s).round() / s;
            cx.scene.quad(
                Quad::fill(
                    Rect::new(tr.x, y, (mid - tr.x).max(0.0), TRACK),
                    theme::CHECKED.get(),
                )
                .rounded(TRACK / 2.0),
            );
            cx.scene.quad(
                Quad::fill(
                    Rect::new(mid - KNOB / 2.0, tr.y + (tr.h - KNOB) / 2.0, KNOB, KNOB),
                    theme::TEXT_ON_ACCENT.get(),
                )
                .rounded(KNOB / 2.0)
                .border(1.0, theme::CHECKBOX_BORDER.get()),
            );
        } else if let Some(v) = parts.video {
            // No player here: why, in its bar.
            let why = self.shaped(
                cx,
                "noplayer",
                "Open it in its app to play it.",
                theme::UI_TEXT_SECONDARY.get(),
            );
            let ty = ((v.y + (v.h - why.height / s) / 2.0) * s).round() / s;
            let x = parts.track.x;
            cx.text.paint_line(cx.scene, &why, (x, ty));
        }
        if f < 1.0 {
            cx.scene.pop_group();
        }
    }

    /// The pictures sliding, and the video's frames and clock while it
    /// plays (or a frame is due).
    fn update(&mut self, cx: &mut EventCx, dt: f32) -> bool {
        if !self.step_open(cx, dt) {
            return false;
        }
        let sliding = !self.slide.is_settled() || self.open.value != self.open.target;
        if sliding || self.slide.value != 0.0 {
            self.slide.step(dt);
            cx.set_needs_display_in(self.parts.strip);
        }
        if !sliding {
            self.left = None;
        }
        if self.closing {
            return true;
        }
        let Some(p) = &self.player else {
            return sliding;
        };
        if let Some(f) = p.frame(media::FULL_PX) {
            let size = (f.width as f32, f.height as f32);
            self.frames.set_frame(f);
            if self.frame_size != Some(size) {
                // Its shape may differ from the poster's.
                self.frame_size = Some(size);
                cx.set_needs_display_in(self.parts.stage);
            } else {
                cx.set_needs_display_in(self.parts.media);
            }
            if !self.scrubbing {
                self.wait_frames = None;
            }
        }
        let playing = p.is_playing();
        let (now, d) = (p.position(), p.duration());
        let clock = (now as i64, d as i64);
        let mut bar = clock != self.clock;
        self.clock = clock;
        if playing != self.playing && !self.scrubbing {
            // It ended (or something paused it): the play mark again.
            self.playing = playing;
            bar = true;
            cx.set_needs_display_in(self.parts.media);
            cx.accessibility_changed();
        }
        if self.playing && d > 0.0 {
            // The knob moves smoothly while it plays.
            bar = true;
        }
        if bar {
            self.repaint_video_bar(cx);
        }
        if p.failed().is_some() {
            self.player = None;
            cx.set_needs_display();
            return sliding;
        }
        let waiting = self.wait_frames.is_some_and(|t| Instant::now() < t);
        sliding || self.playing || self.scrubbing || waiting
    }

    fn perform(&mut self, cx: &mut EventCx, action: &Action) -> bool {
        if *action == actions::CANCEL {
            self.close(cx);
        } else if *action == actions::MOVE_LEFT {
            self.go(cx, self.at.wrapping_sub(1));
        } else if *action == actions::MOVE_RIGHT {
            self.go(cx, self.at + 1);
        } else if *action == actions::INSERT_NEWLINE {
            self.toggle(cx);
        }
        // Over everything: nothing behind it acts while it's up.
        true
    }

    fn validate(&self, action: &Action) -> bool {
        *action == actions::CANCEL
            || (*action == actions::MOVE_LEFT && self.at > 0)
            || (*action == actions::MOVE_RIGHT && self.at + 1 < self.items.len())
            || (*action == actions::INSERT_NEWLINE && self.player.is_some())
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        use winit::keyboard::{Key, NamedKey};
        match event {
            Event::MouseMoved { pos } | Event::MouseDragged { pos } => {
                if self.scrubbing {
                    self.seek_to(cx, pos.0, false);
                    return true;
                }
                let at = self.control_at(*pos).filter(|c| self.enabled(*c));
                if at != self.hovered {
                    for c in [self.hovered, at].into_iter().flatten() {
                        if let Some((_, r)) = self.parts.controls.iter().find(|(k, _)| *k == c) {
                            cx.set_needs_display_in(*r);
                        }
                    }
                    self.hovered = at;
                }
                if let Some(w) = cx.window() {
                    w.set_cursor(if at.is_some() {
                        winit::window::CursorIcon::Pointer
                    } else {
                        winit::window::CursorIcon::Default
                    });
                }
                true
            }
            // The window's title bar: left to the host, which drags the
            // window by it (a double-click zooms it).
            Event::MouseDown { pos, .. } if contains(&self.parts.title_bar, *pos) => false,
            Event::MouseDown { pos, .. } => {
                match self.control_at(*pos) {
                    Some(Control::Scrubber) if self.player.is_some() => {
                        self.scrubbing = true;
                        if let Some(p) = &self.player {
                            p.pause();
                        }
                        self.seek_to(cx, pos.0, false);
                    }
                    Some(c) => self.press(cx, c),
                    // On the picture: a video plays or pauses.
                    None if contains(&self.parts.media, *pos) => self.toggle(cx),
                    // Outside it: closed.
                    None if !contains(&self.parts.title, *pos)
                        && !contains(&self.parts.actions, *pos)
                        && !self.parts.video.is_some_and(|v| contains(&v, *pos)) =>
                    {
                        self.close(cx)
                    }
                    None => {}
                }
                true
            }
            Event::MouseUp { pos, .. } => {
                if std::mem::take(&mut self.scrubbing) {
                    self.seek_to(cx, pos.0, true);
                    if self.playing
                        && let Some(p) = &self.player
                    {
                        p.play();
                    }
                }
                true
            }
            Event::MouseExited => {
                if let Some(c) = self.hovered.take()
                    && let Some((_, r)) = self.parts.controls.iter().find(|(k, _)| *k == c)
                {
                    cx.set_needs_display_in(*r);
                }
                false
            }
            // Space plays and pauses, as a button's press.
            Event::KeyDown(k) if matches!(k.logical_key, Key::Named(NamedKey::Space)) => {
                self.toggle(cx);
                true
            }
            Event::MouseEntered => false,
            // Nothing behind it gets the rest.
            _ => true,
        }
    }

    fn tooltip(&self, pos: (f32, f32)) -> Option<String> {
        self.control_at(pos)
            .filter(|c| *c != Control::Scrubber)
            .map(|c| c.name(self.playing).to_string())
    }

    fn theme_changed(&mut self) {
        // Shaped in the theme's colours.
        self.text.clear();
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        use accesskit::{Action as A, Node, Role};
        if self.closing {
            cx.node.set_hidden();
            return;
        }
        cx.node.set_role(Role::Dialog);
        cx.node.set_modal();
        cx.node
            .set_label(format!("{}, {}", self.name(), self.position()));
        let mut media = Node::new(if self.video() {
            Role::Video
        } else {
            Role::Image
        });
        media.set_label(self.name());
        media.set_bounds(cx.rect(self.parts.media));
        cx.add_virtual_child(1, media);
        for &(c, r) in &self.parts.controls {
            let mut n = Node::new(if c == Control::Scrubber {
                Role::Slider
            } else {
                Role::Button
            });
            n.set_label(c.name(self.playing));
            n.set_bounds(cx.rect(r));
            if c == Control::Scrubber {
                if let Some(p) = &self.player {
                    n.set_numeric_value(p.position());
                    n.set_min_numeric_value(0.0);
                    n.set_max_numeric_value(p.duration());
                    n.set_value(clock(p.position()));
                }
            } else if self.enabled(c) {
                n.add_action(A::Click);
            } else {
                n.set_disabled();
            }
            cx.add_virtual_child(c.local(), n);
        }
    }

    fn accessibility_action(
        &mut self,
        cx: &mut EventCx,
        action: accesskit::Action,
        virtual_child: Option<u32>,
    ) -> bool {
        let Some(c) = virtual_child.and_then(|l| Control::ALL.into_iter().find(|c| c.local() == l))
        else {
            return false;
        };
        if action == accesskit::Action::Click && c != Control::Scrubber {
            self.press(cx, c);
            return true;
        }
        false
    }

    oxide_ui::impl_as_any!();
}

/// The tile a file that can't be shown is drawn as.
fn pill_tile(cx: &mut DrawCx, r: Rect) {
    cx.scene.quad(
        Quad::fill(r, theme::POPUP.get())
            .rounded(8.0)
            .border(1.0, theme::POPUP_BORDER.get()),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    #[test]
    fn clocks_read_as_the_phone_s() {
        assert_eq!(clock(0.0), "0:00");
        assert_eq!(clock(7.9), "0:07");
        assert_eq!(clock(754.0), "12:34");
        assert_eq!(clock(3723.0), "1:02:03");
        assert_eq!(clock(f64::NAN), "0:00");
    }

    /// A picture fits the stage keeping its shape, never past its own
    /// size; a video fills what it can.
    #[test]
    fn pictures_fit_and_keep_their_shape() {
        let stage = Rect::new(0.0, 0.0, 800.0, 600.0);
        // Large: fitted, centred.
        assert_eq!(
            fit((4000.0, 1000.0), stage, 1.0, false),
            Rect::new(0.0, 200.0, 800.0, 200.0)
        );
        // Small: its own size (at 2×, half its px).
        assert_eq!(
            fit((200.0, 100.0), stage, 2.0, false),
            Rect::new(350.0, 275.0, 100.0, 50.0)
        );
        // A video's poster is small: it's fitted all the same.
        assert_eq!(
            fit((400.0, 300.0), stage, 1.0, true),
            Rect::new(0.0, 0.0, 800.0, 600.0)
        );
    }

    fn open(
        items: Vec<PathBuf>,
        at: usize,
    ) -> (WidgetTree, WidgetId, WidgetId, Rc<RefCell<Vec<Act>>>) {
        let mut tree = WidgetTree::new();
        let root = tree.add(oxide_ui::kit::widgets::TextField::new("composer"));
        tree.set_root(root);
        tree.set_focus(Some(root));
        let acts: Rc<RefCell<Vec<Act>>> = Rc::default();
        let a = acts.clone();
        let g = Gallery::show(&mut tree, items, at, Some(root), move |act| {
            a.borrow_mut().push(act)
        });
        let mut text = oxide_render::TextSystem::new();
        tree.layout((1000.0, 700.0), 1.0, &mut text);
        let mut scene = oxide_render::Scene::new(1.0);
        tree.paint(&mut scene, &mut text);
        (tree, root, g, acts)
    }

    /// Frames until nothing moves.
    fn run(tree: &mut WidgetTree) {
        for _ in 0..240 {
            if !tree.update(1.0 / 120.0) {
                return;
            }
        }
        panic!("still moving after two seconds");
    }

    /// A gallery opens out of the thumbnail clicked, whose place is empty
    /// meanwhile, and closes back into that of the picture then shown,
    /// where it is by then.
    #[test]
    fn it_opens_out_of_its_thumbnail_and_back() {
        let dir = std::env::temp_dir().join(format!("oxide-gallery-lift-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let items: Vec<PathBuf> = ["a.png", "b.png"].iter().map(|n| dir.join(n)).collect();
        for p in &items {
            image::RgbaImage::from_pixel(400, 200, image::Rgba([200, 40, 40, 255]))
                .save(p)
                .unwrap();
        }
        let mut tree = WidgetTree::new();
        let root = tree.add(oxide_ui::kit::widgets::Panel::new(Default::default()));
        tree.set_root(root);
        let strip = media::MediaStrip::add(&mut tree, root, items.clone(), |_| {});
        let start = Instant::now();
        while items.iter().any(|p| media::thumbnail_of(p).is_none()) {
            media::arrived(&mut tree, None);
            assert!(start.elapsed().as_secs() < 10, "no thumbnails");
            std::thread::sleep(Duration::from_millis(5));
        }
        let mut text = oxide_render::TextSystem::new();
        let mut frame = |tree: &mut WidgetTree| {
            tree.layout((1000.0, 700.0), 1.0, &mut text);
            tree.paint(&mut oxide_render::Scene::new(1.0), &mut text);
        };
        frame(&mut tree);
        let tiles = tree
            .get_mut_quiet::<media::MediaStrip>(strip)
            .unwrap()
            .tiles_for_test(1000.0);
        let lifted = |tree: &mut WidgetTree| {
            tree.get_mut_quiet::<media::MediaStrip>(strip)
                .unwrap()
                .lifted_for_test()
        };
        let g = Gallery::show(&mut tree, items.clone(), 0, None, |_| {});
        frame(&mut tree);
        assert!(tree.update(1.0 / 120.0));
        assert_eq!(lifted(&mut tree), Some(0));
        let from = tree.get_mut_quiet::<Gallery>(g).unwrap().tile.unwrap().rect;
        assert_eq!((from.w, from.h), (tiles[0].w, tiles[0].h));
        frame(&mut tree);
        run(&mut tree);
        assert_eq!(lifted(&mut tree), None, "back in the chat, under the scrim");
        assert_eq!(tree.get_mut_quiet::<Gallery>(g).unwrap().opened(), 1.0);
        // On to the other, and closed: into that one's tile.
        tree.perform_action(&actions::MOVE_RIGHT);
        run(&mut tree);
        tree.perform_action(&actions::CANCEL);
        assert_eq!(lifted(&mut tree), Some(1));
        let to = tree.get_mut_quiet::<Gallery>(g).unwrap().tile.unwrap().rect;
        assert_ne!((to.x, to.y), (from.x, from.y));
        frame(&mut tree);
        // Another opened on the way: the first goes at once, nothing left
        // out of the chat.
        let g2 = Gallery::show(&mut tree, items.clone(), 0, None, |_| {});
        assert!(!tree.is_overlay(g));
        assert_eq!(lifted(&mut tree), None);
        frame(&mut tree);
        run(&mut tree);
        // Its thumbnail out of sight: it fades, taking nothing out.
        tree.set_hidden(strip, true);
        tree.perform_action(&actions::CANCEL);
        assert!(tree.get_mut_quiet::<Gallery>(g2).unwrap().tile.is_none());
        assert_eq!(lifted(&mut tree), None);
        run(&mut tree);
        assert!(!tree.is_overlay(g2));
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn at(tree: &mut WidgetTree, g: WidgetId) -> usize {
        tree.get_mut_quiet::<Gallery>(g).unwrap().at
    }

    /// ← and → step through every picture and video and stop at the ends;
    /// Esc closes it, the focus going back.
    #[test]
    fn arrows_step_and_escape_closes() {
        let items: Vec<PathBuf> = ["/x/a.png", "/x/b.mov", "/x/c.jpg"]
            .iter()
            .map(PathBuf::from)
            .collect();
        let (mut tree, root, g, _) = open(items, 1);
        assert_eq!(tree.focused(), Some(g));
        assert_eq!(
            tree.get_mut_quiet::<Gallery>(g).unwrap().position(),
            "2 of 3"
        );
        tree.perform_action(&actions::MOVE_RIGHT);
        assert_eq!(at(&mut tree, g), 2);
        // At the end: it stays.
        tree.perform_action(&actions::MOVE_RIGHT);
        assert_eq!(at(&mut tree, g), 2);
        tree.perform_action(&actions::MOVE_LEFT);
        tree.perform_action(&actions::MOVE_LEFT);
        tree.perform_action(&actions::MOVE_LEFT);
        assert_eq!(at(&mut tree, g), 0);
        // Anything else is kept from what's behind.
        assert!(tree.perform_action(&actions::SELECT_ALL).is_some());
        tree.perform_action(&actions::CANCEL);
        // The focus goes back at once, and the mouse through it, while it
        // fades.
        assert_eq!(tree.focused(), Some(root));
        assert_ne!(tree.hit_test((500.0, 350.0)), Some(g));
        run(&mut tree);
        assert!(!tree.is_overlay(g));
    }

    /// Turning slides the pictures: the next one comes from the right to
    /// its place without overshooting, and turning back on the way carries
    /// on from where they are.
    #[test]
    fn turning_slides_the_pictures() {
        let items: Vec<PathBuf> = ["/x/a.png", "/x/b.png", "/x/c.png"]
            .iter()
            .map(PathBuf::from)
            .collect();
        let (mut tree, _, g, _) = open(items, 0);
        let slide = |tree: &mut WidgetTree| tree.get_mut_quiet::<Gallery>(g).unwrap().slide.value;
        assert_eq!(slide(&mut tree), 0.0);
        tree.perform_action(&actions::MOVE_RIGHT);
        assert_eq!(at(&mut tree, g), 1);
        assert_eq!(slide(&mut tree), 1000.0, "a window's width away");
        let mut last = 1000.0;
        for _ in 0..8 {
            assert!(tree.update(1.0 / 120.0));
            let now = slide(&mut tree);
            assert!(now < last && now > 0.0, "{now} after {last}");
            last = now;
        }
        // Back before it's there: nothing jumps.
        tree.perform_action(&actions::MOVE_LEFT);
        assert_eq!(at(&mut tree, g), 0);
        assert_eq!(slide(&mut tree), last - 1000.0);
        // It settles in its place, and then nothing runs.
        let mut frames = 0;
        while tree.update(1.0 / 120.0) {
            frames += 1;
            assert!(frames < 120, "settles within a second");
        }
        assert_eq!(slide(&mut tree), 0.0);
        // At an end there's nowhere to go: it stays put.
        tree.perform_action(&actions::MOVE_LEFT);
        assert_eq!(slide(&mut tree), 0.0);
    }

    /// Its buttons: previous and next, open in the editor (a picture the
    /// viewer reads) or the system's app, show in the file manager, and a
    /// click outside the picture closes it.
    #[test]
    fn buttons_and_a_click_outside() {
        let items: Vec<PathBuf> = ["/x/a.png", "/x/b.mov"].iter().map(PathBuf::from).collect();
        let (mut tree, _, g, acts) = open(items.clone(), 0);
        let parts = tree.get_mut_quiet::<Gallery>(g).unwrap().parts.clone();
        let rect = |c: Control| {
            parts
                .controls
                .iter()
                .find(|(k, _)| *k == c)
                .map(|(_, r)| *r)
                .unwrap_or_else(|| panic!("no {c:?}"))
        };
        let click = |tree: &mut WidgetTree, r: Rect| {
            let pos = (r.x + r.w / 2.0, r.y + r.h / 2.0);
            tree.mouse_down(pos, winit::event::MouseButton::Left, 1);
            tree.mouse_up(pos, winit::event::MouseButton::Left);
        };
        // Within the window, apart, the picture between the side buttons.
        let (prev, next) = (rect(Control::Previous), rect(Control::Next));
        assert!(prev.x + prev.w < parts.stage.x && parts.stage.x + parts.stage.w < next.x);
        click(&mut tree, next);
        assert_eq!(at(&mut tree, g), 1);
        // A video: no tab for it, a bar to play it.
        let mut text = oxide_render::TextSystem::new();
        let mut scene = oxide_render::Scene::new(1.0);
        tree.paint(&mut scene, &mut text);
        let parts = tree.get_mut_quiet::<Gallery>(g).unwrap().parts.clone();
        assert!(parts.video.is_some());
        assert!(
            !parts
                .controls
                .iter()
                .any(|(c, _)| *c == Control::OpenInEditor)
        );
        let elsewhere = parts
            .controls
            .iter()
            .find(|(c, _)| *c == Control::OpenExternally)
            .unwrap()
            .1;
        click(&mut tree, elsewhere);
        assert_eq!(*acts.borrow(), [Act::OpenExternally(items[1].clone())]);
        assert!(!tree.is_overlay(g), "it closes as the file opens");

        // A click outside the picture closes it.
        let (mut tree, _, g, acts) = open(items.clone(), 0);
        let parts = tree.get_mut_quiet::<Gallery>(g).unwrap().parts.clone();
        assert!(
            parts
                .controls
                .iter()
                .any(|(c, _)| *c == Control::OpenInEditor)
        );
        click(
            &mut tree,
            Rect::new(parts.stage.x + 1.0, parts.stage.y + 1.0, 1.0, 1.0),
        );
        run(&mut tree);
        assert!(!tree.is_overlay(g));
        assert!(acts.borrow().is_empty());
    }

    /// Nothing of it is in the window's title bar, where the system draws
    /// the window's buttons, and a press there is left to the window (to
    /// drag it) rather than closing the gallery.
    #[test]
    fn the_title_bar_is_kept_clear() {
        let (mut tree, _, g, _) = open(vec!["/x/a.png".into(), "/x/b.mov".into()], 0);
        let parts = tree.get_mut_quiet::<Gallery>(g).unwrap().parts.clone();
        let header = theme::metrics().header;
        assert_eq!(parts.title_bar.h, header);
        let drawn = parts.controls.iter().map(|(_, r)| *r);
        for r in drawn.chain([parts.title, parts.actions, parts.stage]) {
            assert!(r.y >= header, "{r:?} is in the title bar");
        }
        for x in [20.0, 500.0, 980.0] {
            let pos = (x, header / 2.0);
            assert!(!tree.mouse_down(pos, winit::event::MouseButton::Left, 1));
            tree.mouse_up(pos, winit::event::MouseButton::Left);
            assert!(tree.is_overlay(g), "still open");
        }
    }
}
