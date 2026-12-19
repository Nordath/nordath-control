// Copyright (C) 2026 the Nordath Control contributors (AUTHORS.md). SPDX-License-Identifier: GPL-3.0-only
//! The extra readings, all from Windows itself (no driver): each core's load, the network's and the disks' speed, the drives' temperature, and the
//! battery (a laptop's, or a UPS that Windows shows as one). The arithmetic is in `readings.rs`.

use super::readings::{self, CoreTimes};
use super::{Fact, Kind};
use std::ffi::c_void;
use std::time::Instant;
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::NetworkManagement::IpHelper::{FreeMibTable, GetIfTable2, MIB_IF_TABLE2};
use windows_sys::Win32::Storage::FileSystem::{CreateFileW, FILE_READ_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING};
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows_sys::Win32::System::Performance::{
    PdhAddEnglishCounterW, PdhCollectQueryData, PdhGetFormattedCounterValue, PdhOpenQueryW, PDH_FMT_COUNTERVALUE, PDH_FMT_DOUBLE,
};
use windows_sys::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows_sys::Win32::System::IO::DeviceIoControl;

/// `(id, name, group, kind, value)`
pub type Reading = (String, String, String, Kind, f32);

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct CoreInfo {
    idle: i64,
    kernel: i64,
    user: i64,
    dpc: i64,
    interrupt: i64,
    count: u32,
}

/// `(idle, total)` of every logical processor. The kernel time already contains the idle time.
fn core_times() -> Option<Vec<CoreTimes>> {
    type Query = unsafe extern "system" fn(u32, *mut c_void, u32, *mut u32) -> i32;
    unsafe {
        let ntdll = GetModuleHandleW(wide("ntdll.dll").as_ptr());
        if ntdll.is_null() {
            return None;
        }
        let f = GetProcAddress(ntdll, c"NtQuerySystemInformation".as_ptr().cast())?;
        let query: Query = std::mem::transmute(f);
        let mut buf = vec![CoreInfo::default(); 256];
        let mut len = 0u32;
        // 8: SystemProcessorPerformanceInformation
        if query(
            8,
            buf.as_mut_ptr().cast(),
            (buf.len() * std::mem::size_of::<CoreInfo>()) as u32,
            &mut len,
        ) != 0
        {
            return None;
        }
        let n = len as usize / std::mem::size_of::<CoreInfo>();
        Some(buf[..n].iter().map(|c| (c.idle, c.kernel + c.user)).collect())
    }
}

/// The bytes received and sent by the network adapters that are real hardware and up (a virtual adapter would count the same traffic twice).
fn net_bytes() -> Option<(u64, u64)> {
    unsafe {
        let mut table: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
        if GetIfTable2(&mut table) != 0 || table.is_null() {
            return None;
        }
        let rows = std::slice::from_raw_parts((*table).Table.as_ptr(), (*table).NumEntries as usize);
        let (mut rx, mut tx) = (0u64, 0u64);
        for r in rows {
            let hardware = r.InterfaceAndOperStatusFlags._bitfield & 1 != 0;
            // 24: a loopback; 1: up
            if hardware && r.Type != 24 && r.OperStatus == 1 {
                rx += r.InOctets;
                tx += r.OutOctets;
            }
        }
        FreeMibTable(table.cast());
        Some((rx, tx))
    }
}

/// Windows' performance counters, for the speed of all the disks together.
struct Pdh {
    query: isize,
    read: isize,
    write: isize,
    /// `% Idle Time` and `Avg. Disk sec/Transfer`: there when Windows has them.
    idle: Option<isize>,
    response: Option<isize>,
}

impl Pdh {
    fn open() -> Option<Pdh> {
        unsafe {
            let mut query = 0isize;
            if PdhOpenQueryW(std::ptr::null(), 0, &mut query) != 0 {
                return None;
            }
            let (mut read, mut write) = (0isize, 0isize);
            if PdhAddEnglishCounterW(query, wide(r"\PhysicalDisk(_Total)\Disk Read Bytes/sec").as_ptr(), 0, &mut read) != 0
                || PdhAddEnglishCounterW(query, wide(r"\PhysicalDisk(_Total)\Disk Write Bytes/sec").as_ptr(), 0, &mut write) != 0
            {
                return None;
            }
            let (mut idle, mut response) = (0isize, 0isize);
            let idle =
                (PdhAddEnglishCounterW(query, wide(r"\PhysicalDisk(_Total)\% Idle Time").as_ptr(), 0, &mut idle) == 0).then_some(idle);
            let response = (PdhAddEnglishCounterW(
                query,
                wide(r"\PhysicalDisk(_Total)\Avg. Disk sec/Transfer").as_ptr(),
                0,
                &mut response,
            ) == 0)
                .then_some(response);
            // a rate needs two collections: this is the first
            PdhCollectQueryData(query);
            Some(Pdh {
                query,
                read,
                write,
                idle,
                response,
            })
        }
    }

