// Copyright (C) 2026 the Nordath Control contributors (AUTHORS.md). SPDX-License-Identifier: GPL-3.0-only
//! Updates for the PC's own parts: the drivers, and what the BIOS could be brought to. It looks only when asked, says what is installed beside what the maker
//! offers, and installs one thing at a time, on a click.
//!
//! This runs as administrator, so what it accepts is narrow:
//!
//! * only an item of the list it made itself is installed, by its id: no address, file or command ever comes from the page;
//! * a file comes from the maker's own host, over https, into a new folder that only administrators can write to;
//! * an ASUS package must match the checksum ASUS gives, a driver must be signed by Windows' hardware programme, a program by its maker;
//! * Windows makes a restore point first, or the player says to go on without one;
//! * a BIOS is shown and linked, never written. None of this is reachable from the phone page or by an assistant.

mod demo;
mod package;
mod sources;
#[cfg(windows)]
mod windows;

pub use demo::Demo;
pub use sources::{Device, Machine};

use crate::http::Http;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Package {
    pub version: String,
    pub date: String,
    pub size: String,
    pub sha256: Option<String>,
    pub url: String,
}

/// What can be done about an item.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// Only its maker's page.
    Page(String),
    /// A zip with bare drivers: installed by Windows itself.
    Driver(Package),
    /// A zip with the maker's own setup, which is opened for the player.
    Setup(Package),
    /// NVIDIA's setup, opened for the player.
    Nvidia(Package),
    /// Windows Update has it: its id there.
    Windows(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Standing {
    Newer,
    Current,
    /// The two cannot be compared, or one is not known.
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub id: String,
    pub kind: String,
    pub name: String,
    /// Who says so: `ASUS`, `NVIDIA`, `Windows Update`...
    pub source: String,
    pub installed: String,
    pub latest: String,
    pub date: String,
    pub size: String,
    pub standing: Standing,
    pub action: Action,
    pub note: String,
}

impl Item {
    fn to_json(&self) -> Value {
        let (action, page) = match &self.action {
            Action::Page(p) => ("page", Some(p)),
            Action::Driver(_) | Action::Windows(_) => ("install", None),
            Action::Setup(_) | Action::Nvidia(_) => ("setup", None),
        };
        json!({
            "id": self.id, "kind": self.kind, "name": self.name, "source": self.source, "installed": self.installed, "latest": self.latest,
            "date": self.date, "size": self.size, "note": self.note, "action": action, "page": page,
            "standing": match self.standing { Standing::Newer => "newer", Standing::Current => "current", Standing::Unknown => "unknown" },
        })
    }
}

/// How an installation ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Done {
    Installed,
    RestartNeeded,
    /// Windows kept the driver it had: it finds it better for the device.
    Kept,
}

/// What Windows does for this. Every call may take minutes.
pub trait Platform: Send + Sync {
    fn machine(&self) -> Result<Machine, String>;
    /// The time a device that was just given a driver needs to start again.
    fn pause(&self) {
        std::thread::sleep(std::time::Duration::from_secs(2));
    }
    /// The drivers Windows Update has for this PC, as `{"updates": [...]}`.
    fn windows_updates(&self) -> Result<Value, String>;
    fn install_windows_update(&self, id: &str) -> Result<Done, String>;
    /// A new, empty folder that only administrators can write to.
    fn workspace(&self) -> Result<PathBuf, String>;
    /// The subject of the certificate a file is signed with. An error when Windows does not find the signature good.
    fn signer(&self, file: &Path) -> Result<String, String>;
    /// Makes a restore point, or finds one less than a day old. An error says why there is none.
    fn restore_point(&self) -> Result<(), String>;
    fn add_driver(&self, inf: &Path) -> Result<Done, String>;
    /// Opens a maker's setup and waits for its end.
    fn run_setup(&self, exe: &Path) -> Result<Done, String>;
}

