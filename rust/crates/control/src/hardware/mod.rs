// Copyright (C) 2026 the Nordath Control contributors (AUTHORS.md). SPDX-License-Identifier: GPL-3.0-only
//! The hardware Nordath Control reads and drives: sensors, fans and pumps, lights. One trait, [`Hardware`], so that the window and the control loop never know
//! what is behind it: the real machine (`system`) or a made-up one (`Demo`, with `--demo`). A new kind of device is one more implementation
//! that adds its sensors, fans and lights to what is already there.

#[cfg(windows)]
mod adl;
pub mod amd;
pub mod aura;
pub mod blackwell;
pub mod demo;
pub mod driver;
pub mod effects;
pub mod ene;
#[cfg(windows)]
mod extra;
pub mod fusion;
#[cfg(windows)]
mod nvapi;
#[cfg(windows)]
mod nvml;
#[cfg(windows)]
mod pawnio;
pub mod readings;
#[cfg(windows)]
mod sdk;
pub mod smart;
pub mod superio;
mod superio_ec;
mod superio_fintek;
mod superio_ite;
pub mod usb;
#[cfg(windows)]
mod windows;

pub use demo::Demo;

/// What a sensor measures; it decides the unit shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Degrees Celsius.
    Temp,
    /// A percentage of use.
    Load,
    Watts,
    Gigabytes,
    Mhz,
    Volts,
    /// Megabytes per second.
    Rate,
    /// Megabits per second.
    Mbps,
    /// Milliseconds.
    Millis,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Sensor {
    /// Stable between runs (`gpu0-temp`): what a fan curve is bound to.
    pub id: String,
    pub name: String,
    /// The part it belongs to: `CPU`, `Memory`, `Graphics card`, `Liquid cooler`...
    pub group: String,
    pub kind: Kind,
    pub value: f32,
}

impl Sensor {
    pub fn text(&self) -> String {
        match self.kind {
            Kind::Temp => format!("{:.0}\u{b0}C", self.value),
            Kind::Load => format!("{:.0}%", self.value),
            Kind::Watts => format!("{:.0} W", self.value),
            Kind::Gigabytes => format!("{:.1} GB", self.value),
            Kind::Mhz => format!("{:.0} MHz", self.value),
            Kind::Volts => format!("{:.3} V", self.value),
            Kind::Rate => format!("{:.1} MB/s", self.value),
            Kind::Mbps => format!("{:.1} Mbps", self.value),
            Kind::Millis => format!("{:.1} ms", self.value),
        }
    }
}

/// Where a fan sits, which decides the page it is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Zone {
    Gpu,
    Case,
    /// A liquid cooler: its pump and its radiator fans.
    Cooler,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Fan {
    pub id: String,
    pub name: String,
    pub zone: Zone,
    /// A pump, not a fan: it must never be stopped.
    pub pump: bool,
    pub rpm: Option<u32>,
    /// The speed now, in percent, when the device says.
    pub percent: Option<u8>,
    /// False when the device can only be read.
    pub controllable: bool,
    /// The lowest percent Nordath Control will ask for: a card or a pump left at zero cooks.
    pub floor: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    Off,
    Static,
    Breathing,
    /// The light blinks on and off.
    Strobe,
    /// The whole device goes through the colours of the rainbow together.
    ColorCycle,
    /// The colours of the rainbow spread along the device and move.
    Rainbow,
    /// Lights come on at random, like stars.
    Starry,
}

