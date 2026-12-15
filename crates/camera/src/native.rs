//! Windows Media Foundation or macOS AVFoundation. Only call after explicit
//! camera consent.
use super::*;
use nokhwa::{
    pixel_format::RgbFormat,
    utils::{
        ApiBackend, CameraFormat, CameraIndex, FrameFormat, RequestedFormat, RequestedFormatType,
    },
};
use std::time::Instant;

#[cfg(target_os = "macos")]
const BACKEND: ApiBackend = ApiBackend::AVFoundation;
#[cfg(not(target_os = "macos"))]
const BACKEND: ApiBackend = ApiBackend::MediaFoundation;
// AVFoundation converts to packed 4:2:2 on request; Media Foundation webcams usually offer MJPEG.
#[cfg(target_os = "macos")]
const FORMAT: FrameFormat = FrameFormat::YUYV;
#[cfg(not(target_os = "macos"))]
const FORMAT: FrameFormat = FrameFormat::MJPEG;

/// On macOS, ask the system for camera access. The first call shows the
/// privacy prompt; later calls return the saved answer. Other platforms rely
/// on the open call failing when access is denied.
#[cfg(target_os = "macos")]
pub fn request_access(timeout: std::time::Duration) -> Result<(), CameraError> {
    if nokhwa::nokhwa_check() {
        return Ok(());
    }
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    nokhwa::nokhwa_initialize(move |granted| {
        let _ = tx.try_send(granted);
    });
    match rx.recv_timeout(timeout) {
        Ok(true) => Ok(()),
        Ok(false) => Err(CameraError::PermissionDenied),
        Err(_) => Err(CameraError::Timeout),
    }
}
#[cfg(not(target_os = "macos"))]
pub fn request_access(_: std::time::Duration) -> Result<(), CameraError> {
    Ok(())
}

pub fn devices() -> Result<Vec<(CameraIndex, String)>, CameraError> {
    Ok(nokhwa::query(BACKEND)
        .map_err(|_| CameraError::Unavailable)?
        .into_iter()
        .map(|d| (d.index().clone(), d.human_name()))
        .collect())
}
pub struct Device {
    inner: nokhwa::Camera,
    origin: Instant,
    sequence: u64,
}
impl Device {
    pub fn open(index: CameraIndex, origin: Instant) -> Result<Self, CameraError> {
        let requested = RequestedFormat::new::<RgbFormat>(RequestedFormatType::Closest(
            CameraFormat::new_from(640, 480, FORMAT, 15),
        ));
        let mut inner = nokhwa::Camera::with_backend(index, requested, BACKEND)
            .map_err(|_| CameraError::Unavailable)?;
        inner.open_stream().map_err(|_| CameraError::Unavailable)?;
        Ok(Self {
            inner,
            origin,
            sequence: 0,
        })
    }
}
impl Camera for Device {
    fn capture(&mut self) -> Result<Frame, CameraError> {
        let buf = self.inner.frame().map_err(|_| CameraError::Disconnected)?;
        let captured_at = self.origin.elapsed();
        let resolution = buf.resolution();
        let image = if buf.source_frame_format() == FrameFormat::MJPEG {
            let mut reader = image::ImageReader::with_format(
                std::io::Cursor::new(buf.buffer()),
                image::ImageFormat::Jpeg,
            );
            let mut limits = image::Limits::default();
            limits.max_image_width = Some(resolution.width());
            limits.max_image_height = Some(resolution.height());
            reader.limits(limits);
            reader
                .decode()
                .map_err(|_| CameraError::InvalidFrame)?
                .into_rgb8()
        } else {
            buf.decode_image::<RgbFormat>()
                .map_err(|_| CameraError::InvalidFrame)?
        };
        if image.dimensions() != (resolution.width(), resolution.height()) {
            return Err(CameraError::InvalidFrame);
        }
        self.sequence = self
            .sequence
            .checked_add(1)
            .ok_or(CameraError::InvalidFrame)?;
        Ok(Frame {
            sequence: self.sequence,
            captured_at,
            width: image.width(),
            height: image.height(),
            format: PixelFormat::Rgb8,
            pixels: image.into_raw(),
        })
    }
}
