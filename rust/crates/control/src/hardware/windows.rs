// Copyright (C) 2026 the Nordath Control contributors (AUTHORS.md). SPDX-License-Identifier: GPL-3.0-only
//! The real machine, as far as it can be reached without a driver of Nordath Control's own: the processor and memory load from Windows, and the NVIDIA
//! card's temperature, load, power and fans through its management library (a Radeon is read through AMD's). The processor's temperature and the
//! motherboard's fans go through the PawnIO driver (`pawnio.rs`).

use super::adl::{Adl, Reading as Radeon};
use super::aura::{self, Aura, Pipe};
use super::driver::{self, Driver};
use super::extra::Extra;
use super::nvapi;
use super::nvml::Nvml;
use super::pawnio::{self, Board, Cpu, Dram};
use super::sdk::AuraSdk;
use super::superio::Role;
use super::{Effect, Fan, Hardware, Kind, Light, LightZone, Machine, Sensor, Zone};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use windows_sys::Win32::Foundation::FILETIME;
use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows_sys::Win32::System::Threading::GetSystemTimes;

/// The Aura controller's HID handle as a [`Pipe`].
struct HidPipe(hidapi::HidDevice);

impl Pipe for HidPipe {
    fn write(&mut self, packet: &[u8; 65]) -> Result<(), String> {
        self.0
            .write(packet)
            .map(|_| ())
            .map_err(|e| format!("Writing to the Aura controller failed: {e}"))
    }

    fn read(&mut self, timeout_ms: i32) -> Option<[u8; 65]> {
        let mut buf = [0u8; 65];
        match self.0.read_timeout(&mut buf, timeout_ms) {
            Ok(n) if n > 0 => Some(buf),
            _ => None,
        }
    }
}

/// Looks through the HID devices: opens the motherboard's Aura controller, and lists the lit devices that Nordath Control has no driver for.
fn find_lights(skip_aura: bool) -> (Option<Aura>, Vec<String>) {
    let mut notes = Vec::new();
    let api = match hidapi::HidApi::new() {
        Ok(api) => api,
        Err(e) => return (None, vec![format!("The USB devices could not be listed: {e}")]),
    };
    let mut aura = None;
    let mut seen: Vec<(u16, u16)> = Vec::new();
    for info in api.device_list() {
        let (vid, pid) = (info.vendor_id(), info.product_id());
        if (vid, pid) == (aura::VID, aura::PID) {
            if skip_aura || info.usage_page() != aura::USAGE_PAGE || info.usage() != aura::USAGE || aura.is_some() {
                continue;
            }
            match api
                .open_path(info.path())
                .map_err(|e| e.to_string())
                .and_then(|d| Aura::open(Box::new(HidPipe(d))))
            {
                Ok(a) => aura = Some(a),
                Err(e) => notes.push(format!("ASUS Aura LED controller found, but it could not be used: {e}")),
            }
        } else if matches!(vid, 0x1B1C | 0x1038 | 0x0B05) && !seen.contains(&(vid, pid)) {
            // a lit device by a maker Nordath Control knows of: said once, with the name it gives itself
            seen.push((vid, pid));
            if let Some(name) = info.product_string().filter(|n| !n.trim().is_empty()) {
                notes.push(format!("{name} ({vid:04X}:{pid:04X}): no driver for its lighting yet"));
            }
        }
    }
    (aura, notes)
}

/// True for the SDK's zones of the motherboard and its addressable headers.
fn is_board_zone(id: &str) -> bool {
    let name = id.strip_prefix("sdk:").unwrap_or(id);
    name.starts_with("Mainboard") || name.starts_with("AddressableStrip")
}

