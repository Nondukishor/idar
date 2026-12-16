#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#[cfg(target_os = "macos")]
mod calibration;
mod demo;
mod enroll;
#[cfg(all(test, target_os = "macos"))]
mod evidence;
#[cfg(target_os = "macos")]
mod mac;
mod monitor;
#[cfg(any(windows, target_os = "macos"))]
mod platform;
mod shield;
#[cfg(idar_store)]
mod subscription;

#[tauri::command]
async fn annual_plan(app: AppHandle, action: String) -> Reply<String> {
    #[cfg(idar_store)]
    {
        use tauri_plugin_opener::OpenerExt;
        let url = match action.as_str() {
            "terms" => "https://www.apple.com/legal/internet-services/itunes/dev/stdeula/",
            "manage" => "https://apps.apple.com/account/subscriptions",
            "price" | "purchase" | "restore" | "access" => {
                return subscription::request(&action).await;
            }
            _ => return Err("Unknown subscription action."),
        };
        app.opener()
            .open_url(url, None::<&str>)
            .map_err(|_| "Could not open Apple’s website.")?;
        Ok(String::new())
    }
    #[cfg(not(idar_store))]
    {
        let _ = (app, action);
        Err("Subscriptions require the Mac App Store build.")
    }
}

use fs_platform::Operation;
use fs_storage::desktop::{Change, Code, DesktopStore, Profile, Snapshot};
use std::sync::Mutex;
use tauri::{
    AppHandle, Manager, WebviewWindow,
    menu::{Menu, MenuItem, PredefinedMenuItem, Submenu},
    tray::TrayIconBuilder,
};
#[cfg(any(windows, target_os = "macos"))]
use tauri_plugin_autostart::ManagerExt;

/// Passed by the login item so a launch at login starts in the tray.
const AUTOSTART: &str = "--autostart";

type Reply<T> = Result<T, &'static str>;

/// Tray menu entries that follow the protection state.
pub struct Tray {
    status: MenuItem<tauri::Wry>,
    pause: Submenu<tauri::Wry>,
    resume: MenuItem<tauri::Wry>,
}
impl Tray {
    /// Status line, tooltip and, on macOS, the text beside the menu bar icon.
    pub fn show(app: &AppHandle, text: &str, title: Option<&str>) {
        if let Some(tray) = app.try_state::<Tray>() {
            let _ = tray.status.set_text(text);
        }
        if let Some(icon) = app.tray_by_id("main") {
            let _ = icon.set_tooltip(Some(format!("IDAR · {text}")));
            let _ = icon.set_title(title);
        }
    }
    /// Pausing needs a verified owner; resuming needs an active pause.
    pub fn controls(app: &AppHandle, can_pause: bool, paused: bool) {
        if let Some(tray) = app.try_state::<Tray>() {
            let _ = tray.pause.set_enabled(can_pause);
            let _ = tray.resume.set_enabled(paused);
        }
    }
}
/// Tray pause choices in minutes. The policy refuses more than 15.
const PAUSES: [u64; 3] = [5, 10, 15];

type Store = Mutex<Option<DesktopStore>>;
const STORE_ERROR: &str = "Local settings are unavailable. Protection remains off. Check your app data folder and restart IDAR.";
fn access<T>(app: &AppHandle, f: impl FnOnce(&mut DesktopStore) -> std::io::Result<T>) -> Reply<T> {
    let state = app.state::<Store>();
    let mut guard = state.lock().map_err(|_| STORE_ERROR)?;
    f(guard.as_mut().ok_or(STORE_ERROR)?).map_err(|_| STORE_ERROR)
}
fn save(app: &AppHandle, change: Change) -> Reply<()> {
    #[cfg(not(target_os = "macos"))]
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
    #[cfg(target_os = "macos")]
    legacy_startup: bool,
    #[cfg(target_os = "macos")]
    startup_pending: bool,
    #[cfg(target_os = "macos")]
    recognition_profile: &'static str,
    #[cfg(target_os = "macos")]
    distribution: bool,
    /// Mac App Store build: updates come from the App Store.
    #[cfg(target_os = "macos")]
    store: bool,
    #[cfg(target_os = "macos")]
    lock_access: bool,
    #[cfg(target_os = "macos")]
    accessibility_prompt: bool,
    camera_active: bool,
    armed: bool,
    /// Live policy view while protection is on.
    monitor: Option<monitor::View>,
    /// Why remembered protection did not start at launch.
    restore_error: Option<&'static str>,
    meeting_seconds: u64,
    version: String,
}

