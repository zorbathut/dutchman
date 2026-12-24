//! Datum features for the history projection. Stored resolved values are authoritative; this
//! is not a construction solver. Unmodified principal-plane picks also state a placement.
use std::collections::BTreeSet;

use serde_json::{json, Value};

use super::json::{kind, payload};

const MAX_VALUES: usize = 100_000;

const PLANE_METHOD: &str = "solidedge:plane-construction-kind";

/// How a reference plane was made: its method, the object that selects the method, and
/// the objects it was made from. They identify source records only; the stored position
/// of the plane is complete without them.
const PLANE_CONSTRUCTION_KEYS: [&str; 5] = [
    PLANE_METHOD,
    "solidedge:plane-construction-selector-object",
    "solidedge:plane-first-parent-object",
    "solidedge:plane-second-parent-object",
    "solidedge:plane-third-parent-object",
];

/// Whether the datum is a plane whose own record states an origin and a normal.
fn has_stated_plane(datum: &Value) -> bool {
    datum.pointer("/element/kind").and_then(Value::as_str) == Some("plane")
        && ["origin", "normal"].iter().all(|field| {
            datum
                .pointer("/element/value/resolved")
                .and_then(|resolved| resolved.get(field))
                .is_some_and(|value| !value.is_null())
        })
}

/// Whether a datum operation keeps records of its construction that the written fixed
/// plane does not follow.
pub(super) fn fixes_a_constructed_plane(operation: &Value) -> bool {
    let datum = payload(operation);
    has_stated_plane(datum)
        && datum
            .get("native_options")
            .and_then(Value::as_object)
            .is_some_and(|options| {
                PLANE_CONSTRUCTION_KEYS
                    .iter()
                    .any(|key| options.contains_key(*key))
            })
}

struct Datum {
    element: String,
    resolved: Vec<Value>,
}

/// Reads one datum's typed operation and its fully stated result placement.
fn row(feature: &Value) -> Result<Datum, String> {
    let operation = feature
        .pointer("/definition/operation")
        .ok_or("a datum operation is missing")?;
    bounded(feature)?;
    // SolidWorks marks reference members unread beside a stored plane: that stored frame is
    // reused only with no placement or driving feature to apply to it.
    if feature.get("unstated").is_some()
        && !(stored_member_plane(feature)
            && feature.get("placement").is_none()
            && feature.get("driven_by").is_none())
    {
        return Err("it states unread datum operands; not supported yet".into());
    }
    if feature.pointer("/definition/assembly").is_some() {
        return Err("it states assembly participants for the datum; not supported yet".into());
    }
    // Driver names the defining feature, not a transform or replacement operation.
    // Only a complete cached datum below can make that provenance irrelevant.
    let driven = feature.get("driven_by");
    if let Some(driver) = driven {
        serde_json::from_value::<cadmpeg_ir::design::feature::Driver>(driver.clone())
            .map_err(|_| "it states a driving feature that is not completely readable yet")?;
    }
    let datum = payload(operation);
    // A frame's native options name the records of its picks (`f3d:reference:N` record
    // indexes): provenance only, its placement is fully resolved.
    let frame = datum
        .get("element")
        .and_then(kind)
        .is_some_and(|name| name == "frame");
    if let Some(link) = datum.get("link") {
        if datum.pointer("/element/kind").and_then(Value::as_str) != Some("plane")
            || matches!(
                link.get("state").and_then(Value::as_str),
                Some("broken" | "out_of_date")
            )
        {
            return Err("datum link does not resolve to a current plane yet".into());
        }
    }
    let options = datum
        .get("native_options")
        .and_then(Value::as_object)
        .ok_or("datum native options are not completely readable")?;
    for (key, value) in options {
        // Creo record classes and parent references describe the source records, not
        // the construction's resolved geometry. Fusion frame picks are likewise provenance.
        let provenance = matches!(
            key.as_str(),
            "creo:row_classes" | "creo:parents" | "creo:parent_feature_ids" | "creo:schema_class"
        ) || (frame
            && key.starts_with("f3d:reference:")
            && value.get("kind").and_then(Value::as_str) == Some("integer"));
        let plane_link = datum.get("link").is_some()
            && key == "fcstd:TraceSupport"
            && value == &json!({"kind":"bool","value":{"kind":"literal","value":false}});
        let inventor_display = matches!(
            key.as_str(),
            "inventor:origin_folder" | "inventor:work_item_shown"
        ) && (value
            == &json!({"kind":"bool","value":{"kind":"literal","value":true}})
            || value == &json!({"kind":"bool","value":{"kind":"literal","value":false}}));
        let plane_record = PLANE_CONSTRUCTION_KEYS.contains(&key.as_str())
            && has_stated_plane(datum)
            && (key == PLANE_METHOD
                || (value.get("kind").and_then(Value::as_str) == Some("integer")
                    && value.pointer("/value/kind").and_then(Value::as_str) == Some("literal")
                    && value
                        .pointer("/value/value")
                        .is_some_and(|id| id.is_u64() || id.is_i64())));
        if !provenance && !plane_link && !inventor_display && !plane_record {
            return Err(format!("datum native option {key} is not supported yet"));
        }
    }
    let typed: cadmpeg_ir::design::ops::datum::Datum =
        serde_json::from_value(payload(operation).clone()).map_err(|error| {
            if datum.get("link").is_some() {
                "datum link is not supported yet".to_owned()
            } else {
                format!("the datum is not completely readable: {error}")
            }
        })?;
    let _ = typed;
    let element = datum.get("element").ok_or("a datum element is missing")?;
    let name = kind(element).ok_or("a datum kind is missing")?;
    let constructions: Vec<&Value> = if name == "points" {
        payload(element)
            .as_array()
            .filter(|v| !v.is_empty())
            .ok_or("its datum points are not resolved")?
            .iter()
            .collect()
    } else {
        vec![payload(element)]
    };
    let mut resolved = Vec::new();
    for construction in constructions {
        if construction
            .get("resolved_in")
            .and_then(Value::as_object)
            .is_none_or(|v| !v.is_empty())
        {
            return Err("datum configurations are not supported yet".into());
        }
        if driven.is_some() && construction.get("resolved").is_none_or(Value::is_null) {
            return Err(
                "it states a driving feature without a resolved datum; not supported yet".into(),
            );
        }
        resolved.push(
            construction
                .get("resolved")
                .filter(|v| !v.is_null())
                .cloned()
                .or_else(|| match name {
                    "plane" => stored_plane(construction)
                        .or_else(|| principal_frame(construction))
                        .or_else(|| super::plane::resolve(construction)),
                    "points" => principal_origin(construction),
                    _ => None,
                })
                .ok_or_else(|| {
                    match name {
                        "points" => "its datum point is not resolved",
                        "axis" => "its datum axis is not resolved",
                        _ => super::plane::unresolved_reason(construction),
                    }
                    .to_owned()
                })?,
        );
    }
    if let Some(placement) = feature.get("placement") {
        apply_placement(placement, name, &mut resolved)?;
    }
    Ok(Datum {
        element: name.to_owned(),
        resolved,
    })
}

