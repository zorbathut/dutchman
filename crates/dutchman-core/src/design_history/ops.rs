//! The operations projected: extrusions and revolutions of whole sketches, blends, and (in `hole`) holes and threads.

use std::collections::HashSet;

use serde_json::{json, Map, Value};

use super::json::{kind, literal, payload, text, vector, xyz};
use super::parameters::Binder;
use super::sketch::Sketches;
use super::{extent, Plan};

pub(super) type Projection = Result<(Value, Vec<String>), String>;

/// The model-history operation of a design operation, with the ids of the feature rows it
/// reads. An operation outside the projected kinds, or one stating an operand not projected
/// yet, is an `Err` naming what stops it.
/// Whether a `stored` operation holds geometry from outside the recorded history.
pub(super) fn is_imported_solid(stored: &Value) -> bool {
    matches!(
        stored.get("origin").and_then(kind),
        Some("imported" | "snapshot")
    )
}

/// Only source-stated markers, proven native kinds, and reference geometry the reader could not
/// place may bypass body history. A plane, axis, point, or frame shapes no body; a step that
/// needs its position is refused by `unresolved_body_free_reference`.
pub(super) fn body_free_marker(operation: &Value) -> Option<&'static str> {
    match kind(operation) {
        Some("native") => {}
        Some("unresolved") if text(payload(operation), "family") == Some("datum") => {
            return Some("tree_node");
        }
        _ => return None,
    }
    match text(payload(operation), "marker") {
        Some("reference_image") => Some("reference_image"),
        Some(_) => None,
        None => match text(payload(operation), "kind") {
            Some("f3d:Canvas") => Some("reference_image"),
            Some("f3d:CoordinateSystem") => Some("tree_node"),
            _ => None,
        },
    }
}

pub(super) fn project(
    operation: &Value,
    feature: &str,
    plan: &Plan,
    sketches: &Sketches<'_>,
    binder: &Binder<'_>,
) -> Projection {
    project_operation(operation, feature, plan, sketches, binder)
        .map_err(|reason| name_step(kind(operation), reason))
}

/// Says which kind of step states an operand that is not projected yet. Only the kinds listed
/// here are named, in our own words: never the feature's name or a source's own kind.
fn name_step(step: Option<&str>, reason: String) -> String {
    let step = match step {
        Some("sweep") => "sweep",
        Some("loft") => "loft",
        Some("helical_sweep") => "helical sweep",
        Some("extrude") => "extrude",
        Some("revolve") => "revolve",
        Some("fillet") => "fillet",
        Some("chamfer") => "chamfer",
        Some("hole") => "hole",
        Some("thread") => "thread",
        Some("pattern") => "pattern",
        Some("shell") => "shell",
        Some("draft") => "draft",
        Some("emboss") => "emboss",
        Some("offset") => "offset",
        Some("sheet_metal") => "sheet metal step",
        Some("stored") => "stored body",
        Some("primitive") => "primitive",
        Some("move_faces") => "face move",
        Some("delete_faces") => "face deletion",
        Some("replace_faces") => "face replacement",
        Some("transform_bodies") => "body move",
        Some("extract") => "body copy",
        Some("split") => "split",
        Some("combine") => "combine",
        _ => return reason,
    };
    match reason.strip_prefix("it states ") {
        Some(detail) if detail.ends_with(NOT_PROJECTED) => format!("this {step} states {detail}"),
        _ => reason,
    }
}

/// How the refusal of a stated operand ends.
const NOT_PROJECTED: &str = ", which is not projected yet";

fn project_operation(
    operation: &Value,
    feature: &str,
    plan: &Plan,
    sketches: &Sketches<'_>,
    binder: &Binder<'_>,
) -> Projection {
    // Repeated options are compared as the source states them: proving picks drops names.
    let checked;
    let operation = if kind(operation) == Some("sheet_metal") {
        checked = json!({"kind":"sheet_metal",
            "value":super::sheet::checked_attachment_options(payload(operation))?});
        &checked
    } else {
        operation
    };
    // Every reader of this feature's input rows takes them whole.
    let inputs = plan.whole_inputs(feature);
    let normalized = super::native_picks::normalize(operation, feature, &inputs);
    let settled = super::consumed_picks::settle(&normalized, feature, &inputs);
    let operation = settled.as_ref().unwrap_or(&normalized);
    if kind(operation) == Some("native")
        && text(payload(operation), "kind") == Some("dutchman:validation-refused")
    {
        return Err(operation
            .pointer("/value/source_settings/dutchman:validation_reason/value/value")
            .and_then(Value::as_str)
            .unwrap_or("this feature failed the source model's checks")
            .to_owned());
    }
    if let Some(marker) = body_free_marker(operation) {
        return Ok((json!({"kind":marker,"value":{}}), Vec::new()));
    }
    if let Some(result) = plan.imported.get(feature) {
        return result.clone().map(|row| (row, Vec::new()));
    }
    if let Some(result) = super::whole_sketches::project(operation, feature, plan, sketches, binder)
    {
        return result;
    }
    match kind(operation) {
        Some("curve")
            if operation
                .pointer("/value/definition/kind")
                .and_then(Value::as_str)
                == Some("helix") =>
        {
            super::helix::curve(payload(operation))
        }
        Some("curve") => Err(curve_refusal(payload(operation))),
        Some("emboss") => super::emboss::project(
            payload(operation),
            feature,
            plan,
            sketches,
            binder,
            &inputs,
        ),
        Some("sweep") => super::sweep::project(payload(operation), feature, plan, sketches, binder),
        Some("loft") => super::loft::project(payload(operation), feature, plan, sketches, binder),
        Some("helical_sweep") => {
            super::helix::project(payload(operation), feature, plan, sketches, binder)
        }
        Some("extrude")
            if operation
                .pointer("/value/output/body/kind")
                .and_then(Value::as_str)
                == Some("thin") =>
        {
            let (operands, curves) =
                super::dress_up::thin_operands(payload(operation), feature, plan, sketches)?;
            extrude_of(&operands, curves, feature, plan, sketches, binder)
        }
        Some("extrude") => extrude(payload(operation), feature, plan, sketches, binder),
        Some("revolve") => revolve(payload(operation), feature, plan, sketches, binder),
        Some(kind @ ("fillet" | "chamfer")) => blend(
            kind,
            payload(operation),
            feature,
            &inputs,
            plan.unevaluated.contains(feature),
            binder,
        ),
        Some("hole") => {
            super::hole::project(payload(operation), feature, plan, sketches, binder)
        }
        Some("thread") => super::hole::thread(payload(operation), feature),
        Some("pattern") => {
            super::pattern::project(payload(operation), feature, plan, sketches, binder)
        }
        Some(family @ ("shell" | "draft" | "offset")) => super::dress_up::project(
            family,
            payload(operation),
            feature,
            &inputs,
            plan.unevaluated.contains(feature),
            shell_producer(feature, plan).as_ref(),
            binder,
        ),
        Some("sheet_metal") => {
            super::sheet::project(payload(operation), feature, plan, sketches, binder)
        }
        Some("stored") => {
            let value = payload(operation);
            refuse_stated(
                value,
                &[
                    "bodies",
                    "tessellations",
                    "origin",
                    "native_options",
                    "source_settings",
                ],
                &[],
            )?;
            if value.get("origin").and_then(kind) == Some("base")
                && value.get("bodies").and_then(Value::as_array).is_some_and(Vec::is_empty)
                && value.get("tessellations").and_then(Value::as_array).is_some_and(|ids| !ids.is_empty())
            {
                return Ok((json!({"kind":"mesh_import","value":{"tessellations":{
                    "kind":"tessellations","value":value.get("tessellations")}}}), Vec::new()));
            }
            if value
                .get("tessellations")
                .and_then(Value::as_array)
                .is_none_or(|v| !v.is_empty())
            {
                return Err("stored tessellations are not supported yet".into());
            }
            // An imported or copied solid has no construction step to bring over; a base
            // feature is the source's own step and keeps its body selection.
            if is_imported_solid(value) {
                return Ok((json!({"kind":"stored_geometry","value":{}}), Vec::new()));
            }
            if let Some(helper) = super::shape_binder::project(value, feature, &plan.features) {
                return Ok(helper);
            }
            let bodies = match value.get("bodies") {
                Some(bodies) => {
                    json!({"kind":"resolved","value":{"bodies":bodies,"native":"design stored bodies"}})
                }
                None => json!({"kind":"unresolved"}),
            };
            Ok((
                json!({"kind":"base_feature","value":{"bodies":bodies}}),
                Vec::new(),
            ))
        }
        Some("primitive") => {
            let value = payload(operation);
            let (row, mut dependencies) = super::primitive::project(value, feature, plan, binder)?;
            // A primitive attached to a datum carries the resolved frame; the edge says the
            // datum is used.
            if let Some(placement) = value.get("placement") {
                dependencies.extend(datum_references(placement, &plan.features));
            }
            Ok((row, dependencies))
        }
        Some(
            "move_faces" | "delete_faces" | "replace_faces" | "transform_bodies" | "split"
            | "combine" | "delete_bodies" | "extract",
        ) => super::body::project(operation, feature, plan, sketches, binder),
        Some("unresolved") if text(payload(operation), "family") == Some("thread") => Err("threads whose construction is unresolved are not supported yet: the source's thread record was not decoded, so its designation, size, faces, and whether it is cosmetic or modeled are unknown".into()),
        Some("unresolved") => Err(super::json::kind_reason(
            "the source states only its family",
            text(payload(operation), "family"),
        )),
        // Spreadsheet cells are read by the scope parameter binder. The timeline
        // row itself changes no geometry.
        Some("spreadsheet") => {
            Ok((json!({"kind": "tree_node", "value": {}}), Vec::new()))
        }
        // Readers retain tree structure as a native operation in design. It has no
        // geometry recipe; parameters are read independently from the design arena.
        Some("native")
            if text(payload(operation), "kind").and_then(|kind| kind.rsplit(':').next())
                == Some("tree_node") =>
        {
            Ok((json!({"kind": "tree_node", "value": {}}), Vec::new()))
        }
        Some("native")
            if text(payload(operation), "kind").and_then(|kind| kind.rsplit(':').next())
                == Some("mirror_shape") =>
        {
            Err("replacing a source shape with its mirror is not supported yet; SolidCraft mirrors keep the original body".into())
        }
        Some("native")
            if matches!(
                text(payload(operation), "kind").and_then(|kind| kind.rsplit(':').next()),
                Some("JointOrigin" | "As-built" | "As-built Joint")
            ) =>
        {
            // These records carry assembly intent rather than a body recipe. Keep
            // their source identity so the mapper can classify them as helpers.
            let source_kind = text(payload(operation), "kind")
                .and_then(|kind| kind.rsplit(':').next())
                .ok_or("the source operation kind is not stated")?;
            Ok((json!({"kind":"native","value":{"kind":source_kind,"parameters":{}}}), Vec::new()))
        }
        Some("native") if matches!(text(payload(operation), "kind"),
            Some("onshape:derived" | "onshape:importDerived")) =>
        {
            Err("this Derived insert is not supported yet: the design reader did not supply its referenced Part Studio as a design, so no companion can be written; the final geometry is kept. Export the referenced Part Studio as STEP and convert it separately".into())
        }
        Some("native") if text(payload(operation), "kind")
            .and_then(|name| name.strip_prefix("inventor:class_"))
            .is_some_and(|class| class.len() == 8 && class.bytes().all(|byte| byte.is_ascii_hexdigit())) =>
        {
            let class = text(payload(operation), "kind")
                .and_then(|name| name.strip_prefix("inventor:class_"))
                .ok_or("its native record class is missing")?;
            Err(format!("InventorClass:{class} is not supported yet: cadmpeg retained its native construction; keep the original geometry and report this record class with the feature ID"))
        }
        Some("native") if text(payload(operation), "kind") == Some("onshape:assignVariable") => {
            parameter_step(feature, plan)
        }
        // Report the typed kind, never the editable feature name.
        Some("native") => Err(super::json::kind_reason(
            "the source states only its own kind",
            text(payload(operation), "kind"),
        )),
        // Placing an occurrence moves no body: its pose lives in the assembly, so the step
        // stands as the same component marker the source's own component record gives.
        Some("place") => {
            let value = payload(operation);
            refuse_stated(
                value,
                &[
                    "occurrence",
                    "placement",
                    "base",
                    "native_options",
                    "source_settings",
                ],
                PLACEMENT_REFUSALS,
            )?;
            if text(value, "occurrence").is_none() {
                return Err("the occurrence it places is not resolved".into());
            }
            fixed_placement(value)?;
            known_options(value, PLACE_OPTIONS)?;
            Ok((json!({"kind": "insert_component", "value": {}}), Vec::new()))
        }
        Some("place_set") => {
            let value = payload(operation);
            refuse_stated(
                value,
                &["occurrences", "native_options", "source_settings"],
                PLACEMENT_REFUSALS,
            )?;
            if !value
                .get("occurrences")
                .and_then(Value::as_array)
                .is_some_and(|ids| !ids.is_empty() && ids.iter().all(|id| id.is_string()))
            {
                return Err("the occurrences it places are not resolved".into());
            }
            known_options(value, PLACE_SET_OPTIONS)?;
            Ok((json!({"kind": "insert_component", "value": {}}), Vec::new()))
        }
        Some("component_pattern") => {
            Err("repeating components along a layout is not supported yet".into())
        }
        // The copies are occurrences, which the assembly places at their stored placements. The
        // step changes no body, so it stands as a marker and later steps go on.
        Some("mirror_components") => {
            let resolved = payload(operation)
                .get("results")
                .and_then(Value::as_array)
                .is_some_and(|results| {
                    !results.is_empty()
                        && results
                            .iter()
                            .all(|result| text(result, "occurrence").is_some())
                });
            if !resolved {
                return Err("the occurrences it mirrors are not resolved".into());
            }
            Ok((json!({"kind": "mirror_components", "value": {}}), Vec::new()))
        }
        Some(other) => Err(format!("a {other} is not projected yet")),
        None => Err("its operation is malformed".to_owned()),
    }
}

/// Variable assignments carry their meaning in the parameter arena, not native options.
fn parameter_step(feature: &str, plan: &Plan) -> Projection {
    let scope = plan
        .order
        .scopes
        .iter()
        .find(|scope| scope.members.iter().any(|id| id == feature))
        .ok_or("the variable assignment has no ordered design scope")?;
    let position = scope
        .members
        .iter()
        .position(|id| id == feature)
        .and_then(|position| u64::try_from(position).ok());
    let parameters: Vec<_> = super::json::rows(plan.design, "parameters")
        .filter(|row| text(row, "scope") == Some(scope.definition.as_str()))
        .collect();
    // A variable of the scope carries the assigning feature's id and no owner. Its position is
    // then its row in the scope's variable table, which need not be the history position.
    let scoped = feature.replacen(":feature#", ":parameter#", 1);
    let unowned = |row: &Value| row.get("owner").is_none_or(Value::is_null);
    let mut assigned: Vec<_> = parameters
        .iter()
        .copied()
        .filter(|row| {
            row.pointer("/owner/kind").and_then(Value::as_str) == Some("feature")
                && row.pointer("/owner/value").and_then(Value::as_str) == Some(feature)
                || scoped != feature && unowned(row) && text(row, "id") == Some(scoped.as_str())
        })
        .collect();
    if assigned.is_empty() {
        // The variable that another assignment of the scope names by id is not this one's.
        let of_another = |row: &Value| {
            text(row, "id").is_some_and(|id| {
                let id = id.replacen(":parameter#", ":feature#", 1);
                id != feature
                    && plan
                        .features
                        .get(&id)
                        .and_then(|row| row.pointer("/definition/operation/value/kind"))
                        .and_then(Value::as_str)
                        == Some("onshape:assignVariable")
            })
        };
        assigned = parameters
            .iter()
            .copied()
            .filter(|row| {
                unowned(row)
                    && !of_another(row)
                    && position.is_some()
                    && row.get("position").and_then(Value::as_u64) == position
            })
            .collect();
    }
    if assigned.is_empty() {
        return Err("this variable assignment has no decoded design parameter at its history position; keep the original geometry".into());
    }
    for row in assigned {
        let name = text(row, "name").ok_or("this variable assignment has no parameter name")?;
        if parameters
            .iter()
            .filter(|other| text(other, "name") == Some(name))
            .count()
            > 1
        {
            return Err("position-scoped variable reassignment is not supported yet: SolidCraft's parameter table has one value per name; keep the original geometry".into());
        }
        if row.pointer("/definition/kind").and_then(Value::as_str) != Some("expression") {
            return Err("this variable assignment has no decoded parameter expression; keep the original geometry".into());
        }
    }
    Ok((json!({"kind":"tree_node","value":{}}), Vec::new()))
}

/// What a placement states beyond the occurrence it names, each refused by name.
const PLACEMENT_REFUSALS: &[(&str, &str)] = &[
    ("scale", "a scale of its own"),
    ("constraints", "constraints of its own"),
    ("packaged", "whether the occurrence is free to move"),
];

/// The source options a placement states as facts about the move it records: who owned the
/// occurrence before and after, and the stored matrices. They move no body.
const PLACE_OPTIONS: &[&str] = &[
    "f3d:source_owner",
    "f3d:target_owner",
    "f3d:source_world_transform_cm",
    "f3d:target_transform_cm",
    "f3d:target_owner_collection",
];

/// The records of an insert that join no occurrence: the occurrences it does name are placed,
/// and the decoder reports the others as unread.
const PLACE_SET_OPTIONS: &[&str] = &["f3d:insert_members"];

/// A placement that states its own pose is read only as a stored matrix in the parent's
/// frame: the occurrence's pose lives in the assembly and the step moves no body. FreeCAD
/// states the frame that the matrix gives beside it, as `resolved`. A
/// placement built from inputs or from steps other than a stored matrix, a base other than
/// the parent, or a base with no placement is refused by name.
fn fixed_placement(value: &Value) -> Result<(), String> {
    let base = value.get("base").filter(|base| stated(base));
    let Some(placement) = value.get("placement").filter(|placement| stated(placement)) else {
        return match base {
            None => Ok(()),
            Some(_) => Err(
                "it states what its placement is relative to, which is not projected yet".into(),
            ),
        };
    };
    if base.and_then(Value::as_str) != Some("parent") {
        return Err(
            "it states a placement of its own that is not relative to the parent, which is not projected yet"
                .into(),
        );
    }
    let fixed = placement.get("inputs").is_none_or(|inputs| !stated(inputs))
        && ["solution", "mode", "resolved_in"]
            .iter()
            .all(|key| placement.get(*key).is_none_or(|v| !stated(v)))
        && placement
            .get("after")
            .and_then(Value::as_array)
            .is_some_and(|steps| {
                !steps.is_empty()
                    && steps
                        .iter()
                        .all(|step| step.get("kind").and_then(Value::as_str) == Some("fixed"))
            });
    if fixed {
        Ok(())
    } else {
        Err(
            "it states a placement of its own that is not a stored matrix, which is not projected yet"
                .into(),
        )
    }
}

/// Refuses any stated source option outside `known`, naming it.
fn known_options(value: &Value, known: &[&str]) -> Result<(), String> {
    let Some(options) = value.get("native_options").and_then(Value::as_object) else {
        return Ok(());
    };
    match options.keys().find(|key| !known.contains(&key.as_str())) {
        None => Ok(()),
        Some(key) => Err(format!(
            "it states the source option {key}, which is not established, so it is not projected yet"
        )),
    }
}

/// The datum features `value` names, each once.
pub(super) fn datum_references(
    value: &Value,
    features: &std::collections::BTreeMap<String, &Value>,
) -> std::collections::BTreeSet<String> {
    let mut references = Vec::new();
    crate::assembly::strings(value, &mut references);
    references
        .into_iter()
        .filter(|reference| {
            features
                .get(*reference)
                .and_then(|feature| feature.pointer("/definition/operation"))
                .is_some_and(|operation| kind(operation) == Some("datum"))
        })
        .map(str::to_owned)
        .collect()
}

/// Name the typed recipe without assigning semantics to a native label.
fn curve_refusal(curve: &Value) -> String {
    let definition = curve.get("definition").unwrap_or(&Value::Null);
    let family = kind(definition).unwrap_or("unstated");
    if family == "native" {
        let name = payload(definition).as_str().unwrap_or("unstated");
        return format!(
            "a native {name} curve is not supported yet: its typed definition does not establish its construction or whether it changes body topology"
        );
    }
    format!("a {family} curve operation is not projected yet; keep the original geometry")
}

/// The whole sketch a profile names, and the feature row that carries it.
pub(super) fn profile<'a>(
    selection: Option<&'a Value>,
    feature: &str,
    plan: &'a Plan,
    sketches: &Sketches<'_>,
) -> Result<(&'a str, &'a str), String> {
    let found = profile_sketch(selection, feature, plan, sketches)?;
    if let Some(selection) = selection {
        sketches.profile_selection(selection, found.0)?;
    }
    Ok(found)
}

/// As [`profile`], for a step that needs the sketch but no region of it.
fn profile_sketch<'a>(
    selection: Option<&'a Value>,
    feature: &str,
    plan: &'a Plan,
    sketches: &Sketches<'_>,
) -> Result<(&'a str, &'a str), String> {
    let selection = selection.ok_or("it states no profile")?;
    // Native annotations are informative; named picks still need input-state membership.
    if selection.pointer("/at/kind").and_then(Value::as_str) != Some("input") {
        return Err("its profile is read in a state other than its input".to_owned());
    }
    if selection.get("native").is_some() {
        return Err("its profile has a native selection, which is not projected yet".to_owned());
    }
    let picks = selection.get("picks").unwrap_or(&Value::Null);
    if kind(picks) != Some("named") {
        return Err("its profile is not a named pick".to_owned());
    }
    let named = payload(picks).as_array().map_or(&[][..], Vec::as_slice);
    let pick = named.first().ok_or("its profile names no sketch")?;
    let target = pick.get("target").unwrap_or(&Value::Null);
    if kind(target) == Some("native")
        && target.pointer("/value/kind").and_then(Value::as_str) == Some("sketch")
        && target.pointer("/value/value").is_none_or(Value::is_null)
    {
        return Err(
            "its profile names a sketch without saying which one; this is not supported yet".into(),
        );
    }
    let sketch = match kind(target) {
        Some("sketch") => payload(target).as_str().and_then(|id| sketches.resolve(id)),
        Some("sketch_region" | "sketch_loop_region") => {
            text(payload(target), "sketch").and_then(|id| sketches.resolve(id))
        }
        Some("sketch_entity") => payload(target)
            .as_str()
            .and_then(|id| sketches.sketch_of(id)),
        Some("feature_result") => Some(feature_sketch(target, plan)?),
        Some(other) => {
            return Err(format!(
                "its profile target kind {other} is not supported yet as a sketch profile"
            ))
        }
        None => return Err("its profile target does not state its kind".into()),
    }
    .ok_or_else(|| {
        let id = match kind(target) {
            Some("sketch") => payload(target).as_str(),
            Some("sketch_region" | "sketch_loop_region") => text(payload(target), "sketch"),
            _ => None,
        };
        if id.is_some_and(|id| !sketches.stated(id)) {
            "its profile sketch is not part of the history (the sketch was not read from the \
             source design)"
        } else {
            "reading this profile sketch reference is not supported yet"
        }
    })?;
    let entity_profile = named
        .iter()
        .any(|pick| pick.pointer("/target/kind").and_then(Value::as_str) == Some("sketch_entity"));
    for pick in named {
        let target = pick.get("target").unwrap_or(&Value::Null);
        if entity_profile && kind(target) != Some("sketch_entity") {
            return Err("mixed curve and region profile picks are not supported yet".into());
        }
        let same = match kind(target) {
            Some("sketch") => {
                payload(target).as_str().and_then(|id| sketches.resolve(id)) == Some(sketch)
            }
            Some("sketch_region" | "sketch_loop_region") => {
                text(payload(target), "sketch").and_then(|id| sketches.resolve(id)) == Some(sketch)
            }
            Some("sketch_entity") => {
                payload(target)
                    .as_str()
                    .and_then(|id| sketches.sketch_of(id))
                    == Some(sketch)
            }
            Some("feature_result") => feature_sketch(target, plan)? == sketch,
            Some("native") => {
                super::json::native_pick_text(pick).is_some()
                    && named
                        .first()
                        .and_then(|p| p.pointer("/target/kind"))
                        .and_then(Value::as_str)
                        == Some("sketch")
            }
            _ => false,
        };
        // A pick's own native name and witnessed geometry do not change the entity it names.
        if !same || !super::pick::states_only(pick, super::pick::NAME_AND_WITNESS) {
            return Err("its profile picks are not boundaries of one sketch".to_owned());
        }
    }
    let carrier = carrier(sketch, feature, plan, sketches)?;
    let (sketch, _) = plan
        .sketch_features
        .get_key_value(sketch)
        .ok_or("carrying this profile sketch from outside the history is not supported yet")?;
    Ok((sketch.as_str(), carrier))
}

/// A feature reference is a sketch only when exactly one sketch names it as carrier.
fn feature_sketch<'a>(target: &Value, plan: &'a Plan) -> Result<&'a str, String> {
    let producer = payload(target)
        .as_str()
        .ok_or("its feature_result profile identity is missing")?;
    let mut held = plan
        .sketch_features
        .iter()
        .filter(|(_, carrier)| carrier.as_str() == producer);
    let (sketch, _) = held
        .next()
        .ok_or("its feature_result profile is not exactly one sketch")?;
    if held.next().is_some() {
        return Err("its feature_result profile is not exactly one sketch".into());
    }
    Ok(sketch)
}

/// The feature row that carries `sketch`, once it is proven available before `feature`.
pub(super) fn carrier<'a>(
    sketch: &str,
    feature: &str,
    plan: &'a Plan,
    sketches: &Sketches<'_>,
) -> Result<&'a str, String> {
    let carrier = plan.sketch_features.get(sketch).ok_or_else(|| {
        // The sketch's id is the reader's own and says nothing to a person.
        if sketches.stated(sketch) {
            "its profile sketch is not part of the history (the design holds the sketch, but no \
             step of this history carries it), which is not supported yet"
                .to_owned()
        } else {
            "its profile sketch is not part of the history (the sketch was not read from the \
             source design)"
                .to_owned()
        }
    })?;
    // An input selection can only see a preceding sketch, including a sketch
    // synthesized immediately before its owner. Never turn a forward reference
    // into an apparently editable feature with different evaluation semantics.
    let consumer = plan
        .positions
        .get(feature)
        .ok_or("its feature is not in the timeline")?;
    let producer = plan
        .positions
        .get(carrier)
        .or_else(|| {
            plan.owned.iter().find_map(|(owner, owned)| {
                owned
                    .iter()
                    .any(|id| id == sketch)
                    .then(|| plan.positions.get(owner))
                    .flatten()
            })
        })
        .ok_or("its profile sketch has no timeline position")?;
    if producer > consumer || (producer == consumer && carrier == feature) {
        return Err(
            "its input profile names a sketch that is not available before this feature".to_owned(),
        );
    }
    sketches
        .build(sketch)
        .map_err(|reason| format!("reading this profile sketch is not supported yet: {reason}"))?;
    Ok(carrier)
}

/// The Boolean of a feature's output: `Some` when the design states one.
fn operation_of(output: &Value) -> Result<Option<&'static str>, String> {
    let Some(boolean) = output.get("boolean") else {
        return Ok(None);
    };
    match kind(boolean) {
        Some("new_body") => Ok(Some("new_body")),
        Some("apply") => {
            // With no target list SolidCraft applies this Boolean to every body
            // in the part at this step, exactly the meaning of design "all".
            // This does not depend on final-body identities or topology caches.
            if boolean
                .get("targets")
                .is_some_and(|targets| kind(targets) != Some("all"))
            {
                return Err(
                    "its named Boolean targets are not supported yet for this operation".to_owned(),
                );
            }
            let op = boolean.get("op").and_then(kind);
            match op {
                Some("join") => Ok(Some("join")),
                Some("cut") => Ok(Some("cut")),
                Some("intersect") => Ok(Some("intersect")),
                Some(other) => Err(format!("a {other} combination is not projected yet")),
                None => Err("its combination is malformed".to_owned()),
            }
        }
        _ => Err("its combination is malformed".to_owned()),
    }
}

/// The Boolean of an output. A combination the design does not state is written as the model
/// row's own unresolved state, which the mapper refuses with its own reason.
pub(super) fn required_op(output: &Value) -> Result<&'static str, String> {
    Ok(operation_of(output)?.unwrap_or("unresolved"))
}

/// A mapper that cuts every input body may omit an explicit target list only
/// after proving that the list names exactly the complete input-body set.
pub(super) fn all_input_bodies(targets: &Value, feature: &str, plan: &Plan) -> Result<(), String> {
    // A repeated historical member cannot prove a complete unique target set.
    // Diagnose that state before typed pick decoding obscures it with a different
    // selection-schema error. Ambiguous states still use the normal checks below.
    let mut inputs = plan
        .input_topologies
        .iter()
        .filter(|state| super::implicit_input_of(state, feature));
    if let (Some(input), None) = (inputs.next(), inputs.next()) {
        if let Some(bodies) = input
            .get("bodies")
            .and_then(Value::as_array)
            .filter(|bodies| bodies.len() <= 10_000)
        {
            let mut seen = std::collections::BTreeSet::new();
            if bodies
                .iter()
                .filter_map(Value::as_str)
                .any(|id| !seen.insert(id))
            {
                return Err("its input body set repeats an identity; selecting only some input bodies is not supported yet".into());
            }
        }
    }

    let mut selection = targets.clone();
    if let Some(fields) = selection.as_object_mut() {
        if fields.get("kind").and_then(Value::as_str) == Some("selected") {
            fields.remove("kind");
        }
    }
    let selected = match super::body::input_body_list(&selection, feature, plan) {
        Ok(selected) => selected,
        Err(reason) => {
            return super::body::every_body_by_producer(&selection, feature, plan)
                .unwrap_or(Err(reason))
        }
    };
    let mut states = plan
        .input_topologies
        .iter()
        .filter(|state| super::implicit_input_of(state, feature));
    let state = states
        .next()
        .ok_or("its Boolean input topology is missing")?;
    if states.next().is_some() {
        return Err("its Boolean input topology is ambiguous".into());
    }
    let held = state
        .get("bodies")
        .and_then(Value::as_array)
        .ok_or("its Boolean input bodies are missing")?;
    // The mapper applies to every input body. This is equivalent only when
    // the explicit selection names exactly that set, never a subset.
    if held.len() != selected.len()
        || !selected
            .iter()
            .all(|id| held.iter().any(|body| body.as_str() == Some(id.as_str())))
        || !held.iter().all(|body| {
            body.as_str()
                .is_some_and(|id| selected.iter().any(|s| s == id))
        })
    {
        return Err("a Boolean targeting only some input bodies is not supported yet".into());
    }
    Ok(())
}

const SURFACE_TARGETS: &str =
    "a surface result that names the target bodies of its Boolean is not supported yet";

/// `operation` for a reader whose row has no target list: a named list is left out only after
/// it is proven to name every input body. A list of only some bodies is refused.
pub(super) fn every_body_operation(
    operation: &Value,
    feature: &str,
    plan: &Plan,
) -> Result<Value, String> {
    let boolean = operation.pointer("/output/boolean").unwrap_or(&Value::Null);
    match boolean.get("targets") {
        Some(targets)
            if kind(boolean) == Some("apply")
                && targets.pointer("/picks/kind").and_then(Value::as_str) == Some("named") =>
        {
            if operation.pointer("/output/body").and_then(kind) == Some("sheet") {
                return Err(SURFACE_TARGETS.into());
            }
            all_input_bodies(targets, feature, plan)?;
            Ok(super::boolean_scope::unscoped_operation(operation))
        }
        _ => Ok(operation.clone()),
    }
}

/// Keep a strict subset tied to the feature's own input evaluation.
fn boolean_subset(output: &Value, feature: &str, plan: &Plan) -> Result<Option<Value>, String> {
    let Some(targets) = output.pointer("/boolean/targets") else {
        return Ok(None);
    };
    if targets.pointer("/picks/kind").and_then(Value::as_str) != Some("named") {
        return Ok(None);
    }
    // The only body of the part is the whole input, not a subset of it. A target nobody
    // identified is refused before anything else can read the list.
    match only_body(output, feature, plan) {
        Some(OnlyBody::Target) => return Ok(None),
        _ if one_unidentified_target(output) && !has_input_state(feature, plan) => {
            return Err(UNIDENTIFIED_TARGET.into());
        }
        _ => {}
    }
    input_subset(targets, feature, plan)
}

/// The bodies `targets` names, as members of the feature's own input state, when they are only
/// some of the bodies there. `None` when they are proven to be every body.
pub(super) fn input_subset(
    targets: &Value,
    feature: &str,
    plan: &Plan,
) -> Result<Option<Value>, String> {
    let Err(whole) = all_input_bodies(targets, feature, plan) else {
        return Ok(None);
    };
    let mut selection = targets.clone();
    if let Some(fields) = selection.as_object_mut() {
        fields.remove("kind");
    }
    // A pick whose feature made several bodies is settled by the bodies the step changed.
    let bodies = match super::body::changed_targets(targets, feature, plan) {
        Some(proof) => match proof? {
            Some(bodies) => bodies,
            None => return Ok(None),
        },
        // A list that is neither proven refuses with the reason the whole-input proof gave.
        None => super::body::input_body_list(&selection, feature, plan).map_err(|_| whole)?,
    };
    let mut states = plan
        .input_topologies
        .iter()
        .filter(|s| super::implicit_input_of(s, feature));
    let state = states
        .next()
        .ok_or("its Boolean input topology is missing")?;
    if states.next().is_some() {
        return Err("its Boolean input topology is ambiguous".into());
    }
    let held = state
        .get("bodies")
        .and_then(Value::as_array)
        .ok_or("its Boolean input bodies are missing")?;
    let unique: std::collections::BTreeSet<_> = held.iter().filter_map(Value::as_str).collect();
    if held.len() > 10_000 || unique.len() != held.len() {
        return Err("its input body set repeats an identity; selecting only some input bodies is not supported yet".into());
    }
    Ok(Some(
        json!({"kind":"historical","value":{"state":state.get("id"),"bodies":bodies}}),
    ))
}

/// `output` without its target list, when every pick names a body only by the feature that made
/// it and the stored states neither prove the list nor speak against it. The writer resolves
/// those from the design record or refuses the extrude; it never applies them to every body.
fn without_writer_targets(output: &Value, feature: &str, plan: &Plan) -> Option<Value> {
    let targets = output.pointer("/boolean/targets")?;
    let picks = targets.pointer("/picks/value")?.as_array()?;
    let by_producer = |pick: &Value| {
        super::pick::states_only(pick, super::pick::NAME_AND_WITNESS)
            && pick
                .get("target")
                .is_some_and(|target| super::body::topology_target(target, "body"))
    };
    if kind(targets) != Some("selected")
        || targets.pointer("/picks/kind").and_then(Value::as_str) != Some("named")
        || picks.is_empty()
        || !picks.iter().all(by_producer)
        || boolean_subset(output, feature, plan).is_ok()
        || super::body::producer_picks_refuted(picks, feature, plan)
    {
        return None;
    }
    let mut output = output.clone();
    output
        .get_mut("boolean")?
        .as_object_mut()?
        .remove("targets");
    Some(output)
}

// Keep proof collection and its sole reader on the same exact output contract.
pub(super) fn reads_join_proof(output: &Value) -> bool {
    output
        == &json!({"body":{"kind":"solid"},"boolean":{"kind":"apply",
        "op":{"kind":"join"},"targets":{"kind":"selected","at":{"kind":"input"},
        "picks":{"kind":"unread"}}}})
}

/// Whether `output` states a solid that is joined to earlier bodies, whichever it names.
pub(super) fn joins_a_solid(output: &Value) -> bool {
    output.get("body").and_then(kind) == Some("solid")
        && output.get("boolean").is_some_and(|boolean| {
            kind(boolean) == Some("apply") && boolean.get("op").and_then(kind) == Some("join")
        })
}

/// Whether the states around a stated join show that it merged nothing: its bodies are new.
fn stays_apart(output: &Value, feature: &str, plan: &Plan) -> bool {
    plan.separate_joins.contains(feature) && joins_a_solid(output)
}

fn named_boolean_op(output: &Value, feature: &str, plan: &Plan) -> Result<&'static str, String> {
    let boolean = output.get("boolean").unwrap_or(&Value::Null);
    if kind(boolean) == Some("apply")
        && boolean
            .pointer("/targets/picks/kind")
            .and_then(Value::as_str)
            == Some("named")
    {
        boolean_subset(output, feature, plan)?;
        let mut unscoped = output.clone();
        if let Some(fields) = unscoped.get_mut("boolean").and_then(Value::as_object_mut) {
            fields.remove("targets");
        }
        return required_op(&unscoped);
    }
    required_op(output)
}

/// A join into the input state whose target picks the source does not state.
pub(super) fn unread_join_output(output: &Value) -> bool {
    output.get("boolean").is_some_and(|boolean| {
        kind(boolean) == Some("apply")
            && boolean.get("op").and_then(kind) == Some("join")
            && boolean
                .pointer("/targets/picks/kind")
                .and_then(Value::as_str)
                == Some("unread")
    })
}

/// The operation of a helical sweep. A join with unread targets follows the extrusion rule:
/// it joins the one body a stored input state holds, and it makes a new body only when the
/// timeline has no earlier possible body producer and no stored input state holds a body. A source
/// without stored states has no empty state to show.
pub(super) fn scoped_op(
    output: &Value,
    feature: &str,
    plan: &Plan,
) -> Result<&'static str, String> {
    let boolean = output.get("boolean").unwrap_or(&Value::Null);
    if boolean.get("targets").is_none() {
        return required_op(output);
    }
    if boolean.get("op").and_then(kind) != Some("join") {
        return Err("its helix target bodies are not supported yet for cut or intersect".into());
    }
    coil_op(output, feature, plan)
}

/// The extrusion rule for a coil, which finds its input states through the plan's index.
pub(super) fn coil_op(output: &Value, feature: &str, plan: &Plan) -> Result<&'static str, String> {
    // A coil or helical sweep row has no target list, so a named list must be the whole input.
    if boolean_subset(output, feature, plan)?.is_some() {
        return Err("a Boolean targeting only some input bodies is not supported yet".into());
    }
    target_op(output, feature, plan, || {
        plan.input_states(feature)
            .filter(move |state| super::implicit_input_of(state, feature))
    })
}

const UNIDENTIFIED_TARGET: &str = "its target body could not be identified, and the earlier steps do not prove that only one body exists";

/// How a step takes the only body of its part where the source does not settle the body.
/// The finished shape has to confirm it: another body, also one of another component, could
/// be meant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum OnlyBody {
    /// The step names one target body, and no stored input state settles which one it is.
    Target,
    /// The step joins to an unstated target, before any body of its own component.
    First,
}

impl OnlyBody {
    /// The value of the source property that tells the writer.
    pub(super) fn property(self) -> &'static str {
        match self {
            Self::Target => "target",
            Self::First => "first",
        }
    }
}

/// Whether the steps before `feature` are all read and leave its component exactly one body.
/// A step whose effect on the bodies is not known proves nothing.
fn one_body_before(feature: &str, plan: &Plan) -> bool {
    let Some(position) = plan.positions.get(feature) else {
        return false;
    };
    let mut earlier: Vec<_> = plan
        .positions
        .iter()
        .filter(|(id, at)| *at < position && plan.owners.get(*id) == plan.owners.get(feature))
        .collect();
    earlier.sort_by_key(|(_, at)| **at);
    let mut bodies = 0usize;
    for (id, _) in earlier {
        let Some(row) = plan.features.get(id) else {
            return false;
        };
        let Some(operation) = row.pointer("/definition/operation") else {
            return false;
        };
        if matches!(kind(operation), Some("sketch" | "datum")) || plan.constructions.contains(id) {
            continue;
        }
        match super::suppressed(row) {
            Ok(Some(true)) => continue,
            Ok(Some(false)) => {}
            _ => return false,
        }
        let known = match kind(operation) {
            Some("extrude" | "revolve") if operation.pointer("/value/profile").is_some() => {
                match operation.pointer("/value/output/boolean").and_then(kind) {
                    Some("new_body") => {
                        bodies = bodies.saturating_add(1);
                        true
                    }
                    Some("apply") => bodies == 1,
                    _ => false,
                }
            }
            Some("fillet" | "chamfer" | "hole" | "shell" | "draft" | "pattern" | "mirror") => {
                bodies == 1
            }
            _ => false,
        };
        if !known {
            return false;
        }
    }
    bodies == 1
}

/// The one target that the source names by its own reference. Two targets state more than one
/// body.
fn one_native_target(output: &Value) -> Option<&Value> {
    let targets = output.pointer("/boolean/targets")?;
    if kind(targets) != Some("selected")
        || targets.pointer("/at/kind").and_then(Value::as_str) != Some("input")
        || targets.pointer("/picks/kind").and_then(Value::as_str) != Some("named")
    {
        return None;
    }
    let [pick] = targets.pointer("/picks/value")?.as_array()?.as_slice() else {
        return None;
    };
    (pick.pointer("/target/kind").and_then(Value::as_str) == Some("native")
        && pick.get("witness").is_none())
    .then_some(pick)
}

/// One target body that the source names and the reader could not identify.
fn one_unidentified_target(output: &Value) -> bool {
    one_native_target(output).is_some_and(|pick| pick.get("resolved").is_none())
}

/// One target that the reader resolved to a body. Without a stored input state nothing proves
/// that this body, as the finished part names it, is the one the step changed.
fn one_resolved_target(output: &Value) -> bool {
    one_native_target(output)
        .and_then(|pick| pick.get("resolved")?.as_array())
        .is_some_and(
            |entities| matches!(entities.as_slice(), [entity] if kind(entity) == Some("body")),
        )
}

fn has_input_state(feature: &str, plan: &Plan) -> bool {
    plan.input_topologies
        .iter()
        .any(|state| text(state, "input_of") == Some(feature))
}

/// Whether another component can hold a body beside the feature's own. The component that owns
/// a step does not say whose body the step changes.
fn other_components_may_build(feature: &str, plan: &Plan) -> bool {
    plan.split_out
        || plan.owners.iter().any(|(id, owner)| {
            Some(owner) != plan.owners.get(feature)
                && !plan.constructions.contains(id)
                && !matches!(
                    plan.features
                        .get(id)
                        .and_then(|row| row.pointer("/definition/operation"))
                        .and_then(kind),
                    Some("sketch" | "datum")
                )
        })
}

/// Which body the step takes without the source settling it. A stored input state always
/// decides instead.
pub(super) fn only_body(output: &Value, feature: &str, plan: &Plan) -> Option<OnlyBody> {
    if has_input_state(feature, plan) {
        return None;
    }
    if one_unidentified_target(output) || one_resolved_target(output) {
        // A cut can leave two pieces, and a step kept in another part can add a body: both
        // leave a second solid in the finished part.
        return (plan.final_solids == 1 && one_body_before(feature, plan))
            .then_some(OnlyBody::Target);
    }
    // `extrude_op` asks this for named targets, so only an unread join may ask it back.
    (unread_join_output(output)
        && extrude_op(output, feature, plan) == Ok("new_body")
        && other_components_may_build(feature, plan))
    .then_some(OnlyBody::First)
}

/// Whether a step whose target the reader could not read has only one body to change: every step
/// before it is read, they make its part one body, and the finished part is one solid. The step
/// itself states that it joins, cuts or intersects. An earlier cut that split the body is not seen
/// here, so the writer counts the bodies before the step ([`counts_on_one_body`]).
fn takes_the_only_body(output: &Value, feature: &str, plan: &Plan) -> bool {
    output.get("body") == Some(&json!({"kind":"solid"}))
        && output.pointer("/boolean/targets")
            == Some(&json!({"kind":"selected","at":{"kind":"input"},"picks":{"kind":"unread"}}))
        && plan.final_solids == 1
        && !plan.stored_inputs.contains(feature)
        && !has_input_state(feature, plan)
        && !other_components_may_build(feature, plan)
        && one_body_before(feature, plan)
}

/// Whether the step is written only because [`takes_the_only_body`] holds. The writer keeps it
/// only where a replay of the steps before it ends with one body.
pub(super) fn counts_on_one_body(operation: &Value, feature: &str, plan: &Plan) -> bool {
    // These settle an unread target by rules of their own.
    if matches!(kind(operation), Some("revolve" | "sweep" | "loft")) {
        return false;
    }
    let Some(output) = operation.pointer("/value/output") else {
        return false;
    };
    let boolean = output.get("boolean").unwrap_or(&Value::Null);
    kind(boolean) == Some("apply")
        && matches!(
            boolean.get("op").and_then(kind),
            Some("join" | "cut" | "intersect")
        )
        && takes_the_only_body(output, feature, plan)
}

/// The extrude whose faces a feature may name, and how far the fillets and chamfers between
/// them can have trimmed those faces.
fn shell_producer<'p>(feature: &str, plan: &'p Plan) -> Option<super::dress_up::Producer<'p>> {
    let (id, blends) = sole_earlier_extrude(feature, plan)?;
    // A binder of its own: these dimensions drive nothing in the feature being read.
    let binder = Binder::new(plan.design);
    Some(super::dress_up::Producer {
        id,
        trim: blend_trim(&blends, &binder),
    })
}

/// The one extrude whose body a feature meets: the only step before it that makes a body, and
/// a new one. Fillets and chamfers between them trim that body's faces and leave each on its
/// surface, so they are returned with it. A later step that could move one of its faces rules
/// it out too, as the source states a face's surface only as the design ends.
fn sole_earlier_extrude<'p>(feature: &str, plan: &'p Plan) -> Option<(&'p str, Vec<&'p Value>)> {
    let position = plan.positions.get(feature)?;
    let mut producer = None;
    let mut blends = Vec::new();
    for (id, at) in &plan.positions {
        if id == feature || plan.constructions.contains(id) {
            continue;
        }
        let row = plan.features.get(id)?;
        let operation = row.pointer("/definition/operation")?;
        let kind = kind(operation)?;
        if matches!(kind, "sketch" | "datum") || super::suppressed(row).ok()? == Some(true) {
            continue;
        }
        if matches!(kind, "fillet" | "chamfer") {
            if at < position {
                blends.push(operation);
            }
            continue;
        }
        if at > position {
            if kind != "hole" {
                return None;
            }
        } else if producer.is_none()
            && kind == "extrude"
            && operation
                .pointer("/value/output/boolean/kind")
                .and_then(Value::as_str)
                == Some("new_body")
        {
            producer = Some(id.as_str());
        } else {
            return None;
        }
    }
    Some((producer?, blends))
}

/// The sum of everything `blends` set back from an edge between faces at a right angle, and
/// whether one of those setbacks holds only at a right angle. `None` when any size or law is
/// one this does not read.
fn blend_trim(blends: &[&Value], binder: &Binder<'_>) -> Option<(f64, bool)> {
    let mut trim = (0.0, false);
    for operation in blends {
        let fillet = kind(operation)? == "fillet";
        let value = payload(operation);
        let (rows, typed) = match value.get("sets").and_then(Value::as_array) {
            Some(sets) => (sets, true),
            None => (value.get("groups").and_then(Value::as_array)?, false),
        };
        if rows.is_empty() {
            return None;
        }
        for row in rows {
            let weight = if typed {
                row.pointer("/section/weight")
            } else {
                row.get("tangency_weight").filter(|v| !v.is_null())
            };
            if let Some(weight) = weight {
                if binder.plain(weight).ok()? != 1.0 {
                    return None;
                }
            }
            let section = row.get("section");
            if section
                .and_then(|section| section.get("profile"))
                .is_some_and(|profile| super::json::kind(profile) != Some("circular"))
            {
                return None;
            }
            let law = match (typed, fillet) {
                (true, true) => section?.get("size")?,
                (true, false) => row.get("size")?,
                (false, true) => row.get("radius")?,
                (false, false) => row.get("spec")?,
            };
            let fields = if typed { payload(law) } else { law };
            let read = |dimension: Option<&Value>| {
                let number = binder.number(dimension?).ok()?.abs();
                number.is_finite().then_some(number)
            };
            let one = |name: &str| {
                read(if typed {
                    Some(fields)
                } else {
                    fields.get(name)
                })
            };
            let setback = match (super::json::kind(law)?, fillet) {
                ("radius" | "constant", true) => one("radius")?,
                // No setback of a chord-length fillet exceeds its chord times the corner
                // factor the writer applies.
                ("chord" | "chordal", true) => one("chord_length")?,
                ("distance", false) => one("distance")?,
                ("distances" | "two_distances", false) => {
                    read(fields.get("first"))?.max(read(fields.get("second"))?)
                }
                ("distance_angle", false) => {
                    let angle = binder.angle(fields.get("angle")?).ok()?.abs();
                    if angle >= std::f64::consts::FRAC_PI_2 {
                        return None;
                    }
                    trim.1 = true;
                    read(fields.get("distance"))? * angle.tan().max(1.0)
                }
                _ => return None,
            };
            trim.0 += setback;
        }
    }
    Some(trim)
}

/// Why a target stays unread in a design that can hold bodies of other components.
pub(super) const OTHER_COMPONENTS: &str =
    "its target body isn't stated in the file, and a body of another component could be the target";

/// Whether all steps that can build a body belong to one component. A sketch or datum
/// of another component builds none, so it does not hide whose the saved bodies are.
pub(super) fn one_component_builds(plan: &Plan) -> bool {
    let mut builders = plan.owners.iter().filter(|(id, _)| {
        !plan.constructions.contains(*id)
            && !matches!(
                step_operation(id, plan).and_then(kind),
                Some("sketch" | "datum")
            )
    });
    let first = builders.next().map(|(_, owner)| owner);
    builders.all(|(_, owner)| Some(owner) == first)
}

/// Whether a body of another component can exist beside the feature's own. The component that
/// owns a step does not say whose body the step changes, so such a body can be its target.
pub(super) fn several_components_may_build(plan: &Plan) -> bool {
    plan.split_out || !one_component_builds(plan)
}

/// Whether the Boolean of `output` takes its body from the timeline: the source leaves the
/// targets unread and only one body exists. A sheet result is never taken this way.
pub(super) fn takes_sole_body(output: &Value, feature: &str, plan: &Plan) -> bool {
    output
        .get("body")
        .is_none_or(|body| kind(body) == Some("solid"))
        && output.get("boolean").is_some_and(|boolean| {
            kind(boolean) == Some("apply")
                && boolean
                    .get("targets")
                    .is_some_and(super::hole::unread_input)
        })
        && sole_body_without_state(feature, plan)
}

/// `output` as a revolve, sweep, loft, or primitive reads it: where the stored input state holds
/// exactly one body, the unread target list is dropped, by the same proof as for an extrude. A
/// sheet writes no Boolean, so it keeps its reader's refusal.
pub(super) fn settle_stored_body(output: &Value, feature: &str, plan: &Plan) -> Value {
    if proven_solid_target(output, feature, plan).is_some() {
        super::boolean_scope::unscoped(output)
    } else {
        output.clone()
    }
}

/// The body that [`takes_stored_body`] proves to be the target of `output`. The row carries it
/// beside its Boolean, because the design being written can hold more bodies than the stored
/// state, and the step must not change those.
pub(super) fn proven_target<'p>(output: &Value, feature: &str, plan: &'p Plan) -> Option<&'p str> {
    let boolean = output
        .get("boolean")
        .filter(|boolean| kind(boolean) == Some("apply"))?;
    takes_stored_body(
        boolean,
        plan.input_topologies
            .iter()
            .filter(|state| super::implicit_input_of(state, feature)),
    )
}

/// As [`proven_target`], for the steps whose sheet result writes no Boolean.
pub(super) fn proven_solid_target<'p>(
    output: &Value,
    feature: &str,
    plan: &'p Plan,
) -> Option<&'p str> {
    output
        .get("body")
        .is_none_or(|body| kind(body) == Some("solid"))
        .then(|| proven_target(output, feature, plan))
        .flatten()
}

/// `output` as an extrude, revolve, sweep, or loft reads it: where the only body is the
/// target, the unread target list is dropped, so the Boolean applies to every body there is.
pub(super) fn settle_sole_body(output: &Value, feature: &str, plan: &Plan) -> Value {
    let mut settled = output.clone();
    if takes_sole_body(output, feature, plan) {
        if let Some(boolean) = settled.get_mut("boolean").and_then(Value::as_object_mut) {
            boolean.remove("targets");
        }
    }
    settled
}

/// Whether the timeline alone proves one body before a feature whose source stores no input
/// state. A stored state always decides over the timeline.
///
/// After a possible split the saved bodies confirm one body only if no piece went missing
/// later. The feature itself may remove a piece: it then took that piece as a target, and the
/// writer still requires exactly one rebuilt body before a hole. A later hole may remove a
/// piece that a cut or join left. Where only holes could have split the body, this assumes
/// that no later hole removes one of the pieces completely. A join, sweep, or loft has no such
/// body check in the writer; the comparison with the saved geometry is what catches it there.
pub(super) fn sole_body_without_state(feature: &str, plan: &Plan) -> bool {
    !has_input_state(feature, plan) && sole_body_in_timeline(feature, plan)
}

/// Whether the timeline proves one body before a feature. The caller has to know that no
/// complete stored state decides instead.
pub(super) fn sole_body_in_timeline(feature: &str, plan: &Plan) -> bool {
    let Some(position) = plan.positions.get(feature) else {
        return false;
    };
    if several_components_may_build(plan) {
        return false;
    }
    let Some(before) = stated_bodies(plan, Some(*position)) else {
        return false;
    };
    if before.count != 1 {
        return false;
    }
    // After a possible split a saved sheet may come from a step that states no result form
    // and is counted as a body, so the saved solids no longer show how many pieces there are.
    if before.may_split && plan.saves_sheet && !every_result_states_solid(plan) {
        return false;
    }
    // The saved bodies only contradict or confirm the timeline. They never say how many
    // bodies an earlier step met.
    let all = stated_bodies(plan, None);
    // A general body is not proven to be a solid or a sheet, so it can be one more solid.
    // It never confirms a count: after a possible split it may be one of the pieces.
    let general = plan.saved_general_count;
    match (plan.final_body_count, all) {
        (Some(saved), Some(all)) if before.may_split => {
            // A cut or intersection can itself remove a whole piece.
            !matches!(own_boolean(feature, plan), Some("cut" | "intersect"))
                && general == 0
                && saved == all.count
                // A step that states no result form is counted as a body, though it may have
                // made a surface, saved as a sheet or not saved at all. Next to another body
                // it could then make up for a second piece.
                && (all.count == 1 || every_result_states_solid(plan))
                && later_steps_keep_pieces(*position, !before.split_by_boolean, plan)
        }
        (Some(saved), Some(all)) => saved
            .checked_add(general)
            .is_some_and(|possible| possible <= all.count),
        _ => !before.may_split,
    }
}

/// Whether every step that starts a body states that the body is a solid.
fn every_result_states_solid(plan: &Plan) -> bool {
    plan.positions.keys().all(|id| {
        step_operation(id, plan).is_none_or(|operation| {
            operation.pointer("/value/output/boolean").and_then(kind) != Some("new_body")
                || operation.pointer("/value/output/body").and_then(kind) == Some("solid")
                || thin_loft(operation)
        })
    })
}

/// Whether a step is a thin-wall loft. Its result is a solid wall, not a sheet.
fn thin_loft(operation: &Value) -> bool {
    kind(operation) == Some("loft")
        && operation.pointer("/value/output/body").and_then(kind) == Some("thin")
}

/// The Boolean that a feature applies to the bodies before it.
fn own_boolean<'p>(feature: &str, plan: &'p Plan) -> Option<&'p str> {
    step_operation(feature, plan)?
        .pointer("/value/output/boolean/op")
        .and_then(kind)
}

/// Whether no step after `position` can join two pieces of a body or remove a whole piece, so
/// the saved bodies also count the pieces that a step before `position` left. A hole can remove
/// a small piece, so a later hole counts as safe only where `holes_only` could split the body.
fn later_steps_keep_pieces(position: usize, holes_only: bool, plan: &Plan) -> bool {
    plan.positions
        .iter()
        .filter(|(id, at)| **at > position && !plan.constructions.contains(*id))
        .all(|(id, _)| {
            let Some(operation) = step_operation(id, plan) else {
                return false;
            };
            match kind(operation) {
                Some("sketch" | "datum" | "fillet" | "chamfer") => true,
                Some("hole") => {
                    holes_only
                        || plan
                            .features
                            .get(id)
                            .is_some_and(|row| matches!(super::suppressed(row), Ok(Some(true))))
                }
                Some("extrude" | "revolve" | "sweep" | "loft") => {
                    operation.pointer("/value/output/boolean").and_then(kind) == Some("new_body")
                        || plan
                            .features
                            .get(id)
                            .is_some_and(|row| matches!(super::suppressed(row), Ok(Some(true))))
                }
                _ => false,
            }
        })
}

/// The bodies that the steps of a timeline state.
struct StatedBodies {
    count: usize,
    /// A join, cut, or hole can leave its one body in separate pieces.
    may_split: bool,
    /// A join, cut, or intersection could have done it, not only holes.
    split_by_boolean: bool,
}

/// The bodies that the steps before `end`, or all steps, state. `None` where a step's effect on
/// the bodies is not known, or the source doesn't say whether the step is active.
fn stated_bodies(plan: &Plan, end: Option<usize>) -> Option<StatedBodies> {
    let mut steps: Vec<_> = plan
        .positions
        .iter()
        .filter(|(_, position)| end.is_none_or(|end| **position < end))
        .collect();
    steps.sort_by_key(|(_, position)| **position);
    let mut bodies = StatedBodies {
        count: 0,
        may_split: false,
        split_by_boolean: false,
    };
    for (id, _) in steps {
        let operation = step_operation(id, plan)?;
        // Sketches and datums cannot add a body, suppressed or not.
        if matches!(kind(operation), Some("sketch" | "datum")) || plan.constructions.contains(id) {
            continue;
        }
        if super::suppressed(plan.features.get(id)?).ok()?? {
            continue;
        }
        let builder = match kind(operation)? {
            "extrude" | "revolve" => Some("/value/profile"),
            "sweep" => Some("/value/section"),
            "loft" => Some("/value/sections"),
            _ => None,
        };
        match kind(operation)? {
            _ if builder.is_some_and(|profile| operation.pointer(profile).is_some()) => {
                // A sheet is not a body that a solid Boolean or a hole can take, and the saved
                // count holds solids only.
                if operation
                    .pointer("/value/output/body")
                    .is_some_and(|body| kind(body) != Some("solid"))
                    && !thin_loft(operation)
                {
                    return None;
                }
                let boolean = operation.pointer("/value/output/boolean")?;
                match (kind(boolean)?, boolean.get("op").and_then(kind)) {
                    ("new_body", _) => bodies.count = bodies.count.checked_add(1)?,
                    ("apply", Some("join" | "cut" | "intersect")) if bodies.count == 1 => {
                        bodies.may_split = true;
                        bodies.split_by_boolean = true;
                    }
                    _ => return None,
                }
            }
            "fillet" | "chamfer" if bodies.count == 1 => {}
            "hole" if bodies.count == 1 => bodies.may_split = true,
            "pattern" if bodies.count == 1 => {
                bodies.split_by_boolean |= mirrored_change(id, operation, plan)?;
                bodies.may_split = true;
            }
            _ => return None,
        }
    }
    Some(bodies)
}

/// A Creo mirrored copy repeats a join, a cut or a hole on the body its source changed, so it
/// starts no body and may leave that one body in pieces. The result says whether a Boolean is
/// repeated. `None` where the step is another pattern, or a seed is another step.
fn mirrored_change(id: &str, operation: &Value, plan: &Plan) -> Option<bool> {
    let layout = operation.pointer("/value/layout").and_then(kind);
    if !id.starts_with("creo:") || layout != Some("mirror") {
        return None;
    }
    let seeds = operation
        .pointer("/value/seeds/features/picks/value")?
        .as_array()
        .filter(|seeds| !seeds.is_empty())?;
    let mut by_boolean = false;
    for seed in seeds {
        let source = seed.pointer("/target/value")?.as_str()?;
        if plan.positions.get(source)? >= plan.positions.get(id)? {
            return None;
        }
        let source = step_operation(source, plan)?;
        match kind(source)? {
            "hole" => {}
            "extrude" | "revolve" | "sweep" | "loft"
                if matches!(
                    source.pointer("/value/output/boolean/op").and_then(kind),
                    Some("join" | "cut")
                ) =>
            {
                by_boolean = true;
            }
            _ => return None,
        }
    }
    Some(by_boolean)
}

fn step_operation<'p>(id: &str, plan: &'p Plan) -> Option<&'p Value> {
    plan.features.get(id)?.pointer("/definition/operation")
}

/// An unread join is unambiguous only before any possible body-producing feature.
/// Unknown earlier operations count as possible bodies; never infer emptiness from
/// a failed projection or from missing topology caches.
pub(super) fn extrude_op(
    output: &Value,
    feature: &str,
    plan: &Plan,
) -> Result<&'static str, String> {
    target_op(output, feature, plan, || {
        plan.input_topologies
            .iter()
            .filter(move |state| super::implicit_input_of(state, feature))
    })
}

/// The one body that the input state in `states` holds, where the target of `boolean` is unread
/// and there is no other state, so only that body can be meant.
fn takes_stored_body<'a>(
    boolean: &Value,
    mut states: impl Iterator<Item = &'a Value>,
) -> Option<&'a str> {
    if boolean.get("targets")
        != Some(&json!({"kind":"selected","at":{"kind":"input"},"picks":{"kind":"unread"}}))
    {
        return None;
    }
    let (Some(input), None) = (states.next(), states.next()) else {
        return None;
    };
    match input.get("bodies")?.as_array()?.as_slice() {
        [Value::String(body)] if body != super::states::OMITTED_BODIES => Some(body),
        _ => None,
    }
}

/// `states` yields every stored input state of `feature`.
fn target_op<'a, I: Iterator<Item = &'a Value>>(
    output: &Value,
    feature: &str,
    plan: &Plan,
    states: impl Fn() -> I,
) -> Result<&'static str, String> {
    let Some(boolean) = output.get("boolean") else {
        return required_op(output);
    };
    if boolean
        .pointer("/targets/picks/kind")
        .and_then(Value::as_str)
        == Some("named")
        && kind(boolean) == Some("apply")
    {
        boolean_subset(output, feature, plan)?;
        let mut unscoped = output.clone();
        if let Some(fields) = unscoped.get_mut("boolean").and_then(Value::as_object_mut) {
            fields.remove("targets");
        }
        return required_op(&unscoped);
    }
    if kind(boolean) == Some("apply") {
        if let Some(op @ ("join" | "cut" | "intersect")) = boolean.get("op").and_then(kind) {
            if takes_stored_body(boolean, states()).is_some()
                || takes_the_only_body(output, feature, plan)
            {
                return Ok(match op {
                    "join" => "join",
                    "cut" => "cut",
                    _ => "intersect",
                });
            }
        }
    }
    if !unread_join_output(output) {
        return required_op(output);
    }
    if reads_join_proof(output) && plan.proven_joins.contains_key(feature) {
        return Ok("join");
    }
    let refusal = "unread join targets are not supported yet when an earlier body may exist";
    let cached_body = plan.input_states(feature).any(|state| {
        state
            .get("bodies")
            .and_then(Value::as_array)
            .is_some_and(|b| !b.is_empty())
    });
    if !plan.positions.contains_key(feature)
        || plan.after_possible_body.contains(feature)
        || plan.stored_inputs.contains(feature)
        || cached_body
    {
        return Err(refusal.into());
    }
    if output.get("body") != Some(&json!({"kind":"solid"}))
        || boolean
            != &json!({"kind":"apply", "op":{"kind":"join"},
            "targets":{"kind":"selected","at":{"kind":"input"},"picks":{"kind":"unread"}}})
    {
        return Err("unread join targets with these output settings are not supported yet".into());
    }
    Ok("new_body")
}

/// `output` as a revolve, loft or sweep reads it: a join with unread targets and no body before
/// it makes the first body, by the same proof as for an extrude, and a join that merged nothing
/// makes new ones. Every other output is returned
/// as stated, so it keeps its reader's refusal.
pub(super) fn first_body_output(output: &Value, feature: &str, plan: &Plan) -> Value {
    if stays_apart(output, feature, plan)
        || reads_join_proof(output) && extrude_op(output, feature, plan) == Ok("new_body")
    {
        new_solid()
    } else {
        output.clone()
    }
}

/// The output of a step that makes a solid of its own.
fn new_solid() -> Value {
    json!({"body":{"kind":"solid"},"boolean":{"kind":"new_body"}})
}

/// Whether the output is a solid. A form the design leaves unstated is left unstated.
fn solid(output: &Value) -> Result<Option<bool>, String> {
    match output.get("body").and_then(kind) {
        None => Ok(None),
        Some("solid") => Ok(Some(true)),
        Some("sheet") => Ok(Some(false)),
        Some(other) => Err(format!("a {other} result is not projected yet")),
    }
}

/// Whether the design states a value: present, and not null or empty.
pub(super) fn stated(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::String(text) => !text.is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(fields) => !fields.is_empty(),
        _ => true,
    }
}

/// Refuses every stated operand outside `known`, the operand keys the projection understands
/// for the operation. A key in `named` is refused with its own description; any other stated
/// key is refused by name, so an operand added to the design later is refused, not ignored.
pub(super) fn refuse_stated(
    operation: &Value,
    known: &[&str],
    named: &[(&str, &str)],
) -> Result<(), String> {
    let Some(fields) = operation.as_object() else {
        return Err("its operation is malformed".to_owned());
    };
    if operation
        .pointer("/resolution/reason")
        .and_then(Value::as_str)
        == Some("conflicting_identities")
    {
        return Err(super::native_picks::DISAGREEMENT.to_owned());
    }
    for (key, what) in named {
        if fields.get(*key).is_some_and(stated) {
            return Err(format!("it states {what}{NOT_PROJECTED}"));
        }
    }
    for (key, value) in fields {
        if !known.contains(&key.as_str()) && stated(value) {
            let setting = refusal_value(key, value)
                .map(|setting| format!(" ({setting})"))
                .unwrap_or_default();
            return Err(format!("it states {key}{setting}{NOT_PROJECTED}"));
        }
    }
    Ok(())
}

/// The setting to show beside a refused operand. People share these reports, so only a boolean,
/// the tag of a `{kind, value}` operand and the keyword of an operand that holds one are shown.
/// Any other string may be a name or an id, and a payload, array or number may be the design's.
fn refusal_value<'a>(key: &str, value: &'a Value) -> Option<&'a str> {
    let keyword = match value {
        Value::Bool(true) => return Some("true"),
        Value::Bool(false) => return Some("false"),
        Value::String(keyword)
            if matches!(
                key,
                "mode" | "kind" | "method" | "side" | "direction" | "shape" | "law" | "corner"
            ) =>
        {
            keyword.as_str()
        }
        // A record with fields of its own may use `kind` for a source's text.
        Value::Object(fields)
            if fields
                .keys()
                .all(|field| matches!(field.as_str(), "kind" | "value")) =>
        {
            kind(value)?
        }
        _ => return None,
    };
    // The design layer writes its keywords in snake case.
    (keyword.len() <= 40
        && keyword.starts_with(|first: char| first.is_ascii_lowercase())
        && keyword
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_'))
    .then_some(keyword)
}

/// The operand keys of an extrusion that the projection reads or ignores by design.
pub(super) const EXTRUDE_KEYS: &[&str] = &[
    "profile",
    "direction",
    "origin",
    "span",
    "draft",
    "output",
    "native_options",
    "source_settings",
    "outside",
    "native",
];

/// The operand keys of a revolution that the projection reads or ignores by design.
pub(super) const REVOLVE_KEYS: &[&str] = &[
    "profile",
    "axis",
    "span",
    "output",
    "native_options",
    "source_settings",
    "native",
];

/// Face profiles retain their input membership proof; sketch profiles retain their carrier.
// Preserve an explicitly native profile as a refusal operand, rather than losing
// the entire extrude and the stored-body fallback diagnostics with it.
fn native_profile(selection: &Value) -> Option<Value> {
    if selection.pointer("/at/kind")?.as_str()? != "input" || selection.get("native").is_some() {
        return None;
    }
    let picks = selection.get("picks")?;
    if kind(picks) != Some("named") {
        return None;
    }
    let picks = payload(picks).as_array()?;
    if picks.len() != 1 {
        return None;
    }
    let pick = picks.first()?;
    // Only the target and the source's name for it: resolved identities, contexts and
    // domains are other operands, which a bare native profile would lose.
    if pick
        .as_object()?
        .keys()
        .any(|key| !matches!(key.as_str(), "target" | "native"))
    {
        return None;
    }
    let text = super::json::native_pick_text(pick)?;
    // Some readers retain the complete historical operand in a native pick.
    // Keep its stored state and fallback names rather than substituting input topology.
    if text.len() <= 100_000 {
        if let Ok(value) = serde_json::from_str::<Value>(text) {
            if kind(&value) == Some("historical_faces")
                && value.pointer("/value/state").is_some_and(Value::is_string)
                && value
                    .pointer("/value/faces")
                    .and_then(Value::as_array)
                    .is_some_and(|faces| {
                        !faces.is_empty()
                            && faces.len() <= 10_000
                            && faces.iter().all(Value::is_string)
                    })
                && value
                    .pointer("/value/native")
                    .and_then(Value::as_array)
                    .is_some_and(|names| {
                        names.len() <= 10_000 && names.iter().all(Value::is_string)
                    })
            {
                return Some(value);
            }
        }
    }
    Some(json!({"kind":"native","value":text}))
}

// A bare feature-result pick names its producer, not a sketch inferred from it.
// Preserve that identity so the mapper checks its earlier active planar mapping.
fn feature_profile(selection: &Value) -> Option<&str> {
    if selection.as_object()?.len() != 2
        || selection.pointer("/at/kind")?.as_str()? != "input"
        || selection.pointer("/picks/kind")?.as_str()? != "named"
    {
        return None;
    }
    let [pick] = selection.pointer("/picks/value")?.as_array()?.as_slice() else {
        return None;
    };
    if !super::pick::states_only(pick, super::pick::NAME_AND_WITNESS) {
        return None;
    }
    let target = pick.get("target")?;
    (kind(target) == Some("feature_result"))
        .then(|| payload(target).as_str())
        .flatten()
}

/// Whether the first pick states only the sketch it lies in, and no pick states a resolution.
fn states_only_a_sketch(selection: &Value) -> bool {
    let Some(picks) = selection.pointer("/picks/value").and_then(Value::as_array) else {
        return false;
    };
    picks.first().is_some_and(|p| {
        p.pointer("/target/value/within/kind")
            .and_then(Value::as_str)
            == Some("sketch")
            && p.pointer("/target/kind").and_then(Value::as_str) == Some("native")
    }) && picks
        .iter()
        .all(|p| p.get("resolved").is_none_or(Value::is_null))
}

/// A surface is swept from curves, which a pick of the sketch alone does not name.
fn refuse_surface_of_unnamed_curves(
    selection: Option<&Value>,
    output: &Value,
) -> Result<(), String> {
    if matches!(solid(output), Ok(Some(false))) && selection.is_some_and(states_only_a_sketch) {
        return Err(
            "its surface profile does not state which sketch curves it uses; this is not supported yet"
                .into(),
        );
    }
    Ok(())
}

// A native token is opaque. Only an explicit within-sketch identity can use
// complete sketch geometry, and the normal carrier proof still applies.
pub(super) fn native_sketch_profile(
    selection: &Value,
    feature: &str,
    plan: &Plan,
    sketches: &Sketches<'_>,
) -> Result<Option<Value>, String> {
    // Existing whole-sketch picks can carry trailing native annotations, and stated
    // resolutions and stored historical faces have their own proofs.
    if !states_only_a_sketch(selection)
        || native_profile(selection).is_some_and(|v| kind(&v) == Some("historical_faces"))
    {
        return Ok(None);
    }
    let picks = selection
        .pointer("/picks/value")
        .and_then(Value::as_array)
        .ok_or("its profile is not a named pick")?;
    if selection.pointer("/at/kind").and_then(Value::as_str) != Some("input") {
        return Err("its profile is read in a state other than its input".into());
    }
    let refusal = "its native sketch profile has an unsupported selection context";
    if picks.len() > 256 {
        return Err(
            "its native sketch profile has more than 256 picks, which is not supported yet".into(),
        );
    }
    if selection != &json!({"at":{"kind":"input"},"picks":{"kind":"named","value":picks}}) {
        return Err(refusal.into());
    }
    let mut normalized = Vec::new();
    for pick in picks {
        if pick.as_object().is_none_or(|p| {
            p.keys()
                .any(|k| !["target", "native", "witness"].contains(&k.as_str()))
        }) {
            return Err(refusal.into());
        }
        let target = pick.get("target").ok_or(refusal)?;
        if target.as_object().is_none_or(|t| t.len() != 2) {
            return Err(refusal.into());
        }
        if kind(target) != Some("native") {
            return Err(refusal.into());
        }
        let value = payload(target);
        if value
            .as_object()
            .is_none_or(|v| v.len() != 1 || !v.contains_key("within"))
        {
            return Err(refusal.into());
        }
        let within = value.get("within").ok_or(refusal)?;
        if kind(within) != Some("sketch") || within.as_object().is_none_or(|w| w.len() != 2) {
            return Err(refusal.into());
        }
        let sketch = payload(within)
            .as_str()
            .and_then(|id| sketches.resolve(id))
            .ok_or("reading this profile sketch reference is not supported yet")?;
        carrier(sketch, feature, plan, sketches)?;
        let region = match sketches.native_region(sketch, pick.get("witness")) {
            Ok(region) => region,
            Err(reason) => {
                let counted = |reason: String| match sketches.closed_regions(sketch) {
                    Some(count) if count > 1 => {
                        format!("{reason}; the sketch has {count} closed regions")
                    }
                    _ => reason,
                };
                match (pick.get("witness"), plan.made_flats.get(feature)) {
                    // The source can state the curves around the region and not name it.
                    (Some(witness), _) => sketches
                        .witnessed_region(sketch, witness)?
                        .ok_or_else(|| counted(reason))?,
                    // The end face the feature left still shows which outline it took.
                    (None, Some(flats)) if picks.len() == 1 => {
                        sketches.outlined_region(sketch, flats).map_err(|why| {
                            counted(format!(
                                "{reason}; the feature's stored result does not name one either: {why}"
                            ))
                        })?
                    }
                    _ => return Err(counted(reason)),
                }
            }
        };
        let row =
            json!({"target":{"kind":"sketch_region","value":{"sketch":sketch,"region":region}}});
        // Several source names can lie in one region; state it once.
        if !normalized.contains(&row) {
            normalized.push(row);
        }
    }
    Ok(Some(
        json!({"at":{"kind":"input"},"picks":{"kind":"named","value":normalized}}),
    ))
}

/// An indirectly named sketch profile restated as ordinary sketch picks.
fn restated_profile(
    selection: &Value,
    feature: &str,
    plan: &Plan,
    sketches: &Sketches<'_>,
) -> Result<Option<Value>, String> {
    if let Some(restated) = native_sketch_profile(selection, feature, plan, sketches)? {
        return Ok(Some(restated));
    }
    let resolves_to_a_sketch =
        super::json::rows(selection.get("picks").unwrap_or(&Value::Null), "value").any(|p| {
            super::json::rows(p, "resolved")
                .any(|r| matches!(kind(r), Some("sketch" | "sketch_region" | "sketch_entity")))
        });
    if !resolves_to_a_sketch {
        return Ok(None);
    }
    if super::json::rows(selection.get("picks").unwrap_or(&Value::Null), "value")
        .any(|pick| resolves_outside_its_sketch(pick, sketches))
    {
        return Err(
            "its resolved profile is not in the sketch its pick names; this is not supported yet"
                .into(),
        );
    }
    let Some(super::profile_reference::Resolved::Sketch(mut restated)) =
        super::profile_reference::resolve(selection)?
    else {
        return Ok(None);
    };
    for pick in restated
        .pointer_mut("/picks/value")
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
    {
        let sketch = pick
            .pointer("/target/value/sketch")
            .and_then(Value::as_str)
            .and_then(|id| sketches.resolve(id));
        if let (Some(sketch), Some(region)) = (sketch, pick.pointer_mut("/target/value/region")) {
            *region = sketches.bounded_region(sketch, region)?;
        }
    }
    Ok(Some(restated))
}

/// Whether a pick names one sketch and its stated resolution lies in another.
fn resolves_outside_its_sketch(pick: &Value, sketches: &Sketches<'_>) -> bool {
    let Some(within) = pick
        .pointer("/target/value/within")
        .filter(|w| kind(w) == Some("sketch"))
    else {
        return false;
    };
    let Some(named) = payload(within).as_str().and_then(|id| sketches.resolve(id)) else {
        return false;
    };
    super::json::rows(pick, "resolved").any(|row| {
        let sketch = match kind(row) {
            Some("sketch") => payload(row).as_str().and_then(|id| sketches.resolve(id)),
            Some("sketch_region") => {
                text(payload(row), "sketch").and_then(|id| sketches.resolve(id))
            }
            Some("sketch_entity") => payload(row).as_str().and_then(|id| sketches.sketch_of(id)),
            _ => None,
        };
        sketch.is_some_and(|sketch| sketch != named)
    })
}

/// Whether the picks are faces known only by their stored surface. A list with a sketch pick
/// is not: the sketch reader takes it as a whole, or refuses it as a whole.
fn witnessed_faces(selection: &Value) -> bool {
    selection
        .pointer("/picks/value")
        .and_then(Value::as_array)
        .is_some_and(|picks| {
            picks
                .iter()
                .any(|pick| pick.pointer("/witness/surface").is_some())
                && !picks.iter().any(|pick| {
                    pick.pointer("/target/kind")
                        .and_then(Value::as_str)
                        .is_some_and(|kind| kind.starts_with("sketch"))
                })
        })
}

fn profile_target_reason(selection: &Value, reason: String) -> String {
    let kinds: std::collections::BTreeSet<_> = selection
        .pointer("/picks/value")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|pick| {
            pick.pointer("/target/kind")
                .and_then(Value::as_str)
                .unwrap_or("unstated")
        })
        .collect();
    format!(
        "its profile targets ({}) are not supported yet: {reason}",
        kinds.into_iter().collect::<Vec<_>>().join(", ")
    )
}

/// A feature's profile. `several` says that it takes one stated boundary that is several
/// regions side by side.
pub(super) fn swept_profile(
    selection: Option<&Value>,
    feature: &str,
    plan: &Plan,
    sketches: &Sketches<'_>,
    several: bool,
) -> Result<(Value, Vec<String>), String> {
    if let Some(selected) = plan.spatial_profiles.selection(feature, plan) {
        return selected;
    }
    if let Some(producer) = selection.and_then(feature_profile) {
        return Ok((
            json!({"kind":"feature","value":producer}),
            vec![producer.to_owned()],
        ));
    }
    if let Some(restated) = selection
        .map(|s| restated_profile(s, feature, plan, sketches))
        .transpose()?
        .flatten()
    {
        return swept_profile(Some(&restated), feature, plan, sketches, several);
    }
    if let Some(native) = selection.and_then(native_profile) {
        return Ok((native, Vec::new()));
    }
    if selection
        .and_then(|v| v.pointer("/picks/value"))
        .and_then(Value::as_array)
        .is_some_and(|picks| picks.iter().any(|pick| pick.get("resolved").is_some()))
    {
        let faces = super::body::historical(selection, feature, plan)?;
        super::body::require_planar(&faces, feature, plan)?;
        return Ok((faces, Vec::new()));
    }
    if let Some(selection) = selection.filter(|selection| witnessed_faces(selection)) {
        let faces = extent::plan_input_faces(selection, feature, plan)
            .map_err(|reason| profile_target_reason(selection, reason))?;
        return Ok((faces, Vec::new()));
    }
    let (sketch, carrier) = profile(selection, feature, plan, sketches)?;
    let selection = sketches.profile_selection(selection.unwrap_or(&Value::Null), sketch)?;
    let mut selected = sketches.selected_regions(&selection, sketch, several);
    // A failed boundary proof is not an editable sweep operand. Retain its
    // specific refusal instead of counting the feature as successfully projected.
    if let Some(region) = selected
        .pointer("/value/regions")
        .and_then(Value::as_array)
        .and_then(|regions| {
            regions
                .iter()
                .find(|region| kind(region) == Some("unresolved"))
        })
    {
        return Err(region
            .get("reason")
            .and_then(Value::as_str)
            .unwrap_or("its selected region boundary is not resolved")
            .to_owned());
    }

    // Complete, hole-free boundaries use the legacy profile mapper's nesting proof,
    // regardless of the curve kinds. Trimmed regions retain their boundary proof.
    selected = super::sketch::whole_loops_as_profiles(selected);
    Ok((selected, vec![carrier.to_owned()]))
}

/// One selected region that states no hole, or one selected whole loop, has no
/// inner loop to taper. Other profiles still need a stated hole policy.
fn draft_profile_has_no_holes(profile: &Value) -> bool {
    let profile = if kind(profile) == Some("planar") {
        payload(profile)
    } else {
        profile
    };
    match kind(profile) {
        Some("sketch_profiles") => profile
            .pointer("/value/profiles")
            .and_then(Value::as_array)
            .is_some_and(|profiles| {
                profiles.len() == 1 && profiles.first().and_then(Value::as_u64).is_some()
            }),
        // Several regions can nest into a ring, so only one is proven.
        Some("sketch_regions") => profile
            .pointer("/value/regions")
            .and_then(Value::as_array)
            .is_some_and(|regions| {
                let [region] = regions.as_slice() else {
                    return false;
                };
                let holes = match kind(region) {
                    Some("loops") => region.get("holes"),
                    Some("trimmed") => region.get("hole_boundaries"),
                    _ => None,
                };
                holes.and_then(Value::as_array).is_some_and(Vec::is_empty)
            }),
        _ => false,
    }
}

/// Restates an extrude's taper on the sides of its projected extent.
///
/// `may_omit_holes` lets a source that states nothing about inner loops through; the writer
/// then has to prove that the profile has none.
fn extrude_draft(
    draft: &Value,
    span: Option<&Value>,
    row: &mut Map<String, Value>,
    binder: &Binder<'_>,
    may_omit_holes: bool,
) -> Result<(), String> {
    const NO_EXTENT: &str = "a taper on this extent is not supported yet";
    let _: cadmpeg_ir::design::ops::swept::ExtrudeDraft = serde_json::from_value(draft.clone())
        .map_err(|error| format!("its taper is not completely readable: {error}"))?;
    match draft.get("neutral").and_then(Value::as_str) {
        Some("origin") => {}
        Some(_) => {
            return Err("a taper measured from the extrude's start limit, which is its neutral plane, is not supported yet".into())
        }
        None => return Err("its taper does not state a neutral plane".into()),
    }
    match draft.pointer("/holes/kind").and_then(Value::as_str) {
        Some("with_region") => {}
        Some("with_outer") => {
            row.insert("inner_wire_taper".into(), json!("same_as_outer"));
        }
        None if row.get("profile").is_some_and(draft_profile_has_no_holes) => {}
        None if may_omit_holes => {
            row.insert("inner_wire_taper".into(), json!("unstated"));
        }
        None => {
            return Err(
                "its taper does not state how inner loops taper; this is not supported yet".into(),
            )
        }
        Some(_) => {
            return Err(
                "a taper that gives inner loops their own angles is not supported yet".into(),
            )
        }
    }
    // CADIR's positive draft narrows material; the writer's positive taper grows it
    // outward. Convert the convention once for each travel side.
    let angle = |key: &str| {
        draft
            .get(key)
            .map(|value| binder.angle(value).map(|angle| 0.0 - angle))
            .transpose()
    };
    let (to_end, to_start) = (angle("end")?, angle("start")?);
    let span = span.ok_or("a taper on an extrude with no resolved span is not supported yet")?;
    let from_start = span.pointer("/end/kind").and_then(Value::as_str) == Some("at_origin");
    let extent = row
        .get_mut("extent")
        .and_then(Value::as_object_mut)
        .ok_or(NO_EXTENT)?;
    let drafted = |side: Option<Value>, angle: f64| -> Result<Value, String> {
        let mut side = side.ok_or(NO_EXTENT)?;
        side.as_object_mut()
            .ok_or(NO_EXTENT)?
            .insert("draft".into(), json!(angle));
        Ok(side)
    };
    match extent.get("kind").and_then(Value::as_str) {
        Some("one_sided") => {
            if !from_start
                && span.pointer("/end/kind").and_then(Value::as_str) == Some("amount")
                && binder.number(span.pointer("/end/value").ok_or(NO_EXTENT)?)? <= 0.0
            {
                return Err("a taper against the profile normal is not supported yet".into());
            }
            let angle = if from_start { to_start } else { to_end };
            let side = drafted(
                extent.remove("side"),
                angle.ok_or("its taper angle is not resolved")?,
            )?;
            extent.insert("side".into(), side);
        }
        Some("symmetric") => {
            let angle = to_end.ok_or("its taper angle is not resolved")?;
            let side = extent.remove("side");
            // Two unbounded ends that each state a taper stay independent sides.
            match to_start {
                Some(other) if span.get("kind").and_then(Value::as_str) == Some("between") => {
                    extent.insert("kind".into(), json!("two_sided"));
                    extent.insert("first".into(), drafted(side.clone(), angle)?);
                    extent.insert("second".into(), drafted(side, other)?);
                }
                _ => {
                    extent.insert("side".into(), drafted(side, angle)?);
                }
            }
        }
        Some("two_sided") => {
            let first = drafted(extent.remove("first"), to_end.unwrap_or(0.0))?;
            let second = drafted(extent.remove("second"), to_start.unwrap_or(0.0))?;
            extent.insert("first".into(), first);
            extent.insert("second".into(), second);
        }
        _ => return Err(NO_EXTENT.into()),
    }
    Ok(())
}

/// Fusion's draft angles, kept as options where the reader has not settled which way they lean:
/// on a cut, and on an extrude that starts away from its sketch plane.
const UNSETTLED_DRAFTS: [&str; 2] = ["f3d:TaperAngle", "f3d:Side2TaperAngle"];

/// The draft those options describe, read as on an extrude from its sketch plane: a positive
/// angle grows the section along the travel. It is only a reading, so the row it goes into must
/// ask the writer to prove it on the stored result.
fn unsettled_draft(operation: &Value, binder: &Binder<'_>) -> Result<Option<Value>, String> {
    let Some(options) = operation.get("native_options").and_then(Value::as_object) else {
        return Ok(None);
    };
    let [first, second] = UNSETTLED_DRAFTS.map(|key| match options.get(key) {
        None => Ok(0.0),
        Some(option) if kind(option) == Some("angle") => binder.number(payload(option)),
        Some(_) => Err("its draft angle is not resolved".to_owned()),
    });
    let (first, second) = (first?, second?);
    if first == 0.0 && second == 0.0 {
        return Ok(None);
    }
    if operation.get("draft").is_some() {
        return Err("it states its draft twice, which is not supported yet".into());
    }
    // CADIR's positive draft narrows.
    let angle = |angle: f64| json!({"kind": "literal", "value": 0.0 - angle});
    let mut draft = json!({"end": angle(first), "neutral": "origin",
        "holes": {"kind": "with_region"}});
    if second != 0.0 {
        if let Some(fields) = draft.as_object_mut() {
            fields.insert("start".to_owned(), angle(second));
        }
    }
    Ok(Some(draft))
}

/// Name the unsupported wire variant and schema fields, without operand values.
pub(super) fn extrusion_direction_refusal(direction: &Value) -> String {
    let fields = |value: &Value| {
        let mut names = value
            .as_object()
            .map(|fields| fields.keys().map(String::as_str).collect::<Vec<_>>())
            .unwrap_or_default();
        names.sort_unstable();
        names.join(", ")
    };
    format!(
        "its extrusion direction kind {} is not supported yet (fields: [{}]; payload fields: [{}])",
        kind(direction).unwrap_or("unstated"),
        fields(direction),
        fields(payload(direction)),
    )
}

/// Normalize without overflowing or underflowing the source vector's length.
fn extrusion_unit(v: [f64; 3]) -> Result<[f64; 3], String> {
    if !v.iter().all(|part| part.is_finite()) {
        return Err("its extrusion vector or profile normal is not supported yet".into());
    }
    let scale = v
        .iter()
        .fold(0.0_f64, |largest, part| largest.max(part.abs()));
    if scale == 0.0 {
        return Err("its extrusion vector or profile normal is not supported yet".into());
    }
    let scaled = v.map(|part| part / scale);
    let [x, y, z] = scaled;
    let length = x.hypot(y).hypot(z);
    Ok(scaled.map(|part| part / length))
}

/// Material side, seen along the first listed curve of a chain as it is stored, with the
/// profile's normal toward the viewer.
const OPEN_PROFILE_SIDE: &str = "solidedge:open-profile-side";

/// The corners of the box of the body after an open protrusion of an older part, in millimeters.
const BODY_BOX: [&str; 2] = ["solidedge:body-box-min", "solidedge:body-box-max"];

/// Keeps what the source stores about an open join: the writer checks the join against it. An
/// option that is not stated as described here says nothing.
fn open_join_evidence(operation: &Value, row: &mut Map<String, Value>) {
    let Some(options) = operation.get("native_options") else {
        return;
    };
    let [low, high] = BODY_BOX.map(|key| {
        options
            .get(key)
            .filter(|option| kind(option) == Some("point"))
            .and_then(|option| vector(payload(option)))
    });
    if let Some((low, high)) = low.zip(high) {
        if low.iter().zip(high).all(|(low, high)| *low < high) {
            row.insert("body_box".to_owned(), json!([low, high]));
        }
    }
}

/// Never discard a stated material side while mapping a sweep as closed loops.
fn open_profile_side(operation: &Value) -> Result<Option<&str>, String> {
    let Some(side) = operation
        .get("native_options")
        .and_then(|options| options.get(OPEN_PROFILE_SIDE))
    else {
        return Ok(None);
    };
    let side = (kind(side) == Some("text")
        && side.pointer("/value/kind").and_then(Value::as_str) == Some("literal"))
    .then(|| side.pointer("/value/value").and_then(Value::as_str))
    .flatten();
    if !matches!(side, Some("left" | "right")) {
        return Err(
            "its open profile material side is not resolved; keep the original geometry".into(),
        );
    }
    let output = operation.get("output").unwrap_or(&Value::Null);
    if !matches!(operation_of(output)?, Some("cut" | "join")) {
        return Err("an open profile new body is not supported yet: it needs a closed boundary; keep the original geometry".into());
    }
    Ok(side)
}

/// Whether nesting the closed loops of the profile alternately, as the mapper does, is what the
/// operation states. Where one level of holes is all it allows, that is so for a whole sketch
/// without an island in a hole.
fn nests_alternately(operation: &Value, sketches: &Sketches<'_>) -> bool {
    match operation.get("loops").and_then(Value::as_str) {
        Some("alternate") => true,
        Some("one_level") => {
            let picks = operation
                .pointer("/profile/picks/value")
                .and_then(Value::as_array)
                .map(Vec::as_slice);
            let Some([pick]) = picks else {
                return false;
            };
            pick.pointer("/target/kind").and_then(Value::as_str) == Some("sketch")
                && pick
                    .pointer("/target/value")
                    .and_then(Value::as_str)
                    .is_some_and(|sketch| sketches.has_no_island(sketch))
        }
        _ => false,
    }
}

pub(super) fn extrude(
    operation: &Value,
    feature: &str,
    plan: &Plan,
    sketches: &Sketches<'_>,
    binder: &Binder<'_>,
) -> Projection {
    extrude_of(operation, None, feature, plan, sketches, binder)
}

/// An extrude whose wall follows `curves` when they are stated. `operation` then names their
/// whole sketch for its plane alone: the other curves of the sketch are not part of the step, so
/// how they nest says nothing about it.
fn extrude_of(
    operation: &Value,
    curves: Option<Value>,
    feature: &str,
    plan: &Plan,
    sketches: &Sketches<'_>,
    binder: &Binder<'_>,
) -> Projection {
    let sketch_of = if curves.is_some() {
        profile_sketch
    } else {
        profile
    };
    let open_side = open_profile_side(operation)?.map(str::to_owned);
    let mut operation = operation.clone();
    if nests_alternately(&operation, sketches) {
        if let Some(fields) = operation.as_object_mut() {
            fields.remove("loops");
        }
    }
    if feature.starts_with("onshape:") {
        if let (Some(whole), Some(fields)) = (
            super::split::whole_sheet_profile(&operation, sketches),
            operation.as_object_mut(),
        ) {
            fields.insert("profile".into(), whole);
        }
    }
    let operation = &operation;
    if let Some(mode) = operation.get("mode").filter(|v| !v.is_null()) {
        let name = mode.as_str().or_else(|| kind(mode)).unwrap_or("unresolved");
        return Err(format!(
            "its extrusion mode {name:.80} is not supported yet; its equivalence to a SolidCraft extrusion is not established"
        ));
    }
    refuse_stated(
        operation,
        EXTRUDE_KEYS,
        &[
            ("loops", "a loop nesting"),
            ("fit", "a profile fit"),
            ("sheet_cut", "a sheet cut"),
        ],
    )?;
    refuse_surface_of_unnamed_curves(
        operation.get("profile"),
        operation.get("output").unwrap_or(&Value::Null),
    )?;
    let settled = match curves {
        Some(curves) => {
            let (_, carrier) = sketch_of(operation.get("profile"), feature, plan, sketches)?;
            Some((curves, vec![carrier.to_owned()]))
        }
        None => unsettled_parts(
            operation.get("profile"),
            feature,
            plan,
            sketches,
            plan.stored_regions.get(feature),
        )?,
    };
    let operation = &match settled {
        Some(_) => operation.clone(),
        None => with_sole_region(operation, sketches, plan.stored_regions.get(feature))?,
    };
    // A profile the source did not read is an unresolved profile, as for a revolve: the
    // mapper names it, and may stand in the stored result when the source proves the sketch
    // absent from its design.
    let (selected, dependencies) = match settled {
        Some(found) => found,
        None => match operation.get("profile") {
            Some(profile)
                if profile.pointer("/picks/kind").and_then(Value::as_str) == Some("unread") =>
            {
                (json!({"kind": "unresolved"}), Vec::new())
            }
            profile => match profile
                .filter(|_| plan.unevaluated.contains(feature))
                .and_then(super::carrier::faces)
                .transpose()?
            {
                Some(face) => {
                    if face
                        .pointer("/value/faces")
                        .and_then(Value::as_array)
                        .is_none_or(|faces| faces.len() != 1)
                    {
                        return Err(
                        "an extrude of several faces the design states only by their planes is not supported yet"
                            .to_owned(),
                    );
                    }
                    (face, Vec::new())
                }
                None => swept_profile(profile, feature, plan, sketches, true)?,
            },
        },
    };
    // A face has no sketch side to default to, so the design must state the travel.
    if kind(&selected) == Some("historical") && operation.get("direction").is_none() {
        return Err("it states no extrusion direction, which an extrude of a face needs".into());
    }
    let output = settle_sole_body(
        operation.get("output").unwrap_or(&Value::Null),
        feature,
        plan,
    );
    let output = &output;
    let mut row = Map::new();
    if let Some(side) = open_side {
        row.insert("open_side".to_owned(), json!(side));
        open_join_evidence(operation, &mut row);
    }
    if let Some(outside) = operation.get("outside") {
        row.insert("outside".to_owned(), outside.clone());
    }
    row.insert(
        "profile".to_owned(),
        // Spatial sections must reach the writer's source-body confirmation
        // path as spatial operands. A planar wrapper hides that requirement
        // from history admission even though the extrude mapper unwraps it.
        if kind(&selected) == Some("spatial_sketch_profiles") {
            selected
        } else {
            json!({"kind": "planar", "value": selected})
        },
    );
    // The model row cannot leave a direction or a start out; what the design does not state
    // is written as the row's own unresolved state, which the mapper refuses by name.
    row.insert("start".to_owned(), json!({"kind": "unresolved"}));
    let mut reversed = match operation.get("direction") {
        None => None,
        Some(direction) if kind(direction) == Some("profile_normal") => {
            match direction.get("reversed").map(literal) {
                None => Some(false),
                Some(Some(Value::Bool(state))) => Some(*state),
                Some(_) => {
                    return Err(
                        "its direction is bound to a parameter, which is not projected yet"
                            .to_owned(),
                    )
                }
            }
        }
        Some(direction) if kind(direction) == Some("along") => {
            // Resolve by sketch identity using the same frame as the profile mapper.
            let stated = operation.get("profile");
            let restated = stated
                .map(|s| restated_profile(s, feature, plan, sketches))
                .transpose()?
                .flatten();
            let (sketch, _) = sketch_of(restated.as_ref().or(stated), feature, plan, sketches)?;
            let normal = sketches
                .normal(sketch)
                .ok_or("its profile normal is not resolved")?;
            let travel = direction
                .pointer("/direction/resolved")
                .and_then(vector)
                .ok_or("its extrusion vector is not resolved")?;
            let normal = extrusion_unit(normal)?;
            let travel = extrusion_unit(travel)?;
            let dot: f64 = normal.iter().zip(travel).map(|(a, b)| a * b).sum();
            // The design projector has no shared angular tolerance. Permit only
            // roundoff near parallel unit vectors, with a dot-product error of 1e-12.
            if dot.abs() >= 1.0 - 1e-12 {
                Some(dot < 0.0)
            } else {
                let angle = dot.clamp(-1.0, 1.0).acos().to_degrees();
                return Err(format!(
                    "its extrusion direction kind along is {angle:.9} degrees from the profile normal; oblique extrusion is not supported yet"
                ));
            }
        }
        Some(direction) => return Err(extrusion_direction_refusal(direction)),
    };
    // Ends that a stored plane or vertex fixes become lengths before the span is read.
    let plane = sketch_of(operation.get("profile"), feature, plan, sketches)
        .ok()
        .and_then(|(sketch, _)| {
            Some(extent::Profile {
                sketch,
                origin: sketches.origin(sketch)?,
                normal: sketches.normal(sketch)?,
                reversed,
            })
        });
    let frame = plane.as_ref().map(|plane| (plane.origin, plane.normal));
    // A plane stated only by what it lies on gets its position first.
    let placed = extent::place_planes(operation, plane, binder, feature, plan)?;
    let operation = placed.as_ref().unwrap_or(operation);
    let fixed = extent::fix_ends(operation, frame, reversed, binder, |selection| {
        extent::faces(Some(selection), feature, plan)
    })?;
    let operation = match &fixed {
        Some(fixed) => {
            for (field, lost) in [
                ("source_vertex_limit", fixed.vertex),
                ("source_plane_limit", fixed.plane),
            ] {
                if lost {
                    row.insert(field.to_owned(), json!(true));
                }
            }
            &fixed.operation
        }
        None => operation,
    };
    match operation.get("origin") {
        None => {}
        Some(origin) if kind(origin) == Some("profile_plane") => {
            row.insert("start".to_owned(), json!({"kind": "profile_plane"}));
        }
        Some(origin) if kind(origin) == Some("faces") => {
            let origin = payload(origin);
            refuse_stated(origin, &["faces", "offset"], &[])?;
            let face = extent::faces(origin.get("faces"), feature, plan)?;
            let dimension = origin.get("offset");
            let offset = dimension
                .map(|v| binder.number(v))
                .transpose()?
                .unwrap_or(0.0);
            let mut start = if kind(&face) != Some(extent::PINNED_PLANE) {
                json!({"kind":"from_face","face":face,"offset":offset})
            } else if offset == 0.0 {
                json!({"kind":"from_plane","plane":face.get("plane")})
            } else {
                return Err("its offset from a pinned face is not supported yet".into());
            };
            if let (Some(name), Some(start)) = (
                dimension.and_then(|v| binder.parameter(v)),
                start.as_object_mut(),
            ) {
                start.insert("parameter".to_owned(), json!(name));
                start.insert(
                    "parameter_negated".to_owned(),
                    json!(dimension.and_then(kind) == Some("negated")),
                );
            }
            row.insert("start".to_owned(), start);
        }
        Some(origin) if kind(origin) == Some("plane") => {
            row.insert(
                "start".to_owned(),
                json!({"kind":"from_plane","plane":extent::plane(payload(origin))?}),
            );
        }
        Some(origin) if kind(origin) == Some("offset") => {
            let offset = binder.number(payload(origin))?;
            // CADIR measures the origin along the stated direction; the model view
            // measures it along the sketch normal. Do this before a span against
            // the direction reverses travel: that does not move the origin.
            let offset = match reversed {
                Some(true) => -offset,
                Some(false) => offset,
                // Preserve the existing unresolved-direction refusal in the mapper.
                None => offset,
            };
            let mut start = json!({"kind": "offset_profile_plane", "offset": offset});
            if let (Some(name), Some(start)) =
                (binder.parameter(payload(origin)), start.as_object_mut())
            {
                // The writer binds the start offset to this parameter and no other.
                start.insert("parameter".to_owned(), json!(name));
                let negated = kind(payload(origin)) == Some("negated");
                start.insert(
                    "parameter_negated".to_owned(),
                    json!(negated != (reversed == Some(true))),
                );
            }
            row.insert("start".to_owned(), start);
        }
        Some(_) => {
            return Err(
                "its origin is not the profile plane, which is all that is projected yet"
                    .to_owned(),
            )
        }
    }
    if let Some(span) = operation.get("span") {
        let projected;
        let span = if extent::has_vertex(span) {
            const UNSUPPORTED: &str = "its limit construction is not supported yet";
            if operation.get("draft").is_some() {
                return Err(UNSUPPORTED.into());
            }
            let (sketch, _) = sketch_of(operation.get("profile"), feature, plan, sketches)?;
            let origin = sketches
                .origin(sketch)
                .ok_or("its profile plane is not resolved")?;
            let normal = sketches
                .normal(sketch)
                .ok_or("its profile normal is not resolved")?;
            let against = reversed.ok_or("its direction is not stated")?;
            let (mapped, _) = match operation.get("origin") {
                Some(start) if start == &json!({"kind":"profile_plane"}) => {
                    extent::vertex_span(span, origin, normal, against)?
                }
                Some(start) if kind(start) == Some("offset") => {
                    // The row's start is measured along the sketch normal by now.
                    let offset = row
                        .get("start")
                        .and_then(|start| start.get("offset"))
                        .and_then(Value::as_f64)
                        .ok_or(UNSUPPORTED)?;
                    extent::vertex_span_from_offset(span, origin, normal, offset, against, binder)?
                }
                _ => return Err(UNSUPPORTED.into()),
            };
            projected = mapped;
            row.insert("source_vertex_limit".into(), json!(true));
            &projected
        } else {
            span
        };
        // Such an end is a plane at a stored place; the step says so.
        let stored_plane = std::cell::Cell::new(false);
        let (mut extent, against) = extent::extrude_between(
            span,
            binder,
            |selection| {
                extent::datum_plane(selection, plan)
                    .unwrap_or_else(|| extent::faces(Some(selection), feature, plan))
            },
            |selection| {
                let plane = extent::extended_plane(selection, feature, plan);
                stored_plane.set(stored_plane.get() || matches!(plane, Some(Ok(_))));
                plane
            },
        )?;
        if stored_plane.get() {
            row.insert("source_plane_limit".to_owned(), json!(true));
        }
        extent::mark_unsettled_offsets(operation, &mut extent, binder)?;
        row.insert("extent".to_owned(), extent);
        if against {
            let Some(state) = reversed else {
                return Err(
                    "its direction is not stated, so a span against it cannot be placed".to_owned(),
                );
            };
            reversed = Some(!state);
            // A from-face offset is read along travel. Reversing travel for the span
            // does not move the start.
            if let Some(start) = row
                .get_mut("start")
                .filter(|start| kind(start) == Some("from_face"))
            {
                if let Some(offset) = start.get("offset").and_then(Value::as_f64) {
                    if offset != 0.0 {
                        start["offset"] = json!(-offset);
                    }
                }
                if let Some(negated) = start.get("parameter_negated").and_then(Value::as_bool) {
                    start["parameter_negated"] = json!(!negated);
                }
            }
        }
    }
    if let Some(draft) = operation.get("draft") {
        // Onshape states one angle for the whole profile and nothing about inner loops.
        let may_omit_holes = feature.starts_with("onshape:");
        // A FreeCAD pad's taper starts at the drawn profile: the format has no other neutral
        // plane, and the reader leaves it unstated. A pocket's is not proven.
        let from_profile = feature.starts_with("fcstd:")
            && draft.get("neutral").is_none_or(Value::is_null)
            && operation
                .pointer("/output/boolean/op/kind")
                .and_then(Value::as_str)
                != Some("cut");
        let mut draft = draft.clone();
        if let Some(fields) = draft.as_object_mut().filter(|_| from_profile) {
            fields.insert("neutral".to_owned(), json!("origin"));
        }
        let span = operation
            .get("span")
            .map(|span| extent::settle_zero_side(span, binder));
        extrude_draft(&draft, span.as_deref(), &mut row, binder, may_omit_holes)?;
    } else if let Some(draft) = unsettled_draft(operation, binder)? {
        if draft.get("start").is_some()
            && row
                .get("extent")
                .and_then(|extent| extent.get("kind"))
                .and_then(Value::as_str)
                != Some("two_sided")
        {
            return Err(
                "it states a draft for a second side it does not have, which is not supported yet"
                    .into(),
            );
        }
        extrude_draft(&draft, operation.get("span"), &mut row, binder, false)?;
        row.insert("draft_proof".to_owned(), json!("stored_result"));
    }
    match reversed {
        Some(true) => {
            row.insert(
                "direction".to_owned(),
                json!({"kind": "reversed_profile_normal"}),
            );
        }
        Some(false) => {
            row.insert("direction".to_owned(), json!({"kind": "profile_normal"}));
        }
        None => {
            row.insert("direction".to_owned(), json!({"kind": "unresolved"}));
        }
    }
    let by_writer = without_writer_targets(output, feature, plan);
    let apart = stays_apart(output, feature, plan).then(new_solid);
    let output = apart.as_ref().or(by_writer.as_ref()).unwrap_or(output);
    row.insert("op".to_owned(), json!(extrude_op(output, feature, plan)?));
    if let Some(body) = proven_target(output, feature, plan) {
        row.insert("proven_target".to_owned(), json!(body));
    }
    match boolean_subset(output, feature, plan)? {
        Some(targets) => {
            row.insert("targets".into(), targets);
        }
        // Tells the writer that a named list was proven to be the whole input, so it does
        // not read the list again from the design record.
        None if output
            .pointer("/boolean/targets/picks/kind")
            .and_then(Value::as_str)
            == Some("named") =>
        {
            row.insert("every_input_body".into(), json!(true));
        }
        None => {}
    }
    if let Some(solid) = solid(output)? {
        row.insert("solid".to_owned(), json!(solid));
    }
    if !row.contains_key("extent") {
        return Err("it states no extent".to_owned());
    }
    let notes = extent::later_pin_notes(operation, feature, plan);
    if !notes.is_empty() {
        row.insert("construction_notes".to_owned(), json!(notes));
    }
    Ok((json!({"kind": "extrude", "value": row}), dependencies))
}

pub(super) fn revolve(
    operation: &Value,
    feature: &str,
    plan: &Plan,
    sketches: &Sketches<'_>,
    binder: &Binder<'_>,
) -> Projection {
    let mut operation = operation.clone();
    if nests_alternately(&operation, sketches) {
        if let Some(fields) = operation.as_object_mut() {
            fields.remove("loops");
        }
    }
    let operation = &operation;
    let open_side = open_profile_side(operation)?.map(str::to_owned);
    refuse_stated(
        operation,
        REVOLVE_KEYS,
        &[("loops", "a loop nesting"), ("fit", "a profile fit")],
    )?;
    refuse_surface_of_unnamed_curves(
        operation.get("profile"),
        operation.get("output").unwrap_or(&Value::Null),
    )?;
    let operation = &with_sole_region(operation, sketches, None)?;
    let (selected, mut dependencies) = match operation.get("profile") {
        Some(profile)
            if profile.pointer("/picks/kind").and_then(Value::as_str) != Some("unread") =>
        {
            swept_profile(Some(profile), feature, plan, sketches, true)?
        }
        _ => (json!({"kind":"unresolved"}), Vec::new()),
    };
    let output = operation.get("output").unwrap_or(&Value::Null);
    let mut construction = Map::new();
    if let Some(settings) = operation.get("source_settings").and_then(Value::as_object) {
        for key in [
            "face_maker_class",
            "fuse_order",
            "allow_multi_profile_faces",
        ] {
            if let Some(setting) = settings.get(&format!("freecad:{key}")) {
                let value = setting
                    .get("value")
                    .and_then(literal)
                    .ok_or("its revolve construction option is not resolved")?;
                construction.insert(key.to_owned(), value.clone());
            }
        }
    }
    // A revolve names its profile without the planar wrapper an extrude puts around it.
    construction.insert("profile".to_owned(), selected);
    if let Some(axis) = operation.get("axis") {
        // The design states a construction; only what it resolved to is read.
        let resolved = axis.get("resolved");
        let origin = resolved
            .and_then(|axis| axis.get("origin"))
            .and_then(vector);
        let direction = resolved
            .and_then(|axis| axis.get("direction"))
            .and_then(vector);
        if let (Some(origin), Some(direction)) = (origin, direction) {
            let mut projected = json!({"origin": xyz(origin), "direction": xyz(direction)});
            if let Some(inputs) = axis.get("inputs").and_then(Value::as_array) {
                if let [input] = inputs.as_slice() {
                    if input.pointer("/role/subject").and_then(Value::as_str) == Some("whole")
                        && input.pointer("/role/relation/kind").and_then(Value::as_str)
                            == Some("coincident")
                        && input.pointer("/reference/kind").and_then(Value::as_str) == Some("picks")
                        && input
                            .pointer("/reference/value/picks/value")
                            .and_then(Value::as_array)
                            .is_some_and(|picks| {
                                !picks.is_empty()
                                    && picks.iter().all(|pick| {
                                        pick.pointer("/target/kind").and_then(Value::as_str)
                                            == Some("sketch_entity")
                                    })
                            })
                    {
                        let selection = input
                            .pointer("/reference/value")
                            .ok_or("its axis selection is missing")?;
                        let (sketch, carrier, curves) = axis_curves(
                            selection,
                            (origin, direction),
                            feature,
                            plan,
                            sketches,
                        )
                        .map_err(|reason| {
                            format!("its revolve axis sketch reference is not projected: {reason}")
                        })?;
                        let axis_picks = selection
                            .pointer("/picks/value")
                            .and_then(Value::as_array)
                            .ok_or("its revolve axis picks are missing")?;
                        for pick in axis_picks {
                            let id = pick
                                .pointer("/target/value")
                                .and_then(Value::as_str)
                                .ok_or("its revolve axis identity is missing")?;
                            sketches.check_axis(sketch, id, origin, direction)?;
                        }
                        if !dependencies.iter().any(|id| id == carrier) {
                            dependencies.push(carrier.to_owned());
                        }
                        if let Some(object) = projected.as_object_mut() {
                            object.insert(
                                "reference".to_owned(),
                                json!({"kind":"sketch_curves","value":{"sketch":sketch,"curves":curves}}),
                            );
                        }
                    }
                }
            }
            construction.insert("axis".to_owned(), projected);
        }
    }
    if let Some(span) = operation.get("span") {
        construction.insert("extent".to_owned(), extent::revolve(span, binder)?);
    }
    if let Some(solid) = solid(output)? {
        construction.insert("solid".to_owned(), json!(solid));
    }
    if let Some(missing) = ["profile", "axis", "extent"].into_iter().find(|key| {
        construction
            .get(*key)
            .is_none_or(|v| kind(v) == Some("unresolved"))
    }) {
        construction.insert("kind".into(), json!(missing));
    }
    let mut row = Map::new();
    if let Some(side) = open_side {
        row.insert("open_side".to_owned(), json!(side));
        open_join_evidence(operation, &mut row);
    }
    row.insert(
        "construction".to_owned(),
        json!({"kind": if construction.get("profile").is_some_and(|p| kind(p) != Some("unresolved")) && construction.contains_key("axis") && construction.contains_key("extent") {"resolved"} else {"unresolved"}, "value": construction}),
    );
    let first = first_body_output(output, feature, plan);
    let stored = settle_stored_body(&first, feature, plan);
    let output = settle_sole_body(&stored, feature, plan);
    row.insert(
        "op".to_owned(),
        json!(named_boolean_op(&output, feature, plan)?),
    );
    if let Some(body) = proven_solid_target(&first, feature, plan) {
        row.insert("proven_target".to_owned(), json!(body));
    }
    if let Some(targets) = boolean_subset(&output, feature, plan)? {
        row.insert("targets".into(), targets);
    }
    if let Some(producer) = plan.axis_producers.get(feature) {
        dependencies.retain(|id| id != producer);
        dependencies.insert(0, producer.clone());
    }
    Ok((json!({"kind": "revolve", "value": row}), dependencies))
}

/// Recover provenance only for one input line and a witnessed creation transition.
/// A resolved absolute axis alone does not name whichever feature preceded it.
pub(super) fn input_axis_producer(feature: &str, plan: &Plan, states: &[Value]) -> Option<String> {
    if !feature.starts_with("onshape:") {
        return None;
    }
    let operation = plan
        .features
        .get(feature)?
        .pointer("/definition/operation")?;
    if kind(operation) != Some("revolve") {
        return None;
    }
    let axis = operation.pointer("/value/axis")?;
    if !axis.get("inputs")?.as_array()?.is_empty() {
        return None;
    }
    let origin = vector(axis.pointer("/resolved/origin")?)?;
    let direction = vector(axis.pointer("/resolved/direction")?)?;
    let norm = direction.iter().map(|x| x * x).sum::<f64>();
    if norm <= 1e-20 || !norm.is_finite() {
        return None;
    }
    let on_axis = |point: &Value| -> Option<bool> {
        let point = vector(point)?;
        let delta: Vec<_> = point.iter().zip(origin).map(|(p, o)| p - o).collect();
        let t = delta.iter().zip(direction).map(|(p, d)| p * d).sum::<f64>() / norm;
        Some(
            delta
                .iter()
                .zip(direction)
                .all(|(p, d)| (p - t * d).abs() <= 1e-7),
        )
    };
    let input = states
        .iter()
        .find(|s| text(s, "input_of") == Some(feature))?;
    let matches: Vec<_> = input
        .get("edge_geometry")?
        .as_array()?
        .iter()
        .filter(|edge| text(edge, "curve_kind") == Some("line"))
        .filter(|edge| {
            edge.get("start").and_then(on_axis) == Some(true)
                && edge.get("end").and_then(on_axis) == Some(true)
        })
        .collect();
    let [edge] = matches.as_slice() else {
        return None;
    };
    let edge_id = edge.get("edge")?;
    let before = *plan.positions.get(feature)?;
    let mut absent = None;
    for state in states {
        let position = *plan.positions.get(text(state, "input_of")?)?;
        if position > before {
            continue;
        }
        let present = state.get("edges")?.as_array()?.contains(edge_id);
        if !present {
            absent = Some(position);
        } else {
            let start = absent?;
            let candidates: Vec<_> = plan
                .order
                .members
                .iter()
                .skip(start)
                .take(position.checked_sub(start)?)
                .filter(|id| {
                    plan.features.get(*id).is_some_and(|f| {
                        !super::timeline::independent_group_feature(f)
                            && f.pointer("/definition/operation/kind")
                                .and_then(Value::as_str)
                                != Some("datum")
                    })
                })
                .collect();
            let [producer] = candidates.as_slice() else {
                return None;
            };
            if plan.order.refusals.contains_key(*producer) {
                return None;
            }
            return Some((*producer).clone());
        }
    }
    None
}

/// The sketch curves a revolve's axis names, with their sketch and the row that carries it.
///
/// A pick may also state the source's name for the curve, or cached geometry. The curve then
/// has to lie on the axis line the design states, or the reference is refused.
fn axis_curves<'a>(
    selection: &Value,
    (origin, direction): ([f64; 3], [f64; 3]),
    feature: &str,
    plan: &'a Plan,
    sketches: &Sketches<'_>,
) -> Result<(&'a str, &'a str, Vec<Value>), String> {
    if selection.pointer("/at/kind").and_then(Value::as_str) != Some("input") {
        return Err("its axis is read in a state other than its input".to_owned());
    }
    if selection.get("native").is_some() {
        return Err("its axis has a native selection, which is not projected yet".to_owned());
    }
    let picks = selection
        .pointer("/picks/value")
        .and_then(Value::as_array)
        .ok_or("its axis curves are missing")?;
    let mut curves = Vec::new();
    let mut named = std::collections::BTreeSet::new();
    let mut annotated = false;
    for pick in picks {
        let fields = pick.as_object().ok_or("its axis pick is malformed")?;
        if fields.keys().any(|key| {
            !matches!(
                key.as_str(),
                "target" | "native" | "witness" | "resolved" | "resolution"
            )
        }) {
            return Err(
                "its axis pick is restricted to a part or lies in another component, which is not supported yet"
                    .to_owned(),
            );
        }
        if pick
            .get("resolution")
            .is_some_and(|value| kind(value) != Some("alias"))
        {
            return Err("the design does not resolve its axis pick".to_owned());
        }
        annotated |= fields.len() > 1;
        let curve = pick
            .pointer("/target/value")
            .and_then(Value::as_str)
            .ok_or("its axis curve is missing")?;
        named.insert(
            sketches
                .sketch_of(curve)
                .ok_or("its axis curve does not resolve to one sketch")?,
        );
        curves.push(json!(curve));
    }
    let mut named = named.into_iter();
    let (Some(sketch), None) = (named.next(), named.next()) else {
        return Err("its axis picks name curves of several sketches".to_owned());
    };
    if annotated
        && !curves
            .iter()
            .filter_map(Value::as_str)
            .all(|curve| sketches.curve_on_line(curve, origin, direction))
    {
        return Err("the sketch curve it names does not lie on the axis it states".to_owned());
    }
    let carrier = carrier(sketch, feature, plan, sketches)?;
    let (sketch, _) = plan
        .sketch_features
        .get_key_value(sketch)
        .ok_or("its axis sketch is not part of the history")?;
    Ok((sketch.as_str(), carrier, curves))
}

/// A profile that picks parts of a sketch which neither the sketch nor a stored body settles,
/// as a selection the mapper may keep only after measuring its replay against the source: it
/// takes the one region that matches, and refuses the step without one. `None` where the sketch
/// or the stored bodies answer, which [`with_sole_region`] then reads.
fn unsettled_parts(
    selection: Option<&Value>,
    feature: &str,
    plan: &Plan,
    sketches: &Sketches<'_>,
    stored: Option<&Result<Vec<Value>, String>>,
) -> Result<Option<(Value, Vec<String>)>, String> {
    let Some(selection) = selection.filter(|selection| native_profile(selection).is_none()) else {
        return Ok(None);
    };
    let Some((named, parts)) = super::stored_profile::unnamed_parts(selection)? else {
        return Ok(None);
    };
    // A pick the source records nothing of, by name or by point, is left as it is.
    let recorded = parts.iter().all(|pick| {
        ["native", "witness"]
            .iter()
            .any(|key| pick.get(*key).is_some_and(|value| !value.is_null()))
    });
    // A measurement tells apart the choices of one or two picks and no more.
    if stored.is_some()
        || !recorded
        || parts.len() > 2
        || sketches.has_one_region(named)
        || super::stored_profile::settled(named, &parts, sketches)
    {
        return Ok(None);
    }
    let Some(sketch) = sketches.resolve(named) else {
        return Ok(None);
    };
    let carrier = carrier(sketch, feature, plan, sketches)?;
    sketches
        .build(sketch)
        .map_err(|reason| format!("its profile sketch {sketch} is not projected: {reason}"))?;
    // The source's names say nothing outside its own files; the mapper reads how many there are.
    let selections: Vec<&str> = parts
        .iter()
        .map(|pick| super::json::native_pick_text(pick).unwrap_or("unnamed"))
        .collect();
    Ok(Some((
        json!({"kind":"sketch_selection","value":{
            "sketch":sketch,"selections":selections,"needs_body_check":true}}),
        vec![carrier.to_owned()],
    )))
}

/// Restates a profile that picks a part of a sketch without saying which region: as the whole
/// sketch where it holds only one, since the pick can mean nothing else, or as the regions
/// `stored` proves from the bodies around the step.
fn with_sole_region(
    operation: &Value,
    sketches: &Sketches<'_>,
    stored: Option<&Result<Vec<Value>, String>>,
) -> Result<Value, String> {
    let mut restated = operation.clone();
    // A single bare named part already reaches the mapper as the source's own selection.
    let Some(selection) = operation
        .get("profile")
        .filter(|selection| native_profile(selection).is_none())
    else {
        return Ok(restated);
    };
    let named = |sketch: &str, regions: &[Value]| -> Value {
        regions
            .iter()
            .map(|region| {
                json!({"target":{"kind":"sketch_region","value":{"sketch":sketch,"region":region}}})
            })
            .collect()
    };
    let Some((sketch, parts)) = super::stored_profile::unnamed_parts(selection)? else {
        // A whole sketch is only read from the bodies where its curves leave it open or the bodies
        // show a part of it. Where they settle nothing, its curves decide as before.
        if let (Some(sketch), Some(Ok(regions))) =
            (super::stored_profile::picks_whole(selection), stored)
        {
            if let Some(stated) = restated.pointer_mut("/profile/picks/value") {
                *stated = named(sketch, regions);
            }
        }
        return Ok(restated);
    };
    let picks = if sketches.has_one_region(sketch) {
        json!([{"target":{"kind":"sketch","value":sketch}}])
    } else if super::stored_profile::settled(sketch, &parts, sketches) {
        // The point a pick states can settle which of several regions it means.
        return Ok(restated);
    } else {
        let regions = stored.ok_or(
            "it picks a part of a sketch without saying which region, and the sketch does not hold exactly one closed region",
        )?;
        named(sketch, regions.as_ref().map_err(Clone::clone)?)
    };
    if let Some(stated) = restated.pointer_mut("/profile/picks/value") {
        *stated = picks;
    }
    Ok(restated)
}

/// Every blend container uses the same corner semantics, including controls, sets,
/// sections and legacy groups. Validate before admitting the field through its gate.
fn refuse_blend_stated(
    kind: &str,
    operation: &Value,
    known: &[&str],
    named: &[(&str, &str)],
) -> Result<(), String> {
    if let Some(style) = operation.get("corner_style").filter(|v| !v.is_null()) {
        // SolidCraft's ordinary fillet already uses rolling-ball corners.
        // Keep other corner treatments explicit rather than silently dropping them.
        match (kind, super::json::kind(style)) {
            ("fillet", Some("rolling_ball")) => {}
            ("fillet", Some("setback")) => {
                return Err("setback fillet corners are not supported yet".into());
            }
            // The source's default chamfer corner is what SolidCraft's ordinary chamfer does.
            ("chamfer", Some("native")) => match style.get("value").and_then(Value::as_str) {
                Some("f3d:chamfer") => {}
                Some("f3d:miter") => {
                    return Err("mitered chamfer corners are not supported yet".into());
                }
                Some("f3d:blend") => {
                    return Err("blended chamfer corners are not supported yet".into());
                }
                _ => return Err("its corner style is not supported yet".into()),
            },
            _ => return Err("its corner style is not supported yet".into()),
        }
    }
    let mut known = known.to_vec();
    known.push("corner_style");
    refuse_stated(operation, &known, named)
}

const CHAMFER_MEASURE: &str =
    "its chamfer distances are measured in a way that is not supported yet";

/// Whether a reference selection identifies no face at all: its picks are unread, or each
/// is the source's own record, with no face target, resolved face or witness.
fn unidentified(reference: &Value) -> bool {
    match reference.get("picks").and_then(super::json::kind) {
        Some("unread") => true,
        Some("named") => reference
            .pointer("/picks/value")
            .and_then(Value::as_array)
            .filter(|picks| !picks.is_empty() && picks.len() <= 10_000)
            .is_some_and(|picks| {
                picks.iter().all(|pick| {
                    pick.get("target").and_then(super::json::kind) == Some("native")
                        && ["resolved", "witness"]
                            .iter()
                            .all(|key| pick.get(*key).is_none_or(Value::is_null))
                })
            }),
        _ => false,
    }
}

/// Preserve resolved blend groups; never infer historical picks from the final body.
fn blend(
    kind: &str,
    operation: &Value,
    feature: &str,
    topologies: &[Value],
    unevaluated: bool,
    binder: &Binder<'_>,
) -> Projection {
    if let Some(propagation) = operation.pointer("/source_settings/dutchman:tangent_propagation") {
        if !matches!(
            propagation.pointer("/value/value").and_then(Value::as_str),
            Some("off" | "resolved")
        ) {
            return Err("its tangent propagation is not a resolved complete edge list yet".into());
        }
    }
    // Current cadmpeg writes typed sets; normalize only the operands this reader
    // can represent, then use the same topology and dimension checks below.
    if let Some(sets) = operation.get("sets").and_then(Value::as_array) {
        refuse_blend_stated(
            kind,
            operation,
            &[
                "sets",
                "controls",
                "corner_style",
                "native_options",
                "source_settings",
            ],
            &[],
        )?;
        if let Some(controls) = operation.get("controls") {
            let mut known = vec!["corners", "limits", "transitions"];
            // The source's default edge overflow is what SolidCraft's ordinary fillet does.
            if controls.get("overflow").and_then(super::json::kind) == Some("default") {
                known.push("overflow");
            }
            refuse_blend_stated(kind, controls, &known, &[])?;
            for field in ["corners", "limits", "transitions"] {
                if controls
                    .get(field)
                    .and_then(Value::as_array)
                    .is_some_and(|v| !v.is_empty())
                {
                    return Err(format!("its blend {field} are not supported yet"));
                }
            }
        }
        let mut groups = Vec::new();
        // Sets state one side for the whole step while they agree; where they differ, only
        // those whose size it moves keep their own.
        let differ = {
            let mut stated = sets.iter().filter_map(|set| set.get("flip"));
            let first = stated.next();
            stated.any(|value| Some(value) != first)
        };
        let mut flip = None;
        let mut directed = Vec::new();
        for set in sets {
            if kind == "fillet" {
                match super::json::kind(set) {
                    Some("faces") => return Err("face fillets are not supported yet".into()),
                    Some("full_round") => {
                        return Err("full-round fillets are not supported yet".into());
                    }
                    _ => {}
                }
            }
            let mut side = None;
            let mut row =
                json!({"edges": set.get("edges").ok_or("its input edges are not given")?});
            let size = if kind == "fillet" {
                refuse_blend_stated(kind, set, &["kind", "edges", "section", "hold"], &[])?;
                if super::json::kind(set) != Some("edges") {
                    return Err("face blends are not supported yet".into());
                }
                if set
                    .get("hold")
                    .and_then(Value::as_array)
                    .is_some_and(|v| v.iter().any(|v| !v.is_null()))
                {
                    return Err("held blends are not supported yet".into());
                }
                let section = set.get("section").ok_or("its blend section is missing")?;
                refuse_blend_stated(kind, section, &["size", "weight", "profile"], &[])?;
                if section
                    .get("profile")
                    .is_some_and(|v| !v.is_null() && super::json::kind(v) != Some("circular"))
                {
                    return Err("its blend profile is not supported yet".into());
                }
                if let Some(weight) = section.get("weight") {
                    if let Some(map) = row.as_object_mut() {
                        map.insert("tangency_weight".to_owned(), weight.clone());
                    }
                }
                section.get("size").ok_or("its blend size is missing")?
            } else {
                refuse_blend_stated(
                    kind,
                    set,
                    &["edges", "size", "flip", "reference", "measure"],
                    &[],
                )?;
                // Distances along the faces are SolidCraft's own. Offset faces cut the same
                // only on square faces, which the writer must prove on the rebuilt body.
                if let Some(measure) = set.get("measure") {
                    match super::json::kind(measure) {
                        Some("along_faces") => {}
                        Some("offset_faces") => {
                            if let Some(map) = row.as_object_mut() {
                                map.insert("measure".to_owned(), json!("offset_faces"));
                            }
                        }
                        _ => return Err(CHAMFER_MEASURE.to_owned()),
                    }
                }
                if let Some(reference) = set.get("reference") {
                    // The first distance lies on the reference face, or on the other face of
                    // each edge when the set flips. Keep the faces the input topology proves;
                    // the writer decides whether SolidCraft's faces and the source's body agree.
                    const UNPROVEN: &str = "its chamfer reference face is not supported yet: SolidCraft has no reference-face selector for distance2 or angle; flip only switches the face facing most upward and the other face";
                    if unidentified(reference) {
                        // Nothing to hold the source's body against: the writer takes only
                        // the order that body shows.
                        refuse_stated(reference, &["at", "picks", "native"], &[])
                            .map_err(|why| format!("{UNPROVEN}; here, {why}"))?;
                        if let Some(map) = row.as_object_mut() {
                            map.insert("reference".to_owned(), json!({"kind":"unread"}));
                        }
                    } else {
                        let faces =
                            extent::input_faces(reference, feature, topologies).map_err(|why| {
                                let why = why
                                    .replace("extent face", "reference face")
                                    .replace("its extent", "its reference face");
                                format!("{UNPROVEN}; here, {why}")
                            })?;
                        let flip = match set.get("flip") {
                            None => false,
                            Some(value) => {
                                literal(value).and_then(Value::as_bool).ok_or_else(|| {
                                    format!("{UNPROVEN}; here, its flip is bound to a parameter")
                                })?
                            }
                        };
                        if let Some(map) = row.as_object_mut() {
                            map.insert("reference".to_owned(), faces);
                            map.insert("reference_flip".to_owned(), json!(flip));
                        }
                    }
                } else {
                    side = set.get("flip");
                }
                set.get("size").ok_or("its blend size is missing")?
            };
            let dimension = match super::json::kind(size) {
                Some("radius") => json!({"kind":"constant","radius":payload(size)}),
                Some("chord") => json!({"kind":"chordal","chord_length":payload(size)}),
                Some("distance") => json!({"kind":"distance","distance":payload(size)}),
                Some("distances") => {
                    json!({"kind":"two_distances","first":payload(size).get("first"),"second":payload(size).get("second")})
                }
                Some("distance_angle") => {
                    json!({"kind":"distance_angle","distance":payload(size).get("distance"),"angle":payload(size).get("angle")})
                }
                Some("native") if kind == "fillet" => {
                    return Err(super::json::kind_reason(
                        "fillets other than constant-radius or chord-length are not supported yet",
                        payload(size).as_str(),
                    ))
                }
                Some("offsets") if kind == "fillet" => {
                    if section_weight(set, binder)? != Some(1.0) {
                        return Err("two-offset fillets without a tangency weight of 1 are not supported yet".into());
                    }
                    json!({"kind":"asymmetric","offset_one":payload(size).get("first"),"offset_two":payload(size).get("second")})
                }
                Some("variable") if kind == "fillet" => {
                    // Keep the typed stations, including their source start selection
                    // and interpolation, for the second pass below to evaluate.
                    json!({"kind":"variable", "stations":payload(size)})
                }
                _ => return Err("its blend dimension law is not supported yet".into()),
            };
            if let Some(value) = side {
                if !differ {
                    flip = Some(value.clone());
                } else if direction_matters(&dimension, binder)? {
                    directed.push((groups.len(), value));
                }
            }
            // A reference face orders its own set, and nothing proves that order beside a set
            // of another direction.
            if differ && set.get("reference").is_some() && direction_matters(&dimension, binder)? {
                return Err("chamfer sets with different directions, one of them with a reference face, are not supported yet".into());
            }
            if let Some(map) = row.as_object_mut() {
                map.insert(
                    (if kind == "fillet" { "radius" } else { "spec" }).to_owned(),
                    dimension,
                );
            }
            groups.push(row);
        }
        if let Some(&(_, first)) = directed.first() {
            if directed.iter().all(|&(_, value)| value == first) {
                flip = Some(first.clone());
            } else {
                for (index, value) in directed {
                    let side = literal(value).and_then(Value::as_bool).ok_or(
                        "its chamfer direction is bound to a parameter, which is not projected yet",
                    )?;
                    if let Some(map) = groups.get_mut(index).and_then(Value::as_object_mut) {
                        map.insert("flip_direction".to_owned(), json!(side));
                    }
                }
            }
        }
        let mut normalized = json!({"groups":groups});
        if let Some(flip) = flip {
            if let Some(map) = normalized.as_object_mut() {
                map.insert("flip_direction".to_owned(), flip);
            }
        }
        return blend(kind, &normalized, feature, topologies, unevaluated, binder);
    }
    refuse_blend_stated(
        kind,
        operation,
        &[
            "groups",
            "corner_style",
            "flip_direction",
            "native_options",
            "source_settings",
        ],
        &[("setbacks", "vertex setbacks, which are not supported yet")],
    )?;
    let groups = operation
        .get("groups")
        .and_then(Value::as_array)
        .filter(|groups| !groups.is_empty() && groups.len() <= 256)
        .ok_or("its edge groups are missing or exceed the blend limit")?;
    let mut rows = Vec::new();
    for group in groups {
        let mut known = vec![
            "edges",
            "radius",
            "spec",
            "tangency_weight",
            "reference",
            "reference_flip",
            "flip_direction",
        ];
        if kind == "chamfer" {
            known.push("measure");
            if group
                .get("measure")
                .is_some_and(|measure| measure != "offset_faces")
            {
                return Err(CHAMFER_MEASURE.to_owned());
            }
        }
        refuse_blend_stated(
            kind,
            group,
            &known,
            &[("setbacks", "vertex setbacks, which are not supported yet")],
        )?;
        let edges = group.get("edges").ok_or("its input edges are not given")?;
        let mut row = group
            .as_object()
            .ok_or("its edge group is malformed")?
            .clone();
        // The accepted corner default is already represented by SolidCraft's fillet.
        row.remove("corner_style");
        let carried = unevaluated
            .then(|| carrier_edges(edges))
            .flatten()
            .transpose()?;
        let edges = match carried {
            Some(edges) => edges,
            None => super::unresolved_topology(
                blend_edges(edges, feature, topologies),
                Some(edges),
                "edges",
            )?,
        };
        if lists_only_its_picks(group.get("edges")) {
            row.insert("tangent_chain".to_owned(), json!(false));
        }
        row.insert("edges".to_owned(), edges);
        let key = if kind == "fillet" { "radius" } else { "spec" };
        let dimension = group
            .get(key)
            .ok_or_else(|| format!("its {key} is not given"))?;
        let fields: &[&str] = match super::json::kind(dimension) {
            Some("constant") if kind == "fillet" => &["radius"],
            Some("chordal") if kind == "fillet" => &["chord_length"],
            Some("distance") if kind == "chamfer" => &["distance"],
            Some("two_distances") if kind == "chamfer" => &["first", "second"],
            Some("distance_angle") if kind == "chamfer" => &["distance", "angle"],
            Some("asymmetric") if kind == "fillet" => &["offset_one", "offset_two"],
            Some("variable") if kind == "fillet" => &[],
            _ => return Err("its blend dimension law is not supported yet".to_owned()),
        };
        let mut converted = dimension
            .as_object()
            .ok_or("its blend dimension is malformed")?
            .clone();
        for field in fields {
            let value = dimension
                .get(*field)
                .ok_or("its blend dimension is missing")?;
            let value = match *field {
                "angle" => binder.angle(value),
                _ => binder.number(value),
            }?;
            converted.insert((*field).to_owned(), json!(value));
        }
        if super::json::kind(dimension) == Some("variable") {
            let stations = dimension
                .get("stations")
                .ok_or("its variable radius stations are missing")?;
            let mut stations = variable_stations(stations, group.get("edges"), binder)?;
            if let Some(edges) = row.get("edges") {
                chain_of_one_edge(&mut stations, group.get("edges"), edges, topologies);
            }
            converted.insert("stations".to_owned(), stations);
        }
        row.insert(key.to_owned(), Value::Object(converted));
        if let Some(weight) = group.get("tangency_weight").filter(|v| !v.is_null()) {
            row.insert("tangency_weight".to_owned(), json!(binder.plain(weight)?));
        }
        rows.push(row);
    }
    directions_apart(&rows, topologies)?;
    let each_directed = rows.iter().any(|row| row.get("flip_direction").is_some());
    let mut result = Map::new();
    result.insert("groups".to_owned(), json!(rows));
    if let Some(flip) = operation.get("flip_direction") {
        result.insert(
            "flip_direction".to_owned(),
            literal(flip)
                .filter(|v| v.is_boolean())
                .ok_or("its chamfer direction is bound to a parameter, which is not projected yet")?
                .clone(),
        );
    } else if kind == "chamfer" && !each_directed {
        // The history row always states the chamfer side; an unstated one is not reversed.
        result.insert("flip_direction".to_owned(), json!(false));
    }
    Ok((json!({"kind": kind, "value": result}), Vec::new()))
}

/// Whether the side a chamfer of this size takes changes its shape: not with one distance, two
/// equal ones, or 45 degrees. Compared as the writer does, on the stated values or those the
/// bound parameters hold now.
fn direction_matters(dimension: &Value, binder: &Binder<'_>) -> Result<bool, String> {
    let number = |field: &str| {
        binder.number(
            dimension
                .get(field)
                .ok_or("its blend dimension is missing")?,
        )
    };
    Ok(match kind(dimension) {
        Some("two_distances") => number("first")? != number("second")?,
        Some("distance_angle") => {
            let angle = dimension
                .get("angle")
                .ok_or("its blend dimension is missing")?;
            (binder.angle(angle)? - std::f64::consts::FRAC_PI_4).abs() > 1e-12
        }
        _ => false,
    })
}

/// Edge groups that state their own chamfer side become separate chamfers, so none may share
/// an edge with a group on the other side, and a corner only where both edges are straight
/// between flat faces. There every cut is flat and two in a row leave the same corner as one
/// chamfer. At a curved edge they need not.
fn directions_apart(rows: &[Map<String, Value>], topologies: &[Value]) -> Result<(), String> {
    const TOUCHING: &str = "chamfer sets with different directions that share an edge or a corner are not supported yet";
    const UNTOLD: &str = "its chamfer sets have different directions, and whether they share an edge or a corner cannot be told, which is not supported yet";
    /// How far apart, in millimeters, two ends may be and still be one corner.
    const CORNER: f64 = 1e-6;
    /// Most edges compared with each other.
    const EDGES: usize = 1024;
    /// The side of an edge's chamfer, its state, its id, its two ends, and whether it is
    /// straight between flat faces.
    type Edge<'a> = (bool, &'a Value, &'a Value, [[f64; 3]; 2], bool);
    let mut seen: Vec<Edge<'_>> = Vec::new();
    for row in rows {
        let Some(side) = row.get("flip_direction").and_then(Value::as_bool) else {
            continue;
        };
        let picked = row.get("edges").ok_or(UNTOLD)?;
        let state = picked.pointer("/value/state").ok_or(UNTOLD)?;
        let topology = topologies
            .iter()
            .find(|topology| topology.get("id") == Some(state))
            .ok_or(UNTOLD)?;
        let samples = topology
            .get("edge_geometry")
            .and_then(Value::as_array)
            .ok_or(UNTOLD)?;
        let edges = picked
            .pointer("/value/edges")
            .and_then(Value::as_array)
            .ok_or(UNTOLD)?;
        for edge in edges {
            let sample = samples
                .iter()
                .find(|sample| sample.get("edge") == Some(edge))
                .ok_or(UNTOLD)?;
            let end = |key: &str| sample.get(key).and_then(vector).ok_or(UNTOLD);
            let ends = [end("start")?, end("end")?];
            let flat = between_flat_faces(sample, topology);
            for &(other, other_state, other_edge, other_ends, other_flat) in &seen {
                if other == side {
                    continue;
                }
                if other_state != state {
                    return Err(UNTOLD.to_owned());
                }
                let corner = ends.iter().any(|a| {
                    other_ends
                        .iter()
                        .any(|b| a.iter().zip(b).all(|(a, b)| (a - b).abs() <= CORNER))
                });
                if other_edge == edge || (corner && !(flat && other_flat)) {
                    return Err(TOUCHING.to_owned());
                }
            }
            if seen.len() >= EDGES {
                return Err(UNTOLD.to_owned());
            }
            seen.push((side, state, edge, ends, flat));
        }
    }
    Ok(())
}

/// Whether a stored edge is a straight line between two different faces that are both planes.
fn between_flat_faces(sample: &Value, topology: &Value) -> bool {
    let plane = |face: &Value| {
        let mut rows = super::json::rows(topology, "face_geometry")
            .filter(|row| row.get("face") == Some(face));
        let surface = rows.next().and_then(|row| row.get("surface"));
        rows.next().is_none() && surface.and_then(kind) == Some("plane")
    };
    text(sample, "curve_kind") == Some("line")
        && matches!(
            sample.get("faces").and_then(Value::as_array).map(Vec::as_slice),
            Some([a, b]) if a != b && plane(a) && plane(b)
        )
}

/// Whether a fillet states a radius for every edge set, at least one of them changing between
/// two ends by a stated law. A fillet read with constant radii alone does not show that its
/// variable radii were read.
pub(super) fn states_variable_fillet(operation: &Value) -> bool {
    let Some(sets) = operation.pointer("/value/sets").and_then(Value::as_array) else {
        return false;
    };
    let size = |set: &Value| set.pointer("/section/size").cloned().unwrap_or_default();
    let read = |size: &Value| match kind(size) {
        Some("radius") => size.get("value").is_some_and(|radius| !radius.is_null()),
        Some("variable") => {
            size.pointer("/value/law/kind").is_some()
                && size
                    .pointer("/value/points")
                    .and_then(Value::as_array)
                    .is_some_and(|points| {
                        points.len() >= 2
                            && points.iter().all(|point| {
                                point
                                    .pointer("/at/value/fraction")
                                    .is_some_and(|v| !v.is_null())
                                    && point.get("value").is_some_and(|v| !v.is_null())
                            })
                    })
        }
        _ => false,
    };
    kind(operation) == Some("fillet")
        && sets.iter().all(|set| read(&size(set)))
        && sets.iter().any(|set| kind(&size(set)) == Some("variable"))
}

fn section_weight(set: &Value, binder: &Binder<'_>) -> Result<Option<f64>, String> {
    set.pointer("/section/weight")
        .map(|weight| binder.plain(weight))
        .transpose()
}

/// A variable radius law with its station fractions and radii evaluated and its stated start
/// named by vertex. The stations keep their source order and placement form.
fn variable_stations(
    stations: &Value,
    edges: Option<&Value>,
    binder: &Binder<'_>,
) -> Result<Value, String> {
    let mut out = stations
        .as_object()
        .ok_or("its variable radius stations are malformed")?
        .clone();
    if let Some(points) = out.get_mut("points").and_then(Value::as_array_mut) {
        if points.len() > 256 {
            return Err("its variable radius stations exceed the blend limit".into());
        }
        for point in points {
            if let Some(fraction) = point
                .pointer_mut("/at/value/fraction")
                .filter(|v| !v.is_null())
            {
                let number = binder.plain(fraction)?;
                *fraction = json!(number);
            }
            if let Some(value) = point.get_mut("value").filter(|v| !v.is_null()) {
                let number = binder.number(value)?;
                *value = json!(number);
            }
        }
    }
    if let Some(start) = out.get_mut("chain_start").filter(|v| !v.is_null()) {
        // An unresolved start stays stated, so the writer can tell it from a missing one.
        let vertex = stated_vertex(start, edges);
        *start = match vertex {
            Some(vertex) => json!({"vertex": vertex}),
            None => json!({}),
        };
    }
    Ok(Value::Object(out))
}

/// A law that runs along the set's one picked edge is a law along a chain of that edge. It
/// starts where the edge's own direction starts, which is the first end of the pick's witness.
/// Anything else stays as stated, for the writer to refuse by name.
fn chain_of_one_edge(
    stations: &mut Value,
    picked: Option<&Value>,
    edges: &Value,
    states: &[Value],
) {
    let Some(start) = one_edge_start(stations, picked, edges, states) else {
        return;
    };
    let Some(fields) = stations.as_object_mut() else {
        return;
    };
    if let Some(points) = fields.get_mut("points").and_then(Value::as_array_mut) {
        for point in points {
            if let Some(along) = point.pointer_mut("/at/value/along") {
                *along = json!({"kind":"chain"});
            }
        }
    }
    fields.insert("chain_start".to_owned(), json!({"vertex": start}));
}

/// The vertex at the start of the one edge that every station runs along.
fn one_edge_start(
    stations: &Value,
    picked: Option<&Value>,
    edges: &Value,
    states: &[Value],
) -> Option<String> {
    if stations.get("chain_start").is_some_and(|v| !v.is_null()) {
        return None;
    }
    let picks = blend_picks(picked?).ok()?;
    let [pick] = picks.as_slice() else {
        return None;
    };
    let points = stations.get("points")?.as_array()?;
    let along_pick = |point: &Value| {
        point
            .pointer("/at/value/along")
            .filter(|along| kind(along) == Some("edge"))
            .and_then(|along| blend_picks(along).ok())
            .is_some_and(|along| matches!(along.as_slice(), [other] if other == pick))
    };
    if points.is_empty() || !points.iter().all(along_pick) {
        return None;
    }
    let [edge] = edges.pointer("/value/edges")?.as_array()?.as_slice() else {
        return None;
    };
    let state = edges.pointer("/value/state")?;
    let sample = states
        .iter()
        .find(|row| row.get("id") == Some(state))?
        .get("edge_geometry")?
        .as_array()?
        .iter()
        .find(|row| row.get("edge") == Some(edge))?;
    let from = vector(pick.pointer("/witness/endpoints/0")?)?;
    let near = |end: &str| {
        sample
            .get(end)
            .and_then(vector)
            .is_some_and(|at| at.iter().zip(from).all(|(a, b)| (a - b).abs() <= 1e-8))
    };
    let end = match (near("start"), near("end")) {
        (true, false) => "start",
        (false, true) => "end",
        _ => return None,
    };
    sample
        .pointer(&format!("/ends_vertices/{end}"))?
        .as_str()
        .map(str::to_owned)
}

/// The one vertex a chain start picks, in the same state as the set's edges.
fn stated_vertex(start: &Value, edges: Option<&Value>) -> Option<String> {
    if start.get("at")? != edges?.get("at")? {
        return None;
    }
    let picks = start
        .pointer(match start.pointer("/picks/kind")?.as_str()? {
            "named" => "/picks/value",
            "rule" => "/picks/value/resolved",
            _ => return None,
        })?
        .as_array()?;
    let [pick] = picks.as_slice() else {
        return None;
    };
    if ["context", "domain"]
        .iter()
        .any(|key| pick.get(*key).is_some_and(|v| !v.is_null()))
    {
        return None;
    }
    if let Some(rows) = pick.get("resolved").and_then(Value::as_array) {
        let mut vertices = rows.iter().filter(|row| kind(row) == Some("vertex"));
        if let Some(row) = vertices.next() {
            return match vertices.next() {
                Some(_) => None,
                None => payload(row).as_str().map(str::to_owned),
            };
        }
    }
    let target = pick.get("target")?;
    (kind(target) == Some("vertex"))
        .then(|| payload(target).as_str().map(str::to_owned))
        .flatten()
}

/// The picks a blend selection states, in source order. A rule's cached result is used when
/// it is stated. Without one, only seeds of an explicit rule with propagation off are the
/// edges themselves; a rule whose result the source does not state is refused by name. A pick
/// that is an alias of another in the same selection adds no edge; one that did not resolve
/// is refused.
pub(super) fn blend_picks(selection: &Value) -> Result<Vec<&Value>, String> {
    const EMPTY: &str = "its input edge selection is empty or exceeds the blend limit";
    let value = selection.pointer("/picks/value");
    let listed = if selection.pointer("/picks/kind").and_then(Value::as_str) == Some("rule") {
        let stated = value
            .and_then(|rule| rule.get("resolved"))
            .and_then(Value::as_array)
            .filter(|picks| !picks.is_empty());
        match stated {
            Some(picks) => picks.iter().collect(),
            None => rule_seeds(value)?,
        }
    } else {
        value
            .and_then(Value::as_array)
            .ok_or(EMPTY)?
            .iter()
            .collect()
    };
    if listed.is_empty() || listed.len() > 256 {
        return Err(EMPTY.to_owned());
    }
    let picks = unaliased(listed)?;
    if picks.is_empty() {
        return Err(EMPTY.to_owned());
    }
    Ok(picks)
}

/// The picks that add to a selection: an alias of another adds nothing, and a pick that did
/// not resolve is refused.
fn unaliased(listed: Vec<&Value>) -> Result<Vec<&Value>, String> {
    let mut picks = Vec::new();
    for pick in listed {
        match pick.pointer("/resolution/kind").and_then(Value::as_str) {
            None => picks.push(pick),
            Some("alias") => {}
            Some("unresolved") => {
                if pick.pointer("/resolution/reason").and_then(Value::as_str)
                    == Some("different_evaluation")
                {
                    return Err("its resolved historical input topology is missing".to_owned());
                }
                if pick.pointer("/resolution/reason").and_then(Value::as_str)
                    == Some("conflicting_identities")
                {
                    return Err(super::native_picks::DISAGREEMENT.to_owned());
                }
                let candidates = pick
                    .pointer("/resolution/candidates")
                    .and_then(Value::as_array)
                    .map_or(0, Vec::len);
                return Err(format!("one of its edge picks did not resolve to a single edge in its input state ({candidates} candidates), which is not supported yet"));
            }
            Some(_) => {
                return Err(
                    "one of its edge picks has a resolution that is not supported yet".to_owned(),
                )
            }
        }
    }
    Ok(picks)
}

/// Whether the source states that the blend stops at its picks: a rule whose every term has
/// propagation off. SolidCraft otherwise runs a blend on along tangent edges.
fn lists_only_its_picks(selection: Option<&Value>) -> bool {
    selection
        .filter(|selection| {
            selection.pointer("/picks/kind").and_then(Value::as_str) == Some("rule")
        })
        .and_then(|selection| selection.pointer("/picks/value/terms"))
        .and_then(Value::as_array)
        .is_some_and(|terms| {
            !terms.is_empty()
                && terms.iter().all(|term| {
                    term.pointer("/propagation/kind").and_then(Value::as_str) == Some("off")
                })
        })
}

/// The seeds of a rule that states no result, where they are the whole selection.
fn rule_seeds(rule: Option<&Value>) -> Result<Vec<&Value>, String> {
    let terms = rule
        .and_then(|rule| rule.get("terms"))
        .and_then(Value::as_array)
        .filter(|terms| !terms.is_empty() && terms.len() <= 256)
        .ok_or("its input edge selection is empty or exceeds the blend limit")?;
    if rule
        .and_then(|rule| rule.get("excluded"))
        .and_then(Value::as_array)
        .is_some_and(|excluded| !excluded.is_empty())
    {
        return Err("its edge selection removes edges by a rule whose result is not stated, which is not supported yet".to_owned());
    }
    let mut seeds = Vec::new();
    for term in terms {
        if term.pointer("/rule/kind").and_then(Value::as_str) != Some("explicit") {
            return Err("its edge selection is a rule (edges of faces, loops, or other) whose result is not stated, which is not supported yet".to_owned());
        }
        extends_as_a_blend(term.get("propagation"))?;
        seeds.extend(
            term.get("seeds")
                .and_then(Value::as_array)
                .ok_or("its input edge selection is empty or exceeds the blend limit")?,
        );
    }
    Ok(seeds)
}

/// Whether a term's propagation is one SolidCraft's blend gives from the edges themselves.
pub(super) fn extends_as_a_blend(propagation: Option<&Value>) -> Result<(), String> {
    match propagation.and_then(|p| p.get("kind")).and_then(Value::as_str) {
        Some("off") => Ok(()),
        // SolidCraft's fillet and chamfer run on along tangent edges from the edges they are
        // given, as the source's blend does, so the seeds are the picks.
        Some("connected") => connected_by_tangency(propagation.and_then(|p| p.get("value"))),
        Some("minimal") => Err("its edge selection continues past its picks only where it cannot end otherwise, which is not supported yet".to_owned()),
        _ => Err("its edge selection does not state whether it extends past its picks, which is not supported yet".to_owned()),
    }
}

/// Whether a connected propagation is the tangent chain SolidCraft runs a blend on along: one
/// that asks for tangent (G1) continuity or states none, with no angle or gap tolerance of its
/// own. A stricter or looser continuity, a tolerance, or a continuity the source names without
/// a meaning is refused by name.
fn connected_by_tangency(propagation: Option<&Value>) -> Result<(), String> {
    let stated = |key: &str| {
        propagation
            .and_then(|value| value.get(key))
            .is_some_and(|value| !value.is_null())
    };
    if stated("angle") || stated("gap") {
        return Err("its edge selection extends its picks along a tangent chain with its own angle or gap tolerance, which is not supported yet".to_owned());
    }
    if stated("continuity")
        && propagation
            .and_then(|value| value.pointer("/continuity/kind"))
            .and_then(Value::as_str)
            != Some("g1")
    {
        return Err("its edge selection extends its picks along a chain of a continuity other than tangent, which is not supported yet".to_owned());
    }
    Ok(())
}

pub(super) fn blend_edges(
    selection: &Value,
    feature: &str,
    topologies: &[Value],
) -> Result<Value, String> {
    // An explicitly unread operand is a known blend with an unresolved pick.
    // Keep its dimensions and kind so the writer can explain the refusal.
    if selection == &json!({"at":{"kind":"input"},"picks":{"kind":"unread"}}) {
        return Ok(json!({"kind":"unresolved"}));
    }
    if kind(selection) == Some("historical") {
        return Ok(selection.clone());
    }
    if !matches!(
        selection.pointer("/at/kind").and_then(Value::as_str),
        Some("input" | "pinned")
    ) || !matches!(
        selection.pointer("/picks/kind").and_then(Value::as_str),
        Some("named" | "rule")
    ) {
        return Err("its blend selection has no resolved historical input topology; unnamed or final-body edge picks are not projected yet".to_owned());
    }
    // FreeCAD can ask for every edge of its base shape, or pick a face for all of its edges.
    let freecad = feature.starts_with("fcstd:");
    let every_edge = freecad.then(|| every_edge_of(selection)).flatten();
    let face_rule = if freecad {
        None
    } else {
        super::face_edges::face_rule(selection).transpose()?
    };
    let (picks, faces) = match &face_rule {
        Some(rule) => (
            rule.listed
                .as_ref()
                .map(blend_picks)
                .transpose()?
                .unwrap_or_default(),
            unaliased(rule.faces.clone())?,
        ),
        None if every_edge.is_some() => (Vec::new(), Vec::new()),
        None => (blend_picks(selection)?, Vec::new()),
    };
    if every_edge.is_none()
        && face_rule.is_none()
        && selection.pointer("/at/kind").and_then(Value::as_str) == Some("input")
    {
        if let Some(edges) = super::native_picks::generated_edges(&picks) {
            return Ok(json!({"kind":"generated","value":{"edges":edges}}));
        }
    }
    let matches_input = |state: &&Value| {
        text(state, "input_of") == Some(feature)
            && if selection.pointer("/at/kind").and_then(Value::as_str) == Some("pinned") {
                state.get("selection_at") == selection.get("at")
            } else {
                state.get("selection_at").is_none()
            }
    };
    if topologies.len() > 10_000 {
        return Err("its input topology exceeds the blend resolution limit".to_owned());
    }
    let mut inputs = topologies.iter().filter(matches_input);
    let input = inputs.next();
    if inputs.next().is_some() {
        return Err("its historical input topology is ambiguous".to_owned());
    }
    // Evaluation deltas can retain input membership and symbolic names without
    // legacy edge samples. Preserve bounded face picks for proof on the rebuilt
    // body before this blend, rather than demanding absent legacy geometry.
    if every_edge.is_none()
        && face_rule.is_none()
        && input.is_none_or(|state| {
            state
                .get("edge_geometry")
                .and_then(Value::as_array)
                .is_none_or(Vec::is_empty)
        })
        && selection.pointer("/at/kind").and_then(Value::as_str) == Some("input")
    {
        let bounded: Option<Vec<&Value>> = picks
            .iter()
            .map(|pick| {
                let entity = pick.pointer("/target/value")?;
                (pick.pointer("/target/kind")?.as_str()? == "entity"
                    && kind(entity) == Some("bounded")
                    && pick.get("context").is_none_or(Value::is_null)
                    && pick.get("domain").is_none_or(Value::is_null))
                .then(|| payload(entity))
            })
            .collect();
        if let Some(edges) = bounded {
            return Ok(json!({"kind":"faces_edge","value":{"edges":edges}}));
        }
    }
    if input.is_none() && selection.pointer("/at/kind").and_then(Value::as_str) == Some("pinned") {
        return Err("its selected input topology does not uniquely belong to this feature".into());
    }
    let state = input.ok_or("its resolved historical input topology is missing")?;
    let members = state
        .get("edges")
        .and_then(Value::as_array)
        .filter(|members| members.len() <= 10_000)
        .ok_or("its input edges are missing")?;
    for key in ["entity_names", "edge_geometry"] {
        if state
            .get(key)
            .and_then(Value::as_array)
            .is_some_and(|rows| rows.len() > 10_000)
        {
            return Err("its input topology exceeds the blend resolution limit".into());
        }
    }
    let mut expanded = every_edge.is_some();
    let mut edges = Vec::new();
    if let Some(seed) = every_edge {
        edges = base_shape_edges(seed, selection, state, members)?
            .into_iter()
            .map(str::to_owned)
            .collect();
    } else {
        for pick in picks {
            if let Some(face) = freecad
                .then(|| picked_face(pick, state))
                .transpose()?
                .flatten()
            {
                expanded = true;
                edges.extend(
                    face_edges(face, state, members)?
                        .into_iter()
                        .map(str::to_owned),
                );
            } else if let Some(resolved) =
                super::native_picks::resolve_members(pick, state, Some("edge"), true)
            {
                for identity in resolved {
                    edges.push(
                        payload(&identity)
                            .as_str()
                            .ok_or("its input edge name is missing")?
                            .to_owned(),
                    );
                }
            } else {
                edges.push(resolve_blend_edge(pick, state, members)?.to_owned());
            }
            if edges.len() > 10_000 {
                return Err("its input topology exceeds the blend resolution limit".into());
            }
        }
    }
    for pick in faces {
        for face in super::face_edges::picked_faces(pick, state)? {
            let around = super::face_edges::boundary(face, pick, state, &edges)?;
            edges.extend(around.into_iter().map(str::to_owned));
        }
    }
    let mut seen = std::collections::HashSet::new();
    edges.retain(|id| seen.insert(id.clone()));
    if edges.is_empty() {
        return Err("its edge selection takes the edges of faces that are tangent to their neighbors all around, so the source rounds none of them".to_owned());
    }
    if expanded && edges.len() > 256 {
        return Err(
            "its picked faces or base shape have more than 256 edges, the blend limit".into(),
        );
    }
    Ok(
        json!({"kind": "historical", "value": {"state": state.get("id").ok_or("its input topology has no id")?, "edges": edges, "native": "design input edges"}}),
    )
}

/// The object a FreeCAD `UseAllEdges` rule names: the edges of one whole result, with nothing
/// removed, extended or cached.
fn every_edge_of(selection: &Value) -> Option<&Value> {
    if selection.pointer("/picks/kind")?.as_str()? != "rule" {
        return None;
    }
    let rule = selection.pointer("/picks/value")?;
    if rule.get("resolved").is_some_and(|v| !v.is_null())
        || !rule.get("excluded")?.as_array()?.is_empty()
    {
        return None;
    }
    let [term] = rule.get("terms")?.as_array()?.as_slice() else {
        return None;
    };
    if term.pointer("/rule/kind")?.as_str()? != "of"
        || term.pointer("/rule/value/kind")?.as_str()? != "edge"
        || term.get("propagation").is_some_and(|v| !v.is_null())
    {
        return None;
    }
    let [seed] = term.get("seeds")?.as_array()?.as_slice() else {
        return None;
    };
    let target = seed.get("target")?;
    matches!(kind(target), Some("feature_result" | "container_result")).then_some(target)
}

/// The edges a blend can take among `members`, each with the faces beside it. A seam has the
/// same face on both sides, and faces proven tangent along an edge leave nothing to blend;
/// FreeCAD passes over both.
fn blendable_edges<'a>(state: &'a Value, members: &'a [Value]) -> Vec<(&'a str, &'a [Value])> {
    let samples: std::collections::HashMap<&str, &Value> = state
        .get("edge_geometry")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|sample| Some((text(sample, "edge")?, sample)))
        .collect();
    members
        .iter()
        .filter_map(Value::as_str)
        .filter_map(|id| {
            let sample: &'a Value = samples.get(id).copied()?;
            let beside = sample.get("faces")?.as_array()?.as_slice();
            let seam = matches!(beside, [first, second] if first == second);
            let smooth = sample.get("smooth").and_then(Value::as_bool) == Some(true);
            (!beside.is_empty() && !seam && !smooth).then_some((id, beside))
        })
        .collect()
}

/// Whether the state lists `face`. It does only when every edge of the face was sampled, so
/// none of the face's edges can be missed.
fn whole_face(state: &Value, face: &str) -> bool {
    state
        .get("faces")
        .and_then(Value::as_array)
        .is_some_and(|faces| faces.iter().any(|v| v.as_str() == Some(face)))
}

/// Every edge of the one solid body in the input state.
fn base_shape_edges<'a>(
    seed: &Value,
    selection: &Value,
    state: &'a Value,
    members: &'a [Value],
) -> Result<Vec<&'a str>, String> {
    if kind(seed) == Some("feature_result") {
        let base = payload(seed).as_str();
        let before = text(state, "input_after").or_else(|| {
            selection
                .pointer("/at/value/value/value")
                .and_then(Value::as_str)
        });
        if base.is_none() || base != before {
            return Err(
                "it blends all edges of a shape other than the one just before it, which is not supported yet"
                    .into(),
            );
        }
    }
    let owners = state
        .get("face_owners")
        .and_then(Value::as_array)
        .filter(|owners| !owners.is_empty())
        .ok_or("its input faces are not stored, so all of its base edges are not known")?;
    let body = owners.first().and_then(|row| row.get("body"));
    if owners.iter().any(|row| row.get("body") != body) {
        return Err(
            "it blends all edges of its base, and its input holds more than one solid body".into(),
        );
    }
    if owners
        .iter()
        .any(|row| !text(row, "face").is_some_and(|face| whole_face(state, face)))
    {
        return Err(
            "an edge of its base shape has no stored geometry, so all of its edges are not known"
                .into(),
        );
    }
    let edges: Vec<_> = blendable_edges(state, members)
        .into_iter()
        .map(|(id, _)| id)
        .collect();
    if edges.is_empty() {
        return Err("its base shape has no edge to blend".into());
    }
    Ok(edges)
}

/// The face a FreeCAD pick names, `None` where it names no face.
fn picked_face<'a>(pick: &'a Value, state: &'a Value) -> Result<Option<&'a str>, String> {
    const UNKNOWN: &str =
        "its picked face is not a face of its input topology with every edge stored";
    let resolved: Vec<&str> = pick
        .get("resolved")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|row| kind(row) == Some("face"))
        .filter_map(|row| payload(row).as_str())
        .collect();
    let native = pick.get("native").filter(|name| !name.is_null());
    let names_face = native
        .and_then(|name| name.pointer("/value/value"))
        .and_then(Value::as_str)
        .and_then(|name| name.rsplit('.').next())
        .and_then(|name| name.strip_prefix("Face"))
        .is_some_and(|number| number.parse::<usize>().is_ok());
    if resolved.is_empty() && !names_face {
        return Ok(None);
    }
    if ["context", "domain"]
        .iter()
        .any(|key| pick.get(*key).is_some_and(|v| !v.is_null()))
    {
        return Err(UNKNOWN.into());
    }
    let named: Vec<&str> = if resolved.is_empty() {
        state
            .get("entity_names")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter(|row| {
                row.pointer("/entity/kind").and_then(Value::as_str) == Some("face")
                    && row.get("native") == native
            })
            .filter_map(|row| row.pointer("/entity/value").and_then(Value::as_str))
            .collect()
    } else {
        resolved
    };
    match named.as_slice() {
        [face] if whole_face(state, face) => Ok(Some(*face)),
        _ => Err(UNKNOWN.into()),
    }
}

/// The boundary edges of one face.
fn face_edges<'a>(
    face: &str,
    state: &'a Value,
    members: &'a [Value],
) -> Result<Vec<&'a str>, String> {
    let edges: Vec<_> = blendable_edges(state, members)
        .into_iter()
        .filter(|(_, beside)| beside.iter().any(|v| v.as_str() == Some(face)))
        .map(|(id, _)| id)
        .collect();
    if edges.is_empty() {
        return Err("its picked face has no edge to blend".into());
    }
    Ok(edges)
}

/// With no stored input state, a picked id names an edge of the final body only, so it cannot
/// be joined to the body before the blend. Keep each pick's witness carrier, for the writer to
/// find on the body it rebuilds. A pick the source names but gives no geometry for is kept as
/// unread beside the others, so the writer can count it and never takes the list for complete.
/// `None` unless a pick has a carrier and every other one is a whole edge or unread.
fn carrier_edges(selection: &Value) -> Option<Result<Value, String>> {
    if selection.pointer("/at/kind").and_then(Value::as_str) != Some("input") {
        return None;
    }
    let picks: Vec<&Value> = match selection.pointer("/picks/kind")?.as_str()? {
        "named" => selection
            .pointer("/picks/value")?
            .as_array()?
            .iter()
            .collect(),
        "rule" => match selection
            .pointer("/picks/value/resolved")
            .and_then(Value::as_array)
            .filter(|picks| !picks.is_empty())
        {
            Some(stated) => stated.iter().collect(),
            // A list of edges states no result of its own. A rule that does not state which
            // edges it takes is refused by name in `blend_edges`.
            None => rule_seeds(selection.pointer("/picks/value")).ok()?,
        },
        _ => return None,
    };
    if picks.is_empty() || picks.len() > 256 || picks.iter().all(|pick| unread_pick(pick)) {
        return None;
    }
    let mut edges = Vec::new();
    for pick in picks {
        if unread_pick(pick) {
            edges.push(json!({"unread": true}));
            continue;
        }
        if ["context", "domain"]
            .iter()
            .any(|key| pick.get(*key).is_some_and(|v| !v.is_null()))
        {
            return None;
        }
        let target = pick.get("target")?;
        let producer = match kind(target)? {
            "native" => None,
            "entity" => {
                let name = payload(target);
                if kind(name) != Some("generated") || kind(payload(name)) != Some("edge") {
                    return None;
                }
                Some(payload(name).get("feature")?.as_str()?)
            }
            _ => return None,
        };
        let curves = pick.pointer("/witness/curves")?.as_array()?;
        let mut edge = match curves.as_slice() {
            [] => match segment_witness(pick) {
                Some(segment) => json!({"segment": segment}),
                None => arc_witness(pick)?,
            },
            [curve] if kind(curve) == Some("circle") => {
                let mut edge = json!({"curve":curve});
                // An arc's ends tell it from another arc of the same circle.
                if let (Some(row), Some(ends)) = (edge.as_object_mut(), arc_ends(pick)) {
                    row.insert("ends".to_owned(), ends);
                }
                edge
            }
            [curve] if kind(curve) == Some("line") => json!({"curve":curve}),
            // A spline bounds its own edge only where the source states its two ends, which
            // a closed spline does not.
            [curve] if kind(curve) == Some("nurbs") && arc_ends(pick).is_some() => {
                json!({"curve":curve})
            }
            _ => return Some(Err(
                "its edge witness is not a single line, circle, or open spline carrier, which is not supported yet"
                    .to_owned(),
            )),
        };
        if let (Some(row), Some(producer)) = (edge.as_object_mut(), producer) {
            row.insert("feature".to_owned(), json!(producer));
        }
        edges.push(edge);
    }
    Some(Ok(json!({"kind":"carrier_edge","value":{"edges":edges}})))
}

/// Whether the source names a pick and states nothing else about it: no geometry, no entity it
/// resolves to, and no part of one.
fn unread_pick(pick: &Value) -> bool {
    let stated = |key: &str| pick.get(key).is_some_and(|v| !v.is_null());
    pick.get("target").and_then(kind) == Some("native")
        && pick
            .pointer("/target/value/within")
            .is_none_or(Value::is_null)
        && stated("native")
        && !["context", "domain", "witness", "resolved", "resolution"]
            .into_iter()
            .any(stated)
}

/// The two finite ends an edge pick's witness states.
fn arc_ends(pick: &Value) -> Option<Value> {
    let ends = pick.pointer("/witness/endpoints")?;
    let [start, end] = ends.as_array()?.as_slice() else {
        return None;
    };
    vector(start)?
        .into_iter()
        .chain(vector(end)?)
        .all(f64::is_finite)
        .then(|| ends.clone())
}

// An empty curve list can still state a bounded straight edge, but only when
// the direction independently agrees with its two finite, distinct endpoints, and
// the witness point, where one is stated, lies between them.
fn segment_witness(pick: &Value) -> Option<Value> {
    let ends = pick.pointer("/witness/endpoints")?.as_array()?;
    let [start, end] = ends.as_slice() else {
        return None;
    };
    let a = vector(start)?;
    let b = vector(end)?;
    let d = vector(pick.pointer("/witness/direction")?)?;
    if !a.iter().chain(&b).chain(&d).all(|v| v.is_finite()) {
        return None;
    }
    let [ax, ay, az] = a;
    let [bx, by, bz] = b;
    let delta = [bx - ax, by - ay, bz - az];
    let [dx, dy, dz] = delta;
    let [ux, uy, uz] = d;
    let length = dx.hypot(dy).hypot(dz);
    let norm = ux.hypot(uy).hypot(uz);
    if !length.is_finite() || !norm.is_finite() || length <= 1e-8 || norm <= 1e-12 {
        return None;
    }
    let dot: f64 = delta
        .iter()
        .zip(d)
        .map(|(a, b)| (a / length) * (b / norm))
        .sum();
    if (dot.abs() - 1.0).abs() > 1e-12 {
        return None;
    }
    if let Some(point) = pick
        .pointer("/witness/point")
        .filter(|point| !point.is_null())
    {
        let [px, py, pz] = vector(point)?;
        let offset = [px - ax, py - ay, pz - az];
        let run: f64 = offset
            .iter()
            .zip(delta)
            .map(|(o, d)| o * (d / length))
            .sum();
        let [rx, ry, rz] = [
            offset[0] - run * (dx / length),
            offset[1] - run * (dy / length),
            offset[2] - run * (dz / length),
        ];
        let between = run > 1e-6 && run < length - 1e-6 && rx.hypot(ry).hypot(rz) <= 1e-6;
        if !between {
            return None;
        }
    }
    Some(json!({"start":start,"end":end}))
}

/// The circular edge an empty curve list still states: two ends and the edge's middle, off
/// their chord, with the tangent there parallel to the chord. Three points fix one circle, and
/// the writer takes only a rebuilt edge that lies on it between the same ends.
fn arc_witness(pick: &Value) -> Option<Value> {
    const NEAR: f64 = 1e-6;
    let sub = |a: [f64; 3], b: [f64; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let cross = |a: [f64; 3], b: [f64; 3]| {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    let ends = arc_ends(pick)?;
    let start = vector(ends.get(0)?)?;
    let end = vector(ends.get(1)?)?;
    let middle = vector(pick.pointer("/witness/point")?)?;
    let tangent = vector(pick.pointer("/witness/direction")?)?;
    if !middle.iter().chain(&tangent).all(|v| v.is_finite()) {
        return None;
    }
    let chord = sub(end, start);
    let length = dot(chord, chord).sqrt();
    let norm = dot(tangent, tangent).sqrt();
    if !length.is_finite() || !norm.is_finite() || length <= NEAR || norm <= NEAR {
        return None;
    }
    let first = sub(middle, start);
    let second = sub(middle, end);
    let (a, b) = (dot(first, first).sqrt(), dot(second, second).sqrt());
    let bow = cross(chord, first).map(|v| v / length);
    let rise = dot(bow, bow).sqrt();
    let turned = (dot(chord, tangent) / (length * norm)).abs();
    if !a.is_finite() || !b.is_finite() || (a - b).abs() > NEAR || rise <= NEAR {
        return None;
    }
    if 1.0 - turned > NEAR {
        return None;
    }
    // The middle is `rise` above the chord, so the center lies `radius` below it.
    let radius = (length * length / 4.0 + rise * rise) / (2.0 * rise);
    let foot = [
        start[0] + chord[0] / 2.0,
        start[1] + chord[1] / 2.0,
        start[2] + chord[2] / 2.0,
    ];
    let up = sub(middle, foot).map(|v| v / rise);
    let center = [
        middle[0] - up[0] * radius,
        middle[1] - up[1] * radius,
        middle[2] - up[2] * radius,
    ];
    let axis = bow.map(|v| v / rise);
    if !radius.is_finite() || !center.iter().chain(&axis).all(|v| v.is_finite()) {
        return None;
    }
    let point = |v: [f64; 3]| json!({"x": v[0], "y": v[1], "z": v[2]});
    Some(json!({
        "curve": {"kind": "circle", "center": point(center), "axis": point(axis), "radius": radius},
        "ends": ends,
    }))
}

/// Whether each name, given by the ids of what bears it, is borne by one of `ids`.
fn bear_all(ids: &[Value], names: &[HashSet<&str>]) -> bool {
    names.iter().all(|bearers| {
        ids.iter()
            .filter_map(Value::as_str)
            .any(|id| bearers.contains(id))
    })
}

// Resolve only whole edges in the consumer's stored input state. A native name is
// provenance, never an edge id; geometry must identify exactly one member.
pub(super) fn resolve_blend_edge<'a>(
    pick: &Value,
    state: &'a Value,
    members: &'a [Value],
) -> Result<&'a str, String> {
    let refusal =
        "its blend selection is not a whole named edge, which is all that is projected yet";
    if ["context", "domain"]
        .iter()
        .any(|key| pick.get(*key).is_some_and(|v| !v.is_null()))
    {
        return Err(refusal.into());
    }
    let target = pick.get("target").ok_or(refusal)?;
    // An Onshape native id alone proves membership, not an unambiguous producer.
    if kind(target) == Some("native")
        && pick.pointer("/native/codec").and_then(Value::as_str) == Some("onshape")
        && target.pointer("/value/within/kind").and_then(Value::as_str) != Some("feature")
    {
        return Err("its native edge has no proved producing feature".into());
    }
    let resolved = pick.get("resolved").and_then(Value::as_array);
    if let Some(rows) = resolved {
        if rows.len() > 256 {
            return Err("its resolved edge list exceeds the blend limit".into());
        }
        let ids: Vec<_> = rows
            .iter()
            .filter(|row| kind(row) == Some("edge"))
            .filter_map(|row| payload(row).as_str())
            .collect();
        if let [id] = ids.as_slice() {
            if let Some(member) = members
                .iter()
                .filter_map(Value::as_str)
                .find(|member| member == id)
            {
                return Ok(member);
            }
        } else if !ids.is_empty() {
            return Err("its whole-edge pick resolves to multiple edges".into());
        }
    }
    let names = state.get("entity_names").and_then(Value::as_array);
    fn entity<'v>(row: &'v Value, key: &str) -> Option<&'v str> {
        row.get("entity")?.get(key)?.as_str()
    }
    // A state can name thousands of entities, so the names are gone through once for each name
    // looked for, not once more for each of its members.
    let having = |name: &Value| -> HashSet<&'a str> {
        let rows = names.into_iter().flatten();
        rows.filter(|row| row.get("name") == Some(name))
            .filter_map(|row| entity(row, "value"))
            .collect()
    };
    let of_target = match kind(target) {
        Some("entity") => having(payload(target)),
        _ => HashSet::new(),
    };
    if matches!(kind(target), Some("edge" | "entity")) {
        let exact: Vec<_> = members
            .iter()
            .filter_map(Value::as_str)
            .filter(|id| {
                if kind(target) == Some("edge") {
                    payload(target).as_str() == Some(*id)
                } else {
                    of_target.contains(id)
                }
            })
            .collect();
        match exact.as_slice() {
            [id] => return Ok(*id),
            [] => {}
            _ => return Err("its historical input topology is ambiguous".into()),
        }
    }
    // Exact stored native names take precedence over geometric witnesses.
    if kind(target) == Some("native") {
        if let Some(native) = pick.get("native").filter(|name| !name.is_null()) {
            let rows = names.into_iter().flatten();
            let bearers: HashSet<&str> = rows
                .filter(|row| row.get("native") == Some(native))
                .filter(|row| entity(row, "kind") == Some("edge"))
                .filter_map(|row| entity(row, "value"))
                .collect();
            let matches: Vec<_> = members
                .iter()
                .filter_map(Value::as_str)
                .filter(|id| bearers.contains(id))
                .collect();
            match matches.as_slice() {
                [id] => return Ok(*id),
                [] => {}
                _ => return Err("its historical input topology is ambiguous".into()),
            }
        }
    }
    if members.is_empty() {
        return Err("its selected edges are not in its historical input topology".into());
    }
    // The bearers of each face name that a bounded edge name states, as far as it is read below.
    let beside_target: Vec<HashSet<&str>> = match kind(target) {
        Some("entity") if kind(payload(target)) == Some("bounded") => payload(payload(target))
            .get("faces")
            .and_then(Value::as_array)
            .filter(|faces| faces.len() <= 64)
            .into_iter()
            .flatten()
            .map(having)
            .collect(),
        _ => Vec::new(),
    };
    let mut candidates = Vec::new();
    for id in members.iter().filter_map(Value::as_str) {
        let matches = match kind(target) {
            Some("edge") => payload(target).as_str() == Some(id),
            Some("entity") => {
                let name = payload(target);
                match kind(name) {
                    Some("bounded") => {
                        let faces = payload(name).get("faces").and_then(Value::as_array);
                        // End-face constraints and discriminators require a stored exact name.
                        of_target.contains(id)
                            || (payload(name).get("index").is_none()
                                && payload(name)
                                    .get("ends")
                                    .and_then(Value::as_array)
                                    .is_some_and(Vec::is_empty)
                                && faces.is_some_and(|faces| {
                                    !faces.is_empty()
                                        && faces.len() <= 64
                                        && state
                                            .get("edge_geometry")
                                            .and_then(Value::as_array)
                                            .is_some_and(|samples| {
                                                samples.iter().any(|sample| {
                                                    sample.get("edge").and_then(Value::as_str)
                                                        == Some(id)
                                                        && sample
                                                            .get("faces")
                                                            .and_then(Value::as_array)
                                                            .is_some_and(|beside| {
                                                                beside.len() == faces.len()
                                                                    && bear_all(
                                                                        beside,
                                                                        &beside_target,
                                                                    )
                                                            })
                                                })
                                            })
                                }))
                    }
                    Some("generated" | "blend" | "instance") => {
                        of_target.contains(id)
                            || resolved.is_some_and(|rows| {
                                rows.len() == 1
                                    && rows.first().is_some_and(|row| {
                                        kind(row) == Some("edge")
                                            && payload(row).as_str() == Some(id)
                                    })
                            })
                    }
                    _ => false,
                }
            }
            Some("native") => state
                .get("edge_geometry")
                .and_then(Value::as_array)
                .is_some_and(|samples| {
                    samples.iter().any(|sample| {
                        sample.get("edge").and_then(Value::as_str) == Some(id)
                            && pick
                                .get("witness")
                                .is_some_and(|witness| blend_witness_matches(witness, sample))
                    })
                }),
            _ => false,
        };
        if matches {
            candidates.push(id);
        }
    }
    if candidates.is_empty()
        && kind(target) == Some("native")
        && pick.get("witness").is_none_or(Value::is_null)
    {
        return Err("its native or generated edge identity has no resolved source geometry, which is not supported yet; its edge pick has no resolved input edge or witness".into());
    }
    let named_by_faces = kind(target) == Some("entity") && kind(payload(target)) == Some("bounded");
    if named_by_faces && candidates.is_empty() {
        // The names say more than which two faces lie beside the edge, or the edge has more
        // faces than the name states: compare the names by their meaning.
        candidates = super::edge_names::Names::new(state)
            .and_then(|names| names.bounded(payload(target), state, members))
            .ok_or("its bounded edge name is missing input topology or exceeds the blend resolution limit")?;
    }
    match candidates.as_slice() {
        [id] if named_by_faces => checked_blend_edge(pick, state, id),
        [id] => Ok(*id),
        [] if kind(target) == Some("native") => Err("its witness differs from the input edge endpoints, point, direction, or curve kind (or that geometry is missing)".into()),
        [] => Err("its selected edges are not in its historical input topology".into()),
        _ => Err("its historical input topology is ambiguous".into()),
    }
}

/// Whether an edge witness describes the sampled edge, or `None` when either side lacks the
/// geometry to compare.
pub(super) fn blend_witness_compares(witness: &Value, sample: &Value) -> Option<bool> {
    let stated = |row: &Value, key: &str| row.get(key).is_some_and(|v| !v.is_null());
    let ends = witness.get("endpoints").and_then(Value::as_array);
    let curves = witness.get("curves").and_then(Value::as_array);
    (ends.is_some_and(|ends| ends.len() == 2)
        && stated(witness, "point")
        && curves.is_none_or(|curves| curves.len() <= 1)
        && ["start", "end", "interior"]
            .iter()
            .all(|key| stated(sample, key)))
    .then(|| blend_witness_matches(witness, sample))
}

/// The one input edge a whole-edge pick's stored geometry matches: its ends, its midpoint,
/// and its direction. For a consumer that needs the edge and not the step that made it.
pub(super) fn witnessed_edge<'a>(
    pick: &Value,
    state: &Value,
    members: &'a [Value],
) -> Result<&'a str, String> {
    if ["context", "domain"]
        .iter()
        .any(|key| pick.get(*key).is_some_and(|v| !v.is_null()))
    {
        return Err("its edge pick is not a whole edge, which is not supported yet".into());
    }
    let witness = pick
        .get("witness")
        .filter(|v| !v.is_null())
        .ok_or("its edge pick states no geometry to find it in the model before it")?;
    let samples = state
        .get("edge_geometry")
        .and_then(Value::as_array)
        .ok_or("its input topology has no edge geometry")?;
    let mut matches = members.iter().filter_map(Value::as_str).filter(|id| {
        samples.iter().any(|sample| {
            sample.get("edge").and_then(Value::as_str) == Some(*id)
                && blend_witness_matches(witness, sample)
        })
    });
    let first = matches
        .next()
        .ok_or("its edge pick matches no edge of the model before it")?;
    if matches.next().is_some() {
        return Err("its edge pick matches more than one edge of the model before it".into());
    }
    Ok(first)
}

/// An edge found by the faces beside it. A witness whose two endpoints lie elsewhere
/// contradicts it. A witness that states less, or an edge without a sample, does not.
fn checked_blend_edge<'a>(pick: &Value, state: &Value, id: &'a str) -> Result<&'a str, String> {
    let position = |value: &Value| {
        let [x, y, z] = ["x", "y", "z"].map(|axis| value.get(axis).and_then(Value::as_f64));
        Some([x?, y?, z?])
    };
    let ends = pick
        .pointer("/witness/endpoints")
        .and_then(Value::as_array)
        .and_then(|ends| match ends.as_slice() {
            [a, b] => Some([position(a)?, position(b)?]),
            _ => None,
        });
    let sample = state
        .get("edge_geometry")
        .and_then(Value::as_array)
        .and_then(|samples| {
            samples
                .iter()
                .find(|sample| sample.get("edge").and_then(Value::as_str) == Some(id))
        })
        .and_then(|sample| {
            Some([
                position(sample.get("start")?)?,
                position(sample.get("end")?)?,
            ])
        });
    if let Some(([a, b], [start, end])) = ends.zip(sample) {
        let close = |a: [f64; 3], b: [f64; 3]| a.iter().zip(b).all(|(a, b)| (a - b).abs() <= 1e-8);
        if !(close(a, start) && close(b, end) || close(a, end) && close(b, start)) {
            return Err(
                "its witness has other endpoints than the input edge between its named faces"
                    .into(),
            );
        }
    }
    Ok(id)
}

fn blend_witness_matches(witness: &Value, sample: &Value) -> bool {
    let close = |a: &Value, b: &Value| {
        ["x", "y", "z"].iter().all(|axis| {
            a.get(*axis)
                .and_then(Value::as_f64)
                .zip(b.get(*axis).and_then(Value::as_f64))
                .is_some_and(|(a, b)| a.is_finite() && b.is_finite() && (a - b).abs() <= 1e-8)
        })
    };
    // Endpoints alone cannot distinguish different arcs with the same ends. Require
    // the cached interior point as well; unsupported witnesses remain named refusals.
    let Some(ends) = witness
        .get("endpoints")
        .and_then(Value::as_array)
        .filter(|v| v.len() == 2)
    else {
        return false;
    };
    let (Some(a), Some(b), Some(start), Some(end), Some(point), Some(interior)) = (
        ends.first(),
        ends.get(1),
        sample.get("start"),
        sample.get("end"),
        witness.get("point"),
        sample.get("interior"),
    ) else {
        return false;
    };
    let direction_matches = witness
        .get("direction")
        .filter(|v| !v.is_null())
        .is_none_or(|direction| {
            sample.get("tangent").is_some_and(|tangent| {
            close(direction, tangent) || {
                let opposite = json!({"x": -tangent.get("x").and_then(Value::as_f64).unwrap_or(0.0),
                    "y": -tangent.get("y").and_then(Value::as_f64).unwrap_or(0.0),
                    "z": -tangent.get("z").and_then(Value::as_f64).unwrap_or(0.0)});
                close(direction, &opposite)
            }
        })
        });
    let curves_match = witness
        .get("curves")
        .and_then(Value::as_array)
        .is_none_or(|curves| {
            curves.len() <= 1
                && curves.iter().all(|curve| {
                    let mut curve = curve;
                    for _ in 0..64 {
                        if kind(curve) != Some("transformed") {
                            break;
                        }
                        let Some(basis) = curve.pointer("/value/basis") else {
                            return false;
                        };
                        curve = basis;
                    }
                    kind(curve).is_some_and(|kind| {
                        sample.get("curve_kind").and_then(Value::as_str) == Some(kind)
                    })
                })
        });
    direction_matches
        && curves_match
        && close(point, interior)
        && ((close(a, start) && close(b, end)) || (close(a, end) && close(b, start)))
}

/// Remove only typed operands whose documented meaning leaves the profile unchanged.
/// Native maps have no universal default: never infer one from a false or zero value.
pub(super) fn without_no_effect_options(operation: &Value) -> (Value, Vec<&'static str>) {
    let mut result = operation.clone();
    let mut ignored = Vec::new();
    let name = kind(operation);
    if !matches!(name, Some("extrude" | "revolve")) {
        return (result, ignored);
    }
    let Some(data) = result.get_mut("value").and_then(Value::as_object_mut) else {
        return (result, ignored);
    };
    if name == Some("extrude") && data.get("outside").and_then(literal) == Some(&Value::Bool(false))
    {
        data.remove("outside");
        ignored.push("outside=false");
    }
    if data
        .get("fit")
        .and_then(Value::as_object)
        .is_some_and(|fit| {
            ["outer", "inner"]
                .iter()
                .all(|key| fit.get(*key).and_then(literal).and_then(Value::as_f64) == Some(0.0))
                && fit.iter().all(|(key, value)| match key.as_str() {
                    "outer" | "inner" => literal(value).and_then(Value::as_f64) == Some(0.0),
                    // Join laws have no corners to join when neither loop is offset.
                    "outer_join" | "inner_join" => true,
                    _ => false,
                })
        })
    {
        data.remove("fit");
        ignored.push("zero profile fit");
    }
    if name == Some("extrude")
        && data
            .get("draft")
            .and_then(Value::as_object)
            .is_some_and(|draft| {
                ["start", "end"].iter().all(|key| {
                    draft.get(*key).and_then(literal).and_then(Value::as_f64) == Some(0.0)
                }) && draft.iter().all(|(key, value)| match key.as_str() {
                    "start" | "end" => literal(value).and_then(Value::as_f64) == Some(0.0),
                    "neutral" => matches!(value.as_str(), Some("origin" | "start")),
                    "holes" => matches!(kind(value), Some("with_region" | "with_outer")),
                    _ => false,
                })
            })
    {
        data.remove("draft");
        ignored.push("zero draft");
    }
    (result, ignored)
}

#[cfg(test)]
mod blend_tests {
    use super::*;

    #[test]
    fn segment_witnesses_require_finite_ends_and_parallel_direction() {
        let mut pick = json!({"target":{"kind":"native","value":{}},"witness":{
            "curves":[],"endpoints":[{"x":0.0,"y":0.0,"z":0.0},{"x":6.0,"y":0.0,"z":0.0}],
            "direction":{"x":1.0,"y":0.0,"z":0.0}}});
        let selection =
            |pick: &Value| json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[pick]}});
        for direction in [1.0, -1.0] {
            pick["witness"]["direction"]["x"] = json!(direction);
            let mapped = carrier_edges(&selection(&pick)).unwrap().unwrap();
            assert_eq!(mapped["value"]["edges"][0]["segment"]["end"]["x"], 6.0);
        }
        pick["witness"]["direction"] = json!({"x":0.0,"y":1.0,"z":0.0});
        assert!(carrier_edges(&selection(&pick)).is_none());
        pick["witness"]["direction"] = json!({"x":1.0,"y":0.0,"z":0.0});
        pick["witness"]["endpoints"][1] = pick["witness"]["endpoints"][0].clone();
        assert!(carrier_edges(&selection(&pick)).is_none());
        pick["witness"]["endpoints"] = json!([]);
        assert!(carrier_edges(&selection(&pick)).is_none());
    }

    #[test]
    fn a_stated_witness_point_must_lie_between_the_ends() {
        let pick = |point: Value| {
            json!({"witness":{"point":point,"direction":{"x":1.0,"y":0.0,"z":0.0},
                "endpoints":[{"x":0.0,"y":0.0,"z":0.0},{"x":6.0,"y":0.0,"z":0.0}]}})
        };
        assert!(segment_witness(&pick(json!({"x":2.0,"y":0.0,"z":0.0}))).is_some());
        for (x, y) in [(2.0, 0.5), (0.0, 0.0), (6.0, 0.0), (8.0, 0.0)] {
            assert!(
                segment_witness(&pick(json!({"x":x,"y":y,"z":0.0}))).is_none(),
                "{x} {y}"
            );
        }
    }

    #[test]
    fn an_arc_without_a_stated_curve_is_named_by_its_ends_and_middle() {
        // A quarter of the circle of radius 5 about (1, 2, 3), in the plane z = 3.
        let half = 5.0 * std::f64::consts::FRAC_1_SQRT_2;
        let pick = |middle: [f64; 3], direction: [f64; 3]| {
            json!({"target":{"kind":"native","value":{}},"witness":{"curves":[],
                "point":{"x":middle[0],"y":middle[1],"z":middle[2]},
                "direction":{"x":direction[0],"y":direction[1],"z":direction[2]},
                "endpoints":[{"x":6.0,"y":2.0,"z":3.0},{"x":1.0,"y":7.0,"z":3.0}]}})
        };
        let edges = |pick: Value| {
            carrier_edges(&json!({"at":{"kind":"input"},
                "picks":{"kind":"named","value":[pick]}}))
            .map(|mapped| mapped.unwrap()["value"]["edges"][0].clone())
        };
        let middle = [1.0 + half, 2.0 + half, 3.0];
        let edge = edges(pick(middle, [-1.0, 1.0, 0.0])).unwrap();
        for (path, value) in [
            ("/curve/center/x", 1.0),
            ("/curve/center/y", 2.0),
            ("/curve/center/z", 3.0),
            ("/curve/radius", 5.0),
            ("/ends/0/x", 6.0),
            ("/ends/1/y", 7.0),
        ] {
            let found = edge.pointer(path).and_then(Value::as_f64).unwrap();
            assert!((found - value).abs() < 1e-9, "{path} {found}");
        }
        assert!(
            edge.pointer("/curve/axis/z")
                .unwrap()
                .as_f64()
                .unwrap()
                .abs()
                > 1.0 - 1e-9
        );
        // Off the middle, or with a tangent that is not the circle's: the curve is not known.
        assert!(edges(pick([5.0, 5.0, 3.0], [-1.0, 1.0, 0.0])).is_none());
        assert!(edges(pick(middle, [1.0, 1.0, 0.0])).is_none());
    }

    #[test]
    fn an_explicit_rule_without_propagation_selects_its_sampled_edges() {
        let seed = |y: f64| {
            json!({"target":{"kind":"native","value":{}},
                "witness":{"point":{"x":1.0,"y":y,"z":2.0},"direction":{"x":0.0,"y":0.0,"z":-1.0},
                    "endpoints":[{"x":1.0,"y":y,"z":4.0},{"x":1.0,"y":y,"z":0.0}],"curves":[]}})
        };
        let term = |y: f64| json!({"rule":{"kind":"explicit"},"seeds":[seed(y)],"propagation":{"kind":"off"}});
        let selection = json!({"at":{"kind":"input"},"picks":{"kind":"rule","value":{
            "terms":[term(3.0), term(5.0)],"excluded":[]}}});
        let segment = |y: f64| json!({"segment":{"start":{"x":1.0,"y":y,"z":4.0},"end":{"x":1.0,"y":y,"z":0.0}}});
        assert_eq!(
            carrier_edges(&selection).unwrap().unwrap(),
            json!({"kind":"carrier_edge","value":{"edges":[segment(3.0), segment(5.0)]}})
        );
        for (path, value) in [
            (
                "/picks/value/terms/0/propagation",
                json!({"kind":"minimal"}),
            ),
            ("/picks/value/terms/0/rule", json!({"kind":"synthetic"})),
            ("/picks/value/excluded", json!([seed(3.0)])),
        ] {
            let mut open = selection.clone();
            *open.pointer_mut(path).unwrap() = value;
            assert!(carrier_edges(&open).is_none(), "{path}");
            assert!(
                blend_edges(&open, "f", &[])
                    .unwrap_err()
                    .contains("not supported yet"),
                "{path}"
            );
        }
    }

    #[test]
    fn an_edge_pick_without_geometry_is_counted_beside_the_ones_that_have_it() {
        let selection =
            |picks: Value| json!({"at":{"kind":"input"},"picks":{"kind":"named","value":picks}});
        let line = json!({"target":{"kind":"native","value":{}},"witness":{
            "curves":[],"endpoints":[{"x":0.0,"y":0.0,"z":0.0},{"x":6.0,"y":0.0,"z":0.0}],
            "direction":{"x":1.0,"y":0.0,"z":0.0}}});
        let stored = json!({"target":{"kind":"native","value":{}},"witness":{"curves":[
            {"kind":"line","origin":{"x":0.0,"y":1.0,"z":0.0},
                "direction":{"x":1.0,"y":0.0,"z":0.0}}]}});
        let unread = json!({"target":{"kind":"native","value":{}},
            "native":{"codec":"synthetic","value":{"kind":"integers","value":[7, 1]}}});
        let edges = |picks: Value| {
            let mapped = carrier_edges(&selection(picks)).unwrap().unwrap();
            assert_eq!(mapped["kind"], "carrier_edge");
            mapped["value"]["edges"].clone()
        };
        let mixed = edges(json!([line, unread]));
        assert_eq!(mixed[0]["segment"]["end"]["x"], 6.0);
        assert_eq!(mixed[1], json!({"unread": true}));
        let beside = edges(json!([line, stored, unread]));
        assert_eq!(beside[1]["curve"]["kind"], "line");
        assert_eq!(beside[2], json!({"unread": true}));
        // Nothing to find on the rebuilt body: the missing input state stays the reason.
        assert!(carrier_edges(&selection(json!([unread]))).is_none());
        // Anything else the source says of a pick is not an unread pick.
        for (key, value) in [
            ("context", json!({"kind":"synthetic"})),
            ("resolved", json!([{"kind":"edge","value":"a"}])),
            ("resolution", json!({"kind":"alias"})),
        ] {
            let mut stated = unread.clone();
            stated[key] = value;
            assert!(carrier_edges(&selection(json!([line, stated]))).is_none());
        }
        let mut unnamed = unread.clone();
        unnamed.as_object_mut().unwrap().remove("native");
        assert!(carrier_edges(&selection(json!([line, unnamed]))).is_none());
        let mut scoped = unread;
        scoped["target"]["value"]["within"] = json!({"kind":"feature","value":"producer"});
        assert!(carrier_edges(&selection(json!([line, scoped]))).is_none());
    }

    #[test]
    fn an_arc_pick_keeps_the_ends_its_witness_states() {
        let circle = json!({"kind":"circle","center":{"x":0.0,"y":0.0,"z":0.0},
            "axis":{"x":0.0,"y":0.0,"z":1.0},"radius":2.0});
        let ends = json!([{"x":2.0,"y":0.0,"z":0.0},{"x":0.0,"y":2.0,"z":0.0}]);
        let edge = |witness: Value| {
            let selection = json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[
                {"target":{"kind":"native","value":{}},"witness":witness}]}});
            carrier_edges(&selection).unwrap().unwrap()["value"]["edges"][0].clone()
        };
        let arc = edge(json!({"curves":[circle],"endpoints":ends}));
        assert_eq!(arc, json!({"curve":circle,"ends":ends}));
        assert_eq!(edge(json!({"curves":[circle]})), json!({"curve":circle}));
    }

    #[test]
    fn a_spline_pick_needs_the_two_ends_its_witness_states() {
        let curve = json!({"kind":"nurbs","degree":2,"knots":[0.0,0.0,0.0,1.0,1.0,1.0],
            "poles":{"kind":"polynomial","points":[{"x":0.0,"y":0.0,"z":0.0},
                {"x":1.0,"y":2.0,"z":0.0},{"x":2.0,"y":0.0,"z":0.0}]},"periodic":false});
        let ends = json!([{"x":0.0,"y":0.0,"z":0.0},{"x":2.0,"y":0.0,"z":0.0}]);
        let edges = |witness: Value| {
            let selection = json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[
                {"target":{"kind":"native","value":{}},"witness":witness}]}});
            carrier_edges(&selection).unwrap()
        };
        let open = edges(json!({"curves":[curve],"endpoints":ends})).unwrap();
        assert_eq!(open["value"]["edges"][0], json!({"curve":curve}));
        assert!(edges(json!({"curves":[curve]})).is_err());
    }

    #[test]
    fn a_proven_native_edge_list_retains_every_input_member() {
        let selection = json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[{
            "target":{"kind":"native","value":{}},"native":{"codec":"synthetic","value":{"kind":"integers","value":[7]}},
            "resolved":[{"kind":"edge","value":"a"},{"kind":"edge","value":"b"}]}]}});
        let state = json!({"id":"input","input_of":"blend","edges":["a","b"]});
        assert_eq!(
            blend_edges(&selection, "blend", &[state]).unwrap()["value"]["edges"],
            json!(["a", "b"])
        );
    }

    #[test]
    fn inventor_scoped_generated_names_keep_the_released_edge_proof() {
        let pick = json!({"target":{"kind":"native","value":{"within":{"kind":"feature","value":"producer"}}},
            "native":{"codec":"inventor","value":{"kind":"text","value":
                "inventor:nmx:synthetic:sketch-entity:point:role:18"}}});
        let selection =
            |pick: Value| json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[pick]}});
        let mapped = blend_edges(&selection(pick.clone()), "blend", &[]).unwrap();
        assert_eq!(mapped["kind"], "generated");
        assert_eq!(mapped["value"]["edges"][0]["feature"], "producer");
        for (pointer, value) in [
            ("/native/codec", json!("other")),
            ("/target/value/within/kind", json!("sketch")),
            ("/native/value/value", json!("opaque")),
            (
                "/native/value/value",
                json!("inventor:nmx:synthetic:sketch-entity:point:role:99"),
            ),
        ] {
            let mut bad = pick.clone();
            *bad.pointer_mut(pointer).unwrap() = value;
            assert!(blend_edges(&selection(bad), "blend", &[]).is_err());
        }
        for field in ["context", "domain", "witness", "resolved"] {
            let mut bad = pick.clone();
            bad[field] = json!({});
            assert!(blend_edges(&selection(bad), "blend", &[]).is_err());
        }
        let mixed = json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[pick,{"target":{"kind":"native"}}]}});
        assert!(blend_edges(&mixed, "blend", &[]).is_err());
    }

    #[test]
    fn unknown_or_bound_tangent_propagation_is_not_a_complete_list() {
        for setting in [
            json!({"kind":"text","value":{"kind":"literal","value":"on"}}),
            json!({"kind":"text","value":{"kind":"parameter","value":"p"}}),
        ] {
            let operation = json!({"source_settings":{"dutchman:tangent_propagation":setting}});
            let refusal = blend(
                "fillet",
                &operation,
                "f",
                &[],
                false,
                &Binder::new(&Value::Null),
            )
            .unwrap_err();
            assert!(
                refusal.contains("not a resolved complete edge list"),
                "{refusal}"
            );
        }
    }

    #[test]
    fn chamfer_measures_keep_the_distances_and_mark_offset_faces() {
        let sizes = [
            (
                json!({"kind":"distance","value":{"kind":"literal","value":0.4}}),
                json!({"kind":"distance","distance":0.4}),
            ),
            (
                json!({"kind":"distances","value":{
                    "first":{"kind":"literal","value":0.4},
                    "second":{"kind":"literal","value":0.8}}}),
                json!({"kind":"two_distances","first":0.4,"second":0.8}),
            ),
        ];
        let binder = Binder::new(&Value::Null);
        for (size, spec) in sizes {
            for (measure, marked) in [("offset_faces", true), ("along_faces", false)] {
                let operation = json!({"sets":[{
                    "edges":{"at":{"kind":"input"},"picks":{"kind":"unread"}},
                    "size":size,"measure":{"kind":measure}}]});
                let (row, _) = blend("chamfer", &operation, "f", &[], false, &binder).unwrap();
                let group = &row["value"]["groups"][0];
                assert_eq!(group["spec"], spec);
                assert_eq!(
                    group.get("measure"),
                    marked.then(|| json!("offset_faces")).as_ref()
                );
            }
        }
        let other = json!({"sets":[{
            "edges":{"at":{"kind":"input"},"picks":{"kind":"unread"}},
            "size":{"kind":"distance","value":{"kind":"literal","value":0.4}},
            "measure":{"kind":"native","value":"APEX_RANGE"}}]});
        let error = blend("chamfer", &other, "f", &[], false, &binder).unwrap_err();
        assert_eq!(error, CHAMFER_MEASURE);
    }

    #[test]
    fn an_onshape_chamfer_that_offsets_its_faces_keeps_its_angle_and_its_side() {
        let binder = Binder::new(&Value::Null);
        for degrees in [30.0, 45.0, 60.0] {
            for flip in [false, true] {
                let operation = json!({"sets":[{
                    "edges":{"at":{"kind":"input"},"picks":{"kind":"unread"}},
                    "size":{"kind":"distance_angle","value":{
                        "distance":{"kind":"literal","value":0.4},
                        "angle":{"kind":"literal","value":f64::to_radians(degrees)}}},
                    "flip":{"kind":"literal","value":flip},
                    "measure":{"kind":"offset_faces"}}]});
                let feature = "onshape:model:feature#2";
                let (row, _) = blend("chamfer", &operation, feature, &[], false, &binder).unwrap();
                let group = &row["value"]["groups"][0];
                assert_eq!(group["measure"], "offset_faces");
                assert_eq!(group["spec"]["distance"], 0.4);
                assert_eq!(group["spec"]["angle"], f64::to_radians(degrees));
                assert_eq!(row["value"]["flip_direction"], flip);
            }
        }
    }

    #[test]
    fn unread_input_edges_keep_the_chamfer_and_its_dimensions() {
        let operation = json!({"sets":[{
            "edges":{"at":{"kind":"input"},"picks":{"kind":"unread"}},
            "size":{"kind":"distances","value":{
                "first":{"kind":"literal","value":0.4},
                "second":{"kind":"literal","value":0.8}}},
            "flip":{"kind":"literal","value":false}
        }],"controls":{"corners":[],"limits":[],"transitions":[]},
            "native_options":{},"source_settings":{}});
        let (row, _) = blend(
            "chamfer",
            &operation,
            "f",
            &[],
            false,
            &Binder::new(&Value::Null),
        )
        .unwrap();
        assert_eq!(row["kind"], "chamfer");
        assert_eq!(row["value"]["groups"][0]["edges"]["kind"], "unresolved");
        assert_eq!(
            row["value"]["groups"][0]["spec"],
            json!({"kind":"two_distances","first":0.4,"second":0.8})
        );
        let mut native = operation["sets"][0]["edges"].clone();
        native["native"] = json!(["unresolved source selection"]);
        assert!(blend_edges(&native, "f", &[]).is_err());
        let current = json!({"at":{"kind":"current"},"picks":{"kind":"unread"}});
        assert!(blend_edges(&current, "f", &[]).is_err());
    }

    #[test]
    fn exact_blend_names_do_not_bypass_recorded_resolution() {
        let native = json!({"codec":"synthetic","value":{"kind":"text","value":"edge"}});
        let state = json!({"edges":["synthetic:design:edge#a","synthetic:design:edge#b"],
            "entity_names":[{"entity":{"kind":"edge","value":"synthetic:design:edge#a"},"native":native}]});
        for target in [
            json!({"kind":"native","value":{}}),
            json!({"kind":"entity","value":{"kind":"generated","value":{"kind":"edge","feature":"synthetic:design:feature#1"}}}),
        ] {
            let mut pick = json!({"target":target,"native":native,"resolved":[
                {"kind":"edge","value":"synthetic:design:edge#a"},
                {"kind":"edge","value":"synthetic:design:edge#b"}]});
            let _: cadmpeg_ir::design::selection::Picked =
                serde_json::from_value(pick.clone()).unwrap();
            assert!(
                resolve_blend_edge(&pick, &state, state["edges"].as_array().unwrap())
                    .unwrap_err()
                    .contains("multiple edges")
            );
            pick["resolved"] = json!([{"kind":"edge","value":"synthetic:design:edge#b"}]);
            assert_eq!(
                resolve_blend_edge(&pick, &state, state["edges"].as_array().unwrap()).unwrap(),
                "synthetic:design:edge#b"
            );
        }
    }

    #[test]
    fn native_blend_names_resolve_only_one_input_edge() {
        // Synthetic CADIR input-state names; no native CAD bytes are read.
        let native = json!({"codec":"synthetic","value":{"kind":"text","value":"edge pick"}});
        let pick = json!({"target":{"kind":"native","value":{}},"native":native});
        for count in 0..=2 {
            let rows: Vec<_> = ["a", "b"]
                .into_iter()
                .take(count)
                .map(|id| json!({"entity":{"kind":"edge","value":id},"native":native}))
                .collect();
            let state = json!({"edges":["a","b"],"entity_names":rows});
            let result = resolve_blend_edge(&pick, &state, state["edges"].as_array().unwrap());
            match count {
                1 => assert_eq!(result.unwrap(), "a"),
                2 => assert!(result.unwrap_err().contains("ambiguous")),
                _ => assert!(result.unwrap_err().contains("no resolved source geometry")),
            }
            let mut other_codec = pick.clone();
            other_codec["native"]["codec"] = json!("other");
            assert!(
                resolve_blend_edge(&other_codec, &state, state["edges"].as_array().unwrap())
                    .is_err()
            );
            assert!(resolve_blend_edge(&pick, &state, &[]).is_err());
        }
    }

    #[test]
    fn an_edge_named_by_its_faces_is_the_one_between_bearers_of_both_names() {
        let face = |n: u32| json!({"kind":"cap","value":n});
        let named = |id: &str, n: u32| json!({"entity":{"kind":"face","value":id},"name":face(n)});
        let mut state = json!({"edges":["a","b"],
            "edge_geometry":[{"edge":"a","faces":["f1","f2"]},{"edge":"b","faces":["f1","f3"]}],
            // Two faces bear the first name, and another entity one that is not looked for.
            "entity_names":[named("f1", 1), named("f9", 1), named("f2", 2), named("f3", 3)]});
        let pick = |faces: Value| {
            json!({"target":{"kind":"entity","value":{"kind":"bounded",
                "value":{"faces":faces,"ends":[]}}}})
        };
        let resolve = |pick: &Value, state: &Value| {
            resolve_blend_edge(pick, state, state["edges"].as_array().unwrap()).map(str::to_owned)
        };
        assert_eq!(
            resolve(&pick(json!([face(1), face(2)])), &state).unwrap(),
            "a"
        );
        assert_eq!(
            resolve(&pick(json!([face(3), face(1)])), &state).unwrap(),
            "b"
        );
        // A name nothing bears, a face too few, and no face at all.
        for faces in [json!([face(1), face(4)]), json!([face(1)]), json!([])] {
            assert!(resolve(&pick(faces), &state).is_err());
        }
        // Between two edges of the same faces the pick does not tell.
        state["edge_geometry"][1]["faces"] = json!(["f2", "f1"]);
        assert!(resolve(&pick(json!([face(1), face(2)])), &state)
            .unwrap_err()
            .contains("ambiguous"));
    }

    #[test]
    fn exact_native_name_precedes_ambiguous_geometric_witnesses() {
        let native = json!({"codec":"synthetic","value":{"kind":"text","value":"edge"}});
        let sample = |id| json!({"edge":id,"start":{"x":0.,"y":0.,"z":0.},"end":{"x":2.,"y":0.,"z":0.},"interior":{"x":1.,"y":0.,"z":0.}});
        let a = sample("a");
        let state = json!({"edges":["a","b"],"edge_geometry":[a,sample("b")],"entity_names":[{"entity":{"kind":"edge","value":"a"},"native":native}]});
        let pick = json!({"target":{"kind":"native"},"native":native,"witness":{"endpoints":[a["start"],a["end"]],"point":a["interior"],"curves":[]}});
        assert_eq!(
            resolve_blend_edge(&pick, &state, state["edges"].as_array().unwrap()).unwrap(),
            "a"
        );
        let mut unnamed = state.clone();
        unnamed["entity_names"] = json!([]);
        assert!(
            resolve_blend_edge(&pick, &unnamed, unnamed["edges"].as_array().unwrap())
                .unwrap_err()
                .contains("ambiguous")
        );
    }

    #[test]
    fn current_blend_targets_resolve_only_unique_input_edges() {
        let face = json!({"kind":"generated","value":{"kind":"face","feature":"f","index":0}});
        let bounded = json!({"kind":"bounded","value":{"faces":[face],"ends":[]}});
        let sample = json!({"edge":"e","faces":["a"],"start":{"x":0.,"y":0.,"z":0.},"end":{"x":2.,"y":0.,"z":0.},"interior":{"x":1.,"y":0.,"z":0.}});
        let witness = json!({"point":sample["interior"],"endpoints":[sample["start"],sample["end"]],"curves":[]});
        let base = json!({"edges":["e"],"entity_names":[{"entity":{"kind":"face","value":"a"},"name":face}],"edge_geometry":[sample]});
        let mut picks = vec![
            json!({"target":{"kind":"edge","value":"e"}}),
            json!({"target":{"kind":"entity","value":bounded}}),
            json!({"target":{"kind":"native"},"witness":witness}),
        ];
        for name in [
            json!({"kind":"generated","value":{"kind":"edge","feature":"f","index":0}}),
            json!({"kind":"blend","value":{"feature":"f","between":[]}}),
            json!({"kind":"instance","value":{"feature":"f","instance":[1],"of":bounded}}),
        ] {
            let mut state = base.clone();
            state["entity_names"]
                .as_array_mut()
                .unwrap()
                .push(json!({"entity":{"kind":"edge","value":"e"},"name":name}));
            let pick = json!({"target":{"kind":"entity","value":name}});
            assert_eq!(
                resolve_blend_edge(&pick, &state, state["edges"].as_array().unwrap()).unwrap(),
                "e"
            );
            assert!(resolve_blend_edge(&pick, &base, base["edges"].as_array().unwrap()).is_err());
            picks.push(json!({"target":{"kind":"entity","value":name},"resolved":[{"kind":"edge","value":"e"}]}));
        }
        for pick in picks {
            assert_eq!(
                resolve_blend_edge(&pick, &base, base["edges"].as_array().unwrap()).unwrap(),
                "e"
            );
            assert!(resolve_blend_edge(&pick, &base, &[])
                .unwrap_err()
                .contains("not in"));
        }
        for pick in [
            json!({"target":{"kind":"entity","value":bounded}}),
            json!({"target":{"kind":"native"},"witness":witness}),
        ] {
            let mut state = base.clone();
            state["edges"] = json!(["e", "other"]);
            let mut other = sample.clone();
            other["edge"] = json!("other");
            state["edge_geometry"].as_array_mut().unwrap().push(other);
            assert!(
                resolve_blend_edge(&pick, &state, state["edges"].as_array().unwrap())
                    .unwrap_err()
                    .contains("ambiguous")
            );
        }
        for field in ["context", "domain"] {
            let mut pick = json!({"target":{"kind":"edge","value":"e"}});
            pick[field] = json!({});
            assert!(resolve_blend_edge(&pick, &base, base["edges"].as_array().unwrap()).is_err());
        }
        assert!(!blend_witness_matches(
            &json!({"endpoints":witness["endpoints"]}),
            &sample
        ));
    }

    // A synthetic input has two edge pieces between the same named side faces.
    // Each endpoint's face incidence is topological, independent of its coordinates.
    fn bounded_input() -> (Value, Value) {
        let face =
            |i| json!({"kind":"generated","value":{"kind":"face","feature":"base","index":i}});
        let sample = |id: &str, cap: &str, x: f64| {
            json!({
            "edge":id,"faces":["left","right"],
            "ends_faces":{"start":["left","right",cap],"end":["left","right","top"]},
            "start":{"x":x,"y":0.,"z":0.},"end":{"x":x,"y":0.,"z":2.},
            "interior":{"x":x,"y":0.,"z":1.}})
        };
        let state = json!({"edges":["a","b"],"entity_names":[
            {"entity":{"kind":"face","value":"left"},"name":face(0)},
            {"entity":{"kind":"face","value":"right"},"name":face(1)},
            {"entity":{"kind":"face","value":"bottom-a"},"name":face(2)},
            {"entity":{"kind":"face","value":"bottom-b"},"name":face(3)},
            {"entity":{"kind":"face","value":"top"},"name":face(4)}],
            "edge_geometry":[sample("a","bottom-a",0.),sample("b","bottom-b",3.)]});
        let pick = json!({"target":{"kind":"entity","value":{"kind":"bounded","value":{
            "faces":[face(0),face(1)],"ends":[face(2),face(4)]}}}});
        (state, pick)
    }

    #[test]
    fn bounded_edges_with_named_ends_resolve_one_candidate_or_narrow_several() {
        let (mut state, pick) = bounded_input();
        assert_eq!(
            resolve_blend_edge(&pick, &state, state["edges"].as_array().unwrap()).unwrap(),
            "a"
        );
        // A unique candidate is kept even without any end-vertex adjacency.
        state["edges"] = json!(["a"]);
        state["edge_geometry"][0]
            .as_object_mut()
            .unwrap()
            .remove("ends_faces");
        assert_eq!(
            resolve_blend_edge(&pick, &state, state["edges"].as_array().unwrap()).unwrap(),
            "a"
        );
    }

    #[test]
    fn bounded_edges_ignore_absent_end_names_and_empty_narrowings() {
        let (mut state, mut pick) = bounded_input();
        pick["target"]["value"]["value"]["ends"] =
            json!([{"kind":"generated","value":{"kind":"face","feature":"absent"}}]);
        assert!(
            resolve_blend_edge(&pick, &state, state["edges"].as_array().unwrap())
                .unwrap_err()
                .contains("ambiguous")
        );
        // A real named end face which meets neither candidate must not remove both.
        state["entity_names"].as_array_mut().unwrap().push(json!({
            "entity":{"kind":"face","value":"elsewhere"},"name":pick["target"]["value"]["value"]["ends"][0]}));
        assert!(
            resolve_blend_edge(&pick, &state, state["edges"].as_array().unwrap())
                .unwrap_err()
                .contains("ambiguous")
        );
        // Missing endpoint incidence is likewise no evidence to select one edge.
        state["edge_geometry"][0]
            .as_object_mut()
            .unwrap()
            .remove("ends_faces");
        state["edge_geometry"][1]
            .as_object_mut()
            .unwrap()
            .remove("ends_faces");
        assert!(
            resolve_blend_edge(&pick, &state, state["edges"].as_array().unwrap())
                .unwrap_err()
                .contains("ambiguous")
        );
        // An absent end name must not prevent another end name narrowing successfully.
        let (state, original) = bounded_input();
        pick["target"]["value"]["value"]["ends"]
            .as_array_mut()
            .unwrap()
            .push(original["target"]["value"]["value"]["ends"][0].clone());
        assert_eq!(
            resolve_blend_edge(&pick, &state, state["edges"].as_array().unwrap()).unwrap(),
            "a"
        );
    }

    #[test]
    fn bounded_edges_match_every_face_name_without_requiring_equal_face_counts() {
        let (mut state, mut pick) = bounded_input();
        // Both left and right carry the same semantic face name. One face matching
        // that name is enough; a candidate can also border additional faces.
        state["entity_names"][1]["name"] = state["entity_names"][0]["name"].clone();
        state["edge_geometry"][0]["faces"] = json!(["right", "extra", "another"]);
        pick["target"]["value"]["value"]["faces"]
            .as_array_mut()
            .unwrap()
            .pop();
        assert_eq!(
            resolve_blend_edge(&pick, &state, state["edges"].as_array().unwrap()).unwrap(),
            "a"
        );
        // An unmatched side face is mandatory, unlike an unmatched end name.
        pick["target"]["value"]["value"]["faces"][0]["value"]["feature"] = json!("absent");
        assert!(
            resolve_blend_edge(&pick, &state, state["edges"].as_array().unwrap())
                .unwrap_err()
                .contains("not in")
        );
    }

    #[test]
    fn bounded_edges_keep_exact_and_resolved_id_precedence_but_refuse_conflicting_witnesses() {
        let (mut state, mut pick) = bounded_input();
        // The faces/ends would select a; a stored exact name and then a resolved
        // member each select b. A nonmember resolved id cannot override the state.
        state["entity_names"].as_array_mut().unwrap().push(json!({
            "entity":{"kind":"edge","value":"b"},"name":pick["target"]["value"]}));
        assert_eq!(
            resolve_blend_edge(&pick, &state, state["edges"].as_array().unwrap()).unwrap(),
            "b"
        );
        pick["resolved"] = json!([{"kind":"edge","value":"a"}]);
        assert_eq!(
            resolve_blend_edge(&pick, &state, state["edges"].as_array().unwrap()).unwrap(),
            "a"
        );
        pick["resolved"] = json!([{"kind":"edge","value":"outside"}]);
        assert_eq!(
            resolve_blend_edge(&pick, &state, state["edges"].as_array().unwrap()).unwrap(),
            "b"
        );
        // Identity wins over a witness of another edge.
        let other = &state["edge_geometry"][0];
        pick["witness"] = json!({"endpoints":[other["start"],other["end"]]});
        assert_eq!(
            resolve_blend_edge(&pick, &state, state["edges"].as_array().unwrap()).unwrap(),
            "b"
        );
        // Without an identity the faces select a.
        state["entity_names"].as_array_mut().unwrap().pop();
        pick.as_object_mut().unwrap().remove("resolved");
        let members = state["edges"].as_array().unwrap();
        assert_eq!(resolve_blend_edge(&pick, &state, members).unwrap(), "a");
        // A witness that states no endpoints, or another interior point, is no contradiction.
        pick["witness"] = json!({"point":{"x":0.,"y":0.,"z":0.5}});
        assert_eq!(resolve_blend_edge(&pick, &state, members).unwrap(), "a");
        let b = &state["edge_geometry"][1];
        pick["witness"] = json!({"endpoints":[b["start"],b["end"]]});
        assert!(resolve_blend_edge(&pick, &state, members)
            .unwrap_err()
            .contains("other endpoints"));
    }

    #[test]
    fn bounded_edges_apply_source_indexes_before_end_narrowing() {
        let (mut state, mut pick) = bounded_input();
        pick["target"]["value"]["value"]["index"] = json!(7);
        // No table entry states an edge discriminator: it cannot mean edge #7.
        assert_eq!(
            resolve_blend_edge(&pick, &state, state["edges"].as_array().unwrap()).unwrap(),
            "a"
        );
        let mut other = pick["target"]["value"].clone();
        other["value"]["index"] = json!(8);
        for (id, index) in [("a", 8), ("b", 7)] {
            let mut name = other.clone();
            name["value"]["index"] = json!(index);
            // Different ends avoid exact-name precedence; adjacency still matches.
            name["value"]["ends"] = json!([]);
            state["entity_names"].as_array_mut().unwrap().push(json!({
                "entity":{"kind":"edge","value":id},"name":name}));
        }
        assert_eq!(
            resolve_blend_edge(&pick, &state, state["edges"].as_array().unwrap()).unwrap(),
            "b"
        );
        pick["target"]["value"]["value"]["index"] = json!(9);
        assert!(
            resolve_blend_edge(&pick, &state, state["edges"].as_array().unwrap())
                .unwrap_err()
                .contains("not in")
        );
    }

    #[test]
    fn bounded_blend_picks_survive_input_states_without_legacy_geometry() {
        let face = |role| {
            json!({"kind":"generated","value":{
            "kind":"face","feature":"boss","role":{"kind":role}}})
        };
        let bounded = json!({"kind":"bounded","value":{
            "faces":[face("start"),face("side")],"ends":[]}});
        let pick = json!({"target":{"kind":"entity","value":bounded}});
        let selection = json!({"at":{"kind":"input"},
            "picks":{"kind":"named","value":[pick]}});
        let mut state = json!({"id":"before","input_of":"blend","edges":["e"]});
        for geometry in [Value::Null, json!([])] {
            state["edge_geometry"] = geometry;
            let projected = blend_edges(&selection, "blend", &[state.clone()]).unwrap();
            assert_eq!(projected["kind"], "faces_edge");
            assert_eq!(projected["value"]["edges"], json!([bounded["value"]]));
        }
        assert!(
            blend_edges(&selection, "blend", &[state.clone(), state.clone()])
                .unwrap_err()
                .contains("ambiguous")
        );
        // Stored samples remain authoritative when available.
        state["edge_geometry"] = json!([{"edge":"e"}]);
        assert!(blend_edges(&selection, "blend", &[state]).is_err());
        let mut pinned = selection.clone();
        pinned["at"] = json!({"kind":"pinned","value":"earlier"});
        assert!(blend_edges(&pinned, "blend", &[]).is_err());
        let mut scoped = selection;
        scoped["picks"]["value"][0]["domain"] = json!({});
        assert!(blend_edges(&scoped, "blend", &[]).is_err());
    }

    #[test]
    fn a_blend_with_propagation_off_stops_at_its_listed_edges() {
        let state = json!({"id":"input","input_of":"blend","edges":["edge"]});
        let seed = json!({"target":{"kind":"edge","value":"edge"}});
        let rule = |propagations: &[Value]| {
            let terms: Vec<Value> = propagations
                .iter()
                .map(|value| json!({"rule":{"kind":"explicit"},"seeds":[seed],"propagation":value}))
                .collect();
            json!({"at":{"kind":"input"},"picks":{"kind":"rule","value":{"terms":terms,"excluded":[]}}})
        };
        let off = json!({"kind":"off"});
        let connected = json!({"kind":"connected","value":{}});
        let named = json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[seed]}});
        for (edges, listed) in [
            (rule(std::slice::from_ref(&off)), Some(false)),
            (rule(std::slice::from_ref(&connected)), None),
            (rule(&[off, connected]), None),
            (named, None),
        ] {
            for (kind, set) in [
                (
                    "fillet",
                    json!({"kind":"edges","edges":edges,"section":{"size":{"kind":"radius","value":{"kind":"literal","value":2.0}}},"hold":[null,null]}),
                ),
                (
                    "chamfer",
                    json!({"edges":edges,"size":{"kind":"distance","value":{"kind":"literal","value":2.0}}}),
                ),
            ] {
                let (row, _) = blend(
                    kind,
                    &json!({"sets":[set]}),
                    "blend",
                    std::slice::from_ref(&state),
                    false,
                    &Binder::new(&Value::Null),
                )
                .unwrap();
                assert_eq!(
                    row["value"]["groups"][0]
                        .get("tangent_chain")
                        .and_then(Value::as_bool),
                    listed,
                    "{kind}: {edges}"
                );
            }
        }
    }

    #[test]
    fn a_law_along_the_one_picked_edge_starts_at_the_edges_own_start() {
        let xyz = |x: f64| json!({"x":x,"y":0.,"z":0.});
        let sample = json!({"edge":"e1","start":xyz(0.),"end":xyz(10.),"interior":xyz(5.),"tangent":xyz(1.),
            "curve_kind":"line","ends_vertices":{"start":"low","end":"high"}});
        let state =
            json!({"id":"before","input_of":"blend","edges":["e1"],"edge_geometry":[sample]});
        // The source edge runs from x = 10 to x = 0, against the stored edge of the input.
        let pick = json!({"target":{"kind":"native","value":{"within":{"kind":"feature","value":"p"}}},
            "native":{"codec":"onshape","value":{"kind":"text","value":"JK"}},
            "witness":{"point":xyz(5.),"direction":xyz(-1.),"endpoints":[xyz(10.),xyz(0.)]}});
        let edges = json!({"at":{"kind":"input"},"picks":{"kind":"rule","value":{"terms":[
            {"rule":{"kind":"explicit"},"seeds":[pick.clone()],"propagation":{"kind":"off"}}]}}});
        let along =
            json!({"kind":"edge","at":{"kind":"input"},"picks":{"kind":"named","value":[pick]}});
        let station = |fraction: f64, radius: f64| {
            json!({"at":{"kind":"parameter","value":{"along":along.clone(),
                "fraction":{"kind":"literal","value":fraction}}},
                "value":{"kind":"literal","value":radius}})
        };
        let set = json!({"kind":"edges","edges":edges,"hold":[null,null],"section":{"profile":{"kind":"circular"},
            "size":{"kind":"variable","value":{"points":[station(0., 2.), station(1., 4.)],"law":{"kind":"linear"}}}}});
        let (row, _) = blend(
            "fillet",
            &json!({"sets":[set]}),
            "blend",
            std::slice::from_ref(&state),
            false,
            &Binder::new(&Value::Null),
        )
        .unwrap();
        let stations = &row["value"]["groups"][0]["radius"]["stations"];
        assert_eq!(stations["chain_start"], json!({"vertex":"high"}));
        for (index, fraction, radius) in [(0, 0., 2.), (1, 1., 4.)] {
            let point = &stations["points"][index];
            assert_eq!(point["at"]["value"]["along"], json!({"kind":"chain"}));
            assert_eq!(point["at"]["value"]["fraction"], fraction);
            assert_eq!(point["value"], radius);
        }
    }

    #[test]
    fn blend_rules_without_a_stated_result_read_only_what_they_state() {
        let sample = |id: &str, x: f64| json!({"edge":id,"start":{"x":x,"y":0.,"z":0.},"end":{"x":x+1.,"y":0.,"z":0.},"interior":{"x":x+0.5,"y":0.,"z":0.},"tangent":{"x":1.,"y":0.,"z":0.},"curve_kind":"line"});
        let state = json!({"id":"before","input_of":"blend","edges":["e1","e2"],"edge_geometry":[sample("e1",0.),sample("e2",5.)]});
        let seed = |id: &str| json!({"target":{"kind":"edge","value":id}});
        let rule = |term: Value, excluded: Value| json!({"at":{"kind":"input"},"picks":{"kind":"rule","value":{"terms":[term],"excluded":excluded}}});
        let term = |kind: Value, propagation: Option<Value>| {
            let mut term = json!({"rule":kind,"seeds":[seed("e1"),seed("e2")]});
            if let Some(propagation) = propagation {
                term["propagation"] = propagation;
            }
            term
        };
        let read =
            |selection: &Value| blend_edges(selection, "blend", std::slice::from_ref(&state));
        // Accepted: explicit seeds with propagation off are the edges.
        let off = rule(
            term(json!({"kind":"explicit"}), Some(json!({"kind":"off"}))),
            json!([]),
        );
        assert_eq!(read(&off).unwrap()["value"]["edges"], json!(["e1", "e2"]));
        // Accepted: an empty cached result falls back to the same seeds.
        let mut empty = off.clone();
        empty["picks"]["value"]["resolved"] = json!([]);
        assert_eq!(read(&empty).unwrap()["value"]["edges"], json!(["e1", "e2"]));
        // Accepted: an alias adds no edge of its own.
        let mut alias = off.clone();
        alias["picks"]["value"]["terms"][0]["seeds"][1] =
            json!({"target":{"kind":"edge","value":"e1"},"resolution":{"kind":"alias"}});
        assert_eq!(read(&alias).unwrap()["value"]["edges"], json!(["e1"]));
        // A stated chain result is still used.
        let mut chained = rule(
            term(
                json!({"kind":"explicit"}),
                Some(json!({"kind":"connected","value":{}})),
            ),
            json!([]),
        );
        chained["picks"]["value"]["resolved"] = json!([seed("e1"), seed("e2")]);
        assert_eq!(
            read(&chained).unwrap()["value"]["edges"],
            json!(["e1", "e2"])
        );
        // Accepted: seeds on a tangent chain, with no stated result, are the edges SolidCraft
        // runs the blend on along from.
        for value in [
            json!({}),
            json!({"continuity":{"kind":"g1"}}),
            json!({"continuity":{"kind":"g1"},"angle":null,"gap":null}),
        ] {
            let chain = rule(
                term(
                    json!({"kind":"explicit"}),
                    Some(json!({"kind":"connected","value":value})),
                ),
                json!([]),
            );
            assert_eq!(read(&chain).unwrap()["value"]["edges"], json!(["e1", "e2"]));
        }
        // Refused by name: the chain, the rule, the removal and the unresolved pick.
        let refused = |selection: Value, needle: &str| {
            let message = read(&selection).unwrap_err();
            assert!(message.contains(needle), "{message}");
        };
        for (value, needle) in [
            (json!({"continuity":{"kind":"g2"}}), "other than tangent"),
            (
                json!({"continuity":{"kind":"native","value":"x"}}),
                "other than tangent",
            ),
            (json!({"continuity":{}}), "other than tangent"),
            (json!({"angle":{"kind":"literal","value":0.1}}), "tolerance"),
            (json!({"gap":{"kind":"literal","value":0.1}}), "tolerance"),
        ] {
            refused(
                rule(
                    term(
                        json!({"kind":"explicit"}),
                        Some(json!({"kind":"connected","value":value})),
                    ),
                    json!([]),
                ),
                needle,
            );
        }
        refused(
            rule(
                term(json!({"kind":"explicit"}), Some(json!({"kind":"minimal"}))),
                json!([]),
            ),
            "only where it cannot end",
        );
        refused(
            rule(term(json!({"kind":"explicit"}), None), json!([])),
            "whether it extends",
        );
        refused(
            rule(
                term(
                    json!({"kind":"of","value":{"kind":"loop"}}),
                    Some(json!({"kind":"off"})),
                ),
                json!([]),
            ),
            "rule",
        );
        refused(
            rule(
                term(json!({"kind":"explicit"}), Some(json!({"kind":"off"}))),
                json!([term(json!({"kind":"explicit"}), None)]),
            ),
            "removes edges",
        );
        let mut unresolved = off;
        unresolved["picks"]["value"]["terms"][0]["seeds"][0]["resolution"] =
            json!({"kind":"unresolved","reason":"not_found"});
        refused(unresolved, "did not resolve");
        refused(
            json!({"at":{"kind":"input"},"picks":{"kind":"rule","value":{"terms":[],"excluded":[]}}}),
            "empty",
        );
    }

    /// A unit cube's top face, `z = 1`, between four side faces. The face `round` leaves it
    /// tangentially along the edge at `x = 1`: a cylinder of radius 1 about the line `x = 1,
    /// z = 0`.
    fn face_state() -> Value {
        let xyz = |p: [f64; 3]| json!({"x":p[0],"y":p[1],"z":p[2]});
        let plane =
            |origin, normal| json!({"kind":"plane","origin":xyz(origin),"normal":xyz(normal)});
        let edge = |id: &str, a: [f64; 3], b: [f64; 3], faces: [&str; 2]| {
            let middle = [(a[0] + b[0]) / 2., (a[1] + b[1]) / 2., (a[2] + b[2]) / 2.];
            json!({"edge":id,"start":xyz(a),"end":xyz(b),"interior":xyz(middle),
                "tangent":xyz([b[0] - a[0], b[1] - a[1], b[2] - a[2]]),"curve_kind":"line","faces":faces})
        };
        let surfaces = [
            ("top", plane([0., 0., 1.], [0., 0., 1.])),
            ("front", plane([0., 0., 0.], [0., 1., 0.])),
            ("back", plane([0., 1., 0.], [0., 1., 0.])),
            ("left", plane([0., 0., 0.], [1., 0., 0.])),
            (
                "round",
                json!({"kind":"cylinder","origin":xyz([1., 0., 0.]),"axis":xyz([0., 1., 0.]),"radius":1.}),
            ),
        ];
        let faces: Vec<&str> = surfaces.iter().map(|(face, _)| *face).collect();
        let geometry: Vec<Value> = surfaces
            .iter()
            .map(|(face, surface)| json!({"face":face,"surface":surface,"reversed":false}))
            .collect();
        json!({"id":"before","input_of":"blend","faces":faces,"face_geometry":geometry,
        "edges":["f","b","l","r"],
        "entity_names":[{"entity":{"kind":"face","value":"top"},"name":null,
            "native":{"codec":"onshape","value":{"kind":"text","value":"T"}}}],
        "edge_geometry":[
            edge("f", [0., 0., 1.], [1., 0., 1.], ["top", "front"]),
            edge("b", [0., 1., 1.], [1., 1., 1.], ["back", "top"]),
            edge("l", [0., 0., 1.], [0., 1., 1.], ["top", "left"]),
            edge("r", [1., 0., 1.], [1., 1., 1.], ["top", "round"]),
        ]})
    }

    fn face_selection(listed: &[&str], propagation: [Value; 2]) -> Value {
        let [first, second] = propagation;
        let face = json!({"target":{"kind":"native","value":{}},
            "native":{"codec":"onshape","value":{"kind":"text","value":"T"}}});
        let mut terms = vec![
            json!({"rule":{"kind":"of","value":{"kind":"edge"}},"seeds":[face],"propagation":second}),
        ];
        if !listed.is_empty() {
            let seeds: Vec<Value> = listed
                .iter()
                .map(|id| json!({"target":{"kind":"edge","value":id}}))
                .collect();
            terms.insert(
                0,
                json!({"rule":{"kind":"explicit"},"seeds":seeds,"propagation":first}),
            );
        }
        json!({"at":{"kind":"input"},"picks":{"kind":"rule","value":{"terms":terms,"excluded":[]}}})
    }

    #[test]
    fn a_picked_face_stands_for_the_edges_where_it_meets_its_neighbors_at_an_angle() {
        let off = || json!({"kind":"off"});
        let read = |selection: &Value, state: &Value| {
            blend_edges(selection, "blend", std::slice::from_ref(state))
        };
        let state = face_state();
        // The edge onto the round is smooth, so the source rounds nothing there.
        let rows = read(&face_selection(&[], [off(), off()]), &state).unwrap();
        assert_eq!(rows["value"]["edges"], json!(["f", "b", "l"]));
        // Listed edges and the face's edges are one set.
        let rows = read(&face_selection(&["l"], [off(), off()]), &state).unwrap();
        assert_eq!(rows["value"]["edges"], json!(["l", "f", "b"]));
        // A seam borders its face twice and is no corner.
        let mut seam = face_state();
        seam["edge_geometry"][2]["faces"] = json!(["top", "top"]);
        let rows = read(&face_selection(&[], [off(), off()]), &seam).unwrap();
        assert_eq!(rows["value"]["edges"], json!(["f", "b"]));

        let refused = |selection: Value, state: &Value, needle: &str| {
            let message = read(&selection, state).unwrap_err();
            assert!(message.contains(needle), "{message}");
        };
        let chain = json!({"kind":"connected","value":{"continuity":{"kind":"g1"}}});
        refused(
            face_selection(&["l"], [off(), chain]),
            &state,
            "differently",
        );
        let mut unread = face_state();
        unread["face_geometry"][4]["surface"] = json!({"kind":"nurbs"});
        refused(
            face_selection(&[], [off(), off()]),
            &unread,
            "tangent to its neighbor",
        );
        let mut unnamed = face_state();
        unnamed["entity_names"] = json!([]);
        refused(
            face_selection(&[], [off(), off()]),
            &unnamed,
            "does not hold the face T",
        );
        let mut open = face_state();
        open["faces"] = json!(["front", "back", "left", "round"]);
        refused(
            face_selection(&[], [off(), off()]),
            &open,
            "without its whole boundary",
        );
        let mut bare = face_state();
        bare["edge_geometry"] = json!([]);
        refused(
            face_selection(&[], [off(), off()]),
            &bare,
            "without its whole boundary",
        );
    }

    #[test]
    fn native_blend_picks_prove_input_edges_and_rule_results() {
        let sample = json!({"edge":"input-edge","start":{"x":0.,"y":0.,"z":0.},"end":{"x":2.,"y":0.,"z":0.},"interior":{"x":1.,"y":0.,"z":0.},"tangent":{"x":1.,"y":0.,"z":0.},"curve_kind":"line"});
        let witness = json!({"point":sample["interior"],"endpoints":[sample["start"],sample["end"]],"direction":sample["tangent"],"curves":[{"kind":"line","value":{}}]});
        let state = json!({"id":"before","input_of":"blend","edges":["input-edge"],"edge_geometry":[sample]});
        let mut pick = json!({"target":{"kind":"native"},"resolved":[{"kind":"edge","value":"input-edge"}],"witness":witness});
        let selection =
            |pick: &Value| json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[pick]}});
        let check =
            |pick: &Value| blend_edges(&selection(pick), "blend", std::slice::from_ref(&state));
        assert_eq!(
            check(&pick).unwrap()["value"]["edges"],
            json!(["input-edge"])
        );
        pick["resolved"][0]["value"] = json!("final-only");
        assert_eq!(
            check(&pick).unwrap()["value"]["edges"],
            json!(["input-edge"])
        );
        let rule = json!({"at":{"kind":"input"},"picks":{"kind":"rule","value":{"terms":[{"seeds":[{"target":{"kind":"native"}}]}],"excluded":[],"resolved":[pick]}}});
        assert_eq!(
            blend_edges(&rule, "blend", std::slice::from_ref(&state)).unwrap()["value"]["edges"],
            json!(["input-edge"])
        );
        for field in ["point", "direction", "endpoints", "curves"] {
            let mut bad = pick.clone();
            bad["witness"][field] = match field {
                "endpoints" => json!([sample["start"], sample["start"]]),
                "curves" => json!([{"kind":"circle"}]),
                _ => json!({"x":0.,"y":1.,"z":0.}),
            };
            assert!(check(&bad).unwrap_err().contains("differs"), "{field}");
        }
        assert!(check(&json!({"target":{"kind":"native"}}))
            .unwrap_err()
            .contains("no resolved input edge or witness"));
    }

    #[test]
    fn face_fillet_forms_report_the_stated_form_before_reading_edges() {
        let design = json!({});
        let binder = Binder::new(&design);
        for (form, reason) in [
            ("faces", "face fillets are not supported yet"),
            ("full_round", "full-round fillets are not supported yet"),
        ] {
            let operation = json!({"sets":[{"kind":form}]});
            assert_eq!(
                blend("fillet", &operation, "blend", &[], false, &binder).unwrap_err(),
                reason
            );
        }
    }

    #[test]
    fn variable_fillet_projection_evaluates_stations_and_names_the_start() {
        let selection = json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[{"target":{"kind":"edge","value":"edge"}}]}});
        let state = json!({"id":"input","input_of":"blend","edges":["edge"]});
        for start in [None, Some("first"), Some("last"), Some("off_chain")] {
            let mut stations = json!({"points":[
                {"at":{"kind":"parameter","value":{"along":{"kind":"chain"},"fraction":{"kind":"literal","value":0.0}}},"value":{"kind":"literal","value":2.0}},
                {"at":{"kind":"parameter","value":{"along":{"kind":"chain"},"fraction":{"kind":"literal","value":1.0}}},"value":{"kind":"literal","value":5.0}}
            ],"law":{"kind":"linear"}});
            if let Some(start) = start {
                stations["chain_start"] = json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[{"target":{"kind":"vertex","value":start}}]}});
            }
            let operation = json!({"sets":[{"kind":"edges","edges":selection,"section":{"size":{"kind":"variable","value":stations}}}],"native_options":{},"source_settings":{}});
            let (mapped, _) = blend(
                "fillet",
                &operation,
                "blend",
                std::slice::from_ref(&state),
                false,
                &Binder::new(&Value::Null),
            )
            .unwrap();
            let mut expected = stations.clone();
            for (index, (fraction, radius)) in [(0.0, 2.0), (1.0, 5.0)].into_iter().enumerate() {
                expected["points"][index]["at"]["value"]["fraction"] = json!(fraction);
                expected["points"][index]["value"] = json!(radius);
            }
            if let Some(start) = start {
                expected["chain_start"] = json!({"vertex": start});
            }
            assert_eq!(
                mapped["value"]["groups"][0]["radius"],
                json!({"kind":"variable","stations":expected})
            );
        }
    }

    #[test]
    fn typed_fillet_sets_keep_their_input_edges_and_radius() {
        let selection = json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[{"target":{"kind":"edge","value":"edge"}}]}});
        let mut operation = json!({"sets":[{"kind":"edges","edges":selection,"section":{"size":{"kind":"radius","value":{"kind":"literal","value":2.0}}},"hold":[null,null]}],"controls":{"corners":[],"limits":[],"transitions":[]},"native_options":{},"source_settings":{}});
        let state = json!({"id":"input","input_of":"blend","edges":["edge"]});
        let (row, _) = blend(
            "fillet",
            &operation,
            "blend",
            std::slice::from_ref(&state),
            false,
            &Binder::new(&Value::Null),
        )
        .unwrap();
        for style in [Value::Null, json!({"kind":"rolling_ball"})] {
            operation["corner_style"] = style;
            let (mapped, _) = blend(
                "fillet",
                &operation,
                "blend",
                std::slice::from_ref(&state),
                false,
                &Binder::new(&Value::Null),
            )
            .unwrap();
            assert_eq!(mapped, row);
        }
        // Optional section fields can be explicit nulls on the design wire.
        // Absence of a profile must retain the ordinary circular fillet.
        let mut nullable = operation.clone();
        nullable["sets"][0]["section"]["profile"] = Value::Null;
        let (mapped, _) = blend(
            "fillet",
            &nullable,
            "blend",
            std::slice::from_ref(&state),
            false,
            &Binder::new(&Value::Null),
        )
        .unwrap();
        assert_eq!(mapped, row);
        nullable["sets"][0]["section"]["profile"] = json!({"kind":"conic"});
        assert_eq!(
            blend(
                "fillet",
                &nullable,
                "blend",
                std::slice::from_ref(&state),
                false,
                &Binder::new(&Value::Null),
            )
            .unwrap_err(),
            "its blend profile is not supported yet"
        );
        // Legacy groups have a separate stated-field gate from typed sets.
        let mut legacy = json!({"groups":[{
            "edges":operation["sets"][0]["edges"],
            "radius":{"kind":"constant","radius":{"kind":"literal","value":2.0}}
        }]});
        for style in [Value::Null, json!({"kind":"rolling_ball"})] {
            legacy["corner_style"] = style;
            let (mapped, _) = blend(
                "fillet",
                &legacy,
                "blend",
                std::slice::from_ref(&state),
                false,
                &Binder::new(&Value::Null),
            )
            .unwrap();
            assert_eq!(mapped, row);
        }
        for location in ["/controls", "/sets/0", "/sets/0/section"] {
            let mut nested = operation.clone();
            nested.as_object_mut().unwrap().remove("corner_style");
            nested.pointer_mut(location).unwrap()["corner_style"] = json!({"kind":"rolling_ball"});
            let (mapped, _) = blend(
                "fillet",
                &nested,
                "blend",
                std::slice::from_ref(&state),
                false,
                &Binder::new(&Value::Null),
            )
            .unwrap();
            assert_eq!(mapped, row);
        }
        legacy["groups"][0]["corner_style"] = json!({"kind":"rolling_ball"});
        let (mapped, _) = blend(
            "fillet",
            &legacy,
            "blend",
            std::slice::from_ref(&state),
            false,
            &Binder::new(&Value::Null),
        )
        .unwrap();
        assert_eq!(mapped, row);
        for (style, reason) in [
            (
                json!({"kind":"setback"}),
                "setback fillet corners are not supported yet",
            ),
            (
                json!({"kind":"native","value":"synthetic"}),
                "its corner style is not supported yet",
            ),
        ] {
            operation["corner_style"] = style;
            assert_eq!(
                blend(
                    "fillet",
                    &operation,
                    "blend",
                    std::slice::from_ref(&state),
                    false,
                    &Binder::new(&Value::Null),
                )
                .unwrap_err(),
                reason
            );
        }
        assert_eq!(
            row["value"]["groups"][0]["radius"],
            json!({"kind":"constant","radius":2.0})
        );
        assert_eq!(
            row["value"]["groups"][0]["edges"]["value"]["state"],
            "input"
        );
    }

    #[test]
    fn named_blend_edges_resolve_even_with_informative_native_text() {
        let state = json!({"id":"input","input_of":"blend","edges":["edge"]});
        let mut selection = json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[{"target":{"kind":"edge","value":"edge"}}]}});
        let expected = blend_edges(&selection, "blend", std::slice::from_ref(&state)).unwrap();
        selection["native"] = json!("synthetic source annotation");
        assert_eq!(
            blend_edges(&selection, "blend", std::slice::from_ref(&state)).unwrap(),
            expected
        );
        selection["picks"]["value"][0]["target"]["value"] = json!("missing");
        assert!(blend_edges(&selection, "blend", &[state])
            .unwrap_err()
            .contains("not in"));
    }

    #[test]
    fn named_blend_edges_use_only_the_features_own_input_state() {
        let selection = json!({"at": {"kind": "input"}, "picks": {"kind": "named", "value": [{"target": {"kind": "edge", "value": "edge"}}]}});
        let state = json!({"id": "input", "input_of": "blend", "edges": ["edge"]});
        let mapped = blend_edges(&selection, "blend", std::slice::from_ref(&state)).unwrap();
        assert_eq!(mapped["value"]["state"], "input");
        assert_eq!(mapped["value"]["edges"], json!(["edge"]));
        assert!(
            blend_edges(&selection, "other", std::slice::from_ref(&state))
                .unwrap_err()
                .contains("missing")
        );
        assert!(blend_edges(&selection, "blend", &[state.clone(), state])
            .unwrap_err()
            .contains("ambiguous"));
        assert!(blend_edges(
            &selection,
            "blend",
            &[json!({"id": "input", "input_of": "blend", "edges": []})]
        )
        .unwrap_err()
        .contains("not in"));
    }

    #[test]
    fn blends_resolve_parameter_dimensions_without_evaluating_expressions() {
        for (kind, key, field, law) in [
            ("fillet", "radius", "radius", "constant"),
            ("chamfer", "spec", "distance", "distance"),
        ] {
            for binding in ["literal", "parameter", "negated"] {
                for resolved in [true, false] {
                    let mut design = json!({"parameters":[{
                        "id":"size", "name":"Blend size",
                        "kind":{"kind":"quantity","value":{"length":1,"mass":0,"angle":0,"time":0}},
                        "unit":[{"symbol":"mm","power":1}],
                        "definition":{"kind":"driven"},
                        "value": if resolved { json!({"kind":"number","value":2.0}) } else { Value::Null }
                    }]});
                    if !resolved {
                        design["parameters"][0]
                            .as_object_mut()
                            .unwrap()
                            .remove("value");
                    }
                    let binder = Binder::new(&design);
                    let mut dimension = json!({"kind":law});
                    dimension[field] = json!({"kind":binding,"value":
                        if binding == "literal" { json!(2.0) } else { json!("size") }});
                    let mut group = json!({"edges":{"kind":"historical","value":{"state":"input","edges":["edge"]}}});
                    group[key] = dimension;
                    let result = blend(
                        kind,
                        &json!({"groups":[group]}),
                        "blend",
                        &[],
                        false,
                        &binder,
                    );
                    if resolved || binding == "literal" {
                        let (row, _) = result.unwrap();
                        assert_eq!(
                            row["value"]["groups"][0][key][field],
                            if binding == "negated" { -2.0 } else { 2.0 }
                        );
                        assert_eq!(
                            binder.take(),
                            if binding == "literal" {
                                vec![]
                            } else {
                                vec!["Blend size"]
                            }
                        );
                    } else {
                        let reason = result.unwrap_err();
                        assert!(reason.contains("Blend size"), "{reason}");
                        assert!(reason.contains("no resolved value"), "{reason}");
                    }
                }
            }
        }
    }

    #[test]
    fn design_blends_keep_input_selections_and_literal_dimensions() {
        for (kind, key, law) in [
            (
                "fillet",
                "radius",
                json!({"kind": "constant", "radius": {"kind": "literal", "value": 2.0}}),
            ),
            (
                "chamfer",
                "spec",
                json!({"kind": "distance", "distance": {"kind": "literal", "value": 1.0}}),
            ),
        ] {
            let edges =
                json!({"kind": "historical", "value": {"state": "input", "edges": ["edge"]}});
            let mut group = json!({"edges": edges});
            group[key] = law;
            let operation = json!({"groups": [group]});
            let (mapped, _) = blend(
                kind,
                &operation,
                "blend",
                &[],
                false,
                &Binder::new(&Value::Null),
            )
            .unwrap();
            assert_eq!(mapped["value"]["groups"][0]["edges"], edges);
            assert!(mapped["value"]["groups"][0][key][if kind == "fillet" {
                "radius"
            } else {
                "distance"
            }]
            .is_number());
            let mut missing = operation.clone();
            missing["groups"][0]["edges"] = json!({"kind": "native", "value": "pick"});
            assert!(blend(
                kind,
                &missing,
                "blend",
                &[],
                false,
                &Binder::new(&Value::Null)
            )
            .unwrap_err()
            .contains("historical input topology"));
            let mut setback = operation.clone();
            setback["setbacks"] = json!([{"vertex": "corner"}]);
            assert!(blend(
                kind,
                &setback,
                "blend",
                &[],
                false,
                &Binder::new(&Value::Null)
            )
            .unwrap_err()
            .contains("vertex setbacks"));
            let mut bound = operation;
            bound["groups"][0][key][if kind == "fillet" {
                "radius"
            } else {
                "distance"
            }] = json!({"kind": "parameter", "value": "size"});
            assert!(blend(
                kind,
                &bound,
                "blend",
                &[],
                false,
                &Binder::new(&Value::Null)
            )
            .unwrap_err()
            .contains("parameter"));
        }
    }
}

#[cfg(test)]
mod face_extent_tests {
    use super::super::tests::{feature_id, sketch_id, square_sketch};
    use super::*;

    #[test]
    fn unstated_hole_draft_requires_one_proven_loop() {
        let draft = json!({"neutral":"origin","end":{"kind":"literal","value":0.125}});
        let span = json!({"kind":"between","start":{"kind":"at_origin"},
            "end":{"kind":"amount","value":{"kind":"literal","value":8.0}}});
        for (profile, admitted) in [
            (
                json!({"kind":"sketch_profiles","value":{"sketch":"s","profiles":[0]}}),
                true,
            ),
            (
                json!({"kind":"sketch_profiles","value":{"sketch":"s","profiles":[0,1]}}),
                false,
            ),
            (
                json!({"kind":"sketch_profiles","value":{"sketch":"s","profiles":[]}}),
                false,
            ),
            (
                json!({"kind":"sketch_selection","value":{"sketch":"s","selections":["opaque"]}}),
                false,
            ),
            (json!({"kind":"unresolved"}), false),
            (
                json!({"kind":"sketch_regions","value":{"sketch":"s","regions":[
                    {"kind":"trimmed","outer_boundary":[],"hole_boundaries":[]}]}}),
                true,
            ),
            (
                json!({"kind":"sketch_regions","value":{"sketch":"s","regions":[
                    {"kind":"trimmed","outer_boundary":[],"hole_boundaries":[[]]}]}}),
                false,
            ),
            (
                json!({"kind":"sketch_regions","value":{"sketch":"s","regions":[
                    {"kind":"loops","outer":0,"holes":[]},{"kind":"loops","outer":1,"holes":[]}]}}),
                false,
            ),
        ] {
            let mut row = Map::new();
            row.insert("profile".into(), json!({"kind":"planar","value":profile}));
            row.insert(
                "extent".into(),
                json!({"kind":"one_sided","side":{"kind":"blind","distance":8.0}}),
            );
            let result = extrude_draft(
                &draft,
                Some(&span),
                &mut row,
                &Binder::new(&Value::Null),
                false,
            );
            assert_eq!(result.is_ok(), admitted);
            if admitted {
                assert_eq!(row["extent"]["side"]["draft"], json!(-0.125));
                assert!(!row.contains_key("inner_wire_taper"));
                let mut unknown_neutral = draft.clone();
                unknown_neutral.as_object_mut().unwrap().remove("neutral");
                assert!(extrude_draft(
                    &unknown_neutral,
                    Some(&span),
                    &mut row,
                    &Binder::new(&Value::Null),
                    false
                )
                .is_err());
            }
        }
    }

    #[test]
    fn stated_extrusion_modes_are_named_in_the_refusal() {
        let d = json!({"scopes":[{"definition":"part","roots":["root"]}],"containers":[{"kind":"ordered","value":{"id":"root","kind":"timeline","members":[]}}]});
        let plan = Plan::new(&d).unwrap();
        let sketches = Sketches::new(&d);
        for mode in [json!("surface"), json!({"kind":"native"}), json!({})] {
            let why = extrude(
                &json!({"mode":mode}),
                "f",
                &plan,
                &sketches,
                &Binder::new(&d),
            )
            .unwrap_err();
            assert!(why.contains("extrusion mode"));
            assert!(why.contains("not supported yet"));
        }
    }

    #[test]
    fn curve_profiles_keep_selected_entities_and_their_carrier() {
        let (sketch, entities) = square_sketch(1, 1);
        let entity = entities.first().unwrap()["id"].clone();
        let d = json!({"scopes":[{"definition":"part","roots":["root"]}],
            "containers":[{"kind":"ordered","value":{"id":"root","kind":"timeline","members":[
                {"kind":"feature","value":feature_id(1)}, {"kind":"feature","value":feature_id(2)}]}}],
            "features":[{"id":feature_id(1),"definition":{"operation":{"kind":"sketch","value":sketch_id(1)}}},
                {"id":feature_id(2),"definition":{"operation":{"kind":"revolve","value":{}}}}],
            "sketches":[sketch],"sketch_entities":entities});
        let plan = Plan::new(&d).unwrap();
        let sketches = Sketches::new(&d);
        let selection = json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[{"target":{"kind":"sketch_entity","value":entity}}]}});
        let (selected, dependencies) =
            swept_profile(Some(&selection), &feature_id(2), &plan, &sketches, true).unwrap();
        assert_eq!(selected["value"]["entities"], json!([entity]));
        assert_eq!(dependencies, [feature_id(1)]);
        let mut feature_pick = selection.clone();
        feature_pick["picks"]["value"] =
            json!([{"target":{"kind":"feature_result","value":feature_id(1)}}]);
        assert_eq!(
            profile(Some(&feature_pick), &feature_id(2), &plan, &sketches).unwrap(),
            (sketch_id(1).as_str(), feature_id(1).as_str())
        );
        feature_pick["picks"]["value"][0]["target"]["value"] = json!(feature_id(2));
        assert!(
            profile(Some(&feature_pick), &feature_id(2), &plan, &sketches)
                .unwrap_err()
                .contains("feature_result")
        );
        for target_kind in ["unresolved", "body", "curve", "edge", "vertex"] {
            feature_pick["picks"]["value"][0]["target"] =
                json!({"kind":target_kind,"value":"generic"});
            assert!(
                profile(Some(&feature_pick), &feature_id(2), &plan, &sketches)
                    .unwrap_err()
                    .contains(target_kind)
            );
        }
    }

    #[test]
    fn a_profile_of_disjoint_loops_depends_on_the_feature() {
        let (sketch, _) = square_sketch(1, 1);
        let round = |id: &str, u: f64| {
            json!({"id":id,"sketch":sketch_id(1),"construction":false,"definition":{"kind":"free",
                "value":{"kind":"circle","value":{"center":{"u":u,"v":0.0},"radius":1.0}}}})
        };
        let selection = json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[
            {"target":{"kind":"sketch_region","value":{"sketch":sketch_id(1),
                "region":{"outer":[{"entity":"a"},{"entity":"b"}],"holes":[]}}}}]}});
        let d = json!({"scopes":[{"definition":"part","roots":["root"]}],
            "containers":[{"kind":"ordered","value":{"id":"root","kind":"timeline","members":[
                {"kind":"feature","value":feature_id(1)}, {"kind":"feature","value":feature_id(2)}]}}],
            "features":[{"id":feature_id(1),"definition":{"operation":{"kind":"sketch","value":sketch_id(1)}}},
                {"id":feature_id(2),"definition":{"operation":{"kind":"extrude","value":{"profile":selection}}}}],
            "sketches":[sketch],"sketch_entities":[round("a", 0.0), round("b", 4.0)]});
        let plan = Plan::new(&d).unwrap();
        let sketches = Sketches::new(&d);
        let read =
            |several| swept_profile(Some(&selection), &feature_id(2), &plan, &sketches, several);
        let (selected, _) = read(true).unwrap();
        assert_eq!(selected["value"]["profiles"], json!([0, 1]));
        assert!(read(false)
            .unwrap_err()
            .contains("this feature takes one region"));
    }

    #[test]
    fn native_region_picks_use_the_tagged_target_text() {
        let (sketch, entities) = square_sketch(1, 1);
        let d = json!({"scopes":[{"definition":"part","roots":["root"]}],
            "containers":[{"kind":"ordered","value":{"id":"root","kind":"timeline","members":[
                {"kind":"feature","value":feature_id(1)}, {"kind":"feature","value":feature_id(2)}]}}],
            "features":[{"id":feature_id(1),"definition":{"operation":{"kind":"sketch","value":sketch_id(1)}}},
                {"id":feature_id(2),"definition":{"operation":{"kind":"revolve","value":{}}}}],
            "sketches":[sketch],"sketch_entities":entities});
        let plan = Plan::new(&d).unwrap();
        let sketches = Sketches::new(&d);
        let mut selection = json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[
            {"target":{"kind":"sketch","value":sketch_id(1)}},
            {"target":{"kind":"native","value":{"codec":"f3d","value":{"kind":"text","value":"synthetic-region"}}}}]}});
        let (selected, dependencies) =
            swept_profile(Some(&selection), &feature_id(2), &plan, &sketches, true).unwrap();
        assert_eq!(
            selected,
            json!({"kind":"sketch_selection","value":{"sketch":sketch_id(1),"selections":["synthetic-region"]}})
        );
        assert_eq!(dependencies, [feature_id(1)]);
        selection["picks"]["value"][1]["target"]["value"]["value"]["kind"] = json!("bytes");
        assert!(swept_profile(Some(&selection), &feature_id(2), &plan, &sketches, true).is_err());
    }

    #[test]
    fn missing_revolve_operands_keep_the_named_refusal() {
        let d = json!({"scopes":[{"definition":"part","roots":["root"]}],"containers":[{"kind":"ordered","value":{"id":"root","kind":"timeline","members":[]}}]});
        let plan = Plan::new(&d).unwrap();
        let sketches = Sketches::new(&d);
        let binder = Binder::new(&d);
        let row = revolve(&json!({"profile":{"at":{"kind":"input"},"picks":{"kind":"unread"}},"output":{"body":{"kind":"solid"},"boolean":{"kind":"new_body"}}}), "f", &plan, &sketches, &binder).unwrap().0;
        assert_eq!(row["value"]["construction"]["kind"], "unresolved");
        assert_eq!(row["value"]["construction"]["value"]["kind"], "profile");
    }

    #[test]
    fn an_open_revolve_cut_keeps_its_material_side() {
        let d = json!({"scopes":[{"definition":"part","roots":["root"]}],"containers":[{"kind":"ordered","value":{"id":"root","kind":"timeline","members":[]}}]});
        let plan = Plan::new(&d).unwrap();
        let sketches = Sketches::new(&d);
        let binder = Binder::new(&d);
        let row = revolve(&json!({"profile":{"at":{"kind":"input"},"picks":{"kind":"unread"}},
            "native_options":{OPEN_PROFILE_SIDE:{"kind":"text","value":{"kind":"literal","value":"left"}}},
            "output":{"body":{"kind":"solid"},"boolean":{"kind":"apply","op":{"kind":"cut"}}}}), "f", &plan, &sketches, &binder).unwrap().0;
        assert_eq!(row["value"]["open_side"], "left");
    }

    #[test]
    fn face_origins_and_limits_preserve_historical_operands() {
        let (sketch, entities) = square_sketch(1, 1);
        let d = json!({"scopes":[{"definition":"part","roots":["root"]}],
            "containers":[{"kind":"ordered","value":{"id":"root","kind":"timeline","members":[
                {"kind":"feature","value":feature_id(1)}, {"kind":"feature","value":feature_id(2)}]}}],
            "features":[{"id":feature_id(1),"definition":{"operation":{"kind":"sketch","value":sketch_id(1)}}},
                {"id":feature_id(2),"definition":{"operation":{"kind":"extrude","value":{}}}}],
            "sketches":[sketch],"sketch_entities":entities});
        let mut plan = Plan::new(&d).unwrap();
        plan.input_topologies =
            vec![json!({"id":"input","input_of":feature_id(2),"faces":["test:brep:face#1"]})];
        plan.input_topologies_by_feature
            .insert(feature_id(2), vec![0]);
        let faces = json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[{"target":{"kind":"entity","value":{"kind":"generated","value":{"kind":"face","feature":feature_id(1),"index":0}}},"resolved":[{"kind":"face","value":"test:brep:face#1"}]}]}});
        let operation = json!({"profile":super::super::tests::whole_sketch(1),
            "direction":{"kind":"profile_normal"},
            "origin":{"kind":"faces","value":{"faces":faces,"offset":{"kind":"literal","value":2.0}}},
            "span":{"kind":"between","start":{"kind":"at_origin"},"end":{"kind":"to_geometry","value":{
                "target":faces,"offset":{"kind":"translated","value":{"kind":"literal","value":3.0}}}}},
            "output":{"body":{"kind":"solid"},"boolean":{"kind":"new_body"}}});
        let run = |op: &Value, plan: &Plan| {
            extrude(
                op,
                &feature_id(2),
                plan,
                &Sketches::new(&d),
                &Binder::new(&d),
            )
        };
        let (row, dependencies) = run(&operation, &plan).unwrap();
        assert_eq!(row["value"]["start"]["kind"], "from_face");
        assert_eq!(row["value"]["start"]["offset"], 2.0);
        assert_eq!(row["value"]["extent"]["side"]["termination"]["offset"], 3.0);
        assert_eq!(row["value"]["start"]["face"]["value"]["state"], "input");
        assert_eq!(dependencies, vec![feature_id(1)]);
        // A span against the direction reverses travel but leaves the start where it is.
        let mut against = operation.clone();
        against["span"] = json!({"kind":"between","start":operation["span"]["end"],
            "end":{"kind":"at_origin"}});
        let (row, _) = run(&against, &plan).unwrap();
        assert_eq!(row["value"]["direction"]["kind"], "reversed_profile_normal");
        assert_eq!(row["value"]["start"]["offset"], -2.0);
        // A parameter keeps its sign relation to the start, also where its value is zero.
        for value in [2.0, 0.0] {
            let mut bound = d.clone();
            bound["parameters"] = json!([{"id":"lift","name":"lift",
                "kind":{"kind":"quantity","value":{"length":1,"mass":0,"angle":0,"time":0}},
                "unit":[{"symbol":"mm","power":1}],"definition":{"kind":"driven"},
                "value":{"kind":"number","value":value}}]);
            for (binding, stated) in [("parameter", false), ("negated", true)] {
                for (operation, turned) in [(&operation, false), (&against, true)] {
                    let mut operation = operation.clone();
                    operation["origin"]["value"]["offset"] = json!({"kind":binding,"value":"lift"});
                    let (row, _) = extrude(
                        &operation,
                        &feature_id(2),
                        &plan,
                        &Sketches::new(&bound),
                        &Binder::new(&bound),
                    )
                    .unwrap();
                    let start = &row["value"]["start"];
                    assert_eq!(start["parameter"], "lift");
                    assert_eq!(start["parameter_negated"], stated != turned);
                }
            }
        }
        // Native from-face origins use the same historical witness proof as limits.
        let surface =
            json!({"kind":"plane","origin":{"x":0,"y":0,"z":7},"normal":{"x":0,"y":0,"z":1}});
        plan.input_topologies[0]["face_geometry"] =
            json!([{"face":"test:brep:face#1","surface":surface}]);
        let mut from_face = operation.clone();
        from_face["origin"]["value"]["faces"]["picks"]["value"] = json!([{
            "target":{"kind":"native"},"resolved":[{"kind":"face","value":"final-only"}],
            "witness":{"surface":surface}}]);
        let (from_row, _) = run(&from_face, &plan).unwrap();
        assert_eq!(
            from_row["value"]["start"]["face"]["value"]["faces"],
            json!(["test:brep:face#1"])
        );
        let mut face_profile = operation.clone();
        face_profile["profile"] = json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[{
            "target":{"kind":"feature_result","value":feature_id(1)},
            "resolved":[{"kind":"face","value":"test:brep:face#1"}]}]}});
        let (row, dependencies) = run(&face_profile, &plan).unwrap();
        assert_eq!(row["value"]["profile"]["value"]["kind"], "historical");
        assert!(dependencies.is_empty());
        // A planar witness without a resolved ID used to fall through to sketch refusal.
        face_profile["profile"]["picks"]["value"] = json!([{
            "target":{"kind":"native"}, "witness":{"surface":surface}}]);
        let (row, _) = run(&face_profile, &plan).unwrap();
        assert_eq!(
            row["value"]["profile"]["value"]["value"]["faces"],
            json!(["test:brep:face#1"])
        );
        let mut mixed = face_profile.clone();
        mixed["profile"]["picks"]["value"]
            .as_array_mut()
            .unwrap()
            .push(json!({
            "target":{"kind":"sketch","value":sketch_id(1)}}));
        assert!(run(&mixed, &plan).is_err());
        plan.input_topologies[0]["face_geometry"]
            .as_array_mut()
            .unwrap()
            .push(json!({
            "face":"other-face", "surface":surface}));
        plan.input_topologies[0]["faces"]
            .as_array_mut()
            .unwrap()
            .push(json!("other-face"));
        assert!(run(&face_profile, &plan)
            .unwrap_err()
            .contains("more than one"));
        plan.input_topologies.clear();
        assert!(run(&face_profile, &plan).unwrap_err().contains("topology"));
        let (unresolved, _) = run(&operation, &plan).unwrap();
        assert_eq!(unresolved["kind"], "extrude");
        assert_eq!(unresolved["value"]["start"]["face"]["kind"], "unresolved");
        assert_eq!(
            unresolved["value"]["extent"]["side"]["termination"]["face"]["kind"],
            "unresolved"
        );
    }

    #[test]
    fn a_native_face_pick_is_a_profile_for_extrude_revolve_and_sweep() {
        let (sketch, entities) = square_sketch(1, 1);
        let d = json!({"scopes":[{"definition":"part","roots":["root"]}],
            "containers":[{"kind":"ordered","value":{"id":"root","kind":"timeline","members":[
                {"kind":"feature","value":feature_id(1)}, {"kind":"feature","value":feature_id(2)}]}}],
            "features":[{"id":feature_id(1),"definition":{"operation":{"kind":"sketch","value":sketch_id(1)}}},
                {"id":feature_id(2),"definition":{"operation":{"kind":"extrude","value":{}}}}],
            "sketches":[sketch],"sketch_entities":entities});
        let mut plan = Plan::new(&d).unwrap();
        let plane = json!({"kind":"plane","origin":{"x":0,"y":0,"z":7},
            "normal":{"x":0,"y":0,"z":1},"u_axis":{"x":1,"y":0,"z":0}});
        plan.input_topologies = vec![json!({"id":"input","input_of":feature_id(2),
            "faces":["test:brep:face#1"],
            "face_geometry":[{"face":"test:brep:face#1","surface":plane}]})];
        let faces = json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[{
            "target":{"kind":"native","value":{}},
            "native":{"codec":"f3d","value":{"kind":"integers","value":[3]}},
            "witness":{"curves":[],"surface":plane},
            "resolved":[{"kind":"face","value":"test:brep:face#1"}]}]}});
        let sketches = Sketches::new(&d);
        let binder = Binder::new(&d);
        let output = json!({"body":{"kind":"solid"},"boolean":{"kind":"new_body"}});
        let span = json!({"kind":"between","start":{"kind":"at_origin"},
            "end":{"kind":"amount","value":{"kind":"literal","value":3.0}}});

        let mut operation = json!({"profile":faces,"direction":{"kind":"profile_normal"},
            "span":span,"output":output});
        let (row, _) = extrude(&operation, &feature_id(2), &plan, &sketches, &binder).unwrap();
        assert_eq!(row["value"]["profile"]["value"]["kind"], "historical");
        operation.as_object_mut().unwrap().remove("direction");
        assert!(
            extrude(&operation, &feature_id(2), &plan, &sketches, &binder)
                .unwrap_err()
                .contains("no extrusion direction")
        );

        let operation = json!({"profile":faces,"output":output});
        let (row, _) = revolve(&operation, &feature_id(2), &plan, &sketches, &binder).unwrap();
        assert_eq!(
            row["value"]["construction"]["value"]["profile"]["kind"],
            "historical"
        );

        let mut section = faces.clone();
        section["kind"] = json!("profile");
        let operation = json!({"section":section,"path":super::super::tests::whole_sketch(1),
            "controls":{},"guides":[],"limits":{},"output":output,
            "native_options":{},"source_settings":{}});
        let (row, _) = crate::design_history::sweep::project(
            &operation,
            &feature_id(2),
            &plan,
            &sketches,
            &binder,
        )
        .unwrap();
        assert_eq!(
            row["value"]["shape"]["section"]["value"]["value"]["kind"],
            "historical"
        );

        // A face the input states as curved is no profile.
        plan.input_topologies[0]["face_geometry"][0]["surface"] = json!({"kind":"sphere"});
        let mut unwitnessed = faces.clone();
        unwitnessed["picks"]["value"][0]
            .as_object_mut()
            .unwrap()
            .remove("witness");
        assert!(
            swept_profile(Some(&unwitnessed), &feature_id(2), &plan, &sketches, true)
                .unwrap_err()
                .contains("not planar")
        );
    }
}

#[cfg(test)]
mod native_profile_tests {
    use super::*;
    #[test]
    fn historical_profile_native_record_keeps_the_complete_operand() {
        let original = json!({"kind":"historical_faces","value":{
            "state":"synthetic:model:state#input",
            "faces":["synthetic:model:face#top"],"native":["synthetic cap"]}});
        let mut selection = json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[{
            "target":{"kind":"native","value":{"codec":"synthetic","value":{
                "kind":"text","value":original.to_string()}}}}]}});
        assert_eq!(native_profile(&selection), Some(original.clone()));
        selection["at"]["kind"] = json!("output");
        assert!(native_profile(&selection).is_none());
        // The design wire states the source's name beside the target.
        let beside = json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[{
            "target":{"kind":"native","value":{}},
            "native":{"codec":"synthetic","value":{"kind":"text","value":original.to_string()}}}]}});
        assert_eq!(native_profile(&beside), Some(original));
    }

    #[test]
    fn native_profiles_remain_refusal_operands_without_accepting_contexts() {
        let mut selection = json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[{
            "target":{"kind":"native","value":{"codec":"test","value":{"kind":"text","value":"synthetic:profile#1"}}}
        }]}});
        assert_eq!(
            native_profile(&selection).unwrap(),
            json!({"kind":"native","value":"synthetic:profile#1"})
        );
        selection["picks"]["value"][0]["instance"] = json!("unresolved");
        assert!(native_profile(&selection).is_none());
    }
}

#[cfg(test)]
mod sheet_output_tests {
    use serde_json::json;

    #[test]
    fn a_surface_that_names_every_input_body_keeps_its_target_list_and_is_refused() {
        let design = json!({"scopes":[{"definition":"part","roots":["root"]}],
            "containers":[{"kind":"ordered","value":{"id":"root","kind":"timeline","members":[]}}]});
        let mut plan = super::Plan::new(&design).unwrap();
        plan.input_topologies
            .push(json!({"input_of":"consumer","bodies":["body-a"]}));
        plan.input_index.take();
        let mut operation = json!({"output":{"body":{"kind":"solid"},"boolean":{"kind":"apply",
            "op":{"kind":"join"},"targets":{"kind":"selected","at":{"kind":"input"},
                "picks":{"kind":"named","value":[{"target":{"kind":"body","value":"body-a"},
                    "resolved":[{"kind":"body","value":"body-a"}]}]}}}}});
        let whole = super::every_body_operation(&operation, "consumer", &plan).unwrap();
        assert_eq!(whole.pointer("/output/boolean/targets"), None);
        operation["output"]["body"] = json!({"kind":"sheet"});
        assert_eq!(
            super::every_body_operation(&operation, "consumer", &plan).unwrap_err(),
            super::SURFACE_TARGETS
        );
    }

    #[test]
    fn typed_sheet_output_projects_as_a_surface() {
        assert_eq!(
            super::solid(&serde_json::json!({"body":{"kind":"sheet"}})),
            Ok(Some(false))
        );
    }
}

#[cfg(test)]
mod boolean_target_tests {
    use super::*;

    fn target_design() -> Value {
        json!({"scopes":[{"definition":"part","roots":["root"]}],
            "containers":[{"kind":"ordered","value":{"id":"root","kind":"timeline","members":[]}}]})
    }

    fn revolve_op(output: &Value, plan: &Plan) -> Result<Value, String> {
        let design = json!({});
        let (row, _) = revolve(
            &json!({"output":output}),
            "consumer",
            plan,
            &Sketches::new(&design),
            &Binder::new(&design),
        )?;
        Ok(row["value"]["op"].clone())
    }

    #[test]
    fn revolves_share_the_extrude_proof_for_unread_and_complete_named_targets() {
        let design = target_design();
        let mut plan = Plan::new(&design).unwrap();
        for op in ["join", "cut", "intersect"] {
            let mut output = json!({"body":{"kind":"solid"},"boolean":{"kind":"apply",
                "op":{"kind":op},"targets":{"kind":"selected","at":{"kind":"input"},"picks":{"kind":"unread"}}}});
            plan.input_topologies =
                vec![json!({"input_of":"consumer","bodies":["test:geometry:body#1"]})];
            assert_eq!(revolve_op(&output, &plan).unwrap(), op);
            assert_eq!(extrude_op(&output, "consumer", &plan).unwrap(), op);
            let mut surface = output.clone();
            surface["body"] = json!({"kind":"sheet"});
            assert!(revolve_op(&surface, &plan).is_err());
            for count in [1, 2] {
                let bodies: Vec<_> = (1..=count)
                    .map(|i| format!("test:geometry:body#{i}"))
                    .collect();
                let picks: Vec<_> = bodies
                    .iter()
                    .map(|id| {
                        json!({
                    "target":{"kind":"feature_result","value":"test:design:feature#producer"},
                    "resolved":[{"kind":"body","value":id}]})
                    })
                    .collect();
                plan.input_topologies = vec![json!({"input_of":"consumer","bodies":bodies})];
                output["boolean"]["targets"]["picks"] = json!({"kind":"named","value":picks});
                assert_eq!(revolve_op(&output, &plan).unwrap(), op);
                assert_eq!(extrude_op(&output, "consumer", &plan).unwrap(), op);
            }
            output["boolean"]["targets"]["picks"]["value"]
                .as_array_mut()
                .unwrap()
                .pop();
            // A smaller list stays a list of the feature's own input state.
            assert_eq!(revolve_op(&output, &plan).unwrap(), op);
            assert_eq!(
                boolean_subset(&output, "consumer", &plan).unwrap().unwrap()["value"]["bodies"],
                json!(["test:geometry:body#1"])
            );
        }
    }

    #[test]
    fn a_revolve_row_carries_only_the_body_that_the_stored_state_proves() {
        let design = target_design();
        let mut plan = Plan::new(&design).unwrap();
        let empty = json!({});
        let row = |targets: Option<Value>, plan: &Plan| {
            let mut output = json!({"body":{"kind":"solid"},
                "boolean":{"kind":"apply","op":{"kind":"cut"}}});
            if let Some(targets) = targets {
                output["boolean"]["targets"] = targets;
            }
            let (row, _) = revolve(
                &json!({"output":output}),
                "consumer",
                plan,
                &Sketches::new(&empty),
                &Binder::new(&empty),
            )
            .unwrap();
            row["value"].clone()
        };
        plan.input_topologies =
            vec![json!({"input_of":"consumer","bodies":["test:geometry:body#1"]})];
        let unread = json!({"kind":"selected","at":{"kind":"input"},"picks":{"kind":"unread"}});
        assert_eq!(
            row(Some(unread), &plan)["proven_target"],
            "test:geometry:body#1"
        );
        // A named list and an absent one are decided in another way, so their rows don't change.
        let named = json!({"kind":"selected","at":{"kind":"input"},"picks":{"kind":"named","value":[
            {"target":{"kind":"feature_result","value":"test:design:feature#producer"},
             "resolved":[{"kind":"body","value":"test:geometry:body#1"}]}]}});
        assert!(row(Some(named), &plan).get("proven_target").is_none());
        assert!(row(None, &plan).get("proven_target").is_none());
    }

    #[test]
    fn revolves_keep_unproven_unread_targets_refused_with_the_same_reason() {
        let design = target_design();
        let mut plan = Plan::new(&design).unwrap();
        let targets = json!({"kind":"selected","at":{"kind":"input"},"picks":{"kind":"unread"}});
        for op in ["join", "cut", "intersect"] {
            let mut output = json!({"body":{"kind":"solid"},"boolean":{"kind":"apply",
                "op":{"kind":op},"targets":targets}});
            plan.input_topologies = vec![json!({"input_of":"consumer","bodies":["a"]})];
            assert_eq!(revolve_op(&output, &plan).unwrap(), op);
            let refusal = required_op(&output).unwrap_err();
            for inputs in [
                vec![],
                vec![json!({"input_of":"consumer","bodies":[]})],
                vec![json!({"input_of":"consumer","bodies":["a","b"]})],
                vec![json!({"input_of":"consumer","bodies":["a"]}); 2],
                vec![json!({"input_of":"other","bodies":["a"]})],
            ] {
                plan.input_topologies = inputs;
                assert_eq!(revolve_op(&output, &plan).unwrap_err(), refusal);
            }
            plan.input_topologies = vec![json!({"input_of":"consumer","bodies":["a"]})];
            for at in ["pinned", "current", "native"] {
                output["boolean"]["targets"]["at"] = json!({"kind":at});
                assert_eq!(revolve_op(&output, &plan).unwrap_err(), refusal);
            }
            output["boolean"]["targets"] = targets.clone();
            output["boolean"]["targets"]["native"] = json!({});
            assert_eq!(revolve_op(&output, &plan).unwrap_err(), refusal);
        }
    }

    #[test]
    fn revolve_loft_and_sweep_readers_read_named_targets_against_the_input_bodies() {
        use super::super::tests::{feature_id, sketch_id, square_sketch, whole_sketch};
        let mut section = whole_sketch(1);
        section["kind"] = json!("profile");
        let mut second = whole_sketch(2);
        second["kind"] = json!("profile");
        let output = json!({"body":{"kind":"solid"},"boolean":{"kind":"apply","op":{"kind":"cut"},
            "targets":{"kind":"selected","at":{"kind":"input"},"picks":{"kind":"named","value":[{
                "target":{"kind":"feature_result","value":feature_id(1)},
                "native":{"codec":"f3d","value":{"kind":"integers","value":[1]}},
                "resolved":[{"kind":"body","value":"test:geometry:body#1"}]}]}}}});
        let operations = [
            (
                "revolve",
                "/value/op",
                json!({"profile":whole_sketch(1),"output":output,
                    "axis":{"inputs":[],"after":[],"resolved_in":{},"resolved":{
                        "origin":{"x":0.0,"y":0.0,"z":0.0},"direction":{"x":0.0,"y":1.0,"z":0.0}}}}),
            ),
            (
                "loft",
                "/value/op",
                json!({"sections":[{"form":section},{"form":second}],"cross":[],"guides":[],
                    "shape":{},"output":output,"native_options":{},"source_settings":{}}),
            ),
            (
                "sweep",
                "/value/shape/op",
                json!({"section":section,"path":whole_sketch(2),"controls":{},"guides":[],
                    "limits":{},"output":output,"native_options":{},"source_settings":{}}),
            ),
        ];
        let (first, mut entities) = square_sketch(1, 1);
        let (other, more) = square_sketch(2, 2);
        entities.extend(more);
        for (family, op, operation) in &operations {
            let design = json!({"scopes":[{"definition":"part","roots":["root"]}],
                "containers":[{"kind":"ordered","value":{"id":"root","kind":"timeline","members":[
                    {"kind":"feature","value":feature_id(1)},{"kind":"feature","value":feature_id(2)},
                    {"kind":"feature","value":feature_id(3)}]}}],
                "features":[
                    {"id":feature_id(1),"definition":{"operation":{"kind":"sketch","value":sketch_id(1)}}},
                    {"id":feature_id(2),"definition":{"operation":{"kind":"sketch","value":sketch_id(2)}}},
                    {"id":feature_id(3),"definition":{"operation":{"kind":family,"value":operation}}}],
                "sketches":[first,other],"sketch_entities":entities});
            for (bodies, complete) in [
                (json!(["test:geometry:body#1"]), true),
                (
                    json!(["test:geometry:body#1", "test:geometry:body#2"]),
                    false,
                ),
            ] {
                let mut plan = Plan::new(&design).unwrap();
                plan.input_topologies =
                    vec![json!({"id":"input","input_of":feature_id(3),"bodies":bodies})];
                let sketches = Sketches::new(&design);
                let none = Value::Null;
                let binder = Binder::new(&none);
                let feature = feature_id(3);
                let result = match *family {
                    "revolve" => revolve(operation, &feature, &plan, &sketches, &binder),
                    "loft" => {
                        super::super::loft::project(operation, &feature, &plan, &sketches, &binder)
                    }
                    _ => {
                        super::super::sweep::project(operation, &feature, &plan, &sketches, &binder)
                    }
                };
                // A loft row has no target list, so it takes every input body or none.
                if !complete && *family == "loft" {
                    let reason = result.unwrap_err();
                    assert!(reason.contains("only some"), "{family}: {reason}");
                } else {
                    let (row, _) = result.unwrap_or_else(|reason| panic!("{family}: {reason}"));
                    assert_eq!(row.pointer(op), Some(&json!("cut")), "{family}: {row}");
                    assert_eq!(
                        row.pointer("/value/targets").is_none(),
                        complete,
                        "{family}: {row}"
                    );
                }
            }
        }
    }

    #[test]
    fn all_targets_apply_to_one_or_two_input_bodies() {
        let design = json!({"scopes":[{"definition":"part","roots":["root"]}],
            "containers":[{"kind":"ordered","value":{"id":"root","kind":"timeline","members":[]}}]});
        let mut plan = Plan::new(&design).unwrap();
        for bodies in [json!(["body-a"]), json!(["body-a", "body-b"])] {
            plan.input_topologies = vec![json!({"input_of":"consumer","bodies":bodies})];
            for op in ["join", "cut", "intersect"] {
                let output = json!({"boolean":{"kind":"apply",
                    "op":{"kind":op},"targets":{"kind":"all"}}});
                assert_eq!(extrude_op(&output, "consumer", &plan).unwrap(), op);
                assert_eq!(required_op(&output).unwrap(), op);
            }
        }
    }

    #[test]
    fn unsupported_boolean_target_form_keeps_named_refusal() {
        let output = json!({"boolean":{"kind":"apply","op":{"kind":"cut"},
            "targets":{"kind":"native","value":"synthetic"}}});
        assert_eq!(
            required_op(&output).unwrap_err(),
            "its named Boolean targets are not supported yet for this operation"
        );
    }

    #[test]
    fn an_unread_join_is_settled_only_when_it_makes_the_first_body() {
        let plan = |earlier: &str| {
            Plan::new(Box::leak(Box::new(
                json!({"scopes":[{"definition":"part","roots":["root"]}],
                "containers":[{"kind":"ordered","value":{"id":"root","kind":"timeline","members":[
                    {"kind":"feature","value":"earlier"},{"kind":"feature","value":"consumer"}]}}],
                "features":[{"id":"earlier","definition":{"operation":{"kind":earlier}}},
                    {"id":"consumer","definition":{"operation":{"kind":"revolve"}}}]}),
            )))
            .unwrap()
        };
        let output = |body: Value, op: &str| {
            let mut output = json!({"boolean":{"kind":"apply","op":{"kind":op},
                "targets":{"kind":"selected","at":{"kind":"input"},"picks":{"kind":"unread"}}}});
            if !body.is_null() {
                output["body"] = body;
            }
            output
        };
        let join = output(json!({"kind":"solid"}), "join");
        assert_eq!(
            first_body_output(&join, "consumer", &plan("datum"))["boolean"],
            json!({"kind":"new_body"})
        );
        // A body may exist, or the output does not state enough: the output stays as stated.
        assert_eq!(first_body_output(&join, "consumer", &plan("extrude")), join);
        for kept in [
            output(Value::Null, "join"),
            output(json!({"kind":"solid"}), "cut"),
        ] {
            assert_eq!(first_body_output(&kept, "consumer", &plan("datum")), kept);
        }
    }

    #[test]
    fn a_join_that_merged_nothing_makes_a_new_body() {
        let design = json!({"scopes":[{"definition":"part","roots":["root"]}],
            "containers":[{"kind":"ordered","value":{"id":"root","kind":"timeline","members":[]}}]});
        let mut plan = Plan::new(&design).unwrap();
        plan.input_topologies
            .push(json!({"input_of":"consumer","bodies":["body-a"]}));
        plan.input_index.take();
        let output = |op: &str, targets: Value| {
            json!({"body":{"kind":"solid"},"boolean":{"kind":"apply",
                "op":{"kind":op},"targets":targets}})
        };
        let unread = json!({"kind":"selected","at":{"kind":"input"},"picks":{"kind":"unread"}});
        let joins = [
            output("join", json!({"kind":"all"})),
            output("join", unread),
        ];
        for join in &joins {
            assert!(!stays_apart(join, "consumer", &plan));
            assert_eq!(extrude_op(join, "consumer", &plan), Ok("join"));
        }
        plan.separate_joins.insert("consumer".to_owned());
        for join in &joins {
            assert!(stays_apart(join, "consumer", &plan));
            assert_eq!(first_body_output(join, "consumer", &plan), new_solid());
        }
        // The states say nothing about a cut.
        assert!(!stays_apart(
            &output("cut", json!({"kind":"all"})),
            "consumer",
            &plan
        ));
    }

    #[test]
    fn unread_join_has_one_target_only_with_one_proven_input_body() {
        let design = json!({"scopes":[{"definition":"part","roots":["root"]}],
            "containers":[{"kind":"ordered","value":{"id":"root","kind":"timeline","members":[]}}]});
        let mut plan = Plan::new(&design).unwrap();
        let output = json!({"body":{"kind":"solid"},"boolean":{"kind":"apply",
            "op":{"kind":"join"},"targets":{"kind":"selected","at":{"kind":"input"},"picks":{"kind":"unread"}}}});
        plan.input_topologies
            .push(json!({"input_of":"consumer","bodies":["body-a"]}));
        plan.input_index.take();
        assert_eq!(extrude_op(&output, "consumer", &plan).unwrap(), "join");
        plan.input_topologies[0]["bodies"] = json!(["body-a", "body-b"]);
        plan.input_index.take();
        assert!(extrude_op(&output, "consumer", &plan).is_err());
        // A state that leaves its bodies out proves no single target.
        plan.input_topologies[0]["bodies"] = json!([super::super::states::OMITTED_BODIES]);
        plan.input_index.take();
        assert!(extrude_op(&output, "consumer", &plan).is_err());
        plan.input_topologies[0]["bodies"] = json!(["body-a"]);
        plan.input_topologies.push(plan.input_topologies[0].clone());
        plan.input_index.take();
        assert!(extrude_op(&output, "consumer", &plan).is_err());
    }

    #[test]
    fn explicit_targets_preserve_a_strict_input_body_subset() {
        let design = json!({"scopes":[{"definition":"part","roots":["root"]}],
            "containers":[{"kind":"ordered","value":{"id":"root","kind":"timeline","members":[]}}]});
        let mut plan = Plan::new(&design).unwrap();
        let output = json!({"body":{"kind":"solid"},"boolean":{"kind":"apply",
            "op":{"kind":"cut"},"targets":{"kind":"selected","at":{"kind":"input"},
            "picks":{"kind":"named","value":[{"target":{"kind":"feature_result","value":"test:design:feature#producer"},"resolved":[{"kind":"body","value":"test:geometry:body#1"}]}]}}}});
        assert!(extrude_op(&output, "consumer", &plan)
            .unwrap_err()
            .contains("missing"));
        plan.input_topologies
            .push(json!({"id":"input","input_of":"consumer",
            "bodies":["test:geometry:body#1"]}));
        assert_eq!(extrude_op(&output, "consumer", &plan).unwrap(), "cut");
        // Two picks of one input solid are one Boolean participant, in a cut and a join.
        for op in ["cut", "join"] {
            let mut repeated = output.clone();
            repeated["boolean"]["op"]["kind"] = json!(op);
            let mut pick = repeated["boolean"]["targets"]["picks"]["value"][0].clone();
            pick["target"]["value"] = json!("test:design:feature#other");
            if let Some(picks) = repeated["boolean"]["targets"]["picks"]["value"].as_array_mut() {
                picks.push(pick);
            }
            assert_eq!(extrude_op(&repeated, "consumer", &plan).unwrap(), op);
        }
        plan.input_topologies[0]["bodies"] =
            json!(["test:geometry:body#1", "test:geometry:body#2"]);
        assert_eq!(extrude_op(&output, "consumer", &plan).unwrap(), "cut");
        assert_eq!(
            boolean_subset(&output, "consumer", &plan).unwrap().unwrap()["value"]["bodies"],
            json!(["test:geometry:body#1"])
        );
        for op in ["join", "cut", "intersect"] {
            let mut output = output.clone();
            output["boolean"]["op"]["kind"] = json!(op);
            assert_eq!(named_boolean_op(&output, "consumer", &plan).unwrap(), op);
            assert_eq!(extrude_op(&output, "consumer", &plan).unwrap(), op);
        }
        let mut duplicate = plan.input_topologies[0].clone();
        duplicate["bodies"] = json!(["test:geometry:body#1", "test:geometry:body#1"]);
        let original = std::mem::replace(&mut plan.input_topologies[0], duplicate);
        assert!(boolean_subset(&output, "consumer", &plan)
            .unwrap_err()
            .contains("repeats"));
        plan.input_topologies[0] = original;
        plan.input_topologies[0]["bodies"] = json!(["test:geometry:body#2"]);
        assert!(extrude_op(&output, "consumer", &plan).is_err());
        plan.input_topologies[0]["bodies"] = json!(["test:geometry:body#1"]);
        plan.input_topologies.push(plan.input_topologies[0].clone());
        assert!(extrude_op(&output, "consumer", &plan)
            .unwrap_err()
            .contains("ambiguous"));
    }

    #[test]
    fn a_revolve_takes_the_changed_body_and_a_coil_refuses_it() {
        let design = json!({"scopes":[{"definition":"part","roots":["root"]}],
            "containers":[{"kind":"ordered","value":{"id":"root","kind":"timeline","members":[]}}]});
        let mut plan = Plan::new(&design).unwrap();
        plan.positions = [("maker".to_owned(), 0), ("consumer".to_owned(), 1)].into();
        plan.target_producers
            .insert("maker".into(), vec!["a".into(), "b".into()]);
        plan.input_topologies =
            vec![json!({"id":"input","input_of":"consumer","bodies":["a","b"]})];
        plan.step_changes
            .insert("consumer".into(), Ok(vec!["b".into()]));
        let output = json!({"body":{"kind":"solid"},"boolean":{"kind":"apply",
            "op":{"kind":"cut"},"targets":{"kind":"selected","at":{"kind":"input"},
            "picks":{"kind":"named","value":[{"target":{"kind":"feature_result","value":"maker"}}]}}}});
        assert_eq!(named_boolean_op(&output, "consumer", &plan).unwrap(), "cut");
        assert_eq!(
            boolean_subset(&output, "consumer", &plan).unwrap().unwrap(),
            json!({"kind":"historical","value":{"state":"input","bodies":["b"]}})
        );
        let error = coil_op(&output, "consumer", &plan).unwrap_err();
        assert!(error.contains("only some input bodies"), "{error}");
    }

    #[test]
    fn a_revolve_stored_as_a_join_with_no_body_before_it_makes_the_first_one() {
        let operation = json!({"output":{"body":{"kind":"solid"},"boolean":{"kind":"apply",
            "op":{"kind":"join"},"targets":{"kind":"selected","at":{"kind":"input"},
            "picks":{"kind":"unread"}}}}});
        let design = json!({"scopes":[{"definition":"part","roots":["root"]}],
            "containers":[{"kind":"ordered","value":{"id":"root","kind":"timeline","members":[
                {"kind":"feature","value":"consumer"}]}}],
            "features":[{"id":"consumer",
                "definition":{"operation":{"kind":"revolve","value":operation}}}]});
        let (row, _) = revolve(
            &operation,
            "consumer",
            &Plan::new(&design).unwrap(),
            &Sketches::new(&design),
            &Binder::new(&Value::Null),
        )
        .unwrap();
        assert_eq!(row["value"]["op"], "new_body");
    }

    #[test]
    fn only_unproven_picks_by_producer_are_left_to_the_writer() {
        let design = json!({"scopes":[{"definition":"part","roots":["root"]}],
            "containers":[{"kind":"ordered","value":{"id":"root","kind":"timeline","members":[]}}]});
        let mut plan = Plan::new(&design).unwrap();
        plan.input_topologies
            .push(json!({"id":"input","input_of":"consumer",
            "bodies":["test:geometry:body#1","test:geometry:body#2"]}));
        let output = |pick: Value| {
            json!({"body":{"kind":"solid"},"boolean":{"kind":"apply",
            "op":{"kind":"cut"},"targets":{"kind":"selected","at":{"kind":"input"},
            "picks":{"kind":"named","value":[pick]}}}})
        };
        let producer = json!({"kind":"feature_result","value":"test:design:feature#producer"});
        let left =
            without_writer_targets(&output(json!({"target":producer})), "consumer", &plan).unwrap();
        assert_eq!(left["boolean"].get("targets"), None);
        assert_eq!(extrude_op(&left, "consumer", &plan).unwrap(), "cut");
        for pick in [
            json!({"target":{"kind":"native","value":{}}}),
            json!({"target":producer,"context":{}}),
            json!({"target":producer,"resolved":[{"kind":"body","value":"test:geometry:body#1"}]}),
        ] {
            assert_eq!(
                without_writer_targets(&output(pick), "consumer", &plan),
                None
            );
        }
        plan.input_topologies.clear();
        assert!(
            without_writer_targets(&output(json!({"target":producer})), "consumer", &plan)
                .is_some()
        );
    }

    #[test]
    fn a_producer_pick_the_stored_states_refute_is_not_left_to_the_writer() {
        let design = json!({"scopes":[{"definition":"part","roots":["root"]}],
            "containers":[{"kind":"ordered","value":{"id":"root","kind":"timeline","members":[]}}]});
        let mut plan = Plan::new(&design).unwrap();
        plan.positions = [("maker", 0), ("consumer", 1)]
            .map(|(id, at)| (id.to_owned(), at))
            .into();
        let output = json!({"body":{"kind":"solid"},"boolean":{"kind":"apply",
            "op":{"kind":"cut"},"targets":{"kind":"selected","at":{"kind":"input"},
            "picks":{"kind":"named","value":[{"target":{"kind":"feature_result","value":"maker"}}]}}}});
        let refused = |plan: &Plan, reason: &str| {
            assert_eq!(without_writer_targets(&output, "consumer", plan), None);
            let error = extrude_op(&output, "consumer", plan).unwrap_err();
            assert!(error.contains(reason), "{error}");
        };

        plan.input_topologies =
            vec![json!({"id":"input","input_of":"consumer","bodies":["other","third"]})];
        plan.target_producers
            .insert("maker".into(), vec!["body".into()]);
        refused(&plan, "consumed");

        plan.input_topologies[0]["bodies"] = json!(["body", "second", "other"]);
        let made = vec!["body".to_owned(), "second".to_owned()];
        plan.target_producers.insert("maker".into(), made.clone());
        plan.target_windows.insert(
            "maker".into(),
            crate::design_history::states::BodyWindow {
                bodies: made,
                stored_after: "maker".into(),
            },
        );
        refused(&plan, "only some input bodies");
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod feature_profile_tests {
    use super::*;
    #[test]
    fn annotated_feature_profiles_keep_the_producer_and_dependency() {
        let source = json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[{
            "target":{"kind":"feature_result","value":"test:design:feature#producer"},
            "native":{"codec":"f3d","integers":[17]},
            "witness":{"curve":{"kind":"line"}}}]}});
        assert_eq!(
            feature_profile(&source),
            Some("test:design:feature#producer")
        );
        let design = json!({"scopes":[{"definition":"part","roots":["root"]}],
            "containers":[{"kind":"ordered","value":{"id":"root","kind":"timeline","members":[]}}]});
        let plan = Plan::new(&design).unwrap();
        let (profile, dependencies) = swept_profile(
            Some(&source),
            "test:design:feature#consumer",
            &plan,
            &Sketches::new(&design),
            false,
        )
        .unwrap();
        assert_eq!(
            profile,
            json!({"kind":"feature","value":"test:design:feature#producer"})
        );
        assert_eq!(dependencies, vec!["test:design:feature#producer"]);
        for field in ["context", "domain", "resolved", "unknown"] {
            let mut selection = source.clone();
            selection["picks"]["value"][0][field] = json!({});
            assert_eq!(feature_profile(&selection), None, "{field}");
        }
    }

    #[test]
    fn bare_feature_results_keep_identity_and_contextual_picks_do_not_collapse() {
        let source = json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[{
            "target":{"kind":"feature_result","value":"test:design:feature#1"}}]}});
        assert_eq!(feature_profile(&source), Some("test:design:feature#1"));
        for case in ["state", "resolved", "instance", "native", "several"] {
            let mut pick = source.clone();
            match case {
                "state" => pick["at"] = json!({"kind":"current"}),
                "resolved" => pick["picks"]["value"][0]["resolved"] = json!([]),
                "instance" => pick["picks"]["value"][0]["instance"] = json!({}),
                "native" => pick["native"] = json!({}),
                _ => {
                    let second = pick["picks"]["value"][0].clone();
                    pick["picks"]["value"].as_array_mut().unwrap().push(second);
                }
            }
            assert_eq!(feature_profile(&pick), None, "{case}");
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod annotated_profile_pick_tests {
    use super::super::tests::{feature_id, sketch_id, square_sketch};
    use super::*;

    #[test]
    fn labels_and_witnesses_keep_the_profile_and_qualifiers_still_refuse() {
        let (mut sketch, entities) = square_sketch(1, 1);
        let boundary: Vec<_> = entities.iter().map(|e| json!({"entity":e["id"]})).collect();
        sketch["loops"] = json!([{"kind":"boundary","value":boundary}]);
        let design = json!({"scopes":[{"definition":"part","roots":["root"]}],
            "containers":[{"kind":"ordered","value":{"id":"root","kind":"timeline","members":[
                {"kind":"feature","value":feature_id(1)},{"kind":"feature","value":feature_id(2)}]}}],
            "features":[{"id":feature_id(1),"definition":{"operation":{"kind":"sketch","value":sketch_id(1)}}},
                {"id":feature_id(2),"definition":{"operation":{"kind":"revolve","value":{}}}}],
            "sketches":[sketch],"sketch_entities":entities});
        let plan = Plan::new(&design).unwrap();
        let sketches = Sketches::new(&design);
        let read = |pick: &Value| {
            let selection = json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[pick]}});
            profile(Some(&selection), &feature_id(2), &plan, &sketches)
                .map(|(sketch, carrier)| (sketch.to_owned(), carrier.to_owned()))
        };
        for target in [
            json!({"kind":"sketch","value":sketch_id(1)}),
            json!({"kind":"sketch_entity","value":entities[0]["id"]}),
            json!({"kind":"sketch_region","value":{"sketch":sketch_id(1),
                "region":{"outer":boundary,"holes":[]}}}),
            json!({"kind":"sketch_loop_region","value":{"sketch":sketch_id(1),"outer":0,"holes":[]}}),
        ] {
            let expected = (sketch_id(1), feature_id(1));
            assert_eq!(read(&json!({"target":target})).unwrap(), expected);
            for label in [
                json!({"kind":"text","value":"source name"}),
                json!({"kind":"integers","value":[42]}),
                json!({"kind":"bytes","value":"AQI="}),
            ] {
                let pick = json!({"target":target,"native":{"codec":"f3d","value":label},
                    "witness":{"point":{"x":1.0,"y":2.0,"z":0.0},"curves":[]}});
                assert_eq!(read(&pick).unwrap(), expected);
                for field in ["context", "domain", "resolution", "orientation"] {
                    let mut qualified = pick.clone();
                    qualified[field] = json!({"kind":"unresolved"});
                    assert_eq!(
                        read(&qualified).unwrap_err(),
                        "its profile picks are not boundaries of one sketch",
                        "{field}"
                    );
                }
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod revolve_axis_boundary_tests {
    use super::super::tests::{feature_id, sketch_id, square_sketch};
    use super::*;

    #[test]
    fn closed_half_profile_keeps_axis_edge_and_separate_centerline_stays_construction() {
        for separate in [false, true] {
            let (sketch, mut entities) = square_sketch(1, 1);
            for entity in &mut entities {
                entity["construction"] = json!(false);
            }
            let boundary: Vec<_> = entities.iter().map(|e| json!({"entity":e["id"]})).collect();
            let axis_id = if separate {
                let mut axis = entities[3].clone();
                axis["id"] = json!("test:design:sketch-entity#centerline");
                axis["construction"] = json!(true);
                // A separate centerline outside the closed rectangle.
                axis["definition"]["value"]["value"]["start"]["u"] = json!(-2.0);
                axis["definition"]["value"]["value"]["end"]["u"] = json!(-2.0);
                let id = axis["id"].clone();
                entities.push(axis);
                id
            } else {
                entities[3]["id"].clone()
            };
            let profile = json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[
                {"target":{"kind":"sketch_region","value":{"sketch":sketch_id(1),"region":{"outer":boundary,"holes":[]}}}}]}});
            let axis_selection = json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[{"target":{"kind":"sketch_entity","value":axis_id}}]}});
            let operation = json!({"profile":profile,"axis":{"resolved":{"origin":{"x":if separate {-2.0} else {0.0},"y":0.0,"z":0.0},"direction":{"x":0.0,"y":1.0,"z":0.0}},
                "inputs":[{"role":{"subject":"whole","relation":{"kind":"coincident"}},"reference":{"kind":"picks","value":axis_selection}}]},
                "output":{"body":{"kind":"solid"},"boolean":{"kind":"new_body"}}});
            let design = json!({"scopes":[{"definition":"part","roots":["root"]}],
                "containers":[{"kind":"ordered","value":{"id":"root","kind":"timeline","members":[
                    {"kind":"feature","value":feature_id(1)},{"kind":"feature","value":feature_id(2)}]}}],
                "features":[{"id":feature_id(1),"definition":{"operation":{"kind":"sketch","value":sketch_id(1)}}},
                    {"id":feature_id(2),"definition":{"operation":{"kind":"revolve","value":operation}}}],
                "sketches":[sketch],"sketch_entities":entities});
            let plan = Plan::new(&design).unwrap();
            let sketches = Sketches::new(&design);
            let (row, dependencies) = revolve(
                &operation,
                &feature_id(2),
                &plan,
                &sketches,
                &Binder::new(&Value::Null),
            )
            .unwrap();
            for native in [false, true] {
                for sense in [-1.0, 1.0] {
                    let mut labeled = operation.clone();
                    if native {
                        labeled["axis"]["inputs"][0]["reference"]["value"]["picks"]["value"][0]
                            ["native"] =
                            json!({"codec":"f3d","value":{"kind":"integers","value":[42]}});
                    }
                    labeled["axis"]["resolved"]["direction"]["y"] = json!(sense);
                    let result = revolve(
                        &labeled,
                        &feature_id(2),
                        &plan,
                        &sketches,
                        &Binder::new(&Value::Null),
                    )
                    .unwrap()
                    .0;
                    assert_eq!(
                        result["value"]["construction"]["value"]["axis"]["direction"]["y"],
                        sense
                    );
                    labeled["axis"]["resolved"]["origin"]["x"] = json!(8.0);
                    // A pick with its own native name is checked as the pick is read; a bare
                    // one is checked against the line itself.
                    assert_eq!(
                        revolve(
                            &labeled,
                            &feature_id(2),
                            &plan,
                            &sketches,
                            &Binder::new(&Value::Null)
                        )
                        .unwrap_err(),
                        if native {
                            "its revolve axis sketch reference is not projected: the sketch curve it names does not lie on the axis it states"
                        } else {
                            "its resolved revolve axis contradicts the picked straight line"
                        }
                    );
                }
            }
            let mut other = design.clone();
            let (other_sketch, mut other_entities) = square_sketch(2, 3);
            for e in &mut other_entities {
                e["construction"] = json!(false);
            }
            other["sketches"].as_array_mut().unwrap().push(other_sketch);
            other["sketch_entities"]
                .as_array_mut()
                .unwrap()
                .extend(other_entities.clone());
            other["features"].as_array_mut().unwrap().insert(1, json!({"id":feature_id(3),"definition":{"operation":{"kind":"sketch","value":sketch_id(2)}}}));
            other["containers"][0]["value"]["members"]
                .as_array_mut()
                .unwrap()
                .insert(1, json!({"kind":"feature","value":feature_id(3)}));
            let mut other_operation = operation.clone();
            other_operation["axis"]["inputs"][0]["reference"]["value"]["picks"]["value"][0]
                ["target"]["value"] = other_entities[3]["id"].clone();
            other_operation["axis"]["resolved"]["origin"]["x"] = json!(0.0);
            let (other_row, other_dependencies) = revolve(
                &other_operation,
                &feature_id(2),
                &Plan::new(&other).unwrap(),
                &Sketches::new(&other),
                &Binder::new(&Value::Null),
            )
            .unwrap();
            assert_eq!(
                other_row["value"]["construction"]["value"]["axis"]["reference"]["value"],
                json!({"sketch":sketch_id(2),"curves":[other_entities[3]["id"]]})
            );
            assert_eq!(other_dependencies, [feature_id(1), feature_id(3)]);
            other_operation["axis"]["resolved"]["origin"]["x"] = json!(8.0);
            assert!(revolve(
                &other_operation,
                &feature_id(2),
                &Plan::new(&other).unwrap(),
                &Sketches::new(&other),
                &Binder::new(&Value::Null)
            )
            .unwrap_err()
            .contains("contradicts"));
            let mut circular = design.clone();
            let axis_entity = circular["sketch_entities"]
                .as_array_mut()
                .unwrap()
                .iter_mut()
                .find(|e| e["id"] == axis_id)
                .unwrap();
            axis_entity["definition"] = json!({"kind":"free","value":{"kind":"circle","value":{"center":{"u":0.0,"v":0.0},"radius":2.0}}});
            assert!(Sketches::new(&circular)
                .check_axis(
                    &sketch_id(1),
                    axis_id.as_str().unwrap(),
                    [0.0; 3],
                    [0.0, 1.0, 0.0]
                )
                .unwrap_err()
                .contains("straight line"));
            assert_eq!(dependencies, [feature_id(1)]);
            assert_eq!(
                row["value"]["construction"]["value"]["profile"]["kind"],
                "sketch_profiles"
            );
            let (sketch_row, curves, _) = sketches.build(&sketch_id(1)).unwrap();
            assert_eq!(sketch_row["profiles"][0].as_array().unwrap().len(), 4);
            assert_eq!(
                curves.iter().filter(|e| e["construction"] == true).count(),
                usize::from(separate)
            );
            if !separate {
                let mut open_operation = operation.clone();
                open_operation["profile"]["picks"]["value"][0]["target"]["value"]["region"]
                    ["outer"]
                    .as_array_mut()
                    .unwrap()
                    .pop();
                let mut open_design = design.clone();
                open_design["features"][1]["definition"]["operation"]["value"] =
                    open_operation.clone();
                let open_plan = Plan::new(&open_design).unwrap();
                let open_sketches = Sketches::new(&open_design);
                assert!(revolve(
                    &open_operation,
                    &feature_id(2),
                    &open_plan,
                    &open_sketches,
                    &Binder::new(&Value::Null)
                )
                .unwrap_err()
                .contains("is not uniquely closed"));
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod profile_endpoint_point_tests {
    use super::super::tests::{feature_id, sketch_id, square_sketch};
    use super::*;

    #[test]
    fn extrudes_and_revolves_ignore_endpoint_and_isolated_points() {
        for family in ["extrude", "revolve"] {
            for selection_kind in ["sketch", "sketch_entity", "sketch_region"] {
                let mut expected = None;
                for isolated in [false, true] {
                    let (sketch, mut entities) = square_sketch(1, 1);
                    let mut points = Vec::new();
                    for (i, entity) in entities.iter().enumerate() {
                        points.push(json!({"id":format!("test:design:sketch-entity#point{i}"),"sketch":sketch_id(1),
                            "definition":{"kind":"free","value":{"kind":"point","value":entity.pointer("/definition/value/value/start")}},
                            "roles":[],"construction":false}));
                    }
                    if isolated {
                        points.push(json!({"id":"test:design:sketch-entity#isolated","sketch":sketch_id(1),
                            "definition":{"kind":"free","value":{"kind":"point","value":{"u":31.0,"v":27.0}}},"roles":[],"construction":false}));
                    }
                    entities.extend(points);
                    let edges: Vec<_> =
                        entities.iter().map(|e| json!({"entity":e["id"]})).collect();
                    let picks = match selection_kind {
                        "sketch" => json!([{"target":{"kind":"sketch","value":sketch_id(1)}}]),
                        "sketch_entity" => json!(entities
                            .iter()
                            .rev()
                            .map(|e| json!({"target":{"kind":"sketch_entity","value":e["id"]}}))
                            .collect::<Vec<_>>()),
                        _ => {
                            json!([{"target":{"kind":"sketch_region","value":{"sketch":sketch_id(1),"region":{"outer":edges,"holes":[]}}}}])
                        }
                    };
                    let operation = json!({"profile":{"at":{"kind":"input"},"picks":{"kind":"named","value":picks}},
                        "axis":{"inputs":[],"resolved":{"origin":{"x":0.0,"y":0.0,"z":0.0},"direction":{"x":0.0,"y":1.0,"z":0.0}}},
                        "output":{"body":{"kind":"solid"},"boolean":{"kind":"new_body"}}});
                    let mut operation = operation;
                    if family == "extrude" {
                        operation.as_object_mut().unwrap().remove("axis");
                    }
                    // A sweep without a stated extent is refused, so state one.
                    operation["span"] = super::super::tests::blind(2.0);
                    let design = json!({"scopes":[{"definition":"part","roots":["root"]}],
                        "containers":[{"kind":"ordered","value":{"id":"root","kind":"timeline","members":[
                            {"kind":"feature","value":feature_id(1)},{"kind":"feature","value":feature_id(2)}]}}],
                        "features":[{"id":feature_id(1),"definition":{"operation":{"kind":"sketch","value":sketch_id(1)}}},
                            {"id":feature_id(2),"definition":{"operation":{"kind":family,"value":operation}}}],
                        "sketches":[sketch],"sketch_entities":entities});
                    let plan = Plan::new(&design).unwrap();
                    let sketches = Sketches::new(&design);
                    let binder = Binder::new(&Value::Null);
                    let result = if family == "extrude" {
                        extrude(&operation, &feature_id(2), &plan, &sketches, &binder)
                    } else {
                        revolve(&operation, &feature_id(2), &plan, &sketches, &binder)
                    };
                    let (row, dependencies) = result.unwrap();
                    assert_eq!(dependencies, [feature_id(1)]);
                    if let Some(expected) = &expected {
                        assert_eq!(&row, expected, "{family} {selection_kind}: isolated points must leave the region unchanged");
                    } else {
                        expected = Some(row);
                    }
                    let (sketch, _, _) = sketches.build(&sketch_id(1)).unwrap();
                    assert_eq!(sketch["profiles"][0].as_array().unwrap().len(), 4);
                }
            }
        }
    }
}

#[cfg(test)]
mod chamfer_reference_tests {
    use super::*;

    #[test]
    fn explicit_chamfer_reference_faces_name_the_missing_target_selector() {
        let design = Value::Null;
        let binder = Binder::new(&design);
        for size in [
            json!({"kind":"distances","value":{"first":{"kind":"literal","value":1.0},"second":{"kind":"literal","value":2.0}}}),
            json!({"kind":"distance_angle","value":{"distance":{"kind":"literal","value":1.0},"angle":{"kind":"literal","value":0.6}}}),
        ] {
            let operation = json!({"sets":[{"edges":{},"size":size,
                "reference":{"at":{"kind":"input"},"picks":{"kind":"named","value":[{
                    "target":{"kind":"entity","value":"test:geometry:face#1"}}]}}}]});
            let error = blend(
                "chamfer",
                &operation,
                "test:design:feature#1",
                &[],
                false,
                &binder,
            )
            .unwrap_err();
            assert!(
                error.contains("no reference-face selector for distance2 or angle"),
                "{error}"
            );
        }
    }

    fn topology() -> Value {
        let point = |x: f64, y: f64, z: f64| json!({"x": x, "y": y, "z": z});
        json!({"id":"before","input_of":"f","edges":["e"],"faces":["top","front"],
            "edge_geometry":[{"edge":"e","faces":["top","front"],"start":point(0.,0.,10.),
                "end":point(10.,0.,10.),"interior":point(5.,0.,10.),"tangent":point(1.,0.,0.)}],
            "face_geometry":[
                {"face":"top","surface":{"kind":"plane","origin":point(0.,0.,10.),"normal":point(0.,0.,1.)},"reversed":false},
                {"face":"front","surface":{"kind":"plane","origin":point(0.,0.,0.),"normal":point(0.,1.,0.)},"reversed":true}]})
    }

    fn operation(reference: Value, flip: Option<bool>, size: Value) -> Value {
        let mut set = json!({"edges":{"at":{"kind":"input"},"picks":{"kind":"named","value":[
                {"target":{"kind":"edge","value":"e"},"resolved":[{"kind":"edge","value":"e"}]}]}},
            "size":size,"reference":reference});
        if let Some(flip) = flip {
            set["flip"] = json!({"kind":"literal","value":flip});
        }
        json!({"sets":[set]})
    }

    fn face(id: &str) -> Value {
        json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[
            {"target":{"kind":"native"},"resolved":[{"kind":"face","value":id}]}]}})
    }

    #[test]
    fn a_reference_face_beside_a_set_of_another_direction_is_refused() {
        let design = Value::Null;
        let binder = Binder::new(&design);
        let size = json!({"kind":"distances","value":{"first":{"kind":"literal","value":1.0},"second":{"kind":"literal","value":3.0}}});
        let mut sets = operation(face("front"), Some(true), size.clone());
        let mut other = sets["sets"][0].clone();
        other["flip"] = json!({"kind":"literal","value":false});
        if let Some(fields) = other.as_object_mut() {
            fields.remove("reference");
        }
        sets["sets"] = json!([sets["sets"][0], other]);
        let error = blend("chamfer", &sets, "f", &[topology()], false, &binder).unwrap_err();
        assert!(
            error.contains("one of them with a reference face"),
            "{error}"
        );
    }

    #[test]
    fn a_reference_face_of_the_input_topology_travels_with_its_flip() {
        let design = Value::Null;
        let binder = Binder::new(&design);
        let distances = json!({"kind":"distances","value":{"first":{"kind":"literal","value":1.0},"second":{"kind":"literal","value":3.0}}});
        let angle = json!({"kind":"distance_angle","value":{"distance":{"kind":"literal","value":1.0},"angle":{"kind":"literal","value":0.6}}});
        let states = [topology()];
        for (size, flip) in [
            (&distances, None),
            (&distances, Some(true)),
            (&angle, Some(false)),
        ] {
            let operation = operation(face("front"), flip, size.clone());
            let (row, _) = blend("chamfer", &operation, "f", &states, false, &binder).unwrap();
            let group = &row["value"]["groups"][0];
            assert_eq!(group["reference"]["value"]["faces"], json!(["front"]));
            assert_eq!(group["reference"]["value"]["state"], "before");
            assert_eq!(group["reference_flip"], json!(flip == Some(true)));
            assert_eq!(group["edges"]["value"]["edges"], json!(["e"]));
        }
    }

    #[test]
    fn a_reference_face_that_identifies_nothing_leaves_the_order_to_the_body() {
        let design = Value::Null;
        let binder = Binder::new(&design);
        let size = json!({"kind":"distances","value":{"first":{"kind":"literal","value":1.0},"second":{"kind":"literal","value":3.0}}});
        let record = json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[
            {"target":{"kind":"native"},"native":{"codec":"synthetic","value":{"integers":[7]}}}]}});
        let unread = json!({"at":{"kind":"input"},"picks":{"kind":"unread"}});
        let mut text = unread.clone();
        text["native"] = json!(["a source record"]);
        for reference in [record, unread, text] {
            let operation = operation(reference, Some(true), size.clone());
            let (row, _) =
                blend("chamfer", &operation, "f", &[topology()], false, &binder).unwrap();
            let group = &row["value"]["groups"][0];
            assert_eq!(group["reference"], json!({"kind":"unread"}));
            assert!(group.get("reference_flip").is_none());
        }
    }

    #[test]
    fn a_reference_face_that_is_not_proven_keeps_the_refusal() {
        let design = Value::Null;
        let binder = Binder::new(&design);
        let size = json!({"kind":"distances","value":{"first":{"kind":"literal","value":1.0},"second":{"kind":"literal","value":3.0}}});
        let states = [topology()];
        let unknown = operation(face("missing"), None, size.clone());
        let bound = operation(face("top"), None, size.clone());
        let mut bound = bound;
        bound["sets"][0]["flip"] = json!({"kind":"parameter","value":"p"});
        let mut native = operation(face("top"), None, size.clone());
        native["sets"][0]["reference"]["native"] = json!(["a source record"]);
        for (operation, states) in [
            (&unknown, &states[..]),
            (&bound, &states[..]),
            (&native, &states[..]),
            (&operation(face("top"), None, size), &[][..]),
        ] {
            let error = blend("chamfer", operation, "f", states, false, &binder).unwrap_err();
            assert!(
                error.contains("no reference-face selector for distance2 or angle"),
                "{error}"
            );
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod chamfer_direction_tests {
    use super::*;

    /// Three edges of a 10 mm cube's top face: `front` and `back` apart, `left` meeting both.
    fn topology() -> Value {
        let point = |x: f64, y: f64| json!({"x": x, "y": y, "z": 10.0});
        let sample = |edge: &str, a: Value, b: Value| json!({"edge":edge,"start":a,"end":b});
        json!({"id":"before","input_of":"f","edges":["front","back","left"],"edge_geometry":[
            sample("front", point(0., 0.), point(10., 0.)),
            sample("back", point(0., 10.), point(10., 10.)),
            sample("left", point(0., 0.), point(0., 10.))]})
    }

    fn distances(first: f64, second: f64) -> Value {
        json!({"kind":"distances","value":{"first":{"kind":"literal","value":first},
            "second":{"kind":"literal","value":second}}})
    }

    fn set(edge: &str, size: Value, flip: bool) -> Value {
        json!({"edges":{"at":{"kind":"input"},"picks":{"kind":"named","value":[
                {"target":{"kind":"edge","value":edge},"resolved":[{"kind":"edge","value":edge}]}]}},
            "size":size,"flip":{"kind":"literal","value":flip}})
    }

    fn project(sets: Vec<Value>) -> Result<Value, String> {
        let design = Value::Null;
        let binder = Binder::new(&design);
        let operation = json!({"sets":sets});
        blend("chamfer", &operation, "f", &[topology()], false, &binder)
            .map(|(row, _)| row["value"].clone())
    }

    fn sides(value: &Value) -> Vec<Option<bool>> {
        value["groups"]
            .as_array()
            .unwrap()
            .iter()
            .map(|group| group.get("flip_direction").and_then(Value::as_bool))
            .collect()
    }

    #[test]
    fn a_direction_that_cannot_move_the_cut_is_not_compared() {
        let equal = distances(2.0, 2.0);
        let one = json!({"kind":"distance","value":{"kind":"literal","value":2.0}});
        let half = json!({"kind":"distance_angle","value":{"distance":{"kind":"literal","value":1.0},
            "angle":{"kind":"literal","value":std::f64::consts::FRAC_PI_4}}});
        for size in [equal, one, half] {
            let value = project(vec![
                set("front", size.clone(), false),
                set("left", size, true),
            ])
            .unwrap();
            assert_eq!(value["flip_direction"], false);
            assert_eq!(sides(&value), [None, None]);
        }
        // The one set whose size it moves states the step's side, though it touches the other.
        let value = project(vec![
            set("front", distances(2.0, 2.0), false),
            set("left", distances(1.0, 3.0), true),
        ])
        .unwrap();
        assert_eq!(value["flip_direction"], true);
        assert_eq!(sides(&value), [None, None]);
    }

    #[test]
    fn sets_apart_keep_their_own_directions() {
        let value = project(vec![
            set("front", distances(1.0, 3.0), false),
            set("back", distances(1.0, 3.0), true),
        ])
        .unwrap();
        assert!(value.get("flip_direction").is_none());
        assert_eq!(sides(&value), [Some(false), Some(true)]);
    }

    #[test]
    fn sets_of_different_directions_that_touch_are_refused() {
        for other in ["left", "front"] {
            let error = project(vec![
                set("front", distances(1.0, 3.0), false),
                set(other, distances(1.0, 2.0), true),
            ])
            .unwrap_err();
            assert!(error.contains("share an edge or a corner"), "{error}");
        }
    }

    #[test]
    fn straight_edges_between_flat_faces_may_meet_at_a_corner() {
        let mut cube = topology();
        for (index, side) in ["south", "north", "west"].into_iter().enumerate() {
            let edge = &mut cube["edge_geometry"][index];
            edge["curve_kind"] = json!("line");
            edge["faces"] = json!(["top", side]);
        }
        let planes = ["top", "south", "north", "west"]
            .map(|face| json!({"face":face,"surface":{"kind":"plane"}}));
        cube["face_geometry"] = json!(planes);
        let pair = |other: &str, cube: Value| {
            let design = Value::Null;
            let sets = [
                set("front", distances(1.0, 3.0), false),
                set(other, distances(1.0, 2.0), true),
            ];
            blend(
                "chamfer",
                &json!({"sets":sets}),
                "f",
                &[cube],
                false,
                &Binder::new(&design),
            )
        };
        let (row, _) = pair("left", cube.clone()).unwrap();
        assert_eq!(sides(&row["value"]), [Some(false), Some(true)]);
        // One edge cut both ways stays refused, and so does a corner at a curved face.
        let mut curved = cube.clone();
        curved["face_geometry"][3]["surface"]["kind"] = json!("cylinder");
        for (other, state) in [("front", cube), ("left", curved)] {
            let error = pair(other, state).unwrap_err();
            assert!(error.contains("share an edge or a corner"), "{error}");
        }
    }

    #[test]
    fn sets_of_one_direction_state_it_once() {
        for flip in [false, true] {
            let value = project(vec![
                set("front", distances(1.0, 3.0), flip),
                set("left", distances(1.0, 2.0), flip),
            ])
            .unwrap();
            assert_eq!(value["flip_direction"], flip);
            assert_eq!(sides(&value), [None, None]);
        }
    }
}

#[cfg(test)]
mod curve_tests {
    use super::*;

    #[test]
    fn refusals_name_the_typed_recipe_and_native_label() {
        for family in [
            "spline",
            "helix",
            "projection",
            "intersection",
            "bridge",
            "text",
            "constructed",
            "corner",
            "polygon",
            "point",
            "equation",
            "combined",
            "offset",
            "smoothed",
        ] {
            let reason = curve_refusal(&json!({"definition":{"kind":family}}));
            assert!(reason.contains(family), "{reason}");
            assert!(reason.contains("not projected yet"), "{reason}");
        }
        for name in ["synthetic_composite", "synthetic_split_line"] {
            let reason = curve_refusal(&json!({"definition":{"kind":"native","value":name}}));
            assert!(reason.contains(name), "{reason}");
            assert!(reason.contains("body topology"), "{reason}");
        }
        assert!(curve_refusal(&json!({})).contains("unstated"));
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod base_mesh_tests {
    use super::*;

    fn stored(value: Value) -> Projection {
        let design = json!({"scopes":[{"definition":"part","roots":["root"]}],
            "containers":[{"kind":"ordered","value":{"id":"root","kind":"timeline","members":[]}}]});
        project(
            &json!({"kind":"stored","value":value}),
            "mesh",
            &Plan::new(&design).unwrap(),
            &Sketches::new(&design),
            &Binder::new(&Value::Null),
        )
    }

    fn base() -> Value {
        json!({"bodies":[],"tessellations":["test:model:tessellation#2","test:model:tessellation#1"],"origin":{"kind":"base"}})
    }

    #[test]
    fn base_mesh_projects_every_id_in_source_order() {
        let (row, dependencies) = stored(base()).unwrap();
        assert_eq!(
            row,
            json!({"kind":"mesh_import","value":{"tessellations":{
            "kind":"tessellations","value":["test:model:tessellation#2","test:model:tessellation#1"]}}})
        );
        assert!(dependencies.is_empty());
    }

    #[test]
    fn mixed_bodies_and_meshes_are_refused() {
        let mut value = base();
        value["bodies"] = json!(["test:geometry:body#1"]);
        assert!(stored(value).unwrap_err().contains("stored tessellations"));
    }

    #[test]
    fn mesh_without_stated_bodies_is_refused() {
        let mut value = base();
        value.as_object_mut().unwrap().remove("bodies");
        assert!(stored(value).unwrap_err().contains("stored tessellations"));
    }

    #[test]
    fn other_mesh_origins_are_refused() {
        for origin in ["imported", "snapshot"] {
            let mut value = base();
            value["origin"] = json!({"kind":origin});
            assert!(stored(value).unwrap_err().contains("stored tessellations"));
        }
    }

    #[test]
    fn resolved_native_blend_picks_bind_without_names_or_witnesses() {
        // Synthetic design-layer selection, with no native file bytes or geometry.
        let pick = json!({"target":{"kind":"native","value":{}},
            "resolved":[{"kind":"edge","value":"synthetic:cube:edge#input"}]});
        let _: cadmpeg_ir::design::selection::Picked =
            serde_json::from_value(pick.clone()).unwrap();
        let selection = json!({"at":{"kind":"input"},
            "picks":{"kind":"named","value":[pick]}});
        let state = json!({"id":"before","input_of":"blend",
            "edges":["synthetic:cube:edge#input","synthetic:cube:edge#other"]});
        for kind in ["fillet", "chamfer"] {
            let dimension = if kind == "fillet" {
                json!({"radius":{"kind":"constant","radius":{"kind":"literal","value":0.5}}})
            } else {
                json!({"spec":{"kind":"distance","distance":{"kind":"literal","value":0.5}}})
            };
            let mut group = dimension;
            group["edges"] = selection.clone();
            let operation = json!({"groups":[group]});
            let (row, _) = blend(
                kind,
                &operation,
                "blend",
                std::slice::from_ref(&state),
                false,
                &Binder::new(&Value::Null),
            )
            .unwrap();
            assert_eq!(
                row["value"]["groups"][0]["edges"]["value"]["edges"],
                json!(["synthetic:cube:edge#input"])
            );
        }
        let mut missing = state.clone();
        missing["edges"] = json!(["synthetic:cube:edge#final"]);
        assert!(blend_edges(&selection, "blend", &[missing])
            .unwrap_err()
            .contains("no resolved input edge or witness"));
        assert!(blend_edges(&selection, "blend", &[]).is_err());
    }
}

pub(super) fn single_body_proof(feature: &str, plan: &Plan) -> Result<bool, String> {
    let Some(position) = plan.positions.get(feature) else {
        return Ok(false);
    };
    let mut count = 0usize;
    let mut earlier: Vec<_> = plan
        .positions
        .iter()
        .filter(|(id, p)| *p < position && plan.owners.get(*id) == plan.owners.get(feature))
        .collect();
    earlier.sort_by_key(|(_, position)| **position);
    for (id, _) in earlier {
        let row = plan
            .features
            .get(id)
            .ok_or("its earlier feature is missing from the plan")?;
        let Some(operation) = plan
            .features
            .get(id)
            .and_then(|f| f.pointer("/definition/operation"))
        else {
            return Ok(false);
        };
        // Sketches and datums cannot add a body, regardless of suppression.
        if matches!(kind(operation), Some("sketch" | "datum")) {
            continue;
        }
        match super::suppressed(row)? {
            Some(false) => {},
            Some(true) => continue,
            None => {
                return Err("its one input body is not proven: an earlier feature does not state whether it is suppressed".into())
            }
        }
        match kind(operation) {
            Some("sketch" | "datum") => continue,
            Some("extrude" | "revolve") => {
                match operation.pointer("/value/output/boolean").and_then(kind) {
                    Some("new_body") if operation.pointer("/value/profile").is_some() => {
                        count = count
                            .checked_add(1)
                            .ok_or("its body count exceeds the limit")?
                    }
                    Some("apply")
                        if count == 1
                            && operation.pointer("/value/profile").is_some()
                            && matches!(
                                operation.pointer("/value/output/boolean/op").and_then(kind),
                                Some("join" | "cut" | "intersect")
                            ) => {}
                    _ => return Ok(false),
                }
            }
            Some("fillet" | "chamfer" | "hole") if count == 1 => {}
            Some("pattern" | "mirror") if count == 1 && additive_seeds(operation, id, plan) => {}
            _ => return Ok(false),
        }
    }
    Ok(count == 1)
}

fn additive_seeds(operation: &Value, feature: &str, plan: &Plan) -> bool {
    let Some(selection) = operation.pointer("/value/seeds/features") else {
        return false;
    };
    if selection.pointer("/at/kind").and_then(Value::as_str) != Some("input")
        || selection.pointer("/picks/kind").and_then(Value::as_str) != Some("named")
    {
        return false;
    }
    let Some(picks) = selection.pointer("/picks/value").and_then(Value::as_array) else {
        return false;
    };
    !picks.is_empty()
        && picks.iter().all(|pick| {
            if pick.pointer("/target/kind").and_then(Value::as_str) != Some("feature_result") {
                return false;
            }
            let Some(id) = pick.pointer("/target/value").and_then(Value::as_str) else {
                return false;
            };
            plan.positions
                .get(id)
                .zip(plan.positions.get(feature))
                .is_some_and(|(a, b)| a < b)
                && plan.features.get(id).is_some_and(|row| {
                    super::suppressed(row) == Ok(Some(false))
                        && matches!(
                            row.pointer("/definition/operation/value/output/boolean/op")
                                .and_then(kind),
                            Some("join" | "cut")
                        )
                        && row
                            .pointer("/definition/operation/value/output/boolean")
                            .and_then(kind)
                            == Some("apply")
                })
        })
}

#[cfg(test)]
mod unsupported_profile_target_tests {
    use super::*;

    #[test]
    fn an_unnamed_native_sketch_explains_the_missing_identity() {
        let design = json!({"scopes":[{"definition":"part","roots":["root"]}],
            "containers":[{"kind":"ordered","value":{"id":"root","kind":"timeline","members":[]}}]});
        let plan = Plan::new(&design).unwrap();
        let selection = json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[{
            "target":{"kind":"native","value":{"kind":"sketch"}}}]}});
        assert_eq!(
            profile(Some(&selection), "consumer", &plan, &Sketches::new(&design)).unwrap_err(),
            "its profile names a sketch without saying which one; this is not supported yet"
        );
    }

    #[test]
    fn refusal_names_the_target_kind_without_inferring_a_sketch() {
        let design = json!({"scopes":[{"definition":"part","roots":["root"]}],
            "containers":[{"kind":"ordered","value":{"id":"root","kind":"timeline","members":[]}}]});
        let plan = Plan::new(&design).unwrap();
        let sketches = Sketches::new(&design);
        for target_kind in ["entity", "native", "datum", "future_kind"] {
            let selection = json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[{
                "target":{"kind":target_kind,"value":"synthetic-target"}}]}});
            let reason = profile(Some(&selection), "consumer", &plan, &sketches).unwrap_err();
            assert_eq!(
                reason,
                format!(
                "its profile target kind {target_kind} is not supported yet as a sketch profile")
            );
        }
        // A feature stands for its sketch, but only when exactly one sketch belongs to it.
        let selection = json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[{
            "target":{"kind":"feature_result","value":"synthetic-target"}}]}});
        assert_eq!(
            profile(Some(&selection), "consumer", &plan, &sketches).unwrap_err(),
            "its feature_result profile is not exactly one sketch"
        );
        let selection =
            json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[{"target":{}}]}});
        assert_eq!(
            profile(Some(&selection), "consumer", &plan, &sketches).unwrap_err(),
            "its profile target does not state its kind"
        );
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod native_sketch_profile_tests {
    use super::super::tests::{feature_id, sketch_id, square_sketch};
    use super::*;

    fn design() -> Value {
        let (sketch, entities) = square_sketch(1, 1);
        json!({"scopes":[{"definition":"part","roots":["root"]}],
            "containers":[{"kind":"ordered","value":{"id":"root","kind":"timeline","members":[
                {"kind":"feature","value":feature_id(1)},{"kind":"feature","value":feature_id(2)}]}}],
            "features":[{"id":feature_id(1),"definition":{"operation":{"kind":"sketch","value":sketch_id(1)}}},
                {"id":feature_id(2),"definition":{"operation":{"kind":"extrude","value":{}}}}],
            "sketches":[sketch],"sketch_entities":entities})
    }
    fn selection(point: Option<[f64; 3]>) -> Value {
        let mut pick = json!({"target":{"kind":"native","value":{"within":{"kind":"sketch","value":sketch_id(1)}}},
            "native":{"codec":"test","value":{"kind":"text","value":"opaque; never interpret this"}}});
        if let Some([x, y, z]) = point {
            pick["witness"] = json!({"point":{"x":x,"y":y,"z":z}});
        }
        json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[pick]}})
    }
    fn run(d: &Value, s: &Value) -> Result<(Value, Vec<String>), String> {
        swept_profile(
            Some(s),
            &feature_id(2),
            &Plan::new(d).unwrap(),
            &Sketches::new(d),
            true,
        )
    }
    fn circle(id: &str, u: f64) -> Value {
        json!({"id":id,"sketch":sketch_id(1),"construction":false,
            "definition":{"kind":"free","value":{"kind":"circle","value":{"center":{"u":u,"v":0.0},"radius":2.0}}}})
    }
    #[test]
    fn existing_whole_sketch_with_native_annotation_keeps_its_path() {
        let mut s = super::super::tests::whole_sketch(1);
        let annotation = selection(None)["picks"]["value"][0].clone();
        s["picks"]["value"].as_array_mut().unwrap().push(annotation);
        let d = design();
        assert!(native_sketch_profile(
            &s,
            &feature_id(2),
            &Plan::new(&d).unwrap(),
            &Sketches::new(&d)
        )
        .unwrap()
        .is_none());
        assert_eq!(run(&d, &s).unwrap().0["kind"], "sketch_selection");
    }

    #[test]
    fn a_name_that_states_the_input_faces_keeps_them() {
        let faces =
            json!({"kind":"historical_faces","value":{"state":"s","faces":["f"],"native":[]}});
        let mut s = selection(None);
        s["picks"]["value"][0]["native"]["value"]["value"] = json!(faces.to_string());
        assert_eq!(run(&design(), &s).unwrap().0, faces);
    }

    #[test]
    fn an_oversized_sketch_is_refused_for_its_size() {
        let mut d = design();
        let mut entities = vec![circle("circle-a", 0.0)];
        for n in 0..256 {
            let mut helper = circle(&format!("helper-{n}"), 0.0);
            helper["construction"] = json!(true);
            entities.push(helper);
        }
        d["sketch_entities"] = json!(entities);
        assert!(run(&d, &selection(None))
            .unwrap_err()
            .contains("more than 256 sketch entities"));
    }

    #[test]
    fn native_polygon_uses_complete_boundary_and_normal_input_carrier() {
        for witness in [None, Some([5.0, 5.0, 0.0])] {
            let (row, dependencies) = run(&design(), &selection(witness)).unwrap();
            assert_eq!(dependencies, vec![feature_id(1)]);
            assert_eq!(row["kind"], "sketch_regions");
            assert_eq!(row["value"]["regions"][0]["kind"], "trimmed");
            assert_eq!(
                row["value"]["regions"][0]["outer_boundary"]
                    .as_array()
                    .unwrap()
                    .len(),
                4
            );
        }
        let mut d = design();
        d["containers"][0]["value"]["members"]
            .as_array_mut()
            .unwrap()
            .reverse();
        assert!(run(&d, &selection(None))
            .unwrap_err()
            .contains("not available before"));
        let mut pick = selection(None);
        pick["at"] = json!({"kind":"current"});
        assert!(run(&design(), &pick).is_err());
    }
    #[test]
    fn an_open_sketch_refuses_and_names_the_missing_boundary() {
        let mut d = design();
        d["sketch_entities"].as_array_mut().unwrap().pop();
        let reason = run(&d, &selection(None)).unwrap_err();
        assert!(
            reason.contains("does not name its boundary curves"),
            "{reason}"
        );
    }

    #[test]
    fn native_point_must_be_strictly_inside_and_in_the_sketch_plane() {
        for point in [[20.0, 5.0, 0.0], [0.0, 5.0, 0.0], [5.0, 5.0, 1.0]] {
            assert!(run(&design(), &selection(Some(point))).is_err());
        }
        let mut d = design();
        d["sketches"][0]["plane"]["resolved"]["origin"]["z"] = json!(3.0);
        assert!(run(&d, &selection(Some([5.0, 5.0, 3.0]))).is_ok());
        assert!(run(&d, &selection(Some([5.0, 5.0, 0.0]))).is_err());
    }
    #[test]
    fn a_witness_of_the_sketch_plane_alone_leaves_the_only_region() {
        let plane = |z: f64, normal: [f64; 3]| {
            let [x, y, w] = normal;
            let mut s = selection(None);
            s["picks"]["value"][0]["witness"] = json!({"curves":[],"surface":{"kind":"plane",
                "origin":{"x":40.0,"y":-3.0,"z":z},"normal":{"x":x,"y":y,"z":w}}});
            s
        };
        let whole = run(&design(), &selection(None)).unwrap();
        for normal in [[0.0, 0.0, 1.0], [0.0, 0.0, -1.0]] {
            assert_eq!(run(&design(), &plane(0.0, normal)).unwrap(), whole);
        }
        for (z, normal) in [(1.0, [0.0, 0.0, 1.0]), (0.0, [1.0, 0.0, 0.0])] {
            assert!(run(&design(), &plane(z, normal)).is_err());
        }
        // The plane does not say which of two regions is meant.
        let mut d = design();
        d["sketch_entities"] = json!([circle("circle-a", 0.0), circle("circle-b", 8.0)]);
        assert!(run(&d, &plane(0.0, [0.0, 0.0, 1.0])).is_err());
        let mut both = plane(0.0, [0.0, 0.0, 1.0]);
        both["picks"]["value"][0]["witness"]["point"] = json!({"x":5.0,"y":5.0,"z":0.0});
        assert!(run(&design(), &both).is_err());
    }
    #[test]
    fn native_circle_witness_selects_one_disjoint_region_and_requires_uniqueness_without_it() {
        let mut d = design();
        d["sketch_entities"] = json!([circle("circle-a", 0.0)]);
        assert!(run(&d, &selection(None)).is_ok());
        d["sketch_entities"] = json!([circle("circle-a", 0.0), circle("circle-b", 8.0)]);
        assert!(run(&d, &selection(None)).is_err());
        let (row, _) = run(&d, &selection(Some([8.0, 0.0, 0.0]))).unwrap();
        assert_eq!(
            row["value"]["regions"][0]["outer_boundary"][0]["entity"],
            "circle-b"
        );
        assert!(run(&d, &selection(Some([4.0, 0.0, 0.0]))).is_err());
        d["sketch_entities"] = json!([circle("circle-a", 0.0), circle("circle-b", 1.0)]);
        assert!(run(&d, &selection(Some([0.5, 0.0, 0.0]))).is_err());
    }
    fn curves_sketch(curves: &[Value]) -> Value {
        let mut d = design();
        d["sketches"][0]["loops"] = json!([]);
        d["sketch_entities"] = curves
            .iter()
            .enumerate()
            .map(|(k, curve)| {
                json!({"id":format!("curve-{k}"),"sketch":sketch_id(1),"construction":false,
                    "definition":{"kind":"free","value":curve}})
            })
            .collect();
        d
    }
    fn side(from: [f64; 2], to: [f64; 2]) -> Value {
        json!({"kind":"line","value":{"start":{"u":from[0],"v":from[1]},
            "end":{"u":to[0],"v":to[1]}}})
    }
    /// A slot 6 wide with straight sides 12 long, and its center line when it is `divided`.
    fn slot_sketch(divided: bool) -> Value {
        let round = |u: f64, start: f64| {
            json!({"kind":"arc","value":{"center":{"u":u,"v":0.0},"radius":3.0,
                "start":start,"end":start + std::f64::consts::PI}})
        };
        let quarter = std::f64::consts::FRAC_PI_2;
        let mut curves = vec![
            side([0.0, -3.0], [12.0, -3.0]),
            round(12.0, -quarter),
            side([12.0, 3.0], [0.0, 3.0]),
            round(0.0, quarter),
        ];
        if divided {
            curves.push(side([5.0, -3.0], [5.0, 3.0]));
        }
        curves_sketch(&curves)
    }
    /// The curves around the one region a pick takes.
    fn outline(row: &Value) -> Vec<String> {
        let regions = row["value"]["regions"].as_array().unwrap();
        assert_eq!(regions.len(), 1, "{row}");
        let mut names: Vec<String> = regions[0]["outer_boundary"]
            .as_array()
            .unwrap()
            .iter()
            .map(|edge| edge["entity"].as_str().unwrap().to_owned())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn a_native_pick_takes_the_only_region_of_lines_and_arcs() {
        for point in [None, Some([6.0, 1.0, 0.0])] {
            let (row, _) = run(&slot_sketch(false), &selection(point)).unwrap();
            assert_eq!(outline(&row), ["curve-0", "curve-1", "curve-2", "curve-3"]);
        }
        assert!(run(&slot_sketch(false), &selection(Some([6.0, 4.0, 0.0]))).is_err());
        // An outline with an inner corner is as certain as a convex one.
        let corners = [
            [0.0, 0.0],
            [9.0, 0.0],
            [9.0, 2.0],
            [2.0, 2.0],
            [2.0, 7.0],
            [0.0, 7.0],
        ];
        let sides: Vec<Value> = (0..6)
            .map(|k| side(corners[k], corners[(k + 1) % 6]))
            .collect();
        let bracket = curves_sketch(&sides);
        let (row, _) = run(&bracket, &selection(None)).unwrap();
        assert_eq!(outline(&row).len(), 6);
        assert!(run(&bracket, &selection(Some([1.0, 6.0, 0.0]))).is_ok());
        assert!(run(&bracket, &selection(Some([6.0, 5.0, 0.0]))).is_err());
    }

    #[test]
    fn a_native_pick_among_several_regions_needs_a_point_inside_one() {
        let divided = slot_sketch(true);
        assert!(run(&divided, &selection(None))
            .unwrap_err()
            .contains("does not identify one proven closed region"));
        // On the dividing line the point says nothing.
        assert!(run(&divided, &selection(Some([5.0, 1.0, 0.0]))).is_err());
        for (u, around) in [
            (2.0, ["curve-0", "curve-2", "curve-3", "curve-4"]),
            (11.0, ["curve-0", "curve-1", "curve-2", "curve-4"]),
        ] {
            let (row, _) = run(&divided, &selection(Some([u, 1.0, 0.0]))).unwrap();
            assert_eq!(outline(&row), around);
        }
    }

    fn spline_sketch(poles: &[[f64; 2]]) -> Value {
        let mut knots = vec![0.0, 0.0];
        knots.extend((0..poles.len() - 1).map(|k| k as f64));
        knots.extend([(poles.len() - 2) as f64; 2]);
        let points: Vec<Value> = poles.iter().map(|[u, v]| json!({"u":u,"v":v})).collect();
        let mut d = design();
        d["sketches"][0]["loops"] = json!([]);
        d["sketch_entities"] = json!([
            {"id":"spline","sketch":sketch_id(1),"construction":false,"definition":{"kind":"free",
                "value":{"kind":"nurbs","value":{"degree":2,"knots":knots,"periodic":true,
                    "poles":{"kind":"polynomial","points":points}}}}},
            {"id":"through","sketch":sketch_id(1),"construction":false,"definition":{"kind":"free",
                "value":{"kind":"point","value":{"u":0.0,"v":0.0}}}}]);
        d
    }
    // Its seam lies in the middle of one side, as a smooth closed spline states it.
    const CONVEX: [[f64; 2]; 6] = [
        [0.0, 0.0],
        [4.0, 0.0],
        [4.0, 4.0],
        [-4.0, 4.0],
        [-4.0, 0.0],
        [0.0, 0.0],
    ];

    #[test]
    fn a_native_pick_of_one_convex_closed_spline_takes_its_only_region() {
        let (row, dependencies) = run(&spline_sketch(&CONVEX), &selection(None)).unwrap();
        assert_eq!(dependencies, vec![feature_id(1)]);
        assert_eq!(
            row,
            json!({"kind":"sketch_profiles","value":{"sketch":sketch_id(1),"profiles":[0]}})
        );
    }

    #[test]
    fn a_native_spline_that_is_open_is_refused() {
        let open = &CONVEX[..5];
        assert!(run(&spline_sketch(open), &selection(None))
            .unwrap_err()
            .contains("ends are not proven to meet"));
    }

    #[test]
    fn a_native_spline_that_may_cross_itself_is_refused() {
        let bow_tie = [[0.0, 0.0], [4.0, 4.0], [4.0, 0.0], [0.0, 4.0], [0.0, 0.0]];
        // Every turn of a star goes one way, but it goes round twice.
        let star = [
            [0.0, 3.0],
            [2.0, -3.0],
            [-3.0, 1.0],
            [3.0, 1.0],
            [-2.0, -3.0],
            [0.0, 3.0],
        ];
        let folded = [[0.0, 0.0], [4.0, 0.0], [0.0, 0.0]];
        for poles in [&bow_tie[..], &star[..], &folded[..]] {
            assert!(run(&spline_sketch(poles), &selection(None))
                .unwrap_err()
                .contains("not proven free of self-crossings"));
        }
    }

    #[test]
    fn a_native_spline_with_a_witness_point_is_refused() {
        assert!(
            run(&spline_sketch(&CONVEX), &selection(Some([1.0, 1.0, 0.0])))
                .unwrap_err()
                .contains("which side of the spline")
        );
    }

    #[test]
    fn native_region_rejects_self_crossings_nested_circles_and_unstated_curves() {
        let mut d = design();
        let a = json!({"u":0.0,"v":0.0});
        let b = json!({"u":10.0,"v":10.0});
        let c = json!({"u":0.0,"v":10.0});
        let e = json!({"u":10.0,"v":0.0});
        for (index, (start, end)) in [
            (a.clone(), b.clone()),
            (b, c.clone()),
            (c, e.clone()),
            (e, a),
        ]
        .into_iter()
        .enumerate()
        {
            d["sketch_entities"][index]["definition"]["value"]["value"] =
                json!({"start":start,"end":end});
        }
        assert!(run(&d, &selection(None)).is_err());
        assert!(run(&d, &selection(Some([5.0, 5.0, 0.0]))).is_err());
        d["sketch_entities"] = json!([circle("outer", 0.0), circle("inner", 0.0)]);
        d["sketch_entities"][1]["definition"]["value"]["value"]["radius"] = json!(1.0);
        assert!(run(&d, &selection(Some([0.0, 0.0, 0.0]))).is_err());
        let mut d = design();
        d["sketch_entities"][0]["definition"] =
            json!({"kind":"defined","value":{"form":{"kind":"line"}}});
        assert!(run(&d, &selection(None)).is_err());
    }

    fn extrude_of(d: &Value, operation: &Value) -> Projection {
        extrude(
            operation,
            &feature_id(2),
            &Plan::new(d).unwrap(),
            &Sketches::new(d),
            &Binder::new(d),
        )
    }
    fn blind(profile: &Value, body: &str, direction: &Value) -> Value {
        json!({"profile":profile,"direction":direction,
            "span":{"kind":"between","start":{"kind":"at_origin"},
                "end":{"kind":"amount","value":{"kind":"literal","value":2.0}}},
            "output":{"body":{"kind":body},"boolean":{"kind":"new_body"}}})
    }

    #[test]
    fn an_extrude_row_carries_the_body_that_the_stored_state_proves() {
        let d = design();
        let along = json!({"kind":"along","direction":{"resolved":{"x":0.0,"y":0.0,"z":1.0}}});
        let mut operation = blind(&selection(None), "solid", &along);
        let mut plan = Plan::new(&d).unwrap();
        plan.input_topologies =
            vec![json!({"input_of":feature_id(2),"bodies":["test:geometry:body#1"]})];
        let row = |operation: &Value| {
            let (row, _) = extrude(
                operation,
                &feature_id(2),
                &plan,
                &Sketches::new(&d),
                &Binder::new(&d),
            )
            .unwrap();
            row["value"].clone()
        };
        assert!(row(&operation).get("proven_target").is_none());
        for op in ["join", "cut", "intersect"] {
            operation["output"]["boolean"] = json!({"kind":"apply","op":{"kind":op},
                "targets":{"kind":"selected","at":{"kind":"input"},"picks":{"kind":"unread"}}});
            let row = row(&operation);
            assert_eq!(row["op"], op);
            assert_eq!(row["proven_target"], "test:geometry:body#1");
            assert!(row.get("targets").is_none());
        }
    }

    #[test]
    fn a_surface_of_a_pick_that_states_only_its_sketch_is_refused() {
        let normal = json!({"kind":"profile_normal"});
        let operation = blind(&selection(None), "sheet", &normal);
        assert!(extrude_of(&design(), &operation)
            .unwrap_err()
            .contains("which sketch curves"));
    }

    #[test]
    fn an_extrusion_along_a_stated_vector_reads_the_same_indirect_pick() {
        let along = json!({"kind":"along","direction":{"resolved":{"x":0.0,"y":0.0,"z":1.0}}});
        let (row, dependencies) =
            extrude_of(&design(), &blind(&selection(None), "solid", &along)).unwrap();
        assert_eq!(row["value"]["direction"]["kind"], "profile_normal");
        assert_eq!(dependencies, vec![feature_id(1)]);
    }

    #[test]
    fn a_stated_resolution_beside_the_sketch_is_read_as_one() {
        let mut s = selection(None);
        s["picks"]["value"][0]["resolved"] = json!([{"kind":"sketch","value":sketch_id(1)}]);
        assert_eq!(run(&design(), &s).unwrap().1, vec![feature_id(1)]);
    }

    #[test]
    fn a_resolution_in_a_sketch_the_pick_does_not_name_is_refused() {
        let mut d = design();
        let (other, entities) = square_sketch(2, 3);
        d["sketches"].as_array_mut().unwrap().push(other);
        d["sketch_entities"]
            .as_array_mut()
            .unwrap()
            .extend(entities.clone());
        d["features"].as_array_mut().unwrap().push(
            json!({"id":feature_id(3),"definition":{"operation":{"kind":"sketch","value":sketch_id(2)}}}),
        );
        d["containers"][0]["value"]["members"]
            .as_array_mut()
            .unwrap()
            .insert(1, json!({"kind":"feature","value":feature_id(3)}));
        let outer: Vec<Value> = entities.iter().map(|e| json!({"entity":e["id"]})).collect();
        for resolved in [
            json!({"kind":"sketch","value":sketch_id(2)}),
            json!({"kind":"sketch_region","value":{"sketch":sketch_id(2),
                "region":{"outer":outer,"holes":[]}}}),
            json!({"kind":"sketch_entity","value":entities[0]["id"]}),
        ] {
            let mut s = selection(None);
            s["picks"]["value"][0]["resolved"] = json!([resolved]);
            assert!(run(&d, &s)
                .unwrap_err()
                .contains("not in the sketch its pick names"));
        }
    }

    #[test]
    fn a_pick_read_outside_the_input_state_says_so() {
        let mut s = selection(None);
        s["at"] = json!({"kind":"current"});
        assert_eq!(
            run(&design(), &s).unwrap_err(),
            "its profile is read in a state other than its input"
        );
    }

    #[test]
    fn several_names_of_one_region_state_it_once_through_an_encoded_sketch_id() {
        let mut s = selection(None);
        s["picks"]["value"][0]["target"]["value"]["within"]["value"] =
            json!(sketch_id(1).replace(':', "%3A"));
        let mut second = s["picks"]["value"][0].clone();
        second["native"]["value"]["value"] = json!("another name");
        s["picks"]["value"].as_array_mut().unwrap().push(second);
        let (row, _) = run(&design(), &s).unwrap();
        assert_eq!(row["value"]["sketch"], sketch_id(1));
        assert_eq!(row["value"]["regions"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn a_witness_that_states_nothing_is_no_witness() {
        let mut s = selection(None);
        s["picks"]["value"][0]["witness"] = json!({"curves":[]});
        assert_eq!(
            run(&design(), &s).unwrap(),
            run(&design(), &selection(None)).unwrap()
        );
    }

    #[test]
    fn a_pick_of_a_sketch_outside_the_history_carries_it() {
        let mut d = design();
        d["containers"][0]["value"]["members"] = json!([{"kind":"feature","value":feature_id(2)}]);
        d["features"].as_array_mut().unwrap().remove(0);
        d["features"][0]["definition"]["operation"]["value"]["profile"] = selection(None);
        let plan = Plan::new(&d).unwrap();
        let (row, dependencies) = swept_profile(
            Some(&selection(None)),
            &feature_id(2),
            &plan,
            &Sketches::new(&d),
            true,
        )
        .unwrap();
        assert_eq!(row["kind"], "sketch_regions");
        assert_eq!(dependencies.len(), 1);
        assert!(plan.borrowed.contains(&sketch_id(1)));
    }

    #[test]
    fn native_profile_refuses_open_unknown_and_contextual_geometry() {
        let mut d = design();
        d["sketch_entities"].as_array_mut().unwrap().pop();
        assert!(run(&d, &selection(None)).is_err());
        let mut s = selection(None);
        s["picks"]["value"][0]["instance"] = json!({"path":[]});
        assert!(run(&design(), &s).is_err());
        // A pick that states no sketch stays the source's opaque operand, which the
        // mapper refuses.
        let mut s = selection(None);
        s["picks"]["value"][0]["target"] = json!({"kind":"native"});
        let (row, dependencies) = run(&design(), &s).unwrap();
        assert_eq!(
            row,
            json!({"kind":"native","value":"opaque; never interpret this"})
        );
        assert!(dependencies.is_empty());
        let mut s = selection(Some([5.0, 5.0, 0.0]));
        s["picks"]["value"][0]["witness"]["surface"] = json!({"kind":"plane"});
        assert!(run(&design(), &s).is_err());
        let mut d = design();
        d["sketch_entities"]
            .as_array_mut()
            .unwrap()
            .push(circle("unused-closed", 20.0));
        assert!(run(&d, &selection(None)).is_err());
    }
}

#[cfg(test)]
mod only_body_tests {
    use super::*;

    fn step(operation: Value) -> Value {
        json!({"suppressed":{"kind":"literal","value":false},"definition":{"operation":operation}})
    }

    fn solid(boolean: Value) -> Value {
        step(json!({"kind":"extrude","value":{"profile":{},"output":{"boolean":boolean}}}))
    }

    /// A part whose first step makes a body, and that ends with one solid.
    fn part() -> Plan<'static> {
        let mut plan = Plan::new(Box::leak(Box::new(json!({"scopes":[{"definition":"part","roots":["root"]}],
            "containers":[{"kind":"ordered","value":{"id":"root","kind":"timeline","members":[]}}]}))))
        .unwrap();
        for (at, (id, owner)) in [("seed", "a"), ("between", "a"), ("consumer", "a")]
            .into_iter()
            .enumerate()
        {
            plan.positions.insert(id.into(), at);
            plan.owners.insert(id.into(), Some(owner.into()));
        }
        plan.features.insert(
            "seed".into(),
            Box::leak(Box::new(solid(json!({"kind":"new_body"})))),
        );
        plan.features.insert(
            "between".into(),
            Box::leak(Box::new(step(json!({"kind":"sketch"})))),
        );
        plan.final_solids = 1;
        plan
    }

    fn output(op: &str, picks: Value) -> Value {
        json!({"body":{"kind":"solid"},"boolean":{"kind":"apply","op":{"kind":op},
            "targets":{"kind":"selected","at":{"kind":"input"},"picks":picks}}})
    }

    fn unidentified(count: usize) -> Value {
        let pick = json!({"target":{"kind":"native","value":{}},
            "native":{"codec":"test","value":{"kind":"integers","value":[7]}}});
        json!({"kind":"named","value":vec![pick; count]})
    }

    #[test]
    fn one_unidentified_target_is_the_only_body() {
        for op in ["join", "cut", "intersect"] {
            let output = output(op, unidentified(1));
            assert_eq!(extrude_op(&output, "consumer", &part()), Ok(op));
            assert_eq!(
                only_body(&output, "consumer", &part()),
                Some(OnlyBody::Target)
            );
        }
    }

    fn resolved(entities: Value) -> Value {
        let mut picks = unidentified(1);
        picks["value"][0]["resolved"] = entities;
        picks
    }

    #[test]
    fn one_resolved_target_without_an_input_state_is_the_only_body() {
        let body = json!([{"kind":"body","value":"final"}]);
        for op in ["join", "cut", "intersect"] {
            let output = output(op, resolved(body.clone()));
            assert_eq!(extrude_op(&output, "consumer", &part()), Ok(op));
            assert_eq!(
                only_body(&output, "consumer", &part()),
                Some(OnlyBody::Target)
            );
        }
        let cut = output("cut", resolved(body.clone()));
        let mut plan = part();
        plan.final_solids = 2;
        assert!(extrude_op(&cut, "consumer", &plan).is_err());
        assert_eq!(only_body(&cut, "consumer", &plan), None);
        // The stored input state holds exactly the named body, so nothing has to be confirmed.
        let mut plan = part();
        plan.input_topologies = vec![json!({"input_of":"consumer","bodies":["final"]})];
        assert_eq!(extrude_op(&cut, "consumer", &plan), Ok("cut"));
        assert_eq!(only_body(&cut, "consumer", &plan), None);
        // The stored input state holds another body beside it.
        plan.input_topologies =
            vec![json!({"id":"input","input_of":"consumer","bodies":["final","other"]})];
        assert_eq!(extrude_op(&cut, "consumer", &plan), Ok("cut"));
        assert_eq!(
            boolean_subset(&cut, "consumer", &plan).unwrap(),
            Some(json!({"kind":"historical","value":{"state":"input","bodies":["final"]}}))
        );
        // A face, or two bodies, is not one target body.
        for entities in [
            json!([{"kind":"face","value":"final"}]),
            json!([{"kind":"body","value":"final"}, {"kind":"body","value":"other"}]),
        ] {
            let cut = output("cut", resolved(entities));
            assert_eq!(only_body(&cut, "consumer", &part()), None);
            assert!(extrude_op(&cut, "consumer", &part()).is_err());
        }
    }

    #[test]
    fn a_revolve_cuts_the_only_body() {
        use super::super::tests::{feature_id, sketch_id, square_sketch};
        let (sketch, entities) = square_sketch(1, 1);
        let mut seed = solid(json!({"kind":"new_body"}));
        seed["id"] = json!(feature_id(1));
        let mut consumer = step(json!({"kind":"revolve","value":{}}));
        consumer["id"] = json!(feature_id(2));
        let design = json!({"scopes":[{"definition":"part","roots":["root"]}],
            "containers":[{"kind":"ordered","value":{"id":"root","kind":"timeline","members":[
                {"kind":"feature","value":feature_id(1)},
                {"kind":"feature","value":feature_id(2)}]}}],
            "features":[seed, consumer],"sketches":[sketch],"sketch_entities":entities});
        let mut plan = Plan::new(&design).unwrap();
        plan.final_solids = 1;
        for picks in [
            unidentified(1),
            resolved(json!([{"kind":"body","value":"final"}])),
        ] {
            let operation = json!({"profile":{"at":{"kind":"input"},"picks":{"kind":"named","value":[
                    {"target":{"kind":"sketch","value":sketch_id(1)}}]}},
                "axis":{"inputs":[],"resolved":{"origin":{"x":0.0,"y":0.0,"z":0.0},
                    "direction":{"x":0.0,"y":1.0,"z":0.0}}},
                "output":output("cut", picks)});
            let run = |plan: &Plan| {
                revolve(
                    &operation,
                    &feature_id(2),
                    plan,
                    &Sketches::new(&design),
                    &Binder::new(&design),
                )
            };
            assert_eq!(run(&plan).unwrap().0["value"]["op"], "cut");
            plan.final_solids = 2;
            assert!(run(&plan).is_err());
            plan.final_solids = 1;
        }
    }

    #[test]
    fn an_unread_target_is_the_one_body_before_the_step() {
        for (op, why) in [
            (
                "join",
                "unread join targets are not supported yet when an earlier body may exist",
            ),
            (
                "cut",
                "its named Boolean targets are not supported yet for this operation",
            ),
            (
                "intersect",
                "its named Boolean targets are not supported yet for this operation",
            ),
        ] {
            let unread = output(op, json!({"kind":"unread"}));
            assert_eq!(extrude_op(&unread, "consumer", &part()), Ok(op));
            // The step states its operation, so it does not wait for a confirmation of its own.
            assert_eq!(only_body(&unread, "consumer", &part()), None);
            // The writer counts the bodies before it instead.
            let operation = json!({"kind":"extrude","value":{"output":unread.clone()}});
            assert!(counts_on_one_body(&operation, "consumer", &part()));
            let named = json!({"kind":"extrude","value":{"output":output(op, unidentified(1))}});
            assert!(!counts_on_one_body(&named, "consumer", &part()));

            let refused = |mut plan: Plan| {
                plan.after_possible_body.insert("consumer".into());
                extrude_op(&unread, "consumer", &plan).unwrap_err()
            };
            // A second solid in the finished part.
            let mut plan = part();
            plan.final_solids = 2;
            assert_eq!(refused(plan), why);
            // A second body before the step, or a step that could have made one.
            for between in [
                solid(json!({"kind":"new_body"})),
                step(json!({"kind":"native","value":{}})),
            ] {
                let mut plan = part();
                plan.features
                    .insert("between".into(), Box::leak(Box::new(between)));
                assert_eq!(refused(plan), why);
            }
            // A body of another component, and a stored state that lists two bodies.
            let mut plan = part();
            plan.owners.insert("seed".into(), Some("b".into()));
            assert_eq!(refused(plan), why);
            let mut plan = part();
            plan.input_topologies =
                vec![json!({"input_of":"consumer","bodies":["first","second"]})];
            assert_eq!(refused(plan), why);
        }
    }

    #[test]
    fn a_target_stays_unidentified_without_proof_of_one_body() {
        let cut = output("cut", unidentified(1));
        let refused = |plan: &Plan| {
            assert_eq!(only_body(&cut, "consumer", plan), None);
            extrude_op(&cut, "consumer", plan).unwrap_err()
        };
        // A second solid in the finished part: a split, or a body from a step not held here.
        let mut plan = part();
        plan.final_solids = 2;
        assert_eq!(refused(&plan), UNIDENTIFIED_TARGET);
        for between in [
            step(json!({"kind":"native","value":{}})),
            step(json!({"kind":"unresolved","value":{}})),
            solid(json!({"kind":"new_body"})),
            json!({"definition":{"operation":{"kind":"extrude"}}}),
        ] {
            let mut plan = part();
            plan.features
                .insert("between".into(), Box::leak(Box::new(between)));
            assert_eq!(refused(&plan), UNIDENTIFIED_TARGET);
        }
        // A stored input state decides instead.
        let mut plan = part();
        plan.input_topologies = vec![json!({"input_of":"consumer","bodies":["one","two"]})];
        assert_ne!(refused(&plan), UNIDENTIFIED_TARGET);
        // An unidentified target never comes out as a subset, with or without that state.
        assert!(boolean_subset(&cut, "consumer", &plan).is_err());
        plan.input_topologies.clear();
        plan.final_solids = 2;
        assert_eq!(
            boolean_subset(&cut, "consumer", &plan).unwrap_err(),
            UNIDENTIFIED_TARGET
        );
        // Two targets are more than one body.
        let two = output("cut", unidentified(2));
        assert_eq!(only_body(&two, "consumer", &part()), None);
        assert!(extrude_op(&two, "consumer", &part()).is_err());
    }

    #[test]
    fn several_named_targets_without_an_input_state_are_refused() {
        let body = |id: &str| {
            json!({"target":{"kind":"native","value":{}},
                "resolved":[{"kind":"body","value":id}]})
        };
        let made = |id: &str| json!({"target":{"kind":"feature_result","value":id}});
        for picks in [
            vec![body("final"), body("other")],
            vec![made("seed"), made("between")],
            vec![body("final"), made("seed"), body("other")],
        ] {
            for op in ["join", "cut", "intersect"] {
                let output = output(op, json!({"kind":"named","value":picks.clone()}));
                // Each of the two asks the other, which has to end in every kind of design.
                let mut plan = part();
                for (split_out, final_solids) in [(false, 1), (false, 2), (true, 1)] {
                    plan.split_out = split_out;
                    plan.final_solids = final_solids;
                    assert_eq!(only_body(&output, "consumer", &plan), None);
                    assert!(extrude_op(&output, "consumer", &plan).is_err());
                }
            }
        }
    }

    #[test]
    fn a_first_join_needs_confirmation_beside_another_components_bodies() {
        let join = output("join", json!({"kind":"unread"}));
        let mut plan = part();
        plan.positions.remove("between");
        plan.owners.insert("seed".into(), Some("b".into()));
        assert_eq!(extrude_op(&join, "consumer", &plan), Ok("new_body"));
        assert_eq!(only_body(&join, "consumer", &plan), Some(OnlyBody::First));
        // The other component only holds a sketch.
        plan.features.insert(
            "seed".into(),
            Box::leak(Box::new(step(json!({"kind":"sketch"})))),
        );
        assert_eq!(only_body(&join, "consumer", &plan), None);
        // The other components are not in a part cut out of the design.
        plan.split_out = true;
        assert_eq!(only_body(&join, "consumer", &plan), Some(OnlyBody::First));
    }
}
#[cfg(test)]
mod open_profile_side_tests {
    use super::*;

    /// The option as cadmpeg itself serializes it.
    fn stated(side: &str) -> Value {
        use cadmpeg_ir::design::{dimension::Dimension, options::NativeOption};
        let text = cadmpeg_core::text::NonBlankString::new(side.to_owned()).unwrap();
        serde_json::to_value(NativeOption::Text(Dimension::Literal(text))).unwrap()
    }

    #[test]
    fn what_the_file_stores_about_an_open_join_reaches_its_row() {
        let point = |x: f64| json!({"kind":"point","value":{"x":x,"y":x,"z":x}});
        let mut row = serde_json::Map::new();
        open_join_evidence(
            &json!({"native_options":{
                "solidedge:body-box-min":point(0.0),
                "solidedge:body-box-max":point(2.0)}}),
            &mut row,
        );
        assert_eq!(row["body_box"], json!([[0.0, 0.0, 0.0], [2.0, 2.0, 2.0]]));
        let mut none = serde_json::Map::new();
        open_join_evidence(&json!({"native_options":{}}), &mut none);
        assert!(none.is_empty());
    }

    #[test]
    fn stated_cut_sides_are_never_silently_discarded() {
        for side in ["left", "right"] {
            let mut operation = json!({"output":{"boolean":{
                "kind":"apply","op":{"kind":"cut"}}}});
            let mut options = Map::new();
            options.insert(OPEN_PROFILE_SIDE.into(), stated(side));
            operation
                .as_object_mut()
                .unwrap()
                .insert("native_options".into(), json!(options));
            assert_eq!(open_profile_side(&operation).unwrap(), Some(side));
        }
    }

    #[test]
    fn joins_keep_their_side_and_new_bodies_need_a_closed_boundary() {
        let operation = |boolean: Value| {
            let mut options = Map::new();
            options.insert(OPEN_PROFILE_SIDE.into(), stated("left"));
            json!({"output":{"boolean":boolean},"native_options":options})
        };
        let join = operation(json!({"kind":"apply","op":{"kind":"join"}}));
        assert_eq!(open_profile_side(&join).unwrap(), Some("left"));
        assert!(open_profile_side(&operation(json!({"kind":"new_body"})))
            .unwrap_err()
            .contains("closed boundary"));
    }

    #[test]
    fn unresolved_material_sides_are_refused() {
        for side in [
            json!(null),
            json!("left"),
            json!(false),
            stated("both"),
            json!({"kind":"text","value":{"kind":"parameter","value":"left"}}),
        ] {
            let operation = json!({"native_options":{OPEN_PROFILE_SIDE:side}});
            assert!(open_profile_side(&operation)
                .unwrap_err()
                .contains("not resolved"));
        }
    }

    #[test]
    fn ordinary_profiles_keep_the_existing_mapping() {
        assert!(open_profile_side(&json!({})).is_ok());
    }
}

#[cfg(test)]
mod sole_extrude_tests {
    use super::*;

    fn step(operation: Value) -> Value {
        json!({"definition":{"operation":operation}})
    }

    fn extrude(boolean: &str) -> Value {
        step(json!({"kind":"extrude","value":{"output":{"boolean":{"kind":boolean}}}}))
    }

    fn producer(steps: &[(&str, Value)]) -> Option<String> {
        let mut plan = Plan::new(Box::leak(Box::new(json!({"scopes":[{"definition":"part","roots":["root"]}],
            "containers":[{"kind":"ordered","value":{"id":"root","kind":"timeline","members":[]}}]}))))
        .unwrap();
        for (at, (id, row)) in steps.iter().enumerate() {
            plan.positions.insert((*id).to_owned(), at);
            plan.features
                .insert((*id).to_owned(), Box::leak(Box::new(row.clone())));
        }
        sole_earlier_extrude("shell", &plan).map(|(id, _)| id.to_owned())
    }

    #[test]
    fn the_setbacks_before_a_shell_add_up_and_an_unread_one_stops_it() {
        let trim = |blends: &[Value]| {
            let blends: Vec<&Value> = blends.iter().collect();
            blend_trim(&blends, &Binder::new(&Value::Null))
        };
        let mm = |value: f64| json!({"kind":"literal","value":value});
        let chamfer =
            |size: Value| json!({"kind":"chamfer","value":{"sets":[{"edges":{},"size":size}]}});
        let fillet = |size: Value| {
            json!({"kind":"fillet","value":{"sets":[{"kind":"edges","edges":{},
                "section":{"size":size}}]}})
        };
        assert_eq!(trim(&[]), Some((0.0, false)));
        let distance = chamfer(json!({"kind":"distance","value":mm(3.0)}));
        let radius = fillet(json!({"kind":"radius","value":mm(2.0)}));
        assert_eq!(trim(&[distance.clone(), radius]), Some((5.0, false)));
        let grouped = json!({"kind":"chamfer","value":{"groups":[{"edges":{},
            "spec":{"kind":"two_distances","first":mm(1.0),"second":mm(4.0)}}]}});
        assert_eq!(trim(&[grouped]), Some((4.0, false)));
        let angled = chamfer(json!({"kind":"distance_angle",
            "value":{"distance":mm(2.0),"angle":mm(0.5)}}));
        assert_eq!(trim(&[angled]), Some((2.0, true)));
        for unread in [
            chamfer(json!({"kind":"native","value":"x"})),
            fillet(json!({"kind":"variable","value":{}})),
            json!({"kind":"fillet","value":{}}),
        ] {
            assert_eq!(trim(&[distance.clone(), unread]), None);
        }
    }

    #[test]
    fn a_shell_meets_the_body_of_the_only_extrude_before_it() {
        let block = ("block", extrude("new_body"));
        let shell = ("shell", step(json!({"kind":"shell","value":{}})));
        let sketch = ("sketch", step(json!({"kind":"sketch","value":{}})));
        let hole = ("hole", step(json!({"kind":"hole","value":{}})));
        let proven = [sketch, block.clone(), shell.clone(), hole.clone()];
        assert_eq!(producer(&proven).as_deref(), Some("block"));
        // A chamfer or fillet between them leaves the face on its surface.
        for edge in ["chamfer", "fillet"] {
            let edge = ("edge", step(json!({"kind":edge,"value":{}})));
            let steps = [block.clone(), edge, shell.clone()];
            assert_eq!(producer(&steps).as_deref(), Some("block"));
        }
        // Another step between them may have changed the face.
        assert_eq!(producer(&[block.clone(), hole, shell.clone()]), None);
        // Two extrudes, or one that does not make the body.
        let other = ("other", extrude("new_body"));
        assert_eq!(producer(&[block.clone(), other, shell.clone()]), None);
        assert_eq!(
            producer(&[("block", extrude("apply")), shell.clone()]),
            None
        );
        // A later step that may move a face leaves its surface unproven.
        let moved = ("moved", step(json!({"kind":"move_faces","value":{}})));
        assert_eq!(producer(&[block, shell, moved]), None);
    }
}

#[cfg(test)]
mod timeline_body_tests {
    use super::*;

    fn step(operation: Value) -> Value {
        json!({"suppressed":{"kind":"literal","value":false},"definition":{"operation":operation}})
    }

    fn extrude(boolean: Value) -> Value {
        step(json!({"kind":"extrude","value":{"profile":{},
            "output":{"body":{"kind":"solid"},"boolean":boolean}}}))
    }

    /// A plan of `earlier` steps and a hole after them, in one component.
    fn plan(earlier: Vec<Value>) -> Plan<'static> {
        let mut plan = Plan::new(Box::leak(Box::new(json!({"scopes":[{"definition":"part","roots":["root"]}],
            "containers":[{"kind":"ordered","value":{"id":"root","kind":"timeline","members":[]}}]}))))
        .unwrap();
        let hole = step(json!({"kind":"hole","value":{}}));
        let rows = earlier.into_iter().enumerate();
        for (at, (id, row)) in rows
            .map(|(at, row)| (format!("step{at}"), row))
            .chain([("hole".to_owned(), hole)])
            .enumerate()
        {
            plan.positions.insert(id.clone(), at);
            plan.owners.insert(id.clone(), None);
            plan.features.insert(id, Box::leak(Box::new(row)));
        }
        plan
    }

    fn block() -> Value {
        extrude(json!({"kind":"new_body"}))
    }

    #[test]
    fn a_creo_mirror_of_a_join_adds_no_body() {
        let join = extrude(json!({"kind":"apply","op":{"kind":"join"}}));
        let mirror = |seed: &str| {
            step(json!({"kind":"pattern","value":{
                "layout":{"kind":"mirror","value":{}},
                "seeds":{"kind":"features","features":{"picks":{"kind":"named",
                    "value":[{"target":{"kind":"feature_result","value":seed}}]}}}}}))
        };
        // The mirror takes the identity `id` at its position before the hole.
        let behind = |seed: &str, id: &str| {
            let mut design = plan(vec![block(), join.clone(), mirror(seed)]);
            design.final_body_count = Some(1);
            let at = design.positions.remove("step2").unwrap();
            let row = design.features.remove("step2").unwrap();
            design.positions.insert(id.to_owned(), at);
            design.owners.insert(id.to_owned(), None);
            design.features.insert(id.to_owned(), row);
            sole_body_without_state("hole", &design)
        };
        assert!(behind("step1", "creo:model:feature#107"));
        // A mirrored new body, a seed that is not there, and another source are not counted.
        assert!(!behind("step0", "creo:model:feature#107"));
        assert!(!behind("missing", "creo:model:feature#107"));
        assert!(!behind("step1", "f3d:model:feature#107"));
    }

    #[test]
    fn a_stored_state_and_the_saved_bodies_decide_over_the_timeline() {
        let mut one = plan(vec![block()]);
        assert!(sole_body_without_state("hole", &one));
        one.final_body_count = Some(2);
        assert!(!sole_body_without_state("hole", &one));
        one.final_body_count = Some(1);
        assert!(sole_body_without_state("hole", &one));
        one.input_topologies = vec![json!({"input_of":"hole","bodies":["a","b"]})];
        assert!(!sole_body_without_state("hole", &one));
        assert!(!sole_body_without_state("hole", &plan(Vec::new())));
        assert!(!sole_body_without_state(
            "hole",
            &plan(vec![block(), block()])
        ));
    }

    #[test]
    fn a_cut_that_may_split_the_body_needs_the_saved_count() {
        let cut = extrude(json!({"kind":"apply","op":{"kind":"cut"}}));
        let mut design = plan(vec![block(), cut]);
        assert!(!sole_body_without_state("hole", &design));
        design.final_body_count = Some(1);
        assert!(sole_body_without_state("hole", &design));
        design.final_body_count = Some(2);
        assert!(!sole_body_without_state("hole", &design));
        let round = step(json!({"kind":"fillet"}));
        assert!(sole_body_without_state("hole", &plan(vec![block(), round])));
    }

    #[test]
    fn a_later_step_that_joins_or_removes_a_piece_leaves_the_split_open() {
        let apply = |op: &str| extrude(json!({"kind":"apply","op":{"kind":op}}));
        let behind = |earlier: Vec<Value>, later: Value| {
            let mut design = plan(earlier);
            design.final_body_count = Some(1);
            let at = design.positions.len();
            design.positions.insert("later".to_owned(), at);
            design.owners.insert("later".to_owned(), None);
            design
                .features
                .insert("later".to_owned(), Box::leak(Box::new(later)));
            sole_body_without_state("hole", &design)
        };
        // Two pieces before the hole can be one body again, or one of them can be gone.
        for op in ["join", "cut", "intersect"] {
            assert!(!behind(vec![block(), apply("cut")], apply(op)), "{op}");
            // One body before the hole stays one, whatever follows.
            assert!(behind(vec![block()], apply(op)), "{op}");
        }
        let unknown = step(json!({"kind":"native"}));
        assert!(!behind(vec![block(), apply("cut")], unknown));
        // These neither join pieces nor remove one.
        for kind in ["fillet", "chamfer", "sketch"] {
            let later = step(json!({ "kind": kind }));
            assert!(behind(vec![block(), apply("cut")], later), "{kind}");
        }
        // A later hole can remove a piece that a cut or join left. Holes alone are assumed
        // not to leave a piece that another hole removes.
        let hole = || step(json!({"kind":"hole","value":{}}));
        for op in ["join", "cut", "intersect"] {
            assert!(!behind(vec![block(), apply(op)], hole()), "{op}");
        }
        assert!(behind(vec![block(), hole()], hole()));
        assert!(!behind(vec![block(), apply("cut"), hole()], hole()));
        let mut skipped = hole();
        skipped["suppressed"]["value"] = json!(true);
        assert!(behind(vec![block(), apply("cut")], skipped));
        let mut inactive = apply("join");
        inactive["suppressed"]["value"] = json!(true);
        assert!(behind(vec![block(), apply("cut")], inactive));
    }

    fn unread(op: &str) -> Value {
        json!({"kind":"apply","op":{"kind":op},
            "targets":{"kind":"selected","at":{"kind":"input"},"picks":{"kind":"unread"}}})
    }

    /// A plan of `earlier` steps and `own` after them, with `saved` solids in the source.
    fn consumer(earlier: Vec<Value>, own: &Value, saved: usize) -> Plan<'_> {
        let mut design = plan(earlier);
        design
            .features
            .insert("hole".to_owned(), Box::leak(Box::new(own.clone())));
        design.final_body_count = Some(saved);
        design
    }

    fn takes(design: &Plan) -> bool {
        let output = design.features["hole"]
            .pointer("/definition/operation/value/output")
            .unwrap();
        takes_sole_body(output, "hole", design)
    }

    #[test]
    fn an_unread_boolean_takes_the_only_body() {
        for op in ["join", "cut", "intersect"] {
            let own = extrude(unread(op));
            assert!(takes(&consumer(vec![block()], &own, 1)), "{op}");
            assert!(!takes(&consumer(vec![block(), block()], &own, 2)), "{op}");
            assert!(!takes(&consumer(Vec::new(), &own, 1)), "{op}");
            let mut stored = consumer(vec![block()], &own, 1);
            stored.input_topologies = vec![json!({"input_of":"hole","bodies":["a","b"]})];
            assert!(!takes(&stored), "{op}");
        }
        let join = extrude(unread("join"));
        let design = consumer(vec![block()], &join, 1);
        let output = json!({"boolean": unread("join")});
        assert_eq!(
            settle_sole_body(&output, "hole", &design),
            json!({"boolean":{"kind":"apply","op":{"kind":"join"}}})
        );
        let sheet = json!({"body":{"kind":"sheet"},"boolean": unread("join")});
        assert_eq!(settle_sole_body(&sheet, "hole", &design), sheet);
    }

    #[test]
    fn after_a_possible_split_a_join_needs_the_saved_count_and_a_cut_stays_unread() {
        let boss = extrude(unread("join"));
        let earlier = vec![block(), boss.clone()];
        assert!(takes(&consumer(earlier.clone(), &boss, 1)));
        assert!(!takes(&consumer(earlier.clone(), &boss, 2)));
        for op in ["cut", "intersect"] {
            assert!(!takes(&consumer(earlier.clone(), &extrude(unread(op)), 1)));
        }
    }

    #[test]
    fn sweeps_and_lofts_count_like_extrudes_and_a_sheet_step_proves_nothing() {
        let join = extrude(unread("join"));
        for (kind, key) in [("sweep", "section"), ("loft", "sections")] {
            let step_of = |boolean: Value| {
                step(json!({"kind":kind,"value":{key:{},"output":{"boolean":boolean}}}))
            };
            let first = step_of(json!({"kind":"new_body"}));
            assert!(takes(&consumer(vec![first], &join, 1)), "{kind}");
            let own = step_of(unread("join"));
            assert!(takes(&consumer(vec![block()], &own, 1)), "{kind}");
            assert!(!takes(&consumer(vec![block()], &own, 2)), "{kind}");
        }
        let mut sheet = block();
        sheet["definition"]["operation"]["value"]["output"]["body"] = json!({"kind":"sheet"});
        assert!(!takes(&consumer(vec![sheet], &join, 1)));
    }

    #[test]
    fn after_a_possible_split_each_of_several_bodies_has_to_state_a_solid() {
        let cut = extrude(json!({"kind":"apply","op":{"kind":"cut"}}));
        let mut unstated = block();
        unstated["definition"]["operation"]["value"]["output"] =
            json!({"boolean":{"kind":"new_body"}});
        // A later one may be a surface that no saved body shows, which would let the count
        // of the saved bodies stand for a second piece.
        for (later, proven) in [(unstated.clone(), false), (block(), true)] {
            let mut design = plan(vec![block(), cut.clone()]);
            let at = design.positions.len();
            design.positions.insert("later".to_owned(), at);
            design.owners.insert("later".to_owned(), None);
            design
                .features
                .insert("later".to_owned(), Box::leak(Box::new(later)));
            design.final_body_count = Some(2);
            assert_eq!(sole_body_without_state("hole", &design), proven);
        }
        // The only body of the design has no other step to make up for a second piece.
        let mut alone = plan(vec![unstated.clone(), cut]);
        alone.final_body_count = Some(1);
        assert!(sole_body_without_state("hole", &alone));
        alone.final_body_count = Some(2);
        assert!(!sole_body_without_state("hole", &alone));
        // With no split there is no piece to make up for.
        assert!(sole_body_without_state("hole", &plan(vec![unstated])));
    }

    #[test]
    fn a_later_sweep_or_loft_keeps_the_pieces_only_as_a_new_body() {
        for family in ["sweep", "loft"] {
            for (boolean, kept) in [
                (json!({"kind":"new_body"}), true),
                (json!({"kind":"apply","op":{"kind":"join"}}), false),
            ] {
                let later = step(json!({"kind":family,"value":{"output":{"boolean":boolean}}}));
                // The plan ends with a hole, which the `holes_only` argument lets through.
                let design = plan(vec![block(), later]);
                assert_eq!(later_steps_keep_pieces(0, true, &design), kept, "{family}");
            }
        }
    }

    #[test]
    fn an_unknown_step_or_a_part_cut_out_of_a_design_proves_nothing() {
        let unknown = step(json!({"kind":"native"}));
        assert!(!sole_body_without_state(
            "hole",
            &plan(vec![block(), unknown])
        ));
        let mut sheet = block();
        sheet["definition"]["operation"]["value"]["output"]["body"] = json!({"kind":"sheet"});
        // A surface is no body, before the hole or after it.
        assert!(!sole_body_without_state("hole", &plan(vec![sheet.clone()])));
        let cut = extrude(json!({"kind":"apply","op":{"kind":"cut"}}));
        // A second solid block accounts for the second saved body; a surface does not.
        for (later, proven) in [(sheet, false), (block(), true)] {
            let mut design = plan(vec![block(), cut.clone()]);
            let at = design.positions.len();
            design.positions.insert("later".to_owned(), at);
            design.owners.insert("later".to_owned(), None);
            design
                .features
                .insert("later".to_owned(), Box::leak(Box::new(later)));
            design.final_body_count = Some(2);
            assert_eq!(sole_body_without_state("hole", &design), proven);
        }
        // A general body can be a solid the steps do not explain, or a piece of a split one.
        let mut general = plan(vec![block()]);
        general.final_body_count = Some(0);
        general.saved_general_count = 1;
        assert!(sole_body_without_state("hole", &general));
        general.final_body_count = Some(1);
        assert!(!sole_body_without_state("hole", &general));
        let mut split = plan(vec![block(), cut.clone()]);
        split.final_body_count = Some(1);
        split.saved_general_count = 1;
        assert!(!sole_body_without_state("hole", &split));
        // A saved sheet can come from a step that states no result form.
        let mut formless = block();
        formless["definition"]["operation"]["value"]["output"]
            .as_object_mut()
            .unwrap()
            .remove("body");
        let mut open = plan(vec![formless.clone(), cut.clone()]);
        open.final_body_count = Some(1);
        assert!(sole_body_without_state("hole", &open));
        open.saves_sheet = true;
        assert!(!sole_body_without_state("hole", &open));
        let mut stated = plan(vec![block(), cut.clone()]);
        stated.final_body_count = Some(1);
        stated.saves_sheet = true;
        assert!(sole_body_without_state("hole", &stated));
        // Beside a saved sheet, neither a later surface nor a later step that states no result
        // form makes up the count of two saved solids.
        let mut surface = block();
        surface["definition"]["operation"]["value"]["output"]["body"] = json!({"kind":"sheet"});
        for later in [surface, formless.clone()] {
            let mut design = plan(vec![formless.clone(), cut.clone()]);
            let at = design.positions.len();
            design.positions.insert("later".to_owned(), at);
            design.owners.insert("later".to_owned(), None);
            design
                .features
                .insert("later".to_owned(), Box::leak(Box::new(later)));
            design.final_body_count = Some(2);
            design.saves_sheet = true;
            assert!(!sole_body_without_state("hole", &design));
        }
        let mut part = plan(vec![block()]);
        part.split_out = true;
        assert!(!sole_body_without_state("hole", &part));
    }
}

#[cfg(test)]
mod stated_refusal_tests {
    use super::*;

    fn refusal(key: &str, value: Value) -> String {
        refuse_stated(&json!({ key: value }), &[], &[]).unwrap_err()
    }

    #[test]
    fn a_refused_operand_shows_its_keyword_tag_or_boolean() {
        let longest = "a".repeat(40);
        for (value, shown) in [
            (json!("mutual"), "mutual"),
            (json!("mode_1"), "mode_1"),
            (
                json!({"kind":"by_tools","value":"synthetic payload"}),
                "by_tools",
            ),
            (json!({"kind":"mutual"}), "mutual"),
            (json!(true), "true"),
            (json!(false), "false"),
            (json!(longest), longest.as_str()),
        ] {
            assert_eq!(
                refusal("mode", value),
                format!("it states mode ({shown}), which is not projected yet")
            );
        }
    }

    #[test]
    fn a_refused_operand_keeps_every_other_value_out() {
        for value in [
            json!("a".repeat(41)),
            json!({"kind":"a".repeat(41)}),
            json!("Bracket"),
            json!("bracket left"),
            json!("synthetic:id#1"),
            json!("m\u{fc}tual"),
            json!("42"),
            json!(42),
            json!(1.5),
            json!(["mutual"]),
            json!({"value":"mutual"}),
            json!({"kind":"Bracket"}),
            json!({"kind":"bracket","name":"synthetic"}),
            json!({"kind":{"value":"mutual"}}),
        ] {
            assert_eq!(
                refusal("mode", value.clone()),
                "it states mode, which is not projected yet",
                "{value}"
            );
        }
        // A one-word name or id looks like a keyword; the operand says which it is.
        for key in ["name", "body", "target", "label"] {
            assert_eq!(
                refusal(key, json!("bracket")),
                format!("it states {key}, which is not projected yet")
            );
        }
    }

    #[test]
    fn the_dispatch_names_the_step_kind() {
        let design = json!({"scopes":[{"definition":"part","roots":["root"]}],
            "containers":[{"kind":"ordered","value":{"id":"root","kind":"timeline","members":[]}}]});
        let plan = Plan::new(&design).unwrap();
        let sketches = Sketches::new(&design);
        for (step, named) in [("move_faces", "face move"), ("stored", "stored body")] {
            let reason = project(
                &json!({"kind":step,"value":{"mode":{"kind":"mutual"}}}),
                "synthetic-feature",
                &plan,
                &sketches,
                &Binder::new(&design),
            )
            .unwrap_err();
            assert_eq!(
                reason,
                format!("this {named} states mode (mutual), which is not projected yet")
            );
        }
    }

    #[test]
    fn only_known_steps_and_stated_operand_refusals_are_reworded() {
        let stated = refusal("mode", json!("mutual"));
        assert_eq!(
            name_step(Some("combine"), stated.clone()),
            "this combine states mode (mutual), which is not projected yet"
        );
        for step in [None, Some("Bracket"), Some("place")] {
            assert_eq!(name_step(step, stated.clone()), stated);
        }
        for reason in [
            "it states no extent",
            "its profile has a native selection, which is not projected yet",
        ] {
            assert_eq!(name_step(Some("extrude"), reason.to_owned()), reason);
        }
    }
}

#[cfg(test)]
mod picked_tests;
