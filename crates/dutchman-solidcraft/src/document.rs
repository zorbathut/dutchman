//! The design document, in one of two shapes:
//!
//! - an **import design**: what SolidCraft makes of a file it imports as STEP;
//! - a **history design**: the replayed history, then the original geometry as an import,
//!   suppressed, at the end of the timeline, unless the history already is that geometry.
//!
//! SolidCraft reads an import's assembly tree from the STEP itself. Imports receiving
//! explicit looks also name their output bodies so each look has a stable target.

use std::collections::HashSet;

use dutchman_core::{Model, Report, Severity};
use serde_json::{json, Value};

use crate::history::History;
use crate::{SolidCraftVersion, FORMAT};

/// The timeline name of the original geometry in a history design.
pub(crate) const ORIGINAL: &str = "Original geometry (imported)";

/// The Remove feature that takes the bodies of a partial history away before its Import.
pub(crate) const REMOVE: &str = "Remove converted bodies";

/// The name of the Import holding what a partial history does not convert: the source's
/// final shape, from the first feature the timeline does not hold.
pub(crate) fn rest_name(_from: Option<&str>) -> String {
    "Rest of the design".to_owned()
}

/// Whether an Import feature of that name holds the source's final shape.
pub(crate) fn is_original_name(name: &str) -> bool {
    name == ORIGINAL || name.starts_with("Rest of the design")
}

/// SolidCraft's longest component name.
const MAX_COMPONENT_NAME: usize = 128;

/// The ids SolidCraft gives the parts of a fresh import: its component, the component's
/// occurrence, and the Import feature.
const COMPONENT: u64 = 1;
const OCCURRENCE: u64 = 2;
pub(crate) const FEATURE: u64 = 3;

/// The identity placement, column-major.
pub(crate) const IDENTITY: [[f64; 4]; 4] = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
    [0.0, 0.0, 0.0, 1.0],
];

/// A row-major 3 × 4 rigid transform as SolidCraft's column-major 4 × 4.
pub(crate) const fn column_major(rows: &[[f64; 4]; 3]) -> [[f64; 4]; 4] {
    let [r0, r1, r2] = *rows;
    let [a0, b0, c0, d0] = r0;
    let [a1, b1, c1, d1] = r1;
    let [a2, b2, c2, d2] = r2;
    [
        [a0, a1, a2, 0.0],
        [b0, b1, b2, 0.0],
        [c0, c1, c2, 0.0],
        [d0, d1, d2, 1.0],
    ]
}

/// Rotation from a Y-up source coordinate system to SolidCraft's default Z-up
/// coordinate system (+90° about +X: X -> X, Y -> Z, Z -> -Y), column-major.
pub(crate) const STAND_UP_Y_TO_Z: [[f64; 4]; 4] =
    column_major(&dutchman_core::placement::STAND_UP_Y_TO_Z);

/// A design holding the model as one Import feature in its own component, the STEP text kept
/// in the container at `step_blob`.
pub(crate) fn import_design(model: &Model, step_blob: &str, stand_up: bool) -> Value {
    let component = component_name(&model.name);
    let transform = if stand_up { STAND_UP_Y_TO_Z } else { IDENTITY };
    json!({
        "format": FORMAT,
        "name": model.name,
        "units": "mm",
        "params": [],
        "next_id": FEATURE + 1,
        "components": [{ "id": COMPONENT, "name": component, "parent": 0 }],
        "occurrences": [{
            "id": OCCURRENCE,
            "name": format!("{component}:1"),
            "component": COMPONENT,
            "parent": 0,
            "grounded": false,
            "transform": transform,
        }],
        "features": [import_feature(model, FEATURE, &feature_name(model), Some(COMPONENT), false, step_blob)],
    })
}

/// Applies explicit import body names and their definition-level looks.
pub(crate) fn import_looks(doc: &mut Value, looks: &History) {
    if !looks.hidden_bodies.is_empty() {
        if let Some(fields) = doc.as_object_mut() {
            let visibility = fields.entry("visibility").or_insert_with(|| json!({}));
            if let Some(visibility) = visibility.as_object_mut() {
                visibility.insert("hidden_bodies".to_owned(), json!(looks.hidden_bodies));
            }
        }
    }
    if let Some(names) = looks.import_body_names() {
        if let Some(fields) = doc
            .get_mut("features")
            .and_then(Value::as_array_mut)
            .and_then(|features| features.first_mut())
            .and_then(Value::as_object_mut)
        {
            fields.insert("body_names".to_owned(), names.clone());
        }
    }
    if let (false, Some(fields)) = (
        looks.looks.is_empty() && looks.face_looks.is_empty(),
        doc.as_object_mut(),
    ) {
        fields.insert(
            "appearances".to_owned(),
            json!({"bodies": looks.looks, "faces": looks.face_looks}),
        );
    }
}

/// Names and colors the visible final shape beside an editable history copy.
pub(crate) fn original_looks(doc: &mut Value, looks: &History) {
    if !looks.hidden_bodies.is_empty() {
        if let Some(fields) = doc.as_object_mut() {
            let visibility = fields.entry("visibility").or_insert_with(|| json!({}));
            if let Some(visibility) = visibility.as_object_mut() {
                visibility.insert("hidden_bodies".to_owned(), json!(looks.hidden_bodies));
            }
        }
    }
    if let Some(names) = looks.import_body_names() {
        if let Some(fields) = doc
            .get_mut("features")
            .and_then(Value::as_array_mut)
            .and_then(|features| {
                features.iter_mut().rev().find(|f| {
                    f.get("type").and_then(Value::as_str) == Some("import")
                        && f.get("name")
                            .and_then(Value::as_str)
                            .is_some_and(is_original_name)
                })
            })
            .and_then(Value::as_object_mut)
        {
            fields.insert("body_names".to_owned(), names.clone());
        }
    }
    if looks.looks.is_empty() && looks.face_looks.is_empty() {
        return;
    }
    let Some(fields) = doc.as_object_mut() else {
        return;
    };
    let appearances = fields.entry("appearances").or_insert_with(|| json!({}));
    let Some(appearances) = appearances.as_object_mut() else {
        return;
    };
    if let Some(bodies) = appearances
        .entry("bodies")
        .or_insert_with(|| json!({}))
        .as_object_mut()
    {
        bodies.extend(
            looks
                .looks
                .iter()
                .map(|(name, look)| (name.clone(), look.clone())),
        );
    }
    if let Some(faces) = appearances
        .entry("faces")
        .or_insert_with(|| json!([]))
        .as_array_mut()
    {
        faces.extend(looks.face_looks.iter().cloned());
    }
}

