//! Mac enrollment storage with explicit migration to the data protection Keychain. The encoded set is the
//! item's secret data: the keychain encrypts it at rest and gates access by the
//! creating application's code identity. It is never synchronized to iCloud.
use super::{
    StoreError::{self, *},
    TemplateSet,
    protected::{self, Backend},
};
use fs_platform::{MacVerifier, Operation};
use fs_security::{Enrollment, Quality};
use security_framework::passwords::{
    PasswordOptions, delete_generic_password_options, generic_password,
    set_generic_password_options,
};
use std::time::{SystemTime, UNIX_EPOCH};
use zeroize::Zeroizing;

const SERVICE: &str = "dev.facesentinel.desktop";
const ACCOUNT: &str = "face-templates";
/// errSecItemNotFound
const NOT_FOUND: i32 = -25300;

fn service(protected: bool) -> &'static str {
    if protected {
        "dev.facesentinel.desktop.protected"
    } else {
        SERVICE
    }
}
fn options(account: &str, protected: bool) -> PasswordOptions {
    let mut o = PasswordOptions::new_generic_password(service(protected), account);
    if protected {
        o.use_protected_keychain();
    }
    o.set_access_synchronized(Some(false));
    o
}

fn write_item(account: &str, data: &[u8], protected: bool) -> Result<(), StoreError> {
    let mut query = options(account, protected);
    // Accessibility belongs on creation, not in the search for an existing item.
    // Updates preserve the device-only access control attached at creation.
    if protected && !exists(account, true)? {
        use security_framework::access_control::{ProtectionMode, SecAccessControl};
        let access = SecAccessControl::create_with_protection(
            Some(ProtectionMode::AccessibleWhenUnlockedThisDeviceOnly),
            0,
        )
        .map_err(|_| Unavailable)?;
        query.set_access_control(access);
    }
    set_generic_password_options(data, query).map_err(|_| Unavailable)
}

#[derive(Clone, Copy, Default)]
pub struct MacVault {
    verifier: MacVerifier,
    protected: bool,
}
impl MacVault {
    pub fn new(verifier: MacVerifier) -> Self {
        Self {
            verifier,
            protected: false,
        }
    }
    pub fn data_protection() -> Self {
        Self {
            verifier: MacVerifier,
            protected: true,
        }
    }
    pub async fn migrate_if_needed(&self) -> Result<(), StoreError> {
        if !self.protected || !exists(ACCOUNT, false)? {
            return Ok(());
        }
        self.authenticate(Operation::MigrateEnrollment).await?;
        migrate(&Keychain)
    }
    /// Requires a fresh Touch ID or password check before any frame is collected.
    pub async fn begin(self, quality: Quality) -> Result<MacEnrollment, StoreError> {
        let candidate = protected::begin(&self, quality).await?;
        Ok(MacEnrollment {
            vault: self,
            candidate,
        })
    }
    pub async fn delete(self) -> Result<(), StoreError> {
        protected::delete(&self).await
    }
    pub fn load(&self) -> Result<(TemplateSet, u64), StoreError> {
        let data = Keychain.read(self.protected)?;
        if data.is_empty() || data.len() > 16384 {
            return Err(Corrupt);
        }
        protected::decode(&data)
    }
    /// Looks up the item's attributes only. Reading no secret data means no
    /// keychain access prompt, so this is safe for frequent status checks.
    pub fn enrolled(&self) -> Result<bool, StoreError> {
        Ok(exists(ACCOUNT, self.protected)? || self.protected && exists(ACCOUNT, false)?)
    }
}
fn exists(account: &str, protected: bool) -> Result<bool, StoreError> {
    use security_framework::item::{ItemClass, ItemSearchOptions, Limit};
    let mut search = ItemSearchOptions::new();
    if protected {
        search.ignore_legacy_keychains();
    }
    match search
        .class(ItemClass::generic_password())
        .service(service(protected))
        .account(account)
        .load_attributes(true)
        .limit(Limit::Max(1))
        .search()
    {
        Ok(found) => Ok(!found.is_empty()),
        Err(e) if e.code() == NOT_FOUND => Ok(false),
        Err(_) => Err(Unavailable),
    }
}
impl Backend for MacVault {
    async fn authenticate(&self, op: Operation) -> Result<(), StoreError> {
        self.verifier.verify(op).await.map_err(|_| Unauthorized)
    }
    fn persist(&self, set: &TemplateSet) -> Result<(), StoreError> {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| Unavailable)?
            .as_secs();
        let clear = protected::encode(set, now)?;
        let items = Keychain;
        items.write(&clear, self.protected)?;
        if self.protected {
            if items.read(true)?.as_slice() != clear.as_slice() {
                return Err(Corrupt);
            }
            items.remove(false)?;
        }
        Ok(())
    }
    fn remove(&self) -> Result<(), StoreError> {
        if self.protected {
            Keychain.remove(false)?;
        }
        Keychain.remove(self.protected)
    }
}

trait Items {
    fn read(&self, protected: bool) -> Result<Zeroizing<Vec<u8>>, StoreError>;
    fn write(&self, bytes: &[u8], protected: bool) -> Result<(), StoreError>;
    fn remove(&self, protected: bool) -> Result<(), StoreError>;
}
struct Keychain;
impl Items for Keychain {
    fn read(&self, protected: bool) -> Result<Zeroizing<Vec<u8>>, StoreError> {
        generic_password(options(ACCOUNT, protected))
            .map(Zeroizing::new)
            .map_err(|e| {
                if e.code() == NOT_FOUND {
                    Missing
                } else {
                    Unavailable
                }
            })
    }
    fn write(&self, bytes: &[u8], protected: bool) -> Result<(), StoreError> {
        write_item(ACCOUNT, bytes, protected)
    }
    fn remove(&self, protected: bool) -> Result<(), StoreError> {
        match delete_generic_password_options(options(ACCOUNT, protected)) {
            Err(e) if e.code() != NOT_FOUND => Err(Unavailable),
            _ => Ok(()),
        }
    }
}

