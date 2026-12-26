// Copyright (C) 2026 the Nordath Control contributors (AUTHORS.md). SPDX-License-Identifier: GPL-3.0-only
//! A made-up machine for `--demo` and the tests: temperatures that drift, fans that follow what they are asked, lights that remember.

use super::{Fan, Hardware, Kind, Light, LightZone, Sensor, Zone};
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Instant;

pub struct Demo {
    started: Instant,
    /// The percent each fan was set to; a fan that is not there is on its own curve.
    set: Mutex<HashMap<String, u8>>,
    lights: Mutex<Vec<LightZone>>,
    /// The brightness of the made-up screen.
    screen: Mutex<u8>,
}

impl Default for Demo {
    fn default() -> Self {
        Self::new()
    }
}

impl Demo {
    pub fn new() -> Self {
        let zone = |id: &str, name: &str, device: &str, color: [u8; 3]| LightZone {
            id: id.into(),
            name: name.into(),
            device: device.into(),
            light: Light { color, ..Light::default() },
        };
        Demo {
            started: Instant::now(),
            set: Mutex::new(HashMap::new()),
            screen: Mutex::new(70),
            lights: Mutex::new(vec![
                zone("kb", "Keyboard", "Gaming keyboard", [0xA8, 0x4F, 0x17]),
                zone("pump-ring", "Pump ring", "Liquid cooler", [0x3D, 0x8B, 0x58]),
                zone("fan-ring", "Fan rings", "Liquid cooler", [0x3D, 0x8B, 0x58]),
                zone("strip", "LED strip", "Case", [0x4A, 0x6F, 0xD8]),
            ]),
        }
    }

    fn wobble(&self, base: f32, span: f32, period: f32) -> f32 {
        base + span * (self.started.elapsed().as_secs_f32() / period).sin()
    }
}

/// `(id, name, zone, pump, own percent, floor)`. The headers named `board-` have no fan on them, like the empty headers of a real board: they read 0 RPM.
fn empty(id: &str) -> bool {
    id.starts_with("board-")
}

const FANS: [(&str, &str, Zone, bool, u8, u8); 10] = [
    ("gpu-fan", "Graphics card fans", Zone::Gpu, false, 38, 30),
    ("case-front", "Front fans", Zone::Case, false, 45, 20),
    ("case-rear", "Rear fan", Zone::Case, false, 40, 20),
    ("board-opt", "CPU OPT Fan", Zone::Case, false, 40, 20),
    ("board-chassis-1", "Chassis Fan 1", Zone::Case, false, 40, 20),
    ("board-chassis-2", "Chassis Fan 2", Zone::Case, false, 40, 20),
    ("board-chassis-4", "Chassis Fan 4", Zone::Case, false, 40, 20),
    ("cooler-pump", "Pump", Zone::Cooler, true, 70, 50),
    ("cooler-fan-1", "Radiator fan 1", Zone::Cooler, false, 45, 20),
    ("cooler-fan-2", "Radiator fan 2", Zone::Cooler, false, 45, 20),
];

impl Hardware for Demo {
    fn machine(&self) -> super::Machine {
        super::Machine {
            chips: vec!["NCT6701D".into()],
            gpu_fans: Some(3),
            ..Default::default()
        }
    }

    fn monitors(&self) -> Vec<super::Monitor> {
        vec![super::Monitor {
            id: "mon0".into(),
            name: "Generic PnP Monitor".into(),
            percent: *self.screen.lock().unwrap(),
        }]
    }

    fn set_monitor(&self, _id: &str, percent: u8) -> Result<(), String> {
        *self.screen.lock().unwrap() = percent;
        Ok(())
    }

    fn reports(&self) -> crate::reports::Reports {
        use crate::reports::{DriveHealth, Reports, Startup};
        Reports {
            drives: vec![
                DriveHealth {
                    name: "Samsung SSD 990 PRO 1TB".into(),
                    kind: "SSD".into(),
                    health: "Healthy".into(),
                    wear: Some(4),
                    hours: Some(3120),
                    errors: 0,
                },
                DriveHealth {
                    name: "WD Blue 2TB".into(),
                    kind: "HDD".into(),
                    health: "Warning".into(),
                    wear: None,
                    hours: Some(31_400),
                    errors: 3,
                },
            ],
            startup: ["Steam", "Discord", "OneDrive", "Spotify"]
                .iter()
                .map(|n| Startup {
                    name: n.to_string(),
                    command: format!("C:\\Program Files\\{n}\\{n}.exe"),
                })
                .collect(),
            uptime: Some(2 * 3600 + 410),
        }
    }

