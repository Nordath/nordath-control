// Copyright (C) 2026 the Nordath Control contributors (AUTHORS.md). SPDX-License-Identifier: GPL-3.0-only
//! The lighting chips of ASUS Aura memory (ENE controllers on the memory's SMBus), driven without Armoury Crate. The protocol is the one OpenRGB
//! documents and uses (`ENESMBusController`). Pure: it talks to a [`Smbus`], which is the real bus in `pawnio.rs` and a made-up one in the tests.
//!
//! The memory's bus also carries what keeps a module alive (its identification data, its power chip), so the rules here are strict:
//!
//! * a device is only written to once it has answered the chip's own fingerprint (the 16 registers `0xA0..0xB0` read back `0..15`);
//! * the only address written to blindly-found is `0x77`, the address every chip has when it is powered, and only after it passed that test;
//! * nothing is ever written to an address below `0x70`.

use super::effects;
use super::{Effect, Light};

/// The bus, as the chip is spoken to. An `Err` is a device that did not answer.
pub trait Smbus {
    /// The "receive byte" transfer: the cheapest way to ask whether anything answers at an address.
    fn read_byte(&mut self, addr: u8) -> Result<u8, String>;
    fn read_byte_data(&mut self, addr: u8, command: u8) -> Result<u8, String>;
    fn write_byte_data(&mut self, addr: u8, command: u8, value: u8) -> Result<(), String>;
    fn write_word_data(&mut self, addr: u8, command: u8, value: u16) -> Result<(), String>;
}

/// The address every chip answers at when the PC is switched on; Aura software moves each to an address of its own.
const DEFAULT_ADDRESS: u8 = 0x77;
/// The addresses a chip may be moved to, and looked for at.
const FIRST: u8 = 0x70;
const LAST: u8 = 0x77;

const REG_DEVICE_NAME: u16 = 0x1000;
const REG_MICRON_CHECK: u16 = 0x1030;
const REG_CONFIG_TABLE: u16 = 0x1C00;
const REG_COLORS_EFFECT: u16 = 0x8010;
const REG_COLORS_EFFECT_V2: u16 = 0x8160;
const REG_COLORS_DIRECT: u16 = 0x8000;
const REG_COLORS_DIRECT_V2: u16 = 0x8100;
const REG_DIRECT: u16 = 0x8020;
const REG_MODE: u16 = 0x8021;
const REG_SPEED: u16 = 0x8022;
const REG_DIRECTION: u16 = 0x8023;
const REG_APPLY: u16 = 0x80A0;
const REG_SLOT_INDEX: u16 = 0x80F8;
const REG_I2C_ADDRESS: u16 = 0x80F9;

const MODE_OFF: u8 = 0;
const MODE_STATIC: u8 = 1;
const MODE_BREATHING: u8 = 2;
const MODE_FLASHING: u8 = 3;
const MODE_SPECTRUM_CYCLE: u8 = 4;
const MODE_RAINBOW: u8 = 5;
const SPEED_NORMAL: u8 = 2;

/// The chips this knows: `(name in the chip, newer register layout, where the LED count is in the configuration table)`. Others are left alone.
const KNOWN: [(&str, bool, usize); 15] = [
    ("DIMM_LED-0102", false, 2),
    ("DIMM_LED-0103", false, 2),
    ("AUMA0-E8K4-0101", false, 2),
    ("AUDA0-E6K5-0101", true, 2),
    ("AUMA0-E6K5-0104", true, 2),
    ("AUMA0-E6K5-0105", true, 2),
    ("AUMA0-E6K5-0106", true, 2),
    ("AUMA0-E6K5-0107", true, 3),
    ("AUMA0-E6K5-1110", true, 3),
    ("AUMA0-E6K5-1111", true, 3),
    ("AUMA0-E6K5-1107", true, 3),
    ("AUMA0-E6K5-0008", true, 3),
    ("AUMA0-E6K5-1113", true, 3),
    ("AUMA0-E6K5-1114", true, 3),
    ("LED-0116", false, 2),
];

fn write_register(bus: &mut dyn Smbus, addr: u8, reg: u16, value: u8) -> Result<(), String> {
    assert!(addr >= FIRST, "nothing below {FIRST:#x} is ever written");
    // the register is chosen with a word whose bytes are swapped, then the value goes to the data command
    bus.write_word_data(addr, 0x00, reg.swap_bytes())?;
    bus.write_byte_data(addr, 0x01, value)
}

fn read_register(bus: &mut dyn Smbus, addr: u8, reg: u16) -> Result<u8, String> {
    bus.write_word_data(addr, 0x00, reg.swap_bytes())?;
    bus.read_byte_data(addr, 0x81)
}

