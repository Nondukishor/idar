//! Adaptive inference scheduling. Work is reduced only while the owner has been
//! continuously verified, and never beyond the policy's freshness bound.
use fs_security::{State, policy::Status};
use std::time::Duration;

/// Minimum intervals between stages, measured on capture timestamps.
#[derive(Clone, Copy, Debug)]
pub struct Rates {
    /// Detection-only passes between full observations.
    pub detect: Duration,
    /// Full identity and liveness interval while anything is unsettled.
    pub fast: Duration,
    /// Full interval after `settle` of continuous verification.
    pub relaxed: Duration,
    pub settle: Duration,
}
impl Rates {
    /// Detection 10 Hz, recognition and liveness 10 Hz, relaxed to 5 Hz.
    pub const DEFAULT: Self = Self {
        detect: Duration::from_millis(100),
        fast: Duration::from_millis(100),
        relaxed: Duration::from_millis(200),
        settle: Duration::from_secs(2),
    };
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Work {
    Skip,
    /// Run detection only. Submit a sample only when no face is present.
    Detect,
    /// Detection, identity and liveness on this same frame.
    Full,
}

pub struct Cadence {
    rates: Rates,
    budget: Duration,
    last_detect: Option<Duration>,
    last_full: Option<Duration>,
    verified_since: Option<Duration>,
    escalated: bool,
}

impl Cadence {
    /// `freshness` is the policy bound. Half of it is reserved for frame
    /// spacing and inference latency, so the relaxed interval cannot exceed it.
    pub fn new(rates: Rates, freshness: Duration) -> Option<Self> {
        let budget = freshness / 2;
        let valid = !rates.detect.is_zero()
            && !rates.settle.is_zero()
            && rates.detect <= rates.fast
            && rates.fast <= rates.relaxed
            && rates.relaxed <= budget;
        valid.then_some(Self {
            rates,
            budget,
            last_detect: None,
            last_full: None,
            verified_since: None,
            escalated: true,
        })
    }

    /// Decide what to compute for the frame captured at `captured`.
    pub fn plan(&mut self, captured: Duration, status: &Status) -> Work {
        let settled =
            status.state == State::Verified && !status.covered && status.meeting_until.is_none();
        if !settled || self.escalated {
            self.verified_since = None;
        } else if self.verified_since.is_none() {
            self.verified_since = Some(captured);
        }
        let relaxed = self
            .verified_since
            .is_some_and(|since| captured.saturating_sub(since) >= self.rates.settle);
        let interval = if relaxed {
            self.rates.relaxed
        } else {
            self.rates.fast
        };
        let due = |last: Option<Duration>, every: Duration| {
            last.is_none_or(|t| captured < t || captured - t >= every)
        };
        if self.escalated || due(self.last_full, interval) {
            self.escalated = false;
            self.last_full = Some(captured);
            self.last_detect = Some(captured);
            return Work::Full;
        }
        if due(self.last_detect, self.rates.detect) {
            self.last_detect = Some(captured);
            return Work::Detect;
        }
        Work::Skip
    }

    /// Report a detection-only result. Anything other than exactly one face
    /// forces a full observation on the next frame and restarts settling.
    pub fn detected(&mut self, faces: usize) {
        if faces != 1 {
            self.escalated = true;
            self.verified_since = None;
        }
    }

    /// Report a completed pass. Returns false when latency consumed the
    /// reserved margin; the caller should surface this in diagnostics.
    pub fn completed(&self, latency: Duration) -> bool {
        latency
            <= self
                .budget
                .saturating_sub(self.rates.relaxed)
                .max(self.rates.fast)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn status(state: State) -> Status {
        Status {
            state,
            reason: None,
            last_failure: None,
            attempts: 0,
            pause_until: None,
            next_check: None,
            meeting_until: None,
            covered: false,
        }
    }
    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }
    fn rates(detect: u64, fast: u64, relaxed: u64) -> Rates {
        Rates {
            detect: ms(detect),
            fast: ms(fast),
            relaxed: ms(relaxed),
            settle: ms(1000),
        }
    }

