//! Tests state a history as rows of the model-history view the mappers read (`model.features`,
//! `model.sketches`, `model.sketch_entities`, `model.parameters`). A document no longer keeps
//! those rows: its only history is the design layer, and the view is projected from it. This
//! reads a document edited at that view back into a document, by stating what the rows say in
//! the design layer.
//!
//! Selected sketch regions and constraints are translated after their owning features and
//! entities exist. Kinds of feature the projection does not read yet remain native features,
//! exactly as a reader that decoded such a document would state them.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

#[path = "../../../dutchman-core/src/test_products/joints.rs"]
mod joints;

use std::collections::BTreeMap;

use cadmpeg_ir::CadIr;
use serde_json::{json, Map, Value};

use super::{feature_id, lit, xyz, SCOPE, TIMELINE};

#[path = "legacy_body.rs"]
mod body;

#[path = "legacy_primitives.rs"]
mod primitives;

#[path = "legacy_dress_up.rs"]
mod dress_up;

#[path = "legacy_outputs.rs"]
mod outputs;

#[path = "legacy_states.rs"]
mod states;

#[path = "legacy_sweeps.rs"]
mod sweeps;

#[path = "legacy_sketches.rs"]
mod sketches;

/// Append a synthetic pattern to the existing design timeline without translating its
/// already decoded seed through the partial model-history adapter again.
pub fn append_pattern(ir: &CadIr, id: &str, name: &str, value: &Value) -> CadIr {
    let mut wire = serde_json::to_value(ir).unwrap();
    let operation = dress_up::operation("pattern", value).unwrap();
    let root = wire["design"]["scopes"][0]["roots"][0].clone();
    let container = wire["design"]["containers"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|container| container["value"]["id"] == root)
        .unwrap();
    container["value"]["members"]
        .as_array_mut()
        .unwrap()
        .push(json!({"kind":"feature","value":id}));
    wire["design"]["features"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id":id,"name":name,"definition":{"operation":operation}}));
    dutchman_core::ir_wire::from_value(wire).unwrap()
}

/// [`dutchman_core::ir_wire::from_str`] for a document whose history is stated as model rows.
pub fn from_str(text: &str) -> Result<CadIr, String> {
    from_value(serde_json::from_str(text).map_err(|e| e.to_string())?)
}

/// [`dutchman_core::ir_wire::from_value`] for a document whose history is stated as model rows.
pub fn from_value(mut wire: Value) -> Result<CadIr, String> {
    dutchman_core::state_parts::unshare(&mut wire);
    restore_closed_profiles(&mut wire);
    resolve_native_consumed_bodies(&mut wire);
    states::qualify(&mut wire);
    states::anchor_selections(&mut wire);
    sweeps::resolve_vertices(&mut wire);
    sweeps::spatial_profiles(&mut wire);
    let legacy = wire.clone();
    // Edited model rows replace the native reader's cached history view.
    if let Some(native) = wire.get_mut("native").and_then(Value::as_object_mut) {
        native.remove("onshape");
    }
    to_design(&mut wire);
    outputs::translate(&mut wire, &legacy);
    sketches::translate(&legacy, &mut wire);
    // Explicit input snapshots describe the state immediately before their consumer.
    // Install them after generated output snapshots so the latter cannot replace them.
    if let Some(inputs) = legacy.pointer("/model/feature_input_topologies") {
        states::translate(&mut wire, inputs.clone());
    }
    sweeps::spatial_arenas(&mut wire);
    states::consumed_captures(&mut wire, &legacy);
    outputs::bind_names(&mut wire, &legacy);
    let scope = wire
        .pointer("/design/scopes/0/definition")
        .and_then(Value::as_str)
        .unwrap_or(SCOPE)
        .to_owned();
    let timeline = wire
        .pointer("/design/scopes/0/roots/0")
        .and_then(Value::as_str)
        .unwrap_or(TIMELINE)
        .to_owned();
    joints::legacy_joints_to_design(&mut wire, &scope, &timeline);
    let mut last = String::new();
    for _ in 0..64 {
        match dutchman_core::ir_wire::from_value(wire.clone()) {
            Ok(mut ir) => {
                // Output bindings remain names even when a sampled input replaces
                // the evaluation at the producer's timeline position.
                use cadmpeg_ir::design::names::{GenerationRole, NameEntry, NameKind, TopoName};
                use cadmpeg_ir::design::refs::EntityRef;
                let mut entries = ir.design.names.entries().clone();
                entries.retain(|_, entry| match &entry.name {
                    Some(TopoName::Generated {
                        feature,
                        kind: NameKind::Body,
                        ..
                    }) => !legacy["model"]["features"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .any(|row| {
                            row["id"].as_str() == Some(feature.as_str())
                                && row["outputs"].as_array().is_some_and(Vec::is_empty)
                        }),
                    _ => true,
                });
                let mut seen = std::collections::BTreeSet::new();
                for feature in legacy["model"]["features"].as_array().into_iter().flatten() {
                    if feature
                        .pointer("/definition/value/value/op")
                        .and_then(Value::as_str)
                        != Some("new_body")
                    {
                        continue;
                    }
                    for output in feature["outputs"].as_array().into_iter().flatten() {
                        let Some(body) = ir
                            .geometry
                            .bodies
                            .iter()
                            .find(|b| Some(b.id.as_str()) == output.as_str())
                        else {
                            continue;
                        };
                        if !seen.insert(body.id.clone()) {
                            continue;
                        }
                        let Some(producer) = ir
                            .design
                            .features
                            .iter()
                            .find(|f| Some(f.id.as_str()) == feature["id"].as_str())
                        else {
                            continue;
                        };
                        entries.insert(
                            EntityRef::Body(body.id.clone()),
                            NameEntry {
                                name: Some(TopoName::Generated {
                                    kind: NameKind::Body,
                                    feature: producer.id.clone(),
                                    role: Some(GenerationRole::Body),
                                    generator: None,
                                    index: None,
                                }),
                                native: None,
                            },
                        );
                    }
                }
                let legacy_features: BTreeMap<_, _> = legacy["model"]["features"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|row| row["id"].as_str().map(|id| (id, row)))
                    .collect();
                for feature in &mut ir.design.features {
                    if let Some(slots) = legacy_features
                        .get(feature.id.as_str())
                        .and_then(|row| row.pointer("/source_properties/affected_bodies"))
                        .and_then(Value::as_str)
                    {
                        if let cadmpeg_ir::design::feature::FeatureOperation::Extrude(extrude) =
                            &mut feature.definition.operation
                        {
                            extrude.source_settings.insert(
                                serde_json::from_value(json!("dutchman:affected_bodies")).unwrap(),
                                serde_json::from_value(
                                    json!({"kind":"text","value":{"kind":"literal","value":slots}}),
                                )
                                .unwrap(),
                            );
                        }
                    }
                }
                ir.design.names = entries.into();
                return Ok(ir);
            }
            Err(message) => {
                // A row of the model view that the document no longer has a field for.
                if sort_arena(&mut wire, &message) {
                    last = message;
                    continue;
                }
                let Some(field) = message
                    .split("unknown field `")
                    .nth(1)
                    .and_then(|rest| rest.split('`').next())
                    .map(str::to_owned)
                else {
                    return Err(message);
                };
                if !strip(&mut wire, &field) {
                    return Err(message);
                }
                last = message;
            }
        }
    }
    Err(last)
}

/// A projected reference sketch has no consumer from which to recover its loop arena.
/// Reconstruct only unbranched closed line rings, retaining the entity identities and
/// winding. Open, branching and non-line geometry remains unresolved.
fn requests_loops(value: &Value, sketch: &Value) -> bool {
    if value["kind"] == "sketch_regions" && value["value"]["sketch"] == *sketch {
        return value["value"]["regions"]
            .as_array()
            .is_some_and(|regions| regions.iter().any(|r| r["kind"] == "loops"));
    }
    match value {
        Value::Object(fields) => fields.values().any(|v| requests_loops(v, sketch)),
        Value::Array(rows) => rows.iter().any(|v| requests_loops(v, sketch)),
        _ => false,
    }
}

/// A body operand a fixture states only as `native` belongs to the one captured body the
/// feature consumes, when that capture says which model body it is a state of: a decode that
/// kept the capture resolves the operand to that body.
fn resolve_native_consumed_bodies(wire: &mut Value) {
    let captures: Vec<(String, String)> = wire
        .pointer("/model/history_bodies")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|capture| {
            Some((
                capture.get("consumed_by")?.as_str()?.to_owned(),
                capture.get("state_of")?.as_str()?.to_owned(),
            ))
        })
        .collect();
    if captures.is_empty() {
        return;
    }
    let Some(features) = wire
        .pointer_mut("/model/features")
        .and_then(Value::as_array_mut)
    else {
        return;
    };
    for feature in features {
        let id = feature
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let mut owned = captures.iter().filter(|(consumer, _)| consumer == id);
        let (Some((_, body)), None) = (owned.next(), owned.next()) else {
            continue;
        };
        let Some(operation) = feature.pointer_mut("/definition/value/value") else {
            continue;
        };
        if let Some(targets) = operation.get_mut("targets") {
            if targets.get("kind").and_then(Value::as_str) == Some("native") {
                *targets = json!({"kind": "resolved", "value": {"bodies": [body]}});
            }
        }
    }
}

fn restore_closed_profiles(wire: &mut Value) {
    let model_features = wire
        .pointer("/model/features")
        .cloned()
        .unwrap_or(Value::Null);
    let entities = wire
        .pointer("/model/sketch_entities")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let consumers: Vec<Value> = wire
        .pointer("/design/features")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|feature| {
            feature
                .pointer("/definition/operation/kind")
                .and_then(Value::as_str)
                != Some("sketch")
        })
        .filter_map(|feature| feature.pointer("/definition/operation").cloned())
        .collect();
    let Some(sketches) = wire
        .pointer_mut("/model/sketches")
        .and_then(Value::as_array_mut)
    else {
        return;
    };
    for sketch in sketches {
        if !sketch["profiles"].as_array().is_some_and(Vec::is_empty) {
            continue;
        }
        if !requests_loops(&model_features, &sketch["id"])
            && sketch["id"]
                .as_str()
                .is_some_and(|id| consumers.iter().any(|consumer| references(consumer, id)))
        {
            continue;
        }
        let mut edges: Vec<_> = entities
            .iter()
            .filter(|entity| {
                entity["sketch"] == sketch["id"]
                    && entity["construction"] != true
                    && entity["geometry"]["kind"] == "line"
            })
            .collect();
        let all_edges = edges.clone();
        edges.retain(|edge| {
            ["start", "end"].iter().all(|key| {
                let point = &edge["geometry"][key];
                all_edges
                    .iter()
                    .flat_map(|candidate| {
                        [
                            &candidate["geometry"]["start"],
                            &candidate["geometry"]["end"],
                        ]
                    })
                    .filter(|end| *end == point)
                    .count()
                    == 2
            })
        });
        let mut rings = Vec::new();
        while let Some(first) = edges.pop() {
            let start = &first["geometry"]["start"];
            let mut end = first["geometry"]["end"].clone();
            let mut ring = vec![json!({"entity":first["id"],"reversed":false})];
            let mut closed = false;
            for _ in 0..entities.len() {
                if &end == start {
                    closed = ring.len() >= 3;
                    break;
                }
                let matches: Vec<_> = edges
                    .iter()
                    .enumerate()
                    .filter(|(_, edge)| {
                        edge["geometry"]["start"] == end || edge["geometry"]["end"] == end
                    })
                    .map(|(i, _)| i)
                    .collect();
                if matches.len() != 1 {
                    break;
                }
                let edge = edges.remove(matches[0]);
                let reversed = edge["geometry"]["end"] == end;
                end = edge["geometry"][if reversed { "start" } else { "end" }].clone();
                ring.push(json!({"entity":edge["id"],"reversed":reversed}));
            }
            if closed {
                rings.push(json!(ring));
            }
        }
        if !rings.is_empty() {
            sketch["profiles"] = json!(rings);
        }
    }
}

/// Evaluation arenas are sets keyed by identity, independent of timeline order.
fn store_evaluations(wire: &mut Value, mut evaluations: Vec<Value>) {
    evaluations.sort_by(|a, b| a["id"].as_str().cmp(&b["id"].as_str()));
    evaluations.dedup_by(|a, b| a["id"] == b["id"]);
    wire["design"]["evaluations"] = json!(evaluations);
}

