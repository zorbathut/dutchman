//! Sweeps, as SolidCraft sweep features.
//!
//! A solid or surface sweep of one sketch profile along planar sketch curves maps with
//! rotation-minimizing, fixed or fixed-binormal orientation, optional twist and end scale,
//! or one guide rail. A circular section stated by its diameter is drawn in a helper sketch
//! at an end of its open path. A whole-sketch path or rail maps when it has one curve. A solid
//! sweep's path may join the curves of several planar sketches into one open chain. Taper, explicit
//! corner transitions, several sections, partial paths, tangent extension, simplification
//! and other orientation or profile interpolation laws are not mapped.

use serde_json::{json, Map, Value};

use super::extrude::{body_names, first_body, operation};
use super::profile::profile;
use super::sketch::number;
use super::{name, Context};

/// How far from the whole path (as a fraction of it) a sweep's extent may be and still be it.
const WHOLE: f64 = 1e-9;

/// Maps a sweep feature whose operation is `definition`.
pub(crate) fn map(feature: &Value, definition: &Value, ctx: &mut Context) -> Result<Value, String> {
    let shape = definition.get("shape").unwrap_or(&Value::Null);
    let surface = match shape.get("kind").and_then(Value::as_str) {
        Some("solid") => false,
        Some("surface") => true,
        _ => return Err("its swept shape is not resolved".to_owned()),
    };
    if shape
        .get("sections")
        .and_then(Value::as_array)
        .is_some_and(|sections| !sections.is_empty())
    {
        return Err("sweeps through several sections are not mapped yet".to_owned());
    }
    let section = shape.get("section").unwrap_or(&Value::Null);
    let generated = match section.get("kind").and_then(Value::as_str) {
        Some("profile") => false,
        Some("generated") => true,
        _ => return Err("its sweep section is not resolved".to_owned()),
    };
    if definition.get("path_tangent").and_then(Value::as_bool) == Some(true) {
        return Err(
            "sweeps that extend the path through tangent-connected edges are not mapped yet"
                .to_owned(),
        );
    }
    if definition.get("linearize").and_then(Value::as_bool) == Some(true) {
        return Err(
            "sweeps that simplify linear edges and planar faces are not mapped yet".to_owned(),
        );
    }
    // A section the source states by size alone is drawn once the path places it.
    let drawn = if generated {
        None
    } else {
        let (sketch_id, mut profiles) = profile(section.get("value"), ctx)?;
        if !surface {
            let reference = section.get("value").map(super::profile::planar);
            super::profile::keep_holes(reference, &sketch_id, &mut profiles, ctx);
        }
        let sketch = ctx
            .sketches
            .get(&sketch_id)
            .ok_or("its sketch is not an earlier mapped sketch")?
            .feature;
        Some((sketch, profiles))
    };

    let topological =
        definition.pointer("/path/kind").and_then(Value::as_str) == Some("historical_edges");
    if generated && topological {
        return Err(
            "a circular section along input edges is not mapped yet; draw the path in a sketch"
                .to_owned(),
        );
    }
    // Edges that a construction curve's picks state become a 3D sketch of their own.
    let wire_edges =
        if definition.pointer("/path/kind").and_then(Value::as_str) == Some("wire_edges") {
            Some(
                definition
                    .pointer("/path/value/edges")
                    .and_then(Value::as_array)
                    .filter(|edges| !edges.is_empty())
                    .ok_or("its path is malformed")?,
            )
        } else {
            None
        };
    let (path_sketch, path, edges) = if topological {
        if !crate::VersionGate::TopologicalEdges.supported(ctx.target_version) {
            return Err("sweep paths of input edges need SolidCraft 0.44 or newer; choose a newer target to keep this feature editable".to_owned());
        }
        let selection = definition.get("path").ok_or("it has no path")?;
        let (inputs, points) = super::blend::historical(feature, selection, ctx)?;
        if inputs.iter().any(super::blend::Input::is_curve) {
            return Err(
                "sweep paths along elliptical or spline input edges are not supported yet"
                    .to_owned(),
            );
        }
        super::blend::connected(&inputs)?;
        if let Some((sketch, path)) = super::edge_path::sketch(feature, selection, &inputs, ctx)? {
            let path = path.into_iter().map(Value::from).collect();
            (Some(sketch), path, None)
        } else {
            (None, Vec::new(), Some((inputs, points)))
        }
    } else if definition.pointer("/path/kind").and_then(Value::as_str) == Some("sketch_chain") {
        if surface {
            return Err("surface sweeps along the curves of several sketches are not mapped: SolidCraft's surface sweep path holds the curves of one sketch".to_owned());
        }
        if generated {
            return Err("a circular section along the curves of several sketches is not mapped yet; draw the section in a sketch".to_owned());
        }
        if !crate::VersionGate::CrossSketchPath.supported(ctx.target_version) {
            return Err("sweep paths across several sketches need SolidCraft 0.69 or newer; choose a newer target to keep this feature editable".to_owned());
        }
        let (sketch, path) = chain(definition.pointer("/path/value"), ctx)?;
        (Some(sketch), path, None)
    } else if wire_edges.is_some() {
        (None, Vec::new(), None)
    } else {
        let (sketch, path) = curves(definition.get("path"), ctx, "path")?;
        let path = path.into_iter().map(Value::from).collect();
        (Some(sketch), path, None)
    };
    whole(definition.get("path_extent"), "path")?;
    let placed = generated
        .then(|| {
            let path = definition.get("path").unwrap_or(&Value::Null);
            super::circular_section::place(section, path, ctx)
        })
        .transpose()?;

    let mut extra = Map::new();
    match definition
        .pointer("/orientation/kind")
        .and_then(Value::as_str)
    {
        None | Some("corrected_frenet") => {}
        // Along a path in one plane, keeping the section's angle to the path tangent is the
        // rotation-minimizing sweep.
        Some("follow_path") if planar_path(definition.get("path")) => {}
        Some("follow_path") => {
            return Err(
                "sweeps that follow a path not drawn in one plane sketch are not \
                mapped yet: how the source turns the profile along it is not known"
                    .to_owned(),
            )
        }
        Some("fixed") => {
            extra.insert("orientation".to_owned(), json!("parallel"));
        }
        Some("binormal") => {
            let direction = definition.pointer("/orientation/direction");
            let coordinates = ["x", "y", "z"]
                .map(|axis| number(direction.and_then(|direction| direction.get(axis))));
            let [Some(x), Some(y), Some(z)] = coordinates else {
                return Err("its sweep binormal direction is not resolved".to_owned());
            };
            extra.insert("orientation".to_owned(), json!({"direction": [x, y, z]}));
        }
        Some("auxiliary") => {
            return Err("sweeps oriented by an auxiliary path are not mapped yet".to_owned())
        }
        Some("guide_surface") => {
            return Err("sweeps oriented by guide faces are not mapped yet".to_owned())
        }
        Some(other) => {
            return Err(format!(
                "sweeps oriented by {} are not mapped yet",
                other.replace('_', " ")
            ))
        }
    }
    match definition.get("transition").and_then(Value::as_str) {
        None | Some("transformed") => {}
        Some(transition) => {
            return Err(format!(
                "sweeps with {} corner transitions are not mapped yet",
                transition.trim_end_matches("_corner").replace('_', " ")
            ))
        }
    }
    match definition.get("transformation").and_then(Value::as_str) {
        None | Some("constant") => {}
        Some(transformation) => {
            let law = match transformation {
                "multi_section" => "multiple",
                "s_shape" => "S-shaped",
                "interpolation" => "native smooth",
                other => other,
            };
            return Err(format!(
                "sweeps with {law} section interpolation are not mapped yet"
            ));
        }
    }
    if number(definition.get("taper")).is_some_and(|taper| taper != 0.0) {
        return Err("tapered sweeps are not mapped yet".to_owned());
    }
    if let Some(scale) = number(definition.get("scale")).filter(|scale| *scale != 1.0) {
        if !(0.01..=100.0).contains(&scale) {
            return Err("sweep end scales outside 0.01 to 100 are not mapped yet".to_owned());
        }
        extra.insert("scale".to_owned(), json!(scale.to_string()));
    }
    // A twist turns a circular section onto itself, and SolidCraft would fit splines to the tube.
    let twist = number(definition.get("twist")).filter(|twist| *twist != 0.0 && !generated);
    if let Some(twist) = twist {
        if twist.abs() > 4.0 * std::f64::consts::TAU {
            return Err("sweep twists beyond four turns are not mapped yet".to_owned());
        }
        // The bound name gives the magnitude; the sweep states the sense.
        let text = match ctx.bound_parameter(feature, twist.abs()) {
            Some(name) if twist < 0.0 => format!("-{name}"),
            Some(name) => name,
            None => format!("{} deg", twist.to_degrees()),
        };
        extra.insert("twist".to_owned(), json!(text));
    }
    if let Some(rail) = definition.get("guide_rail").filter(|rail| !rail.is_null()) {
        if ["orientation", "twist", "scale"]
            .iter()
            .any(|key| extra.contains_key(*key))
        {
            return Err(
                "sweeps combining a guide rail with orientation, twist, or scale are not mapped yet"
                    .to_owned(),
            );
        }
        let (rail_sketch, rail_curves) = curves(rail.get("path"), ctx, "guide rail")?;
        whole(rail.get("extent"), "guide rail")?;
        extra.insert(
            "rails".to_owned(),
            json!([{"sketch": rail_sketch, "curves": rail_curves}]),
        );
    }
    // Each of these shapes the sweep from the end it starts at.
    if generated
        && ["orientation", "scale", "rails"]
            .iter()
            .any(|key| extra.contains_key(*key))
    {
        return Err(
            "a circular section with a fixed direction, an end scale, or a guide rail is not mapped yet: the source does not state at which end it starts"
                .to_owned(),
        );
    }
    let operation = if surface {
        "new_body"
    } else {
        first_body(operation(shape.get("op"))?, ctx)
    };
    if let Some(selection) = definition.get("targets") {
        if surface {
            return Err("its surface sweep targets are not supported yet".into());
        }
        if ctx.target_version < crate::SolidCraftVersion::V0_60_0 {
            return Err("its sweep targets need SolidCraft 0.60 or newer; choose a newer target to keep this feature editable".into());
        }
        extra.insert(
            "targets".into(),
            json!(
                super::targets::names(feature, selection, ctx).map_err(|reason| {
                    format!("its sweep target bodies could not be mapped: {reason}")
                })?
            ),
        );
    }
    let body_names = body_names(feature, ctx, operation);
    let (sketch, profiles) = match (drawn, placed) {
        (Some(drawn), _) => drawn,
        (None, Some(section)) => section.draw(feature, ctx)?,
        (None, None) => return Err("its sweep section is not resolved".to_owned()),
    };

    ctx.topological_replay_required |= topological;
    let (path_sketch, path) = match wire_edges {
        Some(wire_edges) => {
            let sketch = ctx.id();
            let (feature, wires) = super::spatial::path_sketch(sketch, wire_edges)?;
            ctx.extra.push(feature);
            (Some(sketch), wires.into_iter().map(Value::from).collect())
        }
        None => (path_sketch, path),
    };
    // Unread source options or an unstated body form: only a matching replay proves the sweep.
    ctx.native_loft_replay_required |= definition.get("native_option_names").is_some()
        || definition.get("unstated_body").is_some();
    let id = ctx.id();
    ctx.builds = true;
    let mut out = plain(
        id,
        &name(feature)
            .map(str::to_owned)
            .unwrap_or_else(|| format!("Sweep{id}")),
        sketch,
        profiles,
        operation,
    );
    if let Some(fields) = out.as_object_mut() {
        if surface {
            fields.insert("type".to_owned(), json!("surface_sweep"));
        }
        if let Some((inputs, points)) = edges {
            // Body-edge paths leave the sketch-path fields empty in the saved feature.
            fields.insert("path_sketch".to_owned(), json!(0));
            fields.insert("path".to_owned(), json!([]));
            fields.insert("path_edges".to_owned(), json!(points));
            ctx.blends.push(super::blend::Pending {
                feature: 0,
                outcome: 0,
                subject: String::new(),
                edges: inputs,
                named_edges: Vec::new(),
                carriers: Vec::new(),
                angle_chamfer: false,
                offset_chamfer: false,
                curvature: false,
                square_faces: false,
                unequal: None,
                face: None,
                extra: None,
                trimmed: false,
                path: true,
                chain: false,
            });
        } else {
            fields.insert("path_sketch".to_owned(), json!(path_sketch));
            fields.insert("path".to_owned(), json!(path));
        }
        if surface {
            fields.remove("operation");
        }
        fields.extend(extra);
        if let Some(names) = body_names {
            fields.insert("body_names".to_owned(), json!(names));
        }
    }
    Ok(out)
}

