use Effect::*;
use Event::*;
use fs_face_engine::Liveness;
use fs_security::{Health, Identity, LivenessEvidence, Observation, State, policy::*};
use std::time::Duration as Time;

fn ms(v: u64) -> Time {
    Time::from_millis(v)
}
fn settings() -> Settings {
    Settings {
        profile: Profile::Strict,
        absence: Profile::Strict.absence(),
        startup: ms(800),
        freshness: ms(300),
        restore_after: Option::None,
        bystander: ms(150),
        confirmation: ms(200),
        retry_delay: ms(50),
        attempts: 3,
        max_pause: ms(1000),
        allow_unavailable_liveness: false,
    }
}
fn policy() -> Policy {
    Policy::start(settings(), ms(0)).unwrap()
}
fn evidence(t: u64, verdict: Liveness) -> LivenessEvidence {
    LivenessEvidence {
        captured: ms(t),
        sequence: t,
        track_id: 7,
        verdict,
    }
}
fn owner() -> Observation {
    Observation {
        identity: Identity::Owner,
        quality_ok: true,
        track_id: 7,
        liveness: Some(evidence(0, Liveness::Live)),
        additional_faces: 0,
        fresh: true,
        health: Health::Healthy,
    }
}
fn sample(t: u64, mut observation: Observation) -> Event {
    observation.liveness = observation.liveness.map(|e| evidence(t, e.verdict));
    Sample {
        captured: ms(t),
        sequence: t,
        observation,
    }
}
fn missing() -> Observation {
    Observation {
        identity: Identity::Absent,
        ..owner()
    }
}
fn verified() -> Policy {
    let mut p = policy();
    assert_eq!(p.step(ms(10), sample(10, owner())), None);
    assert_eq!(p.status().state, State::Verified);
    p
}

#[test]
fn startup_and_stall_have_independent_deadlines() {
    let mut p = policy();
    assert_eq!(p.step(ms(799), Tick), None);
    assert_eq!(p.step(ms(800), sample(800, owner())), RequestLock);
    assert_eq!(p.status().reason, Some(Reason::StartupExpired));
    let mut p = verified();
    assert_eq!(p.step(ms(310), Tick), RequestLock);
    assert_eq!(p.status().reason, Some(Reason::StaleStream));
}

#[test]
fn alternating_failures_cannot_extend_deadline() {
    for profile in [Profile::Strict, Profile::Balanced] {
        let mut p = Policy::start(
            Settings {
                profile,
                absence: profile.absence(),
                ..settings()
            },
            Time::ZERO,
        )
        .unwrap();
        p.step(ms(10), sample(10, owner()));
        p.step(ms(50), sample(50, missing()));
        let end = if matches!(profile, Profile::Strict) {
            550
        } else {
            1550
        };
        let failures = [
            Observation {
                quality_ok: false,
                ..owner()
            },
            Observation {
                identity: Identity::Ambiguous,
                ..owner()
            },
            Observation {
                liveness: Option::None,
                ..owner()
            },
        ];
        for (i, t) in (150..end).step_by(100).enumerate() {
            assert_eq!(p.step(ms(t), sample(t, failures[i % 3])), None);
            assert_eq!(p.status().state, State::Uncertain);
        }
        assert_eq!(p.step(ms(end), sample(end, owner())), RequestLock);
        assert_eq!(p.status().reason, Some(Reason::OwnerMissing));
    }
}

#[test]
fn owner_recovery_cancels_uncertainty() {
    let mut p = verified();
    for t in [50, 300] {
        p.step(ms(t), sample(t, missing()));
    }
    assert_eq!(p.step(ms(549), sample(549, owner())), None);
    assert_eq!(p.step(ms(550), Tick), None);
    assert_eq!(p.status().state, State::Verified);
}

