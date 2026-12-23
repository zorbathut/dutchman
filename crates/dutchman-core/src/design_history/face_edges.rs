//! The edges a blend takes by naming a face: every edge that bounds the face on the shape
//! before the step.

use serde_json::Value;

use super::json::{kind, payload, rows, text};

/// A rule selection that takes the edges of faces, beside the edges it lists itself.
pub(super) struct FaceRule<'a> {
    /// The same selection with only its listed edges; `None` where it lists none.
    pub(super) listed: Option<Value>,
    pub(super) faces: Vec<&'a Value>,
}

fn of_edges(term: &Value) -> bool {
    term.pointer("/rule/kind").and_then(Value::as_str) == Some("of")
        && term.pointer("/rule/value/kind").and_then(Value::as_str) == Some("edge")
}

/// `None` unless the selection is a rule with no stated result that takes the edges of faces.
pub(super) fn face_rule(selection: &Value) -> Option<Result<FaceRule<'_>, String>> {
    if selection.pointer("/picks/kind").and_then(Value::as_str) != Some("rule")
        || selection
            .pointer("/picks/value/resolved")
            .and_then(Value::as_array)
            .is_some_and(|picks| !picks.is_empty())
    {
        return None;
    }
    let terms = selection.pointer("/picks/value/terms")?.as_array()?;
    terms
        .iter()
        .any(of_edges)
        .then(|| read_face_rule(selection, terms))
}

fn read_face_rule<'a>(selection: &'a Value, terms: &'a [Value]) -> Result<FaceRule<'a>, String> {
    const EMPTY: &str = "its input edge selection is empty or exceeds the blend limit";
    if terms.len() > 256 {
        return Err(EMPTY.to_owned());
    }
    if selection
        .pointer("/picks/value/excluded")
        .and_then(Value::as_array)
        .is_some_and(|excluded| !excluded.is_empty())
    {
        return Err("its edge selection removes edges by a rule whose result is not stated, which is not supported yet".to_owned());
    }
    let propagation = terms.first().and_then(|term| term.get("propagation"));
    let mut listed = Vec::new();
    let mut faces = Vec::new();
    for term in terms {
        if term.get("propagation") != propagation {
            return Err("its edge selection extends its listed edges and the edges of its faces differently, which is not supported yet".to_owned());
        }
        if of_edges(term) {
            faces.extend(term.get("seeds").and_then(Value::as_array).ok_or(EMPTY)?);
        } else {
            listed.push(term.clone());
        }
    }
    super::ops::extends_as_a_blend(propagation)?;
    if faces.is_empty() || faces.len() > 256 {
        return Err(EMPTY.to_owned());
    }
    let listed = (!listed.is_empty()).then(|| {
        let mut selection = selection.clone();
        if let Some(terms) = selection.pointer_mut("/picks/value/terms") {
            *terms = Value::Array(listed);
        }
        selection
    });
    Ok(FaceRule { listed, faces })
}

/// What a refusal calls a face pick.
fn label(pick: &Value) -> &str {
    pick.pointer("/native/value/value")
        .and_then(Value::as_str)
        .or_else(|| pick.pointer("/target/value").and_then(Value::as_str))
        .unwrap_or("without a name")
}

