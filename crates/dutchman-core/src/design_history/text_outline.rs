//! The outline of a sketch text as closed loops of the sketch's profile.
//!
//! The reader states each line and spline of the letters as a sketch curve whose native role
//! `sldprt:text_outline:<loop>:<segment>` names the text, the loop, and the place in the loop.
//! A step that takes the whole sketch takes these loops with the sketch's other closed curves:
//! a loop inside an odd number of others is a hole of the loop around it. That the loops close
//! and stay apart is proved from the exact curves in Bezier form, whose poles bound them;
//! nothing is sampled, and what is not proved is refused by name.
use std::collections::{BTreeMap, BTreeSet};
use std::f64::consts::{FRAC_PI_2, TAU};

use cadmpeg_ir::geometry::pcurve::PcurveNurbs;
use serde_json::{json, Value};

use super::super::json::{kind, payload, rows, text};
use super::{entity_row, form_name, fragments, Sketches};

/// The native form of an outline curve, and the start of its role.
const OUTLINE: &str = "sldprt:text_outline";
/// The sketch tolerance, in millimeters, as for every other profile loop.
const EPS: f64 = 1e-7;
/// Two curves that follow each other may run this close beside the end they share.
const JOINT: f64 = 1e-3;
/// Farther out than this, rounding is no longer far below the sketch tolerance.
const LIMIT: f64 = 1e6;
/// Curves in one profile.
const MAX_CURVES: usize = 4096;
const MAX_DEGREE: usize = 25;
/// Pairs of pieces compared for one profile.
const MAX_PAIRS: usize = 1 << 24;
/// Pieces divided for one profile.
const MAX_SPLITS: usize = 1 << 20;

type P = (f64, f64);

fn near(a: P, b: P) -> bool {
    (a.0 - b.0).hypot(a.1 - b.1) <= EPS
}

/// A pole in homogeneous form: the position times the weight, and the weight.
type Pole = [f64; 3];

fn mix(a: &Pole, b: &Pole, t: f64) -> Pole {
    let s = 1.0 - t;
    [
        a[0] * s + b[0] * t,
        a[1] * s + b[1] * t,
        a[2] * s + b[2] * t,
    ]
}

/// A part of a curve in Bezier form. It lies inside the box around its poles.
#[derive(Clone)]
struct Piece {
    poles: Vec<Pole>,
    start: P,
    end: P,
    low: P,
    high: P,
}

impl Piece {
    fn new(poles: Vec<Pole>) -> Option<Self> {
        let mut low = (f64::INFINITY, f64::INFINITY);
        let mut high = (f64::NEG_INFINITY, f64::NEG_INFINITY);
        let at = |[u, v, w]: &Pole| (u / w, v / w);
        for pole in &poles {
            let (u, v) = at(pole);
            // The poles bound the curve only while every weight is positive.
            if pole[2].is_nan() || pole[2] <= 0.0 || !(u.abs() <= LIMIT && v.abs() <= LIMIT) {
                return None;
            }
            low = (low.0.min(u), low.1.min(v));
            high = (high.0.max(u), high.1.max(v));
        }
        Some(Self {
            start: at(poles.first()?),
            end: at(poles.last()?),
            low,
            high,
            poles,
        })
    }

    fn extent(&self) -> f64 {
        (self.high.0 - self.low.0).max(self.high.1 - self.low.1)
    }

    fn turned(mut self) -> Self {
        self.poles.reverse();
        std::mem::swap(&mut self.start, &mut self.end);
        self
    }

    fn halves(&self) -> Option<(Self, Self)> {
        let mut row = self.poles.clone();
        let (mut left, mut right) = (Vec::new(), Vec::new());
        while let (Some(first), Some(last)) = (row.first(), row.last()) {
            left.push(*first);
            right.push(*last);
            row = row
                .iter()
                .zip(row.iter().skip(1))
                .map(|(a, b)| mix(a, b, 0.5))
                .collect();
        }
        right.reverse();
        Some((Self::new(left)?, Self::new(right)?))
    }

    /// Whether every point of the piece is close to `p`.
    fn beside(&self, p: P) -> bool {
        self.low.0 >= p.0 - JOINT
            && self.low.1 >= p.1 - JOINT
            && self.high.0 <= p.0 + JOINT
            && self.high.1 <= p.1 + JOINT
    }
}

