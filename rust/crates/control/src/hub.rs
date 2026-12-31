// Copyright (C) 2026 the Nordath Control contributors (AUTHORS.md). SPDX-License-Identifier: GPL-3.0-only
//! The hub: a thread that reads the hardware every second or so, keeps what the player chose (the speed of each fan, the colour of each light),
//! and makes the hardware match. The window only reads a [`Snapshot`] and writes choices; the control goes on while the window is hidden in the
//! tray, which is the whole point of a fan curve.

use crate::alerts::{self, Alerter, Health};
use crate::automation::{Follow, Scene};
use crate::hardware::smart::{self, Calibration, Controller, GpuCooling, Run};
use crate::hardware::{Effect, Fan, Hardware, Kind, Light, LightZone, Sensor, Zone};
use crate::history::{self, History};
use crate::maintenance::Maintenance;
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How often the hardware is read.
/// The version of the notice the player accepts (use at your own risk, no warranty). Raise it when the text changes, so that it is asked again.
pub const TERMS_VERSION: u32 = 1;
/// The notice: asked on the first start, and always in the small window that opens with the program. The page reads it from here too.
pub const NOTICE: [&str; 4] = [
    "Nordath Control reads your PC's sensors and can change fan speeds, lights, screen brightness and USB devices. Changing how hardware runs always carries some risk.",
    "It is provided as it is, with no warranty of any kind, and you use it at your own risk.",
    "To the fullest extent the law allows, Nordath and the people who make Nordath Control are not responsible for any damage, loss of data, hardware failure, lost warranty or other loss that comes from using it. That includes a bug, a wrong reading, or a setting chosen by you or by an assistant you connected through MCP.",
    "It is not professional advice, and its maintenance insights are estimates from past readings. This notice does not take away any right that the law does not let you give up.",
];
/// The most fans the player can say are on a header (a splitter takes a handful).
pub const MAX_FANS: u64 = 8;
const TICK: Duration = Duration::from_millis(1500);
/// How many readings are kept for the little graphs.
const HISTORY: usize = 80;
/// At this temperature, whatever was chosen, a fan goes to full speed.
pub const HOT: f32 = 85.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// The device's own curve.
    Auto,
    Fixed,
    Curve,
    /// Nordath Control's own algorithm: as quiet as the PC allows (see `hardware/smart.rs`).
    Smart,
}

impl Mode {
    pub const ALL: [Mode; 4] = [Mode::Auto, Mode::Fixed, Mode::Curve, Mode::Smart];

    pub fn label(self) -> &'static str {
        match self {
            Mode::Auto => "Auto",
            Mode::Fixed => "Fixed",
            Mode::Curve => "Curve",
            Mode::Smart => "Smart",
        }
    }

    fn key(self) -> &'static str {
        match self {
            Mode::Auto => "auto",
            Mode::Fixed => "fixed",
            Mode::Curve => "curve",
            Mode::Smart => "smart",
        }
    }
}

/// What the player chose for one fan.
#[derive(Clone, Debug, PartialEq)]
pub struct FanSetting {
    pub mode: Mode,
    pub fixed: u8,
    /// The temperature the curve follows (a sensor's id); None picks the one that fits the fan.
    pub source: Option<String>,
    /// `(degrees, percent)`, from cold to hot.
    pub curve: Vec<(f32, u8)>,
    /// The id of another fan whose choice this one copies (several fans on one curve); the fan's own floor still holds.
    pub follow: Option<String>,
}

impl Default for FanSetting {
    fn default() -> Self {
        FanSetting {
            mode: Mode::Auto,
            fixed: 50,
            source: None,
            curve: default_curve(),
            follow: None,
        }
    }
}

impl FanSetting {
    pub fn to_json(&self) -> Value {
        json!({"mode": self.mode.key(), "fixed": self.fixed, "source": self.source,
               "follow": self.follow,
               "curve": self.curve.iter().map(|(t, p)| json!([t, p])).collect::<Vec<_>>()})
    }

    /// Reads what `to_json` wrote; whatever does not make sense is left out, so an edited file or a wrong request never does harm.
    pub fn from_json(f: &Value) -> FanSetting {
        let mode = Mode::ALL
            .into_iter()
            .find(|m| Some(m.key()) == f.get("mode").and_then(Value::as_str));
        let mut curve: Vec<(f32, u8)> = f
            .get("curve")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|p| Some((p.get(0)?.as_f64()? as f32, p.get(1)?.as_u64()?.min(100) as u8)))
                    .collect()
            })
            .unwrap_or_default();
        curve.sort_by(|a, b| a.0.total_cmp(&b.0));
        curve.dedup_by(|a, b| (a.0 - b.0).abs() < 0.5);
        if curve.len() < 2 || curve.len() > 12 {
            curve = default_curve();
        }
        FanSetting {
            mode: mode.unwrap_or(Mode::Auto),
            fixed: f.get("fixed").and_then(Value::as_u64).unwrap_or(50).min(100) as u8,
            source: f.get("source").and_then(Value::as_str).map(str::to_string),
            curve,
            follow: f
                .get("follow")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_string),
        }
    }
}

pub fn light_to_json(l: &Light) -> Value {
    json!({"effect": l.effect.key(), "color": l.color, "color2": l.color2, "brightness": l.brightness})
}

pub fn light_from_json(l: &Value) -> Option<Light> {
    let rgb = |c: &Value| {
        let c = c.as_array()?;
        Some([
            c.first()?.as_u64()?.min(255) as u8,
            c.get(1)?.as_u64()?.min(255) as u8,
            c.get(2)?.as_u64()?.min(255) as u8,
        ])
    };
    let color = l.get("color").and_then(rgb)?;
    let effect = l.get("effect").and_then(Value::as_str).and_then(Effect::from_key)?;
    let brightness = l.get("brightness").and_then(Value::as_u64).unwrap_or(80).min(100) as u8;
    let color2 = l.get("color2").and_then(rgb).unwrap_or([0; 3]);
    Some(Light {
        effect,
        color,
        color2,
        brightness,
    })
}

pub fn default_curve() -> Vec<(f32, u8)> {
    vec![(30.0, 30), (50.0, 40), (65.0, 60), (75.0, 85), (85.0, 100)]
}

/// The speed a curve gives at `temp`: a straight line between its points, flat before the first and after the last.
pub fn curve_percent(curve: &[(f32, u8)], temp: f32) -> u8 {
    let (Some(first), Some(last)) = (curve.first(), curve.last()) else {
        return 100;
    };
    if temp <= first.0 {
        return first.1;
    }
    if temp >= last.0 {
        return last.1;
    }
    for w in curve.windows(2) {
        let ((t0, p0), (t1, p1)) = (w[0], w[1]);
        if temp <= t1 {
            let f = if t1 > t0 { (temp - t0) / (t1 - t0) } else { 1.0 };
            return (p0 as f32 + (p1 as f32 - p0 as f32) * f).round() as u8;
        }
    }
    last.1
}

/// The temperature sensor that fits a fan best: the card's for a card's fans, the liquid's for a cooler, else the processor's.
pub fn default_source<'a>(fan: &Fan, sensors: &'a [Sensor]) -> Option<&'a Sensor> {
    let temps: Vec<&Sensor> = sensors.iter().filter(|s| s.kind == Kind::Temp).collect();
    let prefer = match fan.zone {
        Zone::Gpu => "gpu",
        Zone::Cooler => "liquid",
        Zone::Case => "cpu",
    };
    temps.iter().find(|s| s.id.starts_with(prefer)).or(temps.first()).copied()
}

/// The speed to ask of a fan, or None to leave it to the device. Never under the fan's floor, and full speed when it is hot. A curve whose
/// temperature cannot be read hands the fan back to the device rather than guess.
pub fn target(setting: &FanSetting, fan: &Fan, sensors: &[Sensor]) -> Option<u8> {
    match setting.mode {
        Mode::Auto => None,
        Mode::Fixed if default_source(fan, sensors).is_some_and(|s| s.value >= HOT) => Some(100),
        Mode::Fixed => Some(setting.fixed.clamp(fan.floor, 100)),
        // the algorithm drives the case and cooler fans (see `smart_target`); a card's fans have no model, so they follow the usual curve
        Mode::Smart if fan.zone != Zone::Gpu => None,
        Mode::Smart | Mode::Curve => {
            let curve = if setting.mode == Mode::Smart {
                default_curve()
            } else {
                setting.curve.clone()
            };
            let setting = &FanSetting { curve, ..setting.clone() };
            let source = setting
                .source
                .as_deref()
                .and_then(|id| sensors.iter().find(|s| s.id == id))
                .or_else(|| default_source(fan, sensors))?;
            let p = curve_percent(&setting.curve, source.value).max(fan.floor);
            Some(if source.value >= HOT { 100 } else { p.min(100) })
        }
    }
}

/// What a fan is really asked to do: its own choice, or the choice of the fan it follows (one step, never a chain, so that a loop cannot happen).
/// A curve that follows another fan keeps the temperature that fan's would have used.
pub fn effective(settings: &HashMap<String, FanSetting>, fans: &[Fan], sensors: &[Sensor], id: &str) -> Option<FanSetting> {
    let own = settings.get(id)?;
    let Some(leader_id) = own.follow.as_deref().filter(|l| *l != id) else {
        return Some(own.clone());
    };
    let (Some(leader), Some(leader_fan)) = (settings.get(leader_id), fans.iter().find(|f| f.id == leader_id)) else {
        return Some(FanSetting {
            follow: None,
            ..own.clone()
        });
    };
    let mut copy = FanSetting {
        follow: None,
        ..leader.clone()
    };
    if copy.mode == Mode::Curve && copy.source.is_none() {
        copy.source = default_source(leader_fan, sensors).map(|s| s.id.clone());
    }
    Some(copy)
}

/// The profiles that come with Nordath Control: `(key, name)`.
pub const PROFILES: [(&str, &str); 7] = [
    ("smart", "Smart"),
    ("auto", "Auto"),
    ("super silent", "Super Silent"),
    ("silent", "Silent"),
    ("balanced", "Balanced"),
    ("performance", "Performance"),
    ("fixed", "Fixed"),
];

/// The speed in a `fixed:<percent>` profile, the one speed for every fan (`fixed` alone is 50%). The speed is part of the name, so a scene
/// or a restart brings the same one back.
fn fixed_profile(key: &str) -> Option<u8> {
    match key.strip_prefix("fixed")? {
        "" => Some(FanSetting::default().fixed),
        rest => rest.strip_prefix(':')?.parse().ok().filter(|p| *p <= 100),
    }
}

/// The settings a built-in profile gives to every fan Nordath Control can drive. Auto hands them all back to their devices.
/// Fixed gives every fan one speed and leaves a pump to its device: a speed that suits the fans could starve it.
/// Super Silent keeps every fan at its minimum until the processor nears 80 degrees. Everything follows the processor, a cooler too (its liquid
/// is far too hot long before it reads 80), but the graphics card: Smart lets its fans stop while it is cool, which a curve cannot.
pub fn builtin_profile(key: &str, fans: &[Fan]) -> Option<HashMap<String, FanSetting>> {
    let fixed = fixed_profile(key);
    let curve: Vec<(f32, u8)> = match key {
        "auto" | "smart" => Vec::new(),
        _ if fixed.is_some() => Vec::new(),
        "super silent" => vec![(70.0, 0), (80.0, 50), (85.0, 100)],
        "silent" => vec![(30.0, 20), (50.0, 30), (65.0, 45), (75.0, 65), (85.0, 100)],
        "balanced" => default_curve(),
        "performance" => vec![(30.0, 40), (45.0, 60), (60.0, 80), (70.0, 100)],
        _ => return None,
    };
    Some(
        fans.iter()
            .filter(|f| f.controllable)
            .map(|f| {
                let quietest = key == "super silent";
                let setting = if key == "smart" || (quietest && f.zone == Zone::Gpu) {
                    FanSetting {
                        mode: Mode::Smart,
                        ..FanSetting::default()
                    }
                } else if let Some(percent) = fixed.filter(|_| !f.pump) {
                    FanSetting {
                        mode: Mode::Fixed,
                        fixed: percent,
                        ..FanSetting::default()
                    }
                } else if curve.is_empty() {
                    FanSetting::default()
                } else {
                    FanSetting {
                        mode: Mode::Curve,
                        curve: curve.clone(),
                        source: quietest.then(|| "cpu-temp".to_string()),
                        ..FanSetting::default()
                    }
                };
                (f.id.clone(), setting)
            })
            .collect(),
    )
}

/// A benchmark that was made, kept so that a later one can be compared with it.
#[derive(Clone, Debug, PartialEq)]
pub struct BenchRun {
    pub cal: Calibration,
    /// How many fans were placed in the case layout at the time (a change of layout explains a change of cooling).
    pub placed: usize,
}

/// How many benchmarks are kept.
const KEEP_RUNS: usize = 8;

/// Everything the player chose.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Settings {
    pub fans: HashMap<String, FanSetting>,
    /// The choice for each light, and under `EVERY` the one for all of them.
    pub lights: HashMap<String, Light>,
    /// Every light has the choice under `EVERY`, whatever its own is (kept for when the player goes back to one by one).
    pub same_light: bool,
    /// How much of its red, green and blue each light gives (percent), so that lights with different LEDs show one colour alike.
    pub matches: HashMap<String, [u8; 3]>,
    /// The player's own fan profiles: a name and the choice for each fan.
    pub profiles: HashMap<String, HashMap<String, FanSetting>>,
    /// The profile applied last (its name or a built-in's key), shown as chosen until a fan is changed by hand.
    pub profile: Option<String>,
    /// What the benchmark learned about this PC's cooling (the Smart mode needs it).
    pub calibration: Option<Calibration>,
    /// The benchmarks made so far, oldest first (the last is the one in force unless it was forgotten).
    pub runs: Vec<BenchRun>,
    /// What Nordath Control believes of the graphics card's cooling, corrected as it runs (it starts from a guess).
    pub gpu_model: Option<Calibration>,
    /// Warnings (a Windows notification) are on unless the player turned them off.
    pub alerts_off: bool,
    /// What a kilowatt-hour costs the player (0 until told) and the currency sign to show.
    pub price_kwh: f32,
    /// The remote view for a phone on the local network is off until the player turns it on; its PIN.
    pub remote_on: bool,
    pub remote_pin: String,
    pub currency: String,
    /// Nordath Control starts with Windows.
    pub autostart: bool,
    /// Lights and, with them, a fan profile, kept under a name.
    pub scenes: HashMap<String, Scene>,
    /// Lights that take their colour from a temperature (and whether they do now).
    pub follow: Option<Follow>,
    pub follow_on: bool,
    /// What each light does when lights follow a temperature: a preset's id, or `off` to leave it alone; a light not named follows the general rule.
    pub zone_follow: HashMap<String, String>,
    /// The lights go red, breathing, while a warning lasts, unless the player turned it off.
    pub danger_red_off: bool,
    /// Fans the player does not want to hear about (an empty header reads 0 RPM, and so does a fan that is out of the PC).
    pub ignored_fans: Vec<String>,
    /// How many fans the player says are on a header (one when nothing is said): the benchmark cannot count them, and they add to the noise.
    pub fan_counts: HashMap<String, u8>,
    /// Headers the player says a pump is on: most boards cannot tell, and a pump must never be slow.
    pub pumps: Vec<String>,
    /// The player lets Nordath Control drive the fans of a motherboard chip it was never tried on.
    pub drive_untested: bool,
    /// Where the case's fans and the graphics card are: Smart uses it to share the cooling, to help a hot card and to keep the air balanced.
    pub layout: crate::layout::Layout,
    /// The version of the notice (use at your own risk, no warranty) the player has accepted; 0 when none.
    pub terms: u32,
}

impl Settings {
    /// What a light is to show, when the player chose something.
    fn light_of(&self, id: &str) -> Option<Light> {
        let every = self.lights.get(EVERY);
        let own = self.lights.get(id).filter(|_| !self.same_light);
        own.or(every).copied()
    }

