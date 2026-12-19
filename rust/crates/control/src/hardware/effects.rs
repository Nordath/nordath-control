// Copyright (C) 2026 the Nordath Control contributors (AUTHORS.md). SPDX-License-Identifier: GPL-3.0-only
//! The drawing of the lighting effects that move, and the names of lighting devices: plain functions, so that they are tested everywhere.

use super::{Effect, Light};

fn scale(c: [u8; 3], f: f32) -> [u8; 3] {
    c.map(|x| (x as f32 * f.clamp(0.0, 1.0)).round() as u8)
}

fn hue(h: f32) -> [u8; 3] {
    let h = h.rem_euclid(1.0) * 6.0;
    let x = 1.0 - (h % 2.0 - 1.0).abs();
    let (r, g, b) = match h as u32 {
        0 => (1.0, x, 0.0),
        1 => (x, 1.0, 0.0),
        2 => (0.0, 1.0, x),
        3 => (0.0, x, 1.0),
        4 => (x, 0.0, 1.0),
        _ => (1.0, 0.0, x),
    };
    [(r * 255.0) as u8, (g * 255.0) as u8, (b * 255.0) as u8]
}

/// The colours of `light` at `seconds`, one for each of the `n` LEDs of the device.
pub fn frame(light: Light, n: usize, seconds: f32) -> Vec<[u8; 3]> {
    let level = light.brightness.min(100) as f32 / 100.0;
    match light.effect {
        Effect::Off => vec![[0; 3]; n],
        Effect::Static => vec![scale(light.color, level); n],
        Effect::Breathing => {
            // a slow swell, never quite out
            let swell = 0.5 - 0.5 * (seconds * std::f32::consts::TAU / 4.0).cos();
            vec![scale(light.color, level * (0.06 + 0.94 * swell)); n]
        }
        Effect::Strobe => {
            // twice a second, on for half of it
            let on = (seconds * 2.0).fract() < 0.5;
            vec![if on { scale(light.color, level) } else { [0; 3] }; n]
        }
        Effect::ColorCycle => vec![scale(hue(seconds / 8.0), level); n],
        Effect::Starry => (0..n)
            .map(|i| {
                // each LED has its own slow twinkle, out of step with the others, mostly dark
                let phase = (i as f32 * 0.618_034 + (i * i) as f32 * 0.137).fract();
                let t = (seconds / 3.0 + phase).fract();
                let spark = (1.0 - (t * 2.0 - 1.0).abs()).powi(6);
                // the sky is the second colour, the star the first
                let mix = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * spark).round() as u8;
                scale(
                    [
                        mix(light.color2[0], light.color[0]),
                        mix(light.color2[1], light.color[1]),
                        mix(light.color2[2], light.color[2]),
                    ],
                    level,
                )
            })
            .collect(),
        Effect::Rainbow => (0..n)
            .map(|i| scale(hue(seconds / 8.0 + i as f32 / n.max(1) as f32), level))
            .collect(),
    }
}

/// How the SDK names a device, as the player should read it: `(name, group, position)`; the page shows the groups by position.
pub fn describe(sdk_name: &str) -> (String, &'static str, u8) {
    if sdk_name.starts_with("Mainboard") {
        ("Motherboard".into(), "Motherboard", 1)
    } else if let Some(n) = sdk_name.strip_prefix("ENE_RGB_For_ASUS").and_then(|n| n.parse::<u32>().ok()) {
        (format!("Memory stick {}", n + 1), "Memory", 2)
    } else if let Some(n) = sdk_name.strip_prefix("AddressableStrip ") {
        (format!("ARGB header {n}"), "ARGB headers", 3)
    } else {
        (sdk_name.to_string(), "Other lights", 4)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn effects_are_drawn_per_led() {
        let l = Light {
            effect: Effect::Static,
            color: [200, 100, 50],
            color2: [0; 3],
            brightness: 50,
        };
        assert_eq!(frame(l, 3, 0.0), vec![[100, 50, 25]; 3]);
        assert_eq!(frame(Light { effect: Effect::Off, ..l }, 2, 1.0), vec![[0; 3]; 2]);
        // a strobe is on for the first half of each half second... and dark for the second
        let strobe = Light {
            effect: Effect::Strobe,
            ..l
        };
        assert_eq!(frame(strobe, 1, 0.1), vec![[100, 50, 25]]);
        assert_eq!(frame(strobe, 1, 0.3), vec![[0; 3]]);
        // the whole device cycles together
        let cycle = frame(
            Light {
                effect: Effect::ColorCycle,
                ..l
            },
            4,
            2.0,
        );
        assert!(cycle.iter().all(|c| *c == cycle[0]));
        // the stars are not all lit at once
        let stars = frame(
            Light {
                effect: Effect::Starry,
                ..l
            },
            16,
            1.0,
        );
        assert!(stars.iter().any(|c| c != &stars[0]));
        let rainbow = frame(
            Light {
                effect: Effect::Rainbow,
                brightness: 100,
                ..l
            },
            6,
            0.0,
        );
        assert_eq!(rainbow[0], [255, 0, 0]);
        assert_ne!(rainbow[0], rainbow[3]);
        // breathing is dim at the start of its swell and bright half way through
        let b = |t| {
            frame(
                Light {
                    effect: Effect::Breathing,
                    brightness: 100,
                    ..l
                },
                1,
                t,
            )[0][0]
        };
        assert!(b(0.0) < 30 && b(2.0) > 190);
    }

    #[test]
    fn devices_are_named_for_the_player() {
        assert_eq!(describe("ENE_RGB_For_ASUS1").0, "Memory stick 2");
        assert_eq!(describe("AddressableStrip 3").0, "ARGB header 3");
        assert_eq!(describe("Mainboard_Master").0, "Motherboard");
    }
}
