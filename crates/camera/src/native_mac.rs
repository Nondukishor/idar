//! macOS AVFoundation capture. Only call after explicit camera consent.
//!
//! The video output is asked for 640×480 BGRA, a format every Mac camera
//! pipeline can produce. Rows are copied by their real stride, so padded
//! pixel buffers are handled. Only the latest frame is kept.
use super::*;
use block2::RcBlock;
use dispatch2::DispatchQueue;
use objc2::{
    AnyThread, DefinedClass, define_class, msg_send,
    rc::Retained,
    runtime::{AnyObject, Bool, NSObject, NSObjectProtocol, ProtocolObject},
};
use objc2_av_foundation::{
    AVAuthorizationStatus, AVCaptureConnection, AVCaptureDevice, AVCaptureDeviceInput,
    AVCaptureOutput, AVCaptureSession, AVCaptureSessionPreset640x480, AVCaptureVideoDataOutput,
    AVCaptureVideoDataOutputSampleBufferDelegate, AVMediaTypeVideo,
};
use objc2_core_media::{CMSampleBuffer, CMTime};
use objc2_core_video::{
    CVPixelBufferGetBaseAddress, CVPixelBufferGetBytesPerRow, CVPixelBufferGetHeight,
    CVPixelBufferGetPixelFormatType, CVPixelBufferGetWidth, CVPixelBufferLockBaseAddress,
    CVPixelBufferLockFlags, CVPixelBufferUnlockBaseAddress, kCVPixelBufferHeightKey,
    kCVPixelBufferPixelFormatTypeKey, kCVPixelBufferWidthKey, kCVPixelFormatType_32BGRA,
};
use objc2_foundation::{NSDictionary, NSNumber, NSString};
use std::{
    sync::{Arc, Condvar, Mutex},
    time::{Duration, Instant},
};

const WIDTH: u32 = 640;
const HEIGHT: u32 = 480;
/// Presence checks run at most 10 times a second, so 15 frames are plenty.
/// Many Mac cameras default to 30; capping halves capture and conversion work.
const FPS: f64 = 15.;

/// Cap the camera at `FPS` when its active format supports that rate. An
/// unsupported value would raise an Objective-C exception, so the format's
/// ranges are checked first, and nothing changes if the device is busy.
///
/// # Safety
/// `device` must be the input device of a running capture session.
unsafe fn cap_frame_rate(device: &AVCaptureDevice) -> bool {
    // SAFETY: plain property reads on a valid device and its format.
    let supported = unsafe { device.activeFormat().videoSupportedFrameRateRanges() }
        .iter()
        .any(|r| unsafe { r.minFrameRate() <= FPS && FPS <= r.maxFrameRate() });
    // SAFETY: the setter runs only while this process holds the device lock,
    // with a duration inside a supported range.
    unsafe {
        if !supported || device.lockForConfiguration().is_err() {
            return false;
        }
        device.setActiveVideoMinFrameDuration(CMTime::new(1, FPS as i32));
        device.unlockForConfiguration();
    }
    true
}
/// A healthy camera delivers many frames per second. Longer silence is a failure.
const FRAME_TIMEOUT: Duration = Duration::from_secs(3);

fn video() -> Result<&'static NSString, CameraError> {
    // SAFETY: reading an immutable framework constant.
    unsafe { AVMediaTypeVideo }.ok_or(CameraError::Unavailable)
}

