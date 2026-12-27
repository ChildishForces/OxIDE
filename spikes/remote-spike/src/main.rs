//! ADR 0023's frame-streaming spike (A2): a thin window showing a
//! headless OxIDE's frames (`OXIDE_SERVE=addr oxide … --snapshot x.png`)
//! and sending its input back. Headless too (`--snapshot`, for a locked
//! screen): the host's snapshot loop paints what arrives.
//!
//! ```sh
//! remote-spike 127.0.0.1:7878
//! REMOTE_SCRIPT="wait:3000;dclick:150,170;wait:1500;type:hello world;wait:500;scroll:700,400,20,40" remote-spike 127.0.0.1:7878
//! ```
//!
//! `REMOTE_SCRIPT` drives it (logical px): `click:x,y`, `dclick:x,y`,
//! `type:text` (a character every 80 ms, as keys), `key:cmd+z`,
//! `scroll:x,y,dy,count` (a trackpad's precise scroll, a step a frame),
//! `action:id` (a menu action), `wait:ms`; then it prints its numbers and
//! quits. At exit it prints input-to-paint latency (from sending an input
//! to painting the first frame that includes it, before the GPU's
//! present) and what came over the wire.

use std::collections::{HashMap, VecDeque};
use std::io::Write;
use std::net::TcpStream;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use oxide_render::remote::Reader;
use oxide_ui::host::{Cx, HostOptions, PaintCx, View};
use oxide_ui::remote::{FrameHead, Input, read_message};
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::keyboard::ModifiersState;

/// Frames as they arrive, with when.
type Frames = Arc<Mutex<VecDeque<(Instant, Vec<u8>)>>>;

struct Remote {
    out: TcpStream,
    addr: String,
    frames: Frames,
    started: bool,
    seq: u64,
    /// When each input went, until a frame includes it.
    sent: HashMap<u64, Instant>,
    /// Which inputs were keys (typing's latency, apart from the rest).
    keys: std::collections::HashSet<u64>,
    key_ms: Vec<f32>,
    other_ms: Vec<f32>,
    /// Which inputs were scrolls.
    scrolls: std::collections::HashSet<u64>,
    scroll_ms: Vec<f32>,
    /// Frame sizes by what they answered: keys, scrolls, other input,
    /// nothing (the server's own: animations, a language server's
    /// results, a caret's blink).
    sizes: [Vec<f32>; 4],
    /// The same, compressed with LZ4 (what a compressed wire would carry),
    /// and the time compressing took.
    lz4: [Vec<f32>; 4],
    lz4_ms: Vec<f32>,
    modifiers: ModifiersState,
    cursor: (f32, f32),
    size: (f32, f32),
    /// Frames and bytes received; frames painted.
    received: usize,
    bytes: usize,
    painted: usize,
    server_paint_ms: Vec<f32>,
    script: VecDeque<String>,
    next_step: Instant,
    /// A scroll step left to send each frame: x, y, dy, count.
    scrolling: Option<(f32, f32, f32, u32)>,
    typing: VecDeque<char>,
    done: bool,
    /// A whole frame asked for and not yet come.
    asked_full: bool,
    /// Headless: the last whole frame, drawn again by each paint once
    /// nothing newer is waiting (the host's picture is its last paint).
    last_full: Option<Vec<u8>>,
}

impl Remote {
    fn send(&mut self, input: Input) -> u64 {
        self.seq += 1;
        let mut buf = Vec::new();
        input.encode(self.seq, &mut buf);
        if self.out.write_all(&buf).is_err() {
            eprintln!("remote: the server went away");
            std::process::exit(1);
        }
        self.sent.insert(self.seq, Instant::now());
        self.seq
    }

    fn send_key(&mut self, keystroke: &str, text: &str) {
        let s = self.send(Input::Key {
            keystroke: keystroke.into(),
            text: text.into(),
        });
        self.keys.insert(s);
    }

    fn click(&mut self, x: f32, y: f32, times: usize) {
        for _ in 0..times {
            for pressed in [true, false] {
                self.send(Input::Button {
                    pressed,
                    button: 0,
                    x,
                    y,
                });
            }
        }
    }

