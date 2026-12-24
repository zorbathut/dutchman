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
use super::primitive_frame::{cross, dot, field, minus, unit, Vector};
use super::profile_frame::{moved, named, turned};
use crate::placement::{Placement3x4, IDENTITY};

/// Why a step stops whose axis can be in the coordinates of either component.
pub(super) const UNCERTAIN: &str = "it uses a sketch of another component, and the design doesn't state which component's coordinates its axis is in";

/// Why a step stops whose axis lies in a sketch the part doesn't hold.
pub(super) const LACKING: &str = "its axis is a line of another component's sketch, and that sketch couldn't be brought into this part";

/// Why a part turn stops whose profile and axis moved apart, when the two don't show which way it
/// goes.
pub(super) const APART: &str = "its profile and its axis belong to different components, and where they are now doesn't show the direction it turns in";

/// Why a step stops whose sketch the part holds away from where it was.
pub(super) const ELSEWHERE: &str = "it uses a sketch of another component, and that sketch was at another place when the step was made";

/// The farthest a point can lie from the axis and be taken as on it, in millimeters, and the
/// largest cosine between an axis and the normal of a plane it is parallel to.
const NEAR: f64 = 1e-6;

/// What becomes of the axis of a revolve.
#[derive(Clone, Copy)]
struct Change {
    by: Placement3x4,
    /// Whether it runs the other way than the movement takes it.
    turned_round: bool,
}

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
            Ok(Some(change)) => {
                move_axis(&mut definition, &change).ok_or("a revolve's axis is malformed")?;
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

/// The sketches the axis of the step `definition` is an unread line of, when it is a revolve. An
/// axis that names its line stops the step by itself when the part lacks the sketch.
pub(super) fn line_sketches(definition: &Value) -> BTreeSet<String> {
    let operation = definition.get("operation").unwrap_or(&Value::Null);
    if operation.get("kind").and_then(Value::as_str) != Some("revolve") {
        return BTreeSet::new();
    }
    let axis = operation.pointer("/value/axis").filter(|axis| solved(axis));
    axis.and_then(|axis| axis.get("inputs")?.as_array())
        .into_iter()
        .flatten()
        .filter_map(|input| input.pointer("/reference/value"))
        .flat_map(picks)
        .filter(|pick| pick.pointer("/target/kind").and_then(Value::as_str) == Some("native"))
        .filter_map(|pick| match home(pick, &BTreeMap::new(), &|_| false) {
            Home::Sketch(sketch) => Some(sketch.to_owned()),
            Home::Part | Home::Unknown => None,
        })
        .collect()
}

/// What changes of the axis of the revolve `operation`, `None` where it stays, or why the step
/// has to stop.
fn place<'a>(
    operation: &Value,
    source: &Design,
    away: &BTreeMap<&str, &'a Placement3x4>,
    held: &BTreeSet<&str>,
    sketch_of: &BTreeMap<&str, &str>,
    sketches: &Sketches<'_>,
    in_place: bool,
) -> Result<Option<Change>, &'static str> {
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
    if in_place {
        // The faces show the profile and the axis where they are stated, and one has moved.
        return Err(ELSEWHERE);
    }
    let certain = lines.iter().all(|line| match line {
        Home::Sketch(sketch) => held.contains(*sketch),
        Home::Part => true,
        Home::Unknown => false,
    });
    let first = lines.first().filter(|_| certain).ok_or(UNCERTAIN)?;
    let line = by(first);
    if !lines.iter().all(|other| same(by(other), line)) {
        return Err(UNCERTAIN);
    }
    let together = profile.iter().all(|by| same(*by, line));
    let turned_round = !together && !turns_alike_both_ways(operation, source) && {
        let sketch = profile.first().copied().flatten();
        if !profile.iter().all(|by| same(*by, sketch)) {
            return Err(APART);
        }
        let (sketch, line) = (sketch.unwrap_or(&IDENTITY), line.unwrap_or(&IDENTITY));
        turns_round(operation, source, sketch_of, sketch, line).ok_or(APART)?
    };
    Ok((line.is_some() || turned_round).then(|| Change {
        by: line.copied().unwrap_or(IDENTITY),
        turned_round,
    }))
}

