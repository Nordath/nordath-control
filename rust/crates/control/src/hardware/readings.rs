// Copyright (C) 2026 the Nordath Control contributors (AUTHORS.md). SPDX-License-Identifier: GPL-3.0-only
//! The arithmetic and the parsing behind the extra sensors (per-core load, network speed, drive temperature). Pure, so that it is tested everywhere;
//! `extra.rs` does the Windows calls.

/// `(idle, total)` times of one core.
pub type CoreTimes = (i64, i64);

/// How busy each core was between two reads, in percent.
pub fn core_loads(prev: &[CoreTimes], now: &[CoreTimes]) -> Vec<f32> {
    now.iter()
        .zip(prev)
        .map(|(n, p)| {
            let total = (n.1 - p.1) as f32;
            let idle = (n.0 - p.0) as f32;
            if total <= 0.0 {
                0.0
            } else {
                (100.0 * (1.0 - idle / total)).clamp(0.0, 100.0)
            }
        })
        .collect()
}

/// Megabytes per second between two readings of a byte counter. A counter that went backwards (an adapter that went away) reads as zero.
pub fn mb_per_second(prev: u64, now: u64, seconds: f32) -> f32 {
    if seconds <= 0.0 || now < prev {
        return 0.0;
    }
    (now - prev) as f32 / seconds / 1_000_000.0
}

/// The temperature in a `STORAGE_TEMPERATURE_DATA_DESCRIPTOR` (what Windows answers to a drive's temperature query): the first sensor that says
/// something sensible. `None` for an answer that is too short or has no reading.
pub fn drive_temperature(buf: &[u8]) -> Option<f32> {
    // Version u32, Size u32, CriticalTemperature i16, WarningTemperature i16, InfoCount u16, Reserved0 [u8; 2], Reserved1 [u32; 2] (24 bytes),
    // then the infos (Index u16, Temperature i16, thresholds and flags: 16 bytes each)
    if buf.len() < 24 {
        return None;
    }
    let count = u16::from_le_bytes([buf[12], buf[13]]) as usize;
    (0..count).find_map(|i| {
        let at = 24 + i * 16;
        let t = i16::from_le_bytes([*buf.get(at + 2)?, *buf.get(at + 3)?]);
        (1..=125).contains(&t).then_some(t as f32)
    })
}

/// A text at `offset` in a buffer, up to its end (a zero), trimmed: the model name of a drive in `STORAGE_DEVICE_DESCRIPTOR`.
pub fn text_at(buf: &[u8], offset: usize) -> Option<String> {
    if offset == 0 || offset >= buf.len() {
        return None;
    }
    let end = buf[offset..].iter().position(|b| *b == 0).map_or(buf.len(), |n| offset + n);
    let s = String::from_utf8_lossy(&buf[offset..end]).trim().to_string();
    (!s.is_empty()).then_some(s)
}

/// A monitor's brightness setting (its own scale: `min..=max`) in percent.
pub fn brightness_percent(min: u32, current: u32, max: u32) -> u8 {
    if max <= min {
        return 0;
    }
    (100.0 * (current.clamp(min, max) - min) as f32 / (max - min) as f32).round() as u8
}

/// The setting on the monitor's own scale for a percent.
pub fn brightness_raw(min: u32, max: u32, percent: u8) -> u32 {
    min + ((max.saturating_sub(min)) as f32 * percent.min(100) as f32 / 100.0).round() as u32
}

/// What Windows says of the processor's layout (`GetLogicalProcessorInformationEx` with every relationship).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Topology {
    pub sockets: u32,
    pub cores: u32,
    /// The sizes of the caches, in bytes, all instances added (what Task Manager shows).
    pub l1: u64,
    pub l2: u64,
    pub l3: u64,
}

