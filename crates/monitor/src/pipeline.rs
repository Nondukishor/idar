//! Live inference loop: frames in, policy samples out. Pixels stay on this
//! thread; the worker only receives frame metadata and an observation.
use super::{
    Worker,
    cadence::{Cadence, Work},
    watchdog::Heartbeat,
};
use fs_camera::{CameraError, Frame};
use fs_face_engine::{
    EngineError, Face, FaceDetector, FaceRecognizer, LivenessDetector, sface::align,
};
use fs_security::{Health, Identity, Observation, matching::Matcher, policy::Event};
use std::{
    sync::atomic::{AtomicBool, Ordering},
    time::Instant,
};

/// A source of validated, in-order, fresh frames. `Stale` and `OutOfOrder`
/// are skipped; any other error ends the run as a camera failure.
pub trait Frames {
    fn next(&mut self) -> Result<Frame, CameraError>;
}

/// Development quality gates for monitoring. Not a calibrated boundary.
#[derive(Clone, Copy)]
pub struct Gates {
    pub min_confidence: f32,
    pub min_face_pixels: f32,
}
impl Gates {
    pub const DEVELOPMENT: Self = Self {
        min_confidence: 0.8,
        min_face_pixels: 64.,
    };
}

/// Keeps one identity track for the selected face. A jump to a face that
/// does not overlap the previous one starts a new track, so trust and
/// liveness evidence never carry over to a different person.
#[derive(Default)]
struct Tracker {
    last: Option<[f32; 4]>,
    id: u64,
}
fn iou(a: [f32; 4], b: [f32; 4]) -> f32 {
    let x0 = a[0].max(b[0]);
    let y0 = a[1].max(b[1]);
    let x1 = (a[0] + a[2]).min(b[0] + b[2]);
    let y1 = (a[1] + a[3]).min(b[1] + b[3]);
    let inter = (x1 - x0).max(0.) * (y1 - y0).max(0.);
    let union = a[2] * a[3] + b[2] * b[3] - inter;
    if union > 0. { inter / union } else { 0. }
}
impl Tracker {
    fn assign(&mut self, bounds: [f32; 4]) -> u64 {
        if self.last.is_none_or(|prev| iou(prev, bounds) < 0.3) {
            self.id += 1;
        }
        self.last = Some(bounds);
        self.id
    }
    fn lose(&mut self) -> u64 {
        if self.last.take().is_some() {
            self.id += 1;
        }
        self.id
    }
}

pub struct Engine<D, R> {
    detector: D,
    recognizer: R,
    liveness: Option<Box<dyn LivenessDetector + Send>>,
    matcher: Matcher,
    gates: Gates,
    tracker: Tracker,
}

fn observation(track_id: u64, identity: Identity, health: Health) -> Observation {
    Observation {
        track_id,
        identity,
        quality_ok: false,
        liveness: None,
        additional_faces: 0,
        fresh: true,
        health,
    }
}

