//! The axis of a revolve whose sketches a part takes over from another component.
//!
//! The solved axis of a revolve is in the coordinates of whatever it was picked from: a line of a
//! sketch is in the coordinates of the sketch's component, also when another component makes the
//! step, while an origin axis or an edge or face of the part is in the part's own. Moving a
//! sketch into the part therefore moves the axes drawn in it, by the same movement, and no other.
//! A step where that isn't certain stops.

use std::collections::{BTreeMap, BTreeSet};

use cadmpeg_ir::design::feature::FeatureOperation;
use cadmpeg_ir::document::Design;
use serde_json::{json, Value};

use super::poses::close;
use super::primitive_frame::{field, unit, Vector};
use super::profile_frame::{moved, turned, turns_fully};
use crate::placement::{Placement3x4, IDENTITY};

/// Why a step stops whose axis can be in the coordinates of either component.
pub(super) const UNCERTAIN: &str = "it uses a sketch of another component, and the design doesn't state which component's coordinates its axis is in";

/// Why a part turn stops whose profile and axis moved apart: its direction was read from the two
/// as if they had the same coordinates.
pub(super) const APART: &str = "its profile and its axis belong to different components, so the direction it turns in isn't certain, which is not supported yet";

/// Why a step stops whose sketch the part holds away from where its axis was.
pub(super) const ELSEWHERE: &str = "its axis is a line of another component's sketch, and that sketch was at another place when the step was made";

/// What a pick lies in.
enum Home<'a> {
    Sketch(&'a str),
    /// The part itself, whose coordinates are also those of the step.
    Part,
    Unknown,
}

/// What the axes of a slice are looked up in.
pub(super) struct Sketches<'a> {
    /// The movement of each sketch the part takes over.
    pub carried: &'a BTreeMap<String, Placement3x4>,
    /// The steps the faces of the part's body show at their own coordinates, axis included.
    pub in_place: &'a BTreeSet<String>,
    /// Whether an edge or face belongs to the part.
    pub own: &'a dyn Fn(&str) -> bool,
}

/// Moves the axis of every revolve in `slice` with the sketch it lies in. Returns the steps whose
/// axis has no certain place in the part, with why. `slice` holds its sketches already, and the
/// axes as `source` states them.
pub(super) fn follow(
    slice: &mut Design,
    source: &Design,
    sketches: &Sketches<'_>,
) -> Result<BTreeMap<String, &'static str>, String> {
    let away: BTreeMap<&str, &Placement3x4> = sketches
        .carried
        .iter()
        .filter(|(_, by)| !close(by, &IDENTITY))
        .map(|(sketch, by)| (sketch.as_str(), by))
        .collect();
    let mut refused = BTreeMap::new();
    if away.is_empty() {
        return Ok(refused);
    }
    let held: BTreeSet<&str> = slice.sketches.iter().map(|row| row.id.as_str()).collect();
    let sketch_of: BTreeMap<&str, &str> = source
        .sketch_entities
        .iter()
        .map(|entity| (entity.id.as_str(), entity.sketch.as_str()))
        .collect();
    for feature in &mut slice.features {
        if !matches!(feature.definition.operation, FeatureOperation::Revolve(_)) {
            continue;
        }
        let mut definition =
            serde_json::to_value(&feature.definition).map_err(|err| err.to_string())?;
        let Some(operation) = definition.pointer("/operation/value") else {
            continue;
        };
        let place = place(
            operation,
            source,
            &away,
            &held,
            &sketch_of,
            sketches,
            sketches.in_place.contains(feature.id.as_str()),
        );
        match place {
            Ok(None) => {}
            Ok(Some(by)) => {
                move_axis(&mut definition, by).ok_or("a revolve's axis is malformed")?;
                feature.definition =
                    serde_json::from_value(definition).map_err(|err| err.to_string())?;
            }
            Err(why) => {
                refused.insert(feature.id.as_str().to_owned(), why);
            }
        }
    }
    Ok(refused)
}

