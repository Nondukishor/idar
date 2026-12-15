//! Face enrollment on macOS. Each protected step asks for Touch ID or the
//! account password. Frames stay in memory on the capture thread and the
//! candidate templates are written only to the login keychain.
use serde::Serialize;
use tauri::{
    AppHandle, Manager,
    ipc::{Channel, InvokeResponseBody},
};

/// Live preview sent to the enrollment screen only while capturing. Frames
/// go to the window's memory and are never written anywhere.
pub type Preview = Channel<InvokeResponseBody>;

/// Downscale RGB to at most 320 px wide RGBA with a 4-byte header
/// (width, height as little-endian u16).
#[cfg(target_os = "macos")]
fn preview_bytes(frame: &fs_camera::Frame) -> Option<Vec<u8>> {
    frame.validate().ok()?;
    let step = (frame.width / 320).max(1) as usize;
    let (w, h) = (frame.width as usize / step, frame.height as usize / step);
    let (bw, bh) = (u16::try_from(w).ok()?, u16::try_from(h).ok()?);
    let mut out = Vec::with_capacity(4 + w * h * 4);
    out.extend_from_slice(&bw.to_le_bytes());
    out.extend_from_slice(&bh.to_le_bytes());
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
        let out = super::preview_bytes(&frame).unwrap();
        assert_eq!(&out[..4], &[64, 1, 240, 0]);
        assert_eq!(out.len(), 4 + 320 * 240 * 4);
        assert_eq!(&out[4..8], &[30, 20, 10, 255]);
        let mut bad = frame;
        bad.pixels.pop();
        assert!(super::preview_bytes(&bad).is_none());
    }
}

type Reply<T> = Result<T, &'static str>;

pub const TARGET: u8 = 7;
#[cfg(target_os = "macos")]
const RUNTIME: &str = "libonnxruntime.dylib";
#[cfg(not(target_os = "macos"))]
const RUNTIME: &str = "onnxruntime.dll";
const DETECTOR: &str = "face_detection_yunet_2023mar.onnx";
const RECOGNIZER: &str = "face_recognition_sface_2021dec_int8.onnx";

#[derive(Clone, Copy, Serialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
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
    samples: u8,
    target: u8,
    hint: Option<&'static str>,
}

fn model_dir(app: &AppHandle) -> Option<std::path::PathBuf> {
    app.path()
        .app_local_data_dir()
        .ok()
        .map(|d| d.join("models"))
}
fn missing(app: &AppHandle) -> Vec<&'static str> {
    let dir = model_dir(app);
    [RUNTIME, DETECTOR, RECOGNIZER]
        .into_iter()
        .filter(|f| !dir.as_ref().is_some_and(|d| d.join(f).is_file()))
        .collect()
}

