// Copyright (C) 2026 the Nordath Control contributors (AUTHORS.md). SPDX-License-Identifier: GPL-3.0-only
//! What the PC draws, added up: the watts it reports (processor and graphics card) times the time they lasted, kept as watt-hours for each day
//! for a year (`energy.json`), with the part spent idle kept apart. Only what the sensors read is counted, never the screens, the drives or the
//! fans, so it is a floor and not the wall meter's figure. Pure and tested.

use crate::reports::{Reports, Tone};
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;

pub const KEEP_DAYS: u64 = 400;
/// The processor is idle under this load, in percent.
pub const IDLE_LOAD: f32 = 10.0;
/// A gap between two readings longer than this (the PC slept, the program was stopped) is not counted as time spent at the last reading.
const MAX_GAP: f64 = 10.0;
/// Idle power is told only when this much idle time (seconds) was seen in the last week.
const MIN_IDLE_SECONDS: f64 = 600.0;
/// An idle PC that draws more than this (processor and card) deserves a word.
pub const IDLE_HIGH_WATTS: f32 = 90.0;
/// More programs than this starting with Windows is worth a look.
pub const STARTUP_MANY: usize = 8;

#[derive(Clone, Copy, Default, Debug, PartialEq)]
struct Day {
    wh: f64,
    idle_wh: f64,
    idle_seconds: f64,
}

#[derive(Default)]
pub struct Energy {
    days: BTreeMap<u64, Day>,
    last: Option<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Summary {
    pub today_kwh: f64,
    pub week_kwh: f64,
    pub month_kwh: f64,
    /// The last 30 days, oldest first: `(day, kWh)`.
    pub days: Vec<(u64, f64)>,
    /// What the PC draws on average while it idles, over the last week; None until enough idle time has been seen.
    pub idle_watts: Option<f32>,
}

impl Energy {
    /// Takes one reading: `now` in seconds since the epoch (with fractions), the watts drawn and the processor's load.
    pub fn record(&mut self, now: f64, watts: f32, cpu_load: Option<f32>) {
        let dt = self.last.map_or(0.0, |t| now - t);
        self.last = Some(now);
        if !(watts.is_finite() && watts >= 0.0) || dt <= 0.0 || dt > MAX_GAP {
            return;
        }
        let day = self.days.entry((now / 86_400.0) as u64).or_default();
        let wh = watts as f64 * dt / 3600.0;
        day.wh += wh;
        if cpu_load.is_some_and(|l| l < IDLE_LOAD) {
            day.idle_wh += wh;
            day.idle_seconds += dt;
        }
        if self.days.len() as u64 > KEEP_DAYS + 30 {
            let cut = (now / 86_400.0) as u64 - KEEP_DAYS;
            self.days.retain(|d, _| *d >= cut);
        }
    }

    pub fn summary(&self, today: u64) -> Summary {
        let sum = |n: u64| self.days.range(today.saturating_sub(n - 1)..=today).map(|(_, d)| d.wh).sum::<f64>() / 1000.0;
        let (idle_wh, idle_s) = self
            .days
            .range(today.saturating_sub(6)..=today)
            .fold((0.0, 0.0), |a, (_, d)| (a.0 + d.idle_wh, a.1 + d.idle_seconds));
        Summary {
            today_kwh: sum(1),
            week_kwh: sum(7),
            month_kwh: sum(30),
            days: (today.saturating_sub(29)..=today)
                .map(|d| (d, self.days.get(&d).map_or(0.0, |x| x.wh / 1000.0)))
                .collect(),
            idle_watts: (idle_s >= MIN_IDLE_SECONDS).then_some((idle_wh * 3600.0 / idle_s) as f32),
        }
    }

    pub fn to_json(&self) -> Value {
        let days: Map<String, Value> = self
            .days
            .iter()
            .map(|(d, x)| (d.to_string(), json!([x.wh.round(), x.idle_wh.round(), x.idle_seconds.round()])))
            .collect();
        json!({"days": days})
    }