fn migrate(items: &impl Items) -> Result<(), StoreError> {
    let source = items.read(false)?;
    protected::decode(&source)?;
    match items.read(true) {
        Err(Missing) => items.write(&source, true)?,
        Err(e) => return Err(e),
        Ok(existing) if existing != source => return Err(InvalidEnrollment),
        Ok(_) => {} // A prior run may have stopped before cleanup.
    }
    if items.read(true)? != source {
        return Err(Corrupt);
    }
    items.remove(false)
}

/// Owns its candidate. Dropping it cancels without writing.
pub struct MacEnrollment {
    vault: MacVault,
    candidate: Enrollment,
}
impl MacEnrollment {
    pub fn collect(
        &mut self,
        frame: &fs_camera::Frame,
        now: impl Fn() -> std::time::Duration,
        detector: &mut fs_face_engine::yunet::YuNet,
        recognizer: &mut fs_face_engine::sface::SFace,
        liveness: Option<&mut dyn fs_face_engine::LivenessDetector>,
    ) -> Result<usize, fs_security::EnrollmentError> {
        self.candidate
            .collect(frame, now, detector, recognizer, liveness)
    }
    /// Requires a second fresh check before anything is written.
    pub async fn commit(self) -> Result<(), StoreError> {
        protected::commit(&self.vault, self.candidate).await
    }
}

// A separate Keychain item binds explicit consent to the exact list and timing.
// Editing desktop.json alone must never authorize hiding an application.
impl MacVault {
    pub fn approve_shield(&self, prefs: &crate::desktop::ShieldPrefs) -> Result<(), StoreError> {
        if !prefs.valid() {
            return Err(Corrupt);
        }
        if prefs.apps.is_empty() {
            return match delete_generic_password_options(options(
                "approved-shield-v1",
                self.protected,
            )) {
                Err(e) if e.code() != NOT_FOUND => Err(Unavailable),
                _ => Ok(()),
            };
        }
        let data = serde_json::to_vec(prefs).map_err(|_| Corrupt)?;
        write_item("approved-shield-v1", &data, self.protected)
    }
    pub fn shield_approved(&self, prefs: &crate::desktop::ShieldPrefs) -> bool {
        prefs.valid()
            && !prefs.apps.is_empty()
            && generic_password(options("approved-shield-v1", self.protected))
                .is_ok_and(|data| serde_json::to_vec(prefs).is_ok_and(|expected| expected == data))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    #[derive(Default)]
    struct Fake {
        old: RefCell<Vec<u8>>,
        new: RefCell<Option<Vec<u8>>>,
        deny: bool,
        damage: bool,
    }
    impl Items for Fake {
        fn read(&self, protected: bool) -> Result<Zeroizing<Vec<u8>>, StoreError> {
            if !protected {
                return Ok(Zeroizing::new(self.old.borrow().clone()));
            }
            self.new.borrow().clone().map(Zeroizing::new).ok_or(Missing)
        }
        fn write(&self, bytes: &[u8], protected: bool) -> Result<(), StoreError> {
            assert!(protected);
            if self.deny {
                return Err(Unavailable);
            }
            self.new
                .replace(Some(if self.damage { vec![0] } else { bytes.to_vec() }));
            Ok(())
        }
        fn remove(&self, protected: bool) -> Result<(), StoreError> {
            assert!(!protected);
            self.old.borrow_mut().clear();
            Ok(())
        }
    }
    fn fixture() -> Fake {
        let e = fs_face_engine::Embedding::new(fs_face_engine::sface::VERSION.into(), [1.; 128])
            .unwrap();
        let data = protected::encode(&TemplateSet(vec![e; 5]), 42).unwrap();
        Fake {
            old: RefCell::new(data.to_vec()),
            ..Fake::default()
        }
    }
    #[test]
    fn migration_preserves_bytes_and_recovers_after_interruption() {
        for interrupted in [false, true] {
            let items = fixture();
            let original = items.old.borrow().clone();
            if interrupted {
                items.new.replace(Some(original.clone()));
            }
            migrate(&items).unwrap();
            assert_eq!(*items.new.borrow(), Some(original));
            assert!(items.old.borrow().is_empty());
        }
    }
    #[test]
    fn migration_preserves_source_on_denial_conflict_and_bad_readback() {
        for (items, err) in [
            (
                Fake {
                    deny: true,
                    ..fixture()
                },
                Unavailable,
            ),
            (
                Fake {
                    damage: true,
                    ..fixture()
                },
                Corrupt,
            ),
            (
                Fake {
                    new: RefCell::new(Some(vec![1])),
                    ..fixture()
                },
                InvalidEnrollment,
            ),
            (
                Fake {
                    old: RefCell::new(vec![1]),
                    ..fixture()
                },
                Corrupt,
            ),
        ] {
            let before = items.old.borrow().clone();
            assert_eq!(migrate(&items), Err(err));
            assert_eq!(*items.old.borrow(), before);
        }
    }
}
