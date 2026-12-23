//! Design operands projected for the existing history mapper.
use super::json::{kind, payload, text, vector, xyz};
use super::{boolean_scope, parameters::Binder, sketch::Sketches, Plan};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
pub(super) fn project(
    operation: &Value,
    feature: &str,
    plan: &Plan,
    _sketches: &Sketches<'_>,
    _binder: &Binder<'_>,
) -> Result<(Value, Vec<String>), String> {
    let _: cadmpeg_ir::design::ops::swept::Sweep = serde_json::from_value(operation.clone())
        .map_err(|e| format!("the sweep is not completely readable: {e}"))?;
    if let Some(result) = super::helix::sweep(operation, feature, plan, _sketches, _binder) {
        return result;
    }
    let several_allowed = native_options(operation)?;
    let sketches_rows: Vec<Value> = super::json::rows(plan.design, "sketches")
        .chain(super::json::rows(plan.design, "spatial_sketches"))
        .cloned()
        .collect();
    let entity_rows: Vec<Value> = super::json::rows(plan.design, "sketch_entities")
        .chain(super::json::rows(plan.design, "spatial_sketch_entities"))
        .cloned()
        .collect();
    let sketches = index(&sketches_rows)?;
    let entities = index(&entity_rows)?;
    let positions = plan
        .positions
        .iter()
        .map(|(k, v)| (k.as_str(), *v))
        .collect();
    let curves: BTreeSet<&str> = plan
        .constructions
        .iter()
        .filter(|step| {
            plan.features
                .get(*step)
                .and_then(|feature| feature.pointer("/definition/operation"))
                .is_some_and(|operation| kind(operation) == Some("curve"))
        })
        .map(String::as_str)
        .collect();
    let inputs = plan.whole_inputs(feature);
    let selections = Selections {
        sketches: &sketches,
        entities: &entities,
        positions: &positions,
        curves: &curves,
        consumer: feature,
        topologies: &inputs,
    };
    // Use the same profile projection as extrude and revolve: a section can name
    // regions (including trimmed boundaries), not only a whole sketch.
    let (mut normalized, scope) = scoped(operation, feature, plan)?;
    // The body form comes first: the proof of a first body needs a stated solid.
    let unstated_body = settle_unstated_body(&mut normalized, plan);
    if let Some(output) = normalized.get_mut("output") {
        let first = super::ops::first_body_output(output, feature, plan);
        *output = super::ops::settle_sole_body(&first, feature, plan);
    }
    let section = if operation.get("section").and_then(kind) == Some("profile")
        && operation
            .pointer("/section/picks/kind")
            .and_then(Value::as_str)
            == Some("named")
    {
        // The section states its kind beside the profile's own fields.
        let mut profile = operation.get("section").cloned();
        if let Some(fields) = profile.as_mut().and_then(Value::as_object_mut) {
            fields.remove("kind");
        }
        let (selected, _) =
            super::ops::swept_profile(profile.as_ref(), feature, plan, _sketches, true)?;
        if let Some(map) = normalized.as_object_mut() {
            map.insert("section".into(), json!({"kind":"generated"}));
        }
        Some(json!({"kind":"profile","value":{"kind":"planar","value":selected}}))
    } else if operation.get("section").and_then(kind) == Some("generated") {
        Some(generated_section(operation, _binder)?)
    } else {
        None
    };
    let mut row = normalize(&normalized, &selections, _binder)?;
    boolean_scope::insert(&mut row, scope);
    if let Some(section) = section {
        if let Some(shape) = row.get_mut("shape").and_then(Value::as_object_mut) {
            shape.insert("section".into(), section);
        }
    }
    // The option only admits a profile of several faces, so with one face it changes nothing.
    if several_allowed {
        let section = row.pointer("/shape/section");
        let one = section.and_then(kind) == Some("generated")
            || section
                .and_then(|section| section.pointer("/value/value"))
                .is_some_and(|profile| _sketches.one_face(profile));
        if !one {
            return Err("its profile is not proved to be a single face, and a sweep of several faces (AllowMultiFace) is not supported yet".into());
        }
    }
    let mut dependencies = super::sweep::dependencies(&row, feature, plan, _sketches)?;
    // Normalizing a generated edge pick to its resolved historical edge must
    // not discard the sketch producer explicitly named by the source pick.
    for pick in operation
        .pointer("/path/picks/value")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        if pick.pointer("/target/kind").and_then(Value::as_str) != Some("entity")
            || pick.pointer("/target/value/kind").and_then(Value::as_str) != Some("generated")
            || pick
                .pointer("/target/value/value/kind")
                .and_then(Value::as_str)
                != Some("edge")
        {
            continue;
        }
        let Some(owner) = pick
            .pointer("/target/value/value/feature")
            .and_then(Value::as_str)
        else {
            continue;
        };
        if plan
            .positions
            .get(owner)
            .zip(plan.positions.get(feature))
            .is_none_or(|(producer, consumer)| producer >= consumer)
        {
            return Err("its input edge producer is not available at input".into());
        }
        if let Some(sketch) = plan
            .features
            .get(owner)
            .filter(|feature| {
                feature
                    .pointer("/definition/operation/kind")
                    .and_then(Value::as_str)
                    == Some("sketch")
            })
            .and_then(|feature| feature.pointer("/definition/operation/value"))
            .and_then(Value::as_str)
        {
            _sketches.build(sketch)?;
            dependencies.push(owner.to_owned());
        }
    }
    dependencies.sort();
    dependencies.dedup();
    held_sections(
        operation,
        &entities,
        &["section", "path"],
        "its sweep holds a sketch that neither its section nor its path names",
    )?;
    if let Some(fields) = row.as_object_mut() {
        let names = creo_option_names(operation);
        if !names.is_empty() {
            fields.insert("native_option_names".into(), json!(names));
        }
        if unstated_body {
            fields.insert("unstated_body".into(), json!(true));
        }
    }
    Ok((
        json!({"kind":"sweep","value":row.get("kind").map_or_else(|| row.clone(), |_| { let mut r = row.clone(); if let Some(o) = r.as_object_mut() { o.remove("kind"); } r })}),
        dependencies,
    ))
}
/// A target list the sweep's own reader does not take, such as a native reference with a resolved
/// body, resolves in the sweep's input state instead. Lists that reader takes stay as they are,
/// and so do those of a sheet, whose row has no Boolean to scope.
fn scoped(operation: &Value, feature: &str, plan: &Plan) -> Result<(Value, Option<Value>), String> {
    let output = operation.get("output").unwrap_or(&Value::Null);
    let unread = output
        .pointer("/boolean/targets")
        .is_some_and(|list| targets(list).is_err());
    let stored = plan
        .input_topologies
        .iter()
        .any(|state| super::implicit_input_of(state, feature));
    if unread && stored && output.get("body").and_then(kind) == Some("solid") {
        match boolean_scope::named(output, feature, plan) {
            Ok(Some((_, targets))) => {
                return Ok((boolean_scope::unscoped_operation(operation), targets));
            }
            Ok(None) => {}
            // What the list reader refuses can still be resolved member by member, in
            // `Selections::targets`.
            Err(reason) => {
                let resolves = output.pointer("/boolean/targets").is_some_and(|list| {
                    member_targets(list, &plan.whole_inputs(feature), feature)
                        .is_some_and(|bodies| bodies.is_ok())
                });
                if !resolves {
                    return Err(reason);
                }
            }
        }
    }
    Ok((operation.clone(), None))
}

