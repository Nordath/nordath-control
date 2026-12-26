// Copyright (C) 2026 the Nordath Control contributors (AUTHORS.md). SPDX-License-Identifier: GPL-3.0-only
//! AMD's display library (`atiadlxx.dll`, installed with the graphics driver), loaded by hand so that the program starts on a machine without a Radeon. It is
//! only read: temperatures, load, power, clocks and the fans' speed. A Radeon inside a processor has no fan of its own and is left out.

use std::ffi::{c_char, c_void, CStr};
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};

type Context = *mut c_void;
/// 0 is success.
type Ret = i32;
type Alloc = unsafe extern "system" fn(i32) -> *mut c_void;

const NAME: usize = 256;

/// `AdapterInfo`: one entry for every output of every card.
#[repr(C)]
#[derive(Clone, Copy)]
struct AdapterInfo {
    size: i32,
    index: i32,
    udid: [c_char; NAME],
    bus: i32,
    device: i32,
    function: i32,
    vendor: i32,
    name: [c_char; NAME],
    display: [c_char; NAME],
    present: i32,
    exist: i32,
    driver: [c_char; NAME],
    driver_ext: [c_char; NAME],
    pnp: [c_char; NAME],
    os_display: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Entry {
    supported: i32,
    value: i32,
}

/// `ADLPMLogDataOutput`: every reading a card has, by its number.
#[repr(C)]
struct Log {
    size: i32,
    entries: [Entry; 256],
}

/// The numbers of the readings in the log.
#[derive(Clone, Copy)]
pub enum Reading {
    Clock = 1,
    MemoryClock = 2,
    Temperature = 8,
    MemoryTemperature = 9,
    FanRpm = 14,
    FanPercent = 15,
    Load = 19,
    Power = 23,
}

pub struct Radeon {
    adapter: i32,
    pub name: String,
}

impl Radeon {
    pub fn label(&self) -> String {
        format!("GPU ({})", self.name)
    }
}

/// What a card says at one moment.
pub struct Snapshot(Box<Log>);

impl Snapshot {
    pub fn get(&self, r: Reading) -> Option<f32> {
        let e = self.0.entries[r as usize];
        (e.supported != 0 && e.value >= 0).then_some(e.value as f32)
    }
}

pub struct Adl {
    context: Context,
    query: unsafe extern "C" fn(Context, i32, *mut Log) -> Ret,
    pub cards: Vec<Radeon>,
}

// the library is called from one thread at a time through a context of its own
unsafe impl Send for Adl {}
unsafe impl Sync for Adl {}

/// The library asks its caller for the memory of the lists it makes. None of the calls here makes one.
unsafe extern "system" fn allocate(size: i32) -> *mut c_void {
    match std::alloc::Layout::from_size_align(size.max(1) as usize, 16) {
        Ok(layout) => std::alloc::alloc_zeroed(layout).cast(),
        Err(_) => std::ptr::null_mut(),
    }
}

unsafe fn symbol<T: Copy>(lib: *mut c_void, name: &[u8]) -> Option<T> {
    let f = GetProcAddress(lib, name.as_ptr())?;
    Some(std::mem::transmute_copy::<_, T>(&f))
}

impl Adl {
    /// None when there is no AMD driver or no card with a fan.
    pub fn load() -> Option<Adl> {
        let file: Vec<u16> = "atiadlxx.dll\0".encode_utf16().collect();
        unsafe {
            let lib = LoadLibraryExW(file.as_ptr(), std::ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
            if lib.is_null() {
                return None;
            }
            let create: unsafe extern "C" fn(Alloc, i32, *mut Context) -> Ret = symbol(lib, b"ADL2_Main_Control_Create\0")?;
            let count: unsafe extern "C" fn(Context, *mut i32) -> Ret = symbol(lib, b"ADL2_Adapter_NumberOfAdapters_Get\0")?;
            let info: unsafe extern "C" fn(Context, *mut AdapterInfo, i32) -> Ret = symbol(lib, b"ADL2_Adapter_AdapterInfo_Get\0")?;
            let query = symbol(lib, b"ADL2_New_QueryPMLogData_Get\0")?;
            let mut context: Context = std::ptr::null_mut();
            if create(allocate, 1, &mut context) != 0 {
                return None;
            }
            let mut adl = Adl {
                context,
                query,
                cards: Vec::new(),
            };
            let mut n = 0i32;
            if count(context, &mut n) != 0 || n <= 0 {
                return None;
            }
            let mut list: Vec<AdapterInfo> = vec![std::mem::zeroed(); n as usize];
            let bytes = std::mem::size_of_val(list.as_slice()) as i32;
            if info(context, list.as_mut_ptr(), bytes) != 0 {
                return None;
            }
            let mut seen: Vec<(i32, i32)> = Vec::new();
            for a in &list {
                // the maker's number is written as if it were decimal
                if !matches!(a.vendor, 0x1002 | 1002) || seen.contains(&(a.bus, a.device)) {
                    continue;
                }
                let has_fan = adl
                    .read(a.index)
                    .is_some_and(|s| s.get(Reading::FanRpm).or(s.get(Reading::FanPercent)).is_some());
                if !has_fan {
                    continue;
                }
                seen.push((a.bus, a.device));
                let name = CStr::from_ptr(a.name.as_ptr()).to_string_lossy().trim().to_string();
                adl.cards.push(Radeon { adapter: a.index, name });
            }
            (!adl.cards.is_empty()).then_some(adl)
        }
    }

    fn read(&self, adapter: i32) -> Option<Snapshot> {
        let mut log = Box::new(Log {
            size: std::mem::size_of::<Log>() as i32,
            entries: [Entry::default(); 256],
        });
        (unsafe { (self.query)(self.context, adapter, log.as_mut()) } == 0).then_some(Snapshot(log))
    }

    pub fn card(&self, card: &Radeon) -> Option<Snapshot> {
        self.read(card.adapter)
    }
}
