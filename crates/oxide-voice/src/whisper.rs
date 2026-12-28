//! Speech to text with Whisper, run locally through candle (D-932): a
//! model's folder (`config.json`, `tokenizer.json`, `model.safetensors`)
//! loaded once, then each recording transcribed in 30-second windows,
//! greedily, as OpenAI's `transcribe` does at temperature 0.

use std::path::Path;

use candle_core::{D, Device, IndexOp, Tensor};
use candle_nn::VarBuilder;
use candle_transformers::models::whisper::{self as m, Config, model::Whisper as Model};

use crate::live::Hearing;
use crate::tokens::Tokens;

pub struct Whisper {
    model: Model,
    config: Config,
    tokens: Tokens,
    filters: Vec<f32>,
    device: Device,
    sot: u32,
    eot: u32,
    transcribe: u32,
    no_timestamps: u32,
    no_speech: Option<u32>,
    /// Whether the model only knows English (`.en`: no language token).
    english_only: bool,
    /// Tokens never chosen: the config's, and the special ones.
    suppress: Vec<u32>,
    /// Its own few threads: on all of a big machine's cores it's no
    /// faster, takes four times the CPU, and leaves none for the UI
    /// (D-1798490788).
    pool: std::sync::Arc<rayon::ThreadPool>,
}

/// The most threads a hearing runs on.
const THREADS: usize = 4;

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

impl Whisper {
    /// The model in `dir`.
    pub fn load(dir: &Path) -> Result<Whisper, String> {
        let read = |f: &str| std::fs::read_to_string(dir.join(f)).map_err(|e| format!("{f}: {e}"));
        let config: Config =
            serde_json::from_str(&read("config.json")?).map_err(|e| format!("config.json: {e}"))?;
        let tokens = Tokens::from_json(&read("tokenizer.json")?)?;
        let device = Device::Cpu;
        // SAFETY: the file is OxIDE's download, not changed while mapped.
        let vb = unsafe {
            VarBuilder::from_mmaped_safetensors(&[dir.join("model.safetensors")], m::DTYPE, &device)
        }
        .map_err(|e| format!("model.safetensors: {e}"))?;
        let model = Model::load(&vb, config.clone()).map_err(err)?;
        let special = |s: &str| tokens.special(s).ok_or(format!("the tokenizer has no {s}"));
        let sot = special(m::SOT_TOKEN)?;
        let eot = special(m::EOT_TOKEN)?;
        let transcribe = special(m::TRANSCRIBE_TOKEN)?;
        let no_timestamps = special(m::NO_TIMESTAMPS_TOKEN)?;
        let translate = special(m::TRANSLATE_TOKEN)?;
        let no_speech = m::NO_SPEECH_TOKENS.iter().find_map(|t| tokens.special(t));
        // English-only models have one token fewer (51864, not 51865).
        let english_only = config.vocab_size < 51865;
        let mut suppress = config.suppress_tokens.clone();
        suppress.extend([sot, transcribe, translate, no_timestamps]);
        suppress.extend(no_speech);
        // Timestamps (after `<|notimestamps|>`) aren't asked for.
        suppress.extend(no_timestamps + 1..config.vocab_size as u32);
        let threads =
            std::thread::available_parallelism().map_or(THREADS, |n| n.get().min(THREADS));
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .thread_name(|i| format!("voice-whisper-{i}"))
            .build()
            .map_err(err)?;
        Ok(Whisper {
            pool: std::sync::Arc::new(pool),
            filters: crate::mel::filters(m::SAMPLE_RATE, m::N_FFT, config.num_mel_bins),
            model,
            config,
            tokens,
            device,
            sot,
            eot,
            transcribe,
            no_timestamps,
            no_speech,
            english_only,
            suppress,
        })
    }

    /// Whether the model only knows English.
    pub fn english_only(&self) -> bool {
        self.english_only
    }

    /// The text spoken in `pcm` (16 kHz mono, -1 to 1). `language` is a
    /// code (`en`, `de`) for a multilingual model; `None` lets it tell.
    pub fn transcribe(&mut self, pcm: &[f32], language: Option<&str>) -> Result<String, String> {
        let text = self.transcribe_until(pcm, language, Hearing::Final, &|| false)?;
        Ok(text.unwrap_or_default())
    }

