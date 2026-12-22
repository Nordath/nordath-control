// Copyright (C) 2026 the Nordath Control contributors (AUTHORS.md). SPDX-License-Identifier: GPL-3.0-only
//! Warnings: what is dangerous, when to tell the player, and what the tray's tooltip says. Pure; `hub.rs` feeds it the readings and `winapi.rs` shows the result.

use crate::hardware::{Fan, Kind, Sensor};
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// A temperature this high is dangerous for the part, whatever it is doing.
pub const CPU_DANGER: f32 = 90.0;
pub const GPU_DANGER: f32 = 88.0;
/// A warning is repeated this often while the danger lasts.
const REPEAT: Duration = Duration::from_secs(600);
/// How far it has to fall back before the danger is over (so that it does not flap at the limit).
const CLEAR_BY: f32 = 5.0;

/// A part that slows itself down when it is too hot: its name, its temperature, load and clock, and the temperature from which a slow clock under load
/// is taken for throttling (not for power saving).
const THROTTLE: [(&str, &str, &str, &str, f32); 2] = [
    ("The processor", "cpu-temp", "cpu-load", "cpu-clock-max", 85.0),
    ("The graphics card", "gpu0-temp", "gpu0-load", "gpu0-clock", 80.0),
];
/// Under this much load a slow clock is only the part saving power.
const THROTTLE_LOAD: f32 = 70.0;
/// A clock under this share of the fastest seen is slowed down.
const THROTTLE_CLOCK: f32 = 0.85;

#[derive(Clone, Debug, PartialEq)]
pub struct Alert {
    pub title: String,
    pub text: String,
}

/// What a fan's reading says about its health.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Health {
    /// Asked to turn, reads no speed at all.
    Stalled,
    /// Turns, but well under what it did in the benchmark at that speed.
    Weak,
}

impl Health {
    pub fn key(self) -> &'static str {
        match self {
            Health::Stalled => "stalled",
            Health::Weak => "weak",
        }
    }
}

#[derive(Default)]
pub struct Alerter {
    active: HashMap<String, Instant>,
    /// The fastest clock seen for each part (by the clock's sensor id).
    peak: HashMap<String, f32>,
}

impl Alerter {
    /// Whether any danger is on now (the lights can flash red while it lasts).
    pub fn any_active(&self) -> bool {
        !self.active.is_empty()
    }

    /// One check: `value` reaching `limit` raises the alert (once, then again after ten minutes while it lasts); falling to `clear` ends it.
    fn check(&mut self, now: Instant, key: &str, value: f32, limit: f32, clear: f32, alert: impl FnOnce() -> Alert) -> Option<Alert> {
        if value >= limit {
            let due = self.active.get(key).is_none_or(|t| now.duration_since(*t) >= REPEAT);
            if due {
                self.active.insert(key.to_string(), now);
                return Some(alert());
            }
        } else if value <= clear {
            self.active.remove(key);
        }
        None
    }