/// How full each fixed disk is, in percent: `(drive letter, percent)`.
fn disks() -> Vec<(char, f32)> {
    use windows_sys::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives};
    const FIXED: u32 = 3;
    let mut out = Vec::new();
    let mask = unsafe { GetLogicalDrives() };
    for i in 0..26u32 {
        if mask & (1 << i) == 0 {
            continue;
        }
        let letter = (b'A' + i as u8) as char;
        let root: Vec<u16> = format!("{letter}:\\").encode_utf16().chain(std::iter::once(0)).collect();
        unsafe {
            if GetDriveTypeW(root.as_ptr()) != FIXED {
                continue;
            }
            let (mut free, mut total, mut total_free) = (0u64, 0u64, 0u64);
            if GetDiskFreeSpaceExW(root.as_ptr(), &mut free, &mut total, &mut total_free) != 0 && total > 0 {
                out.push((letter, 100.0 * (1.0 - free as f32 / total as f32)));
            }
        }
    }
    out
}

/// Where the search for the motherboard's chip is.
enum BoardState {
    /// Not looked for yet, or the driver was not there the last time.
    Unknown,
    Ready(Vec<Board>),
    /// Looked for and not usable; the reason is in the notes.
    Unusable(String),
}

/// Where the search for the processor's registers is (AMD Ryzen only).
enum CpuState {
    Unknown,
    Ready(Cpu),
    /// Not a processor Nordath Control can read (an Intel one, for now): left alone, with nothing said.
    Unusable,
}

/// The memory lit through its own chips (see `ene.rs`).
#[derive(Default)]
struct Ram {
    dram: Option<Arc<Dram>>,
    /// What the player last chose for each stick.
    lights: Vec<Light>,
}

/// How the readings and fans of the board's first and second chip are called.
fn board_id(chip: usize) -> String {
    if chip == 0 {
        "board".into()
    } else {
        format!("board{}", chip + 1)
    }
}

pub struct System {
    nvml: Option<Nvml>,
    adl: Option<Adl>,
    /// The player allows chips that were never tried on a real board to be driven.
    allowed: AtomicBool,
    /// ASUS's lighting SDK (motherboard, memory, ARGB headers), the first choice; the raw controller below is the way without it.
    sdk: Option<AuraSdk>,
    aura: Arc<Mutex<Option<Aura>>>,
    /// Stops the thread that draws "Starry night" on a light (the chips have no such effect with colours of our choosing), by the light's id.
    twinkle: Mutex<std::collections::HashMap<String, Arc<AtomicBool>>>,
    /// The memory's lighting chips, found through the driver when Armoury Crate's SDK is not there to do it.
    ram: Arc<Mutex<Ram>>,
    /// A Gigabyte card's lighting chip, through NVIDIA's NVAPI, and what the player last chose for it.
    gpu_rgb: Arc<Mutex<Option<nvapi::Card>>>,
    gpu_light: Mutex<Light>,
    /// Each core, the network, the disks, the drives' temperatures, the battery.
    extra: Mutex<Extra>,
    /// What the player last chose for the board's lighting (the controller cannot be asked).
    aura_light: Mutex<Light>,
    notes: Vec<String>,
    /// The motherboard's chip, through the PawnIO driver, once there is one.
    board: Mutex<BoardState>,
    /// The processor's own temperature and power, through the same driver.
    processor: Mutex<CpuState>,
    /// How the driver's installation goes (shared with the thread that does it).
    install: Arc<Mutex<Option<Driver>>>,
    /// The processor times of the last read: the load is the difference between two reads.
    cpu: Mutex<Option<(u64, u64)>>,
}

