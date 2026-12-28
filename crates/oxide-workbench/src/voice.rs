//! Voice input (S21, L112; D-932, D-939): **Edit ▸ Voice Input** (and the
//! agent chat's microphone) records what you say and types it where the
//! caret was: in the editor, a field, an agent's prompt.
//!
//! - **Whisper, on this computer** (the default): the microphone's audio
//!   transcribed by OpenAI's Whisper run locally (`oxide-voice`), nothing
//!   sent anywhere. Its model is downloaded once, after asking, into the
//!   data folder (`models/whisper/<model>`), checked against its SHA-256.
//!   A worker hears the recording as it grows (`oxide_voice::live`), and
//!   words are typed as it's sure of them (D-1798490788). Voice Input
//!   again stops listening (or two minutes do); the last words come a
//!   moment later.
//! - **The system's dictation** (the fallback): macOS's Start Dictation,
//!   typing into the focused text itself. Used when chosen, when the
//!   download is declined, or when Whisper can't run.

use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use oxide_ui::Waker;
use oxide_ui::kit::widgets::{Dialog, Levels};
use oxide_ui::kit::{Action, WidgetId, WidgetTree};
use oxide_voice::capture::{Audio, Recorder};
use oxide_voice::live::{Hearing, Live};
use oxide_voice::models::{MODELS, ModelInfo};
use oxide_voice::whisper::Whisper;

use crate::profile::TaskProgress;
use crate::settings::{SettingDef, Settings};

/// How long each of a recording's levels is.
pub const MOMENT: Duration = oxide_voice::capture::MOMENT;

pub const VOICE_INPUT: Action = Action::new("ide.voiceInput");

pub const ENGINE: &str = "voice.engine";
pub const MODEL: &str = "voice.model";
pub const LANGUAGE: &str = "voice.language";

const PAGE: &str = "Tools/Voice Input";
/// Listening stops by itself after this long.
const MAX_SECONDS: f32 = 120.0;

const ENGINES: [(&str, &str); 2] = [
    ("whisper", "Whisper, on this computer"),
    ("system", "The system's dictation"),
];

fn model_choices(_project: Option<&std::path::Path>) -> Vec<(String, String)> {
    MODELS
        .iter()
        .map(|m| (m.id.to_string(), m.title.to_string()))
        .collect()
}

pub fn settings() -> Vec<SettingDef> {
    vec![
        SettingDef::choice(ENGINE, "Recognize speech with", PAGE, &ENGINES, "whisper")
            .help("Whisper runs on this computer: nothing you say leaves it, and its model is downloaded once (you're asked first). The system's dictation is macOS's (Edit ▸ Start Dictation…), as its settings in System Settings ▸ Keyboard say."),
        SettingDef::choice_with(MODEL, "Whisper model", PAGE, model_choices, "base.en")
            .help("Bigger models hear better and take longer. The English ones are better at English; the others hear any language."),
        SettingDef::text(LANGUAGE, "Language spoken", PAGE, "")
            .help("For a model that hears any language: its code (`en`, `de`, `fr`, `ja`…). Empty: Whisper tells from what it hears."),
    ]
}

/// What the workbench does for voice input.
#[derive(Debug, PartialEq)]
pub enum Out {
    Notice(String),
    /// Type `text` into `target` (the widget focused when listening
    /// began): the words since the last, each with the space before it.
    /// While there's `more` to come, what can't be typed now is given
    /// back ([`Voice::hold`]).
    Insert {
        target: Option<WidgetId>,
        text: String,
        more: bool,
    },
    /// All of it is typed: send the prompt `target`, as was asked while
    /// listening ([`Voice::finish_and_send`]).
    Send {
        target: WidgetId,
    },
}

/// What a prompt shows while it's spoken into.
#[derive(Clone)]
pub struct Speaking {
    /// The widget the words go to.
    pub target: WidgetId,
    /// How loud each [`oxide_voice::capture::MOMENT`] was, since `began`.
    pub levels: Levels,
    pub began: Instant,
    /// Still listening, or hearing the last of it.
    pub listening: bool,
}

/// What the worker says.
enum Heard {
    Words(String),
    /// It's done; whether there was any sound at all.
    End {
        sound: bool,
    },
    Failed(String),
}

