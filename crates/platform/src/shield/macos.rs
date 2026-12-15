//! macOS privacy shield: hides the selected applications with
//! `NSRunningApplication.hide`, the same as the app's own Hide command.
//! Needs no extra permission. Best-effort visual privacy only: hidden apps
//! still appear in screen sharing of other windows' content, the Dock and
//! the app switcher, and any app can show itself again. A visible selected
//! app while covered is reported as a failure, which the policy turns into
//! a lock.
use super::{
    PlatformError, Shield,
    hide::{App, Hider},
};
use objc2::rc::{Retained, autoreleasepool};
use objc2_app_kit::{NSApplicationActivationPolicy, NSRunningApplication, NSWorkspace};
use std::time::Instant;

struct Running(Retained<NSRunningApplication>);
impl App for Running {
    fn path(&self) -> Option<String> {
        Some(self.0.bundleURL()?.path()?.to_string())
    }
    fn pid(&self) -> i32 {
        self.0.processIdentifier()
    }
    fn hidden(&self) -> bool {
        self.0.isHidden()
    }
    fn terminated(&self) -> bool {
        self.0.isTerminated()
    }
    fn hide(&self) -> bool {
        self.0.hide()
    }
    fn unhide(&self) -> bool {
        self.0.unhide()
    }
}

/// Regular (Dock) apps other than FaceSentinel itself.
fn running() -> Vec<Running> {
    let me = std::process::id() as i32;
    NSWorkspace::sharedWorkspace()
        .runningApplications()
        .iter()
        .filter(|a| {
            a.activationPolicy() == NSApplicationActivationPolicy::Regular
                && a.processIdentifier() != me
        })
        .map(Running)
        .collect()
}

/// Bundle paths of the regular apps running now, for the selection list.
pub fn running_apps() -> Result<Vec<String>, PlatformError> {
    let mut paths: Vec<String> = running().iter().filter_map(App::path).collect();
    paths.sort();
    paths.dedup();
    Ok(paths)
}

pub struct MacShield(Hider<Running>);
impl MacShield {
    /// `selected` holds bundle paths from [`running_apps`].
    pub fn new(selected: Vec<String>) -> Result<Self, PlatformError> {
        Hider::new(selected).map(Self)
    }
}
impl Shield for MacShield {
    fn cover(&mut self) -> Result<(), PlatformError> {
        autoreleasepool(|_| self.0.cover(running(), Instant::now()))
    }
    fn failed(&self) -> bool {
        autoreleasepool(|_| self.0.exposed(&running(), Instant::now()))
    }
    fn uncover(&mut self) {
        autoreleasepool(|_| self.0.uncover())
    }
}

/// Read-only: lists apps on this Mac without hiding anything.
/// `cargo test -p fs-platform -- --ignored lists_running_bundles`
#[test]
#[ignore = "needs a logged-in macOS session"]
fn lists_running_bundles() {
    let apps = running_apps().unwrap();
    assert!(!apps.is_empty());
    assert!(
        apps.iter()
            .all(|p| p.starts_with('/') && p.ends_with(".app"))
    );
}
