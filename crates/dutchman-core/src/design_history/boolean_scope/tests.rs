use super::super::parameters::Binder;
use super::super::sketch::Sketches;
use super::super::tests::{feature_id, sketch_id, square_sketch, whole_sketch};
use super::*;

const A: &str = "test:geometry:body#1";
const B: &str = "test:geometry:body#2";
const UNKNOWN: &str = "test:geometry:body#9";

fn lit(value: impl Into<Value>) -> Value {
    let value: Value = value.into();
    json!({"kind": "literal", "value": value})
}

/// Native picks that each resolve to one body.
fn picks(bodies: &[&str]) -> Value {
    let picks: Vec<Value> = bodies
        .iter()
        .zip(1..)
        .map(|(body, name): (_, u32)| {
            json!({"target": {"kind": "native", "value": {}},
                "native": {"codec": "test", "value": {"kind": "integers", "value": [name]}},
                "resolved": [{"kind": "body", "value": body}]})
        })
        .collect();
    json!({"kind": "selected", "at": {"kind": "input"},
        "picks": {"kind": "named", "value": picks}})
}

fn output(op: &str, targets: Value) -> Value {
    json!({"body": {"kind": "solid"},
        "boolean": {"kind": "apply", "op": {"kind": op}, "targets": targets}})
}

fn helix(start: Option<Value>) -> Value {
    let mut helix = json!({
        "placement": {"inputs": [], "after": [], "resolved_in": {}, "resolved": {
            "origin": {"x": 0.0, "y": 0.0, "z": 0.0}, "x_axis": {"x": 1.0, "y": 0.0, "z": 0.0},
            "y_axis": {"x": 0.0, "y": 1.0, "z": 0.0}, "z_axis": {"x": 0.0, "y": 0.0, "z": 1.0}}},
        "shape": {"kind": "helix", "value": {"law": {"kind": "pitch_turns",
            "value": {"pitch": lit(5.0), "turns": lit(2.0)}}}},
        "hand": lit("right")});
    if let Some(start) = start {
        helix["start"] = start;
    }
    helix
}

/// Each operation that reads a target list here, without its output.
fn operations() -> Vec<(&'static str, &'static str, Value)> {
    let mut section = whole_sketch(1);
    section["kind"] = json!("profile");
    let settings = |mut value: Value| {
        value["native_options"] = json!({});
        value["source_settings"] = json!({});
        value
    };
    let radius = |value: f64| json!({"kind": "radius", "value": lit(value)});
    let turn = lit(std::f64::consts::TAU);
    let primitive = |shape: Value| json!({"shape": shape});
    [
        (
            "sweep",
            "/value/shape/op",
            json!({"section": section, "path": whole_sketch(2), "controls": {}, "guides": [],
                "limits": {}}),
        ),
        (
            "helical_sweep",
            "/value/op",
            json!({"section": section, "helix": helix(None)}),
        ),
        (
            "helical_sweep",
            "/value/result/operation",
            json!({"section": {"kind": "generated", "placement": "center",
                    "shape": {"kind": "circle", "value": {"diameter": lit(2.0)}}},
                "helix": helix(Some(json!({"kind": "radius",
                    "radius": {"kind": "diameter", "value": lit(20.0)}})))}),
        ),
        (
            "primitive",
            "/value/op",
            primitive(json!({"kind": "sphere", "value": {"radius": radius(2.0)}})),
        ),
        (
            "primitive",
            "/value/op",
            primitive(json!({"kind": "torus", "value": {"radii": [radius(5.0), radius(1.0)]}})),
        ),
        (
            "primitive",
            "/value/op",
            primitive(json!({"kind": "box", "value": {"size": [lit(1.0), lit(2.0), lit(3.0)]}})),
        ),
        (
            "primitive",
            "/value/op",
            primitive(json!({"kind": "cylinder", "value": {"radius": radius(2.0),
                "height": lit(4.0), "angle": turn}})),
        ),
        (
            "primitive",
            "/value/op",
            primitive(
                json!({"kind": "cone", "value": {"radii": [radius(2.0), radius(1.0)],
                "height": lit(4.0), "angle": turn}}),
            ),
        ),
    ]
    .into_iter()
    .map(|(family, op, value)| (family, op, settings(value)))
    .collect()
}