    /// The alerts to show now: temperatures that are dangerous, fans that are not turning.
    pub fn update(&mut self, now: Instant, sensors: &[Sensor], fans: &[Fan], health: &HashMap<String, Health>) -> Vec<Alert> {
        let mut out = Vec::new();
        for s in sensors.iter().filter(|s| s.kind == Kind::Temp) {
            let (name, limit) = if s.id == "cpu-temp" {
                ("The processor".to_string(), CPU_DANGER)
            } else if s.id.starts_with("gpu") && s.id.ends_with("-temp") && !s.id.contains("memory") {
                ("The graphics card".to_string(), GPU_DANGER)
            } else {
                continue;
            };
            let text = format!(
                "{name} is at {:.0}\u{b0}C. Close what is heavy, and check that the fans turn.",
                s.value
            );
            out.extend(self.check(now, &s.id, s.value, limit, limit - CLEAR_BY, || Alert {
                title: "Nordath Control: dangerous temperature".into(),
                text,
            }));
        }
        for (name, temp, load, clock, temp_min) in THROTTLE {
            let find = |id: &str| sensors.iter().find(|s| s.id == id).map(|s| s.value);
            let (Some(t), Some(l), Some(c)) = (find(temp), find(load), find(clock)) else {
                continue;
            };
            let peak = self.peak.entry(clock.to_string()).or_insert(c);
            *peak = peak.max(c);
            let slowed = t >= temp_min && l >= THROTTLE_LOAD && c < *peak * THROTTLE_CLOCK;
            let text = format!(
                "{name} is slowing itself down to cool off ({t:.0}\u{b0}C, {c:.0} MHz instead of {:.0}). Work stays slow until the heat is dealt with: check the fans and the dust.",
                *peak
            );
            out.extend(
                self.check(now, &format!("throttle-{clock}"), f32::from(u8::from(slowed)), 1.0, 0.0, || Alert {
                    title: "Nordath Control: a part is throttling".into(),
                    text,
                }),
            );
        }
        for f in fans {
            let bad = health.get(&f.id).copied();
            let key = format!("fan-{}", f.id);
            let value = if bad == Some(Health::Stalled) { 1.0 } else { 0.0 };
            let text = format!("{} was asked to turn and reads no speed. It may be blocked or unplugged.", f.name);
            out.extend(self.check(now, &key, value, 1.0, 0.0, || Alert {
                title: "Nordath Control: a fan is not turning".into(),
                text,
            }));
        }
        out
    }
}