#[cfg(target_os = "macos")]
pub use mac::*;
#[cfg(target_os = "macos")]
mod mac {
    use super::*;
    use fs_camera::{CameraError, native};
    use fs_face_engine::{sface::SFace, yunet::YuNet};
    use fs_security::{EnrollmentError, Quality};
    use fs_storage::{MacEnrollment, MacVault, StoreError};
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
        samples: u8,
        hint: Option<&'static str>,
        candidate: Option<MacEnrollment>,
    }
    #[derive(Default)]
    pub struct Enroller {
        shared: Arc<Mutex<Shared>>,
        cancel: Arc<AtomicBool>,
    }
    const BUSY: &str = "Enrollment state is unavailable. Restart FaceSentinel.";

    /// Development gates only. They are not a calibrated security boundary.
    fn quality() -> Quality {
        Quality {
            min_confidence: 0.9,
            min_face_pixels: 96,
            min_pair_cosine: 0.5,
            min_sharpness: 15.,
            max_age: Duration::from_millis(400),
            require_liveness: false,
        }
    }
    fn hint(e: &EnrollmentError) -> &'static str {
        match e {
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
            enrolled: MacVault::default().enrolled().ok(),
            model_dir: model_dir(app).map(|d| d.display().to_string()),
            missing: missing(app),
            phase: s.phase,
            samples: s.samples,
            target: TARGET,
            hint: s.hint,
        })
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
        }
        if !missing(&app).is_empty() {
            return Err("Model files are missing. See the folder shown on this page.");
        }
        let dir = model_dir(&app).ok_or("The app data folder is unavailable.")?;
        // Verify the pinned models before asking the user for anything.
        let runtime = dir.join(RUNTIME);
        let detector = YuNet::load(&runtime, &dir.join(DETECTOR), 0.9).map_err(|_| {
            "The detector or ONNX Runtime failed verification. Check the files and runtime version."
        })?;
        let recognizer = SFace::load(&runtime, &dir.join(RECOGNIZER))
            .map_err(|_| "The recognition model failed verification against the manifest.")?;
        let candidate = MacVault::default()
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
            s.phase = Phase::Capturing;
            s.hint = Some("Waiting for camera access…");
        }
        state.cancel.store(false, Ordering::Release);
        let shared = state.shared.clone();
        let cancel = state.cancel.clone();
        std::thread::Builder::new()
            .name("enrollment".into())
            .spawn(move || capture(shared, cancel, candidate, detector, recognizer, preview))
            .map_err(|_| "Enrollment could not start.")?;
        Ok(())
    }

    fn capture(
        shared: Arc<Mutex<Shared>>,
        cancel: Arc<AtomicBool>,
        mut candidate: MacEnrollment,
        mut detector: YuNet,
        mut recognizer: SFace,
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
        if native::request_access(Duration::from_secs(120)).is_err() {
            return fail(
                "Camera access was denied. Allow FaceSentinel in System Settings › Privacy & Security › Camera.",
            );
        }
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
        update(&mut |s| s.hint = Some("Look at the camera."));
        let deadline = origin + Duration::from_secs(90);
        let mut last_accepted: Option<Instant> = None;
        let mut last_preview: Option<Instant> = None;
        let mut count = 0usize;
        while count < usize::from(TARGET) {
            if cancel.load(Ordering::Acquire) {
                return update(&mut |s| *s = Shared::default());
            }
            if Instant::now() > deadline {
                return fail("Enrollment timed out. Try again in better light.");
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
                Err(CameraError::PermissionDenied) => {
                    return fail(
                        "Camera access was denied. Allow FaceSentinel in System Settings › Privacy & Security › Camera.",
                    );
                }
                Err(_) => return fail("The camera disconnected or is in use by another app."),
            };
            // About 15 previews per second. A closed window just drops them.
            if last_preview.is_none_or(|t| t.elapsed() >= Duration::from_millis(66))
                && let Some(bytes) = preview_bytes(&frame)
            {
                last_preview = Some(Instant::now());
                let _ = preview.send(InvokeResponseBody::Raw(bytes));
            }
            // Space samples out so natural movement adds variation.
            if last_accepted.is_some_and(|t| t.elapsed() < Duration::from_millis(400)) {
                continue;
            }
            match candidate.collect(
                &frame,
                || origin.elapsed(),
                &mut detector,
                &mut recognizer,
                None,
            ) {
                Ok(n) => {
                    count = n;
                    last_accepted = Some(Instant::now());
                    let samples = u8::try_from(n).unwrap_or(TARGET);
                    update(&mut |s| {
                        s.samples = samples;
                        s.hint = Some("Good. Turn your head slightly between samples.");
                    });
                }
                Err(e) => {
                    let text = hint(&e);
                    update(&mut |s| s.hint = Some(text));
                }
            }
        }
        // Dropping the stream ends capture before the candidate is offered.
        drop(stream);
        if let Ok(mut s) = shared.lock() {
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
            _ => "The keychain refused the enrollment. Nothing was saved.",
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

    pub async fn delete() -> Reply<()> {
        MacVault::default().delete().await.map_err(|e| match e {
            StoreError::Unauthorized => "Verification was canceled or unsuccessful.",
            _ => "The keychain item could not be removed.",
        })
    }
}

#[cfg(not(target_os = "macos"))]
pub use other::*;
#[cfg(not(target_os = "macos"))]
mod other {
    use super::*;
    const UNSUPPORTED: &str = "Enrollment in the app is available on macOS in this build.";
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
    pub async fn delete() -> Reply<()> {
        Err(UNSUPPORTED)
    }
}
