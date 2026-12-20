// Copyright (C) 2026 the Nordath Control contributors (AUTHORS.md). SPDX-License-Identifier: GPL-3.0-only
//! What the interface shows that is not the hardware's (that is the hub's): the USB devices, which can be turned off and on, and Nordath Control's own update.
//! One [`Core`] is shared by the server's threads; every slow thing (Windows, the network) runs on a thread of its own.

use crate::backend::{Backend, How};
use crate::device::{self, Category, UsbDevice};
use crate::hardware::Hardware;
use crate::http::Http;
use crate::update_check::{self, Check, UpdateInfo};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How often the list is read again while the interface is open, so that a device plugged in later shows up.
const REFRESH: Duration = Duration::from_secs(3);
/// The list is not read while nobody has looked at it for this long.
const IDLE: Duration = Duration::from_secs(15);

/// The window that offers Nordath Control's own update.
#[derive(Clone)]
pub struct Modal {
    /// `offer`, `busy`, `error`, `current` or `unreachable`.
    pub stage: String,
    pub text: String,
    pub progress: Option<f64>,
    pub cancel: Arc<AtomicBool>,
}

#[derive(Default)]
struct State {
    devices: Vec<UsbDevice>,
    loaded: bool,
    listing: bool,
    /// What went wrong the last time, shown above the list.
    error: Option<String>,
    /// Devices Windows is turning on or off right now.
    working: HashSet<String>,
    update: Option<UpdateInfo>,
    checking: bool,
    modal: Option<Modal>,
}

pub struct Core {
    backend: Arc<dyn Backend>,
    http: Arc<dyn Http>,
    hardware: Arc<dyn Hardware>,
    state: Mutex<State>,
    /// When the interface last asked for the state.
    seen: Mutex<Instant>,
    /// Kept so that the tray icon can be taken away before the program is replaced by its update.
    tray: Mutex<Option<crate::winapi::Tray>>,
}

impl Core {
    pub fn new(backend: Arc<dyn Backend>, http: Arc<dyn Http>, hardware: Arc<dyn Hardware>) -> Arc<Core> {
        Arc::new(Core {
            backend,
            http,
            hardware,
            state: Mutex::new(State::default()),
            seen: Mutex::new(Instant::now()),
            tray: Mutex::new(None),
        })
    }

    pub fn keep_tray(&self, tray: Option<crate::winapi::Tray>) {
        *self.tray.lock().unwrap() = tray;
    }

    /// Reads the devices now and then as long as somebody looks at them.
    pub fn start(self: &Arc<Self>) {
        let core = self.clone();
        std::thread::spawn(move || loop {
            let looked = core.seen.lock().unwrap().elapsed() < IDLE;
            if looked || !core.state.lock().unwrap().loaded {
                core.list();
            }
            std::thread::sleep(REFRESH);
        });
    }

    /// Noted by every request of the interface: the list is only kept up to date while it is being looked at.
    pub fn touch(&self) {
        *self.seen.lock().unwrap() = Instant::now();
    }

    /// Reads the devices, unless a read is already running. Blocks until it is done.
    pub fn list(&self) {
        {
            let mut s = self.state.lock().unwrap();
            if s.listing {
                return;
            }
            s.listing = true;
        }
        let result = self.backend.list();
        let mut s = self.state.lock().unwrap();
        s.listing = false;
        s.loaded = true;
        match result {
            Ok(devices) => s.devices = device::group(devices),
            Err(e) => s.error = Some(e),
        }
    }

    /// Turns a device off (`blocked`) or back on, on a thread of its own, then reads the list again: Windows is the one that knows whether the
    /// device really is off.
    fn set_blocked(self: &Arc<Self>, id: &str, blocked: bool, how: How) {
        if !self.state.lock().unwrap().working.insert(id.to_string()) {
            return;
        }
        let (core, id) = (self.clone(), id.to_string());
        std::thread::spawn(move || {
            let result = core.backend.set_blocked(&id, blocked, how);
            {
                let mut s = core.state.lock().unwrap();
                s.working.remove(&id);
                match result {
                    Ok(()) => {
                        if let Some(d) = s.devices.iter_mut().find(|d| d.instance_id == id) {
                            d.blocked = blocked;
                        }
                        s.error = None;
                    }
                    Err(e) => s.error = Some(e),
                }
            }
            core.list();
        });
    }

    /// Turns a device off or on as the player asked. A keyboard or a mouse is never turned off, a controller is turned off at its inputs only (it
    /// keeps its power and its lights), and anything else whole; the interface has asked the player before it asks for that.
    pub fn request_block(self: &Arc<Self>, id: &str, blocked: bool) -> Result<(), String> {
        let device = self
            .state
            .lock()
            .unwrap()
            .devices
            .iter()
            .find(|d| d.instance_id == id)
            .cloned()
            .ok_or("That device is not there any more.")?;
        let how = if !blocked {
            How::Whole
        } else {
            match device.category() {
                Category::Essential => return Err("A keyboard or a mouse is never turned off: you would be locked out.".into()),
                Category::Controller => How::InputOnly,
                _ => How::Whole,
            }
        };
        self.set_blocked(id, blocked, how);
        Ok(())
    }

