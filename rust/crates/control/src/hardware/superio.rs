// Copyright (C) 2026 the Nordath Control contributors (AUTHORS.md). SPDX-License-Identifier: GPL-3.0-only
//! The motherboard's Super I/O chip: its fan tachometers, its fan outputs and its temperatures. Four families are known: Nuvoton's NCT67xx (here), the
//! embedded controllers of MSI's boards (`superio_ec.rs`), ITE's IT86xx and IT87xx (`superio_ite.rs`) and Fintek's F718xx (`superio_fintek.rs`). Everything is pure: the chip is reached through the
//! [`Io`] trait, which the PawnIO driver implements on Windows and the tests implement with a made-up chip. The register numbers are those of the Linux
//! `nct6775`, `nct6687d` and `it87` drivers and of LibreHardwareMonitor.
//!
//! A chip whose fans were never driven by Nordath Control on a real board is `tested() == false`: it is read, and driven only when the player allows it.

use super::{superio_ec as ec, superio_fintek as fintek, superio_ite as ite};
use std::sync::Mutex;
use std::time::Duration;

/// Where the chip is asked: its configuration ports and, once its hardware monitor block is known, that block's index and data ports.
pub trait Io {
    /// A byte from one of the ports the chip allows.
    fn port_in(&mut self, port: u16) -> Result<u8, String>;
    fn port_out(&mut self, port: u16, value: u8) -> Result<(), String>;
    /// A byte of the configuration space (the chip must be in configuration mode).
    fn config_in(&mut self, reg: u8) -> Result<u8, String>;
    fn config_out(&mut self, reg: u8, value: u8) -> Result<(), String>;
    /// Lets the driver learn which ports belong to the chip (it refuses the others), once the chip is in configuration mode.
    fn find_ports(&mut self) -> Result<(), String>;
    fn sleep(&mut self, d: Duration);
}

/// The two places a Super I/O chip can be asked at. Some boards have a chip at each.
pub const CONFIG_PORTS: [u16; 2] = [0x2E, 0x4E];
const ENTER_KEY: u8 = 0x87;
const EXIT_KEY: u8 = 0xAA;
const HWM_DEVICE: u8 = 0x0B;
/// The most fan channels a chip has.
pub const CHANNELS: usize = 19;

/// The chips this knows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chip {
    Nct6106D,
    Nct6775F,
    Nct6776F,
    Nct6779D,
    Nct6791D,
    Nct6792D,
    Nct6793D,
    Nct6795D,
    Nct6796D,
    Nct6797D,
    Nct6798D,
    Nct6799D,
    Nct6701D,
    /// An embedded controller (MSI's boards, a few of ASRock's and Intel's).
    Ec(ec::Model),
    Ite(ite::Model),
    Fintek(fintek::Model),
}

impl Chip {
    /// A Nuvoton chip by the pair (identifier, revision) it reports. The last three bits of the revision are the stepping, as in the Linux driver, except
    /// where two different chips share the rest.
    pub fn from_ids(id: u8, revision: u8) -> Option<Chip> {
        match (id, revision) {
            (0xD4, 0x2A) => return Some(Chip::Nct6796D),
            (0xD8, 0x06) => return Some(Chip::Nct6701D),
            _ => {}
        }
        match (id, revision & 0xF8) {
            (0xC4, 0x50) => Some(Chip::Nct6106D),
            (0xB4, 0x70) => Some(Chip::Nct6775F),
            (0xC3, 0x30) => Some(Chip::Nct6776F),
            (0xC5, 0x60) => Some(Chip::Nct6779D),
            (0xC8, 0x00) => Some(Chip::Nct6791D),
            (0xC9, 0x10) => Some(Chip::Nct6792D),
            (0xD1, 0x20) => Some(Chip::Nct6793D),
            (0xD3, 0x50) => Some(Chip::Nct6795D),
            (0xD4, 0x20) => Some(Chip::Nct6796D),
            (0xD4, 0x50) => Some(Chip::Nct6797D),
            (0xD4, 0x28) => Some(Chip::Nct6798D),
            (0xD8, 0x00) => Some(Chip::Nct6799D),
            (0xC7, 0x30) => Some(Chip::Ec(ec::Model::Nct6683D)),
            (0xD4, 0x40) => Some(Chip::Ec(ec::Model::Nct6686D)),
            (0xD5, 0x90) => Some(Chip::Ec(ec::Model::Nct6687D)),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Chip::Nct6106D => "NCT6106D",
            Chip::Nct6775F => "NCT6775F",
            Chip::Nct6776F => "NCT6776F",
            Chip::Nct6779D => "NCT6779D",
            Chip::Nct6791D => "NCT6791D",
            Chip::Nct6792D => "NCT6792D",
            Chip::Nct6793D => "NCT6793D",
            Chip::Nct6795D => "NCT6795D",
            Chip::Nct6796D => "NCT6796D",
            Chip::Nct6797D => "NCT6797D",
            Chip::Nct6798D => "NCT6798D",
            Chip::Nct6799D => "NCT6799D",
            Chip::Nct6701D => "NCT6701D",
            Chip::Ec(m) => m.name(),
            Chip::Ite(m) => m.name,
            Chip::Fintek(m) => m.name,
        }
    }

    /// How many fans it counts, and how many of them it can drive.
    fn channels(self) -> (usize, usize) {
        match self {
            Chip::Nct6106D => (3, 3),
            Chip::Nct6775F => (4, 3),
            Chip::Nct6776F => (5, 3),
            Chip::Nct6779D => (5, 5),
            Chip::Nct6791D | Chip::Nct6792D | Chip::Nct6793D | Chip::Nct6795D => (6, 6),
            _ => (7, 7),
        }
    }

    /// The older chips give the speed itself, the newer ones the tachometer's count.
    fn speed_register(self, channel: usize) -> Option<u16> {
        match self {
            Chip::Nct6106D => Some(0x030 + 2 * channel as u16),
            Chip::Nct6775F | Chip::Nct6776F => Some(0x656 + 2 * channel as u16),
            _ => None,
        }
    }

