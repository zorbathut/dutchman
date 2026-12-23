//! Profile crossings: inferred construction lines, split regions and loop nesting.
//!
//! A sketch's profile table lists the closed regions its curves bound. A line from one point of
//! a region's boundary to another, through its inside, splits that region in two, so a region
//! the table lists whole cannot be crossed by one, unless the line is construction geometry. A
//! decoder that does not know which curves are construction (cadmpeg's Inventor decoder, for
//! now) leaves such a line solid; SolidCraft then finds the region split and no profile it can
//! match. Such lines are construction, and are written so.
//! When every consumer of a sketch selects regions (whole loops or trimmed), a curve that bounds
//! none of the selected regions is construction too, provided no consumer names it.
//!
//! When a source loop itself follows crossing curves, keep those curves solid and split
//! their straight-line arrangement for region selection. Sampling is used only for
//! membership and conservative nesting checks, never to replace curved geometry.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{json, Value};

use super::sketch::{number, P2};

/// Points sampled along a full circle.
const CIRCLE_SAMPLES: usize = 64;

/// Points sampled along an arc.
const ARC_SAMPLES: usize = 32;

/// The ids of the solid lines among `entities` (a sketch's) that cross a region its profile
/// table, `sketch["profiles"]`, takes whole.
pub(super) fn crossing(sketch: &Value, entities: &[&Value]) -> BTreeSet<String> {
    let by_id: BTreeMap<&str, &Value> = entities
        .iter()
        .filter_map(|entity| Some((entity.get("id")?.as_str()?, *entity)))
        .collect();
    let mut bounding: BTreeSet<&str> = BTreeSet::new();
    let mut polygons: Vec<Vec<P2>> = Vec::new();
    for members in loops(sketch) {
        let mut polygon = Vec::new();
        for member in members {
            let Some(id) = member.get("entity").and_then(Value::as_str) else {
                continue;
            };
            bounding.insert(id);
            let Some(mut samples) = by_id.get(id).and_then(|e| samples(e)) else {
                // A loop of a curve that cannot be followed is not tested.
                polygon.clear();
                break;
            };
            if member.get("reversed").and_then(Value::as_bool) == Some(true) {
                samples.reverse();
            }
            polygon.extend(samples);
        }
        if polygon.len() >= 3 {
            polygons.push(polygon);
        }
    }
    entities
        .iter()
        .filter(|entity| entity.get("construction").and_then(Value::as_bool) != Some(true))
        .filter_map(|entity| {
            let id = entity.get("id")?.as_str()?;
            if bounding.contains(id) {
                return None;
            }
            let geometry = entity.get("geometry")?;
            if geometry.get("kind").and_then(Value::as_str) != Some("line") {
                return None;
            }
            let start = super::sketch::p2(geometry.get("start"))?;
            let end = super::sketch::p2(geometry.get("end"))?;
            let middle = [(start[0] + end[0]) / 2.0, (start[1] + end[1]) / 2.0];
            polygons
                .iter()
                .any(|polygon| {
                    let tolerance = tolerance(polygon);
                    on_boundary(start, polygon, tolerance)
                        && on_boundary(end, polygon, tolerance)
                        && !on_boundary(middle, polygon, tolerance)
                        && inside(middle, polygon)
                })
                .then(|| id.to_owned())
        })
        .collect()
}

/// The solid source curves of a sketch that are written as construction, by reason.
pub(super) struct Demoted {
    /// Lines across a region the sketch's profile table takes whole, and unused lines across
    /// selected circles.
    pub crossing: BTreeSet<String>,
    /// Curves that bound no region a feature selects ([`stray_curves`]).
    pub stray: BTreeSet<String>,
}

/// Which of the sketch's solid curves are written as construction. A trimmed region is
/// bounded by pieces of its curves: SolidCraft finds it only when they stay solid and split
/// the sketch there, so those never are.
/// `pinch`: whether a trimmed region's outer boundary may be pinched (see [`ring_under_at`]).
pub(super) fn demoted(
    sketch: &Value,
    entities: &[&Value],
    features: &[Value],
    pinch: bool,
) -> Demoted {
    let mut crossing = crossing(sketch, entities);
    crossing.extend(region_lines(sketch, entities, features, pinch));
    let mut stray = stray_curves(sketch, entities, features, pinch);
    let trimmed = trimmed_region_curves(sketch, features);
    crossing.retain(|id| !trimmed.contains(id));
    stray.retain(|id| !trimmed.contains(id));
    Demoted { crossing, stray }
}

/// Whether a line of `members` (a profile loop) runs along part of another solid line of the
/// sketch, one that is not construction in the source nor in `demoted`. SolidCraft splits
/// both where they overlap, so the loop's own curves no longer bound one of its profiles.
pub(super) fn shares_an_edge(
    members: &[Value],
    entities: &[&Value],
    demoted: &BTreeSet<String>,
) -> bool {
    let ends = |entity: &Value| -> Option<(P2, P2)> {
        let geometry = entity.get("geometry")?;
        if geometry.get("kind").and_then(Value::as_str) != Some("line") {
            return None;
        }
        Some((
            super::sketch::p2(geometry.get("start"))?,
            super::sketch::p2(geometry.get("end"))?,
        ))
    };
    let own: BTreeSet<&str> = members
        .iter()
        .filter_map(|member| member.get("entity").and_then(Value::as_str))
        .collect();
    let others: Vec<(P2, P2)> = entities
        .iter()
        .filter(|entity| entity.get("construction").and_then(Value::as_bool) != Some(true))
        .filter(|entity| {
            entity
                .get("id")
                .and_then(Value::as_str)
                .is_some_and(|id| !own.contains(id) && !demoted.contains(id))
        })
        .filter_map(|entity| ends(entity))
        .collect();
    own.iter()
        .filter_map(|id| entity_named(entities, id))
        .filter_map(ends)
        .any(|(a, b)| {
            let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
            let length = dx.hypot(dy);
            if length <= EPS || !length.is_finite() {
                return false;
            }
            let tol = (length * 1e-6).max(1e-9);
            let off = |p: P2| ((p[0] - a[0]) * dy - (p[1] - a[1]) * dx).abs() / length;
            let along = |p: P2| ((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / length;
            others.iter().any(|&(c, d)| {
                if off(c) > tol || off(d) > tol {
                    return false;
                }
                let (low, high) = (along(c).min(along(d)), along(c).max(along(d)));
                high.min(length) - low.max(0.0) > tol
            })
        })
}

/// The source curves that bound a trimmed profile region some feature selects from `sketch`.
pub(super) fn trimmed_region_curves(sketch: &Value, features: &[Value]) -> BTreeSet<String> {
    fn walk(value: &Value, sketch: &str, found: &mut BTreeSet<String>, depth: usize) {
        if depth > 32 {
            return;
        }
        match value {
            Value::Object(fields) => {
                if fields.get("kind").and_then(Value::as_str) == Some("sketch_regions")
                    && value.pointer("/value/sketch").and_then(Value::as_str) == Some(sketch)
                {
                    for region in value
                        .pointer("/value/regions")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                        .filter(|region| {
                            region.get("kind").and_then(Value::as_str) == Some("trimmed")
                        })
                    {
                        let rings = region
                            .get("outer_boundary")
                            .into_iter()
                            .chain(
                                region
                                    .get("hole_boundaries")
                                    .and_then(Value::as_array)
                                    .into_iter()
                                    .flatten(),
                            )
                            .filter_map(Value::as_array);
                        for ring in rings {
                            found.extend(
                                ring.iter()
                                    .filter_map(|use_| use_.get("entity")?.as_str())
                                    .map(str::to_owned),
                            );
                        }
                    }
                    return;
                }
                for child in fields.values() {
                    walk(child, sketch, found, depth + 1);
                }
            }
            Value::Array(items) => {
                for item in items {
                    walk(item, sketch, found, depth + 1);
                }
            }
            _ => {}
        }
    }
    let mut found = BTreeSet::new();
    if let Some(id) = sketch.get("id").and_then(Value::as_str) {
        for feature in features {
            walk(super::operation(feature), id, &mut found, 0);
        }
    }
    found
}

/// The curves that the sketch's consumers (every feature naming it) select whole-loop regions
/// from, when every consumer is such a selection: the source entities of the selected loops.
/// `None` when some consumer needs the sketch's curves as geometry, or nothing selects a region.
fn whole_loop_uses(
    sketch: &Value,
    entities: &[&Value],
    features: &[Value],
    pinch: bool,
) -> Option<BTreeSet<String>> {
    let id = sketch.get("id").and_then(Value::as_str)?;
    let mut identities = vec![id];
    identities.extend(features.iter().filter_map(|feature| {
        let definition = super::operation(feature);
        if super::operation_kind(feature) != Some("sketch")
            || definition.pointer("/sketch/sketch").and_then(Value::as_str) != Some(id)
        {
            return None;
        }
        feature.get("id").and_then(Value::as_str)
    }));
    let mut used = BTreeSet::new();
    let mut selected = false;
    for feature in features {
        if feature.get("suppressed").and_then(Value::as_bool) == Some(true) {
            continue;
        }
        let definition = super::operation(feature);
        if super::operation_kind(feature) == Some("sketch") {
            continue;
        }
        // A declined extrude may have lost its opaque profile's sketch binding.
        // Its absence from the dependency list cannot prove these curves unused.
        if super::operation_kind(feature) == Some("native")
            && definition
                .get("kind")
                .and_then(Value::as_str)
                .is_some_and(|kind| kind.rsplit(':').next() == Some("extrude"))
        {
            return None;
        }
        let profile = definition.get("profile");
        let profile = profile.map(|profile| {
            if profile.get("kind").and_then(Value::as_str) == Some("planar") {
                profile.get("value").unwrap_or(profile)
            } else {
                profile
            }
        });
        if profile
            .and_then(|profile| profile.get("kind"))
            .and_then(Value::as_str)
            .is_some_and(|kind| matches!(kind, "native" | "unresolved"))
        {
            return None;
        }
        let found = region_uses(
            definition,
            id,
            &identities,
            sketch,
            entities,
            &mut used,
            0,
            pinch,
        )?;
        if !found
            && feature
                .get("dependencies")
                .and_then(Value::as_array)
                .is_some_and(|dependencies| {
                    dependencies
                        .iter()
                        .filter_map(Value::as_str)
                        .any(|id| identities.contains(&id))
                })
        {
            return None;
        }
        selected |= found;
    }
    selected.then_some(used)
}

/// Curves that bound no region a feature selects from the sketch, when every consumer of the
/// sketch selects regions (whole loops or trimmed) and none of them names the curve. Solid,
/// they only divide the regions that are selected: a loop no feature takes, sharing part of an
/// edge with one that is taken, or a ring around a hole the region keeps, leaves SolidCraft no
/// profile with the source's boundary. They are construction.
pub(super) fn stray_curves(
    sketch: &Value,
    entities: &[&Value],
    features: &[Value],
    pinch: bool,
) -> BTreeSet<String> {
    let Some(used) =
        whole_loop_uses(sketch, entities, features, pinch).filter(|used| !used.is_empty())
    else {
        return BTreeSet::new();
    };
    let strays: BTreeSet<String> = entities
        .iter()
        .filter(|entity| entity.get("construction").and_then(Value::as_bool) != Some(true))
        .filter(|entity| {
            !matches!(
                entity.pointer("/geometry/kind").and_then(Value::as_str),
                // A text can't be construction: a step that picks regions beside one takes a
                // copy of the sketch without it (`profile::without_text`).
                None | Some("point" | "text")
            )
        })
        .filter_map(|entity| entity.get("id").and_then(Value::as_str))
        .filter(|id| !used.contains(*id))
        .map(str::to_owned)
        .collect();
    if strays.is_empty() {
        return strays;
    }
    // A consumer that names a curve itself (a path, a rail, a reference) keeps it real.
    let mut named = BTreeSet::new();
    for feature in features {
        if super::operation_kind(feature) != Some("sketch") {
            named_in(feature, &strays, &mut named, 0);
        }
    }
    strays.difference(&named).cloned().collect()
}

/// The curves among `ids` that touch, enter or cross a loop `feature` selects whole from the
/// sketch. Solid, such a curve divides the region and SolidCraft finds no profile with the
/// source's boundary. A curve or selected loop that cannot be followed counts as dividing.
pub(super) fn dividing(
    sketch: &Value,
    entities: &[&Value],
    feature: &Value,
    ids: &BTreeSet<String>,
    pinch: bool,
) -> BTreeSet<String> {
    let Some(id) = sketch.get("id").and_then(Value::as_str) else {
        return ids.clone();
    };
    let mut used = BTreeSet::new();
    if ids.len() > MAX_LINES
        || region_uses(
            super::operation(feature),
            id,
            &[id],
            sketch,
            entities,
            &mut used,
            0,
            pinch,
        ) != Some(true)
    {
        return ids.clone();
    }
    let selected: Vec<&[Value]> = loops(sketch)
        .into_iter()
        .filter(|members| {
            members.iter().all(|member| {
                member
                    .get("entity")
                    .and_then(Value::as_str)
                    .is_some_and(|entity| used.contains(entity))
            })
        })
        .collect();
    let Some(polygons) = selected
        .iter()
        .map(|members| polygon(members, entities))
        .collect::<Option<Vec<_>>>()
    else {
        return ids.clone();
    };
    ids.iter()
        .filter(|id| {
            entity_named(entities, id)
                .and_then(samples)
                .is_none_or(|points| polygons.iter().any(|polygon| meets(&points, polygon)))
        })
        .cloned()
        .collect()
}

/// Whether a curve, as points along it, lies on or inside the polygon or crosses its edges.
fn meets(points: &[P2], polygon: &[P2]) -> bool {
    let tolerance = tolerance(polygon);
    points
        .iter()
        .any(|&p| inside(p, polygon) || on_boundary(p, polygon, tolerance))
        || points.iter().zip(points.iter().skip(1)).any(|(&c, &d)| {
            edges(polygon).any(|(a, b)| !matches!(intersection(a, b, c, d), Ok(None)))
        })
}

/// Adds to `found` each of `ids` that a string inside `value` names.
fn named_in(value: &Value, ids: &BTreeSet<String>, found: &mut BTreeSet<String>, depth: usize) {
    if depth > MAX_SELECTION_DEPTH {
        found.extend(ids.iter().cloned());
        return;
    }
    match value {
        Value::String(s) if ids.contains(s.as_str()) => {
            found.insert(s.clone());
        }
        Value::Array(values) => values
            .iter()
            .for_each(|v| named_in(v, ids, found, depth + 1)),
        Value::Object(fields) => fields
            .values()
            .for_each(|v| named_in(v, ids, found, depth + 1)),
        _ => {}
    }
}

/// Unused lines crossing selected circles are helpers when all consumers of the sketch
/// select whole-loop regions. Keeping them solid would split those circles.
pub(super) fn region_lines(
    sketch: &Value,
    entities: &[&Value],
    features: &[Value],
    pinch: bool,
) -> BTreeSet<String> {
    let Some(used) = whole_loop_uses(sketch, entities, features, pinch) else {
        return BTreeSet::new();
    };
    if entities.len() > MAX_EDGES {
        return BTreeSet::new();
    }
    let circles: Vec<&Value> = entities
        .iter()
        .copied()
        .filter(|entity| {
            entity
                .get("id")
                .and_then(Value::as_str)
                .is_some_and(|id| used.contains(id))
                && entity.pointer("/geometry/kind").and_then(Value::as_str) == Some("circle")
        })
        .collect();
    if circles.len() > MAX_LINES {
        return BTreeSet::new();
    }
    entities
        .iter()
        .filter(|entity| entity.get("construction").and_then(Value::as_bool) != Some(true))
        .filter(|entity| {
            entity
                .get("geometry")
                .and_then(|g| g.get("kind"))
                .and_then(Value::as_str)
                == Some("line")
        })
        .filter(|entity| circles.iter().any(|circle| cuts_circle(entity, circle)))
        .filter_map(|entity| entity.get("id").and_then(Value::as_str))
        .filter(|id| !used.contains(*id))
        .map(str::to_owned)
        .collect()
}

/// A proper secant through a whole circle; tangencies and lines ending inside it are left
/// alone. The margin avoids treating round-off at a tangent as evidence of a crossing.
fn cuts_circle(line: &Value, circle: &Value) -> bool {
    let positions = || {
        Some((
            super::sketch::p2(line.pointer("/geometry/start"))?,
            super::sketch::p2(line.pointer("/geometry/end"))?,
            super::sketch::p2(circle.pointer("/geometry/center"))?,
            number(circle.pointer("/geometry/radius"))?,
        ))
    };
    let Some(([ax, ay], [bx, by], [cx, cy], radius)) = positions() else {
        return false;
    };
    let (dx, dy) = (bx - ax, by - ay);
    let length2 = dx * dx + dy * dy;
    let radius2 = radius * radius;
    if length2 <= 0.0 || !length2.is_finite() || radius <= 0.0 || !radius2.is_finite() {
        return false;
    }
    let along = ((cx - ax) * dx + (cy - ay) * dy) / length2;
    let distance2 = (ax + along * dx - cx).powi(2) + (ay + along * dy - cy).powi(2);
    along > 0.0
        && along < 1.0
        && distance2 < radius2 * (1.0 - 1e-6)
        && (ax - cx).powi(2) + (ay - cy).powi(2) > radius2 * (1.0 + 1e-6)
        && (bx - cx).powi(2) + (by - cy).powi(2) > radius2 * (1.0 + 1e-6)
}

/// Any other reference to the sketch prevents changing its profile geometry globally.
#[allow(clippy::too_many_arguments)]
fn region_uses(
    value: &Value,
    id: &str,
    identities: &[&str],
    sketch: &Value,
    entities: &[&Value],
    used: &mut BTreeSet<String>,
    depth: usize,
    pinch: bool,
) -> Option<bool> {
    if depth > MAX_SELECTION_DEPTH {
        return None;
    }
    // A list of the sketch's profile loops: the curves of those loops are used. A feature that
    // takes the whole sketch takes every region its curves bound, which the profile table may
    // not list in full, so it says nothing about which curves are unused (it is left to the
    // identity check below, which keeps every curve).
    let kind = value.get("kind").and_then(Value::as_str);
    let listed: Option<Vec<usize>> = match kind {
        Some("sketch_profiles")
            if value.pointer("/value/sketch").and_then(Value::as_str) == Some(id) =>
        {
            Some(
                value
                    .pointer("/value/profiles")?
                    .as_array()?
                    .iter()
                    .map(|index| index.as_u64().and_then(|i| usize::try_from(i).ok()))
                    .collect::<Option<Vec<usize>>>()?,
            )
        }
        _ => None,
    };
    if let Some(indices) = listed {
        let profiles = sketch.get("profiles")?.as_array()?;
        if indices.is_empty() || indices.len() > MAX_LINES {
            return None;
        }
        let mut members = 0usize;
        for index in indices {
            let profile = profiles.get(index)?;
            // A profile is its loop, or (in some files) an object listing several loops.
            let boundaries: Vec<&Vec<Value>> = match profile {
                Value::Array(members) => vec![members],
                Value::Object(fields) => fields
                    .get("loops")?
                    .as_array()?
                    .iter()
                    .map(Value::as_array)
                    .collect::<Option<Vec<_>>>()?,
                _ => return None,
            };
            for boundary in boundaries {
                if boundary.is_empty() {
                    return None;
                }
                members = members.checked_add(boundary.len())?;
                if members > MAX_EDGES {
                    return None;
                }
                for member in boundary {
                    used.insert(member.get("entity")?.as_str()?.to_owned());
                    if used.len() > MAX_EDGES {
                        return None;
                    }
                }
            }
        }
        return Some(true);
    }
    if kind == Some("sketch_regions")
        && value.get("value")?.get("sketch").and_then(Value::as_str) == Some(id)
    {
        let regions = value.get("value")?.get("regions")?.as_array()?;
        if regions.is_empty() || regions.len() > MAX_LINES {
            return None;
        }
        let profiles = sketch.get("profiles")?.as_array()?;
        let mut members = 0usize;
        for region in regions {
            match region.get("kind").and_then(Value::as_str) {
                Some("loops") => {}
                // A trimmed region is bounded by pieces of its curves: each is used.
                Some("trimmed") => {
                    let holes = match region.get("hole_boundaries") {
                        Some(holes) => holes.as_array()?.as_slice(),
                        None => &[],
                    };
                    let rings = std::iter::once(region.get("outer_boundary")?).chain(holes);
                    for (index, ring) in rings.enumerate() {
                        let ring = ring.as_array()?;
                        // A boundary that doesn't close leaves the curves finishing it unknown.
                        // Only an outer boundary may be pinched, as in the point pick.
                        let rims = [if pinch && index == 0 {
                            Rim::Outer
                        } else {
                            Rim::Plain
                        }];
                        if ring.is_empty()
                            || sampled_trimmed_rings(&[ring], entities, false, &rims, false)
                                .is_none()
                        {
                            return None;
                        }
                        members = members.checked_add(ring.len())?;
                        if members > MAX_EDGES {
                            return None;
                        }
                        for piece in ring {
                            used.insert(piece.get("entity")?.as_str()?.to_owned());
                            if used.len() > MAX_EDGES {
                                return None;
                            }
                        }
                    }
                    continue;
                }
                _ => return None,
            }
            let holes = match region.get("holes") {
                Some(holes) => Some(holes.as_array()?),
                None => None,
            };
            if holes.is_some_and(|holes| holes.len() > MAX_LINES) {
                return None;
            }
            for index in std::iter::once(region.get("outer")?).chain(holes.into_iter().flatten()) {
                let index = usize::try_from(index.as_u64()?).ok()?;
                let boundary = profiles.get(index)?.as_array()?;
                if boundary.is_empty() {
                    return None;
                }
                members = members.checked_add(boundary.len())?;
                if members > MAX_EDGES {
                    return None;
                }
                for member in boundary {
                    used.insert(member.get("entity")?.as_str()?.to_owned());
                    if used.len() > MAX_EDGES {
                        return None;
                    }
                }
            }
        }
        return Some(true);
    }
    match value {
        Value::String(s) if identities.contains(&s.as_str()) => None,
        Value::Array(values) => values.iter().try_fold(false, |found, value| {
            Some(
                region_uses(
                    value,
                    id,
                    identities,
                    sketch,
                    entities,
                    used,
                    depth + 1,
                    pinch,
                )? || found,
            )
        }),
        Value::Object(fields) => fields.values().try_fold(false, |found, value| {
            Some(
                region_uses(
                    value,
                    id,
                    identities,
                    sketch,
                    entities,
                    used,
                    depth + 1,
                    pinch,
                )? || found,
            )
        }),
        _ => Some(false),
    }
}

/// The loops of the sketch's profile table, each its members (`{entity, reversed}`) in order.
pub(super) fn loops(sketch: &Value) -> Vec<&[Value]> {
    let mut out = Vec::new();
    for profile in sketch
        .get("profiles")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        match profile {
            Value::Array(members) => out.push(members.as_slice()),
            Value::Object(fields) => {
                for members in fields
                    .get("loops")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                {
                    if let Some(members) = members.as_array() {
                        out.push(members.as_slice());
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// Points along a sketch curve from its start to its end; `None` for a curve not followed.
fn samples(entity: &Value) -> Option<Vec<P2>> {
    samples_at(entity, false)
}

// Refine only after the original point search fails, keeping every existing pick identical.
const REFINEMENT: usize = 8;

fn samples_at(entity: &Value, refined: bool) -> Option<Vec<P2>> {
    let geometry = entity.get("geometry")?;
    match geometry.get("kind")?.as_str()? {
        "line" => Some(vec![
            super::sketch::p2(geometry.get("start"))?,
            super::sketch::p2(geometry.get("end"))?,
        ]),
        kind @ ("arc" | "circle") => {
            let center = super::sketch::p2(geometry.get("center"))?;
            let radius = number(geometry.get("radius"))?;
            let (start, sweep, count) = if kind == "arc" {
                let start = number(geometry.get("start_angle"))?;
                let end = number(geometry.get("end_angle"))?;
                let sweep = end - start;
                (start, sweep, ARC_SAMPLES)
            } else {
                (0.0, std::f64::consts::TAU, CIRCLE_SAMPLES)
            };
            let count = count * if refined { REFINEMENT } else { 1 };
            Some(
                (0..=count)
                    .map(|i| {
                        let angle = start + sweep * i as f64 / count as f64;
                        [
                            center[0] + radius * angle.cos(),
                            center[1] + radius * angle.sin(),
                        ]
                    })
                    .collect(),
            )
        }
        "ellipse" => {
            let (from, to) = ellipse_range(geometry)?;
            ellipse_samples(geometry, from, to)
        }
        _ => None,
    }
}

/// An ellipse uses its principal-axis angular chart, including a bounded arc's
/// stored interval. Sampling selects an interior point; the written curve stays exact.
fn ellipse_range(geometry: &Value) -> Option<(f64, f64)> {
    match geometry.get("bounds").filter(|v| !v.is_null()) {
        Some(bounds) => {
            let bounds = bounds.as_array()?;
            Some((number(bounds.first())?, number(bounds.get(1))?))
        }
        None => Some((0.0, std::f64::consts::TAU)),
    }
}

fn ellipse_axes(geometry: &Value) -> Option<(P2, P2, P2)> {
    let center = super::sketch::p2(geometry.get("center"))?;
    let major = number(geometry.get("major_radius"))?;
    let minor = number(geometry.get("minor_radius"))?;
    let angle = number(geometry.get("major_angle"))?;
    (major > 0.0 && minor > 0.0).then_some((
        center,
        [major * angle.cos(), major * angle.sin()],
        [-minor * angle.sin(), minor * angle.cos()],
    ))
}

fn ellipse_samples(geometry: &Value, from: f64, to: f64) -> Option<Vec<P2>> {
    if from == to || (to - from).abs() > std::f64::consts::TAU {
        return None;
    }
    let ([cx, cy], [ax, ay], [bx, by]) = ellipse_axes(geometry)?;
    // The ellipse is an affine image of a unit circle. Reuse the existing angular
    // subdivision, bounding chord error by its semi-major radius below.
    let count = ((to - from).abs() / std::f64::consts::TAU * CIRCLE_SAMPLES as f64)
        .ceil()
        .max(2.0) as usize;
    Some(
        (0..=count)
            .map(|i| {
                let t = from + (to - from) * i as f64 / count as f64;
                [
                    cx + ax * t.cos() + bx * t.sin(),
                    cy + ay * t.cos() + by * t.sin(),
                ]
            })
            .collect(),
    )
}

/// How close the ends of two boundary uses must be for a ring to close.
const RING_CLOSES: f64 = 1e-3;

/// Preferred clearance; narrower regions use the proven room found by a finer search.
const CLEARANCE: f64 = 1e-3;

/// How a boundary use's parameter can run on a circle or arc against the sketch's own angle: the
/// carrier may be mirrored or turned against the sketch. Only a reading whose uses meet end to
/// end can be the one the source means.
const READINGS: [fn(f64) -> f64; 4] = [
    |t| t,
    |t| -t,
    |t| std::f64::consts::PI - t,
    |t| std::f64::consts::PI + t,
];

fn entity_named<'a>(entities: &[&'a Value], id: &str) -> Option<&'a Value> {
    entities
        .iter()
        .find(|entity| entity.get("id").and_then(Value::as_str) == Some(id))
        .copied()
}

fn range(use_: &Value) -> Option<(f64, f64)> {
    let range = use_.get("parameter_range")?.as_array()?;
    let (from, to) = (number(range.first())?, number(range.get(1))?);
    (range.len() == 2 && from != to).then_some((from, to))
}

/// Points along one boundary use, under one reading of its parameter.
fn use_samples(use_: &Value, entities: &[&Value], reading: fn(f64) -> f64) -> Option<Vec<P2>> {
    use_samples_at(use_, entities, reading, false)
}

fn use_samples_at(
    use_: &Value,
    entities: &[&Value],
    reading: fn(f64) -> f64,
    refined: bool,
) -> Option<Vec<P2>> {
    let entity = entity_named(entities, use_.get("entity")?.as_str()?)?;
    let geometry = entity.get("geometry")?;
    let (from, to) = range(use_)?;
    match geometry.get("kind")?.as_str()? {
        // A line's parameter is the fraction of the way from its stored start to its end
        // (cadmpeg: start + t·(end − start)), not a distance.
        "line" => {
            let start = super::sketch::p2(geometry.get("start"))?;
            let end = super::sketch::p2(geometry.get("end"))?;
            let length = super::sketch::distance(start, end);
            let slack = RING_CLOSES / length;
            if length <= 0.0 || from.min(to) < -slack || from.max(to) > 1.0 + slack {
                return None;
            }
            Some(vec![along(start, end, from), along(start, end, to)])
        }
        "arc" | "circle" => {
            let center = super::sketch::p2(geometry.get("center"))?;
            let radius = number(geometry.get("radius"))?;
            if radius <= 0.0 || (to - from).abs() > std::f64::consts::TAU {
                return None;
            }
            let count = ((to - from).abs() / std::f64::consts::TAU * CIRCLE_SAMPLES as f64)
                .ceil()
                .max(2.0) as usize;
            let count = count * if refined { REFINEMENT } else { 1 };
            Some(
                (0..=count)
                    .map(|i| {
                        let angle = reading(from + (to - from) * i as f64 / count as f64);
                        [
                            center[0] + radius * angle.cos(),
                            center[1] + radius * angle.sin(),
                        ]
                    })
                    .collect(),
            )
        }
        "ellipse" => ellipse_samples(geometry, from, to),
        "nurbs" => {
            let (low, high) = (from.min(to), from.max(to));
            let tolerance = super::sketch::SPLINE_CHORD / if refined { 10.0 } else { 1.0 };
            let (mut points, _) =
                super::sketch::spline_part(geometry.get("curve"), low, high, tolerance)?;
            if to < from {
                points.reverse();
            }
            Some(points)
        }
        _ => None,
    }
}

/// One ring of boundary uses under one reading: each use continues from the end of the last,
/// and the last meets the first. `None` when they don't: this isn't how the source means them.
fn ring_under(uses: &[Value], entities: &[&Value], reading: fn(f64) -> f64) -> Option<Vec<P2>> {
    Some(ring_under_at(uses, entities, reading, false, false)?.0)
}

/// With `pinch`, a ring that meets itself only where a hole touches its outer boundary from
/// inside is kept (see [`single_inner_pinch`] and [`contacts_only_at`]); any other self-contact
/// is still refused.
fn ring_under_at(
    uses: &[Value],
    entities: &[&Value],
    reading: fn(f64) -> f64,
    refined: bool,
    pinch: bool,
) -> Option<(Vec<P2>, f64)> {
    if uses.is_empty() || uses.len() > MAX_LINES {
        return None;
    }
    let mut out: Vec<P2> = Vec::new();
    let (mut sagitta, mut join): (f64, f64) = (0.0, 0.0);
    for use_ in uses {
        let mut piece = use_samples_at(use_, entities, reading, refined)?;
        let geometry = entity_named(entities, use_.get("entity")?.as_str()?)?.get("geometry")?;
        let (from, to) = range(use_)?;
        sagitta = sagitta.max(chord_error(geometry, (to - from).abs(), piece.len())?);
        if use_.get("reversed").and_then(Value::as_bool) == Some(true) {
            piece.reverse();
        }
        if let Some(&last) = out.last() {
            join = join.max(super::sketch::distance(last, *piece.first()?));
            if join > RING_CLOSES {
                return None;
            }
        }
        out.extend(piece);
        if out.len() > MAX_POINTS {
            return None;
        }
    }
    let (&first, &last) = (out.first()?, out.last()?);
    join = join.max(super::sketch::distance(first, last));
    if join > RING_CLOSES {
        return None;
    }
    let mut removed: f64 = 0.0;
    let tolerance = if refined { EPS } else { RING_CLOSES / 10.0 };
    out.dedup_by(|a, b| {
        let gap = super::sketch::distance(*a, *b);
        if gap <= tolerance {
            removed = removed.max(gap);
            true
        } else {
            false
        }
    });
    out.pop();
    let simple = !self_crossing(&out)
        || (pinch
            && single_inner_pinch(&out, RING_CLOSES / 10.0).is_some_and(|at| {
                contacts_only_at(uses, entities, reading, at, RING_CLOSES / 10.0)
            }));
    (out.len() >= 3 && simple).then_some((out, sagitta + join + removed))
}

/// Which boundary of a region a ring is, for what may touch it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Rim {
    /// The target release can't tell regions apart that touch in a point: no contact at all.
    Plain,
    /// The region's outer boundary: a hole may touch it from inside.
    Outer,
    /// The boundary of one of its holes: another hole may touch it from outside.
    Hole,
}

/// Why a boundary's pieces don't settle one region. The text continues a refusal.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Unsettled {
    Unread,
    TooMany,
    Open,
    TooClose,
    Overlap,
    Crosses,
    TwoSided,
    TouchesTwice,
    Apart,
    Inexact,
    NoArea,
    OldTarget,
    Charts,
    NoPoint,
}

impl Unsettled {
    pub(super) fn text(self) -> &'static str {
        match self {
            Self::Unread => "a piece of the boundary can't be followed yet",
            Self::TooMany => "the boundary has more pieces or points than can be checked yet",
            Self::Open => "one piece of the boundary doesn't start where the one before it ends",
            Self::TooClose => "parts of the boundary are too close together to tell apart",
            Self::Overlap => "two pieces of the boundary run along each other",
            Self::Crosses => {
                "pieces of the boundary cross or touch at a point where they aren't divided"
            }
            Self::TwoSided => {
                "a curve with the region on both sides doesn't lie inside the region"
            }
            Self::TouchesTwice => {
                "loops of the boundary touch in more than one point, which divides the region"
            }
            Self::Apart => "the boundary goes around separate areas that touch only in a point",
            Self::Inexact => {
                "loops of the boundary touch, and one has a curve whose contacts can't be checked yet"
            }
            Self::NoArea => "the boundary encloses no area",
            Self::OldTarget => {
                "choose SolidCraft 0.60 or newer as the target to select a region with this boundary"
            }
            Self::Charts => "its arcs can be read in two ways that give different regions",
            Self::NoPoint => {
                "no point inside the region is clear of its border and of the other picked regions"
            }
        }
    }
}

/// One boundary use, run in the direction the boundary takes it.
struct Run<'a> {
    id: &'a str,
    /// The curve parameters it runs from and to.
    span: (f64, f64),
    /// Its exact curve, for a line, circle or arc.
    exact: Option<Piece>,
    points: Vec<P2>,
}