/// Whether two boxes are farther apart than the sketch tolerance.
fn clear(low: P, high: P, other_low: P, other_high: P) -> bool {
    low.0 > other_high.0 + EPS
        || other_low.0 > high.0 + EPS
        || low.1 > other_high.1 + EPS
        || other_low.1 > high.1 + EPS
}

/// The part of an ellipse around `center` with the half axes `x` and `y`, by its angles.
fn conic(center: P, x: P, y: P, from: f64, to: f64) -> Option<Vec<Piece>> {
    let sweep = to - from;
    if !(sweep > 0.0 && sweep <= TAU + 1e-9) {
        return None;
    }
    // At most a quarter turn each, so every weight is positive.
    let count = (1..=5_u32).find(|n| sweep <= f64::from(*n) * (FRAC_PI_2 + 1e-9))?;
    let step = sweep / f64::from(count);
    let weight = (step / 2.0).cos();
    let pole = |t: f64, w: f64| -> Pole {
        let (cos, sin) = (t.cos(), t.sin());
        [
            center.0 * w + x.0 * cos + y.0 * sin,
            center.1 * w + x.1 * cos + y.1 * sin,
            w,
        ]
    };
    (0..count)
        .map(|n| {
            let t = from + step * f64::from(n);
            let end = if n + 1 == count { to } else { t + step };
            Piece::new(vec![
                pole(t, 1.0),
                pole(t + step / 2.0, weight),
                pole(end, 1.0),
            ])
        })
        .collect()
}

/// The Bezier pieces of a spline, one for each of its spans.
fn spline(curve: &Value) -> Option<Vec<Piece>> {
    let curve: PcurveNurbs = serde_json::from_value(curve.clone()).ok()?;
    let degree = usize::try_from(curve.degree()).ok()?;
    if curve.periodic() || !(1..=MAX_DEGREE).contains(&degree) {
        return None;
    }
    let weights = curve.weights();
    let poles = curve
        .control_points()
        .iter()
        .enumerate()
        .map(|(index, point)| {
            let point = point.get();
            let weight = match &weights {
                Some(weights) => weights.get(index)?.get(),
                None => 1.0,
            };
            Some([point.u * weight, point.v * weight, weight])
        })
        .collect::<Option<Vec<Pole>>>()?;
    let knots = curve.knots().as_slice();
    // Pole `place` of the piece on span `k`: de Boor's scheme with the span's end in place of
    // the parameter in the last `place` rounds and the span's start before that.
    let pole = |k: usize, place: usize| -> Option<Pole> {
        let first = k.checked_sub(degree)?;
        let (low, high) = (*knots.get(k)?, *knots.get(k + 1)?);
        let mut row = poles.get(first..=k)?.to_vec();
        for round in 1..=degree {
            let at = if round + place <= degree { low } else { high };
            row = row
                .iter()
                .zip(row.iter().skip(1))
                .enumerate()
                .map(|(n, (a, b))| {
                    let from = *knots.get(first + n + round)?;
                    let to = *knots.get(first + n + degree + 1)?;
                    Some(mix(a, b, (at - from) / (to - from)))
                })
                .collect::<Option<Vec<_>>>()?;
        }
        row.first().copied()
    };
    let mut pieces = Vec::new();
    for k in degree..poles.len() {
        if knots.get(k + 1)? > knots.get(k)? {
            let row = (0..=degree)
                .map(|place| pole(k, place))
                .collect::<Option<Vec<_>>>()?;
            pieces.push(Piece::new(row)?);
        }
    }
    Some(pieces)
}