/// The movement of the axis of the revolve `operation`, `None` where it stays, or why the step
/// has to stop.
fn place<'a>(
    operation: &Value,
    source: &Design,
    away: &BTreeMap<&str, &'a Placement3x4>,
    held: &BTreeSet<&str>,
    sketch_of: &BTreeMap<&str, &str>,
    sketches: &Sketches<'_>,
    in_place: bool,
) -> Result<Option<&'a Placement3x4>, &'static str> {
    let Some(axis) = operation.get("axis").filter(|axis| solved(axis)) else {
        return Ok(None);
    };
    let by = |home: &Home<'_>| match home {
        Home::Sketch(sketch) => away.get(*sketch).copied(),
        Home::Part | Home::Unknown => None,
    };
    let homes = |selection: &Value| -> Vec<Option<&'a Placement3x4>> {
        picks(selection)
            .into_iter()
            .map(|pick| by(&home(pick, sketch_of, sketches.own)))
            .collect()
    };
    let profile = operation.get("profile").map(homes).unwrap_or_default();
    // An input that isn't a pick, or whose picks weren't read, has no home.
    let mut lines = Vec::new();
    let inputs = axis.get("inputs").and_then(Value::as_array);
    for input in inputs.into_iter().flatten() {
        let picked = input
            .get("reference")
            .filter(|row| row.get("kind").and_then(Value::as_str) == Some("picks"))
            .and_then(|row| row.get("value"))
            .map(picks)
            .unwrap_or_default();
        if picked.is_empty() {
            lines.push(Home::Unknown);
        }
        lines.extend(
            picked
                .into_iter()
                .map(|pick| home(pick, sketch_of, sketches.own)),
        );
    }
    if !profile
        .iter()
        .copied()
        .chain(lines.iter().map(by))
        .any(|by| by.is_some())
    {
        return Ok(None);
    }
    let axis = if in_place {
        // The faces show the axis where it is stated, whatever it was picked from.
        if lines.iter().any(|line| by(line).is_some()) {
            return Err(ELSEWHERE);
        }
        None
    } else {
        let certain = lines.iter().all(|line| match line {
            Home::Sketch(sketch) => held.contains(*sketch),
            Home::Part => true,
            Home::Unknown => false,
        });
        let first = lines.first().filter(|_| certain).ok_or(UNCERTAIN)?;
        let first = by(first);
        if !lines.iter().all(|line| same(by(line), first)) {
            return Err(UNCERTAIN);
        }
        first
    };
    if !turns_alike_both_ways(operation, source) && !profile.iter().all(|by| same(*by, axis)) {
        return Err(APART);
    }
    Ok(axis)
}

/// Whether the construction `axis` states a line.
fn solved(axis: &Value) -> bool {
    axis.get("resolved").is_some_and(|line| !line.is_null())
        || axis
            .get("resolved_in")
            .and_then(Value::as_object)
            .is_some_and(|lines| !lines.is_empty())
}

fn same(a: Option<&Placement3x4>, b: Option<&Placement3x4>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => close(a, b),
        (None, None) => true,
        _ => false,
    }
}

/// The picks of a selection. Those of a rule are the ones it starts from.
fn picks(selection: &Value) -> Vec<&Value> {
    let Some(picks) = selection.get("picks") else {
        return Vec::new();
    };
    let value = picks.get("value");
    match picks.get("kind").and_then(Value::as_str) {
        Some("named") => value
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .collect(),
        Some("rule") => value
            .and_then(|rule| rule.get("terms"))
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|term| term.get("seeds").and_then(Value::as_array))
            .flatten()
            .collect(),
        _ => Vec::new(),
    }
}

fn home<'a>(
    pick: &'a Value,
    sketch_of: &BTreeMap<&str, &'a str>,
    own: &dyn Fn(&str) -> bool,
) -> Home<'a> {
    if pick.get("context").is_some_and(|value| !value.is_null()) {
        return Home::Unknown;
    }
    let value = pick.pointer("/target/value").unwrap_or(&Value::Null);
    let sketch = |id: Option<&'a str>| id.map_or(Home::Unknown, Home::Sketch);
    match pick.pointer("/target/kind").and_then(Value::as_str) {
        Some("sketch") => sketch(value.as_str()),
        Some("sketch_entity") => sketch(value.as_str().and_then(|id| sketch_of.get(id)).copied()),
        Some("sketch_region" | "sketch_loop_region" | "sketch_frame") => {
            sketch(value.get("sketch").and_then(Value::as_str))
        }
        // The origin of the step's own component.
        Some("principal") if value.get("container").is_none_or(Value::is_null) => Home::Part,
        Some("native" | "entity") => {
            let within = value.get("within").filter(|within| !within.is_null());
            if let Some(within) = within {
                let named = within.get("kind").and_then(Value::as_str) == Some("sketch");
                return sketch(
                    within
                        .get("value")
                        .and_then(Value::as_str)
                        .filter(|_| named),
                );
            }
            // An edge or face can also belong to another component.
            let entities = pick.get("resolved").and_then(Value::as_array);
            let ours = entities.is_some_and(|rows| {
                !rows.is_empty()
                    && rows
                        .iter()
                        .all(|row| row.get("value").and_then(Value::as_str).is_some_and(own))
            });
            if ours {
                Home::Part
            } else {
                Home::Unknown
            }
        }
        _ => Home::Unknown,
    }
}

