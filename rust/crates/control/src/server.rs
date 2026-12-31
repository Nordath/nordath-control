// Copyright (C) 2026 the Nordath Control contributors (AUTHORS.md). SPDX-License-Identifier: GPL-3.0-only
//! The interface's server: a small HTTP server on `127.0.0.1` that serves the page (`web/`) and the few calls it makes. It can drive fans and write to
//! the motherboard, and any page of any site open in the same browser could try to talk to it, so every request is checked:
//!
//! * only the loopback address is listened on, and only requests addressed to it (`Host`) are answered, which stops DNS rebinding;
//! * the page is opened with a random key in its address; the server answers with a cookie (`HttpOnly`, `SameSite=Strict`) and every other request
//!   must carry it;
//! * a call that changes something must also come from the page itself (`Origin`) and be JSON.

use crate::core::Core;
use crate::hardware::{Fan, Kind, Zone};
use crate::hub::{self, FanSetting, Hub};
use crate::mcp::Mcp;
use crate::updates::Updates;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::time::Duration;

const INDEX: &str = include_str!("../web/index.html");
const STYLE: &str = include_str!("../web/app.css");
const SCRIPT: &str = concat!(include_str!("../web/case3d.js"), "\n", include_str!("../web/app.js"));
const ICON: &[u8] = include_bytes!("../assets/app.ico");
/// Geist, the website's face (SIL Open Font License 1.1), from the website's own files.
pub(crate) const FONT: &[u8] = include_bytes!("../web/fonts/Geist-variable.woff2");
/// Plus Jakarta Sans (SIL Open Font License 1.1), which sets the Nordath wordmark and nothing else.
const WORDMARK_FONT: &[u8] = include_bytes!("../web/fonts/PlusJakartaSans-variable.woff2");

/// A request is not read past these.
const MAX_HEAD: usize = 16 * 1024;
const MAX_BODY: usize = 64 * 1024;

/// Everything a request can reach.
pub struct App {
    pub hub: Hub,
    pub core: Arc<Core>,
    pub mcp: Mcp,
    /// The drivers and the BIOS. Only the page reaches it: neither the phone page nor an assistant.
    pub updates: Arc<Updates>,
    /// Ends the program (the tray's Exit does the same).
    pub quit: Box<dyn Fn() + Send + Sync>,
    /// Ends the program and starts it again (every driver, light and sensor is opened anew). It only comes back when it could not start the new copy.
    pub restart: Box<dyn Fn() -> Result<(), String> + Send + Sync>,
}

pub struct Request {
    pub method: String,
    pub path: String,
    pub query: String,
    pub headers: HashMap<String, String>,
    pub body: Vec<u8>,
}

pub struct Response {
    pub status: u16,
    pub content_type: &'static str,
    pub headers: Vec<(&'static str, String)>,
    pub body: Vec<u8>,
}

impl Response {
    pub(crate) fn new(status: u16, content_type: &'static str, body: impl Into<Vec<u8>>) -> Response {
        Response {
            status,
            content_type,
            headers: Vec::new(),
            body: body.into(),
        }
    }

    pub(crate) fn json(status: u16, v: Value) -> Response {
        Response::new(status, "application/json", v.to_string())
    }

    fn ok() -> Response {
        Response::json(200, json!({"ok": true}))
    }

    fn error(status: u16, why: &str) -> Response {
        Response::json(status, json!({"error": why}))
    }
}

fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// A random key, as text.
pub fn new_token() -> String {
    crate::winapi::random_bytes(24).iter().map(|b| format!("{b:02x}")).collect()
}

/// Whether the request may be answered: `Err` carries the answer to give instead.
fn host_ok(req: &Request, port: u16) -> bool {
    // `nordath-control.localhost` is Nordath Control's own name: browsers send every `*.localhost` name to the machine itself, with no setting and no hosts file
    let hosts = [format!("{HOST}:{port}"), format!("127.0.0.1:{port}"), format!("localhost:{port}")];
    req.headers.get("host").is_some_and(|h| hosts.contains(h))
}

/// `POST /mcp`: an assistant's program, not the page. It has no cookie: it must be switched on and carry the MCP key, and a request that comes from a
/// web page (it has an `Origin`) is refused, so a site cannot reach it through the browser.
fn mcp_endpoint(app: &App, port: u16, req: &Request) -> Response {
    if !host_ok(req, port) {
        return Response::error(421, "Wrong address.");
    }
    if req.headers.contains_key("origin") {
        return Response::error(403, "Not from a web page.");
    }
    if !app.mcp.enabled() {
        return Response::error(403, "The MCP server is off. Turn it on in Nordath Control's MCP page.");
    }
    if !app.mcp.accepts(req.headers.get("authorization")) {
        let mut r = Response::error(401, "Send the MCP key as `Authorization: Bearer <key>`.");
        r.headers.push(("WWW-Authenticate", "Bearer".into()));
        return r;
    }
    if req.method != "POST" {
        return Response::error(405, "POST only.");
    }
    let Ok(message) = serde_json::from_slice::<Value>(&req.body) else {
        return Response::json(
            200,
            json!({"jsonrpc": "2.0", "id": null, "error": {"code": -32700, "message": "Parse error"}}),
        );
    };
    let answers: Vec<Value> = match &message {
        Value::Array(many) => many.iter().filter_map(|m| crate::mcp::rpc(app, m)).collect(),
        one => crate::mcp::rpc(app, one).into_iter().collect(),
    };
    match (message.is_array(), answers.len()) {
        (_, 0) => Response::new(202, "application/json", ""),
        (false, _) => Response::json(200, answers.into_iter().next().unwrap()),
        (true, _) => Response::json(200, Value::Array(answers)),
    }
}

fn authorize(req: &Request, port: u16, token: &str) -> Result<(), Response> {
    if !host_ok(req, port) {
        return Err(Response::error(421, "Wrong address."));
    }
    let cookie_ok = req
        .headers
        .get("cookie")
        .into_iter()
        .flat_map(|c| c.split(';'))
        .filter_map(|p| p.trim().strip_prefix("nordath="))
        .any(|v| same(v, token));
    if !cookie_ok {
        let key_in_address =
            req.method == "GET" && req.path == "/" && req.query.split('&').filter_map(|p| p.strip_prefix("t=")).any(|v| same(v, token));
        if !key_in_address {
            return Err(Response::new(
                403,
                "text/plain; charset=utf-8",
                "Open Nordath Control from its tray icon: this page needs the key that Nordath Control gives the window it opens.",
            ));
        }
        return Ok(());
    }
    if req.method == "POST" {
        let origins = [
            format!("http://{HOST}:{port}"),
            format!("http://127.0.0.1:{port}"),
            format!("http://localhost:{port}"),
        ];
        if !req.headers.get("origin").is_some_and(|o| origins.contains(o)) {
            return Err(Response::error(403, "Wrong origin."));
        }
        if !req.headers.get("content-type").is_some_and(|c| c.starts_with("application/json")) {
            return Err(Response::error(415, "JSON only."));
        }
    }
    Ok(())
}

/// Tells one run of the program from the next: a page that sees it change knows that Nordath Control was restarted (an update) and loads itself again.
fn instance() -> u64 {
    static ID: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *ID.get_or_init(|| {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos() as u64)
    })
}

fn kind_name(k: Kind) -> &'static str {
    match k {
        Kind::Temp => "temp",
        Kind::Load => "load",
        Kind::Watts => "watts",
        Kind::Gigabytes => "gigabytes",
        Kind::Mhz => "mhz",
        Kind::Volts => "volts",
        Kind::Rate => "rate",
        Kind::Mbps => "mbps",
        Kind::Millis => "ms",
    }
}

fn zone_name(z: Zone) -> &'static str {
    match z {
        Zone::Gpu => "gpu",
        Zone::Case => "case",
        Zone::Cooler => "cooler",
    }
}

fn driver_json(d: &Option<crate::hardware::driver::Driver>) -> Value {
    use crate::hardware::driver::Driver;
    match d {
        None => Value::Null,
        Some(Driver::Missing) => json!({"state": "missing"}),
        Some(Driver::Installing) => json!({"state": "installing"}),
        Some(Driver::RestartNeeded) => json!({"state": "restart"}),
        Some(Driver::Failed(why)) => json!({"state": "failed", "error": why}),
    }
}

fn test_json(t: Option<hub::TestState>) -> Value {
    match t {
        None => Value::Null,
        Some(hub::TestState::Running { percent, .. }) => json!({"state": "running", "percent": percent}),
        Some(hub::TestState::Done {
            percent,
            rpm,
            reported,
            ok,
        }) => {
            json!({"state": "done", "percent": percent, "rpm": rpm, "reported": reported, "ok": ok})
        }
    }
}

