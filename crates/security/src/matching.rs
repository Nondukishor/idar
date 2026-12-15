//! Owner matching for live monitoring. Thresholds are development values
//! until calibrated on consented data (plan §7.6).
use super::{Identity, TemplateSet};
use fs_face_engine::{Embedding, sface::VERSION};

/// OpenCV's published SFace cosine threshold for "same person". Not
/// calibrated for this INT8 model, camera or population.
pub const DEV_ACCEPT: f32 = 0.363;
/// Below this best score the face is treated as a confident stranger.
pub const DEV_REJECT: f32 = 0.25;

pub struct Matcher {
    templates: TemplateSet,
    accept: f32,
    reject: f32,
}
#[derive(Debug, PartialEq)]
pub struct InvalidMatcher;

impl Matcher {
    /// `reject` must be below `accept`; both inside (-1, 1]. Every template
    /// must come from the current recognizer version.
    pub fn new(templates: TemplateSet, accept: f32, reject: f32) -> Result<Self, InvalidMatcher> {
        let valid = (-1.0..=1.0).contains(&accept)
            && (-1.0..=1.0).contains(&reject)
            && reject < accept
            && (super::MIN_SAMPLES..=super::MAX_SAMPLES).contains(&templates.0.len())
            && templates.0.iter().all(|e| e.version() == VERSION);
        if !valid {
            return Err(InvalidMatcher);
        }
        Ok(Self {
            templates,
            accept,
            reject,
        })
    }
    pub fn development(templates: TemplateSet) -> Result<Self, InvalidMatcher> {
        Self::new(templates, DEV_ACCEPT, DEV_REJECT)
    }
    /// Best cosine over the enrolled samples. An invalid probe fails closed
    /// as Ambiguous, which never verifies and never counts as a stranger.
    pub fn identify(&self, probe: &Embedding) -> Identity {
        let mut best = f32::NEG_INFINITY;
        for t in &self.templates.0 {
            match t.cosine(probe) {
                Ok(s) if s.is_finite() => best = best.max(s),
                _ => return Identity::Ambiguous,
            }
        }
        if best >= self.accept {
            Identity::Owner
        } else if best < self.reject {
            Identity::Unknown
        } else {
            Identity::Ambiguous
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn unit(i: usize, j: usize, angle: f32) -> Embedding {
        let mut v = [0f32; 128];
        v[i] = angle.cos();
        v[j] = angle.sin();
        Embedding::new(VERSION.into(), v).unwrap()
    }
    #[test]
    fn classifies_by_best_score() {
        let set = TemplateSet((0..5).map(|k| unit(0, 1, k as f32 * 0.05)).collect());
        let m = Matcher::development(set).unwrap();
        assert_eq!(m.identify(&unit(0, 1, 0.)), Identity::Owner);
        // cos(1.2) ≈ 0.362 from the nearest template: just below acceptance.
        assert_eq!(m.identify(&unit(0, 1, 0.2 + 1.2)), Identity::Ambiguous);
        assert_eq!(m.identify(&unit(2, 3, 0.)), Identity::Unknown);
        let other = Embedding::new("other".into(), [1.; 128]).unwrap();
        assert_eq!(m.identify(&other), Identity::Ambiguous);
    }
    #[test]
    fn rejects_bad_configuration() {
        let set = || TemplateSet(vec![unit(0, 1, 0.); 5]);
        assert!(Matcher::new(set(), 0.3, 0.4).is_err());
        assert!(Matcher::new(set(), 1.5, 0.4).is_err());
        assert!(Matcher::new(TemplateSet(vec![unit(0, 1, 0.); 2]), 0.4, 0.3).is_err());
        let other = Embedding::new("other".into(), [1.; 128]).unwrap();
        assert!(Matcher::new(TemplateSet(vec![other; 5]), 0.4, 0.3).is_err());
    }
}