/// The PC's own, when there is one here.
pub fn system() -> Option<Arc<dyn Platform>> {
    #[cfg(windows)]
    {
        Some(Arc::new(windows::Windows))
    }
    #[cfg(not(windows))]
    {
        None
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Downloading,
    Checking,
    RestorePoint,
    /// No restore point could be made: the player decides.
    Ask,
    Installing,
    /// The maker's own setup is open.
    Setup,
    Done,
    Failed,
}

impl Stage {
    fn key(self) -> &'static str {
        match self {
            Stage::Downloading => "downloading",
            Stage::Checking => "checking",
            Stage::RestorePoint => "restore",
            Stage::Ask => "ask",
            Stage::Installing => "installing",
            Stage::Setup => "setup",
            Stage::Done => "done",
            Stage::Failed => "failed",
        }
    }

    fn over(self) -> bool {
        matches!(self, Stage::Ask | Stage::Done | Stage::Failed)
    }
}

struct Job {
    item: String,
    stage: Stage,
    progress: f64,
    text: String,
    restart: bool,
    cancel: Arc<AtomicBool>,
}

#[derive(Default)]
struct State {
    checking: bool,
    checked: bool,
    machine: Machine,
    items: Vec<Item>,
    /// What could not be asked, in a sentence each.
    problems: Vec<String>,
    job: Option<Job>,
    /// Folders a setup may still have been using when it was left.
    leftovers: Vec<PathBuf>,
}

pub struct Updates {
    platform: Option<Arc<dyn Platform>>,
    http: Arc<dyn Http>,
    state: Mutex<State>,
}

fn answer(http: &dyn Http, url: &str) -> Result<String, String> {
    let r = http.get(url).map_err(|_| "it could not be reached".to_string())?;
    if !r.is_success() {
        return Err(format!("it answered {}", r.status));
    }
    r.text(16 << 20).map_err(|_| "its answer stopped half way".to_string())
}

impl Updates {
    pub fn new(platform: Option<Arc<dyn Platform>>, http: Arc<dyn Http>) -> Arc<Updates> {
        Arc::new(Updates {
            platform,
            http,
            state: Mutex::default(),
        })
    }

    pub fn json(&self) -> Value {
        let s = self.state.lock().unwrap();
        json!({
            "available": self.platform.is_some(),
            "checking": s.checking,
            "checked": s.checked,
            "maker": s.machine.maker,
            "board": s.machine.board,
            "asus": s.machine.is_asus(),
            "items": s.items.iter().map(Item::to_json).collect::<Vec<_>>(),
            "problems": s.problems,
            "job": s.job.as_ref().map(|j| json!({"item": j.item, "stage": j.stage.key(), "progress": j.progress, "text": j.text, "restart": j.restart})),
        })
    }

    /// Looks for updates, on a thread of its own. An error when it is already busy.
    pub fn check(self: &Arc<Self>) -> Result<(), String> {
        let platform = self.platform.clone().ok_or("Updates can only be looked for on Windows.")?;
        {
            let mut s = self.state.lock().unwrap();
            if s.checking {
                return Ok(());
            }
            if s.job.as_ref().is_some_and(|j| !j.stage.over()) {
                return Err("Something is being installed: wait for its end.".into());
            }
            s.checking = true;
            s.job = None;
        }
        let me = self.clone();
        std::thread::spawn(move || me.look(platform.as_ref()));
        Ok(())
    }

