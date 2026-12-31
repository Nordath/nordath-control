// Copyright (C) 2026 the Nordath Control contributors (AUTHORS.md). SPDX-License-Identifier: GPL-3.0-only
//! Fintek's Super I/O chips (F718xx), on older boards of Asus, MSI, Jetway and ready-made PCs. Their registers are read through an index and a data port,
//! without banks. The numbers are those of LibreHardwareMonitor and of the Linux `f71882fg` driver.

use super::superio::{
    block_address, config_mode, config_word, kept, output_of, percent_of, Chip, FanReading, Io, Reading, Role, Saved, SuperIo,
    GIVE_BACK_MIN,
};

/// The device of the chip that holds its hardware monitor.
const MONITOR: u8 = 0x04;
/// Fintek's own number, at 0x23 of the configuration space.
const MAKER: u16 = 0x1934;
/// Two bits for each fan: both set, the fan does what its output register says.
const MODES: u8 = 0x96;
/// Its top bit makes `MODES` show the setting and not the state.
const MODES_VIEW: u8 = 0x9F;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Model {
    pub name: &'static str,
    fans: usize,
    drives: bool,
}

pub fn model(id: u16) -> Option<Model> {
    let (name, fans, drives) = match id {
        0x0541 => ("F71882", 4, true),
        0x0601 => ("F71862", 3, false),
        0x0723 => ("F71889F", 3, false),
        0x0814 => ("F71869", 3, false),
        0x0901 => ("F71808E", 3, false),
        0x0909 => ("F71889ED", 3, true),
        0x1005 => ("F71889AD", 3, true),
        0x1007 => ("F71869A", 3, false),
        0x1106 => ("F71878AD", 3, true),
        0x1118 => ("F71811", 3, false),
        _ => return None,
    };
    Some(Model { name, fans, drives })
}

/// The others keep the output in another form: they are read only.
pub fn can_drive(m: Model) -> bool {
    m.drives
}

fn read(chip: &SuperIo, io: &mut dyn Io, reg: u8) -> Result<u8, String> {
    io.port_out(chip.base + 5, reg)?;
    io.port_in(chip.base + 6)
}

fn write(chip: &SuperIo, io: &mut dyn Io, reg: u8, value: u8) -> Result<(), String> {
    io.port_out(chip.base + 5, reg)?;
    io.port_out(chip.base + 6, value)
}

pub fn detect(io: &mut dyn Io, port: u16, board: &str) -> Result<Option<SuperIo>, String> {
    config_mode(io, port, |io| {
        let id = config_word(io, 0x20)?;
        let Some(m) = model(id) else { return Ok(None) };
        // the numbers are short: another maker's chip could have one of them
        if config_word(io, 0x23)? != MAKER {
            return Ok(None);
        }
        io.config_out(0x07, MONITOR)?;
        let base = block_address(io, m.name)?;
        io.find_ports()?;
        Ok(Some(SuperIo::new(Chip::Fintek(m), port, base, board)))
    })
}

pub fn fans(chip: &SuperIo, m: Model, io: &mut dyn Io) -> Result<Vec<FanReading>, String> {
    (0..m.fans)
        .map(|channel| {
            let reg = 0xA0 + 0x10 * channel as u8;
            let count = ((read(chip, io, reg)? as u32) << 8) | read(chip, io, reg + 1)? as u32;
            Ok(FanReading {
                channel,
                name: if channel == 0 {
                    "CPU Fan".into()
                } else {
                    format!("Fan header {}", channel + 1)
                },
                role: if channel == 0 { Role::Cpu } else { Role::Unknown },
                rpm: match count {
                    0 => None,
                    c if c >= 0x0FFF => Some(0),
                    c => Some(1_500_000 / c),
                },
                percent: Some(percent_of(read(chip, io, reg + 3)?)),
                drivable: m.drives,
            })
        })
        .collect()
}

pub fn temperatures(chip: &SuperIo, io: &mut dyn Io) -> Result<Vec<Reading>, String> {
    let mut out = Vec::new();
    for (id, name, reg) in [("t1", "Sensor 1", 0x72), ("t2", "Sensor 2", 0x74), ("t3", "Sensor 3", 0x76)] {
        let t = read(chip, io, reg)? as i8;
        if t > 0 && t < 127 {
            out.push((id, name, t as f32));
        }
    }
    Ok(out)
}

pub fn set_fan(chip: &SuperIo, m: Model, io: &mut dyn Io, channel: usize, percent: Option<u8>) -> Result<(), String> {
    if channel >= m.fans {
        return Err("No such fan channel.".into());
    }
    let output = 0xA3 + 0x10 * channel as u8;
    let bits = 3u8 << (2 * channel);
    let mut saved = chip.saved.lock().unwrap();
    let (before, asked) = match (percent, saved[channel]) {
        (Some(p), before) => (before, output_of(p)),
        (None, Some(was)) => {
            // a header that was manual already is never left near a stop
            let out = if was.mode == 3 { was.output.max(GIVE_BACK_MIN) } else { was.output };
            let modes = read(chip, io, MODES)?;
            write(chip, io, output, out)?;
            write(chip, io, MODES, (modes & !bits) | (was.mode << (2 * channel)))?;
            saved[channel] = None;
            return Ok(());
        }
        (None, None) => return Ok(()),
    };
    let view = read(chip, io, MODES_VIEW)?;
    if view & 0x80 != 0 {
        write(chip, io, MODES_VIEW, view & 0x7F)?;
    }
    let modes = read(chip, io, MODES)?;
    if before.is_none() {
        saved[channel] = Some(Saved {
            mode: (modes & bits) >> (2 * channel),
            output: read(chip, io, output)?,
            on: true,
        });
    }
    write(chip, io, MODES, modes | bits)?;
    write(chip, io, output, asked)?;
    kept(read(chip, io, output)?, asked, channel)
}