fn run_of<'a>(
    use_: &'a Value,
    entities: &[&Value],
    reading: fn(f64) -> f64,
    refined: bool,
) -> Option<(Run<'a>, f64)> {
    let id = use_.get("entity")?.as_str()?;
    let geometry = entity_named(entities, id)?.get("geometry")?;
    let (from, to) = range(use_)?;
    let mut points = use_samples_at(use_, entities, reading, refined)?;
    let sagitta = if geometry.get("kind")?.as_str()? == "ellipse" {
        let segments = points.len().checked_sub(1).filter(|count| *count > 0)?;
        let step = (to - from).abs() / segments as f64;
        number(geometry.get("major_radius"))? * (1.0 - (step / 2.0).cos())
    } else {
        chord_error(geometry, (to - from).abs(), points.len())?
    };
    let reversed = use_.get("reversed").and_then(Value::as_bool) == Some(true);
    if reversed {
        points.reverse();
    }
    let run = Run {
        id,
        span: if reversed { (to, from) } else { (from, to) },
        exact: use_piece(use_, entities, reading),
        points,
    };
    Some((run, sagitta))
}

/// Whether two exact pieces run along each other for more than `tol`.
fn run_along(a: Piece, b: Piece, tol: f64) -> bool {
    match (a, b) {
        (Piece::Line(p, q), Piece::Line(r, s)) => {
            let u = subtract(q, p);
            let length = u[0].hypot(u[1]);
            if length <= tol {
                return false;
            }
            let at = |point: P2| {
                let to = subtract(point, p);
                (to[0] * u[0] + to[1] * u[1]) / length
            };
            let off = |point: P2| determinant(u, subtract(point, p)).abs() / length;
            let (from, to) = (at(r).min(at(s)), at(r).max(at(s)));
            off(r) <= tol && off(s) <= tol && to.min(length) - from.max(0.0) > tol
        }
        (Piece::Arc(c, r, start, sweep), Piece::Arc(d, s, other, turn)) => {
            if super::sketch::distance(c, d) > tol || (r - s).abs() > tol {
                return false;
            }
            // The second arc begins `ahead` of the first one's start, or a full turn less.
            let ahead = (other - start).rem_euclid(std::f64::consts::TAU);
            let behind = ahead - std::f64::consts::TAU;
            [ahead, behind]
                .iter()
                .any(|from| (sweep.min(from + turn) - from.max(0.0)) * r.abs() > tol)
        }
        _ => false,
    }
}

/// Whether two runs meet only where both of them end. `reach` is how far from such an end a
/// contact may lie. Exact pieces are compared exactly; any other curve by its samples.
fn meet_only_at(a: &Run<'_>, b: &Run<'_>, ends: &[P2], reach: f64) -> Result<(), Unsettled> {
    let allowed = |p: P2| {
        ends.iter()
            .any(|end| super::sketch::distance(p, *end) <= reach)
    };
    if let (Some(p), Some(q)) = (a.exact, b.exact) {
        let tol = RING_CLOSES / 10.0;
        if run_along(p, q, tol) {
            return Err(Unsettled::Overlap);
        }
        return if meetings(p, q, tol).into_iter().all(allowed) {
            Ok(())
        } else {
            Err(Unsettled::Crosses)
        };
    }
    let (low, high) = (
        a.span.0.min(a.span.1).max(b.span.0.min(b.span.1)),
        a.span.0.max(a.span.1).min(b.span.0.max(b.span.1)),
    );
    if a.id == b.id && high - low > EPS * high.abs().max(low.abs()).max(1.0) {
        return Err(Unsettled::Overlap);
    }
    for (p, q) in chords(&a.points) {
        for (r, s) in chords(&b.points) {
            match intersection(p, q, r, s) {
                Err(()) => return Err(Unsettled::Overlap),
                Ok(Some((t, _))) if !allowed(along(p, q, t)) => return Err(Unsettled::Crosses),
                Ok(_) => {}
            }
        }
    }
    Ok(())
}

/// The chords of an open run of points, without any too short to have a direction.
fn chords(points: &[P2]) -> impl Iterator<Item = (P2, P2)> + '_ {
    points
        .iter()
        .zip(points.iter().skip(1))
        .map(|(a, b)| (*a, *b))
        .filter(|(a, b)| super::sketch::distance(*a, *b) > EPS)
}

/// Whether `ring` holds a run of points that is known to meet it at most in single points: read
/// at the place farthest from the ring. `None` when no place is clear of it by `error`.
fn holds(ring: &[P2], points: &[P2], error: f64) -> Option<bool> {
    let clearance = |p: P2| {
        edges(ring)
            .map(|(a, b)| distance_to_edge(p, a, b))
            .fold(f64::INFINITY, f64::min)
    };
    points
        .iter()
        .copied()
        .chain(chords(points).map(|(a, b)| along(a, b, 0.5)))
        .map(|p| (clearance(p), p))
        .max_by(|a, b| a.0.total_cmp(&b.0))
        .filter(|(room, _)| room.is_finite() && *room > error + EPS)
        .map(|(_, p)| inside(p, ring))
}

/// Split a closed walk into its simple loops at the points it comes back to, leaving out each
/// use of a curve it runs along both ways. `starts` and `ends` name each run's end points.
/// `None` when the walk doesn't come apart, as when two of its loops share two points.
fn simple_walks(
    starts: &[usize],
    ends: &[usize],
    twins: &[Option<usize>],
) -> Option<Vec<Vec<usize>>> {
    let mut loops = Vec::new();
    let mut open: Vec<usize> = Vec::new();
    for (run, end) in ends.iter().enumerate() {
        let twin = twins.get(run).copied().flatten();
        if twin.is_some_and(|twin| twin < run) {
            // Back along a curve: everything since must have closed.
            if open.pop() != twin {
                return None;
            }
            continue;
        }
        open.push(run);
        if let Some(from) = open.iter().rposition(|run| starts.get(*run) == Some(end)) {
            let closed = open.split_off(from);
            if closed
                .iter()
                .any(|run| twins.get(*run).copied().flatten().is_some())
            {
                return None;
            }
            loops.push(closed);
        }
    }
    open.is_empty().then_some(loops)
}

/// One boundary whose pieces settle a region although its plain polygon meets itself. Ends that
/// miss each other within [`RING_CLOSES`] are joined at the point between them. Then every
/// contact between the exact pieces must be at a point where the boundary itself divides them:
/// where it touches itself there, or runs along one curve both ways, the loops must share no
/// second point, and each must lie where a hole or a cut of this one region can. The ring
/// returned is the whole boundary: by the even-odd rule its inside is the region.
fn settled_ring(
    uses: &[Value],
    entities: &[&Value],
    reading: fn(f64) -> f64,
    refined: bool,
    rim: Rim,
) -> Result<(Vec<P2>, f64), Unsettled> {
    if uses.is_empty() || uses.len() > MAX_LINES {
        return Err(Unsettled::TooMany);
    }
    let mut runs = Vec::with_capacity(uses.len());
    let (mut sagitta, mut count): (f64, usize) = (0.0, 0);
    for use_ in uses {
        let (run, bound) = run_of(use_, entities, reading, refined).ok_or(Unsettled::Unread)?;
        sagitta = sagitta.max(bound);
        count += run.points.len();
        if count > MAX_POINTS {
            return Err(Unsettled::TooMany);
        }
        runs.push(run);
    }

    // The point between each run's end and the next one's start.
    let mut corners: Vec<P2> = Vec::new();
    let mut ends = Vec::with_capacity(runs.len());
    let mut moved: f64 = 0.0;
    for (run, next) in runs.iter().zip(runs.iter().cycle().skip(1)) {
        let (Some(&a), Some(&b)) = (run.points.last(), next.points.first()) else {
            return Err(Unsettled::Unread);
        };
        if super::sketch::distance(a, b) > RING_CLOSES {
            return Err(Unsettled::Open);
        }
        let middle = along(a, b, 0.5);
        let near = |reach: f64| {
            corners
                .iter()
                .position(|corner| super::sketch::distance(*corner, middle) <= reach)
        };
        let at = match near(RING_CLOSES / 10.0) {
            Some(at) => at,
            None if near(RING_CLOSES).is_some() => return Err(Unsettled::TooClose),
            None => {
                corners.push(middle);
                corners.len() - 1
            }
        };
        let corner = corners.get(at).copied().ok_or(Unsettled::Unread)?;
        moved = moved
            .max(super::sketch::distance(a, corner))
            .max(super::sketch::distance(b, corner));
        ends.push(at);
    }
    let starts: Vec<usize> = ends
        .last()
        .into_iter()
        .chain(ends.iter().take(ends.len().saturating_sub(1)))
        .copied()
        .collect();
    for ((run, start), end) in runs.iter_mut().zip(&starts).zip(&ends) {
        if let (Some(point), Some(corner)) = (run.points.first_mut(), corners.get(*start)) {
            *point = *corner;
        }
        if let (Some(point), Some(corner)) = (run.points.last_mut(), corners.get(*end)) {
            *point = *corner;
        }
    }
    let error = sagitta + moved + 2.0 * EPS;

    // A curve the boundary runs along both ways has the region on both of its sides.
    let same = |a: f64, b: f64| (a - b).abs() <= EPS * a.abs().max(b.abs()).max(1.0);
    let mut twins: Vec<Option<usize>> = vec![None; runs.len()];
    let mut cuts = 0;
    for (i, a) in runs.iter().enumerate() {
        for (j, b) in runs.iter().enumerate().skip(i + 1) {
            let back = a.id == b.id && same(a.span.0, b.span.1) && same(a.span.1, b.span.0);
            if back && twins.get(i) == Some(&None) && twins.get(j) == Some(&None) {
                if let Some(twin) = twins.get_mut(i) {
                    *twin = Some(j);
                }
                if let Some(twin) = twins.get_mut(j) {
                    *twin = Some(i);
                }
                cuts += 1;
                continue;
            }
            let shared: Vec<P2> = [starts.get(i), ends.get(i)]
                .into_iter()
                .flatten()
                .filter(|end| Some(*end) == starts.get(j) || Some(*end) == ends.get(j))
                .filter_map(|end| corners.get(*end).copied())
                .collect();
            let adjacent = j == i + 1 || (i == 0 && j + 1 == runs.len());
            let reach = RING_CLOSES / if adjacent { 1.0 } else { 10.0 };
            meet_only_at(a, b, &shared, reach)?;
        }
        // Only a sampled curve can cross itself.
        if a.exact.is_none() {
            let closed = starts.get(i) == ends.get(i);
            let own: Vec<(P2, P2)> = chords(&a.points).collect();
            for (k, (p, q)) in own.iter().enumerate() {
                for (l, (r, s)) in own.iter().enumerate().skip(k + 2) {
                    let joined = closed && k == 0 && l + 1 == own.len();
                    if !joined && !intersection(*p, *q, *r, *s).is_ok_and(|hit| hit.is_none()) {
                        return Err(Unsettled::Crosses);
                    }
                }
            }
        }
    }

    // Loops that meet in single points only: one more curve than corners for each.
    let loops = simple_walks(&starts, &ends, &twins).ok_or(Unsettled::TouchesTwice)?;
    if loops.is_empty() {
        return Err(Unsettled::NoArea);
    }
    if loops.len() + corners.len() != runs.len() - cuts + 1 {
        return Err(Unsettled::TouchesTwice);
    }
    if loops.len() > 1 || cuts > 0 {
        if rim == Rim::Plain {
            return Err(Unsettled::OldTarget);
        }
        if runs.iter().any(|run| run.exact.is_none()) {
            return Err(Unsettled::Inexact);
        }
    }
    let mut rings = Vec::with_capacity(loops.len());
    for members in &loops {
        let mut ring: Vec<P2> = members
            .iter()
            .filter_map(|run| runs.get(*run))
            .flat_map(|run| run.points.iter().copied())
            .collect();
        ring.dedup_by(|a, b| super::sketch::distance(*a, *b) <= EPS);
        ring.pop();
        if ring.len() < 3 || signed_area(edges(&ring)).abs() <= EPS {
            return Err(Unsettled::NoArea);
        }
        rings.push(ring);
    }
    let outer = match rim {
        Rim::Hole => None,
        Rim::Plain | Rim::Outer => rings
            .iter()
            .enumerate()
            .max_by(|a, b| {
                let area = |ring: &[P2]| signed_area(edges(ring)).abs();
                area(a.1).total_cmp(&area(b.1))
            })
            .map(|(index, _)| index),
    };
    for (i, ring) in rings.iter().enumerate() {
        for (j, other) in rings.iter().enumerate() {
            if i != j && holds(ring, other, error).ok_or(Unsettled::TooClose)? != (outer == Some(i))
            {
                return Err(Unsettled::Apart);
            }
        }
        for (run, twin) in runs.iter().zip(&twins) {
            if twin.is_some()
                && holds(ring, &run.points, error).ok_or(Unsettled::TooClose)? != (outer == Some(i))
            {
                return Err(Unsettled::TwoSided);
            }
        }
    }
    let mut out: Vec<P2> = runs
        .iter()
        .flat_map(|run| run.points.iter().copied())
        .collect();
    out.dedup_by(|a, b| super::sketch::distance(*a, *b) <= EPS);
    out.pop();
    Ok((out, error))
}

