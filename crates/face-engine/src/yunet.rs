//! Fixed contract for OpenCV Zoo YuNet 2023mar.
use super::{
    EngineError::{self, *},
    Face, FaceDetector,
};
use fs_camera::{Frame, PixelFormat};
use ort::{session::Session, value::Tensor};
use sha2::{Digest, Sha256};
use std::{io::Read, path::Path};

const SIDE: usize = 640;
const AREA: usize = SIDE * SIDE;
pub struct YuNet {
    session: Session,
    threshold: f32,
}

pub fn verify(bytes: &[u8]) -> Result<(), EngineError> {
    let manifest: serde_json::Value =
        serde_json::from_str(include_str!("../../../models/manifest.json"))
            .map_err(|_| InvalidModel)?;
    let model = &manifest["models"][0];
    if model["id"] != "yunet"
        || model["version"] != "2023mar"
        || model["bytes"] != bytes.len()
        || model["sha256"] != format!("{:x}", Sha256::digest(bytes))
    {
        return Err(InvalidModel);
    }
    Ok(())
}
impl YuNet {
    /// The runtime is native executable code. Supply a trusted absolute path.
    pub fn load(runtime: &Path, model: &Path, threshold: f32) -> Result<Self, EngineError> {
        if !runtime.is_absolute() || !(0.0..=1.).contains(&threshold) {
            return Err(MalformedInput);
        }
        let mut bytes = Vec::new();
        std::fs::File::open(model)
            .and_then(|f| f.take(232590).read_to_end(&mut bytes))
            .map_err(|_| InvalidModel)?;
        verify(&bytes)?;
        let env = ort::init_from(runtime)
            .map_err(|_| Unavailable)?
            .build()
            .map_err(|_| Unavailable)?;
        let session = Session::builder(&env)
            .map_err(|_| Unavailable)?
            .with_intra_threads(2)
            .map_err(|_| Unavailable)?
            .commit_from_memory(&bytes)
            .map_err(|_| InvalidModel)?;
        Ok(Self { session, threshold })
    }
}

fn prepare(f: &Frame) -> Result<(Vec<f32>, [f32; 2]), EngineError> {
    f.validate().map_err(|_| MalformedInput)?;
    let (w, h) = (f.width as usize, f.height as usize);
    let scaled = |n: usize| ((n as u64 * SIDE as u64 / w.max(h) as u64) as usize).max(1);
    let (sw, sh) = (scaled(w), scaled(h));
    let mut data = vec![0.; 3 * AREA];
    let channels = match f.format {
        PixelFormat::Rgb8 => [2, 1, 0],
        PixelFormat::Bgr8 => [0, 1, 2],
    };
    for y in 0..sh {
        for x in 0..sw {
            let src = ((y * h / sh) * w + x * w / sw) * 3;
            for (plane, c) in channels.iter().enumerate() {
                data[plane * AREA + y * SIDE + x] = f.pixels[src + c] as f32;
            }
        }
    }
    Ok((data, [w as f32 / sw as f32, h as f32 / sh as f32]))
}

impl FaceDetector for YuNet {
    fn detect(&mut self, f: &Frame) -> Result<Vec<Face>, EngineError> {
        let (data, scale) = prepare(f)?;
        let input = Tensor::from_array(([1, 3, SIDE, SIDE], data)).map_err(|_| MalformedInput)?;
        let outputs = self
            .session
            .run(ort::inputs!["input"=>input])
            .map_err(|_| Unavailable)?;
        let mut faces = Vec::new();
        for stride in [8, 16, 32] {
            let n = (SIDE / stride).pow(2);
            let get = |name: &str, cols: usize| {
                let (shape, v) = outputs
                    .get(format!("{name}_{stride}"))
                    .ok_or(InvalidOutput)?
                    .try_extract_tensor::<f32>()
                    .map_err(|_| InvalidOutput)?;
                if shape[..] != [1, n as i64, cols as i64]
                    || v.len() != n * cols
                    || !v.iter().all(|x| x.is_finite())
                {
                    return Err(InvalidOutput);
                }
                Ok(v)
            };
            let cls = get("cls", 1)?;
            let obj = get("obj", 1)?;
            let bbox = get("bbox", 4)?;
            let kps = get("kps", 10)?;
            for i in 0..n {
                let confidence = (cls[i].clamp(0., 1.) * obj[i].clamp(0., 1.)).sqrt();
                if confidence < self.threshold {
                    continue;
                }
                let cell = [(i % (SIDE / stride)) as f32, (i / (SIDE / stride)) as f32];
                let face = decode(
                    cell,
                    stride as f32,
                    confidence,
                    &bbox[i * 4..][..4],
                    &kps[i * 10..][..10],
                )?;
                let [x, y, w, h] = face.bounds_xywh;
                if (x + w * 0.5) * scale[0] >= f.width as f32
                    || (y + h * 0.5) * scale[1] >= f.height as f32
                {
                    continue;
                }
                faces.push(face);
            }
        }
        suppress(&mut faces);
        for face in &mut faces {
            for (i, x) in face
                .bounds_xywh
                .iter_mut()
                .chain(face.landmarks.iter_mut().flatten())
                .enumerate()
            {
                *x *= scale[i % 2];
                if !x.is_finite() {
                    return Err(InvalidOutput);
                }
            }
        }
        Ok(faces)
    }
}