/// Everything the page shows, in one answer.
pub fn state_json(app: &App) -> Value {
    app.core.touch();
    let snap = app.hub.snapshot();
    let sensors: Vec<Value> = snap
        .sensors
        .iter()
        .map(|s| json!({"id": s.id, "name": s.name, "group": s.group, "kind": kind_name(s.kind), "value": s.value, "text": s.text()}))
        .collect();
    let ignored = app.hub.ignored_fans();
    let fans: Vec<Value> = snap
        .fans
        .iter()
        .map(|f| {
            json!({
                "id": f.id, "name": f.name, "zone": zone_name(f.zone), "pump": f.pump, "rpm": f.rpm, "percent": f.percent,
                "controllable": f.controllable, "floor": f.floor,
                "setting": app.hub.fan_setting(&f.id).to_json(),
                "defaultSource": hub::default_source(f, &snap.sensors).map(|s| s.id.clone()),
                "test": test_json(app.hub.fan_test(&f.id)),
                "health": snap.health.get(&f.id).map(|h| h.key()),
                "ignored": ignored.contains(&f.id),
                "count": app.hub.fan_count(&f.id),
                "markedPump": app.hub.is_marked_pump(&f.id),
            })
        })
        .collect();
    let lights: Vec<Value> = snap
        .lights
        .iter()
        .map(|z| json!({"id": z.id, "name": z.name, "device": z.device, "light": hub::light_to_json(&app.hub.light(z)), "match": app.hub.light_match(&z.id)}))
        .collect();
    let layout = app.hub.layout();
    json!({
        "version": crate::VERSION,
        "loaded": snap.loaded,
        "error": snap.error,
        "hot": hub::HOT,
        "sensors": sensors,
        "fans": fans,
        "lights": lights,
        "notes": snap.notes,
        "driver": driver_json(&snap.driver),
        "board": {"chips": snap.machine.chips, "untested": snap.machine.untested, "hubs": snap.machine.hubs, "allowed": app.hub.drives_untested(), "note": snap.machine.board_note},
        "gpuFans": snap.machine.gpu_fans,
        "usb": app.core.json(),
        "updates": app.updates.json(),
        "mcp": {"enabled": app.mcp.enabled(), "key": app.mcp.key()},
        "instance": instance().to_string(),
        "smart": {
            "made": snap.smart.made,
            "running": snap.smart.running.as_ref().map(|r| json!({"percent": r.percent, "text": r.text, "elapsed": r.elapsed, "step": r.step,
                "stepPercent": r.step_percent, "fans": r.fans, "load": r.load})),
            "steps": crate::hardware::smart::STEPS,
            "error": snap.smart.error,
            "blocked": snap.smart.blocked,
            "percent": snap.smart.percent,
            "gpuPercent": snap.smart.gpu_percent,
            "trim": snap.smart.trim,
            "target": snap.smart.target,
            "seconds": crate::hardware::smart::total_seconds(),
            "weights": snap.smart.weights.iter().map(|(id, w)| json!({"id": id, "share": w})).collect::<Vec<_>>(),
            "pumpFloor": snap.smart.pump_floor,
            "aio": layout.radiator().keys().collect::<Vec<_>>(),
            "aioNote": snap.smart.doubt.as_ref().map(|d| match d {
                crate::layout::Doubt::Changed => "The fans on the AIO are not the ones they were when the benchmark was made: run it again so that they are tested together.".to_string(),
                crate::layout::Doubt::Beaten(id) => format!(
                    "In the benchmark {} cooled the processor better than the AIO's fans: check in the case layout which fans are on the AIO.",
                    fan_of(&snap.fans, id).map_or(id.as_str(), |f| f.name.as_str())
                ),
            }),
        },
        "benchRuns": app.hub.runs().iter().map(|r| json!({"made": r.cal.made, "placed": r.placed, "t0": r.cal.t0,
            "resistance": r.cal.resistance.iter().map(|(p, v)| json!([p, v])).collect::<Vec<_>>()})).collect::<Vec<_>>(),
        "options": {"autostart": app.hub.options().0, "alerts": app.hub.options().1},
        "layout": {"settings": layout.to_json(), "case": crate::layout::catalog_json(), "advice": layout.advice().iter().map(|(slot, text)| json!({"slot": slot, "text": text})).collect::<Vec<_>>()},
        "terms": {"version": crate::hub::TERMS_VERSION, "accepted": app.hub.terms() == crate::hub::TERMS_VERSION, "text": crate::hub::NOTICE},
        "power": power_json(app),
        "remote": {"on": app.hub.remote().0, "pin": if app.hub.remote().0 { app.hub.remote().1 } else { String::new() }, "port": crate::remote::PORT, "addresses": crate::winapi::local_addresses()},
        "upkeep": app.hub.upkeep().iter().map(|i| i.to_json()).collect::<Vec<_>>(),
        "scenes": app.hub.scenes().iter().map(|(n, p)| json!({"name": n, "profile": p})).collect::<Vec<_>>(),
        "sameLight": app.hub.same_light(), "everyLight": app.hub.every_light().as_ref().map(hub::light_to_json),
        "follow": {"on": app.hub.follow().1, "rule": app.hub.follow().0.map(|f| f.to_json()),
                   "zones": app.hub.zone_follow().0, "dangerRed": app.hub.zone_follow().1,
                   "presets": crate::automation::presets().iter().map(|p| json!({"id": p.id, "name": p.name, "rule": p.follow.to_json()})).collect::<Vec<_>>()},
        "monitors": app.hub.monitors().iter().map(|m| json!({"id": m.id, "name": m.name, "percent": m.percent})).collect::<Vec<_>>(),
        "check": checks_json(app, &snap),
        "facts": snap.facts.iter().map(|f| json!({"group": f.group, "label": f.label, "value": f.value})).collect::<Vec<_>>(),
        "profiles": {
            "builtin": hub::PROFILES.iter().map(|(k, n)| json!({"key": k, "name": n})).collect::<Vec<_>>(),
            "own": app.hub.profile_names().0,
            "current": app.hub.profile_names().1,
        },
    })
}

/// What the PC draws and costs, what may keep it from resting, and the drives' health.
fn power_json(app: &App) -> Value {
    let (summary, reports) = app.hub.power();
    let (price, currency) = app.hub.price();
    let cost = |kwh: f64| (price > 0.0).then_some(kwh * price as f64);
    json!({
        "todayKwh": summary.today_kwh, "weekKwh": summary.week_kwh, "monthKwh": summary.month_kwh,
        "todayCost": cost(summary.today_kwh), "weekCost": cost(summary.week_kwh), "monthCost": cost(summary.month_kwh),
        "days": summary.days.iter().map(|(d, k)| json!({"day": d, "kwh": k})).collect::<Vec<_>>(),
        "idleWatts": summary.idle_watts,
        "price": price, "currency": currency,
        "findings": crate::energy::idle_findings(&summary, &reports).iter().map(|(t, title, text)| json!({"tone": t.name(), "title": title, "text": text})).collect::<Vec<_>>(),
        "startup": reports.startup.iter().map(|s| json!({"name": s.name, "command": s.command})).collect::<Vec<_>>(),
        "uptime": reports.uptime,
        "drives": reports.drives.iter().map(|d| d.to_json()).collect::<Vec<_>>(),
    })
}

/// The self-check, as the page and the assistants read it.
fn checks_json(app: &App, snap: &hub::Snapshot) -> Value {
    let (autostart, alerts) = app.hub.options();
    let checks = crate::selfcheck::run(
        snap,
        &crate::selfcheck::Facts {
            elevated: crate::winapi::is_elevated(),
            autostart,
            alerts,
        },
    );
    json!({"worst": crate::selfcheck::worst(&checks).name(), "items": checks.iter().map(|c| c.to_json()).collect::<Vec<_>>()})
}

fn fan_of<'a>(fans: &'a [Fan], id: &str) -> Option<&'a Fan> {
    fans.iter().find(|f| f.id == id)
}

fn body_json(req: &Request) -> Result<Value, Response> {
    serde_json::from_slice(&req.body).map_err(|_| Response::error(400, "That is not JSON."))
}