/// Why one boundary's pieces settle no region: what stops the source's own reading, unless
/// another reading of its arcs gets further than finding the pieces apart. `None` when at least
/// one reading settles it.
pub(super) fn unsettled(uses: &[Value], entities: &[&Value], rim: Rim) -> Option<Unsettled> {
    let mut why = Unsettled::Open;
    for reading in READINGS {
        match settled_ring(uses, entities, reading, false, rim) {
            Ok(_) => return None,
            Err(Unsettled::Open) => {}
            Err(case) if why == Unsettled::Open => why = case,
            Err(_) => {}
        }
    }
    Some(why)
}

fn area_and_centre(ring: &[P2]) -> (f64, P2) {
    let (mut area, mut x, mut y) = (0.0, 0.0, 0.0);
    for (a, b) in edges(ring) {
        let cross = a[0] * b[1] - b[0] * a[1];
        area += cross;
        x += (a[0] + b[0]) * cross;
        y += (a[1] + b[1]) * cross;
    }
    if area.abs() < f64::EPSILON {
        return (0.0, [0.0, 0.0]);
    }
    ((area / 2.0).abs(), [x / (3.0 * area), y / (3.0 * area)])
}

/// The rings of regions' directed boundary uses: their solved sketch chart is preferred;
/// otherwise every directed reading that closes must describe the same shape. Legacy angular
/// charts resolve together only for rings sharing a curved carrier: directed intervals in the
/// solved chart already distinguish the two half-discs, and unrelated carriers cannot settle a
/// legacy chart whose surviving readings disagree.
/// Refined rings and a bound on their chord and actual endpoint displacement errors.
/// `rims` says, ring by ring, what may touch it; a ring it leaves out may not be touched. An
/// outer boundary may be pinched where a hole touches it (see [`ring_under_at`]). With `settle`,
/// a ring that doesn't close as a plain polygon is also read by [`settled_ring`].
pub(super) fn sampled_trimmed_rings(
    uses: &[&[Value]],
    entities: &[&Value],
    refined: bool,
    rims: &[Rim],
    settle: bool,
) -> Option<(Vec<Vec<P2>>, f64)> {
    if uses.is_empty()
        || uses.len() > MAX_LINES
        || uses
            .iter()
            .any(|ring| ring.is_empty() || ring.len() > MAX_LINES)
    {
        return None;
    }
    let carriers: Vec<BTreeSet<&str>> = uses
        .iter()
        .map(|ring| {
            ring.iter()
                .filter_map(|use_| use_.get("entity")?.as_str())
                .filter(|id| {
                    entity_named(entities, id)
                        .and_then(|entity| entity.pointer("/geometry/kind"))
                        .and_then(Value::as_str)
                        .is_some_and(|kind| matches!(kind, "arc" | "circle" | "ellipse"))
                })
                .collect()
        })
        .collect();
    let mut out = vec![None; uses.len()];
    let mut error: f64 = 0.0;
    for start in 0..uses.len() {
        if out.get(start)?.is_some() {
            continue;
        }
        let mut component = BTreeSet::from([start]);
        let mut pending = vec![start];
        while let Some(index) = pending.pop() {
            for (other, curves) in carriers.iter().enumerate() {
                if !carriers.get(index)?.is_disjoint(curves) && component.insert(other) {
                    pending.push(other);
                }
            }
        }
        let boundaries: Vec<&[Value]> = component
            .iter()
            .filter_map(|index| uses.get(*index).copied())
            .collect();
        let own: Vec<Rim> = component
            .iter()
            .map(|index| rims.get(*index).copied().unwrap_or(Rim::Plain))
            .collect();
        let (rings, bound) = rings_under_readings(&boundaries, entities, refined, &own, settle)?;
        error = error.max(bound);
        for (index, ring) in component.into_iter().zip(rings) {
            *out.get_mut(index)? = Some(ring);
        }
    }
    Some((out.into_iter().collect::<Option<Vec<_>>>()?, error))
}

fn rings_under_readings(
    uses: &[&[Value]],
    entities: &[&Value],
    refined: bool,
    rims: &[Rim],
    settle: bool,
) -> Option<(Vec<Vec<P2>>, f64)> {
    let read = |reading: fn(f64) -> f64| {
        let rings = uses
            .iter()
            .enumerate()
            .map(|(index, uses)| {
                let rim = rims.get(index).copied().unwrap_or(Rim::Plain);
                ring_under_at(uses, entities, reading, refined, rim == Rim::Outer).or_else(|| {
                    settle
                        .then(|| settled_ring(uses, entities, reading, refined, rim).ok())
                        .flatten()
                })
            })
            .collect::<Option<Vec<_>>>()?;
        let error = rings.iter().map(|(_, error)| *error).fold(0.0, f64::max);
        Some((
            rings.into_iter().map(|(ring, _)| ring).collect::<Vec<_>>(),
            error,
        ))
    };
    // A directed interval in the solved sketch's chart is authoritative. Mirroring a
    // diameter and semicircle also closes, but selects the opposite half-disc.
    if let Some(rings) = read(|t| t) {
        return Some(rings);
    }
    // Older carriers can use a different angular chart. Retain them only when directed
    // closure settles that reading and every surviving reading describes the same region.
    let mut found: Option<(Vec<Vec<P2>>, f64)> = None;
    let mut chart_error = 0.0;
    for reading in READINGS {
        let Some((rings, error)) = read(reading) else {
            continue;
        };
        if let Some((known, bound)) = &mut found {
            // Legacy charts accepted below can differ by up to RING_CLOSES. Keep that
            // uncertainty in the point proof even when the sampled chords are finer.
            *bound = bound.max(error);
            chart_error = RING_CLOSES;
            for (known, ring) in known.iter().zip(&rings) {
                let (a, c) = area_and_centre(known);
                let (b, d) = area_and_centre(ring);
                if (a - b).abs() > 1e-3 * a.max(b).max(1e-9)
                    || super::sketch::distance(c, d) > RING_CLOSES * 10.0
                    || [
                        (known.as_slice(), ring.as_slice()),
                        (ring.as_slice(), known.as_slice()),
                    ]
                    .iter()
                    .any(|(a, b)| {
                        a.iter().any(|p| {
                            edges(b)
                                .map(|(x, y)| distance_to_edge(*p, x, y))
                                .fold(f64::INFINITY, f64::min)
                                > RING_CLOSES
                        })
                    })
                {
                    return None;
                }
            }
        } else {
            found = Some((rings, error));
        }
    }
    found.map(|(rings, error)| (rings, error + chart_error))
}

/// Sagitta of the actual sampled interval, rather than the full carrier's angular step.
fn chord_error(geometry: &Value, sweep: f64, samples: usize) -> Option<f64> {
    match geometry.get("kind")?.as_str()? {
        "arc" | "circle" => {}
        "nurbs" => return Some(super::sketch::SPLINE_CHORD),
        _ => return Some(0.0),
    }
    let radius = number(geometry.get("radius"))?;
    let segments = samples.checked_sub(1)?;
    if radius <= 0.0 || segments == 0 {
        return None;
    }
    let error = radius * (1.0 - (sweep / (2.0 * segments as f64)).cos());
    error.is_finite().then_some(error)
}

/// A conservative distance from the sampled boundary to its exact curves. Circular
/// chords deviate by at most r(1 - cos(step / 2)); closure can move an endpoint by RING_CLOSES.
pub(super) fn boundary_error(entities: &[&Value]) -> Option<f64> {
    let mut error: f64 = 0.0;
    for entity in entities {
        let geometry = entity.get("geometry")?;
        let count = match geometry.get("kind")?.as_str()? {
            "circle" => CIRCLE_SAMPLES,
            "arc" => ARC_SAMPLES.min(CIRCLE_SAMPLES),
            "ellipse" => {
                let radius = number(geometry.get("major_radius"))?;
                error = error
                    .max(radius * (1.0 - (std::f64::consts::PI / CIRCLE_SAMPLES as f64).cos()));
                continue;
            }
            "nurbs" => {
                error = error.max(super::sketch::SPLINE_CHORD);
                continue;
            }
            _ => continue,
        };
        let radius = number(geometry.get("radius"))?;
        error = error.max(radius * (1.0 - (std::f64::consts::PI / count as f64).cos()));
    }
    Some(error + RING_CLOSES)
}

/// Exact bounds of a linear coordinate over a directed trimmed boundary in the solved
/// sketch chart. Include each arc's extrema only when they fall in its selected interval.
pub(super) fn trimmed_bounds(
    uses: &[Value],
    entities: &[&Value],
    at: impl Fn(P2) -> f64,
) -> Option<(f64, f64)> {
    // The bounds are those of the pieces, whichever way the boundary touches itself.
    if ring_under(uses, entities, |t| t).is_none() {
        settled_ring(uses, entities, |t| t, false, Rim::Outer).ok()?;
    }
    let mut low = f64::INFINITY;
    let mut high = f64::NEG_INFINITY;
    for use_ in uses {
        let samples = use_samples(use_, entities, |t| t)?;
        for point in samples {
            let value = at(point);
            low = low.min(value);
            high = high.max(value);
        }
        let geometry = entity_named(entities, use_.get("entity")?.as_str()?)?.get("geometry")?;
        if geometry.get("kind")?.as_str()? == "nurbs" {
            // The chords cut the curve short. Its poles bound it, and `at` is linear.
            let (from, to) = range(use_)?;
            let (_, hull) = super::sketch::spline_part(
                geometry.get("curve"),
                from.min(to),
                from.max(to),
                super::sketch::SPLINE_CHORD,
            )?;
            for point in hull {
                let value = at(point);
                low = low.min(value);
                high = high.max(value);
            }
        } else if geometry.get("kind")?.as_str()? == "ellipse" {
            let (center, [ax, ay], [bx, by]) = ellipse_axes(geometry)?;
            let [cx, cy] = center;
            let base = at(center);
            let x = at([cx + ax, cy + ay]) - base;
            let y = at([cx + bx, cy + by]) - base;
            let angle = y.atan2(x);
            let (from, to) = range(use_)?;
            for theta in [angle, angle + std::f64::consts::PI] {
                if (theta - from.min(to)).rem_euclid(std::f64::consts::TAU) <= (to - from).abs() {
                    let value = base + x * theta.cos() + y * theta.sin();
                    low = low.min(value);
                    high = high.max(value);
                }
            }
        } else if matches!(geometry.get("kind")?.as_str()?, "circle" | "arc") {
            let center = super::sketch::p2(geometry.get("center"))?;
            let radius = number(geometry.get("radius"))?;
            let base = at(center);
            let x = at([center[0] + radius, center[1]]) - base;
            let y = at([center[0], center[1] + radius]) - base;
            let angle = y.atan2(x);
            let (from, to) = range(use_)?;
            for theta in [angle, angle + std::f64::consts::PI] {
                if (theta - from.min(to)).rem_euclid(std::f64::consts::TAU) <= (to - from).abs() {
                    let value = base + x * theta.cos() + y * theta.sin();
                    low = low.min(value);
                    high = high.max(value);
                }
            }
        }
    }
    (low.is_finite() && high.is_finite()).then_some((low, high))
}

/// The ring of a whole source loop, for the regions selected beside a trimmed one.
pub(super) fn loop_ring(members: &[Value], entities: &[&Value]) -> Option<Vec<P2>> {
    polygon(members, entities)
}

/// A point inside `ring`, outside each of `others`, as far from all their edges as the scan
/// finds. `None` when no such point stands clear of them.
pub(super) fn interior_point(ring: &[P2], others: &[&[P2]], minimum: f64) -> Option<P2> {
    const ROWS: usize = 96;
    let low = ring.iter().map(|p| p[1]).fold(f64::INFINITY, f64::min);
    let high = ring.iter().map(|p| p[1]).fold(f64::NEG_INFINITY, f64::max);
    let clearance = |p: P2| {
        std::iter::once(ring)
            .chain(others.iter().copied())
            .flat_map(edges)
            .map(|(a, b)| distance_to_edge(p, a, b))
            .fold(f64::INFINITY, f64::min)
    };
    let mut best: Option<(f64, P2)> = None;
    for row in 0..ROWS {
        // Off the rows' round fractions, so a scan doesn't run along a horizontal edge.
        let y = low + (high - low) * (row as f64 + 0.4871) / ROWS as f64;
        let mut hits: Vec<f64> = edges(ring)
            .filter(|(a, b)| (a[1] > y) != (b[1] > y))
            .map(|(a, b)| a[0] + (y - a[1]) / (b[1] - a[1]) * (b[0] - a[0]))
            .collect();
        hits.sort_by(f64::total_cmp);
        for (&left, &right) in hits.iter().step_by(2).zip(hits.iter().skip(1).step_by(2)) {
            for part in 1..8 {
                let p = [left + (right - left) * f64::from(part) / 8.0, y];
                if others.iter().any(|other| inside(p, other)) || !inside(p, ring) {
                    continue;
                }
                let room = clearance(p);
                if room > minimum.max(CLEARANCE) && best.is_none_or(|(known, _)| room > known) {
                    best = Some((room, p));
                }
            }
        }
    }
    best.map(|(_, p)| p)
}

/// A finer bounded search for narrow regions. Crossings from holes and other selected
/// regions split every scan interval, so even a thin strip beside a hole has a candidate.
/// Membership is still proved by the same even-odd test, with room beyond the sampling error.
pub(super) fn narrow_interior_point(ring: &[P2], others: &[&[P2]], error: f64) -> Option<P2> {
    const ROWS: usize = 384;
    if !error.is_finite() || error < 0.0 {
        return None;
    }
    let edge_count = std::iter::once(ring)
        .chain(others.iter().copied())
        .try_fold(0usize, |count, ring| count.checked_add(ring.len()))?;
    if edge_count > MAX_POINTS {
        return None;
    }
    let mut best: Option<(f64, P2)> = None;
    // Both directions find a strip even when it lies between two horizontal scan lines.
    for axis in 0..2 {
        let coordinate = |p: P2| if axis == 0 { p[1] } else { p[0] };
        let along = |p: P2| if axis == 0 { p[0] } else { p[1] };
        let low = ring
            .iter()
            .map(|p| coordinate(*p))
            .fold(f64::INFINITY, f64::min);
        let high = ring
            .iter()
            .map(|p| coordinate(*p))
            .fold(f64::NEG_INFINITY, f64::max);
        for row in 0..ROWS {
            let scan = low + (high - low) * (row as f64 + 0.4871) / ROWS as f64;
            let mut hits: Vec<f64> = std::iter::once(ring)
                .chain(others.iter().copied())
                .flat_map(edges)
                .filter(|(a, b)| (coordinate(*a) > scan) != (coordinate(*b) > scan))
                .map(|(a, b)| {
                    along(a)
                        + (scan - coordinate(a)) / (coordinate(b) - coordinate(a))
                            * (along(b) - along(a))
                })
                .collect();
            hits.sort_by(f64::total_cmp);
            for (&left, &right) in hits.iter().zip(hits.iter().skip(1)) {
                let middle = left + (right - left) / 2.0;
                let point = if axis == 0 {
                    [middle, scan]
                } else {
                    [scan, middle]
                };
                if !inside(point, ring) || others.iter().any(|other| inside(point, other)) {
                    continue;
                }
                let room = std::iter::once(ring)
                    .chain(others.iter().copied())
                    .flat_map(edges)
                    .map(|(a, b)| distance_to_edge(point, a, b))
                    .fold(f64::INFINITY, f64::min);
                // Half the measured inscribed radius, capped at the existing clearance.
                // Never let that size-dependent preference undercut the geometric proof.
                let preferred = (room * 0.5).min(CLEARANCE);
                let margin = preferred.max(error + EPS);
                if room.is_finite() && room > margin && best.is_none_or(|(known, _)| room > known) {
                    best = Some((room, point));
                }
            }
        }
    }
    best.map(|(_, point)| point)
}

pub(super) fn distance_to_edge(p: P2, a: P2, b: P2) -> f64 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let length = dx * dx + dy * dy;
    if length <= 0.0 {
        return super::sketch::distance(p, a);
    }
    let t = (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / length).clamp(0.0, 1.0);
    super::sketch::distance(p, [a[0] + t * dx, a[1] + t * dy])
}

/// How near a point must be to a polygon's edge to be on it: a millionth of its size.
fn tolerance(polygon: &[P2]) -> f64 {
    let (mut low, mut high) = ([f64::MAX; 2], [f64::MIN; 2]);
    for &[x, y] in polygon {
        low = [low[0].min(x), low[1].min(y)];
        high = [high[0].max(x), high[1].max(y)];
    }
    ((high[0] - low[0]).hypot(high[1] - low[1]) * 1e-6).max(1e-9)
}

/// The polygon's edges, the last closing it.
fn edges(polygon: &[P2]) -> impl Iterator<Item = (P2, P2)> + '_ {
    polygon
        .iter()
        .zip(polygon.iter().cycle().skip(1))
        .map(|(a, b)| (*a, *b))
}

fn on_boundary(p: P2, polygon: &[P2], tolerance: f64) -> bool {
    edges(polygon).any(|(a, b)| {
        let along = [b[0] - a[0], b[1] - a[1]];
        let to = [p[0] - a[0], p[1] - a[1]];
        let length = along[0] * along[0] + along[1] * along[1];
        let t = if length > 0.0 {
            ((to[0] * along[0] + to[1] * along[1]) / length).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let near = [a[0] + along[0] * t - p[0], a[1] + along[1] * t - p[1]];
        near[0].hypot(near[1]) <= tolerance
    })
}

/// Whether `p` is inside the polygon, by the even-odd rule.
pub(super) fn inside(p: P2, polygon: &[P2]) -> bool {
    edges(polygon)
        .filter(|(a, b)| {
            (a[1] > p[1]) != (b[1] > p[1])
                && p[0] < a[0] + (p[1] - a[1]) * (b[0] - a[0]) / (b[1] - a[1])
        })
        .count()
        % 2
        == 1
}

/// Whether two straight-sided closed outlines share some area while neither holds the other:
/// one of them, cut where the other meets it, runs both inside and outside it. Outlines that
/// only touch, and one within another, do not.
pub(super) fn areas_overlap(a: &[P2], b: &[P2]) -> bool {
    let straddles = |a: &[P2], b: &[P2]| {
        let tolerance = tolerance(b);
        let (mut within, mut outside) = (false, false);
        for (p, q) in edges(a) {
            let mut cuts = vec![0.0, 1.0];
            cuts.extend(
                edges(b).filter_map(|(r, s)| Some(intersection(p, q, r, s).ok().flatten()?.0)),
            );
            cuts.sort_by(f64::total_cmp);
            for (from, to) in cuts.iter().zip(cuts.iter().skip(1)) {
                if to - from <= EPS {
                    continue;
                }
                let middle = along(p, q, (from + to) / 2.0);
                if !on_boundary(middle, b, tolerance) {
                    if inside(middle, b) {
                        within = true;
                    } else {
                        outside = true;
                    }
                }
            }
        }
        within && outside
    };
    straddles(a, b) || straddles(b, a)
}

/// A line arrangement is deliberately bounded: intersections and directed edges grow
/// quadratically. Larger arrangements keep the existing refusal.
pub(super) const MAX_LINES: usize = 128;
const MAX_SELECTION_DEPTH: usize = 64;
const MAX_EDGES: usize = 16_384;
const MAX_POINTS: usize = 2048;
const EPS: f64 = 1e-8;
/// The largest distance between two curve ends of one ring, in the sketch's unit (mm).
const RING_JOIN: f64 = 1e-6;

/// How far from both of its ends, as a share of its length, a line must be met to be crossed
/// there: nearer, the two only touch.
const BETWEEN_ENDS: f64 = 1e-6;

struct Segment<'a> {
    id: &'a str,
    a: P2,
    b: P2,
    cuts: Vec<f64>,
}

fn determinant(a: P2, b: P2) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}

fn subtract(a: P2, b: P2) -> P2 {
    [a[0] - b[0], a[1] - b[1]]
}

fn along(a: P2, b: P2, t: f64) -> P2 {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
}

/// Parameters at an intersection, including endpoints. Collinear overlapping lines
/// cannot be matched uniquely by source ids and are refused.
fn intersection(a: P2, b: P2, c: P2, d: P2) -> Result<Option<(f64, f64)>, ()> {
    let u = subtract(b, a);
    let v = subtract(d, c);
    let offset = subtract(c, a);
    let denominator = determinant(u, v);
    let length = u[0].hypot(u[1]);
    let other_length = v[0].hypot(v[1]);
    if length <= EPS || other_length <= EPS {
        return Err(());
    }
    if denominator.abs() <= EPS * length * other_length {
        if determinant(offset, u).abs() <= EPS * length {
            let t = |p: P2| {
                let delta = subtract(p, a);
                (delta[0] * u[0] + delta[1] * u[1]) / (length * length)
            };
            if t(c).max(t(d)).min(1.0) - t(c).min(t(d)).max(0.0) > EPS {
                return Err(());
            }
        }
        return Ok(None);
    }
    let t = determinant(offset, v) / denominator;
    let s = determinant(offset, u) / denominator;
    Ok(
        ((-EPS..=1.0 + EPS).contains(&t) && (-EPS..=1.0 + EPS).contains(&s))
            .then(|| (t.clamp(0.0, 1.0), s.clamp(0.0, 1.0))),
    )
}

/// Follow one source loop, including retraced curves, for even-odd membership tests.
fn polygon(members: &[Value], entities: &[&Value]) -> Option<Vec<P2>> {
    Some(sampled_loop_ring(members, entities, false)?.0)
}

pub(super) fn sampled_loop_ring(
    members: &[Value],
    entities: &[&Value],
    refined: bool,
) -> Option<(Vec<P2>, f64)> {
    if members.len() > MAX_LINES {
        return None;
    }
    let mut out = Vec::new();
    let mut error: f64 = 0.0;
    for member in members {
        let id = member.get("entity")?.as_str()?;
        let entity = entities
            .iter()
            .find(|entity| entity.get("id").and_then(Value::as_str) == Some(id))?;
        let mut points = samples_at(entity, refined)?;
        if refined {
            let geometry = entity.get("geometry")?;
            let sweep = if geometry.get("kind")?.as_str()? == "arc" {
                (number(geometry.get("end_angle"))? - number(geometry.get("start_angle"))?).abs()
            } else {
                std::f64::consts::TAU
            };
            error = error.max(chord_error(geometry, sweep, points.len())?);
        }
        if member.get("reversed").and_then(Value::as_bool) == Some(true) {
            points.reverse();
        }
        if let (Some(&last), Some(&first)) = (out.last(), points.first()) {
            if super::sketch::distance(last, first) > EPS {
                return None;
            }
        }
        out.extend(points);
        if out.len() > MAX_POINTS {
            return None;
        }
    }
    let (&first, &last) = (out.first()?, out.last()?);
    if out.len() < 3 || super::sketch::distance(first, last) > EPS {
        return None;
    }
    out.dedup_by(|a, b| super::sketch::distance(*a, *b) <= EPS);
    out.pop();
    (out.len() >= 3).then_some((out, error + 2.0 * EPS))
}

/// Whether a source loop has intersections beyond adjacent endpoints.
pub(super) fn crossed_loop(members: &[Value], entities: &[&Value]) -> bool {
    polygon(members, entities).is_some_and(|ring| self_crossing(&ring))
}

/// How cadmpeg's SolidWorks reader names the curves of an outline it joins itself, point after
/// point in the order the file stores the points. Curves the file states with their own ends
/// are named otherwise.
const JOINED_IN_STORED_ORDER: &str = ":sketch-entity#compact:";

fn joined_in_stored_order(entity: &Value) -> bool {
    entity
        .get("id")
        .and_then(Value::as_str)
        .is_some_and(|id| id.contains(JOINED_IN_STORED_ORDER))
}

