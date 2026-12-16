#[path = "src/calibration.rs"]
mod calibration;
#[path = "src/evidence.rs"]
mod evidence;

fn mac_profile() {
    use std::{env, fs, path::PathBuf};
    for name in [
        "FS_MAC_STORE",
        "FS_MAC_DISTRIBUTION",
        "FS_MAC_PROFILE",
        "FS_MAC_EVALUATION",
        "FS_MAC_STAGED_MODELS",
    ] {
        println!("cargo:rerun-if-env-changed={name}");
    }
    let store = env::var("FS_MAC_STORE").unwrap_or_else(|_| "0".into());
    assert!(matches!(store.as_str(), "0" | "1"));
    println!("cargo:rustc-env=FS_MAC_STORE={store}");
    let distribution = match env::var("FS_MAC_DISTRIBUTION").as_deref() {
        Ok("1") => true,
        Ok("0") | Err(env::VarError::NotPresent) => false,
        _ => panic!("FS_MAC_DISTRIBUTION must be 0 or 1"),
    };
    let read = |path: PathBuf| {
        println!("cargo:rerun-if-changed={}", path.display());
        fs::read(&path).unwrap_or_else(|e| panic!("Cannot read {}: {e}", path.display()))
    };
    let profile_path = env::var_os("FS_MAC_PROFILE")
        .map(PathBuf::from)
        .unwrap_or_else(|| "macos-development.json".into());
    let bytes = read(profile_path);
    let profile = calibration::Profile::parse(&bytes, distribution)
        .expect("Mac recognition profile rejected");
    if distribution {
        let evidence = read(
            env::var_os("FS_MAC_EVALUATION")
                .expect("Missing FS_MAC_EVALUATION")
                .into(),
        );
        evidence::verify(&profile, &evidence).expect("Mac evaluation rejected");
        assert_eq!(
            env::var("PROFILE").as_deref(),
            Ok("release"),
            "Distribution requires release mode"
        );
        assert!(
            env::var_os("FS_MAC_STAGED_MODELS").is_some(),
            "Build with the root Tauri script"
        );
    }
    println!("cargo:rustc-env=FS_DISTRIBUTION={}", u8::from(distribution));
    if let Some(dir) = env::var_os("FS_MAC_STAGED_MODELS") {
        let dir = PathBuf::from(dir);
        profile
            .verify_bands(&read(dir.join("liveness-bands.txt")))
            .expect("Mac liveness settings rejected");
        let manifest: serde_json::Value =
            serde_json::from_str(include_str!("../models/manifest.json")).unwrap();
        for (id, file) in [
            ("yunet", "face_detection_yunet_2023mar.onnx"),
            ("sface-int8", "face_recognition_sface_2021dec_int8.onnx"),
            ("minifasnet-v2", "minifasnet_v2_2.7_80x80.onnx"),
        ] {
            let pin = manifest["models"]
                .as_array()
                .unwrap()
                .iter()
                .find(|m| m["id"] == id)
                .expect("Missing model pin");
            let data = read(dir.join(file));
            assert!(
                pin["bytes"] == data.len() && pin["sha256"] == calibration::digest(&data),
                "Mac model mismatch: {id}"
            );
        }
        let runtime = read(dir.join("libonnxruntime.dylib"));
        assert!(!runtime.is_empty());
        println!(
            "cargo:rustc-env=FS_RUNTIME_DIGEST={}",
            calibration::digest(&runtime)
        );
    }
    fs::write(
        PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("profile.json"),
        bytes,
    )
    .unwrap();
}

fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        mac_profile();
    }
    let manifest = tauri_build::AppManifest::new().commands(&[
        "get_status",
        "list_cameras",
        "select_camera",
        "list_shield_apps",
        "set_shield",
        "set_meeting",
        "simulate_shield",
        "set_consent",
        "set_profile",
        "set_lock_delay",
        "set_startup",
        "set_retention",
        "clear_activity",
        "export_activity",
        "simulate",
        "test_verification",
        "lock_now",
        "reopen_after_accessibility",
        "open_updates",
        "enrollment_status",
        "begin_enrollment",
        "start_enrollment_scan",
        "commit_enrollment",
        "cancel_enrollment",
        "delete_enrollment",
        "arm",
        "disarm",
        "resume_monitoring",
    ]);
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(manifest))
        .expect("desktop manifest");
}