#[test]
fn immediate_failures_are_idempotent() {
    for (event, reason) in [
        (CameraFailed, Reason::CameraFailed),
        (InferenceFailed, Reason::InferenceFailed),
        (
            sample(
                20,
                Observation {
                    identity: Identity::Unknown,
                    ..owner()
                },
            ),
            Reason::Replacement,
        ),
        (
            sample(
                20,
                Observation {
                    liveness: Some(evidence(20, Liveness::Spoof)),
                    ..owner()
                },
            ),
            Reason::Spoof,
        ),
        (
            sample(
                20,
                Observation {
                    fresh: false,
                    ..owner()
                },
            ),
            Reason::StaleStream,
        ),
        (
            sample(
                20,
                Observation {
                    health: Health::CaptureFailed,
                    ..owner()
                },
            ),
            Reason::CameraFailed,
        ),
        (
            sample(
                20,
                Observation {
                    health: Health::InferenceFailed,
                    ..owner()
                },
            ),
            Reason::InferenceFailed,
        ),
        (sample(10, owner()), Reason::StaleStream),
        (sample(21, owner()), Reason::StaleStream),
    ] {
        let mut p = verified();
        assert_eq!(p.step(ms(20), event), RequestLock);
        assert_eq!(p.status().reason, Some(reason));
        for e in [
            CameraFailed,
            Resume,
            SessionUnlocked,
            sample(21, owner()),
            AuthorizedPause(ms(1)),
        ] {
            assert_eq!(p.step(ms(21), e), None);
        }
        assert_eq!(p.status().attempts, 1);
        assert_eq!(p.status().state, State::LockRequested);
    }
}

#[test]
fn delayed_evidence_and_clock_regression_fail_closed() {
    let mut p = policy();
    assert_eq!(p.step(ms(400), sample(20, owner())), RequestLock);
    let mut p = verified();
    assert_eq!(p.step(ms(9), Tick), RequestLock);
    assert_eq!(p.status().reason, Some(Reason::ClockRegression));
}

#[test]
fn bystander_requires_confirmation() {
    let mut p = verified();
    let extra = Observation {
        additional_faces: 1,
        ..owner()
    };
    p.step(ms(20), sample(20, extra));
    p.step(ms(169), sample(169, owner()));
    assert_eq!(p.step(ms(170), Tick), None);
    p.step(ms(180), sample(180, extra));
    p.step(ms(250), sample(250, extra));
    assert_eq!(p.step(ms(330), Tick), RequestLock);
    assert_eq!(p.status().reason, Some(Reason::AdditionalFace));
}

#[test]
fn only_confirmation_stops_capture_and_unlock_requires_new_evidence() {
    let mut p = verified();
    assert_eq!(p.step(ms(20), CameraFailed), RequestLock);
    assert_eq!(p.step(ms(60), SessionLocked), StopCapture);
    for e in [SessionLocked, CameraFailed, Resume, Tick] {
        assert_eq!(p.step(ms(600), e), None)
    }
    assert_eq!(p.status().state, State::Locked);
    assert_eq!(p.step(ms(601), SessionUnlocked), RestartCapture);
    assert_eq!(p.status().state, State::Starting);
    assert_eq!(p.step(ms(610), sample(600, owner())), RequestLock);
}

#[test]
fn confirmation_timeout_exhausts_budget_and_late_confirmation_is_accepted() {
    let mut p = verified();
    p.step(ms(20), CameraFailed);
    for t in [220, 420] {
        assert_eq!(p.step(ms(t), Tick), RequestLock)
    }
    assert_eq!(p.step(ms(620), Tick), CriticalFault);
    assert_eq!(p.status().state, State::Fault);
    assert_eq!(p.status().last_failure, Some(Reason::ConfirmationTimeout));
    assert_eq!(p.step(ms(900), Resume), None);
    assert_eq!(p.step(ms(901), SessionLocked), StopCapture);
}

#[test]
fn rejections_back_off_and_stop() {
    let mut p = verified();
    p.step(ms(20), InferenceFailed);
    for t in [70, 120] {
        assert_eq!(p.rejected(), None);
        assert_eq!(p.step(ms(t - 1), Tick), None);
        assert_eq!(p.step(ms(t), Tick), RequestLock);
    }
    assert_eq!(p.rejected(), CriticalFault);
    assert_eq!(p.status().attempts, 3);
    assert_eq!(p.status().last_failure, Some(Reason::RequestRejected));
    assert_eq!(p.step(ms(10000), Tick), None);
}

