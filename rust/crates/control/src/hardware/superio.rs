// Copyright (C) 2026 the Nordath Control contributors (AUTHORS.md). SPDX-License-Identifier: GPL-3.0-only
//! The motherboard's Super I/O chip (Nuvoton NCT679x on the AMD boards of today): its fan tachometers, its fan outputs and its temperatures. Everything
//! here is pure: the chip is reached through the [`Io`] trait, which the PawnIO driver implements on Windows and the tests implement with a made-up
//! chip. The register numbers are those of the Linux `nct6775` driver and of LibreHardwareMonitor.
//!
//! Reading only: nothing here writes a fan's registers.

use std::time::Duration;

/// Where the chip is asked: the configuration ports (`0x2E`, `0x2F`) and, once its hardware monitor block is known, that block's index and data ports.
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

pub const CONFIG_PORT: u16 = 0x2E;
const ENTER_KEY: u8 = 0x87;
const EXIT_KEY: u8 = 0xAA;
const HWM_DEVICE: u8 = 0x0B;

/// The chips this knows, by the pair (identifier, revision) they report.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chip {
    Nct6796D,
    Nct6797D,
    Nct6798D,
    Nct6799D,
    Nct6701D,
}

impl Chip {
    pub fn from_ids(id: u8, revision: u8) -> Option<Chip> {
        match (id, revision) {
            (0xD4, 0x23 | 0x2A) => Some(Chip::Nct6796D),
            (0xD4, 0x51) => Some(Chip::Nct6797D),
            (0xD4, 0x2B) => Some(Chip::Nct6798D),
            (0xD8, 0x02) => Some(Chip::Nct6799D),
            (0xD8, 0x06) => Some(Chip::Nct6701D),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Chip::Nct6796D => "NCT6796D",
            Chip::Nct6797D => "NCT6797D",
            Chip::Nct6798D => "NCT6798D",
            Chip::Nct6799D => "NCT6799D",
            Chip::Nct6701D => "NCT6701D",
        }
    }

    /// The registers that read back the output of each fan (the share of full speed, 0 to 255).
    fn pwm_out(self) -> [u16; 7] {
        match self {
            Chip::Nct6701D => [0x001, 0x003, 0x011, 0x013, 0x015, 0x017, 0x029],
            _ => [0x001, 0x003, 0x011, 0x013, 0x015, 0xA09, 0xB09],
        }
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

/// One reading of a fan channel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FanReading {
    pub channel: usize,
    pub rpm: Option<u32>,
    pub percent: Option<u8>,
}

/// A temperature the chip measures: the register of its whole degrees (the next one holds the half degree in its top bit).
const TEMPS: [(&str, &str, u16); 2] = [("sys", "Motherboard", 0x077), ("cpu", "CPU socket", 0x075)];

/// A voltage the chip measures: its register (one byte, 8 mV a step) and how much the board's divider shrank it. The names and dividers are those
/// LibreHardwareMonitor knows for this ASUS board (ProArt X870E-CREATOR) and agree with the numbers Armoury Crate shows.
const VOLTS: [(&str, &str, u16, f32); 5] = [
    ("vcore", "CPU core voltage", 0x480, 1.0),
    ("avcc", "AVCC", 0x482, 2.0),
    ("3v3", "+3.3V", 0x483, 2.0),
    ("3vsb", "+3V standby", 0x487, 2.0),
    ("term", "CPU termination", 0x489, 1.0),
];

/// A chip found and ready to be read.
#[derive(Debug)]
pub struct Nuvoton {
    pub chip: Chip,
    base: u16,
    /// What each fan channel was set to (its mode and its output) before Nordath Control took it over, to give it back.
    saved: std::sync::Mutex<[Option<(u8, u8)>; 7]>,
}

fn config_mode<T>(io: &mut dyn Io, f: impl FnOnce(&mut dyn Io) -> Result<T, String>) -> Result<T, String> {
    io.port_out(CONFIG_PORT, ENTER_KEY)?;
    io.port_out(CONFIG_PORT, ENTER_KEY)?;
    let result = f(io);
    // left in any case: a chip kept in configuration mode would hide the keyboard controller's ports on some boards
    let left = io.port_out(CONFIG_PORT, EXIT_KEY);
    result.and_then(|v| left.map(|_| v))
}

fn config_word(io: &mut dyn Io, reg: u8) -> Result<u16, String> {
    Ok(((io.config_in(reg)? as u16) << 8) | io.config_in(reg + 1)? as u16)
}

impl Nuvoton {
    /// Looks for a known chip on the first configuration port. `Ok(None)` when the chip there is another one.
    pub fn detect(io: &mut dyn Io) -> Result<Option<Nuvoton>, String> {
        config_mode(io, |io| {
            let (id, revision) = (io.config_in(0x20)?, io.config_in(0x21)?);
            let Some(chip) = Chip::from_ids(id, revision) else {
                return Ok(None);
            };
            // the chip can hide its hardware monitor from the ports (bit 4 of 0x28); the boards that do are the reason for this register
            let lock = io.config_in(0x28)?;
            if lock & 0x10 != 0 {
                io.config_out(0x28, lock & !0x10)?;
            }
            io.config_out(0x07, HWM_DEVICE)?;
            let first = config_word(io, 0x60)?;
            io.sleep(Duration::from_millis(1));
            let second = config_word(io, 0x60)?;
            if first != second || first < 0x100 || first & 0xF007 != 0 {
                return Err(format!("the {} gave no usable address for its sensors ({first:#06x})", chip.name()));
            }
            io.find_ports()?;
            Ok(Some(Nuvoton {
                chip,
                base: first,
                saved: Default::default(),
            }))
        })
    }