    /// The script's steps that are due.
    fn run_script(&mut self, cx: &mut Cx) {
        if let Some((x, y, dy, n)) = self.scrolling {
            let s = self.send(Input::Scroll {
                x,
                y,
                dx: 0.0,
                dy: -dy,
                precise: true,
            });
            self.scrolls.insert(s);
            self.scrolling = (n > 1).then_some((x, y, dy, n - 1));
            cx.request_redraw();
            return;
        }
        if Instant::now() < self.next_step {
            return;
        }
        if let Some(c) = self.typing.pop_front() {
            let s = c.to_string();
            let ks = if c == ' ' {
                "space".to_string()
            } else {
                s.clone()
            };
            self.send_key(&ks, &s);
            self.next_step = Instant::now() + Duration::from_millis(80);
            return;
        }
        let Some(step) = self.script.pop_front() else {
            if !self.done && std::env::var_os("REMOTE_SCRIPT").is_some() {
                self.done = true;
                // A whole frame for the picture, the last frames in, then out.
                self.send(Input::Full);
                self.next_step = Instant::now() + Duration::from_millis(1000);
            } else if self.done && (self.sent.is_empty() || Instant::now() >= self.next_step) {
                self.report();
                std::process::exit(0);
            }
            return;
        };
        let nums =
            |s: &str| -> Vec<f32> { s.split(',').filter_map(|v| v.trim().parse().ok()).collect() };
        match step.split_once(':') {
            Some(("wait", ms)) => {
                self.next_step = Instant::now() + Duration::from_millis(ms.parse().unwrap_or(0));
            }
            Some(("click", xy)) => {
                if let [x, y] = nums(xy)[..] {
                    self.click(x, y, 1);
                }
            }
            Some(("dclick", xy)) => {
                if let [x, y] = nums(xy)[..] {
                    self.click(x, y, 2);
                }
            }
            Some(("type", t)) => self.typing.extend(t.chars()),
            Some(("key", k)) => self.send_key(k, ""),
            Some(("action", a)) => {
                self.send(Input::Menu {
                    action: a.into(),
                    by_key: false,
                });
            }
            Some(("scroll", v)) => {
                if let [x, y, dy, n] = nums(v)[..] {
                    self.scrolling = Some((x, y, dy, n as u32));
                }
            }
            _ => eprintln!("REMOTE_SCRIPT: can't do {step:?}"),
        }
        cx.request_redraw();
    }

    fn report(&self) {
        let stats = |name: &str, v: &[f32]| {
            if v.is_empty() {
                return;
            }
            let mut s = v.to_vec();
            s.sort_by(f32::total_cmp);
            let at = |p: f32| s[((s.len() - 1) as f32 * p).round() as usize];
            eprintln!(
                "{name}: {} · median {:.1} · p95 {:.1} · worst {:.1}",
                s.len(),
                at(0.5),
                at(0.95),
                at(1.0)
            );
        };
        eprintln!("remote: {}", self.addr);
        stats("keys, input to frame arrival", &self.key_ms);
        stats("scrolls, input to frame arrival", &self.scroll_ms);
        stats("other input to frame arrival", &self.other_ms);
        for (name, v) in ["keys", "scrolls", "other input", "the server's own"]
            .iter()
            .zip(&self.sizes)
        {
            stats(&format!("frames answering {name}, KB"), v);
        }
        for (name, v) in ["keys", "scrolls", "other input", "the server's own"]
            .iter()
            .zip(&self.lz4)
        {
            stats(&format!("the same, LZ4, KB: {name}"), v);
        }
        stats("LZ4 compressing a frame, ms", &self.lz4_ms);
        stats("server paint", &self.server_paint_ms);
        eprintln!(
            "frames: {} received ({:.1} MB, {:.1} KB a frame), {} painted",
            self.received,
            self.bytes as f64 / 1e6,
            self.bytes as f64 / self.received.max(1) as f64 / 1e3,
            self.painted
        );
    }
}

impl View for Remote {
    fn retained_backbuffer(&self) -> bool {
        true
    }

    fn update(&mut self, cx: &mut Cx, _dt: f32) -> bool {
        if !self.started {
            self.started = true;
            self.size = cx.size;
            self.send(Input::Resize {
                w: cx.size.0,
                h: cx.size.1,
                scale: cx.scale,
            });
            let (frames, waker) = (self.frames.clone(), cx.waker());
            let mut from = self.out.try_clone().expect("socket");
            std::thread::spawn(move || {
                while let Ok(Some(body)) = read_message(&mut from) {
                    frames.lock().unwrap().push_back((Instant::now(), body));
                    waker.wake();
                }
                eprintln!("remote: the server closed the connection");
                std::process::exit(0);
            });
        }
        // A script running: frames keep coming (a bench, not idle).
        let scripted = !self.script.is_empty()
            || !self.typing.is_empty()
            || self.scrolling.is_some()
            || self.done;
        if scripted {
            self.run_script(cx);
        }
        scripted
    }