#[test]
fn suspend_resume_and_pause_expiry_invalidate_trust() {
    let mut p = verified();
    p.step(ms(20), Suspend);
    assert!(p.next_deadline().is_none());
    assert_eq!(p.step(ms(10000), Resume), RestartCapture);
    assert_eq!(p.status().state, State::Starting);
    assert_eq!(p.step(ms(10001), sample(10001, owner())), None);
    for d in [0, 1001] {
        p.step(ms(10002), AuthorizedPause(ms(d)));
        assert_eq!(p.status().state, State::Verified);
    }
    assert_eq!(p.step(ms(10003), AuthorizedPause(ms(500))), StopCapture);
    assert_eq!(p.status().pause_until, Some(ms(10503)));
    assert_eq!(p.status().pause_remaining(ms(10103)), Some(ms(400)));
    assert_eq!(p.next_deadline(), Some(ms(10503)));
    p.step(ms(10400), AuthorizedPause(ms(1000)));
    assert_eq!(p.status().pause_until, Some(ms(10503)));
    // Samples and failures while paused are ignored: the camera is off.
    assert_eq!(p.step(ms(10450), CameraFailed), None);
    assert_eq!(p.status().state, State::Paused);
    assert_eq!(p.step(ms(10503), Tick), RestartCapture);
    assert_eq!(p.status().pause_until, Option::None);
    assert_eq!(p.step(ms(11303), Tick), RequestLock);
}

#[test]
fn ending_a_pause_early_requires_new_evidence() {
    let mut p = verified();
    assert_eq!(p.step(ms(20), EndPause), None);
    assert_eq!(p.status().state, State::Verified);
    assert_eq!(p.step(ms(30), AuthorizedPause(ms(1000))), StopCapture);
    assert_eq!(p.step(ms(100), EndPause), RestartCapture);
    assert_eq!(p.status().state, State::Starting);
    assert_eq!(p.status().pause_until, Option::None);
    // A pause cannot be ended early while the machine sleeps.
    p.step(ms(110), sample(110, owner()));
    p.step(ms(120), AuthorizedPause(ms(1000)));
    p.step(ms(130), Suspend);
    assert_eq!(p.step(ms(140), EndPause), None);
    assert_eq!(p.step(ms(150), Resume), RestartCapture);
}

#[test]
fn invalid_settings_are_rejected() {
    let config = settings();
    for invalid in [
        Settings {
            attempts: 0,
            ..config
        },
        Settings {
            confirmation: Time::ZERO,
            ..config
        },
        Settings {
            freshness: ms(501),
            ..config
        },
    ] {
        assert!(Policy::start(invalid, Time::ZERO).is_none());
    }
}

#[test]
fn pending_bystander_cannot_be_paused_and_clears_on_absence() {
    let mut p = verified();
    p.step(
        ms(20),
        sample(
            20,
            Observation {
                additional_faces: 1,
                ..owner()
            },
        ),
    );
    p.step(ms(21), AuthorizedPause(ms(500)));
    assert_eq!(p.status().state, State::Verified);
    p.step(ms(50), sample(50, missing()));
    assert_eq!(p.step(ms(170), Tick), None);
    assert_eq!(p.status().state, State::Uncertain);
}

#[test]
fn stale_or_cross_track_liveness_never_restores_trust() {
    let mut p = verified();
    for (t, signal) in [
        (20, Some(evidence(10, Liveness::Live))),
        (
            120,
            Some(LivenessEvidence {
                track_id: 8,
                ..evidence(120, Liveness::Live)
            }),
        ),
        (
            220,
            Some(LivenessEvidence {
                sequence: 219,
                ..evidence(220, Liveness::Live)
            }),
        ),
        (320, Option::None),
        (420, Some(evidence(420, Liveness::Unavailable))),
    ] {
        let observation = Observation {
            liveness: signal,
            ..owner()
        };
        assert_eq!(
            p.step(
                ms(t),
                Sample {
                    captured: ms(t),
                    sequence: t,
                    observation
                }
            ),
            None
        );
        assert_eq!(p.status().state, State::Uncertain);
    }
    assert_eq!(p.step(ms(520), Tick), RequestLock);
    assert_eq!(p.status().reason, Some(Reason::OwnerMissing));
}