    pub fn unblock_all(self: &Arc<Self>) {
        let ids: Vec<String> = {
            let s = self.state.lock().unwrap();
            s.devices.iter().filter(|d| d.blocked).map(|d| d.instance_id.clone()).collect()
        };
        for id in ids {
            self.set_blocked(&id, false, How::Whole);
        }
    }

    /// Looks for a newer release on a thread of its own. `open` is for the player's own request: "up to date" and "can't check" are then said out
    /// loud, where at start only a newer release is.
    pub fn check_for_update(self: &Arc<Self>, open: bool) {
        {
            let mut s = self.state.lock().unwrap();
            if s.checking || s.modal.as_ref().is_some_and(|m| m.stage == "busy") {
                return;
            }
            s.checking = true;
        }
        let core = self.clone();
        std::thread::spawn(move || {
            let check = update_check::check(core.http.as_ref(), crate::VERSION);
            core.update_checked(check, open);
        });
    }

    /// Takes in the answer of a look for an update.
    pub fn update_checked(&self, check: Check, open: bool) {
        let mut s = self.state.lock().unwrap();
        s.checking = false;
        match check {
            Check::Newer(info) => {
                s.update = Some(info);
                s.modal = Some(modal("offer", ""));
            }
            Check::Current => {
                s.update = None;
                if open {
                    s.modal = Some(modal("current", ""));
                }
            }
            Check::Unreachable => {
                if open {
                    s.modal = Some(modal("unreachable", ""));
                }
            }
        }
    }

    fn update_failed(&self, text: &str) {
        let mut s = self.state.lock().unwrap();
        match s.modal.as_mut() {
            Some(m) => {
                m.stage = "error".into();
                m.text = text.to_string();
                m.progress = None;
            }
            None => s.error = Some(text.to_string()),
        }
    }

