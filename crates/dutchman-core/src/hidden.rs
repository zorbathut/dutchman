//! Bodies a design keeps hidden. Fusion keeps unowned consumed or removed bodies; owned
//! hidden bodies remain parts of the design. A FreeCAD document stores the shape of every step of a
//! PartDesign Body (each Pad and Pocket result, its tool shapes) beside the Body's own shape,
//! and shows only the last; cadmpeg marks the others `visible: false`. They are not parts of
//! the design, so they are left out rather than converted as bodies of their own.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

use crate::assembly::strings;
#[cfg(test)]
use crate::assembly::NOT_GEOMETRY;
use crate::{Model, Report, Severity};

/// The arenas a body's B-rep is made of. Only rows of these that hidden bodies alone reach are
/// left out: a sketch, a feature or anything else a hidden body names (a sketch's own wire
/// body is hidden, and its sketch is still the history's) is kept.
const BREP: [&str; 15] = [
    "regions",
    "shells",
    "faces",
    "loops",
    "coedges",
    "edges",
    "vertices",
    "points",
    "surfaces",
    "curves",
    "pcurves",
    "procedural_surfaces",
    "procedural_curves",
    "subds",
    "tessellations",
];

/// Fusion keeps consumed tools and removed bodies outside every component's body list.
/// User-hidden component members remain available, even when their visibility cannot be
/// represented separately by a writer's single geometry import.
pub(crate) fn fusion(model: Model, report: &mut Report) -> Model {
    let owned: BTreeSet<_> = model
        .ir
        .model
        .product_definitions
        .iter()
        .flat_map(|definition| definition.bodies.iter().map(|body| body.as_str()))
        .collect();
    let hidden = model
        .ir
        .geometry
        .bodies
        .iter()
        .filter(|body| body.visible == Some(false) && owned.contains(body.id.as_str()))
        .count();
    if hidden > 0 {
        report.push(Severity::Info, "bodies", format!(
            "{hidden} user-hidden Fusion bodies were kept, marked hidden: SolidCraft 0.42 and newer open them hidden; older releases show a part with both shown and hidden bodies whole"
        ));
    }
    // Fusion needs no visibility rewrite when it has no unowned hidden bodies.
    // Avoid expanding all geometry and native records just to discover that.
    // A mixed namespace still follows the existing FreeCAD container handling.
    if model.ir.native.namespace_any("fcstd").is_none()
        && !model
            .ir
            .geometry
            .bodies
            .iter()
            .any(|body| body.visible == Some(false) && !owned.contains(body.id.as_str()))
    {
        return model;
    }
    match filtered(&model, true) {
        Ok(Some((mut shown, count))) => {
            // Do not later describe a deliberately filtered target as a
            // decoder omission. Truly dangling assignments remain for mapping
            // to diagnose against the decoded model.
            let before: BTreeSet<_> = model
                .ir
                .geometry
                .bodies
                .iter()
                .map(|b| b.id.as_str())
                .chain(model.ir.geometry.faces.iter().map(|f| f.id.as_str()))
                .collect();
            let kept: BTreeSet<String> = shown
                .ir
                .geometry
                .bodies
                .iter()
                .map(|b| b.id.as_str().to_owned())
                .chain(
                    shown
                        .ir
                        .geometry
                        .faces
                        .iter()
                        .map(|f| f.id.as_str().to_owned()),
                )
                .collect();
            shown.ir.model.appearance_bindings.retain(|binding| {
                use cadmpeg_ir::appearance::AppearanceTarget;
                // A state or instance does not describe this definition's current
                // geometry. Leave its specific refusal to appearance mapping.
                if binding.target.path.is_some() || binding.target.state.is_some() {
                    return true;
                }
                let (kind,id) = match &binding.target.entity {
                    AppearanceTarget::Body(id) => ("body",id.as_str()),
                    AppearanceTarget::Face(id) => ("face",id.as_str()),
                    _ => return true,
                };
                if before.contains(id) && !kept.contains(id) {
                    report.push_appearance(crate::AppearanceLoss::Other,format!(
                        "Appearance binding {} to {kind} {id} is left out: its target belongs only to consumed or removed Fusion geometry",binding.id));
                    false
                } else { true }
            });
            report.push(Severity::Info, "bodies", format!(
                "{count} bodies Fusion keeps only as consumed tools or removed bodies were not converted"
            ));
            shown
        }
        Ok(None) => model,
        Err(why) => {
            report.push(
                Severity::Degraded,
                "bodies",
                format!("consumed or removed Fusion bodies converted too, as {why}"),
            );
            model
        }
    }
}

/// `model` without its hidden bodies and the geometry only they reach, with how many were
/// left out; `None` when visibility is unchanged, or nothing but hidden bodies remain
/// (then it converts as stored). Ancestor visibility is propagated to occurrences; history,
/// structure and parameters are kept.
pub(crate) fn shown(model: &Model) -> Result<Option<(Model, usize)>, String> {
    filtered(model, false)
}

fn filtered(model: &Model, fusion: bool) -> Result<Option<(Model, usize)>, String> {
    // The wire document is several times the model's size: `plan` drops it before the model
    // is copied, so the document and the copy are never held together.
    let Some(Plan {
        concealed,
        hidden_ids,
        unreached,
    }) = plan(model, fusion)?
    else {
        return Ok(None);
    };
    let hidden = hidden_ids.len();
    let ir = {
        let keep = |id: &str| !unreached.contains(id);
        let mut ir = model.ir.clone();
        for occurrence in &mut ir.model.occurrences {
            if concealed.contains(occurrence.id.as_str()) {
                occurrence.visible = Some(false);
            }
        }
        ir.geometry
            .bodies
            .retain(|body| !hidden_ids.contains(body.id.as_str()));
        crate::ir_retain::retain_geometry(&mut ir.geometry, &keep);
        ir.model.tessellations.retain(|row| {
            !unreached.contains(cadmpeg_ir::schema::ArenaRecord::record_identity(row))
        });
        ir
    };
    Ok(Some((
        Model {
            ir,
            fidelity: model.fidelity.clone(),
            name: model.name.clone(),
            source_file: model.source_file.clone(),
            assembly: model.assembly.clone(),
            // The shown bodies are a subset of the file's: restate them.
            source_step: None,
            configuration_geometry: model.configuration_geometry.clone(),
            preview: None,
            linked_copies: model.linked_copies.clone(),
            merge_bodies: model.merge_bodies,
            openscad: model.openscad.clone(),
        },
        hidden,
    )))
}