fn route(app: &App, req: &Request) -> Response {
    match (req.method.as_str(), req.path.as_str()) {
        ("GET", "/") => {
            let mut r = Response::new(200, "text/html; charset=utf-8", INDEX);
            // the key is in the cookie now: the address is brought back to its plain form
            r.headers.push(("Cache-Control", "no-store".into()));
            r
        }
        ("GET", "/app.css") => Response::new(200, "text/css; charset=utf-8", STYLE),
        ("GET", "/app.js") => Response::new(200, "text/javascript; charset=utf-8", SCRIPT),
        ("GET", "/icon.ico") => Response::new(200, "image/x-icon", ICON),
        ("GET", "/fonts/Geist-variable.woff2") => Response::new(200, "font/woff2", FONT),
        ("GET", "/fonts/PlusJakartaSans-variable.woff2") => Response::new(200, "font/woff2", WORDMARK_FONT),
        ("GET", "/api/state") => Response::json(200, state_json(app)),
        ("POST", "/api/fan") => {
            let v = match body_json(req) {
                Ok(v) => v,
                Err(r) => return r,
            };
            let id = v.get("id").and_then(Value::as_str).unwrap_or_default();
            let snap = app.hub.snapshot();
            match fan_of(&snap.fans, id) {
                Some(f) if f.controllable => {
                    let setting: FanSetting = FanSetting::from_json(v.get("setting").unwrap_or(&Value::Null));
                    app.hub.set_fan_setting(id, setting);
                    Response::ok()
                }
                Some(_) => Response::error(400, "This fan can be read but not driven."),
                None => Response::error(404, "No such fan."),
            }
        }
        ("POST", "/api/fan/locate") => {
            let v = match body_json(req) {
                Ok(v) => v,
                Err(r) => return r,
            };
            let id = v.get("id").and_then(Value::as_str).unwrap_or_default();
            let snap = app.hub.snapshot();
            match fan_of(&snap.fans, id) {
                Some(f) if f.controllable && !f.pump => {
                    app.hub.locate_fan(id);
                    Response::ok()
                }
                Some(_) => Response::error(400, "This fan cannot be found that way."),
                None => Response::error(404, "No such fan."),
            }
        }
        ("POST", "/api/fan/ignore") => {
            let v = match body_json(req) {
                Ok(v) => v,
                Err(r) => return r,
            };
            let id = v.get("id").and_then(Value::as_str).unwrap_or_default();
            let snap = app.hub.snapshot();
            match (fan_of(&snap.fans, id), v.get("ignore").and_then(Value::as_bool)) {
                (Some(_), Some(ignore)) => {
                    app.hub.ignore_fan(id, ignore);
                    Response::ok()
                }
                (None, _) => Response::error(404, "No such fan."),
                (_, None) => Response::error(400, "Say whether to ignore it."),
            }
        }
        ("POST", "/api/fan/count") => {
            let v = match body_json(req) {
                Ok(v) => v,
                Err(r) => return r,
            };
            let id = v.get("id").and_then(Value::as_str).unwrap_or_default();
            let snap = app.hub.snapshot();
            match (fan_of(&snap.fans, id), v.get("count").and_then(Value::as_u64)) {
                (Some(f), Some(n)) if f.controllable && !f.pump && n <= u8::MAX as u64 => match app.hub.set_fan_count(id, n as u8) {
                    Ok(()) => Response::ok(),
                    Err(why) => Response::error(400, &why),
                },
                (Some(_), _) => Response::error(400, "Give how many fans this header drives."),
                (None, _) => Response::error(404, "No such fan."),
            }
        }
        ("POST", "/api/fan/pump") => {
            let v = match body_json(req) {
                Ok(v) => v,
                Err(r) => return r,
            };
            let id = v.get("id").and_then(Value::as_str).unwrap_or_default();
            let snap = app.hub.snapshot();
            match (fan_of(&snap.fans, id), v.get("pump").and_then(Value::as_bool)) {
                (None, _) => Response::error(404, "No such fan."),
                (_, None) => Response::error(400, "Say whether a pump is on it."),
                // the graphics card's fans are fans, and a pump the board knows of stays one
                (Some(f), Some(_)) if f.zone == Zone::Gpu || (f.pump && !app.hub.is_marked_pump(id)) => {
                    Response::error(400, "This is known already.")
                }
                (Some(_), Some(pump)) => {
                    app.hub.mark_pump(id, pump);
                    Response::ok()
                }
            }
        }
        ("POST", "/api/fans/allow") => {
            let v = match body_json(req) {
                Ok(v) => v,
                Err(r) => return r,
            };
            match v.get("allow").and_then(Value::as_bool) {
                Some(allow) => {
                    app.hub.drive_untested(allow);
                    Response::ok()
                }
                None => Response::error(400, "Say whether to allow it."),
            }
        }
        ("POST", "/api/layout") => {
            let v = match body_json(req) {
                Ok(v) => v,
                Err(r) => return r,
            };
            let layout = crate::layout::Layout::from_json(&v);
            // a header that is not a fan of this PC (or the pump, or a card's fan) has no place to say
            let snap = app.hub.snapshot();
            if let Some(id) = layout
                .fans
                .keys()
                .find(|id| !fan_of(&snap.fans, id).is_some_and(|f| f.controllable && !f.pump))
            {
                return Response::error(404, &format!("{id} is not a case fan header of this PC."));
            }
            app.hub.set_layout(layout);
            Response::ok()
        }
        ("POST", "/api/fan/test") => {
            let v = match body_json(req) {
                Ok(v) => v,
                Err(r) => return r,
            };
            let id = v.get("id").and_then(Value::as_str).unwrap_or_default();
            let percent = v.get("percent").and_then(Value::as_u64).unwrap_or(50).min(100) as u8;
            let snap = app.hub.snapshot();
            match fan_of(&snap.fans, id) {
                Some(f) if f.controllable => {
                    app.hub.test_fan(id, percent);
                    Response::ok()
                }
                Some(_) => Response::error(400, "This fan can be read but not driven."),
                None => Response::error(404, "No such fan."),
            }
        }
        ("POST", "/api/terms") => {
            let v = match body_json(req) {
                Ok(v) => v,
                Err(r) => return r,
            };
            let version = v.get("version").and_then(Value::as_u64).unwrap_or(0) as u32;
            match app.hub.accept_terms(version) {
                Ok(()) => Response::ok(),
                Err(why) => Response::error(400, &why),
            }
        }
        ("POST", "/api/options") => {
            let v = match body_json(req) {
                Ok(v) => v,
                Err(r) => return r,
            };
            match app.hub.set_options(
                v.get("autostart").and_then(Value::as_bool),
                v.get("alerts").and_then(Value::as_bool),
            ) {
                Ok(()) => Response::ok(),
                Err(why) => Response::error(400, &why),
            }
        }
        ("POST", "/api/scene") => {
            let v = match body_json(req) {
                Ok(v) => v,
                Err(r) => return r,
            };
            let name = v.get("name").and_then(Value::as_str).unwrap_or_default();
            let done = match v.get("action").and_then(Value::as_str) {
                Some("save") => app.hub.save_scene(name),
                Some("apply") => app.hub.apply_scene(name),
                Some("delete") => {
                    app.hub.delete_scene(name);
                    Ok(())
                }
                _ => Err("Unknown action.".into()),
            };
            match done {
                Ok(()) => Response::ok(),
                Err(why) => Response::error(400, &why),
            }
        }
        ("POST", "/api/follow") => {
            let v = match body_json(req) {
                Ok(v) => v,
                Err(r) => return r,
            };
            let on = v.get("on").and_then(Value::as_bool).unwrap_or(false);
            let rule = v.get("rule").filter(|r| !r.is_null());
            let follow = rule.and_then(crate::automation::Follow::from_json);
            if rule.is_some() && follow.is_none() {
                return Response::error(400, "That is not a usable range.");
            }
            if follow
                .as_ref()
                .is_some_and(|f| !app.hub.snapshot().sensors.iter().any(|s| s.id == f.sensor && s.kind == Kind::Temp))
            {
                return Response::error(400, "That is not a temperature Nordath Control reads.");
            }
            app.hub.set_follow(follow, on);
            Response::ok()
        }
        ("POST", "/api/follow/zones") => {
            let v = match body_json(req) {
                Ok(v) => v,
                Err(r) => return r,
            };
            let zones = v
                .get("zones")
                .and_then(Value::as_object)
                .map(|m| m.iter().filter_map(|(z, c)| Some((z.clone(), c.as_str()?.to_string()))).collect())
                .unwrap_or_default();
            app.hub
                .set_zone_follow(zones, v.get("dangerRed").and_then(Value::as_bool).unwrap_or(true));
            Response::ok()
        }
        ("POST", "/api/danger/preview") => {
            app.hub.preview_danger();
            Response::ok()
        }
        ("POST", "/api/remote") => {
            let v = match body_json(req) {
                Ok(v) => v,
                Err(r) => return r,
            };
            app.hub.set_remote(
                v.get("on").and_then(Value::as_bool).unwrap_or(false),
                v.get("newPin").and_then(Value::as_bool).unwrap_or(false),
            );
            Response::ok()
        }
        ("POST", "/api/price") => {
            let v = match body_json(req) {
                Ok(v) => v,
                Err(r) => return r,
            };
            let price = v.get("price").and_then(Value::as_f64).unwrap_or(-1.0) as f32;
            match app.hub.set_price(price, v.get("currency").and_then(Value::as_str).unwrap_or("")) {
                Ok(()) => Response::ok(),
                Err(why) => Response::error(400, &why),
            }
        }
        ("POST", "/api/monitor") => {
            let v = match body_json(req) {
                Ok(v) => v,
                Err(r) => return r,
            };
            let id = v.get("id").and_then(Value::as_str).unwrap_or_default();
            let Some(percent) = v.get("percent").and_then(Value::as_u64) else {
                return Response::error(400, "Say how bright.");
            };
            match app.hub.set_monitor(id, percent.min(100) as u8) {
                Ok(()) => Response::ok(),
                Err(why) => Response::error(400, &why),
            }
        }
        ("POST", "/api/smart") => {
            let v = match body_json(req) {
                Ok(v) => v,
                Err(r) => return r,
            };
            let done = match v.get("action").and_then(Value::as_str) {
                Some("start") => app.hub.start_benchmark(),
                Some("cancel") => {
                    app.hub.cancel_benchmark();
                    Ok(())
                }
                Some("forget") => {
                    app.hub.forget_calibration();
                    Ok(())
                }
                _ => Err("Unknown action.".into()),
            };
            match done {
                Ok(()) => Response::ok(),
                Err(why) => Response::error(400, &why),
            }
        }
        ("POST", "/api/profile") => {
            let v = match body_json(req) {
                Ok(v) => v,
                Err(r) => return r,
            };
            let name = v.get("name").and_then(Value::as_str).unwrap_or_default();
            let done = match v.get("action").and_then(Value::as_str) {
                Some("apply") => app.hub.apply_profile(name),
                Some("save") => app.hub.save_profile(name),
                Some("delete") => {
                    app.hub.delete_profile(name);
                    Ok(())
                }
                _ => Err("Unknown action.".into()),
            };
            match done {
                Ok(()) => Response::ok(),
                Err(why) => Response::error(400, &why),
            }
        }
        ("POST", "/api/light/same") => match body_json(req).map(|v| v.get("same").and_then(Value::as_bool)) {
            Ok(Some(same)) => {
                app.hub.set_same_light(same);
                Response::ok()
            }
            Ok(None) => Response::error(400, "Say yes or no."),
            Err(r) => r,
        },
        ("POST", "/api/light/match") => {
            let v = match body_json(req) {
                Ok(v) => v,
                Err(r) => return r,
            };
            let id = v.get("id").and_then(Value::as_str).unwrap_or_default();
            if !app.hub.snapshot().lights.iter().any(|z| z.id == id) {
                return Response::error(404, "No such light.");
            }
            match v.get("match").and_then(hub::match_from_json) {
                Some(m) => {
                    app.hub.set_light_match(id, m);
                    Response::ok()
                }
                None => Response::error(400, "That is not a correction."),
            }
        }
        ("POST", "/api/light") => {
            let v = match body_json(req) {
                Ok(v) => v,
                Err(r) => return r,
            };
            let id = v.get("id").and_then(Value::as_str).unwrap_or_default();
            if id == "*" {
                return match v.get("light").and_then(hub::light_from_json) {
                    Some(light) => {
                        app.hub.set_all_lights(light);
                        Response::ok()
                    }
                    None => Response::error(400, "That is not a light."),
                };
            }
            let snap = app.hub.snapshot();
            let known = snap.lights.iter().any(|z| z.id == id);
            match (known, v.get("light").and_then(hub::light_from_json)) {
                (true, Some(light)) => {
                    app.hub.set_light(id, light);
                    Response::ok()
                }
                (false, _) => Response::error(404, "No such light."),
                (_, None) => Response::error(400, "That is not a light."),
            }
        }
        ("POST", "/api/usb") => {
            let v = match body_json(req) {
                Ok(v) => v,
                Err(r) => return r,
            };
            let id = v.get("id").and_then(Value::as_str).unwrap_or_default();
            let Some(blocked) = v.get("blocked").and_then(Value::as_bool) else {
                return Response::error(400, "Say whether to block or unblock.");
            };
            match app.core.request_block(id, blocked) {
                Ok(()) => Response::ok(),
                Err(why) => Response::error(400, &why),
            }
        }
        ("POST", "/api/usb/unblock-all") => {
            app.core.unblock_all();
            Response::ok()
        }
        ("POST", "/api/driver/install") => {
            app.hub.install_driver();
            Response::ok()
        }
        ("POST", "/api/update/check") => {
            app.core.check_for_update(true);
            Response::ok()
        }
        ("POST", "/api/update/run") => {
            app.core.run_update();
            Response::ok()
        }
        ("POST", "/api/update/cancel") => {
            app.core.cancel_update();
            Response::ok()
        }
        ("POST", "/api/update/dismiss") => {
            app.core.dismiss_update();
            Response::ok()
        }
        ("POST", "/api/update/page") => {
            app.core.open_release_page();
            Response::ok()
        }
        ("POST", "/api/updates/check") => match app.updates.check() {
            Ok(()) => Response::ok(),
            Err(e) => Response::error(409, &e),
        },
        ("POST", "/api/updates/install") => {
            let v = match body_json(req) {
                Ok(v) => v,
                Err(r) => return r,
            };
            // an id of the list and nothing else: what it stands for is looked up, never taken from the page
            let Some(id) = v.get("id").and_then(Value::as_str) else {
                return Response::error(400, "Say which update.");
            };
            let without = v.get("withoutRestorePoint").and_then(Value::as_bool).unwrap_or(false);
            match app.updates.install(id, without) {
                Ok(()) => Response::ok(),
                Err(e) => Response::error(409, &e),
            }
        }
        ("POST", "/api/updates/cancel") => {
            app.updates.cancel();
            Response::ok()
        }
        ("POST", "/api/updates/dismiss") => {
            app.updates.dismiss();
            Response::ok()
        }
        ("POST", "/api/mcp") => {
            let v = match body_json(req) {
                Ok(v) => v,
                Err(r) => return r,
            };
            if let Some(on) = v.get("enabled").and_then(Value::as_bool) {
                app.mcp.set_enabled(on);
            }
            if v.get("newKey").and_then(Value::as_bool) == Some(true) {
                app.mcp.set_key(new_token());
            }
            Response::ok()
        }
        ("POST", "/api/quit") => {
            (app.quit)();
            Response::ok()
        }
        ("GET", "/api/export") => Response::json(200, app.hub.export()),
        ("POST", "/api/import") => {
            let v = match body_json(req) {
                Ok(v) => v,
                Err(r) => return r,
            };
            let headers: Vec<String> = app
                .hub
                .snapshot()
                .fans
                .iter()
                .filter(|f| f.controllable && !f.pump)
                .map(|f| f.id.clone())
                .collect();
            match app.hub.import(&v, &headers) {
                Ok(said) => Response::json(200, json!({"ok": true, "said": said})),
                Err(why) => Response::error(400, &why),
            }
        }
        ("POST", "/api/restart") => match (app.restart)() {
            Ok(()) => Response::ok(),
            Err(why) => Response::error(500, &format!("Nordath Control could not start again: {why}")),
        },
        ("GET", _) => Response::new(404, "text/plain; charset=utf-8", "Not found."),
        _ => Response::error(405, "Not allowed."),
    }
}