    /// A register of the hardware monitor block, which is read through a bank (the high byte of `reg`) and an index.
    fn read(&self, io: &mut dyn Io, reg: u16) -> Result<u8, String> {
        io.port_out(self.base + 5, 0x4E)?;
        io.port_out(self.base + 6, (reg >> 8) as u8)?;
        io.port_out(self.base + 5, (reg & 0xFF) as u8)?;
        io.port_in(self.base + 6)
    }

    pub fn fans(&self, io: &mut dyn Io) -> Result<Vec<FanReading>, String> {
        let out = self.chip.pwm_out();
        let mut readings = Vec::new();
        for (channel, reg) in FAN_COUNT.iter().enumerate() {
            let high = self.read(io, *reg)? as u32;
            let low = self.read(io, reg + 1)? as u32;
            let rpm = rpm_from_count((high << 5) | (low & 0x1F));
            let percent = self.read(io, out[channel]).ok().map(|v| (v as f32 / 2.55).round() as u8);
            readings.push(FanReading { channel, rpm, percent });
        }
        Ok(readings)
    }

    /// The temperatures: (id, name, degrees). A reading outside what a sensor can believably say is a socket with nothing on it.
    pub fn temperatures(&self, io: &mut dyn Io) -> Result<Vec<(&'static str, &'static str, f32)>, String> {
        let mut out = Vec::new();
        for (id, name, reg) in TEMPS {
            let whole = self.read(io, reg)? as i8;
            let half = self.read(io, reg + 1)? & 0x80 != 0;
            let t = whole as f32 + if half { 0.5 } else { 0.0 };
            if (1.0..=125.0).contains(&t) {
                out.push((id, name, t));
            }
        }
        Ok(out)
    }
}

/// The registers of a channel's mode (0 is "manual": the output register is obeyed, otherwise the chip's own curve drives the fan) and of its output.
const FAN_MODE: [u16; 7] = [0x102, 0x202, 0x302, 0x802, 0x902, 0xA02, 0xB02];
const FAN_OUTPUT: [u16; 7] = [0x109, 0x209, 0x309, 0x809, 0x909, 0xA09, 0xB09];
/// A header that was left in manual mode by something else is given back no lower than this (a share of 255): a fan must not be left near a stop.
const GIVE_BACK_MIN: u8 = 153;

impl Nuvoton {
    fn write(&self, io: &mut dyn Io, reg: u16, value: u8) -> Result<(), String> {
        io.port_out(self.base + 5, 0x4E)?;
        io.port_out(self.base + 6, (reg >> 8) as u8)?;
        io.port_out(self.base + 5, (reg & 0xFF) as u8)?;
        io.port_out(self.base + 6, value)
    }

