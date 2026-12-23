//! Target lists that name bodies by the steps that made them, in synthetic timelines.

use cadmpeg_ir::CadIr;
use serde_json::{json, Value};

use super::super::tests::{
    blind, construction, design_only, extrude, feature, feature_id, native, new_body, revolve,
    sketch_id, square_sketch, xyz,
};
use super::super::{CODE_FEATURE, CODE_TARGET_COPIES};
use crate::Report;

/// The bodies that the steps `makers` made, as a target list.
fn made_by(makers: &[u32]) -> Value {
    let picks: Vec<Value> = makers
        .iter()
        .map(|n| {
            json!({"target": {"kind": "entity", "value": {"kind": "generated",
                "value": {"kind": "body", "feature": feature_id(*n)}}}})
        })
        .collect();
    json!({"kind": "selected", "at": {"kind": "input"}, "picks": {"kind": "named", "value": picks}})
}

fn apply(op: &str, makers: &[u32]) -> Value {
    json!({"kind": "apply", "op": {"kind": op}, "targets": made_by(makers)})
}

fn block(n: u32, boolean: Value) -> Value {
    feature(
        n,
        &format!("Step {n}"),
        extrude(n, Some(blind(5.0)), boolean),
    )
}

/// A pattern or mirror of the steps `seeds` with `layout`.
fn repeat(n: u32, seeds: &[u32], layout: Value) -> Value {
    let picks: Vec<Value> = seeds
        .iter()
        .map(|n| json!({"target": {"kind": "feature_result", "value": feature_id(*n)}}))
        .collect();
    feature(
        n,
        &format!("Step {n}"),
        json!({"kind": "pattern", "value": {
            "seeds": {"kind": "features", "features": {"at": {"kind": "input"},
                "picks": {"kind": "named", "value": picks}}},
            "layout": layout, "instances": {"kind": "implicit", "value": []},
            "native_options": {}, "source_settings": {}}}),
    )
}

fn mirror(n: u32, seeds: &[u32], normal: [f64; 3], x_axis: [f64; 3]) -> Value {
    let plane = construction(json!({"origin": xyz([0.0; 3]), "normal": xyz(normal),
        "x_axis": xyz(x_axis)}));
    repeat(
        n,
        seeds,
        json!({"kind": "mirror", "value": {"plane": plane}}),
    )
}

/// The timeline `features`, with one square sketch for each number in `sketches`.
fn timeline(features: Vec<Value>, sketches: &[u32]) -> CadIr {
    design_only(
        features,
        sketches.iter().map(|n| square_sketch(*n, *n)).collect(),
        None,
    )
}

fn projected(ir: &CadIr) -> (Value, Report) {
    let mut report = Report::default();
    let (rows, _) = super::super::project(ir, &mut report).unwrap();
    (rows, report)
}

/// The operands of the projected step `n`.
fn operands(rows: &Value, n: u32) -> &Value {
    let row = rows["features"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == feature_id(n))
        .unwrap();
    &row["definition"]["value"]["value"]
}

/// Why the step `n` stops the history.
fn stop(report: &Report, n: u32) -> Option<String> {
    report
        .losses()
        .iter()
        .find(|loss| {
            loss.code.as_deref() == Some(CODE_FEATURE) && loss.subject == format!("Step {n}")
        })
        .map(|loss| loss.detail.clone())
}

fn no_stops(report: &Report) {
    assert!(
        report
            .losses()
            .iter()
            .all(|loss| loss.code.as_deref() != Some(CODE_FEATURE)),
        "{report:?}"
    );
}

#[test]
fn a_list_of_every_body_is_no_restriction() {
    for op in ["cut", "join", "intersect"] {
        let ir = timeline(
            vec![
                block(1, new_body()),
                block(2, new_body()),
                block(3, apply(op, &[1, 2])),
            ],
            &[1, 2, 3],
        );
        let (rows, report) = projected(&ir);
        no_stops(&report);
        assert_eq!(operands(&rows, 3)["op"], op);
        assert!(operands(&rows, 3).get("scoped_targets").is_none());
    }
}

