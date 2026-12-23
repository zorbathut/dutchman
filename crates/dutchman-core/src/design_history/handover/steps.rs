//! The steps of the history, in the source's order, and the constraints of its sketches.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{json, Map, Value};

use super::super::json::{kind, payload, rows, text, vector};
use super::geometry::{self, field3, number, P3};
use super::{loops, picks, Source, Values};

/// Every step of the timeline. A step the projection writes no row for is still listed.
pub(super) fn list(source: &Source<'_>, projected: &Value) -> Vec<Value> {
    let plan = source.plan;
    let by_id: BTreeMap<&str, &Value> = rows(projected, "features")
        .filter_map(|row| Some((text(row, "id")?, row)))
        .collect();
    let mut steps = Vec::new();
    for id in &plan.order.members {
        // A sketch the source keeps inside this step comes first, as a step of its own.
        for sketch in plan.owned.get(id).into_iter().flatten() {
            let Some(row) = plan
                .sketch_features
                .get(sketch)
                .and_then(|id| by_id.get(id.as_str()))
            else {
                continue;
            };
            let mut step = from_row(source, row);
            if let Some(fields) = step.as_object_mut() {
                fields.insert("part_of".into(), json!(id));
            }
            steps.push(step);
        }
        match by_id.get(id.as_str()) {
            Some(row) => steps.push(from_row(source, row)),
            None => steps.push(left_out(source, id)),
        }
    }
    steps
}

/// A step the projection leaves out because it changes no shape.
fn left_out(source: &Source<'_>, id: &str) -> Value {
    let feature = source
        .plan
        .features
        .get(id)
        .copied()
        .unwrap_or(&Value::Null);
    let operation = feature
        .pointer("/definition/operation")
        .unwrap_or(&Value::Null);
    let mut step = Map::new();
    step.insert("id".into(), json!(id));
    step.insert("name".into(), json!(text(feature, "name").unwrap_or(id)));
    step.insert(
        "suppressed".into(),
        json!(super::super::suppressed(feature).ok().flatten()),
    );
    step.insert(
        "rolled_back".into(),
        json!(source.plan.order.rolled_back.contains(id)),
    );
    step.insert("operation".into(), no_shape(operation));
    Value::Object(step)
}

fn no_shape(raw: &Value) -> Value {
    json!({"kind": "no_shape", "source_kind": source_kind(raw)})
}

/// What the source or the reader calls an operation, for a message or a log.
fn source_kind(raw: &Value) -> &str {
    match kind(raw) {
        Some("native") => text(payload(raw), "kind").unwrap_or("native"),
        Some("unresolved") => text(payload(raw), "family").unwrap_or("unresolved"),
        Some(kind) => kind,
        None => "unknown",
    }
}

fn from_row(source: &Source<'_>, row: &Value) -> Value {
    let plan = source.plan;
    let id = text(row, "id").unwrap_or_default();
    let raw = plan
        .features
        .get(id)
        .and_then(|feature| feature.pointer("/definition/operation"))
        .unwrap_or(&Value::Null);
    let mut step = Map::new();
    step.insert("id".into(), json!(id));
    step.insert("name".into(), json!(text(row, "name").unwrap_or(id)));
    if let Some(part) = text(row, "product_definition") {
        step.insert("component".into(), json!(part));
    }
    step.insert(
        "suppressed".into(),
        row.get("suppressed").cloned().unwrap_or(Value::Null),
    );
    step.insert(
        "rolled_back".into(),
        json!(
            row.pointer("/source_properties/rolled_back")
                .and_then(Value::as_str)
                == Some("true")
        ),
    );
    let uses: Vec<&str> = rows(row, "dependencies")
        .filter_map(Value::as_str)
        .collect();
    if !uses.is_empty() {
        step.insert("uses".into(), json!(uses));
    }
    let mut bound = BTreeSet::new();
    parameters_of(raw, &mut bound);
    if !bound.is_empty() {
        step.insert("uses_parameters".into(), json!(bound));
    }
    if let Some(bodies) = picks::state_before(source, id).and_then(|state| state.get("bodies")) {
        step.insert("bodies_before".into(), bodies.clone());
    }
    let makes: Vec<&str> = rows(row, "outputs").filter_map(Value::as_str).collect();
    if !makes.is_empty() {
        step.insert("makes".into(), json!(makes));
    }
    let projected = row.pointer("/definition/value").unwrap_or(&Value::Null);
    step.insert("operation".into(), operation(source, id, projected, raw));
    Value::Object(step)
}

/// The parameters an operation's sizes are bound to.
fn parameters_of<'a>(value: &'a Value, found: &mut BTreeSet<&'a str>) {
    match value {
        Value::Array(list) => list.iter().for_each(|item| parameters_of(item, found)),
        Value::Object(fields) => {
            if matches!(kind(value), Some("parameter" | "negated")) {
                found.extend(payload(value).as_str());
            }
            fields.values().for_each(|item| parameters_of(item, found));
        }
        _ => {}
    }
}

fn unread(raw: &Value, reason: &str) -> Value {
    json!({"kind": "unread", "source_kind": source_kind(raw), "reason": reason})
}

fn operation(source: &Source<'_>, id: &str, row: &Value, raw: &Value) -> Value {
    let value = payload(row);
    let described = match kind(row) {
        Some("sketch") => value
            .pointer("/sketch/sketch")
            .map(|sketch| json!({"kind": "sketch", "sketch": sketch}))
            .ok_or_else(|| "its sketch is not resolved".to_owned()),
        Some("extrude") => extrude(source, id, value, raw),
        Some("revolve") => revolve(source, id, value, raw),
        // Read from the design, not from the row: a pick that finds no stored edge is handed
        // over with what is known about it, where the row would refuse the whole step.
        _ if matches!(kind(raw), Some("fillet" | "chamfer")) => blend(source, id, raw),
        Some("hole") => hole(source, id, value, raw),
        Some("shell") => shell(source, id, value, raw),
        Some("datum_plane") => value
            .get("frame")
            .and_then(geometry::frame)
            .map(|frame| json!({"kind": "plane", "plane": frame}))
            .ok_or_else(|| "its plane is not resolved".to_owned()),
        Some("datum_axis") => value
            .get("axis")
            .and_then(axis)
            .map(|axis| json!({"kind": "axis", "axis": axis}))
            .ok_or_else(|| "its axis is not resolved".to_owned()),
        Some("datum_point") => field3(value, "position")
            .map(|at| json!({"kind": "point", "at": at}))
            .ok_or_else(|| "its point is not resolved".to_owned()),
        Some("block" | "sphere" | "torus" | "primitive") => primitive(source, id, row, raw),
        Some("stored_geometry" | "base_feature") => Ok(json!({"kind": "stored_shape"})),
        Some("tree_node" | "assembly_joint" | "insert_component" | "datum_frame") => {
            Ok(no_shape(raw))
        }
        Some("native") => Err(text(value, "projection_reason")
            .unwrap_or("only the source's own name for it is known")
            .to_owned()),
        Some(other) => Err(format!(
            "dutchman.history/1 has no description for this kind of step yet ({other})"
        )),
        None => Err("its operation is not stated".to_owned()),
    };
    described.unwrap_or_else(|reason| unread(raw, &reason))
}

