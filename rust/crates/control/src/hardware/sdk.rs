// Copyright (C) 2026 the Nordath Control contributors (AUTHORS.md). SPDX-License-Identifier: GPL-3.0-only
//! ASUS's own lighting SDK (`AuraSdk_x64.dll`, installed with Armoury Crate): it reaches the motherboard's LEDs, the addressable headers and the
//! memory sticks through ASUS's lighting service, which is the only thing that may talk to them without the two fighting. It is a COM object driven
//! by name (IDispatch). All of its calls are made on one thread of its own; the effects that move (breathing, rainbow) are drawn there, ten times
//! a second, because the SDK only knows plain colours.

use super::effects::{describe, frame};
use super::{Effect, Light, LightZone};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::core::{GUID, PCWSTR};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, IDispatch, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, DISPATCH_FLAGS, DISPATCH_METHOD,
    DISPATCH_PROPERTYGET, DISPATCH_PROPERTYPUT, DISPPARAMS, EXCEPINFO,
};
use windows::Win32::System::Ole::DISPID_PROPERTYPUT;
use windows::Win32::System::Variant::{VariantClear, VARIANT, VT_BSTR, VT_DISPATCH, VT_I2, VT_I4, VT_UI1, VT_UI4};

/// `aura sdk Class` (ProgID `aura.sdk.1`).
const CLSID_AURA_SDK: GUID = GUID::from_u128(0x05921124_5057_483E_A037_E9497B523590);
/// The pace of the moving effects.
const FRAME: Duration = Duration::from_millis(100);

type Result<T> = std::result::Result<T, String>;

fn err(e: windows::core::Error) -> String {
    e.message()
}

// ---- IDispatch, by name ---------------------------------------------------------------------------------------------------------------------

fn int(x: i32) -> VARIANT {
    let mut v = VARIANT::default();
    unsafe {
        let a = &mut *v.Anonymous.Anonymous;
        a.vt = VT_I4;
        a.Anonymous.lVal = x;
    }
    v
}

fn read_int(v: &VARIANT) -> Option<i32> {
    unsafe {
        let a = &*v.Anonymous.Anonymous;
        match a.vt {
            VT_I4 => Some(a.Anonymous.lVal),
            VT_UI4 => Some(a.Anonymous.ulVal as i32),
            VT_I2 => Some(a.Anonymous.iVal as i32),
            VT_UI1 => Some(a.Anonymous.bVal as i32),
            _ => None,
        }
    }
}

fn read_text(v: &VARIANT) -> Option<String> {
    unsafe {
        let a = &*v.Anonymous.Anonymous;
        (a.vt == VT_BSTR).then(|| a.Anonymous.bstrVal.to_string())
    }
}

fn read_object(v: &VARIANT) -> Option<IDispatch> {
    unsafe {
        let a = &*v.Anonymous.Anonymous;
        if a.vt == VT_DISPATCH {
            // cloned: the variant is cleared (and lets go of its own reference) by the caller
            (*a.Anonymous.pdispVal).clone()
        } else {
            None
        }
    }
}

/// Calls `name` on `object`: a method, a property read, or a property write (`flags`), with `args` in the order they are written.
fn invoke(object: &IDispatch, name: &str, flags: DISPATCH_FLAGS, mut args: Vec<VARIANT>) -> Result<VARIANT> {
    let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
    let mut id = 0i32;
    // LOCALE_USER_DEFAULT is 0x0400
    unsafe {
        object
            .GetIDsOfNames(&GUID::zeroed(), &PCWSTR(wide.as_ptr()), 1, 0x0400, &mut id)
            .map_err(|e| format!("{name}: {}", err(e)))?;
    }
    // Invoke wants the arguments last to first
    args.reverse();
    let put = flags == DISPATCH_PROPERTYPUT;
    let mut named = DISPID_PROPERTYPUT;
    let params = DISPPARAMS {
        rgvarg: args.as_mut_ptr(),
        rgdispidNamedArgs: if put { &mut named } else { std::ptr::null_mut() },
        cArgs: args.len() as u32,
        cNamedArgs: u32::from(put),
    };
    let mut result = VARIANT::default();
    let mut excep = EXCEPINFO::default();
    let outcome = unsafe {
        object.Invoke(
            id,
            &GUID::zeroed(),
            0x0400,
            flags,
            &params,
            Some(&mut result),
            Some(&mut excep),
            None,
        )
    };
    for a in args.iter_mut() {
        unsafe {
            let _ = VariantClear(a);
        }
    }
    outcome.map_err(|e| format!("{name}: {}", err(e)))?;
    Ok(result)
}

