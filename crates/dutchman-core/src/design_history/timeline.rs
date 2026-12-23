//! The order of the history: one scope, one root timeline, nested timelines and groups flattened.
#[allow(dead_code)]
pub(crate) mod scoped;

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

use super::json::{kind, member, payload, rows, text};

/// How deep timelines nest before the projection declines.
const MAX_DEPTH: usize = 16;

/// The features of the history in order.
pub(super) struct Order {
    /// Every scope's members, scope after scope in the order the design states the scopes.
    pub members: Vec<String>,
    pub refusals: BTreeMap<String, String>,
    /// The members the source rolled back: the one the rollback names and every later one.
    pub rolled_back: BTreeSet<String>,
    /// Each scope's own history, in the order the design states the scopes.
    pub scopes: Vec<ScopeOrder>,
}

/// The history of one scope.
pub(super) struct ScopeOrder {
    /// The product definition whose design the scope is.
    pub definition: String,
    pub members: Vec<String>,
    pub rolled_back: BTreeSet<String>,
}

// Sketch owners, spreadsheets and explicit structural nodes build no body geometry. Their
// relative order beside the body timeline does not imply a modeling recipe.
pub(super) fn independent_group_feature(feature: &Value) -> bool {
    let Some(operation) = feature.pointer("/definition/operation") else {
        return false;
    };
    matches!(
        kind(operation),
        Some("sketch" | "spatial_sketch" | "spreadsheet")
    ) || (kind(operation) == Some("native")
        && text(payload(operation), "kind").and_then(|name| name.rsplit(':').next())
            == Some("tree_node"))
}

/// Whether the extra root is a `FreeCAD` body this history can build beside the first one:
/// one extrusion that starts its own body, with nothing else that builds or moves geometry.
/// No later step can then reach a body of another root.
fn builds_one_new_body(
    container: Option<&Value>,
    members: &[String],
    features: &BTreeMap<&str, &Value>,
    plane_binders: &BTreeSet<&str>,
) -> bool {
    // A body the source moves as a whole is not placed yet.
    if container.is_none_or(|row| {
        payload(row)
            .get("placement")
            .is_some_and(|placement| !placement.is_null())
    }) {
        return false;
    }
    let mut extrusions = 0_usize;
    members.iter().all(|member| {
        let Some(feature) = features.get(member.as_str()) else {
            return false;
        };
        if independent_group_feature(feature) || plane_binders.contains(member.as_str()) {
            return true;
        }
        let new_body = member.starts_with("fcstd:")
            && feature
                .pointer("/definition/operation")
                .is_some_and(|operation| {
                    kind(operation) == Some("extrude")
                        && payload(operation)
                            .pointer("/output/boolean/kind")
                            .and_then(Value::as_str)
                            == Some("new_body")
                });
        extrusions = extrusions.saturating_add(usize::from(new_body));
        new_body
    }) && extrusions == 1
}