fn axis(value: &Value) -> Option<Value> {
    Some(json!({"through": field3(value, "origin")?, "direction": field3(value, "direction")?}))
}

/// What a step does with its new material, and to which bodies.
fn effect(source: &Source<'_>, id: &str, row_op: Option<&Value>, targets: Option<&Value>) -> Value {
    let result = row_op
        .and_then(Value::as_str)
        .filter(|op| matches!(*op, "new_body" | "join" | "cut" | "intersect"))
        .unwrap_or("not_stated");
    let mut out = json!({"result": result});
    if result == "new_body" {
        return out;
    }
    let bodies = match targets.filter(|targets| super::super::ops::stated(targets)) {
        None => json!({"stated": "no"}),
        Some(targets) if kind(targets) == Some("all") => json!({"stated": "all"}),
        Some(targets) => {
            let mut selection = targets.clone();
            if kind(targets) == Some("selected") {
                if let Some(fields) = selection.as_object_mut() {
                    fields.remove("kind");
                }
            }
            super::super::body::input_bodies(&selection, id, source.plan).map_or_else(
                |_| json!({"stated": "unread"}),
                |ids| json!({"stated": "listed", "ids": ids}),
            )
        }
    };
    if let Some(fields) = out.as_object_mut() {
        fields.insert("bodies".into(), bodies);
    }
    out
}

/// The sketch a projected profile lies in.
fn profile_sketch(profile: &Value) -> Option<&str> {
    let value = payload(profile);
    match kind(profile)? {
        "planar" => profile_sketch(value),
        "sketch" => value.as_str(),
        _ => text(value, "sketch"),
    }
}

fn profile(source: &Source<'_>, id: &str, row: &Value) -> Result<Value, String> {
    let value = payload(row);
    let each = |rings: Vec<&Value>, hole: bool| -> Result<Vec<Value>, String> {
        rings
            .into_iter()
            .map(|ring| loops::boundary(source, ring, hole))
            .collect()
    };
    // The closed boundaries of a whole sketch, by position.
    let ring = |sketch: &str, at: &Value| -> Result<&Value, String> {
        at.as_u64()
            .and_then(|at| usize::try_from(at).ok())
            .and_then(|at| source.sketches.get(sketch)?.get("profiles")?.get(at))
            .ok_or_else(|| "its profile names a boundary the sketch does not state".to_owned())
    };
    match kind(row) {
        Some("planar") => profile(source, id, value),
        Some("sketch") => {
            let sketch = value.as_str().ok_or("its profile sketch is not stated")?;
            let rings = source
                .sketches
                .get(sketch)
                .and_then(|row| row.get("profiles"))
                .and_then(Value::as_array)
                .filter(|rings| !rings.is_empty())
                .ok_or("the closed boundaries of its profile sketch are not known")?;
            Ok(
                json!({"kind": "boundaries", "sketch": sketch, "whole_sketch": true,
                "boundaries": each(rings.iter().collect(), false)?}),
            )
        }
        Some("sketch_profiles") => {
            let sketch = text(value, "sketch").ok_or("its profile sketch is not stated")?;
            let rings = rows(value, "profiles")
                .map(|at| ring(sketch, at))
                .collect::<Result<Vec<_>, _>>()?;
            Ok(
                json!({"kind": "boundaries", "sketch": sketch, "whole_sketch": false,
                "boundaries": each(rings, false)?}),
            )
        }
        Some("sketch_regions") => {
            let sketch = text(value, "sketch").ok_or("its profile sketch is not stated")?;
            let areas = rows(value, "regions")
                .map(|region| {
                    let (outer, holes) = if kind(region) == Some("trimmed") {
                        (
                            region
                                .get("outer_boundary")
                                .ok_or("a profile area has no outer boundary")?,
                            rows(region, "hole_boundaries").collect(),
                        )
                    } else {
                        (
                            ring(sketch, region.get("outer").unwrap_or(&Value::Null))?,
                            rows(region, "holes")
                                .map(|at| ring(sketch, at))
                                .collect::<Result<Vec<_>, _>>()?,
                        )
                    };
                    Ok(json!({"outer": loops::boundary(source, outer, false)?,
                        "holes": each(holes, true)?}))
                })
                .collect::<Result<Vec<_>, String>>()?;
            Ok(json!({"kind": "areas", "sketch": sketch, "areas": areas}))
        }
        Some("sketch_entities") => {
            let sketch = text(value, "sketch").ok_or("its profile sketch is not stated")?;
            Ok(json!({"kind": "curves", "sketch": sketch,
                "curves": value.get("entities").cloned().unwrap_or(json!([]))}))
        }
        Some("historical" | "faces") => {
            Ok(json!({"kind": "faces", "faces": picks::of_row(source, id, row, "face")}))
        }
        _ => Err("the profile it uses is not known".to_owned()),
    }
}