impl System {
    pub fn new() -> Self {
        let (sdk, sdk_note) = match AuraSdk::start() {
            Ok(sdk) => (Some(sdk), None),
            Err(e) => (None, Some(format!("ASUS lighting SDK: {e}"))),
        };
        // the board's own controller is driven directly (ASUS's SDK accepts colours for it that never show); the SDK is kept for the memory
        let (aura, mut notes) = find_lights(false);
        // an SDK that is simply not installed is not worth a line; one that is there and failed is
        notes.extend(sdk_note.filter(|n| !n.contains("is not there")));
        let gpu_rgb: Arc<Mutex<Option<nvapi::Card>>> = Arc::default();
        {
            let gpu_rgb = gpu_rgb.clone();
            std::thread::spawn(move || {
                match nvapi::Card::open() {
                    Ok(Some(card)) => {
                        crate::winapi::log(&format!("graphics card lighting: found ({})", card.name));
                        *gpu_rgb.lock().unwrap() = Some(card);
                    }
                    Ok(None) => crate::winapi::log("graphics card lighting: no Gigabyte lighting chip answered"),
                    Err(e) => crate::winapi::log(&format!("graphics card lighting: {e}")),
                };
            });
        }
        let ram: Arc<Mutex<Ram>> = Arc::default();
        {
            let (ram, sdk_zones) = (ram.clone(), sdk.as_ref().map(|s| s.zones_handle()));
            std::thread::spawn(move || {
                // Armoury Crate's SDK, when it is there, looks after the memory; give it time to say so, and keep out of its way
                std::thread::sleep(Duration::from_secs(6));
                if sdk_zones.is_some_and(|z| z.lock().unwrap().iter().any(|l| l.device == "Memory")) || !pawnio::installed() {
                    return;
                }
                match Dram::open() {
                    Ok(Some(dram)) => {
                        crate::winapi::log(&format!(
                            "memory lighting: {} sticks found ({})",
                            dram.sticks.len(),
                            dram.sticks
                                .iter()
                                .map(|s| format!("{} at {:#x}, {} LEDs", s.name, s.addr, s.leds))
                                .collect::<Vec<_>>()
                                .join("; ")
                        ));
                        let mut r = ram.lock().unwrap();
                        r.lights = vec![Light::default(); dram.sticks.len()];
                        r.dram = Some(Arc::new(dram));
                    }
                    Ok(None) => crate::winapi::log("memory lighting: no lit memory found on the chipset's SMBus"),
                    Err(e) => crate::winapi::log(&format!("memory lighting: {e}")),
                }
            });
        }
        System {
            nvml: Nvml::load(),
            adl: Adl::load(),
            allowed: AtomicBool::new(false),
            ram,
            gpu_rgb,
            gpu_light: Mutex::new(Light::default()),
            extra: Mutex::new(Extra::new()),
            sdk,
            aura: Arc::new(Mutex::new(aura)),
            twinkle: Mutex::new(Default::default()),
            aura_light: Mutex::new(Light::default()),
            notes,
            board: Mutex::new(BoardState::Unknown),
            processor: Mutex::new(CpuState::Unknown),
            install: Arc::new(Mutex::new(None)),
            cpu: Mutex::new(None),
        }
    }

    /// Opens the motherboard's chip when the driver is there and it was not tried yet.
    fn probe_board(&self) {
        let mut board = self.board.lock().unwrap();
        if !matches!(*board, BoardState::Unknown) || !pawnio::installed() {
            return;
        }
        const BIOS: &str = r"HARDWARE\DESCRIPTION\System\BIOS";
        let name = ["BaseBoardManufacturer", "BaseBoardProduct"]
            .iter()
            .filter_map(|v| super::extra::registry_text(BIOS, v))
            .collect::<Vec<_>>()
            .join(" ");
        let found = Board::find(&name);
        match &found {
            Ok(b) => crate::winapi::log(&format!(
                "motherboard chips ({name}): found {:?}, unknown {:04X?}, errors {:?}",
                b.chips.iter().map(Board::name).collect::<Vec<_>>(),
                b.unknown,
                b.errors
            )),
            Err(e) => crate::winapi::log(&format!("motherboard chips ({name}): {e}")),
        }
        *board = match found {
            Ok(b) if !b.chips.is_empty() => BoardState::Ready(b.chips),
            Ok(b) => BoardState::Unusable(match (b.unknown.first(), b.errors.first()) {
                (_, Some(e)) => format!("The motherboard's chip could not be read: {e}."),
                (Some(id), None) => format!(
                    "The chip of this motherboard ({name}, chip {id:04X}) is not one Nordath Control knows yet, so its fans are not read. Tell us these two names and it can be added."
                ),
                (None, None) => format!("No fan chip answered on this motherboard ({name}). Laptops and ready-made PCs often keep their fans to themselves."),
            }),
            Err(e) => BoardState::Unusable(format!("The motherboard's chip could not be opened: {e}.")),
        };
    }

