// Copyright (C) 2026 the Nordath Control contributors (AUTHORS.md). SPDX-License-Identifier: GPL-3.0-only
//! The fan and lighting controllers that hang on USB: one [`Gear`] for each, whatever its maker. Everything here is pure (a device is spoken to through
//! [`Hid`]), so that the packets are tested everywhere; `windows.rs` finds the devices and opens them.
//!
//! None of the fan hubs was ever tried by us on a real one: their fans are read, and driven only once the player allows it. Nothing is ever written to a
//! device's memory: what is set here is gone when it loses its power.

mod asrock;
mod asus;
mod corsair;
mod gigabyte;
mod lamps;
mod lianli;
mod nzxt;

use super::{effects, Effect, Light};
use std::time::Duration;

/// A HID device. Reports start with their id, which is 0 for a device that has none (and then what is read starts right at the data).
pub trait Hid: Send {
    fn write(&mut self, report: &[u8]) -> Result<(), String>;
    /// The next report the device sent, or nothing when none came in time.
    fn read(&mut self, timeout_ms: i32) -> Option<Vec<u8>>;
    fn set_feature(&mut self, report: &[u8]) -> Result<(), String>;
    fn feature(&mut self, id: u8, len: usize) -> Result<Vec<u8>, String>;
    /// Asks for an input report by its id instead of waiting for it.
    fn input(&mut self, id: u8, len: usize) -> Result<Vec<u8>, String>;
    fn descriptor(&mut self) -> Result<Vec<u8>, String>;
}

/// A fan output of a hub.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HubFan {
    pub channel: usize,
    pub rpm: Option<u32>,
    pub percent: Option<u8>,
}

/// A device that lights, drives fans, or both.
pub trait Gear: Send {
    fn lit(&self) -> bool {
        false
    }

    /// Sets the whole device, with its own effect when it has one.
    fn light(&mut self, _light: &Light) -> Result<(), String> {
        Err("This device has no light.".into())
    }

    /// Whether an effect has to be drawn by us, picture after picture.
    fn drawn(&self, effect: Effect) -> bool {
        effect == Effect::Starry
    }

    /// One picture of an effect that is drawn by us.
    fn frame(&mut self, light: &Light, seconds: f32) -> Result<(), String> {
        let color = effects::frame(*light, 1, seconds)[0];
        self.light(&Light {
            effect: Effect::Static,
            color,
            brightness: 100,
            ..*light
        })
    }

    /// The time from one picture to the next.
    fn pace(&self) -> Duration {
        Duration::from_millis(400)
    }

    fn has_fans(&self) -> bool {
        false
    }

    fn fans(&mut self) -> Vec<HubFan> {
        Vec::new()
    }

    /// Drives a fan, or gives it back (`None`).
    fn set_fan(&mut self, _channel: usize, _percent: Option<u8>) -> Result<(), String> {
        Err("This device has no fan.".into())
    }

    /// Gives the lights back to the device, for those that can take them.
    fn release_light(&mut self) {}
}

/// The speed a hub without a mode of its own is left at: what it had when that is known, and never near a stop.
const GIVE_BACK: u8 = 60;

/// The channels of a hub that has no automatic mode: what each had before, so that it is left at something safe.
#[derive(Default)]
struct Taken([Option<Option<u8>>; 8]);

impl Taken {
    /// What to ask of a channel, if anything.
    fn ask(&mut self, channel: usize, percent: Option<u8>, now: Option<u8>) -> Option<u8> {
        let slot = self.0.get_mut(channel)?;
        match percent {
            Some(p) => {
                slot.get_or_insert(now);
                Some(p.min(100))
            }
            None => slot.take().map(|had| had.unwrap_or(GIVE_BACK).max(GIVE_BACK)),
        }
    }
}

/// The colour of a light at its brightness, for the devices that know no brightness.
fn dimmed(light: &Light) -> [u8; 3] {
    let still = Light {
        effect: Effect::Static,
        ..*light
    };
    effects::frame(still, 1, 0.0)[0]
}

/// The controllers known here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Model {
    Lamps,
    AsusCooler,
    AsusAddressable,
    Corsair { fans: usize, strips: u8 },
    Nzxt { fans: usize, strips: u8 },
    LianLi(lianli::Series),
    Gigabyte,
    Asrock,
}

