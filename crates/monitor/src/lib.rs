use std::time::Duration;
pub trait Clock {
    fn now(&self) -> Duration;
}
#[derive(Default)]
pub struct MockClock(pub Duration);
impl Clock for MockClock {
    fn now(&self) -> Duration {
        self.0
    }
}
pub trait Monitor {
    fn status(&self) -> fs_security::State;
    fn observe(&mut self, frame: &fs_camera::Frame) -> fs_security::Observation;
}

mod worker;
pub use worker::*;
pub mod cadence;
pub mod pipeline;
pub mod watchdog;
impl Clock for std::time::Instant {
    fn now(&self) -> Duration {
        self.elapsed()
    }
}
