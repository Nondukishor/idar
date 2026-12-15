use fs_face_engine::{Embedding, Liveness};
#[derive(Clone)]
pub struct TemplateSet(pub Vec<Embedding>);
pub enum Identity {
    Owner,
    Unknown,
    Ambiguous,
    Absent,
}
pub enum Health {
    Healthy,
    CaptureFailed,
    InferenceFailed,
}
pub struct Observation {
    pub identity: Identity,
    pub quality_ok: bool,
    pub liveness: Liveness,
    pub additional_faces: u32,
    pub fresh: bool,
    pub health: Health,
}
#[derive(Default, PartialEq, Debug)]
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
