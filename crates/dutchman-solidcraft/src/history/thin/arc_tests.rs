//! One-sided thin walls along a line and an arc, from the source's sketch rows to the written side.
use std::f64::consts::FRAC_PI_2;

use serde_json::{json, Value};

use super::super::{sketch, Context};
use super::{map, runs_clockwise};

fn row(id: &str, geometry: Value) -> Value {
    json!({"id": id, "sketch": "s", "construction": false, "geometry": geometry})
}

/// A line along x to (10, 0), and the half circle of radius 5 about (10, `middle`) that runs on
/// from there, from the angle `start` to `end`.
fn hook(middle: f64, start: f64, end: f64) -> Value {
    json!({"sketch_entities": [
        row("line", json!({"kind": "line",
            "start": {"u": 0.0, "v": 0.0}, "end": {"u": 10.0, "v": 0.0}})),
        row("arc", json!({"kind": "arc", "center": {"u": 10.0, "v": middle}, "radius": 5.0,
            "start_angle": start, "end_angle": end})),
    ]})
}

/// What a wall on the `side` of the curves `picks` of `model`, in that order, is written as.
fn written(model: &Value, picks: &[&str], side: &str) -> Result<Value, String> {
    let picks: Vec<Value> = picks
        .iter()
        .map(|id| json!({"target": {"kind": "sketch_entity", "value": id}}))
        .collect();
    let literal = |value: Value| json!({"kind": "literal", "value": value});
    let design = json!({"features": [{"id": "f", "definition": {"operation": {
        "kind": "extrude", "value": {
            "origin": {"kind": "profile_plane"},
            "direction": {"kind": "profile_normal", "reversed": literal(json!(false))},
            "span": {"kind": "between", "start": {"kind": "at_origin"},
                "end": {"kind": "amount", "value": literal(json!(5.0))}},
            "output": {"boolean": {"kind": "new_body"}, "body": {"kind": "thin",
                "thickness": {"kind": "one_side", "value": {
                    "side": {"kind": side}, "value": literal(json!(1.0))}}}},
            "profile": {"at": {"kind": "input"}, "picks": {"kind": "named", "value": picks}},
            "source_settings": {}}}}}]});
    let mut ctx = Context::testing(model);
    ctx.design = &design;
    let frame = ([0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
    let entities = model["sketch_entities"].as_array().unwrap();
    let (_, mapped) = sketch::synthesized(1, "Hook", frame, entities).unwrap();
    ctx.sketches.insert("s".to_owned(), mapped);
    map(&json!({"id": "f"}), &ctx).map(|thin| thin.unwrap().thin["side"].clone())
}

#[test]
fn a_wall_along_a_line_and_an_arc_is_written_for_the_way_they_bend() {
    // The arc runs on up from the line in its own sense, or down against it.
    let up = hook(5.0, -FRAC_PI_2, FRAC_PI_2);
    let down = hook(-5.0, -FRAC_PI_2, FRAC_PI_2);
    for (model, picks, left, right) in [
        (&up, ["line", "arc"], "inside", "outside"),
        (&down, ["line", "arc"], "outside", "inside"),
        // Along the arc first, the second chain runs the other way.
        (&up, ["arc", "line"], "inside", "outside"),
        (&down, ["arc", "line"], "inside", "outside"),
    ] {
        assert_eq!(written(model, &picks, "left").unwrap(), left, "{picks:?}");
        assert_eq!(written(model, &picks, "right").unwrap(), right, "{picks:?}");
    }
}

#[test]
fn an_arc_stated_clockwise_gives_no_left_or_right() {
    let clockwise = hook(-5.0, FRAC_PI_2, -FRAC_PI_2);
    for side in ["left", "right"] {
        let why = written(&clockwise, &["line", "arc"], side).unwrap_err();
        assert!(why.contains("counterclockwise arcs"), "{why}");
    }
    // A side stated by the bend itself needs no direction.
    assert_eq!(
        written(&clockwise, &["line", "arc"], "inside").unwrap(),
        "inside"
    );
}

#[test]
fn an_arc_runs_clockwise_where_its_end_angle_is_the_smaller() {
    let model = hook(5.0, -FRAC_PI_2, FRAC_PI_2);
    let ctx = Context::testing(&model);
    assert!(!runs_clockwise(&ctx, "arc"));
    assert!(!runs_clockwise(&ctx, "line"));
    assert!(!runs_clockwise(&ctx, "missing"));
    let model = hook(5.0, FRAC_PI_2, -FRAC_PI_2);
    assert!(runs_clockwise(&Context::testing(&model), "arc"));
}
