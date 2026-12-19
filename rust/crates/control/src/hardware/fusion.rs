// Copyright (C) 2026 the Nordath Control contributors (AUTHORS.md). SPDX-License-Identifier: GPL-3.0-only
//! The lighting of Gigabyte graphics cards (RGB Fusion 2, on the card's own I2C bus), without Gigabyte's software. The protocol is the one OpenRGB
//! documents (`GigabyteRGBFusion2GPUController`). Pure: it talks to an [`I2c`], which is NVAPI in `nvapi.rs` and a made-up one in the tests.
//!
//! The card's I2C bus also carries the display's data and the card's own management, so the rules are strict: nothing is written unless the chip at
//! the fixed address (`0x71`) answered the fingerprint probe, and only 8-byte packets of this protocol are ever written.

use super::effects;
use super::{Effect, Light};

/// The bus, as the chip is spoken to. An `Err` is a transfer that failed.
pub trait I2c {
    fn write(&mut self, addr: u8, data: &[u8]) -> Result<(), String>;
    fn read(&mut self, addr: u8, len: usize) -> Result<Vec<u8>, String>;
}

/// Where every one of the cards that have this chip answers.
pub const ADDRESS: u8 = 0x71;
/// How many lit zones the card is written for.
const ZONES: u8 = 4;

const REG_COLOR: u8 = 0x40;
const REG_MODE: u8 = 0x88;
const REG_COLOR_LEFT_MID: u8 = 0xB0;
const REG_COLOR_RIGHT: u8 = 0xB1;

const MODE_STATIC: u8 = 0x01;
const MODE_BREATHING: u8 = 0x02;
const MODE_COLOR_CYCLE: u8 = 0x03;
const MODE_FLASHING: u8 = 0x04;
const MODE_WAVE: u8 = 0x07;
const SPEED_NORMAL: u8 = 0x02;
const BRIGHTNESS_MAX: u8 = 0x63;

/// Whether the chip is there: it is sent `AB 00 ..` and answers with `AB` first (and not four times `AB`, which is a bus that echoes).
pub fn probe(bus: &mut dyn I2c) -> bool {
    probe_detail(bus).is_ok()
}

/// The same, saying what went wrong (for the log).
pub fn probe_detail(bus: &mut dyn I2c) -> Result<(), String> {
    bus.write(ADDRESS, &[0xAB, 0, 0, 0, 0, 0, 0, 0])
        .map_err(|e| format!("the probe could not be sent ({e})"))?;
    let r = bus.read(ADDRESS, 4).map_err(|e| format!("the answer could not be read ({e})"))?;
    if r.len() >= 4 && r[0] == 0xAB && !(r[1] == 0xAB && r[2] == 0xAB && r[3] == 0xAB) {
        Ok(())
    } else {
        Err(format!("the chip answered {r:02X?}"))
    }
}

/// What the card is lit with.
#[derive(Default)]
pub struct Fusion {
    colors: [[u8; 3]; ZONES as usize],
}

impl Fusion {
    fn zone(&mut self, bus: &mut dyn I2c, zone: u8, mode: u8, color: [u8; 3], brightness: u8) -> Result<(), String> {
        self.colors[zone as usize] = color;
        bus.write(ADDRESS, &[REG_MODE, mode, SPEED_NORMAL, brightness, 0, zone + 1, 0, 0])?;
        let c = &self.colors;
        let packet: [u8; 8] = match zone {
            0 | 1 => [REG_COLOR_LEFT_MID, mode, c[0][0], c[0][1], c[0][2], c[1][0], c[1][1], c[1][2]],
            2 => [REG_COLOR_RIGHT, mode, c[2][0], c[2][1], c[2][2], 0, 0, 0],
            _ => [REG_COLOR, color[0], color[1], color[2], zone + 1, 0, 0, 0],
        };
        bus.write(ADDRESS, &packet)
    }

    /// Lights the whole card as `light` says, with the chip's own effects where it has one that fits.
    pub fn set(&mut self, bus: &mut dyn I2c, light: &Light) -> Result<(), String> {
        let level = (light.brightness.min(100) as u16 * BRIGHTNESS_MAX as u16 / 100) as u8;
        let (mode, brightness) = match light.effect {
            Effect::Off => (MODE_STATIC, 0),
            Effect::Static => (MODE_STATIC, level),
            Effect::Breathing => (MODE_BREATHING, BRIGHTNESS_MAX),
            Effect::Strobe => (MODE_FLASHING, level),
            Effect::ColorCycle => (MODE_COLOR_CYCLE, level),
            Effect::Rainbow => (MODE_WAVE, level),
            // drawn by Nordath Control, frame after frame (see `frame`)
            Effect::Starry => return self.frame(bus, light, 0.0),
        };
        for zone in 0..ZONES {
            self.zone(bus, zone, mode, light.color, brightness)?;
        }
        Ok(())
    }