/// The order of every scope's history. A design of several scopes, one per product
/// definition, states each component's own history; a scope with no root container has none.
pub(super) fn order(design: &Value) -> Result<Order, String> {
    let scopes: Vec<&Value> = rows(design, "scopes").collect();
    if scopes.is_empty() {
        return Err("the design states no scope".to_owned());
    }
    let configurations: Vec<&Value> = rows(design, "configurations").collect();
    let containers: BTreeMap<&str, &Value> = rows(design, "containers")
        .filter_map(|container| Some((text(payload(container), "id")?, container)))
        .collect();
    let several = scopes.len() > 1;
    let mut flat = Flat {
        sketches: rows(design, "features")
            .filter(|feature| independent_group_feature(feature))
            .filter_map(|feature| text(feature, "id").map(str::to_owned))
            .collect(),
        ..Flat::default()
    };
    let mut order = Order {
        members: Vec::new(),
        refusals: BTreeMap::new(),
        rolled_back: BTreeSet::new(),
        scopes: Vec::new(),
    };
    for scope in scopes {
        if let Some(reason) = super::configuration::overridden(&configurations, scope) {
            return Err(reason);
        }
        let definition = text(scope, "definition").unwrap_or_default().to_owned();
        let roots = scope
            .get("roots")
            .and_then(Value::as_array)
            .map_or(&[][..], Vec::as_slice);
        let first = flat.members.len();
        let mut rolled_back = BTreeSet::new();
        match roots {
            [] if several => {}
            [root] => {
                let root_id = root.as_str().ok_or("the scope's root is not an id")?;
                if let Some(start) = timeline(&containers, root_id, 0, &mut flat)? {
                    rolled_back.extend(flat.members.iter().skip(first + start).cloned());
                }
            }
            // One timeline beside root groups of sketch owners (Creo states its sections no
            // feature lists as a group beside the feature timeline). The timeline comes first;
            // a group of sketches builds nothing another sketch reads, so its place after the
            // timeline changes no result.
            [_, _, ..] => {
                let ids = roots
                    .iter()
                    .map(|root| root.as_str().ok_or("the scope's root is not an id"))
                    .collect::<Result<Vec<_>, _>>()?;
                let (groups, timelines): (Vec<&str>, Vec<&str>) = ids
                    .into_iter()
                    .partition(|id| is_group(containers.get(id).copied()));
                let features: BTreeMap<&str, &Value> = rows(design, "features")
                    .filter_map(|feature| Some((text(feature, "id")?, feature)))
                    .collect();
                // A stored copy of a datum plane carries no solid state. Let its normal
                // projection and the mapper validate the plane and its sketch consumers.
                let plane_features = features
                    .iter()
                    .map(|(id, row)| ((*id).to_owned(), *row))
                    .collect();
                let plane_binders: BTreeSet<&str> = features
                    .iter()
                    .filter_map(|(id, row)| {
                        let operation = row.pointer("/definition/operation")?;
                        (kind(operation) == Some("stored")
                            && ["bodies", "tessellations"].iter().all(|key| {
                                payload(operation)
                                    .get(key)
                                    .and_then(Value::as_array)
                                    .is_some_and(Vec::is_empty)
                            })
                            && super::shape_binder::project(
                                payload(operation),
                                id,
                                &plane_features,
                            )
                            .is_some())
                        .then_some(*id)
                    })
                    .collect();
                let mut modelling = Vec::new();
                for id in &timelines {
                    if !side_root(&containers, &features, id, 0, &mut BTreeSet::new())? {
                        modelling.push(*id);
                    }
                }
                let only = match modelling.as_slice() {
                    [only] => *only,
                    [] => *timelines.first().ok_or_else(|| {
                        format!(
                            "the scope has {} root containers and only one timeline is projected",
                            roots.len()
                        )
                    })?,
                    [only, ..] => *only,
                };
                if let Some(start) = timeline(&containers, only, 0, &mut flat)? {
                    rolled_back.extend(flat.members.iter().skip(first + start).cloned());
                }
                let mut root_members = vec![flat.members.get(first..).unwrap_or_default().to_vec()];
                for id in timelines.into_iter().filter(|id| *id != only) {
                    let start = flat.members.len();
                    if timeline(&containers, id, 0, &mut flat)?.is_some() {
                        return Err(format!("the side root {id} is rolled back"));
                    }
                    let members = flat.members.get(start..).unwrap_or_default().to_vec();
                    if modelling.contains(&id) {
                        let replayed = builds_one_new_body(
                            containers.get(id).copied(),
                            &members,
                            &features,
                            &plane_binders,
                        );
                        for member in members.iter().filter(|_| !replayed) {
                            if features.get(member.as_str()).is_some_and(|feature| {
                                independent_group_feature(feature)
                                    || plane_binders.contains(member.as_str())
                            }) {
                                continue;
                            }
                            flat.refusals.insert(member.clone(), format!(
                                "the independent root {id} is kept as imported geometry; multiple modeling timelines are not supported yet"
                            ));
                        }
                        root_members.push(members);
                    }
                }
                // Root listing order is not a modeling order. No recipe may read a
                // feature, owned sketch, or named body produced by another root.
                for (index, members) in root_members.iter().enumerate() {
                    let mut identities: BTreeSet<String> = members.iter().cloned().collect();
                    for sketch in rows(design, "sketches") {
                        if text(sketch, "owner").is_some_and(|id| identities.contains(id)) {
                            if let Some(id) = text(sketch, "id") {
                                identities.insert(id.to_owned());
                            }
                        }
                    }
                    collect_named_identities(
                        design.get("names").unwrap_or(&Value::Null),
                        members,
                        &mut identities,
                    );
                    for other in root_members
                        .iter()
                        .enumerate()
                        .filter(|(n, _)| *n != index)
                        .map(|(_, m)| m)
                    {
                        for id in other {
                            if features.get(id.as_str()).is_some_and(|feature| {
                                // A base feature comes over as the shape stored for it, so it
                                // reads nothing of the Body it copies.
                                if super::base_copy::is_base_copy(feature) {
                                    return false;
                                }
                                // Datums and unsupported native recipes in an imported
                                // secondary root cannot change the primary recipe.
                                if feature
                                        .pointer("/definition/operation/kind")
                                        .and_then(Value::as_str)
                                        .is_some_and(|kind| matches!(kind, "datum" | "native"))
                                    || feature.pointer("/definition/operation/value/origin/kind").and_then(Value::as_str) == Some("linked")
                                {
                                    if index != 0 && !plane_binders.contains(id.as_str()) && ["definition", "inputs", "placement", "driven_by"].iter().any(|key| {
                                        feature.get(key).is_some_and(|value| references(value, &identities))
                                    }) {
                                        flat.refusals.insert(id.clone(),
                                            "a datum, native recipe, or linked copy reads another root; cross-root modeling order is not supported yet".into());
                                    }
                                    return false;
                                }
                                ["definition", "inputs", "placement", "driven_by"]
                                    .iter()
                                    .any(|key| {
                                        feature
                                            .get(key)
                                            .is_some_and(|value| references(value, &identities))
                                    })
                            }) {
                                flat.refusals.insert(id.clone(), format!("the extra root consumes another root's result at {id}; cross-root modeling order is not supported yet"));
                            }
                        }
                    }
                }
                for id in groups {
                    group(&containers, id, &mut flat)?;
                }
            }
            _ => {
                return Err(format!(
                    "the scope has {} root containers and only one timeline is projected",
                    roots.len()
                ));
            }
        }
        order.rolled_back.extend(rolled_back.iter().cloned());
        order.scopes.push(ScopeOrder {
            definition,
            members: flat.members.get(first..).unwrap_or_default().to_vec(),
            rolled_back,
        });
    }
    order.members = flat.members;
    order.refusals = flat.refusals;
    Ok(order)
}