    #[test]
    fn rejects_intervals_beyond_freshness_margin() {
        assert!(Cadence::new(Rates::DEFAULT, ms(500)).is_some());
        assert!(Cadence::new(rates(100, 100, 300), ms(500)).is_none());
        assert!(Cadence::new(rates(200, 100, 200), ms(500)).is_none());
        assert!(Cadence::new(rates(0, 100, 200), ms(500)).is_none());
        assert!(Cadence::new(rates(50, 150, 100), ms(500)).is_none());
    }

    #[test]
    fn relaxes_only_after_continuous_verification() {
        let mut c = Cadence::new(rates(50, 100, 200), ms(500)).unwrap();
        let verified = status(State::Verified);
        let mut full = vec![];
        // 20 Hz frames for three seconds.
        for i in 0..60 {
            let t = ms(i * 50);
            if c.plan(t, &verified) == Work::Full {
                full.push(i * 50);
            }
        }
        let early: Vec<_> = full.iter().filter(|&&t| t < 1000).collect();
        let late: Vec<_> = full.iter().filter(|&&t| t >= 1200).collect();
        assert_eq!(early.len(), 10);
        assert!(late.windows(2).all(|w| w[1] - w[0] == 200));
        for w in full.windows(2) {
            assert!(w[1] - w[0] <= 200);
        }
    }

    #[test]
    fn unsettled_states_and_extra_faces_use_fast_rate() {
        let mut c = Cadence::new(rates(50, 100, 200), ms(500)).unwrap();
        let verified = status(State::Verified);
        for i in 0..40 {
            c.plan(ms(i * 50), &verified);
        }
        // Settled: next full after 200 ms.
        assert_eq!(c.plan(ms(2000), &verified), Work::Full);
        assert_eq!(c.plan(ms(2050), &verified), Work::Detect);
        c.detected(2);
        assert_eq!(c.plan(ms(2100), &verified), Work::Full);
        // Settling restarts, so the next full arrives on the fast interval.
        assert_eq!(c.plan(ms(2150), &verified), Work::Detect);
        assert_eq!(c.plan(ms(2200), &verified), Work::Full);

        for state in [State::Uncertain, State::Starting, State::Shielded] {
            let mut c = Cadence::new(rates(50, 100, 200), ms(500)).unwrap();
            let s = status(state);
            let full = (0..60)
                .filter(|i| c.plan(ms(i * 50), &s) == Work::Full)
                .count();
            assert_eq!(full, 30, "{state:?}");
        }
        let mut covered = status(State::Verified);
        covered.covered = true;
        let mut c = Cadence::new(rates(50, 100, 200), ms(500)).unwrap();
        assert_eq!(
            (0..60)
                .filter(|i| c.plan(ms(i * 50), &covered) == Work::Full)
                .count(),
            30
        );
    }

    #[test]
    fn a_single_face_keeps_relaxed_rate_and_clock_regression_runs_full() {
        let mut c = Cadence::new(rates(50, 100, 200), ms(500)).unwrap();
        let verified = status(State::Verified);
        for i in 0..40 {
            c.plan(ms(i * 50), &verified);
        }
        assert_eq!(c.plan(ms(2000), &verified), Work::Full);
        assert_eq!(c.plan(ms(2050), &verified), Work::Detect);
        c.detected(1);
        assert_eq!(c.plan(ms(2100), &verified), Work::Detect);
        assert_eq!(c.plan(ms(2150), &verified), Work::Detect);
        assert_eq!(c.plan(ms(2200), &verified), Work::Full);
        assert_eq!(c.plan(ms(10), &verified), Work::Full);
        assert!(c.completed(ms(40)));
        assert!(!c.completed(ms(400)));
    }
}
