//! Shared by the Mac build script and application. No webview overrides.
use sha2::{Digest, Sha256};
#[derive(serde::Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    pub schema: u8,
    pub revision: String,
    pub aggregation: String,
    pub manifest_sha256: String,
    pub bands_sha256: String,
    pub evaluation_sha256: Option<String>,
    pub accept: f32,
    pub reject: f32,
    pub detection: f32,
    pub monitor_confidence: f32,
    pub monitor_pixels: u32,
    pub enroll_confidence: f32,
    pub enroll_pixels: u32,
    pub pair_cosine: f32,
    pub sharpness: f64,
}

pub fn digest(data: &[u8]) -> String {
    format!("{:x}", Sha256::digest(data))
}
impl Profile {
    pub fn parse(data: &[u8], distribution: bool) -> Result<Self, &'static str> {
        let p: Self =
            serde_json::from_slice(data).map_err(|_| "Invalid recognition profile JSON")?;
        let hash = |s: &str| s.len() == 64 && s.bytes().all(|c| c.is_ascii_hexdigit());
        if p.schema != 1
            || p.aggregation != "best-cosine"
            || p.revision.is_empty()
            || p.revision.len() > 64
            || !p
                .revision
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"-._".contains(&c))
            || p.manifest_sha256 != digest(include_bytes!("../../models/manifest.json"))
            || !hash(&p.bands_sha256)
        {
            return Err("Invalid profile version, manifest or scoring method");
        }
        if distribution
            && (p.revision.starts_with("development")
                || !p.evaluation_sha256.as_deref().is_some_and(hash))
        {
            return Err("Distribution needs an evaluated profile and report digest");
        }
        if !(-1.0..1.0).contains(&p.reject)
            || p.reject >= p.accept
            || !(0.0..=1.0).contains(&p.accept)
            || p.accept == 0.
            || ![
                p.detection,
                p.monitor_confidence,
                p.enroll_confidence,
                p.pair_cosine,
            ]
            .into_iter()
            .all(|n| n > 0. && n <= 1.)
            || p.detection > p.monitor_confidence
            || !(1..=480).contains(&p.monitor_pixels)
            || !(1..=480).contains(&p.enroll_pixels)
            || !p.sharpness.is_finite()
            || p.sharpness <= 0.
        {
            return Err("Invalid recognition thresholds or quality limits");
        }
        Ok(p)
    }
    pub fn verify_bands(&self, bytes: &[u8]) -> Result<(), &'static str> {
        if digest(bytes) != self.bands_sha256 {
            return Err("Liveness bands do not match this recognition profile.");
        }
        let text = std::str::from_utf8(bytes).map_err(|_| "Invalid bands encoding")?;
        let mut fields = text.split_ascii_whitespace().map(str::parse::<f32>);
        match (fields.next(), fields.next(), fields.next()) {
            (Some(Ok(lo)), Some(Ok(hi)), None) if lo >= 0. && lo < hi && hi <= 1. => Ok(()),
            _ => Err("Invalid liveness bands"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const DEV: &[u8] = include_bytes!("../macos-development.json");
    #[test]
    fn rejects_mismatch_and_invalid_settings() {
        let p = Profile::parse(DEV, false).unwrap();
        assert!(Profile::parse(DEV, true).is_err());
        assert!(p.verify_bands(b"0.1 0.2").is_err());
        for (name, bad) in [
            ("reject", "0.99"),
            ("schema", "2"),
            ("monitor_pixels", "0"),
            ("sharpness", "-1"),
            ("enroll_confidence", "2"),
            ("aggregation", r#""minimum""#),
            ("manifest_sha256", r#""unknown""#),
        ] {
            let mut json: serde_json::Value = serde_json::from_slice(DEV).unwrap();
            json[name] = serde_json::from_str(bad).unwrap();
            assert!(Profile::parse(&serde_json::to_vec(&json).unwrap(), false).is_err());
        }
        for bad in ["", "NaN 1", "0.4 0.4", "0.1 0.8 extra"] {
            let mut profile = Profile::parse(DEV, false).unwrap();
            profile.bands_sha256 = digest(bad.as_bytes());
            assert!(profile.verify_bands(bad.as_bytes()).is_err());
        }
    }
}
