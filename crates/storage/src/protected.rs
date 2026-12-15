use super::{
    StoreError::{self, *},
    TemplateSet,
};
use fs_face_engine::{Embedding, sface::VERSION};
use fs_platform::Operation;
use fs_security::{Enrollment, MAX_SAMPLES, MIN_SAMPLES, Quality};
use zeroize::Zeroizing;

pub(super) trait Backend {
    async fn authenticate(&self, op: Operation) -> Result<(), StoreError>;
    fn persist(&self, templates: &TemplateSet) -> Result<(), StoreError>;
    fn remove(&self) -> Result<(), StoreError>;
}

pub(super) async fn begin(
    backend: &impl Backend,
    quality: Quality,
) -> Result<Enrollment, StoreError> {
    backend.authenticate(Operation::BeginEnrollment).await?;
    Enrollment::new(quality).map_err(|_| InvalidEnrollment)
}
pub(super) async fn commit(
    backend: &impl Backend,
    enrollment: Enrollment,
) -> Result<(), StoreError> {
    let templates = enrollment.finish().map_err(|_| InvalidEnrollment)?;
    backend.authenticate(Operation::SaveEnrollment).await?;
    backend.persist(&templates)
}
pub(super) async fn delete(backend: &impl Backend) -> Result<(), StoreError> {
    backend.authenticate(Operation::DeleteEnrollment).await?;
    backend.remove()
}

const MAGIC: &[u8] = b"FSEN\x01";
pub(super) fn encode(set: &TemplateSet, created: u64) -> Result<Zeroizing<Vec<u8>>, StoreError> {
    if !(MIN_SAMPLES..=MAX_SAMPLES).contains(&set.0.len()) || created == 0 {
        return Err(InvalidEnrollment);
    }
    let mut bytes = Zeroizing::new(Vec::with_capacity(8192));
    bytes.extend_from_slice(MAGIC);
    bytes.extend_from_slice(VERSION.as_bytes());
    bytes.extend_from_slice(&created.to_le_bytes());
    bytes.push(set.0.len() as u8);
    for embedding in &set.0 {
        if embedding.version() != VERSION {
            return Err(InvalidEnrollment);
        }
        for value in embedding.values() {
            bytes.extend_from_slice(&value.to_le_bytes())
        }
    }
    Ok(bytes)
}
pub(super) fn decode(data: &[u8]) -> Result<(TemplateSet, u64), StoreError> {
    let rest = data
        .strip_prefix(MAGIC)
        .and_then(|b| b.strip_prefix(VERSION.as_bytes()))
        .ok_or(Corrupt)?;
    let (stamp, body) = rest.split_first_chunk::<8>().ok_or(Corrupt)?;
    let created = u64::from_le_bytes(*stamp);
    let (&count, values) = body.split_first().ok_or(Corrupt)?;
    if created == 0
        || !(MIN_SAMPLES..=MAX_SAMPLES).contains(&(count as usize))
        || values.len() != count as usize * 512
    {
        return Err(Corrupt);
    }
    let mut set = TemplateSet(Vec::with_capacity(count as usize));
    for row in values.as_chunks::<512>().0 {
        let mut vector = Zeroizing::new([0.; 128]);
        for (dest, bytes) in vector.iter_mut().zip(row.as_chunks::<4>().0) {
            *dest = f32::from_le_bytes(*bytes);
        }
        if (vector.iter().map(|x| x * x).sum::<f32>() - 1.).abs() > 1e-4 {
            return Err(Corrupt);
        }
        set.0
            .push(Embedding::new(VERSION.into(), *vector).map_err(|_| Corrupt)?);
    }
    Ok((set, created))
}

