//! One dispatcher owns the policy and locker. The desktop shell does not start it.
use super::Clock;
use fs_platform::{ScreenLocker, SessionEvent, shield::Shield};
use fs_security::policy::{Effect, Event, Policy, Settings, Status};
use std::{
    collections::VecDeque,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{RecvTimeoutError, SyncSender, sync_channel},
    },
    thread,
    time::Duration,
};

/// Enqueue these notifications without blocking the policy thread.
/// A failed capture restart must be reported as CameraFailed.
pub trait Lifecycle {
    fn restart_capture(&mut self) -> Result<(), CaptureUnavailable>;
    fn stop_capture(&mut self);
    fn critical_fault(&mut self, status: Status);
}
#[derive(Debug)]
pub struct CaptureUnavailable;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Record {
    pub at: Duration,
    pub status: Status,
}
type History = Arc<Mutex<VecDeque<Record>>>;

struct Dispatcher<L, C> {
    policy: Policy,
    locker: L,
    shield: Option<Box<dyn Shield>>,
    lifecycle: C,
    history: History,
}
impl<L: ScreenLocker, C: Lifecycle> Dispatcher<L, C> {
    fn publish(&self, at: Duration) {
        let mut log = self.history.lock().unwrap_or_else(|e| e.into_inner());
        let status = self.policy.status();
        if log.back().is_some_and(|r| r.status == status) {
            return;
        }
        if log.len() == 128 {
            log.pop_front();
        }
        log.push_back(Record { at, status });
    }
    fn apply(&mut self, now: Duration, mut effect: Effect) {
        loop {
            self.publish(now);
            effect = match effect {
                Effect::Cover => {
                    if self.shield.as_mut().is_some_and(|s| s.cover().is_ok()) {
                        break;
                    }
                    self.policy.step(now, Event::ShieldFailed)
                }
                Effect::Uncover => {
                    if let Some(s) = self.shield.as_mut() {
                        s.uncover()
                    }
                    break;
                }
                Effect::RequestLock if self.locker.request_lock().is_err() => {
                    self.policy.rejected()
                }
                Effect::RestartCapture if self.lifecycle.restart_capture().is_err() => {
                    self.policy.step(now, Event::CameraFailed)
                }
                Effect::StopCapture => {
                    self.lifecycle.stop_capture();
                    break;
                }
                Effect::CriticalFault => {
                    self.lifecycle.critical_fault(self.policy.status());
                    break;
                }
                _ => break,
            };
        }
    }
    fn dispatch(&mut self, now: Duration, event: Event) {
        // A failed cover cannot be cleared by a simultaneous clean sample.
        if self.policy.status().covered
            && self.shield.as_ref().is_some_and(|s| s.failed())
            && !matches!(event, Event::SessionLocked)
        {
            let failure = self.policy.step(now, Event::ShieldFailed);
            self.apply(now, failure);
        }
        let effect = self.policy.step(now, event);
        self.apply(now, effect);
    }
}

