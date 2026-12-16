use fs_monitor::{CaptureUnavailable, Lifecycle, Worker, WorkerError};
use fs_platform::{PlatformError, ScreenLocker, SessionEvent};
use fs_security::{
    State,
    policy::{Event, Profile, Reason, Settings, Status},
};
use std::{
    sync::mpsc::{Receiver, Sender, channel},
    time::{Duration, Instant},
};

#[derive(Debug, PartialEq)]
enum Notice {
    Start,
    Stop,
    Request,
    Fault(Option<Reason>),
}
struct Hooks {
    notices: Sender<Notice>,
    fail: bool,
}
impl Lifecycle for Hooks {
    fn restart_capture(&mut self) -> Result<(), CaptureUnavailable> {
        self.notices.send(Notice::Start).unwrap();
        if self.fail {
            Err(CaptureUnavailable)
        } else {
            Ok(())
        }
    }
    fn stop_capture(&mut self) {
        self.notices.send(Notice::Stop).unwrap()
    }
    fn critical_fault(&mut self, status: Status) {
        self.notices
            .send(Notice::Fault(status.last_failure))
            .unwrap()
    }
}
impl ScreenLocker for Hooks {
    fn request_lock(&mut self) -> Result<(), PlatformError> {
        self.notices.send(Notice::Request).unwrap();
        if self.fail {
            Err(PlatformError::RequestFailed)
        } else {
            Ok(())
        }
    }
}
fn start(fail: bool, startup: u64) -> (Worker, Receiver<Notice>) {
    let ms = Duration::from_millis;
    let settings = Settings {
        profile: Profile::Strict,
        absence: Profile::Strict.absence(),
        startup: ms(startup),
        freshness: ms(200),
        restore_after: None,
        bystander: ms(100),
        confirmation: ms(startup),
        retry_delay: ms(10),
        attempts: 2,
        max_pause: ms(500),
        allow_unavailable_liveness: false,
    };
    let (tx, rx) = channel();
    let worker = Worker::spawn(
        Instant::now(),
        settings,
        Hooks {
            notices: tx.clone(),
            fail,
        },
        Hooks { notices: tx, fail },
    )
    .unwrap();
    expect(&rx, Notice::Start);
    (worker, rx)
}
fn expect(rx: &Receiver<Notice>, notice: Notice) {
    assert_eq!(rx.recv_timeout(Duration::from_secs(3)).unwrap(), notice)
}

#[test]
fn thread_wakes_without_input_and_raises_fault() {
    let (worker, rx) = start(false, 20);
    expect(&rx, Notice::Request);
    expect(&rx, Notice::Request);
    expect(&rx, Notice::Fault(Some(Reason::ConfirmationTimeout)));
    let log = worker.history();
    let status = log.last().unwrap().status;
    assert_eq!(status.state, State::Fault);
    assert_eq!(status.reason, Some(Reason::StartupExpired));
    assert_eq!(status.attempts, 2);
    assert!(rx.try_recv().is_err());
}
#[test]
fn restart_failure_triggers_immediate_request_and_bounded_retry() {
    let (worker, rx) = start(true, 10000);
    expect(&rx, Notice::Request);
    expect(&rx, Notice::Request);
    expect(&rx, Notice::Fault(Some(Reason::RequestRejected)));
    assert_eq!(
        worker.history().last().unwrap().status.reason,
        Some(Reason::CameraFailed)
    );
}
#[test]
fn only_session_confirmation_stops_capture() {
    let (worker, rx) = start(false, 10000);
    assert_eq!(
        worker.submit(Event::AuthorizedMeeting(Duration::from_secs(60))),
        Err(WorkerError::Unauthorized)
    );
    assert_eq!(
        worker.submit(Event::AuthorizedPause(Duration::from_millis(50))),
        Err(WorkerError::Unauthorized)
    );
    worker.submit(Event::CameraFailed).unwrap();
    worker.submit(Event::InferenceFailed).unwrap();
    expect(&rx, Notice::Request);
    assert_eq!(
        worker.history().last().unwrap().status.state,
        State::LockRequested
    );
    worker.session(SessionEvent::Locked).unwrap();
    expect(&rx, Notice::Stop);
    worker.session(SessionEvent::Unlocked).unwrap();
    expect(&rx, Notice::Start);
    assert_eq!(
        worker.history().last().unwrap().status.state,
        State::Starting
    );
}

