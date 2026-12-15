#[derive(Debug, PartialEq)]
pub enum PlatformError {
    Unsupported,
    RequestFailed,
}
pub trait ScreenLocker {
    fn request_lock(&mut self) -> Result<(), PlatformError>;
}
#[derive(Default)]
pub struct MockLocker {
    pub requests: usize,
    pub fail: bool,
}
impl ScreenLocker for MockLocker {
    fn request_lock(&mut self) -> Result<(), PlatformError> {
        self.requests += 1;
        if self.fail {
            Err(PlatformError::RequestFailed)
        } else {
            Ok(())
        }
    }
}