/// The most curves a path across several sketches is put in order from.
const MAX_CHAIN: usize = 256;

/// How far apart two curve ends may be and still meet: SolidCraft's joint tolerance for a path
/// of planar sketch curves (mm).
const JOINT: f64 = 1e-5;

/// The path sketch and the path entries of curves from several planar sketches, in chain order.
/// SolidCraft stores no direction per entry: it takes each from the shared end points, so the
/// curves must be proven to meet as one open chain.
fn chain(entries: Option<&Value>, ctx: &Context) -> Result<(u64, Vec<Value>), String> {
    let malformed = || "its path is malformed".to_owned();
    let entries = entries
        .and_then(Value::as_array)
        .filter(|entries| !entries.is_empty())
        .ok_or_else(malformed)?;
    if entries.len() > MAX_CHAIN {
        return Err("its path has more curves than are put in order".to_owned());
    }
    let mut links = Vec::with_capacity(entries.len());
    for entry in entries {
        let text = |key| entry.get(key).and_then(Value::as_str);
        let mapped = ctx
            .sketches
            .get(text("sketch").ok_or_else(malformed)?)
            .ok_or("its path sketch is not an earlier mapped sketch")?;
        let curve = text("curve")
            .and_then(|id| mapped.curve(id))
            .ok_or("its path uses a curve the sketch does not carry")?;
        let end = |index: Option<usize>| {
            index
                .and_then(|index| mapped.points.get(index))
                .map(|(_, point)| mapped.world(*point))
                .ok_or("its path across several sketches has a curve without two end points")
        };
        links.push((
            mapped.feature,
            curve.ids(),
            [end(curve.start)?, end(curve.end)?],
        ));
    }
    let order = order(&links.iter().map(|link| link.2).collect::<Vec<_>>())
        .ok_or("its path curves in several sketches do not meet end to end as one open chain")?;
    let mut links: Vec<_> = links.into_iter().map(Some).collect();
    let mut sketch = None;
    let mut path = Vec::new();
    for index in order {
        let (feature, ids, _) = links
            .get_mut(index)
            .and_then(Option::take)
            .ok_or_else(malformed)?;
        let first = *sketch.get_or_insert(feature);
        path.extend(ids.into_iter().map(|curve| {
            if feature == first {
                Value::from(curve)
            } else {
                json!({"sketch": feature, "curve": curve})
            }
        }));
    }
    Ok((sketch.ok_or_else(malformed)?, path))
}

