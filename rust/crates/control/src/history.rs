// Copyright (C) 2026 the Nordath Control contributors (AUTHORS.md). SPDX-License-Identifier: GPL-3.0-only
//! What the main readings were over the last days, one average a minute, kept in `history.json` next to the settings. It answers "why was my PC loud
//! last night?" (through MCP): the temperatures, the power and the fan speeds, minute by minute.

use serde_json::{json, Value};
use std::collections::{BTreeMap, VecDeque};

/// Three days of minutes.
pub const KEEP_MINUTES: usize = 72 * 60;

/// The readings worth keeping: they are few, so that the file stays small.
pub fn tracked(id: &str) -> bool {
    matches!(
        id,
        "cpu-temp"
            | "cpu-power"
            | "cpu-load"
            | "gpu0-temp"
            | "gpu0-power"
            | "gpu0-load"
            | "liquid-temp"
            | "total-power"
            | "ram-load"
            | "net-down"
            | "net-up"
            | "disk-read"
            | "disk-write"
    ) || id.starts_with("fan:")
        || (id.starts_with("drive") && id.ends_with("-temp"))
}

/// The sum and the count of what was read in the minute that is not over yet.
type Sums = BTreeMap<String, (f32, u32)>;

#[derive(Default)]
pub struct History {
    /// `(minute since the epoch, average of each reading in it)`, oldest first.
    minutes: VecDeque<(u64, BTreeMap<String, f32>)>,
    current: Option<(u64, Sums)>,
}

impl History {
    /// Takes the readings of one moment (`now` in seconds since the epoch).
    pub fn record(&mut self, now: u64, readings: &[(String, f32)]) {
        let minute = now / 60;
        if self.current.as_ref().is_some_and(|(m, _)| *m != minute) {
            if let Some((m, sums)) = self.current.take() {
                let averages = sums.into_iter().map(|(id, (sum, n))| (id, sum / n.max(1) as f32)).collect();
                self.minutes.push_back((m, averages));
                while self.minutes.len() > KEEP_MINUTES {
                    self.minutes.pop_front();
                }
            }
        }
        let (_, sums) = self.current.get_or_insert_with(|| (minute, BTreeMap::new()));
        for (id, v) in readings {
            if v.is_finite() {
                let e = sums.entry(id.clone()).or_insert((0.0, 0));
                e.0 += v;
                e.1 += 1;
            }
        }
    }

    /// `(unix seconds, value)` of one reading over the last `minutes` minutes.
    pub fn series(&self, id: &str, minutes: usize) -> Vec<(u64, f32)> {
        let skip = self.minutes.len().saturating_sub(minutes);
        self.minutes
            .iter()
            .skip(skip)
            .filter_map(|(m, values)| values.get(id).map(|v| (m * 60, *v)))
            .collect()
    }

    /// Every reading that has been kept.
    pub fn ids(&self) -> Vec<String> {
        let mut ids: Vec<String> = self
            .minutes
            .iter()
            .flat_map(|(_, v)| v.keys().cloned())
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect();
        if ids.is_empty() {
            if let Some((_, sums)) = &self.current {
                ids = sums.keys().cloned().collect();
            }
        }
        ids
    }

    pub fn len(&self) -> usize {
        self.minutes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.minutes.is_empty()
    }

    pub fn to_json(&self) -> Value {
        json!(self.minutes.iter().map(|(m, values)| json!([m, values])).collect::<Vec<_>>())
    }

    /// Reads what `to_json` wrote; what does not make sense is left out.
    pub fn from_json(v: &Value) -> History {
        let mut h = History::default();
        for entry in v.as_array().into_iter().flatten() {
            let (Some(m), Some(values)) = (entry.get(0).and_then(Value::as_u64), entry.get(1).and_then(Value::as_object)) else {
                continue;
            };
            let values: BTreeMap<String, f32> = values.iter().filter_map(|(k, v)| Some((k.clone(), v.as_f64()? as f32))).collect();
            if h.minutes.back().is_none_or(|(last, _)| *last < m) {
                h.minutes.push_back((m, values));
            }
        }
        while h.minutes.len() > KEEP_MINUTES {
            h.minutes.pop_front();
        }
        h
    }
}