fn index(rows: &[Value]) -> Result<BTreeMap<&str, &Value>, String> {
    let mut out = BTreeMap::new();
    for row in rows {
        let id = text(row, "id").ok_or("a sweep operand has no id")?;
        if out.insert(id, row).is_some() {
            return Err("sweep operand identities are ambiguous".into());
        }
    }
    Ok(out)
}

struct Selections<'a> {
    sketches: &'a BTreeMap<&'a str, &'a Value>,
    entities: &'a BTreeMap<&'a str, &'a Value>,
    positions: &'a BTreeMap<&'a str, usize>,
    /// The construction steps that make a curve.
    curves: &'a BTreeSet<&'a str>,
    consumer: &'a str,
    /// The input states of the design's features, for a path picked among input edges.
    topologies: &'a [Value],
}

/// The most input edges one path names, and the most input states searched for it.
const MAX_EDGES: usize = 256;
const MAX_STATES: usize = 10_000;

impl Selections<'_> {
    fn targets(&self, value: &Value) -> Result<Option<Value>, String> {
        match member_targets(value, self.topologies, self.consumer) {
            Some(bodies) => Ok(Some(json!({"kind":"bodies","value":bodies?}))),
            None => targets(value),
        }
    }

    /// A path of whole named edges of the sweep's own input state, as the history row states
    /// it: the state and the edges, resolved against nothing else.
    fn input_edges(&self, picks: &[Value]) -> Result<Value, String> {
        if picks.len() > MAX_EDGES {
            return Err("its path names more input edges than are projected".to_owned());
        }
        let mut inputs = self
            .topologies
            .iter()
            .filter(|state| super::implicit_input_of(state, self.consumer));
        let state = inputs.next();
        if let Some(state) = state.filter(|_| inputs.next().is_none()) {
            let resolved: Option<Vec<_>> = picks
                .iter()
                .map(|pick| super::native_picks::resolve_members(pick, state, Some("edge"), true))
                .collect();
            if let Some(resolved) = resolved {
                let edges: Vec<_> = resolved
                    .into_iter()
                    .flatten()
                    .map(|entity| payload(&entity).clone())
                    .collect();
                if edges.len() <= MAX_EDGES {
                    return Ok(json!({"kind":"historical_edges","value":{
                        "state":state.get("id").ok_or("its input topology has no id")?,"edges":edges,"native":"design input edges"}}));
                }
                return Err("its path names more input edges than are projected".into());
            }
        }
        let mut edges = Vec::new();
        for pick in picks {
            let target = pick.get("target").unwrap_or(&Value::Null);
            let edge = if kind(target) == Some("edge")
                && pick.as_object().is_some_and(|p| p.len() == 1)
            {
                payload(target)
                    .as_str()
                    .ok_or("its input edge name is missing")?
            } else if (kind(target) == Some("native")
                || (kind(target) == Some("entity")
                    && target.pointer("/value/kind").and_then(Value::as_str) == Some("generated")
                    && target.pointer("/value/value/kind").and_then(Value::as_str) == Some("edge")))
                && pick.as_object().is_some_and(|p| {
                    p.keys()
                        .all(|key| matches!(key.as_str(), "target" | "resolved" | "native"))
                        && (p.get("native").is_none()
                            || (kind(target) == Some("native")
                                && super::json::native_pick_text(pick).is_some()))
                })
            {
                let resolved = pick
                    .get("resolved")
                    .and_then(Value::as_array)
                    .filter(|rows| rows.len() == 1)
                    .and_then(|rows| rows.first())
                    .ok_or("its input edge is not uniquely resolved")?;
                if kind(resolved) != Some("edge") {
                    return Err("its input edge is not resolved to an edge".to_owned());
                }
                payload(resolved)
                    .as_str()
                    .ok_or("its input edge name is missing")?
            } else {
                return Err("its path is not whole named edges of the input state".to_owned());
            };
            edges.push(edge);
        }
        if self.topologies.len() > MAX_STATES {
            return Err("its input topology exceeds the resolution limit".to_owned());
        }
        let mut states = self
            .topologies
            .iter()
            .filter(|state| super::implicit_input_of(state, self.consumer));
        let state = states
            .next()
            .ok_or("its resolved historical input topology is missing")?;
        if states.next().is_some() {
            return Err("its historical input topology is ambiguous".to_owned());
        }
        let members = state
            .get("edges")
            .and_then(Value::as_array)
            .ok_or("its input edges are missing")?;
        if !edges
            .iter()
            .all(|edge| members.iter().any(|member| member.as_str() == Some(edge)))
        {
            return Err("its selected edges are not in its historical input topology".to_owned());
        }
        Ok(json!({"kind":"historical_edges","value":{
            "state":state.get("id").ok_or("its input topology has no id")?,
            "edges":edges,"native":"design input edges"}}))
    }

    /// A path of edges within the step `owner`: of an earlier construction curve, stated by
    /// the edges' own geometry.
    fn wire_edges(&self, selection: &Value, owner: &str, what: &str) -> Result<Value, String> {
        if what != "path" {
            return Err(format!(
                "its {what} is edges within a feature, which is not mapped yet"
            ));
        }
        let earlier = self
            .positions
            .get(owner)
            .zip(self.positions.get(self.consumer))
            .is_some_and(|(producer, consumer)| producer < consumer);
        if !earlier || !self.curves.contains(owner) {
            return Err(
                "its path is edges within a feature that is not an earlier construction curve"
                    .to_owned(),
            );
        }
        super::wire_path::edges(selection)
    }

    fn read(&self, selection: &Value, what: &str) -> Result<Value, String> {
        if selection.pointer("/at/kind").and_then(Value::as_str) != Some("input")
            || selection.get("native").is_some()
        {
            return Err(format!("its {what} has no resolved input selection"));
        }
        let picks = selection
            .get("picks")
            .ok_or_else(|| format!("its {what} is not resolved"))?;
        let picks = match kind(picks) {
            Some("named") => payload(picks).as_array(),
            _ => None,
        }
        .filter(|p| !p.is_empty())
        .ok_or_else(|| format!("its {what} is not resolved"))?;
        if let Some(owner) = super::wire_path::owner(selection) {
            return self.wire_edges(selection, owner, what);
        }
        if picks.iter().any(|pick| {
            pick.pointer("/resolved/0/kind").and_then(Value::as_str) == Some("edge")
                || pick.get("target").and_then(kind) == Some("edge")
                || pick
                    .pointer("/target/value/value/kind")
                    .and_then(Value::as_str)
                    == Some("edge")
        }) {
            return self.input_edges(picks);
        }
        if picks
            .iter()
            .any(|pick| pick.get("target").and_then(kind) == Some("native"))
        {
            return Err(format!("its {what} uses native selection records, which are not supported yet; select resolved sketch curves"));
        }
        let mut sketch_id = None;
        let mut curves = Vec::new();
        // The sketch of each picked curve, for a path that joins the curves of several.
        let mut owners = Vec::new();
        let mut several = false;
        let mut spatial = false;
        let mut any_spatial = false;
        for pick in picks {
            if !super::pick::states_only(pick, super::pick::WITH_RESOLVED) {
                return Err(format!(
                    "its {what} occurrence or orientation is not supported yet"
                ));
            }
            let target = pick
                .get("target")
                .ok_or_else(|| format!("its {what} is not resolved"))?;
            if what == "path" && kind(target) == Some("native") {
                return Err("a path given by a native reference is not mapped yet".into());
            }
            let id = payload(target)
                .as_str()
                .ok_or_else(|| format!("its {what} target is missing"))?;
            let sketch = match kind(target) {
                Some("sketch") if picks.len() == 1 => id,
                Some("sketch_entity" | "spatial_sketch_entity") => {
                    spatial = kind(target) == Some("spatial_sketch_entity");
                    any_spatial |= spatial;
                    let entity = self
                        .entities
                        .get(id)
                        .ok_or_else(|| format!("its {what} curve is missing"))?;
                    let sketch = text(entity, "sketch").ok_or("a sweep curve has no sketch")?;
                    curves.push(id);
                    owners.push(sketch);
                    sketch
                }
                _ => return Err(format!("its {what} selection is not supported yet")),
            };
            several |= sketch_id.is_some_and(|s| s != sketch);
            sketch_id = Some(sketch);
        }
        let id = sketch_id.ok_or_else(|| format!("its {what} is not resolved"))?;
        if several {
            // Only a sweep's path holds a sketch per curve in SolidCraft, and the writer proves
            // the chain from planar sketch geometry.
            if what != "path" {
                return Err(format!(
                    "its {what} spans several sketches, which is not mapped yet"
                ));
            }
            if any_spatial || owners.len() != picks.len() {
                return Err(
                    "its path spans several sketches and is not made of planar sketch curves alone, which is not mapped yet"
                        .into(),
                );
            }
            for sketch in &owners {
                self.available(sketch, what)?;
            }
            let entries: Vec<Value> = owners
                .iter()
                .zip(&curves)
                .map(|(sketch, curve)| json!({"sketch":sketch,"curve":curve}))
                .collect();
            return Ok(json!({"kind":"sketch_chain","value":entries}));
        }
        self.available(id, what)?;
        if curves.is_empty() {
            return Ok(json!({"kind":"sketch","value":id}));
        }
        Ok(
            json!({"kind":if spatial {"spatial_sketch_curves"} else {"sketch_curves"},
            "value":{"sketch":id,"curves":curves}}),
        )
    }

    /// Refuses a sketch that the sweep cannot see at its input.
    fn available(&self, id: &str, what: &str) -> Result<(), String> {
        let sketch = self
            .sketches
            .get(id)
            .ok_or_else(|| format!("its {what} sketch is missing"))?;
        let owner = text(sketch, "owner").ok_or("a sweep sketch has no owner")?;
        let producer = self
            .positions
            .get(owner)
            .ok_or("a sweep sketch owner is outside the scope")?;
        let consumer = self
            .positions
            .get(self.consumer)
            .ok_or("a sweep is outside the scope")?;
        if producer >= consumer {
            return Err(format!("its {what} sketch is not available at input"));
        }
        Ok(())
    }
}

