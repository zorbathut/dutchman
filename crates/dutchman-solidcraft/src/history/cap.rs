//! Proof that an extrude swept the region the source swept.
//!
//! The mapper knows the loops it selects. CADIR gives no face-to-feature link for the final
//! model, so the evidence is only taken where it cannot be confused with another feature's:
//! the extrude is the only feature that builds geometry, and so the final model's planar faces
//! at the extrude's far end, facing outward, are its end cap. The cap's area then has to equal
//! the selected region's area.

use serde_json::Value;

use super::sketch::{cross, dot, unit, v3, P2, V3};
use super::Context;

#[path = "cap_state.rs"]
mod state;

/// Feature-local geometry is immutable across profile trials in this conversion.
#[derive(Default)]
pub(super) struct Results(
    std::cell::RefCell<std::collections::BTreeMap<String, Option<std::rc::Rc<Value>>>>,
);

/// Points per full turn when a circular edge is followed as a polygon.
const TURN: usize = 256;
/// How far (mm) a face's plane may be from the extrude's end plane.
const PLANE: f64 = crate::tolerances::CAP_PLANE_MM;

/// How the reason starts when the end cap shows that another region was swept.
pub(super) const MISMATCH: &str = "its profile region doesn't match the source";

/// The sketch frame and the far end of the sweep, all in model space.
#[derive(Clone, Copy)]
pub(super) struct End {
    pub(super) origin: V3,
    pub(super) normal: V3,
    pub(super) x: V3,
    pub(super) y: V3,
    /// Distance from the sketch plane to the end plane, along the sketch normal.
    pub(super) height: f64,
    /// `1.0` when the sweep runs along the sketch normal, `-1.0` against it.
    pub(super) travel: f64,
}

/// Whether the source proves the selected region: `Ok(true)` when the end cap's area matches,
/// `Ok(false)` when there is no usable evidence, and the reason when it does not match.
pub(super) fn check(profile: Option<&Value>, ctx: &Context, end: &End) -> Result<bool, String> {
    let Some(swept) = super::profile::swept_area(profile, ctx) else {
        return Ok(false);
    };
    let Some(cap) = cap_area(ctx, end) else {
        return Ok(false);
    };
    if (swept - cap).abs()
        > crate::tolerances::CAP_AREA
            .0
            .max(crate::tolerances::CAP_AREA.1 * cap)
    {
        return Err(format!(
            "{MISMATCH} (swept {swept:.1} mm², the source {cap:.1} mm²)"
        ));
    }
    Ok(true)
}

/// A fresh planar cap in this feature's own stored body, never a later/final body.
/// Area agreement distinguishes the swept cap from an unrelated planar face. The
/// caller still requires the input carrier and a positive source-result replay.
pub(super) fn stored_axial_cap(
    feature: &Value,
    ctx: &Context,
    profile: Option<&Value>,
    end: &End,
    rims: [f64; 2],
) -> Option<f64> {
    let id = feature.get("id")?.as_str()?;
    let swept = super::profile::swept_area(profile, ctx)?;
    let states = ctx.arena("history_bodies");
    if states.len() > 10_000 {
        return None;
    }
    let mut states = states
        .iter()
        .filter(|s| s.get("produced_by").and_then(Value::as_str) == Some(id));
    let state = states.next()?;
    if states.next().is_some() {
        return None;
    }
    let topology = state.get("topology")?;
    if topology
        .as_object()?
        .values()
        .any(|rows| rows.as_array().is_some_and(|rows| rows.len() > 100_000))
    {
        return None;
    }
    let faces = topology.get("faces")?.as_array()?;
    if faces.len() > 4096 {
        return None;
    }
    let stored = Context::new(ctx.model).with_geometry(topology);
    let inputs = ctx.arena("feature_input_topologies");
    if inputs.len() > 10_000 {
        return None;
    }
    let mut inputs = inputs
        .iter()
        .filter(|s| s.get("input_of") == feature.get("id"));
    let input = inputs.next()?;
    if inputs.next().is_some() {
        return None;
    }
    let old = input.get("faces")?.as_array()?;
    if old.len() > 10_000 {
        return None;
    }
    let mut matched = None;
    for face in faces {
        if old.contains(face.get("id")?) {
            continue;
        }
        let surface = stored.row("surfaces", face.get("surface")?.as_str()?)?;
        let geometry = surface.pointer("/geometry/value")?;
        if geometry.get("kind")?.as_str()? != "plane" {
            continue;
        }
        let normal = v3(geometry.get("normal")).and_then(unit)?;
        if dot(normal, end.normal).abs() < 1.0 - 1e-9 {
            continue;
        }
        let height = dot(sub(v3(geometry.get("origin"))?, end.origin), end.normal);
        if (height - end.height) * end.travel <= PLANE {
            continue;
        }
        let near = (height - rims[0]).abs() <= PLANE;
        let far = (height - rims[1]).abs() <= PLANE;
        if near == far {
            continue;
        }
        let area = face_area(&stored, face, end)?;
        if (swept - area).abs()
            > crate::tolerances::CAP_AREA
                .0
                .max(crate::tolerances::CAP_AREA.1 * area)
        {
            continue;
        }
        if matched.is_some() {
            return None;
        }
        matched = Some(if near { rims[0] } else { rims[1] });
    }
    matched
}