/// What `filtered` changes: the occurrences to hide, the hidden bodies, the input edges to
/// store and the geometry only the hidden bodies reach.
struct Plan {
    concealed: BTreeSet<String>,
    hidden_ids: BTreeSet<String>,
    unreached: BTreeSet<String>,
}

/// `None` when `filtered` leaves the model as it is.
fn plan(model: &Model, fusion: bool) -> Result<Option<Plan>, String> {
    let bodies = &model.ir.geometry.bodies;
    let mut document = crate::ir_wire::model_to_value(&model.ir).map_err(|err| err.to_string())?;
    // FreeCAD hides what a hidden container holds. Other formats say each body's and each
    // occurrence's own visibility, and the assembly writer keeps hidden occurrences hidden.
    let freecad = document.pointer("/native/fcstd").is_some();
    let concealed = if freecad {
        propagate_visibility(&mut document)
    } else {
        BTreeSet::new()
    };
    let visibility_changed = !concealed.is_empty();
    let owned: BTreeSet<&str> = listed(document.pointer("/model/product_definitions"))
        .iter()
        .flat_map(|definition| listed(definition.get("bodies")))
        .filter_map(Value::as_str)
        .collect();
    let hidden_ids = if freecad && !fusion {
        let mut placed = serde_json::json!({
            "product_definitions": document.pointer("/model/product_definitions"),
            "occurrences": document.pointer("/model/occurrences")
        });
        crate::assembly::products::project(&mut placed)?;
        hidden_bodies(&document, &placed)
    } else {
        listed(document.pointer("/geometry/bodies"))
            .iter()
            .filter(|body| body.get("visible").and_then(Value::as_bool) == Some(false))
            .filter_map(|body| body.get("id").and_then(Value::as_str))
            .filter(|id| !fusion || !owned.contains(id))
            .map(str::to_owned)
            .collect()
    };
    let hidden = hidden_ids.len();
    if (hidden == 0 && !visibility_changed) || (!fusion && hidden == bodies.len()) {
        return Ok(None);
    }
    let wire = document
        .get("geometry")
        .and_then(Value::as_object)
        .ok_or("the model is malformed")?;
    let tessellations = listed(document.pointer("/model/tessellations"));
    let shown_rows: Vec<&Value> = listed(wire.get("bodies"))
        .iter()
        .filter(|body| {
            !hidden_ids.contains(body.get("id").and_then(Value::as_str).unwrap_or_default())
        })
        .collect();
    let geometry: BTreeSet<&str> = wire
        .iter()
        .filter(|(arena, _)| BREP.contains(&arena.as_str()))
        .flat_map(|(_, rows)| listed(Some(rows)))
        .chain(tessellations)
        .filter_map(|row| row.get("id").and_then(Value::as_str))
        .collect();
    let rows: std::collections::BTreeMap<&str, &Value> = wire
        .values()
        .flat_map(|rows| listed(Some(rows)))
        .chain(tessellations)
        .filter_map(|row| Some((row.get("id").and_then(Value::as_str)?, row)))
        .collect();
    // A procedural construction names the curve or surface it constructs, not the other way
    // round: reaching the carrier reaches its construction (a trimmed curve's basis, say).
    let mut constructions: std::collections::BTreeMap<&str, Vec<&Value>> =
        std::collections::BTreeMap::new();
    for (arena, field) in [
        ("procedural_curves", "curve"),
        ("procedural_surfaces", "surface"),
    ] {
        for row in listed(wire.get(arena)) {
            if let Some(carrier) = row.get(field).and_then(Value::as_str) {
                constructions.entry(carrier).or_default().push(row);
            }
        }
    }
    let mut children: BTreeMap<&str, Vec<&Value>> = BTreeMap::new();
    for (arena, key) in [("regions", "body"), ("faces", "shell")] {
        for row in listed(wire.get(arena)) {
            if let Some(parent) = row.get(key).and_then(Value::as_str) {
                children.entry(parent).or_default().push(row);
            }
        }
    }
    // The geometry the shown bodies reach; the rest of the geometry is the hidden bodies'.
    let mut reached: BTreeSet<String> = BTreeSet::new();
    let mut queue: Vec<&Value> = shown_rows;
    while let Some(row) = queue.pop() {
        let mut refs = Vec::new();
        strings(row, &mut refs);
        if let Some(id) = row.get("id").and_then(Value::as_str) {
            for child in children.get(id).into_iter().flatten() {
                if let Some(id) = child.get("id").and_then(Value::as_str) {
                    refs.push(id);
                }
            }
        }
        for reference in refs {
            if geometry.contains(reference) && reached.insert(reference.to_owned()) {
                if let Some(next) = rows.get(reference) {
                    queue.push(next);
                }
                for construction in constructions.get(reference).into_iter().flatten() {
                    if let Some(id) = construction.get("id").and_then(Value::as_str) {
                        if reached.insert(id.to_owned()) {
                            queue.push(construction);
                        }
                    }
                }
            }
        }
    }
    let unreached: BTreeSet<String> = geometry
        .iter()
        .filter(|id| !reached.contains(**id))
        .map(|id| (*id).to_owned())
        .collect();
    Ok(Some(Plan {
        concealed,
        hidden_ids,
        unreached,
    }))
}