/// Projects `operation` with `output` as the third feature, whose input holds `bodies`.
fn run(family: &str, operation: &Value, output: Value, bodies: &[&str]) -> Result<Value, String> {
    let mut operation = operation.clone();
    operation["output"] = output;
    let (first, mut entities) = square_sketch(1, 1);
    let (second, more) = square_sketch(2, 2);
    entities.extend(more);
    let operation = json!({"kind": family, "value": operation});
    let design = json!({"scopes": [{"definition": "part", "roots": ["root"]}],
        "containers": [{"kind": "ordered", "value": {"id": "root", "kind": "timeline", "members": [
            {"kind": "feature", "value": feature_id(1)},
            {"kind": "feature", "value": feature_id(2)},
            {"kind": "feature", "value": feature_id(3)}]}}],
        "features": [
            {"id": feature_id(1),
                "definition": {"operation": {"kind": "sketch", "value": sketch_id(1)}}},
            {"id": feature_id(2),
                "definition": {"operation": {"kind": "sketch", "value": sketch_id(2)}}},
            {"id": feature_id(3), "definition": {"operation": operation}}],
        "sketches": [first, second], "sketch_entities": entities});
    let mut plan = Plan::new(&design).unwrap();
    plan.input_topologies =
        vec![json!({"id": "input", "input_of": feature_id(3), "bodies": bodies})];
    super::super::ops::project(
        &operation,
        &feature_id(3),
        &plan,
        &Sketches::new(&design),
        &Binder::new(&design),
    )
    .map(|(row, _)| row)
}

#[test]
fn one_of_two_bodies_stays_the_target() {
    for (family, at, operation) in operations() {
        for op in ["join", "cut", "intersect"] {
            let row = run(family, &operation, output(op, picks(&[B])), &[A, B])
                .unwrap_or_else(|reason| panic!("{operation}: {reason}"));
            assert_eq!(row.pointer(at), Some(&json!(op)), "{row}");
            assert_eq!(
                row["value"]["targets"],
                json!({"kind": "historical", "value": {"state": "input", "bodies": [B]}}),
                "{row}"
            );
        }
    }
}

#[test]
fn every_body_is_the_unscoped_boolean() {
    for (family, at, operation) in operations() {
        for (named, held) in [(&[A][..], &[A][..]), (&[B, A], &[A, B])] {
            let listed = run(family, &operation, output("cut", picks(named)), held)
                .unwrap_or_else(|reason| panic!("{operation}: {reason}"));
            assert_eq!(listed.pointer(at), Some(&json!("cut")), "{listed}");
            assert!(listed["value"].get("targets").is_none(), "{listed}");
            let all = run(
                family,
                &operation,
                output("cut", json!({"kind": "all"})),
                held,
            )
            .unwrap_or_else(|reason| panic!("{operation}: {reason}"));
            assert_eq!(all, listed);
        }
    }
}

#[test]
fn a_body_the_input_does_not_hold_is_refused() {
    for (family, _, operation) in operations() {
        for named in [&[UNKNOWN][..], &[A, UNKNOWN]] {
            let reason = run(family, &operation, output("cut", picks(named)), &[A, B]).unwrap_err();
            assert!(
                reason.contains("names a body that this step's input does not hold"),
                "{operation}: {reason}"
            );
        }
        // The state names one body twice, so it can't tell which bodies a list leaves out.
        let reason = run(family, &operation, output("cut", picks(&[A])), &[A, A, B]).unwrap_err();
        assert!(
            reason.contains("repeats an identity"),
            "{operation}: {reason}"
        );
        // A list that was not read names no body at all.
        let mut unread = picks(&[A]);
        unread["picks"] = json!({"kind": "unread"});
        assert!(run(family, &operation, output("cut", unread), &[A, B]).is_err());
    }
}

#[test]
fn a_missing_or_ambiguous_input_state_is_refused() {
    let output = output("cut", picks(&[A]));
    let design = json!({"scopes": [{"definition": "part", "roots": ["root"]}],
        "containers": [{"kind": "ordered",
            "value": {"id": "root", "kind": "timeline", "members": []}}]});
    let mut plan = Plan::new(&design).unwrap();
    assert!(named(&output, "consumer", &plan)
        .unwrap_err()
        .contains("missing"));
    let state = json!({"id": "input", "input_of": "consumer", "bodies": [A, B]});
    plan.input_topologies = vec![state.clone(), state];
    assert!(named(&output, "consumer", &plan)
        .unwrap_err()
        .contains("ambiguous"));
}

#[test]
fn a_sheet_sweep_keeps_its_own_refusal() {
    let operations = operations();
    let (family, _, sweep) = operations.first().unwrap();
    let mut sheet = output("cut", picks(&[A]));
    sheet["body"] = json!({"kind": "sheet"});
    // The row keeps its list and no scope is read into it, so the writer refuses it: a surface
    // sweep takes no targets.
    let row = run(family, sweep, sheet, &[A]).unwrap();
    assert_eq!(row["value"]["shape"]["kind"], "surface", "{row}");
    assert_eq!(
        row["value"]["targets"],
        json!({"kind": "bodies", "value": [A]}),
        "{row}"
    );
}