enum State {
    Idle,
    /// Whether to download the model.
    Asking {
        overlay: WidgetId,
        choice: Rc<Cell<Option<usize>>>,
        model: &'static ModelInfo,
    },
    Downloading {
        status: Arc<Mutex<Download>>,
        model: &'static ModelInfo,
    },
    /// Listening while there's a `recorder`, then hearing the last of it.
    Hearing {
        recorder: Option<Recorder>,
        rx: Receiver<Heard>,
        /// Tells the worker the recording is over.
        over: Arc<AtomicBool>,
        target: Option<WidgetId>,
        levels: Levels,
        began: Instant,
        /// Any words so far.
        words: bool,
        /// What couldn't be typed yet.
        held: String,
        /// Send the prompt once it's all typed.
        send: bool,
    },
}

#[derive(Clone, Debug, PartialEq)]
enum Download {
    Running(f32),
    Done,
    Failed(String),
}

pub struct Voice {
    state: State,
    /// The model loaded, kept for the next time (its id and it).
    loaded: Arc<Mutex<Option<(String, Whisper)>>>,
    /// Set from the audio thread when the time's up.
    full: Arc<AtomicBool>,
    /// Something of this recording is typed already ([`Voice::spaced`]).
    typed: bool,
    /// The data folder's models (a test's own).
    models_dir: Option<PathBuf>,
}

impl Default for Voice {
    fn default() -> Self {
        Self {
            state: State::Idle,
            loaded: Arc::default(),
            full: Arc::default(),
            typed: false,
            models_dir: crate::state::data_dir().map(|d| d.join("models").join("whisper")),
        }
    }
}

impl Voice {
    fn dir(&self, m: &ModelInfo) -> Option<PathBuf> {
        self.models_dir.as_ref().map(|d| d.join(m.id))
    }

    /// What's being spoken into, for its waveform.
    pub fn speaking(&self) -> Option<Speaking> {
        match &self.state {
            State::Hearing {
                recorder,
                target: Some(target),
                levels,
                began,
                ..
            } => Some(Speaking {
                target: *target,
                levels: levels.clone(),
                began: *began,
                listening: recorder.is_some(),
            }),
            _ => None,
        }
    }

    /// Stop listening, and once the last words are typed into `target`,
    /// send it. False when `target` isn't being spoken into.
    pub fn finish_and_send(&mut self, target: WidgetId) -> bool {
        if self.speaking().is_none_or(|s| s.target != target) {
            return false;
        }
        if let State::Hearing { send, .. } = &mut self.state {
            *send = true;
        }
        self.stop();
        true
    }

    /// Words that couldn't be typed now (their field isn't focused, or
    /// there's none): they come again with the last.
    pub fn hold(&mut self, text: &str) {
        if let State::Hearing { held, .. } = &mut self.state {
            held.push_str(text);
        }
    }

    /// `text` as it's typed into a field that isn't an editor (one knows
    /// what's before its caret): the first words without their space.
    pub fn spaced(&mut self, text: &str) -> String {
        if std::mem::replace(&mut self.typed, true) {
            text.to_string()
        } else {
            text.trim_start().to_string()
        }
    }

    /// Voice Input: start listening, or stop and hear the last of it.
    pub fn toggle(
        &mut self,
        tree: &mut WidgetTree,
        s: &Settings,
        waker: Option<&Waker>,
    ) -> Vec<Out> {
        match self.state {
            State::Hearing { .. } => {
                self.stop();
                return Vec::new();
            }
            State::Idle => {}
            // Asking or downloading: wait for it.
            _ => return Vec::new(),
        }
        if s.text(ENGINE) == "system" {
            return system_dictation("");
        }
        let model = ModelInfo::find(&s.text(MODEL)).unwrap_or(&MODELS[0]);
        let Some(dir) = self.dir(model) else {
            return system_dictation("There's no data folder to keep Whisper's model in. ");
        };
        if !model.is_in(&dir) {
            let (overlay, choice) = Dialog::show(
                tree,
                "Download Whisper's model?",
                &[
                    &oxide_ui::i18n::tr_args(
                        "Voice input runs Whisper on this computer: nothing you say is sent anywhere. It needs its model, {title}, downloaded once from Hugging Face.",
                        &[("title", &model.title)],
                    ),
                    "Or use the system's dictation instead.",
                ],
                &["Download", "Use the System's Dictation", "Cancel"],
                0,
                2,
            );
            self.state = State::Asking {
                overlay,
                choice,
                model,
            };
            return Vec::new();
        }
        self.listen(tree, model, dir, s, waker)
    }

