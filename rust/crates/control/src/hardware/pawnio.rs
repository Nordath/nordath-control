// Copyright (C) 2026 the Nordath Control contributors (AUTHORS.md). SPDX-License-Identifier: GPL-3.0-only
//! The PawnIO driver, from the user side: finding it, loading its library, giving it the `LpcIO` module (the one that reaches the Super I/O chip), and
//! talking to the chip through it ([`Board`]). The driver and its library are not Nordath Control's: they come from the installer in `driver.rs`. The module is
//! LGPL-2.1 and comes from `namazso/PawnIO.Modules` (see `assets/pawnio`).

use super::ene::{self, Smbus, Stick};
use super::superio::{Detected, FanReading, Io, Reading, SuperIo, CONFIG_PORTS};
use std::ffi::c_void;
use std::path::PathBuf;
use std::time::Duration;
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ};
use windows_sys::Win32::System::Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject};

const LPC_IO: &[u8] = include_bytes!("../../assets/pawnio/LpcIO.bin");
const SMBUS_PIIX4: &[u8] = include_bytes!("../../assets/pawnio/SmbusPIIX4.bin");
const SMBUS_I801: &[u8] = include_bytes!("../../assets/pawnio/SmbusI801.bin");
const AMD_FAMILY_17: &[u8] = include_bytes!("../../assets/pawnio/AMDFamily17.bin");

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// The folder PawnIO is installed in, when its library is there.
pub fn install_dir() -> Option<PathBuf> {
    let from_registry = unsafe {
        let key = wide(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\PawnIO");
        let name = wide("InstallLocation");
        let mut buf = [0u16; 520];
        let mut size = std::mem::size_of_val(&buf) as u32;
        let status = RegGetValueW(
            HKEY_LOCAL_MACHINE,
            key.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            buf.as_mut_ptr() as *mut c_void,
            &mut size,
        );
        (status == 0).then(|| {
            let len = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
            PathBuf::from(String::from_utf16_lossy(&buf[..len]))
        })
    };
    let fallback = std::env::var_os("ProgramFiles").map(|p| PathBuf::from(p).join("PawnIO"));
    from_registry
        .into_iter()
        .chain(fallback)
        .find(|d| d.join("PawnIOLib.dll").is_file())
}

pub fn installed() -> bool {
    install_dir().is_some()
}

/// Runs the installer downloaded by `driver::fetch`, silently, and says whether Windows wants a restart.
pub fn run_installer(file: &std::path::Path) -> Result<bool, String> {
    use std::os::windows::process::CommandExt;
    let status = std::process::Command::new(file)
        .args(["-install", "-silent"])
        .creation_flags(0x0800_0000) // no console window
        .status()
        .map_err(|e| format!("the installer could not be started ({e})"))?;
    super::driver::outcome(status.code().unwrap_or(-1))
}

type Open = unsafe extern "system" fn(*mut HANDLE) -> i32;
type Load = unsafe extern "system" fn(HANDLE, *const u8, usize) -> i32;
type Execute = unsafe extern "system" fn(HANDLE, *const u8, *const u64, usize, *mut u64, usize, *mut usize) -> i32;
type Close = unsafe extern "system" fn(HANDLE) -> i32;

/// A module loaded into the driver: the functions it exports can be called.
struct Module {
    handle: HANDLE,
    execute: Execute,
    close: Close,
}

impl Module {
    fn open(dir: &std::path::Path, blob: &[u8]) -> Result<Module, String> {
        unsafe {
            let dll = wide(&dir.join("PawnIOLib.dll").to_string_lossy());
            let lib = LoadLibraryW(dll.as_ptr());
            if lib.is_null() {
                return Err("PawnIO's library could not be loaded".into());
            }
            let sym =
                |name: &[u8]| GetProcAddress(lib, name.as_ptr()).ok_or_else(|| "PawnIO's library is not the expected one".to_string());
            let open: Open = std::mem::transmute(sym(b"pawnio_open\0")?);
            let load: Load = std::mem::transmute(sym(b"pawnio_load\0")?);
            let execute: Execute = std::mem::transmute(sym(b"pawnio_execute\0")?);
            let close: Close = std::mem::transmute(sym(b"pawnio_close\0")?);
            let mut handle: HANDLE = std::ptr::null_mut();
            let hr = open(&mut handle);
            if hr < 0 {
                return Err(format!(
                    "the PawnIO driver does not answer ({hr:#010x}); it may need a restart of Windows"
                ));
            }
            let hr = load(handle, blob.as_ptr(), blob.len());
            if hr < 0 {
                close(handle);
                return Err(format!("PawnIO refused the module ({hr:#010x})"));
            }
            Ok(Module { handle, execute, close })
        }
    }

    fn call(&self, name: &str, input: &[u64], outputs: usize) -> Result<Vec<u64>, String> {
        let name_c = format!("{name}\0");
        let mut out = vec![0u64; outputs];
        let mut returned = 0usize;
        let hr = unsafe {
            (self.execute)(
                self.handle,
                name_c.as_ptr(),
                input.as_ptr(),
                input.len(),
                if outputs == 0 { std::ptr::null_mut() } else { out.as_mut_ptr() },
                outputs,
                &mut returned,
            )
        };
        if hr < 0 {
            return Err(format!("{name} failed ({hr:#010x})"));
        }
        Ok(out)
    }
}

impl Drop for Module {
    fn drop(&mut self) {
        unsafe {
            (self.close)(self.handle);
        }
    }
}

/// A lock that every program of a kind takes first (ASUS's own software too), so that two never talk to the same hardware at once.
struct IsaBus(HANDLE);

impl IsaBus {
    /// The lock of the Super I/O chip.
    fn new() -> IsaBus {
        IsaBus::named("Global\\Access_ISABUS.HTP.Method")
    }

    /// The lock of the PCI configuration space, which the processor's own bus is reached through.
    fn pci() -> IsaBus {
        IsaBus::named("Global\\Access_PCI")
    }

    fn named(name: &str) -> IsaBus {
        IsaBus(unsafe { CreateMutexW(std::ptr::null(), 0, wide(name).as_ptr()) })
    }

    /// Holds the lock while `f` runs; an error when someone else keeps it too long (the next round tries again).
    fn with<T>(&self, f: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
        if self.0.is_null() {
            return f();
        }
        // WAIT_OBJECT_0 or WAIT_ABANDONED (the previous holder ended without letting go): both give us the lock
        match unsafe { WaitForSingleObject(self.0, 200) } {
            0 | 0x80 => {}
            _ => return Err("the motherboard's chip is busy".into()),
        }
        let result = f();
        unsafe { ReleaseMutex(self.0) };
        result
    }
}

impl Drop for IsaBus {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { CloseHandle(self.0) };
        }
    }
}

