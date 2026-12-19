// Copyright (C) 2026 the Nordath Control contributors (AUTHORS.md). SPDX-License-Identifier: GPL-3.0-only
//! NVIDIA's management library (`nvml.dll`, installed with the graphics driver), loaded by hand so that the program starts on a machine without
//! an NVIDIA card. It reads the temperature, the load, the power and the fans, and can take a card's fans over.

use std::ffi::{c_char, c_void, CStr};
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

type Handle = *mut c_void;
/// 0 is success.
type Ret = i32;

/// `nvmlFieldValue_t`: one reading asked of `nvmlDeviceGetFieldValues`.
#[repr(C)]
#[derive(Default)]
struct FieldValue {
    field: u32,
    scope: u32,
    timestamp: i64,
    latency: i64,
    kind: u32,
    status: i32,
    value: u64,
}

/// The field of the card's memory temperature.
const FIELD_MEMORY_TEMPERATURE: u32 = 82;

#[repr(C)]
#[derive(Default)]
struct Utilization {
    gpu: u32,
    memory: u32,
}

pub struct Gpu {
    pub index: u32,
    pub name: String,
}

impl Gpu {
    /// How the card is called on the screen: `GPU (NVIDIA GeForce RTX 5090)`.
    pub fn label(&self) -> String {
        format!("GPU ({})", self.name)
    }
}

pub struct Nvml {
    handle: unsafe extern "C" fn(u32, *mut Handle) -> Ret,
    name: unsafe extern "C" fn(Handle, *mut c_char, u32) -> Ret,
    temperature: unsafe extern "C" fn(Handle, u32, *mut u32) -> Ret,
    utilization: unsafe extern "C" fn(Handle, *mut Utilization) -> Ret,
    memory_info: Option<unsafe extern "C" fn(Handle, *mut MemoryInfo) -> Ret>,
    driver_version_fn: Option<unsafe extern "C" fn(*mut std::ffi::c_char, u32) -> Ret>,
    pci_info: Option<unsafe extern "C" fn(Handle, *mut PciInfo) -> Ret>,
    power: unsafe extern "C" fn(Handle, *mut u32) -> Ret,
    clock: Option<unsafe extern "C" fn(Handle, u32, *mut u32) -> Ret>,
    field_values: Option<unsafe extern "C" fn(Handle, i32, *mut FieldValue) -> Ret>,
    fan_count: Option<unsafe extern "C" fn(Handle, *mut u32) -> Ret>,
    fan_speed: Option<unsafe extern "C" fn(Handle, u32, *mut u32) -> Ret>,
    set_fan_speed: Option<unsafe extern "C" fn(Handle, u32, u32) -> Ret>,
    set_default_fan_speed: Option<unsafe extern "C" fn(Handle, u32) -> Ret>,
    pub gpus: Vec<Gpu>,
}

/// `nvmlMemory_t`, in bytes.
#[repr(C)]
#[derive(Default)]
struct MemoryInfo {
    total: u64,
    free: u64,
    used: u64,
}

