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
pub const TARGET: f32 = 72.0;
/// Above this, whatever the model says, the fans are at full speed.
pub const PANIC: f32 = 80.0;
/// The speeds the thermal part of the calibration visits.
pub const LEVELS: [u8; 3] = [30, 55, 100];
/// The speeds the fans are read at.
pub const MAP_STEPS: [u8; 6] = [25, 40, 55, 70, 85, 100];
/// The pump never goes under this while the profile is on.
pub const PUMP_MIN: u8 = 65;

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

    /// What the graphics card's cooling is believed to be before anything was measured: a card of this class at idle sits a few degrees over the room, and a
    /// degree costs about 0.14 °C per watt at a slow fan and 0.08 at full speed. [`Calibration::learn`] corrects it from what the card really does.
    pub fn gpu_prior() -> Calibration {
        Calibration {
            t0: 28.0,
            resistance: vec![(30, 0.14), (60, 0.10), (100, 0.08)],
            fans: BTreeMap::new(),
            made: String::new(),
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
        })
    }
}

/// Makes the model from what the benchmark measured. `idle` and `loaded` are `(°C, watts)` taken at the same middle fan speed (the second pair of
/// `levels`' middle entry), which is what separates the room's temperature from the cooler's resistance; `levels` are `(percent, °C, watts)` under load.
pub fn fit(
    idle: (f32, f32),
    loaded: (f32, f32),
    levels: &[(u8, f32, f32)],
    fans: BTreeMap<String, Vec<(u8, u32)>>,
    made: String,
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
    Ok(Calibration {
        t0,
        resistance,
        fans,
        made,
    })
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

        let want = cal.needed_percent(p_eff, self.limits.target, self.trim);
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
                let rate = if t >= TARGET {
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
    /// The speed of the cooling fans (the pump is held at [`pump_speed`]).
    pub fans: u8,
    /// Whether the processor is loaded.
    pub load: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    IdleMid,
    Map(usize),
    LoadLevel(usize),
    Cooldown,
}

/// The order of the thermal levels: the middle one first, because the idle reading is taken at it.
const LEVEL_ORDER: [u8; 3] = [55, 30, 100];
const IDLE_FOR: f32 = 30.0;
const MAP_FOR: f32 = 8.0;
const LEVEL_FOR: f32 = 75.0;
const COOLDOWN: f32 = 20.0;
/// Seconds at the end of a stage that are averaged.
const AVERAGE_LAST: f32 = 15.0;
/// A loaded level that gets this warm (after [`LEVEL_MIN`] seconds) is ended early: its reading is a little optimistic, which the controller
/// learns to correct, and the processor is not cooked to get it.
const LEVEL_LIMIT: f32 = 80.0;
const LEVEL_MIN: f32 = 20.0;
/// A reading this hot ends the benchmark.
pub const ABORT_AT: f32 = 88.0;

/// How long the benchmark takes, for the page.
pub fn total_seconds() -> f32 {
    IDLE_FOR + MAP_FOR * MAP_STEPS.len() as f32 + LEVEL_FOR * LEVEL_ORDER.len() as f32 + COOLDOWN
}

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
pub const STEPS: [&str; 6] = [
    "The PC at rest",
    "The fans' speeds",
    "Load, fans at 55%",
    "Load, fans at 30%",
    "Load, fans at 100%",
    "Cooling down",
];

pub enum Outcome {
    Running(Order),
    Done(Result<Calibration, String>),
}

impl Run {
    pub fn new(made: String) -> Run {
        Run {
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
            made,
        }
    }

    pub fn progress(&self) -> Progress {
        let text = match self.phase {
            Phase::IdleMid => "Measuring the PC at rest".to_string(),
            Phase::Map(i) => format!("Reading the fans at {}%", MAP_STEPS[i]),
            Phase::LoadLevel(i) => format!("Loading the processor, fans at {}%", LEVEL_ORDER[i]),
            Phase::Cooldown => "Cooling down".to_string(),
        };
        let step = match self.phase {
            Phase::IdleMid => 0,
            Phase::Map(_) => 1,
            Phase::LoadLevel(i) => 2 + i as u8,
            Phase::Cooldown => 5,
        };
        Progress {
            percent: ((self.elapsed / total_seconds()) * 100.0).min(99.0) as u8,
            text,
            elapsed: self.elapsed,
            step,
            step_percent: ((self.at / self.duration()) * 100.0).clamp(0.0, 100.0) as u8,
        }
    }

    fn average(readings: &[(f32, f32)], from: f32) -> Option<f32> {
        let used: Vec<f32> = readings.iter().filter(|(t, _)| *t >= from).map(|(_, v)| *v).collect();
        (!used.is_empty()).then(|| used.iter().sum::<f32>() / used.len() as f32)
    }

    fn speed(&self) -> u8 {
        match self.phase {
            Phase::IdleMid => 55,
            Phase::Map(i) => MAP_STEPS[i],
            Phase::LoadLevel(i) => LEVEL_ORDER[i],
            Phase::Cooldown => 100,
        }
    }

    fn duration(&self) -> f32 {
        match self.phase {
            Phase::IdleMid => IDLE_FOR,
            Phase::Map(_) => MAP_FOR,
            Phase::LoadLevel(_) => LEVEL_FOR,
            Phase::Cooldown => COOLDOWN,
        }
    }

    /// One reading, `dt` seconds after the last: the processor's temperature and power, and the fans' speeds `(id, rpm)`.
    pub fn tick(&mut self, dt: f32, temp: f32, watts: f32, fans: &[(String, Option<u32>)]) -> Outcome {
        if temp >= ABORT_AT {
            return Outcome::Done(Err(format!("The processor reached {temp:.0} °C, so the benchmark was stopped.")));
        }
        self.elapsed += dt;
        self.at += dt;
        self.temps.push((self.at, temp));
        self.watts.push((self.at, watts));
        for (id, rpm) in fans {
            if let Some(rpm) = rpm {
                self.rpm.entry(id.clone()).or_default().push((self.at, *rpm));
            }
        }
        let early = matches!(self.phase, Phase::LoadLevel(_)) && self.at >= LEVEL_MIN && temp >= LEVEL_LIMIT;
        if self.at >= self.duration() || early {
            let from = self.at - AVERAGE_LAST;
            let (t, p) = (Run::average(&self.temps, from), Run::average(&self.watts, from));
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
                        Phase::Cooldown
                    };
                }
                Phase::Cooldown => {
                    let result = match (self.idle, self.mid_loaded) {
                        (Some(idle), Some(loaded)) => fit(
                            idle,
                            loaded,
                            &self.levels,
                            std::mem::take(&mut self.map),
                            std::mem::take(&mut self.made),
                        ),
                        _ => Err("Not enough readings were taken.".into()),
                    };
                    return Outcome::Done(result);
                }
            }
            self.at = 0.0;
            self.temps.clear();
            self.watts.clear();
            self.rpm.clear();
        }
        Outcome::Running(Order {
            fans: self.speed(),
            load: matches!(self.phase, Phase::LoadLevel(_)),
        })
    }

    /// The order for the first moment, before any reading.
    pub fn first_order(&self) -> Order {
        Order {
            fans: self.speed(),
            load: false,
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
        c.step(&m, 83.0, 80.0, 1.0);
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
            (30, 25.0 + 110.0 * Plant::r(30.0), 110.0),
            (100, 25.0 + 110.0 * Plant::r(100.0), 110.0),
        ];
        let c = fit(idle, loaded, &levels, BTreeMap::new(), "today".into()).unwrap();
        assert!((c.t0 - 25.0).abs() < 0.1, "{}", c.t0);
        assert_eq!(c.resistance.iter().map(|(p, _)| *p).collect::<Vec<_>>(), vec![30, 55, 100]);
        for (p, r) in &c.resistance {
            assert!((r - Plant::r(*p as f32)).abs() < 0.01, "{p}: {r}");
        }
    }

    #[test]
    fn a_benchmark_that_measured_nothing_is_refused() {
        // the load did not raise the power
        assert!(fit((40.0, 15.0), (44.0, 20.0), &[(55, 44.0, 20.0)], BTreeMap::new(), String::new()).is_err());
        // it did not get warmer
        assert!(fit((40.0, 15.0), (39.0, 100.0), &[(55, 39.0, 100.0)], BTreeMap::new(), String::new()).is_err());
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
        let c = fit(idle, loaded, &levels, BTreeMap::new(), String::new()).unwrap();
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
        let fans = vec![("board-fan2".to_string(), Some(900u32))];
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
        assert!(total_seconds() > 200.0 && total_seconds() < 400.0);
    }
}