/// The model of a HID device, by its numbers and the page and use it says it is for. `None` for everything else, which is never opened.
pub fn known(vid: u16, pid: u16, page: u16, usage: u16) -> Option<(Model, &'static str)> {
    // the standard for lit devices, whoever makes them
    if (page, usage) == (0x59, 0x01) {
        return Some((Model::Lamps, "Lit device"));
    }
    Some(match (vid, pid) {
        (0x0B05, 0x1B29) => (Model::AsusCooler, "ASUS liquid cooler"),
        (0x0B05, 0x1867 | 0x1872 | 0x18A3 | 0x18A5) => (Model::AsusAddressable, "ASUS addressable headers"),
        (0x1B1C, 0x0C10 | 0x1D00) => (Model::Corsair { fans: 6, strips: 2 }, "Corsair Commander Pro"),
        (0x1B1C, 0x0C0B) => (Model::Corsair { fans: 0, strips: 2 }, "Corsair Lighting Node Pro"),
        (0x1B1C, 0x0C1A) => (Model::Corsair { fans: 0, strips: 1 }, "Corsair Lighting Node Core"),
        (0x1E71, 0x2006 | 0x200D | 0x200F) => (Model::Nzxt { fans: 3, strips: 2 }, "NZXT Smart Device V2"),
        (0x1E71, 0x2009 | 0x200E | 0x2010) => (Model::Nzxt { fans: 3, strips: 2 }, "NZXT RGB & Fan Controller"),
        (0x1E71, 0x2011 | 0x2019 | 0x201F | 0x2020) => (Model::Nzxt { fans: 3, strips: 0 }, "NZXT RGB & Fan Controller"),
        (0x1E71, 0x2001) => (Model::Nzxt { fans: 0, strips: 4 }, "NZXT HUE 2"),
        (0x1E71, 0x2002) => (Model::Nzxt { fans: 0, strips: 2 }, "NZXT HUE 2 Ambient"),
        (0x0CF2, 0x7750 | 0xA100) => (Model::LianLi(lianli::Series::Sl), "Lian Li Uni hub"),
        (0x0CF2, 0xA101) => (Model::LianLi(lianli::Series::Al), "Lian Li Uni hub"),
        (0x0CF2, 0xA102) => (Model::LianLi(lianli::Series::SlInfinity), "Lian Li Uni hub"),
        (0x0CF2, 0xA103..=0xA105) => (Model::LianLi(lianli::Series::V2), "Lian Li Uni hub"),
        (0x048D, 0x8297 | 0x8950 | 0x5702 | 0x5711) | (0x0414, 0xA100) if (page, usage) == (0xFF89, 0xCC) => {
            (Model::Gigabyte, "Gigabyte motherboard")
        }
        (0x26CE, 0x01A2) => (Model::Asrock, "ASRock motherboard"),
        _ => return None,
    })
}

