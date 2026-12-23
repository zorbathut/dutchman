use super::{History, Row};
use serde_json::{json, Value};
use std::collections::BTreeSet;

use crate::Report;
const DRILL_TIP_ANGLE_TOLERANCE: f64 = 1e-9;
use super::{definition, id, number, push, rows, sketch, text, topology, Mapping};

pub(super) fn parameter<'a>(feature: &'a Value, key: &str) -> Mapping<&'a Value> {
    let mut found = rows(feature, "parameters")?
        .iter()
        .filter(|p| p.get("parameterId").and_then(Value::as_str) == Some(key));
    let result = found
        .next()
        .ok_or_else(|| format!("parameter {key} is missing"))?;
    if found.next().is_some() {
        return Err(format!("parameter {key} repeats"));
    }
    Ok(result)
}

pub(super) fn value<'a>(feature: &'a Value, key: &str) -> Option<&'a str> {
    parameter(feature, key).ok()?.get("value")?.as_str()
}
pub(super) fn source_properties(feature: &Value, definition: &Value) -> Mapping<Value> {
    Ok(
        match definition.pointer("/value/kind").and_then(Value::as_str) {
            Some("fillet" | "chamfer") => json!({"tangent_propagation":
            if enabled(feature, "tangentPropagation")? { "resolved" } else { "off" }}),
            _ => json!({}),
        },
    )
}

pub(super) fn enabled(feature: &Value, key: &str) -> Mapping<bool> {
    if !rows(feature, "parameters")?
        .iter()
        .any(|p| p.get("parameterId").and_then(Value::as_str) == Some(key))
    {
        return Ok(false);
    }
    required_boolean(feature, key)
}
pub(super) fn required_boolean(feature: &Value, key: &str) -> Mapping<bool> {
    parameter(feature, key)?
        .get("value")
        .and_then(Value::as_bool)
        .ok_or_else(|| format!("parameter {key} must be Boolean"))
}
pub(super) fn quantity(
    parameter: &Value,
    angle: bool,
    model: &History,
    unresolved: &BTreeSet<String>,
) -> Mapping<f64> {
    fn scale(unit: &str, angle: bool) -> Option<f64> {
        match (angle, unit) {
            (true, "radian" | "rad") => Some(1.0),
            (true, "degree" | "deg") => Some(std::f64::consts::PI / 180.0),
            (false, "meter" | "m") => Some(1000.0),
            (false, "millimeter" | "mm") => Some(1.0),
            (false, "centimeter" | "cm") => Some(10.0),
            (false, "inch" | "in") => Some(25.4),
            (false, "foot" | "ft") => Some(304.8),
            _ => None,
        }
    }
    if let Some(expression) = parameter.get("expression") {
        let expression = expression
            .as_str()
            .ok_or("quantity expression must be a string")?;
        let evaluated = super::expression::evaluate(
            expression,
            if angle {
                super::expression::Dimension::Angle
            } else {
                super::expression::Dimension::Length
            },
            model,
            unresolved,
        );
        if let Ok(value) = &evaluated {
            return Ok(value.value);
        }
        if let Some((scalar, unit)) = expression.trim().rsplit_once(char::is_whitespace) {
            if let Some(factor) = scale(unit, angle) {
                if let Ok(value) = super::expression::evaluate(
                    scalar,
                    super::expression::Dimension::Scalar,
                    model,
                    unresolved,
                ) {
                    let result = value.value * factor;
                    if result.is_finite() {
                        return Ok(result);
                    }
                }
            }
        }
        if expression.contains('#') {
            return evaluated.map(|value| value.value);
        }
    }
    let factor =
        scale(text(parameter, "units")?, angle).ok_or("quantity units are not supported yet")?;
    let result = number(parameter, "value")? * factor;
    if result.is_finite() {
        Ok(result)
    } else {
        Err("quantity exceeds the finite range".into())
    }
}

fn length(
    feature: &Value,
    key: &str,
    model: &History,
    unresolved: &BTreeSet<String>,
) -> Mapping<f64> {
    let n = quantity(parameter(feature, key)?, false, model, unresolved)
        .map_err(|reason| format!("{key}: {reason}"))?;
    if n > 0.0 {
        Ok(n)
    } else {
        Err(format!("{key} must have a positive resolved length"))
    }
}

pub(super) fn queries<'a>(feature: &'a Value, key: &str) -> Mapping<&'a [Value]> {
    let list = rows(parameter(feature, key)?, "queries")?;
    if list.is_empty() {
        Err(format!("{key} has no resolved queries"))
    } else {
        Ok(list)
    }
}

// Absence and an empty list are implicit scope; present malformed values are losses.
pub(super) fn scope_queries<'a>(feature: &'a Value, key: &str) -> Mapping<&'a [Value]> {
    if !rows(feature, "parameters")?
        .iter()
        .any(|p| p.get("parameterId").and_then(Value::as_str) == Some(key))
    {
        return Ok(&[]);
    }
    rows(parameter(feature, key)?, "queries")
}