/// Puts the arena a refusal names ("`design.features` states its records out of id order")
/// in increasing order of identity. The adapter states features in timeline order, while the
/// document keeps every arena sorted by id; the order of the history lives in its containers.
fn sort_arena(wire: &mut Value, message: &str) -> bool {
    if !message.contains("out of id order") {
        return false;
    }
    let Some((home, arena)) = message
        .split('`')
        .nth(1)
        .and_then(|path| path.split_once('.'))
    else {
        return false;
    };
    let Some(rows) = wire
        .get_mut(home)
        .and_then(|home| home.get_mut(arena))
        .and_then(Value::as_array_mut)
    else {
        return false;
    };
    let identity = |row: &Value| -> String {
        ["/id", "/definition", "/value/id", "/value/value/id"]
            .iter()
            .find_map(|pointer| row.pointer(pointer).and_then(Value::as_str))
            .unwrap_or_default()
            .to_owned()
    };
    let before: Vec<String> = rows.iter().map(identity).collect();
    rows.sort_by_key(identity);
    rows.dedup_by(|a, b| identity(a) == identity(b) && a == b);
    before != rows.iter().map(identity).collect::<Vec<_>>()
}

/// Removes `field` from the model view: from the model itself, or from the rows of its arenas.
fn strip(wire: &mut Value, field: &str) -> bool {
    let Some(model) = wire.get_mut("model").and_then(Value::as_object_mut) else {
        return false;
    };
    if model.remove(field).is_some() {
        return true;
    }
    let mut removed = false;
    for rows in model.values_mut() {
        let Some(rows) = rows.as_array_mut() else {
            continue;
        };
        for row in rows {
            if let Some(row) = row.as_object_mut() {
                removed |= row.remove(field).is_some();
            }
        }
    }
    removed
}

// Read the existing design even when the fixture has added legacy-only arenas.
// Strip them from a private copy so they still reach their translators below.
fn original_document(mut wire: Value) -> Result<CadIr, String> {
    for _ in 0..64 {
        match dutchman_core::ir_wire::from_value(wire.clone()) {
            Ok(ir) => return Ok(ir),
            Err(message) => {
                if sort_arena(&mut wire, &message) {
                    continue;
                }
                let field = message
                    .split("unknown field `")
                    .nth(1)
                    .and_then(|rest| rest.split('`').next());
                if !field.is_some_and(|field| strip(&mut wire, field)) {
                    return Err(message);
                }
            }
        }
    }
    Err("legacy fixture has too many additional model fields".into())
}

fn to_design(wire: &mut Value) {
    // Editing geometry or one projected arena must not round-trip every other arena
    // through this deliberately partial adapter. Keep the original design records
    // wherever the caller left the projected view unchanged.
    let original_design = wire["design"].clone();
    let original_view = original_document(wire.clone())
        .ok()
        .and_then(|ir| dutchman_core::ir_wire::to_value(&ir).ok());
    let unchanged = |arena: &str| {
        original_view.as_ref().is_some_and(|original| {
            wire["model"].get(arena).is_some()
                && wire["model"].get(arena) == original["model"].get(arena)
        })
    };
    let keep_sketches = unchanged("sketches");
    let keep_entities = unchanged("sketch_entities");
    // Sketch edits can change the operands of otherwise unchanged features.
    // Do not restore their old definitions at the end of this translation.
    let mut keep_features = unchanged("features") && keep_sketches && keep_entities;
    let keep_parameters = unchanged("parameters");
    let Some(model) = wire.get_mut("model").and_then(Value::as_object_mut) else {
        return;
    };
    let mut features = model.remove("features");
    let snapshot_only = features
        .as_ref()
        .and_then(Value::as_array)
        .is_some_and(Vec::is_empty);
    // Reference sketches need owning design features even in an assembly with no
    // body history. Preserve the product's stated ownership when creating them.
    let definitions = model
        .get("product_definitions")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let sketches = model.remove("sketches");
    let entities = model.remove("sketch_entities");
    let parameters = model.remove("parameters");
    model.remove("sketch_constraints");
    if features.is_none() && sketches.is_none() && entities.is_none() && parameters.is_none() {
        return;
    }
    if let Some(sketches) = sketches.as_ref().and_then(Value::as_array) {
        let mut rows = features
            .take()
            .and_then(|v| v.as_array().cloned())
            .unwrap_or_default();
        let has_history = !rows.is_empty();
        for (index, sketch) in sketches.iter().enumerate() {
            let Some(id) = sketch["id"].as_str() else {
                continue;
            };
            if let Some(row) = rows
                .iter_mut()
                .find(|row| references(&row["definition"], id))
            {
                if let Some(owner) = definitions.iter().find(|owner| {
                    owner["sketches"]
                        .as_array()
                        .is_some_and(|ids| ids.contains(&json!(id)))
                }) {
                    row["product_definition"] = owner["id"].clone();
                    keep_features = false;
                }
                continue;
            }
            // Prefer the original stated owner when it survived the fixture edit.
            // Only a truly ownerless retained sketch needs a reference carrier.
            if original_design["sketches"]
                .as_array()
                .is_some_and(|sketches| {
                    sketches.iter().any(|sketch| {
                        sketch["id"] == id && rows.iter().any(|row| row["id"] == sketch["owner"])
                    })
                })
            {
                continue;
            }
            // An unused legacy sketch beside body history has no design owner.
            // Do not invent one unless the source explicitly retained the sketch
            // or assigned it to a product.
            if has_history
                && !original_design["sketches"]
                    .as_array()
                    .is_some_and(|sketches| sketches.iter().any(|sketch| sketch["id"] == id))
                && !definitions.iter().any(|owner| {
                    owner["sketches"]
                        .as_array()
                        .is_some_and(|ids| ids.contains(&json!(id)))
                })
            {
                continue;
            }
            // Existing synthetic reference features must follow edits to product ownership too.
            let mut carrier = json!({"id": format!("synthetic:reference:feature#{index}"),
                "ordinal": rows.len(), "name": sketch["name"],
                "definition": {"kind": "operation", "value": {"kind": "sketch", "value": {
                    "sketch": {"kind": "planar", "sketch": id}}}}});
            if let Some(owner) = definitions.iter().find(|owner| {
                owner["sketches"]
                    .as_array()
                    .is_some_and(|ids| ids.contains(&json!(id)))
            }) {
                carrier["product_definition"] = owner["id"].clone();
            }
            // A retained reference has an owner in design, but no timeline row.
            // Product-owned assembly carriers retain their existing timeline semantics.
            if has_history && carrier.get("product_definition").is_none() {
                carrier["reference_only"] = json!(true);
            }
            rows.push(carrier);
            keep_features = false;
        }
        features = Some(json!(rows));
    }
    // Legacy output-only features belong to the component owning their bodies.
    if let Some(rows) = features.as_mut().and_then(Value::as_array_mut) {
        let sketch_inputs: Vec<String> = sketches
            .as_ref()
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|sketch| sketch["id"].as_str().map(str::to_owned))
            .chain(
                rows.iter()
                    .filter(|row| {
                        row.pointer("/definition/value/kind")
                            .and_then(Value::as_str)
                            == Some("sketch")
                    })
                    .filter_map(|row| row["id"].as_str().map(str::to_owned)),
            )
            .collect();
        for row in rows {
            if row.get("product_definition").is_none()
                && sketch_inputs.is_empty()
                && !sketch_inputs
                    .iter()
                    .any(|id| references(&row["definition"], id))
            {
                if let Some(owner) = definitions.iter().find(|owner| {
                    row["outputs"].as_array().is_some_and(|outputs| {
                        !outputs.is_empty()
                            && outputs.iter().all(|id| {
                                owner["bodies"]
                                    .as_array()
                                    .is_some_and(|ids| ids.contains(id))
                            })
                    })
                }) {
                    row["product_definition"] = owner["id"].clone();
                    keep_features = false;
                }
            }
        }
    }
    let design = wire["design"].take();
    let mut design = if design.is_object() {
        design
    } else {
        json!({})
    };
    let scope = design
        .pointer("/scopes/0/definition")
        .and_then(Value::as_str)
        .or_else(|| match definitions.as_slice() {
            [definition] => definition["id"].as_str(),
            _ => None,
        })
        .unwrap_or(SCOPE)
        .to_owned();
    let timeline = design
        .pointer("/scopes/0/roots/0")
        .and_then(Value::as_str)
        .unwrap_or(TIMELINE)
        .to_owned();
    if let Some(features) = features {
        let mut rows: Vec<Value> = features.as_array().cloned().unwrap_or_default();
        rows.sort_by_key(|row| row["ordinal"].as_u64().unwrap_or(0));
        let sketches: Vec<Value> = sketches
            .as_ref()
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let entities: Vec<Value> = entities
            .as_ref()
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let mut ctx = Ctx::new(&rows, &sketches);
        ctx.retain_stated_owners(&original_design, &rows);
        // Preserve the first matching template without rescanning every old feature
        // for every new state position in large synthetic histories.
        let originals_by_id: BTreeMap<_, _> = original_design["features"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|row| row["id"].as_str().map(|id| (id, row)))
            .collect();
        let mut previous_by_definition = BTreeMap::new();
        for old in original_view
            .as_ref()
            .and_then(|view| view.pointer("/model/features"))
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            previous_by_definition
                .entry(old["definition"].to_string())
                .or_insert(old);
        }
        let mut design_features: Vec<Value> = rows
            .iter()
            .map(|row| {
                let mut feature = ctx.feature(row);
                // A projected native row with a projection reason says the first read
                // lacked context (for example a rail sketch added by the next edit), not
                // that the source states a native feature. Keep the stated operation so
                // the edited design is read again with its new context.
                if row.pointer("/definition/value/kind") == Some(&json!("native"))
                    && row
                        .pointer("/definition/value/value/projection_reason")
                        .is_some()
                {
                    if let Some(original) = row["id"]
                        .as_str()
                        .and_then(|id| originals_by_id.get(id).copied())
                        .filter(|old| {
                            old.pointer("/definition/operation/kind") != Some(&json!("native"))
                        })
                    {
                        feature["definition"] = original["definition"].clone();
                    }
                }
                // Reuse decoded operands for unchanged definitions, including copied
                // templates whose identity or timeline position the fixture changed.
                // Rebuilding those through the partial adapter can lose editable inputs.
                let previous = previous_by_definition
                    .get(&row["definition"].to_string())
                    .copied();
                if keep_sketches
                    && keep_entities
                    && previous.is_some_and(|old| old["definition"] == row["definition"])
                {
                    if let Some(original) = previous
                        .and_then(|old| old["id"].as_str())
                        .and_then(|id| originals_by_id.get(id).copied())
                    {
                        feature["definition"] = original["definition"].clone();
                    }
                }
                feature
            })
            .collect();
        // Product-owned history must remain in that product's design scope. Collapsing
        // all rows into the first scope makes component sketches look like root sketches.
        let mut groups: BTreeMap<String, Vec<Value>> = BTreeMap::new();
        for row in &rows {
            if row["reference_only"] == true {
                continue;
            }
            let owner = row["product_definition"].as_str().unwrap_or(&scope);
            groups
                .entry(owner.to_owned())
                .or_default()
                .push(json!({"kind": "feature", "value": row["id"]}));
        }
        groups.entry(scope.clone()).or_default();
        if snapshot_only {
            // The source deliberately removed every timeline row. State its
            // saved geometry as a snapshot, so owned reference sketches do not
            // turn the unordered group into an editable sketch-only recipe.
            let id = "synthetic:reference:feature#snapshot";
            let bodies: Vec<_> = wire["geometry"]["bodies"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|body| body["id"].clone())
                .collect();
            design_features.push(json!({"id":id,"definition":{"operation":{
                "kind":"stored","value":{"bodies":bodies,"tessellations":[],
                    "origin":{"kind":"base"},"native_options":{},"source_settings":{}}}}}));
            groups
                .entry(scope.clone())
                .or_default()
                .push(json!({"kind":"feature","value":id}));
            design["evaluations"] = json!([]);
            design["names"] = json!([]);
        }
        let mut scopes = Vec::new();
        let mut containers = Vec::new();
        for (index, (owner, members)) in groups.into_iter().enumerate() {
            let container = if owner == scope {
                timeline.clone()
            } else {
                format!("{timeline}/product{index}")
            };
            scopes.push(
                json!({"definition": owner, "roots": [container], "active_arrangements": [],
                "occurrences": {}, "current": [], "unproduced": []}),
            );
            // Fixture edits to features must retain an explicitly stated rollback bar.
            let rollback = original_design["containers"]
                .as_array()
                .and_then(|rows| rows.iter().find(|row| row["value"]["id"] == container))
                .and_then(|row| row.pointer("/value/rollback"))
                .cloned()
                .unwrap_or_else(|| json!({"kind":"end"}));
            if snapshot_only {
                containers.push(json!({"kind":"unordered","value":{"id":container,
                    "kind":"group","members":members}}));
            } else {
                containers.push(
                    json!({"kind": "ordered", "value": {"id": container, "kind": "timeline",
                    "members": members, "folders": [], "rollback": rollback}}),
                );
            }
        }
        // Keep the default scope first: callers add legacy joints to its timeline.
        scopes.sort_by_key(|row| row["definition"] != scope);
        design["scopes"] = json!(scopes);
        design["containers"] = json!(containers);
        design["features"] = Value::Array(design_features);
        design["sketches"] = Value::Array(
            sketches
                .iter()
                .filter_map(|sketch| ctx.sketch(sketch))
                .collect(),
        );
        for sketch in design["sketches"].as_array_mut().into_iter().flatten() {
            if let Some(dependencies) = rows
                .iter()
                .find(|row| row["id"] == sketch["owner"])
                .and_then(|row| row["dependencies"].as_array())
                .filter(|dependencies| !dependencies.is_empty())
            {
                // A solved placement still retains its construction prerequisites.
                sketch["plane"]["inputs"] = json!(dependencies.iter().map(|id| json!({
                    "role":{"subject":"whole","relation":{"kind":"native","value":"test:prerequisite"}},
                    "reference":{"kind":"picks","value":{"at":{"kind":"input"},
                        "picks":{"kind":"named","value":[{"target":{"kind":"feature","value":id}}]}}}
                })).collect::<Vec<_>>());
            }
        }
        design["sketch_entities"] = Value::Array(
            entities
                .iter()
                .filter(|entity| {
                    ctx.owners
                        .contains_key(entity["sketch"].as_str().unwrap_or(""))
                })
                .map(entity)
                .collect(),
        );
    }
    if let Some(parameters) = parameters {
        let members: Vec<String> = design
            .pointer("/features")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|f| f["id"].as_str().map(str::to_owned))
            .collect();
        let mut rows: Vec<Value> = parameters.as_array().cloned().unwrap_or_default();
        rows.sort_by_key(|row| row["ordinal"].as_u64().unwrap_or(0));
        design["parameters"] = Value::Array(
            rows.iter()
                .enumerate()
                .map(|(position, row)| {
                    let mut row = row.clone();
                    row["ordinal"] = json!(position);
                    // Output ownership may have placed the owner feature in another
                    // product scope. Its parameters must follow that feature.
                    let parameter_scope = row["owner"]
                        .as_str()
                        .and_then(|owner| {
                            let container = design["containers"].as_array()?.iter().find(|c| {
                                c["value"]["members"].as_array().is_some_and(|members| {
                                    members
                                        .iter()
                                        .any(|m| m["kind"] == "feature" && m["value"] == owner)
                                })
                            })?;
                            design["scopes"].as_array()?.iter().find(|scope| {
                                scope["roots"]
                                    .as_array()
                                    .is_some_and(|roots| roots.contains(&container["value"]["id"]))
                            })?["definition"]
                                .as_str()
                        })
                        .unwrap_or(&scope);
                    parameter(&row, parameter_scope, &members)
                })
                .collect(),
        );
        if design.get("scopes").is_none() {
            design["scopes"] = json!([{"definition": scope, "roots": [timeline], "active_arrangements": [],
                "occurrences": {}, "current": [], "unproduced": []}]);
            design["containers"] = json!([{"kind": "ordered", "value": {"id": timeline, "kind": "timeline",
                "members": [], "folders": [], "rollback": {"kind": "end"}}}]);
        }
    }
    for (keep, arena) in [
        (keep_features, "features"),
        (keep_features, "scopes"),
        (keep_features, "containers"),
        (keep_sketches && keep_features, "sketches"),
        (keep_entities, "sketch_entities"),
        (keep_parameters, "parameters"),
    ] {
        if keep {
            if let Some(rows) = original_design.get(arena) {
                design[arena] = rows.clone();
            }
        }
    }
    wire["design"] = design;
}