/// A section stated by size: a circle and its diameter. The other shapes are named.
fn generated_section(operation: &Value, binder: &Binder<'_>) -> Result<Value, String> {
    let shape = operation
        .pointer("/section/shape")
        .ok_or("its sweep section is not resolved")?;
    match kind(shape) {
        Some("circle") => {}
        Some("square") => {
            return Err("sweeps with generated square sections are not mapped yet".into())
        }
        Some("triangle") => {
            return Err("sweeps with generated triangular sections are not mapped yet".into())
        }
        _ => return Err("its sweep section is not supported yet".into()),
    }
    if payload(shape).get("inner_diameter").is_some() {
        return Err("sweeps with hollow circular sections are not mapped yet".into());
    }
    let diameter = payload(shape)
        .get("diameter")
        .ok_or("the diameter of its circular section is not stated")?;
    Ok(json!({"kind":"generated","value":{"kind":"circle","diameter":binder.number(diameter)?}}))
}

/// Why a sweep stops when the Onshape reader's note names a setting it did not read that shapes
/// the solid. The typed sweep has no field for it, so it would be rebuilt without it.
pub(crate) fn unread_control(detail: &str, feature: &Value) -> Option<&'static str> {
    let operation = feature.pointer("/definition/operation")?;
    if kind(operation) != Some("sweep") {
        return None;
    }
    let parameter = detail.strip_prefix("parameter ")?.split(' ').next()?;
    match parameter {
        "hasTwist" => Some("it twists its profile along the path, which is not supported yet"),
        "extendToFullPath" => Some("it extends along the full path, which is not supported yet"),
        "trimEnds" => Some("it trims its ends, which is not supported yet"),
        // A profile that keeps one orientation already states this.
        "keepProfileOrientation"
            if operation
                .pointer("/value/controls/orientation/kind")
                .and_then(Value::as_str)
                != Some("fixed") =>
        {
            Some("it keeps its profile's orientation in a form that is not supported yet")
        }
        _ => None,
    }
}

