//! Linux template storage through the freedesktop Secret Service API
//! (gnome-keyring on GNOME, KWallet on Plasma). The encoded set is the item's
//! secret: the provider encrypts it at rest with the user's login keyring.
//!
//! The session uses the "plain" algorithm: the secret crosses the user's own
//! session bus unencrypted. Only same-user processes can see that bus, and
//! same-user malware is outside the protection boundary (plan §12). A locked
//! collection is unlocked through the provider's own prompt; if that is
//! dismissed, the operation fails and nothing falls back to a plain file.
use super::{
    StoreError::{self, *},
    TemplateSet,
    protected::{self, Backend},
};
use fs_platform::{LinuxVerifier, Operation};
use fs_security::{Enrollment, Quality};
use std::{
    collections::HashMap,
    time::{SystemTime, UNIX_EPOCH},
};
use zbus::{
    blocking::{Connection, Proxy},
    zvariant::{ObjectPath, OwnedObjectPath, OwnedValue, Value},
};
use zeroize::Zeroizing;

const BUS: &str = "org.freedesktop.secrets";
const SERVICE_PATH: &str = "/org/freedesktop/secrets";
const SERVICE: &str = "org.freedesktop.Secret.Service";
const COLLECTION: &str = "org.freedesktop.Secret.Collection";
const ITEM: &str = "org.freedesktop.Secret.Item";
const PROMPT: &str = "org.freedesktop.Secret.Prompt";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
const LABEL: &str = "FaceSentinel face templates";

fn attributes() -> HashMap<&'static str, &'static str> {
    HashMap::from([
        ("application", "dev.facesentinel.desktop"),
        ("kind", "face-templates"),
    ])
}

fn none(path: &OwnedObjectPath) -> bool {
    path.as_str() == "/"
}

