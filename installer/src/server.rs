// Copyright (C) 2026 Nordath. SPDX-License-Identifier: GPL-3.0-only
//! The wizard's local page. It listens on 127.0.0.1 only and answers only the window the setup opened: the address carries a random token
//! that becomes a cookie, every request must name this host, and a POST must come from this page.

use crate::install::{self, Progress};
use crate::payload;
use crate::product::{self, Product};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const INDEX: &str = include_str!("../web/index.html");
const STYLE: &str = include_str!("../web/style.css");
const SCRIPT: &str = include_str!("../web/app.js");
/// Geist, the website's face (SIL Open Font License 1.1).
const FONT: &[u8] = include_bytes!("../web/Geist-variable.woff2");

pub struct App {
    pub product: Product,
    pub token: String,
    pub port: u16,
    pub progress: Mutex<Progress>,
    pub last_ping: Mutex<Option<Instant>>,
    pub quit: AtomicBool,
    pub busy: AtomicBool,
}

pub fn new_token() -> String {
    let mut b = [0u8; 16];
    getrandom::fill(&mut b).expect("the system has no random source");
    b.iter().map(|x| format!("{x:02x}")).collect()
}

struct Request {
    method: String,
    path: String,
    query: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Request {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
    fn cookie(&self, name: &str) -> Option<&str> {
        self.header("cookie")?
            .split(';')
            .filter_map(|c| c.trim().split_once('='))
            .find(|(k, _)| *k == name)
            .map(|(_, v)| v)
    }
}

fn read_request(stream: &mut TcpStream) -> Option<Request> {
    stream.set_read_timeout(Some(Duration::from_secs(10))).ok()?;
    let mut data = Vec::new();
    let mut buf = [0u8; 4096];
    let end = loop {
        let n = stream.read(&mut buf).ok()?;
        if n == 0 {
            return None;
        }
        data.extend_from_slice(&buf[..n]);
        if let Some(i) = data.windows(4).position(|w| w == b"\r\n\r\n") {
            break i;
        }
        if data.len() > 16 * 1024 {
            return None;
        }
    };
    let head = String::from_utf8_lossy(&data[..end]).into_owned();
    let mut lines = head.lines();
    let mut first = lines.next()?.split_whitespace();
    let (method, target) = (first.next()?.to_string(), first.next()?.to_string());
    let (path, query) = target
        .split_once('?')
        .map(|(a, b)| (a.to_string(), b.to_string()))
        .unwrap_or((target, String::new()));
    let headers: Vec<(String, String)> = lines
        .filter_map(|l| l.split_once(':'))
        .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
        .collect();
    let length: usize = headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("content-length"))
        .and_then(|(_, v)| v.parse().ok())
        .unwrap_or(0);
    if length > 8 * 1024 {
        return None;
    }
    let mut body = data[end + 4..].to_vec();
    while body.len() < length {
        let n = stream.read(&mut buf).ok()?;
        if n == 0 {
            return None;
        }
        body.extend_from_slice(&buf[..n]);
    }
    body.truncate(length);
    Some(Request {
        method,
        path,
        query,
        headers,
        body,
    })
}

fn respond(stream: &mut TcpStream, status: u16, content_type: &str, body: &[u8], extra: &[(&str, String)]) {
    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        409 => "Conflict",
        _ => "Error",
    };
    let mut head = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\nX-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\nContent-Security-Policy: default-src 'self'; img-src 'self' data:; style-src 'self' 'unsafe-inline'; script-src 'self' 'unsafe-inline'\r\n",
        body.len()
    );
    for (k, v) in extra {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    head.push_str("\r\n");
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(body);
}

fn json_response(stream: &mut TcpStream, status: u16, v: Value) {
    respond(stream, status, "application/json", v.to_string().as_bytes(), &[]);
}

/// The page, with this tool's name, colours and texts put in.
pub fn render_index(product: &Product) -> String {
    let data = product.to_page_json().to_string().replace('<', "\\u003c");
    INDEX
        .replace("{{NAME}}", &product.name.replace('<', "&lt;"))
        .replace("{{ACCENT}}", &product.accent)
        .replace("{{ACCENT_RGB}}", &product.accent_rgb())
        .replace("{{PRODUCT_JSON}}", &data)
}