fn decode(
    cell: [f32; 2],
    s: f32,
    confidence: f32,
    b: &[f32],
    k: &[f32],
) -> Result<Face, EngineError> {
    if b.len() != 4 || k.len() != 10 {
        return Err(InvalidOutput);
    }
    let w = b[2].exp() * s;
    let h = b[3].exp() * s;
    let bounds_xywh = [
        (cell[0] + b[0]) * s - w / 2.,
        (cell[1] + b[1]) * s - h / 2.,
        w,
        h,
    ];
    let landmarks =
        std::array::from_fn(|i| [(cell[0] + k[i * 2]) * s, (cell[1] + k[i * 2 + 1]) * s]);
    if w <= 0.
        || h <= 0.
        || !bounds_xywh
            .iter()
            .chain(landmarks.iter().flatten())
            .all(|v| v.abs() < 1e6)
    {
        return Err(InvalidOutput);
    }
    Ok(Face {
        bounds_xywh,
        confidence,
        landmarks,
    })
}

// OpenCV FaceDetectorYN uses integer rectangles for suppression.
fn overlaps(a: &Face, b: &Face) -> bool {
    let [x, y, w, h] = a.bounds_xywh.map(f32::trunc);
    let [u, v, r, t] = b.bounds_xywh.map(f32::trunc);
    let intersection =
        ((x + w).min(u + r) - x.max(u)).max(0.) * ((y + h).min(v + t) - y.max(v)).max(0.);
    intersection > 0.3 * (w * h + r * t - intersection)
}
fn suppress(faces: &mut Vec<Face>) {
    faces.sort_by(|a, b| b.confidence.total_cmp(&a.confidence));
    faces.truncate(5000);
    let mut kept = 0;
    for i in 0..faces.len() {
        if !faces[..kept].iter().any(|f| overlaps(f, &faces[i])) {
            faces.swap(kept, i);
            kept += 1;
        }
    }
    faces.truncate(kept);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn malformed_and_corrupt() {
        assert!(verify(&vec![0; 232589]).is_err());
        assert!(decode([0.; 2], 8., 1., &[], &[]).is_err());
        assert!(decode([0.; 2], 8., 1., &[f32::MAX; 4], &[0.; 10]).is_err());
        assert!(decode([0.; 2], 8., 1., &[0.; 4], &[f32::NAN; 10]).is_err());
    }
    #[test]
    fn landmarks_and_nms() {
        let candidate = |x, score| decode([x, 4.], 8., score, &[0.; 4], &[0.5; 10]).unwrap();
        let mut faces = vec![candidate(2., 0.8), candidate(5., 0.85), candidate(2., 0.9)];
        suppress(&mut faces);
        assert_eq!(faces.len(), 2);
        assert_eq!(faces[0].confidence, 0.9);
        assert_eq!(faces[0].bounds_xywh, [12., 28., 8., 8.]);
        assert_eq!(faces[0].landmarks, [[20., 36.]; 5]);
    }
    #[test]
    fn rgb_to_planar_bgr_and_pad() {
        let mut f = Frame {
            width: 2,
            height: 1,
            pixels: vec![1, 2, 3, 4, 5, 6],
            format: PixelFormat::Rgb8,
            sequence: 0,
            captured_at: std::time::Duration::ZERO,
        };
        let (v, _) = prepare(&f).unwrap();
        assert_eq!(
            [v[0], v[AREA], v[2 * AREA], v[639], v[AREA / 2]],
            [3., 2., 1., 6., 0.]
        );
        f.pixels.pop();
        assert!(prepare(&f).is_err());
    }
}