/// Whether lines the reader joined in stored order cross between their ends. A file can store
/// the corners of a rectangle in another order than its outline runs, which turns the rectangle
/// into a bow tie. Lines that only touch, an end on another line included, are left alone, and
/// so are crossing lines whose ends the file states: those were drawn that way. Construction
/// counts too: a side joined to the wrong corner is wrong whatever it is drawn as.
pub(super) fn corners_out_of_order(entities: &[&Value]) -> bool {
    let lines: Vec<(P2, P2)> = entities
        .iter()
        .filter(|entity| joined_in_stored_order(entity))
        .filter_map(|entity| {
            let geometry = entity.get("geometry")?;
            (geometry.get("kind")?.as_str()? == "line").then_some(())?;
            Some((
                super::sketch::p2(geometry.get("start"))?,
                super::sketch::p2(geometry.get("end"))?,
            ))
        })
        .take(MAX_EDGES)
        .collect();
    let between_ends = |t: f64| (BETWEEN_ENDS..=1.0 - BETWEEN_ENDS).contains(&t);
    lines.iter().enumerate().any(|(index, &(a, b))| {
        lines.iter().skip(index + 1).any(|&(c, d)| {
            matches!(intersection(a, b, c, d), Ok(Some((t, s))) if between_ends(t) && between_ends(s))
        })
    })
}

/// The native kinds of SolidWorks relations that hold one line horizontal or vertical.
const HORIZONTAL: &str = "sldprt:sketch-relation:4";
const VERTICAL: &str = "sldprt:sketch-relation:5";

/// A direction along a sketch axis, as a typed relation and as the reader's own kind names it.
#[derive(Clone, Copy)]
struct Direction {
    typed: &'static str,
    native: &'static str,
}

const ALONG_U: Direction = Direction {
    typed: "horizontal",
    native: HORIZONTAL,
};
const ALONG_V: Direction = Direction {
    typed: "vertical",
    native: VERTICAL,
};

/// A rectangle joined in stored order: which of its lines get other ends, and which side its
/// loop then runs backwards.
struct Restored {
    sketch: String,
    name: String,
    moved: [(String, P2, P2); 2],
    /// The only relation that may name a diagonal: the direction both diagonals get.
    diagonals: Direction,
    backwards: String,
    /// The loop to state, for a sketch that states none.
    unstated: Option<Vec<Value>>,
}

/// Puts the corners of rectangles the reader joined in stored order (see
/// [`corners_out_of_order`]) back in the order their outline runs, and names those sketches.
/// Nothing is guessed: the sketch must be one loop of exactly four such lines, two of them sides
/// of one rectangle along the sketch axes and the other two its diagonals, and the file must
/// hold exactly two lines horizontal and two vertical.
///
/// The two sides keep their names and ends, so whatever refers to them still means the same
/// line. Which of the other two sides a diagonal's name belongs to is not known, so nothing may
/// refer to a diagonal. Any other crossed outline is left as it is, and refused later.
pub(super) fn restore_rectangles(document: &mut Value) -> Vec<String> {
    let Some(model) = document.get("model") else {
        return Vec::new();
    };
    let restored: Vec<Restored> = rows(model, "sketches")
        .filter_map(|sketch| restored_rectangle(sketch, model))
        .filter(|found| {
            !found.moved.iter().any(|(id, ..)| {
                ["model", "design", "geometry"]
                    .iter()
                    .filter_map(|part| document.get(part))
                    .any(|part| refers_to(part, id, found.diagonals))
            })
        })
        .collect();
    let Some(model) = document.get_mut("model") else {
        return Vec::new();
    };
    let mut names = Vec::with_capacity(restored.len());
    for found in restored {
        for (id, start, end) in found.moved {
            if let Some(entity) = row_mut(model, "sketch_entities", &id) {
                entity.insert(
                    "geometry".to_owned(),
                    json!({"kind": "line", "start": {"u": start[0], "v": start[1]},
                        "end": {"u": end[0], "v": end[1]}}),
                );
                // The points it named were the ends of the line as it was joined.
                entity.remove("endpoint_refs");
            }
        }
        if let Some(sketch) = row_mut(model, "sketches", &found.sketch) {
            if let Some(ring) = found.unstated {
                sketch.insert("profiles".to_owned(), json!([ring]));
            }
            if let Some(profiles) = sketch.get_mut("profiles") {
                run_backwards(profiles, &found.backwards);
            }
        }
        names.push(found.name);
    }
    names
}

/// States the loops of a sketch that states none, where its curves are closed rings of lines,
/// arcs and circles and one ring lies inside another. A feature that takes the whole sketch then
/// names its holes, which the selector `all` would fill.
pub(super) fn state_nested_loops(document: &mut Value) {
    let Some(model) = document.get_mut("model") else {
        return;
    };
    let found: Vec<(String, Vec<Value>)> = rows(model, "sketches")
        .filter(|sketch| {
            sketch
                .get("profiles")
                .and_then(Value::as_array)
                .is_none_or(Vec::is_empty)
        })
        .filter_map(|sketch| {
            let id = sketch.get("id")?.as_str()?;
            let entities: Vec<&Value> = rows(model, "sketch_entities")
                .filter(|entity| {
                    entity.get("sketch").and_then(Value::as_str) == Some(id)
                        && entity.get("construction").and_then(Value::as_bool) != Some(true)
                })
                .collect();
            let rings = closed_rings(&entities)?;
            let wanted: Vec<usize> = (0..rings.len()).collect();
            nesting(&json!({ "profiles": &rings }), &entities, &wanted)?;
            Some((id.to_owned(), rings))
        })
        .collect();
    for (id, rings) in found {
        if let Some(sketch) = row_mut(model, "sketches", &id) {
            sketch.insert("profiles".to_owned(), Value::Array(rings));
        }
    }
}

/// The closed rings of the curves, or `None` where a curve is of another kind, an end is open, or
/// more than two curves meet in one point.
fn closed_rings(entities: &[&Value]) -> Option<Vec<Value>> {
    let near = |a: P2, b: P2| (a[0] - b[0]).hypot(a[1] - b[1]) <= RING_JOIN;
    let mut rings = Vec::new();
    let mut open: BTreeMap<&str, [P2; 2]> = BTreeMap::new();
    for entity in entities {
        let geometry = entity.get("geometry")?;
        let id = entity.get("id")?.as_str()?;
        match geometry.get("kind")?.as_str()? {
            "point" | "reference_line" => {}
            "circle" => rings.push(json!([{"entity": id, "reversed": false}])),
            "line" => {
                let start = super::sketch::p2(geometry.get("start"))?;
                let end = super::sketch::p2(geometry.get("end"))?;
                open.insert(id, [start, end]);
            }
            "arc" => {
                let [u, v] = super::sketch::p2(geometry.get("center"))?;
                let radius = number(geometry.get("radius"))?;
                let at = |angle: f64| [u + radius * angle.cos(), v + radius * angle.sin()];
                let start = number(geometry.get("start_angle"))?;
                let end = number(geometry.get("end_angle"))?;
                open.insert(id, [at(start), at(end)]);
            }
            _ => return None,
        }
    }
    while let Some((id, [start, mut at])) = open.pop_first() {
        let mut ring = vec![json!({"entity": id, "reversed": false})];
        while !near(at, start) {
            let joined: Vec<(&str, bool, P2)> = open
                .iter()
                .filter_map(|(id, [a, b])| {
                    if near(*a, at) {
                        Some((*id, false, *b))
                    } else if near(*b, at) {
                        Some((*id, true, *a))
                    } else {
                        None
                    }
                })
                .collect();
            let [(id, reversed, end)] = joined.as_slice() else {
                return None;
            };
            open.remove(id);
            ring.push(json!({"entity": id, "reversed": reversed}));
            at = *end;
        }
        rings.push(Value::Array(ring));
    }
    (2..=MAX_LINES).contains(&rings.len()).then_some(rings)
}

fn rows<'a>(model: &'a Value, arena: &str) -> impl Iterator<Item = &'a Value> {
    model
        .get(arena)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
}

fn row_mut<'a>(
    model: &'a mut Value,
    arena: &str,
    id: &str,
) -> Option<&'a mut serde_json::Map<String, Value>> {
    model
        .get_mut(arena)?
        .as_array_mut()?
        .iter_mut()
        .find(|row| row.get("id").and_then(Value::as_str) == Some(id))?
        .as_object_mut()
}

/// Reverses the use of `entity` in a profile loop.
fn run_backwards(profiles: &mut Value, entity: &str) {
    match profiles {
        Value::Array(items) => items
            .iter_mut()
            .for_each(|item| run_backwards(item, entity)),
        Value::Object(fields) => {
            if fields.get("entity").and_then(Value::as_str) == Some(entity) {
                fields.insert("reversed".to_owned(), Value::Bool(true));
            } else {
                fields
                    .values_mut()
                    .for_each(|item| run_backwards(item, entity));
            }
        }
        _ => {}
    }
}

/// Whether the constraint `row` states no more about the line `id` than that it runs `along`:
/// typed or in the reader's own kind, as a model row (`definition`) or a design row (`relation`).
fn states_direction(row: &Value, id: &str, along: Direction) -> bool {
    let text = |at: &str| row.pointer(at).and_then(Value::as_str);
    text("/definition/native_kind") == Some(along.native)
        || text("/relation/value/kind") == Some(along.native)
        || text("/definition/kind") == Some(along.typed) && text("/definition/entity") == Some(id)
        // With a second operand it relates two points, not the line's own direction.
        || text("/relation/kind") == Some(along.typed)
            && text("/relation/value/a/value") == Some(id)
            && row.pointer("/relation/value/b").is_none()
}

/// Whether anything in `part` names the sketch entity `id`, alone or inside a longer name, other
/// than the entity's own row, the loops of the sketches, and a relation that only states the
/// line runs `along`.
fn refers_to(part: &Value, id: &str, along: Direction) -> bool {
    let named = |text: &str| {
        text.match_indices(id).any(|(at, _)| {
            !text
                .get(at + id.len()..)
                .is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit()))
        })
    };
    fn any_text(value: &Value, named: &impl Fn(&str) -> bool) -> bool {
        match value {
            Value::String(text) => named(text),
            Value::Array(items) => items.iter().any(|item| any_text(item, named)),
            Value::Object(fields) => fields
                .iter()
                .any(|(key, item)| named(key) || any_text(item, named)),
            _ => false,
        }
    }
    let Some(arenas) = part.as_object() else {
        return any_text(part, &named);
    };
    arenas.iter().any(|(arena, rows)| {
        let (Some(rows), "sketch_entities" | "sketches" | "sketch_constraints") =
            (rows.as_array(), arena.as_str())
        else {
            return any_text(rows, &named);
        };
        rows.iter().any(|row| {
            let Some(fields) = row.as_object() else {
                return any_text(row, &named);
            };
            if arena == "sketch_entities" && fields.get("id").and_then(Value::as_str) == Some(id) {
                return false;
            }
            if arena == "sketch_constraints" && states_direction(row, id, along) {
                return false;
            }
            fields.iter().any(|(key, item)| {
                !(arena == "sketches" && matches!(key.as_str(), "profiles" | "loops"))
                    && any_text(item, &named)
            })
        })
    })
}

fn restored_rectangle(sketch: &Value, model: &Value) -> Option<Restored> {
    let id = sketch.get("id")?.as_str()?;
    let of_sketch = |row: &&Value| row.get("sketch").and_then(Value::as_str) == Some(id);
    let entities: Vec<&Value> = rows(model, "sketch_entities").filter(of_sketch).collect();
    let stated = loops(sketch);
    // A design states no loop for a sketch of lines alone: follow the joined lines end to start.
    let recovered = if stated.is_empty() {
        let joined: Vec<&Value> = entities
            .iter()
            .copied()
            .filter(|entity| joined_in_stored_order(entity))
            .collect();
        super::infer::line_rings::recover(&joined)
    } else {
        None
    };
    let rings = match &recovered {
        Some(found) => loops(found),
        None => stated,
    };
    let [ring] = *rings.as_slice() else {
        return None;
    };
    let members: [&str; 4] = ring
        .iter()
        .map(|member| {
            let forward = member.get("reversed").and_then(Value::as_bool) != Some(true);
            member
                .get("entity")
                .and_then(Value::as_str)
                .filter(|_| forward)
        })
        .collect::<Option<Vec<_>>>()?
        .try_into()
        .ok()?;
    let joined: Vec<&Value> = members
        .iter()
        .map(|member| entity_named(&entities, member))
        .collect::<Option<_>>()?;
    let solid = |entity: &&&Value| {
        joined_in_stored_order(entity)
            && entity.get("construction").and_then(Value::as_bool) != Some(true)
    };
    // The loop is all the reader joined in this sketch, and every side of it is solid.
    if joined.iter().filter(solid).count() != 4
        || entities
            .iter()
            .filter(|entity| joined_in_stored_order(entity))
            .count()
            != 4
        || !corners_out_of_order(&joined)
    {
        return None;
    }
    // A relation its line satisfies arrives typed; one a diagonal breaks keeps its source kind.
    let held = |typed: &str, native: &str| {
        rows(model, "sketch_constraints")
            .filter(of_sketch)
            .filter_map(|row| row.get("definition"))
            .filter(|definition| {
                let kind = definition.get("kind").and_then(Value::as_str);
                kind == Some(typed) && definition.get("entity").is_some()
                    || definition.get("native_kind").and_then(Value::as_str) == Some(native)
            })
            .count()
    };
    if held(ALONG_U.typed, ALONG_U.native) != 2 || held(ALONG_V.typed, ALONG_V.native) != 2 {
        return None;
    }
    let lines: [(&str, P2, P2); 4] = members
        .iter()
        .zip(&joined)
        .map(|(member, entity)| {
            Some((
                *member,
                super::sketch::p2(entity.pointer("/geometry/start"))?,
                super::sketch::p2(entity.pointer("/geometry/end"))?,
            ))
        })
        .collect::<Option<Vec<_>>>()?
        .try_into()
        .ok()?;
    // Sides and diagonals take turns: the loop starts with either.
    let [a, b, c, d] = lines;
    let (side, from, other, to) = [(a, b, c, d), (b, c, d, a)]
        .into_iter()
        .find(|(side, from, other, to)| sides_of_one_rectangle(*side, *from, *other, *to))?;
    // The loop ran side, diagonal, side, diagonal. With the second side run backwards, each
    // diagonal keeps the corner it shares with the first side and ends at the second's other one.
    Some(Restored {
        sketch: id.to_owned(),
        name: sketch
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or(id)
            .to_owned(),
        moved: [
            (from.0.to_owned(), side.2, other.2),
            (to.0.to_owned(), other.1, side.1),
        ],
        backwards: other.0.to_owned(),
        // The diagonals become the sides across the two that stay.
        diagonals: if (side.1[1] - side.2[1]).abs() <= EPS {
            ALONG_V
        } else {
            ALONG_U
        },
        unstated: recovered.is_some().then(|| {
            members
                .iter()
                .map(|member| json!({"entity": member, "reversed": false}))
                .collect()
        }),
    })
}

/// Whether, in the loop `side`, `from`, `other`, `to`, the first and third lines are opposite
/// sides of a rectangle along the sketch axes and the other two its diagonals.
fn sides_of_one_rectangle(
    side: (&str, P2, P2),
    from: (&str, P2, P2),
    other: (&str, P2, P2),
    to: (&str, P2, P2),
) -> bool {
    let same = |p: P2, q: P2| super::sketch::distance(p, q) <= EPS;
    let level = |p: f64, q: f64| (p - q).abs() <= EPS;
    let ([u0, v0], [u1, v1]) = (side.1, side.2);
    // The second side runs the same way as the first, straight across from it.
    let ([u2, v2], [u3, v3]) = (other.1, other.2);
    let across = level(u0, u2) && level(u1, u3) && level(v0, v1) && level(v2, v3)
        || level(v0, v2) && level(v1, v3) && level(u0, u1) && level(u2, u3);
    across
        && same(side.2, from.1)
        && same(from.2, other.1)
        && same(other.2, to.1)
        && same(to.2, side.1)
}

/// Whether two closed rings cross or run along each other: some edge of one meets an edge of
/// the other. Two holes of one region that do (a nut pocket drawn over a bolt hole) bound one
/// hole together, so neither ring is a boundary SolidCraft finds on its own.
pub(super) fn rings_cross(a: &[P2], b: &[P2]) -> bool {
    edges(a).any(|(p, q)| {
        edges(b).any(|(r, s)| !intersection(p, q, r, s).is_ok_and(|hit| hit.is_none()))
    })
}

/// Follow one simple perimeter of exact emitted lines. Share the bounded arrangement
/// limits and intersection checks with profile selection. Collinear neighbors are refused
/// because SolidCraft can merge them into one edge, changing the historical edge endpoints.
pub(super) fn line_ring(lines: &[(P2, P2)]) -> Option<Vec<P2>> {
    if !(3..=MAX_LINES).contains(&lines.len()) {
        return None;
    }
    let &(first, mut end) = lines.first()?;
    let mut remaining: Vec<_> = lines.iter().copied().skip(1).collect();
    let mut ring = vec![first];
    while !remaining.is_empty() {
        ring.push(end);
        let mut matches = remaining.iter().enumerate().filter_map(|(i, &(a, b))| {
            if super::sketch::distance(end, a) <= EPS {
                Some((i, b))
            } else if super::sketch::distance(end, b) <= EPS {
                Some((i, a))
            } else {
                None
            }
        });
        let (index, next) = matches.next()?;
        if matches.next().is_some() {
            return None;
        }
        remaining.swap_remove(index);
        end = next;
    }
    if super::sketch::distance(end, first) > EPS || self_crossing(&ring) {
        return None;
    }
    for ((a, b), &c) in edges(&ring).zip(ring.iter().cycle().skip(2)) {
        let u = subtract(b, a);
        let v = subtract(c, b);
        if super::sketch::distance(a, b) <= EPS
            || determinant(u, v).abs() <= EPS * u[0].hypot(u[1]) * v[0].hypot(v[1])
        {
            return None;
        }
    }
    (signed_area(edges(&ring)).abs() > EPS * EPS).then_some(ring)
}

/// Signed area relative to the first vertex, avoiding cancellation when a small
/// perimeter is far from the sketch origin. The edge order determines the sign.
pub(super) fn signed_area(lines: impl IntoIterator<Item = (P2, P2)>) -> f64 {
    let mut lines = lines.into_iter();
    let Some((origin, _)) = lines.next() else {
        return 0.0;
    };
    lines
        .map(|(a, b)| determinant(subtract(a, origin), subtract(b, origin)))
        .sum::<f64>()
        / 2.0
}

/// Whether a ring meets itself only at one vertex where a hole touches its outer boundary from
/// inside, as a circle tangent to a side of the square it lies in: the ring visits that vertex
/// twice, every contact between its non-adjacent edges is at that vertex, the two loops either
/// side of it are each simple, and exactly one of them lies inside the other. Two loops that
/// touch from outside, a real crossing, or a second contact anywhere else is not a pinch.
fn single_inner_pinch(ring: &[P2], tolerance: f64) -> Option<P2> {
    let n = ring.len();
    let mut pinch = None;
    for (i, a) in ring.iter().enumerate() {
        for (j, b) in ring.iter().enumerate().skip(i + 2) {
            if (i == 0 && j + 1 == n) || super::sketch::distance(*a, *b) > tolerance {
                continue;
            }
            if pinch.is_some() {
                return None;
            }
            pinch = Some((i, j));
        }
    }
    let (i, j) = pinch?;
    let at = *ring.get(i)?;
    for (k, (a, b)) in edges(ring).enumerate() {
        for (l, (c, d)) in edges(ring).enumerate().skip(k + 1) {
            if l == k + 1 || (k == 0 && l + 1 == n) {
                continue;
            }
            match intersection(a, b, c, d) {
                Ok(None) => {}
                Ok(Some((t, _))) if super::sketch::distance(along(a, b, t), at) <= tolerance => {}
                _ => return None,
            }
        }
    }
    let first = ring.get(i..j)?;
    let second: Vec<P2> = ring
        .get(j..)?
        .iter()
        .chain(ring.get(..i)?)
        .copied()
        .collect();
    if first.len() < 3 || second.len() < 3 || self_crossing(first) || self_crossing(&second) {
        return None;
    }
    // Each loop must have a vertex clear of the pinch to test, or the test proves nothing.
    let within = |inner: &[P2], outer: &[P2]| {
        let mut tested = inner
            .iter()
            .filter(|p| super::sketch::distance(**p, at) > tolerance)
            .peekable();
        tested.peek().is_some()
            && tested.all(|p| inside(*p, outer) && !on_boundary(*p, outer, tolerance))
    };
    (within(first, &second) != within(&second, first)).then_some(at)
}

/// Whether the curves of a ring's boundary uses meet each other, on their exact geometry, only
/// where consecutive uses join and at the pinch `at`. The sampled ring can't show a second
/// tangency that falls between its samples; this can. Each use is the part of its curve its
/// parameter range covers under `reading`; a use that is no line, arc or circle refuses.
fn contacts_only_at(
    uses: &[Value],
    entities: &[&Value],
    reading: fn(f64) -> f64,
    at: P2,
    tolerance: f64,
) -> bool {
    let Some(pieces) = uses
        .iter()
        .map(|use_| use_piece(use_, entities, reading))
        .collect::<Option<Vec<_>>>()
    else {
        return false;
    };
    let n = pieces.len();
    for (k, a) in pieces.iter().enumerate() {
        for (l, b) in pieces.iter().enumerate().skip(k + 1) {
            let adjacent = l == k + 1 || (k == 0 && l + 1 == n);
            // Consecutive uses may meet only where they join: an end of one that the other
            // also ends at, within the ring's closing tolerance. Not at either far end.
            let joins: Vec<P2> = if adjacent {
                a.ends()
                    .into_iter()
                    .filter(|end| {
                        b.ends()
                            .iter()
                            .any(|other| super::sketch::distance(*end, *other) <= RING_CLOSES)
                    })
                    .collect()
            } else {
                Vec::new()
            };
            let allowed = |p: &P2| {
                super::sketch::distance(*p, at) <= tolerance
                    || joins
                        .iter()
                        .any(|join| super::sketch::distance(*p, *join) <= RING_CLOSES)
            };
            if !meetings(*a, *b, tolerance).iter().all(allowed) {
                return false;
            }
        }
    }
    true
}

/// The exact part of its curve one boundary use covers, as [`use_samples_at`] reads it.
fn use_piece(use_: &Value, entities: &[&Value], reading: fn(f64) -> f64) -> Option<Piece> {
    let geometry = entity_named(entities, use_.get("entity")?.as_str()?)?.get("geometry")?;
    let (from, to) = range(use_)?;
    match geometry.get("kind")?.as_str()? {
        "line" => {
            let start = super::sketch::p2(geometry.get("start"))?;
            let end = super::sketch::p2(geometry.get("end"))?;
            Some(Piece::Line(along(start, end, from), along(start, end, to)))
        }
        "arc" | "circle" => {
            let (a, b) = (reading(from), reading(to));
            let sweep = (b - a).abs();
            (sweep <= std::f64::consts::TAU + EPS).then_some(Piece::Arc(
                super::sketch::p2(geometry.get("center"))?,
                number(geometry.get("radius"))?,
                a.min(b),
                sweep.min(std::f64::consts::TAU),
            ))
        }
        _ => None,
    }
}

fn self_crossing(ring: &[P2]) -> bool {
    for (i, (a, b)) in edges(ring).enumerate() {
        for (j, (c, d)) in edges(ring).enumerate().skip(i + 1) {
            if j == i + 1 || (i == 0 && j + 1 == ring.len()) {
                continue;
            }
            if !intersection(a, b, c, d).is_ok_and(|hit| hit.is_none()) {
                return true;
            }
        }
    }
    false
}

/// A line or arc of a source loop, for the exact self-crossing test.
#[derive(Clone, Copy)]
enum Piece {
    Line(P2, P2),
    /// Center, radius, start angle, sweep (a full turn for a circle).
    Arc(P2, f64, f64, f64),
}