/// Use final geometry only for the sole builder or a provably untouched new body.
pub(super) fn feature_exact(
    feature: &Value,
    profile: Option<&Value>,
    ctx: &Context,
    end: &End,
) -> Option<bool> {
    let sole_solid = match ctx.arena("bodies") {
        [body] => body.get("kind").and_then(Value::as_str) == Some("solid"),
        _ => false,
    };
    if ctx.sole_builder && sole_solid {
        return exact(profile, ctx, end);
    }
    let id = feature.get("id")?.as_str()?;
    let cached = ctx.cap_results.0.borrow().get(id).cloned();
    let geometry = if let Some(cached) = cached {
        cached?
    } else {
        let geometry = unchanged_geometry(feature, ctx);
        ctx.cap_results
            .0
            .borrow_mut()
            .insert(id.to_owned(), geometry.clone());
        geometry?
    };
    exact(
        profile,
        &Context::new(ctx.model).with_geometry(&geometry),
        end,
    )
}

fn unchanged_geometry(feature: &Value, ctx: &Context) -> Option<std::rc::Rc<Value>> {
    let ids = state::unchanged_result_bodies(ctx.model, ctx.design, feature, ctx.geometry)?;
    let [id] = ids.as_slice() else { return None };
    let body = ctx.row("bodies", id)?;
    if body.get("kind").and_then(Value::as_str) != Some("solid")
        || body.get("transform").is_some_and(|value| !value.is_null())
    {
        return None;
    }
    let selected =
        dutchman_core::with_bodies(ctx.source?, &[id.as_str()], "Profile result".to_owned())
            .ok()?;
    serde_json::to_value(&selected.ir.geometry)
        .ok()
        .map(std::rc::Rc::new)
}

/// Exact boundary evidence is deliberately limited to one closed straight-sided loop.
/// Equal area or centroid alone never establishes an inferred selection.
pub(super) fn exact(profile: Option<&Value>, ctx: &Context, end: &End) -> Option<bool> {
    if ctx.arena("faces").len() > 4096
        || ctx.arena("bodies").len() > 4096
        || ctx
            .arena("bodies")
            .iter()
            .any(|body| body.get("transform").is_some_and(|value| !value.is_null()))
    {
        return None;
    }
    let ring = profile_ring(profile?, ctx)?;
    let outward = end.normal.map(|c| c * end.travel);
    let mut caps = Vec::new();
    for face in ctx.arena("faces") {
        let surface = ctx.row("surfaces", face.get("surface")?.as_str()?)?;
        let geometry = surface.pointer("/geometry/value")?;
        if geometry.get("kind")?.as_str()? != "plane" {
            continue;
        }
        let normal = unit(v3(geometry.get("normal"))?)?;
        let origin = v3(geometry.get("origin"))?;
        let sign = if face.get("sense").and_then(Value::as_str) == Some("reversed") {
            -1.0
        } else {
            1.0
        };
        if dot(normal, outward) * sign < 1.0 - 1e-6
            || (dot(sub(origin, end.origin), end.normal) - end.height).abs() > PLANE
        {
            continue;
        }
        let loops = face_loops(face);
        let [id] = loops.as_slice() else { return None };
        let lp = ctx.row("loops", id)?;
        let coedges = lp.pointer("/boundary/coedges")?.as_array()?;
        if !(3..=4096).contains(&coedges.len()) {
            return None;
        }
        let mut first = None;
        let mut previous = None;
        for id in coedges {
            let coedge = ctx.row("coedges", id.as_str()?)?;
            let edge = ctx.row("edges", coedge.get("edge")?.as_str()?)?;
            let curve = ctx.row("curves", edge.pointer("/carrier/curve")?.as_str()?)?;
            if curve.pointer("/geometry/value/kind")?.as_str()? != "line" {
                return None;
            }
            let points = edge_points(ctx, edge)?;
            let (mut start, mut finish) = (*points.first()?, *points.last()?);
            if coedge.get("sense").and_then(Value::as_str) == Some("reversed") {
                std::mem::swap(&mut start, &mut finish);
            }
            if previous.is_some_and(|previous| !close(previous, start)) {
                return None;
            }
            first.get_or_insert(start);
            previous = Some(finish);
        }
        if !previous
            .zip(first)
            .is_some_and(|(last, first)| close(last, first))
        {
            return None;
        }
        if !caps.is_empty() {
            return None;
        }
        caps.push(loop_ring(ctx, lp, end)?);
    }
    let [cap] = caps.as_slice() else { return None };
    Some(same_ring(&ring, cap))
}

