// Copyright (C) 2026 the Nordath Control contributors (AUTHORS.md). SPDX-License-Identifier: GPL-3.0-only
//! AMD Ryzen processors: the temperature and the power, as numbers made out of what the processor's registers say. Pure, so it is tested everywhere;
//! `pawnio.rs` reads the registers themselves (through the `AMDFamily17` module of PawnIO, which refuses any register that is not on its list).

/// The register (on the processor's own bus, "SMN") with the current temperature: Tctl.
pub const SMN_CURRENT_TEMPERATURE: u32 = 0x0005_9800;
/// The first of the registers with the temperature of each core complex (CCD), four bytes apart.
pub const SMN_CCD_TEMPERATURE: u32 = 0x0005_9954;
/// How many core complexes are looked at (the biggest Ryzen has two).
pub const CCDS: u32 = 2;
/// The model-specific registers with the energy units, and the energy the whole package used.
pub const MSR_POWER_UNIT: u32 = 0xC001_0299;
pub const MSR_PACKAGE_ENERGY: u32 = 0xC001_029B;
/// The counters of what a core really did (APERF) against what it would have at its nominal speed (MPERF).
pub const MSR_MPERF: u32 = 0xC000_00E7;
pub const MSR_APERF: u32 = 0xC000_00E8;

/// The processor's temperature (Tctl, the one the fans of Ryzen follow) from `SMN_CURRENT_TEMPERATURE`.
pub fn temperature(raw: u32) -> f32 {
    let degrees = (raw >> 21) as f32 * 0.125;
    // bit 19: the range that starts at -49 °C
    if raw & (1 << 19) != 0 {
        degrees - 49.0
    } else {
        degrees
    }
}

/// The temperature of one core complex from its register; None when the complex is not there (its valid bit is clear).
pub fn ccd_temperature(raw: u32) -> Option<f32> {
    (raw & 0x800 != 0).then_some((raw & 0x7FF) as f32 * 0.125 - 49.0)
}

/// How many joules one step of the energy counter is: `1 / 2^n`, `n` being bits 12 to 8 of the power unit register.
pub fn joules_per_step(power_unit: u64) -> f64 {
    0.5f64.powi(((power_unit >> 8) & 0x1F) as i32)
}

/// The average power between two readings of the energy counter (32 bits, which wrap around), `seconds` apart.
pub fn watts(before: u32, after: u32, seconds: f64, joules_per_step: f64) -> Option<f32> {
    (seconds > 0.0).then(|| (after.wrapping_sub(before) as f64 * joules_per_step / seconds) as f32)
}

/// The speed a core really ran at between two readings of its counters, given its nominal speed.
pub fn effective_mhz(nominal_mhz: f64, aperf: (u64, u64), mperf: (u64, u64)) -> Option<f32> {
    let (da, dm) = (aperf.1.wrapping_sub(aperf.0), mperf.1.wrapping_sub(mperf.0));
    (dm > 0).then_some((nominal_mhz * da as f64 / dm as f64) as f32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_temperature_is_in_eighths_of_a_degree() {
        // 40.5 °C: 324 eighths in the top bits
        assert_eq!(temperature(324 << 21), 40.5);
        // the other range starts 49 degrees lower
        assert_eq!(temperature((324 << 21) | (1 << 19)), 40.5 - 49.0);
    }

    #[test]
    fn a_core_that_ran_faster_than_nominal_shows_it() {
        // it did 5000 steps of work while the nominal clock did 4000: a quarter faster than 4000 MHz
        assert_eq!(effective_mhz(4000.0, (100, 5100), (50, 4050)), Some(5000.0));
        assert_eq!(effective_mhz(4000.0, (0, 1), (7, 7)), None);
    }

    #[test]
    fn a_core_complex_that_is_not_there_has_no_temperature() {
        assert_eq!(ccd_temperature(0), None);
        assert_eq!(ccd_temperature(0x800 | 784), Some(98.0 - 49.0));
    }

    #[test]
    fn the_power_is_the_energy_over_the_time_and_survives_the_counter_wrapping() {
        // the usual unit register: 16 bits of fraction would be 0x1000; 0x0A0E03 gives 2^-14 J
        let unit = joules_per_step(0x000A_0E03);
        assert_eq!(unit, 0.5f64.powi(14));
        // 16384 steps are one joule: one joule in half a second is two watts
        assert_eq!(watts(1000, 1000 + 16384, 0.5, unit), Some(2.0));
        // 100 steps before the counter wraps, 100 after: 200 steps
        assert_eq!(watts(u32::MAX - 99, 100, 1.0, 1.0), Some(200.0));
        assert_eq!(watts(0, 1, 0.0, 1.0), None);
    }
}