    /// `(active time in percent, average response time in milliseconds)`, after `rates` collected.
    fn activity(&self) -> (Option<f64>, Option<f64>) {
        let value = |counter: isize| unsafe {
            let mut v: PDH_FMT_COUNTERVALUE = std::mem::zeroed();
            (PdhGetFormattedCounterValue(counter, PDH_FMT_DOUBLE, std::ptr::null_mut(), &mut v) == 0 && v.CStatus == 0)
                .then_some(v.Anonymous.doubleValue)
        };
        (
            self.idle.and_then(value).map(|i| (100.0 - i).clamp(0.0, 100.0)),
            self.response.and_then(value).map(|s| s * 1000.0),
        )
    }

    /// `(read, write)` in bytes per second.
    fn rates(&self) -> Option<(f64, f64)> {
        unsafe {
            if PdhCollectQueryData(self.query) != 0 {
                return None;
            }
            let value = |counter: isize| {
                let mut v: PDH_FMT_COUNTERVALUE = std::mem::zeroed();
                (PdhGetFormattedCounterValue(counter, PDH_FMT_DOUBLE, std::ptr::null_mut(), &mut v) == 0 && v.CStatus == 0)
                    .then_some(v.Anonymous.doubleValue)
            };
            Some((value(self.read)?, value(self.write)?))
        }
    }
}

/// A physical drive, with what is known of it.
struct Drive {
    handle: HANDLE,
    name: String,
    /// The letters of its volumes (`C:`).
    letters: Vec<char>,
    /// In bytes (0 when it does not say).
    capacity: u64,
    /// `SSD (NVMe)`, `HDD (SATA)`...
    kind: String,
    /// Whether it says its temperature.
    hot: bool,
}

const IOCTL_STORAGE_QUERY_PROPERTY: u32 = 0x002D_1400;
const STORAGE_DEVICE_PROPERTY: u32 = 0;
const STORAGE_DEVICE_TEMPERATURE_PROPERTY: u32 = 52;

fn storage_query(handle: HANDLE, property: u32) -> Option<Vec<u8>> {
    // STORAGE_PROPERTY_QUERY: the property, the kind of query (0: the property itself), one byte of parameters
    let mut input = [0u8; 12];
    input[..4].copy_from_slice(&property.to_le_bytes());
    let mut out = vec![0u8; 512];
    let mut got = 0u32;
    let ok = unsafe {
        DeviceIoControl(
            handle,
            IOCTL_STORAGE_QUERY_PROPERTY,
            input.as_ptr().cast(),
            input.len() as u32,
            out.as_mut_ptr().cast(),
            out.len() as u32,
            &mut got,
            std::ptr::null_mut(),
        )
    };
    (ok != 0).then(|| {
        out.truncate(got as usize);
        out
    })
}

