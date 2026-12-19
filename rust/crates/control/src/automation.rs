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

/// `a` at 0, `b` at 1, by channel; the result moves in steps of 8 so that a light is not told a new colour at every reading.
pub fn blend(a: [u8; 3], b: [u8; 3], t: f32) -> [u8; 3] {
    let t = t.clamp(0.0, 1.0);
    [0, 1, 2].map(|i| {
        let v = a[i] as f32 + (b[i] as f32 - a[i] as f32) * t;
        ((v / 8.0).round() * 8.0).clamp(0.0, 255.0) as u8
    })
}

/// A fan profile that is applied while a program runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rule {
    /// The program's file name, lower case (`cyberpunk2077.exe`).
    pub process: String,
    /// The profile (a built-in's key or the player's own name).
    pub profile: String,
}

/// The first rule whose program is running (names compared without case).
pub fn pick<'a>(rules: &'a [Rule], running: &[String]) -> Option<&'a Rule> {
    rules.iter().find(|r| running.iter().any(|p| p.eq_ignore_ascii_case(&r.process)))
}

/// A program name as it is kept: a file name, lower case, no folders, `.exe` added.
pub fn clean_process(s: &str) -> Option<String> {
    let name = s.trim().rsplit(['\\', '/']).next()?.trim().to_lowercase();
    let name = if name.ends_with(".exe") { name } else { format!("{name}.exe") };
    (name.len() > 4 && name.len() <= 80 && !name.contains(['"', '<', '>', '|', '*', '?', ':'])).then_some(name)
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
    fn a_follow_survives_the_file_and_nonsense_is_refused() {
        let f = follow();
        assert_eq!(Follow::from_json(&f.to_json()), Some(f.clone()));
        let mut bad = f.to_json();
        bad["high"] = json!(30);
        assert_eq!(Follow::from_json(&bad), None);
        assert_eq!(Follow::from_json(&json!({"sensor": "x"})), None);
    }

    #[test]
    fn the_first_rule_with_a_running_program_wins_without_regard_to_case() {
        let rules = vec![
            Rule {
                process: "blender.exe".into(),
                profile: "performance".into(),
            },
            Rule {
                process: "game.exe".into(),
                profile: "balanced".into(),
            },
        ];
        let running = vec!["Explorer.EXE".to_string(), "GAME.exe".to_string()];
        assert_eq!(pick(&rules, &running).map(|r| r.profile.as_str()), Some("balanced"));
        assert!(pick(&rules, &["notepad.exe".to_string()]).is_none());
        assert!(pick(&[], &running).is_none());
    }

    #[test]
    fn a_program_name_is_cleaned_and_odd_ones_are_refused() {
        assert_eq!(clean_process(" C:\\Games\\Doom.EXE ").as_deref(), Some("doom.exe"));
        assert_eq!(clean_process("blender").as_deref(), Some("blender.exe"));
        assert_eq!(clean_process(""), None);
        assert_eq!(clean_process("a|b"), None);
    }
}
