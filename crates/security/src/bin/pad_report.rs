//! Offline, presentation-level evaluation. Never emit per-trial scores or identifiers.
use fs_face_engine::{Liveness, minifas::Bands};
use std::{
    collections::BTreeMap,
    io::{self, BufRead},
};

#[derive(Default)]
struct Totals {
    live: usize,
    spoof: usize,
    unavailable: usize,
}

impl Totals {
    fn add(&mut self, verdict: Liveness) {
        match verdict {
            Liveness::Live => self.live += 1,
            Liveness::Spoof => self.spoof += 1,
            Liveness::Unavailable => self.unavailable += 1,
        }
    }
    fn rates(&self, genuine: bool) -> (Option<f64>, f64, f64) {
        let decided = self.live + self.spoof;
        let total = (decided + self.unavailable) as f64;
        let errors = if genuine { self.spoof } else { self.live };
        let denied = if genuine { self.unavailable } else { 0 };
        (
            (decided != 0).then(|| errors as f64 / decided as f64),
            self.unavailable as f64 / total,
            (errors + denied) as f64 / total,
        )
    }
}

fn score(value: &str) -> Result<f32, String> {
    value
        .parse::<f32>()
        .ok()
        .filter(|v| (0.0..=1.0).contains(v))
        .ok_or_else(|| "Expected a finite probability in [0, 1]".into())
}
type Report = BTreeMap<(String, String, String), Totals>;
fn read(input: impl BufRead, bands: Bands) -> Result<Report, String> {
    let mut report = Report::new();
    for (i, line) in input.lines().enumerate() {
        let line = line.map_err(|_| "Failed to read trial data")?;
        let mut fields = line.split_ascii_whitespace();
        let invalid = || format!("Invalid presentation on line {}", i + 1);
        let (kind, light, pose, value) = match *fields.by_ref().collect::<Vec<_>>().as_slice() {
            [kind, light, value] => (kind, light, "unspecified", value),
            [kind, light, pose, value]
                if matches!(pose, "front" | "left" | "right" | "up" | "down") =>
            {
                (kind, light, pose, value)
            }
            _ => return Err(invalid()),
        };
        if !matches!(kind, "genuine" | "print" | "phone" | "tablet" | "virtual")
            || !matches!(light, "normal" | "dim" | "bright" | "backlit")
        {
            return Err(invalid());
        }
        let verdict = if value == "unavailable" {
            Liveness::Unavailable
        } else {
            bands.classify(score(value).map_err(|_| invalid())?)
        };
        report
            .entry((kind.into(), light.into(), pose.into()))
            .or_default()
            .add(verdict);
    }
    if !report.keys().any(|(k, _, _)| k == "genuine")
        || !report.keys().any(|(k, _, _)| k != "genuine")
    {
        return Err("Require both genuine and attack trials".into());
    }
    Ok(report)
}

fn main() -> Result<(), String> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let [lo, hi] = args.as_slice() else {
        return Err("Usage: pad_report SPOOF_MAX LIVE_MIN < trials.txt".into());
    };
    let bands = Bands::new(score(lo)?, score(hi)?).map_err(|_| "Require SPOOF_MAX < LIVE_MIN")?;
    let groups = read(io::stdin().lock(), bands)?;
    println!(
        "kind,lighting,pose,live,spoof,unavailable,metric,decided_error,nonresponse,fail_closed_error"
    );
    for ((kind, light, pose), counts) in groups {
        let genuine = kind == "genuine";
        let (error, nonresponse, operational) = counts.rates(genuine);
        let metric = if genuine { "BPCER" } else { "APCER" };
        let rate = error.map_or_else(|| "NA".into(), |v| format!("{v:.6}"));
        println!(
            "{kind},{light},{pose},{},{},{},{metric},{rate},{nonresponse:.6},{operational:.6}",
            counts.live, counts.spoof, counts.unavailable
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn parse(s: &str) -> Result<Report, String> {
        read(s.as_bytes(), Bands::new(0.2, 0.8).unwrap())
    }
    #[test]
    fn report_separates_attacks_lighting_and_nonresponses() {
        let r=parse("genuine normal 0.80\ngenuine normal 0.5\nprint dim 0.2\nprint dim 0.9\nphone dim unavailable\nprint bright 0.9").unwrap();
        assert_eq!(r.len(), 4);
        let get =
            |k: &str, l: &str| r[&(k.into(), l.into(), "unspecified".into())].rates(k == "genuine");
        assert_eq!(get("genuine", "normal"), (Some(0.), 0.5, 0.5));
        assert_eq!(get("print", "dim"), (Some(0.5), 0., 0.5));
        assert_eq!(get("phone", "dim"), (None, 1., 0.));
        assert_eq!(get("print", "bright"), (Some(1.), 0., 1.));
    }
    #[test]
    fn separates_pose() {
        let r =
            parse("genuine normal front 1\nprint dim left 0\nprint dim right unavailable").unwrap();
        assert_eq!(r.len(), 3);
        assert!(parse("genuine normal front 1\nprint dim fake 0").is_err());
    }
    #[test]
    fn incomplete_or_invalid_data_is_rejected() {
        for bad in [
            "",
            "print dim NaN",
            "print dim -1",
            "other dim 0.3",
            "print dim 0.1 extra",
        ] {
            assert!(parse(&format!("genuine normal 1\n{bad}")).is_err())
        }
    }
}