// Names are structured IR data, never native bytes. An entry naming a producer
// associates its entity identities with that producer for dependency checks.
pub(super) fn collect_named_identities(
    value: &Value,
    members: &[String],
    out: &mut BTreeSet<String>,
) {
    match value {
        Value::Array(values) => {
            let producers = members.iter().cloned().collect();
            for entry in values {
                if references(entry, &producers) {
                    collect_strings(entry, out);
                }
            }
        }
        Value::Object(values) => {
            for entry in values.values() {
                collect_named_identities(entry, members, out);
            }
        }
        _ => {}
    }
}

fn collect_strings(value: &Value, out: &mut BTreeSet<String>) {
    match value {
        Value::String(id) if id.contains('#') => {
            out.insert(id.clone());
        }
        Value::Array(values) => {
            for value in values {
                collect_strings(value, out);
            }
        }
        Value::Object(values) => {
            for value in values.values() {
                collect_strings(value, out);
            }
        }
        _ => {}
    }
}

fn references(value: &Value, ids: &BTreeSet<String>) -> bool {
    match value {
        Value::String(id) => ids.contains(id),
        Value::Array(values) => values.iter().any(|value| references(value, ids)),
        Value::Object(values) => values.values().any(|value| references(value, ids)),
        _ => false,
    }
}

/// Prove that a second ordered root cannot change the folded model. Unknown operations
/// remain modeling candidates; display names never establish that a root is harmless.
fn side_root(
    containers: &BTreeMap<&str, &Value>,
    features: &BTreeMap<&str, &Value>,
    id: &str,
    depth: usize,
    seen: &mut BTreeSet<String>,
) -> Result<bool, String> {
    if depth > MAX_DEPTH || !seen.insert(id.to_owned()) {
        return Err(format!(
            "the side root container {id} is repeated, cyclic, or nested too deeply"
        ));
    }
    let container = containers
        .get(id)
        .ok_or_else(|| format!("the container {id} is not stated"))?;
    let mut independent = true;
    for entry in rows(payload(container), "members") {
        let (what, target) =
            member(entry).ok_or_else(|| format!("a member of {id} is malformed"))?;
        independent &= match what {
            "container" => side_root(containers, features, target, depth + 1, seen)?,
            "feature" => features.get(target).is_some_and(|feature| {
                let operation = feature.pointer("/definition/operation");
                independent_group_feature(feature)
                    || operation.is_some_and(|operation| {
                        kind(operation) == Some("datum")
                            || (kind(operation) == Some("sheet_metal")
                                && kind(payload(operation).get("kind").unwrap_or(&Value::Null))
                                    == Some("flat_pattern"))
                    })
            }),
            _ => false,
        };
    }
    Ok(independent)
}

#[derive(Default)]
struct Flat {
    refusals: BTreeMap<String, String>,
    members: Vec<String>,
    /// Independent sketch owners and structural nodes a group may hold.
    sketches: BTreeSet<String>,
    seen: BTreeSet<String>,
    containers: BTreeSet<String>,
}

/// Whether a container is a group: an unordered container of independent members, each with
/// its own result. The Fusion decoder holds the owners of sketches that no timeline item
/// places in one, as the first member of the timeline.
fn is_group(container: Option<&Value>) -> bool {
    container.is_some_and(|container| {
        kind(container) == Some("unordered") && text(payload(container), "kind") == Some("group")
    })
}