// Match identities exactly: sketch #1 must not match a reference to sketch #10.
fn references(value: &Value, id: &str) -> bool {
    match value {
        Value::String(value) => value == id,
        Value::Array(values) => values.iter().any(|value| references(value, id)),
        Value::Object(values) => values.values().any(|value| references(value, id)),
        _ => false,
    }
}

struct Ctx {
    datum_dependencies: BTreeMap<String, Vec<Value>>,
    /// The feature that owns each sketch, by sketch id.
    owners: BTreeMap<String, String>,
    /// Sketches a native selection takes a profile from: the source states no loop table for
    /// them, so none is invented from the fixture's profile rows.
    native: std::collections::BTreeSet<String>,
}

/// Sketches named by a native `sketch_selection` (`native`) and by any other stated pick
/// (`stated`), anywhere in a feature definition.
fn native_selected(
    value: &Value,
    native: &mut std::collections::BTreeSet<String>,
    stated: &mut std::collections::BTreeSet<String>,
) {
    match value {
        Value::Array(values) => values
            .iter()
            .for_each(|value| native_selected(value, native, stated)),
        Value::Object(fields) => {
            if fields.get("kind") == Some(&json!("sketch_selection")) {
                if let Some(sketch) = fields.get("value").and_then(|v| v["sketch"].as_str()) {
                    native.insert(sketch.to_owned());
                }
                return;
            }
            if let Some(sketch) = fields.get("sketch").and_then(Value::as_str) {
                stated.insert(sketch.to_owned());
            }
            fields
                .values()
                .for_each(|value| native_selected(value, native, stated));
        }
        _ => {}
    }
}

impl Ctx {
    fn new(features: &[Value], sketches: &[Value]) -> Self {
        let mut owners = BTreeMap::new();
        // A sketch feature owns the sketch it carries.
        for feature in features {
            let operation = &feature["definition"]["value"];
            if operation["kind"] == "sketch" {
                if let (Some(sketch), Some(id)) = (
                    operation["value"]["sketch"]["sketch"].as_str(),
                    feature["id"].as_str(),
                ) {
                    owners.entry(sketch.to_owned()).or_insert(id.to_owned());
                }
            }
        }
        // Otherwise only a feature that actually names the sketch can own it.
        // Retained, unused sketches must not become children of an unrelated solid.
        for sketch in sketches {
            let Some(id) = sketch["id"].as_str() else {
                continue;
            };
            if owners.contains_key(id) {
                continue;
            }
            let owner = features
                .iter()
                .find(|feature| references(&feature["definition"], id))
                .and_then(|feature| feature["id"].as_str());
            if let Some(owner) = owner {
                owners.insert(id.to_owned(), owner.to_owned());
            }
        }
        // Only a sketch every consumer picks natively has no stated loop table; another
        // feature's resolved pick of the same sketch is evidence of its loops.
        let (mut native, mut stated) = Default::default();
        // Only an extrude infers a native profile from the source body check; any other
        // feature's native pick reads the sketch's loops as before.
        let mut elsewhere = std::collections::BTreeSet::new();
        for feature in features {
            let definition = &feature["definition"];
            // A sketch feature names its own sketch; that is not a pick of its loops.
            if definition.pointer("/value/kind") == Some(&json!("sketch")) {
                continue;
            }
            if definition.pointer("/value/kind") == Some(&json!("extrude")) {
                native_selected(definition, &mut native, &mut stated);
            } else {
                native_selected(definition, &mut elsewhere, &mut stated);
            }
        }
        stated.extend(elsewhere);
        let native = native.difference(&stated).cloned().collect();
        let datums: std::collections::BTreeSet<_> = features
            .iter()
            .filter(|candidate| {
                candidate
                    .pointer("/definition/value/kind")
                    .and_then(Value::as_str)
                    .is_some_and(|kind| kind.starts_with("datum_"))
            })
            .filter_map(|candidate| candidate["id"].as_str())
            .collect();
        let datum_dependencies = features
            .iter()
            .filter_map(|feature| {
                let id = feature["id"].as_str()?;
                let inputs: Vec<_> = feature["dependencies"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|dependency| dependency.as_str().is_some_and(|id| datums.contains(id)))
                    .map(|dependency| {
                        json!({"reference":{"kind":"picks","value":{
                            "at":{"kind":"input"},"picks":{"kind":"named","value":[{
                                "target":{"kind":"datum","value":{"feature":dependency}}}]}
                        }}})
                    })
                    .collect();
                Some((id.to_owned(), inputs))
            })
            .collect();
        Self {
            owners,
            native,
            datum_dependencies,
        }
    }

    // An edited owner may no longer consume its earlier sketch (for example a
    // captured base replacing an extrude). Its explicit ownership still keeps
    // that sketch available as reference geometry, without another timeline row.
    fn retain_stated_owners(&mut self, design: &Value, features: &[Value]) {
        for sketch in design["sketches"].as_array().into_iter().flatten() {
            let (Some(id), Some(owner)) = (sketch["id"].as_str(), sketch["owner"].as_str()) else {
                continue;
            };
            if features.iter().any(|feature| feature["id"] == owner) {
                self.owners
                    .entry(id.to_owned())
                    .or_insert_with(|| owner.to_owned());
            }
        }
    }

    fn sketch(&self, sketch: &Value) -> Option<Value> {
        let id = sketch["id"].as_str()?;
        let owner = self.owners.get(id)?;
        let plane = match sketch.pointer("/placement/frame") {
            Some(frame) if sketch.pointer("/placement/kind") == Some(&json!("resolved")) => {
                let v = |key: &str| {
                    let p = &frame[key];
                    [
                        p["x"].as_f64().unwrap_or(0.0),
                        p["y"].as_f64().unwrap_or(0.0),
                        p["z"].as_f64().unwrap_or(0.0),
                    ]
                };
                let (normal, x) = (v("normal"), v("u_axis"));
                let y = [
                    normal[1] * x[2] - normal[2] * x[1],
                    normal[2] * x[0] - normal[0] * x[2],
                    normal[0] * x[1] - normal[1] * x[0],
                ];
                json!({"kind": "placed", "inputs": [], "after": [], "resolved_in": {},
                    "resolved": {"origin": xyz(v("origin")), "x_axis": xyz(x), "y_axis": xyz(y), "z_axis": xyz(normal)}})
            }
            _ => json!({"kind": "placed", "inputs": [], "after": [], "resolved_in": {}}),
        };
        let mut row = json!({"id": id, "owner": owner, "plane": plane,
            "solve": {"status": "current"}, "loops": sketch["profiles"].as_array().into_iter().flatten().filter(|_| !self.native.contains(id)).map(|ring|
                json!({"kind":"boundary","value":ring.as_array().into_iter().flatten().cloned().collect::<Vec<_>>()})).collect::<Vec<_>>(), "native_options": {}, "source_settings": {}});
        if let Some(inputs) = self
            .datum_dependencies
            .get(owner)
            .filter(|inputs| !inputs.is_empty())
        {
            row["plane"]["inputs"] = json!(inputs);
        }
        if let Some(name) = sketch["name"].as_str() {
            row["name"] = json!(name);
        }
        Some(row)
    }

    fn feature(&self, row: &Value) -> Value {
        let mut out = json!({"id": row["id"], "name": row["name"],
            "definition": {"operation": operation(if row["definition"]["kind"] == "post_process" {
                &row["definition"]["value"]["operation"]
            } else { &row["definition"]["value"] })}});
        if matches!(
            row.pointer("/definition/value/kind")
                .and_then(Value::as_str),
            Some("stored_geometry" | "insert_bodies")
        ) {
            out["definition"]["operation"]["value"]["bodies"] = row["outputs"].clone();
        }
        if let Some(propagation) = row.pointer("/source_properties/tangent_propagation") {
            out["definition"]["operation"]["value"]["source_settings"]
                ["dutchman:tangent_propagation"] =
                json!({"kind":"text","value":lit(propagation.clone())});
        }
        // A historical face pick names the sketch and loops its faces were cut from. The design
        // layer carries that provenance in the operation's source settings.
        for key in ["historical_face_sketch", "historical_face_profiles"] {
            if let Some(text) = row
                .pointer(&format!("/source_properties/{key}"))
                .filter(|text| text.is_string())
            {
                out["definition"]["operation"]["value"]["source_settings"]
                    [format!("dutchman:{key}")] = json!({"kind":"text","value":lit(text.clone())});
            }
        }
        if row["name"].is_null() {
            out.as_object_mut().unwrap().remove("name");
        }
        if let Some(state) = row["suppressed"].as_bool() {
            out["suppressed"] = lit(json!(state));
        }
        out
    }
}

fn native(kind: &str) -> Value {
    super::native_operation(kind)
}