/// Refuses every stated source option that would change the sweep. Returns whether
/// `AllowMultiFace` is stated, which the caller settles against the profile.
fn native_options(op: &Value) -> Result<bool, String> {
    let mut several_allowed = false;
    for arena in ["native_options", "source_settings"] {
        let options = op
            .get(arena)
            .and_then(Value::as_object)
            .ok_or("its sweep options are unreadable")?;
        for (key, option) in options {
            if arena == "source_settings" && super::json::records_dependencies(key) {
                continue;
            }
            if creo_record(arena, key, option) {
                continue;
            }
            let value = option
                .get("value")
                .and_then(super::json::literal)
                .ok_or_else(|| format!("its sweep option {key} is not resolved"))?;
            let refusal = match key.as_str() {
                "dutchman:path_tangent" if value == &json!(false) => None,
                "dutchman:path_tangent" => Some("sweeps that extend the path through tangent-connected edges are not mapped yet"),
                "dutchman:linearize" if value == &json!(false) => None,
                "dutchman:linearize" => Some("sweeps that simplify linear edges and planar faces are not mapped yet"),
                "dutchman:extra_sections" if value == &json!(false) => None,
                "dutchman:extra_sections" => Some("sweeps through several sections are not mapped yet"),
                "dutchman:transformation" => match value.as_str() {
                    Some("constant") => None,
                    Some("linear") => Some("sweeps with linear section interpolation are not mapped yet"),
                    Some("multi_section") => Some("sweeps with multiple section interpolation are not mapped yet"),
                    Some("s_shape") => Some("sweeps with S-shaped section interpolation are not mapped yet"),
                    Some("interpolation") => Some("sweeps with native smooth section interpolation are not mapped yet"),
                    _ => return Err("its sweep section interpolation is not supported yet".into()),
                },
                "fcstd:AllowMultiFace" if value.is_boolean() => {
                    several_allowed = true;
                    None
                }
                _ => return Err(format!("its sweep option {key} is not supported yet")),
            };
            if let Some(reason) = refusal {
                return Err(reason.into());
            }
        }
    }
    Ok(several_allowed)
}