    /// Reads what `to_json` wrote; what does not make sense is left out.
    pub fn from_json(v: &Value) -> Energy {
        let mut days = BTreeMap::new();
        for (k, x) in v.get("days").and_then(Value::as_object).into_iter().flatten() {
            let (Ok(day), Some(a)) = (k.parse::<u64>(), x.as_array()) else {
                continue;
            };
            let n = |i: usize| a.get(i).and_then(Value::as_f64).filter(|f| f.is_finite() && *f >= 0.0);
            if let (Some(wh), Some(idle_wh), Some(idle_seconds)) = (n(0), n(1), n(2)) {
                days.insert(day, Day { wh, idle_wh, idle_seconds });
            }
        }
        Energy { days, last: None }
    }
}

/// What may keep the PC from resting, from what Nordath Control knows: `(tone, title, text)`.
pub fn idle_findings(summary: &Summary, reports: &Reports) -> Vec<(Tone, String, String)> {
    let mut out = Vec::new();
    match summary.idle_watts {
        Some(w) if w > IDLE_HIGH_WATTS => out.push((
            Tone::Warn,
            format!("Idle at {w:.0} W"),
            "The processor and the graphics card together draw this much while the processor does almost nothing. Something keeps them awake: look at the programs below, and at a graphics card that is driving a high refresh rate or several screens.".to_string(),
        )),
        Some(w) => out.push((Tone::Ok, format!("Idle at {w:.0} W"), "What the processor and the graphics card draw while the processor does almost nothing, over the last week.".to_string())),
        None => out.push((Tone::Ok, "Idle power: learning".to_string(), "Nordath Control needs ten minutes of the PC at rest to tell what it draws then.".to_string())),
    }
    let n = reports.startup.len();
    if n > STARTUP_MANY {
        out.push((Tone::Warn, format!("{n} programs start with Windows"), "Each one that stays open can wake the processor again and again. Switch off the ones you do not need in Windows' Settings, Apps, Startup.".to_string()));
    } else if n > 0 {
        out.push((
            Tone::Ok,
            format!("{n} programs start with Windows"),
            "A short list: nothing to do.".to_string(),
        ));
    }
    let spinning = reports.drives.iter().filter(|d| d.kind == "HDD").count();
    if spinning > 0 {
        out.push((
            Tone::Ok,
            format!("{spinning} hard drive{} that spin{}", if spinning == 1 { "" } else { "s" }, if spinning == 1 { "s" } else { "" }),
            "A hard drive draws a few watts even when nothing reads it. Windows can switch it off after a while: Power Options, Turn off the hard disk after.".to_string(),
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reports::{DriveHealth, Startup};

    #[test]
    fn watts_over_time_become_watt_hours_and_a_pause_is_not_counted() {
        let mut e = Energy::default();
        let t0 = 5.0 * 86_400.0 + 100.0;
        // 100 W for one hour in 3-second steps
        for i in 0..=1200 {
            e.record(t0 + i as f64 * 3.0, 100.0, Some(50.0));
        }
        let s = e.summary(5);
        assert!((s.today_kwh - 0.1).abs() < 0.001, "{}", s.today_kwh);
        // the PC slept for an hour: those 100 W are not added
        e.record(t0 + 3600.0 + 3600.0, 100.0, Some(50.0));
        assert!((e.summary(5).today_kwh - 0.1).abs() < 0.001);
        assert!(s.idle_watts.is_none());
    }

    #[test]
    fn the_idle_part_is_kept_apart_and_told_after_ten_minutes() {
        let mut e = Energy::default();
        let t0 = 40.0 * 86_400.0;
        for i in 0..=300 {
            e.record(t0 + i as f64 * 3.0, 60.0, Some(2.0));
        }
        for i in 301..=600 {
            e.record(t0 + i as f64 * 3.0, 200.0, Some(90.0));
        }
        let s = e.summary(40);
        assert!((s.idle_watts.unwrap() - 60.0).abs() < 0.5);
        assert!(s.today_kwh > 0.0 && s.week_kwh == s.today_kwh && s.month_kwh == s.today_kwh);
        assert_eq!(s.days.len(), 30);
        assert_eq!(s.days.last().unwrap().0, 40);
    }

    #[test]
    fn the_file_round_trips_and_nonsense_is_left_out() {
        let mut e = Energy::default();
        for i in 0..100 {
            e.record(86_400.0 + i as f64 * 3.0, 80.0, Some(1.0));
        }
        let back = Energy::from_json(&e.to_json());
        assert!((back.summary(1).today_kwh - e.summary(1).today_kwh).abs() < 0.001);
        let odd = Energy::from_json(&json!({"days": {"x": [1, 2, 3], "4": [-1, 0, 0], "5": "no", "6": [10, 2, 30]}}));
        assert_eq!(odd.days.len(), 1);
    }

    #[test]
    fn the_idle_report_names_what_may_keep_the_pc_awake() {
        let summary = |w| Summary {
            today_kwh: 0.0,
            week_kwh: 0.0,
            month_kwh: 0.0,
            days: Vec::new(),
            idle_watts: w,
        };
        let mut r = Reports::default();
        assert_eq!(idle_findings(&summary(None), &r)[0].0, Tone::Ok);
        assert_eq!(idle_findings(&summary(Some(120.0)), &r)[0].0, Tone::Warn);
        assert_eq!(idle_findings(&summary(Some(40.0)), &r)[0].0, Tone::Ok);
        r.startup = (0..9)
            .map(|i| Startup {
                name: format!("p{i}"),
                command: String::new(),
            })
            .collect();
        r.drives = vec![DriveHealth {
            name: "d".into(),
            kind: "HDD".into(),
            health: "Healthy".into(),
            wear: None,
            hours: None,
            errors: 0,
        }];
        let f = idle_findings(&summary(Some(40.0)), &r);
        assert!(f.iter().any(|(t, title, _)| *t == Tone::Warn && title.starts_with("9 programs")));
        assert!(f.iter().any(|(_, title, _)| title.contains("hard drive")));
    }
}