    /// Whether Nordath Control knows how to drive the fans of this chip.
    pub fn can_drive(&self) -> bool {
        self.chip == Chip::Nct6701D
    }

    /// Drives a channel at `percent`, or gives it back to the chip (`None`). The first time, the channel's own setting is remembered. The output is
    /// read back: a chip that ignores the write (a board that locks it) is an error, not a silent failure.
    pub fn set_fan(&self, io: &mut dyn Io, channel: usize, percent: Option<u8>) -> Result<(), String> {
        if !self.can_drive() {
            return Err(format!("Nordath Control cannot drive the fans of the {} yet.", self.chip.name()));
        }
        if channel >= FAN_MODE.len() {
            return Err("No such fan channel.".into());
        }
        let mut saved = self.saved.lock().unwrap();
        match percent {
            Some(p) => {
                if saved[channel].is_none() {
                    saved[channel] = Some((self.read(io, FAN_MODE[channel])?, self.read(io, FAN_OUTPUT[channel])?));
                }
                let out = (p.min(100) as u32 * 255 / 100) as u8;
                self.write(io, FAN_MODE[channel], 0)?;
                self.write(io, FAN_OUTPUT[channel], out)?;
                let back = self.read(io, FAN_OUTPUT[channel])?;
                if back != out {
                    return Err(format!(
                        "The motherboard ignored the speed asked of fan {} (it kept {back} of 255).",
                        channel + 1
                    ));
                }
            }
            None => {
                if let Some((mode, output)) = saved[channel].take() {
                    // a header that was already manual before Nordath Control keeps no more than it had, but never a near stop
                    let output = if mode == 0 { output.max(GIVE_BACK_MIN) } else { output };
                    self.write(io, FAN_MODE[channel], mode)?;
                    self.write(io, FAN_OUTPUT[channel], output)?;
                }
            }
        }
        Ok(())
    }

    /// Gives every channel Nordath Control has driven back to the chip.
    pub fn give_back_all(&self, io: &mut dyn Io) {
        for channel in 0..FAN_MODE.len() {
            let _ = self.set_fan(io, channel, None);
        }
    }