#[test]
fn failed_cover_requests_lock_through_dispatcher() {
    use fs_security::{Health, Identity, LivenessEvidence, Observation};
    struct Failed;
    impl fs_platform::shield::Shield for Failed {
        fn cover(&mut self) -> Result<(), PlatformError> {
            Err(PlatformError::Unsupported)
        }
        fn failed(&self) -> bool {
            false
        }
        fn uncover(&mut self) {
            panic!("unexpected reveal")
        }
    }
    let clock = Instant::now();
    let ms = Duration::from_millis;
    let (tx, rx) = channel();
    let hooks = || Hooks {
        notices: tx.clone(),
        fail: false,
    };
    let worker = Worker::spawn_with_shield(
        clock,
        Settings {
            profile: Profile::Balanced,
            absence: Profile::Balanced.absence(),
            startup: ms(3000),
            freshness: ms(1000),
            restore_after: Some(ms(250)),
            bystander: ms(50),
            confirmation: ms(3000),
            retry_delay: ms(100),
            attempts: 2,
            max_pause: ms(500),
            allow_unavailable_liveness: false,
        },
        hooks(),
        hooks(),
        Some(Box::new(Failed)),
    )
    .unwrap();
    expect(&rx, Notice::Start);
    let captured = clock.elapsed();
    worker
        .submit(Event::Sample {
            captured,
            sequence: 1,
            observation: Observation {
                track_id: 1,
                identity: Identity::Owner,
                quality_ok: true,
                fresh: true,
                health: Health::Healthy,
                additional_faces: 1,
                liveness: Some(LivenessEvidence {
                    captured,
                    sequence: 1,
                    track_id: 1,
                    verdict: fs_face_engine::Liveness::Live,
                }),
            },
        })
        .unwrap();
    expect(&rx, Notice::Request);
    assert_eq!(
        worker.history().last().unwrap().status.reason,
        Some(Reason::ShieldFailed)
    );
}

#[test]
fn watchdog_reports_stalled_capture_through_policy() {
    use fs_monitor::{Clock, watchdog::Watchdog};
    let (worker, rx) = start(false, 10000);
    let clock = Instant::now();
    let dog = Watchdog::new(Duration::from_millis(40), clock.now()).unwrap();
    dog.inference.beat(Duration::from_secs(3600));
    let (tx, fallback) = channel();
    let _supervisor = dog
        .spawn(clock, worker.clone(), move || tx.send(()).unwrap())
        .unwrap();
    expect(&rx, Notice::Request);
    assert_eq!(
        worker.history().last().unwrap().status.reason,
        Some(Reason::CameraFailed)
    );
    assert!(fallback.try_recv().is_err());
}

#[test]
fn watchdog_locks_directly_when_policy_thread_panics() {
    use fs_monitor::{Clock, watchdog::Watchdog};
    struct Panics;
    impl ScreenLocker for Panics {
        fn request_lock(&mut self) -> Result<(), PlatformError> {
            panic!("synthetic dispatcher failure")
        }
    }
    let (tx, rx) = channel();
    let ms = Duration::from_millis;
    let clock = Instant::now();
    let worker = Worker::spawn(
        clock,
        Settings {
            profile: Profile::Strict,
            absence: Profile::Strict.absence(),
            startup: ms(20),
            freshness: ms(200),
            restore_after: None,
            bystander: ms(100),
            confirmation: ms(100),
            retry_delay: ms(10),
            attempts: 2,
            max_pause: ms(500),
            allow_unavailable_liveness: false,
        },
        Panics,
        Hooks {
            notices: tx.clone(),
            fail: false,
        },
    )
    .unwrap();
    expect(&rx, Notice::Start);
    let dog = Watchdog::new(ms(10_000), clock.now()).unwrap();
    let _supervisor = dog
        .spawn(clock, worker.clone(), move || {
            tx.send(Notice::Request).unwrap()
        })
        .unwrap();
    expect(&rx, Notice::Request);
    assert!(!worker.running());
    assert_eq!(worker.submit(Event::Tick), Err(WorkerError::Stopped));
}

