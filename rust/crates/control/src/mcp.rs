// Copyright (C) 2026 the Nordath Control contributors (AUTHORS.md). SPDX-License-Identifier: GPL-3.0-only
//! Nordath Control as an MCP server (Model Context Protocol, over HTTP): an AI assistant can read the sensors and drive the fans and the lights.
//!
//! It is off until the player turns it on in the MCP page, and it has a key of its own (`Authorization: Bearer`), which the page shows and can
//! change. Blocking USB devices is not offered: an assistant should not be able to cut a device off.

use crate::hub::{self, FanSetting};
use crate::server::{state_json, App};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

pub const PROTOCOL: &str = "2025-03-26";

pub struct Mcp {
    enabled: AtomicBool,
    key: Mutex<String>,
    /// The files that keep the choice and the key from one run to the next (none in the demo).
    files: Option<(PathBuf, PathBuf)>,
}

impl Mcp {
    /// `files` is `(flag, key)`: the flag file exists when the server is on.
    pub fn open(key: String, files: Option<(PathBuf, PathBuf)>) -> Mcp {
        let on = files.as_ref().is_some_and(|(flag, _)| flag.exists());
        Mcp {
            enabled: AtomicBool::new(on),
            key: Mutex::new(key),
            files,
        }
    }

    pub fn enabled(&self) -> bool {
        self.enabled.load(Ordering::SeqCst)
    }

    pub fn key(&self) -> String {
        self.key.lock().unwrap().clone()
    }

    pub fn set_enabled(&self, on: bool) {
        self.enabled.store(on, Ordering::SeqCst);
        if let Some((flag, _)) = &self.files {
            if on {
                if let Some(dir) = flag.parent() {
                    let _ = std::fs::create_dir_all(dir);
                }
                let _ = std::fs::write(flag, "on");
            } else {
                let _ = std::fs::remove_file(flag);
            }
        }
    }

    pub fn set_key(&self, key: String) {
        if let Some((_, path)) = &self.files {
            let _ = std::fs::write(path, &key);
        }
        *self.key.lock().unwrap() = key;
    }

    /// Whether `bearer` (the header's value) is the key.
    pub fn accepts(&self, header: Option<&String>) -> bool {
        let key = self.key();
        header
            .and_then(|h| h.strip_prefix("Bearer "))
            .is_some_and(|given| given.len() == key.len() && given.bytes().zip(key.bytes()).fold(0, |a, (x, y)| a | (x ^ y)) == 0)
    }
}

fn tool(name: &str, description: &str, properties: Value, required: &[&str]) -> Value {
    json!({"name": name, "description": description, "inputSchema": {"type": "object", "properties": properties, "required": required}})
}

