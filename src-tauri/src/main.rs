#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod demo;
mod enroll;
mod monitor;
mod shield;

use fs_platform::Operation;
use fs_storage::desktop::{Change, Code, DesktopStore, Profile, Snapshot};
use std::sync::Mutex;
use tauri::{
    AppHandle, Manager, WebviewWindow,
    menu::{Menu, MenuItem, PredefinedMenuItem},
    tray::TrayIconBuilder,
};
#[cfg(windows)]
use tauri_plugin_autostart::ManagerExt;

type Reply<T> = Result<T, &'static str>;
type Store = Mutex<Option<DesktopStore>>;
const STORE_ERROR: &str = "Local settings are unavailable. Protection remains off. Check your app data folder and restart FaceSentinel.";
fn access<T>(app: &AppHandle, f: impl FnOnce(&mut DesktopStore) -> std::io::Result<T>) -> Reply<T> {
    let state = app.state::<Store>();
    let mut guard = state.lock().map_err(|_| STORE_ERROR)?;
    f(guard.as_mut().ok_or(STORE_ERROR)?).map_err(|_| STORE_ERROR)
}
fn save(app: &AppHandle, change: Change) -> Reply<()> {
    if matches!(change, Change::Profile(_) | Change::Shield(_)) {
        let meeting = app.state::<shield::Meeting>();
        let deadline = meeting.0.lock().map_err(|_| STORE_ERROR)?;
        if deadline.is_some_and(|end| end > std::time::Instant::now()) {
            return Err("End the meeting before changing privacy settings.");
        }
        return access(app, |db| db.update(change));
    }
    access(app, |db| db.update(change))
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct Status {
    local: Snapshot,
    windows: bool,
    /// "windows", "macos" or "other".
    platform: &'static str,
    /// The OS can verify the owner (Windows Hello / PIN, Touch ID / password).
    verification: bool,
    startup: Option<bool>,
    camera_active: bool,
    armed: bool,
    /// Live policy view while protection is on.
    monitor: Option<monitor::View>,
    meeting_seconds: u64,
    version: String,
}

#[tauri::command]
async fn get_status(app: AppHandle) -> Reply<Status> {
    #[cfg(windows)]
    let startup = app.autolaunch().is_enabled().ok();
    #[cfg(not(windows))]
    let startup = None;
    let live = monitor::view(&app);
    Ok(Status {
        local: access(&app, DesktopStore::snapshot)?,
        windows: cfg!(windows),
        platform: if cfg!(windows) {
            "windows"
        } else if cfg!(target_os = "macos") {
            "macos"
        } else {
            "other"
        },
        verification: cfg!(any(windows, target_os = "macos")),
        startup,
        camera_active: live.as_ref().is_some_and(monitor::View::camera),
        armed: monitor::armed(&app),
        monitor: live,
        meeting_seconds: app
            .state::<shield::Meeting>()
            .remaining()?
            .as_secs_f64()
            .ceil() as u64,
        version: app.package_info().version.to_string(),
    })
}

#[cfg(windows)]
async fn authorize(window: WebviewWindow, op: Operation) -> Reply<()> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let ui = window.clone();
    let unavailable = "Windows verification is unavailable. No changes were made.";
    window
        .run_on_main_thread(move || {
            let result = ui
                .hwnd()
                .map_err(|_| fs_platform::PlatformError::Unsupported)
                .and_then(fs_platform::WindowsVerifier::new)
                .and_then(|v| v.prompt(op));
            let _ = tx.send(result);
        })
        .map_err(|_| unavailable)?;
    let pending = rx
        .await
        .map_err(|_| unavailable)?
        .map_err(|_| unavailable)?;
    pending
        .await
        .map_err(|_| "Verification was canceled or unsuccessful. No changes were made.")
}
#[cfg(target_os = "macos")]
async fn authorize(_: WebviewWindow, op: Operation) -> Reply<()> {
    fs_platform::MacVerifier
        .prompt(op)
        .map_err(|_| "Mac verification is unavailable. Set a login password, then try again. No changes were made.")?
        .await
        .map_err(|_| "Verification was canceled or unsuccessful. No changes were made.")
}
#[cfg(not(any(windows, target_os = "macos")))]
async fn authorize(_: WebviewWindow, _: Operation) -> Reply<()> {
    Err("This action requires operating system verification.")
}

