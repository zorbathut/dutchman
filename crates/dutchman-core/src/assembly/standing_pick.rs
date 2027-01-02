//! Fusion profiles of another component that lie where that component is today.
//!
//! The picks of such an extrude or revolve name the occurrence that holds their sketch, and the
//! step's own. Where the two lay elsewhere to one another when the profile was picked, the step
//! states that place beside the picks ([`picked_place`]). Without one they still lie as they did
//! then, so the named occurrences give the place. [`record`] states it in the same form, and one
//! set of rules places the sketch in both cases. The sketch curves that split a body follow the
//! same rule.
//!
//! The place is read from the occurrences as the file stores them, the ones the reader compared,
//! before another pose can take their place. It says how the two components lay to one another,
//! not where either was in the design.
//!
//! The sketches of a loft or a sweep each have a place of their own ([`section_place`]).
//!
//! When the reader couldn't settle the component, a loss says so, and nothing is stated here. A
//! step that names a component all the same then stops, as it does where the named occurrences
//! have no usable place. One that names none takes its sketch from where the components are now.
//! A place the step states itself is used, with the doubt noted ([`picked_place::doubt`]).

use std::collections::{BTreeMap, BTreeSet};

use cadmpeg_ir::design::feature::{Feature, FeatureDefinition, FeatureOperation};
use cadmpeg_ir::report::loss::LossNote;
use cadmpeg_ir::CadIr;
use serde_json::{json, Value};

use super::foreign_face::now;
use super::picked_place::{self, contexts, selections, takes_sketches, OPTION, TOOL_OPTION};
use super::section_place;
use crate::placement::{column, Placement3x4};

const CODE: &str = "f3d/feature.design-operand-omitted";
/// What the reader calls the component of an extrude's profile that it couldn't settle.
const PROFILE_HOLDER: &str = "the component that holds the profile selection";
/// The same for a revolve's profile and axis, and for the curves of a split. For an extrude this is
/// about another operand.
const HOLDER: &str = "the component that holds a selection of the feature";

/// The step a loss is about, and the components it leaves open.
fn about(message: &str) -> Option<(&str, impl Iterator<Item = &str>)> {
    let (about, operands) = message.split_once(": the design operation does not state ")?;
    let (_, step) = about.rsplit_once("feature ")?;
    let operands = operands.trim_end_matches('.').split(", ");
    let held = operands.filter(|operand| [PROFILE_HOLDER, HOLDER].contains(operand));
    Some((step, held))
}

/// States the place of each profile that lies where its component is today, and marks the stated
/// places that `losses` leave in doubt.
pub(crate) fn record(ir: &mut CadIr, losses: &[LossNote]) {
    let doubted: BTreeSet<(&str, &str)> = losses
        .iter()
        .filter(|note| note.code.to_string() == CODE)
        .filter_map(|note| about(&note.message))
        .flat_map(|(step, held)| held.map(move |holder| (step, holder)))
        .collect();
    let occurrences: BTreeMap<&str, _> = ir
        .model
        .occurrences
        .iter()
        .map(|row| (row.id.as_str(), row))
        .collect();
    let occurrence = |id: &str| serde_json::to_value(occurrences.get(id)?).ok();
    let sketch_of: BTreeMap<&str, &str> = ir
        .design
        .sketch_entities
        .iter()
        .map(|entity| (entity.id.as_str(), entity.sketch.as_str()))
        .collect();
    let place = |context: &Value| now(context, &occurrence).ok();
    for feature in &mut ir.design.features {
        let holder = match feature.definition.operation {
            FeatureOperation::Loft(_) | FeatureOperation::Sweep(_) => {
                let open = [PROFILE_HOLDER, HOLDER];
                if !open
                    .iter()
                    .any(|holder| doubted.contains(&(feature.id.as_str(), *holder)))
                {
                    let stated = section_place::state(feature, &sketch_of, &place);
                    if let Some(stated) = stated {
                        feature.definition = stated;
                    }
                }
                continue;
            }
            FeatureOperation::Extrude(_) => PROFILE_HOLDER,
            FeatureOperation::Revolve(_) | FeatureOperation::Split(_) => HOLDER,
            _ => continue,
        };
        let stated = if doubted.contains(&(feature.id.as_str(), holder)) {
            picked_place::doubt(feature)
        } else {
            with_place(feature, &occurrence)
        };
        if let Some(stated) = stated {
            feature.definition = stated;
        }
    }
}