/// The plane an extrusion ends at, moved by the offset the end states along its `travel`.
fn end_plane(stop: &Value, travel: Option<P3>) -> Result<Value, String> {
    let plane = stop.get("plane");
    let mut frame = plane
        .and_then(geometry::frame)
        .ok_or("the plane it ends at is not resolved")?;
    let offset = number(stop, "offset").unwrap_or(0.0);
    if offset != 0.0 {
        let origin = plane.and_then(|plane| field3(plane, "origin"));
        let normal = plane.and_then(|plane| field3(plane, "normal"));
        let (Some(origin), Some(normal), Some(travel)) = (origin, normal, travel) else {
            return Err("the way its end offset runs is not known".to_owned());
        };
        if geometry::dot(normal, travel).abs() < 1.0 - 1e-9 {
            return Err(
                "it ends at an offset from a plane that is not parallel to its sketch".to_owned(),
            );
        }
        if let Some(fields) = frame.as_object_mut() {
            fields.insert(
                "origin".into(),
                json!(geometry::along(origin, travel, offset)),
            );
        }
    }
    Ok(frame)
}

/// One end of an extrusion. `stated` is the design's own limit for this end, and `travel` the
/// unit direction this end is reached in.
fn end(
    source: &Source<'_>,
    id: &str,
    side: &Value,
    stated: Option<&Value>,
    taper: Option<&Value>,
    travel: Option<P3>,
) -> Result<Value, String> {
    let stop = side
        .get("termination")
        .ok_or("where it ends is not stated")?;
    if stop.get("offset_side").is_some() {
        return Err("the side its end offset runs to is not stated".to_owned());
    }
    let amount = stated
        .filter(|limit| kind(limit) == Some("amount"))
        .map(payload);
    let mut out = match kind(stop) {
        Some("blind") => {
            let length = number(stop, "length").ok_or("its length is not a number")?;
            json!({"kind": "distance", "distance": source.dimension(length, "mm", amount)})
        }
        Some("through_all") => json!({"kind": "through_all"}),
        Some("through_next") => json!({"kind": "next"}),
        Some("to_plane") => {
            json!({"kind": "plane", "plane": end_plane(stop, travel)?})
        }
        Some("to_vertex") => {
            let at = stop
                .pointer("/vertex/value")
                .and_then(vector)
                .ok_or("the point it ends at is not resolved")?;
            json!({"kind": "point", "at": at})
        }
        Some(shape @ ("to_face" | "to_shape")) => {
            let key = if shape == "to_face" { "face" } else { "target" };
            let selection = stop.get(key).unwrap_or(&Value::Null);
            let mut out = json!({"kind": "face",
                "faces": picks::of_row(source, id, selection, "face")});
            if let (Some(offset), Some(fields)) = (number(stop, "offset"), out.as_object_mut()) {
                fields.insert("offset".into(), source.dimension(offset, "mm", None));
            }
            out
        }
        _ => return Err("where it ends is not known".to_owned()),
    };
    if let (Some(angle), Some(fields)) = (number(side, "draft"), out.as_object_mut()) {
        // A positive taper grows the section outward, away from the profile plane.
        fields.insert("taper".into(), source.dimension(angle, "rad", taper));
    }
    Ok(out)
}

fn extrude(source: &Source<'_>, id: &str, row: &Value, raw: &Value) -> Result<Value, String> {
    let raw = payload(raw);
    let outside = row.get("outside").filter(|outside| !outside.is_null());
    if outside.is_some_and(|outside| super::super::json::literal(outside) != Some(&json!(false))) {
        return Err(
            "it fills the outside of its profile, which dutchman.history/1 has no description for yet"
                .to_owned(),
        );
    }
    let selected = row.get("profile").ok_or("its profile is not stated")?;
    let section = profile(source, id, selected)?;
    let mut out = Map::new();
    out.insert("kind".into(), json!("extrude"));
    out.insert("profile".into(), section);

    let normal = profile_sketch(selected)
        .and_then(|sketch| source.sketches.get(sketch))
        .and_then(|sketch| sketch.pointer("/placement/frame"))
        .and_then(|frame| field3(frame, "normal"));
    let sign = match row.get("direction").and_then(kind) {
        Some("profile_normal") => Some(1.0),
        Some("reversed_profile_normal") => Some(-1.0),
        _ => None,
    };
    let direction: Option<P3> = normal
        .zip(sign)
        .map(|(normal, sign)| geometry::along([0.0; 3], normal, sign));
    out.insert("direction".into(), json!(direction));
    out.insert("start".into(), start(source, id, row, raw)?);

    let extent = row.get("extent").ok_or("how far it goes is not stated")?;
    let span = raw.get("span").unwrap_or(&Value::Null);
    let taper = |key: &str| raw.get("draft").and_then(|draft| draft.get(key));
    let side = |key: &str| {
        extent
            .get(key)
            .ok_or_else(|| "how far it goes is not stated".to_owned())
    };
    match kind(extent) {
        Some("one_sided") => {
            // The design may state the length at either end of its span.
            let backward = span.pointer("/end/kind").and_then(Value::as_str) == Some("at_origin");
            let key = if backward { "start" } else { "end" };
            out.insert(
                "first".into(),
                end(
                    source,
                    id,
                    side("side")?,
                    span.get(key),
                    taper(key),
                    direction,
                )?,
            );
        }
        Some("two_sided") => {
            out.insert(
                "first".into(),
                end(
                    source,
                    id,
                    side("first")?,
                    span.get("end"),
                    taper("end"),
                    direction,
                )?,
            );
            out.insert(
                "second".into(),
                end(
                    source,
                    id,
                    side("second")?,
                    span.get("start"),
                    taper("start"),
                    direction.map(|direction| geometry::along([0.0; 3], direction, -1.0)),
                )?,
            );
        }
        Some("symmetric") => {
            // The row states the whole length; each end gets its half.
            let whole = side("side")?;
            let mut half = whole.clone();
            if let Some(length) = half.pointer_mut("/termination/length") {
                *length = json!(length.as_f64().ok_or("its length is not a number")? / 2.0);
            }
            let amount = span
                .get("amount")
                .map(|amount| json!({"kind": "amount", "value": amount}));
            let one = end(source, id, &half, amount.as_ref(), taper("end"), direction)?;
            out.insert("first".into(), one.clone());
            out.insert("second".into(), one);
            out.insert("symmetric".into(), json!(true));
        }
        _ => return Err("how far it goes is not known".to_owned()),
    }
    if let Some(solid) = row.get("solid") {
        out.insert("solid".into(), solid.clone());
    }
    if row.get("inner_wire_taper").is_some() {
        out.insert("holes_taper_with_outside".into(), json!(true));
    }
    out.insert(
        "effect".into(),
        effect(
            source,
            id,
            row.get("op"),
            raw.pointer("/output/boolean/targets"),
        ),
    );
    if raw.pointer("/output/body/kind").and_then(Value::as_str) == Some("thin") {
        return Err(
            "a thin wall extrusion has no description in dutchman.history/1 yet".to_owned(),
        );
    }
    Ok(Value::Object(out))
}