fn close(a: V3, b: V3) -> bool {
    let distance_squared = dot(sub(a, b), sub(a, b));
    distance_squared.is_finite() && distance_squared <= PLANE * PLANE
}

fn profile_ring(profile: &Value, ctx: &Context) -> Option<Vec<P2>> {
    let profile = super::profile::planar(profile);
    let value = profile.get("value")?;
    let (sketch, index) = match profile.get("kind")?.as_str()? {
        "sketch" => {
            let sketch = value.as_str()?;
            let count = match ctx.row("sketches", sketch)?.get("profiles") {
                None | Some(Value::Null) => 0,
                Some(Value::Array(profiles)) => profiles.len(),
                _ => return None,
            };
            match count {
                0 => return entity_ring(ctx, sketch, None),
                1 => {}
                _ => return None,
            }
            (sketch, serde_json::json!(0))
        }
        "sketch_profiles" => {
            let indices = value.get("profiles")?.as_array()?;
            let [index] = indices.as_slice() else {
                return None;
            };
            (value.get("sketch")?.as_str()?, index.clone())
        }
        "sketch_entities" => {
            return entity_ring(
                ctx,
                value.get("sketch")?.as_str()?,
                Some(value.get("entities")?.as_array()?),
            );
        }
        _ => return None,
    };
    let members = super::profile::source_members(ctx, sketch, &index).ok()?;
    if !(3..=4096).contains(&members.len()) {
        return None;
    }
    let entities = super::profile::sketch_entities(ctx, sketch);
    for member in members {
        let id = member.get("entity")?.as_str()?;
        let entity = entities
            .iter()
            .find(|entity| entity.get("id").and_then(Value::as_str) == Some(id))?;
        if entity.pointer("/geometry/kind")?.as_str()? != "line" {
            return None;
        }
    }
    let ring = super::crossing::loop_ring(members, &entities)?;
    if super::crossing::crossed_loop(members, &entities) {
        return None;
    }
    Some(ring)
}

/// A whole linear carrier or explicit curve selection, using the same bounded
/// ring reconstruction as today's inferred-profile candidates. No stored loop is invented.
fn entity_ring(ctx: &Context, sketch: &str, selected: Option<&[Value]>) -> Option<Vec<P2>> {
    let entities = super::profile::sketch_entities(ctx, sketch);
    if entities.len() > 4096 {
        return None;
    }
    let active: Vec<_> = entities
        .iter()
        .copied()
        .filter(|entity| entity.get("construction").and_then(Value::as_bool) != Some(true))
        .collect();
    let picked = if let Some(ids) = selected {
        if !(3..=4096).contains(&ids.len()) {
            return None;
        }
        ids.iter()
            .map(|id| {
                active
                    .iter()
                    .copied()
                    .find(|entity| entity.get("id") == Some(id))
            })
            .collect::<Option<Vec<_>>>()?
    } else {
        active
    };
    if !(3..=4096).contains(&picked.len()) {
        return None;
    }
    let lines = picked
        .iter()
        .map(|entity| {
            let geometry = entity.get("geometry")?;
            if geometry.get("kind")?.as_str()? != "line" {
                return None;
            }
            Some((
                super::sketch::p2(geometry.get("start"))?,
                super::sketch::p2(geometry.get("end"))?,
            ))
        })
        .collect::<Option<Vec<_>>>()?;
    super::crossing::line_ring(&lines)
}

