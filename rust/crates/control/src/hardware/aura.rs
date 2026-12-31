// Copyright (C) 2026 the Nordath Control contributors (AUTHORS.md). SPDX-License-Identifier: GPL-3.0-only
//! The ASUS Aura LED controller on the motherboard (USB `0B05:19AF`): the board's own LEDs and the headers for RGB and addressable (ARGB) strips and
//! fans. The protocol was worked out by the OpenRGB project; only what Nordath Control needs is here: find the controller's lighting channels, then set an
//! effect and one colour on all of them. Nothing is written to the controller's memory, so a restart of the PC brings the board's own lighting back.
//!
//! Every packet is 65 bytes: the report id `0xEC`, a command, then its fields. The transport is a [`Pipe`] so that the packets can be tested.

use super::Effect;

pub const VID: u16 = 0x0B05;
/// The controllers of the boards, the newest one first (checked on `19AF`; the others speak the same way).
pub const PIDS: [u16; 5] = [0x19AF, 0x18F3, 0x1939, 0x1AA6, 0x1BED];
/// The controller's HID usage page and usage.
pub const USAGE_PAGE: u16 = 0xFF72;
pub const USAGE: u16 = 0x00A1;

const REPORT: u8 = 0xEC;
const REQUEST_FIRMWARE: u8 = 0x82;
const REQUEST_CONFIG: u8 = 0xB0;
const SELECT_CHANNEL_INFO: u8 = 0x31;
const REQUEST_CHANNEL_INFO: u8 = 0xB1;
const EFFECT: u8 = 0x35;
const EFFECT_COLOR: u8 = 0x36;
const COMMIT: u8 = 0x3F;
/// The most effect channels a controller has.
const MAX_CHANNELS: u8 = 16;
/// The colour packet's mask is 16 bits wide: that many LEDs at most.
const MAX_LEDS: usize = 16;

/// A way to talk to the controller: write a packet, read an answer (None when it did not come in time).
pub trait Pipe: Send {
    fn write(&mut self, packet: &[u8; 65]) -> Result<(), String>;
    fn read(&mut self, timeout_ms: i32) -> Option<[u8; 65]>;
}

pub struct Aura {
    pipe: Box<dyn Pipe>,
    /// The effect channels the controller reported.
    channels: Vec<u8>,
    /// How many LEDs the colour is written for.
    leds: usize,
    /// The firmware's name, for the list of what was found.
    pub firmware: String,
}

fn packet(bytes: &[u8]) -> [u8; 65] {
    let mut p = [0u8; 65];
    p[0] = REPORT;
    p[1..1 + bytes.len()].copy_from_slice(bytes);
    p
}

/// The wire byte of an effect (the names are OpenRGB's: flashing, spectrum cycle, rainbow, random flicker).
pub(super) fn mode(effect: Effect) -> u8 {
    match effect {
        Effect::Off => 0,
        Effect::Static => 1,
        Effect::Breathing => 2,
        Effect::Strobe => 3,
        Effect::ColorCycle => 4,
        Effect::Rainbow => 5,
        Effect::Starry => 13,
    }
}

impl Aura {
    /// Asks the controller what it has. An error says what did not answer as it should.
    pub fn open(mut pipe: Box<dyn Pipe>) -> Result<Aura, String> {
        while pipe.read(10).is_some() {}
        let mut ask = |bytes: &[u8], expect: u8| -> Result<[u8; 65], String> {
            pipe.write(&packet(bytes))?;
            let answer = pipe.read(500).ok_or("The Aura controller did not answer.")?;
            if answer[1] != expect {
                return Err(format!("The Aura controller answered {:#04x} to {:#04x}.", answer[1], bytes[0]));
            }
            Ok(answer)
        };
        let fw = ask(&[REQUEST_FIRMWARE], 0x02)?;
        let firmware = String::from_utf8_lossy(&fw[2..18])
            .trim_matches(|c: char| c == '\0' || c.is_whitespace())
            .to_string();
        let config = ask(&[REQUEST_CONFIG], 0x30)?;
        // the config table starts at byte 4 of the answer
        let (argb_headers, board_leds) = (config[4 + 0x02] as usize, config[4 + 0x1B] as usize);
        let mut channels = Vec::new();
        for channel in 0..MAX_CHANNELS {
            pipe.write(&packet(&[SELECT_CHANNEL_INFO, channel]))?;
            pipe.write(&packet(&[REQUEST_CHANNEL_INFO]))?;
            match pipe.read(500) {
                // the answer: the command, the channel, its type (0: there is none)
                Some(a) if a[1] == SELECT_CHANNEL_INFO && a[2] == channel && a[3] != 0 => channels.push(channel),
                _ => break,
            }
        }
        if channels.is_empty() {
            // the older ones do not say: their headers and the board's own LEDs are where OpenRGB found them
            let headers = argb_headers.min(MAX_CHANNELS as usize - 1) as u8;
            channels = if firmware.starts_with("AULA3-AR32") {
                (0..headers + (board_leds > 0) as u8).collect()
            } else {
                ((board_leds == 0) as u8..=headers).collect()
            };
        }
        if channels.is_empty() {
            return Err("The Aura controller reports no lighting channel.".into());
        }
        Ok(Aura {
            pipe,
            channels,
            leds: (board_leds + argb_headers).clamp(1, MAX_LEDS),
            firmware,
        })
    }