#[tauri::command]
async fn get_status(app: AppHandle) -> Reply<Status> {
    #[cfg(target_os = "macos")]
    let (startup, legacy_startup, startup_pending) = mac::login::view(&app);
    #[cfg(windows)]
    let startup = app.autolaunch().is_enabled().ok();
    #[cfg(not(any(windows, target_os = "macos")))]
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
        #[cfg(target_os = "macos")]
        legacy_startup,
        #[cfg(target_os = "macos")]
        startup_pending,
        #[cfg(target_os = "macos")]
        recognition_profile: &mac::profile().revision,
        #[cfg(target_os = "macos")]
        distribution: mac::DISTRIBUTION,
        #[cfg(target_os = "macos")]
        store: mac::STORE_BUILD,
        #[cfg(target_os = "macos")]
        lock_access: fs_platform::macos_session::can_lock(),
        #[cfg(target_os = "macos")]
        accessibility_prompt: platform::take_accessibility_prompt(),
        #[cfg(target_os = "macos")]
        camera_active: fs_camera::native::camera_active(),
        #[cfg(not(target_os = "macos"))]
        camera_active: live.as_ref().is_some_and(monitor::View::camera),
        armed: monitor::armed(&app),
        monitor: live,
        restore_error: monitor::failure(&app),
        #[cfg(target_os = "macos")]
        meeting_seconds: monitor::meeting_seconds(&app),
        #[cfg(not(target_os = "macos"))]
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

/// The same verification as `authorize`, for code that holds no window:
/// the vault and the policy worker. On Windows the prompt is still started
/// on the main window's UI thread.
#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
pub fn authorizer(app: &AppHandle) -> fs_platform::Authorizer {
    let app = app.clone();
    std::sync::Arc::new(move |op| {
        let app = app.clone();
        Box::pin(async move {
            let window = app
                .get_webview_window("main")
                .ok_or(fs_platform::PlatformError::Unsupported)?;
            authorize(window, op)
                .await
                .map_err(|_| fs_platform::PlatformError::RequestFailed)
        })
    })
}

#[tauri::command]
async fn test_verification(window: WebviewWindow) -> Reply<()> {
    authorize(window, Operation::TestVerification).await
}
#[tauri::command]
async fn list_cameras(app: AppHandle) -> Reply<Vec<(String, String)>> {
    #[cfg(target_os = "macos")]
    return mac::cameras(&app);
    #[cfg(not(target_os = "macos"))]
    {
        let _ = app;
        Err("Camera selection requires macOS.")
    }
}
#[tauri::command]
async fn select_camera(window: WebviewWindow, id: String) -> Reply<()> {
    #[cfg(target_os = "macos")]
    {
        let app = window.app_handle();
        let _guard = mac::idle(app)?;
        authorize(window.clone(), Operation::SelectCamera).await?;
        let index = mac::resolve_camera(Some(&id), mac::cameras(app)?)?;
        save(app, Change::Camera(index))
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (window, id);
        Err("Camera selection requires macOS.")
    }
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
    #[cfg(target_os = "macos")]
    let _guard = mac::idle(&app)?;
    let consent = access(&app, DesktopStore::snapshot)?.consent;
    enroll::begin(app, consent, preview).await
}
#[tauri::command]
async fn commit_enrollment(app: AppHandle) -> Reply<()> {
    #[cfg(target_os = "macos")]
    let _guard = mac::transition()?;
    enroll::commit(app.clone()).await?;
    save(&app, Change::Record(Code::EnrollmentSaved))
}
#[tauri::command]
fn start_enrollment_scan(app: AppHandle) -> Reply<()> {
    enroll::start_scan(&app)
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
    #[cfg(target_os = "macos")]
    let _guard = mac::idle(&app)?;
    enroll::delete(&app).await?;
    save(&app, Change::Record(Code::EnrollmentDeleted))
}
#[tauri::command]
fn set_consent(app: AppHandle, enabled: bool) -> Reply<()> {
    #[cfg(target_os = "macos")]
    let _guard = mac::transition()?;
    #[cfg(target_os = "macos")]
    if !enabled {
        if monitor::armed(&app) || access(&app, DesktopStore::snapshot)?.protection.is_some() {
            return Err(
                "Turn off protection with Touch ID or password before withdrawing consent.",
            );
        }
        enroll::cancel(&app)?;
    }
    save(&app, Change::Consent(enabled))
}
#[tauri::command]
async fn set_profile(window: WebviewWindow, profile: Profile) -> Reply<()> {
    #[cfg(target_os = "macos")]
    let _guard = mac::idle(window.app_handle())?;
    if monitor::armed(window.app_handle()) {
        return Err(
            "Turn off protection before changing the profile. It applies when protection starts.",
        );
    }
    authorize(window.clone(), Operation::UpdateProfile).await?;
    save(window.app_handle(), Change::Profile(profile))
}
/// Lengthening the delay weakens protection, so it needs the same
/// verification as a profile change, and applies when protection starts.
#[tauri::command]
async fn set_lock_delay(window: WebviewWindow, delay_ms: Option<u32>) -> Reply<()> {
    #[cfg(target_os = "macos")]
    let _guard = mac::idle(window.app_handle())?;
    if monitor::armed(window.app_handle()) {
        return Err(
            "Turn off protection before changing the lock delay. It applies when protection starts.",
        );
    }
    if delay_ms.is_some_and(|d| !fs_security::policy::ABSENCE_CHOICES_MS.contains(&d)) {
        return Err("Choose one of the offered lock delays.");
    }
    authorize(window.clone(), Operation::UpdateProfile).await?;
    save(window.app_handle(), Change::LockDelay(delay_ms))
}
#[tauri::command]
async fn set_startup(window: WebviewWindow, enabled: bool) -> Reply<()> {
    #[cfg(target_os = "macos")]
    let _guard = mac::transition()?;
    authorize(window.clone(), Operation::ChangeStartup).await?;
    #[cfg(any(windows, target_os = "macos"))]
    {
        #[cfg(target_os = "macos")]
        mac::login::update(window.app_handle(), enabled)?;
        #[cfg(windows)]
        {
            let manager = window.app_handle().autolaunch();
            if enabled {
                manager.enable()
            } else {
                manager.disable()
            }
            .map_err(|_| "Windows could not update launch at sign-in.")?;
        }
        save(
            window.app_handle(),
            Change::Record(if enabled {
                Code::StartupEnabled
            } else {
                Code::StartupDisabled
            }),
        )
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = enabled;
        Err("Requires Windows or macOS.")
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
    let local = access(&app, DesktopStore::snapshot)?;
    let delay = demo::run(local.profile, local.lock_delay_ms)?;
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
    use fs_platform::{MacLocker, ScreenLocker};
    platform::lock_access(true)?;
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
fn reopen_after_accessibility(app: AppHandle) -> Reply<()> {
    #[cfg(target_os = "macos")]
    {
        let _guard = mac::idle(&app)?;
        app.request_restart();
        Ok(())
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = app;
        Err("Accessibility setup requires macOS.")
    }
}

/// Where to get a newer IDAR. IDAR never fetches anything itself: the owner's
/// browser or the App Store opens this, so the app stays offline.
const UPDATES_URL: &str = "https://idar.isauthrisk.com/support.html#updates";
#[cfg(target_os = "macos")]
const STORE_UPDATES_URL: &str = "macappstore://showUpdatesPage";

#[tauri::command]
fn open_updates(app: AppHandle) -> Reply<()> {
    use tauri_plugin_opener::OpenerExt;
    #[cfg(target_os = "macos")]
    let url = if mac::STORE_BUILD {
        STORE_UPDATES_URL
    } else {
        UPDATES_URL
    };
    #[cfg(not(target_os = "macos"))]
    let url = UPDATES_URL;
    app.opener().open_url(url, None::<&str>).map_err(
        |_| "IDAR could not open the updates page. Visit idar.isauthrisk.com/support.html.",
    )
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
    let app = window.app_handle();
    #[cfg(target_os = "macos")]
    let _guard = mac::transition()?;
    let remembered = access(app, DesktopStore::snapshot)?.protection.is_some();
    if !monitor::armed(app) && !remembered {
        return Ok(());
    }
    authorize(window.clone(), Operation::DisableProtection).await?;
    monitor::disarm(window.app_handle(), true)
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
            && monitor::disarm(&app, false).is_ok()
        {
            app.exit(0);
        } else {
            show(&app);
        }
    });
}

/// A canceled prompt changes nothing. Any other refusal opens the window,
/// where the dashboard shows the current state.
fn pause(app: &AppHandle, minutes: u64) {
    // Windows Hello parents its dialog to the main window.
    #[cfg(windows)]
    show(app);
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        if let Err(e) = monitor::pause(&app, minutes).await
            && e != monitor::CANCELED
        {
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
    // Used from Rust only, to open the fixed updates address. The window has
    // no opener permission, so the page cannot open arbitrary URLs.
    let builder = builder.plugin(tauri_plugin_opener::init());
    #[cfg(any(windows, target_os = "macos"))]
    let autostart = tauri_plugin_autostart::Builder::new().arg(AUTOSTART);
    // Keep the old LaunchAgent accessible for authenticated migration and removal.
    #[cfg(target_os = "macos")]
    let autostart = autostart.macos_launcher(tauri_plugin_autostart::MacosLauncher::LaunchAgent);
    #[cfg(windows)]
    let builder = builder.plugin(autostart.build());
    #[cfg(target_os = "macos")]
    let builder = if mac::STORE_BUILD {
        builder
    } else {
        builder.plugin(autostart.build())
    };
    builder
        .invoke_handler(tauri::generate_handler![
            get_status,
            list_cameras,
            select_camera,
            shield::list_shield_apps,
            shield::set_shield,
            shield::set_meeting,
            shield::simulate_shield,
            set_consent,
            set_profile,
            set_lock_delay,
            set_startup,
            set_retention,
            clear_activity,
            export_activity,
            simulate,
            test_verification,
            lock_now,
            reopen_after_accessibility,
            open_updates,
            annual_plan,
            arm,
            disarm,
            resume_monitoring,
            enrollment_status,
            begin_enrollment,
            start_enrollment_scan,
            commit_enrollment,
            cancel_enrollment,
            delete_enrollment
        ])
        .setup(|app| {
            #[cfg(idar_store)]
            unsafe {
                subscription::idar_listen()
            };
            let store = DesktopStore::open(app.path().app_local_data_dir()?).ok();
            app.manage(Mutex::new(store));
            let item =
                |id: &str, label: &str, on| MenuItem::with_id(app, id, label, on, None::<&str>);
            let status = item("status", "Protection off", false)?;
            #[cfg(not(target_os = "macos"))]
            app.manage(shield::Meeting::default());
            app.manage(enroll::Enroller::default());
            app.manage(monitor::Monitor::default());
            if std::env::args().any(|a| a == AUTOSTART)
                && let Some(window) = app.get_webview_window("main")
            {
                let _ = window.hide();
            }
            #[cfg(not(target_os = "macos"))]
            tauri::async_runtime::spawn(monitor::restore(app.handle().clone()));
            // Screen lock, unlock, sleep and wake confirm and reset protection.
            #[cfg(target_os = "macos")]
            {
                let handle = app.handle().clone();
                fs_platform::macos_session::observe(move |event| monitor::session(&handle, event));
            }
            #[cfg(windows)]
            {
                let handle = app.handle().clone();
                platform::observe(move |event| monitor::session(&handle, event));
            }
            let open = item("open", "Open IDAR", true)?;
            let lock = item("lock", "Lock now", cfg!(any(windows, target_os = "macos")))?;
            let choices = PAUSES
                .iter()
                .map(|m| item(&format!("pause-{m}"), &format!("For {m} minutes"), true))
                .collect::<Result<Vec<_>, _>>()?;
            let choices: Vec<&dyn tauri::menu::IsMenuItem<tauri::Wry>> = choices
                .iter()
                .map(|c| c as &dyn tauri::menu::IsMenuItem<tauri::Wry>)
                .collect();
            let pause =
                Submenu::with_id_and_items(app, "pause", "Pause protection", false, &choices)?;
            let resume = item("resume", "Resume protection", false)?;
            let quit = item("quit", "Quit IDAR", true)?;
            let sep = PredefinedMenuItem::separator(app)?;
            let menu =
                Menu::with_items(app, &[&status, &open, &lock, &pause, &resume, &sep, &quit])?;
            app.manage(Tray {
                status,
                pause,
                resume,
            });
            #[cfg(target_os = "macos")]
            let icon = tauri::include_image!("icons/tray.png");
            #[cfg(not(target_os = "macos"))]
            let icon = tauri::include_image!("icons/32x32.png");
            TrayIconBuilder::with_id("main")
                // A template image on macOS; a plain icon elsewhere.
                .icon_templated(icon)
                .tooltip("IDAR · Protection off")
                .menu(&menu)
                .on_menu_event(|app, event| match event.id().as_ref() {
                    "open" => show(app),
                    "lock" => {
                        if request_lock(app).is_err() {
                            show(app)
                        }
                    }
                    "quit" => crate::quit(app),
                    "resume" => {
                        let _ = monitor::end_pause(app);
                    }
                    id => {
                        if let Some(minutes) = id
                            .strip_prefix("pause-")
                            .and_then(|m| m.parse().ok())
                            .filter(|m| PAUSES.contains(m))
                        {
                            crate::pause(app, minutes)
                        }
                    }
                })
                .build(app)?;
            // Even immediate restore failures need a ready tray and session observer.
            #[cfg(target_os = "macos")]
            tauri::async_runtime::spawn(monitor::restore(app.handle().clone()));
            Ok(())
        })
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event
                && window.hide().is_ok()
            {
                #[cfg(target_os = "macos")]
                let _ = enroll::cancel(window.app_handle());
                api.prevent_close();
            }
        })
        .build(tauri::generate_context!())
        .expect("failed to build IDAR")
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

/// Tauri refuses any command missing from the build manifest or the
/// capability at runtime, and mocked UI tests cannot notice. Keep all three
/// lists identical.
#[test]
fn every_handler_is_allowed() {
    use std::collections::BTreeSet;
    let between = |text: &'static str, start: &str, end: &str| {
        let from = text.find(start).expect("start marker") + start.len();
        let len = text[from..].find(end).expect("end marker");
        &text[from..from + len]
    };
    let names = |list: &str| -> BTreeSet<String> {
        list.split(',')
            .map(|n| {
                n.trim()
                    .trim_matches('"')
                    .rsplit("::")
                    .next()
                    .unwrap_or("")
                    .to_string()
            })
            .filter(|n| !n.is_empty())
            .collect()
    };
    let handlers = names(between(include_str!("main.rs"), "generate_handler![", "]"));
    let manifest = names(between(include_str!("../build.rs"), "commands(&[", "]"));
    let allowed: BTreeSet<String> = names(between(
        include_str!("../capabilities/main.json"),
        "\"permissions\": [",
        "]",
    ))
    .into_iter()
    .map(|p| p.trim_start_matches("allow-").replace('-', "_"))
    .collect();
    assert!(handlers.contains("arm"));
    assert_eq!(handlers, manifest);
    assert_eq!(handlers, allowed);
}