/// The drive letters of each physical drive: a volume says which disks it is on.
fn volume_disks() -> std::collections::HashMap<u32, Vec<char>> {
    let mut map: std::collections::HashMap<u32, Vec<char>> = std::collections::HashMap::new();
    for letter in 'A'..='Z' {
        let path = wide(&format!(r"\\.\{letter}:"));
        let handle = unsafe {
            CreateFileW(
                path.as_ptr(),
                0,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                std::ptr::null(),
                OPEN_EXISTING,
                0,
                std::ptr::null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            continue;
        }
        // IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS: a count, then the extents (disk number first)
        let mut out = vec![0u8; 256];
        let mut got = 0u32;
        let ok = unsafe {
            DeviceIoControl(
                handle,
                0x0056_0000,
                std::ptr::null(),
                0,
                out.as_mut_ptr().cast(),
                out.len() as u32,
                &mut got,
                std::ptr::null_mut(),
            )
        };
        unsafe { CloseHandle(handle) };
        if ok != 0 && got >= 12 {
            let count = u32::from_le_bytes(out[0..4].try_into().unwrap()).min(8) as usize;
            for n in 0..count {
                let at = 8 + n * 24;
                if let Some(b) = out.get(at..at + 4) {
                    let disk = u32::from_le_bytes(b.try_into().unwrap());
                    let letters = map.entry(disk).or_default();
                    if !letters.contains(&letter) {
                        letters.push(letter);
                    }
                }
            }
        }
    }
    map
}

fn open_drives() -> Vec<Drive> {
    let mut drives = Vec::new();
    let letters = volume_disks();
    for n in 0..16u32 {
        let path = wide(&format!(r"\\.\PhysicalDrive{n}"));
        // no access at all is wanted: the drive is only asked a question
        let handle = unsafe {
            CreateFileW(
                path.as_ptr(),
                FILE_READ_ATTRIBUTES,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                std::ptr::null(),
                OPEN_EXISTING,
                0,
                std::ptr::null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            continue;
        }
        let hot = storage_query(handle, STORAGE_DEVICE_TEMPERATURE_PROPERTY)
            .as_deref()
            .and_then(readings::drive_temperature)
            .is_some();
        let descriptor = storage_query(handle, STORAGE_DEVICE_PROPERTY);
        let model = descriptor.as_ref().and_then(|b| {
            let at = u32::from_le_bytes(b.get(16..20)?.try_into().ok()?) as usize;
            readings::text_at(b, at)
        });
        let bus = descriptor
            .as_ref()
            .and_then(|b| Some(u32::from_le_bytes(b.get(28..32)?.try_into().ok()?)))
            .map_or("", readings::bus_name);
        // DEVICE_SEEK_PENALTY_DESCRIPTOR: no seek penalty is an SSD
        let ssd = storage_query(handle, 7).and_then(|b| b.get(8).map(|p| *p == 0));
        let kind = match (ssd, bus) {
            (Some(true), "") => "SSD".to_string(),
            (Some(true), b) => format!("SSD ({b})"),
            (Some(false), "") => "HDD".to_string(),
            (Some(false), b) => format!("HDD ({b})"),
            (None, "") => String::new(),
            (None, b) => b.to_string(),
        };
        // the size: IOCTL_DISK_GET_LENGTH_INFO, else the geometry (IOCTL_DISK_GET_DRIVE_GEOMETRY_EX, whose DiskSize is at byte 24)
        let ask = |code: u32, at: usize| -> u64 {
            let mut out = [0u8; 64];
            let mut got = 0u32;
            let ok = unsafe {
                DeviceIoControl(
                    handle,
                    code,
                    std::ptr::null(),
                    0,
                    out.as_mut_ptr().cast(),
                    out.len() as u32,
                    &mut got,
                    std::ptr::null_mut(),
                )
            };
            if ok != 0 && got as usize >= at + 8 {
                u64::from_le_bytes(out[at..at + 8].try_into().unwrap())
            } else {
                0
            }
        };
        let capacity = match ask(0x0007_405C, 0) {
            0 => ask(0x0007_00A0, 24),
            n => n,
        };
        crate::winapi::log(&format!(
            "drive {n}: {model:?}, {kind}, {capacity} bytes, letters {:?}, temperature {hot}",
            letters.get(&n)
        ));
        drives.push(Drive {
            handle,
            name: model.unwrap_or_else(|| format!("Drive {n}")),
            letters: letters.get(&n).cloned().unwrap_or_default(),
            capacity,
            kind,
            hot,
        });
    }
    drives
}

pub struct Extra {
    cores: Option<Vec<CoreTimes>>,
    net: Option<(u64, u64, Instant)>,
    pdh: Option<Pdh>,
    pdh_tried: bool,
    drives: Option<Vec<Drive>>,
    /// Bluetooth devices that say their battery, asked once a minute (it walks every device Windows knows).
    batteries: Vec<(String, u8)>,
    batteries_at: Option<Instant>,
    /// The counters of the graphics engines (they list the programs that use the card, so they are made again from time to time).
    gpu: Option<Wild>,
    gpu_next: Option<Wild>,
    /// What does not change while the PC runs, found once.
    fixed: Option<Vec<Fact>>,
}

// the handles are used from one thread at a time, behind a lock
unsafe impl Send for Extra {}

impl Extra {
    pub fn new() -> Extra {
        Extra {
            cores: None,
            net: None,
            pdh: None,
            pdh_tried: false,
            drives: None,
            batteries: Vec::new(),
            batteries_at: None,
            gpu: None,
            gpu_next: None,
            fixed: None,
        }
    }

    pub fn readings(&mut self) -> Vec<Reading> {
        let mut out: Vec<Reading> = Vec::new();
        let mut add = |id: String, name: String, group: &str, kind: Kind, v: f32| out.push((id, name, group.to_string(), kind, v));
        // each core
        if let Some(now) = core_times() {
            if let Some(prev) = &self.cores {
                if prev.len() == now.len() {
                    for (i, load) in readings::core_loads(prev, &now).into_iter().enumerate() {
                        add(
                            format!("cpu-thread{i}-load"),
                            format!("Thread {}", i + 1),
                            "Processor",
                            Kind::Load,
                            load,
                        );
                    }
                }
            }
            self.cores = Some(now);
        }
        // the network
        if let Some((rx, tx)) = net_bytes() {
            let now = Instant::now();
            if let Some((prx, ptx, at)) = self.net {
                let secs = now.duration_since(at).as_secs_f32();
                add(
                    "net-down".into(),
                    "Download".into(),
                    "Network",
                    Kind::Mbps,
                    readings::mb_per_second(prx, rx, secs) * 8.0,
                );
                add(
                    "net-up".into(),
                    "Upload".into(),
                    "Network",
                    Kind::Mbps,
                    readings::mb_per_second(ptx, tx, secs) * 8.0,
                );
            }
            self.net = Some((rx, tx, now));
        }
        // the disks
        if !self.pdh_tried {
            self.pdh_tried = true;
            self.pdh = Pdh::open();
        }
        if let Some((r, w)) = self.pdh.as_ref().and_then(Pdh::rates) {
            add("disk-read".into(), "Read".into(), "Disks", Kind::Rate, r as f32 / 1_000_000.0);
            add("disk-write".into(), "Write".into(), "Disks", Kind::Rate, w as f32 / 1_000_000.0);
            let (active, response) = self.pdh.as_ref().map_or((None, None), Pdh::activity);
            if let Some(a) = active {
                add("disk-active".into(), "Active time".into(), "Disks", Kind::Load, a as f32);
            }
            if let Some(ms) = response {
                add("disk-response".into(), "Response time".into(), "Disks", Kind::Millis, ms as f32);
            }
        }
        // the drives' temperatures
        let drives = self.drives.get_or_insert_with(open_drives);
        for (i, d) in drives.iter().enumerate().filter(|(_, d)| d.hot) {
            if let Some(t) = storage_query(d.handle, STORAGE_DEVICE_TEMPERATURE_PROPERTY).and_then(|b| readings::drive_temperature(&b)) {
                add(format!("drive{i}-temp"), d.name.clone(), "Drive", Kind::Temp, t);
            }
        }
        // the memory, as Windows counts it
        if let Some(p) = performance() {
            let gb = |pages: usize| (pages as u64 * p.PageSize as u64) as f32 / (1u64 << 30) as f32;
            add(
                "mem-committed".into(),
                "Committed".into(),
                "Memory",
                Kind::Gigabytes,
                gb(p.CommitTotal),
            );
            add("mem-cached".into(), "Cached".into(), "Memory", Kind::Gigabytes, gb(p.SystemCache));
            add(
                "mem-paged".into(),
                "Paged pool".into(),
                "Memory",
                Kind::Gigabytes,
                gb(p.KernelPaged),
            );
            add(
                "mem-nonpaged".into(),
                "Non-paged pool".into(),
                "Memory",
                Kind::Gigabytes,
                gb(p.KernelNonpaged),
            );
        }
        // the graphics engines, as Task Manager shows them
        self.engines(&mut add);
        // the batteries of Bluetooth mice, keyboards and headsets
        if self.batteries_at.is_none_or(|t| t.elapsed().as_secs() >= 60) {
            self.batteries = bluetooth_batteries();
            self.batteries_at = Some(Instant::now());
        }
        for (name, percent) in &self.batteries {
            let id: String = name
                .chars()
                .filter(|c| c.is_ascii_alphanumeric())
                .collect::<String>()
                .to_lowercase();
            add(format!("battery-{id}"), name.clone(), "Battery", Kind::Load, *percent as f32);
        }
        // the battery
        let mut status: SYSTEM_POWER_STATUS = unsafe { std::mem::zeroed() };
        if unsafe { GetSystemPowerStatus(&mut status) } != 0 && status.BatteryFlag != 128 && status.BatteryLifePercent <= 100 {
            add(
                "battery-charge".into(),
                "Charge".into(),
                "Battery",
                Kind::Load,
                status.BatteryLifePercent as f32,
            );
        }
        out
    }
}

impl Drop for Extra {
    fn drop(&mut self) {
        for d in self.drives.iter().flatten() {
            unsafe { CloseHandle(d.handle) };
        }
    }
}

/// The file names of the running programs, lower case.
pub fn processes() -> Vec<String> {
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
    };
    let mut out = Vec::new();
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE {
            return out;
        }
        let mut e: PROCESSENTRY32W = std::mem::zeroed();
        e.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut ok = Process32FirstW(snap, &mut e);
        while ok != 0 {
            let len = e.szExeFile.iter().position(|c| *c == 0).unwrap_or(e.szExeFile.len());
            out.push(String::from_utf16_lossy(&e.szExeFile[..len]).to_lowercase());
            ok = Process32NextW(snap, &mut e);
        }
        CloseHandle(snap);
    }
    out
}

