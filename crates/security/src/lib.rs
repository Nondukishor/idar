use fs_face_engine::{Embedding, Liveness};
#[derive(Clone)]
pub struct TemplateSet(pub Vec<Embedding>);
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Identity {
    Owner,
    Unknown,
    Ambiguous,
    Absent,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Health {
    Healthy,
    CaptureFailed,
    InferenceFailed,
}
#[derive(Clone, Copy)]
pub struct LivenessEvidence {
    pub captured: std::time::Duration,
    pub sequence: u64,
    pub track_id: u64,
    pub verdict: Liveness,
}

#[derive(Clone, Copy)]
pub struct Observation {
    pub track_id: u64,
    pub identity: Identity,
    pub quality_ok: bool,
    pub liveness: Option<LivenessEvidence>,
    pub additional_faces: u32,
    pub fresh: bool,
    pub health: Health,
}
#[derive(Default, Clone, Copy, PartialEq, Debug)]
pub enum State {
    #[default]
    Disabled,
    Enrolling,
    Starting,
    Verified,
    Uncertain,
    Shielded,
    LockRequested,
    Locked,
    Fault,
    Paused,
}
mod enrollment;
pub use enrollment::*;
pub mod evaluation;
pub mod matching;
pub mod policy;

impl Observation {
    /// Count the other detections after the caller selects a track in this frame.
    /// Only the selected face is passed to the liveness model.
    pub fn assess_track(
        &mut self,
        frame: &fs_camera::Frame,
        detections: &[fs_face_engine::Face],
        selected: usize,
        detector: &mut dyn fs_face_engine::LivenessDetector,
    ) {
        let Some(face) = detections.get(selected) else {
            self.liveness = None;
            self.health = Health::InferenceFailed;
            return;
        };
        self.additional_faces = u32::try_from(detections.len() - 1).unwrap_or(u32::MAX);
        self.assess_liveness(frame, face, detector);
    }

    /// Assess the original frame for the selected identity track. Never reuse a
    /// result after a model error or for a different face.
    pub fn assess_liveness(
        &mut self,
        frame: &fs_camera::Frame,
        face: &fs_face_engine::Face,
        detector: &mut dyn fs_face_engine::LivenessDetector,
    ) {
        self.liveness = None;
        match detector.assess(frame, face) {
            Ok(verdict) => {
                self.liveness = Some(LivenessEvidence {
                    captured: frame.captured_at,
                    sequence: frame.sequence,
                    track_id: self.track_id,
                    verdict,
                })
            }
            Err(_) => self.health = Health::InferenceFailed,
        }
    }
}
