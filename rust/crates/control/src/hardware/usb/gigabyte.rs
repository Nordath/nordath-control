// Copyright (C) 2026 the Nordath Control contributors (AUTHORS.md). SPDX-License-Identifier: GPL-3.0-only
//! The lighting of Gigabyte's motherboards (RGB Fusion 2, an ITE chip on USB). Protocol: liquidctl (`rgb_fusion2.py`), its list of chips from OpenRGB. The
//! command that writes the setting into the chip for good is never sent.

use super::{dimmed, Effect, Gear, Hid, Light};

const REPORT: u8 = 0xCC;
const LEN: usize = 64;

pub struct Fusion {
    hid: Box<dyn Hid>,
}

impl Fusion {
    pub fn open(hid: Box<dyn Hid>) -> Result<Fusion, String> {
        let mut f = Fusion { hid };
        f.send(&[0x60])?;
        let a = f.hid.feature(REPORT, LEN)?;
        // one of the chips gives 0 for the number of its report
        match a.get(..2) {
            Some([REPORT | 0x00, 0x01]) => Ok(f),
            _ => Err("it answered something else".into()),
        }
    }

    fn send(&mut self, bytes: &[u8]) -> Result<(), String> {
        let mut p = [0u8; LEN];
        p[0] = REPORT;
        p[1..1 + bytes.len()].copy_from_slice(bytes);
        self.hid.set_feature(&p)
    }
}

impl Gear for Fusion {
    fn lit(&self) -> bool {
        true
    }

    fn light(&mut self, l: &Light) -> Result<(), String> {
        const PULSE: [u8; 6] = [0xB0, 0x04, 0xB0, 0x04, 0xF4, 0x01];
        const FLASH: [u8; 6] = [0x64, 0x00, 0x64, 0x00, 0xD0, 0x07];
        const CYCLE: [u8; 6] = [0x52, 0x03, 0xEE, 0x02, 0x00, 0x00];
        let level = l.brightness.min(100);
        // the mode, its brightness, its times, then how many colours, whether it swells, how many flashes
        let (mode, bright, times, tail) = match l.effect {
            Effect::Off => (1, 0, [0; 6], [0, 0, 0]),
            Effect::Static | Effect::Starry => (1, 90, [0; 6], [0, 0, 0]),
            Effect::Breathing => (2, 90, PULSE, [0, 1, 0]),
            Effect::Strobe => (3, 100, FLASH, [0, 1, 1]),
            Effect::ColorCycle | Effect::Rainbow => (4, level, CYCLE, [7, 0, 0]),
        };
        let [r, g, b] = if mode == 4 || l.effect == Effect::Off { [0; 3] } else { dimmed(l) };
        for zone in 0..8u8 {
            let mut p = [0u8; 32];
            (p[0], p[1]) = (0x20 + zone, 1 << zone);
            (p[10], p[11]) = (mode, bright);
            p[13..16].copy_from_slice(&[b, g, r]);
            p[21..27].copy_from_slice(&times);
            p[29..32].copy_from_slice(&tail);
            self.send(&p)?;
        }
        self.send(&[0x28, 0xFF])
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{light, Fake};
    use super::*;

    #[test]
    fn the_eight_zones_are_set_then_shown() {
        let f = Fake::default();
        f.0.lock().unwrap().features.insert(REPORT, vec![REPORT, 1, 7]);
        let mut g = Fusion::open(f.boxed()).unwrap();
        assert_eq!(f.sent()[0][..3], [0xCC, 0x60, 0]);
        g.light(&light(Effect::Breathing)).unwrap();
        let sent = f.sent();
        assert_eq!(sent.len(), 9);
        assert!(sent.iter().all(|p| p.len() == 64 && p[0] == 0xCC && p[1] != 0x5E));
        // liquidctl's packet for a pulse, on the third zone
        assert_eq!(
            sent[2][..33],
            [
                0xCC, 0x22, 0x04, 0, 0, 0, 0, 0, 0, 0, 0, 2, 90, 0, 25, 50, 100, 0, 0, 0, 0, 0, 0xB0, 0x04, 0xB0, 0x04, 0xF4, 0x01, 0, 0,
                0, 1, 0
            ]
        );
        assert_eq!(sent[8][..3], [0xCC, 0x28, 0xFF]);
    }
}