/// A series reduced to what an assistant can read: the lowest, the average, the highest (and when), and at most `points` averages over the period.
pub fn summarize(series: &[(u64, f32)], points: usize) -> Value {
    if series.is_empty() {
        return json!({"samples": 0});
    }
    let values = series.iter().map(|(_, v)| *v);
    let min = values.clone().fold(f32::MAX, f32::min);
    let max = values.clone().fold(f32::MIN, f32::max);
    let avg = values.sum::<f32>() / series.len() as f32;
    let peak_at = series.iter().max_by(|a, b| a.1.total_cmp(&b.1)).map(|(t, _)| *t);
    let per = series.len().div_ceil(points.max(1));
    let buckets: Vec<Value> = series
        .chunks(per)
        .map(|c| {
            json!([
                c[0].0,
                (c.iter().map(|(_, v)| v).sum::<f32>() / c.len() as f32 * 10.0).round() / 10.0
            ])
        })
        .collect();
    json!({"samples": series.len(), "min": min, "avg": (avg * 10.0).round() / 10.0, "max": max, "peakAt": peak_at, "points": buckets})
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(id: &str, v: f32) -> Vec<(String, f32)> {
        vec![(id.to_string(), v)]
    }

    #[test]
    fn a_minute_is_the_average_of_what_was_read_in_it() {
        let mut h = History::default();
        h.record(60, &r("cpu-temp", 40.0));
        h.record(90, &r("cpu-temp", 60.0));
        // not finished yet
        assert!(h.series("cpu-temp", 10).is_empty());
        h.record(125, &r("cpu-temp", 80.0));
        assert_eq!(h.series("cpu-temp", 10), vec![(60, 50.0)]);
    }

    #[test]
    fn only_the_last_minutes_asked_for_are_returned_and_old_ones_are_dropped() {
        let mut h = History::default();
        for i in 0..(KEEP_MINUTES as u64 + 50) {
            h.record(i * 60, &r("cpu-temp", i as f32));
        }
        h.record((KEEP_MINUTES as u64 + 60) * 60, &[]);
        assert_eq!(h.len(), KEEP_MINUTES);
        assert_eq!(h.series("cpu-temp", 5).len(), 5);
        assert_eq!(h.ids(), vec!["cpu-temp".to_string()]);
    }

    #[test]
    fn the_history_survives_the_file_and_a_damaged_one_is_harmless() {
        let mut h = History::default();
        for i in 0..5u64 {
            h.record(i * 60, &r("gpu0-power", 100.0 + i as f32));
        }
        h.record(10 * 60, &[]);
        let back = History::from_json(&h.to_json());
        assert_eq!(back.series("gpu0-power", 10), h.series("gpu0-power", 10));
        assert!(History::from_json(&json!("rubbish")).is_empty());
        assert!(History::from_json(&json!([[1], "x", [2, {"a": "b"}]])).len() <= 1);
    }

    #[test]
    fn a_summary_gives_the_extremes_and_a_few_points() {
        let series: Vec<(u64, f32)> = (0..100).map(|i| (i * 60, if i == 40 { 95.0 } else { 50.0 })).collect();
        let s = summarize(&series, 10);
        assert_eq!(s["max"], 95.0);
        assert_eq!(s["min"], 50.0);
        assert_eq!(s["peakAt"], 40 * 60);
        assert!(s["points"].as_array().unwrap().len() <= 10);
        assert_eq!(summarize(&[], 10)["samples"], 0);
    }

    #[test]
    fn only_the_main_readings_are_kept() {
        assert!(tracked("cpu-temp") && tracked("fan:board-fan2") && tracked("drive0-temp"));
        assert!(!tracked("cpu-thread3-load") && !tracked("board-vcore-volts"));
    }
}
