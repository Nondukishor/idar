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

    pub const CAMERA_DENIED: &str =
        "Camera access was denied. Allow IDAR in System Settings › Privacy & Security › Camera.";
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
    use std::sync::atomic::{AtomicBool, Ordering};
    static ACCESSIBILITY_PROMPT: AtomicBool = AtomicBool::new(false);

    pub fn take_accessibility_prompt() -> bool {
        ACCESSIBILITY_PROMPT.swap(false, Ordering::Relaxed)
    }

    /// Only explicit user actions may bring System Settings to the front.
    pub fn lock_access(interactive: bool) -> Result<(), &'static str> {
        let result = ensure_access(
            interactive,
            macos_session::can_lock,
            macos_session::request_lock_access,
            macos_session::open_accessibility,
        );
        if interactive && result.is_err() {
            ACCESSIBILITY_PROMPT.store(true, Ordering::Relaxed);
        }
        result
    }

    fn ensure_access(
        interactive: bool,
        allowed: impl Fn() -> bool,
        request: impl FnOnce() -> bool,
        open: impl FnOnce() -> bool,
    ) -> Result<(), &'static str> {
        if allowed() {
            return Ok(());
        }
        if !interactive {
            return Err("Lock access is missing. Choose Try again to open Accessibility settings.");
        }
        if request() || allowed() {
            return Ok(());
        }
        if open() {
            Err("Enable IDAR in Accessibility, then return here and try again.")
        } else {
            Err(
                "Open System Settings › Privacy & Security › Accessibility and enable IDAR, then try again.",
            )
        }
    }

    #[test]
    fn accessibility_navigation_only_for_interactive_denial() {
        let unexpected = || -> bool { panic!("unexpected permission side effect") };
        assert!(ensure_access(false, || false, unexpected, unexpected).is_err());
        assert!(ensure_access(true, || true, unexpected, unexpected).is_ok());
        assert!(ensure_access(true, || false, || true, unexpected).is_ok());
        let mut opened = false;
        assert!(
            ensure_access(
                true,
                || false,
                || false,
                || {
                    opened = true;
                    true
                }
            )
            .is_err()
        );
        assert!(opened);
        assert!(
            ensure_access(true, || false, || false, || false)
                .unwrap_err()
                .contains("System Settings")
        );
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
                "IDAR cannot receive Windows lock notifications, so it cannot confirm a lock. Restart IDAR, or choose dry run.",
            )
        }
    }
}