    /// Opens the processor's registers when the driver is there and it was not tried yet.
    fn probe_processor(&self) {
        let mut p = self.processor.lock().unwrap();
        if !matches!(*p, CpuState::Unknown) || !pawnio::installed() {
            return;
        }
        *p = match Cpu::open() {
            Ok(c) => CpuState::Ready(c),
            Err(_) => CpuState::Unusable,
        };
    }

    /// The Radeons are numbered after the NVIDIA cards.
    fn radeon_index(&self, n: usize) -> usize {
        self.nvml.as_ref().map_or(0, |v| v.gpus.len()) + n
    }

    fn cpu_load(&self) -> Option<f32> {
        let ticks = |f: FILETIME| ((f.dwHighDateTime as u64) << 32) | f.dwLowDateTime as u64;
        let zero = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        let (mut idle, mut kernel, mut user) = (zero, zero, zero);
        if unsafe { GetSystemTimes(&mut idle, &mut kernel, &mut user) } == 0 {
            return None;
        }
        // the kernel time includes the idle time
        let (idle, total) = (ticks(idle), ticks(kernel) + ticks(user));
        let mut last = self.cpu.lock().unwrap();
        let load = last.and_then(|(i, t)| {
            let dt = total.saturating_sub(t);
            (dt > 0).then(|| 100.0 * (1.0 - idle.saturating_sub(i) as f32 / dt as f32))
        });
        *last = Some((idle, total));
        Some(load.unwrap_or(0.0).clamp(0.0, 100.0))
    }

    fn memory(&self) -> Option<(f32, f32)> {
        unsafe {
            let mut m: MEMORYSTATUSEX = std::mem::zeroed();
            m.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
            if GlobalMemoryStatusEx(&mut m) == 0 {
                return None;
            }
            let gb = 1024.0 * 1024.0 * 1024.0;
            Some((m.dwMemoryLoad as f32, (m.ullTotalPhys - m.ullAvailPhys) as f32 / gb))
        }
    }
}

impl Default for System {
    fn default() -> Self {
        Self::new()
    }
}

