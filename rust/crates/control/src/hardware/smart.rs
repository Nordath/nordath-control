// Copyright (C) 2026 the Nordath Control contributors (AUTHORS.md). SPDX-License-Identifier: GPL-3.0-only
//! The "Smart" fan profile: as quiet as the PC allows, never warmer than it should be.
//!
//! Two parts, both pure (tested with a made-up PC):
//!
//! * the **calibration** (a benchmark that Nordath Control runs once): it loads the processor and steps the cooling fans through a few speeds, and learns how
//!   many degrees each watt costs at each speed (`R`, in °C per watt), where the PC sits when idle (`t0`), and what each fan reads at each speed.
//!   The temperature is then `t0 + watts * R(fan speed)`.
//! * the **controller**: every second it asks the model for the *lowest* speed that keeps the processor at its target for the power it is using
//!   (smoothed over half a minute, so that a five-second burst of work does not make the fans howl), and moves the fans there gently: up after
//!   a dwell, down slowly, in steps. The model's mistakes (a hotter room, dust) are learned and corrected while it runs. Near the limit the
//!   controller stops being patient: it reacts to the fast power reading, and above 80 °C it goes to full speed.

use std::collections::BTreeMap;

/// The temperature the controller aims to stay under.
pub const TARGET: f32 = 75.0;
/// Above this, whatever the model says, the fans are at full speed.
pub const PANIC: f32 = 85.0;
/// When the target cannot be reached at any speed, the fans stop at the speed past which more air buys less than this many degrees.
pub const WORTH: f32 = 3.0;
/// Within this many degrees of the panic temperature the fans stop being thrifty and go for the lowest temperature they can.
pub const FULL_EFFORT_BELOW_PANIC: f32 = 2.0;
/// The speeds the fans are read at.
pub const MAP_STEPS: [u8; 6] = [25, 40, 55, 70, 85, 100];
/// The pump never goes under this while the profile is on, unless the benchmark showed that a slower pump costs next to nothing (see [`PUMP_LOW`]).
pub const PUMP_MIN: u8 = 65;
/// The slow speed the benchmark tries the pump at. When it costs under [`WORTH`] degrees at [`PUMP_REF_WATTS`], this becomes the pump's floor.
pub const PUMP_LOW: u8 = 50;
pub const PUMP_REF_WATTS: f32 = 100.0;
/// While one fan header is tested on its own, the others are held here.
pub const OTHERS_LOW: u8 = 30;
/// A header is never run under this share of the speed the cooling asks for: the case's air matters to what the processor's cooler cannot see
/// (the graphics card, the memory, the drives).
pub const SHARE_MIN: f32 = 0.5;
/// Shares of the cooling that differ by less than this (of their sum) are taken as the benchmark not having told the headers apart.
pub const APART: f32 = 0.1;

#[derive(Clone, Debug, PartialEq)]
pub struct Calibration {
    /// The temperature the processor would sit at with no power at all (the room, in effect).
    pub t0: f32,
    /// `(fan percent, °C per watt)`, from slow to fast, each no better than the one before.
    pub resistance: Vec<(u8, f32)>,
    /// What each fan read at each speed of [`MAP_STEPS`]: `(fan id, [(percent, rpm)])`.
    pub fans: BTreeMap<String, Vec<(u8, u32)>>,
    /// When it was made (a date as text, for the page).
    pub made: String,
    /// How much of the cooling each fan header does, from the benchmark's test of each on its own: `(fan id, share)`, the shares adding up to 1.
    /// Empty when the PC has fewer than two headers with a fan.
    pub weights: BTreeMap<String, f32>,
    /// The lowest speed Smart asks of the pump.
    pub pump_floor: u8,
    /// The headers the player said blow through the AIO's radiator when it was made: they were tested together.
    pub radiator: Vec<String>,
}

impl Calibration {
    /// °C per watt at a fan speed, by straight lines between the measured speeds.
    pub fn r_at(&self, percent: f32) -> f32 {
        let pts = &self.resistance;
        let (first, last) = (pts[0], pts[pts.len() - 1]);
        if percent <= first.0 as f32 {
            return first.1;
        }
        if percent >= last.0 as f32 {
            return last.1;
        }
        for w in pts.windows(2) {
            let ((p0, r0), (p1, r1)) = (w[0], w[1]);
            if percent <= p1 as f32 {
                let f = (percent - p0 as f32) / (p1 - p0).max(1) as f32;
                return r0 + (r1 - r0) * f;
            }
        }
        last.1
    }

    /// The lowest speed (in percent, 100 at most) at which `watts` keep the processor at `target`, `trim` degrees allowed for what the model got wrong.
    pub fn needed_percent(&self, watts: f32, target: f32, trim: f32) -> f32 {
        let budget = target - self.t0 - trim;
        if watts <= 1.0 {
            return self.resistance[0].0 as f32;
        }
        let r_needed = budget / watts;
        let pts = &self.resistance;
        if r_needed >= pts[0].1 {
            return pts[0].0 as f32;
        }
        if r_needed <= pts[pts.len() - 1].1 {
            return 100.0;
        }
        for w in pts.windows(2) {
            let ((p0, r0), (p1, r1)) = (w[0], w[1]);
            if r_needed <= r0 && r_needed >= r1 {
                let f = if r0 > r1 { (r0 - r_needed) / (r0 - r1) } else { 1.0 };
                return p0 as f32 + (p1 - p0) as f32 * f;
            }
        }
        100.0
    }

    /// [`Calibration::needed_percent`], except that a target nobody can reach does not mean full speed: past a point more air buys a degree or two for a lot
    /// of noise, so it stops at the lowest speed that is within [`WORTH`] degrees of what full speed gives.
    pub fn worthwhile_percent(&self, watts: f32, target: f32, trim: f32) -> f32 {
        let wanted = self.needed_percent(watts, target, trim);
        if wanted < 100.0 {
            return wanted;
        }
        let full = self.r_at(100.0);
        let first = self.resistance[0].0;
        (first..100)
            .find(|p| watts * (self.r_at(*p as f32) - full) <= WORTH)
            .map_or(100.0, f32::from)
    }

    /// What the graphics card's cooling is believed to be before anything was measured: a card of this class at idle sits a few degrees over the room, and a
    /// degree costs about 0.14 °C per watt at a slow fan and 0.08 at full speed. [`Calibration::learn`] corrects it from what the card really does.
    pub fn gpu_prior() -> Calibration {
        Calibration {
            t0: 28.0,
            resistance: vec![(30, 0.14), (60, 0.10), (100, 0.08)],
            fans: BTreeMap::new(),
            made: String::new(),
            weights: BTreeMap::new(),
            pump_floor: PUMP_MIN,
            radiator: Vec::new(),
        }
    }

    /// Takes one steady reading into account: the processor or card sat at `temp` with `watts` and the fans at `percent`. The two measured speeds nearest to it
    /// move a fifth of the way toward what was seen, and the line stays falling.
    pub fn learn(&mut self, percent: f32, watts: f32, temp: f32) {
        if watts < 30.0 || !temp.is_finite() {
            return;
        }
        let seen = ((temp - self.t0) / watts).clamp(0.02, 2.0);
        let predicted = self.r_at(percent);
        let error = seen - predicted;
        let n = self.resistance.len();
        // the weight of each point: how close it is to the speed seen
        for p in &mut self.resistance {
            let gap = (p.0 as f32 - percent).abs();
            p.1 += error * 0.2 * (1.0 - gap / 50.0).max(0.0);
        }
        for i in 1..n {
            let (above, below) = (self.resistance[i - 1].1, self.resistance[i].1);
            if below >= above {
                self.resistance[i].1 = above - 0.0005;
            }
        }
        for p in &mut self.resistance {
            p.1 = p.1.max(0.005);
        }
        for i in (0..n - 1).rev() {
            if self.resistance[i].1 <= self.resistance[i + 1].1 {
                self.resistance[i].1 = self.resistance[i + 1].1 + 0.0005;
            }
        }
    }

    /// What a fan should read at `percent`, by straight lines between the measured speeds (None for a fan the benchmark did not see).
    pub fn expected_rpm(&self, fan: &str, percent: u8) -> Option<f32> {
        let pts = self.fans.get(fan).filter(|p| p.len() >= 2)?;
        let p = percent as f32;
        let (first, last) = (pts[0], pts[pts.len() - 1]);
        if p <= first.0 as f32 {
            return Some(first.1 as f32 * p / first.0.max(1) as f32);
        }
        if p >= last.0 as f32 {
            return Some(last.1 as f32);
        }
        for w in pts.windows(2) {
            let ((p0, r0), (p1, r1)) = (w[0], w[1]);
            if p <= p1 as f32 {
                let f = (p - p0 as f32) / (p1 - p0).max(1) as f32;
                return Some(r0 as f32 + (r1 as f32 - r0 as f32) * f);
            }
        }
        Some(last.1 as f32)
    }

