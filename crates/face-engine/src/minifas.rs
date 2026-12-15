//! Passive RGB evidence for the pinned 2.7_80x80 MiniFASNetV2 checkpoint.
use crate::{
    EngineError::{self, *},
    Face, Liveness, LivenessDetector, model,
};
use fs_camera::{Frame, PixelFormat};
use ort::{session::Session, value::Tensor};
use std::path::Path;

const SIZE: usize = 80;
const AREA: usize = SIZE * SIZE;
const VERSION: &str = "2.7-80x80-opset17-v1";

/// No default decision boundaries. These must be calibrated for the exact deployment.
#[derive(Clone, Copy)]
pub struct Bands {
    spoof_max: f32,
    live_min: f32,
}
impl Bands {
    pub fn new(spoof_max: f32, live_min: f32) -> Result<Self, EngineError> {
        if !(0.0..=1.).contains(&spoof_max)
            || !(0.0..=1.).contains(&live_min)
            || spoof_max >= live_min
        {
            return Err(MalformedInput);
        }
        Ok(Self {
            spoof_max,
            live_min,
        })
    }
    pub fn classify(self, score: f32) -> Liveness {
        if !(0.0..=1.).contains(&score) {
            Liveness::Unavailable
        } else if score >= self.live_min {
            Liveness::Live
        } else if score <= self.spoof_max {
            Liveness::Spoof
        } else {
            Liveness::Unavailable
        }
    }
}

pub struct MiniFas {
    session: Session,
    bands: Bands,
}
impl MiniFas {
    pub fn load(runtime: &Path, artifact: &Path, bands: Bands) -> Result<Self, EngineError> {
        let session = model::load(runtime, artifact, "minifasnet-v2", VERSION, 1_843_865)?;
        Ok(Self { session, bands })
    }
    /// Raw probabilities for offline evaluation. Class 1 represents live.
    pub fn probabilities(&mut self, frame: &Frame, face: &Face) -> Result<[f32; 3], EngineError> {
        let pixels = prepare(frame, face)?;
        let input = Tensor::from_array(([1, 3, SIZE, SIZE], pixels)).map_err(|_| MalformedInput)?;
        let outputs = self
            .session
            .run(ort::inputs!["bgr"=>input])
            .map_err(|_| Unavailable)?;
        let (shape, values) = outputs
            .get("logits")
            .ok_or(InvalidOutput)?
            .try_extract_tensor::<f32>()
            .map_err(|_| InvalidOutput)?;
        if shape[..] != [1, 3] {
            return Err(InvalidOutput);
        }
        softmax(values.try_into().map_err(|_| InvalidOutput)?)
    }
}
impl LivenessDetector for MiniFas {
    fn assess(&mut self, frame: &Frame, face: &Face) -> Result<Liveness, EngineError> {
        let live = self.probabilities(frame, face)?[1];
        Ok(self.bands.classify(live))
    }
}

fn softmax(values: [f32; 3]) -> Result<[f32; 3], EngineError> {
    if !values.iter().all(|x| x.is_finite()) {
        return Err(InvalidOutput);
    }
    let largest = values.into_iter().fold(f32::NEG_INFINITY, f32::max);
    let weights = values.map(|x| (x - largest).exp());
    let sum = weights.iter().sum::<f32>();
    Ok(weights.map(|x| x / sum))
}

// The upstream crop shifts the expanded rectangle inside the image before
// truncating inclusive coordinates. Never substitute an aligned SFace crop.
fn bounds(frame: &Frame, face: &Face) -> Result<[usize; 4], EngineError> {
    let [x, y, w, h] = face.bounds_xywh.map(f64::from);
    let (width, height) = (f64::from(frame.width), f64::from(frame.height));
    if width < 2.
        || height < 2.
        || ![x, y, w, h].iter().all(|x| x.is_finite())
        || x < 0.
        || y < 0.
        || w < 1.
        || h < 1.
        || x + w > width
        || y + h > height
    {
        return Err(MalformedInput);
    }
    let scale = 2.7_f64.min((height - 1.) / h).min((width - 1.) / w);
    let axis = |pos: f64, size: f64, limit: f64| {
        let length = size * scale;
        let start = (pos + size / 2. - length / 2.)
            .max(0.)
            .min((limit - 1. - length).max(0.));
        (start as usize, (start + length).min(limit - 1.) as usize)
    };
    let (left, right) = axis(x, w, width);
    let (top, bottom) = axis(y, h, height);
    Ok([left, top, right, bottom])
}