#[test]
fn liveness_engine_failure_removes_prior_evidence_and_requests_lock() {
    use fs_face_engine::{EngineError, Face, MockEngine};
    let mut p = verified();
    let mut obs = owner();
    let mut failed = MockEngine {
        faces: Ok(vec![]),
        embedding: Err(EngineError::Unavailable),
        liveness: Err(EngineError::InvalidOutput),
    };
    let frame = fs_camera::Frame {
        width: 1,
        height: 1,
        pixels: vec![0; 3],
        format: fs_camera::PixelFormat::Rgb8,
        captured_at: ms(50),
        sequence: 50,
    };
    let face = Face {
        bounds_xywh: [0., 0., 1., 1.],
        confidence: 1.,
        landmarks: [[0.; 2]; 5],
    };
    obs.assess_track(&frame, &[face.clone(), face.clone(), face], 1, &mut failed);
    assert_eq!(obs.additional_faces, 2);
    assert!(obs.liveness.is_none());
    assert_eq!(p.step(ms(50), sample(50, obs)), RequestLock);
    assert_eq!(p.status().reason, Some(Reason::InferenceFailed));
}

fn shield_policy() -> Policy {
    let mut p = Policy::start(
        Settings {
            profile: Profile::Balanced,
            absence: Profile::Balanced.absence(),
            restore_after: Some(ms(200)),
            ..settings()
        },
        Time::ZERO,
    )
    .unwrap();
    p.step(ms(10), sample(10, owner()));
    p
}
fn extra(t: u64) -> Event {
    sample(
        t,
        Observation {
            additional_faces: 2,
            ..owner()
        },
    )
}
fn covered() -> Policy {
    let mut p = shield_policy();
    p.step(ms(20), extra(20));
    assert_eq!(p.step(ms(170), Tick), Cover);
    assert_eq!(p.status().state, State::Shielded);
    p
}
#[test]
fn covers_survive_uncertainty_and_require_stable_fresh_owner() {
    let mut p = covered();
    assert_eq!(p.step(ms(190), sample(190, owner())), None);
    p.step(ms(220), extra(220));
    p.step(ms(250), sample(250, owner()));
    p.step(ms(390), sample(390, missing()));
    assert!(p.status().covered);
    assert_eq!(p.status().state, State::Uncertain);
    p.step(ms(410), sample(410, owner()));
    assert_eq!(p.step(ms(610), Tick), None);
    assert_eq!(p.step(ms(615), sample(615, owner())), Uncover);
    assert!(!p.status().covered);
    assert_eq!(p.status().state, State::Verified);
}
#[test]
fn cover_failure_and_strict_mode_use_lock() {
    let mut p = covered();
    assert_eq!(p.step(ms(180), ShieldFailed), RequestLock);
    assert_eq!(p.status().reason, Some(Reason::ShieldFailed));
    let mut strict = Policy::start(
        Settings {
            restore_after: Some(ms(200)),
            ..settings()
        },
        Time::ZERO,
    )
    .unwrap();
    strict.step(ms(10), sample(10, owner()));
    strict.step(ms(15), AuthorizedMeeting(ms(500)));
    assert!(strict.status().meeting_until.is_none());
    strict.step(ms(20), extra(20));
    assert_eq!(strict.step(ms(170), Tick), RequestLock);
}
#[test]
fn meeting_does_not_disable_owner_deadlines() {
    let mut p = shield_policy();
    p.step(ms(20), AuthorizedMeeting(ms(5000)));
    p.step(ms(30), extra(30));
    assert_eq!(p.step(ms(180), extra(180)), None);
    for t in (200..1700).step_by(100) {
        assert_eq!(p.step(ms(t), sample(t, missing())), None);
    }
    assert_eq!(p.step(ms(1700), Tick), RequestLock);
    assert_eq!(p.status().reason, Some(Reason::OwnerMissing));
    assert!(p.status().meeting_until.is_none());
}
#[test]
fn meeting_cannot_extend_itself_and_resumes_confirmation() {
    let mut p = shield_policy();
    p.step(ms(11), AuthorizedMeeting(MAX_MEETING + ms(1)));
    assert!(p.status().meeting_until.is_none());
    p.step(ms(20), AuthorizedMeeting(ms(400)));
    p.step(ms(100), extra(100));
    p.step(ms(110), AuthorizedMeeting(ms(800)));
    assert_eq!(p.status().meeting_until, Some(ms(420)));
    assert_eq!(p.step(ms(310), extra(310)), None);
    assert_eq!(p.step(ms(420), extra(420)), None);
    assert_eq!(p.step(ms(570), Tick), Cover);
}
#[test]
fn owner_loss_while_covered_and_unlock_do_not_reveal_windows() {
    let mut p = covered();
    for t in (200..1700).step_by(100) {
        p.step(ms(t), sample(t, missing()));
    }
    assert_eq!(p.step(ms(1700), Tick), RequestLock);
    assert_eq!(p.step(ms(1800), SessionLocked), StopCapture);
    assert_eq!(p.step(ms(2000), SessionUnlocked), RestartCapture);
    assert!(p.status().covered);
    p.step(ms(2020), sample(2020, owner()));
    assert_eq!(p.step(ms(2220), sample(2220, owner())), Uncover);
}
#[test]
fn development_liveness_accepts_only_unavailable() {
    let dev = Settings {
        allow_unavailable_liveness: true,
        ..settings()
    };
    let unavailable = Observation {
        liveness: Option::None,
        ..owner()
    };
    // Without the flag, missing liveness never verifies.
    let mut p = policy();
    assert_eq!(p.step(ms(10), sample(10, unavailable)), None);
    assert_eq!(p.status().state, State::Uncertain);

    let mut p = Policy::start(dev, ms(0)).unwrap();
    assert_eq!(p.step(ms(10), sample(10, unavailable)), None);
    assert_eq!(p.status().state, State::Verified);
    // Evidence for another frame is still discarded, not trusted.
    let mut stale = owner();
    stale.liveness = Some(evidence(5, Liveness::Live));
    let event = Sample {
        captured: ms(20),
        sequence: 20,
        observation: stale,
    };
    assert_eq!(p.step(ms(20), event), None);
    assert_eq!(p.status().state, State::Verified);
    // A confirmed spoof still locks.
    let spoof = Observation {
        liveness: Some(evidence(0, Liveness::Spoof)),
        ..owner()
    };
    assert_eq!(p.step(ms(30), sample(30, spoof)), RequestLock);
    assert_eq!(p.status().reason, Some(Reason::Spoof));
    // An unknown face with good quality is still a replacement.
    let mut p = Policy::start(dev, ms(0)).unwrap();
    let stranger = Observation {
        identity: Identity::Unknown,
        ..unavailable
    };
    assert_eq!(p.step(ms(10), sample(10, stranger)), RequestLock);
    assert_eq!(p.status().reason, Some(Reason::Replacement));
}

