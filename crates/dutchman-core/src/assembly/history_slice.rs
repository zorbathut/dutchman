//! The design-layer history a component's slice keeps.
//!
//! A slice keeps the design records of the rows it keeps, by identity. Scopes and containers
//! share no identity with a model row, so the slice states its own history here: one scope and
//! one timeline holding the kept features in the order the source states them. A sketch feature
//! another component builds that this one uses comes first, owned by this component, with its
//! sketch's plane moved from that component's coordinates into this one's.

use std::collections::{BTreeMap, BTreeSet};

use cadmpeg_ir::design::scope::DesignScope;
use cadmpeg_ir::document::Design;
use cadmpeg_ir::ids::ProductDefinitionId;
use cadmpeg_ir::CadIr;
use serde_json::{json, Value};

use crate::placement::Placement3x4;

/// Keep parameter bindings from the design itself even when the projected parameter table
/// declines a scope. Parameter IDs are opaque: stream paths and member qualifiers remain part
/// of the identity. Follow parameter expressions too, without copying unrelated parameters.
pub(super) fn parameters(slice: &mut Design, source: &Design) -> Result<(), String> {
    if source.parameters.len() > 100_000 {
        return Err("the design has too many parameter records".into());
    }
    let parameters: BTreeMap<_, _> = source
        .parameters
        .iter()
        .map(|parameter| (parameter.id.as_str(), parameter))
        .collect();
    let mut kept: BTreeSet<String> = slice
        .parameters
        .iter()
        .map(|parameter| parameter.id.as_str().to_owned())
        .collect();
    let mut pending = vec![serde_json::to_value(&*slice).map_err(|err| err.to_string())?];
    while let Some(value) = pending.pop() {
        match value {
            Value::String(id) => {
                if let Some(parameter) = parameters.get(id.as_str()) {
                    if kept.insert(id) {
                        pending
                            .push(serde_json::to_value(parameter).map_err(|err| err.to_string())?);
                    }
                }
            }
            Value::Array(values) => pending.extend(values),
            Value::Object(values) => pending.extend(values.into_values()),
            _ => {}
        }
    }
    slice.parameters = source
        .parameters
        .iter()
        .filter(|parameter| kept.contains(parameter.id.as_str()))
        .cloned()
        .collect();
    Ok(())
}

/// Replaces the recipe of each step in `refused` with a refusal that states why. The step keeps
/// its identity, name and position, and names nothing the slice may not hold.
pub(super) fn refuse(
    slice: &mut Design,
    refused: &BTreeMap<String, impl AsRef<str>>,
) -> Result<(), String> {
    for feature in &mut slice.features {
        let Some(reason) = refused.get(feature.id.as_str()) else {
            continue;
        };
        feature.definition =
            serde_json::from_value(json!({"operation": {"kind": "native", "value": {
            "kind": "dutchman:validation-refused", "native_options": {},
            "source_settings": {"dutchman:validation_reason": {"kind": "text",
                "value": {"kind": "literal", "value": reason.as_ref()}}}}}}))
            .map_err(|err| err.to_string())?;
        feature.placement = None;
        feature.driven_by = None;
    }
    Ok(())
}

/// The identity of the timeline a slice writes.
const TIMELINE: &str = "dutchman:slice:container#timeline";

