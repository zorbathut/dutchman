//! Spans and limits of extrusions and revolutions as the extents the mappers read.

use serde_json::{json, Value};
use std::borrow::Cow;

use super::json::{at_input, kind, payload, state_input_after, vector};
use super::parameters::Binder;

/// The kind of [`faces`]' answer for a pick the source pins to an earlier state: the proven
/// plane of the face, since the face need not exist where the feature is built.
pub(super) const PINNED_PLANE: &str = "pinned_plane";

// Two statements of one plane, within the bounds of the SolidCraft writer's face proof.
const PLANE_POSITION_MM: f64 = 1e-5;
const PLANE_DIRECTION: f64 = 1e-5;

mod extended;
mod fixed;
mod placed;
pub(super) use extended::stored_plane as extended_plane;
pub(super) use fixed::fix_ends;
pub(super) use placed::{place_planes, starts_at_a_constructed_plane, Profile};

/// One end of a span.
#[derive(Debug, Clone, Copy, PartialEq)]
enum End {
    AtOrigin,
    Amount(f64),
    ThroughAll,
    Next,
}

fn end(limit: &Value, binder: &Binder<'_>) -> Result<End, String> {
    match kind(limit) {
        Some("at_origin") => Ok(End::AtOrigin),
        Some("amount") => Ok(End::Amount(binder.number(payload(limit))?)),
        Some("through_all") => Ok(End::ThroughAll),
        Some("next") => Ok(End::Next),
        _ => Err(unsupported_end("an extrude", limit)),
    }
}

/// Names the end that `what` cannot have, in the user's words.
fn unsupported_end(what: &str, limit: &Value) -> String {
    let place = match kind(limit) {
        Some("at_origin") => "at its own start",
        Some("to_point") => "at a vertex",
        Some("to_plane") => "at a plane",
        Some("to_geometry") => "at a face",
        Some("next") => "at the next face",
        Some("last") => "at the last face",
        Some("unread") => return format!("{what} has an end that could not be read"),
        _ => return format!("{what} has an end of a kind that is not supported yet"),
    };
    format!("{what} that ends {place} is not supported yet")
}

/// Why a symmetric span without an amount stays unsupported, in the user's words.
fn no_symmetric_amount(limit: Option<&Value>) -> String {
    let ends = match limit.and_then(kind) {
        Some("to_point") => "and ends at a point",
        Some("to_plane") => "and ends at a plane",
        Some("to_geometry") => "and ends at a face",
        Some("next") => "and ends at the next face",
        Some("last") => "and ends at the last face",
        Some("through_all") => "through the whole part",
        _ => return "it runs to both sides, but the source does not state how far".to_owned(),
    };
    format!("it runs to both sides {ends}, which is not supported yet")
}

/// How much a symmetric amount spans in all, from what the source says it measures.
fn total(span: &Value, binder: &Binder<'_>) -> Result<f64, String> {
    total_of(span, |amount| binder.number(amount))
}

/// [`total`] with the reader of the amount, which is an angle for a revolve.
fn total_of(span: &Value, read: impl Fn(&Value) -> Result<f64, String>) -> Result<f64, String> {
    let amount = span
        .get("amount")
        .ok_or_else(|| no_symmetric_amount(span.get("limit")))?;
    let amount = read(amount)?;
    if amount <= 0.0 {
        return Err("a symmetric amount is not positive".to_owned());
    }
    match span.get("measure").and_then(Value::as_str) {
        Some("whole" | "total") => Ok(amount),
        Some("half" | "per_side") if (2.0 * amount).is_finite() => Ok(2.0 * amount),
        Some("half" | "per_side") => Err("the symmetric total is too large to project".to_owned()),
        _ => Err("the source does not state what a symmetric amount measures".to_owned()),
    }
}

fn blind(length: f64) -> Value {
    json!({"termination": {"kind": "blind", "length": length}})
}

fn through_all() -> Value {
    json!({"termination": {"kind": "through_all"}})
}

/// Restates the one side of a span that has no length as `at_origin`: a side of zero distance
/// ends on the profile plane, so the sweep has only its other side. A span whose other end is
/// on the plane too stays as stated, since it has no length at all.
pub(super) fn settle_zero_side<'a>(span: &'a Value, binder: &Binder<'_>) -> Cow<'a, Value> {
    let zero = |limit: &Value| {
        kind(limit) == Some("amount") && binder.number(payload(limit)).is_ok_and(|a| a == 0.0)
    };
    let flat = |limit: &Value| kind(limit) == Some("at_origin") || zero(limit);
    if kind(span) != Some("between") {
        return Cow::Borrowed(span);
    }
    for (side, other) in [("start", "end"), ("end", "start")] {
        if span.get(side).is_some_and(zero) && span.get(other).is_some_and(|l| !flat(l)) {
            let mut settled = span.clone();
            if let Some(limit) = settled.get_mut(side) {
                *limit = json!({"kind": "at_origin"});
            }
            return Cow::Owned(settled);
        }
    }
    Cow::Borrowed(span)
}

/// The extent of an extrusion, and whether it runs against the direction the design states.
pub(super) fn extrude(span: &Value, binder: &Binder<'_>) -> Result<(Value, bool), String> {
    if kind(span) == Some("symmetric") {
        return Ok((
            json!({"kind": "symmetric", "side": blind(total(span, binder)?)}),
            false,
        ));
    }
    if kind(span) != Some("between") {
        return Err("its span is malformed".to_owned());
    }
    let span = &*settle_zero_side(span, binder);
    let start = end(span.get("start").ok_or("the span has no start")?, binder)?;
    let stop = end(span.get("end").ok_or("the span has no end")?, binder)?;
    if matches!(start, End::Amount(a) if a == 0.0) || matches!(stop, End::Amount(a) if a == 0.0) {
        return Err("an extent of zero length is not projected".to_owned());
    }
    let one =
        |side: Value, against: bool| Ok((json!({"kind": "one_sided", "side": side}), against));
    match (start, stop) {
        (End::AtOrigin, End::Amount(length)) if length > 0.0 => one(blind(length), false),
        (End::AtOrigin, End::Amount(length)) if length < 0.0 => one(blind(-length), true),
        (End::Amount(length), End::AtOrigin) if length > 0.0 => one(blind(length), true),
        (End::Amount(length), End::AtOrigin) if length < 0.0 => one(blind(-length), false),
        (End::AtOrigin, End::Next) => one(json!({"termination":{"kind":"through_next"}}), false),
        (End::Next, End::AtOrigin) => one(json!({"termination":{"kind":"through_next"}}), true),
        (End::AtOrigin, End::ThroughAll) => one(through_all(), false),
        (End::ThroughAll, End::AtOrigin) => one(through_all(), true),
        // A negative amount starts past the profile plane, so the ends are not two sides of it.
        (End::Next, End::Amount(n)) | (End::Amount(n), End::Next) if n < 0.0 => Err(
            "an extrude between an offset on one side and the next face on the same side is not supported yet"
                .to_owned(),
        ),
        (End::Next, End::Next | End::ThroughAll | End::Amount(_))
        | (End::ThroughAll | End::Amount(_), End::Next) => {
            let side = |end| match end {
                End::Next => json!({"termination":{"kind":"through_next"}}),
                End::ThroughAll => through_all(),
                End::Amount(n) => blind(n),
                End::AtOrigin => Value::Null,
            };
            Ok((
                json!({"kind":"two_sided","first":side(stop),"second":side(start)}),
                false,
            ))
        }
        // The first side runs along the direction and the second against it.
        (End::Amount(against), End::Amount(along)) if along > 0.0 => Ok((
            json!({"kind": "two_sided", "first": blind(along), "second": blind(against)}),
            false,
        )),
        (End::Amount(against), End::ThroughAll) if against < 0.0 => {
            Err(OFFSET_BEFORE_THROUGH_ALL.to_owned())
        }
        (End::Amount(against), End::ThroughAll) => Ok((
            json!({"kind": "two_sided", "first": through_all(), "second": blind(against)}),
            false,
        )),
        (End::ThroughAll, End::Amount(along)) if along > 0.0 => Ok((
            json!({"kind": "two_sided", "first": blind(along), "second": through_all()}),
            false,
        )),
        (End::ThroughAll, End::ThroughAll) => Ok((
            // Both unbounded ends describe the same symmetric span. Keep that
            // meaning so the writer does not collapse it to a positive extent.
            json!({"kind": "symmetric", "side": through_all()}),
            false,
        )),
        // Both ends lie against the direction, so the sweep turns around. The negative second
        // extent keeps the start of the slab, as it does along the direction.
        (End::Amount(against), End::Amount(along)) if against > 0.0 => Ok((
            json!({"kind": "two_sided", "first": blind(against), "second": blind(along)}),
            true,
        )),
        (End::Amount(_), End::Amount(_)) => Err(SWAPPED_ENDS.to_owned()),
        (End::ThroughAll, End::Amount(_)) => Err(OFFSET_BEFORE_THROUGH_ALL.to_owned()),
        (End::AtOrigin, End::AtOrigin) => Err(NO_LENGTH.to_owned()),
        (End::AtOrigin, End::Amount(_)) | (End::Amount(_), End::AtOrigin) => {
            Err("the length of its span is not usable".to_owned())
        }
    }
}

/// Whether the plane states this Inventor method with no options.
fn inventor_mode(value: &Value, method: &str) -> bool {
    value.get("mode")
        == Some(
            &json!({"codec":"inventor", "method":{"kind":"text","value":method},
            "native_options":{}, "source_settings":{}}),
        )
}

/// The methods whose stored frame is the plane: a work plane, or the plane
/// surface record of a face.
fn stored_frame_mode(value: &Value) -> bool {
    inventor_mode(value, "work_plane") || inventor_mode(value, "face_surface")
}

/// Inventor names such a plane's record with one native pick and resolves
/// nothing through it, so the name is provenance and the frame is the geometry.
fn stored_plane(value: &Value) -> Result<bool, String> {
    let inputs = value.get("inputs").and_then(Value::as_array);
    let Some([input]) = inputs.map(Vec::as_slice) else {
        return Ok(false);
    };
    let selection = input.pointer("/reference/value").unwrap_or(&Value::Null);
    let picks = selection.pointer("/picks/value").and_then(Value::as_array);
    let Some([pick]) = picks.map(Vec::as_slice) else {
        return Ok(false);
    };
    if !stored_frame_mode(value)
        || input.get("role") != Some(&json!({"subject":"whole","relation":{"kind":"coincident"}}))
        || input.pointer("/reference/kind").and_then(Value::as_str) != Some("picks")
        || selection.get("at") != Some(&json!({"kind":"input"}))
        || selection.pointer("/picks/kind").and_then(Value::as_str) != Some("named")
        || pick.get("target") != Some(&json!({"kind":"native","value":{}}))
        || pick
            .get("resolved")
            .is_some_and(|v| !v.is_null() && v.as_array().is_none_or(|a| !a.is_empty()))
        || pick.get("witness").is_some_and(|v| !v.is_null())
        || pick.pointer("/native/codec").and_then(Value::as_str) != Some("inventor")
        || pick.pointer("/native/value/kind").and_then(Value::as_str) != Some("text")
        || pick
            .pointer("/native/value/value")
            .and_then(Value::as_str)
            .is_none()
        || value.get("resolved").is_none_or(|v| !v.is_object())
    {
        return Ok(false);
    }
    super::ops::refuse_stated(input, &["role", "reference"], &[])?;
    super::ops::refuse_stated(selection, &["at", "picks"], &[])?;
    super::ops::refuse_stated(pick, &["target", "resolved", "native"], &[])?;
    Ok(true)
}

/// Why a stated mode was not admitted.
fn mode_refusal(value: &Value) -> String {
    if stored_frame_mode(value) {
        "its limit construction is not supported yet".into()
    } else {
        "its limit construction mode is not supported yet".into()
    }
}

const NO_LENGTH: &str = "both ends of its span are at the same place, so it has no length";
const SWAPPED_ENDS: &str =
    "the start of its span is ahead of its sketch and its end is behind it, which is not supported yet";
const OFFSET_BEFORE_THROUGH_ALL: &str =
    "an extrude between an offset on one side and the whole part on the same side is not supported yet";

const OFFSET_BESIDE_OBJECT: &str =
    "an extrude that starts at an offset on the same side as its end at a plane, vertex, or face is not supported yet";

const NO_VERTEX_POSITION: &str =
    "a to-vertex extrude needs a resolved input vertex position; the source states none";

/// A point closer to the profile plane than this, in millimeters, lies on it.
const ON_PLANE: f64 = 1e-6;

/// Replace a stored vertex endpoint with its distance from the profile plane.
/// This uses the witness only as a point, never as a topology resolution.
///
/// A symmetric span names one point for both sides: one side reaches it and the other
/// runs equally far, so the distance is the length of each side and not the total.
pub(super) fn vertex_span(
    span: &Value,
    origin: [f64; 3],
    normal: [f64; 3],
    reversed: bool,
) -> Result<(Value, bool), String> {
    if ends_at_a_symmetric_vertex(span) {
        if !matches!(
            span.get("measure").map(Value::as_str),
            None | Some(Some("per_side"))
        ) {
            return Err(
                "it runs to both sides of its sketch, but its limiting vertex is not stated as the end of one side"
                    .into(),
            );
        }
        let limit = span.get("limit").unwrap_or(&Value::Null);
        // The two sides are equal, so it does not matter which one reaches the point.
        let distance = vertex_distance(limit, origin, normal)?.abs();
        if distance <= ON_PLANE {
            return Err(
                "its limiting vertex lies on the sketch plane, so it does not give a length".into(),
            );
        }
        return Ok((
            json!({"kind":"symmetric","measure":"per_side",
                "amount":{"kind":"literal","value":distance}}),
            true,
        ));
    }
    let mut span = span.clone();
    let mut changed = false;
    for (key, sign) in [("start", -1.0), ("end", 1.0)] {
        let Some(limit) = span.get(key) else { continue };
        if kind(limit) != Some("to_point") {
            continue;
        }
        let distance =
            vertex_distance(limit, origin, normal)? * sign * if reversed { -1.0 } else { 1.0 };
        if distance <= ON_PLANE {
            return Err("its limiting vertex is not along the selected extrude side".into());
        }
        if let Some(slot) = span.get_mut(key) {
            *slot = json!({"kind":"amount","value":{"kind":"literal","value":distance}});
            changed = true;
        }
    }
    Ok((span, changed))
}

/// [`vertex_span`] for an extrusion that starts `offset` along the profile normal. Its lengths
/// run from that start, so each vertex must lie ahead of the start on its own side.
pub(super) fn vertex_span_from_offset(
    span: &Value,
    origin: [f64; 3],
    normal: [f64; 3],
    offset: f64,
    reversed: bool,
    binder: &Binder<'_>,
) -> Result<(Value, bool), String> {
    if kind(span) != Some("between") {
        return Err("an extrude to both sides that ends at a vertex is not supported yet with a start away from its sketch".into());
    }
    for key in ["start", "end"] {
        let Some(limit) = span.get(key) else { continue };
        if kind(limit) == Some("amount") && binder.number(payload(limit))? <= 0.0 {
            return Err(OFFSET_BESIDE_OBJECT.into());
        }
    }
    let size = normal.into_iter().map(|x| x * x).sum::<f64>().sqrt();
    let [x, y, z] = origin;
    let [nx, ny, nz] = normal.map(|n| n / size * offset);
    vertex_span(span, [x + nx, y + ny, z + nz], normal, reversed)
}

/// Whether one stored vertex limits both sides of a symmetric span.
fn ends_at_a_symmetric_vertex(span: &Value) -> bool {
    kind(span) == Some("symmetric")
        && span.get("amount").is_none()
        && span.get("limit").and_then(kind) == Some("to_point")
}

/// Whether [`vertex_span`] has a stored vertex to replace in this span.
pub(super) fn has_vertex(span: &Value) -> bool {
    ends_at_a_symmetric_vertex(span)
        || ["start", "end"]
            .iter()
            .any(|key| span.get(key).and_then(kind) == Some("to_point"))
}