    fn facts(&self) -> Vec<super::Fact> {
        let f = |g: &str, l: &str, v: &str| super::Fact {
            group: g.into(),
            label: l.into(),
            value: v.into(),
        };
        vec![
            f("Processor", "Model", "AMD Ryzen 7 9800X3D 8-Core Processor"),
            f("Processor", "Base speed", "4.70 GHz"),
            f("Processor", "Sockets", "1"),
            f("Processor", "Cores", "8"),
            f("Processor", "Logical processors", "16"),
            f("Processor", "Virtualization", "Enabled"),
            f("Processor", "L1 cache", "640 KB"),
            f("Processor", "L2 cache", "8.0 MB"),
            f("Processor", "L3 cache", "96.0 MB"),
            f("Processor", "Processes", "269"),
            f("Processor", "Threads", "4278"),
            f("Processor", "Handles", "125455"),
            f("Processor", "Up time", "6:55:39"),
            f("Memory", "Speed", "6600 MT/s"),
            f("Memory", "Slots used", "2 of 4"),
            f("Memory", "Form factor", "DIMM"),
            f("Memory", "Type", "DDR5"),
            f("Memory", "Hardware reserved", "360 MB"),
            f("Memory", "Committed", "25.3/71.6 GB"),
            f("Memory", "Available", "44.5 GB"),
            f("GPU (NVIDIA GeForce RTX 5090)", "Driver version", "591.86"),
            f(
                "GPU (NVIDIA GeForce RTX 5090)",
                "Physical location",
                "PCI bus 1, device 0, function 0",
            ),
            f("GPU (NVIDIA GeForce RTX 5090)", "Dedicated memory", "31.5 GB"),
            f("Drive 0: Samsung SSD 990 PRO 2TB", "Capacity", "2.0 TB"),
            f("Drive 0: Samsung SSD 990 PRO 2TB", "Type", "SSD (NVMe)"),
            f("Drive 0: Samsung SSD 990 PRO 2TB", "Volumes", "C: G:"),
            f("Drive 0: Samsung SSD 990 PRO 2TB", "System disk", "Yes"),
            f("Network", "Adapter", "Marvell AQtion 10Gbit Network Adapter"),
            f("Network", "Connection type", "Ethernet"),
            f("Network", "Link speed", "10 Gbps"),
            f("Network", "IPv4 address", "192.168.50.213"),
        ]
    }

