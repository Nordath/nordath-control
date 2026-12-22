// Copyright (C) 2026 the Nordath Control contributors (AUTHORS.md). SPDX-License-Identifier: GPL-3.0-only
//! Maintenance insight: does a part run hotter than it used to at the same load? The minute history keeps three days; this keeps one small summary
//! a day for a year (`maintenance.json`): for each day and each part, the temperature averaged in bands of power. Comparing the last week with the
//! weeks before it, band by band, tells "at the same load your processor is 6 degrees hotter than it was a month ago" (dust, a slower fan or pump,
//! dried thermal paste, or just a warmer room). Pure and tested.

use serde_json::{json, Value};
use std::collections::BTreeMap;

/// A day is kept for a year.
pub const KEEP_DAYS: u64 = 400;
/// The last week is compared with what is older than two weeks.
pub const RECENT_DAYS: u64 = 7;
pub const GAP_DAYS: u64 = 14;
/// A band is compared only when both periods have at least ten minutes in it (a reading every 1.5 s).
pub const MIN_SAMPLES: u32 = 400;
/// A difference smaller than this is noise (room temperature, a different case position).
pub const NOTICE: f32 = 3.0;
pub const WARN: f32 = 6.0;
/// A fan's key in the day's summary is this and its id; its band is its speed asked in tens of percent and what is summed is its rpm.
const FAN_KEY: &str = "fan:";
/// A fan asked for less than this is not followed (its rpm is too uncertain).
const FAN_MIN_PERCENT: u8 = 30;
/// A fan that turns this much slower (percent) at the same speed is worth a word, and this much a warning.
const FAN_NOTICE: f32 = 5.0;
const FAN_WARN: f32 = 12.0;

/// A part that is followed: its temperature, the power that heats it, and how wide a band of power is. Below `min_watts` the part idles and its
/// temperature says more about the room than about the cooling, so those bands are not compared.
pub struct Part {
    pub key: &'static str,
    pub name: &'static str,
    pub temp: &'static str,
    pub power: &'static str,
    pub band: f32,
    pub min_watts: f32,
}

pub const PARTS: [Part; 2] = [
    Part {
        key: "cpu",
        name: "Processor",
        temp: "cpu-temp",
        power: "cpu-power",
        band: 15.0,
        min_watts: 30.0,
    },
    Part {
        key: "gpu0",
        name: "Graphics card",
        temp: "gpu0-temp",
        power: "gpu0-power",
        band: 30.0,
        min_watts: 60.0,
    },
];

/// What was read in one band of power on one day.
#[derive(Clone, Copy, Default, Debug, PartialEq)]
struct Cell {
    samples: u32,
    temp_sum: f32,
}

#[derive(Default)]
pub struct Maintenance {
    /// `day (days since the epoch) -> part key -> band index -> readings`.
    days: BTreeMap<u64, BTreeMap<String, BTreeMap<u32, Cell>>>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Verdict {
    /// Not enough days (or no common band) to say anything yet.
    Learning,
    Steady,
    Cooler,
    Hotter,
    MuchHotter,
}

#[derive(Clone, Debug)]
pub struct Insight {
    pub key: String,
    pub name: String,
    pub verdict: Verdict,
    /// Recent minus before, in degrees, averaged over the bands both periods have (weighted by how much was read).
    pub delta: Option<f32>,
    /// The power range of the bands compared, in watts.
    pub watts: Option<(f32, f32)>,
    /// How many days are kept for this part.
    pub days: usize,
    pub text: String,
}

impl Maintenance {
    /// Takes the readings of one moment (`now` in seconds since the epoch).
    pub fn record(&mut self, now: u64, readings: &[(String, f32)]) {
        let day = now / 86_400;
        let get = |id: &str| readings.iter().find(|(i, _)| i == id).map(|(_, v)| *v).filter(|v| v.is_finite());
        for part in &PARTS {
            let (Some(temp), Some(watts)) = (get(part.temp), get(part.power)) else {
                continue;
            };
            if watts < part.min_watts || !(1.0..=120.0).contains(&temp) {
                continue;
            }
            let band = (watts / part.band) as u32;
            let cell = self
                .days
                .entry(day)
                .or_default()
                .entry(part.key.to_string())
                .or_default()
                .entry(band)
                .or_default();
            cell.samples += 1;
            cell.temp_sum += temp;
        }
        let oldest = day.saturating_sub(KEEP_DAYS);
        while self.days.keys().next().is_some_and(|d| *d < oldest) {
            self.days.pop_first();
        }
    }