    fn look(&self, platform: &dyn Platform) {
        let mut problems = Vec::new();
        let machine = platform.machine().unwrap_or_else(|e| {
            problems.push(format!("The devices of this PC could not be read: {e}."));
            Machine::default()
        });
        // the makers and Windows are asked at the same time: Windows alone can take a minute
        let (asus, nvidia, windows) = std::thread::scope(|scope| {
            let asus = scope.spawn(|| machine.is_asus().then(|| self.ask_asus(&machine)));
            let nvidia = scope.spawn(|| machine.nvidia().map(|card| self.ask_nvidia(&machine, card)));
            let windows = platform.windows_updates().map(|v| sources::windows_items(&v));
            (asus.join().unwrap_or(None), nvidia.join().unwrap_or(None), windows)
        });
        let mut items = Vec::new();
        match asus {
            Some(Ok(found)) => items.extend(found),
            Some(Err(e)) => {
                problems.push(format!("ASUS could not be asked: {e}."));
                items.extend(sources::maker_item(&machine));
            }
            None => items.extend(sources::maker_item(&machine)),
        }
        match nvidia {
            Some(Ok(i)) => items.push(i),
            Some(Err(e)) => problems.push(format!("NVIDIA could not be asked: {e}.")),
            None => {}
        }
        items.extend(sources::radeon_item(&machine));
        match windows {
            Ok(found) => items.extend(found),
            Err(e) => problems.push(format!("Windows Update could not be asked: {e}.")),
        }
        // what is waiting first; the order within each is the sources'
        items.sort_by_key(|i| match i.standing {
            Standing::Newer => 0,
            Standing::Unknown => 1,
            Standing::Current => 2,
        });
        let mut s = self.state.lock().unwrap();
        s.leftovers.retain(|d| std::fs::remove_dir_all(d).is_err() && d.exists());
        (s.machine, s.items, s.problems) = (machine, items, problems);
        (s.checking, s.checked) = (false, true);
    }

    fn ask_asus(&self, m: &Machine) -> Result<Vec<Item>, String> {
        let ask = |what| answer(self.http.as_ref(), &sources::asus_url(what, m)).and_then(|t| sources::asus_offers(&t));
        let (drivers, bios) = (ask("GetPDDrivers")?, ask("GetPDBIOS").unwrap_or_default());
        if drivers.is_empty() && bios.is_empty() {
            return Err("it has no list for this model".into());
        }
        Ok(sources::asus_items(m, &drivers, &bios))
    }

    fn ask_nvidia(&self, m: &Machine, card: &Device) -> Result<Item, String> {
        let list = answer(self.http.as_ref(), sources::NVIDIA_PRODUCTS)?;
        let product = sources::nvidia_product(&list, &card.name).ok_or("this card is not in its list")?;
        sources::nvidia_item(card, &answer(self.http.as_ref(), &sources::nvidia_url(m, product))?)
    }

    /// Installs an item of the list, on a thread of its own. `without_restore_point` is the player's word for going on when none could be made.
    pub fn install(self: &Arc<Self>, id: &str, without_restore_point: bool) -> Result<(), String> {
        let platform = self.platform.clone().ok_or("Updates can only be installed on Windows.")?;
        let cancel = Arc::new(AtomicBool::new(false));
        let item = {
            let mut s = self.state.lock().unwrap();
            if s.checking || s.job.as_ref().is_some_and(|j| !j.stage.over()) {
                return Err("One thing at a time: wait for what is running.".into());
            }
            // the word is only taken for the item the question was asked about
            let asked = s.job.as_ref().is_some_and(|j| j.stage == Stage::Ask && j.item == id);
            if without_restore_point && !asked {
                return Err("A restore point has not been tried yet.".into());
            }
            let item = s.items.iter().find(|i| i.id == id).cloned().ok_or("That is not in the list.")?;
            if matches!(item.action, Action::Page(_)) {
                return Err("This one is only shown: open its page.".into());
            }
            s.job = Some(Job {
                item: id.into(),
                stage: Stage::RestorePoint,
                progress: 0.0,
                text: String::new(),
                restart: false,
                cancel: cancel.clone(),
            });
            item
        };
        let me = self.clone();
        std::thread::spawn(move || {
            let result = me.run(platform.as_ref(), &item, without_restore_point, &cancel);
            crate::winapi::log(&format!("update {} ({}): {result:?}", item.name, item.latest));
            // what is installed now is read again before the answer is shown, so that the list and the answer agree
            let machine = match result {
                Ok(Some(done)) => reread(platform.as_ref(), &item, done),
                _ => None,
            };
            me.finish(&item, result, machine);
        });
        Ok(())
    }

    fn stage(&self, stage: Stage, progress: f64) {
        if let Some(j) = &mut self.state.lock().unwrap().job {
            (j.stage, j.progress) = (stage, progress);
        }
    }

