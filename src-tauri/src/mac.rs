//! Serialize changes that must not race a camera start or an OS prompt.
pub mod login;
use super::*;
use std::sync::atomic::{AtomicBool, Ordering};

pub const STORE_BUILD: bool = env!("FS_MAC_STORE").as_bytes()[0] == b'1';
pub const DISTRIBUTION: bool = env!("FS_DISTRIBUTION").as_bytes()[0] == b'1';
pub fn profile() -> &'static crate::calibration::Profile {
    static PROFILE: std::sync::OnceLock<crate::calibration::Profile> = std::sync::OnceLock::new();
    PROFILE.get_or_init(|| {
        crate::calibration::Profile::parse(
            include_bytes!(concat!(env!("OUT_DIR"), "/profile.json")),
            DISTRIBUTION,
        )
        .expect("build-validated recognition profile")
    })
}

pub fn verify_runtime(path: &std::path::Path) -> Reply<()> {
    if let Some(expected) = option_env!("FS_RUNTIME_DIGEST") {
        let bytes = std::fs::read(path).map_err(|_| "The bundled ONNX Runtime is missing.")?;
        if crate::calibration::digest(&bytes) != expected {
            return Err("ONNX Runtime does not match this build. Reinstall IDAR.");
        }
    } else if !cfg!(debug_assertions) {
        return Err("This Mac build has no pinned runtime. Rebuild with the root Tauri script.");
    }
    Ok(())
}

static BUSY: AtomicBool = AtomicBool::new(false);
pub struct Transition(());
impl Drop for Transition {
    fn drop(&mut self) {
        BUSY.store(false, Ordering::Release);
    }
}
pub fn transition() -> Reply<Transition> {
    BUSY.compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
        .map(|_| Transition(()))
        .map_err(|_| "Wait for the current setup or protection change to finish.")
}
pub fn idle(app: &AppHandle) -> Reply<Transition> {
    let guard = transition()?;
    if monitor::armed(app) {
        return Err("Turn off protection before changing this setting.");
    }
    if enroll::pending(app)? {
        return Err("Finish or cancel enrollment first.");
    }
    Ok(guard)
}

use fs_platform::shield::{MacShield, Shield};
use fs_security::policy::{Profile as PolicyProfile, Settings};
use fs_storage::desktop::ShieldPrefs;
use std::time::Duration;

struct DryShield;
impl Shield for DryShield {
    fn cover(&mut self) -> Result<(), fs_platform::PlatformError> {
        Ok(())
    }
    fn uncover(&mut self) {}
    fn failed(&self) -> bool {
        false
    }
}

pub fn configure_shield(
    settings: &mut Settings,
    prefs: ShieldPrefs,
    dry_run: bool,
    approved: bool,
) -> Reply<Option<Box<dyn Shield>>> {
    if matches!(settings.profile, PolicyProfile::Strict) || prefs.apps.is_empty() {
        return Ok(None);
    }
    if !approved || !prefs.valid() {
        return Err(
            "Verify and save your privacy shield selection again in Settings, or clear it before starting protection.",
        );
    }
    settings.bystander = Duration::from_millis(prefs.confirm_ms.into());
    settings.restore_after = Some(Duration::from_millis(prefs.restore_ms.into()));
    if dry_run {
        return Ok(Some(Box::new(DryShield)));
    }
    Ok(Some(Box::new(
        MacShield::new(prefs.apps).map_err(|_| "Cannot start the privacy shield.")?,
    )))
}

pub fn cameras(app: &AppHandle) -> Reply<Vec<(String, String)>> {
    if !access(app, DesktopStore::snapshot)?.consent {
        return Err("Record camera consent in Setup first.");
    }
    fs_camera::native::devices()
        .map_err(|_| "Could not list cameras. Check camera permissions and try again.")
}

pub fn resolve_camera(saved: Option<&str>, devices: Vec<(String, String)>) -> Reply<String> {
    match saved {
        Some(id) => devices
            .into_iter()
            .find(|(uid, _)| uid == id)
            .map(|(id, _)| id)
            .ok_or(
                "The selected camera is unavailable. Reconnect it or choose another in Settings.",
            ),
        None => match devices.as_slice() {
            [] => Err("No camera was found. Connect a camera and try again."),
            [(id, _)] => Ok(id.clone()),
            _ => Err("More than one camera is connected. Choose one in Settings first."),
        },
    }
}

/// Pin the only available camera on first use. Never switch devices silently.
pub fn camera(app: &AppHandle) -> Reply<String> {
    let saved = access(app, DesktopStore::snapshot)?.camera_id;
    let id = resolve_camera(saved.as_deref(), cameras(app)?)?;
    if saved.is_none() {
        save(app, Change::Camera(id.clone()))?;
    }
    Ok(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn camera_identity_survives_reordering_and_disconnect_never_switches() {
        let a = ("id-a".to_string(), "USB".to_string());
        let b = ("id-b".to_string(), "USB".to_string());
        assert!(resolve_camera(None, vec![]).is_err());
        assert!(resolve_camera(None, vec![a.clone(), b.clone()]).is_err());
        assert_eq!(resolve_camera(None, vec![a.clone()]), Ok("id-a".into()));
        assert_eq!(
            resolve_camera(Some("id-a"), vec![b.clone(), a]),
            Ok("id-a".into())
        );
        assert!(resolve_camera(Some("id-a"), vec![b]).is_err());
    }

    #[test]
    fn shield_requires_exact_consent_and_balanced_settings() {
        let prefs = ShieldPrefs {
            apps: vec!["/Applications/Test.app".into()],
            confirm_ms: 550,
            restore_ms: 850,
        };
        let mut config = monitor::settings(Profile::Balanced, true, None);
        assert!(configure_shield(&mut config, prefs.clone(), true, false).is_err());
        assert!(
            configure_shield(&mut config, ShieldPrefs::default(), true, false)
                .unwrap()
                .is_none()
        );
        assert!(config.restore_after.is_none());
        let mut strict = monitor::settings(Profile::Strict, true, None);
        assert!(
            configure_shield(&mut strict, prefs.clone(), false, true)
                .unwrap()
                .is_none()
        );
        assert!(strict.restore_after.is_none());
        let mut mock = configure_shield(&mut config, prefs, true, true)
            .unwrap()
            .unwrap();
        assert_eq!(config.restore_after, Some(Duration::from_millis(850)));
        assert_eq!(config.bystander, Duration::from_millis(550));
        mock.cover().unwrap();
        assert!(!mock.failed());
        mock.uncover();
    }

    #[test]
    fn recovery_distinguishes_missing_corrupt_and_locked_templates() {
        use fs_storage::StoreError::*;
        assert!(monitor::template_error(Missing).contains("Enroll"));
        for error in [Corrupt, InvalidEnrollment] {
            assert!(monitor::template_error(error).contains("Replace"));
        }
        assert_eq!(monitor::template_error(Unavailable), platform::STORE_LOCKED);
    }

    #[test]
    fn sensitive_operations_serialize_and_unlock_on_cancellation() {
        let guard = transition().unwrap();
        assert!(transition().is_err());
        drop(guard);
        assert!(transition().is_ok());
    }
}