impl Hardware for System {
    fn sensors(&self) -> Vec<Sensor> {
        let mut out = Vec::new();
        let mut add = |id: String, name: &str, group: &str, kind, value: f32| {
            out.push(Sensor {
                id,
                name: name.into(),
                group: group.into(),
                kind,
                value,
            })
        };
        if let Some(load) = self.cpu_load() {
            add("cpu-load".into(), "Load", "Processor", Kind::Load, load);
        }
        if let Some((load, used)) = self.memory() {
            add("ram-load".into(), "Load", "Memory", Kind::Load, load);
            add("ram-used".into(), "Used", "Memory", Kind::Gigabytes, used);
        }
        for (letter, used) in disks() {
            add(format!("disk-{letter}"), &format!("{letter}:"), "Disk", Kind::Load, used);
        }
        for (id, name, group, kind, v) in self.extra.lock().unwrap().readings() {
            add(id, &name, &group, kind, v);
        }
        self.probe_processor();
        if let CpuState::Ready(c) = &mut *self.processor.lock().unwrap() {
            for (id, name, kind, v) in c.readings() {
                add(id, &name, "Processor", kind, v);
            }
        }
        self.probe_board();
        if let BoardState::Ready(chips) = &*self.board.lock().unwrap() {
            for (i, b) in chips.iter().enumerate() {
                let board = board_id(i);
                for (id, name, t) in b.temperatures().unwrap_or_default() {
                    add(format!("{board}-{id}-temp"), name, "Motherboard", Kind::Temp, t);
                }
                for (id, name, v) in b.voltages().unwrap_or_default() {
                    add(format!("{board}-{id}-volts"), name, "Voltage", Kind::Volts, v);
                }
            }
        }
        for (n, card) in self.adl.iter().flat_map(|a| &a.cards).enumerate() {
            let Some(log) = self.adl.as_ref().and_then(|a| a.card(card)) else {
                continue;
            };
            let i = self.radeon_index(n);
            for (id, name, kind, r) in [
                ("temp", "Temperature", Kind::Temp, Radeon::Temperature),
                ("clock", "Clock", Kind::Mhz, Radeon::Clock),
                ("memory-clock", "Memory clock", Kind::Mhz, Radeon::MemoryClock),
                ("memory-temp", "Memory temperature", Kind::Temp, Radeon::MemoryTemperature),
                ("load", "Load", Kind::Load, Radeon::Load),
                ("power", "Power", Kind::Watts, Radeon::Power),
            ] {
                if let Some(v) = log.get(r) {
                    add(format!("gpu{i}-{id}"), name, &card.label(), kind, v);
                }
            }
        }
        if let Some(nvml) = &self.nvml {
            for gpu in &nvml.gpus {
                let i = gpu.index;
                if let Some(t) = nvml.temperature(i) {
                    add(format!("gpu{i}-temp"), "Temperature", &gpu.label(), Kind::Temp, t);
                }
                if let Some(mhz) = nvml.clock(i, 0) {
                    add(format!("gpu{i}-clock"), "Clock", &gpu.label(), Kind::Mhz, mhz);
                }
                if let Some(mhz) = nvml.clock(i, 2) {
                    add(format!("gpu{i}-memory-clock"), "Memory clock", &gpu.label(), Kind::Mhz, mhz);
                }
                if let Some(t) = nvml.memory_temperature(i) {
                    add(format!("gpu{i}-memory-temp"), "Memory temperature", &gpu.label(), Kind::Temp, t);
                }
                if let Some((load, _)) = nvml.utilization(i) {
                    add(format!("gpu{i}-load"), "Load", &gpu.label(), Kind::Load, load);
                }
                if let Some(w) = nvml.watts(i) {
                    add(format!("gpu{i}-power"), "Power", &gpu.label(), Kind::Watts, w);
                }
                if let Some((used, total)) = nvml.memory(i) {
                    add(format!("gpu{i}-vram-used"), "Memory used", &gpu.label(), Kind::Gigabytes, used);
                    add(
                        format!("gpu{i}-vram-load"),
                        "Memory load",
                        &gpu.label(),
                        Kind::Load,
                        100.0 * used / total.max(0.001),
                    );
                }
            }
        }
        // what the machine draws, as far as it can be told: the parts that report their power, added up
        let watts: Vec<f32> = out.iter().filter(|s| s.kind == Kind::Watts).map(|s| s.value).collect();
        if watts.len() >= 2 {
            out.push(Sensor {
                id: "total-power".into(),
                name: "CPU + GPU".into(),
                group: "System".into(),
                kind: Kind::Watts,
                value: watts.iter().sum(),
            });
        }
        out
    }