/// A definition used in any shown occurrence remains available. A hidden occurrence hides
/// its descendants, even when their own visibility is explicitly true.
pub(crate) fn hidden_bodies(document: &Value, model: &Value) -> BTreeSet<String> {
    let mut hidden: BTreeSet<String> = listed(document.pointer("/geometry/bodies"))
        .iter()
        .filter(|body| body.get("visible").and_then(Value::as_bool) == Some(false))
        .filter_map(|body| body.get("id").and_then(Value::as_str).map(str::to_owned))
        .collect();
    let concealed_objects = hidden_objects(document);
    let mut inherited = BTreeSet::new();
    for feature in listed(document.pointer("/model/features")) {
        if feature
            .get("native_ref")
            .and_then(Value::as_str)
            .is_some_and(|id| concealed_objects.contains(id))
        {
            inherited.extend(
                listed(feature.get("outputs"))
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned),
            );
        }
    }
    let occurrences = listed(model.get("occurrences"));
    let concealed = concealed_occurrences(model, &concealed_objects);
    let mut shown_definitions = BTreeSet::new();
    let mut hidden_definitions = BTreeSet::new();
    for occurrence in occurrences {
        let Some(definition) = occurrence
            .pointer("/prototype/definition")
            .and_then(Value::as_str)
        else {
            continue;
        };
        if occurrence
            .get("id")
            .and_then(Value::as_str)
            .is_some_and(|id| concealed.contains(id))
        {
            hidden_definitions.insert(definition);
        } else {
            shown_definitions.insert(definition);
        }
    }
    for definition in listed(model.get("product_definitions")) {
        if definition
            .get("id")
            .and_then(Value::as_str)
            .is_some_and(|id| hidden_definitions.contains(id) && !shown_definitions.contains(id))
        {
            hidden.extend(
                listed(definition.get("bodies"))
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned),
            );
        }
    }
    let shown_bodies: BTreeSet<&str> = listed(model.get("product_definitions"))
        .iter()
        .filter(|definition| {
            definition
                .get("id")
                .and_then(Value::as_str)
                .is_some_and(|id| shown_definitions.contains(id))
        })
        .flat_map(|definition| listed(definition.get("bodies")))
        .filter_map(Value::as_str)
        .collect();
    hidden.extend(
        inherited
            .into_iter()
            .filter(|id| !shown_bodies.contains(id.as_str())),
    );
    let bodies: BTreeSet<&str> = listed(document.pointer("/geometry/bodies"))
        .iter()
        .filter_map(|body| body.get("id").and_then(Value::as_str))
        .collect();
    hidden.retain(|id| bodies.contains(id.as_str()));
    hidden
}

pub(crate) fn concealed_occurrences<'a>(
    model: &'a Value,
    concealed_objects: &BTreeSet<&str>,
) -> BTreeSet<&'a str> {
    let occurrences = listed(model.get("occurrences"));
    let mut children: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    let mut concealed = BTreeSet::new();
    let mut queue = Vec::new();
    for occurrence in occurrences {
        let Some(id) = occurrence.get("id").and_then(Value::as_str) else {
            continue;
        };
        if let Some(parent) = occurrence
            .pointer("/parent/occurrence")
            .and_then(Value::as_str)
        {
            children.entry(parent).or_default().push(id);
        }
        if occurrence.get("visible").and_then(Value::as_bool) == Some(false)
            || occurrence
                .get("native_ref")
                .and_then(Value::as_str)
                .is_some_and(|id| concealed_objects.contains(id))
        {
            queue.push(id);
        }
    }
    while let Some(id) = queue.pop() {
        if concealed.insert(id) {
            queue.extend(children.get(id).into_iter().flatten().copied());
        }
    }
    concealed
}

fn propagate_visibility(document: &mut Value) -> BTreeSet<String> {
    let objects = hidden_objects(document);
    let concealed: BTreeSet<String> =
        concealed_occurrences(document.get("model").unwrap_or(&Value::Null), &objects)
            .into_iter()
            .map(str::to_owned)
            .collect();
    let Some(occurrences) = document
        .pointer_mut("/model/occurrences")
        .and_then(Value::as_array_mut)
    else {
        return BTreeSet::new();
    };
    let mut changed = BTreeSet::new();
    for occurrence in occurrences {
        let Some(id) = occurrence
            .get("id")
            .and_then(Value::as_str)
            .map(str::to_owned)
        else {
            continue;
        };
        if concealed.contains(id.as_str())
            && occurrence.get("visible").and_then(Value::as_bool) != Some(false)
        {
            if let Some(fields) = occurrence.as_object_mut() {
                fields.insert("visible".to_owned(), Value::Bool(false));
                changed.insert(id);
            }
        }
    }
    changed
}

/// cadmpeg retains decoded container membership and GUI properties even for a container
/// with no shape. Use those records, never source XML, to propagate visibility to its shapes.
fn hidden_objects(document: &Value) -> BTreeSet<&str> {
    let native = document.pointer("/native/fcstd").unwrap_or(&Value::Null);
    let providers: BTreeMap<&str, &str> = listed(native.get("gui_view_providers"))
        .iter()
        .filter_map(|row| Some((row.get("id")?.as_str()?, row.get("object")?.as_str()?)))
        .collect();
    let mut visibility = BTreeMap::new();
    for (arena, gui) in [("properties", false), ("gui_properties", true)] {
        for property in listed(native.get(arena)) {
            if property.get("name").and_then(Value::as_str) != Some("Visibility")
                || property.get("type_name").and_then(Value::as_str) != Some("App::PropertyBool")
            {
                continue;
            }
            let owner = property.get("owner").and_then(Value::as_str);
            let owner = if gui {
                owner.and_then(|id| providers.get(id).copied())
            } else {
                owner
            };
            let value = listed(property.get("values"))
                .iter()
                .find(|value| value.get("tag").and_then(Value::as_str) == Some("Bool"))
                .and_then(|value| value.pointer("/attributes/value"))
                .and_then(Value::as_str);
            if let (Some(owner), Some(value @ ("true" | "false" | "0" | "1"))) = (owner, value) {
                visibility.insert(owner, matches!(value, "true" | "1"));
            }
        }
    }
    let containers: BTreeSet<&str> = listed(native.get("objects"))
        .iter()
        .filter(|row| {
            matches!(
                row.get("type_name").and_then(Value::as_str),
                Some("PartDesign::Body" | "App::Part" | "App::DocumentObjectGroup")
            )
        })
        .filter_map(|row| row.get("id").and_then(Value::as_str))
        .collect();
    let mut children: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for property in listed(native.get("properties")) {
        let Some(owner) = property
            .get("owner")
            .and_then(Value::as_str)
            .filter(|id| containers.contains(id))
        else {
            continue;
        };
        if property.get("name").and_then(Value::as_str) == Some("Group") {
            for link in listed(property.get("links")) {
                if link.get("document").is_none_or(Value::is_null) {
                    if let Some(child) = link.get("object").and_then(Value::as_str) {
                        children.entry(owner).or_default().push(child);
                    }
                }
            }
        }
    }
    let mut hidden = BTreeSet::new();
    let mut queue: Vec<&str> = visibility
        .into_iter()
        .filter_map(|(id, visible)| (!visible).then_some(id))
        .collect();
    while let Some(id) = queue.pop() {
        if hidden.insert(id) {
            queue.extend(children.get(id).into_iter().flatten().copied());
        }
    }
    hidden
}