    /// Takes what the fans turn at: `(fan id, percent asked, rpm read)`. A fan is followed in bands of ten percent: the same speed asked, the speed it turns at.
    pub fn record_fans(&mut self, now: u64, fans: &[(String, u8, u32)]) {
        let day = now / 86_400;
        for (id, percent, rpm) in fans {
            // a fan that reads nothing or is left to idle says nothing about its bearing
            if *rpm == 0 || *percent < FAN_MIN_PERCENT {
                continue;
            }
            let cell = self
                .days
                .entry(day)
                .or_default()
                .entry(format!("{FAN_KEY}{id}"))
                .or_default()
                .entry(u32::from(*percent / 10))
                .or_default();
            cell.samples += 1;
            cell.temp_sum += *rpm as f32;
        }
    }

    /// Does a fan turn slower than it used to at the same speed asked (dust on the blades, a worn bearing)? One answer for each fan seen, with `names`
    /// giving the name of each id.
    pub fn fan_insights(&self, today: u64, names: &std::collections::HashMap<String, String>) -> Vec<Insight> {
        let ids: std::collections::BTreeSet<&str> = self
            .days
            .values()
            .flat_map(|d| d.keys())
            .filter_map(|k| k.strip_prefix(FAN_KEY))
            .collect();
        ids.into_iter()
            .map(|id| self.fan_insight(id, names.get(id).map_or(id, String::as_str), today))
            .collect()
    }

    fn fan_insight(&self, id: &str, name: &str, today: u64) -> Insight {
        let key = format!("{FAN_KEY}{id}");
        let days = self.days.values().filter(|d| d.contains_key(&key)).count();
        let make = |verdict: Verdict, delta: Option<f32>, text: String| Insight {
            key: key.clone(),
            name: name.to_string(),
            verdict,
            delta,
            watts: None,
            days,
            text,
        };
        let period = |from: u64, to: u64| {
            let mut bands: BTreeMap<u32, Cell> = BTreeMap::new();
            for parts in self.days.range(from..=to).map(|(_, p)| p) {
                for (band, cell) in parts.get(&key).into_iter().flatten() {
                    let e = bands.entry(*band).or_default();
                    e.samples += cell.samples;
                    e.temp_sum += cell.temp_sum;
                }
            }
            bands
        };
        let recent = period(today.saturating_sub(RECENT_DAYS - 1), today);
        let before = period(0, today.saturating_sub(GAP_DAYS));
        let (mut weight, mut total) = (0.0f32, 0.0f32);
        for (band, r) in &recent {
            let Some(b) = before.get(band) else { continue };
            if r.samples < MIN_SAMPLES || b.samples < MIN_SAMPLES {
                continue;
            }
            let (now, then) = (r.temp_sum / r.samples as f32, b.temp_sum / b.samples as f32);
            let w = r.samples.min(b.samples) as f32;
            total += w * (now - then) / then * 100.0;
            weight += w;
        }
        if weight == 0.0 {
            return make(Verdict::Learning, None, format!("Still learning how {name} turns: it needs it running at the same speed in the last week and again at least two weeks before."));
        }
        let change = total / weight;
        let (verdict, text) = if change <= -FAN_WARN {
            (Verdict::MuchHotter, format!("At the same speed {name} turns {:.0}% slower than it did before: dust on the blades or a worn bearing. Clean it, and if it stays slow it is wearing out.", -change))
        } else if change <= -FAN_NOTICE {
            (
                Verdict::Hotter,
                format!(
                    "At the same speed {name} turns {:.0}% slower than it did before. Dust is the likely cause.",
                    -change
                ),
            )
        } else if change >= FAN_NOTICE {
            (
                Verdict::Cooler,
                format!("At the same speed {name} turns {change:.0}% faster than it did before (cleaner, or a new fan)."),
            )
        } else {
            (
                Verdict::Steady,
                format!("At the same speed {name} turns within {FAN_NOTICE:.0}% of what it did before."),
            )
        };
        make(verdict, Some(change), text)
    }

    pub fn is_empty(&self) -> bool {
        self.days.is_empty()
    }