/// The curve of a sketch entity's row as connected pieces, in its own direction. `None` for a
/// curve this proof does not cover.
fn pieces(geometry: &Value) -> Option<Vec<Piece>> {
    let number = |key: &str| geometry.get(key).and_then(Value::as_f64);
    let point = |key: &str| {
        let value = geometry.get(key)?;
        Some((value.get("u")?.as_f64()?, value.get("v")?.as_f64()?))
    };
    let whole = match kind(geometry)? {
        "line" => {
            let ((a, b), (c, d)) = (point("start")?, point("end")?);
            vec![Piece::new(vec![[a, b, 1.0], [c, d, 1.0]])?]
        }
        shape @ ("circle" | "arc") => {
            let radius = number("radius").filter(|radius| *radius > EPS)?;
            let (from, to) = if shape == "circle" {
                (0.0, TAU)
            } else {
                let from = number("start_angle")?;
                (from, from + (number("end_angle")? - from).rem_euclid(TAU))
            };
            conic(point("center")?, (radius, 0.0), (0.0, radius), from, to)?
        }
        "ellipse" => {
            let (sin, cos) = number("major_angle")?.sin_cos();
            let (major, minor) = (number("major_radius")?, number("minor_radius")?);
            if !(major > EPS && minor > EPS) {
                return None;
            }
            let (from, to) = match geometry.get("bounds") {
                None => (0.0, TAU),
                Some(bounds) => (bounds.get(0)?.as_f64()?, bounds.get(1)?.as_f64()?),
            };
            conic(
                point("center")?,
                (major * cos, major * sin),
                (-minor * sin, minor * cos),
                from,
                to,
            )?
        }
        "nurbs" => spline(geometry.get("curve")?)?,
        _ => return None,
    };
    let mut out: Vec<Piece> = Vec::new();
    for piece in whole {
        if out.last().is_some_and(|last| !near(last.end, piece.start)) {
            return None;
        }
        // Divided once, a single cubic that runs through itself shows as two pieces that meet.
        if piece.poles.len() > 2 {
            let (left, right) = piece.halves()?;
            out.extend([left, right]);
        } else {
            out.push(piece);
        }
    }
    out.iter().any(|piece| piece.extent() > EPS).then_some(out)
}

/// One closed loop, its pieces in the order and direction the loop runs.
struct Ring {
    /// Each curve of the loop, and whether the loop runs it backwards.
    edges: Value,
    /// The text whose outline the loop belongs to, as a message names it.
    label: Option<String>,
    pieces: Vec<Piece>,
    low: P,
    high: P,
}

impl Ring {
    fn new(edges: Value, label: Option<String>, pieces: Vec<Piece>) -> Self {
        let mut low = (f64::INFINITY, f64::INFINITY);
        let mut high = (f64::NEG_INFINITY, f64::NEG_INFINITY);
        for piece in &pieces {
            low = (low.0.min(piece.low.0), low.1.min(piece.low.1));
            high = (high.0.max(piece.high.0), high.1.max(piece.high.1));
        }
        Self {
            edges,
            label,
            pieces,
            low,
            high,
        }
    }
}

/// What is left of the work one profile may cost.
struct Budget {
    pairs: usize,
    splits: usize,
}

/// Whether two pieces come closer than the sketch tolerance anywhere but beside an end they
/// share. `None` when the budget runs out.
fn meet(a: &Piece, b: &Piece, shared: &[P], budget: &mut Budget) -> Option<bool> {
    budget.pairs = budget.pairs.checked_sub(1)?;
    if clear(a.low, a.high, b.low, b.high) {
        return Some(false);
    }
    let mut open = vec![(a.clone(), b.clone())];
    while let Some((a, b)) = open.pop() {
        if clear(a.low, a.high, b.low, b.high)
            || shared.iter().any(|p| a.beside(*p) && b.beside(*p))
        {
            continue;
        }
        if a.extent().max(b.extent()) <= EPS {
            return Some(true);
        }
        budget.splits = budget.splits.checked_sub(1)?;
        if a.extent() >= b.extent() {
            let (left, right) = a.halves()?;
            open.push((left, b.clone()));
            open.push((right, b));
        } else {
            let (left, right) = b.halves()?;
            open.push((a.clone(), left));
            open.push((a, right));
        }
    }
    Some(false)
}

