// Copyright (C) 2026 the Nordath Control contributors (AUTHORS.md). SPDX-License-Identifier: GPL-3.0-only
//! Two slow questions that Windows answers once an hour: how healthy each drive is (wear, errors, its own verdict), and what starts with the PC.
//! This is the pure part: reading Windows' answer and judging it, tested everywhere.

use serde_json::{json, Value};

#[derive(Clone, Debug, PartialEq)]
pub struct DriveHealth {
    pub name: String,
    /// `SSD`, `HDD` or empty when Windows does not say.
    pub kind: String,
    /// Windows' own word: `Healthy`, `Warning`, `Unhealthy`.
    pub health: String,
    /// Percent of the drive's life used (an SSD), when it tells.
    pub wear: Option<u8>,
    pub hours: Option<u64>,
    /// Read and write errors the drive could not correct.
    pub errors: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Ok,
    Warn,
    Fail,
}

impl Tone {
    pub fn name(self) -> &'static str {
        match self {
            Tone::Ok => "ok",
            Tone::Warn => "warn",
            Tone::Fail => "fail",
        }
    }
}

pub const WEAR_NOTICE: u8 = 70;
pub const WEAR_WARN: u8 = 90;

impl DriveHealth {
    /// What to tell about the drive: how bad it is, and in a sentence why (and what to do).
    pub fn verdict(&self) -> (Tone, String) {
        let h = self.health.to_ascii_lowercase();
        if h == "unhealthy" {
            return (
                Tone::Fail,
                "Windows says this drive is failing. Back up what is on it now and plan to replace it.".into(),
            );
        }
        if self.wear.is_some_and(|w| w >= WEAR_WARN) {
            return (
                Tone::Fail,
                format!(
                    "{}% of the drive's life is used. Back it up and plan to replace it.",
                    self.wear.unwrap_or(0)
                ),
            );
        }
        if h == "warning" {
            return (
                Tone::Warn,
                "Windows reports a warning on this drive. Back up what matters and look at it with the maker's tool.".into(),
            );
        }
        if self.errors > 0 {
            return (
                Tone::Warn,
                format!(
                    "{} errors the drive could not correct. A few can be harmless; if the number grows, back up and replace it.",
                    self.errors
                ),
            );
        }
        if self.wear.is_some_and(|w| w >= WEAR_NOTICE) {
            return (
                Tone::Warn,
                format!("{}% of the drive's life is used. It works; keep a backup.", self.wear.unwrap_or(0)),
            );
        }
        let mut text = String::from("Healthy");
        if let Some(w) = self.wear {
            text += &format!(", {w}% of its life used");
        }
        if let Some(hours) = self.hours {
            text += &format!(", on for {} days", hours / 24);
        }
        text.push('.');
        (Tone::Ok, text)
    }

    pub fn to_json(&self) -> Value {
        let (tone, text) = self.verdict();
        json!({"name": self.name, "kind": self.kind, "health": self.health, "wear": self.wear, "hours": self.hours, "errors": self.errors, "tone": tone.name(), "text": text})
    }
}

/// A program that starts with Windows.
#[derive(Clone, Debug, PartialEq)]
pub struct Startup {
    pub name: String,
    pub command: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reports {
    pub drives: Vec<DriveHealth>,
    pub startup: Vec<Startup>,
    /// Seconds since Windows started.
    pub uptime: Option<u64>,
}

/// PowerShell prints one object as an object and several as an array: both are read as a list.
fn list(v: Option<&Value>) -> Vec<&Value> {
    match v {
        Some(Value::Array(a)) => a.iter().collect(),
        Some(o @ Value::Object(_)) => vec![o],
        _ => Vec::new(),
    }
}

fn text(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).unwrap_or("").trim().to_string()
}

fn number(v: &Value, k: &str) -> Option<u64> {
    let n = v.get(k)?;
    n.as_u64()
        .or_else(|| n.as_f64().filter(|f| f.is_finite() && *f >= 0.0).map(|f| f as u64))
}