/// Every screen that answers a brightness question: `(handle, name, min, current, max)`. The handles must be given to `release`.
fn physical_monitors() -> Vec<(isize, String, u32, u32, u32)> {
    use windows_sys::Win32::Devices::Display::{
        GetMonitorBrightness, GetNumberOfPhysicalMonitorsFromHMONITOR, GetPhysicalMonitorsFromHMONITOR, PHYSICAL_MONITOR,
    };
    use windows_sys::Win32::Foundation::{LPARAM, RECT};
    use windows_sys::Win32::Graphics::Gdi::{EnumDisplayMonitors, HDC, HMONITOR};

    unsafe extern "system" fn each(monitor: HMONITOR, _dc: HDC, _rect: *mut RECT, data: LPARAM) -> i32 {
        let list = &mut *(data as *mut Vec<HMONITOR>);
        list.push(monitor);
        1
    }
    let mut handles: Vec<HMONITOR> = Vec::new();
    unsafe { EnumDisplayMonitors(std::ptr::null_mut(), std::ptr::null(), Some(each), &mut handles as *mut _ as LPARAM) };
    let mut out = Vec::new();
    for hm in handles {
        unsafe {
            let mut n = 0u32;
            if GetNumberOfPhysicalMonitorsFromHMONITOR(hm, &mut n) == 0 || n == 0 {
                continue;
            }
            let mut list: Vec<PHYSICAL_MONITOR> = vec![std::mem::zeroed(); n as usize];
            if GetPhysicalMonitorsFromHMONITOR(hm, n, list.as_mut_ptr()) == 0 {
                continue;
            }
            for pm in list {
                let handle = pm.hPhysicalMonitor;
                let description = pm.szPhysicalMonitorDescription;
                let len = description.iter().position(|c| *c == 0).unwrap_or(description.len());
                let name = String::from_utf16_lossy(&description[..len]);
                let (mut min, mut cur, mut max) = (0u32, 0u32, 0u32);
                if GetMonitorBrightness(handle, &mut min, &mut cur, &mut max) != 0 && max > min {
                    out.push((handle as isize, name, min, cur, max));
                } else {
                    windows_sys::Win32::Devices::Display::DestroyPhysicalMonitor(handle);
                }
            }
        }
    }
    out
}

