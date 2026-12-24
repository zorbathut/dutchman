//! Steps another component holds that change only this part's bodies: an extrude in the top
//! component that cuts a plate, a fillet made from the assembly.
//!
//! The part's slice stays as it is. Beside it, under [`crate::WITH_VISITING_STEPS`], goes the same
//! slice with these steps at their places in the history, for a writer that can replay it and
//! compare it with the stored bodies. A step is added only when the stored states show what it
//! changes, and everything it states can be put into the part's frame.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

use super::{foreign, profile_frame, sketch_instance, slicing, stored_states, strings};
use super::{HistoryOwner, NOT_GEOMETRY};
use crate::design_history::ScopeHistory;
use crate::placement::{compose, inverse, Placement3x4, IDENTITY};

/// The part a slice is for.
pub(super) struct Part<'a> {
    /// The bodies of the part.
    pub bodies: &'a [&'a str],
    /// The component definition the part is.
    pub definition: &'a str,
    /// The component whose coordinates the part's bodies are in.
    pub frame: &'a str,
    /// Where that component is, when it has one place.
    pub here: Option<Placement3x4>,
    pub occurrences: &'a [Value],
    /// The components that own each body.
    pub body_owners: &'a BTreeMap<&'a str, BTreeSet<&'a str>>,
    /// The features that build each sketch.
    pub binders: &'a BTreeMap<&'a str, Vec<&'a str>>,
    pub histories: &'a [ScopeHistory],
    pub states: &'a stored_states::Index,
    /// The component that owns a feature row.
    pub feature_owner: &'a dyn Fn(&Value) -> Option<String>,
    /// Where the one instance of a component is.
    pub world: &'a dyn Fn(&str) -> Option<Placement3x4>,
    /// The design's own definition of each feature.
    pub stated: &'a BTreeMap<&'a str, &'a cadmpeg_ir::design::feature::Feature>,
    pub lookup: &'a foreign::Lookup,
    /// The feature that builds each sketch, as the design states it.
    pub sketch_builders: &'a BTreeMap<&'a str, &'a str>,
    /// What steps use of other components without a certain place. The sketches of the visiting
    /// steps aren't in it yet.
    pub doubts: &'a BTreeMap<String, foreign::Doubt>,
}

/// The slice with the visiting steps: its rows, the sketches it moves, and the features it takes.
pub(super) struct Extended<'s> {
    pub keep: BTreeMap<&'s str, ()>,
    pub carried: BTreeMap<String, Placement3x4>,
    pub carried_features: BTreeSet<String>,
    /// [`Part::doubts`], with those about the sketches of the visiting steps.
    pub doubts: BTreeMap<String, foreign::Doubt>,
}

/// Adds the visiting steps of `part` to the slice of `keep`, in the order of the history, up to
/// the first one that cannot be proven. `None` when there is none to add.
pub(super) fn extend<'s>(
    slices: &'s slicing::Index<'_>,
    part: &Part<'_>,
    keep: &BTreeMap<&'s str, ()>,
    carried: &BTreeMap<String, Placement3x4>,
    carried_features: &BTreeSet<String>,
) -> Result<Option<Extended<'s>>, String> {
    let mut candidates: BTreeSet<&str> = BTreeSet::new();
    for (id, changed) in &part.states.feature_bodies {
        let only_ours = !changed.is_empty()
            && changed.iter().all(|body| {
                part.bodies.contains(&body.as_str())
                    && part
                        .body_owners
                        .get(body.as_str())
                        .is_some_and(|owners| owners.len() == 1 && owners.contains(part.definition))
            });
        if !only_ours || keep.contains_key(id.as_str()) {
            continue;
        }
        let Some(entry) = slices
            .rows
            .get(id)
            .filter(|entry| entry.arena == "features")
        else {
            continue;
        };
        if (part.feature_owner)(entry.row).as_deref() != Some(part.frame) {
            candidates.insert(id.as_str());
        }
    }
    if candidates.is_empty() {
        return Ok(None);
    }
    // The histories that hold the part's own features: a step is in order among them only when
    // they are all in its own history.
    let home: BTreeSet<usize> = part
        .histories
        .iter()
        .enumerate()
        .filter(|(_, history)| {
            history
                .members
                .iter()
                .any(|id| keep.contains_key(id.as_str()) && !carried_features.contains(id))
        })
        .map(|(at, _)| at)
        .collect();
    let mut out = Extended {
        keep: keep.clone(),
        carried: carried.clone(),
        carried_features: carried_features.clone(),
        doubts: part.doubts.clone(),
    };
    let tree = foreign::Tree::new(part.occurrences);
    let mut taken_from = None;
    let mut taken = 0usize;
    'histories: for (at, history) in part.histories.iter().enumerate() {
        for id in &history.members {
            if !candidates.contains(id.as_str()) || history.rolled_back.contains(id) {
                continue;
            }
            let ordered =
                home.iter().all(|home| *home == at) && taken_from.is_none_or(|from| from == at);
            let added = if ordered {
                add(slices, part, &tree, &mut out, id)?
            } else {
                Err("its timeline is not the one holding the part's own steps, so its place among them is not stated")
            };
            if let Err(why) = added {
                slices.decline(part.definition, id, why);
                // Later steps build on this one.
                break 'histories;
            }
            taken_from = Some(at);
            taken = taken.saturating_add(1);
        }
    }
    Ok((taken > 0).then_some(out))
}

