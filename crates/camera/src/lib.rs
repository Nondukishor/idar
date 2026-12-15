use std::{collections::VecDeque, time::Duration};

pub enum PixelFormat {
    Rgb8,
    Bgr8,
}
pub struct Frame {
    pub captured_at: Duration, // elapsed since the injected clock's origin
    pub sequence: u64,
    pub width: u32,
    pub height: u32,
    pub format: PixelFormat,
    pub pixels: Vec<u8>,
}
#[derive(Debug, PartialEq)]
pub enum CameraError {
    Disconnected,
    PermissionDenied,
    InvalidFrame,
}
pub trait Camera {
    fn capture(&mut self) -> Result<Frame, CameraError>;
}
#[derive(Default)]
pub struct MockCamera(pub VecDeque<Result<Frame, CameraError>>);
impl Camera for MockCamera {
    fn capture(&mut self) -> Result<Frame, CameraError> {
        self.0.pop_front().unwrap_or(Err(CameraError::Disconnected))
    }
}