pub(super) fn profile(
    feature: &Value,
    key: &str,
    model: &History,
    inputs: &topology::Inputs<'_>,
) -> Mapping<Value> {
    inputs
        .regions
        .try_borrow()
        .map_err(|_| "the sketch-region recovery state is already in use")?
        .check()?;
    let query = queries(feature, key)?;
    if query.iter().all(|q| {
        super::query::resolved(q)
            .is_ok_and(|q| q.get("queryType").and_then(Value::as_str) == Some("SKETCH_ENTITY"))
    }) {
        return sketch_entities(
            query,
            model,
            if value(feature, "bodyType") == Some("THIN") {
                "EDGE"
            } else {
                "VERTEX"
            },
        );
    }
    if query.iter().any(|q| {
        q.get("queryString")
            .and_then(Value::as_str)
            .is_some_and(|s| s.contains("qCompressed("))
    }) {
        return super::regions::profile(query, model, inputs);
    }
    let [query] = query else {
        return Err("multiple profile queries are not supported yet".into());
    };
    if query
        .get("deterministicIds")
        .and_then(Value::as_array)
        .is_some_and(|a| !a.is_empty())
        && !whole_sketch_region_query(query)
    {
        return Err("deterministic sketch-region subsets are not supported yet".into());
    }
    if !matches!(
        query.get("btType").and_then(Value::as_str),
        Some(
            "BTMIndividualSketchRegionQuery-140"
                | "BTMIndividualSketchUniqueVerticesQuery-1472"
                | "BTMIndividualCreatedByQuery-137"
        )
    ) {
        return Err("the sketch query is not supported yet".into());
    }
    if super::boolean_field(query, "filterInnerLoops")? {
        return Err("filtered inner sketch regions are not supported yet".into());
    }
    let sketch_id = id("sketch", text(query, "featureId")?);
    if !model.sketches.iter().any(|s| s.id().as_str() == sketch_id) {
        return Err("the selected sketch has no resolved geometry and plane".into());
    }
    Ok(json!({"kind": "sketch", "value": sketch_id}))
}
fn sketch_entities(queries: &[Value], model: &History, entity_type: &str) -> Mapping<Value> {
    let mut selected = std::collections::BTreeSet::new();
    let mut selected_sketch = None;
    for source in queries {
        let query = super::query::resolved(source)?;
        if text(&query, "queryType")? != "SKETCH_ENTITY"
            || text(&query, "historyType")? != "CREATION"
            || text(&query, "entityType")? != entity_type
        {
            return Err("this sketch entity selection is not supported yet".into());
        }
        let [operation] = rows(&query, "operationId")? else {
            return Err("a sketch entity needs one source operation".into());
        };
        let native = operation
            .as_str()
            .and_then(|s| s.strip_suffix(".wireOp"))
            .ok_or("the source sketch operation is not supported yet")?;
        let sketch = id("sketch", native);
        if selected_sketch.as_ref().is_some_and(|id| id != &sketch) {
            return Err("selections from multiple sketches are not supported yet".into());
        }
        let entity_id = id(
            "entity",
            &format!("{native}/{}", text(&query, "sketchEntityId")?),
        );
        let entity = model
            .sketch_entities
            .iter()
            .find(|e| e.id().as_str() == entity_id)
            .ok_or("the selected sketch entity has no solved geometry")?;
        if entity_type == "VERTEX" {
            let wire = entity;
            if wire.pointer("/geometry/kind").and_then(Value::as_str) != Some("point") {
                return Err(
                    "hole locations on sketch curve endpoints are not supported yet".into(),
                );
            }
        }
        selected_sketch = Some(sketch);
        if !selected.insert(entity_id) {
            return Err("the sketch selection repeats an entity".into());
        }
    }
    Ok(
        json!({"kind":"sketch_entities","value":{"sketch":selected_sketch.ok_or("the sketch selection is empty")?,"entities":selected}}),
    )
}
fn sketch_axis(feature: &Value, model: &History) -> Mapping<Value> {
    let profile = sketch_entities(queries(feature, "axis")?, model, "EDGE")?;
    let sketch_id = profile
        .pointer("/value/sketch")
        .and_then(Value::as_str)
        .ok_or("the axis sketch is missing")?;
    let [entity_id] = rows(
        profile
            .get("value")
            .ok_or("the axis selection is missing")?,
        "entities",
    )?
    else {
        return Err("a revolve axis needs exactly one sketch construction line".into());
    };
    let entity = model
        .sketch_entities
        .iter()
        .find(|e| Some(e.id().as_str()) == entity_id.as_str())
        .ok_or("the axis line is missing")?;
    if entity.pointer("/geometry/kind").and_then(Value::as_str) != Some("line")
        || entity.get("construction").and_then(Value::as_bool) != Some(true)
    {
        return Err("the selected revolve axis is not a sketch construction line; this axis is not supported yet".into());
    }
    let sketch = model
        .sketches
        .iter()
        .find(|s| s.id().as_str() == sketch_id)
        .ok_or("the axis sketch has no resolved frame")?;
    let frame = sketch
        .pointer("/placement/frame")
        .ok_or("the axis frame is missing")?;
    let origin = topology::vector(
        frame.get("origin").ok_or("the axis origin is missing")?,
        1.0,
    )?;
    let u = topology::vector(
        frame
            .get("u_axis")
            .ok_or("the axis in-plane direction is missing")?,
        1.0,
    )?;
    let normal = topology::vector(
        frame.get("normal").ok_or("the axis normal is missing")?,
        1.0,
    )?;
    let v = topology::cross(normal, u);
    let world = |key: &str| -> Mapping<[f64; 3]> {
        let point = entity
            .get("geometry")
            .and_then(|g| g.get(key))
            .ok_or("the axis endpoint is missing")?;
        let a = number(point, "u")?;
        let b = number(point, "v")?;
        let [ox, oy, oz] = origin;
        let [ux, uy, uz] = u;
        let [vx, vy, vz] = v;
        Ok([
            ox + a * ux + b * vx,
            oy + a * uy + b * vy,
            oz + a * uz + b * vz,
        ])
    };
    let start = world("start")?;
    let end = world("end")?;
    Ok(json!({"origin":topology::point(start),
        "direction":topology::point(topology::unit(topology::sub(end,start))?),
        "reference":{"kind":"sketch_curves","value":{"sketch":sketch_id,"curves":[entity_id]}}}))
}

fn operation(feature: &Value) -> Mapping<&'static str> {
    match value(feature, "operationType") {
        Some("NEW") => Ok("new_body"),
        Some("ADD") => Ok("join"),
        Some("REMOVE") => Ok("cut"),
        Some("INTERSECT") => Ok("intersect"),
        _ => Err("the Boolean operation is not supported yet".into()),
    }
}
fn owned_variable(
    feature: &Value,
    ordinal: usize,
    key: &str,
    source_kind: &str,
    dimension: super::expression::Dimension,
    model: &mut History,
    unresolved: &BTreeSet<String>,
) -> Mapping<()> {
    let source = parameter(feature, key)?;
    let Some(expression) = source
        .get("expression")
        .and_then(Value::as_str)
        .filter(|e| e.contains('#'))
    else {
        return Ok(());
    };
    let evaluated = super::expression::evaluate(expression, dimension, model, unresolved)?;
    let native = text(feature, "featureId")?;
    let kind = if dimension == super::expression::Dimension::Angle {
        "angle"
    } else {
        "length"
    };
    push(
        &mut model.parameters,
        json!({"id":id("parameter",&format!("{native}/{key}")),"owner":id("feature",native),"ordinal":0,
        "name":format!("{key}{ordinal}"),"expression":evaluated.expression,"value":{"kind":kind,"value":evaluated.value},
        "dependencies":evaluated.dependencies,"properties":{"source_kind":source_kind}}),
    )
}
pub(super) fn report_evaluated_variables(
    feature: &Value,
    model: &History,
    report: &mut Report,
) -> Mapping<()> {
    let native = text(feature, "featureId")?;
    let owner = id("feature", native);
    let name = feature
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or(native);
    for row in rows(feature, "parameters").unwrap_or(&[]) {
        let (Some(key), Some(true)) = (
            row.get("parameterId").and_then(Value::as_str),
            row.get("expression")
                .and_then(Value::as_str)
                .map(|e| e.contains('#')),
        ) else {
            continue;
        };
        let unused = match (key, text(feature, "featureType")) {
            ("depth", Ok("extrude")) => value(feature, "endBound") != Some("BLIND"),
            ("angle", Ok("revolve")) => {
                value(feature, "revolveType") == Some("FULL") || enabled(feature, "fullRevolve")?
            }
            _ => false,
        };
        let driven = unused
            || model.parameters.iter().any(|p| {
                p.get("owner").and_then(Value::as_str) == Some(owner.as_str())
                    && p.id().as_str() == id("parameter", &format!("{native}/{key}"))
            });
        if !driven {
            report.push_coded(
                crate::Severity::Degraded,
                name,
                "onshape/history.variable-evaluated",
                format!("{key} uses Part Studio variables; kept as its evaluated value, since driving this value from a parameter is not supported yet"),
            );
        }
    }
    Ok(())
}