/// The order in which curves with these end points form one open chain without a branch, from
/// the free end of the curve picked first; `None` when they form no such chain.
pub(super) fn order(ends: &[[[f64; 3]; 2]]) -> Option<Vec<usize>> {
    let meet = |a: &[f64; 3], b: &[f64; 3]| {
        a.iter()
            .zip(b)
            .map(|(a, b)| (a - b) * (a - b))
            .sum::<f64>()
            .sqrt()
            <= JOINT
    };
    // The curve ends that meet each curve end.
    let mut joined = Vec::with_capacity(ends.len());
    for (index, curve) in ends.iter().enumerate() {
        let [start, end] = curve;
        if meet(start, end) {
            return None;
        }
        let mut both = [None, None];
        for (slot, point) in both.iter_mut().zip(curve) {
            for (other, points) in ends.iter().enumerate() {
                for (side, at) in points.iter().enumerate() {
                    if other != index && meet(point, at) && slot.replace((other, side)).is_some() {
                        return None;
                    }
                }
            }
        }
        joined.push(both);
    }
    let (mut curve, mut side) = joined.iter().enumerate().find_map(|(index, both)| {
        let side = both.iter().position(Option::is_none)?;
        Some((index, side))
    })?;
    let mut order = vec![curve];
    // Enter each curve at one end and leave it at the other.
    while let Some((next, entered)) = *joined.get(curve)?.get(usize::from(side == 0))? {
        if order.len() >= ends.len() {
            return None;
        }
        order.push(next);
        (curve, side) = (next, entered);
    }
    (order.len() == ends.len()).then_some(order)
}