/// Ask the system for camera access. The first call shows the privacy
/// prompt; later calls return the saved answer immediately.
pub fn request_access(timeout: Duration) -> Result<(), CameraError> {
    let media = video()?;
    // SAFETY: valid media type constant.
    match unsafe { AVCaptureDevice::authorizationStatusForMediaType(media) } {
        AVAuthorizationStatus::Authorized => return Ok(()),
        AVAuthorizationStatus::NotDetermined => {}
        _ => return Err(CameraError::PermissionDenied),
    }
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    let block = RcBlock::new(move |granted: Bool| {
        let _ = tx.try_send(granted.as_bool());
    });
    // SAFETY: the completion block only sends on a channel, which is thread-safe.
    unsafe { AVCaptureDevice::requestAccessForMediaType_completionHandler(media, &block) };
    match rx.recv_timeout(timeout) {
        Ok(true) => Ok(()),
        Ok(false) => Err(CameraError::PermissionDenied),
        Err(_) => Err(CameraError::Timeout),
    }
}

/// AVFoundation unique ID, independent of device ordering.
/// Identifies a camera between `devices` and `Device::open`.
pub type DeviceId = String;

pub fn devices() -> Result<Vec<(String, String)>, CameraError> {
    use objc2_av_foundation::{
        AVCaptureDeviceDiscoverySession, AVCaptureDevicePosition,
        AVCaptureDeviceTypeBuiltInWideAngleCamera,
    };
    use objc2_foundation::NSArray;
    // ExternalUnknown is the backwards-compatible name for external devices
    // on Macs predating the macOS 14 External constant.
    #[allow(deprecated)]
    unsafe {
        let types = NSArray::from_slice(&[
            AVCaptureDeviceTypeBuiltInWideAngleCamera,
            objc2_av_foundation::AVCaptureDeviceTypeExternalUnknown,
        ]);
        let session =
            AVCaptureDeviceDiscoverySession::discoverySessionWithDeviceTypes_mediaType_position(
                &types,
                Some(video()?),
                AVCaptureDevicePosition::Unspecified,
            );
        Ok(session
            .devices()
            .iter()
            .map(|d| (d.uniqueID().to_string(), d.localizedName().to_string()))
            .collect())
    }
}

struct Latest {
    frame: Option<(Vec<u8>, u32, u32, Duration)>,
    produced: u64,
    failed: bool,
}
struct Shared {
    latest: Mutex<Latest>,
    ready: Condvar,
    origin: Instant,
}
impl Shared {
    fn store(&self, buffer: &CMSampleBuffer) {
        let captured = self.origin.elapsed();
        let frame = copy_rgb(buffer);
        let Ok(mut latest) = self.latest.lock() else {
            return;
        };
        match frame {
            Some((pixels, w, h)) => latest.frame = Some((pixels, w, h, captured)),
            None => latest.failed = true,
        }
        latest.produced += 1;
        self.ready.notify_all();
    }
}

/// BGRA with padded rows to tightly packed RGB.
fn copy_rgb(buffer: &CMSampleBuffer) -> Option<(Vec<u8>, u32, u32)> {
    // SAFETY: the sample buffer is valid for the duration of the callback.
    let image = unsafe { buffer.image_buffer() }?;
    if CVPixelBufferGetPixelFormatType(&image) != kCVPixelFormatType_32BGRA {
        return None;
    }
    // SAFETY: lock and unlock are paired; the base address is read only while locked.
    unsafe {
        if CVPixelBufferLockBaseAddress(&image, CVPixelBufferLockFlags::ReadOnly) != 0 {
            return None;
        }
    }
    let (w, h) = (
        CVPixelBufferGetWidth(&image),
        CVPixelBufferGetHeight(&image),
    );
    let stride = CVPixelBufferGetBytesPerRow(&image);
    let base = CVPixelBufferGetBaseAddress(&image) as *const u8;
    let out = (!base.is_null()).then(|| {
        // SAFETY: the locked buffer spans `stride * h` bytes from `base`.
        pack_bgra(
            unsafe { std::slice::from_raw_parts(base, stride * h) },
            w,
            h,
            stride,
        )
    });
    unsafe { CVPixelBufferUnlockBaseAddress(&image, CVPixelBufferLockFlags::ReadOnly) };
    Some((out??, u32::try_from(w).ok()?, u32::try_from(h).ok()?))
}

