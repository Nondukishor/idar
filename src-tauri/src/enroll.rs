//! Face enrollment on macOS and Windows. Each protected step asks for Touch
//! ID or the password, or Windows Hello / PIN. Frames stay in memory on the
//! capture thread. The candidate templates are written only to the login
//! keychain (macOS) or a DPAPI-encrypted per-user file (Windows).
use serde::Serialize;
#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
mod guide;
pub use guide::Step;
use tauri::{
    AppHandle, Manager,
    ipc::{Channel, InvokeResponseBody},
};

/// Live preview sent to the enrollment screen only while capturing. Frames
/// go to the window's memory and are never written anywhere.
pub type Preview = Channel<InvokeResponseBody>;

/// At most this many face boxes are sent with a preview frame.
#[cfg(any(windows, target_os = "macos"))]
const MAX_BOXES: usize = 8;

/// Downscale RGB to at most 320 px wide RGBA. Layout, little-endian:
/// width u16, height u16, box count u8, then per box x, y, w, h as u16 in
/// preview pixels, then the RGBA pixels.
#[cfg(any(windows, target_os = "macos"))]
fn preview_bytes(frame: &fs_camera::Frame, faces: &[fs_face_engine::Face]) -> Option<Vec<u8>> {
    frame.validate().ok()?;
    let step = (frame.width / 320).max(1) as usize;
    let (w, h) = (frame.width as usize / step, frame.height as usize / step);
    let (bw, bh) = (u16::try_from(w).ok()?, u16::try_from(h).ok()?);
    let boxes: Vec<[u16; 4]> = faces
        .iter()
        .take(MAX_BOXES)
        .filter_map(|f| {
            let [x, y, fw, fh] = f.bounds_xywh.map(|v| v / step as f32);
            if ![x, y, fw, fh].iter().all(|v| v.is_finite()) {
                return None;
            }
            let x0 = x.clamp(0., w as f32);
            let y0 = y.clamp(0., h as f32);
            let x1 = (x + fw).clamp(0., w as f32);
            let y1 = (y + fh).clamp(0., h as f32);
            (x1 > x0 && y1 > y0).then(|| [x0, y0, x1 - x0, y1 - y0].map(|v| v.round() as u16))
        })
        .collect();
    let mut out = Vec::with_capacity(5 + boxes.len() * 8 + w * h * 4);
    out.extend_from_slice(&bw.to_le_bytes());
    out.extend_from_slice(&bh.to_le_bytes());
    out.push(boxes.len() as u8);
    for b in &boxes {
        for v in b {
            out.extend_from_slice(&v.to_le_bytes());
        }
    }
    let bgr = matches!(frame.format, fs_camera::PixelFormat::Bgr8);
    for y in 0..h {
        for x in 0..w {
            let i = ((y * step) * frame.width as usize + x * step) * 3;
            let p = &frame.pixels[i..i + 3];
            let (r, g, b) = if bgr {
                (p[2], p[1], p[0])
            } else {
                (p[0], p[1], p[2])
            };
            out.extend_from_slice(&[r, g, b, 255]);
        }
    }
    Some(out)
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    #[test]
    fn preview_downscales_with_header() {
        let frame = fs_camera::Frame {
            captured_at: std::time::Duration::ZERO,
            sequence: 1,
            width: 640,
            height: 480,
            format: fs_camera::PixelFormat::Bgr8,
            pixels: [10u8, 20, 30].repeat(640 * 480),
        };
        let out = super::preview_bytes(&frame, &[]).unwrap();
        assert_eq!(&out[..5], &[64, 1, 240, 0, 0]);
        assert_eq!(out.len(), 5 + 320 * 240 * 4);
        assert_eq!(&out[5..9], &[30, 20, 10, 255]);

        let face = |bounds_xywh| fs_face_engine::Face {
            bounds_xywh,
            confidence: 0.95,
            landmarks: [[0.; 2]; 5],
        };
        // Halved to preview pixels; the second box is clipped at the right edge;
        // the third lies outside and is dropped.
        let out = super::preview_bytes(
            &frame,
            &[
                face([100., 60., 200., 240.]),
                face([600., 0., 100., 100.]),
                face([700., 0., 10., 10.]),
            ],
        )
        .unwrap();
        assert_eq!(out[4], 2);
        let u = |i: usize| u16::from_le_bytes([out[i], out[i + 1]]);
        assert_eq!([u(5), u(7), u(9), u(11)], [50, 30, 100, 120]);
        assert_eq!([u(13), u(15), u(17), u(19)], [300, 0, 20, 50]);
        assert_eq!(out.len(), 5 + 16 + 320 * 240 * 4);

        let mut bad = frame;
        bad.pixels.pop();
        assert!(super::preview_bytes(&bad, &[]).is_none());
    }
}

