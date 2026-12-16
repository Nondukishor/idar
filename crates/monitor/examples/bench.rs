//! Phase 7 benchmark. Uses synthetic observations and a counting locker: it
//! never opens a camera or locks the session. Optional YuNet timing runs only
//! when FS_RUNTIME and FS_MODEL name trusted local files (see docs/phase1.md).
use fs_monitor::{
    CaptureUnavailable, Clock, Lifecycle, Worker,
    cadence::{Cadence, Rates, Work},
};
use fs_platform::{PlatformError, ScreenLocker};
use fs_security::{
    Health, Identity, LivenessEvidence, Observation, State,
    policy::{Event, Policy, Profile, Settings, Status},
};
use std::{
    sync::mpsc::{Sender, channel},
    time::{Duration, Instant},
};

struct Locker(Sender<Instant>);
impl ScreenLocker for Locker {
    fn request_lock(&mut self) -> Result<(), PlatformError> {
        let _ = self.0.send(Instant::now());
        Ok(())
    }
}
struct Quiet;
impl Lifecycle for Quiet {
    fn restart_capture(&mut self) -> Result<(), CaptureUnavailable> {
        Ok(())
    }
    fn stop_capture(&mut self) {}
    fn critical_fault(&mut self, _: Status) {}
}

fn settings(profile: Profile) -> Settings {
    let ms = Duration::from_millis;
    Settings {
        profile,
        absence: profile.absence(),
        startup: ms(3000),
        freshness: ms(400),
        restore_after: None,
        bystander: ms(300),
        confirmation: ms(3000),
        retry_delay: ms(100),
        attempts: 2,
        max_pause: ms(60_000),
        allow_unavailable_liveness: false,
    }
}
fn observation(captured: Duration, seq: u64, identity: Identity) -> Event {
    Event::Sample {
        captured,
        sequence: seq,
        observation: Observation {
            track_id: 1,
            identity,
            quality_ok: true,
            fresh: true,
            health: Health::Healthy,
            additional_faces: 0,
            liveness: Some(LivenessEvidence {
                captured,
                sequence: seq,
                track_id: 1,
                verdict: fs_face_engine::Liveness::Live,
            }),
        },
    }
}
/// Percentiles in `scale` units per second (1e3 for ms, 1e6 for µs).
fn percentiles(mut v: Vec<Duration>, scale: f64) -> String {
    v.sort();
    let at = |p: f64| v[((v.len() as f64 - 1.0) * p).round() as usize].as_secs_f64() * scale;
    format!(
        "{:.3} | {:.3} | {:.3} | {:.3}",
        at(0.5),
        at(0.95),
        at(0.99),
        at(1.0)
    )
}
/// Full and detection-only passes, and the largest gap between full passes.
fn simulate(rates: Rates, status: &Status, frames: u64) -> (u32, u32, Duration) {
    let mut cadence = Cadence::new(rates, Duration::from_millis(500)).unwrap();
    let (mut full, mut detect, mut max_gap, mut last) = (0, 0, Duration::ZERO, None);
    for i in 0..frames {
        let t = Duration::from_micros(i * 66_667);
        match cadence.plan(t, status) {
            Work::Full => {
                full += 1;
                if let Some(prev) = last {
                    max_gap = max_gap.max(t - prev);
                }
                last = Some(t);
            }
            Work::Detect => detect += 1,
            Work::Skip => {}
        }
    }
    (full, detect, max_gap)
}

/// Time from the first failing frame's capture to the locker call, through the
/// real policy thread. Includes the configured absence window.
fn lock_latency(profile: Profile, identity: Identity, runs: usize) -> Vec<(Duration, Duration)> {
    (0..runs)
        .map(|_| {
            let clock = Instant::now();
            let (tx, rx) = channel();
            let worker = Worker::spawn(clock, settings(profile), Locker(tx), Quiet).unwrap();
            let mut seq = 0;
            for _ in 0..3 {
                seq += 1;
                worker
                    .submit(observation(clock.now(), seq, Identity::Owner))
                    .unwrap();
                std::thread::sleep(Duration::from_millis(5));
            }
            // Keep a 15 FPS stream of the failing observation, as live capture would.
            let captured = clock.now();
            loop {
                seq += 1;
                assert!(
                    clock.now() - captured < Duration::from_secs(5),
                    "missing request"
                );
                worker
                    .submit(observation(
                        if seq == 4 { captured } else { clock.now() },
                        seq,
                        identity,
                    ))
                    .unwrap();
                if let Ok(requested) = rx.recv_timeout(Duration::from_micros(66_667)) {
                    let request = requested.duration_since(clock);
                    let decision = worker
                        .history()
                        .into_iter()
                        .find(|r| r.status.state == State::LockRequested)
                        .expect("missing decision");
                    let due = if identity == Identity::Absent {
                        captured + profile.absence()
                    } else {
                        captured
                    };
                    assert!(decision.at >= due, "early lock decision");
                    break (decision.at - due, request - decision.at);
                }
            }
        })
        .collect()
}