/// Prove that no loop meets itself or another one. `name` is the text a refusal names when
/// neither loop belongs to a text.
fn prove_apart(rings: &[Ring], name: &str, budget: &mut Budget) -> Result<(), String> {
    let unproved = |ring: &Ring| {
        format!(
            "whether a closed loop of {} stays clear of the other curves is not proved; this is not supported yet",
            ring.label.as_deref().unwrap_or(name)
        )
    };
    for (index, ring) in rings.iter().enumerate() {
        let last = ring.pieces.len().saturating_sub(1);
        for (i, a) in ring.pieces.iter().enumerate() {
            for (j, b) in ring.pieces.iter().enumerate().skip(i + 1) {
                let mut shared = Vec::new();
                if j == i + 1 {
                    shared.push(b.start);
                }
                if i == 0 && j == last {
                    shared.push(a.start);
                }
                if meet(a, b, &shared, budget).ok_or_else(|| unproved(ring))? {
                    return Err(match &ring.label {
                        Some(text) => format!(
                            "a loop of the outline of {text} touches or crosses itself; this is not supported yet"
                        ),
                        None => format!(
                            "a closed loop beside {name} touches or crosses itself; this is not supported yet"
                        ),
                    });
                }
            }
        }
        for other in rings.iter().skip(index + 1) {
            if clear(ring.low, ring.high, other.low, other.high) {
                continue;
            }
            for a in &ring.pieces {
                for b in &other.pieces {
                    if !meet(a, b, &[], budget).ok_or_else(|| unproved(ring))? {
                        continue;
                    }
                    return Err(match ring.label.as_ref().or(other.label.as_ref()) {
                        Some(text) => format!(
                            "a loop of the outline of {text} touches or crosses another closed loop of the sketch; this is not supported yet"
                        ),
                        None => format!(
                            "two closed loops beside {name} touch or cross; this is not supported yet"
                        ),
                    });
                }
            }
        }
    }
    Ok(())
}

/// Whether `p`, which is not on the loop, is inside it: how often the loop turns around it.
fn surrounds(ring: &Ring, p: P, budget: &mut Budget) -> Option<bool> {
    if p.0 < ring.low.0 || p.0 > ring.high.0 || p.1 < ring.low.1 || p.1 > ring.high.1 {
        return Some(false);
    }
    let mut turns = 0.0;
    let mut open = ring.pieces.clone();
    while let Some(piece) = open.pop() {
        let outside =
            p.0 < piece.low.0 || p.0 > piece.high.0 || p.1 < piece.low.1 || p.1 > piece.high.1;
        // Seen from outside its box, a piece turns by less than half a turn, as its chord does.
        if outside || piece.poles.len() == 2 {
            let a = (piece.start.0 - p.0, piece.start.1 - p.1);
            let b = (piece.end.0 - p.0, piece.end.1 - p.1);
            turns += (a.0 * b.1 - a.1 * b.0).atan2(a.0 * b.0 + a.1 * b.1) / TAU;
        } else {
            budget.splits = budget.splits.checked_sub(1)?;
            let (left, right) = piece.halves()?;
            open.extend([left, right]);
        }
    }
    let whole = turns.round();
    ((turns - whole).abs() <= 1e-3 && whole.abs() <= 1.0).then_some(whole != 0.0)
}

/// Each loop with material inside, and the loops that are its holes.
fn nest(rings: &[Ring], budget: &mut Budget) -> Option<Vec<(usize, Vec<usize>)>> {
    let around = rings
        .iter()
        .enumerate()
        .map(|(index, ring)| {
            // No loops meet, so one point settles a pair.
            let p = ring.pieces.first()?.start;
            let mut containing = BTreeSet::new();
            for (other, candidate) in rings.iter().enumerate() {
                if other != index && surrounds(candidate, p, budget)? {
                    containing.insert(other);
                }
            }
            Some(containing)
        })
        .collect::<Option<Vec<_>>>()?;
    Some(
        around
            .iter()
            .enumerate()
            .filter(|(_, containing)| containing.len().is_multiple_of(2))
            .map(|(index, containing)| {
                let holes = around
                    .iter()
                    .enumerate()
                    .filter(|(_, other)| {
                        other.len() == containing.len() + 1 && other.contains(&index)
                    })
                    .map(|(hole, _)| hole)
                    .collect();
                (index, holes)
            })
            .collect(),
    )
}

/// The loop and the segment that a role's `:<loop>:<segment>` states.
fn place(role: &str) -> Option<(usize, usize)> {
    let number = |digits: &str| {
        digits
            .bytes()
            .all(|byte| byte.is_ascii_digit())
            .then(|| digits.parse().ok())
            .flatten()
    };
    let (ring, segment) = role.strip_prefix(':')?.split_once(':')?;
    Some((number(ring)?, number(segment)?))
}

/// The texts an entity states it outlines, each with its place in the outline.
fn outline_roles(entity: &Value) -> Vec<(&str, Option<(usize, usize)>)> {
    rows(entity, "roles")
        .filter_map(|row| {
            let role = row
                .get("role")
                .filter(|role| kind(role) == Some("native"))?;
            let place = place(payload(role).as_str()?.strip_prefix(OUTLINE)?);
            Some((text(row, "of").unwrap_or_default(), place))
        })
        .collect()
}