type Reply<T> = Result<T, &'static str>;

pub const TARGET: u8 = 7;
#[cfg(target_os = "macos")]
pub(crate) const RUNTIME: &str = "libonnxruntime.dylib";
#[cfg(not(target_os = "macos"))]
pub(crate) const RUNTIME: &str = "onnxruntime.dll";
pub(crate) const DETECTOR: &str = "face_detection_yunet_2023mar.onnx";
pub(crate) const RECOGNIZER: &str = "face_recognition_sface_2021dec_int8.onnx";
/// Optional for arming in development; release builds refuse to arm without it.
pub(crate) const LIVENESS: &str = "minifasnet_v2_2.7_80x80.onnx";
/// `SPOOF_MAX LIVE_MIN`, the bands the owner validated with `pad_report`.
pub(crate) const BANDS: &str = "liveness-bands.txt";

#[derive(Clone, Copy, Serialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
pub enum Phase {
    #[default]
    Idle,
    Capturing,
    Ready,
    Failed,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    supported: bool,
    enrolled: Option<bool>,
    model_dir: Option<String>,
    missing: Vec<&'static str>,
    phase: Phase,
    step: Step,
    samples: u8,
    target: u8,
    hint: Option<&'static str>,
}

/// Release bundles ship the models in their resources (scripts/fetch_models.py).
/// Otherwise, as in development, they live in the app data folder.
pub(crate) fn model_dir(app: &AppHandle) -> Option<std::path::PathBuf> {
    let bundled = app.path().resource_dir().ok().map(|d| d.join("models"));
    #[cfg(target_os = "macos")]
    if !cfg!(debug_assertions) {
        return bundled;
    }
    if let Some(dir) = bundled.filter(|d| d.join(DETECTOR).is_file()) {
        return Some(dir);
    }
    app.path()
        .app_local_data_dir()
        .ok()
        .map(|d| d.join("models"))
}
pub(crate) fn missing(app: &AppHandle) -> Vec<&'static str> {
    let dir = model_dir(app);
    #[cfg(target_os = "macos")]
    let required = [RUNTIME, DETECTOR, RECOGNIZER, LIVENESS, BANDS];
    #[cfg(not(target_os = "macos"))]
    let required = [RUNTIME, DETECTOR, RECOGNIZER];
    required
        .into_iter()
        .filter(|f| !dir.as_ref().is_some_and(|d| d.join(f).is_file()))
        .collect()
}

#[cfg(any(windows, target_os = "macos"))]
pub use live::*;
#[cfg(any(windows, target_os = "macos"))]
mod live {
    use super::*;
    use crate::platform::{self, Candidate};
    use fs_camera::{CameraError, native};
    use fs_face_engine::{FaceDetector, sface::SFace, yunet::YuNet};
    use fs_security::{EnrollmentError, Quality};
    use fs_storage::StoreError;
    use std::{
        sync::{
            Arc, Mutex,
            atomic::{AtomicBool, Ordering},
        },
        time::{Duration, Instant},
    };

    #[derive(Default)]
    struct Shared {
        phase: Phase,
        step: Step,
        samples: u8,
        hint: Option<&'static str>,
        candidate: Option<Candidate>,
    }
    #[derive(Default)]
    pub struct Enroller {
        shared: Arc<Mutex<Shared>>,
        cancel: Arc<AtomicBool>,
        /// Set when the owner presses Start on the camera preview.
        scan: Arc<AtomicBool>,
    }
    const BUSY: &str = "Enrollment state is unavailable. Restart IDAR.";