pub(super) fn dependencies(
    source: &Value,
    definition: &Value,
    ordinal: usize,
    inputs: &topology::Inputs<'_>,
    model: &History,
) -> Mapping<Vec<String>> {
    let mut result = Vec::new();
    if definition.pointer("/value/kind").and_then(Value::as_str) == Some("native") {
        return Ok(result);
    }
    let operation = definition.pointer("/value/kind").and_then(Value::as_str);
    // A validated stored sketch matrix supplies an absolute frame. The mapped
    // sketch consumes that frame, rather than a historical face selection, so
    // it needs no topology producer (including at the start of the history).
    if operation == Some("sketch")
        && (sketch::built_in_frame(source)
            || inputs
                .sketch_information(text(source, "featureId")?)?
                .is_some())
    {
        return Ok(result);
    }
    let reference = |native: &str| -> Mapping<String> {
        inputs.unique_feature(native, ordinal)?;
        let feature = id("feature", native);
        if model.features.iter().any(|f| {
            f.id().as_str() == feature
                && f.get("ordinal")
                    .and_then(Value::as_u64)
                    .is_some_and(|n| n < ordinal as u64)
                && f.pointer("/definition/value/kind").and_then(Value::as_str) != Some("native")
        }) {
            return Ok(feature);
        }
        Err(format!(
            "feature dependency {native:?} is unresolved before this feature"
        ))
    };
    let parameters = rows(source, "parameters")?;
    let hole_profile = if parameters
        .iter()
        .any(|p| p.get("parameterId").and_then(Value::as_str) == Some("locations"))
    {
        "locations"
    } else {
        "entities"
    };
    for parameter in parameters {
        let key = text(parameter, "parameterId")?;
        if operation == Some("extrude")
            && key == "endBound"
            && value(source, "endBound") == Some("UP_TO_NEXT")
        {
            let faces = definition
                .pointer("/value/value/extent/side/termination/face/value/faces")
                .and_then(Value::as_array)
                .ok_or("UP_TO_NEXT producer selection is missing")?;
            for face in faces {
                let producer = inputs.producer(
                    ordinal,
                    face.as_str().ok_or("UP_TO_NEXT target id is missing")?,
                    topology::OperandKind::Face,
                )?;
                let feature = reference(&producer)?;
                if !result.contains(&feature) {
                    result.push(feature);
                }
            }
            continue;
        }
        let consumed = match operation {
            Some("sketch") => key == "sketchPlane",
            Some("extrude") => {
                key == if value(source, "bodyType") == Some("THIN") {
                    "wallShape"
                } else {
                    "entities"
                } || key == "endBoundEntityFace"
                    && value(source, "endBound") == Some("UP_TO_SURFACE")
                    || key == "booleanScope" && value(source, "operationType") != Some("NEW")
            }
            Some("revolve") => {
                matches!(key, "entities" | "axis")
                    || key == "booleanScope" && value(source, "operationType") != Some("NEW")
            }
            Some("fillet" | "chamfer") => key == "entities",
            Some("hole") => key == "scope" || key == hole_profile,
            _ => false,
        };
        if !consumed {
            continue;
        }
        for source in rows(parameter, "queries")? {
            let mut query = source.clone();
            if source
                .get("queryString")
                .and_then(Value::as_str)
                .is_some_and(|text| text.contains("qCompressed("))
            {
                let resolved = super::query::resolved(source)?;
                for (key, value) in resolved
                    .as_object()
                    .ok_or("dependency query is not an object")?
                {
                    if query.get(key).is_some_and(|outer| outer != value) {
                        return Err("feature dependency query fields contradict each other".into());
                    }
                    query
                        .as_object_mut()
                        .ok_or("dependency query is not an object")?
                        .insert(key.clone(), value.clone());
                }
            }
            let mut explicit = Vec::new();
            if query.get("featureId").is_some() {
                explicit.push(text(&query, "featureId")?.to_owned());
            }
            if query.get("operationId").is_some() {
                for operation in rows(&query, "operationId")? {
                    let (native, _) = operation
                        .as_str()
                        .and_then(|operation| operation.rsplit_once('.'))
                        .ok_or("feature dependency operation is unresolved")?;
                    explicit.push(native.to_owned());
                }
            }
            let historical = match (operation, key) {
                (Some("extrude" | "revolve"), "booleanScope") | (Some("hole"), "scope") => {
                    Some(topology::OperandKind::Body)
                }
                (Some("sketch"), "sketchPlane") | (Some("extrude"), "endBoundEntityFace") => {
                    Some(topology::OperandKind::Face)
                }
                (Some("fillet" | "chamfer"), "entities") => Some(topology::OperandKind::Edge),
                (Some("revolve"), "axis")
                    if query.get("queryType").and_then(Value::as_str) != Some("SKETCH_ENTITY") =>
                {
                    Some(topology::OperandKind::Edge)
                }
                _ => None,
            };
            let mut producers = Vec::new();
            if let Some(kind) = historical.filter(|_| query.get("deterministicIds").is_some()) {
                let ids = rows(&query, "deterministicIds")?;
                if ids.is_empty() {
                    return Err("feature dependency selection is empty".into());
                }
                for native in ids {
                    let producer = inputs.producer_with_explicit(
                        ordinal,
                        native
                            .as_str()
                            .ok_or("feature dependency deterministic id must be a string")?,
                        kind,
                        &explicit,
                    )?;
                    producers.push(producer);
                }
            } else {
                producers = explicit;
            }
            if matches!(operation, Some("fillet" | "chamfer")) {
                let groups = definition
                    .pointer("/value/value/groups")
                    .and_then(Value::as_array)
                    .ok_or("feature dependency blend groups are missing")?;
                for group in groups {
                    let edges = group
                        .pointer("/edges/value/edges")
                        .and_then(Value::as_array)
                        .ok_or("feature dependency final edge selection is missing")?;
                    for edge in edges {
                        let producer = inputs.producer(
                            ordinal,
                            edge.as_str().ok_or("selected edge id is missing")?,
                            topology::OperandKind::Edge,
                        )?;
                        if !producers.contains(&producer) {
                            producers.push(producer);
                        }
                    }
                }
            }
            if producers.is_empty() {
                return Err("feature dependency has no resolved producer".into());
            }
            for producer in producers {
                let feature = reference(&producer)?;
                if !result.contains(&feature) {
                    result.push(feature);
                }
            }
        }
    }
    Ok(result)
}

fn full_revolve(feature: &Value) -> Mapping<bool> {
    Ok(enabled(feature, "fullRevolve")? || value(feature, "revolveType") == Some("FULL"))
}