impl<D: FaceDetector, R: FaceRecognizer> Engine<D, R> {
    pub fn new(
        detector: D,
        recognizer: R,
        liveness: Option<Box<dyn LivenessDetector + Send>>,
        matcher: Matcher,
        gates: Gates,
    ) -> Self {
        Self {
            detector,
            recognizer,
            liveness,
            matcher,
            gates,
            tracker: Tracker::default(),
        }
    }
    pub fn has_liveness(&self) -> bool {
        self.liveness.is_some()
    }
    /// Detection only, for cadence checks between full passes.
    pub fn count(&mut self, frame: &Frame) -> Result<usize, EngineError> {
        self.detector.detect(frame).map(|f| f.len())
    }
    /// An observation for a frame already known to contain no face.
    pub fn absent(&mut self) -> Observation {
        observation(self.tracker.lose(), Identity::Absent, Health::Healthy)
    }
    fn usable(&self, frame: &Frame, face: &Face) -> bool {
        let [x, y, w, h] = face.bounds_xywh;
        let g = self.gates;
        face.confidence >= g.min_confidence
            && [x, y, w, h].iter().all(|v| v.is_finite())
            && w >= g.min_face_pixels
            && h >= g.min_face_pixels
            && x >= 0.
            && y >= 0.
            && x + w <= frame.width as f32
            && y + h <= frame.height as f32
            && face
                .landmarks
                .iter()
                .all(|&[u, v]| (x..x + w).contains(&u) && (y..y + h).contains(&v))
    }
    /// Detection, identity and liveness for one frame. The largest face is
    /// the candidate owner; every other detection is an additional face.
    pub fn observe(&mut self, frame: &Frame) -> Observation {
        let faces = match self.detector.detect(frame) {
            Ok(f) => f,
            Err(_) => {
                let id = self.tracker.lose();
                return observation(id, Identity::Ambiguous, Health::InferenceFailed);
            }
        };
        let area = |f: &Face| f.bounds_xywh[2] * f.bounds_xywh[3];
        let Some(selected) =
            (0..faces.len()).max_by(|&a, &b| area(&faces[a]).total_cmp(&area(&faces[b])))
        else {
            return self.absent();
        };
        let face = &faces[selected];
        let mut o = observation(
            self.tracker.assign(face.bounds_xywh),
            Identity::Ambiguous,
            Health::Healthy,
        );
        o.additional_faces = u32::try_from(faces.len() - 1).unwrap_or(u32::MAX);
        if self.usable(frame, face)
            && let Ok(crop) = align(frame, face)
        {
            match self.recognizer.embed(&crop) {
                Ok(e) => {
                    o.quality_ok = true;
                    o.identity = self.matcher.identify(&e);
                }
                Err(_) => {
                    o.health = Health::InferenceFailed;
                    return o;
                }
            }
        }
        if let Some(detector) = self.liveness.as_deref_mut() {
            o.assess_track(frame, &faces, selected, detector);
        }
        o
    }
}

/// Progress markers shared with the watchdog and the status view.
#[derive(Clone, Default)]
pub struct Beats {
    pub capture: Heartbeat,
    pub inference: Heartbeat,
    /// Capture time of the last frame matched to the owner.
    pub owner: Heartbeat,
}

#[derive(Debug, PartialEq)]
pub enum Exit {
    Stopped,
    Camera(CameraError),
    /// The policy worker is gone.
    Worker,
}

