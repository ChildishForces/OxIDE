//! The microphone (D-939): the system's default input, through cpal,
//! gathered as mono samples until stopped, with how loud each moment was
//! for a waveform. `OXIDE_VOICE_WAV=file` plays a WAV file in its place,
//! at the speed it was spoken: voice input checked without a microphone.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

/// How long each of [`Recorder::levels`]'s moments is.
pub const MOMENT: Duration = Duration::from_millis(50);

/// What's been recorded, shared with the audio thread: read it from any
/// thread while it grows.
#[derive(Clone)]
pub struct Audio {
    samples: Arc<Mutex<Vec<f32>>>,
    /// Loudness (RMS, 0 to 1) of each [`MOMENT`] so far.
    levels: Arc<Mutex<Vec<f32>>>,
    /// The moment under way: its squares' sum, and how many.
    moment: Arc<Mutex<(f32, usize)>>,
    rate: u32,
    /// The most kept (samples).
    cap: usize,
}

impl Audio {
    fn new(rate: u32, max_seconds: f32) -> Self {
        Self {
            samples: Arc::default(),
            levels: Arc::default(),
            moment: Arc::default(),
            rate,
            cap: (max_seconds.max(1.0) * rate as f32) as usize,
        }
    }

    /// Add what was just heard; whether there's no room for more.
    fn add(&self, mono: &[f32]) -> bool {
        let per = (self.rate as f32 * MOMENT.as_secs_f32()) as usize;
        if let (Ok(mut m), Ok(mut levels)) = (self.moment.lock(), self.levels.lock()) {
            for x in mono {
                m.0 += x * x;
                m.1 += 1;
                if m.1 >= per {
                    levels.push((m.0 / m.1 as f32).sqrt());
                    *m = (0.0, 0);
                }
            }
        }
        let Ok(mut s) = self.samples.lock() else {
            return false;
        };
        let room = self.cap.saturating_sub(s.len()).min(mono.len());
        s.extend_from_slice(&mono[..room]);
        s.len() >= self.cap
    }

    /// What's been recorded from 16 kHz sample `from` on, as 16 kHz mono.
    pub fn since(&self, from: usize) -> Vec<f32> {
        let s = self.samples.lock().unwrap_or_else(|e| e.into_inner());
        crate::resample_from(&s, self.rate, 16_000, from)
    }
}

/// A recording under way. Dropping it stops it.
pub struct Recorder {
    /// The microphone's, unless a file plays in its place.
    stream: Option<cpal::Stream>,
    /// Tells the file's thread to stop.
    stopped: Arc<AtomicBool>,
    audio: Audio,
    since: Instant,
}

impl Drop for Recorder {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Release);
        if let Some(s) = self.stream.take() {
            let _ = s.pause();
        }
    }
}