/// Whether an option of a Creo feature records the rows it was read from and states no
/// operand: record classes, parent features, the generated entities, the sketches the feature
/// holds (checked by [`held_sections`]), and the stored recipe name.
pub(super) fn creo_record(arena: &str, key: &str, option: &Value) -> bool {
    match arena {
        "native_options" => matches!(
            key,
            "creo:schema_class"
                | "creo:row_classes"
                | "creo:parents"
                | "creo:parent_feature_ids"
                | "creo:generated_entities"
                | "creo:section"
        ),
        "source_settings" => {
            key == "creo:recipe"
                && kind(option) == Some("text")
                && option
                    .get("value")
                    .and_then(super::json::literal)
                    .is_some_and(Value::is_string)
        }
        _ => false,
    }
}

/// The keys [`creo_record`] accepts on `operation`, which the sweep is written without.
fn creo_option_names(operation: &Value) -> Vec<&str> {
    ["native_options", "source_settings"]
        .into_iter()
        .filter_map(|arena| Some((arena, operation.get(arena)?.as_object()?)))
        .flat_map(|(arena, options)| {
            options
                .iter()
                .filter(move |(key, option)| creo_record(arena, key, option))
                .map(|(key, _)| key.as_str())
        })
        .collect()
}

/// Refuses a Creo sweep or loft that holds a sketch which none of its `operands` names,
/// since that sketch may be a further section.
pub(super) fn held_sections(
    operation: &Value,
    entities: &BTreeMap<&str, &Value>,
    operands: &[&str],
    refusal: &str,
) -> Result<(), String> {
    let Some(held) = operation.pointer("/native_options/creo:section") else {
        return Ok(());
    };
    let mut names = Vec::new();
    for operand in operands {
        if let Some(value) = operation.get(operand) {
            crate::assembly::strings(value, &mut names);
        }
    }
    let named: BTreeSet<&str> = names
        .into_iter()
        .flat_map(|name| {
            let sketch = entities.get(name).and_then(|row| text(row, "sketch"));
            [Some(name), sketch]
        })
        .flatten()
        .collect();
    let all_named = held
        .pointer("/value/picks/value")
        .and_then(Value::as_array)
        .is_some_and(|picks| {
            picks.iter().all(|pick| {
                pick.pointer("/target/kind").and_then(Value::as_str) == Some("sketch")
                    && pick
                        .pointer("/target/value")
                        .and_then(Value::as_str)
                        .is_some_and(|sketch| named.contains(sketch))
            })
        });
    if all_named {
        Ok(())
    } else {
        Err(refusal.into())
    }
}

/// States a solid for a sweep or loft whose source states no body form, when every body the
/// source saved is a solid. The writer then keeps the history only if the rebuilt geometry
/// matches. Returns whether it did.
pub(super) fn settle_unstated_body(operation: &mut Value, plan: &Plan) -> bool {
    plan.saved_solids_only && state_solid(operation)
}

/// Writes a solid body form where the output states none.
fn state_solid(operation: &mut Value) -> bool {
    let Some(output) = operation.get_mut("output").and_then(Value::as_object_mut) else {
        return false;
    };
    if output.get("body").is_some_and(|body| !body.is_null()) {
        return false;
    }
    output.insert("body".into(), json!({"kind": "solid"}));
    true
}

/// Project explicit, unoriented bodies at the feature input. "All" omits the
/// list because an unscoped SolidCraft sweep acts on every body at that step.
/// The bodies of a target list with native or entity picks, each resolved member by member in
/// the consumer's one input state. `None` when that reading does not apply.
fn member_targets(
    value: &Value,
    topologies: &[Value],
    consumer: &str,
) -> Option<Result<Vec<String>, String>> {
    let picks = value.pointer("/picks/value").and_then(Value::as_array)?;
    if value.pointer("/at/kind").and_then(Value::as_str) != Some("input")
        || !picks
            .iter()
            .any(|pick| matches!(pick.get("target").and_then(kind), Some("native" | "entity")))
    {
        return None;
    }
    let mut states = topologies
        .iter()
        .filter(|state| super::implicit_input_of(state, consumer));
    let state = states.next()?;
    if states.next().is_some() {
        return None;
    }
    let mut bodies = Vec::new();
    for pick in picks {
        for entity in super::native_picks::resolve_members(pick, state, Some("body"), true)? {
            let Some(id) = payload(&entity).as_str() else {
                return Some(Err(
                    "its sweep target body identity is not readable".to_owned()
                ));
            };
            if !bodies.iter().any(|body| body == id) {
                bodies.push(id.to_owned());
            }
        }
    }
    Some(Ok(bodies))
}

