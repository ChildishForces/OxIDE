//! The microphone (D-939): the system's default input, through cpal,
//! gathered as mono samples until stopped.

use std::sync::{Arc, Mutex};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

/// A recording under way. Dropping it stops it.
pub struct Recorder {
    stream: cpal::Stream,
    samples: Arc<Mutex<Vec<f32>>>,
    /// The last block's loudest sample (0 to 1), for a level meter.
    level: Arc<Mutex<f32>>,
    rate: u32,
}

impl Recorder {
    /// Start recording from the default input device, for `max_seconds`
    /// at most: `on_full` is called (once, on the audio thread) when
    /// that's reached, and what comes after is left out.
    pub fn start(
        max_seconds: f32,
        on_full: impl Fn() + Send + Sync + 'static,
    ) -> Result<Recorder, String> {
        let host = cpal::default_host();
        let device = host
            .default_input_device()
            .ok_or("there's no microphone (no input device)")?;
        let config = device
            .default_input_config()
            .map_err(|e| format!("the microphone: {e}"))?;
        let rate = config.sample_rate();
        let channels = config.channels().max(1) as usize;
        let samples: Arc<Mutex<Vec<f32>>> = Arc::default();
        let cap = (max_seconds.max(1.0) * rate as f32) as usize;
        let on_full = Arc::new(on_full);
        let full = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let level: Arc<Mutex<f32>> = Arc::default();
        let err = |e: cpal::Error| eprintln!("microphone: {e}");
        macro_rules! stream {
            ($t:ty, $to:expr) => {{
                let (s, l) = (samples.clone(), level.clone());
                let (on_full, full) = (on_full.clone(), full.clone());
                device.build_input_stream(
                    config.clone().into(),
                    move |data: &[$t], _: &_| {
                        let mono: Vec<f32> = data
                            .chunks(channels)
                            .map(|c| c.iter().map(|x| $to(*x)).sum::<f32>() / channels as f32)
                            .collect();
                        let peak = mono.iter().fold(0f32, |m, x| m.max(x.abs()));
                        if let Ok(mut l) = l.lock() {
                            *l = peak;
                        }
                        let now_full = match s.lock() {
                            Ok(mut s) => {
                                let room = cap.saturating_sub(s.len());
                                s.extend(mono.into_iter().take(room));
                                s.len() >= cap
                            }
                            Err(_) => false,
                        };
                        if now_full && !full.swap(true, std::sync::atomic::Ordering::AcqRel) {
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
            stream,
            samples,
            level,
            rate,
        })
    }

    /// How loud it is now (0 to 1).
    pub fn level(&self) -> f32 {
        self.level.lock().map(|l| *l).unwrap_or(0.0)
    }

    /// How long it's recorded, in seconds.
    pub fn seconds(&self) -> f32 {
        self.samples.lock().map_or(0, |s| s.len()) as f32 / self.rate as f32
    }

    /// Stop: what was heard, as 16 kHz mono.
    pub fn stop(self) -> Vec<f32> {
        let _ = self.stream.pause();
        drop(self.stream);
        let s = std::mem::take(&mut *self.samples.lock().unwrap_or_else(|e| e.into_inner()));
        crate::resample(&s, self.rate, 16_000)
    }
}