/// The faces of `state` that a face pick names: by its resolved ids, or else by the names the
/// state holds for its faces.
pub(super) fn picked_faces<'a>(pick: &Value, state: &'a Value) -> Result<Vec<&'a str>, String> {
    let name = label(pick);
    let missing = || format!("the stored shape before this step does not hold the face {name}");
    if ["context", "domain"]
        .iter()
        .any(|key| pick.get(*key).is_some_and(|v| !v.is_null()))
    {
        return Err(format!(
            "its pick of the face {name} takes only a part of it, which is not supported yet"
        ));
    }
    let mut ids: Vec<&str> = Vec::new();
    let resolved: Vec<&Value> = rows(pick, "resolved").collect();
    if resolved.is_empty() {
        let target = pick.get("target").ok_or_else(missing)?;
        let native = pick.get("native").filter(|native| !native.is_null());
        for row in rows(state, "entity_names") {
            if row.pointer("/entity/kind").and_then(Value::as_str) != Some("face") {
                continue;
            }
            let Some(id) = row.pointer("/entity/value").and_then(Value::as_str) else {
                continue;
            };
            let named = match kind(target) {
                Some("face") => payload(target).as_str() == Some(id),
                Some("entity") => row.get("name") == Some(payload(target)),
                Some("native") => native.is_some() && row.get("native") == native,
                _ => false,
            };
            if named && !ids.contains(&id) {
                ids.push(id);
            }
        }
        if ids.len() > 1 {
            return Err(format!(
                "the stored shape before this step holds more than one face named {name}"
            ));
        }
        if ids.is_empty() && kind(target) == Some("face") {
            ids.extend(
                rows(state, "faces")
                    .filter_map(Value::as_str)
                    .filter(|id| payload(target).as_str() == Some(*id)),
            );
        }
    } else {
        for row in resolved {
            if kind(row) != Some("face") {
                return Err(format!("its pick of the face {name} resolves to no face"));
            }
            let id = payload(row).as_str();
            let held = rows(state, "faces")
                .chain(rows(state, "unsampled_faces").filter_map(|face| face.get("face")))
                .filter_map(Value::as_str)
                .find(|face| Some(*face) == id)
                .ok_or_else(missing)?;
            ids.push(held);
        }
    }
    if ids.is_empty() {
        return Err(missing());
    }
    for id in &ids {
        if !rows(state, "faces").any(|face| face.as_str() == Some(*id)) {
            return Err(format!(
                "the stored shape before this step holds the face {name} without its whole boundary"
            ));
        }
    }
    Ok(ids)
}

/// The edges around `face` that the source rounds: those where it meets another face at an
/// angle. A seam, which the face borders twice, and an edge the two faces run across smoothly
/// are left out. An edge in `taken` is in the blend already and needs no proof.
pub(super) fn boundary<'a>(
    face: &str,
    pick: &Value,
    state: &'a Value,
    taken: &[String],
) -> Result<Vec<&'a str>, String> {
    let name = label(pick);
    let open = || {
        format!(
            "the stored shape before this step holds the face {name} without its whole boundary"
        )
    };
    let unknown = || {
        format!("its edge selection takes the edges of the face {name}, and the stored shape does not show whether the face is tangent to its neighbor across one of them, where the source rounds nothing")
    };
    let surface = |face: &str| {
        rows(state, "face_geometry")
            .chain(rows(state, "unsampled_faces"))
            .find(|row| text(row, "face") == Some(face))
            .and_then(|row| row.get("surface"))
    };
    let mut bounds = false;
    let mut edges = Vec::new();
    for sample in rows(state, "edge_geometry") {
        let beside: Vec<&str> = rows(sample, "faces").filter_map(Value::as_str).collect();
        let times = beside.iter().filter(|other| **other == face).count();
        if times == 0 {
            continue;
        }
        bounds = true;
        if times > 1 {
            continue;
        }
        let edge = text(sample, "edge")
            .filter(|edge| rows(state, "edges").any(|member| member.as_str() == Some(*edge)))
            .ok_or_else(open)?;
        if !taken.iter().any(|known| known.as_str() == edge) {
            let [first, second] = beside.as_slice() else {
                return Err(format!(
                    "an edge of the face {name} does not lie between two faces, which is not supported yet"
                ));
            };
            let smooth = surface(first)
                .zip(surface(second))
                .and_then(|(first, second)| tangent_along(sample, first, second))
                .ok_or_else(unknown)?;
            if smooth {
                continue;
            }
        }
        edges.push(edge);
    }
    if !bounds {
        return Err(open());
    }
    Ok(edges)
}