/// Writes the history of the kept features of `design` into `slice`, whose design records were
/// picked by identity from `design`. `carried` maps the sketches carried in from another
/// component to the movement of their plane, and `carried_features` are the features that build
/// them, which become `definition`'s own.
pub(super) fn retain(
    slice: &mut CadIr,
    source: &CadIr,
    slices: &super::slicing::Index<'_>,
    carried: &BTreeMap<String, Placement3x4>,
    carried_features: &BTreeSet<String>,
    definition: Option<&str>,
) -> Result<(), String> {
    let design = &source.design;
    let bodies = &slice.geometry;
    let slice = &mut slice.design;
    if slice.features.is_empty() {
        return Ok(());
    }
    // A sketch a feature of another component owns, carried in, is built by a sketch feature of
    // this component's own: the source states none, so one is written. It takes the id the
    // source's rows give the feature that carries the sketch.
    let mut written: Vec<String> = Vec::new();
    for sketch in &mut slice.sketches {
        if !carried.contains_key(sketch.id.as_str()) {
            continue;
        }
        let id = crate::design_history::synthetic(sketch.owner.as_str(), sketch.id.as_str());
        if !carried_features.contains(&id) || slice.features.iter().any(|f| f.id.as_str() == id) {
            continue;
        }
        let carrier = json!({"id": id, "name": sketch.name.clone().unwrap_or_else(|| id.clone()),
            "definition": {"operation": {"kind": "sketch", "value": sketch.id.as_str()}}});
        slice
            .features
            .push(serde_json::from_value(carrier).map_err(|err| err.to_string())?);
        sketch.owner = serde_json::from_value(json!(id)).map_err(|err| err.to_string())?;
        written.push(id);
    }
    let kept: BTreeSet<&str> = slice.features.iter().map(|f| f.id.as_str()).collect();
    // The history the source states. A source history the design layer does not state completely
    // leaves the slice without one, as before.
    let Some(histories) = crate::design_history::histories(design) else {
        return if carried.is_empty() {
            Ok(())
        } else {
            Err("the history a carried sketch comes from is not stated completely".to_owned())
        };
    };
    let own = |history: &crate::design_history::ScopeHistory| {
        history.members.iter().any(|id| kept.contains(id.as_str()))
    };
    let primary = histories
        .iter()
        .filter(|history| own(history))
        .max_by_key(|history| {
            let named = definition == Some(history.definition.as_str());
            let count = history
                .members
                .iter()
                .filter(|id| kept.contains(id.as_str()))
                .count();
            (named, count, std::cmp::Reverse(history.definition.clone()))
        });
    let Some(primary) = primary else {
        return if carried.is_empty() {
            Ok(())
        } else {
            Err("the history a carried sketch comes from is not stated completely".to_owned())
        };
    };
    // Features of other components come first, as every projected history orders them.
    let others = histories
        .iter()
        .filter(|history| history.definition != primary.definition);
    let members: Vec<&str> = written
        .iter()
        .map(String::as_str)
        .chain(
            others
                .chain(std::iter::once(primary))
                .flat_map(|history| history.members.iter())
                .map(String::as_str)
                .filter(|id| kept.contains(id)),
        )
        .collect();
    let rollback = members
        .iter()
        .find(|id| primary.rolled_back.contains(**id))
        .map_or_else(
            || json!({"kind": "end"}),
            |id| json!({"kind": "before", "value": {"kind": "feature", "value": id}}),
        );
    let timeline = json!({"kind": "ordered", "value": {
        "id": TIMELINE, "kind": "timeline",
        "members": members.iter().map(|id| json!({"kind": "feature", "value": id})).collect::<Vec<_>>(),
        "folders": [], "rollback": rollback}});
    let container = serde_json::from_value(timeline).map_err(|err| err.to_string())?;
    let root = serde_json::from_value(json!(TIMELINE)).map_err(|err| err.to_string())?;
    let mut scope: DesignScope = design
        .scopes
        .iter()
        .find(|scope| scope.definition.as_str() == primary.definition)
        .cloned()
        .ok_or("the history's scope is not stated")?;
    let configuration = scope.active_configuration.clone();
    scope.roots = vec![root];
    if scope.active_configuration.as_ref().is_some_and(|active| {
        !slice
            .configurations
            .iter()
            .any(|configuration| &configuration.id == active)
    }) {
        scope.active_configuration = None;
    }
    slice.evaluations = super::stored_states::retain(
        slice,
        bodies,
        source,
        slices.states(source)?,
        &super::stored_states::Timeline {
            scope: &scope,
            configuration: configuration.as_ref(),
            members: &primary.members,
            container: scope.roots.first().ok_or("the slice has no timeline")?,
        },
    )?;
    slice.scopes = vec![scope];
    slice.containers = vec![container];
    let owner = match definition {
        Some(id) => Some(ProductDefinitionId::mint(id).map_err(|err| err.to_string())?),
        None => None,
    };
    for feature in &mut slice.features {
        if carried_features.contains(feature.id.as_str()) {
            feature.component.clone_from(&owner);
        }
    }
    for sketch in &mut slice.sketches {
        let Some(by) = carried.get(sketch.id.as_str()) else {
            continue;
        };
        let mut row = serde_json::to_value(&*sketch).map_err(|err| err.to_string())?;
        move_plane(&mut row, by).ok_or("a carried sketch's plane is malformed")?;
        *sketch = serde_json::from_value(row)
            .map_err(|_| "a carried sketch's plane is malformed".to_owned())?;
    }
    Ok(())
}

/// The resolved frame of a placed sketch moved by `by`: its origin carried over, its axes
/// turned. `None` for a plane that is not placed with a resolved frame.
fn move_plane(sketch: &mut Value, by: &Placement3x4) -> Option<()> {
    let plane = sketch.get_mut("plane")?;
    if plane.get("kind")?.as_str()? != "placed" {
        return None;
    }
    let frame = plane.get_mut("resolved")?;
    let point = |value: &Value| -> Option<[f64; 3]> {
        Some([
            value.get("x")?.as_f64()?,
            value.get("y")?.as_f64()?,
            value.get("z")?.as_f64()?,
        ])
    };
    let apply = |[x, y, z]: [f64; 3], translate: bool| {
        let at = |[a, b, c, t]: [f64; 4]| a * x + b * y + c * z + if translate { t } else { 0.0 };
        let [first, second, third] = *by;
        json!({"x": at(first), "y": at(second), "z": at(third)})
    };
    let origin = apply(point(frame.get("origin")?)?, true);
    let axes = ["x_axis", "y_axis", "z_axis"]
        .into_iter()
        .map(|key| Some((key, apply(point(frame.get(key)?)?, false))))
        .collect::<Option<Vec<_>>>()?;
    let object = frame.as_object_mut()?;
    object.insert("origin".to_owned(), origin);
    for (key, value) in axes {
        object.insert(key.to_owned(), value);
    }
    Some(())
}