/// Whether a revolve makes the same shape about its axis turned round: a full turn, or one that
/// goes equally far to both sides.
fn turns_alike_both_ways(operation: &Value, source: &Design) -> bool {
    let text = |path: &str| operation.pointer(path).and_then(Value::as_str);
    match text("/span/kind") {
        Some("symmetric") => operation.pointer("/span/limit").is_none_or(Value::is_null),
        Some("between") => {
            let literal = text("/span/start/kind") == Some("at_origin")
                && text("/span/end/kind") == Some("amount")
                && text("/span/end/value/kind") == Some("literal")
                && operation
                    .pointer("/span/end/value/value")
                    .and_then(Value::as_f64)
                    .is_some_and(|angle| (angle.abs() - std::f64::consts::TAU).abs() <= 1e-9);
            literal || turns_fully(operation, source)
        }
        _ => false,
    }
}

/// Moves the solved axis of a step's `definition` by `by`. A step without one stays as it is.
fn move_axis(definition: &mut Value, by: &Placement3x4) -> Option<()> {
    let Some(axis) = definition
        .pointer_mut("/operation/value/axis")
        .and_then(Value::as_object_mut)
    else {
        return Some(());
    };
    let xyz = |[x, y, z]: Vector| json!({"x": x, "y": y, "z": z});
    let carry = |axis: &mut Value| {
        let origin = moved(field(axis, "origin")?, by);
        let direction = unit(turned(field(axis, "direction")?, by))?;
        let fields = axis.as_object_mut()?;
        fields.insert("origin".to_owned(), xyz(origin));
        fields.insert("direction".to_owned(), xyz(direction));
        Some(())
    };
    if let Some(resolved) = axis.get_mut("resolved").filter(|axis| !axis.is_null()) {
        carry(resolved)?;
    }
    let configured = axis.get_mut("resolved_in").and_then(Value::as_object_mut);
    for resolved in configured.into_iter().flat_map(|rows| rows.values_mut()) {
        carry(resolved)?;
    }
    Some(())
}

#[cfg(test)]
#[allow(clippy::indexing_slicing)]
mod tests {
    use super::*;
    use crate::design_history::tests as design;

    const SHIFTED: Placement3x4 = [
        [1.0, 0.0, 0.0, 30.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 5.0],
    ];
    /// Moved 8 mm along x and turned a quarter turn about z.
    const TURNED: Placement3x4 = [
        [0.0, -1.0, 0.0, 8.0],
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
    ];
    /// Half a turn about z, which takes the line x = 0 to itself, the other way round.
    const HALF: Placement3x4 = [
        [-1.0, 0.0, 0.0, 0.0],
        [0.0, -1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
    ];
    const PART_TURN: f64 = 1.5;

    fn picked(target: &Value) -> Value {
        json!({"target": target,
            "native": {"codec": "f3d", "value": {"kind": "integers", "value": [7]}}})
    }

    /// The side of sketch `n` on its y axis.
    fn line(n: u32) -> Value {
        picked(&json!({"kind": "sketch_entity",
            "value": format!("test:design:sketch-entity#{n}3")}))
    }

    /// A revolve of sketch 1 by `angle` about y at x = 0, which `pick` names.
    fn revolve(pick: Option<Value>, angle: f64) -> Design {
        let mut operation = design::revolve(1, design::blind(angle));
        if let Some(pick) = pick {
            operation["value"]["axis"]["inputs"] = json!([{
                "role": {"subject": "whole", "relation": {"kind": "coincident"}},
                "reference": {"kind": "picks", "value": {"at": {"kind": "input"},
                    "picks": {"kind": "named", "value": [pick]}}}}]);
        }
        design::design_only(
            vec![design::feature(1, "Revolve", operation)],
            vec![design::square_sketch(1, 1), design::square_sketch(2, 1)],
            None,
        )
        .design
    }

    /// The axis of the revolve of `source` in a part that takes over each sketch of `carried` by
    /// its movement, or why the step stops. `shown` is whether the faces show the step in place.
    fn followed(
        source: &Design,
        carried: &[(u32, Placement3x4)],
        shown: bool,
    ) -> Result<(Vector, Vector), &'static str> {
        let carried = carried
            .iter()
            .map(|(n, by)| (design::sketch_id(*n), *by))
            .collect();
        let in_place = shown
            .then(|| design::feature_id(1))
            .into_iter()
            .collect::<BTreeSet<_>>();
        let mut slice = source.clone();
        let sketches = Sketches {
            carried: &carried,
            in_place: &in_place,
            own: &|entity| entity == "ours",
        };
        let refused = follow(&mut slice, source, &sketches).unwrap();
        if let Some(why) = refused.values().next() {
            return Err(why);
        }
        let row = serde_json::to_value(&slice.features[0].definition).unwrap();
        let axis = &row["operation"]["value"]["axis"]["resolved"];
        Ok((
            field(axis, "origin").unwrap(),
            field(axis, "direction").unwrap(),
        ))
    }