fn tools() -> Value {
    let light = json!({
        "id": {"type": "string", "description": "A light's id, from get_lights."},
        "effect": {"type": "string", "enum": ["static", "breathing", "strobe", "cycle", "rainbow", "starry", "off"]},
        "color": {"type": "string", "description": "#rrggbb; used by static, breathing, strobe and starry."},
        "brightness": {"type": "integer", "minimum": 0, "maximum": 100}
    });
    json!([
        tool("get_sensors", "Every reading Nordath Control has: temperatures, loads, clocks, voltages, power.", json!({}), &[]),
        tool("get_fans", "The fans and pumps with their speed and setting.", json!({}), &[]),
        tool(
            "set_fan",
            "Sets a fan: mode auto (the device's own curve), fixed (percent) or curve (follows a sensor). Nordath Control keeps its safety floor, and pumps are never stopped.",
            json!({
                "id": {"type": "string"},
                "mode": {"type": "string", "enum": ["auto", "fixed", "curve", "smart"]},
                "percent": {"type": "integer", "minimum": 0, "maximum": 100, "description": "For fixed."},
                "source": {"type": "string", "description": "A temperature sensor's id, for curve."},
                "curve": {"type": "array", "description": "For curve: [[celsius, percent], ...], 2 to 12 points.", "items": {"type": "array", "items": {"type": "number"}}}
            }),
            &["id", "mode"]
        ),
        tool(
            "set_profile",
            "Applies a fan profile to every fan Nordath Control can drive: auto, smart (after the benchmark), super silent (every fan at its minimum until the processor nears 80 degrees), silent, balanced, performance, fixed:<percent> (one speed for every fan, such as fixed:40; pumps are left to their device), or one the player saved.",
            json!({"name": {"type": "string"}}),
            &["name"]
        ),
        tool("get_lights", "The lights Nordath Control can drive, with their colour and effect.", json!({}), &[]),
        tool("set_light", "Sets a light's effect, colour and brightness.", light.clone(), &["id", "effect"]),
        tool(
            "set_all_lights",
            "Gives every light the same effect, colour and brightness.",
            json!({"effect": light["effect"], "color": light["color"], "brightness": light["brightness"]}),
            &["effect"]
        ),
        tool("get_scenes", "The scenes the player saved: the lights, and a fan profile with them.", json!({}), &[]),
        tool("apply_scene", "Applies a scene by its name.", json!({"name": {"type": "string"}}), &["name"]),
        tool("save_scene", "Keeps every light and the fan profile that is chosen now under a name.", json!({"name": {"type": "string"}}), &["name"]),
        tool(
            "get_history",
            "What a reading was over the last hours, a minute at a time: the lowest, the average, the highest and when it peaked, and a few points. Without a sensor it lists the readings that are kept. Answers \"why was it loud last night?\".",
            json!({
                "sensor": {"type": "string", "description": "A sensor's id (cpu-temp, gpu0-power, fan:<id>...), from get_history without it."},
                "minutes": {"type": "integer", "minimum": 1, "maximum": 4320, "description": "How far back; 60 by default."}
            }),
            &[]
        ),
        tool(
            "get_maintenance",
            "Does the processor or the graphics card run hotter than it used to at the same load? The last week compared with what is older than two weeks, band of power by band of power (a daily summary kept for a year). It may say it is still learning.",
            json!({}),
            &[]
        ),
        tool("get_smart", "Smart cooling: whether the benchmark was made, whether it is running and how far, and what the fans are asked.", json!({}), &[]),
        tool(
            "start_benchmark",
            "Starts the Smart cooling benchmark (about 8 minutes: it loads the processor fully and the fans change speed). Only when the player wants it. It stops by itself if the processor reaches 88 degrees.",
            json!({}),
            &[]
        ),
        tool("stop_benchmark", "Stops the benchmark that is running.", json!({}), &[]),
        tool("self_check", "What works and what does not on this PC (driver, rights, sensors, fans, lights, fan health), with what to do.", json!({}), &[]),
        tool("get_monitors", "The screens whose brightness can be set.", json!({}), &[]),
        tool(
            "set_monitor_brightness",
            "Sets a screen's brightness.",
            json!({"id": {"type": "string", "description": "From get_monitors."}, "percent": {"type": "integer", "minimum": 0, "maximum": 100}}),
            &["id", "percent"]
        ),
    ])
}

fn text(v: &Value) -> Value {
    json!({"content": [{"type": "text", "text": serde_json::to_string_pretty(v).unwrap_or_default()}]})
}

fn failure(why: &str) -> Value {
    json!({"content": [{"type": "text", "text": why}], "isError": true})
}

fn parse_color(s: &str) -> Option<[u8; 3]> {
    let s = s.strip_prefix('#')?;
    if s.len() != 6 || !s.is_ascii() {
        return None;
    }
    let n = u32::from_str_radix(s, 16).ok()?;
    Some([(n >> 16) as u8, (n >> 8) as u8, n as u8])
}