/// Flattens a group inside a timeline: its features take its place in the history, in the
/// order the wire form lists them (id order, as a group states no order). Only a group of
/// sketch owners is projected: a sketch builds nothing another sketch reads, so their order
/// changes no result. A group of other features could depend on an order it does not state.
fn group(containers: &BTreeMap<&str, &Value>, id: &str, flat: &mut Flat) -> Result<(), String> {
    if !flat.containers.insert(id.to_owned()) {
        return Err(format!("the group {id} is repeated"));
    }
    let members = containers
        .get(id)
        .map(|container| payload(container))
        .and_then(|body| body.get("members"))
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice);
    // Refuse the whole unordered group at its boundary, not the ordered prefix.
    // Even independent members cannot be replayed ahead of an unknown group member.
    let unsupported = members.iter().any(|entry| {
        member(entry)
            .is_some_and(|(what, target)| what == "feature" && !flat.sketches.contains(target))
    });
    for entry in members {
        let (what, target) =
            member(entry).ok_or_else(|| format!("a member of {id} is malformed"))?;
        if what != "feature" {
            return Err(format!(
                "a member of the group {id} is a {what}, and only features in a group are projected"
            ));
        }
        if unsupported {
            flat.refusals.insert(target.to_owned(),
                "its unordered group contains dependent features; their modeling order is not supported yet".to_owned());
        }
        if !flat.seen.insert(target.to_owned()) {
            return Err(format!("the feature {target} appears twice in the history"));
        }
        flat.members.push(target.to_owned());
    }
    Ok(())
}

/// Flattens a timeline. The result is the position the root's rollback names, when it names
/// one.
fn timeline(
    containers: &BTreeMap<&str, &Value>,
    id: &str,
    depth: usize,
    flat: &mut Flat,
) -> Result<Option<usize>, String> {
    if depth > MAX_DEPTH {
        return Err("the timelines nest too deeply".to_owned());
    }
    if !flat.containers.insert(id.to_owned()) {
        return Err(format!("the timeline {id} is repeated or cyclic"));
    }
    let container = containers
        .get(id)
        .ok_or_else(|| format!("the container {id} is not stated"))?;
    let body = payload(container);
    // A source that states no order among its features (Fusion's sketch-only designs keep their
    // sketches in a group) is read in the order the group lists them. Only a root group is: a
    // group nested in a timeline would put its members at an order the source does not state.
    if depth == 0 && kind(container) == Some("unordered") && text(body, "kind") == Some("group") {
        for entry in body
            .get("members")
            .and_then(Value::as_array)
            .map_or(&[][..], Vec::as_slice)
        {
            match member(entry) {
                Some(("feature", target)) => {
                    if !flat.seen.insert(target.to_owned()) {
                        return Err(format!("the feature {target} appears twice in the history"));
                    }
                    flat.members.push(target.to_owned());
                }
                _ => return Err(format!("a member of the group {id} is not a feature")),
            }
        }
        return Ok(None);
    }
    // A body container (a FreeCAD PartDesign body) is an ordered history like a timeline whose
    // solid features all build one body.
    if kind(container) != Some("ordered")
        || !matches!(text(body, "kind"), Some("timeline" | "body"))
    {
        return Err(format!(
            "the container {id} is not a timeline or a body, and only those are projected"
        ));
    }
    let members = body
        .get("members")
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice);
    let mut local = BTreeMap::new();
    for entry in members {
        let (what, target) =
            member(entry).ok_or_else(|| format!("a member of {id} is malformed"))?;
        let position = flat.members.len();
        local.insert((what.to_owned(), target.to_owned()), position);
        match what {
            "feature" => {
                if !flat.seen.insert(target.to_owned()) {
                    return Err(format!("the feature {target} appears twice in the history"));
                }
                flat.members.push(target.to_owned());
            }
            "container" if is_group(containers.get(target).copied()) => {
                group(containers, target, flat)?;
            }
            "container" => {
                if timeline(containers, target, depth + 1, flat)?.is_some() {
                    return Err(format!("the nested timeline {target} is rolled back"));
                }
            }
            other => return Err(format!("a member of {id} is a {other}")),
        }
    }
    let Some(rollback) = body.get("rollback") else {
        return Ok(None);
    };
    match kind(rollback) {
        Some("end") => Ok(None),
        Some("before") => {
            let (what, target) = member(payload(rollback)).ok_or("the rollback names no member")?;
            let at = local
                .get(&(what.to_owned(), target.to_owned()))
                .copied()
                .ok_or("the rollback names a member that is not in the timeline")?;
            if depth > 0 {
                Err("a nested timeline is rolled back".to_owned())
            } else {
                Ok(Some(at))
            }
        }
        _ => Err(format!("the rollback of {id} is malformed")),
    }
}
