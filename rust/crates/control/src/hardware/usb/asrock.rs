// Copyright (C) 2026 the Nordath Control contributors (AUTHORS.md). SPDX-License-Identifier: GPL-3.0-only
//! The lighting of ASRock's motherboards (Polychrome USB). Protocol: OpenRGB (`ASRockPolychromeUSBController`). The board says which zones it has and which
//! of them take green before red; that table is read and never written, and nothing is committed to the chip's memory.

use super::{dimmed, Effect, Gear, Hid, Light};

const SET_ZONE: u8 = 0x10;
const READ_HEADER: u8 = 0x14;
/// The count of a zone that is not there.
const ABSENT: u8 = 0x1E;
/// The addressable zones, where a rainbow can move.
const ADDRESSABLE: [u8; 3] = [2, 3, 7];

pub struct Polychrome {
    hid: Box<dyn Hid>,
    /// The zones that are there, and whether each takes green first.
    zones: Vec<(u8, bool)>,
}

impl Polychrome {
    pub fn open(mut hid: Box<dyn Hid>) -> Result<Polychrome, String> {
        while hid.read(10).is_some() {}
        let mut table = |which: u8| -> Result<Vec<u8>, String> {
            let mut p = [0u8; 65];
            (p[1], p[3]) = (READ_HEADER, which);
            hid.write(&p)?;
            let a = hid.read(500).ok_or("it did not answer")?;
            a.get(4..12).map(<[u8]>::to_vec).ok_or("its answer is too short".into())
        };
        let (counts, swapped, there) = (table(2)?, table(3)?[0], table(1)?[0]);
        let zones: Vec<(u8, bool)> = (0..8u8)
            .filter(|z| counts[*z as usize] != ABSENT && there >> z & 1 == 1)
            .map(|z| (z, swapped >> z & 1 == 1))
            .collect();
        if zones.is_empty() {
            return Err("it says it has no zone".into());
        }
        Ok(Polychrome { hid, zones })
    }
}

impl Gear for Polychrome {
    fn lit(&self) -> bool {
        true
    }

    fn light(&mut self, l: &Light) -> Result<(), String> {
        const SPEED: u8 = 0xE0;
        let [r, g, b] = dimmed(l);
        for (zone, swapped) in self.zones.clone() {
            let mode = match l.effect {
                Effect::Off => 0,
                Effect::Static | Effect::Starry => 1,
                Effect::Breathing => 2,
                Effect::Strobe => 3,
                Effect::Rainbow if ADDRESSABLE.contains(&zone) => 0x0E,
                Effect::ColorCycle | Effect::Rainbow => 4,
            };
            let (first, second) = if swapped { (g, r) } else { (r, g) };
            let mut p = [0u8; 65];
            p[1] = SET_ZONE;
            p[3..10].copy_from_slice(&[zone, mode, first, second, b, SPEED, 0xFF]);
            self.hid.write(&p)?;
            self.hid.read(100);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{light, Fake};
    use super::*;

    fn board(there: u8) -> Fake {
        Fake::answering(&[
            (&[0, 0x14, 0, 2], &[0, 0, 0, 0, 1, 0x1E, 60, 60, 1, 1, 1, 0x1E]),
            (&[0, 0x14, 0, 3], &[0, 0, 0, 0, 0b0000_0100, 0, 0, 0, 0, 0, 0, 0]),
            (&[0, 0x14, 0, 1], &[0, 0, 0, 0, there, 0, 0, 0, 0, 0, 0, 0]),
        ])
    }

    #[test]
    fn only_the_zones_that_are_there_are_lit_each_in_its_order_of_colours() {
        let f = board(0b1000_0111);
        let mut p = Polychrome::open(f.boxed()).unwrap();
        assert!(f.sent().iter().all(|p| p[1] == READ_HEADER));
        p.light(&light(Effect::Static)).unwrap();
        let sent = f.sent();
        assert_eq!(sent.len(), 2, "the second and the last say they are absent");
        assert_eq!(sent[0][..10], [0, 0x10, 0, 0, 1, 100, 50, 25, 0xE0, 0xFF]);
        assert_eq!(sent[1][..10], [0, 0x10, 0, 2, 1, 50, 100, 25, 0xE0, 0xFF]);
        p.light(&light(Effect::Rainbow)).unwrap();
        assert_eq!(f.sent().iter().map(|p| p[4]).collect::<Vec<_>>(), [4, 0x0E]);
    }

    #[test]
    fn a_board_without_zones_is_not_taken() {
        assert!(Polychrome::open(board(0).boxed()).is_err());
    }
}