/// The tray's tooltip: the readings that matter, and a warning in front when one is dangerous. At most 127 characters (what Windows keeps).
pub fn tooltip(sensors: &[Sensor]) -> String {
    let find = |id: &str| sensors.iter().find(|s| s.id == id).map(|s| s.value);
    let (cpu, gpu) = (find("cpu-temp"), find("gpu0-temp"));
    let mut parts = vec!["Nordath Control".to_string()];
    let danger = cpu.is_some_and(|t| t >= CPU_DANGER) || gpu.is_some_and(|t| t >= GPU_DANGER);
    if danger {
        parts.push("DANGER".into());
    }
    if let Some(t) = cpu {
        parts.push(format!("CPU {t:.0}\u{b0}C"));
    }
    if let Some(t) = gpu {
        parts.push(format!("GPU {t:.0}\u{b0}C"));
    }
    parts.join(" \u{b7} ").chars().take(120).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hardware::Zone;

    fn temp(id: &str, value: f32) -> Sensor {
        Sensor {
            id: id.into(),
            name: "Temperature".into(),
            group: "CPU".into(),
            kind: Kind::Temp,
            value,
        }
    }

    fn fan(id: &str) -> Fan {
        Fan {
            id: id.into(),
            name: "Rear fan".into(),
            zone: Zone::Case,
            pump: false,
            rpm: Some(0),
            percent: None,
            controllable: true,
            floor: 20,
        }
    }

    #[test]
    fn a_dangerous_temperature_warns_once_and_again_only_after_a_long_while() {
        let mut a = Alerter::default();
        let t0 = Instant::now();
        let none = HashMap::new();
        assert!(a.update(t0, &[temp("cpu-temp", 80.0)], &[], &none).is_empty());
        let first = a.update(t0, &[temp("cpu-temp", 91.0)], &[], &none);
        assert_eq!(first.len(), 1);
        assert!(first[0].text.contains("91"));
        // still hot a minute later: no second warning
        assert!(a
            .update(t0 + Duration::from_secs(60), &[temp("cpu-temp", 92.0)], &[], &none)
            .is_empty());
        // ten minutes later, still hot
        assert_eq!(
            a.update(t0 + Duration::from_secs(601), &[temp("cpu-temp", 92.0)], &[], &none).len(),
            1
        );
    }

    #[test]
    fn it_has_to_cool_down_for_a_new_warning() {
        let mut a = Alerter::default();
        let t0 = Instant::now();
        let none = HashMap::new();
        assert_eq!(a.update(t0, &[temp("cpu-temp", 91.0)], &[], &none).len(), 1);
        // 87: not clear of the limit yet, so no new warning when it climbs again
        a.update(t0, &[temp("cpu-temp", 87.0)], &[], &none);
        assert!(a.update(t0, &[temp("cpu-temp", 91.0)], &[], &none).is_empty());
        // 80: over; the next time it is a new warning
        a.update(t0, &[temp("cpu-temp", 80.0)], &[], &none);
        assert_eq!(a.update(t0, &[temp("cpu-temp", 91.0)], &[], &none).len(), 1);
    }

    #[test]
    fn the_card_has_its_own_limit_and_its_memory_is_not_judged_by_it() {
        let mut a = Alerter::default();
        let none = HashMap::new();
        let now = Instant::now();
        assert_eq!(a.update(now, &[temp("gpu0-temp", 89.0)], &[], &none).len(), 1);
        assert!(a.update(now, &[temp("gpu0-memory-temp", 95.0)], &[], &none).is_empty());
        assert!(a.update(now, &[temp("board-vrm-temp", 99.0)], &[], &none).is_empty());
    }

    fn reading(id: &str, kind: Kind, value: f32) -> Sensor {
        Sensor {
            id: id.into(),
            name: id.into(),
            group: "x".into(),
            kind,
            value,
        }
    }

    #[test]
    fn a_hot_part_under_load_that_slows_down_is_throttling_and_an_idle_one_is_not() {
        let mut a = Alerter::default();
        let none = HashMap::new();
        let now = Instant::now();
        let cpu = |temp: f32, load: f32, mhz: f32| {
            vec![
                reading("cpu-temp", Kind::Temp, temp),
                reading("cpu-load", Kind::Load, load),
                reading("cpu-clock-max", Kind::Mhz, mhz),
            ]
        };
        // at full speed, hot and loaded: fine, and the speed is remembered
        assert!(a.update(now, &cpu(86.0, 95.0, 5200.0), &[], &none).is_empty());
        // the same heat and load with the clock fallen to 3800: throttling, said once
        let out = a.update(now, &cpu(88.0, 95.0, 3800.0), &[], &none);
        assert_eq!(out.len(), 1, "{out:?}");
        assert!(out[0].text.contains("The processor") && out[0].text.contains("3800"));
        assert!(a.update(now, &cpu(88.0, 95.0, 3700.0), &[], &none).is_empty());
        // cool, or idle: a slow clock is only power saving
        let mut b = Alerter::default();
        b.update(now, &cpu(60.0, 95.0, 5200.0), &[], &none);
        assert!(b.update(now, &cpu(70.0, 95.0, 3000.0), &[], &none).is_empty());
        assert!(b.update(now, &cpu(88.0, 10.0, 800.0), &[], &none).is_empty());
    }

    #[test]
    fn a_stalled_fan_warns() {
        let mut a = Alerter::default();
        let health = HashMap::from([("rear".to_string(), Health::Stalled)]);
        let out = a.update(Instant::now(), &[], &[fan("rear")], &health);
        assert_eq!(out.len(), 1);
        assert!(out[0].text.contains("Rear fan"));
        // a weak one is shown on the page but is not an alarm
        let weak = HashMap::from([("rear".to_string(), Health::Weak)]);
        assert!(Alerter::default().update(Instant::now(), &[], &[fan("rear")], &weak).is_empty());
    }

    #[test]
    fn the_tooltip_says_the_readings_and_warns_when_it_is_dangerous() {
        let calm = tooltip(&[temp("cpu-temp", 54.0), temp("gpu0-temp", 61.0)]);
        assert_eq!(calm, "Nordath Control \u{b7} CPU 54\u{b0}C \u{b7} GPU 61\u{b0}C");
        assert!(tooltip(&[temp("cpu-temp", 93.0)]).contains("DANGER"));
        assert_eq!(tooltip(&[]), "Nordath Control");
        assert!(tooltip(&[temp("cpu-temp", 54.0)]).chars().count() < 128);
    }
}