fn same_ring(a: &[P2], b: &[P2]) -> bool {
    if a.len() != b.len() || a.len() < 3 || a.len() > 4096 {
        return false;
    }
    (0..b.len()).any(|start| {
        [false, true].into_iter().any(|reverse| {
            a.iter().enumerate().all(|(offset, point)| {
                let index = if reverse {
                    (start + b.len() - offset) % b.len()
                } else {
                    (start + offset) % b.len()
                };
                b.get(index).is_some_and(|other| {
                    point
                        .iter()
                        .zip(other)
                        .all(|(x, y)| x.is_finite() && y.is_finite() && (x - y).abs() <= PLANE)
                })
            })
        })
    })
}

/// The area of the final model's outward faces on the end plane, or `None` when there is none
/// or one cannot be measured.
fn cap_area(ctx: &Context, end: &End) -> Option<f64> {
    let outward = end.normal.map(|c| c * end.travel);
    let mut total = 0.0;
    let mut found = false;
    for face in ctx.arena("faces") {
        let Some(surface) = face
            .get("surface")
            .and_then(Value::as_str)
            .and_then(|id| ctx.row("surfaces", id))
        else {
            continue;
        };
        let geometry = surface.pointer("/geometry/value")?;
        if geometry.get("kind").and_then(Value::as_str) != Some("plane") {
            continue;
        }
        let (Some(normal), Some(origin)) = (
            v3(geometry.get("normal")).and_then(unit),
            v3(geometry.get("origin")),
        ) else {
            continue;
        };
        let sign = if face.get("sense").and_then(Value::as_str) == Some("reversed") {
            -1.0
        } else {
            1.0
        };
        let facing = dot(normal, outward) * sign;
        let height = dot(sub(origin, end.origin), end.normal);
        if facing < 1.0 - 1e-6 || (height - end.height).abs() > PLANE {
            continue;
        }
        total += face_area(ctx, face, end)?;
        found = true;
    }
    found.then_some(total)
}

/// A planar face's area: its largest loop less the others.
fn face_area(ctx: &Context, face: &Value, end: &End) -> Option<f64> {
    let mut areas = Vec::new();
    for id in face_loops(face) {
        let ring = loop_ring(ctx, ctx.row("loops", id)?, end)?;
        areas.push(super::crossing::ring_area(&ring));
    }
    let largest = areas.iter().copied().max_by(f64::total_cmp)?;
    Some(largest - (areas.iter().sum::<f64>() - largest))
}

/// The ids of a face's loops, its outer one first.
pub(super) fn face_loops(face: &Value) -> Vec<&str> {
    let Some(loops) = face.get("loops") else {
        return Vec::new();
    };
    let mut ids: Vec<&str> = Vec::new();
    if let Some(outer) = loops.get("outer").and_then(Value::as_str) {
        ids.push(outer);
    }
    for key in ["inner", "loops"] {
        ids.extend(
            loops
                .get(key)
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_str),
        );
    }
    ids
}

/// A loop followed as a polygon in the sketch's plane coordinates.
fn loop_ring(ctx: &Context, lp: &Value, end: &End) -> Option<Vec<P2>> {
    let mut ring: Vec<P2> = Vec::new();
    for coedge in lp.pointer("/boundary/coedges")?.as_array()? {
        let coedge = ctx.row("coedges", coedge.as_str()?)?;
        let edge = ctx.row("edges", coedge.get("edge")?.as_str()?)?;
        let reversed = coedge.get("sense").and_then(Value::as_str) == Some("reversed");
        let mut points = edge_points(ctx, edge)?;
        if reversed {
            points.reverse();
        }
        points.pop();
        ring.extend(points.into_iter().map(|p| {
            let d = sub(p, end.origin);
            [dot(d, end.x), dot(d, end.y)]
        }));
    }
    (ring.len() >= 3).then_some(ring)
}

