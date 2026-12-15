//! Linux adapters for GNOME and KDE Plasma under systemd-logind. See
//! docs/linux.md for the scope and what is refused.
//!
//! - Lock: logind `Session.Lock()` on this process's graphical session. logind
//!   only asks the desktop's screen locker; success means the request was
//!   accepted, not that the screen locked.
//! - Confirmation and session events: the session's `LockedHint` and `Active`
//!   properties, and the manager's `PrepareForSleep` signal.
//! - Verification: polkit `CheckAuthorization` for an action whose default is
//!   `auth_self` (packaging/linux), so each protected change prompts afresh
//!   for the user's own password through the desktop's polkit agent.
use super::{
    Operation, PlatformError, ScreenLocker, SessionEvent,
    linux_support::{Seen, start_time, supported_desktop},
};
use std::{
    collections::HashMap,
    future::Future,
    os::unix::fs::MetadataExt,
    pin::Pin,
    sync::{Arc, Mutex},
    task::{Context, Poll, Waker},
};
use zbus::{
    blocking::{Connection, Proxy},
    zvariant::{OwnedObjectPath, OwnedValue, Value},
};

const LOGIND: &str = "org.freedesktop.login1";
const MANAGER_PATH: &str = "/org/freedesktop/login1";
const MANAGER: &str = "org.freedesktop.login1.Manager";
const SESSION: &str = "org.freedesktop.login1.Session";
const USER: &str = "org.freedesktop.login1.User";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
const POLKIT: &str = "org.freedesktop.PolicyKit1";
const POLKIT_PATH: &str = "/org/freedesktop/PolicyKit1/Authority";
const AUTHORITY: &str = "org.freedesktop.PolicyKit1.Authority";
/// Installed by the package from packaging/linux/dev.facesentinel.desktop.policy.
pub const VERIFY_ACTION: &str = "dev.facesentinel.desktop.verify";
/// polkit's CheckAuthorizationFlags::AllowUserInteraction.
const ALLOW_INTERACTION: u32 = 1;

use PlatformError::{RequestFailed, Unsupported};

/// True on a desktop whose locker reports `LockedHint` (GNOME or Plasma).
pub fn desktop_supported() -> bool {
    std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|d| supported_desktop(&d))
}

fn uid() -> Result<u32, PlatformError> {
    std::fs::metadata("/proc/self")
        .map(|m| m.uid())
        .map_err(|_| Unsupported)
}

fn system() -> Result<Connection, PlatformError> {
    Connection::system().map_err(|_| Unsupported)
}

fn proxy(
    conn: &Connection,
    destination: &'static str,
    path: &OwnedObjectPath,
    interface: &'static str,
) -> Result<Proxy<'static>, PlatformError> {
    Proxy::new(conn, destination, path.clone().into_inner(), interface).map_err(|_| Unsupported)
}

/// Reads one property with `Properties.Get`, bypassing any proxy cache.
fn property<T>(
    conn: &Connection,
    path: &OwnedObjectPath,
    interface: &str,
    name: &str,
) -> Result<T, PlatformError>
where
    T: TryFrom<OwnedValue>,
{
    let props = proxy(conn, LOGIND, path, PROPERTIES)?;
    let value: OwnedValue = props
        .call("Get", &(interface, name))
        .map_err(|_| RequestFailed)?;
    T::try_from(value).map_err(|_| RequestFailed)
}

fn path(text: &str) -> Result<OwnedObjectPath, PlatformError> {
    OwnedObjectPath::try_from(text).map_err(|_| Unsupported)
}