fn get(object: &IDispatch, name: &str) -> Result<VARIANT> {
    invoke(object, name, DISPATCH_METHOD | DISPATCH_PROPERTYGET, Vec::new())
}

fn get_object(object: &IDispatch, name: &str, args: Vec<VARIANT>) -> Result<IDispatch> {
    let mut v = invoke(object, name, DISPATCH_METHOD | DISPATCH_PROPERTYGET, args)?;
    let out = read_object(&v).ok_or_else(|| format!("{name} gave no object"));
    unsafe {
        let _ = VariantClear(&mut v);
    }
    out
}

fn get_int(object: &IDispatch, name: &str) -> Result<i32> {
    let mut v = get(object, name)?;
    let out = read_int(&v).ok_or_else(|| format!("{name} is not a number"));
    unsafe {
        let _ = VariantClear(&mut v);
    }
    out
}

fn get_text(object: &IDispatch, name: &str) -> Result<String> {
    let mut v = get(object, name)?;
    let out = read_text(&v).ok_or_else(|| format!("{name} is not text"));
    unsafe {
        let _ = VariantClear(&mut v);
    }
    out
}

fn call(object: &IDispatch, name: &str, args: Vec<VARIANT>) -> Result<()> {
    invoke(object, name, DISPATCH_METHOD, args).map(|_| ())
}

// ---- the devices ------------------------------------------------------------------------------------------------------------------------

/// A device of the SDK, with its lights fetched once.
struct Device {
    object: IDispatch,
    lights: Vec<IDispatch>,
    light: Light,
    /// True when what is on the device is not what `light` says.
    dirty: bool,
}

enum Command {
    Set(usize, Light),
    /// Gives the lights back to Armoury Crate and says so on the channel.
    Release(Sender<()>),
}

/// The SDK's devices as zones, and the thread that drives them.
pub struct AuraSdk {
    commands: Sender<Command>,
    zones: Arc<Mutex<Vec<LightZone>>>,
}

/// The wire colour of the SDK: blue, green, red, one byte each, from the top.
fn bgr(rgb: [u8; 3]) -> i32 {
    ((rgb[2] as i32) << 16) | ((rgb[1] as i32) << 8) | rgb[0] as i32
}

impl AuraSdk {
    /// Starts the thread, which looks for the devices as long as the SDK is not ready; `zones` fills when it has them.
    pub fn start() -> std::result::Result<AuraSdk, String> {
        let (commands, inbox) = channel::<Command>();
        let zones: Arc<Mutex<Vec<LightZone>>> = Arc::new(Mutex::new(Vec::new()));
        let shared = zones.clone();
        std::thread::spawn(move || {
            // Armoury Crate's service may not be up yet (right after a sign-in, or after it was restarted): try again, for as long as Nordath Control runs
            let mut tries = 0;
            let (sdk, mut devices, names) = loop {
                match open() {
                    Ok(found) => break found,
                    Err(e) => {
                        tries += 1;
                        if tries == 1 || tries % 18 == 0 {
                            crate::winapi::log(&format!("lighting: the SDK is not ready ({e}), try {tries}"));
                        }
                        std::thread::sleep(Duration::from_secs(if tries < 18 { 10 } else { 60 }));
                    }
                }
            };
            // the board first, then the memory, then the headers
            let mut order: Vec<usize> = (0..devices.len()).collect();
            order.sort_by_key(|&i| (describe(&names[i]).2, i));
            let mut slots: Vec<Option<Device>> = devices.into_iter().map(Some).collect();
            devices = order.iter().filter_map(|&i| slots[i].take()).collect();
            let names: Vec<String> = order.iter().map(|&i| names[i].clone()).collect();
            let zone_list: Vec<LightZone> = devices
                .iter()
                .zip(&names)
                .map(|(d, name)| {
                    let (label, group, _) = describe(name);
                    LightZone {
                        id: format!("sdk:{name}"),
                        name: label,
                        device: group.to_string(),
                        light: d.light,
                    }
                })
                .collect();
            for (d, n) in devices.iter().zip(&names) {
                crate::winapi::log(&format!("lighting: found {n} with {} lights", d.lights.len()));
            }
            *shared.lock().unwrap() = zone_list;
            let started = Instant::now();
            // the SDK is taken over (and Armoury Crate's own effects stop) only once the player has chosen something
            let mut taken = false;
            loop {
                match inbox.recv_timeout(FRAME) {
                    Ok(Command::Set(i, light)) => {
                        if !taken {
                            let r = call(&sdk, "SwitchMode", Vec::new());
                            crate::winapi::log(&format!("lighting: SwitchMode -> {r:?}"));
                            taken = true;
                        }
                        if let Some(d) = devices.get_mut(i) {
                            d.light = light;
                            d.dirty = true;
                            if let Some(z) = shared.lock().unwrap().get_mut(i) {
                                z.light = light;
                            }
                        }
                    }
                    Ok(Command::Release(done)) => {
                        if taken {
                            let _ = call(&sdk, "ReleaseControl", vec![int(0)]);
                            taken = false;
                        }
                        let _ = done.send(());
                    }
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => return,
                }
                if !taken {
                    continue;
                }
                let seconds = started.elapsed().as_secs_f32();
                for d in devices.iter_mut() {
                    let moving = !matches!(d.light.effect, Effect::Static | Effect::Off);
                    if d.dirty || moving {
                        let colors = frame(d.light, d.lights.len(), seconds);
                        let first = colors.first().copied();
                        let mut failed = 0;
                        for (light, c) in d.lights.iter().zip(colors) {
                            if invoke(light, "Color", DISPATCH_PROPERTYPUT, vec![int(bgr(c))]).is_err() {
                                failed += 1;
                            }
                        }
                        let applied = call(&d.object, "Apply", Vec::new());
                        if d.dirty {
                            // said once per change, not on every frame of an effect
                            crate::winapi::log(&format!(
                                "lighting: {} lights, first {first:?}, {failed} colours refused, Apply -> {applied:?}",
                                d.lights.len()
                            ));
                        }
                        d.dirty = false;
                    }
                }
            }
        });
        Ok(AuraSdk { commands, zones })
    }