    /// [`transcribe`](Self::transcribe), given up (`None`) once `stop`
    /// says so. A draft's window is only as long as it needs
    /// ([`draft_frames`]): the encoder's work grows with it.
    pub fn transcribe_until(
        &mut self,
        pcm: &[f32],
        language: Option<&str>,
        hearing: Hearing,
        stop: &(dyn Fn() -> bool + Sync),
    ) -> Result<Option<String>, String> {
        let pool = self.pool.clone();
        pool.install(|| self.hear(pcm, language, hearing, stop))
    }

    fn hear(
        &mut self,
        pcm: &[f32],
        language: Option<&str>,
        hearing: Hearing,
        stop: &dyn Fn() -> bool,
    ) -> Result<Option<String>, String> {
        if pcm.len() < m::SAMPLE_RATE / 10 {
            return Ok(Some(String::new()));
        }
        // Thirty seconds of silence after it, so every window is whole.
        let mut padded = pcm.to_vec();
        padded.resize(pcm.len() + m::N_SAMPLES, 0.0);
        let mel = m::audio::pcm_to_mel(&self.config, &padded, &self.filters);
        let n_mels = self.config.num_mel_bins;
        let frames = mel.len() / n_mels;
        let mel = Tensor::from_vec(mel, (1, n_mels, frames), &self.device).map_err(err)?;
        let content = pcm.len() / m::HOP_LENGTH;
        let whole = match hearing {
            Hearing::Draft => draft_frames(content),
            Hearing::Final => m::N_FRAMES,
        };
        let mut text = String::new();
        let mut seek = 0;
        while seek < content {
            let window = mel.narrow(2, seek, whole).map_err(err)?;
            let Some(part) = self.window(&window, language, stop)? else {
                return Ok(None);
            };
            if !part.trim().is_empty() {
                if !text.is_empty() {
                    text.push(' ');
                }
                text.push_str(part.trim());
            }
            seek += whole;
        }
        Ok(Some(text))
    }

    /// One window's text (empty when it holds no speech; `None` when
    /// `stop` said to give up).
    fn window(
        &mut self,
        mel: &Tensor,
        language: Option<&str>,
        stop: &dyn Fn() -> bool,
    ) -> Result<Option<String>, String> {
        let features = self.model.encoder.forward(mel, true).map_err(err)?;
        let mut tokens = vec![self.sot];
        if !self.english_only {
            let lang = match language {
                Some(l) => l.to_string(),
                None => self.detect_language(&features)?,
            };
            if let Some(t) = self.tokens.special(&format!("<|{lang}|>")) {
                tokens.push(t);
            }
            tokens.push(self.transcribe);
        }
        tokens.push(self.no_timestamps);
        let prompt = tokens.len();
        let vocab = self.config.vocab_size;
        let mut mask = vec![0f32; vocab];
        for t in &self.suppress {
            if let Some(m) = mask.get_mut(*t as usize) {
                *m = f32::NEG_INFINITY;
            }
        }
        let mask = Tensor::new(mask.as_slice(), &self.device).map_err(err)?;
        let mut no_speech_prob = 0.0;
        let mut sum_logprob = 0.0;
        let limit = self.config.max_target_positions / 2;
        for i in 0..limit {
            if stop() {
                return Ok(None);
            }
            let t = Tensor::new(tokens.as_slice(), &self.device)
                .and_then(|t| t.unsqueeze(0))
                .map_err(err)?;
            let ys = self
                .model
                .decoder
                .forward(&t, &features, i == 0)
                .map_err(err)?;
            if i == 0
                && let Some(ns) = self.no_speech
            {
                let first = self
                    .model
                    .decoder
                    .final_linear(&ys.i((..1, ..1)).map_err(err)?)
                    .and_then(|l| l.i(0)?.i(0))
                    .and_then(|l| candle_nn::ops::softmax(&l, D::Minus1))
                    .map_err(err)?;
                no_speech_prob = first
                    .i(ns as usize)
                    .and_then(|p| p.to_scalar::<f32>())
                    .map_err(err)? as f64;
            }
            let (_, len, _) = ys.dims3().map_err(err)?;
            let logits = self
                .model
                .decoder
                .final_linear(&ys.i((..1, len - 1..)).map_err(err)?)
                .and_then(|l| l.i(0)?.i(0))
                .and_then(|l| l.broadcast_add(&mask))
                .map_err(err)?;
            // The first token is never a space or the end (OpenAI's
            // `begin_suppress_tokens`).
            let logits = if tokens.len() == prompt {
                let mut v: Vec<f32> = logits.to_vec1().map_err(err)?;
                for t in [220usize, self.eot as usize] {
                    if let Some(x) = v.get_mut(t) {
                        *x = f32::NEG_INFINITY;
                    }
                }
                Tensor::new(v.as_slice(), &self.device).map_err(err)?
            } else {
                logits
            };
            let next = logits
                .argmax(D::Minus1)
                .and_then(|t| t.to_scalar::<u32>())
                .map_err(err)?;
            let logprob = candle_nn::ops::log_softmax(&logits, D::Minus1)
                .and_then(|l| l.i(next as usize))
                .and_then(|l| l.to_scalar::<f32>())
                .map_err(err)?;
            if next == self.eot || tokens.len() >= self.config.max_target_positions {
                break;
            }
            sum_logprob += logprob as f64;
            tokens.push(next);
            // A loop of the same few tokens: stop (OpenAI falls back to a
            // higher temperature; greedy, there's nothing better to try).
            if repeats(&tokens[prompt..]) {
                break;
            }
        }
        let said = &tokens[prompt..];
        let avg = sum_logprob / said.len().max(1) as f64;
        if no_speech_prob > m::NO_SPEECH_THRESHOLD && avg < m::LOGPROB_THRESHOLD {
            return Ok(Some(String::new()));
        }
        Ok(Some(self.tokens.decode(said)))
    }

