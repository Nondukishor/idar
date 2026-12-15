use fs_camera::Frame;
#[derive(Clone)]
pub struct Face {
    pub bounds_xywh: [f32; 4],
    pub confidence: f32,
    pub landmarks: [[f32; 2]; 5],
}
pub struct FaceCrop(pub Frame);
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum EngineError {
    Unavailable,
    MalformedInput,
    InvalidEmbedding,
    InvalidModel,
    InvalidOutput,
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Liveness {
    Live,
    Spoof,
    Unavailable,
}
#[derive(Clone)]
pub struct Embedding {
    version: String,
    values: [f32; 128],
}
impl Embedding {
    pub fn new(version: String, mut values: [f32; 128]) -> Result<Self, EngineError> {
        let norm = values
            .iter()
            .map(|&v| f64::from(v).powi(2))
            .sum::<f64>()
            .sqrt();
        if version.trim().is_empty() || !norm.is_finite() || norm == 0.0 {
            return Err(EngineError::InvalidEmbedding);
        }
        for v in &mut values {
            *v = (f64::from(*v) / norm) as f32;
        }
        Ok(Self { version, values })
    }
    pub fn version(&self) -> &str {
        &self.version
    }
    pub fn values(&self) -> &[f32; 128] {
        &self.values
    }
}
pub trait FaceDetector {
    fn detect(&mut self, frame: &Frame) -> Result<Vec<Face>, EngineError>;
}
pub trait FaceRecognizer {
    fn embed(&mut self, aligned: &FaceCrop) -> Result<Embedding, EngineError>;
}
pub trait LivenessDetector {
    fn assess(&mut self, frame: &Frame, face: &Face) -> Result<Liveness, EngineError>;
}
pub struct MockEngine {
    pub faces: Result<Vec<Face>, EngineError>,
    pub embedding: Result<Embedding, EngineError>,
    pub liveness: Result<Liveness, EngineError>,
}
impl FaceDetector for MockEngine {
    fn detect(&mut self, _: &Frame) -> Result<Vec<Face>, EngineError> {
        self.faces.clone()
    }
}
impl FaceRecognizer for MockEngine {
    fn embed(&mut self, _: &FaceCrop) -> Result<Embedding, EngineError> {
        self.embedding.clone()
    }
}
impl LivenessDetector for MockEngine {
    fn assess(&mut self, _: &Frame, _: &Face) -> Result<Liveness, EngineError> {
        self.liveness
    }
}

#[test]
fn validates_vectors() {
    for v in [0., f32::NAN, f32::INFINITY] {
        assert!(Embedding::new("mock".into(), [v; 128]).is_err())
    }
    let e = Embedding::new("mock".into(), [f32::MAX; 128]).unwrap();
    assert!((e.values().iter().map(|x| x * x).sum::<f32>() - 1.).abs() < 1e-5);
}
pub mod minifas;
mod model;
pub mod sface;
pub mod yunet;

impl Drop for Embedding {
    fn drop(&mut self) {
        zeroize::Zeroize::zeroize(&mut self.values)
    }
}
impl Embedding {
    pub fn cosine(&self, other: &Self) -> Result<f32, EngineError> {
        if self.version != other.version {
            return Err(EngineError::InvalidEmbedding);
        }
        Ok(self
            .values
            .iter()
            .zip(other.values.iter())
            .map(|(&x, &y)| f64::from(x) * f64::from(y))
            .sum::<f64>()
            .clamp(-1., 1.) as f32)
    }
}