/// Whether the chip at `addr` is one of these: it answers, and its fingerprint registers read back `0..15`. Reads only.
fn is_ene(bus: &mut dyn Smbus, addr: u8) -> bool {
    if bus.read_byte(addr).is_err() && bus.read_byte_data(addr, 0x00).is_err() {
        return false;
    }
    for i in 0..16u8 {
        if bus.read_byte_data(addr, 0xA0 + i) != Ok(i) {
            return false;
        }
    }
    // some Micron modules carry a similar chip that is not for this
    let micron: Vec<u8> = (0..6).filter_map(|i| read_register(bus, addr, REG_MICRON_CHECK + i).ok()).collect();
    micron != b"Micron"
}

/// A stick of memory (or a group of them behind one chip) that can be lit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stick {
    pub addr: u8,
    pub name: String,
    pub leds: usize,
    v2: bool,
}

impl Stick {
    fn direct(&self) -> u16 {
        if self.v2 {
            REG_COLORS_DIRECT_V2
        } else {
            REG_COLORS_DIRECT
        }
    }

    fn effect(&self) -> u16 {
        if self.v2 {
            REG_COLORS_EFFECT_V2
        } else {
            REG_COLORS_EFFECT
        }
    }

    /// Writes `colors` (one per LED) at the register of the colours of the effects, or of the direct mode.
    fn put_colors(&self, bus: &mut dyn Smbus, base: u16, colors: &[[u8; 3]]) -> Result<(), String> {
        for (i, c) in colors.iter().take(self.leds).enumerate() {
            // the chip wants red, blue, green
            for (k, v) in [c[0], c[2], c[1]].into_iter().enumerate() {
                write_register(bus, self.addr, base + 3 * i as u16 + k as u16, v)?;
            }
        }
        Ok(())
    }

    fn apply(&self, bus: &mut dyn Smbus) -> Result<(), String> {
        write_register(bus, self.addr, REG_APPLY, 1)
    }

    /// Lights the stick as `light` says, with the chip's own effects where it has one that fits.
    pub fn set(&self, bus: &mut dyn Smbus, light: &Light) -> Result<(), String> {
        let (mode, uses_color) = match light.effect {
            Effect::Off => (MODE_OFF, false),
            Effect::Static => (MODE_STATIC, true),
            Effect::Breathing => (MODE_BREATHING, true),
            Effect::Strobe => (MODE_FLASHING, true),
            Effect::ColorCycle => (MODE_SPECTRUM_CYCLE, false),
            Effect::Rainbow => (MODE_RAINBOW, false),
            // drawn by Nordath Control, frame after frame (see `frame`)
            Effect::Starry => return self.frame(bus, light, 0.0),
        };
        write_register(bus, self.addr, REG_DIRECT, 0)?;
        self.apply(bus)?;
        if uses_color {
            let level = light.brightness.min(100) as f32 / 100.0;
            let c = light.color.map(|v| (v as f32 * level).round() as u8);
            self.put_colors(bus, self.effect(), &vec![c; self.leds])?;
        }
        write_register(bus, self.addr, REG_MODE, mode)?;
        write_register(bus, self.addr, REG_SPEED, SPEED_NORMAL)?;
        write_register(bus, self.addr, REG_DIRECTION, 0)?;
        self.apply(bus)
    }

    /// One picture of an effect that the chip cannot do, drawn LED by LED in the chip's direct mode.
    pub fn frame(&self, bus: &mut dyn Smbus, light: &Light, seconds: f32) -> Result<(), String> {
        let colors = effects::frame(*light, self.leds, seconds);
        write_register(bus, self.addr, REG_DIRECT, 1)?;
        self.put_colors(bus, self.direct(), &colors)?;
        self.apply(bus)
    }
}

fn read_name(bus: &mut dyn Smbus, addr: u8) -> String {
    let bytes: Vec<u8> = (0..15u16)
        .map(|i| read_register(bus, addr, REG_DEVICE_NAME + i).unwrap_or(0))
        .collect();
    bytes.iter().take_while(|b| **b != 0).map(|b| *b as char).collect()
}

fn stick_at(bus: &mut dyn Smbus, addr: u8) -> Option<Stick> {
    let name = read_name(bus, addr);
    let &(_, v2, led_at) = KNOWN.iter().find(|(n, _, _)| *n == name)?;
    let leds = read_register(bus, addr, REG_CONFIG_TABLE + led_at as u16).ok()? as usize;
    (1..=32).contains(&leds).then_some(Stick { addr, name, leds, v2 })
}