fn targets(value: &Value) -> Result<Option<Value>, String> {
    let refusal = "its sweep target form is not supported yet";
    if kind(value) == Some("all") {
        return Ok(None);
    }
    if kind(value) != Some("selected") {
        return Err(refusal.into());
    }
    match value.pointer("/at/kind").and_then(Value::as_str) {
        Some("input") => {}
        Some("pinned") => {
            return Err("its sweep targets at a pinned position are not supported yet".into());
        }
        Some("current") => {
            return Err("its sweep targets at the current state are not supported yet".into());
        }
        Some("native") => {
            return Err("its sweep targets at a native state are not supported yet".into());
        }
        _ => return Err("its sweep target state is not resolved".into()),
    }
    if value.get("native").is_some() {
        return Err(
            "its sweep targets with a native selection record are not supported yet".into(),
        );
    }
    match value.get("picks").and_then(kind) {
        Some("named") => {}
        Some("unread") => return Err("its sweep target members are not read yet".into()),
        Some("rule") => return Err("its sweep target selection rule is not supported yet".into()),
        _ => return Err("its sweep target members are not resolved".into()),
    }
    let picks = value
        .get("picks")
        .filter(|p| kind(p) == Some("named"))
        .and_then(|p| payload(p).as_array())
        .filter(|p| !p.is_empty())
        .ok_or("its sweep target body list is empty or unreadable")?;
    let mut bodies = Vec::new();
    let mut seen = BTreeSet::new();
    for pick in picks {
        if pick.as_object().is_none_or(|p| {
            p.keys()
                .any(|key| !matches!(key.as_str(), "target" | "resolved"))
        }) {
            return Err("its sweep target pick qualifiers are not supported yet".into());
        }
        let target = pick
            .get("target")
            .ok_or("its sweep target pick is not an explicit body")?;
        let id = if super::body::topology_target(target, "body") {
            let resolved = pick
                .get("resolved")
                .and_then(Value::as_array)
                .filter(|rows| rows.len() == 1)
                .and_then(|rows| rows.first())
                .filter(|row| kind(row) == Some("body"))
                .ok_or("its sweep target body identity is not readable")?;
            payload(resolved).as_str()
        } else if kind(target) == Some("body") {
            // Retain the legacy projection form for existing callers.
            if pick.get("resolved").is_some() {
                return Err("its sweep target pick qualifiers are not supported yet".into());
            }
            payload(target).as_str()
        } else {
            return Err("its sweep target pick is not an explicit body".into());
        }
        .filter(|id| !id.is_empty())
        .ok_or("its sweep target body identity is not readable")?;
        if seen.insert(id) {
            bodies.push(id);
        }
    }
    Ok(Some(json!({"kind":"bodies","value":bodies})))
}

fn normalize(
    op: &Value,
    selections: &Selections<'_>,
    binder: &Binder<'_>,
) -> Result<Value, String> {
    let section = op
        .get("section")
        .ok_or("its sweep section is not resolved")?;
    let section = match kind(section) {
        Some("profile") => {
            let profile = selections.read(section, "section").map_err(|reason| {
                if reason.contains("is not resolved") {
                    "its sweep section is not resolved".to_owned()
                } else {
                    reason
                }
            })?;
            json!({"kind":"profile","value":{"kind":"planar","value":profile}})
        }
        Some("generated") => json!({"kind":"generated"}),
        _ => return Err("its sweep section is not resolved".into()),
    };
    let output = op.get("output").ok_or("its swept shape is not resolved")?;
    let shape = match output.get("body").and_then(kind) {
        Some("solid") => "solid",
        Some("sheet") => "surface",
        _ => return Err("its swept shape is not resolved".into()),
    };
    let boolean = output
        .get("boolean")
        .ok_or("its sweep combination is not resolved")?;
    let targets = boolean
        .get("targets")
        .map(|value| selections.targets(value))
        .transpose()?;
    let boolean = match kind(boolean) {
        Some("new_body") => "new_body",
        Some("apply") => match boolean.get("op").and_then(kind) {
            Some(k @ ("join" | "cut" | "intersect")) => k,
            _ => return Err("its sweep combination is not supported yet".into()),
        },
        _ => return Err("its sweep combination form is not supported yet".into()),
    };
    let path = selections.read(op.get("path").ok_or("it has no path")?, "path")?;
    let mut row =
        json!({"kind":"sweep","shape":{"kind":shape,"section":section,"op":boolean},"path":path});
    let fields = row
        .as_object_mut()
        .ok_or("a sweep row could not be built")?;
    if let Some(Some(targets)) = targets {
        fields.insert("targets".into(), targets);
    }
    if let Some(extent) = op.get("extent") {
        fields.insert("path_extent".into(), extent_row(extent, binder)?);
    }
    if op
        .get("placement")
        .is_some_and(|p| kind(p) != Some("in_place"))
        || op
            .get("limits")
            .and_then(Value::as_object)
            .is_none_or(|v| !v.is_empty())
    {
        return Err("sweep positioning or relimiting is not supported yet".into());
    }
    if let Some(transition) = op.get("transition") {
        let name = match kind(transition) {
            Some("carried") => "transformed",
            Some("mitre") => "right_corner",
            Some("round") => "round_corner",
            _ => return Err("its sweep corner transition is not supported yet".into()),
        };
        fields.insert("transition".into(), json!(name));
    }
    let controls = op.get("controls").ok_or("its sweep controls are missing")?;
    if let Some(orientation) = controls.get("orientation") {
        let value = match kind(orientation) {
            Some("minimum_twist") => json!({"kind":"corrected_frenet"}),
            Some("fixed") => json!({"kind":"fixed"}),
            Some("direction") => {
                let construction = payload(orientation);
                if construction
                    .get("resolved_in")
                    .and_then(Value::as_object)
                    .is_none_or(|v| !v.is_empty())
                {
                    return Err("its sweep binormal configurations are not supported yet".into());
                }
                let direction = construction
                    .get("resolved")
                    .and_then(vector)
                    .ok_or("its sweep binormal direction is not resolved")?;
                json!({"kind":"binormal","direction":xyz(direction)})
            }
            Some("curve") => json!({"kind":"auxiliary"}),
            Some("surface") => json!({"kind":"guide_surface"}),
            Some(k @ ("frenet" | "follow_path")) => json!({"kind":k}),
            _ => return Err("its sweep orientation is not supported yet".into()),
        };
        fields.insert("orientation".into(), value);
    }
    if let Some(twist) = controls.get("twist") {
        if kind(twist) != Some("angle") {
            return Err("sweep twist laws are not supported yet".into());
        }
        fields.insert("twist".into(), json!(binder.angle(payload(twist))?));
    }
    if let Some(scaling) = controls.get("scaling") {
        match kind(scaling) {
            Some("taper") => {
                fields.insert("taper".into(), json!(binder.angle(payload(scaling))?));
            }
            Some("law") if kind(payload(scaling)) == Some("linear") => {
                let law = payload(payload(scaling));
                let start = binder.plain(
                    law.get("start")
                        .ok_or("its sweep start scale is not resolved")?,
                )?;
                if start != 1.0 {
                    return Err("sweeps with a scaled start section are not supported yet".into());
                }
                let end = binder.plain(
                    law.get("end")
                        .ok_or("its sweep end scale is not resolved")?,
                )?;
                fields.insert("scale".into(), json!(end));
            }
            _ => return Err("sweep scale laws are not supported yet".into()),
        }
    }
    let guides = op
        .get("guides")
        .and_then(Value::as_array)
        .ok_or("its sweep guides are missing")?;
    if guides.len() > 1 {
        return Err("several sweep guides are not supported yet".into());
    }
    if let Some(guide) = guides.first() {
        let mut rail = json!({"path":selections.read(guide.get("path").ok_or("its guide rail is missing")?, "guide rail")?});
        if let Some(extent) = guide.get("extent") {
            if let Some(fields) = rail.as_object_mut() {
                fields.insert("extent".into(), extent_row(extent, binder)?);
            }
        }
        fields.insert("guide_rail".into(), rail);
    }
    Ok(row)
}