#[test]
fn watchdog_locks_directly_when_policy_thread_hangs() {
    use fs_monitor::{Clock, watchdog::Watchdog};
    use std::sync::{Mutex, mpsc::Receiver as Gate};
    struct Hangs(Mutex<Gate<()>>);
    impl ScreenLocker for Hangs {
        fn request_lock(&mut self) -> Result<(), PlatformError> {
            // Blocks until the test drops the sender.
            let _ = self.0.lock().unwrap().recv();
            Ok(())
        }
    }
    let (release, gate) = channel::<()>();
    let (tx, rx) = channel();
    let ms = Duration::from_millis;
    let clock = Instant::now();
    let worker = Worker::spawn(
        clock,
        Settings {
            profile: Profile::Strict,
            absence: Profile::Strict.absence(),
            startup: ms(20),
            freshness: ms(200),
            restore_after: None,
            bystander: ms(100),
            confirmation: ms(100),
            retry_delay: ms(10),
            attempts: 2,
            max_pause: ms(500),
            allow_unavailable_liveness: false,
        },
        Hangs(Mutex::new(gate)),
        Hooks {
            notices: tx.clone(),
            fail: false,
        },
    )
    .unwrap();
    expect(&rx, Notice::Start);
    let dog = Watchdog::new(ms(150), clock.now()).unwrap();
    dog.capture.beat(Duration::from_secs(3600));
    dog.inference.beat(Duration::from_secs(3600));
    let started = Instant::now();
    let _supervisor = dog
        .spawn(clock, worker.clone(), move || {
            tx.send(Notice::Request).unwrap()
        })
        .unwrap();
    expect(&rx, Notice::Request);
    assert!(started.elapsed() < Duration::from_secs(2));
    assert!(worker.running());
    for _ in 0..16 {
        let _ = worker.try_submit(Event::Tick);
    }
    assert_eq!(worker.try_submit(Event::Tick), Err(WorkerError::Busy));
    drop(release);
}

/// Polls a future that never waits on I/O. The fake authorizers are ready at once.
fn now<T>(f: impl std::future::Future<Output = T>) -> T {
    let mut f = std::pin::pin!(f);
    match f
        .as_mut()
        .poll(&mut std::task::Context::from_waker(std::task::Waker::noop()))
    {
        std::task::Poll::Ready(v) => v,
        std::task::Poll::Pending => panic!("fake authorizer must be ready"),
    }
}
#[test]
fn pause_needs_scoped_verification_and_a_verified_owner() {
    use fs_platform::{Authorizer, Operation};
    use std::sync::{Arc, Mutex};
    let (worker, rx) = start(false, 10000);
    let asked = Arc::new(Mutex::new(Vec::new()));
    let fake = |granted: bool| -> Authorizer {
        let asked = asked.clone();
        Arc::new(move |op| {
            asked.lock().unwrap().push(op);
            Box::pin(std::future::ready(if granted {
                Ok(())
            } else {
                Err(PlatformError::RequestFailed)
            }))
        })
    };
    let d = Duration::from_millis(200);
    assert_eq!(
        now(worker.request_pause(&fake(true), Duration::ZERO)),
        Err(WorkerError::Configuration)
    );
    assert_eq!(
        now(worker.request_pause(&fake(false), d)),
        Err(WorkerError::Unauthorized)
    );
    // Granted, but nobody has been verified yet: the policy ignores it.
    assert_eq!(now(worker.request_pause(&fake(true), d)), Ok(()));
    assert_eq!(*asked.lock().unwrap(), vec![Operation::Pause(d); 2]);
    worker.submit(Event::Tick).unwrap();
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(
        worker.history().last().unwrap().status.state,
        State::Starting
    );
    assert!(rx.try_recv().is_err());
}