fn operation(op: &Value) -> Value {
    let kind = op["kind"].as_str().unwrap_or("unknown");
    let value = &op["value"];
    if let Some(converted) = dress_up::operation(kind, value) {
        return converted;
    }
    let converted = body::operation(kind, value).or_else(|| match kind {
        "sketch" => match (
            value.pointer("/sketch/kind").and_then(Value::as_str),
            value.pointer("/sketch/sketch").and_then(Value::as_str),
        ) {
            (Some("planar"), Some(id)) => Some(json!({"kind": "sketch", "value": id})),
            _ => None,
        },
        "datum_plane" => datum_plane(value),
        "datum_offset_plane" => {
            let reference = &value["reference"];
            (reference["kind"] == "resolved_plane").then(|| offset_datum(value)).flatten()
        },
        "datum_axis" => {
            let axis = &value["axis"];
            Some(datum(
                "axis",
                json!({"origin": axis["origin"], "direction": axis["direction"]}),
            ))
        }
        "datum_point" => Some(datum("points", value["position"].clone())),
        "datum_coordinate_system" | "datum_frame" => Some(datum("frame", value["frame"].clone())),
        "datum_principal_plane" => Some(principal(value["plane"].as_str().unwrap_or("top"))),
        "extrude" => extrude(value),
        "revolve" => revolve(value),
        "sphere" | "torus" | "block" | "primitive" | "coil" => primitives::operation(kind, value),
        "stored_geometry" | "insert_bodies" => {
            let origin = if kind == "stored_geometry" { "imported" } else { "base" };
            Some(json!({"kind":"stored","value":{"bodies":[],"tessellations":[],"origin":{"kind":origin},"native_options":{},"source_settings":{}}}))
        }
        "unresolved" if matches!(value["family"].as_str(), Some("thread" | "detailed_thread")) => Some(json!({"kind":"unresolved","value":{"family":"thread","native_options":{},"source_settings":{}}})),
        "sheet_metal_hem" => {
            let form = &value["form"];
            let mut data = Map::new();
            for key in ["length", "gap", "radius", "angle"] {
                if let Some(v) = form.get(key) { data.insert(key.into(), lit(v.clone())); }
            }
            let form = match form["kind"].as_str()? {
                "gap_length" => json!({"kind":"native","value":"gap_length"}),
                "flat" | "open" => json!({"kind":"native","value":format!("{} developed length", form["kind"].as_str()?)}),
                kind => json!({"kind":kind,"value":data}),
            };
            let mut hem = json!({"edges":{"at":{"kind":"input"},"picks":{"kind":"unread"}},"form":form});
            match value["direction"].as_str() {
                Some("forward") => hem["side"] = json!("selected_edge_face"),
                Some("reverse") => hem["side"] = json!("opposite_face"),
                _ => {}
            }
            Some(json!({"kind":"sheet_metal","value":{"kind":{"kind":"hem","value":hem},"native_options":{},"source_settings":{}}}))
        },
        "hole" => hole(value),
        "cosmetic_thread" => cosmetic_thread(value),
        "sheet_metal_base_flange" => {
            let side = match value.get("side").and_then(Value::as_str) {
                Some("reverse") => Some("against"),
                None | Some("forward") => Some("along"),
                Some("symmetric") => Some("symmetric"),
                _ => None,
            };
            side.map(|side| {
                let mut wall = json!({"profile": swept_profile(&value["profile"]).unwrap_or_else(|| json!({"at":{"kind":"input"},"picks":{"kind":"unread"}})), "side": side});
                if let Some(thickness) = value.get("thickness") {
                    wall["thickness"] = lit(thickness.clone());
                }
                json!({"kind": "sheet_metal", "value": {"kind": {"kind": "wall", "value": wall},
                    "native_options": {}, "source_settings": {}}})
            })
        }
        "native" => value["kind"].as_str().map(native),
        _ => sweeps::operation(kind, value),
    });
    converted.unwrap_or_else(|| native(kind))
}

fn datum(element: &str, resolved: Value) -> Value {
    let construction = json!({"inputs": [], "after": [], "resolved_in": {}, "resolved": resolved});
    let value = if element == "points" {
        json!([construction])
    } else {
        construction
    };
    json!({"kind": "datum", "value": {"element": {"kind": element, "value": value},
        "native_options": {}, "source_settings": {}}})
}

fn datum_plane(value: &Value) -> Option<Value> {
    let frame = value.get("frame")?;
    Some(datum(
        "plane",
        json!({"origin": frame["origin"], "normal": unit_vector(&frame["normal"]), "x_axis": unit_vector(&frame["u_axis"])}),
    ))
}

fn offset_datum(value: &Value) -> Option<Value> {
    let frame = &value["reference"]["frame"];
    let mut origin = frame["origin"].clone();
    let normal = &frame["normal"];
    let norm = normal["x"]
        .as_f64()?
        .hypot(normal["y"].as_f64()?)
        .hypot(normal["z"].as_f64()?);
    if norm == 0.0 || !norm.is_finite() {
        return None;
    }
    let distance = value["distance"].as_f64()?;
    for axis in ["x", "y", "z"] {
        origin[axis] = json!(origin[axis].as_f64()? + distance * normal[axis].as_f64()? / norm);
    }
    Some(datum(
        "plane",
        json!({"origin":origin,"normal":unit_vector(normal),"x_axis":unit_vector(&frame["u_axis"])}),
    ))
}

fn principal(plane: &str) -> Value {
    let (normal, x) = match plane {
        "front" => ([0.0, -1.0, 0.0], [1.0, 0.0, 0.0]),
        "right" => ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
        _ => ([0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
    };
    datum(
        "plane",
        json!({"origin": xyz([0.0; 3]), "normal": xyz(normal), "x_axis": xyz(x)}),
    )
}

/// The whole sketch a legacy profile names, when it is one: either the whole sketch, or its only
/// loop. A choice among several loops is not a design-layer profile.
fn whole_sketch(profile: &Value) -> Option<String> {
    let value = if profile["kind"] == "planar" {
        &profile["value"]
    } else {
        profile
    };
    match value["kind"].as_str() {
        Some("sketch") => value["value"].as_str().map(str::to_owned),
        Some("sketch_profiles") => {
            let only_first = value["value"]["profiles"] == json!([0]);
            // Whether the sketch has one loop is not known here: a first-loop choice is read as
            // the whole sketch, which the mapper then confirms against the geometry.
            only_first
                .then(|| value["value"]["sketch"].as_str().map(str::to_owned))
                .flatten()
        }
        _ => None,
    }
}

fn profile(sketch: &str) -> Value {
    json!({"at": {"kind": "input"},
        "picks": {"kind": "named", "value": [{"target": {"kind": "sketch", "value": sketch}}]}})
}

fn output(op: &Value, solid: Option<bool>) -> Option<Value> {
    let mut out = Map::new();
    if solid == Some(true) {
        out.insert("body".to_owned(), json!({"kind": "solid"}));
    } else if solid == Some(false) {
        out.insert("body".to_owned(), json!({"kind": "sheet"}));
    }
    match op.as_str() {
        Some("new_body") => {
            out.insert("boolean".to_owned(), json!({"kind": "new_body"}));
        }
        Some(kind @ ("join" | "cut" | "intersect")) => {
            out.insert(
                "boolean".to_owned(),
                json!({"kind": "apply", "op": {"kind": kind}}),
            );
        }
        _ => {}
    }
    Some(Value::Object(out))
}

fn amount(length: f64) -> Value {
    json!({"kind": "amount", "value": lit(json!(length))})
}

fn between(start: Value, end: Value) -> Value {
    json!({"kind": "between", "start": start, "end": end})
}

// Final-body face operands stay anchored to current geometry. Historical operands
// retain their input anchor and must pass the projector's membership proof.
fn extent_faces(value: &Value) -> Option<Value> {
    if value["kind"] == "historical" {
        return body::selection(value, "face");
    }
    let picks = match value["kind"].as_str()? {
        "unresolved" => json!({"kind":"unread"}),
        "native" => {
            json!({"kind":"named","value":[{"target":{"kind":"native","value":{}}}]})
        }
        _ => {
            let selected = body::selection(value, "face")?;
            selected["picks"].clone()
        }
    };
    let mut picks = picks;
    // A named member is unique by target. Several resolved faces of the same
    // producer belong to one member, rather than duplicate producer picks.
    if let Some(rows) = picks.get_mut("value").and_then(Value::as_array_mut) {
        let mut grouped: Vec<Value> = Vec::new();
        for mut pick in rows.drain(..) {
            if pick.pointer("/target/kind") == Some(&json!("entity")) {
                let producer = pick["target"]["value"]["value"]["feature"].clone();
                pick["target"] = json!({"kind":"feature_result","value":producer});
            }
            if let Some(previous) = grouped.iter_mut().find(|p| p["target"] == pick["target"]) {
                if let Some(resolved) = pick["resolved"].as_array() {
                    let held = previous["resolved"].as_array_mut().unwrap();
                    for identity in resolved {
                        if !held.contains(identity) {
                            held.push(identity.clone());
                        }
                    }
                }
            } else {
                grouped.push(pick);
            }
        }
        *rows = grouped;
    }
    Some(json!({"at":{"kind":"current"},"picks":picks}))
}

fn unit_vector(value: &Value) -> Value {
    let Some(components) = ["x", "y", "z"]
        .map(|key| value[key].as_f64())
        .into_iter()
        .collect::<Option<Vec<_>>>()
    else {
        return value.clone();
    };
    let norm = components[0].hypot(components[1]).hypot(components[2]);
    if norm == 0.0 || !norm.is_finite() {
        return value.clone();
    }
    json!({"x":components[0]/norm,"y":components[1]/norm,"z":components[2]/norm})
}

fn extent_plane(value: &Value) -> Value {
    let plane = &value["plane"];
    let mut construction = resolved(
        json!({"origin":plane["origin"],"normal":unit_vector(&plane["normal"]),"x_axis":unit_vector(&plane["u_axis"])}),
    );
    if value["source"] == "face_surface" {
        if let Some(mut selection) = body::selection(&value["face"], "face") {
            // This construction explicitly states an input face's supporting
            // plane. The generic final-face shorthand otherwise anchors it at
            // current geometry, losing the historical surface provenance.
            selection["at"] = json!({"kind":"input"});
            construction["inputs"] = json!([{"role":{"subject":"whole","relation":{"kind":"coincident"}},
                "reference":{"kind":"picks","value":selection}}]);
        }
    }
    construction
}

fn side_end(side: &Value) -> Option<Value> {
    let termination = &side["termination"];
    match termination["kind"].as_str() {
        Some("to_plane") => Some(json!({"kind":"to_plane","value":extent_plane(termination)})),
        Some("blind") => Some(match termination.get("length_parameter") {
            // A length the design binds to a parameter states no value of its own.
            Some(bound) => json!({"kind": "amount", "value": bound}),
            None => amount(termination["length"].as_f64()?),
        }),
        Some("through_all") => Some(json!({"kind": "through_all"})),
        Some("through_next") => Some(json!({"kind":"next"})),
        Some("to_vertex") => {
            let vertex = &termination["vertex"];
            let point = if vertex["kind"] == "point" {
                vertex["value"].clone()
            } else {
                Value::Null
            };
            Some(json!({"kind":"to_point","value":resolved(point)}))
        }
        Some("to_face") => {
            let mut limit = json!({"kind":"to_geometry","value":{
                "target":extent_faces(&termination["face"])?,
                "offset":{"kind":termination.get("offset_kind").and_then(Value::as_str).unwrap_or("translated"),"value":lit(termination.get("offset").cloned().unwrap_or_else(|| json!(0.0)))}
            }});
            if termination["extend"] == true {
                limit["value"]["extend"] = lit(json!(true));
            }
            Some(limit)
        }
        Some("to_shape") => Some(json!({"kind":"to_geometry","value":{
            "target":extent_faces(&termination["target"])?
        }})),
        _ => None,
    }
}

fn swept_profile(value: &Value) -> Option<Value> {
    let value = if value["kind"] == "planar" {
        &value["value"]
    } else {
        value
    };
    if matches!(
        value["kind"].as_str(),
        Some("historical_faces" | "historical" | "faces")
    ) {
        // The projector spells a historical face profile `historical`; older
        // hand-written fixtures spell it `historical_faces`. Both carry faces
        // inside the selection payload, unlike the plain `faces` list.
        let ids = if value["kind"] != "faces" {
            &value["value"]["faces"]
        } else {
            &value["value"]
        };
        // A historical profile keeps its input anchor: the faces belong to the state before
        // the feature, which the projector must prove from the stored evaluation.
        // A hand-written `historical_faces` row is the same thing.
        if value["kind"] != "faces" {
            return body::selection(&json!({"kind":"historical","value":{"faces":ids}}), "face");
        }
        return body::selection(&json!({"kind":"faces","value":ids}), "face");
    }
    // The projection names exact regions, not the old profile index. Their
    // boundaries are installed after the sketch entities have been translated.
    if value["kind"] == "sketch_regions" {
        return Some(profile(value["value"]["sketch"].as_str()?));
    }
    if value["kind"] == "spatial_sketch_curves" {
        let picks: Vec<_> = value["value"]["curves"]
            .as_array()?
            .iter()
            .map(|id| json!({"target":{"kind":"spatial_sketch_entity","value":id}}))
            .collect();
        return Some(json!({"at":{"kind":"input"},"picks":{"kind":"named","value":picks}}));
    }
    if value["kind"] == "unresolved" {
        return Some(json!({"at":{"kind":"input"},"picks":{"kind":"unread"}}));
    }
    if value["kind"] == "native" {
        return Some(
            json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[{
                "target":{"kind":"native","value":{}},
                "native":{"codec":"test","value":{"kind":"text","value":value["value"]}}
            }]}}),
        );
    }
    if value["kind"] == "feature" {
        return Some(
            json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[{
            "target":{"kind":"feature_result","value":value["value"]}}]}}),
        );
    }
    if value["kind"] == "sketch_selection" {
        let sketch = value["value"]["sketch"].as_str()?;
        // Candidate curve identities recovered from a native pick are hints, not
        // an exact neutral entity selection. The mapper must still prove the
        // candidate region against the stored body before keeping it.
        let mut picks = vec![json!({"target":{"kind":"sketch","value":sketch}})];
        for id in value["value"]["selections"].as_array()? {
            picks.push(json!({"target":{"kind":"native","value":{}},
                "native":{"codec":"test","value":{"kind":"text","value":id}}}));
        }
        return Some(json!({"at":{"kind":"input"},"picks":{"kind":"named","value":picks}}));
    }
    if value["kind"] == "sketch_entities" {
        let picks: Vec<Value> = value["value"]["entities"]
            .as_array()?
            .iter()
            .map(|id| json!({"target":{"kind":"sketch_entity","value":id}}))
            .collect();
        return Some(json!({"at":{"kind":"input"},"picks":{"kind":"named","value":picks}}));
    }
    Some(profile(&whole_sketch(value)?))
}