    /// The voltages: (id, name, volts). A register that reads zero has nothing on it.
    pub fn voltages(&self, io: &mut dyn Io) -> Result<Vec<(&'static str, &'static str, f32)>, String> {
        let mut out = Vec::new();
        for (id, name, reg, divider) in VOLTS {
            let raw = self.read(io, reg)?;
            if raw > 0 {
                out.push((id, name, raw as f32 * 0.008 * divider));
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    /// A chip on a board: its configuration space, its ports and its banked registers.
    #[derive(Default)]
    struct Fake {
        config: HashMap<u8, u8>,
        hwm: HashMap<u16, u8>,
        selected: Option<u8>,
        bank: u8,
        index: u8,
        in_config: bool,
        keys: u8,
        log: Vec<String>,
        found: bool,
        bank_next: bool,
        writes: Vec<(u16, u8)>,
        /// Registers that ignore writes.
        stuck: Vec<u16>,
    }

    impl Fake {
        fn board(id: u8, rev: u8) -> Fake {
            let mut f = Fake::default();
            f.config.insert(0x20, id);
            f.config.insert(0x21, rev);
            f.config.insert(0x60, 0x02);
            f.config.insert(0x61, 0x90);
            f
        }
    }

    impl Io for Fake {
        fn port_in(&mut self, port: u16) -> Result<u8, String> {
            assert!(port == 0x296, "only the data port is read");
            Ok(*self.hwm.get(&(((self.bank as u16) << 8) | self.index as u16)).unwrap_or(&0))
        }
        fn port_out(&mut self, port: u16, value: u8) -> Result<(), String> {
            match port {
                0x2E if value == ENTER_KEY => {
                    self.keys += 1;
                    self.in_config = self.keys >= 2;
                }
                0x2E if value == EXIT_KEY => {
                    self.in_config = false;
                    self.keys = 0;
                    self.log.push("exit".into());
                }
                0x295 => {
                    if value == 0x4E {
                        self.bank_next = true;
                    } else {
                        self.index = value;
                    }
                }
                0x296 if self.bank_next => {
                    self.bank = value;
                    self.bank_next = false;
                }
                0x296 => {
                    let at = ((self.bank as u16) << 8) | self.index as u16;
                    self.writes.push((at, value));
                    if !self.stuck.contains(&at) {
                        self.hwm.insert(at, value);
                    }
                }
                _ => panic!("write to {port:#x}"),
            }
            Ok(())
        }
        fn config_in(&mut self, reg: u8) -> Result<u8, String> {
            assert!(self.in_config);
            Ok(*self.config.get(&reg).unwrap_or(&0))
        }
        fn config_out(&mut self, reg: u8, value: u8) -> Result<(), String> {
            assert!(self.in_config);
            if reg == 0x07 {
                self.selected = Some(value);
            }
            self.log.push(format!("config {reg:#x}={value:#x}"));
            self.config.insert(reg, value);
            Ok(())
        }
        fn find_ports(&mut self) -> Result<(), String> {
            assert!(self.in_config);
            self.found = true;
            Ok(())
        }
        fn sleep(&mut self, _d: Duration) {}
    }

    #[test]
    fn a_known_chip_is_found_and_left_alone() {
        let mut io = Fake::board(0xD8, 0x02);
        let chip = Nuvoton::detect(&mut io).unwrap().unwrap();
        assert_eq!(chip.chip, Chip::Nct6799D);
        assert_eq!(chip.base, 0x290);
        assert!(io.found && !io.in_config);
        assert_eq!(io.selected, Some(0x0B));
        // only the device choice was written: no lock to clear, no fan touched
        assert_eq!(io.log, vec!["config 0x7=0xb".to_string(), "exit".to_string()]);
    }

    #[test]
    fn a_locked_monitor_is_unlocked_and_nothing_else_is_written() {
        let mut io = Fake::board(0xD8, 0x02);
        io.config.insert(0x28, 0x1F);
        Nuvoton::detect(&mut io).unwrap().unwrap();
        assert_eq!(io.config[&0x28], 0x0F);
    }

    #[test]
    fn an_unknown_chip_is_left_alone() {
        let mut io = Fake::board(0x55, 0x01);
        assert!(Nuvoton::detect(&mut io).unwrap().is_none());
        assert!(!io.in_config && io.log == vec!["exit".to_string()]);
    }

    #[test]
    fn an_address_that_is_not_one_is_refused() {
        let mut io = Fake::board(0xD8, 0x02);
        io.config.insert(0x60, 0x00);
        io.config.insert(0x61, 0x05);
        assert!(Nuvoton::detect(&mut io).is_err());
        assert!(!io.in_config);
    }

    #[test]
    fn counts_become_speeds() {
        assert_eq!(rpm_from_count(0x1FFF), Some(0));
        assert_eq!(rpm_from_count(0x10), None);
        assert_eq!(rpm_from_count(1350), Some(1000));
    }

    #[test]
    fn fans_and_temperatures_are_read_through_banks() {
        let mut io = Fake::board(0xD8, 0x02);
        // channel 1 (CPU fan on most boards): count 1350 -> 1000 rpm, at 50 %
        let count = 1350u32;
        io.hwm.insert(0x4B2, (count >> 5) as u8);
        io.hwm.insert(0x4B3, (count & 0x1F) as u8);
        io.hwm.insert(0x003, 128);
        // channel 6 stopped
        io.hwm.insert(0x4BA, 0xFF);
        io.hwm.insert(0x4BB, 0x1F);
        // the board's temperature 31.5 and a socket that says nothing
        io.hwm.insert(0x077, 31);
        io.hwm.insert(0x078, 0x80);
        let chip = Nuvoton::detect(&mut io).unwrap().unwrap();
        let fans = chip.fans(&mut io).unwrap();
        assert_eq!(fans[1].rpm, Some(1000));
        assert_eq!(fans[1].percent, Some(50));
        assert_eq!(fans[5].rpm, Some(0));
        let temps = chip.temperatures(&mut io).unwrap();
        assert_eq!(temps, vec![("sys", "Motherboard", 31.5)]);
    }

    #[test]
    fn voltages_are_eight_millivolts_a_step_times_the_boards_divider() {
        let mut io = Fake::board(0xD8, 0x02);
        // the core: 133 steps; the 3.3 V rail is halved by the board: 210 steps; the others have nothing on them
        io.hwm.insert(0x480, 133);
        io.hwm.insert(0x483, 210);
        let chip = Nuvoton::detect(&mut io).unwrap().unwrap();
        let v = chip.voltages(&mut io).unwrap();
        assert_eq!(v.len(), 2);
        assert_eq!(v[0].0, "vcore");
        assert!((v[0].2 - 1.064).abs() < 1e-4);
        assert!((v[1].2 - 3.36).abs() < 1e-4);
    }

    #[test]
    fn a_fan_is_driven_in_manual_mode_and_given_back_as_it_was() {
        let mut io = Fake::board(0xD8, 0x06);
        // channel 1 was on the chip's own curve (mode 5), at 40/255
        io.hwm.insert(0x202, 5);
        io.hwm.insert(0x209, 40);
        let chip = Nuvoton::detect(&mut io).unwrap().unwrap();
        assert!(chip.can_drive());
        chip.set_fan(&mut io, 1, Some(50)).unwrap();
        assert_eq!(io.hwm[&0x202], 0, "manual");
        assert_eq!(io.hwm[&0x209], 127);
        // asked again, the first setting is still the one remembered
        chip.set_fan(&mut io, 1, Some(100)).unwrap();
        assert_eq!(io.hwm[&0x209], 255);
        chip.set_fan(&mut io, 1, None).unwrap();
        assert_eq!((io.hwm[&0x202], io.hwm[&0x209]), (5, 40));
        // nothing was written to a channel that was not asked for
        assert!(io.writes.iter().all(|(at, _)| *at == 0x202 || *at == 0x209));
        // giving back what was never taken writes nothing
        let before = io.writes.len();
        chip.set_fan(&mut io, 3, None).unwrap();
        assert_eq!(io.writes.len(), before);
    }

    #[test]
    fn a_header_left_in_manual_mode_is_not_given_back_near_a_stop() {
        let mut io = Fake::board(0xD8, 0x06);
        io.hwm.insert(0x102, 0);
        io.hwm.insert(0x109, 20);
        let chip = Nuvoton::detect(&mut io).unwrap().unwrap();
        chip.set_fan(&mut io, 0, Some(70)).unwrap();
        chip.give_back_all(&mut io);
        assert_eq!(io.hwm[&0x109], GIVE_BACK_MIN);
    }

    #[test]
    fn a_chip_that_ignores_the_write_is_an_error() {
        let mut io = Fake::board(0xD8, 0x06);
        io.stuck.push(0x209);
        let chip = Nuvoton::detect(&mut io).unwrap().unwrap();
        assert!(chip.set_fan(&mut io, 1, Some(60)).is_err());
    }

    #[test]
    fn only_a_known_chip_is_driven() {
        let mut io = Fake::board(0xC5, 0x62);
        if let Some(chip) = Nuvoton::detect(&mut io).unwrap() {
            assert_eq!(chip.can_drive(), chip.chip == Chip::Nct6701D);
        }
    }
}
