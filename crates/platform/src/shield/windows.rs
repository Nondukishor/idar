use super::{PlatformError, Shield, layout::*};
use std::{
    collections::{BTreeMap, BTreeSet},
    mem::size_of,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};
use windows::{
    Win32::{
        Foundation::{CloseHandle, HANDLE, HWND, LPARAM, RECT},
        Graphics::{
            Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute},
            Gdi::*,
        },
        Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation},
        System::{Com::*, SystemServices::SS_BLACKRECT, Threading::*},
        UI::{
            HiDpi::*,
            Shell::{IVirtualDesktopManager, VirtualDesktopManager},
            WindowsAndMessaging::*,
        },
    },
    core::{BOOL, PWSTR, w},
};

type Result<T> = std::result::Result<T, PlatformError>;
const FAIL: PlatformError = PlatformError::RequestFailed;

struct OwnedHandle(HANDLE);
impl Drop for OwnedHandle {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}
fn process(pid: u32) -> Option<(String, bool)> {
    // Only query executable identity and elevation. Never open for write or read memory.
    unsafe {
        let handle = OwnedHandle(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?);
        let mut path = vec![0u16; 32768];
        let mut len = path.len() as u32;
        QueryFullProcessImageNameW(
            handle.0,
            PROCESS_NAME_WIN32,
            PWSTR(path.as_mut_ptr()),
            &mut len,
        )
        .ok()?;
        let image = String::from_utf16(&path[..len as usize]).ok()?;
        let mut token = HANDLE::default();
        let mut elevation = TOKEN_ELEVATION::default();
        let mut size = 0;
        let standard = if OpenProcessToken(handle.0, TOKEN_QUERY, &mut token).is_ok() {
            let token = OwnedHandle(token);
            GetTokenInformation(
                token.0,
                TokenElevation,
                Some((&raw mut elevation).cast()),
                size_of::<TOKEN_ELEVATION>() as u32,
                &mut size,
            )
            .is_ok()
                && elevation.TokenIsElevated == 0
        } else {
            false
        };
        Some((image, standard))
    }
}

unsafe extern "system" fn collect(window: HWND, param: LPARAM) -> BOOL {
    // EnumWindows calls synchronously and param points at the caller's live vector.
    unsafe { &mut *(param.0 as *mut Vec<HWND>) }.push(window);
    BOOL(1)
}

fn scan(manager: &IVirtualDesktopManager) -> Result<Vec<Target>> {
    let mut handles = Vec::<HWND>::new();
    let mut result = Vec::new();
    let mut images = BTreeMap::new();
    // All API output buffers are stack-owned for each synchronous call.
    unsafe {
        EnumWindows(Some(collect), LPARAM((&raw mut handles) as isize)).map_err(|_| FAIL)?;
        for window in handles {
            let mut pid = 0;
            if GetWindowThreadProcessId(window, Some(&mut pid)) == 0
                || pid == std::process::id()
                || window == GetShellWindow()
                || !IsWindowVisible(window).as_bool()
                || IsIconic(window).as_bool()
            {
                continue;
            }
            let Some((image, standard)) =
                images.entry(pid).or_insert_with(|| process(pid)).as_ref()
            else {
                continue;
            };
            let mut r = RECT::default();
            let mut info = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            let mut cloaked = 0u32;
            let supported = *standard
                && manager
                    .IsWindowOnCurrentVirtualDesktop(window)
                    .is_ok_and(|b| b.as_bool())
                && DwmGetWindowAttribute(window, DWMWA_CLOAKED, (&raw mut cloaked).cast(), 4)
                    .is_ok()
                && cloaked == 0
                && GetWindowRect(window, &mut r).is_ok()
                && GetMonitorInfoW(
                    MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST),
                    &mut info,
                )
                .as_bool()
                && !(r.left <= info.rcMonitor.left
                    && r.top <= info.rcMonitor.top
                    && r.right >= info.rcMonitor.right
                    && r.bottom >= info.rcMonitor.bottom);
            result.push(Target {
                key: (window.0 as usize, pid),
                image: image.clone(),
                supported,
                bounds: Rect {
                    left: r.left,
                    top: r.top,
                    width: r.right.saturating_sub(r.left),
                    height: r.bottom.saturating_sub(r.top),
                },
            });
        }
    }
    Ok(result)
}

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() }
    }
}
fn desktop() -> Result<(Apartment, IVirtualDesktopManager)> {
    // Both callers create an isolated STA thread. Its DPI context ends with the thread.
    unsafe {
        if SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)
            .0
            .is_null()
        {
            return Err(FAIL);
        }
        CoInitializeEx(None, COINIT_APARTMENTTHREADED)
            .ok()
            .map_err(|_| FAIL)?;
        let apartment = Apartment;
        let manager = CoCreateInstance(&VirtualDesktopManager, None, CLSCTX_INPROC_SERVER)
            .map_err(|_| FAIL)?;
        Ok((apartment, manager))
    }
}
pub fn running_apps() -> Result<Vec<String>> {
    thread::Builder::new()
        .spawn(|| {
            let (_apartment, manager) = desktop()?;
            let apps: BTreeSet<_> = scan(&manager)?
                .into_iter()
                .filter(|w| w.supported && w.bounds.width > 0 && w.bounds.height > 0)
                .map(|w| w.image)
                .collect();
            Ok(apps.into_iter().collect())
        })
        .map_err(|_| FAIL)?
        .join()
        .map_err(|_| FAIL)?
}