#[test]
fn a_shorter_list_names_its_bodies() {
    let ir = timeline(
        vec![
            block(1, new_body()),
            block(2, new_body()),
            block(3, apply("cut", &[2])),
        ],
        &[1, 2, 3],
    );
    let (rows, report) = projected(&ir);
    no_stops(&report);
    let targets = &operands(&rows, 3)["scoped_targets"];
    let body = &targets["value"]["bodies"][0];
    assert_eq!(targets["kind"], "generated");
    assert_eq!(body["feature"], feature_id(2));
    // The result row lets the writer name that body when it makes it.
    let result = rows["feature_result_topologies"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["output_of"] == feature_id(2))
        .unwrap();
    assert_eq!(result["members"][0]["id"], body["local_id"]);
}

#[test]
fn a_body_that_is_joined_later_is_followed_to_the_joined_body() {
    let steps = |last: Value| {
        vec![
            block(1, new_body()),
            block(2, new_body()),
            block(3, apply("cut", &[1, 2])),
            block(4, apply("join", &[1, 2])),
            last,
        ]
    };
    let (rows, report) = projected(&timeline(
        steps(block(5, apply("cut", &[1]))),
        &[1, 2, 3, 4, 5],
    ));
    no_stops(&report);
    for n in [3, 4, 5] {
        assert!(operands(&rows, n).get("scoped_targets").is_none(), "{n}");
    }
    // Beside a third body, the name of the joined one is not known.
    let mut features = steps(block(5, new_body()));
    features.push(block(6, apply("cut", &[2])));
    let (_, report) = projected(&timeline(features, &[1, 2, 3, 4, 5, 6]));
    let reason = stop(&report, 6).unwrap();
    assert!(reason.contains("joined from several bodies"), "{reason}");
}

#[test]
fn a_step_with_an_unstated_effect_stops_the_list_after_it() {
    let ir = timeline(
        vec![
            block(1, new_body()),
            feature(2, "Vendor step", native("test:vendor")),
            block(3, apply("cut", &[1])),
        ],
        &[1, 3],
    );
    let (_, report) = projected(&ir);
    let reason = stop(&report, 3).unwrap();
    assert!(reason.contains("\"Vendor step\""), "{reason}");
}

#[test]
fn a_list_that_names_a_later_step_stops() {
    let ir = timeline(
        vec![
            block(1, new_body()),
            block(2, apply("cut", &[3])),
            block(3, new_body()),
        ],
        &[1, 2, 3],
    );
    let (_, report) = projected(&ir);
    let reason = stop(&report, 2).unwrap();
    assert!(reason.contains("makes no body before it"), "{reason}");
}