struct Client {
    conn: Connection,
    service: Proxy<'static>,
    session: OwnedObjectPath,
}
impl Client {
    fn open() -> Result<Self, StoreError> {
        let conn = Connection::session().map_err(|_| Unavailable)?;
        let service = Proxy::new(&conn, BUS, SERVICE_PATH, SERVICE).map_err(|_| Unavailable)?;
        let (_, session): (OwnedValue, OwnedObjectPath) = service
            .call("OpenSession", &("plain", Value::from("")))
            .map_err(|_| Unavailable)?;
        Ok(Self {
            conn,
            service,
            session,
        })
    }
    fn object(
        &self,
        path: &OwnedObjectPath,
        interface: &'static str,
    ) -> Result<Proxy<'static>, StoreError> {
        Proxy::new(&self.conn, BUS, path.clone().into_inner(), interface).map_err(|_| Unavailable)
    }
    /// Our items as (unlocked, locked). Reads no secret, so never prompts.
    fn search(&self) -> Result<(Vec<OwnedObjectPath>, Vec<OwnedObjectPath>), StoreError> {
        self.service
            .call("SearchItems", &(attributes(),))
            .map_err(|_| Unavailable)
    }
    /// Runs a provider prompt to completion. Dismissing it is a refusal.
    fn prompt(&self, prompt: OwnedObjectPath) -> Result<(), StoreError> {
        if none(&prompt) {
            return Ok(());
        }
        let proxy = self.object(&prompt, PROMPT)?;
        // Subscribe before showing the prompt so the answer cannot be missed.
        let mut completed = proxy.receive_signal("Completed").map_err(|_| Unavailable)?;
        proxy
            .call::<_, _, ()>("Prompt", &("",))
            .map_err(|_| Unavailable)?;
        let message = completed.next().ok_or(Unavailable)?;
        let (dismissed, _): (bool, OwnedValue) =
            message.body().deserialize().map_err(|_| Unavailable)?;
        if dismissed { Err(Unauthorized) } else { Ok(()) }
    }
    fn unlock(&self, objects: &[OwnedObjectPath]) -> Result<(), StoreError> {
        let (_, prompt): (Vec<OwnedObjectPath>, OwnedObjectPath) = self
            .service
            .call("Unlock", &(objects,))
            .map_err(|_| Unavailable)?;
        self.prompt(prompt)
    }
    /// The user's default collection, unlocked. None configured is an error:
    /// creating one would need its own password prompt and is left to the
    /// desktop's keyring tools.
    fn collection(&self) -> Result<OwnedObjectPath, StoreError> {
        let collection: OwnedObjectPath = self
            .service
            .call("ReadAlias", &("default",))
            .map_err(|_| Unavailable)?;
        if none(&collection) {
            return Err(Unavailable);
        }
        let locked: OwnedValue = self
            .object(&collection, PROPERTIES)?
            .call("Get", &(COLLECTION, "Locked"))
            .map_err(|_| Unavailable)?;
        if bool::try_from(locked).map_err(|_| Unavailable)? {
            self.unlock(std::slice::from_ref(&collection))?;
        }
        Ok(collection)
    }
    fn read(&self) -> Result<Zeroizing<Vec<u8>>, StoreError> {
        let (unlocked, locked) = self.search()?;
        let items = if unlocked.is_empty() && !locked.is_empty() {
            self.unlock(&locked)?;
            locked
        } else {
            unlocked
        };
        let item = match items.as_slice() {
            [] => return Err(Missing),
            [one] => one,
            // Two template sets: refuse to guess which one is the owner's.
            _ => return Err(Corrupt),
        };
        let ((_, _, value, _),): ((OwnedObjectPath, Vec<u8>, Vec<u8>, String),) = self
            .object(item, ITEM)?
            .call("GetSecret", &(&self.session,))
            .map_err(|_| Unavailable)?;
        Ok(Zeroizing::new(value))
    }
    fn write(&self, data: &[u8]) -> Result<(), StoreError> {
        let collection = self.collection()?;
        let properties: HashMap<&str, Value> = HashMap::from([
            ("org.freedesktop.Secret.Item.Label", Value::from(LABEL)),
            (
                "org.freedesktop.Secret.Item.Attributes",
                Value::from(attributes()),
            ),
        ]);
        let session: &ObjectPath = &self.session;
        let secret = (session, &[] as &[u8], data, "application/octet-stream");
        let (item, prompt): (OwnedObjectPath, OwnedObjectPath) = self
            .object(&collection, COLLECTION)?
            .call("CreateItem", &(properties, secret, true))
            .map_err(|_| Unavailable)?;
        self.prompt(prompt)?;
        // `replace` only covers the default collection. Remove copies left in
        // others so a later read never sees two sets.
        let (unlocked, locked) = self.search()?;
        let stale: Vec<_> = unlocked
            .into_iter()
            .chain(locked)
            .filter(|i| !none(&item) && *i != item)
            .collect();
        self.delete(&stale)
    }
    fn delete(&self, items: &[OwnedObjectPath]) -> Result<(), StoreError> {
        for item in items {
            let prompt: OwnedObjectPath = self
                .object(item, ITEM)?
                .call("Delete", &())
                .map_err(|_| Unavailable)?;
            self.prompt(prompt)?;
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Default)]
pub struct LinuxVault {
    verifier: LinuxVerifier,
}
impl LinuxVault {
    pub fn new(verifier: LinuxVerifier) -> Self {
        Self { verifier }
    }
    /// Requires a fresh polkit check before any frame is collected.
    pub async fn begin(self, quality: Quality) -> Result<LinuxEnrollment, StoreError> {
        let candidate = protected::begin(&self, quality).await?;
        Ok(LinuxEnrollment {
            vault: self,
            candidate,
        })
    }
    pub async fn delete(self) -> Result<(), StoreError> {
        protected::delete(&self).await
    }
    pub fn load(&self) -> Result<(TemplateSet, u64), StoreError> {
        let data = Client::open()?.read()?;
        if data.is_empty() || data.len() > 16384 {
            return Err(Corrupt);
        }
        protected::decode(&data)
    }
    /// Searches by attributes only: reads no secret and shows no prompt.
    pub fn enrolled(&self) -> Result<bool, StoreError> {
        let (unlocked, locked) = Client::open()?.search()?;
        Ok(!(unlocked.is_empty() && locked.is_empty()))
    }
}
impl Backend for LinuxVault {
    async fn authenticate(&self, op: Operation) -> Result<(), StoreError> {
        self.verifier.verify(op).await.map_err(|_| Unauthorized)
    }
    fn persist(&self, set: &TemplateSet) -> Result<(), StoreError> {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| Unavailable)?
            .as_secs();
        let clear = protected::encode(set, now)?;
        Client::open()?.write(&clear)
    }
    fn remove(&self) -> Result<(), StoreError> {
        let client = Client::open()?;
        let (unlocked, locked) = client.search()?;
        let all: Vec<_> = unlocked.into_iter().chain(locked).collect();
        client.delete(&all)
    }
}

/// Owns its candidate. Dropping it cancels without writing.
pub struct LinuxEnrollment {
    vault: LinuxVault,
    candidate: Enrollment,
}
impl LinuxEnrollment {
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
