//! Picked edges and faces, each with how it is known.

use serde_json::{json, Map, Value};

use super::super::json::{kind, payload, rows, text};
use super::super::ops;
use super::geometry::{self, cross, dot, field3, P3};
use super::Source;

/// The most straight steps a curved edge is cut into to find a point inside a flat face.
const STEPS: u32 = 32;

/// The stored shape just before `step`, as the projection sampled it.
pub(super) fn state_before<'a>(source: &Source<'a>, step: &str) -> Option<&'a Value> {
    let plan = source.plan;
    plan.input_topologies
        .iter()
        .find(|state| text(state, "input_of") == Some(step) && state.get("selection_at").is_none())
}

fn unknown(of: &str, reason: &str) -> Value {
    json!({"of": of, "known": "no", "reason": reason})
}

/// The edges a fillet or chamfer set picks, and whether the source runs the blend on along
/// tangent edges. A pick that finds no edge of the stored shape keeps what it says itself.
pub(super) fn blend_edges(
    source: &Source<'_>,
    step: &str,
    selection: &Value,
) -> (Vec<Value>, bool) {
    let spreads = selection.pointer("/picks/kind").and_then(Value::as_str) == Some("rule")
        && selection
            .pointer("/picks/value/resolved")
            .and_then(Value::as_array)
            .is_none_or(Vec::is_empty)
        && rows(
            selection.pointer("/picks/value").unwrap_or(&Value::Null),
            "terms",
        )
        .any(|term| term.pointer("/propagation/kind").and_then(Value::as_str) == Some("connected"));
    if super::super::face_edges::face_rule(selection).is_some() {
        return (face_rule_edges(source, step, selection), spreads);
    }
    let picks = match ops::blend_picks(selection) {
        Ok(picks) => picks,
        Err(reason) => return (vec![unknown("edge", &reason)], spreads),
    };
    let pinned = selection.pointer("/at/kind").and_then(Value::as_str) == Some("pinned");
    let mut states = source.plan.input_topologies.iter().filter(|state| {
        text(state, "input_of") == Some(step)
            && if pinned {
                state.get("selection_at") == selection.get("at")
            } else {
                state.get("selection_at").is_none()
            }
    });
    // Two states for one selection prove nothing about which the source meant.
    let state = states
        .next()
        .filter(|_| states.next().is_none())
        .map(|state| source.plan.whole(state));
    let state = state.as_deref();
    let mut edges: Vec<Value> = Vec::new();
    for pick in picks {
        let edge = {
            let found = state
                .ok_or_else(|| "the file stores no shape from before this step".to_owned())
                .and_then(|state| {
                    let members = state
                        .get("edges")
                        .and_then(Value::as_array)
                        .ok_or("the stored shape lists no edges")?;
                    let id = ops::resolve_blend_edge(pick, state, members)?;
                    stored_edge(source, step, state, id, pinned)
                        .ok_or_else(|| "the stored edge has no readable curve".to_owned())
                });
            match found {
                Ok(edge) => edge,
                Err(reason) => described(pick, &reason),
            }
        };
        // Two picks can name one edge. Edges that aren't known stay apart: they may differ.
        let again = text(&edge, "known") == Some("stored") && edges.contains(&edge);
        if !again {
            edges.push(edge);
        }
    }
    (edges, spreads)
}

/// The edges of a selection that takes the edges of faces, as the projection finds them.
fn face_rule_edges(source: &Source<'_>, step: &str, selection: &Value) -> Vec<Value> {
    let found = ops::blend_edges(selection, step, &source.plan.whole_inputs(step));
    let found = match found {
        Ok(found) => found,
        Err(reason) => return vec![unknown("edge", &reason)],
    };
    of_row(source, step, &found, "edge")
}

/// What a pick says about itself: the line or circle the edge lies on, its ends, and a point.
fn described(pick: &Value, reason: &str) -> Value {
    let mut out = unknown("edge", reason);
    let Some(fields) = out.as_object_mut() else {
        return out;
    };
    let Some(witness) = pick.get("witness").filter(|w| w.is_object()) else {
        return out;
    };
    let mut edge = Map::new();
    if let Some([curve]) = witness
        .get("curves")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
    {
        edge.insert("curve".into(), geometry::curve(curve));
    }
    if let Some([start, end]) = witness
        .get("endpoints")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
    {
        if let (Some(start), Some(end)) = (
            super::super::json::vector(start),
            super::super::json::vector(end),
        ) {
            edge.insert("start".into(), json!(start));
            edge.insert("end".into(), json!(end));
        }
    }
    if let Some(point) = field3(witness, "point") {
        edge.insert("middle".into(), json!(point));
    }
    if !edge.is_empty() {
        fields.insert("known".into(), json!("described"));
        fields.insert("edge".into(), Value::Object(edge));
    }
    out
}