/// Whether `value` states a point, direction, or frame.
fn has_coordinates(value: &Value) -> bool {
    match value {
        Value::Object(fields) => {
            ["x", "y", "z"]
                .iter()
                .all(|key| fields.get(*key).is_some_and(Value::is_number))
                || fields.values().any(has_coordinates)
        }
        Value::Array(values) => {
            (values.len() >= 3 && values.iter().all(Value::is_number))
                || values.iter().any(has_coordinates)
        }
        _ => false,
    }
}

/// Adds the step `id` to `out`, or says why it cannot be put into the part. A declined step
/// leaves `out` as it was.
fn add<'s>(
    slices: &'s slicing::Index<'_>,
    part: &Part<'_>,
    tree: &foreign::Tree<'_>,
    out: &mut Extended<'s>,
    id: &str,
) -> Result<Result<(), &'static str>, String> {
    let Some((id, entry)) = slices.rows.get_key_value(id) else {
        return Ok(Err("the step was not read"));
    };
    if !part.states.isolated.contains(id) {
        return Ok(Err(
            "no stored states show its changes apart from those of other steps",
        ));
    }
    let whole = slices.whole(entry.row);
    let row = whole.as_ref();
    // The design's own statement of the step: the part's history is read from it.
    let Some(design) = part
        .stated
        .get(id.as_str())
        .and_then(|feature| serde_json::to_value(&feature.definition).ok())
    else {
        return Ok(Err("the design does not state the step"));
    };
    let kind = design
        .pointer("/operation/kind")
        .and_then(Value::as_str)
        .unwrap_or("");
    let definition = row.get("definition").unwrap_or(&Value::Null);
    let mut refs = Vec::new();
    strings(definition, &mut refs);
    strings(&design, &mut refs);
    let mut sketches: BTreeSet<&str> = BTreeSet::new();
    let mut features: BTreeSet<&str> = BTreeSet::new();
    for reference in refs {
        if part
            .states
            .holders(reference)
            .iter()
            .any(|body| !part.bodies.contains(&body.as_str()))
        {
            return Ok(Err("it reads geometry of another part"));
        }
        match slices.rows.get(reference).map(|entry| entry.arena) {
            Some("sketches") => {
                sketches.insert(reference);
            }
            Some("features") if reference != id.as_str() => {
                features.insert(reference);
            }
            _ => {}
        }
    }
    let owner = (part.feature_owner)(row);
    let there = owner
        .as_deref()
        .map_or(Some(IDENTITY), |owner| (part.world)(owner));
    let same_frame = part
        .here
        .zip(there)
        .is_some_and(|(here, there)| super::poses::close(&here, &there));
    if !same_frame {
        if !matches!(kind, "extrude" | "fillet" | "chamfer") {
            return Ok(Err(
                "it is not an extrude, fillet, or chamfer, and its component sits differently from the part or has no one place",
            ));
        }
        if has_coordinates(&design) {
            return Ok(Err(
                "it states a point or direction in its own component's coordinates, which differ from the part's",
            ));
        }
    }
    let mut keep = out.keep.clone();
    let mut carried = out.carried.clone();
    let mut carried_features = out.carried_features.clone();
    let mut queue: Vec<&'s str> = vec![id.as_str()];
    let mut builders_of_used: BTreeSet<&str> = BTreeSet::new();
    let mut doubt = None;
    for sketch in sketches {
        let builders = part.binders.get(sketch).map_or(&[][..], Vec::as_slice);
        builders_of_used.extend(builders.iter().copied());
        let mut owners = BTreeSet::new();
        for builder in builders {
            if let Some(entry) = slices.rows.get(*builder) {
                owners.insert((part.feature_owner)(entry.row));
            }
        }
        let owners: Vec<Option<String>> = owners.into_iter().collect();
        let [sketch_owner] = owners.as_slice() else {
            return Ok(Err("the component its sketch is in is not stated"));
        };
        let Some((sketch, entry)) = slices.rows.get_key_value(sketch) else {
            return Ok(Err("its sketch was not read"));
        };
        let resolved = entry.row;
        let movement = if sketch_owner.as_deref() == Some(part.frame) {
            Some(IDENTITY)
        } else {
            let there = sketch_owner
                .as_deref()
                .map_or(Some(IDENTITY), |owner| (part.world)(owner));
            match (part.here, there) {
                (Some(here), Some(there)) => Some(compose(&inverse(&here), &there)),
                (None, Some(there)) => sketch_instance::choose(
                    slices,
                    part.bodies,
                    HistoryOwner::Definition(part.frame),
                    part.occurrences,
                    &there,
                    Some(resolved),
                    std::iter::once(row),
                )?,
                _ => None,
            }
        };
        let Some(movement) = movement else {
            return Ok(Err(if part.here.is_none() {
                "the part is placed more than once or not at all, and no one placement puts the step's sketch on it"
            } else {
                "the component its sketch is in has no one place"
            }));
        };
        let elsewhere = sketch_owner.as_deref() != Some(part.frame);
        let evidence = part
            .states
            .evidence
            .get(id)
            .filter(|found| elsewhere && found.sketch == *sketch);
        let now = movement;
        // The faces of the step can show that a component moved after it was made. A plane or
        // direction the step states was placed by the current positions, so its sketch stays with
        // it. A sketch the part holds already has its place, and the step may show the same one.
        let held = keep
            .contains_key(sketch.as_str())
            .then(|| carried.get(sketch.as_str()).copied().unwrap_or(IDENTITY));
        let places: Vec<Placement3x4> = [IDENTITY, now].into_iter().chain(held).collect();
        let shown = evidence.and_then(|found| found.shown(&places));
        let movement = match held {
            Some(held) if shown.is_some_and(|at| super::poses::close(&at, &held)) => held,
            None if !has_coordinates(&design)
                && !super::poses::close(&now, &IDENTITY)
                && evidence
                    .is_some_and(|found| found.drawn(&now) == profile_frame::Drawn::Unmoved) =>
            {
                IDENTITY
            }
            _ => now,
        };
        if elsewhere && doubt.is_none() {
            let builder = part.sketch_builders.get(sketch.as_str()).copied();
            let step = (id.as_str(), builder.unwrap_or(sketch.as_str()));
            let components = [Some(part.frame), sketch_owner.as_deref()];
            doubt = match shown {
                Some(at) if super::poses::close(&at, &movement) => None,
                Some(_) => Some(foreign::OTHERWISE),
                None => part
                    .lookup
                    .met_since(part.histories, tree, step, components)
                    .then_some(foreign::MOVED),
            };
        }
        let unmoved = super::poses::close(&movement, &IDENTITY);
        if keep.contains_key(sketch.as_str()) {
            let held = carried.get(sketch.as_str()).copied().unwrap_or(IDENTITY);
            if !super::poses::close(&held, &movement) {
                return Ok(Err("its sketch is already in this part at another place"));
            }
            continue;
        }
        if !unmoved {
            let movable = resolved.pointer("/placement/kind").and_then(Value::as_str)
                == Some("resolved")
                && resolved.pointer("/placement/frame").is_some();
            if !movable {
                return Ok(Err("its sketch's plane is not placed"));
            }
            carried.insert(sketch.clone(), movement);
        }
        for builder in builders {
            if let Some((builder, _)) = slices.rows.get_key_value(*builder) {
                keep.insert(builder.as_str(), ());
                carried_features.insert(builder.clone());
            }
        }
        queue.push(sketch.as_str());
    }
    if features
        .iter()
        .any(|feature| !keep.contains_key(*feature) && !builders_of_used.contains(*feature))
    {
        return Ok(Err("it reads another step that is not in this part"));
    }
    // What the step and its sketches hold.
    keep.insert(id.as_str(), ());
    carried_features.insert(id.clone());
    while let Some(at) = queue.pop() {
        keep.insert(at, ());
        for nested in slices.nests.get(at).into_iter().flatten() {
            keep.insert(nested.as_str(), ());
        }
        let Some(entry) = slices.rows.get(at) else {
            continue;
        };
        let whole = slices.whole(entry.row);
        let mut refs: Vec<&str> = slices
            .children
            .get(at)
            .into_iter()
            .flatten()
            .map(String::as_str)
            .collect();
        if entry.arena == "features" {
            for (key, value) in whole.as_object().into_iter().flatten() {
                if key != "dependencies" && key != "regeneration_parent" {
                    strings(value, &mut refs);
                }
            }
        } else {
            strings(whole.as_ref(), &mut refs);
        }
        for reference in refs {
            if let Some((next, entry)) = slices.rows.get_key_value(reference) {
                if entry.arena != "sketches"
                    && !NOT_GEOMETRY.contains(&entry.arena)
                    && !keep.contains_key(next.as_str())
                {
                    keep.insert(next.as_str(), ());
                    queue.push(next.as_str());
                }
            }
        }
    }
    out.keep = keep;
    out.carried = carried;
    out.carried_features = carried_features;
    if let Some(why) = doubt {
        out.doubts.entry(id.clone()).or_default().sketch = Some(("at the place it has now", why));
    }
    Ok(Ok(()))
}