    /// The comparison for each part, as of `today` (a day number).
    pub fn insights(&self, today: u64) -> Vec<Insight> {
        PARTS.iter().map(|p| self.insight(p, today)).collect()
    }

    fn insight(&self, part: &'static Part, today: u64) -> Insight {
        let days = self.days.values().filter(|d| d.contains_key(part.key)).count();
        let learning = |text: String| Insight {
            key: part.key.to_string(),
            name: part.name.to_string(),
            verdict: Verdict::Learning,
            delta: None,
            watts: None,
            days,
            text,
        };
        // the readings of a period, summed by band
        let period = |from: u64, to: u64| {
            let mut bands: BTreeMap<u32, Cell> = BTreeMap::new();
            for parts in self.days.range(from..=to).map(|(_, p)| p) {
                for (band, cell) in parts.get(part.key).into_iter().flatten() {
                    let e = bands.entry(*band).or_default();
                    e.samples += cell.samples;
                    e.temp_sum += cell.temp_sum;
                }
            }
            bands
        };
        let recent = period(today.saturating_sub(RECENT_DAYS - 1), today);
        let before = period(0, today.saturating_sub(GAP_DAYS));
        let mut weight = 0.0f32;
        let mut total = 0.0f32;
        let mut seen: Vec<u32> = Vec::new();
        for (band, r) in &recent {
            let Some(b) = before.get(band) else { continue };
            if r.samples < MIN_SAMPLES || b.samples < MIN_SAMPLES {
                continue;
            }
            let w = r.samples.min(b.samples) as f32;
            total += w * (r.temp_sum / r.samples as f32 - b.temp_sum / b.samples as f32);
            weight += w;
            seen.push(*band);
        }
        if weight == 0.0 {
            let text = if days == 0 {
                format!("Nordath Control has not seen the {} under load yet. It keeps a small summary each day and compares the last week with the weeks before.", part.name.to_lowercase())
            } else {
                format!("Still learning: {days} day{} kept. It needs the {} under load for about ten minutes in the last week and again before it, at least two weeks earlier.", if days == 1 { "" } else { "s" }, part.name.to_lowercase())
            };
            return learning(text);
        }
        let delta = total / weight;
        let (lo, hi) = (*seen.first().unwrap_or(&0), *seen.last().unwrap_or(&0));
        let watts = (lo as f32 * part.band, (hi + 1) as f32 * part.band);
        let verdict = if delta >= WARN {
            Verdict::MuchHotter
        } else if delta >= NOTICE {
            Verdict::Hotter
        } else if delta <= -NOTICE {
            Verdict::Cooler
        } else {
            Verdict::Steady
        };
        let range = format!("{:.0} to {:.0} W", watts.0, watts.1);
        let text = match verdict {
            Verdict::MuchHotter | Verdict::Hotter => format!(
                "At the same load ({range}) the {} runs {:.1}°C hotter than it did before. Dust in the filters or on the heatsink, a fan or pump that turns slower, or dried thermal paste can cause it; so can a warmer room.",
                part.name.to_lowercase(),
                delta
            ),
            Verdict::Cooler => format!(
                "At the same load ({range}) the {} runs {:.1}°C cooler than it did before: a cleaner PC, better airflow, or a cooler room.",
                part.name.to_lowercase(),
                -delta
            ),
            _ => format!("At the same load ({range}) the {} runs within {NOTICE:.0}°C of what it did before.", part.name.to_lowercase()),
        };
        Insight {
            key: part.key.to_string(),
            name: part.name.to_string(),
            verdict,
            delta: Some(delta),
            watts: Some(watts),
            days,
            text,
        }
    }

    pub fn to_json(&self) -> Value {
        let days: serde_json::Map<String, Value> = self
            .days
            .iter()
            .map(|(day, parts)| {
                let parts: serde_json::Map<String, Value> = parts
                    .iter()
                    .map(|(key, bands)| {
                        let bands: Vec<Value> = bands
                            .iter()
                            .map(|(b, c)| json!([b, c.samples, (c.temp_sum * 10.0).round() / 10.0]))
                            .collect();
                        (key.clone(), Value::Array(bands))
                    })
                    .collect();
                (day.to_string(), Value::Object(parts))
            })
            .collect();
        json!({"version": 1, "days": days})
    }

