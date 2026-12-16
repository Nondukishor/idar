//! Settings and non-biometric event codes only. Whether protection should be
//! restored after relaunch is remembered here; the enrollment itself never is.
use serde::{Deserialize, Serialize};
use std::{
    fs::File,
    io::{self, Read},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};
use tempfile::NamedTempFile;

#[derive(Default, Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Profile {
    Strict,
    #[default]
    Balanced,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Code {
    Opened,
    ConsentGranted,
    ConsentRevoked,
    ProfileChanged,
    LockDelayChanged,
    StartupEnabled,
    StartupDisabled,
    Simulation,
    LockSubmitted,
    LockFailed,
    RetentionChanged,
    ShieldChanged,
    EnrollmentSaved,
    EnrollmentDeleted,
    ProtectionOn,
    ProtectionOff,
    /// A lock was requested while lock requests are a dry run.
    DryRunLock,
    ProtectionFault,
    /// The owner verified a timed pause; the camera is off until it ends.
    ProtectionPaused,
    /// A pause ended, early or on time, and verification started again.
    ProtectionResumed,
}

/// Why the policy acted, as a persisted code. Kept apart from the policy's own
/// type so the file format does not change when the policy does.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Reason {
    StartupExpired,
    OwnerMissing,
    Replacement,
    Spoof,
    AdditionalFace,
    ShieldFailed,
    CameraFailed,
    InferenceFailed,
    StaleStream,
    ClockRegression,
    RequestRejected,
    ConfirmationTimeout,
}
impl From<fs_security::policy::Reason> for Reason {
    fn from(r: fs_security::policy::Reason) -> Self {
        use fs_security::policy::Reason as P;
        match r {
            P::StartupExpired => Self::StartupExpired,
            P::OwnerMissing => Self::OwnerMissing,
            P::Replacement => Self::Replacement,
            P::Spoof => Self::Spoof,
            P::AdditionalFace => Self::AdditionalFace,
            P::ShieldFailed => Self::ShieldFailed,
            P::CameraFailed => Self::CameraFailed,
            P::InferenceFailed => Self::InferenceFailed,
            P::StaleStream => Self::StaleStream,
            P::ClockRegression => Self::ClockRegression,
            P::RequestRejected => Self::RequestRejected,
            P::ConfirmationTimeout => Self::ConfirmationTimeout,
        }
    }
}

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub at: u64,
    pub code: Code,
    /// Older files have no reason; events that are not policy actions never do.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<Reason>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ShieldPrefs {
    pub apps: Vec<String>,
    pub confirm_ms: u16,
    pub restore_ms: u16,
}
impl Default for ShieldPrefs {
    fn default() -> Self {
        Self {
            apps: vec![],
            confirm_ms: 300,
            restore_ms: 1000,
        }
    }
}
impl ShieldPrefs {
    pub fn valid(&self) -> bool {
        (100..=2000).contains(&self.confirm_ms)
            && (250..=5000).contains(&self.restore_ms)
            && self.apps.len() <= 16
            && self.apps.iter().enumerate().all(|(i, path)| {
                !path.is_empty()
                    && path.len() <= 1024
                    && !path.chars().any(char::is_control)
                    && !self.apps[..i].contains(path)
            })
    }
}

/// Protection to restore at launch. Only turning protection off (with OS
/// verification) or withdrawing consent clears it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Remembered {
    pub dry_run: bool,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Snapshot {
    #[cfg(target_os = "macos")]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub camera_id: Option<String>,
    #[serde(default)]
    pub shield: ShieldPrefs,
    #[serde(default)]
    pub protection: Option<Remembered>,
    version: u8,
    pub consent: bool,
    pub profile: Profile,
    /// The owner's lock delay. None uses the profile's default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lock_delay_ms: Option<u32>,
    pub retention_days: u16,
    pub events: Vec<Entry>,
}