/// A reader can opt in to retaining parameters without a mapped sketch.
fn retain_parameters(model: &Model) -> bool {
    crate::source_params::of(model).iter().any(|parameter| {
        parameter
            .properties
            .get("retain_without_sketches")
            .map(String::as_str)
            == Some("true")
    })
}

/// Appends mapped sketches to the import's component, hidden but editable. Parameters stay
/// available to their dimensions; none of the body-building history is retained.
pub(crate) fn keep_sketches(doc: &mut Value, references: &History, model: &Model) {
    if references.features.is_empty() && (!retain_parameters(model) || references.params.is_empty())
    {
        return;
    }
    let mut references = references.clone();
    references.relocate(FEATURE, COMPONENT, "", &mut Default::default());
    let hidden: Vec<Value> = references
        .features
        .iter()
        .filter_map(|feature| feature.get("id").cloned())
        .collect();
    if let Some(features) = doc.get_mut("features").and_then(Value::as_array_mut) {
        features.extend(references.features);
    }
    if let Some(fields) = doc.as_object_mut() {
        fields.insert("params".to_owned(), json!(references.params));
        fields.insert("next_id".to_owned(), json!(references.next_id));
        let visibility = fields.entry("visibility").or_insert_with(|| json!({}));
        if let Some(visibility) = visibility.as_object_mut() {
            visibility.insert("hidden_sketches".to_owned(), json!(hidden));
        }
    }
}

/// Which side of a history design is live.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Live {
    /// The replayed history, as the design is written.
    History,
    /// As `History`, without the original geometry: for a history that already is that
    /// geometry, and for replaying steps that build no body.
    Whole,
    /// The editable history, then a Remove of the bodies it made, then the original as one
    /// Import named for the feature it starts at, all in the part's own component.
    Partial,
    /// Editable history in a hidden component; the final original remains visible. Written
    /// for a partial history whose bodies SolidCraft could not name, or a SolidCraft without
    /// the Remove feature.
    PartialHidden,
    /// As `Partial`, for a whole history that could not be checked against the original.
    Unverified,
    /// The original geometry, with the history suppressed: what the replay is checked against.
    Original,
}

/// The document of a design holding `params` and no geometry or features.
pub(crate) fn parameters_design(model: &Model, params: &[Value]) -> Value {
    json!({
        "format": FORMAT,
        "name": model.name,
        "units": "mm",
        "params": params,
        "next_id": 1,
        "features": [],
    })
}