#[cfg(target_os = "macos")]
#[test]
fn mac_meeting_requires_fresh_scoped_verification() {
    use fs_platform::{Authorizer, Operation};
    let (worker, _rx) = start(false, 10000);
    let denied: Authorizer = std::sync::Arc::new(|op| {
        assert_eq!(op, Operation::Meeting(Duration::from_secs(900)));
        Box::pin(std::future::ready(Err(PlatformError::RequestFailed)))
    });
    for minutes in [0, 61] {
        assert_eq!(
            now(worker.request_meeting(&denied, minutes)),
            Err(WorkerError::Configuration)
        );
    }
    assert_eq!(
        now(worker.request_meeting(&denied, 15)),
        Err(WorkerError::Unauthorized)
    );
    assert!(worker.status().unwrap().meeting_until.is_none());
}

#[cfg(target_os = "macos")]
#[test]
fn mac_worker_resumes_shield_after_meeting_and_waits_for_live_owner() {
    use fs_security::{Health, Identity, LivenessEvidence, Observation};
    use std::sync::Arc;
    struct Panels(Sender<bool>);
    impl fs_platform::shield::Shield for Panels {
        fn cover(&mut self) -> Result<(), PlatformError> {
            self.0.send(true).unwrap();
            Ok(())
        }
        fn failed(&self) -> bool {
            false
        }
        fn uncover(&mut self) {
            self.0.send(false).unwrap();
        }
    }
    let (events, rx) = channel();
    let (panels, changes) = channel();
    let hooks = || Hooks {
        notices: events.clone(),
        fail: false,
    };
    let clock = Instant::now();
    let ms = Duration::from_millis;
    let worker = Worker::spawn_with_shield(
        clock,
        Settings {
            profile: Profile::Balanced,
            absence: Profile::Balanced.absence(),
            startup: ms(3000),
            freshness: ms(1000),
            restore_after: Some(ms(100)),
            bystander: ms(50),
            confirmation: ms(3000),
            retry_delay: ms(100),
            attempts: 2,
            max_pause: ms(500),
            allow_unavailable_liveness: false,
        },
        hooks(),
        hooks(),
        Some(Box::new(Panels(panels))),
    )
    .unwrap();
    expect(&rx, Notice::Start);
    let sample = |sequence, additional_faces| {
        let captured = clock.elapsed();
        worker
            .submit(Event::Sample {
                captured,
                sequence,
                observation: Observation {
                    track_id: 8,
                    identity: Identity::Owner,
                    quality_ok: true,
                    fresh: true,
                    health: Health::Healthy,
                    additional_faces,
                    liveness: Some(LivenessEvidence {
                        captured,
                        sequence,
                        track_id: 8,
                        verdict: fs_face_engine::Liveness::Live,
                    }),
                },
            })
            .unwrap();
    };
    let authorize: fs_platform::Authorizer = Arc::new(|op| {
        assert_eq!(op, fs_platform::Operation::Meeting(Duration::from_secs(60)));
        Box::pin(std::future::ready(Ok(())))
    });
    sample(1, 0);
    now(worker.request_meeting(&authorize, 1)).unwrap();
    sample(2, 1);
    assert!(changes.recv_timeout(ms(120)).is_err());
    assert!(worker.status().unwrap().meeting_until.is_some());
    worker.submit(Event::EndMeeting).unwrap();
    sample(3, 1);
    assert!(changes.recv_timeout(ms(500)).unwrap());
    sample(4, 0);
    assert!(changes.recv_timeout(ms(130)).is_err());
    sample(5, 0);
    assert!(!changes.recv_timeout(ms(500)).unwrap());
    assert!(rx.try_recv().is_err());
}

