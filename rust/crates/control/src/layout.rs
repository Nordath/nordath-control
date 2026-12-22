// Copyright (C) 2026 the Nordath Control contributors (AUTHORS.md). SPDX-License-Identifier: GPL-3.0-only
//! Where the fans are in the case, and what that means for the air.
//!
//! The player says, for each fan on each header, which face of the case it is on, whether it takes air in or sends it out, and how far it is tilted from
//! straight on (an angled front, a fishtank's side fans). The case is drawn in a side view: `x` runs from the front (0) to the rear (1), `y` from the
//! bottom (0) to the top (1). From that this file works out, for every fan, how well its stream reaches the processor and the graphics card, and gives
//! Smart three things:
//!
//! * a **share of the cooling** for each header, used when the benchmark could not tell the headers apart (more fans pointing at the processor, more of it);
//! * a **boost** for the headers that face a graphics card that is hot, which the processor's model knows nothing about;
//! * a **balance**: the air sent out is kept from far outrunning the air taken in, so the case stays at a slight positive pressure.
//!
//! Everything here is pure and tested.

use crate::hardware::smart::{Calibration, Header};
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
/// Shares of the benchmark that differ by less than this (of their sum) are taken as the benchmark not having told the headers apart.
const APART: f32 = 0.1;
/// The air sent out may be this much more than the air taken in.
const BALANCE: f32 = 1.15;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaseType {
    /// A tower with a solid or windowed side.
    Tower,
    /// A panoramic or dual-chamber case: the glass is the front or the side and the fans go on the sides, the top and the bottom.
    Fishtank,
    /// No panels to speak of: air comes from everywhere.
    Open,
}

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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Placement {
    pub face: Face,
    pub flow: Flow,
    /// Degrees from straight on. For a fan on the front or the rear, positive tilts toward the top; on the top or the bottom, toward the rear; on a side
    /// panel, positive aims toward the rear of the case and negative toward the front.
    pub angle: i16,
}

impl Default for Placement {
    fn default() -> Self {
        Placement {
            face: Face::Front,
            flow: Flow::Intake,
            angle: 0,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    pub case_type: CaseType,
    pub gpu: GpuMount,
    /// The fans of each header, by header id (as many as the player says it drives).
    pub fans: BTreeMap<String, Vec<Placement>>,
}

impl Default for Layout {
    fn default() -> Self {
        Layout {
            case_type: CaseType::Tower,
            gpu: GpuMount::Horizontal,
            fans: BTreeMap::new(),
        }
    }
}

type Point = (f32, f32);

/// Where the processor sits in the side view.
pub const CPU_AT: Point = (0.62, 0.65);

/// Where the graphics card sits, or None.
pub fn gpu_at(mount: GpuMount) -> Option<Point> {
    match mount {
        GpuMount::Horizontal => Some((0.50, 0.30)),
        GpuMount::Vertical => Some((0.50, 0.48)),
        GpuMount::None => None,
    }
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
            let at = (lo.0 + (hi.0 - lo.0) * t, lo.1 + (hi.1 - lo.1) * t);
            let (axis, aim) = match inward(p.face) {
                Some((normal, turn)) => (rotate(normal, turn * p.angle as f32), at.0),
                None => ((0.0, 0.0), 0.5 + p.angle as f32 / MAX_ANGLE as f32 * 0.4),
            };
            out.push(Resolved {
                header: (*id).clone(),
                index: *i,
                face: p.face,
                flow: p.flow,
                at,
                axis,
                aim,
            });
        }
        out
    }