/// Whether a part turn has to go about its axis the other way once its profile has moved by
/// `sketch` and its axis by `line`.
///
/// The source states the side of the profile the turn starts to, and the reader directs the axis
/// by the side of it the profile lies on, as the two are stated. So the profile has to lie on the
/// same side of the axis after the move. `None` where it doesn't lie on one side.
fn turns_round(
    operation: &Value,
    source: &Design,
    sketch_of: &BTreeMap<&str, &str>,
    sketch: &Placement3x4,
    line: &Placement3x4,
) -> Option<bool> {
    let axis = operation.get("axis")?;
    let configured = axis.get("resolved_in").and_then(Value::as_object);
    if configured.is_some_and(|lines| !lines.is_empty()) {
        return None;
    }
    let resolved = axis.get("resolved")?;
    let (origin, direction) = (field(resolved, "origin")?, field(resolved, "direction")?);
    let (normal, points) = profile_points(operation.get("profile")?, source, sketch_of)?;
    let stated = side(origin, unit(direction)?, normal, &points)?;
    let carried: Vec<Vector> = points.iter().map(|point| moved(*point, sketch)).collect();
    let there = side(
        moved(origin, line),
        unit(turned(direction, line))?,
        unit(turned(normal, sketch))?,
        &carried,
    )?;
    Some(stated != there)
}

/// The side of the axis all `points` lie on that aren't on it, in the plane square to `normal`.
/// `None` for an axis that isn't parallel to the plane, or for points on both sides or on neither.
fn side(origin: Vector, axis: Vector, normal: Vector, points: &[Vector]) -> Option<bool> {
    if dot(axis, normal).abs() > NEAR {
        return None;
    }
    let across = cross(normal, axis);
    let mut found = None;
    for point in points {
        let offset = dot(minus(*point, origin), across);
        if offset.abs() <= NEAR {
            continue;
        }
        if *found.get_or_insert(offset > 0.0) != (offset > 0.0) {
            return None;
        }
    }
    found
}

/// The normal of the sketch the profile takes its curves from, and the ends of those lines and
/// arcs and the centers of the circles, as the source states them. `None` unless the curves are
/// known and in one sketch.
fn profile_points(
    profile: &Value,
    source: &Design,
    sketch_of: &BTreeMap<&str, &str>,
) -> Option<(Vector, Vec<Vector>)> {
    let mut wanted = BTreeSet::new();
    let mut sketches = BTreeSet::new();
    let mut whole = false;
    for pick in picks(profile) {
        let target = pick.get("target")?;
        let value = target.get("value")?;
        match target.get("kind")?.as_str()? {
            "sketch" => {
                sketches.insert(value.as_str()?);
                whole = true;
            }
            "sketch_region" => {
                sketches.insert(value.get("sketch")?.as_str()?);
                named(value.get("region")?, &mut wanted);
            }
            "sketch_entity" => {
                let curve = value.as_str()?;
                sketches.insert(sketch_of.get(curve).copied()?);
                wanted.insert(curve.to_owned());
            }
            _ => return None,
        }
    }
    let id = sketches.pop_first().filter(|_| sketches.is_empty())?;
    let sketch = source.sketches.iter().find(|row| row.id.as_str() == id)?;
    let plane = serde_json::to_value(&sketch.plane).ok()?;
    let frame = plane.get("resolved")?;
    let origin = field(frame, "origin")?;
    let x = unit(field(frame, "x_axis")?)?;
    let y = unit(field(frame, "y_axis")?)?;
    let [[ox, oy, oz], [xx, xy, xz], [yx, yy, yz]] = [origin, x, y];
    let at = |[u, v]: [f64; 2]| {
        [
            ox + u * xx + v * yx,
            oy + u * xy + v * yy,
            oz + u * xz + v * yz,
        ]
    };
    let mut points = Vec::new();
    for entity in &source.sketch_entities {
        if entity.sketch.as_str() != id || !(whole || wanted.contains(entity.id.as_str())) {
            continue;
        }
        // No profile uses construction geometry. Point entities, such as the ends of its lines,
        // give no points below.
        if whole && entity.construction == Some(true) {
            continue;
        }
        let row = serde_json::to_value(entity).ok()?;
        points.extend(curve_points(row.get("definition")?)?.into_iter().map(at));
    }
    Some((unit(cross(x, y))?, points))
}