#[cfg(target_os = "macos")]
#[test]
fn mac_sleep_stops_capture_and_wake_restarts_once() {
    let (worker, rx) = start(false, 10000);
    for _ in 0..32 {
        worker.session(SessionEvent::Suspend).unwrap();
        expect(&rx, Notice::Stop);
        worker.session(SessionEvent::Suspend).unwrap();
        worker.submit(Event::CameraFailed).unwrap();
        worker.session(SessionEvent::Resume).unwrap();
        expect(&rx, Notice::Start);
        assert_eq!(worker.status().unwrap().state, State::Starting);
    }
}

#[cfg(target_os = "macos")]
#[test]
fn mac_wake_cannot_substitute_for_unlock_or_confirm_a_request() {
    let (worker, rx) = start(false, 10000);
    worker.submit(Event::InferenceFailed).unwrap();
    expect(&rx, Notice::Request);
    for event in [
        SessionEvent::Suspend,
        SessionEvent::Resume,
        SessionEvent::Unlocked,
    ] {
        worker.session(event).unwrap();
    }
    worker.session(SessionEvent::Locked).unwrap();
    expect(&rx, Notice::Stop);
    for event in [
        SessionEvent::Locked,
        SessionEvent::Resume,
        SessionEvent::Unlocked,
    ] {
        worker.session(event).unwrap();
    }
    expect(&rx, Notice::Start);
    assert_eq!(worker.status().unwrap().state, State::Starting);
    assert_eq!(
        worker
            .history()
            .iter()
            .map(|r| r.status.state)
            .collect::<Vec<_>>(),
        [
            State::Starting,
            State::LockRequested,
            State::Locked,
            State::Starting
        ]
    );
}

#[cfg(target_os = "macos")]
#[test]
fn mac_periodic_camera_break_survives_watchdog_and_restarts_without_frames() {
    use fs_monitor::watchdog::Watchdog;
    use fs_security::{Health, Identity, LivenessEvidence, Observation};
    let clock = Instant::now();
    let ms = Duration::from_millis;
    let (tx, rx) = channel();
    let hooks = || Hooks {
        notices: tx.clone(),
        fail: false,
    };
    let worker = Worker::spawn(
        clock,
        Settings {
            profile: Profile::BalancedPeriodic,
            absence: Profile::BalancedPeriodic.absence(),
            startup: ms(10000),
            freshness: ms(1000),
            restore_after: None,
            bystander: ms(1000),
            confirmation: ms(3000),
            retry_delay: ms(500),
            attempts: 3,
            max_pause: ms(60000),
            allow_unavailable_liveness: false,
        },
        hooks(),
        hooks(),
    )
    .unwrap();
    expect(&rx, Notice::Start);
    let guard = Watchdog::new(ms(1000), clock.elapsed())
        .unwrap()
        .spawn(clock, worker.clone(), move || {
            tx.send(Notice::Request).unwrap();
        })
        .unwrap();
    let captured = clock.elapsed();
    worker
        .submit(Event::Sample {
            captured,
            sequence: 1,
            observation: Observation {
                track_id: 1,
                identity: Identity::Owner,
                quality_ok: true,
                fresh: true,
                health: Health::Healthy,
                additional_faces: 0,
                liveness: Some(LivenessEvidence {
                    captured,
                    sequence: 1,
                    track_id: 1,
                    verdict: fs_face_engine::Liveness::Live,
                }),
            },
        })
        .unwrap();
    expect(&rx, Notice::Stop);
    let due = worker.status().unwrap().next_check.unwrap();
    assert_eq!(rx.recv_timeout(ms(6500)).unwrap(), Notice::Start);
    assert!(clock.elapsed() >= due);
    assert_eq!(worker.status().unwrap().state, State::Starting);
    // A real failure to deliver frames after the restart must still lock.
    expect(&rx, Notice::Request);
    assert_eq!(worker.status().unwrap().reason, Some(Reason::CameraFailed));
    drop(guard);
}