/// Where an extrusion starts.
fn start(source: &Source<'_>, id: &str, row: &Value, raw: &Value) -> Result<Value, String> {
    let from = row.get("start").unwrap_or(&Value::Null);
    match kind(from) {
        Some("profile_plane") => Ok(json!({"kind": "profile"})),
        Some("offset_profile_plane") => {
            let offset = number(from, "offset").ok_or("its start offset is not a number")?;
            Ok(json!({"kind": "offset", "distance":
                source.dimension(offset, "mm", raw.pointer("/origin/value"))}))
        }
        Some("from_face") => {
            let faces = picks::of_row(source, id, from.get("face").unwrap_or(&Value::Null), "face");
            let offset = number(from, "offset").unwrap_or(0.0);
            Ok(json!({"kind": "face", "faces": faces, "offset":
                source.dimension(offset, "mm", raw.pointer("/origin/value/offset"))}))
        }
        Some("from_plane") => from
            .get("plane")
            .and_then(geometry::frame)
            .map(|plane| json!({"kind": "plane", "plane": plane}))
            .ok_or_else(|| "the plane it starts at is not resolved".to_owned()),
        _ => Err("where it starts is not stated".to_owned()),
    }
}

fn revolve(source: &Source<'_>, id: &str, row: &Value, raw: &Value) -> Result<Value, String> {
    let raw = payload(raw);
    let built = row
        .pointer("/construction/value")
        .ok_or("its construction is not stated")?;
    let section = profile(
        source,
        id,
        built.get("profile").ok_or("its profile is not stated")?,
    )?;
    let around = built
        .get("axis")
        .and_then(axis)
        .ok_or("its axis is not resolved")?;
    let extent = built
        .get("extent")
        .ok_or("how far it turns is not stated")?;
    let span = raw.get("span").unwrap_or(&Value::Null);
    let turn = |stop: Option<&Value>, stated: Option<&Value>, half: bool| match stop.and_then(kind)
    {
        Some("angle") => {
            let angle = stop
                .and_then(|stop| number(stop, "angle"))
                .ok_or("its angle is not a number")?;
            let angle = if half { angle / 2.0 } else { angle };
            Ok(json!({"kind": "angle", "angle": source.dimension(angle, "rad", stated)}))
        }
        Some("to_first") => Ok(json!({"kind": "next"})),
        _ => Err("where it stops turning has no description in dutchman.history/1 yet"),
    };
    let amount = |key: &str| {
        span.get(key)
            .filter(|limit| kind(limit) == Some("amount"))
            .map(payload)
    };
    let mut out = Map::new();
    out.insert("kind".into(), json!("revolve"));
    out.insert("profile".into(), section);
    out.insert("axis".into(), around);
    match kind(extent) {
        Some("one_sided") => {
            out.insert(
                "first".into(),
                turn(extent.get("termination"), amount("end"), false)?,
            );
        }
        Some("two_sided") => {
            out.insert(
                "first".into(),
                turn(extent.get("first"), amount("end"), false)?,
            );
            out.insert(
                "second".into(),
                turn(extent.get("second"), amount("start"), false)?,
            );
        }
        Some("symmetric") => {
            let one = turn(extent.get("termination"), span.get("amount"), true)?;
            out.insert("first".into(), one.clone());
            out.insert("second".into(), one);
            out.insert("symmetric".into(), json!(true));
        }
        _ => return Err("how far it turns is not known".to_owned()),
    }
    if let Some(solid) = built.get("solid") {
        out.insert("solid".into(), solid.clone());
    }
    out.insert(
        "effect".into(),
        effect(
            source,
            id,
            row.get("op"),
            raw.pointer("/output/boolean/targets"),
        ),
    );
    Ok(Value::Object(out))
}

/// Refuses anything `value` states beyond `known`: leaving it out silently would hand over a
/// different step.
fn only(value: &Value, known: &[&str]) -> Result<(), String> {
    let other = value
        .as_object()
        .ok_or("its operation is not readable")?
        .iter()
        .find(|(key, value)| {
            // A switch stated as off is the same as one that is not stated.
            let off = value.as_bool() == Some(false)
                || super::super::json::literal(value) == Some(&json!(false));
            !known.contains(&key.as_str()) && !off && super::super::ops::stated(value)
        });
    match other {
        Some((key, _)) => Err(format!(
            "it states \"{key}\", which dutchman.history/1 has no description for yet"
        )),
        None => Ok(()),
    }
}