/// This process's graphical logind session. A process started outside a
/// session scope (for example by a user service) falls back to the user's
/// display session. Non-graphical sessions are refused.
fn graphical_session(conn: &Connection) -> Result<OwnedObjectPath, PlatformError> {
    let manager = proxy(conn, LOGIND, &path(MANAGER_PATH)?, MANAGER)?;
    let found = match manager
        .call::<_, _, OwnedObjectPath>("GetSessionByPID", &(std::process::id(),))
    {
        Ok(session) => session,
        Err(_) => {
            let user: OwnedObjectPath = manager
                .call("GetUser", &(uid()?,))
                .map_err(|_| Unsupported)?;
            let (_, display): (String, OwnedObjectPath) = property(conn, &user, USER, "Display")?;
            display
        }
    };
    if found.as_str() == "/" {
        return Err(Unsupported);
    }
    let kind: String = property(conn, &found, SESSION, "Type")?;
    if !matches!(kind.as_str(), "wayland" | "x11") {
        return Err(Unsupported);
    }
    Ok(found)
}

fn seen(conn: &Connection, session: &OwnedObjectPath) -> Result<Seen, PlatformError> {
    Ok(Seen {
        active: property(conn, session, SESSION, "Active")?,
        locked_hint: property(conn, session, SESSION, "LockedHint")?,
    })
}

/// Checks everything a lock needs before protection turns on: a supported
/// desktop, a reachable logind and a graphical session.
pub fn can_lock() -> Result<(), PlatformError> {
    if !desktop_supported() {
        return Err(Unsupported);
    }
    let conn = system()?;
    graphical_session(&conn).map(|_| ())
}

pub struct LogindLocker {
    conn: Connection,
    session: OwnedObjectPath,
}
impl LogindLocker {
    pub fn new() -> Result<Self, PlatformError> {
        if !desktop_supported() {
            return Err(Unsupported);
        }
        let conn = system()?;
        let session = graphical_session(&conn)?;
        Ok(Self { conn, session })
    }
}
impl ScreenLocker for LogindLocker {
    fn request_lock(&mut self) -> Result<(), PlatformError> {
        proxy(&self.conn, LOGIND, &self.session, SESSION)?
            .call::<_, _, ()>("Lock", &())
            .map_err(|_| RequestFailed)
    }
}

/// Delivers lock, unlock, user switching, sleep and wake for this session on
/// two background threads that live as long as the process. Lock and unlock
/// come only from logind's view of the session, never from our own request.
pub fn observe(
    callback: impl Fn(SessionEvent) + Send + Sync + 'static,
) -> Result<(), PlatformError> {
    let conn = system()?;
    let session = graphical_session(&conn)?;
    let callback = Arc::new(callback);

    // Subscribe before reading the starting state so no change is missed.
    let props = proxy(&conn, LOGIND, &session, PROPERTIES)?;
    let changes = props
        .receive_signal("PropertiesChanged")
        .map_err(|_| Unsupported)?;
    let manager = proxy(&conn, LOGIND, &path(MANAGER_PATH)?, MANAGER)?;
    let sleeps = manager
        .receive_signal("PrepareForSleep")
        .map_err(|_| Unsupported)?;
    let mut last = seen(&conn, &session)?;

    let on_change = callback.clone();
    let reader = conn.clone();
    std::thread::Builder::new()
        .name("logind-session".into())
        .spawn(move || {
            for message in changes {
                let Ok((interface, _, _)) =
                    message
                        .body()
                        .deserialize::<(String, HashMap<String, OwnedValue>, Vec<String>)>()
                else {
                    continue;
                };
                if interface != SESSION {
                    continue;
                }
                // Re-read both values rather than trusting a partial update.
                let Ok(next) = seen(&reader, &session) else {
                    continue;
                };
                if let Some(event) = last.change(next) {
                    on_change(event);
                }
                last = next;
            }
        })
        .map_err(|_| Unsupported)?;
    std::thread::Builder::new()
        .name("logind-sleep".into())
        .spawn(move || {
            for message in sleeps {
                match message.body().deserialize::<bool>() {
                    Ok(true) => callback(SessionEvent::Suspend),
                    Ok(false) => callback(SessionEvent::Resume),
                    Err(_) => {}
                }
            }
        })
        .map_err(|_| Unsupported)?;
    Ok(())
}