fn extrude(value: &Value) -> Option<Value> {
    let known = [
        "profile",
        "direction",
        "start",
        "extent",
        "op",
        "solid",
        "feature_input",
        "inner_wire_taper",
        "draft_proof",
        "outside",
    ];
    if value
        .as_object()?
        .keys()
        .any(|key| !known.contains(&key.as_str()))
    {
        return None;
    }
    let selected = swept_profile(&value["profile"])?;
    let direction = match value["direction"]["kind"].as_str()? {
        "profile_normal" => json!({"kind":"profile_normal","reversed":lit(json!(false))}),
        "reversed_profile_normal" => json!({"kind":"profile_normal","reversed":lit(json!(true))}),
        "explicit" => {
            json!({"kind":"along","direction":resolved(value["direction"]["vector"].clone())})
        }
        _ => return None,
    };
    let origin = match value["start"]["kind"].as_str()? {
        "from_plane" => json!({"kind":"plane","value":extent_plane(&value["start"])}),
        "profile_plane" => json!({"kind": "profile_plane"}),
        "from_face" => {
            json!({"kind":"faces","value":{"faces":extent_faces(&value["start"]["face"])?,
            "offset":lit(value["start"].get("offset").cloned().unwrap_or_else(|| json!(0.0)))}})
        }
        // The model view states this along the sketch normal, the design along its direction.
        "offset_profile_plane" => {
            let offset = value["start"]["offset"].as_f64()?;
            let reversed = value["direction"]["kind"] == "reversed_profile_normal";
            json!({"kind": "offset", "value": lit(json!(if reversed { -offset } else { offset }))})
        }
        _ => return None,
    };
    let extent = &value["extent"];
    let span = match extent["kind"].as_str().unwrap_or("") {
        "one_sided" => between(json!({"kind": "at_origin"}), side_end(&extent["side"])?),
        "symmetric" => {
            let termination = &extent["side"]["termination"];
            if termination["kind"] == "through_all" {
                between(json!({"kind":"through_all"}), json!({"kind":"through_all"}))
            } else {
                json!({"kind": "symmetric", "measure": "total",
                "amount": lit(json!(termination["length"].as_f64()?))})
            }
        }
        "two_sided" => between(side_end(&extent["second"])?, side_end(&extent["first"])?),
        _ => return None,
    };
    let output = output(&value["op"], value["solid"].as_bool().or(Some(true)))?;
    let mut operation = json!({"kind": "extrude", "value": {
        "profile": selected,
        "direction": direction,
        "origin": origin, "span": span, "output": output,
        "native_options": {}, "source_settings": {}}});
    if let Some(outside) = value.get("outside") {
        operation["value"]["outside"] = outside.clone();
    }
    let (first, second) = match extent["kind"].as_str()? {
        "one_sided" | "symmetric" => (&extent["side"], None),
        "two_sided" => (&extent["first"], Some(&extent["second"])),
        _ => return None,
    };
    // Independent unbounded ends share the same span as a symmetric cut.
    // Explicit zero end angles retain their independence without adding taper.
    let independent_unbounded = first.pointer("/termination/kind").and_then(Value::as_str)
        == Some("through_all")
        && second.is_some_and(|side| {
            side.pointer("/termination/kind").and_then(Value::as_str) == Some("through_all")
        });
    if first.get("draft").is_some()
        || second.is_some_and(|side| side.get("draft").is_some())
        || independent_unbounded
    {
        let mut draft = json!({"end":lit(json!(-first.get("draft").and_then(Value::as_f64).unwrap_or(0.0))),
            "neutral":"origin","holes":{"kind":"with_region"}});
        if let Some(second) = second {
            draft["start"] = lit(json!(-second
                .get("draft")
                .and_then(Value::as_f64)
                .unwrap_or(0.0)));
        }
        if value["inner_wire_taper"] == "same_as_outer" {
            draft["holes"] = json!({"kind":"with_outer"});
        } else if value["inner_wire_taper"] == "unstated" {
            draft.as_object_mut()?.remove("holes");
        }
        if value["draft_proof"] == "stored_result" {
            // The reader keeps an unsettled angle as an option, with the source's own sign.
            for (key, side) in [
                ("f3d:TaperAngle", Some(first)),
                ("f3d:Side2TaperAngle", second),
            ] {
                if let Some(angle) = side.and_then(|side| side["draft"].as_f64()) {
                    operation["value"]["native_options"][key] =
                        json!({"kind":"angle","value":lit(json!(angle))});
                }
            }
        } else {
            operation["value"]["draft"] = draft;
        }
    }
    Some(operation)
}

fn revolve(value: &Value) -> Option<Value> {
    let construction = &value["construction"];
    let body = &construction["value"];
    let selected = body
        .get("profile")
        .and_then(swept_profile)
        .unwrap_or_else(|| json!({"at":{"kind":"input"},"picks":{"kind":"unread"}}));
    let angle = |termination: &Value| -> Option<Value> {
        match termination["kind"].as_str()? {
            "angle" => Some(amount(termination["angle"].as_f64()?)),
            "through_all" => Some(json!({"kind": "through_all"})),
            "to_face" => {
                let mut limit = json!({"kind":"to_geometry","value":{"target":body::selection(&termination["face"], "face")?}});
                if let Some(offset) = termination.get("offset") {
                    limit["value"]["offset"] =
                        json!({"kind":"translated","value":lit(offset.clone())});
                }
                Some(limit)
            }
            "unresolved" => Some(json!({"kind":"unread"})),
            other => Some(json!({"kind":"native","value":other})),
        }
    };
    let extent = &body["extent"];
    let span = match extent["kind"].as_str().unwrap_or("") {
        "one_sided" => between(json!({"kind": "at_origin"}), angle(&extent["termination"])?),
        "two_sided" => between(angle(&extent["second"])?, angle(&extent["first"])?),
        "symmetric" if extent["termination"]["kind"] != "angle" => {
            between(json!({"kind":"at_origin"}), angle(&extent["termination"])?)
        }
        "symmetric" => json!({"kind": "symmetric", "measure": "total",
            "amount": lit(json!(extent["termination"]["angle"].as_f64()?))}),
        _ if body.get("extent").is_none() => Value::Null,
        _ => return None,
    };
    let output = output(&value["op"], body["solid"].as_bool().or(Some(true)))?;
    let mut operation = json!({"kind": "revolve", "value": {
        "profile": selected,
        "axis": {"inputs": [], "after": [], "resolved_in": {},
            "resolved": {"origin": body["axis"]["origin"], "direction": unit_vector(&body["axis"]["direction"])}},
        "span": span, "output": output,
        "native_options": {}, "source_settings": {}}});
    for key in [
        "face_maker_class",
        "fuse_order",
        "allow_multi_profile_faces",
    ] {
        if let Some(value) = body.get(key) {
            operation["value"]["source_settings"][format!("freecad:{key}")] = json!({"kind":if value.is_boolean() {"bool"} else {"text"},"value":lit(value.clone())});
        }
    }
    if let Some(reference) = body.pointer("/axis/reference") {
        if reference["kind"] == "sketch_curves" {
            let picks: Vec<_> = reference["value"]["curves"]
                .as_array()?
                .iter()
                .map(|id| json!({"target":{"kind":"sketch_entity","value":id}}))
                .collect();
            operation["value"]["axis"]["inputs"] = json!([{
                "role":{"subject":"whole","relation":{"kind":"coincident"}},
                "reference":{"kind":"picks","value":{"at":{"kind":"input"},"picks":{"kind":"named","value":picks}}}
            }]);
        }
    }
    for key in ["profile", "axis", "span"] {
        if operation["value"][key].is_null() || (key == "axis" && body.get("axis").is_none()) {
            operation["value"].as_object_mut()?.remove(key);
        }
    }
    Some(operation)
}

fn entity(row: &Value) -> Value {
    let geometry = &row["geometry"];
    let uv = |p: &Value| json!({"u": p["u"], "v": p["v"]});
    let curve = match geometry["kind"].as_str() {
        Some("line") => {
            json!({"kind": "line", "value": {"start": uv(&geometry["start"]), "end": uv(&geometry["end"])}})
        }
        Some("point") => json!({"kind": "point", "value": uv(&geometry["position"])}),
        Some("circle") => {
            json!({"kind": "circle", "value": {"center": uv(&geometry["center"]), "radius": geometry["radius"]}})
        }
        Some("arc") => json!({"kind": "arc", "value": {"center": uv(&geometry["center"]),
            "radius": geometry["radius"], "start": geometry["start_angle"], "end": geometry["end_angle"]}}),
        Some("reference_line") => json!({"kind": "infinite_line", "value": {
            "through": uv(&geometry["origin"]),
            "direction": [geometry["direction"]["u"], geometry["direction"]["v"]]}}),
        Some("parabola") => {
            let angle = geometry["axis_angle"].as_f64().unwrap_or(0.0);
            json!({"kind":"parabola","value":{"vertex":uv(&geometry["vertex"]),
                "axis":[angle.cos(),angle.sin()],"focal":geometry["focal_length"],
                "range":geometry["bounds"]}})
        }
        Some("hyperbola") => {
            let angle = geometry["major_angle"].as_f64().unwrap_or(0.0);
            json!({"kind":"hyperbola","value":{"center":uv(&geometry["center"]),
                "major":[angle.cos(),angle.sin()],
                "radii":[geometry["major_radius"],geometry["minor_radius"]],
                "range":geometry["bounds"]}})
        }
        Some("ellipse") => {
            let angle = geometry["major_angle"].as_f64().unwrap_or(0.0);
            let mut value = json!({"center": uv(&geometry["center"]),
                "major": [angle.cos(), angle.sin()],
                "radii": [geometry["major_radius"], geometry["minor_radius"]]});
            if let Some(bounds) = geometry.get("bounds") {
                value["range"] = bounds.clone();
            }
            json!({"kind": "ellipse", "value": value})
        }
        Some("nurbs") => json!({"kind": "nurbs", "value": geometry["curve"]}),
        Some(other) => json!({"kind": other, "value": geometry}),
        None => json!({"kind": "unknown", "value": {}}),
    };
    json!({"id": row["id"], "sketch": row["sketch"], "construction": row["construction"].as_bool().unwrap_or(false),
        "definition": if geometry["kind"] == "native" {
            json!({"kind":"defined","value":{"form":{"kind":"native","value":format!("test:{}", geometry["native_kind"].as_str().unwrap_or("unknown"))}}})
        } else { json!({"kind": "free", "value": curve}) },
        "roles": [], "native_options": {}, "source_settings": {}})
}

fn parameter(row: &Value, scope: &str, members: &[String]) -> Value {
    let kind = row["value"]["kind"].as_str().unwrap_or("real");
    let (quantity, unit) = match kind {
        "length" => (
            json!({"length": 1, "mass": 0, "angle": 0, "time": 0}),
            json!([{"symbol": "mm", "power": 1}]),
        ),
        "angle" => (
            json!({"length": 0, "mass": 0, "angle": 1, "time": 0}),
            json!([{"symbol": "rad", "power": 1}]),
        ),
        _ => (
            json!({"length": 0, "mass": 0, "angle": 0, "time": 0}),
            json!([]),
        ),
    };
    let expression = row["expression"].as_str().unwrap_or("");
    let mut out = json!({"id": row["id"], "scope": scope,
        "position": row["ordinal"].as_u64().unwrap_or(0),
        "name": row["name"],
        "kind": {"kind": "quantity", "value": quantity}, "unit": unit,
        "definition": {"kind": "expression", "value": {"kind": "source", "value": {"dialect": {"kind": "fusion"},
            "tokens": [{"kind": "text", "value": expression}], "unplaced": []}}},
        "native_options": {}, "source_settings": {}});
    if let Some(value) = row["value"]["value"].as_f64() {
        out["value"] = json!({"kind": "number", "value": value});
    }
    if let Some(owner) = row["owner"]
        .as_str()
        .filter(|o| members.iter().any(|m| m == o))
    {
        out["owner"] = json!({"kind": "feature", "value": owner});
    }
    out
}