/// A fillet or chamfer, set by set, with each picked edge as far as it is known.
fn blend(source: &Source<'_>, id: &str, raw: &Value) -> Result<Value, String> {
    let family = kind(raw).ok_or("its kind is not stated")?;
    // The design is read past the row here, so what refuses the row for a reason other than its
    // edges refuses it here as well.
    let feature = source.plan.features.get(id).ok_or("it is not stated")?;
    super::super::suppressed(feature)?;
    if let Some(reason) = source
        .plan
        .order
        .refusals
        .get(id)
        .cloned()
        .or_else(|| super::super::unsupported_envelope(feature))
    {
        return Err(reason);
    }
    let operation = payload(raw);
    if let Some(spreads) = operation.pointer("/source_settings/dutchman:tangent_propagation") {
        if !matches!(
            spreads.pointer("/value/value").and_then(Value::as_str),
            Some("off" | "resolved")
        ) {
            return Err("which edges it runs on along is not completely known".to_owned());
        }
    }
    only(
        operation,
        &["sets", "controls", "native_options", "source_settings"],
    )?;
    if let Some(controls) = operation.get("controls").filter(|v| !v.is_null()) {
        let mut known = Vec::new();
        // The plain treatment of corners and of running over an edge is what a fillet does.
        if family == "fillet" && controls.get("corner_style").and_then(kind) == Some("rolling_ball")
        {
            known.push("corner_style");
        }
        if controls.get("overflow").and_then(kind) == Some("default") {
            known.push("overflow");
        }
        only(controls, &known)?;
    }
    let sets = operation
        .get("sets")
        .and_then(Value::as_array)
        .filter(|sets| !sets.is_empty() && sets.len() <= 256)
        .ok_or("its edge sets are not stated")?;
    let sets = sets
        .iter()
        .map(|set| {
            let face_blend = family == "fillet" && kind(set).is_some_and(|kind| kind != "edges");
            if face_blend {
                return Err(
                    "a fillet between faces has no description in dutchman.history/1 yet"
                        .to_owned(),
                );
            }
            if family == "fillet" {
                // Two empty places for hold lines are how the design says there are none.
                if rows(set, "hold").any(|line| !line.is_null()) {
                    return Err(
                        "it is held by lines, which dutchman.history/1 has no description for yet"
                            .to_owned(),
                    );
                }
                only(set, &["kind", "edges", "section", "hold"])?;
            } else {
                only(set, &["edges", "size", "flip"])?;
            }
            let edges = set.get("edges").ok_or("its edges are not stated")?;
            let (edges, spreads) = picks::blend_edges(source, id, edges);
            let mut out = Map::new();
            out.insert("edges".into(), json!(edges));
            out.insert("along_tangent_edges".into(), json!(spreads));
            let size = if family == "fillet" {
                let section = set.get("section").ok_or("its size is not stated")?;
                if section
                    .get("profile")
                    .is_some_and(|profile| kind(profile) != Some("circular"))
                {
                    return Err("its section is not a circular arc, which \
                        dutchman.history/1 has no description for yet"
                        .to_owned());
                }
                // A weight of 1 is the circular arc itself.
                let mut known = vec!["size", "profile"];
                if section
                    .get("weight")
                    .and_then(super::super::json::literal)
                    .and_then(Value::as_f64)
                    == Some(1.0)
                {
                    known.push("weight");
                }
                only(section, &known)?;
                section.get("size")
            } else {
                set.get("size")
            };
            out.insert("size".into(), blend_size(source, size)?);
            if let Some(flip) = set.get("flip").filter(|flip| !flip.is_null()) {
                let flip = super::super::json::literal(flip)
                    .and_then(Value::as_bool)
                    .ok_or("which side it measures from is bound to a parameter")?;
                out.insert("flipped".into(), json!(flip));
            }
            Ok(Value::Object(out))
        })
        .collect::<Result<Vec<_>, String>>()?;
    Ok(json!({"kind": family, "sets": sets}))
}

fn blend_size(source: &Source<'_>, size: Option<&Value>) -> Result<Value, String> {
    let size = size.ok_or("its size is not stated")?;
    let value = payload(size);
    let mm = |key: &str| source.stated(value.get(key), "mm");
    match kind(size) {
        Some("radius") => Ok(json!({"kind": "radius",
            "radius": source.stated(Some(value), "mm")?})),
        Some("chord") => Ok(json!({"kind": "chord",
            "length": source.stated(Some(value), "mm")?})),
        Some("distance") => Ok(json!({"kind": "distance",
            "distance": source.stated(Some(value), "mm")?})),
        Some("distances" | "offsets") => Ok(json!({"kind": "two_distances",
            "first": mm("first")?, "second": mm("second")?})),
        Some("distance_angle") => Ok(json!({"kind": "distance_and_angle",
            "distance": mm("distance")?, "angle": source.stated(value.get("angle"), "rad")?})),
        Some("variable") => Err(
            "a radius that changes along the edge has no description in dutchman.history/1 yet"
                .to_owned(),
        ),
        _ => Err("its size is stated in a form that is not known".to_owned()),
    }
}

fn hole(source: &Source<'_>, id: &str, row: &Value, raw: &Value) -> Result<Value, String> {
    let raw = payload(raw);
    let bore = raw.get("shape").unwrap_or(&Value::Null);
    if row.get("taper_angle").is_some() || bore.get("far_chamfer").is_some() {
        return Err(
            "its bore is tapered or has a chamfer at the far end, which dutchman.history/1 has no description for yet"
                .to_owned(),
        );
    }
    let mut out = Map::new();
    out.insert("kind".into(), json!("hole"));
    let drill = field3(row, "direction");
    let places = match row.get("placements").and_then(Value::as_array) {
        Some(places) => places
            .iter()
            .map(|place| {
                // An axis says where the drill runs, but not where it enters.
                Some(json!({"at": field3(place, "position")?,
                    "direction": field3(place, "direction")?}))
            })
            .collect::<Option<Vec<_>>>()
            .ok_or("the point where the hole starts is not stated")?,
        None => {
            let mut places = sketch_places(source, row, drill)?;
            // The points of one step can lie in several sketches, each with a row of its own.
            for more in rows(row, "additional_holes").map(payload) {
                places.extend(sketch_places(source, more, field3(more, "direction"))?);
            }
            places
        }
    };
    out.insert("places".into(), json!(places));
    // The depth is measured from this face when the source names one.
    if let Some(face) = row.get("face") {
        out.insert(
            "start_faces".into(),
            json!(picks::of_row(source, id, face, "face")),
        );
    }
    let shape = row.get("shape").unwrap_or(&Value::Null);
    if let Some(diameter) = number(shape, "diameter") {
        out.insert(
            "diameter".into(),
            source.dimension(diameter, "mm", bore.get("diameter")),
        );
    }
    let extent = row.get("extent").ok_or("how deep it goes is not stated")?;
    out.insert(
        "end".into(),
        match kind(extent) {
            Some("blind") => {
                let depth = number(extent, "length").ok_or("its depth is not a number")?;
                json!({"kind": "distance",
                    "distance": source.dimension(depth, "mm", raw.pointer("/extent/value"))})
            }
            Some("through_all") => json!({"kind": "through_all"}),
            Some("to_first" | "through_next") => json!({"kind": "next"}),
            _ => {
                return Err("where it ends has no description in dutchman.history/1 yet".to_owned())
            }
        },
    );
    let form = shape
        .pointer("/construction/value/kind")
        .unwrap_or(&Value::Null);
    let head = |keys: [(&str, &str); 2]| -> Result<Map<String, Value>, String> {
        let stated = bore
            .get("head")
            .or_else(|| bore.get("near_chamfer"))
            .map(|head| {
                if kind(head).is_some() {
                    payload(head)
                } else {
                    head
                }
            });
        keys.into_iter()
            .map(|(key, unit)| {
                let value = number(form, key).ok_or("a size of its head is not a number")?;
                Ok((
                    key.to_owned(),
                    source.dimension(value, unit, stated.and_then(|head| head.get(key))),
                ))
            })
            .collect()
    };
    let head = match kind(form) {
        Some("simple" | "simple_drilled") | None => None,
        Some("counterbore") => Some(("counterbore", head([("diameter", "mm"), ("depth", "mm")])?)),
        Some("countersink" | "chamfer") => {
            Some(("countersink", head([("diameter", "mm"), ("angle", "rad")])?))
        }
        Some(_) => return Err("the form of its head is not completely known".to_owned()),
    };
    if let Some((name, mut sizes)) = head {
        sizes.insert("kind".into(), json!(name));
        out.insert("head".into(), Value::Object(sizes));
    }
    if let Some(bottom) = row.get("bottom") {
        let mut point = Map::new();
        if kind(bottom) == Some("angled") {
            point.insert("kind".into(), json!("cone"));
            if let Some(angle) = number(bottom, "included_angle") {
                point.insert(
                    "angle".into(),
                    source.dimension(angle, "rad", bore.pointer("/bottom/value/angle")),
                );
            }
            if let Some(tip) = bottom.get("depth_to_tip") {
                point.insert("depth_includes_cone".into(), tip.clone());
            }
        } else {
            point.insert("kind".into(), json!("flat"));
        }
        out.insert("bottom".into(), Value::Object(point));
    }
    if raw.get("thread").is_some_and(|thread| !thread.is_null()) {
        // The bore is complete without it, so the step is described and says what is missing.
        out.insert("thread".into(), json!("not_described"));
    }
    out.insert(
        "effect".into(),
        effect(source, id, Some(&json!("cut")), raw.get("targets")),
    );
    Ok(Value::Object(out))
}