/// Run until `stop` is set, the camera fails or the worker stops. A camera
/// failure is reported to the worker before returning.
pub fn run<D: FaceDetector, R: FaceRecognizer>(
    frames: &mut impl Frames,
    engine: &mut Engine<D, R>,
    cadence: &mut Cadence,
    worker: &Worker,
    beats: &Beats,
    stop: &AtomicBool,
) -> Exit {
    loop {
        if stop.load(Ordering::Acquire) {
            return Exit::Stopped;
        }
        let frame = match frames.next() {
            Ok(f) => f,
            Err(CameraError::Stale | CameraError::OutOfOrder) => continue,
            Err(e) => {
                if !stop.load(Ordering::Acquire) {
                    let _ = worker.submit(Event::CameraFailed);
                }
                return Exit::Camera(e);
            }
        };
        let captured = frame.captured_at;
        beats.capture.beat(captured);
        let Some(status) = worker.status() else {
            return Exit::Worker;
        };
        let sample = match cadence.plan(captured, &status) {
            Work::Skip => None,
            Work::Detect => match engine.count(&frame) {
                Ok(n) => {
                    beats.inference.beat(captured);
                    cadence.detected(n);
                    (n == 0).then(|| engine.absent())
                }
                Err(_) => {
                    if worker.submit(Event::InferenceFailed).is_err() {
                        return Exit::Worker;
                    }
                    None
                }
            },
            Work::Full => {
                let started = Instant::now();
                let o = engine.observe(&frame);
                if o.health == Health::Healthy {
                    beats.inference.beat(captured);
                }
                if o.identity == Identity::Owner && o.quality_ok {
                    beats.owner.beat(captured);
                }
                // Latency over the reserved margin is caught by the policy's
                // freshness bound; nothing is relaxed here.
                let _ = cadence.completed(started.elapsed());
                Some(o)
            }
        };
        if let Some(o) = sample
            && worker.observation(&frame, o).is_err()
        {
            return Exit::Worker;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fs_camera::PixelFormat;
    use fs_face_engine::{Embedding, EngineError, FaceCrop, Liveness, sface::VERSION};
    use fs_security::TemplateSet;

    fn frame(seq: u64) -> Frame {
        Frame {
            captured_at: std::time::Duration::from_millis(seq),
            sequence: seq,
            width: 200,
            height: 200,
            format: PixelFormat::Rgb8,
            pixels: (0..200 * 200 * 3).map(|i| (i % 251) as u8).collect(),
        }
    }
    pub fn face(x: f32, size: f32) -> Face {
        let p = |u: f32, v: f32| [x + u * size, 50. + v * size];
        Face {
            bounds_xywh: [x, 50., size, size],
            confidence: 0.95,
            landmarks: [
                p(0.3, 0.4),
                p(0.7, 0.4),
                p(0.5, 0.6),
                p(0.35, 0.8),
                p(0.65, 0.8),
            ],
        }
    }
    fn unit(i: usize) -> Embedding {
        let mut v = [0f32; 128];
        v[i] = 1.;
        Embedding::new(VERSION.into(), v).unwrap()
    }
    struct Det(Result<Vec<Face>, EngineError>);
    impl FaceDetector for Det {
        fn detect(&mut self, _: &Frame) -> Result<Vec<Face>, EngineError> {
            self.0.clone()
        }
    }
    struct Rec(Result<Embedding, EngineError>);
    impl FaceRecognizer for Rec {
        fn embed(&mut self, _: &FaceCrop) -> Result<Embedding, EngineError> {
            self.0.clone()
        }
    }
    struct Live(Liveness);
    impl LivenessDetector for Live {
        fn assess(&mut self, _: &Frame, _: &Face) -> Result<Liveness, EngineError> {
            Ok(self.0)
        }
    }
    fn engine(faces: Vec<Face>, probe: usize) -> Engine<Det, Rec> {
        let matcher = Matcher::development(TemplateSet(vec![unit(0); 5])).unwrap();
        Engine::new(
            Det(Ok(faces)),
            Rec(Ok(unit(probe))),
            None,
            matcher,
            Gates::DEVELOPMENT,
        )
    }

    #[test]
    fn identifies_largest_face_and_counts_others() {
        let mut e = engine(vec![face(10., 70.), face(100., 90.)], 0);
        let o = e.observe(&frame(1));
        assert_eq!(o.identity, Identity::Owner);
        assert!(o.quality_ok);
        assert_eq!(o.additional_faces, 1);
        assert!(o.liveness.is_none());
        assert_eq!(o.health, Health::Healthy);
        let o = engine(vec![face(100., 90.)], 5).observe(&frame(1));
        assert_eq!(o.identity, Identity::Unknown);
        assert!(o.quality_ok);
    }

    #[test]
    fn small_faces_and_failures_never_verify() {
        let o = engine(vec![face(10., 40.)], 0).observe(&frame(1));
        assert_eq!((o.identity, o.quality_ok), (Identity::Ambiguous, false));
        let o = engine(vec![], 0).observe(&frame(1));
        assert_eq!(o.identity, Identity::Absent);
        let mut e = engine(vec![face(10., 90.)], 0);
        e.detector.0 = Err(EngineError::InvalidOutput);
        assert_eq!(e.observe(&frame(1)).health, Health::InferenceFailed);
        let mut e = engine(vec![face(10., 90.)], 0);
        e.recognizer.0 = Err(EngineError::InvalidOutput);
        let o = e.observe(&frame(1));
        assert_eq!((o.health, o.quality_ok), (Health::InferenceFailed, false));
    }

    #[test]
    fn tracks_restart_when_the_face_jumps_or_leaves() {
        let mut e = engine(vec![face(10., 90.)], 0);
        let a = e.observe(&frame(1)).track_id;
        e.detector.0 = Ok(vec![face(14., 90.)]);
        assert_eq!(e.observe(&frame(2)).track_id, a);
        e.detector.0 = Ok(vec![face(105., 90.)]);
        let b = e.observe(&frame(3)).track_id;
        assert_ne!(a, b);
        e.detector.0 = Ok(vec![]);
        e.observe(&frame(4));
        e.detector.0 = Ok(vec![face(105., 90.)]);
        assert_ne!(e.observe(&frame(5)).track_id, b);
    }

    #[test]
    fn liveness_is_bound_to_the_frame_and_track() {
        let mut e = engine(vec![face(10., 90.)], 0);
        e.liveness = Some(Box::new(Live(Liveness::Spoof)));
        let f = frame(9);
        let o = e.observe(&f);
        let evidence = o.liveness.unwrap();
        assert_eq!(evidence.verdict, Liveness::Spoof);
        assert_eq!((evidence.sequence, evidence.track_id), (9, o.track_id));
    }
}