/// Points along an edge from its start to its end, both included.
pub(super) fn edge_points(ctx: &Context, edge: &Value) -> Option<Vec<V3>> {
    let vertex = |key: &str| -> Option<V3> {
        let point = ctx.row(
            "points",
            ctx.row("vertices", edge.get("ends")?.get(key)?.as_str()?)?
                .get("point")?
                .as_str()?,
        )?;
        v3(point.get("position"))
    };
    let (start, finish) = (vertex("start")?, vertex("end")?);
    let curve = ctx.row("curves", edge.pointer("/carrier/curve")?.as_str()?)?;
    let geometry = curve.pointer("/geometry/value")?;
    match geometry.get("kind")?.as_str()? {
        "line" => Some(vec![start, finish]),
        "circle" => {
            let center = v3(geometry.get("center"))?;
            let axis = v3(geometry.get("axis")).and_then(unit)?;
            let reference = v3(geometry.get("ref_direction")).and_then(unit)?;
            let side = cross(axis, reference);
            let radius = geometry.get("radius")?.as_f64()?;
            let angle = |p: V3| {
                let d = sub(p, center);
                dot(d, side).atan2(dot(d, reference))
            };
            let from = angle(start);
            let mut sweep = (angle(finish) - from).rem_euclid(std::f64::consts::TAU);
            if sweep < 1e-9 {
                sweep = std::f64::consts::TAU;
            }
            let steps = ((TURN as f64 * sweep / std::f64::consts::TAU).ceil() as usize).max(2);
            let mut points: Vec<V3> = (0..=steps)
                .map(|i| {
                    let a = from + sweep * i as f64 / steps as f64;
                    let mut point = center;
                    for ((coordinate, r), s) in point.iter_mut().zip(reference).zip(side) {
                        *coordinate += radius * (a.cos() * r + a.sin() * s);
                    }
                    point
                })
                .collect();
            // The stored ends are exact.
            *points.first_mut()? = start;
            *points.last_mut()? = finish;
            Some(points)
        }
        _ => None,
    }
}

fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

#[cfg(test)]
mod exact_tests {
    use super::{exact, feature_exact, profile_ring, same_ring, End};
    use crate::history::Context;
    use serde_json::{json, Value};

    fn fixture() -> Value {
        let points = [[0.0, 0.0], [3.0, 0.0], [3.0, 3.0], [0.0, 3.0]];
        let mut model = json!({
            "sketches":[{"id":"sketch","profiles":[[]]}],
            "sketch_entities":[], "points":[], "vertices":[],
            "edges":[], "curves":[], "coedges":[],
            "surfaces":[{"id":"plane","geometry":{"value":{
                "kind":"plane","normal":{"x":0.0,"y":0.0,"z":1.0},"origin":{"x":0.0,"y":0.0,"z":4.0}
            }}}],
            "faces":[{"id":"cap","surface":"plane","sense":"forward",
                "loops":{"kind":"classified","outer":"loop","inner":[]}}],
            "loops":[{"id":"loop","boundary":{"coedges":[]}}]
        });
        for (i, start) in points.into_iter().enumerate() {
            let end = points[(i + 1) % points.len()];
            let entity = format!("entity{i}");
            let entities = model["sketch_entities"].as_array_mut().unwrap();
            entities.push(json!({
                "id":entity,"sketch":"sketch","geometry":{"kind":"line",
                    "start":{"u":start[0],"v":start[1]},"end":{"u":end[0],"v":end[1]}}
            }));
            let members = model["sketches"][0]["profiles"][0].as_array_mut().unwrap();
            members.push(json!({"entity":entity,"reversed":false}));
            let positions = model["points"].as_array_mut().unwrap();
            positions.push(json!({
                "id":format!("p{i}"),"position":{"x":start[0],"y":start[1],"z":4.0}
            }));
            let vertices = model["vertices"].as_array_mut().unwrap();
            vertices.push(json!({
                "id":format!("v{i}"),"point":format!("p{i}")
            }));
            let edges = model["edges"].as_array_mut().unwrap();
            edges.push(json!({
                "id":format!("e{i}"),"ends":{"start":format!("v{i}"),"end":format!("v{}",(i+1)%4)},
                "carrier":{"curve":format!("c{i}")}
            }));
            let curves = model["curves"].as_array_mut().unwrap();
            curves.push(json!({
                "id":format!("c{i}"),"geometry":{"value":{"kind":"line"}}
            }));
            let coedges = model["coedges"].as_array_mut().unwrap();
            coedges.push(json!({
                "id":format!("ce{i}"),"edge":format!("e{i}"),"sense":"forward"
            }));
            model["loops"][0]["boundary"]["coedges"]
                .as_array_mut()
                .unwrap()
                .push(json!(format!("ce{i}")));
        }
        model
    }

