//! Smoke test only. Run through scripts/mac_package.py on a verified read-only mount.
use fs_camera::{Frame, PixelFormat};
use fs_face_engine::{
    Face, FaceCrop, FaceDetector, FaceRecognizer,
    minifas::{Bands, MiniFas},
    sface::SFace,
    yunet::YuNet,
};
use sha2::{Digest, Sha256};
use std::{env, fs, path::PathBuf, time::Duration};

fn frame(side: u32) -> Frame {
    Frame {
        width: side,
        height: side,
        format: PixelFormat::Rgb8,
        sequence: 1,
        captured_at: Duration::ZERO,
        pixels: [11, 33, 55].repeat((side * side) as usize),
    }
}
fn main() {
    let dir = PathBuf::from(env::args_os().nth(1).expect("models directory"));
    let runtime = dir.join("libonnxruntime.dylib");
    let digest = format!("{:x}", Sha256::digest(fs::read(&runtime).unwrap()));
    assert_eq!(digest, env::args().nth(2).expect("trusted staged digest"));
    let mut detector = YuNet::load(
        &runtime,
        &dir.join("face_detection_yunet_2023mar.onnx"),
        0.6,
    )
    .unwrap();
    assert!(detector.detect(&frame(640)).unwrap().is_empty());
    let mut recognizer = SFace::load(
        &runtime,
        &dir.join("face_recognition_sface_2021dec_int8.onnx"),
    )
    .unwrap();
    recognizer.embed(&FaceCrop(frame(112))).unwrap();
    let settings = fs::read_to_string(dir.join("liveness-bands.txt")).unwrap();
    let mut values = settings
        .split_whitespace()
        .map(|s| s.parse::<f32>().unwrap());
    let bands = Bands::new(values.next().unwrap(), values.next().unwrap()).unwrap();
    assert!(values.next().is_none());
    let mut pad =
        MiniFas::load(&runtime, &dir.join("minifasnet_v2_2.7_80x80.onnx"), bands).unwrap();
    let face = Face {
        bounds_xywh: [30., 30., 40., 40.],
        confidence: 1.,
        landmarks: [[0.; 2]; 5],
    };
    pad.probabilities(&frame(112), &face).unwrap();
    println!("Bundled YuNet, SFace and MiniFASNet inference passed on synthetic pixels.");
}