    /// The language spoken, as its code, from the window's features.
    fn detect_language(&mut self, features: &Tensor) -> Result<String, String> {
        let t = Tensor::new(&[self.sot], &self.device)
            .and_then(|t| t.unsqueeze(0))
            .map_err(err)?;
        let ys = self
            .model
            .decoder
            .forward(&t, features, true)
            .map_err(err)?;
        let logits: Vec<f32> = self
            .model
            .decoder
            .final_linear(&ys.i((..1, ..1)).map_err(err)?)
            .and_then(|l| l.i(0)?.i(0)?.to_vec1())
            .map_err(err)?;
        let best = LANGUAGES
            .iter()
            .filter_map(|l| {
                let id = self.tokens.special(&format!("<|{l}|>"))?;
                Some((l, *logits.get(id as usize)?))
            })
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .map_or("en", |(l, _)| l);
        Ok(best.to_string())
    }
}

/// How long a window (mel frames, 10 ms each) a draft of `content` frames
/// is heard in: the audio and 2 seconds of quiet, 10 seconds at least
/// (Whisper loses its way in very short ones), 30 at most.
fn draft_frames(content: usize) -> usize {
    (content + 200)
        .next_multiple_of(100)
        .clamp(1000, m::N_FRAMES)
}

/// Whether `t` ends in the same run of 1 to 8 tokens four times over.
fn repeats(t: &[u32]) -> bool {
    (1..=8).any(|n| {
        t.len() >= n * 4 && {
            let tail = &t[t.len() - n..];
            (1..4).all(|k| &t[t.len() - (k + 1) * n..t.len() - k * n] == tail)
        }
    })
}