impl Default for Snapshot {
    fn default() -> Self {
        Self {
            version: 1,
            #[cfg(target_os = "macos")]
            camera_id: None,
            shield: ShieldPrefs::default(),
            protection: None,
            consent: false,
            profile: Profile::default(),
            lock_delay_ms: None,
            retention_days: 30,
            events: Vec::new(),
        }
    }
}

pub enum Change {
    #[cfg(target_os = "macos")]
    Camera(String),
    Consent(bool),
    Profile(Profile),
    /// A delay from `ABSENCE_CHOICES_MS`, or None for the profile default.
    LockDelay(Option<u32>),
    Shield(ShieldPrefs),
    Retention(u16),
    Clear,
    Record(Code),
    /// Record a policy action with the reason the policy gave for it.
    Because(Code, Option<Reason>),
    /// Set or forget the protection to restore at launch. Records no event;
    /// turning protection on or off records its own.
    Remember(Option<Remembered>),
}
const LIMIT: usize = 256;
impl Snapshot {
    fn prune(&mut self, now: u64) {
        let oldest = now.saturating_sub(self.retention_days as u64 * 86400);
        self.events.retain(|e| e.at > oldest);
        self.events.truncate(LIMIT);
    }
    fn apply(&mut self, change: Change, now: u64) -> io::Result<()> {
        let mut reason = None;
        let code = match change {
            Change::Consent(value) => {
                self.consent = value;
                if !value {
                    self.protection = None;
                }
                if value {
                    Code::ConsentGranted
                } else {
                    Code::ConsentRevoked
                }
            }
            #[cfg(target_os = "macos")]
            Change::Camera(id) => {
                if id.is_empty() || id.len() > 1024 || id.chars().any(char::is_control) {
                    return Err(io::ErrorKind::InvalidInput.into());
                }
                self.camera_id = Some(id);
                return Ok(());
            }
            Change::Shield(prefs) => {
                if !prefs.valid() {
                    return Err(io::ErrorKind::InvalidInput.into());
                }
                self.shield = prefs;
                Code::ShieldChanged
            }
            Change::Profile(profile) => {
                self.profile = profile;
                Code::ProfileChanged
            }
            Change::LockDelay(delay) => {
                if delay.is_some_and(|d| !fs_security::policy::ABSENCE_CHOICES_MS.contains(&d)) {
                    return Err(io::ErrorKind::InvalidInput.into());
                }
                self.lock_delay_ms = delay;
                Code::LockDelayChanged
            }
            Change::Retention(days) if (1..=365).contains(&days) => {
                self.retention_days = days;
                Code::RetentionChanged
            }
            Change::Retention(_) => return Err(io::ErrorKind::InvalidInput.into()),
            Change::Clear => {
                self.events.clear();
                return Ok(());
            }
            Change::Remember(protection) => {
                if protection.is_some() && !self.consent {
                    return Err(io::ErrorKind::InvalidInput.into());
                }
                self.protection = protection;
                return Ok(());
            }
            Change::Record(code) => code,
            Change::Because(code, why) => {
                reason = why;
                code
            }
        };
        self.events.insert(
            0,
            Entry {
                at: now,
                code,
                reason,
            },
        );
        self.prune(now);
        Ok(())
    }
}