/// `feature` as its current definition states it. A versioned hole keeps the rows of its old
/// definition beside the ones in use, which carry a `V2` suffix: each of those takes the
/// place of its old row.
fn current_definition(feature: &Value) -> Mapping<std::borrow::Cow<'_, Value>> {
    use std::borrow::Cow;
    const VERSIONED: [&str; 14] = [
        "style",
        "endStyle",
        "holeDiameter",
        "tapDrillDiameter",
        "majorDiameter",
        "cBoreDiameter",
        "cBoreDepth",
        "cSinkDiameter",
        "cSinkAngle",
        "holeDepth",
        "tipAngle",
        "depthToTip",
        "tappedDepth",
        "isTappedThrough",
    ];
    if text(feature, "featureType")? != "hole"
        || !(enabled(feature, "isV2")? || value(feature, "holeVersion") == Some("V3"))
    {
        return Ok(Cow::Borrowed(feature));
    }
    let stored = rows(feature, "parameters")?;
    let replaced = |row: &Value| {
        row.get("parameterId")
            .and_then(Value::as_str)
            .and_then(|key| key.strip_suffix("V2"))
            .filter(|key| VERSIONED.contains(key))
            .map(str::to_owned)
    };
    let current: BTreeSet<String> = stored.iter().filter_map(replaced).collect();
    let parameters: Vec<Value> = stored
        .iter()
        .filter(|row| {
            row.get("parameterId")
                .and_then(Value::as_str)
                .is_none_or(|key| !current.contains(key))
        })
        .map(|row| {
            let mut row = row.clone();
            if let (Some(key), Some(fields)) = (replaced(&row), row.as_object_mut()) {
                fields.insert("parameterId".to_owned(), json!(key));
            }
            row
        })
        .collect();
    let mut feature = feature.clone();
    if let Some(fields) = feature.as_object_mut() {
        fields.insert("parameters".to_owned(), Value::Array(parameters));
    }
    Ok(Cow::Owned(feature))
}

// Every true option must have a feature-specific interpretation. Inactive
// children are retained UI state, not instructions to change the solid.
fn check_options(feature: &Value) -> Mapping<()> {
    let kind = text(feature, "featureType")?;
    if !matches!(
        kind,
        "newSketch" | "assignVariable" | "extrude" | "revolve" | "fillet" | "chamfer" | "hole"
    ) {
        return Ok(());
    }
    for row in rows(feature, "parameters")? {
        if row.get("value").and_then(Value::as_bool) != Some(true) {
            continue;
        }
        let key = text(row, "parameterId")?;
        let inactive = match (kind, key) {
            ("extrude", "offsetOppositeDirection") => !enabled(feature, "hasOffset")?,
            ("extrude", "startOffsetOppositeDirection") => !enabled(feature, "startOffset")?,
            ("extrude", "draftPullDirection") => !enabled(feature, "hasDraft")?,
            // Only the thin form reads these, and it has its own refusal.
            ("extrude" | "revolve", "midplane" | "flipWall") => {
                value(feature, "bodyType") != Some("THIN")
            }
            ("revolve", "hasStartBound" | "symmetric") => full_revolve(feature)?,
            ("revolve", "startOppositeDirection" | "startBoundHasOffset") => {
                full_revolve(feature)? || !enabled(feature, "hasStartBound")?
            }
            ("revolve", "startBoundOffsetFlip") => {
                full_revolve(feature)?
                    || !enabled(feature, "hasStartBound")?
                    || !enabled(feature, "startBoundHasOffset")?
            }
            // A blind end has no offset; another end has its own refusal.
            ("revolve", "endBoundHasOffset" | "endBoundOffsetFlip") => {
                full_revolve(feature)?
                    || value(feature, "endBound").is_none_or(|bound| bound == "BLIND")
            }
            ("extrude", k)
                if k.starts_with("secondDirection")
                    || k == "hasSecondDirectionOffset"
                    || k == "hasSecondDirectionDraft" =>
            {
                !enabled(feature, "hasSecondDirection")?
            }
            (
                "fillet",
                "partialOppositeParameter"
                | "useTrimmedFirstBound"
                | "secondBound"
                | "useTrimmedSecondBound",
            ) => !enabled(feature, "isPartial")?,
            ("fillet", "flipAsymmetric") => !enabled(feature, "isAsymmetric")?,
            ("fillet", "smoothTransition") => !enabled(feature, "isVariable")?,
            // Only a blind hole has a depth to measure to the tip.
            ("hole", "isMultiple" | "useTipDepth") => value(feature, "endStyle") != Some("BLIND"),
            // Ends that take an offset have their own refusal.
            ("hole", "offset" | "oppositeOffsetDirection") => matches!(
                value(feature, "endStyle"),
                Some("BLIND" | "THROUGH" | "THROUGH_ALL")
            ),
            ("hole", "isTappedThrough") => {
                parameter(feature, "standardTappedOrClearance")
                    .ok()
                    .and_then(|p| p.pointer("/value/type"))
                    .and_then(Value::as_str)
                    != Some("Tapped")
            }
            _ => false,
        };
        let used = match kind {
            "extrude" => matches!(
                key,
                "oppositeDirection" | "symmetric" | "startOffset" | "startOffsetOppositeDirection"
            ),
            "revolve" => matches!(key, "fullRevolve" | "oppositeDirection"),
            // `map` refuses the form of allowEdgeOverflow that differs, the one turned off.
            "fillet" => matches!(key, "tangentPropagation" | "allowEdgeOverflow"),
            "chamfer" => matches!(key, "tangentPropagation" | "oppositeDirection"),
            // Holes are drilled from their sketch plane, which startFromSketch states.
            "hole" => matches!(
                key,
                "isTapped" | "isTappedThrough" | "depthToTip" | "startFromSketch"
            ),
            _ => false,
        };
        // Surface scope cannot affect the supported solid body form. Default
        // solid scope is resolved by the existing whole-body scope checks.
        // defaultsChanged is fillet UI bookkeeping; showTappedDepth is display
        // only; isV2 selects the hole record version, whose geometry is explicit.
        // disableImprinting stops the sketch from splitting faces, which this reader never does.
        let no_effect = matches!(
            (kind, key),
            (
                "extrude" | "revolve",
                "defaultScope" | "defaultSurfaceScope"
            ) | ("fillet", "defaultsChanged")
                | ("newSketch", "disableImprinting")
                | ("hole", "showTappedDepth" | "showThreadClass" | "isV2")
        );
        if !inactive && !used && !no_effect {
            return Err(format!("{key} is not supported yet"));
        }
    }
    Ok(())
}