    const STATED: (Vector, Vector) = ([0.0; 3], [0.0, 1.0, 0.0]);

    #[test]
    fn a_revolve_axis_moves_once_with_the_sketch_it_lies_in() {
        let source = revolve(Some(line(1)), PART_TURN);
        for (by, axis) in [
            (SHIFTED, ([30.0, 0.0, 5.0], [0.0, 1.0, 0.0])),
            (TURNED, ([8.0, 0.0, 0.0], [-1.0, 0.0, 0.0])),
            (HALF, ([0.0; 3], [0.0, -1.0, 0.0])),
        ] {
            assert_eq!(followed(&source, &[(1, by)], false), Ok(axis));
        }
    }

    #[test]
    fn a_line_known_only_by_its_sketch_moves_with_that_sketch() {
        let within = picked(&json!({"kind": "native", "value": {
            "within": {"kind": "sketch", "value": design::sketch_id(1)}}}));
        assert_eq!(
            followed(&revolve(Some(within), PART_TURN), &[(1, SHIFTED)], false),
            Ok(([30.0, 0.0, 5.0], [0.0, 1.0, 0.0]))
        );
    }

    #[test]
    fn a_step_whose_sketch_stays_is_not_touched() {
        let mut nearly = IDENTITY;
        nearly[0][3] = 1e-9;
        for pick in [Some(line(1)), None] {
            let source = revolve(pick, PART_TURN);
            for carried in [&[][..], &[(1, IDENTITY)], &[(1, nearly)]] {
                assert_eq!(followed(&source, carried, false), Ok(STATED));
            }
        }
        // Another sketch of the part moves, which this step doesn't use.
        let source = revolve(Some(line(1)), PART_TURN);
        assert_eq!(followed(&source, &[(2, SHIFTED)], false), Ok(STATED));
    }

    #[test]
    fn an_axis_from_a_second_sketch_moves_with_that_one() {
        let full = revolve(Some(line(2)), std::f64::consts::TAU);
        let moved = Ok(([8.0, 0.0, 0.0], [-1.0, 0.0, 0.0]));
        assert_eq!(followed(&full, &[(2, TURNED)], false), moved);
        assert_eq!(followed(&full, &[(1, SHIFTED), (2, TURNED)], false), moved);
        assert_eq!(followed(&full, &[(1, SHIFTED)], false), Ok(STATED));
        // The side a part turn goes to was read before the two sketches moved apart.
        let part = revolve(Some(line(2)), PART_TURN);
        assert_eq!(followed(&part, &[(1, TURNED), (2, TURNED)], false), moved);
        for carried in [
            &[(1, SHIFTED)][..],
            &[(2, TURNED)],
            &[(1, SHIFTED), (2, TURNED)],
        ] {
            assert_eq!(followed(&part, carried, false), Err(APART));
        }
    }

    #[test]
    fn an_axis_of_the_part_itself_stays() {
        let origin = picked(&json!({"kind": "principal", "value": {"entity": "y_axis"}}));
        let mut edge = picked(&json!({"kind": "native", "value": {}}));
        edge["resolved"] = json!([{"kind": "edge", "value": "ours"}]);
        let sketch_of = BTreeMap::new();
        let own = |entity: &str| entity == "ours";
        assert!(matches!(home(&edge, &sketch_of, &own), Home::Part));
        edge["resolved"][0]["value"] = json!("theirs");
        assert!(matches!(home(&edge, &sketch_of, &own), Home::Unknown));

        let full = revolve(Some(origin.clone()), std::f64::consts::TAU);
        assert_eq!(followed(&full, &[(1, SHIFTED)], false), Ok(STATED));
        let part = revolve(Some(origin), PART_TURN);
        assert_eq!(followed(&part, &[(1, SHIFTED)], false), Err(APART));
    }

    #[test]
    fn an_axis_in_unknown_coordinates_stops_the_step() {
        let edge = picked(&json!({"kind": "native", "value": {}}));
        for pick in [None, Some(edge)] {
            let source = revolve(pick, std::f64::consts::TAU);
            assert_eq!(followed(&source, &[(1, SHIFTED)], false), Err(UNCERTAIN));
        }
    }

    #[test]
    fn an_axis_the_faces_show_in_place_does_not_move() {
        let source = revolve(Some(line(2)), std::f64::consts::TAU);
        assert_eq!(followed(&source, &[(2, SHIFTED)], true), Err(ELSEWHERE));
        assert_eq!(followed(&source, &[(1, SHIFTED)], true), Ok(STATED));
    }
}