/// The one vertex a limit's input picks, as the limit that coincides with it.
fn vertex_pick(input: &Value) -> Result<&Value, String> {
    let refused = "its limit construction is not supported yet";
    super::ops::refuse_stated(input, &["role", "reference"], &[])?;
    if input.get("role") != Some(&json!({"subject":"whole","relation":{"kind":"coincident"}}))
        || input.pointer("/reference/kind").and_then(Value::as_str) != Some("picks")
    {
        return Err(refused.into());
    }
    let selection = input.pointer("/reference/value").ok_or(refused)?;
    super::ops::refuse_stated(selection, &["at", "picks"], &[])?;
    if selection.pointer("/picks/kind").and_then(Value::as_str) != Some("named") {
        return Err(refused.into());
    }
    let [pick] = selection
        .pointer("/picks/value")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .ok_or(refused)?
    else {
        return Err(refused.into());
    };
    super::ops::refuse_stated(pick, &["target", "native", "witness", "resolved"], &[])?;
    if pick
        .get("resolved")
        .is_some_and(|v| !v.is_null() && v != &json!([]))
    {
        return Err(refused.into());
    }
    Ok(pick)
}

/// The signed distance of a limit's one stored vertex from the profile plane, along its normal.
fn vertex_distance(limit: &Value, origin: [f64; 3], normal: [f64; 3]) -> Result<f64, String> {
    let refused = "its limit construction is not supported yet";
    let construction = payload(limit);
    super::ops::refuse_stated(
        construction,
        &["inputs", "after", "resolved", "resolved_in"],
        &[],
    )?;
    let inputs = construction
        .get("inputs")
        .and_then(Value::as_array)
        .ok_or(refused)?;
    let witnessed = inputs
        .iter()
        .filter_map(|input| input.pointer("/reference/value/picks/value"))
        .filter_map(Value::as_array)
        .flatten()
        .any(|pick| pick.pointer("/witness/point").is_some_and(|v| !v.is_null()));
    // Without a witness, only the position the source resolved the vertex to places it.
    let resolved = construction.get("resolved").filter(|v| !v.is_null());
    if !witnessed && resolved.is_none() {
        return Err(NO_VERTEX_POSITION.into());
    }
    if construction.get("after") != Some(&json!([]))
        || construction.get("resolved_in") != Some(&json!({}))
    {
        return Err(refused.into());
    }
    let pick = match inputs.as_slice() {
        // The source states the point alone.
        [] if !witnessed => None,
        [input] => Some(vertex_pick(input)?),
        _ => return Err(refused.into()),
    };
    let point = if witnessed {
        let witness = pick.and_then(|pick| pick.get("witness")).ok_or(refused)?;
        super::ops::refuse_stated(witness, &["point", "curves"], &[])?;
        if witness.get("curves") != Some(&json!([])) {
            return Err(refused.into());
        }
        witness
            .get("point")
            .and_then(super::json::vector)
            .ok_or(refused)?
    } else {
        if pick
            .and_then(|pick| pick.get("witness"))
            .is_some_and(|v| !v.is_null())
        {
            return Err(refused.into());
        }
        let _: cadmpeg_ir::design::construction::Construction<
            cadmpeg_ir::design::construction::kinds::Point,
        > = serde_json::from_value(construction.clone())
            .map_err(|e| format!("its limit construction is not completely readable: {e}"))?;
        resolved.and_then(super::json::vector).ok_or(refused)?
    };
    let norm = normal.into_iter().map(|x| x * x).sum::<f64>().sqrt();
    let distance = point
        .into_iter()
        .zip(origin)
        .zip(normal)
        .map(|((p, o), n)| (p - o) * (n / norm))
        .sum::<f64>();
    if !distance.is_finite() {
        return Err("the position of its limiting vertex is not usable".into());
    }
    Ok(distance)
}

/// A resolved constructed plane, with axes expressed in the mapper's frame names.
pub(super) fn plane(value: &Value) -> Result<Value, String> {
    let stored = stored_plane(value)?;
    super::ops::refuse_stated(
        value,
        &[
            "inputs",
            "after",
            "resolved_in",
            "resolved",
            "mode",
            "native",
        ],
        &[],
    )?;
    if !stored && value.get("mode").is_some_and(|mode| !mode.is_null()) {
        return Err(mode_refusal(value));
    }
    if ["inputs", "after", "resolved_in"].iter().any(|key| {
        if *key == "inputs" && stored {
            return false;
        }
        value.get(key).is_some_and(|v| match v {
            Value::Array(a) => !a.is_empty(),
            Value::Object(o) => !o.is_empty(),
            _ => true,
        })
    }) {
        return Err("a dependent extent plane is not supported yet".into());
    }
    let frame = value
        .get("resolved")
        .ok_or("its extent plane is unresolved")?;
    super::ops::refuse_stated(frame, &["origin", "normal", "x_axis"], &[])?;
    for key in ["origin", "normal", "x_axis"] {
        super::json::vector(
            frame
                .get(key)
                .ok_or("its extent plane frame is incomplete")?,
        )
        .ok_or("its extent plane frame is not a vector")?;
    }
    Ok(
        json!({"origin":frame.get("origin"),"normal":frame.get("normal"),"u_axis":frame.get("x_axis")}),
    )
}

/// The frame of the one datum plane a limit picks whole, as a `datum_plane` value. `None`
/// for any other selection, which then has to name faces.
pub(super) fn datum_plane(selection: &Value, plan: &super::Plan) -> Option<Result<Value, String>> {
    let [pick] = selection.pointer("/picks/value")?.as_array()?.as_slice() else {
        return None;
    };
    if pick.pointer("/target/kind").and_then(Value::as_str) != Some("datum")
        || pick.pointer("/target/value/part").is_some()
    {
        return None;
    }
    let id = pick.pointer("/target/value/feature")?.as_str()?;
    let frame = || -> Result<Value, String> {
        let _: cadmpeg_ir::design::selection::SetSelection =
            serde_json::from_value(selection.clone())
                .map_err(|e| format!("its extent selection is not completely readable: {e}"))?;
        // `native` names the source property that holds the link: provenance only.
        super::ops::refuse_stated(selection, &["at", "picks", "native"], &[])?;
        super::ops::refuse_stated(pick, &["target"], &[])?;
        if !matches!(
            selection.pointer("/at/kind").and_then(Value::as_str),
            Some("input" | "current")
        ) {
            return Err(
                "its limit plane is picked in an earlier state, which is not supported yet".into(),
            );
        }
        let datum = plan
            .features
            .get(id)
            .ok_or("its limit plane is not in the design history")?;
        let row = super::datum::project_in(datum, plan)?;
        if kind(&row) != Some("datum_plane") {
            return Err("its limit datum is not a plane".into());
        }
        let frame = row
            .pointer("/value/frame")
            .ok_or("its limit plane has no frame")?;
        Ok(json!({"kind":"datum_plane","value":frame}))
    };
    Some(frame())
}

/// Current face picks are passed to the mapper, which proves their earlier-body
/// placement. Never substitute current geometry for a historical input selection.
pub(super) fn faces(
    selection: Option<&Value>,
    feature: &str,
    plan: &super::Plan,
) -> Result<Value, String> {
    let value = selection.ok_or("its extent face selection is missing")?;
    // A pin to the state right before the feature is an input pick, read below as before.
    if let Some(after) = pinned_after(value) {
        if plan.input_after(feature) != Some(after) {
            return pinned_plane(value, feature, after, plan);
        }
    }
    if value.pointer("/at/kind").and_then(Value::as_str) != Some("current") {
        return super::unresolved_topology(
            plan_input_faces(value, feature, plan),
            Some(value),
            "extent faces",
        );
    }
    let _: cadmpeg_ir::design::selection::SetSelection = serde_json::from_value(value.clone())
        .map_err(|e| format!("its extent selection is not completely readable: {e}"))?;
    super::ops::refuse_stated(value, &["at", "picks"], &[])?;
    if value.get("at") != Some(&json!({"kind":"current"})) {
        return Err("its extent anchor is not supported yet".into());
    }
    let picks = value.get("picks").ok_or("its extent picks are missing")?;
    if kind(picks) == Some("unread") {
        return Ok(json!({"kind":"unresolved"}));
    }
    let picks = payload(picks)
        .as_array()
        .filter(|p| p.len() <= 10_000)
        .ok_or("its extent picks are not a bounded named selection")?;
    let mut ids = Vec::new();
    for pick in picks {
        super::ops::refuse_stated(pick, &["target", "resolved", "native"], &[])?;
        if pick.pointer("/target/kind").and_then(Value::as_str) == Some("native")
            && picks.len() == 1
        {
            return Ok(
                json!({"kind":"native","value":pick.pointer("/target/value").or_else(|| pick.get("native"))}),
            );
        }
        if pick.get("native").is_some()
            || !super::body::topology_target(pick.get("target").unwrap_or(&Value::Null), "face")
        {
            return Err("its extent pick is not a resolved face".into());
        }
        let resolved = pick
            .get("resolved")
            .and_then(Value::as_array)
            .ok_or("its extent face is unresolved")?;
        if resolved.is_empty() || resolved.len() > 10_000 {
            return Err("its extent pick has no bounded face resolution".into());
        }
        for face in resolved {
            if kind(face) != Some("face") {
                return Err("its extent pick is not a face".into());
            }
            if ids.len() >= 10_000 {
                return Err("its extent selects too many faces".into());
            }
            let id = payload(face)
                .as_str()
                .ok_or("its extent face identity is missing")?;
            if ids.contains(&id) {
                return Err("its extent repeats a face identity".into());
            }
            ids.push(id);
        }
    }
    Ok(json!({"kind":"faces","value":ids}))
}

/// The feature whose end state a selection is pinned to, when that is how it is anchored.
pub(super) fn pinned_after(selection: &Value) -> Option<&str> {
    let at = selection.get("at")?;
    let position = at.get("value")?;
    let member = position.get("value")?;
    (kind(at) == Some("pinned")
        && kind(position) == Some("after")
        && kind(member) == Some("feature"))
    .then(|| payload(member).as_str())
    .flatten()
}

/// What to report about an extrude whose start or end face is pinned to a later step: the
/// row holds the face's plane, and nothing of the link to that step.
pub(super) fn later_pin_notes(operation: &Value, feature: &str, plan: &super::Plan) -> Vec<String> {
    // A span that stops at the sketch travels to its stated start.
    let toward_start = operation.pointer("/span/end/kind").and_then(Value::as_str);
    let span_start = if toward_start == Some("at_origin") {
        "end"
    } else {
        "start"
    };
    let ends: std::collections::BTreeSet<&str> = [
        ("/origin/value/faces", "start"),
        ("/span/start/value/target", span_start),
        ("/span/end/value/target", "end"),
    ]
    .into_iter()
    .filter(|(pointer, _)| {
        operation
            .pointer(pointer)
            .and_then(pinned_after)
            .and_then(|after| {
                plan.pinned_faces
                    .get(&(feature.to_owned(), after.to_owned()))
            })
            .is_some_and(|pinned| pinned.later)
    })
    .map(|(_, end)| end)
    .collect();
    ends.into_iter()
        .map(|end| {
            format!(
                "its {end} face is pinned to a later step, so it {end}s on that face's plane \
                 and does not follow the later step"
            )
        })
        .collect()
}

/// One statement of a plane, and the row the model view takes for it.
struct StatedPlane {
    origin: [f64; 3],
    normal: [f64; 3],
    row: Value,
}

impl StatedPlane {
    fn read(surface: &Value) -> Result<Self, String> {
        if kind(surface) != Some("plane") {
            return Err("its pinned extent face is not planar, which is not supported yet".into());
        }
        let unread = "its pinned extent face plane is incomplete";
        let origin = surface.get("origin").and_then(vector).ok_or(unread)?;
        let normal = surface.get("normal").and_then(vector).ok_or(unread)?;
        let length = normal.iter().map(|c| c * c).sum::<f64>().sqrt();
        if !(length.is_finite() && length > 1e-12) {
            return Err(unread.into());
        }
        Ok(Self {
            origin,
            normal: normal.map(|c| c / length),
            row: json!({"origin": surface.get("origin"), "normal": surface.get("normal"),
                "u_axis": surface.get("u_axis")}),
        })
    }

    /// Whether both are one set of points; which way either normal points does not matter.
    fn coincides(&self, other: &Self) -> bool {
        let [ax, ay, az] = self.normal;
        let [bx, by, bz] = other.normal;
        let cross = [ay * bz - az * by, az * bx - ax * bz, ax * by - ay * bx];
        let apart: f64 = other
            .origin
            .iter()
            .zip(self.origin)
            .zip(self.normal)
            .map(|((there, here), n)| (there - here) * n)
            .sum();
        cross.iter().map(|c| c * c).sum::<f64>().sqrt() <= PLANE_DIRECTION
            && apart.abs() <= PLANE_POSITION_MM
    }
}

/// The plane of faces picked at the state after another feature. Each pick's plane is the
/// one its face has in that state, which must agree with the plane the pick records; a face
/// the state does not hold, or a state that is not stored, leaves the recorded plane. A pin
/// to a later feature needs both statements.
fn pinned_plane(
    value: &Value,
    feature: &str,
    after: &str,
    plan: &super::Plan,
) -> Result<Value, String> {
    super::ops::refuse_stated(value, &["at", "picks"], &[])?;
    if kind(value.get("picks").unwrap_or(&Value::Null)) != Some("named") {
        return Err("its extent faces are not named input picks".into());
    }
    let picks = value
        .pointer("/picks/value")
        .and_then(Value::as_array)
        .filter(|rows| !rows.is_empty() && rows.len() <= 10_000)
        .ok_or("its extent face picks are missing or exceed the limit")?;
    let pinned = plan
        .pinned_faces
        .get(&(feature.to_owned(), after.to_owned()))
        .ok_or(
            "its extent faces are pinned to a feature that does not come before it in its \
             timeline, which is not supported yet",
        )?;
    let mut first: Option<StatedPlane> = None;
    let mut ids = Vec::new();
    for pick in picks {
        // A pick states a context when it resolves outside the extrude's own definition.
        if pick.get("context").is_some_and(super::ops::stated) {
            return Err(
                "its pinned extent face is picked in a component occurrence or another \
                 component, which is not supported yet"
                    .into(),
            );
        }
        super::ops::refuse_stated(pick, &["target", "resolved", "witness", "native"], &[])?;
        let target = pick.get("target").ok_or("its extent pick has no target")?;
        if kind(target) != Some("native") && !super::body::topology_target(target, "face") {
            return Err("its extent pick is not a face".into());
        }
        let id = pick
            .get("resolved")
            .filter(|v| !v.is_null())
            .map(|v| {
                v.as_array()
                    .filter(|v| v.len() == 1)
                    .and_then(|v| v.first())
                    .filter(|v| kind(v) == Some("face"))
                    .and_then(|v| payload(v).as_str())
                    .ok_or("its extent pick must resolve to one face")
            })
            .transpose()?;
        if let Some(id) = id {
            if ids.contains(&id) {
                return Err("its extent repeats a face identity".into());
            }
            ids.push(id);
        }
        let recorded = pick
            .get("witness")
            .filter(|v| !v.is_null())
            .map(|witness| {
                super::ops::refuse_stated(witness, &["surface"], &[])?;
                StatedPlane::read(witness.get("surface").unwrap_or(&Value::Null))
            })
            .transpose()?;
        let stored = id
            .and_then(|id| pinned.faces.get(id))
            .map(|surface| StatedPlane::read(surface.as_ref().map_err(|why| (*why).to_owned())?))
            .transpose()?;
        // Nothing before the extrude states a later step's face, so one statement of its
        // plane is no proof: the pick and the stored state must both give it.
        if pinned.later && recorded.is_none() {
            return Err(
                "its extent face is pinned to a later step and its pick records no plane, \
                 which is not supported yet"
                    .into(),
            );
        }
        if pinned.later && stored.is_none() {
            return Err(
                "its extent face is pinned to a later step and is in no stored state there, \
                 which is not supported yet"
                    .into(),
            );
        }
        let plane = match (stored, recorded) {
            (Some(stored), Some(recorded)) => {
                if !stored.coincides(&recorded) {
                    return Err(
                        "its pinned extent face does not lie on the plane its pick records".into(),
                    );
                }
                stored
            }
            (Some(plane), None) | (None, Some(plane)) => plane,
            (None, None) => {
                return Err(
                    "its pinned extent face is in no stored state and its pick records no plane; \
                     this is not supported yet"
                        .into(),
                )
            }
        };
        match &first {
            Some(first) if !first.coincides(&plane) => {
                return Err(
                    "its pinned extent faces do not lie on one plane, which is not supported yet"
                        .into(),
                )
            }
            Some(_) => {}
            None => first = Some(plane),
        }
    }
    let plane = first.ok_or("its extent face picks are missing or exceed the limit")?;
    Ok(json!({"kind": PINNED_PLANE, "plane": plane.row}))
}