/// The option, if any, that cadmpeg's design history leaves out of a feature it still states as
/// a step. It honors or refuses the other options `check_options` and `map` name.
pub(super) fn dropped_by_codec(feature: &Value) -> Option<&'static str> {
    let other = |key, read| value(feature, key).is_some_and(|choice| choice != read);
    match text(feature, "featureType").ok()? {
        "extrude" if other("domain", "MODEL") => Some("domain"),
        "fillet" if enabled(feature, "smoothCorners") == Ok(true) => Some("smoothCorners"),
        "revolve"
            if enabled(feature, "fullRevolve") == Ok(false)
                && value(feature, "revolveType") != Some("FULL")
                && other("endBound", "BLIND") =>
        {
            Some("endBound")
        }
        _ => None,
    }
}

pub(super) fn map(
    feature: &Value,
    ordinal: usize,
    inputs: &topology::Inputs<'_>,
    model: &mut History,
    report: &mut Report,
    unresolved: &BTreeSet<String>,
) -> Mapping<Value> {
    let mut keys = std::collections::BTreeSet::new();
    for parameter in rows(feature, "parameters")? {
        if !keys.insert(text(parameter, "parameterId")?) {
            return Err("feature parameter keys repeat".into());
        }
    }
    let current = current_definition(feature)?;
    let feature = current.as_ref();
    for key in [
        "hasSecondDirection",
        "hasDraft",
        "hasSecondDirectionDraft",
        "hasOffset",
        "startOffset",
        "startOffsetOppositeDirection",
        "isVariable",
        "isPartial",
        "allowEdgeOverflow",
        "symmetric",
        "oppositeDirection",
        "fullRevolve",
        "tangentPropagation",
        "midplane",
        "flipWall",
        "isTapped",
        "isTappedThrough",
        "depthToTip",
    ] {
        enabled(feature, key)?;
    }
    if feature
        .get("namespace")
        .and_then(Value::as_str)
        .is_some_and(|s| !s.is_empty())
    {
        // Bundle v1 keeps input selections in bodydetails and only a final STEP
        // export. Neither proves the complete shape at this feature's output.
        let name = text(feature, "name").or_else(|_| text(feature, "featureId"))?;
        return Err(format!(
            "custom FeatureScript feature {name} is not supported yet: bundle format 1 \
             lacks complete per-feature body geometry to prove a frozen step"
        ));
    }
    check_options(feature)?;
    // Onshape writes the default, true, on every fillet: SolidCraft's ordinary fillet
    // overflows its neighbors the same way. Only a fillet told to keep edges differs.
    if text(feature, "featureType")? == "fillet"
        && parameter(feature, "allowEdgeOverflow").is_ok()
        && !enabled(feature, "allowEdgeOverflow")?
    {
        return Err(
            "a fillet that keeps edges (allowEdgeOverflow off) is not supported yet".into(),
        );
    }
    let scope = scope_queries(feature, "booleanScope")?;
    let scoped = if !scope.is_empty() {
        let state = inputs.load(ordinal, feature)?;
        state.whole_body_scope(feature)?;
        Some(state)
    } else {
        None
    };
    match text(feature, "featureType")? {
        "newSketch" => sketch::map(feature, ordinal, inputs, model, report, unresolved),
        "assignVariable" => {
            if value(feature, "mode").is_some_and(|m| m != "ASSIGNED") {
                return Err("measured variables are not supported yet".into());
            }
            let name = value(feature, "name").ok_or("the variable name is missing")?;
            if model.parameters.iter().any(|p| {
                p.get("owner").is_none_or(Value::is_null)
                    && p.get("name").and_then(Value::as_str) == Some(name)
            }) {
                return Err("variable reassignment is not supported yet".into());
            }
            let (key, kind, dimension) = match value(feature, "variableType") {
                Some("LENGTH") => (
                    "lengthValue",
                    "length",
                    super::expression::Dimension::Length,
                ),
                Some("ANGLE") => ("angleValue", "angle", super::expression::Dimension::Angle),
                Some("NUMBER") => ("numberValue", "real", super::expression::Dimension::Scalar),
                _ => return Err("this variable type is not supported yet".into()),
            };
            let source = parameter(feature, key)?;
            let expression = text(source, "expression")?;
            let evaluated = super::expression::evaluate(expression, dimension, model, unresolved)?;
            let ordinal = model
                .parameters
                .iter()
                .filter(|p| p.get("owner").is_none_or(Value::is_null))
                .count();
            let properties = evaluated.display_unit.as_ref().map_or_else(
                || json!({"retain_without_sketches":"true"}),
                |unit| json!({"display_unit": unit,"retain_without_sketches":"true"}),
            );
            push(
                &mut model.parameters,
                json!({"id":id("parameter",text(feature,"featureId")?),"ordinal":ordinal,"name":name,
                "expression":evaluated.expression,"value":{"kind":kind,"value":evaluated.value},"dependencies":evaluated.dependencies,"properties":properties}),
            )?;
            Ok(definition(
                "tree_node",
                json!({"role":"equations", "children":{"children":[]}}),
            ))
        }
        "extrude" => {
            let thin = value(feature, "bodyType") == Some("THIN");
            if !thin && value(feature, "bodyType") != Some("SOLID") {
                return Err("non-solid extrudes are not supported yet".into());
            }
            let profile = profile(
                feature,
                if thin { "wallShape" } else { "entities" },
                model,
                inputs,
            )?;
            if thin {
                return Err("thin-wall extrudes are not supported yet: the design-history profile does not state the resolved wall boundaries".into());
            }
            if let Some(domain) = value(feature, "domain").filter(|domain| *domain != "MODEL") {
                return Err(format!("domain {domain} is not supported yet"));
            }
            if enabled(feature, "startOffset")? {
                if value(feature, "startOffsetBound") != Some("BLIND") {
                    return Err("startOffsetBound is not supported yet: only BLIND startOffset is supported".into());
                }
                if enabled(feature, "symmetric")? {
                    return Err("startOffset on a symmetric extrude is not supported yet".into());
                }
                if value(feature, "endBound") == Some("UP_TO_NEXT") {
                    return Err(
                        "startOffset on an extrude up to the next face is not supported yet".into(),
                    );
                }
            }
            if enabled(feature, "symmetric")? && value(feature, "endBound") != Some("BLIND") {
                return Err("symmetric extrudes with this bound are not supported yet".into());
            }
            let termination = match value(feature, "endBound") {
                Some("BLIND") => {
                    json!({"kind": "blind", "length": length(feature, "depth", model, unresolved)?})
                }
                Some("THROUGH_ALL") => json!({"kind": "through_all"}),
                Some("UP_TO_SURFACE") => {
                    let state = scoped.map_or_else(|| inputs.load(ordinal, feature), Ok)?;
                    let face = state.selection(feature, "endBoundEntityFace", "faces")?;
                    state.require_planes(&face)?;
                    push(&mut model.feature_input_topologies, state.row.clone())?;
                    json!({"kind": "to_face", "face": face})
                }
                Some("UP_TO_NEXT") => {
                    let state = scoped.map_or_else(|| inputs.load(ordinal, feature), Ok)?;
                    let face = super::extent::next(&state, feature, &profile, model)?;
                    state.require_planes(&face)?;
                    push(&mut model.feature_input_topologies, state.row.clone())?;
                    json!({"kind": "to_face", "face": face})
                }
                _ => return Err("this extrude bound is not supported yet".into()),
            };
            if value(feature, "endBound") == Some("BLIND") {
                owned_variable(
                    feature,
                    ordinal,
                    "depth",
                    if enabled(feature, "symmetric")? {
                        "TotalDistance"
                    } else {
                        "AlongDistance"
                    },
                    super::expression::Dimension::Length,
                    model,
                    unresolved,
                )?;
            }
            let start = if enabled(feature, "startOffset")? {
                let distance = length(feature, "startOffsetDistance", model, unresolved)?;
                // cadmpeg's design origin follows the extrusion direction;
                // this model row follows the sketch normal (092ee08de).
                let reverse = enabled(feature, "oppositeDirection")?
                    != enabled(feature, "startOffsetOppositeDirection")?;
                json!({"kind":"offset_profile_plane", "offset": if reverse { -distance } else { distance }})
            } else {
                json!({"kind":"profile_plane"})
            };
            let direction = if enabled(feature, "oppositeDirection")? {
                json!({"kind": "reversed_profile_normal"})
            } else {
                json!({"kind": "profile_normal"})
            };
            let definition = definition(
                "extrude",
                json!({"profile": {"kind": "planar", "value": profile}, "direction": direction,
                "start": start, "extent": {"kind": if enabled(feature,"symmetric")? {"symmetric"} else {"one_sided"}, "side": {"termination": termination}}, "op": operation(feature)?, "solid": true}),
            );
            Ok(definition)
        }
        "revolve" => {
            if !full_revolve(feature)? {
                if let Some(bound) = value(feature, "endBound").filter(|bound| *bound != "BLIND") {
                    return Err(format!("endBound {bound} is not supported yet"));
                }
            }
            if value(feature, "bodyType") != Some("SOLID") {
                return Err("non-solid revolves are not supported yet".into());
            }
            let profile = profile(feature, "entities", model, inputs)?;
            let axis_queries = queries(feature, "axis")?;
            let axis = if axis_queries.iter().any(|q| {
                super::query::resolved(q).is_ok_and(|q| {
                    q.get("queryType").and_then(Value::as_str) == Some("SKETCH_ENTITY")
                })
            }) {
                sketch_axis(feature, model)?
            } else {
                scoped
                    .map_or_else(|| inputs.load(ordinal, feature), Ok)?
                    .axis(feature, "axis")?
            };
            let angle = match value(feature, "revolveType") {
                Some("FULL") => std::f64::consts::TAU,
                Some("ONE_DIRECTION") => {
                    quantity(parameter(feature, "angle")?, true, model, unresolved)?
                }
                None if enabled(feature, "fullRevolve")? => std::f64::consts::TAU,
                None if parameter(feature, "fullRevolve")
                    .ok()
                    .and_then(|p| p.get("value"))
                    .and_then(Value::as_bool)
                    == Some(false) =>
                {
                    quantity(parameter(feature, "angle")?, true, model, unresolved)?
                }
                _ => return Err("this revolve extent is not supported yet".into()),
            };
            if angle < 0.0 {
                return Err(
                    "the direction convention for a negative revolve angle is unresolved".into(),
                );
            }
            if angle < std::f64::consts::TAU {
                owned_variable(
                    feature,
                    ordinal,
                    "angle",
                    "AlongAngle",
                    super::expression::Dimension::Angle,
                    model,
                    unresolved,
                )?;
            }
            let angle = if enabled(feature, "oppositeDirection")? {
                -angle
            } else {
                angle
            };
            Ok(definition(
                "revolve",
                json!({"construction": {"kind": "resolved", "value": {"profile": profile, "axis": axis,
                "extent": {"kind": "one_sided", "termination": {"kind": "angle", "angle": angle}}}}, "op": operation(feature)?}),
            ))
        }
        kind @ ("fillet" | "chamfer") => {
            if kind == "fillet"
                && (value(feature, "crossSection") != Some("CIRCULAR")
                    || value(feature, "filletType").is_some_and(|s| s != "EDGE"))
            {
                return Err("crossSection or filletType is not supported yet: only circular constant-radius edge fillets are supported".into());
            }
            if kind == "fillet" {
                if let Some(control) =
                    value(feature, "blendControlType").filter(|control| *control != "RADIUS")
                {
                    return Err(format!("blendControlType {control} is not supported yet"));
                }
            }
            if kind == "chamfer"
                && value(feature, "chamferMethod").is_some_and(|method| method != "FACE_OFFSET")
            {
                return Err("chamferMethod is not supported yet".into());
            }
            let state = scoped.map_or_else(|| inputs.load(ordinal, feature), Ok)?;
            let mut edges = state.selection(feature, "entities", "edges")?;
            if enabled(feature, "tangentPropagation")? {
                edges = state.tangent_chain(&edges)?;
            }
            state.require_edges(&edges)?;
            let mut group = json!({"edges": edges});
            let (key, spec) = if kind == "fillet" {
                (
                    "radius",
                    json!({"kind": "constant", "radius": length(feature, "radius", model, unresolved)?}),
                )
            } else {
                (
                    "spec",
                    match value(feature, "chamferType") {
                        Some("EQUAL_OFFSETS") => {
                            json!({"kind": "distance", "distance": length(feature, "width", model, unresolved)?})
                        }
                        Some("TWO_OFFSETS") => {
                            json!({"kind": "two_distances", "first": length(feature, "width1", model, unresolved)?, "second": length(feature, "width2", model, unresolved)?})
                        }
                        Some("DISTANCE_ANGLE") => {
                            json!({"kind": "distance_angle", "distance": length(feature, "width", model, unresolved)?, "angle": quantity(parameter(feature, "angle")?, true, model, unresolved)?})
                        }
                        _ => return Err("this chamfer type is not supported yet".into()),
                    },
                )
            };
            group
                .as_object_mut()
                .ok_or("blend group is missing")?
                .insert(key.into(), spec);
            push(&mut model.feature_input_topologies, state.row)?;
            let operation = if kind == "chamfer" {
                json!({"groups": [group], "flip_direction": enabled(feature, "oppositeDirection")?})
            } else {
                json!({"groups": [group]})
            };
            Ok(definition(kind, operation))
        }
        "hole" => hole(feature, ordinal, inputs, model, unresolved),
        other => Err(format!("{other} features are not supported yet")),
    }
}

