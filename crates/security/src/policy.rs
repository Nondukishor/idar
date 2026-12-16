//! Deterministic backend policy. All timestamps share the capture worker's monotonic epoch.
use super::{Health, Identity, Liveness, Observation, State};
use std::time::Duration as Time;

#[derive(Clone, Copy)]
pub enum Profile {
    Strict,
    Balanced,
    /// Mac Balanced uses a camera-off interval between live, solo matches.
    BalancedPeriodic,
}
/// Shortest and longest lock delay the owner can choose.
pub const MIN_ABSENCE: Time = Time::from_millis(500);
pub const MAX_ABSENCE: Time = Time::from_secs(60);
/// Lock delays offered in Settings, in milliseconds.
pub const ABSENCE_CHOICES_MS: [u32; 9] =
    [500, 1000, 1500, 3000, 5000, 10_000, 15_000, 30_000, 60_000];

impl Profile {
    /// The profile's default lock delay, used until the owner picks one.
    pub fn absence(self) -> Time {
        Time::from_millis(match self {
            Self::Strict => 500,
            Self::Balanced | Self::BalancedPeriodic => 1500,
        })
    }
}

/// Caller supplies bounded diagnostic timings. No release policy is selected here.
#[derive(Clone, Copy)]
pub struct Settings {
    /// Set only after consent and configuring a shield adapter. None retains lock-only behavior.
    pub restore_after: Option<Time>,
    pub profile: Profile,
    /// How long the owner may be out of view, or unverified, before a lock
    /// is requested. Between `MIN_ABSENCE` and `MAX_ABSENCE`, and never
    /// shorter than `freshness`.
    pub absence: Time,
    pub startup: Time,
    pub freshness: Time,
    pub bystander: Time,
    pub confirmation: Time,
    pub retry_delay: Time,
    pub attempts: u8,
    pub max_pause: Time,
    /// Development only: treat "liveness unavailable" as passing. A confirmed
    /// spoof still locks. `Policy::start` refuses this in release builds.
    pub allow_unavailable_liveness: bool,
}

