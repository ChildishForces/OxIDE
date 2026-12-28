//! Voice input (S21, L112; D-932, D-939): the microphone's audio
//! ([`capture::Recorder`]) turned into text by Whisper, run locally
//! ([`whisper::Whisper`], candle's implementation in pure Rust), with the
//! models offered ([`models::MODELS`]). The workbench downloads a model,
//! records, and transcribes on a worker.

pub mod capture;
pub mod live;
pub mod mel;
pub mod models;
pub mod tokens;
pub mod whisper;

/// `samples` at `from` Hz as `to` Hz: each output sample the mean of the
/// input it covers (a box filter, enough against aliasing for speech
/// going down from 44.1 or 48 kHz), linearly interpolated going up.
pub fn resample(samples: &[f32], from: u32, to: u32) -> Vec<f32> {
    resample_from(samples, from, to, 0)
}

/// [`resample`]'s output from its sample `first` on: a recording read bit
/// by bit as it grows.
fn resample_from(samples: &[f32], from: u32, to: u32, first: usize) -> Vec<f32> {
    if from == to || samples.is_empty() || from == 0 || to == 0 {
        return samples.get(first..).unwrap_or_default().to_vec();
    }
    let ratio = from as f64 / to as f64;
    let n = (samples.len() as f64 / ratio).floor() as usize;
    (first..n)
        .map(|i| {
            let start = i as f64 * ratio;
            if ratio > 1.0 {
                let (a, b) = (
                    start as usize,
                    ((start + ratio) as usize).min(samples.len()),
                );
                let span = &samples[a..b.max(a + 1).min(samples.len())];
                span.iter().sum::<f32>() / span.len().max(1) as f32
            } else {
                let a = start as usize;
                let t = (start - a as f64) as f32;
                let x0 = samples[a];
                let x1 = *samples.get(a + 1).unwrap_or(&x0);
                x0 + (x1 - x0) * t
            }
        })
        .collect()
}

/// A WAV file's audio as 16 kHz mono (16-bit PCM or 32-bit float).
pub fn wav_16k_mono(bytes: &[u8]) -> Result<Vec<f32>, String> {
    if bytes.len() < 12 || &bytes[..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err("not a WAV file".into());
    }
    let u16_at = |i: usize| u16::from_le_bytes([bytes[i], bytes[i + 1]]);
    let u32_at =
        |i: usize| u32::from_le_bytes([bytes[i], bytes[i + 1], bytes[i + 2], bytes[i + 3]]);
    let (mut format, mut channels, mut rate, mut bits) = (0, 1, 16_000, 16);
    let mut i = 12;
    while i + 8 <= bytes.len() {
        let (id, len) = (&bytes[i..i + 4], u32_at(i + 4) as usize);
        let body = i + 8;
        if id == b"fmt " && body + 16 <= bytes.len() {
            format = u16_at(body);
            channels = u16_at(body + 2).max(1) as usize;
            rate = u32_at(body + 4);
            bits = u16_at(body + 14);
        } else if id == b"data" {
            let data = &bytes[body..(body + len).min(bytes.len())];
            let samples: Vec<f32> = match (format, bits) {
                (1, 16) => data
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|c| i16::from_le_bytes(*c) as f32 / 32768.0)
                    .collect(),
                (3, 32) => data
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|c| f32::from_le_bytes(*c))
                    .collect(),
                _ => return Err(format!("WAV format {format} with {bits} bits isn't read")),
            };
            let mono: Vec<f32> = samples
                .chunks(channels)
                .map(|c| c.iter().sum::<f32>() / c.len() as f32)
                .collect();
            return Ok(resample(&mono, rate, 16_000));
        }
        i = body + len + (len & 1);
    }
    Err("the WAV file has no audio".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resampling_keeps_time_and_tone() {
        let tone: Vec<f32> = (0..48_000)
            .map(|i| (i as f32 * 440.0 * std::f32::consts::TAU / 48_000.0).sin())
            .collect();
        let r = resample(&tone, 48_000, 16_000);
        assert_eq!(r.len(), 16_000);
        // Still a 440 Hz sine: compare with one made at 16 kHz.
        let want: Vec<f32> = (0..16_000)
            .map(|i| (i as f32 * 440.0 * std::f32::consts::TAU / 16_000.0).sin())
            .collect();
        let err = r
            .iter()
            .zip(&want)
            .map(|(a, b)| (a - b).abs())
            .fold(0f32, f32::max);
        assert!(err < 0.12, "{err}");
        assert_eq!(
            resample(&[0.0, 1.0], 8_000, 16_000),
            vec![0.0, 0.5, 1.0, 1.0]
        );
    }

    #[test]
    fn wav_files() {
        let mut w = b"RIFF\0\0\0\0WAVEfmt ".to_vec();
        w.extend(16u32.to_le_bytes());
        w.extend(1u16.to_le_bytes()); // PCM
        w.extend(2u16.to_le_bytes()); // stereo
        w.extend(16_000u32.to_le_bytes());
        w.extend(64_000u32.to_le_bytes());
        w.extend(4u16.to_le_bytes());
        w.extend(16u16.to_le_bytes());
        w.extend(b"data");
        w.extend(8u32.to_le_bytes());
        for s in [16384i16, 0, -16384, -16384] {
            w.extend(s.to_le_bytes());
        }
        assert_eq!(wav_16k_mono(&w).unwrap(), vec![0.25, -0.5]);
        assert!(wav_16k_mono(b"nope").is_err());
    }
}