    /// What a fan reads at a speed, from the calibration (None for a fan it did not see).
    pub fn rpm_at(&self, fan: &str, percent: u8) -> Option<u32> {
        let pts = self.fans.get(fan)?;
        let (mut best, mut gap) = (None, u8::MAX);
        for (p, rpm) in pts {
            if p.abs_diff(percent) < gap {
                gap = p.abs_diff(percent);
                best = Some(*rpm);
            }
        }
        best
    }

    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "t0": self.t0,
            "resistance": self.resistance.iter().map(|(p, r)| serde_json::json!([p, r])).collect::<Vec<_>>(),
            "fans": self.fans.iter().map(|(id, pts)| (id.clone(), serde_json::json!(pts.iter().map(|(p, r)| serde_json::json!([p, r])).collect::<Vec<_>>()))).collect::<serde_json::Map<_, _>>(),
            "made": self.made,
            "weights": self.weights,
            "pumpFloor": self.pump_floor,
            "radiator": self.radiator,
        })
    }

    /// What `to_json` wrote, or None when it does not make sense (a damaged file must not make a bad model).
    pub fn from_json(v: &serde_json::Value) -> Option<Calibration> {
        let t0 = v.get("t0")?.as_f64()? as f32;
        let resistance: Vec<(u8, f32)> = v
            .get("resistance")?
            .as_array()?
            .iter()
            .filter_map(|p| Some((p.get(0)?.as_u64()?.min(100) as u8, p.get(1)?.as_f64()? as f32)))
            .collect();
        if resistance.len() < 2
            || resistance.windows(2).any(|w| w[0].0 >= w[1].0 || w[0].1 < w[1].1)
            || resistance.iter().any(|(_, r)| !(r.is_finite() && *r > 0.0))
        {
            return None;
        }
        let mut fans = BTreeMap::new();
        if let Some(map) = v.get("fans").and_then(serde_json::Value::as_object) {
            for (id, pts) in map {
                let pts: Vec<(u8, u32)> = pts
                    .as_array()?
                    .iter()
                    .filter_map(|p| Some((p.get(0)?.as_u64()?.min(100) as u8, p.get(1)?.as_u64()? as u32)))
                    .collect();
                fans.insert(id.clone(), pts);
            }
        }
        Some(Calibration {
            t0,
            resistance,
            fans,
            made: v.get("made").and_then(serde_json::Value::as_str).unwrap_or_default().to_string(),
            weights: v
                .get("weights")
                .and_then(serde_json::Value::as_object)
                .map(|m| {
                    m.iter()
                        .filter_map(|(id, w)| Some((id.clone(), w.as_f64()? as f32)))
                        .filter(|(_, w)| w.is_finite() && (0.0..=1.0).contains(w))
                        .collect()
                })
                .unwrap_or_default(),
            pump_floor: v
                .get("pumpFloor")
                .and_then(serde_json::Value::as_u64)
                .map_or(PUMP_MIN, |p| p.clamp(PUMP_LOW as u64, 100) as u8),
            radiator: v
                .get("radiator")
                .and_then(serde_json::Value::as_array)
                .map(|l| l.iter().filter_map(|id| Some(id.as_str()?.to_string())).collect())
                .unwrap_or_default(),
        })
    }
}

/// What the benchmark measured besides the speed levels.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Extra {
    /// Each fan header run alone at 100% (the others slow): `(fan id, °C, watts)`.
    pub headers: Vec<(String, f32, f32)>,
    /// The pump at [`PUMP_LOW`], the fans at the middle level: `(°C, watts, whether the pump read a speed)`.
    pub pump: Option<(f32, f32, bool)>,
}

/// Makes the model from what the benchmark measured. `idle` and `loaded` are `(°C, watts)` taken at the same middle fan speed (the second pair of
/// `levels`' middle entry), which is what separates the room's temperature from the cooler's resistance; `levels` are `(percent, °C, watts)` under load.
pub fn fit(
    idle: (f32, f32),
    loaded: (f32, f32),
    levels: &[(u8, f32, f32)],
    fans: BTreeMap<String, Vec<(u8, u32)>>,
    made: String,
    extra: &Extra,
) -> Result<Calibration, String> {
    let (dt, dp) = (loaded.0 - idle.0, loaded.1 - idle.1);
    if dp < 20.0 {
        return Err(format!(
            "The load only raised the power by {dp:.0} W, too little to measure anything."
        ));
    }
    if dt <= 0.5 {
        return Err("The processor did not get warmer under load, so nothing could be measured.".into());
    }
    let r_mid = dt / dp;
    let t0 = idle.0 - r_mid * idle.1;
    let mut resistance: Vec<(u8, f32)> = Vec::new();
    for (percent, t, p) in levels {
        if *p < 20.0 {
            return Err(format!("The power at {percent}% was only {p:.0} W."));
        }
        let r = (t - t0) / p;
        if !(r.is_finite() && r > 0.0) {
            return Err(format!("The reading at {percent}% makes no sense ({t:.0} °C at {p:.0} W)."));
        }
        resistance.push((*percent, r));
    }
    resistance.sort_by_key(|(p, _)| *p);
    // more air never makes it worse: a reading that says so was noise
    for i in 1..resistance.len() {
        if resistance[i].1 > resistance[i - 1].1 {
            resistance[i].1 = resistance[i - 1].1;
        }
    }
    // and it must still mean something: strictly falling lines are needed to look a speed up
    for i in 1..resistance.len() {
        if resistance[i].1 >= resistance[i - 1].1 {
            resistance[i].1 = resistance[i - 1].1 - 0.0005;
        }
    }
    if resistance.iter().any(|(_, r)| *r <= 0.0) {
        return Err("The measurements did not make a usable model.".into());
    }
    let raw = |percent: u8| levels.iter().find(|l| l.0 == percent).map(|(_, t, p)| (t - t0) / p);
    // what each header does on its own, against all of them slow: the share of the gain from slow to fast that it brings
    let mut weights = BTreeMap::new();
    if let (Some(slow), true) = (raw(OTHERS_LOW), extra.headers.len() >= 2) {
        let gains: Vec<(&String, f32)> = extra
            .headers
            .iter()
            .filter(|(_, _, p)| *p >= 20.0)
            .map(|(id, t, p)| (id, (slow - (t - t0) / p).max(0.0)))
            .collect();
        let total: f32 = gains.iter().map(|(_, g)| g).sum();
        for (id, g) in &gains {
            // readings too close to tell apart share the cooling equally
            weights.insert((*id).clone(), if total < 0.004 { 1.0 / gains.len() as f32 } else { g / total });
        }
    }
    // a slower pump that costs next to nothing (and still turned) may be run slower
    let pump_floor = match (extra.pump, raw(55)) {
        (Some((t, p, true)), Some(reference)) if p >= 20.0 && PUMP_REF_WATTS * ((t - t0) / p - reference) <= WORTH => PUMP_LOW,
        _ => PUMP_MIN,
    };
    Ok(Calibration {
        t0,
        resistance,
        fans,
        made,
        weights,
        pump_floor,
        radiator: Vec::new(),
    })
}

/// A fan header that Smart drives.
#[derive(Clone, Debug, PartialEq)]
pub struct Header {
    pub id: String,
    pub floor: u8,
    /// How many fans are on it (the player says: nothing can read it).
    pub count: u8,
}

impl Calibration {
    /// What one fan on `fan` costs in noise at `percent`, in arbitrary units: the sound power of a fan rises with the fifth power of its speed.
    fn noise(&self, fan: &str, percent: f32) -> f32 {
        let rpm = self.expected_rpm(fan, percent.round() as u8).unwrap_or(percent * 20.0).max(100.0);
        (rpm / 1000.0).powi(5)
    }

    /// The speed of each header (in the order given) that gives the cooling `effective` asks for with the least noise. A header's speed counts in the cooling
    /// by its share of it, and in the noise by the number of fans on it, so a header with many fans that does little stays slow and one that does the work
    /// is raised first. A header the benchmark did not test is run at `effective`.
    pub fn allocate(&self, headers: &[Header], effective: f32) -> Vec<f32> {
        let effective = effective.clamp(0.0, 100.0);
        let tested: Vec<usize> = (0..headers.len()).filter(|i| self.weights.contains_key(&headers[*i].id)).collect();
        let mut out: Vec<f32> = headers.iter().map(|h| effective.max(h.floor as f32)).collect();
        if tested.len() < 2 {
            return out;
        }
        let sum: f32 = tested.iter().map(|i| self.weights[&headers[*i].id]).sum();
        let share: Vec<f32> = tested
            .iter()
            .map(|i| {
                if sum > 0.0 {
                    self.weights[&headers[*i].id] / sum
                } else {
                    1.0 / tested.len() as f32
                }
            })
            .collect();
        let mut at: Vec<f32> = tested
            .iter()
            .map(|i| (effective * SHARE_MIN).max(headers[*i].floor as f32).min(100.0))
            .collect();
        let mut got: f32 = share.iter().zip(&at).map(|(w, f)| w * f).sum();
        while got < effective - 0.01 {
            let mut best: Option<(usize, f32, f32)> = None;
            for (k, i) in tested.iter().enumerate() {
                if at[k] >= 100.0 || share[k] < 0.02 {
                    continue;
                }
                let next = (at[k] + 2.0).min(100.0);
                let h = &headers[*i];
                let cost = (self.noise(&h.id, next) - self.noise(&h.id, at[k])) * h.count.max(1) as f32;
                let ratio = cost / (share[k] * (next - at[k]));
                if best.is_none_or(|(_, r, _)| ratio < r) {
                    best = Some((k, ratio, next));
                }
            }
            let Some((k, _, next)) = best else { break };
            got += share[k] * (next - at[k]);
            at[k] = next;
        }
        for (k, i) in tested.iter().enumerate() {
            out[*i] = at[k];
        }
        out
    }
}