/// A design holding the replayed `history`, then the original geometry (STEP at
/// `step_blob`) as an Import at the end of the timeline, with only the `live` side
/// unsuppressed.
pub(crate) fn history_design(
    model: &Model,
    history: &History,
    step_blob: &str,
    live: Live,
    target: SolidCraftVersion,
    stand_up: bool,
) -> Value {
    let mut history = history.clone();
    let hidden = matches!(live, Live::PartialHidden | Live::Unverified);
    let wrap_in_occurrence = hidden || stand_up;
    let component = history.next_id;
    let occurrence = component.saturating_add(1);
    if wrap_in_occurrence {
        history.relocate(0, component, "", &mut Default::default());
        history.next_id = occurrence.saturating_add(1);
    }
    if live == Live::Partial {
        // The bodies the history made are taken away before the imported shape, so their
        // looks have nothing to color.
        history.looks.clear();
        history.face_looks.clear();
    }
    let mut features = history.features.clone();
    strip_outside_marks(&mut features);
    if hidden {
        // The visible Import is the part; the hidden copy builds no second body.
        crate::history::suppress_bodies(&mut features);
    }
    if live == Live::Original {
        for feature in &mut features {
            if let Some(fields) = feature.as_object_mut() {
                fields.insert("suppressed".to_owned(), Value::Bool(true));
            }
        }
    }
    let mut original = history.next_id;
    let removal = (live == Live::Partial)
        .then(|| history.replayed_bodies.clone())
        .flatten()
        .filter(|bodies| !bodies.is_empty());
    if let Some(bodies) = removal {
        let mut remove = json!({
            "id": original,
            "name": REMOVE,
            "type": "remove",
            "suppressed": false,
            "bodies": bodies,
        });
        if let (true, Some(fields)) = (wrap_in_occurrence, remove.as_object_mut()) {
            fields.insert("component".to_owned(), json!(component));
        }
        features.push(remove);
        original = original.saturating_add(1);
    }
    let original_name = if live == Live::Partial {
        rest_name(history.rest_from.as_deref())
    } else {
        ORIGINAL.to_owned()
    };
    let (orig_component, orig_occurrence, original_feature_comp) = if hidden && stand_up {
        let comp = original.saturating_add(1);
        let occ = comp.saturating_add(1);
        (Some(comp), Some(occ), Some(comp))
    } else if wrap_in_occurrence && !hidden {
        (None, None, Some(component))
    } else {
        (None, None, None)
    };
    if live != Live::Whole {
        features.push(import_feature(
            model,
            original,
            &original_name,
            original_feature_comp,
            live == Live::History,
            step_blob,
        ));
    }
    // With a stopped history, the sketches no kept feature builds on belong to features the
    // import holds. They go in one folder after the import, so they do not read as failed
    // features.
    let folded = if live == Live::Partial {
        history.folded_sketches()
    } else {
        Vec::new()
    };
    if !folded.is_empty() {
        let is_folded = |feature: &Value| {
            feature
                .get("id")
                .and_then(Value::as_u64)
                .is_some_and(|id| folded.contains(&id))
        };
        let (moved, mut kept): (Vec<Value>, Vec<Value>) = features.into_iter().partition(is_folded);
        kept.extend(moved);
        features = kept;
    }
    debug_assert_eq!(
        crate::history::order::forward(&features),
        None,
        "a step is written before what it uses"
    );
    let next_id = if let Some(occ) = orig_occurrence {
        occ.saturating_add(1)
    } else if live == Live::Whole && wrap_in_occurrence {
        history.next_id
    } else {
        original.saturating_add(1)
    };
    let mut doc = json!({
        "format": FORMAT,
        "name": model.name,
        "units": "mm",
        "params": history.params,
        "next_id": next_id,
        "features": features,
    });
    // The rollback bar of the source: SolidCraft's timeline marker counts the features kept
    // active. Only a design whose last feature is the live one can carry it: with the original
    // alongside (`Original`, `Partial`, `Unverified`) the features after the bar would hide
    // the original import appended after them.
    if let (Some(marker), true, Some(fields)) = (
        history.timeline_marker(),
        matches!(live, Live::History | Live::Whole) && !history.switched_off,
        doc.as_object_mut(),
    ) {
        fields.insert("marker".to_owned(), json!(marker));
    }
    if let (Some(first), Some(fields)) = (history.sheet_rules.first(), doc.as_object_mut()) {
        fields.insert(
            "sheet".to_owned(),
            json!({"active": first.get("name"), "rules": history.sheet_rules}),
        );
    }
    let mut next_id = next_id;
    if let (false, Some(fields)) = (folded.is_empty(), doc.as_object_mut()) {
        fields.insert(
            "timeline_groups".to_owned(),
            json!([{
                "id": next_id,
                "name": FOLDED_NAME,
                "features": folded,
                "parent": null,
            }]),
        );
        next_id = next_id.saturating_add(1);
        fields.insert("next_id".to_owned(), json!(next_id));
    }
    if let (true, Some(fields)) = (wrap_in_occurrence, doc.as_object_mut()) {
        if hidden {
            let part = if live == Live::Unverified {
                "Editable history (unverified)"
            } else {
                "Editable history (partial)"
            };
            let hist_transform = if stand_up { STAND_UP_Y_TO_Z } else { IDENTITY };
            let mut components = vec![editable_history_component(component, part, 0, target)];
            let mut occurrences = vec![json!({
                "id": occurrence,
                "name": format!("{part}:1"),
                "component": component,
                "parent": 0,
                "grounded": true,
                "transform": hist_transform,
            })];
            if let (Some(orig_comp), Some(orig_occ)) = (orig_component, orig_occurrence) {
                let cname = component_name(&model.name);
                components.push(json!({"id": orig_comp, "name": cname, "parent": 0}));
                occurrences.push(json!({
                    "id": orig_occ,
                    "name": format!("{cname}:1"),
                    "component": orig_comp,
                    "parent": 0,
                    "grounded": false,
                    "transform": STAND_UP_Y_TO_Z,
                }));
            }
            fields.insert("components".to_owned(), json!(components));
            fields.insert("occurrences".to_owned(), json!(occurrences));
            let sketches: Vec<Value> = history
                .features
                .iter()
                .filter(|f| f.get("type").and_then(Value::as_str) == Some("sketch"))
                .filter_map(|f| f.get("id").cloned())
                .collect();
            let mut visibility = serde_json::Map::new();
            visibility.insert("hidden_occurrences".to_owned(), json!([[occurrence]]));
            visibility.insert("hidden_sketches".to_owned(), json!(sketches));
            if !history.hidden_bodies.is_empty() {
                visibility.insert("hidden_bodies".to_owned(), json!(history.hidden_bodies));
            }
            fields.insert("visibility".to_owned(), Value::Object(visibility));
        } else {
            let cname = component_name(&model.name);
            let components = vec![json!({"id": component, "name": cname, "parent": 0})];
            let occurrences = vec![json!({
                "id": occurrence,
                "name": format!("{cname}:1"),
                "component": component,
                "parent": 0,
                "grounded": false,
                "transform": STAND_UP_Y_TO_Z,
            })];
            fields.insert("components".to_owned(), json!(components));
            fields.insert("occurrences".to_owned(), json!(occurrences));
        }
    }
    // A body the source hides stays hidden when the history rebuilds it.
    let rebuilt = matches!(live, Live::History | Live::Whole);
    // A sketch the source hides stays hidden too, as does one no feature builds on.
    let mut hidden_sketches = history.hidden_sketches();
    for id in &folded {
        if !hidden_sketches.contains(&json!(id)) {
            hidden_sketches.push(json!(id));
        }
    }
    if let (true, Some(fields)) = (rebuilt || live == Live::Partial, doc.as_object_mut()) {
        let mut visibility = serde_json::Map::new();
        if rebuilt && !history.hidden_bodies.is_empty() {
            visibility.insert("hidden_bodies".to_owned(), json!(history.hidden_bodies));
        }
        if !hidden_sketches.is_empty() {
            visibility.insert("hidden_sketches".to_owned(), json!(hidden_sketches));
        }
        if !visibility.is_empty() {
            fields.insert("visibility".to_owned(), Value::Object(visibility));
        }
    }

    let has_looks = !history.looks.is_empty() || !history.face_looks.is_empty();
    if let (true, Some(fields)) = (has_looks, doc.as_object_mut()) {
        let mut appearances = json!({"bodies": history.looks});
        if let (false, Some(look_fields)) =
            (history.face_looks.is_empty(), appearances.as_object_mut())
        {
            look_fields.insert("faces".to_owned(), json!(history.face_looks));
        }
        fields.insert("appearances".to_owned(), appearances);
    }
    doc
}

/// The name of the timeline folder holding the sketches of features the import holds.
/// SolidCraft shows the folder's feature count beside its name, so the name carries none.
pub(crate) const FOLDED_NAME: &str = "Source sketches";

/// The report line for that folder. SolidCraft's folders keep no description or open state in
/// the design, so the explanation goes here.
pub(crate) fn folded_note(count: usize) -> String {
    format!(
        "{count} sketch(es) from the original file whose features are part of the imported shape \
         are in the timeline folder \"{FOLDED_NAME}\", hidden; kept for reference, they build nothing here"
    )
}

/// A hidden editable-history copy. Hiding its History bar entries leaves rebuilding and
/// Browser access intact; older targets keep their existing component fields.
pub(crate) fn editable_history_component(
    id: u64,
    name: &str,
    parent: u64,
    target: SolidCraftVersion,
) -> Value {
    let mut component = json!({"id": id, "name": name, "parent": parent});
    if target >= SolidCraftVersion::V0_30_0 {
        if let Some(fields) = component.as_object_mut() {
            fields.insert("history_hidden".to_owned(), Value::Bool(true));
        }
    }
    component
}

/// Whether `component` is an [`editable_history_component`].
pub(crate) fn is_editable_history(component: &Value) -> bool {
    component.get("history_hidden").and_then(Value::as_bool) == Some(true)
        || component
            .get("name")
            .and_then(Value::as_str)
            .is_some_and(|name| name.starts_with("Editable history ("))
}

/// An Import feature holding the model's STEP restatement, in `component` (the root when
/// `None`).
pub(crate) fn import_feature(
    model: &Model,
    id: u64,
    name: &str,
    component: Option<u64>,
    suppressed: bool,
    step_blob: &str,
) -> Value {
    let mut feature = json!({
        "id": id,
        "name": name,
        "type": "import",
        "suppressed": suppressed,
        "file": source_file(model),
        "step": "",
        "step_blob": step_blob,
    });
    if let (Some(component), Some(fields)) = (component, feature.as_object_mut()) {
        fields.insert("component".to_owned(), json!(component));
    }
    feature
}

