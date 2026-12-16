//! Drives the live loop against a real policy worker with synthetic frames.
use fs_camera::{CameraError, Frame, PixelFormat};
use fs_face_engine::{
    Embedding, EngineError, Face, FaceCrop, FaceDetector, FaceRecognizer, sface::VERSION,
};
use fs_monitor::{
    Lifecycle, Worker,
    cadence::{Cadence, Rates},
    pipeline::{Beats, Engine, Exit, Frames, Gates, run},
};
use fs_platform::{PlatformError, ScreenLocker};
use fs_security::{
    State, TemplateSet,
    matching::Matcher,
    policy::{Profile, Reason, Settings, Status},
};
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

#[derive(Clone, Copy, PartialEq)]
enum Scene {
    Owner,
    Empty,
    Gone,
}
type Shared = Arc<Mutex<Scene>>;

struct Camera {
    origin: Instant,
    seq: u64,
    scene: Shared,
}
impl Frames for Camera {
    fn next(&mut self) -> Result<Frame, CameraError> {
        thread::sleep(Duration::from_millis(33));
        if *self.scene.lock().unwrap() == Scene::Gone {
            return Err(CameraError::Disconnected);
        }
        self.seq += 1;
        Ok(Frame {
            captured_at: self.origin.elapsed(),
            sequence: self.seq,
            width: 200,
            height: 200,
            format: PixelFormat::Rgb8,
            pixels: vec![90; 200 * 200 * 3],
        })
    }
}
struct Det(Shared);
impl FaceDetector for Det {
    fn detect(&mut self, _: &Frame) -> Result<Vec<Face>, EngineError> {
        if *self.0.lock().unwrap() != Scene::Owner {
            return Ok(vec![]);
        }
        let p = |u: f32, v: f32| [50. + u * 100., 50. + v * 100.];
        Ok(vec![Face {
            bounds_xywh: [50., 50., 100., 100.],
            confidence: 0.95,
            landmarks: [
                p(0.3, 0.4),
                p(0.7, 0.4),
                p(0.5, 0.6),
                p(0.35, 0.8),
                p(0.65, 0.8),
            ],
        }])
    }
}
fn owner() -> Embedding {
    let mut v = [0f32; 128];
    v[0] = 1.;
    Embedding::new(VERSION.into(), v).unwrap()
}
struct Rec;
impl FaceRecognizer for Rec {
    fn embed(&mut self, _: &FaceCrop) -> Result<Embedding, EngineError> {
        Ok(owner())
    }
}
#[derive(Clone, Default)]
struct Locks(Arc<AtomicUsize>);
impl ScreenLocker for Locks {
    fn request_lock(&mut self) -> Result<(), PlatformError> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
}
struct Quiet;
impl Lifecycle for Quiet {
    fn restart_capture(&mut self) -> Result<(), fs_monitor::CaptureUnavailable> {
        Ok(())
    }
    fn stop_capture(&mut self) {}
    fn critical_fault(&mut self, _: Status) {}
}

fn settings() -> Settings {
    let ms = Duration::from_millis;
    Settings {
        profile: Profile::Strict,
        absence: Profile::Strict.absence(),
        startup: ms(3000),
        freshness: ms(400),
        restore_after: None,
        bystander: ms(300),
        confirmation: ms(3000),
        retry_delay: ms(100),
        attempts: 2,
        max_pause: ms(60_000),
        allow_unavailable_liveness: true,
    }
}

fn wait_for(worker: &Worker, done: impl Fn(Status) -> bool) -> Status {
    let end = Instant::now() + Duration::from_secs(5);
    loop {
        let s = worker.status().unwrap();
        if done(s) || Instant::now() > end {
            return s;
        }
        thread::sleep(Duration::from_millis(10));
    }
}

fn start(
    scene: &Shared,
) -> (
    Worker,
    Locks,
    Beats,
    Arc<AtomicBool>,
    thread::JoinHandle<Exit>,
) {
    let origin = Instant::now();
    let locks = Locks::default();
    let worker = Worker::spawn(origin, settings(), locks.clone(), Quiet).unwrap();
    let beats = Beats::default();
    let stop = Arc::new(AtomicBool::new(false));
    let matcher = Matcher::development(TemplateSet(vec![owner(); 5])).unwrap();
    let mut engine = Engine::new(Det(scene.clone()), Rec, None, matcher, Gates::DEVELOPMENT);
    let mut camera = Camera {
        origin,
        seq: 0,
        scene: scene.clone(),
    };
    let (w, b, s) = (worker.clone(), beats.clone(), stop.clone());
    let handle = thread::spawn(move || {
        let mut cadence = Cadence::new(Rates::DEFAULT, settings().freshness).unwrap();
        run(&mut camera, &mut engine, &mut cadence, &w, &b, &s)
    });
    (worker, locks, beats, stop, handle)
}

#[test]
fn owner_verifies_then_absence_requests_one_lock() {
    let scene = Shared::new(Mutex::new(Scene::Owner));
    let (worker, locks, beats, stop, handle) = start(&scene);
    assert_eq!(
        wait_for(&worker, |s| s.state == State::Verified).state,
        State::Verified
    );
    assert!(beats.owner.last().is_some());
    assert_eq!(locks.0.load(Ordering::SeqCst), 0);
    *scene.lock().unwrap() = Scene::Empty;
    let left = Instant::now();
    let s = wait_for(&worker, |s| s.state == State::LockRequested);
    assert_eq!(s.reason, Some(Reason::OwnerMissing));
    // Strict window plus frame spacing, with slack for a loaded test host.
    assert!(left.elapsed() < Duration::from_millis(1500));
    assert_eq!(locks.0.load(Ordering::SeqCst), 1);
    stop.store(true, Ordering::Release);
    assert_eq!(handle.join().unwrap(), Exit::Stopped);
}

#[test]
fn camera_loss_is_reported_to_the_policy() {
    let scene = Shared::new(Mutex::new(Scene::Owner));
    let (worker, locks, _, _, handle) = start(&scene);
    wait_for(&worker, |s| s.state == State::Verified);
    *scene.lock().unwrap() = Scene::Gone;
    assert_eq!(
        handle.join().unwrap(),
        Exit::Camera(CameraError::Disconnected)
    );
    let s = wait_for(&worker, |s| s.state == State::LockRequested);
    assert_eq!(s.reason, Some(Reason::CameraFailed));
    assert_eq!(locks.0.load(Ordering::SeqCst), 1);
}