/// The LpcIO module as the chip's [`Io`].
struct Lpc<'a>(&'a Module);

impl Io for Lpc<'_> {
    fn port_in(&mut self, port: u16) -> Result<u8, String> {
        Ok(self.0.call("ioctl_pio_inb", &[port as u64], 1)?[0] as u8)
    }
    fn port_out(&mut self, port: u16, value: u8) -> Result<(), String> {
        self.0.call("ioctl_pio_outb", &[port as u64, value as u64], 0).map(|_| ())
    }
    fn config_in(&mut self, reg: u8) -> Result<u8, String> {
        Ok(self.0.call("ioctl_superio_inb", &[reg as u64], 1)?[0] as u8)
    }
    fn config_out(&mut self, reg: u8, value: u8) -> Result<(), String> {
        self.0.call("ioctl_superio_outb", &[reg as u64, value as u64], 0).map(|_| ())
    }
    fn find_ports(&mut self) -> Result<(), String> {
        self.0.call("ioctl_find_bars", &[], 0).map(|_| ())
    }
    fn sleep(&mut self, d: Duration) {
        std::thread::sleep(d);
    }
}

/// A Super I/O chip of the motherboard, reached through the driver.
pub struct Board {
    module: Module,
    bus: IsaBus,
    chip: SuperIo,
}

// the handles are used from one thread at a time, behind the owner's lock
unsafe impl Send for Board {}

/// What was found at the two places a board can have a chip.
#[derive(Default)]
pub struct Boards {
    pub chips: Vec<Board>,
    /// Chips nobody here knows, by the number they give themselves.
    pub unknown: Vec<u16>,
    pub errors: Vec<String>,
}

