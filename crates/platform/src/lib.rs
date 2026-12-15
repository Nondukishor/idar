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

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Operation {
    BeginEnrollment,
    SaveEnrollment,
    DeleteEnrollment,
    DisableProtection,
    Pause(std::time::Duration),
}

/// Use the interactive application's live HWND from the UI thread.
#[cfg(windows)]
pub struct WindowsVerifier(windows::Win32::Foundation::HWND);

#[cfg(windows)]
impl WindowsVerifier {
    pub fn new(owner: windows::Win32::Foundation::HWND) -> Result<Self, PlatformError> {
        if owner.0.is_null() {
            return Err(PlatformError::Unsupported);
        }
        Ok(Self(owner))
    }
    pub async fn verify(&self, operation: Operation) -> Result<(), PlatformError> {
        use windows::{
            Security::Credentials::UI::{
                UserConsentVerificationResult as ResultCode, UserConsentVerifier,
            },
            Win32::System::WinRT::IUserConsentVerifierInterop,
            core::{HSTRING, factory},
        };
        use windows_future::IAsyncOperation;
        let pause;
        let prompt = match operation {
            Operation::BeginEnrollment => "Start FaceSentinel enrollment",
            Operation::SaveEnrollment => "Save or replace your FaceSentinel enrollment",
            Operation::DeleteEnrollment => "Delete your FaceSentinel enrollment",
            Operation::DisableProtection => "Disable FaceSentinel protection",
            Operation::Pause(duration) => {
                pause = format!("Pause FaceSentinel protection for {duration:?}");
                &pause
            }
        };
        let verifier: IUserConsentVerifierInterop =
            factory::<UserConsentVerifier, _>().map_err(|_| PlatformError::Unsupported)?;
        // The caller owns the live desktop window for the duration of the prompt.
        let pending: IAsyncOperation<ResultCode> =
            unsafe { verifier.RequestVerificationForWindowAsync(self.0, &HSTRING::from(prompt)) }
                .map_err(|_| PlatformError::RequestFailed)?;
        match pending.await {
            Ok(ResultCode::Verified) => Ok(()),
            _ => Err(PlatformError::RequestFailed),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SessionEvent {
    Locked,
    Unlocked,
    Suspend,
    Resume,
}
#[cfg(windows)]
mod session;
#[cfg(windows)]
pub use session::{SessionRegistration, WindowsLocker};
