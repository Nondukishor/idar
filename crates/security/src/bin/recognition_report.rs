//! Aggregate paired per-template cosine scores without emitting identifiers.
#[cfg(all(target_os = "macos", feature = "offline-evaluation"))]
#[path = "recognition/paired.rs"]
mod paired;
use fs_security::{MAX_SAMPLES, MIN_SAMPLES};
use std::{
    collections::{BTreeMap, HashMap},
    io::{self, BufRead},
};

#[derive(Default)]
struct Counts {
    total: usize,
    missing: usize,
    accepted: usize,
}
impl Counts {
    fn record(&mut self, score: Option<f32>, threshold: f32) {
        self.total += 1;
        self.missing += usize::from(score.is_none());
        self.accepted += usize::from(score.is_some_and(|s| s >= threshold));
    }
    fn errors(&self, genuine: bool) -> usize {
        if genuine {
            self.total - self.missing - self.accepted
        } else {
            self.accepted
        }
    }
}
fn number(s: &str) -> Option<f32> {
    s.parse().ok().filter(|x| (-1.0..=1.0).contains(x))
}
fn best(s: &str) -> Option<(Option<f32>, usize)> {
    if s == "unavailable" {
        return Some((None, 0));
    }
    let mut count = 0;
    let mut maximum = f32::NEG_INFINITY;
    for part in s.split(',') {
        count += 1;
        if count > MAX_SAMPLES {
            return None;
        }
        maximum = maximum.max(number(part)?);
    }
    (count >= MIN_SAMPLES).then_some((Some(maximum), count))
}
type Groups = BTreeMap<(String, String, String, String), [Counts; 2]>;
fn read(input: impl BufRead, thresholds: [f32; 2]) -> Result<Groups, String> {
    evaluate(input, thresholds, false, |fields| {
        let (a, n) = best(fields[6])?;
        let (b, m) = best(fields[7])?;
        (n == 0 || m == 0 || n == m).then_some([a, b])
    })
}