/// How far (mm) a sampled point may lie from a surface it is on.
const ON: f64 = 1e-4;
/// The sine of the angle between two faces below which they are tangent, and above which they
/// meet at an edge. Between the two, neither is proven.
const SMOOTH: f64 = 1e-5;
const SHARP: f64 = 1e-3;

/// Whether two surfaces are tangent along a sampled edge. `None` where that is not proven: a
/// surface that is not read, a point that is not on both, or points that differ.
fn tangent_along(sample: &Value, first: &Value, second: &Value) -> Option<bool> {
    let at = |key: &str| {
        let point = vector(sample, key)?;
        let n = normal(first, point)?;
        let m = normal(second, point)?;
        let sine = length(cross(n, m));
        if sine <= SMOOTH {
            Some(Some(true))
        } else if sine >= SHARP {
            Some(Some(false))
        } else {
            Some(None)
        }
    };
    let inside = at("interior")??;
    // An end can be a point with no normal, such as the tip of a cone.
    ["start", "end"]
        .into_iter()
        .filter_map(at)
        .all(|end| end == Some(inside))
        .then_some(inside)
}

/// A unit normal of `surface` at `point`, on either side. `None` off the surface.
fn normal(surface: &Value, point: [f64; 3]) -> Option<[f64; 3]> {
    let number = |key: &str| surface.get(key).and_then(Value::as_f64);
    let on = |a: f64, b: f64| (a - b).abs() <= ON;
    match kind(surface)? {
        "plane" => {
            let normal = unit(vector(surface, "normal")?)?;
            let from = sub(point, vector(surface, "origin")?);
            on(dot(from, normal), 0.0).then_some(normal)
        }
        "sphere" => {
            let from = sub(point, vector(surface, "center")?);
            on(length(from), number("radius")?.abs()).then(|| unit(from))?
        }
        "cylinder" => {
            let axis = unit(vector(surface, "axis")?)?;
            let from = sub(point, vector(surface, "origin")?);
            let out = sub(from, scale(axis, dot(from, axis)));
            on(length(out), number("radius")?.abs()).then(|| unit(out))?
        }
        "cone" => {
            if number("ratio").is_some_and(|ratio| (ratio - 1.0).abs() > 1e-9) {
                return None;
            }
            let axis = unit(vector(surface, "axis")?)?;
            let from = sub(point, vector(surface, "origin")?);
            let height = dot(from, axis);
            let out = sub(from, scale(axis, height));
            let angle = number("half_angle")?;
            // Past the tip the section's radius is negative and the outward direction turns.
            let radius = number("radius")? + height * angle.tan();
            if !on(length(out), radius.abs()) {
                return None;
            }
            let out = scale(unit(out)?, radius.signum());
            unit(sub(scale(out, angle.cos()), scale(axis, angle.sin())))
        }
        "torus" => {
            let axis = unit(vector(surface, "axis")?)?;
            let center = vector(surface, "center")?;
            let from = sub(point, center);
            let out = unit(sub(from, scale(axis, dot(from, axis))))?;
            let major = number("major_radius")?;
            let minor = number("minor_radius")?.abs();
            let mut found = [major, -major].into_iter().filter_map(|major| {
                let from = sub(from, scale(out, major));
                on(length(from), minor).then(|| unit(from))?
            });
            found.next().filter(|_| found.next().is_none())
        }
        _ => None,
    }
}

fn vector(row: &Value, key: &str) -> Option<[f64; 3]> {
    let row = row.get(key)?;
    let at = |axis: &str| row.get(axis)?.as_f64().filter(|v| v.is_finite());
    Some([at("x")?, at("y")?, at("z")?])
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn scale(a: [f64; 3], by: f64) -> [f64; 3] {
    a.map(|v| v * by)
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn length(a: [f64; 3]) -> f64 {
    dot(a, a).sqrt()
}

fn unit(a: [f64; 3]) -> Option<[f64; 3]> {
    let length = length(a);
    (length > 1e-9).then(|| scale(a, 1.0 / length))
}
