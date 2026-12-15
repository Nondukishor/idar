//! Pure parts of the Linux adapters, compiled on every host so they are
//! unit-tested even where no Linux session is available.
use super::SessionEvent;

/// Desktops whose screen locker answers logind's `Lock` signal and reports
/// `LockedHint`. Others are refused at arming: a lock there could not be
/// confirmed. See docs/linux.md.
pub fn supported_desktop(xdg_current_desktop: &str) -> bool {
    xdg_current_desktop
        .split(':')
        .any(|d| d.eq_ignore_ascii_case("GNOME") || d.eq_ignore_ascii_case("KDE"))
}

/// Field 22 of `/proc/<pid>/stat`: process start time in clock ticks, which
/// polkit needs to identify a `unix-process` subject. The command name in
/// field 2 may contain spaces and parentheses, so fields are counted from
/// the last `)`.
pub fn start_time(stat: &str) -> Option<u64> {
    let rest = &stat[stat.rfind(')')? + 1..];
    // `rest` starts at field 3 (state); field 22 is the 20th from there.
    rest.split_ascii_whitespace().nth(19)?.parse().ok()
}

/// What logind reports about this session. A session that is not in the
/// foreground (another user switched in) counts as locked, as on macOS.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Seen {
    pub active: bool,
    pub locked_hint: bool,
}
impl Seen {
    pub fn hidden(self) -> bool {
        !self.active || self.locked_hint
    }
    /// The event to deliver when logind changes from `self` to `next`.
    pub fn change(self, next: Seen) -> Option<SessionEvent> {
        match (self.hidden(), next.hidden()) {
            (false, true) => Some(SessionEvent::Locked),
            (true, false) => Some(SessionEvent::Unlocked),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_gnome_and_plasma_are_supported() {
        for yes in ["GNOME", "ubuntu:GNOME", "KDE", "kde"] {
            assert!(supported_desktop(yes), "{yes}");
        }
        for no in ["", "XFCE", "sway", "GNOME-Flashback-ish", "Hyprland"] {
            assert!(!supported_desktop(no), "{no}");
        }
    }

    #[test]
    fn start_time_survives_awkward_command_names() {
        let tail = "S 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 987654 20 21";
        assert_eq!(
            start_time(&format!("42 (face sentinel) {tail}")),
            Some(987654)
        );
        assert_eq!(start_time(&format!("42 (a) b)) {tail}")), Some(987654));
        assert_eq!(start_time("42 (short) S 1 2"), None);
        assert_eq!(start_time("no parenthesis"), None);
    }

    #[test]
    fn user_switching_and_lock_hint_both_hide_the_session() {
        let shown = Seen {
            active: true,
            locked_hint: false,
        };
        let locked = Seen {
            active: true,
            locked_hint: true,
        };
        let away = Seen {
            active: false,
            locked_hint: false,
        };
        assert_eq!(shown.change(locked), Some(SessionEvent::Locked));
        assert_eq!(shown.change(away), Some(SessionEvent::Locked));
        assert_eq!(locked.change(shown), Some(SessionEvent::Unlocked));
        // Switching back to a session that is still behind its lock screen
        // is not an unlock.
        let back_but_locked = Seen {
            active: true,
            locked_hint: true,
        };
        let away_locked = Seen {
            active: false,
            locked_hint: true,
        };
        assert_eq!(away_locked.change(back_but_locked), None);
        assert_eq!(locked.change(away_locked), None);
    }
}