impl Piece {
    fn of(entity: &Value) -> Option<Piece> {
        let geometry = entity.get("geometry")?;
        match geometry.get("kind")?.as_str()? {
            "line" => Some(Piece::Line(
                super::sketch::p2(geometry.get("start"))?,
                super::sketch::p2(geometry.get("end"))?,
            )),
            "arc" => {
                let start = number(geometry.get("start_angle"))?;
                let end = number(geometry.get("end_angle"))?;
                Some(Piece::Arc(
                    super::sketch::p2(geometry.get("center"))?,
                    number(geometry.get("radius"))?,
                    start.min(end),
                    (end - start).abs(),
                ))
            }
            "circle" => Some(Piece::Arc(
                super::sketch::p2(geometry.get("center"))?,
                number(geometry.get("radius"))?,
                0.0,
                std::f64::consts::TAU,
            )),
            _ => None,
        }
    }

    fn ends(self) -> [P2; 2] {
        match self {
            Piece::Line(a, b) => [a, b],
            Piece::Arc(c, r, start, sweep) => [
                [c[0] + r * start.cos(), c[1] + r * start.sin()],
                [
                    c[0] + r * (start + sweep).cos(),
                    c[1] + r * (start + sweep).sin(),
                ],
            ],
        }
    }

    /// Whether a point already known to lie on the curve's circle is within the arc.
    fn holds_angle_of(self, p: P2, tol: f64) -> bool {
        match self {
            Piece::Line(..) => true,
            Piece::Arc(c, r, start, sweep) => {
                if sweep >= std::f64::consts::TAU - 1e-12 {
                    return true;
                }
                let angle = (p[1] - c[1]).atan2(p[0] - c[0]);
                let offset = (angle - start).rem_euclid(std::f64::consts::TAU);
                let slack = tol / r.abs().max(tol);
                offset <= sweep + slack || offset >= std::f64::consts::TAU - slack
            }
        }
    }

    /// Whether a point on the curve's line is within the segment.
    fn holds_along(self, p: P2, tol: f64) -> bool {
        match self {
            Piece::Line(a, b) => {
                let u = subtract(b, a);
                let length = u[0].hypot(u[1]);
                if length <= tol {
                    return false;
                }
                let t = ((p[0] - a[0]) * u[0] + (p[1] - a[1]) * u[1]) / length;
                (-tol..=length + tol).contains(&t)
            }
            arc => arc.holds_angle_of(p, tol),
        }
    }
}

/// Points where two pieces meet, to within `tol`. Overlapping lines or arcs give the ends
/// of the shared stretch.
fn meetings(a: Piece, b: Piece, tol: f64) -> Vec<P2> {
    let mut out = Vec::new();
    match (a, b) {
        (Piece::Line(p, q), Piece::Line(r, s)) => {
            let u = subtract(q, p);
            let v = subtract(s, r);
            let offset = subtract(r, p);
            let denominator = determinant(u, v);
            let (lu, lv) = (u[0].hypot(u[1]), v[0].hypot(v[1]));
            if lu <= tol || lv <= tol {
                return out;
            }
            if denominator.abs() <= 1e-12 * lu * lv {
                // Parallel: they meet only when collinear.
                if determinant(offset, u).abs() / lu <= tol {
                    for point in [p, q, r, s] {
                        if a.holds_along(point, tol) && b.holds_along(point, tol) {
                            out.push(point);
                        }
                    }
                }
                return out;
            }
            let t = determinant(offset, v) / denominator;
            let point = along(p, q, t);
            if a.holds_along(point, tol) && b.holds_along(point, tol) {
                out.push(point);
            }
        }
        (line @ Piece::Line(p, q), Piece::Arc(c, r, ..))
        | (Piece::Arc(c, r, ..), line @ Piece::Line(p, q)) => {
            let arc = if matches!(a, Piece::Arc(..)) { a } else { b };
            let u = subtract(q, p);
            let length = u[0].hypot(u[1]);
            if length <= tol {
                return out;
            }
            let unit = [u[0] / length, u[1] / length];
            let to = subtract(p, c);
            let half = to[0] * unit[0] + to[1] * unit[1];
            let rest = to[0] * to[0] + to[1] * to[1] - r * r;
            let discriminant = half * half - rest;
            // A tangent line has a discriminant near zero; its root is repeated.
            let reach = r.abs() * tol;
            if discriminant < -(2.0 * reach.max(tol * tol)) {
                return out;
            }
            let root = discriminant.max(0.0).sqrt();
            let roots = if root <= tol {
                vec![-half]
            } else {
                vec![-half - root, -half + root]
            };
            for t in roots {
                let point = [p[0] + unit[0] * t, p[1] + unit[1] * t];
                if line.holds_along(point, tol) && arc.holds_angle_of(point, tol) {
                    out.push(point);
                }
            }
        }
        (Piece::Arc(c1, r1, ..), Piece::Arc(c2, r2, ..)) => {
            let d = subtract(c2, c1);
            let distance = d[0].hypot(d[1]);
            if distance <= tol {
                if (r1 - r2).abs() <= tol {
                    for point in a.ends().into_iter().chain(b.ends()) {
                        if a.holds_angle_of(point, tol) && b.holds_angle_of(point, tol) {
                            out.push(point);
                        }
                    }
                }
                return out;
            }
            if distance > r1.abs() + r2.abs() + tol || distance < (r1.abs() - r2.abs()).abs() - tol
            {
                return out;
            }
            let x = (distance * distance + r1 * r1 - r2 * r2) / (2.0 * distance);
            let height = (r1 * r1 - x * x).max(0.0).sqrt();
            let base = [c1[0] + d[0] * x / distance, c1[1] + d[1] * x / distance];
            let side = [-d[1] / distance * height, d[0] / distance * height];
            let candidates = if height <= tol {
                vec![base]
            } else {
                vec![
                    [base[0] + side[0], base[1] + side[1]],
                    [base[0] - side[0], base[1] - side[1]],
                ]
            };
            for point in candidates {
                if a.holds_angle_of(point, tol) && b.holds_angle_of(point, tol) {
                    out.push(point);
                }
            }
        }
    }
    out
}

/// Whether a source loop made of lines and arcs crosses itself: two of its curves, other than
/// a curve and its own retrace, meet at a point that is not the endpoint they share where the
/// loop passes from one to the other. This is how several selected regions arrive when the
/// decoder merges them into one loop. A loop with any other kind of curve gives `false`.
pub(super) fn merged_regions(members: &[Value], entities: &[&Value]) -> bool {
    let mut pieces = Vec::with_capacity(members.len());
    for member in members {
        let Some(id) = member.get("entity").and_then(Value::as_str) else {
            return false;
        };
        let Some(entity) = entities
            .iter()
            .find(|entity| entity.get("id").and_then(Value::as_str) == Some(id))
        else {
            return false;
        };
        let Some(piece) = Piece::of(entity) else {
            return false;
        };
        pieces.push((id, piece));
    }
    // A curve the loop runs along twice (there and back) is a cut inside the loop, which the
    // region split handles; it does not mean regions were merged. Leave such curves out, so the
    // curves on either side of a cut still count as neighbors.
    let counts = pieces
        .iter()
        .fold(BTreeMap::<&str, usize>::new(), |mut counts, (id, _)| {
            *counts.entry(*id).or_default() += 1;
            counts
        });
    pieces.retain(|(id, _)| counts.get(id).copied() == Some(1));
    let mut low = [f64::MAX; 2];
    let mut high = [f64::MIN; 2];
    for (_, piece) in &pieces {
        let (centre, reach) = match *piece {
            Piece::Line(..) => ([0.0; 2], 0.0),
            Piece::Arc(c, r, ..) => (c, r.abs()),
        };
        let points: Vec<P2> = match *piece {
            Piece::Line(a, b) => vec![a, b],
            Piece::Arc(..) => vec![
                [centre[0] - reach, centre[1] - reach],
                [centre[0] + reach, centre[1] + reach],
            ],
        };
        for [x, y] in points {
            low = [low[0].min(x), low[1].min(y)];
            high = [high[0].max(x), high[1].max(y)];
        }
    }
    let tol = ((high[0] - low[0]).hypot(high[1] - low[1]) * 1e-9).max(1e-12);
    let count = pieces.len();
    for i in 0..count {
        for j in i + 1..count {
            let (Some(&(id_a, a)), Some(&(id_b, b))) = (pieces.get(i), pieces.get(j)) else {
                return false;
            };
            if id_a == id_b {
                continue;
            }
            let adjacent = j == i + 1 || (i == 0 && j + 1 == count);
            let near = |p: P2, q: P2| super::sketch::distance(p, q) <= tol.max(1e-9);
            for point in meetings(a, b, tol.max(1e-9)) {
                let shared = adjacent
                    && a.ends().iter().any(|e| near(*e, point))
                    && b.ends().iter().any(|e| near(*e, point));
                if !shared {
                    return true;
                }
            }
        }
    }
    false
}

/// Split straight sketch curves at their intersections, then walk the left side of
/// every directed edge. Each positive-area walk bounds an atomic region. The returned
/// ids still name the original curves: SolidCraft matches their pieces on recompute.
/// Curved arrangements and indistinguishable curve sets retain the refusal.
pub(super) fn split(members: &[Value], entities: &[&Value]) -> Option<Vec<Vec<String>>> {
    let selected = polygon(members, entities)?;
    let mut segments = Vec::new();
    for entity in entities {
        if entity.get("construction").and_then(Value::as_bool) == Some(true) {
            continue;
        }
        let geometry = entity.get("geometry")?;
        match geometry.get("kind")?.as_str()? {
            "point" | "reference_line" => continue,
            "line" => {
                if segments.len() >= MAX_LINES {
                    return None;
                }
                segments.push(Segment {
                    id: entity.get("id")?.as_str()?,
                    a: super::sketch::p2(geometry.get("start"))?,
                    b: super::sketch::p2(geometry.get("end"))?,
                    cuts: vec![0.0, 1.0],
                });
            }
            // A disjoint curved loop is harmless. Use its sampled bounding box with
            // generous padding; never approximate a curved intersection as a line.
            _ => {
                let points = samples(entity)?;
                if !disjoint(&selected, &points, tolerance(&points) * 10_000.0) {
                    return None;
                }
            }
        }
    }
    for i in 0..segments.len() {
        for j in i + 1..segments.len() {
            let a = segments.get(i)?;
            let b = segments.get(j)?;
            if let Some((t, s)) = intersection(a.a, a.b, b.a, b.b).ok()? {
                segments.get_mut(i)?.cuts.push(t);
                segments.get_mut(j)?.cuts.push(s);
            }
        }
    }
    let mut points: Vec<P2> = Vec::new();
    let mut links: Vec<(usize, usize, &str)> = Vec::new();
    for segment in &mut segments {
        segment.cuts.sort_by(f64::total_cmp);
        segment.cuts.dedup_by(|a, b| (*a - *b).abs() <= EPS);
        for pair in segment.cuts.windows(2) {
            let mut vertex = |t: f64| {
                let p = along(segment.a, segment.b, t);
                if let Some(index) = points
                    .iter()
                    .position(|q| super::sketch::distance(p, *q) <= EPS)
                {
                    index
                } else {
                    points.push(p);
                    points.len() - 1
                }
            };
            let a = vertex(*pair.first()?);
            let b = vertex(*pair.get(1)?);
            if a == b || links.len() >= MAX_EDGES {
                return None;
            }
            links.push((a, b, segment.id));
            links.push((b, a, segment.id));
        }
    }
    let mut outgoing = vec![Vec::new(); points.len()];
    for (index, &(a, _, _)) in links.iter().enumerate() {
        outgoing.get_mut(a)?.push(index);
    }
    for (vertex, edges) in outgoing.iter_mut().enumerate() {
        let a = *points.get(vertex)?;
        let angle = |index: &usize| {
            let b = links
                .get(*index)
                .and_then(|(_, b, _)| points.get(*b))
                .copied()
                .unwrap_or(a);
            (b[1] - a[1]).atan2(b[0] - a[0])
        };
        edges.sort_by(|a, b| angle(a).total_cmp(&angle(b)));
    }
    // Only components connected to the source boundary belong to its arrangement.
    // Disconnected nested loops remain holes, which SolidCraft finds from the sketch.
    let source_ids: BTreeSet<&str> = members
        .iter()
        .filter_map(|member| member.get("entity")?.as_str())
        .collect();
    let mut connected = BTreeSet::new();
    let mut pending: Vec<usize> = links
        .iter()
        .filter(|(_, _, id)| source_ids.contains(id))
        .map(|(a, _, _)| *a)
        .collect();
    while let Some(vertex) = pending.pop() {
        if connected.insert(vertex) {
            for &edge in outgoing.get(vertex)? {
                pending.push(links.get(edge)?.1);
            }
        }
    }
    let mut visited = vec![false; links.len()];
    let mut faces = Vec::new();
    for start in 0..links.len() {
        if *visited.get(start)? {
            continue;
        }
        let mut edge = start;
        let mut ring = Vec::new();
        let mut ids = BTreeSet::new();
        loop {
            if *visited.get(edge)? {
                if edge != start {
                    return None;
                }
                break;
            }
            *visited.get_mut(edge)? = true;
            let &(a, b, id) = links.get(edge)?;
            ring.push(*points.get(a)?);
            ids.insert(id.to_owned());
            let exits = outgoing.get(b)?;
            let reverse = edge ^ 1;
            let index = exits.iter().position(|candidate| *candidate == reverse)?;
            edge = *exits.get((index + exits.len() - 1) % exits.len())?;
        }
        let area = edges(&ring).map(|(a, b)| determinant(a, b)).sum::<f64>();
        if area > EPS && connected.contains(&links.get(start)?.0) {
            let a = *ring.first()?;
            let b = *ring.get(1)?;
            let delta = subtract(b, a);
            let size = delta[0].hypot(delta[1]);
            let middle = along(a, b, 0.5);
            let pick = [
                middle[0] - delta[1] / size * EPS,
                middle[1] + delta[0] / size * EPS,
            ];
            faces.push((ids.into_iter().collect::<Vec<_>>(), inside(pick, &selected)));
        }
    }
    // Curve-based selections must match exactly one atomic region, including regions
    // outside the chosen source loop. Two halves sharing the same ids are ambiguous.
    let mut out = Vec::new();
    for (ids, selected) in &faces {
        if *selected {
            if faces.iter().filter(|(other, _)| other == ids).count() != 1 {
                return None;
            }
            out.push(ids.clone());
        }
    }
    (!out.is_empty()).then_some(out)
}

fn disjoint(a: &[P2], b: &[P2], padding: f64) -> bool {
    (0..2).any(|axis| {
        let bounds = |points: &[P2]| {
            points
                .iter()
                .filter_map(|p| p.get(axis))
                .fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), &p| {
                    (low.min(p), high.max(p))
                })
        };
        let (a_low, a_high) = bounds(a);
        let (b_low, b_high) = bounds(b);
        a_high + padding < b_low || b_high + padding < a_low
    })
}

/// The sketch's profile loops as polygons, when they alone bound its regions: every other curve
/// is construction, a point or a reference line, and no two loops touch, cross or coincide, so
/// the loops nest into a unique tree. `None` otherwise.
fn clear_loops(sketch: &Value, entities: &[&Value]) -> Option<Vec<Vec<P2>>> {
    if sketch.get("profiles")?.as_array()?.len() > MAX_LINES {
        return None;
    }
    let loops = loops(sketch);
    if loops.is_empty() || loops.len() > MAX_LINES {
        return None;
    }
    let boundary: BTreeSet<&str> = loops
        .iter()
        .flat_map(|members| members.iter())
        .filter_map(|member| member.get("entity")?.as_str())
        .collect();
    let construction = crossing(sketch, entities);
    for entity in entities {
        let id = entity.get("id")?.as_str()?;
        let kind = entity.get("geometry")?.get("kind")?.as_str()?;
        if !boundary.contains(id)
            && !construction.contains(id)
            && entity.get("construction").and_then(Value::as_bool) != Some(true)
            && !matches!(kind, "point" | "reference_line")
        {
            return None;
        }
    }
    let polygons = loops
        .iter()
        .map(|members| polygon(members, entities))
        .collect::<Option<Vec<_>>>()?;
    if polygons.iter().map(Vec::len).sum::<usize>() > MAX_POINTS
        || polygons.iter().any(|ring| self_crossing(ring))
    {
        return None;
    }
    // Conservative clearance covers the chord error of the sampled circular curves.
    // Touching, crossing and coincident loops cannot supply a unique nesting tree.
    for (i, a) in polygons.iter().enumerate() {
        for b in polygons.iter().skip(i + 1) {
            let clearance = tolerance(a).max(tolerance(b)) * 10_000.0;
            if edges(a).any(|(p, q)| {
                on_boundary(p, b, clearance)
                    || edges(b)
                        .any(|(r, s)| !intersection(p, q, r, s).is_ok_and(|hit| hit.is_none()))
            }) || b.iter().any(|&p| on_boundary(p, a, clearance))
            {
                return None;
            }
        }
    }
    Some(polygons)
}

/// An opaque native pick is unambiguous only when even-odd nesting leaves one
/// material region: one outer loop and its immediate holes, with no islands.
pub(super) fn single_region(sketch: &Value, entities: &[&Value]) -> Option<usize> {
    let polygons = clear_loops(sketch, entities)?;
    let mut outer = None;
    let mut regions = 0;
    for (i, ring) in polygons.iter().enumerate() {
        let p = *ring.first()?;
        let depth = polygons
            .iter()
            .enumerate()
            .filter(|(j, other)| *j != i && inside(p, other))
            .count();
        if depth % 2 == 0 {
            regions += 1;
        }
        if depth == 0 {
            outer = Some(i);
        }
    }
    (regions == 1).then_some(outer).flatten()
}

/// Every region of the sketch a native pick can name, as profile-table indices: each loop with
/// the loops directly inside it, which are its holes. A loop inside another is also a region of
/// its own (the disc inside a ring). `None` when the loops do not alone bound the regions, or
/// touch or cross, as for [`single_region`].
pub(super) fn loop_regions(sketch: &Value, entities: &[&Value]) -> Option<Vec<Vec<usize>>> {
    let polygons = clear_loops(sketch, entities)?;
    let around: Vec<Vec<usize>> = polygons
        .iter()
        .enumerate()
        .map(|(i, ring)| {
            let p = ring.first().copied();
            polygons
                .iter()
                .enumerate()
                .filter(|(j, other)| *j != i && p.is_some_and(|p| inside(p, other)))
                .map(|(j, _)| j)
                .collect()
        })
        .collect();
    let regions = around
        .iter()
        .enumerate()
        .map(|(i, containing)| {
            let mut region = vec![i];
            region.extend(
                around
                    .iter()
                    .enumerate()
                    .filter(|(_, other)| other.len() == containing.len() + 1 && other.contains(&i))
                    .map(|(j, _)| j),
            );
            region
        })
        .collect();
    Some(regions)
}

/// Resolve point picks only in a complete, separated loop arrangement. A point on
/// or near a sampled boundary cannot prove which side of the curve was selected.
pub(super) fn point_regions(
    sketch: &Value,
    entities: &[&Value],
    points: &[P2],
) -> Option<Vec<Vec<usize>>> {
    if points.is_empty() || points.len() > MAX_LINES {
        return None;
    }
    let members: BTreeSet<&str> = loops(sketch)
        .into_iter()
        .flatten()
        .filter_map(|member| member.get("entity").and_then(Value::as_str))
        .collect();
    if entities.iter().any(|entity| {
        entity.get("construction").and_then(Value::as_bool) != Some(true)
            && !matches!(
                entity.pointer("/geometry/kind").and_then(Value::as_str),
                Some("point" | "reference_line")
            )
            && !entity
                .get("id")
                .and_then(Value::as_str)
                .is_some_and(|id| members.contains(id))
    }) {
        return None;
    }
    let polygons = clear_loops(sketch, entities)?;
    let regions = loop_regions(sketch, entities)?;
    let mut selected: Vec<Vec<usize>> = Vec::new();
    for &point in points {
        if !point.iter().all(|v| v.is_finite())
            || polygons
                .iter()
                .any(|ring| on_boundary(point, ring, tolerance(ring) * 10_000.0))
        {
            return None;
        }
        let matches = regions
            .iter()
            .filter(|region| {
                region
                    .first()
                    .and_then(|i| polygons.get(*i))
                    .is_some_and(|ring| inside(point, ring))
                    && region
                        .iter()
                        .skip(1)
                        .all(|i| polygons.get(*i).is_some_and(|ring| !inside(point, ring)))
            })
            .collect::<Vec<_>>();
        let [region] = matches.as_slice() else {
            return None;
        };
        if !selected.contains(region) {
            selected.push((**region).clone());
        }
    }
    Some(selected)
}

/// The area (mm squared) of the region the source loops `wanted` (indices into the sketch's
/// profile table) bound under even-odd nesting: material minus the holes inside it. Arcs and
/// circles are followed as fine polygons. `None` when a loop cannot be followed, crosses itself,
/// or touches or crosses another selected loop.
/// Boundary ray origins for an extent proof, using the existing profile polygon sampler.
pub(super) fn selected_samples(
    sketch: &Value,
    entities: &[&Value],
    wanted: &[usize],
) -> Option<Vec<P2>> {
    let loops = loops(sketch);
    if wanted.is_empty() || wanted.len() > MAX_LINES || loops.len() > MAX_LINES {
        return None;
    }
    let rings = wanted
        .iter()
        .map(|&index| polygon(loops.get(index)?, entities))
        .collect::<Option<Vec<_>>>()?;
    let mut points = Vec::new();
    for ring in rings {
        for (a, b) in ring
            .iter()
            .zip(ring.iter().cycle().skip(1))
            .take(ring.len())
        {
            points.push(*a);
            points.push([
                (a.first()? + b.first()?) * 0.5,
                (a.get(1)? + b.get(1)?) * 0.5,
            ]);
            if points.len() > MAX_POINTS {
                return None;
            }
        }
    }
    (!points.is_empty()).then_some(points)
}

pub(super) fn selected_area(sketch: &Value, entities: &[&Value], wanted: &[usize]) -> Option<f64> {
    let loops = loops(sketch);
    if wanted.is_empty() || wanted.len() > MAX_LINES || loops.len() > MAX_LINES {
        return None;
    }
    let polygons = wanted
        .iter()
        .map(|&index| polygon(loops.get(index)?, entities))
        .collect::<Option<Vec<_>>>()?;
    if polygons.iter().map(Vec::len).sum::<usize>() > MAX_POINTS
        || polygons.iter().any(|ring| self_crossing(ring))
    {
        return None;
    }
    for (i, a) in polygons.iter().enumerate() {
        for b in polygons.iter().skip(i + 1) {
            let clearance = tolerance(a).max(tolerance(b)) * 10_000.0;
            if edges(a).any(|(p, q)| {
                on_boundary(p, b, clearance)
                    || edges(b)
                        .any(|(r, s)| !intersection(p, q, r, s).is_ok_and(|hit| hit.is_none()))
            }) || b.iter().any(|&p| on_boundary(p, a, clearance))
            {
                return None;
            }
        }
    }
    let mut total = 0.0;
    for (i, ring) in polygons.iter().enumerate() {
        let point = ring.first().copied()?;
        let depth = polygons
            .iter()
            .enumerate()
            .filter(|(j, other)| *j != i && inside(point, other))
            .count();
        let area = ring_area(ring);
        total += if depth % 2 == 0 { area } else { -area };
    }
    (total > 0.0).then_some(total)
}

/// The absolute area of a closed polygon.
pub(super) fn ring_area(ring: &[P2]) -> f64 {
    let sum: f64 = ring
        .iter()
        .zip(ring.iter().cycle().skip(1))
        .map(|(a, b)| a[0] * b[1] - b[0] * a[1])
        .sum();
    sum.abs() / 2.0
}