/// Whether a path is curves of one plane sketch.
fn planar_path(path: Option<&Value>) -> bool {
    matches!(
        path.and_then(|path| path.get("kind"))
            .and_then(Value::as_str),
        Some("sketch" | "sketch_curves")
    )
}

/// The SolidCraft sketch feature and curve ids a path of sketch curves uses; `what` names it
/// in the reason when it cannot be mapped.
pub(super) fn curves(
    path: Option<&Value>,
    ctx: &Context,
    what: &str,
) -> Result<(u64, Vec<String>), String> {
    let path = path.ok_or_else(|| format!("it has no {what}"))?;
    // A whole sketch with one non-construction curve has an unambiguous path. For
    // several curves, the sketch's entity table does not establish traversal order.
    if path.get("kind").and_then(Value::as_str) == Some("sketch") {
        let sketch = path
            .get("value")
            .and_then(Value::as_str)
            .ok_or_else(|| format!("its {what} sketch is not resolved"))?;
        let mapped = ctx
            .sketches
            .get(sketch)
            .ok_or_else(|| format!("its {what} sketch is not an earlier mapped sketch"))?;
        let curve = mapped
            .curve(only_curve(sketch, ctx, what)?)
            .ok_or_else(|| format!("its {what} uses a curve the sketch does not carry"))?;
        return Ok((mapped.feature, curve.ids()));
    }
    match path.get("kind").and_then(Value::as_str) {
        Some("sketch_curves") => {}
        Some("spatial_sketch_curves") => return spatial_curves(path.get("value"), ctx, what),
        Some("spatial_sketch_selection") => {
            return Err(format!(
                "a {what} in a 3D sketch given by native selection records is not mapped yet"
            ))
        }
        Some("unresolved") => return Err(format!("its {what} is not resolved")),
        Some("native") => {
            return Err(format!(
                "a {what} given by a native reference is not mapped yet"
            ))
        }
        Some("edges" | "historical_edges") => {
            return Err(format!("a {what} of topological edges is not mapped yet"))
        }
        Some("curves") => {
            return Err(format!(
                "a {what} of geometric curves outside a sketch is not mapped yet"
            ))
        }
        _ => return Err(format!("its {what} is not a set of sketch curves")),
    }
    let value = path.get("value").unwrap_or(&Value::Null);
    let sketch = value
        .get("sketch")
        .and_then(Value::as_str)
        .ok_or_else(|| format!("its {what} is malformed"))?;
    let mapped = ctx
        .sketches
        .get(sketch)
        .ok_or_else(|| format!("its {what} sketch is not an earlier mapped sketch"))?;
    let ids = value
        .get("curves")
        .and_then(Value::as_array)
        .filter(|curves| !curves.is_empty())
        .ok_or_else(|| format!("its {what} is malformed"))?
        .iter()
        .map(|entity| {
            entity
                .as_str()
                .and_then(|entity| mapped.curve(entity))
                .map(|curve| curve.ids())
                .ok_or_else(|| format!("its {what} uses a curve the sketch does not carry"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok((mapped.feature, ids.into_iter().flatten().collect()))
}

/// The one curve of a sketch picked whole as a path, by its source id.
pub(super) fn only_curve<'a>(
    sketch: &str,
    ctx: &'a Context,
    what: &str,
) -> Result<&'a str, String> {
    let mut entities = ctx.arena("sketch_entities").iter().filter(|entity| {
        entity.get("sketch").and_then(Value::as_str) == Some(sketch)
            && entity.get("construction").and_then(Value::as_bool) != Some(true)
            && entity.pointer("/geometry/kind").and_then(Value::as_str) != Some("point")
    });
    let entity = entities
        .next()
        .ok_or_else(|| format!("its {what} sketch has no path curves"))?;
    if entities.next().is_some() {
        return Err(format!(
            "a whole-sketch {what} with several curves has no resolved traversal order"
        ));
    }
    entity
        .get("id")
        .and_then(Value::as_str)
        .ok_or_else(|| format!("its {what} uses a curve the sketch does not carry"))
}

/// The SolidCraft sketch feature and wire ids of curves picked in a 3D sketch.
fn spatial_curves(
    value: Option<&Value>,
    ctx: &Context,
    what: &str,
) -> Result<(u64, Vec<String>), String> {
    let value = value.unwrap_or(&Value::Null);
    let sketch = value
        .get("sketch")
        .and_then(Value::as_str)
        .ok_or_else(|| format!("its {what} is malformed"))?;
    let mapped = ctx
        .spatial
        .get(sketch)
        .ok_or_else(|| format!("its {what} sketch is not an earlier mapped 3D sketch"))?;
    let selected = value
        .get("curves")
        .and_then(Value::as_array)
        .ok_or_else(|| format!("its {what} is malformed"))?;
    let unstated = ctx
        .row("spatial_sketches", sketch)
        .and_then(|row| row.get("construction_stated"))
        .and_then(Value::as_bool)
        == Some(false);
    let mut rows = Vec::new();
    for entity in selected {
        let row = entity
            .as_str()
            .and_then(|id| ctx.row("spatial_sketch_entities", id))
            .ok_or_else(|| format!("its {what} uses a missing 3D sketch curve"))?;
        rows.push(row);
    }
    if unstated {
        unstated_chain(&rows, what)?;
    }
    let mut ids = Vec::new();
    for entity in value
        .get("curves")
        .and_then(Value::as_array)
        .filter(|curves| !curves.is_empty())
        .ok_or_else(|| format!("its {what} is malformed"))?
    {
        let wires = entity
            .as_str()
            .and_then(|entity| mapped.wires.get(entity))
            .ok_or_else(|| format!("its {what} uses a curve the 3D sketch does not carry"))?;
        ids.extend(wires.iter().cloned());
    }
    Ok((mapped.feature, ids))
}

/// Without construction provenance, never choose a branch or omit extra curves.
/// Multi-curve carriers other than lines need a proven traversal before admission.
fn unstated_chain(rows: &[&Value], what: &str) -> Result<(), String> {
    if rows.len() <= 1 {
        return Ok(());
    }
    let reason =
        || format!("its {what} is not proven to be one chain with construction geometry unstated");
    if rows.len() > 2048 {
        return Err(reason());
    }
    let mut ends = Vec::new();
    for row in rows {
        let geometry = row.get("geometry").ok_or_else(reason)?;
        if geometry.get("kind").and_then(Value::as_str) != Some("line") {
            return Err(reason());
        }
        let a = geometry.get("start").ok_or_else(reason)?;
        let b = geometry.get("end").ok_or_else(reason)?;
        if a == b {
            return Err(reason());
        }
        if ends
            .iter()
            .any(|(x, y)| (x == &a && y == &b) || (x == &b && y == &a))
        {
            return Err(reason());
        }
        ends.push((a, b));
    }
    // Exact solved endpoints only; no snapping or inferred traversal.
    for (a, b) in &ends {
        for point in [a, b] {
            if ends
                .iter()
                .filter(|(x, y)| x == point || y == point)
                .count()
                > 2
            {
                return Err(reason());
            }
        }
    }
    for reverse in [false, true] {
        let Some((a, b)) = ends.first() else {
            return Err(reason());
        };
        let mut previous = if reverse { a } else { b };
        let mut connected = true;
        for (a, b) in ends.iter().skip(1) {
            if previous == a {
                previous = b;
            } else if previous == b {
                previous = a;
            } else {
                connected = false;
                break;
            }
        }
        if connected {
            return Ok(());
        }
    }
    Err(reason())
}

/// Refuses an extent that is not the whole of a path or rail.
fn whole(extent: Option<&Value>, what: &str) -> Result<(), String> {
    let Some(extent) = extent.filter(|extent| !extent.is_null()) else {
        return Ok(());
    };
    let along = number(extent.get("along_fraction")).unwrap_or(1.0);
    let against = number(extent.get("against_fraction")).unwrap_or(0.0);
    if (along - 1.0).abs() > WHOLE || against.abs() > WHOLE {
        return Err(format!(
            "sweeps along part of their {what} are not mapped yet"
        ));
    }
    Ok(())
}

/// Common saved form for a whole-profile sweep.
pub(super) fn plain(id: u64, name: &str, sketch: u64, profiles: Value, operation: &str) -> Value {
    json!({"id":id,"name":name,"type":"sweep","suppressed":false,
        "sketch":sketch,"profiles":profiles,"operation":operation})
}

#[cfg(test)]
mod construction_tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]
    use super::*;

    /// The twist `map` writes for a sweep twisted by `twist` radians whose feature binds the
    /// parameter `Turn`, which holds `held` radians.
    fn written_twist(twist: f64, held: f64) -> Value {
        let row = |id: &str, sketch: &str, geometry: Value| json!({"id": id, "sketch": sketch, "construction": false, "geometry": geometry});
        let ring = row(
            "ring",
            "a",
            json!({"kind": "circle", "center": {"u": 0.0, "v": 0.0}, "radius": 2.0}),
        );
        let rail = row(
            "rail",
            "b",
            json!({"kind": "line", "start": {"u": 0.0, "v": 0.0}, "end": {"u": 0.0, "v": 9.0}}),
        );
        let model = json!({"sketches": [{"id": "a"}, {"id": "b"}],
            "sketch_entities": [ring.clone(), rail.clone()]});
        let source = crate::testing::with(
            crate::testing::from_format("f3d"),
            json!([]),
            json!([{"id": "f3d:model:parameter#1", "name": "Turn", "ordinal": 0,
                "expression": "1 rad", "value": {"kind": "angle", "value": held}}]),
        );
        let mut ctx = Context::testing(&model);
        ctx.source = Some(&source);
        ctx.params
            .insert("f3d:model:parameter#1".to_owned(), "Turn".to_owned());
        for (feature, id, y, entity) in [
            (1, "a", [0.0, 1.0, 0.0], &ring),
            (2, "b", [0.0, 0.0, 1.0], &rail),
        ] {
            let frame = ([0.0; 3], [1.0, 0.0, 0.0], y);
            let entity = std::slice::from_ref(entity);
            let (_, sketch) =
                super::super::sketch::synthesized(feature, id, frame, entity).unwrap();
            ctx.sketches.insert(id.to_owned(), sketch);
        }
        let feature = json!({"id": "f", "name": "Rail",
            "source_properties": {"bound_parameter": "Turn"}});
        let definition = json!({"twist": twist,
            "shape": {"kind": "solid", "op": "new_body",
                "section": {"kind": "profile", "value": {"kind": "sketch", "value": "a"}}},
            "path": {"kind": "sketch_curves", "value": {"sketch": "b", "curves": ["rail"]}}});
        map(&feature, &definition, &mut ctx).unwrap()["twist"].clone()
    }

    #[test]
    fn a_bound_twist_follows_its_parameter_and_keeps_its_sense() {
        assert_eq!(written_twist(0.5, 0.5), "Turn");
        assert_eq!(written_twist(-0.5, 0.5), "-Turn");
        // The parameter holds another value: the number stays.
        let number = written_twist(std::f64::consts::FRAC_PI_2, 0.5);
        assert_eq!(number, "90 deg");
    }

    #[test]
    fn construction_curve_edges_become_a_3d_sketch_of_their_own() {
        let point = |x: f64, y: f64, z: f64| json!({"x": x, "y": y, "z": z});
        let edges = [
            json!({"kind":"line","start":point(0.0,0.0,0.0),"end":point(10.0,0.0,0.0)}),
            json!({"kind":"arc","center":point(10.0,0.0,5.0),"normal":point(0.0,-1.0,0.0),
                "reference_direction":point(0.0,0.0,-1.0),"radius":5.0,
                "start_angle":0.0,"end_angle":std::f64::consts::FRAC_PI_2}),
        ];
        let (sketch, wires) = super::super::spatial::path_sketch(7, &edges).unwrap();
        assert_eq!(sketch["id"], 7);
        assert_eq!(sketch["type"], "sketch");
        assert_eq!(sketch["sketch"]["view"]["three_d"], true);
        assert_eq!(wires, ["w1", "w2"]);
        assert!(sketch["sketch"]["wires"][1]["arc"].is_object());
        let spline = [json!({"kind":"native","native_kind":"x"})];
        assert!(super::super::spatial::path_sketch(8, &spline).is_err());
    }

    #[test]
    fn spatial_unknown_extra_curves_cannot_choose_a_path() {
        let line = |a, b| json!({"geometry":{"kind":"line","start":a,"end":b}});
        let a = line(0, 1);
        let b = line(1, 2);
        let branch = line(1, 3);
        let extra = line(4, 5);
        assert!(unstated_chain(&[&a], "path").is_ok());
        assert!(unstated_chain(&[&a, &b], "path").is_ok());
        for rows in [vec![&a, &b, &branch], vec![&a, &b, &extra], vec![&a, &a]] {
            assert!(unstated_chain(&rows, "path")
                .unwrap_err()
                .contains("one chain"));
            assert!(unstated_chain(&rows, "guide rail").is_err());
        }
    }

    #[test]
    fn curves_of_several_sketches_order_only_as_one_open_chain() {
        let p = |x: f64, z: f64| [x, 0.0, z];
        let (a, b, c) = (p(0.0, 0.0), p(1.0, 0.0), p(1.0, 1.0));
        assert_eq!(order(&[[a, b], [b, c]]), Some(vec![0, 1]));
        // Directions are free; the chain starts at the free end of the curve picked first.
        assert_eq!(order(&[[c, b], [b, a]]), Some(vec![0, 1]));
        let d = p(2.0, 1.0);
        assert_eq!(order(&[[b, c], [a, b], [c, d]]), Some(vec![1, 0, 2]));
        // A gap, a ring, a branch and a closed curve are no open chain.
        assert_eq!(order(&[[a, b], [c, d]]), None);
        assert_eq!(order(&[[a, b], [b, c], [c, a]]), None);
        assert_eq!(order(&[[a, b], [b, c], [b, d]]), None);
        assert_eq!(order(&[[a, b], [b, b]]), None);
        // One chain beside a ring is not one chain.
        let (e, f, g) = (p(5.0, 0.0), p(6.0, 0.0), p(6.0, 1.0));
        assert_eq!(order(&[[a, b], [e, f], [f, g], [g, e]]), None);
    }

    #[test]
    fn a_path_across_sketches_names_the_sketch_of_each_curve_outside_the_first() {
        use super::super::sketch::{Curve, Mapped, Shape};
        // One line in each of two sketches on perpendicular planes, meeting at (10, 0, 0).
        let sketch = |feature, origin, y_dir, id: &str| Mapped {
            feature,
            normal: [0.0, 0.0, 1.0],
            origin,
            x_dir: [1.0, 0.0, 0.0],
            y_dir,
            points: vec![("p1".into(), [0.0, 0.0]), ("p2".into(), [10.0, 0.0])],
            point_displacement: 0.0,
            shapes: std::collections::BTreeMap::from([(
                id.to_owned(),
                Shape::Curve(Curve {
                    pieces: Vec::new(),
                    index: 0,
                    id: "l1".into(),
                    kind: "line",
                    start: Some(0),
                    end: Some(1),
                    center: None,
                }),
            )]),
        };
        let source = json!({});
        let mut ctx = Context::testing(&source);
        ctx.sketches.insert(
            "a".into(),
            sketch(1, [0.0, 0.0, 0.0], [0.0, 1.0, 0.0], "ea"),
        );
        ctx.sketches.insert(
            "b".into(),
            sketch(2, [10.0, 0.0, 0.0], [0.0, 0.0, 1.0], "eb"),
        );
        let entries = json!([{"sketch":"a","curve":"ea"},{"sketch":"b","curve":"eb"}]);
        assert_eq!(
            chain(Some(&entries), &ctx),
            Ok((1, vec![json!("l1"), json!({"sketch":2,"curve":"l1"})]))
        );
        // Moving the second sketch off the shared end leaves a gap.
        ctx.sketches.insert(
            "b".into(),
            sketch(2, [11.0, 0.0, 0.0], [0.0, 0.0, 1.0], "eb"),
        );
        assert!(chain(Some(&entries), &ctx)
            .unwrap_err()
            .contains("do not meet end to end"));
    }

    #[test]
    fn only_a_plane_sketch_path_is_known_to_be_flat() {
        for (kind, planar) in [
            ("sketch", true),
            ("sketch_curves", true),
            ("spatial_sketch_curves", false),
            ("historical_edges", false),
        ] {
            assert_eq!(planar_path(Some(&json!({"kind": kind}))), planar, "{kind}");
        }
        assert!(!planar_path(None));
    }

    #[test]
    fn a_picked_construction_line_still_serves_as_a_path() {
        for construction in [false, true] {
            let source = json!({"spatial_sketches":[{"id":"s"}],
                "spatial_sketch_entities":[{"id":"e","sketch":"s","construction":construction}]});
            let mut ctx = Context::testing(&source);
            ctx.spatial.insert(
                "s".into(),
                super::super::spatial::Mapped {
                    feature: 1,
                    wires: std::collections::BTreeMap::from([("e".into(), vec!["w1".into()])]),
                },
            );
            let selection = json!({"sketch":"s","curves":["e"]});
            let result = spatial_curves(Some(&selection), &ctx, "path");
            assert_eq!(result.unwrap().1, vec!["w1"]);
        }
    }
}