/// Shown by polkit agents that display details, under the action's message.
fn describe(operation: Operation) -> String {
    match operation {
        Operation::BeginEnrollment => "Start enrolling your face".into(),
        Operation::SaveEnrollment => "Save or replace your enrolled face".into(),
        Operation::DeleteEnrollment => "Delete your enrolled face".into(),
        Operation::DisableProtection => "Turn off protection".into(),
        Operation::UpdateProfile => "Change your absence profile".into(),
        Operation::ConfigureShield => "Change the privacy shield app list or timing".into(),
        Operation::Meeting(d) => format!(
            "Suppress bystander covers for {} minutes while owner checks continue",
            d.as_secs() / 60
        ),
        Operation::ClearActivity => "Clear the activity history".into(),
        Operation::ChangeRetention => "Change activity retention".into(),
        Operation::ChangeStartup => "Change whether FaceSentinel opens at login".into(),
        Operation::TestVerification => "Test verification for setup".into(),
        Operation::Pause(d) => match d.as_secs().div_ceil(60) {
            1 => "Pause protection for 1 minute".into(),
            m => format!("Pause protection for {m} minutes"),
        },
    }
}

fn check_authorization(operation: Operation) -> Result<(), PlatformError> {
    let stat = std::fs::read_to_string("/proc/self/stat").map_err(|_| Unsupported)?;
    let started = start_time(&stat).ok_or(Unsupported)?;
    let uid = i32::try_from(uid()?).map_err(|_| Unsupported)?;
    let subject: HashMap<&str, Value> = HashMap::from([
        ("pid", Value::from(std::process::id())),
        ("start-time", Value::from(started)),
        ("uid", Value::from(uid)),
    ]);
    let operation = describe(operation);
    let details: HashMap<&str, &str> = HashMap::from([("operation", operation.as_str())]);
    let conn = system()?;
    let authority = proxy(&conn, POLKIT, &path(POLKIT_PATH)?, AUTHORITY)?;
    // Returns (is_authorized, is_challenge, details). No cancellation id.
    let ((authorized, _, _),): ((bool, bool, HashMap<String, String>),) = authority
        .call(
            "CheckAuthorization",
            &(
                ("unix-process", subject),
                VERIFY_ACTION,
                details,
                ALLOW_INTERACTION,
                "",
            ),
        )
        .map_err(|_| Unsupported)?;
    if authorized {
        Ok(())
    } else {
        Err(RequestFailed)
    }
}

#[derive(Default)]
struct Slot {
    result: Option<Result<(), PlatformError>>,
    waker: Option<Waker>,
}
/// Resolves when the polkit call on its own thread returns.
struct Reply(Arc<Mutex<Slot>>);
impl Future for Reply {
    type Output = Result<(), PlatformError>;
    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let Ok(mut slot) = self.0.lock() else {
            return Poll::Ready(Err(RequestFailed));
        };
        match slot.result.take() {
            Some(result) => Poll::Ready(result),
            None => {
                slot.waker = Some(cx.waker().clone());
                Poll::Pending
            }
        }
    }
}

/// Owner verification through polkit. Every call asks polkit again; the
/// action's `auth_self` default keeps no earlier answer. A missing action,
/// polkit or agent is an error, never a pass.
#[derive(Clone, Copy, Default)]
pub struct LinuxVerifier;
impl LinuxVerifier {
    pub fn prompt(
        &self,
        operation: Operation,
    ) -> Result<
        impl Future<Output = Result<(), PlatformError>> + Send + 'static + use<>,
        PlatformError,
    > {
        let slot = Arc::new(Mutex::new(Slot::default()));
        let shared = slot.clone();
        std::thread::Builder::new()
            .name("polkit-verify".into())
            .spawn(move || {
                let result = check_authorization(operation);
                if let Ok(mut slot) = shared.lock() {
                    slot.result = Some(result);
                    if let Some(w) = slot.waker.take() {
                        w.wake()
                    }
                }
            })
            .map_err(|_| Unsupported)?;
        Ok(Reply(slot))
    }
    pub async fn verify(&self, operation: Operation) -> Result<(), PlatformError> {
        self.prompt(operation)?.await
    }
}