/// The points of a sketch curve that show the side of an axis it lies on. None for a curve of
/// another kind, and `None` for one that can't be read.
fn curve_points(definition: &Value) -> Option<Vec<[f64; 2]>> {
    let stated = definition.get("value")?;
    let geometry = match definition.get("kind")?.as_str()? {
        "free" => stated,
        _ => stated.get("solved")?,
    };
    let value = geometry.get("value")?;
    let at = |key: &str| {
        let point = value.get(key)?;
        Some([point.get("u")?.as_f64()?, point.get("v")?.as_f64()?])
    };
    Some(match geometry.get("kind")?.as_str()? {
        "line" => vec![at("start")?, at("end")?],
        "circle" => vec![at("center")?],
        "arc" => {
            let [u, v] = at("center")?;
            let radius = value.get("radius")?.as_f64()?;
            let end = |key: &str| {
                let (sin, cos) = value.get(key)?.as_f64()?.sin_cos();
                Some([u + radius * cos, v + radius * sin])
            };
            vec![end("start")?, end("end")?]
        }
        _ => Vec::new(),
    })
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
    let limit = |path: &str| {
        operation
            .pointer(path)
            .and_then(|limit| turn(limit, source))
    };
    match operation.pointer("/span/kind").and_then(Value::as_str) {
        Some("symmetric") => operation.pointer("/span/limit").is_none_or(Value::is_null),
        Some("between") => {
            limit("/span/start")
                .zip(limit("/span/end"))
                .is_some_and(|(start, end)| {
                    (start - end).abs() <= 1e-9
                        || ((start + end).abs() - std::f64::consts::TAU).abs() <= 1e-9
                })
        }
        _ => false,
    }
}

/// How far a revolve turns to the side of `limit`, when that is a stated angle.
fn turn(limit: &Value, source: &Design) -> Option<f64> {
    match limit.get("kind")?.as_str()? {
        "at_origin" => Some(0.0),
        "amount" => {
            let value = limit.pointer("/value/value")?;
            match limit.pointer("/value/kind")?.as_str()? {
                "literal" => value.as_f64(),
                "parameter" => {
                    let id = value.as_str()?;
                    let row = source.parameters.iter().find(|row| row.id.as_str() == id)?;
                    serde_json::to_value(&row.value)
                        .ok()?
                        .get("value")?
                        .as_f64()
                }
                _ => None,
            }
        }
        _ => None,
    }
}