/// Tightly packed RGB from BGRA rows that may carry padding.
fn pack_bgra(src: &[u8], w: usize, h: usize, stride: usize) -> Option<Vec<u8>> {
    if w == 0 || h == 0 || stride < w * 4 || src.len() < stride * h {
        return None;
    }
    let mut rgb = Vec::with_capacity(w * h * 3);
    for row in src.chunks_exact(stride).take(h) {
        for px in row[..w * 4].as_chunks::<4>().0 {
            rgb.extend_from_slice(&[px[2], px[1], px[0]]);
        }
    }
    Some(rgb)
}

#[cfg(test)]
mod tests {
    #[test]
    fn padded_bgra_rows_become_packed_rgb() {
        // 2x2 image, 12-byte stride: 8 bytes of pixels then 4 bytes of padding.
        let src = [
            1, 2, 3, 255, 4, 5, 6, 255, 9, 9, 9, 9, //
            7, 8, 9, 255, 10, 11, 12, 255, 9, 9, 9, 9,
        ];
        assert_eq!(
            super::pack_bgra(&src, 2, 2, 12).unwrap(),
            [3, 2, 1, 6, 5, 4, 9, 8, 7, 12, 11, 10]
        );
        assert!(super::pack_bgra(&src, 2, 2, 4).is_none());
        assert!(super::pack_bgra(&src[..20], 2, 2, 12).is_none());
        assert!(super::pack_bgra(&src, 0, 2, 12).is_none());
    }
}

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "FSCaptureDelegate"]
    #[ivars = Arc<Shared>]
    struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}

    unsafe impl AVCaptureVideoDataOutputSampleBufferDelegate for Delegate {
        #[unsafe(method(captureOutput:didOutputSampleBuffer:fromConnection:))]
        fn did_output(
            &self,
            _output: &AVCaptureOutput,
            buffer: &CMSampleBuffer,
            _connection: &AVCaptureConnection,
        ) {
            self.ivars().store(buffer);
        }
    }
);
impl Delegate {
    fn new(shared: Arc<Shared>) -> Retained<Self> {
        let this = Self::alloc().set_ivars(shared);
        // SAFETY: NSObject's designated initializer.
        unsafe { msg_send![super(this), init] }
    }
}

// Readers can be dropped while a native capture call is still completing.
// Count sessions until stopRunning returns, including enrollment and overlap.
use std::sync::atomic::{AtomicUsize, Ordering};
static SESSIONS: AtomicUsize = AtomicUsize::new(0);

pub fn camera_active() -> bool {
    SESSIONS.load(Ordering::Acquire) != 0
}