/// Attributes have no per-occurrence or evaluation-state destination in the writer.
pub(crate) fn report_scoped_attributes(model: &Model, report: &mut Report) {
    let mut seen = report
        .losses()
        .iter()
        .filter(|loss| loss.subject == "attributes")
        .map(|loss| loss.detail.clone())
        .collect();
    report_scoped_attributes_with_seen(model, report, &mut seen);
}

fn report_scoped_attributes_with_seen(
    model: &Model,
    report: &mut Report,
    seen: &mut HashSet<String>,
) {
    for attribute in &model.ir.model.attributes {
        let reason = if attribute.target.state.is_some() {
            "attributes for an evaluation state are not supported yet"
        } else if attribute.target.path.is_some() {
            "attributes for one placed instance are not supported yet"
        } else {
            continue;
        };
        let detail = format!("Attribute {} is left out: {reason}", attribute.id);
        if seen.insert(detail.clone()) {
            report.push(Severity::Dropped, "attributes", detail);
        }
    }
    if let Some(assembly) = &model.assembly {
        for part in &assembly.parts {
            report_scoped_attributes_with_seen(part, report, seen);
        }
    }
}

/// Records what an import design does not carry over from the model.
pub(crate) fn report_unmapped(model: &Model, references: Option<&History>, report: &mut Report) {
    let m = &model.ir.design;
    let sketches = if references.is_none() {
        m.sketches.len()
    } else {
        0
    };
    let parameters = if retain_parameters(model) {
        m.parameters
            .len()
            .saturating_sub(references.map_or(0, |history| history.params.len()))
    } else if references.is_some_and(|history| !history.features.is_empty()) {
        0
    } else {
        m.parameters.len()
    };
    let flattened = [
        (m.features.len(), "feature history"),
        (sketches, "sketches"),
        (parameters, "parameters"),
    ];
    for (count, what) in flattened {
        if count > 0 {
            report.push(
                Severity::Degraded,
                what,
                format!("{count} carried as a non-parametric body, not as editable history"),
            );
        }
    }
}

/// The component's name: the design's, as SolidCraft names a component after the file it
/// imports.
pub(crate) fn component_name(design: &str) -> String {
    let name: String = design.trim().chars().take(MAX_COMPONENT_NAME).collect();
    if name.is_empty() {
        "Import".to_owned()
    } else {
        name
    }
}

/// The timeline name SolidCraft gives the import: the STEP product's name, which cadmpeg takes
/// from the first body, unless that is generic; else the design's name.
pub(crate) fn feature_name(model: &Model) -> String {
    model
        .ir
        .geometry
        .bodies
        .first()
        .and_then(|body| body.name.as_deref())
        .filter(|name| !generic_name(name))
        .map_or_else(|| model.name.clone(), str::to_owned)
}

/// A name SolidCraft treats as no name at all.
fn generic_name(name: &str) -> bool {
    name.trim().is_empty()
        || name.starts_with('(')
        || name.eq_ignore_ascii_case("import")
        || name.eq_ignore_ascii_case("unnamed")
}

/// The file the import came from, as the Import feature records it.
fn source_file(model: &Model) -> String {
    model
        .source_file
        .clone()
        .unwrap_or_else(|| format!("{}.step", model.name))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]

    use super::*;

    fn attribute_model(scope: Option<(&str, Value)>) -> Model {
        let mut target = json!({"entity": {"kind": "document"}});
        if let Some((key, value)) = scope {
            target[key] = value;
        }
        let mut ir = cadmpeg_ir::CadIr::empty();
        ir.model.attributes.push(
            serde_json::from_value(json!({
                "id": "synthetic:test:attribute#number", "target": target,
                "name": "Part number", "values": [{"kind": "string", "value": "A"}]
            }))
            .unwrap(),
        );
        Model {
            ir: ir.into(),
            fidelity: None,
            name: "Synthetic".into(),
            source_file: None,
            assembly: None,
            source_step: None,
            configuration_geometry: Default::default(),
            preview: None,
            linked_copies: Default::default(),
            merge_bodies: false,
            openscad: None,
        }
    }

    fn attribute_report(scope: Option<(&str, Value)>) -> Report {
        let model = attribute_model(scope);
        let mut report = Report::default();
        report_scoped_attributes(&model, &mut report);
        report_scoped_attributes(&model, &mut report);
        report
    }

    #[test]
    fn scoped_attributes_preserve_order_and_deduplicate_across_parts_and_passes() {
        let mut model = attribute_model(Some((
            "state",
            json!({"of": {"kind": "tool", "value": "synthetic:test:feature#earlier"}}),
        )));
        let attribute = model.ir.model.attributes[0].clone();
        for index in (0..1024).rev() {
            let mut distinct = serde_json::to_value(&attribute).unwrap();
            distinct["id"] = json!(format!("synthetic:test:attribute#{index}"));
            model
                .ir
                .model
                .attributes
                .push(serde_json::from_value(distinct).unwrap());
        }
        let part = model.clone();
        model.assembly = Some(dutchman_core::Assembly {
            own_part: None,
            parts: vec![part].into(),
            definitions: vec![],
            identities: vec![],
            placements: vec![],
            joints: vec![],
            left_out: vec![],
            held: vec![],
            joint_notes: vec![],
            stored_placements: vec![],
        });
        let reason = "attributes for an evaluation state are not supported yet";
        let first = format!("Attribute {} is left out: {reason}", attribute.id);
        let mut report = Report::default();
        report.push(Severity::Degraded, "attributes", first.clone());
        let second = format!("Attribute synthetic:test:attribute#1023 is left out: {reason}");
        report.push(Severity::Dropped, "other", second.clone());
        report_scoped_attributes(&model, &mut report);
        let expected: Vec<_> = std::iter::once(first)
            .chain(std::iter::once(second))
            .chain((0..1024).rev().map(|index| {
                format!("Attribute synthetic:test:attribute#{index} is left out: {reason}")
            }))
            .collect();
        report_scoped_attributes(&model, &mut report);
        assert_eq!(
            report
                .losses()
                .iter()
                .map(|loss| &loss.detail)
                .collect::<Vec<_>>(),
            expected.iter().collect::<Vec<_>>()
        );
        assert_eq!(report.losses()[0].severity, Severity::Degraded);
    }

    #[test]
    fn definition_attributes_keep_the_existing_report_behavior() {
        assert!(attribute_report(None).losses().is_empty());
    }

    #[test]
    fn occurrence_attributes_are_left_out_with_one_loss() {
        let report = attribute_report(Some((
            "path",
            json!([
                {"occurrence": {"kind": "occurrence", "value": "synthetic:test:occurrence#one"}}
            ]),
        )));
        assert_eq!(report.losses().len(), 1);
        assert_eq!(report.losses()[0].severity, Severity::Dropped);
        assert!(report.losses()[0]
            .detail
            .ends_with("attributes for one placed instance are not supported yet"));
    }

    #[test]
    fn state_attributes_are_left_out_with_one_loss() {
        let report = attribute_report(Some((
            "state",
            json!({
                "of": {"kind": "tool", "value": "synthetic:test:feature#earlier"}
            }),
        )));
        assert_eq!(report.losses().len(), 1);
        assert!(report.losses()[0]
            .detail
            .ends_with("attributes for an evaluation state are not supported yet"));
    }

    #[test]
    fn component_names_are_trimmed_and_capped() {
        assert_eq!(component_name("  part  "), "part");
        assert_eq!(component_name(""), "Import");
        assert_eq!(component_name(&"x".repeat(300)).len(), MAX_COMPONENT_NAME);
    }

    #[test]
    fn generic_names_match_solidcraft() {
        for name in ["", "  ", "(unnamed)", "Import", "UNNAMED"] {
            assert!(generic_name(name), "{name:?}");
        }
        assert!(!generic_name("Bracket"));
    }
}