impl Reports {
    /// Reads what the PowerShell script of the Windows backend prints (`{"drives": [...], "startup": [...], "uptime": seconds}`).
    pub fn from_json(v: &Value) -> Reports {
        let drives = list(v.get("drives"))
            .into_iter()
            .filter_map(|d| {
                let name = text(d, "name");
                (!name.is_empty()).then(|| DriveHealth {
                    name,
                    kind: match text(d, "media").to_ascii_uppercase().as_str() {
                        "SSD" => "SSD".into(),
                        "HDD" => "HDD".into(),
                        _ => String::new(),
                    },
                    health: text(d, "health"),
                    wear: number(d, "wear").map(|w| w.min(100) as u8),
                    hours: number(d, "hours"),
                    errors: number(d, "readErrors").unwrap_or(0) + number(d, "writeErrors").unwrap_or(0),
                })
            })
            .collect();
        let mut startup: Vec<Startup> = list(v.get("startup"))
            .into_iter()
            .filter_map(|s| {
                let name = text(s, "name");
                (!name.is_empty()).then(|| Startup {
                    name,
                    command: text(s, "command"),
                })
            })
            .collect();
        startup.sort_by_key(|s| s.name.to_lowercase());
        startup.dedup_by(|a, b| a.name.eq_ignore_ascii_case(&b.name) && a.command == b.command);
        Reports {
            drives,
            startup,
            uptime: number(v, "uptime"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drive(health: &str, wear: Option<u8>, errors: u64) -> DriveHealth {
        DriveHealth {
            name: "Disk".into(),
            kind: "SSD".into(),
            health: health.into(),
            wear,
            hours: Some(4800),
            errors,
        }
    }

    #[test]
    fn a_drive_is_judged_by_windows_word_then_by_wear_then_by_errors() {
        assert_eq!(drive("Healthy", Some(3), 0).verdict().0, Tone::Ok);
        assert!(drive("Healthy", Some(3), 0).verdict().1.contains("200 days"));
        assert_eq!(drive("Unhealthy", Some(3), 0).verdict().0, Tone::Fail);
        assert_eq!(drive("Warning", None, 0).verdict().0, Tone::Warn);
        assert_eq!(drive("Healthy", Some(75), 0).verdict().0, Tone::Warn);
        assert_eq!(drive("Healthy", Some(95), 0).verdict().0, Tone::Fail);
        assert_eq!(drive("Healthy", None, 4).verdict().0, Tone::Warn);
        // a drive that says nothing is not blamed
        assert_eq!(drive("", None, 0).verdict().0, Tone::Ok);
    }

    #[test]
    fn what_powershell_prints_is_read_for_one_object_or_many_and_for_missing_fields() {
        let one = json!({
            "drives": {"name": "Samsung 990", "media": "SSD", "health": "Healthy", "wear": 4, "hours": 1200, "readErrors": null, "writeErrors": 2},
            "startup": [{"name": "Steam", "command": "steam.exe -silent"}, {"name": "steam", "command": "steam.exe -silent"}, {"name": "", "command": "x"}],
            "uptime": 3600.7
        });
        let r = Reports::from_json(&one);
        assert_eq!(r.drives.len(), 1);
        assert_eq!(
            (r.drives[0].wear, r.drives[0].errors, r.drives[0].kind.as_str()),
            (Some(4), 2, "SSD")
        );
        assert_eq!(r.startup.len(), 1);
        assert_eq!(r.uptime, Some(3600));
        let none = Reports::from_json(&json!({"drives": null, "startup": "nonsense"}));
        assert_eq!(none, Reports::default());
        // wear above 100 is held at 100
        assert_eq!(
            Reports::from_json(&json!({"drives": [{"name": "d", "wear": 250}]})).drives[0].wear,
            Some(100)
        );
    }
}