/// What a controller keeps the part under.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Limits {
    /// The temperature it aims to stay under.
    pub target: f32,
    /// Above this it is at full speed at once.
    pub panic: f32,
    /// How far (degrees) the model may be off by, at most.
    pub trim_max: f32,
}

/// The processor's.
pub const CPU: Limits = Limits {
    target: TARGET,
    panic: PANIC,
    trim_max: 10.0,
};
/// The graphics card's: it is built to run warmer.
pub const GPU: Limits = Limits {
    target: 75.0,
    panic: 88.0,
    trim_max: 15.0,
};

/// Moves the fans, one decision a second.
#[derive(Clone, Debug)]
pub struct Controller {
    limits: Limits,
    t_ema: Option<f32>,
    p_slow: f32,
    p_fast: f32,
    /// The speed asked now.
    pub percent: f32,
    /// Degrees the model is off by, learned while it runs.
    pub trim: f32,
    up_for: f32,
    down_for: f32,
}

impl Controller {
    /// Starts at a speed that is safe whatever the load: the speed the model would choose for the power now, at least `start`.
    pub fn new(start: f32) -> Controller {
        Controller::with(start, CPU)
    }

    pub fn with(start: f32, limits: Limits) -> Controller {
        Controller {
            limits,
            t_ema: None,
            p_slow: 0.0,
            p_fast: 0.0,
            percent: start,
            trim: 0.0,
            up_for: 0.0,
            down_for: 0.0,
        }
    }

    pub fn smoothed_temp(&self) -> Option<f32> {
        self.t_ema
    }

    /// One decision after `dt` seconds. `temp` is the processor's temperature, `watts` its power. The result is a percent for the cooling fans.
    pub fn step(&mut self, cal: &Calibration, temp: f32, watts: f32, dt: f32) -> f32 {
        let dt = dt.clamp(0.05, 10.0);
        let ema = |old: f32, new: f32, tau: f32| old + (new - old) * (1.0 - (-dt / tau).exp());
        let first = self.t_ema.is_none();
        let t = ema(self.t_ema.unwrap_or(temp), temp, 2.0);
        self.t_ema = Some(t);
        if first {
            self.p_slow = watts;
            self.p_fast = watts;
        } else {
            self.p_slow = ema(self.p_slow, watts, 30.0);
            self.p_fast = ema(self.p_fast, watts, 5.0);
        }
        // far from the limit a burst is ignored; close to it the fast reading counts
        let near = t >= self.limits.target - 8.0;
        let p_eff = if near { self.p_slow.max(self.p_fast) } else { self.p_slow };
        // what the model got wrong, learned slowly, from the speed that was really applied
        let predicted = cal.t0 + self.p_slow * cal.r_at(self.percent);
        self.trim = (self.trim + (t - predicted - self.trim) * (dt / 300.0)).clamp(-self.limits.trim_max, self.limits.trim_max);

        // close to the panic temperature every degree counts; further from it, a speed that buys almost nothing is not asked
        let want = if t >= self.limits.panic - FULL_EFFORT_BELOW_PANIC {
            cal.needed_percent(p_eff, self.limits.target, self.trim)
        } else {
            cal.worthwhile_percent(p_eff, self.limits.target, self.trim)
        };
        // a reading above the limit is not smoothed: it goes to full speed at once
        if temp >= self.limits.panic {
            self.percent = 100.0;
            self.up_for = 0.0;
            self.down_for = 0.0;
            return self.percent;
        }
        if want > self.percent + 3.0 {
            self.down_for = 0.0;
            self.up_for += dt;
            // patient for ten seconds (a burst is over by then), unless it is already warm
            if self.up_for >= 10.0 || near {
                // gently when there is time, fast when the processor is already near its limit, at once above the target
                let rate = if t >= self.limits.target {
                    40.0
                } else if near {
                    12.0
                } else {
                    6.0
                };
                self.percent = (self.percent + rate * dt).min(want);
            }
        } else if want < self.percent - 3.0 {
            self.up_for = 0.0;
            self.down_for += dt;
            // slow to give speed back: forty seconds of calm, then half a percent a second
            if self.down_for >= 40.0 {
                self.percent = (self.percent - 0.5 * dt).max(want);
            }
        } else {
            self.up_for = 0.0;
            self.down_for = 0.0;
        }
        self.percent = self.percent.clamp(0.0, 100.0);
        self.percent
    }
}

/// A speed as the fans are asked: whole steps of two percent (a smaller change is not worth the noise of a fan changing its note).
pub fn quantize(percent: f32, floor: u8) -> u8 {
    ((percent / 2.0).round() * 2.0).clamp(floor as f32, 100.0) as u8
}

// ---------------------------------------------------------------- the graphics card

/// The card's fans on Smart: left to the card (which stops them when it is cool) until it warms up or works, then driven like the processor's,
/// with a model that starts from a guess and is corrected by what the card really does.
#[derive(Clone, Debug, Default)]
pub struct GpuCooling {
    controller: Option<Controller>,
    calm_for: f32,
    steady_for: f32,
    t_slow: Option<f32>,
    last_percent: f32,
}

impl GpuCooling {
    /// One decision. `None` hands the fans to the card; `Some(percent)` drives them. Returns whether the model learned something too.
    pub fn step(&mut self, model: &mut Calibration, temp: f32, watts: f32, dt: f32) -> (Option<f32>, bool) {
        let dt = dt.clamp(0.05, 10.0);
        let working = temp >= 58.0 || watts >= 100.0;
        let idle = temp <= 50.0 && watts <= 60.0;
        if self.controller.is_none() {
            if !working {
                return (None, false);
            }
            self.controller = Some(Controller::with(model.needed_percent(watts, GPU.target, 0.0).max(35.0), GPU));
            self.calm_for = 0.0;
            self.steady_for = 0.0;
            self.t_slow = Some(temp);
        }
        if idle {
            self.calm_for += dt;
        } else {
            self.calm_for = 0.0;
        }
        if self.calm_for >= 60.0 {
            self.controller = None;
            return (None, false);
        }
        let Some(c) = self.controller.as_mut() else { return (None, false) };
        let percent = c.step(model, temp, watts, dt);
        // a steady reading (the temperature has stopped moving, under load, at a steady speed) teaches the model
        let slow = self.t_slow.map_or(temp, |t| t + (temp - t) * (1.0 - (-dt / 60.0).exp()));
        self.t_slow = Some(slow);
        if (temp - slow).abs() < 1.0 && watts >= 80.0 && (percent - self.last_percent).abs() < 2.0 {
            self.steady_for += dt;
        } else {
            self.steady_for = 0.0;
        }
        self.last_percent = percent;
        let mut learned = false;
        if self.steady_for >= 90.0 {
            model.learn(percent, watts, slow);
            self.steady_for = 0.0;
            learned = true;
        }
        (Some(percent), learned)
    }
}

// ---------------------------------------------------------------- the benchmark

/// What the benchmark wants of the hub right now.
#[derive(Clone, Debug, PartialEq)]
pub struct Order {
    /// The speed of the cooling fans: all of them, or the one in `only`.
    pub fans: u8,
    /// The speed of the pump.
    pub pump: u8,
    /// When set, only these fan headers run at `fans` and the others at [`OTHERS_LOW`]: one, or all those of the AIO's radiator.
    pub only: Option<Vec<String>>,
    /// Whether the processor is loaded.
    pub load: bool,
}

/// One reading of a fan, for the benchmark.
#[derive(Clone, Debug, PartialEq)]
pub struct FanRead {
    pub id: String,
    pub rpm: Option<u32>,
    pub pump: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    IdleMid,
    Map(usize),
    LoadLevel(usize),
    /// A fan header on its own, or the radiator's together (an index into the groups found by the map).
    Header(usize),
    Pump,
    Cooldown,
}

/// The order of the thermal levels: the middle one first, because the idle reading is taken at it. The quietest comes last: it is the one that gets hot.
const LEVEL_ORDER: [u8; 4] = [55, 100, 75, 30];
const IDLE_FOR: f32 = 30.0;
const MAP_FOR: f32 = 8.0;
/// A loaded level lasts until the temperature has settled, at least [`LEVEL_MIN`] and at most this long. A liquid cooler's water takes minutes to warm,
/// so a short level only sees the processor's own fast response and makes the fans look useless.
const LEVEL_MAX: f32 = 150.0;
/// How long a level usually takes, for the progress bar.
const LEVEL_TYPICAL: f32 = 100.0;
const COOLDOWN: f32 = 20.0;
/// Seconds at the end of an idle or map stage that are averaged.
const AVERAGE_LAST: f32 = 15.0;
/// A loaded level is read through three windows of this many seconds, the last ones before it ends.
const WINDOW: f32 = 15.0;
const LEVEL_MIN: f32 = 3.0 * WINDOW;
/// A level has settled when its last two windows differ by less than this many degrees.
const SETTLED: f32 = 0.4;
/// A loaded level that gets this warm (after [`LEVEL_MIN`] seconds) is ended early and read for where it was heading, so the processor is not cooked
/// to get the reading.
const LEVEL_LIMIT: f32 = 80.0;
/// The most a reading is raised for what it was still heading for.
const EXTRA_MAX: f32 = 12.0;
/// A level that gets hot this early (seconds) is read as it is: there is no time for three windows.
const HOT_MIN: f32 = 8.0;
/// The temperature the test load is held at: the processor is loaded as hard as the cooling allows, and no harder. Past it the load is cut, so that the
/// hardest load (which a good chip turns into 90 °C and more in seconds) never reaches [`ABORT_AT`].
pub const LOAD_TARGET: f32 = 76.0;
/// The share of full load the test starts at, when it begins to load the processor.
pub const LOAD_START: f32 = 0.4;