/// Feature::placement acts after the operation. Construction::resolved already
/// includes its own `after` steps: never replay those steps on the cached frame.
fn apply_placement(placement: &Value, name: &str, values: &mut [Value]) -> Result<(), String> {
    const REASON: &str = "it states a placement of its datum result without a complete finite frame; not supported yet";
    let _: cadmpeg_ir::design::construction::Construction<
        cadmpeg_ir::design::construction::kinds::Frame,
    > = serde_json::from_value(placement.clone()).map_err(|_| REASON)?;
    if placement
        .get("resolved_in")
        .and_then(Value::as_object)
        .is_none_or(|v| !v.is_empty())
    {
        return Err(REASON.into());
    }
    let frame = placement.get("resolved").ok_or(REASON)?;
    let read = |key| super::json::vector(frame.get(key)?);
    let origin = read("origin").ok_or(REASON)?;
    let x = read("x_axis").ok_or(REASON)?;
    let y = read("y_axis").ok_or(REASON)?;
    let z = read("z_axis").ok_or(REASON)?;
    let dot = |a: [f64; 3], b: [f64; 3]| a.into_iter().zip(b).map(|(a, b)| a * b).sum::<f64>();
    let [a, b, c] = x;
    let [d, e, f] = y;
    let cross = [b * f - c * e, c * d - a * f, a * e - b * d];
    if !origin
        .into_iter()
        .chain(x)
        .chain(y)
        .chain(z)
        .all(f64::is_finite)
        || [x, y, z]
            .into_iter()
            .any(|v| (dot(v, v) - 1.0).abs() > 1e-9)
        || dot(x, y).abs() > 1e-9
        || dot(y, z).abs() > 1e-9
        || dot(z, x).abs() > 1e-9
        || dot(cross, z) < 1.0 - 1e-9
    {
        return Err(REASON.into());
    }
    let transform = |value: &Value, position: bool| -> Result<Value, String> {
        let [a, b, c] = super::json::vector(value).ok_or(REASON)?;
        let mut out = if position { origin } else { [0.0; 3] };
        for (((out, x), y), z) in out.iter_mut().zip(x).zip(y).zip(z) {
            *out += a * x + b * y + c * z;
        }
        if !out.into_iter().all(f64::is_finite) {
            return Err(REASON.into());
        }
        Ok(super::json::xyz(out))
    };
    for value in values {
        if name == "points" {
            *value = transform(value, true)?;
        } else {
            let keys: &[&str] = match name {
                "plane" => &["origin", "normal", "x_axis"],
                "axis" => &["origin", "direction"],
                "frame" => &["origin", "x_axis", "y_axis", "z_axis"],
                _ => return Err(REASON.into()),
            };
            let object = value.as_object_mut().ok_or(REASON)?;
            for key in keys {
                let transformed = transform(object.get(*key).ok_or(REASON)?, *key == "origin")?;
                object.insert((*key).into(), transformed);
            }
        }
    }
    Ok(())
}

/// SolidWorks marks native reference members as unread even when the offset
/// plane's placement is stored. Reuse only that placement, never solve a marked
/// construction or apply unread placement steps.
pub(super) fn stored_member_plane(feature: &Value) -> bool {
    if feature.get("unstated").and_then(Value::as_str) != Some("members")
        || feature
            .pointer("/definition/operation/value/element/kind")
            .and_then(Value::as_str)
            != Some("plane")
    {
        return false;
    }
    let Some(construction) = feature.pointer("/definition/operation/value/element/value") else {
        return false;
    };
    construction
        .get("after")
        .and_then(Value::as_array)
        .is_some_and(Vec::is_empty)
        && construction
            .get("resolved_in")
            .and_then(Value::as_object)
            .is_some_and(serde_json::Map::is_empty)
        && construction.get("resolved").is_some_and(|frame| {
            serde_json::from_value::<cadmpeg_ir::design::construction::PlaneValue>(frame.clone())
                .is_ok()
        })
}

/// A built plane is already resolved geometry, not a request to solve its
/// constraints. Only an unmodified whole-plane coincidence can reuse it.
fn stored_plane(construction: &Value) -> Option<Value> {
    if !construction.get("after")?.as_array()?.is_empty()
        || !construction.get("resolved_in")?.as_object()?.is_empty()
        || ["solution", "mode"]
            .iter()
            .any(|key| construction.get(key).is_some_and(|v| !v.is_null()))
    {
        return None;
    }
    let [input] = construction.get("inputs")?.as_array()?.as_slice() else {
        return None;
    };
    if input.get("role")? != &json!({"subject":"whole","relation":{"kind":"coincident"}})
        || ["value", "reversed"]
            .iter()
            .any(|key| input.get(key).is_some_and(|v| !v.is_null()))
    {
        return None;
    }
    let reference = input.get("reference")?;
    if kind(reference)? != "built" {
        return None;
    }
    let built = payload(reference);
    if kind(built)? != "plane" || !built.get("resolved_in")?.as_object()?.is_empty() {
        return None;
    }
    let plane = built.get("resolved")?.clone();
    let _: cadmpeg_ir::design::construction::PlaneValue =
        serde_json::from_value(plane.clone()).ok()?;
    Some(plane)
}

/// A single unmodified coincidence reference; extra constraints or placement steps
/// require a resolved value rather than a guessed construction result.
pub(super) fn coincident_target(construction: &Value) -> Option<&Value> {
    if !construction.get("after")?.as_array()?.is_empty()
        || !construction.get("resolved_in")?.as_object()?.is_empty()
        || ["solution", "mode"]
            .iter()
            .any(|key| construction.get(key).is_some_and(|v| !v.is_null()))
    {
        return None;
    }
    let [input] = construction.get("inputs")?.as_array()?.as_slice() else {
        return None;
    };
    if input.pointer("/role/subject")?.as_str()? != "whole"
        || input.pointer("/role/relation/kind")?.as_str()? != "coincident"
        || ["value", "reversed"]
            .iter()
            .any(|key| input.get(key).is_some_and(|v| !v.is_null()))
    {
        return None;
    }
    let reference = input.get("reference")?;
    if kind(reference)? != "picks" {
        return None;
    }
    let selection = payload(reference);
    if selection.pointer("/at/kind")?.as_str()? != "input"
        || selection.get("native").is_some_and(|v| !v.is_null())
    {
        return None;
    }
    let picks = selection.get("picks")?;
    if kind(picks)? != "named" {
        return None;
    }
    let [pick] = payload(picks).as_array()?.as_slice() else {
        return None;
    };
    if ["context", "native", "domain", "witness", "resolved"]
        .iter()
        .any(|key| pick.get(key).is_some_and(|v| !v.is_null()))
    {
        return None;
    }
    pick.get("target")
}

/// The built-in Origin is a point, not an unresolved plane. Its principal
/// reference states its position even when cadmpeg omits the resolved cache.
fn principal_origin(construction: &Value) -> Option<Value> {
    let target = coincident_target(construction)?;
    if kind(target)? != "principal" {
        return None;
    }
    let target = payload(target);
    if target.get("entity")?.as_str()? != "origin"
        || target.get("container").is_some_and(|v| !v.is_null())
    {
        return None;
    }
    Some(super::json::xyz([0.0; 3]))
}