impl Board {
    /// Looks at both places; one that fails does not hide the other. `name` is the motherboard's maker and model.
    pub fn find(name: &str) -> Result<Boards, String> {
        let dir = install_dir().ok_or("PawnIO is not installed")?;
        let mut out = Boards::default();
        for (slot, port) in CONFIG_PORTS.iter().enumerate() {
            // each chip keeps a module of its own: the module remembers one chip's ports
            let module = Module::open(&dir, LPC_IO)?;
            let bus = IsaBus::new();
            let found = bus.with(|| {
                module.call("ioctl_select_slot", &[slot as u64], 0)?;
                SuperIo::detect(&mut Lpc(&module), *port, name)
            });
            match found {
                Ok(Detected::Chip(chip)) => out.chips.push(Board { module, bus, chip: *chip }),
                Ok(Detected::Unknown(id)) => out.unknown.push(id),
                Ok(Detected::Nothing) => {}
                Err(e) => out.errors.push(e),
            }
        }
        Ok(out)
    }

    pub fn name(&self) -> &'static str {
        self.chip.chip.name()
    }

    pub fn fans(&self) -> Result<Vec<FanReading>, String> {
        self.bus.with(|| self.chip.fans(&mut Lpc(&self.module)))
    }

    pub fn temperatures(&self) -> Result<Vec<Reading>, String> {
        self.bus.with(|| self.chip.temperatures(&mut Lpc(&self.module)))
    }

    pub fn voltages(&self) -> Result<Vec<Reading>, String> {
        self.bus.with(|| self.chip.voltages(&mut Lpc(&self.module)))
    }

    pub fn can_drive(&self) -> bool {
        self.chip.can_drive()
    }

    pub fn tested(&self) -> bool {
        self.chip.tested()
    }

    /// Drives a fan channel at a percent, or gives it back to the chip (`None`).
    pub fn set_fan(&self, channel: usize, percent: Option<u8>) -> Result<(), String> {
        self.bus.with(|| self.chip.set_fan(&mut Lpc(&self.module), channel, percent))
    }

    /// Gives back every channel Nordath Control drove.
    pub fn give_back_all(&self) {
        let _ = self.bus.with(|| {
            self.chip.give_back_all(&mut Lpc(&self.module));
            Ok(())
        });
    }
}

/// The memory's lighting, through the module of the chipset's SMBus controller (`SmbusPIIX4` on AMD boards, `SmbusI801` on Intel's): the sticks that have an
/// Aura lighting chip.
pub struct Dram {
    module: Module,
    bus: IsaBus,
    /// The chipset's SMBus port the memory is on; Intel's controller has only one, and nothing to choose.
    port: Option<u64>,
    pub sticks: Vec<Stick>,
}

// the handles are used from one thread at a time, behind the bus lock
unsafe impl Send for Dram {}
unsafe impl Sync for Dram {}

/// One transfer at a time, over the module.
struct Chipset<'a>(&'a Module);

impl Smbus for Chipset<'_> {
    fn read_byte(&mut self, addr: u8) -> Result<u8, String> {
        Ok(self.0.call("ioctl_smbus_xfer", &[addr as u64, 1, 0, 1], 1)?[0] as u8)
    }
    fn read_byte_data(&mut self, addr: u8, command: u8) -> Result<u8, String> {
        Ok(self.0.call("ioctl_smbus_xfer", &[addr as u64, 1, command as u64, 2], 1)?[0] as u8)
    }
    fn write_byte_data(&mut self, addr: u8, command: u8, value: u8) -> Result<(), String> {
        self.0
            .call("ioctl_smbus_xfer", &[addr as u64, 0, command as u64, 2, value as u64], 0)
            .map(|_| ())
    }
    fn write_word_data(&mut self, addr: u8, command: u8, value: u16) -> Result<(), String> {
        self.0
            .call("ioctl_smbus_xfer", &[addr as u64, 0, command as u64, 3, value as u64], 0)
            .map(|_| ())
    }
}

/// Does something on a port of the controller, then gives back the port other programs expect.
fn on_port<T>(module: &Module, port: Option<u64>, f: impl FnOnce(&mut Chipset) -> Result<T, String>) -> Result<T, String> {
    let Some(port) = port else { return f(&mut Chipset(module)) };
    let old = module.call("ioctl_piix4_port_sel", &[port], 1)?[0];
    let result = f(&mut Chipset(module));
    let _ = module.call("ioctl_piix4_port_sel", &[old], 1);
    result
}