/// The definition of `feature` with the place its picks give. `None` where it states one, or they
/// give none.
fn with_place(
    feature: &Feature,
    occurrence: &dyn Fn(&str) -> Option<Value>,
) -> Option<FeatureDefinition> {
    let mut definition = serde_json::to_value(&feature.definition).ok()?;
    let operation = definition.pointer_mut("/operation/value")?;
    let option = match &feature.definition.operation {
        FeatureOperation::Split(_) => TOOL_OPTION,
        _ => OPTION,
    };
    let selections = selections(operation);
    if operation
        .get("native_options")
        .is_some_and(|options| options.get(option).is_some())
        || !selections
            .first()
            .is_some_and(|picks| takes_sketches(picks))
    {
        return None;
    }
    // One place holds for all of them.
    let contexts = contexts(&selections);
    let context = (*contexts.first()?)?;
    if contexts.iter().any(|other| *other != Some(context)) {
        return None;
    }
    let frame = frame(&now(context, occurrence).ok()?);
    let options = operation.as_object_mut()?.entry("native_options");
    let options = options.or_insert_with(|| json!({})).as_object_mut()?;
    options.insert(option.to_owned(), frame);
    serde_json::from_value(definition).ok()
}

pub(super) fn frame(at: &Placement3x4) -> Value {
    let [x_axis, y_axis, z_axis, origin] = [0, 1, 2, 3].map(|c| {
        let [x, y, z] = column(at, c);
        json!({"x": x, "y": y, "z": z})
    });
    json!({"kind": "frame", "value":
        {"origin": origin, "x_axis": x_axis, "y_axis": y_axis, "z_axis": z_axis}})
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]

    use cadmpeg_ir::report::loss::{LossNote, LossTaxonomy, NamespacedLossKind};
    use serde_json::{json, Value};

    use super::{record, OPTION, TOOL_OPTION};
    use crate::design_history::tests::{
        blind, design_only, extrude, feature, feature_id, new_body, revolve, sketch_id,
        square_sketch, xyz,
    };

    fn path(steps: &[&str]) -> Value {
        let step = |id: &&str| json!({"occurrence": {"kind": "occurrence", "value": id}});
        steps.iter().map(step).collect()
    }

    /// The component of the step at `own`, and that of its sketch at `target`.
    fn context(own: &[&str], target: &[&str]) -> Value {
        json!({"kind": "in_context", "value": {"assembly": {"definition": "test:model:product#0"},
            "own": path(own), "target": path(target)}})
    }

    fn apart() -> Value {
        context(&["test:model:occurrence#1"], &["test:model:occurrence#2"])
    }

    fn omitted(operands: &str) -> LossNote {
        LossNote::new(
            NamespacedLossKind::new_owned(
                "f3d".to_owned(),
                "feature.design-operand-omitted".to_owned(),
                LossTaxonomy::GeometryNotTransferred,
            )
            .unwrap(),
            format!(
                "feature {}: the design operation does not state {operands}.",
                feature_id(1)
            ),
        )
    }

    /// The options of a step after a decode with `losses`. Occurrence 1 is turned a quarter about
    /// z at x = 5, occurrence 2 is at x = 5, y = 7.
    fn options(operation: Value, losses: &[LossNote]) -> Value {
        let step = feature(1, "Step", operation);
        let mut ir = design_only(vec![step], vec![square_sketch(1, 1)], None);
        ir.model.occurrences = [
            (
                1,
                json!([
                    [0.0, -1.0, 0.0, 5.0],
                    [1.0, 0.0, 0.0, 0.0],
                    [0.0, 0.0, 1.0, 0.0]
                ]),
            ),
            (
                2,
                json!([
                    [1.0, 0.0, 0.0, 5.0],
                    [0.0, 1.0, 0.0, 7.0],
                    [0.0, 0.0, 1.0, 0.0]
                ]),
            ),
        ]
        .into_iter()
        .map(|(n, rows)| {
            serde_json::from_value(json!({"id": format!("test:model:occurrence#{n}"),
                "prototype": format!("test:model:product#{n}"), "transform": rows,
                "overrides": []}))
            .unwrap()
        })
        .collect();
        record(&mut ir, losses);
        let row = serde_json::to_value(&ir.design.features[0].definition.operation).unwrap();
        row["value"]["native_options"].clone()
    }

    /// Names `context` in `pick`, unless it is null.
    fn name(pick: &mut Value, context: Value) {
        if !context.is_null() {
            pick["context"] = context;
        }
    }

    /// An extrude whose pick names `context`.
    fn step(context: Value) -> Value {
        let mut step = extrude(1, Some(blind(5.0)), new_body());
        name(&mut step["value"]["profile"]["picks"]["value"][0], context);
        step
    }

    /// Whether `options` state where occurrence 2 lies in occurrence 1.
    fn placed(options: &Value, name: &str) -> bool {
        let Some(frame) = options.get(name) else {
            return false;
        };
        let close = |field: &str, expected: [f64; 3]| {
            let expected = xyz(expected);
            for axis in ["x", "y", "z"] {
                let found = frame["value"][field][axis].as_f64().unwrap();
                assert!(
                    (found - expected[axis].as_f64().unwrap()).abs() < 1e-9,
                    "{frame}"
                );
            }
        };
        close("origin", [7.0, 0.0, 0.0]);
        close("x_axis", [0.0, -1.0, 0.0]);
        close("y_axis", [1.0, 0.0, 0.0]);
        close("z_axis", [0.0, 0.0, 1.0]);
        true
    }

    #[test]
    fn the_named_occurrences_give_the_place_of_a_profile() {
        assert!(placed(&options(step(apart()), &[]), OPTION));
        // Another operand that stays unstated says nothing of the profile's component.
        let other = omitted("the component that holds the start face, a taper");
        assert!(placed(&options(step(apart()), &[other]), OPTION));
        // Nor does one of an extrude's other selections.
        let other = omitted("the component that holds a selection of the feature");
        assert!(placed(&options(step(apart()), &[other]), OPTION));
        let doubt = omitted("a taper, the component that holds the profile selection");
        assert!(!placed(&options(step(apart()), &[doubt]), OPTION));
        // A region that only its native name tells lies in a sketch too.
        let mut native = step(apart());
        native["value"]["profile"]["picks"]["value"][0]["target"] = json!({"kind": "native",
            "value": {"within": {"kind": "sketch", "value": sketch_id(1)}}});
        assert!(placed(&options(native, &[]), OPTION));
    }

    #[test]
    fn a_place_the_step_states_stays() {
        let mut moved = step(apart());
        let frame = json!({"kind": "frame", "value": {"origin": xyz([1.0, 0.0, 0.0]),
            "x_axis": xyz([1.0, 0.0, 0.0]), "y_axis": xyz([0.0, 1.0, 0.0]),
            "z_axis": xyz([0.0, 0.0, 1.0])}});
        moved["value"]["native_options"][OPTION] = frame;
        assert_eq!(options(moved, &[])[OPTION]["value"]["origin"]["x"], 1.0);
    }

    #[test]
    fn occurrences_without_a_usable_place_state_none() {
        let gone = context(&["test:model:occurrence#1"], &["test:model:occurrence#9"]);
        assert!(!placed(&options(step(gone), &[]), OPTION));
        assert!(!placed(&options(step(Value::Null), &[]), OPTION));
        // Two picks in two components have no one place.
        let mut two = step(apart());
        let picks = &mut two["value"]["profile"]["picks"]["value"];
        let mut other = picks[0].clone();
        other["context"] =
            json!({"kind": "occurrence", "value": path(&["test:model:occurrence#2"])});
        picks.as_array_mut().unwrap().push(other);
        assert!(!placed(&options(two, &[]), OPTION));
    }

    #[test]
    fn the_axis_of_a_revolve_has_to_name_the_same_component() {
        let turn = |axis: Value| {
            let mut step = revolve(1, blind(1.0));
            let mut pick = step["value"]["profile"]["picks"]["value"][0].clone();
            name(&mut pick, axis);
            step["value"]["profile"]["picks"]["value"][0]["context"] = apart();
            step["value"]["axis"]["inputs"] = json!([{"reference": {"kind": "picks",
                "value": {"at": {"kind": "input"}, "picks": {"kind": "named", "value": [pick]}}}}]);
            step
        };
        assert!(placed(&options(turn(apart()), &[]), OPTION));
        assert!(!placed(&options(turn(Value::Null), &[]), OPTION));
        let doubt = omitted("the component that holds a selection of the feature");
        assert!(!placed(&options(turn(apart()), &[doubt]), OPTION));
    }

    #[test]
    fn the_sketch_lines_of_a_split_follow_the_same_rule() {
        let line = json!({"kind": "sketch_entity", "value": "test:design:sketch-entity#10"});
        let split = json!({"kind": "split", "value": {"mode": {"kind": "by_tools",
            "tools": {"kind": "geometry", "tools": {"at": {"kind": "input"},
                "picks": {"kind": "named", "value": [
                    {"target": line, "context": apart()}]}}}},
            "native_options": {}, "source_settings": {}}});
        assert!(placed(&options(split.clone(), &[]), TOOL_OPTION));
        let doubt = omitted("the component that holds a selection of the feature");
        assert!(!placed(&options(split, &[doubt]), TOOL_OPTION));
    }
}