/// The next load level, 0.1 to 1.0 of the hardest the test can make: up gently while the processor is under [`LOAD_TARGET`], down fast above it.
pub fn next_duty(duty: f32, temp: f32) -> f32 {
    (duty + ((LOAD_TARGET - temp) * 0.04).clamp(-0.5, 0.1)).clamp(0.1, 1.0)
}
/// A reading this hot ends the benchmark.
pub const ABORT_AT: f32 = 88.0;

/// How long the benchmark takes, for the page: the levels, a test for each of two fan headers and one for the pump.
pub fn total_seconds() -> f32 {
    IDLE_FOR + MAP_FOR * MAP_STEPS.len() as f32 + LEVEL_TYPICAL * (LEVEL_ORDER.len() + 3) as f32 + COOLDOWN
}

/// Where a temperature that is settling is heading, from three averages taken at equal intervals (each step a fixed fraction of the one before, which is
/// how a cooler soaks up heat): the last one plus what is left. A reading that is not slowing down is taken as it is.
pub fn settled(a: f32, b: f32, c: f32) -> f32 {
    let (d1, d2) = (b - a, c - b);
    if d1 * d2 <= 0.0 || d2.abs() >= d1.abs() {
        return c;
    }
    c + (d2 * d2 / (d1 - d2)).clamp(-EXTRA_MAX, EXTRA_MAX)
}

/// The pump's speed in every stage but its own.
pub fn pump_speed() -> u8 {
    80
}

#[derive(Clone, Debug)]
pub struct Run {
    phase: Phase,
    at: f32,
    elapsed: f32,
    temps: Vec<(f32, f32)>,
    watts: Vec<(f32, f32)>,
    rpm: BTreeMap<String, Vec<(f32, u32)>>,
    idle: Option<(f32, f32)>,
    mid_loaded: Option<(f32, f32)>,
    levels: Vec<(u8, f32, f32)>,
    map: BTreeMap<String, Vec<(u8, u32)>>,
    pumps: Vec<String>,
    /// The fan headers that turn and are not the pump, once the map is known and when there are two or more: each on its own, except that those of the
    /// AIO's radiator, which push the same air through it, are one group, tested first.
    headers: Vec<Vec<String>>,
    /// The headers with fans on the AIO's radiator, and how many each has there (the player says).
    radiator: BTreeMap<String, usize>,
    has_pump: bool,
    extra: Extra,
    made: String,
}

/// The state of a benchmark for the page.
#[derive(Clone, Debug, PartialEq)]
pub struct Progress {
    pub percent: u8,
    pub text: String,
    /// Seconds since the start.
    pub elapsed: f32,
    /// Which of [`STEPS`] it is on.
    pub step: u8,
    /// How far through that step, in percent.
    pub step_percent: u8,
}

/// The steps of the benchmark, as the page lists them.
pub const STEPS: [&str; 9] = [
    "The PC at rest",
    "The fans' speeds",
    "Load, fans at 55%",
    "Load, fans at 100%",
    "Load, fans at 75%",
    "Load, fans at 30%",
    "Each fan header on its own",
    "The pump on its own",
    "Cooling down",
];

pub enum Outcome {
    Running(Order),
    Done(Result<Calibration, String>),
}

impl Run {
    /// A benchmark for a PC whose `radiator` headers (and how many fans of each) blow through its AIO's radiator.
    pub fn with_radiator(made: String, radiator: BTreeMap<String, usize>) -> Run {
        Run {
            radiator,
            ..Run::new(made)
        }
    }

    pub fn new(made: String) -> Run {
        Run {
            radiator: BTreeMap::new(),
            phase: Phase::IdleMid,
            at: 0.0,
            elapsed: 0.0,
            temps: Vec::new(),
            watts: Vec::new(),
            rpm: BTreeMap::new(),
            idle: None,
            mid_loaded: None,
            levels: Vec::new(),
            map: BTreeMap::new(),
            pumps: Vec::new(),
            headers: Vec::new(),
            has_pump: false,
            extra: Extra::default(),
            made,
        }
    }

    /// How long the stages still to come usually take, for the bar: what is known by now replaces what was assumed (two headers and a pump).
    fn expected_total(&self) -> f32 {
        let known = !self.map.is_empty();
        let extra_stages = if known { self.headers.len() + self.has_pump as usize } else { 3 };
        IDLE_FOR + MAP_FOR * MAP_STEPS.len() as f32 + LEVEL_TYPICAL * (LEVEL_ORDER.len() + extra_stages) as f32 + COOLDOWN
    }

    pub fn progress(&self) -> Progress {
        let text = match self.phase {
            Phase::IdleMid => "Measuring the PC at rest".to_string(),
            Phase::Map(i) => format!("Reading the fans at {}%", MAP_STEPS[i]),
            Phase::LoadLevel(i) => format!("Loading the processor, fans at {}%", LEVEL_ORDER[i]),
            Phase::Header(i) if self.is_radiator(i) => "Loading the processor, the AIO's fans on their own".to_string(),
            Phase::Header(i) => {
                // the AIO's fans, when there are, come first and are not counted
                let before = self.is_radiator(0) as usize;
                format!(
                    "Loading the processor, fan header {} of {} on its own",
                    i + 1 - before,
                    self.headers.len() - before
                )
            }
            Phase::Pump => format!("Loading the processor, pump at {PUMP_LOW}%"),
            Phase::Cooldown => "Cooling down".to_string(),
        };
        let step = match self.phase {
            Phase::IdleMid => 0,
            Phase::Map(_) => 1,
            Phase::LoadLevel(i) => 2 + i as u8,
            Phase::Header(_) => 2 + LEVEL_ORDER.len() as u8,
            Phase::Pump => 3 + LEVEL_ORDER.len() as u8,
            Phase::Cooldown => 4 + LEVEL_ORDER.len() as u8,
        };
        Progress {
            percent: ((self.elapsed / self.expected_total().max(self.elapsed + 1.0)) * 100.0).min(99.0) as u8,
            text,
            elapsed: self.elapsed,
            step,
            step_percent: ((self.at / self.duration()) * 100.0).clamp(0.0, 100.0) as u8,
        }
    }

    fn is_radiator(&self, group: usize) -> bool {
        self.headers
            .get(group)
            .and_then(|g| g.first())
            .is_some_and(|id| self.radiator.contains_key(id))
    }

    /// Gives each header of the radiator its part of what they did together, by the number of its fans there. When nothing told the groups apart the shares
    /// are left out: where the fans are says more (`layout::Layout::weights_for`).
    fn share_radiator(&self, cal: &mut Calibration) {
        cal.radiator = self.radiator.keys().cloned().collect();
        if !self.is_radiator(0) || cal.weights.is_empty() {
            return;
        }
        let (lo, hi) = cal
            .weights
            .values()
            .fold((f32::MAX, f32::MIN), |(lo, hi), w| (lo.min(*w), hi.max(*w)));
        if hi - lo < APART {
            cal.weights.clear();
            return;
        }
        let group = &self.headers[0];
        let Some(together) = cal.weights.remove(&group[0]) else { return };
        let fans = |id: &String| self.radiator[id].max(1) as f32;
        let all: f32 = group.iter().map(fans).sum();
        for id in group {
            cal.weights.insert(id.clone(), together * fans(id) / all);
        }
    }

    fn average(readings: &[(f32, f32)], from: f32) -> Option<f32> {
        let used: Vec<f32> = readings.iter().filter(|(t, _)| *t >= from).map(|(_, v)| *v).collect();
        (!used.is_empty()).then(|| used.iter().sum::<f32>() / used.len() as f32)
    }

    fn loaded(&self) -> bool {
        matches!(self.phase, Phase::LoadLevel(_) | Phase::Header(_) | Phase::Pump)
    }

    /// The averages of the last three windows of a loaded level (temperature, then power), once there are that many readings.
    fn windows(&self) -> Option<([f32; 3], [f32; 3])> {
        if self.at < LEVEL_MIN {
            return None;
        }
        let avg = |readings: &[(f32, f32)], from: f32, to: f32| {
            let used: Vec<f32> = readings.iter().filter(|(t, _)| *t > from && *t <= to).map(|(_, v)| *v).collect();
            (!used.is_empty()).then(|| used.iter().sum::<f32>() / used.len() as f32)
        };
        let end = self.at;
        let three = |readings: &[(f32, f32)]| {
            Some([
                avg(readings, end - 3.0 * WINDOW, end - 2.0 * WINDOW)?,
                avg(readings, end - 2.0 * WINDOW, end - WINDOW)?,
                avg(readings, end - WINDOW, end)?,
            ])
        };
        Some((three(&self.temps)?, three(&self.watts)?))
    }

    fn order(&self) -> Order {
        let (fans, only) = match self.phase {
            Phase::IdleMid => (55, None),
            Phase::Map(i) => (MAP_STEPS[i], None),
            Phase::LoadLevel(i) => (LEVEL_ORDER[i], None),
            Phase::Header(i) => (100, self.headers.get(i).cloned()),
            Phase::Pump => (55, None),
            Phase::Cooldown => (100, None),
        };
        Order {
            fans,
            pump: if self.phase == Phase::Pump { PUMP_LOW } else { pump_speed() },
            only,
            load: self.loaded(),
        }
    }

