// Copyright (C) 2026 the Nordath Control contributors (AUTHORS.md). SPDX-License-Identifier: GPL-3.0-only
//! The Super I/O chips that are small computers of their own (Nuvoton's NCT6683D, NCT6686D and NCT6687D, on MSI's boards above all). Their registers are read
//! through a page and an index. A change of a fan's setting is asked for, made while the chip holds its own work, then handed over to it to be checked.

use super::superio::{kept, output_of, percent_of, FanReading, Io, Reading, Role, Saved, SuperIo, GIVE_BACK_MIN};
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Model {
    Nct6683D,
    Nct6686D,
    Nct6687D,
}

impl Model {
    pub fn name(self) -> &'static str {
        match self {
            Model::Nct6683D => "NCT6683D",
            Model::Nct6686D => "NCT6686D",
            Model::Nct6687D => "NCT6687D",
        }
    }

    /// The two older ones follow other rules from one board to the next: they are read only.
    pub fn can_drive(self) -> bool {
        self == Model::Nct6687D
    }
}

/// Where a header is: its speed, what its output is, and (when it can be driven) the output asked for, the register that says who drives it and its bit there.
struct Header {
    name: &'static str,
    role: Role,
    speed: u16,
    output: u16,
    drive: Option<(u16, u16, u8)>,
}

const fn header(name: &'static str, role: Role, speed: u16, output: u16, command: u16, mode: u16, bit: u8) -> Header {
    Header {
        name,
        role,
        speed,
        output,
        drive: Some((command, mode, bit)),
    }
}

const fn only_read(name: &'static str, speed: u16) -> Header {
    Header {
        name,
        role: Role::Unknown,
        speed,
        output: 0,
        drive: None,
    }
}

const USUAL: [Header; 16] = [
    header("CPU Fan", Role::Cpu, 0x140, 0x160, 0xA28, 0xA00, 0),
    header("Pump Fan", Role::Pump, 0x142, 0x161, 0xA29, 0xA00, 1),
    header("System Fan 1", Role::Unknown, 0x144, 0x162, 0xA2A, 0xA00, 2),
    header("System Fan 2", Role::Unknown, 0x146, 0x163, 0xA2B, 0xA00, 3),
    header("System Fan 3", Role::Unknown, 0x148, 0x164, 0xA2C, 0xA00, 4),
    header("System Fan 4", Role::Unknown, 0x14A, 0x165, 0xA2D, 0xA00, 5),
    header("System Fan 5", Role::Unknown, 0x14C, 0x166, 0xA2E, 0xA00, 6),
    header("System Fan 6", Role::Unknown, 0x14E, 0x167, 0xA2F, 0xA00, 7),
    only_read("Fan header 9", 0x150),
    only_read("Fan header 10", 0x152),
    only_read("Fan header 11", 0x154),
    only_read("Fan header 12", 0x156),
    only_read("Fan header 13", 0x158),
    only_read("Fan header 14", 0x15A),
    only_read("Fan header 15", 0x15C),
    only_read("Fan header 16", 0x15E),
];

/// MSI's boards for the AM5 and LGA1851 processors, 800 series.
const MSI_800: [Header; 11] = [
    header("CPU Fan", Role::Cpu, 0x140, 0x160, 0xA28, 0xA00, 0),
    header("Pump Fan", Role::Pump, 0x142, 0x161, 0xA29, 0xA00, 1),
    header("Chipset Fan", Role::Cpu, 0x144, 0x162, 0xA2A, 0xA00, 2),
    header("EZ Connect Fan", Role::Unknown, 0x146, 0x163, 0xA2B, 0xA00, 3),
    header("System Fan 1", Role::Unknown, 0x15E, 0xE05, 0x265, 0x80F, 7),
    header("System Fan 2", Role::Unknown, 0x15C, 0xE04, 0x264, 0x80F, 6),
    header("System Fan 3", Role::Unknown, 0x15A, 0xE03, 0x263, 0x80F, 5),
    header("System Fan 4", Role::Unknown, 0x158, 0xE02, 0x262, 0x80F, 4),
    header("System Fan 5", Role::Unknown, 0x156, 0xE01, 0x261, 0x80F, 3),
    header("System Fan 6", Role::Unknown, 0x154, 0xE00, 0x260, 0x80F, 2),
    header("System Fan 7", Role::Unknown, 0x152, 0xC93, 0x8E9, 0x80F, 1),
];

fn headers(chip: &SuperIo) -> &'static [Header] {
    let msi = chip.board.contains("micro-star") || chip.board.contains("msi");
    if msi && ["b840", "b850", "b860", "x870", "z890"].iter().any(|m| chip.board.contains(m)) {
        &MSI_800
    } else {
        &USUAL
    }
}

const PAGE_SELECT: u8 = 0xFF;

fn select(chip: &SuperIo, io: &mut dyn Io, reg: u16) -> Result<(), String> {
    io.port_out(chip.base + 4, PAGE_SELECT)?;
    io.port_out(chip.base + 4, (reg >> 8) as u8)?;
    io.port_out(chip.base + 5, (reg & 0xFF) as u8)
}

fn read(chip: &SuperIo, io: &mut dyn Io, reg: u16) -> Result<u8, String> {
    select(chip, io, reg)?;
    io.port_in(chip.base + 6)
}

fn write(chip: &SuperIo, io: &mut dyn Io, reg: u16, value: u8) -> Result<(), String> {
    select(chip, io, reg)?;
    io.port_out(chip.base + 6, value)
}

/// Starts the monitoring when the firmware left it off.
pub fn start(chip: &SuperIo, io: &mut dyn Io) -> Result<(), String> {
    let on = read(chip, io, 0x180)?;
    if on & 0x80 == 0 {
        write(chip, io, 0x180, on | 0x80)?;
    }
    Ok(())
}