struct Panel(HWND);
impl Drop for Panel {
    fn drop(&mut self) {
        let _ = unsafe { DestroyWindow(self.0) };
    }
}
impl Panel {
    fn position(&self, r: Rect) -> Result<()> {
        unsafe {
            SetWindowPos(
                self.0,
                Some(HWND_TOPMOST),
                r.left,
                r.top,
                r.width,
                r.height,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            )
            .map_err(|_| FAIL)?;
            let mut actual = RECT::default();
            GetWindowRect(self.0, &mut actual).map_err(|_| FAIL)?;
            if !IsWindowVisible(self.0).as_bool()
                || actual.left != r.left
                || actual.top != r.top
                || actual.right != r.left.saturating_add(r.width)
                || actual.bottom != r.top.saturating_add(r.height)
            {
                return Err(FAIL);
            }
        }
        Ok(())
    }
}
impl Cover for Panel {
    fn place(previous: Option<&mut Self>, bounds: Rect) -> Result<Option<Self>> {
        if let Some(old) = previous {
            old.position(bounds)?;
            return Ok(None);
        }
        // Only our own non-activating black STATIC popups are created or moved.
        let panel = Self(
            unsafe {
                CreateWindowExW(
                    WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                    w!("STATIC"),
                    None,
                    WS_POPUP | WINDOW_STYLE(SS_BLACKRECT.0),
                    0,
                    0,
                    0,
                    0,
                    None,
                    None,
                    None,
                    None,
                )
            }
            .map_err(|_| FAIL)?,
        );
        panel.position(bounds)?;
        Ok(Some(panel))
    }
}

struct Active {
    failed: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    thread: thread::JoinHandle<Result<()>>,
}
impl Drop for Active {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}
pub struct WindowsShield {
    selected: Vec<String>,
    active: Option<Active>,
}
impl WindowsShield {
    /// Call only with a nonempty, explicitly consented list from protected settings.
    pub fn new(selected: Vec<String>) -> Result<Self> {
        if selected.is_empty() {
            return Err(PlatformError::Unsupported);
        }
        Ok(Self {
            selected,
            active: None,
        })
    }
}
impl Shield for WindowsShield {
    fn cover(&mut self) -> Result<()> {
        if self.active.is_some() {
            return if self.failed() { Err(FAIL) } else { Ok(()) };
        }
        let stop = Arc::new(AtomicBool::new(false));
        let exit = stop.clone();
        let failed = Arc::new(AtomicBool::new(false));
        let report = failed.clone();
        let selected = self.selected.clone();
        let thread = thread::Builder::new()
            .name("privacy-covers".into())
            .spawn(move || {
                let (_apartment, manager) = desktop()?;
                let mut covers = BTreeMap::<_, Panel>::new();
                while !exit.load(Ordering::Acquire) {
                    let mut message = MSG::default();
                    unsafe {
                        while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                            DispatchMessageW(&message);
                        }
                    }
                    // Keep existing covers while the policy requests a lock.
                    if scan(&manager)
                        .and_then(|targets| sync(&mut covers, &selected, targets))
                        .is_err()
                    {
                        report.store(true, Ordering::Release);
                    }
                    thread::sleep(Duration::from_millis(50));
                }
                Ok(())
            })
            .map_err(|_| FAIL)?;
        self.active = Some(Active {
            stop,
            thread,
            failed,
        });
        Ok(())
    }
    fn failed(&self) -> bool {
        self.active
            .as_ref()
            .is_some_and(|a| a.failed.load(Ordering::Acquire) || a.thread.is_finished())
    }
    fn uncover(&mut self) {
        self.active = None
    }
}