/// Faces of the final geometry, picked in the input state and resolved to those faces.
fn face_pick(ids: &[Value]) -> Option<Value> {
    let picks: Option<Vec<Value>> = ids
        .iter()
        .map(|id| {
            Some(
                json!({"target": {"kind": "feature_result", "value": feature_id(1)},
                "resolved": [{"kind": "face", "value": id.as_str()?}]}),
            )
        })
        .collect();
    let picks = picks.filter(|picks| !picks.is_empty())?;
    Some(json!({"at": {"kind": "input"}, "picks": {"kind": "named", "value": picks}}))
}

/// The faces a legacy face selection names, when it names final faces.
fn face_ids(selection: &Value) -> Option<&Vec<Value>> {
    match selection["kind"].as_str()? {
        "faces" => selection["value"].as_array(),
        "resolved" => selection["value"]["faces"].as_array(),
        _ => None,
    }
}

fn unit3(v: &Value) -> Option<Value> {
    let (x, y, z) = (v["x"].as_f64()?, v["y"].as_f64()?, v["z"].as_f64()?);
    let length = (x * x + y * y + z * z).sqrt();
    (length.is_finite() && length > 0.0).then(|| xyz([x / length, y / length, z / length]))
}

fn resolved(value: Value) -> Value {
    let mut construction = json!({"inputs": [], "after": [], "resolved_in": {}});
    if !value.is_null() {
        construction["resolved"] = value;
    }
    construction
}

/// A positive literal length, or `None` for what a design dimension cannot state.
fn length(value: &Value) -> Option<Value> {
    value
        .as_f64()
        .filter(|v| v.is_finite() && *v > 0.0)
        .map(|v| lit(json!(v)))
}

fn angle(value: &Value) -> Option<Value> {
    value
        .as_f64()
        .filter(|v| *v > 0.0 && *v < std::f64::consts::PI)
        .map(|v| lit(json!(v)))
}

fn hole(value: &Value) -> Option<Value> {
    let known = [
        "profile",
        "profile_filter",
        "direction",
        "placements",
        "face",
        "shape",
        "extent",
        "bottom",
        "taper_angle",
        "feature_input",
        // Projection proof requests are derived from the target/start operands,
        // rather than additional hole parameters. Rebuild them on projection.
        "infer_target_face",
        "infer_target_body",
        "prove_design_entry",
        "both_sides",
    ];
    if value
        .as_object()?
        .keys()
        .any(|key| !known.contains(&key.as_str()))
    {
        return None;
    }
    let mut out = Map::new();
    let direction = unit3(&value["direction"]);
    if value.get("direction").is_some_and(|d| !d.is_null()) && direction.is_none() {
        return None;
    }
    match value.get("placements").and_then(Value::as_array) {
        Some(placements) => {
            let mut points = Vec::new();
            for placement in placements {
                if placement["kind"] == "axis" {
                    let mut point = resolved(Value::Null);
                    point.as_object_mut()?.remove("resolved");
                    point["inputs"] = json!([{"role":{"subject":"whole","relation":{"kind":"coincident"}},
                        "reference":{"kind":"built","value":{"kind":"axis",
                            "inputs":[],"after":[],"resolved_in":{},
                            "resolved":{"origin":placement["origin"],"direction":unit3(&placement["axis"])?}}}}]);
                    points.push(point);
                    continue;
                }
                if placement["kind"] != "directed" {
                    return None;
                }
                let along = unit3(&placement["direction"])?;
                let mut point = resolved(placement["position"].clone());
                point["inputs"] = json!([{"role":{"subject":"whole","relation":{"kind":"coincident"}},
                    "reference":{"kind":"built","value":{"kind":"axis",
                        "inputs":[],"after":[],"resolved_in":{},
                        "resolved":{"origin":placement["position"],"direction":along}}}}]);
                points.push(point);
            }
            if let Some(sketch) = value
                .pointer("/profile/value")
                .filter(|_| value["profile"]["kind"] == "sketch")
            {
                for point in &mut points {
                    point["inputs"].as_array_mut()?.push(json!({
                        "role":{"subject":"whole","relation":{"kind":"native","value":"test:sketch_locations"}},
                        "reference":{"kind":"picks","value":{"at":{"kind":"input"},
                            "picks":{"kind":"named","value":[{"target":{"kind":"sketch","value":sketch}}]}}}
                    }));
                }
            }
            out.insert(
                "positions".to_owned(),
                json!({"kind": "placed", "value": points}),
            );
        }
        None => {
            let profile = &value["profile"];
            let centers = match value["profile_filter"].as_str().unwrap_or("all") {
                "points" => json!(["points"]),
                "circles" => json!(["circles"]),
                "points_and_circles" => json!(["points", "circles"]),
                "arcs" => json!(["arcs"]),
                "points_and_arcs" => json!(["points", "arcs"]),
                "circles_and_arcs" => json!(["circles", "arcs"]),
                "all" => json!(["points", "circles", "arcs"]),
                _ => return None,
            };
            let positions = match profile["kind"].as_str()? {
                "sketch" => json!({"kind": "points", "value": {
                    "points": whole_sketch_pick(profile["value"].as_str()?), "centers": centers}}),
                "sketch_entities" => {
                    let picks: Option<Vec<Value>> = profile["value"]["entities"]
                        .as_array()?
                        .iter()
                        .map(|id| {
                            Some(
                                json!({"target": {"kind": "sketch_entity", "value": id.as_str()?}}),
                            )
                        })
                        .collect();
                    json!({"kind": "points", "value": {"points": {"at": {"kind": "input"},
                        "picks": {"kind": "named", "value": picks?}}, "centers": centers}})
                }
                _ => return None,
            };
            out.insert("positions".to_owned(), positions);
        }
    }
    if let Some(direction) = direction {
        out.insert("direction".to_owned(), resolved(direction));
    }
    if let Some(face) = value.get("face").filter(|face| !face.is_null()) {
        // A hole starts on a face of the state before it: a real decode states the pick at the
        // feature's input, with the final face identities it resolved to.
        let mut start = body::selection(face, "face")?;
        start["at"] = json!({"kind":"input"});
        out.insert("start".to_owned(), start);
    }
    let shape = &value["shape"];
    let construction = &shape["construction"];
    if construction["kind"] != "form" && construction["kind"] != "native_thread" {
        return None;
    }
    let simple = json!({"kind":"simple"});
    let form = if construction["kind"] == "native_thread" {
        &simple
    } else {
        &construction["value"]["kind"]
    };
    let mut bore = Map::new();
    bore.insert("kind".to_owned(), json!("bore"));
    if !shape["diameter"].is_null() {
        bore.insert("diameter".to_owned(), length(&shape["diameter"])?);
    }
    let bottom = &value["bottom"];
    let drill = |angle_value: &Value| -> Option<Value> {
        let to_tip = bottom["depth_to_tip"].as_bool() == Some(true);
        Some(
            json!({"kind": "drill_point", "value": {"angle": angle(angle_value)?,
            "depth_to": if to_tip { "tip" } else { "shoulder" }}}),
        )
    };
    match form["kind"].as_str()? {
        "simple" => {}
        "unresolved" => {
            bore.insert(
                "head".to_owned(),
                json!({"kind":"native","value":form["form"]}),
            );
        }
        "simple_drilled" => {
            bore.insert("bottom".to_owned(), drill(&form["drill_point_angle"])?);
        }
        "counterbore" | "counterbore_drilled" => {
            bore.insert(
                "head".to_owned(),
                json!({"kind": "counterbore", "value": {
                    "diameter": length(&form["diameter"])?, "depth": length(&form["depth"])?}}),
            );
            if form["kind"] == "counterbore_drilled" {
                bore.insert("bottom".to_owned(), drill(&form["drill_point_angle"])?);
            }
        }
        "countersink" => {
            bore.insert(
                "head".to_owned(),
                json!({"kind": "countersink", "value": {
                    "diameter": length(&form["diameter"])?, "angle": angle(&form["angle"])?}}),
            );
        }
        "chamfer" => {
            bore.insert(
                "near_chamfer".to_owned(),
                json!({"diameter": length(&form["diameter"])?, "angle": angle(&form["angle"])?}),
            );
        }
        "counterdrill" => {
            bore.insert(
                "head".to_owned(),
                json!({"kind": "counterdrill", "value": {}}),
            );
        }
        "partial_counterbore" => {
            let mut cone = Map::new();
            match form["dimension"]["kind"].as_str()? {
                "diameter" => cone.insert(
                    "diameter".to_owned(),
                    length(&form["dimension"]["diameter"])?,
                ),
                "depth" => cone.insert("depth".to_owned(), length(&form["dimension"]["depth"])?),
                _ => return None,
            };
            bore.insert(
                "head".to_owned(),
                json!({"kind": "counterbore", "value": cone}),
            );
        }
        "partial_countersink" => {
            let mut cone = Map::new();
            match form["dimension"]["kind"].as_str()? {
                "diameter" => cone.insert(
                    "diameter".to_owned(),
                    length(&form["dimension"]["diameter"])?,
                ),
                "angle" => cone.insert("angle".to_owned(), angle(&form["dimension"]["angle"])?),
                _ => return None,
            };
            bore.insert(
                "head".to_owned(),
                json!({"kind": "countersink", "value": cone}),
            );
        }
        _ => return None,
    }
    match bottom["kind"].as_str() {
        None => {}
        Some("flat") => {
            if form["kind"] == "simple_drilled" {
                bore.remove("bottom");
            }
            bore.entry("bottom".to_owned())
                .or_insert(json!({"kind": "flat"}));
        }
        Some("angled") => {
            bore.insert("bottom".to_owned(), drill(&bottom["included_angle"])?);
        }
        Some(_) => return None,
    }
    if !value["taper_angle"].is_null() {
        bore.insert("taper".to_owned(), angle(&value["taper_angle"])?);
    }
    if let Some(exit) = shape.get("exit_kind").filter(|v| !v.is_null()) {
        if exit["kind"] != "chamfer" {
            return None;
        }
        bore.insert(
            "far_chamfer".to_owned(),
            json!({"diameter":length(&exit["diameter"])?,"angle":angle(&exit["angle"])?}),
        );
    }
    if construction["kind"] == "native_thread" {
        let native = &construction["value"];
        bore.insert("bottom".to_owned(), drill(&native["drill_point_angle"])?);
        out.insert("thread".to_owned(), json!({"major_diameter":length(&native["major_diameter"])?,"pitch":length(&native["pitch"])?,"length":{"kind":"blind","value":length(&native["thread_depth"])?},"modeled":lit(json!(true))}));
    }
    out.insert("shape".to_owned(), Value::Object(bore));
    let extent = &value["extent"];
    let limit = match extent["kind"].as_str() {
        None => None,
        Some("through_all") => Some(json!({"kind": "through_all"})),
        Some("blind") => Some(json!({"kind": "amount", "value": length(&extent["length"])?})),
        Some("to_first") => Some(json!({"kind": "next"})),
        Some("to_last") => Some(json!({"kind": "last"})),
        Some("through_next") => Some(json!({"kind":"native","value":"through_next"})),
        Some("to_vertex") => Some(
            json!({"kind":"to_point","value":json!({"inputs":[],"after":[],"resolved_in":{}})}),
        ),
        Some("to_shape") => Some(
            json!({"kind":"to_plane","value":json!({"inputs":[],"after":[],"resolved_in":{}})}),
        ),
        Some("offset_from_face") => Some(json!({"kind":"to_geometry","value":{
            "target":body::selection(&extent["face"], "face")?,
            "offset":{"kind":"translated","value":lit(extent["offset"].clone())}}})),
        Some("to_face") => {
            let mut limit = json!({"kind":"to_geometry","value":{"target":body::selection(&extent["face"], "face")?}});
            if let Some(offset) = extent.get("offset").filter(|v| !v.is_null()) {
                limit["value"]["offset"] = json!({"kind":"translated","value":lit(offset.clone())});
            }
            Some(limit)
        }
        Some("unresolved") => Some(json!({"kind": "native", "value": "unresolved"})),
        Some(_) => return None,
    };
    if let Some(limit) = limit {
        out.insert("extent".to_owned(), limit);
    }
    let ends_at_face = out
        .get("extent")
        .is_some_and(|e| e["kind"] == "to_geometry");
    if let (true, Some(Value::Object(bore))) = (ends_at_face, out.get_mut("shape")) {
        if bore.get("bottom").is_some_and(|b| b["kind"] == "flat") {
            bore.insert("bottom".to_owned(), json!({"kind": "trimmed"}));
        }
    }
    let specification = &construction["value"]["specification"];
    if specification["kind"] == "threaded" {
        let mut standard = Map::new();
        standard.insert(
            "standard".to_owned(),
            json!(specification["standard"]
                .as_str()
                .unwrap_or("ISO Metric profile")),
        );
        if let Some(size) = specification["designation"].as_str() {
            standard.insert("size".to_owned(), lit(json!(size)));
        }
        if let Some(class) = specification["class"].as_str() {
            standard.insert("class".to_owned(), json!(class));
        }
        let mut spec = Map::new();
        spec.insert("standard".to_owned(), Value::Object(standard));
        if let Some(pitch) = specification["pitch"].as_f64() {
            spec.insert("pitch".to_owned(), length(&json!(pitch))?);
        }
        if let Some(hand @ ("left" | "right")) = specification["hand"].as_str() {
            spec.insert("hand".to_owned(), json!(hand));
        }
        if let Some(modeled) = specification["modeled"].as_bool() {
            spec.insert("modeled".to_owned(), lit(json!(modeled)));
        }
        match specification["depth"]["kind"].as_str() {
            Some("blind") => {
                let depth = length(&specification["depth"]["depth"])?;
                spec.insert(
                    "length".to_owned(),
                    json!({"kind": "blind", "value": depth}),
                );
            }
            Some("tapped_standard") => {
                spec.insert("length".to_owned(), json!({"kind": "standard"}));
            }
            _ => {}
        }
        out.insert("thread".to_owned(), Value::Object(spec));
    }
    out.insert("series".to_owned(), json!([]));
    // The row's `both_sides` is read from this option of the design's hole.
    let options = match value.get("both_sides") {
        None => json!({}),
        Some(Value::Bool(true)) => json!({"solidedge:hole-side":
            {"kind":"text","value":{"kind":"literal","value":"both"}}}),
        Some(_) => return None,
    };
    out.insert("native_options".to_owned(), options);
    out.insert("source_settings".to_owned(), json!({}));
    Some(json!({"kind": "hole", "value": out}))
}

