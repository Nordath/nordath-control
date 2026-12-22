// Copyright (C) 2026 the Nordath Control contributors (AUTHORS.md). SPDX-License-Identifier: GPL-3.0-only
//! What Nordath Control does by itself with the player's choices, as pure rules (tested everywhere): lights that follow a temperature, and fan profiles that
//! change when a program is running.

use crate::hardware::Light;
use serde_json::{json, Value};

/// Lights that take a colour from a sensor: `cool` at or under `low`, `hot` at or over `high`, a blend between.
#[derive(Clone, Debug, PartialEq)]
pub struct Follow {
    pub sensor: String,
    pub low: f32,
    pub high: f32,
    pub cool: [u8; 3],
    pub hot: [u8; 3],
}

impl Follow {
    pub fn color(&self, value: f32) -> [u8; 3] {
        blend(self.cool, self.hot, (value - self.low) / (self.high - self.low).max(1.0))
    }

    pub fn to_json(&self) -> Value {
        json!({"sensor": self.sensor, "low": self.low, "high": self.high, "cool": self.cool, "hot": self.hot})
    }

    pub fn from_json(v: &Value) -> Option<Follow> {
        let color = |k: &str| -> Option<[u8; 3]> {
            let a = v.get(k)?.as_array()?;
            (a.len() == 3).then(|| [0, 1, 2].map(|i| a[i].as_u64().unwrap_or(0).min(255) as u8))
        };
        let (low, high) = (v.get("low")?.as_f64()? as f32, v.get("high")?.as_f64()? as f32);
        (low.is_finite() && high.is_finite() && high > low).then_some(())?;
        Some(Follow {
            sensor: v.get("sensor")?.as_str()?.to_string(),
            low,
            high,
            cool: color("cool")?,
            hot: color("hot")?,
        })
    }
}

/// A ready-made rule to pick for a light.
pub struct Preset {
    pub id: &'static str,
    pub name: &'static str,
    pub follow: Follow,
}

fn preset(id: &'static str, name: &'static str, sensor: &str, range: (f32, f32), cool: [u8; 3], hot: [u8; 3]) -> Preset {
    Preset {
        id,
        name,
        follow: Follow {
            sensor: sensor.into(),
            low: range.0,
            high: range.1,
            cool,
            hot,
        },
    }
}

pub fn presets() -> Vec<Preset> {
    vec![
        preset(
            "ice-fire",
            "Ice to fire (processor)",
            "cpu-temp",
            (40.0, 80.0),
            [0, 80, 255],
            [255, 0, 0],
        ),
        preset(
            "calm",
            "Calm green to amber (processor)",
            "cpu-temp",
            (35.0, 75.0),
            [0, 200, 80],
            [255, 160, 0],
        ),
        preset(
            "card",
            "Blue to magenta (graphics card)",
            "gpu0-temp",
            (40.0, 85.0),
            [0, 80, 255],
            [255, 0, 160],
        ),
        preset(
            "white-red",
            "White to red (processor)",
            "cpu-temp",
            (40.0, 85.0),
            [255, 255, 255],
            [255, 0, 0],
        ),
    ]
}

/// The rule a light follows: the preset the player chose for it, none when it is left out (`off`), or the general rule.
pub fn follow_of_zone(choice: Option<&str>, general: Option<&Follow>) -> Option<Follow> {
    match choice {
        Some("off") => None,
        Some(id) => presets()
            .into_iter()
            .find(|p| p.id == id)
            .map(|p| p.follow)
            .or_else(|| general.cloned()),
        None => general.cloned(),
    }
}

/// `a` at 0, `b` at 1, by channel; the result moves in steps of 8 so that a light is not told a new colour at every reading.
pub fn blend(a: [u8; 3], b: [u8; 3], t: f32) -> [u8; 3] {
    let t = t.clamp(0.0, 1.0);
    [0, 1, 2].map(|i| {
        let v = a[i] as f32 + (b[i] as f32 - a[i] as f32) * t;
        ((v / 8.0).round() * 8.0).clamp(0.0, 255.0) as u8
    })
}

/// What a scene keeps: every light, and the fan profile if the player chose one with it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Scene {
    pub lights: Vec<(String, Light)>,
    pub profile: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn follow() -> Follow {
        Follow {
            sensor: "cpu-temp".into(),
            low: 40.0,
            high: 80.0,
            cool: [0, 0, 255],
            hot: [255, 0, 0],
        }
    }

    #[test]
    fn the_colour_runs_from_cool_to_hot_and_stays_at_the_ends() {
        let f = follow();
        assert_eq!(f.color(20.0), [0, 0, 255]);
        assert_eq!(f.color(95.0), [255, 0, 0]);
        assert_eq!(f.color(60.0), [128, 0, 128]);
    }

    #[test]
    fn a_small_change_of_temperature_does_not_change_the_colour() {
        let f = follow();
        assert_eq!(f.color(60.0), f.color(60.2));
    }

    #[test]
    fn a_light_follows_its_own_preset_or_nothing_or_the_general_rule() {
        let general = follow();
        assert_eq!(follow_of_zone(None, Some(&general)), Some(general.clone()));
        assert_eq!(follow_of_zone(Some("off"), Some(&general)), None);
        assert_eq!(follow_of_zone(Some("card"), Some(&general)).unwrap().sensor, "gpu0-temp");
        // a preset that is gone falls back to the general rule
        assert_eq!(follow_of_zone(Some("gone"), Some(&general)), Some(general));
        // every preset is a usable rule with its own id
        let all = presets();
        assert!(all.iter().all(|p| Follow::from_json(&p.follow.to_json()).is_some()));
        let ids: std::collections::BTreeSet<&str> = all.iter().map(|p| p.id).collect();
        assert_eq!(ids.len(), all.len());
    }

    #[test]
    fn a_follow_survives_the_file_and_nonsense_is_refused() {
        let f = follow();
        assert_eq!(Follow::from_json(&f.to_json()), Some(f.clone()));
        let mut bad = f.to_json();
        bad["high"] = json!(30);
        assert_eq!(Follow::from_json(&bad), None);
        assert_eq!(Follow::from_json(&json!({"sensor": "x"})), None);
    }
}