    /// `Ok(None)` when the player has to be asked first.
    fn run(&self, platform: &dyn Platform, item: &Item, without_restore_point: bool, cancel: &AtomicBool) -> Result<Option<Done>, String> {
        let protect = || -> Result<bool, String> {
            if cancel.load(Ordering::Relaxed) {
                return Err(package::CANCELLED.into());
            }
            if without_restore_point {
                return Ok(true);
            }
            self.stage(Stage::RestorePoint, 0.0);
            match platform.restore_point() {
                Ok(()) => Ok(true),
                Err(why) => {
                    if let Some(j) = &mut self.state.lock().unwrap().job {
                        (j.stage, j.text) = (Stage::Ask, why);
                    }
                    Ok(false)
                }
            }
        };
        let package = match &item.action {
            Action::Page(_) => return Err("this one is only shown".into()),
            Action::Windows(id) => {
                if !protect()? {
                    return Ok(None);
                }
                self.stage(Stage::Installing, 0.0);
                return platform.install_windows_update(id).map(Some);
            }
            Action::Driver(p) | Action::Setup(p) | Action::Nvidia(p) => p,
        };
        // Windows is asked for the restore point before the long download: a "no" is then known at once
        if !protect()? {
            return Ok(None);
        }
        let dir = platform.workspace()?;
        let result = self.run_package(platform, item, package, &dir, cancel);
        // a setup can leave a child behind that still reads its files: what cannot be removed now is tried again at the next look
        if std::fs::remove_dir_all(&dir).is_err() && dir.exists() {
            self.state.lock().unwrap().leftovers.push(dir);
        }
        result.map(Some)
    }

    fn run_package(&self, platform: &dyn Platform, item: &Item, p: &Package, dir: &Path, cancel: &AtomicBool) -> Result<Done, String> {
        self.stage(Stage::Downloading, 0.0);
        let nvidia = matches!(item.action, Action::Nvidia(_));
        let host = if nvidia { sources::NVIDIA_FILES } else { sources::ASUS_FILES };
        if !sources::on_host(&p.url, host) {
            return Err("the file is not where its maker keeps them".into());
        }
        if !nvidia && p.sha256.is_none() {
            return Err("its maker gives no checksum for it".into());
        }
        let file = dir.join(if nvidia { "setup.exe" } else { "package.zip" });
        let mut progress = |v| self.stage(Stage::Downloading, v);
        package::fetch(self.http.as_ref(), &p.url, p.sha256.as_deref(), &file, &mut progress, cancel)?;
        self.stage(Stage::Checking, 0.0);
        let signed_by = |file: &Path, who: &str| -> Result<(), String> {
            let subject = platform.signer(file)?;
            if package::field(&subject, "O").as_deref() == Some(who) {
                Ok(())
            } else {
                Err(format!("it is not signed by {who}"))
            }
        };
        if nvidia {
            signed_by(&file, "NVIDIA Corporation")?;
            self.last_moment(cancel, Stage::Setup)?;
            return platform.run_setup(&file);
        }
        let files = dir.join("files");
        package::unpack(&file, &files)?;
        if matches!(item.action, Action::Setup(_)) {
            let exe = files.join("AsusSetup.exe");
            if !exe.is_file() {
                return Err("the package has no setup".into());
            }
            signed_by(&exe, "ASUSTeK COMPUTER INC.")?;
            self.last_moment(cancel, Stage::Setup)?;
            return platform.run_setup(&exe);
        }
        let devices = platform.machine()?.drivers;
        let choices = package::choose(&files, &devices)?;
        for c in &choices {
            if !package::is_windows_signature(&platform.signer(&c.catalog)?) {
                return Err("the driver is not signed by Windows' hardware programme".into());
            }
        }
        self.last_moment(cancel, Stage::Installing)?;
        let mut done = Done::Kept;
        for c in &choices {
            done = match (platform.add_driver(&c.inf)?, done) {
                (Done::RestartNeeded, _) | (_, Done::RestartNeeded) => Done::RestartNeeded,
                (Done::Installed, _) | (_, Done::Installed) => Done::Installed,
                _ => Done::Kept,
            };
        }
        Ok(done)
    }