    fn listen(
        &mut self,
        tree: &WidgetTree,
        model: &'static ModelInfo,
        dir: PathBuf,
        s: &Settings,
        waker: Option<&Waker>,
    ) -> Vec<Out> {
        let target = tree.focus_accepts_text().then(|| tree.focused()).flatten();
        self.full.store(false, Ordering::Release);
        let (full, w) = (self.full.clone(), waker.cloned());
        let recorder = match Recorder::start(MAX_SECONDS, move || {
            full.store(true, Ordering::Release);
            if let Some(w) = &w {
                w.wake();
            }
        }) {
            Ok(r) => r,
            Err(e) => return system_dictation(&format!("{e}. ")),
        };
        let over = Arc::new(AtomicBool::new(false));
        let (tx, rx) = channel();
        let worker = Worker {
            loaded: self.loaded.clone(),
            id: model.id.to_string(),
            dir,
            language: s.text(LANGUAGE).trim().to_lowercase(),
            audio: recorder.audio(),
            over: over.clone(),
            tx,
            waker: waker.cloned(),
        };
        if let Err(e) = std::thread::Builder::new()
            .name("voice-transcribe".into())
            .spawn(move || worker.run())
        {
            return vec![Out::Notice(e.to_string())];
        }
        self.typed = false;
        self.state = State::Hearing {
            levels: recorder.levels(),
            began: recorder.began(),
            recorder: Some(recorder),
            rx,
            over,
            target,
            words: false,
            held: String::new(),
            send: false,
        };
        Vec::new()
    }

    /// The recording ends; the worker hears the last of it.
    fn stop(&mut self) {
        if let State::Hearing { recorder, over, .. } = &mut self.state {
            // Before the worker is told: it then reads all there is.
            *recorder = None;
            over.store(true, Ordering::Release);
        }
    }

    /// Answers, downloads and transcriptions come in; the time's up.
    /// Cheap: run on every frame.
    pub fn poll(&mut self, tree: &mut WidgetTree, waker: Option<&Waker>) -> Vec<Out> {
        match &mut self.state {
            State::Idle => Vec::new(),
            State::Asking {
                overlay,
                choice,
                model,
            } => {
                let Some(c) = choice.take() else {
                    return Vec::new();
                };
                let (overlay, model) = (*overlay, *model);
                tree.close_overlay(overlay);
                self.state = State::Idle;
                match c {
                    0 => self.download(model, waker),
                    1 => system_dictation(""),
                    _ => Vec::new(),
                }
            }
            State::Downloading { status, model } => {
                let st = status
                    .lock()
                    .map(|s| s.clone())
                    .unwrap_or(Download::Running(0.0));
                let model = *model;
                match st {
                    Download::Running(_) => Vec::new(),
                    Download::Done => {
                        self.state = State::Idle;
                        vec![Out::Notice(oxide_ui::i18n::tr_args(
                            "Whisper's model is ready\n{title}: Edit ▸ Voice Input to speak.",
                            &[("title", &model.title)],
                        ))]
                    }
                    Download::Failed(e) => {
                        self.state = State::Idle;
                        vec![Out::Notice(format!(
                            "{}\n{e}",
                            oxide_ui::i18n::tr("Whisper's model couldn't be downloaded")
                        ))]
                    }
                }
            }
            State::Hearing { .. } => self.poll_heard(),
        }
    }

