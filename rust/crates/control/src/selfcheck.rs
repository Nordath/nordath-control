// Copyright (C) 2026 the Nordath Control contributors (AUTHORS.md). SPDX-License-Identifier: GPL-3.0-only
//! The self-check: what works, what does not and what to do about it, worked out from what Nordath Control has read (pure, tested everywhere).

use crate::alerts::Health;
use crate::hardware::driver::Driver;
use crate::hardware::Zone;
use crate::hub::Snapshot;
use serde_json::{json, Value};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Ok,
    /// Works, but not all of it (or not yet).
    Warn,
    Fail,
}

impl Status {
    pub fn name(self) -> &'static str {
        match self {
            Status::Ok => "ok",
            Status::Warn => "warn",
            Status::Fail => "fail",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Check {
    pub title: &'static str,
    pub status: Status,
    pub detail: String,
}

impl Check {
    pub fn to_json(&self) -> Value {
        json!({"title": self.title, "status": self.status.name(), "detail": self.detail})
    }
}

/// What is known besides the snapshot.
pub struct Facts {
    pub elevated: bool,
    pub autostart: bool,
    pub alerts: bool,
}

pub fn run(snap: &Snapshot, facts: &Facts) -> Vec<Check> {
    let mut out = Vec::new();
    let mut add = |title: &'static str, status: Status, detail: &str| {
        out.push(Check {
            title,
            status,
            detail: detail.to_string(),
        })
    };
    let has = |id: &str| snap.sensors.iter().any(|s| s.id == id);
    let count = |zone: fn(Zone) -> bool| snap.fans.iter().filter(|f| f.controllable && zone(f.zone)).count();

    if facts.elevated {
        add(
            "Administrator rights",
            Status::Ok,
            "Nordath Control has the rights it needs for the fans and the lights.",
        );
    } else {
        add(
            "Administrator rights",
            Status::Fail,
            "Nordath Control runs without administrator rights: fans, motherboard sensors and lights cannot be reached. Start it again and answer Yes to Windows' question.",
        );
    }
    match &snap.driver {
        None => add("Hardware driver (PawnIO)", Status::Ok, "Installed."),
        Some(Driver::Missing) => add(
            "Hardware driver (PawnIO)",
            Status::Warn,
            "Not installed: the processor's temperature and power, the motherboard's fans and the memory's lights need it. The Dashboard has a button for it.",
        ),
        Some(Driver::Installing) => add("Hardware driver (PawnIO)", Status::Warn, "Installing now."),
        Some(Driver::RestartNeeded) => add("Hardware driver (PawnIO)", Status::Warn, "Installed. Windows must restart before it works."),
        Some(Driver::Failed(why)) => add("Hardware driver (PawnIO)", Status::Fail, &format!("The installation failed: {why}")),
    }
    if has("cpu-temp") && has("cpu-power") {
        add("Processor temperature and power", Status::Ok, "Read.");
    } else if has("cpu-temp") {
        add(
            "Processor temperature and power",
            Status::Warn,
            "The temperature is read, the power is not: Smart cooling needs both.",
        );
    } else {
        add("Processor temperature and power", Status::Warn, "Not read (the driver is needed).");
    }
    if has("gpu0-temp") {
        add("Graphics card", Status::Ok, "Temperature, load and power are read.");
    } else {
        add(
            "Graphics card",
            Status::Warn,
            "No NVIDIA or AMD card was found through its driver (another make is not read yet).",
        );
    }
    let board = count(|z| z != Zone::Gpu);
    if board > 0 {
        add("Case and cooler fans", Status::Ok, &format!("{board} can be driven."));
    } else {
        add(
            "Case and cooler fans",
            Status::Warn,
            match &snap.machine.board_note {
                Some(why) => why,
                None if snap.machine.untested || !snap.machine.hubs.is_empty() => {
                    "They are read. Driving them waits for your word on the Fans page: Nordath Control was never tried on this chip."
                }
                None => "None can be driven yet (the driver, and a chip Nordath Control knows, are needed).",
            },
        );
    }
    let card = count(|z| z == Zone::Gpu);
    if card > 0 {
        add("Graphics card fans", Status::Ok, "Can be driven.");
    } else if has("gpu0-temp") {
        add(
            "Graphics card fans",
            Status::Warn,
            "The card does not let Nordath Control drive its fans.",
        );
    }
    let sick: Vec<String> = snap
        .health
        .iter()
        .map(|(id, h)| {
            let name = snap.fans.iter().find(|f| &f.id == id).map_or(id.as_str(), |f| f.name.as_str());
            format!("{name} ({})", if *h == Health::Stalled { "stalled" } else { "weak" })
        })
        .collect();
    if sick.is_empty() {
        add("Fan health", Status::Ok, "Every fan that was asked to turn turns.");
    } else {
        let mut sick = sick;
        sick.sort();
        add("Fan health", Status::Fail, &format!("Check: {}.", sick.join(", ")));
    }
    let lights = snap.lights.len();
    if lights > 0 {
        add("Lights", Status::Ok, &format!("{lights} can be driven."));
    } else {
        add("Lights", Status::Warn, "No light Nordath Control can drive was found.");
    }
    if snap.lights.iter().any(|l| l.id.starts_with("ram")) {
        add("Memory lights", Status::Ok, "Driven directly by Nordath Control.");
    }
    if snap.sensors.iter().any(|s| s.id.starts_with("drive") && s.id.ends_with("-temp")) {
        add("Drive temperatures", Status::Ok, "Read.");
    } else {
        add("Drive temperatures", Status::Warn, "No drive says its temperature.");
    }
    if let Some(made) = &snap.smart.made {
        add("Smart cooling", Status::Ok, &format!("The benchmark was made on {made}."));
    } else if let Some(why) = &snap.smart.blocked {
        add("Smart cooling", Status::Warn, why);
    } else {
        add("Smart cooling", Status::Warn, "The benchmark has not been run yet.");
    }
    add(
        "Warnings",
        if facts.alerts { Status::Ok } else { Status::Warn },
        if facts.alerts {
            "On."
        } else {
            "Off: Nordath Control will not tell you about a high temperature."
        },
    );
    add(
        "Start with Windows",
        if facts.autostart { Status::Ok } else { Status::Warn },
        if facts.autostart {
            "Nordath Control starts when you log in."
        } else {
            "Off: the fans and the lights are only in Nordath Control's hands once it is started."
        },
    );
    if let Some(e) = &snap.error {
        add("Last error", Status::Fail, e);
    }
    out
}

/// The worst of the checks.
pub fn worst(checks: &[Check]) -> Status {
    checks.iter().map(|c| c.status).fold(Status::Ok, |a, b| match (a, b) {
        (Status::Fail, _) | (_, Status::Fail) => Status::Fail,
        (Status::Warn, _) | (_, Status::Warn) => Status::Warn,
        _ => Status::Ok,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hardware::{Kind, Sensor};

    fn facts() -> Facts {
        Facts {
            elevated: true,
            autostart: true,
            alerts: true,
        }
    }

    fn sensor(id: &str) -> Sensor {
        Sensor {
            id: id.into(),
            name: id.into(),
            group: "x".into(),
            kind: Kind::Temp,
            value: 40.0,
        }
    }

    fn find<'a>(checks: &'a [Check], title: &str) -> &'a Check {
        checks
            .iter()
            .find(|c| c.title == title)
            .unwrap_or_else(|| panic!("no check {title}"))
    }

    #[test]
    fn a_bare_machine_is_told_what_is_missing() {
        let snap = Snapshot {
            driver: Some(Driver::Missing),
            ..Snapshot::default()
        };
        let checks = run(
            &snap,
            &Facts {
                elevated: false,
                autostart: false,
                alerts: false,
            },
        );
        assert_eq!(find(&checks, "Administrator rights").status, Status::Fail);
        assert_eq!(find(&checks, "Hardware driver (PawnIO)").status, Status::Warn);
        assert_eq!(find(&checks, "Processor temperature and power").status, Status::Warn);
        assert_eq!(find(&checks, "Warnings").status, Status::Warn);
        assert_eq!(worst(&checks), Status::Fail);
    }

    #[test]
    fn a_machine_that_is_all_there_has_nothing_to_report_but_the_benchmark() {
        let snap = Snapshot {
            sensors: vec![sensor("cpu-temp"), sensor("cpu-power"), sensor("gpu0-temp"), sensor("drive0-temp")],
            ..Snapshot::default()
        };
        let checks = run(&snap, &facts());
        assert_eq!(find(&checks, "Processor temperature and power").status, Status::Ok);
        assert_eq!(find(&checks, "Graphics card").status, Status::Ok);
        assert_eq!(find(&checks, "Drive temperatures").status, Status::Ok);
        assert_eq!(find(&checks, "Hardware driver (PawnIO)").status, Status::Ok);
        assert_eq!(find(&checks, "Fan health").status, Status::Ok);
        assert_eq!(find(&checks, "Smart cooling").status, Status::Warn);
        assert!(find(&checks, "Smart cooling").detail.contains("benchmark"));
    }

    #[test]
    fn a_stalled_fan_is_named() {
        let mut snap = Snapshot::default();
        snap.fans.push(crate::hardware::Fan {
            id: "case".into(),
            name: "Rear fan".into(),
            zone: Zone::Case,
            percent: Some(50),
            rpm: Some(0),
            controllable: true,
            floor: 20,
            pump: false,
        });
        snap.health.insert("case".into(), Health::Stalled);
        let checks = run(&snap, &facts());
        let c = find(&checks, "Fan health");
        assert_eq!(c.status, Status::Fail);
        assert!(c.detail.contains("Rear fan") && c.detail.contains("stalled"));
    }
}