    /// The last point where "Cancel" is heard: past it, something is being changed.
    fn last_moment(&self, cancel: &AtomicBool, next: Stage) -> Result<(), String> {
        let mut s = self.state.lock().unwrap();
        if cancel.load(Ordering::Relaxed) {
            return Err(package::CANCELLED.into());
        }
        if let Some(j) = &mut s.job {
            (j.stage, j.progress) = (next, 0.0);
        }
        Ok(())
    }

    fn finish(&self, item: &Item, result: Result<Option<Done>, String>, machine: Option<Machine>) {
        let mut s = self.state.lock().unwrap();
        let setup = matches!(item.action, Action::Setup(_) | Action::Nvidia(_));
        let done = match result {
            Ok(None) => return,
            Ok(Some(d)) => d,
            Err(e) if e == package::CANCELLED => {
                s.job = None;
                return;
            }
            Err(e) => {
                if let Some(j) = &mut s.job {
                    (j.stage, j.text) = (
                        Stage::Failed,
                        format!("{} was not installed: {e}. Nothing else was changed.", item.name),
                    );
                    if setup || matches!(item.action, Action::Windows(_)) {
                        j.text = format!("{} was not installed: {e}.", item.name);
                    }
                }
                return;
            }
        };
        let shown = !matches!(item.action, Action::Driver(_)) || machine.as_ref().is_some_and(|m| has(m, item));
        if let Some(m) = machine {
            refresh(&mut s.items, &m, item, done);
            s.machine = m;
        }
        if let Some(j) = &mut s.job {
            j.stage = Stage::Done;
            j.restart = done == Done::RestartNeeded;
            j.text = match done {
                Done::Installed if setup => format!(
                    "The setup of {} has ended. Look for updates again to see what it changed.",
                    item.name
                ),
                Done::Installed if !shown => format!(
                    "Windows installed the driver of {}, but still names the version before it. Look again in a minute.",
                    item.name
                ),
                Done::Installed => format!("{} is up to date.", item.name),
                Done::RestartNeeded => format!("{} is installed. Restart Windows to finish.", item.name),
                Done::Kept => format!(
                    "Windows kept the driver it had for {}: it finds it better for this device.",
                    item.name
                ),
            };
        }
    }

    /// Stops a download. What is already being installed is not stopped.
    pub fn cancel(&self) {
        if let Some(j) = &self.state.lock().unwrap().job {
            j.cancel.store(true, Ordering::Relaxed);
        }
    }

    /// Takes the end of a job (or its question) off the page.
    pub fn dismiss(&self) {
        let mut s = self.state.lock().unwrap();
        if s.job.as_ref().is_some_and(|j| j.stage.over()) {
            s.job = None;
        }
    }
}

/// Whether the device of an item runs the version it offers, or a later one.
fn has(m: &Machine, item: &Item) -> bool {
    m.drivers
        .iter()
        .any(|d| d.name == item.name && sources::compare(&d.version, &item.latest).is_some_and(|o| o != std::cmp::Ordering::Less))
}

/// The PC after an installation. A device starts again with its new driver, and until then Windows does not list it, or names the version before: it is asked
/// again for a few seconds.
fn reread(platform: &dyn Platform, item: &Item, done: Done) -> Option<Machine> {
    let wait = done == Done::Installed && matches!(item.action, Action::Driver(_));
    let mut last = None;
    for n in 0..if wait { 6 } else { 1 } {
        if n > 0 {
            platform.pause();
        }
        last = platform.machine().ok().or(last);
        if last.as_ref().is_some_and(|m| has(m, item)) {
            break;
        }
    }
    last
}

/// The list after an installation: the versions installed now, without asking the makers again.
fn refresh(items: &mut Vec<Item>, m: &Machine, done: &Item, how: Done) {
    for i in items.iter_mut() {
        let Some(d) = m.drivers.iter().find(|d| d.name == i.name) else {
            continue;
        };
        if !matches!(i.action, Action::Driver(_)) {
            continue;
        }
        i.installed = d.version.clone();
        if sources::compare(&i.installed, &i.latest).is_some_and(|o| o != std::cmp::Ordering::Less) && !d.in_box() {
            i.standing = Standing::Current;
        }
    }
    if matches!(done.action, Action::Windows(_)) && how != Done::Kept {
        items.retain(|i| i.id != done.id);
    }
}