/// Moves the solved axis of a step's `definition`. A step without one stays as it is.
fn move_axis(definition: &mut Value, change: &Change) -> Option<()> {
    let Change { by, turned_round } = change;
    let Some(axis) = definition
        .pointer_mut("/operation/value/axis")
        .and_then(Value::as_object_mut)
    else {
        return Some(());
    };
    let xyz = |[x, y, z]: Vector| json!({"x": x, "y": y, "z": z});
    let carry = |axis: &mut Value| {
        let origin = moved(field(axis, "origin")?, by);
        let mut direction = unit(turned(field(axis, "direction")?, by))?;
        if *turned_round {
            // Zero minus a zero is a plain zero.
            direction = direction.map(|n| 0.0 - n);
        }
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
        // A part turn goes to the same side of its profile's plane, wherever the two moved.
        let part = revolve(Some(line(2)), PART_TURN);
        assert_eq!(followed(&part, &[(1, TURNED), (2, TURNED)], false), moved);
        assert_eq!(followed(&part, &[(1, SHIFTED)], false), Ok(STATED));
        assert_eq!(followed(&part, &[(2, TURNED)], false), moved);
        assert_eq!(followed(&part, &[(1, SHIFTED), (2, TURNED)], false), moved);
        // The profile lands on the other side of the axis.
        assert_eq!(
            followed(&part, &[(1, HALF)], false),
            Ok(([0.0; 3], [0.0, -1.0, 0.0]))
        );
    }

    #[test]
    fn a_part_turn_stops_where_its_direction_is_not_shown() {
        let mut across = IDENTITY;
        across[0][3] = -5.0;
        // The axis is square to the sketch.
        let tilted = [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 0.0, -1.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
        ];
        for by in [across, tilted] {
            let part = revolve(Some(line(2)), PART_TURN);
            assert_eq!(followed(&part, &[(1, by)], false), Err(APART));
            // One that goes as far to both sides has no direction.
            let mut wire = serde_json::to_value(&part).unwrap();
            wire["features"][0]["definition"]["operation"]["value"]["span"]["start"] =
                json!({"kind": "amount", "value": {"kind": "literal", "value": PART_TURN}});
            let both: Design = serde_json::from_value(wire).unwrap();
            assert_eq!(followed(&both, &[(1, by)], false), Ok(STATED));
        }
    }

    #[test]
    fn construction_lines_across_the_axis_do_not_hide_the_side_of_the_profile() {
        let part = revolve(Some(line(2)), PART_TURN);
        let mut wire = serde_json::to_value(&part).unwrap();
        let entities = wire["sketch_entities"].as_array_mut().unwrap();
        let mut across = entities[0].clone();
        across["id"] = json!("test:design:sketch-entity#across");
        across["sketch"] = json!(design::sketch_id(1));
        across["definition"]["value"]["value"] =
            json!({"start": {"u": -5.0, "v": 2.0}, "end": {"u": 5.0, "v": 2.0}});
        entities.push(across);
        for (construction, expected) in [(true, Ok(STATED)), (false, Err(APART))] {
            let mut wire = wire.clone();
            let entities = wire["sketch_entities"].as_array_mut().unwrap();
            entities.last_mut().unwrap()["construction"] = json!(construction);
            let source: Design = serde_json::from_value(wire).unwrap();
            assert_eq!(followed(&source, &[(1, SHIFTED)], false), expected);
        }
    }

    #[test]
    fn only_an_unread_axis_line_names_its_sketch() {
        let within = picked(&json!({"kind": "native", "value": {
            "within": {"kind": "sketch", "value": design::sketch_id(1)}}}));
        let origin = picked(&json!({"kind": "principal", "value": {"entity": "y_axis"}}));
        for (pick, expected) in [
            (within, Some(design::sketch_id(1))),
            (line(2), None),
            (origin, None),
        ] {
            let source = revolve(Some(pick), PART_TURN);
            let row = serde_json::to_value(&source.features[0].definition).unwrap();
            assert_eq!(line_sketches(&row), expected.into_iter().collect());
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
        assert_eq!(followed(&part, &[(1, SHIFTED)], false), Ok(STATED));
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
    fn a_step_the_faces_show_in_place_stops_when_a_sketch_of_it_moves() {
        let source = revolve(Some(line(2)), std::f64::consts::TAU);
        for sketch in [1, 2] {
            let carried = [(sketch, SHIFTED)];
            assert_eq!(followed(&source, &carried, true), Err(ELSEWHERE));
        }
        assert_eq!(followed(&source, &[], true), Ok(STATED));
    }
}