    fn check(model: &Value) -> Option<bool> {
        exact(
            Some(&json!({"kind":"sketch","value":"sketch"})),
            &Context::testing(model),
            &End {
                origin: [0.0; 3],
                normal: [0.0, 0.0, 1.0],
                x: [1.0, 0.0, 0.0],
                y: [0.0, 1.0, 0.0],
                height: 4.0,
                travel: 1.0,
            },
        )
    }

    #[test]
    fn inferred_profile_cap_refuses_ambiguous_curved_missing_and_oversized_evidence() {
        let model = fixture();
        assert_eq!(check(&model), Some(true));
        let mut changed = model.clone();
        let faces = changed["faces"].as_array_mut().unwrap();
        faces.push(model["faces"][0].clone());
        assert_eq!(check(&changed), None);
        let mut changed = model.clone();
        changed["faces"][0]["loops"]["inner"] = json!(["hole"]);
        assert_eq!(check(&changed), None);
        let mut changed = model.clone();
        changed["curves"][0]["geometry"]["value"]["kind"] = json!("circle");
        assert_eq!(check(&changed), None);
        let mut changed = model.clone();
        changed["edges"][0]["ends"]["end"] = json!("v2");
        assert_eq!(check(&changed), None);
        let mut changed = model.clone();
        changed["sketch_entities"][0]["geometry"]["kind"] = json!("arc");
        assert_eq!(check(&changed), None);
        let mut changed = model.clone();
        changed["faces"][0]["sense"] = json!("reversed");
        assert_eq!(check(&changed), None);
        let mut changed = model.clone();
        changed["bodies"] = json!([{"id":"body","transform":{}}]);
        assert_eq!(check(&changed), None);
        let mut changed = model.clone();
        changed["surfaces"][0]["geometry"]["value"]["origin"] = json!({"x":0.0,"y":0.0,"z":7.0});
        assert_eq!(check(&changed), None);
        let mut changed = model.clone();
        let repeated = model["sketches"][0]["profiles"][0][0].clone();
        changed["sketches"][0]["profiles"][0] = json!(vec![repeated; 4097]);
        assert_eq!(check(&changed), None);
        let mut changed = model.clone();
        changed["loops"][0]["boundary"]["coedges"] = json!(vec![json!("ce0"); 4097]);
        assert_eq!(check(&changed), None);
        let mut changed = model.clone();
        changed["sketches"][0]["profiles"]
            .as_array_mut()
            .unwrap()
            .push(model["sketches"][0]["profiles"][0].clone());
        assert_eq!(check(&changed), None);
        let mut changed = model.clone();
        changed["points"][0]["position"] = json!({"x":1.0,"y":0.0,"z":4.0});
        assert_eq!(check(&changed), Some(false));
    }

    #[test]
    fn inferred_profile_boundary_equality_checks_position_shape_orientation_and_tolerance() {
        let square = [[0.0, 0.0], [8.0, 0.0], [8.0, 8.0], [0.0, 8.0]];
        let reversed = [[8.0, 8.0], [8.0, 0.0], [0.0, 0.0], [0.0, 8.0]];
        assert!(same_ring(&square, &reversed));
        let translated = square.map(|[x, y]| [x + 2.0, y]);
        assert!(!same_ring(&square, &translated));
        // Same area and centroid, different boundary.
        let rectangle = [[-4.0, 2.0], [12.0, 2.0], [12.0, 6.0], [-4.0, 6.0]];
        assert!(!same_ring(&square, &rectangle));
        assert!(same_ring(&square, &square.map(|[x, y]| [x + 1e-6, y])));
        assert!(!same_ring(&square, &square.map(|[x, y]| [x + 1e-3, y])));
        assert!(!same_ring(&square, &square.map(|[_, y]| [f64::NAN, y])));
    }