fn form(entity: &Value) -> &str {
    entity.get("definition").map_or("unstated", form_name)
}

fn is_outline(entity: &Value) -> bool {
    form(entity) == OUTLINE || !outline_roles(entity).is_empty()
}

fn is_text(entity: &Value) -> bool {
    matches!(form(entity), "text" | "sldprt:text")
}

/// How a message names a text: by its words, or by its id when they are not stated.
fn text_label(entity: &Value) -> String {
    let stated = entity
        .pointer("/definition/value/form/value/text/content")
        .or_else(|| entity.pointer("/native_options/sldprt:text_content/value/value"))
        .and_then(Value::as_str);
    match stated {
        Some(words) => {
            let mut short: String = words.chars().take(40).collect();
            if words.chars().nth(40).is_some() {
                short.push_str("...");
            }
            format!("the text {short:?}")
        }
        None => format!("the text {}", text(entity, "id").unwrap_or("without an id")),
    }
}

/// The closed loops of a sketch that holds text outlines.
pub(super) struct TextProfile {
    /// Each loop's curves, and whether the loop is a hole.
    pub(super) rings: Vec<(Value, bool)>,
    /// Each region's outer loop and its holes, as positions in `rings`.
    pub(super) regions: Vec<(usize, Vec<usize>)>,
}

impl<'a> Sketches<'a> {
    /// The texts of a sketch whose outline the sketch holds as curves. The curves stand for
    /// the text, so the text itself is not written a second time.
    pub(super) fn outlined_texts(&self, sketch: &str) -> BTreeMap<&'a str, String> {
        let mut texts = BTreeMap::new();
        for entity in self.entities.get(sketch).into_iter().flatten() {
            for (of, _) in outline_roles(entity) {
                let Some((id, Some(owner))) = self.entity_by_id.get_key_value(of) else {
                    continue;
                };
                if text(owner, "sketch") == Some(sketch) && is_text(owner) {
                    texts.entry(*id).or_insert_with(|| text_label(owner));
                }
            }
        }
        texts
    }

    /// Every closed loop of a sketch that holds text outlines, or why its whole profile is not
    /// known. `None` for a sketch without a text outline.
    pub(super) fn text_profile(&self, sketch: &str) -> Option<Result<TextProfile, String>> {
        let solid: Vec<&Value> = self
            .entities
            .get(sketch)?
            .iter()
            .copied()
            .filter(|entity| entity.get("construction").and_then(Value::as_bool) != Some(true))
            .collect();
        solid
            .iter()
            .any(|entity| is_outline(entity))
            .then(|| self.prove_text_profile(sketch, &solid))
    }

    fn prove_text_profile(&self, sketch: &str, solid: &[&Value]) -> Result<TextProfile, String> {
        if solid.len() > MAX_CURVES {
            return Err(format!(
                "its sketch holds text outlines and more than {MAX_CURVES} curves; this is not supported yet"
            ));
        }
        type Loops<'v> = BTreeMap<usize, BTreeMap<usize, &'v Value>>;
        let mut texts: BTreeMap<&str, (String, Loops<'_>)> = BTreeMap::new();
        for entity in solid.iter().filter(|entity| is_outline(entity)) {
            let roles = outline_roles(entity);
            let [(of, place)] = roles.as_slice() else {
                return Err("a curve of a text outline does not name one text".into());
            };
            let owner = self
                .entity_by_id
                .get(*of)
                .copied()
                .flatten()
                .filter(|owner| text(owner, "sketch") == Some(sketch) && is_text(owner))
                .ok_or("a curve of a text outline names no text of its sketch")?;
            let (label, loops) = texts
                .entry(*of)
                .or_insert_with(|| (text_label(owner), BTreeMap::new()));
            let (ring, segment) = place.ok_or_else(|| {
                format!("a curve of the outline of {label} has no loop and segment number")
            })?;
            if loops
                .entry(ring)
                .or_default()
                .insert(segment, entity)
                .is_some()
            {
                return Err(format!(
                    "two curves of the outline of {label} state segment {segment} of loop {ring}"
                ));
            }
        }
        let mut rings = Vec::new();
        for (label, loops) in texts.values() {
            for (expected, (ring, segments)) in loops.iter().enumerate() {
                if *ring != expected {
                    return Err(format!("the outline of {label} has no loop {expected}"));
                }
                rings.push(outline_ring(sketch, label, *ring, segments)?);
            }
        }
        let name = texts
            .values()
            .next()
            .map(|(label, _)| label.clone())
            .unwrap_or_default();
        let mut others = Vec::new();
        for entity in solid.iter().filter(|entity| !is_outline(entity)) {
            let id = text(entity, "id").ok_or("a sketch entity has no id")?;
            if is_text(entity) {
                if texts.contains_key(id) {
                    continue;
                }
                return Err(format!(
                    "the sketch contains {}, whose outline is not read yet",
                    text_label(entity)
                ));
            }
            let row =
                entity_row(entity, sketch)?.ok_or("a boundary curve has no solved geometry")?;
            let geometry = row.get("geometry").unwrap_or(&Value::Null);
            // Points bound no region.
            if kind(geometry) != Some("point") {
                let curve = pieces(geometry).ok_or_else(|| {
                    format!(
                        "the {} curve {id} beside {name} is not supported yet",
                        kind(geometry).unwrap_or("unstated")
                    )
                })?;
                others.push((id, curve));
            }
        }
        rings.extend(other_rings(others, &name)?);
        let mut budget = Budget {
            pairs: MAX_PAIRS,
            splits: MAX_SPLITS,
        };
        prove_apart(&rings, &name, &mut budget)?;
        let regions = nest(&rings, &mut budget).ok_or_else(|| {
            format!(
                "which loops of {name} lie inside others is not proved; this is not supported yet"
            )
        })?;
        let holes: BTreeSet<usize> = regions
            .iter()
            .flat_map(|(_, holes)| holes.clone())
            .collect();
        Ok(TextProfile {
            rings: rings
                .into_iter()
                .enumerate()
                .map(|(index, ring)| (ring.edges, holes.contains(&index)))
                .collect(),
            regions,
        })
    }
}