#[cfg(test)]
mod history_tests {
    use super::*;

    fn history() -> History {
        History {
            split_names: Vec::new(),
            group_names: Vec::new(),
            sketch_sources: Default::default(),
            moved_sketches: Default::default(),
            frames: Default::default(),
            default_bodies: Default::default(),
            stored_bodies: Default::default(),
            stored_results: Default::default(),
            stored_states: Default::default(),
            params: vec![json!({"name": "d1", "expr": "10 mm", "unit": "mm", "model": true})],
            param_names: Default::default(),
            features: vec![
                json!({"id": 1, "name": "Sketch1", "type": "sketch", "suppressed": false}),
                json!({"id": 2, "name": "Extrude1", "type": "extrude", "sketch": 1, "suppressed": false}),
            ],
            looks: Default::default(),
            face_looks: Vec::new(),
            sheet_rules: Vec::new(),
            frozen_notes: Default::default(),
            next_id: 3,
            pattern_replay_required: false,
            topological_replay_required: false,
            offset_cylinders: Vec::new(),
            tool_imports: Default::default(),
            consumed: Default::default(),
            native_loft_replay_required: false,
            input_resizes: Default::default(),
            splits_beyond_tool: Default::default(),
            open_cut_bodies: Default::default(),
            mapped: 2,
            not_needed: 0,
            reapplied: 0,
            total: 2,
            short_of_bodies: None,
            blends: Vec::new(),
            next_ends: Default::default(),
            next_groups: Default::default(),
            next_planes: Default::default(),
            late_joins: Default::default(),
            hole_sides: Default::default(),
            hidden: Vec::new(),
            shown: Vec::new(),
            hides_absorbed: false,
            hidden_bodies: Vec::new(),
            surface_bodies: Vec::new(),
            unconfirmed: Default::default(),
            only_bodies: Default::default(),
            assumed: Default::default(),
            unsided: Default::default(),
            holes_unknown: Default::default(),
            overlap_unknown: Default::default(),
            copies_unknown: Default::default(),
            copies_adjusted: Default::default(),
            wall_sides_unknown: Default::default(),
            measured: Default::default(),
            growth: Vec::new(),
            marker: None,
            stored_side: None,
            end_row: None,
            switched_off: false,
            last_builder: None,
            stop: None,
            other_timelines: false,
            replayed_bodies: None,
            rest_from: None,
            sources: Default::default(),
            frozen: Vec::new(),
            frozen_losses: Vec::new(),
        }
    }

    #[test]
    fn an_import_without_appearances_names_and_hides_a_source_hidden_body() {
        let mut model = crate::testing::cube();
        model.ir.geometry.bodies[0].visible = Some(false);
        assert_eq!(crate::sheet_bodies(&model), 0);
        let mut report = Report::default();
        let step = crate::step::restate(&model, &mut report).unwrap();
        let looks = crate::history::imported_restated(&model, &step, &mut report, false).unwrap();
        assert_eq!(looks.hidden_bodies.len(), 1);
        let mut doc = import_design(&model, "blobs/source.step", false);
        import_looks(&mut doc, &looks);
        assert_eq!(
            doc["visibility"]["hidden_bodies"],
            json!(looks.hidden_bodies)
        );
        assert!(doc["features"][0]["body_names"].is_array());
    }

    #[test]
    fn a_hidden_body_the_import_cannot_name_is_reported_as_shown() {
        let mut model = crate::testing::cube();
        model.ir.geometry.bodies[0].visible = Some(false);
        for step in ["no shape", ""] {
            let mut report = Report::default();
            let looks =
                crate::history::imported_restated(&model, step, &mut report, false).unwrap();
            assert!(looks.hidden_bodies.is_empty());
            let named = report
                .losses()
                .iter()
                .filter(|loss| {
                    loss.code.as_deref() == Some(crate::CODE_BODY_SHOWN)
                        && loss
                            .detail
                            .starts_with("1 body is shown that the source keeps")
                })
                .count();
            assert_eq!(named, 1);
        }
        let mut report = Report::default();
        let step = crate::step::restate(&model, &mut report).unwrap();
        crate::history::imported_restated(&model, &step, &mut report, false).unwrap();
        assert!(!report
            .losses()
            .iter()
            .any(|loss| loss.detail.contains("the source keeps hidden")));
    }

    #[test]
    fn imports_and_partial_originals_keep_hidden_bodies() {
        let model = crate::testing::cube();
        let looks = History {
            hidden_bodies: vec!["Construction surface".into()],
            features: vec![json!({"body_names": ["Solid", "Construction surface"]})],
            ..Default::default()
        };
        for original in [false, true] {
            let mut doc = import_design(&model, "blobs/source.step", false);
            if original {
                doc["features"][0]["name"] = json!(ORIGINAL);
                original_looks(&mut doc, &looks);
            } else {
                import_looks(&mut doc, &looks);
            }
            assert_eq!(
                doc["visibility"]["hidden_bodies"],
                json!(["Construction surface"])
            );
            assert_eq!(
                doc["features"][0]["body_names"],
                json!(["Solid", "Construction surface"])
            );
        }
        let mut doc = import_design(&model, "blobs/source.step", false);
        let before = doc.clone();
        import_looks(&mut doc, &History::default());
        assert_eq!(doc, before);
        assert!(doc.get("visibility").is_none());
    }