/// The picks an extent's face selection lists: the named picks, or the result the source
/// states for a rule. A rule whose result is not stated, or that also removes or extends
/// faces, is not read from its seeds.
fn listed_picks(picks: &Value) -> Result<Option<&Vec<Value>>, String> {
    match kind(picks) {
        Some("named") => Ok(picks.get("value").and_then(Value::as_array)),
        Some("rule") => {
            let rule = payload(picks);
            super::ops::refuse_stated(rule, &["terms", "excluded", "resolved"], &[])?;
            if rule
                .get("excluded")
                .and_then(Value::as_array)
                .is_some_and(|excluded| !excluded.is_empty())
            {
                return Err(
                    "its extent face selection rule removes faces, which is not supported yet"
                        .into(),
                );
            }
            let extends = rule
                .get("terms")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .any(|term| {
                    term.get("propagation").is_some_and(|propagation| {
                        !propagation.is_null() && kind(propagation) != Some("off")
                    })
                });
            if extends {
                return Err(
                    "its extent face selection rule extends past its picks, which is not supported yet"
                        .into(),
                );
            }
            rule.get("resolved")
                .and_then(Value::as_array)
                .map(Some)
                .ok_or_else(|| {
                    "its extent face selection is a rule whose result is not stated".into()
                })
        }
        _ => Err("its extent faces are not named input picks".into()),
    }
}

// Like blend edges, extent faces must belong to the consumer's stored input state.
// Native labels are provenance, never topology identities.
pub(super) fn input_faces(value: &Value, feature: &str, states: &[Value]) -> Result<Value, String> {
    // Check the inventory before inspecting selections or walking any state.
    if states.len() > 10_000 {
        return Err("its input topology exceeds the face resolution limit".into());
    }
    input_faces_in(value, feature, states.iter())
}

pub(super) fn plan_input_faces(
    value: &Value,
    feature: &str,
    plan: &super::Plan,
) -> Result<Value, String> {
    if plan.input_topology_limit_exceeded || plan.input_topologies.len() > 10_000 {
        return Err("its input topology exceeds the face resolution limit".into());
    }
    let states: Vec<Value> = plan
        .input_topologies_by_feature
        .get(feature)
        .into_iter()
        .flatten()
        .filter_map(|index| plan.input_topologies.get(*index))
        .map(|state| plan.whole(state).into_owned())
        .collect();
    input_faces_in(value, feature, states.iter())
}

fn input_faces_in<'a>(
    value: &Value,
    feature: &str,
    states: impl Iterator<Item = &'a Value> + Clone,
) -> Result<Value, String> {
    super::ops::refuse_stated(value, &["at", "picks"], &[])?;
    let at = value.get("at").ok_or("its extent faces state no state")?;
    let pinned = match kind(at) {
        Some("input") if at == &json!({"kind":"input"}) => false,
        Some("pinned") => true,
        _ => return Err("its extent faces are read in a state other than its input".into()),
    };
    let picks = listed_picks(value.get("picks").unwrap_or(&Value::Null))?
        .filter(|rows| !rows.is_empty() && rows.len() <= 10_000)
        .ok_or("its extent face picks are missing or exceed the limit")?;
    let state = input_state(at, pinned, feature, states)?;
    let members = state
        .get("faces")
        .and_then(Value::as_array)
        .filter(|rows| rows.len() <= 10_000)
        .ok_or("its input faces are missing")?;
    let members: std::collections::BTreeSet<_> = members.iter().filter_map(Value::as_str).collect();
    let mut ids = Vec::new();
    for pick in picks {
        if let Some(resolved) =
            super::native_picks::resolve_members(pick, state, Some("face"), true)
        {
            for identity in &resolved {
                let id = payload(identity)
                    .as_str()
                    .ok_or("its extent face identity is missing")?;
                if ids.iter().any(|held| held == id) {
                    return Err("its extent repeats a face identity".into());
                }
                ids.push(id.to_owned());
            }
            continue;
        }

        super::ops::refuse_stated(pick, &["target", "resolved", "witness", "native"], &[])?;
        let target = pick.get("target").ok_or("its extent pick has no target")?;
        if kind(target) != Some("native") && !super::body::topology_target(target, "face") {
            return Err("its extent pick is not a face".into());
        }
        let resolved = pick
            .get("resolved")
            .filter(|v| !v.is_null())
            .map(|v| {
                v.as_array()
                    .filter(|v| v.len() == 1)
                    .and_then(|v| v.first())
                    .filter(|v| kind(v) == Some("face"))
                    .and_then(|v| payload(v).as_str())
                    .ok_or("its extent pick must resolve to one face")
            })
            .transpose()?;
        // A face the input state names exactly as the pick does, where no surface witness is stated.
        let placed = pick.get("witness").filter(|v| !v.is_null());
        let named = pick
            .get("native")
            .filter(|_| {
                placed.is_none_or(|witness| witness.get("surface").is_none_or(Value::is_null))
            })
            .and_then(|native| {
                let mut matches = state
                    .get("entity_names")?
                    .as_array()?
                    .iter()
                    .filter(|row| {
                        row.pointer("/entity/kind").and_then(Value::as_str) == Some("face")
                            && row.get("native") == Some(native)
                    })
                    .filter_map(|row| row.pointer("/entity/value").and_then(Value::as_str))
                    .filter(|id| members.contains(id));
                let id = matches.next()?;
                matches.next().is_none().then_some(id)
            });
        if let (None, Some(id), Some(witness)) = (resolved, named, placed) {
            lies_on_named_face(state, id, witness)?;
        }
        let id = if let Some(id) = resolved.or(named).filter(|id| members.contains(id)) {
            id
        } else {
            let witness = pick
                .get("witness")
                .filter(|v| !v.is_null())
                .ok_or(if resolved.is_some() {
                    "its extent face is not a unique member of the input topology; this is not supported yet"
                } else {
                    "its extent face pick has no resolved input face or witness; this is not supported yet"
                })?;
            if witness.get("surface").is_none_or(Value::is_null) {
                return Err(
                    "its extent face is not named in the input topology and its pick records no surface; this is not supported yet"
                        .into(),
                );
            }
            super::ops::refuse_stated(witness, &["surface"], &[])?;
            let surface = witness
                .get("surface")
                .filter(|v| v.is_object())
                .ok_or("its extent face witness has no surface")?;
            let geometry = state
                .get("face_geometry")
                .and_then(Value::as_array)
                .filter(|rows| rows.len() <= 10_000)
                .ok_or("its input face geometry is missing")?;
            if super::native_picks::unsampled_face_on(state, surface) {
                return Err("its extent face witness may be a face of the input that could not be read; this is not supported yet".into());
            }
            let mut matches = geometry
                .iter()
                .filter(|row| row.get("surface") == Some(surface))
                .filter_map(|row| row.get("face").and_then(Value::as_str))
                .filter(|id| members.contains(id));
            let id = matches.next().ok_or("its extent face witness does not match the input geometry; this is not supported yet")?;
            if matches.next().is_some() {
                return Err("its extent face witness matches more than one input face".into());
            }
            id
        };
        // `members` is a set, so a face the state lists twice is counted in the state.
        let listed = state.get("faces").and_then(Value::as_array);
        if listed
            .into_iter()
            .flatten()
            .filter(|v| v.as_str() == Some(id))
            .count()
            != 1
        {
            return Err(
                "its extent face is not a unique member of the input topology; this is not supported yet"
                    .into(),
            );
        }
        if ids.iter().any(|held| held == id) {
            return Err("its extent repeats a face identity".into());
        }
        ids.push(id.to_owned());
    }
    Ok(
        json!({"kind":"historical","value":{"state":state.get("id").ok_or("its input topology has no id")?,"faces":ids,"native":"design input faces"}}),
    )
}

/// The one stored state that the faces picked `at` this position of `feature` are faces of.
fn input_state<'a>(
    at: &Value,
    pinned: bool,
    feature: &str,
    states: impl Iterator<Item = &'a Value> + Clone,
) -> Result<&'a Value, String> {
    // Prefer the explicitly stored pin. Use the ordinary input only when its
    // preceding feature proves the same anchor and no explicit pin is stored.
    let stored_pin = pinned
        && states.clone().any(|s| {
            s.get("input_of").and_then(Value::as_str) == Some(feature)
                && s.get("selection_at") == Some(at)
        });
    let mut inputs = states
        .filter(|s| s.get("input_of").and_then(Value::as_str) == Some(feature))
        .filter(|s| {
            if pinned {
                s.get("selection_at") == Some(at)
                    || (!stored_pin
                        && s.get("selection_at").is_none()
                        && at_input(at, state_input_after(s)))
            } else {
                s.get("selection_at").is_none()
            }
        });
    let state = inputs.next().ok_or("its input topology is missing")?;
    if inputs.next().is_some() {
        return Err("its input topology is ambiguous".into());
    }
    if state.get("selection_at") != Some(at) && !at_input(at, state_input_after(state)) {
        return Err("its extent faces are not named input picks".into());
    }
    Ok(state)
}

/// Checks the point and direction a pick caches against the face its name selects. They place
/// a flat face completely; of another face they say nothing the name does not.
fn lies_on_named_face(state: &Value, id: &str, witness: &Value) -> Result<(), String> {
    super::ops::refuse_stated(witness, &["point", "direction"], &[])?;
    let surface = state
        .get("face_geometry")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .find(|row| row.get("face").and_then(Value::as_str) == Some(id))
        .and_then(|row| row.get("surface"))
        .filter(|surface| kind(surface) == Some("plane"));
    let (Some(surface), Some(point), Some(direction)) =
        (surface, witness.get("point"), witness.get("direction"))
    else {
        return Ok(());
    };
    let cached = json!({"kind":"plane","origin":point,"normal":direction});
    if StatedPlane::read(surface)?.coincides(&StatedPlane::read(&cached)?) {
        Ok(())
    } else {
        Err("its extent face does not lie on the plane its pick records".into())
    }
}

/// Recognize only a plane coincident with one face at the feature's input state.
/// Extra constraints or post steps must never silently become a face-surface pick.
fn face_surface_input(
    construction: &Value,
    resolve: &impl Fn(&Value) -> Result<Value, String>,
) -> Result<bool, String> {
    let Some(inputs) = construction.get("inputs").and_then(Value::as_array) else {
        return Ok(false);
    };
    let [input] = inputs.as_slice() else {
        return Ok(false);
    };
    let Some(selection) = input.pointer("/reference/value") else {
        return Ok(false);
    };
    if input.get("role") != Some(&json!({"subject":"whole","relation":{"kind":"coincident"}}))
        || input.pointer("/reference/kind").and_then(Value::as_str) != Some("picks")
        || selection.get("at") != Some(&json!({"kind":"input"}))
    {
        return Ok(false);
    }
    super::ops::refuse_stated(input, &["role", "reference"], &[])?;
    let _: cadmpeg_ir::design::construction::Construction<
        cadmpeg_ir::design::construction::kinds::Plane,
    > = serde_json::from_value(construction.clone())
        .map_err(|e| format!("its limit construction is not completely readable: {e}"))?;
    let picks = selection.pointer("/picks/value").and_then(Value::as_array);
    let Some([pick]) = picks.map(Vec::as_slice) else {
        return Ok(false);
    };
    super::ops::refuse_stated(selection, &["at", "picks"], &[])?;
    super::ops::refuse_stated(pick, &["target", "resolved", "native"], &[])?;
    if !super::body::topology_target(pick.get("target").unwrap_or(&Value::Null), "face")
        || !matches!(pick.get("resolved").and_then(Value::as_array).map(Vec::as_slice),
            Some([face]) if kind(face) == Some("face"))
    {
        return Ok(false);
    }
    resolve(selection)?;
    Ok(true)
}

/// Whether a limit of `span` is a plane whose stored position replaces its inputs or steps.
/// A face pick is left out: the row keeps it as a face limit.
pub(super) fn fixes_a_constructed_plane(span: &Value) -> bool {
    ["start", "end"]
        .iter()
        .filter_map(|side| span.get(side))
        .any(|limit| {
            let construction = payload(limit);
            let stated = |field: &str| {
                construction
                    .get(field)
                    .and_then(Value::as_array)
                    .is_some_and(|v| !v.is_empty())
            };
            kind(limit) == Some("to_plane")
                && (stated("inputs") || stated("after"))
                && !matches!(
                    face_surface_input(construction, &|_: &Value| Ok(Value::Null)),
                    Ok(true)
                )
        })
}

/// Marks an end at an object whose offset the source states without the side it runs to. The
/// reader keeps such an offset as a source option; left out, the extrusion would end on the
/// object itself. The mark lets the writer settle the side by the stored result, or refuse.
pub(super) fn mark_unsettled_offsets(
    operation: &Value,
    extent: &mut Value,
    binder: &Binder<'_>,
) -> Result<(), String> {
    for (limit, option, two_sided) in [
        ("end", "f3d:Side1Offset", "first"),
        ("start", "f3d:Side2Offset", "second"),
    ] {
        let Some(limit) = operation.get("span").and_then(|span| span.get(limit)) else {
            continue;
        };
        if kind(limit) != Some("to_geometry") || payload(limit).get("offset").is_some() {
            continue;
        }
        let Some(stated) = operation
            .get("native_options")
            .and_then(|options| options.get(option))
        else {
            continue;
        };
        let offset = if kind(stated) == Some("length") {
            binder.number(payload(stated)).ok()
        } else {
            None
        }
        .ok_or_else(|| {
            super::json::kind_reason(
                "the offset of its end object is not readable, so it is not supported yet",
                Some(option),
            )
        })?;
        if offset == 0.0 {
            continue;
        }
        let side = if kind(extent) == Some("two_sided") {
            two_sided
        } else {
            "side"
        };
        let fields = extent
            .get_mut(side)
            .and_then(|side| side.get_mut("termination"))
            .and_then(Value::as_object_mut)
            .ok_or("the end that its object offset belongs to is not resolved")?;
        if fields.get("kind").and_then(Value::as_str) == Some("to_shape") {
            let target = fields.remove("target").unwrap_or(Value::Null);
            fields.insert("kind".into(), json!("to_face"));
            fields.insert("face".into(), target);
        }
        fields.insert("offset".into(), json!(offset));
        fields.insert("offset_side".into(), json!("unsettled"));
    }
    Ok(())
}

/// [`extrude_between`] where every face has to be read with its bounds.
#[cfg(test)]
pub(super) fn extrude_selected(
    span: &Value,
    binder: &Binder<'_>,
    resolve: impl Fn(&Value) -> Result<Value, String>,
) -> Result<(Value, bool), String> {
    extrude_between(span, binder, resolve, |_| None)
}