    /// How well a fan's stream reaches a part: along its axis, fading with the angle and the distance; for a side fan, around the place it aims at.
    /// Intake or exhaust makes no difference to this: the air runs the same line either way.
    fn reach(&self, fan: &Resolved, part: Point, against_side: bool) -> f32 {
        if fan.axis == (0.0, 0.0) {
            // a side fan: where it aims along the case, at the middle of the height; a part standing against the panel is nearer to it
            let d = ((part.0 - fan.aim).powi(2) + (part.1 - 0.45).powi(2)).sqrt();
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

    /// What each header does, for the headers that have placements.
    pub fn pulls(&self) -> BTreeMap<String, Pull> {
        let gpu = gpu_at(self.gpu);
        let against_side = self.gpu == GpuMount::Vertical;
        let mut out: BTreeMap<String, Pull> = BTreeMap::new();
        for fan in self.resolved() {
            let pull = out.entry(fan.header.clone()).or_default();
            pull.cpu += self.reach(&fan, CPU_AT, false);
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
        let pulls = self.pulls();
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
            "caseType": case_name(self.case_type),
            "gpu": gpu_name(self.gpu),
            "fans": self.fans.iter().map(|(id, list)| (id.clone(), Value::Array(list.iter().map(|p| json!({
                "face": face_name(p.face), "flow": flow_name(p.flow), "angle": p.angle})).collect()))).collect::<serde_json::Map<String, Value>>(),
        })
    }

    /// Reads what `to_json` wrote, or what the page sends. Whatever does not make sense is dropped or put right: a bad file never stops the program.
    pub fn from_json(v: &Value) -> Layout {
        let mut out = Layout {
            case_type: match v.get("caseType").and_then(Value::as_str) {
                Some("fishtank") => CaseType::Fishtank,
                Some("open") => CaseType::Open,
                _ => CaseType::Tower,
            },
            gpu: match v.get("gpu").and_then(Value::as_str) {
                Some("vertical") => GpuMount::Vertical,
                Some("none") => GpuMount::None,
                _ => GpuMount::Horizontal,
            },
            fans: BTreeMap::new(),
        };
        if let Some(fans) = v.get("fans").and_then(Value::as_object) {
            for (id, list) in fans {
                let Some(list) = list.as_array() else { continue };
                let placed: Vec<Placement> = list.iter().take(MAX_PER_HEADER).filter_map(placement_from_json).collect();
                if !placed.is_empty() {
                    out.fans.insert(id.clone(), placed);
                }
            }
        }
        out
    }

    /// The side view as the page draws it: the two parts, and each fan with its place and its axis.
    pub fn drawing(&self) -> Value {
        json!({
            "cpu": [CPU_AT.0, CPU_AT.1],
            "gpu": gpu_at(self.gpu).map(|g| json!([g.0, g.1])),
            "fans": self.resolved().iter().map(|f| json!({
                "header": f.header, "index": f.index, "face": face_name(f.face), "flow": flow_name(f.flow),
                "x": f.at.0, "y": f.at.1, "dx": f.axis.0, "dy": f.axis.1, "aim": f.aim,
            })).collect::<Vec<_>>(),
        })
    }

    /// Puts the speeds Smart chose for the headers in `headers` (in step with `speeds`) right for where the fans are: the headers that face a hot graphics card
    /// are brought up, and the air sent out is kept from far outrunning the air taken in. `gpu_temp` is the card's temperature when it can be read.
    pub fn shape(&self, cal: &Calibration, headers: &[Header], speeds: &mut [f32], gpu_temp: Option<f32>) {
        let pulls = self.pulls();
        let mut least: Vec<f32> = headers.iter().map(|h| h.floor as f32).collect();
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
    Some(Placement { face, flow, angle })
}

pub fn case_name(c: CaseType) -> &'static str {
    match c {
        CaseType::Tower => "tower",
        CaseType::Fishtank => "fishtank",
        CaseType::Open => "open",
    }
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
        Placement { face, flow, angle }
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
        l.case_type = CaseType::Fishtank;
        l.gpu = GpuMount::Vertical;
        assert_eq!(Layout::from_json(&l.to_json()), l);
        let odd = Layout::from_json(&json!({
            "caseType": "spaceship", "gpu": "sideways",
            "fans": {"a": [{"face": "front", "flow": "intake", "angle": 900}, {"face": "ceiling", "flow": "intake"}, {"face": "top"}, 7],
                     "b": "no", "c": []}
        }));
        assert_eq!((odd.case_type, odd.gpu), (CaseType::Tower, GpuMount::Horizontal));
        assert_eq!(odd.fans.len(), 1);
        assert_eq!(odd.fans["a"], vec![p(Face::Front, Flow::Intake, MAX_ANGLE)]);
        // a header takes a handful of fans at most
        let many = Layout::from_json(&json!({"fans": {"a": vec![json!({"face": "rear", "flow": "exhaust", "angle": 0}); 20]}}));
        assert_eq!(many.fans["a"].len(), MAX_PER_HEADER);
        assert_eq!(Layout::from_json(&json!(null)), Layout::default());
    }

    #[test]
    fn the_drawing_has_every_fan_and_the_two_parts() {
        let l = layout(&[("a", vec![p(Face::Front, Flow::Intake, 0), p(Face::Rear, Flow::Exhaust, 0)])]);
        let d = l.drawing();
        assert_eq!(d["fans"].as_array().unwrap().len(), 2);
        assert_eq!(d["cpu"], json!([CPU_AT.0, CPU_AT.1]));
        assert!(d["gpu"].is_array());
        let mut none = l;
        none.gpu = GpuMount::None;
        assert!(none.drawing()["gpu"].is_null());
    }
}
