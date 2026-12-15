//! Windows Media Foundation. Only call after explicit camera consent.
use super::*;
use nokhwa::{
    pixel_format::RgbFormat,
    utils::{
        ApiBackend, CameraFormat, CameraIndex, FrameFormat, RequestedFormat, RequestedFormatType,
    },
};
use std::time::Instant;

/// Identifies a camera between `devices` and `Device::open`.
pub type DeviceId = CameraIndex;

const BACKEND: ApiBackend = ApiBackend::MediaFoundation;
const FORMAT: FrameFormat = FrameFormat::MJPEG;

/// Windows relies on the open call failing when access is denied.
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
