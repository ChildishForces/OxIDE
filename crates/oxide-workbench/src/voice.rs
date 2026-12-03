//! Voice input (S21, L112; D-932, D-939): **Edit ▸ Voice Input** (and the
//! agent chat's microphone) records what you say and types it where the
//! caret was: in the editor, a field, an agent's prompt.
//!
//! - **Whisper, on this computer** (the default): the microphone's audio
//!   transcribed by OpenAI's Whisper run locally (`oxide-voice`), nothing
//!   sent anywhere. Its model is downloaded once, after asking, into the
//!   data folder (`models/whisper/<model>`), checked against its SHA-256.
//!   Voice Input again stops listening (or two minutes do); the text comes
//!   a moment later.
//! - **The system's dictation** (the fallback): macOS's Start Dictation,
//!   typing into the focused text itself. Used when chosen, when the
//!   download is declined, or when Whisper can't run.

use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};

use oxide_ui::Waker;
use oxide_ui::kit::widgets::Dialog;
use oxide_ui::kit::{Action, WidgetId, WidgetTree};
use oxide_voice::models::{MODELS, ModelInfo};
use oxide_voice::whisper::Whisper;

use crate::profile::TaskProgress;
use crate::settings::{SettingDef, Settings};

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
    /// Type `text` into `target` (the widget focused when listening began).
    Insert {
        target: Option<WidgetId>,
        text: String,
    },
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
    Listening {
        recorder: oxide_voice::capture::Recorder,
        target: Option<WidgetId>,
        model: &'static ModelInfo,
    },
    Transcribing {
        rx: Receiver<Result<String, String>>,
        target: Option<WidgetId>,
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
    full: Arc<std::sync::atomic::AtomicBool>,
    /// The data folder's models (a test's own).
    models_dir: Option<PathBuf>,
}

impl Default for Voice {
    fn default() -> Self {
        Self {
            state: State::Idle,
            loaded: Arc::default(),
            full: Arc::default(),
            models_dir: crate::state::data_dir().map(|d| d.join("models").join("whisper")),
        }
    }
}

impl Voice {
    fn dir(&self, m: &ModelInfo) -> Option<PathBuf> {
        self.models_dir.as_ref().map(|d| d.join(m.id))
    }

    /// Whether it's listening (the action's title then says Stop).
    pub fn listening(&self) -> bool {
        matches!(self.state, State::Listening { .. })
    }

    /// Voice Input: start listening, or stop and transcribe.
    pub fn toggle(
        &mut self,
        tree: &mut WidgetTree,
        s: &Settings,
        waker: Option<&Waker>,
    ) -> Vec<Out> {
        match std::mem::replace(&mut self.state, State::Idle) {
            State::Listening {
                recorder,
                target,
                model,
            } => return self.stop(recorder, target, model, s, waker),
            State::Idle => {}
            other => {
                // Asking, downloading or transcribing: wait for it.
                self.state = other;
                return Vec::new();
            }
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
        self.listen(tree, model, waker)
    }

    fn listen(
        &mut self,
        tree: &WidgetTree,
        model: &'static ModelInfo,
        waker: Option<&Waker>,
    ) -> Vec<Out> {
        let target = tree.focus_accepts_text().then(|| tree.focused()).flatten();
        self.full.store(false, std::sync::atomic::Ordering::Release);
        let (full, w) = (self.full.clone(), waker.cloned());
        match oxide_voice::capture::Recorder::start(MAX_SECONDS, move || {
            full.store(true, std::sync::atomic::Ordering::Release);
            if let Some(w) = &w {
                w.wake();
            }
        }) {
            Ok(recorder) => {
                self.state = State::Listening {
                    recorder,
                    target,
                    model,
                };
                Vec::new()
            }
            Err(e) => system_dictation(&format!("{e}. ")),
        }
    }

    fn stop(
        &mut self,
        recorder: oxide_voice::capture::Recorder,
        target: Option<WidgetId>,
        model: &'static ModelInfo,
        s: &Settings,
        waker: Option<&Waker>,
    ) -> Vec<Out> {
        let pcm = recorder.stop();
        if pcm.iter().all(|x| x.abs() < 1e-4) {
            return vec![Out::Notice(
                oxide_ui::i18n::tr(
                    "Voice Input heard nothing\nIs OxIDE allowed to use the microphone? System Settings ▸ Privacy & Security ▸ Microphone.",
                )
                .into_owned(),
            )];
        }
        let Some(dir) = self.dir(model) else {
            return Vec::new();
        };
        let lang = s.text(LANGUAGE).trim().to_lowercase();
        let (tx, rx) = channel();
        let (loaded, w) = (self.loaded.clone(), waker.cloned());
        let id = model.id.to_string();
        let _ = std::thread::Builder::new()
            .name("voice-transcribe".into())
            .spawn(move || {
                let mut l = loaded.lock().unwrap_or_else(|e| e.into_inner());
                if l.as_ref().is_none_or(|(i, _)| *i != id) {
                    *l = None;
                    match Whisper::load(&dir) {
                        Ok(m) => *l = Some((id, m)),
                        Err(e) => {
                            let _ = tx.send(Err(e));
                            if let Some(w) = &w {
                                w.wake();
                            }
                            return;
                        }
                    }
                }
                let r = l.as_mut().map_or(Err("no model".into()), |(_, m)| {
                    m.transcribe(&pcm, (!lang.is_empty()).then_some(lang.as_str()))
                });
                let _ = tx.send(r);
                if let Some(w) = &w {
                    w.wake();
                }
            });
        self.state = State::Transcribing { rx, target };
        Vec::new()
    }

    /// Answers, downloads and transcriptions come in; the time's up.
    /// Cheap: run on every frame.
    pub fn poll(&mut self, tree: &mut WidgetTree, s: &Settings, waker: Option<&Waker>) -> Vec<Out> {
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
            State::Listening { .. } => {
                if !self.full.load(std::sync::atomic::Ordering::Acquire) {
                    return Vec::new();
                }
                let State::Listening {
                    recorder,
                    target,
                    model,
                } = std::mem::replace(&mut self.state, State::Idle)
                else {
                    return Vec::new();
                };
                self.stop(recorder, target, model, s, waker)
            }
            State::Transcribing { rx, target } => {
                let Ok(r) = rx.try_recv() else {
                    return Vec::new();
                };
                let target = *target;
                self.state = State::Idle;
                match r {
                    Ok(text) if text.trim().is_empty() => vec![Out::Notice(
                        oxide_ui::i18n::tr("Voice Input heard no words").into_owned(),
                    )],
                    Ok(text) => vec![Out::Insert {
                        target,
                        text: text.trim().to_string(),
                    }],
                    Err(e) => {
                        let mut out = system_dictation(&format!("Whisper couldn't run: {e}. "));
                        out.retain(|o| matches!(o, Out::Notice(_)));
                        out
                    }
                }
            }
        }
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
            State::Listening { .. } => Some(TaskProgress {
                title: tr("Listening…"),
                detail: Some(tr("Voice Input again to stop")),
                fraction: None,
            }),
            State::Transcribing { .. } => Some(TaskProgress {
                title: tr("Transcribing what you said"),
                detail: None,
                fraction: None,
            }),
            _ => None,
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
        assert!(v.poll(&mut t, &s, None).is_empty());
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

    #[test]
    fn the_settings_page() {
        let defs = settings();
        assert!(defs.iter().all(|d| d.page == PAGE));
        assert_eq!(model_choices(None).len(), MODELS.len());
    }
}
