use super::{PlatformError, ScreenLocker, SessionEvent};
use windows::Win32::{
    Foundation::{HWND, LPARAM, WPARAM},
    System::{RemoteDesktop::*, Shutdown::LockWorkStation},
    UI::WindowsAndMessaging::*,
};

pub struct WindowsLocker;
impl ScreenLocker for WindowsLocker {
    fn request_lock(&mut self) -> Result<(), PlatformError> {
        // No input pointers. Success means asynchronous submission only.
        unsafe { LockWorkStation() }.map_err(|_| PlatformError::RequestFailed)
    }
}

/// Keep on the owning window thread. Drop before destroying the window.
pub struct SessionRegistration {
    window: HWND,
    session: u32,
}
impl SessionRegistration {
    pub fn register(window: HWND) -> Result<Self, PlatformError> {
        if window.0.is_null() {
            return Err(PlatformError::Unsupported);
        }
        let mut session = 0;
        // The output pointer is live and writable for this synchronous call.
        unsafe { ProcessIdToSessionId(std::process::id(), &mut session) }
            .map_err(|_| PlatformError::Unsupported)?;
        if session == 0 {
            return Err(PlatformError::Unsupported);
        }
        unsafe { WTSRegisterSessionNotification(window, NOTIFY_FOR_THIS_SESSION) }
            .map_err(|_| PlatformError::RequestFailed)?;
        Ok(Self { window, session })
    }
    pub fn event(&self, msg: u32, w: WPARAM, l: LPARAM) -> Option<SessionEvent> {
        decode(self.session, msg, w, l)
    }
}
fn decode(session: u32, msg: u32, w: WPARAM, l: LPARAM) -> Option<SessionEvent> {
    match (msg, u32::try_from(w.0).ok()?) {
        (WM_WTSSESSION_CHANGE, code) if u32::try_from(l.0).ok() == Some(session) => match code {
            WTS_SESSION_LOCK => Some(SessionEvent::Locked),
            WTS_SESSION_UNLOCK => Some(SessionEvent::Unlocked),
            _ => None,
        },
        (WM_POWERBROADCAST, PBT_APMSUSPEND) => Some(SessionEvent::Suspend),
        // Automatic resume is sent for both unattended and interactive wakes.
        // Ignore the second user-present notification for the same wake.
        (WM_POWERBROADCAST, PBT_APMRESUMEAUTOMATIC | PBT_APMRESUMECRITICAL) => {
            Some(SessionEvent::Resume)
        }
        _ => None,
    }
}
impl Drop for SessionRegistration {
    fn drop(&mut self) {
        let _ = unsafe { WTSUnRegisterSessionNotification(self.window) };
    }
}

#[test]
fn current_session_only() {
    let event = |id, code| decode(3, WM_WTSSESSION_CHANGE, WPARAM(code as usize), LPARAM(id));
    assert_eq!(event(4, WTS_SESSION_LOCK), None);
    assert_eq!(event(3, WTS_SESSION_LOCK), Some(SessionEvent::Locked));
    assert_eq!(event(3, WTS_SESSION_UNLOCK), Some(SessionEvent::Unlocked));
    assert_eq!(
        decode(
            3,
            WM_POWERBROADCAST,
            WPARAM(PBT_APMSUSPEND as usize),
            LPARAM(0)
        ),
        Some(SessionEvent::Suspend)
    );
}
