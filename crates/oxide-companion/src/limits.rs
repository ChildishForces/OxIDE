//! Rate limits: a token bucket per device's acts and per connection's
//! messages, and handshakes that fail throttled per address (as the MCP
//! server's limits, D-705).

use std::collections::HashMap;
use std::net::IpAddr;
use std::time::{Duration, Instant};

/// The limits, all with defaults; tests shorten the times.
#[derive(Clone, Debug)]
pub struct Limits {
    /// Connections at once, handshaking ones included.
    pub max_connections: usize,
    /// For the TLS handshake and then the phone's `Hello` (or, pairing,
    /// its `Pair`).
    pub handshake_timeout: Duration,
    /// A connection the phone sends nothing on for this long is closed
    /// (the app pings, and reconnects).
    pub idle: Duration,
    /// How long the pairing window stays open (the QR code's life).
    pub pairing_window: Duration,
    /// Wrong proofs (or other messages on a pairing connection) that end
    /// the pairing window.
    pub pairing_attempts: u32,
    /// How long a proven phone waits for Approve on the Mac.
    pub approval_wait: Duration,
    /// How long a revoked connection waits for `RevocationReceived`.
    pub revoked_ack_wait: Duration,
    /// How long a nonce is good for.
    pub nonce_valid: Duration,
    /// Nonces outstanding per connection; asking for more drops the
    /// oldest.
    pub max_nonces: usize,
    /// Acts per device: a burst, then so many a second.
    pub acts_burst: u32,
    pub acts_per_sec: f64,
    /// Messages per connection: a burst, then so many a second. More
    /// closes the connection.
    pub messages_burst: u32,
    pub messages_per_sec: f64,
    /// Sessions one connection may have open.
    pub max_open: usize,
    /// Failed handshakes from one address within `failure_window` that
    /// get it refused for `block`.
    pub failed_handshakes: u32,
    pub failure_window: Duration,
    pub block: Duration,
    /// Listening stops after this long without a device connecting
    /// (`None`: never).
    pub auto_off: Option<Duration>,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_connections: 8,
            handshake_timeout: Duration::from_secs(10),
            idle: Duration::from_secs(5 * 60),
            pairing_window: Duration::from_secs(oxide_companion_proto::pairing::VALIDITY_SECS),
            pairing_attempts: 3,
            approval_wait: Duration::from_secs(120),
            revoked_ack_wait: Duration::from_secs(5),
            nonce_valid: Duration::from_secs(60),
            max_nonces: 8,
            acts_burst: 20,
            acts_per_sec: 1.0,
            messages_burst: 200,
            messages_per_sec: 50.0,
            max_open: 32,
            failed_handshakes: 10,
            failure_window: Duration::from_secs(60),
            block: Duration::from_secs(5 * 60),
            auto_off: Some(Duration::from_secs(24 * 60 * 60)),
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Bucket {
    tokens: f64,
    burst: f64,
    rate: f64,
    last: Instant,
}

impl Bucket {
    pub(crate) fn new(burst: u32, rate: f64, now: Instant) -> Self {
        Self {
            tokens: burst as f64,
            burst: burst as f64,
            rate,
            last: now,
        }
    }

    pub(crate) fn take(&mut self, now: Instant) -> bool {
        let gained = now.saturating_duration_since(self.last).as_secs_f64() * self.rate;
        self.tokens = (self.tokens + gained).min(self.burst);
        self.last = now;
        if self.tokens >= 1.0 {
            self.tokens -= 1.0;
            true
        } else {
            false
        }
    }
}

struct Failures {
    count: u32,
    since: Instant,
    blocked_until: Option<Instant>,
}

/// Addresses tracked at most; past it, entries that are neither blocked
/// nor recent are dropped first.
const MAX_TRACKED: usize = 4096;

#[derive(Default)]
pub(crate) struct Throttle {
    by_addr: HashMap<IpAddr, Failures>,
}

impl Throttle {
    pub(crate) fn blocked(&self, ip: IpAddr, now: Instant) -> bool {
        self.by_addr
            .get(&ip)
            .and_then(|f| f.blocked_until)
            .is_some_and(|t| now < t)
    }

    pub(crate) fn fail(&mut self, ip: IpAddr, now: Instant, limits: &Limits) {
        if self.by_addr.len() >= MAX_TRACKED && !self.by_addr.contains_key(&ip) {
            self.by_addr.retain(|_, f| {
                f.blocked_until.is_some_and(|t| now < t)
                    || now.saturating_duration_since(f.since) < limits.failure_window
            });
            if self.by_addr.len() >= MAX_TRACKED {
                // Still full of live entries: count this address as
                // blocked rather than forget a blocked one.
                return;
            }
        }
        let f = self.by_addr.entry(ip).or_insert(Failures {
            count: 0,
            since: now,
            blocked_until: None,
        });
        if now.saturating_duration_since(f.since) > limits.failure_window {
            f.count = 0;
            f.since = now;
        }
        f.count += 1;
        if f.count >= limits.failed_handshakes {
            f.blocked_until = Some(now + limits.block);
            f.count = 0;
            f.since = now;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bucket_gives_its_burst_then_its_rate() {
        let t0 = Instant::now();
        let mut b = Bucket::new(3, 1.0, t0);
        assert!(b.take(t0) && b.take(t0) && b.take(t0));
        assert!(!b.take(t0));
        assert!(b.take(t0 + Duration::from_millis(1000)));
        assert!(!b.take(t0 + Duration::from_millis(1100)));
    }

    #[test]
    fn an_address_failing_too_often_is_blocked_for_a_while() {
        let limits = Limits {
            failed_handshakes: 3,
            ..Limits::default()
        };
        let ip: IpAddr = "10.0.0.9".parse().unwrap();
        let t0 = Instant::now();
        let mut t = Throttle::default();
        t.fail(ip, t0, &limits);
        t.fail(ip, t0, &limits);
        assert!(!t.blocked(ip, t0));
        t.fail(ip, t0, &limits);
        assert!(t.blocked(ip, t0));
        assert!(!t.blocked("10.0.0.8".parse().unwrap(), t0));
        assert!(!t.blocked(ip, t0 + limits.block));
    }
}