/// The answer to a request, checks included.
pub fn handle(app: &App, port: u16, token: &str, req: &Request) -> Response {
    if req.path == "/mcp" {
        return mcp_endpoint(app, port, req);
    }
    let mut resp = match authorize(req, port, token) {
        Err(r) => r,
        Ok(()) if req.method == "GET" && req.path == "/" && req.query.contains("t=") => {
            // a visit with the key: it becomes the cookie (replacing one of an earlier run: cookies ignore the port) and the address loses it
            let mut r = Response::new(302, "text/plain; charset=utf-8", "");
            r.headers.push(("Location", "/".into()));
            r.headers.push((
                "Set-Cookie",
                format!("nordath={token}; Path=/; HttpOnly; SameSite=Strict; Max-Age=31536000"),
            ));
            r
        }
        Ok(()) => route(app, req),
    };
    resp.headers.push((
        "Content-Security-Policy",
        "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' data:; font-src 'self'; connect-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'"
            .into(),
    ));
    resp.headers.push(("X-Content-Type-Options", "nosniff".into()));
    resp.headers.push(("Referrer-Policy", "no-referrer".into()));
    resp.headers.push(("Cache-Control", "no-store".into()));
    resp
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        202 => "Accepted",
        401 => "Unauthorized",
        302 => "Found",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        415 => "Unsupported Media Type",
        421 => "Misdirected Request",
        429 => "Too Many Requests",
        _ => "Error",
    }
}

/// Reads one request; `None` when the connection ended or sent something that is not a request.
fn read_request(reader: &mut BufReader<TcpStream>) -> Option<Request> {
    let mut line = String::new();
    let mut head = 0;
    reader.read_line(&mut line).ok().filter(|n| *n > 0)?;
    head += line.len();
    let mut parts = line.split_whitespace();
    let (method, target) = (parts.next()?.to_string(), parts.next()?.to_string());
    let (path, query) = target
        .split_once('?')
        .map(|(p, q)| (p.to_string(), q.to_string()))
        .unwrap_or((target, String::new()));
    let mut headers = HashMap::new();
    loop {
        let mut h = String::new();
        reader.read_line(&mut h).ok().filter(|n| *n > 0)?;
        head += h.len();
        if head > MAX_HEAD {
            return None;
        }
        let h = h.trim_end();
        if h.is_empty() {
            break;
        }
        let (k, v) = h.split_once(':')?;
        headers.insert(k.trim().to_lowercase(), v.trim().to_string());
    }
    let length: usize = headers.get("content-length").and_then(|v| v.parse().ok()).unwrap_or(0);
    if length > MAX_BODY {
        return None;
    }
    let mut body = vec![0u8; length];
    reader.read_exact(&mut body).ok()?;
    Some(Request {
        method,
        path,
        query,
        headers,
        body,
    })
}

