use super::{
    StoreError::{self, *},
    TemplateSet,
    protected::{self, Backend},
};
use fs_platform::{Authorizer, Operation};
use fs_security::{Enrollment, Quality};
use std::{
    fs::{self, File},
    io::{Read, Write},
    os::windows::io::FromRawHandle,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};
use windows::{
    Win32::{
        Foundation::{GENERIC_WRITE, HLOCAL, LocalFree},
        Security::{
            Authorization::{
                ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
            },
            Cryptography::{
                CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
            },
            PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES,
        },
        Storage::FileSystem::{
            CREATE_NEW, CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_NONE,
            MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
        },
    },
    core::{HSTRING, PCWSTR, w},
};
use zeroize::{Zeroize, Zeroizing};

/// Templates encrypted with DPAPI for the current user in a file only that
/// user can open. `authorize` shows Windows Hello for each protected change;
/// the desktop app runs it on the window's UI thread.
#[derive(Clone)]
pub struct WindowsVault {
    path: PathBuf,
    authorize: Authorizer,
}
impl WindowsVault {
    /// Pass a trusted per-user app data directory from the desktop backend.
    pub fn new(directory: &Path, authorize: Authorizer) -> Result<Self, StoreError> {
        if !directory.is_absolute() {
            return Err(Unavailable);
        }
        fs::create_dir_all(directory).map_err(|_| Unavailable)?;
        Ok(Self {
            path: directory.join("templates.dpapi"),
            authorize,
        })
    }
    /// Requires fresh Windows verification before any frame is collected.
    pub async fn begin(self, quality: Quality) -> Result<WindowsEnrollment, StoreError> {
        let candidate = protected::begin(&self, quality).await?;
        Ok(WindowsEnrollment {
            vault: self,
            candidate,
        })
    }
    pub async fn delete(self) -> Result<(), StoreError> {
        protected::delete(&self).await
    }
    /// Checks only that the file exists. Reads and decrypts nothing.
    pub fn enrolled(&self) -> Result<bool, StoreError> {
        match fs::metadata(&self.path) {
            Ok(m) => Ok(m.is_file()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(_) => Err(Unavailable),
        }
    }
    pub fn load(&self) -> Result<(TemplateSet, u64), StoreError> {
        let mut data = Vec::new();
        File::open(&self.path)
            .map_err(|e| {
                if e.kind() == std::io::ErrorKind::NotFound {
                    Missing
                } else {
                    Unavailable
                }
            })?
            .take(16385)
            .read_to_end(&mut data)
            .map_err(|_| Unavailable)?;
        if data.is_empty() || data.len() > 16384 {
            return Err(Corrupt);
        }
        protected::decode(&crypt(&mut data, false)?)
    }
}
impl Backend for WindowsVault {
    async fn authenticate(&self, op: Operation) -> Result<(), StoreError> {
        (self.authorize)(op).await.map_err(|_| Unauthorized)
    }
    fn persist(&self, set: &TemplateSet) -> Result<(), StoreError> {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| Unavailable)?
            .as_secs();
        let mut clear = protected::encode(set, now)?;
        atomic_write(&self.path, &crypt(&mut clear, true)?)
    }
    fn remove(&self) -> Result<(), StoreError> {
        match fs::remove_file(&self.path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(Unavailable),
            _ => Ok(()),
        }
    }
}

fn crypt(input: &mut [u8], protect: bool) -> Result<Zeroizing<Vec<u8>>, StoreError> {
    let source = CRYPT_INTEGER_BLOB {
        cbData: input.len().try_into().map_err(|_| Corrupt)?,
        pbData: input.as_mut_ptr(),
    };
    let mut result = CRYPT_INTEGER_BLOB::default();
    // DPAPI allocates a LocalFree-owned blob. The input remains live throughout.
    unsafe {
        if protect {
            CryptProtectData(
                &source,
                PCWSTR::null(),
                None,
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut result,
            )
            .map_err(|_| Unavailable)?;
        } else {
            CryptUnprotectData(
                &source,
                None,
                None,
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut result,
            )
            .map_err(|_| Corrupt)?;
        }
        if result.pbData.is_null() {
            return Err(Corrupt);
        }
        let output = std::slice::from_raw_parts_mut(result.pbData, result.cbData as usize);
        let copy = Zeroizing::new(output.to_vec());
        output.zeroize();
        let _ = LocalFree(Some(HLOCAL(result.pbData.cast())));
        Ok(copy)
    }
}

fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), StoreError> {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| Unavailable)?
        .as_nanos();
    let tmp = path.with_extension(format!("{}.{stamp}.tmp", std::process::id()));
    let name = HSTRING::from(tmp.as_os_str());
    let destination = HSTRING::from(path.as_os_str());
    let mut descriptor = PSECURITY_DESCRIPTOR::default();
    // Protected DACL grants full access only to the file owner. CREATE_NEW prevents reuse.
    let mut file = unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            w!("D:P(A;;FA;;;OW)"),
            SDDL_REVISION_1,
            &mut descriptor,
            None,
        )
        .map_err(|_| Unavailable)?;
        let attrs = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: descriptor.0,
            ..Default::default()
        };
        let handle = CreateFileW(
            &name,
            GENERIC_WRITE.0,
            FILE_SHARE_NONE,
            Some(&attrs),
            CREATE_NEW,
            FILE_ATTRIBUTE_NORMAL,
            None,
        );
        let _ = LocalFree(Some(HLOCAL(descriptor.0)));
        File::from_raw_handle(handle.map_err(|_| Unavailable)?.0)
    };
    let result = file.write_all(bytes).and_then(|_| file.sync_all());
    drop(file);
    let moved = result.is_ok()
        && unsafe {
            MoveFileExW(
                &name,
                &destination,
                MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
            )
        }
        .is_ok();
    if !moved {
        let _ = fs::remove_file(tmp);
        return Err(Unavailable);
    }
    Ok(())
}

/// A candidate cannot be attached to a different vault or committed twice.
/// Dropping it cancels without writing.
pub struct WindowsEnrollment {
    vault: WindowsVault,
    candidate: Enrollment,
}
impl WindowsEnrollment {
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

#[test]
fn dpapi_roundtrip_and_atomic_replacement() {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("fs-vault-{}-{stamp}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let file = dir.join("test.dpapi");
    let samples = TemplateSet(
        (0..5)
            .map(|i| {
                let mut values = [0.; 128];
                values[i] = 1.;
                fs_face_engine::Embedding::new(fs_face_engine::sface::VERSION.into(), values)
                    .unwrap()
            })
            .collect(),
    );
    let mut clear = protected::encode(&samples, 42).unwrap();
    let mut encrypted = crypt(&mut clear, true).unwrap();
    assert_ne!(encrypted.as_slice(), clear.as_slice());
    atomic_write(&file, b"previous").unwrap();
    atomic_write(&file, &encrypted).unwrap();
    let decrypted = crypt(&mut fs::read(&file).unwrap(), false).unwrap();
    assert_eq!(decrypted.as_slice(), clear.as_slice());
    let (loaded, stamp) = protected::decode(&decrypted).unwrap();
    assert_eq!(stamp, 42);
    assert_eq!(loaded.0.len(), 5);
    encrypted[0] ^= 1;
    assert!(crypt(&mut encrypted, false).is_err());
    fs::remove_file(file).unwrap();
    fs::remove_dir(dir).unwrap();
}