/// Used only for nesting; never supplies sketch geometry or area measurements. The second
/// value is how far the sampled ring can lie from its exact curves, and the third is whether
/// the loop has no spline, so that bound is only the chords of its circles and arcs.
fn nesting_boundary(members: &[Value], entities: &[&Value]) -> Option<(Vec<P2>, f64, bool)> {
    if !members.iter().any(|m| {
        m.get("entity")
            .and_then(Value::as_str)
            .and_then(|id| entity_named(entities, id))
            .and_then(|e| e.pointer("/geometry/kind"))
            .and_then(Value::as_str)
            == Some("nurbs")
    }) {
        let mut chord = 0.0_f64;
        for member in members {
            let entity = entity_named(entities, member.get("entity")?.as_str()?)?;
            let geometry = entity.get("geometry")?;
            let sweep = match geometry.get("kind")?.as_str()? {
                "arc" => (number(geometry.get("end_angle"))?
                    - number(geometry.get("start_angle"))?)
                .abs(),
                _ => std::f64::consts::TAU,
            };
            let samples = samples_at(entity, false)?.len();
            chord = chord.max(chord_error(geometry, sweep, samples)?);
        }
        return Some((polygon(members, entities)?, chord, true));
    }

    if members.len() > MAX_LINES {
        return None;
    }
    let mut ring = Vec::new();
    let mut error = 0.0_f64;
    for member in members {
        let entity = entity_named(entities, member.get("entity")?.as_str()?)?;
        let geometry = entity.get("geometry")?;
        let (mut points, bound) = if geometry.get("kind")?.as_str()? == "nurbs" {
            super::sketch::spline_boundary(geometry.get("curve"))?
        } else {
            let points = samples_at(entity, true)?;
            let sweep = if geometry.get("kind")?.as_str()? == "arc" {
                (number(geometry.get("end_angle"))? - number(geometry.get("start_angle"))?).abs()
            } else {
                std::f64::consts::TAU
            };
            let bound = chord_error(geometry, sweep, points.len())?;
            (points, bound)
        };
        error = error.max(bound);
        if member.get("reversed").and_then(Value::as_bool) == Some(true) {
            points.reverse();
        }
        if let (Some(&last), Some(&first)) = (ring.last(), points.first()) {
            if super::sketch::distance(last, first) > EPS {
                return None;
            }
        }
        ring.extend(points);
        if ring.len() > MAX_POINTS {
            return None;
        }
    }
    if super::sketch::distance(*ring.first()?, *ring.last()?) > EPS {
        return None;
    }
    ring.dedup_by(|a, b| super::sketch::distance(*a, *b) <= EPS);
    ring.pop();
    (ring.len() >= 3).then_some((ring, error + 2.0 * EPS, false))
}

/// For each of the loops `wanted`, the other wanted loops around it. `None` when the loops
/// touch, cross or cannot be followed, so no unique nesting tree exists.
fn containment(sketch: &Value, entities: &[&Value], wanted: &[usize]) -> Option<Vec<Vec<usize>>> {
    let loops = loops(sketch);
    if wanted.is_empty() || wanted.len() > MAX_LINES || loops.len() > MAX_LINES {
        return None;
    }
    let boundaries = wanted
        .iter()
        .map(|&index| nesting_boundary(loops.get(index)?, entities))
        .collect::<Option<Vec<_>>>()?;
    let polygons: Vec<_> = boundaries.iter().map(|(ring, _, _)| ring.clone()).collect();
    if polygons.iter().map(Vec::len).sum::<usize>() > MAX_POINTS
        || polygons.iter().any(|ring| self_crossing(ring))
    {
        return None;
    }
    surrounding(&boundaries)
}

/// Which of these sampled loops lie around each one, or `None` when two of them touch, cross
/// or share a boundary. Each loop is as [`nesting_boundary`] gives it.
fn surrounding(boundaries: &[(Vec<P2>, f64, bool)]) -> Option<Vec<Vec<usize>>> {
    let polygons: Vec<&[P2]> = boundaries
        .iter()
        .map(|(ring, _, _)| ring.as_slice())
        .collect();
    // The same conservative clearance as `single_region`: loops that touch, cross or share a
    // boundary supply no unique nesting tree.
    for (i, a) in polygons.iter().enumerate() {
        for (j, b) in polygons.iter().enumerate().skip(i + 1) {
            let (first, second) = (boundaries.get(i)?, boundaries.get(j)?);
            let wide = tolerance(a).max(tolerance(b)) * 10_000.0;
            // Loops of lines, circles and arcs touch only within their chord error, so a ring
            // a few millimeters wide on a big disc is a gap, not a shared boundary.
            let clearance = if first.2 && second.2 {
                wide.min(2.0 * (first.1 + second.1) + tolerance(a).max(tolerance(b)) * 100.0)
            } else {
                wide + first.1 + second.1
            };
            if disjoint(a, b, clearance) {
                continue;
            }
            if edges(a).any(|(p, q)| {
                on_boundary(p, b, clearance)
                    || edges(b)
                        .any(|(r, s)| !intersection(p, q, r, s).is_ok_and(|hit| hit.is_none()))
            }) || b.iter().any(|&p| on_boundary(p, a, clearance))
            {
                return None;
            }
        }
    }
    Some(
        polygons
            .iter()
            .enumerate()
            .map(|(i, ring)| {
                let p = ring.first().copied();
                polygons
                    .iter()
                    .enumerate()
                    .filter(|(j, other)| *j != i && p.is_some_and(|p| inside(p, other)))
                    .map(|(j, _)| j)
                    .collect()
            })
            .collect(),
    )
}

/// Whether the sketch has profile loops and none of them lies inside, touches or crosses
/// another.
pub(super) fn apart(sketch: &Value, entities: &[&Value]) -> bool {
    let wanted: Vec<usize> = (0..loops(sketch).len()).collect();
    containment(sketch, entities, &wanted).is_some_and(|around| around.iter().all(Vec::is_empty))
}

/// The outer loops and holes of the source loops `wanted` (indices into the sketch's profile
/// table) under even-odd nesting: a selected loop inside an odd number of other selected
/// loops is a hole of the nearest one around it, one inside an even number is material. `None`
/// when no selected loop lies inside another (nothing to nest), or when the loops touch,
/// cross or cannot be followed, so no unique nesting tree exists.
pub(super) fn nesting(
    sketch: &Value,
    entities: &[&Value],
    wanted: &[usize],
) -> Option<Vec<(usize, Vec<usize>)>> {
    arrangement(sketch, entities, wanted)
        .filter(|regions| regions.iter().any(|(_, holes)| !holes.is_empty()))
}

/// [`nesting`], also when no loop lies inside another: every loop is then its own region.
pub(super) fn arrangement(
    sketch: &Value,
    entities: &[&Value],
    wanted: &[usize],
) -> Option<Vec<(usize, Vec<usize>)>> {
    let around = containment(sketch, entities, wanted)?;
    even_odd(&around, wanted)
}

/// Each loop that bounds material under even-odd nesting, with the loops directly inside it.
fn even_odd(around: &[Vec<usize>], wanted: &[usize]) -> Option<Vec<(usize, Vec<usize>)>> {
    let mut out = Vec::new();
    for (i, containing) in around.iter().enumerate() {
        if containing.len() % 2 == 0 {
            let holes: Vec<usize> = around
                .iter()
                .enumerate()
                .filter(|(_, other)| other.len() == containing.len() + 1 && other.contains(&i))
                .filter_map(|(j, _)| wanted.get(j).copied())
                .collect();
            out.push((*wanted.get(i)?, holes));
        }
    }
    Some(out)
}

/// What a sketch taken whole can hold, as its own solid curves show it.
pub(super) enum Holes {
    /// No hole: the curves bound one region at most, or loops none of which is inside another.
    Solid,
    /// Loops of which some are holes: the loops as a profile table, and each material loop
    /// with its holes, as indices into that table.
    Nested {
        table: Vec<Vec<Value>>,
        nesting: Vec<(usize, Vec<usize>)>,
    },
    /// The sketch can hold a hole, and its curves don't settle where: they touch, branch,
    /// cross or can't be followed.
    Unknown,
}

/// Ends within this (mm) are one vertex, as the sketch writer makes them one point.
const JOINED: f64 = super::sketch::GAP;
/// The most curves, and sampled points of them, that are followed.
const MAX_CURVES: usize = 1024;
const MAX_SAMPLED: usize = 32_768;

struct Followed<'a> {
    id: &'a str,
    points: Vec<P2>,
    /// How far the samples can lie from the curve, and whether that is only an arc's chords.
    error: f64,
    chords: bool,
    /// The vertices at its ends; `None` for a closed curve.
    ends: Option<(usize, usize)>,
}

fn follow(entity: &Value) -> Option<Followed<'_>> {
    let id = entity.get("id")?.as_str()?;
    let geometry = entity.get("geometry")?;
    let kind = geometry.get("kind")?.as_str()?;
    let (mut points, error, chords) = if kind == "nurbs" {
        let (points, error) = super::sketch::spline_boundary(geometry.get("curve"))?;
        (points, error, false)
    } else {
        let points = samples_at(entity, false)?;
        let sweep = if kind == "arc" {
            (number(geometry.get("end_angle"))? - number(geometry.get("start_angle"))?).abs()
        } else {
            std::f64::consts::TAU
        };
        let error = chord_error(geometry, sweep, points.len())?;
        (points, error, kind != "ellipse")
    };
    if points
        .iter()
        .any(|point| point.iter().any(|value| !value.is_finite()))
    {
        return None;
    }
    points.dedup_by(|a, b| super::sketch::distance(*a, *b) <= EPS);
    Some(Followed {
        id,
        points,
        error,
        chords,
        ends: None,
    })
}

/// The set a vertex belongs to.
fn root(parents: &mut [usize], mut at: usize) -> usize {
    while let Some(&parent) = parents.get(at) {
        if parent == at {
            break;
        }
        let above = parents.get(parent).copied().unwrap_or(parent);
        if let Some(slot) = parents.get_mut(at) {
            *slot = above;
        }
        at = above;
    }
    at
}

/// Joins two vertices' sets, or counts the region closed when they are one already.
fn join(parents: &mut [usize], a: usize, b: usize, regions: &mut usize) {
    let (a, b) = (root(parents, a), root(parents, b));
    if a == b {
        *regions += 1;
    } else if let Some(slot) = parents.get_mut(a) {
        *slot = b;
    }
}

/// Where two followed curves meet other than at ends they share. `None` when they run along
/// each other.
fn crossings(a: &Followed<'_>, b: &Followed<'_>) -> Option<Vec<P2>> {
    let mut found: Vec<P2> = Vec::new();
    if disjoint(&a.points, &b.points, JOINED) {
        return Some(found);
    }
    let ends = |curve: &Followed<'_>, point: P2| {
        curve
            .points
            .first()
            .into_iter()
            .chain(curve.points.last())
            .any(|&end| super::sketch::distance(end, point) <= JOINED)
    };
    for (p, q) in a.points.iter().zip(a.points.iter().skip(1)) {
        for (r, s) in b.points.iter().zip(b.points.iter().skip(1)) {
            let Some((t, _)) = intersection(*p, *q, *r, *s).ok()? else {
                continue;
            };
            let point = along(*p, *q, t);
            let shared = a.ends.is_some() && b.ends.is_some() && ends(a, point) && ends(b, point);
            if !shared
                && !found
                    .iter()
                    .any(|&other| super::sketch::distance(other, point) <= JOINED)
            {
                found.push(point);
            }
        }
    }
    Some(found)
}

/// What the solid curves `entities` of a sketch can hold when all of them are taken.
pub(super) fn holes(entities: &[&Value]) -> Holes {
    if entities.len() > MAX_CURVES {
        return Holes::Unknown;
    }
    let mut curves = Vec::new();
    let mut unread = 0usize;
    let mut sampled = 0usize;
    for entity in entities {
        let Some(curve) = follow(entity) else {
            unread += 1;
            continue;
        };
        sampled = sampled.saturating_add(curve.points.len());
        if sampled > MAX_SAMPLED {
            return Holes::Unknown;
        }
        // A curve of no length bounds nothing.
        if curve.points.first().is_some_and(|&first| {
            curve
                .points
                .iter()
                .any(|&point| super::sketch::distance(first, point) > JOINED)
        }) {
            curves.push(curve);
        }
    }
    if unread > 0 {
        // One curve alone can't be inside another.
        return if unread == 1 && curves.is_empty() {
            Holes::Solid
        } else {
            Holes::Unknown
        };
    }
    let mut vertices: Vec<P2> = Vec::new();
    let mut vertex = |point: P2| {
        vertices
            .iter()
            .position(|&other| super::sketch::distance(other, point) <= JOINED)
            .unwrap_or_else(|| {
                vertices.push(point);
                vertices.len() - 1
            })
    };
    for curve in &mut curves {
        let (Some(&first), Some(&last)) = (curve.points.first(), curve.points.last()) else {
            return Holes::Unknown;
        };
        if super::sketch::distance(first, last) > JOINED {
            curve.ends = Some((vertex(first), vertex(last)));
        }
    }
    match read_nesting(&curves, vertices.len()) {
        // Regions that all lie beside each other, however their curves meet, hold no hole.
        Holes::Unknown if beside(&curves) => Holes::Solid,
        read => read,
    }
}

/// The most sampled segments [`beside`] takes apart.
const MAX_SEGMENTS: usize = 4096;