impl Effect {
    pub const ALL: [Effect; 7] = [
        Effect::Static,
        Effect::Breathing,
        Effect::Strobe,
        Effect::ColorCycle,
        Effect::Rainbow,
        Effect::Starry,
        Effect::Off,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Effect::Off => "Dark (Off)",
            Effect::Static => "Static",
            Effect::Breathing => "Breathing",
            Effect::Strobe => "Strobing",
            Effect::ColorCycle => "Color Cycle",
            Effect::Rainbow => "Rainbow",
            Effect::Starry => "Starry night",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Effect::Off => "off",
            Effect::Static => "static",
            Effect::Breathing => "breathing",
            Effect::Strobe => "strobe",
            Effect::ColorCycle => "cycle",
            Effect::Rainbow => "rainbow",
            Effect::Starry => "starry",
        }
    }

    /// True when the effect uses the colour the player picked.
    pub fn uses_color(self) -> bool {
        matches!(self, Effect::Static | Effect::Breathing | Effect::Strobe | Effect::Starry)
    }

    pub fn from_key(key: &str) -> Option<Effect> {
        Effect::ALL.into_iter().find(|e| e.key() == key)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Light {
    pub effect: Effect,
    pub color: [u8; 3],
    /// The second colour, for the effects that have two (the sky behind the stars of "Starry night").
    pub color2: [u8; 3],
    /// 0 to 100.
    pub brightness: u8,
}

impl Default for Light {
    fn default() -> Self {
        Light {
            effect: Effect::Static,
            color: [0xA8, 0x4F, 0x17],
            color2: [0; 3],
            brightness: 80,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct LightZone {
    pub id: String,
    pub name: String,
    /// The device it is on (`Keyboard`, `Liquid cooler`...).
    pub device: String,
    pub light: Light,
}

/// One line of what is known of a part, as Task Manager lists it: `Base speed: 4.70 GHz`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fact {
    /// The part: `Processor`, `Memory`, `Graphics card`, a drive's name, `Network`.
    pub group: String,
    pub label: String,
    pub value: String,
}

/// A screen whose brightness Nordath Control can set (over DDC/CI, the cable's own channel).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Monitor {
    pub id: String,
    pub name: String,
    pub percent: u8,
}

/// Everything Nordath Control can read and drive. Every call may take a while (a driver, a USB device): the callers are threads, never the window.
/// See [`Hardware::machine`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Machine {
    /// The motherboard's chips that read its fans, by name.
    pub chips: Vec<String>,
    /// One of them could be driven, but Nordath Control was never tried on a board with it.
    pub untested: bool,
    /// The fan controllers on USB, none of which was ever tried: their fans are driven only when the player allows it, like those of an untried chip.
    pub hubs: Vec<String>,
    /// Why the motherboard's fans are not there, when they are not.
    pub board_note: Option<String>,
    /// How many fans the graphics card says it has.
    pub gpu_fans: Option<u8>,
}

pub trait Hardware: Send + Sync {
    fn sensors(&self) -> Vec<Sensor>;
    fn fans(&self) -> Vec<Fan>;
    /// `Some(percent)` takes the fan over; `None` gives it back to the device's own curve.
    fn set_fan(&self, id: &str, percent: Option<u8>) -> Result<(), String>;
    fn lights(&self) -> Vec<LightZone>;
    fn set_light(&self, id: &str, light: Light) -> Result<(), String>;
    /// What was seen but cannot be driven (a device that is there and has no driver in Nordath Control yet, a controller that refused to open), for the pages
    /// that would otherwise only say "nothing found".
    fn notes(&self) -> Vec<String> {
        Vec::new()
    }
    /// What is known of the motherboard's chips and of the graphics card's fans besides their readings.
    fn machine(&self) -> Machine {
        Machine::default()
    }

    /// Whether the player allows the fans of a chip that was never tried on a real board to be driven. Taken back, those fans go back to the board.
    fn allow_untested(&self, _allow: bool) {}

    /// The state of the driver that the motherboard's chip needs, or `None` when nothing is wanted (it works, or there is none to want).
    fn driver(&self) -> Option<driver::Driver> {
        None
    }
    /// Starts installing that driver, on a thread of its own; `driver()` tells how it goes.
    fn install_driver(&self) {}
    /// The screens that answer a brightness question (slow: a few tens of milliseconds each, so the hub asks seldom).
    fn monitors(&self) -> Vec<Monitor> {
        Vec::new()
    }

    fn set_monitor(&self, _id: &str, _percent: u8) -> Result<(), String> {
        Err("This screen cannot be driven.".into())
    }

    /// What is known of the parts besides the readings (the layout of the processor, the memory's speed, the drives' size...). Cheap to ask.
    fn facts(&self) -> Vec<Fact> {
        Vec::new()
    }

    /// How healthy the drives are and what starts with Windows: slow (a PowerShell run), so the hub asks about once an hour, on a thread of its own.
    fn reports(&self) -> crate::reports::Reports {
        crate::reports::Reports::default()
    }

    /// Gives every fan back to its device. Called when Nordath Control ends, so that nothing is left at a speed nobody is watching.
    fn restore(&self);
}

/// The machine Nordath Control runs on. Only Windows has a real one for now.
pub fn system() -> Box<dyn Hardware> {
    #[cfg(windows)]
    {
        Box::new(windows::System::new())
    }
    #[cfg(not(windows))]
    {
        Box::new(Nothing)
    }
}

/// No hardware at all (other systems than Windows).
#[cfg(not(windows))]
struct Nothing;

#[cfg(not(windows))]
impl Hardware for Nothing {
    fn sensors(&self) -> Vec<Sensor> {
        Vec::new()
    }
    fn fans(&self) -> Vec<Fan> {
        Vec::new()
    }
    fn set_fan(&self, _id: &str, _percent: Option<u8>) -> Result<(), String> {
        Err("Fans can only be driven on Windows.".into())
    }
    fn lights(&self) -> Vec<LightZone> {
        Vec::new()
    }
    fn set_light(&self, _id: &str, _light: Light) -> Result<(), String> {
        Err("Lights can only be driven on Windows.".into())
    }
    fn restore(&self) {}
}