    /// The registers of a channel: its mode (0 is "manual": the output register is obeyed, otherwise the chip's own curve drives the fan), its output, and
    /// what the output really is.
    fn drive_registers(self, channel: usize) -> (u16, u16, u16) {
        const BANKS: [u16; 7] = [0x100, 0x200, 0x300, 0x800, 0x900, 0xA00, 0xB00];
        const OUT: [u16; 7] = [0x001, 0x003, 0x011, 0x013, 0x015, 0xA09, 0xB09];
        match self {
            Chip::Nct6106D => {
                let c = channel as u16;
                (0x113 + 0x10 * c, 0x119 + 0x10 * c, 0x04A + c)
            }
            Chip::Nct6701D => (
                BANKS[channel] + 2,
                BANKS[channel] + 9,
                [0x001, 0x003, 0x011, 0x013, 0x015, 0x017, 0x029][channel],
            ),
            _ => (BANKS[channel] + 2, BANKS[channel] + 9, OUT[channel]),
        }
    }

    /// Whether the chip can hide its hardware monitor from the ports (bit 4 of its register 0x28).
    fn can_lock(self) -> bool {
        !matches!(
            self,
            Chip::Nct6106D | Chip::Nct6775F | Chip::Nct6776F | Chip::Nct6779D | Chip::Ec(_) | Chip::Ite(_) | Chip::Fintek(_)
        )
    }
}

/// The tachometer registers of the seven fan channels: the high byte, then the low byte right after it.
const FAN_COUNT: [u16; 7] = [0x4B0, 0x4B2, 0x4B4, 0x4B6, 0x4B8, 0x4BA, 0x4CC];
const MAX_COUNT: u32 = 0x1FFF;
const MIN_COUNT: u32 = 0x15;

/// Speed from the tachometer's count: 0 when the fan is not turning (the count overflows), nothing when the count is not believable.
pub fn rpm_from_count(count: u32) -> Option<u32> {
    if count >= MAX_COUNT {
        Some(0)
    } else if count >= MIN_COUNT {
        Some((1_350_000.0 / count as f32) as u32)
    } else {
        None
    }
}

pub(super) fn percent_of(output: u8) -> u8 {
    (output as f32 / 2.55).round() as u8
}

pub(super) fn output_of(percent: u8) -> u8 {
    (percent.min(100) as u32 * 255 / 100) as u8
}

/// What a header is for, as far as the board says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Cpu,
    Pump,
    Case,
    /// A header nobody says anything about: it could carry anything, a pump included.
    Unknown,
}

impl Role {
    /// The lowest percent ever asked: a pump and a processor's fan must never be near a stop, a case fan may be slow but not still.
    pub fn floor(self) -> u8 {
        match self {
            Role::Pump => 60,
            Role::Cpu | Role::Unknown => 30,
            Role::Case => 20,
        }
    }
}

/// One reading of a fan channel.
#[derive(Clone, Debug, PartialEq)]
pub struct FanReading {
    pub channel: usize,
    pub name: String,
    pub role: Role,
    pub rpm: Option<u32>,
    pub percent: Option<u8>,
    /// Whether the chip has an output for it that Nordath Control knows.
    pub drivable: bool,
}

/// A temperature or a voltage: (id, name, value).
pub type Reading = (&'static str, &'static str, f32);

/// The temperatures of the newer chips: the register of the whole degrees (the next one holds the half degree in its top bit).
const TEMPS: [(&str, &str, u16); 2] = [("sys", "Motherboard", 0x077), ("cpu", "CPU socket", 0x075)];
/// Those of the chips before them, whole degrees only.
const TEMPS_WHOLE: [(&str, &str, u16); 2] = [("sys", "Motherboard", 0x490), ("cpu", "CPU socket", 0x491)];

/// A voltage the chip measures: its register (one byte, 8 mV a step) and how much the board's divider shrank it. The names and dividers are those
/// LibreHardwareMonitor knows for this ASUS board (ProArt X870E-CREATOR) and agree with the numbers Armoury Crate shows.
const VOLTS: [(&str, &str, u16, f32); 5] = [
    ("vcore", "CPU core voltage", 0x480, 1.0),
    ("avcc", "AVCC", 0x482, 2.0),
    ("3v3", "+3.3V", 0x483, 2.0),
    ("3vsb", "+3V standby", 0x487, 2.0),
    ("term", "CPU termination", 0x489, 1.0),
];

/// A header that was left in manual mode by something else is given back no lower than this (a share of 255): a fan must not be left near a stop.
pub(super) const GIVE_BACK_MIN: u8 = 153;

/// What a channel was set to before Nordath Control took it over.
#[derive(Clone, Copy, Debug)]
pub(super) struct Saved {
    pub mode: u8,
    pub output: u8,
    /// ITE only: whether the channel's output was switched on.
    pub on: bool,
}

/// What is at a configuration port.
#[derive(Debug)]
pub enum Detected {
    Chip(Box<SuperIo>),
    /// A chip nobody here knows, by the number it gives itself.
    Unknown(u16),
    Nothing,
}

/// A chip found and ready to be read.
#[derive(Debug)]
pub struct SuperIo {
    pub chip: Chip,
    /// The configuration port it answers on.
    pub(super) port: u16,
    pub(super) base: u16,
    /// The board's maker and model, in lower case.
    pub(super) board: String,
    pub(super) saved: Mutex<[Option<Saved>; CHANNELS]>,
    /// The channels that were seen turning (one bit each), for the chips with many more channels than a board has headers.
    pub(super) turned: Mutex<u32>,
}

pub(super) fn config_mode<T>(io: &mut dyn Io, port: u16, f: impl FnOnce(&mut dyn Io) -> Result<T, String>) -> Result<T, String> {
    io.port_out(port, ENTER_KEY)?;
    io.port_out(port, ENTER_KEY)?;
    let result = f(io);
    // left in any case: a chip kept in configuration mode would hide the keyboard controller's ports on some boards
    let left = io.port_out(port, EXIT_KEY);
    result.and_then(|v| left.map(|_| v))
}

pub(super) fn config_word(io: &mut dyn Io, reg: u8) -> Result<u16, String> {
    Ok(((io.config_in(reg)? as u16) << 8) | io.config_in(reg + 1)? as u16)
}