fn release(monitors: &[(isize, String, u32, u32, u32)]) {
    for m in monitors {
        unsafe { windows_sys::Win32::Devices::Display::DestroyPhysicalMonitor(m.0 as HANDLE) };
    }
}

pub fn monitors() -> Vec<super::Monitor> {
    let found = physical_monitors();
    let out = found
        .iter()
        .enumerate()
        .map(|(i, (_, name, min, cur, max))| super::Monitor {
            id: format!("mon{i}"),
            name: if name.trim().is_empty() {
                format!("Screen {}", i + 1)
            } else {
                name.clone()
            },
            percent: readings::brightness_percent(*min, *cur, *max),
        })
        .collect();
    release(&found);
    out
}

pub fn set_monitor(id: &str, percent: u8) -> Result<(), String> {
    use windows_sys::Win32::Devices::Display::SetMonitorBrightness;
    let found = physical_monitors();
    let index: usize = id.strip_prefix("mon").and_then(|n| n.parse().ok()).ok_or("No such screen.")?;
    let result = match found.get(index) {
        Some((handle, _, min, _, max)) => {
            if unsafe { SetMonitorBrightness(*handle as HANDLE, readings::brightness_raw(*min, *max, percent)) } != 0 {
                Ok(())
            } else {
                Err("The screen refused.".to_string())
            }
        }
        None => Err("No such screen.".to_string()),
    };
    release(&found);
    result
}

/// The Bluetooth devices that say how full their battery is (Windows keeps it in a property of the device), `(name, percent)`.
/// A mouse or a headset on a maker's own USB dongle does not appear here: only that maker's protocol says its battery.
fn bluetooth_batteries() -> Vec<(String, u8)> {
    use windows_sys::core::GUID;
    use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
        SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInfo, SetupDiGetClassDevsW, SetupDiGetDevicePropertyW, DIGCF_ALLCLASSES,
        DIGCF_PRESENT, SP_DEVINFO_DATA,
    };
    use windows_sys::Win32::Devices::Properties::{DEVPKEY_NAME, DEVPROPKEY};
    let battery = DEVPROPKEY {
        fmtid: GUID {
            data1: 0x104E_A319,
            data2: 0x6EE2,
            data3: 0x4701,
            data4: [0xBD, 0x47, 0x8D, 0xDB, 0xF4, 0x25, 0xBB, 0xE5],
        },
        pid: 2,
    };
    let mut out: Vec<(String, u8)> = Vec::new();
    unsafe {
        let set = SetupDiGetClassDevsW(
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null_mut(),
            DIGCF_ALLCLASSES | DIGCF_PRESENT,
        );
        if set as isize == -1 {
            return out;
        }
        let mut i = 0;
        loop {
            let mut info: SP_DEVINFO_DATA = std::mem::zeroed();
            info.cbSize = std::mem::size_of::<SP_DEVINFO_DATA>() as u32;
            if SetupDiEnumDeviceInfo(set, i, &mut info) == 0 {
                break;
            }
            i += 1;
            let (mut kind, mut need) = (0u32, 0u32);
            let mut level = [0u8; 4];
            if SetupDiGetDevicePropertyW(set, &info, &battery, &mut kind, level.as_mut_ptr(), 4, &mut need, 0) == 0 || level[0] > 100 {
                continue;
            }
            let mut text = [0u16; 256];
            let name = if SetupDiGetDevicePropertyW(
                set,
                &info,
                &DEVPKEY_NAME,
                &mut kind,
                text.as_mut_ptr().cast(),
                (text.len() * 2) as u32,
                &mut need,
                0,
            ) != 0
            {
                let len = text.iter().position(|c| *c == 0).unwrap_or(text.len());
                String::from_utf16_lossy(&text[..len])
            } else {
                String::from("Bluetooth device")
            };
            if !out.iter().any(|(n, _)| *n == name) {
                out.push((name, level[0]));
            }
        }
        SetupDiDestroyDeviceInfoList(set);
    }
    out
}

fn performance() -> Option<windows_sys::Win32::System::ProcessStatus::PERFORMANCE_INFORMATION> {
    use windows_sys::Win32::System::ProcessStatus::{GetPerformanceInfo, PERFORMANCE_INFORMATION};
    let mut p: PERFORMANCE_INFORMATION = unsafe { std::mem::zeroed() };
    p.cb = std::mem::size_of::<PERFORMANCE_INFORMATION>() as u32;
    (unsafe { GetPerformanceInfo(&mut p, p.cb) } != 0).then_some(p)
}

const PDH_MORE_DATA: u32 = 0x8000_07D2;

