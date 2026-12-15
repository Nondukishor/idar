//! macOS template storage in the user's login keychain. The encoded set is the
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

fn options() -> PasswordOptions {
    let mut o = PasswordOptions::new_generic_password(SERVICE, ACCOUNT);
    o.set_access_synchronized(Some(false));
    o
}

#[derive(Clone, Copy, Default)]
pub struct MacVault {
    verifier: MacVerifier,
}
impl MacVault {
    pub fn new(verifier: MacVerifier) -> Self {
        Self { verifier }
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
        let data = Zeroizing::new(generic_password(options()).map_err(|e| {
            if e.code() == NOT_FOUND {
                Missing
            } else {
                Unavailable
            }
        })?);
        if data.is_empty() || data.len() > 16384 {
            return Err(Corrupt);
        }
        protected::decode(&data)
    }
    /// Looks up the item's attributes only. Reading no secret data means no
    /// keychain access prompt, so this is safe for frequent status checks.
    pub fn enrolled(&self) -> Result<bool, StoreError> {
        use security_framework::item::{ItemClass, ItemSearchOptions, Limit};
        match ItemSearchOptions::new()
            .class(ItemClass::generic_password())
            .service(SERVICE)
            .account(ACCOUNT)
            .load_attributes(true)
            .limit(Limit::Max(1))
            .search()
        {
            Ok(found) => Ok(!found.is_empty()),
            Err(e) if e.code() == NOT_FOUND => Ok(false),
            Err(_) => Err(Unavailable),
        }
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
        set_generic_password_options(&clear, options()).map_err(|_| Unavailable)
    }
    fn remove(&self) -> Result<(), StoreError> {
        match delete_generic_password_options(options()) {
            Err(e) if e.code() != NOT_FOUND => Err(Unavailable),
            _ => Ok(()),
        }
    }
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