    pub fn from_json(v: &Value) -> Maintenance {
        let mut out = Maintenance::default();
        let Some(days) = v.get("days").and_then(Value::as_object) else {
            return out;
        };
        for (day, parts) in days {
            let (Ok(day), Some(parts)) = (day.parse::<u64>(), parts.as_object()) else {
                continue;
            };
            for (key, bands) in parts {
                if !PARTS.iter().any(|p| p.key == key) && !key.starts_with(FAN_KEY) {
                    continue;
                }
                for b in bands.as_array().into_iter().flatten() {
                    let (Some(band), Some(samples), Some(sum)) = (
                        b.get(0).and_then(Value::as_u64),
                        b.get(1).and_then(Value::as_u64),
                        b.get(2).and_then(Value::as_f64),
                    ) else {
                        continue;
                    };
                    if samples == 0 || !sum.is_finite() {
                        continue;
                    }
                    let cell = out
                        .days
                        .entry(day)
                        .or_default()
                        .entry(key.clone())
                        .or_default()
                        .entry(band as u32)
                        .or_default();
                    cell.samples = samples.min(u32::MAX as u64) as u32;
                    cell.temp_sum = sum as f32;
                }
            }
        }
        out
    }
}

impl Verdict {
    pub fn key(self) -> &'static str {
        match self {
            Verdict::Learning => "learning",
            Verdict::Steady => "steady",
            Verdict::Cooler => "cooler",
            Verdict::Hotter => "hotter",
            Verdict::MuchHotter => "much-hotter",
        }
    }
}