/// Object limits retain historical face identities for the existing mapper's geometry proof, as
/// `resolve` reads them. An end that runs on past the bounds of its face
/// needs only the face's surface, so `extended` may answer for a face `resolve` refuses.
pub(super) fn extrude_between(
    span: &Value,
    binder: &Binder<'_>,
    resolve: impl Fn(&Value) -> Result<Value, String>,
    extended: impl Fn(&Value) -> Option<Result<Value, String>>,
) -> Result<(Value, bool), String> {
    let span = &*settle_zero_side(span, binder);
    let start = span.get("start").unwrap_or(&Value::Null);
    let stop = span.get("end").unwrap_or(&Value::Null);
    let object = |v: &Value| {
        matches!(
            kind(v),
            Some("to_geometry" | "to_plane" | "to_point" | "to_offset_surface")
        )
    };
    if !object(start) && !object(stop) {
        return extrude(span, binder);
    }
    if kind(span) != Some("between") {
        return Err("its object span is malformed".into());
    }
    let side = |limit: &Value| -> Result<Value, String> {
        if kind(limit) == Some("to_offset_surface") {
            let value = payload(limit);
            return Ok(json!({"termination": {"kind": "to_offset_surface",
                "faces": value.get("faces"), "distance": value.get("distance")}}));
        }
        if matches!(kind(limit), Some("to_plane" | "to_point")) {
            let construction = payload(limit);
            super::ops::refuse_stated(
                construction,
                &[
                    "inputs",
                    "after",
                    "resolved",
                    "resolved_in",
                    "mode",
                    "native",
                ],
                &[],
            )?;
            // Only a single resolved construction is proven here. Never discard steps or
            // configuration-specific results when converting to a model-view endpoint.
            let stored = kind(limit) == Some("to_plane") && stored_plane(construction)?;
            let face_surface = kind(limit) == Some("to_plane")
                && if stored {
                    inventor_mode(construction, "face_surface")
                } else {
                    face_surface_input(construction, &resolve)?
                };
            if construction.get("mode").is_some_and(|mode| !mode.is_null())
                && !stored
                && !(face_surface && inventor_mode(construction, "face_surface"))
            {
                return Err(mode_refusal(construction));
            }
            // A plane's `resolved` is its position after every step of `after`, for the active
            // configuration only. A point has no such rule here, so its steps still refuse.
            let resolved_plane = kind(limit) == Some("to_plane")
                && !stored
                && !face_surface
                && construction.get("resolved").is_some_and(|v| !v.is_null());
            if resolved_plane {
                let _: cadmpeg_ir::design::construction::Construction<
                    cadmpeg_ir::design::construction::kinds::Plane,
                > = serde_json::from_value(construction.clone()).map_err(|e| {
                    format!("its limit construction is not completely readable: {e}")
                })?;
            }
            for field in ["inputs", "after"] {
                if resolved_plane {
                    continue;
                }
                if field == "inputs" && (face_surface || stored) {
                    continue;
                }
                if construction
                    .get(field)
                    .and_then(Value::as_array)
                    .is_none_or(|v| !v.is_empty())
                {
                    return Err(format!(
                        "its limit construction states {field}, which are not projected yet"
                    ));
                }
            }
            if construction
                .get("resolved_in")
                .and_then(Value::as_object)
                .is_none_or(|v| !v.is_empty())
            {
                return Err("its configured limit is not supported yet".into());
            }
            if stored {
                plane(construction)?;
            }
            let resolved = construction.get("resolved").unwrap_or(&Value::Null);
            let mut termination = if kind(limit) == Some("to_plane") {
                json!({"kind":"to_plane", "plane": {
                    "origin":resolved.get("origin"), "normal":resolved.get("normal"),
                    "u_axis":resolved.get("x_axis")}, "native":"design plane limit"})
            } else {
                let vertex = if super::json::vector(resolved).is_some() {
                    json!({"kind":"point","value":resolved})
                } else {
                    json!({"kind":"native","value":"unresolved design point"})
                };
                json!({"kind":"to_vertex", "vertex":vertex})
            };
            if face_surface {
                if let Some(object) = termination.as_object_mut() {
                    object.insert("source".into(), json!("face_surface"));
                }
            }
            return Ok(json!({"termination":termination}));
        }
        if kind(limit) != Some("to_geometry") {
            return match end(limit, binder)? {
                End::Amount(n) if n > 0.0 => Ok(blind(n)),
                End::ThroughAll => Ok(through_all()),
                End::Next => Ok(json!({"termination":{"kind":"through_next"}})),
                _ => Err(OFFSET_BESIDE_OBJECT.into()),
            };
        }
        let body = payload(limit);
        super::ops::refuse_stated(body, &["target", "offset", "extend"], &[])?;
        let extend = match body.get("extend") {
            None => false,
            Some(value) => super::json::literal(value)
                .and_then(Value::as_bool)
                .ok_or("its limit extension is not resolved")?,
        };
        let target = body.get("target").ok_or("its limit target is missing")?;
        let face = match resolve(target) {
            Err(why) if extend => extended(target).unwrap_or(Err(why))?,
            other => other?,
        };
        let offset = match body.get("offset") {
            None => 0.0,
            Some(offset) if matches!(kind(offset), Some("translated" | "distance")) => {
                binder.number(payload(offset))?
            }
            Some(other) => {
                return Err(super::json::kind_reason(
                    "its object offset is not supported yet",
                    kind(other),
                ))
            }
        };
        if kind(&face) == Some("datum_plane") {
            if offset != 0.0 {
                return Err("an offset from a datum plane limit is not supported yet".into());
            }
            return Ok(
                json!({"termination":{"kind":"to_plane","plane":payload(&face),
                "native":"design datum plane limit"}}),
            );
        }
        if kind(&face) == Some(PINNED_PLANE) {
            let mut termination = json!({"kind":"to_plane", "plane":face.get("plane"),
                "native":"design pinned face plane"});
            // Both kinds are positive farther along this side's travel, and both move a plane
            // parallel to the sketch alike. The writer refuses every other plane.
            if offset != 0.0 {
                if let Some(fields) = termination.as_object_mut() {
                    fields.insert("offset".into(), json!(offset));
                }
            }
            return Ok(json!({"termination":termination}));
        }
        if body.get("offset").is_none() && !extend {
            Ok(json!({"termination":{"kind":"to_shape","target":face}}))
        } else {
            // The writer needs to know what the length is measured along.
            let mut termination = json!({"kind":"to_face","face":face,"offset":offset});
            if let Some(offset_kind) = body.get("offset").and_then(kind) {
                if let Some(fields) = termination.as_object_mut() {
                    fields.insert("offset_kind".into(), json!(offset_kind));
                }
            }
            if extend {
                if let Some(fields) = termination.as_object_mut() {
                    fields.insert("extend".into(), json!(true));
                }
            }
            Ok(json!({"termination":termination}))
        }
    };
    if kind(start) == Some("at_origin") {
        Ok((json!({"kind":"one_sided","side":side(stop)?}), false))
    } else if kind(stop) == Some("at_origin") {
        Ok((json!({"kind":"one_sided","side":side(start)?}), true))
    } else {
        Ok((
            json!({"kind":"two_sided","first":side(stop)?,"second":side(start)?}),
            false,
        ))
    }
}

/// The extent of a revolution. A positive angle turns right-handed about the axis; the mapper
/// proves which side that is, so a negative angle is not projected.
pub(super) fn revolve(span: &Value, binder: &Binder<'_>) -> Result<Value, String> {
    let angle = |amount: f64| -> Result<Value, String> {
        if amount.is_finite() && amount != 0.0 {
            Ok(json!({"kind": "angle", "angle": amount}))
        } else {
            Err("a zero or non-finite angle is not projected".to_owned())
        }
    };
    if kind(span) == Some("symmetric") {
        return Ok(
            json!({"kind": "symmetric", "termination": angle(total_of(span, |amount| binder.angle(amount))?)?}),
        );
    }
    if kind(span) != Some("between") {
        return Err("its span is malformed".to_owned());
    }
    let termination = |limit: &Value| -> Result<Value, String> {
        match kind(limit) {
            Some("amount") => {
                let value = payload(limit);
                let amount = binder.angle(value)?;
                if amount < 0.0 && kind(value) != Some("literal") {
                    return Err("a parameter-bound negative revolve angle is not supported yet; kept the final geometry".to_owned());
                }
                angle(amount)
            }
            Some("through_all") => Ok(json!({"kind":"through_all"})),
            Some("unread") => Ok(json!({"kind":"unresolved"})),
            Some("next") => Ok(json!({"kind":"to_first"})),
            Some("last") => Ok(json!({"kind":"to_last"})),
            Some("native") => match payload(limit).as_str() {
                Some(
                    name @ ("through_next" | "to_first" | "to_last" | "to_vertex"
                    | "offset_from_face" | "to_shape"),
                ) => Ok(json!({"kind":name})),
                _ => Err(super::json::kind_reason(
                    "this native revolve limit is not supported yet",
                    payload(limit).as_str(),
                )),
            },
            Some("to_geometry") => {
                super::ops::refuse_stated(payload(limit), &["target", "offset"], &[])?;
                let offset = match payload(limit).get("offset") {
                    None => 0.0,
                    Some(offset) if kind(offset) == Some("translated") => {
                        binder.number(payload(offset))?
                    }
                    Some(_) => return Err("this revolve offset is not supported yet".into()),
                };
                Ok(json!({"kind":"to_face","offset":offset}))
            }
            _ => Err(unsupported_end("a revolve", limit)),
        }
    };
    let start = span.get("start").ok_or("the span has no start")?;
    let stop = span.get("end").ok_or("the span has no end")?;
    if kind(start) == Some("at_origin") {
        Ok(json!({"kind":"one_sided","termination":termination(stop)?}))
    } else {
        Ok(json!({"kind":"two_sided","first":termination(stop)?,"second":termination(start)?}))
    }
}

#[cfg(test)]
mod extended_limit_tests {
    use super::*;

    fn row(extra: &[(&str, Value)]) -> Result<Value, String> {
        let design = json!({});
        let binder = Binder::new(&design);
        let mut body = json!({"target":{"face":"synthetic"}});
        for (key, value) in extra {
            body[*key] = value.clone();
        }
        let span = json!({"kind":"between","start":{"kind":"at_origin"},
            "end":{"kind":"to_geometry","value":body}});
        extrude_selected(&span, &binder, |v| Ok(v.clone()))
            .map(|(row, _)| row["side"]["termination"].clone())
    }

    #[test]
    fn only_a_literal_extend_reaches_the_mapper() {
        let extend = |value: bool| json!({"kind":"literal","value":value});
        assert_eq!(
            row(&[("extend", extend(true))]).unwrap(),
            json!({"kind":"to_face","face":{"face":"synthetic"},"offset":0.0,"extend":true})
        );
        let offset = json!({"kind":"translated","value":{"kind":"literal","value":2.0}});
        let with_offset = row(&[("extend", extend(true)), ("offset", offset)]).unwrap();
        assert_eq!(with_offset["offset"], 2.0);
        assert_eq!(with_offset["extend"], true);
        assert_eq!(row(&[]).unwrap()["kind"], "to_shape");
        assert_eq!(
            row(&[("extend", extend(false))]).unwrap()["kind"],
            "to_shape"
        );
        let unresolved = json!({"kind":"parameter","value":"test:design:parameter#1"});
        assert!(row(&[("extend", unresolved)])
            .unwrap_err()
            .contains("extension"));
    }
}

#[cfg(test)]
mod stored_face_surface_tests {
    use super::*;

    /// The wire form of the Inventor codec: a native pick naming the surface.
    fn construction() -> Value {
        json!({"mode":{"codec":"inventor","method":{"kind":"text","value":"face_surface"},
                "native_options":{},"source_settings":{}},
            "inputs":[{"role":{"subject":"whole","relation":{"kind":"coincident"}},
                "reference":{"kind":"picks","value":{"at":{"kind":"input"},
                    "picks":{"kind":"named","value":[{"target":{"kind":"native","value":{}},
                        "native":{"codec":"inventor",
                            "value":{"kind":"text","value":"synthetic surface"}}}]}}}}],
            "after":[],"resolved_in":{},
            "resolved":{"origin":{"x":0.0,"y":0.0,"z":7.0},"normal":{"x":0.0,"y":0.0,"z":1.0},
                "x_axis":{"x":1.0,"y":0.0,"z":0.0}}})
    }

    fn span(construction: &Value) -> Value {
        json!({"kind":"between","start":{"kind":"at_origin"},
            "end":{"kind":"to_plane","value":construction}})
    }

    #[test]
    fn a_stored_surface_frame_places_both_the_start_and_the_end() {
        let design = json!({});
        let binder = Binder::new(&design);
        let value = construction();
        assert_eq!(plane(&value).unwrap()["origin"]["z"], 7.0);
        let (mapped, against) = extrude_selected(&span(&value), &binder, |_| {
            Err("a surface record names no face".into())
        })
        .unwrap();
        assert!(!against);
        assert_eq!(mapped["side"]["termination"]["source"], "face_surface");
        assert_eq!(mapped["side"]["termination"]["plane"]["origin"]["z"], 7.0);
    }

