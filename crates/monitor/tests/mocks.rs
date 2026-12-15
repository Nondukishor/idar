use fs_camera::*;
use fs_face_engine::*;
use fs_monitor::*;
use fs_platform::*;
use fs_security::*;
use fs_storage::*;
#[test]
fn synthetic_session() -> Result<(), EngineError> {
    let clock = MockClock::default();
    let mut camera = MockCamera(
        [Ok(Frame {
            captured_at: clock.now(),
            sequence: 1,
            width: 1,
            height: 1,
            format: PixelFormat::Rgb8,
            pixels: vec![0; 3],
        })]
        .into(),
    );
    let frame = camera.capture().unwrap();
    assert!(matches!(camera.capture(), Err(CameraError::Disconnected)));
    let mut model = MockEngine {
        faces: Ok(vec![]),
        embedding: Ok(Embedding::new("synthetic".into(), [1.; 128])?),
        liveness: Ok(Liveness::Unavailable),
    };
    assert!(model.detect(&frame)?.is_empty());
    let crop = FaceCrop(frame);
    assert!(
        model.assess(
            &crop.0,
            &Face {
                bounds_xywh: [0., 0., 1., 1.],
                confidence: 1.,
                landmarks: [[0.; 2]; 5]
            }
        )? == Liveness::Unavailable
    );
    let mut store = MockStore::default();
    assert!(matches!(store.load(), Err(StoreError::Missing)));
    store.save(&TemplateSet(vec![model.embed(&crop)?])).unwrap();
    assert_eq!(store.load().unwrap().0[0].version(), "synthetic");
    Ok(())
}
#[test]
fn lock_failure_is_observable() {
    assert_eq!(State::default(), State::Disabled);
    let mut locker = MockLocker {
        fail: true,
        ..Default::default()
    };
    assert_eq!(locker.request_lock(), Err(PlatformError::RequestFailed));
    assert_eq!(locker.requests, 1);
}