    fn sensors(&self) -> Vec<Sensor> {
        let s = |id: &str, name: &str, group: &str, kind, value: f32| Sensor {
            id: id.into(),
            name: name.into(),
            group: group.into(),
            kind,
            value,
        };
        vec![
            s("cpu-temp", "Temperature", "Processor", Kind::Temp, self.wobble(52.0, 12.0, 9.0)),
            s("cpu-load", "Load", "Processor", Kind::Load, self.wobble(30.0, 20.0, 5.0)),
            s("ram-load", "Load", "Memory", Kind::Load, self.wobble(48.0, 3.0, 17.0)),
            s("ram-used", "Used", "Memory", Kind::Gigabytes, self.wobble(15.0, 1.0, 17.0)),
            s(
                "gpu0-temp",
                "Temperature",
                "GPU (NVIDIA GeForce RTX 5090)",
                Kind::Temp,
                self.wobble(58.0, 14.0, 11.0),
            ),
            s(
                "gpu0-load",
                "Load",
                "GPU (NVIDIA GeForce RTX 5090)",
                Kind::Load,
                self.wobble(45.0, 30.0, 7.0),
            ),
            s(
                "gpu0-power",
                "Power",
                "GPU (NVIDIA GeForce RTX 5090)",
                Kind::Watts,
                self.wobble(180.0, 80.0, 7.0),
            ),
            s("liquid-temp", "Liquid", "Liquid cooler", Kind::Temp, self.wobble(34.0, 3.0, 23.0)),
            s("cpu-clock", "Clock", "Processor", Kind::Mhz, self.wobble(4700.0, 300.0, 3.0)),
            s("gpu-engine-3d", "3D", "Graphics engine", Kind::Load, self.wobble(40.0, 30.0, 6.0)),
            s("gpu-engine-copy", "Copy", "Graphics engine", Kind::Load, self.wobble(3.0, 3.0, 8.0)),
            s(
                "gpu-engine-encode",
                "Video encode",
                "Graphics engine",
                Kind::Load,
                self.wobble(2.0, 2.0, 10.0),
            ),
            s(
                "gpu-engine-decode",
                "Video decode",
                "Graphics engine",
                Kind::Load,
                self.wobble(6.0, 5.0, 12.0),
            ),
            s(
                "gpu-shared-used",
                "Shared memory used",
                "Graphics engine",
                Kind::Gigabytes,
                self.wobble(0.2, 0.05, 14.0),
            ),
            s("disk-active", "Active time", "Disks", Kind::Load, self.wobble(8.0, 8.0, 16.0)),
            s("disk-response", "Response time", "Disks", Kind::Millis, self.wobble(1.0, 0.5, 18.0)),
            s(
                "mem-committed",
                "Committed",
                "Memory",
                Kind::Gigabytes,
                self.wobble(25.0, 1.0, 20.0),
            ),
            s("mem-cached", "Cached", "Memory", Kind::Gigabytes, self.wobble(43.0, 1.0, 22.0)),
            s("mem-paged", "Paged pool", "Memory", Kind::Gigabytes, self.wobble(1.3, 0.1, 24.0)),
            s(
                "mem-nonpaged",
                "Non-paged pool",
                "Memory",
                Kind::Gigabytes,
                self.wobble(4.1, 0.1, 26.0),
            ),
            s("cpu-power", "Power", "Processor", Kind::Watts, self.wobble(70.0, 40.0, 9.0)),
            s(
                "drive0-temp",
                "Samsung 990 PRO 2TB",
                "Drive",
                Kind::Temp,
                self.wobble(44.0, 6.0, 31.0),
            ),
            s("net-down", "Download", "Network", Kind::Mbps, self.wobble(120.0, 90.0, 13.0)),
            s("net-up", "Upload", "Network", Kind::Mbps, self.wobble(14.0, 10.0, 19.0)),
            s("disk-read", "Read", "Disks", Kind::Rate, self.wobble(120.0, 100.0, 5.0)),
            s("disk-write", "Write", "Disks", Kind::Rate, self.wobble(30.0, 25.0, 29.0)),
            s(
                "gpu0-vram-used",
                "Memory used",
                "GPU (NVIDIA GeForce RTX 5090)",
                Kind::Gigabytes,
                self.wobble(9.0, 2.0, 37.0),
            ),
        ]
    }

    fn fans(&self) -> Vec<Fan> {
        let set = self.set.lock().unwrap();
        FANS.iter()
            .map(|(id, name, zone, pump, own, floor)| {
                let percent = set.get(*id).copied().unwrap_or(*own);
                Fan {
                    id: (*id).into(),
                    name: (*name).into(),
                    zone: *zone,
                    pump: *pump,
                    rpm: Some(if empty(id) {
                        0
                    } else {
                        percent as u32 * if *pump { 30 } else { 16 }
                    }),
                    percent: Some(percent),
                    controllable: true,
                    floor: *floor,
                }
            })
            .collect()
    }

    fn set_fan(&self, id: &str, percent: Option<u8>) -> Result<(), String> {
        if !FANS.iter().any(|f| f.0 == id) {
            return Err(format!("No fan called {id}."));
        }
        let mut set = self.set.lock().unwrap();
        match percent {
            Some(p) => set.insert(id.to_string(), p.min(100)),
            None => set.remove(id),
        };
        Ok(())
    }

    fn lights(&self) -> Vec<LightZone> {
        self.lights.lock().unwrap().clone()
    }

    fn set_light(&self, id: &str, light: Light) -> Result<(), String> {
        let mut lights = self.lights.lock().unwrap();
        let zone = lights
            .iter_mut()
            .find(|z| z.id == id)
            .ok_or_else(|| format!("No light called {id}."))?;
        zone.light = light;
        Ok(())
    }

    fn restore(&self) {
        self.set.lock().unwrap().clear();
    }
}