#[tauri::command]
async fn test_verification(window: WebviewWindow) -> Reply<()> {
    authorize(window, Operation::TestVerification).await
}
#[tauri::command]
fn enrollment_status(app: AppHandle) -> Reply<enroll::Report> {
    enroll::report(&app)
}
#[tauri::command]
async fn begin_enrollment(app: AppHandle, preview: enroll::Preview) -> Reply<()> {
    if monitor::armed(&app) {
        return Err("Turn off protection before enrolling. Both need the camera.");
    }
    let consent = access(&app, DesktopStore::snapshot)?.consent;
    enroll::begin(app, consent, preview).await
}
#[tauri::command]
async fn commit_enrollment(app: AppHandle) -> Reply<()> {
    enroll::commit(app.clone()).await?;
    save(&app, Change::Record(Code::EnrollmentSaved))
}
#[tauri::command]
fn cancel_enrollment(app: AppHandle) -> Reply<()> {
    enroll::cancel(&app)
}
#[tauri::command]
async fn delete_enrollment(app: AppHandle) -> Reply<()> {
    if monitor::armed(&app) {
        return Err("Turn off protection before deleting your enrollment.");
    }
    enroll::delete().await?;
    save(&app, Change::Record(Code::EnrollmentDeleted))
}
#[tauri::command]
fn set_consent(app: AppHandle, enabled: bool) -> Reply<()> {
    save(&app, Change::Consent(enabled))
}
#[tauri::command]
async fn set_profile(window: WebviewWindow, profile: Profile) -> Reply<()> {
    if monitor::armed(window.app_handle()) {
        return Err(
            "Turn off protection before changing the profile. It applies when protection starts.",
        );
    }
    authorize(window.clone(), Operation::UpdateProfile).await?;
    save(window.app_handle(), Change::Profile(profile))
}
#[tauri::command]
async fn set_startup(window: WebviewWindow, enabled: bool) -> Reply<()> {
    authorize(window.clone(), Operation::ChangeStartup).await?;
    #[cfg(windows)]
    {
        let manager = window.app_handle().autolaunch();
        if enabled {
            manager.enable()
        } else {
            manager.disable()
        }
        .map_err(|_| "Windows could not update launch at sign-in.")?;
        save(
            window.app_handle(),
            Change::Record(if enabled {
                Code::StartupEnabled
            } else {
                Code::StartupDisabled
            }),
        )
    }
    #[cfg(not(windows))]
    {
        let _ = enabled;
        Err("Requires Windows.")
    }
}
#[tauri::command]
async fn set_retention(window: WebviewWindow, days: u16) -> Reply<()> {
    if !(1..=365).contains(&days) {
        return Err("Choose 1–365 days.");
    }
    authorize(window.clone(), Operation::ChangeRetention).await?;
    save(window.app_handle(), Change::Retention(days))
}
#[tauri::command]
async fn clear_activity(window: WebviewWindow) -> Reply<()> {
    authorize(window.clone(), Operation::ClearActivity).await?;
    save(window.app_handle(), Change::Clear)
}
#[tauri::command]
fn export_activity(app: AppHandle) -> Reply<String> {
    access(&app, DesktopStore::export).map(|p| p.to_string_lossy().into_owned())
}
#[tauri::command]
fn simulate(app: AppHandle) -> Reply<u64> {
    let delay = demo::run(access(&app, DesktopStore::snapshot)?.profile)?;
    save(&app, Change::Record(Code::Simulation))?;
    Ok(delay)
}

#[cfg(windows)]
fn request_lock(app: &AppHandle) -> Reply<()> {
    use fs_platform::{ScreenLocker, WindowsLocker};
    let result = WindowsLocker.request_lock();
    let code = if result.is_ok() {
        Code::LockSubmitted
    } else {
        Code::LockFailed
    };
    save(app, Change::Record(code))?;
    result.map_err(|_| "Windows rejected the lock request. Use Win + L.")
}
#[cfg(target_os = "macos")]
fn request_lock(app: &AppHandle) -> Reply<()> {
    use fs_platform::{MacLocker, ScreenLocker, macos_session};
    if !macos_session::can_lock() {
        macos_session::request_lock_access();
        return Err(
            "FaceSentinel needs permission to lock your Mac. Allow it in System Settings › Privacy & Security › Accessibility. Or press Control-Command-Q.",
        );
    }
    let result = MacLocker.request_lock();
    let code = if result.is_ok() {
        Code::LockSubmitted
    } else {
        Code::LockFailed
    };
    save(app, Change::Record(code))?;
    result.map_err(|_| "macOS did not accept the lock shortcut. Press Control-Command-Q.")
}
#[cfg(not(any(windows, target_os = "macos")))]
fn request_lock(_: &AppHandle) -> Reply<()> {
    Err("Manual locking requires Windows or macOS.")
}
#[tauri::command]
fn lock_now(app: AppHandle) -> Reply<()> {
    request_lock(&app)
}