/// Reads the records of `GetLogicalProcessorInformationEx(RelationAll)`: each starts with its kind and its size.
pub fn cpu_topology(buf: &[u8]) -> Topology {
    let mut t = Topology::default();
    let mut at = 0usize;
    while at + 8 <= buf.len() {
        let kind = u32::from_le_bytes(buf[at..at + 4].try_into().unwrap());
        let size = u32::from_le_bytes(buf[at + 4..at + 8].try_into().unwrap()) as usize;
        if size < 8 || at + size > buf.len() {
            break;
        }
        match kind {
            0 => t.cores += 1,
            3 => t.sockets += 1,
            // RelationCache: level u8, associativity u8, line size u16, size u32, type u32 (0 unified, 1 instruction, 2 data, 3 trace)
            2 if size >= 8 + 12 => {
                let level = buf[at + 8];
                let bytes = u32::from_le_bytes(buf[at + 12..at + 16].try_into().unwrap()) as u64;
                match level {
                    1 => t.l1 += bytes,
                    2 => t.l2 += bytes,
                    3 => t.l3 += bytes,
                    _ => {}
                }
            }
            _ => {}
        }
        at += size;
    }
    t
}

/// A size as Task Manager writes it: `640 KB`, `8.0 MB`, `96.0 MB`.
pub fn cache_text(bytes: u64) -> String {
    if bytes >= 1 << 20 {
        format!("{:.1} MB", bytes as f64 / (1u64 << 20) as f64)
    } else {
        format!("{} KB", bytes >> 10)
    }
}

/// The memory modules the firmware lists.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MemoryModules {
    /// Slots on the board.
    pub slots: u32,
    /// Slots with a module in them.
    pub used: u32,
    /// The speed the modules run at, MT/s (0 when unknown).
    pub speed: u32,
    /// `DIMM`, `SODIMM`...
    pub form: String,
    /// `DDR5`...
    pub kind: String,
}

/// The `Type 17` (memory device) structures of the SMBIOS table that `GetSystemFirmwareTable('RSMB')` returns (after its 8-byte header).
pub fn smbios_memory(table: &[u8]) -> MemoryModules {
    let mut m = MemoryModules::default();
    let mut at = 0usize;
    while at + 4 <= table.len() {
        let (kind, len) = (table[at], table[at + 1] as usize);
        if len < 4 || at + len > table.len() {
            break;
        }
        if kind == 127 {
            break;
        }
        if kind == 17 && len >= 0x15 {
            let s = &table[at..at + len];
            let u16_at = |o: usize| s.get(o..o + 2).map_or(0, |b| u16::from_le_bytes([b[0], b[1]]) as u32);
            m.slots += 1;
            if u16_at(0x0C) != 0 {
                m.used += 1;
                let configured = if len >= 0x22 { u16_at(0x20) } else { 0 };
                let speed = if configured != 0 { configured } else { u16_at(0x15) };
                m.speed = m.speed.max(speed);
                m.form = match s[0x0E] {
                    0x09 => "DIMM",
                    0x0D => "SODIMM",
                    0x0B => "RIMM",
                    _ => "",
                }
                .to_string();
                m.kind = match s[0x12] {
                    0x1A => "DDR4",
                    0x22 => "DDR5",
                    0x18 => "DDR3",
                    0x13 => "DDR2",
                    0x23 => "LPDDR5",
                    0x1E => "LPDDR4",
                    _ => "",
                }
                .to_string();
            }
        }
        // the strings that follow the structure end with two zero bytes
        let mut end = at + len;
        while end + 1 < table.len() && !(table[end] == 0 && table[end + 1] == 0) {
            end += 1;
        }
        at = end + 2;
    }
    m
}

/// The kind of connection of a drive (`STORAGE_BUS_TYPE`).
pub fn bus_name(bus: u32) -> &'static str {
    match bus {
        17 => "NVMe",
        11 => "SATA",
        3 => "ATA",
        7 => "USB",
        8 => "RAID",
        1 => "SCSI",
        10 => "SAS",
        _ => "",
    }
}