// OpenCV INTER_LINEAR uses 11-bit coefficients and separate rounding for
// horizontal and vertical passes on u8 inputs.
fn taps(first: usize, last: usize) -> [(usize, usize, u32); SIZE] {
    let ratio = (last - first + 1) as f64 / SIZE as f64;
    std::array::from_fn(|i| {
        let f = ((i as f64 + 0.5) * ratio - 0.5) as f32;
        let left = f.floor();
        let clamp = |x: f32| first + (x as usize).min(last - first);
        (
            clamp(left),
            clamp(left + 1.),
            ((f - left) * 2048.).round_ties_even() as u32,
        )
    })
}
fn prepare(frame: &Frame, face: &Face) -> Result<Vec<f32>, EngineError> {
    frame.validate().map_err(|_| MalformedInput)?;
    let [left, top, right, bottom] = bounds(frame, face)?;
    let xs = taps(left, right);
    let ys = taps(top, bottom);
    let channels = match frame.format {
        PixelFormat::Rgb8 => [2, 1, 0],
        PixelFormat::Bgr8 => [0, 1, 2],
    };
    let mut data = vec![0.; AREA * 3];
    for (plane, channel) in channels.into_iter().enumerate() {
        for (j, &(y0, y1, fy)) in ys.iter().enumerate() {
            for (i, &(x0, x1, fx)) in xs.iter().enumerate() {
                let row = |y: usize| {
                    let at = |x: usize| {
                        frame.pixels[(y * frame.width as usize + x) * 3 + channel] as u32
                    };
                    (at(x0) * (2048 - fx) + at(x1) * fx) >> 4
                };
                let value = (((row(y0) * (2048 - fy)) >> 16) + ((row(y1) * fy) >> 16) + 2) >> 2;
                data[plane * AREA + j * SIZE + i] = value as f32;
            }
        }
    }
    Ok(data)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> (Frame, Face) {
        (
            Frame {
                sequence: 1,
                captured_at: std::time::Duration::ZERO,
                width: 100,
                height: 90,
                format: PixelFormat::Rgb8,
                pixels: [11, 33, 55].repeat(9000),
            },
            Face {
                bounds_xywh: [0., 0., 20., 20.],
                confidence: 1.,
                landmarks: [[0.; 2]; 5],
            },
        )
    }
    #[test]
    fn channel_order_and_inclusive_bounds() {
        let (f, mut face) = fixture();
        assert_eq!(bounds(&f, &face).unwrap(), [0, 0, 54, 54]);
        let data = prepare(&f, &face).unwrap();
        for (plane, v) in data.as_chunks::<AREA>().0.iter().zip([55., 33., 11.]) {
            assert!(plane.iter().all(|&x| x == v))
        }
        face.bounds_xywh = [80., 70., 20., 20.];
        assert_eq!(bounds(&f, &face).unwrap(), [45, 35, 99, 89]);
    }
    #[test]
    fn malformed_input_is_rejected() {
        let (mut f, mut face) = fixture();
        for b in [
            [0., 0., 0., 2.],
            [-1., 0., 3., 3.],
            [0., 0., 101., 90.],
            [f32::NAN; 4],
        ] {
            face.bounds_xywh = b;
            assert_eq!(prepare(&f, &face), Err(MalformedInput))
        }
        f.pixels.pop();
        assert!(prepare(&f, &fixture().1).is_err());
        assert_eq!(softmax([0., f32::INFINITY, 1.]), Err(InvalidOutput));
        assert_eq!(softmax([1., f32::NAN, 1.]), Err(InvalidOutput));
    }
    #[test]
    fn ambiguous_evidence_never_verifies() {
        assert!(Bands::new(0.5, 0.5).is_err());
        assert!(Bands::new(f32::NAN, 1.).is_err());
        let bands = Bands::new(0.2, 0.8).unwrap();
        for score in [0.5, f32::NAN, 1.1, -0.1] {
            assert_eq!(bands.classify(score), Liveness::Unavailable)
        }
        assert_eq!(
            bands.classify(softmax([500., 1000., 900.]).unwrap()[1]),
            Liveness::Live
        );
        assert_eq!(
            bands.classify(softmax([0., -1000., 1.]).unwrap()[1]),
            Liveness::Spoof
        );
    }

    #[test]
    #[ignore = "Requires pinned conversion, synthetic reference files and local ORT"]
    fn pytorch_parity() {
        use std::{env, path::PathBuf};
        let dir = PathBuf::from(env::var_os("FS_MINIFAS").unwrap());
        let runtime = PathBuf::from(env::var_os("FS_RUNTIME").unwrap());
        let mut model = MiniFas::load(
            &runtime,
            &dir.join("minifas.onnx"),
            Bands::new(0.2, 0.8).unwrap(),
        )
        .unwrap();
        let mut frame = Frame {
            width: 217,
            height: 173,
            format: PixelFormat::Bgr8,
            pixels: std::fs::read(dir.join("synthetic.bgr")).unwrap(),
            ..fixture().0
        };
        let refs: Vec<serde_json::Value> =
            serde_json::from_slice(&std::fs::read(dir.join("reference.json")).unwrap()).unwrap();
        assert_eq!(refs.len(), 4);
        for (i, case) in refs.into_iter().enumerate() {
            let face = Face {
                bounds_xywh: serde_json::from_value(case["bounds"].clone()).unwrap(),
                ..fixture().1
            };
            let expected = std::fs::read(dir.join(format!("crop-{i}.bgr"))).unwrap();
            let input = prepare(&frame, &face).unwrap();
            assert_eq!(expected.len(), 3 * AREA);
            for (k, pixel) in expected.iter().enumerate() {
                assert_eq!(
                    *pixel as f32,
                    input[k % 3 * AREA + k / 3],
                    "case {i}, byte {k}"
                );
            }
            let reference: [f32; 3] =
                serde_json::from_value(case["probabilities"].clone()).unwrap();
            let actual = model.probabilities(&frame, &face).unwrap();
            let error = actual
                .into_iter()
                .zip(reference)
                .map(|(x, y)| (x - y).abs())
                .fold(0., f32::max);
            println!("case {i} max probability error {error}");
            assert!(error < 0.0001);
            for _ in 0..2 {
                for p in frame.pixels.as_chunks_mut::<3>().0 {
                    p.swap(0, 2)
                }
                frame.format = match frame.format {
                    PixelFormat::Bgr8 => PixelFormat::Rgb8,
                    PixelFormat::Rgb8 => PixelFormat::Bgr8,
                };
                assert_eq!(input, prepare(&frame, &face).unwrap());
            }
        }
    }
}