/// Whether every region the curves bound borders the outside along a curve and no curve ends
/// buried among them, as for loops that touch but lie beside each other, or an outline cut up by
/// dividing lines: none of those can be a hole. Curves are taken apart where they cross and
/// where one ends on another, so each region is one the curves really bound.
fn beside(curves: &[Followed<'_>]) -> bool {
    let near = |a: P2, b: P2| super::sketch::distance(a, b) <= JOINED;
    // A side two loops each draw in full is one line.
    let mut unique: Vec<&Followed<'_>> = Vec::new();
    for curve in curves {
        let drawn = unique.iter().any(|other| {
            other.points.len() == curve.points.len()
                && (other
                    .points
                    .iter()
                    .zip(&curve.points)
                    .all(|(&a, &b)| near(a, b))
                    || other
                        .points
                        .iter()
                        .zip(curve.points.iter().rev())
                        .all(|(&a, &b)| near(a, b)))
        });
        if !drawn {
            unique.push(curve);
        }
    }
    if unique.iter().map(|curve| curve.points.len()).sum::<usize>() > MAX_SEGMENTS {
        return false;
    }
    let mut at: Vec<P2> = Vec::new();
    let mut place = |point: P2| {
        at.iter()
            .position(|&other| near(other, point))
            .unwrap_or_else(|| {
                at.push(point);
                at.len() - 1
            })
    };
    let mut drawn: BTreeSet<(usize, usize)> = BTreeSet::new();
    let mut ends: Vec<usize> = Vec::new();
    for curve in &unique {
        let mut last: Option<usize> = None;
        for &point in &curve.points {
            let next = place(point);
            if let Some(last) = last.filter(|&last| last != next) {
                drawn.insert((last.min(next), last.max(next)));
            }
            last = Some(next);
        }
        if curve.ends.is_some() {
            for &point in curve.points.first().into_iter().chain(curve.points.last()) {
                ends.push(place(point));
            }
        }
    }
    let segments: Vec<(usize, usize, P2, P2)> = drawn
        .into_iter()
        .filter_map(|(a, b)| Some((a, b, *at.get(a)?, *at.get(b)?)))
        .collect();
    // Whether `r` and `s` lie on opposite sides of the line through `p` and `q`.
    let straddles = |p: P2, q: P2, r: P2, s: P2| {
        let along = subtract(q, p);
        determinant(along, subtract(r, p)) * determinant(along, subtract(s, p)) < 0.0
    };
    // A vertex where two segments cross.
    for (index, &(a, b, p, q)) in segments.iter().enumerate() {
        for &(c, d, r, s) in segments.iter().skip(index + 1) {
            if c == a || c == b || d == a || d == b {
                continue;
            }
            if !(straddles(p, q, r, s) && straddles(r, s, p, q)) {
                continue;
            }
            let across = subtract(s, r);
            let turn = determinant(subtract(q, p), across);
            let t = determinant(subtract(r, p), across) / turn;
            if !t.is_finite() {
                return false;
            }
            let point = along(p, q, t);
            if !at.iter().any(|&other| near(other, point)) {
                if at.len() >= 2 * MAX_SEGMENTS {
                    return false;
                }
                at.push(point);
            }
        }
    }
    // Each segment in the pieces the vertices on it cut it into.
    let mut pieces: BTreeSet<(usize, usize)> = BTreeSet::new();
    for &(a, b, p, q) in &segments {
        let side = subtract(q, p);
        let mut on: Vec<(f64, usize)> = at
            .iter()
            .enumerate()
            .filter(|&(v, &point)| v != a && v != b && distance_to_edge(point, p, q) <= JOINED)
            .map(|(v, &point)| {
                let from = subtract(point, p);
                (from[0] * side[0] + from[1] * side[1], v)
            })
            .collect();
        on.sort_by(|first, second| first.0.total_cmp(&second.0));
        let mut last = a;
        for next in on.into_iter().map(|(_, v)| v).chain([b]) {
            pieces.insert((last.min(next), last.max(next)));
            last = next;
        }
        if pieces.len() > 2 * MAX_SEGMENTS {
            return false;
        }
    }
    let segments: Vec<(usize, usize)> = pieces.into_iter().collect();
    // Walk round each region: from each segment, on along the next one clockwise.
    let mut around: Vec<Vec<usize>> = vec![Vec::new(); at.len()];
    for &(a, b) in &segments {
        if let Some(next) = around.get_mut(a) {
            next.push(b);
        }
        if let Some(next) = around.get_mut(b) {
            next.push(a);
        }
    }
    for (next, &from) in around.iter_mut().zip(&at) {
        let angle = |to: usize| {
            at.get(to)
                .map_or(0.0, |p| (p[1] - from[1]).atan2(p[0] - from[0]))
        };
        next.sort_by(|&a, &b| angle(a).total_cmp(&angle(b)));
    }
    let mut walked: BTreeSet<(usize, usize)> = BTreeSet::new();
    let mut regions: Vec<Vec<(usize, usize)>> = Vec::new();
    let mut outside: BTreeSet<(usize, usize)> = BTreeSet::new();
    for &(a, b) in &segments {
        for (mut from, mut to) in [(a, b), (b, a)] {
            let mut walk = Vec::new();
            while walked.insert((from, to)) {
                walk.push((from, to));
                let Some(&next) = around.get(to).and_then(|next| {
                    let back = next.iter().position(|&v| v == from)?;
                    next.get((back + next.len() - 1) % next.len())
                }) else {
                    return false;
                };
                (from, to) = (to, next);
            }
            if walk.is_empty() {
                continue;
            }
            let sides = walk
                .iter()
                .filter_map(|&(a, b)| Some((*at.get(a)?, *at.get(b)?)));
            if signed_area(sides) > JOINED * JOINED {
                regions.push(walk);
            } else {
                outside.extend(walk);
            }
        }
    }
    ends.iter()
        .all(|&end| outside.iter().any(|&(a, _)| a == end))
        && regions.iter().all(|region| {
            let ring: Vec<P2> = region
                .iter()
                .filter_map(|&(a, _)| at.get(a).copied())
                .collect();
            region.iter().any(|&(a, b)| outside.contains(&(b, a)))
                && at
                    .iter()
                    .enumerate()
                    .all(|(v, &p)| region.iter().any(|&(a, _)| a == v) || !inside(p, &ring))
        })
}

/// What the followed `curves`, with `count` end vertices, show as loops nested in loops.
fn read_nesting(curves: &[Followed<'_>], count: usize) -> Holes {
    // Count the regions the curves bound, as Euler's formula does: each link between parts
    // already joined closes one.
    let mut parents: Vec<usize> = (0..count + curves.len()).collect();
    let mut regions = 0usize;
    let own = |index: usize, curve: &Followed<'_>| curve.ends.map_or(count + index, |ends| ends.0);
    for (index, curve) in curves.iter().enumerate() {
        let from = own(index, curve);
        let to = curve.ends.map_or(from, |ends| ends.1);
        join(&mut parents, from, to, &mut regions);
    }
    let mut crossed = false;
    for (i, a) in curves.iter().enumerate() {
        for (j, b) in curves.iter().enumerate().skip(i + 1) {
            let Some(found) = crossings(a, b) else {
                return Holes::Unknown;
            };
            for _ in found {
                crossed = true;
                join(&mut parents, own(i, a), own(j, b), &mut regions);
            }
        }
    }
    if regions <= 1 {
        return Holes::Solid;
    }
    if crossed {
        return Holes::Unknown;
    }
    let (table, boundaries) = match simple_loops(curves, count) {
        Some(loops) => loops,
        None => return Holes::Unknown,
    };
    let Some(around) = surrounding(&boundaries) else {
        return Holes::Unknown;
    };
    if around.iter().all(Vec::is_empty) {
        return Holes::Solid;
    }
    let wanted: Vec<usize> = (0..table.len()).collect();
    match even_odd(&around, &wanted) {
        Some(nesting) => Holes::Nested { table, nesting },
        None => Holes::Unknown,
    }
}

/// A profile table and the sampled boundary of each of its loops.
type SimpleLoops = (Vec<Vec<Value>>, Vec<(Vec<P2>, f64, bool)>);

/// The closed loops of curves that meet only end to end. Open tails bound nothing and are left
/// out. `None` when curves branch.
fn simple_loops(curves: &[Followed<'_>], vertices: usize) -> Option<SimpleLoops> {
    let mut at: Vec<Vec<usize>> = vec![Vec::new(); vertices];
    for (index, curve) in curves.iter().enumerate() {
        if let Some((a, b)) = curve.ends {
            at.get_mut(a)?.push(index);
            at.get_mut(b)?.push(index);
        }
    }
    let mut used = vec![false; curves.len()];
    let mut tails: Vec<usize> = (0..vertices)
        .filter(|&v| at.get(v).is_some_and(|c| c.len() == 1))
        .collect();
    while let Some(tail) = tails.pop() {
        let Some(&index) = at.get(tail).and_then(|c| c.first()) else {
            continue;
        };
        *used.get_mut(index)? = true;
        let (a, b) = curves.get(index)?.ends?;
        for end in [a, b] {
            let meeting = at.get_mut(end)?;
            meeting.retain(|&other| other != index);
            if meeting.len() == 1 {
                tails.push(end);
            }
        }
    }
    if at.iter().any(|meeting| !matches!(meeting.len(), 0 | 2)) {
        return None;
    }
    let mut table = Vec::new();
    let mut boundaries = Vec::new();
    for first in 0..curves.len() {
        if *used.get(first)? {
            continue;
        }
        let curve = curves.get(first)?;
        let mut steps = vec![(first, false)];
        *used.get_mut(first)? = true;
        if let Some((start, mut end)) = curve.ends {
            while end != start {
                let next = at
                    .get(end)?
                    .iter()
                    .copied()
                    .find(|&other| used.get(other) == Some(&false))?;
                let (a, b) = curves.get(next)?.ends?;
                let reversed = a != end;
                end = if reversed { a } else { b };
                *used.get_mut(next)? = true;
                steps.push((next, reversed));
            }
        }
        let mut members = Vec::with_capacity(steps.len());
        let mut ring: Vec<P2> = Vec::new();
        let (mut error, mut chords) = (0.0_f64, true);
        for (index, reversed) in steps {
            let curve = curves.get(index)?;
            members.push(serde_json::json!({"entity": curve.id, "reversed": reversed}));
            if reversed {
                ring.extend(curve.points.iter().rev());
            } else {
                ring.extend(curve.points.iter());
            }
            error = error.max(curve.error);
            chords &= curve.chords;
        }
        ring.dedup_by(|a, b| super::sketch::distance(*a, *b) <= JOINED);
        ring.pop();
        if ring.len() < 3 || self_crossing(&ring) {
            return None;
        }
        table.push(members);
        boundaries.push((ring, if chords { error } else { error + 2.0 * EPS }, chords));
    }
    Some((table, boundaries))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use serde_json::json;

    #[test]
    fn a_circle_inside_an_unstated_outline_is_stated_as_its_hole() {
        let line = |id: &str, a: [f64; 2], b: [f64; 2]| {
            json!({"id": id, "sketch": "s", "geometry": {"kind": "line",
                "start": {"u": a[0], "v": a[1]}, "end": {"u": b[0], "v": b[1]}}})
        };
        let mut document = json!({"model": {"sketches": [{"id": "s", "profiles": []}],
        "sketch_entities": [
            line("a", [0.0, 0.0], [10.0, 0.0]),
            line("b", [10.0, 0.0], [10.0, 10.0]),
            line("c", [10.0, 10.0], [0.0, 10.0]),
            line("d", [0.0, 0.0], [0.0, 10.0]),
            {"id": "e", "sketch": "s", "geometry": {"kind": "circle",
                "center": {"u": 5.0, "v": 5.0}, "radius": 2.0}},
        ]}});
        state_nested_loops(&mut document);
        let rings = document["model"]["sketches"][0]["profiles"]
            .as_array()
            .unwrap();
        assert_eq!(rings.len(), 2);
        assert_eq!(rings[0], json!([{"entity": "e", "reversed": false}]));
        assert_eq!(rings[1].as_array().unwrap().len(), 4);
        assert_eq!(rings[1][3], json!({"entity": "d", "reversed": true}));
    }

    use super::*;

    /// The holes of closed polylines and circles (center, radius) taken as one sketch, after
    /// `change` to its curves: `None` when unknown, else each material loop's number of holes.
    fn held(
        rings: &[&[[f64; 2]]],
        circles: &[([f64; 2], f64)],
        change: impl FnOnce(&mut Vec<(P2, P2)>),
    ) -> Option<Vec<usize>> {
        let mut lines: Vec<(P2, P2)> = rings
            .iter()
            .flat_map(|ring| ring.iter().zip(ring.iter().cycle().skip(1)))
            .map(|(a, b)| (*a, *b))
            .collect();
        change(&mut lines);
        let uv = |p: P2| json!({"u": p[0], "v": p[1]});
        let geometry = lines
            .iter()
            .map(|&(a, b)| json!({"kind": "line", "start": uv(a), "end": uv(b)}))
            .chain(circles.iter().map(
                |&(center, radius)| json!({"kind": "circle", "center": uv(center), "radius": radius}),
            ));
        let entities: Vec<Value> = geometry
            .enumerate()
            .map(|(index, geometry)| json!({"id": format!("e{index}"), "geometry": geometry}))
            .collect();
        match holes(&entities.iter().collect::<Vec<_>>()) {
            Holes::Solid => Some(Vec::new()),
            Holes::Nested { nesting, .. } => {
                Some(nesting.iter().map(|(_, holes)| holes.len()).collect())
            }
            Holes::Unknown => None,
        }
    }

    #[test]
    fn holes_are_read_from_the_curves_only_where_the_loops_are_clear() {
        let square = [[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]];
        let beside = [[20.0, 0.0], [30.0, 0.0], [30.0, 10.0], [20.0, 10.0]];
        let adjoining = [[10.0, 0.0], [20.0, 0.0], [20.0, 10.0], [10.0, 10.0]];
        let one: &[([f64; 2], f64)] = &[([5.0, 5.0], 2.0)];
        let solid = Some(Vec::new());
        assert_eq!(held(&[&square], &[], |_| {}), solid);
        assert_eq!(held(&[], one, |_| {}), solid);
        assert_eq!(held(&[&square, &beside], &[], |_| {}), solid);
        assert_eq!(held(&[&square], one, |_| {}), Some(vec![1]));
        let two: &[([f64; 2], f64)] = &[([3.0, 5.0], 1.0), ([7.0, 5.0], 1.0)];
        assert_eq!(held(&[&square], two, |_| {}), Some(vec![2]));
        // An island in a hole is material again.
        let island: &[([f64; 2], f64)] = &[([5.0, 5.0], 3.0), ([5.0, 5.0], 1.0)];
        assert_eq!(held(&[&square], island, |_| {}), Some(vec![1, 0]));
        // A loop that touches the one around it can still be a hole.
        assert_eq!(held(&[&square], &[([2.0, 5.0], 2.0)], |_| {}), None);
        let inner: &[([f64; 2], f64)] = &[([5.0, 5.0], 4.0), ([3.0, 5.0], 2.0)];
        assert_eq!(held(&[], inner, |_| {}), None);
        // Loops that touch beside each other can't, however their common side is drawn.
        assert_eq!(held(&[&square, &adjoining], &[], |_| {}), solid);
        assert_eq!(
            held(&[&square], &[], |lines| lines.extend([
                ([10.0, 0.0], [20.0, 0.0]),
                ([20.0, 0.0], [20.0, 10.0]),
                ([20.0, 10.0], [10.0, 10.0]),
            ])),
            solid
        );
        let touching: &[([f64; 2], f64)] = &[([0.0, 0.0], 2.0), ([4.0, 0.0], 2.0)];
        assert_eq!(held(&[], touching, |_| {}), solid);
        // An outline cut up by dividing lines holds neighbors only: the lines cross, or end
        // partway along a side.
        assert_eq!(
            held(&[&square], &[], |lines| lines.extend([
                ([0.0, 0.0], [10.0, 10.0]),
                ([10.0, 0.0], [0.0, 10.0])
            ])),
            solid
        );
        assert_eq!(
            held(&[&square], &[], |lines| lines
                .push(([5.0, 0.0], [5.0, 10.0]))),
            solid
        );
        // A divided outline does not clear a loop inside one of its parts.
        assert_eq!(
            held(&[&square], &[([2.5, 5.0], 1.0)], |lines| lines
                .push(([5.0, 0.0], [5.0, 10.0]))),
            None
        );
        assert_eq!(
            held(
                &[&square, &[[1.0, 1.0], [3.0, 1.0], [3.0, 3.0]]],
                &[],
                |lines| lines.extend([([0.0, 0.0], [10.0, 10.0]), ([10.0, 0.0], [0.0, 10.0])])
            ),
            None
        );
        // A loop inside, joined to the one around it by a line, is a hole no loops show.
        let small = [[4.0, 4.0], [6.0, 4.0], [6.0, 6.0], [4.0, 6.0]];
        assert_eq!(
            held(&[&square, &small], &[], |lines| lines
                .push(([0.0, 0.0], [4.0, 4.0]))),
            None
        );
        // An open line bounds nothing; a line across the loops leaves them unknown.
        assert_eq!(
            held(&[&square], &[], |lines| lines
                .push(([2.0, 2.0], [8.0, 8.0]))),
            solid
        );
        assert_eq!(
            held(&[&square], one, |lines| lines
                .push(([2.0, 2.0], [3.0, 3.0]))),
            Some(vec![1])
        );
        assert_eq!(
            held(&[&square], one, |lines| lines
                .push(([-1.0, 5.0], [11.0, 5.0]))),
            None
        );
        // A gap the sketch writer closes leaves the loop closed.
        assert_eq!(
            held(&[&square], one, |lines| lines[0].0 = [5e-5, 0.0]),
            Some(vec![1])
        );
    }

    /// The ring of a region's directed boundary uses, as the point pick reads it unpinched.
    fn trimmed_ring(uses: &[Value], entities: &[&Value]) -> Option<Vec<P2>> {
        sampled_trimmed_rings(&[uses], entities, false, &[], false)?
            .0
            .pop()
    }

    #[test]
    fn a_rectangle_of_unequal_sides_gets_its_corners_back_and_keeps_its_two_sides() {
        let id = |key: usize| format!("sldprt:model:sketch-entity#compact:9:1:{key}");
        // Joined in stored order: 1 and 3 are diagonals, 2 is the top side and 4 the bottom one.
        let corners = [[0.0, 0.0], [20.0, 30.0], [0.0, 30.0], [20.0, 0.0]];
        let entities: Vec<Value> = corners
            .iter()
            .zip(corners.iter().cycle().skip(1))
            .enumerate()
            .map(|(row, (a, b))| {
                json!({"id": id(row + 1), "sketch": "s", "construction": false, "geometry": {
                    "kind": "line", "start": {"u": a[0], "v": a[1]}, "end": {"u": b[0], "v": b[1]}}})
            })
            .collect();
        let relations: Vec<Value> = [HORIZONTAL, VERTICAL, VERTICAL, HORIZONTAL]
            .iter()
            .map(|kind| json!({"sketch": "s", "definition": {"native_kind": kind}}))
            .collect();
        let ring: Vec<Value> = (1..=4)
            .map(|key| json!({"entity": id(key), "reversed": false}))
            .collect();
        // A sketch of lines alone arrives from the design with no loop stated.
        for profiles in [json!([ring.clone()]), json!([])] {
            let mut document = json!({"model": {
                "sketches": [{"id": "s", "name": "Base", "profiles": profiles}],
                "sketch_entities": entities.clone(), "sketch_constraints": relations.clone()}});
            assert_eq!(restore_rectangles(&mut document), ["Base"]);
            let model = &document["model"];
            let ends = |row: usize| {
                ["start", "end"].map(|end| {
                    let at = &model["sketch_entities"][row]["geometry"][end];
                    [&at["u"], &at["v"]].map(|value| value.as_f64().unwrap())
                })
            };
            assert_eq!(ends(1), [[20.0, 30.0], [0.0, 30.0]]);
            assert_eq!(ends(3), [[20.0, 0.0], [0.0, 0.0]]);
            // One loop again: each line, run as the loop runs it, ends where the next one starts.
            let run: Vec<[[f64; 2]; 2]> = (0..4)
                .map(|row| {
                    let [start, end] = ends(row);
                    let used = &model["sketches"][0]["profiles"][0][row];
                    if used["reversed"] == json!(true) {
                        [end, start]
                    } else {
                        [start, end]
                    }
                })
                .collect();
            for (line, next) in run.iter().zip(run.iter().cycle().skip(1)) {
                assert_eq!(line[1], next[0], "{run:?}");
                assert!((line[0][0] == line[1][0]) != (line[0][1] == line[1][1]));
            }
        }
    }

    #[test]
    fn only_a_relation_in_its_new_direction_may_name_a_diagonal() {
        let diagonal = "sldprt:model:sketch-entity#compact:9:1:1";
        let model = |row: Value| json!({"sketch_constraints": [row]});
        let rows = |along: Direction| {
            [
                json!({"definition": {"kind": along.typed, "entity": diagonal}}),
                json!({"definition": {"native_kind": along.native, "operands": [diagonal]}}),
                json!({"relation": {"kind": along.typed,
                    "value": {"a": {"kind": "entity", "value": diagonal}}}}),
                json!({"relation": {"kind": "native",
                    "value": {"kind": along.native, "operands": [diagonal]}}}),
            ]
        };
        for (fits, against) in [(ALONG_U, ALONG_V), (ALONG_V, ALONG_U)] {
            for row in rows(fits) {
                assert!(!refers_to(&model(row.clone()), diagonal, fits), "{row}");
            }
            for row in rows(against) {
                assert!(refers_to(&model(row.clone()), diagonal, fits), "{row}");
            }
        }
        let dimension = json!({"definition": {"kind": "distance", "entities": [diagonal]}});
        assert!(refers_to(&model(dimension), diagonal, ALONG_V));
        // A later step that names the edge the line made.
        let step = json!({"features": [{"local_id": format!("sketch-entity:{diagonal}:role:10")}]});
        assert!(refers_to(&step, diagonal, ALONG_V));
        let other = "sldprt:model:sketch-entity#compact:9:1:2";
        assert!(!refers_to(&step, other, ALONG_V));
    }

    #[test]
    fn only_a_hole_touching_its_outer_boundary_from_inside_is_a_pinch() {
        // A 20 mm square with a diamond hole that touches its right side at (40, 10).
        let touching = [
            [20.0, 0.0],
            [40.0, 0.0],
            [40.0, 10.0],
            [35.0, 7.0],
            [30.0, 10.0],
            [35.0, 13.0],
            [40.0, 10.0],
            [40.0, 20.0],
            [20.0, 20.0],
        ];
        assert!(self_crossing(&touching));
        assert_eq!(single_inner_pinch(&touching, 1e-4), Some([40.0, 10.0]));
        // Two triangles meeting at one corner from outside: one point picks one lobe.
        let lobes = [
            [0.0, 0.0],
            [10.0, 10.0],
            [20.0, 0.0],
            [20.0, 20.0],
            [10.0, 10.0],
            [0.0, 20.0],
        ];
        assert!(self_crossing(&lobes));
        assert!(single_inner_pinch(&lobes, 1e-4).is_none());
        // A real crossing has no repeated vertex.
        let bowtie = [[0.0, 0.0], [20.0, 20.0], [20.0, 0.0], [0.0, 20.0]];
        assert!(single_inner_pinch(&bowtie, 1e-4).is_none());
        // The hole also touches the bottom side at (35, 0): a second contact is not a pinch.
        let mut twice = touching;
        twice[3] = [35.0, 0.0];
        assert!(self_crossing(&twice));
        assert!(single_inner_pinch(&twice, 1e-4).is_none());
        // The hole crosses out through the right side next to the touch.
        let mut crossing = touching;
        crossing[3] = [42.0, 7.0];
        assert!(single_inner_pinch(&crossing, 1e-4).is_none());
    }

    #[test]
    fn a_second_tangency_between_samples_is_still_a_second_contact() {
        let line = |id: &str, a: [f64; 2], b: [f64; 2]| {
            json!({"id": id, "geometry": {"kind": "line",
                "start": {"u": a[0], "v": a[1]}, "end": {"u": b[0], "v": b[1]}}})
        };
        let line_use =
            |id: &str| json!({"entity": id, "parameter_range": [0.0, 1.0], "reversed": false});
        // A 20 mm square whose right side is split where a 5 mm circle touches it at (20, 10).
        let circle = json!({"id": "c", "geometry": {"kind": "circle",
            "center": {"u": 15.0, "v": 10.0}, "radius": 5.0}});
        let circle_use = json!({"entity": "c", "parameter_range": [0.0, std::f64::consts::TAU], "reversed": true});
        let (half, cos30) = (0.5_f64, 3.0_f64.sqrt() / 2.0);
        // The line tangent to the circle at 30 degrees, (15 + 5 cos 30, 10 + 5 sin 30), between
        // the circle's samples, cuts the top right corner.
        let tangent = [15.0 + 5.0 * cos30, 10.0 + 5.0 * half];
        let up = [-half, cos30];
        let at = |t: f64| [tangent[0] + up[0] * t, tangent[1] + up[1] * t];
        let on_side = at((20.0 - tangent[0]) / up[0]);
        let on_top = at((20.0 - tangent[1]) / up[1]);
        let square = |corner: Vec<Value>| {
            let mut entities = vec![
                line("bottom", [0.0, 0.0], [20.0, 0.0]),
                line("low", [20.0, 0.0], [20.0, 10.0]),
                circle.clone(),
                line("left", [0.0, 20.0], [0.0, 0.0]),
            ];
            entities.extend(corner);
            entities
        };
        let ring = |entities: &[Value], corner: &[&str]| {
            let mut uses = vec![line_use("bottom"), line_use("low"), circle_use.clone()];
            uses.extend(corner.iter().map(|id| line_use(id)));
            uses.push(line_use("left"));
            let refs: Vec<&Value> = entities.iter().collect();
            ring_under_at(&uses, &refs, |t| t, false, true).map(|(ring, _)| ring)
        };
        let plain = square(vec![
            line("high", [20.0, 10.0], [20.0, 20.0]),
            line("top", [20.0, 20.0], [0.0, 20.0]),
        ]);
        assert!(ring(&plain, &["high", "top"]).is_some());
        let cut = square(vec![
            line("high", [20.0, 10.0], on_side),
            line("chamfer", on_side, on_top),
            line("top", on_top, [0.0, 20.0]),
        ]);
        assert!(ring(&cut, &["high", "chamfer", "top"]).is_none());
        // Its sampled polygon alone shows only the pinch: the exact curves catch the tangency.
        let refs: Vec<&Value> = cut.iter().collect();
        let mut sampled: Vec<P2> = Vec::new();
        let mut uses = vec![line_use("bottom"), line_use("low"), circle_use.clone()];
        uses.extend(["high", "chamfer", "top", "left"].map(line_use));
        for use_ in &uses {
            let mut piece = use_samples(use_, &refs, |t| t).unwrap();
            if use_["reversed"] == true {
                piece.reverse();
            }
            sampled.extend(piece);
        }
        sampled.dedup_by(|a, b| super::super::sketch::distance(*a, *b) <= 1e-9);
        sampled.pop();
        assert_eq!(single_inner_pinch(&sampled, 1e-4), Some([20.0, 10.0]));
    }

    #[test]
    fn consecutive_uses_may_meet_only_where_they_join() {
        let line = |id: &str, a: [f64; 2], b: [f64; 2]| {
            json!({"id": id, "geometry": {"kind": "line",
                "start": {"u": a[0], "v": a[1]}, "end": {"u": b[0], "v": b[1]}}})
        };
        let use_ = |id: &str, range: [f64; 2]| json!({"entity": id, "parameter_range": range, "reversed": false});
        let quarter = std::f64::consts::FRAC_PI_4;
        // Three uses, so every pair is consecutive. The arc from (10, 0) to (0, 10) about
        // (5, 5) also passes through (0, 0), the far end of the first line.
        let entities = [
            line("a", [0.0, 0.0], [10.0, 0.0]),
            json!({"id": "b", "geometry": {"kind": "circle",
                "center": {"u": 5.0, "v": 5.0}, "radius": 50.0_f64.sqrt()}}),
            line("c", [0.0, 10.0], [0.0, 0.0]),
            line("straight", [10.0, 0.0], [0.0, 10.0]),
        ];
        let refs: Vec<&Value> = entities.iter().collect();
        let far = [100.0, 100.0];
        let arc = [
            use_("a", [0.0, 1.0]),
            use_("b", [-quarter, -5.0 * quarter]),
            use_("c", [0.0, 1.0]),
        ];
        assert!(!contacts_only_at(&arc, &refs, |t| t, far, 1e-4));
        let triangle = [
            use_("a", [0.0, 1.0]),
            use_("straight", [0.0, 1.0]),
            use_("c", [0.0, 1.0]),
        ];
        assert!(contacts_only_at(&triangle, &refs, |t| t, far, 1e-4));
    }

    #[test]
    fn thin_ring_on_a_large_disc_nests_but_touching_circles_do_not() {
        let circle = |id: &str, r: f64| json!({"id":id,"geometry":{"kind":"circle","center":{"u":0,"v":0},"radius":r}});
        let run = |outer: f64, inner: f64| {
            let entities = [circle("a", outer), circle("b", inner)];
            let profiles = json!({"profiles": [[{"entity": "a"}], [{"entity": "b"}]]});
            nesting(&profiles, &entities.iter().collect::<Vec<_>>(), &[0, 1])
        };
        // A ring 3.175 mm wide on a 315 mm disc, as a washer or a drum rim has.
        assert_eq!(run(157.675, 154.5), Some(vec![(0, vec![1])]));
        assert_eq!(run(100.0, 99.0), Some(vec![(0, vec![1])]));
        // Within the chord error of one another the loops touch: no unique nesting.
        assert!(run(157.675, 157.675).is_none());
        assert!(run(157.675, 157.6).is_none());
    }

    #[test]
    fn spline_nesting_supports_holes_outer_loops_mixed_edges_and_islands() {
        let spline = |id: &str, x: f64, scale: f64| {
            json!({"id":id,"geometry":{"kind":"nurbs","curve":{
            "degree":2,"periodic":false,"knots":[0,0,0,1,1,2,2,3,3,4,4,4],
            "poles":{"kind":"non_rational","points": [
                {"u":x-scale,"v":0.0},{"u":x-scale,"v":scale},{"u":x,"v":scale},
                {"u":x+scale,"v":scale},{"u":x+scale,"v":0.0},{"u":x+scale,"v":-scale},
                {"u":x,"v":-scale},{"u":x-scale,"v":-scale},{"u":x-scale,"v":0.0}]}}}})
        };
        let circle = |id: &str, r: f64| json!({"id":id,"geometry":{"kind":"circle","center":{"u":0,"v":0},"radius":r}});
        let run = |entities: Vec<Value>, rings: Vec<Vec<&str>>| {
            let profiles: Vec<Value> = rings
                .iter()
                .map(|r| json!(r.iter().map(|id| json!({"entity":id})).collect::<Vec<_>>()))
                .collect();
            let wanted: Vec<_> = (0..profiles.len()).collect();
            nesting(
                &json!({"profiles":profiles}),
                &entities.iter().collect::<Vec<_>>(),
                &wanted,
            )
        };
        assert_eq!(
            run(
                vec![circle("a", 10.0), spline("b", 0.0, 2.0)],
                vec![vec!["a"], vec!["b"]]
            ),
            Some(vec![(0, vec![1])])
        );
        assert_eq!(
            run(
                vec![
                    circle("a", 10.0),
                    spline("b", -4.0, 1.0),
                    spline("c", 4.0, 1.0)
                ],
                vec![vec!["a"], vec!["b"], vec!["c"]]
            ),
            Some(vec![(0, vec![1, 2])])
        );
        assert_eq!(
            run(
                vec![spline("a", 0.0, 10.0), circle("b", 2.0)],
                vec![vec!["a"], vec!["b"]]
            ),
            Some(vec![(0, vec![1])])
        );
        assert_eq!(
            run(
                vec![circle("a", 20.0), spline("b", 0.0, 10.0), circle("c", 2.0)],
                vec![vec!["a"], vec!["b"], vec!["c"]]
            ),
            Some(vec![(0, vec![1]), (2, vec![])])
        );
        assert!(run(
            vec![circle("a", 10.0), spline("b", 0.0, 9.999999)],
            vec![vec!["a"], vec!["b"]]
        )
        .is_none());
        let line = |id: &str, a: [f64; 2], b: [f64; 2]| json!({"id":id,"geometry":{"kind":"line","start":{"u":a[0],"v":a[1]},"end":{"u":b[0],"v":b[1]}}});
        let rectangle = vec![
            line("a", [-10., -10.], [10., -10.]),
            line("b", [10., -10.], [10., 10.]),
            line("c", [10., 10.], [-10., 10.]),
            line("d", [-10., 10.], [-10., -10.]),
            spline("s", 0., 2.),
        ];
        assert_eq!(
            run(rectangle, vec![vec!["a", "b", "c", "d"], vec!["s"]]),
            Some(vec![(0, vec![1])])
        );
        let arc = json!({"id":"s","geometry":{"kind":"nurbs","curve":{"degree":2,"periodic":false,"knots":[0,0,0,1,1,1],"poles":{"kind":"non_rational","points":[{"u":-2,"v":0},{"u":0,"v":4},{"u":2,"v":0}]}}}});
        assert_eq!(
            run(
                vec![circle("a", 10.), arc, line("l", [2., 0.], [-2., 0.])],
                vec![vec!["a"], vec!["s", "l"]]
            ),
            Some(vec![(0, vec![1])])
        );
    }

    #[test]
    fn sketch_clockwise_arc_sampling_and_intersections_use_the_source_side() {
        let entity = json!({"geometry":{"kind":"arc","center":{"u":0.0,"v":0.0},
            "radius":3.0,"start_angle":0.0,"end_angle":-std::f64::consts::FRAC_PI_2}});
        let points = samples(&entity).unwrap();
        assert!(points.iter().all(|p| p[0] >= -EPS && p[1] <= EPS));
        let piece = Piece::of(&entity).unwrap();
        let middle = 3.0 / 2.0_f64.sqrt();
        assert!(piece.holds_angle_of([middle, -middle], EPS));
        assert!(!piece.holds_angle_of([middle, middle], EPS));
        let hits = meetings(piece, Piece::Line([2.0, -4.0], [2.0, 4.0]), EPS);
        assert_eq!(hits.len(), 1);
        assert!(hits.first().unwrap()[1] < 0.0);
    }

    #[test]
    fn narrow_gap_points_stay_strictly_inside_in_both_scan_directions() {
        for ring in [
            vec![[0.0, 0.0], [0.0005, 0.0], [0.0005, 10.0], [0.0, 10.0]],
            vec![[0.0, 0.0], [10.0, 0.0], [10.0, 0.0005], [0.0, 0.0005]],
            vec![[0.0, 0.0], [0.0005, 0.0], [10.0005, 10.0], [10.0, 10.0]],
        ] {
            assert!(interior_point(&ring, &[], 0.0).is_none());
            let point = narrow_interior_point(&ring, &[], 0.0).unwrap();
            assert!(inside(point, &ring));
            assert!(!on_boundary(point, &ring, EPS));
            assert!(narrow_interior_point(&ring, &[], 0.0005).is_none());
        }
    }

    #[test]
    fn narrow_annulus_and_disc_have_separate_proven_points() {
        let circle = |radius| {
            json!({"geometry": {
                "kind": "circle", "center": {"u": 0.0, "v": 0.0}, "radius": radius
            }})
        };
        let (outer, inner) = (circle(1.0), circle(0.9995));
        let ring = samples_at(&outer, true).unwrap();
        let hole = samples_at(&inner, true).unwrap();
        let error = chord_error(&outer["geometry"], std::f64::consts::TAU, ring.len()).unwrap();
        let annulus = narrow_interior_point(&ring, &[&hole], error).unwrap();
        let disc = narrow_interior_point(&hole, &[], error).unwrap();
        assert!(inside(annulus, &ring) && !inside(annulus, &hole));
        assert!(annulus[0].hypot(annulus[1]) > 0.9995);
        assert!(annulus[0].hypot(annulus[1]) < 1.0);
        assert!(disc[0].hypot(disc[1]) < 0.9995);
        assert!(!on_boundary(annulus, &ring, error + EPS));
        assert!(!on_boundary(annulus, &hole, error + EPS));
        assert!(narrow_interior_point(&ring, &[&hole], 0.0005).is_none());
    }

    #[test]
    fn existing_interior_pick_keeps_its_exact_coordinates() {
        let square = [[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]];
        assert_eq!(
            serde_json::to_string(&interior_point(&square, &[], RING_CLOSES).unwrap()).unwrap(),
            "[5.0,5.050739583333333]"
        );
    }

    #[test]
    fn narrow_search_refuses_coincident_regions_and_excessive_boundaries() {
        let square = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
        assert!(narrow_interior_point(&square, &[&square], 0.0).is_none());
        assert!(narrow_interior_point(&square, &[], f64::NAN).is_none());
        let excessive = vec![[0.0, 0.0]; MAX_POINTS + 1];
        assert!(narrow_interior_point(&excessive, &[], 0.0).is_none());
    }

    #[test]
    fn measured_endpoint_gap_still_limits_narrow_region_proof() {
        let ends = [
            ([0.0, 0.0], [0.0005, 0.0]),
            ([0.0005, 0.0004], [0.0005, 10.0]),
            ([0.0005, 10.0], [0.0, 10.0]),
            ([0.0, 10.0], [0.0, 0.0]),
        ];
        let entities: Vec<_> = ends
            .iter()
            .enumerate()
            .map(|(id, (a, b))| {
                json!({"id": id.to_string(), "geometry": {"kind": "line",
                "start": {"u": a[0], "v": a[1]}, "end": {"u": b[0], "v": b[1]}}})
            })
            .collect();
        let uses: Vec<_> = (0..4)
            .map(|id| {
                json!({"entity": id.to_string(),
            "parameter_range": [0.0, 1.0], "reversed": false})
            })
            .collect();
        let (ring, error) = ring_under_at(
            &uses,
            &entities.iter().collect::<Vec<_>>(),
            |t| t,
            true,
            false,
        )
        .unwrap();
        assert!(error >= 0.0004);
        assert!(narrow_interior_point(&ring, &[], 0.0).is_some());
        assert!(narrow_interior_point(&ring, &[], error).is_none());
    }

    #[test]
    fn narrow_points_do_not_resolve_ambiguous_legacy_angular_charts() {
        // The two mirrored half-discs fit within the legacy chart comparison's
        // tolerance. A smaller clearance must not choose between them.
        let radius = 0.0005;
        let entities = [
            json!({"id": "circle", "geometry": {"kind": "circle",
                "center": {"u": 0.0, "v": 0.0}, "radius": radius}}),
            line("diameter", [0.0, -radius], [0.0, radius]),
        ];
        let uses = vec![
            json!({"entity": "circle", "reversed": false,
                "parameter_range": [-std::f64::consts::FRAC_PI_2, std::f64::consts::FRAC_PI_2]}),
            json!({"entity": "diameter", "reversed": false, "parameter_range": [0.0, 1.0]}),
        ];
        let (rings, error) = sampled_trimmed_rings(
            &[&uses],
            &entities.iter().collect::<Vec<_>>(),
            true,
            &[],
            false,
        )
        .unwrap();
        assert!(error >= RING_CLOSES);
        assert!(narrow_interior_point(rings.first().unwrap(), &[], error).is_none());
    }

    #[test]
    fn translated_line_perimeters_keep_their_area_and_winding() {
        for (points, area) in [
            (vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]], 1.0),
            (
                vec![
                    [0.0, 0.0],
                    [3.0, 0.0],
                    [3.0, 1.0],
                    [1.0, 1.0],
                    [1.0, 3.0],
                    [0.0, 3.0],
                ],
                5.0,
            ),
        ] {
            for offset in [0.0, 100_000_000.0, 100_000_001.0] {
                for reverse in [false, true] {
                    let mut translated: Vec<_> = points
                        .iter()
                        .map(|[x, y]| [x + offset, y + offset])
                        .collect();
                    if reverse {
                        translated.reverse();
                    }
                    let lines: Vec<_> = edges(&translated).collect();
                    let ring = line_ring(&lines).unwrap();
                    assert_eq!(
                        signed_area(edges(&ring)),
                        if reverse { -area } else { area }
                    );
                }
            }
        }
    }

    #[test]
    fn emitted_line_perimeters_are_bounded_closed_and_unambiguous() {
        // Out-of-order, reversed segments still describe the same concave perimeter.
        let lines = [
            ([0.0, 0.0], [30.0, 0.0]),
            ([10.0, 10.0], [30.0, 10.0]),
            ([0.0, 30.0], [10.0, 30.0]),
            ([30.0, 10.0], [30.0, 0.0]),
            ([10.0, 30.0], [10.0, 10.0]),
            ([0.0, 0.0], [0.0, 30.0]),
        ];
        let ring = line_ring(&lines).unwrap();
        assert_eq!(ring.len(), 6);
        assert_eq!(ring_area(&ring), 500.0);
        assert!(line_ring(&lines[..5]).is_none());
        let mut branched = lines.to_vec();
        branched.push(([30.0, 0.0], [40.0, 0.0]));
        assert!(line_ring(&branched).is_none());
        let mut zero_edge = lines.to_vec();
        zero_edge.push(([30.0, 0.0], [30.0, 0.0]));
        assert!(line_ring(&zero_edge).is_none());
        assert!(line_ring(&[lines[0]; MAX_LINES + 1]).is_none());
    }

    #[test]
    fn curves_bounding_a_selected_trimmed_region_are_named() {
        let sketch = json!({"id": "s"});
        let features = vec![
            json!({"id": "e", "definition": {"kind": "operation", "value": {"kind": "extrude", "value": {"profile": {"kind":"planar", "value": {
                "kind": "sketch_regions", "value": {"sketch": "s", "regions": [
                    {"kind": "trimmed",
                     "outer_boundary": [{"entity": "top", "reversed": false}, {"entity": "divider", "reversed": false}],
                     "hole_boundaries": [[{"entity": "circle", "reversed": false}]]},
                    {"kind": "loops", "outer": 0, "holes": []}]}}}}}}, "dependencies": [], "source_properties": {}, "source_content": [], "outputs": [], "ordinal": 0}),
            json!({"id": "f", "definition": {"kind": "operation", "value": {"kind": "extrude", "value": {"profile": {"kind":"planar", "value": {
                "kind": "sketch_regions", "value": {"sketch": "other", "regions": [
                    {"kind": "trimmed", "outer_boundary": [{"entity": "elsewhere", "reversed": false}], "hole_boundaries": []}]}}}}}}, "dependencies": [], "source_properties": {}, "source_content": [], "outputs": [], "ordinal": 0}),
        ];
        let found = trimmed_region_curves(&sketch, &features);
        assert_eq!(
            found.into_iter().collect::<Vec<_>>(),
            ["circle", "divider", "top"]
        );
    }

    fn line(id: &str, a: P2, b: P2) -> Value {
        json!({"id": id, "geometry": {"kind": "line",
            "start": {"u": a[0], "v": a[1]}, "end": {"u": b[0], "v": b[1]}}})
    }

    fn member(id: &str) -> Value {
        json!({"entity": id, "reversed": false})
    }

    fn pieces_loop(ids: &[&str]) -> Vec<Value> {
        ids.iter().map(|id| member(id)).collect()
    }

    #[test]
    fn a_bow_tie_loop_is_several_regions_merged_and_a_square_is_not() {
        let bow = [
            line("a", [0.0, 0.0], [4.0, 4.0]),
            line("b", [4.0, 4.0], [4.0, 0.0]),
            line("c", [4.0, 0.0], [0.0, 4.0]),
            line("d", [0.0, 4.0], [0.0, 0.0]),
        ];
        let bow: Vec<&Value> = bow.iter().collect();
        assert!(merged_regions(&pieces_loop(&["a", "b", "c", "d"]), &bow));

        let square = [
            line("a", [0.0, 0.0], [4.0, 0.0]),
            line("b", [4.0, 0.0], [4.0, 4.0]),
            line("c", [4.0, 4.0], [0.0, 4.0]),
            line("d", [0.0, 4.0], [0.0, 0.0]),
            line("cross", [-1.0, 2.0], [5.0, 2.0]),
        ];
        let square: Vec<&Value> = square.iter().collect();
        // A separate line across a square is not the loop crossing itself.
        assert!(!merged_regions(
            &pieces_loop(&["a", "b", "c", "d"]),
            &square
        ));
    }

    #[test]
    fn retraced_cut_lines_are_not_merged_regions() {
        let lines = [
            line("a", [0.0, 0.0], [10.0, 0.0]),
            line("d1", [10.0, 0.0], [0.0, 10.0]),
            line("d2", [0.0, 0.0], [10.0, 10.0]),
        ];
        let lines: Vec<&Value> = lines.iter().collect();
        // Both diagonals run there and back: they cross, but as cuts, not merged regions.
        assert!(!merged_regions(
            &pieces_loop(&["a", "d1", "d1", "d2", "d2"]),
            &lines
        ));
    }

    #[test]
    fn arcs_that_cross_a_line_of_their_own_loop_are_found() {
        let arc = json!({"id": "arc", "geometry": {"kind": "arc",
            "center": {"u": 0.0, "v": 0.0}, "radius": 2.0,
            "start_angle": 0.0, "end_angle": std::f64::consts::PI}});
        // The chord runs past the arc on both sides, crossing it twice between ends.
        let chord = line("chord", [-3.0, 1.0], [3.0, 1.0]);
        let edge = line("edge", [-2.0, 0.0], [2.0, 0.0]);
        let all = [arc, chord, edge];
        let all: Vec<&Value> = all.iter().collect();
        assert!(merged_regions(
            &pieces_loop(&["arc", "edge", "chord"]),
            &all
        ));
        assert!(!merged_regions(&pieces_loop(&["arc", "edge"]), &all));
    }

    #[test]
    fn circle_crossings_require_a_proper_secant() {
        let circle = json!({"geometry": {"kind": "circle",
            "center": {"u": 0.0, "v": 0.0}, "radius": 2.0}});
        for (start, end, crosses) in [
            ([-3.0, 0.0], [3.0, 0.0], true),
            ([-3.0, -3.0], [3.0, 3.0], true),
            ([-3.0, 2.0], [3.0, 2.0], false),
            ([-3.0, 3.0], [3.0, 3.0], false),
            ([-3.0, 0.0], [0.0, 0.0], false),
            ([0.0, 0.0], [0.0, 0.0], false),
        ] {
            assert_eq!(cuts_circle(&line("line", start, end), &circle), crosses);
        }
    }

    #[test]
    fn diagonals_of_a_square_taken_whole_are_construction() {
        let s = 10.0;
        let entities = [
            line("e1", [s, -s], [-s, -s]),
            line("e2", [-s, -s], [-s, s]),
            line("e3", [-s, s], [s, s]),
            line("e4", [s, s], [s, -s]),
            line("d1", [s, -s], [-s, s]),
            line("d2", [-s, -s], [s, s]),
            // From the boundary to outside, and wholly inside: neither splits the square.
            line("out", [s, 0.0], [2.0 * s, 0.0]),
            line("in", [-1.0, 0.0], [1.0, 0.0]),
            // Along an edge: on the boundary all the way.
            line("edge", [s, -s], [s, s]),
        ];
        let refs: Vec<&Value> = entities.iter().collect();
        let sketch = json!({"profiles": [[member("e1"), member("e2"), member("e3"),
                                          member("e4")]]});
        let crossing = crossing(&sketch, &refs);
        assert_eq!(
            crossing.iter().map(String::as_str).collect::<Vec<_>>(),
            ["d1", "d2"]
        );
    }

    #[test]
    fn a_line_already_construction_or_bounding_a_profile_is_left_alone() {
        let mut d1 = line("d1", [10.0, 0.0], [0.0, 10.0]);
        d1["construction"] = json!(true);
        let entities = [
            line("e1", [0.0, 0.0], [10.0, 0.0]),
            line("e2", [10.0, 0.0], [0.0, 10.0]),
            line("e3", [0.0, 10.0], [0.0, 0.0]),
            d1,
        ];
        let refs: Vec<&Value> = entities.iter().collect();
        let sketch = json!({"profiles": [[member("e1"), member("e2"), member("e3")]]});
        assert!(crossing(&sketch, &refs).is_empty());
    }

    #[test]
    fn a_chord_across_a_circle_taken_whole_is_construction() {
        let circle = json!({"id": "c", "geometry": {"kind": "circle",
            "center": {"u": 0.0, "v": 0.0}, "radius": 5.0}});
        let entities = [circle, line("chord", [-5.0, 0.0], [5.0, 0.0])];
        let refs: Vec<&Value> = entities.iter().collect();
        let sketch = json!({"profiles": [[member("c")]]});
        assert_eq!(crossing(&sketch, &refs).len(), 1);
    }

    /// A square loop (a to d) and a tab loop beside it (t1 to t4), with a line (x) in no loop.
    fn square_and_tab() -> (Value, Vec<Value>) {
        let sketch = json!({"id": "s", "profiles": [
            pieces_loop(&["a", "b", "c", "d"]), pieces_loop(&["t1", "t2", "t3", "t4"])]});
        let entities = vec![
            line("a", [0.0, 0.0], [10.0, 0.0]),
            line("b", [10.0, 0.0], [10.0, 10.0]),
            line("c", [10.0, 10.0], [0.0, 10.0]),
            line("d", [0.0, 10.0], [0.0, 0.0]),
            line("t1", [10.0, 3.0], [14.0, 3.0]),
            line("t2", [14.0, 3.0], [14.0, 7.0]),
            line("t3", [14.0, 7.0], [10.0, 7.0]),
            line("t4", [10.0, 7.0], [10.0, 3.0]),
            line("x", [5.0, 5.0], [12.0, 5.0]),
        ];
        (sketch, entities)
    }

    fn extrude(regions: Value) -> Value {
        json!({"id": "e", "definition": {"kind": "operation", "value": {"kind": "extrude", "value": {"profile": {"kind":"planar", "value": {
            "kind": "sketch_regions", "value": {"sketch": "s", "regions": regions}}}}}}, "dependencies": [], "source_properties": {}, "source_content": [], "outputs": [], "ordinal": 0})
    }

    fn strays(sketch: &Value, entities: &[Value], features: &[Value]) -> Vec<String> {
        let refs: Vec<&Value> = entities.iter().collect();
        stray_curves(sketch, &refs, features, false)
            .into_iter()
            .collect()
    }

    #[test]
    fn a_loop_no_feature_takes_is_construction_with_the_curves_in_no_loop() {
        let (sketch, entities) = square_and_tab();
        let features = [extrude(json!([{"kind": "loops", "outer": 0, "holes": []}]))];
        assert_eq!(
            strays(&sketch, &entities, &features),
            ["t1", "t2", "t3", "t4", "x"]
        );
        // Both loops taken: only the line in no loop.
        let features = [extrude(
            json!([{"kind": "loops", "outer": 0, "holes": []}, {"kind": "loops", "outer": 1, "holes": []}]),
        )];
        assert_eq!(strays(&sketch, &entities, &features), ["x"]);
    }

    #[test]
    fn a_list_of_loops_counts_its_loops_and_the_whole_sketch_keeps_every_curve() {
        let (sketch, entities) = square_and_tab();
        let listed = json!({"id": "e", "definition": {"kind": "operation", "value": {"kind": "extrude", "value": {"profile": {"kind":"planar", "value": {
            "kind": "sketch_profiles", "value": {"sketch": "s", "profiles": [0]}}}}}}, "dependencies": [], "source_properties": {}, "source_content": [], "outputs": [], "ordinal": 0});
        assert_eq!(
            strays(&sketch, &entities, &[listed]),
            ["t1", "t2", "t3", "t4", "x"]
        );
        // The whole sketch takes every region its curves bound, which the profile table may
        // not list in full: nothing is inferred.
        let whole = json!({"id": "e", "definition": {"kind": "operation", "value": {"kind": "extrude", "value": {"profile": {"kind":"planar", "value": {
            "kind": "sketch", "value": "s"}}}}}, "dependencies": [], "source_properties": {}, "source_content": [], "outputs": [], "ordinal": 0});
        assert!(strays(&sketch, &entities, &[whole]).is_empty());
    }

    #[test]
    fn the_curves_of_a_trimmed_region_taken_stay_solid() {
        let (sketch, entities) = square_and_tab();
        // Line ranges are fractions of the line: the tab's three outer sides whole, and the
        // stretch of the square's side between them.
        let trimmed = json!({"kind": "trimmed", "outer_boundary": [
            {"entity": "t1", "parameter_range": [0.0, 1.0], "reversed": false},
            {"entity": "t2", "parameter_range": [0.0, 1.0], "reversed": false},
            {"entity": "t3", "parameter_range": [0.0, 1.0], "reversed": false},
            {"entity": "b", "parameter_range": [0.3, 0.7], "reversed": true}], "hole_boundaries": []});
        let features = [
            extrude(json!([{"kind": "loops", "outer": 0, "holes": []}])),
            extrude(json!([trimmed])),
        ];
        assert_eq!(strays(&sketch, &entities, &features), ["t4", "x"]);
        // A trimmed region with no boundary, or one that doesn't close (the curves finishing
        // it are not named), says nothing about which curves it needs.
        for boundary in [
            json!([]),
            json!([{"entity": "t1", "parameter_range": [0.0, 1.0], "reversed": false},
                   {"entity": "t2", "parameter_range": [0.0, 1.0], "reversed": false}]),
        ] {
            let features = [
                extrude(json!([{"kind": "loops", "outer": 0, "holes": []}])),
                extrude(
                    json!([{"kind": "trimmed", "outer_boundary": boundary, "hole_boundaries": []}]),
                ),
            ];
            assert!(strays(&sketch, &entities, &features).is_empty());
        }
    }

    #[test]
    fn a_line_range_is_a_fraction_of_the_line() {
        let (_, entities) = square_and_tab();
        let refs: Vec<&Value> = entities.iter().collect();
        let tab = |piece: [f64; 2]| {
            json!([{"entity": "t1", "parameter_range": [0.0, 1.0], "reversed": false},
                   {"entity": "t2", "parameter_range": [0.0, 1.0], "reversed": false},
                   {"entity": "t3", "parameter_range": [0.0, 1.0], "reversed": false},
                   {"entity": "b", "parameter_range": piece, "reversed": true}])
        };
        // 30% to 70% of the square's 10 mm side closes the 4 mm tab.
        let ring = trimmed_ring(tab([0.3, 0.7]).as_array().unwrap(), &refs).unwrap();
        assert!((ring_area(&ring).abs() - 16.0).abs() < 1e-6, "{ring:?}");
        // Read as millimeters, the same stretch would run past the line's end.
        assert!(trimmed_ring(tab([3.0, 7.0]).as_array().unwrap(), &refs).is_none());
    }
    #[test]
    fn elliptical_region_sampling_bounds_and_interior_stay_in_the_exact_chart() {
        for span in [1.0_f64, 4.0, std::f64::consts::TAU] {
            let ellipse = serde_json::json!({"id":"oval", "geometry":{"kind":"ellipse",
                "center":{"u":3.0,"v":4.0},"major_radius":6.0,"minor_radius":2.0,
                "major_angle":std::f64::consts::FRAC_PI_2}});
            let end = [3.0 - 2.0 * span.sin(), 4.0 + 6.0 * span.cos()];
            let chord = line("chord", end, [3.0, 10.0]);
            let entities = vec![&ellipse, &chord];
            let mut uses = vec![
                serde_json::json!({"entity":"oval","parameter_range":[0.0,span],"reversed":false}),
            ];
            if span < std::f64::consts::TAU {
                uses.push(serde_json::json!({"entity":"chord","parameter_range":[0.0,1.0],"reversed":false}));
            }
            let ring = trimmed_ring(&uses, &entities).unwrap();
            let point = interior_point(&ring, &[], boundary_error(&entities).unwrap()).unwrap();
            assert!(((point[0] - 3.0) / 2.0).powi(2) + ((point[1] - 4.0) / 6.0).powi(2) < 1.0);
            let (low, high) = trimmed_bounds(&uses, &entities, |p| p[1]).unwrap();
            assert!((high - 10.0).abs() < 1e-12);
            let expected = if span >= std::f64::consts::PI {
                -2.0
            } else {
                end[1]
            };
            assert!((low - expected).abs() < 1e-12);
        }
    }

    #[test]
    fn a_trimmed_spline_bounds_a_region_with_its_used_part_only() {
        // v = 2u - u² with its top at (1, 1); u is twice the parameter.
        let hill = json!({"id":"hill","geometry":{"kind":"nurbs","curve":{"degree":2,
            "periodic":false,"knots":[0.,0.,0.,1.,1.,1.],"poles":{"kind":"polynomial",
            "points":[{"u":0.,"v":0.},{"u":1.,"v":2.},{"u":2.,"v":0.}]}}}});
        let level = line("level", [-1.0, 0.75], [3.0, 0.75]);
        let entities = vec![&hill, &level];
        for (range, reversed) in [([0.25, 0.75], false), ([0.75, 0.25], true)] {
            let uses = [
                json!({"entity":"hill","parameter_range":range,"reversed":reversed}),
                json!({"entity":"level","parameter_range":[0.375,0.625],"reversed":true}),
            ];
            for refined in [false, true] {
                let (rings, error) =
                    sampled_trimmed_rings(&[&uses], &entities, refined, &[Rim::Plain], false)
                        .unwrap();
                assert!(error < 1e-3);
                // The cap above the level line: two thirds of its width times its height.
                assert!((ring_area(&rings[0]) - 1.0 / 6.0).abs() < 1e-3);
                let point = interior_point(&rings[0], &[], error).unwrap();
                let top = 2.0 * point[0] - point[0] * point[0];
                assert!(point[1] > 0.75 && point[1] < top);
            }
            let (low, high) = trimmed_bounds(&uses, &entities, |p| p[1]).unwrap();
            assert!(low <= 0.75 && low > 0.7499 && high >= 1.0 && high < 1.0003);
        }
        let outside = [
            json!({"entity":"hill","parameter_range":[0.25,1.5],"reversed":false}),
            json!({"entity":"level","parameter_range":[0.375,0.625],"reversed":true}),
        ];
        assert!(
            sampled_trimmed_rings(&[&outside], &entities, false, &[Rim::Plain], true).is_none()
        );
    }
}