    fn paint(&mut self, pcx: &mut PaintCx, _ui: &Cx) {
        let body = self.frames.lock().unwrap().pop_front();
        // Headless, the host draws everything every time (`full` is always
        // set): trust the server's frames rather than ask again each paint.
        let lost = pcx.full && (!oxide_ui::host::headless() || self.received == 0);
        let headless = oxide_ui::host::headless();
        let body = match body {
            None if headless && self.last_full.is_some() => {
                // The last whole frame again (its glyphs are uploaded).
                let full = self.last_full.clone().unwrap();
                let mut r = Reader::new(&full);
                if FrameHead::decode(&mut r).is_ok()
                    && oxide_render::remote::skip_uploads(&mut r).is_ok()
                {
                    let _ = pcx.scene.decode(&mut r);
                }
                pcx.damage = None;
                return;
            }
            b => b,
        };
        let Some((arrived_at, body)) = body else {
            // Nothing new: nothing to draw (a lost picture asks for all).
            if lost && !self.asked_full {
                self.asked_full = true;
                self.send(Input::Full);
            }
            pcx.damage = Some(Vec::new());
            return;
        };
        self.received += 1;
        self.bytes += body.len() + 4;
        let mut r = Reader::new(&body);
        let decoded = FrameHead::decode(&mut r).and_then(|head| {
            pcx.text.decode_uploads(&mut r)?;
            pcx.scene.decode(&mut r)?;
            Ok(head)
        });
        let head = match decoded {
            Ok(h) => h,
            Err(e) => {
                eprintln!("remote: bad frame: {e}");
                pcx.damage = Some(Vec::new());
                return;
            }
        };
        self.painted += 1;
        self.server_paint_ms.push(head.paint_ms);
        // Our picture is gone (first frame, a resize) but this frame
        // only covers part: draw it, and ask for all of it.
        if head.full {
            self.asked_full = false;
            if headless {
                self.last_full = Some(body.clone());
            }
        } else if lost && !self.asked_full {
            self.asked_full = true;
            self.send(Input::Full);
        }
        pcx.damage = (!head.full).then_some(head.damage);
        pcx.blits = head
            .blits
            .iter()
            .map(|&(rect, dx, dy)| oxide_ui::kit::Blit { rect, dx, dy })
            .collect();
        // Input to the frame's arrival (the client's own draw and present
        // come after, a frame at most).
        let now = arrived_at;
        let arrived: Vec<u64> = self
            .sent
            .keys()
            .copied()
            .filter(|&s| s <= head.seq)
            .collect();
        let mut kind = 3;
        for s in arrived {
            if let Some(t) = self.sent.remove(&s) {
                let ms = (now - t).as_secs_f32() * 1000.0;
                if self.keys.remove(&s) {
                    self.key_ms.push(ms);
                    kind = 0;
                } else if self.scrolls.remove(&s) {
                    self.scroll_ms.push(ms);
                    kind = kind.min(1);
                } else {
                    self.other_ms.push(ms);
                    kind = kind.min(2);
                }
            }
        }
        self.sizes[kind].push((body.len() + 4) as f32 / 1000.0);
        let t = Instant::now();
        let packed = lz4_flex::compress_prepend_size(&body);
        self.lz4_ms.push(t.elapsed().as_secs_f32() * 1000.0);
        self.lz4[kind].push(packed.len() as f32 / 1000.0);
        // More waiting: straight back for them.
        if !self.frames.lock().unwrap().is_empty() {
            pcx.redraw_at(Instant::now());
        }
    }