#[cfg(target_os = "macos")]
#[test]
fn mac_meeting_keeps_spoof_camera_and_identity_checks_and_can_end_early() {
    let meeting = || {
        let mut p = shield_policy();
        p.step(ms(20), AuthorizedMeeting(ms(4000)));
        assert!(p.status().meeting_until.is_some());
        p
    };
    let mut spoof = owner();
    spoof.liveness = Some(evidence(30, Liveness::Spoof));
    let mut stranger = owner();
    stranger.identity = Identity::Unknown;
    for (event, reason) in [
        (CameraFailed, Reason::CameraFailed),
        (sample(30, spoof), Reason::Spoof),
        (sample(30, stranger), Reason::Replacement),
    ] {
        let mut p = meeting();
        assert_eq!(p.step(ms(30), event), RequestLock);
        assert_eq!(p.status().reason, Some(reason));
        assert!(p.status().meeting_until.is_none());
    }
    let mut p = meeting();
    p.step(ms(30), extra(30));
    p.step(ms(40), EndMeeting);
    assert!(p.status().meeting_until.is_none());
    p.step(ms(50), extra(50));
    assert_eq!(p.step(ms(200), Tick), Cover);
}

fn periodic() -> Policy {
    Policy::start(
        Settings {
            profile: Profile::BalancedPeriodic,
            absence: Profile::BalancedPeriodic.absence(),
            startup: ms(10000),
            freshness: ms(1000),
            restore_after: Some(ms(200)),
            ..settings()
        },
        ms(0),
    )
    .unwrap()
}