fn call(app: &App, name: &str, args: &Value) -> Value {
    let state = || state_json(app);
    match name {
        "get_sensors" => text(&state()["sensors"]),
        "get_fans" => text(&state()["fans"]),
        "get_lights" => text(&state()["lights"]),
        "set_fan" => {
            let id = args.get("id").and_then(Value::as_str).unwrap_or_default();
            let snap = app.hub.snapshot();
            let Some(fan) = snap.fans.iter().find(|f| f.id == id) else {
                return failure("No such fan.");
            };
            if !fan.controllable {
                return failure("This fan can be read but not driven.");
            }
            let mode = args.get("mode").and_then(Value::as_str).unwrap_or_default();
            if !["auto", "fixed", "curve", "smart"].contains(&mode) {
                return failure("mode must be auto, fixed, curve or smart.");
            }
            if mode == "smart" && snap.smart.made.is_none() {
                return failure("Smart needs the benchmark first (start_benchmark).");
            }
            let mut setting = json!({"mode": mode});
            if let Some(p) = args.get("percent") {
                setting["fixed"] = p.clone();
            }
            for key in ["source", "curve"] {
                if let Some(v) = args.get(key) {
                    setting[key] = v.clone();
                }
            }
            app.hub.set_fan_setting(id, FanSetting::from_json(&setting));
            text(&json!({"ok": true}))
        }
        "set_profile" => match app.hub.apply_profile(args.get("name").and_then(Value::as_str).unwrap_or_default()) {
            Ok(()) => text(&json!({"ok": true})),
            Err(why) => failure(&why),
        },
        "set_all_lights" => {
            let color = match args.get("color").and_then(Value::as_str) {
                Some(c) => match parse_color(c) {
                    Some(c) => c,
                    None => return failure("color must look like #ff8800."),
                },
                None => [0xA8, 0x4F, 0x17],
            };
            let wanted = json!({
                "effect": args.get("effect").cloned().unwrap_or(Value::Null),
                "color": color,
                "brightness": args.get("brightness").cloned().unwrap_or(json!(100)),
            });
            match hub::light_from_json(&wanted) {
                Some(light) => {
                    app.hub.set_all_lights(light);
                    text(&json!({"ok": true}))
                }
                None => failure("Unknown effect."),
            }
        }
        "get_scenes" => text(&state()["scenes"]),
        "apply_scene" => match app.hub.apply_scene(args.get("name").and_then(Value::as_str).unwrap_or_default()) {
            Ok(()) => text(&json!({"ok": true})),
            Err(why) => failure(&why),
        },
        "save_scene" => match app.hub.save_scene(args.get("name").and_then(Value::as_str).unwrap_or_default()) {
            Ok(()) => text(&json!({"ok": true})),
            Err(why) => failure(&why),
        },
        "get_history" => {
            let Some(id) = args.get("sensor").and_then(Value::as_str) else {
                return text(&json!({"kept": app.hub.minute_ids()}));
            };
            let minutes = args.get("minutes").and_then(Value::as_u64).unwrap_or(60).clamp(1, 4320) as usize;
            text(&crate::history::summarize(&app.hub.minutes(id, minutes), 12))
        }
        "get_maintenance" => text(&state()["upkeep"]),
        "get_smart" => text(&state()["smart"]),
        "start_benchmark" => match app.hub.start_benchmark() {
            Ok(()) => text(&json!({"ok": true})),
            Err(why) => failure(&why),
        },
        "stop_benchmark" => {
            app.hub.cancel_benchmark();
            text(&json!({"ok": true}))
        }
        "self_check" => text(&state()["check"]),
        "get_monitors" => text(&state()["monitors"]),
        "set_monitor_brightness" => {
            let id = args.get("id").and_then(Value::as_str).unwrap_or_default();
            let Some(percent) = args.get("percent").and_then(Value::as_u64) else {
                return failure("Say how bright (0 to 100).");
            };
            match app.hub.set_monitor(id, percent.min(100) as u8) {
                Ok(()) => text(&json!({"ok": true})),
                Err(why) => failure(&why),
            }
        }
        "set_light" => {
            let id = args.get("id").and_then(Value::as_str).unwrap_or_default();
            let snap = app.hub.snapshot();
            let Some(zone) = snap.lights.iter().find(|z| z.id == id) else {
                return failure("No such light.");
            };
            let now = app.hub.light(zone);
            let color = match args.get("color").and_then(Value::as_str) {
                Some(c) => match parse_color(c) {
                    Some(c) => c,
                    None => return failure("color must look like #ff8800."),
                },
                None => now.color,
            };
            let wanted = json!({
                "effect": args.get("effect").cloned().unwrap_or(Value::Null),
                "color": color,
                "brightness": args.get("brightness").cloned().unwrap_or(json!(now.brightness)),
            });
            match hub::light_from_json(&wanted) {
                Some(light) => {
                    app.hub.set_light(id, light);
                    text(&json!({"ok": true}))
                }
                None => failure("Unknown effect."),
            }
        }
        _ => failure("Unknown tool."),
    }
}

/// The answer to one JSON-RPC message; `None` for a notification, which gets none.
pub fn rpc(app: &App, message: &Value) -> Option<Value> {
    let id = message.get("id").cloned()?;
    let method = message.get("method").and_then(Value::as_str).unwrap_or_default();
    let params = message.get("params").cloned().unwrap_or(Value::Null);
    let result = match method {
        "initialize" => json!({
            "protocolVersion": PROTOCOL,
            "capabilities": {"tools": {}},
            "serverInfo": {"name": "nordath-control", "version": crate::VERSION},
            "instructions": "Nordath Control is a Windows control centre: read sensors, drive fans and lights."
        }),
        "ping" => json!({}),
        "tools/list" => json!({"tools": tools()}),
        "tools/call" => {
            let name = params.get("name").and_then(Value::as_str).unwrap_or_default();
            call(app, name, params.get("arguments").unwrap_or(&Value::Null))
        }
        _ => return Some(json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32601, "message": "Method not found"}})),
    };
    Some(json!({"jsonrpc": "2.0", "id": id, "result": result}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_are_read_from_hex() {
        assert_eq!(parse_color("#ff8000"), Some([255, 128, 0]));
        assert_eq!(parse_color("ff8000"), None);
        assert_eq!(parse_color("#ff80"), None);
        assert_eq!(parse_color("#gg0000"), None);
    }

    #[test]
    fn only_the_key_is_accepted() {
        let m = Mcp::open("abc".into(), None);
        assert!(m.accepts(Some(&"Bearer abc".to_string())));
        assert!(!m.accepts(Some(&"Bearer abd".to_string())));
        assert!(!m.accepts(Some(&"abc".to_string())));
        assert!(!m.accepts(None));
    }
}