fn main() {
    println!("| Measurement | p50 ms | p95 ms | p99 ms | max ms |\n|---|---:|---:|---:|---:|");
    for (name, profile, identity, runs) in [
        (
            "Replacement to lock request",
            Profile::Strict,
            Identity::Unknown,
            200,
        ),
        (
            "Strict absence to lock request",
            Profile::Strict,
            Identity::Absent,
            40,
        ),
        (
            "Balanced absence to lock request",
            Profile::Balanced,
            Identity::Absent,
            20,
        ),
    ] {
        let samples = lock_latency(profile, identity, runs);
        let window = if identity == Identity::Absent {
            profile.absence()
        } else {
            Duration::ZERO
        };
        for (label, times) in [
            (
                name,
                samples
                    .iter()
                    .map(|(late, dispatch)| window + *late + *dispatch)
                    .collect(),
            ),
            ("Due to policy step", samples.iter().map(|s| s.0).collect()),
            (
                "Policy step to locker",
                samples.iter().map(|s| s.1).collect(),
            ),
        ] {
            println!("| {label} | {} |", percentiles(times, 1e3));
        }
    }

    // Policy step cost, single thread, no I/O.
    let mut policy = Policy::start(settings(Profile::Strict), Duration::ZERO).unwrap();
    let mut steps = Vec::with_capacity(100_000);
    for i in 1..=100_000u64 {
        let t = Duration::from_micros(i * 66_000);
        let start = Instant::now();
        policy.step(t, observation(t, i, Identity::Owner));
        steps.push(start.elapsed());
    }
    println!(
        "\n| Policy step, owner sample | p50 µs | p95 µs | p99 µs | max µs |\n|---|---:|---:|---:|---:|\n| 100000 steps | {} |",
        percentiles(steps, 1e6)
    );

    // Work saved by adaptive cadence over a verified 10 minute session at 15 FPS.
    let verified = Status {
        state: State::Verified,
        reason: None,
        last_failure: None,
        attempts: 0,
        pause_until: None,
        next_check: None,
        meeting_until: None,
        covered: false,
    };
    let frames = 15 * 600;
    let fixed = Rates {
        relaxed: Rates::DEFAULT.fast,
        ..Rates::DEFAULT
    };
    for (name, rates) in [("Fixed fast rate", fixed), ("Adaptive", Rates::DEFAULT)] {
        let (full, detect, gap) = simulate(rates, &verified, frames);
        println!(
            "\n{name}, verified owner, {frames} frames at 15 FPS: {full} full passes ({:.1}/s), \
             {detect} detection-only passes, max full gap {} ms.",
            f64::from(full) / 600.0,
            gap.as_millis()
        );
    }

    if let (Some(runtime), Some(model)) =
        (std::env::var_os("FS_RUNTIME"), std::env::var_os("FS_MODEL"))
    {
        use fs_face_engine::{FaceDetector, yunet::YuNet};
        let mut yunet = YuNet::load(runtime.as_ref(), model.as_ref(), 0.5).expect("YuNet load");
        let frame = fs_camera::Frame {
            captured_at: Duration::ZERO,
            sequence: 1,
            width: 640,
            height: 480,
            format: fs_camera::PixelFormat::Bgr8,
            pixels: vec![128; 640 * 480 * 3],
        };
        let times = (0..200)
            .map(|_| {
                let s = Instant::now();
                yunet.detect(&frame).expect("detect");
                s.elapsed()
            })
            .collect();
        println!(
            "\n| YuNet 640x480 blank frame | {} | (ms)",
            percentiles(times, 1e3)
        );
    } else {
        println!("\nYuNet timing skipped: FS_RUNTIME and FS_MODEL not set.");
    }
}