impl Recorder {
    /// Start recording from the default input device, for `max_seconds`
    /// at most: `on_full` is called (once, on the audio thread) when
    /// that's reached, and what comes after is left out.
    pub fn start(
        max_seconds: f32,
        on_full: impl Fn() + Send + Sync + 'static,
    ) -> Result<Recorder, String> {
        if let Some(path) = std::env::var_os("OXIDE_VOICE_WAV") {
            return Self::play(std::path::Path::new(&path), max_seconds, on_full);
        }
        let host = cpal::default_host();
        let device = host
            .default_input_device()
            .ok_or("there's no microphone (no input device)")?;
        let config = device
            .default_input_config()
            .map_err(|e| format!("the microphone: {e}"))?;
        let rate = config.sample_rate();
        let channels = config.channels().max(1) as usize;
        let audio = Audio::new(rate, max_seconds);
        let on_full = Arc::new(on_full);
        let full = Arc::new(AtomicBool::new(false));
        let err = |e: cpal::Error| eprintln!("microphone: {e}");
        macro_rules! stream {
            ($t:ty, $to:expr) => {{
                let audio = audio.clone();
                let (on_full, full) = (on_full.clone(), full.clone());
                device.build_input_stream(
                    config.clone().into(),
                    move |data: &[$t], _: &_| {
                        let mono: Vec<f32> = data
                            .chunks(channels)
                            .map(|c| c.iter().map(|x| $to(*x)).sum::<f32>() / channels as f32)
                            .collect();
                        if audio.add(&mono) && !full.swap(true, Ordering::AcqRel) {
                            on_full();
                        }
                    },
                    err,
                    None,
                )
            }};
        }
        let stream = match config.sample_format() {
            cpal::SampleFormat::F32 => stream!(f32, |x: f32| x),
            cpal::SampleFormat::I16 => stream!(i16, |x: i16| x as f32 / 32768.0),
            cpal::SampleFormat::I32 => stream!(i32, |x: i32| x as f32 / 2_147_483_648.0),
            cpal::SampleFormat::U16 => stream!(u16, |x: u16| (x as f32 - 32768.0) / 32768.0),
            f => {
                return Err(format!(
                    "the microphone's sample format ({f}) isn't supported"
                ));
            }
        }
        .map_err(|e| format!("the microphone: {e}"))?;
        stream.play().map_err(|e| format!("the microphone: {e}"))?;
        Ok(Recorder {
            stream: Some(stream),
            stopped: Arc::default(),
            audio,
            since: Instant::now(),
        })
    }

    /// The WAV file at `path` as though it were being spoken now, then
    /// quiet.
    fn play(
        path: &std::path::Path,
        max_seconds: f32,
        on_full: impl Fn() + Send + Sync + 'static,
    ) -> Result<Recorder, String> {
        let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let pcm = crate::wav_16k_mono(&bytes)?;
        let audio = Audio::new(16_000, max_seconds);
        let since = Instant::now();
        let stopped = Arc::new(AtomicBool::new(false));
        let (a, stop) = (audio.clone(), stopped.clone());
        std::thread::Builder::new()
            .name("voice-wav".into())
            .spawn(move || {
                let mut at = 0;
                while !stop.load(Ordering::Acquire) {
                    std::thread::sleep(Duration::from_millis(10));
                    let to = (since.elapsed().as_secs_f32() * 16_000.0) as usize;
                    let block: Vec<f32> = (at..to)
                        .map(|i| pcm.get(i).copied().unwrap_or(0.0))
                        .collect();
                    at = to;
                    if a.add(&block) {
                        on_full();
                        return;
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Recorder {
            stream: None,
            stopped,
            audio,
            since,
        })
    }

    /// What it records, to read as it grows (and after it's stopped).
    pub fn audio(&self) -> Audio {
        self.audio.clone()
    }

    /// How loud each [`MOMENT`] was (RMS, 0 to 1), growing.
    pub fn levels(&self) -> Arc<Mutex<Vec<f32>>> {
        self.audio.levels.clone()
    }

    /// When it began.
    pub fn began(&self) -> Instant {
        self.since
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audio_is_read_as_it_grows() {
        let a = Audio::new(48_000, 1.0);
        let tone: Vec<f32> = (0..48_000).map(|i| (i as f32 * 0.01).sin()).collect();
        let whole = crate::resample(&tone, 48_000, 16_000);
        let mut got = Vec::new();
        // Blocks of an awkward size: read piece by piece, it's the same.
        for block in tone.chunks(1_111) {
            assert_eq!(a.add(block), a.samples.lock().unwrap().len() == 48_000);
            got.extend(a.since(got.len()));
        }
        assert_eq!(got, whole);
        assert!(a.add(&[1.0; 10]), "full: the rest is left out");
        assert_eq!(a.samples.lock().unwrap().len(), 48_000);
        let levels = a.levels.lock().unwrap();
        assert_eq!(levels.len(), 20);
        assert!(
            (levels[5] - 0.707).abs() < 0.05,
            "a sine's RMS: {}",
            levels[5]
        );
    }
}