    #[cfg(target_os = "macos")]
    fn quality() -> Quality {
        let p = crate::mac::profile();
        Quality {
            min_confidence: p.enroll_confidence,
            min_face_pixels: p.enroll_pixels,
            min_pair_cosine: p.pair_cosine,
            min_sharpness: p.sharpness,
            max_age: Duration::from_millis(400),
            require_liveness: true,
        }
    }
    #[cfg(windows)]
    fn quality() -> Quality {
        Quality {
            min_confidence: 0.9,
            min_face_pixels: 96,
            min_pair_cosine: 0.5,
            min_sharpness: 15.,
            max_age: Duration::from_millis(400),
            require_liveness: cfg!(target_os = "macos"),
        }
    }
    fn hint(e: &EnrollmentError) -> &'static str {
        match e {
            EnrollmentError::Liveness => {
                "Liveness could not be confirmed. Face the camera in even light."
            }
            EnrollmentError::FaceCount => "Make sure only your face is in view.",
            EnrollmentError::Quality => "Move closer, face the camera and improve the light.",
            EnrollmentError::Inconsistent => {
                "That sample did not match the others. Hold still and try again."
            }
            EnrollmentError::Duplicate | EnrollmentError::Stale => "Hold on, capturing…",
            _ => "Face models failed on this frame.",
        }
    }

    pub fn report(app: &AppHandle) -> Reply<Report> {
        let state = app.state::<Enroller>();
        let s = state.shared.lock().map_err(|_| BUSY)?;
        Ok(Report {
            supported: true,
            enrolled: platform::vault(app).ok().and_then(|v| v.enrolled().ok()),
            model_dir: model_dir(app).map(|d| d.display().to_string()),
            missing: missing(app),
            phase: s.phase,
            step: s.step,
            samples: s.samples,
            target: TARGET,
            hint: s.hint,
        })
    }

    /// Starts the guided scan once the owner sees their face in the preview.
    pub fn start_scan(app: &AppHandle) -> Reply<()> {
        let state = app.state::<Enroller>();
        let s = state.shared.lock().map_err(|_| BUSY)?;
        if s.phase != Phase::Capturing {
            return Err("The camera is not on. Start enrollment again.");
        }
        state.scan.store(true, Ordering::Release);
        Ok(())
    }

    #[cfg(target_os = "macos")]
    pub fn pending(app: &AppHandle) -> Reply<bool> {
        let state = app.state::<Enroller>();
        let shared = state.shared.lock().map_err(|_| BUSY)?;
        Ok(matches!(shared.phase, Phase::Capturing | Phase::Ready))
    }
    pub async fn begin(app: AppHandle, consent: bool, preview: Preview) -> Reply<()> {
        if !consent {
            return Err("Record camera consent before enrolling.");
        }
        let state = app.state::<Enroller>();
        {
            let mut s = state.shared.lock().map_err(|_| BUSY)?;
            if s.phase == Phase::Capturing {
                return Err("Enrollment is already running.");
            }
            *s = Shared::default();
            state.cancel.store(false, Ordering::Release);
            state.scan.store(false, Ordering::Release);
        }
        if !missing(&app).is_empty() {
            return Err("Model files are missing. See the folder shown on this page.");
        }
        let dir = model_dir(&app).ok_or("The app data folder is unavailable.")?;
        // Verify the pinned models before asking the user for anything.
        let runtime = dir.join(RUNTIME);
        #[cfg(target_os = "macos")]
        crate::mac::verify_runtime(&runtime)?;
        let detector = YuNet::load(&runtime, &dir.join(DETECTOR), quality().min_confidence).map_err(|_| {
            "The detector or ONNX Runtime failed verification. Check the files and runtime version."
        })?;
        let recognizer = SFace::load(&runtime, &dir.join(RECOGNIZER))
            .map_err(|_| "The recognition model failed verification against the manifest.")?;
        #[cfg(target_os = "macos")]
        let liveness = Some(crate::monitor::load_liveness(&runtime, &dir)?);
        #[cfg(windows)]
        let liveness = None;
        let models = Models {
            detector,
            recognizer,
            liveness,
        };
        let candidate = platform::vault(&app)?
            .begin(quality())
            .await
            .map_err(|e| match e {
                StoreError::Unauthorized => {
                    "Verification was canceled or unsuccessful. The camera stayed off."
                }
                _ => "Enrollment could not start.",
            })?;
        {
            let mut s = state.shared.lock().map_err(|_| BUSY)?;
            if state.cancel.load(Ordering::Acquire) {
                return Err("Enrollment canceled. The camera stayed off.");
            }
            s.phase = Phase::Capturing;
            s.hint = Some("Waiting for camera access…");
        }
        let shared = state.shared.clone();
        let cancel = state.cancel.clone();
        let scan = state.scan.clone();
        std::thread::Builder::new()
            .name("enrollment".into())
            .spawn({
                let app = app.clone();
                move || capture(app, shared, cancel, scan, candidate, models, preview)
            })
            .map_err(|_| {
                if let Ok(mut s) = state.shared.lock() {
                    *s = Shared::default();
                }
                "Enrollment could not start."
            })?;
        Ok(())
    }

    struct Models {
        detector: YuNet,
        recognizer: SFace,
        liveness: Option<Box<dyn fs_face_engine::LivenessDetector + Send>>,
    }

    fn capture(
        _app: AppHandle,
        shared: Arc<Mutex<Shared>>,
        cancel: Arc<AtomicBool>,
        scan: Arc<AtomicBool>,
        mut candidate: Candidate,
        mut models: Models,
        preview: Preview,
    ) {
        let update = |f: &mut dyn FnMut(&mut Shared)| {
            if let Ok(mut s) = shared.lock() {
                f(&mut s)
            }
        };
        let fail = |text: &'static str| {
            update(&mut |s| {
                s.phase = Phase::Failed;
                s.hint = Some(text);
            })
        };
        if cancel.load(Ordering::Acquire) {
            return update(&mut |s| *s = Shared::default());
        }
        if native::request_access(Duration::from_secs(120)).is_err() {
            return fail(platform::CAMERA_DENIED);
        }
        if cancel.load(Ordering::Acquire) {
            return update(&mut |s| *s = Shared::default());
        }
        #[cfg(target_os = "macos")]
        let index = match crate::mac::camera(&_app) {
            Ok(id) => id,
            Err(e) => return fail(e),
        };
        #[cfg(windows)]
        let Some(index) = native::devices()
            .ok()
            .and_then(|d| d.into_iter().next())
            .map(|(i, _)| i)
        else {
            return fail("No camera was found.");
        };
        let origin = Instant::now();
        let Ok(mut stream) =
            fs_camera::spawn_capture_at(origin, move |o| native::Device::open(index, o))
        else {
            return fail("The camera could not be opened.");
        };
        let mut guide = guide::Guide::default();
        update(&mut |s| s.hint = Some(guide.instruction()));
        // The preview may wait a while for Start; the scan itself has 90 s.
        let wait_deadline = origin + Duration::from_secs(180);
        let mut scan_deadline: Option<Instant> = None;
        let mut last_accepted: Option<Instant> = None;
        let mut last_preview: Option<Instant> = None;
        let mut last_error: Option<&'static str> = None;
        let mut count = 0usize;
        let target = usize::from(TARGET);
        while guide.step() != Step::Done {
            if cancel.load(Ordering::Acquire) {
                return update(&mut |s| *s = Shared::default());
            }
            match scan_deadline {
                None if Instant::now() > wait_deadline => {
                    return fail(
                        "The camera turned off because the scan did not start. Try again.",
                    );
                }
                Some(d) if Instant::now() > d => {
                    return fail("Enrollment timed out. Try again in better light.");
                }
                _ => {}
            }
            let frame = match stream.next_fresh(Duration::from_secs(2), Duration::from_millis(200))
            {
                Ok(f) => f,
                Err(CameraError::Stale | CameraError::OutOfOrder) => continue,
                Err(CameraError::Timeout) => {
                    return fail(
                        "The camera sent no frames for several seconds. Close other apps using the camera and try again.",
                    );
                }
                Err(CameraError::InvalidFrame) => {
                    return fail("The camera delivered frames in an unexpected format.");
                }
                Err(CameraError::PermissionDenied) => return fail(platform::CAMERA_DENIED),
                Err(_) => return fail("The camera disconnected or is in use by another app."),
            };
            if scan_deadline.is_none() && scan.load(Ordering::Acquire) {
                scan_deadline = Some(Instant::now() + Duration::from_secs(90));
                guide.start();
            }
            // Detection here drives the preview boxes and the head-movement
            // guide only; enrollment detects again on the same frame.
            let faces = models.detector.detect(&frame).unwrap_or_default();
            let pose = match faces.as_slice() {
                [face] => guide::pose(&face.landmarks),
                _ => None,
            };
            guide.observe(pose, count, target, origin.elapsed());
            // About 15 previews per second. A closed window just drops them.
            if last_preview.is_none_or(|t| t.elapsed() >= Duration::from_millis(66))
                && let Some(bytes) = preview_bytes(&frame, &faces)
            {
                last_preview = Some(Instant::now());
                let _ = preview.send(InvokeResponseBody::Raw(bytes));
                let _ = preview.send(InvokeResponseBody::Json(guide.json(
                    count,
                    target,
                    faces.len(),
                )));
            }
            let scanning = scan_deadline.is_some() && guide.step() != Step::Done;
            // Space samples out so the movement adds variation.
            if scanning
                && count < target
                && !last_accepted.is_some_and(|t| t.elapsed() < Duration::from_millis(400))
            {
                match candidate.collect(
                    &frame,
                    || origin.elapsed(),
                    &mut models.detector,
                    &mut models.recognizer,
                    models
                        .liveness
                        .as_mut()
                        .map(|check| check.as_mut() as &mut dyn fs_face_engine::LivenessDetector),
                ) {
                    Ok(n) => {
                        count = n;
                        last_accepted = Some(Instant::now());
                        last_error = None;
                    }
                    Err(EnrollmentError::Duplicate | EnrollmentError::Stale) => {}
                    Err(e) => last_error = Some(hint(&e)),
                }
            }
            // Turned faces often miss a sample; that is expected, so sample
            // problems are shown only while looking straight ahead.
            let text = match (faces.len(), guide.step()) {
                (0, Step::Position | Step::Center | Step::Finish) => {
                    "Move your face into the oval."
                }
                (0, _) => "Keep your face in view of the camera.",
                (1, Step::Center | Step::Finish) => last_error.unwrap_or(guide.instruction()),
                (1, _) => guide.instruction(),
                _ => "Make sure only your face is in view.",
            };
            let (step, samples) = (guide.step(), u8::try_from(count).unwrap_or(TARGET));
            update(&mut |s| {
                s.step = step;
                s.samples = samples;
                s.hint = Some(text);
            });
        }
        // Dropping the stream ends capture before the candidate is offered.
        drop(stream);
        if let Ok(mut s) = shared.lock() {
            if cancel.load(Ordering::Acquire) {
                *s = Shared::default();
                return;
            }
            s.phase = Phase::Ready;
            s.hint = Some("Samples collected. The camera is off.");
            s.candidate = Some(candidate);
        }
    }

    pub async fn commit(app: AppHandle) -> Reply<()> {
        let state = app.state::<Enroller>();
        let candidate = {
            let mut s = state.shared.lock().map_err(|_| BUSY)?;
            if s.phase != Phase::Ready {
                return Err("No completed enrollment is waiting to be saved.");
            }
            s.candidate.take().ok_or(BUSY)?
        };
        let result = candidate.commit().await;
        let mut s = state.shared.lock().map_err(|_| BUSY)?;
        *s = Shared::default();
        result.map_err(|e| match e {
            StoreError::Unauthorized => {
                "Verification was canceled or unsuccessful. The samples were discarded and nothing was saved."
            }
            _ => platform::STORE_REFUSED,
        })
    }

    pub fn cancel(app: &AppHandle) -> Reply<()> {
        let state = app.state::<Enroller>();
        state.cancel.store(true, Ordering::Release);
        let mut s = state.shared.lock().map_err(|_| BUSY)?;
        if s.phase != Phase::Capturing {
            *s = Shared::default();
        }
        Ok(())
    }

    pub async fn delete(app: &AppHandle) -> Reply<()> {
        platform::vault(app)?.delete().await.map_err(|e| match e {
            StoreError::Unauthorized => "Verification was canceled or unsuccessful.",
            _ => platform::STORE_DELETE_FAILED,
        })
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
pub use other::*;
#[cfg(not(any(windows, target_os = "macos")))]
mod other {
    use super::*;
    const UNSUPPORTED: &str = "Enrollment in the app is available on macOS and Windows.";
    #[derive(Default)]
    pub struct Enroller {
        _unsupported: (),
    }
    pub fn report(app: &AppHandle) -> Reply<Report> {
        Ok(Report {
            supported: false,
            enrolled: None,
            model_dir: model_dir(app).map(|d| d.display().to_string()),
            missing: missing(app),
            phase: Phase::Idle,
            step: Step::Position,
            samples: 0,
            target: TARGET,
            hint: None,
        })
    }
    pub async fn begin(_: AppHandle, _: bool, _: Preview) -> Reply<()> {
        Err(UNSUPPORTED)
    }
    pub async fn commit(_: AppHandle) -> Reply<()> {
        Err(UNSUPPORTED)
    }
    pub fn cancel(_: &AppHandle) -> Reply<()> {
        Ok(())
    }
    pub fn start_scan(_: &AppHandle) -> Reply<()> {
        Err(UNSUPPORTED)
    }
    pub async fn delete(_: &AppHandle) -> Reply<()> {
        Err(UNSUPPORTED)
    }
}
