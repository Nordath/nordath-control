// Copyright (C) 2026 the Nordath Control contributors (AUTHORS.md). SPDX-License-Identifier: GPL-3.0-only
//! ITE's Super I/O chips (IT86xx and IT87xx), on Gigabyte's boards above all: one bank of registers behind an index and a data port. A board can have two,
//! the second at the other configuration port.

use super::superio::{
    block_address, config_word, kept, output_of, percent_of, Chip, FanReading, Io, Reading, Role, Saved, SuperIo, GIVE_BACK_MIN,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Model {
    id: u16,
    pub name: &'static str,
    /// How many fans it counts, and how many of them it can drive.
    counted: usize,
    driven: usize,
    /// The output has a register of its own, in 255 steps; the older chips have 127 steps in the control register.
    fine: bool,
    /// A second chip that Gigabyte's own controller drives: whatever is written to it is undone.
    second: bool,
}

const fn model(id: u16, name: &'static str, counted: usize, driven: usize, fine: bool, second: bool) -> Model {
    Model {
        id,
        name,
        counted,
        driven,
        fine,
        second,
    }
}

const MODELS: [Model; 23] = [
    model(0x8613, "IT8613E", 5, 4, true, false),
    model(0x8620, "IT8620E", 5, 5, true, false),
    model(0x8625, "IT8625E", 6, 6, true, false),
    model(0x8628, "IT8628E", 6, 6, true, false),
    model(0x8631, "IT8631E", 2, 2, true, false),
    model(0x8638, "IT8638E", 2, 2, true, false),
    model(0x8655, "IT8655E", 3, 3, true, false),
    model(0x8665, "IT8665E", 6, 6, true, false),
    model(0x8686, "IT8686E", 6, 5, true, false),
    model(0x8688, "IT8688E", 6, 5, true, false),
    model(0x8689, "IT8689E", 6, 6, true, false),
    model(0x8696, "IT8696E", 6, 6, true, false),
    model(0x8716, "IT8716F", 5, 3, false, false),
    model(0x8718, "IT8718F", 5, 3, false, false),
    model(0x8720, "IT8720F", 5, 3, false, false),
    model(0x8721, "IT8721F", 5, 3, true, false),
    model(0x8726, "IT8726F", 5, 3, false, false),
    model(0x8728, "IT8728F", 5, 3, true, false),
    model(0x8771, "IT8771E", 5, 3, false, false),
    model(0x8772, "IT8772E", 5, 3, true, false),
    model(0x8790, "IT8790E", 5, 3, false, true),
    model(0x8733, "IT8792E", 3, 3, true, true),
    model(0x8695, "IT87952E", 3, 3, true, true),
];

fn model_of(id: u16) -> Option<Model> {
    MODELS.iter().copied().find(|m| m.id == id)
}

const ENVIRONMENT: u8 = 0x04;

/// Looks for an ITE chip on a configuration port. `seen` is given the number the chip there says, known or not.
pub fn detect(io: &mut dyn Io, port: u16, board: &str, seen: &mut u16) -> Result<Option<SuperIo>, String> {
    // some second chips are always in configuration mode, and confused by the key that opens it
    let open_already = port == 0x4E && model_of(config_word(io, 0x20)?).is_some();
    if !open_already {
        for key in [0x87, 0x01, 0x55, if port == 0x4E { 0xAA } else { 0x55 }] {
            io.port_out(port, key)?;
        }
    }
    let id = config_word(io, 0x20)?;
    if matches!(id, 0 | 0xFFFF) {
        return Ok(None);
    }
    *seen = id;
    let result = open(io, port, board, id);
    if !open_already {
        io.config_out(0x02, 0x02)?;
    }
    let Some(chip) = result? else { return Ok(None) };
    let vendor = read(&chip, io, 0x58)?;
    if !matches!(vendor, 0x90 | 0x7F) {
        return Err(format!("the {} does not answer at its address", chip.chip.name()));
    }
    Ok(Some(chip))
}

fn open(io: &mut dyn Io, port: u16, board: &str, id: u16) -> Result<Option<SuperIo>, String> {
    let Some(model) = model_of(id) else { return Ok(None) };
    io.config_out(0x07, ENVIRONMENT)?;
    if io.config_in(0x30)? & 1 == 0 {
        return Err(format!("the board has the {} switched off", model.name));
    }
    let base = block_address(io, model.name)?;
    io.find_ports()?;
    Ok(Some(SuperIo::new(Chip::Ite(model), port, base, board)))
}

fn read(chip: &SuperIo, io: &mut dyn Io, reg: u8) -> Result<u8, String> {
    io.port_out(chip.base + 5, reg)?;
    io.port_in(chip.base + 6)
}

fn write(chip: &SuperIo, io: &mut dyn Io, reg: u8, value: u8) -> Result<(), String> {
    io.port_out(chip.base + 5, reg)?;
    io.port_out(chip.base + 6, value)
}

/// The two chips with other registers for their last fans.
fn is_other(m: Model) -> bool {
    matches!(m.id, 0x8625 | 0x8665)
}

/// The low and high bytes of a fan's count.
fn count_registers(m: Model, channel: usize) -> (u8, u8) {
    let last = if is_other(m) { (0x93, 0x94) } else { (0x4C, 0x4D) };
    [(0x0D, 0x18), (0x0E, 0x19), (0x0F, 0x1A), (0x80, 0x81), (0x82, 0x83), last][channel]
}

/// The control register of a channel (its top bit: the chip's own curve) and the one of its output, on the chips that have it.
fn drive_registers(m: Model, channel: usize) -> (u8, u8) {
    let control: [u8; 6] = if is_other(m) {
        [0x15, 0x16, 0x17, 0x1E, 0x1F, 0x92]
    } else {
        [0x15, 0x16, 0x17, 0x7F, 0xA7, 0xAF]
    };
    (control[channel], [0x63, 0x6B, 0x73, 0x7B, 0xA3, 0xAB][channel])
}

const AUTOMATIC: u8 = 0x80;
/// Which of the first three outputs are switched on.
const MAIN: u8 = 0x13;

/// These two have several banks behind the same registers; the PC can wake up on another one than the first.
fn first_bank(chip: &SuperIo, m: Model, io: &mut dyn Io) -> Result<(), String> {
    if matches!(m.id, 0x8655 | 0x8665) {
        let bank = read(chip, io, 0x06)?;
        if bank & 0x60 != 0 {
            write(chip, io, 0x06, bank & !0x60)?;
        }
    }
    Ok(())
}

fn rpm_from_count(count: u32) -> Option<u32> {
    match count {
        0xFFFF => Some(0),
        0..=0x3F => None,
        n => Some(675_000 / n),
    }
}

pub fn fans(chip: &SuperIo, m: Model, io: &mut dyn Io) -> Result<Vec<FanReading>, String> {
    first_bank(chip, m, io)?;
    let on = read(chip, io, 0x0C)?;
    let sixth = if m.id == 0x8665 { read(chip, io, 0x0B)? & 0x08 } else { on & 0x04 };
    let mut out = Vec::new();
    for channel in 0..m.counted {
        // the last three are counted only when the board has them
        let used = match channel {
            3 => on & 0x10 != 0,
            4 => on & 0x20 != 0,
            5 => sixth != 0,
            _ => true,
        };
        if !used {
            continue;
        }
        let (low, high) = count_registers(m, channel);
        let count = read(chip, io, low)? as u32 | (read(chip, io, high)? as u32) << 8;
        let drivable = channel < m.driven && !m.second;
        let percent = if channel < m.driven {
            let (control, output) = drive_registers(m, channel);
            let c = read(chip, io, control)?;
            match (c & AUTOMATIC != 0, m.fine) {
                // on its own curve, the chip does not say
                (true, _) => None,
                (false, true) => Some(percent_of(read(chip, io, output)?)),
                (false, false) => Some(((c & 0x7F) as f32 / 1.27).round() as u8),
            }
        } else {
            None
        };
        let (name, role) = if channel == 0 && !m.second {
            ("CPU Fan".to_string(), Role::Cpu)
        } else {
            (format!("Fan header {}", channel + 1), Role::Unknown)
        };
        out.push(FanReading {
            channel,
            name,
            role,
            rpm: rpm_from_count(count),
            percent,
            drivable,
        });
    }
    Ok(out)
}

const TEMPS: [(&str, &str, u8); 3] = [
    ("t1", "Motherboard sensor 1", 0x29),
    ("t2", "Motherboard sensor 2", 0x2A),
    ("t3", "Motherboard sensor 3", 0x2B),
];

pub fn temperatures(chip: &SuperIo, io: &mut dyn Io) -> Result<Vec<Reading>, String> {
    let mut out = Vec::new();
    for (id, name, reg) in TEMPS {
        let t = read(chip, io, reg)? as i8;
        if (1..=125).contains(&t) {
            out.push((id, name, t as f32));
        }
    }
    Ok(out)
}

pub fn can_drive(m: Model) -> bool {
    !m.second
}

pub fn set_fan(chip: &SuperIo, m: Model, io: &mut dyn Io, channel: usize, percent: Option<u8>) -> Result<(), String> {
    if channel >= m.driven {
        return Err("This fan can be read but not driven.".into());
    }
    first_bank(chip, m, io)?;
    let (control, output) = drive_registers(m, channel);
    let switch = |io: &mut dyn Io, on: bool| -> Result<(), String> {
        if channel > 2 {
            return Ok(());
        }
        let main = read(chip, io, MAIN)?;
        let bit = 1u8 << channel;
        let wanted = if on { main | bit } else { main & !bit };
        if wanted != main {
            write(chip, io, MAIN, wanted)?;
        }
        Ok(())
    };
    let mut saved = chip.saved.lock().unwrap();
    match (percent, saved[channel]) {
        (Some(p), before) => {
            let was = match before {
                Some(was) => was,
                None => Saved {
                    mode: read(chip, io, control)?,
                    output: if m.fine { read(chip, io, output)? } else { 0 },
                    on: channel > 2 || read(chip, io, MAIN)? & (1 << channel) != 0,
                },
            };
            saved[channel] = Some(was);
            let out = output_of(p);
            if m.fine {
                // the output first: the fan must not run at an old one between the two
                write(chip, io, output, out)?;
                write(chip, io, control, was.mode & !AUTOMATIC)?;
                write(chip, io, output, out)?;
                switch(io, true)?;
                kept(read(chip, io, output)?, out, channel)?;
            } else {
                write(chip, io, control, out >> 1)?;
                switch(io, true)?;
                kept(read(chip, io, control)?, out >> 1, channel)?;
            }
            if read(chip, io, control)? & AUTOMATIC != 0 {
                return Err(format!("The motherboard kept fan {} on its own curve.", channel + 1));
            }
        }
        (None, Some(was)) => {
            let manual = was.mode & AUTOMATIC == 0 && was.on;
            if m.fine {
                let out = if manual { was.output.max(GIVE_BACK_MIN) } else { was.output };
                write(chip, io, output, out)?;
                write(chip, io, control, was.mode)?;
            } else {
                let mode = if manual { was.mode.max(GIVE_BACK_MIN >> 1) } else { was.mode };
                write(chip, io, control, mode)?;
            }
            switch(io, was.on)?;
            saved[channel] = None;
        }
        (None, None) => {}
    }
    Ok(())
}
