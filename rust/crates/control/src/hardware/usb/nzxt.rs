// Copyright (C) 2026 the Nordath Control contributors (AUTHORS.md). SPDX-License-Identifier: GPL-3.0-only
//! NZXT's Smart Device V2, RGB & Fan Controller and HUE 2. Protocol: liquidctl (`smart_device.py`). The device tells the state of its fans by itself, twice
//! a second, once it was started. It has no automatic mode: its fans are left at a safe speed.

use super::{dimmed, Effect, Gear, Hid, HubFan, Light, Taken};

const REPORT: usize = 64;

#[derive(Clone, Copy, Default)]
struct Now {
    there: bool,
    rpm: u32,
    percent: u8,
}

pub struct Nzxt {
    hid: Box<dyn Hid>,
    fans: usize,
    strips: u8,
    now: [Now; 3],
    taken: Taken,
}

impl Nzxt {
    pub fn open(hid: Box<dyn Hid>, fans: usize, strips: u8) -> Result<Nzxt, String> {
        let mut n = Nzxt {
            hid,
            fans: fans.min(3),
            strips,
            now: Default::default(),
            taken: Taken::default(),
        };
        if n.fans > 0 {
            // every half second, then: look for the fans
            n.write(&[0x60, 0x02, 0x01, 0xE8, 1, 0x01, 0xE8, 1])?;
            n.write(&[0x60, 0x03])?;
        }
        Ok(n)
    }

    fn write(&mut self, bytes: &[u8]) -> Result<(), String> {
        let mut p = [0u8; REPORT];
        p[..bytes.len()].copy_from_slice(bytes);
        self.hid.write(&p)
    }

    /// Reads what the device said since the last time.
    fn listen(&mut self) {
        // no more than a few seconds' worth: a device that never stops talking does not keep us
        for _ in 0..32 {
            let Some(r) = self.hid.read(0) else { return };
            if r.len() < 43 || r[..2] != [0x67, 0x02] {
                continue;
            }
            for (i, n) in self.now.iter_mut().enumerate() {
                *n = Now {
                    there: matches!(r[16 + i], 1 | 2),
                    rpm: u16::from_le_bytes([r[24 + 2 * i], r[25 + 2 * i]]) as u32,
                    percent: r[40 + i].min(100),
                };
            }
        }
    }
}

impl Gear for Nzxt {
    fn lit(&self) -> bool {
        self.strips > 0
    }

    fn light(&mut self, l: &Light) -> Result<(), String> {
        const NORMAL: u8 = 2;
        let (mode, color) = match l.effect {
            Effect::Off => (0, Some([0; 3])),
            Effect::Static | Effect::Starry => (0, Some(dimmed(l))),
            Effect::Breathing => (7, Some(dimmed(l))),
            Effect::Strobe => (6, Some(dimmed(l))),
            Effect::ColorCycle | Effect::Rainbow => (2, None),
        };
        for strip in 0..self.strips {
            let mut p = vec![0x28, 0x03, 1 << strip, 0, mode, NORMAL, 0, 0, color.is_some() as u8, 0];
            if let Some([r, g, b]) = color {
                p.extend([g, r, b]);
            }
            self.write(&p)?;
        }
        Ok(())
    }

    fn has_fans(&self) -> bool {
        self.fans > 0
    }

    fn fans(&mut self) -> Vec<HubFan> {
        self.listen();
        let there = self.now.iter().enumerate().take(self.fans).filter(|(_, n)| n.there);
        there
            .map(|(channel, n)| HubFan {
                channel,
                rpm: Some(n.rpm),
                percent: Some(n.percent),
            })
            .collect()
    }

    fn set_fan(&mut self, channel: usize, percent: Option<u8>) -> Result<(), String> {
        self.listen();
        if channel >= self.fans || !self.now[channel].there {
            return Err("No such fan.".into());
        }
        let Some(p) = self.taken.ask(channel, percent, Some(self.now[channel].percent)) else {
            return Ok(());
        };
        let mut packet = [0x62, 0x01, 1 << channel, 0, 0, 0];
        packet[3 + channel] = p;
        self.write(&packet)
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{light, Fake};
    use super::*;

    fn status(percent: u8) -> Vec<u8> {
        let mut r = vec![0u8; 64];
        r[..2].copy_from_slice(&[0x67, 0x02]);
        (r[17], r[26], r[27], r[41]) = (2, 0xE8, 0x03, percent);
        r
    }

    #[test]
    fn the_last_state_is_the_one_shown_and_a_fan_is_left_as_it_was() {
        let f = Fake::default();
        let mut n = Nzxt::open(f.boxed(), 3, 2).unwrap();
        assert_eq!(
            f.sent().iter().map(|p| (p[0], p[1], p.len())).collect::<Vec<_>>(),
            [(0x60, 2, 64), (0x60, 3, 64)]
        );
        assert!(n.fans().is_empty() && n.set_fan(1, Some(50)).is_err());
        f.0.lock().unwrap().waiting.extend([status(20), vec![1, 2], status(75)]);
        let fan = HubFan {
            channel: 1,
            rpm: Some(1000),
            percent: Some(75),
        };
        assert_eq!(n.fans(), [fan]);
        n.set_fan(1, Some(40)).unwrap();
        n.set_fan(1, None).unwrap();
        let sent = f.sent();
        assert_eq!(sent[0][..6], [0x62, 1, 2, 0, 40, 0]);
        assert_eq!(sent[1][..6], [0x62, 1, 2, 0, 75, 0]);
    }

    #[test]
    fn colours_go_green_first() {
        let f = Fake::default();
        let mut n = Nzxt::open(f.boxed(), 0, 2).unwrap();
        n.light(&light(Effect::Static)).unwrap();
        let sent = f.sent();
        assert_eq!(sent.len(), 2);
        assert_eq!(sent[1][..13], [0x28, 3, 2, 0, 0, 2, 0, 0, 1, 0, 50, 100, 25]);
    }
}