    #[test]
    fn inferred_profile_current_carriers_require_a_single_closed_linear_ring() {
        let mut model = fixture();
        model["sketches"][0]["profiles"] = json!([]);
        assert_eq!(check(&model), Some(true));
        model["sketches"][0]
            .as_object_mut()
            .unwrap()
            .remove("profiles");
        assert_eq!(check(&model), Some(true));
        let mut changed = model.clone();
        changed["sketch_entities"][0]["geometry"]["kind"] = json!("arc");
        assert_eq!(check(&changed), None);
        let mut changed = model.clone();
        changed["sketch_entities"][0]["geometry"]["end"] = json!({"u":2.0,"v":1.0});
        assert_eq!(check(&changed), None);
        let mut changed = model.clone();
        let mut stray = model["sketch_entities"][0].clone();
        stray["id"] = json!("stray");
        stray["geometry"]["start"] = json!({"u":8.0,"v":0.0});
        stray["geometry"]["end"] = json!({"u":9.0,"v":0.0});
        let entities = changed["sketch_entities"].as_array_mut().unwrap();
        entities.push(stray);
        assert_eq!(check(&changed), None);
        changed["sketch_entities"][4]["construction"] = json!(true);
        assert_eq!(check(&changed), Some(true));
    }

    #[test]
    fn inferred_profile_explicit_carriers_must_close_without_construction_curves() {
        let mut model = fixture();
        let mut profile = json!({"kind":"sketch_entities","value":{
            "sketch":"sketch","entities":["entity2","entity0","entity3","entity1"]
        }});
        {
            let ctx = Context::testing(&model);
            assert_eq!(profile_ring(&profile, &ctx).unwrap().len(), 4);
            profile["value"]["entities"].as_array_mut().unwrap().pop();
            assert!(profile_ring(&profile, &ctx).is_none());
        }
        model["sketch_entities"][0]["construction"] = json!(true);
        profile["value"]["entities"] = json!(["entity0", "entity1", "entity2", "entity3"]);
        assert!(profile_ring(&profile, &Context::testing(&model)).is_none());
    }

    #[test]
    fn inferred_profile_unchanged_body_caps_use_cached_geometry_and_refuse_unknown_effects() {
        let source = dutchman_core::Model {
            preview: None,
            ir: cadmpeg_ir::examples::unit_cube().unwrap().into(),
            fidelity: None,
            name: "Source".to_owned(),
            source_file: None,
            source_step: None,
            assembly: None,
            configuration_geometry: Default::default(),
            linked_copies: Default::default(),
            merge_bodies: false,
            openscad: None,
        };
        let geometry = serde_json::to_value(&source.ir.geometry).unwrap();
        let feature = json!({"id":"first","ordinal":0,"suppressed":false,
            "outputs":[geometry["bodies"][0]["id"]],
            "definition":{"kind":"operation","value":{"kind":"extrude","value":{"op":"new_body"}}}
        });
        // A later independent body cannot modify this body's stored boundary.
        let later = json!({"id":"later","ordinal":1,"suppressed":false,
            "outputs":["other-body"],
            "definition":{"kind":"operation","value":{"kind":"extrude","value":{"op":"new_body"}}}
        });
        let mut rows = fixture();
        rows["features"] = json!([feature, later]);
        for entity in rows["sketch_entities"].as_array_mut().unwrap() {
            for end in ["start", "end"] {
                for coordinate in ["u", "v"] {
                    let value = &mut entity["geometry"][end][coordinate];
                    *value = json!(value.as_f64().unwrap() * 10.0 / 3.0);
                }
            }
        }
        let profile = json!({"kind":"sketch","value":"sketch"});
        let end = End {
            origin: [0.0; 3],
            normal: [0.0, 0.0, 1.0],
            x: [1.0, 0.0, 0.0],
            y: [0.0, 1.0, 0.0],
            height: 10.0,
            travel: 1.0,
        };
        {
            let mut ctx = Context::new(&rows).with_geometry(&geometry);
            ctx.source = Some(&source);
            assert_eq!(
                feature_exact(&feature, Some(&profile), &ctx, &end),
                Some(true)
            );
            let cached = {
                let values = ctx.cap_results.0.borrow();
                values.get("first").cloned().flatten().unwrap()
            };
            let trial = ctx.clone();
            assert_eq!(
                feature_exact(&feature, Some(&profile), &trial, &end),
                Some(true)
            );
            let reused = {
                let values = trial.cap_results.0.borrow();
                values.get("first").cloned().flatten().unwrap()
            };
            assert!(std::rc::Rc::ptr_eq(&cached, &reused));
        }
        rows["features"][1]["definition"]["value"]["kind"] = json!("native");
        let mut ctx = Context::new(&rows).with_geometry(&geometry);
        ctx.source = Some(&source);
        assert_eq!(feature_exact(&feature, Some(&profile), &ctx, &end), None);
    }
}
