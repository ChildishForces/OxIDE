//! Animation primitives: a retargetable critically damped spring and
//! exponential momentum. See docs/rendering.md §6.1 and DECISIONS.md D-014.

/// A critically damped spring. Retargeting mid-flight keeps the current
/// velocity, so interrupted animations never jump.
#[derive(Clone, Copy, Debug)]
pub struct Spring {
    pub value: f32,
    pub velocity: f32,
    pub target: f32,
    /// Higher is snappier. ~300 feels like a JetBrains tool-window slide.
    pub stiffness: f32,
}

impl Spring {
    pub fn new(value: f32, stiffness: f32) -> Self {
        Self {
            value,
            velocity: 0.0,
            target: value,
            stiffness,
        }
    }

    pub fn is_settled(&self) -> bool {
        (self.value - self.target).abs() < 0.25 && self.velocity.abs() < 1.0
    }

    /// Advance by `dt` seconds. Returns true while still moving.
    pub fn step(&mut self, dt: f32) -> bool {
        if self.is_settled() {
            self.value = self.target;
            self.velocity = 0.0;
            return false;
        }
        let damping = 2.0 * self.stiffness.sqrt();
        // Fixed 1 ms substeps keep the integration stable at any frame rate.
        let mut remaining = dt.min(0.1);
        while remaining > 0.0 {
            let h = remaining.min(0.001);
            let accel = self.stiffness * (self.target - self.value) - damping * self.velocity;
            self.velocity += accel * h;
            self.value += self.velocity * h;
            remaining -= h;
        }
        true
    }
}

/// Exponential decay for kinetic (momentum) scrolling.
pub struct Momentum {
    pub velocity: f32,
}

/// A mouse wheel's scroll (D-140): how fast it settles, and how far one
/// event travels relative to its delta (a notch's 40 px → 60 px, three
/// editor lines, over about 0.2 s).
pub const WHEEL_RATE: f32 = crate::theme::motion::MOMENTUM_WHEEL.rate;
pub const WHEEL_GAIN: f32 = crate::theme::motion::MOMENTUM_WHEEL.gain;

impl Momentum {
    /// Advance by `dt`, returning the distance travelled.
    pub fn step(&mut self, dt: f32) -> f32 {
        self.step_at(dt, crate::theme::motion::MOMENTUM_FLICK.rate)
    }

    /// Advance by `dt` decaying at `rate` per second: the velocity's
    /// total distance is `velocity / rate`.
    pub fn step_at(&mut self, dt: f32, rate: f32) -> f32 {
        if self.velocity.abs() < 5.0 {
            self.velocity = 0.0;
            return 0.0;
        }
        let decay = (-rate * dt).exp();
        let dist = self.velocity * (1.0 - decay) / rate;
        self.velocity *= decay;
        dist
    }

    /// A wheel event of `delta` px: travel `delta × WHEEL_GAIN` in all
    /// (with [`step_at`](Self::step_at) at [`WHEEL_RATE`]).
    pub fn wheel(&mut self, delta: f32) {
        self.velocity += delta * WHEEL_GAIN * WHEEL_RATE;
    }
}

/// Carries what whole-device-pixel snapping drops between frames (D-140):
/// a wheel's slow tail moves a fraction of a pixel per frame, and snapping
/// each step on its own would round every one of them away.
#[derive(Default)]
pub struct SubpixelRest(pub f32);

impl SubpixelRest {
    /// Add `d` to what's left over; returns the amount to try now.
    pub fn take(&mut self, d: f32) -> f32 {
        let total = self.0 + d;
        self.0 = 0.0;
        total
    }

    /// What was asked for and what actually moved: keep the difference,
    /// unless nothing could move (an end was reached).
    pub fn keep(&mut self, asked: f32, moved: f32) {
        self.0 = if moved == 0.0 && asked.abs() >= 1.0 {
            0.0
        } else {
            asked - moved
        };
    }
}

#[cfg(test)]
mod wheel_tests {
    use super::*;

    /// Small wheel deltas (a smooth mouse's fractions of a line) still
    /// scroll, all of them, once snapped to device pixels.
    #[test]
    fn small_wheel_steps_add_up_after_snapping() {
        let mut m = Momentum { velocity: 0.0 };
        let mut rest = SubpixelRest::default();
        let snap = |v: f32| (v * 2.0).round() / 2.0;
        let mut at = 0.0f32;
        for _ in 0..10 {
            m.wheel(4.0); // a tenth of a line
            for _ in 0..12 {
                let want = rest.take(m.step_at(1.0 / 120.0, WHEEL_RATE));
                let to = snap(at + want);
                rest.keep(want, to - at);
                at = to;
            }
        }
        for _ in 0..240 {
            let want = rest.take(m.step_at(1.0 / 120.0, WHEEL_RATE));
            let to = snap(at + want);
            rest.keep(want, to - at);
            at = to;
        }
        assert!(
            (at - 60.0).abs() <= 1.0,
            "ten 4 px events × 1.5 ≈ 60 px, got {at}"
        );
    }
}