fn serve(app: Arc<App>, port: u16, token: String, stream: TcpStream) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));
    let Ok(mut out) = stream.try_clone() else { return };
    let mut reader = BufReader::new(stream);
    while let Some(req) = read_request(&mut reader) {
        let resp = handle(&app, port, &token, &req);
        let mut head = format!(
            "HTTP/1.1 {} {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: keep-alive\r\n",
            resp.status,
            reason(resp.status),
            resp.content_type,
            resp.body.len()
        );
        for (k, v) in &resp.headers {
            head.push_str(&format!("{k}: {v}\r\n"));
        }
        head.push_str("\r\n");
        if out.write_all(head.as_bytes()).is_err() || out.write_all(&resp.body).is_err() {
            return;
        }
    }
}

/// The name the interface is opened under.
pub const HOST: &str = "nordath-control.localhost";

/// The port Nordath Control keeps to, so that the address is the same from one run to the next (a bookmark, the browser's history).
pub const PORT: u16 = 47615;

/// Starts listening on the loopback address, on `preferred` when it is free (0 or taken: any free port); the port.
pub fn start(app: Arc<App>, token: String, preferred: u16) -> std::io::Result<u16> {
    let listener = TcpListener::bind(("127.0.0.1", preferred)).or_else(|_| TcpListener::bind("127.0.0.1:0"))?;
    let port = listener.local_addr()?.port();
    let remote_app = app.clone();
    std::thread::spawn(move || remote_loop(remote_app));
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let (app, token) = (app.clone(), token.clone());
            std::thread::spawn(move || serve(app, port, token, stream));
        }
    });
    Ok(port)
}

/// What the remote view shows: the temperatures, the loads, the power and the fans, as text.
fn remote_state(app: &App) -> Value {
    let snap = app.hub.snapshot();
    let tiles: Vec<Value> = snap
        .sensors
        .iter()
        .filter(|s| {
            [
                "cpu-temp",
                "cpu-load",
                "cpu-power",
                "gpu0-temp",
                "gpu0-load",
                "gpu0-power",
                "total-power",
                "ram-load",
            ]
            .contains(&s.id.as_str())
        })
        .map(|s| json!({"name": format!("{} {}", s.group, s.name), "text": s.text(), "hot": s.kind == Kind::Temp && s.value >= hub::HOT}))
        .collect();
    let fans: Vec<Value> = snap
        .fans
        .iter()
        .map(|f| json!({"name": f.name, "text": match (f.rpm, f.percent) { (Some(r), Some(p)) => format!("{r} rpm, {p}%"), (Some(r), None) => format!("{r} rpm"), _ => "-".into() }}))
        .collect();
    json!({"tiles": tiles, "fans": fans})
}

/// The remote view: while it is on, a port on the local network answers the PIN page and the read-only state; when it is turned off the port is closed.
fn remote_loop(app: Arc<App>) {
    let gate = Arc::new(std::sync::Mutex::new(crate::remote::Gate::default()));
    let mut listener: Option<TcpListener> = None;
    loop {
        let on = app.hub.remote().0;
        match (on, listener.is_some()) {
            (true, false) => {
                listener = TcpListener::bind(("0.0.0.0", crate::remote::PORT)).ok().inspect(|l| {
                    let _ = l.set_nonblocking(true);
                });
            }
            (false, true) => listener = None,
            _ => {}
        }
        let mut idle = true;
        if let Some(l) = &listener {
            while let Ok((stream, _)) = l.accept() {
                idle = false;
                let (app, gate) = (app.clone(), gate.clone());
                std::thread::spawn(move || {
                    let _ = stream.set_nonblocking(false);
                    serve_remote(&app, &gate, stream)
                });
            }
        }
        if idle {
            std::thread::sleep(Duration::from_millis(250));
        }
    }
}