    #[test]
    fn anything_beside_the_stored_surface_frame_stops() {
        let design = json!({});
        let binder = Binder::new(&design);
        let pick = "/inputs/0/reference/value/picks/value/0";
        for (path, field, extra) in [
            ("/mode/method", "value", json!("work_point")),
            ("/mode/native_options", "option", json!(true)),
            (pick, "resolved", json!([{"kind":"face","value":"f"}])),
            (pick, "witness", json!({"surface":{"kind":"plane"}})),
            ("", "after", json!([{"kind":"flip"}])),
            ("", "resolved_in", json!({"c":{}})),
            ("", "solution", json!(1)),
            ("", "resolved", Value::Null),
            ("", "inputs", json!([])),
        ] {
            let mut value = construction();
            value.pointer_mut(path).unwrap()[field] = extra;
            assert!(plane(&value).is_err(), "{path}/{field}");
            assert!(
                extrude_selected(&span(&value), &binder, |_| Ok(Value::Null)).is_err(),
                "{path}/{field}"
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oversized_input_inventory_is_refused_before_selection_or_state_work() {
        // Malformed entries and selection would give different errors if visited.
        let states = vec![Value::Null; 10_001];
        assert_eq!(
            input_faces(&Value::Null, "f", &states).unwrap_err(),
            "its input topology exceeds the face resolution limit"
        );
    }

    #[test]
    fn a_side_of_zero_length_leaves_only_the_other_side() {
        let design = json!({});
        let binder = Binder::new(&design);
        let amount = |value: f64| json!({"kind":"amount","value":{"kind":"literal","value":value}});
        let span = |start: &Value, end: &Value| json!({"kind":"between","start":start,"end":end});
        for (start, end, length, against) in [
            (amount(0.0), amount(37.0), 37.0, false),
            (amount(0.0), amount(-37.0), 37.0, true),
            (amount(37.0), amount(0.0), 37.0, true),
            (amount(-37.0), amount(-0.0), 37.0, false),
        ] {
            assert_eq!(
                extrude(&span(&start, &end), &binder).unwrap(),
                (json!({"kind":"one_sided","side":blind(length)}), against)
            );
        }
        assert_eq!(
            extrude(&span(&amount(0.0), &json!({"kind":"through_all"})), &binder).unwrap(),
            (json!({"kind":"one_sided","side":through_all()}), false)
        );
        // Nothing to sweep on either side stays a refusal.
        let origin = json!({"kind":"at_origin"});
        for (start, end) in [
            (amount(0.0), amount(0.0)),
            (origin.clone(), amount(0.0)),
            (amount(0.0), origin),
        ] {
            assert_eq!(
                extrude(&span(&start, &end), &binder).unwrap_err(),
                "an extent of zero length is not projected"
            );
        }
    }

    #[test]
    fn two_unbounded_ends_keep_a_symmetric_extrude() {
        let design = json!({});
        let binder = Binder::new(&design);
        let all = json!({"kind": "through_all"});
        let span = json!({"kind": "between", "start": all, "end": all});
        assert_eq!(
            extrude(&span, &binder).unwrap(),
            (json!({"kind": "symmetric", "side": through_all()}), false)
        );
        for (start, end, against) in [
            (json!({"kind": "at_origin"}), all.clone(), false),
            (all, json!({"kind": "at_origin"}), true),
        ] {
            let span = json!({"kind": "between", "start": start, "end": end});
            assert_eq!(
                extrude(&span, &binder).unwrap(),
                (json!({"kind": "one_sided", "side": through_all()}), against)
            );
        }
    }

    #[test]
    fn first_face_limits_keep_the_sweep_direction() {
        let design = json!({});
        let binder = Binder::new(&design);
        for (start, end, reversed) in [
            (json!({"kind":"at_origin"}), json!({"kind":"next"}), false),
            (json!({"kind":"next"}), json!({"kind":"at_origin"}), true),
        ] {
            assert_eq!(
                extrude(&json!({"kind":"between","start":start,"end":end}), &binder).unwrap(),
                (
                    json!({"kind":"one_sided","side":{"termination":{"kind":"through_next"}}}),
                    reversed
                )
            );
        }
    }

    #[test]
    fn symmetric_measures_require_explicit_finite_positive_amounts() {
        let design = json!({});
        let binder = Binder::new(&design);
        for (measure, amount) in [
            ("whole", 8.0),
            ("half", 4.0),
            ("total", 8.0),
            ("per_side", 4.0),
        ] {
            let span = json!({"kind":"symmetric","measure":measure,
                              "amount":{"kind":"literal","value":amount}});
            assert_eq!(total(&span, &binder).unwrap(), 8.0);
            for value in [0.0, -1.0] {
                let mut bad = span.clone();
                bad["amount"]["value"] = json!(value);
                assert!(total(&bad, &binder).is_err());
            }
        }
        for measure in [Value::Null, json!("unknown")] {
            let span = json!({"kind":"symmetric","measure":measure,
                              "amount":{"kind":"literal","value":8.0}});
            assert!(total(&span, &binder).is_err());
        }
        let span = json!({"kind":"symmetric","measure":"half",
                          "amount":{"kind":"literal","value":f64::MAX}});
        assert!(total(&span, &binder).unwrap_err().contains("too large"));
    }

    #[test]
    fn refused_ends_are_named_in_plain_words() {
        let design = json!({});
        let binder = Binder::new(&design);
        let amount = |v: f64| json!({"kind":"amount","value":{"kind":"literal","value":v}});
        let origin = json!({"kind":"at_origin"});
        let all = json!({"kind":"through_all"});
        for (start, end, words) in [
            (origin.clone(), json!({"kind":"last"}), "at the last face"),
            (
                origin.clone(),
                json!({"kind":"unread"}),
                "could not be read",
            ),
            (origin.clone(), origin.clone(), "has no length"),
            (amount(-5.0), amount(-2.0), "its end is behind it"),
            (amount(-5.0), all.clone(), "the whole part on the same side"),
            (all, amount(-5.0), "the whole part on the same side"),
        ] {
            let span = json!({"kind":"between","start":start,"end":end});
            let why = extrude(&span, &binder).unwrap_err();
            assert!(why.contains(words) && !why.contains('_'), "{why}");
        }
        for (limit, words) in [("to_plane", "at a plane"), ("to_point", "at a vertex")] {
            let span = json!({"kind":"between","start":origin,"end":{"kind":limit}});
            let why = revolve(&span, &binder).unwrap_err();
            assert!(why.contains(words) && !why.contains('_'), "{why}");
        }
    }

    #[test]
    fn two_amounts_against_the_direction_turn_the_sweep_around() {
        // From 5 to 2 mm behind the sketch: a slab of 3 mm.
        let design = json!({});
        let binder = Binder::new(&design);
        let amount = |v: f64| json!({"kind":"amount","value":{"kind":"literal","value":v}});
        let span = json!({"kind":"between","start":amount(5.0),"end":amount(-2.0)});
        assert_eq!(
            extrude(&span, &binder).unwrap(),
            (
                json!({"kind":"two_sided","first":blind(5.0),"second":blind(-2.0)}),
                true
            )
        );
    }

    #[test]
    fn symmetric_amount_keeps_its_parameter_binding() {
        let design = json!({"parameters":[{"id":"width-id","name":"width",
            "kind":{"kind":"quantity","value":{"length":1,"mass":0,"angle":0,"time":0}},
            "value":{"kind":"number","value":6.0}}]});
        let binder = Binder::new(&design);
        let span = json!({"kind":"symmetric","measure":"total",
            "amount":{"kind":"parameter","value":"width-id"}});
        assert_eq!(total(&span, &binder).unwrap(), 6.0);
        assert_eq!(binder.take(), vec!["width"]);
    }

    #[test]
    fn symmetric_limits_never_invent_an_amount() {
        let design = json!({});
        let binder = Binder::new(&design);
        for (limit, words) in [
            ("to_point", "ends at a point"),
            ("to_plane", "ends at a plane"),
            ("to_geometry", "ends at a face"),
            ("next", "ends at the next face"),
            ("last", "ends at the last face"),
            ("through_all", "through the whole part"),
            ("unread", "does not state how far"),
        ] {
            let span = json!({"kind":"symmetric","limit":{"kind":limit,"value":{}}});
            for reason in [
                extrude(&span, &binder).unwrap_err(),
                revolve(&span, &binder).unwrap_err(),
            ] {
                assert!(reason.contains(words), "{reason}");
                assert!(!reason.contains('_'), "{reason}");
            }
        }
        assert!(extrude(&json!({"kind":"symmetric"}), &binder)
            .unwrap_err()
            .contains("does not state how far"));
    }

    #[test]
    fn symmetric_totals_must_remain_finite() {
        let span = json!({"kind": "symmetric", "measure": "per_side",
            "amount": {"kind": "literal", "value": f64::MAX}});
        let design = json!({});
        let binder = Binder::new(&design);
        assert!(extrude(&span, &binder).unwrap_err().contains("too large"));
        assert!(revolve(&span, &binder).unwrap_err().contains("too large"));
    }
}

#[cfg(test)]
mod object_tests {
    use super::*;
    #[test]
    fn object_limits_keep_side_direction_and_refuse_unhandled_options() {
        let d = json!({});
        let binder = Binder::new(&d);
        let object = json!({"kind":"to_geometry","value":{"target":{"face":"synthetic"}}});
        for reversed in [false, true] {
            let origin = json!({"kind":"at_origin"});
            let span = if reversed {
                json!({"kind":"between","start":object,"end":origin})
            } else {
                json!({"kind":"between","start":origin,"end":object})
            };
            let (row, against) = extrude_selected(&span, &binder, |v| Ok(v.clone())).unwrap();
            assert_eq!(against, reversed);
            assert_eq!(
                row["side"]["termination"]["target"],
                json!({"face":"synthetic"})
            );
        }
        let mut moved = object.clone();
        moved["value"]["offset"] =
            json!({"kind":"translated","value":{"kind":"literal","value":-2.5}});
        for (start, end, side) in [
            (json!({"kind":"at_origin"}), moved.clone(), "side"),
            (moved.clone(), json!({"kind":"at_origin"}), "side"),
            (moved.clone(), object.clone(), "second"),
            (object.clone(), moved, "first"),
        ] {
            let span = json!({"kind":"between","start":start,"end":end});
            let (row, _) = extrude_selected(&span, &binder, |v| Ok(v.clone())).unwrap();
            let termination = &row[side]["termination"];
            assert_eq!(termination["offset"], -2.5);
            assert_eq!(termination["offset_kind"], "translated");
        }
        let span = json!({"kind":"between","start":{"kind":"at_origin"},"end":{
            "kind":"to_geometry","value":{"target":{},"far":true}}});
        assert!(extrude_selected(&span, &binder, |v| Ok(v.clone()))
            .unwrap_err()
            .contains("far"));
    }
}

#[cfg(test)]
mod constructed_limit_tests {
    use super::*;

    #[test]
    fn an_offset_surface_limit_keeps_its_faces_and_distance() {
        let design = json!({});
        let binder = Binder::new(&design);
        let faces = json!([{"face": "f", "source": {"kind": "cylinder"}}]);
        let span = json!({"kind": "between", "start": {"kind": "at_origin"},
            "end": {"kind": "to_offset_surface", "value": {"faces": faces, "distance": 3.0}}});
        let (row, against) =
            extrude_selected(&span, &binder, |_| Err("not a face".into())).unwrap();
        assert!(!against);
        assert_eq!(
            row["side"]["termination"],
            json!({"kind": "to_offset_surface", "faces": faces, "distance": 3.0})
        );
    }

    #[test]
    fn constructed_planes_keep_both_sides_and_the_full_frame() {
        let design = json!({});
        let binder = Binder::new(&design);
        let plane = json!({"kind":"to_plane","value":{"inputs":[],"after":[],"resolved_in":{},
            "resolved":{"origin":{"x":37,"y":-23,"z":10},
            "normal":{"x":0,"y":0,"z":-1},"x_axis":{"x":1,"y":0,"z":0}}}});
        for reversed in [false, true] {
            let origin = json!({"kind":"at_origin"});
            let span = if reversed {
                json!({"kind":"between","start":plane,"end":origin})
            } else {
                json!({"kind":"between","start":origin,"end":plane})
            };
            let (row, against) =
                extrude_selected(&span, &binder, |_| Err("not a face".into())).unwrap();
            assert_eq!(against, reversed);
            assert_eq!(
                row["side"]["termination"]["plane"]["origin"],
                plane["value"]["resolved"]["origin"]
            );
            assert_eq!(
                row["side"]["termination"]["plane"]["normal"],
                plane["value"]["resolved"]["normal"]
            );
        }
        let span = json!({"kind":"between","start":plane,"end":plane});
        let (row, _) = extrude_selected(&span, &binder, |_| Err("not a face".into())).unwrap();
        assert_eq!(row["kind"], "two_sided");
        assert_eq!(row["first"], row["second"]);
        let mut stepped = span.clone();
        stepped["end"]["value"]["after"] = json!([{"kind":"unknown"}]);
        assert!(extrude_selected(&stepped, &binder, |_| Ok(Value::Null)).is_err());
    }

    #[test]
    fn a_constructed_plane_limit_uses_its_stored_position() {
        let design = json!({});
        let binder = Binder::new(&design);
        let span = json!({"kind":"between","start":{"kind":"at_origin"},
            "end":{"kind":"to_plane","value":{"inputs":[],
                "after":[{"kind":"translate","value":{"axis":"z",
                    "distance":{"kind":"literal","value":2.0}}}],
                "resolved_in":{},"resolved":{"origin":{"x":0,"y":0,"z":8},
                    "normal":{"x":0,"y":0,"z":1},"x_axis":{"x":1,"y":0,"z":0}}}}});
        let (row, _) = extrude_selected(&span, &binder, |_| Err("no face".into())).unwrap();
        assert_eq!(row["side"]["termination"]["plane"]["origin"]["z"], 8);
        assert!(fixes_a_constructed_plane(&span));
        let mut bare = span.clone();
        bare["end"]["value"]["after"] = json!([]);
        assert!(!fixes_a_constructed_plane(&bare));
        let mut configured = span.clone();
        configured["end"]["value"]["resolved_in"] =
            json!({"test:design:configuration#1":span["end"]["value"]["resolved"]});
        assert!(extrude_selected(&configured, &binder, |_| Ok(Value::Null)).is_err());
        let mut unresolved = span;
        unresolved["end"]["value"]["resolved"] = Value::Null;
        assert!(extrude_selected(&unresolved, &binder, |_| Ok(Value::Null)).is_err());
    }

    #[test]
    fn face_surface_limits_keep_provenance_and_extra_constraints_keep_the_stored_position() {
        let selection = json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[{
            "target":{"kind":"feature_result","value":"test:design:feature#1"},
            "resolved":[{"kind":"face","value":"test:shape:face#1"}]}]}});
        let construction = json!({"inputs":[{"role":{"subject":"whole","relation":{"kind":"coincident"}},
            "reference":{"kind":"picks","value":selection}}], "after":[],"resolved_in":{},
            "resolved":{"origin":{"x":0,"y":5,"z":10},
                "normal":{"x":0,"y":0,"z":1},"x_axis":{"x":1,"y":0,"z":0}}});
        let design = json!({});
        let binder = Binder::new(&design);
        let span = json!({"kind":"between","start":{"kind":"at_origin"},
            "end":{"kind":"to_plane","value":construction}});
        let (row, _) = extrude_selected(&span, &binder, |v| {
            assert_eq!(v, &selection);
            Ok(json!({"kind":"historical"}))
        })
        .unwrap();
        assert_eq!(row["side"]["termination"]["source"], "face_surface");
        assert_eq!(
            row["side"]["termination"]["plane"]["origin"],
            construction["resolved"]["origin"]
        );
        assert!(extrude_selected(&span, &binder, |_| Err("missing input face".into())).is_err());
        let mut named = span.clone();
        named["end"]["value"]["mode"] = json!({"codec":"inventor",
            "method":{"kind":"text","value":"face_surface"},
            "native_options":{},"source_settings":{}});
        assert!(extrude_selected(&named, &binder, |_| Ok(Value::Null)).is_ok());
        assert!(extrude_selected(&named, &binder, |_| Err("missing input face".into())).is_err());
        for field in ["native_options", "source_settings"] {
            let mut unsupported = named.clone();
            unsupported["end"]["value"]["mode"][field] = json!({"inventor:unknown":true});
            assert!(extrude_selected(&unsupported, &binder, |_| Ok(Value::Null)).is_err());
        }
        for method in ["work_plane", "work_point", "unknown"] {
            let mut unsupported = named.clone();
            unsupported["end"]["value"]["mode"]["method"]["value"] = json!(method);
            assert!(extrude_selected(&unsupported, &binder, |_| Ok(Value::Null)).is_err());
        }
        let mut unreadable = span.clone();
        unreadable["end"]["value"]["after"] = json!([{}]);
        assert!(extrude_selected(&unreadable, &binder, |_| Ok(Value::Null)).is_err());
        // With a second constraint the plane is not the face's own. Its stored position counts.
        let mut constrained = span.clone();
        constrained["end"]["value"]["inputs"]
            .as_array_mut()
            .unwrap()
            .push(json!({}));
        let (row, _) = extrude_selected(&constrained, &binder, |_| Ok(Value::Null)).unwrap();
        assert!(row["side"]["termination"].get("source").is_none());
        assert_eq!(
            row["side"]["termination"]["plane"]["origin"],
            construction["resolved"]["origin"]
        );
        let mut configured = span.clone();
        configured["end"]["value"]["resolved_in"] =
            json!({"test:design:configuration#1":construction["resolved"]});
        assert!(extrude_selected(&configured, &binder, |_| Ok(Value::Null)).is_err());
    }

    #[test]
    fn unresolved_point_limits_reach_the_vertex_refusal() {
        let design = json!({});
        let binder = Binder::new(&design);
        let span = json!({"kind":"between","start":{"kind":"at_origin"},"end":{
            "kind":"to_point","value":{"inputs":[],"after":[],"resolved_in":{}}}});
        let (row, _) = extrude_selected(&span, &binder, |_| Err("not a face".into())).unwrap();
        assert_eq!(row["side"]["termination"]["kind"], "to_vertex");
        assert_eq!(row["side"]["termination"]["vertex"]["kind"], "native");
    }
}

#[cfg(test)]
mod revolve_limit_tests {
    use super::*;
    #[test]
    fn refusal_limits_keep_their_kind_on_either_end() {
        let design = json!({});
        let binder = Binder::new(&design);
        for (limit, expected) in [
            (json!({"kind":"unread"}), "unresolved"),
            (json!({"kind":"native","value":"to_vertex"}), "to_vertex"),
            (json!({"kind":"through_all"}), "through_all"),
            (
                json!({"kind":"to_geometry","value":{"target":{},"offset":{"kind":"translated","value":{"kind":"literal","value":2.0}}}}),
                "to_face",
            ),
        ] {
            let one = json!({"kind":"between","start":{"kind":"at_origin"},"end":limit});
            assert_eq!(
                revolve(&one, &binder).unwrap()["termination"]["kind"],
                expected
            );
            let two = json!({"kind":"between","start":limit,"end":{"kind":"amount","value":{"kind":"literal","value":1.0}}});
            assert_eq!(revolve(&two, &binder).unwrap()["second"]["kind"], expected);
        }
        assert!(revolve(&json!({"kind":"between","start":{"kind":"at_origin"},"end":{"kind":"native","value":"unknown"}}), &binder).is_err());
    }
}

#[cfg(test)]
mod face_operand_tests {
    use super::*;