/// Whisper's languages, by code.
pub const LANGUAGES: &[&str] = &[
    "en", "zh", "de", "es", "ru", "ko", "fr", "ja", "pt", "tr", "pl", "ca", "nl", "ar", "sv", "it",
    "id", "hi", "fi", "vi", "he", "uk", "el", "ms", "cs", "ro", "da", "hu", "ta", "no", "th", "ur",
    "hr", "bg", "lt", "la", "mi", "ml", "cy", "sk", "te", "fa", "lv", "bn", "sr", "az", "sl", "kn",
    "et", "mk", "br", "eu", "is", "hy", "ne", "mn", "bs", "kk", "sq", "sw", "gl", "mr", "pa", "si",
    "km", "sn", "yo", "so", "af", "oc", "ka", "be", "tg", "sd", "gu", "am", "yi", "lo", "uz", "fo",
    "ht", "ps", "tk", "nn", "mt", "sa", "lb", "my", "bo", "tl", "mg", "as", "tt", "haw", "ln",
    "ha", "ba", "jw", "su",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loops_are_caught() {
        assert!(repeats(&[1, 2, 3, 3, 3, 3]));
        assert!(repeats(&[9, 4, 5, 4, 5, 4, 5, 4, 5]));
        assert!(!repeats(&[1, 2, 3, 4, 5, 6, 7]));
        assert!(!repeats(&[4, 5, 4, 5, 4, 5]));
    }

    /// A real model on real speech, when both are there:
    /// `OXIDE_WHISPER_TEST=<model folder>:<WAV>:<language or auto>:<words>`.
    #[test]
    fn transcribes_speech() {
        let Ok(spec) = std::env::var("OXIDE_WHISPER_TEST") else {
            return;
        };
        let mut parts = spec.splitn(4, ':');
        let (dir, wav, lang, want) = (
            parts.next().unwrap(),
            parts.next().unwrap(),
            parts.next().unwrap_or("auto"),
            parts.next().unwrap_or(""),
        );
        let lang = (lang != "auto").then_some(lang);
        let pcm = crate::wav_16k_mono(&std::fs::read(wav).unwrap()).unwrap();
        let mut w = Whisper::load(Path::new(dir)).unwrap();
        let t0 = std::time::Instant::now();
        let text = w.transcribe(&pcm, lang).unwrap();
        eprintln!(
            "{:.1} s of speech in {:.2} s: {text:?}",
            pcm.len() as f32 / 16000.0,
            t0.elapsed().as_secs_f32()
        );
        let norm = |s: &str| {
            s.to_lowercase()
                .chars()
                .filter(|c| c.is_alphanumeric() || *c == ' ')
                .collect::<String>()
        };
        for word in norm(want).split_whitespace() {
            assert!(norm(&text).contains(word), "{word} not in {text:?}");
        }
        assert!(
            w.transcribe(&vec![0.0; 16000 * 2], Some("en"))
                .unwrap()
                .trim()
                .len()
                < 12
        );
    }

    /// Speech heard live, at the speed it's spoken (hearing takes the time
    /// it takes), against all of it heard at once: `OXIDE_WHISPER_LIVE=
    /// <model folder>:<WAV>:<language or auto>`.
    #[test]
    fn hears_live() {
        let Ok(spec) = std::env::var("OXIDE_WHISPER_LIVE") else {
            return;
        };
        let parts: Vec<&str> = spec.split(':').collect();
        let lang = (parts[2] != "auto").then_some(parts[2]);
        let pcm = crate::wav_16k_mono(&std::fs::read(parts[1]).unwrap()).unwrap();
        let mut w = Whisper::load(Path::new(parts[0])).unwrap();
        let once = w.transcribe(&pcm, lang).unwrap();
        let mut live = crate::live::Live::default();
        let (mut now, mut said, mut took) = (0.0f32, String::new(), Vec::new());
        while live.len() < pcm.len() {
            let to = ((now * 16000.0) as usize).min(pcm.len());
            live.push(&pcm[live.len()..to]);
            let t0 = std::time::Instant::now();
            let got = live
                .step(&mut |p, h| w.transcribe_until(p, lang, h, &|| false))
                .unwrap();
            let t = t0.elapsed().as_secs_f32();
            if let Some(text) = got {
                took.push(t);
                eprintln!("{now:5.1} s +{t:.2}: {text:?}");
                said += &text;
            }
            now += t.max(0.05);
        }
        let t0 = std::time::Instant::now();
        said += &live
            .finish(&mut |p, h| w.transcribe_until(p, lang, h, &|| false))
            .unwrap();
        eprintln!(
            "finish {:.2} s; {} hearings, mean {:.2} s, worst {:.2} s\nlive {said:?}\nonce {once:?}",
            t0.elapsed().as_secs_f32(),
            took.len(),
            took.iter().sum::<f32>() / took.len().max(1) as f32,
            took.iter().fold(0f32, |a, b| a.max(*b)),
        );
        assert!(!said.trim().is_empty());
    }
}