fn whole_sketch_pick(sketch: &str) -> Value {
    profile(sketch)
}

fn cosmetic_thread(value: &Value) -> Option<Value> {
    let known = [
        "face",
        "standard",
        "designation",
        "diameter",
        "pitch",
        "modeled",
        "extent",
    ];
    if value
        .as_object()?
        .keys()
        .any(|key| !known.contains(&key.as_str()))
    {
        return None;
    }
    let face = face_pick(face_ids(&value["face"])?)?;
    let mut standard = Map::new();
    standard.insert(
        "standard".to_owned(),
        json!(value["standard"].as_str().unwrap_or("ISO Metric profile")),
    );
    let mut spec = Map::new();
    match value["designation"].as_str() {
        Some(size) => {
            standard.insert("size".to_owned(), lit(json!(size)));
        }
        None => {
            if let Some(diameter) = value["diameter"].as_f64() {
                spec.insert("major_diameter".to_owned(), length(&json!(diameter))?);
            }
        }
    }
    spec.insert("standard".to_owned(), Value::Object(standard));
    if let Some(pitch) = value["pitch"].as_f64() {
        spec.insert("pitch".to_owned(), length(&json!(pitch))?);
    }
    if let Some(modeled) = value["modeled"].as_bool() {
        spec.insert("modeled".to_owned(), lit(json!(modeled)));
    }
    match value["extent"]["kind"].as_str() {
        Some("through") => {
            spec.insert("length".to_owned(), json!({"kind": "full"}));
        }
        Some("blind") => {
            spec.insert(
                "length".to_owned(),
                json!({"kind": "blind", "value": length(&value["extent"]["length"])?}),
            );
        }
        _ => {}
    }
    Some(
        json!({"kind": "thread", "value": {"face": face, "spec": spec,
        "native_options": {}, "source_settings": {}}}),
    )
}