/// `1.8 TB`, `931 GB`: a drive's size as it is sold (1000-based, as Task Manager shows it).
pub fn capacity_text(bytes: u64) -> String {
    let gb = bytes as f64 / 1e9;
    if gb >= 1000.0 {
        format!("{:.1} TB", gb / 1000.0)
    } else {
        format!("{:.0} GB", gb)
    }
}

/// `00000000:01:00.0` (a PCI address as the driver writes it) as Task Manager says it.
pub fn pci_location(bus_id: &str) -> Option<String> {
    let mut parts = bus_id.rsplit(':');
    let last = parts.next()?;
    let bus = u32::from_str_radix(parts.next()?, 16).ok()?;
    let (device, function) = last.split_once('.')?;
    let device = u32::from_str_radix(device, 16).ok()?;
    let function = u32::from_str_radix(function.trim(), 16).ok()?;
    Some(format!("PCI bus {bus}, device {device}, function {function}"))
}

/// `3 days, 2:05:09` / `6:55:39`.
pub fn uptime_text(seconds: u64) -> String {
    let (d, h, m, s) = (seconds / 86_400, seconds / 3600 % 24, seconds / 60 % 60, seconds % 60);
    if d > 0 {
        format!("{d}:{h:02}:{m:02}:{s:02}")
    } else {
        format!("{h}:{m:02}:{s:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(kind: u32, body: &[u8]) -> Vec<u8> {
        let mut v = Vec::new();
        v.extend_from_slice(&kind.to_le_bytes());
        v.extend_from_slice(&((8 + body.len()) as u32).to_le_bytes());
        v.extend_from_slice(body);
        v
    }

    fn cache(level: u8, bytes: u32) -> Vec<u8> {
        let mut body = vec![level, 8, 64, 0];
        body.extend_from_slice(&bytes.to_le_bytes());
        body.extend_from_slice(&[0; 8]);
        record(2, &body)
    }

    #[test]
    fn the_caches_and_cores_are_counted_from_windows_records() {
        let mut buf = record(3, &[0; 4]);
        for _ in 0..8 {
            buf.extend(record(0, &[0; 4]));
            buf.extend(cache(1, 32 * 1024));
            buf.extend(cache(1, 48 * 1024));
            buf.extend(cache(2, 1024 * 1024));
        }
        buf.extend(cache(3, 96 * 1024 * 1024));
        let t = cpu_topology(&buf);
        assert_eq!((t.sockets, t.cores), (1, 8));
        assert_eq!(cache_text(t.l1), "640 KB");
        assert_eq!(cache_text(t.l2), "8.0 MB");
        assert_eq!(cache_text(t.l3), "96.0 MB");
        // a cut record stops the reading without a panic
        assert_eq!(cpu_topology(&buf[..buf.len() - 3]).cores, 8);
        assert_eq!(cpu_topology(&[1, 2, 3]), Topology::default());
    }

    fn module(size: u16, speed: u16, configured: u16, form: u8, kind: u8) -> Vec<u8> {
        let mut s = vec![0u8; 0x22];
        s[0] = 17;
        s[1] = 0x22;
        s[0x0C..0x0E].copy_from_slice(&size.to_le_bytes());
        s[0x0E] = form;
        s[0x12] = kind;
        s[0x15..0x17].copy_from_slice(&speed.to_le_bytes());
        s[0x20..0x22].copy_from_slice(&configured.to_le_bytes());
        s.extend_from_slice(b"Slot\0\0");
        s
    }

    #[test]
    fn the_memory_slots_and_speed_come_from_the_firmware_table() {
        let mut table = Vec::new();
        table.extend(module(32768, 6400, 6600, 9, 0x22));
        table.extend(module(0, 0, 0, 9, 2));
        table.extend(module(32768, 6400, 6600, 9, 0x22));
        table.extend(module(0, 0, 0, 9, 2));
        table.extend([127, 4, 0, 0, 0, 0]);
        let m = memory_of(&table);
        assert_eq!((m.slots, m.used, m.speed), (4, 2, 6600));
        assert_eq!((m.form.as_str(), m.kind.as_str()), ("DIMM", "DDR5"));
        assert_eq!(smbios_memory(&[]), MemoryModules::default());
    }

    fn memory_of(t: &[u8]) -> MemoryModules {
        smbios_memory(t)
    }

    #[test]
    fn a_drive_is_described_as_it_is_sold() {
        assert_eq!(bus_name(17), "NVMe");
        assert_eq!(bus_name(99), "");
        assert_eq!(capacity_text(2_000_398_934_016), "2.0 TB");
        assert_eq!(capacity_text(500_107_862_016), "500 GB");
    }

    #[test]
    fn a_pci_address_and_an_uptime_are_written_as_task_manager_does() {
        assert_eq!(pci_location("00000000:01:00.0").as_deref(), Some("PCI bus 1, device 0, function 0"));
        assert_eq!(pci_location("nonsense"), None);
        assert_eq!(uptime_text(6 * 3600 + 55 * 60 + 39), "6:55:39");
        assert_eq!(uptime_text(2 * 86_400 + 3661), "2:01:01:01");
    }

    #[test]
    fn a_monitors_own_scale_is_turned_into_percent_and_back() {
        assert_eq!(brightness_percent(0, 50, 100), 50);
        assert_eq!(brightness_percent(10, 10, 90), 0);
        assert_eq!(brightness_percent(10, 90, 90), 100);
        assert_eq!(brightness_percent(0, 5, 0), 0);
        assert_eq!(brightness_raw(10, 90, 50), 50);
        assert_eq!(brightness_raw(0, 255, 100), 255);
        assert_eq!(brightness_raw(0, 255, 0), 0);
        assert_eq!(brightness_raw(0, 100, 250), 100);
    }

    #[test]
    fn a_core_is_as_busy_as_the_time_it_was_not_idle() {
        let prev = [(100, 200), (50, 100)];
        let now = [(150, 300), (150, 200)];
        let loads = core_loads(&prev, &now);
        assert!((loads[0] - 50.0).abs() < 0.01);
        assert!(loads[1].abs() < 0.01);
        // nothing elapsed, or a counter that went back
        assert_eq!(core_loads(&prev, &prev), vec![0.0, 0.0]);
    }

    #[test]
    fn a_speed_is_the_bytes_over_the_time() {
        assert!((mb_per_second(0, 3_000_000, 1.5) - 2.0).abs() < 0.001);
        assert_eq!(mb_per_second(10, 5, 1.0), 0.0);
        assert_eq!(mb_per_second(0, 10, 0.0), 0.0);
    }

    #[test]
    fn a_drives_temperature_is_read_from_windows_answer_and_a_short_one_is_refused() {
        let mut buf = vec![0u8; 24 + 32];
        buf[12] = 2; // two sensors
                     // the first says nothing (-32768), the second 47 degrees (the header is 24 bytes, each sensor 16)
        buf[24 + 2..24 + 4].copy_from_slice(&i16::MIN.to_le_bytes());
        buf[24 + 16 + 2..24 + 16 + 4].copy_from_slice(&47i16.to_le_bytes());
        assert_eq!(drive_temperature(&buf), Some(47.0));
        assert_eq!(drive_temperature(&buf[..10]), None);
        buf[12] = 0;
        assert_eq!(drive_temperature(&buf), None);
    }

    #[test]
    fn a_drives_name_is_the_text_where_the_descriptor_says() {
        let mut buf = vec![0u8; 64];
        buf[40..52].copy_from_slice(b"Samsung 990 ");
        assert_eq!(text_at(&buf, 40).as_deref(), Some("Samsung 990"));
        assert_eq!(text_at(&buf, 0), None);
        assert_eq!(text_at(&buf, 100), None);
        assert_eq!(text_at(&buf, 60), None);
    }
}
