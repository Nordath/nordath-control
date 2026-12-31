// Copyright (C) 2026 the Nordath Control contributors (AUTHORS.md). SPDX-License-Identifier: GPL-3.0-only
//! Lit devices that follow the USB standard for them (HID Lighting and Illumination, usage page 0x59): the one Windows calls Dynamic Lighting. Written from
//! the standard itself (HID Usage Tables, "Lighting And Illumination Page"). The device says how many lamps it has, is told to stop its own effect, then
//! takes a colour for a run of lamps or for eight of them at a time.

use super::{effects, Effect, Gear, Hid, Light};
use std::collections::HashMap;
use std::time::Duration;

// what each report is for, on page 0x59
const ATTRIBUTES: u8 = 0x02;
const MULTI_UPDATE: u8 = 0x50;
const RANGE_UPDATE: u8 = 0x60;
const CONTROL: u8 = 0x70;
/// The last report of a picture: the device shows it.
const COMPLETE: u8 = 1;
/// How many lamps a multi-update carries.
const AT_ONCE: usize = 8;
/// No device needs more, and a wrong number would keep the bus busy.
const MAX_LAMPS: u16 = 1024;

pub struct Lamps {
    hid: Box<dyn Hid>,
    reports: HashMap<u8, u8>,
    lamps: u16,
    pace: Duration,
}

/// The report id of each use of the lighting page, from the device's report descriptor.
fn reports(descriptor: &[u8]) -> HashMap<u8, u8> {
    let mut out = HashMap::new();
    let (mut page, mut usage, mut id) = (0u32, None, 0u8);
    let mut open: Vec<Option<u8>> = Vec::new();
    let mut i = 0;
    while i < descriptor.len() {
        let head = descriptor[i];
        if head == 0xFE {
            // a long item: its size follows
            i += 3 + descriptor.get(i + 1).copied().unwrap_or(0) as usize;
            continue;
        }
        let size = [0, 1, 2, 4][(head & 3) as usize];
        let Some(data) = descriptor.get(i + 1..i + 1 + size) else { break };
        let value = data.iter().rev().fold(0u32, |v, b| (v << 8) | *b as u32);
        i += 1 + size;
        match head & 0xFC {
            0x04 => page = value,
            0x84 => id = value as u8,
            0x08 => {
                // a long usage carries its page
                let (p, u) = if size == 4 { (value >> 16, value & 0xFFFF) } else { (page, value) };
                usage = (p == 0x59 && u <= 0xFF).then_some(u as u8);
            }
            0xA0 => {
                open.push(usage.take());
            }
            0xC0 => {
                open.pop();
            }
            // a feature: it belongs to the closest collection of the page
            0xB0 => {
                if let Some(u) = open.iter().rev().flatten().next() {
                    out.entry(*u).or_insert(id);
                }
                usage = None;
            }
            0x80 | 0x90 => usage = None,
            _ => {}
        }
    }
    out
}

impl Lamps {
    pub fn open(mut hid: Box<dyn Hid>) -> Result<Lamps, String> {
        let reports = reports(&hid.descriptor()?);
        if ![ATTRIBUTES, RANGE_UPDATE, CONTROL].iter().all(|u| reports.contains_key(u)) {
            return Err("it does not describe its lamps as the standard asks".into());
        }
        let a = hid.feature(reports[&ATTRIBUTES], 64)?;
        let count = match a.get(1..23) {
            Some(b) => u16::from_le_bytes([b[0], b[1]]),
            None => return Err("its answer is too short".into()),
        };
        if count == 0 || count > MAX_LAMPS {
            return Err(format!("it says it has {count} lamps"));
        }
        let least = u32::from_le_bytes([a[19], a[20], a[21], a[22]]);
        Ok(Lamps {
            hid,
            reports,
            lamps: count,
            // many lamps take many reports: slower than the device could, so that its keys or its knobs are never late
            pace: Duration::from_micros(least.min(1_000_000) as u64).max(Duration::from_millis(if count > 64 { 120 } else { 66 })),
        })
    }

    fn own(&mut self, device: bool) -> Result<(), String> {
        self.hid.set_feature(&[self.reports[&CONTROL], device as u8])
    }

    /// Every lamp in one colour.
    fn all(&mut self, c: [u8; 3]) -> Result<(), String> {
        let [last_low, last_high] = (self.lamps - 1).to_le_bytes();
        self.hid.set_feature(&[
            self.reports[&RANGE_UPDATE],
            COMPLETE,
            0,
            0,
            last_low,
            last_high,
            c[0],
            c[1],
            c[2],
            0xFF,
        ])
    }
}

impl Gear for Lamps {
    fn lit(&self) -> bool {
        true
    }

    fn light(&mut self, light: &Light) -> Result<(), String> {
        self.own(false)?;
        self.frame(light, 0.0)
    }