/// The model positions of holes drilled at sketch points.
fn sketch_places(
    source: &Source<'_>,
    row: &Value,
    direction: Option<P3>,
) -> Result<Vec<Value>, String> {
    let selected = row
        .get("profile")
        .filter(|profile| kind(profile) == Some("sketch_entities"))
        .map(payload)
        .ok_or("the sketch points it is drilled at are not listed")?;
    let frame = text(selected, "sketch")
        .and_then(|sketch| source.sketches.get(sketch))
        .and_then(|sketch| sketch.pointer("/placement/frame"))
        .ok_or("the sketch it is drilled from has no known plane")?;
    let (origin, normal, x) = field3(frame, "origin")
        .zip(field3(frame, "normal"))
        .zip(field3(frame, "u_axis"))
        .map(|((origin, normal), x)| (origin, normal, x))
        .ok_or("the sketch it is drilled from has no known plane")?;
    let y = geometry::cross(normal, x);
    let direction = direction.ok_or("which way it is drilled is not stated")?;
    rows(selected, "entities")
        .map(|id| {
            let geometry = id
                .as_str()
                .and_then(|id| source.curves.get(id))
                .and_then(|row| row.get("geometry"))
                .ok_or("a sketch point it is drilled at is missing")?;
            let [u, v] = geometry
                .get("position")
                .or_else(|| geometry.get("center"))
                .and_then(geometry::point2)
                .ok_or("it is drilled at something other than a point or a center")?;
            let at = geometry::along(geometry::along(origin, x, u), y, v);
            Ok(json!({"at": at, "direction": direction}))
        })
        .collect()
}

fn shell(source: &Source<'_>, id: &str, row: &Value, raw: &Value) -> Result<Value, String> {
    // Only the plain form is described: one thickness, on a stated side, of every body.
    if text(row, "mode") == Some("both_sides") {
        return Err(
            "it thickens both sides, which dutchman.history/1 has no description for yet"
                .to_owned(),
        );
    }
    if row.get("bodies").is_some() {
        return Err(
            "it hollows chosen bodies, which dutchman.history/1 has no description for yet"
                .to_owned(),
        );
    }
    let thickness = number(row, "thickness")
        .ok_or("its thickness has no description in dutchman.history/1 yet")?;
    let outward = row
        .get("outward")
        .and_then(Value::as_bool)
        .ok_or("which side it thickens is not stated")?;
    let removed = row
        .get("removed_faces")
        .map(|faces| picks::of_row(source, id, faces, "face"))
        .ok_or("the faces it opens are not stated")?;
    let stated = raw.pointer("/value/thickness/value/value");
    let mut out = json!({"kind": "shell", "outward": outward, "open_faces": removed,
        "thickness": source.dimension(thickness, "mm", stated)});
    if let (Some("intersection"), Some(fields)) = (text(row, "join"), out.as_object_mut()) {
        fields.insert("corners".into(), json!("sharp"));
    }
    Ok(out)
}

fn primitive(source: &Source<'_>, id: &str, row: &Value, raw: &Value) -> Result<Value, String> {
    let value = payload(row);
    let raw = payload(raw);
    let stated = raw.pointer("/shape/value").unwrap_or(&Value::Null);
    let mm = |value: f64, stated: Option<&Value>| source.dimension(value, "mm", stated);
    let size = |from: &Value, key: &str| {
        number(from, key).ok_or_else(|| format!("its {key} is not a number"))
    };
    // A radius or diameter names which of the two it is around the number itself.
    let radius = |at: &str| stated.pointer(at).map(payload);
    let mut out = match kind(row) {
        Some("block") => {
            let sizes = rows(value, "dimensions")
                .enumerate()
                .map(|(at, size)| {
                    let stated = stated.pointer(&format!("/size/{at}"));
                    size.as_f64().map(|size| mm(size, stated))
                })
                .collect::<Option<Vec<_>>>()
                .ok_or("a side of the box is not a number")?;
            json!({"kind": "box", "size": sizes, "frame": matrix_frame(value)?})
        }
        Some("sphere") => json!({"kind": "sphere", "center": field3(value, "center"),
            "radius": mm(size(value, "radius")?, radius("/radius"))}),
        Some("torus") => json!({"kind": "torus", "center": field3(value, "center"),
            "axis": field3(value, "axis"),
            "major_radius": mm(size(value, "major_radius")?, radius("/radii/0")),
            "minor_radius": mm(size(value, "minor_radius")?, radius("/radii/1"))}),
        _ => {
            let solid = value.get("solid").ok_or("its solid is not stated")?;
            let height = mm(size(solid, "height")?, stated.get("height"));
            let angle = source.dimension(size(solid, "angle")?, "rad", stated.get("angle"));
            let frame = matrix_frame(value)?;
            match kind(solid) {
                Some("cylinder") => json!({"kind": "cylinder", "height": height, "angle": angle,
                    "radius": mm(size(solid, "radius")?, radius("/radius")), "frame": frame}),
                Some("cone") => json!({"kind": "cone", "height": height, "angle": angle,
                    "bottom_radius": mm(size(solid, "radius1")?, radius("/radii/0")),
                    "top_radius": mm(size(solid, "radius2")?, radius("/radii/1")),
                    "frame": frame}),
                _ => {
                    return Err("this solid has no description in dutchman.history/1 yet".to_owned())
                }
            }
        }
    };
    if let Some(fields) = out.as_object_mut() {
        fields.insert(
            "effect".into(),
            effect(
                source,
                id,
                value.get("op"),
                raw.pointer("/output/boolean/targets"),
            ),
        );
    }
    Ok(out)
}