fn evaluate(
    input: impl BufRead,
    thresholds: [f32; 2],
    calibration_only: bool,
    mut scores: impl FnMut(&[&str]) -> Option<[Option<f32>; 2]>,
) -> Result<Groups, String> {
    let mut subjects = HashMap::<String, String>::new();
    let mut groups = Groups::new();
    let mut seen = [[false; 2]; 2];
    for (i, line) in input.lines().enumerate() {
        let line = line.map_err(|_| "Cannot read trial")?;
        let invalid = || format!("Invalid paired trial on line {}", i + 1);
        let fields: Vec<_> = line.split_ascii_whitespace().collect();
        let &[split, owner, probe, kind, light, pose, _, _] = fields.as_slice() else {
            return Err(invalid());
        };
        if (calibration_only && split != "calibration")
            || !matches!(split, "calibration" | "heldout")
            || !matches!(kind, "genuine" | "impostor")
            || (owner == probe) != (kind == "genuine")
            || !matches!(light, "normal" | "bright" | "dim" | "backlit")
            || !matches!(pose, "front" | "left" | "right" | "up" | "down")
        {
            return Err(invalid());
        }
        for id in [owner, probe] {
            if subjects.entry(id.into()).or_insert_with(|| split.into()) != split {
                return Err(format!("Subject overlaps splits on line {}", i + 1));
            }
        }
        let [a, b] = scores(&fields).ok_or_else(invalid)?;
        seen[usize::from(split == "heldout")][usize::from(kind == "genuine")] = true;
        for (lighting, angle) in [(light, pose), ("all", "all")] {
            let totals = groups
                .entry((split.into(), kind.into(), lighting.into(), angle.into()))
                .or_default();
            for (k, score) in [a, b].into_iter().enumerate() {
                totals[k].record(score, thresholds[k]);
            }
        }
    }
    if seen[0] != [true; 2] || (!calibration_only && seen[1] != [true; 2]) {
        return Err("Each requested split needs genuine and impostor trials".into());
    }
    Ok(groups)
}
fn main() -> Result<(), String> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let [a, b, extra @ ..] = args.as_slice() else {
        return Err("Usage: recognition_report INT8_ACCEPT FP32_ACCEPT < paired.txt".into());
    };
    let thresholds = [
        number(a).ok_or("Invalid INT8 threshold")?,
        number(b).ok_or("Invalid FP32 threshold")?,
    ];
    let groups = match extra {
        [] => read(io::stdin().lock(), thresholds)?,
        #[cfg(all(target_os = "macos", feature = "offline-evaluation"))]
        [flag, models, reference, crops]
            if matches!(flag.as_str(), "--aligned" | "--calibration-aligned") =>
        {
            let mut engine = paired::Engine::load(models, reference, crops)?;
            evaluate(
                io::stdin().lock(),
                thresholds,
                flag == "--calibration-aligned",
                |fields| engine.scores(fields),
            )?
        }
        _ => return Err("Unexpected options or offline-evaluation feature missing".into()),
    };
    println!(
        "split,kind,lighting,pose,model,total,missing,metric,decided_error,nonresponse,fail_closed_error"
    );
    for ((split, kind, light, pose), counts) in groups {
        for (model, c) in ["int8", "fp32"].into_iter().zip(counts) {
            let genuine = kind == "genuine";
            let metric = if genuine { "FRR" } else { "FAR" };
            let errors = c.errors(genuine);
            let decided = c.total - c.missing;
            let rate = if decided == 0 {
                "NA".into()
            } else {
                format!("{:.6}", errors as f64 / decided as f64)
            };
            let operational = errors + if genuine { c.missing } else { 0 };
            println!(
                "{split},{kind},{light},{pose},{model},{},{},{metric},{rate},{:.6},{:.6}",
                c.total,
                c.missing,
                c.missing as f64 / c.total as f64,
                operational as f64 / c.total as f64
            );
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    const FIXTURE: &str = "calibration a a genuine normal front 0,0,0,0,0.8 unavailable
calibration a b impostor dim right 0,0,0,0,0 0,0,0,0,0
heldout c c genuine normal front unavailable 0,0,0,0,0.2
heldout c d impostor backlit left 0,0.8,0,0,0 0,0,0,0,0";
    #[test]
    fn calibration_mode_rejects_heldout_rows_before_scoring() {
        let mut count = 0;
        let result = evaluate(FIXTURE.as_bytes(), [0.5; 2], true, |_| {
            count += 1;
            Some([None; 2])
        });
        assert!(result.is_err());
        assert_eq!(count, 2);
        let calibration = FIXTURE.split("heldout").next().unwrap();
        assert!(evaluate(calibration.as_bytes(), [0.5; 2], true, |_| Some([None; 2])).is_ok());
    }
    #[test]
    fn paired_scores_and_nonresponse() {
        let data = read(FIXTURE.as_bytes(), [0.8, 0.8]).unwrap();
        let totals = |s: &str, k: &str| &data[&(s.into(), k.into(), "all".into(), "all".into())];
        assert_eq!(totals("calibration", "genuine")[0].errors(true), 0);
        assert_eq!(totals("heldout", "impostor")[0].errors(false), 1);
        assert_eq!(totals("heldout", "genuine")[0].missing, 1);
        assert_eq!(totals("heldout", "genuine")[1].errors(true), 1);
    }
    #[test]
    fn rejects_leakage_and_malformed_trials() {
        for bad in ["c a impostor", "a d impostor", "c d genuine"] {
            assert!(read(FIXTURE.replace("c d impostor", bad).as_bytes(), [0.5; 2]).is_err());
        }
        assert!(best("0,0,NaN,0,0").is_none());
        assert!(best("0.5").is_none());
        assert!(read(b"".as_slice(), [0.5; 2]).is_err());
    }
}