    #[test]
    fn bodies_the_source_hides_stay_hidden_when_the_history_rebuilds_them() {
        let model = crate::testing::cube();
        let mut hiding = history();
        hiding.hidden_bodies = vec!["Body 2".to_owned()];
        let version = SolidCraftVersion::V0_30_0;
        for stand_up in [false, true] {
            for live in [
                Live::History,
                Live::Whole,
                Live::PartialHidden,
                Live::Unverified,
            ] {
                let doc = history_design(&model, &hiding, "blobs/x.step", live, version, stand_up);
                assert_eq!(
                    doc["visibility"]["hidden_bodies"],
                    json!(["Body 2"]),
                    "{live:?}, stand_up={stand_up}"
                );
                if matches!(live, Live::PartialHidden | Live::Unverified) {
                    assert!(doc["visibility"]["hidden_occurrences"].is_array());
                }
            }
        }
        // Suppressed history builds nothing, so there is nothing to hide.
        let doc = history_design(
            &model,
            &hiding,
            "blobs/x.step",
            Live::Original,
            version,
            false,
        );
        assert!(doc.get("visibility").is_none());
        // Sketches the source hides stay hidden when the history rebuilds them.
        let mut hiding = history();
        hiding.features = vec![
            json!({"id": 1, "type": "sketch"}),
            json!({"id": 2, "type": "sketch"}),
            json!({"id": 3, "type": "extrude", "sketch": 1}),
        ];
        hiding.hides_absorbed = true;
        let doc = history_design(
            &model,
            &hiding,
            "blobs/x.step",
            Live::History,
            version,
            false,
        );
        assert_eq!(doc["visibility"]["hidden_sketches"], json!([1, 2]));
        hiding.shown = vec![1];
        let doc = history_design(
            &model,
            &hiding,
            "blobs/x.step",
            Live::History,
            version,
            false,
        );
        assert_eq!(doc["visibility"]["hidden_sketches"], json!([2]));
        // Nothing hidden writes no visibility for a live history.
        let doc = history_design(
            &model,
            &history(),
            "blobs/x.step",
            Live::History,
            version,
            false,
        );
        assert!(doc.get("visibility").is_none());
    }

    #[test]
    fn partial_history_keeps_hole_locations_before_the_hole() {
        let model = crate::testing::cube();
        let mut stopped = history();
        stopped.features = vec![
            json!({"id":1,"type":"sketch","name":"Locations"}),
            json!({"id":2,"type":"hole","points":{"sketch":1,"ids":["p1"]}}),
            json!({"id":3,"type":"sketch","name":"Reference"}),
        ];
        stopped.next_id = 4;
        let doc = history_design(
            &model,
            &stopped,
            "blobs/x.step",
            Live::Partial,
            SolidCraftVersion::V0_30_0,
            false,
        );
        assert_eq!(doc["features"][0]["id"], 1);
        assert_eq!(doc["features"][1]["id"], 2);
        assert_eq!(doc["timeline_groups"][0]["features"], json!([3]));
    }

    #[test]
    fn hole_location_sketch_stays_before_its_consumer_when_later_history_stops() {
        let model = crate::testing::cube();
        let mut stopped = history();
        stopped.features = vec![
            json!({"id":1,"type":"sketch","name":"Locations"}),
            json!({"id":2,"type":"hole","points":{"sketch":1,"ids":["p"]}}),
            json!({"id":3,"type":"sketch","name":"Unused"}),
        ];
        stopped.next_id = 4;
        let doc = history_design(
            &model,
            &stopped,
            "blobs/x.step",
            Live::Partial,
            SolidCraftVersion::V0_60_0,
            false,
        );
        let features = doc["features"].as_array().unwrap();
        assert_eq!(features[0]["id"], 1);
        assert_eq!(features[1]["id"], 2);
        assert_eq!(features.last().unwrap()["id"], 3);
        assert_eq!(doc["timeline_groups"][0]["features"], json!([3]));
    }

