//! Guided face scan for enrollment. After the owner presses Start, the scan
//! asks them to look straight at the camera, turn their head left to right,
//! then right to left, then move from looking down to looking up. Head pose
//! comes from the five YuNet landmarks; it only drives the on-screen guide
//! and never decides whether a sample is accepted.
use serde::Serialize;
use std::time::Duration;

#[derive(Clone, Copy, Serialize, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub enum Step {
    /// Camera on, waiting for the owner to press Start.
    #[default]
    Position,
    Center,
    LeftToRight,
    RightToLeft,
    BottomToTop,
    /// Sweeps done, still short of the sample target: look straight ahead.
    Finish,
    Done,
}

impl Step {
    pub fn name(self) -> &'static str {
        match self {
            Step::Position => "position",
            Step::Center => "center",
            Step::LeftToRight => "leftToRight",
            Step::RightToLeft => "rightToLeft",
            Step::BottomToTop => "bottomToTop",
            Step::Finish => "finish",
            Step::Done => "done",
        }
    }
}

/// Turn needed on each side of the owner's straight-ahead pose, in nose
/// offset per eye distance (about 20 degrees).
pub const YAW: f32 = 0.2;
/// Tilt needed above and below straight ahead, as a share of the eye to mouth
/// height (about 12 degrees).
pub const PITCH: f32 = 0.09;
/// Frames that set the straight-ahead pose.
const SETTLE: usize = 15;
/// Weight of the newest frame in the smoothed pose.
const SMOOTH: f32 = 0.35;
/// Frames the head must stay at the end of a sweep before it counts.
const HOLD: u8 = 4;
/// Pause after each finished step so the owner sees it complete.
const REST: Duration = Duration::from_millis(1200);

/// Pose cues from the YuNet landmarks: right eye, left eye, nose tip, right
/// and left mouth corners. `yaw` is as seen in the mirrored preview, so it is
/// negative when the face turns toward the left of the screen. `pitch` grows
/// as the head tilts down.
pub fn pose(landmarks: &[[f32; 2]; 5]) -> Option<(f32, f32)> {
    let [re, le, nose, rm, lm] = *landmarks;
    let mid = [(re[0] + le[0]) / 2., (re[1] + le[1]) / 2.];
    let eyes = (le[0] - re[0]).hypot(le[1] - re[1]);
    let height = (rm[1] + lm[1]) / 2. - mid[1];
    if !(eyes > 1. && height > 1.) {
        return None;
    }
    let yaw = -(nose[0] - mid[0]) / eyes;
    let pitch = (nose[1] - mid[1]) / height;
    (yaw.is_finite() && pitch.is_finite()).then_some((yaw, pitch))
}

#[derive(Default)]
pub struct Guide {
    step: Step,
    settle: Vec<(f32, f32)>,
    base: (f32, f32),
    smooth: Option<(f32, f32)>,
    /// The head has reached the starting side of the current sweep.
    armed: bool,
    progress: f32,
    hold: u8,
    /// The current step is complete; the next one begins at this time.
    rest: Option<(Step, Duration)>,
}

impl Guide {
    pub fn start(&mut self) {
        if self.step == Step::Position {
            self.step = Step::Center;
        }
    }
    pub fn step(&self) -> Step {
        self.step
    }
    #[cfg(test)]
    pub fn armed(&self) -> bool {
        self.armed
    }

    /// Feeds one frame seen at `now`. `pose` is None unless exactly one face
    /// is in view.
    pub fn observe(
        &mut self,
        pose: Option<(f32, f32)>,
        samples: usize,
        target: usize,
        now: Duration,
    ) {
        let smooth = pose.map(|(y, p)| match self.smooth {
            Some((sy, sp)) => (sy + SMOOTH * (y - sy), sp + SMOOTH * (p - sp)),
            None => (y, p),
        });
        if pose.is_some() {
            self.smooth = smooth;
        }
        if let Some((step, until)) = self.rest {
            if now < until {
                return;
            }
            self.rest = None;
            self.next(step);
        }
        match self.step {
            Step::Position | Step::Done => {}
            Step::Center => {
                if let Some(raw) = pose
                    && self.settle.len() < SETTLE
                {
                    self.settle.push(raw);
                }
                let settled = self.settle.len() as f32 / SETTLE as f32;
                // Wait for one accepted sample so quality and liveness
                // problems show here, before the owner starts moving.
                self.progress = if samples == 0 {
                    settled.min(0.9)
                } else {
                    settled
                };
                if self.settle.len() >= SETTLE && samples > 0 {
                    self.base = (
                        median(self.settle.iter().map(|p| p.0)),
                        median(self.settle.iter().map(|p| p.1)),
                    );
                    self.progress = 1.;
                    self.rest = Some((Step::LeftToRight, now + REST));
                }
            }
            Step::LeftToRight | Step::RightToLeft | Step::BottomToTop => {
                let Some((yaw, pitch)) = smooth else { return };
                // Position along the sweep: -1 at its start side, +1 at its end.
                let d = match self.step {
                    Step::LeftToRight => (yaw - self.base.0) / YAW,
                    Step::RightToLeft => (self.base.0 - yaw) / YAW,
                    _ => (self.base.1 - pitch) / PITCH,
                };
                if !self.armed {
                    if d <= -1. {
                        self.armed = true;
                    }
                    return;
                }
                self.progress = self.progress.max(((d + 1.) / 2.).clamp(0., 0.98));
                self.hold = if d >= 1. { self.hold + 1 } else { 0 };
                if self.hold >= HOLD {
                    self.progress = 1.;
                    let next = match self.step {
                        Step::LeftToRight => Step::RightToLeft,
                        Step::RightToLeft => Step::BottomToTop,
                        _ => Step::Finish,
                    };
                    self.rest = Some((next, now + REST));
                }
            }
            Step::Finish => {
                self.progress = samples as f32 / target.max(1) as f32;
            }
        }
        if self.step == Step::Finish && samples >= target {
            self.next(Step::Done);
        }
    }