    fn duration(&self) -> f32 {
        match self.phase {
            Phase::IdleMid => IDLE_FOR,
            Phase::Map(_) => MAP_FOR,
            Phase::LoadLevel(_) | Phase::Header(_) | Phase::Pump => LEVEL_MAX,
            Phase::Cooldown => COOLDOWN,
        }
    }

    /// What comes after the loaded levels, or after a header: the next header, the pump if there is one, or the cooldown.
    fn after_headers(&self, next_header: usize) -> Phase {
        if next_header < self.headers.len() {
            Phase::Header(next_header)
        } else if self.has_pump {
            Phase::Pump
        } else {
            Phase::Cooldown
        }
    }

    /// One reading, `dt` seconds after the last: the processor's temperature and power, and the fans' speeds.
    pub fn tick(&mut self, dt: f32, temp: f32, watts: f32, fans: &[FanRead]) -> Outcome {
        if temp >= ABORT_AT {
            return Outcome::Done(Err(format!("The processor reached {temp:.0} °C, so the benchmark was stopped.")));
        }
        self.elapsed += dt;
        self.at += dt;
        self.temps.push((self.at, temp));
        self.watts.push((self.at, watts));
        for f in fans {
            if f.pump && !self.pumps.contains(&f.id) {
                self.pumps.push(f.id.clone());
            }
            if let Some(rpm) = f.rpm {
                self.rpm.entry(f.id.clone()).or_default().push((self.at, rpm));
            }
        }
        let windows = if self.loaded() { self.windows() } else { None };
        let hot = self.loaded() && temp >= LEVEL_LIMIT && self.at >= HOT_MIN;
        // settled when neither the temperature nor the power still moves (the test load is cut to hold the temperature, so the power moves instead)
        let calm = windows.is_some_and(|(t, p)| (t[2] - t[1]).abs() < SETTLED && (p[2] - p[1]).abs() < 0.03 * p[2].max(1.0));
        if self.at >= self.duration() || hot || calm {
            let from = self.at - AVERAGE_LAST;
            let (t, p) = match windows {
                Some((t, p)) => (Some(settled(t[0], t[1], t[2])), Some(settled(p[0], p[1], p[2]).max(0.0))),
                None => (Run::average(&self.temps, from), Run::average(&self.watts, from)),
            };
            match self.phase {
                Phase::IdleMid => {
                    if let (Some(t), Some(p)) = (t, p) {
                        self.idle = Some((t, p));
                    }
                    self.phase = Phase::Map(0);
                }
                Phase::Map(i) => {
                    for (id, readings) in &self.rpm {
                        // the last readings of the step: the fan has settled
                        if let Some(rpm) = Run::average(&readings.iter().map(|(t, r)| (*t, *r as f32)).collect::<Vec<_>>(), self.at - 3.0) {
                            self.map.entry(id.clone()).or_default().push((MAP_STEPS[i], rpm as u32));
                        }
                    }
                    self.phase = if i + 1 < MAP_STEPS.len() {
                        Phase::Map(i + 1)
                    } else {
                        // the headers that turn: a header with no fan on it reads nothing at any speed
                        let turns = |id: &String| self.map.get(id).is_some_and(|pts| pts.iter().any(|(_, r)| *r > 0));
                        self.has_pump = self.pumps.iter().any(turns);
                        let found: Vec<String> = self
                            .map
                            .keys()
                            .filter(|id| !self.pumps.contains(id) && turns(id))
                            .cloned()
                            .collect();
                        let (on, off): (Vec<String>, Vec<String>) = found.into_iter().partition(|id| self.radiator.contains_key(id));
                        let groups: Vec<Vec<String>> = Some(on)
                            .filter(|on| !on.is_empty())
                            .into_iter()
                            .chain(off.into_iter().map(|id| vec![id]))
                            .collect();
                        self.headers = if groups.len() >= 2 { groups } else { Vec::new() };
                        Phase::LoadLevel(0)
                    };
                }
                Phase::LoadLevel(i) => {
                    if let (Some(t), Some(p)) = (t, p) {
                        if LEVEL_ORDER[i] == 55 {
                            self.mid_loaded = Some((t, p));
                        }
                        self.levels.push((LEVEL_ORDER[i], t, p));
                    }
                    self.phase = if i + 1 < LEVEL_ORDER.len() {
                        Phase::LoadLevel(i + 1)
                    } else {
                        self.after_headers(0)
                    };
                }
                Phase::Header(i) => {
                    if let (Some(t), Some(p)) = (t, p) {
                        self.extra.headers.push((self.headers[i][0].clone(), t, p));
                    }
                    self.phase = self.after_headers(i + 1);
                }
                Phase::Pump => {
                    let turned = self.pumps.iter().any(|id| {
                        self.rpm.get(id).is_some_and(|r| {
                            let last: Vec<f32> = r.iter().filter(|(t, _)| *t >= from).map(|(_, v)| *v as f32).collect();
                            !last.is_empty() && last.iter().sum::<f32>() / last.len() as f32 > 300.0
                        })
                    });
                    if let (Some(t), Some(p)) = (t, p) {
                        self.extra.pump = Some((t, p, turned));
                    }
                    self.phase = Phase::Cooldown;
                }
                Phase::Cooldown => {
                    let result = match (self.idle, self.mid_loaded) {
                        (Some(idle), Some(loaded)) => fit(
                            idle,
                            loaded,
                            &self.levels,
                            std::mem::take(&mut self.map),
                            std::mem::take(&mut self.made),
                            &self.extra,
                        ),
                        _ => Err("Not enough readings were taken.".into()),
                    };
                    return Outcome::Done(result.map(|mut cal| {
                        self.share_radiator(&mut cal);
                        cal
                    }));
                }
            }
            self.at = 0.0;
            self.temps.clear();
            self.watts.clear();
            self.rpm.clear();
        }
        Outcome::Running(self.order())
    }