    #[test]
    fn current_faces_do_not_require_or_replace_input_topology() {
        let design = json!({"scopes":[{"definition":"part","roots":["root"]}],"containers":[{"kind":"ordered","value":{"id":"root","kind":"timeline","members":[]}}]});
        let plan = super::super::Plan::new(&design).unwrap();
        let mut selection = json!({"at":{"kind":"current"},"picks":{"kind":"named","value":[{
            "target":{"kind":"feature_result","value":"test:design:feature#1"},
            "resolved":[{"kind":"face","value":"test:brep:face#1"}]}]}});
        assert_eq!(
            faces(Some(&selection), "consumer", &plan).unwrap(),
            json!({"kind":"faces","value":["test:brep:face#1"]})
        );
        selection["picks"]["value"][0]["resolved"]
            .as_array_mut()
            .unwrap()
            .push(json!({"kind":"face","value":"test:brep:face#2"}));
        assert_eq!(
            faces(Some(&selection), "consumer", &plan).unwrap(),
            json!({"kind":"faces","value":["test:brep:face#1","test:brep:face#2"]})
        );
        selection["picks"]["value"][0]["resolved"]
            .as_array_mut()
            .unwrap()
            .push(json!({"kind":"face","value":"test:brep:face#2"}));
        assert!(faces(Some(&selection), "consumer", &plan)
            .unwrap_err()
            .contains("repeats"));
        selection["picks"]["value"][0]["resolved"]
            .as_array_mut()
            .unwrap()
            .pop();
        // Historical selections state one resolved identity per pick.
        let second = selection["picks"]["value"][0]["resolved"]
            .as_array_mut()
            .unwrap()
            .pop()
            .unwrap();
        let mut pick = selection["picks"]["value"][0].clone();
        pick["resolved"] = json!([second]);
        selection["picks"]["value"]
            .as_array_mut()
            .unwrap()
            .push(pick);
        selection["at"] = json!({"kind":"input"});
        let unresolved = faces(Some(&selection), "consumer", &plan).unwrap();
        assert_eq!(unresolved["kind"], "unresolved");
        assert_eq!(unresolved["value"]["source"], selection);
        selection["at"] = json!({"kind":"current"});
        selection["picks"]["value"][0]["context"] = json!({"unsupported":true});
        assert!(faces(Some(&selection), "consumer", &plan).is_err());
    }

    #[test]
    fn constructed_planes_keep_the_frame_and_refuse_dependencies() {
        let mut construction = json!({"inputs":[],"after":[],"resolved_in":{},"resolved":{
            "origin":{"x":0.0,"y":0.0,"z":12.0},"normal":{"x":0.0,"y":0.0,"z":1.0},"x_axis":{"x":1.0,"y":0.0,"z":0.0}}});
        assert_eq!(plane(&construction).unwrap()["origin"]["z"], 12.0);
        construction["after"] = json!(["test:design:feature#1"]);
        assert!(plane(&construction).is_err());
    }

    #[test]
    fn a_constructed_plane_may_carry_the_sources_own_name() {
        let construction = json!({"inputs":[],"after":[],"resolved_in":{},
            "native":{"codec":"test","value":{"kind":"integers","value":[7]}},
            "resolved":{"origin":{"x":0.0,"y":0.0,"z":12.0},
                "normal":{"x":0.0,"y":0.0,"z":1.0},"x_axis":{"x":1.0,"y":0.0,"z":0.0}}});
        assert_eq!(plane(&construction).unwrap()["origin"]["z"], 12.0);
    }
}

#[cfg(test)]
mod input_proof_tests {
    use super::*;

    #[test]
    fn input_faces_name_the_field_that_stops_them() {
        let states = vec![json!({"id":"input","input_of":"f","faces":["input-face"]})];
        let other_state = json!({"at":{"kind":"current"},"picks":{"kind":"named","value":[]}});
        let why = input_faces(&other_state, "f", &states).unwrap_err();
        assert!(why.contains("state other than its input"), "{why}");
        let unread = json!({"at":{"kind":"input"},"picks":{"kind":"unread"}});
        let why = input_faces(&unread, "f", &states).unwrap_err();
        assert!(why.contains("not named input picks"), "{why}");
    }

    #[test]
    fn pinned_extent_faces_read_the_state_their_pin_names() {
        let pin = json!({"kind":"pinned","value":{"kind":"after","value":{"kind":"feature","value":"e"}}});
        let states = vec![
            json!({"id":"input","input_of":"f","faces":["input-face"]}),
            json!({"id":"pinned","input_of":"f","faces":["pinned-face"],"selection_at":pin}),
        ];
        let pick = |face: &str| json!({"target":{"kind":"native"},"resolved":[{"kind":"face","value":face}]});
        let pinned = json!({"at":pin,"picks":{"kind":"named","value":[pick("pinned-face")]}});
        assert_eq!(
            input_faces(&pinned, "f", &states).unwrap()["value"],
            json!({"state":"pinned","faces":["pinned-face"],"native":"design input faces"})
        );
        let input =
            json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[pick("input-face")]}});
        assert_eq!(
            input_faces(&input, "f", &states).unwrap()["value"],
            json!({"state":"input","faces":["input-face"],"native":"design input faces"})
        );
        let other = json!({"kind":"pinned","value":{"kind":"after","value":{"kind":"feature","value":"g"}}});
        let unstored = json!({"at":other,"picks":{"kind":"named","value":[pick("pinned-face")]}});
        assert!(input_faces(&unstored, "f", &states)
            .unwrap_err()
            .contains("input topology is missing"));
    }

    #[test]
    fn pinned_extent_faces_do_not_choose_between_two_matching_states() {
        let pin = json!({"kind":"pinned","value":{"kind":"after","value":{"kind":"feature","value":"previous"}}});
        let selection = json!({"at":pin,"picks":{"kind":"named","value":[{
            "target":{"kind":"native"},"resolved":[{"kind":"face","value":"face"}]}]}});
        let state = json!({"id":"stored","input_of":"consumer","selection_at":pin,
            "faces":["face"]});
        assert_eq!(
            input_faces(&selection, "consumer", std::slice::from_ref(&state)).unwrap()["value"]
                ["state"],
            "stored"
        );
        assert_eq!(
            input_faces(&selection, "consumer", &[state.clone(), state]).unwrap_err(),
            "its input topology is ambiguous"
        );
    }

    #[test]
    fn to_face_proves_input_ids_and_unique_witnesses() {
        let surface =
            json!({"kind":"plane","origin":{"x":0,"y":0,"z":7},"normal":{"x":0,"y":0,"z":1}});
        let states = vec![json!({"id":"input","input_of":"f","faces":["input-face"],
            "face_geometry":[{"face":"input-face","surface":surface}]})];
        let d = json!({});
        let binder = Binder::new(&d);
        let run = |pick: Value| {
            let target = json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[pick]}});
            let span = json!({"kind":"between","start":{"kind":"at_origin"},
                "end":{"kind":"to_geometry","value":{"target":target}}});
            extrude_selected(&span, &binder, |v| input_faces(v, "f", &states))
        };
        for pick in [
            json!({"target":{"kind":"native"},"resolved":[{"kind":"face","value":"input-face"}]}),
            json!({"target":{"kind":"native"},"resolved":[{"kind":"face","value":"final-only"}],"witness":{"surface":surface}}),
            json!({"target":{"kind":"native"},"witness":{"surface":surface}}),
        ] {
            let (row, _) = run(pick).unwrap();
            assert_eq!(
                row["side"]["termination"]["target"]["value"]["faces"],
                json!(["input-face"])
            );
        }
        let mut mismatch = surface.clone();
        mismatch["origin"]["z"] = json!(99);
        assert!(
            run(json!({"target":{"kind":"native"},"witness":{"surface":mismatch}}))
                .unwrap_err()
                .contains("does not match")
        );
        assert!(run(json!({"target":{"kind":"native"}}))
            .unwrap_err()
            .contains("no resolved input face or witness"));
    }

    #[test]
    fn a_witness_is_refused_beside_an_unsampled_face_on_the_same_plane() {
        let plane = |x: i32, z: i32| json!({"kind":"plane","origin":{"x":x,"y":0,"z":z},"normal":{"x":0,"y":0,"z":1}});
        let run = |unsampled: Value| {
            let state = json!({"id":"input","input_of":"f","faces":["sampled"],
                "face_geometry":[{"face":"sampled","surface":plane(0, 7)}],
                "unsampled_faces":[{"face":"unsampled","surface":unsampled}]});
            let selection = json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[
                {"target":{"kind":"native"},"witness":{"surface":plane(0, 7)}}]}});
            input_faces(&selection, "f", &[state])
        };
        assert!(run(plane(5, 7)).unwrap_err().contains("could not be read"));
        assert_eq!(
            run(plane(0, 9)).unwrap()["value"]["faces"],
            json!(["sampled"])
        );
    }

    #[test]
    fn a_named_face_ends_an_extrude_where_its_cached_point_and_direction_agree() {
        let name = |text: &str| json!({"codec":"test","value":{"kind":"text","value":text}});
        let state = json!({"id":"input","input_of":"f","faces":["top","side"],
            "entity_names":[
                {"entity":{"kind":"face","value":"top"},"native":name("T")},
                {"entity":{"kind":"face","value":"side"},"native":name("S")}],
            "face_geometry":[
                {"face":"top","surface":{"kind":"plane","origin":{"x":0,"y":0,"z":7},"normal":{"x":0,"y":0,"z":1}}},
                {"face":"side","surface":{"kind":"cylinder"}}]});
        let run = |native: &str, z: f64, direction: [f64; 3]| {
            let selection = json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[
                {"target":{"kind":"native"},"native":name(native),
                    "witness":{"point":[4.0,5.0,z],"direction":direction,"curves":[]}}]}});
            input_faces(&selection, "f", std::slice::from_ref(&state))
        };
        for direction in [[0.0, 0.0, 1.0], [0.0, 0.0, -1.0]] {
            assert_eq!(
                run("T", 7.0, direction).unwrap()["value"]["faces"],
                json!(["top"])
            );
        }
        assert_eq!(
            run("S", 1.0, [1.0, 0.0, 0.0]).unwrap()["value"]["faces"],
            json!(["side"])
        );
        for refused in [
            run("T", 8.0, [0.0, 0.0, 1.0]),
            run("T", 7.0, [1.0, 0.0, 0.0]),
        ] {
            assert!(refused.unwrap_err().contains("does not lie on the plane"));
        }
        assert!(run("unknown", 7.0, [0.0, 0.0, 1.0])
            .unwrap_err()
            .contains("not named in the input topology"));
    }

    // Before, the first case blamed a missing resolution and the second was accepted.
    #[test]
    fn to_face_names_a_resolved_face_that_is_not_one_unique_input_member() {
        for members in [json!(["other-face"]), json!(["face", "face"])] {
            let states = [json!({"id":"input","input_of":"f","faces":members,"face_geometry":[]})];
            let selection = json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[
                {"target":{"kind":"native"},"resolved":[{"kind":"face","value":"face"}]}]}});
            let reason = input_faces(&selection, "f", &states).unwrap_err();
            assert!(
                reason.contains("not a unique member of the input topology"),
                "{reason}"
            );
        }
    }
}

#[cfg(test)]
mod anchor_tests {
    use super::*;

    fn pinned(feature: &str) -> Value {
        json!({"kind":"pinned","value":{"kind":"after","value":{"kind":"feature","value":feature}}})
    }

    fn faces_at(at: Value, input_after: Option<&str>) -> Result<Value, String> {
        let mut state =
            json!({"id":"input","input_of":"f","faces":["input-face"],"face_geometry":[]});
        if let Some(previous) = input_after {
            state["input_after"] = json!(previous);
        }
        let selection = json!({"at":at,"picks":{"kind":"named","value":[
            {"target":{"kind":"native"},"resolved":[{"kind":"face","value":"input-face"}]}]}});
        input_faces(&selection, "f", &[state])
    }

    #[test]
    fn input_and_the_state_after_the_preceding_feature_are_accepted() {
        for (at, after) in [
            (json!({"kind":"input"}), Some("prev")),
            (json!({"kind":"input"}), None),
            (pinned("prev"), Some("prev")),
        ] {
            let faces = faces_at(at, after).unwrap();
            assert_eq!(faces["value"]["faces"], json!(["input-face"]));
        }
    }

    #[test]
    fn any_other_anchor_is_refused() {
        let refused = "its extent faces are not named input picks";
        for (at, after) in [
            (pinned("earlier"), Some("prev")),
            (pinned("prev"), None),
            (json!({"kind":"current"}), Some("prev")),
            (
                json!({"kind":"pinned","value":{"kind":"start","value":"prev"}}),
                Some("prev"),
            ),
            (
                json!({"kind":"pinned","value":{"kind":"after","value":{"kind":"container","value":"prev"}}}),
                Some("prev"),
            ),
        ] {
            let reason = faces_at(at, after).unwrap_err();
            assert!(
                reason == refused
                    || reason == "its input topology is missing"
                    || reason == "its extent faces are read in a state other than its input",
                "{reason}"
            );
        }
    }
}

#[cfg(test)]
mod native_reason_tests {
    use super::*;

    #[test]
    fn native_kinds_still_stop() {
        let design = json!({});
        let binder = Binder::new(&design);
        for label in ["synthetic_limit", "bad/label"] {
            let span = json!({"kind":"between","start":{"kind":"at_origin"},"end":{"kind":"native","value":label}});
            let reason = revolve(&span, &binder).unwrap_err();
            assert_eq!(
                reason,
                super::super::json::kind_reason(
                    "this native revolve limit is not supported yet",
                    Some(label)
                )
            );
        }
    }
}

#[cfg(test)]
mod work_plane_tests {
    use super::*;
    fn construction(z: f64) -> Value {
        json!({"mode":{"codec":"inventor","method":{"kind":"text","value":"work_plane"},"native_options":{},"source_settings":{}},
        "inputs":[{"role":{"subject":"whole","relation":{"kind":"coincident"}},"reference":{"kind":"picks","value":{"at":{"kind":"input"},"picks":{"kind":"named","value":[{"target":{"kind":"native","value":{}},"native":{"codec":"inventor","value":{"kind":"text","value":"synthetic datum"}}}]}}}}],
        "after":[],"resolved_in":{},"resolved":{"origin":{"x":0,"y":0,"z":z},"normal":{"x":0,"y":0,"z":1},"x_axis":{"x":1,"y":0,"z":0}}})
    }
    #[test]
    fn work_planes_keep_signed_frames_at_both_ends() {
        let d = json!({});
        let binder = Binder::new(&d);
        for z in [-7.0, 7.0] {
            let c = construction(z);
            assert_eq!(plane(&c).unwrap()["origin"]["z"], z);
            let both = json!({"kind":"between","start":{"kind":"to_plane","value":c},"end":{"kind":"to_plane","value":construction(-z)}});
            assert_eq!(
                extrude_selected(&both, &binder, |_| Err("native provenance".into()))
                    .unwrap()
                    .0["kind"],
                "two_sided"
            );
            for reversed in [false, true] {
                let limit = json!({"kind":"to_plane","value":c});
                let at = json!({"kind":"at_origin"});
                let span = if reversed {
                    json!({"kind":"between","start":limit,"end":at})
                } else {
                    json!({"kind":"between","start":at,"end":limit})
                };
                let (mapped, against) =
                    extrude_selected(&span, &binder, |_| Err("native datum is provenance".into()))
                        .unwrap();
                assert_eq!(against, reversed);
                assert_eq!(mapped["side"]["termination"]["plane"]["origin"]["z"], z);
            }
        }
    }
    #[test]
    fn work_plane_constraints_still_stop() {
        for (path, value) in [
            ("/mode/method/value", json!("unknown")),
            ("/mode/native_options", json!({"option":true})),
            ("/mode/source_settings", json!({"setting":true})),
            ("/after", json!([{}])),
            ("/resolved_in", json!({"config":{}})),
            ("/resolved", Value::Null),
            ("/inputs", json!([])),
            ("/inputs/0/reference/value/picks/value/0/witness", json!({})),
        ] {
            let mut c = construction(7.0);
            if path.ends_with("witness") {
                c["inputs"][0]["reference"]["value"]["picks"]["value"][0]["witness"] = value;
            } else {
                *c.pointer_mut(path).unwrap() = value;
            }
            assert!(plane(&c).is_err(), "{path}");
        }
    }
}