    fn poll_heard(&mut self) -> Vec<Out> {
        if self.full.swap(false, Ordering::AcqRel) {
            self.stop();
        }
        let State::Hearing {
            rx,
            target,
            words,
            held,
            send,
            ..
        } = &mut self.state
        else {
            return Vec::new();
        };
        let target = *target;
        let mut text = String::new();
        let notice = loop {
            break match rx.try_recv() {
                Ok(Heard::Words(t)) => {
                    text.push_str(&t);
                    continue;
                }
                Err(TryRecvError::Empty) => {
                    if text.is_empty() {
                        return Vec::new();
                    }
                    *words = true;
                    return vec![Out::Insert {
                        target,
                        text: std::mem::take(held) + &text,
                        more: true,
                    }];
                }
                Ok(Heard::End { .. }) if *words || !text.is_empty() => None,
                Ok(Heard::End { sound: true }) => {
                    Some(oxide_ui::i18n::tr("Voice Input heard no words").into_owned())
                }
                Ok(Heard::End { sound: false }) => Some(
                    oxide_ui::i18n::tr(
                        "Voice Input heard nothing\nIs OxIDE allowed to use the microphone? System Settings ▸ Privacy & Security ▸ Microphone.",
                    )
                    .into_owned(),
                ),
                Ok(Heard::Failed(e)) => {
                    *send = false;
                    Some(format!(
                        "{}\n{e}",
                        oxide_ui::i18n::tr("Whisper couldn't run")
                    ))
                }
                Err(TryRecvError::Disconnected) => {
                    *send = false;
                    Some(oxide_ui::i18n::tr("Whisper couldn't run").into_owned())
                }
            };
        };
        // Over: what's left, whatever it was that ended it.
        let text = std::mem::take(held) + &text;
        let mut out = Vec::new();
        if !text.is_empty() {
            out.push(Out::Insert {
                target,
                text,
                more: false,
            });
        }
        out.extend(notice.map(Out::Notice));
        if let (true, Some(target)) = (*send, target) {
            out.push(Out::Send { target });
        }
        self.state = State::Idle;
        out
    }

    fn download(&mut self, model: &'static ModelInfo, waker: Option<&Waker>) -> Vec<Out> {
        let Some(dir) = self.dir(model) else {
            return Vec::new();
        };
        let status = Arc::new(Mutex::new(Download::Running(0.0)));
        let (st, w) = (status.clone(), waker.cloned());
        let _ = std::thread::Builder::new()
            .name("voice-model-download".into())
            .spawn(move || {
                let tick = || {
                    if let Some(w) = &w {
                        w.wake();
                    }
                };
                let r = fetch(model, &|f| model.url(f), &dir, &st, &tick);
                if let Ok(mut s) = st.lock() {
                    *s = match r {
                        Ok(()) => Download::Done,
                        Err(e) => Download::Failed(e),
                    };
                }
                tick();
            });
        self.state = State::Downloading { status, model };
        Vec::new()
    }

    /// The status bar's task while it works.
    pub fn progress(&self) -> Option<TaskProgress> {
        let tr = |s: &str| oxide_ui::i18n::tr(s).into_owned();
        match &self.state {
            State::Downloading { status, model } => {
                let f = match status.lock().map(|s| s.clone()) {
                    Ok(Download::Running(f)) => Some(f),
                    _ => None,
                };
                Some(TaskProgress {
                    title: tr("Downloading Whisper's model"),
                    detail: Some(model.title.to_string()),
                    fraction: f,
                })
            }
            State::Hearing {
                recorder: Some(_), ..
            } => Some(TaskProgress {
                title: tr("Listening…"),
                detail: Some(tr("Voice Input again to stop")),
                fraction: None,
            }),
            State::Hearing { .. } => Some(TaskProgress {
                title: tr("Transcribing what you said"),
                detail: None,
                fraction: None,
            }),
            _ => None,
        }
    }
}

/// Hears the recording as it grows, on a thread of its own.
struct Worker {
    loaded: Arc<Mutex<Option<(String, Whisper)>>>,
    id: String,
    dir: PathBuf,
    language: String,
    audio: Audio,
    over: Arc<AtomicBool>,
    tx: Sender<Heard>,
    waker: Option<Waker>,
}

impl Worker {
    fn say(&self, heard: Heard) {
        let _ = self.tx.send(heard);
        if let Some(w) = &self.waker {
            w.wake();
        }
    }

    fn run(self) {
        let end = self.hear().unwrap_or_else(Heard::Failed);
        self.say(end);
    }

