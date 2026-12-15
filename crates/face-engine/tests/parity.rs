use fs_camera::{Frame, PixelFormat};
use fs_face_engine::{FaceDetector, yunet::YuNet};
use std::{
    env,
    path::PathBuf,
    time::{Duration, Instant},
};

#[test]
#[ignore = "requires trusted local ORT, verified YuNet and generated synthetic fixture"]
fn opencv_parity() {
    let path = |key| PathBuf::from(env::var_os(key).expect("see docs/phase1.md"));
    let mut model = YuNet::load(&path("FS_RUNTIME"), &path("FS_MODEL"), 0.5).unwrap();
    let directory = path("FS_FIXTURE");
    for (name, count) in [("grid", 4), ("blank", 0), ("single", 1)] {
        let frame = Frame {
            width: 640,
            height: 640,
            format: PixelFormat::Bgr8,
            sequence: 1,
            captured_at: Duration::ZERO,
            pixels: std::fs::read(directory.join(format!("{name}.bgr"))).unwrap(),
        };
        let expected: Vec<[f32; 15]> =
            serde_json::from_slice(&std::fs::read(directory.join(format!("{name}.json"))).unwrap())
                .unwrap();
        let results = model.detect(&frame).unwrap();
        assert_eq!(expected.len(), count);
        assert_eq!(results.len(), count);
        for (face, reference) in results.iter().zip(expected) {
            for (&actual, target) in face
                .bounds_xywh
                .iter()
                .chain(face.landmarks.iter().flatten())
                .zip(reference)
            {
                assert!(
                    (actual - target).abs() < 0.1,
                    "{name}: {actual} vs {target}"
                );
            }
            assert!((face.confidence - reference[14]).abs() < 0.001);
        }
        if name != "single" {
            continue;
        }
        let mut timings = vec![];
        for _ in 0..50 {
            let start = Instant::now();
            model.detect(&frame).unwrap();
            timings.push(start.elapsed());
        }
        timings.sort();
        println!(
            "Synthetic inference incl. preprocessing and NMS p50 {:?}, p95 {:?}, p99 {:?}",
            timings[24], timings[47], timings[49]
        );
    }
}