    fn reports(&self) -> crate::reports::Reports {
        use std::os::windows::process::CommandExt;
        // one PowerShell run for the drives' reliability counters, the startup entries and the time since boot
        const SCRIPT: &str = "$ErrorActionPreference='SilentlyContinue';\
            $d=@(Get-PhysicalDisk|ForEach-Object{$r=$_|Get-StorageReliabilityCounter;[pscustomobject]@{name=$_.FriendlyName;media=[string]$_.MediaType;health=[string]$_.HealthStatus;wear=$r.Wear;hours=$r.PowerOnHours;readErrors=$r.ReadErrorsUncorrected;writeErrors=$r.WriteErrorsUncorrected}});\
            $s=@(Get-CimInstance Win32_StartupCommand|ForEach-Object{[pscustomobject]@{name=$_.Name;command=$_.Command}});\
            $u=[int]((Get-Date)-(Get-CimInstance Win32_OperatingSystem).LastBootUpTime).TotalSeconds;\
            ConvertTo-Json -Compress -Depth 3 -InputObject ([pscustomobject]@{drives=$d;startup=$s;uptime=$u})";
        std::process::Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", SCRIPT])
            .creation_flags(0x0800_0000)
            .output()
            .ok()
            .and_then(|o| serde_json::from_slice::<serde_json::Value>(o.stdout.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&o.stdout)).ok())
            .map(|v| crate::reports::Reports::from_json(&v))
            .unwrap_or_default()
    }

    fn facts(&self) -> Vec<super::Fact> {
        let mut out = self.extra.lock().unwrap().facts();
        if let Some(nvml) = &self.nvml {
            out.extend(nvml.facts());
        }
        out
    }

    fn monitors(&self) -> Vec<super::Monitor> {
        super::extra::monitors()
    }

    fn set_monitor(&self, id: &str, percent: u8) -> Result<(), String> {
        super::extra::set_monitor(id, percent)
    }

    fn fans(&self) -> Vec<Fan> {
        let mut out = Vec::new();
        let allowed = self.allowed.load(Ordering::SeqCst);
        if let BoardState::Ready(chips) = &*self.board.lock().unwrap() {
            for (i, b) in chips.iter().enumerate() {
                let drivable = b.can_drive() && (b.tested() || allowed);
                out.extend(b.fans().unwrap_or_default().into_iter().map(|r| Fan {
                    id: format!("{}-fan{}", board_id(i), r.channel + 1),
                    zone: if r.role == Role::Pump { Zone::Cooler } else { Zone::Case },
                    pump: r.role == Role::Pump,
                    rpm: r.rpm,
                    percent: r.percent,
                    controllable: drivable && r.drivable,
                    floor: r.role.floor(),
                    name: if i == 0 { r.name } else { format!("{} (second chip)", r.name) },
                }));
            }
        }
        for (n, card) in self.adl.iter().flat_map(|a| &a.cards).enumerate() {
            let log = self.adl.as_ref().and_then(|a| a.card(card));
            let read = |r| log.as_ref().and_then(|l| l.get(r));
            out.push(Fan {
                id: format!("gpu{}-fan", self.radeon_index(n)),
                name: format!("GPU fans ({})", card.name),
                zone: Zone::Gpu,
                pump: false,
                rpm: read(Radeon::FanRpm).map(|v| v as u32),
                percent: read(Radeon::FanPercent).map(|v| v.min(100.0) as u8),
                controllable: false,
                floor: 30,
            });
        }
        let Some(nvml) = &self.nvml else { return out };
        out.extend(nvml.gpus.iter().map(|gpu| Fan {
            id: format!("gpu{}-fan", gpu.index),
            name: format!("GPU fans ({})", gpu.name),
            zone: Zone::Gpu,
            pump: false,
            rpm: None,
            percent: nvml.fan_percent(gpu.index),
            controllable: nvml.can_drive_fans(),
            floor: 30,
        }));
        out
    }

    fn set_fan(&self, id: &str, percent: Option<u8>) -> Result<(), String> {
        if id.starts_with("board") {
            let BoardState::Ready(chips) = &*self.board.lock().unwrap() else {
                return Err("The motherboard's chip is not available.".into());
            };
            let (b, channel) = chips
                .iter()
                .enumerate()
                .find_map(|(i, b)| {
                    let n = id.strip_prefix(&board_id(i))?.strip_prefix("-fan")?.parse::<usize>().ok()?;
                    Some((b, n.checked_sub(1)?))
                })
                .ok_or_else(|| format!("No fan called {id}."))?;
            if percent.is_some() && !b.tested() && !self.allowed.load(Ordering::SeqCst) {
                return Err(format!("Driving the fans of the {} was not allowed.", b.name()));
            }
            return b.set_fan(channel, percent);
        }
        let nvml = self.nvml.as_ref().ok_or("No graphics card to drive.")?;
        let index = id
            .strip_prefix("gpu")
            .and_then(|s| s.strip_suffix("-fan"))
            .and_then(|s| s.parse::<u32>().ok())
            .ok_or_else(|| format!("No fan called {id}."))?;
        match percent {
            Some(p) => nvml.set_fans(index, p),
            None => nvml.reset_fans(index),
        }
    }

    fn lights(&self) -> Vec<LightZone> {
        let has_aura = self.aura.lock().unwrap().is_some();
        let mut zones: Vec<LightZone> = Vec::new();
        if has_aura {
            zones.push(LightZone {
                id: "aura".into(),
                name: "Motherboard and ARGB headers".into(),
                device: "Motherboard".into(),
                light: *self.aura_light.lock().unwrap(),
            });
        }
        if let Some(sdk) = &self.sdk {
            // the board and its headers are the controller's above; what is left of the SDK's list is the memory and the like
            zones.extend(sdk.zones().into_iter().filter(|z| !has_aura || !is_board_zone(&z.id)));
        }
        if self.gpu_rgb.lock().unwrap().is_some() {
            zones.push(LightZone {
                id: "gpu-rgb".into(),
                name: "Graphics card".into(),
                device: "Graphics card".into(),
                light: *self.gpu_light.lock().unwrap(),
            });
        }
        let ram = self.ram.lock().unwrap();
        if let Some(dram) = &ram.dram {
            for (i, stick) in dram.sticks.iter().enumerate() {
                zones.push(LightZone {
                    id: format!("ram{i}"),
                    name: format!("Memory stick {}", i + 1),
                    device: "Memory".into(),
                    light: ram.lights.get(i).copied().unwrap_or_default(),
                });
                let _ = stick;
            }
        }
        zones
    }

    fn set_light(&self, id: &str, light: Light) -> Result<(), String> {
        // whatever drew an effect on this light stops: a new choice replaces it
        if let Some(stop) = self.twinkle.lock().unwrap().remove(id) {
            stop.store(true, Ordering::SeqCst);
        }
        if let Some(index) = id.strip_prefix("ram").and_then(|n| n.parse::<usize>().ok()) {
            let dram = {
                let mut ram = self.ram.lock().unwrap();
                let dram = ram.dram.clone().ok_or_else(|| format!("No light called {id}."))?;
                if let Some(slot) = ram.lights.get_mut(index) {
                    *slot = light;
                }
                dram
            };
            dram.set(index, &light)?;
            if light.effect == Effect::Starry {
                let stop = Arc::new(AtomicBool::new(false));
                self.twinkle.lock().unwrap().insert(id.to_string(), stop.clone());
                std::thread::spawn(move || {
                    let started = std::time::Instant::now();
                    while !stop.load(Ordering::SeqCst) {
                        let _ = dram.frame(index, &light, started.elapsed().as_secs_f32());
                        std::thread::sleep(Duration::from_millis(250));
                    }
                });
            }
            return Ok(());
        }
        if id == "gpu-rgb" {
            if self.gpu_rgb.lock().unwrap().is_none() {
                return Err(format!("No light called {id}."));
            }
            *self.gpu_light.lock().unwrap() = light;
            let result = self.gpu_rgb.lock().unwrap().as_mut().map(|c| c.set(&light)).unwrap_or(Ok(()));
            if light.effect == Effect::Starry {
                let stop = Arc::new(AtomicBool::new(false));
                self.twinkle.lock().unwrap().insert(id.to_string(), stop.clone());
                let card = self.gpu_rgb.clone();
                std::thread::spawn(move || {
                    let started = std::time::Instant::now();
                    while !stop.load(Ordering::SeqCst) {
                        if let Some(c) = card.lock().unwrap().as_mut() {
                            let _ = c.frame(&light, started.elapsed().as_secs_f32());
                        }
                        std::thread::sleep(Duration::from_millis(400));
                    }
                });
            }
            return result;
        }
        if id != "aura" {
            return match &self.sdk {
                Some(sdk) => sdk.set(id, light),
                None => Err(format!("No light called {id}.")),
            };
        }
        if light.effect == Effect::Starry {
            if self.aura.lock().unwrap().is_none() {
                return Err(format!("No light called {id}."));
            }
            let stop = Arc::new(AtomicBool::new(false));
            self.twinkle.lock().unwrap().insert(id.to_string(), stop.clone());
            let aura = self.aura.clone();
            std::thread::spawn(move || {
                let started = std::time::Instant::now();
                while !stop.load(Ordering::SeqCst) {
                    let c = super::effects::frame(light, 1, started.elapsed().as_secs_f32())[0];
                    if let Some(a) = aura.lock().unwrap().as_mut() {
                        let _ = a.set(Effect::Static, c, 100);
                    }
                    std::thread::sleep(Duration::from_millis(300));
                }
            });
            *self.aura_light.lock().unwrap() = light;
            return Ok(());
        }
        let mut aura = self.aura.lock().unwrap();
        let aura = aura.as_mut().ok_or_else(|| format!("No light called {id}."))?;
        aura.set(light.effect, light.color, light.brightness)?;
        *self.aura_light.lock().unwrap() = light;
        Ok(())
    }

    fn notes(&self) -> Vec<String> {
        self.notes.clone()
    }

    fn machine(&self) -> Machine {
        let mut out = Machine {
            gpu_fans: self
                .nvml
                .as_ref()
                .and_then(|n| n.gpus.first().map(|g| n.fans(g.index)))
                .filter(|n| *n > 0)
                .map(|n| n.min(3) as u8),
            ..Machine::default()
        };
        match &*self.board.lock().unwrap() {
            BoardState::Ready(chips) => {
                out.chips = chips.iter().map(|b| b.name().to_string()).collect();
                out.untested = chips.iter().any(|b| b.can_drive() && !b.tested());
            }
            BoardState::Unusable(why) => out.board_note = Some(why.clone()),
            BoardState::Unknown => {}
        }
        out
    }

    fn allow_untested(&self, allow: bool) {
        if self.allowed.swap(allow, Ordering::SeqCst) && !allow {
            if let BoardState::Ready(chips) = &*self.board.lock().unwrap() {
                chips.iter().filter(|b| !b.tested()).for_each(Board::give_back_all);
            }
        }
    }

    fn driver(&self) -> Option<Driver> {
        if let Some(state) = self.install.lock().unwrap().clone() {
            return Some(state);
        }
        (!pawnio::installed()).then_some(Driver::Missing)
    }

    fn install_driver(&self) {
        let slot = self.install.clone();
        {
            let mut state = slot.lock().unwrap();
            if matches!(*state, Some(Driver::Installing)) {
                return;
            }
            *state = Some(Driver::Installing);
        }
        std::thread::spawn(move || {
            let http = crate::http::UreqHttp::new(&format!("NordathControl/{}", crate::VERSION));
            let dir = std::env::temp_dir().join("NordathControl-driver");
            let result = driver::fetch(&http, &dir).and_then(|file| {
                let r = pawnio::run_installer(&file);
                let _ = std::fs::remove_dir_all(&dir);
                r
            });
            *slot.lock().unwrap() = match result {
                // installed: the next round finds the chip
                Ok(false) => None,
                Ok(true) => Some(Driver::RestartNeeded),
                Err(e) => Some(Driver::Failed(e)),
            };
        });
    }

    fn restore(&self) {
        if let BoardState::Ready(chips) = &*self.board.lock().unwrap() {
            chips.iter().for_each(Board::give_back_all);
        }
        for (_, stop) in self.twinkle.lock().unwrap().drain() {
            stop.store(true, Ordering::SeqCst);
        }
        if let Some(sdk) = &self.sdk {
            sdk.release();
        }
        if let Some(nvml) = &self.nvml {
            for gpu in &nvml.gpus {
                let _ = nvml.reset_fans(gpu.index);
            }
        }
    }
}
