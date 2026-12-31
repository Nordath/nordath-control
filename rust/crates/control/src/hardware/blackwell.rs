// Copyright (C) 2026 the Nordath Control contributors (AUTHORS.md). SPDX-License-Identifier: GPL-3.0-only
//! The lighting of Gigabyte's RTX 50 cards: another chip than the one of `fusion.rs`, at another address (`0x75`), with packets of 64 bytes. The protocol and
//! the list of cards are OpenRGB's (`GigabyteRGBFusion2BlackwellGPUController`).
//!
//! The same rules as there: only a card of the list is asked, nothing is set unless the chip answered its question, and the command that saves the
//! setting into the chip is never sent.

use super::fusion::I2c;
use super::{effects, Effect, Light};

pub const ADDRESS: u8 = 0x75;
const PACKET: usize = 64;
/// Sets a mode: the chip takes no more than nine a second.
const SET: u8 = 0x12;
/// Sets a colour at once, for the effects drawn by us.
const DIRECT: u8 = 0x16;
const NORMAL_SPEED: u8 = 3;
const BRIGHTEST: u8 = 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    /// One lit logo.
    Single,
    Gaming,
    Waterforce,
    AorusWaterforce,
    /// The AORUS RTX 5090 D V2 MASTER ICE, which has no direct colours.
    NoDirect,
}

impl Layout {
    /// The zones that are written: Gigabyte's own program sends as many, even where fewer are lit.
    fn zones(self) -> std::ops::Range<u8> {
        match self {
            Layout::Single => 0..1,
            Layout::Gaming | Layout::NoDirect => 0..6,
            Layout::Waterforce => 0..3,
            Layout::AorusWaterforce => 1..5,
        }
    }
}

/// The layout of a card by its device and subsystem numbers (Gigabyte's, `1458`), for the cards that have this chip.
pub fn layout(device: u16, subsystem: u16) -> Option<Layout> {
    // a subsystem number says nothing by itself: only with a chip of the RTX 50 series
    if !(0x2B80..=0x2FFF).contains(&device) {
        return None;
    }
    Some(match subsystem {
        0x4191 | 0x4192 | 0x4193 | 0x4184 | 0x417D | 0x4185 | 0x4180 | 0x4182 | 0x417F | 0x4179 => Layout::Single,
        0x4174 | 0x4181 | 0x4176 | 0x416F | 0x4171 | 0x416E | 0x4199 | 0x4178 | 0x418C => Layout::Gaming,
        0x418B | 0x4172 => Layout::Waterforce,
        0x418A => Layout::AorusWaterforce,
        0x41CA => Layout::NoDirect,
        _ => return None,
    })
}

pub struct Blackwell {
    layout: Layout,
}

impl Blackwell {
    /// Asks the chip who it is.
    pub fn open(bus: &mut dyn I2c, layout: Layout) -> Result<Blackwell, String> {
        let mut ask = [0u8; PACKET];
        (ask[0], ask[1]) = (0x10, 0x01);
        bus.write(ADDRESS, &ask)
            .map_err(|e| format!("the question could not be sent ({e})"))?;
        let r = bus.read(ADDRESS, 4).map_err(|e| format!("the answer could not be read ({e})"))?;
        match r[..] {
            [0x01, 0x01 | 0x02, 0x01, ..] => Ok(Blackwell { layout }),
            _ => Err(format!("the chip answered {r:02X?}")),
        }
    }

    fn zone(&self, bus: &mut dyn I2c, kind: u8, zone: u8, mode: u8, brightness: u8, c: [u8; 3]) -> Result<(), String> {
        let mut p = [0u8; PACKET];
        p[..10].copy_from_slice(&[kind, 0x01, mode, NORMAL_SPEED, brightness, c[0], c[1], c[2], 0, zone]);
        bus.write(ADDRESS, &p)
    }