fn serve_remote(app: &App, gate: &std::sync::Mutex<crate::remote::Gate>, stream: TcpStream) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));
    let Ok(mut out) = stream.try_clone() else { return };
    let mut reader = BufReader::new(stream);
    while let Some(req) = read_request(&mut reader) {
        let (on, pin) = app.hub.remote();
        let resp = if on {
            crate::remote::respond(&mut gate.lock().unwrap(), &pin, &req, std::time::Instant::now(), new_token, || {
                remote_state(app)
            })
        } else {
            Response::new(404, "text/plain; charset=utf-8", "Not found.")
        };
        let mut head = format!(
            "HTTP/1.1 {} {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: keep-alive\r\n",
            resp.status,
            reason(resp.status),
            resp.content_type,
            resp.body.len()
        );
        for (k, v) in &resp.headers {
            head.push_str(&format!("{k}: {v}\r\n"));
        }
        head.push_str("\r\n");
        if out.write_all(head.as_bytes()).is_err() || out.write_all(&resp.body).is_err() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::Demo;
    use crate::http::fake::FakeHttp;

    const TOKEN: &str = "k3y";
    const PORT: u16 = 4711;

    fn app() -> App {
        let hw: Arc<dyn crate::hardware::Hardware> = Arc::new(crate::hardware::Demo::new());
        let core = Core::new(Arc::new(Demo::new()), Arc::new(FakeHttp::default()), hw.clone());
        core.list();
        let hub = Hub::start(hw, None);
        for _ in 0..100 {
            if hub.snapshot().loaded {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        App {
            hub,
            core,
            mcp: Mcp::open("m".repeat(48), None),
            updates: Updates::new(None, Arc::new(FakeHttp::default())),
            quit: Box::new(|| {}),
            restart: Box::new(|| Ok(())),
        }
    }

    fn get(path: &str, headers: &[(&str, &str)]) -> Request {
        request("GET", path, headers, b"")
    }

    fn request(method: &str, path: &str, headers: &[(&str, &str)], body: &[u8]) -> Request {
        let (path, query) = path.split_once('?').unwrap_or((path, ""));
        let mut h: HashMap<String, String> = headers.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        h.entry("host".into()).or_insert(format!("127.0.0.1:{PORT}"));
        Request {
            method: method.into(),
            path: path.into(),
            query: query.into(),
            headers: h,
            body: body.to_vec(),
        }
    }

    fn post(path: &str, body: &str) -> Request {
        request(
            "POST",
            path,
            &[
                ("cookie", "nordath=k3y"),
                ("origin", "http://127.0.0.1:4711"),
                ("content-type", "application/json"),
            ],
            body.as_bytes(),
        )
    }

    fn status(app: &App, req: Request) -> u16 {
        handle(app, PORT, TOKEN, &req).status
    }

    #[test]
    fn the_page_needs_the_key_and_the_key_becomes_a_cookie() {
        let app = app();
        assert_eq!(status(&app, get("/", &[])), 403);
        assert_eq!(status(&app, get("/?t=wrong", &[])), 403);
        let r = handle(&app, PORT, TOKEN, &get("/?t=k3y", &[]));
        assert_eq!(r.status, 302);
        assert!(r
            .headers
            .iter()
            .any(|(k, v)| *k == "Set-Cookie" && v.contains("HttpOnly") && v.contains("SameSite=Strict")));
        assert_eq!(status(&app, get("/", &[("cookie", "nordath=k3y")])), 200);
        assert_eq!(status(&app, get("/app.js", &[("cookie", "other=1; nordath=k3y")])), 200);
        // a cookie left by an earlier run (cookies ignore the port) must not stop the new key from replacing it
        assert_eq!(status(&app, get("/?t=k3y", &[("cookie", "nordath=old")])), 302);
        // the key in an address is no use for the rest
        assert_eq!(status(&app, get("/api/state?t=k3y", &[])), 403);
    }

    #[test]
    fn nordath_localhost_is_answered() {
        let app = app();
        let mut r = get("/", &[("cookie", "nordath=k3y")]);
        r.headers.insert("host".into(), format!("nordath-control.localhost:{PORT}"));
        assert_eq!(status(&app, r), 200);
    }

    #[test]
    fn another_address_is_refused_even_with_the_key() {
        let app = app();
        let mut r = get("/", &[("cookie", "nordath=k3y")]);
        r.headers.insert("host".into(), "evil.example:4711".into());
        assert_eq!(status(&app, r), 421);
        let mut r = get("/", &[("cookie", "nordath=k3y")]);
        r.headers.insert("host".into(), "127.0.0.1:1".into());
        assert_eq!(status(&app, r), 421);
    }

    #[test]
    fn a_change_must_come_from_the_page_itself() {
        let app = app();
        let body = br#"{"id":"x","blocked":false}"#;
        let ok = [("cookie", "nordath=k3y"), ("content-type", "application/json")];
        assert_eq!(status(&app, request("POST", "/api/usb", &ok, body)), 403, "no origin");
        let other = [
            ("cookie", "nordath=k3y"),
            ("content-type", "application/json"),
            ("origin", "http://evil.example"),
        ];
        assert_eq!(status(&app, request("POST", "/api/usb", &other, body)), 403);
        let form = [
            ("cookie", "nordath=k3y"),
            ("content-type", "text/plain"),
            ("origin", "http://127.0.0.1:4711"),
        ];
        assert_eq!(status(&app, request("POST", "/api/usb", &form, body)), 415);
        let nokey = [("content-type", "application/json"), ("origin", "http://127.0.0.1:4711")];
        assert_eq!(status(&app, request("POST", "/api/usb", &nokey, body)), 403);
    }

    #[test]
    fn an_update_is_named_by_its_id_and_only_the_page_can_ask_for_one() {
        let app = app();
        assert_eq!(
            status(&app, post("/api/updates/install", r#"{"url":"https://dlcdnets.asus.com/a.zip"}"#)),
            400
        );
        // no Windows here: refused, and nothing is running
        assert_eq!(status(&app, post("/api/updates/install", r#"{"id":"asus-0"}"#)), 409);
        assert_eq!(status(&app, post("/api/updates/check", "{}")), 409);
        let mut stranger = post("/api/updates/install", r#"{"id":"asus-0"}"#);
        stranger.headers.remove("origin");
        assert_eq!(status(&app, stranger), 403);
        // neither an assistant nor the phone page knows of it
        for source in [include_str!("mcp.rs"), include_str!("remote.rs")] {
            assert!(!source.contains("updates"));
        }
    }

    #[test]
    fn the_state_describes_the_machine() {
        let app = app();
        let r = handle(&app, PORT, TOKEN, &get("/api/state", &[("cookie", "nordath=k3y")]));
        assert_eq!(r.status, 200);
        let v: Value = serde_json::from_slice(&r.body).unwrap();
        assert!(v["sensors"].as_array().unwrap().iter().any(|s| s["kind"] == "temp"));
        assert!(v["fans"][0]["setting"]["curve"].as_array().unwrap().len() >= 2);
        assert!(v["lights"].as_array().is_some_and(|l| !l.is_empty()));
        assert!(v["usb"]["devices"].as_array().is_some_and(|d| !d.is_empty()));
        assert_eq!(v["hot"], 85.0);
        let csp = r.headers.iter().find(|(k, _)| *k == "Content-Security-Policy").unwrap();
        assert!(csp.1.contains("default-src 'none'"));
    }

    #[test]
    fn the_page_wears_the_websites_face_from_inside_the_program() {
        let app = app();
        let css = String::from_utf8(handle(&app, PORT, TOKEN, &get("/app.css", &[("cookie", "nordath=k3y")])).body).unwrap();
        for path in ["/fonts/PlusJakartaSans-variable.woff2", "/fonts/Geist-variable.woff2"] {
            let font = handle(&app, PORT, TOKEN, &get(path, &[("cookie", "nordath=k3y")]));
            assert_eq!(font.status, 200);
            assert_eq!(&font.body[..4], b"wOF2", "a woff2 file");
            assert!(css.contains(path));
        }
        let font = handle(&app, PORT, TOKEN, &get("/fonts/Geist-variable.woff2", &[("cookie", "nordath=k3y")]));
        // nothing is loaded from outside, and the font is allowed from the program itself
        let csp = font.headers.iter().find(|(k, _)| *k == "Content-Security-Policy").unwrap();
        assert!(csp.1.contains("font-src 'self'") && !csp.1.contains("http"));
    }

    #[test]
    fn a_fan_and_a_light_are_set_and_a_wrong_one_is_refused() {
        let app = app();
        let state: Value =
            serde_json::from_slice(&handle(&app, PORT, TOKEN, &get("/api/state", &[("cookie", "nordath=k3y")])).body).unwrap();
        let fan = state["fans"][0]["id"].as_str().unwrap().to_string();
        let setting = json!({"mode": "fixed", "fixed": 70, "curve": [[30, 30], [80, 100]]});
        assert_eq!(
            status(&app, post("/api/fan", &json!({"id": fan, "setting": setting}).to_string())),
            200
        );
        assert_eq!(app.hub.fan_setting(&fan).fixed, 70);
        assert_eq!(
            status(&app, post("/api/fan", &json!({"id": "nope", "setting": setting}).to_string())),
            404
        );
        assert_eq!(status(&app, post("/api/fan", "not json")), 400);
        let light = state["lights"][0]["id"].as_str().unwrap().to_string();
        let l = json!({"effect": "static", "color": [1, 2, 3], "brightness": 40});
        assert_eq!(status(&app, post("/api/light", &json!({"id": light, "light": l}).to_string())), 200);
        assert_eq!(
            status(
                &app,
                post("/api/light", &json!({"id": light, "light": {"effect": "disco"}}).to_string())
            ),
            400
        );
        assert_eq!(
            status(&app, post("/api/light", &json!({"id": "nope", "light": l}).to_string())),
            404
        );
    }

    #[test]
    fn a_keyboard_cannot_be_blocked_through_the_server() {
        let app = app();
        let state: Value =
            serde_json::from_slice(&handle(&app, PORT, TOKEN, &get("/api/state", &[("cookie", "nordath=k3y")])).body).unwrap();
        let keyboard = state["usb"]["devices"]
            .as_array()
            .unwrap()
            .iter()
            .find(|d| d["protected"] == true)
            .unwrap()["id"]
            .clone();
        assert_eq!(
            status(&app, post("/api/usb", &json!({"id": keyboard, "blocked": true}).to_string())),
            400
        );
    }

    #[test]
    fn tokens_are_long_and_different() {
        assert_eq!(new_token().len(), 48);
        assert_ne!(new_token(), new_token());
        assert!(same("abc", "abc") && !same("abc", "abd") && !same("abc", "ab"));
    }

    #[test]
    fn the_mcp_endpoint_needs_to_be_on_and_the_key_and_no_web_page() {
        let app = app();
        let host = [("host", "127.0.0.1:4711")];
        let call = |headers: &[(&str, &str)], body: &str| {
            let mut h = host.to_vec();
            h.extend_from_slice(headers);
            handle(&app, PORT, TOKEN, &request("POST", "/mcp", &h, body.as_bytes()))
        };
        let list = r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#;
        let key = [("authorization", "Bearer mmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmm")];
        assert_eq!(call(&key, list).status, 403, "off by default");
        app.mcp.set_enabled(true);
        assert_eq!(call(&[], list).status, 401);
        assert_eq!(call(&[("authorization", "Bearer nope")], list).status, 401);
        assert_eq!(
            call(&[("authorization", key[0].1), ("origin", "http://evil.example")], list).status,
            403
        );
        let r = call(&key, list);
        assert_eq!(r.status, 200);
        let v: Value = serde_json::from_slice(&r.body).unwrap();
        assert!(v["result"]["tools"].as_array().unwrap().iter().any(|t| t["name"] == "set_light"));
        // a notification gets no answer
        assert_eq!(call(&key, r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#).status, 202);
        // a light can be set
        let state: Value =
            serde_json::from_slice(&handle(&app, PORT, TOKEN, &get("/api/state", &[("cookie", "nordath=k3y")])).body).unwrap();
        let id = state["lights"][0]["id"].as_str().unwrap().to_string();
        let set = json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"set_light","arguments":{"id": id, "effect":"strobe","color":"#102030"}}});
        let v: Value = serde_json::from_slice(&call(&key, &set.to_string()).body).unwrap();
        assert!(v["result"]["isError"].is_null());
    }

    #[test]
    fn the_notice_is_asked_until_it_is_accepted_and_the_upkeep_is_in_the_state() {
        let app = app();
        let st = state_of(&app);
        assert_eq!(st["terms"]["accepted"], false);
        let version = st["terms"]["version"].as_u64().unwrap();
        assert_eq!(status(&app, post("/api/terms", r#"{"version":0}"#)), 400);
        assert_eq!(status(&app, post("/api/terms", &format!(r#"{{"version":{}}}"#, version + 1))), 400);
        assert_eq!(state_of(&app)["terms"]["accepted"], false);
        assert_eq!(status(&app, post("/api/terms", &format!(r#"{{"version":{version}}}"#))), 200);
        assert_eq!(state_of(&app)["terms"]["accepted"], true);
        // a request that does not carry the key cannot accept it for the player
        assert_eq!(
            status(
                &app,
                request(
                    "POST",
                    "/api/terms",
                    &[("origin", "http://127.0.0.1:4711"), ("content-type", "application/json")],
                    b"{}"
                )
            ),
            403
        );
        let upkeep = state_of(&app)["upkeep"].clone();
        assert!(upkeep.as_array().unwrap().len() >= 2, "the two parts, then the fans");
        assert_eq!(upkeep[0]["verdict"], "learning");
    }

    fn state_of(app: &App) -> Value {
        serde_json::from_slice(&handle(app, PORT, TOKEN, &get("/api/state", &[("cookie", "nordath=k3y")])).body).unwrap()
    }

    fn body_of(app: &App, req: Request) -> Value {
        serde_json::from_slice(&handle(app, PORT, TOKEN, &req).body).unwrap()
    }

    #[test]
    fn scenes_follow_and_screens_are_driven_through_the_api() {
        let app = app();
        // one light for every light, then a scene of it
        let all = json!({"id": "*", "light": {"effect": "static", "color": [1, 2, 3], "brightness": 50}});
        assert_eq!(status(&app, post("/api/light", &all.to_string())), 200);
        assert_eq!(
            status(
                &app,
                post("/api/light", &json!({"id": "*", "light": {"effect": "disco"}}).to_string())
            ),
            400
        );
        let state = state_of(&app);
        let lights = state["lights"].as_array().unwrap();
        assert!(lights.iter().all(|z| z["light"] == lights[0]["light"]));
        assert_eq!((&state["sameLight"], &state["everyLight"]), (&json!(true), &lights[0]["light"]));
        assert_eq!(status(&app, post("/api/light/same", r#"{"same":"maybe"}"#)), 400);
        assert_eq!(status(&app, post("/api/light/same", r#"{"same":false}"#)), 200);
        assert_eq!(state_of(&app)["sameLight"], false);
        assert_eq!(status(&app, post("/api/light/same", r#"{"same":true}"#)), 200);
        // a correction changes what the device is told, never the colour that is shown
        let first = lights[0]["id"].clone();
        for (m, code) in [(json!([80, 100, 60]), 200), (json!([80, 100]), 400), (json!([0, 100, 100]), 400)] {
            assert_eq!(
                status(&app, post("/api/light/match", &json!({"id": first, "match": m}).to_string())),
                code
            );
        }
        assert_eq!(status(&app, post("/api/light/match", r#"{"id":"nope","match":[90,90,90]}"#)), 404);
        let now = state_of(&app);
        assert_eq!(
            (&now["lights"][0]["match"], &now["lights"][0]["light"]),
            (&json!([80, 100, 60]), &lights[0]["light"])
        );
        assert_eq!(status(&app, post("/api/scene", r#"{"action":"save","name":"Night"}"#)), 200);
        assert_eq!(status(&app, post("/api/scene", r#"{"action":"save","name":""}"#)), 400);
        assert_eq!(status(&app, post("/api/scene", r#"{"action":"apply","name":"nope"}"#)), 400);
        assert_eq!(status(&app, post("/api/scene", r#"{"action":"apply","name":"Night"}"#)), 200);
        assert_eq!(state_of(&app)["scenes"][0]["name"], "Night");
        assert_eq!(status(&app, post("/api/scene", r#"{"action":"delete","name":"Night"}"#)), 200);
        assert!(state_of(&app)["scenes"].as_array().unwrap().is_empty());
        // lights that follow a temperature: only a temperature Nordath Control reads, and a range that makes sense
        let rule = json!({"sensor": "cpu-temp", "low": 40, "high": 80, "cool": [0, 0, 255], "hot": [255, 0, 0]});
        assert_eq!(
            status(&app, post("/api/follow", &json!({"on": true, "rule": rule}).to_string())),
            200
        );
        assert_eq!(state_of(&app)["follow"]["on"], true);
        let load = json!({"sensor": "cpu-load", "low": 40, "high": 80, "cool": [0, 0, 255], "hot": [255, 0, 0]});
        assert_eq!(
            status(&app, post("/api/follow", &json!({"on": true, "rule": load}).to_string())),
            400
        );
        let backwards = json!({"sensor": "cpu-temp", "low": 80, "high": 40, "cool": [0, 0, 255], "hot": [255, 0, 0]});
        assert_eq!(
            status(&app, post("/api/follow", &json!({"on": true, "rule": backwards}).to_string())),
            400
        );
        assert_eq!(status(&app, post("/api/follow", r#"{"on":false}"#)), 200);
        assert_eq!(state_of(&app)["follow"]["on"], false);
        // a screen
        let st = state_of(&app);
        assert_eq!(st["monitors"][0]["id"], "mon0");
        assert_eq!(status(&app, post("/api/monitor", r#"{"id":"mon0","percent":30}"#)), 200);
        assert_eq!(status(&app, post("/api/monitor", r#"{"id":"mon9","percent":30}"#)), 400);
        assert_eq!(status(&app, post("/api/monitor", r#"{"id":"mon0"}"#)), 400);
        // the self-check is there
        assert!(st["check"]["items"].as_array().unwrap().len() > 5);
    }

    #[test]
    fn a_fan_can_be_ignored_and_watched_again() {
        let app = app();
        let st = state_of(&app);
        let id = st["fans"][0]["id"].as_str().unwrap().to_string();
        assert_eq!(st["fans"][0]["ignored"], false);
        assert_eq!(
            status(&app, post("/api/fan/ignore", &json!({"id": id, "ignore": true}).to_string())),
            200
        );
        assert_eq!(state_of(&app)["fans"][0]["ignored"], true);
        assert_eq!(
            status(&app, post("/api/fan/ignore", &json!({"id": id, "ignore": false}).to_string())),
            200
        );
        assert_eq!(state_of(&app)["fans"][0]["ignored"], false);
        assert_eq!(status(&app, post("/api/fan/ignore", r#"{"id":"nope","ignore":true}"#)), 404);
        assert_eq!(status(&app, post("/api/fan/ignore", &json!({"id": id}).to_string())), 400);
    }

    #[test]
    fn a_header_can_be_marked_as_a_pump_and_unmarked() {
        let app = app();
        let _ = state_of(&app);
        let fan = |app: &App, id: &str| {
            let st = state_of(app);
            st["fans"].as_array().unwrap().iter().find(|f| f["id"] == id).unwrap().clone()
        };
        let mark = |id: &str, pump: bool| status(&app, post("/api/fan/pump", &json!({"id": id, "pump": pump}).to_string()));
        let id = "board-chassis-1";
        assert_eq!(fan(&app, id)["markedPump"], false);
        assert_eq!(mark(id, true), 200);
        assert_eq!(fan(&app, id)["markedPump"], true);
        assert_eq!(mark(id, false), 200);
        assert_eq!(fan(&app, id)["markedPump"], false);
        // the cooler's own pump stays one, and the graphics card has none
        assert_eq!(mark("cooler-pump", false), 400);
        assert_eq!(mark("gpu-fan", true), 400);
        assert_eq!(mark("nope", true), 404);
        assert_eq!(status(&app, post("/api/fan/pump", &json!({"id": id}).to_string())), 400);
    }

    #[test]
    fn driving_an_untried_chip_is_the_players_choice() {
        let app = app();
        assert_eq!(state_of(&app)["board"]["allowed"], false);
        assert_eq!(status(&app, post("/api/fans/allow", r#"{"allow":true}"#)), 200);
        assert_eq!(state_of(&app)["board"]["allowed"], true);
        assert_eq!(status(&app, post("/api/fans/allow", "{}")), 400);
    }

    #[test]
    fn where_the_fans_are_is_kept_checked_and_shown() {
        let app = app();
        let state = state_of(&app);
        let id = state["fans"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["controllable"] == true && f["pump"] != true)
            .map(|f| f["id"].as_str().unwrap().to_string())
            .unwrap();
        assert_eq!(state["layout"]["settings"]["gpu"], "horizontal");
        let body = json!({"gpu": "vertical", "counts": {"top": 2},
            "fans": {id.clone(): [{"face": "front", "flow": "intake", "angle": 20, "x": 0.03, "y": 0.5, "slot": "f1"}, {"face": "top", "flow": "exhaust", "angle": 0}]}});
        assert_eq!(status(&app, post("/api/layout", &body.to_string())), 200);
        let now = state_of(&app);
        assert_eq!(now["layout"]["settings"]["fans"][id.as_str()].as_array().unwrap().len(), 2);
        assert!(now["layout"]["case"]["rows"].as_array().unwrap().len() >= 5);
        assert_eq!(now["layout"]["settings"]["counts"]["top"], 2);
        // the place the page chose is kept, and it does not change how many fans the player said the header has
        assert_eq!(now["layout"]["settings"]["fans"][id.as_str()][0]["slot"], "f1");
        // nobody said the fans are on an AIO; once said, it is kept and shown beside what the benchmark found
        assert_eq!(now["smart"]["aio"], json!([]));
        let mut wet = body.clone();
        wet["fans"][id.as_str()][1]["aio"] = json!(true);
        assert_eq!(status(&app, post("/api/layout", &wet.to_string())), 200);
        let now = state_of(&app);
        assert_eq!(now["layout"]["settings"]["fans"][id.as_str()][1]["aio"], true);
        assert_eq!(now["layout"]["settings"]["fans"][id.as_str()][0]["aio"], false);
        assert_eq!(now["smart"]["aio"], json!([id]));
        assert_eq!(
            now["fans"].as_array().unwrap().iter().find(|f| f["id"] == id.as_str()).unwrap()["count"],
            1
        );
        // a header that is not there is refused, and so is nonsense
        let bad = json!({"fans": {"nope": [{"face": "front", "flow": "intake"}]}});
        assert_eq!(status(&app, post("/api/layout", &bad.to_string())), 404);
        assert_eq!(status(&app, post("/api/layout", "not json")), 400);
    }

    #[test]
    fn the_lights_rules_the_price_and_the_power_page_go_through_the_api() {
        let app = app();
        let zone = state_of(&app)["lights"][0]["id"].as_str().unwrap().to_string();
        let ok = json!({"zones": {zone.clone(): "card", "gone": "nonsense"}, "dangerRed": false});
        assert_eq!(status(&app, post("/api/follow/zones", &ok.to_string())), 200);
        let f = state_of(&app)["follow"].clone();
        assert_eq!(f["zones"][&zone], "card");
        assert!(f["zones"].get("gone").is_none());
        assert_eq!(f["dangerRed"], false);
        assert!(f["presets"].as_array().unwrap().len() >= 3);
        assert_eq!(status(&app, post("/api/danger/preview", "{}")), 200);
        // a price: usable, or refused
        assert_eq!(status(&app, post("/api/price", r#"{"price": 0.25, "currency": "$"}"#)), 200);
        assert_eq!(status(&app, post("/api/price", r#"{"price": -3}"#)), 400);
        assert_eq!(status(&app, post("/api/price", r#"{"currency": "x"}"#)), 400);
        let p = state_of(&app)["power"].clone();
        assert_eq!((p["price"].as_f64(), p["currency"].as_str()), (Some(0.25), Some("$")));
        assert_eq!(p["days"].as_array().unwrap().len(), 30);
        assert!(p["findings"].as_array().is_some_and(|f| !f.is_empty()));
        assert!(p["drives"].is_array() && p["startup"].is_array());
    }

    #[test]
    fn the_remote_view_has_a_pin_only_while_it_is_on_and_shows_no_controls() {
        let app = app();
        assert_eq!(state_of(&app)["remote"]["on"], false);
        assert_eq!(state_of(&app)["remote"]["pin"], "");
        assert_eq!(status(&app, post("/api/remote", r#"{"on": true}"#)), 200);
        let r = state_of(&app)["remote"].clone();
        let pin = r["pin"].as_str().unwrap().to_string();
        assert_eq!((r["on"].clone(), pin.len(), r["port"].as_u64()), (json!(true), 6, Some(47616)));
        // the same PIN while it stays on; a new one when asked
        assert_eq!(status(&app, post("/api/remote", r#"{"on": true}"#)), 200);
        assert_eq!(state_of(&app)["remote"]["pin"], pin.as_str());
        assert_eq!(status(&app, post("/api/remote", r#"{"on": true, "newPin": true}"#)), 200);
        assert_eq!(status(&app, post("/api/remote", r#"{"on": false}"#)), 200);
        assert_eq!(state_of(&app)["remote"]["pin"], "");
        // what the phone sees is text only: temperatures, loads, power and fans
        let v = remote_state(&app);
        assert!(v["tiles"].as_array().is_some_and(|t| !t.is_empty()));
        assert!(v["fans"].as_array().is_some_and(|f| !f.is_empty()));
        assert!(!v.to_string().contains("controllable"));
    }

    #[test]
    fn a_setup_can_be_saved_and_put_back_and_only_what_fits_this_pc_is_taken() {
        let app = app();
        let state = state_of(&app);
        let id = state["fans"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["controllable"] == true && f["pump"] != true)
            .map(|f| f["id"].as_str().unwrap().to_string())
            .unwrap();
        let layout = json!({"gpu": "vertical", "counts": {"top": 2}, "fans": {id.clone(): [{"face": "top", "flow": "exhaust", "angle": 0, "x": 0.5, "y": 0.97, "slot": "t1"}]}});
        assert_eq!(status(&app, post("/api/layout", &layout.to_string())), 200);
        let saved = body_of(&app, get("/api/export", &[("cookie", "nordath=k3y")]));
        assert_eq!(
            (saved["app"].as_str(), saved["kind"].as_str()),
            (Some("nordath-control"), Some("setup"))
        );
        // another PC's file: its headers are not ours, so nothing is placed; this PC's file puts it all back
        let mut elsewhere = saved.clone();
        elsewhere["layout"]["fans"] = json!({"other-pc-fan": [{"face": "top", "flow": "exhaust", "angle": 0, "slot": "t1"}]});
        let r = body_of(&app, post("/api/import", &elsewhere.to_string()));
        assert!(r["said"].as_str().unwrap().starts_with("0 fans placed"), "{r}");
        assert_eq!(state_of(&app)["layout"]["settings"]["fans"].as_object().unwrap().len(), 0);
        let r = body_of(&app, post("/api/import", &saved.to_string()));
        assert!(r["said"].as_str().unwrap().starts_with("1 fan placed"), "{r}");
        assert_eq!(state_of(&app)["layout"]["settings"]["gpu"], "vertical");
        assert_eq!(state_of(&app)["layout"]["settings"]["counts"]["top"], 2);
        // a file that is not a setup is refused
        assert_eq!(status(&app, post("/api/import", r#"{"hello": 1}"#)), 400);
    }

    #[test]
    fn a_restart_is_asked_through_the_program_and_a_failure_is_told() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let asked = Arc::new(AtomicBool::new(false));
        let mut app = app();
        assert_eq!(status(&app, post("/api/restart", "{}")), 200);
        let flag = asked.clone();
        app.restart = Box::new(move || {
            flag.store(true, Ordering::SeqCst);
            Err("no such file".into())
        });
        let r = handle(&app, PORT, TOKEN, &post("/api/restart", "{}"));
        assert!(asked.load(Ordering::SeqCst));
        assert_eq!(r.status, 500);
        assert!(String::from_utf8_lossy(&r.body).contains("no such file"));
    }

    #[test]
    fn the_state_says_which_run_of_the_program_it_comes_from() {
        let app = app();
        let (a, b) = (state_of(&app), state_of(&app));
        let id = a["instance"].as_str().unwrap();
        assert!(!id.is_empty() && id != "0");
        assert_eq!(a["instance"], b["instance"]);
    }

    #[test]
    fn how_many_fans_a_header_drives_can_be_said_and_is_checked() {
        let app = app();
        let st = state_of(&app);
        let fan = st["fans"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["controllable"] == true && f["pump"] == false)
            .unwrap()
            .clone();
        let id = fan["id"].as_str().unwrap().to_string();
        assert_eq!(fan["count"], 1);
        let say = |n: u64| status(&app, post("/api/fan/count", &json!({"id": id, "count": n}).to_string()));
        assert_eq!(say(3), 200);
        let now = state_of(&app);
        assert_eq!(
            now["fans"].as_array().unwrap().iter().find(|f| f["id"] == id.as_str()).unwrap()["count"],
            3
        );
        assert_eq!(say(0), 400);
        assert_eq!(say(99), 400);
        assert_eq!(say(1), 200);
        assert_eq!(status(&app, post("/api/fan/count", r#"{"id":"nope","count":2}"#)), 404);
        assert_eq!(status(&app, post("/api/fan/count", &json!({"id": id}).to_string())), 400);
        let pump = st["fans"].as_array().unwrap().iter().find(|f| f["pump"] == true);
        if let Some(p) = pump {
            assert_eq!(
                status(&app, post("/api/fan/count", &json!({"id": p["id"], "count": 2}).to_string())),
                400
            );
        }
    }

    #[test]
    fn an_assistant_can_read_the_history_and_the_check_and_set_all_lights() {
        let app = app();
        app.mcp.set_enabled(true);
        let key = [
            ("host", "127.0.0.1:4711"),
            ("authorization", "Bearer mmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmm"),
        ];
        let call = |name: &str, args: Value| -> Value {
            let body = json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":name,"arguments":args}});
            serde_json::from_slice(&handle(&app, PORT, TOKEN, &request("POST", "/mcp", &key, body.to_string().as_bytes())).body).unwrap()
        };
        let list = call("self_check", json!({}));
        assert!(list["result"]["isError"].is_null());
        let kept = call("get_history", json!({}));
        assert!(kept["result"]["content"][0]["text"].as_str().unwrap().contains("kept"));
        let lights = call("set_all_lights", json!({"effect": "static", "color": "#102030"}));
        assert!(lights["result"]["isError"].is_null());
        assert_eq!(
            call("set_all_lights", json!({"effect": "static", "color": "red"}))["result"]["isError"],
            true
        );
        assert_eq!(call("apply_scene", json!({"name": "nope"}))["result"]["isError"], true);
        assert_eq!(call("set_fan", json!({"id": "x", "mode": "smart"}))["result"]["isError"], true);
        assert!(call("get_monitors", json!({}))["result"]["isError"].is_null());
        let upkeep = call("get_maintenance", json!({}));
        assert!(upkeep["result"]["isError"].is_null());
        assert!(upkeep["result"]["content"][0]["text"].as_str().unwrap().contains("learning"));
    }
}
