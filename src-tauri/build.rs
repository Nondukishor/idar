fn main() {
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
        "set_startup",
        "set_retention",
        "clear_activity",
        "export_activity",
        "simulate",
        "test_verification",
        "lock_now",
        "enrollment_status",
        "begin_enrollment",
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