fn listed(value: Option<&Value>) -> &[Value] {
    value
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::collections::BTreeMap;
    use std::path::Path;

    use serde_json::json;

    use super::*;
    use crate::{Format, Report};

    #[test]
    fn consumed_geometry_appearance_targets_are_not_reported_as_decoder_omissions() {
        let mut model = two_cubes(Some(false));
        let mut wire = crate::ir_wire::to_value(&model.ir).unwrap();
        let body = wire["geometry"]["bodies"][1]["id"].clone();
        let face = wire["geometry"]["faces"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["id"].as_str().unwrap().ends_with("~copy"))
            .unwrap()["id"]
            .clone();
        wire["model"]["appearances"] = json!([{"id": "synthetic:test:appearance#red", "base_color": {"r":1.0,"g":0.0,"b":0.0,"a":1.0}, "properties": {}, "textures": []}]);
        wire["model"]["appearance_bindings"] = json!([
            {"id": "synthetic:test:binding#body", "target": {"entity": {"kind":"body","value":body}}, "appearance": "synthetic:test:appearance#red", "channels": {}},
            {"id": "synthetic:test:binding#face", "target": {"entity": {"kind":"face","value":face}}, "appearance": "synthetic:test:appearance#red", "channels": {}},
            {"id": "synthetic:test:binding#missing", "target": {"entity": {"kind":"face","value":"synthetic:test:face#missing"}}, "appearance": "synthetic:test:appearance#red", "channels": {}}
        ]);
        *model.ir = crate::test_products::read(&wire);
        let mut report = Report::default();
        let shown = fusion(model, &mut report);
        assert_eq!(shown.ir.geometry.bodies.len(), 1);
        assert_eq!(shown.ir.model.appearance_bindings.len(), 1);
        assert!(shown.ir.model.appearance_bindings[0]
            .id
            .as_str()
            .ends_with("#missing"));
        let notes: Vec<_> = report
            .losses()
            .iter()
            .filter(|l| l.subject == "appearance")
            .collect();
        assert_eq!(notes.len(), 2);
        assert!(notes
            .iter()
            .all(|loss| loss.code.as_deref() == Some("dutchman/appearance.other")));
        assert!(notes.iter().all(|l| l
            .detail
            .ends_with("its target belongs only to consumed or removed Fusion geometry")));
    }

    /// cadmpeg's example 10 mm cube twice over: the second a copy of every geometry row under
    /// new ids, its body `visible` as given.
    fn two_cubes(second_visible: Option<bool>) -> Model {
        let fixture =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/synthetic_cube.ipt");
        let part = crate::read(Format::InventorPart, &fixture, &mut Report::default()).unwrap();
        let mut wire = crate::ir_wire::to_value(&part.ir).unwrap();
        let model = wire["geometry"].as_object_mut().unwrap();
        let ids: BTreeMap<String, String> = model
            .iter()
            .filter(|(arena, _)| {
                arena.as_str() == "bodies" || !NOT_GEOMETRY.contains(&arena.as_str())
            })
            .flat_map(|(_, rows)| listed(Some(rows)))
            .filter_map(|row| row.get("id").and_then(Value::as_str))
            .map(|id| (id.to_owned(), format!("{id}~copy")))
            .collect();
        fn renamed(value: &Value, ids: &BTreeMap<String, String>) -> Value {
            match value {
                Value::String(s) => json!(ids.get(s).unwrap_or(s)),
                Value::Array(values) => values.iter().map(|v| renamed(v, ids)).collect(),
                Value::Object(fields) => fields
                    .iter()
                    .map(|(k, v)| (k.clone(), renamed(v, ids)))
                    .collect(),
                other => other.clone(),
            }
        }
        for (arena, rows) in model.iter_mut() {
            if arena != "bodies" && NOT_GEOMETRY.contains(&arena.as_str()) {
                continue;
            }
            let rows = rows.as_array_mut().unwrap();
            let copies: Vec<Value> = rows
                .iter()
                .map(|row| {
                    let mut copy = renamed(row, &ids);
                    if arena == "bodies" {
                        match second_visible {
                            Some(visible) => copy["visible"] = json!(visible),
                            None => {
                                if let Some(fields) = copy.as_object_mut() {
                                    fields.remove("visible");
                                }
                            }
                        }
                    }
                    copy
                })
                .collect();
            rows.extend(copies);
        }
        Model {
            ir: crate::test_products::read(&wire).into(),
            ..part
        }
    }

    /// Synthetic final box and a stored cylinder tool, with a cut referring to that tool.
    fn fusion_cut() -> Model {
        let fixture =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/synthetic_cube.ipt");
        let mut model =
            crate::read(Format::InventorPart, &fixture, &mut Report::default()).unwrap();
        let mut wire = crate::ir_wire::to_value(&model.ir).unwrap();
        let m = &mut wire["geometry"];
        let id = |arena: &str, key: usize| format!("test:tool:{arena}#{key}");
        let point = |z: f64| json!({"x": 5.0, "y": 5.0, "z": z});
        let axis = json!({"x": 0.0, "y": 0.0, "z": 1.0});
        let reference = json!({"x": 1.0, "y": 0.0, "z": 0.0});
        for (i, z) in [0.0, 10.0].into_iter().enumerate() {
            m["points"].as_array_mut().unwrap().push(json!({
                "id": id("point", i), "position": {"x": 7.0, "y": 5.0, "z": z}}));
            m["vertices"].as_array_mut().unwrap().push(json!({
                "id": id("vertex", i), "point": id("point", i)}));
            m["curves"].as_array_mut().unwrap().push(json!({"id": id("curve", i), "geometry": {"kind":"solved", "value": {"kind": "circle", "center": point(z),
                    "axis": axis, "ref_direction": reference, "radius": 2.0}}}));
            m["edges"].as_array_mut().unwrap().push(json!({"id": id("edge", i), "carrier": {"curve": id("curve", i), "param_range": [0.0, std::f64::consts::TAU]}, "ends": {"start": id("vertex", i), "end": id("vertex", i)}}));
            m["surfaces"].as_array_mut().unwrap().push(json!({"id": id("surface", i), "geometry": {"kind":"solved", "value": {"kind": "plane", "origin": point(z),
                    "normal": axis, "u_axis": reference}}}));
            for (key, face, forward) in [(i, i, i == 1), (i + 2, 2, i == 0)] {
                m["coedges"].as_array_mut().unwrap().push(json!({
                    "id": id("coedge", key), "owner_loop": id("loop", key),
                    "edge": id("edge", i), "radial_next": id("coedge", if key < 2 {key + 2} else {key - 2}),
                    "sense": if forward {"forward"} else {"reversed"}, "pcurves": []}));
                m["loops"].as_array_mut().unwrap().push(json!({
                    "id": id("loop", key), "face": id("face", face),
                    "boundary": {"kind": "ring", "coedges": [id("coedge", key)], "vertex_uses": []}}));
            }
        }
        m["surfaces"].as_array_mut().unwrap().push(json!({"id": id("surface", 2), "geometry": {"kind":"solved", "value": {"kind": "cylinder", "origin": point(0.0),
                "axis": axis, "ref_direction": reference, "radius": 2.0}}}));
        for i in 0..3 {
            m["faces"].as_array_mut().unwrap().push(json!({
                "id": id("face", i), "shell": id("shell", 0), "surface": id("surface", i),
                "sense": if i == 0 {"reversed"} else {"forward"},
                "loops": {"kind": "unspecified", "loops": if i == 2 {
                    vec![id("loop", 2), id("loop", 3)]
                } else {vec![id("loop", i)]}}}));
        }
        m["shells"].as_array_mut().unwrap().push(json!({
            "id": id("shell", 0), "region": id("region", 0),
            "members": []}));
        m["regions"].as_array_mut().unwrap().push(json!({
            "id": id("region", 0), "body": id("body", 0), "shells": [id("shell", 0)]}));
        m["bodies"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id": id("body", 0), "kind": "solid", "visible": false}));
        let target = m["bodies"][0]["id"].clone();
        let m = &mut wire["model"];
        m["product_definitions"] = json!([{"id": "test:model:component#box", "kind": "part", "bodies": [target], "bom_properties": {}}]);
        m["features"] = json!([{"id": "test:model:feature#cut", "ordinal": 0, "suppressed": false, "outputs": [target], "definition": {"kind": "operation", "value": {"kind": "combine", "value": {"op": "cut", "keep_tools": false, "operands": {"target": {"kind": "bodies", "value": [target]},
                    "tools": {"kind": "bodies", "value": [id("body", 0)]}}, "destination": "target_component"}}}, "dependencies": [], "source_properties": {}, "source_content": []}]);
        *model.ir = crate::test_products::read(&wire);
        model
    }

    #[test]
    fn fusion_without_removed_bodies_keeps_the_whole_model() {
        let mut model = two_cubes(None);
        model.source_step = Some("stored source".to_owned());
        assert!(filtered(&model, true).unwrap().is_none());
        let expected = crate::ir_wire::to_value(&model.ir).unwrap();
        let mut report = Report::default();
        let kept = fusion(model, &mut report);
        assert_eq!(crate::ir_wire::to_value(&kept.ir).unwrap(), expected);
        assert_eq!(kept.source_step.as_deref(), Some("stored source"));
        assert!(report.losses().is_empty());
    }

    #[test]
    fn fusion_user_hidden_component_members_are_kept() {
        let mut model = fusion_cut();
        let mut wire = crate::ir_wire::to_value(&model.ir).unwrap();
        let tool = wire["geometry"]["bodies"][1]["id"].clone();
        wire["model"]["product_definitions"][0]["bodies"]
            .as_array_mut()
            .unwrap()
            .push(tool);
        *model.ir = crate::test_products::read(&wire);
        let mut report = Report::default();
        let kept = fusion(model, &mut report);
        assert_eq!(kept.ir.geometry.bodies.len(), 2);
        assert_eq!(kept.ir.geometry.faces.len(), 9);
        assert_eq!(report.losses().len(), 1);
        assert_eq!(report.losses()[0].severity, Severity::Info);
        assert!(report.losses()[0].detail.contains("user-hidden"));
    }

    #[test]
    fn fusion_hidden_bodies_owned_by_placed_assembly_parts_are_kept() {
        let mut model = fusion_cut();
        let mut wire = crate::ir_wire::to_value(&model.ir).unwrap();
        let tool = wire["geometry"]["bodies"][1]["id"].clone();
        wire["model"]["product_definitions"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id": "test:model:component#tool", "kind": "part", "bodies": [tool], "bom_properties": {}}));
        wire["model"]["occurrences"] = json!([{
            "id": "test:model:occurrence#tool", "ordinal": 0,
            "prototype": {"kind": "local", "definition": "test:model:component#tool"},
            "parent": {"kind": "root"}, "transform": crate::placement::IDENTITY,
            "scale": [1, 1, 1], "visible": false}]);
        *model.ir = crate::test_products::read(&wire);
        let definitions = model.ir.model.product_definitions.clone();
        let mut report = Report::default();
        let kept = fusion(model, &mut report);
        assert_eq!(kept.ir.geometry.bodies.len(), 2);
        assert_eq!(kept.ir.model.occurrences.len(), 1);
        assert!(report
            .losses()
            .iter()
            .all(|loss| !loss.detail.contains("not converted")));
        // Component membership is protected even when the occurrence itself is hidden.
        // The two component definitions plus the file definition that owns the placement.
        assert_eq!(kept.ir.model.product_definitions, definitions);
        let ids: Vec<_> = kept
            .ir
            .model
            .product_definitions
            .iter()
            .map(|definition| definition.id.as_str())
            .collect();
        assert!(ids.contains(&"test:model:component#box"), "{ids:?}");
        assert!(ids.contains(&"test:model:component#tool"), "{ids:?}");
        assert!(kept
            .ir
            .model
            .product_definitions
            .iter()
            .any(|definition| matches!(
                definition.storage,
                cadmpeg_ir::products::Storage::File { source: None, .. }
            )));
    }

    #[test]
    fn decoded_container_membership_propagates_gui_visibility() {
        let document = json!({"native": {"fcstd": {
            "objects": [{"id": "Part", "type_name": "App::Part"},
                {"id": "Body", "type_name": "PartDesign::Body"}],
            "gui_view_providers": [{"id": "part-view", "object": "Part"},
                {"id": "body-view", "object": "Body"}, {"id": "pad-view", "object": "Pad"}],
            "gui_properties": [
                {"owner": "part-view", "name": "Visibility", "type_name": "App::PropertyBool", "values": [{"tag": "Bool", "attributes": {"value": "false"}}]},
                {"owner": "body-view", "name": "Visibility", "type_name": "App::PropertyBool", "values": [{"tag": "Bool", "attributes": {"value": "true"}}]},
                {"owner": "pad-view", "name": "Visibility", "type_name": "App::PropertyBool", "values": [{"tag": "Bool", "attributes": {"value": "true"}}]}],
            "properties": [
                {"owner": "Part", "name": "Visibility", "type_name": "App::PropertyBool", "values": [{"tag": "Bool", "attributes": {"value": "false"}}]},
                {"owner": "Part", "name": "Group", "links": [{"object": "Body"}]},
                {"owner": "Body", "name": "Group", "links": [{"object": "Pad"}]}]
        }}});
        assert_eq!(
            hidden_objects(&document),
            BTreeSet::from(["Part", "Body", "Pad"])
        );
        let mut own_visibility = document.clone();
        own_visibility["native"]["fcstd"]["gui_properties"][0]["values"][0]["attributes"]
            ["value"] = json!("true");
        assert!(hidden_objects(&own_visibility).is_empty());
        // A cycle is bounded by visited identities rather than the number of paths.
        let mut cycle = document;
        cycle["native"]["fcstd"]["properties"][2]["links"]
            .as_array_mut()
            .unwrap()
            .push(json!({"object": "Part"}));
        assert_eq!(hidden_objects(&cycle).len(), 3);
    }

    #[test]
    fn a_shown_link_keeps_geometry_hidden_in_the_source_container() {
        let document = json!({"geometry": {"bodies": [{"id": "b", "visible": true}]}, "model": {
            "features": [{"native_ref": "Body", "outputs": ["b"]}],
            "product_definitions": [{"id": "part", "kind": "part", "bodies": ["b"], "bom_properties": {}}],
            "occurrences": [
                {"id": "source", "prototype": {"kind": "local", "definition": "part"}, "native_ref": "Body", "ordinal": 0, "scale": [1, 1, 1]},
                {"id": "link", "prototype": {"kind": "local", "definition": "part"}, "native_ref": "Link", "ordinal": 0, "scale": [1, 1, 1]}]
        }, "native": {"fcstd": {
            "objects": [{"id": "Part", "type_name": "App::Part"}],
            "properties": [
                {"owner": "Part", "name": "Visibility", "type_name": "App::PropertyBool", "values": [{"tag": "Bool", "attributes": {"value": "false"}}]},
                {"owner": "Part", "name": "Group", "links": [{"object": "Body"}]}]
        }}});
        assert!(hidden_bodies(&document, &document["model"]).is_empty());
        let mut shown_link = document.clone();
        assert!(!propagate_visibility(&mut shown_link).is_empty());
        assert_eq!(
            shown_link["model"]["occurrences"][0]["visible"],
            json!(false)
        );
        assert!(shown_link["model"]["occurrences"][1]
            .get("visible")
            .is_none());
        assert!(hidden_bodies(&shown_link, &shown_link["model"]).is_empty());
        let mut without_link = document;
        let _ = without_link["model"]["occurrences"]
            .as_array_mut()
            .unwrap()
            .pop();
        assert_eq!(
            hidden_bodies(&without_link, &without_link["model"]),
            BTreeSet::from(["b".to_owned()])
        );
    }

    #[test]
    fn shared_definition_visibility_is_checked_per_insertion() {
        use cadmpeg_ir::ids::{OccurrenceId, ProductDefinitionId};
        use cadmpeg_ir::products::{ExternalDocument, Occurrence, ProductDefinition, Storage};
        let definition =
            |key| ProductDefinitionId::mint(format!("test:visibility:definition#{key}")).unwrap();
        let occurrence =
            |key| OccurrenceId::mint(format!("test:visibility:occurrence#{key}")).unwrap();
        let mut model = two_cubes(Some(true));
        let mut root = ProductDefinition::root(definition("root"), ExternalDocument::default());
        root.bodies = vec![model.ir.geometry.bodies[0].id.clone()];
        root.occurrences = vec![occurrence("hidden"), occurrence("shown")];
        let mut holder = ProductDefinition::new(definition("holder"), Storage::Embedded);
        holder.occurrences = vec![occurrence("child")];
        let mut part = ProductDefinition::new(definition("part"), Storage::Embedded);
        part.bodies = vec![model.ir.geometry.bodies[1].id.clone()];
        model.ir.model.product_definitions = vec![root, holder, part];
        let mut hidden = Occurrence::new(occurrence("hidden"), definition("holder"), None);
        hidden.visible = Some(false);
        let mut child = Occurrence::new(occurrence("child"), definition("part"), None);
        child.visible = Some(true);
        model.ir.model.occurrences = vec![
            hidden,
            Occurrence::new(occurrence("shown"), definition("holder"), None),
            child,
        ];
        let mut wire = crate::ir_wire::to_value(&model.ir).unwrap();
        wire["native"]["fcstd"] = json!({"objects":[{"id":"test:visibility:object#container", "type_name":"App::Part", "name":"Container"}]});
        *model.ir = crate::test_products::read(&wire);
        assert!(
            shown(&model).unwrap().is_none(),
            "the shown insertion keeps its shared geometry"
        );
        // The document states its arenas in id order, so the root is found by its id.
        let root = definition("root");
        let _ = model
            .ir
            .model
            .product_definitions
            .iter_mut()
            .find(|row| row.id == root)
            .unwrap()
            .occurrences
            .pop();
        model
            .ir
            .model
            .occurrences
            .retain(|row| row.id != occurrence("shown"));
        let (filtered, hidden) = shown(&model).unwrap().unwrap();
        assert_eq!(hidden, 1);
        assert_eq!(filtered.ir.geometry.bodies.len(), 1);
        assert_eq!(
            filtered.ir.geometry.bodies[0].id,
            model.ir.geometry.bodies[0].id
        );
        assert_eq!(
            model.ir.geometry.bodies.len(),
            2,
            "the decoded source stays intact"
        );
        let child = occurrence("child");
        assert_eq!(
            model
                .ir
                .model
                .occurrences
                .iter()
                .find(|row| row.id == child)
                .unwrap()
                .visible,
            Some(true)
        );
    }

    #[test]
    fn hidden_ancestors_override_visible_children_but_shown_instances_survive() {
        let mut model = two_cubes(Some(true));
        let mut wire = crate::ir_wire::to_value(&model.ir).unwrap();
        let second = wire["geometry"]["bodies"][1]["id"].clone();
        wire["model"]["product_definitions"] = json!([
            {"id": "test:model:component#container", "kind": "group", "bom_properties": {}, "bodies": []},
            {"id": "test:model:component#nested", "kind": "group", "bom_properties": {}, "bodies": []},
            {"id": "test:model:component#part", "kind": "part", "bodies": [second], "bom_properties": {}},
        ]);
        let occurrence = |id: &str, definition: &str, parent: Value, visible: bool| {
            json!({
            "id": id, "prototype": {"kind": "local", "definition": definition},
            "parent": parent, "ordinal": 0, "transform": crate::placement::IDENTITY,
            "scale": [1, 1, 1], "visible": visible})
        };
        wire["model"]["occurrences"] = json!([
            occurrence(
                "test:model:occurrence#container",
                "test:model:component#container",
                json!({"kind": "root"}),
                false
            ),
            occurrence(
                "test:model:occurrence#nested",
                "test:model:component#nested",
                json!({"kind": "occurrence", "occurrence": "test:model:occurrence#container"}),
                true
            ),
            occurrence(
                "test:model:occurrence#part",
                "test:model:component#part",
                json!({"kind": "occurrence", "occurrence": "test:model:occurrence#nested"}),
                true
            ),
        ]);
        // The filtering policy consumes the neutral occurrence graph, including deeply nested
        // containers. Keep this independent of source-format visibility projection.
        assert!(hidden_bodies(&wire, &wire["model"]).contains(second.as_str().unwrap()));
        wire["model"]["occurrences"]
            .as_array_mut()
            .unwrap()
            .push(occurrence(
                "test:model:occurrence#shown",
                "test:model:component#part",
                json!({"kind": "root"}),
                true,
            ));
        assert!(!hidden_bodies(&wire, &wire["model"]).contains(second.as_str().unwrap()));
        let _ = wire["model"]["occurrences"].as_array_mut().unwrap().pop();
        // Other formats state each occurrence's own visibility, so nothing is propagated.
        *model.ir = crate::test_products::read(&wire);
        assert!(shown(&model).unwrap().is_none());
        wire["native"]["fcstd"] = json!({"objects":[{"id":"test:visibility:object#container", "type_name":"App::Part", "name":"Container"}]});
        *model.ir = crate::test_products::read(&wire);
        let (shown, count) = shown(&model).unwrap().unwrap();
        assert_eq!(count, 1);
        assert_eq!(shown.ir.geometry.bodies.len(), 1);
    }

    #[test]
    fn a_shown_curve_keeps_its_construction_and_basis() {
        let model = two_cubes(Some(false));
        let mut wire = crate::ir_wire::to_value(&model.ir).unwrap();
        let m = wire["geometry"].as_object_mut().unwrap();
        // A subset construction of one shown and one hidden edge curve, each over a basis curve
        // of its own: the construction names the curve, nothing names the construction.
        let mut constructions = Vec::new();
        let mut bases = Vec::new();
        for hidden in [false, true] {
            let edge = m["edges"]
                .as_array()
                .unwrap()
                .iter()
                .find(|e| e["id"].as_str().unwrap().ends_with("~copy") == hidden)
                .unwrap()
                .clone();
            let curve = edge["carrier"]["curve"].as_str().unwrap().to_owned();
            let mut basis = m["curves"]
                .as_array()
                .unwrap()
                .iter()
                .find(|c| c["id"] == json!(curve))
                .unwrap()
                .clone();
            basis["id"] = json!(format!("{curve}:basis"));
            bases.push(basis);
            constructions.push(json!({"id": format!("{curve}:construction"), "curve": curve, "definition": {"kind": "subset", "source": format!("{curve}:basis"),
                    "parameter_range": edge["carrier"]["param_range"], "sense": true}}));
        }
        m["curves"].as_array_mut().unwrap().extend(bases);
        m.insert("procedural_curves".to_owned(), json!(constructions));
        let model = Model {
            ir: crate::test_products::read(&wire).into(),
            ..model
        };
        let (shown, _) = shown(&model).unwrap().unwrap();
        let kept = crate::ir_wire::to_value(&shown.ir).unwrap();
        let ids = |arena: &str| -> Vec<String> {
            listed(kept["geometry"].get(arena))
                .iter()
                .filter_map(|row| row["id"].as_str().map(str::to_owned))
                .collect()
        };
        let procedural = ids("procedural_curves");
        assert_eq!(procedural.len(), 1, "{procedural:?}");
        assert!(!procedural[0].contains("~copy"));
        let curves = ids("curves");
        assert!(curves
            .iter()
            .any(|id| *id == procedural[0].replace(":construction", ":basis")));
        assert!(!curves.iter().any(|id| id.contains("~copy")));
    }

    #[test]
    fn hidden_bodies_and_their_geometry_are_left_out() {
        let model = two_cubes(Some(false));
        assert_eq!(model.ir.geometry.bodies.len(), 2);
        assert_eq!(model.ir.geometry.faces.len(), 12);
        let (shown, hidden) = shown(&model).unwrap().unwrap();
        assert_eq!(hidden, 1);
        assert_eq!(shown.ir.geometry.bodies.len(), 1);
        assert_eq!(shown.ir.geometry.faces.len(), 6);
        assert_eq!(shown.ir.geometry.edges.len(), 12);
        assert_eq!(
            shown.ir.geometry.bodies[0].id,
            model.ir.geometry.bodies[0].id
        );
    }

    #[test]
    fn stored_states_keep_their_base_edges_when_hidden_geometry_is_removed() {
        use crate::design_history::tests::{
            blind, cut, design_only, extrude, feature, feature_id, new_body, square_sketch,
        };
        // The design stores the state before its second feature elsewhere (30 mm along x): the
        // edges a later pick names come from that state, not from the visible geometry.
        let scope = "test:design:product-definition#1";
        let cube = cadmpeg_ir::examples::unit_cube().unwrap();
        let mut earlier = serde_json::to_value(&cube.geometry).unwrap();
        for (arena, path) in [
            ("points", "/position/x"),
            ("curves", "/geometry/value/origin/x"),
            ("surfaces", "/geometry/value/origin/x"),
        ] {
            for row in earlier[arena].as_array_mut().unwrap() {
                if let Some(x) = row.pointer_mut(path) {
                    *x = json!(x.as_f64().unwrap() + 30.0);
                }
            }
        }
        let earlier: Value = serde_json::from_str(
            &earlier
                .to_string()
                .replace("synthetic:cube:", "synthetic:earlier:"),
        )
        .unwrap();
        let mut nothing = earlier.clone();
        for arena in nothing.as_object_mut().unwrap().values_mut() {
            *arena = json!([]);
        }
        let state = |n: u32, feature: u32, records: &Value| {
            json!({"id": format!("test:design:evaluation#{n}"), "scope": scope, "status": "current",
                "of": {"kind": "state", "value": {"kind": "after",
                    "value": {"kind": "feature", "value": feature_id(feature)}}},
                "content": {"base": {"kind": "empty"}, "delta": {"records": records, "removed": [],
                    "names": [], "owners": {}, "members": {}, "instance_bodies": [], "poses": []}}})
        };
        let history = design_only(
            vec![
                feature(1, "Base", extrude(1, Some(blind(5.0)), new_body())),
                feature(2, "Blend", extrude(2, Some(blind(2.0)), cut())),
            ],
            vec![square_sketch(1, 1), square_sketch(2, 2)],
            None,
        );
        let mut document = crate::ir_wire::to_value(&history).unwrap();
        let mut design = document["design"].take();
        design["evaluations"] = json!([state(1, 1, &earlier), state(2, 2, &nothing)]);
        let mut model = two_cubes(Some(false));
        let mut wire = crate::ir_wire::to_value(&model.ir).unwrap();
        wire["design"] = design;
        *model.ir = crate::ir_wire::from_value(wire).unwrap();
        let before = crate::design_history::states::input_topology(&model.ir, &feature_id(2))
            .expect("the state before the second feature");
        let (shown, _) = shown(&model).unwrap().unwrap();
        assert_eq!(shown.ir.geometry.bodies.len(), 1);
        let kept = crate::design_history::states::input_topology(&shown.ir, &feature_id(2))
            .expect("the stored state survives the removal");
        assert_eq!(kept, before);
        assert_eq!(kept["input_of"], feature_id(2));
        assert_eq!(kept["edges"].as_array().unwrap().len(), 12);
        let samples = kept["edge_geometry"].as_array().unwrap();
        assert_eq!(samples.len(), 12);
        assert!(samples
            .iter()
            .all(|sample| sample["interior"]["x"].as_f64().is_some_and(|x| x >= 29.0)));
    }

    #[test]
    fn structure_naming_a_hidden_body_still_reads() {
        let mut model = two_cubes(Some(false));
        let mut wire = crate::ir_wire::to_value(&model.ir).unwrap();
        let ids: Vec<Value> = listed(wire["geometry"].get("bodies"))
            .iter()
            .map(|body| body["id"].clone())
            .collect();
        wire["model"]["product_definitions"] = json!([{"id": "fcstd:model:component#body", "kind": "part", "label": "Body", "bodies": ids, "bom_properties": {}}]);
        *model.ir = crate::test_products::read(&wire);
        let (shown, _) = shown(&model).unwrap().unwrap();
        assert_eq!(shown.ir.geometry.bodies.len(), 1);
    }

    #[test]
    fn bodies_shown_or_unstated_are_all_kept() {
        assert!(shown(&two_cubes(Some(true))).unwrap().is_none());
        assert!(shown(&two_cubes(None)).unwrap().is_none());
    }

    #[test]
    fn a_design_hiding_every_body_converts_as_stored() {
        let mut model = two_cubes(Some(false));
        let mut wire = crate::ir_wire::to_value(&model.ir).unwrap();
        wire["geometry"]["bodies"][0]["visible"] = json!(false);
        *model.ir = crate::test_products::read(&wire);
        assert!(shown(&model).unwrap().is_none());
    }
}