#[cfg(test)]
mod tests {
    use super::package::tests::{folder, sha, zip_of, INF};
    use super::*;
    use crate::http::fake::FakeHttp;
    use std::time::Duration;

    const WHQL: &str = "CN=Microsoft Windows Hardware Compatibility Publisher, O=Microsoft Corporation, C=US";

    /// A PC that notes what is done to it.
    struct Pc {
        machine: Mutex<Machine>,
        did: Mutex<Vec<String>>,
        signer: Result<String, String>,
        restore: Result<(), String>,
        dir: PathBuf,
        /// How many times Windows still names the old version after an installation.
        slow: Mutex<usize>,
    }

    impl Platform for Pc {
        fn machine(&self) -> Result<Machine, String> {
            let mut m = self.machine.lock().unwrap().clone();
            let mut slow = self.slow.lock().unwrap();
            if *slow > 0 && self.did.lock().unwrap().iter().any(|d| d.starts_with("driver")) {
                *slow -= 1;
                m.drivers
                    .iter_mut()
                    .filter(|d| d.name.contains("I226"))
                    .for_each(|d| d.version = "2.1.5.7".into());
            }
            Ok(m)
        }
        fn pause(&self) {}
        fn windows_updates(&self) -> Result<Value, String> {
            Ok(json!({"updates": [{"id": "ab-12", "title": "Maker - Thing - 2.0.0.1", "model": "Thing"}]}))
        }
        fn install_windows_update(&self, id: &str) -> Result<Done, String> {
            self.did.lock().unwrap().push(format!("windows {id}"));
            Ok(Done::RestartNeeded)
        }
        fn workspace(&self) -> Result<PathBuf, String> {
            std::fs::create_dir_all(&self.dir).map_err(|e| e.to_string())?;
            Ok(self.dir.clone())
        }
        fn signer(&self, _: &Path) -> Result<String, String> {
            self.signer.clone()
        }
        fn restore_point(&self) -> Result<(), String> {
            self.did.lock().unwrap().push("restore point".into());
            self.restore.clone()
        }
        fn add_driver(&self, inf: &Path) -> Result<Done, String> {
            self.did
                .lock()
                .unwrap()
                .push(format!("driver {}", inf.file_name().unwrap().to_string_lossy()));
            self.machine
                .lock()
                .unwrap()
                .drivers
                .iter_mut()
                .filter(|d| d.name.contains("I226"))
                .for_each(|d| d.version = "2.1.5.10".into());
            Ok(Done::Installed)
        }
        fn run_setup(&self, exe: &Path) -> Result<Done, String> {
            self.did
                .lock()
                .unwrap()
                .push(format!("setup {}", exe.file_name().unwrap().to_string_lossy()));
            Ok(Done::Installed)
        }
    }

    fn machine() -> Machine {
        Machine::from_json(&serde_json::from_str(include_str!("fixtures/inventory.json")).unwrap())
    }

    /// The PC, and ASUS serving its real list with our own small package in place of Intel's and the chipset's.
    fn setting(name: &str, signer: Result<String, String>, restore: Result<(), String>, broken: bool) -> (Arc<Updates>, Arc<Pc>) {
        let zip = zip_of(&[("e2fn.inf", INF.as_bytes()), ("e2fn.cat", b"s"), ("AsusSetup.exe", b"MZ")]);
        let mut v: Value = serde_json::from_str(include_str!("fixtures/asus-drivers.json")).unwrap();
        for g in v["Result"]["Obj"].as_array_mut().unwrap() {
            for f in g["Files"].as_array_mut().unwrap() {
                f["sha256"] = json!(sha(&zip));
                f["DownloadUrl"]["Global"] = json!("https://dlcdnets.asus.com/p.zip?model=x");
            }
        }
        let http = FakeHttp::serving("https://dlcdnets.asus.com/p.zip", if broken { b"other" } else { &zip });
        let m = machine();
        http.put(&sources::asus_url("GetPDDrivers", &m), 200, v.to_string().as_bytes());
        http.put(&sources::asus_url("GetPDBIOS", &m), 200, include_bytes!("fixtures/asus-bios.json"));
        let dir = folder(name);
        std::fs::remove_dir_all(&dir).unwrap();
        let pc = Arc::new(Pc {
            machine: Mutex::new(m),
            did: Mutex::default(),
            signer,
            restore,
            dir,
            slow: Mutex::default(),
        });
        (Updates::new(Some(pc.clone()), Arc::new(http)), pc)
    }