/// Preserve the older SolidWorks principal datum frames, including their axis
/// directions: Front/XY, Top/XZ and Right/YZ in the design reader's vocabulary.
pub(super) fn principal_frame(construction: &Value) -> Option<Value> {
    let target = coincident_target(construction)?;
    if kind(target)? != "principal" {
        return None;
    }
    let target = payload(target);
    if target.get("container").is_some_and(|v| !v.is_null()) {
        return None;
    }
    let (normal, x) = match target.get("entity")?.as_str()? {
        "xy_plane" => ([0.0, -1.0, 0.0], [0.0, 0.0, -1.0]),
        "xz_plane" => ([0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
        "yz_plane" => ([1.0, 0.0, 0.0], [0.0, 0.0, -1.0]),
        _ => return None,
    };
    Some(json!({"origin": super::json::xyz([0.0; 3]),
        "normal": super::json::xyz(normal), "x_axis": super::json::xyz(x)}))
}

/// Resolve only an untransformed input plane that the design actually states.
/// Captured witnesses are usable only with a current preceding evaluation.
pub(super) fn project_in(feature: &Value, plan: &super::Plan) -> Result<Value, String> {
    bounded(feature)?;
    if feature.get("unstated").is_some() && !stored_member_plane(feature) {
        return project(feature);
    }
    let unlinked = json!({});
    let link = match feature.pointer("/definition/operation/value/link") {
        Some(link) => link,
        None => {
            if project(feature).is_ok() {
                return project(feature);
            }
            let target = feature
                .pointer("/definition/operation/value/element/value")
                .and_then(coincident_target);
            if feature
                .pointer("/definition/operation/value/element/kind")
                .and_then(Value::as_str)
                != Some("plane")
                || target.and_then(kind) != Some("datum")
            {
                return project(feature);
            }
            &unlinked
        }
    };
    let _: cadmpeg_ir::design::ops::datum::Datum = serde_json::from_value(
        feature
            .pointer("/definition/operation/value")
            .cloned()
            .unwrap_or(Value::Null),
    )
    .map_err(|error| format!("the linked datum is not completely readable: {error}"))?;
    if feature
        .pointer("/definition/operation/value/element/value/resolved")
        .is_some_and(|value| !value.is_null())
    {
        return project(feature);
    }
    if link.get("transform").is_some() || link.get("scale").is_some() {
        return Err("the linked plane's transformed placement is not resolved yet".into());
    }
    let construction = feature.pointer("/definition/operation/value/element/value");
    let selection = link
        .get("source")
        .or_else(|| {
            let construction = construction?;
            coincident_target(construction)?;
            construction.pointer("/inputs/0/reference/value")
        })
        .ok_or("the linked plane source is not resolved yet")?;
    let picks = selection
        .pointer("/picks/value")
        .and_then(Value::as_array)
        .filter(|picks| picks.len() == 1)
        .ok_or("the linked plane source is not unique yet")?;
    let pick = picks.first().ok_or("the linked plane source is missing")?;
    if ["context", "domain"]
        .iter()
        .any(|key| pick.get(key).is_some())
    {
        return Err("the linked plane occurrence is not resolved yet".into());
    }
    let id = feature
        .get("id")
        .and_then(Value::as_str)
        .ok_or("the linked plane has no identity")?;
    let source_id = pick
        .pointer("/target/value/feature")
        .and_then(Value::as_str)
        .filter(|_| pick.pointer("/target/kind").and_then(Value::as_str) == Some("datum"));
    let input = selection.pointer("/at/kind").and_then(Value::as_str) == Some("input");
    let pinned_source = selection.pointer("/at/kind").and_then(Value::as_str) == Some("pinned")
        && selection.pointer("/at/value/kind").and_then(Value::as_str) == Some("after")
        && selection
            .pointer("/at/value/value/kind")
            .and_then(Value::as_str)
            == Some("feature")
        && source_id.is_some()
        && selection
            .pointer("/at/value/value/value")
            .and_then(Value::as_str)
            == source_id;
    if !input && !pinned_source {
        return Err("the linked plane is not resolved in its preceding state yet".into());
    }
    let mut plane = None;
    if let Some(source) = source_id.and_then(|source| plan.features.get(source)) {
        if source_id
            .and_then(|source| plan.positions.get(source))
            .zip(plan.positions.get(id))
            .is_some_and(|(before, current)| before < current)
        {
            if let Ok(projected) = project(source) {
                if projected.get("kind").and_then(Value::as_str) == Some("datum_plane") {
                    if let Some(frame) = projected.pointer("/value/frame") {
                        plane = Some(
                            json!({"origin":frame.get("origin"), "normal":frame.get("normal"),
                            "x_axis":frame.get("u_axis")}),
                        );
                    }
                }
            }
        }
    }
    if plane.is_none() && input && plan.datum_inputs.contains(id) {
        if let Some(frame) = pick.pointer("/witness/frame") {
            plane = Some(
                json!({"origin":frame.get("origin"),"normal":frame.get("z_axis"),"x_axis":frame.get("x_axis")}),
            );
        } else if let Some(surface) = pick.pointer("/witness/surface") {
            let value = surface;
            if kind(surface) == Some("plane") {
                plane = Some(
                    json!({"origin":value.get("origin"),"normal":value.get("normal"),"x_axis":value.get("u_axis")}),
                );
            }
        }
        if plane.is_none() {
            if let Some(face) = pick
                .get("resolved")
                .and_then(Value::as_array)
                .filter(|ids| ids.len() == 1)
                .and_then(|ids| ids.first())
                .filter(|reference| kind(reference) == Some("face"))
                .and_then(|reference| payload(reference).as_str())
            {
                plane = plan
                    .whole_inputs(id)
                    .iter()
                    .filter(|state| super::implicit_input_of(state, id))
                    .flat_map(|state| {
                        state
                            .get("face_geometry")
                            .and_then(Value::as_array)
                            .into_iter()
                            .flatten()
                    })
                    .find(|row| row.get("face").and_then(Value::as_str) == Some(face))
                    .and_then(|row| row.get("surface"))
                    .filter(|surface| kind(surface) == Some("plane"))
                    .map(|surface| { let value = surface; json!({"origin":value.get("origin"),"normal":value.get("normal"),"x_axis":value.get("u_axis")}) });
            }
        }
    }
    let plane = plane.ok_or("the datum link has no resolved plane in its preceding state yet")?;
    let _: cadmpeg_ir::design::construction::PlaneValue = serde_json::from_value(plane.clone())
        .map_err(|_| "the linked plane's origin and axes are not completely resolved yet")?;
    let mut resolved = feature.clone();
    if let Some(construction) = resolved
        .pointer_mut("/definition/operation/value/element/value")
        .and_then(Value::as_object_mut)
    {
        construction.insert("resolved".into(), plane);
    }
    project(&resolved)
}

/// State a projected plane as the feature's own resolved value. The plane already includes the
/// feature's placement, so the placement goes: reading the feature again must not move it twice.
pub(super) fn state_plane(feature: &mut Value, projected: &Value) {
    if projected.get("kind").and_then(Value::as_str) != Some("datum_plane") {
        return;
    }
    let Some(frame) = projected.pointer("/value/frame") else {
        return;
    };
    let Some(construction) = feature
        .pointer_mut("/definition/operation/value/element/value")
        .and_then(Value::as_object_mut)
    else {
        return;
    };
    construction.insert(
        "resolved".into(),
        json!({"origin":frame.get("origin"),"normal":frame.get("normal"),
            "x_axis":frame.get("u_axis")}),
    );
    if let Some(feature) = feature.as_object_mut() {
        feature.remove("placement");
    }
}

/// Whether the design refers to the feature `id`, or can't be shown not to. Listing it in
/// the timeline and storing states at it are not references. A reference that was not read
/// could be to it, unless it selects edges or settles a construction that states its result.
pub(super) fn may_be_referenced(design: &Value, id: &str) -> bool {
    let mut ids = BTreeSet::from([id.to_owned()]);
    // A name entry stands for something the feature made; a consumer may pick it by name.
    let names = design.get("names").unwrap_or(&Value::Null);
    super::timeline::collect_named_identities(names, &[id.to_owned()], &mut ids);
    // Creo also lists a feature's parents by the source's own feature number.
    let number = id.rsplit_once('#').and_then(|(_, n)| n.parse::<u64>().ok());
    let Some(arenas) = design.as_object() else {
        return true;
    };
    let copied = copied_sketches(design);
    arenas
        .iter()
        .filter(|(arena, _)| !matches!(arena.as_str(), "containers" | "evaluations" | "names"))
        .flat_map(|(arena, rows)| {
            rows.as_array()
                .into_iter()
                .flatten()
                .map(move |row| (arena.as_str(), row))
        })
        .filter(|(arena, row)| {
            *arena != "features" || row.get("id").and_then(Value::as_str) != Some(id)
        })
        .any(|(arena, row)| {
            names_one(row, &ids)
                || match arena {
                    "features" => {
                        number.is_some_and(|number| lists_parent(row, number))
                            || feature_hides_reference(row)
                    }
                    "sketches" | "spatial_sketches" => {
                        !row.get("id")
                            .and_then(Value::as_str)
                            .is_some_and(|sketch| copied.contains(sketch))
                            && hides_reference(row)
                    }
                    _ => false,
                }
        })
}

/// The sketches that a Creo mirrored copy holds and no feature names. The copy is its mirror
/// step, so nothing is built from such a sketch, and what its plane did not state is not a
/// use of a datum.
fn copied_sketches(design: &Value) -> BTreeSet<&str> {
    let features = || super::json::rows(design, "features");
    let copies: BTreeSet<&str> = features()
        .filter(|feature| {
            let operation = |path: &str| feature.pointer(path).and_then(Value::as_str);
            operation("/definition/operation/kind") == Some("pattern")
                && operation("/definition/operation/value/layout/kind") == Some("mirror")
        })
        .filter_map(|feature| feature.get("id").and_then(Value::as_str))
        .filter(|id| id.starts_with("creo:"))
        .collect();
    if copies.is_empty() {
        return BTreeSet::new();
    }
    let mut sketches: BTreeSet<&str> = super::json::rows(design, "sketches")
        .filter(|sketch| {
            sketch
                .get("owner")
                .and_then(Value::as_str)
                .is_some_and(|owner| copies.contains(owner))
        })
        .filter_map(|sketch| sketch.get("id").and_then(Value::as_str))
        .collect();
    let mut named = Vec::new();
    for feature in features() {
        crate::assembly::strings(feature, &mut named);
    }
    for name in named {
        sketches.remove(name);
    }
    sketches
}

fn names_one(value: &Value, ids: &BTreeSet<String>) -> bool {
    match value {
        Value::String(value) => ids.contains(value),
        Value::Array(values) => values.iter().any(|value| names_one(value, ids)),
        Value::Object(values) => values.values().any(|value| names_one(value, ids)),
        _ => false,
    }
}

fn lists_parent(feature: &Value, number: u64) -> bool {
    fn holds(value: &Value, number: u64) -> bool {
        match value {
            Value::Number(value) => value.as_u64() == Some(number),
            Value::Array(values) => values.iter().any(|value| holds(value, number)),
            Value::Object(values) => values.values().any(|value| holds(value, number)),
            _ => false,
        }
    }
    feature
        .pointer("/definition/operation/value/native_options")
        .and_then(Value::as_object)
        .is_some_and(|options| {
            options.iter().any(|(key, value)| {
                key.starts_with("creo:")
                    && key.ends_with("parent_feature_ids")
                    && holds(value, number)
            })
        })
}

/// A datum that needs a reference it did not read has no position and is judged on its own.
fn feature_hides_reference(feature: &Value) -> bool {
    match feature
        .pointer("/definition/operation/kind")
        .and_then(Value::as_str)
    {
        Some("datum") => false,
        Some("native" | "unresolved") => true,
        _ => hides_reference(feature),
    }
}

fn hides_reference(value: &Value) -> bool {
    match value {
        Value::Array(values) => values.iter().any(hides_reference),
        Value::Object(fields) => {
            // A construction that states its result does not need what it was built from.
            let settled = fields.contains_key("inputs")
                && fields.get("resolved").is_some_and(|v| !v.is_null());
            matches!(
                fields.get("kind").and_then(Value::as_str),
                Some("unread" | "unresolved")
            ) || fields
                .get("target")
                .is_some_and(|target| super::json::kind(target) == Some("native"))
                || (fields.contains_key("at") && fields.get("native").is_some_and(|v| !v.is_null()))
                || fields.iter().any(|(key, value)| {
                    // An edge selection can't hold a datum plane, nor can the bodies a
                    // Boolean takes.
                    key != "edges"
                        && !(settled && key == "inputs")
                        && !(key == "targets"
                            && fields.get("kind").and_then(Value::as_str) == Some("apply"))
                        && hides_reference(value)
                })
        }
        _ => false,
    }
}

/// Whether the feature is a datum plane whose only obstacle is that its position was not
/// read: the rest of its record projects. A linked plane names another source and is not one.
pub(super) fn unplaced_plane(feature: &Value) -> bool {
    let value = |path: &str| feature.pointer(path);
    let Some(construction) = value("/definition/operation/value/element/value") else {
        return false;
    };
    value("/definition/operation/kind").and_then(Value::as_str) == Some("datum")
        && value("/definition/operation/value/element/kind").and_then(Value::as_str)
            == Some("plane")
        && value("/definition/operation/value/link").is_none()
        && construction.get("resolved").is_none_or(Value::is_null)
        && bounded(feature).is_ok()
        && project(feature)
            .is_err_and(|reason| reason == super::plane::unresolved_reason(construction))
}

/// The model-history operation of a datum feature: a plane, an axis or a point, as the
/// model layer states them, from what the design resolved. The construction that placed it
/// is not carried; the mapper reads the resolved placement.
pub(super) fn project(feature: &Value) -> Result<Value, String> {
    let datum = row(feature)?;
    let first = datum.resolved.first().unwrap_or(&Value::Null);
    match datum.element.as_str() {
        "plane" => Ok(json!({"kind": "datum_plane", "value": {"frame": {
            "origin": placed(first, "origin", "plane origin")?,
            "normal": placed(first, "normal", "plane normal")?,
            "u_axis": placed(first, "x_axis", "plane axis")?,
        }}})),
        // The model layer nests the axis under `axis` (`FeatureOperation::DatumAxis { axis }`).
        "axis" => Ok(json!({"kind": "datum_axis", "value": {"axis": {
            "origin": placed(first, "origin", "axis origin")?,
            "direction": placed(first, "direction", "axis direction")?,
            "inputs": [], "native_options": {}, "source_settings": {},
        }}})),
        "points" if datum.resolved.len() == 1 => Ok(json!({"kind": "datum_point", "value": {
            "position": point(first, "point")?,
        }})),
        // Creo's datum points only construct later geometry, and a history row that no
        // feature uses builds nothing. Every position is kept; no one of them stands for all.
        "points"
            if feature
                .get("id")
                .and_then(Value::as_str)
                .is_some_and(|id| id.starts_with("creo:")) =>
        {
            let positions = datum
                .resolved
                .iter()
                .map(|position| point(position, "point"))
                .collect::<Result<Vec<_>, _>>()?;
            Ok(json!({"kind": "datum_point", "value": {"positions": positions}}))
        }
        "points" => Err("a datum of several points is not projected yet".to_owned()),
        // A coordinate frame (a Fusion joint origin) builds nothing; joints read their frames
        // from the design, so the history keeps it as the resolved frame only.
        "frame" => Ok(json!({"kind": "datum_frame", "value": {"frame": {
            "origin": placed(first, "origin", "frame origin")?,
            "x_axis": placed(first, "x_axis", "frame axis")?,
            "y_axis": placed(first, "y_axis", "frame axis")?,
            "z_axis": placed(first, "z_axis", "frame axis")?,
        }}})),
        other => Err(format!("a datum {other} is not projected yet")),
    }
}

/// The origin and normal of the plane the datum `feature` states, where [`project`] reads it.
pub(crate) fn plane_of(feature: &Value) -> Option<([f64; 3], [f64; 3])> {
    let projected = project(feature).ok()?;
    if kind(&projected) != Some("datum_plane") {
        return None;
    }
    let read = |path: &str| {
        payload(&projected)
            .pointer(path)
            .and_then(super::json::vector)
    };
    Some((read("/frame/origin")?, read("/frame/normal")?))
}

/// The datum `feature` as a component placed elsewhere holds it: its position moved by `by`,
/// and nothing of how it was made, which stays with the component that made it. The position is
/// the one [`project`] reads, so the feature's own placement is in it already.
pub(crate) fn moved(feature: &Value, by: &crate::placement::Placement3x4) -> Result<Value, String> {
    let projected = project(feature)?;
    let value = payload(&projected);
    let apply = |value: Option<&Value>, translate: bool| -> Result<Value, String> {
        let [x, y, z] = value
            .and_then(super::json::vector)
            .ok_or("its position is not resolved")?;
        let out = by.map(|[a, b, c, t]| a * x + b * y + c * z + if translate { t } else { 0.0 });
        if !out.into_iter().all(f64::is_finite) {
            return Err("its position is not finite".into());
        }
        Ok(super::json::xyz(out))
    };
    let (element, resolved) = match kind(&projected) {
        Some("datum_plane") => (
            "plane",
            json!({"origin": apply(value.pointer("/frame/origin"), true)?,
                "normal": apply(value.pointer("/frame/normal"), false)?,
                "x_axis": apply(value.pointer("/frame/u_axis"), false)?}),
        ),
        Some("datum_axis") => (
            "axis",
            json!({"origin": apply(value.pointer("/axis/origin"), true)?,
                "direction": apply(value.pointer("/axis/direction"), false)?}),
        ),
        Some("datum_point") => ("points", apply(value.get("position"), true)?),
        Some("datum_frame") => (
            "frame",
            json!({"origin": apply(value.pointer("/frame/origin"), true)?,
                "x_axis": apply(value.pointer("/frame/x_axis"), false)?,
                "y_axis": apply(value.pointer("/frame/y_axis"), false)?,
                "z_axis": apply(value.pointer("/frame/z_axis"), false)?}),
        ),
        _ => return Err("its kind is not supported yet".into()),
    };
    let construction = json!({"inputs": [], "after": [], "resolved": resolved, "resolved_in": {}});
    let construction = if element == "points" {
        json!([construction])
    } else {
        construction
    };
    let mut out = json!({"definition": {"operation": {"kind": "datum", "value": {
        "element": {"kind": element, "value": construction},
        "native_options": {}, "source_settings": {}}}}});
    if let (Some(out), Some(source)) = (out.as_object_mut(), feature.as_object()) {
        for key in ["id", "name", "suppressed", "component", "native_ref"] {
            if let Some(value) = source.get(key) {
                out.insert(key.to_owned(), value.clone());
            }
        }
    }
    Ok(out)
}

/// A resolved coordinate triple as a model-history point or vector.
fn point(value: &Value, what: &str) -> Result<Value, String> {
    super::json::vector(value)
        .map(super::json::xyz)
        .ok_or_else(|| format!("its datum {what} is not resolved"))
}

fn placed(resolved: &Value, key: &str, what: &str) -> Result<Value, String> {
    point(resolved.get(key).unwrap_or(&Value::Null), what)
}

fn bounded(value: &Value) -> Result<(), String> {
    let mut pending = vec![(value, 0usize)];
    let mut remaining = MAX_VALUES;
    while let Some((value, depth)) = pending.pop() {
        remaining = remaining.checked_sub(1).ok_or("too many datum values")?;
        if depth > 64 {
            return Err("datum construction exceeds the depth cap".into());
        }
        match value {
            Value::Array(values) => {
                if values.len() > remaining {
                    return Err("too many datum values".into());
                }
                pending.extend(values.iter().map(|v| (v, depth + 1)));
            }
            Value::Object(values) => {
                if values.len() > remaining {
                    return Err("too many datum values".into());
                }
                pending.extend(values.values().map(|v| (v, depth + 1)));
            }
            _ => {}
        }
    }
    Ok(())
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    fn feature(element: &str, resolved: Value) -> Value {
        let construction = json!({"inputs":[],"after":[],"resolved_in":{},"resolved":resolved});
        let value = if element == "points" {
            json!([construction])
        } else {
            construction
        };
        json!({"id":"p","name":"Offset","definition":{"operation":{"kind":"datum","value":{
            "element":{"kind":element,"value":value},"native_options":{},"source_settings":{}}}}})
    }

    #[test]
    fn resolved_plane_keeps_placement_with_construction_records() {
        let integer = |id: i64| json!({"kind":"integer","value":{"kind":"literal","value":id}});
        let mut wire = feature("plane", plane());
        wire["definition"]["operation"]["value"]["native_options"] = json!({
            "solidedge:plane-construction-kind":
                {"kind":"real","value":{"kind":"literal","value":3.0}},
            "solidedge:plane-construction-selector-object": integer(11),
            "solidedge:plane-first-parent-object": integer(12),
            "solidedge:plane-second-parent-object": integer(13),
            "solidedge:plane-third-parent-object": integer(0)
        });
        assert_eq!(
            project(&wire).unwrap()["value"]["frame"]["origin"]["z"],
            4.0
        );
        assert!(fixes_a_constructed_plane(&wire["definition"]["operation"]));

        // Each identifier is accepted without the others.
        for key in PLANE_CONSTRUCTION_KEYS {
            let mut single = wire.clone();
            single["definition"]["operation"]["value"]["native_options"] = json!({key: integer(7)});
            assert!(project(&single).is_ok(), "{key}");
        }

        let mut unknown = wire.clone();
        unknown["definition"]["operation"]["value"]["native_options"]
            ["solidedge:plane-fourth-parent-object"] = integer(14);
        assert_eq!(
            project(&unknown).unwrap_err(),
            "datum native option solidedge:plane-fourth-parent-object is not supported yet"
        );

        // An identifier is a stated whole number, nothing else.
        let mut other = wire.clone();
        other["definition"]["operation"]["value"]["native_options"]
            ["solidedge:plane-first-parent-object"] =
            json!({"kind":"text","value":{"kind":"literal","value":"synthetic"}});
        assert_eq!(
            project(&other).unwrap_err(),
            "datum native option solidedge:plane-first-parent-object is not supported yet"
        );

        for missing in ["origin", "normal"] {
            let mut partial = wire.clone();
            partial["definition"]["operation"]["value"]["element"]["value"]["resolved"][missing] =
                Value::Null;
            assert!(project(&partial).is_err(), "{missing}");
            assert!(!fixes_a_constructed_plane(
                &partial["definition"]["operation"]
            ));
        }
        wire["definition"]["operation"]["value"]["element"]["value"]["resolved"] = Value::Null;
        assert!(project(&wire).is_err());

        // The same identifiers on an axis are not known.
        let mut axis = feature(
            "axis",
            json!({"origin":{"x":0.0,"y":0.0,"z":0.0},"direction":{"x":0.0,"y":0.0,"z":1.0}}),
        );
        axis["definition"]["operation"]["value"]["native_options"] =
            json!({"solidedge:plane-first-parent-object": integer(12)});
        assert_eq!(
            project(&axis).unwrap_err(),
            "datum native option solidedge:plane-first-parent-object is not supported yet"
        );
    }

    #[test]
    fn several_creo_points_are_kept_as_one_construction_row() {
        let mut wire = feature("points", json!({"x":0.0,"y":0.0,"z":0.0}));
        let points = wire
            .pointer_mut("/definition/operation/value/element/value")
            .unwrap()
            .as_array_mut()
            .unwrap();
        let mut second = points[0].clone();
        second["resolved"] = json!({"x":20.0,"y":0.0,"z":0.0});
        points.push(second);
        assert_eq!(
            project(&wire).unwrap_err(),
            "a datum of several points is not projected yet"
        );
        wire["id"] = json!("creo:model:feature#67");
        assert_eq!(
            project(&wire).unwrap(),
            json!({"kind":"datum_point","value":{"positions":[
                {"x":0.0,"y":0.0,"z":0.0},{"x":20.0,"y":0.0,"z":0.0}]}})
        );
        wire["definition"]["operation"]["value"]["element"]["value"][1]
            .as_object_mut()
            .unwrap()
            .remove("resolved");
        assert_eq!(
            project(&wire).unwrap_err(),
            "its datum point is not resolved"
        );
    }

    #[test]
    fn the_unplaced_sketch_of_a_creo_mirror_copy_uses_no_datum() {
        let design = |source: &str, consumer: Value| {
            let copy = format!("{source}:model:feature#107");
            json!({"features":[
                {"id":copy,"definition":{"operation":{"kind":"pattern","value":{
                    "layout":{"kind":"mirror","value":{}}}}}},
                consumer],
                "sketches":[{"id":"sketch#107","owner":copy,"plane":{"kind":"placed",
                    "inputs":[{"reference":{"kind":"picks","value":{"picks":{"kind":"unread"}}}}]}}]})
        };
        let id = "creo:model:feature#68";
        let other = json!({"id":"other","definition":{"operation":{"kind":"datum"}}});
        assert!(!may_be_referenced(&design("creo", other.clone()), id));
        assert!(may_be_referenced(&design("f3d", other), id));
        let consumer = json!({"id":"other","definition":{"operation":{"kind":"datum",
            "value":{"profile":"sketch#107"}}}});
        assert!(may_be_referenced(&design("creo", consumer), id));
    }

    fn plane() -> Value {
        json!({"origin":{"x":0.0,"y":0.0,"z":4.0},"normal":{"x":0.0,"y":0.0,"z":1.0},
            "x_axis":{"x":1.0,"y":0.0,"z":0.0}})
    }

    fn placement() -> Value {
        json!({"inputs":[],"after":[{"kind":"translate","value":{"axis":"z",
            "distance":{"kind":"literal","value":3.0}}}],"resolved_in":{},
            "resolved":{"origin":{"x":2.,"y":3.,"z":3.},
                "x_axis":{"x":0.,"y":1.,"z":0.},
                "y_axis":{"x":-1.,"y":0.,"z":0.},
                "z_axis":{"x":0.,"y":0.,"z":1.}}})
    }

    #[test]
    fn datum_placement_applies_once_after_the_resolved_operation() {
        let mut wire = feature("plane", plane());
        wire["placement"] = placement();
        assert!(super::super::unsupported_envelope(&wire).is_none());
        let projected = project(&wire).unwrap();
        assert_eq!(
            projected["value"]["frame"]["origin"],
            json!({"x":2.,"y":3.,"z":7.})
        );
        assert_eq!(
            projected["value"]["frame"]["u_axis"],
            json!({"x":0.,"y":1.,"z":0.})
        );
        wire["placement"]["resolved"] = Value::Null;
        assert_eq!(project(&wire).unwrap_err(),
            "it states a placement of its datum result without a complete finite frame; not supported yet");
    }

    #[test]
    fn datum_placement_is_not_applied_again_to_a_stated_plane() {
        let mut wire = feature("plane", plane());
        wire["placement"] = placement();
        let projected = project(&wire).unwrap();
        state_plane(&mut wire, &projected);
        assert_eq!(project(&wire).unwrap(), projected);
    }

    #[test]
    fn datum_placement_moves_points_and_rotates_axes() {
        let mut point = feature("points", json!({"x":1.,"y":2.,"z":4.}));
        point["placement"] = placement();
        assert_eq!(
            project(&point).unwrap()["value"]["position"],
            json!({"x":0.,"y":4.,"z":7.})
        );
        let mut axis = feature(
            "axis",
            json!({"origin":{"x":1.,"y":2.,"z":4.},
            "direction":{"x":1.,"y":0.,"z":0.}}),
        );
        axis["placement"] = placement();
        assert_eq!(
            project(&axis).unwrap()["value"]["axis"]["direction"],
            json!({"x":0.,"y":1.,"z":0.})
        );
        axis["placement"]["resolved"]["y_axis"] = json!({"x":0.,"y":1.,"z":0.});
        assert!(project(&axis)
            .unwrap_err()
            .contains("complete finite frame"));
    }

    #[test]
    fn datum_driver_is_provenance_only_with_complete_resolved_geometry() {
        for (element, value) in [
            ("plane", plane()),
            (
                "axis",
                json!({"origin":{"x":1.,"y":2.,"z":3.},"direction":{"x":0.,"y":0.,"z":1.}}),
            ),
            ("points", json!({"x":1.,"y":2.,"z":3.})),
        ] {
            let mut wire = feature(element, value);
            let expected = project(&wire).unwrap();
            wire["driven_by"] = json!({"kind":"feature","value":"test:design:feature#driver"});
            assert!(super::super::unsupported_envelope(&wire).is_none());
            assert_eq!(project(&wire).unwrap(), expected);
        }
        let mut wire = principal("xy_plane");
        wire["driven_by"] = json!({"kind":"feature","value":"test:design:feature#driver"});
        assert_eq!(
            project(&wire).unwrap_err(),
            "it states a driving feature without a resolved datum; not supported yet"
        );
        wire["driven_by"] = json!({});
        assert_eq!(
            project(&wire).unwrap_err(),
            "it states a driving feature that is not completely readable yet"
        );
    }

    #[test]
    fn datum_unstated_operands_and_assembly_participants_have_separate_reasons() {
        let mut wire = feature("plane", plane());
        wire["unstated"] = json!({});
        assert_eq!(
            project(&wire).unwrap_err(),
            "it states unread datum operands; not supported yet"
        );
        let mut wire = feature("points", json!({"x":1.,"y":2.,"z":3.}));
        wire["definition"]["assembly"] = json!({"participants":{}});
        assert_eq!(
            project(&wire).unwrap_err(),
            "it states assembly participants for the datum; not supported yet"
        );
    }

    pub(crate) fn principal(entity: &str) -> Value {
        let mut wire = feature("plane", Value::Null);
        wire.pointer_mut("/definition/operation/value/element/value")
            .unwrap()
            .as_object_mut()
            .unwrap()
            .remove("resolved");
        wire["definition"]["operation"]["value"]["element"]["value"]["inputs"] = json!([{
            "role":{"subject":"whole","relation":{"kind":"coincident"}},
            "reference":{"kind":"picks","value":{"at":{"kind":"input"},
                "picks":{"kind":"named","value":[{"target":{"kind":"principal",
                    "value":{"entity":entity}}}]}}}
        }]);
        wire
    }

    #[test]
    fn unread_members_require_a_complete_stored_plane() {
        let mut wire = feature("plane", plane());
        wire["unstated"] = json!("members");
        assert!(project(&wire).is_ok());
        for element in ["axis", "points", "frame"] {
            let mut other = feature(element, Value::Null);
            other["unstated"] = json!("members");
            assert!(project(&other).is_err());
        }
        for mark in ["all", "unknown"] {
            wire["unstated"] = json!(mark);
            assert!(project(&wire).is_err());
        }
        wire["unstated"] = json!("members");
        // Unread members are not reused beside a placement or a driving feature.
        for key in ["placement", "driven_by"] {
            let mut other = wire.clone();
            other[key] = json!({});
            assert_eq!(
                project(&other).unwrap_err(),
                "it states unread datum operands; not supported yet"
            );
        }
        let mut other = wire.clone();
        other["definition"]["assembly"] = json!({});
        assert_eq!(
            project(&other).unwrap_err(),
            "it states assembly participants for the datum; not supported yet"
        );
        for key in ["origin", "normal", "x_axis"] {
            let mut incomplete = wire.clone();
            incomplete["definition"]["operation"]["value"]["element"]["value"]["resolved"]
                .as_object_mut()
                .unwrap()
                .remove(key);
            assert!(project(&incomplete).is_err());
        }
        let mut marked_principal = principal("xy_plane");
        marked_principal["unstated"] = json!("members");
        assert!(project(&marked_principal).is_err());
        wire["definition"]["operation"]["value"]["element"]["value"]["resolved"] = Value::Null;
        assert!(project(&wire).is_err());
    }

    #[test]
    fn built_plane_preserves_stored_frame_without_solving() {
        let mut wire = principal("xy_plane");
        let path = "/definition/operation/value/element/value";
        wire.pointer_mut(path).unwrap()["inputs"][0]["reference"] = json!({
            "kind":"built","value":{"kind":"plane","inputs":[],"after":[],
                "resolved_in":{},"resolved":plane()}});
        assert_eq!(
            project(&wire).unwrap()["value"]["frame"]["origin"],
            plane()["origin"]
        );
        wire.pointer_mut(path).unwrap()["after"] = json!([{"kind":"native"}]);
        assert!(project(&wire).is_err());
    }

    #[test]
    fn stated_principal_origin_projects_as_a_point() {
        let mut wire = principal("origin");
        let construction = wire["definition"]["operation"]["value"]["element"]["value"].clone();
        wire["definition"]["operation"]["value"]["element"] =
            json!({"kind":"points","value":[construction]});
        assert_eq!(
            project(&wire).unwrap(),
            json!({"kind":"datum_point",
            "value":{"position":{"x":0.,"y":0.,"z":0.}}})
        );
        wire["definition"]["operation"]["value"]["element"]["value"][0]["resolved"] =
            json!({"x":2.,"y":3.,"z":4.});
        assert_eq!(
            project(&wire).unwrap()["value"]["position"],
            json!({"x":2.,"y":3.,"z":4.})
        );
        wire["definition"]["operation"]["value"]["element"]["value"][0]
            .as_object_mut()
            .unwrap()
            .remove("resolved");
        wire["definition"]["operation"]["value"]["element"]["value"][0]["inputs"] = json!([]);
        assert_eq!(
            project(&wire).unwrap_err(),
            "its datum point is not resolved"
        );
    }

    #[test]
    fn a_plane_pick_does_not_supply_a_point_origin() {
        let mut wire = principal("xy_plane");
        let construction = wire["definition"]["operation"]["value"]["element"]["value"].clone();
        wire["definition"]["operation"]["value"]["element"] =
            json!({"kind":"points","value":[construction]});
        assert!(project(&wire).is_err());
    }

    #[test]
    fn principal_planes_keep_the_older_main_axis_directions() {
        for (entity, normal, x) in [
            ("xy_plane", [0., -1., 0.], [0., 0., -1.]),
            ("xz_plane", [0., 0., 1.], [1., 0., 0.]),
            ("yz_plane", [1., 0., 0.], [0., 0., -1.]),
        ] {
            let projected = project(&principal(entity)).unwrap();
            assert_eq!(
                projected["value"]["frame"],
                json!({
                "origin":super::super::json::xyz([0.;3]),
                "normal":super::super::json::xyz(normal),
                "u_axis":super::super::json::xyz(x)})
            );
        }
    }

    #[test]
    fn principal_inputs_do_not_replace_a_resolved_frame() {
        let mut wire = principal("xy_plane");
        wire["definition"]["operation"]["value"]["element"]["value"]["resolved"] = plane();
        assert_eq!(row(&wire).unwrap().resolved, vec![plane()]);
    }

    #[test]
    fn modified_or_nonlocal_principal_constructions_need_a_resolved_frame() {
        let original = principal("xy_plane");
        for (path, value) in [
            ("/definition/operation/value/element/value/inputs/0/reversed", json!(true)),
            ("/definition/operation/value/element/value/inputs/0/reference/value/picks/value/0/target/value/container", json!("other")),
            ("/definition/operation/value/element/value/inputs/0/role/subject", json!("origin")),
        ] {
            let mut wire = original.clone();
            // Optional fields are absent on the wire; insert them on their parent.
            let (parent, key) = path.rsplit_once('/').unwrap();
            wire.pointer_mut(parent).unwrap().as_object_mut().unwrap().insert(key.into(), value);
            assert!(project(&wire).is_err());
        }
    }

    #[test]
    fn design_only_plane_keeps_complete_source_row_and_resolved_frame() {
        let wire = feature("plane", plane());
        let datum = row(&wire).unwrap();
        assert_eq!(datum.resolved[0]["origin"]["z"], 4.0);
        let projected = project(&wire).unwrap();
        assert_eq!(projected["kind"], "datum_plane");
    }

    #[test]
    fn a_frame_is_projected_from_its_resolved_axes() {
        let frame = json!({"origin":{"x":1.0,"y":2.0,"z":3.0},"x_axis":{"x":1.0,"y":0.0,"z":0.0},
            "y_axis":{"x":0.0,"y":1.0,"z":0.0},"z_axis":{"x":0.0,"y":0.0,"z":1.0}});
        let mut wire = feature("frame", frame);
        wire["definition"]["operation"]["value"]["native_options"] = json!({"f3d:reference:0": {"kind": "integer", "value": {"kind": "literal", "value": 12}}});
        let projected = project(&wire).unwrap();
        assert_eq!(projected["kind"], "datum_frame");
        wire["definition"]["operation"]["value"]["native_options"] =
            json!({"f3d:other": {"kind": "integer", "value": 12}});
        assert!(project(&wire).is_err());
        assert_eq!(projected["value"]["frame"]["origin"]["z"], 3.0);
        assert_eq!(projected["value"]["frame"]["z_axis"]["z"], 1.0);
    }

    #[test]
    fn axes_and_points_keep_resolved_values() {
        let point = json!({"x":2.0,"y":3.0,"z":5.0});
        let axis = json!({"origin":point,"direction":{"x":0.0,"y":0.0,"z":1.0}});
        assert_eq!(
            row(&feature("axis", axis.clone())).unwrap().resolved,
            vec![axis]
        );
        assert_eq!(
            project(&feature(
                "axis",
                json!({"origin":point,"direction":{"x":0.0,"y":0.0,"z":1.0}})
            ))
            .unwrap()["kind"],
            "datum_axis"
        );
        assert_eq!(
            row(&feature("points", point.clone())).unwrap().resolved,
            vec![point]
        );
    }

    #[test]
    fn a_datum_link_is_refused_by_name() {
        let mut wire = feature("plane", plane());
        wire["definition"]["operation"]["value"]["link"] = json!({"source": "synthetic"});
        assert_eq!(
            project(&wire).unwrap_err(),
            "datum link is not supported yet"
        );
    }

    #[test]
    fn unread_picks_beside_a_stated_frame_do_not_move_or_refuse_a_datum() {
        let xyz = |x: f64, y: f64, z: f64| json!({"x":x,"y":y,"z":z});
        let frame = json!({"origin":xyz(1.0, 2.0, 3.0),"x_axis":xyz(1.0, 0.0, 0.0),
            "y_axis":xyz(0.0, 1.0, 0.0),"z_axis":xyz(0.0, 0.0, 1.0)});
        for (element, resolved, kind) in [
            ("plane", plane(), "datum_plane"),
            ("frame", frame, "datum_frame"),
        ] {
            let mut wire = feature(element, resolved);
            wire["definition"]["operation"]["value"]["element"]["value"]["inputs"] = json!([
                {"reference":{"kind":"picks","value":{"at":{"kind":"input"},
                    "picks":{"kind":"unread"}}}}
            ]);
            wire["definition"]["operation"]["value"]["native_options"] = json!({
                "creo:schema_class":{"kind":"integer","value":{"kind":"literal","value":923}}
            });
            assert_eq!(project(&wire).unwrap()["kind"], kind);
            wire.pointer_mut("/definition/operation/value/element/value")
                .unwrap()
                .as_object_mut()
                .unwrap()
                .remove("resolved");
            assert_eq!(
                project(&wire).unwrap_err(),
                "its construction picks were not read"
            );
        }
    }

    #[test]
    fn an_unresolved_datum_is_declined() {
        let mut wire = feature("plane", plane());
        wire.pointer_mut("/definition/operation/value/element/value")
            .unwrap()
            .as_object_mut()
            .unwrap()
            .remove("resolved");
        assert_eq!(
            project(&wire).unwrap_err(),
            "its construction has no inputs or resolved value"
        );
    }
}
#[cfg(test)]
mod construction_tests {
    use super::*;

    fn literal(value: f64) -> Value {
        json!({"kind":"literal","value":value})
    }

    fn construction(origin: [f64; 3], after: Value) -> Value {
        let direction = |subject: &str, direction: [f64; 3]| {
            json!({"role":{"subject":subject,"relation":{"kind":"parallel"}},
                "reference":{"kind":"built","value":{"kind":"direction",
                    "inputs":[],"after":[],"resolved_in":{},
                    "resolved":super::super::json::xyz(direction)}}})
        };
        let [x, y, z] = origin;
        json!({"inputs":[
            {"role":{"subject":"origin","relation":{"kind":"coordinates"}},
                "value":{"kind":"position","value":{"x":literal(x),"y":literal(y),"z":literal(z)}}},
            direction("x_axis", [1.0,0.0,0.0]),
            direction("y_axis", [0.0,1.0,0.0])],
            "after":after,"resolved_in":{}})
    }

    fn feature(construction: Value) -> Value {
        json!({"id":"synthetic:plane","definition":{"operation":{"kind":"datum","value":{
            "element":{"kind":"plane","value":construction},
            "native_options":{},"source_settings":{}}}}})
    }

    #[test]
    fn complete_plane_frames_project_without_a_cached_placement() {
        // Entirely synthetic CADIR. The frame is explicit rather than inferred from a
        // source method name or the arbitrary parameter origin of a supporting face.
        for (origin, after, expected, normal) in [
            (
                [2.0, 3.0, 4.0],
                json!([
                    {"kind":"translate","value":{"axis":"z","distance":literal(-2.0)}}
                ]),
                [2.0, 3.0, 2.0],
                [0.0, 0.0, 1.0],
            ),
            (
                [2.0, 3.0, 4.0],
                json!([
                    {"kind":"rotate","value":{"axis":"x","angle":literal(std::f64::consts::FRAC_PI_2)}}
                ]),
                [2.0, 3.0, 4.0],
                [0.0, -1.0, 0.0],
            ),
            ([2.0, 3.0, 5.0], json!([]), [2.0, 3.0, 5.0], [0.0, 0.0, 1.0]),
            ([0.0, 0.0, 2.0], json!([]), [0.0, 0.0, 2.0], [0.0, 0.0, 1.0]),
        ] {
            let projected = project(&feature(construction(origin, after))).unwrap();
            let frame = &projected["value"]["frame"];
            assert_eq!(frame["origin"], super::super::json::xyz(expected));
            let actual = super::super::json::vector(&frame["normal"]).unwrap();
            for (actual, expected) in actual.into_iter().zip(normal) {
                assert!((actual - expected).abs() < 1e-12);
            }
        }
    }

    #[test]
    fn a_built_point_can_explicitly_anchor_the_plane_frame() {
        let mut c = construction([0.0; 3], json!([]));
        c["inputs"][0] = json!({"role":{"subject":"origin","relation":{"kind":"coincident"}},
            "reference":{"kind":"built","value":{"kind":"point","inputs":[],
                "after":[],"resolved_in":{},"resolved":{"x":2.0,"y":3.0,"z":5.0}}}});
        assert_eq!(
            project(&feature(c)).unwrap()["value"]["frame"]["origin"]["z"],
            5.0
        );
    }

    #[test]
    fn incomplete_or_ambiguous_plane_constructions_keep_the_named_refusal() {
        // Each geometric relation alone leaves the local frame undetermined.
        for relation in ["offset", "angle", "coincident", "midway"] {
            let c = json!({"inputs":[{"role":{"subject":"whole","relation":{"kind":relation}}}],
                "after":[],"resolved_in":{}});
            assert_eq!(
                project(&feature(c)).unwrap_err(),
                "its construction does not fully state a supported origin and orientation"
            );
        }
        for mutation in ["parameter", "axes", "mode", "solution", "step", "duplicate"] {
            let mut c = construction([0.0; 3], json!([]));
            match mutation {
                "parameter" => {
                    c["inputs"][0]["value"]["value"]["x"] = json!({"kind":"parameter","value":"p"});
                }
                "axes" => c["inputs"][2] = c["inputs"][1].clone(),
                "mode" => c["mode"] = json!({}),
                "solution" => c["solution"] = json!(0),
                "step" => {
                    c["after"] = json!([{"kind":"flip","value":literal(1.0)}]);
                }
                _ => c["inputs"].as_array_mut().unwrap().push(json!({})),
            }
            // Some mutations are refused by the typed CADIR reader before evaluation.
            assert!(project(&feature(c)).is_err(), "{mutation}");
        }
    }

    #[test]
    fn cached_plane_placement_keeps_precedence_over_inputs_and_steps() {
        let mut c = construction([0.0; 3], json!([]));
        c["resolved"] = json!({"origin":{"x":7.0,"y":8.0,"z":9.0},
            "normal":{"x":0.0,"y":0.0,"z":1.0},"x_axis":{"x":1.0,"y":0.0,"z":0.0}});
        assert_eq!(
            project(&feature(c)).unwrap()["value"]["frame"]["origin"]["z"],
            9.0
        );
    }
}