    pub fn to_json(&self) -> Value {
        let fans: serde_json::Map<String, Value> = self.fans.iter().map(|(id, s)| (id.clone(), s.to_json())).collect();
        let lights: serde_json::Map<String, Value> = self.lights.iter().map(|(id, l)| (id.clone(), light_to_json(l))).collect();
        let profiles: serde_json::Map<String, Value> = self
            .profiles
            .iter()
            .map(|(name, fans)| {
                (
                    name.clone(),
                    Value::Object(fans.iter().map(|(id, s)| (id.clone(), s.to_json())).collect()),
                )
            })
            .collect();
        json!({"fans": fans, "lights": lights, "sameLight": self.same_light, "lightMatch": self.matches, "profiles": profiles, "profile": self.profile,
               "calibration": self.calibration.as_ref().map(Calibration::to_json),
               "runs": self.runs.iter().map(|r| json!({"cal": r.cal.to_json(), "placed": r.placed})).collect::<Vec<_>>(),
               "gpuModel": self.gpu_model.as_ref().map(Calibration::to_json),
               "alertsOff": self.alerts_off, "priceKwh": self.price_kwh, "remoteOn": self.remote_on, "remotePin": self.remote_pin, "currency": self.currency, "autostart": self.autostart,
               "scenes": self.scenes.iter().map(|(n, s)| (n.clone(), json!({
                   "lights": s.lights.iter().map(|(id, l)| (id.clone(), light_to_json(l))).collect::<serde_json::Map<String, Value>>(),
                   "profile": s.profile}))).collect::<serde_json::Map<String, Value>>(),
               "follow": self.follow.as_ref().map(Follow::to_json), "followOn": self.follow_on, "zoneFollow": self.zone_follow, "dangerRedOff": self.danger_red_off,
               "ignoredFans": self.ignored_fans, "fanCounts": self.fan_counts, "pumps": self.pumps, "driveUntested": self.drive_untested,
               "layout": self.layout.to_json(), "terms": self.terms})
    }

    /// Reads what `to_json` wrote; whatever does not make sense is left out, so an edited or old file never stops the program.
    pub fn from_json(v: &Value) -> Settings {
        let mut out = Settings::default();
        if let Some(fans) = v.get("fans").and_then(Value::as_object) {
            for (id, f) in fans {
                out.fans.insert(id.clone(), FanSetting::from_json(f));
            }
        }
        if let Some(profiles) = v.get("profiles").and_then(Value::as_object) {
            for (name, fans) in profiles {
                if let Some(fans) = fans.as_object() {
                    out.profiles.insert(
                        name.clone(),
                        fans.iter().map(|(id, f)| (id.clone(), FanSetting::from_json(f))).collect(),
                    );
                }
            }
        }
        out.profile = v.get("profile").and_then(Value::as_str).map(str::to_string);
        out.calibration = v.get("calibration").and_then(Calibration::from_json);
        if let Some(runs) = v.get("runs").and_then(Value::as_array) {
            out.runs = runs
                .iter()
                .filter_map(|r| {
                    Some(BenchRun {
                        cal: Calibration::from_json(r.get("cal")?)?,
                        placed: r.get("placed").and_then(Value::as_u64).unwrap_or(0) as usize,
                    })
                })
                .rev()
                .take(KEEP_RUNS)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect();
        }
        out.gpu_model = v.get("gpuModel").and_then(Calibration::from_json);
        if let Some(counts) = v.get("fanCounts").and_then(Value::as_object) {
            for (id, n) in counts {
                if let Some(n) = n.as_u64().filter(|n| (1..=MAX_FANS).contains(n)) {
                    out.fan_counts.insert(id.clone(), n as u8);
                }
            }
        }
        if let Some(l) = v.get("layout") {
            out.layout = crate::layout::Layout::from_json(l);
        }
        out.terms = v.get("terms").and_then(Value::as_u64).unwrap_or(0).min(u32::MAX as u64) as u32;
        out.alerts_off = v.get("alertsOff").and_then(Value::as_bool).unwrap_or(false);
        out.remote_pin = v
            .get("remotePin")
            .and_then(Value::as_str)
            .filter(|p| p.len() == 6 && p.bytes().all(|b| b.is_ascii_digit()))
            .unwrap_or("")
            .to_string();
        out.remote_on = !out.remote_pin.is_empty() && v.get("remoteOn").and_then(Value::as_bool).unwrap_or(false);
        out.price_kwh = v
            .get("priceKwh")
            .and_then(Value::as_f64)
            .filter(|p| p.is_finite() && (0.0..=100.0).contains(p))
            .unwrap_or(0.0) as f32;
        out.currency = v
            .get("currency")
            .and_then(Value::as_str)
            .map(|c| c.trim().chars().take(4).collect::<String>())
            .filter(|c| !c.is_empty())
            .unwrap_or_default();
        out.autostart = v.get("autostart").and_then(Value::as_bool).unwrap_or(false);
        if let Some(lights) = v.get("lights").and_then(Value::as_object) {
            for (id, l) in lights {
                if let Some(light) = light_from_json(l) {
                    out.lights.insert(id.clone(), light);
                }
            }
        }
        out.same_light = out.lights.contains_key(EVERY)
            && v.get("sameLight")
                .and_then(Value::as_bool)
                // a file from before the two modes: one choice for all and no other
                .unwrap_or(out.lights.len() == 1);
        if let Some(matches) = v.get("lightMatch").and_then(Value::as_object) {
            for (id, m) in matches {
                if let Some(m) = match_from_json(m).filter(|m| *m != [100; 3]) {
                    out.matches.insert(id.clone(), m);
                }
            }
        }
        if let Some(scenes) = v.get("scenes").and_then(Value::as_object) {
            for (name, s) in scenes {
                let mut scene = Scene {
                    profile: s.get("profile").and_then(Value::as_str).map(str::to_string),
                    ..Scene::default()
                };
                for (id, l) in s.get("lights").and_then(Value::as_object).into_iter().flatten() {
                    if let Some(light) = light_from_json(l) {
                        scene.lights.push((id.clone(), light));
                    }
                }
                scene.lights.sort_by(|a, b| a.0.cmp(&b.0));
                out.scenes.insert(name.clone(), scene);
            }
        }
        let names = |key: &str| -> Vec<String> {
            let list = v.get(key).and_then(Value::as_array).into_iter().flatten();
            list.filter_map(|x| x.as_str().map(str::to_string)).collect()
        };
        out.ignored_fans = names("ignoredFans");
        out.pumps = names("pumps");
        out.drive_untested = v.get("driveUntested").and_then(Value::as_bool).unwrap_or(false);
        out.follow = v.get("follow").and_then(Follow::from_json);
        out.follow_on = out.follow.is_some() && v.get("followOn").and_then(Value::as_bool).unwrap_or(false);
        out.danger_red_off = v.get("dangerRedOff").and_then(Value::as_bool).unwrap_or(false);
        if let Some(map) = v.get("zoneFollow").and_then(Value::as_object) {
            let known = crate::automation::presets();
            for (zone, choice) in map {
                if let Some(c) = choice.as_str().filter(|c| *c == "off" || known.iter().any(|p| p.id == *c)) {
                    out.zone_follow.insert(zone.clone(), c.to_string());
                }
            }
        }
        out
    }
}

/// Where the choices are kept: `%APPDATA%\NordathControl\settings.json`, or `~/.config/nordath-control/settings.json` elsewhere. The folder the program
/// had while it was called Helm (the choices, the history, the assistants' key) is moved to the new name the first time.
pub fn store_path() -> Option<PathBuf> {
    let dir = if let Some(base) = std::env::var_os("APPDATA").map(PathBuf::from) {
        let dir = base.join("NordathControl");
        let old = base.join("Helm");
        if !dir.exists() && old.join("settings.json").exists() {
            let _ = std::fs::rename(&old, &dir);
        }
        dir
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(|d| PathBuf::from(d).join("nordath-control"))
            .or_else(|| std::env::var_os("HOME").map(|d| PathBuf::from(d).join(".config").join("nordath-control")))?
    };
    Some(dir.join("settings.json"))
}

/// What the hardware looked like at the last read.
#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    pub sensors: Vec<Sensor>,
    pub fans: Vec<Fan>,
    pub lights: Vec<LightZone>,
    /// What was seen but cannot be driven (see `Hardware::notes`).
    pub notes: Vec<String>,
    /// The driver the motherboard's chip needs (see `Hardware::driver`).
    pub driver: Option<crate::hardware::driver::Driver>,
    /// False until the first read is done.
    pub loaded: bool,
    /// What went wrong the last time a fan or a light was driven.
    pub error: Option<String>,
    pub smart: SmartInfo,
    /// The motherboard's chips and the graphics card's number of fans (see `Hardware::machine`).
    pub machine: crate::hardware::Machine,
    /// What is known of the parts besides the readings (Task Manager's lists).
    pub facts: Vec<crate::hardware::Fact>,
    /// Fans that do not turn as they should.
    pub health: HashMap<String, Health>,
}

/// What the page shows of the Smart mode.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SmartInfo {
    /// The benchmark was run and its model is kept (when it was made).
    pub made: Option<String>,
    /// The benchmark is running: how far, and what it is doing.
    pub running: Option<RunInfo>,
    /// Why the benchmark could not be run or ended badly.
    pub error: Option<String>,
    /// Why it cannot be run now, if so.
    pub blocked: Option<String>,
    /// The speed the algorithm asks of the cooling fans now.
    pub percent: Option<u8>,
    /// The speed asked of the graphics card's fans on Smart, or None while they are left to the card.
    pub gpu_percent: Option<u8>,
    /// Degrees the model is off by, as learned while it runs.
    pub trim: f32,
    pub target: f32,
    /// What the benchmark found of each fan header (its share of the cooling) and the lowest speed it lets the pump run at.
    pub weights: Vec<(String, f32)>,
    pub pump_floor: Option<u8>,
    /// What the benchmark and what the player said of the AIO's fans disagree on.
    pub doubt: Option<crate::layout::Doubt>,
}

/// The benchmark as the page shows it while it runs.
#[derive(Clone, Debug, PartialEq)]
pub struct RunInfo {
    pub percent: u8,
    pub text: String,
    pub elapsed: f32,
    pub step: u8,
    pub step_percent: u8,
    /// The speed asked of the case and cooler fans, and whether the processor is being loaded.
    pub fans: Option<u8>,
    pub load: bool,
}

/// The processor loaded on purpose, for the benchmark: one busy thread per hardware thread until it is dropped. The load is as hard as a processor can be
/// made to work (wide fused multiply-adds) and its share, from 0 to 1, is set from the temperature (`smart::next_duty`).
struct LoadGen {
    stop: Arc<AtomicBool>,
    /// Thousandths of the time the threads are busy.
    duty: Arc<AtomicU32>,
}

/// How long one busy-and-rest cycle of a load thread lasts. Long, because a sleep on Windows lasts a multiple of about 15 ms whatever it is asked.
const LOAD_SLICE: Duration = Duration::from_millis(100);

impl LoadGen {
    fn start() -> LoadGen {
        let stop = Arc::new(AtomicBool::new(false));
        let duty = Arc::new(AtomicU32::new((smart::LOAD_START * 1000.0) as u32));
        let cores = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4);
        for _ in 0..cores {
            let (stop, duty) = (stop.clone(), duty.clone());
            std::thread::spawn(move || burn(&stop, &duty));
        }
        LoadGen { stop, duty }
    }

    fn duty(&self) -> f32 {
        self.duty.load(Ordering::Relaxed) as f32 / 1000.0
    }

    fn set_duty(&self, share: f32) {
        self.duty.store((share.clamp(0.0, 1.0) * 1000.0) as u32, Ordering::Relaxed);
    }
}