fn extent_row(extent: &Value, binder: &Binder<'_>) -> Result<Value, String> {
    let mut row = serde_json::Map::new();
    for (source, target) in [("along", "along_fraction"), ("against", "against_fraction")] {
        if let Some(value) = extent.get(source) {
            row.insert(target.into(), json!(binder.plain(value)?));
        }
    }
    Ok(Value::Object(row))
}

/// What a sweep states by a parameter that no SolidCraft sweep can follow. The row keeps the
/// parameter's value.
pub(super) fn fixed_dimensions(operation: &Value) -> Vec<&'static str> {
    let bound = |at: &str| {
        operation
            .pointer(at)
            .and_then(kind)
            .is_some_and(|kind| matches!(kind, "parameter" | "negated"))
    };
    let any = |places: &[&str]| places.iter().any(|at| bound(at));
    let mut fixed = Vec::new();
    if any(&["/value/extent/along", "/value/extent/against"]) {
        fixed.push("the part of its path that it covers");
    }
    if any(&["/value/controls/scaling/value"]) {
        fixed.push("its taper");
    }
    if any(&[
        "/value/controls/scaling/value/value/start",
        "/value/controls/scaling/value/value/end",
    ]) {
        fixed.push("its scale");
    }
    fixed
}

/// Name every sketch carrier read by the normalized operand and verify its rows.
pub(super) fn dependencies(
    row: &Value,
    feature: &str,
    plan: &Plan,
    sketches: &Sketches<'_>,
) -> Result<Vec<String>, String> {
    let mut refs = Vec::new();
    crate::assembly::strings(row, &mut refs);
    let mut dependencies = std::collections::BTreeSet::new();
    for id in refs {
        if let Some(carrier) = plan.sketch_features.get(id) {
            sketches.build(id)?;
            dependencies.insert(carrier.clone());
        } else if let Some(record) =
            super::json::rows(plan.design, "spatial_sketches").find(|r| text(r, "id") == Some(id))
        {
            let owner = text(record, "owner").ok_or("a spatial sketch has no owner")?;
            let producer = plan
                .positions
                .get(owner)
                .ok_or("a spatial sketch owner is outside the scope")?;
            let consumer = plan
                .positions
                .get(feature)
                .ok_or("its feature is not in the timeline")?;
            if producer >= consumer {
                return Err("its path sketch is not available at input".into());
            }
            super::spatial::project(plan.design, id)?;
            dependencies.insert(owner.to_owned());
        }
    }
    Ok(dependencies.into_iter().collect())
}