fn hole(
    feature: &Value,
    ordinal: usize,
    inputs: &topology::Inputs<'_>,
    model: &mut History,
    unresolved: &BTreeSet<String>,
) -> Mapping<Value> {
    if enabled(feature, "oppositeDirection")? {
        return Err("reversed hole drilling is not supported yet".into());
    }
    if let Some(start) = value(feature, "startStyle").filter(|start| *start == "PLANE") {
        return Err(format!("startStyle {start} is not supported yet"));
    }
    if rows(feature, "parameters")?.iter().any(|p| {
        p.get("parameterId")
            .and_then(Value::as_str)
            .is_some_and(|id| id.starts_with("standard") && id != "standardTappedOrClearance")
    }) {
        return Err("this hole standard table is not supported yet".into());
    }
    let standard = parameter(feature, "standardTappedOrClearance")
        .ok()
        .and_then(|p| p.get("value"))
        .filter(|v| !v.is_null());
    let tapped = match standard.map(|s| s.get("type").and_then(Value::as_str)) {
        None => false,
        Some(Some("Tapped")) => true,
        Some(Some("Clearance")) => false,
        Some(_) => return Err("this hole standard type is not supported yet".into()),
    };
    if enabled(feature, "isTapped")? && !tapped {
        return Err("a tapped hole without a thread standard is not supported yet".into());
    }
    let profile = profile(
        feature,
        if rows(feature, "parameters")?
            .iter()
            .any(|p| p.get("parameterId").and_then(Value::as_str) == Some("locations"))
        {
            "locations"
        } else {
            "entities"
        },
        model,
        inputs,
    )?;
    if !scope_queries(feature, "scope")?.is_empty() {
        inputs
            .load(ordinal, feature)?
            .whole_body_scope_key(feature, "scope")?;
    }
    let form = match value(feature, "style") {
        Some("SIMPLE") => json!({"kind":"simple"}),
        Some("C_BORE") => {
            json!({"kind":"counterbore","diameter":length(feature, "cBoreDiameter", model, unresolved)?,"depth":length(feature, "cBoreDepth", model, unresolved)?})
        }
        Some("C_SINK") => {
            json!({"kind":"countersink","diameter":length(feature, "cSinkDiameter", model, unresolved)?,"angle":quantity(parameter(feature, "cSinkAngle")?, true, model, unresolved)?})
        }
        _ => return Err("this hole style is not supported yet".into()),
    };
    let through = match value(feature, "endStyle") {
        Some("THROUGH" | "THROUGH_ALL") => true,
        Some("BLIND") => false,
        _ => return Err("this hole end is not supported yet".into()),
    };
    let diameter = if tapped && parameter(feature, "tapDrillDiameter").is_ok() {
        length(feature, "tapDrillDiameter", model, unresolved)?
    } else {
        length(feature, "holeDiameter", model, unresolved)?
    };
    let mut construction = json!({"kind": form});
    if let (Some(standard), Some(fields)) = (standard, construction.as_object_mut()) {
        fields.insert(
            "specification".into(),
            specification(feature, standard, tapped, model, unresolved)?,
        );
    }
    let mut operation = json!({"profile": profile, "profile_filter": "points",
        "shape": {"diameter": diameter, "construction": {"kind": "form", "value": construction}}});
    let fields = operation
        .as_object_mut()
        .ok_or("the hole definition is missing")?;
    if through {
        fields.insert("extent".into(), json!({"kind": "through_all"}));
    } else {
        let tip = quantity(parameter(feature, "tipAngle")?, true, model, unresolved)?;
        let bottom = if (tip - std::f64::consts::PI).abs() < DRILL_TIP_ANGLE_TOLERANCE {
            json!({"kind": "flat"})
        } else if tip > 0.0 && tip < std::f64::consts::PI {
            json!({"kind": "angled", "included_angle": tip, "depth_to_tip": required_boolean(feature, "depthToTip")?})
        } else {
            return Err("this drill point angle is not supported yet".into());
        };
        fields.insert(
            "extent".into(),
            json!({"kind": "blind", "length": length(feature, "holeDepth", model, unresolved)?}),
        );
        fields.insert("bottom".into(), bottom);
    }
    Ok(definition("hole", operation))
}
fn specification(
    feature: &Value,
    standard: &Value,
    tapped: bool,
    model: &History,
    unresolved: &BTreeSet<String>,
) -> Mapping<Value> {
    let name = standard
        .get("standard")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or("the hole standard is missing")?;
    let hand = text(standard, "hand")?;
    if !matches!(hand, "left" | "right") {
        return Err("thread hand is unresolved".into());
    }
    let modeled = super::boolean_field(standard, "modeled")?;
    let cosmetic = super::boolean_field(standard, "cosmetic")?;
    if standard.get("modeled").is_none() || standard.get("cosmetic").is_none() {
        return Err("hole standard modeled and cosmetic facts are unresolved".into());
    }
    let size = standard
        .get("size")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    if !tapped {
        let mut clearance = json!({"kind": "clearance", "standard": name, "hand": hand, "modeled": modeled, "cosmetic": cosmetic, "depth": {"kind": "hole_depth"}});
        let fields = clearance
            .as_object_mut()
            .ok_or("the hole clearance is missing")?;
        if let Some(size) = size {
            fields.insert("designation".into(), json!(size));
        }
        if let Some(fit) = standard
            .get("fit")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            fields.insert("fit".into(), json!(fit));
        }
        return Ok(clearance);
    }
    let depth = if required_boolean(feature, "isTappedThrough")? {
        json!({"kind": "hole_depth"})
    } else {
        json!({"kind": "blind", "depth": length(feature, "tappedDepth", model, unresolved)?})
    };
    let mut threaded = json!({"kind": "threaded", "standard": name, "hand": hand, "modeled": modeled, "cosmetic": cosmetic, "depth": depth});
    let fields = threaded
        .as_object_mut()
        .ok_or("the hole thread is missing")?;
    if let Some(size) = size {
        fields.insert("designation".into(), json!(size));
    }
    if let Some(pitch) = standard.get("pitch").and_then(Value::as_str) {
        let mut parts = pitch.split_whitespace();
        if let (Some(Ok(n)), Some(unit), None) = (
            parts.next().map(str::parse::<f64>),
            parts.next(),
            parts.next(),
        ) {
            let pitch = match unit {
                "mm" => Some(n),
                "tpi" if n > 0.0 => Some(25.4 / n),
                _ => None,
            };
            if let Some(pitch) = pitch.filter(|p| p.is_finite() && *p > 0.0) {
                fields.insert("pitch".into(), json!(pitch));
            }
        }
    }
    if parameter(feature, "majorDiameter").is_ok() {
        fields.insert(
            "major_diameter".into(),
            json!(length(feature, "majorDiameter", model, unresolved)?),
        );
    }
    Ok(threaded)
}

