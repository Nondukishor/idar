//! macOS uses live policy state. The Windows simulation keeps a separate timer.
use super::*;
use fs_storage::desktop::ShieldPrefs;
use std::time::Duration;
#[cfg(not(target_os = "macos"))]
use std::time::Instant;

#[cfg(not(target_os = "macos"))]
#[derive(Default)]
pub struct Meeting(pub(super) Mutex<Option<Instant>>);
#[cfg(not(target_os = "macos"))]
impl Meeting {
    pub fn remaining(&self) -> Reply<Duration> {
        Ok(self
            .0
            .lock()
            .map_err(|_| STORE_ERROR)?
            .map_or(Duration::ZERO, |end| {
                end.saturating_duration_since(Instant::now())
            }))
    }
}
#[tauri::command]
pub async fn list_shield_apps() -> Reply<Vec<String>> {
    #[cfg(any(windows, target_os = "macos"))]
    {
        tauri::async_runtime::spawn_blocking(fs_platform::shield::running_apps)
            .await
            .ok()
            .and_then(Result::ok)
            .ok_or("Cannot list supported windows.")
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    Err("App selection requires Windows or macOS.")
}
#[tauri::command]
pub async fn set_shield(window: WebviewWindow, prefs: ShieldPrefs, consent: bool) -> Reply<()> {
    if !prefs.valid() || (!prefs.apps.is_empty() && !consent) {
        return Err("Check the selection, timing and consent.");
    }
    let app = window.app_handle();
    #[cfg(target_os = "macos")]
    let _guard = mac::idle(app)?;
    let saved = access(app, DesktopStore::snapshot)?.shield;
    if prefs.apps.iter().any(|path| !saved.apps.contains(path)) {
        let running = list_shield_apps().await?;
        if prefs
            .apps
            .iter()
            .any(|path| !saved.apps.contains(path) && !running.contains(path))
        {
            return Err("Refresh the list and select a supported running app.");
        }
    }
    authorize(window.clone(), Operation::ConfigureShield).await?;
    #[cfg(target_os = "macos")]
    fs_storage::MacVault::default()
        .approve_shield(&prefs)
        .map_err(|_| "Could not save shield consent in Keychain. Verify and save again.")?;
    save(app, Change::Shield(prefs))
}

#[cfg(target_os = "macos")]
#[tauri::command]
pub async fn set_meeting(window: WebviewWindow, minutes: u16) -> Reply<()> {
    monitor::meeting(window.app_handle(), minutes).await
}

#[cfg(not(target_os = "macos"))]
#[tauri::command]
pub async fn set_meeting(window: WebviewWindow, minutes: u16) -> Reply<()> {
    if minutes > 60 {
        return Err("The meeting limit is one hour.");
    }
    let duration = Duration::from_secs(60 * u64::from(minutes));
    if minutes > 0 {
        authorize(window.clone(), Operation::Meeting(duration)).await?;
    }
    let app = window.app_handle();
    let meeting = app.state::<Meeting>();
    let mut deadline = meeting.0.lock().map_err(|_| STORE_ERROR)?;
    let tray = app.state::<MenuItem<tauri::Wry>>();
    let error = "Could not update meeting status.";
    if minutes == 0 {
        *deadline = None;
        return tray.set_text("Protection off").map_err(|_| error);
    }
    let local = access(app, DesktopStore::snapshot)?;
    if local.profile != Profile::Balanced || local.shield.apps.is_empty() {
        return Err("Save a Balanced app selection first.");
    }
    if deadline.is_some_and(|end| end > Instant::now()) {
        return Err("A meeting is already active.");
    }
    let end = Instant::now() + duration;
    tray.set_text("Protection off · Meeting simulation active")
        .map_err(|_| error)?;
    *deadline = Some(end);
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let meeting = app.state::<Meeting>();
        loop {
            // An early end or a new meeting retires this task within one second.
            std::thread::sleep(
                end.saturating_duration_since(Instant::now())
                    .min(Duration::from_secs(1)),
            );
            let Ok(mut current) = meeting.0.lock() else {
                return;
            };
            if *current != Some(end) {
                return;
            }
            if Instant::now() >= end {
                *current = None;
                let _ = app
                    .state::<MenuItem<tauri::Wry>>()
                    .set_text("Protection off");
                return;
            }
        }
    });
    Ok(())
}

#[tauri::command]
pub async fn simulate_shield(app: AppHandle) -> Reply<String> {
    let local = access(&app, DesktopStore::snapshot)?;
    #[cfg(target_os = "macos")]
    let remaining = Duration::from_secs(monitor::meeting_seconds(&app));
    #[cfg(not(target_os = "macos"))]
    let remaining = app.state::<Meeting>().remaining()?;
    demo::shield(&local, remaining).map(str::to_owned)
}