    fn hear(&self) -> Result<Heard, String> {
        let mut loaded = self.loaded.lock().unwrap_or_else(|e| e.into_inner());
        if loaded.as_ref().is_none_or(|(id, _)| *id != self.id) {
            *loaded = None;
            *loaded = Some((self.id.clone(), Whisper::load(&self.dir)?));
        }
        let (_, whisper) = loaded.as_mut().ok_or("no model")?;
        let language = Some(self.language.as_str()).filter(|l| !l.is_empty());
        let over = || self.over.load(Ordering::Acquire);
        // A draft under way when the recording ends is given up: the last
        // hearing covers it.
        let mut hear = |pcm: &[f32], how: Hearing| {
            whisper.transcribe_until(pcm, language, how, &|| how == Hearing::Draft && over())
        };
        let mut live = Live::default();
        let mut sound = false;
        loop {
            // Asked before reading: what's read after it is all there is.
            let last = over();
            let new = self.audio.since(live.len());
            sound |= new.iter().any(|x| x.abs() >= 1e-4);
            live.push(&new);
            let words = if !last {
                live.step(&mut hear)?
            } else if sound {
                Some(live.finish(&mut hear)?)
            } else {
                None
            };
            let idle = words.is_none();
            if let Some(words) = words.filter(|w| !w.trim().is_empty()) {
                self.say(Heard::Words(words));
            }
            if last {
                return Ok(Heard::End { sound });
            }
            if idle {
                std::thread::sleep(Duration::from_millis(40));
            }
        }
    }
}

/// The system's dictation started, after `why` (empty when it was
/// chosen): a notice when it can't be.
fn system_dictation(why: &str) -> Vec<Out> {
    if oxide_ui::start_system_dictation() {
        if why.is_empty() {
            return Vec::new();
        }
        return vec![Out::Notice(format!(
            "{}\n{why}{}",
            oxide_ui::i18n::tr("Voice Input uses the system's dictation"),
            oxide_ui::i18n::tr("The system's dictation was started instead.")
        ))];
    }
    vec![Out::Notice(format!(
        "{}\n{why}{}",
        oxide_ui::i18n::tr("Voice Input isn't available"),
        oxide_ui::i18n::tr(
            "This system has no dictation OxIDE can start (on Windows, press Win+H)."
        ),
    ))]
}

