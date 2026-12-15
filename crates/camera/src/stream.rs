use super::*;
use std::{
    sync::{
        Arc, Mutex,
        mpsc::{Receiver, RecvTimeoutError, SyncSender, TrySendError, sync_channel},
    },
    thread,
    time::Instant,
};

type Slot = Arc<Mutex<Option<Result<Frame, CameraError>>>>;
struct Producer {
    slot: Slot,
    wake: SyncSender<()>,
}
pub struct Stream {
    slot: Slot,
    wake: Receiver<()>,
    last: Option<(u64, Duration)>,
    origin: Instant,
}

fn channel(origin: Instant) -> (Producer, Stream) {
    let (wake, rx) = sync_channel(1);
    let slot = Slot::default();
    (
        Producer {
            slot: slot.clone(),
            wake,
        },
        Stream {
            slot,
            wake: rx,
            last: None,
            origin,
        },
    )
}
impl Producer {
    fn send(&self, event: Result<Frame, CameraError>) -> bool {
        let Ok(mut slot) = self.slot.lock() else {
            return false;
        };
        *slot = Some(event);
        matches!(self.wake.try_send(()), Ok(()) | Err(TrySendError::Full(_)))
    }
}
/// Construct the device on its capture thread, including thread-local native handles.
/// Dropping the reader ends capture when the current device read returns.
pub fn spawn_capture<C: Camera + 'static>(
    open: impl FnOnce(Instant) -> Result<C, CameraError> + Send + 'static,
) -> Result<Stream, CameraError> {
    spawn_capture_at(Instant::now(), open)
}

/// Keep timestamps comparable across session unlocks and capture restarts.
pub fn spawn_capture_at<C: Camera + 'static>(
    origin: Instant,
    open: impl FnOnce(Instant) -> Result<C, CameraError> + Send + 'static,
) -> Result<Stream, CameraError> {
    let (tx, rx) = channel(origin);
    thread::Builder::new()
        .name("capture".into())
        .spawn(move || {
            let mut camera = match open(origin) {
                Ok(c) => c,
                Err(e) => {
                    tx.send(Err(e));
                    return;
                }
            };
            loop {
                let frame = camera.capture().and_then(|f| {
                    f.validate()?;
                    Ok(f)
                });
                let failed = frame.is_err();
                if !tx.send(frame) || failed {
                    break;
                }
            }
        })
        .map_err(|_| CameraError::Unavailable)?;
    Ok(rx)
}

impl Stream {
    pub fn elapsed(&self) -> Duration {
        self.origin.elapsed()
    }
    pub fn next_fresh(
        &mut self,
        timeout: Duration,
        max_age: Duration,
    ) -> Result<Frame, CameraError> {
        let origin = self.origin;
        self.read(timeout, max_age, || origin.elapsed())
    }
    fn read(
        &mut self,
        timeout: Duration,
        max_age: Duration,
        now: impl Fn() -> Duration,
    ) -> Result<Frame, CameraError> {
        let start = Instant::now();
        loop {
            self.wake
                .recv_timeout(timeout.saturating_sub(start.elapsed()))
                .map_err(|e| match e {
                    RecvTimeoutError::Timeout => CameraError::Timeout,
                    RecvTimeoutError::Disconnected => CameraError::Disconnected,
                })?;
            // A second notification can race the slot take. Ignore an already consumed signal.
            let Some(event) = self
                .slot
                .lock()
                .map_err(|_| CameraError::Disconnected)?
                .take()
            else {
                continue;
            };
            let frame = event?;
            if self
                .last
                .is_some_and(|(seq, t)| frame.sequence <= seq || frame.captured_at < t)
            {
                return Err(CameraError::OutOfOrder);
            }
            self.last = Some((frame.sequence, frame.captured_at));
            if now()
                .checked_sub(frame.captured_at)
                .is_none_or(|age| age > max_age)
            {
                return Err(CameraError::Stale);
            }
            return Ok(frame);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn frame(n: u64) -> Frame {
        Frame {
            captured_at: Duration::from_millis(n),
            sequence: n,
            width: 1,
            height: 1,
            format: PixelFormat::Rgb8,
            pixels: vec![0; 3],
        }
    }
    #[test]
    fn only_latest_and_fresh() {
        let (tx, mut rx) = channel(Instant::now());
        let read = |r: &mut Stream| {
            r.read(Duration::ZERO, Duration::from_millis(2), || {
                Duration::from_millis(10)
            })
        };
        for i in 1..=8 {
            assert!(tx.send(Ok(frame(i))))
        }
        assert_eq!(read(&mut rx).unwrap().sequence, 8);
        tx.send(Ok(frame(7)));
        assert!(matches!(read(&mut rx), Err(CameraError::OutOfOrder)));
        tx.send(Ok(frame(11)));
        assert!(matches!(read(&mut rx), Err(CameraError::Stale)));
        assert!(matches!(read(&mut rx), Err(CameraError::Timeout)));
        let (tx, mut rx) = channel(Instant::now());
        tx.send(Ok(frame(1)));
        assert!(matches!(read(&mut rx), Err(CameraError::Stale)));
        tx.send(Ok(frame(10)));
        tx.send(Err(CameraError::Disconnected));
        assert!(matches!(read(&mut rx), Err(CameraError::Disconnected)));
    }
    #[test]
    fn worker_propagates_invalid_input() {
        let mut f = frame(1);
        f.pixels.clear();
        let mut rx = spawn_capture(move |_| Ok(MockCamera([Ok(f)].into()))).unwrap();
        assert!(matches!(
            rx.next_fresh(Duration::from_secs(2), Duration::ZERO),
            Err(CameraError::InvalidFrame)
        ));
    }
}