impl Dram {
    /// Looks for lit memory on the chipset's SMBus. `Ok(None)` when there is none.
    pub fn open() -> Result<Option<Dram>, String> {
        let dir = install_dir().ok_or("PawnIO is not installed")?;
        // a module refuses to load on the other maker's chipset
        let (module, ports) = match Module::open(&dir, SMBUS_PIIX4) {
            Ok(m) => (m, &[Some(0u64), Some(1)][..]),
            Err(amd) => (
                Module::open(&dir, SMBUS_I801).map_err(|intel| format!("{amd}; {intel}"))?,
                &[None][..],
            ),
        };
        // the lock that ASUS's own software takes too
        let bus = IsaBus::named("Global\\Access_SMBUS.HTP.Method");
        for &port in ports {
            let sticks = bus.with(|| on_port(&module, port, |bus| Ok(ene::discover(bus))))?;
            if !sticks.is_empty() {
                return Ok(Some(Dram { module, bus, port, sticks }));
            }
        }
        Ok(None)
    }

    fn run<T>(&self, f: impl FnOnce(&mut Chipset) -> Result<T, String>) -> Result<T, String> {
        self.bus.with(|| on_port(&self.module, self.port, f))
    }

    pub fn set(&self, index: usize, light: &super::Light) -> Result<(), String> {
        let stick = self.sticks.get(index).ok_or("No such stick.")?;
        self.run(|bus| stick.set(bus, light))
    }

    pub fn frame(&self, index: usize, light: &super::Light, seconds: f32) -> Result<(), String> {
        let stick = self.sticks.get(index).ok_or("No such stick.")?;
        self.run(|bus| stick.frame(bus, light, seconds))
    }
}

/// An AMD Ryzen processor, through the `AMDFamily17` module: its temperature and the energy it used.
pub struct Cpu {
    module: Module,
    pci: IsaBus,
    /// Joules in one step of the energy counter.
    joules: f64,
    last: Option<(std::time::Instant, u32)>,
    /// The first logical processor of each core: the core's registers are read from there.
    cores: Vec<usize>,
    /// The speed the cores' reference counter runs at (the processor's nominal speed).
    nominal_mhz: f64,
    /// The counters at the last reading, for each core.
    counters: Vec<Option<(u64, u64)>>,
}

/// The first logical processor of each physical core.
fn core_list() -> Vec<usize> {
    use windows_sys::Win32::System::SystemInformation::{GetLogicalProcessorInformation, SYSTEM_LOGICAL_PROCESSOR_INFORMATION};
    unsafe {
        let mut bytes = 0u32;
        GetLogicalProcessorInformation(std::ptr::null_mut(), &mut bytes);
        let n = bytes as usize / std::mem::size_of::<SYSTEM_LOGICAL_PROCESSOR_INFORMATION>();
        let mut info: Vec<SYSTEM_LOGICAL_PROCESSOR_INFORMATION> = vec![std::mem::zeroed(); n];
        if n == 0 || GetLogicalProcessorInformation(info.as_mut_ptr(), &mut bytes) == 0 {
            return Vec::new();
        }
        // RelationProcessorCore is 0
        info.iter()
            .filter(|i| i.Relationship == 0 && i.ProcessorMask != 0)
            .map(|i| i.ProcessorMask.trailing_zeros() as usize)
            .collect()
    }
}

/// The nominal speed of the processor in MHz, as Windows knows it (0 when it does not say).
fn nominal_mhz() -> f64 {
    use windows_sys::Win32::System::Power::{CallNtPowerInformation, ProcessorInformation, PROCESSOR_POWER_INFORMATION};
    unsafe {
        let mut info: [PROCESSOR_POWER_INFORMATION; 1] = std::mem::zeroed();
        // the answer is for every logical processor; the buffer is for one, so the call says it is too small but fills it
        let status = CallNtPowerInformation(
            ProcessorInformation,
            std::ptr::null(),
            0,
            info.as_mut_ptr() as *mut c_void,
            std::mem::size_of_val(&info) as u32,
        );
        if status == 0 {
            info[0].MaxMhz as f64
        } else {
            let mut all: Vec<PROCESSOR_POWER_INFORMATION> = vec![std::mem::zeroed(); 256];
            let status = CallNtPowerInformation(
                ProcessorInformation,
                std::ptr::null(),
                0,
                all.as_mut_ptr() as *mut c_void,
                (all.len() * std::mem::size_of::<PROCESSOR_POWER_INFORMATION>()) as u32,
            );
            if status == 0 {
                all[0].MaxMhz as f64
            } else {
                0.0
            }
        }
    }
}