    pub fn set(&self, bus: &mut dyn I2c, light: &Light) -> Result<(), String> {
        let level = (light.brightness.min(100) as u16 * BRIGHTEST as u16).div_ceil(100).max(1) as u8;
        let (mode, brightness) = match light.effect {
            Effect::Off => (0, level),
            // the chip has ten steps of brightness only: the colour is told as it is to be seen, as on the other lights
            Effect::Static => (1, BRIGHTEST),
            Effect::Breathing => (2, BRIGHTEST),
            Effect::Strobe => (3, level),
            Effect::ColorCycle => (5, level),
            // a card with one lit logo has nothing for a wave to move along
            Effect::Rainbow if self.layout == Layout::Single => (5, level),
            Effect::Rainbow => (6, level),
            Effect::Starry => return self.frame(bus, light, 0.0),
        };
        let color = if light.effect == Effect::Static {
            effects::frame(*light, 1, 0.0)[0]
        } else {
            light.color
        };
        for zone in self.layout.zones() {
            self.zone(bus, SET, zone, mode, brightness, color)?;
        }
        Ok(())
    }

    /// One picture of an effect the chip does not have.
    pub fn frame(&self, bus: &mut dyn I2c, light: &Light, seconds: f32) -> Result<(), String> {
        let zones = self.layout.zones();
        let (kind, mode) = if self.layout == Layout::NoDirect { (SET, 1) } else { (DIRECT, 0) };
        // the colours carry the brightness already
        for (zone, c) in zones.clone().zip(effects::frame(*light, zones.len(), seconds)) {
            self.zone(bus, kind, zone, mode, BRIGHTEST, c)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Card {
        answer: Vec<u8>,
        writes: Vec<Vec<u8>>,
    }

    impl I2c for Card {
        fn write(&mut self, addr: u8, data: &[u8]) -> Result<(), String> {
            assert_eq!((addr, data.len()), (ADDRESS, 64));
            assert_ne!(data[0], 0x13, "never saved into the chip");
            self.writes.push(data.to_vec());
            Ok(())
        }
        fn read(&mut self, addr: u8, _: usize) -> Result<Vec<u8>, String> {
            assert_eq!(addr, ADDRESS);
            Ok(self.answer.clone())
        }
    }

    fn card(answer: [u8; 4]) -> Card {
        Card {
            answer: answer.to_vec(),
            writes: vec![],
        }
    }

    fn light(effect: Effect) -> Light {
        Light {
            effect,
            color: [255, 100, 0],
            color2: [0; 3],
            brightness: 50,
        }
    }

    #[test]
    fn only_the_cards_of_the_list_have_the_chip() {
        assert_eq!(layout(0x2B85, 0x416F), Some(Layout::Gaming));
        assert_eq!(layout(0x2684, 0x416F), None, "the number of an older card");
        assert_eq!(layout(0x2B85, 0x9999), None);
    }

    #[test]
    fn a_chip_that_answers_something_else_is_left_alone() {
        for bad in [[0, 0, 0, 0], [0xFF; 4], [0x10, 1, 0, 0], [1, 3, 1, 0]] {
            let mut c = card(bad);
            assert!(Blackwell::open(&mut c, Layout::Gaming).is_err());
            assert_eq!(c.writes.len(), 1, "only the question");
        }
    }

    #[test]
    fn a_colour_is_written_to_each_zone() {
        let mut c = card([1, 1, 1, 0]);
        let b = Blackwell::open(&mut c, Layout::Gaming).unwrap();
        c.writes.clear();
        b.set(&mut c, &light(Effect::Static)).unwrap();
        assert_eq!(c.writes.len(), 6);
        assert_eq!(c.writes[5][..12], [0x12, 1, 1, 3, 10, 128, 50, 0, 0, 5, 0, 0]);
        c.writes.clear();
        b.set(&mut c, &light(Effect::Off)).unwrap();
        assert_eq!(c.writes[0][..3], [0x12, 1, 0]);
        c.writes.clear();
        b.set(&mut c, &light(Effect::Breathing)).unwrap();
        assert_eq!(c.writes[0][2..5], [2, 3, 10]);
    }

    #[test]
    fn stars_are_drawn_with_direct_colours_where_there_are_some() {
        for (l, head, zones) in [
            (Layout::Gaming, [0x16, 1, 0], 6),
            (Layout::NoDirect, [0x12, 1, 1], 6),
            (Layout::AorusWaterforce, [0x16, 1, 0], 4),
        ] {
            let mut c = card([1, 1, 1, 0]);
            let b = Blackwell::open(&mut c, l).unwrap();
            c.writes.clear();
            b.frame(&mut c, &light(Effect::Starry), 1.0).unwrap();
            assert_eq!((c.writes.len(), &c.writes[0][..3]), (zones, &head[..]));
        }
        assert_eq!(Layout::AorusWaterforce.zones(), 1..5);
    }
}