/// A frame from a row's 3 by 4 placement.
fn matrix_frame(value: &Value) -> Result<Value, String> {
    let column = |at: usize| -> Option<P3> {
        let list = value.get("placement")?.as_array()?;
        let [a, b, c] = list.as_slice() else {
            return None;
        };
        Some([
            a.get(at)?.as_f64()?,
            b.get(at)?.as_f64()?,
            c.get(at)?.as_f64()?,
        ])
    };
    column(3)
        .zip(column(0))
        .zip(column(1).zip(column(2)))
        .map(|((origin, x), (y, z))| {
            json!({"origin": origin, "x_axis": x, "y_axis": y, "normal": z})
        })
        .ok_or_else(|| "its placement is not resolved".to_owned())
}

/// A point or curve a constraint acts on.
fn operand(locus: &Value) -> Value {
    match kind(locus) {
        Some("origin") => json!({"at": "origin"}),
        Some(place @ ("start" | "end" | "center")) => {
            json!({"curve": payload(locus), "at": place})
        }
        Some(_) => json!({"curve": payload(locus)}),
        None if locus.is_string() => json!({"curve": locus}),
        None => json!({"at": "unread"}),
    }
}

/// A sketch constraint or dimension.
pub(super) fn constraint(values: &Values<'_>, row: &Value) -> Value {
    let rule = row.get("definition").unwrap_or(&Value::Null);
    let native = kind(rule).unwrap_or("unknown");
    let pair = |first: &str, second: &str| -> Vec<Value> {
        [first, second]
            .into_iter()
            .filter_map(|key| rule.get(key))
            .map(operand)
            .collect()
    };
    let one = || -> Vec<Value> { rule.get("entity").map(operand).into_iter().collect() };
    let entities = || -> Vec<Value> { rows(rule, "entities").map(operand).collect() };
    let mut unit = "mm";
    let (name, on) = match native {
        "coincident_loci" => ("coincident", rows(rule, "loci").map(operand).collect()),
        "point_coordinate_values" => {
            let mut on: Vec<Value> = rule.get("point").map(operand).into_iter().collect();
            on.push(json!({"at": "origin"}));
            ("coincident", on)
        }
        "same_coordinate" => {
            let relation = rule.get("relation").unwrap_or(&Value::Null);
            let on = ["first", "second"]
                .into_iter()
                .filter_map(|key| relation.get(key))
                .map(operand)
                .collect();
            let name = if text(relation, "axis") == Some("u") {
                "vertical"
            } else {
                "horizontal"
            };
            (name, on)
        }
        "tangent_loci" => ("tangent", pair("first", "second")),
        name @ ("horizontal" | "vertical" | "fixed") => (name, one()),
        name @ ("parallel" | "perpendicular" | "concentric" | "collinear" | "tangent" | "equal"
        | "curvature") => (name, pair("first", "second")),
        "midpoint" => ("midpoint", pair("point", "entity")),
        "projected_copy" => ("copy_of", pair("result", "source")),
        // The row lists curves only for a length, which is the sum over all of them.
        "distance" => ("length", entities()),
        "distance_loci" => ("distance", pair("first", "second")),
        name @ ("horizontal_distance" | "vertical_distance") => (name, pair("first", "second")),
        name @ ("radius" | "diameter") => (name, one()),
        "angle" => {
            unit = "rad";
            ("angle", pair("first", "second"))
        }
        _ => ("unread", entities()),
    };
    let mut out = Map::new();
    out.insert("id".into(), row.get("id").cloned().unwrap_or(Value::Null));
    out.insert("kind".into(), json!(name));
    out.insert("on".into(), json!(on));
    if name == "unread" {
        let label = text(rule, "native_kind").unwrap_or(native);
        out.insert("source_kind".into(), json!(label));
    }
    if let Some(id) = text(rule, "parameter") {
        if let (Some(value), true) = (values.get(id), name != "unread") {
            let stated = json!({"kind": "parameter", "value": id});
            let mut value = super::dimension(values, *value, unit, Some(&stated));
            // A dimension of zero still belongs to its parameter.
            if let Some(fields) = value.as_object_mut() {
                fields.insert("parameter".into(), json!(id));
            }
            out.insert("value".into(), value);
        }
        out.insert(
            "drives".into(),
            json!(row.get("driving").and_then(Value::as_bool) != Some(false)),
        );
    }
    if row.get("active").and_then(Value::as_bool) == Some(false) {
        out.insert("active".into(), json!(false));
    }
    Value::Object(out)
}

