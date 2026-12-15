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

/// Watch this session's lock, unlock, sleep and wake for the life of the
/// process. A hidden top-level window on its own thread receives the WTS
/// notifications and power broadcasts (message-only windows miss the latter).
pub fn observe(callback: impl Fn(SessionEvent) + Send + 'static) -> Result<(), PlatformError> {
    use std::{cell::RefCell, sync::mpsc};
    use windows::{Win32::System::LibraryLoader::GetModuleHandleW, core::w};
    type Handler = Box<dyn Fn(u32, WPARAM, LPARAM)>;
    thread_local! {
        static HANDLER: RefCell<Option<Handler>> = const { RefCell::new(None) };
    }
    unsafe extern "system" fn procedure(
        hwnd: HWND,
        msg: u32,
        w: WPARAM,
        l: LPARAM,
    ) -> windows::Win32::Foundation::LRESULT {
        // Power broadcasts are sent, not posted: they arrive here from
        // inside GetMessageW, so handle them now rather than after dispatch.
        if matches!(msg, WM_WTSSESSION_CHANGE | WM_POWERBROADCAST) {
            HANDLER.with(|h| {
                if let Some(handler) = h.borrow().as_ref() {
                    handler(msg, w, l)
                }
            });
        }
        unsafe { DefWindowProcW(hwnd, msg, w, l) }
    }
    let (ready, started) = mpsc::channel();
    std::thread::Builder::new()
        .name("facesentinel-session".into())
        .spawn(move || {
            // SAFETY: plain window creation on this thread with a static class
            // name and a procedure that only touches thread-local state.
            let hwnd = unsafe {
                let Ok(module) = GetModuleHandleW(None) else {
                    let _ = ready.send(Err(PlatformError::Unsupported));
                    return;
                };
                let class = WNDCLASSW {
                    lpfnWndProc: Some(procedure),
                    hInstance: module.into(),
                    lpszClassName: w!("FaceSentinelSession"),
                    ..Default::default()
                };
                if RegisterClassW(&class) == 0 {
                    let _ = ready.send(Err(PlatformError::Unsupported));
                    return;
                }
                CreateWindowExW(
                    Default::default(),
                    class.lpszClassName,
                    w!("FaceSentinel session"),
                    WS_OVERLAPPED,
                    0,
                    0,
                    0,
                    0,
                    None,
                    None,
                    Some(class.hInstance),
                    None,
                )
            };
            let Ok(hwnd) = hwnd else {
                let _ = ready.send(Err(PlatformError::Unsupported));
                return;
            };
            let registration = match SessionRegistration::register(hwnd) {
                Ok(r) => r,
                Err(e) => {
                    let _ = ready.send(Err(e));
                    return;
                }
            };
            let session = registration.session;
            HANDLER.with(|h| {
                *h.borrow_mut() = Some(Box::new(move |m, w, l| {
                    if let Some(event) = decode(session, m, w, l) {
                        callback(event)
                    }
                }))
            });
            let _ = ready.send(Ok(()));
            let mut msg = MSG::default();
            // SAFETY: a standard message loop for the window this thread owns.
            // The registration lives as long as the loop, i.e. the process.
            while unsafe { GetMessageW(&mut msg, None, 0, 0) }.as_bool() {
                unsafe { DispatchMessageW(&msg) };
            }
            drop(registration);
        })
        .map_err(|_| PlatformError::Unsupported)?;
    started.recv().unwrap_or(Err(PlatformError::Unsupported))
}