#[cfg(test)]
mod missing_input_tests {
    use super::*;

    #[test]
    fn extrude_input_topology_keeps_unresolved_face_source() {
        let design = json!({"scopes":[{"definition":"part","roots":["root"]}],"containers":[{"kind":"ordered","value":{"id":"root","kind":"timeline","members":[]}}]});
        let plan = super::super::Plan::new(&design).unwrap();
        let selection = json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[{"target":{"kind":"native","value":{}}}]}});
        let projected = faces(Some(&selection), "f", &plan).unwrap();
        assert_eq!(projected["kind"], "unresolved");
        assert_eq!(projected["value"]["operand"], "extent faces");
        assert_eq!(projected["value"]["source"], selection);
    }
}

#[cfg(test)]
mod pinned_plane_tests {
    use super::*;

    fn plane_at(z: f64) -> Value {
        json!({"kind":"plane","origin":{"x":0.0,"y":0.0,"z":z},
            "normal":{"x":0.0,"y":0.0,"z":1.0},"u_axis":{"x":1.0,"y":0.0,"z":0.0}})
    }

    fn pick(face: Option<&str>, witness: Option<Value>) -> Value {
        let mut pick = json!({"target":{"kind":"native"},"native":{"token":"synthetic"}});
        if let Some(face) = face {
            pick["resolved"] = json!([{"kind":"face","value":face}]);
        }
        if let Some(surface) = witness {
            pick["witness"] = json!({"curves":[],"surface":surface});
        }
        pick
    }

    fn selection(picks: Vec<Value>) -> Value {
        json!({"at":{"kind":"pinned","value":{"kind":"after",
            "value":{"kind":"feature","value":"early"}}},
            "picks":{"kind":"named","value":picks}})
    }

    /// The extrude `f`, whose input follows `previous`, with a pin to `early` that the
    /// stored state holds these faces for.
    fn plan(
        previous: &str,
        held: &[(&str, Result<Value, &'static str>)],
    ) -> super::super::Plan<'static> {
        let mut plan =
            super::super::Plan::new(Box::leak(Box::new(json!({"scopes":[{"definition":"part",
            "roots":["root"]}],"containers":[{"kind":"ordered","value":{"id":"root",
            "kind":"timeline","members":[]}}]}))))
            .unwrap();
        plan.input_topologies = vec![json!({"id":"input","input_of":"f","input_after":previous,
                "faces":["held-now"],"face_geometry":[]})];
        plan.input_topologies_by_feature = [("f".to_owned(), vec![0])].into();
        let faces = held
            .iter()
            .map(|(face, surface)| ((*face).to_owned(), surface.clone()))
            .collect();
        plan.pinned_faces.insert(
            ("f".into(), "early".into()),
            super::super::states::PinnedState {
                later: false,
                faces,
            },
        );
        plan
    }

    fn read(picks: Vec<Value>, plan: &super::super::Plan) -> Result<Value, String> {
        faces(Some(&selection(picks)), "f", plan)
    }

    fn z(face: &Value) -> f64 {
        assert_eq!(face["kind"], PINNED_PLANE);
        face["plane"]["origin"]["z"].as_f64().unwrap()
    }

    #[test]
    fn a_pinned_face_gives_the_plane_it_had_in_that_state() {
        let plan = plan(
            "later",
            &[("a", Ok(plane_at(7.0))), ("b", Ok(plane_at(7.0)))],
        );
        // The stored face alone, with its agreeing witness, and the witness alone.
        for one in [
            pick(Some("a"), None),
            pick(Some("a"), Some(plane_at(7.0))),
            pick(Some("gone"), Some(plane_at(7.0))),
            pick(None, Some(plane_at(7.0))),
        ] {
            assert_eq!(z(&read(vec![one], &plan).unwrap()), 7.0);
        }
        // Another origin in the same plane and an opposite normal state the same plane.
        let mut same = plane_at(7.0);
        same["origin"]["x"] = json!(40.0);
        same["normal"]["z"] = json!(-1.0);
        assert_eq!(
            z(&read(vec![pick(Some("a"), Some(same))], &plan).unwrap()),
            7.0
        );
        let several = vec![pick(Some("a"), None), pick(Some("b"), None)];
        assert_eq!(z(&read(several, &plan).unwrap()), 7.0);
    }

    #[test]
    fn a_pinned_face_that_is_not_proven_is_refused_with_its_reason() {
        let cylinder = json!({"kind":"cylinder","origin":{"x":0.0,"y":0.0,"z":0.0}});
        let plan = plan(
            "later",
            &[
                ("a", Ok(plane_at(7.0))),
                ("high", Ok(plane_at(9.0))),
                ("round", Ok(cylinder.clone())),
                ("moved", Err("its pinned extent face is on a moved body")),
            ],
        );
        let mut tilted = plane_at(7.0);
        tilted["normal"] = json!({"x":0.0,"y":0.6,"z":0.8});
        let mut occurrence = pick(Some("a"), None);
        occurrence["context"] = json!({"kind":"occurrence","value":{}});
        let mut two = pick(Some("a"), Some(plane_at(7.0)));
        two["resolved"] = json!([{"kind":"face","value":"a"},{"kind":"face","value":"high"}]);
        let mut bounded = pick(Some("a"), Some(plane_at(7.0)));
        bounded["witness"]["curves"] = json!([{}]);
        for (picks, why) in [
            (vec![pick(Some("gone"), None)], "records no plane"),
            (vec![pick(None, None)], "records no plane"),
            (
                vec![pick(Some("a"), Some(plane_at(8.0)))],
                "plane its pick records",
            ),
            (
                vec![pick(Some("a"), Some(tilted))],
                "plane its pick records",
            ),
            (vec![pick(Some("round"), None)], "not planar"),
            (vec![pick(Some("a"), Some(cylinder.clone()))], "not planar"),
            (vec![pick(None, Some(cylinder))], "not planar"),
            (vec![pick(Some("moved"), Some(plane_at(7.0)))], "moved body"),
            (
                vec![pick(Some("a"), None), pick(Some("high"), None)],
                "do not lie on one plane",
            ),
            (vec![occurrence], "occurrence"),
            (vec![two], "resolve to one face"),
            (vec![bounded], "curves"),
            (
                vec![pick(Some("a"), None), pick(Some("a"), None)],
                "repeats",
            ),
        ] {
            let reason = read(picks, &plan).unwrap_err();
            assert!(reason.contains(why), "{why}: {reason}");
        }
        // A pin without a stored-state entry is to the extrude itself, or to a feature that is
        // neither earlier in its scope nor later in its timeline.
        let mut unordered = plan;
        unordered.pinned_faces.clear();
        let reason = read(vec![pick(Some("a"), Some(plane_at(7.0)))], &unordered).unwrap_err();
        assert!(reason.contains("does not come before"), "{reason}");
    }

    #[test]
    fn a_later_pin_needs_the_recorded_plane_and_the_stored_face() {
        let mut plan = plan("previous", &[("a", Ok(plane_at(7.0)))]);
        for pinned in plan.pinned_faces.values_mut() {
            pinned.later = true;
        }
        let both = pick(Some("a"), Some(plane_at(7.0)));
        assert_eq!(z(&read(vec![both.clone()], &plan).unwrap()), 7.0);
        for (one, why) in [
            (pick(Some("a"), None), "records no plane"),
            (pick(Some("gone"), Some(plane_at(7.0))), "no stored state"),
            (pick(None, Some(plane_at(7.0))), "no stored state"),
            (
                pick(Some("a"), Some(plane_at(8.0))),
                "plane its pick records",
            ),
        ] {
            let reason = read(vec![one], &plan).unwrap_err();
            assert!(reason.contains(why), "{why}: {reason}");
        }
        let target = selection(vec![both]);
        let limit = json!({"kind":"to_geometry","value":{"target": target}});
        let origin = json!({"kind":"at_origin"});
        let end = "its end face is pinned to a later step, so it ends on that face's plane and \
                   does not follow the later step";
        // A span that stops at the sketch ends on its stated start face.
        for span in [
            json!({"kind":"between","start":origin,"end":limit}),
            json!({"kind":"between","start":limit,"end":origin}),
        ] {
            let operation = json!({"span": span});
            assert_eq!(later_pin_notes(&operation, "f", &plan), [end]);
        }
        let from = json!({"origin":{"kind":"faces","value":{"faces":target}}});
        let notes = later_pin_notes(&from, "f", &plan);
        assert_eq!(notes.len(), 1);
        assert!(notes[0].starts_with("its start face"), "{notes:?}");
        for pinned in plan.pinned_faces.values_mut() {
            pinned.later = false;
        }
        assert!(later_pin_notes(&from, "f", &plan).is_empty());
    }

    #[test]
    fn a_pin_to_the_state_before_the_extrude_stays_an_input_pick() {
        let plan = plan("early", &[]);
        let face = read(vec![pick(Some("held-now"), None)], &plan).unwrap();
        assert_eq!(face["kind"], "historical");
        assert_eq!(face["value"]["faces"], json!(["held-now"]));
    }

    #[test]
    fn a_pinned_plane_ends_the_extrude_and_keeps_its_offset() {
        let design = json!({});
        let binder = Binder::new(&design);
        let plan = plan("later", &[("a", Ok(plane_at(7.0)))]);
        let origin = json!({"kind":"at_origin"});
        let mut limit = json!({"kind":"to_geometry","value":{"target":
            selection(vec![pick(Some("a"), None)])}});
        for reversed in [false, true] {
            let span = if reversed {
                json!({"kind":"between","start":limit,"end":origin})
            } else {
                json!({"kind":"between","start":origin,"end":limit})
            };
            let (row, against) =
                extrude_selected(&span, &binder, |v| faces(Some(v), "f", &plan)).unwrap();
            assert_eq!(against, reversed);
            assert_eq!(row["side"]["termination"]["kind"], "to_plane");
            assert_eq!(row["side"]["termination"]["plane"]["origin"]["z"], 7.0);
        }
        for offset_kind in ["distance", "translated"] {
            for amount in [2.0, -2.0, 0.0] {
                limit["value"]["offset"] =
                    json!({"kind":offset_kind,"value":{"kind":"literal","value":amount}});
                for (start, end, reversed) in [(&origin, &limit, false), (&limit, &origin, true)] {
                    let span = json!({"kind":"between","start":start,"end":end});
                    let (row, against) =
                        extrude_selected(&span, &binder, |v| faces(Some(v), "f", &plan)).unwrap();
                    assert_eq!(against, reversed);
                    let termination = &row["side"]["termination"];
                    assert_eq!(termination["kind"], "to_plane");
                    // The plane stays the face's own; the offset is along the side's travel.
                    assert_eq!(termination["plane"]["origin"]["z"], 7.0);
                    assert_eq!(
                        termination.get("offset").and_then(Value::as_f64),
                        (amount != 0.0).then_some(amount)
                    );
                }
            }
        }
        limit["value"]["offset"] = json!({"kind":"angle","value":{"kind":"literal","value":2.0}});
        let span = json!({"kind":"between","start":origin,"end":limit});
        let reason = extrude_selected(&span, &binder, |v| faces(Some(v), "f", &plan)).unwrap_err();
        assert!(reason.contains("(\"angle\")"), "{reason}");
    }

    #[test]
    fn a_pinned_plane_with_an_unsettled_offset_is_marked() {
        let design = json!({});
        let binder = Binder::new(&design);
        let plan = plan("later", &[("a", Ok(plane_at(7.0)))]);
        let limit = json!({"kind":"to_geometry","value":{"target":
            selection(vec![pick(Some("a"), None)])}});
        let operation = json!({
            "span":{"kind":"between","start":{"kind":"at_origin"},"end":limit},
            "native_options":{"f3d:Side1Offset":
                {"kind":"length","value":{"kind":"literal","value":2.0}}}});
        let (mut row, _) =
            extrude_selected(&operation["span"], &binder, |v| faces(Some(v), "f", &plan)).unwrap();
        mark_unsettled_offsets(&operation, &mut row, &binder).unwrap();
        let termination = &row["side"]["termination"];
        assert_eq!(termination["kind"], "to_plane");
        assert_eq!(termination["offset"], 2.0);
        assert_eq!(termination["offset_side"], "unsettled");
    }

    #[test]
    fn an_offset_from_an_unproven_pinned_face_keeps_the_reason_of_the_plane() {
        let design = json!({});
        let plan = plan("later", &[]);
        let limit = json!({"kind":"to_geometry","value":{
            "target":selection(vec![pick(Some("gone"), None)]),
            "offset":{"kind":"distance","value":{"kind":"literal","value":2.0}}}});
        let span = json!({"kind":"between","start":{"kind":"at_origin"},"end":limit});
        let reason = extrude_selected(&span, &Binder::new(&design), |v| faces(Some(v), "f", &plan))
            .unwrap_err();
        assert!(reason.contains("records no plane"), "{reason}");
    }
}

#[cfg(test)]
mod vertex_tests {
    use super::*;

    fn point(z: f64) -> Value {
        json!({"kind":"to_point","value":{"inputs":[{
            "role":{"subject":"whole","relation":{"kind":"coincident"}},
            "reference":{"kind":"picks","value":{"at":{"kind":"input"},
                "picks":{"kind":"named","value":[{"target":{"kind":"native"},
                    "witness":{"point":{"x":2.0,"y":3.0,"z":z},"curves":[]}}]}}}
        }],"after":[],"resolved_in":{}}})
    }

    #[test]
    fn stored_vertices_require_the_stated_side_of_the_profile_plane() {
        for (key, z, reversed, accepted) in [
            ("end", 6.0, false, true),
            ("end", -6.0, false, false),
            ("end", -6.0, true, true),
            ("end", 0.0, false, false),
            ("start", -6.0, false, true),
            ("start", 6.0, false, false),
        ] {
            let mut span = json!({"kind":"between","start":{"kind":"at_origin"},
                "end":{"kind":"at_origin"}});
            span[key] = point(z);
            let result = vertex_span(&span, [0.0; 3], [0.0, 0.0, 2.0], reversed);
            assert_eq!(result.is_ok(), accepted);
            if let Err(why) = &result {
                assert!(why.contains("not along the selected extrude side"), "{why}");
            }
            if let Ok((mapped, changed)) = result {
                assert!(changed);
                assert_eq!(mapped[key]["value"]["value"], 6.0);
            }
        }
    }

    #[test]
    fn a_vertex_beyond_an_offset_start_is_measured_from_that_start() {
        let design = json!({});
        let binder = Binder::new(&design);
        let origin = json!({"kind":"at_origin"});
        // The profile plane is at 2 mm, and the normal is not a unit vector.
        let run = |span: &Value, offset: f64, reversed: bool| {
            vertex_span_from_offset(
                span,
                [0.0, 0.0, 2.0],
                [0.0, 0.0, 2.0],
                offset,
                reversed,
                &binder,
            )
        };
        let between =
            |start: &Value, end: &Value| json!({"kind":"between","start":start,"end":end});
        for (key, z, offset, reversed, length) in [
            ("end", 12.0, 3.0, false, Some(7.0)),
            ("end", 12.0, -3.0, false, Some(13.0)),
            ("end", -8.0, 3.0, true, Some(13.0)),
            ("end", -8.0, -3.0, true, Some(7.0)),
            ("start", -8.0, 3.0, false, Some(13.0)),
            // Ahead of the sketch, but on or behind the start.
            ("end", 5.0, 3.0, false, None),
            ("end", 4.0, 3.0, false, None),
            ("start", 12.0, 3.0, false, None),
        ] {
            let mut span = between(&origin, &origin);
            span[key] = point(z);
            match (run(&span, offset, reversed), length) {
                (Ok((mapped, changed)), Some(length)) => {
                    assert!(changed);
                    let written = mapped[key]["value"]["value"].as_f64().unwrap();
                    assert!((written - length).abs() < 1e-9, "{written} {length}");
                }
                (Err(why), None) => {
                    assert!(why.contains("not along the selected extrude side"), "{why}");
                }
                (other, _) => panic!("{key} {z} {offset} {reversed}: {other:?}"),
            }
        }
        let amount = |n: f64| json!({"kind":"amount","value":{"kind":"literal","value":n}});
        assert!(run(&between(&amount(1.0), &point(12.0)), 3.0, false).is_ok());
        for n in [0.0, -1.0] {
            let why = run(&between(&amount(n), &point(12.0)), 3.0, false).unwrap_err();
            assert_eq!(why, OFFSET_BESIDE_OBJECT);
        }
        let symmetric = json!({"kind":"symmetric","limit":point(12.0)});
        let why = run(&symmetric, 3.0, false).unwrap_err();
        assert!(why.contains("a start away from its sketch"), "{why}");
        assert!(run(&between(&origin, &point(12.0)), f64::NAN, false).is_err());
    }