    /// One picture of an effect that the chip cannot do, zone by zone.
    pub fn frame(&mut self, bus: &mut dyn I2c, light: &Light, seconds: f32) -> Result<(), String> {
        let level = (light.brightness.min(100) as u16 * BRIGHTNESS_MAX as u16 / 100) as u8;
        let colors = effects::frame(*light, ZONES as usize, seconds);
        for (zone, color) in colors.into_iter().enumerate() {
            self.zone(bus, zone as u8, MODE_STATIC, color, level)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Card {
        /// What the chip answers to the probe.
        answer: Vec<u8>,
        writes: Vec<(u8, Vec<u8>)>,
    }

    impl I2c for Card {
        fn write(&mut self, addr: u8, data: &[u8]) -> Result<(), String> {
            if addr != ADDRESS {
                return Err("no answer".into());
            }
            self.writes.push((addr, data.to_vec()));
            Ok(())
        }
        fn read(&mut self, addr: u8, len: usize) -> Result<Vec<u8>, String> {
            if addr != ADDRESS || self.answer.is_empty() {
                return Err("no answer".into());
            }
            Ok(self.answer.iter().copied().cycle().take(len).collect())
        }
    }

    fn card() -> Card {
        Card {
            answer: vec![0xAB, 0x01, 0x02, 0x03],
            ..Card::default()
        }
    }

    #[test]
    fn the_chip_is_found_by_its_answer_and_a_bus_that_echoes_is_not_taken_for_it() {
        assert!(probe(&mut card()));
        // nothing there
        assert!(!probe(&mut Card::default()));
        // the wrong first byte
        assert!(!probe(&mut Card {
            answer: vec![0x00, 1, 2, 3],
            ..Card::default()
        }));
        // a bus that gives back what it is sent: AB AB AB AB
        assert!(!probe(&mut Card {
            answer: vec![0xAB],
            ..Card::default()
        }));
    }

    #[test]
    fn a_static_colour_writes_the_mode_and_the_colours_of_every_zone() {
        let mut bus = card();
        let light = Light {
            effect: Effect::Static,
            color: [10, 20, 30],
            brightness: 100,
            ..Light::default()
        };
        Fusion::default().set(&mut bus, &light).unwrap();
        // two packets per zone, all of 8 bytes, all to the chip
        assert_eq!(bus.writes.len(), 8);
        assert!(bus.writes.iter().all(|(a, d)| *a == ADDRESS && d.len() == 8));
        assert_eq!(bus.writes[0].1, vec![0x88, 1, 2, 0x63, 0, 1, 0, 0]);
        // the first zone's colours go in the packet of the left and middle zones
        assert_eq!(bus.writes[1].1[..5], [0xB0, 1, 10, 20, 30]);
        // the third zone has a packet of its own, the fourth the general one
        assert_eq!(bus.writes[5].1[..5], [0xB1, 1, 10, 20, 30]);
        assert_eq!(bus.writes[7].1[..5], [0x40, 10, 20, 30, 4]);
    }

    #[test]
    fn off_is_a_dark_static_and_breathing_is_at_full_brightness() {
        let mut bus = card();
        Fusion::default()
            .set(
                &mut bus,
                &Light {
                    effect: Effect::Off,
                    ..Light::default()
                },
            )
            .unwrap();
        assert_eq!(bus.writes[0].1[1], MODE_STATIC);
        assert_eq!(bus.writes[0].1[3], 0);
        let mut bus = card();
        Fusion::default()
            .set(
                &mut bus,
                &Light {
                    effect: Effect::Breathing,
                    brightness: 10,
                    ..Light::default()
                },
            )
            .unwrap();
        assert_eq!(bus.writes[0].1[1], MODE_BREATHING);
        assert_eq!(bus.writes[0].1[3], BRIGHTNESS_MAX);
    }

    #[test]
    fn the_chips_own_effects_pick_their_modes() {
        for (effect, mode) in [
            (Effect::Strobe, MODE_FLASHING),
            (Effect::ColorCycle, MODE_COLOR_CYCLE),
            (Effect::Rainbow, MODE_WAVE),
        ] {
            let mut bus = card();
            Fusion::default()
                .set(
                    &mut bus,
                    &Light {
                        effect,
                        ..Light::default()
                    },
                )
                .unwrap();
            assert_eq!(bus.writes[0].1[1], mode, "{effect:?}");
        }
    }

    #[test]
    fn starry_night_is_drawn_zone_by_zone_in_static_mode() {
        let mut bus = card();
        let light = Light {
            effect: Effect::Starry,
            color: [255, 255, 255],
            color2: [0, 0, 255],
            brightness: 100,
        };
        Fusion::default().set(&mut bus, &light).unwrap();
        assert_eq!(bus.writes.len(), 8);
        assert!(bus.writes.iter().step_by(2).all(|(_, d)| d[0] == REG_MODE && d[1] == MODE_STATIC));
    }
}
