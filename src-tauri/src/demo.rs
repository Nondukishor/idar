//! This simulation has no native locker or camera dependency.
use fs_face_engine::Liveness;
use fs_platform::{MockLocker, ScreenLocker};
use fs_security::{
    Health, Identity, LivenessEvidence, Observation, State,
    policy::{Effect, Event, Policy, Profile, Settings},
};
use fs_storage::desktop::Profile as Preference;
use std::time::Duration;

pub fn run(preference: Preference) -> super::Reply<u64> {
    let profile = match preference {
        Preference::Strict => Profile::Strict,
        Preference::Balanced => Profile::Balanced,
    };
    let ms = Duration::from_millis;
    let settings = Settings {
        profile,
        startup: ms(1000),
        freshness: ms(250),
        restore_after: None,
        bystander: ms(200),
        confirmation: ms(500),
        retry_delay: ms(100),
        attempts: 2,
        max_pause: ms(60000),
    };
    let failure = "The simulated lock sequence did not complete.";
    let mut policy = Policy::start(settings, Duration::ZERO).ok_or(failure)?;
    let mut locker = MockLocker::default();
    let delay = profile.absence().as_millis() as u64;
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
    assert_eq!(run(Preference::Strict), Ok(500));
    assert_eq!(run(Preference::Balanced), Ok(1500));
}
