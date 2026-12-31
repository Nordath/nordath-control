// Copyright (C) 2026 the Nordath Control contributors (AUTHORS.md). SPDX-License-Identifier: GPL-3.0-only
//! NVIDIA's NVAPI (`nvapi64.dll`, installed with the graphics driver), loaded by hand, for one thing: the I2C bus of the card, where Gigabyte's lighting
//! chip is (see `fusion.rs`, and `blackwell.rs` for the RTX 50). The function ids and the layout of the transfer are the ones OpenRGB uses.

use super::blackwell::{self, Blackwell};
use super::fusion::{self, Fusion, I2c};
use super::Light;
use std::ffi::c_void;
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

type Handle = *mut c_void;
type Status = i32;

/// `NV_I2C_INFO_V3`.
#[repr(C)]
struct I2cInfo {
    version: u32,
    display_mask: u32,
    is_ddc_port: u8,
    dev_address: u8,
    reg_address: *mut u8,
    reg_addr_size: u32,
    data: *mut u8,
    size: u32,
    speed: u32,
    speed_khz: u32,
    port_id: u8,
    is_port_id_set: u32,
}

impl I2cInfo {
    fn new(addr: u8, port: u8, speed_khz: u32, data: *mut u8, size: u32) -> I2cInfo {
        I2cInfo {
            version: (3 << 16) | std::mem::size_of::<I2cInfo>() as u32,
            display_mask: 0,
            is_ddc_port: 0,
            // the 7-bit address, shifted: the read/write bit is left clear
            dev_address: addr << 1,
            reg_address: std::ptr::null_mut(),
            reg_addr_size: 0,
            data,
            size,
            speed: 0xFFFF,
            speed_khz,
            port_id: port,
            is_port_id_set: 1,
        }
    }
}

const GIGABYTE: u32 = 0x1458;
const NVIDIA: u32 = 0x10DE;

pub struct Nvapi {
    gpu: Handle,
    /// The card's I2C port (the lighting chips are on port 1 on the cards seen so far).
    port: u8,
    /// `NV_I2C_SPEED`: 0 default, 3 is 33 kHz, 4 is 100 kHz.
    speed: u32,
    write: unsafe extern "C" fn(Handle, *mut I2cInfo, *mut u32) -> Status,
    read: unsafe extern "C" fn(Handle, *mut I2cInfo, *mut u32) -> Status,
}

// the handle is used from one thread at a time, behind the lock of the caller
unsafe impl Send for Nvapi {}

impl I2c for Nvapi {
    fn write(&mut self, addr: u8, data: &[u8]) -> Result<(), String> {
        let mut buf = data.to_vec();
        let mut info = I2cInfo::new(addr, self.port, self.speed, buf.as_mut_ptr(), buf.len() as u32);
        let mut unknown = 0u32;
        match unsafe { (self.write)(self.gpu, &mut info, &mut unknown) } {
            0 => Ok(()),
            e => Err(format!("NVAPI answered {e}")),
        }
    }

    fn read(&mut self, addr: u8, len: usize) -> Result<Vec<u8>, String> {
        let mut buf = vec![0u8; len.max(1)];
        let mut info = I2cInfo::new(addr, self.port, self.speed, buf.as_mut_ptr(), len as u32);
        let mut unknown = 0u32;
        match unsafe { (self.read)(self.gpu, &mut info, &mut unknown) } {
            0 => Ok(buf),
            e => Err(format!("NVAPI answered {e}")),
        }
    }
}

enum Chip {
    Fusion(Fusion),
    Blackwell(Blackwell),
}

/// A Gigabyte card whose lighting chip answered.
pub struct Card {
    bus: Nvapi,
    chip: Chip,
    pub name: String,
}