/// A constraint the projection has no row for, read from the design itself: what it is and what it
/// acts on when the schema has words for it, and otherwise an `unread` entry, so none is lost.
pub(super) fn stated_constraint(design: &Value, values: &Values<'_>, record: &Value) -> Value {
    let relation = record.get("relation").unwrap_or(&Value::Null);
    let mut out = described(design, values, relation).unwrap_or_else(|| {
        let mut on = Vec::new();
        acted_on(relation, &mut on);
        let name = match kind(relation) {
            Some("native") => text(payload(relation), "kind").unwrap_or("native"),
            Some(kind) => kind,
            None => "unknown",
        };
        json!({"kind": "unread", "on": on, "source_kind": name})
    });
    if let Some(fields) = out.as_object_mut() {
        fields.insert(
            "id".into(),
            record.get("id").cloned().unwrap_or(Value::Null),
        );
        match record.get("active").map(super::super::json::literal) {
            None | Some(Some(Value::Bool(true))) => {}
            Some(Some(Value::Bool(false))) => {
                fields.insert("active".into(), json!(false));
            }
            // Whether it is on depends on something that is not read.
            Some(_) => {
                fields.insert("kind".into(), json!("unread"));
                fields.insert("source_kind".into(), json!("unknown activity"));
                fields.remove("value");
                fields.remove("drives");
            }
        }
    }
    out
}

fn described(design: &Value, values: &Values<'_>, relation: &Value) -> Option<Value> {
    let value = payload(relation);
    let point = |key: &str| stated_operand(value.get(key)?);
    let size = |unit: &str| {
        let stated = value.get("value")?;
        let number = match super::super::parameters::bound(design, stated).ok()? {
            Some(bound) => bound.value,
            None => super::super::json::number(stated).ok()?,
        };
        Some(super::dimension(values, number, unit, Some(stated)))
    };
    let (name, on, size) = match kind(relation)? {
        "symmetric" => (
            "symmetric",
            vec![point("a")?, point("b")?, point("about")?],
            None,
        ),
        "equal" => (
            "equal",
            rows(value, "members")
                .map(stated_operand)
                .collect::<Option<Vec<_>>>()?,
            None,
        ),
        "length" => {
            let on = rows(value, "of")
                .map(|id| id.as_str().map(|id| json!({"curve": id})))
                .collect::<Option<Vec<_>>>()?;
            ("length", on, Some(size("mm")?))
        }
        // A doubled distance is measured to a mirrored copy, which has no words here yet.
        "distance" if value.get("doubled").and_then(Value::as_bool) != Some(true) => {
            let name = match value.get("along").filter(|along| !along.is_null()) {
                None => "distance",
                Some(along) => match kind(along)? {
                    "aligned" => "distance",
                    "horizontal" => "horizontal_distance",
                    "vertical" => "vertical_distance",
                    _ => return None,
                },
            };
            (name, vec![point("a")?, point("b")?], Some(size("mm")?))
        }
        "radial" => {
            let name = match text(value, "measure")? {
                "radius" => "radius",
                "diameter" => "diameter",
                _ => return None,
            };
            let on = json!({"curve": value.get("of")?.as_str()?});
            (name, vec![on], Some(size("mm")?))
        }
        "angle" => {
            let on = value
                .pointer("/between/value")?
                .as_array()
                .filter(|on| on.len() == 2)?
                .iter()
                .map(stated_operand)
                .collect::<Option<Vec<_>>>()?;
            ("angle", on, Some(size("rad")?))
        }
        _ => return None,
    };
    if on.is_empty() {
        return None;
    }
    let mut out = json!({"kind": name, "on": on});
    if let (Some(mut size), Some(fields)) = (size, out.as_object_mut()) {
        let parameter = value
            .get("value")
            .filter(|stated| kind(stated) == Some("parameter"))
            .and_then(|stated| payload(stated).as_str());
        // A dimension of zero still belongs to its parameter.
        if let (Some(id), Some(size)) = (parameter, size.as_object_mut()) {
            size.insert("parameter".into(), json!(id));
        }
        let driven = parameter
            .and_then(|id| rows(design, "parameters").find(|row| text(row, "id") == Some(id)))
            .is_some_and(|row| {
                row.pointer("/definition/kind").and_then(Value::as_str) == Some("driven")
            });
        fields.insert("value".into(), size);
        fields.insert("drives".into(), json!(!driven));
    }
    Some(out)
}

/// What a design operand names, when it is a curve or a point of the sketch, its origin, or one
/// of its axes.
fn stated_operand(operand: &Value) -> Option<Value> {
    let named = payload(operand).as_str()?;
    match kind(operand)? {
        "entity" => Some(json!({"curve": named})),
        "frame" if matches!(named, "origin" | "x_axis" | "y_axis") => Some(json!({"at": named})),
        _ => None,
    }
}

/// Every curve and point a relation names, for one this schema cannot describe.
fn acted_on(value: &Value, on: &mut Vec<Value>) {
    match value {
        Value::Array(list) => list.iter().for_each(|item| acted_on(item, on)),
        Value::Object(fields) => match stated_operand(value) {
            Some(operand) => {
                if on.len() < 1_000 && !on.contains(&operand) {
                    on.push(operand);
                }
            }
            None => fields.values().for_each(|item| acted_on(item, on)),
        },
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stop(normal: [f64; 3], offset: Option<f64>) -> Value {
        let [x, y, z] = normal;
        let mut stop = json!({"kind":"to_plane","plane":{"origin":{"x":1.0,"y":2.0,"z":10.0},
            "normal":{"x":x,"y":y,"z":z},"u_axis":{"x":1.0,"y":0.0,"z":0.0}}});
        if let Some(offset) = offset {
            stop["offset"] = json!(offset);
        }
        stop
    }

    #[test]
    fn a_plane_end_moves_by_its_offset_along_the_travel() {
        let (up, down) = ([0.0, 0.0, 1.0], [0.0, 0.0, -1.0]);
        for looks in [up, down] {
            for (travel, offset, z) in [(up, 2.0, 12.0), (up, -2.0, 8.0), (down, 2.0, 8.0)] {
                let plane = end_plane(&stop(looks, Some(offset)), Some(travel)).unwrap();
                assert_eq!(plane["origin"], json!([1.0, 2.0, z]));
            }
        }
        let still = end_plane(&stop(up, None), None).unwrap();
        assert_eq!(still["origin"], json!([1.0, 2.0, 10.0]));
    }

    #[test]
    fn a_plane_end_offset_without_a_known_way_is_refused() {
        let up = [0.0, 0.0, 1.0];
        assert!(end_plane(&stop(up, Some(2.0)), None).is_err());
        let slanted = stop([0.0, 0.6, 0.8], Some(2.0));
        assert!(end_plane(&slanted, Some(up)).is_err());
    }
}