/// Counters with a wildcard in the instance (`\GPU Engine(*engtype_3D)\...`): one value per instance, added up.
struct Wild {
    query: isize,
    counters: Vec<Option<isize>>,
    at: Instant,
}

impl Wild {
    fn open(paths: &[&str]) -> Option<Wild> {
        unsafe {
            let mut query = 0isize;
            if PdhOpenQueryW(std::ptr::null(), 0, &mut query) != 0 {
                return None;
            }
            let counters = paths
                .iter()
                .map(|p| {
                    let mut c = 0isize;
                    (PdhAddEnglishCounterW(query, wide(p).as_ptr(), 0, &mut c) == 0).then_some(c)
                })
                .collect();
            PdhCollectQueryData(query);
            Some(Wild {
                query,
                counters,
                at: Instant::now(),
            })
        }
    }

    /// The sum of each counter's instances (None for a counter Windows does not have).
    fn sums(&self) -> Vec<Option<f64>> {
        use windows_sys::Win32::System::Performance::{PdhGetFormattedCounterArrayW, PDH_FMT_COUNTERVALUE_ITEM_W};
        unsafe {
            if PdhCollectQueryData(self.query) != 0 {
                return vec![None; self.counters.len()];
            }
            self.counters
                .iter()
                .map(|c| {
                    let c = (*c)?;
                    let (mut size, mut count) = (0u32, 0u32);
                    let r = PdhGetFormattedCounterArrayW(c, PDH_FMT_DOUBLE, &mut size, &mut count, std::ptr::null_mut());
                    if r != PDH_MORE_DATA {
                        return (r == 0).then_some(0.0);
                    }
                    // 8-byte aligned, as the items are
                    let mut buf = vec![0u64; (size as usize).div_ceil(8)];
                    if PdhGetFormattedCounterArrayW(c, PDH_FMT_DOUBLE, &mut size, &mut count, buf.as_mut_ptr().cast()) != 0 {
                        return None;
                    }
                    let items = std::slice::from_raw_parts(buf.as_ptr().cast::<PDH_FMT_COUNTERVALUE_ITEM_W>(), count as usize);
                    Some(
                        items
                            .iter()
                            .filter(|i| i.FmtValue.CStatus <= 1)
                            .map(|i| i.FmtValue.Anonymous.doubleValue)
                            .sum(),
                    )
                })
                .collect()
        }
    }
}

impl Drop for Wild {
    fn drop(&mut self) {
        unsafe { windows_sys::Win32::System::Performance::PdhCloseQuery(self.query) };
    }
}

const ENGINES: [&str; 5] = [
    r"\GPU Engine(*engtype_3D)\Utilization Percentage",
    r"\GPU Engine(*engtype_Copy)\Utilization Percentage",
    r"\GPU Engine(*engtype_VideoEncode)\Utilization Percentage",
    r"\GPU Engine(*engtype_VideoDecode)\Utilization Percentage",
    r"\GPU Adapter Memory(*)\Shared Usage",
];

impl Extra {
    fn engines(&mut self, add: &mut impl FnMut(String, String, &str, Kind, f32)) {
        // a new set of counters is made every half minute and takes over once it has a first reading
        if let Some(next) = self.gpu_next.take() {
            if next.at.elapsed().as_millis() >= 1000 {
                self.gpu = Some(next);
            } else {
                self.gpu_next = Some(next);
            }
        }
        if self.gpu_next.is_none() && self.gpu.as_ref().is_none_or(|g| g.at.elapsed().as_secs() >= 30) {
            let fresh = Wild::open(&ENGINES);
            if self.gpu.is_none() {
                self.gpu = fresh;
                return;
            }
            self.gpu_next = fresh;
        }
        let Some(g) = &self.gpu else { return };
        let values = g.sums();
        let names = [
            ("gpu-engine-3d", "3D"),
            ("gpu-engine-copy", "Copy"),
            ("gpu-engine-encode", "Video encode"),
            ("gpu-engine-decode", "Video decode"),
        ];
        for ((id, name), v) in names.iter().zip(&values) {
            if let Some(v) = v {
                add(
                    (*id).into(),
                    (*name).into(),
                    "Graphics engine",
                    Kind::Load,
                    (*v as f32).clamp(0.0, 100.0),
                );
            }
        }
        if let Some(Some(bytes)) = values.get(4) {
            add(
                "gpu-shared-used".into(),
                "Shared memory used".into(),
                "Graphics engine",
                Kind::Gigabytes,
                *bytes as f32 / (1u64 << 30) as f32,
            );
        }
    }