pub fn handle(app: &Arc<App>, mut stream: TcpStream) {
    let Some(req) = read_request(&mut stream) else {
        return;
    };
    let host_ok = matches!(req.header("host"), Some(h) if h == format!("127.0.0.1:{}", app.port) || h == format!("localhost:{}", app.port));
    if !host_ok {
        return respond(&mut stream, 403, "text/plain", b"forbidden", &[]);
    }
    let token_in_query = req.query.split('&').any(|kv| kv == format!("t={}", app.token));
    let authed = req.cookie("nst") == Some(app.token.as_str());
    if req.method == "GET" && req.path == "/" && (token_in_query || authed) {
        let cookie = format!("nst={}; Path=/; HttpOnly; SameSite=Strict", app.token);
        return respond(
            &mut stream,
            200,
            "text/html; charset=utf-8",
            render_index(&app.product).as_bytes(),
            &[("Set-Cookie", cookie)],
        );
    }
    if !authed {
        return respond(&mut stream, 403, "text/plain", b"forbidden", &[]);
    }
    if req.method == "POST" && req.header("origin") != Some(format!("http://127.0.0.1:{}", app.port).as_str()) {
        return respond(&mut stream, 403, "text/plain", b"forbidden", &[]);
    }
    match (req.method.as_str(), req.path.as_str()) {
        ("GET", "/style.css") => respond(&mut stream, 200, "text/css", STYLE.as_bytes(), &[]),
        ("GET", "/app.js") => respond(&mut stream, 200, "text/javascript", SCRIPT.as_bytes(), &[]),
        ("GET", "/Geist-variable.woff2") => respond(&mut stream, 200, "font/woff2", FONT, &[]),
        ("GET", "/icon.png") => respond(&mut stream, 200, "image/png", product::ICON, &[]),
        ("GET", "/api/state") => {
            let mut v = app.progress.lock().unwrap().to_json();
            v["defaultDir"] = json!(install::default_dir(&app.product).display().to_string());
            v["windows"] = json!(cfg!(windows));
            json_response(&mut stream, 200, v);
        }
        ("GET", "/api/about") => json_response(
            &mut stream,
            200,
            json!({ "version": payload::VERSION, "size": payload::size(), "demo": payload::IS_DEMO }),
        ),
        ("POST", "/api/install") => {
            let body: Value = serde_json::from_slice(&req.body).unwrap_or(Value::Null);
            let Some(dir) = body["dir"]
                .as_str()
                .filter(|d| !d.trim().is_empty())
                .map(|d| PathBuf::from(d.trim()))
            else {
                return json_response(&mut stream, 400, json!({ "error": "choose a folder" }));
            };
            let shortcut = body["shortcut"].as_bool().unwrap_or(false);
            if app.busy.swap(true, Ordering::SeqCst) {
                return json_response(&mut stream, 409, json!({ "error": "an install is already running" }));
            }
            let app = Arc::clone(app);
            std::thread::spawn(move || {
                let _ = install::run(&app.product, &dir, shortcut, &app.progress);
                app.busy.store(false, Ordering::SeqCst);
            });
            json_response(&mut stream, 200, json!({ "ok": true }));
        }
        ("POST", "/api/launch") => {
            let path = app.progress.lock().unwrap().installed.clone();
            match path.map(|p| install::launch(std::path::Path::new(&p), None)) {
                Some(Ok(())) => json_response(&mut stream, 200, json!({ "ok": true })),
                Some(Err(e)) => json_response(&mut stream, 200, json!({ "error": e })),
                None => json_response(&mut stream, 400, json!({ "error": "nothing is installed yet" })),
            }
        }
        ("POST", "/api/ping") => {
            *app.last_ping.lock().unwrap() = Some(Instant::now());
            json_response(&mut stream, 200, json!({ "ok": true }));
        }
        ("POST", "/api/close") => {
            app.quit.store(true, Ordering::SeqCst);
            json_response(&mut stream, 200, json!({ "ok": true }));
        }
        _ => respond(&mut stream, 404, "text/plain", b"not found", &[]),
    }
}