pub struct DesktopStore {
    dir: PathBuf,
    data: Snapshot,
}
fn now() -> io::Result<u64> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .map_err(io::Error::other)
}
fn write(dir: &Path, name: &str, data: &impl Serialize) -> io::Result<PathBuf> {
    let mut tmp = NamedTempFile::new_in(dir)?;
    serde_json::to_writer(&mut tmp, data)?;
    if tmp.as_file().metadata()?.len() > 65536 {
        return Err(io::ErrorKind::InvalidData.into());
    }
    tmp.as_file().sync_all()?;
    let dest = dir.join(name);
    tmp.persist(&dest).map_err(|e| e.error)?;
    Ok(dest)
}
const FILE: &str = "desktop.json";
impl DesktopStore {
    pub fn open(dir: PathBuf) -> io::Result<Self> {
        std::fs::create_dir_all(&dir)?;
        let data: Snapshot = match File::open(dir.join(FILE)) {
            Ok(file) => {
                if file.metadata()?.len() > 65536 {
                    return Err(io::ErrorKind::InvalidData.into());
                }
                serde_json::from_reader(file.take(65537))?
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => Snapshot::default(),
            Err(e) => return Err(e),
        };
        if data.version != 1
            || !data.shield.valid()
            || (data.protection.is_some() && !data.consent)
            || !(1..=365).contains(&data.retention_days)
            || data.events.len() > LIMIT
            || data.events.iter().any(|e| e.at > 253_402_300_799)
        {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let mut store = Self { dir, data };
        store.update(Change::Record(Code::Opened))?;
        Ok(store)
    }
    pub fn snapshot(&mut self) -> io::Result<Snapshot> {
        let mut next = self.data.clone();
        next.prune(now()?);
        if next.events.len() != self.data.events.len() {
            self.commit(next)?
        }
        Ok(self.data.clone())
    }
    fn commit(&mut self, next: Snapshot) -> io::Result<()> {
        write(&self.dir, FILE, &next)?;
        self.data = next;
        Ok(())
    }
    pub fn update(&mut self, change: Change) -> io::Result<()> {
        let mut next = self.data.clone();
        next.apply(change, now()?)?;
        self.commit(next)
    }
    pub fn export(&mut self) -> io::Result<PathBuf> {
        let entries = self.snapshot()?.events;
        write(&self.dir, "activity-export.json", &entries)
    }
}

#[test]
fn legacy_settings_and_private_app_selection() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join(FILE),
        r#"{"version":1,"consent":false,"profile":"balanced","retentionDays":30,"events":[]}"#,
    )
    .unwrap();
    let mut store = DesktopStore::open(dir.path().into()).unwrap();
    let mut prefs = store.snapshot().unwrap().shield;
    assert!(prefs.apps.is_empty());
    prefs.apps.push("private.exe".into());
    store.update(Change::Shield(prefs.clone())).unwrap();
    prefs.apps.push("private.exe".into());
    assert!(store.update(Change::Shield(prefs)).is_err());
    assert!(
        !std::fs::read_to_string(store.export().unwrap())
            .unwrap()
            .contains("private.exe")
    );
    assert_eq!(
        DesktopStore::open(dir.path().into())
            .unwrap()
            .snapshot()
            .unwrap()
            .shield
            .apps,
        ["private.exe"]
    );
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn retention_and_capacity() {
        let mut s = Snapshot::default();
        for i in 1..300 {
            s.apply(Change::Record(Code::Opened), i).unwrap()
        }
        assert_eq!(s.events.len(), LIMIT);
        assert_eq!(s.events[0].at, 299);
        s.apply(Change::Retention(1), 86699).unwrap();
        assert_eq!(s.events.len(), 1);
        assert!(s.apply(Change::Retention(0), 87000).is_err());
    }
    #[test]
    fn reasons_persist_and_older_entries_still_load() {
        let mut s = Snapshot::default();
        let why = Some(fs_security::policy::Reason::OwnerMissing.into());
        s.apply(Change::Because(Code::LockSubmitted, why), 5)
            .unwrap();
        s.apply(Change::Record(Code::Opened), 6).unwrap();
        let text = serde_json::to_string(&s.events).unwrap();
        assert_eq!(
            text,
            r#"[{"at":6,"code":"opened"},{"at":5,"code":"lockSubmitted","reason":"ownerMissing"}]"#
        );
        let old: Vec<Entry> = serde_json::from_str(r#"[{"at":1,"code":"lockFailed"}]"#).unwrap();
        assert_eq!(old[0].reason, None);
        assert!(
            serde_json::from_str::<Vec<Entry>>(r#"[{"at":1,"code":"opened","reason":"bogus"}]"#)
                .is_err()
        );
    }
    #[test]
    #[cfg(target_os = "macos")]
    fn mac_camera_persists_without_exporting_device_ids() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = DesktopStore::open(dir.path().into()).unwrap();
        assert!(store.snapshot().unwrap().camera_id.is_none());
        assert!(store.update(Change::Camera(String::new())).is_err());
        store
            .update(Change::Camera("private-device".into()))
            .unwrap();
        let mut reopened = DesktopStore::open(dir.path().into()).unwrap();
        assert_eq!(
            reopened.snapshot().unwrap().camera_id.as_deref(),
            Some("private-device")
        );
        assert!(
            !std::fs::read_to_string(reopened.export().unwrap())
                .unwrap()
                .contains("private-device")
        );
    }
    #[test]
    fn lock_delay_accepts_offered_choices_only() {
        let dir = tempfile::tempdir().unwrap();
        let open = || DesktopStore::open(dir.path().into()).unwrap();
        let mut db = open();
        assert!(db.update(Change::LockDelay(Some(2500))).is_err());
        assert!(db.update(Change::LockDelay(Some(0))).is_err());
        db.update(Change::LockDelay(Some(10_000))).unwrap();
        assert_eq!(open().snapshot().unwrap().lock_delay_ms, Some(10_000));
        db.update(Change::LockDelay(None)).unwrap();
        let s = open().snapshot().unwrap();
        assert_eq!(s.lock_delay_ms, None);
        assert_eq!(
            s.events
                .iter()
                .filter(|e| e.code == Code::LockDelayChanged)
                .count(),
            2
        );
    }
    #[test]
    fn roundtrip_export_and_delete() {
        let dir = tempfile::tempdir().unwrap();
        let open = || DesktopStore::open(dir.path().into()).unwrap();
        let mut db = open();
        db.update(Change::Consent(true)).unwrap();
        db.update(Change::Profile(Profile::Strict)).unwrap();
        let mut db = open();
        let s = db.snapshot().unwrap();
        assert!(s.consent);
        assert_eq!(s.profile, Profile::Strict);
        let events: Vec<Entry> =
            serde_json::from_reader(File::open(db.export().unwrap()).unwrap()).unwrap();
        assert_eq!(events.len(), 4);
        db.update(Change::Clear).unwrap();
        assert!(db.snapshot().unwrap().events.is_empty());
        assert_eq!(open().snapshot().unwrap().events.len(), 1);
    }
    #[test]
    fn remembers_protection_until_turned_off_or_consent_withdrawn() {
        let dir = tempfile::tempdir().unwrap();
        let open = || DesktopStore::open(dir.path().into()).unwrap();
        let mut db = open();
        let on = Some(Remembered { dry_run: false });
        assert!(db.update(Change::Remember(on)).is_err());
        db.update(Change::Consent(true)).unwrap();
        db.update(Change::Remember(on)).unwrap();
        let s = open().snapshot().unwrap();
        assert_eq!(s.protection, on);
        // Remembering records nothing by itself.
        assert!(s.events.iter().all(|e| e.code != Code::ProfileChanged));
        let mut db = open();
        db.update(Change::Consent(false)).unwrap();
        assert_eq!(open().snapshot().unwrap().protection, None);
        db.update(Change::Consent(true)).unwrap();
        db.update(Change::Remember(Some(Remembered { dry_run: true })))
            .unwrap();
        db.update(Change::Remember(None)).unwrap();
        assert_eq!(open().snapshot().unwrap().protection, None);
    }
    #[test]
    fn never_overwrite_unknown_versions() {
        let dir = tempfile::tempdir().unwrap();
        let s = Snapshot {
            version: 2,
            ..Default::default()
        };
        let file = write(dir.path(), FILE, &s).unwrap();
        let bytes = std::fs::read(&file).unwrap();
        assert!(DesktopStore::open(dir.path().into()).is_err());
        assert_eq!(bytes, std::fs::read(file).unwrap());
    }
}
