use std::sync::OnceLock;
use std::time::Instant;

/// Monotonic microseconds since this process started. Sender and receiver
/// clocks are unrelated; `ClockSync` estimates the offset between them.
pub fn now_us() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_micros() as u64
}

/// NTP-style offset estimate from ping/pong round trips. The sample with the
/// smallest round-trip time is the most trustworthy, so we keep that one.
#[derive(Default)]
pub struct ClockSync {
    samples: Vec<(u64, i64)>, // (rtt_us, offset_us)
}

const KEEP: usize = 32;

impl ClockSync {
    /// `t0`/`t2`: receiver clock when ping was sent / pong arrived.
    /// `t1`: sender clock when it answered.
    pub fn add(&mut self, t0: u64, t1: u64, t2: u64) {
        let rtt = t2.saturating_sub(t0);
        let offset = t1 as i64 - ((t0 + t2) / 2) as i64;
        if self.samples.len() == KEEP {
            self.samples.remove(0);
        }
        self.samples.push((rtt, offset));
    }

    fn best(&self) -> Option<(u64, i64)> {
        self.samples.iter().copied().min_by_key(|s| s.0)
    }

    pub fn rtt_us(&self) -> Option<u64> {
        self.best().map(|s| s.0)
    }

    /// Converts a timestamp from the sender's clock to ours.
    pub fn to_local(&self, sender_us: u64) -> Option<i64> {
        self.best().map(|(_, off)| sender_us as i64 - off)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_lowest_rtt_sample() {
        let mut c = ClockSync::default();
        // sender clock is receiver clock + 1000
        c.add(0, 1000 + 50, 100); // rtt 100, symmetric -> offset 1000
        c.add(200, 1000 + 200 + 900, 1200); // rtt 1000, asymmetric -> worse
        assert_eq!(c.rtt_us(), Some(100));
        assert_eq!(c.to_local(5000), Some(4000));
    }
}