#[test]
fn balanced_break_restarts_after_five_seconds_and_preserves_absence_deadline() {
    let mut p = periodic();
    assert_eq!(p.step(ms(10), sample(10, owner())), StopCapture);
    assert_eq!(p.next_deadline(), Some(ms(5010)));
    assert_eq!(p.step(ms(40), sample(40, owner())), None);
    assert_eq!(p.step(ms(5009), Tick), None);
    assert_eq!(p.step(ms(5010), Tick), RestartCapture);
    assert_eq!(p.status().state, State::Starting);
    assert_eq!(p.status().next_check, Option::None);
    for t in [5100, 5700, 6300] {
        assert_eq!(p.step(ms(t), sample(t, missing())), None);
        assert_eq!(p.status().state, State::Uncertain);
    }
    assert_eq!(p.step(ms(6599), Tick), None);
    assert_eq!(p.step(ms(6600), Tick), RequestLock);
    assert_eq!(p.status().reason, Some(Reason::OwnerMissing));
}

#[test]
fn balanced_break_requires_live_owner_alone_and_stops_for_meetings() {
    let mut p = periodic();
    let mut guest = owner();
    guest.additional_faces = 1;
    assert_eq!(p.step(ms(10), sample(10, guest)), None);
    assert_eq!(p.status().next_check, Option::None);
    assert_eq!(p.step(ms(160), Tick), Cover);
    assert_eq!(p.step(ms(200), sample(200, owner())), None);
    assert_eq!(p.step(ms(400), sample(400, owner())), Uncover);
    assert_eq!(p.step(ms(410), sample(410, owner())), StopCapture);
    assert_eq!(p.step(ms(500), AuthorizedMeeting(ms(600))), RestartCapture);
    assert_eq!(p.step(ms(600), sample(600, owner())), None);
    assert_eq!(p.status().meeting_until, Some(ms(1100)));
    assert_eq!(p.step(ms(1100), sample(1100, owner())), StopCapture);
    assert_eq!(p.step(ms(1110), AuthorizedPause(ms(800))), StopCapture);
    assert_eq!(p.status().next_check, Option::None);
    assert_eq!(p.step(ms(1910), Tick), RestartCapture);
    let mut uncertain = owner();
    uncertain.liveness = Option::None;
    assert_eq!(p.step(ms(1920), sample(1920, uncertain)), None);
    assert_eq!(p.status().next_check, Option::None);
}

#[test]
fn balanced_break_cannot_survive_session_changes_or_camera_failure() {
    let mut p = periodic();
    for t in [10, 1010, 2010] {
        assert_eq!(p.step(ms(t), sample(t, owner())), StopCapture);
        assert_eq!(p.step(ms(t + 1), SessionLocked), StopCapture);
        assert_eq!(p.next_deadline(), Option::None);
        assert_eq!(p.step(ms(t + 2), SessionUnlocked), RestartCapture);
    }
    assert_eq!(p.step(ms(3010), sample(3010, owner())), StopCapture);
    p.step(ms(3100), Suspend);
    assert_eq!(p.step(ms(8100), Tick), None);
    assert_eq!(p.step(ms(8200), Resume), RestartCapture);
    assert_eq!(p.step(ms(8210), CameraFailed), RequestLock);
}

#[test]
fn owner_chosen_delay_is_bounded_and_honored() {
    for absence in [ms(400), ms(60_001)] {
        let config = Settings {
            absence,
            ..settings()
        };
        assert!(Policy::start(config, ms(0)).is_none());
    }
    // Freshness may never exceed the delay.
    let stale = Settings {
        absence: ms(500),
        freshness: ms(600),
        ..settings()
    };
    assert!(Policy::start(stale, ms(0)).is_none());

    let mut p = Policy::start(
        Settings {
            absence: ms(3000),
            ..settings()
        },
        ms(0),
    )
    .unwrap();
    assert_eq!(p.step(ms(10), sample(10, owner())), None);
    // The owner leaves at 100 ms; frames keep arriving with nobody in view.
    for t in (100..3100).step_by(100) {
        assert_eq!(
            p.step(ms(t), sample(t, missing())),
            None,
            "locked early at {t} ms"
        );
    }
    assert_eq!(p.step(ms(3100), sample(3100, missing())), RequestLock);
    assert_eq!(p.status().reason, Some(Reason::OwnerMissing));
}