    /// What is known of the machine besides the readings: what never changes is found once, the rest each time.
    pub fn facts(&mut self) -> Vec<Fact> {
        let fixed = self.fixed.get_or_insert_with(fixed_facts).clone();
        let mut out = fixed;
        let fact = |group: &str, label: &str, value: String| Fact {
            group: group.into(),
            label: label.into(),
            value,
        };
        if let Some(p) = performance() {
            let gb = |pages: usize| (pages as u64 * p.PageSize as u64) as f64 / (1u64 << 30) as f64;
            out.push(fact("Processor", "Processes", p.ProcessCount.to_string()));
            out.push(fact("Processor", "Threads", p.ThreadCount.to_string()));
            out.push(fact("Processor", "Handles", p.HandleCount.to_string()));
            out.push(fact(
                "Memory",
                "Committed",
                format!("{:.1}/{:.1} GB", gb(p.CommitTotal), gb(p.CommitLimit)),
            ));
            out.push(fact("Memory", "Available", format!("{:.1} GB", gb(p.PhysicalAvailable))));
        }
        let up = unsafe { windows_sys::Win32::System::SystemInformation::GetTickCount64() } / 1000;
        out.push(fact("Processor", "Up time", readings::uptime_text(up)));
        for (i, d) in self.drives.get_or_insert_with(open_drives).iter().enumerate() {
            let group = format!("Drive {i}: {}", d.name);
            if d.capacity > 0 {
                out.push(fact(&group, "Capacity", readings::capacity_text(d.capacity)));
            }
            if !d.kind.is_empty() {
                out.push(fact(&group, "Type", d.kind.clone()));
            }
            if !d.letters.is_empty() {
                let l: Vec<String> = d.letters.iter().map(|c| format!("{c}:")).collect();
                out.push(fact(&group, "Volumes", l.join(" ")));
                let system = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into()).to_uppercase();
                out.push(fact(&group, "System disk", if l.contains(&system) { "Yes" } else { "No" }.into()));
            }
        }
        out
    }
}

fn registry_dword(sub: &str, name: &str) -> Option<u32> {
    use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD};
    let mut v = 0u32;
    let mut size = 4u32;
    let r = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            wide(sub).as_ptr(),
            wide(name).as_ptr(),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            (&mut v as *mut u32).cast(),
            &mut size,
        )
    };
    (r == 0).then_some(v)
}

fn registry_text(sub: &str, name: &str) -> Option<String> {
    use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ};
    let mut buf = [0u16; 256];
    let mut size = (buf.len() * 2) as u32;
    let r = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            wide(sub).as_ptr(),
            wide(name).as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            buf.as_mut_ptr().cast(),
            &mut size,
        )
    };
    if r != 0 {
        return None;
    }
    let len = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
    let text = String::from_utf16_lossy(&buf[..len]).trim().to_string();
    (!text.is_empty()).then_some(text)
}

fn topology() -> readings::Topology {
    use windows_sys::Win32::System::SystemInformation::GetLogicalProcessorInformationEx;
    let mut len = 0u32;
    unsafe { GetLogicalProcessorInformationEx(0xFFFF, std::ptr::null_mut(), &mut len) };
    if len == 0 {
        return readings::Topology::default();
    }
    let mut buf = vec![0u8; len as usize];
    if unsafe { GetLogicalProcessorInformationEx(0xFFFF, buf.as_mut_ptr().cast(), &mut len) } == 0 {
        return readings::Topology::default();
    }
    readings::cpu_topology(&buf[..len as usize])
}

fn memory_modules() -> readings::MemoryModules {
    use windows_sys::Win32::System::SystemInformation::GetSystemFirmwareTable;
    // 'RSMB'
    const SMBIOS: u32 = 0x5253_4D42;
    let size = unsafe { GetSystemFirmwareTable(SMBIOS, 0, std::ptr::null_mut(), 0) } as usize;
    if size <= 8 {
        return readings::MemoryModules::default();
    }
    let mut buf = vec![0u8; size];
    let got = unsafe { GetSystemFirmwareTable(SMBIOS, 0, buf.as_mut_ptr().cast(), size as u32) } as usize;
    // the table follows a header of eight bytes
    readings::smbios_memory(buf.get(8..got.min(size)).unwrap_or_default())
}

