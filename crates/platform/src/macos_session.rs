//! macOS screen lock and session notifications.
//!
//! The lock posts the system's own Lock Screen shortcut (Control-Command-Q)
//! through Core Graphics. Posting events requires the user to allow the app
//! under Privacy & Security › Accessibility. Success means the keystroke was
//! posted, not that the session locked: the caller must wait for a
//! `SessionEvent::Locked` from [`observe`] before treating it as locked.
use super::{PlatformError, ScreenLocker, SessionEvent};
use block2::RcBlock;
use objc2_app_kit::{
    NSWorkspace, NSWorkspaceDidWakeNotification, NSWorkspaceSessionDidBecomeActiveNotification,
    NSWorkspaceSessionDidResignActiveNotification, NSWorkspaceWillSleepNotification,
};
use objc2_core_graphics::{
    CGEvent, CGEventFlags, CGEventTapLocation, CGPreflightPostEventAccess, CGRequestPostEventAccess,
};
use objc2_foundation::{NSDistributedNotificationCenter, NSNotification, NSString};
use std::{ptr::NonNull, sync::Arc};

/// kVK_ANSI_Q
const KEY_Q: u16 = 12;

/// Open the system pane using AppKit without launching a shell helper.
pub fn open_accessibility() -> bool {
    objc2_foundation::NSURL::URLWithString(&NSString::from_str(
        "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility",
    ))
    .is_some_and(|url| NSWorkspace::sharedWorkspace().openURL(&url))
}

/// True when this process may post keyboard events.
pub fn can_lock() -> bool {
    CGPreflightPostEventAccess()
}
/// Ask for permission to post events. macOS shows its own prompt the first
/// time and directs the user to System Settings; the answer applies later.
pub fn request_lock_access() -> bool {
    CGRequestPostEventAccess()
}

#[derive(Clone, Copy, Default)]
pub struct MacLocker;
impl ScreenLocker for MacLocker {
    fn request_lock(&mut self) -> Result<(), PlatformError> {
        if !can_lock() {
            return Err(PlatformError::Unsupported);
        }
        let flags = CGEventFlags::MaskControl | CGEventFlags::MaskCommand;
        for down in [true, false] {
            let event = CGEvent::new_keyboard_event(None, KEY_Q, down)
                .ok_or(PlatformError::RequestFailed)?;
            CGEvent::set_flags(Some(&event), flags);
            CGEvent::post(CGEventTapLocation::HIDEventTap, Some(&event));
        }
        Ok(())
    }
}

/// Call on the main thread, once, for the life of the process. Delivers
/// screen lock and unlock, fast user switching, sleep and wake.
///
/// Lock and unlock use the `com.apple.screenIsLocked` and
/// `com.apple.screenIsUnlocked` distributed notifications. They are widely
/// used but not documented by Apple. They are only observed; if they stop
/// arriving, a lock request is never confirmed and the policy faults
/// visibly instead of assuming the screen locked.
pub fn observe(callback: impl Fn(SessionEvent) + Send + Sync + 'static) {
    let callback = Arc::new(callback);
    let watch =
        |center: &objc2_foundation::NSNotificationCenter, name: &NSString, event: SessionEvent| {
            let callback = callback.clone();
            let block = RcBlock::new(move |_: NonNull<NSNotification>| callback(event));
            // SAFETY: the block only calls a Send + Sync callback. With no queue
            // it runs on the thread that delivers the notification.
            let token = unsafe {
                center.addObserverForName_object_queue_usingBlock(Some(name), None, None, &block)
            };
            // Observers live for the whole process.
            std::mem::forget(token);
        };
    let distributed = NSDistributedNotificationCenter::defaultCenter();
    watch(
        &distributed,
        &NSString::from_str("com.apple.screenIsLocked"),
        SessionEvent::Locked,
    );
    watch(
        &distributed,
        &NSString::from_str("com.apple.screenIsUnlocked"),
        SessionEvent::Unlocked,
    );
    let workspace = NSWorkspace::sharedWorkspace().notificationCenter();
    // SAFETY: reading immutable framework constants.
    let (sleep, wake, resign, become_active) = unsafe {
        (
            NSWorkspaceWillSleepNotification,
            NSWorkspaceDidWakeNotification,
            NSWorkspaceSessionDidResignActiveNotification,
            NSWorkspaceSessionDidBecomeActiveNotification,
        )
    };
    watch(&workspace, sleep, SessionEvent::Suspend);
    watch(&workspace, wake, SessionEvent::Resume);
    // Switching to another user hides this session like a lock.
    watch(&workspace, resign, SessionEvent::Locked);
    watch(&workspace, become_active, SessionEvent::Unlocked);
}
