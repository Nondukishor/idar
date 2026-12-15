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

/// A pending owner verification for one operation.
pub type Verification =
    std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), PlatformError>> + Send>>;
/// Starts an operation-scoped owner verification (Touch ID / password,
/// Windows Hello / PIN). The caller decides which thread shows the prompt:
/// Windows needs the owning window's UI thread. Every call must prompt
/// afresh; implementations never reuse an earlier answer.
pub type Authorizer = std::sync::Arc<dyn Fn(Operation) -> Verification + Send + Sync>;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Operation {
    #[cfg(target_os = "macos")]
    SelectCamera,
    #[cfg(target_os = "macos")]
    MigrateEnrollment,
    BeginEnrollment,
    SaveEnrollment,
    DeleteEnrollment,
    DisableProtection,
    UpdateProfile,
    ConfigureShield,
    Meeting(std::time::Duration),
    ClearActivity,
    ChangeRetention,
    ChangeStartup,
    TestVerification,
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
        self.prompt(operation)?.await
    }
    // Initiate on the owning UI thread and await on the command executor.
    pub fn prompt(
        &self,
        operation: Operation,
    ) -> Result<
        impl Future<Output = Result<(), PlatformError>> + Send + 'static + use<>,
        PlatformError,
    > {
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
            Operation::ConfigureShield => {
                "Change the FaceSentinel privacy shield app list or timing"
            }
            Operation::Meeting(duration) => {
                pause = format!(
                    "Suppress FaceSentinel bystander covers for {} minutes. Owner checks continue.",
                    duration.as_secs() / 60
                );
                &pause
            }
            Operation::ClearActivity => "Clear FaceSentinel activity history",
            Operation::ChangeRetention => "Change FaceSentinel activity retention",
            Operation::UpdateProfile => "Change your FaceSentinel absence profile",
            Operation::ChangeStartup => "Change FaceSentinel launch at sign-in",
            Operation::TestVerification => "Test Windows verification for FaceSentinel setup",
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
        Ok(async move {
            match pending.await {
                Ok(ResultCode::Verified) => Ok(()),
                _ => Err(PlatformError::RequestFailed),
            }
        })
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
pub use session::{SessionRegistration, WindowsLocker, observe as observe_windows_session};

pub mod shield;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub use macos::MacVerifier;
#[cfg(target_os = "macos")]
pub mod macos_session;
#[cfg(target_os = "macos")]
pub use macos_session::MacLocker;

#[cfg(target_os = "linux")]
pub mod linux;
#[cfg(any(target_os = "linux", test))]
mod linux_support;
#[cfg(target_os = "linux")]
pub use linux::{LinuxVerifier, LogindLocker};