#[test]
fn copies_of_the_only_body_count_as_that_body_and_are_noted() {
    let ir = timeline(
        vec![
            block(1, new_body()),
            mirror(2, &[1], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
            block(3, apply("cut", &[1])),
        ],
        &[1, 3],
    );
    let (rows, report) = projected(&ir);
    no_stops(&report);
    assert_eq!(operands(&rows, 3)["op"], "cut");
    let noted: Vec<&str> = report
        .losses()
        .iter()
        .filter(|loss| loss.code.as_deref() == Some(CODE_TARGET_COPIES))
        .map(|loss| loss.subject.as_str())
        .collect();
    assert_eq!(noted, ["Step 3"]);
    // Beside another body the copies would need names of their own.
    let ir = timeline(
        vec![
            block(1, new_body()),
            mirror(2, &[1], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
            block(4, new_body()),
            block(3, apply("cut", &[1])),
        ],
        &[1, 3, 4],
    );
    let reason = stop(&projected(&ir).1, 3).unwrap();
    assert!(
        reason.contains("pattern or mirror repeats one of those"),
        "{reason}"
    );
}

#[test]
fn a_mirror_of_a_mirrored_cut_keeps_the_bodies() {
    let ir = timeline(
        vec![
            block(1, new_body()),
            block(2, apply("cut", &[1])),
            mirror(3, &[2], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
            mirror(4, &[3, 2], [0.0, 1.0, 0.0], [1.0, 0.0, 0.0]),
            block(5, apply("cut", &[1])),
        ],
        &[1, 2, 5],
    );
    let (rows, report) = projected(&ir);
    no_stops(&report);
    assert_eq!(
        operands(&rows, 4)["seeds"],
        json!([{"kind": "feature", "value": feature_id(3)},
            {"kind": "feature", "value": feature_id(2)}])
    );
    assert!(report
        .losses()
        .iter()
        .all(|loss| loss.code.as_deref() != Some(CODE_TARGET_COPIES)));
}

#[test]
fn a_construction_surface_is_not_one_of_the_bodies() {
    let surface = json!({"kind": "offset", "value": {
        "sets": [{"faces": {"at": {"kind": "input"}, "picks": {"kind": "unread"}},
            "distance": {"kind": "literal", "value": 2.0}}],
        "result": {"kind": "copy", "solid": "if_closed", "boolean": {"kind": "new_body"}},
        "native_options": {}, "source_settings": {}}});
    let ir = timeline(
        vec![
            block(1, new_body()),
            feature(2, "Surface", surface),
            block(3, apply("cut", &[1])),
        ],
        &[1, 3],
    );
    let (rows, report) = projected(&ir);
    no_stops(&report);
    assert!(operands(&rows, 3).get("scoped_targets").is_none());
}

#[test]
fn a_revolve_takes_every_body_but_not_some() {
    let turned = |makers: &[u32]| {
        let mut operation = revolve(3, blind(std::f64::consts::TAU));
        operation["value"]["output"]["boolean"] = apply("cut", makers);
        feature(3, "Step 3", operation)
    };
    let run = |makers: &[u32]| {
        projected(&timeline(
            vec![block(1, new_body()), block(2, new_body()), turned(makers)],
            &[1, 2, 3],
        ))
    };
    let (rows, report) = run(&[1, 2]);
    no_stops(&report);
    assert_eq!(operands(&rows, 3)["op"], "cut");
    let reason = stop(&run(&[1]).1, 3).unwrap();
    assert!(
        reason.contains("only for extrudes, sweeps, and lofts"),
        "{reason}"
    );
}

#[test]
fn a_loft_takes_some_of_the_bodies_before_it() {
    use super::super::tests::whole_sketch;
    let lofted = |makers: &[u32]| {
        let section = |n: u32| {
            let mut form = whole_sketch(n);
            form["kind"] = json!("profile");
            json!({"form": form})
        };
        feature(
            5,
            "Step 5",
            json!({"kind": "loft", "value": {"sections": [section(3), section(4)],
                "cross": [], "guides": [], "shape": {},
                "output": {"body": {"kind": "solid"}, "boolean": apply("cut", makers)},
                "native_options": {}, "source_settings": {}}}),
        )
    };
    let run = |makers: &[u32]| {
        projected(&timeline(
            vec![
                block(1, new_body()),
                block(2, new_body()),
                feature(
                    3,
                    "Sketch 3",
                    json!({"kind": "sketch", "value": sketch_id(3)}),
                ),
                feature(
                    4,
                    "Sketch 4",
                    json!({"kind": "sketch", "value": sketch_id(4)}),
                ),
                lofted(makers),
            ],
            &[1, 2, 3, 4],
        ))
    };
    let (rows, report) = run(&[2]);
    no_stops(&report);
    let targets = &operands(&rows, 5)["targets"];
    assert_eq!(targets["value"]["bodies"][0]["feature"], feature_id(2));
    // The body of a step that made none is not guessed.
    assert!(stop(&run(&[3]).1, 5).is_some());
}

#[test]
fn a_folder_over_the_members_changes_no_order() {
    let steps = || {
        timeline(
            vec![
                block(1, new_body()),
                block(2, apply("cut", &[1])),
                block(3, apply("cut", &[1])),
            ],
            &[1, 2, 3],
        )
    };
    let mut wire = crate::ir_wire::to_value(&steps()).unwrap();
    wire["design"]["containers"][0]["value"]["folders"] =
        json!([{"name": "Group", "first": 1, "last": 2}]);
    let grouped = crate::ir_wire::from_value(wire).unwrap();
    let (plain, _) = projected(&steps());
    let (rows, report) = projected(&grouped);
    no_stops(&report);
    assert_eq!(rows["features"], plain["features"]);
}