#[cfg(test)]
mod tests {
    use super::*;
    use fs_camera::{Frame, PixelFormat};
    use fs_face_engine::{EngineError, Face, Liveness, MockEngine};
    use fs_security::EnrollmentError;
    use std::{
        cell::{Cell, RefCell},
        task::{Context, Poll, Waker},
        time::Duration,
    };
    #[derive(Default)]
    struct Fake {
        permit: Cell<bool>,
        calls: RefCell<Vec<Operation>>,
        writes: Cell<usize>,
    }
    impl Backend for Fake {
        async fn authenticate(&self, op: Operation) -> Result<(), StoreError> {
            self.calls.borrow_mut().push(op);
            if self.permit.replace(false) {
                Ok(())
            } else {
                Err(Unauthorized)
            }
        }
        fn persist(&self, _: &TemplateSet) -> Result<(), StoreError> {
            self.writes.set(self.writes.get() + 1);
            Ok(())
        }
        fn remove(&self) -> Result<(), StoreError> {
            self.writes.set(self.writes.get() + 1);
            Ok(())
        }
    }
    fn run<T>(f: impl Future<Output = T>) -> T {
        let mut f = std::pin::pin!(f);
        match f.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
            Poll::Ready(v) => v,
            Poll::Pending => panic!("mock must resolve immediately"),
        }
    }
    fn quality() -> Quality {
        Quality {
            min_confidence: 0.8,
            min_face_pixels: 50,
            min_pair_cosine: 0.8,
            min_sharpness: 1.,
            max_age: Duration::from_millis(100),
            require_liveness: true,
        }
    }
    fn engine() -> MockEngine {
        MockEngine {
            faces: Ok(vec![Face {
                bounds_xywh: [0., 0., 112., 112.],
                confidence: 0.95,
                landmarks: [[38., 52.], [74., 52.], [56., 72.], [42., 92.], [71., 92.]],
            }]),
            embedding: Err(EngineError::Unavailable),
            liveness: Ok(Liveness::Live),
        }
    }
    fn sample(e: &mut Enrollment, n: usize) -> Result<usize, EnrollmentError> {
        let mut r = engine();
        let mut values = [0.; 128];
        values[0] = 1.;
        values[n + 1] = 0.1;
        r.embedding = Embedding::new(VERSION.into(), values);
        let f = frame(n);
        e.collect(
            &f,
            || f.captured_at,
            &mut engine(),
            &mut r,
            Some(&mut engine()),
        )
    }
    fn frame(n: usize) -> Frame {
        Frame {
            width: 112,
            height: 112,
            pixels: (0..112 * 112 * 3)
                .map(|i| if i / 3 % 4 < 2 { 255 } else { 0 })
                .collect(),
            format: PixelFormat::Rgb8,
            sequence: n as u64,
            captured_at: Duration::from_millis(n as u64),
        }
    }
    #[test]
    fn fresh_authorization_for_each_change() {
        let backend = Fake::default();
        assert!(matches!(run(begin(&backend, quality())), Err(Unauthorized)));
        for success in [false, true] {
            backend.permit.set(true);
            let mut e = run(begin(&backend, quality())).unwrap();
            for i in 0..5 {
                assert_eq!(sample(&mut e, i), Ok(i + 1))
            }
            backend.permit.set(success);
            let result = run(commit(&backend, e));
            assert_eq!(result, if success { Ok(()) } else { Err(Unauthorized) });
            assert_eq!(backend.writes.get(), usize::from(success));
            assert_eq!(run(delete(&backend)), Err(Unauthorized));
            assert_eq!(backend.writes.get(), usize::from(success));
        }
        use Operation::*;
        assert_eq!(
            *backend.calls.borrow(),
            [
                BeginEnrollment,
                BeginEnrollment,
                SaveEnrollment,
                DeleteEnrollment,
                BeginEnrollment,
                SaveEnrollment,
                DeleteEnrollment
            ]
        );
    }
    #[test]
    fn quality_gates() {
        let mut e = Enrollment::new(quality()).unwrap();
        let mut f = frame(1);
        let mut d = engine();
        d.faces
            .as_mut()
            .unwrap()
            .push(engine().faces.unwrap().remove(0));
        let mut check = |f: &Frame, d: &mut MockEngine, now: Duration| {
            e.collect(f, || now, d, &mut engine(), None)
        };
        assert_eq!(
            check(&f, &mut d, f.captured_at),
            Err(EnrollmentError::FaceCount)
        );
        assert_eq!(
            check(&f, &mut engine(), Duration::from_secs(2)),
            Err(EnrollmentError::Stale)
        );
        assert_eq!(
            check(&f, &mut engine(), f.captured_at),
            Err(EnrollmentError::Liveness)
        );
        f.pixels.fill(0);
        assert_eq!(
            check(&f, &mut engine(), f.captured_at),
            Err(EnrollmentError::Quality)
        );
        assert!(matches!(e.finish(), Err(EnrollmentError::SampleCount)));
    }
    #[test]
    fn bounded_roundtrip_and_corruption() {
        let mut e = Enrollment::new(quality()).unwrap();
        for i in 0..MAX_SAMPLES {
            assert_eq!(sample(&mut e, i), Ok(i + 1))
        }
        assert_eq!(sample(&mut e, 11), Err(EnrollmentError::SampleCount));
        let set = e.finish().unwrap();
        let mut bytes = encode(&set, 42).unwrap();
        let (decoded, stamp) = decode(&bytes).unwrap();
        assert_eq!(stamp, 42);
        assert_eq!(decoded.0.len(), MAX_SAMPLES);
        assert!(decoded.0[0].cosine(&set.0[0]).unwrap() > 0.9999);
        assert!(decode(&bytes[1..]).is_err());
        assert!(decode(&bytes[..bytes.len() - 1]).is_err());
        let n = bytes.len();
        bytes[n - 4..].copy_from_slice(&f32::NAN.to_le_bytes());
        assert!(decode(&bytes).is_err());
    }

    #[test]
    fn rejects_replays_spoofs_and_mixed_identity() {
        let mut e = Enrollment::new(quality()).unwrap();
        assert_eq!(sample(&mut e, 0), Ok(1));
        assert_eq!(sample(&mut e, 0), Err(EnrollmentError::Stale));
        let f = frame(1);
        let mut r = engine();
        let mut spoof = engine();
        spoof.liveness = Ok(Liveness::Spoof);
        assert_eq!(
            e.collect(
                &f,
                || f.captured_at,
                &mut engine(),
                &mut r,
                Some(&mut spoof)
            ),
            Err(EnrollmentError::Liveness)
        );
        let mut values = [0.; 128];
        values[0] = 1.;
        values[1] = 0.1;
        r.embedding = Embedding::new(VERSION.into(), values);
        assert_eq!(
            e.collect(
                &f,
                || f.captured_at,
                &mut engine(),
                &mut r,
                Some(&mut engine())
            ),
            Err(EnrollmentError::Duplicate)
        );
        r.embedding = Embedding::new(VERSION.into(), [-1.; 128]);
        assert_eq!(
            e.collect(
                &f,
                || f.captured_at,
                &mut engine(),
                &mut r,
                Some(&mut engine())
            ),
            Err(EnrollmentError::Inconsistent)
        );
        assert_eq!(sample(&mut e, 1), Ok(2));
    }
}