impl Drop for LoadGen {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// How a slice is shared between working and resting. Almost all work is all work: a rest of a few microseconds would really last 15 ms and
/// cut the load to a third of what was asked.
fn plan(share: f32) -> (Duration, Duration) {
    if share >= 0.98 {
        return (LOAD_SLICE, Duration::ZERO);
    }
    let busy = LOAD_SLICE.mul_f32(share.max(0.0));
    (busy, LOAD_SLICE - busy)
}

/// One load thread: busy for `duty` of every [`LOAD_SLICE`], resting for the rest, until `stop`.
fn burn(stop: &AtomicBool, duty: &AtomicU32) {
    while !stop.load(Ordering::Relaxed) {
        let (busy, rest) = plan(duty.load(Ordering::Relaxed).min(1000) as f32 / 1000.0);
        if !busy.is_zero() {
            spin(Instant::now() + busy);
        }
        if !rest.is_zero() {
            std::thread::sleep(rest);
        }
    }
}

/// Works as hard as the processor can until `until`: wide fused multiply-adds on twelve independent chains when it has them (that keeps every unit busy,
/// which is the most power it will draw), plain arithmetic when it does not.
fn spin(until: Instant) {
    #[cfg(target_arch = "x86_64")]
    if is_x86_feature_detected!("avx2") && is_x86_feature_detected!("fma") {
        // SAFETY: the two features it needs were just found on this processor
        unsafe { spin_avx2(until) };
        return;
    }
    let mut x = 1.0f64;
    while Instant::now() < until {
        for _ in 0..2_000 {
            x = std::hint::black_box((x * 1.000_000_1).sin().abs() + 1.0);
        }
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
unsafe fn spin_avx2(until: Instant) {
    use std::arch::x86_64::{__m256, _mm256_fmadd_ps, _mm256_set1_ps};
    // x * 0.9999 + 0.0001 settles at 1: nothing overflows and nothing goes denormal
    let (keep, add) = (_mm256_set1_ps(0.999_9), _mm256_set1_ps(0.000_1));
    let mut acc: [__m256; 12] = [_mm256_set1_ps(0.5); 12];
    loop {
        for _ in 0..4_000 {
            for a in acc.iter_mut() {
                *a = _mm256_fmadd_ps(*a, keep, add);
            }
        }
        std::hint::black_box(&acc);
        if Instant::now() >= until {
            break;
        }
    }
}

#[derive(Default)]
struct SmartState {
    gpu: GpuCooling,
    run: Option<Run>,
    load: Option<LoadGen>,
    controller: Option<Controller>,
    last: Option<Instant>,
    error: Option<String>,
    order: Option<smart::Order>,
}

/// Today's date, `2026-12-19`, without a calendar library.
fn today() -> String {
    let days = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() / 86_400)
        .unwrap_or(0) as i64;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

fn sensor_value(sensors: &[Sensor], id: &str) -> Option<f32> {
    sensors.iter().find(|s| s.id == id).map(|s| s.value)
}

#[derive(Default)]
struct Shared {
    alerter: Alerter,
    last_tooltip: String,
    /// Fans that have been seen turning since Nordath Control started: an empty header reads 0 RPM, and that is no fault.
    turned: std::collections::HashSet<String>,
    /// What each fan was last asked, and since when: a fan is judged only after it has run at one speed for a while.
    asked_since: HashMap<String, (Option<u8>, Instant)>,
    /// Until when the lights show the danger colour for the player to see it (the preview button).
    danger_preview: Option<Instant>,
    /// Set when something that is kept changed inside a step (the thread then writes the file).
    dirty: bool,
    smart: SmartState,
    /// The program rule that is applied now, and the profile that was chosen before it.
    /// The averages of the main readings, a minute each, kept in `history.json`.
    minutes: History,
    /// The temperature at the same load, a day at a time for a year (`maintenance.json`).
    upkeep: Maintenance,
    last_minutes_saved: Option<Instant>,
    /// What the PC drew, day by day (`energy.json`), and what Windows said of the drives and the startup programs.
    energy: crate::energy::Energy,
    reports: crate::reports::Reports,
    /// The screens whose brightness can be set, read every half minute (it is slow).
    monitors: Vec<crate::hardware::Monitor>,
    monitors_at: Option<Instant>,
    snapshot: Snapshot,
    settings: Settings,
    history: HashMap<String, VecDeque<f32>>,
    /// Fans that run at full speed for a few seconds so that the player can tell which one they are (never saved).
    locating: HashMap<String, Instant>,
    /// Checks that a fan turns at a speed: running, then the answer.
    tests: HashMap<String, TestState>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum TestState {
    Running {
        percent: u8,
        until: Instant,
    },
    Done {
        percent: u8,
        rpm: Option<u32>,
        reported: Option<u8>,
        ok: bool,
    },
}

/// How long a fan runs at the asked speed before it is read.
const TEST_FOR: Duration = Duration::from_secs(8);

/// Whether a fan can be said to turn at `percent`: its tachometer reads a speed, or, for a card that has none, it reports about the speed asked.
fn test_passes(fan: &Fan, percent: u8) -> bool {
    match fan.rpm {
        Some(rpm) => rpm > 0,
        None => fan.percent.is_some_and(|p| p.abs_diff(percent) <= 8),
    }
}

/// How long a fan runs at full speed when the player asks to find it.
const LOCATE_FOR: Duration = Duration::from_secs(5);

/// What was last asked of the hardware, so that it is only asked again when the choice changes.
#[derive(Default)]
struct Applied {
    fans: HashMap<String, Option<u8>>,
    lights: HashMap<String, Light>,
    /// How many times in a row a light refused what it was told.
    refused: HashMap<String, u8>,
}

/// The name under which the last choice for every light is kept.
const EVERY: &str = "*";
/// The least a channel can be turned down to, in percent.
const LEAST_MATCH: u64 = 20;

/// Three percentages, one for each channel, or nothing when they make no sense.
pub fn match_from_json(v: &Value) -> Option<[u8; 3]> {
    let list = v.as_array().filter(|l| l.len() == 3)?;
    let mut out = [100; 3];
    for (o, n) in out.iter_mut().zip(list) {
        *o = n.as_u64().filter(|n| (LEAST_MATCH..=100).contains(n))? as u8;
    }
    Some(out)
}

/// A light as its device has to be told it to look like the others.
fn matched(light: Light, m: Option<&[u8; 3]>) -> Light {
    let Some(m) = m else { return light };
    let turn = |c: [u8; 3]| [0, 1, 2].map(|i| ((c[i] as u16 * m[i] as u16 + 50) / 100) as u8);
    Light {
        color: turn(light.color),
        color2: turn(light.color2),
        ..light
    }
}

/// Why the benchmark cannot run, or None when it can.
fn smart_blocked(sensors: &[Sensor], fans: &[Fan]) -> Option<String> {
    if sensor_value(sensors, "cpu-temp").is_none() || sensor_value(sensors, "cpu-power").is_none() {
        return Some("Nordath Control cannot read the processor's temperature and power yet (the PawnIO driver is needed).".into());
    }
    if !fans.iter().any(|f| f.controllable && f.zone != Zone::Gpu) {
        return Some("Nordath Control cannot drive any case or cooler fan yet.".into());
    }
    None
}

/// Keeps what a finished benchmark found, or why it failed. A good one puts the fans on Smart: that is what it was for.
fn finish_benchmark(s: &mut Shared, result: Result<Calibration, String>) {
    match result {
        Ok(cal) => {
            let placed = s.settings.layout.fans.values().flatten().filter(|p| p.slot.is_some()).count();
            s.settings.runs.push(BenchRun { cal: cal.clone(), placed });
            let extra = s.settings.runs.len().saturating_sub(KEEP_RUNS);
            s.settings.runs.drain(..extra);
            s.settings.calibration = Some(cal);
            s.smart.error = None;
            s.dirty = true;
            let _ = apply_profile_to(s, "smart");
        }
        Err(why) => s.smart.error = Some(why),
    }
    s.smart.controller = None;
}

/// Gives every fan the choices of a profile (built in, or the player's).
fn apply_profile_to(s: &mut Shared, name: &str) -> Result<(), String> {
    if name == "smart" && s.settings.calibration.is_none() {
        return Err("Run the benchmark first.".into());
    }
    let chosen = match s.settings.profiles.get(name) {
        Some(own) => own.clone(),
        None => builtin_profile(name, &s.snapshot.fans).ok_or("No such profile.")?,
    };
    let fans: Vec<String> = s.snapshot.fans.iter().filter(|f| f.controllable).map(|f| f.id.clone()).collect();
    for id in fans {
        let setting = chosen.get(&id).cloned().unwrap_or_default();
        s.settings.fans.insert(id, setting);
    }
    s.settings.profile = Some(name.to_string());
    Ok(())
}

/// The lowest speed of a header the player says a pump is on.
const PUMP_FLOOR: u8 = 60;

/// One round: read the hardware, then make it match the choices. The hub's thread calls this over and over; the tests call it once.
fn step(hw: &dyn Hardware, shared: &Mutex<Shared>, applied: &mut Applied) {
    let (allowed, pumps) = {
        let s = shared.lock().unwrap();
        (s.settings.drive_untested, s.settings.pumps.clone())
    };
    hw.allow_untested(allowed);
    let (sensors, mut fans, lights, notes, driver) = (hw.sensors(), hw.fans(), hw.lights(), hw.notes(), hw.driver());
    let machine = hw.machine();
    for fan in fans.iter_mut().filter(|f| f.zone != Zone::Gpu && pumps.contains(&f.id)) {
        fan.pump = true;
        fan.zone = Zone::Cooler;
        fan.floor = fan.floor.max(PUMP_FLOOR);
    }
    // a fan that can no longer be driven was given back: it is asked again from the start if it comes back
    applied.fans.retain(|id, _| fans.iter().any(|f| f.id == *id && f.controllable));
    let screens = shared
        .lock()
        .unwrap()
        .monitors_at
        .is_none_or(|t| t.elapsed() > Duration::from_secs(30))
        .then(|| hw.monitors());
    let facts = hw.facts();
    let (fan_jobs, light_jobs, new_alerts, tooltip) = {
        let mut s = shared.lock().unwrap();
        for sensor in &sensors {
            let h = s.history.entry(sensor.id.clone()).or_default();
            h.push_back(sensor.value);
            while h.len() > HISTORY {
                h.pop_front();
            }
        }
        if let Some(screens) = screens {
            s.monitors = screens;
            s.monitors_at = Some(Instant::now());
        }
        let kept: Vec<(String, f32)> = sensors
            .iter()
            .filter(|x| history::tracked(&x.id))
            .map(|x| (x.id.clone(), x.value))
            .chain(fans.iter().filter_map(|f| f.rpm.map(|r| (format!("fan:{}", f.id), r as f32))))
            .collect();
        let epoch = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        s.minutes.record(epoch, &kept);
        s.upkeep.record(epoch, &kept);
        let watts = sensors.iter().find(|x| x.id == "total-power").map(|x| x.value).or_else(|| {
            let all: Vec<f32> = sensors.iter().filter(|x| x.kind == Kind::Watts).map(|x| x.value).collect();
            (!all.is_empty()).then(|| all.iter().sum())
        });
        if let Some(w) = watts {
            let exact = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0.0, |d| d.as_secs_f64());
            s.energy.record(exact, w, sensor_value(&sensors, "cpu-load"));
        }
        s.upkeep.record_fans(
            epoch,
            &fans
                .iter()
                .filter_map(|f| Some((f.id.clone(), f.percent?, f.rpm?)))
                .collect::<Vec<_>>(),
        );
        let now = Instant::now();
        let dt = s.smart.last.map_or(1.5, |t| now.duration_since(t).as_secs_f32());
        s.smart.last = Some(now);
        let (cpu_temp, cpu_power) = (sensor_value(&sensors, "cpu-temp"), sensor_value(&sensors, "cpu-power"));
        // the benchmark, one reading further
        let mut bench: Option<smart::Order> = None;
        if s.smart.run.is_some() {
            let readings = (cpu_temp, cpu_power);
            let outcome = match readings {
                (Some(t), Some(w)) => {
                    let rpms: Vec<smart::FanRead> = fans
                        .iter()
                        .filter(|f| f.controllable && f.zone != Zone::Gpu)
                        .map(|f| smart::FanRead {
                            id: f.id.clone(),
                            rpm: f.rpm,
                            pump: f.pump,
                        })
                        .collect();
                    s.smart.run.as_mut().map(|r| r.tick(dt, t, w, &rpms))
                }
                _ => Some(smart::Outcome::Done(Err(
                    "The processor's temperature or power could not be read.".into()
                ))),
            };
            match outcome {
                Some(smart::Outcome::Running(order)) => {
                    bench = Some(order.clone());
                    s.smart.order = Some(order);
                }
                Some(smart::Outcome::Done(result)) => {
                    s.smart.run = None;
                    s.smart.order = None;
                    finish_benchmark(&mut s, result);
                }
                None => {}
            }
        }
        // the load follows the benchmark's order, and goes with it
        match (bench.as_ref().is_some_and(|o| o.load), s.smart.load.is_some()) {
            (true, false) => s.smart.load = Some(LoadGen::start()),
            (false, true) => s.smart.load = None,
            _ => {}
        }
        // as hard as the cooling allows: harder while the processor is cool, cut when it nears the limit
        if let (Some(load), Some(t)) = (s.smart.load.as_ref(), cpu_temp) {
            load.set_duty(smart::next_duty(load.duty(), t));
        }
        // the algorithm: one decision for the cooling fans that are on Smart
        let uses_smart = fans.iter().any(|f| {
            f.controllable
                && f.zone != Zone::Gpu
                && effective(&s.settings.fans, &fans, &sensors, &f.id).is_some_and(|st| st.mode == Mode::Smart)
        });
        let mut smart_percent: Option<f32> = None;
        if bench.is_none() && uses_smart {
            if let (Some(cal), Some(t), Some(w)) = (s.settings.calibration.clone(), cpu_temp, cpu_power) {
                let c = s
                    .smart
                    .controller
                    .get_or_insert_with(|| Controller::new(cal.needed_percent(w, smart::TARGET, 0.0).max(40.0)));
                smart_percent = Some(c.step(&cal, t, w, dt));
            }
        } else {
            s.smart.controller = None;
        }
        // the speed each header gets for that cooling: the quietest way to reach it, by what each header does and how many fans are on it
        let mut header_speeds: HashMap<String, f32> = HashMap::new();
        if let (Some(p), Some(cal)) = (smart_percent, s.settings.calibration.as_ref()) {
            let headers: Vec<smart::Header> = fans
                .iter()
                .filter(|f| f.controllable && f.zone != Zone::Gpu && !f.pump)
                .filter(|f| effective(&s.settings.fans, &fans, &sensors, &f.id).is_some_and(|st| st.mode == Mode::Smart))
                .map(|f| smart::Header {
                    id: f.id.clone(),
                    floor: f.floor,
                    count: s.settings.fan_counts.get(&f.id).copied().unwrap_or(1),
                })
                .collect();
            // where the fans are says how much each header does when the benchmark could not tell them apart
            let mut cal = cal.clone();
            if let Some(w) = s.settings.layout.weights_for(&cal, &headers) {
                cal.weights = w;
            }
            let mut speeds = cal.allocate(&headers, p);
            // and helps a hot graphics card, and keeps the air in and out balanced
            s.settings
                .layout
                .shape(&cal, &headers, &mut speeds, sensor_value(&sensors, "gpu0-temp"));
            for (h, speed) in headers.iter().zip(speeds) {
                header_speeds.insert(h.id.clone(), speed);
            }
        }
        // the graphics card's fans on Smart
        let gpu_smart = fans.iter().any(|f| {
            f.controllable
                && f.zone == Zone::Gpu
                && effective(&s.settings.fans, &fans, &sensors, &f.id).is_some_and(|st| st.mode == Mode::Smart)
        });
        let mut gpu_percent: Option<f32> = None;
        if gpu_smart {
            if let (Some(t), Some(w)) = (sensor_value(&sensors, "gpu0-temp"), sensor_value(&sensors, "gpu0-power")) {
                let mut model = s.settings.gpu_model.take().unwrap_or_else(Calibration::gpu_prior);
                let (p, learned) = s.smart.gpu.step(&mut model, t, w, dt);
                s.settings.gpu_model = Some(model);
                s.dirty |= learned;
                gpu_percent = p;
            }
        } else {
            s.smart.gpu = GpuCooling::default();
        }
        s.locating.retain(|_, until| *until > now);
        // a test that is over: read the fan, which has been at the asked speed all along, and keep the answer
        let over: Vec<String> = s
            .tests
            .iter()
            .filter(|(_, t)| matches!(t, TestState::Running { until, .. } if *until <= now))
            .map(|(id, _)| id.clone())
            .collect();
        for id in over {
            if let (Some(TestState::Running { percent, .. }), Some(fan)) = (s.tests.get(&id).cloned(), fans.iter().find(|f| f.id == id)) {
                let done = TestState::Done {
                    percent,
                    rpm: fan.rpm,
                    reported: fan.percent,
                    ok: test_passes(fan, percent),
                };
                s.tests.insert(id, done);
            }
        }
        let mut fan_jobs = Vec::new();
        let mut asked: Vec<(String, Option<u8>)> = Vec::new();
        for fan in fans.iter().filter(|f| f.controllable) {
            // a fan the player has not set is left to its device; one being found runs at full speed, one being tested at the speed asked
            let testing = match s.tests.get(&fan.id) {
                Some(TestState::Running { percent, .. }) => Some(*percent),
                _ => None,
            };
            let wanted = if s.locating.contains_key(&fan.id) {
                Some(100)
            } else if let Some(p) = testing {
                Some(p.clamp(fan.floor, 100))
            } else if let Some(order) = bench.as_ref().filter(|_| fan.zone != Zone::Gpu) {
                // the benchmark sets the speeds of the case and cooler fans, the pump steady
                let speed = match (&order.only, fan.pump) {
                    (_, true) => order.pump,
                    (Some(only), false) if !only.contains(&fan.id) => smart::OTHERS_LOW,
                    _ => order.fans,
                };
                Some(speed.clamp(fan.floor, 100))
            } else {
                effective(&s.settings.fans, &fans, &sensors, &fan.id).and_then(|setting| {
                    if setting.mode == Mode::Smart && fan.zone == Zone::Gpu {
                        gpu_percent.map(|p| smart::quantize(p, fan.floor))
                    } else if setting.mode == Mode::Smart {
                        smart_percent.map(|p| {
                            if fan.pump {
                                let floor = s.settings.calibration.as_ref().map_or(smart::PUMP_MIN, |c| c.pump_floor);
                                smart::quantize(p, fan.floor).max(floor)
                            } else {
                                smart::quantize(header_speeds.get(&fan.id).copied().unwrap_or(p), fan.floor)
                            }
                        })
                    } else {
                        target(&setting, fan, &sensors)
                    }
                })
            };
            asked.push((fan.id.clone(), wanted));
            let had = applied.fans.get(&fan.id).copied().flatten();
            let changed = match (had, wanted) {
                (None, None) => false,
                (Some(a), Some(t)) => a != t && (a.abs_diff(t) >= 2 || t == 100 || t <= fan.floor),
                _ => true,
            };
            if changed {
                fan_jobs.push((fan.id.clone(), wanted));
            }
        }
        let mut light_jobs = Vec::new();
        // a warning that lasts (a danger temperature, a fan that stopped, a part that throttles) turns the lights red, breathing; so does the preview
        let preview = s.danger_preview.is_some_and(|t| t > now);
        let danger = preview || (!s.settings.alerts_off && !s.settings.danger_red_off && s.alerter.any_active());
        for zone in &lights {
            let mut want = s.settings.light_of(&zone.id);
            let follow = if s.settings.follow_on {
                crate::automation::follow_of_zone(s.settings.zone_follow.get(&zone.id).map(String::as_str), s.settings.follow.as_ref())
                    .and_then(|f| sensor_value(&sensors, &f.sensor).map(|v| f.color(v)))
            } else {
                None
            };
            if danger {
                want = Some(Light {
                    effect: Effect::Breathing,
                    color: [255, 0, 0],
                    brightness: 100,
                    ..want.unwrap_or_default()
                });
            } else if let Some(color) = follow {
                let brightness = want.map_or(100, |l| l.brightness.max(30));
                want = Some(Light {
                    effect: Effect::Static,
                    color,
                    brightness,
                    ..want.unwrap_or_default()
                });
            }
            if let Some(want) = want.map(|l| matched(l, s.settings.matches.get(&zone.id))) {
                if applied.lights.get(&zone.id) != Some(&want) {
                    light_jobs.push((zone.id.clone(), want));
                }
            }
        }
        // a fan that has run at one speed for a while should read about what it read in the benchmark at that speed
        for (id, wanted) in &asked {
            let entry = s.asked_since.entry(id.clone()).or_insert((*wanted, now));
            if entry.0 != *wanted {
                *entry = (*wanted, now);
            }
        }
        let mut health: HashMap<String, Health> = HashMap::new();
        for fan in fans.iter().filter(|f| f.rpm.is_some_and(|r| r > 0)) {
            s.turned.insert(fan.id.clone());
        }
        for fan in fans.iter().filter(|f| f.controllable) {
            let (Some((Some(p), since)), Some(rpm)) = (s.asked_since.get(&fan.id).copied(), fan.rpm) else {
                continue;
            };
            if p < 25 || now.duration_since(since) < Duration::from_secs(25) {
                continue;
            }
            if rpm == 0 {
                // a header with nothing plugged in reads 0 too: only a fan that has been seen turning (now, or in the last days) can have stalled
                let known = s.turned.contains(&fan.id) || s.minutes.series(&format!("fan:{}", fan.id), 4320).iter().any(|(_, v)| *v > 0.0);
                if known {
                    health.insert(fan.id.clone(), Health::Stalled);
                }
            } else if !fan.pump && fan.zone != Zone::Gpu {
                let expected = s.settings.calibration.as_ref().and_then(|c| c.expected_rpm(&fan.id, p));
                if expected.is_some_and(|e| e > 200.0 && (rpm as f32) < e * 0.5) {
                    health.insert(fan.id.clone(), Health::Weak);
                }
            }
        }
        // a fan the player does not want to hear about is not judged
        let ignored = s.settings.ignored_fans.clone();
        health.retain(|id, _| !ignored.contains(id));
        let new_alerts = if s.settings.alerts_off {
            Vec::new()
        } else {
            s.alerter.update(now, &sensors, &fans, &health)
        };
        let tooltip = alerts::tooltip(&sensors);
        let tooltip = (tooltip != s.last_tooltip).then(|| {
            s.last_tooltip = tooltip.clone();
            tooltip
        });
        s.snapshot.health = health;
        s.snapshot.smart = SmartInfo {
            gpu_percent: gpu_percent.map(|p| p.round() as u8),
            made: s.settings.calibration.as_ref().map(|c| c.made.clone()),
            running: s.smart.run.as_ref().map(|r| {
                let p = r.progress();
                RunInfo {
                    percent: p.percent,
                    text: p.text,
                    elapsed: p.elapsed,
                    step: p.step,
                    step_percent: p.step_percent,
                    fans: s.smart.order.as_ref().map(|o| o.fans),
                    load: s.smart.order.as_ref().is_some_and(|o| o.load),
                }
            }),
            error: s.smart.error.clone(),
            blocked: smart_blocked(&sensors, &fans),
            percent: smart_percent.map(|p| p.round() as u8),
            trim: s.smart.controller.as_ref().map_or(0.0, |c| c.trim),
            target: smart::TARGET,
            weights: s
                .settings
                .calibration
                .as_ref()
                .map(|c| c.weights.iter().map(|(id, w)| (id.clone(), *w)).collect())
                .unwrap_or_default(),
            pump_floor: s.settings.calibration.as_ref().map(|c| c.pump_floor),
            doubt: s.settings.calibration.as_ref().and_then(|c| s.settings.layout.radiator_doubt(c)),
        };
        s.snapshot.sensors = sensors;
        s.snapshot.fans = fans;
        s.snapshot.lights = lights;
        s.snapshot.notes = notes;
        s.snapshot.facts = facts;
        s.snapshot.driver = driver;
        s.snapshot.machine = machine;
        s.snapshot.loaded = true;
        (fan_jobs, light_jobs, new_alerts, tooltip)
    };
    if let Some(text) = tooltip {
        crate::winapi::set_tooltip(&text);
    }
    for a in new_alerts {
        crate::winapi::log(&format!("{}: {}", a.title, a.text));
        crate::winapi::notify(&a.title, &a.text);
    }
    let mut error = None;
    for (id, wanted) in fan_jobs {
        // remembered even when it failed: a card that refuses is not asked again every second
        applied.fans.insert(id.clone(), wanted);
        if let Err(e) = hw.set_fan(&id, wanted) {
            error = Some(e);
        }
    }
    for (id, light) in light_jobs {
        match hw.set_light(&id, light) {
            Ok(()) => {
                applied.refused.remove(&id);
                applied.lights.insert(id, light);
            }
            Err(e) => {
                // a light that missed its colour is told again at the next turns, but one that never takes it is left alone
                let n = applied.refused.entry(id.clone()).or_default();
                *n += 1;
                if *n >= 3 {
                    applied.refused.remove(&id);
                    applied.lights.insert(id, light);
                }
                error = Some(e);
            }
        }
    }
    if error.is_some() {
        shared.lock().unwrap().snapshot.error = error;
    }
}

pub struct Hub {
    shared: Arc<Mutex<Shared>>,
    hw: Arc<dyn Hardware>,
    /// Set when the player changed something: the thread reads again at once instead of at its next turn.
    wake: Arc<AtomicBool>,
    /// Set when the choices are to be written to the file.
    unsaved: Arc<AtomicBool>,
}

impl Hub {
    /// Starts the thread. `store` is the file the choices are kept in (None: they are not kept, as with `--demo`).
    pub fn start(hw: Arc<dyn Hardware>, store: Option<PathBuf>) -> Hub {
        let settings = store
            .as_ref()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|t| serde_json::from_str::<Value>(t.trim_start_matches('\u{feff}')).ok())
            .map(|v| Settings::from_json(&v))
            .unwrap_or_default();
        let history_path = store.as_ref().and_then(|p| p.parent()).map(|d| d.join("history.json"));
        let minutes = history_path
            .as_ref()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|t| serde_json::from_str::<Value>(&t).ok())
            .map(|v| History::from_json(&v))
            .unwrap_or_default();
        let upkeep_path = store.as_ref().and_then(|p| p.parent()).map(|d| d.join("maintenance.json"));
        let energy_path = store.as_ref().and_then(|p| p.parent()).map(|d| d.join("energy.json"));
        let energy = energy_path
            .as_ref()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|t| serde_json::from_str::<Value>(&t).ok())
            .map(|v| crate::energy::Energy::from_json(&v))
            .unwrap_or_default();
        let upkeep = upkeep_path
            .as_ref()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|t| serde_json::from_str::<Value>(&t).ok())
            .map(|v| Maintenance::from_json(&v))
            .unwrap_or_default();
        let shared = Arc::new(Mutex::new(Shared {
            settings,
            minutes,
            upkeep,
            energy,
            ..Shared::default()
        }));
        let (wake, unsaved) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
        let hub = Hub {
            shared: shared.clone(),
            hw: hw.clone(),
            wake: wake.clone(),
            unsaved: unsaved.clone(),
        };
        // the drives' health and the startup programs: a slow question, asked a little after the start and then every hour
        {
            let (shared, hw) = (shared.clone(), hw.clone());
            std::thread::spawn(move || loop {
                std::thread::sleep(Duration::from_secs(20));
                let reports = hw.reports();
                shared.lock().unwrap().reports = reports;
                std::thread::sleep(Duration::from_secs(3600));
            });
        }
        std::thread::spawn(move || {
            let mut applied = Applied::default();
            loop {
                step(hw.as_ref(), &shared, &mut applied);
                let dirty = std::mem::take(&mut shared.lock().unwrap().dirty);
                if unsaved.swap(false, Ordering::Relaxed) || dirty {
                    if let Some(path) = &store {
                        let json = shared.lock().unwrap().settings.to_json();
                        if let Some(dir) = path.parent() {
                            let _ = std::fs::create_dir_all(dir);
                        }
                        let _ = std::fs::write(path, serde_json::to_string_pretty(&json).unwrap_or_default());
                    }
                }
                // the minutes are written every few minutes (a crash loses a few, no more)
                if let Some(path) = &history_path {
                    let mut s = shared.lock().unwrap();
                    if s.last_minutes_saved.is_none_or(|t| t.elapsed() > Duration::from_secs(300)) && !s.minutes.is_empty() {
                        s.last_minutes_saved = Some(Instant::now());
                        let json = s.minutes.to_json().to_string();
                        let upkeep = s.upkeep.to_json().to_string();
                        let energy = s.energy.to_json().to_string();
                        drop(s);
                        let _ = std::fs::write(path, json);
                        if let Some(path) = &upkeep_path {
                            let _ = std::fs::write(path, upkeep);
                        }
                        if let Some(path) = &energy_path {
                            let _ = std::fs::write(path, energy);
                        }
                    }
                }
                let started = Instant::now();
                while started.elapsed() < TICK && !wake.swap(false, Ordering::Relaxed) {
                    std::thread::sleep(Duration::from_millis(40));
                }
            }
        });
        hub
    }

    pub fn snapshot(&self) -> Snapshot {
        self.shared.lock().unwrap().snapshot.clone()
    }

    pub fn history(&self, sensor: &str) -> Vec<f32> {
        self.shared
            .lock()
            .unwrap()
            .history
            .get(sensor)
            .map(|h| h.iter().copied().collect())
            .unwrap_or_default()
    }

    /// Runs a fan at full speed for a few seconds, then back to the player's choice.
    pub fn locate_fan(&self, id: &str) {
        self.shared
            .lock()
            .unwrap()
            .locating
            .insert(id.to_string(), Instant::now() + LOCATE_FOR);
        self.wake.store(true, Ordering::Relaxed);
    }

    /// Runs a fan at `percent` for a few seconds and reads it: [`Hub::fan_test`] then says whether it turned.
    pub fn test_fan(&self, id: &str, percent: u8) {
        self.shared.lock().unwrap().tests.insert(
            id.to_string(),
            TestState::Running {
                percent: percent.min(100),
                until: Instant::now() + TEST_FOR,
            },
        );
        self.wake.store(true, Ordering::Relaxed);
    }

    pub fn fan_test(&self, id: &str) -> Option<TestState> {
        self.shared.lock().unwrap().tests.get(id).cloned()
    }

    pub fn fan_setting(&self, id: &str) -> FanSetting {
        self.shared.lock().unwrap().settings.fans.get(id).cloned().unwrap_or_default()
    }

    pub fn set_fan_setting(&self, id: &str, mut setting: FanSetting) {
        let mut s = self.shared.lock().unwrap();
        // a fan cannot follow itself, nor a fan that follows another
        if let Some(leader) = setting.follow.clone() {
            let leader_follows = s.settings.fans.get(&leader).is_some_and(|l| l.follow.is_some());
            if leader == id || leader_follows {
                setting.follow = None;
            }
        }
        if s.settings.fans.get(id) != Some(&setting) {
            s.settings.fans.insert(id.to_string(), setting);
            s.settings.profile = None;
            // a fan that now follows another can no longer be a leader: those that followed it are let go
            let follows = s.settings.fans.get(id).is_some_and(|f| f.follow.is_some());
            if follows {
                for other in s.settings.fans.values_mut() {
                    if other.follow.as_deref() == Some(id) {
                        other.follow = None;
                    }
                }
            }
            self.changed();
        }
    }

    /// The names of the profiles: those that come with Nordath Control, then the player's.
    pub fn profile_names(&self) -> (Vec<String>, Option<String>) {
        let s = self.shared.lock().unwrap();
        let mut own: Vec<String> = s.settings.profiles.keys().cloned().collect();
        own.sort();
        // a PC nothing was set on is on Auto: a profile is always in force, or the fans are the player's own ("custom")
        let current = s
            .settings
            .profile
            .clone()
            .or_else(|| s.settings.fans.values().all(|f| f.mode == Mode::Auto).then(|| "auto".to_string()));
        (own, current)
    }

    /// Gives every fan the choices of a profile (built in, or the player's).
    pub fn apply_profile(&self, name: &str) -> Result<(), String> {
        let mut s = self.shared.lock().unwrap();
        apply_profile_to(&mut s, name)?;
        drop(s);
        self.changed();
        Ok(())
    }

    /// Keeps what every fan is set to as a profile of the player's own.
    pub fn save_profile(&self, name: &str) -> Result<(), String> {
        let name = name.trim();
        if name.is_empty()
            || name.len() > 40
            || fixed_profile(name).is_some()
            || PROFILES
                .iter()
                .any(|(k, n)| k.eq_ignore_ascii_case(name) || n.eq_ignore_ascii_case(name))
        {
            return Err("Choose another name.".into());
        }
        let mut s = self.shared.lock().unwrap();
        let ids: Vec<String> = s.snapshot.fans.iter().filter(|f| f.controllable).map(|f| f.id.clone()).collect();
        let mine: HashMap<String, FanSetting> = ids
            .into_iter()
            .map(|id| {
                let setting = s.settings.fans.get(&id).cloned().unwrap_or_default();
                (id, setting)
            })
            .collect();
        s.settings.profiles.insert(name.to_string(), mine);
        s.settings.profile = Some(name.to_string());
        drop(s);
        self.changed();
        Ok(())
    }

    pub fn delete_profile(&self, name: &str) {
        let mut s = self.shared.lock().unwrap();
        if s.settings.profiles.remove(name).is_some() {
            if s.settings.profile.as_deref() == Some(name) {
                s.settings.profile = None;
            }
            drop(s);
            self.changed();
        }
    }

    /// `(starts with Windows, warnings on)`.
    pub fn options(&self) -> (bool, bool) {
        let s = self.shared.lock().unwrap();
        (s.settings.autostart, !s.settings.alerts_off)
    }

    /// The notice's version the player accepted (0: none yet).
    pub fn terms(&self) -> u32 {
        self.shared.lock().unwrap().settings.terms
    }

    /// The player accepts the notice of version `version` (never an older one than what is current).
    pub fn accept_terms(&self, version: u32) -> Result<(), String> {
        if version != TERMS_VERSION {
            return Err("that notice is not the current one".into());
        }
        self.shared.lock().unwrap().settings.terms = version;
        self.changed();
        Ok(())
    }

    /// What the PC drew, the idle findings, and what Windows said of the drives and the startup programs.
    pub fn power(&self) -> (crate::energy::Summary, crate::reports::Reports) {
        let today = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() / 86_400);
        let s = self.shared.lock().unwrap();
        (s.energy.summary(today), s.reports.clone())
    }

    /// Whether the remote view is on, and its PIN.
    pub fn remote(&self) -> (bool, String) {
        let s = self.shared.lock().unwrap();
        (s.settings.remote_on, s.settings.remote_pin.clone())
    }

    /// Turns the remote view on or off; `new_pin` (or a first time) makes a fresh PIN, which ends every phone's session.
    pub fn set_remote(&self, on: bool, new_pin: bool) {
        let mut s = self.shared.lock().unwrap();
        if on && (new_pin || s.settings.remote_pin.is_empty()) {
            s.settings.remote_pin = crate::remote::new_pin(&crate::winapi::random_bytes(48));
        }
        s.settings.remote_on = on && !s.settings.remote_pin.is_empty();
        drop(s);
        self.changed();
    }

    /// The price of a kilowatt-hour and its currency sign.
    pub fn price(&self) -> (f32, String) {
        let s = self.shared.lock().unwrap();
        (
            s.settings.price_kwh,
            if s.settings.currency.is_empty() {
                "€".into()
            } else {
                s.settings.currency.clone()
            },
        )
    }

    pub fn set_price(&self, price: f32, currency: &str) -> Result<(), String> {
        if !price.is_finite() || !(0.0..=100.0).contains(&price) {
            return Err("That is not a usable price.".into());
        }
        let currency: String = currency.trim().chars().take(4).collect();
        let mut s = self.shared.lock().unwrap();
        s.settings.price_kwh = price;
        s.settings.currency = if currency.is_empty() { "€".into() } else { currency };
        drop(s);
        self.changed();
        Ok(())
    }

    /// What the last weeks say about each part's temperature at the same load.
    pub fn upkeep(&self) -> Vec<crate::maintenance::Insight> {
        let today = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() / 86_400);
        let s = self.shared.lock().unwrap();
        let names: HashMap<String, String> = s.snapshot.fans.iter().map(|f| (f.id.clone(), f.name.clone())).collect();
        let mut out = s.upkeep.insights(today);
        out.extend(s.upkeep.fan_insights(today, &names));
        out
    }

    pub fn set_options(&self, autostart: Option<bool>, alerts: Option<bool>) -> Result<(), String> {
        if let Some(on) = autostart {
            crate::winapi::set_autostart(on)?;
            self.shared.lock().unwrap().settings.autostart = on;
        }
        if let Some(on) = alerts {
            self.shared.lock().unwrap().settings.alerts_off = !on;
        }
        self.changed();
        Ok(())
    }

    /// Writes the startup task again (it follows the program when it was moved or updated), when the player wants Nordath Control to start with Windows.
    pub fn refresh_autostart(&self) {
        if self.options().0 {
            let _ = crate::winapi::set_autostart(true);
        }
    }

    /// Starts the benchmark that teaches Nordath Control this PC's cooling. It takes a few minutes and loads the processor.
    pub fn start_benchmark(&self) -> Result<(), String> {
        let mut s = self.shared.lock().unwrap();
        if s.smart.run.is_some() {
            return Err("The benchmark is already running.".into());
        }
        if let Some(why) = smart_blocked(&s.snapshot.sensors, &s.snapshot.fans) {
            return Err(why);
        }
        s.smart.run = Some(Run::with_radiator(today(), s.settings.layout.radiator()));
        s.smart.error = None;
        s.smart.controller = None;
        drop(s);
        self.wake.store(true, Ordering::Relaxed);
        Ok(())
    }

    /// Stops the benchmark: the load ends and the fans go back to the choices.
    pub fn cancel_benchmark(&self) {
        let mut s = self.shared.lock().unwrap();
        s.smart.run = None;
        s.smart.load = None;
        s.smart.order = None;
        drop(s);
        self.wake.store(true, Ordering::Relaxed);
    }

    /// Forgets what the benchmark learned (the Smart mode then hands the fans back to their devices until it is run again).
    /// The benchmarks made so far, oldest first.
    pub fn runs(&self) -> Vec<BenchRun> {
        self.shared.lock().unwrap().settings.runs.clone()
    }

    pub fn forget_calibration(&self) {
        let mut s = self.shared.lock().unwrap();
        s.settings.calibration = None;
        s.smart.controller = None;
        // the fans were on Smart, which is gone with it: they go back to their devices
        let _ = apply_profile_to(&mut s, "auto");
        drop(s);
        self.changed();
    }

    /// What a light is set to: the player's choice, else what the device said.
    pub fn light(&self, zone: &LightZone) -> Light {
        let s = self.shared.lock().unwrap();
        s.settings.light_of(&zone.id).unwrap_or(zone.light)
    }

    /// How much of each channel a light gives, in percent.
    pub fn light_match(&self, id: &str) -> [u8; 3] {
        self.shared.lock().unwrap().settings.matches.get(id).copied().unwrap_or([100; 3])
    }

    pub fn set_light_match(&self, id: &str, m: [u8; 3]) {
        let mut s = self.shared.lock().unwrap();
        if m == [100; 3] {
            s.settings.matches.remove(id);
        } else {
            s.settings.matches.insert(id.to_string(), m);
        }
        drop(s);
        self.changed();
    }

    pub fn set_light(&self, id: &str, light: Light) {
        let mut s = self.shared.lock().unwrap();
        if s.settings.same_light {
            // one light goes its own way: the others keep the colour they shared
            s.settings.same_light = false;
            s.settings.lights.retain(|k, _| k == EVERY);
        }
        if s.settings.lights.get(id) != Some(&light) {
            s.settings.lights.insert(id.to_string(), light);
            self.changed();
        }
    }

    /// How many fans the player says are on a header (one by default).
    pub fn fan_count(&self, id: &str) -> u8 {
        self.shared.lock().unwrap().settings.fan_counts.get(id).copied().unwrap_or(1)
    }

    /// Says how many fans are on a header: Smart counts them in the noise.
    pub fn set_fan_count(&self, id: &str, count: u8) -> Result<(), String> {
        if !(1..=MAX_FANS).contains(&(count as u64)) {
            return Err(format!("A header takes between 1 and {MAX_FANS} fans."));
        }
        let mut s = self.shared.lock().unwrap();
        if s.settings.fan_counts.get(id).copied().unwrap_or(1) == count {
            return Ok(());
        }
        if count == 1 {
            s.settings.fan_counts.remove(id);
        } else {
            s.settings.fan_counts.insert(id.to_string(), count);
        }
        drop(s);
        self.changed();
        Ok(())
    }

    pub fn is_marked_pump(&self, id: &str) -> bool {
        self.shared.lock().unwrap().settings.pumps.iter().any(|p| p == id)
    }

    /// Says that a pump is on a header (or no longer is). It then keeps a pump's lowest speed, and has no place among the case's fans.
    pub fn mark_pump(&self, id: &str, pump: bool) {
        let mut s = self.shared.lock().unwrap();
        if pump == s.settings.pumps.iter().any(|p| p == id) {
            return;
        }
        if pump {
            s.settings.pumps.push(id.to_string());
            s.settings.layout.fans.remove(id);
            s.settings.fan_counts.remove(id);
        } else {
            s.settings.pumps.retain(|p| p != id);
        }
        drop(s);
        self.changed();
    }

    pub fn drives_untested(&self) -> bool {
        self.shared.lock().unwrap().settings.drive_untested
    }

    pub fn drive_untested(&self, allow: bool) {
        let mut s = self.shared.lock().unwrap();
        if s.settings.drive_untested != allow {
            s.settings.drive_untested = allow;
            drop(s);
            self.changed();
        }
    }

    pub fn layout(&self) -> crate::layout::Layout {
        self.shared.lock().unwrap().settings.layout.clone()
    }

    /// Keeps where the fans are.
    pub fn set_layout(&self, layout: crate::layout::Layout) {
        let mut s = self.shared.lock().unwrap();
        if s.settings.layout == layout {
            return;
        }
        s.settings.layout = layout;
        drop(s);
        self.changed();
    }

    /// The setup that can be kept or moved to another PC: where the fans are, how many each header has, and the benchmark.
    pub fn export(&self) -> Value {
        let s = self.shared.lock().unwrap();
        json!({"app": "nordath-control", "kind": "setup", "version": 1, "made": today(),
               "layout": s.settings.layout.to_json(), "fanCounts": s.settings.fan_counts,
               "calibration": s.settings.calibration.as_ref().map(Calibration::to_json)})
    }

    /// Takes a setup written by `export`. Only what fits this PC is taken: the headers it has (`headers` are its case fan ids), and a benchmark only when
    /// it was made on a PC with these headers (the cooling of another PC says nothing about this one). Says what was taken.
    pub fn import(&self, v: &Value, headers: &[String]) -> Result<String, String> {
        if v.get("app").and_then(Value::as_str) != Some("nordath-control") || v.get("kind").and_then(Value::as_str) != Some("setup") {
            return Err("This is not a Nordath Control setup file.".into());
        }
        let mut layout = crate::layout::Layout::from_json(v.get("layout").unwrap_or(&Value::Null));
        layout.fans.retain(|id, _| headers.contains(id));
        let placed: usize = layout.fans.values().map(Vec::len).sum();
        let mut counts: HashMap<String, u8> = HashMap::new();
        if let Some(map) = v.get("fanCounts").and_then(Value::as_object) {
            for (id, n) in map {
                if let (true, Some(n)) = (headers.contains(id), n.as_u64().filter(|n| (1..=MAX_FANS).contains(n))) {
                    counts.insert(id.clone(), n as u8);
                }
            }
        }
        let cal = v
            .get("calibration")
            .and_then(Calibration::from_json)
            .filter(|c| c.fans.keys().any(|id| headers.contains(id)));
        let had_cal = v.get("calibration").is_some_and(|c| !c.is_null());
        let mut s = self.shared.lock().unwrap();
        s.settings.layout = layout;
        for (id, n) in &counts {
            if *n == 1 {
                s.settings.fan_counts.remove(id);
            } else {
                s.settings.fan_counts.insert(id.clone(), *n);
            }
        }
        let bench = match cal {
            Some(c) => {
                s.settings.calibration = Some(c);
                "the benchmark was restored"
            }
            None if had_cal => "the benchmark was left out: it was made on another PC, run it here",
            None => "no benchmark in the file",
        };
        drop(s);
        self.changed();
        Ok(format!(
            "{placed} fan{} placed, {} header count{} set, {bench}.",
            if placed == 1 { "" } else { "s" },
            counts.len(),
            if counts.len() == 1 { "" } else { "s" }
        ))
    }

    pub fn ignored_fans(&self) -> Vec<String> {
        self.shared.lock().unwrap().settings.ignored_fans.clone()
    }

    /// Stops (or starts again) the warnings about a fan, and the mark on it.
    pub fn ignore_fan(&self, id: &str, ignore: bool) {
        let mut s = self.shared.lock().unwrap();
        let there = s.settings.ignored_fans.iter().any(|f| f == id);
        if ignore && !there {
            s.settings.ignored_fans.push(id.to_string());
        } else if !ignore && there {
            s.settings.ignored_fans.retain(|f| f != id);
        } else {
            return;
        }
        drop(s);
        self.changed();
    }

    pub fn monitors(&self) -> Vec<crate::hardware::Monitor> {
        self.shared.lock().unwrap().monitors.clone()
    }

    pub fn set_monitor(&self, id: &str, percent: u8) -> Result<(), String> {
        if !self.shared.lock().unwrap().monitors.iter().any(|m| m.id == id) {
            return Err("No such screen.".into());
        }
        self.hw.set_monitor(id, percent)?;
        if let Some(m) = self.shared.lock().unwrap().monitors.iter_mut().find(|m| m.id == id) {
            m.percent = percent;
        }
        Ok(())
    }

    /// One light for every light (the same colour on the whole PC).
    pub fn set_all_lights(&self, light: Light) {
        let mut s = self.shared.lock().unwrap();
        s.settings.same_light = true;
        s.settings.lights.insert(EVERY.into(), light);
        drop(s);
        self.changed();
    }

    /// One choice for every light, or each its own. Going to one takes the last one made for all, else what the first light shows; going back gives each
    /// light its own again.
    pub fn set_same_light(&self, same: bool) {
        let mut s = self.shared.lock().unwrap();
        if s.settings.same_light == same {
            return;
        }
        if same && !s.settings.lights.contains_key(EVERY) {
            let Some(first) = s.snapshot.lights.first().cloned() else { return };
            let light = s.settings.light_of(&first.id).unwrap_or(first.light);
            s.settings.lights.insert(EVERY.into(), light);
        }
        s.settings.same_light = same;
        drop(s);
        self.changed();
    }

    pub fn same_light(&self) -> bool {
        self.shared.lock().unwrap().settings.same_light
    }

    /// The choice for every light, when one was made.
    pub fn every_light(&self) -> Option<Light> {
        self.shared.lock().unwrap().settings.lights.get(EVERY).copied()
    }

    /// Keeps every light, and the fan profile that is chosen, under a name.
    pub fn save_scene(&self, name: &str) -> Result<(), String> {
        let name = name.trim();
        if name.is_empty() || name.len() > 40 {
            return Err("Choose a name of 1 to 40 characters.".into());
        }
        let mut s = self.shared.lock().unwrap();
        let mut lights: Vec<(String, Light)> = s
            .snapshot
            .lights
            .iter()
            .map(|z| (z.id.clone(), s.settings.light_of(&z.id).unwrap_or(z.light)))
            .collect();
        lights.sort_by(|a, b| a.0.cmp(&b.0));
        let profile = s.settings.profile.clone();
        s.settings.scenes.insert(name.to_string(), Scene { lights, profile });
        drop(s);
        self.changed();
        Ok(())
    }

    pub fn apply_scene(&self, name: &str) -> Result<(), String> {
        let mut s = self.shared.lock().unwrap();
        let scene = s.settings.scenes.get(name).cloned().ok_or("No such scene.")?;
        // a scene of one colour is one colour for every light, those that were not there when it was kept too
        let first = scene.lights.first().map(|(_, l)| *l);
        s.settings.same_light = scene.lights.iter().all(|(_, l)| Some(*l) == first) && first.is_some();
        match first {
            Some(light) if s.settings.same_light => {
                s.settings.lights.insert(EVERY.into(), light);
            }
            _ => {
                s.settings.lights.remove(EVERY);
                s.settings.lights.extend(scene.lights);
            }
        }
        // a scene is a choice of the player: lights that followed a temperature stop
        s.settings.follow_on = false;
        if let Some(profile) = scene.profile {
            // a profile that is gone, or Smart without its benchmark, does not stop the lights
            let _ = apply_profile_to(&mut s, &profile);
        }
        drop(s);
        self.changed();
        Ok(())
    }

    pub fn delete_scene(&self, name: &str) {
        if self.shared.lock().unwrap().settings.scenes.remove(name).is_some() {
            self.changed();
        }
    }

    pub fn scenes(&self) -> Vec<(String, Option<String>)> {
        let s = self.shared.lock().unwrap();
        let mut v: Vec<(String, Option<String>)> = s.settings.scenes.iter().map(|(n, sc)| (n.clone(), sc.profile.clone())).collect();
        v.sort();
        v
    }

    pub fn follow(&self) -> (Option<Follow>, bool) {
        let s = self.shared.lock().unwrap();
        (s.settings.follow.clone(), s.settings.follow_on)
    }

    /// What each light does when lights follow a temperature, and whether a warning turns them red.
    pub fn zone_follow(&self) -> (HashMap<String, String>, bool) {
        let s = self.shared.lock().unwrap();
        (s.settings.zone_follow.clone(), !s.settings.danger_red_off)
    }

    /// `zones`: a preset's id or `off` for a light; anything else puts it back on the general rule.
    pub fn set_zone_follow(&self, zones: HashMap<String, String>, danger_red: bool) {
        let known = crate::automation::presets();
        let mut s = self.shared.lock().unwrap();
        s.settings.zone_follow = zones
            .into_iter()
            .filter(|(_, c)| c == "off" || known.iter().any(|p| p.id == *c))
            .collect();
        s.settings.danger_red_off = !danger_red;
        drop(s);
        self.changed();
    }

    /// Shows the danger colour on the lights for a few seconds, so that the player knows what a warning will look like.
    pub fn preview_danger(&self) {
        self.shared.lock().unwrap().danger_preview = Some(Instant::now() + Duration::from_secs(5));
    }

    pub fn set_follow(&self, follow: Option<Follow>, on: bool) {
        let mut s = self.shared.lock().unwrap();
        if follow.is_some() {
            s.settings.follow = follow;
        }
        s.settings.follow_on = on && s.settings.follow.is_some();
        drop(s);
        self.changed();
    }

    /// The readings kept minute by minute: `(unix seconds, value)` for the last `minutes` minutes.
    pub fn minutes(&self, id: &str, minutes: usize) -> Vec<(u64, f32)> {
        self.shared.lock().unwrap().minutes.series(id, minutes)
    }

    pub fn minute_ids(&self) -> Vec<String> {
        self.shared.lock().unwrap().minutes.ids()
    }

    fn changed(&self) {
        self.unsaved.store(true, Ordering::Relaxed);
        self.wake.store(true, Ordering::Relaxed);
    }

    /// Installs the driver the motherboard's chip needs (see `Hardware::install_driver`).
    pub fn install_driver(&self) {
        self.hw.install_driver();
        self.changed();
    }

    /// Gives every fan back to its device (Nordath Control is ending).
    pub fn restore(&self) {
        self.hw.restore();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hardware::Demo;

    fn fan(zone: Zone, floor: u8) -> Fan {
        Fan {
            id: "f".into(),
            name: "Fan".into(),
            zone,
            pump: false,
            rpm: None,
            percent: None,
            controllable: true,
            floor,
        }
    }

    fn temp(id: &str, value: f32) -> Sensor {
        Sensor {
            id: id.into(),
            name: "Temperature".into(),
            group: "x".into(),
            kind: Kind::Temp,
            value,
        }
    }

    #[test]
    fn a_curve_is_a_straight_line_between_its_points() {
        let c = default_curve();
        assert_eq!(curve_percent(&c, 10.0), 30);
        assert_eq!(curve_percent(&c, 40.0), 35);
        assert_eq!(curve_percent(&c, 57.5), 50);
        assert_eq!(curve_percent(&c, 99.0), 100);
        assert_eq!(curve_percent(&[], 50.0), 100);
    }

    #[test]
    fn the_target_keeps_to_the_floor_and_goes_full_when_hot() {
        let f = fan(Zone::Gpu, 30);
        let hot = [temp("gpu0-temp", 90.0)];
        let cool = [temp("gpu0-temp", 20.0)];
        let mut s = FanSetting::default();
        assert_eq!(target(&s, &f, &cool), None, "auto leaves the fan to the device");
        s.mode = Mode::Fixed;
        s.fixed = 5;
        assert_eq!(target(&s, &f, &cool), Some(30), "a fixed speed is never under the floor");
        assert_eq!(target(&s, &f, &hot), Some(100), "hot means full speed whatever speed was fixed");
        assert_eq!(target(&s, &f, &[]), Some(30), "a fixed speed needs no temperature");
        s.mode = Mode::Curve;
        s.curve = vec![(30.0, 0), (80.0, 60)];
        assert_eq!(target(&s, &f, &cool), Some(30));
        s.curve = vec![(30.0, 10), (95.0, 10)];
        assert_eq!(target(&s, &f, &hot), Some(100), "hot means full speed whatever the curve says");
        assert_eq!(
            target(&s, &f, &[]),
            None,
            "no temperature to follow: the fan goes back to the device"
        );
    }

    #[test]
    fn a_curve_follows_the_sensor_that_fits_the_fan() {
        let sensors = [temp("cpu-temp", 50.0), temp("gpu0-temp", 60.0), temp("liquid-temp", 33.0)];
        assert_eq!(default_source(&fan(Zone::Gpu, 0), &sensors).unwrap().id, "gpu0-temp");
        assert_eq!(default_source(&fan(Zone::Cooler, 0), &sensors).unwrap().id, "liquid-temp");
        assert_eq!(default_source(&fan(Zone::Case, 0), &sensors).unwrap().id, "cpu-temp");
    }

    #[test]
    fn the_choices_survive_a_trip_through_the_file_and_a_damaged_file_is_harmless() {
        let mut s = Settings::default();
        s.fans.insert(
            "gpu0-fan".into(),
            FanSetting {
                mode: Mode::Curve,
                fixed: 60,
                source: Some("gpu0-temp".into()),
                curve: vec![(30.0, 20), (70.0, 80)],
                follow: Some("case-rear".into()),
            },
        );
        s.profiles
            .insert("mine".into(), HashMap::from([("case-rear".to_string(), FanSetting::default())]));
        s.profile = Some("mine".into());
        s.lights.insert(
            "kb".into(),
            Light {
                effect: Effect::Breathing,
                color: [1, 2, 3],
                color2: [4, 5, 6],
                brightness: 40,
            },
        );
        assert_eq!(Settings::from_json(&s.to_json()), s);
        let broken = json!({"fans": {"a": {"mode": "warp", "curve": [[1]]}}, "lights": {"b": {"effect": "x"}}});
        let r = Settings::from_json(&broken);
        assert_eq!(r.fans["a"].mode, Mode::Auto);
        assert_eq!(r.fans["a"].curve, default_curve());
        assert!(r.lights.is_empty());
    }

    #[test]
    fn a_found_fan_runs_at_full_speed_for_a_while_and_then_goes_back() {
        let hw = Demo::new();
        let shared = Mutex::new(Shared::default());
        let mut applied = Applied::default();
        step(&hw, &shared, &mut applied);
        let own = hw.fans().iter().find(|f| f.id == "case-rear").unwrap().percent;
        shared
            .lock()
            .unwrap()
            .locating
            .insert("case-rear".into(), Instant::now() + Duration::from_secs(60));
        step(&hw, &shared, &mut applied);
        assert_eq!(hw.fans().iter().find(|f| f.id == "case-rear").unwrap().percent, Some(100));
        // time is up, and nothing was saved for this fan: it goes back to its device
        shared.lock().unwrap().locating.insert("case-rear".into(), Instant::now());
        step(&hw, &shared, &mut applied);
        assert_eq!(hw.fans().iter().find(|f| f.id == "case-rear").unwrap().percent, own);
        assert!(shared.lock().unwrap().settings.fans.is_empty());
    }

    #[test]
    fn a_step_drives_the_fans_and_the_lights_to_the_choices_and_only_then() {
        let hw = Demo::new();
        let shared = Mutex::new(Shared::default());
        let mut applied = Applied::default();
        step(&hw, &shared, &mut applied);
        assert!(shared.lock().unwrap().snapshot.loaded);
        let own = hw.fans().iter().find(|f| f.id == "case-rear").unwrap().percent;
        {
            let mut s = shared.lock().unwrap();
            s.settings.fans.insert(
                "case-rear".into(),
                FanSetting {
                    mode: Mode::Fixed,
                    fixed: 77,
                    ..FanSetting::default()
                },
            );
            s.settings.lights.insert(
                "kb".into(),
                Light {
                    effect: Effect::Off,
                    ..Light::default()
                },
            );
        }
        step(&hw, &shared, &mut applied);
        assert_eq!(hw.fans().iter().find(|f| f.id == "case-rear").unwrap().percent, Some(77));
        assert_eq!(hw.lights().iter().find(|z| z.id == "kb").unwrap().light.effect, Effect::Off);
        assert_ne!(own, Some(77));
        // back to auto: the demo fan goes back to its own speed
        shared.lock().unwrap().settings.fans.get_mut("case-rear").unwrap().mode = Mode::Auto;
        step(&hw, &shared, &mut applied);
        assert_eq!(hw.fans().iter().find(|f| f.id == "case-rear").unwrap().percent, own);
    }

    #[test]
    fn one_colour_for_every_light_holds_for_the_ones_that_show_up_later_and_matches_their_leds() {
        let rig = Desk::new();
        let shared = Mutex::new(Shared::default());
        let mut applied = Applied::default();
        {
            let mut s = shared.lock().unwrap();
            s.settings.lights.insert(EVERY.into(), red());
            s.settings.matches.insert("b".into(), [50, 100, 100]);
        }
        rig.deaf.store(2, Ordering::SeqCst);
        step(rig.as_ref(), &shared, &mut applied);
        assert!(rig.lit.lock().unwrap().is_empty(), "both refused");
        // they are told again
        step(rig.as_ref(), &shared, &mut applied);
        let lit = rig.lit.lock().unwrap().clone();
        assert_eq!((lit["a"].color, lit["b"].color), ([255, 0, 0], [128, 0, 0]));
        assert_eq!(lit["a"].brightness, lit["b"].brightness);
        // a light that never takes it is not asked for ever
        shared.lock().unwrap().settings.lights.insert(EVERY.into(), Light::default());
        rig.deaf.store(100, Ordering::SeqCst);
        for _ in 0..10 {
            step(rig.as_ref(), &shared, &mut applied);
        }
        assert_eq!(rig.deaf.load(Ordering::SeqCst), 94);
        // the file keeps them, and nonsense is left out
        let mut s = shared.lock().unwrap().settings.to_json();
        s["lightMatch"]["c"] = json!([0, 100, 100]);
        s["lightMatch"]["d"] = json!([90, 100]);
        let back = Settings::from_json(&s);
        assert_eq!(back.matches, HashMap::from([("b".to_string(), [50, 100, 100])]));
        assert_eq!(back.lights[EVERY], Light::default());
        assert!(!back.same_light);
        s.as_object_mut().unwrap().remove("sameLight");
        assert!(Settings::from_json(&s).same_light);
    }

    #[test]
    fn one_colour_for_all_and_one_each_are_two_modes_and_each_is_kept() {
        let rig = Desk::new();
        let hub = Hub::start(rig.clone(), None);
        wait("the lights are read", || !hub.snapshot().lights.is_empty());
        let blue = Light {
            color: [0, 0, 255],
            ..red()
        };
        hub.set_light("a", red());
        hub.set_light("b", blue);
        wait("each its own", || rig.lit("a") == Some(red()) && rig.lit("b") == Some(blue));
        // one for all starts from what the first light shows
        hub.set_same_light(true);
        assert!(hub.same_light());
        wait("all alike", || rig.lit("b") == Some(red()));
        let green = Light {
            color: [0, 255, 0],
            ..red()
        };
        hub.set_all_lights(green);
        wait("all green", || rig.lit("a") == Some(green) && rig.lit("b") == Some(green));
        // going back gives each its own again
        hub.set_same_light(false);
        wait("their own again", || rig.lit("a") == Some(red()) && rig.lit("b") == Some(blue));
        // one light set alone (by an assistant) leaves the others as they are
        hub.set_all_lights(green);
        hub.set_light("a", blue);
        assert!(!hub.same_light());
        wait("only that one", || rig.lit("a") == Some(blue) && rig.lit("b") == Some(green));
        // a scene brings its mode back with it
        hub.save_scene("two").unwrap();
        hub.set_all_lights(red());
        hub.save_scene("one").unwrap();
        hub.apply_scene("two").unwrap();
        assert!(!hub.same_light());
        hub.apply_scene("one").unwrap();
        assert!(hub.same_light() && hub.every_light() == Some(red()));
    }

    #[test]
    fn a_fan_copies_the_choice_of_the_fan_it_follows_and_keeps_its_own_floor() {
        let hw = Demo::new();
        let fans = hw.fans();
        let sensors = hw.sensors();
        let mut set = HashMap::new();
        set.insert(
            "case-rear".to_string(),
            FanSetting {
                mode: Mode::Fixed,
                fixed: 10,
                ..FanSetting::default()
            },
        );
        set.insert(
            "case-front".to_string(),
            FanSetting {
                follow: Some("case-rear".into()),
                ..FanSetting::default()
            },
        );
        let copy = effective(&set, &fans, &sensors, "case-front").unwrap();
        assert_eq!((copy.mode, copy.fixed, copy.follow.clone()), (Mode::Fixed, 10, None));
        // the follower's own floor still holds
        let front = fans.iter().find(|f| f.id == "case-front").unwrap();
        assert!(target(&copy, front, &sensors).unwrap() >= front.floor);
        // a leader that is not there, or a fan that follows itself: the fan keeps its own choice
        set.get_mut("case-front").unwrap().follow = Some("nobody".into());
        assert_eq!(effective(&set, &fans, &sensors, "case-front").unwrap().follow, None);
    }

    #[test]
    fn a_fan_cannot_follow_itself_or_a_fan_that_follows() {
        let hw: Arc<dyn Hardware> = Arc::new(Demo::new());
        let hub = Hub::start(hw, None);
        let own = |follow: &str| FanSetting {
            follow: Some(follow.into()),
            ..FanSetting::default()
        };
        hub.set_fan_setting("a", own("a"));
        assert_eq!(hub.fan_setting("a").follow, None);
        hub.set_fan_setting("b", own("c"));
        hub.set_fan_setting("a", own("b"));
        assert_eq!(hub.fan_setting("a").follow, None, "b follows c already");
        // a leader that starts to follow lets go of those that followed it
        hub.set_fan_setting("x", own("y"));
        hub.set_fan_setting("y", own("z"));
        assert_eq!(hub.fan_setting("x").follow, None);
    }

    #[test]
    fn profiles_set_every_fan_that_can_be_driven() {
        let hw = Demo::new();
        let fans = hw.fans();
        let silent = builtin_profile("silent", &fans).unwrap();
        assert!(fans.iter().filter(|f| f.controllable).all(|f| silent[&f.id].mode == Mode::Curve));
        assert!(fans.iter().filter(|f| !f.controllable).all(|f| !silent.contains_key(&f.id)));
        assert!(builtin_profile("auto", &fans).unwrap().values().all(|s| s.mode == Mode::Auto));
        assert!(builtin_profile("nope", &fans).is_none());
        // even the quietest profile keeps a fan above its floor
        let sensors = hw.sensors();
        for f in fans.iter().filter(|f| f.controllable) {
            assert!(target(&silent[&f.id], f, &sensors).is_none_or(|p| p >= f.floor));
        }
    }

    #[test]
    fn the_fixed_profile_gives_every_fan_one_speed_and_leaves_the_pump() {
        let fans = Demo::new().fans();
        let fixed = builtin_profile("fixed:35", &fans).unwrap();
        assert!(fans.iter().any(|f| f.controllable && f.pump));
        for f in fans.iter().filter(|f| f.controllable) {
            let s = &fixed[&f.id];
            if f.pump {
                assert_eq!(s.mode, Mode::Auto);
            } else {
                assert_eq!((s.mode, s.fixed), (Mode::Fixed, 35));
            }
        }
        assert!(builtin_profile("fixed", &fans).unwrap().values().any(|s| s.fixed == 50));
        for wrong in ["fixed:", "fixed:101", "fixed:-1", "fixed:x", "fixed35"] {
            assert!(builtin_profile(wrong, &fans).is_none(), "{wrong}");
        }
    }

    #[test]
    fn super_silent_keeps_the_fans_at_their_minimum_until_the_processor_nears_80() {
        let fans = Demo::new().fans();
        let chosen = builtin_profile("super silent", &fans).unwrap();
        // the liquid stays cool in every case: it is the processor that counts
        let at = |f: &Fan, cpu: f32| target(&chosen[&f.id], f, &[temp("liquid-temp", 35.0), temp("cpu-temp", cpu)]);
        for f in fans.iter().filter(|f| f.controllable) {
            if f.zone == Zone::Gpu {
                assert_eq!(chosen[&f.id].mode, Mode::Smart);
                continue;
            }
            assert_eq!(at(f, 40.0), Some(f.floor));
            assert_eq!(at(f, 70.0), Some(f.floor));
            assert_eq!(at(f, 80.0), Some(f.floor.max(50)));
            assert_eq!(at(f, HOT), Some(100));
        }
    }

    #[test]
    fn a_scene_brings_back_the_fixed_speed_it_kept() {
        let hub = Hub::start(Arc::new(Demo::new()), None);
        wait("loaded", || hub.snapshot().loaded);
        let id = hub.snapshot().fans.iter().find(|f| f.controllable && !f.pump).unwrap().id.clone();
        hub.apply_profile("fixed:35").unwrap();
        hub.save_scene("Night").unwrap();
        hub.apply_profile("fixed:80").unwrap();
        assert_eq!(hub.fan_setting(&id).fixed, 80);
        hub.apply_scene("Night").unwrap();
        assert_eq!(hub.fan_setting(&id).fixed, 35);
        assert_eq!(hub.profile_names().1.as_deref(), Some("fixed:35"));
        assert!(hub.save_profile("fixed:60").is_err() && hub.save_profile("Fixed").is_err());
    }

    #[test]
    fn a_profile_is_applied_and_kept_by_name() {
        let hw: Arc<dyn Hardware> = Arc::new(Demo::new());
        let hub = Hub::start(hw, None);
        for _ in 0..100 {
            if hub.snapshot().loaded {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        hub.apply_profile("performance").unwrap();
        let id = hub.snapshot().fans.iter().find(|f| f.controllable).unwrap().id.clone();
        assert_eq!(hub.fan_setting(&id).mode, Mode::Curve);
        assert_eq!(hub.profile_names().1.as_deref(), Some("performance"));
        hub.save_profile("Night").unwrap();
        assert!(hub.save_profile("silent").is_err(), "a name of Nordath Control's own");
        hub.apply_profile("auto").unwrap();
        assert_eq!(hub.fan_setting(&id).mode, Mode::Auto);
        hub.apply_profile("Night").unwrap();
        assert_eq!(hub.fan_setting(&id).mode, Mode::Curve);
        // a fan changed by hand ends the profile
        hub.set_fan_setting(&id, FanSetting::default());
        assert_eq!(hub.profile_names().1, None);
        hub.delete_profile("Night");
        assert!(hub.apply_profile("Night").is_err());
    }

    #[test]
    fn a_fan_test_runs_the_speed_and_then_says_whether_the_fan_turned() {
        let hw = Demo::new();
        let shared = Mutex::new(Shared::default());
        let mut applied = Applied::default();
        step(&hw, &shared, &mut applied);
        shared.lock().unwrap().tests.insert(
            "case-rear".into(),
            TestState::Running {
                percent: 60,
                until: Instant::now() + Duration::from_secs(60),
            },
        );
        step(&hw, &shared, &mut applied);
        assert_eq!(hw.fans().iter().find(|f| f.id == "case-rear").unwrap().percent, Some(60));
        // time is up: the answer is kept, and the fan goes back to its device
        shared.lock().unwrap().tests.insert(
            "case-rear".into(),
            TestState::Running {
                percent: 60,
                until: Instant::now(),
            },
        );
        step(&hw, &shared, &mut applied);
        let done = shared.lock().unwrap().tests["case-rear"].clone();
        assert!(matches!(done, TestState::Done { percent: 60, ok: true, .. }), "{done:?}");
        step(&hw, &shared, &mut applied);
        assert_ne!(hw.fans().iter().find(|f| f.id == "case-rear").unwrap().percent, Some(60));
    }

    /// A made-up machine: a processor whose temperature and power are set by the test, two fans and a pump that remember what they were asked.
    struct Rig {
        temp: Mutex<f32>,
        power: Mutex<f32>,
        /// The graphics card's temperature and power, when it has any.
        gpu: Mutex<Option<(f32, f32)>>,
        /// What the case fan reads.
        rpm: Mutex<u32>,
        asked: Mutex<HashMap<String, Option<u8>>>,
    }

    impl Rig {
        fn new(temp: f32, power: f32) -> Rig {
            Rig {
                temp: Mutex::new(temp),
                power: Mutex::new(power),
                gpu: Mutex::new(None),
                rpm: Mutex::new(900),
                asked: Mutex::default(),
            }
        }
    }

    impl Hardware for Rig {
        fn sensors(&self) -> Vec<Sensor> {
            let mut gpu = Vec::new();
            if let Some((t, w)) = *self.gpu.lock().unwrap() {
                gpu.push(temp("gpu0-temp", t));
                gpu.push(Sensor {
                    id: "gpu0-power".into(),
                    name: "Power".into(),
                    group: "Graphics card".into(),
                    kind: Kind::Watts,
                    value: w,
                });
            }
            let mut all = vec![
                temp("cpu-temp", *self.temp.lock().unwrap()),
                Sensor {
                    id: "cpu-power".into(),
                    name: "Power".into(),
                    group: "Processor".into(),
                    kind: Kind::Watts,
                    value: *self.power.lock().unwrap(),
                },
            ];
            all.extend(gpu);
            all
        }
        fn fans(&self) -> Vec<Fan> {
            let mut pump = fan(Zone::Cooler, 60);
            pump.id = "pump".into();
            pump.pump = true;
            let mut card = fan(Zone::Gpu, 30);
            card.id = "card".into();
            let mut case = fan(Zone::Case, 20);
            case.id = "case".into();
            case.rpm = Some(*self.rpm.lock().unwrap());
            vec![case, pump, card]
        }
        fn set_fan(&self, id: &str, percent: Option<u8>) -> Result<(), String> {
            self.asked.lock().unwrap().insert(id.to_string(), percent);
            Ok(())
        }
        fn lights(&self) -> Vec<LightZone> {
            Vec::new()
        }
        fn set_light(&self, _id: &str, _light: Light) -> Result<(), String> {
            Ok(())
        }
        fn restore(&self) {}
    }

    fn smart_settings(shared: &Mutex<Shared>, calibrated: bool) {
        let mut s = shared.lock().unwrap();
        for id in ["case", "pump", "card"] {
            s.settings.fans.insert(
                id.into(),
                FanSetting {
                    mode: Mode::Smart,
                    ..FanSetting::default()
                },
            );
        }
        if calibrated {
            s.settings.calibration = Some(Calibration {
                t0: 25.0,
                resistance: vec![(30, 0.45), (55, 0.33), (100, 0.24)],
                fans: Default::default(),
                made: "2026-12-19".into(),
                weights: Default::default(),
                pump_floor: smart::PUMP_MIN,
                radiator: Vec::new(),
            });
        }
    }

    #[test]
    fn smart_mode_leaves_the_fans_to_their_devices_until_there_is_a_benchmark() {
        let rig = Rig::new(40.0, 30.0);
        let shared = Mutex::new(Shared::default());
        smart_settings(&shared, false);
        let mut applied = Applied::default();
        step(&rig, &shared, &mut applied);
        let asked = rig.asked.lock().unwrap();
        assert!(asked.get("case").copied().flatten().is_none());
        assert!(asked.get("pump").copied().flatten().is_none());
        // the card's fans are left to it while it is cool (no readings of it here)
        assert!(asked.get("card").copied().flatten().is_none());
    }

    #[test]
    fn smart_mode_runs_the_cooling_fans_quietly_and_keeps_the_pump_up() {
        let rig = Rig::new(38.0, 20.0);
        let shared = Mutex::new(Shared::default());
        smart_settings(&shared, true);
        let mut applied = Applied::default();
        step(&rig, &shared, &mut applied);
        let asked = rig.asked.lock().unwrap().clone();
        let case = asked["case"].expect("driven");
        let pump = asked["pump"].expect("driven");
        assert!((20..=40).contains(&case), "{case}");
        assert!(pump >= smart::PUMP_MIN, "{pump}");
        assert!(shared.lock().unwrap().snapshot.smart.percent.is_some());
    }

    #[test]
    fn the_benchmark_orders_the_fans_loads_the_processor_and_ends_on_a_reading_it_cannot_take() {
        let rig = Rig::new(40.0, 20.0);
        let shared = Mutex::new(Shared::default());
        shared.lock().unwrap().smart.run = Some(Run::new("today".into()));
        let mut applied = Applied::default();
        step(&rig, &shared, &mut applied);
        {
            let asked = rig.asked.lock().unwrap();
            assert_eq!(asked["case"], Some(55));
            assert_eq!(asked["pump"], Some(smart::pump_speed()));
            // the card is not part of it
            assert!(!asked.contains_key("card"));
        }
        assert!(shared.lock().unwrap().snapshot.smart.running.is_some());
        // the temperature can no longer be read: it stops, says why, and the load is gone
        let blind = BlindRig(rig);
        step(&blind, &shared, &mut applied);
        let s = shared.lock().unwrap();
        assert!(s.smart.run.is_none() && s.smart.load.is_none());
        assert!(s.snapshot.smart.error.is_some());
        assert!(s.settings.calibration.is_none());
    }

    /// The same machine with no sensors.
    struct BlindRig(Rig);

    impl Hardware for BlindRig {
        fn sensors(&self) -> Vec<Sensor> {
            Vec::new()
        }
        fn fans(&self) -> Vec<Fan> {
            self.0.fans()
        }
        fn set_fan(&self, id: &str, percent: Option<u8>) -> Result<(), String> {
            self.0.set_fan(id, percent)
        }
        fn lights(&self) -> Vec<LightZone> {
            Vec::new()
        }
        fn set_light(&self, _id: &str, _light: Light) -> Result<(), String> {
            Ok(())
        }
        fn restore(&self) {}
    }

    /// The same machine with a motherboard chip that was never tried: driven only when it is allowed.
    struct UntestedRig(Rig, std::sync::atomic::AtomicBool);

    impl Hardware for UntestedRig {
        fn sensors(&self) -> Vec<Sensor> {
            self.0.sensors()
        }
        fn fans(&self) -> Vec<Fan> {
            let mut fans = self.0.fans();
            let allowed = self.1.load(std::sync::atomic::Ordering::SeqCst);
            fans.iter_mut().for_each(|f| f.controllable &= allowed);
            fans
        }
        fn set_fan(&self, id: &str, percent: Option<u8>) -> Result<(), String> {
            self.0.set_fan(id, percent)
        }
        fn allow_untested(&self, allow: bool) {
            if self.1.swap(allow, std::sync::atomic::Ordering::SeqCst) && !allow {
                self.0.restore();
            }
        }
        fn lights(&self) -> Vec<LightZone> {
            Vec::new()
        }
        fn set_light(&self, _id: &str, _light: Light) -> Result<(), String> {
            Ok(())
        }
        fn restore(&self) {}
    }

    #[test]
    fn a_chip_never_tried_is_driven_only_when_the_player_allows_it() {
        let rig = UntestedRig(Rig::new(38.0, 20.0), Default::default());
        let shared = Mutex::new(Shared::default());
        shared.lock().unwrap().settings.fans.insert(
            "case".into(),
            FanSetting {
                mode: Mode::Fixed,
                fixed: 70,
                ..FanSetting::default()
            },
        );
        let mut applied = Applied::default();
        let asked = |rig: &UntestedRig| rig.0.asked.lock().unwrap().remove("case").flatten();
        step(&rig, &shared, &mut applied);
        assert_eq!(asked(&rig), None);
        shared.lock().unwrap().settings.drive_untested = true;
        step(&rig, &shared, &mut applied);
        assert_eq!(asked(&rig), Some(70));
        shared.lock().unwrap().settings.drive_untested = false;
        step(&rig, &shared, &mut applied);
        assert_eq!(asked(&rig), None);
        // allowed again: asked again, though the choice never changed
        shared.lock().unwrap().settings.drive_untested = true;
        step(&rig, &shared, &mut applied);
        assert_eq!(asked(&rig), Some(70));
    }

    #[test]
    fn a_header_marked_as_a_pump_is_never_slow() {
        let rig = Rig::new(38.0, 20.0);
        let shared = Mutex::new(Shared::default());
        {
            let mut s = shared.lock().unwrap();
            s.settings.pumps.push("case".into());
            s.settings.pumps.push("card".into());
            s.settings.fans.insert(
                "case".into(),
                FanSetting {
                    mode: Mode::Fixed,
                    fixed: 25,
                    ..FanSetting::default()
                },
            );
        }
        step(&rig, &shared, &mut Applied::default());
        assert_eq!(rig.asked.lock().unwrap()["case"], Some(PUMP_FLOOR));
        let s = shared.lock().unwrap();
        let of = |id: &str| s.snapshot.fans.iter().find(|f| f.id == id).unwrap();
        assert!(of("case").pump && of("case").zone == Zone::Cooler);
        // a graphics card's fans are not a pump, whatever the file says
        assert!(!of("card").pump);
    }

    #[test]
    fn the_pumps_and_the_permission_are_kept_in_the_file() {
        let s = Settings {
            pumps: vec!["board-fan3".into()],
            drive_untested: true,
            ..Settings::default()
        };
        assert_eq!(Settings::from_json(&s.to_json()), s);
        let odd = Settings::from_json(&json!({"pumps": "all", "driveUntested": "yes"}));
        assert!(odd.pumps.is_empty() && !odd.drive_untested);
    }

    #[test]
    fn the_benchmark_will_not_start_without_the_readings_it_needs() {
        let blind = BlindRig(Rig::new(40.0, 20.0));
        let hub = Hub::start(Arc::new(blind), None);
        std::thread::sleep(Duration::from_millis(300));
        assert!(hub.start_benchmark().is_err());
    }

    #[test]
    fn the_calibration_is_kept_in_the_file_and_a_bad_one_is_dropped() {
        let s = Settings {
            calibration: Some(Calibration {
                t0: 24.0,
                resistance: vec![(30, 0.4), (100, 0.2)],
                fans: Default::default(),
                made: "2026-12-19".into(),
                weights: Default::default(),
                pump_floor: smart::PUMP_MIN,
                radiator: Vec::new(),
            }),
            ..Settings::default()
        };
        assert_eq!(Settings::from_json(&s.to_json()), s);
        let mut v = s.to_json();
        v["calibration"]["resistance"] = json!([[30, 0.1], [100, 0.5]]);
        assert!(Settings::from_json(&v).calibration.is_none());
    }

    #[test]
    fn the_benchmarks_made_are_kept_in_the_file_and_only_the_latest_few() {
        let cal = |made: &str, r: f32| Calibration {
            t0: 24.0,
            resistance: vec![(30, r), (100, r / 2.0)],
            fans: Default::default(),
            made: made.into(),
            weights: Default::default(),
            pump_floor: smart::PUMP_MIN,
            radiator: Vec::new(),
        };
        let mut s = Settings::default();
        for i in 0..(KEEP_RUNS + 3) {
            s.runs.push(BenchRun {
                cal: cal(&format!("day {i}"), 0.4),
                placed: i,
            });
        }
        // the file keeps the newest ones, in order, and a damaged one is left out
        let mut v = s.to_json();
        v["runs"][KEEP_RUNS + 2]["cal"]["resistance"] = json!([[30, 0.1], [100, 0.5]]);
        let back = Settings::from_json(&v);
        assert_eq!(back.runs.len(), KEEP_RUNS);
        assert_eq!(back.runs[0].cal.made, "day 2");
        assert_eq!(back.runs.last().unwrap().cal.made, format!("day {}", KEEP_RUNS + 1));
        assert_eq!(back.runs[0].placed, 2);
    }

    #[test]
    fn the_date_is_made_without_a_calendar() {
        let d = today();
        assert_eq!(d.len(), 10);
        assert!(d.starts_with("20"), "{d}");
    }

    #[test]
    fn the_graphics_cards_fans_on_smart_are_driven_only_while_the_card_works() {
        let rig = Rig::new(40.0, 20.0);
        let shared = Mutex::new(Shared::default());
        smart_settings(&shared, true);
        let mut applied = Applied::default();
        // cool and idle: left to the card
        *rig.gpu.lock().unwrap() = Some((38.0, 30.0));
        step(&rig, &shared, &mut applied);
        assert!(rig.asked.lock().unwrap().get("card").copied().flatten().is_none());
        // a game
        *rig.gpu.lock().unwrap() = Some((68.0, 420.0));
        step(&rig, &shared, &mut applied);
        let card = rig.asked.lock().unwrap()["card"].expect("driven now");
        assert!(card >= 35, "{card}");
        assert!(shared.lock().unwrap().snapshot.smart.gpu_percent.is_some());
    }

    #[test]
    fn a_fan_that_reads_nothing_after_being_asked_to_turn_is_reported_and_warned_about() {
        let rig = Rig::new(40.0, 20.0);
        let shared = Mutex::new(Shared::default());
        {
            let mut s = shared.lock().unwrap();
            s.settings.fans.insert(
                "case".into(),
                FanSetting {
                    mode: Mode::Fixed,
                    fixed: 60,
                    ..FanSetting::default()
                },
            );
        }
        let mut applied = Applied::default();
        // it turned a moment ago, then stops
        step(&rig, &shared, &mut applied);
        *rig.rpm.lock().unwrap() = 0;
        step(&rig, &shared, &mut applied);
        // too early to judge
        assert!(shared.lock().unwrap().snapshot.health.is_empty());
        // it has been at 60% for a minute now
        let long_ago = Instant::now()
            .checked_sub(Duration::from_secs(60))
            .expect("a clock that has run for a minute");
        shared.lock().unwrap().asked_since.insert("case".into(), (Some(60), long_ago));
        step(&rig, &shared, &mut applied);
        assert_eq!(shared.lock().unwrap().snapshot.health.get("case"), Some(&Health::Stalled));
        // it turns again
        *rig.rpm.lock().unwrap() = 1200;
        step(&rig, &shared, &mut applied);
        assert!(!shared.lock().unwrap().snapshot.health.contains_key("case"));
    }

    #[test]
    fn an_ignored_fan_is_not_judged_and_can_be_watched_again() {
        let rig = Rig::new(40.0, 20.0);
        let shared = Mutex::new(Shared::default());
        shared.lock().unwrap().settings.fans.insert(
            "case".into(),
            FanSetting {
                mode: Mode::Fixed,
                fixed: 60,
                ..FanSetting::default()
            },
        );
        let mut applied = Applied::default();
        step(&rig, &shared, &mut applied);
        *rig.rpm.lock().unwrap() = 0;
        let long_ago = Instant::now()
            .checked_sub(Duration::from_secs(60))
            .expect("a clock that has run for a minute");
        shared.lock().unwrap().asked_since.insert("case".into(), (Some(60), long_ago));
        shared.lock().unwrap().settings.ignored_fans.push("case".into());
        step(&rig, &shared, &mut applied);
        assert!(shared.lock().unwrap().snapshot.health.is_empty());
        shared.lock().unwrap().settings.ignored_fans.clear();
        step(&rig, &shared, &mut applied);
        assert_eq!(shared.lock().unwrap().snapshot.health.get("case"), Some(&Health::Stalled));
    }

    #[test]
    fn a_header_with_nothing_plugged_in_is_not_a_stalled_fan() {
        let rig = Rig::new(40.0, 20.0);
        *rig.rpm.lock().unwrap() = 0;
        let shared = Mutex::new(Shared::default());
        shared.lock().unwrap().settings.fans.insert(
            "case".into(),
            FanSetting {
                mode: Mode::Fixed,
                fixed: 60,
                ..FanSetting::default()
            },
        );
        let mut applied = Applied::default();
        step(&rig, &shared, &mut applied);
        let long_ago = Instant::now()
            .checked_sub(Duration::from_secs(60))
            .expect("a clock that has run for a minute");
        shared.lock().unwrap().asked_since.insert("case".into(), (Some(60), long_ago));
        step(&rig, &shared, &mut applied);
        assert!(shared.lock().unwrap().snapshot.health.is_empty(), "it was never seen turning");
    }

    #[test]
    fn a_fan_far_under_its_benchmark_speed_is_weak() {
        let rig = Rig::new(40.0, 20.0);
        let shared = Mutex::new(Shared::default());
        {
            let mut s = shared.lock().unwrap();
            s.settings.fans.insert(
                "case".into(),
                FanSetting {
                    mode: Mode::Fixed,
                    fixed: 70,
                    ..FanSetting::default()
                },
            );
            let mut cal = Calibration {
                t0: 25.0,
                resistance: vec![(30, 0.45), (100, 0.24)],
                fans: Default::default(),
                made: String::new(),
                weights: Default::default(),
                pump_floor: smart::PUMP_MIN,
                radiator: Vec::new(),
            };
            cal.fans.insert("case".into(), vec![(25, 400), (100, 1900)]);
            s.settings.calibration = Some(cal);
        }
        let mut applied = Applied::default();
        *rig.rpm.lock().unwrap() = 500;
        step(&rig, &shared, &mut applied);
        let long_ago = Instant::now()
            .checked_sub(Duration::from_secs(60))
            .expect("a clock that has run for a minute");
        shared.lock().unwrap().asked_since.insert("case".into(), (Some(70), long_ago));
        step(&rig, &shared, &mut applied);
        assert_eq!(shared.lock().unwrap().snapshot.health.get("case"), Some(&Health::Weak));
    }

    #[test]
    fn the_notice_is_kept_and_only_the_current_one_counts() {
        let s = Settings {
            terms: TERMS_VERSION,
            ..Settings::default()
        };
        assert_eq!(Settings::from_json(&s.to_json()).terms, TERMS_VERSION);
        assert_eq!(Settings::from_json(&json!({})).terms, 0, "nothing is accepted by default");
        assert_eq!(Settings::from_json(&json!({"terms": -3})).terms, 0);
        let hub = Hub::start(Arc::new(crate::hardware::Demo::new()), None);
        assert_eq!(hub.terms(), 0);
        assert!(
            hub.accept_terms(TERMS_VERSION + 1).is_err(),
            "a notice that is not the current one is refused"
        );
        assert!(hub.accept_terms(0).is_err());
        assert_eq!(hub.terms(), 0);
        hub.accept_terms(TERMS_VERSION).unwrap();
        assert_eq!(hub.terms(), TERMS_VERSION);
    }

    #[test]
    fn the_options_are_kept() {
        let s = Settings {
            alerts_off: true,
            autostart: true,
            ..Settings::default()
        };
        assert_eq!(Settings::from_json(&s.to_json()), s);
        assert!(!Settings::from_json(&json!({})).alerts_off);
        let s = Settings {
            ignored_fans: vec!["board-fan1".into()],
            ..Settings::default()
        };
        assert_eq!(Settings::from_json(&s.to_json()).ignored_fans, s.ignored_fans);
    }

    /// A made-up machine with two lights, a case fan, and a temperature, all set by the test.
    struct Desk {
        temp: Mutex<f32>,
        lit: Mutex<HashMap<String, Light>>,
        asked: Mutex<HashMap<String, Option<u8>>>,
        /// How many more times a light refuses what it is told.
        deaf: AtomicU32,
    }

    impl Desk {
        fn new() -> Arc<Desk> {
            Arc::new(Desk {
                temp: Mutex::new(40.0),
                lit: Mutex::default(),
                asked: Mutex::default(),
                deaf: AtomicU32::new(0),
            })
        }
        fn lit(&self, id: &str) -> Option<Light> {
            self.lit.lock().unwrap().get(id).copied()
        }
    }

    impl Hardware for Desk {
        fn sensors(&self) -> Vec<Sensor> {
            vec![temp("cpu-temp", *self.temp.lock().unwrap())]
        }
        fn fans(&self) -> Vec<Fan> {
            let mut case = fan(Zone::Case, 20);
            case.id = "case".into();
            vec![case]
        }
        fn set_fan(&self, id: &str, percent: Option<u8>) -> Result<(), String> {
            self.asked.lock().unwrap().insert(id.to_string(), percent);
            Ok(())
        }
        fn lights(&self) -> Vec<LightZone> {
            ["a", "b"]
                .iter()
                .map(|id| LightZone {
                    id: id.to_string(),
                    name: id.to_string(),
                    device: "Desk".into(),
                    light: Light::default(),
                })
                .collect()
        }
        fn set_light(&self, id: &str, light: Light) -> Result<(), String> {
            let deaf = self.deaf.load(Ordering::SeqCst);
            if deaf > 0 {
                self.deaf.store(deaf - 1, Ordering::SeqCst);
                return Err("busy".into());
            }
            self.lit.lock().unwrap().insert(id.to_string(), light);
            Ok(())
        }
        fn restore(&self) {}
    }

    fn wait(what: &str, mut ok: impl FnMut() -> bool) {
        for _ in 0..200 {
            if ok() {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        panic!("never happened: {what}");
    }

    fn red() -> Light {
        Light {
            color: [255, 0, 0],
            ..Light::default()
        }
    }

    #[test]
    fn one_light_for_every_light() {
        let desk = Desk::new();
        let hub = Hub::start(desk.clone(), None);
        wait("loaded", || hub.snapshot().loaded);
        hub.set_all_lights(red());
        wait("both lit", || desk.lit("a") == Some(red()) && desk.lit("b") == Some(red()));
    }

    #[test]
    fn a_scene_brings_back_the_lights_and_the_profile_it_kept() {
        let desk = Desk::new();
        let hub = Hub::start(desk.clone(), None);
        wait("loaded", || hub.snapshot().loaded);
        hub.set_all_lights(red());
        hub.apply_profile("silent").unwrap();
        hub.save_scene("Night").unwrap();
        assert!(hub.save_scene("  ").is_err());
        hub.set_all_lights(Light::default());
        hub.apply_profile("performance").unwrap();
        wait("default", || desk.lit("a") == Some(Light::default()));
        hub.apply_scene("Night").unwrap();
        wait("red again", || desk.lit("a") == Some(red()));
        assert_eq!(hub.profile_names().1.as_deref(), Some("silent"));
        assert!(hub.apply_scene("nope").is_err());
        assert_eq!(hub.scenes(), vec![("Night".to_string(), Some("silent".to_string()))]);
        hub.delete_scene("Night");
        assert!(hub.scenes().is_empty());
    }

    #[test]
    fn lights_that_follow_a_temperature_change_colour_with_it_and_stop_when_switched_off() {
        let desk = Desk::new();
        let hub = Hub::start(desk.clone(), None);
        wait("loaded", || hub.snapshot().loaded);
        let follow = Follow {
            sensor: "cpu-temp".into(),
            low: 40.0,
            high: 80.0,
            cool: [0, 0, 255],
            hot: [255, 0, 0],
        };
        hub.set_follow(Some(follow), true);
        wait("cool", || desk.lit("a").is_some_and(|l| l.color == [0, 0, 255]));
        *desk.temp.lock().unwrap() = 85.0;
        wait("hot", || desk.lit("b").is_some_and(|l| l.color == [255, 0, 0]));
        // off: the player's own light is back
        hub.set_all_lights(Light {
            color: [0, 255, 0],
            ..Light::default()
        });
        hub.set_follow(None, false);
        wait("green", || desk.lit("a").is_some_and(|l| l.color == [0, 255, 0]));
        // a follow that is on with no sensor reading does nothing
        assert!(hub.follow().0.is_some() && !hub.follow().1);
    }

    #[test]
    fn each_light_has_its_own_choice_and_a_danger_shows_red_and_the_preview_ends() {
        let desk = Desk::new();
        let hub = Hub::start(desk.clone(), None);
        wait("loaded", || hub.snapshot().loaded);
        let follow = Follow {
            sensor: "cpu-temp".into(),
            low: 40.0,
            high: 80.0,
            cool: [0, 0, 255],
            hot: [255, 0, 0],
        };
        hub.set_follow(Some(follow), true);
        // light b is left out; a keeps the general rule
        hub.set_zone_follow(
            HashMap::from([("b".to_string(), "off".to_string()), ("a".to_string(), "nonsense".to_string())]),
            true,
        );
        assert_eq!(hub.zone_follow().0.len(), 1);
        *desk.temp.lock().unwrap() = 85.0;
        wait("a hot", || {
            desk.lit("a").is_some_and(|l| l.color == [255, 0, 0] && l.effect == Effect::Static)
        });
        assert!(desk.lit("b").is_none_or(|l| l.color != [255, 0, 0] || l.effect != Effect::Static));
        // the preview: every light red and breathing, then the rule again
        hub.preview_danger();
        wait("danger", || {
            desk.lit("a").is_some_and(|l| l.effect == Effect::Breathing) && desk.lit("b").is_some_and(|l| l.effect == Effect::Breathing)
        });
        hub.shared.lock().unwrap().danger_preview = Some(Instant::now());
        *desk.temp.lock().unwrap() = 45.0;
        wait("over", || desk.lit("a").is_some_and(|l| l.effect == Effect::Static));
    }

    #[test]
    fn a_profile_is_always_in_force_and_auto_is_the_one_nothing_was_set_on() {
        let desk = Desk::new();
        let hub = Hub::start(desk, None);
        wait("loaded", || hub.snapshot().loaded);
        assert_eq!(hub.profile_names().1.as_deref(), Some("auto"));
        hub.apply_profile("silent").unwrap();
        assert_eq!(hub.profile_names().1.as_deref(), Some("silent"));
        // fans set one by one belong to no profile
        let id = hub.snapshot().fans.iter().find(|f| f.controllable).map(|f| f.id.clone()).unwrap();
        hub.set_fan_setting(
            &id,
            FanSetting {
                mode: Mode::Fixed,
                fixed: 70,
                ..FanSetting::default()
            },
        );
        assert_eq!(hub.profile_names().1, None);
        hub.apply_profile("auto").unwrap();
        assert_eq!(hub.profile_names().1.as_deref(), Some("auto"));
    }

    #[test]
    fn scenes_and_follow_survive_the_file() {
        let mut s = Settings::default();
        s.scenes.insert(
            "Night".into(),
            Scene {
                lights: vec![("a".into(), red())],
                profile: Some("silent".into()),
            },
        );
        s.follow = Some(Follow {
            sensor: "cpu-temp".into(),
            low: 40.0,
            high: 80.0,
            cool: [0, 0, 255],
            hot: [255, 0, 0],
        });
        s.follow_on = true;
        s.zone_follow = HashMap::from([("a".to_string(), "card".to_string()), ("b".to_string(), "off".to_string())]);
        s.danger_red_off = true;
        let back = Settings::from_json(&s.to_json());
        assert_eq!(back.zone_follow, s.zone_follow);
        assert!(back.danger_red_off);
        assert_eq!(back.scenes, s.scenes);
        assert_eq!(back.follow, s.follow);
        assert!(back.follow_on);
        // nonsense is left out
        let odd = Settings::from_json(&json!({"followOn": true, "scenes": {"x": 3}, "zoneFollow": {"a": "nonsense", "b": "off"}}));
        assert_eq!(odd.zone_follow.len(), 1);
        assert!(!odd.follow_on);
    }

    #[test]
    fn a_good_benchmark_puts_the_fans_on_smart_and_a_bad_one_does_not() {
        let rig = Rig::new(40.0, 20.0);
        let shared = Mutex::new(Shared::default());
        let mut applied = Applied::default();
        step(&rig, &shared, &mut applied);
        {
            let mut s = shared.lock().unwrap();
            assert_ne!(s.settings.profile.as_deref(), Some("smart"));
            let cal = Calibration {
                t0: 25.0,
                resistance: vec![(30, 0.45), (55, 0.33), (100, 0.24)],
                fans: Default::default(),
                made: "today".into(),
                weights: Default::default(),
                pump_floor: smart::PUMP_MIN,
                radiator: Vec::new(),
            };
            finish_benchmark(&mut s, Err("no".into()));
            assert!(s.settings.calibration.is_none() && s.settings.profile.as_deref() != Some("smart"));
            finish_benchmark(&mut s, Ok(cal));
            assert!(s.settings.calibration.is_some() && s.smart.error.is_none());
            assert_eq!(s.settings.runs.len(), 1);
            assert_eq!(s.settings.profile.as_deref(), Some("smart"));
            assert!(s.settings.fans.get("case").is_some_and(|f| f.mode == Mode::Smart));
        }
    }

    #[test]
    fn how_many_fans_are_on_a_header_is_kept_checked_and_read_back() {
        let hub_settings = Settings {
            fan_counts: HashMap::from([("a".to_string(), 3)]),
            ..Settings::default()
        };
        let back = Settings::from_json(&hub_settings.to_json());
        assert_eq!(back.fan_counts.get("a"), Some(&3));
        // nonsense in the file is dropped
        let odd = Settings::from_json(&json!({"fanCounts": {"a": 0, "b": 99, "c": "x", "d": 2}}));
        assert_eq!(odd.fan_counts.len(), 1);
        assert_eq!(odd.fan_counts.get("d"), Some(&2));
    }

    #[test]
    fn the_test_load_follows_its_share_and_every_thread_stops_with_it() {
        let load = LoadGen::start();
        assert!((load.duty() - smart::LOAD_START).abs() < 0.01);
        load.set_duty(0.55);
        assert!((load.duty() - 0.55).abs() < 0.01);
        load.set_duty(7.0);
        assert_eq!(load.duty(), 1.0);
        let stop = load.stop.clone();
        drop(load);
        assert!(stop.load(Ordering::Relaxed));
        // a thread given a stop that is already set ends at once, whatever its share
        let (stop, duty) = (AtomicBool::new(true), AtomicU32::new(1000));
        burn(&stop, &duty);
        // and one that is stopped meanwhile ends within a slice or two
        let stop = Arc::new(AtomicBool::new(false));
        let duty = Arc::new(AtomicU32::new(500));
        let (s2, d2) = (stop.clone(), duty.clone());
        let worker = std::thread::spawn(move || burn(&s2, &d2));
        std::thread::sleep(Duration::from_millis(60));
        stop.store(true, Ordering::Relaxed);
        worker.join().unwrap();
    }

    #[test]
    fn forgetting_the_benchmark_puts_the_fans_back_on_auto() {
        let hub = Hub::start(Arc::new(crate::hardware::Demo::new()), None);
        // the thread reads the hardware once before the fans are known
        for _ in 0..200 {
            if hub.snapshot().loaded {
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        let cal = Calibration {
            t0: 25.0,
            resistance: vec![(30, 0.45), (55, 0.33), (100, 0.24)],
            fans: Default::default(),
            made: "today".into(),
            weights: Default::default(),
            pump_floor: smart::PUMP_MIN,
            radiator: Vec::new(),
        };
        finish_benchmark(&mut hub.shared.lock().unwrap(), Ok(cal));
        assert_eq!(hub.shared.lock().unwrap().settings.profile.as_deref(), Some("smart"));
        hub.forget_calibration();
        let s = hub.shared.lock().unwrap();
        assert!(s.settings.calibration.is_none());
        assert_eq!(s.settings.profile.as_deref(), Some("auto"));
        assert!(!s.settings.fans.is_empty() && s.settings.fans.values().all(|f| f.mode == Mode::Auto));
    }

    #[test]
    fn a_load_share_that_is_almost_full_is_full_and_no_rest_is_ever_tiny() {
        // 0.999 is what a tenth added ten times can come to: it must not become a 15 ms sleep after 99.9 ms of work
        for share in [1.0, 0.9999, 0.999, 0.98] {
            assert_eq!(plan(share), (LOAD_SLICE, Duration::ZERO), "{share}");
        }
        assert_eq!(plan(0.5), (LOAD_SLICE / 2, LOAD_SLICE / 2));
        assert_eq!(plan(0.0).0, Duration::ZERO);
        let mut share = 0.0f32;
        while share < 1.2 {
            let (busy, rest) = plan(share);
            assert!(rest.is_zero() || rest >= Duration::from_millis(2), "{share}: rest {rest:?}");
            assert_eq!(busy + rest, if rest.is_zero() && share >= 1.0 { busy } else { LOAD_SLICE });
            share += 0.0137;
        }
        // the share the hub reaches by tenths is full
        let mut duty = smart::LOAD_START;
        for _ in 0..10 {
            duty = smart::next_duty(duty, 50.0);
        }
        assert!(plan(((duty * 1000.0) as u32) as f32 / 1000.0).1.is_zero(), "{duty}");
    }
}
