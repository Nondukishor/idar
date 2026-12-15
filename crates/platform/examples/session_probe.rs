//! Opt-in interactive Windows diagnostic. Never run a real lock from tests.
#[cfg(not(windows))]
fn main() {
    eprintln!("Windows interactive session required.");
}

#[cfg(windows)]
fn main() -> Result<(), String> {
    use fs_platform::{ScreenLocker, SessionEvent, SessionRegistration, WindowsLocker};
    use std::{
        cell::RefCell,
        io::{self, IsTerminal},
        time::{Duration, Instant},
    };
    use windows::{
        Win32::{
            Foundation::{HWND, LPARAM, LRESULT, WPARAM},
            System::LibraryLoader::GetModuleHandleW,
            UI::WindowsAndMessaging::*,
        },
        core::w,
    };

    thread_local! {
    static EVENTS:RefCell<Vec<(u32,WPARAM,LPARAM)>>=const{RefCell::new(Vec::new())};
    }
    unsafe extern "system" fn procedure(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        if matches!(msg, WM_WTSSESSION_CHANGE | WM_POWERBROADCAST) {
            EVENTS.with(|q| q.borrow_mut().push((msg, w, l)));
        }
        unsafe { DefWindowProcW(hwnd, msg, w, l) }
    }
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.len() != 1 || !(args[0] == "--observe" || args[0] == "--request-lock") {
        return Err("Specify --observe or --request-lock".into());
    }
    let request = args[0] == "--request-lock";
    if request {
        if std::env::var_os("CI").is_some() || !io::stdin().is_terminal() {
            return Err("Interactive terminal required outside CI".into());
        }
        eprintln!(
            "This will lock your Windows session once. Save work and confirm you can sign back in. Type LOCK to continue."
        );
        let mut line = String::new();
        io::stdin()
            .read_line(&mut line)
            .map_err(|e| e.to_string())?;
        if line.trim() != "LOCK" {
            return Err("Cancelled".into());
        }
    }
    // A hidden top-level window receives power broadcasts and WTS messages on this thread.
    let hwnd = unsafe {
        let class = WNDCLASSW {
            lpfnWndProc: Some(procedure),
            hInstance: GetModuleHandleW(None).map_err(|e| e.to_string())?.into(),
            lpszClassName: w!("FaceSentinelSessionProbe"),
            ..Default::default()
        };
        if RegisterClassW(&class) == 0 {
            return Err("Could not register probe window".into());
        }
        CreateWindowExW(
            Default::default(),
            class.lpszClassName,
            w!("FaceSentinel diagnostic"),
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
        .map_err(|e| e.to_string())?
    };
    let registration = SessionRegistration::register(hwnd)
        .map_err(|e| format!("Session registration failed: {e:?}"))?;
    let start = Instant::now();
    if request {
        WindowsLocker
            .request_lock()
            .map_err(|e| format!("Lock submission failed: {e:?}"))?;
        println!("Lock submitted, awaiting WTS confirmation.");
    } else {
        println!("Observing this session for 120 seconds. No lock will be requested.")
    }
    let mut locked = false;
    let mut unlocked = false;
    while !unlocked && start.elapsed() < Duration::from_secs(120) {
        let mut msg = MSG::default();
        unsafe {
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&msg);
            }
        }
        for (msg, w, l) in EVENTS.with(|q| q.take()) {
            if let Some(event) = registration.event(msg, w, l) {
                println!("{:?} {event:?}", start.elapsed());
                match event {
                    SessionEvent::Locked => locked = true,
                    SessionEvent::Unlocked if locked => unlocked = true,
                    _ => {}
                }
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    drop(registration);
    unsafe { DestroyWindow(hwnd) }.map_err(|e| e.to_string())?;
    if request && !unlocked {
        return Err("No complete lock/unlock notification pair observed".into());
    }
    Ok(())
}