    fn event(&mut self, cx: &mut Cx, event: &WindowEvent) {
        match event {
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => {
                if cx.size != self.size && self.started {
                    self.size = cx.size;
                    self.send(Input::Resize {
                        w: cx.size.0,
                        h: cx.size.1,
                        scale: cx.scale,
                    });
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor = (position.x as f32 / cx.scale, position.y as f32 / cx.scale);
                self.send(Input::Move {
                    x: self.cursor.0,
                    y: self.cursor.1,
                });
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let button = match button {
                    MouseButton::Right => 1,
                    MouseButton::Middle => 2,
                    _ => 0,
                };
                self.send(Input::Button {
                    pressed: *state == ElementState::Pressed,
                    button,
                    x: self.cursor.0,
                    y: self.cursor.1,
                });
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let (dx, dy, precise) = match delta {
                    MouseScrollDelta::PixelDelta(p) => {
                        (p.x as f32 / cx.scale, p.y as f32 / cx.scale, true)
                    }
                    MouseScrollDelta::LineDelta(x, y) => (*x, *y, false),
                };
                self.send(Input::Scroll {
                    x: self.cursor.0,
                    y: self.cursor.1,
                    dx,
                    dy,
                    precise,
                });
            }
            WindowEvent::ModifiersChanged(m) => {
                self.modifiers = m.state();
                let mut bits = 0;
                for (bit, on) in [
                    (1, self.modifiers.shift_key()),
                    (2, self.modifiers.control_key()),
                    (4, self.modifiers.alt_key()),
                    (8, self.modifiers.super_key()),
                ] {
                    if on {
                        bits |= bit;
                    }
                }
                self.send(Input::Modifiers(bits));
            }
            WindowEvent::KeyboardInput { event: key, .. } if key.state == ElementState::Pressed => {
                let ks = oxide_ui::kit::Keystroke::from_event(key, self.modifiers)
                    .map(|k| k.to_string())
                    .unwrap_or_default();
                let typing = !self.modifiers.super_key() && !self.modifiers.control_key();
                let text = key
                    .text
                    .as_ref()
                    .filter(|_| typing)
                    .map(|t| t.to_string())
                    .unwrap_or_default();
                self.send_key(&ks, &text);
            }
            WindowEvent::Ime(winit::event::Ime::Commit(t)) => {
                let s = self.send(Input::Text(t.clone()));
                self.keys.insert(s);
            }
            WindowEvent::CloseRequested => {
                self.report();
                std::process::exit(0);
            }
            _ => {}
        }
    }

    fn wake(&mut self, cx: &mut Cx) {
        cx.request_redraw();
    }

    fn accessibility(&mut self, _cx: &Cx) -> accesskit::TreeUpdate {
        let root = accesskit::NodeId(0);
        accesskit::TreeUpdate {
            nodes: vec![(root, accesskit::Node::new(accesskit::Role::Window))],
            tree: Some(accesskit::TreeInfo::new(root)),
            tree_id: accesskit::TreeId::ROOT,
            focus: root,
        }
    }

    fn accessibility_action(&mut self, _cx: &mut Cx, _request: accesskit::ActionRequest) {}

    fn will_exit(&mut self) {
        self.report();
    }
}

fn main() {
    let addr = std::env::args()
        .nth(1)
        .filter(|a| !a.starts_with("--"))
        .unwrap_or_else(|| "127.0.0.1:7878".into());
    let out = loop {
        match TcpStream::connect(&addr) {
            Ok(s) => break s,
            Err(_) => std::thread::sleep(Duration::from_millis(200)),
        }
    };
    let _ = out.set_nodelay(true);
    let script = std::env::var("REMOTE_SCRIPT")
        .map(|s| s.split(';').map(str::to_string).collect())
        .unwrap_or_default();
    let view = Remote {
        out,
        addr: addr.clone(),
        frames: Arc::default(),
        started: false,
        seq: 0,
        sent: HashMap::new(),
        keys: Default::default(),
        key_ms: Vec::new(),
        other_ms: Vec::new(),
        scrolls: Default::default(),
        scroll_ms: Vec::new(),
        sizes: Default::default(),
        lz4: Default::default(),
        lz4_ms: Vec::new(),
        modifiers: ModifiersState::empty(),
        cursor: (0.0, 0.0),
        size: (0.0, 0.0),
        received: 0,
        bytes: 0,
        painted: 0,
        server_paint_ms: Vec::new(),
        script,
        next_step: Instant::now(),
        scrolling: None,
        typing: VecDeque::new(),
        done: false,
        asked_full: false,
        last_full: None,
    };
    oxide_ui::host::run(
        view,
        HostOptions {
            title: format!("OxIDE (remote: {addr})"),
            size: (1400.0, 900.0),
            frame: None,
            background: oxide_ui::theme::BG.into(),
            // Headless (a locked screen): `--snapshot out.png`, with
            // `OXIDE_SNAPSHOT_WAIT` long enough for the script.
            snapshot: std::env::args()
                .skip_while(|a| a != "--snapshot")
                .nth(1)
                .map(Into::into),
            transparent_titlebar: false,
        },
    );
}