/// One loop of a text's outline: its segments in stated order, each starting where the one
/// before it ends.
fn outline_ring(
    sketch: &str,
    label: &str,
    ring: usize,
    segments: &BTreeMap<usize, &Value>,
) -> Result<Ring, String> {
    let mut edges = Vec::new();
    let mut run: Vec<Piece> = Vec::new();
    let open = || format!("loop {ring} of the outline of {label} does not close");
    for (expected, (segment, entity)) in segments.iter().enumerate() {
        if *segment != expected {
            return Err(format!(
                "loop {ring} of the outline of {label} has no segment {expected}"
            ));
        }
        let curve = entity_row(entity, sketch)?
            .as_ref()
            .and_then(|row| row.get("geometry"))
            .and_then(pieces)
            .ok_or_else(|| {
                format!(
                    "segment {segment} of loop {ring} of the outline of {label} is no readable line or spline"
                )
            })?;
        if let (Some(last), Some(first)) = (run.last(), curve.first()) {
            if !near(last.end, first.start) {
                return Err(open());
            }
        }
        run.extend(curve);
        edges.push(json!({"entity": entity.get("id"), "reversed": false}));
    }
    match (run.first(), run.last()) {
        (Some(first), Some(last)) if near(first.start, last.end) => {
            Ok(Ring::new(json!(edges), Some(label.to_owned()), run))
        }
        _ => Err(open()),
    }
}

/// The closed loops the curves beside a text form. Every end must meet exactly one other end.
fn other_rings(curves: Vec<(&str, Vec<Piece>)>, name: &str) -> Result<Vec<Ring>, String> {
    let uses = curves
        .iter()
        .filter_map(|(id, run)| Some((json!({"entity": id}), run.first()?.start, run.last()?.end)))
        .collect::<Vec<_>>();
    let refusal =
        || format!("the curves beside {name} do not form closed loops; this is not supported yet");
    let chains = fragments::chains(&uses).ok_or_else(refusal)?;
    chains
        .into_iter()
        .map(|steps| {
            let mut edges = Vec::new();
            let mut run = Vec::new();
            for (index, back) in steps {
                let (id, curve) = curves.get(index).ok_or_else(refusal)?;
                edges.push(json!({"entity": id, "reversed": back}));
                if back {
                    run.extend(curve.iter().rev().cloned().map(Piece::turned));
                } else {
                    run.extend(curve.iter().cloned());
                }
            }
            Ok(Ring::new(json!(edges), None, run))
        })
        .collect()
}

#[cfg(test)]
#[path = "text_outline_tests.rs"]
mod tests;