/// The headers, without those that never turned: the chip has more channels than a board has headers, and does not say which are used.
pub fn fans(chip: &SuperIo, io: &mut dyn Io) -> Result<Vec<FanReading>, String> {
    let mut out = Vec::new();
    let mut turned = chip.turned.lock().unwrap();
    for (channel, h) in headers(chip).iter().enumerate() {
        let speed = ((read(chip, io, h.speed)? as u32) << 8) | read(chip, io, h.speed + 1)? as u32;
        // what a channel with nothing on it counts
        let rpm = if speed >= 0xFFF0 { 0 } else { speed };
        if rpm > 0 {
            *turned |= 1 << channel;
        }
        if channel > 1 && *turned & (1 << channel) == 0 {
            continue;
        }
        let percent = match h.drive {
            Some(_) => Some(percent_of(read(chip, io, h.output)?)),
            None => None,
        };
        out.push(FanReading {
            channel,
            name: h.name.into(),
            role: h.role,
            rpm: Some(rpm),
            percent,
            drivable: h.drive.is_some(),
        });
    }
    Ok(out)
}

const TEMPS: [(&str, &str, u16); 4] = [
    ("cpu", "CPU socket", 0x100),
    ("sys", "Motherboard", 0x102),
    ("vrm", "Voltage regulators", 0x104),
    ("chipset", "Chipset", 0x106),
];

pub fn temperatures(chip: &SuperIo, io: &mut dyn Io) -> Result<Vec<Reading>, String> {
    let mut out = Vec::new();
    for (id, name, reg) in TEMPS {
        let whole = read(chip, io, reg)? as i8 as f32;
        let t = whole + if read(chip, io, reg + 1)? & 0x80 != 0 { 0.5 } else { 0.0 };
        if (1.0..=125.0).contains(&t) {
            out.push((id, name, t));
        }
    }
    Ok(out)
}

const STATUS: u16 = 0xCF8;
const STATUS_PHASE: u8 = 1 << 3;
const STATUS_INVALID: u8 = 1 << 4;
const STATUS_CHECKED: u8 = 1 << 5;
const STATUS_LOCKED: u8 = 1 << 6;
const REQUEST: u16 = 0xA01;
const REQUEST_CHANGE: u8 = 0x80;
const REQUEST_DONE: u8 = 0x40;
/// How many milliseconds the chip has to answer.
const PATIENCE: usize = 1000;

fn wait(chip: &SuperIo, io: &mut dyn Io, done: impl Fn(&SuperIo, &mut dyn Io) -> Result<bool, String>) -> Result<(), String> {
    for _ in 0..PATIENCE {
        if done(chip, io)? {
            return Ok(());
        }
        io.sleep(Duration::from_millis(1));
    }
    Err("The motherboard's chip did not take the change of its fans.".into())
}

fn open(status: u8) -> bool {
    status & STATUS_LOCKED == 0 && status & STATUS_PHASE != 0
}

/// Changes a header's setting: who drives it (`manual`) and its output.
fn change(chip: &SuperIo, io: &mut dyn Io, drive: (u16, u16, u8), manual: bool, output: u8) -> Result<(), String> {
    let (command, mode, bit) = drive;
    if !open(read(chip, io, STATUS)?) {
        wait(chip, io, |c, io| {
            Ok(read(c, io, STATUS)? & STATUS_PHASE == 0 && read(c, io, REQUEST)? & REQUEST_CHANGE == 0)
        })?;
        write(chip, io, REQUEST, REQUEST_CHANGE)?;
        wait(chip, io, |c, io| Ok(open(read(c, io, STATUS)?)))?;
    }
    let written = (|| {
        let was = read(chip, io, mode)?;
        let mask = 1u8 << bit;
        write(chip, io, mode, if manual { was | mask } else { was & !mask })?;
        write(chip, io, command, output)
    })();
    // the chip is told it can go on, whatever happened: it holds its fans' work until then
    write(chip, io, REQUEST, REQUEST_DONE)?;
    written?;
    wait(chip, io, |c, io| Ok(read(c, io, STATUS)? & STATUS_CHECKED != 0))?;
    if read(chip, io, STATUS)? & STATUS_INVALID != 0 {
        return Err("The motherboard's chip refused the speed asked of a fan.".into());
    }
    Ok(())
}

pub fn set_fan(chip: &SuperIo, io: &mut dyn Io, channel: usize, percent: Option<u8>) -> Result<(), String> {
    let drive = headers(chip)
        .get(channel)
        .and_then(|h| h.drive)
        .ok_or("This fan can be read but not driven.")?;
    let (command, mode, bit) = drive;
    let mut saved = chip.saved.lock().unwrap();
    match (percent, saved[channel]) {
        (Some(p), before) => {
            if before.is_none() {
                saved[channel] = Some(Saved {
                    mode: read(chip, io, mode)? & (1 << bit),
                    output: read(chip, io, command)?,
                    on: true,
                });
            }
            let out = output_of(p);
            // nothing to say again to a chip that needs a pause for every change
            if read(chip, io, mode)? & (1 << bit) != 0 && read(chip, io, command)? == out {
                return Ok(());
            }
            change(chip, io, drive, true, out)?;
            kept(read(chip, io, command)?, out, channel)?;
            if read(chip, io, mode)? & (1 << bit) == 0 {
                return Err(format!("The motherboard kept fan {} on its own curve.", channel + 1));
            }
        }
        (None, Some(was)) => {
            let manual = was.mode != 0;
            let output = if manual { was.output.max(GIVE_BACK_MIN) } else { was.output };
            change(chip, io, drive, manual, output)?;
            saved[channel] = None;
        }
        (None, None) => {}
    }
    Ok(())
}