/// An edge of a stored shape.
fn stored_edge(
    source: &Source<'_>,
    step: &str,
    state: &Value,
    id: &str,
    pinned: bool,
) -> Option<Value> {
    let sample = rows(state, "edge_geometry").find(|row| text(row, "edge") == Some(id))?;
    let mut start = field3(sample, "start")?;
    let mut end = field3(sample, "end")?;
    let mut direction = field3(sample, "tangent")?;
    let carrier = sample
        .get("carrier")
        .filter(|_| text(sample, "curve_kind") != Some("line"));
    let (curve, from, to) = match carrier {
        Some(carrier) => {
            let curve = geometry::curve(carrier.get("curve")?);
            let [from, to] = carrier.get("range")?.as_array()?.as_slice() else {
                return None;
            };
            let (from, to) = (from.as_f64()?, to.as_f64()?);
            // The stored edge may run against its curve. Here an edge always starts at `from`.
            if let (Some(first), Some(last)) = (
                geometry::curve_point(&curve, from),
                geometry::curve_point(&curve, to),
            ) {
                let apart = |a: P3, b: P3| {
                    let between = geometry::along(a, b, -1.0);
                    dot(between, between)
                };
                if apart(first, end) + apart(last, start) < apart(first, start) + apart(last, end) {
                    std::mem::swap(&mut start, &mut end);
                }
            }
            let middle = (from + to) / 2.0;
            let step = (to - from) * 1e-3;
            if let (Some(before), Some(after)) = (
                geometry::curve_point(&curve, middle - step),
                geometry::curve_point(&curve, middle + step),
            ) {
                if dot(geometry::along(after, before, -1.0), direction) < 0.0 {
                    direction = geometry::along([0.0; 3], direction, -1.0);
                }
            }
            (curve, from, to)
        }
        // A straight edge is its two ends, as a line in a sketch is.
        None => {
            if dot(geometry::along(end, start, -1.0), direction) < 0.0 {
                direction = geometry::along([0.0; 3], direction, -1.0);
            }
            (
                json!({"kind": "line", "start": start, "end": end}),
                0.0,
                1.0,
            )
        }
    };
    let mut edge = json!({"start": start, "end": end, "middle": field3(sample, "interior")?,
        "direction": direction, "curve": curve, "from": from, "to": to});
    let fields = edge.as_object_mut()?;
    let beside: Vec<Value> = rows(sample, "faces")
        .filter_map(Value::as_str)
        .filter_map(|face| face_row(source, step, state, face, pinned))
        .collect();
    fields.insert("faces".into(), json!(beside));
    Some(json!({"of": "edge", "known": "stored", "id": id, "edge": edge}))
}

/// A face of a stored shape: its surface, its body, and a point on it.
fn face_row(
    source: &Source<'_>,
    step: &str,
    state: &Value,
    id: &str,
    pinned: bool,
) -> Option<Value> {
    let row = rows(state, "face_geometry").find(|row| text(row, "face") == Some(id))?;
    let body = rows(state, "face_owners")
        .find(|row| text(row, "face") == Some(id))
        .and_then(|row| text(row, "body"));
    // The projection states surfaces in their body's own frame but edges in the model's. The two
    // are one frame only when the body is not moved.
    let apart = if pinned {
        Some("a body of an earlier shape")
    } else {
        (!(source.unmoved)(step, body?)).then_some("a moved body")
    };
    if let Some(why) = apart {
        return Some(json!({"id": id, "body": body,
            "surface": {"kind": "unread", "source_kind": why}}));
    }
    let reversed = row.get("reversed").and_then(Value::as_bool)?;
    let surface = geometry::surface(row.get("surface")?, reversed);
    let mut out = json!({"id": id, "body": body, "surface": surface});
    let edges: Vec<&Value> = rows(state, "edge_geometry")
        .filter(|sample| rows(sample, "faces").any(|face| face.as_str() == Some(id)))
        .collect();
    let inside = (text(&surface, "kind") == Some("plane"))
        .then(|| inside_flat(&surface, &edges))
        .flatten();
    let (point, place) = match inside {
        Some(point) => (Some(point), "inside"),
        None => (
            edges.first().and_then(|sample| field3(sample, "interior")),
            "border",
        ),
    };
    if let (Some(point), Some(fields)) = (point, out.as_object_mut()) {
        fields.insert("point".into(), json!(point));
        fields.insert("point_on".into(), json!(place));
    }
    Some(out)
}

