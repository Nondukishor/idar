//! This simulation has no native locker or camera dependency.
use fs_face_engine::Liveness;
use fs_platform::{MockLocker, ScreenLocker};
use fs_security::{
    Health, Identity, LivenessEvidence, Observation, State,
    policy::{Effect, Event, Policy, Profile, Settings},
};
use fs_storage::desktop::Profile as Preference;
use std::time::Duration;

/// Simulates leaving with the owner's lock delay, or the profile default.
pub fn run(preference: Preference, delay_ms: Option<u32>) -> super::Reply<u64> {
    let profile = match preference {
        Preference::Strict => Profile::Strict,
        Preference::Balanced => Profile::Balanced,
    };
    let ms = Duration::from_millis;
    let absence = delay_ms.map_or(profile.absence(), |d| ms(d.into()));
    let settings = Settings {
        profile,
        absence,
        startup: ms(1000),
        freshness: ms(250),
        restore_after: None,
        bystander: ms(200),
        confirmation: ms(500),
        retry_delay: ms(100),
        attempts: 2,
        max_pause: ms(60000),
        allow_unavailable_liveness: false,
    };
    let failure = "The simulated lock sequence did not complete.";
    let mut policy = Policy::start(settings, Duration::ZERO).ok_or(failure)?;
    let mut locker = MockLocker::default();
    let delay = absence.as_millis() as u64;
    for t in (0..=delay + 100).step_by(100) {
        let observation = Observation {
            identity: if t == 0 {
                Identity::Owner
            } else {
                Identity::Absent
            },
            quality_ok: true,
            track_id: 1,
            liveness: (t == 0).then_some(LivenessEvidence {
                captured: ms(t),
                sequence: t,
                track_id: 1,
                verdict: Liveness::Live,
            }),
            additional_faces: 0,
            fresh: true,
            health: Health::Healthy,
        };
        let effect = policy.step(
            ms(t),
            Event::Sample {
                captured: ms(t),
                sequence: t,
                observation,
            },
        );
        if t == 0 && policy.status().state != State::Verified {
            return Err(failure);
        }
        if effect == Effect::RequestLock {
            if t != delay + 100 {
                return Err(failure);
            }
            locker.request_lock().map_err(|_| failure)?;
        }
    }
    if locker.requests != 1
        || policy.step(ms(delay + 101), Event::SessionLocked) != Effect::StopCapture
    {
        return Err(failure);
    }
    Ok(delay)
}

#[test]
fn both_profiles_use_simulated_time() {
    assert_eq!(run(Preference::Strict, None), Ok(500));
    assert_eq!(run(Preference::Balanced, None), Ok(1500));
    assert_eq!(run(Preference::Balanced, Some(10_000)), Ok(10_000));
    assert_eq!(run(Preference::Strict, Some(60_000)), Ok(60_000));
}

pub fn shield(local: &super::Snapshot, meeting: Duration) -> super::Reply<&'static str> {
    let ms = Duration::from_millis;
    let confirm = u64::from(local.shield.confirm_ms);
    let restore = u64::from(local.shield.restore_ms);
    let profile = if local.profile == Preference::Strict {
        Profile::Strict
    } else {
        Profile::Balanced
    };
    let settings = Settings {
        profile,
        absence: profile.absence(),
        startup: ms(1000),
        freshness: ms(250),
        bystander: ms(confirm),
        restore_after: (!local.shield.apps.is_empty()).then_some(ms(restore)),
        confirmation: ms(500),
        retry_delay: ms(100),
        attempts: 2,
        max_pause: ms(60000),
        allow_unavailable_liveness: false,
    };
    let error = "The bystander simulation did not complete.";
    let mut policy = Policy::start(settings, Duration::ZERO).ok_or(error)?;
    let mut covered = false;
    for t in (0..=confirm + restore + 400).step_by(50) {
        let observation = Observation {
            identity: Identity::Owner,
            quality_ok: true,
            track_id: 1,
            fresh: true,
            health: Health::Healthy,
            additional_faces: u32::from(t > 0 && t <= confirm + 100),
            liveness: Some(LivenessEvidence {
                captured: ms(t),
                sequence: t,
                track_id: 1,
                verdict: Liveness::Live,
            }),
        };
        match policy.step(
            ms(t),
            Event::Sample {
                captured: ms(t),
                sequence: t,
                observation,
            },
        ) {
            Effect::Cover => covered = true,
            Effect::Uncover if covered => {
                return Ok("Simulation passed. Covers lifted after stable owner verification.");
            }
            Effect::RequestLock => {
                return Ok("Simulation requested a lock. No Windows action was taken.");
            }
            _ => {}
        }
        if t == 0 && !meeting.is_zero() {
            policy.step(ms(0), Event::AuthorizedMeeting(meeting));
            if policy.status().meeting_until.is_none() {
                return Err(error);
            }
        }
    }
    if !meeting.is_zero() && !covered {
        Ok("Simulation finished without a cover during the meeting scenario.")
    } else {
        Err(error)
    }
}

#[test]
fn bystander_scenarios() {
    let mut local = super::Snapshot::default();
    assert!(shield(&local, Duration::ZERO).unwrap().contains("lock"));
    local.shield.apps.push("synthetic.exe".into());
    assert!(shield(&local, Duration::ZERO).unwrap().contains("lifted"));
    assert!(
        shield(&local, Duration::from_secs(60))
            .unwrap()
            .contains("meeting")
    );
    local.profile = Preference::Strict;
    assert!(shield(&local, Duration::ZERO).unwrap().contains("lock"));
}
