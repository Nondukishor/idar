//! Mac-only offline evaluation of consented, already aligned 112x112 RGB crops.
use fs_camera::{Frame, PixelFormat};
use fs_face_engine::{Embedding, FaceCrop, FaceRecognizer, sface::SFace};
use fs_security::{MAX_SAMPLES, MIN_SAMPLES};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
};

pub struct Engine {
    models: [SFace; 2],
    root: PathBuf,
    // One crop cannot be both a gallery sample and a probe, or cross subjects.
    roles: HashMap<[u8; 32], (String, bool)>,
}

fn valid_id(id: &str) -> bool {
    (1..=64).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

impl Engine {
    pub fn load(models: &str, reference: &str, crops: &str) -> Result<Self, String> {
        let root = PathBuf::from(crops);
        let dir = fs::symlink_metadata(&root).map_err(|_| "Missing crop directory")?;
        if !dir.is_dir() || dir.permissions().mode() & 0o077 != 0 {
            return Err("Use a private crop directory (mode 700)".into());
        }
        let models = Path::new(models);
        let runtime = models.join("libonnxruntime.dylib");
        let int8 = SFace::load(
            &runtime,
            &models.join("face_recognition_sface_2021dec_int8.onnx"),
        )
        .map_err(|_| "Cannot load INT8 or runtime")?;
        let fp32 = SFace::load_reference(&runtime, Path::new(reference))
            .map_err(|_| "Invalid FP32 model or runtime")?;
        Ok(Self {
            models: [int8, fp32],
            root,
            roles: HashMap::new(),
        })
    }

    fn embed(
        &mut self,
        id: &str,
        subject: &str,
        gallery: bool,
    ) -> Option<([u8; 32], [Embedding; 2])> {
        if !valid_id(id) {
            return None;
        }
        let path = self.root.join(format!("{id}.rgb"));
        let meta = fs::symlink_metadata(&path).ok()?;
        if !meta.is_file() || meta.len() != 112 * 112 * 3 {
            return None;
        }
        let pixels = fs::read(path).ok()?;
        let fingerprint: [u8; 32] = Sha256::digest(&pixels).into();
        let role = (subject.to_owned(), gallery);
        if self
            .roles
            .entry(fingerprint)
            .or_insert_with(|| role.clone())
            != &role
        {
            return None;
        }
        let crop = FaceCrop(Frame {
            pixels,
            width: 112,
            height: 112,
            format: PixelFormat::Rgb8,
            sequence: 1,
            captured_at: std::time::Duration::ZERO,
        });
        Some((
            fingerprint,
            [
                self.models[0].embed(&crop).ok()?,
                self.models[1].embed(&crop).ok()?,
            ],
        ))
    }

    pub fn scores(&mut self, fields: &[&str]) -> Option<[Option<f32>; 2]> {
        let ids: HashSet<_> = fields[6].split(',').collect();
        if !(MIN_SAMPLES..=MAX_SAMPLES).contains(&ids.len())
            || ids.len() != fields[6].split(',').count()
        {
            return None;
        }
        let probe = if fields[7] == "unavailable" {
            None
        } else {
            Some(self.embed(fields[7], fields[2], false)?.1)
        };
        let mut best = [None; 2];
        let mut unique = HashSet::new();
        for id in ids {
            let (hash, gallery) = self.embed(id, fields[1], true)?;
            if !unique.insert(hash) {
                return None;
            }
            if let Some(probe) = &probe {
                for k in 0..2 {
                    let score = probe[k].cosine(&gallery[k]).ok()?;
                    best[k] = Some(score.max(best[k].unwrap_or(-1.)));
                }
            }
        }
        Some(best)
    }
}

#[test]
fn crop_names_are_local_and_unambiguous() {
    assert!(valid_id("a023"));
    for id in ["", "../a", "a/b", "A", "a.rgb", "~"] {
        assert!(!valid_id(id));
    }
}
