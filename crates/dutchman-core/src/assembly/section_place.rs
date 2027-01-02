//! The sketches of other components that a loft or a sweep takes for its sections and its path.
//!
//! Each pick can name the component its sketch is in, and each sketch can be in another one, so
//! the one place beside the picks of an extrude ([`super::picked_place`]) doesn't fit here. cadmpeg
//! names a component only where neither it nor the step's has moved since the pick, so the named
//! occurrences as the file stores them give each sketch's place in the step's component. A sketch
//! without a name beside one that has it is in the coordinates of the step's component.
//! [`super::standing_pick`] reads them before another pose can take their place, and [`state`]
//! keeps them with the step.
//!
//! A part holds its sketches at those places where it can. [`settle`] takes the names out of the
//! picks only where the part holds every one of these sketches at its place. Otherwise they stay,
//! and the step stops at them. The point that a loft can run to is a solved position in its own
//! component, which nothing here moves, so a loft to a named point states no places.

use std::collections::BTreeMap;

use cadmpeg_ir::design::feature::{Feature, FeatureDefinition, FeatureOperation};
use cadmpeg_ir::design::options::NativeOptions;
use serde_json::Value;

use super::picked_place::{forget_component, read};
use super::poses::close;
use super::standing_pick::frame;
use crate::placement::{Placement3x4, IDENTITY};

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

/// Whether a pick anywhere in `value` names its component.
pub(crate) fn names_component(value: &Value) -> bool {
    match value {
        Value::Object(fields) => {
            fields
                .get("context")
                .is_some_and(|context| !context.is_null())
                || fields.values().any(names_component)
        }
        Value::Array(rows) => rows.iter().any(names_component),
        _ => false,
    }
}