    /// The list the thread fills in once it has found the devices.
    pub fn zones_handle(&self) -> Arc<Mutex<Vec<LightZone>>> {
        self.zones.clone()
    }

    pub fn zones(&self) -> Vec<LightZone> {
        self.zones.lock().unwrap().clone()
    }

    pub fn set(&self, id: &str, light: Light) -> std::result::Result<(), String> {
        let index = self
            .zones
            .lock()
            .unwrap()
            .iter()
            .position(|z| z.id == id)
            .ok_or_else(|| format!("No light called {id}."))?;
        self.commands
            .send(Command::Set(index, light))
            .map_err(|_| "The lighting thread has ended.".to_string())
    }

    /// Gives the lights back to Armoury Crate; waits a moment for it to be done.
    pub fn release(&self) {
        let (tx, rx) = channel();
        if self.commands.send(Command::Release(tx)).is_ok() {
            let _ = rx.recv_timeout(Duration::from_secs(2));
        }
    }
}

/// Opens the SDK and lists its devices, with the light each one is on now.
fn open() -> Result<(IDispatch, Vec<Device>, Vec<String>)> {
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok().map_err(err)?;
        let sdk: IDispatch = CoCreateInstance(&CLSID_AURA_SDK, None, CLSCTX_INPROC_SERVER)
            .map_err(|e| format!("The ASUS Aura SDK is not there ({})", err(e)))?;
        let collection = get_object(&sdk, "Enumerate", vec![int(0)])?;
        let count = get_int(&collection, "Count")?;
        let (mut devices, mut names) = (Vec::new(), Vec::new());
        for i in 0..count {
            let object = get_object(&collection, "Item", vec![int(i)])?;
            let name = get_text(&object, "Name").unwrap_or_else(|_| format!("Device {i}"));
            let lights = get_object(&object, "Lights", Vec::new())?;
            let n = get_int(&lights, "Count")?;
            let list: Vec<IDispatch> = (0..n).filter_map(|j| get_object(&lights, "Item", vec![int(j)]).ok()).collect();
            let first = |channel: &str| list.first().and_then(|l| get_int(l, channel).ok()).unwrap_or(0).clamp(0, 255) as u8;
            let color = [first("Red"), first("Green"), first("Blue")];
            devices.push(Device {
                object,
                lights: list,
                light: Light {
                    effect: Effect::Static,
                    color,
                    color2: [0; 3],
                    brightness: 100,
                },
                dirty: false,
            });
            names.push(name);
        }
        if devices.is_empty() {
            return Err("The ASUS Aura SDK sees no device.".into());
        }
        Ok((sdk, devices, names))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sdk_reads_blue_green_red_from_the_top() {
        assert_eq!(bgr([0xFF, 0x00, 0x00]), 0x0000FF);
        assert_eq!(bgr([0x00, 0x00, 0xFF]), 0xFF0000);
    }
}
