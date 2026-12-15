use super::TemplateSet;
use fs_camera::Frame;
use fs_face_engine::{
    FaceDetector, FaceRecognizer, Liveness, LivenessDetector,
    sface::{VERSION, align},
};
use std::time::Duration;

pub const MIN_SAMPLES: usize = 5;
pub const MAX_SAMPLES: usize = 10;
#[derive(Debug, PartialEq)]
pub enum EnrollmentError {
    FaceCount,
    Quality,
    Liveness,
    Stale,
    Duplicate,
    Inconsistent,
    Model,
    SampleCount,
    Configuration,
}
use EnrollmentError::{Configuration, Duplicate, FaceCount, Model, SampleCount, Stale};

pub struct Quality {
    pub min_confidence: f32,
    pub min_face_pixels: u32,
    /// Must be calibrated on consented samples before any production use.
    pub min_pair_cosine: f32,
    pub min_sharpness: f64,
    pub max_age: Duration,
    pub require_liveness: bool,
}

/// Enrollment is a volatile candidate set. Only the protected storage service may commit it.
pub struct Enrollment {
    quality: Quality,
    samples: TemplateSet,
    last: Option<(u64, Duration)>,
}

impl Enrollment {
    pub fn new(quality: Quality) -> Result<Self, EnrollmentError> {
        if !(0.0..=1.).contains(&quality.min_confidence)
            || !(0.0..=1.).contains(&quality.min_pair_cosine)
            || quality.min_pair_cosine == 0.
            || quality.min_confidence == 0.
            || quality.min_face_pixels == 0
            || !quality.min_sharpness.is_finite()
            || quality.min_sharpness <= 0.
            || quality.max_age.is_zero()
        {
            return Err(Configuration);
        }
        Ok(Self {
            quality,
            samples: TemplateSet(Vec::new()),
            last: None,
        })
    }

    pub fn collect(
        &mut self,
        frame: &Frame,
        now: impl Fn() -> Duration,
        detector: &mut impl FaceDetector,
        recognizer: &mut impl FaceRecognizer,
        liveness: Option<&mut dyn LivenessDetector>,
    ) -> Result<usize, EnrollmentError> {
        if self.samples.0.len() >= MAX_SAMPLES {
            return Err(SampleCount);
        }
        let fresh = || {
            now()
                .checked_sub(frame.captured_at)
                .is_some_and(|d| d <= self.quality.max_age)
        };
        if !fresh()
            || self
                .last
                .is_some_and(|(seq, t)| frame.sequence <= seq || frame.captured_at <= t)
        {
            return Err(Stale);
        }
        frame.validate().map_err(|_| EnrollmentError::Quality)?;
        let faces = detector.detect(frame).map_err(|_| Model)?;
        let [face] = faces.as_slice() else {
            return Err(FaceCount);
        };
        let [x, y, w, h] = face.bounds_xywh;
        let min = self.quality.min_face_pixels as f32;
        if !(self.quality.min_confidence..=1.).contains(&face.confidence)
            || ![x, y, w, h].iter().all(|n| n.is_finite())
            || x < 0.
            || y < 0.
            || w < min
            || h < min
            || x + w > frame.width as f32
            || y + h > frame.height as f32
            || !face
                .landmarks
                .iter()
                .all(|&[u, v]| (x..x + w).contains(&u) && (y..y + h).contains(&v))
        {
            return Err(EnrollmentError::Quality);
        }
        let crop = align(frame, face).map_err(|_| EnrollmentError::Quality)?;
        if sharpness(&crop.0.pixels) < self.quality.min_sharpness {
            return Err(EnrollmentError::Quality);
        }
        match liveness {
            Some(check) => {
                if !matches!(check_live(check, &crop), Ok(true)) {
                    return Err(EnrollmentError::Liveness);
                }
            }
            None if self.quality.require_liveness => return Err(EnrollmentError::Liveness),
            _ => {}
        }
        let embedding = recognizer.embed(&crop).map_err(|_| Model)?;
        if !fresh() {
            return Err(Stale);
        }
        if embedding.version() != VERSION {
            return Err(Model);
        }
        if self
            .samples
            .0
            .iter()
            .any(|e| e.values() == embedding.values())
        {
            return Err(Duplicate);
        }
        for prior in &self.samples.0 {
            if prior.cosine(&embedding).map_err(|_| Model)? < self.quality.min_pair_cosine {
                return Err(EnrollmentError::Inconsistent);
            }
        }
        self.samples.0.push(embedding);
        self.last = Some((frame.sequence, frame.captured_at));
        Ok(self.samples.0.len())
    }
    pub fn finish(self) -> Result<TemplateSet, EnrollmentError> {
        if self.samples.0.len() < MIN_SAMPLES {
            return Err(SampleCount);
        }
        Ok(self.samples)
    }
}

fn check_live(
    check: &mut dyn LivenessDetector,
    crop: &fs_face_engine::FaceCrop,
) -> Result<bool, fs_face_engine::EngineError> {
    Ok(matches!(check.assess(crop)?, Liveness::Live))
}

// Variance of the four-neighbor Laplacian on an aligned RGB crop.
fn sharpness(rgb: &[u8]) -> f64 {
    let gray = |i: usize| {
        rgb[3 * i] as f64 * 0.299 + rgb[3 * i + 1] as f64 * 0.587 + rgb[3 * i + 2] as f64 * 0.114
    };
    let (mut sum, mut squares) = (0., 0.);
    for y in 1..111 {
        for x in 1..111 {
            let i = y * 112 + x;
            let value = gray(i - 1) + gray(i + 1) + gray(i - 112) + gray(i + 112) - 4. * gray(i);
            sum += value;
            squares += value * value;
        }
    }
    squares / 12100. - (sum / 12100.).powi(2)
}