/// The address of the selected device's block, read twice. The low three bits are not part of it: some boards leave them set.
pub(super) fn block_address(io: &mut dyn Io, name: &str) -> Result<u16, String> {
    let first = config_word(io, 0x60)?;
    io.sleep(Duration::from_millis(1));
    let second = config_word(io, 0x60)?;
    let base = first & 0xFFF8;
    if first != second || base < 0x100 || base & 0xF000 != 0 {
        return Err(format!("the {name} gave no usable address for its sensors ({first:#06x})"));
    }
    Ok(base)
}

fn unlock(io: &mut dyn Io) -> Result<(), String> {
    let lock = io.config_in(0x28)?;
    if lock & 0x10 != 0 {
        io.config_out(0x28, lock & !0x10)?;
    }
    Ok(())
}

impl SuperIo {
    pub(super) fn new(chip: Chip, port: u16, base: u16, board: &str) -> SuperIo {
        SuperIo {
            chip,
            port,
            base,
            board: board.to_lowercase(),
            saved: Default::default(),
            turned: Default::default(),
        }
    }

    /// Looks for a chip on a configuration port. `board` is the motherboard's maker and model, as Windows gives them.
    pub fn detect(io: &mut dyn Io, port: u16, board: &str) -> Result<Detected, String> {
        let mut seen = 0u16;
        let found = config_mode(io, port, |io| {
            let (id, revision) = (io.config_in(0x20)?, io.config_in(0x21)?);
            seen = ((id as u16) << 8) | revision as u16;
            let Some(chip) = Chip::from_ids(id, revision) else {
                return Ok(None);
            };
            if chip.can_lock() {
                unlock(io)?;
            }
            io.config_out(0x07, HWM_DEVICE)?;
            // some firmware leaves the monitor switched off
            let active = io.config_in(0x30)?;
            if active & 1 == 0 {
                io.config_out(0x30, active | 1)?;
            }
            let base = block_address(io, chip.name())?;
            io.find_ports()?;
            Ok(Some(SuperIo::new(chip, port, base, board)))
        })?;
        if let Some(chip) = found {
            match chip.chip {
                Chip::Ec(_) => ec::start(&chip, io)?,
                _ if !chip.answers(io)? => return Err(format!("the {} does not answer at its address", chip.chip.name())),
                _ => {}
            }
            return Ok(Detected::Chip(Box::new(chip)));
        }
        if let Some(chip) = fintek::detect(io, port, board)? {
            return Ok(Detected::Chip(Box::new(chip)));
        }
        if let Some(chip) = ite::detect(io, port, board, &mut seen)? {
            return Ok(Detected::Chip(Box::new(chip)));
        }
        Ok(match seen {
            0 | 0xFFFF => Detected::Nothing,
            id => Detected::Unknown(id),
        })
    }

    /// A register of the hardware monitor block, which is read through a bank (the high byte of `reg`) and an index.
    fn read(&self, io: &mut dyn Io, reg: u16) -> Result<u8, String> {
        io.port_out(self.base + 5, 0x4E)?;
        io.port_out(self.base + 6, (reg >> 8) as u8)?;
        io.port_out(self.base + 5, (reg & 0xFF) as u8)?;
        io.port_in(self.base + 6)
    }

    fn write(&self, io: &mut dyn Io, reg: u16, value: u8) -> Result<(), String> {
        io.port_out(self.base + 5, 0x4E)?;
        io.port_out(self.base + 6, (reg >> 8) as u8)?;
        io.port_out(self.base + 5, (reg & 0xFF) as u8)?;
        io.port_out(self.base + 6, value)
    }

    /// Whether the maker's number can be read at the block's address. The NCT6701D does not always have it, and is taken at its word.
    fn answers(&self, io: &mut dyn Io) -> Result<bool, String> {
        let (high, low) = match self.chip {
            Chip::Nct6701D => return Ok(true),
            Chip::Nct6106D => (0x80FE, 0x00FE),
            _ => (0x804F, 0x004F),
        };
        Ok((self.read(io, high)?, self.read(io, low)?) == (0x5C, 0xA3))
    }

    /// The chip hides its monitor again when the PC wakes from sleep: opened again when it no longer answers.
    fn wake(&self, io: &mut dyn Io) -> Result<(), String> {
        if self.chip.can_lock() && !self.answers(io)? {
            config_mode(io, self.port, unlock)?;
        }
        Ok(())
    }

    /// The headers as ASUS names them on its boards with an NCT6701D (checked on the ProArt X870E-CREATOR). A board that could not be named is taken for one.
    fn is_asus(&self) -> bool {
        self.chip == Chip::Nct6701D && (self.board.trim().is_empty() || self.board.contains("asus"))
    }

    fn header(&self, channel: usize) -> (String, Role) {
        if self.is_asus() {
            return match channel {
                6 => ("AIO Pump".into(), Role::Pump),
                1 => ("CPU Fan".into(), Role::Cpu),
                4 => ("CPU OPT Fan".into(), Role::Cpu),
                0 => ("Chassis Fan 1".into(), Role::Case),
                5 => ("Chassis Fan 4".into(), Role::Case),
                n => (format!("Chassis Fan {n}"), Role::Case),
            };
        }
        match channel {
            1 => ("CPU Fan".into(), Role::Cpu),
            0 => ("Fan header 1".into(), Role::Unknown),
            n => (format!("Fan header {n}"), Role::Unknown),
        }
    }