    fn until(u: &Updates, ready: impl Fn(&Value) -> bool) -> Value {
        for _ in 0..500 {
            let v = u.json();
            if ready(&v) {
                return v;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("it never came: {}", u.json());
    }

    fn checked(u: &Arc<Updates>) -> Value {
        u.check().unwrap();
        until(u, |v| v["checked"] == true && v["checking"] == false)
    }

    fn id(v: &Value, name: &str) -> String {
        let items = v["items"].as_array().unwrap();
        items.iter().find(|i| i["name"].as_str().unwrap().contains(name)).unwrap()["id"]
            .as_str()
            .unwrap()
            .to_string()
    }

    fn stage(want: &'static str) -> impl Fn(&Value) -> bool {
        move |v| v["job"]["stage"] == want
    }

    #[test]
    fn a_driver_is_installed_after_a_restore_point_and_the_list_says_so() {
        let (u, pc) = setting("ok", Ok(WHQL.into()), Ok(()), false);
        let v = checked(&u);
        // what is waiting comes first, and one that cannot be asked is said
        assert_eq!(v["items"][0]["standing"], "newer");
        assert!(v["problems"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p.as_str().unwrap().contains("NVIDIA")));
        u.install(&id(&v, "I226"), false).unwrap();
        let v = until(&u, stage("done"));
        assert_eq!(*pc.did.lock().unwrap(), ["restore point", "driver e2fn.inf"]);
        let i = v["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["name"].as_str().unwrap().contains("I226"))
            .unwrap();
        assert_eq!((&i["installed"], &i["standing"]), (&json!("2.1.5.10"), &json!("current")));
        assert!(!pc.dir.exists(), "nothing is left behind");
        u.dismiss();
        assert!(u.json()["job"].is_null());
    }

    #[test]
    fn a_device_that_starts_again_slowly_is_asked_again() {
        for (slow, installed, standing, said) in [
            (3, "2.1.5.10", "current", "is up to date"),
            (99, "2.1.5.7", "newer", "Look again in a minute"),
        ] {
            let (u, pc) = setting(&format!("slow{slow}"), Ok(WHQL.into()), Ok(()), false);
            *pc.slow.lock().unwrap() = slow;
            let v = checked(&u);
            u.install(&id(&v, "I226"), false).unwrap();
            let v = until(&u, stage("done"));
            let items = v["items"].as_array().unwrap();
            let i = items.iter().find(|i| i["name"].as_str().unwrap().contains("I226")).unwrap();
            assert_eq!((&i["installed"], &i["standing"]), (&json!(installed), &json!(standing)));
            assert!(v["job"]["text"].as_str().unwrap().contains(said), "{}", v["job"]["text"]);
        }
    }

    #[test]
    fn without_a_restore_point_the_player_is_asked_first() {
        let (u, pc) = setting("ask", Ok(WHQL.into()), Err("System Protection is off".into()), false);
        let v = checked(&u);
        let intel = id(&v, "I226");
        assert!(u.install(&intel, true).is_err(), "the word cannot come before the question");
        u.install(&intel, false).unwrap();
        until(&u, stage("ask"));
        assert_eq!(*pc.did.lock().unwrap(), ["restore point"]);
        assert!(u.install(&id(&v, "AMD chipset"), true).is_err(), "nor be used for something else");
        u.install(&intel, true).unwrap();
        until(&u, stage("done"));
        assert_eq!(*pc.did.lock().unwrap(), ["restore point", "driver e2fn.inf"]);
    }

    #[test]
    fn a_package_that_is_not_the_makers_changes_nothing() {
        for (name, signer, broken, why) in [
            ("sum", Ok(WHQL.to_string()), true, "checksum"),
            ("unsigned", Err("it is not signed".to_string()), false, "not signed"),
            ("stranger", Ok("CN=Evil, O=Evil".to_string()), false, "not signed by Windows"),
        ] {
            let (u, pc) = setting(name, signer, Ok(()), broken);
            let v = checked(&u);
            u.install(&id(&v, "I226"), false).unwrap();
            let v = until(&u, stage("failed"));
            assert!(v["job"]["text"].as_str().unwrap().contains(why), "{v}");
            assert_eq!(*pc.did.lock().unwrap(), ["restore point"], "{name}");
            assert!(!pc.dir.exists());
        }
    }

    #[test]
    fn a_setup_is_opened_only_with_its_makers_signature() {
        let (u, pc) = setting(
            "setup",
            Ok("CN=ASUSTeK COMPUTER INC., O=ASUSTeK COMPUTER INC., C=TW".into()),
            Ok(()),
            false,
        );
        let v = checked(&u);
        u.install(&id(&v, "AMD chipset"), false).unwrap();
        until(&u, stage("done"));
        assert_eq!(*pc.did.lock().unwrap(), ["restore point", "setup AsusSetup.exe"]);
        // Windows' signature is not ASUS's
        let (u, pc) = setting("setup2", Ok(WHQL.into()), Ok(()), false);
        let v = checked(&u);
        u.install(&id(&v, "AMD chipset"), false).unwrap();
        until(&u, stage("failed"));
        assert_eq!(*pc.did.lock().unwrap(), ["restore point"]);
    }

    #[test]
    fn windows_update_installs_its_own() {
        let (u, pc) = setting("wu", Ok(WHQL.into()), Ok(()), false);
        checked(&u);
        u.install("wu-ab-12", false).unwrap();
        let v = until(&u, stage("done"));
        assert_eq!(v["job"]["restart"], true);
        assert_eq!(*pc.did.lock().unwrap(), ["restore point", "windows ab-12"]);
        assert!(!v["items"].as_array().unwrap().iter().any(|i| i["id"] == "wu-ab-12"));
    }

    #[test]
    fn only_what_is_in_the_list_and_not_a_bios_is_installed() {
        let (u, pc) = setting("list", Ok(WHQL.into()), Ok(()), false);
        assert!(u.install("asus-0", false).is_err());
        checked(&u);
        assert!(u.install("https://dlcdnets.asus.com/p.zip", false).is_err());
        assert!(u.install("asus-bios", false).is_err());
        assert!(pc.did.lock().unwrap().is_empty());
    }

    #[test]
    fn a_pc_whose_maker_cannot_be_asked_still_has_windows_update_and_a_link() {
        let (u, pc) = setting("other", Ok(WHQL.into()), Ok(()), false);
        pc.machine.lock().unwrap().maker = "Micro-Star International Co., Ltd.".into();
        let v = checked(&u);
        let sources: Vec<&str> = v["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| i["source"].as_str().unwrap())
            .collect();
        assert_eq!(sources, ["Windows Update", "MSI"]);
    }

    #[test]
    fn nothing_is_asked_before_the_player_asks() {
        let http = Arc::new(FakeHttp::default());
        let u = Updates::new(None, http.clone());
        assert!(u.check().is_err() && u.install("x", false).is_err());
        assert_eq!(u.json()["available"], false);
        assert!(http.asked.lock().unwrap().is_empty());
    }

    #[test]
    fn the_demo_goes_from_end_to_end_without_the_network() {
        let demo = Arc::new(Demo::default());
        let u = Updates::new(Some(demo.clone()), demo);
        let v = checked(&u);
        assert!(v["problems"].as_array().unwrap().is_empty(), "{v}");
        u.install(&id(&v, "Ethernet"), false).unwrap();
        let v = until(&u, |v| v["job"]["stage"] == "done" || v["job"]["stage"] == "failed");
        assert_eq!(v["job"]["stage"], "done", "{v}");
    }
}