#[derive(Debug, PartialEq)]
pub enum WorkerError {
    Configuration,
    Stopped,
    Unauthorized,
}
#[derive(Clone)]
pub struct Worker {
    tx: SyncSender<Event>,
    history: History,
    alive: Arc<AtomicBool>,
}
/// Clears the shared flag when the policy thread exits, including by panic.
struct Alive(Arc<AtomicBool>);
impl Drop for Alive {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}
impl Worker {
    /// Backend inputs only. Dropping the last handle ends the development worker.
    pub fn spawn(
        clock: impl Clock + Send + 'static,
        settings: Settings,
        locker: impl ScreenLocker + Send + 'static,
        lifecycle: impl Lifecycle + Send + 'static,
    ) -> Result<Self, WorkerError> {
        Self::spawn_with_shield(clock, settings, locker, lifecycle, None)
    }
    pub fn spawn_with_shield(
        clock: impl Clock + Send + 'static,
        settings: Settings,
        locker: impl ScreenLocker + Send + 'static,
        lifecycle: impl Lifecycle + Send + 'static,
        shield: Option<Box<dyn Shield>>,
    ) -> Result<Self, WorkerError> {
        let now = clock.now();
        let policy = Policy::start(settings, now).ok_or(WorkerError::Configuration)?;
        let history = History::default();
        let mut dispatcher = Dispatcher {
            policy,
            locker,
            shield,
            lifecycle,
            history: history.clone(),
        };
        dispatcher.publish(now);
        let (tx, rx) = sync_channel(8);
        let alive = Arc::new(AtomicBool::new(true));
        let guard = Alive(alive.clone());
        thread::Builder::new()
            .name("facesentinel-policy".into())
            .spawn(move || {
                let _guard = guard;
                dispatcher.apply(now, Effect::RestartCapture);
                loop {
                    let event = if let Some(d) = dispatcher.policy.next_deadline() {
                        match rx.recv_timeout(d.saturating_sub(clock.now())) {
                            Ok(e) => e,
                            Err(RecvTimeoutError::Timeout) => Event::Tick,
                            Err(RecvTimeoutError::Disconnected) => break,
                        }
                    } else {
                        let Ok(e) = rx.recv() else { break };
                        e
                    };
                    dispatcher.dispatch(clock.now(), event);
                }
            })
            .map_err(|_| WorkerError::Stopped)?;
        Ok(Self { tx, history, alive })
    }
    /// False once the policy thread has exited. Supervisors must then lock directly.
    pub fn running(&self) -> bool {
        self.alive.load(Ordering::Acquire)
    }
    /// Pass the exact source frame metadata. The worker never receives pixels.
    pub fn observation(
        &self,
        frame: &fs_camera::Frame,
        observation: fs_security::Observation,
    ) -> Result<(), WorkerError> {
        self.submit(Event::Sample {
            captured: frame.captured_at,
            sequence: frame.sequence,
            observation,
        })
    }
    pub fn submit(&self, event: Event) -> Result<(), WorkerError> {
        if matches!(
            event,
            Event::AuthorizedPause(_) | Event::AuthorizedMeeting(_)
        ) {
            return Err(WorkerError::Unauthorized);
        }
        self.tx.send(event).map_err(|_| WorkerError::Stopped)
    }
    pub fn session(&self, event: SessionEvent) -> Result<(), WorkerError> {
        self.submit(match event {
            SessionEvent::Locked => Event::SessionLocked,
            SessionEvent::Unlocked => Event::SessionUnlocked,
            SessionEvent::Suspend => Event::Suspend,
            SessionEvent::Resume => Event::Resume,
        })
    }
    #[cfg(windows)]
    pub async fn request_meeting(
        &self,
        verifier: &fs_platform::WindowsVerifier,
        minutes: u16,
    ) -> Result<(), WorkerError> {
        let duration = Duration::from_secs(u64::from(minutes) * 60);
        if duration.is_zero() || duration > fs_security::policy::MAX_MEETING {
            return Err(WorkerError::Configuration);
        }
        verifier
            .verify(fs_platform::Operation::Meeting(duration))
            .await
            .map_err(|_| WorkerError::Unauthorized)?;
        self.tx
            .send(Event::AuthorizedMeeting(duration))
            .map_err(|_| WorkerError::Stopped)
    }
    #[cfg(windows)]
    pub async fn request_pause(
        &self,
        verifier: &fs_platform::WindowsVerifier,
        duration: Duration,
    ) -> Result<(), WorkerError> {
        verifier
            .verify(fs_platform::Operation::Pause(duration))
            .await
            .map_err(|_| WorkerError::Unauthorized)?;
        self.tx
            .send(Event::AuthorizedPause(duration))
            .map_err(|_| WorkerError::Stopped)
    }
    pub fn history(&self) -> Vec<Record> {
        self.history
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .copied()
            .collect()
    }
}