#[cfg(test)]
mod tests;

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod native_edge_regressions {
    use super::*;

    #[test]
    fn distinct_native_names_still_require_captured_input_membership() {
        let pick = |edge: &str| {
            json!({"target":{"kind":"native","value":{}},
            "native":{"codec":"test","value":{"kind":"text","value":edge}},
            "resolved":[{"kind":"edge","value":edge}]})
        };
        let selection = json!({"at":{"kind":"input"},"picks":{"kind":"named",
            "value":[pick("test:geometry:edge#1"),pick("test:geometry:edge#2")]}});
        let _: cadmpeg_ir::design::selection::OrderedSelection =
            serde_json::from_value(selection.clone()).unwrap();
        let states = vec![json!({"id":"input", "input_of":"consumer",
            "edges":["test:geometry:edge#1","test:geometry:edge#2"]})];
        let rows = BTreeMap::new();
        let positions = BTreeMap::new();
        let curves = BTreeSet::new();
        let selections = Selections {
            curves: &curves,
            sketches: &rows,
            entities: &rows,
            positions: &positions,
            consumer: "consumer",
            topologies: &states,
        };
        let result = selections.read(&selection, "path").unwrap();
        assert_eq!(
            result["value"]["edges"],
            json!(["test:geometry:edge#1", "test:geometry:edge#2"])
        );
        let mut foreign = selection.clone();
        foreign["picks"]["value"][1]["resolved"][0]["value"] = json!("test:geometry:edge#3");
        assert!(selections
            .read(&foreign, "path")
            .unwrap_err()
            .contains("not in its historical input"));
        let mut unread = selection.clone();
        unread["picks"]["value"] = json!([{"target":{"kind":"native","value":{}}}]);
        assert!(selections
            .read(&unread, "path")
            .unwrap_err()
            .contains("native selection"));
        let absent = Selections {
            curves: &curves,
            sketches: &rows,
            entities: &rows,
            positions: &positions,
            consumer: "consumer",
            topologies: &[],
        };
        assert!(absent
            .read(&selection, "path")
            .unwrap_err()
            .contains("missing"));
        let ambiguous = vec![states[0].clone(), states[0].clone()];
        let ambiguous = Selections {
            curves: &curves,
            sketches: &rows,
            entities: &rows,
            positions: &positions,
            consumer: "consumer",
            topologies: &ambiguous,
        };
        assert!(ambiguous
            .read(&selection, "path")
            .unwrap_err()
            .contains("ambiguous"));
    }
}

#[cfg(test)]
mod all_target_tests {
    use super::*;

    #[test]
    fn all_sweep_targets_use_the_unscoped_boolean() {
        assert_eq!(targets(&json!({"kind":"all"})).unwrap(), None);
    }

    #[test]
    fn unsupported_sweep_target_form_keeps_named_refusal() {
        assert_eq!(
            targets(&json!({"kind":"native"})).unwrap_err(),
            "its sweep target form is not supported yet"
        );
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod creo_record_tests {
    use super::*;

    fn text_option(value: &str) -> Value {
        json!({"kind":"text","value":{"kind":"literal","value":value}})
    }

    fn operation(held: &str) -> Value {
        let pick =
            |kind: &str, id: &str| json!({"picks":{"value":[{"target":{"kind":kind,"value":id}}]}});
        json!({"section":pick("sketch","profile"),"path":pick("sketch_entity","line"),
            "native_options":{
                "creo:generated_entities":{"kind":"list","value":[]},
                "creo:section":{"kind":"ordered_selection","value":pick("sketch",held)}},
            "source_settings":{"creo:recipe":text_option("featvarswp")}})
    }

    #[test]
    fn creo_row_records_are_accepted_and_named() {
        let op = operation("profile");
        native_options(&op).unwrap();
        assert_eq!(
            creo_option_names(&op),
            ["creo:generated_entities", "creo:section", "creo:recipe"]
        );
    }

    #[test]
    fn another_creo_option_or_recipe_form_is_refused() {
        let mut other = operation("profile");
        other["native_options"]["creo:revolution_extent"] = text_option("full_turn");
        assert!(native_options(&other)
            .unwrap_err()
            .contains("creo:revolution_extent"));
        let mut recipe = operation("profile");
        recipe["source_settings"]["creo:recipe"] =
            json!({"kind":"integer","value":{"kind":"literal","value":1}});
        assert!(native_options(&recipe).unwrap_err().contains("creo:recipe"));
    }

    #[test]
    fn a_held_sketch_must_be_the_section_or_the_path() {
        let line = json!({"id":"line","sketch":"rail"});
        let entities = BTreeMap::from([("line", &line)]);
        let check = |operation: &Value| {
            held_sections(operation, &entities, &["section", "path"], "refused")
        };
        for held in ["profile", "rail"] {
            check(&operation(held)).unwrap();
        }
        assert_eq!(check(&operation("third")).unwrap_err(), "refused");
        let mut unread = operation("profile");
        unread["native_options"]["creo:section"] = json!({"kind":"ordered_selection","value":{}});
        assert!(check(&unread).is_err());
    }

    #[test]
    fn only_an_unstated_body_form_becomes_solid() {
        let mut unstated = json!({"output":{"boolean":{"kind":"new_body"}}});
        assert!(state_solid(&mut unstated));
        assert_eq!(unstated["output"]["body"], json!({"kind":"solid"}));
        let mut sheet = json!({"output":{"body":{"kind":"sheet"}}});
        assert!(!state_solid(&mut sheet));
        assert_eq!(sheet["output"]["body"], json!({"kind":"sheet"}));
        assert!(!state_solid(&mut json!({})));
    }
}