/// Whether `value` holds a solved position or direction made from a pick that names its component.
fn solved_elsewhere(value: &Value) -> bool {
    match value {
        Value::Object(fields) => {
            let solved = fields.get("resolved").is_some_and(|at| !at.is_null());
            solved && fields.get("inputs").is_some_and(names_component)
                || fields.values().any(solved_elsewhere)
        }
        Value::Array(rows) => rows.iter().any(solved_elsewhere),
        _ => false,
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

/// The definition of `feature`, a loft or a sweep of which a pick names its component, with the
/// place of each of its sketches, as `place` gives it for a name. `None` where no pick names one,
/// where the place of a picked sketch isn't known or isn't one, and where a solved position lies
/// in a named component.
pub(super) fn state(
    feature: &Feature,
    sketch_of: &BTreeMap<&str, &str>,
    place: &dyn Fn(&Value) -> Option<Placement3x4>,
) -> Option<FeatureDefinition> {
    options(feature)?;
    let mut definition = serde_json::to_value(&feature.definition).ok()?;
    if !names_component(&definition) || solved_elsewhere(&definition) {
        return None;
    }
    let mut places: BTreeMap<String, Placement3x4> = BTreeMap::new();
    selections(&definition, &mut |picks| {
        // The reader names no component in a selection of both, so it says nothing of the sketch.
        let drawn = picks
            .iter()
            .filter(|pick| sketch(pick, sketch_of).is_some());
        if ![0, picks.len()].contains(&drawn.count()) {
            return None;
        }
        for pick in picks {
            let named = pick.get("context").filter(|context| !context.is_null());
            let Some(sketch) = sketch(pick, sketch_of) else {
                // What is picked on the part's body is not moved here.
                let on_body = matches!(
                    pick.pointer("/target/kind").and_then(Value::as_str),
                    Some("entity" | "native")
                ) && pick
                    .pointer("/target/value/within")
                    .is_none_or(Value::is_null);
                if named.is_some() || !on_body {
                    return None;
                }
                continue;
            };
            let at = named.map_or(Some(IDENTITY), place)?;
            let held = places.entry(sketch.to_owned()).or_insert(at);
            close(held, &at).then_some(())?;
        }
        Some(())
    })?;
    let kept = definition
        .pointer_mut("/operation/value/native_options")?
        .as_object_mut()?;
    for (sketch, at) in &places {
        kept.insert(format!("{PLACE}{sketch}"), frame(at));
    }
    serde_json::from_value(definition).ok()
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

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]

    use serde_json::json;

    use super::*;
    use crate::design_history::tests as design;

    /// A pick of the sketch `n`, in the component of `occurrence`.
    fn picks(n: u32, occurrence: Option<&str>) -> Value {
        let mut picks = design::whole_sketch(n);
        if let Some(id) = occurrence {
            picks["picks"]["value"][0]["context"] = json!({"kind": "occurrence",
                "value": [{"occurrence": {"kind": "occurrence", "value": id}}]});
        }
        picks
    }

    fn section(n: u32, occurrence: Option<&str>) -> Value {
        let mut form = picks(n, occurrence);
        form["kind"] = json!("profile");
        form
    }

    fn loft(sections: &[Value]) -> Value {
        let sections: Vec<Value> = sections.iter().map(|form| json!({"form": form})).collect();
        json!({"kind": "loft", "value": {"sections": sections, "cross": [], "guides": [],
            "shape": {}, "output": design::output(design::new_body()),
            "native_options": {}, "source_settings": {}}})
    }

    fn step(operation: Value) -> Feature {
        let sketches = vec![design::square_sketch(1, 1), design::square_sketch(2, 1)];
        let ir = design::design_only(vec![design::feature(1, "Step", operation)], sketches, None);
        ir.design.features[0].clone()
    }

    fn at(x: f64) -> Placement3x4 {
        let mut at = IDENTITY;
        at[0][3] = x;
        at
    }

    /// [`state`] with the occurrences `near`, at 5 along x, and `far`, at 9.
    fn placed(feature: &Feature) -> Option<Feature> {
        let place =
            |context: &Value| match context.pointer("/value/0/occurrence/value")?.as_str()? {
                NEAR => Some(at(5.0)),
                FAR => Some(at(9.0)),
                _ => None,
            };
        let mut placed = feature.clone();
        placed.definition = state(feature, &BTreeMap::new(), &place)?;
        Some(placed)
    }

    const NEAR: &str = "test:model:occurrence#1";
    const FAR: &str = "test:model:occurrence#2";

    /// The x of each place the step states, by sketch.
    fn along(feature: &Feature) -> Vec<(String, f64)> {
        let places = stated(feature).into_iter();
        places.map(|(id, at)| (id.to_owned(), at[0][3])).collect()
    }

    #[test]
    fn each_sketch_gets_the_place_of_its_own_component() {
        let (first, second) = (design::sketch_id(1), design::sketch_id(2));
        let both = step(loft(&[section(1, Some(NEAR)), section(2, Some(FAR))]));
        let both = placed(&both).unwrap();
        assert_eq!(along(&both), [(first.clone(), 5.0), (second.clone(), 9.0)]);
        // One without a name is in the step's own coordinates.
        let one = placed(&step(loft(&[section(1, Some(NEAR)), section(2, None)]))).unwrap();
        assert_eq!(along(&one), [(first.clone(), 5.0), (second.clone(), 0.0)]);
        let sweep = step(
            json!({"kind": "sweep", "value": {"section": section(1, None),
            "path": picks(2, Some(FAR)), "controls": {}, "guides": [], "limits": {},
            "output": design::output(design::new_body()), "native_options": {},
            "source_settings": {}}}),
        );
        let sweep = placed(&sweep).unwrap();
        assert_eq!(along(&sweep), [(first, 0.0), (second, 9.0)]);
    }

    #[test]
    fn a_step_without_a_known_place_for_each_sketch_states_none() {
        for (sections, why) in [
            ([section(1, None), section(2, None)], "no name"),
            (
                [
                    section(1, Some(NEAR)),
                    section(2, Some("test:model:occurrence#3")),
                ],
                "a component without a place",
            ),
            (
                [section(1, Some(NEAR)), section(1, Some(FAR))],
                "two places",
            ),
            ([section(1, Some(NEAR)), section(1, None)], "named once"),
        ] {
            assert!(placed(&step(loft(&sections))).is_none(), "{why}");
        }
        // The place of a point is solved, and would stay where it is.
        let mut to_point = loft(&[section(1, Some(NEAR))]);
        let mut point = design::construction(design::xyz([0.0, 0.0, 9.0]));
        point["inputs"] = json!([{"role": {"subject": "whole", "relation": {"kind": "coincident"}},
            "reference": {"kind": "picks", "value": picks(2, Some(NEAR))}, "reversed": false}]);
        to_point["value"]["end"] = json!({"point": point});
        assert!(placed(&step(to_point)).is_none());
        assert!(placed(&step(loft(&[section(1, Some(NEAR))]))).is_some());
        // A section of a sketch and an edge names no component, wherever the sketch is.
        let edge = json!({"target": {"kind": "native", "value": {}},
            "native": {"codec": "f3d", "value": {"kind": "integers", "value": [3]}}});
        let mut mixed = section(2, None);
        mixed["picks"]["value"].as_array_mut().unwrap().push(edge);
        assert!(placed(&step(loft(&[section(1, Some(NEAR)), mixed]))).is_none());
    }

    #[test]
    fn a_part_forgets_the_components_only_where_it_holds_every_sketch_in_place() {
        let stated = step(loft(&[section(1, Some(NEAR)), section(2, Some(FAR))]));
        let stated = placed(&stated).unwrap();
        let settled = |second: Option<f64>| {
            let mut step = stated.clone();
            settle(&mut step, &|sketch| {
                let first = sketch == design::sketch_id(1);
                if first {
                    Some(at(5.0))
                } else {
                    second.map(at)
                }
            })
            .unwrap();
            let definition = serde_json::to_value(&step.definition).unwrap();
            assert!(!definition.to_string().contains(PLACE), "{definition}");
            names_component(&definition)
        };
        assert!(!settled(Some(9.0)));
        assert!(settled(Some(8.0)));
        assert!(settled(None));
    }

    #[test]
    fn the_history_of_the_whole_design_names_no_component() {
        let stated = placed(&step(loft(&[section(1, Some(NEAR)), section(2, None)]))).unwrap();
        let mut definition = serde_json::to_value(&stated.definition).unwrap();
        super::super::picked_place::forget(&mut definition);
        assert!(!names_component(&definition));
        assert!(!definition.to_string().contains(PLACE));
        // Without a known place the names stay, and the step stops at them.
        let open = step(loft(&[
            section(1, Some("test:model:occurrence#3")),
            section(2, None),
        ]));
        let mut definition = serde_json::to_value(&open.definition).unwrap();
        super::super::picked_place::forget(&mut definition);
        assert!(names_component(&definition));
    }
}
