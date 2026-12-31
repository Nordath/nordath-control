// Copyright (C) 2026 the Nordath Control contributors (AUTHORS.md). SPDX-License-Identifier: GPL-3.0-only
//! Where the fans are in the case, and what that means for the air.
//!
//! The player picks a case and drops each fan of each header on one of its places (`slots`). A place says which face of the case it is on, how far it is
//! tilted from straight on (an angled front, a fishtank's side fans) and where it sits; the player says whether the fan takes air in or sends it out. The case is drawn in a side view: `x` runs from the front (0) to the rear (1), `y` from the
//! bottom (0) to the top (1). From that this file works out, for every fan, how well its stream reaches the processor and the graphics card, and gives
//! Smart three things:
//!
//! * a **share of the cooling** for each header, used when the benchmark could not tell the headers apart (more fans pointing at the processor, more of it);
//! * a **boost** for the headers that face a graphics card that is hot, which the processor's model knows nothing about;
//! * a **balance**: the air sent out is kept from far outrunning the air taken in, so the case stays at a slight positive pressure.
//!
//! A fan can also be on the radiator of a liquid cooler (an AIO), which only the player knows. The processor's heat then leaves through that fan: it does most
//! of the cooling wherever it points, the balance never slows it, and the benchmark tests the radiator's fans together.
//!
//! Everything here is pure and tested.

use crate::hardware::smart::{Calibration, Header, APART};
use serde_json::{json, Value};
use std::collections::BTreeMap;