/// A point inside a flat face: the middle of the widest stretch of the face on one of a few
/// straight cuts across it. `None` when an edge cannot be followed.
fn inside_flat(surface: &Value, edges: &[&Value]) -> Option<P3> {
    let origin = field3(surface, "origin")?;
    let normal = field3(surface, "normal")?;
    let [nx, ny, nz] = normal.map(f64::abs);
    let helper = if nx <= ny && nx <= nz {
        [1.0, 0.0, 0.0]
    } else if ny <= nz {
        [0.0, 1.0, 0.0]
    } else {
        [0.0, 0.0, 1.0]
    };
    let x = cross(helper, normal);
    let length = dot(x, x).sqrt();
    if !length.is_finite() || length <= 1e-9 {
        return None;
    }
    let x = x.map(|n| n / length);
    let y = cross(normal, x);
    let flat = |p: P3| {
        let from = geometry::along(p, origin, -1.0);
        [dot(from, x), dot(from, y)]
    };
    let mut segments = Vec::new();
    for sample in edges {
        let mut points = Vec::new();
        match sample.get("carrier") {
            Some(carrier) if text(sample, "curve_kind").is_some_and(|shape| shape != "line") => {
                let curve = geometry::curve(carrier.get("curve")?);
                let [from, to] = carrier.get("range")?.as_array()?.as_slice() else {
                    return None;
                };
                let (from, to) = (from.as_f64()?, to.as_f64()?);
                for step in 0..=STEPS {
                    let part = f64::from(step) / f64::from(STEPS);
                    points.push(flat(geometry::curve_point(
                        &curve,
                        from + (to - from) * part,
                    )?));
                }
            }
            _ => points.extend([flat(field3(sample, "start")?), flat(field3(sample, "end")?)]),
        }
        segments.extend(
            points
                .iter()
                .copied()
                .zip(points.iter().copied().skip(1))
                .collect::<Vec<_>>(),
        );
    }
    let heights = || segments.iter().flat_map(|([_, a], [_, b])| [*a, *b]);
    let low = heights().fold(f64::INFINITY, f64::min);
    let high = heights().fold(f64::NEG_INFINITY, f64::max);
    if !(high - low).is_finite() || high - low <= 1e-9 {
        return None;
    }
    let mut best: Option<(f64, [f64; 2])> = None;
    // Uneven parts, so a cut rarely runs through a corner.
    for part in [0.4871, 0.2713, 0.7319, 0.1137, 0.8923] {
        let cut = low + (high - low) * part;
        let mut hits: Vec<f64> = segments
            .iter()
            .filter(|([_, a], [_, b])| (*a <= cut) != (*b <= cut))
            .map(|([ax, ay], [bx, by])| ax + (bx - ax) * (cut - ay) / (by - ay))
            .collect();
        hits.sort_by(f64::total_cmp);
        if !hits.len().is_multiple_of(2) {
            continue;
        }
        for [a, b] in hits.as_chunks::<2>().0 {
            if best.is_none_or(|(width, _)| b - a > width) {
                best = Some((b - a, [(a + b) / 2.0, cut]));
            }
        }
    }
    let (width, [u, v]) = best?;
    (width > 1e-6).then(|| geometry::along(geometry::along(origin, x, u), y, v))
}

/// The faces or edges a projected row picks.
pub(super) fn of_row(source: &Source<'_>, step: &str, selection: &Value, of: &str) -> Vec<Value> {
    let value = payload(selection);
    match kind(selection) {
        Some("historical") => {
            let state = text(value, "state");
            let Some(state) = source
                .plan
                .input_topologies
                .iter()
                .find(|row| text(row, "id") == state && state.is_some())
            else {
                return vec![unknown(of, "the shape it was picked on is not stored")];
            };
            let state = source.plan.whole(state);
            let state: &Value = &state;
            let pinned = state.get("selection_at").is_some();
            let key = if of == "edge" { "edges" } else { "faces" };
            rows(value, key)
                .filter_map(Value::as_str)
                .map(|id| {
                    let found = if of == "edge" {
                        stored_edge(source, step, state, id, pinned)
                    } else {
                        face_row(source, step, state, id, pinned).map(
                            |face| json!({"of": "face", "known": "stored", "id": id, "face": face}),
                        )
                    };
                    found.unwrap_or_else(|| {
                        let mut out =
                            unknown(of, "the stored shape holds no readable geometry for it");
                        if let Some(fields) = out.as_object_mut() {
                            fields.insert("id".into(), json!(id));
                        }
                        out
                    })
                })
                .collect()
        }
        // Faces named by id alone: known when the shape before this step holds that very face, and
        // otherwise only a face of the final shape.
        Some("faces") => {
            let before = state_before(source, step)
                .filter(|_| of == "face")
                .map(|state| source.plan.whole(state));
            value
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(|id| {
                    let stored = before
                        .as_deref()
                        .and_then(|state| face_row(source, step, state, id, false));
                    if let Some(face) = stored {
                        return json!({"of": "face", "known": "stored", "id": id, "face": face});
                    }
                    json!({"of": of, "known": "no", "id": id,
                        "reason": "the file names it on the final shape, not on the shape before this step"})
                })
                .collect()
        }
        _ => vec![unknown(of, "the file's pick is not readable yet")],
    }
}