/// Download `model`'s files into `dir`, each checked, then mark it whole.
fn fetch(
    model: &ModelInfo,
    url: &dyn Fn(&oxide_voice::models::ModelFile) -> String,
    dir: &std::path::Path,
    status: &Arc<Mutex<Download>>,
    tick: &dyn Fn(),
) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_file(dir.join(".complete"));
    let total = model.bytes().max(1);
    let mut before = 0u64;
    for f in &model.files {
        let path = dir.join(f.name);
        let have = std::fs::metadata(&path).is_ok_and(|m| m.len() == f.bytes)
            && crate::downloads::sha256(&path).is_ok_and(|d| d == f.sha256);
        if !have {
            let part = dir.join(format!("{}.download", f.name));
            let mut shown: Option<std::time::Instant> = None;
            crate::downloads::download(&url(f))
                .download(&part, &mut |p| {
                    if shown.is_some_and(|t| t.elapsed() < std::time::Duration::from_millis(500)) {
                        return;
                    }
                    shown = Some(std::time::Instant::now());
                    if let Ok(mut s) = status.lock() {
                        *s = Download::Running(((before + p.got) as f32 / total as f32).min(1.0));
                    }
                    tick();
                })
                .map_err(|e| format!("{}: {e}", f.name))?;
            let got = crate::downloads::sha256(&part)?;
            if got != f.sha256 {
                let _ = std::fs::remove_file(&part);
                return Err(format!("{} didn't match its checksum", f.name));
            }
            std::fs::rename(&part, &path).map_err(|e| e.to_string())?;
        }
        before += f.bytes;
    }
    std::fs::write(dir.join(".complete"), model.revision).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree() -> WidgetTree {
        let mut tree = WidgetTree::new();
        let root = tree.add(oxide_ui::kit::widgets::Panel::new(Default::default()));
        tree.set_root(root);
        tree
    }

    #[test]
    fn a_missing_model_is_asked_for_first() {
        let base = std::env::temp_dir().join(format!("oxide-voice-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let mut v = Voice {
            models_dir: Some(base.clone()),
            ..Default::default()
        };
        let mut t = tree();
        let s = Settings::new(crate::settings::platform());
        assert_eq!(s.text(ENGINE), "whisper");
        assert!(v.toggle(&mut t, &s, None).is_empty());
        let State::Asking { choice, model, .. } = &v.state else {
            panic!("not asked");
        };
        assert_eq!(model.id, "base.en");
        // Cancelled: nothing downloaded, nothing heard.
        choice.set(Some(2));
        assert!(v.poll(&mut t, None).is_empty());
        assert!(matches!(v.state, State::Idle));
        assert!(!base.exists());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn a_model_is_downloaded_checked_and_kept() {
        use oxide_voice::models::ModelFile;
        let base = std::env::temp_dir().join(format!("oxide-voice-dl-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let src = base.join("server");
        std::fs::create_dir_all(&src).unwrap();
        let file = |name: &'static str, body: &str| {
            std::fs::write(src.join(name), body).unwrap();
            let sha = crate::downloads::sha256(&src.join(name)).unwrap();
            ModelFile {
                name,
                sha256: Box::leak(sha.into_boxed_str()),
                bytes: body.len() as u64,
            }
        };
        let model: &'static ModelInfo = Box::leak(Box::new(ModelInfo {
            id: "test",
            title: "Test",
            repo: "none",
            revision: "0123456789012345678901234567890123456789",
            files: [
                file("config.json", "{}"),
                file("tokenizer.json", "{\"model\": {}}"),
                file("model.safetensors", "weights"),
            ],
        }));
        let url = |f: &ModelFile| format!("file://{}", src.join(f.name).display());
        let dir = base.join("models").join("test");
        let st = Arc::new(Mutex::new(Download::Running(0.0)));
        fetch(model, &url, &dir, &st, &|| {}).unwrap();
        assert!(model.is_in(&dir));
        assert!(!dir.join("config.json.download").exists());
        // A file that changed on the server isn't taken.
        std::fs::remove_dir_all(&dir).unwrap();
        std::fs::write(src.join("model.safetensors"), "tampered").unwrap();
        let e = fetch(model, &url, &dir, &st, &|| {}).unwrap_err();
        assert!(e.contains("checksum"), "{e}");
        assert!(!model.is_in(&dir) && !dir.join("model.safetensors").exists());
        let _ = std::fs::remove_dir_all(&base);
    }

    /// Words are given as they come; what can't be typed waits for the
    /// end; a prompt asked to be sent is, after its last words.
    #[test]
    fn words_then_the_end_then_sent() {
        let mut t = tree();
        let target = t.root().unwrap();
        let hearing = |target| {
            let (tx, rx) = channel();
            let v = Voice {
                state: State::Hearing {
                    recorder: None,
                    rx,
                    over: Arc::default(),
                    target,
                    levels: Levels::default(),
                    began: Instant::now(),
                    words: false,
                    held: String::new(),
                    send: false,
                },
                ..Default::default()
            };
            (v, tx)
        };
        let insert = |target, text: &str, more| Out::Insert {
            target,
            text: text.into(),
            more,
        };
        let (mut v, tx) = hearing(Some(target));
        assert!(!v.speaking().unwrap().listening);
        tx.send(Heard::Words(" Run".into())).unwrap();
        assert_eq!(v.poll(&mut t, None), [insert(Some(target), " Run", true)]);
        assert!(v.finish_and_send(target));
        tx.send(Heard::Words(" it.".into())).unwrap();
        tx.send(Heard::End { sound: true }).unwrap();
        assert_eq!(
            v.poll(&mut t, None),
            [insert(Some(target), " it.", false), Out::Send { target }]
        );
        assert!(v.speaking().is_none() && !v.finish_and_send(target));

        let (mut v, tx) = hearing(None);
        tx.send(Heard::Words(" one".into())).unwrap();
        assert_eq!(v.poll(&mut t, None), [insert(None, " one", true)]);
        v.hold(" one");
        assert!(v.poll(&mut t, None).is_empty());
        tx.send(Heard::Words(" two".into())).unwrap();
        tx.send(Heard::Words(" three".into())).unwrap();
        tx.send(Heard::End { sound: true }).unwrap();
        assert_eq!(
            v.poll(&mut t, None),
            [insert(None, " one two three", false)]
        );

        let (mut v, tx) = hearing(Some(target));
        tx.send(Heard::End { sound: false }).unwrap();
        let out = v.poll(&mut t, None);
        assert!(matches!(&out[..], [Out::Notice(n)] if n.contains("heard nothing")));
    }

    #[test]
    fn the_settings_page() {
        let defs = settings();
        assert!(defs.iter().all(|d| d.page == PAGE));
        assert_eq!(model_choices(None).len(), MODELS.len());
    }
}
