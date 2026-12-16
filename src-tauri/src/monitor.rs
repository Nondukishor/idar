//! Live protection: camera, face models, policy worker and watchdog.
//!
//! macOS and Windows. A lock request posts the system Lock Screen shortcut
//! (macOS) or calls `LockWorkStation` (Windows), and is confirmed only by the
//! OS lock notification. In dry-run
//! mode it instead records an event and is confirmed as a simulated session
//! lock. macOS dry runs also simulate app hiding. The owner threshold is experimental.
use serde::Serialize;
use tauri::AppHandle;

type Reply<T> = Result<T, &'static str>;

/// The owner dismissed the verification prompt. Not worth surfacing.
pub const CANCELED: &str = "Verification was canceled or unsuccessful. Protection stays on.";

/// "14:32" for the tray countdown.
fn clock(seconds: u64) -> String {
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct View {
    /// Policy state, camelCase.
    state: &'static str,
    reason: Option<&'static str>,
    camera: bool,
    dry_run: bool,
    liveness: bool,
    threshold: f32,
    /// Milliseconds since the owner was last matched, if ever.
    last_owner_ms: Option<u64>,
    /// Seconds left while paused.
    pause_seconds: Option<u64>,
    next_check_seconds: Option<u64>,
}
#[cfg(not(target_os = "macos"))]
impl View {
    pub fn camera(&self) -> bool {
        self.camera
    }
}

#[cfg(any(windows, target_os = "macos"))]
pub use live::*;
#[cfg(any(windows, target_os = "macos"))]
mod live {
    use super::*;
    use crate::enroll::{BANDS, DETECTOR, LIVENESS, RECOGNIZER, RUNTIME, missing, model_dir};
    use crate::platform::{self, DeviceId};
    use fs_camera::{CameraError, Frame, Stream, native};
    use fs_face_engine::{
        LivenessDetector,
        minifas::{Bands, MiniFas},
        sface::SFace,
        yunet::YuNet,
    };
    use fs_monitor::{
        CaptureUnavailable, Lifecycle, Worker,
        cadence::{Cadence, Rates},
        pipeline::{Beats, Engine, Frames, Gates, run},
        watchdog::{Supervisor, Watchdog},
    };
    use fs_platform::{PlatformError, ScreenLocker, SessionEvent};
    use fs_security::{
        State,
        matching::Matcher,
        policy::{Event, Profile, Reason, Settings, Status},
    };
    use fs_storage::{
        StoreError,
        desktop::{Change, Code, DesktopStore, Profile as Preference, Reason as Cause, Remembered},
    };
    use std::{
        path::Path,
        sync::{
            Arc, Mutex,
            atomic::{AtomicBool, Ordering},
            mpsc::{Receiver, RecvTimeoutError, Sender, channel},
        },
        thread::{self, JoinHandle},
        time::{Duration, Instant},
    };
    use tauri::Manager;

    /// A stalled capture or inference loop is treated as a failure after this.
    const WATCHDOG: Duration = Duration::from_secs(3);
    /// Detector score floor. Lower than the quality gate so bystanders count.
    #[cfg(windows)]
    const DETECTION: f32 = 0.6;

    enum Command {
        Restart,
        Stop,
        /// The policy reported a critical fault, with its reason.
        Fault(Option<Cause>),
        DryRunLock,
        /// A real lock request was posted (true) or refused (false).
        Requested(bool),
        Session(SessionEvent),
        Watchdog,
        Shutdown,
    }

    struct Hooks(Sender<Command>);
    impl Lifecycle for Hooks {
        fn restart_capture(&mut self) -> Result<(), CaptureUnavailable> {
            self.0
                .send(Command::Restart)
                .map_err(|_| CaptureUnavailable)
        }
        fn stop_capture(&mut self) {
            let _ = self.0.send(Command::Stop);
        }
        fn critical_fault(&mut self, status: Status) {
            let why = status.reason.or(status.last_failure).map(Cause::from);
            let _ = self.0.send(Command::Fault(why));
        }
    }
    /// Dry run never locks: the controller records the request and confirms
    /// it to the policy as a simulated session lock. Real posts the system
    /// shortcut; the OS lock notification confirms it.
    enum Locker {
        DryRun(Sender<Command>),
        Real(Sender<Command>),
    }
    impl ScreenLocker for Locker {
        fn request_lock(&mut self) -> Result<(), PlatformError> {
            match self {
                Self::DryRun(tx) => tx
                    .send(Command::DryRunLock)
                    .map_err(|_| PlatformError::RequestFailed),
                Self::Real(tx) => {
                    let result = platform::lock();
                    let _ = tx.send(Command::Requested(result.is_ok()));
                    result
                }
            }
        }
    }

    struct Live {
        stream: Stream,
        max_age: Duration,
    }
    impl Frames for Live {
        fn next(&mut self) -> Result<Frame, CameraError> {
            self.stream.next_fresh(Duration::from_secs(4), self.max_age)
        }
    }

    type Shared = Arc<Mutex<Engine<YuNet, SFace>>>;

    struct Armed {
        tx: Sender<Command>,
        worker: Worker,
        beats: Beats,
        #[cfg(windows)]
        camera: Arc<AtomicBool>,
        origin: Instant,
        liveness: bool,
        dry_run: bool,
        controller: Option<JoinHandle<()>>,
    }
    impl Drop for Armed {
        fn drop(&mut self) {
            let _ = self.tx.send(Command::Shutdown);
            if let Some(t) = self.controller.take() {
                let _ = t.join();
            }
        }
    }

    /// The armed pipeline, and why remembered protection last failed to start.
    #[derive(Default)]
    pub struct Monitor(Mutex<Option<Armed>>, Mutex<Option<&'static str>>);
    const BUSY: &str = "Protection state is unavailable. Restart IDAR.";

    pub fn armed(app: &AppHandle) -> bool {
        app.state::<Monitor>()
            .0
            .lock()
            .map(|a| a.is_some())
            .unwrap_or(true)
    }

    const NO_LIVENESS: &str = "Release builds require the liveness model. Protection stays off.";

    /// Reads `SPOOF_MAX LIVE_MIN`. The app ships no default bands.
    pub(crate) fn parse_bands(text: &str) -> Option<Bands> {
        let mut fields = text.split_ascii_whitespace().map(str::parse::<f32>);
        match (fields.next(), fields.next(), fields.next()) {
            (Some(Ok(spoof_max)), Some(Ok(live_min)), None) => Bands::new(spoof_max, live_min).ok(),
            _ => None,
        }
    }

    /// Which liveness files are installed. Both or neither; one alone is an error.
    fn liveness_installed(dir: &Path) -> Reply<bool> {
        match (dir.join(LIVENESS).is_file(), dir.join(BANDS).is_file()) {
            (true, true) => Ok(true),
            (false, false) => Ok(false),
            (true, false) => {
                Err("The liveness model needs its calibrated bands file. Protection stays off.")
            }
            (false, true) => Err(
                "Liveness bands are installed without the liveness model. Protection stays off.",
            ),
        }
    }

    pub(crate) fn load_liveness(
        runtime: &Path,
        dir: &Path,
    ) -> Reply<Box<dyn LivenessDetector + Send>> {
        let text =
            std::fs::read_to_string(dir.join(BANDS)).map_err(|_| "Cannot read liveness bands.")?;
        #[cfg(target_os = "macos")]
        crate::mac::profile().verify_bands(text.as_bytes())?;
        let bands = parse_bands(&text)
            .ok_or("The liveness bands file is invalid. Expected SPOOF_MAX LIVE_MIN.")?;
        let model = MiniFas::load(runtime, &dir.join(LIVENESS), bands)
            .map_err(|_| "The liveness model failed verification against the manifest.")?;
        Ok(Box::new(model))
    }

    /// The longest a frame may wait before the stream counts as stale. Strict
    /// stays tight. Balanced with a delay of 3 s or more allows 2 s, which
    /// lets settled checks space out and saves power; it stays below the delay.
    fn freshness(preference: Preference, absence: Duration) -> Duration {
        Duration::from_millis(match preference {
            Preference::Strict => 400,
            Preference::Balanced if absence >= Duration::from_secs(3) => 2000,
            Preference::Balanced => 1000,
        })
    }

    /// Policy settings for a profile and the owner's lock delay, if chosen.
    pub(crate) fn settings(
        preference: Preference,
        liveness: bool,
        delay_ms: Option<u32>,
    ) -> Settings {
        let ms = Duration::from_millis;
        let profile = match preference {
            Preference::Strict => Profile::Strict,
            #[cfg(target_os = "macos")]
            Preference::Balanced => Profile::BalancedPeriodic,
            #[cfg(windows)]
            Preference::Balanced => Profile::Balanced,
        };
        let absence = delay_ms.map(|d| ms(d.into())).unwrap_or(profile.absence());
        Settings {
            profile,
            absence,
            // Covers camera start-up and the first match after arming or unlock.
            startup: ms(10_000),
            freshness: freshness(preference, absence),
            // Default to lock until a verified shield configuration is attached.
            restore_after: None,
            bystander: ms(1000),
            // The OS lock notification can take a moment after the shortcut.
            confirmation: ms(3000),
            retry_delay: ms(500),
            attempts: 3,
            max_pause: ms(15 * 60_000),
            // Development only: the policy refuses this in release builds.
            allow_unavailable_liveness: !liveness,
        }
    }

    pub(crate) fn template_error(e: StoreError) -> &'static str {
        match e {
            StoreError::Missing => "Enroll your face before turning on protection.",
            StoreError::Corrupt | StoreError::InvalidEnrollment => {
                "The saved enrollment is unreadable. Replace it in Setup."
            }
            _ => platform::STORE_LOCKED,
        }
    }

    pub async fn arm(
        app: AppHandle,
        consent: bool,
        preference: Preference,
        dry_run: bool,
    ) -> Reply<()> {
        start_monitoring(app, consent, preference, dry_run, true).await
    }

    async fn start_monitoring(
        app: AppHandle,
        consent: bool,
        preference: Preference,
        dry_run: bool,
        _interactive: bool,
    ) -> Reply<()> {
        #[cfg(target_os = "macos")]
        let _guard = crate::mac::idle(&app)?;
        #[cfg(target_os = "macos")]
        let local = crate::access(&app, DesktopStore::snapshot)?;
        #[cfg(target_os = "macos")]
        if local.profile != preference || local.consent != consent {
            return Err("Settings changed. Start protection again.");
        }
        if !consent {
            return Err("Record camera consent before turning on protection.");
        }
        if armed(&app) {
            return Err("Protection is already on.");
        }
        if !missing(&app).is_empty() {
            return Err("Model files are missing. See Setup › Enrollment.");
        }
        #[cfg(idar_store)]
        if !dry_run && crate::subscription::request("access").await? != "active" {
            return Err(
                "IDAR Annual is required for automatic protection. Subscribe or restore purchases in Overview, or use dry run.",
            );
        }
        let dir = model_dir(&app).ok_or("The app data folder is unavailable.")?;
        // Refuse before any permission prompt, not after the camera opens.
        if !liveness_installed(&dir)? && !cfg!(debug_assertions) {
            return Err(NO_LIVENESS);
        }
        #[cfg(target_os = "macos")]
        if !dry_run {
            platform::lock_access(_interactive)?;
        }
        let vault = platform::vault(&app)?;
        #[cfg(target_os="macos")]
        vault.migrate_if_needed().await.map_err(|e| match e {
            StoreError::Unauthorized=>"Enrollment migration canceled. Protection stays off. Retry when ready.",
            StoreError::InvalidEnrollment|StoreError::Corrupt=>"Keychain enrollment is unreadable or conflicts with the existing item. Review Setup before replacing it.",
            _=>"Could not verify the Keychain migration. Check Keychain access and retry. Protection stays off.",
        })?;
        #[cfg(target_os = "macos")]
        let camera_app = app.clone();
        // Model checks, the template read and the camera prompt can block.
        let (engine, device, settings, shield) = tauri::async_runtime::spawn_blocking(move || {
            let runtime = dir.join(RUNTIME);
            #[cfg(target_os = "macos")]
            crate::mac::verify_runtime(&runtime)?;
            #[cfg(target_os = "macos")]
            let detection = crate::mac::profile().detection;
            #[cfg(windows)]
            let detection = DETECTION;
            let detector = YuNet::load(&runtime, &dir.join(DETECTOR), detection)
                .map_err(|_| "The detector or ONNX Runtime failed verification.")?;
            let recognizer = SFace::load(&runtime, &dir.join(RECOGNIZER))
                .map_err(|_| "The recognition model failed verification against the manifest.")?;
            let liveness = match liveness_installed(&dir)? {
                true => Some(load_liveness(&runtime, &dir)?),
                false => None,
            };
            let settings = settings(preference, liveness.is_some(), local.lock_delay_ms);
            #[cfg(target_os = "macos")]
            let (settings, shield) = {
                let mut settings = settings;
                let approved =
                    preference == Preference::Balanced && vault.shield_approved(&local.shield);
                let shield =
                    crate::mac::configure_shield(&mut settings, local.shield, dry_run, approved)?;
                (settings, shield)
            };
            #[cfg(windows)]
            let shield = None;
            #[cfg(windows)]
            if !dry_run {
                platform::lock_access()?;
            }
            let (templates, _) = vault.load().map_err(template_error)?;
            #[cfg(target_os = "macos")]
            let (matcher, gates) = {
                let p = crate::mac::profile();
                (
                    Matcher::new(templates, p.accept, p.reject),
                    Gates {
                        min_confidence: p.monitor_confidence,
                        min_face_pixels: p.monitor_pixels as f32,
                    },
                )
            };
            #[cfg(windows)]
            let (matcher, gates) = (Matcher::development(templates), Gates::DEVELOPMENT);
            let matcher = matcher.map_err(
                |_| "The saved enrollment does not match this model. Replace it in Setup.",
            )?;
            native::request_access(Duration::from_secs(120))
                .map_err(|_| platform::CAMERA_DENIED)?;
            #[cfg(target_os = "macos")]
            let device = crate::mac::camera(&camera_app)?;
            #[cfg(windows)]
            let device = native::devices()
                .ok()
                .and_then(|d| d.into_iter().next())
                .map(|(id, _)| id)
                .ok_or("No camera was found.")?;
            let engine = Engine::new(detector, recognizer, liveness, matcher, gates);
            Ok::<_, &'static str>((engine, device, settings, shield))
        })
        .await
        .map_err(|_| "Protection could not start.")??;

        let state = app.state::<Monitor>();
        let mut slot = state.0.lock().map_err(|_| BUSY)?;
        if slot.is_some() {
            return Err("Protection is already on.");
        }
        let liveness = engine.has_liveness();

        let origin = Instant::now();
        let (tx, rx) = channel();
        let locker = if dry_run {
            Locker::DryRun(tx.clone())
        } else {
            Locker::Real(tx.clone())
        };
        let worker = Worker::spawn_with_shield(origin, settings, locker, Hooks(tx.clone()), shield)
            .map_err(|_| {
                if liveness {
                    "Protection could not start."
                } else {
                    NO_LIVENESS
                }
            })?;
        let beats = Beats::default();
        let mut watchdog = Watchdog::new(WATCHDOG, origin.elapsed()).ok_or(BUSY)?;
        watchdog.capture = beats.capture.clone();
        watchdog.inference = beats.inference.clone();
        let alarm = tx.clone();
        let supervisor = watchdog
            .spawn(origin, worker.clone(), move || {
                // The policy thread can no longer be trusted to act: lock directly.
                if !dry_run {
                    let _ = platform::lock();
                }
                let _ = alarm.send(Command::Watchdog);
            })
            .map_err(|_| "Protection could not start.")?;
        #[cfg(windows)]
        let camera = Arc::new(AtomicBool::new(false));
        let controller = Controller {
            #[cfg(target_os = "macos")]
            dry_run,
            app: app.clone(),
            origin,
            device,
            max_age: settings.freshness / 2,
            freshness: settings.freshness,
            engine: Arc::new(Mutex::new(engine)),
            worker: worker.clone(),
            beats: beats.clone(),
            #[cfg(windows)]
            camera: camera.clone(),
            supervisor: Some(supervisor),
            pipeline: None,
            shown: None,
        };
        let thread = thread::Builder::new()
            .name("facesentinel-monitor".into())
            .spawn(move || controller.run(rx))
            .map_err(|_| "Protection could not start.")?;
        *slot = Some(Armed {
            tx,
            worker,
            beats,
            #[cfg(windows)]
            camera,
            origin,
            liveness,
            dry_run,
            controller: Some(thread),
        });
        drop(slot);
        set_failure(&app, None);
        crate::save(&app, Change::Record(Code::ProtectionOn))?;
        crate::save(&app, Change::Remember(Some(Remembered { dry_run })))
    }

    fn set_failure(app: &AppHandle, value: Option<&'static str>) {
        if let Ok(mut f) = app.state::<Monitor>().1.lock() {
            *f = value;
        }
    }
    /// Why remembered protection did not start at launch, until it next starts.
    pub fn failure(app: &AppHandle) -> Option<&'static str> {
        app.state::<Monitor>().1.lock().ok().and_then(|f| *f)
    }

    /// Turn remembered protection back on at launch. A failure is never
    /// silent: it is recorded, shown in the tray and the window opens.
    pub async fn restore(app: AppHandle) {
        let Ok(local) = crate::access(&app, DesktopStore::snapshot) else {
            #[cfg(target_os = "macos")]
            {
                set_failure(&app, Some(crate::STORE_ERROR));
                tray(&app, "Protection off · Settings unavailable");
                crate::show(&app);
            }
            return;
        };
        let Some(remembered) = local.protection else {
            return;
        };
        if let Err(e) = start_monitoring(
            app.clone(),
            local.consent,
            local.profile,
            remembered.dry_run,
            false,
        )
        .await
        {
            set_failure(&app, Some(e));
            let _ = crate::save(&app, Change::Record(Code::ProtectionFault));
            tray(&app, "Protection didn't start");
            crate::show(&app);
        }
    }

    /// The caller must have verified the owner for `Operation::DisableProtection`.
    /// `forget` also stops protection from being restored at the next launch;
    /// quitting keeps it remembered.
    pub fn disarm(app: &AppHandle, forget: bool) -> Reply<()> {
        if forget {
            crate::save(app, Change::Remember(None))?;
            set_failure(app, None);
        }
        let armed = app.state::<Monitor>().0.lock().map_err(|_| BUSY)?.take();
        if armed.is_none() {
            return Ok(());
        }
        drop(armed);
        tray(app, "Protection off");
        crate::save(app, Change::Record(Code::ProtectionOff))
    }

    /// Forward an OS session event to the policy. Called on the main thread,
    /// so it only enqueues.
    pub fn session(app: &AppHandle, event: SessionEvent) {
        let state = app.state::<Monitor>();
        if let Ok(slot) = state.0.lock()
            && let Some(armed) = slot.as_ref()
        {
            let _ = armed.tx.send(Command::Session(event));
        }
    }

    /// After a dry-run lock, or if the unlock notification was missed, act as
    /// if the session unlocked. Verification starts again from the beginning.
    /// Also ends a pause early.
    pub fn resume(app: &AppHandle) -> Reply<()> {
        let state = app.state::<Monitor>();
        let slot = state.0.lock().map_err(|_| BUSY)?;
        let armed = slot.as_ref().ok_or("Protection is off.")?;
        let current = armed.worker.status().map(|s| s.state);
        if current == Some(State::Paused) {
            drop(slot);
            return end_pause(app);
        }
        if current != Some(State::Locked) {
            return Err("Monitoring is already running.");
        }
        armed
            .worker
            .session(SessionEvent::Unlocked)
            .map_err(|_| "Protection stopped. Turn it off and on again.")
    }

    fn worker(app: &AppHandle) -> Reply<Worker> {
        let state = app.state::<Monitor>();
        let slot = state.0.lock().map_err(|_| BUSY)?;
        Ok(slot.as_ref().ok_or("Protection is off.")?.worker.clone())
    }

    #[cfg(target_os = "macos")]
    pub fn meeting_seconds(app: &AppHandle) -> u64 {
        let state = app.state::<Monitor>();
        let Ok(slot) = state.0.lock() else { return 0 };
        let Some(armed) = slot.as_ref() else { return 0 };
        armed
            .worker
            .status()
            .and_then(|s| s.meeting_until)
            .map_or(0, |end| {
                end.saturating_sub(armed.origin.elapsed())
                    .as_secs_f64()
                    .ceil() as u64
            })
    }

    #[cfg(target_os = "macos")]
    pub async fn meeting(app: &AppHandle, minutes: u16) -> Reply<()> {
        let worker = worker(app)?;
        if minutes == 0 {
            worker.try_submit(Event::EndMeeting).map_err(|_| BUSY)?;
        } else {
            let local = crate::access(app, DesktopStore::snapshot)?;
            if minutes > 60 || local.profile != Preference::Balanced || local.shield.apps.is_empty()
            {
                return Err("Choose Balanced, a saved app and a duration of 1 to 60 minutes.");
            }
            if !worker
                .status()
                .is_some_and(|s| s.state == State::Verified && s.meeting_until.is_none())
            {
                return Err("Start a meeting only when verified and no meeting is active.");
            }
            worker
                .request_meeting(&crate::authorizer(app), minutes)
                .await
                .map_err(|e| match e {
                    fs_monitor::WorkerError::Unauthorized => CANCELED,
                    _ => BUSY,
                })?;
        }
        // The worker can refuse if trust changed during the native prompt.
        tauri::async_runtime::spawn_blocking(move || {
            let end = Instant::now() + Duration::from_secs(1);
            while Instant::now() < end && worker.running() {
                if worker
                    .status()
                    .is_some_and(|s| s.meeting_until.is_some() == (minutes != 0))
                {
                    return Ok(());
                }
                thread::sleep(Duration::from_millis(20));
            }
            Err("The meeting change was not confirmed. Check protection status.")
        })
        .await
        .map_err(|_| BUSY)?
    }

    /// Pause for `minutes` after fresh Touch ID or password verification.
    /// The camera turns off and protection resumes by itself when the time is up.
    pub async fn pause(app: &AppHandle, minutes: u64) -> Reply<()> {
        let worker = worker(app)?;
        let not_verified = "Pausing needs IDAR to see you first. Face the camera, then try again.";
        if worker.status().map(|s| s.state) != Some(State::Verified) {
            return Err(not_verified);
        }
        worker
            .request_pause(&crate::authorizer(app), Duration::from_secs(minutes * 60))
            .await
            .map_err(|e| match e {
                fs_monitor::WorkerError::Unauthorized => CANCELED,
                _ => "Protection stopped. Turn it off and on again.",
            })?;
        // The policy accepts a pause only while the owner is still verified.
        let paused = tauri::async_runtime::spawn_blocking(move || {
            let deadline = Instant::now() + Duration::from_secs(1);
            while Instant::now() < deadline {
                if worker.status().map(|s| s.state) == Some(State::Paused) {
                    return true;
                }
                thread::sleep(Duration::from_millis(20));
            }
            false
        })
        .await
        .unwrap_or(false);
        if !paused {
            return Err(not_verified);
        }
        crate::save(app, Change::Record(Code::ProtectionPaused))
    }

    /// End a pause now. Verification starts again from the beginning.
    pub fn end_pause(app: &AppHandle) -> Reply<()> {
        let worker = worker(app)?;
        if worker.status().map(|s| s.state) != Some(State::Paused) {
            return Err("Protection is not paused.");
        }
        worker
            .submit(Event::EndPause)
            .map_err(|_| "Protection stopped. Turn it off and on again.")
    }

    pub fn view(app: &AppHandle) -> Option<View> {
        let state = app.state::<Monitor>();
        let slot = state.0.lock().ok()?;
        let armed = slot.as_ref()?;
        let status = armed.worker.status()?;
        let now = armed.origin.elapsed();
        Some(View {
            state: state_name(status.state),
            reason: status.reason.map(reason_name),
            #[cfg(windows)]
            camera: armed.camera.load(Ordering::Acquire),
            #[cfg(target_os = "macos")]
            camera: native::camera_active(),
            dry_run: armed.dry_run,
            liveness: armed.liveness,
            #[cfg(windows)]
            threshold: fs_security::matching::DEV_ACCEPT,
            #[cfg(target_os = "macos")]
            threshold: crate::mac::profile().accept,
            last_owner_ms: armed
                .beats
                .owner
                .last()
                .map(|t| now.saturating_sub(t).as_millis() as u64),
            next_check_seconds: status
                .next_check
                .map(|due| due.saturating_sub(now).as_secs_f64().ceil() as u64),
            pause_seconds: status
                .pause_remaining(now)
                .map(|d| d.as_secs_f64().ceil() as u64),
        })
    }

    fn state_name(s: State) -> &'static str {
        match s {
            State::Disabled => "disabled",
            State::Enrolling => "enrolling",
            State::Starting => "starting",
            State::Verified => "verified",
            State::Uncertain => "uncertain",
            State::Shielded => "shielded",
            State::LockRequested => "lockRequested",
            State::Locked => "locked",
            State::Fault => "fault",
            State::Paused => "paused",
        }
    }
    fn reason_name(r: Reason) -> &'static str {
        match r {
            Reason::StartupExpired => "startupExpired",
            Reason::OwnerMissing => "ownerMissing",
            Reason::Replacement => "replacement",
            Reason::Spoof => "spoof",
            Reason::AdditionalFace => "additionalFace",
            Reason::ShieldFailed => "shieldFailed",
            Reason::CameraFailed => "cameraFailed",
            Reason::InferenceFailed => "inferenceFailed",
            Reason::StaleStream => "staleStream",
            Reason::ClockRegression => "clockRegression",
            Reason::RequestRejected => "requestRejected",
            Reason::ConfirmationTimeout => "confirmationTimeout",
        }
    }
    #[cfg(target_os = "macos")]
    fn mac_tray_text(state: State, dry_run: bool) -> &'static str {
        if !dry_run {
            return tray_text(state);
        }
        match state {
            State::Locked | State::LockRequested => "Dry run · Would have locked",
            State::Shielded => "Dry run · Would hide apps",
            State::Starting => "Dry run · Looking for you",
            State::Verified => "Dry run · Verified",
            State::Uncertain => "Dry run · Not sure it's you",
            State::Fault => "Dry run · Protection fault",
            _ => "Dry run",
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn simulated_actions_are_identified_in_the_menu_bar() {
        for state in [
            State::Locked,
            State::LockRequested,
            State::Shielded,
            State::Verified,
        ] {
            assert!(mac_tray_text(state, true).starts_with("Dry run"));
            assert_eq!(mac_tray_text(state, false), tray_text(state));
        }
    }

    fn tray_text(s: State) -> &'static str {
        match s {
            State::Shielded => "Privacy shield active",
            State::Starting => "Protection on · Looking for you",
            State::Verified => "Protection on · Verified",
            State::Uncertain => "Protection on · Not sure it's you",
            State::LockRequested => "Locking",
            State::Locked => "Locked",
            State::Fault => "Protection fault",
            State::Paused => "Protection paused",
            _ => "Protection on",
        }
    }
    fn tray(app: &AppHandle, text: &str) {
        crate::Tray::show(app, text, None);
        crate::Tray::controls(app, false, false);
    }

    struct Controller {
        #[cfg(target_os = "macos")]
        dry_run: bool,
        app: AppHandle,
        origin: Instant,
        device: DeviceId,
        max_age: Duration,
        freshness: Duration,
        engine: Shared,
        worker: Worker,
        beats: Beats,
        #[cfg(windows)]
        camera: Arc<AtomicBool>,
        supervisor: Option<Supervisor>,
        pipeline: Option<(Arc<AtomicBool>, JoinHandle<()>)>,
        /// Last state and pause countdown shown in the tray.
        shown: Option<(State, Option<u64>)>,
    }
    impl Controller {
        fn run(mut self, rx: Receiver<Command>) {
            loop {
                match rx.recv_timeout(Duration::from_millis(250)) {
                    Ok(Command::Restart) => self.start(),
                    Ok(Command::Stop) => self.stop(),
                    Ok(Command::Fault(why)) => {
                        self.stop();
                        let _ = crate::save(&self.app, Change::Because(Code::ProtectionFault, why));
                    }
                    Ok(Command::DryRunLock) => {
                        let why = self.lock_reason();
                        let _ = crate::save(&self.app, Change::Because(Code::DryRunLock, why));
                        // Confirm as a session lock so the policy stops capture
                        // and waits for an unlock, as it would after a real lock.
                        let _ = self
                            .worker
                            .submit(fs_security::policy::Event::SessionLocked);
                    }
                    Ok(Command::Requested(ok)) => {
                        let code = if ok {
                            Code::LockSubmitted
                        } else {
                            Code::LockFailed
                        };
                        let why = self.lock_reason();
                        let _ = crate::save(&self.app, Change::Because(code, why));
                    }
                    Ok(Command::Session(event)) => {
                        let _ = self.worker.session(event);
                    }
                    Ok(Command::Watchdog) => {
                        // The policy thread stopped or hung. The supervisor
                        // already requested a real lock unless this is a dry run.
                        self.stop();
                        self.supervisor = None;
                        let _ = crate::save(&self.app, Change::Record(Code::ProtectionFault));
                        tray(&self.app, "Protection fault");
                        self.shown = Some((State::Fault, None));
                    }
                    Ok(Command::Shutdown) | Err(RecvTimeoutError::Disconnected) => break,
                    Err(RecvTimeoutError::Timeout) => {}
                }
                self.refresh_tray();
            }
            // Stop supervision before the worker handles go away.
            self.supervisor = None;
            self.stop();
        }
        /// The policy publishes its status before it calls the locker, so the
        /// latest status names why this lock was requested.
        fn lock_reason(&self) -> Option<Cause> {
            self.worker
                .status()
                .filter(|s| s.state == State::LockRequested)
                .and_then(|s| s.reason)
                .map(Cause::from)
        }
        fn refresh_tray(&mut self) {
            if self.supervisor.is_none() {
                return;
            }
            let Some(status) = self.worker.status() else {
                return;
            };
            let state = status.state;
            let left = status
                .pause_remaining(self.origin.elapsed())
                .or_else(|| {
                    status
                        .next_check
                        .map(|end| end.saturating_sub(self.origin.elapsed()))
                })
                .or_else(|| {
                    status
                        .meeting_until
                        .map(|end| end.saturating_sub(self.origin.elapsed()))
                })
                .map(|d| d.as_secs_f64().ceil() as u64);
            let previous = self.shown.map(|(s, _)| s);
            if self.shown == Some((state, left)) {
                return;
            }
            self.shown = Some((state, left));
            if previous == Some(State::Paused) && state != State::Paused {
                let _ = crate::save(&self.app, Change::Record(Code::ProtectionResumed));
            }
            #[cfg(target_os = "macos")]
            let label = mac_tray_text(state, self.dry_run);
            #[cfg(windows)]
            let label = tray_text(state);
            match left {
                Some(seconds) if status.next_check.is_some() => {
                    crate::Tray::show(
                        &self.app,
                        &format!("{label} · Next check in {seconds}s"),
                        None,
                    );
                }
                Some(seconds) if status.meeting_until.is_some() => {
                    let time = clock(seconds);
                    crate::Tray::show(
                        &self.app,
                        &format!("{label} · Meeting {time}"),
                        Some(&format!("Meeting {time}")),
                    );
                }
                Some(left) => {
                    let left = clock(left);
                    crate::Tray::show(
                        &self.app,
                        &format!("Protection paused · {left} left"),
                        Some(&left),
                    );
                }
                None => crate::Tray::show(&self.app, label, None),
            }
            if previous != Some(state) {
                crate::Tray::controls(&self.app, state == State::Verified, state == State::Paused);
            }
        }
        fn stop(&mut self) {
            if let Some((stop, thread)) = self.pipeline.take() {
                stop.store(true, Ordering::Release);
                let _ = thread.join();
            }
            #[cfg(windows)]
            self.camera.store(false, Ordering::Release);
        }
        fn start(&mut self) {
            self.stop();
            // Give the new capture a full watchdog window to deliver frames.
            let now = self.origin.elapsed();
            self.beats.capture.beat(now);
            self.beats.inference.beat(now);
            let stream = {
                let id = self.device.clone();
                fs_camera::spawn_capture_at(self.origin, move |o| native::Device::open(id, o))
            };
            let Ok(stream) = stream else {
                let _ = self.worker.submit(fs_security::policy::Event::CameraFailed);
                return;
            };
            let stop = Arc::new(AtomicBool::new(false));
            let (engine, worker, beats, flag) = (
                self.engine.clone(),
                self.worker.clone(),
                self.beats.clone(),
                stop.clone(),
            );
            #[cfg(windows)]
            let camera = self.camera.clone();
            let (max_age, freshness) = (self.max_age, self.freshness);
            #[cfg(windows)]
            camera.store(true, Ordering::Release);
            let thread = thread::Builder::new()
                .name("facesentinel-inference".into())
                .spawn(move || {
                    let mut frames = Live { stream, max_age };
                    if let (Ok(mut engine), Some(mut cadence)) = (
                        engine.lock(),
                        Cadence::new(Rates::for_freshness(freshness), freshness),
                    ) {
                        run(
                            &mut frames,
                            &mut engine,
                            &mut cadence,
                            &worker,
                            &beats,
                            &flag,
                        );
                    } else {
                        let _ = worker.submit(fs_security::policy::Event::InferenceFailed);
                    }
                    #[cfg(windows)]
                    camera.store(false, Ordering::Release);
                });
            match thread {
                Ok(t) => self.pipeline = Some((stop, t)),
                Err(_) => {
                    #[cfg(windows)]
                    self.camera.store(false, Ordering::Release);
                    let _ = self
                        .worker
                        .submit(fs_security::policy::Event::InferenceFailed);
                }
            }
        }
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
pub use other::*;
#[cfg(not(any(windows, target_os = "macos")))]
mod other {
    use super::*;
    use fs_storage::desktop::Profile as Preference;
    #[derive(Default)]
    pub struct Monitor {
        _unsupported: (),
    }
    pub fn armed(_: &AppHandle) -> bool {
        false
    }
    pub async fn arm(_: AppHandle, _: bool, _: Preference, _: bool) -> Reply<()> {
        Err("Live protection is available on macOS and Windows.")
    }
    pub fn disarm(_: &AppHandle, _: bool) -> Reply<()> {
        Ok(())
    }
    pub async fn restore(_: AppHandle) {}
    pub fn failure(_: &AppHandle) -> Option<&'static str> {
        None
    }
    pub fn resume(_: &AppHandle) -> Reply<()> {
        Err("Protection is off.")
    }
    pub async fn pause(_: &AppHandle, _: u64) -> Reply<()> {
        Err("Protection is off.")
    }
    pub fn end_pause(_: &AppHandle) -> Reply<()> {
        Err("Protection is off.")
    }
    pub fn view(_: &AppHandle) -> Option<View> {
        None
    }
}

#[cfg(all(test, any(windows, target_os = "macos")))]
mod tests {
    use super::live::parse_bands;
    use fs_face_engine::Liveness;

    #[test]
    fn bands_file_takes_exactly_two_ordered_probabilities() {
        let bands = parse_bands("0.2 0.8\n").unwrap();
        assert_eq!(bands.classify(0.9), Liveness::Live);
        assert_eq!(bands.classify(0.1), Liveness::Spoof);
        assert_eq!(bands.classify(0.5), Liveness::Unavailable);
        for bad in [
            "",
            "0.2",
            "0.8 0.2",
            "0.5 0.5",
            "0.2 0.8 0.9",
            "0.2 x",
            "-1 0.8",
            "0.2 NaN",
        ] {
            assert!(parse_bands(bad).is_none(), "{bad:?}");
        }
    }
}
