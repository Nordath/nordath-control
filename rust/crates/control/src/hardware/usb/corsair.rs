// Copyright (C) 2026 the Nordath Control contributors (AUTHORS.md). SPDX-License-Identifier: GPL-3.0-only
//! Corsair's Commander Pro (six fans, two strips) and Lighting Nodes. Protocol: liquidctl (`commander_pro.py`). A command is answered by 16 bytes, the first
//! of which is 0 when it was understood. The hub has no way back to an automatic mode: its fans are left at a safe speed.

use super::{dimmed, Effect, Gear, Hid, HubFan, Light, Taken};

const FIRMWARE: u8 = 0x02;
const FAN_MODES: u8 = 0x20;
const FAN_RPM: u8 = 0x21;
const FAN_DUTY: u8 = 0x23;
const LED_COMMIT: u8 = 0x33;
const LED_BEGIN: u8 = 0x34;
const LED_EFFECT: u8 = 0x35;
const LED_RESET: u8 = 0x37;
const LED_STATE: u8 = 0x38;
/// The most lamps on a strip.
const LEDS: u8 = 204;

pub struct Corsair {
    hid: Box<dyn Hid>,
    strips: u8,
    /// The outputs with a fan on them.
    connected: Vec<usize>,
    asked: [Option<u8>; 6],
    taken: Taken,
}

impl Corsair {
    pub fn open(hid: Box<dyn Hid>, fans: usize, strips: u8) -> Result<Corsair, String> {
        let mut c = Corsair {
            hid,
            strips,
            connected: Vec::new(),
            asked: [None; 6],
            taken: Taken::default(),
        };
        c.ask(FIRMWARE, &[])?;
        if fans > 0 {
            let modes = c.ask(FAN_MODES, &[])?;
            // 1 is a fan driven by its voltage, 2 one by its own wire
            c.connected = (0..fans.min(6)).filter(|i| matches!(modes.get(1 + i), Some(1 | 2))).collect();
        }
        Ok(c)
    }

    fn ask(&mut self, command: u8, data: &[u8]) -> Result<Vec<u8>, String> {
        // an answer left from before would be taken for this one's
        while self.hid.read(0).is_some() {}
        let mut p = [0u8; 65];
        p[1] = command;
        p[2..2 + data.len()].copy_from_slice(data);
        self.hid.write(&p)?;
        let a = self.hid.read(500).ok_or("it did not answer")?;
        match a.first() {
            Some(0) => Ok(a),
            _ => Err(format!("it refused the command {command:#04x}")),
        }
    }
}

impl Gear for Corsair {
    fn lit(&self) -> bool {
        self.strips > 0
    }

    fn light(&mut self, l: &Light) -> Result<(), String> {
        const MEDIUM: u8 = 1;
        let (mode, color) = match l.effect {
            Effect::Off => (4, Some([0; 3])),
            Effect::Static | Effect::Starry => (4, Some(dimmed(l))),
            Effect::Breathing => (2, Some(dimmed(l))),
            Effect::Strobe => (8, Some(dimmed(l))),
            Effect::ColorCycle => (1, None),
            Effect::Rainbow => (0, None),
        };
        for strip in 0..self.strips {
            self.ask(LED_RESET, &[strip])?;
            self.ask(LED_BEGIN, &[strip])?;
            // 1: the hub plays the effect itself
            self.ask(LED_STATE, &[strip, 1])?;
            let c = color.unwrap_or_default();
            // without a colour, the hub picks its own
            let own = color.is_none() as u8;
            self.ask(LED_EFFECT, &[strip, 0, LEDS, mode, MEDIUM, 1, own, 0xFF, c[0], c[1], c[2]])?;
        }
        self.ask(LED_COMMIT, &[0xFF]).map(|_| ())
    }

    fn has_fans(&self) -> bool {
        !self.connected.is_empty()
    }

    fn fans(&mut self) -> Vec<HubFan> {
        let mut answers = true;
        let connected = self.connected.clone();
        connected
            .into_iter()
            .map(|channel| {
                // a hub that went silent is asked once and not six times: every other fan of the PC waits for this
                let answer = if answers { self.ask(FAN_RPM, &[channel as u8]).ok() } else { None };
                answers = answer.is_some();
                HubFan {
                    channel,
                    rpm: answer.and_then(|a| Some(u16::from_be_bytes([*a.get(1)?, *a.get(2)?]) as u32)),
                    percent: self.asked[channel],
                }
            })
            .collect()
    }

    fn set_fan(&mut self, channel: usize, percent: Option<u8>) -> Result<(), String> {
        if !self.connected.contains(&channel) {
            return Err("No such fan.".into());
        }
        let Some(p) = self.taken.ask(channel, percent, self.asked[channel]) else {
            return Ok(());
        };
        self.ask(FAN_DUTY, &[channel as u8, p])?;
        self.asked[channel] = Some(p);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{light, Fake};
    use super::*;

    fn hub() -> (Fake, Corsair) {
        let f = Fake::answering(&[
            (&[0, FIRMWARE], &[0, 0, 9, 212]),
            (&[0, FAN_MODES], &[0, 2, 0, 1, 0, 0, 0]),
            (&[0, FAN_RPM, 2], &[0, 0x04, 0x00]),
            (&[0], &[0, 0, 0]),
        ]);
        let c = Corsair::open(f.boxed(), 6, 2).unwrap();
        f.sent();
        (f, c)
    }

    #[test]
    fn only_the_outputs_with_a_fan_are_shown() {
        let (_, mut c) = hub();
        let fans = c.fans();
        assert_eq!(fans.iter().map(|f| f.channel).collect::<Vec<_>>(), [0, 2]);
        assert_eq!((fans[1].rpm, fans[1].percent), (Some(1024), None));
        assert!(c.set_fan(1, Some(50)).is_err());
    }

    #[test]
    fn a_fan_is_driven_then_left_at_a_safe_speed() {
        let (f, mut c) = hub();
        c.set_fan(0, None).unwrap();
        assert!(f.sent().is_empty(), "a fan that was not taken is not touched");
        c.set_fan(0, Some(35)).unwrap();
        c.set_fan(0, None).unwrap();
        let sent = f.sent();
        assert_eq!((&sent[0][..4], &sent[1][..4]), (&[0, 0x23, 0, 35][..], &[0, 0x23, 0, 60][..]));
        assert_eq!(sent[0].len(), 65);
    }

    #[test]
    fn both_strips_get_the_effect_then_it_is_shown() {
        let (f, mut c) = hub();
        c.light(&light(Effect::Static)).unwrap();
        let sent = f.sent();
        assert_eq!(
            sent.iter().map(|p| p[1]).collect::<Vec<_>>(),
            [0x37, 0x34, 0x38, 0x35, 0x37, 0x34, 0x38, 0x35, 0x33]
        );
        assert_eq!(sent[7][2..13], [1, 0, 204, 4, 1, 1, 0, 0xFF, 100, 50, 25]);
    }

    #[test]
    fn a_hub_that_goes_silent_is_asked_once_a_round() {
        let (f, mut c) = hub();
        f.0.lock().unwrap().answers.clear();
        assert!(c.fans().iter().all(|f| f.rpm.is_none()));
        assert_eq!(f.sent().len(), 1);
    }

    #[test]
    fn a_refusal_is_an_error() {
        let f = Fake::answering(&[(&[0], &[1])]);
        assert!(Corsair::open(f.boxed(), 6, 2).is_err());
    }
}