impl Card {
    /// Looks for a Gigabyte card with this chip. `Ok(None)` when there is none.
    pub fn open() -> Result<Option<Card>, String> {
        unsafe {
            let lib = ["nvapi64.dll"]
                .iter()
                .map(|p| LoadLibraryW(p.encode_utf16().chain(Some(0)).collect::<Vec<u16>>().as_ptr()))
                .find(|h| !h.is_null())
                .ok_or("nvapi64.dll is not there")?;
            let query: unsafe extern "C" fn(u32) -> *mut c_void = {
                let f = GetProcAddress(lib, c"nvapi_QueryInterface".as_ptr().cast()).ok_or("NVAPI has no query function")?;
                std::mem::transmute_copy(&f)
            };
            let get = |id: u32| -> Result<*mut c_void, String> {
                let p = query(id);
                if p.is_null() {
                    Err(format!("NVAPI function {id:#x} is missing"))
                } else {
                    Ok(p)
                }
            };
            let initialize: unsafe extern "C" fn() -> Status = std::mem::transmute(get(0x0150_E828)?);
            let enum_gpus: unsafe extern "C" fn(*mut Handle, *mut i32) -> Status = std::mem::transmute(get(0xE5AC_921F)?);
            let pci: unsafe extern "C" fn(Handle, *mut u32, *mut u32, *mut u32, *mut u32) -> Status =
                std::mem::transmute(get(0x2DDF_B66E)?);
            let write: unsafe extern "C" fn(Handle, *mut I2cInfo, *mut u32) -> Status = std::mem::transmute(get(0x283A_C65A)?);
            let read: unsafe extern "C" fn(Handle, *mut I2cInfo, *mut u32) -> Status = std::mem::transmute(get(0x4D7B_0709)?);
            if initialize() != 0 {
                return Err("NVAPI did not start".into());
            }
            let mut gpus = [std::ptr::null_mut::<c_void>(); 64];
            let mut count = 0i32;
            if enum_gpus(gpus.as_mut_ptr(), &mut count) != 0 {
                return Err("NVAPI found no card".into());
            }
            for gpu in gpus.iter().take(count.clamp(0, 64) as usize) {
                let (mut device, mut sub, mut rev, mut ext) = (0u32, 0u32, 0u32, 0u32);
                if pci(*gpu, &mut device, &mut sub, &mut rev, &mut ext) != 0 {
                    continue;
                }
                // only a NVIDIA chip on a Gigabyte board: that is where the chip is
                if device & 0xFFFF != NVIDIA || sub & 0xFFFF != GIGABYTE {
                    continue;
                }
                let mut bus = Nvapi {
                    gpu: *gpu,
                    port: 1,
                    speed: 3,
                    write,
                    read,
                };
                crate::winapi::log(&format!(
                    "graphics card lighting: card {:04X}:{:04X} subsystem {:04X}:{:04X}",
                    device & 0xFFFF,
                    device >> 16,
                    sub & 0xFFFF,
                    sub >> 16
                ));
                // an RTX 50 of the list has the newer chip, always on port 1; its first question is only for a card that is known to have it
                if let Some(layout) = blackwell::layout((device >> 16) as u16, (sub >> 16) as u16) {
                    (bus.port, bus.speed) = (1, 0);
                    match Blackwell::open(&mut bus, layout) {
                        Ok(chip) => {
                            return Ok(Some(Card {
                                bus,
                                chip: Chip::Blackwell(chip),
                                name: format!("{:04X}:{:04X}, {layout:?}", device >> 16, sub >> 16),
                            }))
                        }
                        Err(e) => crate::winapi::log(&format!("graphics card lighting: {e}")),
                    }
                    continue;
                }
                // a port is only given the probe once something there has answered a plain read at the chip's address
                for (port, speed) in [1u8, 2, 3, 4, 5, 6, 7, 8, 0].into_iter().flat_map(|p| [3u32, 4, 0].map(|s| (p, s))) {
                    (bus.port, bus.speed) = (port, speed);
                    let heard = bus.read(fusion::ADDRESS, 1);
                    crate::winapi::log(&format!(
                        "graphics card lighting: port {port}, speed {speed}, read at {:#x}: {}",
                        fusion::ADDRESS,
                        heard.as_ref().map_or_else(|e| e.clone(), |b| format!("{b:02X?}"))
                    ));
                    if heard.is_err() {
                        continue;
                    }
                    let probed = fusion::probe_detail(&mut bus);
                    crate::winapi::log(&format!(
                        "graphics card lighting: probe: {}",
                        probed.as_ref().map_or_else(|e| e.clone(), |_| "answered".into())
                    ));
                    if probed.is_ok() {
                        return Ok(Some(Card {
                            bus,
                            chip: Chip::Fusion(Fusion::default()),
                            name: format!("{:04X}:{:04X}, port {port}, speed {speed}", device >> 16, sub >> 16),
                        }));
                    }
                }
            }
            Ok(None)
        }
    }

    pub fn set(&mut self, light: &Light) -> Result<(), String> {
        match &mut self.chip {
            Chip::Fusion(c) => c.set(&mut self.bus, light),
            Chip::Blackwell(c) => c.set(&mut self.bus, light),
        }
    }

    pub fn frame(&mut self, light: &Light, seconds: f32) -> Result<(), String> {
        match &mut self.chip {
            Chip::Fusion(c) => c.frame(&mut self.bus, light, seconds),
            Chip::Blackwell(c) => c.frame(&mut self.bus, light, seconds),
        }
    }
}
