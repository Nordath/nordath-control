// Copyright (C) 2026 the Nordath Control contributors (AUTHORS.md). SPDX-License-Identifier: GPL-3.0-only
//! ASUS's lighting controllers that are not the motherboard's own (that one is `aura.rs`): the ROG liquid coolers that speak the same way, and the older
//! boards' controllers, which light the addressable headers alone. Protocol: OpenRGB (`AsusAuraUSBController`).

use super::{dimmed, Effect, Gear, Hid, Light};
use crate::hardware::aura::{mode, Aura, Pipe};

struct Through(Box<dyn Hid>);

impl Pipe for Through {
    fn write(&mut self, packet: &[u8; 65]) -> Result<(), String> {
        self.0.write(packet)
    }
    fn read(&mut self, timeout_ms: i32) -> Option<[u8; 65]> {
        let got = self.0.read(timeout_ms)?;
        let mut out = [0u8; 65];
        let n = got.len().min(65);
        out[..n].copy_from_slice(&got[..n]);
        Some(out)
    }
}

pub struct Cooler(Aura);

impl Cooler {
    pub fn open(hid: Box<dyn Hid>) -> Result<Cooler, String> {
        Aura::open(Box::new(Through(hid))).map(Cooler)
    }
}

impl Gear for Cooler {
    fn lit(&self) -> bool {
        true
    }
    fn light(&mut self, l: &Light) -> Result<(), String> {
        self.0.set(l.effect, l.color, l.brightness)
    }
}

pub struct Addressable {
    hid: Box<dyn Hid>,
    headers: u8,
}

impl Addressable {
    pub fn open(mut hid: Box<dyn Hid>) -> Result<Addressable, String> {
        while hid.read(10).is_some() {}
        let mut ask = [0u8; 65];
        (ask[0], ask[1]) = (0xEC, 0xB0);
        hid.write(&ask)?;
        let a = hid.read(500).ok_or("it did not answer")?;
        // the table starts at byte 4: its third is the number of headers
        match (a.get(1), a.get(4 + 2)) {
            (Some(0x30), Some(&headers @ 1..=8)) => Ok(Addressable { hid, headers }),
            _ => Err("it answered something else".into()),
        }
    }
}

impl Gear for Addressable {
    fn lit(&self) -> bool {
        true
    }
    fn light(&mut self, l: &Light) -> Result<(), String> {
        let c = if l.effect == Effect::Off { [0; 3] } else { dimmed(l) };
        for header in 0..self.headers {
            let mut p = [0u8; 65];
            p[..8].copy_from_slice(&[0xEC, 0x3B, header, 0, mode(l.effect), c[0], c[1], c[2]]);
            self.hid.write(&p)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{light, Fake};
    use super::*;

    #[test]
    fn every_header_of_an_older_board_gets_the_effect_and_its_colour() {
        let f = Fake::answering(&[(&[0xEC, 0xB0], &[0xEC, 0x30, 0, 0, 0, 0, 2, 0])]);
        let mut a = Addressable::open(f.boxed()).unwrap();
        f.sent();
        a.light(&light(Effect::Breathing)).unwrap();
        let sent = f.sent();
        assert_eq!(sent.len(), 2);
        assert_eq!(sent[1][..8], [0xEC, 0x3B, 1, 0, 2, 100, 50, 25]);
        assert_eq!(sent[0].len(), 65);
    }

    #[test]
    fn a_table_that_makes_no_sense_is_refused() {
        let f = Fake::answering(&[(&[0xEC, 0xB0], &[0xEC, 0x30, 0, 0, 0, 0, 200, 0])]);
        assert!(Addressable::open(f.boxed()).is_err());
    }
}
