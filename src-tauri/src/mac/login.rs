//! Read the old LaunchAgent preference without changing it on app launch.
//! Only an authorized settings action can register or remove a login item.
use super::*;
use objc2_service_management::{SMAppService, SMAppServiceStatus};

#[derive(Clone, Copy, Debug, PartialEq)]
enum State {
    Off,
    On,
    Pending,
    Unsupported,
}
trait Login {
    fn status(&self) -> State;
    fn legacy(&self) -> Reply<bool>;
    fn register(&self) -> Reply<()>;
    fn unregister(&self) -> Reply<()>;
    fn remove_legacy(&self) -> Reply<()>;
}

struct System<'a>(&'a AppHandle);
const UNAVAILABLE: &str =
    "Login items are unavailable. Install FaceSentinel in Applications on macOS 13 or later.";
const APPROVAL: &str =
    "Allow FaceSentinel in System Settings › General › Login Items, then check Settings again.";
const LEGACY: &str = "Could not update the previous login item. Check Login Items and try again.";
impl Login for System<'_> {
    fn status(&self) -> State {
        if !objc2::available!(macos = 13.0) {
            return State::Unsupported;
        }
        // SAFETY: the service is available on macOS 13 and later.
        match unsafe { SMAppService::mainAppService().status() } {
            SMAppServiceStatus::Enabled => State::On,
            SMAppServiceStatus::NotRegistered => State::Off,
            SMAppServiceStatus::RequiresApproval => State::Pending,
            _ => State::Unsupported,
        }
    }
    fn legacy(&self) -> Reply<bool> {
        if STORE_BUILD {
            return Ok(false);
        }
        self.0.autolaunch().is_enabled().map_err(|_| LEGACY)
    }
    fn register(&self) -> Reply<()> {
        if !objc2::available!(macos = 13.0) {
            return Err(UNAVAILABLE);
        }
        unsafe { SMAppService::mainAppService().registerAndReturnError() }.map_err(|_| UNAVAILABLE)
    }
    fn unregister(&self) -> Reply<()> {
        if !objc2::available!(macos = 13.0) {
            return Err(UNAVAILABLE);
        }
        unsafe { SMAppService::mainAppService().unregisterAndReturnError() }
            .map_err(|_| "macOS could not remove the login item.")
    }
    fn remove_legacy(&self) -> Reply<()> {
        if STORE_BUILD {
            return Err(UNAVAILABLE);
        }
        self.0.autolaunch().disable().map_err(|_| LEGACY)
    }
}

fn change(system: &impl Login, enabled: bool) -> Reply<()> {
    let legacy = system.legacy()?;
    let status = system.status();
    if enabled {
        match status {
            State::Off => system.register()?,
            State::Pending => return Err(APPROVAL),
            State::Unsupported => return Err(UNAVAILABLE),
            State::On => {}
        }
        match system.status() {
            State::On => {}
            State::Pending => return Err(APPROVAL),
            _ => return Err(UNAVAILABLE),
        }
    } else if matches!(status, State::On | State::Pending) {
        system.unregister()?;
        if system.status() != State::Off {
            return Err("macOS has not confirmed login item removal. Check Login Items.");
        }
    } else if status == State::Unsupported && !legacy {
        return Err(UNAVAILABLE);
    }
    if legacy {
        system.remove_legacy()?;
    }
    Ok(())
}

pub fn update(app: &AppHandle, enabled: bool) -> Reply<()> {
    change(&System(app), enabled)
}

pub fn view(app: &AppHandle) -> (Option<bool>, bool, bool) {
    let system = System(app);
    let state = system.status();
    let Ok(legacy) = system.legacy() else {
        return (None, false, false);
    };
    let on = match state {
        State::Unsupported if !legacy => None,
        _ => Some(legacy || matches!(state, State::On | State::Pending)),
    };
    (on, legacy, state == State::Pending)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    struct Fake {
        old: Cell<bool>,
        state: Cell<State>,
        next: State,
    }
    impl Login for Fake {
        fn status(&self) -> State {
            self.state.get()
        }
        fn legacy(&self) -> Reply<bool> {
            Ok(self.old.get())
        }
        fn register(&self) -> Reply<()> {
            self.state.set(self.next);
            Ok(())
        }
        fn unregister(&self) -> Reply<()> {
            self.state.set(State::Off);
            Ok(())
        }
        fn remove_legacy(&self) -> Reply<()> {
            self.old.set(false);
            Ok(())
        }
    }
    #[test]
    fn retains_old_item_until_registration_confirmed() {
        for next in [State::Pending, State::Unsupported, State::Off, State::On] {
            let system = Fake {
                old: Cell::new(true),
                state: Cell::new(State::Off),
                next,
            };
            assert_eq!(change(&system, true).is_ok(), next == State::On);
            assert_eq!(system.old.get(), next != State::On);
            system.state.set(State::On);
            change(&system, true).unwrap();
            assert!(!system.old.get());
            change(&system, false).unwrap();
            assert_eq!(system.status(), State::Off);
        }
    }
}