    /// Tells the controller to put the effects it was given into use (what OpenRGB sends after an effect).
    pub fn commit(&mut self) -> Result<(), String> {
        self.pipe.write(&packet(&[COMMIT, 0x55]))
    }

    /// Sets the effect on every channel, and for a plain colour (static, breathing) the colour on every LED, at `brightness` percent.
    pub fn set(&mut self, effect: Effect, color: [u8; 3], brightness: u8) -> Result<(), String> {
        for &channel in &self.channels {
            self.pipe.write(&packet(&[EFFECT, channel, 0x00, 0x00, mode(effect)]))?;
        }
        if effect.uses_color() {
            let scale = |c: u8| (c as u16 * brightness.min(100) as u16 / 100) as u8;
            let mask: u16 = ((1u32 << self.leds) - 1) as u16;
            let mut bytes = vec![EFFECT_COLOR, (mask >> 8) as u8, (mask & 0xFF) as u8, 0x00];
            for _ in 0..self.leds {
                bytes.extend(color.iter().map(|c| scale(*c)));
            }
            self.pipe.write(&packet(&bytes))?;
        }
        // without this the controller can be left half-way between two modes, lit as the last colour and deaf to everything after
        self.commit()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;
    use std::sync::{Arc, Mutex};

    /// A controller that answers like a board with one fixed channel and one addressable one, and remembers what it was sent.
    struct Fake {
        sent: Arc<Mutex<Vec<[u8; 65]>>>,
        answers: VecDeque<[u8; 65]>,
    }

    impl Pipe for Fake {
        fn write(&mut self, p: &[u8; 65]) -> Result<(), String> {
            self.sent.lock().unwrap().push(*p);
            // the questions are answered when the answer is read
            match p[1] {
                REQUEST_FIRMWARE => {
                    let mut a = [0u8; 65];
                    a[0] = REPORT;
                    a[1] = 0x02;
                    a[2..12].copy_from_slice(b"AULA3-AR32");
                    self.answers.push_back(a);
                }
                REQUEST_CONFIG => {
                    let mut a = [0u8; 65];
                    a[1] = 0x30;
                    a[4 + 0x02] = 3; // addressable headers
                    a[4 + 0x1B] = 8; // LEDs on the board
                    self.answers.push_back(a);
                }
                SELECT_CHANNEL_INFO => {
                    let channel = p[2];
                    let mut a = [0u8; 65];
                    a[1] = SELECT_CHANNEL_INFO;
                    a[2] = channel;
                    a[3] = if channel < 2 { 0x10 } else { 0 };
                    self.answers.push_back(a);
                }
                _ => {}
            }
            Ok(())
        }

        fn read(&mut self, _timeout_ms: i32) -> Option<[u8; 65]> {
            self.answers.pop_front()
        }
    }

    type Sent = Arc<Mutex<Vec<[u8; 65]>>>;

    fn fake() -> (Box<dyn Pipe>, Sent) {
        let sent = Arc::new(Mutex::new(Vec::new()));
        (
            Box::new(Fake {
                sent: sent.clone(),
                answers: VecDeque::new(),
            }),
            sent,
        )
    }

    #[test]
    fn the_controller_is_asked_what_it_has() {
        let (pipe, _) = fake();
        let aura = Aura::open(pipe).unwrap();
        assert_eq!(aura.firmware, "AULA3-AR32");
        assert_eq!(aura.channels, [0, 1]);
        assert_eq!(aura.leds, 11);
    }

    #[test]
    fn a_static_colour_is_an_effect_on_each_channel_then_the_colour_for_each_led_at_its_brightness() {
        let (pipe, sent) = fake();
        let mut aura = Aura::open(pipe).unwrap();
        sent.lock().unwrap().clear();
        aura.set(Effect::Static, [200, 100, 50], 50).unwrap();
        let sent = sent.lock().unwrap();
        assert_eq!(&sent[0][..6], [0xEC, 0x35, 0, 0, 0, 1]);
        assert_eq!(&sent[1][..6], [0xEC, 0x35, 1, 0, 0, 1]);
        // 11 LEDs: the mask is eleven ones
        assert_eq!(&sent[2][..5], [0xEC, 0x36, 0x07, 0xFF, 0x00]);
        assert_eq!(&sent[2][5..11], [100, 50, 25, 100, 50, 25]);
        assert_eq!(&sent[3][..3], [0xEC, 0x3F, 0x55]);
        assert_eq!(sent.len(), 4);
    }

    #[test]
    fn the_rainbow_and_off_send_an_effect_and_no_colour() {
        let (pipe, sent) = fake();
        let mut aura = Aura::open(pipe).unwrap();
        sent.lock().unwrap().clear();
        aura.set(Effect::Rainbow, [1, 2, 3], 100).unwrap();
        aura.set(Effect::Off, [1, 2, 3], 100).unwrap();
        let sent = sent.lock().unwrap();
        // an effect on each of the two channels and the commit, twice
        assert_eq!(sent.len(), 6);
        assert_eq!(sent[0][5], 5);
        assert_eq!(sent[3][5], 0);
    }

    #[test]
    fn a_silent_controller_is_an_error_not_a_hang() {
        struct Mute;
        impl Pipe for Mute {
            fn write(&mut self, _: &[u8; 65]) -> Result<(), String> {
                Ok(())
            }
            fn read(&mut self, _: i32) -> Option<[u8; 65]> {
                None
            }
        }
        assert!(Aura::open(Box::new(Mute)).is_err());
    }
}