/// Opens a device. An error when it does not answer as its model does: nothing but questions has then been sent to it.
pub fn open(model: Model, hid: Box<dyn Hid>) -> Result<Box<dyn Gear>, String> {
    Ok(match model {
        Model::Lamps => Box::new(lamps::Lamps::open(hid)?),
        Model::AsusCooler => Box::new(asus::Cooler::open(hid)?),
        Model::AsusAddressable => Box::new(asus::Addressable::open(hid)?),
        Model::Corsair { fans, strips } => Box::new(corsair::Corsair::open(hid, fans, strips)?),
        Model::Nzxt { fans, strips } => Box::new(nzxt::Nzxt::open(hid, fans, strips)?),
        Model::LianLi(series) => Box::new(lianli::Hub::open(hid, series)?),
        Model::Gigabyte => Box::new(gigabyte::Fusion::open(hid)?),
        Model::Asrock => Box::new(asrock::Polychrome::open(hid)?),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{HashMap, VecDeque};
    use std::sync::{Arc, Mutex};

    #[derive(Default)]
    pub struct Device {
        pub written: Vec<Vec<u8>>,
        /// The answer to a report, by the bytes it starts with.
        pub answers: Vec<(Vec<u8>, Vec<u8>)>,
        pub waiting: VecDeque<Vec<u8>>,
        pub features: HashMap<u8, Vec<u8>>,
        pub inputs: HashMap<u8, Vec<u8>>,
        pub descriptor: Vec<u8>,
    }

    /// A made-up device that notes what it is sent.
    #[derive(Clone, Default)]
    pub struct Fake(pub Arc<Mutex<Device>>);

    impl Fake {
        pub fn answering(answers: &[(&[u8], &[u8])]) -> Fake {
            let f = Fake::default();
            f.0.lock().unwrap().answers = answers.iter().map(|(a, b)| (a.to_vec(), b.to_vec())).collect();
            f
        }
        pub fn boxed(&self) -> Box<dyn Hid> {
            Box::new(self.clone())
        }
        /// What was sent since the last time.
        pub fn sent(&self) -> Vec<Vec<u8>> {
            std::mem::take(&mut self.0.lock().unwrap().written)
        }
    }

    impl Hid for Fake {
        fn write(&mut self, report: &[u8]) -> Result<(), String> {
            let mut d = self.0.lock().unwrap();
            d.written.push(report.to_vec());
            if let Some(a) = d.answers.iter().find(|(q, _)| report.starts_with(q)).map(|(_, a)| a.clone()) {
                d.waiting.push_back(a);
            }
            Ok(())
        }
        fn read(&mut self, _: i32) -> Option<Vec<u8>> {
            self.0.lock().unwrap().waiting.pop_front()
        }
        fn set_feature(&mut self, report: &[u8]) -> Result<(), String> {
            self.0.lock().unwrap().written.push(report.to_vec());
            Ok(())
        }
        fn feature(&mut self, id: u8, _: usize) -> Result<Vec<u8>, String> {
            self.0.lock().unwrap().features.get(&id).cloned().ok_or("no answer".into())
        }
        fn input(&mut self, id: u8, _: usize) -> Result<Vec<u8>, String> {
            self.0.lock().unwrap().inputs.get(&id).cloned().ok_or("no answer".into())
        }
        fn descriptor(&mut self) -> Result<Vec<u8>, String> {
            Ok(self.0.lock().unwrap().descriptor.clone())
        }
    }

    pub fn light(effect: Effect) -> Light {
        Light {
            effect,
            color: [200, 100, 50],
            color2: [0; 3],
            brightness: 50,
        }
    }

    #[test]
    fn only_the_devices_known_here_are_opened() {
        assert!(matches!(known(0x1B1C, 0x2B18, 0x59, 1), Some((Model::Lamps, _))));
        // the same keyboard's keys, and a chip of Gigabyte's behind another page
        assert_eq!(known(0x1B1C, 0x2B18, 1, 6), None);
        assert_eq!(known(0x048D, 0x5702, 0xFF89, 0x10), None);
        assert_eq!(known(0x048D, 0x5702, 0xFF89, 0xCC).unwrap().0, Model::Gigabyte);
    }

    #[test]
    fn a_device_that_is_silent_is_not_taken() {
        for model in [
            Model::Lamps,
            Model::AsusCooler,
            Model::AsusAddressable,
            Model::Corsair { fans: 6, strips: 2 },
            Model::LianLi(lianli::Series::Sl),
            Model::Gigabyte,
            Model::Asrock,
        ] {
            assert!(open(model, Fake::default().boxed()).is_err(), "{model:?}");
        }
    }

    #[test]
    fn a_hub_without_a_mode_of_its_own_is_never_left_slow() {
        let mut t = Taken::default();
        // nothing was taken: nothing is written
        assert_eq!(t.ask(0, None, Some(30)), None);
        assert_eq!(t.ask(0, Some(35), Some(30)), Some(35));
        assert_eq!(t.ask(0, Some(45), Some(35)), Some(45));
        assert_eq!(t.ask(0, None, Some(45)), Some(60));
        assert_eq!(t.ask(1, Some(35), Some(80)), Some(35));
        assert_eq!(t.ask(1, None, None), Some(80), "what it had, when that was more");
        assert_eq!(t.ask(2, Some(35), None), Some(35));
        assert_eq!(t.ask(2, None, None), Some(60));
        assert_eq!(t.ask(99, Some(35), None), None);
    }
}
