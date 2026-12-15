//! Finite diagnostic only. Never stores frames or invokes OS locking.
use fs_camera::{
    native::{Device, devices},
    spawn_capture,
};
use fs_face_engine::{FaceDetector, yunet::YuNet};
use std::{
    env,
    path::PathBuf,
    time::{Duration, Instant},
};

fn main() -> Result<(), String> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    if args.len() == 1 && args[0] == "--list" {
        for (id, name) in devices().map_err(|e| format!("{e:?}"))? {
            println!("{id} {name}");
        }
        return Ok(());
    }
    if args.len() != 4 || args[0] != "--allow-camera" {
        return Err("Use --list or --allow-camera DEVICE_ID ABSOLUTE_RUNTIME_PATH MODEL_PATH for 100 frames".into());
    }
    // Device IDs are Display types on Windows and plain strings on macOS.
    #[allow(clippy::cmp_owned)]
    let (id, _) = devices()
        .map_err(|e| format!("{e:?}"))?
        .into_iter()
        .find(|(id, _)| id.to_string() == args[1].to_string_lossy())
        .ok_or("Unknown camera")?;
    let mut detector = YuNet::load(&PathBuf::from(&args[2]), &PathBuf::from(&args[3]), 0.9)
        .map_err(|e| format!("Detector: {e:?}"))?;
    eprintln!("Camera active for 100 samples. Ctrl+C to stop.");
    let mut stream =
        spawn_capture(move |origin| Device::open(id, origin)).map_err(|e| format!("{e:?}"))?;
    let mut delivery = Vec::new();
    let mut total = Vec::new();
    let mut positive = 0;
    for i in 0..100 {
        let tick = Instant::now();
        let timeout = Duration::from_secs(if i == 0 { 5 } else { 1 });
        let max_age = Duration::from_millis(250);
        let frame = stream
            .next_fresh(timeout, max_age)
            .map_err(|e| format!("Capture: {e:?}"))?;
        delivery.push(stream.elapsed() - frame.captured_at);
        let faces = detector
            .detect(&frame)
            .map_err(|e| format!("Detection: {e:?}"))?;
        let age = stream.elapsed() - frame.captured_at;
        if age > max_age {
            return Err("Stale detection".into());
        }
        total.push(age);
        positive += usize::from(!faces.is_empty());
        std::thread::sleep(Duration::from_millis(100).saturating_sub(tick.elapsed()));
    }
    drop(stream);
    println!("{positive}/100 frames with detections");
    for (label, mut times) in [("delivery", delivery), ("delivery + detection", total)] {
        times.sort();
        println!(
            "{label} p50 {:?} p95 {:?} p99 {:?}",
            times[49], times[94], times[98]
        );
    }
    Ok(())
}
