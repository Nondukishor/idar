//! Offline evaluation only. No default acceptance threshold or armed-mode decision.
use super::{Embedding, MAX_SAMPLES, MIN_SAMPLES, TemplateSet};
use fs_face_engine::sface::VERSION;
#[derive(Debug, PartialEq)]
pub enum EvaluationError {
    InvalidSet,
    InvalidScore,
    MissingClass,
}

/// Best cosine across all enrolled samples, shared with live monitoring.
pub fn similarity(set: &TemplateSet, probe: &Embedding) -> Result<f32, EvaluationError> {
    if !(MIN_SAMPLES..=MAX_SAMPLES).contains(&set.0.len()) || probe.version() != VERSION {
        return Err(EvaluationError::InvalidSet);
    }
    set.0.iter().try_fold(f32::NEG_INFINITY, |score, sample| {
        sample
            .cosine(probe)
            .map(|s| score.max(s))
            .map_err(|_| EvaluationError::InvalidSet)
    })
}

pub struct Rates {
    pub false_acceptance: f64,
    pub false_rejection: f64,
}
pub fn evaluate(
    genuine: &[f32],
    impostor: &[f32],
    threshold: f32,
) -> Result<Rates, EvaluationError> {
    if genuine.is_empty() || impostor.is_empty() {
        return Err(EvaluationError::MissingClass);
    }
    if !genuine
        .iter()
        .chain(impostor)
        .chain([&threshold])
        .all(|score| (-1.0..=1.0).contains(score))
    {
        return Err(EvaluationError::InvalidScore);
    }
    Ok(Rates {
        false_acceptance: impostor.iter().filter(|&&s| s >= threshold).count() as f64
            / impostor.len() as f64,
        false_rejection: genuine.iter().filter(|&&s| s < threshold).count() as f64
            / genuine.len() as f64,
    })
}

#[test]
fn synthetic_metrics() {
    let r = evaluate(&[0.8, 0.6, 0.5, 0.9], &[0.6, 0.2], 0.6).unwrap();
    assert_eq!(r.false_acceptance, 0.5);
    assert_eq!(r.false_rejection, 0.25);
    assert!(evaluate(&[], &[0.1], 0.5).is_err());
    assert!(evaluate(&[0.7], &[f32::NAN], 0.5).is_err());
    let e = Embedding::new(VERSION.into(), [1.; 128]).unwrap();
    let mut set = TemplateSet(vec![e.clone(); MIN_SAMPLES]);
    assert!(similarity(&set, &e).unwrap() > 0.999);
    set.0[0] = Embedding::new(VERSION.into(), [-1.; 128]).unwrap();
    assert!(similarity(&set, &e).unwrap() > 0.999);
    let matcher = crate::matching::Matcher::new(set.clone(), 0.9, 0.5).unwrap();
    assert_eq!(matcher.identify(&e), crate::Identity::Owner);
    set.0[0] = Embedding::new("wrong-model".into(), [1.; 128]).unwrap();
    assert!(similarity(&set, &e).is_err());
    set.0.clear();
    assert!(similarity(&set, &e).is_err());
}