/// Whether a sketch-region query names every region of its own sketch: Onshape stores the
/// resolved region ids beside `qSketchRegion(id + "<sketch>", <inner loops>)` even when the
/// whole sketch was picked, so those ids are not a subset.
fn whole_sketch_region_query(query: &Value) -> bool {
    let (Some("BTMIndividualSketchRegionQuery-140"), Some(sketch), Some(string)) = (
        query.get("btType").and_then(Value::as_str),
        query.get("featureId").and_then(Value::as_str),
        query.get("queryString").and_then(Value::as_str),
    ) else {
        return false;
    };
    let inner = match query.get("filterInnerLoops").and_then(Value::as_bool) {
        Some(true) => "true",
        Some(false) | None => "false",
    };
    let expected = format!("query=qSketchRegion(id+\"{sketch}\",{inner});");
    let stripped: String = string.chars().filter(|c| !c.is_whitespace()).collect();
    // The literal keeps its exact text, so ids that differ only in whitespace stay distinct.
    string.contains(&format!("\"{sketch}\""))
        && stripped == expected.replace(char::is_whitespace, "")
}

#[cfg(test)]
mod whole_sketch_tests {
    use super::whole_sketch_region_query;
    use serde_json::json;

    #[test]
    fn a_whole_sketch_query_with_resolved_ids_is_not_a_subset() {
        let query = |string: &str, inner: Option<bool>| {
            let mut q = json!({"btType": "BTMIndividualSketchRegionQuery-140",
                "featureId": "FsketchA", "queryString": string, "deterministicIds": ["JHD"]});
            if let Some(inner) = inner {
                q["filterInnerLoops"] = json!(inner);
            }
            q
        };
        assert!(whole_sketch_region_query(&query(
            "query = qSketchRegion(id + \"FsketchA\", false);",
            None
        )));
        assert!(whole_sketch_region_query(&query(
            "query=qSketchRegion(id+\"FsketchA\",true);",
            Some(true)
        )));
        // Another sketch, the other inner-loop setting, or a narrower query is a subset.
        assert!(!whole_sketch_region_query(&query(
            "query = qSketchRegion(id + \"FsketchB\", false);",
            None
        )));
        assert!(!whole_sketch_region_query(&query(
            "query = qSketchRegion(id + \"FsketchA\", false);",
            Some(true)
        )));
        assert!(!whole_sketch_region_query(&query(
            "query = qContainsPoint(qSketchRegion(id + \"FsketchA\", false), vector(0, 0, 0) * meter);",
            None
        )));
        let mut other = query("query = qSketchRegion(id + \"FsketchA\", false);", None);
        other["btType"] = json!("BTMIndividualQuery-138");
        assert!(!whole_sketch_region_query(&other));
    }
}

