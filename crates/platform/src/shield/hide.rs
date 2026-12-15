//! Shield by hiding whole applications, as macOS's own Hide command does.
//! Platform-independent so the rules are unit-tested on every host.
//!
//! - Only apps FaceSentinel hid are restored, and only if they are still
//!   hidden: an app the user showed again or quit is left alone.
//! - While covered, any selected app that is visible after a short grace
//!   period (hiding is asynchronous) is a failure. That includes an app
//!   launched during the cover and one the user showed again. The policy
//!   answers a failure with a lock.
use super::PlatformError;
use std::time::{Duration, Instant};

/// Time for a hide request to take effect before a visible app counts.
pub(super) const GRACE: Duration = Duration::from_millis(750);

pub(super) trait App {
    /// Identity matched against the selected list (a bundle path on macOS).
    fn path(&self) -> Option<String>;
    fn pid(&self) -> i32;
    fn hidden(&self) -> bool;
    fn terminated(&self) -> bool;
    /// Asks the app to hide; true when the request was accepted.
    fn hide(&self) -> bool;
    fn unhide(&self) -> bool;
}

pub(super) struct Hider<A> {
    selected: Vec<String>,
    ours: Vec<A>,
    since: Option<Instant>,
}
impl<A: App> Hider<A> {
    pub fn new(selected: Vec<String>) -> Result<Self, PlatformError> {
        if selected.is_empty() {
            return Err(PlatformError::Unsupported);
        }
        Ok(Self {
            selected,
            ours: Vec::new(),
            since: None,
        })
    }
    fn chosen(&self, app: &A) -> bool {
        !app.terminated() && app.path().is_some_and(|p| self.selected.contains(&p))
    }
    pub fn cover(&mut self, running: Vec<A>, now: Instant) -> Result<(), PlatformError> {
        self.since.get_or_insert(now);
        for app in running {
            if !self.chosen(&app) || app.hidden() {
                continue;
            }
            if self.ours.iter().any(|o| o.pid() == app.pid()) {
                continue;
            }
            if !app.hide() {
                return Err(PlatformError::RequestFailed);
            }
            self.ours.push(app);
        }
        Ok(())
    }
    /// True once a selected app is visible past the grace period.
    pub fn exposed(&self, running: &[A], now: Instant) -> bool {
        let Some(since) = self.since else {
            return false;
        };
        now.saturating_duration_since(since) >= GRACE
            && running.iter().any(|a| self.chosen(a) && !a.hidden())
    }
    pub fn uncover(&mut self) {
        for app in self.ours.drain(..) {
            if !app.terminated() && app.hidden() {
                app.unhide();
            }
        }
        self.since = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::Cell, rc::Rc};

    #[derive(Clone)]
    struct Fake {
        path: &'static str,
        pid: i32,
        hidden: Rc<Cell<bool>>,
        gone: Rc<Cell<bool>>,
        accepts: bool,
        unhides: Rc<Cell<u32>>,
    }
    fn app(path: &'static str, pid: i32) -> Fake {
        Fake {
            path,
            pid,
            hidden: Rc::default(),
            gone: Rc::default(),
            accepts: true,
            unhides: Rc::default(),
        }
    }
    impl App for Fake {
        fn path(&self) -> Option<String> {
            Some(self.path.into())
        }
        fn pid(&self) -> i32 {
            self.pid
        }
        fn hidden(&self) -> bool {
            self.hidden.get()
        }
        fn terminated(&self) -> bool {
            self.gone.get()
        }
        fn hide(&self) -> bool {
            if self.accepts {
                self.hidden.set(true)
            }
            self.accepts
        }
        fn unhide(&self) -> bool {
            self.unhides.set(self.unhides.get() + 1);
            self.hidden.set(false);
            true
        }
    }
    const MAIL: &str = "/Applications/Mail.app";
    const NOTES: &str = "/Applications/Notes.app";

    #[test]
    fn hides_only_selected_and_restores_only_its_own() {
        let t = Instant::now();
        let mail = app(MAIL, 1);
        let notes = app(NOTES, 2);
        let already = app(MAIL, 3);
        already.hidden.set(true);
        let mut h = Hider::new(vec![MAIL.into()]).unwrap();
        h.cover(vec![mail.clone(), notes.clone(), already.clone()], t)
            .unwrap();
        assert!(mail.hidden() && !notes.hidden());
        h.uncover();
        assert!(!mail.hidden());
        // The user hid that one: it stays hidden.
        assert!(already.hidden());
        assert_eq!(already.unhides.get(), 0);
    }

    #[test]
    fn leaves_alone_apps_the_user_showed_or_quit() {
        let t = Instant::now();
        let shown = app(MAIL, 1);
        let quit = app(MAIL, 2);
        let mut h = Hider::new(vec![MAIL.into()]).unwrap();
        h.cover(vec![shown.clone(), quit.clone()], t).unwrap();
        shown.hidden.set(false);
        quit.gone.set(true);
        h.uncover();
        assert_eq!(shown.unhides.get(), 0);
        assert_eq!(quit.unhides.get(), 0);
    }

    #[test]
    fn visible_selected_app_fails_after_grace_only() {
        let t = Instant::now();
        let mail = app(MAIL, 1);
        let mut h = Hider::new(vec![MAIL.into()]).unwrap();
        h.cover(vec![mail.clone()], t).unwrap();
        let late = app(MAIL, 9);
        let running = [mail.clone(), late];
        assert!(!h.exposed(&running, t + GRACE / 2));
        assert!(h.exposed(&running, t + GRACE));
        assert!(!h.exposed(std::slice::from_ref(&mail), t + GRACE));
        mail.hidden.set(false);
        assert!(h.exposed(&[mail], t + GRACE));
    }

    #[test]
    fn refused_hide_and_empty_selection_are_errors() {
        assert!(Hider::<Fake>::new(vec![]).is_err());
        let mut stubborn = app(MAIL, 1);
        stubborn.accepts = false;
        let mut h = Hider::new(vec![MAIL.into()]).unwrap();
        assert_eq!(
            h.cover(vec![stubborn], Instant::now()),
            Err(PlatformError::RequestFailed)
        );
    }
}
