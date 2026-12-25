// Copyright (C) 2026 the Nordath Control contributors (AUTHORS.md). SPDX-License-Identifier: GPL-3.0-only
//! The remote view: a page for a phone on the same network that shows the temperatures, the loads and the fans, and nothing more. It is off until
//! the player turns it on, it opens a port on the local network only while it is on, a PIN opens it, a wrong PIN is slowed down, and it can only read:
//! there is no route that changes anything. The traffic is not encrypted, so it is meant for a home network. Pure and tested; the server owns the sockets.

use crate::server::{Request, Response};
use serde_json::{json, Value};
use std::time::{Duration, Instant};

/// The port the view listens on while it is on.
pub const PORT: u16 = 47616;
/// This many wrong PINs in a row lock the view for [`LOCK`].
const MAX_FAILS: usize = 5;
const LOCK: Duration = Duration::from_secs(300);
/// A phone stays signed in this long.
const SESSION: Duration = Duration::from_secs(12 * 3600);
const MAX_SESSIONS: usize = 16;

const PAGE: &str = include_str!("../web/remote.html");
const STYLE: &str = include_str!("../web/remote.css");
const SCRIPT: &str = include_str!("../web/remote.js");

/// A PIN of six digits from random bytes (no digit is more likely than another).
pub fn new_pin(random: &[u8]) -> String {
    random
        .iter()
        .filter(|b| **b < 250)
        .take(6)
        .map(|b| char::from(b'0' + b % 10))
        .collect()
}

#[derive(Default)]
pub struct Gate {
    fails: usize,
    locked_until: Option<Instant>,
    /// `(cookie, the PIN it was given for, when)`: a new PIN ends every session.
    sessions: Vec<(String, String, Instant)>,
}

#[derive(Debug, PartialEq)]
pub enum Denied {
    Wrong,
    Locked(u64),
}

fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |d, (x, y)| d | (x ^ y)) == 0
}

impl Gate {
    pub fn login(&mut self, given: &str, pin: &str, now: Instant, cookie: impl FnOnce() -> String) -> Result<String, Denied> {
        if let Some(until) = self.locked_until {
            if until > now {
                return Err(Denied::Locked((until - now).as_secs() + 1));
            }
            self.locked_until = None;
            self.fails = 0;
        }
        if pin.is_empty() || !same(given.trim(), pin) {
            self.fails += 1;
            if self.fails >= MAX_FAILS {
                self.locked_until = Some(now + LOCK);
                return Err(Denied::Locked(LOCK.as_secs()));
            }
            return Err(Denied::Wrong);
        }
        self.fails = 0;
        let c = cookie();
        self.sessions.retain(|(_, p, t)| p == pin && now.duration_since(*t) < SESSION);
        if self.sessions.len() >= MAX_SESSIONS {
            self.sessions.remove(0);
        }
        self.sessions.push((c.clone(), pin.to_string(), now));
        Ok(c)
    }

    pub fn allows(&self, cookie: &str, pin: &str, now: Instant) -> bool {
        !pin.is_empty()
            && self
                .sessions
                .iter()
                .any(|(c, p, t)| same(c, cookie) && p == pin && now.duration_since(*t) < SESSION)
    }
}

fn cookie_of(req: &Request) -> &str {
    req.headers
        .get("cookie")
        .and_then(|h| h.split(';').filter_map(|p| p.trim().strip_prefix("nordath-remote=")).next())
        .unwrap_or("")
}