#[cfg(test)]
mod option_tests {
    use super::*;

    #[test]
    fn classify_enabled_booleans_per_feature() {
        for (kind, used, refused, inert) in [
            (
                "extrude",
                vec!["oppositeDirection", "symmetric", "startOffset"],
                vec![
                    "hasSecondDirection",
                    "hasOffset",
                    "hasDraft",
                    "hasExtrudeDirection",
                ],
                vec![
                    "defaultScope",
                    "defaultSurfaceScope",
                    "secondDirectionOppositeDirection",
                    "hasSecondDirectionOffset",
                    "secondDirectionOffsetOppositeDirection",
                    "startOffsetOppositeDirection",
                    "offsetOppositeDirection",
                    "draftPullDirection",
                ],
            ),
            (
                "revolve",
                vec!["fullRevolve", "oppositeDirection"],
                vec!["hasStartBound", "symmetric"],
                vec![
                    "defaultSurfaceScope",
                    "midplane",
                    "flipWall",
                    "startOppositeDirection",
                    "endBoundHasOffset",
                ],
            ),
            (
                "fillet",
                vec!["tangentPropagation", "allowEdgeOverflow"],
                vec!["isVariable", "isAsymmetric", "smoothCorners"],
                vec![
                    "defaultsChanged",
                    "partialOppositeParameter",
                    "flipAsymmetric",
                    "secondBound",
                ],
            ),
            (
                "chamfer",
                vec!["tangentPropagation", "oppositeDirection"],
                vec![],
                vec![],
            ),
            (
                "hole",
                vec!["isTapped", "depthToTip", "startFromSketch"],
                vec![],
                vec!["isTappedThrough", "showTappedDepth", "isV2", "useTipDepth"],
            ),
            ("assignVariable", vec![], vec![], vec![]),
            ("newSketch", vec![], vec![], vec!["disableImprinting"]),
        ] {
            for key in used.into_iter().chain(inert) {
                let feature =
                    json!({"featureType":kind,"parameters":[{"parameterId":key,"value":true}]});
                assert!(check_options(&feature).is_ok(), "{kind}: {key}");
            }
            for key in refused.into_iter().chain(["unknownEnabledOption"]) {
                let feature =
                    json!({"featureType":kind,"parameters":[{"parameterId":key,"value":true}]});
                assert_eq!(
                    check_options(&feature),
                    Err(format!("{key} is not supported yet"))
                );
            }
        }
    }

    #[test]
    fn a_full_revolve_ignores_its_hidden_second_end() {
        for full in [
            json!({"parameterId":"fullRevolve","value":true}),
            json!({"parameterId":"revolveType","value":"FULL"}),
        ] {
            let feature = json!({"featureType":"revolve","parameters":[
                full, {"parameterId":"hasStartBound","value":true}]});
            assert_eq!(check_options(&feature), Ok(()));
        }
    }

    #[test]
    fn active_children_are_not_silently_ignored() {
        for (kind, parent, child) in [
            ("extrude", "hasOffset", "offsetOppositeDirection"),
            (
                "extrude",
                "hasSecondDirection",
                "secondDirectionOppositeDirection",
            ),
            ("extrude", "hasDraft", "draftPullDirection"),
            ("fillet", "isPartial", "partialOppositeParameter"),
        ] {
            let feature = json!({"featureType":kind,"parameters":[
                {"parameterId":child,"value":true}, {"parameterId":parent,"value":true}]});
            assert!(check_options(&feature).is_err());
        }
    }

    #[test]
    fn only_options_the_codec_drops_leave_its_history() {
        for (kind, key, value) in [
            ("extrude", "domain", json!("FLAT")),
            ("fillet", "smoothCorners", json!(true)),
            ("revolve", "endBound", json!("UP_TO_SURFACE")),
        ] {
            let feature = json!({"featureType":kind,"parameters":[
                {"parameterId":key,"value":value}]});
            assert_eq!(dropped_by_codec(&feature), Some(key), "{kind}");
        }
        for (kind, key, value) in [
            ("extrude", "startOffset", json!(true)),
            ("extrude", "hasExtrudeDirection", json!(true)),
            ("revolve", "hasStartBound", json!(true)),
            ("fillet", "isAsymmetric", json!(true)),
            ("fillet", "blendControlType", json!("WIDTH")),
            ("chamfer", "chamferMethod", json!("APEX_RANGE")),
        ] {
            let feature = json!({"featureType":kind,"parameters":[
                {"parameterId":key,"value":value}]});
            assert_eq!(dropped_by_codec(&feature), None, "{kind} {key}");
        }
    }
}
