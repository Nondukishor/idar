//! Per-OS pieces of live protection and enrollment: where templates live,
//! how the screen is locked, and the wording that names system settings.
//! Everything else in `enroll` and `monitor` is shared by macOS and Windows.
pub use fs_camera::native::DeviceId;
use fs_platform::PlatformError;
use tauri::AppHandle;

#[cfg(target_os = "macos")]
pub use mac::*;
#[cfg(target_os = "macos")]
mod mac {
    use super::*;
    use fs_platform::{MacLocker, ScreenLocker, macos_session};
    pub use fs_storage::{MacEnrollment as Candidate, MacVault as Vault};

    pub const CAMERA_DENIED: &str = "Camera access was denied. Allow FaceSentinel in System Settings › Privacy & Security › Camera.";
    pub const STORE_REFUSED: &str = "The keychain refused the enrollment. Nothing was saved.";
    pub const STORE_LOCKED: &str =
        "The keychain did not release the enrollment. Allow access and try again.";
    pub const STORE_DELETE_FAILED: &str = "The keychain item could not be removed.";

    pub fn vault(_: &AppHandle) -> Result<Vault, &'static str> {
        Ok(if crate::mac::DISTRIBUTION {
            Vault::data_protection()
        } else {
            Vault::default()
        })
    }
    /// Posts the system Lock Screen shortcut. The OS notification confirms it.
    pub fn lock() -> Result<(), PlatformError> {
        MacLocker.request_lock()
    }
    /// Locking posts a keyboard shortcut, which needs Accessibility access.
    pub fn lock_access() -> Result<(), &'static str> {
        if macos_session::can_lock()
            || macos_session::request_lock_access()
            || macos_session::can_lock()
        {
            return Ok(());
        }
        Err(
            "macOS has not granted lock access to this copy of FaceSentinel. In System Settings › Privacy & Security › Accessibility, remove the old entry and add FaceSentinel from Applications. Quit and reopen FaceSentinel, then check Diagnostics before trying again.",
        )
    }
}

#[cfg(windows)]
pub use win::*;
#[cfg(windows)]
mod win {
    use super::*;
    use fs_platform::{ScreenLocker, WindowsLocker};
    pub use fs_storage::{WindowsEnrollment as Candidate, WindowsVault as Vault};
    use std::sync::atomic::{AtomicBool, Ordering};
    use tauri::Manager;

    pub const CAMERA_DENIED: &str = "Windows blocked the camera. Allow desktop apps to use it in Settings › Privacy & security › Camera.";
    pub const STORE_REFUSED: &str =
        "Windows could not save the encrypted enrollment. Nothing was saved.";
    pub const STORE_LOCKED: &str = "Windows could not decrypt the enrollment. Sign in as the user who enrolled, or replace it in Setup.";
    pub const STORE_DELETE_FAILED: &str = "The encrypted enrollment file could not be removed.";

    /// Templates live in a DPAPI-encrypted file in the per-user app data folder.
    pub fn vault(app: &AppHandle) -> Result<Vault, &'static str> {
        let dir = app
            .path()
            .app_local_data_dir()
            .map_err(|_| "The app data folder is unavailable.")?;
        Vault::new(&dir, crate::authorizer(app)).map_err(|_| "The app data folder is unavailable.")
    }
    /// `LockWorkStation`. The WTS lock notification confirms it.
    pub fn lock() -> Result<(), PlatformError> {
        WindowsLocker.request_lock()
    }

    static SESSIONS: AtomicBool = AtomicBool::new(false);
    /// Start watching WTS lock/unlock and power events, once at launch.
    pub fn observe(callback: impl Fn(fs_platform::SessionEvent) + Send + 'static) {
        if fs_platform::observe_windows_session(callback).is_ok() {
            SESSIONS.store(true, Ordering::Release);
        }
    }
    /// Without lock notifications a real lock could never be confirmed.
    pub fn lock_access() -> Result<(), &'static str> {
        if SESSIONS.load(Ordering::Acquire) {
            Ok(())
        } else {
            Err(
                "FaceSentinel cannot receive Windows lock notifications, so it cannot confirm a lock. Restart FaceSentinel, or choose dry run.",
            )
        }
    }
}