/// Answers one request of the remote view. `state` builds what the page shows; it is asked only for a signed-in phone.
pub fn respond(
    gate: &mut Gate,
    pin: &str,
    req: &Request,
    now: Instant,
    new_cookie: impl FnOnce() -> String,
    state: impl FnOnce() -> Value,
) -> Response {
    let mut resp = match (req.method.as_str(), req.path.as_str()) {
        ("GET", "/") => Response::new(200, "text/html; charset=utf-8", PAGE),
        ("GET", "/r.css") => Response::new(200, "text/css; charset=utf-8", STYLE),
        ("GET", "/r.woff2") => Response::new(200, "font/woff2", crate::server::FONT),
        ("GET", "/r.js") => Response::new(200, "text/javascript; charset=utf-8", SCRIPT),
        ("GET", "/r/state") if gate.allows(cookie_of(req), pin, now) => Response::json(200, state()),
        ("GET", "/r/state") => Response::json(401, json!({"error": "Enter the PIN."})),
        ("POST", "/r/login") => {
            let given = serde_json::from_slice::<Value>(&req.body)
                .ok()
                .and_then(|v| v.get("pin").and_then(Value::as_str).map(str::to_string))
                .unwrap_or_default();
            match gate.login(&given, pin, now, new_cookie) {
                Ok(c) => {
                    let mut r = Response::json(200, json!({"ok": true}));
                    r.headers.push((
                        "Set-Cookie",
                        format!("nordath-remote={c}; Path=/; HttpOnly; SameSite=Strict; Max-Age=43200"),
                    ));
                    r
                }
                Err(Denied::Wrong) => Response::json(403, json!({"error": "That PIN is not right."})),
                Err(Denied::Locked(s)) => Response::json(
                    429,
                    json!({"error": format!("Too many wrong PINs. Try again in {} minutes.", s.div_ceil(60))}),
                ),
            }
        }
        _ => Response::new(404, "text/plain; charset=utf-8", "Not found."),
    };
    resp.headers.push((
        "Content-Security-Policy",
        "default-src 'none'; script-src 'self'; style-src 'self'; font-src 'self'; connect-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'".into(),
    ));
    resp.headers.push(("X-Content-Type-Options", "nosniff".into()));
    resp.headers.push(("Cache-Control", "no-store".into()));
    resp
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn req(method: &str, path: &str, cookie: Option<&str>, body: &str) -> Request {
        let mut headers = HashMap::new();
        if let Some(c) = cookie {
            headers.insert("cookie".to_string(), format!("a=b; nordath-remote={c}"));
        }
        Request {
            method: method.into(),
            path: path.into(),
            query: String::new(),
            headers,
            body: body.as_bytes().to_vec(),
        }
    }

    fn login(g: &mut Gate, pin: &str, given: &str, now: Instant) -> Response {
        respond(
            g,
            pin,
            &req("POST", "/r/login", None, &json!({"pin": given}).to_string()),
            now,
            || "cookie1".into(),
            || json!({}),
        )
    }

    #[test]
    fn a_pin_is_six_digits_and_skips_bytes_that_would_favour_a_digit() {
        assert_eq!(new_pin(&[0, 1, 2, 255, 252, 13, 4, 5, 6, 7]), "012345");
        assert_eq!(new_pin(&[255; 8]).len(), 0);
    }

    #[test]
    fn only_a_phone_that_gave_the_pin_reads_the_state_and_it_cannot_change_anything() {
        let (mut g, now) = (Gate::default(), Instant::now());
        let state = |g: &mut Gate, cookie| {
            respond(
                g,
                "123456",
                &req("GET", "/r/state", cookie, ""),
                now,
                String::new,
                || json!({"tiles": []}),
            )
        };
        assert_eq!(state(&mut g, None).status, 401);
        assert_eq!(state(&mut g, Some("cookie1")).status, 401);
        assert_eq!(login(&mut g, "123456", "000000", now).status, 403);
        let ok = login(&mut g, "123456", " 123456 ", now);
        assert_eq!(ok.status, 200);
        assert!(ok
            .headers
            .iter()
            .any(|(k, v)| *k == "Set-Cookie" && v.contains("HttpOnly") && v.contains("SameSite=Strict")));
        assert_eq!(state(&mut g, Some("cookie1")).status, 200);
        // a new PIN ends the session
        assert_eq!(
            respond(
                &mut g,
                "654321",
                &req("GET", "/r/state", Some("cookie1"), ""),
                now,
                String::new,
                || json!({})
            )
            .status,
            401
        );
        // nothing else is there: no control, no api, no other method
        for (m, p) in [
            ("POST", "/api/fan"),
            ("GET", "/api/state"),
            ("POST", "/r/state"),
            ("GET", "/mcp"),
            ("DELETE", "/"),
        ] {
            assert_eq!(
                respond(&mut g, "123456", &req(m, p, Some("cookie1"), "{}"), now, String::new, || json!({})).status,
                404,
                "{m} {p}"
            );
        }
        // the page itself needs no PIN: it is only the form
        assert_eq!(
            respond(&mut g, "123456", &req("GET", "/", None, ""), now, String::new, || json!({})).status,
            200
        );
    }

    #[test]
    fn wrong_pins_lock_the_view_for_a_while_even_for_the_right_one() {
        let (mut g, now) = (Gate::default(), Instant::now());
        for _ in 0..4 {
            assert_eq!(login(&mut g, "123456", "1", now).status, 403);
        }
        assert_eq!(login(&mut g, "123456", "1", now).status, 429);
        assert_eq!(login(&mut g, "123456", "123456", now).status, 429);
        // later it opens again, and the count starts again
        let later = now + LOCK + Duration::from_secs(1);
        assert_eq!(login(&mut g, "123456", "123456", later).status, 200);
        // a view with no PIN set never lets anyone in
        assert_eq!(login(&mut Gate::default(), "", "", now).status, 403);
    }

    #[test]
    fn a_session_ends_after_twelve_hours_and_the_cookie_is_found_among_others() {
        let (mut g, now) = (Gate::default(), Instant::now());
        g.login("123456", "123456", now, || "c".into()).unwrap();
        assert!(g.allows("c", "123456", now + Duration::from_secs(3600)));
        assert!(!g.allows("c", "123456", now + SESSION + Duration::from_secs(1)));
        assert!(!g.allows("", "123456", now));
        assert_eq!(cookie_of(&req("GET", "/", Some("xyz"), "")), "xyz");
    }
}