struct SessionLease(&'static AtomicUsize);
impl SessionLease {
    fn acquire(count: &'static AtomicUsize) -> Self {
        count.fetch_add(1, Ordering::AcqRel);
        Self(count)
    }
}
impl Drop for SessionLease {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

#[test]
fn session_activity_survives_overlapping_restarts() {
    static COUNT: AtomicUsize = AtomicUsize::new(0);
    let old = SessionLease::acquire(&COUNT);
    let new = SessionLease::acquire(&COUNT);
    drop(old);
    assert_eq!(COUNT.load(Ordering::Acquire), 1);
    drop(new);
    assert_eq!(COUNT.load(Ordering::Acquire), 0);
}

pub struct Device {
    _lease: SessionLease,
    session: Retained<AVCaptureSession>,
    output: Retained<AVCaptureVideoDataOutput>,
    _delegate: Retained<Delegate>,
    _queue: dispatch2::DispatchRetained<DispatchQueue>,
    shared: Arc<Shared>,
    seen: u64,
    sequence: u64,
}

impl Device {
    pub fn open(id: String, origin: Instant) -> Result<Self, CameraError> {
        // SAFETY: standard AVFoundation session setup with valid objects; the
        // delegate and queue are kept alive by this struct until it is dropped.
        unsafe {
            let device = AVCaptureDevice::deviceWithUniqueID(&NSString::from_str(&id))
                .ok_or(CameraError::Disconnected)?;
            let input = AVCaptureDeviceInput::deviceInputWithDevice_error(&device)
                .map_err(|_| CameraError::Unavailable)?;
            let session = AVCaptureSession::new();
            session.beginConfiguration();
            if session.canSetSessionPreset(AVCaptureSessionPreset640x480) {
                session.setSessionPreset(AVCaptureSessionPreset640x480);
            }
            if !session.canAddInput(&input) {
                return Err(CameraError::Unavailable);
            }
            session.addInput(&input);

            let output = AVCaptureVideoDataOutput::new();
            let key = |k: &objc2_core_foundation::CFString| -> &NSString {
                &*(k as *const objc2_core_foundation::CFString as *const NSString)
            };
            let format = NSNumber::numberWithUnsignedInt(kCVPixelFormatType_32BGRA);
            let width = NSNumber::numberWithUnsignedInt(WIDTH);
            let height = NSNumber::numberWithUnsignedInt(HEIGHT);
            let values: [&AnyObject; 3] = [&format, &width, &height];
            let settings = NSDictionary::from_slices(
                &[
                    key(kCVPixelBufferPixelFormatTypeKey),
                    key(kCVPixelBufferWidthKey),
                    key(kCVPixelBufferHeightKey),
                ],
                &values,
            );
            output.setVideoSettings(Some(&settings));
            output.setAlwaysDiscardsLateVideoFrames(true);
            let shared = Arc::new(Shared {
                latest: Mutex::new(Latest {
                    frame: None,
                    produced: 0,
                    failed: false,
                }),
                ready: Condvar::new(),
                origin,
            });
            let delegate = Delegate::new(shared.clone());
            let queue = DispatchQueue::new("dev.facesentinel.capture", None);
            output.setSampleBufferDelegate_queue(
                Some(ProtocolObject::from_ref(&*delegate)),
                Some(&queue),
            );
            if !session.canAddOutput(&output) {
                return Err(CameraError::Unavailable);
            }
            session.addOutput(&output);
            session.commitConfiguration();
            session.startRunning();
            if !session.isRunning() {
                output.setSampleBufferDelegate_queue(None, None);
                return Err(CameraError::Unavailable);
            }
            // Set once running: starting the session can reapply the preset's rate.
            cap_frame_rate(&device);
            Ok(Self {
                _lease: SessionLease::acquire(&SESSIONS),
                session,
                output,
                _delegate: delegate,
                _queue: queue,
                shared,
                seen: 0,
                sequence: 0,
            })
        }
    }
}

impl Camera for Device {
    fn capture(&mut self) -> Result<Frame, CameraError> {
        let deadline = Instant::now() + FRAME_TIMEOUT;
        let mut latest = self
            .shared
            .latest
            .lock()
            .map_err(|_| CameraError::Disconnected)?;
        while latest.produced == self.seen {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(CameraError::Timeout);
            }
            latest = self
                .shared
                .ready
                .wait_timeout(latest, left)
                .map_err(|_| CameraError::Disconnected)?
                .0;
        }
        self.seen = latest.produced;
        if std::mem::take(&mut latest.failed) {
            return Err(CameraError::InvalidFrame);
        }
        let (pixels, width, height, captured_at) =
            latest.frame.take().ok_or(CameraError::InvalidFrame)?;
        drop(latest);
        self.sequence = self
            .sequence
            .checked_add(1)
            .ok_or(CameraError::InvalidFrame)?;
        Ok(Frame {
            sequence: self.sequence,
            captured_at,
            width,
            height,
            format: PixelFormat::Rgb8,
            pixels,
        })
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        // SAFETY: stopping a running session and detaching the delegate.
        unsafe {
            self.session.stopRunning();
            self.output.setSampleBufferDelegate_queue(None, None);
        }
    }
}
