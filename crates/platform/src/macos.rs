//! macOS owner verification through LocalAuthentication. The system prompt
//! offers Touch ID (or a paired Apple Watch) and always falls back to the
//! account password. Each operation creates a new context with no reuse
//! window, so every protected change requires a fresh authentication.
use super::{Operation, PlatformError};
use block2::RcBlock;
use objc2::runtime::Bool;
use objc2_foundation::{NSError, NSString};
use objc2_local_authentication::{LAContext, LAPolicy};
use std::{
    future::Future,
    pin::Pin,
    sync::{Arc, Mutex},
    task::{Context, Poll, Waker},
};

#[derive(Default)]
struct Slot {
    result: Option<Result<(), PlatformError>>,
    waker: Option<Waker>,
}
/// Resolves when the system calls the reply block.
struct Reply(Arc<Mutex<Slot>>);
impl Future for Reply {
    type Output = Result<(), PlatformError>;
    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let Ok(mut slot) = self.0.lock() else {
            return Poll::Ready(Err(PlatformError::RequestFailed));
        };
        match slot.result.take() {
            Some(result) => Poll::Ready(result),
            None => {
                slot.waker = Some(cx.waker().clone());
                Poll::Pending
            }
        }
    }
}

/// Completes the shown sentence "FaceSentinel is trying to …".
fn reason(operation: Operation) -> String {
    match operation {
        Operation::MigrateEnrollment => {
            "move your existing face enrollment to the data protection Keychain".into()
        }
        Operation::SelectCamera => "change the camera used for enrollment and protection".into(),
        Operation::BeginEnrollment => "start enrolling your face".into(),
        Operation::SaveEnrollment => "save or replace your enrolled face".into(),
        Operation::DeleteEnrollment => "delete your enrolled face".into(),
        Operation::DisableProtection => "turn off protection".into(),
        Operation::UpdateProfile => "change your absence profile".into(),
        Operation::ConfigureShield => "change the privacy shield app list or timing".into(),
        Operation::Meeting(d) => format!(
            "pause app hiding for {} minutes while owner checks continue",
            d.as_secs() / 60
        ),
        Operation::ClearActivity => "clear the activity history".into(),
        Operation::ChangeRetention => "change activity retention".into(),
        Operation::ChangeStartup => "change whether it opens at login".into(),
        Operation::TestVerification => "test your Mac verification for setup".into(),
        Operation::Pause(d) => match d.as_secs().div_ceil(60) {
            1 => "pause protection for 1 minute".into(),
            m => format!("pause protection for {m} minutes"),
        },
    }
}

#[derive(Clone, Copy, Default)]
pub struct MacVerifier;
impl MacVerifier {
    /// Show the system prompt now. The returned future resolves with the
    /// user's answer; a cancel, failure or unavailable policy is an error.
    pub fn prompt(
        &self,
        operation: Operation,
    ) -> Result<
        impl Future<Output = Result<(), PlatformError>> + Send + 'static + use<>,
        PlatformError,
    > {
        let policy = LAPolicy::DeviceOwnerAuthentication;
        // SAFETY: plain Objective-C object creation and calls with valid arguments.
        let context = unsafe { LAContext::new() };
        if unsafe { context.canEvaluatePolicy_error(policy) }.is_err() {
            // No password or passcode is set, or the policy is unavailable.
            return Err(PlatformError::Unsupported);
        }
        let slot = Arc::new(Mutex::new(Slot::default()));
        let shared = slot.clone();
        // The block keeps the context alive until the system replies.
        let keep = context.clone();
        let block = RcBlock::new(move |ok: Bool, _error: *mut NSError| {
            let _ = &keep;
            if let Ok(mut slot) = shared.lock() {
                slot.result = Some(if ok.as_bool() {
                    Ok(())
                } else {
                    Err(PlatformError::RequestFailed)
                });
                if let Some(w) = slot.waker.take() {
                    w.wake()
                }
            }
        });
        let text = NSString::from_str(&reason(operation));
        // SAFETY: the reply block only touches thread-safe shared state and is
        // therefore sendable, as the method requires.
        unsafe { context.evaluatePolicy_localizedReason_reply(policy, &text, &block) };
        Ok(Reply(slot))
    }
    pub async fn verify(&self, operation: Operation) -> Result<(), PlatformError> {
        self.prompt(operation)?.await
    }
}