    /// Downloads the exe on a worker thread; when it is whole and checked Nordath Control hands over to it.
    pub fn run_update(self: &Arc<Self>) {
        let Some(info) = self.state.lock().unwrap().update.clone() else {
            return;
        };
        if info.download_url.is_none() || info.sha256.is_none() {
            self.update_failed("This release has no setup file Nordath Control can check. Download it from the release page.");
            return;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        self.state.lock().unwrap().modal = Some(Modal {
            stage: "busy".into(),
            text: "Starting...".into(),
            progress: None,
            cancel: cancel.clone(),
        });
        let core = self.clone();
        std::thread::spawn(move || {
            let result = update_check::download(
                &info,
                core.http.as_ref(),
                &mut |p| {
                    if let Some(m) = core.state.lock().unwrap().modal.as_mut() {
                        m.progress = Some(p);
                        m.text = format!("Downloading {}...", info.tag);
                    }
                },
                &cancel,
            );
            core.downloaded(result);
        });
    }

    fn downloaded(&self, result: Result<PathBuf, String>) {
        match result {
            Ok(path) => {
                if let Some(m) = self.state.lock().unwrap().modal.as_mut() {
                    m.text = "Installing...".into();
                }
                match update_check::install(&path) {
                    Ok(()) => {
                        // the tray icon goes first, or it stays until the mouse passes over it
                        *self.tray.lock().unwrap() = None;
                        self.hardware.restore();
                        std::thread::sleep(Duration::from_millis(200));
                        crate::winapi::quit();
                    }
                    Err(e) => self.update_failed(&format!(
                        "The update could not be installed: {e}. You can download it by hand from the release page."
                    )),
                }
            }
            Err(why) if why == "cancelled" => self.state.lock().unwrap().modal = None,
            Err(why) => self.update_failed(&format!(
                "The update could not be downloaded: {why}. You can download it by hand from the release page."
            )),
        }
    }

    pub fn cancel_update(&self) {
        if let Some(m) = self.state.lock().unwrap().modal.as_ref() {
            m.cancel.store(true, Ordering::Relaxed);
        }
    }

    pub fn dismiss_update(&self) {
        let mut s = self.state.lock().unwrap();
        if s.modal.as_ref().is_some_and(|m| m.stage != "busy") {
            s.modal = None;
        }
    }

    /// Opens the release page of the update on offer in the browser.
    pub fn open_release_page(&self) {
        let url = self.state.lock().unwrap().update.as_ref().map(|u| u.page_url.clone());
        if let Some(url) = url.filter(|u| u.starts_with("https://")) {
            #[cfg(windows)]
            let _ = std::process::Command::new("explorer.exe").arg(url).spawn();
            #[cfg(not(windows))]
            let _ = std::process::Command::new("xdg-open").arg(url).spawn();
        }
    }

    /// What the interface shows of the devices and the update.
    pub fn json(&self) -> Value {
        let s = self.state.lock().unwrap();
        let devices: Vec<Value> = s
            .devices
            .iter()
            .map(|d| {
                let c = d.category();
                json!({
                    "id": d.instance_id,
                    "name": d.name,
                    "manufacturer": d.manufacturer,
                    "blocked": d.blocked,
                    "category": c.label(),
                    "protected": c.protected(),
                    "inputOnly": c == Category::Controller,
                    "working": s.working.contains(&d.instance_id),
                })
            })
            .collect();
        json!({
            "devices": devices,
            "categories": Category::ALL.iter().map(|c| c.label()).collect::<Vec<_>>(),
            "loaded": s.loaded,
            "error": s.error,
            "update": s.update.as_ref().map(|u| json!({"tag": u.tag, "notes": u.notes, "canInstall": u.download_url.is_some() && u.sha256.is_some()})),
            "modal": s.modal.as_ref().map(|m| json!({"stage": m.stage, "text": m.text, "progress": m.progress})),
        })
    }
}

fn modal(stage: &str, text: &str) -> Modal {
    Modal {
        stage: stage.into(),
        text: text.into(),
        progress: None,
        cancel: Arc::new(AtomicBool::new(false)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::Demo;
    use crate::http::fake::FakeHttp;

    fn demo_core() -> Arc<Core> {
        let core = Core::new(
            Arc::new(Demo::new()),
            Arc::new(FakeHttp::default()),
            Arc::new(crate::hardware::Demo::new()),
        );
        core.list();
        core
    }

    fn blocked(core: &Core, name: &str) -> bool {
        core.state
            .lock()
            .unwrap()
            .devices
            .iter()
            .find(|d| d.name.contains(name))
            .unwrap()
            .blocked
    }

    fn id_of(core: &Core, name: &str) -> String {
        core.state
            .lock()
            .unwrap()
            .devices
            .iter()
            .find(|d| d.name.contains(name))
            .unwrap()
            .instance_id
            .clone()
    }

    fn settle(core: &Core) {
        for _ in 0..200 {
            let idle = {
                let s = core.state.lock().unwrap();
                s.working.is_empty() && !s.listing
            };
            if idle {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("the core did not settle");
    }

    #[test]
    fn a_device_is_blocked_and_read_back() {
        let core = demo_core();
        let id = id_of(&core, "Joystick");
        assert!(!blocked(&core, "Joystick"));
        core.request_block(&id, true).unwrap();
        settle(&core);
        assert!(blocked(&core, "Joystick"));
        core.request_block(&id, false).unwrap();
        settle(&core);
        assert!(!blocked(&core, "Joystick"));
    }

    #[test]
    fn a_keyboard_cannot_be_blocked() {
        let core = demo_core();
        let id = id_of(&core, "USB Composite Device");
        assert!(core.request_block(&id, true).is_err());
        settle(&core);
        assert!(!blocked(&core, "USB Composite Device"));
        assert!(core.request_block("no such device", true).is_err());
    }

    #[test]
    fn everything_can_be_unblocked_at_once() {
        let core = demo_core();
        core.request_block(&id_of(&core, "Joystick"), true).unwrap();
        settle(&core);
        core.unblock_all();
        settle(&core);
        assert!(core.state.lock().unwrap().devices.iter().all(|d| !d.blocked));
    }

    #[test]
    fn the_devices_are_described_for_the_interface() {
        let core = demo_core();
        let j = core.json();
        let devices = j["devices"].as_array().unwrap();
        assert!(devices.iter().any(|d| d["category"] == "Controllers" && d["inputOnly"] == true));
        assert!(devices.iter().any(|d| d["protected"] == true));
        assert_eq!(j["categories"][0], "Controllers");
    }

    #[test]
    fn a_newer_release_is_offered_and_the_answer_is_said_only_when_asked_for() {
        let core = demo_core();
        core.update_checked(Check::Current, false);
        assert!(core.state.lock().unwrap().modal.is_none());
        core.update_checked(Check::Unreachable, true);
        assert_eq!(core.json()["modal"]["stage"], "unreachable");
        core.dismiss_update();
        assert!(core.json()["modal"].is_null());
        let info = UpdateInfo {
            tag: "9.0.0".into(),
            page_url: String::new(),
            download_url: None,
            sha256: None,
            size: 0,
            notes: String::new(),
        };
        core.update_checked(Check::Newer(info), false);
        assert_eq!(core.json()["modal"]["stage"], "offer");
        assert_eq!(core.json()["update"]["canInstall"], false);
    }
}