    /// Every fan channel, in the order to show them: a stopped fan is there with 0 RPM.
    pub fn fans(&self, io: &mut dyn Io) -> Result<Vec<FanReading>, String> {
        match self.chip {
            Chip::Ec(_) => return ec::fans(self, io),
            Chip::Ite(m) => return ite::fans(self, m, io),
            Chip::Fintek(m) => return fintek::fans(self, m, io),
            _ => self.wake(io)?,
        }
        let (counted, driven) = self.chip.channels();
        let mut readings = Vec::new();
        for (channel, count) in FAN_COUNT.iter().enumerate().take(counted) {
            let reg = self.chip.speed_register(channel).unwrap_or(*count);
            let high = self.read(io, reg)? as u32;
            let low = self.read(io, reg + 1)? as u32;
            let rpm = if self.chip.speed_register(channel).is_some() {
                // the slowest speed the counter can hold is what a stopped fan reads as
                let slowest = if self.chip == Chip::Nct6775F { 20 } else { 164 };
                let rpm = (high << 8) | low;
                Some(if rpm > slowest && rpm != 0xFFFF { rpm } else { 0 })
            } else {
                rpm_from_count((high << 5) | (low & 0x1F))
            };
            let drivable = channel < driven;
            let percent = if drivable {
                self.read(io, self.chip.drive_registers(channel).2).ok().map(percent_of)
            } else {
                None
            };
            let (name, role) = self.header(channel);
            readings.push(FanReading {
                channel,
                name,
                role,
                rpm,
                percent,
                drivable,
            });
        }
        let asus = self.is_asus();
        readings.sort_by_key(|r| match (r.channel, asus) {
            (1, _) => 0,
            (4, true) => 1,
            (n, _) => n + 2,
        });
        Ok(readings)
    }

    /// The temperatures. A reading outside what a sensor can believably say is a socket with nothing on it.
    pub fn temperatures(&self, io: &mut dyn Io) -> Result<Vec<Reading>, String> {
        let mut out = Vec::new();
        let (table, halves) = match self.chip {
            Chip::Ec(_) => return ec::temperatures(self, io),
            Chip::Ite(_) => return ite::temperatures(self, io),
            Chip::Fintek(_) => return fintek::temperatures(self, io),
            // what their sensors are on is chosen by the board, and not said
            Chip::Nct6106D | Chip::Nct6775F | Chip::Nct6776F => return Ok(out),
            Chip::Nct6779D | Chip::Nct6791D | Chip::Nct6792D | Chip::Nct6793D | Chip::Nct6795D => (TEMPS_WHOLE, false),
            _ => (TEMPS, true),
        };
        for (id, name, reg) in table {
            let whole = self.read(io, reg)? as i8;
            let half = halves && self.read(io, reg + 1)? & 0x80 != 0;
            let t = whole as f32 + if half { 0.5 } else { 0.0 };
            if (1.0..=125.0).contains(&t) {
                out.push((id, name, t));
            }
        }
        Ok(out)
    }

    /// The voltages. A register that reads zero has nothing on it.
    pub fn voltages(&self, io: &mut dyn Io) -> Result<Vec<Reading>, String> {
        let mut out = Vec::new();
        if matches!(
            self.chip,
            Chip::Ec(_) | Chip::Ite(_) | Chip::Fintek(_) | Chip::Nct6106D | Chip::Nct6775F | Chip::Nct6776F
        ) {
            return Ok(out);
        }
        for (id, name, reg, divider) in VOLTS {
            let raw = self.read(io, reg)?;
            if raw > 0 {
                out.push((id, name, raw as f32 * 0.008 * divider));
            }
        }
        Ok(out)
    }

    /// Whether Nordath Control has driven the fans of this chip on a real board.
    pub fn tested(&self) -> bool {
        self.chip == Chip::Nct6701D
    }

    /// Whether Nordath Control knows how to drive the fans of this chip.
    pub fn can_drive(&self) -> bool {
        match self.chip {
            Chip::Ec(m) => m.can_drive(),
            Chip::Ite(m) => ite::can_drive(m),
            Chip::Fintek(m) => fintek::can_drive(m),
            _ => true,
        }
    }

    /// Drives a channel at `percent`, or gives it back to the chip (`None`). The first time, the channel's own setting is remembered, and it is forgotten only
    /// once it was put back. The output is read back: a chip that ignores the write (a board that locks it) is an error, not a silent failure.
    pub fn set_fan(&self, io: &mut dyn Io, channel: usize, percent: Option<u8>) -> Result<(), String> {
        if !self.can_drive() {
            return Err(format!("Nordath Control cannot drive the fans of the {} yet.", self.chip.name()));
        }
        match self.chip {
            Chip::Ec(_) => return ec::set_fan(self, io, channel, percent),
            Chip::Ite(m) => return ite::set_fan(self, m, io, channel, percent),
            Chip::Fintek(m) => return fintek::set_fan(self, m, io, channel, percent),
            _ => {}
        }
        if channel >= self.chip.channels().1 {
            return Err("No such fan channel.".into());
        }
        let (mode_reg, output_reg, _) = self.chip.drive_registers(channel);
        let mut saved = self.saved.lock().unwrap();
        match (percent, saved[channel]) {
            (Some(p), before) => {
                self.wake(io)?;
                if before.is_none() {
                    saved[channel] = Some(Saved {
                        mode: self.read(io, mode_reg)?,
                        output: self.read(io, output_reg)?,
                        on: true,
                    });
                }
                let out = output_of(p);
                self.write(io, mode_reg, 0)?;
                self.write(io, output_reg, out)?;
                kept(self.read(io, output_reg)?, out, channel)?;
            }
            (None, Some(was)) => {
                self.wake(io)?;
                // a header that was already manual before Nordath Control keeps no more than it had, but never a near stop
                let output = if was.mode == 0 { was.output.max(GIVE_BACK_MIN) } else { was.output };
                self.write(io, mode_reg, was.mode)?;
                self.write(io, output_reg, output)?;
                saved[channel] = None;
            }
            (None, None) => {}
        }
        Ok(())
    }

    /// Gives every channel Nordath Control has driven back to the chip.
    pub fn give_back_all(&self, io: &mut dyn Io) {
        for channel in 0..CHANNELS {
            if self.saved.lock().unwrap()[channel].is_some() {
                let _ = self.set_fan(io, channel, None);
            }
        }
    }
}