impl Insight {
    pub fn to_json(&self) -> Value {
        json!({
            "key": self.key.as_str(), "name": self.name.as_str(), "verdict": self.verdict.key(),
            "delta": self.delta.map(|d| (d * 10.0).round() / 10.0),
            "watts": self.watts.map(|(a, b)| json!([a, b])),
            "days": self.days, "text": self.text,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(temp: f32, watts: f32) -> Vec<(String, f32)> {
        vec![("cpu-temp".into(), temp), ("cpu-power".into(), watts)]
    }
    /// `n` readings at 80 W (the 75 to 90 W band) on `day`, at `temp`.
    fn fill(m: &mut Maintenance, day: u64, temp: f32, n: u32) {
        for _ in 0..n {
            m.record(day * 86_400 + 100, &r(temp, 80.0));
        }
    }

    fn spin(m: &mut Maintenance, day: u64, rpm: u32, n: u32) {
        for _ in 0..n {
            m.record_fans(
                day * 86_400 + 100,
                &[
                    ("case".to_string(), 55, rpm),
                    ("idle".to_string(), 10, 300),
                    ("dead".to_string(), 60, 0),
                ],
            );
        }
    }

    #[test]
    fn a_fan_that_turns_slower_at_the_same_speed_is_found_and_the_file_keeps_it() {
        let names = std::collections::HashMap::from([("case".to_string(), "Chassis Fan 3".to_string())]);
        let mut m = Maintenance::default();
        spin(&mut m, 99, 1200, 1000);
        assert_eq!(m.fan_insights(100, &names)[0].verdict, Verdict::Learning, "nothing older yet");
        // the fan turned 1200 rpm a month ago and 1000 this week at the same 50 to 59 percent
        let mut m = Maintenance::default();
        for d in 40..50 {
            spin(&mut m, d, 1200, 500);
        }
        for d in 94..101 {
            spin(&mut m, d, 1000, 500);
        }
        let all = m.fan_insights(100, &names);
        // a fan left idle or reading nothing is not followed
        assert_eq!(all.len(), 1, "{all:?}");
        assert_eq!((all[0].verdict, all[0].name.as_str()), (Verdict::MuchHotter, "Chassis Fan 3"));
        assert!((all[0].delta.unwrap() + 16.7).abs() < 0.5, "{:?}", all[0].delta);
        assert!(all[0].text.contains("slower") && all[0].text.contains("Chassis Fan 3"));
        // a small change is noise, a faster fan is said
        let mut same = Maintenance::default();
        for d in 40..50 {
            spin(&mut same, d, 1200, 500);
        }
        for d in 94..101 {
            spin(&mut same, d, 1180, 500);
        }
        assert_eq!(same.fan_insights(100, &names)[0].verdict, Verdict::Steady);
        let back = Maintenance::from_json(&m.to_json());
        assert_eq!(back.fan_insights(100, &names)[0].verdict, Verdict::MuchHotter);
    }

    #[test]
    fn nothing_is_said_before_there_is_enough() {
        let m = Maintenance::default();
        let i = &m.insights(100)[0];
        assert_eq!(i.verdict, Verdict::Learning);
        assert!(i.delta.is_none());
        let mut m = Maintenance::default();
        fill(&mut m, 99, 70.0, 1000);
        assert_eq!(m.insights(100)[0].verdict, Verdict::Learning, "one recent day and nothing older");
    }

    #[test]
    fn a_hotter_part_at_the_same_load_is_found() {
        let mut m = Maintenance::default();
        for d in 40..50 {
            fill(&mut m, d, 65.0, 500);
        }
        for d in 94..=100 {
            fill(&mut m, d, 73.0, 500);
        }
        let i = &m.insights(100)[0];
        assert_eq!(i.verdict, Verdict::MuchHotter);
        assert!((i.delta.unwrap() - 8.0).abs() < 0.01);
        assert_eq!(i.watts, Some((75.0, 90.0)));
        assert!(i.text.contains("8.0°C hotter"));
        assert!(i.text.contains("75 to 90 W"));
    }

    #[test]
    fn small_differences_are_steady_and_a_cooler_part_is_said_so() {
        let mut m = Maintenance::default();
        for d in 40..50 {
            fill(&mut m, d, 70.0, 500);
        }
        for d in 94..=100 {
            fill(&mut m, d, 71.5, 500);
        }
        assert_eq!(m.insights(100)[0].verdict, Verdict::Steady);
        let mut m = Maintenance::default();
        for d in 40..50 {
            fill(&mut m, d, 75.0, 500);
        }
        for d in 94..=100 {
            fill(&mut m, d, 68.0, 500);
        }
        let i = &m.insights(100)[0];
        assert_eq!(i.verdict, Verdict::Cooler);
        assert!(i.text.contains("7.0°C cooler"));
    }

    #[test]
    fn only_the_same_band_of_power_is_compared() {
        let mut m = Maintenance::default();
        // before: hot at 80 W. Recent: the same temperature at 40 W would be a different load, never compared with it
        for d in 40..50 {
            fill(&mut m, d, 80.0, 500);
        }
        for d in 94..=100 {
            for _ in 0..500 {
                m.record(d * 86_400, &r(50.0, 40.0));
            }
        }
        assert_eq!(m.insights(100)[0].verdict, Verdict::Learning);
    }

    #[test]
    fn idle_and_impossible_readings_are_not_kept() {
        let mut m = Maintenance::default();
        m.record(86_400, &r(40.0, 5.0));
        m.record(86_400, &r(f32::NAN, 80.0));
        m.record(86_400, &r(0.0, 80.0));
        m.record(86_400, &[("cpu-temp".into(), 60.0)]);
        assert!(m.is_empty());
    }

    #[test]
    fn the_last_week_is_not_its_own_baseline() {
        // eight days of the same readings: nothing is older than two weeks, so there is nothing to compare with
        let mut m = Maintenance::default();
        for d in 93..=100 {
            fill(&mut m, d, 70.0, 500);
        }
        assert_eq!(m.insights(100)[0].verdict, Verdict::Learning);
    }

    #[test]
    fn a_year_is_kept_and_no_more() {
        let mut m = Maintenance::default();
        fill(&mut m, 1, 70.0, 1);
        fill(&mut m, 1 + KEEP_DAYS + 5, 70.0, 1);
        assert_eq!(m.days.len(), 1);
    }

    #[test]
    fn it_survives_the_file() {
        let mut m = Maintenance::default();
        for d in 40..50 {
            fill(&mut m, d, 65.0, 500);
        }
        for d in 94..=100 {
            fill(&mut m, d, 73.0, 500);
        }
        let back = Maintenance::from_json(&m.to_json());
        let (a, b) = (&m.insights(100)[0], &back.insights(100)[0]);
        assert_eq!(a.verdict, b.verdict);
        assert!((a.delta.unwrap() - b.delta.unwrap()).abs() < 0.2);
    }

    #[test]
    fn a_broken_file_gives_an_empty_history() {
        assert!(Maintenance::from_json(&json!("nope")).is_empty());
        assert!(Maintenance::from_json(&json!({"days": {"x": 1, "5": {"cpu": [[1]], "other": []}}})).is_empty());
    }
}