#[derive(Debug, PartialEq, Clone, Copy)]
pub enum Reason {
    StartupExpired,
    OwnerMissing,
    Replacement,
    Spoof,
    AdditionalFace,
    ShieldFailed,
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
    /// Ends a pause early. Needs no authentication: it only restores protection.
    EndPause,
    AuthorizedMeeting(Time),
    EndMeeting,
    ShieldFailed,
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
    Cover,
    Uncover,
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
    pub next_check: Option<Time>,
    pub meeting_until: Option<Time>,
    pub covered: bool,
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
    alone_since: Option<(Time, u64)>,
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
        if config
            .restore_after
            .is_some_and(|d| d.is_zero() || now.checked_add(d).is_none())
            || config.attempts == 0
            || times
                .iter()
                .any(|d| d.is_zero() || now.checked_add(*d).is_none())
            || !(MIN_ABSENCE..=MAX_ABSENCE).contains(&config.absence)
            || config.freshness > config.absence
            || (config.allow_unavailable_liveness && !cfg!(debug_assertions))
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
                next_check: None,
                meeting_until: None,
                covered: false,
            },
            now,
            epoch: now,
            last: None,
            deadline: Some(now.saturating_add(config.startup)),
            watchdog: None,
            bystander: None,
            alone_since: None,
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
        [
            self.deadline,
            self.watchdog,
            self.bystander,
            self.status.meeting_until,
            self.status.next_check,
        ]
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
        self.status.next_check = None;
        self.status.meeting_until = None;
        self.alone_since = None;
    }
    fn restart(&mut self) -> Effect {
        self.clear();
        self.status = Status {
            state: State::Starting,
            reason: None,
            last_failure: None,
            attempts: 0,
            pause_until: None,
            next_check: None,
            meeting_until: None,
            covered: self.status.covered,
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
            if (self.deadline.is_some_and(|d| now >= d) || matches!(event, Event::EndPause))
                && !self.suspended
            {
                return self.restart();
            }
            return Effect::None;
        }
        if let Some(due) = self.status.next_check {
            // StopCapture is asynchronous. Queued frames from the old session
            // cannot verify the owner again or extend this interval.
            if matches!(event, Event::SessionUnlocked) {
                return self.restart();
            }
            if !matches!(
                event,
                Event::Suspend | Event::CameraFailed | Event::InferenceFailed
            ) {
                if now >= due {
                    return self.restart();
                }
                if matches!(event, Event::Sample { .. }) {
                    return Effect::None;
                }
            }
        }
        // Deadlines take precedence over a late positive match or pause.
        if self.status.meeting_until.is_some_and(|d| now >= d) || matches!(event, Event::EndMeeting)
        {
            self.status.meeting_until = None;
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
        let action = match event {
            Event::ShieldFailed if self.status.covered => self.lock(Reason::ShieldFailed),
            Event::AuthorizedMeeting(duration)
                if state == Verified
                    && self.bystander.is_none()
                    && self.status.meeting_until.is_none()
                    && self.supports_cover()
                    && !duration.is_zero()
                    && duration <= MAX_MEETING =>
            {
                let action = if self.status.next_check.is_some() {
                    self.restart()
                } else {
                    Effect::None
                };
                self.status.meeting_until = now.checked_add(duration);
                action
            }
            Event::Suspend => {
                self.suspended = true;
                self.clear();
                self.status.state = Starting;
                if cfg!(target_os = "macos") {
                    Effect::StopCapture
                } else {
                    Effect::None
                }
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
                // Nothing is watched while paused, so the camera goes off.
                Effect::StopCapture
            }
            Event::Sample {
                captured,
                sequence,
                observation,
            } => self.sample(captured, sequence, observation),
            _ => Effect::None,
        };
        // Process health, identity and absence first, even at the confirmation boundary.
        if action == Effect::None && self.bystander.is_some_and(|d| now >= d) {
            self.bystander = None;
            if !self.supports_cover() {
                return self.lock(Reason::AdditionalFace);
            }
            self.status.covered = true;
            if self.status.state == Verified {
                self.status.state = Shielded;
            }
            return Effect::Cover;
        }
        action
    }

    fn supports_cover(&self) -> bool {
        matches!(
            self.config.profile,
            Profile::Balanced | Profile::BalancedPeriodic
        ) && self.config.restore_after.is_some()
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
        let confirmed_live = liveness == Liveness::Live;
        let liveness = match liveness {
            Liveness::Unavailable if self.config.allow_unavailable_liveness => Liveness::Live,
            other => other,
        };
        if o.identity == Identity::Unknown && o.quality_ok {
            return self.lock(Reason::Replacement);
        }
        if o.additional_faces == 0 {
            self.bystander = None;
        }
        if o.additional_faces > 0
            || o.identity != Identity::Owner
            || !o.quality_ok
            || liveness != Liveness::Live
        {
            self.alone_since = None;
        }
        if o.identity != Identity::Owner || !o.quality_ok || liveness != Liveness::Live {
            let expiry = captured.saturating_add(self.config.absence);
            self.deadline = Some(self.deadline.map_or(expiry, |d| d.min(expiry)));
            self.status.state = State::Uncertain;
            return Effect::None;
        }
        self.deadline = None;
        if self.status.covered {
            self.status.state = State::Shielded;
            // Timer ticks alone cannot reveal protected windows. Require another
            // fresh observation of the same owner track after the stable interval.
            if o.additional_faces == 0
                && let Some(wait) = self.config.restore_after
            {
                if let Some((since, track)) = self.alone_since
                    && track == o.track_id
                {
                    if captured.saturating_sub(since) >= wait {
                        self.alone_since = None;
                        self.status.covered = false;
                        self.status.state = State::Verified;
                        return Effect::Uncover;
                    }
                } else {
                    self.alone_since = Some((captured, o.track_id));
                }
            }
        } else {
            self.status.state = State::Verified;
            if matches!(self.config.profile, Profile::BalancedPeriodic)
                && confirmed_live
                && o.additional_faces == 0
                && self.status.meeting_until.is_none()
            {
                self.watchdog = None;
                self.status.next_check = Some(self.now.saturating_add(Time::from_secs(5)));
                return Effect::StopCapture;
            }
            if o.additional_faces > 0 && self.status.meeting_until.is_none() {
                self.bystander
                    .get_or_insert(captured.saturating_add(self.config.bystander));
            }
        }
        Effect::None
    }
}

pub const MAX_MEETING: Time = Time::from_secs(3600);