/// `nvmlPciInfo_t`.
#[repr(C)]
#[derive(Default)]
struct PciInfo {
    bus_id_legacy: [u8; 16],
    domain: u32,
    bus: u32,
    device: u32,
    pci_device_id: u32,
    pci_sub_system_id: u32,
    bus_id: [u8; 32],
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// A function of the library, by name (`name` ends with a zero).
unsafe fn symbol<T: Copy>(lib: *mut c_void, name: &[u8]) -> Option<T> {
    let f = GetProcAddress(lib, name.as_ptr())?;
    Some(std::mem::transmute_copy::<_, T>(&f))
}

fn why(code: Ret) -> String {
    match code {
        2 => "The graphics card does not allow this.".into(),
        3 => "This graphics card cannot have its fans driven.".into(),
        4 => "Windows refused: Nordath Control needs administrator rights for this.".into(),
        n => format!("The graphics driver answered with error {n}."),
    }
}

impl Nvml {
    /// None when there is no NVIDIA driver or no card.
    pub fn load() -> Option<Nvml> {
        unsafe {
            let lib = ["nvml.dll", r"C:\Program Files\NVIDIA Corporation\NVSMI\nvml.dll"]
                .iter()
                .map(|p| LoadLibraryW(wide(p).as_ptr()))
                .find(|h| !h.is_null())?;
            let init: unsafe extern "C" fn() -> Ret = symbol(lib, b"nvmlInit_v2\0")?;
            let count: unsafe extern "C" fn(*mut u32) -> Ret = symbol(lib, b"nvmlDeviceGetCount_v2\0")?;
            if init() != 0 {
                return None;
            }
            let mut nvml = Nvml {
                handle: symbol(lib, b"nvmlDeviceGetHandleByIndex_v2\0")?,
                name: symbol(lib, b"nvmlDeviceGetName\0")?,
                temperature: symbol(lib, b"nvmlDeviceGetTemperature\0")?,
                utilization: symbol(lib, b"nvmlDeviceGetUtilizationRates\0")?,
                memory_info: symbol(lib, b"nvmlDeviceGetMemoryInfo\0"),
                driver_version_fn: symbol(lib, b"nvmlSystemGetDriverVersion\0"),
                pci_info: symbol(lib, b"nvmlDeviceGetPciInfo_v3\0"),
                power: symbol(lib, b"nvmlDeviceGetPowerUsage\0")?,
                clock: symbol(lib, b"nvmlDeviceGetClockInfo\0"),
                field_values: symbol(lib, b"nvmlDeviceGetFieldValues\0"),
                fan_count: symbol(lib, b"nvmlDeviceGetNumFans\0"),
                fan_speed: symbol(lib, b"nvmlDeviceGetFanSpeed_v2\0"),
                set_fan_speed: symbol(lib, b"nvmlDeviceSetFanSpeed_v2\0"),
                set_default_fan_speed: symbol(lib, b"nvmlDeviceSetDefaultFanSpeed_v2\0"),
                gpus: Vec::new(),
            };
            let mut n = 0u32;
            if count(&mut n) != 0 {
                return None;
            }
            for index in 0..n {
                let Some(dev) = nvml.device(index) else { continue };
                let mut buf = [0 as c_char; 96];
                let name = if (nvml.name)(dev, buf.as_mut_ptr(), buf.len() as u32) == 0 {
                    CStr::from_ptr(buf.as_ptr()).to_string_lossy().trim().to_string()
                } else {
                    format!("Graphics card {}", index + 1)
                };
                nvml.gpus.push(Gpu { index, name });
            }
            (!nvml.gpus.is_empty()).then_some(nvml)
        }
    }

    fn device(&self, index: u32) -> Option<Handle> {
        let mut h: Handle = std::ptr::null_mut();
        (unsafe { (self.handle)(index, &mut h) } == 0).then_some(h)
    }

    pub fn temperature(&self, index: u32) -> Option<f32> {
        let dev = self.device(index)?;
        let mut t = 0u32;
        // sensor 0 is the GPU die
        (unsafe { (self.temperature)(dev, 0, &mut t) } == 0).then_some(t as f32)
    }

    /// A clock of the card in MHz: 0 is the graphics clock, 2 the memory's.
    pub fn clock(&self, index: u32, which: u32) -> Option<f32> {
        let dev = self.device(index)?;
        let mut mhz = 0u32;
        (unsafe { self.clock?(dev, which, &mut mhz) } == 0 && mhz > 0).then_some(mhz as f32)
    }

    /// The temperature of the card's memory (None when the card does not say).
    pub fn memory_temperature(&self, index: u32) -> Option<f32> {
        let dev = self.device(index)?;
        let mut v = FieldValue {
            field: FIELD_MEMORY_TEMPERATURE,
            ..FieldValue::default()
        };
        if unsafe { self.field_values?(dev, 1, &mut v) } != 0 || v.status != 0 {
            return None;
        }
        // the value is a union: by its type, an unsigned int (1), an unsigned long (2 or 3), a signed long (4) or a signed int (5), or a double (0)
        let t = match v.kind {
            0 => f64::from_bits(v.value) as f32,
            1 | 5 => (v.value & 0xFFFF_FFFF) as u32 as i32 as f32,
            _ => v.value as i64 as f32,
        };
        (t > 0.0 && t < 150.0).then_some(t)
    }

    /// (gpu %, memory %)
    pub fn utilization(&self, index: u32) -> Option<(f32, f32)> {
        let dev = self.device(index)?;
        let mut u = Utilization::default();
        (unsafe { (self.utilization)(dev, &mut u) } == 0).then_some((u.gpu as f32, u.memory as f32))
    }