    /// The order for the first moment, before any reading.
    pub fn first_order(&self) -> Order {
        Order {
            load: false,
            ..self.order()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A made-up cooler: the room is 25 °C and a degree costs `r(p)` per watt, with the heat soaking in over a few seconds.
    struct Plant {
        t: f32,
    }

    impl Plant {
        fn r(p: f32) -> f32 {
            // 0.45 °C/W at 30%, 0.33 at 55%, 0.24 at 100%
            if p <= 55.0 {
                0.45 - (p - 30.0) * (0.12 / 25.0)
            } else {
                0.33 - (p - 55.0) * (0.09 / 45.0)
            }
        }

        fn step(&mut self, dt: f32, watts: f32, fan: f32) -> f32 {
            let steady = 25.0 + watts * Plant::r(fan);
            self.t += (steady - self.t) * (1.0 - (-dt / 8.0).exp());
            self.t
        }
    }

    fn model() -> Calibration {
        Calibration {
            t0: 25.0,
            resistance: vec![(30, 0.45), (55, 0.33), (100, 0.24)],
            fans: BTreeMap::new(),
            made: String::new(),
            weights: Default::default(),
            pump_floor: PUMP_MIN,
            radiator: Vec::new(),
        }
    }

    #[test]
    fn the_model_looks_a_speed_up_for_a_power() {
        let m = model();
        // 150 W at 72 °C: 0.31 °C/W is enough, between the 55% and 100% measurements
        let p = m.needed_percent(150.0, 72.0, 0.0);
        assert!((55.0..75.0).contains(&p), "{p}");
        // at rest the quietest speed will do, and 300 W cannot be cooled at all
        assert_eq!(m.needed_percent(5.0, 72.0, 0.0), 30.0);
        assert_eq!(m.needed_percent(300.0, 72.0, 0.0), 100.0);
        // a model that was too hopeful (trim: it runs hotter) asks for more
        assert!(m.needed_percent(150.0, 72.0, 5.0) > p);
    }

    #[test]
    fn a_short_burst_does_not_raise_the_fans_but_a_long_load_does() {
        let m = model();
        let mut plant = Plant { t: 30.0 };
        let mut c = Controller::new(30.0);
        // a minute of rest
        for _ in 0..60 {
            let t = plant.step(1.0, 15.0, c.percent);
            c.step(&m, t, 15.0, 1.0);
        }
        let rest = c.percent;
        assert!(rest <= 32.0, "{rest}");
        // five seconds of 140 W
        let mut peak: f32 = 0.0;
        for _ in 0..5 {
            let t = plant.step(1.0, 140.0, c.percent);
            c.step(&m, t, 140.0, 1.0);
            peak = peak.max(c.percent);
        }
        assert!(peak <= rest + 3.0, "the fans jumped to {peak} for a five-second burst");
        // the burst is over: no echo
        for _ in 0..30 {
            let t = plant.step(1.0, 15.0, c.percent);
            c.step(&m, t, 15.0, 1.0);
        }
        assert!(c.percent <= rest + 3.0);
        // a long load: the fans rise to what the model says, and the processor stays under the target
        let mut hottest: f32 = 0.0;
        for _ in 0..240 {
            let t = plant.step(1.0, 150.0, c.percent);
            hottest = hottest.max(t);
            c.step(&m, t, 150.0, 1.0);
        }
        assert!(c.percent > 40.0, "{}", c.percent);
        assert!(hottest < TARGET + 6.0, "{hottest}");
    }

    #[test]
    fn it_goes_to_full_speed_when_it_is_too_hot_and_gives_speed_back_slowly() {
        let m = model();
        let mut c = Controller::new(40.0);
        c.step(&m, 60.0, 80.0, 1.0);
        c.step(&m, PANIC + 1.0, 80.0, 1.0);
        assert_eq!(c.percent, 100.0);
        // cool again at a light load: it does not drop at once
        for _ in 0..30 {
            c.step(&m, 45.0, 10.0, 1.0);
        }
        assert!(c.percent > 90.0, "{}", c.percent);
        for _ in 0..400 {
            c.step(&m, 45.0, 10.0, 1.0);
        }
        assert!(c.percent < 40.0, "{}", c.percent);
    }

    #[test]
    fn a_model_that_is_too_optimistic_is_corrected_while_it_runs() {
        // the real PC is 6 °C warmer than the model believes
        let m = model();
        let mut plant = Plant { t: 40.0 };
        let mut c = Controller::new(45.0);
        let mut last = 0.0;
        for _ in 0..1500 {
            let t = plant.step(1.0, 100.0, c.percent) + 6.0;
            last = t;
            c.step(&m, t, 100.0, 1.0);
        }
        assert!(c.trim > 3.0, "{}", c.trim);
        assert!(last < TARGET + 3.0, "{last}");
    }

    #[test]
    fn the_graphics_card_is_left_to_itself_while_it_is_cool_and_driven_when_it_works() {
        let mut model = Calibration::gpu_prior();
        let mut g = GpuCooling::default();
        // idle: the card's own zero-rpm mode is not disturbed
        for _ in 0..120 {
            assert_eq!(g.step(&mut model, 38.0, 25.0, 1.0).0, None);
        }
        // a game: 450 W
        let mut asked = None;
        for _ in 0..30 {
            asked = g.step(&mut model, 66.0, 450.0, 1.0).0;
        }
        assert!(asked.is_some_and(|p| p >= 35.0));
        // the game ends: after a minute of calm it is handed back
        let mut last = Some(0.0);
        for _ in 0..200 {
            last = g.step(&mut model, 42.0, 30.0, 1.0).0;
        }
        assert_eq!(last, None);
    }

    #[test]
    fn what_the_card_really_does_corrects_the_model_and_keeps_it_falling() {
        let mut m = Calibration::gpu_prior();
        // the card runs 10 °C warmer than guessed at 60%
        for _ in 0..40 {
            m.learn(60.0, 400.0, 28.0 + 400.0 * 0.10 + 10.0);
        }
        assert!(m.r_at(60.0) > 0.12, "{}", m.r_at(60.0));
        assert!(m.resistance.windows(2).all(|w| w[0].1 > w[1].1), "{:?}", m.resistance);
        // light loads are not taken for measurements
        let before = m.clone();
        m.learn(60.0, 10.0, 90.0);
        assert_eq!(m, before);
    }

    #[test]
    fn a_fans_expected_speed_is_read_from_the_benchmark() {
        let mut m = model();
        m.fans.insert("f".into(), vec![(25, 400), (55, 1000), (100, 1900)]);
        assert_eq!(m.expected_rpm("f", 55), Some(1000.0));
        let mid = m.expected_rpm("f", 40).unwrap();
        assert!((650.0..750.0).contains(&mid), "{mid}");
        assert_eq!(m.expected_rpm("f", 100), Some(1900.0));
        assert_eq!(m.expected_rpm("other", 50), None);
    }

    #[test]
    fn speeds_are_asked_in_steps_and_never_under_the_floor() {
        assert_eq!(quantize(41.3, 20), 42);
        assert_eq!(quantize(10.0, 30), 30);
        assert_eq!(quantize(99.9, 20), 100);
    }

    #[test]
    fn the_fit_recovers_the_cooler_and_the_room() {
        let idle = (25.0 + 15.0 * Plant::r(55.0), 15.0);
        let loaded = (25.0 + 110.0 * Plant::r(55.0), 110.0);
        let levels = [
            (55u8, loaded.0, 110.0),
            (100, 25.0 + 110.0 * Plant::r(100.0), 110.0),
            (75, 25.0 + 110.0 * Plant::r(75.0), 110.0),
            (30, 25.0 + 110.0 * Plant::r(30.0), 110.0),
        ];
        let c = fit(idle, loaded, &levels, BTreeMap::new(), "today".into(), &Extra::default()).unwrap();
        assert!((c.t0 - 25.0).abs() < 0.1, "{}", c.t0);
        assert_eq!(c.resistance.iter().map(|(p, _)| *p).collect::<Vec<_>>(), vec![30, 55, 75, 100]);
        for (p, r) in &c.resistance {
            assert!((r - Plant::r(*p as f32)).abs() < 0.01, "{p}: {r}");
        }
    }

    #[test]
    fn a_benchmark_that_measured_nothing_is_refused() {
        // the load did not raise the power
        assert!(fit(
            (40.0, 15.0),
            (44.0, 20.0),
            &[(55, 44.0, 20.0)],
            BTreeMap::new(),
            String::new(),
            &Extra::default()
        )
        .is_err());
        // it did not get warmer
        assert!(fit(
            (40.0, 15.0),
            (39.0, 100.0),
            &[(55, 39.0, 100.0)],
            BTreeMap::new(),
            String::new(),
            &Extra::default()
        )
        .is_err());
    }

    #[test]
    fn a_noisy_reading_cannot_make_more_air_worse() {
        let idle = (25.0 + 15.0 * 0.42, 15.0);
        let loaded = (25.0 + 110.0 * 0.42, 110.0);
        // 100% read warmer than 55%: noise
        let levels = [
            (55u8, loaded.0, 110.0),
            (30, 25.0 + 110.0 * 0.6, 110.0),
            (100, 25.0 + 110.0 * 0.5, 110.0),
        ];
        let c = fit(idle, loaded, &levels, BTreeMap::new(), String::new(), &Extra::default()).unwrap();
        assert!(c.resistance.windows(2).all(|w| w[0].1 > w[1].1));
    }

    #[test]
    fn the_calibration_survives_the_file_and_a_damaged_one_is_refused() {
        let mut c = model();
        c.fans.insert("board-fan2".into(), vec![(25, 400), (100, 1500)]);
        c.made = "2026-12-19".into();
        assert_eq!(Calibration::from_json(&c.to_json()), Some(c.clone()));
        assert_eq!(c.rpm_at("board-fan2", 90), Some(1500));
        assert!(
            Calibration::from_json(&serde_json::json!({"t0": 25, "resistance": [[30, 0.2], [55, 0.4]]})).is_none(),
            "rising resistance"
        );
        assert!(Calibration::from_json(&serde_json::json!({"t0": 25, "resistance": []})).is_none());
        assert!(Calibration::from_json(&serde_json::json!("x")).is_none());
    }

    #[test]
    fn the_benchmark_runs_through_its_stages_and_makes_the_model() {
        let mut plant = Plant { t: 30.0 };
        let mut run = Run::new("today".into());
        let mut order = run.first_order();
        let fans = vec![FanRead {
            id: "board-fan2".to_string(),
            rpm: Some(900),
            pump: false,
        }];
        let mut seen_load = false;
        let mut result = None;
        for _ in 0..2000 {
            let watts = if order.load { 110.0 } else { 15.0 };
            let t = plant.step(1.0, watts, order.fans as f32);
            match run.tick(1.0, t, watts, &fans) {
                Outcome::Running(o) => {
                    seen_load |= o.load;
                    order = o;
                }
                Outcome::Done(r) => {
                    result = Some(r);
                    break;
                }
            }
        }
        assert!(seen_load);
        let c = result.expect("the benchmark ends").expect("and makes a model");
        // the cooler's heat soaks in over 8 s and each level lasts 75 s, so the readings are close to steady
        assert!((c.t0 - 25.0).abs() < 3.0, "{}", c.t0);
        assert!(c.resistance.windows(2).all(|w| w[0].1 > w[1].1));
        assert_eq!(c.fans["board-fan2"].len(), MAP_STEPS.len());
    }

    #[test]
    fn the_benchmark_stops_when_it_gets_too_hot() {
        let mut run = Run::new(String::new());
        assert!(matches!(run.tick(1.0, 89.0, 100.0, &[]), Outcome::Done(Err(_))));
    }

    #[test]
    fn the_page_is_told_how_far_it_is() {
        let mut run = Run::new(String::new());
        assert_eq!(run.progress().percent, 0);
        for _ in 0..100 {
            let _ = run.tick(1.0, 40.0, 15.0, &[]);
        }
        assert!(run.progress().percent > 10);
        assert!(total_seconds() > 600.0 && total_seconds() < 1000.0);
        assert_eq!(STEPS.len(), 5 + LEVEL_ORDER.len());
    }

    /// A liquid-cooled processor: it answers at once, but the loop's water soaks heat for minutes, and a faster fan only helps once the water is warm.
    struct Loop {
        die: f32,
        water: f32,
    }

    impl Loop {
        fn r_die() -> f32 {
            0.20
        }

        fn r_rad(fan: f32) -> f32 {
            // 0.16 °C/W at 30%, 0.06 at 100%
            0.16 - (fan - 30.0) * (0.10 / 70.0)
        }

        fn step(&mut self, dt: f32, watts: f32, fan: f32) -> f32 {
            let water_steady = 25.0 + watts * Loop::r_rad(fan);
            self.water += (water_steady - self.water) * (1.0 - (-dt / 120.0).exp());
            self.die = self.water + watts * Loop::r_die();
            self.die
        }
    }

    #[test]
    fn the_benchmark_waits_for_the_water_and_finds_what_the_fans_really_do() {
        let mut plant = Loop { die: 30.0, water: 28.0 };
        let mut run = Run::new("today".into());
        let mut order = run.first_order();
        let mut result = None;
        for _ in 0..2000 {
            let watts = if order.load { 120.0 } else { 15.0 };
            let t = plant.step(1.0, watts, order.fans as f32);
            match run.tick(1.0, t, watts, &[]) {
                Outcome::Running(o) => order = o,
                Outcome::Done(r) => {
                    result = Some(r);
                    break;
                }
            }
        }
        let c = result.expect("it ends").expect("and makes a model");
        // 100% against 30% is worth about 0.10 °C per watt in steady state: the old 75 s levels saw a third of that
        let gain = c.r_at(30.0) - c.r_at(100.0);
        assert!((0.07..0.13).contains(&gain), "{gain}");
        let steady = |p: f32| (25.0 + Loop::r_die() * 120.0 + Loop::r_rad(p) * 120.0 - c.t0) / 120.0;
        assert!(
            (c.r_at(55.0) - steady(55.0)).abs() < 0.03,
            "{} against {}",
            c.r_at(55.0),
            steady(55.0)
        );
    }

    #[test]
    fn a_temperature_that_is_settling_is_read_for_where_it_is_heading() {
        // 60, then 8 °C more, then 4 more: another 4 to come in all
        assert!((settled(60.0, 68.0, 72.0) - 76.0).abs() < 0.01);
        // falling works the same way
        assert!((settled(80.0, 72.0, 68.0) - 64.0).abs() < 0.01);
        // flat, noisy or still speeding up: taken as read
        assert_eq!(settled(70.0, 70.1, 70.1), 70.1);
        assert_eq!(settled(60.0, 62.0, 66.0), 66.0);
        assert_eq!(settled(60.0, 64.0, 63.0), 63.0);
        // and never trusted for more than a few degrees
        assert!(settled(60.0, 70.0, 79.9) <= 79.9 + EXTRA_MAX);
    }

    #[test]
    fn a_target_nobody_can_reach_does_not_mean_full_speed() {
        // this cooler: air hardly matters (0.34 °C/W at 40%, 0.32 at 100%), as on a processor limited by its own die
        let m = Calibration {
            t0: 33.0,
            resistance: vec![(30, 0.345), (55, 0.335), (100, 0.32)],
            fans: BTreeMap::new(),
            made: String::new(),
            weights: Default::default(),
            pump_floor: PUMP_MIN,
            radiator: Vec::new(),
        };
        // 140 W cannot be held at 75 °C at any speed, and full speed gains under 3.5 degrees over a slow fan
        assert_eq!(m.needed_percent(140.0, TARGET, 0.0), 100.0);
        let p = m.worthwhile_percent(140.0, TARGET, 0.0);
        assert!(p < 60.0, "{p}");
        assert!(140.0 * (m.r_at(p) - m.r_at(100.0)) <= WORTH + 0.5);
        // where the speed does matter it is still asked for: 0.45 at 30%, 0.24 at 100%
        let loud = model();
        assert!(loud.worthwhile_percent(300.0, TARGET, 0.0) >= 95.0);
        assert_eq!(loud.worthwhile_percent(150.0, TARGET, 0.0), loud.needed_percent(150.0, TARGET, 0.0));
    }

    #[test]
    fn a_long_hot_load_that_fans_cannot_cool_stays_quiet_until_it_is_near_the_limit() {
        let m = Calibration {
            t0: 33.0,
            resistance: vec![(30, 0.345), (55, 0.335), (100, 0.32)],
            fans: BTreeMap::new(),
            made: String::new(),
            weights: Default::default(),
            pump_floor: PUMP_MIN,
            radiator: Vec::new(),
        };
        let mut c = Controller::new(40.0);
        // 140 W, 80 °C: warm, but nothing the fans can do much about
        for _ in 0..600 {
            c.step(&m, 80.0, 140.0, 1.0);
        }
        assert!(c.percent < 65.0, "{}", c.percent);
        // two degrees from the panic temperature it goes for every degree
        for _ in 0..60 {
            c.step(&m, PANIC - 1.0, 140.0, 1.0);
        }
        assert_eq!(c.percent, 100.0);
    }

    /// A liquid cooler with two fan headers (the radiator's, which does most of the work, and a case fan) and a pump that matters or not.
    struct Rig {
        water: f32,
        pump_matters: bool,
    }

    impl Rig {
        const SHARE_A: f32 = 0.8;

        fn speeds(order: &Order) -> (f32, f32) {
            match &order.only {
                Some(ids) if ids == &["a"] => (order.fans as f32, OTHERS_LOW as f32),
                Some(_) => (OTHERS_LOW as f32, order.fans as f32),
                None => (order.fans as f32, order.fans as f32),
            }
        }

        fn step(&mut self, order: &Order, watts: f32) -> f32 {
            let (a, b) = Rig::speeds(order);
            let effective = Rig::SHARE_A * a + (1.0 - Rig::SHARE_A) * b;
            let pump = if self.pump_matters {
                0.0015 * (100.0 - order.pump as f32)
            } else {
                0.0
            };
            let rad = 0.16 - (effective - 30.0) * (0.10 / 70.0) + pump;
            let steady = 25.0 + watts * rad;
            self.water += (steady - self.water) * (1.0 - (-1.0f32 / 60.0).exp());
            self.water + watts * 0.20
        }
    }

    fn run_rig(pump_matters: bool) -> Calibration {
        let mut rig = Rig { water: 28.0, pump_matters };
        let mut run = Run::new("today".into());
        let mut order = run.first_order();
        for _ in 0..4000 {
            let watts = if order.load { 120.0 } else { 15.0 };
            let t = rig.step(&order, watts);
            let (a, b) = Rig::speeds(&order);
            let fans = [
                FanRead {
                    id: "a".into(),
                    rpm: Some((a * 20.0) as u32),
                    pump: false,
                },
                FanRead {
                    id: "b".into(),
                    rpm: Some((b * 15.0) as u32),
                    pump: false,
                },
                FanRead {
                    id: "empty".into(),
                    rpm: Some(0),
                    pump: false,
                },
                FanRead {
                    id: "pump".into(),
                    rpm: Some(order.pump as u32 * 30),
                    pump: true,
                },
            ];
            match run.tick(1.0, t, watts, &fans) {
                Outcome::Running(o) => order = o,
                Outcome::Done(r) => return r.expect("a model"),
            }
        }
        panic!("the benchmark did not end");
    }

    #[test]
    fn the_benchmark_tests_each_header_on_its_own_and_gives_the_cooling_share_of_each() {
        let c = run_rig(false);
        assert_eq!(c.weights.len(), 2, "{:?}", c.weights);
        assert!(!c.weights.contains_key("empty") && !c.weights.contains_key("pump"));
        let a = c.weights["a"];
        assert!((a - Rig::SHARE_A).abs() < 0.1, "{a}");
        assert!((c.weights["a"] + c.weights["b"] - 1.0).abs() < 0.01);
    }

    /// Three headers: `r1` (two fans) and `r2` (one) on the radiator, `case` elsewhere. `share` is what the radiator's do of the cooling, together.
    fn run_aio(share: f32, fans_matter: bool) -> (Calibration, Vec<Vec<String>>) {
        let mut run = Run::with_radiator("today".into(), BTreeMap::from([("r1".to_string(), 2), ("r2".to_string(), 1)]));
        let mut order = run.first_order();
        let (mut water, mut tried): (f32, Vec<Vec<String>>) = (28.0, Vec::new());
        for _ in 0..4000 {
            let speed = |id: &str| match &order.only {
                Some(ids) if !ids.iter().any(|o| o == id) => OTHERS_LOW as f32,
                _ => order.fans as f32,
            };
            let effective = share * (speed("r1") * 2.0 + speed("r2")) / 3.0 + (1.0 - share) * speed("case");
            let watts = if order.load { 120.0 } else { 15.0 };
            let rad = 0.16 - if fans_matter { (effective - 30.0) * (0.10 / 70.0) } else { 0.0 };
            water += (25.0 + watts * rad - water) * (1.0 - (-1.0f32 / 60.0).exp());
            let fans: Vec<FanRead> = ["case", "r1", "r2"]
                .iter()
                .map(|id| FanRead {
                    id: id.to_string(),
                    rpm: Some((speed(id) * 20.0) as u32),
                    pump: false,
                })
                .collect();
            match run.tick(1.0, water + watts * 0.2, watts, &fans) {
                Outcome::Running(o) => {
                    if let Some(only) = o.only.as_ref().filter(|only| tried.last() != Some(only)) {
                        tried.push(only.clone());
                        let text = run.progress().text;
                        assert_eq!(text.contains("AIO"), only.len() == 2, "{text}");
                        assert!(only.len() == 2 || text.contains("header 1 of 1"), "{text}");
                    }
                    order = o;
                }
                Outcome::Done(r) => return (r.expect("a model"), tried),
            }
        }
        panic!("the benchmark did not end");
    }

    #[test]
    fn the_fans_of_the_aio_are_tested_together_and_share_what_they_do() {
        let (c, tried) = run_aio(0.8, true);
        assert_eq!(tried, vec![vec!["r1".to_string(), "r2".into()], vec!["case".into()]]);
        assert_eq!(c.radiator, vec!["r1".to_string(), "r2".into()]);
        let (r1, r2) = (c.weights["r1"], c.weights["r2"]);
        assert!((r1 + r2 - 0.8).abs() < 0.1, "{:?}", c.weights);
        // two fans on one, one on the other
        assert!((r1 - r2 * 2.0).abs() < 0.01, "{:?}", c.weights);
        assert!((c.weights.values().sum::<f32>() - 1.0).abs() < 0.01);
        assert_eq!(Calibration::from_json(&c.to_json()), Some(c));
        // nothing told them apart: no share is made up, the places of the fans decide
        assert!(run_aio(0.8, false).0.weights.is_empty());
    }

    #[test]
    fn a_pump_that_costs_nothing_at_a_lower_speed_is_allowed_lower_and_one_that_matters_is_not() {
        assert_eq!(run_rig(false).pump_floor, PUMP_LOW);
        assert_eq!(run_rig(true).pump_floor, PUMP_MIN);
    }

    #[test]
    fn the_benchmark_skips_the_header_tests_when_there_is_one_header_or_none_turns() {
        let mut run = Run::new(String::new());
        let fans = [
            FanRead {
                id: "a".into(),
                rpm: Some(900),
                pump: false,
            },
            FanRead {
                id: "p".into(),
                rpm: Some(2000),
                pump: true,
            },
        ];
        let mut seen_only = false;
        for _ in 0..3000 {
            match run.tick(1.0, 50.0, 100.0, &fans) {
                Outcome::Running(o) => seen_only |= o.only.is_some(),
                Outcome::Done(_) => break,
            }
        }
        assert!(!seen_only);
    }

    fn two_headers() -> (Calibration, Vec<Header>) {
        let mut m = model();
        m.fans.insert("a".into(), vec![(25, 500), (100, 2000)]);
        m.fans.insert("b".into(), vec![(25, 500), (100, 2000)]);
        m.weights.insert("a".into(), 0.8);
        m.weights.insert("b".into(), 0.2);
        let header = |id: &str, count: u8| Header {
            id: id.into(),
            floor: 20,
            count,
        };
        (m, vec![header("a", 1), header("b", 1)])
    }

    #[test]
    fn the_header_that_does_the_work_is_raised_first_and_the_other_stays_slow() {
        let (m, h) = two_headers();
        let s = m.allocate(&h, 60.0);
        assert!(s[0] > s[1] + 10.0, "{s:?}");
        // the cooling asked for is met
        assert!(0.8 * s[0] + 0.2 * s[1] >= 59.0, "{s:?}");
        // the other is not stopped: its air still matters to the rest of the case
        assert!(s[1] >= 29.9, "{s:?}");
        // at full speed both are at full speed
        assert_eq!(m.allocate(&h, 100.0), vec![100.0, 100.0]);
    }

    #[test]
    fn many_fans_on_a_header_make_it_the_one_to_keep_slow() {
        let (m, mut h) = two_headers();
        let one = m.allocate(&h, 60.0);
        h[0].count = 6;
        let six = m.allocate(&h, 60.0);
        assert!(six[0] < one[0], "{one:?} against {six:?}");
        assert!(six[1] > one[1]);
        // the cooling is still met
        assert!(0.8 * six[0] + 0.2 * six[1] >= 59.0, "{six:?}");
    }

    #[test]
    fn without_a_header_test_every_header_gets_the_same_speed() {
        let mut m = model();
        m.fans.insert("a".into(), vec![(25, 500), (100, 2000)]);
        let h = vec![
            Header {
                id: "a".into(),
                floor: 20,
                count: 1,
            },
            Header {
                id: "z".into(),
                floor: 20,
                count: 3,
            },
        ];
        assert_eq!(m.allocate(&h, 45.0), vec![45.0, 45.0]);
        // and never under a header's floor
        assert_eq!(
            m.allocate(
                &[Header {
                    id: "a".into(),
                    floor: 30,
                    count: 1
                }],
                10.0
            ),
            vec![30.0]
        );
    }

    #[test]
    fn the_shares_and_the_pump_floor_survive_the_file_and_an_old_file_gets_the_defaults() {
        let (mut m, _) = two_headers();
        m.pump_floor = PUMP_LOW;
        assert_eq!(Calibration::from_json(&m.to_json()), Some(m.clone()));
        let old = Calibration::from_json(&serde_json::json!({"t0": 25, "resistance": [[30, 0.4], [100, 0.2]]})).unwrap();
        assert!(old.weights.is_empty());
        assert_eq!(old.pump_floor, PUMP_MIN);
        // a share that makes no sense is dropped
        let bad = Calibration::from_json(
            &serde_json::json!({"t0": 25, "resistance": [[30, 0.4], [100, 0.2]], "weights": {"a": 7, "b": 0.5}, "pumpFloor": 3}),
        )
        .unwrap();
        assert_eq!(bad.weights.len(), 1);
        assert_eq!(bad.pump_floor, PUMP_LOW);
    }

    #[test]
    fn the_test_load_rises_gently_when_cool_and_is_cut_fast_when_hot() {
        // cool: up by at most a tenth at a time, until it is as hard as it gets
        assert!((next_duty(LOAD_START, 50.0) - (LOAD_START + 0.1)).abs() < 1e-6);
        assert_eq!(next_duty(1.0, 50.0), 1.0);
        // at the target it stays
        assert!((next_duty(0.7, LOAD_TARGET) - 0.7).abs() < 1e-6);
        // hot: cut at once, by half at most, and never to nothing
        assert!(next_duty(1.0, 86.0) <= 0.6);
        assert!(next_duty(0.2, 95.0) >= 0.1);
        assert!(next_duty(0.8, 80.0) < 0.8);
    }

    /// A processor that can draw 250 W and would sit at 115 °C or more if it were loaded flat out with the slowest fans.
    struct Furnace {
        water: f32,
        duty: f32,
    }

    impl Furnace {
        fn watts(&self, loaded: bool) -> f32 {
            if loaded {
                15.0 + 235.0 * self.duty
            } else {
                15.0
            }
        }

        fn temp(&mut self, order: &Order, loaded: bool) -> f32 {
            let watts = self.watts(loaded);
            let rad = 0.16 - (order.fans as f32 - 30.0) * (0.10 / 70.0);
            self.water += (25.0 + watts * rad - self.water) * (1.0 - (-1.0f32 / 120.0).exp());
            self.water + watts * 0.20
        }
    }

    #[test]
    fn the_benchmark_loads_the_processor_as_hard_as_it_can_and_never_cooks_it() {
        let mut chip = Furnace {
            water: 28.0,
            duty: LOAD_START,
        };
        let mut run = Run::new("today".into());
        let mut order = run.first_order();
        let mut loaded_before = false;
        let (mut hottest, mut peak, mut temp) = (0.0f32, 0.0f32, 30.0f32);
        let mut result = None;
        for _ in 0..6000 {
            // what the hub does: the load starts gently, then follows the temperature
            if order.load && !loaded_before {
                chip.duty = LOAD_START;
            } else if order.load {
                chip.duty = next_duty(chip.duty, temp);
            }
            loaded_before = order.load;
            temp = chip.temp(&order, order.load);
            hottest = hottest.max(temp);
            peak = peak.max(chip.watts(order.load));
            match run.tick(1.0, temp, chip.watts(order.load), &[]) {
                Outcome::Running(o) => order = o,
                Outcome::Done(r) => {
                    result = Some(r);
                    break;
                }
            }
        }
        let c = result.expect("it ends").expect("it is not stopped for heat and it makes a model");
        assert!(hottest < ABORT_AT - 3.0, "{hottest} °C");
        // with the fastest fans the chip is allowed far more than the 100 W a light load makes
        assert!(peak > 180.0, "{peak} W");
        assert!(c.resistance.windows(2).all(|w| w[0].1 > w[1].1), "{:?}", c.resistance);
        // and what it learned still tells a processor at 250 W from one at 100
        assert!(c.needed_percent(250.0, TARGET, 0.0) > c.needed_percent(100.0, TARGET, 0.0));
    }

    #[test]
    fn at_the_maximum_load_the_fans_are_never_asked_for_more_than_a_full_speed() {
        let m = Calibration {
            t0: 33.0,
            resistance: vec![(30, 0.287), (55, 0.268), (100, 0.267)],
            fans: BTreeMap::new(),
            made: String::new(),
            weights: BTreeMap::new(),
            pump_floor: PUMP_MIN,
            radiator: Vec::new(),
        };
        let mut c = Controller::new(40.0);
        for _ in 0..300 {
            c.step(&m, 82.0, 250.0, 1.0);
            assert!((0.0..=100.0).contains(&c.percent), "{}", c.percent);
        }
        // 250 W cannot be held at the target by any speed, and the gain from fast air is small: it waits for the limit rather than howling
        assert!(c.percent < 60.0, "{}", c.percent);
        c.step(&m, PANIC, 250.0, 1.0);
        assert_eq!(c.percent, 100.0);
    }
}