    #[test]
    fn picked_points_keep_their_resolved_position() {
        let construction = json!({"inputs":[{"role":{"subject":"whole","relation":{"kind":"coincident"}},
            "reference":{"kind":"picks","value":{"at":{"kind":"input"},"picks":{"kind":"named",
                "value":[{"target":{"kind":"native","value":{}}}]}}}}],
            "after":[],"resolved_in":{},"resolved":{"x":7.0,"y":-4.0,"z":13.0}});
        let run = |construction: &Value| {
            let span = json!({"kind":"between","start":{"kind":"at_origin"},
                "end":{"kind":"to_point","value":construction}});
            vertex_span(&span, [0.0; 3], [0.0, 0.0, 1.0], false)
        };
        let (mapped, changed) = run(&construction).unwrap();
        assert!(changed);
        assert_eq!(mapped["end"]["value"]["value"], 13.0);
        let input = construction["inputs"][0].clone();
        let changed = |change: &dyn Fn(&mut Value)| {
            let mut other = construction.clone();
            change(&mut other);
            run(&other)
        };
        assert!(changed(&|c| c["inputs"] = json!([])).is_ok());
        assert!(changed(&|c| c["resolved"] = Value::Null).is_err());
        assert!(changed(&|c| c["inputs"] = json!([input, input])).is_err());
        assert!(
            changed(&|c| c["inputs"][0]["role"]["relation"]["kind"] = json!("offset")).is_err()
        );
        assert!(changed(&|c| c["inputs"][0]["value"] = json!(2.0)).is_err());
        assert!(changed(&|c| c["after"] = json!([{"kind":"unknown"}])).is_err());
        assert!(changed(
            &|c| c["resolved_in"] = json!({"test:design:configuration#1":{"x":0,"y":0,"z":1}})
        )
        .is_err());
    }

    #[test]
    fn a_next_face_end_never_pairs_with_an_offset_on_its_own_side() {
        let design = json!({});
        let binder = Binder::new(&design);
        let offset = json!({"kind":"amount","value":{"kind":"literal","value":-3.0}});
        let next = json!({"kind":"next"});
        for (start, end) in [(&offset, &next), (&next, &offset)] {
            let span = json!({"kind":"between","start":start,"end":end});
            let why = extrude(&span, &binder).unwrap_err();
            assert!(why.contains("on the same side"), "{why}");
        }
    }

    #[test]
    fn a_symmetric_vertex_limit_is_the_length_of_each_side() {
        let design = json!({});
        let binder = Binder::new(&design);
        // The distance does not depend on the side the vertex is on, or on the direction.
        for (z, reversed) in [(8.0, false), (8.0, true), (-4.0, false), (-4.0, true)] {
            let span = json!({"kind":"symmetric","limit":point(z)});
            assert!(has_vertex(&span));
            let (mapped, changed) =
                vertex_span(&span, [0.0, 0.0, 2.0], [0.0, 0.0, 2.0], reversed).unwrap();
            assert!(changed);
            let (extent, against) = extrude(&mapped, &binder).unwrap();
            assert!(!against);
            // 6 mm to each side: 12 mm in all, not 6 mm in all.
            assert_eq!(extent, json!({"kind":"symmetric","side":blind(12.0)}));
        }
    }

    #[test]
    fn a_symmetric_vertex_limit_stated_as_the_total_is_refused() {
        let map = |measure: Value| {
            let span = json!({"kind":"symmetric","measure":measure,"limit":point(6.0)});
            vertex_span(&span, [0.0; 3], [0.0, 0.0, 1.0], false)
        };
        assert!(map(json!("per_side")).is_ok());
        for measure in [json!("total"), json!("unknown"), Value::Null] {
            let why = map(measure).unwrap_err();
            assert!(why.contains("not stated as the end of one side"), "{why}");
        }
    }

    #[test]
    fn a_symmetric_vertex_limit_on_the_sketch_plane_is_refused() {
        for z in [0.0, 1e-9, -1e-9] {
            let span = json!({"kind":"symmetric","limit":point(z)});
            let why = vertex_span(&span, [0.0; 3], [0.0, 0.0, 1.0], false).unwrap_err();
            assert!(why.contains("lies on the sketch plane"), "{why}");
        }
    }

    #[test]
    fn a_symmetric_vertex_limit_needs_one_stored_point() {
        let mut limit = point(6.0);
        limit["value"]["inputs"] = json!([]);
        let span = json!({"kind":"symmetric","limit":limit});
        let why = vertex_span(&span, [0.0; 3], [0.0, 0.0, 1.0], false).unwrap_err();
        assert_eq!(why, NO_VERTEX_POSITION);
    }

    #[test]
    fn a_vertex_without_a_stored_point_names_what_is_missing() {
        let mut unwitnessed = point(6.0);
        unwitnessed["value"]["inputs"][0]["reference"]["value"]["picks"]["value"][0]
            .as_object_mut()
            .unwrap()
            .remove("witness");
        let mut empty = point(6.0);
        empty["value"]["inputs"] = json!([]);
        for limit in [unwitnessed, empty] {
            let span = json!({"kind":"between","start":{"kind":"at_origin"},"end":limit});
            let why = vertex_span(&span, [0.0; 3], [0.0, 0.0, 1.0], false).unwrap_err();
            assert!(
                why.contains("needs a resolved input vertex position"),
                "{why}"
            );
        }
    }

    #[test]
    fn vertex_limits_refuse_multiple_picks_and_directional_witnesses() {
        let mut limit = point(6.0);
        let pick = limit
            .pointer("/value/inputs/0/reference/value/picks/value/0")
            .unwrap()
            .clone();
        limit
            .pointer_mut("/value/inputs/0/reference/value/picks/value")
            .unwrap()
            .as_array_mut()
            .unwrap()
            .push(pick);
        let span = json!({"kind":"between","start":{"kind":"at_origin"},"end":limit});
        assert!(vertex_span(&span, [0.0; 3], [0.0, 0.0, 1.0], false).is_err());
        let mut limit = point(6.0);
        limit["value"]["inputs"][0]["reference"]["value"]["picks"]["value"][0]["witness"]
            ["direction"] = json!({"x":0.0,"y":0.0,"z":1.0});
        let span = json!({"kind":"between","start":{"kind":"at_origin"},"end":limit});
        assert!(vertex_span(&span, [0.0; 3], [0.0, 0.0, 1.0], false).is_err());
    }

    #[test]
    fn opposite_vertex_limits_keep_two_sides_and_symmetric_amounts_stay_unchanged() {
        let span = json!({"kind":"between","start":point(-6.0),"end":point(6.0)});
        let (mapped, _) = vertex_span(&span, [0.0; 3], [0.0, 0.0, 1.0], false).unwrap();
        let design = json!({});
        let binder = Binder::new(&design);
        let (extent, _) = extrude(&mapped, &binder).unwrap();
        assert_eq!(extent["first"], extent["second"]);
        let symmetric = json!({"kind":"symmetric","measure":"whole",
            "amount":{"kind":"literal","value":12.0}});
        assert_eq!(
            vertex_span(&symmetric, [0.0; 3], [0.0, 0.0, 1.0], false).unwrap(),
            (symmetric, false)
        );
        for end in [
            json!({"kind":"next"}),
            json!({"kind":"through_all"}),
            json!({"kind":"amount","value":{"kind":"literal","value":4.0}}),
        ] {
            for (start, end) in [
                (json!({"kind":"next"}), end.clone()),
                (end, json!({"kind":"next"})),
            ] {
                let (extent, _) =
                    extrude(&json!({"kind":"between","start":start,"end":end}), &binder).unwrap();
                assert_eq!(extent["kind"], "two_sided");
            }
        }
    }
}

#[cfg(test)]
mod normal_object_offset_tests {
    use super::*;

    #[test]
    fn object_offset_kinds_keep_their_meaning_on_both_sides() {
        let design = json!({});
        let binder = Binder::new(&design);
        for offset_kind in ["distance", "translated", "angle", "unknown"] {
            for reversed in [false, true] {
                let object = json!({"kind":"to_geometry","value":{"target":{},
                    "offset":{"kind":offset_kind,"value":{"kind":"literal","value":-2.5}}}});
                let origin = json!({"kind":"at_origin"});
                let span = if reversed {
                    json!({"kind":"between","start":object,"end":origin})
                } else {
                    json!({"kind":"between","start":origin,"end":object})
                };
                let result = extrude_selected(&span, &binder, |_| Ok(json!({"kind":"historical"})));
                if matches!(offset_kind, "angle" | "unknown") {
                    assert_eq!(
                        result.unwrap_err(),
                        format!("its object offset is not supported yet (\"{offset_kind}\")")
                    );
                } else {
                    let (row, against) = result.unwrap();
                    assert_eq!(against, reversed);
                    assert_eq!(row["side"]["termination"]["offset"], -2.5);
                    assert_eq!(row["side"]["termination"]["offset_kind"], offset_kind);
                }
            }
        }
    }

    fn limit(kind: &str, value: f64) -> Value {
        json!({"kind":"to_geometry","value":{"target":{},
            "offset":{"kind":kind,"value":{"kind":"literal","value":value}}}})
    }

    #[test]
    fn two_object_ends_keep_their_own_offsets() {
        let design = json!({});
        let span = json!({"kind":"between","start":limit("distance", -1.25),
            "end":limit("distance", 3.5)});
        let (row, against) = extrude_selected(&span, &Binder::new(&design), |_| {
            Ok(json!({"kind":"historical"}))
        })
        .unwrap();
        assert!(!against);
        assert_eq!(row["kind"], "two_sided");
        assert_eq!(row["first"]["termination"]["offset"], 3.5);
        assert_eq!(row["second"]["termination"]["offset"], -1.25);
    }

    /// The extent of `start` to `end` with `option` beside it, after marking.
    fn marked(start: &Value, end: &Value, option: &str, stated: Value) -> Result<Value, String> {
        let design = json!({});
        let binder = Binder::new(&design);
        let operation = json!({"span":{"kind":"between","start":start,"end":end},
            "native_options":{option:stated}});
        let (mut row, _) = extrude_selected(&operation["span"], &binder, |_| {
            Ok(json!({"kind":"historical"}))
        })?;
        mark_unsettled_offsets(&operation, &mut row, &binder)?;
        Ok(row)
    }

    #[test]
    fn an_offset_left_as_a_source_option_marks_its_own_side_only() {
        let object = json!({"kind":"to_geometry","value":{"target":{}}});
        let origin = json!({"kind":"at_origin"});
        let amount = json!({"kind":"amount","value":{"kind":"literal","value":4.0}});
        let stated = json!({"kind":"length","value":{"kind":"literal","value":1.5}});
        for (start, end, option, side) in [
            (&origin, &object, "f3d:Side1Offset", Some("side")),
            (&amount, &object, "f3d:Side1Offset", Some("first")),
            (&amount, &object, "f3d:Side2Offset", None),
            (&object, &amount, "f3d:Side2Offset", Some("second")),
            (&object, &amount, "f3d:Side1Offset", None),
            (&object, &object, "f3d:Side2Offset", Some("second")),
        ] {
            let row = marked(start, end, option, stated.clone()).unwrap();
            for name in ["side", "first", "second"] {
                let termination = &row[name]["termination"];
                if side == Some(name) {
                    assert_eq!(
                        *termination,
                        json!({"kind":"to_face","face":{"kind":"historical"},"offset":1.5,
                            "offset_side":"unsettled"})
                    );
                } else {
                    assert!(termination.get("offset_side").is_none(), "{row}");
                }
            }
        }
    }

    #[test]
    fn a_stated_or_zero_offset_is_not_marked_and_an_unread_one_is_refused() {
        let object = json!({"kind":"to_geometry","value":{"target":{}}});
        let origin = json!({"kind":"at_origin"});
        let option = "f3d:Side1Offset";
        let length = |value: f64| json!({"kind":"length","value":{"kind":"literal","value":value}});
        for (end, stated) in [
            (limit("distance", 2.0), length(1.5)),
            (object.clone(), length(0.0)),
        ] {
            let row = marked(&origin, &end, option, stated).unwrap();
            assert!(row["side"]["termination"].get("offset_side").is_none());
        }
        let reason = marked(&origin, &object, option, json!({"kind":"text"})).unwrap_err();
        assert!(reason.contains(option), "{reason}");
    }
}

#[cfg(test)]
mod rule_tests {
    use super::*;

    fn surface(z: u32) -> Value {
        json!({"kind":"plane","origin":{"x":0,"y":0,"z":z},"normal":{"x":0,"y":0,"z":1}})
    }

    // Two bodies in the input state: faces `a-low` and `a-top`, and `b-top`.
    fn states() -> Vec<Value> {
        vec![json!({"id":"input","input_of":"f","bodies":["a","b"],
            "faces":["a-low","a-top","b-top"],
            "face_geometry":[{"face":"a-low","surface":surface(1)},
                {"face":"a-top","surface":surface(2)},{"face":"b-top","surface":surface(3)}]})]
    }

    fn resolved(face: &str) -> Value {
        json!({"target":{"kind":"native"},"resolved":[{"kind":"face","value":face}]})
    }

    fn rule(value: Value) -> Result<Value, String> {
        let selection = json!({"at":{"kind":"input"},"picks":{"kind":"rule","value":value}});
        input_faces(&selection, "f", &states())
    }

    #[test]
    fn a_stated_rule_result_reads_faces_of_the_input_state() {
        for (pick, face) in [
            // A face of the profile's own body, and one of another body.
            (resolved("a-top"), "a-top"),
            (resolved("b-top"), "b-top"),
            // A later cut divides the face: the final identity is not in the input state,
            // and the witness names the one face the input state holds.
            (
                json!({"target":{"kind":"native"},"witness":{"surface":surface(2)},
                    "resolved":[{"kind":"face","value":"a-top-divided"}]}),
                "a-top",
            ),
        ] {
            let row = rule(json!({"terms":[{"seeds":[{"target":{"kind":"native"}}]}],
                    "excluded":[],"resolved":[pick]}))
            .unwrap();
            assert_eq!(row["value"]["faces"], json!([face]));
        }
    }

    #[test]
    fn an_unproven_rule_is_refused_with_its_reason() {
        for (value, why) in [
            (json!({"terms":[],"excluded":[]}), "result is not stated"),
            (
                json!({"terms":[],"excluded":[{}],"resolved":[resolved("a-top")]}),
                "removes faces",
            ),
            (
                json!({"terms":[{"propagation":{"kind":"connected"}}],"excluded":[],
                    "resolved":[resolved("a-top")]}),
                "extends past its picks",
            ),
            (
                json!({"terms":[],"excluded":[],"resolved":[resolved("later")]}),
                "not a unique member of the input topology",
            ),
        ] {
            let reason = rule(value).unwrap_err();
            assert!(reason.contains(why), "{reason}");
        }
        let mut shared = states();
        shared[0]["face_geometry"][0]["surface"] = surface(2);
        let selection = json!({"at":{"kind":"input"},"picks":{"kind":"rule","value":{
            "terms":[],"excluded":[],"resolved":[
                {"target":{"kind":"native"},"witness":{"surface":surface(2)}}]}}});
        let reason = input_faces(&selection, "f", &shared).unwrap_err();
        assert!(reason.contains("more than one input face"), "{reason}");
    }
}
