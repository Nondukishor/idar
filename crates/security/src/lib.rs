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
pub struct Observation {
    pub identity: Identity,
    pub quality_ok: bool,
    pub liveness: Liveness,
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
pub mod policy;
