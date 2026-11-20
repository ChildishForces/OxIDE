//! Frame timing collection and percentile reports.

use std::time::{Duration, Instant};

pub struct FrameTimer {
    last_present: Option<Instant>,
    /// Interval between consecutive presents, ms.
    pub intervals: Vec<f32>,
    /// CPU time to build the scene and encode it, ms.
    pub cpu: Vec<f32>,
}

impl FrameTimer {
    pub fn new() -> Self {
        Self {
            last_present: None,
            intervals: Vec::new(),
            cpu: Vec::new(),
        }
    }

    pub fn record(&mut self, cpu: Duration) {
        let now = Instant::now();
        if let Some(last) = self.last_present {
            self.intervals.push((now - last).as_secs_f32() * 1000.0);
        }
        self.last_present = Some(now);
        self.cpu.push(cpu.as_secs_f32() * 1000.0);
    }

    /// Forget the previous present so idle gaps aren't counted as jank.
    pub fn pause(&mut self) {
        self.last_present = None;
    }

    pub fn recent(&self, n: usize) -> (Summary, Summary) {
        let tail = |v: &Vec<f32>| Summary::of(&v[v.len().saturating_sub(n)..]);
        (tail(&self.intervals), tail(&self.cpu))
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Summary {
    pub count: usize,
    pub mean: f32,
    pub p50: f32,
    pub p95: f32,
    pub p99: f32,
    pub max: f32,
}

impl Summary {
    pub fn of(samples: &[f32]) -> Self {
        if samples.is_empty() {
            return Self::default();
        }
        let mut s = samples.to_vec();
        s.sort_by(f32::total_cmp);
        let pct = |p: f32| s[((s.len() - 1) as f32 * p).round() as usize];
        Self {
            count: s.len(),
            mean: s.iter().sum::<f32>() / s.len() as f32,
            p50: pct(0.50),
            p95: pct(0.95),
            p99: pct(0.99),
            max: *s.last().unwrap(),
        }
    }
}

/// Count presents that took noticeably longer than one refresh interval.
pub fn dropped_frames(intervals: &[f32], refresh_ms: f32) -> usize {
    intervals.iter().filter(|&&i| i > refresh_ms * 1.5).count()
}
