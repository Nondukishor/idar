use super::{
    Embedding,
    EngineError::{self, *},
    Face, FaceCrop, FaceRecognizer,
};
use fs_camera::{Frame, PixelFormat};
use ort::{session::Session, value::Tensor};
use std::path::Path;

pub const VERSION: &str = "sface-2021dec-int8";
const SIDE: usize = 112;
const TARGET: [[f64; 2]; 5] = [
    [38.2946, 51.6963],
    [73.5318, 51.5014],
    [56.0252, 71.7366],
    [41.5493, 92.3655],
    [70.7299, 92.2041],
];

/// Least squares similarity, solving source -> template then inverting for sampling.
fn inverse(points: [[f32; 2]; 5]) -> Result<[f64; 4], EngineError> {
    let src = points.map(|p| p.map(f64::from));
    let mean = |p: [[f64; 2]; 5]| {
        [
            p.iter().map(|v| v[0]).sum::<f64>() / 5.,
            p.iter().map(|v| v[1]).sum::<f64>() / 5.,
        ]
    };
    let [x, y] = mean(src);
    let [u, v] = mean(TARGET);
    let (mut a, mut b, mut norm) = (0., 0., 0.);
    for ([sx, sy], [tx, ty]) in src.into_iter().zip(TARGET) {
        let (dx, dy) = (sx - x, sy - y);
        a += dx * (tx - u) + dy * (ty - v);
        b += dx * (ty - v) - dy * (tx - u);
        norm += dx * dx + dy * dy;
    }
    let factor = norm / (a * a + b * b);
    if !factor.is_finite() || norm < 1. {
        return Err(MalformedInput);
    }
    a *= factor;
    b *= factor;
    Ok([a, b, x - a * u - b * v, y + b * u - a * v])
}

pub fn align(frame: &Frame, face: &Face) -> Result<FaceCrop, EngineError> {
    frame.validate().map_err(|_| MalformedInput)?;
    if !face.landmarks.iter().all(|&[x, y]| {
        (0.0..frame.width as f32).contains(&x) && (0.0..frame.height as f32).contains(&y)
    }) {
        return Err(MalformedInput);
    }
    let [a, b, tx, ty] = inverse(face.landmarks)?;
    let mut pixels = vec![0; SIDE * SIDE * 3];
    let channels = match frame.format {
        PixelFormat::Rgb8 => [0, 1, 2],
        PixelFormat::Bgr8 => [2, 1, 0],
    };
    // Sample the inverse transform with a constant zero border.
    for j in 0..SIDE {
        for i in 0..SIDE {
            let x = a * i as f64 + b * j as f64 + tx;
            let y = -b * i as f64 + a * j as f64 + ty;
            let (fx, fy) = (x - x.floor(), y - y.floor());
            let (x, y) = (x.floor() as i64, y.floor() as i64);
            let mut sum = [0.; 3];
            for (sy, wy) in [(y, 1. - fy), (y + 1, fy)] {
                for (sx, wx) in [(x, 1. - fx), (x + 1, fx)] {
                    if (0..frame.width as i64).contains(&sx)
                        && (0..frame.height as i64).contains(&sy)
                    {
                        let offset = (sy as usize * frame.width as usize + sx as usize) * 3;
                        for c in 0..3 {
                            sum[c] += frame.pixels[offset + channels[c]] as f64 * wx * wy
                        }
                    }
                }
            }
            for c in 0..3 {
                pixels[(j * SIDE + i) * 3 + c] = sum[c].round() as u8
            }
        }
    }
    Ok(FaceCrop(Frame {
        width: 112,
        height: 112,
        format: PixelFormat::Rgb8,
        pixels,
        captured_at: frame.captured_at,
        sequence: frame.sequence,
    }))
}

pub struct SFace(Session, &'static str);
impl SFace {
    pub fn load(runtime: &Path, model: &Path) -> Result<Self, EngineError> {
        super::model::load(runtime, model, "sface-int8", "2021dec", 9896933)
            .map(|session| Self(session, VERSION))
    }

    /// Offline comparator only, pinned to the same OpenCV Zoo revision as INT8.
    #[cfg(all(target_os = "macos", feature = "offline-evaluation"))]
    pub fn load_reference(runtime: &Path, model: &Path) -> Result<Self, EngineError> {
        use sha2::{Digest, Sha256};
        use std::io::Read;
        const SIZE: u64 = 38_696_353;
        let mut bytes = Vec::new();
        std::fs::File::open(model)
            .and_then(|f| f.take(SIZE + 1).read_to_end(&mut bytes))
            .map_err(|_| InvalidModel)?;
        if bytes.len() != SIZE as usize
            || format!("{:x}", Sha256::digest(&bytes))
                != "0ba9fbfa01b5270c96627c4ef784da859931e02f04419c829e83484087c34e79"
        {
            return Err(InvalidModel);
        }
        super::model::session(runtime, &bytes).map(|session| Self(session, "sface-2021dec-fp32"))
    }
}
impl FaceRecognizer for SFace {
    fn embed(&mut self, aligned: &FaceCrop) -> Result<Embedding, EngineError> {
        let f = &aligned.0;
        f.validate().map_err(|_| MalformedInput)?;
        if (f.width, f.height) != (112, 112) || !matches!(f.format, PixelFormat::Rgb8) {
            return Err(MalformedInput);
        }
        let mut data = Vec::with_capacity(3 * SIDE * SIDE);
        for c in 0..3 {
            data.extend(f.pixels.as_chunks::<3>().0.iter().map(|p| p[c] as f32))
        }
        let tensor = Tensor::from_array(([1, 3, SIDE, SIDE], data)).map_err(|_| MalformedInput)?;
        let outputs = self
            .0
            .run(ort::inputs!["data"=>tensor])
            .map_err(|_| Unavailable)?;
        let (shape, values) = outputs
            .get("fc1")
            .ok_or(InvalidOutput)?
            .try_extract_tensor::<f32>()
            .map_err(|_| InvalidOutput)?;
        if shape[..] != [1, 128] {
            return Err(InvalidOutput);
        }
        Embedding::new(self.1.into(), values.try_into().map_err(|_| InvalidOutput)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cosine_checks_version() {
        let mut a = [0.; 128];
        a[0] = 1.;
        let mut b = [0.; 128];
        b[1] = 1.;
        let x = Embedding::new(VERSION.into(), a).unwrap();
        assert_eq!(x.cosine(&x), Ok(1.));
        assert_eq!(
            x.cosine(&Embedding::new(VERSION.into(), b).unwrap()),
            Ok(0.)
        );
        assert!(
            x.cosine(&Embedding::new("other".into(), a).unwrap())
                .is_err()
        );
    }
    #[test]
    fn invalid_geometry() {
        assert!(inverse([[1., 1.]; 5]).is_err());
        assert!(inverse([[f32::NAN, 0.]; 5]).is_err());
    }
}
