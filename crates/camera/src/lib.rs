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
    Stale,
    OutOfOrder,
    Timeout,
    Unavailable,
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

mod stream;
pub use stream::*;
#[cfg(all(feature = "native", not(target_os = "macos")))]
pub mod native;
#[cfg(all(feature = "native", target_os = "macos"))]
#[path = "native_mac.rs"]
pub mod native;

impl Frame {
    pub fn validate(&self) -> Result<(), CameraError> {
        let size = (self.width as usize)
            .checked_mul(self.height as usize)
            .and_then(|n| n.checked_mul(3));
        if self.pixels.is_empty() || size != Some(self.pixels.len()) {
            return Err(CameraError::InvalidFrame);
        }
        Ok(())
    }
}