unsafe impl Send for Cpu {}

impl Cpu {
    /// An error when the driver is not there or the processor is not an AMD Ryzen (the module refuses to load).
    pub fn open() -> Result<Cpu, String> {
        use super::amd;
        let dir = install_dir().ok_or("PawnIO is not installed")?;
        let module = Module::open(&dir, AMD_FAMILY_17)?;
        let unit = module.call("ioctl_read_msr", &[amd::MSR_POWER_UNIT as u64], 1)?[0];
        Ok(Cpu {
            module,
            pci: IsaBus::pci(),
            joules: amd::joules_per_step(unit),
            last: None,
            counters: vec![None; core_list().len()],
            cores: core_list(),
            nominal_mhz: nominal_mhz(),
        })
    }

    fn smn(&self, offset: u32) -> Result<u32, String> {
        self.pci
            .with(|| Ok(self.module.call("ioctl_read_smn", &[offset as u64], 1)?[0] as u32))
    }

    /// `(id, name, kind, value)` of everything the processor tells: its temperature, that of each core complex, the power of the package.
    pub fn readings(&mut self) -> Vec<(String, String, super::Kind, f32)> {
        use super::amd;
        let mut out = Vec::new();
        if let Ok(raw) = self.smn(amd::SMN_CURRENT_TEMPERATURE) {
            let t = amd::temperature(raw);
            // 0 and the top of the scale are what a register that is not answering reads as
            if t > 0.0 && t < 125.0 {
                out.push(("cpu-temp".to_string(), "Temperature".to_string(), super::Kind::Temp, t));
            }
        }
        for i in 0..amd::CCDS {
            if let Some(t) = self.smn(amd::SMN_CCD_TEMPERATURE + 4 * i).ok().and_then(amd::ccd_temperature) {
                if t > 0.0 && t < 125.0 {
                    out.push((format!("cpu-ccd{}-temp", i + 1), format!("CCD {}", i + 1), super::Kind::Temp, t));
                }
            }
        }
        if let Ok(v) = self.module.call("ioctl_read_msr", &[amd::MSR_PACKAGE_ENERGY as u64], 1) {
            let now = (std::time::Instant::now(), v[0] as u32);
            if let Some((then, before)) = self.last {
                if let Some(w) = amd::watts(before, now.1, now.0.duration_since(then).as_secs_f64(), self.joules) {
                    out.push(("cpu-power".to_string(), "Power".to_string(), super::Kind::Watts, w));
                }
            }
            self.last = Some(now);
        }
        self.clocks(&mut out);
        out
    }

    /// The speed each core really runs at, from its own counters: the thread is moved onto the core to read them.
    fn clocks(&mut self, out: &mut Vec<(String, String, super::Kind, f32)>) {
        use super::amd;
        use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadAffinityMask};
        if self.nominal_mhz <= 0.0 {
            return;
        }
        let mut fastest = 0.0f32;
        for (n, &lp) in self.cores.iter().enumerate() {
            if lp >= 64 {
                continue;
            }
            let (a, m) = unsafe {
                let old = SetThreadAffinityMask(GetCurrentThread(), 1usize << lp);
                if old == 0 {
                    continue;
                }
                let a = self.module.call("ioctl_read_msr", &[amd::MSR_APERF as u64], 1);
                let m = self.module.call("ioctl_read_msr", &[amd::MSR_MPERF as u64], 1);
                SetThreadAffinityMask(GetCurrentThread(), old);
                (a, m)
            };
            let (Ok(a), Ok(m)) = (a, m) else { continue };
            let now = (a[0], m[0]);
            if let Some(before) = self.counters[n].replace(now) {
                if let Some(mhz) = amd::effective_mhz(self.nominal_mhz, (before.0, now.0), (before.1, now.1)) {
                    fastest = fastest.max(mhz);
                    out.push((format!("cpu-core{n}-mhz"), format!("Core {n}"), super::Kind::Mhz, mhz));
                }
            }
        }
        if fastest > 0.0 {
            out.push(("cpu-clock-max".to_string(), "Cores (max)".to_string(), super::Kind::Mhz, fastest));
        }
    }
}
