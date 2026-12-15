use super::EngineError::{self, *};
use ort::session::Session;
use sha2::{Digest, Sha256};
use std::{io::Read, path::Path};
pub(crate) fn verify(bytes: &[u8], id: &str, version: &str) -> Result<(), EngineError> {
    let manifest: serde_json::Value =
        serde_json::from_str(include_str!("../../../models/manifest.json"))
            .map_err(|_| InvalidModel)?;
    let model = manifest["models"]
        .as_array()
        .and_then(|models| models.iter().find(|m| m["id"] == id))
        .ok_or(InvalidModel)?;
    if model["version"] != version
        || model["bytes"] != bytes.len()
        || model["sha256"] != format!("{:x}", Sha256::digest(bytes))
    {
        return Err(InvalidModel);
    }
    Ok(())
}
pub(crate) fn load(
    runtime: &Path,
    model: &Path,
    id: &str,
    version: &str,
    max: u64,
) -> Result<Session, EngineError> {
    if !runtime.is_absolute() {
        return Err(MalformedInput);
    }
    let mut bytes = Vec::new();
    std::fs::File::open(model)
        .and_then(|f| f.take(max + 1).read_to_end(&mut bytes))
        .map_err(|_| InvalidModel)?;
    verify(&bytes, id, version)?;
    session(runtime, &bytes)
}

pub(crate) fn session(runtime: &Path, bytes: &[u8]) -> Result<Session, EngineError> {
    if !runtime.is_absolute() {
        return Err(MalformedInput);
    }
    static ENV: std::sync::Mutex<Option<(std::path::PathBuf, ort::environment::Environment)>> =
        std::sync::Mutex::new(None);
    let mut shared = ENV.lock().map_err(|_| Unavailable)?;
    if shared.is_none() {
        let env = ort::init_from(runtime)
            .map_err(|_| Unavailable)?
            .build()
            .map_err(|_| Unavailable)?;
        *shared = Some((runtime.to_owned(), env));
    }
    let (loaded, env) = shared.as_ref().ok_or(Unavailable)?;
    if loaded != runtime {
        return Err(Unavailable);
    }
    let session = Session::builder(env)
        .map_err(|_| Unavailable)?
        .with_intra_threads(2)
        .map_err(|_| Unavailable)?
        .commit_from_memory(bytes)
        .map_err(|_| InvalidModel)?;
    Ok(session)
}