    #[test]
    fn sketches_of_features_the_import_holds_go_in_one_folder_after_it() {
        let model = crate::testing::cube();
        let mut stopped = history();
        stopped.features = vec![
            json!({"id": 1, "type": "sketch", "name": "Used"}),
            json!({"id": 2, "type": "sketch", "name": "Folded"}),
            json!({"id": 3, "type": "extrude", "sketch": 1}),
            json!({"id": 4, "type": "sketch", "name": "Folded too"}),
        ];
        stopped.hides_absorbed = true;
        stopped.next_id = 5;
        let doc = history_design(
            &model,
            &stopped,
            "blobs/x.step",
            Live::Partial,
            SolidCraftVersion::V0_30_0,
            false,
        );
        let ids: Vec<u64> = doc["features"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| f["id"].as_u64().unwrap())
            .collect();
        // The kept sketch and its extrude stay; the folded sketches follow the import.
        assert_eq!(ids[..2], [1, 3]);
        assert_eq!(ids[3..], [2, 4]);
        let groups = doc["timeline_groups"].as_array().unwrap();
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0]["name"], "Source sketches");
        assert_eq!(groups[0]["features"], json!([2, 4]));
        assert_eq!(groups[0]["parent"], Value::Null);
        assert_eq!(
            doc["next_id"].as_u64().unwrap(),
            groups[0]["id"].as_u64().unwrap() + 1
        );
        // The consumed sketch is hidden where it is, as are the folded ones.
        assert_eq!(doc["visibility"]["hidden_sketches"], json!([1, 2, 4]));
        // No folder when every sketch is built on.
        stopped.features.truncate(3);
        stopped.features.remove(1);
        let doc = history_design(
            &model,
            &stopped,
            "blobs/x.step",
            Live::Partial,
            SolidCraftVersion::V0_30_0,
            false,
        );
        assert!(doc.get("timeline_groups").is_none());
        assert_eq!(doc["visibility"]["hidden_sketches"], json!([1]));
    }

    #[test]
    fn a_sketch_a_hole_drills_at_stays_before_the_hole() {
        keeps_its_sketch_before_it(
            json!({"id": 5, "type": "hole", "points": {"sketch": 3, "ids": ["p1"]}}),
        );
    }

    #[test]
    fn a_hole_sketch_that_is_also_an_open_cut_profile_stays_before_the_hole() {
        let model = crate::testing::cube();
        let mut stopped = history();
        // The open cut builds from its own region sketch, not from the shared one.
        stopped.features = vec![
            json!({"id": 1, "type": "sketch", "name": "Shared"}),
            json!({"id": 2, "type": "sketch", "name": "Outside cut region"}),
            json!({"id": 3, "type": "extrude", "sketch": 2}),
            json!({"id": 4, "type": "hole", "points": {"sketch": 1, "ids": ["p1"]}}),
        ];
        stopped.next_id = 5;
        assert!(stopped.folded_sketches().is_empty());
        let doc = history_design(
            &model,
            &stopped,
            "blobs/x.step",
            Live::Partial,
            SolidCraftVersion::V0_60_0,
            false,
        );
        let features = doc["features"].as_array().unwrap();
        for (at, id) in [1, 2, 3, 4].into_iter().enumerate() {
            assert_eq!(features[at]["id"], id);
        }
    }

    #[test]
    fn a_sketch_a_pattern_follows_stays_before_the_pattern() {
        keeps_its_sketch_before_it(json!({"id": 5, "type": "pattern",
            "pattern": {"type": "path", "path_sketch": 3, "path": ["c1"]}}));
    }

    fn keeps_its_sketch_before_it(user: Value) {
        let model = crate::testing::cube();
        let mut stopped = history();
        stopped.features = vec![
            json!({"id": 1, "type": "sketch", "name": "Profile"}),
            json!({"id": 2, "type": "extrude", "sketch": 1}),
            json!({"id": 3, "type": "sketch", "name": "Hole points"}),
            json!({"id": 4, "type": "sketch", "name": "Folded"}),
            user,
        ];
        stopped.next_id = 6;
        assert_eq!(stopped.folded_sketches(), [4]);
        let doc = history_design(
            &model,
            &stopped,
            "blobs/x.step",
            Live::Partial,
            SolidCraftVersion::V0_30_0,
            false,
        );
        let ids: Vec<u64> = doc["features"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| f["id"].as_u64().unwrap())
            .collect();
        assert_eq!(ids[..4], [1, 2, 3, 5]);
        assert_eq!(ids[5..], [4]);
        assert_eq!(doc["timeline_groups"][0]["features"], json!([4]));
    }

    #[test]
    fn only_hidden_copies_hide_history_on_new_targets() {
        let model = crate::testing::cube();
        for target in [
            "0.29.0", "0.30.0", "0.31.0", "0.40.0", "0.41.0", "0.42.0", "0.43.0", "0.44.0",
            "0.45.0", "0.46.0", "0.47.0", "0.48.0", "0.49.0", "0.50.0", "0.51.0", "0.52.0",
            "0.53.0", "0.54.0", "0.55.0", "0.56.0", "0.57.0", "0.58.0", "0.59.0", "0.60.0",
            "0.61.0", "0.62.0", "0.63.0", "0.64.0", "0.65.0", "0.66.0", "0.67.0", "0.68.0",
            "0.69.0", "0.70.0", "0.71.0", "0.72.0", "0.73.0", "0.74.0", "0.75.0", "0.76.0",
            "0.77.0", "0.78.0", "0.79.0", "0.80.0",
        ] {
            let version = target.parse().unwrap();
            for live in [
                Live::PartialHidden,
                Live::Unverified,
                Live::History,
                Live::Whole,
                Live::Original,
            ] {
                let doc = history_design(&model, &history(), "blobs/x.step", live, version, false);
                assert_eq!(doc["format"], FORMAT);
                // Newer targets retain our format 23 header
                // and the 0.30 representation without a writer change.
                if matches!(
                    target,
                    "0.40.0"
                        | "0.41.0"
                        | "0.42.0"
                        | "0.43.0"
                        | "0.44.0"
                        | "0.45.0"
                        | "0.46.0"
                        | "0.47.0"
                        | "0.48.0"
                        | "0.49.0"
                        | "0.50.0"
                        | "0.51.0"
                        | "0.52.0"
                        | "0.53.0"
                        | "0.54.0"
                        | "0.55.0"
                        | "0.56.0"
                        | "0.57.0"
                        | "0.58.0"
                        | "0.59.0"
                        | "0.60.0"
                        | "0.61.0"
                        | "0.62.0"
                        | "0.63.0"
                        | "0.64.0"
                        | "0.65.0"
                        | "0.66.0"
                        | "0.67.0"
                        | "0.68.0"
                        | "0.69.0"
                        | "0.70.0"
                        | "0.71.0"
                        | "0.72.0"
                        | "0.73.0"
                        | "0.74.0"
                        | "0.75.0"
                        | "0.76.0"
                        | "0.77.0"
                        | "0.78.0"
                        | "0.79.0"
                        | "0.80.0"
                ) {
                    assert_eq!(
                        doc,
                        history_design(
                            &model,
                            &history(),
                            "blobs/x.step",
                            live,
                            SolidCraftVersion::V0_30_0,
                            false,
                        )
                    );
                }
                if matches!(live, Live::PartialHidden | Live::Unverified) {
                    let component = &doc["components"][0];
                    assert_eq!(
                        component.get("history_hidden"),
                        (version >= SolidCraftVersion::V0_30_0).then_some(&Value::Bool(true))
                    );
                    assert_eq!(doc["visibility"]["hidden_occurrences"], json!([[4]]));
                    // The hidden copy builds no body of its own (the visible Import is
                    // the part), but its sketches stay live and the Import stays visible.
                    for f in doc["features"].as_array().unwrap() {
                        let expected = f["type"] == "extrude";
                        assert_eq!(f["suppressed"], expected, "{f}");
                    }
                } else {
                    assert!(doc.get("components").is_none());
                }
            }
        }
    }

    #[test]
    fn the_original_follows_the_history_suppressed() {
        let model = crate::testing::cube();
        let doc = history_design(
            &model,
            &history(),
            "blobs/x.step",
            Live::History,
            SolidCraftVersion::default(),
            false,
        );
        let features = doc["features"].as_array().unwrap();
        assert_eq!(features.len(), 3);
        let original = features.last().unwrap();
        assert_eq!(original["id"], 3);
        assert_eq!(original["name"], ORIGINAL);
        assert_eq!(original["type"], "import");
        assert_eq!(original["suppressed"], true);
        assert_eq!(original["step_blob"], "blobs/x.step");
        assert!(original.get("component").is_none(), "at the root");
        assert!(features.iter().take(2).all(|f| f["suppressed"] == false));
        assert_eq!(doc["next_id"], 4);
        assert_eq!(doc["params"], json!(history().params));
        assert!(doc.get("components").is_none());
    }

    #[test]
    fn a_whole_history_leaves_the_original_out() {
        let model = crate::testing::cube();
        let doc = history_design(
            &model,
            &history(),
            "",
            Live::Whole,
            SolidCraftVersion::default(),
            false,
        );
        let features = doc["features"].as_array().unwrap();
        assert_eq!(features.len(), 2);
        assert!(features.iter().all(|f| f["name"] != ORIGINAL));
    }

    #[test]
    fn the_check_design_has_only_the_original_live() {
        let model = crate::testing::cube();
        let doc = history_design(
            &model,
            &history(),
            "blobs/x.step",
            Live::Original,
            SolidCraftVersion::default(),
            false,
        );
        let features = doc["features"].as_array().unwrap();
        assert!(features.iter().take(2).all(|f| f["suppressed"] == true));
        assert_eq!(features.last().unwrap()["suppressed"], false);
    }

    #[test]
    fn source_frame_comparisons_keep_axes_for_import_and_history() {
        let model = crate::testing::cube();
        // Deliberately off-origin and asymmetric: a centered cube hides axis swaps.
        let source_centroid = [2.0, 3.0, 7.0];
        for stand_up in [false, true] {
            let docs = [
                import_design(&model, "blobs/source.step", stand_up),
                history_design(
                    &model,
                    &history(),
                    "",
                    Live::Whole,
                    SolidCraftVersion::default(),
                    stand_up,
                ),
            ];
            for doc in docs {
                // Unrotated live history stays at the document root.
                let matrix: [[f64; 4]; 4] = if doc.get("occurrences").is_some() {
                    serde_json::from_value(doc["occurrences"][0]["transform"].clone()).unwrap()
                } else {
                    assert!(!stand_up);
                    IDENTITY
                };
                let placed: [f64; 3] = std::array::from_fn(|row| {
                    matrix[3][row]
                        + source_centroid
                            .iter()
                            .enumerate()
                            .map(|(col, coordinate)| matrix[col][row] * coordinate)
                            .sum::<f64>()
                });
                assert_eq!(
                    placed,
                    if stand_up {
                        [2.0, -7.0, 3.0]
                    } else {
                        source_centroid
                    }
                );
                assert_eq!(matrix[3], [0.0, 0.0, 0.0, 1.0]);
            }
        }
    }

    #[test]
    fn stand_up_wraps_whole_history_in_rotated_occurrence() {
        let model = crate::testing::cube();
        let doc = history_design(
            &model,
            &history(),
            "",
            Live::Whole,
            SolidCraftVersion::default(),
            true,
        );
        let components = doc["components"].as_array().unwrap();
        assert_eq!(components.len(), 1);
        assert_eq!(components[0]["name"], "generated_unit_cube");
        let occurrences = doc["occurrences"].as_array().unwrap();
        assert_eq!(occurrences.len(), 1);
        assert_eq!(occurrences[0]["transform"], json!(STAND_UP_Y_TO_Z));
        let features = doc["features"].as_array().unwrap();
        assert_eq!(features.len(), 2);
        assert_eq!(features[0]["component"], components[0]["id"]);
        assert_eq!(features[1]["component"], components[0]["id"]);
    }

    fn partial() -> History {
        History {
            replayed_bodies: Some(vec!["Body1".to_owned()]),
            rest_from: Some("Hole 1".to_owned()),
            stop: Some("feature \"Hole 1\": not mapped".to_owned()),
            looks: [("Body1".to_owned(), json!({"name": "#ff0000"}))]
                .into_iter()
                .collect(),
            ..history()
        }
    }

    #[test]
    fn a_partial_history_removes_its_bodies_then_imports_the_rest() {
        let model = crate::testing::cube();
        let doc = history_design(
            &model,
            &partial(),
            "blobs/x.step",
            Live::Partial,
            SolidCraftVersion::default(),
            false,
        );
        let features = doc["features"].as_array().unwrap();
        assert_eq!(features.len(), 4);
        assert!(features.iter().all(|f| f["suppressed"] == false));
        let remove = &features[2];
        assert_eq!(remove["type"], "remove");
        assert_eq!(remove["id"], 3);
        assert_eq!(remove["bodies"], json!(["Body1"]));
        let rest = &features[3];
        assert_eq!(rest["id"], 4);
        assert_eq!(rest["type"], "import");
        assert_eq!(rest["name"], "Rest of the design");
        assert_eq!(rest["step_blob"], "blobs/x.step");
        assert_eq!(doc["next_id"], 5);
        // Nothing is hidden and no component stands in for the history.
        assert!(doc.get("components").is_none());
        assert!(doc.get("visibility").is_none());
        assert!(doc.get("appearances").is_none());
    }

    #[test]
    fn a_partial_history_stood_up_keeps_everything_in_the_part_component() {
        let model = crate::testing::cube();
        let doc = history_design(
            &model,
            &partial(),
            "blobs/x.step",
            Live::Partial,
            SolidCraftVersion::default(),
            true,
        );
        let components = doc["components"].as_array().unwrap();
        assert_eq!(components.len(), 1);
        assert_eq!(components[0]["name"], "generated_unit_cube");
        assert_eq!(doc["occurrences"].as_array().unwrap().len(), 1);
        assert!(doc.get("visibility").is_none());
        let features = doc["features"].as_array().unwrap();
        assert_eq!(features.len(), 4);
        assert!(features
            .iter()
            .all(|f| f["component"] == components[0]["id"]));
        assert_eq!(features[2]["type"], "remove");
        assert_eq!(features[3]["type"], "import");
    }

    #[test]
    fn a_partial_history_that_made_no_body_removes_nothing() {
        let model = crate::testing::cube();
        let mut sketches = partial();
        sketches.replayed_bodies = Some(Vec::new());
        let doc = history_design(
            &model,
            &sketches,
            "blobs/x.step",
            Live::Partial,
            SolidCraftVersion::default(),
            false,
        );
        let features = doc["features"].as_array().unwrap();
        assert_eq!(features.len(), 3);
        assert!(features.iter().all(|f| f["type"] != "remove"));
        assert_eq!(features[2]["name"], "Rest of the design");
    }
}

/// The marks an unproved outside cut carries are for the writer's own check, so no design has them.
fn strip_outside_marks(features: &mut [Value]) {
    for fields in features.iter_mut().filter_map(Value::as_object_mut) {
        fields.remove(crate::history::OUTSIDE_BOUNDS);
        fields.remove(crate::history::OUTSIDE_TARGETS);
        fields.remove(crate::history::SEVERAL_RESULT);
        fields.remove(crate::history::OUTSIDE_NOTE);
        fields.remove(crate::history::NEXT_RESULT);
        fields.remove(crate::history::NAMES);
    }
}

#[cfg(test)]
mod outside_mark_tests {
    #[test]
    fn designs_carry_no_outside_marks_and_keep_linked_data() {
        let mut features = vec![serde_json::json!({"_outside_bounds": {},
            "_outside_targets": [], "_several_result": true, "_outside_note": "", "_next_result": true, "_linked_design": {"hex": "00"}, "id": 1})];
        super::strip_outside_marks(&mut features);
        assert_eq!(
            features,
            vec![serde_json::json!({"_linked_design": {"hex": "00"}, "id": 1})]
        );
    }
}
