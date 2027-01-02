//! The sketches of other components that a loft or a sweep takes for its sections and its path.
//!
//! Each pick can name the component its sketch is in, and each sketch can be in another one, so
//! the one place beside the picks of an extrude ([`super::picked_place`]) doesn't fit here. cadmpeg
//! names a component only where neither it nor the step's has moved since the pick, so the named
//! occurrences as the file stores them give each sketch's place in the step's component.
//! [`super::standing_pick`] reads them before another pose can take their place, and [`state`]
//! keeps them with the step.
//!
//! A part holds its sketches at those places where it can. [`settle`] takes the names out of the
//! picks only where the part holds every one of these sketches at its place. Otherwise they stay,
//! and the step stops at them.

use std::collections::BTreeMap;

use cadmpeg_ir::design::feature::{Feature, FeatureDefinition, FeatureOperation};
use cadmpeg_ir::design::options::NativeOptions;
use serde_json::Value;

use super::picked_place::{forget_component, read};
use super::poses::close;
use crate::placement::Placement3x4;

/// Where [`state`] keeps the place of a sketch. The sketch's id follows.
const PLACE: &str = "dutchman:section_place:";

fn options(feature: &Feature) -> Option<&NativeOptions> {
    match &feature.definition.operation {
        FeatureOperation::Loft(loft) => Some(&loft.native_options),
        FeatureOperation::Sweep(sweep) => Some(&sweep.native_options),
        _ => None,
    }
}

/// Runs `each` on every selection in `value` that lists its picks, until it says no.
fn selections(value: &Value, each: &mut dyn FnMut(&[Value]) -> Option<()>) -> Option<()> {
    match value {
        Value::Object(fields) => {
            let listed = fields.get("picks").and_then(|picks| picks.get("value"));
            if let Some(picks) = listed.and_then(Value::as_array) {
                each(picks)?;
            }
            fields
                .values()
                .try_for_each(|value| selections(value, each))
        }
        Value::Array(rows) => rows.iter().try_for_each(|value| selections(value, each)),
        _ => Some(()),
    }
}

/// The sketch a pick is of, or lies in. `sketch_of` gives that of a curve.
fn sketch<'a>(pick: &'a Value, sketch_of: &BTreeMap<&str, &'a str>) -> Option<&'a str> {
    let target = pick.get("target")?;
    let value = target.get("value")?;
    match target.get("kind")?.as_str()? {
        "sketch" => value.as_str(),
        "sketch_region" | "sketch_loop_region" => value.get("sketch")?.as_str(),
        "sketch_entity" => sketch_of.get(value.as_str()?).copied(),
        _ => None,
    }
}

/// The definition of `feature`, a loft or a sweep, with the place of each sketch whose picks name
/// a component, as `place` gives it for the name. `None` where no pick names one, and where a
/// named pick is of no sketch, has no usable place, or puts a sketch at another place than the
/// pick before it.
pub(super) fn state(
    feature: &Feature,
    sketch_of: &BTreeMap<&str, &str>,
    place: &dyn Fn(&Value) -> Option<Placement3x4>,
    frame: &dyn Fn(&Placement3x4) -> Value,
) -> Option<FeatureDefinition> {
    options(feature)?;
    let mut definition = serde_json::to_value(&feature.definition).ok()?;
    let mut places: BTreeMap<String, Option<Placement3x4>> = BTreeMap::new();
    selections(&definition, &mut |picks| {
        for pick in picks {
            let named = pick.get("context").filter(|context| !context.is_null());
            let Some(sketch) = sketch(pick, sketch_of) else {
                // What is picked on a body is not moved here.
                if named.is_some() {
                    return None;
                }
                continue;
            };
            let at = match named {
                Some(context) => Some(place(context)?),
                None => None,
            };
            let agrees = match (places.get(sketch), &at) {
                (None, _) | (Some(None), None) => true,
                (Some(Some(held)), Some(at)) => close(held, at),
                _ => false,
            };
            agrees.then(|| places.insert(sketch.to_owned(), at))?;
        }
        Some(())
    })?;
    let kept = definition
        .pointer_mut("/operation/value/native_options")?
        .as_object_mut()?;
    let mut any = false;
    for (sketch, at) in &places {
        if let Some(at) = at {
            any = true;
            kept.insert(format!("{PLACE}{sketch}"), frame(at));
        }
    }
    any.then(|| serde_json::from_value(definition).ok())?
}

/// The sketches of `feature` whose place [`state`] kept, each with it.
pub(super) fn stated(feature: &Feature) -> Vec<(&str, Placement3x4)> {
    let options = options(feature).into_iter().flatten();
    options
        .filter_map(|(key, option)| Some((key.as_str().strip_prefix(PLACE)?, read(option).ok()?)))
        .collect()
}

/// Takes what [`state`] kept out of a step's `definition`. Whether there was any.
fn take_out(definition: &mut Value) -> bool {
    let options = definition
        .pointer_mut("/operation/value/native_options")
        .and_then(Value::as_object_mut);
    options.is_some_and(|options| {
        let before = options.len();
        options.retain(|key, _| !key.starts_with(PLACE));
        options.len() != before
    })
}

/// Takes the places that [`state`] kept out of a step's `definition`, and the components its picks
/// name. Without such a place `definition` stays as it is.
pub(super) fn forget(definition: &mut Value) {
    if take_out(definition) {
        forget_all(definition);
    }
}

/// Takes the component out of every pick in `value`.
fn forget_all(value: &mut Value) {
    forget_component(value);
    match value {
        Value::Object(fields) => fields.values_mut().for_each(forget_all),
        Value::Array(rows) => rows.iter_mut().for_each(forget_all),
        _ => {}
    }
}

/// [`forget`] for a step of a part's slice, which `held` gives the place of each sketch in: the
/// components stay in the picks when one of them is not where the step took it.
pub(super) fn settle(
    feature: &mut Feature,
    held: &dyn Fn(&str) -> Option<Placement3x4>,
) -> Result<(), String> {
    let places = stated(feature);
    if places.is_empty() {
        return Ok(());
    }
    let there = places
        .iter()
        .all(|(sketch, at)| held(sketch).is_some_and(|held| close(&held, at)));
    let mut definition =
        serde_json::to_value(&feature.definition).map_err(|err| err.to_string())?;
    if there {
        forget(&mut definition);
    } else {
        take_out(&mut definition);
    }
    feature.definition = serde_json::from_value(definition).map_err(|err| err.to_string())?;
    Ok(())
}