    /// The standard has no effects: all that move are drawn by us.
    fn drawn(&self, effect: Effect) -> bool {
        !matches!(effect, Effect::Static | Effect::Off)
    }

    fn frame(&mut self, light: &Light, seconds: f32) -> Result<(), String> {
        let Some(&multi) = self.reports.get(&MULTI_UPDATE) else {
            return self.all(effects::frame(*light, 1, seconds)[0]);
        };
        if !matches!(light.effect, Effect::Rainbow | Effect::Starry) {
            return self.all(effects::frame(*light, 1, seconds)[0]);
        }
        let colors = effects::frame(*light, self.lamps as usize, seconds);
        let rounds = colors.len().div_ceil(AT_ONCE);
        for (n, some) in colors.chunks(AT_ONCE).enumerate() {
            let mut r = [0u8; 3 + AT_ONCE * 6];
            (r[0], r[1]) = (multi, some.len() as u8);
            r[2] = if n + 1 == rounds { COMPLETE } else { 0 };
            for (i, c) in some.iter().enumerate() {
                let lamp = ((n * AT_ONCE + i) as u16).to_le_bytes();
                r[3 + i * 2..5 + i * 2].copy_from_slice(&lamp);
                let at = 3 + AT_ONCE * 2 + i * 4;
                r[at..at + 4].copy_from_slice(&[c[0], c[1], c[2], 0xFF]);
            }
            self.hid.set_feature(&r)?;
        }
        Ok(())
    }

    fn pace(&self) -> Duration {
        self.pace
    }

    fn release_light(&mut self) {
        let _ = self.own(true);
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{light, Fake};
    use super::*;

    /// A device with its reports numbered in its own way.
    fn device(lamps: u16) -> Fake {
        let mut d = vec![0x05, 0x59, 0x09, 0x01, 0xA1, 0x01];
        for (usage, id) in [
            (ATTRIBUTES, 11u8),
            (0x20, 12),
            (0x22, 13),
            (MULTI_UPDATE, 14),
            (RANGE_UPDATE, 15),
            (CONTROL, 16),
        ] {
            // the lamps' fields have uses of their own inside, which are not reports
            d.extend([
                0x85, id, 0x09, usage, 0xA1, 0x02, 0x09, 0x03, 0x75, 0x10, 0x95, 0x01, 0xB1, 0x02, 0xC0,
            ]);
        }
        d.push(0xC0);
        let f = Fake::default();
        let mut attributes = vec![0u8; 23];
        attributes[0] = 11;
        attributes[1..3].copy_from_slice(&lamps.to_le_bytes());
        attributes[19..23].copy_from_slice(&10_000u32.to_le_bytes());
        {
            let mut g = f.0.lock().unwrap();
            g.descriptor = d;
            g.features.insert(11, attributes);
        }
        f
    }

    #[test]
    fn the_reports_are_found_by_their_use() {
        let r = reports(&device(1).0.lock().unwrap().descriptor);
        assert_eq!((r[&ATTRIBUTES], r[&MULTI_UPDATE], r[&RANGE_UPDATE], r[&CONTROL]), (11, 14, 15, 16));
        // a cut or strange descriptor is not a crash
        assert!(reports(&[0xFE]).is_empty() && reports(&[0x27, 1]).is_empty());
    }

    #[test]
    fn a_colour_is_one_report_for_all_the_lamps() {
        let f = device(300);
        let mut l = Lamps::open(f.boxed()).unwrap();
        assert!(f.sent().is_empty(), "opening it changes nothing");
        l.light(&light(Effect::Static)).unwrap();
        // the device's own effect first stops
        assert_eq!(f.sent(), [vec![16, 0], vec![15, 1, 0, 0, 0x2B, 0x01, 100, 50, 25, 0xFF]]);
        l.release_light();
        assert_eq!(f.sent(), [vec![16, 1]]);
    }

    #[test]
    fn the_rainbow_is_drawn_eight_lamps_at_a_time_and_shown_at_the_end() {
        let f = device(20);
        let mut l = Lamps::open(f.boxed()).unwrap();
        assert!(l.drawn(Effect::Rainbow) && l.drawn(Effect::Breathing) && !l.drawn(Effect::Static));
        l.frame(&light(Effect::Rainbow), 1.0).unwrap();
        let sent = f.sent();
        let heads: Vec<_> = sent.iter().map(|r| (r[0], r[1], r[2], r.len())).collect();
        assert_eq!(heads, [(14, 8, 0, 51), (14, 8, 0, 51), (14, 4, 1, 51)]);
        // the last four lamps
        assert_eq!(sent[2][3..11], [16, 0, 17, 0, 18, 0, 19, 0]);
    }

    #[test]
    fn a_device_that_counts_wrong_is_not_taken() {
        assert!(Lamps::open(device(0).boxed()).is_err());
        assert!(Lamps::open(device(60_000).boxed()).is_err());
    }
}