/// Finds the lit memory on the bus. Chips that still answer at `0x77` (nothing moved them since the PC was switched on) are given an address each
/// first, as Aura software does, so that they can be told apart.
pub fn discover(bus: &mut dyn Smbus) -> Vec<Stick> {
    for slot in 0..8u8 {
        if !is_ene(bus, DEFAULT_ADDRESS) {
            break;
        }
        // the first address nobody answers at
        let Some(free) = (FIRST..DEFAULT_ADDRESS).find(|a| bus.read_byte(*a).is_err()) else {
            break;
        };
        let moved = write_register(bus, DEFAULT_ADDRESS, REG_SLOT_INDEX, slot)
            .and_then(|_| write_register(bus, DEFAULT_ADDRESS, REG_I2C_ADDRESS, free << 1));
        if moved.is_err() {
            break;
        }
    }
    let mut found = Vec::new();
    for addr in FIRST..=LAST {
        if is_ene(bus, addr) {
            found.extend(stick_at(bus, addr));
        }
    }
    found
}

#[cfg(test)]
pub mod fake {
    use super::*;
    use std::collections::HashMap;

    /// Memory on a bus: chips at addresses, each with registers.
    pub struct Chip {
        pub addr: u8,
        pub slot: u8,
        pub regs: HashMap<u16, u8>,
        pub pointer: u16,
    }

    #[derive(Default)]
    pub struct Bus {
        pub chips: Vec<Chip>,
        /// A device that answers and is not one of these (a power chip, say), and what was written to it.
        pub strangers: Vec<u8>,
        pub slot_selected: u8,
        pub writes: Vec<(u8, u16, u8)>,
    }

    impl Bus {
        pub fn with_sticks(addrs: &[u8], name: &str, leds: u8) -> Bus {
            let mut bus = Bus::default();
            for (slot, addr) in addrs.iter().enumerate() {
                let mut regs = HashMap::new();
                for (i, b) in name.bytes().enumerate() {
                    regs.insert(REG_DEVICE_NAME + i as u16, b);
                }
                regs.insert(REG_CONFIG_TABLE + 2, leds);
                regs.insert(REG_CONFIG_TABLE + 3, leds);
                bus.chips.push(Chip {
                    addr: *addr,
                    slot: slot as u8,
                    regs,
                    pointer: 0,
                });
            }
            bus
        }

        fn at(&self, addr: u8) -> bool {
            self.chips.iter().any(|c| c.addr == addr) || self.strangers.contains(&addr)
        }
    }