/// The most fans a header can be said to have (the same as the count).
pub const MAX_PER_HEADER: usize = 8;
/// Tilt, in degrees, either way.
pub const MAX_ANGLE: i16 = 90;
/// The graphics card's temperature from which the case fans that face it start to help.
const GPU_HELP_FROM: f32 = 60.0;
/// The graphics card's temperature at which they help the most.
const GPU_HELP_FULL: f32 = 80.0;
/// The speed (percent) the fans that face the card are brought to at most, when it is at its hottest and they face it squarely.
const GPU_HELP_SPEED: f32 = 75.0;
/// What a fan on the AIO's radiator does for the processor (a fan that points straight at it from close by would do 1).
const RADIATOR_PULL: f32 = 1.0;
/// What is left of the other fans' part when an AIO cools the processor: they only renew the air of the case.
const BESIDE_RADIATOR: f32 = 0.25;
/// The air sent out may be this much more than the air taken in.
const BALANCE: f32 = 1.15;
/// The air sent out should be at least this much of the air taken in, or the heat stays in the case.
const BALANCE_LOW: f32 = 0.7;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GpuMount {
    /// Flat on the board, low in the case.
    Horizontal,
    /// On a riser, standing against the side panel.
    Vertical,
    /// There is none (or it is not the player's concern).
    None,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Face {
    Front,
    Rear,
    Top,
    Bottom,
    /// A side panel: the stream crosses the case, perpendicular to the side view.
    Left,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flow {
    Intake,
    Exhaust,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Placement {
    pub face: Face,
    pub flow: Flow,
    /// Degrees from straight on. For a fan on the front or the rear, positive tilts toward the top; on the top or the bottom, toward the rear; on a side
    /// panel, positive aims toward the rear of the case and negative toward the front.
    pub angle: i16,
    /// Where the fan is in the side view when the player put it in one of the case's places; none, and it is spread along its face.
    pub at: Option<(f32, f32)>,
    /// The place it is in (a name from `slots`), for the page.
    pub slot: Option<String>,
    /// It blows through the radiator of the processor's liquid cooler (an AIO).
    pub aio: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    pub gpu: GpuMount,
    /// How many fans the player says the graphics card has (1 to 3); the card is asked when nothing is said. Only the drawing depends on it.
    pub gpu_fans: Option<u8>,
    /// The front of the case is on the right of the page's view instead of the left (how the player sees it: nothing in the cooling depends on it).
    pub front_right: bool,
    /// How many fans the player says each side of the case has, by row key (`front`, `top`, ...); a side not named has its usual number.
    pub counts: BTreeMap<String, usize>,
    /// The side of the case the radiator of the processor's liquid cooler (an AIO) is on, by row key.
    pub radiator_at: Option<String>,
    /// The fans of each header, by header id (as many as the player says it drives).
    pub fans: BTreeMap<String, Vec<Placement>>,
}

impl Default for Layout {
    fn default() -> Self {
        Layout {
            gpu: GpuMount::Horizontal,
            gpu_fans: None,
            front_right: false,
            counts: BTreeMap::new(),
            radiator_at: None,
            fans: BTreeMap::new(),
        }
    }
}

/// Why what the player said of the AIO's fans and the benchmark do not go together.
#[derive(Clone, Debug, PartialEq)]
pub enum Doubt {
    /// The fans on the AIO are not the ones they were when the benchmark was made.
    Changed,
    /// This header, which is not on the AIO, cooled the processor clearly better than all of the AIO's fans.
    Beaten(String),
}

type Point = (f32, f32);

/// A place in a case where a fan can be put.
#[derive(Clone, Debug, PartialEq)]
pub struct Slot {
    pub id: String,
    pub label: String,
    pub face: Face,
    /// Side view: `x` from the front to the rear, `y` from the bottom to the top (0 to 1).
    pub at: (f32, f32),
    /// Across the case, from the left (0) to the right (1): for the page's 3D view only.
    pub z: f32,
    pub angle: i16,
    pub flow: Flow,
}

/// The case: one box, with its parts where they are in a mid tower (arbitrary units: depth, height, width).
struct Shape {
    dims: (f32, f32, f32),
    cpu: (f32, f32, f32),
    gpu_flat: (f32, f32, f32),
    gpu_upright: (f32, f32, f32),
}

const SHAPE: Shape = Shape {
    dims: (5.0, 5.2, 2.4),
    cpu: (0.62, 0.68, 0.74),
    gpu_flat: (0.5, 0.4, 0.5),
    gpu_upright: (0.5, 0.5, 0.16),
};

/// The room one fan takes along its side, in the same units: a 120 mm fan and a little space.
const PITCH: f32 = 1.16;

/// A row of fans on one side of the case: the player says how many, up to `max`; they sit side by side, centred, one fan's room apart.
pub struct Row {
    pub key: &'static str,
    pub label: &'static str,
    face: Face,
    max: usize,
    default: usize,
    /// The middle of the row in the side view, and the step to the next fan (in the side view's 0 to 1).
    centre: Point,
    step: Point,
    /// Depth across the case.
    z: f32,
    flow: Flow,
}

impl Row {
    /// `n` places along the row; the id's letter is the key's first.
    fn slots(&self, n: usize) -> Vec<Slot> {
        let n = n.min(self.max);
        (0..n)
            .map(|i| {
                let t = i as f32 - (n as f32 - 1.0) / 2.0;
                Slot {
                    id: format!("{}{}", &self.key[..1], i + 1),
                    label: format!("{} {}", self.label, i + 1),
                    face: self.face,
                    at: (self.centre.0 + self.step.0 * t, self.centre.1 + self.step.1 * t),
                    z: self.z,
                    angle: 0,
                    flow: self.flow,
                }
            })
            .collect()
    }
}

/// The sides of the case that take fans, and how many each may have.
pub fn rows() -> Vec<Row> {
    let (d, h, _) = SHAPE.dims;
    let (along_x, along_y) = (PITCH / d, PITCH / h);
    let row = |key, label, face, counts: (usize, usize), centre, step, z, flow| Row {
        key,
        label,
        face,
        max: counts.1,
        default: counts.0,
        centre,
        step,
        z,
        flow,
    };
    vec![
        row(
            "front",
            "Front",
            Face::Front,
            (3, 4),
            (0.03, 0.5),
            (0.0, along_y),
            0.5,
            Flow::Intake,
        ),
        row("top", "Top", Face::Top, (3, 4), (0.5, 0.97), (along_x, 0.0), 0.5, Flow::Exhaust),
        row("rear", "Rear", Face::Rear, (1, 2), (0.97, 0.68), (0.0, along_y), 0.5, Flow::Exhaust),
        row(
            "bottom",
            "Bottom",
            Face::Bottom,
            (0, 3),
            (0.4, 0.03),
            (along_x, 0.0),
            0.5,
            Flow::Intake,
        ),
        row("side", "Side", Face::Left, (0, 3), (0.4, 0.5), (0.0, along_y), 0.04, Flow::Intake),
        row(
            "other",
            "Other side",
            Face::Right,
            (0, 3),
            (0.15, 0.5),
            (0.0, along_y),
            0.96,
            Flow::Intake,
        ),
    ]
}

/// The places a fan can go, given how many fans each side has (a side not in `counts` has its usual number).
pub fn slots_for(counts: &BTreeMap<String, usize>) -> Vec<Slot> {
    rows()
        .iter()
        .flat_map(|r| r.slots(counts.get(r.key).copied().unwrap_or(r.default)))
        .collect()
}

/// The way a fan's stream runs into the case (unit vector in x front-to-rear, y bottom-to-top, z left-to-right), tilt included.
fn inward3(face: Face, angle: i16) -> [f32; 3] {
    match inward(face) {
        Some((n, turn)) => {
            let (x, y) = rotate(n, turn * angle as f32);
            [x, y, 0.0]
        }
        None => {
            let a = (angle as f32).to_radians();
            [a.sin(), 0.0, if face == Face::Left { a.cos() } else { -a.cos() }]
        }
    }
}

/// The case, for the page's 3D view: its size, its parts and its places (for each side, the places for each number of fans).
pub fn catalog_json() -> Value {
    let sh = SHAPE;
    json!({
        "dims": [sh.dims.0, sh.dims.1, sh.dims.2],
        "cpu": [sh.cpu.0, sh.cpu.1, sh.cpu.2],
        "gpu": {"horizontal": [sh.gpu_flat.0, sh.gpu_flat.1, sh.gpu_flat.2], "vertical": [sh.gpu_upright.0, sh.gpu_upright.1, sh.gpu_upright.2]},
        "rows": rows().iter().map(|r| json!({
            "key": r.key, "label": r.label, "max": r.max, "default": r.default,
            "slots": (0..=r.max).map(|n| r.slots(n).iter().map(|sl| json!({
                "id": sl.id, "label": sl.label, "face": face_name(sl.face), "x": sl.at.0, "y": sl.at.1, "z": sl.z,
                "angle": sl.angle, "flow": flow_name(sl.flow), "dir": inward3(sl.face, sl.angle),
            })).collect::<Vec<_>>()).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
    })
}

/// One fan placed in the side view.
#[derive(Clone, Debug, PartialEq)]
pub struct Resolved {
    pub header: String,
    pub index: usize,
    pub face: Face,
    pub flow: Flow,
    pub at: Point,
    /// The way its stream runs into the case (unit). Zero for a side panel, whose stream crosses the view.
    pub axis: Point,
    /// Where a side fan aims along the case (x), for the side panels.
    pub aim: f32,
    pub aio: bool,
}

/// What a header's fans do for the two parts, added up over its fans (three fans facing the card move three times the air).
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Pull {
    pub cpu: f32,
    pub gpu: f32,
    /// How many of its fans take air in, and how many send it out.
    pub intake: f32,
    pub exhaust: f32,
}

fn rotate(v: Point, degrees: f32) -> Point {
    let (s, c) = degrees.to_radians().sin_cos();
    (v.0 * c - v.1 * s, v.0 * s + v.1 * c)
}

/// The inward normal of an in-plane face, and the way a positive tilt turns it (+1 anticlockwise, -1 clockwise), so that positive always reads the same
/// way: toward the top for the front and the rear, toward the rear for the top and the bottom.
fn inward(face: Face) -> Option<(Point, f32)> {
    match face {
        Face::Front => Some(((1.0, 0.0), 1.0)),
        Face::Rear => Some(((-1.0, 0.0), -1.0)),
        Face::Top => Some(((0.0, -1.0), 1.0)),
        Face::Bottom => Some(((0.0, 1.0), -1.0)),
        Face::Left | Face::Right => None,
    }
}

/// Where along a face the fans go when several share it: spread over this range (low, high), or at its middle when alone.
fn slots(face: Face) -> (Point, Point) {
    match face {
        Face::Front => ((0.04, 0.25), (0.04, 0.80)),
        Face::Rear => ((0.96, 0.62), (0.96, 0.85)),
        Face::Top => ((0.38, 0.96), (0.85, 0.96)),
        Face::Bottom => ((0.20, 0.04), (0.72, 0.04)),
        Face::Left | Face::Right => ((0.5, 0.45), (0.5, 0.45)),
    }
}

impl Layout {
    /// The places a fan can go in this case, with the number the player chose on each side.
    pub fn slots(&self) -> Vec<Slot> {
        slots_for(&self.counts)
    }

    /// Every fan placed in the side view. Fans on one face are spread along it, in the order of their header and their place on it.
    pub fn resolved(&self) -> Vec<Resolved> {
        let mut all: Vec<(&String, usize, &Placement)> = Vec::new();
        for (id, list) in &self.fans {
            for (i, p) in list.iter().enumerate() {
                all.push((id, i, p));
            }
        }
        let mut out = Vec::new();
        for (id, i, p) in &all {
            let same: Vec<&(&String, usize, &Placement)> = all.iter().filter(|o| o.2.face == p.face).collect();
            let rank = same.iter().position(|o| o.0 == *id && o.1 == *i).unwrap_or(0);
            let t = if same.len() <= 1 {
                0.5
            } else {
                rank as f32 / (same.len() - 1) as f32
            };
            let (lo, hi) = slots(p.face);
            let spread = (lo.0 + (hi.0 - lo.0) * t, lo.1 + (hi.1 - lo.1) * t);
            let at = p.at.unwrap_or(spread);
            let (axis, aim) = match inward(p.face) {
                Some((normal, turn)) => (rotate(normal, turn * p.angle as f32), at.0),
                None => ((0.0, 0.0), at.0 + p.angle as f32 / MAX_ANGLE as f32 * 0.4),
            };
            out.push(Resolved {
                header: (*id).clone(),
                index: *i,
                face: p.face,
                flow: p.flow,
                at,
                axis,
                aim,
                aio: p.aio,
            });
        }
        out
    }

    /// How well a fan's stream reaches a part: along its axis, fading with the angle and the distance; for a side fan, around the place it aims at.
    /// Intake or exhaust makes no difference to this: the air runs the same line either way.
    fn reach(&self, fan: &Resolved, part: Point, against_side: bool) -> f32 {
        if fan.axis == (0.0, 0.0) {
            // a side fan: where it aims along the case, at the height it sits; a part standing against the panel is nearer to it
            let d = ((part.0 - fan.aim).powi(2) + (part.1 - fan.at.1).powi(2)).sqrt();
            return (-(d / 0.3).powi(2)).exp() * if against_side { 1.0 } else { 0.7 };
        }
        let v = (part.0 - fan.at.0, part.1 - fan.at.1);
        let dist = (v.0 * v.0 + v.1 * v.1).sqrt();
        if dist < 1e-3 {
            return 1.0;
        }
        let cos = (v.0 * fan.axis.0 + v.1 * fan.axis.1) / dist;
        // on the axis it is 1, at 70 degrees off it is nothing
        let angular = ((cos - 0.35) / 0.65).clamp(0.0, 1.0);
        let fade = 1.0 / (1.0 + (dist / 0.7).powi(2));
        // a part against the side panel is reached a little less by a stream that runs along the case
        let side = if against_side { 0.8 } else { 1.0 };
        angular * fade * side
    }

    pub fn cpu_at(&self) -> Point {
        let c = SHAPE.cpu;
        (c.0, c.1)
    }

    pub fn gpu_at(&self) -> Option<Point> {
        let sh = SHAPE;
        match self.gpu {
            GpuMount::Horizontal => Some((sh.gpu_flat.0, sh.gpu_flat.1)),
            GpuMount::Vertical => Some((sh.gpu_upright.0, sh.gpu_upright.1)),
            GpuMount::None => None,
        }
    }

    /// What each header does, for the headers that have placements, with the fans that are not placed (the header has more than the player put down)
    /// taken as like the ones that are.
    fn scaled_pulls(&self, headers: &[Header]) -> BTreeMap<String, Pull> {
        let mut pulls = self.pulls();
        for h in headers {
            if let Some(p) = pulls.get_mut(&h.id) {
                let placed = p.intake + p.exhaust;
                let scale = (h.count as f32).max(placed) / placed.max(1.0);
                p.cpu *= scale;
                p.gpu *= scale;
                p.intake *= scale;
                p.exhaust *= scale;
            }
        }
        pulls
    }

    /// The headers with fans on the AIO's radiator, and how many each has there.
    pub fn radiator(&self) -> BTreeMap<String, usize> {
        self.fans
            .iter()
            .map(|(id, list)| (id.clone(), list.iter().filter(|p| p.aio).count()))
            .filter(|(_, n)| *n > 0)
            .collect()
    }

    /// What the benchmark in force says of the AIO's fans, when something is to be done about it.
    pub fn radiator_doubt(&self, cal: &Calibration) -> Option<Doubt> {
        let now = self.radiator();
        if !now.keys().eq(cal.radiator.iter()) {
            return Some(Doubt::Changed);
        }
        let (on, off): (Vec<_>, Vec<_>) = cal.weights.iter().partition(|(id, _)| now.contains_key(*id));
        let together: f32 = on.iter().map(|(_, w)| **w).sum();
        let (best, share) = off.into_iter().max_by(|a, b| a.1.total_cmp(b.1))?;
        (!on.is_empty() && *share > together + APART).then(|| Doubt::Beaten(best.clone()))
    }

    /// What each header's placed fans do.
    pub fn pulls(&self) -> BTreeMap<String, Pull> {
        let gpu = self.gpu_at();
        let against_side = self.gpu == GpuMount::Vertical;
        let liquid = !self.radiator().is_empty();
        let mut out: BTreeMap<String, Pull> = BTreeMap::new();
        for fan in self.resolved() {
            let pull = out.entry(fan.header.clone()).or_default();
            pull.cpu += match (fan.aio, liquid) {
                (true, _) => RADIATOR_PULL,
                (false, true) => self.reach(&fan, self.cpu_at(), false) * BESIDE_RADIATOR,
                (false, false) => self.reach(&fan, self.cpu_at(), false),
            };
            if let Some(g) = gpu {
                pull.gpu += self.reach(&fan, g, against_side);
            }
            match fan.flow {
                Flow::Intake => pull.intake += 1.0,
                Flow::Exhaust => pull.exhaust += 1.0,
            }
        }
        out
    }

    /// The cooling share of each header, from where its fans are, when the benchmark's own shares cannot be trusted: the benchmark measured nothing apart
    /// (the shares are all alike) or has not run. None when the benchmark told the headers apart, or when a header here has no place said for it.
    pub fn weights_for(&self, cal: &Calibration, headers: &[Header]) -> Option<BTreeMap<String, f32>> {
        if headers.len() < 2 {
            return None;
        }
        let measured: Vec<f32> = headers.iter().filter_map(|h| cal.weights.get(&h.id).copied()).collect();
        if measured.len() == headers.len() {
            let sum: f32 = measured.iter().sum();
            let (lo, hi) = measured.iter().fold((f32::MAX, f32::MIN), |(lo, hi), w| (lo.min(*w), hi.max(*w)));
            if sum > 0.0 && (hi - lo) / sum >= APART {
                return None;
            }
        }
        let pulls = self.scaled_pulls(headers);
        let cpu: Vec<f32> = headers
            .iter()
            .map(|h| pulls.get(&h.id).map(|p| p.cpu))
            .collect::<Option<Vec<f32>>>()?;
        let sum: f32 = cpu.iter().sum();
        if sum <= 0.05 {
            return None;
        }
        Some(headers.iter().zip(cpu).map(|(h, c)| (h.id.clone(), c / sum)).collect())
    }

    pub fn to_json(&self) -> Value {
        json!({
            "gpu": gpu_name(self.gpu),
            "gpuFans": self.gpu_fans,
            "frontRight": self.front_right,
            "radiator": self.radiator_at,
            "counts": rows().iter().map(|r| (r.key.to_string(), json!(self.counts.get(r.key).copied().unwrap_or(r.default).min(r.max)))).collect::<serde_json::Map<String, Value>>(),
            "fans": self.fans.iter().map(|(id, list)| (id.clone(), Value::Array(list.iter().map(|p| json!({
                "face": face_name(p.face), "flow": flow_name(p.flow), "angle": p.angle,
                "x": p.at.map(|a| a.0), "y": p.at.map(|a| a.1), "slot": p.slot, "aio": p.aio})).collect()))).collect::<serde_json::Map<String, Value>>(),
        })
    }

    /// Reads what `to_json` wrote, or what the page sends. Whatever does not make sense is dropped or put right: a bad file never stops the program.
    pub fn from_json(v: &Value) -> Layout {
        let mut out = Layout {
            gpu: match v.get("gpu").and_then(Value::as_str) {
                Some("vertical") => GpuMount::Vertical,
                Some("none") => GpuMount::None,
                _ => GpuMount::Horizontal,
            },
            gpu_fans: v
                .get("gpuFans")
                .and_then(Value::as_u64)
                .filter(|n| (1..=3).contains(n))
                .map(|n| n as u8),
            front_right: v.get("frontRight").and_then(Value::as_bool).unwrap_or(false),
            counts: BTreeMap::new(),
            radiator_at: v
                .get("radiator")
                .and_then(Value::as_str)
                .and_then(|k| rows().iter().find(|r| r.key == k).map(|r| r.key.to_string())),
            fans: BTreeMap::new(),
        };
        if let Some(counts) = v.get("counts").and_then(Value::as_object) {
            for r in rows() {
                if let Some(n) = counts.get(r.key).and_then(Value::as_u64) {
                    // only what is not the case's usual number is kept
                    let n = (n as usize).min(r.max);
                    if n != r.default {
                        out.counts.insert(r.key.to_string(), n);
                    }
                }
            }
        }
        if let Some(fans) = v.get("fans").and_then(Value::as_object) {
            for (id, list) in fans {
                let Some(list) = list.as_array() else { continue };
                let placed: Vec<Placement> = list.iter().take(MAX_PER_HEADER).filter_map(placement_from_json).collect();
                if !placed.is_empty() {
                    out.fans.insert(id.clone(), placed);
                }
            }
        }
        // a layout made before the radiator's side was asked says it by the fans that are on it
        if out.radiator_at.is_none() {
            let wet = out.fans.values().flatten().find(|p| p.aio);
            out.radiator_at = wet.and_then(|p| rows().iter().find(|r| r.face == p.face).map(|r| r.key.to_string()));
        }
        // only a fan of the radiator's side can be on it
        let side = rows().iter().find(|r| Some(r.key) == out.radiator_at.as_deref()).map(|r| r.face);
        for p in out.fans.values_mut().flatten() {
            p.aio &= side == Some(p.face);
        }
        out
    }

    /// Puts the speeds Smart chose for the headers in `headers` (in step with `speeds`) right for where the fans are: the headers that face a hot graphics card
    /// are brought up, and the air sent out is kept from far outrunning the air taken in. `gpu_temp` is the card's temperature when it can be read.
    pub fn shape(&self, cal: &Calibration, headers: &[Header], speeds: &mut [f32], gpu_temp: Option<f32>) {
        let pulls = self.scaled_pulls(headers);
        let mut least: Vec<f32> = headers.iter().map(|h| h.floor as f32).collect();
        // the fans on the AIO's radiator carry the processor's heat out: they are never slowed under what its cooling asks
        for (i, h) in headers.iter().enumerate() {
            if self.fans.get(&h.id).is_some_and(|l| l.iter().any(|p| p.aio)) {
                least[i] = least[i].max(speeds[i]);
            }
        }
        // 1. the card's heat is not in the processor's model: the fans that face it help, in proportion to how squarely they do
        if let Some(t) = gpu_temp {
            let need = ((t - GPU_HELP_FROM) / (GPU_HELP_FULL - GPU_HELP_FROM)).clamp(0.0, 1.0);
            let best = headers
                .iter()
                .filter_map(|h| pulls.get(&h.id))
                .map(|p| p.gpu)
                .fold(0.0f32, f32::max);
            if need > 0.0 && best > 0.05 {
                for (i, h) in headers.iter().enumerate() {
                    if let Some(p) = pulls.get(&h.id) {
                        let help = GPU_HELP_SPEED * need * (p.gpu / best).clamp(0.0, 1.0);
                        least[i] = least[i].max(help);
                        speeds[i] = speeds[i].max(help);
                    }
                }
            }
        }
        // 2. positive pressure: the exhaust headers give way, down to what the card or their floor asks, until the air out is within reach of the air in
        let flow = |i: usize, speeds: &[f32], intake: bool| -> f32 {
            let Some(p) = pulls.get(&headers[i].id) else { return 0.0 };
            let n = if intake { p.intake } else { p.exhaust };
            n * cal
                .expected_rpm(&headers[i].id, speeds[i].round() as u8)
                .unwrap_or(speeds[i] * 20.0)
        };
        let only_exhaust: Vec<usize> = (0..headers.len())
            .filter(|i| pulls.get(&headers[*i].id).is_some_and(|p| p.exhaust > 0.0 && p.intake == 0.0))
            .collect();
        for _ in 0..100 {
            let intake: f32 = (0..headers.len()).map(|i| flow(i, speeds, true)).sum();
            let exhaust: f32 = (0..headers.len()).map(|i| flow(i, speeds, false)).sum();
            if intake <= 0.0 || exhaust <= intake * BALANCE {
                break;
            }
            // the fastest exhaust header that can still give way
            let Some(i) = only_exhaust
                .iter()
                .copied()
                .filter(|i| speeds[*i] - 2.0 >= least[*i])
                .max_by(|a, b| speeds[*a].total_cmp(&speeds[*b]))
            else {
                break;
            };
            speeds[i] -= 2.0;
        }
        // 3. the other way: far more air in than out leaves the heat in the case; the exhaust headers rise until the air out is within reach,
        // but never past the fastest header that takes air in
        let ceiling = (0..headers.len())
            .filter(|i| pulls.get(&headers[*i].id).is_some_and(|p| p.intake > 0.0))
            .map(|i| speeds[i])
            .fold(0.0f32, f32::max);
        for _ in 0..100 {
            let intake: f32 = (0..headers.len()).map(|i| flow(i, speeds, true)).sum();
            let exhaust: f32 = (0..headers.len()).map(|i| flow(i, speeds, false)).sum();
            if intake <= 0.0 || exhaust >= intake * BALANCE_LOW {
                break;
            }
            let Some(i) = only_exhaust
                .iter()
                .copied()
                .filter(|i| speeds[*i] + 2.0 <= ceiling)
                .min_by(|a, b| speeds[*a].total_cmp(&speeds[*b]))
            else {
                break;
            };
            speeds[i] += 2.0;
        }
    }

    /// What to change in the way the fans face, from where they are: `(place, what to tell the player)`. Warm air rises and leaves at the top and the
    /// rear, cool air comes in at the front and the bottom; a case with no air in or no air out is told so.
    pub fn advice(&self) -> Vec<(String, String)> {
        let labels: BTreeMap<String, String> = self.slots().into_iter().map(|s| (s.id, s.label)).collect();
        let mut out = Vec::new();
        let (mut ins, mut outs) = (0, 0);
        for list in self.fans.values() {
            for p in list {
                match p.flow {
                    Flow::Intake => ins += 1,
                    Flow::Exhaust => outs += 1,
                }
                let Some(slot) = p.slot.as_ref().filter(|s| labels.contains_key(*s)) else {
                    continue;
                };
                let name = &labels[slot];
                let why = match (p.face, p.flow) {
                    (Face::Top, Flow::Intake) => "Warm air rises: a fan at the top usually sends air out.",
                    (Face::Rear, Flow::Intake) => "The rear fan usually sends the warm air out.",
                    (Face::Front, Flow::Exhaust) => "The front usually takes cool air in.",
                    (Face::Bottom, Flow::Exhaust) => "A fan at the bottom usually takes cool air in.",
                    _ => continue,
                };
                out.push((slot.clone(), format!("{name}: {why} Turn it around?")));
            }
        }
        if ins > 0 && outs == 0 {
            out.push((
                String::new(),
                "No fan sends air out: the heat stays in the case. Make one of them send it out.".into(),
            ));
        } else if outs > 0 && ins == 0 {
            out.push((
                String::new(),
                "No fan takes air in: the case starves its own fans. Make one of them take it in.".into(),
            ));
        }
        out
    }
}

fn placement_from_json(v: &Value) -> Option<Placement> {
    let face = match v.get("face").and_then(Value::as_str)? {
        "front" => Face::Front,
        "rear" => Face::Rear,
        "top" => Face::Top,
        "bottom" => Face::Bottom,
        "left" => Face::Left,
        "right" => Face::Right,
        _ => return None,
    };
    let flow = match v.get("flow").and_then(Value::as_str)? {
        "intake" => Flow::Intake,
        "exhaust" => Flow::Exhaust,
        _ => return None,
    };
    let angle = v
        .get("angle")
        .and_then(Value::as_f64)
        .unwrap_or(0.0)
        .round()
        .clamp(-(MAX_ANGLE as f64), MAX_ANGLE as f64) as i16;
    let coord = |k: &str| v.get(k).and_then(Value::as_f64).map(|n| (n as f32).clamp(0.0, 1.0));
    let at = coord("x").zip(coord("y"));
    let slot = v
        .get("slot")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty() && s.len() <= 16 && s.bytes().all(|b| b.is_ascii_alphanumeric()))
        .map(str::to_string);
    Some(Placement {
        face,
        flow,
        angle,
        at,
        slot,
        aio: v.get("aio").and_then(Value::as_bool).unwrap_or(false),
    })
}

pub fn gpu_name(g: GpuMount) -> &'static str {
    match g {
        GpuMount::Horizontal => "horizontal",
        GpuMount::Vertical => "vertical",
        GpuMount::None => "none",
    }
}

pub fn face_name(f: Face) -> &'static str {
    match f {
        Face::Front => "front",
        Face::Rear => "rear",
        Face::Top => "top",
        Face::Bottom => "bottom",
        Face::Left => "left",
        Face::Right => "right",
    }
}

pub fn flow_name(f: Flow) -> &'static str {
    match f {
        Flow::Intake => "intake",
        Flow::Exhaust => "exhaust",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(face: Face, flow: Flow, angle: i16) -> Placement {
        Placement {
            face,
            flow,
            angle,
            at: None,
            slot: None,
            aio: false,
        }
    }

    fn layout(fans: &[(&str, Vec<Placement>)]) -> Layout {
        Layout {
            fans: fans.iter().map(|(id, l)| (id.to_string(), l.clone())).collect(),
            ..Layout::default()
        }
    }

    fn model() -> Calibration {
        let mut m = Calibration {
            t0: 25.0,
            resistance: vec![(30, 0.45), (55, 0.33), (100, 0.24)],
            fans: BTreeMap::new(),
            made: String::new(),
            weights: BTreeMap::new(),
            pump_floor: 65,
            radiator: Vec::new(),
        };
        for id in ["front", "rear", "top", "bottom"] {
            m.fans.insert(id.into(), vec![(25, 500), (100, 2000)]);
        }
        m
    }

    fn header(id: &str, count: u8) -> Header {
        Header {
            id: id.into(),
            floor: 20,
            count,
        }
    }

    #[test]
    fn a_tilt_reads_the_same_way_on_every_face() {
        let l = layout(&[
            ("a", vec![p(Face::Front, Flow::Intake, 30)]),
            ("b", vec![p(Face::Rear, Flow::Exhaust, 30)]),
            ("c", vec![p(Face::Top, Flow::Exhaust, 30)]),
            ("d", vec![p(Face::Bottom, Flow::Intake, 30)]),
        ]);
        let by = |h: &str| l.resolved().into_iter().find(|f| f.header == h).unwrap();
        // front and rear: positive is toward the top
        assert!(by("a").axis.1 > 0.4 && by("a").axis.0 > 0.8);
        assert!(by("b").axis.1 > 0.4 && by("b").axis.0 < -0.8);
        // top and bottom: positive is toward the rear
        assert!(by("c").axis.0 > 0.4 && by("c").axis.1 < -0.8);
        assert!(by("d").axis.0 > 0.4 && by("d").axis.1 > 0.8);
        // straight on is straight on
        let s = layout(&[("a", vec![p(Face::Front, Flow::Intake, 0)])]);
        assert_eq!(s.resolved()[0].axis, (1.0, 0.0));
    }

    #[test]
    fn a_fan_reaches_the_part_it_faces_and_not_the_one_it_turns_away_from() {
        // the front fans: the top one faces the processor, the bottom one the card
        let high = layout(&[("a", vec![p(Face::Front, Flow::Intake, 20)])]);
        let low = layout(&[("a", vec![p(Face::Front, Flow::Intake, -20)])]);
        let (h, l) = (high.pulls()["a"], low.pulls()["a"]);
        assert!(h.cpu > l.cpu, "{h:?} {l:?}");
        assert!(l.gpu > h.gpu, "{h:?} {l:?}");
        // a fan turned right away from both reaches next to nothing
        let away = layout(&[("a", vec![p(Face::Front, Flow::Intake, 90)])]);
        assert!(
            away.pulls()["a"].cpu < 0.05 && away.pulls()["a"].gpu < 0.05,
            "{:?}",
            away.pulls()["a"]
        );
        // the rear fan exhausts what the processor makes; the bottom fan feeds the card
        let l = layout(&[
            ("rear", vec![p(Face::Rear, Flow::Exhaust, 0)]),
            ("bottom", vec![p(Face::Bottom, Flow::Intake, 0)]),
        ]);
        let pulls = l.pulls();
        assert!(pulls["rear"].cpu > pulls["bottom"].cpu, "{pulls:?}");
        assert!(pulls["bottom"].gpu > pulls["rear"].gpu, "{pulls:?}");
    }

    #[test]
    fn more_fans_on_a_header_move_more_air_and_fans_on_one_header_can_be_far_apart() {
        let one = layout(&[("a", vec![p(Face::Front, Flow::Intake, 0)])]);
        let three = layout(&[("a", vec![p(Face::Front, Flow::Intake, 0); 3])]);
        assert!(three.pulls()["a"].cpu > one.pulls()["a"].cpu * 1.5);
        // a header whose fans are on two faces keeps both in its sum
        let split = layout(&[("a", vec![p(Face::Front, Flow::Intake, 0), p(Face::Top, Flow::Exhaust, 0)])]);
        let pull = split.pulls()["a"];
        assert_eq!((pull.intake, pull.exhaust), (1.0, 1.0));
        assert!(pull.cpu > one.pulls()["a"].cpu);
    }

    #[test]
    fn fans_on_one_face_are_spread_along_it() {
        let l = layout(&[("a", vec![p(Face::Front, Flow::Intake, 0); 3])]);
        let ys: Vec<f32> = l.resolved().iter().map(|f| f.at.1).collect();
        assert!(ys[0] < ys[1] && ys[1] < ys[2], "{ys:?}");
        assert!((ys[1] - 0.525).abs() < 0.01);
        // and one alone is at the middle of its face
        let one = layout(&[("a", vec![p(Face::Top, Flow::Exhaust, 0)])]);
        assert!((one.resolved()[0].at.0 - 0.615).abs() < 0.01);
    }

    #[test]
    fn a_side_fan_aims_along_the_case_and_a_card_on_a_riser_is_near_it() {
        let toward_rear = layout(&[("a", vec![p(Face::Left, Flow::Intake, 60)])]);
        let toward_front = layout(&[("a", vec![p(Face::Left, Flow::Intake, -60)])]);
        assert!(toward_rear.pulls()["a"].cpu > toward_front.pulls()["a"].cpu);
        let mut riser = layout(&[("a", vec![p(Face::Right, Flow::Intake, 0)])]);
        let flat = riser.pulls()["a"].gpu;
        riser.gpu = GpuMount::Vertical;
        assert!(riser.pulls()["a"].gpu > flat);
        // no card, no pull on it
        riser.gpu = GpuMount::None;
        assert_eq!(riser.pulls()["a"].gpu, 0.0);
    }

    #[test]
    fn a_hot_card_brings_up_the_fans_that_face_it_and_a_cool_one_changes_nothing() {
        let l = layout(&[
            ("bottom", vec![p(Face::Bottom, Flow::Intake, 0)]),
            ("rear", vec![p(Face::Rear, Flow::Exhaust, 0)]),
        ]);
        let m = model();
        let headers = [header("bottom", 1), header("rear", 1)];
        let mut cool = [30.0, 30.0];
        l.shape(&m, &headers, &mut cool, Some(50.0));
        assert_eq!(cool, [30.0, 30.0]);
        let mut unknown = [30.0, 30.0];
        l.shape(&m, &headers, &mut unknown, None);
        assert_eq!(unknown, [30.0, 30.0]);
        let mut hot = [30.0, 30.0];
        l.shape(&m, &headers, &mut hot, Some(80.0));
        // the bottom fan faces the card squarely and is raised the most; the rear one barely
        assert!(hot[0] > 60.0, "{hot:?}");
        assert!(hot[0] > hot[1] + 20.0, "{hot:?}");
        // half way, half the help
        let mut warm = [30.0, 30.0];
        l.shape(&m, &headers, &mut warm, Some(70.0));
        assert!(warm[0] > 30.0 && warm[0] < hot[0], "{warm:?}");
    }

    #[test]
    fn the_air_sent_out_is_kept_near_the_air_taken_in() {
        let l = layout(&[
            ("front", vec![p(Face::Front, Flow::Intake, 0)]),
            ("rear", vec![p(Face::Rear, Flow::Exhaust, 0), p(Face::Rear, Flow::Exhaust, 0)]),
            ("top", vec![p(Face::Top, Flow::Exhaust, 0)]),
        ]);
        let m = model();
        let headers = [header("front", 1), header("rear", 2), header("top", 1)];
        let mut speeds = [40.0, 40.0, 40.0];
        l.shape(&m, &headers, &mut speeds, None);
        // 3 fans out against 1 in: the exhaust gives way, and the intake stays as it was
        assert_eq!(speeds[0], 40.0);
        assert!(speeds[1] < 40.0 && speeds[2] < 40.0, "{speeds:?}");
        // it never goes under a header's floor
        assert!(speeds[1] >= 20.0 && speeds[2] >= 20.0);
        // intake that already keeps up is left alone
        let balanced = layout(&[
            ("front", vec![p(Face::Front, Flow::Intake, 0); 3]),
            ("rear", vec![p(Face::Rear, Flow::Exhaust, 0)]),
        ]);
        let mut same = [40.0, 40.0];
        balanced.shape(&m, &[header("front", 3), header("rear", 1)], &mut same, None);
        assert_eq!(same, [40.0, 40.0]);
    }

    #[test]
    fn far_more_air_in_than_out_raises_the_exhaust_but_not_past_the_intake() {
        let l = layout(&[
            ("front", vec![p(Face::Front, Flow::Intake, 0); 3]),
            ("rear", vec![p(Face::Rear, Flow::Exhaust, 0)]),
        ]);
        let m = model();
        let headers = [header("front", 3), header("rear", 1)];
        let mut speeds = [60.0, 25.0];
        l.shape(&m, &headers, &mut speeds, None);
        assert!(speeds[1] > 25.0, "{speeds:?}");
        assert!(speeds[1] <= 60.0 && speeds[0] == 60.0, "{speeds:?}");
        // with the intake itself slow, the exhaust is not driven past it
        let mut slow = [30.0, 25.0];
        l.shape(&m, &headers, &mut slow, None);
        assert!(slow[1] <= 30.0, "{slow:?}");
    }

    #[test]
    fn a_fan_facing_the_wrong_way_for_where_it_is_is_told_so() {
        let mut top_in = p(Face::Top, Flow::Intake, 0);
        top_in.slot = Some("t1".into());
        let mut front_in = p(Face::Front, Flow::Intake, 0);
        front_in.slot = Some("f1".into());
        let mut rear_out = p(Face::Rear, Flow::Exhaust, 0);
        rear_out.slot = Some("r1".into());
        let a = layout(&[("a", vec![top_in.clone(), front_in.clone(), rear_out.clone()])]).advice();
        assert_eq!(a.len(), 1, "{a:?}");
        assert_eq!(a[0].0, "t1");
        assert!(a[0].1.contains("Top 1"), "{a:?}");
        // a case set up the usual way has nothing to say
        top_in.flow = Flow::Exhaust;
        assert!(layout(&[("a", vec![top_in, front_in.clone(), rear_out])]).advice().is_empty());
        // no air out, or no air in, is said for the case as a whole
        let none_out = layout(&[("a", vec![front_in.clone()])]).advice();
        assert_eq!(none_out.len(), 1);
        assert!(none_out[0].0.is_empty() && none_out[0].1.contains("sends air out"));
        let mut only_out = p(Face::Rear, Flow::Exhaust, 0);
        only_out.slot = Some("r1".into());
        assert!(layout(&[("a", vec![only_out])]).advice()[0].1.contains("takes air in"));
    }

    #[test]
    fn the_fans_of_the_aio_do_most_of_the_cooling_wherever_they_point() {
        // the front fan points at the processor, the top ones do not face it: without an AIO the front does more
        let mut top = p(Face::Top, Flow::Exhaust, -40);
        let front = p(Face::Front, Flow::Intake, 20);
        let headers = [header("front", 1), header("top", 1)];
        let mut cal = model();
        cal.weights.clear();
        let share = |top: &Placement| {
            layout(&[("front", vec![front.clone()]), ("top", vec![top.clone()])])
                .weights_for(&cal, &headers)
                .unwrap()["top"]
        };
        assert!(share(&top) < 0.5, "{}", share(&top));
        top.aio = true;
        assert!(share(&top) > 0.8, "{}", share(&top));
    }

    #[test]
    fn the_balance_never_slows_the_fans_of_the_aio() {
        // three fans send air out at the top against one that takes it in: the top gives way, unless the processor's heat leaves through it
        let speeds = |aio: bool| {
            let mut top = p(Face::Top, Flow::Exhaust, 0);
            top.aio = aio;
            let l = layout(&[("in", vec![p(Face::Front, Flow::Intake, 0)]), ("top", vec![top; 3])]);
            let mut speeds = [60.0, 60.0];
            l.shape(&model(), &[header("in", 1), header("top", 3)], &mut speeds, None);
            speeds[1]
        };
        assert!(speeds(false) < 60.0);
        assert_eq!(speeds(true), 60.0);
    }

    #[test]
    fn a_benchmark_that_does_not_go_with_the_aio_the_player_describes_is_told() {
        let mut top = p(Face::Top, Flow::Exhaust, 0);
        top.aio = true;
        let l = layout(&[("top", vec![top.clone(), top]), ("front", vec![p(Face::Front, Flow::Intake, 0)])]);
        assert_eq!(l.radiator(), BTreeMap::from([("top".to_string(), 2)]));
        // made before the fans were said to be on the AIO
        let mut cal = model();
        assert_eq!(l.radiator_doubt(&cal), Some(Doubt::Changed));
        cal.radiator = vec!["top".into()];
        cal.weights = BTreeMap::from([("top".to_string(), 0.8), ("front".to_string(), 0.2)]);
        assert_eq!(l.radiator_doubt(&cal), None);
        cal.weights = BTreeMap::from([("top".to_string(), 0.2), ("front".to_string(), 0.8)]);
        assert_eq!(l.radiator_doubt(&cal), Some(Doubt::Beaten("front".into())));
        // no AIO, then or now: nothing to say
        assert_eq!(
            layout(&[("front", vec![p(Face::Front, Flow::Intake, 0)])]).radiator_doubt(&model()),
            None
        );
    }

    #[test]
    fn a_hot_card_is_not_undone_by_the_balance() {
        // the rear exhaust fan is raised for the card, and the balance does not take that away
        let l = layout(&[
            ("front", vec![p(Face::Front, Flow::Intake, 0)]),
            ("under", vec![p(Face::Bottom, Flow::Exhaust, 0); 2]),
        ]);
        let m = model();
        let headers = [header("front", 1), header("under", 2)];
        let mut speeds = [30.0, 30.0];
        l.shape(&m, &headers, &mut speeds, Some(80.0));
        assert!(speeds[1] >= 60.0, "{speeds:?}");
    }

    #[test]
    fn where_the_fans_are_stands_in_for_a_benchmark_that_could_not_tell_the_headers_apart() {
        // one header blows straight at the processor, the other faces away from it
        let l = layout(&[
            ("at", vec![p(Face::Front, Flow::Intake, 20)]),
            ("away", vec![p(Face::Front, Flow::Intake, -60)]),
        ]);
        let headers = [header("at", 1), header("away", 1)];
        let mut cal = model();
        // measured alike: the places decide
        cal.weights = BTreeMap::from([("at".to_string(), 0.5), ("away".to_string(), 0.5)]);
        let w = l.weights_for(&cal, &headers).expect("alike shares are replaced");
        assert!((w.values().sum::<f32>() - 1.0).abs() < 1e-4);
        assert!(w["at"] > w["away"] * 1.3, "{w:?}");
        // never run: the same
        cal.weights.clear();
        assert!(l.weights_for(&cal, &headers).is_some());
        // measured apart: the measure stands
        cal.weights = BTreeMap::from([("at".to_string(), 0.8), ("away".to_string(), 0.2)]);
        assert!(l.weights_for(&cal, &headers).is_none());
        // a header with no place said: nothing to go on
        let partial = layout(&[("at", vec![p(Face::Front, Flow::Intake, 0)])]);
        cal.weights.clear();
        assert!(partial.weights_for(&cal, &headers).is_none());
        assert!(l.weights_for(&cal, &headers[..1]).is_none());
    }

    #[test]
    fn the_layout_survives_the_file_and_nonsense_is_put_right() {
        let mut l = layout(&[("a", vec![p(Face::Front, Flow::Intake, -25), p(Face::Top, Flow::Exhaust, 10)])]);
        l.gpu = GpuMount::Vertical;
        l.front_right = true;
        l.gpu_fans = Some(2);
        l.fans.get_mut("a").unwrap()[1].aio = true;
        l.radiator_at = Some("top".into());
        l.counts = BTreeMap::from([("top".to_string(), 2), ("side".to_string(), 1)]);
        assert_eq!(Layout::from_json(&l.to_json()), l);
        // an older file has no side for the radiator: its fans say it
        let mut old = l.to_json();
        old.as_object_mut().unwrap().remove("radiator");
        assert_eq!(Layout::from_json(&old).radiator_at.as_deref(), Some("top"));
        // and one can be said before any fan is placed
        assert_eq!(
            Layout::from_json(&json!({"radiator": "front"})).radiator_at.as_deref(),
            Some("front")
        );
        assert_eq!(Layout::from_json(&json!({"radiator": "moon"})).radiator_at, None);
        // a fan of another side is not on the radiator, whatever the file says
        let mut wide = layout(&[("a", vec![p(Face::Top, Flow::Exhaust, 0), p(Face::Rear, Flow::Exhaust, 0)])]);
        wide.radiator_at = Some("top".into());
        for fan in wide.fans.get_mut("a").unwrap() {
            fan.aio = true;
        }
        let back = Layout::from_json(&wide.to_json());
        assert_eq!(back.fans["a"].iter().map(|f| f.aio).collect::<Vec<_>>(), [true, false]);
        let odd = Layout::from_json(&json!({
            "gpu": "sideways",
            "gpuFans": 9,
            "fans": {"a": [{"face": "front", "flow": "intake", "angle": 900}, {"face": "ceiling", "flow": "intake"}, {"face": "top"}, 7],
                     "b": "no", "c": []}
        }));
        assert_eq!((odd.gpu, odd.gpu_fans), (GpuMount::Horizontal, None));
        assert_eq!(odd.fans.len(), 1);
        assert_eq!(odd.fans["a"], vec![p(Face::Front, Flow::Intake, MAX_ANGLE)]);
        // a header takes a handful of fans at most
        let many = Layout::from_json(&json!({"fans": {"a": vec![json!({"face": "rear", "flow": "exhaust", "angle": 0}); 20]}}));
        assert_eq!(many.fans["a"].len(), MAX_PER_HEADER);
        assert_eq!(Layout::from_json(&json!(null)), Layout::default());
    }

    #[test]
    fn every_number_of_fans_on_every_side_gives_places_that_do_not_touch() {
        let rows = rows();
        let (d, h, w) = SHAPE.dims;
        let total: usize = rows.iter().map(|r| r.max + 1).product();
        assert!(total > 1000);
        for k in 0..total {
            // every combination of the numbers the player can pick
            let mut rest = k;
            let mut counts = BTreeMap::new();
            for r in &rows {
                counts.insert(r.key.to_string(), rest % (r.max + 1));
                rest /= r.max + 1;
            }
            let slots = slots_for(&counts);
            let ids: std::collections::BTreeSet<&str> = slots.iter().map(|s| s.id.as_str()).collect();
            assert_eq!(ids.len(), slots.len(), "a place twice: {counts:?}");
            for sl in &slots {
                assert!(
                    (0.0..=1.0).contains(&sl.at.0) && (0.0..=1.0).contains(&sl.at.1) && (0.0..=1.0).contains(&sl.z),
                    "{counts:?} {}",
                    sl.id
                );
            }
            for (i, a) in slots.iter().enumerate() {
                for b in &slots[i + 1..] {
                    let at = |s: &Slot| (s.at.0 * d, s.at.1 * h, s.z * w);
                    let (p, q) = (at(a), at(b));
                    let apart = ((p.0 - q.0).powi(2) + (p.1 - q.1).powi(2) + (p.2 - q.2).powi(2)).sqrt();
                    let need = if a.face == b.face { PITCH * 0.99 } else { 0.85 };
                    assert!(apart >= need, "{} and {} are {apart} apart: {counts:?}", a.id, b.id);
                }
            }
        }
    }

    #[test]
    fn the_number_of_fans_on_a_side_is_kept_and_cut_to_what_it_takes() {
        let l = Layout::from_json(&json!({"counts": {"top": 2, "bottom": 9, "front": 3, "nowhere": 1}}));
        let counts = l.to_json()["counts"].clone();
        assert_eq!(
            (
                counts["top"].as_u64(),
                counts["bottom"].as_u64(),
                counts["rear"].as_u64(),
                counts["front"].as_u64()
            ),
            (Some(2), Some(3), Some(1), Some(3))
        );
        assert!(counts.get("nowhere").is_none());
        assert_eq!(l.slots().iter().filter(|s| s.face == Face::Top).count(), 2);
        // the page takes the places from the catalogue: one list for each number, and a side fan's air crosses the case
        let cat = catalog_json();
        let side = cat["rows"].as_array().unwrap().iter().find(|r| r["key"] == "side").unwrap();
        assert_eq!(side["slots"][2].as_array().unwrap().len(), 2);
        assert!(side["slots"][1][0]["dir"][2].as_f64().unwrap() > 0.9);
        // the other side's fans blow the other way across the case, from the front end of it
        let other = cat["rows"].as_array().unwrap().iter().find(|r| r["key"] == "other").unwrap();
        assert!(other["slots"][1][0]["dir"][2].as_f64().unwrap() < -0.9);
        assert!(other["slots"][1][0]["x"].as_f64().unwrap() < 0.25);
        assert_eq!(slots_for(&BTreeMap::new()).iter().filter(|s| s.face == Face::Front).count(), 3);
        // a fan put in a high place on the front is nearer the processor than one put low
        let mut high = p(Face::Front, Flow::Intake, 0);
        high.at = Some((0.03, 0.8));
        let mut low = p(Face::Front, Flow::Intake, 0);
        low.at = Some((0.03, 0.15));
        let (h, l) = (layout(&[("a", vec![high])]).pulls()["a"], layout(&[("a", vec![low])]).pulls()["a"]);
        assert!(h.cpu > l.cpu, "{h:?} {l:?}");
        assert!(l.gpu > h.gpu, "{h:?} {l:?}");
    }

    #[test]
    fn fans_that_are_not_placed_count_like_the_placed_ones() {
        let l = layout(&[
            ("a", vec![p(Face::Front, Flow::Intake, 0)]),
            ("b", vec![p(Face::Rear, Flow::Exhaust, 0)]),
        ]);
        let once = l.scaled_pulls(&[header("a", 1), header("b", 1)]);
        let thrice = l.scaled_pulls(&[header("a", 3), header("b", 1)]);
        assert!((thrice["a"].cpu - once["a"].cpu * 3.0).abs() < 1e-4);
        assert_eq!(thrice["a"].intake, 3.0);
        assert_eq!(thrice["b"], once["b"]);
        // more placed than the header says: what is placed stands
        let two = layout(&[("a", vec![p(Face::Front, Flow::Intake, 0); 2])]);
        assert_eq!(two.scaled_pulls(&[header("a", 1)])["a"], two.pulls()["a"]);
    }
}