    fn next(&mut self, step: Step) {
        self.step = step;
        self.armed = false;
        self.progress = 0.;
        self.hold = 0;
        // The right-to-left sweep begins where left-to-right ended.
        if step == Step::RightToLeft {
            self.armed = true;
        }
    }

    /// What the owner should do now.
    pub fn instruction(&self) -> &'static str {
        if self.rest.is_some() {
            return "Done. Get ready for the next step.";
        }
        match (self.step, self.armed) {
            (Step::Position, _) => "Center your face in the oval, then press Start.",
            (Step::Center, _) => "Look straight at the camera and hold still.",
            (Step::LeftToRight, false) => "Turn your head to the left.",
            (Step::LeftToRight, true) => "Now slowly turn your head to the right.",
            (Step::RightToLeft, false) => "Turn your head to the right.",
            (Step::RightToLeft, true) => "Now slowly turn your head to the left.",
            (Step::BottomToTop, false) => "Lower your chin and look down.",
            (Step::BottomToTop, true) => "Now slowly raise your head and look up.",
            (Step::Finish, _) => "Look straight at the camera. Almost done.",
            (Step::Done, _) => "Scan complete.",
        }
    }

    /// Compact JSON for the preview channel.
    pub fn json(&self, samples: usize, target: usize, faces: usize) -> String {
        format!(
            r#"{{"step":"{}","armed":{},"resting":{},"progress":{:.3},"samples":{},"target":{},"faces":{}}}"#,
            self.step.name(),
            self.armed,
            self.rest.is_some(),
            self.progress,
            samples,
            target,
            faces
        )
    }
}

fn median(values: impl Iterator<Item = f32>) -> f32 {
    let mut v: Vec<f32> = values.collect();
    v.sort_by(f32::total_cmp);
    v.get(v.len() / 2).copied().unwrap_or(0.)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Landmarks for a face whose nose sits `dx` eye distances right of the
    /// eye midpoint in the raw image and `ny` of the way down to the mouth.
    fn face(dx: f32, ny: f32) -> [[f32; 2]; 5] {
        [
            [100., 100.],
            [160., 100.],
            [130. + dx * 60., 100. + ny * 60.],
            [110., 160.],
            [150., 160.],
        ]
    }

    #[test]
    fn pose_is_mirrored_and_grows_downward() {
        let (yaw, pitch) = pose(&face(0.2, 0.5)).unwrap();
        assert!((yaw + 0.2).abs() < 1e-5);
        assert!((pitch - 0.5).abs() < 1e-5);
        assert!(pose(&[[0.; 2]; 5]).is_none());
    }

    #[test]
    fn walks_through_every_sweep() {
        let mut g = Guide::default();
        let mut t = Duration::ZERO;
        let mut feed = |g: &mut Guide, pose, samples, frames: usize| {
            for _ in 0..frames {
                t += Duration::from_millis(33);
                g.observe(pose, samples, 7, t);
            }
        };
        feed(&mut g, Some((0., 0.5)), 0, 1);
        assert_eq!(g.step(), Step::Position);
        g.start();
        feed(&mut g, Some((0.02, 0.5)), 0, SETTLE);
        assert_eq!(g.step(), Step::Center, "waits for a first sample");
        feed(&mut g, Some((0.02, 0.5)), 1, 1);
        assert!(g.rest.is_some(), "pauses before the first sweep");
        feed(&mut g, Some((0.02, 0.5)), 1, 40);
        assert_eq!(g.step(), Step::LeftToRight);

        // Turning right first does nothing until the head has been left.
        feed(&mut g, Some((0.4, 0.5)), 1, 20);
        assert_eq!((g.step(), g.armed()), (Step::LeftToRight, false));
        feed(&mut g, Some((-0.4, 0.5)), 2, 20);
        assert!(g.armed());
        // A brief touch of the far side is not enough.
        feed(&mut g, Some((0.4, 0.5)), 3, 2);
        feed(&mut g, Some((0., 0.5)), 3, 6);
        assert!(g.rest.is_none());
        feed(&mut g, Some((0.4, 0.5)), 3, 20);
        assert_eq!(g.step(), Step::LeftToRight, "still resting");
        assert!(g.json(3, 7, 1).contains(r#""resting":true"#));
        feed(&mut g, Some((0.4, 0.5)), 3, 40);
        assert_eq!((g.step(), g.armed()), (Step::RightToLeft, true));
        feed(&mut g, Some((-0.4, 0.5)), 4, 60);
        assert_eq!((g.step(), g.armed()), (Step::BottomToTop, false));
        feed(&mut g, Some((0., 0.75)), 5, 20);
        assert!(g.armed());
        // Losing the face keeps progress.
        feed(&mut g, None, 5, 1);
        assert!(g.armed());
        feed(&mut g, Some((0., 0.25)), 6, 60);
        assert_eq!(g.step(), Step::Finish);
        feed(&mut g, Some((0., 0.5)), 7, 1);
        assert_eq!(g.step(), Step::Done);
        assert!(g.json(7, 7, 1).starts_with(r#"{"step":"done""#));
    }
}
