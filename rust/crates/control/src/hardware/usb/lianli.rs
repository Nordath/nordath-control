// Copyright (C) 2026 the Nordath Control contributors (AUTHORS.md). SPDX-License-Identifier: GPL-3.0-only
//! Lian Li's Uni hubs (SL, AL, SL Infinity and their second versions): four fan outputs. Protocol: liquidctl (`lianli_uni.py`). A channel given back follows
//! the motherboard again. Their lights are not driven yet.

use super::{Gear, Hid, HubFan};

const REPORT: u8 = 0xE0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Series {
    Sl,
    Al,
    SlInfinity,
    V2,
}

impl Series {
    /// The command that says who drives a channel.
    fn mode(self) -> u8 {
        match self {
            Series::Sl => 49,
            Series::Al => 66,
            Series::SlInfinity | Series::V2 => 98,
        }
    }

    /// The byte for a speed: each series counts from its own slowest.
    fn speed(self, percent: u8) -> u8 {
        let p = percent.min(100) as f32;
        (match self {
            Series::Sl | Series::Al => (800.0 + 11.0 * p) / 19.0,
            Series::SlInfinity => (250.0 + 17.5 * p) / 20.0,
            Series::V2 => (200.0 + 19.0 * p) / 21.0,
        }) as u8
    }
}

pub struct Hub {
    hid: Box<dyn Hid>,
    series: Series,
    asked: [Option<u8>; 4],
}

impl Hub {
    pub fn open(hid: Box<dyn Hid>, series: Series) -> Result<Hub, String> {
        let mut h = Hub {
            hid,
            series,
            asked: [None; 4],
        };
        h.speeds()?;
        Ok(h)
    }

    fn speeds(&mut self) -> Result<[u32; 4], String> {
        let r = self.hid.input(REPORT, 65)?;
        let start = if self.series == Series::V2 { 2 } else { 1 };
        let mut out = [0; 4];
        for (i, v) in out.iter_mut().enumerate() {
            let b = r.get(start + 2 * i..start + 2 * i + 2).ok_or("its answer is too short")?;
            *v = u16::from_be_bytes([b[0], b[1]]) as u32;
        }
        Ok(out)
    }
}

impl Gear for Hub {
    fn has_fans(&self) -> bool {
        true
    }

    fn fans(&mut self) -> Vec<HubFan> {
        let speeds = self.speeds().ok();
        (0..4)
            .map(|channel| HubFan {
                channel,
                rpm: speeds.map(|s| s[channel]),
                percent: self.asked[channel],
            })
            // an output where nothing turns and nothing was asked is taken for an empty one
            .filter(|f| f.rpm != Some(0) || f.percent.is_some())
            .collect()
    }

    fn set_fan(&mut self, channel: usize, percent: Option<u8>) -> Result<(), String> {
        let slot = self.asked.get_mut(channel).ok_or("No such fan.")?;
        if percent.is_none() && slot.is_none() {
            return Ok(());
        }
        // the high half chooses the channel, the low half says that the motherboard drives it
        let who = if percent.is_some() { 0x10u8 } else { 0x11 } << channel;
        self.hid.write(&[REPORT, 0x10, self.series.mode(), who])?;
        if let Some(p) = percent {
            // noted first: a channel in manual mode is one to give back, even if the speed did not go through
            *slot = percent;
            std::thread::sleep(std::time::Duration::from_millis(if cfg!(test) { 0 } else { 20 }));
            return self.hid.write(&[REPORT, 32 + channel as u8, 0, self.series.speed(p)]);
        }
        *slot = None;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::Fake;
    use super::*;

    #[test]
    fn a_channel_is_taken_driven_and_given_back_to_the_motherboard() {
        let f = Fake::default();
        f.0.lock()
            .unwrap()
            .inputs
            .insert(REPORT, vec![REPORT, 0x03, 0xE8, 0, 0, 0x05, 0xDC, 0, 0]);
        let mut h = Hub::open(f.boxed(), Series::Sl).unwrap();
        assert!(f.sent().is_empty());
        assert_eq!(
            h.fans().iter().map(|f| (f.channel, f.rpm)).collect::<Vec<_>>(),
            [(0, Some(1000)), (2, Some(1500))]
        );
        h.set_fan(2, None).unwrap();
        assert!(f.sent().is_empty());
        h.set_fan(2, Some(50)).unwrap();
        h.set_fan(2, None).unwrap();
        assert_eq!(
            f.sent(),
            [vec![0xE0, 0x10, 49, 0x40], vec![0xE0, 34, 0, 71], vec![0xE0, 0x10, 49, 0x44]]
        );
        assert!(h.set_fan(4, Some(50)).is_err());
    }

    #[test]
    fn each_series_has_its_own_scale() {
        assert_eq!([0, 100].map(|p| Series::Al.speed(p)), [42, 100]);
        assert_eq!([0, 100].map(|p| Series::SlInfinity.speed(p)), [12, 100]);
        assert_eq!([0, 100].map(|p| Series::V2.speed(p)), [9, 100]);
    }
}
