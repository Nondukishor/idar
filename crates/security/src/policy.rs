//! Deterministic backend policy. All timestamps share the capture worker's monotonic epoch.
use super::{Health, Identity, Liveness, Observation, State};
use std::time::Duration as Time;

#[derive(Clone, Copy)]
pub enum Profile {
    Strict,
    Balanced,
}
impl Profile {
    pub fn absence(self) -> Time {
        Time::from_millis(match self {
            Self::Strict => 500,
            Self::Balanced => 1500,
        })
    }
}

/// Caller supplies bounded diagnostic timings. No release policy is selected here.
#[derive(Clone, Copy)]
pub struct Settings {
    pub profile: Profile,
    pub startup: Time,
    pub freshness: Time,
    pub bystander: Time,
    pub confirmation: Time,
    pub retry_delay: Time,
    pub attempts: u8,
    pub max_pause: Time,
}

#[derive(Debug, PartialEq, Clone, Copy)]
pub enum Reason {
    StartupExpired,
    OwnerMissing,
    Replacement,
    Spoof,
    AdditionalFace,
    CameraFailed,
    InferenceFailed,
    StaleStream,
    ClockRegression,
    RequestRejected,
    ConfirmationTimeout,
}

#[derive(Clone, Copy)]
pub enum Event {
    Tick,
    SessionLocked,
    SessionUnlocked,
    Suspend,
    Resume,
    /// Internal event only. A caller must authenticate each pause before dispatch.
    AuthorizedPause(Time),
    CameraFailed,
    InferenceFailed,
    /// Match and liveness must be computed together for one face in this frame.
    Sample {
        captured: Time,
        sequence: u64,
        observation: Observation,
    },
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Effect {
    None,
    RestartCapture,
    StopCapture,
    RequestLock,
    CriticalFault,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Status {
    pub state: State,
    pub reason: Option<Reason>,
    pub last_failure: Option<Reason>,
    pub attempts: u8,
    pub pause_until: Option<Time>,
}

pub struct Policy {
    config: Settings,
    status: Status,
    now: Time,
    epoch: Time,
    last: Option<(Time, u64)>,
    deadline: Option<Time>,
    watchdog: Option<Time>,
    bystander: Option<Time>,
    suspended: bool,
    awaiting_confirmation: bool,
}

impl Status {
    pub fn pause_remaining(self, now: Time) -> Option<Time> {
        self.pause_until.map(|end| end.saturating_sub(now))
    }
}

impl Policy {
    pub fn start(config: Settings, now: Time) -> Option<Self> {
        let times = [
            config.startup,
            config.freshness,
            config.bystander,
            config.confirmation,
            config.retry_delay,
            config.max_pause,
        ];
        if config.attempts == 0
            || times
                .iter()
                .any(|d| d.is_zero() || now.checked_add(*d).is_none())
            || config.freshness > config.profile.absence()
        {
            return None;
        }
        Some(Self {
            config,
            status: Status {
                state: State::Starting,
                reason: None,
                last_failure: None,
                attempts: 0,
                pause_until: None,
            },
            now,
            epoch: now,
            last: None,
            deadline: Some(now.saturating_add(config.startup)),
            watchdog: None,
            bystander: None,
            suspended: false,
            awaiting_confirmation: false,
        })
    }
    pub fn status(&self) -> Status {
        self.status
    }

    pub fn next_deadline(&self) -> Option<Time> {
        if self.suspended {
            return None;
        }
        [self.deadline, self.watchdog, self.bystander]
            .into_iter()
            .flatten()
            .min()
    }
    fn clear(&mut self) {
        self.watchdog = None;
        self.bystander = None;
        self.deadline = None;
        self.last = None;
        self.status.pause_until = None;
    }
    fn restart(&mut self) -> Effect {
        self.clear();
        self.status = Status {
            state: State::Starting,
            reason: None,
            last_failure: None,
            attempts: 0,
            pause_until: None,
        };
        self.epoch = self.now;
        self.deadline = Some(self.now.saturating_add(self.config.startup));
        Effect::RestartCapture
    }
    fn lock(&mut self, reason: Reason) -> Effect {
        self.clear();
        self.status.reason = Some(reason);
        self.status.state = State::LockRequested;
        self.request()
    }
    fn request(&mut self) -> Effect {
        self.status.attempts += 1;
        self.awaiting_confirmation = true;
        self.deadline = Some(self.now.saturating_add(self.config.confirmation));
        Effect::RequestLock
    }
    fn fault(&mut self) -> Effect {
        self.status.state = State::Fault;
        self.deadline = None;
        Effect::CriticalFault
    }
    /// Called synchronously by the sole dispatcher after a failed native call.
    pub fn rejected(&mut self) -> Effect {
        if self.status.state != State::LockRequested || !self.awaiting_confirmation {
            return Effect::None;
        }
        self.status.last_failure = Some(Reason::RequestRejected);
        self.awaiting_confirmation = false;
        if self.status.attempts >= self.config.attempts {
            return self.fault();
        }
        self.deadline = Some(self.now.saturating_add(self.config.retry_delay));
        Effect::None
    }

    pub fn step(&mut self, now: Time, event: Event) -> Effect {
        use State::*;
        let regressed = now < self.now;
        self.now = self.now.max(now);
        let state = self.status.state;
        if matches!(event, Event::SessionLocked) {
            if state == Locked {
                return Effect::None;
            }
            self.clear();
            self.status.state = Locked;
            return Effect::StopCapture;
        }
        if state == Locked {
            if matches!(event, Event::SessionUnlocked) {
                self.suspended = false;
                return self.restart();
            }
            return Effect::None;
        }
        if state == Fault {
            return Effect::None;
        }
        if state == LockRequested {
            if self.deadline.is_some_and(|d| self.now >= d) {
                if self.awaiting_confirmation {
                    self.status.last_failure = Some(Reason::ConfirmationTimeout)
                }
                if self.status.attempts >= self.config.attempts {
                    return self.fault();
                }
                return self.request();
            }
            return Effect::None;
        }
        if regressed {
            return self.lock(Reason::ClockRegression);
        }
        if self.suspended {
            if matches!(event, Event::Resume | Event::SessionUnlocked) {
                self.suspended = false;
                return self.restart();
            }
            return Effect::None;
        }
        if matches!(event, Event::Resume) && state != Starting {
            return self.restart();
        }
        if state == Paused {
            if matches!(event, Event::Suspend) {
                self.suspended = true
            }
            if self.deadline.is_some_and(|d| now >= d) && !self.suspended {
                return self.restart();
            }
            return Effect::None;
        }
        // Deadlines take precedence over a late positive match or pause.
        if self.bystander.is_some_and(|d| now >= d) {
            return self.lock(Reason::AdditionalFace);
        }
        if self.deadline.is_some_and(|d| now >= d) {
            return self.lock(if state == Starting {
                Reason::StartupExpired
            } else {
                Reason::OwnerMissing
            });
        }
        if self.watchdog.is_some_and(|d| now >= d) {
            return self.lock(Reason::StaleStream);
        }
        match event {
            Event::Suspend => {
                self.suspended = true;
                self.clear();
                self.status.state = Starting;
                Effect::None
            }
            Event::CameraFailed => self.lock(Reason::CameraFailed),
            Event::InferenceFailed => self.lock(Reason::InferenceFailed),
            Event::AuthorizedPause(duration)
                if state == Verified
                    && self.bystander.is_none()
                    && !duration.is_zero()
                    && duration <= self.config.max_pause =>
            {
                self.clear();
                self.status.state = Paused;
                self.deadline = Some(now.saturating_add(duration));
                self.status.pause_until = self.deadline;
                Effect::None
            }
            Event::Sample {
                captured,
                sequence,
                observation,
            } => self.sample(captured, sequence, observation),
            _ => Effect::None,
        }
    }
    fn sample(&mut self, captured: Time, sequence: u64, o: Observation) -> Effect {
        match o.health {
            Health::CaptureFailed => return self.lock(Reason::CameraFailed),
            Health::InferenceFailed => return self.lock(Reason::InferenceFailed),
            Health::Healthy => {}
        }
        if !o.fresh
            || captured < self.epoch
            || captured > self.now
            || self.now - captured >= self.config.freshness
            || self
                .last
                .is_some_and(|(t, n)| captured <= t || sequence <= n)
        {
            return self.lock(Reason::StaleStream);
        }
        self.last = Some((captured, sequence));
        self.watchdog = Some(captured.saturating_add(self.config.freshness));
        let liveness = o
            .liveness
            .filter(|e| {
                e.captured == captured && e.sequence == sequence && e.track_id == o.track_id
            })
            .map_or(Liveness::Unavailable, |e| e.verdict);
        if liveness == Liveness::Spoof {
            return self.lock(Reason::Spoof);
        }
        if o.identity == Identity::Unknown && o.quality_ok {
            return self.lock(Reason::Replacement);
        }
        if o.additional_faces == 0 {
            self.bystander = None;
        }
        if o.identity != Identity::Owner || !o.quality_ok || liveness != Liveness::Live {
            let expiry = captured.saturating_add(self.config.profile.absence());
            self.deadline = Some(self.deadline.map_or(expiry, |d| d.min(expiry)));
            self.status.state = State::Uncertain;
            return Effect::None;
        }
        self.status.state = State::Verified;
        self.deadline = None;
        if o.additional_faces > 0 {
            // Shielding is unavailable in Phase 3. Use native lock after confirmation.
            let expiry = *self
                .bystander
                .get_or_insert(captured.saturating_add(self.config.bystander));
            if self.now >= expiry {
                return self.lock(Reason::AdditionalFace);
            }
        }
        Effect::None
    }
}