#[allow(dead_code)]
fn unused() -> String {
    feature_id(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sketch_fixtures_keep_the_source_loop_inventory() {
        let sketch = json!({"id":"test:design:sketch#1","profiles":[
            [{"entity":"test:design:sketch-entity#1","reversed":true}],
            [{"entity":"test:design:sketch-entity#2","reversed":false}]]});
        let feature = json!({"id":"test:design:feature#1","definition":{"kind":"operation","value":{
            "kind":"sketch","value":{"sketch":{"kind":"planar","sketch":sketch["id"]}}}}});
        let context = Ctx::new(&[feature], std::slice::from_ref(&sketch));
        let converted = context.sketch(&sketch).unwrap();
        let typed: cadmpeg_ir::design::ops::sketch::Sketch =
            serde_json::from_value(converted.clone()).unwrap();
        assert_eq!(
            serde_json::to_value(typed).unwrap()["loops"],
            json!([
            {"kind":"boundary","value":[{"entity":"test:design:sketch-entity#1","reversed":true}]},
            {"kind":"boundary","value":[{"entity":"test:design:sketch-entity#2","reversed":false}]}])
        );
    }

    #[test]
    fn coordinate_system_fixtures_keep_the_resolved_design_frame() {
        let frame = json!({"origin":{"x":2.0,"y":3.0,"z":4.0},
            "x_axis":{"x":1.0,"y":0.0,"z":0.0},
            "y_axis":{"x":0.0,"y":1.0,"z":0.0},
            "z_axis":{"x":0.0,"y":0.0,"z":1.0}});
        for kind in ["datum_coordinate_system", "datum_frame"] {
            let converted = operation(&json!({"kind":kind,"value":{"frame":frame}}));
            let typed: cadmpeg_ir::design::feature::FeatureOperation =
                serde_json::from_value(converted.clone()).unwrap();
            assert_eq!(
                serde_json::to_value(typed).unwrap()["value"]["element"]["value"]["resolved"],
                frame
            );
            assert_eq!(converted["value"]["element"]["kind"], "frame");
        }
    }

    #[test]
    fn evaluations_are_ordered_and_unique_without_changing_the_kept_state() {
        let first = json!({"id": "test:design:evaluation#1", "content": {"kept": true}});
        let second = json!({"id": "test:design:evaluation#2", "content": {"kept": true}});
        let mut wire = json!({"design": {"evaluations": []}});
        store_evaluations(
            &mut wire,
            vec![second.clone(), first.clone(), second.clone()],
        );
        assert_eq!(wire["design"]["evaluations"], json!([first, second]));
        let original = wire.clone();
        let rows = wire["design"]["evaluations"].as_array().unwrap().clone();
        store_evaluations(&mut wire, rows);
        assert_eq!(wire, original);
    }

    #[test]
    fn surface_outputs_keep_the_sheet_body_kind() {
        assert_eq!(
            output(&json!("new_body"), Some(false)).unwrap()["body"],
            json!({"kind":"sheet"})
        );
    }

    #[test]
    fn product_history_stays_in_its_own_scope() {
        let mut wire = json!({"model": {"features": [
            {"id": "root", "definition": {"value": {"kind": "native", "value": {"kind": "Root"}}}},
            {"id": "child", "product_definition": "component", "definition": {
                "value": {"kind": "native", "value": {"kind": "Child"}}}}
        ]}});
        to_design(&mut wire);
        let scopes = wire["design"]["scopes"].as_array().unwrap();
        assert_eq!(scopes.len(), 2);
        assert_eq!(scopes[0]["definition"], SCOPE);
        let component = scopes
            .iter()
            .find(|row| row["definition"] == "component")
            .unwrap();
        let container = wire["design"]["containers"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["value"]["id"] == component["roots"][0])
            .unwrap();
        assert_eq!(
            container["value"]["members"],
            json!([{"kind": "feature", "value": "child"}])
        );
        assert_eq!(
            wire["design"]["features"][1]["definition"]["operation"]["value"]["kind"],
            "test:Child"
        );
    }

    #[test]
    fn parameters_follow_their_owners_product_scope() {
        let mut wire = json!({"model": {"features": [
            {"id": "child", "product_definition": "component", "definition": {
                "value": {"kind": "native", "value": {"kind": "Child"}}}}
        ], "parameters": [
            {"id": "height", "owner": "child", "name": "Height",
                "value": {"kind": "length", "value": 10.0}}
        ]}});
        to_design(&mut wire);
        assert_eq!(wire["design"]["parameters"][0]["scope"], "component");
        assert_eq!(wire["design"]["parameters"][0]["owner"]["value"], "child");
    }

    #[test]
    fn spline_payload_contains_only_the_curve_fields() {
        let curve = json!({"degree": 2, "knots": [0., 0., 0., 1., 1., 1.],
            "poles": {"kind": "polynomial", "points": [
                {"u": 0., "v": 0.}, {"u": 1., "v": 2.}, {"u": 2., "v": 0.}]}, "periodic": false});
        let row = entity(&json!({"id": "spline", "sketch": "sketch",
            "geometry": {"kind": "nurbs", "curve": curve}}));
        assert_eq!(row["definition"]["value"]["value"], curve);
    }
}

#[cfg(test)]
mod preservation_tests {
    use super::*;

    #[test]
    fn geometry_edits_preserve_the_original_design_records() {
        let mut wire = serde_json::to_value(cadmpeg_ir::examples::unit_cube().unwrap()).unwrap();
        // Start from the example's own design so every arena and the name table cadmpeg
        // requires are present, then state the records this test checks.
        if let Some(design) = wire["design"].as_object_mut() {
            design.insert(
                "scopes".to_owned(),
                json!([{"definition": SCOPE, "roots": [TIMELINE],
                    "active_arrangements": [], "occurrences": {}, "current": [], "unproduced": []}]),
            );
            design.insert(
                "containers".to_owned(),
                json!([{"kind": "ordered", "value": {"id": TIMELINE,
                    "kind": "timeline", "members": [{"kind": "feature", "value": feature_id(1)}],
                    "folders": [], "rollback": {"kind": "end"}}}]),
            );
            design.insert(
                "features".to_owned(),
                json!([super::super::datum(1, "Reference plane")]),
            );
        }
        let ir = dutchman_core::ir_wire::from_value(wire).unwrap();
        let mut view = dutchman_core::ir_wire::to_value(&ir).unwrap();
        let original = view["design"].clone();
        view["geometry"]["bodies"][0]["name"] = json!("Renamed solid");
        let rebuilt = from_value(view).unwrap();
        let result = dutchman_core::ir_wire::to_value(&rebuilt).unwrap();
        assert_eq!(result["design"], original);
        assert_eq!(
            result["geometry"]["bodies"][0]["name"],
            json!("Renamed solid")
        );
    }
}

#[cfg(test)]
mod face_extent_schema_tests {
    use super::*;

    #[test]
    fn current_extent_faces_name_the_producer_and_keep_each_identity() {
        let selection = extent_faces(&json!({"kind":"resolved","value":{"faces":[
            "test:input:face#top", "test:input:face#bottom"]}}))
        .unwrap();
        let _: cadmpeg_ir::design::selection::SetSelection =
            serde_json::from_value(selection.clone()).unwrap();
        let picks = selection["picks"]["value"].as_array().unwrap();
        for pick in picks {
            assert_eq!(
                pick["target"],
                json!({"kind":"feature_result","value":feature_id(1)})
            );
        }
        assert_eq!(
            picks[0]["resolved"],
            json!([{"kind":"face","value":"test:input:face#top"},
                {"kind":"face","value":"test:input:face#bottom"}])
        );
        assert_eq!(picks.len(), 1);
        let historical = extent_faces(&json!({"kind":"historical","value":{
            "faces":["test:input:face#top"],"state":"test:input:state#1"}}))
        .unwrap();
        assert_eq!(historical["at"]["kind"], "input");
    }

    #[test]
    fn outside_cuts_survive_model_view_translation() {
        for outside in [false, true] {
            let value = json!({"profile":{"kind":"sketch","value":"test:design:sketch#1"},
                "direction":{"kind":"profile_normal"},"start":{"kind":"profile_plane"},
                "extent":{"kind":"one_sided","side":{"termination":{"kind":"through_all"}}},
                "op":"cut","outside":{"kind":"literal","value":outside}});
            let operation = extrude(&value).unwrap();
            let _: cadmpeg_ir::design::feature::FeatureOperation =
                serde_json::from_value(operation.clone()).unwrap();
            assert_eq!(operation["value"]["outside"], value["outside"]);
        }
    }

    #[test]
    fn face_limits_and_origins_use_typed_design_operands() {
        let faces = json!({"kind":"resolved","value":{"faces":["test:input:face#top"]}});
        let mut value = json!({"profile":{"kind":"sketch","value":"test:design:sketch#1"},
            "direction":{"kind":"profile_normal"},"start":{"kind":"profile_plane"},
            "extent":{"kind":"one_sided","side":{"termination":{"kind":"to_face","face":faces,"offset":2.0}}},"op":"new_body"});
        for from_face in [false, true] {
            if from_face {
                value["start"] = json!({"kind":"from_face","face":faces,"offset":1.0});
            }
            let operation = extrude(&value).unwrap();
            let _: cadmpeg_ir::design::feature::FeatureOperation =
                serde_json::from_value(operation).unwrap();
        }
    }
}

#[cfg(test)]
mod block_operand_tests {
    use super::*;

    #[test]
    fn datum_plane_frames_use_unit_directions() {
        let row = datum_plane(&json!({"frame":{
            "origin":{"x":37.0,"y":-23.0,"z":10.0},
            "normal":{"x":0.0,"y":0.0,"z":-2.0},
            "u_axis":{"x":3.0,"y":0.0,"z":0.0}}}))
        .unwrap();
        let _: cadmpeg_ir::design::feature::FeatureOperation =
            serde_json::from_value(row.clone()).unwrap();
        let resolved = &row["value"]["element"]["value"]["resolved"];
        assert_eq!(resolved["origin"], json!({"x":37.0,"y":-23.0,"z":10.0}));
        assert_eq!(resolved["normal"], json!({"x":0.0,"y":0.0,"z":-1.0}));
        assert_eq!(resolved["x_axis"], json!({"x":1.0,"y":0.0,"z":0.0}));
    }

    #[test]
    fn plane_and_unresolved_vertex_ends_use_typed_limits() {
        for end in [
            json!({"kind":"to_plane","plane":{"origin":{"x":0,"y":0,"z":10},
                "normal":{"x":0,"y":0,"z":-2},"u_axis":{"x":1,"y":0,"z":0}}}),
            json!({"kind":"to_vertex","vertex":{"kind":"native","value":"synthetic vertex"}}),
        ] {
            let row = side_end(&json!({"termination":end})).unwrap();
            let _: cadmpeg_ir::design::ops::shared::Limit<cadmpeg_ir::scalar::Length> =
                serde_json::from_value(row).unwrap();
        }
    }

    #[test]
    fn offset_datum_uses_signed_distance_along_the_unit_normal() {
        let row = offset_datum(&json!({"reference":{"kind":"resolved_plane","frame":{
            "origin":{"x":9,"y":0,"z":0},"normal":{"x":2,"y":0,"z":0},
            "u_axis":{"x":0,"y":3,"z":0}}},"distance":-5}))
        .unwrap();
        assert_eq!(
            row["value"]["element"]["value"]["resolved"]["origin"]["x"],
            4.0
        );
    }
}

#[cfg(test)]
mod ring_adapter_tests {
    use super::*;
    #[test]
    fn unresolved_revolve_and_symmetric_through_cut_are_typed() {
        let ring =
            revolve(&json!({"construction":{"kind":"unresolved","value":{}},"op":"new_body"}))
                .unwrap();
        let _: cadmpeg_ir::design::feature::FeatureOperation =
            serde_json::from_value(ring).unwrap();
        let cut = extrude(&json!({"profile":{"kind":"sketch","value":"test:design:sketch#1"},"direction":{"kind":"profile_normal"},"start":{"kind":"profile_plane"},"extent":{"kind":"symmetric","side":{"termination":{"kind":"through_all"}}},"op":"cut"})).unwrap();
        assert_eq!(cut["value"]["span"]["start"]["kind"], "through_all");
        let _: cadmpeg_ir::design::feature::FeatureOperation = serde_json::from_value(cut).unwrap();
    }
}

#[cfg(test)]
mod hole_encoding_tests {
    use super::*;

    #[test]
    fn revolve_axis_retains_its_selected_sketch_line() {
        let row = revolve(&json!({"op":"new_body","construction":{"kind":"resolved","value":{
            "profile":{"kind":"sketch","value":"test:model:sketch#1"},
            "axis":{"origin":{"x":0.0,"y":0.0,"z":0.0},"direction":{"x":0.0,"y":0.0,"z":1.0},
                "reference":{"kind":"sketch_curves","value":{"sketch":"test:model:sketch#1","curves":["test:model:sketch-entity#1"]}}},
            "extent":{"kind":"one_sided","termination":{"kind":"angle","angle":1.0}}
        }}})).unwrap();
        let _: cadmpeg_ir::design::feature::FeatureOperation =
            serde_json::from_value(row.clone()).unwrap();
        assert_eq!(
            row.pointer("/value/axis/inputs/0/reference/value/picks/value/0/target/value"),
            Some(&json!("test:model:sketch-entity#1"))
        );
    }

    #[test]
    fn axis_and_directed_locations_keep_distinct_evidence() {
        let operation = hole(&json!({"placements":[
            {"kind":"axis","origin":{"x":5.0,"y":5.0,"z":6.0},"axis":{"x":0.0,"y":0.0,"z":1.0}},
            {"kind":"directed","position":{"x":7.0,"y":7.0,"z":10.0},"direction":{"x":0.0,"y":0.0,"z":-1.0}}
        ],"shape":{"diameter":4.0,"construction":{"kind":"form","value":{"kind":{"kind":"simple"}}}},
        "extent":{"kind":"through_all"}})).unwrap();
        let points = operation["value"]["positions"]["value"].as_array().unwrap();
        assert!(points[0].get("resolved").is_none());
        assert_eq!(points[1]["resolved"]["z"], 10.0);
        assert_eq!(
            points[1]["inputs"][0]["reference"]["value"]["resolved"]["direction"]["z"],
            -1.0
        );
        serde_json::from_value::<cadmpeg_ir::design::ops::dressup::Hole>(
            operation["value"].clone(),
        )
        .unwrap();
    }
}

#[cfg(test)]
mod sibling_edit_tests {
    use super::*;

    #[test]
    fn editing_a_sibling_keeps_the_original_design_operands() {
        let mut wire = serde_json::to_value(cadmpeg_ir::examples::unit_cube().unwrap()).unwrap();
        let original = super::super::feature(
            1,
            "Unchanged",
            super::super::extrude(1, Some(super::super::blind(10.0)), super::super::new_body()),
        );
        wire["design"]["features"] =
            json!([original, super::super::native(2, "Sibling", "before")]);
        wire["design"]["scopes"] = json!([{"definition":SCOPE,"roots":[TIMELINE],
            "active_arrangements":[],"occurrences":{},"current":[],"unproduced":[]}]);
        wire["design"]["containers"] = json!([{"kind":"ordered","value":{
            "id":TIMELINE,"kind":"timeline","folders":[],"rollback":{"kind":"end"},"members":[
                {"kind":"feature","value":feature_id(1)},
                {"kind":"feature","value":feature_id(2)}]}}]);
        let ir = dutchman_core::ir_wire::from_value(wire).unwrap();
        let mut wire = dutchman_core::ir_wire::to_value(&ir).unwrap();
        let original = wire["design"]["features"][0].clone();
        wire["model"]["features"][1]["name"] = json!("Edited sibling");
        wire["model"]["feature_input_topologies"] = json!([]);
        to_design(&mut wire);
        assert_eq!(wire["design"]["features"][0], original);
        assert_eq!(wire["design"]["features"][1]["name"], "Edited sibling");
    }

    #[test]
    fn sketch_identity_prefixes_do_not_share_an_owner() {
        let row = json!({"id":feature_id(1),"definition":{
            "kind":"operation","value":{"kind":"sketch","value":{
                "sketch":{"kind":"planar","sketch":"test:model:sketch#10"}}}}});
        assert!(!references(&row["definition"], "test:model:sketch#1"));
        assert!(references(&row["definition"], "test:model:sketch#10"));
    }
}

#[cfg(test)]
mod sheet_output_tests {
    use super::*;

    #[test]
    fn sheet_outputs_keep_the_boolean_operation() {
        let row = output(&json!("new_body"), Some(false)).unwrap();
        assert_eq!(row["body"], json!({"kind":"sheet"}));
        assert_eq!(row["boolean"], json!({"kind":"new_body"}));
    }
}

#[cfg(test)]
mod unused_sketch_tests {
    use super::*;

    #[test]
    fn retained_reference_sketch_keeps_its_stated_surviving_owner() {
        let features = vec![json!({"id":feature_id(1),"definition":{"kind":"operation",
            "value":{"kind":"stored_geometry","value":{}}}})];
        let sketches =
            vec![json!({"id":"test:design:sketch#1", "placement":{"kind":"unresolved"}})];
        let mut ctx = Ctx::new(&features, &sketches);
        assert!(ctx.sketch(&sketches[0]).is_none());
        let design = json!({"sketches":[{"id":"test:design:sketch#1","owner":feature_id(1)}]});
        ctx.retain_stated_owners(&design, &features);
        assert_eq!(ctx.sketch(&sketches[0]).unwrap()["owner"], feature_id(1));
        let mut missing = Ctx::new(&features, &sketches);
        missing.retain_stated_owners(&design, &[]);
        assert!(missing.sketch(&sketches[0]).is_none());
        let mut changed = Ctx {
            datum_dependencies: Default::default(),
            owners: BTreeMap::from([("test:design:sketch#1".to_owned(), "new-owner".to_owned())]),
            native: Default::default(),
        };
        changed.retain_stated_owners(&design, &features);
        assert_eq!(changed.owners["test:design:sketch#1"], "new-owner");
    }

    #[test]
    fn unused_sketch_does_not_precede_a_primitive() {
        let mut wire = json!({"model":{
            "features":[{"id":feature_id(1),"ordinal":0,"definition":{"kind":"operation",
                "value":{"kind":"sphere","value":{"center":{"x":0,"y":0,"z":0},"radius":5,"op":"new_body"}}}}],
            "sketches":[{"id":"test:design:sketch#unused","placement":{"kind":"unresolved"}}]}});
        to_design(&mut wire);
        assert!(wire["design"]["sketches"].as_array().unwrap().is_empty());
        assert_eq!(wire["design"]["features"].as_array().unwrap().len(), 1);
        assert_eq!(
            wire["design"]["features"][0]["definition"]["operation"]["kind"],
            "primitive"
        );
    }
}

#[cfg(test)]
mod native_selection_tests {
    use super::*;

    #[test]
    fn native_candidates_keep_the_carrier_and_entity_candidates() {
        let selection = swept_profile(&json!({"kind":"sketch_selection","value":{
            "sketch":"test:model:sketch#1", "selections":["test:model:sketch-entity#1", "test:native:selection#1"]
        }})).unwrap();
        let _: cadmpeg_ir::design::selection::OrderedSelection =
            serde_json::from_value(selection.clone()).unwrap();
        let picks = selection["picks"]["value"].as_array().unwrap();
        assert_eq!(picks[0]["target"]["kind"], "sketch");
        assert_eq!(picks[1]["target"]["kind"], "native");
        assert_eq!(
            picks[1]["native"]["value"]["value"],
            "test:model:sketch-entity#1"
        );
        assert_eq!(picks[2]["target"]["kind"], "native");
        assert_eq!(
            picks[2]["native"]["value"]["value"],
            "test:native:selection#1"
        );
    }
    #[test]
    fn native_curve_candidates_remain_distinct_from_exact_entity_picks() {
        let ids = json!(["test:model:sketch-entity#1", "test:model:sketch-entity#2"]);
        let candidate = swept_profile(&json!({"kind":"sketch_selection","value":{
            "sketch":"test:model:sketch#1","selections":ids
        }}))
        .unwrap();
        let exact = swept_profile(&json!({"kind":"sketch_entities","value":{
            "sketch":"test:model:sketch#1","entities":ids
        }}))
        .unwrap();
        let _: cadmpeg_ir::design::selection::OrderedSelection =
            serde_json::from_value(candidate.clone()).unwrap();
        let _: cadmpeg_ir::design::selection::OrderedSelection =
            serde_json::from_value(exact.clone()).unwrap();
        let hints: Vec<_> = candidate["picks"]["value"]
            .as_array()
            .unwrap()
            .iter()
            .skip(1)
            .map(|pick| {
                assert_eq!(pick["target"]["kind"], "native");
                pick["native"]["value"]["value"].clone()
            })
            .collect();
        assert_eq!(json!(hints), ids);
        let selected: Vec<_> = exact["picks"]["value"]
            .as_array()
            .unwrap()
            .iter()
            .map(|pick| {
                assert_eq!(pick["target"]["kind"], "sketch_entity");
                assert!(pick.get("native").is_none());
                pick["target"]["value"].clone()
            })
            .collect();
        assert_eq!(json!(selected), ids);
    }
}

#[cfg(test)]
mod closed_profile_tests {
    use super::*;

    #[test]
    fn reference_loops_keep_identities_and_refuse_open_or_branched_lines() {
        let edge = |id, a, b| {
            json!({"id":id,"sketch":"sketch","geometry":{
            "kind":"line","start":{"u":a,"v":0},"end":{"u":b,"v":0}}})
        };
        let mut wire = json!({"model":{"sketches":[{"id":"sketch","profiles":[]}],
            "sketch_entities":[edge("a",0,1),edge("b",2,1),edge("c",2,0)]}});
        restore_closed_profiles(&mut wire);
        let ring = &wire["model"]["sketches"][0]["profiles"][0];
        assert_eq!(ring.as_array().unwrap().len(), 3);
        assert!(ring
            .as_array()
            .unwrap()
            .iter()
            .any(|edge| edge["reversed"] == true));
        for extra in [false, true] {
            wire["model"]["sketches"][0]["profiles"] = json!([]);
            if extra {
                wire["model"]["sketch_entities"]
                    .as_array_mut()
                    .unwrap()
                    .push(edge("d", 0, 3));
            } else {
                wire["model"]["sketch_entities"]
                    .as_array_mut()
                    .unwrap()
                    .pop();
            }
            restore_closed_profiles(&mut wire);
            assert_eq!(wire["model"]["sketches"][0]["profiles"], json!([]));
        }
    }
}
