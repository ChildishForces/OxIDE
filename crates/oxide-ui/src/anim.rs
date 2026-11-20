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

impl Momentum {
    /// Advance by `dt`, returning the distance travelled.
    pub fn step(&mut self, dt: f32) -> f32 {
        if self.velocity.abs() < 5.0 {
            self.velocity = 0.0;
            return 0.0;
        }
        let decay = (-4.0 * dt).exp();
        let dist = self.velocity * (1.0 - decay) / 4.0;
        self.velocity *= decay;
        dist
    }
}