/// An error when the chip did not keep the output it was asked for.
pub(super) fn kept(back: u8, asked: u8, channel: usize) -> Result<(), String> {
    if back == asked {
        return Ok(());
    }
    Err(format!(
        "The motherboard ignored the speed asked of fan {} (it kept {back} of 255).",
        channel + 1
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    /// How the made-up chip opens its configuration space and lays out its registers.
    #[derive(Clone, Copy, PartialEq)]
    enum Kind {
        Banked,
        Controller,
        Ite,
        Fintek,
    }

    /// A chip on a board: its configuration space, its ports and its registers.
    struct Fake {
        kind: Kind,
        port: u16,
        base: u16,
        config: HashMap<u8, u8>,
        regs: HashMap<u16, u8>,
        bank: u8,
        index: u8,
        in_config: bool,
        keys: Vec<u8>,
        config_index: u8,
        bank_next: bool,
        page_next: bool,
        /// The registers written, in order.
        writes: Vec<(u16, u8)>,
        /// Registers that ignore writes.
        stuck: Vec<u16>,
        /// The controller never lets its fans be changed.
        deaf: bool,
        slept: u32,
    }

    impl Fake {
        fn at(kind: Kind, port: u16, id: u8, rev: u8) -> Fake {
            let config = HashMap::from([(0x20, id), (0x21, rev), (0x30, 1), (0x60, 0x0A), (0x61, 0x20)]);
            let regs = match kind {
                Kind::Banked => HashMap::from([(0x804F, 0x5C), (0x004F, 0xA3)]),
                Kind::Controller => HashMap::from([(0x180, 0x80), (0xCF8, 0x40)]),
                Kind::Ite => HashMap::from([(0x58, 0x90)]),
                Kind::Fintek => HashMap::new(),
            };
            Fake {
                kind,
                port,
                base: 0xA20,
                config,
                regs,
                bank: 0,
                index: 0,
                in_config: false,
                keys: Vec::new(),
                config_index: 0,
                bank_next: false,
                page_next: false,
                writes: Vec::new(),
                stuck: Vec::new(),
                deaf: false,
                slept: 0,
            }
        }

        fn board(id: u8, rev: u8) -> Fake {
            Fake::at(Kind::Banked, 0x2E, id, rev)
        }

        fn ite(id: u16) -> Fake {
            Fake::at(Kind::Ite, 0x2E, (id >> 8) as u8, id as u8)
        }

        fn msi() -> Fake {
            Fake::at(Kind::Controller, 0x2E, 0xD5, 0x92)
        }

        fn find(&mut self, board: &str) -> Result<Option<SuperIo>, String> {
            let port = self.port;
            let found = SuperIo::detect(self, port, board)?;
            assert!(!self.in_config, "left in configuration mode");
            Ok(match found {
                Detected::Chip(c) => Some(*c),
                _ => None,
            })
        }

        fn chip(&mut self, board: &str) -> SuperIo {
            self.find(board).unwrap().unwrap()
        }

        fn reg(&self, at: u16) -> u8 {
            *self.regs.get(&at).unwrap_or(&0)
        }

        fn store(&mut self, at: u16, value: u8) {
            self.writes.push((at, value));
            if self.kind == Kind::Controller && at == 0xA01 && !self.deaf {
                // asked: opened; done: checked and closed
                let status = if value & 0x80 != 0 { 0x08 } else { 0x40 | 0x20 };
                self.regs.insert(0xCF8, status);
                return;
            }
            if self.kind == Kind::Controller && matches!(at, 0xA00 | 0x80F | 0xA28..=0xA2F | 0x260..=0x265 | 0x8E9) {
                assert_eq!(self.reg(0xCF8) & 0x48, 0x08, "{at:#x} written while the chip was at work");
            }
            if !self.stuck.contains(&at) {
                self.regs.insert(at, value);
            }
        }
    }

    impl Io for Fake {
        fn port_in(&mut self, port: u16) -> Result<u8, String> {
            assert_eq!(port, self.base + 6, "only the data port is read");
            let bank = if matches!(self.kind, Kind::Ite | Kind::Fintek) {
                0
            } else {
                self.bank as u16
            };
            if self.kind == Kind::Banked && self.config.get(&0x28).is_some_and(|l| l & 0x10 != 0) {
                return Ok(0xFF);
            }
            Ok(self.reg((bank << 8) | self.index as u16))
        }
        fn port_out(&mut self, port: u16, value: u8) -> Result<(), String> {
            if port == self.port {
                if self.in_config && value == EXIT_KEY && self.kind != Kind::Ite {
                    self.in_config = false;
                    self.keys.clear();
                    return Ok(());
                }
                self.keys.push(value);
                let key: &[u8] = match (self.kind, port) {
                    (Kind::Ite, 0x4E) => &[0x87, 0x01, 0x55, 0xAA],
                    (Kind::Ite, _) => &[0x87, 0x01, 0x55, 0x55],
                    _ => &[0x87, 0x87],
                };
                if self.keys.ends_with(key) {
                    self.in_config = true;
                }
                return Ok(());
            }
            let offset = port.checked_sub(self.base).unwrap_or(99);
            match (self.kind, offset) {
                (Kind::Banked, 5) if value == 0x4E => self.bank_next = true,
                (Kind::Banked, 6) if self.bank_next => {
                    self.bank = value;
                    self.bank_next = false;
                }
                (Kind::Controller, 4) if self.page_next => {
                    self.bank = value;
                    self.page_next = false;
                }
                (Kind::Controller, 4) => {
                    assert_eq!(value, 0xFF);
                    self.page_next = true;
                }
                (_, 5) => self.index = value,
                (_, 6) => {
                    let bank = if matches!(self.kind, Kind::Ite | Kind::Fintek) {
                        0
                    } else {
                        self.bank as u16
                    };
                    self.store((bank << 8) | self.index as u16, value);
                }
                _ => panic!("write to {port:#x}"),
            }
            Ok(())
        }
        fn config_in(&mut self, reg: u8) -> Result<u8, String> {
            // a chip that was not opened leaves the bus alone
            if !self.in_config {
                return Ok(0xFF);
            }
            self.config_index = reg;
            Ok(*self.config.get(&reg).unwrap_or(&0))
        }
        fn config_out(&mut self, reg: u8, value: u8) -> Result<(), String> {
            assert!(self.in_config);
            if self.kind == Kind::Ite && reg == 0x02 {
                self.in_config = false;
                self.keys.clear();
                return Ok(());
            }
            self.config.insert(reg, value);
            Ok(())
        }
        fn find_ports(&mut self) -> Result<(), String> {
            assert!(self.in_config);
            Ok(())
        }
        fn sleep(&mut self, _d: Duration) {
            self.slept += 1;
        }
    }

    const PROART: &str = "ASUSTeK COMPUTER INC. ProArt X870E-CREATOR WIFI";

    #[test]
    fn a_known_chip_is_found_and_left_alone() {
        let mut io = Fake::board(0xD8, 0x02);
        let before = io.config.clone();
        let chip = io.chip("");
        assert_eq!((chip.chip, chip.base), (Chip::Nct6799D, 0xA20));
        assert_eq!(io.config.remove(&0x07), Some(0x0B));
        // only the device choice was written: no lock to clear, no fan touched
        assert_eq!(io.config, before);
        assert!(io.writes.is_empty());
    }

    #[test]
    fn the_steppings_of_a_chip_are_that_chip() {
        for (id, rev, chip) in [
            (0xC3, 0x33, Chip::Nct6776F),
            (0xC5, 0x62, Chip::Nct6779D),
            (0xC8, 0x03, Chip::Nct6791D),
            (0xC9, 0x11, Chip::Nct6792D),
            (0xD1, 0x21, Chip::Nct6793D),
            (0xD3, 0x52, Chip::Nct6795D),
            (0xD4, 0x23, Chip::Nct6796D),
            (0xD4, 0x2A, Chip::Nct6796D),
            (0xD4, 0x2B, Chip::Nct6798D),
            (0xD4, 0x51, Chip::Nct6797D),
            (0xD8, 0x02, Chip::Nct6799D),
            (0xD8, 0x06, Chip::Nct6701D),
            (0xD5, 0x92, Chip::Ec(ec::Model::Nct6687D)),
        ] {
            assert_eq!(Chip::from_ids(id, rev), Some(chip));
        }
        assert_eq!(Chip::from_ids(0xFF, 0xFF), None);
    }

    #[test]
    fn a_monitor_that_is_locked_or_off_is_opened() {
        let mut io = Fake::board(0xD8, 0x02);
        io.config.insert(0x28, 0x1F);
        io.config.insert(0x30, 0);
        let chip = io.chip("");
        assert_eq!((io.config[&0x28], io.config[&0x30]), (0x0F, 1));
        // the PC slept, and the chip hid its monitor again
        io.config.insert(0x28, 0x1F);
        assert_eq!(chip.fans(&mut io).unwrap()[0].rpm, None);
        assert_eq!(io.config[&0x28], 0x0F);
        assert!(!io.in_config);
    }

    #[test]
    fn an_unknown_chip_is_named_by_its_number_and_left_alone() {
        let mut io = Fake::board(0x55, 0x01);
        let before = io.config.clone();
        assert!(matches!(SuperIo::detect(&mut io, 0x2E, ""), Ok(Detected::Unknown(0x5501))));
        assert!(io.config == before && io.writes.is_empty());
        let mut none = Fake::board(0xFF, 0xFF);
        assert!(matches!(SuperIo::detect(&mut none, 0x2E, ""), Ok(Detected::Nothing)));
    }

    #[test]
    fn an_address_that_is_not_one_is_refused_and_spare_bits_are_dropped() {
        let mut io = Fake::board(0xD8, 0x02);
        io.config.insert(0x60, 0x00);
        io.config.insert(0x61, 0x05);
        assert!(io.find("").is_err());
        let mut io = Fake::board(0xD8, 0x02);
        io.config.insert(0x61, 0x27);
        assert_eq!(io.chip("").base, 0xA20);
        // nothing answers there: no fans are made up
        let mut io = Fake::board(0xD8, 0x02);
        io.regs.clear();
        assert!(io.find("").is_err());
    }

    #[test]
    fn a_chip_at_the_second_port_is_found_there() {
        let mut io = Fake::at(Kind::Banked, 0x4E, 0xD4, 0x2B);
        assert_eq!(io.chip("").port, 0x4E);
        let mut io = Fake::at(Kind::Ite, 0x4E, 0x87, 0x33);
        let chip = io.chip("Gigabyte Technology Co., Ltd. X570 AORUS MASTER");
        assert_eq!(chip.chip.name(), "IT8792E");
        // Gigabyte's own controller drives that one
        assert!(!chip.can_drive() && chip.fans(&mut io).unwrap().iter().all(|f| !f.drivable));
        assert!(chip.set_fan(&mut io, 0, Some(50)).is_err() && io.writes.is_empty());
    }

    fn fintek(id: u16) -> Fake {
        let mut io = Fake::at(Kind::Fintek, 0x4E, (id >> 8) as u8, id as u8);
        io.config.extend([(0x23, 0x19), (0x24, 0x34)]);
        io.regs.extend([
            (0xA0, 0x03),
            (0xA1, 0xE8),
            (0xA3, 128),
            (0xB0, 0x0F),
            (0xB1, 0xFF),
            (0x96, 0b01),
            (0x9F, 0x8A),
            (0x72, 45),
            (0x74, 0x7F),
        ]);
        io
    }

    #[test]
    fn a_fintek_chip_is_read_driven_and_given_back() {
        let mut io = fintek(0x0541);
        let chip = io.chip("");
        assert_eq!((chip.chip.name(), io.config[&0x07], chip.tested()), ("F71882", 4, false));
        let fans = chip.fans(&mut io).unwrap();
        assert_eq!((fans.len(), fans[0].rpm, fans[0].percent), (4, Some(1500), Some(50)));
        assert_eq!((fans[1].rpm, fans[2].rpm), (Some(0), None));
        assert_eq!(chip.temperatures(&mut io).unwrap(), vec![("t1", "Sensor 1", 45.0)]);
        assert!(io.writes.is_empty());
        chip.set_fan(&mut io, 0, Some(100)).unwrap();
        chip.set_fan(&mut io, 0, Some(40)).unwrap();
        assert_eq!((io.reg(0x96), io.reg(0xA3), io.reg(0x9F)), (0b11, 102, 0x0A));
        // the second fan is taken while the first is, and given back after it
        chip.set_fan(&mut io, 1, Some(60)).unwrap();
        assert_eq!(io.reg(0x96), 0b1111);
        chip.give_back_all(&mut io);
        assert_eq!((io.reg(0x96), io.reg(0xA3)), (0b01, 128));
    }

    #[test]
    fn a_fintek_chip_that_is_only_read_or_of_another_maker_is_not_driven() {
        let mut io = fintek(0x0601);
        let chip = io.chip("");
        assert!(!chip.can_drive() && chip.set_fan(&mut io, 0, Some(50)).is_err() && io.writes.is_empty());
        let mut io = fintek(0x0541);
        io.config.insert(0x23, 0x55);
        assert!(io.find("").unwrap().is_none() && io.writes.is_empty());
        let mut io = fintek(0x0541);
        io.stuck.push(0xA3);
        assert!(io.chip("").set_fan(&mut io, 0, Some(90)).is_err());
    }

    #[test]
    fn counts_become_speeds() {
        assert_eq!(rpm_from_count(0x1FFF), Some(0));
        assert_eq!(rpm_from_count(0x10), None);
        assert_eq!(rpm_from_count(1350), Some(1000));
    }

    fn turning(io: &mut Fake, at: u16, count: u32) {
        io.regs.insert(at, (count >> 5) as u8);
        io.regs.insert(at + 1, (count & 0x1F) as u8);
    }

    #[test]
    fn fans_and_temperatures_are_read_through_banks() {
        let mut io = Fake::board(0xD8, 0x06);
        turning(&mut io, 0x4B2, 1350);
        turning(&mut io, 0x4BA, 0x1FFF);
        io.regs.insert(0x003, 128);
        // the board's temperature 31.5 and a socket that says nothing
        io.regs.insert(0x077, 31);
        io.regs.insert(0x078, 0x80);
        let chip = io.chip(PROART);
        let fans = chip.fans(&mut io).unwrap();
        let names: Vec<&str> = fans.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "CPU Fan",
                "CPU OPT Fan",
                "Chassis Fan 1",
                "Chassis Fan 2",
                "Chassis Fan 3",
                "Chassis Fan 4",
                "AIO Pump"
            ]
        );
        assert_eq!((fans[0].rpm, fans[0].percent), (Some(1000), Some(50)));
        assert_eq!((fans[5].channel, fans[5].rpm), (5, Some(0)));
        assert_eq!((fans[6].role, fans[6].role.floor()), (Role::Pump, 60));
        assert_eq!(chip.temperatures(&mut io).unwrap(), vec![("sys", "Motherboard", 31.5)]);
    }

    #[test]
    fn a_header_the_board_does_not_name_is_not_called_a_case_fan() {
        let mut io = Fake::board(0xD4, 0x2B);
        let fans = io.chip("ASRock B550M Steel Legend").fans(&mut io).unwrap();
        assert_eq!((fans[0].channel, fans[0].name.as_str()), (1, "CPU Fan"));
        assert!(fans[1..].iter().all(|f| f.role == Role::Unknown && f.role.floor() == 30));
        let mut names: Vec<String> = fans.iter().map(|f| f.name.clone()).collect();
        names.dedup();
        assert_eq!(names.len(), 7);
    }

    #[test]
    fn the_older_chips_give_the_speed_itself() {
        let mut io = Fake::board(0xC3, 0x33);
        io.regs.insert(0x658, 0x04);
        io.regs.insert(0x659, 0xB0);
        let chip = io.chip("");
        let fans = chip.fans(&mut io).unwrap();
        assert_eq!((fans.len(), fans[0].rpm, fans[1].rpm), (5, Some(1200), Some(0)));
        assert_eq!(fans.iter().filter(|f| f.drivable).count(), 3);
        assert!(chip.set_fan(&mut io, 4, Some(50)).is_err());
    }

    #[test]
    fn voltages_are_eight_millivolts_a_step_times_the_boards_divider() {
        let mut io = Fake::board(0xD8, 0x02);
        // the core: 133 steps; the 3.3 V rail is halved by the board: 210 steps; the others have nothing on them
        io.regs.insert(0x480, 133);
        io.regs.insert(0x483, 210);
        let v = io.chip("").voltages(&mut io).unwrap();
        assert_eq!((v.len(), v[0].0), (2, "vcore"));
        assert!((v[0].2 - 1.064).abs() < 1e-4 && (v[1].2 - 3.36).abs() < 1e-4);
    }

    #[test]
    fn a_fan_is_driven_in_manual_mode_and_given_back_as_it_was() {
        for (id, rev) in [(0xD8, 0x06), (0xD4, 0x2B), (0xC5, 0x62), (0xC3, 0x33)] {
            let mut io = Fake::board(id, rev);
            // channel 1 was on the chip's own curve (mode 5), at 40/255
            io.regs.insert(0x202, 5);
            io.regs.insert(0x209, 40);
            let chip = io.chip("");
            chip.set_fan(&mut io, 1, Some(50)).unwrap();
            assert_eq!((io.reg(0x202), io.reg(0x209)), (0, 127));
            // asked again, the first setting is still the one remembered
            chip.set_fan(&mut io, 1, Some(100)).unwrap();
            assert_eq!(io.reg(0x209), 255);
            chip.give_back_all(&mut io);
            assert_eq!((io.reg(0x202), io.reg(0x209)), (5, 40));
            // nothing was written to a channel that was not asked for
            assert!(io.writes.iter().all(|(at, _)| *at == 0x202 || *at == 0x209));
            // giving back what was never taken writes nothing
            let before = io.writes.len();
            chip.set_fan(&mut io, 2, None).unwrap();
            chip.give_back_all(&mut io);
            assert_eq!(io.writes.len(), before);
        }
    }

    #[test]
    fn a_header_left_in_manual_mode_is_not_given_back_near_a_stop() {
        let mut io = Fake::board(0xD8, 0x06);
        io.regs.insert(0x102, 0);
        io.regs.insert(0x109, 20);
        let chip = io.chip("");
        chip.set_fan(&mut io, 0, Some(70)).unwrap();
        chip.give_back_all(&mut io);
        assert_eq!(io.reg(0x109), GIVE_BACK_MIN);
    }

    #[test]
    fn a_chip_that_ignores_the_write_is_an_error() {
        let mut io = Fake::board(0xD8, 0x06);
        io.stuck.push(0x209);
        assert!(io.chip("").set_fan(&mut io, 1, Some(60)).is_err());
        let mut io = Fake::ite(0x8688);
        io.stuck.push(0x63);
        assert!(io.chip("").set_fan(&mut io, 0, Some(60)).is_err());
        let mut io = Fake::msi();
        io.stuck.push(0xA28);
        assert!(io.chip("").set_fan(&mut io, 0, Some(60)).is_err());
    }

    #[test]
    fn only_the_chip_driven_on_a_real_board_counts_as_tested() {
        assert!(Fake::board(0xD8, 0x06).chip("").tested());
        for mut io in [Fake::board(0xD8, 0x02), Fake::ite(0x8689), Fake::msi()] {
            let chip = io.chip("");
            assert!(!chip.tested() && chip.can_drive());
        }
    }

    #[test]
    fn an_ite_chip_is_read_and_driven() {
        let mut io = Fake::ite(0x8688);
        // fan 1 at 1200 rpm on its own curve, fan 2 stopped, fan 3 by hand at half, the fourth used, the last two not on this board
        io.regs.insert(0x0C, 0x10);
        for (at, v) in [(0x0D, 0x32), (0x18, 0x02), (0x0E, 0xFF), (0x19, 0xFF), (0x0F, 0xA3), (0x1A, 0x02)] {
            io.regs.insert(at, v);
        }
        for (at, v) in [
            (0x15, 0x82),
            (0x63, 60),
            (0x16, 0x80),
            (0x17, 0x02),
            (0x73, 128),
            (0x13, 0x02),
            (0x29, 38),
            (0x2A, 0x80),
        ] {
            io.regs.insert(at, v);
        }
        let chip = io.chip("Gigabyte Technology Co., Ltd. B550 AORUS ELITE");
        let fans = chip.fans(&mut io).unwrap();
        assert_eq!(fans.len(), 4);
        assert_eq!((fans[0].name.as_str(), fans[0].rpm, fans[0].percent), ("CPU Fan", Some(1201), None));
        assert_eq!((fans[1].rpm, fans[2].rpm, fans[2].percent), (Some(0), Some(1000), Some(50)));
        assert_eq!(chip.temperatures(&mut io).unwrap(), vec![("t1", "Motherboard sensor 1", 38.0)]);
        chip.set_fan(&mut io, 0, Some(50)).unwrap();
        assert_eq!((io.reg(0x15), io.reg(0x63), io.reg(0x13)), (0x02, 127, 0x03));
        assert_eq!(chip.fans(&mut io).unwrap()[0].percent, Some(50));
        chip.give_back_all(&mut io);
        assert_eq!((io.reg(0x15), io.reg(0x63), io.reg(0x13)), (0x82, 60, 0x02));
    }

    #[test]
    fn an_older_ite_chip_has_its_output_in_the_control_register() {
        let mut io = Fake::ite(0x8718);
        io.regs.insert(0x16, 0x81);
        io.regs.insert(0x13, 0x07);
        let chip = io.chip("");
        chip.set_fan(&mut io, 1, Some(100)).unwrap();
        assert_eq!((io.reg(0x16), chip.fans(&mut io).unwrap()[1].percent), (127, Some(100)));
        chip.give_back_all(&mut io);
        assert_eq!((io.reg(0x16), io.reg(0x13)), (0x81, 0x07));
    }

    #[test]
    fn an_msi_controller_is_read_and_driven_only_while_it_waits() {
        let mut io = Fake::msi();
        for (at, v) in [
            (0x140, 0x04),
            (0x141, 0xB0),
            (0x146, 0x03),
            (0x147, 0xE8),
            (0x160, 128),
            (0xA00, 0x08),
            (0xA28, 30),
        ] {
            io.regs.insert(at, v);
        }
        io.regs.insert(0x100, 45);
        io.regs.insert(0x101, 0x80);
        let chip = io.chip("Micro-Star International Co., Ltd. MAG B650 TOMAHAWK WIFI");
        let fans = chip.fans(&mut io).unwrap();
        // the processor's, the pump's, and the one other that turns
        assert_eq!(
            fans.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(),
            ["CPU Fan", "Pump Fan", "System Fan 2"]
        );
        assert_eq!((fans[0].rpm, fans[0].percent, fans[1].role), (Some(1200), Some(50), Role::Pump));
        // one that stops stays on the list
        io.regs.insert(0x146, 0);
        io.regs.insert(0x147, 0);
        assert_eq!(chip.fans(&mut io).unwrap()[2].rpm, Some(0));
        assert_eq!(chip.temperatures(&mut io).unwrap(), vec![("cpu", "CPU socket", 45.5)]);
        chip.set_fan(&mut io, 0, Some(50)).unwrap();
        assert_eq!((io.reg(0xA00), io.reg(0xA28), io.reg(0xCF8) & 0x40), (0x09, 127, 0x40));
        // the same speed again asks nothing of the chip
        let before = io.writes.len();
        chip.set_fan(&mut io, 0, Some(50)).unwrap();
        assert_eq!(io.writes.len(), before);
        chip.give_back_all(&mut io);
        assert_eq!((io.reg(0xA00), io.reg(0xA28)), (0x08, 30));
    }

    #[test]
    fn the_newer_msi_boards_have_their_system_fans_elsewhere() {
        let mut io = Fake::msi();
        io.regs.insert(0x15E, 0x03);
        io.regs.insert(0xE05, 255);
        let chip = io.chip("Micro-Star International Co., Ltd. MAG X870 TOMAHAWK WIFI");
        let fan = chip.fans(&mut io).unwrap().pop().unwrap();
        assert_eq!((fan.name.as_str(), fan.rpm, fan.percent), ("System Fan 1", Some(768), Some(100)));
        chip.set_fan(&mut io, fan.channel, Some(100)).unwrap();
        assert_eq!((io.reg(0x80F), io.reg(0x265)), (0x80, 255));
        chip.give_back_all(&mut io);
        assert_eq!((io.reg(0x80F), io.reg(0x265)), (0, 0));
    }

    #[test]
    fn a_controller_that_never_opens_is_an_error_and_nothing_is_written() {
        let mut io = Fake::msi();
        io.deaf = true;
        let chip = io.chip("");
        assert!(chip.set_fan(&mut io, 0, Some(50)).is_err());
        assert!(io.slept >= 1000 && io.writes.iter().all(|(at, _)| *at == 0xA01));
    }
}
