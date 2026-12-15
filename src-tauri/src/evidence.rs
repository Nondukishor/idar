//! Distribution build input checks. A human reviewer still decides whether the
//! trial design, error rates and camera coverage support the proposed release.
use crate::calibration::{Profile, digest};
use serde::Deserialize;
use serde_json::Value;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Report {
    schema: u8,
    mode: String,
    candidate: Profile,
    camera: String,
    limitations: String,
    macos: String,
    fp32_accept: f32,
    recognition: Vec<Value>,
    pad: Vec<Value>,
}

fn decided(row: &Value) -> bool {
    ["decided_error", "nonresponse", "fail_closed_error"]
        .iter()
        .all(|&k| row[k].as_f64().is_some_and(|v| (0.0..=1.0).contains(&v)))
}

pub fn verify(profile: &Profile, bytes: &[u8]) -> Result<(), &'static str> {
    if profile.evaluation_sha256.as_deref() != Some(digest(bytes).as_str()) {
        return Err("Evaluation digest mismatch");
    }
    let mut report: Report =
        serde_json::from_slice(bytes).map_err(|_| "Expected aggregate Mac evaluation JSON")?;
    if report.schema != 1
        || report.mode != "heldout"
        || report.candidate.evaluation_sha256.is_some()
        || report.fp32_accept <= 0.
        || report.fp32_accept > 1.
        || [&report.camera, &report.limitations, &report.macos]
            .iter()
            .any(|s| s.trim().is_empty())
    {
        return Err("Missing held-out protocol or camera limitations");
    }
    report
        .candidate
        .evaluation_sha256
        .clone_from(&profile.evaluation_sha256);
    if report.candidate != *profile {
        return Err("Candidate settings changed since evaluation");
    }
    for split in ["calibration", "heldout"] {
        for model in ["int8", "fp32"] {
            for (kind, metric) in [("genuine", "FRR"), ("impostor", "FAR")] {
                let rows = report.recognition.iter().filter(|r| {
                    r["split"] == split
                        && r["model"] == model
                        && r["kind"] == kind
                        && r["metric"] == metric
                });
                let mut overall = false;
                let mut condition = false;
                for r in rows {
                    if !decided(r)
                        || !matches!((r["total"].as_u64(),r["missing"].as_u64()),(Some(n),Some(m)) if n>m)
                    {
                        continue;
                    }
                    if r["lighting"] == "all" && r["pose"] == "all" {
                        overall = true;
                    } else if measured_condition(r) {
                        condition = true;
                    }
                }
                if !(overall && condition) {
                    return Err("Missing decided recognition trials");
                }
            }
        }
    }
    for metric in ["APCER", "BPCER"] {
        if !report.pad.iter().any(|r| {
            let class = if metric == "BPCER" {
                r["kind"] == "genuine"
            } else {
                matches!(
                    r["kind"].as_str(),
                    Some("print" | "phone" | "tablet" | "virtual")
                )
            };
            let counts = (r["live"].as_u64(), r["spoof"].as_u64());
            class
                && r["metric"] == metric
                && measured_condition(r)
                && decided(r)
                && r["unavailable"].is_u64()
                && matches!(counts, (Some(l), Some(s)) if l > 0 || s > 0)
        }) {
            return Err("Missing decided presentation trials");
        }
    }
    Ok(())
}

fn measured_condition(r: &Value) -> bool {
    matches!(
        r["lighting"].as_str(),
        Some("normal" | "bright" | "dim" | "backlit")
    ) && matches!(
        r["pose"].as_str(),
        Some("front" | "left" | "right" | "up" | "down")
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn report_must_match_frozen_profile_and_include_both_evaluations() {
        let mut candidate: Value =
            serde_json::from_slice(include_bytes!("../macos-development.json")).unwrap();
        candidate["revision"] = json!("fixture");
        let mut rows = vec![];
        for split in ["calibration", "heldout"] {
            for model in ["int8", "fp32"] {
                for (kind, metric) in [("genuine", "FRR"), ("impostor", "FAR")] {
                    for (lighting, pose) in [("all", "all"), ("normal", "front")] {
                        rows.push(json!({"split":split,"model":model,"kind":kind,"metric":metric,"total":1,"missing":0,"lighting":lighting,"pose":pose,"decided_error":0,"nonresponse":0,"fail_closed_error":0}));
                    }
                }
            }
        }
        let mut report = json!({"schema":1,"mode":"heldout","candidate":candidate,"camera":"fixture","limitations":"synthetic only","macos":"fixture","fp32_accept":0.5,"recognition":rows,"pad":[
            {"kind":"genuine","metric":"BPCER","live":1,"spoof":0,"unavailable":0,"lighting":"normal","pose":"front","decided_error":0,"nonresponse":0,"fail_closed_error":0},
            {"kind":"print","metric":"APCER","live":0,"spoof":1,"unavailable":0,"lighting":"normal","pose":"front","decided_error":0,"nonresponse":0,"fail_closed_error":0}
        ]});
        let check = |report: &Value| {
            let bytes = serde_json::to_vec(report).unwrap();
            let mut frozen = candidate.clone();
            frozen["evaluation_sha256"] = json!(digest(&bytes));
            let profile = Profile::parse(&serde_json::to_vec(&frozen).unwrap(), true).unwrap();
            assert!(verify(&profile, b"changed").is_err());
            verify(&profile, &bytes)
        };
        assert!(check(&report).is_ok());
        for (path, value) in [
            ("/mode", json!("calibration")),
            ("/candidate/accept", json!(0.4)),
            ("/pad/1/live", json!(null)),
            ("/recognition/15/missing", json!(1)),
            ("/recognition/0/decided_error", json!(null)),
        ] {
            let old = report.pointer_mut(path).unwrap().take();
            *report.pointer_mut(path).unwrap() = value;
            assert!(check(&report).is_err());
            *report.pointer_mut(path).unwrap() = old;
        }
    }
}