    /// `(used, total)` memory of the card, in gigabytes.
    pub fn memory(&self, index: u32) -> Option<(f32, f32)> {
        let dev = self.device(index)?;
        let mut m = MemoryInfo::default();
        (unsafe { self.memory_info?(dev, &mut m) } == 0 && m.total > 0).then(|| {
            let gb = 1024.0 * 1024.0 * 1024.0;
            (m.used as f32 / gb, m.total as f32 / gb)
        })
    }

    /// What is known of each card besides the readings: the driver, where it sits, its memory.
    pub fn facts(&self) -> Vec<super::Fact> {
        let mut out = Vec::new();
        let mut put = |group: &str, label: &str, value: String| {
            out.push(super::Fact {
                group: group.into(),
                label: label.into(),
                value,
            })
        };
        for gpu in &self.gpus {
            let group = gpu.label();
            if let Some(v) = self.driver_version() {
                put(&group, "Driver version", v);
            }
            if let Some(l) = self.pci_location(gpu.index) {
                put(&group, "Physical location", l);
            }
            if let Some((_, total)) = self.memory(gpu.index) {
                put(&group, "Dedicated memory", format!("{total:.1} GB"));
            }
        }
        out
    }

    fn driver_version(&self) -> Option<String> {
        let f = self.driver_version_fn?;
        let mut buf = [0u8; 80];
        (unsafe { f(buf.as_mut_ptr().cast(), buf.len() as u32) } == 0).then(|| {
            let end = buf.iter().position(|b| *b == 0).unwrap_or(buf.len());
            String::from_utf8_lossy(&buf[..end]).to_string()
        })
    }

    fn pci_location(&self, index: u32) -> Option<String> {
        let (dev, f) = (self.device(index)?, self.pci_info?);
        let mut info = PciInfo::default();
        (unsafe { f(dev, &mut info) } == 0).then(|| {
            let end = info.bus_id.iter().position(|b| *b == 0).unwrap_or(info.bus_id.len());
            super::readings::pci_location(&String::from_utf8_lossy(&info.bus_id[..end]))
        })?
    }

    pub fn watts(&self, index: u32) -> Option<f32> {
        let dev = self.device(index)?;
        let mut mw = 0u32;
        (unsafe { (self.power)(dev, &mut mw) } == 0).then_some(mw as f32 / 1000.0)
    }

    /// How many fans the card has (1 when the driver cannot say).
    pub fn fans(&self, index: u32) -> u32 {
        let (Some(dev), Some(f)) = (self.device(index), self.fan_count) else {
            return 1;
        };
        let mut n = 0u32;
        if unsafe { f(dev, &mut n) } == 0 {
            n
        } else {
            1
        }
    }

    /// The first fan's speed in percent.
    pub fn fan_percent(&self, index: u32) -> Option<u8> {
        let (dev, f) = (self.device(index)?, self.fan_speed?);
        let mut p = 0u32;
        (unsafe { f(dev, 0, &mut p) } == 0).then_some(p.min(100) as u8)
    }

    pub fn can_drive_fans(&self) -> bool {
        self.set_fan_speed.is_some() && self.set_default_fan_speed.is_some()
    }

    /// Takes every fan of the card over at `percent`.
    pub fn set_fans(&self, index: u32, percent: u8) -> Result<(), String> {
        let (dev, f) = (
            self.device(index).ok_or("The graphics card is gone.")?,
            self.set_fan_speed.ok_or("This driver cannot drive fans.")?,
        );
        for fan in 0..self.fans(index) {
            let code = unsafe { f(dev, fan, percent.min(100) as u32) };
            if code != 0 {
                return Err(why(code));
            }
        }
        Ok(())
    }

    /// Gives every fan of the card back to its own curve.
    pub fn reset_fans(&self, index: u32) -> Result<(), String> {
        let (dev, f) = (
            self.device(index).ok_or("The graphics card is gone.")?,
            self.set_default_fan_speed.ok_or("This driver cannot drive fans.")?,
        );
        for fan in 0..self.fans(index) {
            let code = unsafe { f(dev, fan) };
            if code != 0 {
                return Err(why(code));
            }
        }
        Ok(())
    }
}