/// The first adapter that is up and has a gateway: its name, kind, speed and addresses.
fn network_facts() -> Vec<Fact> {
    use windows_sys::Win32::NetworkManagement::IpHelper::{GetAdaptersAddresses, GAA_FLAG_INCLUDE_GATEWAYS, IP_ADAPTER_ADDRESSES_LH};
    let mut size = 15_000u32;
    let mut buf = vec![0u64; (size as usize).div_ceil(8)];
    let mut r = unsafe { GetAdaptersAddresses(0, GAA_FLAG_INCLUDE_GATEWAYS, std::ptr::null(), buf.as_mut_ptr().cast(), &mut size) };
    if r == 111 {
        buf = vec![0u64; (size as usize).div_ceil(8)];
        r = unsafe { GetAdaptersAddresses(0, GAA_FLAG_INCLUDE_GATEWAYS, std::ptr::null(), buf.as_mut_ptr().cast(), &mut size) };
    }
    if r != 0 {
        return Vec::new();
    }
    let text = |p: *const u16| -> String {
        if p.is_null() {
            return String::new();
        }
        let mut n = 0;
        unsafe {
            while *p.add(n) != 0 {
                n += 1;
            }
            String::from_utf16_lossy(std::slice::from_raw_parts(p, n))
        }
    };
    let mut a = buf.as_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
    unsafe {
        while !a.is_null() {
            let ad = &*a;
            // 1: up; 24: a loopback; 131: a tunnel
            if ad.OperStatus == 1 && ad.IfType != 24 && ad.IfType != 131 && !ad.FirstGatewayAddress.is_null() {
                let group = "Network";
                let fact = |label: &str, value: String| Fact {
                    group: group.into(),
                    label: label.into(),
                    value,
                };
                let mut out = vec![fact("Adapter", text(ad.Description)), fact("Name", text(ad.FriendlyName))];
                out.push(fact(
                    "Connection type",
                    match ad.IfType {
                        6 => "Ethernet",
                        71 => "Wi-Fi",
                        _ => "Other",
                    }
                    .into(),
                ));
                if ad.TransmitLinkSpeed > 0 && ad.TransmitLinkSpeed != u64::MAX {
                    let mbps = ad.TransmitLinkSpeed / 1_000_000;
                    out.push(fact(
                        "Link speed",
                        if mbps >= 1000 {
                            format!("{} Gbps", mbps / 1000)
                        } else {
                            format!("{mbps} Mbps")
                        },
                    ));
                }
                let (mut v4, mut v6) = (None, None);
                let mut u = ad.FirstUnicastAddress;
                while !u.is_null() {
                    let sa = (*u).Address.lpSockaddr;
                    if !sa.is_null() {
                        let family = *(sa as *const u16);
                        let bytes = sa as *const u8;
                        if family == 2 && v4.is_none() {
                            v4 = Some(std::net::Ipv4Addr::new(*bytes.add(4), *bytes.add(5), *bytes.add(6), *bytes.add(7)).to_string());
                        } else if family == 23 && v6.is_none() {
                            let mut o = [0u8; 16];
                            std::ptr::copy_nonoverlapping(bytes.add(8), o.as_mut_ptr(), 16);
                            let ip = std::net::Ipv6Addr::from(o);
                            // the link-local address (fe80::) says little
                            if (o[0] != 0xFE || o[1] & 0xC0 != 0x80) && !ip.is_loopback() {
                                v6 = Some(ip.to_string());
                            }
                        }
                    }
                    u = (*u).Next;
                }
                if let Some(v) = v4 {
                    out.push(fact("IPv4 address", v));
                }
                if let Some(v) = v6 {
                    out.push(fact("IPv6 address", v));
                }
                return out;
            }
            a = ad.Next;
        }
    }
    Vec::new()
}

fn fixed_facts() -> Vec<Fact> {
    use windows_sys::Win32::System::SystemInformation::{GetPhysicallyInstalledSystemMemory, GlobalMemoryStatusEx, MEMORYSTATUSEX};
    use windows_sys::Win32::System::Threading::IsProcessorFeaturePresent;
    let mut out = Vec::new();
    let mut fact = |group: &str, label: &str, value: String| {
        out.push(Fact {
            group: group.into(),
            label: label.into(),
            value,
        })
    };
    if let Some(model) = registry_text(r"HARDWARE\DESCRIPTION\System\CentralProcessor\0", "ProcessorNameString") {
        fact("Processor", "Model", model);
    }
    if let Some(mhz) = registry_dword(r"HARDWARE\DESCRIPTION\System\CentralProcessor\0", "~MHz") {
        fact("Processor", "Base speed", format!("{:.2} GHz", mhz as f64 / 1000.0));
    }
    let t = topology();
    if t.sockets > 0 {
        fact("Processor", "Sockets", t.sockets.to_string());
        fact("Processor", "Cores", t.cores.to_string());
    }
    let logical = unsafe { windows_sys::Win32::System::Threading::GetActiveProcessorCount(0xFFFF) };
    fact("Processor", "Logical processors", logical.to_string());
    // 21: PF_VIRT_FIRMWARE_ENABLED
    fact(
        "Processor",
        "Virtualization",
        if unsafe { IsProcessorFeaturePresent(21) } != 0 {
            "Enabled"
        } else {
            "Disabled"
        }
        .into(),
    );
    for (label, bytes) in [("L1 cache", t.l1), ("L2 cache", t.l2), ("L3 cache", t.l3)] {
        if bytes > 0 {
            fact("Processor", label, readings::cache_text(bytes));
        }
    }
    let m = memory_modules();
    if m.slots > 0 {
        if m.speed > 0 {
            fact("Memory", "Speed", format!("{} MT/s", m.speed));
        }
        fact("Memory", "Slots used", format!("{} of {}", m.used, m.slots));
        if !m.form.is_empty() {
            fact("Memory", "Form factor", m.form.clone());
        }
        if !m.kind.is_empty() {
            fact("Memory", "Type", m.kind.clone());
        }
    }
    let mut installed_kb = 0u64;
    let mut status: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
    status.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
    if unsafe { GetPhysicallyInstalledSystemMemory(&mut installed_kb) } != 0
        && unsafe { GlobalMemoryStatusEx(&mut status) } != 0
        && installed_kb * 1024 > status.ullTotalPhys
    {
        fact(
            "Memory",
            "Hardware reserved",
            format!("{} MB", (installed_kb * 1024 - status.ullTotalPhys) >> 20),
        );
    }
    out.extend(network_facts());
    out
}