#[tauri::command]
async fn arm(app: AppHandle, dry_run: bool) -> Reply<()> {
    let local = access(&app, DesktopStore::snapshot)?;
    monitor::arm(app, local.consent, local.profile, dry_run).await
}
/// Turning protection off always needs fresh OS verification.
#[tauri::command]
async fn disarm(window: WebviewWindow) -> Reply<()> {
    if !monitor::armed(window.app_handle()) {
        return Ok(());
    }
    authorize(window.clone(), Operation::DisableProtection).await?;
    monitor::disarm(window.app_handle())
}
#[tauri::command]
fn resume_monitoring(app: AppHandle) -> Reply<()> {
    monitor::resume(&app)
}

/// Quitting while protection is on needs the same verification as turning it off.
fn quit(app: &AppHandle) {
    if !monitor::armed(app) {
        return app.exit(0);
    }
    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        if authorize(window, Operation::DisableProtection)
            .await
            .is_ok()
            && monitor::disarm(&app).is_ok()
        {
            app.exit(0);
        } else {
            show(&app);
        }
    });
}

fn show(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

fn main() {
    let builder =
        tauri::Builder::default().plugin(tauri_plugin_single_instance::init(|app, _, _| show(app)));
    #[cfg(windows)]
    let builder = builder.plugin(tauri_plugin_autostart::Builder::new().build());
    builder
        .invoke_handler(tauri::generate_handler![
            get_status,
            shield::list_shield_apps,
            shield::set_shield,
            shield::set_meeting,
            shield::simulate_shield,
            set_consent,
            set_profile,
            set_startup,
            set_retention,
            clear_activity,
            export_activity,
            simulate,
            test_verification,
            lock_now,
            arm,
            disarm,
            resume_monitoring,
            enrollment_status,
            begin_enrollment,
            commit_enrollment,
            cancel_enrollment,
            delete_enrollment
        ])
        .setup(|app| {
            let store = DesktopStore::open(app.path().app_local_data_dir()?).ok();
            app.manage(Mutex::new(store));
            let item =
                |id: &str, label: &str, on| MenuItem::with_id(app, id, label, on, None::<&str>);
            let status = item("status", "Protection off", false)?;
            app.manage(status.clone());
            app.manage(shield::Meeting::default());
            app.manage(enroll::Enroller::default());
            app.manage(monitor::Monitor::default());
            // Screen lock, unlock, sleep and wake confirm and reset protection.
            #[cfg(target_os = "macos")]
            {
                let handle = app.handle().clone();
                fs_platform::macos_session::observe(move |event| monitor::session(&handle, event));
            }
            let open = item("open", "Open FaceSentinel", true)?;
            let lock = item("lock", "Lock now", cfg!(any(windows, target_os = "macos")))?;
            let pause = item("pause", "Pause protection", false)?;
            let quit = item("quit", "Quit FaceSentinel", true)?;
            let sep = PredefinedMenuItem::separator(app)?;
            let menu = Menu::with_items(app, &[&status, &open, &lock, &pause, &sep, &quit])?;
            let icon = app
                .default_window_icon()
                .ok_or("Missing tray icon")?
                .clone();
            TrayIconBuilder::with_id("main")
                .icon(icon)
                .tooltip("FaceSentinel · Protection off")
                .menu(&menu)
                .on_menu_event(|app, event| match event.id().as_ref() {
                    "open" => show(app),
                    "lock" => {
                        if request_lock(app).is_err() {
                            show(app)
                        }
                    }
                    "quit" => crate::quit(app),
                    _ => {}
                })
                .build(app)?;
            Ok(())
        })
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event
                && window.hide().is_ok()
            {
                api.prevent_close();
            }
        })
        .build(tauri::generate_context!())
        .expect("failed to build FaceSentinel")
        .run(|app, event| {
            // The app menu's Quit (Cmd+Q) arrives without a code. While
            // protection is on it needs the same verification as the tray.
            // `quit` exits with an explicit code once verified.
            if let tauri::RunEvent::ExitRequested {
                code: None, api, ..
            } = event
                && monitor::armed(app)
            {
                api.prevent_exit();
                quit(app);
            }
        });
}