    impl Smbus for Bus {
        fn read_byte(&mut self, addr: u8) -> Result<u8, String> {
            if self.at(addr) {
                Ok(0)
            } else {
                Err("no answer".into())
            }
        }
        fn read_byte_data(&mut self, addr: u8, command: u8) -> Result<u8, String> {
            if self.strangers.contains(&addr) {
                return Ok(0xFF);
            }
            let chip = self.chips.iter().find(|c| c.addr == addr).ok_or("no answer")?;
            Ok(match command {
                0xA0..=0xAF => command - 0xA0,
                0x81 => *chip.regs.get(&chip.pointer).unwrap_or(&0),
                _ => 0,
            })
        }
        fn write_byte_data(&mut self, addr: u8, command: u8, value: u8) -> Result<(), String> {
            if !self.at(addr) {
                return Err("no answer".into());
            }
            let slot_selected = self.slot_selected;
            let mut remap = None;
            let mut log = None;
            for chip in self.chips.iter_mut().filter(|c| c.addr == addr) {
                assert_eq!(command, 0x01, "only the data command is written");
                log = Some((addr, chip.pointer, value));
                match chip.pointer {
                    REG_SLOT_INDEX => self.slot_selected = value,
                    REG_I2C_ADDRESS if chip.slot == slot_selected => remap = Some(value >> 1),
                    reg => {
                        chip.regs.insert(reg, value);
                    }
                }
                if let Some(new) = remap.take() {
                    chip.addr = new;
                }
            }
            if let Some(l) = log {
                self.writes.push(l);
            } else {
                // a write to something that is not one of the chips
                self.writes.push((addr, 0xFFFF, value));
            }
            Ok(())
        }
        fn write_word_data(&mut self, addr: u8, command: u8, value: u16) -> Result<(), String> {
            if !self.at(addr) {
                return Err("no answer".into());
            }
            if command == 0x00 {
                for chip in self.chips.iter_mut().filter(|c| c.addr == addr) {
                    chip.pointer = value.swap_bytes();
                }
            } else {
                self.writes.push((addr, 0xFFFE, command));
            }
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fake::Bus;
    use super::*;

    const NAME: &str = "AUMA0-E6K5-0107";

    #[test]
    fn two_sticks_at_the_default_address_are_each_given_one_of_their_own() {
        let mut bus = Bus::with_sticks(&[0x77, 0x77], NAME, 8);
        let sticks = discover(&mut bus);
        let addrs: Vec<u8> = sticks.iter().map(|s| s.addr).collect();
        assert_eq!(addrs, vec![0x70, 0x71]);
        assert!(sticks.iter().all(|s| s.leds == 8 && s.name == NAME));
    }

    #[test]
    fn sticks_already_moved_are_found_where_they_are_and_nothing_is_written() {
        let mut bus = Bus::with_sticks(&[0x71, 0x73], NAME, 8);
        let sticks = discover(&mut bus);
        assert_eq!(sticks.iter().map(|s| s.addr).collect::<Vec<_>>(), vec![0x71, 0x73]);
        assert!(bus.writes.is_empty());
    }

    #[test]
    fn a_device_that_is_not_one_of_these_is_never_written_to() {
        // something at 0x70 that answers everything with 0xFF, and a stick at 0x77
        let mut bus = Bus::with_sticks(&[0x77], NAME, 8);
        bus.strangers.push(0x70);
        let sticks = discover(&mut bus);
        assert_eq!(sticks.len(), 1);
        assert_eq!(sticks[0].addr, 0x71, "the stranger's address was not taken");
        assert!(bus.writes.iter().all(|(addr, _, _)| *addr != 0x70));
        // and a bus with nothing but the stranger: no writes at all
        let mut bus = Bus::default();
        bus.strangers.push(0x77);
        assert!(discover(&mut bus).is_empty());
        assert!(bus.writes.is_empty());
    }

    #[test]
    fn a_chip_with_a_name_this_does_not_know_is_left_alone() {
        let mut bus = Bus::with_sticks(&[0x72], "SOMETHING-ELSE", 8);
        assert!(discover(&mut bus).is_empty());
        assert!(bus.writes.is_empty());
    }

    #[test]
    fn a_static_colour_is_written_in_the_chips_order_and_applied() {
        let mut bus = Bus::with_sticks(&[0x72], NAME, 2);
        let stick = discover(&mut bus).remove(0);
        let light = Light {
            effect: Effect::Static,
            color: [200, 100, 50],
            brightness: 50,
            ..Light::default()
        };
        stick.set(&mut bus, &light).unwrap();
        let chip = &bus.chips[0];
        // red, blue, green at half brightness, for both LEDs, in the effect colours of the newer layout
        for led in 0..2u16 {
            assert_eq!(chip.regs[&(REG_COLORS_EFFECT_V2 + 3 * led)], 100);
            assert_eq!(chip.regs[&(REG_COLORS_EFFECT_V2 + 3 * led + 1)], 25);
            assert_eq!(chip.regs[&(REG_COLORS_EFFECT_V2 + 3 * led + 2)], 50);
        }
        assert_eq!(chip.regs[&REG_MODE], MODE_STATIC);
        assert_eq!(chip.regs[&REG_DIRECT], 0);
        assert_eq!(chip.regs[&REG_APPLY], 1);
        // nothing went anywhere but this chip
        assert!(bus.writes.iter().all(|(addr, _, _)| *addr == 0x72));
    }

    #[test]
    fn off_and_the_chips_own_effects_pick_their_modes() {
        let mut bus = Bus::with_sticks(&[0x72], NAME, 2);
        let stick = discover(&mut bus).remove(0);
        for (effect, mode) in [
            (Effect::Off, MODE_OFF),
            (Effect::Breathing, MODE_BREATHING),
            (Effect::Strobe, MODE_FLASHING),
            (Effect::ColorCycle, MODE_SPECTRUM_CYCLE),
            (Effect::Rainbow, MODE_RAINBOW),
        ] {
            stick
                .set(
                    &mut bus,
                    &Light {
                        effect,
                        ..Light::default()
                    },
                )
                .unwrap();
            assert_eq!(bus.chips[0].regs[&REG_MODE], mode, "{effect:?}");
        }
    }

    #[test]
    fn starry_night_is_drawn_led_by_led_in_direct_mode() {
        let mut bus = Bus::with_sticks(&[0x72], NAME, 4);
        let stick = discover(&mut bus).remove(0);
        let light = Light {
            effect: Effect::Starry,
            color: [255, 255, 255],
            color2: [0, 0, 255],
            brightness: 100,
        };
        stick.set(&mut bus, &light).unwrap();
        assert_eq!(bus.chips[0].regs[&REG_DIRECT], 1);
        assert!(bus.chips[0].regs.contains_key(&(REG_COLORS_DIRECT_V2 + 11)));
    }
}
