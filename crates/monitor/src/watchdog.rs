//! Heartbeat supervision for the capture and inference loops, and a direct
//! lock fallback if the policy thread itself stops.
use super::{Clock, Worker, WorkerError};
use fs_security::policy::Event;
use std::{
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
        mpsc::{RecvTimeoutError, Sender, channel},
    },
    thread,
    time::Duration,
};

/// Monotonic progress marker shared with one loop. Zero means never beaten.
#[derive(Clone, Default)]
pub struct Heartbeat(Arc<AtomicU64>);
impl Heartbeat {
    pub fn beat(&self, at: Duration) {
        let nanos = u64::try_from(at.as_nanos()).unwrap_or(u64::MAX).max(1);
        self.0.fetch_max(nanos, Ordering::Release);
    }
    pub fn last(&self) -> Option<Duration> {
        match self.0.load(Ordering::Acquire) {
            0 => None,
            n => Some(Duration::from_nanos(n)),
        }
    }
}

/// Deterministic core. A loop is late when it has not beaten within `limit`
/// of its last beat, or of `started` if it never beat.
pub struct Watchdog {
    pub capture: Heartbeat,
    pub inference: Heartbeat,
    limit: Duration,
    started: Duration,
    reported: Option<(Option<Duration>, Option<Duration>)>,
}
impl Watchdog {
    pub fn new(limit: Duration, started: Duration) -> Option<Self> {
        (!limit.is_zero()).then(|| Self {
            capture: Heartbeat::default(),
            inference: Heartbeat::default(),
            limit,
            started,
            reported: None,
        })
    }
    /// Re-arm after an intentional capture stop, such as a confirmed session lock.
    pub fn rearm(&mut self, now: Duration) {
        self.started = now;
        self.reported = None;
    }
    /// Report each stalled episode once until a heartbeat advances.
    pub fn check(&mut self, now: Duration) -> Option<Event> {
        let beats = (self.capture.last(), self.inference.last());
        let late = |b: Option<Duration>| {
            now.saturating_sub(b.unwrap_or(self.started).max(self.started)) > self.limit
        };
        let event = if late(beats.0) {
            Event::CameraFailed
        } else if late(beats.1) {
            Event::InferenceFailed
        } else {
            self.reported = None;
            return None;
        };
        if self.reported == Some(beats) {
            return None;
        }
        self.reported = Some(beats);
        Some(event)
    }
}

/// Stops the supervisor thread when dropped.
pub struct Supervisor {
    stop: Sender<()>,
    thread: Option<thread::JoinHandle<()>>,
}
impl Drop for Supervisor {
    fn drop(&mut self) {
        let _ = self.stop.send(());
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Watchdog {
    /// Poll at a quarter of the limit, never blocking on the policy queue.
    /// If the policy thread has exited, or has not finished an event within
    /// `limit` despite ticks, call `fallback` once (it must request a native
    /// lock directly) and exit.
    pub fn spawn(
        mut self,
        clock: impl Clock + Send + 'static,
        worker: Worker,
        mut fallback: impl FnMut() + Send + 'static,
    ) -> Result<Supervisor, WorkerError> {
        let (stop, rx) = channel();
        let period = (self.limit / 4).max(Duration::from_millis(1));
        let thread = thread::Builder::new()
            .name("facesentinel-watchdog".into())
            .spawn(move || {
                loop {
                    match rx.recv_timeout(period) {
                        Err(RecvTimeoutError::Timeout) => {}
                        _ => return,
                    }
                    if !worker.running() || worker.idle_for() > self.limit {
                        fallback();
                        return;
                    }
                    let now = clock.now();
                    // Keep supervising the policy thread during a scheduled camera
                    // break. Re-arm frame deadlines before the next capture starts.
                    if worker.status().is_some_and(|s| s.next_check.is_some()) {
                        self.rearm(now);
                    } else if let Some(event) = self.check(now)
                        && worker.try_submit(event).is_err()
                    {
                        // Retry the same episode on the next poll.
                        self.reported = None;
                    }
                    let _ = worker.try_submit(Event::Tick);
                }
            })
            .map_err(|_| WorkerError::Stopped)?;
        Ok(Supervisor {
            stop,
            thread: Some(thread),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }
    #[test]
    fn reports_each_stall_once_and_recovers() {
        let mut w = Watchdog::new(ms(300), ms(1000)).unwrap();
        assert!(Watchdog::new(Duration::ZERO, ms(0)).is_none());
        assert!(w.check(ms(1300)).is_none());
        assert!(matches!(w.check(ms(1301)), Some(Event::CameraFailed)));
        assert!(w.check(ms(1400)).is_none());
        w.capture.beat(ms(1400));
        assert!(matches!(w.check(ms(1401)), Some(Event::InferenceFailed)));
        assert!(w.check(ms(1500)).is_none());
        w.inference.beat(ms(1450));
        assert!(w.check(ms(1600)).is_none());
        // An older beat cannot move the heartbeat backwards.
        w.capture.beat(ms(10));
        assert!(matches!(w.check(ms(1701)), Some(Event::CameraFailed)));
        w.rearm(ms(5000));
        assert!(w.check(ms(5200)).is_none());
        assert!(matches!(w.check(ms(5301)), Some(Event::CameraFailed)));
    }
}
