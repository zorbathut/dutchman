//! Tests of the design-history projection on synthetic CADIR built in code.

#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use std::collections::BTreeSet;

use cadmpeg_ir::CadIr;
use serde_json::{json, Value};

use super::ops::{refuse_stated, EXTRUDE_KEYS, REVOLVE_KEYS};
use super::{
    Projected, CODE_CONSTRUCTION, CODE_DECLINED, CODE_FEATURE, CODE_PLANE_LIMIT_FIXED,
    CODE_PROJECTED, CODE_ROLLED_BACK, CODE_UNPLACED_PLANE,
};
use crate::Report;

/// Projects the design's history; the rows themselves are read back through the document view.
pub(crate) fn project(ir: &mut CadIr, report: &mut Report) -> Option<Projected> {
    super::project(ir, report).map(|(_, projected)| projected)
}

const SCOPE: &str = "test:design:product-definition#1";
const TIMELINE: &str = "test:design:container#1";
/// The timeline of the first scope of [`two_scopes`].
pub(crate) const FIRST_TIMELINE: &str = TIMELINE;

pub(crate) fn feature_id(n: u32) -> String {
    format!("test:design:feature#{n}")
}

pub(crate) fn sketch_id(n: u32) -> String {
    format!("test:design:sketch#{n}")
}

fn lit(value: Value) -> Value {
    json!({"kind": "literal", "value": value})
}

fn frame(origin: [f64; 3], normal: [f64; 3], x: [f64; 3]) -> Value {
    let y = [
        normal[1] * x[2] - normal[2] * x[1],
        normal[2] * x[0] - normal[0] * x[2],
        normal[0] * x[1] - normal[1] * x[0],
    ];
    let xyz = |v: [f64; 3]| json!({"x": v[0], "y": v[1], "z": v[2]});
    json!({"kind": "placed", "inputs": [], "after": [], "resolved_in": {},
        "resolved": {"origin": xyz(origin), "x_axis": xyz(x), "y_axis": xyz(y), "z_axis": xyz(normal)}})
}

/// A planar sketch on the XY plane owned by `owner`, holding a square of side 10 mm.
pub(crate) fn square_sketch(n: u32, owner: u32) -> (Value, Vec<Value>) {
    let sketch = json!({"id": sketch_id(n), "owner": feature_id(owner), "name": format!("Sketch {n}"),
        "plane": frame([0.0; 3], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
        "solve": {"status": "current"}, "loops": [], "native_options": {}, "source_settings": {}});
    let corners = [[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]];
    let entities = (0..4)
        .map(|k| {
            let (a, b) = (corners[k], corners[(k + 1) % 4]);
            json!({"id": format!("test:design:sketch-entity#{n}{k}"), "sketch": sketch_id(n),
                "definition": {"kind": "free", "value": {"kind": "line", "value": {
                    "start": {"u": a[0], "v": a[1]}, "end": {"u": b[0], "v": b[1]}}}},
                "roles": [], "native_options": {}, "source_settings": {}})
        })
        .collect();
    (sketch, entities)
}

pub(crate) fn whole_sketch(n: u32) -> Value {
    json!({"at": {"kind": "input"},
        "picks": {"kind": "named", "value": [{"target": {"kind": "sketch", "value": sketch_id(n)}}]}})
}

pub(crate) fn output(boolean: Value) -> Value {
    json!({"body": {"kind": "solid"}, "boolean": boolean})
}

pub(crate) fn new_body() -> Value {
    json!({"kind": "new_body"})
}

pub(crate) fn cut() -> Value {
    json!({"kind": "apply", "op": {"kind": "cut"}})
}

/// A blind span of `length` along the direction.
pub(crate) fn blind(length: f64) -> Value {
    json!({"kind": "between", "start": {"kind": "at_origin"},
        "end": {"kind": "amount", "value": lit(json!(length))}})
}

pub(crate) fn extrude(sketch: u32, span: Option<Value>, boolean: Value) -> Value {
    let mut value = json!({"profile": whole_sketch(sketch), "direction": {"kind": "profile_normal"},
        "origin": {"kind": "profile_plane"},
        "output": output(boolean), "native_options": {}, "source_settings": {}});
    if let Some(span) = span {
        value["span"] = span;
    }
    json!({"kind": "extrude", "value": value})
}

pub(crate) fn revolve(sketch: u32, span: Value) -> Value {
    let xyz = |v: [f64; 3]| json!({"x": v[0], "y": v[1], "z": v[2]});
    json!({"kind": "revolve", "value": {"profile": whole_sketch(sketch),
        "axis": {"inputs": [], "after": [], "resolved_in": {},
            "resolved": {"origin": xyz([0.0; 3]), "direction": xyz([0.0, 1.0, 0.0])}},
        "span": span, "output": output(new_body()),
        "native_options": {}, "source_settings": {}}})
}

pub(crate) fn native(kind: &str) -> Value {
    json!({"kind": "native", "value": {"kind": kind, "native_options": {}, "source_settings": {}}})
}

pub(crate) fn feature(n: u32, name: &str, operation: Value) -> Value {
    json!({"id": feature_id(n), "name": name, "definition": {"operation": operation}})
}

/// The synthetic cube with a design-only history: `features` in timeline order, `sketches`
/// as `(sketch, entities)`, and `rollback` as the feature the history is rolled back before.
pub(crate) fn design_only(
    features: Vec<Value>,
    sketches: Vec<(Value, Vec<Value>)>,
    rollback: Option<u32>,
) -> CadIr {
    design_with_parameters(features, sketches, rollback, Vec::new())
}

/// [`design_only`] with the design's `parameters` arena.
pub(crate) fn design_with_parameters(
    mut features: Vec<Value>,
    mut sketches: Vec<(Value, Vec<Value>)>,
    rollback: Option<u32>,
    parameters: Vec<Value>,
) -> CadIr {
    // A standalone sketch feature owns its sketch's display name. Sketches
    // embedded in another operation continue to carry their own names.
    for (sketch, _) in &mut sketches {
        if let Some(owner) = features.iter_mut().find(|feature| {
            feature["id"] == sketch["owner"]
                && feature["definition"]["operation"]["kind"] == "sketch"
        }) {
            if owner.get("name").is_none() {
                owner["name"] = sketch["name"].clone();
            }
            sketch.as_object_mut().unwrap().remove("name");
        }
    }
    let ir = cadmpeg_ir::examples::unit_cube().unwrap();
    let mut wire = crate::ir_wire::to_value(&ir).unwrap();
    // A scope belongs to a model product definition, not just an ID minted by
    // this recipe. Keep the cube's products and add the synthetic history owner.
    let definitions = wire["model"]["product_definitions"].as_array_mut().unwrap();
    if !definitions
        .iter()
        .any(|definition| definition["id"] == SCOPE)
    {
        definitions.push(json!({"id":SCOPE,"storage":{"kind":"embedded"},
            "bom_properties":{},"bodies":[],"occurrences":[],"instance_bodies":[]}));
    }
    let members: Vec<Value> = features
        .iter()
        .map(|f| json!({"kind": "feature", "value": f["id"]}))
        .collect();
    let rollback = rollback.map_or_else(
        || json!({"kind": "end"}),
        |n| json!({"kind": "before", "value": {"kind": "feature", "value": feature_id(n)}}),
    );
    let design = &mut wire["design"];
    design["scopes"] = json!([{"definition": SCOPE, "roots": [TIMELINE], "active_arrangements": [],
        "occurrences": {}, "current": [], "unproduced": []}]);
    design["containers"] = json!([{"kind": "ordered", "value": {"id": TIMELINE, "kind": "timeline",
        "members": members, "folders": [], "rollback": rollback}}]);
    // Native picks carry an object payload, including witness-only picks.
    fn complete_native_picks(value: &mut Value) {
        match value {
            Value::Object(fields) => {
                if let Some(target) = fields.get_mut("target").and_then(Value::as_object_mut) {
                    if target.get("kind").and_then(Value::as_str) == Some("native") {
                        target.entry("value").or_insert_with(|| json!({}));
                    }
                }
                for child in fields.values_mut() {
                    complete_native_picks(child);
                }
            }
            Value::Array(rows) => rows.iter_mut().for_each(complete_native_picks),
            _ => {}
        }
    }
    design["features"] = Value::Array(features);
    complete_native_picks(&mut design["features"]);
    design["parameters"] = Value::Array(parameters);
    design["sketches"] = Value::Array(sketches.iter().map(|(s, _)| s.clone()).collect());
    design["sketch_entities"] = Value::Array(
        sketches
            .into_iter()
            .flat_map(|(_, entities)| entities)
            .collect(),
    );
    crate::ir_wire::from_str(&wire.to_string()).unwrap()
}

/// State the synthetic cube as the final output of its single producing feature.
pub(crate) fn with_final_cube(ir: CadIr) -> CadIr {
    let geometry = serde_json::to_value(&ir.geometry).unwrap();
    let mut wire = crate::ir_wire::to_value(&ir).unwrap();
    wire["design"]["evaluations"] = json!([{
        "id": "test:design:evaluation#1", "scope": SCOPE, "status": "current",
        "of": {"kind": "state", "value": {"kind": "after",
            "value": {"kind": "feature", "value": feature_id(1)}}},
        "content": {"base": {"kind": "empty"}, "delta": {"records": geometry,
            "removed": [], "names": [], "owners": {}, "members": {},
            "instance_bodies": [], "poses": []}}
    }]);
    crate::ir_wire::from_value(wire).unwrap()
}

/// A sketch, then an extrude of it, as the Solid Edge codec states them: the sketch is owned by
/// the extrude and is no timeline member.
pub(crate) fn block(span: Option<Value>) -> CadIr {
    design_only(
        vec![feature(1, "Block", extrude(1, span, new_body()))],
        vec![square_sketch(1, 1)],
        None,
    )
}

/// The feature rows in timeline order. The model writes its arenas in id order, so the
/// timeline is read back from each row's ordinal.
fn rows(ir: &CadIr) -> Vec<Value> {
    let mut rows = crate::ir_wire::to_value(ir).unwrap()["model"].clone()["features"]
        .as_array()
        .unwrap()
        .clone();
    rows.sort_by_key(|row| row["ordinal"].as_u64().unwrap());
    rows
}

fn operation(row: &Value) -> &Value {
    &row["definition"]["value"]
}

fn codes(report: &Report) -> Vec<String> {
    report
        .losses()
        .iter()
        .filter_map(|loss| loss.code.clone())
        .collect()
}

#[test]
fn a_sketch_and_a_blind_extrude_become_two_rows_in_order() {
    let mut ir = with_final_cube(block(Some(blind(5.0))));
    let mut report = Report::default();
    let written = project(&mut ir, &mut report).unwrap();
    assert_eq!(
        (written.features, written.sketches, written.unprojected),
        (2, 1, 0)
    );
    let rows = rows(&ir);
    assert_eq!(rows[0]["ordinal"], 0);
    assert_eq!(rows[1]["ordinal"], 1);
    assert_eq!(rows[0]["id"], format!("{}/sketch/1", feature_id(1)));
    assert_eq!(operation(&rows[0])["kind"], "sketch");
    assert_eq!(
        operation(&rows[0])["value"]["sketch"]["sketch"],
        sketch_id(1)
    );
    assert_eq!(rows[1]["id"], feature_id(1));
    assert_eq!(rows[1]["name"], "Block");
    assert_eq!(rows[1]["dependencies"], json!([rows[0]["id"]]));
    let extrude = &operation(&rows[1])["value"];
    assert_eq!(
        extrude["profile"]["value"],
        json!({"kind": "sketch", "value": sketch_id(1)})
    );
    assert_eq!(extrude["direction"], json!({"kind": "profile_normal"}));
    assert_eq!(extrude["start"], json!({"kind": "profile_plane"}));
    assert_eq!(
        extrude["extent"],
        json!({"kind": "one_sided", "side": {"termination": {"kind": "blind", "length": 5.0}}})
    );
    assert_eq!(extrude["op"], "new_body");
    assert_eq!(extrude["solid"], true);
    for row in &rows {
        assert_eq!(row["source_properties"]["projected_from"], "design");
    }
    let wire = crate::ir_wire::to_value(&ir).unwrap()["model"].clone();
    assert_eq!(wire["sketches"].as_array().unwrap().len(), 1);
    assert_eq!(wire["sketch_entities"].as_array().unwrap().len(), 4);
    assert_eq!(
        wire["sketches"][0]["placement"]["frame"]["normal"]["z"],
        1.0
    );
    assert_eq!(
        wire["sketches"][0]["placement"]["frame"]["u_axis"]["x"],
        1.0
    );
    assert_eq!(codes(&report), [CODE_CONSTRUCTION, CODE_PROJECTED]);
    assert!(report.losses()[1].detail.contains("design layer"));
}

#[test]
fn symmetric_measure_spellings_preserve_the_resolved_total() {
    // The design wire spells the two measures `total` and `per_side` only.
    for (measure, amount) in [("total", 8.0), ("per_side", 4.0)] {
        let mut ir = block(Some(json!({
            "kind":"symmetric", "measure":measure, "amount":lit(json!(amount))
        })));
        project(&mut ir, &mut Report::default()).unwrap();
        let projected = rows(&ir);
        let pad = projected.iter().find(|row| row["name"] == "Block").unwrap();
        assert_eq!(operation(pad)["kind"], "extrude", "{measure}: {pad}");
        assert_eq!(
            operation(pad)["value"]["extent"]["side"]["termination"]["length"],
            8.0
        );
    }
}

#[test]
fn the_extents_the_design_states_become_the_extents_the_mapper_reads() {
    let along = |a: Value, b: Value| json!({"kind": "between", "start": a, "end": b});
    let amount = |v: f64| json!({"kind": "amount", "value": lit(json!(v))});
    let blind_side = |v: f64| json!({"termination": {"kind": "blind", "length": v}});
    let cases = [
        (
            json!({"kind": "symmetric", "amount": lit(json!(8.0)), "measure": "total"}),
            json!({"kind": "symmetric", "side": blind_side(8.0)}),
            "profile_normal",
        ),
        (
            json!({"kind": "symmetric", "amount": lit(json!(4.0)), "measure": "per_side"}),
            json!({"kind": "symmetric", "side": blind_side(8.0)}),
            "profile_normal",
        ),
        (
            along(amount(2.0), amount(3.0)),
            json!({"kind": "two_sided", "first": blind_side(3.0), "second": blind_side(2.0)}),
            "profile_normal",
        ),
        (
            along(json!({"kind": "at_origin"}), json!({"kind": "through_all"})),
            json!({"kind": "one_sided", "side": {"termination": {"kind": "through_all"}}}),
            "profile_normal",
        ),
        (
            along(amount(6.0), json!({"kind": "at_origin"})),
            json!({"kind": "one_sided", "side": blind_side(6.0)}),
            "reversed_profile_normal",
        ),
        (
            along(json!({"kind": "at_origin"}), amount(-7.0)),
            json!({"kind": "one_sided", "side": blind_side(7.0)}),
            "reversed_profile_normal",
        ),
    ];
    for (span, extent, direction) in cases {
        let mut ir = block(Some(span.clone()));
        let mut report = Report::default();
        project(&mut ir, &mut report).unwrap();
        let rows = rows(&ir);
        let extrude = &operation(&rows[1])["value"];
        assert_eq!(extrude["extent"], extent, "{span}");
        assert_eq!(extrude["direction"]["kind"], direction, "{span}");
        assert_eq!(operation(&rows[1])["kind"], "extrude");
    }
}

#[test]
fn a_symmetric_extrusion_to_a_vertex_becomes_a_fixed_length_and_says_so() {
    let to_vertex = |z: f64| {
        json!({"kind":"symmetric","limit":{"kind":"to_point","value":{"inputs":[{
            "role":{"subject":"whole","relation":{"kind":"coincident"}},
            "reference":{"kind":"picks","value":{"at":{"kind":"input"},
                "picks":{"kind":"named","value":[{"target":{"kind":"native"},
                    "witness":{"point":{"x":2.0,"y":3.0,"z":z},"curves":[]}}]}}}
        }],"after":[],"resolved_in":{}}}})
    };
    for z in [6.0, -6.0] {
        let mut ir = block(Some(to_vertex(z)));
        let mut report = Report::default();
        project(&mut ir, &mut report).unwrap();
        let rows = rows(&ir);
        let value = &operation(&rows[1])["value"];
        assert_eq!(
            value["extent"],
            json!({"kind":"symmetric","side":{"termination":{"kind":"blind","length":12.0}}})
        );
        assert!(value.get("source_vertex_limit").is_none());
        assert!(report
            .losses()
            .iter()
            .any(|loss| loss.detail.contains("ended at a vertex")));
    }
    let mut ir = block(Some(to_vertex(0.0)));
    let mut report = Report::default();
    project(&mut ir, &mut report).unwrap();
    assert_eq!(operation(&rows(&ir)[1])["kind"], "native");
    assert!(report
        .losses()
        .iter()
        .any(|loss| loss.detail.contains("lies on the sketch plane")));
}

#[test]
fn a_symmetric_amount_without_a_measure_is_refused_not_guessed() {
    let span = json!({"kind": "symmetric", "amount": lit(json!(4.0))});
    let mut ir = block(Some(span));
    let mut report = Report::default();
    project(&mut ir, &mut report).unwrap();
    assert_eq!(operation(&rows(&ir)[1])["kind"], "native");
    assert!(
        report.losses().iter().any(|loss| loss
            .detail
            .contains("does not state what a symmetric amount measures")),
        "{:?}",
        report.losses()
    );
}

#[test]
fn a_cut_states_its_boolean() {
    let mut ir = design_only(
        vec![
            feature(1, "Block", extrude(1, Some(blind(5.0)), new_body())),
            feature(2, "Pocket", extrude(2, Some(blind(2.0)), cut())),
        ],
        vec![square_sketch(1, 1), square_sketch(2, 2)],
        None,
    );
    project(&mut ir, &mut Report::default()).unwrap();
    let rows = rows(&ir);
    assert_eq!(rows.len(), 4);
    assert_eq!(operation(&rows[3])["value"]["op"], "cut");
    assert_eq!(rows[3]["dependencies"], json!([rows[2]["id"]]));
}

#[test]
fn a_revolve_keeps_its_picked_region_with_a_later_feature() {
    let (sketch, mut entities) = square_sketch(1, 1);
    // Three independent loops on one sketch. Select the middle loop and retain
    // the other two so whole-sketch inference would give a different profile.
    for n in [2, 3] {
        let (_, extra) = square_sketch(n, 1);
        entities.extend(extra.into_iter().map(|mut entity| {
            entity["sketch"] = json!(sketch_id(1));
            for end in ["start", "end"] {
                let u = &mut entity["definition"]["value"]["value"][end]["u"];
                *u = json!(u.as_f64().unwrap() + f64::from(n) * 20.0);
            }
            entity
        }));
    }
    let boundary = |n: u32| {
        json!((0..4)
            .map(|k| json!({"entity":format!("test:design:sketch-entity#{n}{k}")}))
            .collect::<Vec<_>>())
    };
    let mut turn = revolve(1, blind(std::f64::consts::TAU));
    turn["value"]["profile"] = json!({"at":{"kind":"input"},
        "picks":{"kind":"named","value":[{"target":{"kind":"sketch_region",
        "value":{"sketch":sketch_id(1),"region":{"outer":boundary(2),"holes":[]}}}}]}});
    let mut later = extrude(1, Some(blind(2.0)), new_body());
    later["value"]["profile"] = json!({"at":{"kind":"input"},
        "picks":{"kind":"named","value":[{"target":{"kind":"sketch_region",
        "value":{"sketch":sketch_id(1),"region":{"outer":boundary(3),"holes":[]}}}}]}});
    let mut ir = design_only(
        vec![feature(1, "Turn", turn), feature(2, "Later", later)],
        vec![(sketch, entities)],
        None,
    );
    project(&mut ir, &mut Report::default()).unwrap();
    let projected = rows(&ir);
    let profile = &operation(&projected[1])["value"]["construction"]["value"]["profile"];
    // A whole, hole-free loop is named by its index among the loops the features pick: the
    // middle square is the first of them and the later feature's square the second.
    assert_eq!(profile["kind"], "sketch_profiles");
    assert_eq!(profile["value"]["profiles"], json!([0]));
    assert_eq!(operation(&projected[2])["kind"], "extrude");
    let later = operation(&projected[2]).to_string();
    assert!(later.contains("\"profiles\":[1]"), "{later}");
}

#[test]
fn revolves_state_a_full_and_a_partial_turn() {
    let amount = |v: f64| {
        json!({"kind": "between", "start": {"kind": "at_origin"},
            "end": {"kind": "amount", "value": lit(json!(v))}})
    };
    for turn in [
        std::f64::consts::TAU,
        std::f64::consts::FRAC_PI_3,
        -std::f64::consts::FRAC_PI_3,
        -std::f64::consts::TAU,
    ] {
        let mut ir = design_only(
            vec![feature(1, "Ring", revolve(1, amount(turn)))],
            vec![square_sketch(1, 1)],
            None,
        );
        project(&mut ir, &mut Report::default()).unwrap();
        let rows = rows(&ir);
        let construction = &operation(&rows[1])["value"]["construction"];
        assert_eq!(construction["kind"], "resolved");
        let value = &construction["value"];
        assert_eq!(
            value["extent"],
            json!({"kind": "one_sided", "termination": {"kind": "angle", "angle": turn}})
        );
        assert_eq!(
            value["axis"]["direction"],
            json!({"x": 0.0, "y": 1.0, "z": 0.0})
        );
        assert_eq!(
            value["profile"],
            json!({"kind": "sketch", "value": sketch_id(1)})
        );
        assert_eq!(operation(&rows[1])["value"]["op"], "new_body");
    }
}

#[test]
fn a_suppressed_feature_stays_suppressed() {
    let mut suppressed = feature(1, "Block", extrude(1, Some(blind(5.0)), new_body()));
    suppressed["suppressed"] = lit(json!(true));
    let mut ir = design_only(vec![suppressed], vec![square_sketch(1, 1)], None);
    project(&mut ir, &mut Report::default()).unwrap();
    let rows = rows(&ir);
    assert_eq!(rows[1]["suppressed"], true);
    // The sketch the feature owns follows it.
    assert_eq!(rows[0]["suppressed"], true);
}

#[test]
fn the_timeline_orders_the_rows_not_the_arena() {
    let ir = design_only(
        vec![
            feature(2, "Second", extrude(2, Some(blind(2.0)), cut())),
            feature(1, "First", extrude(1, Some(blind(5.0)), new_body())),
        ],
        vec![square_sketch(1, 1), square_sketch(2, 2)],
        None,
    );
    // The arena holds First before Second, the timeline the reverse.
    let mut wire = crate::ir_wire::to_value(&ir).unwrap();
    wire["design"]["features"].as_array_mut().unwrap().reverse();
    let mut ir = crate::ir_wire::from_str(&wire.to_string()).unwrap();
    project(&mut ir, &mut Report::default()).unwrap();
    let names: Vec<String> = rows(&ir)
        .iter()
        .map(|row| row["name"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(names, ["Sketch 2", "Second", "Sketch 1", "First"]);
    let ordinals: Vec<u64> = rows(&ir)
        .iter()
        .map(|r| r["ordinal"].as_u64().unwrap())
        .collect();
    assert_eq!(ordinals, [0, 1, 2, 3]);
}

#[test]
fn a_rollback_is_not_a_suppression() {
    let mut ir = design_only(
        vec![
            feature(1, "Block", extrude(1, Some(blind(5.0)), new_body())),
            feature(2, "Pocket", extrude(2, Some(blind(2.0)), cut())),
        ],
        vec![square_sketch(1, 1), square_sketch(2, 2)],
        Some(2),
    );
    let mut report = Report::default();
    project(&mut ir, &mut report).unwrap();
    let rows = rows(&ir);
    let block = rows.iter().find(|row| row["name"] == "Block").unwrap();
    let pocket = rows.iter().find(|row| row["name"] == "Pocket").unwrap();
    assert!(block["source_properties"].get("rolled_back").is_none());
    assert_eq!(pocket["source_properties"]["rolled_back"], "true");
    assert!(rows
        .iter()
        .all(|row| row.get("suppressed").is_none_or(|s| s != &json!(true))));
    assert!(codes(&report).contains(&CODE_ROLLED_BACK.to_owned()));
}

#[test]
fn a_feature_out_of_scope_stops_the_history_with_a_reason() {
    let mut ir = design_only(
        vec![
            feature(1, "Vendor step", native("test:vendor")),
            feature(2, "Block", extrude(1, Some(blind(5.0)), new_body())),
        ],
        vec![square_sketch(1, 2)],
        None,
    );
    let mut report = Report::default();
    let written = project(&mut ir, &mut report).unwrap();
    assert_eq!(written.unprojected, 1);
    let rows = rows(&ir);
    assert_eq!(rows[0]["name"], "Vendor step");
    assert_eq!(operation(&rows[0])["kind"], "native");
    assert!(operation(&rows[0])["value"]["projection_reason"]
        .as_str()
        .is_some());
    assert_eq!(rows[0]["source_properties"]["projected_from"], "design");
    let loss = report
        .losses()
        .iter()
        .find(|loss| loss.code.as_deref() == Some(CODE_FEATURE))
        .unwrap();
    assert_eq!(loss.subject, "Vendor step");
    assert!(
        loss.detail.contains("native feature is not projected"),
        "{}",
        loss.detail
    );
}

#[test]
fn what_the_design_leaves_silent_is_written_as_unresolved_not_as_a_value() {
    let ir = block(Some(blind(5.0)));
    let mut wire = crate::ir_wire::to_value(&ir).unwrap();
    let value = &mut wire["design"]["features"][0]["definition"]["operation"]["value"];
    value.as_object_mut().unwrap().remove("direction");
    value.as_object_mut().unwrap().remove("origin");
    value["output"] = json!({});
    let mut ir = crate::ir_wire::from_str(&wire.to_string()).unwrap();
    project(&mut ir, &mut Report::default()).unwrap();
    let rows = rows(&ir);
    assert_eq!(operation(&rows[1])["kind"], "extrude");
    let extrude = &operation(&rows[1])["value"];
    assert_eq!(extrude["direction"], json!({"kind": "unresolved"}));
    assert_eq!(extrude["start"], json!({"kind": "unresolved"}));
    assert_eq!(extrude["op"], "unresolved");
    assert!(extrude.get("solid").is_none(), "a form was invented");
}

#[test]
fn an_extent_the_design_leaves_silent_is_refused_with_its_reason() {
    let ir = block(Some(blind(5.0)));
    let mut wire = crate::ir_wire::to_value(&ir).unwrap();
    let value = &mut wire["design"]["features"][0]["definition"]["operation"]["value"];
    value.as_object_mut().unwrap().remove("span");
    let mut ir = crate::ir_wire::from_str(&wire.to_string()).unwrap();
    let mut report = Report::default();
    project(&mut ir, &mut report).unwrap();
    assert_eq!(operation(&rows(&ir)[1])["kind"], "native");
    assert!(
        report
            .losses()
            .iter()
            .any(|loss| loss.code.as_deref() == Some(CODE_FEATURE)
                && loss.detail.contains("no extent")),
        "{:?}",
        report.losses()
    );
}

#[test]
fn an_operand_not_projected_yet_is_refused_not_guessed() {
    let bound = json!({"kind": "between", "start": {"kind": "at_origin"},
        "end": {"kind": "amount", "value": {"kind": "parameter", "value": "test:design:parameter#1"}}});
    let mut ir = block(Some(bound));
    let mut report = Report::default();
    let written = project(&mut ir, &mut report).unwrap();
    assert_eq!(written.unprojected, 1);
    assert_eq!(operation(&rows(&ir)[1])["kind"], "native");
    assert!(report
        .losses()
        .iter()
        .any(|loss| loss.detail.contains("parameter")));

    let ir = block(Some(blind(5.0)));
    let mut wire = crate::ir_wire::to_value(&ir).unwrap();
    wire["design"]["sketches"][0]["plane"]
        .as_object_mut()
        .unwrap()
        .remove("resolved");
    let mut ir = crate::ir_wire::from_str(&wire.to_string()).unwrap();
    project(&mut ir, &mut Report::default()).unwrap();
    let wire = crate::ir_wire::to_value(&ir).unwrap()["model"].clone();
    assert_eq!(
        wire["sketches"][0]["placement"],
        json!({"kind": "unresolved"})
    );
}

/// Projects a one-feature history whose operation carries one extra operand, and returns the
/// detail of the refusal.
fn refusal_with(mut operation: Value, key: &str, value: Value) -> String {
    operation["value"][key] = value;
    let mut ir = design_only(
        vec![feature(1, "Feature", operation)],
        vec![square_sketch(1, 1)],
        None,
    );
    let mut report = Report::default();
    let written = project(&mut ir, &mut report).unwrap();
    assert_eq!(written.unprojected, 1);
    assert_eq!(operation_kind(&ir), "native");
    report
        .losses()
        .iter()
        .find(|loss| loss.code.as_deref() == Some(CODE_FEATURE))
        .map(|loss| loss.detail.clone())
        .expect("the refusal is reported")
}

fn operation_kind(ir: &CadIr) -> String {
    operation(&rows(ir)[1])["kind"].as_str().unwrap().to_owned()
}

/// A blind extrude of one region picked as four fragments with no hole, with the
/// operands `change` sets.
fn one_region_extrude(change: impl FnOnce(&mut Value)) -> Value {
    let (sketch, entities) = square_sketch(1, 1);
    let outer: Vec<Value> = entities
        .iter()
        .map(|entity| json!({"entity":entity["id"],"fragment":{"index":0,"count":1}}))
        .collect();
    let mut op = extrude(1, Some(blind(5.0)), new_body());
    op["value"]["profile"] = json!({"at":{"kind":"input"},
        "picks":{"kind":"named","value":[{"target":{"kind":"sketch_region",
            "value":{"sketch":sketch_id(1),"region":{"outer":outer,"holes":[]}}}}]}});
    change(&mut op["value"]);
    let mut ir = design_only(
        vec![feature(1, "Block", op)],
        vec![(sketch, entities)],
        None,
    );
    let mut report = Report::default();
    let written = project(&mut ir, &mut report).unwrap();
    assert_eq!(written.unprojected, 0, "{:?}", report.losses());
    let projected = rows(&ir);
    let row = projected
        .iter()
        .find(|row| operation(row)["kind"] == "extrude")
        .unwrap();
    operation(row)["value"].clone()
}

#[test]
fn an_end_on_a_native_named_work_plane_projects() {
    let value = one_region_extrude(|op| {
        op["span"] = json!({"kind":"between","start":{"kind":"at_origin"},
            "end":{"kind":"to_plane","value":{
                "inputs":[{"role":{"subject":"whole","relation":{"kind":"coincident"}},
                    "reference":{"kind":"picks","value":{"at":{"kind":"input"},
                        "picks":{"kind":"named","value":[{"target":{"kind":"native","value":{}},
                            "native":{"codec":"inventor",
                                "value":{"kind":"text","value":"synthetic datum"}}}]}}}}],
                "after":[],
                "mode":{"codec":"inventor","method":{"kind":"text","value":"work_plane"},
                    "native_options":{},"source_settings":{}},
                "resolved":{"origin":{"x":0.0,"y":0.0,"z":12.0},
                    "normal":{"x":0.0,"y":0.0,"z":1.0},"x_axis":{"x":1.0,"y":0.0,"z":0.0}},
                "resolved_in":{}}}});
    });
    let termination = &value["extent"]["side"]["termination"];
    assert_eq!(termination["kind"], "to_plane", "{value}");
    assert_eq!(termination["plane"]["origin"]["z"], 12.0);
}

#[test]
fn a_taper_of_one_region_without_holes_needs_no_hole_policy() {
    let value = one_region_extrude(|op| {
        op["draft"] = json!({"end":lit(json!(0.0872664626)),"neutral":"origin"});
    });
    assert_eq!(value["extent"]["side"]["draft"], -0.0872664626, "{value}");
}

#[test]
fn alternate_loops_keep_the_existing_nesting_projection() {
    let ir = block(Some(blind(5.0)));
    let expected = rows(&ir);
    let mut wire = serde_json::to_value(&ir).unwrap();
    wire["design"]["features"][0]["definition"]["operation"]["value"]["loops"] = json!("alternate");
    let with_nesting = crate::ir_wire::from_value(wire).unwrap();
    assert_eq!(rows(&with_nesting), expected);
}

#[test]
fn stated_loops_refuse_the_feature_by_name() {
    let nesting = json!("one_level");
    let detail = refusal_with(
        extrude(1, Some(blind(5.0)), new_body()),
        "loops",
        nesting.clone(),
    );
    assert!(detail.contains("loop"), "{detail}");
    let detail = refusal_with(revolve(1, blind(1.0)), "loops", nesting);
    assert!(detail.contains("loop"), "{detail}");
}

#[test]
fn an_operand_outside_the_allowlist_is_refused_naming_the_key() {
    // The typed CADIR rejects an unknown field, so the allowlist is exercised on the wire value.
    let operation = json!({"profile": {}, "span": {}, "native_options": {}, "source_settings": {},
        "taper_angle": {"kind": "literal", "value": 1.0}});
    let refusal = refuse_stated(&operation, EXTRUDE_KEYS, &[]).unwrap_err();
    assert!(refusal.contains("taper_angle"), "{refusal}");
    let operation = json!({"profile": {}, "twist": true});
    let refusal = refuse_stated(&operation, REVOLVE_KEYS, &[]).unwrap_err();
    assert!(refusal.contains("twist"), "{refusal}");
    // Unstated extras (null or empty) and the known keys do not refuse.
    let operation = json!({"profile": {}, "axis": {}, "twist": null, "tags": [], "note": ""});
    assert!(refuse_stated(&operation, REVOLVE_KEYS, &[]).is_ok());
    // The source's own record name for the feature has no design effect.
    let native = json!({"codec": "test", "value": {"kind": "integers", "value": [320]}});
    for keys in [EXTRUDE_KEYS, REVOLVE_KEYS] {
        let operation = json!({"profile": {}, "native": native});
        assert!(refuse_stated(&operation, keys, &[]).is_ok());
    }
    // A named operand keeps its own description.
    let operation = json!({"profile": {}, "draft": {"angle": 1.0}});
    let refusal = refuse_stated(&operation, EXTRUDE_KEYS, &[("draft", "a draft")]).unwrap_err();
    assert!(refusal.contains("a draft"), "{refusal}");
}

#[test]
fn it_projects_without_touching_the_model_and_does_nothing_when_design_has_none() {
    let mut ir = block(Some(blind(5.0)));
    let mut report = Report::default();
    assert!(project(&mut ir, &mut report).is_some());
    let before = crate::ir_wire::to_value(&ir).unwrap()["model"].clone();
    let mut again = Report::default();
    // The projection only reads the design: the document keeps no model history, so a second
    // projection states the same rows and the model is untouched.
    assert!(project(&mut ir, &mut again).is_some());
    assert_eq!(
        crate::ir_wire::to_value(&ir).unwrap()["model"].clone(),
        before
    );
    assert_eq!(again.losses().len(), report.losses().len());

    let mut empty = cadmpeg_ir::examples::unit_cube().unwrap();
    assert!(project(&mut empty, &mut Report::default()).is_none());
}

#[test]
fn a_sketch_whose_construction_is_silent_is_reported_once_and_marked() {
    let mut ir = block(Some(blind(5.0)));
    let mut report = Report::default();
    project(&mut ir, &mut report).unwrap();
    let rows = rows(&ir);
    assert_eq!(rows[0]["source_properties"]["construction_stated"], "false");
    assert!(rows[1]["source_properties"]
        .get("construction_stated")
        .is_none());
    let notes: Vec<_> = report
        .losses()
        .iter()
        .filter(|loss| loss.code.as_deref() == Some(CODE_CONSTRUCTION))
        .collect();
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0].subject, "Sketch 1");
    assert_eq!(notes[0].severity, crate::Severity::Info);
    assert!(notes[0].detail.contains("construction geometry"));
}

#[test]
fn a_sketch_that_states_construction_for_every_entity_is_not_reported() {
    let (sketch, mut entities) = square_sketch(1, 1);
    for entity in &mut entities {
        entity["construction"] = json!(false);
    }
    let mut ir = with_final_cube(design_only(
        vec![feature(
            1,
            "Block",
            extrude(1, Some(blind(5.0)), new_body()),
        )],
        vec![(sketch, entities)],
        None,
    ));
    let mut report = Report::default();
    project(&mut ir, &mut report).unwrap();
    assert_eq!(codes(&report), [CODE_PROJECTED]);
    assert!(rows(&ir)[0]["source_properties"]
        .get("construction_stated")
        .is_none());
}

#[test]
fn an_input_profile_cannot_read_a_later_owned_sketch() {
    let mut ir = design_only(
        vec![
            feature(1, "Early", extrude(2, Some(blind(3.0)), new_body())),
            feature(2, "Later", extrude(2, Some(blind(4.0)), new_body())),
        ],
        vec![square_sketch(2, 2)],
        None,
    );
    let mut report = Report::default();
    project(&mut ir, &mut report).unwrap();
    let projected = rows(&ir);
    assert_eq!(operation(&projected[0])["kind"], "native");
    assert!(report
        .losses()
        .iter()
        .any(|loss| loss.detail.contains("not available before")));
    assert_eq!(operation(projected.last().unwrap())["kind"], "extrude");
}

/// A design whose root timeline holds `root_members`, with `extra` containers beside it. The
/// features named `sketch-…` only own a sketch; the others build something.
fn ordered_with(root_members: Value, extra: Vec<Value>) -> Value {
    let mut containers = vec![json!({"kind": "ordered", "value": {"id": "root",
        "kind": "timeline", "members": root_members}})];
    containers.extend(extra);
    let features: Vec<Value> = ["sketch-a", "sketch-b", "extrude", "base"]
        .iter()
        .map(|id| {
            let operation = if id.starts_with("sketch-") {
                json!({"kind": "sketch", "value": format!("{id}/geometry")})
            } else {
                json!({"kind": "extrude", "value": {}})
            };
            json!({"id": id, "definition": {"operation": operation}})
        })
        .collect();
    json!({"scopes": [{"roots": ["root"]}], "containers": containers, "features": features})
}

fn group(id: &str, members: Value) -> Value {
    json!({"kind": "unordered", "value": {"id": id, "kind": "group", "members": members}})
}

#[test]
fn a_group_of_sketches_at_the_start_of_the_timeline_takes_its_place_in_the_history() {
    // The Fusion decoder holds the owners of sketches no timeline item places in a group, first
    // in the timeline.
    let design = ordered_with(
        json!([{"kind": "container", "value": "sketches"},
            {"kind": "feature", "value": "extrude"}]),
        vec![group(
            "sketches",
            json!([{"kind": "feature", "value": "sketch-a"},
                {"kind": "feature", "value": "sketch-b"}]),
        )],
    );
    let order = super::timeline::order(&design).unwrap();
    assert_eq!(order.members, ["sketch-a", "sketch-b", "extrude"]);
    assert!(order.rolled_back.is_empty());
}

#[test]
fn a_rollback_before_a_group_rolls_back_its_members() {
    let mut design = ordered_with(
        json!([{"kind": "feature", "value": "base"},
            {"kind": "container", "value": "sketches"}]),
        vec![group(
            "sketches",
            json!([{"kind": "feature", "value": "sketch-a"}]),
        )],
    );
    design["containers"][0]["value"]["rollback"] =
        json!({"kind": "before", "value": {"kind": "container", "value": "sketches"}});
    let order = super::timeline::order(&design).unwrap();
    assert_eq!(order.members, ["base", "sketch-a"]);
    assert_eq!(order.rolled_back, BTreeSet::from(["sketch-a".to_owned()]));
}

#[test]
fn only_a_group_of_sketches_inside_a_timeline_is_projected() {
    let declined = |design: Value, reason: &str| {
        let error = super::timeline::order(&design).err().unwrap();
        assert!(error.contains(reason), "{error}");
    };
    // Unknown modeling order blocks at the group, while keeping the ordered prefix.
    let design = ordered_with(
        json!([{"kind":"feature","value":"base"},
            {"kind":"container","value":"sketches"},
            {"kind":"feature","value":"sketch-b"}]),
        vec![group(
            "sketches",
            json!([
            {"kind":"feature","value":"sketch-a"},
            {"kind":"feature","value":"extrude"}]),
        )],
    );
    let order = super::timeline::order(&design).unwrap();
    assert_eq!(order.members, ["base", "sketch-a", "extrude", "sketch-b"]);
    assert!(!order.refusals.contains_key("base"));
    assert_eq!(order.refusals.len(), 2);
    let mut report = Report::default();
    let (rows, projected) = super::project_design(
        &design_only(
            // Native kinds require the codec:name spelling in the design wire.
            vec![feature(1, "History", native("test:unknown"))],
            Vec::new(),
            None,
        ),
        &design,
        &mut report,
    )
    .unwrap();
    assert_eq!(projected.features, 4);
    assert!(
        rows["features"][1]["definition"]["value"]["value"]["projection_reason"]
            .as_str()
            .unwrap()
            .contains("unordered group")
    );
    declined(
        ordered_with(
            json!([{"kind": "container", "value": "sketches"}]),
            vec![
                group("sketches", json!([{"kind": "container", "value": "inner"}])),
                json!({"kind": "ordered", "value": {"id": "inner", "kind": "timeline",
                    "members": []}}),
            ],
        ),
        "only features in a group are projected",
    );
    declined(
        ordered_with(
            json!([{"kind": "container", "value": "set"}]),
            vec![json!({"kind": "unordered", "value": {"id": "set",
                "kind": "geometrical_set", "members": []}})],
        ),
        "is not a timeline",
    );
    // A lone root group is read as a sketch-only design's own order; beside other root groups
    // and no timeline there is no timeline to project.
    let mut root = ordered_with(json!([]), vec![]);
    root["scopes"] = json!([{"roots": ["sketches", "more"]}]);
    root["containers"] = json!([
        group(
            "sketches",
            json!([{"kind": "feature", "value": "sketch-a"}])
        ),
        group("more", json!([{"kind": "feature", "value": "sketch-b"}]))
    ]);
    declined(root, "only one timeline is projected");
    // A sketch listed in the group and the timeline both.
    declined(
        ordered_with(
            json!([{"kind": "container", "value": "sketches"},
                {"kind": "feature", "value": "sketch-a"}]),
            vec![group(
                "sketches",
                json!([{"kind": "feature", "value": "sketch-a"}]),
            )],
        ),
        "appears twice",
    );
}

#[test]
fn a_grouped_sketch_projects_as_it_does_in_the_timeline() {
    // A sketch with its own owner feature, then a block from another sketch: once with the
    // owner in the timeline, once held in a group at the start of it, as the Fusion decoder
    // states a sketch that no timeline item places.
    let features = || {
        vec![
            feature(3, "Loose", json!({"kind": "sketch", "value": sketch_id(3)})),
            feature(1, "Block", extrude(1, Some(blind(5.0)), new_body())),
        ]
    };
    let sketches = || vec![square_sketch(3, 3), square_sketch(1, 1)];
    let rows_of = |ir: &CadIr| -> Vec<(String, String)> {
        rows(ir)
            .iter()
            .map(|row| {
                (
                    row["id"].as_str().unwrap().to_owned(),
                    operation(row)["kind"].as_str().unwrap_or("").to_owned(),
                )
            })
            .collect()
    };
    let mut plain = design_only(features(), sketches(), None);
    let mut report = Report::default();
    let plain_written = project(&mut plain, &mut report).unwrap();
    assert_eq!(plain_written.unprojected, 0, "{:?}", codes(&report));

    let mut wire = crate::ir_wire::to_value(&design_only(features(), sketches(), None)).unwrap();
    let design = &mut wire["design"];
    design["containers"][0]["value"]["members"] = json!([
        {"kind": "container", "value": "f3d:design:container#sketches"},
        {"kind": "feature", "value": feature_id(1)}]);
    let containers = design["containers"].as_array_mut().unwrap();
    containers.push(group(
        "f3d:design:container#sketches",
        json!([{"kind": "feature", "value": feature_id(3)}]),
    ));
    // The model states its records in id order.
    containers.sort_by_key(|container| container["value"]["id"].as_str().unwrap().to_owned());
    let mut grouped = crate::ir_wire::from_str(&wire.to_string()).unwrap();
    let mut report = Report::default();
    let written = project(&mut grouped, &mut report).unwrap();
    assert_eq!(written.unprojected, 0, "{:?}", codes(&report));
    assert_eq!(
        (written.features, written.sketches),
        (plain_written.features, plain_written.sketches)
    );
    assert_eq!(rows_of(&grouped), rows_of(&plain));
    assert!(rows_of(&grouped)
        .iter()
        .any(|(id, _)| id.contains(&feature_id(3))));
}

#[test]
fn a_repeated_empty_timeline_is_declined() {
    let design = json!({
        "scopes": [{"roots": ["root"]}],
        "containers": [
            {"kind": "ordered", "value": {"id": "root", "kind": "timeline", "members": [
                {"kind": "container", "value": "child"},
                {"kind": "container", "value": "child"}]}},
            {"kind": "ordered", "value": {"id": "child", "kind": "timeline", "members": []}}
        ]
    });
    assert!(super::timeline::order(&design)
        .err()
        .unwrap()
        .contains("repeated or cyclic"));
}

pub(crate) fn construction(resolved: Value) -> Value {
    json!({"inputs": [], "after": [], "resolved_in": {}, "resolved": resolved})
}

pub(crate) fn xyz(v: [f64; 3]) -> Value {
    json!({"x": v[0], "y": v[1], "z": v[2]})
}

/// The text entity `n` of sketch `sketch`, with no letters stored.
pub(crate) fn sketch_text(n: u32, sketch: u32) -> Value {
    json!({"id": format!("test:design:sketch-entity#text{n}"), "sketch": sketch_id(sketch),
        "definition": {"kind": "defined", "value": {"form": {"kind": "text", "value": {
            "text": {"content": "AB", "height": lit(json!(5.0))}}}}},
        "roles": [], "native_options": {}, "source_settings": {}})
}

#[test]
fn a_moved_datum_states_its_place_and_not_how_it_was_made() {
    // A quarter turn around z, then 10 along x.
    let by = [
        [0.0, -1.0, 0.0, 10.0],
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
    ];
    let mut made = construction(json!({"origin": xyz([2.0, 3.0, 4.0]),
        "normal": xyz([1.0, 0.0, 0.0]), "x_axis": xyz([0.0, 1.0, 0.0])}));
    made["inputs"] = json!([{"role": {"subject": "whole", "relation": {"kind": "coincident"}},
        "reference": {"kind": "picks", "value": {"at": {"kind": "input"},
            "picks": {"kind": "named", "value": [
                {"target": {"kind": "datum", "value": {"feature": feature_id(9)}}}]}}}}]);
    let moved = super::datum::moved(&datum(1, "Plane", "plane", made), &by).unwrap();
    let element = &moved["definition"]["operation"]["value"]["element"];
    assert_eq!(element["kind"], "plane");
    assert_eq!(element["value"]["inputs"], json!([]));
    assert_eq!(
        element["value"]["resolved"],
        json!({"origin": xyz([7.0, 2.0, 4.0]), "normal": xyz([0.0, 1.0, 0.0]),
            "x_axis": xyz([-1.0, 0.0, 0.0])})
    );
    assert_eq!(moved["id"], feature_id(1));
    let _: cadmpeg_ir::design::feature::Feature = serde_json::from_value(moved).unwrap();

    let axis = datum(
        2,
        "Axis",
        "axis",
        construction(json!({"origin": xyz([2.0, 3.0, 4.0]), "direction": xyz([1.0, 0.0, 0.0])})),
    );
    let moved = super::datum::moved(&axis, &by).unwrap();
    assert_eq!(
        moved["definition"]["operation"]["value"]["element"]["value"]["resolved"],
        json!({"origin": xyz([7.0, 2.0, 4.0]), "direction": xyz([0.0, 1.0, 0.0])})
    );
    // A plane whose position the design does not state can't be placed.
    let mut open = datum(3, "Plane", "plane", construction(json!({})));
    open["definition"]["operation"]["value"]["element"]["value"]
        .as_object_mut()
        .unwrap()
        .remove("resolved");
    assert!(super::datum::moved(&open, &by).is_err());
}

pub(crate) fn datum(n: u32, name: &str, element: &str, construction: Value) -> Value {
    let value = if element == "points" {
        json!([construction])
    } else {
        construction
    };
    feature(
        n,
        name,
        json!({"kind": "datum", "value": {"element": {"kind": element, "value": value},
            "native_options": {}, "source_settings": {}}}),
    )
}

/// A length parameter of the part, `value` mm, or one that states no resolved value.
pub(crate) fn length_parameter(n: u32, name: &str, value: Option<f64>) -> Value {
    let mut row = json!({"id": format!("test:design:parameter#{n}"), "scope": SCOPE, "name": name,
        "kind": {"kind": "quantity", "value": {"length": 1, "mass": 0, "angle": 0, "time": 0}},
        "unit": [{"symbol": "mm", "power": 1}], "definition": {"kind": "driven"},
        "native_options": {}, "source_settings": {}});
    if let Some(value) = value {
        row["value"] = json!({"kind": "number", "value": value});
    }
    row
}

fn bound(n: u32) -> Value {
    json!({"kind": "parameter", "value": format!("test:design:parameter#{n}")})
}

fn blind_to(dimension: Value) -> Value {
    json!({"kind": "between", "start": {"kind": "at_origin"},
        "end": {"kind": "amount", "value": dimension}})
}

#[test]
fn datums_project_to_rows_and_do_not_decline() {
    let plane = construction(
        json!({"origin": xyz([0.0; 3]), "normal": xyz([0.0, 0.0, 1.0]),
        "x_axis": xyz([1.0, 0.0, 0.0])}),
    );
    let axis = construction(json!({"origin": xyz([0.0; 3]), "direction": xyz([1.0, 0.0, 0.0])}));
    let origin = construction(xyz([1.0, 2.0, 3.0]));
    let mut ir = design_only(
        vec![
            datum(1, "Origin", "points", origin),
            datum(2, "X Axis", "axis", axis),
            datum(3, "XY Plane", "plane", plane),
            feature(4, "Block", extrude(1, Some(blind(5.0)), new_body())),
        ],
        vec![square_sketch(1, 4)],
        None,
    );
    let mut report = Report::default();
    let written = project(&mut ir, &mut report).unwrap();
    assert_eq!(written.unprojected, 0, "{:?}", report);
    assert!(!codes(&report).contains(&CODE_FEATURE.to_owned()));
    let rows = rows(&ir);
    let kinds: Vec<&str> = rows
        .iter()
        .map(|row| operation(row)["kind"].as_str().unwrap())
        .collect();
    assert_eq!(
        kinds,
        [
            "datum_point",
            "datum_axis",
            "datum_plane",
            "sketch",
            "extrude"
        ]
    );
    assert_eq!(rows[0]["name"], "Origin");
    assert_eq!(rows[0]["source_properties"]["projected_from"], "design");
    assert_eq!(operation(&rows[0])["value"]["position"]["z"], 3.0);
    assert_eq!(operation(&rows[1])["value"]["axis"]["direction"]["x"], 1.0);
    let frame = &operation(&rows[2])["value"]["frame"];
    assert_eq!(frame["normal"]["z"], 1.0);
    assert_eq!(frame["u_axis"]["x"], 1.0);
}

fn creo_datum() -> Value {
    let mut row = datum(
        1,
        "Creo plane",
        "plane",
        construction(json!({"origin": xyz([0.0, 0.0, 4.0]),
            "normal": xyz([0.0, 0.0, 1.0]), "x_axis": xyz([1.0, 0.0, 0.0])})),
    );
    row["definition"]["operation"]["value"]["native_options"] = json!({
        "creo:row_classes": {"kind": "integer", "value": {"kind": "literal", "value": 12}},
        "creo:parents": {"kind": "integer", "value": {"kind": "literal", "value": 12}},
        "creo:parent_feature_ids": {"kind": "integer", "value": {"kind": "literal", "value": 7}},
        "creo:schema_class": {"kind": "integer", "value": {"kind": "literal", "value": 923}}
    });
    row
}

#[test]
fn creo_datum_provenance_converts_with_an_info_note() {
    let mut ir = design_only(vec![creo_datum()], vec![], None);
    let mut report = Report::default();
    let written = project(&mut ir, &mut report).unwrap();
    assert_eq!(written.unprojected, 0, "{report:?}");
    let projected = rows(&ir);
    assert_eq!(operation(&projected[0])["kind"], "datum_plane");
    assert_eq!(
        operation(&projected[0])["value"]["frame"]["origin"]["z"],
        4.0
    );
    let notes: Vec<_> = report
        .losses()
        .iter()
        .filter(|loss| loss.code.as_deref() == Some("design-history/native-options-kept"))
        .collect();
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0].severity, crate::Severity::Info);
    assert_eq!(notes[0].subject, "Creo plane");
    assert!(notes[0].detail.contains("creo:row_classes"));
    assert!(notes[0].detail.contains("creo:parents"));
    assert!(notes[0].detail.contains("creo:parent_feature_ids"));
    assert!(notes[0].detail.contains("creo:schema_class"));
}

#[test]
fn an_extrude_to_a_constructed_plane_ends_at_its_stored_position_with_a_note() {
    let plane = |after: Value| {
        json!({"kind":"between","start":{"kind":"at_origin"},"end":{"kind":"to_plane","value":{
            "inputs":[],"after":after,"resolved_in":{},"resolved":{"origin":xyz([0.0, 0.0, 8.0]),
            "normal":xyz([0.0, 0.0, 1.0]),"x_axis":xyz([1.0, 0.0, 0.0])}}}})
    };
    let moved = json!([{"kind":"translate","value":{"axis":"z",
        "distance":{"kind":"literal","value":2.0}}}]);
    for (after, noted) in [(moved, true), (json!([]), false)] {
        let mut ir = design_only(
            vec![feature(
                1,
                "Block",
                extrude(1, Some(plane(after)), new_body()),
            )],
            vec![square_sketch(1, 1)],
            None,
        );
        let mut report = Report::default();
        assert_eq!(project(&mut ir, &mut report).unwrap().unprojected, 0);
        let rows = rows(&ir);
        let row = rows
            .iter()
            .find(|row| operation(row)["kind"] == "extrude")
            .unwrap();
        assert_eq!(
            operation(row)["value"]["extent"]["side"]["termination"]["plane"]["origin"]["z"],
            8.0
        );
        assert_eq!(
            codes(&report).contains(&CODE_PLANE_LIMIT_FIXED.to_owned()),
            noted
        );
    }
}

/// A plane stated only by the datum of feature `n` that it lies on.
fn on_datum(n: u32) -> Value {
    json!({"inputs":[{"role":{"subject":"whole","relation":{"kind":"coincident"}},
        "reference":{"kind":"picks","value":{"at":{"kind":"input"},"picks":{"kind":"named",
            "value":[{"target":{"kind":"datum","value":{"feature":feature_id(n)}}}]}}}}],
        "after":[],"resolved_in":{}})
}

/// Two planes parallel to the sketch, 3 and 8 mm above it, and an extrude of the sketch.
fn between_datums(change: impl FnOnce(&mut Value)) -> CadIr {
    let plane = |z: f64| {
        construction(
            json!({"origin": xyz([4.0, 5.0, z]), "normal": xyz([0.0, 0.0, -1.0]),
            "x_axis": xyz([1.0, 0.0, 0.0])}),
        )
    };
    let mut block = extrude(1, Some(blind(5.0)), new_body());
    change(&mut block["value"]);
    design_only(
        vec![
            datum(1, "Low", "plane", plane(3.0)),
            datum(2, "High", "plane", plane(8.0)),
            feature(3, "Block", block),
        ],
        vec![square_sketch(1, 3)],
        None,
    )
}

fn block_row(ir: &CadIr) -> Value {
    let rows = rows(ir);
    let row = rows.iter().find(|row| operation(row)["kind"] == "extrude");
    operation(row.unwrap())["value"].clone()
}

#[test]
fn an_extrude_to_an_earlier_datum_plane_ends_where_the_plane_lies() {
    let mut ir = between_datums(|value| {
        value["span"]["end"] = json!({"kind":"to_plane","value":on_datum(2)});
    });
    let mut report = Report::default();
    assert_eq!(project(&mut ir, &mut report).unwrap().unprojected, 0);
    let row = block_row(&ir);
    let termination = &row["extent"]["side"]["termination"];
    assert_eq!(termination["kind"], "to_plane");
    assert_eq!(termination["plane"]["origin"]["z"], 8.0);
    assert!(codes(&report).contains(&CODE_PLANE_LIMIT_FIXED.to_owned()));
}

#[test]
fn an_extrude_from_an_earlier_datum_plane_starts_where_the_plane_lies() {
    let mut ir = between_datums(|value| {
        value["origin"] = json!({"kind":"plane","value":on_datum(1)});
        value["span"]["end"] = json!({"kind":"to_plane","value":on_datum(2)});
    });
    let mut report = Report::default();
    assert_eq!(project(&mut ir, &mut report).unwrap().unprojected, 0);
    let row = block_row(&ir);
    assert_eq!(row["start"]["kind"], "from_plane");
    assert_eq!(row["start"]["plane"]["origin"]["z"], 3.0);
    assert_eq!(
        row["extent"]["side"]["termination"]["plane"]["origin"]["z"],
        8.0
    );
    let notes: Vec<_> = report
        .losses()
        .iter()
        .filter(|loss| loss.code.as_deref() == Some(CODE_PLANE_LIMIT_FIXED))
        .collect();
    assert_eq!(notes.len(), 2);
    assert!(notes.iter().any(|note| note.detail.contains("starts at")));
}

/// An end at a plane parallel to the sketch, at height `z`.
fn to_plane(z: f64) -> Value {
    json!({"kind":"to_plane","value":{"inputs":[],"after":[],"resolved_in":{},
        "resolved":{"origin":xyz([1.0, 2.0, z]),"normal":xyz([0.0, 0.0, 1.0]),
            "x_axis":xyz([1.0, 0.0, 0.0])}}})
}

#[test]
fn stored_planes_on_one_side_of_the_sketch_become_a_slab_with_a_note() {
    let length = |v: f64| json!({"termination":{"kind":"blind","length":v}});
    for (start, end, extent, direction, begin) in [
        // From 3 to 8 mm ahead: 5 mm of material.
        (
            to_plane(3.0),
            to_plane(8.0),
            json!({"kind":"two_sided","first":length(8.0),"second":length(-3.0)}),
            "profile_normal",
            json!({"kind":"profile_plane"}),
        ),
        // From 8 to 3 mm behind: 5 mm of material.
        (
            to_plane(-8.0),
            to_plane(-3.0),
            json!({"kind":"two_sided","first":length(8.0),"second":length(-3.0)}),
            "reversed_profile_normal",
            json!({"kind":"profile_plane"}),
        ),
        // From 3 mm ahead through the whole part.
        (
            to_plane(3.0),
            json!({"kind":"through_all"}),
            json!({"kind":"one_sided","side":{"termination":{"kind":"through_all"}}}),
            "profile_normal",
            json!({"kind":"offset_profile_plane","offset":3.0}),
        ),
    ] {
        let mut ir = block(Some(json!({"kind":"between","start":start,"end":end})));
        let mut report = Report::default();
        assert_eq!(project(&mut ir, &mut report).unwrap().unprojected, 0);
        let rows = rows(&ir);
        let value = &operation(&rows[1])["value"];
        assert_eq!(value["extent"], extent);
        assert_eq!(value["direction"]["kind"], direction);
        assert_eq!(value["start"], begin);
        assert!(value.get("source_plane_limit").is_none());
        let notes = codes(&report);
        let notes = notes.iter().filter(|code| *code == CODE_PLANE_LIMIT_FIXED);
        assert_eq!(notes.count(), 1);
    }
}

#[test]
fn a_symmetric_extrude_to_a_plane_becomes_a_fixed_length_with_a_note() {
    let mut ir = block(Some(json!({"kind":"symmetric","limit":to_plane(-6.0)})));
    let mut report = Report::default();
    assert_eq!(project(&mut ir, &mut report).unwrap().unprojected, 0);
    assert_eq!(
        operation(&rows(&ir)[1])["value"]["extent"],
        json!({"kind":"symmetric","side":{"termination":{"kind":"blind","length":12.0}}})
    );
    assert!(codes(&report).contains(&CODE_PLANE_LIMIT_FIXED.to_owned()));
}

#[test]
fn a_plane_with_construction_identifiers_stays_at_its_stored_position_with_a_note() {
    let integer = |id: i64| json!({"kind":"integer","value":{"kind":"literal","value":id}});
    let mut row = creo_datum();
    row["definition"]["operation"]["value"]["native_options"] = json!({
        "solidedge:plane-construction-selector-object": integer(11),
        "solidedge:plane-first-parent-object": integer(12),
        "solidedge:plane-second-parent-object": integer(0),
        "solidedge:plane-third-parent-object": integer(0)
    });
    let mut ir = design_only(vec![row.clone()], vec![], None);
    let mut report = Report::default();
    assert_eq!(project(&mut ir, &mut report).unwrap().unprojected, 0);
    assert_eq!(
        operation(&rows(&ir)[0])["value"]["frame"]["origin"]["z"],
        4.0
    );
    assert!(report.losses().iter().any(|loss| {
        loss.code.as_deref() == Some("design-history/option-ignored")
            && loss.severity == crate::Severity::Info
            && loss.detail.contains("keeps its stored position")
    }));

    row["definition"]["operation"]["value"]["native_options"]["solidedge:unknown"] = integer(1);
    let mut ir = design_only(vec![row], vec![], None);
    let mut report = Report::default();
    assert_eq!(project(&mut ir, &mut report).unwrap().unprojected, 1);
    assert!(!report
        .losses()
        .iter()
        .any(|loss| loss.code.as_deref() == Some("design-history/option-ignored")));
}

#[test]
fn inventor_datum_display_flags_preserve_the_resolved_plane() {
    for flag in [true, false] {
        let mut row = creo_datum();
        row["definition"]["operation"]["value"]["native_options"] = json!({
            "inventor:origin_folder":{"kind":"bool","value":{"kind":"literal","value":flag}},
            "inventor:work_item_shown":{"kind":"bool","value":{"kind":"literal","value":flag}}
        });
        let mut ir = design_only(vec![row], vec![], None);
        let written = project(&mut ir, &mut Report::default()).unwrap();
        assert_eq!(written.unprojected, 0);
        assert_eq!(
            operation(&rows(&ir)[0])["value"]["frame"]["origin"]["z"],
            4.0
        );
    }
}

#[test]
fn creo_datum_unknown_option_is_refused_by_name() {
    let (key, value, reason) = (
        "native_options",
        json!({
            "creo:row_classes": {"kind": "integer", "value": {"kind": "literal", "value": 12}},
            "creo:parents": {"kind": "integer", "value": {"kind": "literal", "value": 12}},
            "creo:unknown": {"kind": "integer", "value": {"kind": "literal", "value": 12}}
        }),
        "datum native option creo:unknown is not supported yet",
    );
    let mut row = creo_datum();
    row["definition"]["operation"]["value"][key] = value;
    let mut ir = design_only(vec![row], vec![], None);
    let mut report = Report::default();
    let written = project(&mut ir, &mut report).unwrap();
    assert_eq!(written.unprojected, 1);
    let projected = rows(&ir);
    assert_eq!(operation(&projected[0])["kind"], "native");
    assert!(
        report
            .losses()
            .iter()
            .any(|loss| loss.code.as_deref() == Some(CODE_FEATURE) && loss.detail.contains(reason)),
        "{report:?}"
    );
    assert!(!report
        .losses()
        .iter()
        .any(|loss| loss.code.as_deref() == Some("design-history/native-options-kept")));
}

/// A datum plane as the Creo reader states one it could not place.
fn unplaced_plane(n: u32) -> Value {
    datum(
        n,
        "Unplaced",
        "plane",
        json!({"inputs": [{"reference": {"kind": "picks", "value": {"at": {"kind": "input"},
            "picks": {"kind": "unread"}}}}], "after": [], "resolved_in": {}}),
    )
}

fn pick_of(n: u32) -> Value {
    json!([{"reference": {"kind": "picks", "value": {"at": {"kind": "input"},
        "picks": {"kind": "named", "value": [{"target": {"kind": "datum",
            "value": {"feature": feature_id(n)}}}]}}}}])
}

/// Projects `later` behind the unplaced plane 1: whether the plane was left out, and the report.
fn behind_unplaced_plane(
    mut later: Vec<Value>,
    sketches: Vec<(Value, Vec<Value>)>,
) -> (bool, Report) {
    later.insert(0, unplaced_plane(1));
    let ir = design_only(later, sketches, None);
    let mut report = Report::default();
    let (rows, _) = super::project(&ir, &mut report).unwrap();
    let left_out = !rows["features"]
        .as_array()
        .unwrap()
        .iter()
        .any(|row| row["id"] == feature_id(1));
    (left_out, report)
}

fn block_feature(n: u32) -> Value {
    feature(n, "Block", extrude(1, Some(blind(3.0)), new_body()))
}

fn assert_plane_kept(later: Vec<Value>, sketches: Vec<(Value, Vec<Value>)>) {
    let (left_out, report) = behind_unplaced_plane(later, sketches);
    assert!(!left_out, "{report:?}");
    assert!(
        report.losses().iter().any(|loss| {
            loss.code.as_deref() == Some(CODE_FEATURE)
                && loss.subject == "Unplaced"
                && loss.detail.contains("its construction picks were not read")
        }),
        "{report:?}"
    );
    assert!(!report.losses().iter().any(|loss| {
        loss.code.as_deref() == Some(CODE_UNPLACED_PLANE) && loss.subject == "Unplaced"
    }));
}

#[test]
fn an_unused_unplaced_plane_is_left_out_with_a_note() {
    // A placed datum keeps its unread inputs; they can't change where it is.
    let mut placed = creo_datum();
    placed["id"] = json!(feature_id(3));
    placed["definition"]["operation"]["value"]["element"]["value"]["inputs"] =
        unplaced_plane(1)["definition"]["operation"]["value"]["element"]["value"]["inputs"].clone();
    let (left_out, report) =
        behind_unplaced_plane(vec![placed, block_feature(2)], vec![square_sketch(1, 2)]);
    assert!(left_out, "{report:?}");
    let note = report
        .losses()
        .iter()
        .find(|loss| loss.code.as_deref() == Some(CODE_UNPLACED_PLANE))
        .unwrap();
    assert_eq!(note.subject, "Unplaced");
    assert!(note.detail.contains("its position could not be read"));
    assert!(!report
        .losses()
        .iter()
        .any(|loss| loss.code.as_deref() == Some(CODE_FEATURE)));
}

#[test]
fn an_unread_edge_selection_cannot_use_an_unplaced_plane() {
    let flange = json!({"kind": "sheet_metal", "value": {
        "kind": {"kind": "flange", "value": {
            "edges": {"at": {"kind": "input"}, "picks": {"kind": "unread"}},
            "angle": {"kind": "literal", "value": 1.5}, "bend": {}}},
        "native_options": {}, "source_settings": {}}});
    let (left_out, report) = behind_unplaced_plane(vec![feature(2, "Flange", flange)], vec![]);
    assert!(left_out, "{report:?}");
}

#[test]
fn an_unread_boolean_target_cannot_use_an_unplaced_plane() {
    let mut later = block_feature(2);
    later["definition"]["operation"]["value"]["output"]["boolean"] = json!({"kind": "apply",
        "op": {"kind": "join"}, "targets": {"kind": "selected", "at": {"kind": "input"},
        "picks": {"kind": "unread"}}});
    let (left_out, report) = behind_unplaced_plane(vec![later], vec![square_sketch(1, 2)]);
    assert!(left_out, "{report:?}");
}

#[test]
fn an_unplaced_plane_a_sketch_uses_is_refused() {
    let (mut sketch, entities) = square_sketch(1, 2);
    sketch["plane"]["inputs"] = pick_of(1);
    sketch["plane"]["inputs"][0]["role"] =
        json!({"subject": "whole", "relation": {"kind": "coincident"}});
    assert_plane_kept(vec![block_feature(2)], vec![(sketch, entities)]);
}

#[test]
fn an_unplaced_plane_used_through_a_second_datum_is_refused() {
    let second = datum(
        2,
        "Second",
        "plane",
        json!({"inputs": pick_of(1), "after": [], "resolved_in": {}}),
    );
    assert_plane_kept(vec![second], vec![]);
}

#[test]
fn an_unplaced_plane_a_creo_parent_list_names_is_refused() {
    for key in ["creo:parent_feature_ids", "creo:strong_parent_feature_ids"] {
        let mut later = block_feature(2);
        later["definition"]["operation"]["value"]["native_options"] = json!({key:
            {"kind": "list", "value": [{"kind": "integer",
                "value": {"kind": "literal", "value": 1}}]}});
        assert_plane_kept(vec![later], vec![square_sketch(1, 2)]);
    }
}

#[test]
fn an_unread_reference_elsewhere_keeps_an_unplaced_plane_refused() {
    let (mut sketch, entities) = square_sketch(1, 2);
    sketch["plane"] =
        unplaced_plane(1)["definition"]["operation"]["value"]["element"]["value"].clone();
    sketch["plane"]["kind"] = json!("placed");
    assert_plane_kept(vec![block_feature(2)], vec![(sketch, entities)]);
    assert_plane_kept(vec![feature(2, "Unknown", native("test:unknown"))], vec![]);
}

#[test]
fn a_design_of_only_an_unused_unplaced_plane_has_no_history_rows() {
    let ir = design_only(vec![unplaced_plane(1)], vec![], None);
    let mut report = Report::default();
    assert!(super::project(&ir, &mut report).is_none());
    assert!(report
        .losses()
        .iter()
        .any(|loss| loss.code.as_deref() == Some(CODE_UNPLACED_PLANE)));
}

#[test]
fn a_parameter_bound_depth_projects_its_value_and_names_the_parameter() {
    let mut ir = design_with_parameters(
        vec![feature(
            1,
            "Block",
            extrude(1, Some(blind_to(bound(1))), new_body()),
        )],
        vec![square_sketch(1, 1)],
        None,
        vec![length_parameter(1, "Depth", Some(7.5))],
    );
    let mut report = Report::default();
    let written = project(&mut ir, &mut report).unwrap();
    assert_eq!(written.unprojected, 0);
    let rows = rows(&ir);
    let extrude = &rows[1];
    assert_eq!(operation(extrude)["kind"], "extrude");
    assert_eq!(
        operation(extrude)["value"]["extent"]["side"]["termination"]["length"],
        7.5
    );
    assert_eq!(extrude["source_properties"]["bound_parameter"], "Depth");
    assert_eq!(extrude["source_properties"]["projected_from"], "design");
    assert!(rows[0]["source_properties"]
        .get("bound_parameter")
        .is_none());
}

#[test]
fn an_extrude_depth_uses_a_neutral_variable_expression() {
    let mut depth = length_parameter(1, "Depth", None);
    depth["definition"] = json!({"kind":"expression","value":{"kind":"neutral",
        "value":{"text":"$0 / 2","refs":[{"target":{"kind":"parameter",
            "value":"test:design:parameter#2"}}],"measures":[]}}});
    let mut width = length_parameter(2, "Width", None);
    width["definition"] = json!({"kind":"expression","value":{"kind":"neutral",
        "value":{"text":"15[mm]","refs":[],"measures":[]}}});
    let mut ir = design_with_parameters(
        vec![feature(
            1,
            "Block",
            extrude(1, Some(blind_to(bound(1))), new_body()),
        )],
        vec![square_sketch(1, 1)],
        None,
        vec![width, depth],
    );
    let mut report = Report::default();
    let written = project(&mut ir, &mut report).unwrap();
    assert_eq!(written.unprojected, 0);
    let rows = rows(&ir);
    assert_eq!(
        operation(&rows[1])["value"]["extent"]["side"]["termination"]["length"],
        7.5
    );
    assert_eq!(rows[1]["source_properties"]["bound_parameter"], "Depth");
    assert!(codes(&report).contains(&"design-history/expression-evaluated".to_owned()));
}

#[test]
fn a_parameter_without_a_resolved_value_declines_naming_it() {
    let mut ir = design_with_parameters(
        vec![feature(
            1,
            "Block",
            extrude(1, Some(blind_to(bound(1))), new_body()),
        )],
        vec![square_sketch(1, 1)],
        None,
        vec![length_parameter(1, "Depth", None)],
    );
    let mut report = Report::default();
    let written = project(&mut ir, &mut report).unwrap();
    assert_eq!(written.unprojected, 1);
    assert_eq!(operation_kind(&ir), "native");
    let loss = report
        .losses()
        .iter()
        .find(|loss| loss.code.as_deref() == Some(CODE_FEATURE))
        .unwrap();
    assert!(loss.detail.contains("Depth"), "{}", loss.detail);
    assert!(loss.detail.contains("no resolved value"), "{}", loss.detail);
}

#[test]
fn a_dimension_naming_no_parameter_declines() {
    let mut ir = design_only(
        vec![feature(
            1,
            "Block",
            extrude(1, Some(blind_to(bound(9))), new_body()),
        )],
        vec![square_sketch(1, 1)],
        None,
    );
    let mut report = Report::default();
    project(&mut ir, &mut report).unwrap();
    assert_eq!(operation_kind(&ir), "native");
}

#[test]
fn an_unordered_group_at_the_root_projects_its_features_in_listed_order() {
    let mut ir = design_only(
        vec![
            feature(1, "First", native("test:a")),
            feature(2, "Second", native("test:b")),
        ],
        vec![],
        None,
    );
    let mut wire = crate::ir_wire::to_value(&ir).unwrap();
    wire["design"]["containers"] = json!([{"kind": "unordered", "value": {"id": TIMELINE,
        "kind": "group", "members": [
            {"kind": "feature", "value": feature_id(1)},
            {"kind": "feature", "value": feature_id(2)}]}}]);
    ir = crate::ir_wire::from_str(&wire.to_string()).unwrap();
    let mut report = Report::default();
    project(&mut ir, &mut report).unwrap();
    let names: Vec<String> = rows(&ir)
        .iter()
        .map(|row| row["name"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(names, ["First", "Second"]);
    assert!(!super::without_design_history(&ir));
    assert!(!codes(&report).contains(&CODE_DECLINED.to_owned()));
}

#[test]
fn an_unordered_group_that_is_not_the_root_refuses_its_dependent_members() {
    let ir = design_only(vec![feature(1, "First", native("test:a"))], vec![], None);
    let mut wire = crate::ir_wire::to_value(&ir).unwrap();
    wire["design"]["containers"] = json!([
        {"kind": "ordered", "value": {"id": TIMELINE, "kind": "timeline",
            "members": [{"kind": "container", "value": "test:design:container#2"}],
            "folders": [], "rollback": {"kind": "end"}}},
        {"kind": "unordered", "value": {"id": "test:design:container#2", "kind": "group",
            "members": [{"kind": "feature", "value": feature_id(1)}]}}]);
    let mut ir = crate::ir_wire::from_str(&wire.to_string()).unwrap();
    let mut report = Report::default();
    // The history is no longer declined whole: the group's members are refused by name and
    // whatever precedes them is kept.
    let written = project(&mut ir, &mut report).unwrap();
    assert_eq!((written.features, written.unprojected), (1, 1));
    assert!(!codes(&report).contains(&CODE_DECLINED.to_owned()));
    assert!(report
        .losses()
        .iter()
        .any(|loss| loss.detail.contains("unordered group")));
}
const OTHER_SCOPE: &str = "test:design:product-definition#2";

/// `design_only`, with the features numbered in `second` moved into the timeline of a second
/// scope, the history of a second product definition.
pub(crate) fn two_scopes(
    features: Vec<Value>,
    sketches: Vec<(Value, Vec<Value>)>,
    second: &[u32],
) -> CadIr {
    scopes(features, sketches, &[second])
}

/// `design_only`, with the features numbered in each of `others` moved into the timeline of a
/// scope of its own: scope `k + 2` holds `others[k]`, and the first scope keeps the rest.
pub(crate) fn scopes(
    features: Vec<Value>,
    sketches: Vec<(Value, Vec<Value>)>,
    others: &[&[u32]],
) -> CadIr {
    let ir = design_only(features, sketches, None);
    let mut wire = crate::ir_wire::to_value(&ir).unwrap();
    let design = &mut wire["design"];
    for (k, numbers) in others.iter().enumerate() {
        let moved: Vec<Value> = numbers
            .iter()
            .map(|n| json!({"kind": "feature", "value": feature_id(*n)}))
            .collect();
        let members = design["containers"][0]["value"]["members"]
            .as_array_mut()
            .unwrap();
        members.retain(|member| !moved.contains(member));
        let timeline = format!("test:design:container#{}", k + 2);
        let mut container = design["containers"][0].clone();
        container["value"]["id"] = json!(timeline);
        container["value"]["members"] = json!(moved);
        design["containers"].as_array_mut().unwrap().push(container);
        let mut scope = design["scopes"][0].clone();
        scope["definition"] = json!(format!("test:design:product-definition#{}", k + 2));
        scope["roots"] = json!([timeline]);
        design["scopes"].as_array_mut().unwrap().push(scope);
    }
    crate::ir_wire::from_str(&wire.to_string()).unwrap()
}

fn owner(row: &Value) -> Option<&str> {
    row["product_definition"].as_str()
}

#[test]
fn each_component_projects_its_own_history_under_its_definition() {
    let mut ir = two_scopes(
        vec![
            feature(1, "First block", extrude(1, Some(blind(5.0)), new_body())),
            feature(2, "Second block", extrude(2, Some(blind(6.0)), new_body())),
        ],
        vec![square_sketch(1, 1), square_sketch(2, 2)],
        &[2],
    );
    let mut report = Report::default();
    let written = project(&mut ir, &mut report).unwrap();
    assert_eq!(
        (written.features, written.sketches, written.unprojected),
        (4, 2, 0)
    );
    let rows = rows(&ir);
    let owned = |scope: &str| -> Vec<&str> {
        rows.iter()
            .filter(|row| owner(row) == Some(scope))
            .map(|row| row["name"].as_str().unwrap())
            .collect()
    };
    assert_eq!(owned(SCOPE), ["Sketch 1", "First block"]);
    assert_eq!(owned(OTHER_SCOPE), ["Sketch 2", "Second block"]);
    assert!(rows.iter().all(|row| operation(row)["kind"] != "native"));
}

/// A base feature that states no component, listed by the timeline of one that doesn't hold
/// its body, belongs to the definition that does. Left with the timeline's own component, it
/// is replayed beside that component's bodies as one body too many.
#[test]
fn a_base_feature_belongs_to_the_definition_that_holds_its_body() {
    const HOLDER: &str = "test:design:product-definition#3";
    let body = "synthetic:cube:body#0";
    let base = json!({"kind":"stored","value":{
        "bodies":[body],"tessellations":[],"origin":{"kind":"base"},
        "native_options":{},"source_settings":{}}});
    let ir = two_scopes(
        vec![
            feature(1, "Carried in", base),
            feature(2, "First block", extrude(1, Some(blind(5.0)), new_body())),
            feature(3, "Second block", extrude(2, Some(blind(6.0)), new_body())),
        ],
        vec![square_sketch(1, 1), square_sketch(2, 2)],
        &[3],
    );
    let mut wire = crate::ir_wire::to_value(&ir).unwrap();
    for definition in wire["model"]["product_definitions"].as_array_mut().unwrap() {
        definition["bodies"] = json!([]);
    }
    let owners = |wire: &Value| {
        let mut ir = crate::ir_wire::from_value(wire.clone()).unwrap();
        project(&mut ir, &mut Report::default()).unwrap();
        rows(&ir)
            .iter()
            .filter(|row| row["name"] == "Carried in" || row["name"] == "First block")
            .map(|row| owner(row).unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    // Nothing holds the body: the timeline's component is all there is to go by.
    assert_eq!(owners(&wire), [SCOPE, SCOPE]);
    wire["model"]["product_definitions"]
        .as_array_mut()
        .unwrap()
        .push(
            json!({"id":HOLDER,"storage":{"kind":"embedded"},"bom_properties":{},
            "bodies":[body],"occurrences":[],"instance_bodies":[]}),
        );
    assert_eq!(owners(&wire), [HOLDER, SCOPE]);
}

#[test]
fn a_design_of_one_scope_leaves_its_rows_unowned() {
    let mut ir = block(Some(blind(5.0)));
    project(&mut ir, &mut Report::default()).unwrap();
    assert!(rows(&ir).iter().all(|row| owner(row).is_none()));
}

#[test]
fn a_scope_that_spans_components_gives_each_feature_the_component_it_states() {
    let ir = design_only(
        vec![
            feature(1, "Root block", extrude(1, Some(blind(5.0)), new_body())),
            feature(2, "Part block", extrude(2, Some(blind(6.0)), new_body())),
        ],
        vec![square_sketch(1, 1), square_sketch(2, 2)],
        None,
    );
    let mut wire = crate::ir_wire::to_value(&ir).unwrap();
    wire["design"]["features"][1]["component"] = json!("test:design:product-definition#3");
    let mut ir = crate::ir_wire::from_str(&wire.to_string()).unwrap();
    let mut report = Report::default();
    project(&mut ir, &mut report).unwrap();
    let rows = rows(&ir);
    let by_name = |name: &str| rows.iter().find(|row| row["name"] == name).unwrap();
    assert_eq!(owner(by_name("Root block")), None);
    assert_eq!(
        owner(by_name("Part block")),
        Some("test:design:product-definition#3")
    );
    // The sketch the part's feature owns is the part's too.
    assert_eq!(
        owner(by_name("Sketch 2")),
        Some("test:design:product-definition#3")
    );
    assert!(!codes(&report).contains(&CODE_FEATURE.to_owned()));
}

#[test]
fn a_sketch_another_component_builds_is_read_where_it_is_built() {
    // The first scope's extrude uses the sketch of the second scope's feature, so the second
    // scope's rows come first.
    let mut ir = two_scopes(
        vec![
            feature(1, "Block", extrude(2, Some(blind(5.0)), new_body())),
            feature(2, "Layout", extrude(2, Some(blind(1.0)), new_body())),
        ],
        vec![square_sketch(2, 2)],
        &[2],
    );
    let mut report = Report::default();
    let written = project(&mut ir, &mut report).unwrap();
    assert_eq!(written.unprojected, 0);
    let rows = rows(&ir);
    let names: Vec<&str> = rows
        .iter()
        .map(|row| row["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["Sketch 2", "Layout", "Block"]);
    assert_eq!(owner(&rows[2]), Some(SCOPE));
    assert_eq!(owner(&rows[0]), Some(OTHER_SCOPE));
    assert_eq!(operation(&rows[2])["kind"], "extrude");
    assert_eq!(
        operation(&rows[2])["value"]["profile"]["value"],
        json!({"kind": "sketch", "value": sketch_id(2)})
    );
    assert_eq!(rows[2]["dependencies"], json!([rows[0]["id"]]));
}

#[test]
fn components_that_use_each_others_sketches_are_declined_by_name() {
    let mut ir = two_scopes(
        vec![
            feature(1, "Block", extrude(2, Some(blind(5.0)), new_body())),
            feature(2, "Layout", extrude(1, Some(blind(1.0)), new_body())),
        ],
        vec![square_sketch(1, 1), square_sketch(2, 2)],
        &[2],
    );
    let mut report = Report::default();
    assert!(project(&mut ir, &mut report).is_none());
    assert_eq!(codes(&report), [CODE_DECLINED]);
    assert!(report.losses()[0]
        .detail
        .contains("use each other's sketches"));
}

#[test]
fn a_component_that_has_no_history_of_its_own_does_not_stop_the_others() {
    let ir = block(Some(blind(5.0)));
    let mut wire = crate::ir_wire::to_value(&ir).unwrap();
    let mut empty = wire["design"]["scopes"][0].clone();
    empty["definition"] = json!(OTHER_SCOPE);
    empty["roots"] = json!([]);
    wire["design"]["scopes"].as_array_mut().unwrap().push(empty);
    let mut ir = crate::ir_wire::from_str(&wire.to_string()).unwrap();
    let mut report = Report::default();
    let written = project(&mut ir, &mut report).unwrap();
    assert_eq!(written.features, 2);
    assert!(rows(&ir).iter().all(|row| owner(row) == Some(SCOPE)));
}

#[test]
fn document_view_keeps_parameter_rows_when_a_fixture_edits_its_history() {
    let mut length = length_parameter(1, "Height", Some(10.0));
    length["position"] = json!(0);
    length["owner"] = json!({"kind": "feature", "value": feature_id(1)});
    let mut angle = length_parameter(2, "Angle", Some(std::f64::consts::FRAC_PI_2));
    angle["position"] = json!(1);
    angle["kind"]["value"] = json!({"length": 0, "mass": 0, "angle": 1, "time": 0});
    angle["unit"] = json!([{"symbol": "rad", "power": 1}]);
    let ir = design_with_parameters(
        vec![feature(
            1,
            "Base",
            json!({"kind": "native", "value": {
            "kind": "test:base", "native_options": {}, "source_settings": {}}}),
        )],
        Vec::new(),
        None,
        vec![length, angle],
    );
    let view = crate::ir_wire::to_value(&ir).unwrap();
    let rows = view["model"]["parameters"].as_array().unwrap();
    assert_eq!(rows[0]["name"], "Height");
    let height = rows.iter().find(|row| row["name"] == "Height").unwrap();
    assert_eq!(height["owner"], feature_id(1));
    assert_eq!(height["value"], json!({"kind": "length", "value": 10.0}));
    let angle = rows.iter().find(|row| row["name"] == "Angle").unwrap();
    assert_eq!(angle["value"]["kind"], "angle");
    assert!(
        (angle["value"]["value"].as_f64().unwrap() - std::f64::consts::FRAC_PI_2).abs() < 1e-12
    );
    let again = crate::ir_wire::from_value(view.clone()).unwrap();
    assert_eq!(crate::ir_wire::to_value(&again).unwrap(), view);
}

/// The typed Solid Edge first-solid shape, without reading a native file.
fn unread_join() -> Value {
    json!({"kind":"apply", "op":{"kind":"join"},
        "targets":{"kind":"selected","at":{"kind":"input"},"picks":{"kind":"unread"}}})
}

#[test]
fn unread_join_targets_create_the_first_solid() {
    // An explicit sketch feature precedes the first solid; its named pick,
    // profile normal, profile plane and blind span must all survive projection.
    let mut ir = design_only(
        vec![
            feature(1, "Sketch", json!({"kind":"sketch","value":sketch_id(1)})),
            feature(
                2,
                "First solid",
                extrude(1, Some(blind(5.0)), unread_join()),
            ),
        ],
        vec![square_sketch(1, 1)],
        None,
    );
    let written = project(&mut ir, &mut Report::default()).unwrap();
    assert_eq!(written.unprojected, 0);
    let projected = rows(&ir);
    let op = operation(projected.last().unwrap());
    assert_eq!(op["kind"], "extrude");
    assert_eq!(op["value"]["op"], "new_body");
    assert_eq!(
        op["value"]["profile"]["value"],
        json!({"kind":"sketch","value":sketch_id(1)})
    );
    assert_eq!(op["value"]["direction"]["kind"], "profile_normal");
    assert_eq!(op["value"]["start"]["kind"], "profile_plane");
    assert_eq!(op["value"]["extent"]["side"]["termination"]["length"], 5.0);
}

#[test]
fn unread_join_targets_after_a_possible_body_are_refused_by_name() {
    for preceding in [
        extrude(1, Some(blind(5.0)), new_body()),
        native("test:unknown"),
    ] {
        let mut ir = design_only(
            vec![
                feature(1, "Earlier", preceding),
                feature(2, "Join", extrude(2, Some(blind(3.0)), unread_join())),
            ],
            vec![square_sketch(1, 1), square_sketch(2, 2)],
            None,
        );
        let mut report = Report::default();
        project(&mut ir, &mut report).unwrap();
        assert_eq!(operation(rows(&ir).last().unwrap())["kind"], "native");
        assert!(report
            .losses()
            .iter()
            .any(|loss| loss.code.as_deref() == Some(CODE_FEATURE)
                && loss.subject == "Join"
                && loss.detail.contains("unread join targets")));
    }
}

#[test]
fn structural_native_nodes_project_without_a_refusal() {
    // The shared projection must not depend on the source codec's namespace. A native kind is
    // always `codec:name`, so a bare name cannot be stated at all.
    for kind in [
        "test:tree_node",
        "onshape:tree_node",
        "fusion:tree_node",
        "freecad:tree_node",
    ] {
        let ir = design_only(
            vec![feature(1, "Structural node", native(kind))],
            Vec::new(),
            None,
        );
        let mut report = Report::default();
        let (rows, projected) = super::project(&ir, &mut report).unwrap();
        assert_eq!(projected.unprojected, 0, "{kind}");
        assert_eq!(projected.features, 1);
        assert_eq!(
            rows["features"][0]["definition"]["value"]["kind"],
            "tree_node"
        );
    }
}

#[test]
fn refused_sheet_rule_keeps_its_reason_on_the_native_row() {
    let mut ir = design_only(
        vec![feature(
            1,
            "Wall",
            json!({"kind":"sheet_metal","value":{
                "kind":{"kind":"wall","value":{
                    "profile":whole_sketch(1),
                    "rule":"test:design:sheet-metal-rule#unsupported-relief"
                }},"native_options":{},"source_settings":{}
            }}),
        )],
        vec![square_sketch(1, 2)],
        None,
    );
    let mut report = Report::default();
    let written = project(&mut ir, &mut report).unwrap();
    assert_eq!(written.unprojected, 1);
    let rows = rows(&ir);
    let wall = rows.iter().find(|row| row["name"] == "Wall").unwrap();
    let reason = operation(wall)["value"]["projection_reason"]
        .as_str()
        .unwrap();
    assert!(
        reason.contains("sheet-metal rule") && reason.contains("not resolved"),
        "{reason}"
    );
}

#[test]
fn unordered_sketch_owners_remain_editable_history() {
    let ir = design_only(
        vec![feature(
            1,
            "Sketch",
            json!({"kind": "sketch", "value": sketch_id(1)}),
        )],
        vec![square_sketch(1, 1)],
        None,
    );
    let mut wire = crate::ir_wire::to_value(&ir).unwrap();
    wire["design"]["containers"][0] = json!({"kind": "unordered", "value": {
        "id": TIMELINE, "kind": "group",
        "members": [{"kind": "feature", "value": feature_id(1)}]
    }});
    let ir = crate::ir_wire::from_value(wire).unwrap();
    assert!(!super::without_design_history(&ir));
    let (rows, written) = super::project(&ir, &mut Report::default()).unwrap();
    assert_eq!(written.features, 1);
    assert_eq!(written.sketches, 1);
    assert_eq!(operation(&rows["features"][0])["kind"], "sketch");
}

#[test]
fn unordered_snapshots_keep_sketches_without_inventing_a_timeline() {
    let mut ir = design_only(
        Vec::new(),
        (1..=6).map(|n| square_sketch(n, n)).collect(),
        None,
    );
    let mut wire = crate::ir_wire::to_value(&ir).unwrap();
    wire["design"]["containers"][0] = json!({"kind": "unordered", "value": {
        "id": TIMELINE, "kind": "group", "members": []
    }});
    ir = crate::ir_wire::from_str(&wire.to_string()).unwrap();
    let bodies = ir.geometry.bodies.clone();
    assert!(super::without_design_history(&ir));
    let mut report = Report::default();
    let (rows, written) = super::project(&ir, &mut report).unwrap();
    assert_eq!(written.sketches, 6);
    assert_eq!(written.features, 0);
    assert_eq!(written.unprojected, 0);
    assert!(!codes(&report).contains(&CODE_DECLINED.to_owned()));
    let view = crate::ir_wire::to_value(&ir).unwrap();
    assert_eq!(view["model"]["sketches"], rows["sketches"]);
    assert!(rows["features"].as_array().unwrap().is_empty());
    assert_eq!(rows["sketch_entities"].as_array().unwrap().len(), 24);
    assert_eq!(
        serde_json::to_value(&ir.geometry.bodies).unwrap(),
        serde_json::to_value(bodies).unwrap()
    );
    assert_eq!(rows["sketches"].as_array().unwrap().len(), 6);
    // An ordered timeline must continue through the existing history path.
    let ordered = design_only(Vec::new(), vec![square_sketch(1, 1)], None);
    assert!(!super::without_design_history(&ordered));
}

const SECTIONS: &str = "test:design:container#9";

/// A block (owned sketch 1) whose scope has a second root: a group holding a feature that
/// only owns sketch 2, the way the Creo decoder states the sections no feature lists.
fn timeline_beside_section_group(extra_entities: Vec<Value>) -> CadIr {
    let (sketch_two, mut entities) = square_sketch(2, 2);
    entities.extend(extra_entities);
    let ir = design_only(
        vec![
            feature(1, "Block", extrude(1, Some(blind(5.0)), new_body())),
            feature(
                2,
                "Section",
                json!({"kind": "sketch", "value": sketch_id(2)}),
            ),
        ],
        vec![square_sketch(1, 1), (sketch_two, entities)],
        None,
    );
    let mut wire = crate::ir_wire::to_value(&ir).unwrap();
    let design = &mut wire["design"];
    design["containers"] = json!([
        {"kind": "ordered", "value": {"id": TIMELINE, "kind": "timeline",
            "members": [{"kind": "feature", "value": feature_id(1)}],
            "folders": [], "rollback": {"kind": "end"}}},
        group(SECTIONS, json!([{"kind": "feature", "value": feature_id(2)}])),
    ]);
    design["scopes"][0]["roots"] = json!([TIMELINE, SECTIONS]);
    crate::ir_wire::from_str(&wire.to_string()).unwrap()
}

#[test]
fn a_timeline_beside_a_group_of_sections_projects_the_timeline_then_the_sections() {
    let mut ir = timeline_beside_section_group(Vec::new());
    let mut report = Report::default();
    let written = project(&mut ir, &mut report).unwrap();
    assert_eq!((written.features, written.sketches), (3, 2));
    let ids: Vec<String> = rows(&ir)
        .iter()
        .map(|row| row["id"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(
        ids,
        [
            format!("{}/sketch/1", feature_id(1)),
            feature_id(1),
            feature_id(2)
        ]
    );
    assert!(codes(&report).contains(&CODE_PROJECTED.to_owned()));
    assert!(!codes(&report).contains(&CODE_DECLINED.to_owned()));
}

fn independent_modeling_roots() -> Value {
    let ir = design_only(
        vec![
            feature(1, "Primary", extrude(1, Some(blind(5.0)), new_body())),
            feature(2, "Other", extrude(2, Some(blind(3.0)), new_body())),
        ],
        vec![square_sketch(1, 1), square_sketch(2, 2)],
        None,
    );
    let mut wire = crate::ir_wire::to_value(&ir).unwrap();
    wire["design"]["containers"] = json!([
        {"kind":"ordered", "value":{"id":TIMELINE, "kind":"timeline",
            "members":[{"kind":"feature", "value":feature_id(1)}],
            "folders":[], "rollback":{"kind":"end"}}},
        {"kind":"ordered", "value":{"id":SECTIONS, "kind":"timeline",
            "members":[{"kind":"feature", "value":feature_id(2)}],
            "folders":[], "rollback":{"kind":"end"}}}
    ]);
    wire["design"]["scopes"][0]["roots"] = json!([TIMELINE, SECTIONS]);
    wire
}

#[test]
fn independent_modeling_roots_keep_the_primary_prefix() {
    let wire = independent_modeling_roots();
    let order = super::timeline::order(&wire["design"]).unwrap();
    assert_eq!(order.members, [feature_id(1), feature_id(2)]);
    assert!(!order.refusals.contains_key(&feature_id(1)));
    assert!(order.refusals[&feature_id(2)].contains("imported geometry"));
    let ir = crate::ir_wire::from_value(wire).unwrap();
    let (projected, written) = super::project(&ir, &mut Report::default()).unwrap();
    assert_eq!(written.unprojected, 1);
    let features = projected["features"].as_array().unwrap();
    assert_eq!(
        operation(features.iter().find(|f| f["id"] == feature_id(1)).unwrap())["kind"],
        "extrude"
    );
    assert_eq!(
        operation(features.iter().find(|f| f["id"] == feature_id(2)).unwrap())["kind"],
        "native"
    );
}

#[test]
fn freecad_imported_roots_keep_independent_sketch_owners() {
    let mut wire = independent_modeling_roots();
    let sketch = feature_id(3);
    wire["design"]["features"]
        .as_array_mut()
        .unwrap()
        .push(json!({
            "id":sketch,"definition":{"operation":{"kind":"sketch","value":{}}}
        }));
    wire["design"]["containers"][1]["value"]["members"]
        .as_array_mut()
        .unwrap()
        .push(json!({"kind":"feature","value":sketch}));
    let order = super::timeline::order(&wire["design"]).unwrap();
    assert!(order.members.contains(&sketch));
    assert!(!order.refusals.contains_key(&sketch));
    assert!(order.refusals.contains_key(&feature_id(2)));
}

#[test]
fn a_freecad_root_that_only_extrudes_a_new_body_keeps_its_history() {
    let pad = "fcstd:design:feature#Pad001";
    let extrude = |boolean: &str| {
        json!({"id":pad,"definition":{"operation":{"kind":"extrude","value":{
            "output":{"body":{"kind":"solid"},"boolean":{"kind":boolean}}}}}})
    };
    let with = |boolean: &str| {
        let mut wire = independent_modeling_roots();
        let features = wire["design"]["features"].as_array_mut().unwrap();
        features.retain(|row| row["id"] != feature_id(2));
        features.push(extrude(boolean));
        wire["design"]["containers"][1]["value"]["members"] =
            json!([{"kind":"feature","value":pad}]);
        wire
    };
    let order = super::timeline::order(&with("new_body")["design"]).unwrap();
    assert!(order.refusals.is_empty(), "{:?}", order.refusals);

    // A join could reach the first root's body.
    let order = super::timeline::order(&with("apply")["design"]).unwrap();
    assert!(order.refusals.contains_key(pad));

    // A moved body would be built in the wrong place.
    let mut moved = with("new_body");
    moved["design"]["containers"][1]["value"]["placement"] = json!({"inputs":[],"after":[]});
    let order = super::timeline::order(&moved["design"]).unwrap();
    assert!(order.refusals.contains_key(pad));
}

#[test]
fn independent_shape_binder_planes_do_not_join_solid_timelines() {
    let mut wire = independent_modeling_roots();
    let plane = feature_id(3);
    let binder = "fcstd:design:feature#PlaneCopy";
    wire["design"]["features"].as_array_mut().unwrap().extend([
        json!({"id":plane,"definition":{"operation":{"kind":"datum","value":{
            "element":{"kind":"plane"}}}}}),
        json!({"id":binder,"definition":{"operation":{"kind":"stored","value":{
            "bodies":[],"tessellations":[],"native_options":{},"source_settings":{},
            "origin":{"kind":"linked","source":{"picks":{"kind":"named","value":[{
                "target":{"kind":"datum","value":{"feature":plane}}}]}}}
        }}}}),
    ]);
    wire["design"]["containers"][0]["value"]["members"]
        .as_array_mut()
        .unwrap()
        .push(json!({"kind":"feature","value":plane}));
    wire["design"]["containers"][1]["value"]["members"]
        .as_array_mut()
        .unwrap()
        .insert(0, json!({"kind":"feature","value":binder}));
    let order = super::timeline::order(&wire["design"]).unwrap();
    assert!(!order.refusals.contains_key(binder));
    assert!(!order.refusals.contains_key(&feature_id(1)));
    assert!(order.refusals[&feature_id(2)].contains("multiple modeling timelines"));

    // A stored solid must not acquire the construction-plane exception.
    wire["design"]["features"][3]["definition"]["operation"]["value"]["bodies"] = json!(["solid"]);
    let order = super::timeline::order(&wire["design"]).unwrap();
    assert!(order.refusals.contains_key(binder));
}

#[test]
fn a_native_consumer_in_an_imported_root_keeps_the_primary_prefix() {
    let mut wire = independent_modeling_roots();
    wire["design"]["features"][1]["definition"]["operation"] =
        json!({"kind":"native","value":"synthetic binder"});
    wire["design"]["features"][1]["inputs"] = json!([{"kind":"feature","value":feature_id(1)}]);
    let order = super::timeline::order(&wire["design"]).unwrap();
    assert!(!order.refusals.contains_key(&feature_id(1)));
    assert!(order.refusals[&feature_id(2)].contains("imported geometry"));
}

#[test]
fn a_primary_native_consumer_keeps_the_earlier_prefix() {
    let mut wire = independent_modeling_roots();
    let mut consumer = wire["design"]["features"][1].clone();
    consumer["id"] = json!(feature_id(3));
    consumer["definition"]["operation"] = json!({"kind":"native","value":"synthetic binder"});
    consumer["inputs"] = json!([{"kind":"feature","value":feature_id(2)}]);
    wire["design"]["features"]
        .as_array_mut()
        .unwrap()
        .push(consumer);
    wire["design"]["containers"][0]["value"]["members"]
        .as_array_mut()
        .unwrap()
        .push(json!({"kind":"feature","value":feature_id(3)}));
    for operation in [
        json!({"kind":"native","value":"synthetic binder"}),
        json!({"kind":"stored","value":{"bodies":[],"origin":{"kind":"linked"}}}),
    ] {
        wire["design"]["features"][2]["definition"]["operation"] = operation;
        let order = super::timeline::order(&wire["design"]).unwrap();
        assert!(!order.refusals.contains_key(&feature_id(1)));
        assert!(order.refusals[&feature_id(3)].contains("cross-root"));
    }
}

#[test]
fn cross_root_consumption_is_declined() {
    for (consumer, producer) in [(0, 2), (1, 1)] {
        let mut wire = independent_modeling_roots();
        wire["design"]["features"][consumer]["inputs"] =
            json!([{"kind":"feature", "value":feature_id(producer)}]);
        let order = super::timeline::order(&wire["design"]).unwrap();
        assert!(order.refusals[&feature_id(consumer as u32 + 1)].contains("cross-root"));
    }
}

#[test]
fn cross_root_named_body_consumption_is_declined() {
    use cadmpeg_ir::design::names::{GenerationRole, NameEntry, NameKind, TopoName};
    use cadmpeg_ir::design::refs::EntityRef;
    let mut ir = crate::ir_wire::from_value(independent_modeling_roots()).unwrap();
    let body = ir.geometry.bodies[0].id.clone();
    let mut entries = ir.design.names.entries().clone();
    entries.insert(
        EntityRef::Body(body.clone()),
        NameEntry {
            name: Some(TopoName::Generated {
                kind: NameKind::Body,
                feature: ir.design.features[0].id.clone(),
                role: Some(GenerationRole::Body),
                generator: None,
                index: None,
            }),
            native: None,
        },
    );
    ir.design.names = entries.into();
    let mut wire = crate::ir_wire::to_value(&ir).unwrap();
    wire["design"]["features"][1]["inputs"] = json!([{"kind":"body", "value":body}]);
    let order = super::timeline::order(&wire["design"]).unwrap();
    assert!(order.refusals[&feature_id(2)].contains("cross-root"));
}

fn defined_entity(n: u32, form: Value, solved: Option<Value>) -> Value {
    let mut definition = json!({"kind": "defined", "value": {"form": form}});
    if let Some(solved) = solved {
        definition["value"]["solved"] = solved;
    }
    json!({"id": format!("test:design:sketch-entity#{n}"), "sketch": sketch_id(2),
        "definition": definition, "roles": [], "construction": true,
        "native_options": {}, "source_settings": {}})
}

#[test]
fn a_sketch_whose_text_cannot_be_written_keeps_its_curves() {
    let read = |picks: Option<Value>| {
        let (sketch, mut entities) = square_sketch(1, 1);
        entities.push(sketch_text(9, 1));
        let mut features = vec![feature(
            1,
            "Label",
            json!({"kind": "sketch", "value": sketch_id(1)}),
        )];
        if let Some(target) = picks {
            let mut cut = extrude(1, Some(blind(5.0)), new_body());
            cut["value"]["profile"]["picks"]["value"] = json!([{"target": target}]);
            features.push(feature(2, "Extrude", cut));
        }
        let mut ir = design_only(features, vec![(sketch, entities)], None);
        let mut report = Report::default();
        project(&mut ir, &mut report).unwrap();
        let steps: Vec<Value> = rows(&ir).iter().map(|row| operation(row).clone()).collect();
        (steps, ir, report)
    };
    // Nothing uses the sketch: its four lines stay, and the report names the missing text.
    let (steps, ir, report) = read(None);
    assert_eq!(steps[0]["kind"], "sketch");
    let wire = crate::ir_wire::to_value(&ir).unwrap();
    assert_eq!(
        wire["model"]["sketch_entities"].as_array().unwrap().len(),
        4
    );
    assert!(codes(&report).contains(&super::CODE_TEXT_LEFT_OUT.to_owned()));
    assert!(!codes(&report).contains(&super::CODE_NO_GEOMETRY.to_owned()));

    // A step that takes the whole sketch, or the text itself, would take the letters: that step
    // alone is refused.
    for target in [
        json!({"kind": "sketch", "value": sketch_id(1)}),
        json!({"kind": "sketch_entity", "value": "test:design:sketch-entity#text9"}),
    ] {
        let (steps, _, report) = read(Some(target));
        assert_eq!(steps[0]["kind"], "sketch");
        assert_eq!(steps[1]["kind"], "native", "{}", steps[1]);
        let reason = steps[1]["value"]["projection_reason"].as_str().unwrap();
        assert!(
            reason.contains("the letters of the sketch text"),
            "{reason}"
        );
        assert!(codes(&report).contains(&super::CODE_TEXT_LEFT_OUT.to_owned()));
    }
}

#[test]
fn a_text_that_cannot_be_written_leaves_the_other_curves_and_the_later_steps() {
    let (sketch, mut entities) = square_sketch(1, 1);
    let boundary: Vec<Value> = entities
        .iter()
        .map(|edge| json!({"entity": edge["id"], "reversed": false}))
        .collect();
    entities.push(sketch_text(9, 1));
    // The later step takes the square beside the text.
    let mut raised = extrude(1, Some(blind(5.0)), new_body());
    raised["value"]["profile"]["picks"]["value"] = json!([{"target": {"kind": "sketch_region",
        "value": {"sketch": sketch_id(1), "region": {"outer": boundary, "holes": []}}}}]);
    let mut ir = design_only(
        vec![
            feature(1, "Label", json!({"kind": "sketch", "value": sketch_id(1)})),
            feature(2, "Raised", raised),
        ],
        vec![(sketch, entities)],
        None,
    );
    let mut report = Report::default();
    project(&mut ir, &mut report).unwrap();
    let steps: Vec<Value> = rows(&ir).iter().map(|row| operation(row).clone()).collect();
    assert_eq!(steps[0]["kind"], "sketch");
    assert_eq!(steps[1]["kind"], "extrude", "{:?}", report.losses());
    let wire = crate::ir_wire::to_value(&ir).unwrap();
    assert_eq!(
        wire["model"]["sketch_entities"].as_array().unwrap().len(),
        4
    );
    assert!(codes(&report).contains(&super::CODE_TEXT_LEFT_OUT.to_owned()));
}

#[test]
fn a_whole_sketch_of_text_alone_is_a_profile_at_its_anchor() {
    let read = |font: &str, anchored: bool, beside_lines: bool| {
        let (sketch, lines) = square_sketch(1, 1);
        let mut label = sketch_text(9, 1);
        label["definition"]["value"]["form"]["value"]["text"] = json!({"content": "17",
            "font": font, "height": lit(json!(5.0)), "angle": lit(json!(0.5))});
        let id = label["id"].clone();
        let mut entities = if beside_lines { lines } else { Vec::new() };
        entities.push(label);
        if anchored {
            entities.push(json!({"id": "test:design:sketch-entity#anchor9",
                "sketch": sketch_id(1), "construction": true,
                "definition": {"kind": "free",
                    "value": {"kind": "point", "value": {"u": 1.0, "v": 2.0}}},
                "roles": [{"of": id, "role": {"kind": "anchor"}}],
                "native_options": {}, "source_settings": {}}));
        }
        let mut cut = extrude(1, Some(blind(5.0)), new_body());
        cut["value"]["profile"]["picks"]["value"] =
            json!([{"target": {"kind": "sketch", "value": sketch_id(1)}}]);
        let features = vec![
            feature(1, "Label", json!({"kind": "sketch", "value": sketch_id(1)})),
            feature(2, "Extrude", cut),
        ];
        let mut ir = design_only(features, vec![(sketch, entities)], None);
        let mut report = Report::default();
        project(&mut ir, &mut report).unwrap();
        (ir, report)
    };

    let (ir, report) = read("OpenSans-BoldItalic.ttf", true, false);
    assert_eq!(operation(&rows(&ir)[1])["kind"], "extrude");
    assert!(!codes(&report).contains(&super::CODE_TEXT_LEFT_OUT.to_owned()));
    assert!(!codes(&report).contains(&super::CODE_NO_GEOMETRY.to_owned()));
    let wire = crate::ir_wire::to_value(&ir).unwrap();
    let letters: Vec<&Value> = wire["model"]["sketch_entities"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["geometry"]["kind"] == "text")
        .collect();
    assert_eq!(letters.len(), 1);
    assert_eq!(
        letters[0]["geometry"],
        json!({"kind": "text", "text": "17", "font_family": "OpenSans", "height": 5.0,
            "placement": {"anchor": {"u": 1.0, "v": 2.0}, "rotation": 0.5},
            "font_weight": 700, "italic": true})
    );

    // No anchor states no place, a curve beside the text could miss missing letters, and an
    // unknown file style names no face: the step that takes the letters is refused.
    for (font, anchored, beside_lines) in [
        ("Sans", false, false),
        ("Sans", true, true),
        ("Sans-Condensed.ttf", true, false),
    ] {
        let (ir, _) = read(font, anchored, beside_lines);
        assert_eq!(operation(&rows(&ir)[1])["kind"], "native", "{font}");
    }
}

#[test]
fn a_defined_entity_with_no_curve_carries_no_geometry_and_is_reported() {
    let saved = defined_entity(
        90,
        json!({"kind": "native", "value": "creo:saved_dummy"}),
        None,
    );
    let mut ir = timeline_beside_section_group(vec![saved]);
    let mut report = Report::default();
    project(&mut ir, &mut report).unwrap();
    let wire = crate::ir_wire::to_value(&ir).unwrap()["model"].clone();
    // The four square sides and the first sketch's four: the defined entity has no row.
    assert_eq!(wire["sketch_entities"].as_array().unwrap().len(), 8);
    let note = report
        .losses()
        .iter()
        .find(|loss| loss.code.as_deref() == Some(super::CODE_NO_GEOMETRY))
        .unwrap();
    assert!(note.detail.contains("sketch-entity#90 (creo:saved_dummy)"));
    assert!(!codes(&report).contains(&CODE_DECLINED.to_owned()));
}

#[test]
fn a_defined_entity_with_a_solved_curve_projects_that_curve_as_construction() {
    let solved = json!({"kind": "point", "value": {"u": 2.0, "v": 3.0}});
    let datum = defined_entity(
        91,
        json!({"kind": "native", "value": "creo:point"}),
        Some(solved),
    );
    let mut ir = timeline_beside_section_group(vec![datum]);
    let mut report = Report::default();
    project(&mut ir, &mut report).unwrap();
    let wire = crate::ir_wire::to_value(&ir).unwrap()["model"].clone();
    let rows = wire["sketch_entities"].as_array().unwrap();
    assert_eq!(rows.len(), 9);
    let row = rows
        .iter()
        .find(|row| row["id"] == "test:design:sketch-entity#91")
        .unwrap();
    assert_eq!(row["construction"], true);
    assert_eq!(row["geometry"]["kind"], "point");
    assert_eq!(row["geometry"]["position"], json!({"u": 2.0, "v": 3.0}));
    assert!(!codes(&report).contains(&super::CODE_NO_GEOMETRY.to_owned()));
}

#[test]
fn unbound_final_parts_keep_the_timeline_and_name_the_loss() {
    let ir = design_only(
        vec![
            feature(1, "First", extrude(1, Some(blind(5.0)), new_body())),
            feature(2, "Second", extrude(1, Some(blind(2.0)), new_body())),
        ],
        vec![square_sketch(1, 1)],
        None,
    );
    assert!(!ir.geometry.bodies.is_empty());
    let mut report = Report::default();
    let (projected, written) = super::project(&ir, &mut report).unwrap();
    assert_eq!(
        (written.features, written.sketches, written.unprojected),
        (3, 1, 0)
    );
    let rows = projected["features"].as_array().unwrap();
    assert_eq!(operation(&rows[0])["kind"], "sketch");
    assert_eq!(rows[1]["id"], feature_id(1));
    assert_eq!(rows[2]["id"], feature_id(2));
    assert!(rows.iter().all(|row| row["outputs"] == json!([])));
    assert!(codes(&report).contains(&super::CODE_UNBOUND_PARTS.to_owned()));
    assert!(!codes(&report).contains(&CODE_DECLINED.to_owned()));
}

#[test]
fn assembly_operations_do_not_become_part_history_blockers() {
    let ir = block(Some(blind(3.0)));
    let mut design = serde_json::to_value(&ir.design).unwrap();
    let features = design["features"].as_array_mut().unwrap();
    features.extend([
        feature(2, "Joint", json!({"kind":"joint","value":{}})),
        feature(3, "Rigid group", json!({"kind":"rigid_group","value":{}})),
        feature(4, "Later body", extrude(1, Some(blind(5.0)), new_body())),
    ]);
    design["containers"][0]["value"]["members"] = json!((1..=4)
        .map(|n| json!({"kind":"feature","value":feature_id(n)}))
        .collect::<Vec<_>>());
    let plan = super::Plan::new(&design).unwrap();
    let sketches = super::sketch::Sketches::new(&design);
    let binder = super::parameters::Binder::new(&design);
    let mut rows = super::Rows::default();
    let mut report = Report::default();
    for id in &plan.order.members {
        plan.feature(id, &sketches, &binder, &mut rows, &mut report);
    }
    let operations: Vec<_> = rows
        .features
        .iter()
        .filter_map(|row| {
            row.pointer("/definition/value/kind")
                .and_then(Value::as_str)
        })
        .collect();
    assert_eq!(
        operations,
        [
            "sketch",
            "extrude",
            "assembly_joint",
            "assembly_joint",
            "extrude"
        ]
    );
    assert_eq!(
        rows.features[2]["definition"]["value"]["value"]["joint"],
        feature_id(2)
    );
    assert_eq!(
        rows.features[3]["definition"]["value"]["value"]["joint"],
        feature_id(3)
    );
}

#[test]
fn fusion_component_markers_and_positions_preserve_body_history() {
    let mut ir = design_only(
        vec![
            feature(1, "First body", extrude(1, Some(blind(3.0)), new_body())),
            feature(2, "Component marker", native("f3d:NewComponent")),
            feature(3, "Captured position", native("f3d:Position")),
            feature(4, "Later body", extrude(2, Some(blind(5.0)), new_body())),
        ],
        vec![square_sketch(1, 1), square_sketch(2, 4)],
        None,
    );
    let mut report = Report::default();
    let written = project(&mut ir, &mut report).unwrap();
    assert_eq!(written.unprojected, 0);
    let projected = rows(&ir);
    let kinds: Vec<_> = projected
        .iter()
        .map(|row| operation(row)["kind"].as_str().unwrap())
        .collect();
    assert_eq!(
        kinds,
        ["sketch", "extrude", "insert_component", "sketch", "extrude"]
    );
    assert_eq!(projected[2]["id"], feature_id(2));
    assert_eq!(projected.last().unwrap()["id"], feature_id(4));
    assert!(!codes(&report).contains(&CODE_FEATURE.to_owned()));
}

#[test]
fn fusion_occurrence_items_are_kept_without_a_reason_to_stop() {
    for kind in ["f3d:Ground", "f3d:CutPaste", "f3d:CopyPaste"] {
        let mut ir = design_only(vec![feature(1, "Item", native(kind))], Vec::new(), None);
        let mut report = Report::default();
        let written = project(&mut ir, &mut report).unwrap();
        assert_eq!(written.unprojected, 0, "{kind}");
        let row = &rows(&ir)[0];
        assert_eq!(operation(row)["value"]["kind"], kind);
        assert!(
            operation(row)["value"].get("projection_reason").is_none(),
            "{kind}"
        );
        assert!(!codes(&report).contains(&CODE_FEATURE.to_owned()), "{kind}");
    }
}

#[test]
fn a_mesh_step_that_nothing_later_uses_is_left_without_a_row() {
    for (later, rows_left) in [(None, 0), (Some("f3d:Convert Mesh"), 2)] {
        let mut features = vec![feature(1, "Mesh", native("f3d:Mesh"))];
        features.extend(later.map(|kind| feature(2, "Later", native(kind))));
        let mut ir = design_only(features, Vec::new(), None);
        let mut report = Report::default();
        project(&mut ir, &mut report).unwrap();
        assert_eq!(rows(&ir).len(), rows_left, "{later:?}");
    }
}

#[test]
fn only_exact_fusion_timeline_native_kinds_are_non_geometric() {
    for kind in [
        "f3d:Other",
        "other:NewComponent",
        "other:Position",
        "other:Ground",
        "f3d:CutPasteBodies",
        "f3d:PositionExtra",
        "f3d:NewComponentExtra",
    ] {
        let mut ir = design_only(
            vec![feature(1, "Other native", native(kind))],
            Vec::new(),
            None,
        );
        let mut report = Report::default();
        let written = project(&mut ir, &mut report).unwrap();
        assert_eq!(written.unprojected, 1, "{kind}");
        assert_eq!(operation(&rows(&ir)[0])["kind"], "native", "{kind}");
        assert!(
            report
                .losses()
                .iter()
                .any(|loss| loss.detail.contains("the source states only its own kind")),
            "{kind}"
        );
    }
}

#[test]
fn named_body_producers_bind_final_parts_without_stored_states() {
    use cadmpeg_ir::design::names::{GenerationRole, NameEntry, NameKind, TopoName};
    use cadmpeg_ir::design::refs::EntityRef;
    let mut ir = design_only(
        vec![
            feature(1, "First", extrude(1, Some(blind(5.0)), new_body())),
            feature(2, "Second", extrude(1, Some(blind(2.0)), new_body())),
        ],
        vec![square_sketch(1, 1)],
        None,
    );
    let producer = ir.design.features[0].id.clone();
    let bodies: Vec<_> = ir
        .geometry
        .bodies
        .iter()
        .map(|body| body.id.clone())
        .collect();
    assert!(!bodies.is_empty());
    let mut entries = ir.design.names.entries().clone();
    for body in &bodies {
        entries.insert(
            EntityRef::Body(body.clone()),
            NameEntry {
                name: Some(TopoName::Generated {
                    kind: NameKind::Body,
                    feature: producer.clone(),
                    role: Some(GenerationRole::Body),
                    generator: None,
                    index: None,
                }),
                native: None,
            },
        );
    }
    ir.design.names = entries.into();
    let index = super::states::OutputIndex::new(&ir);
    for id in [feature_id(1), feature_id(2), feature_id(99)] {
        assert_eq!(
            index.named_outputs(&id),
            super::states::named_outputs(&ir, &id)
        );
    }
    let mut report = Report::default();
    let (projected, _) = super::project(&ir, &mut report).unwrap();
    let rows = projected["features"].as_array().unwrap();
    let expected: Vec<_> = bodies.iter().map(|body| body.as_str().to_owned()).collect();
    assert_eq!(rows[1]["id"], feature_id(1));
    assert_eq!(rows[1]["outputs"], json!(expected));
    assert_eq!(rows[2]["outputs"], json!([]));
    assert!(!codes(&report).contains(&super::CODE_UNBOUND_PARTS.to_owned()));
}

#[test]
fn native_attached_plates_name_the_missing_design_data() {
    for (kind, missing) in [
        ("sheet_metal_attached_plate", "paired bend reference"),
        ("sheet_metal_bend", "bend-to-plate reference"),
    ] {
        let mut ir = design_only(
            vec![feature(
                1,
                "Attached sheet",
                native(&format!("test:{kind}")),
            )],
            vec![],
            None,
        );
        let mut report = Report::default();
        project(&mut ir, &mut report).unwrap();
        assert!(
            report
                .losses()
                .iter()
                .any(|loss| loss.detail.contains("not supported yet")
                    && loss.detail.contains(missing))
        );
        assert_eq!(operation(&rows(&ir)[0])["kind"], "native");
    }
}

#[test]
fn document_parameter_ordinals_restart_for_each_owner() {
    let mut parameters = Vec::new();
    for (id, owner, position) in [(1, 1, 0), (2, 2, 0), (3, 1, 1)] {
        let mut parameter = length_parameter(id, &format!("Length {id}"), Some(10.0));
        parameter["owner"] = json!({"kind":"feature", "value":feature_id(owner)});
        parameter["position"] = json!(position);
        parameters.push(parameter);
    }
    let ir = design_with_parameters(
        vec![
            feature(1, "First", native("test:base")),
            feature(2, "Second", native("test:base")),
        ],
        Vec::new(),
        None,
        parameters,
    );
    let document = crate::ir_wire::to_value(&ir).unwrap();
    let rows = document["model"]["parameters"].as_array().unwrap();
    assert_eq!(rows.len(), 3);
    for (id, ordinal) in [(1, 0), (2, 0), (3, 1)] {
        let parameter = rows
            .iter()
            .find(|row| row["id"] == format!("test:design:parameter#{id}"))
            .unwrap();
        assert_eq!(parameter["ordinal"], ordinal);
    }
}

#[test]
fn native_assembly_helpers_keep_source_identity_after_projection() {
    for source_kind in [
        "fusion:JointOrigin",
        "fusion:As-built",
        "fusion:As-built Joint",
    ] {
        let ir = design_only(
            vec![feature(1, "Renamed helper", native(source_kind))],
            Vec::new(),
            None,
        );
        let mut report = Report::default();
        let (rows, _) = super::project(&ir, &mut report).unwrap();
        let row = &rows["features"][0];
        let tag = source_kind.rsplit(':').next().unwrap();
        assert_eq!(row["definition"]["value"]["value"]["kind"], tag);
        if tag != "JointOrigin" {
            assert_eq!(row["source_tag"], tag);
        }
        assert!(!report
            .losses()
            .iter()
            .any(|loss| loss.code.as_deref() == Some(CODE_DECLINED)));
    }
    let ir = design_only(
        vec![feature(1, "As-built Joint", native("fusion:Other"))],
        Vec::new(),
        None,
    );
    let (rows, _) = super::project(&ir, &mut Report::default()).unwrap();
    assert!(rows["features"][0].get("source_tag").is_none());
}

#[test]
fn explicit_point_coincidence_keeps_both_design_operands() {
    let (sketch, mut entities) = square_sketch(1, 1);
    let point_id = |n| format!("test:design:sketch-entity#point{n}");
    for n in [1, 2] {
        entities.push(json!({"id":point_id(n),"sketch":sketch_id(1),
            "definition":{"kind":"free","value":{"kind":"point","value":{"u":0.,"v":0.}}},
            "roles":[],"native_options":{},"source_settings":{}}));
    }
    let ir = design_only(
        vec![feature(
            1,
            "Sketch",
            json!({"kind":"sketch","value":sketch_id(1)}),
        )],
        vec![(sketch, entities)],
        None,
    );
    let mut wire = crate::ir_wire::to_value(&ir).unwrap();
    wire["design"]["sketch_constraints"] = json!([{
        "id":"test:design:sketch-constraint#coincidence","sketch":sketch_id(1),
        "relation":{"kind":"coincident","value":{
            "a":{"kind":"entity","value":point_id(1)},
            "b":{"kind":"entity","value":point_id(2)}}},
        "native_options":{},"source_settings":{}}]);
    // Deserialize the complete typed document, not just a projection-shaped JSON row.
    let ir = crate::ir_wire::from_value(wire).unwrap();
    let projected = crate::ir_wire::to_value(&ir).unwrap();
    let constraints = projected["model"]["sketch_constraints"].as_array().unwrap();
    assert_eq!(constraints.len(), 1);
    assert_eq!(
        constraints[0]["definition"],
        json!({"kind":"coincident_loci",
        "loci":[{"kind":"entity","value":point_id(1)},
            {"kind":"entity","value":point_id(2)}]})
    );
}

#[test]
fn feature_result_profiles_reach_the_mapper_with_their_producer() {
    for producer in [feature_id(1), feature_id(999)] {
        let mut operation = extrude(1, Some(blind(10.0)), new_body());
        operation["value"]["profile"] = json!({"at":{"kind":"input"},
            "picks":{"kind":"named","value":[{"target":{
                "kind":"feature_result","value":producer}}]}});
        let ir = design_only(
            vec![
                feature(1, "Sketch", json!({"kind":"sketch","value":sketch_id(1)})),
                feature(2, "Extrude", operation),
            ],
            vec![square_sketch(1, 1)],
            None,
        );
        let (rows, _) = super::project(&ir, &mut Report::default()).unwrap();
        let row = rows["features"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"] == feature_id(2))
            .unwrap();
        assert_eq!(row["definition"]["value"]["kind"], "extrude");
        assert_eq!(
            row["definition"]["value"]["value"]["profile"],
            json!({
            "kind":"planar","value":{"kind":"feature","value":producer}})
        );
        assert_eq!(row["dependencies"], json!([producer]));
    }
}

#[test]
fn independent_groups_keep_structural_nodes_beside_the_body_timeline() {
    use crate::ir_read::{ReadView, Source};
    for structural in [true, false] {
        let ir = timeline_beside_section_group(Vec::new());
        let mut wire = serde_json::to_value(ir).unwrap();
        let sheet_rules = if structural {
            native("fcstd:tree_node")
        } else {
            extrude(1, Some(blind(1.0)), new_body())
        };
        wire["design"]["features"]
            .as_array_mut()
            .unwrap()
            .push(feature(3, "Sheet rules", sheet_rules));
        let group = wire["design"]["containers"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|row| row["value"]["id"] == SECTIONS)
            .unwrap();
        group["value"]["members"]
            .as_array_mut()
            .unwrap()
            .push(json!({"kind":"feature","value":feature_id(3)}));
        wire["design"]["scopes"][0]["roots"] = json!([SECTIONS, TIMELINE]);
        let ir = crate::ir_wire::from_value(wire).unwrap();
        let projected = super::project(&ir, &mut Report::default());
        let view = ReadView::new(&ir).unwrap();
        let timeline = super::timeline::scoped::read(&view, SCOPE);
        if structural {
            let (rows, _) = projected.unwrap();
            let node = rows["features"]
                .as_array()
                .unwrap()
                .iter()
                .find(|row| row["id"] == feature_id(3))
                .unwrap();
            assert_eq!(node["definition"]["value"]["kind"], "tree_node");
            assert_eq!(timeline.source, Source::Design, "{:?}", timeline.fallback);
            assert_eq!(
                timeline.rows[0].members,
                vec![feature_id(1), feature_id(2), feature_id(3)]
            );
        } else {
            // Nothing states when the group's feature ran, so the history stops at the group and
            // keeps the body timeline before it.
            let (rows, _) = projected.unwrap();
            let rows = rows["features"].as_array().unwrap();
            assert!(rows.iter().any(|row| row["id"] == feature_id(1)
                && operation(row)["value"]["projection_reason"].is_null()));
            let refused = rows.iter().find(|row| row["id"] == feature_id(3)).unwrap();
            let reason = operation(refused)["value"]["projection_reason"]
                .as_str()
                .unwrap();
            assert!(reason.contains("unordered group"), "{reason}");
            assert_eq!(timeline.source, Source::Declined);
        }
    }
}

#[test]
fn a_spreadsheet_in_a_group_beside_the_body_timeline_builds_nothing_and_keeps_the_history() {
    const SHEET: &str = "test:design:spreadsheet#1";
    let ir = timeline_beside_section_group(Vec::new());
    let mut wire = serde_json::to_value(ir).unwrap();
    let design = &mut wire["design"];
    design["spreadsheets"] = json!([{"id": SHEET, "cells": [], "column_widths": [],
        "row_heights": [], "merged_ranges": []}]);
    design["features"].as_array_mut().unwrap().push(feature(
        3,
        "Sheet rules",
        json!({"kind": "spreadsheet", "value": SHEET}),
    ));
    let group = design["containers"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|row| row["value"]["id"] == SECTIONS)
        .unwrap();
    group["value"]["members"]
        .as_array_mut()
        .unwrap()
        .push(json!({"kind": "feature", "value": feature_id(3)}));
    design["scopes"][0]["roots"] = json!([SECTIONS, TIMELINE]);
    let ir = crate::ir_wire::from_value(wire).unwrap();
    let (rows, _) = super::project(&ir, &mut Report::default()).unwrap();
    let rows = rows["features"].as_array().unwrap();
    let find = |n: u32| rows.iter().find(|row| row["id"] == feature_id(n)).unwrap();
    assert_eq!(operation(find(3))["kind"], "tree_node");
    assert_eq!(operation(find(1))["kind"], "extrude");
    for row in rows {
        assert!(
            operation(row)["value"]["projection_reason"].is_null(),
            "{row}"
        );
    }
}

#[test]
fn a_refused_datum_keeps_its_helper_dependencies() {
    let ir = block(Some(blind(3.0)));
    let mut design = serde_json::to_value(&ir.design).unwrap();
    let point = datum(1, "Point", "points", construction(xyz([0.0; 3])));
    // The frame is deliberately unresolved. Its explicit prerequisite still
    // matters to helper classification even though no frame can be emitted.
    let frame = datum(
        2,
        "Unresolved frame",
        "frame",
        json!({
            "inputs": [], "after": [feature_id(1)], "resolved_in": {}
        }),
    );
    design["features"] = json!([point, frame]);
    design["containers"][0]["value"]["members"] = json!([
        {"kind":"feature","value":feature_id(1)},
        {"kind":"feature","value":feature_id(2)}
    ]);
    let plan = super::Plan::new(&design).unwrap();
    let sketches = super::sketch::Sketches::new(&design);
    let binder = super::parameters::Binder::new(&design);
    let mut rows = super::Rows::default();
    let mut report = Report::default();
    for id in &plan.order.members {
        plan.feature(id, &sketches, &binder, &mut rows, &mut report);
    }
    let consumer = rows
        .features
        .iter()
        .find(|row| row["id"] == feature_id(2))
        .unwrap();
    assert_eq!(consumer["dependencies"], json!([feature_id(1)]));
    assert_eq!(
        consumer.pointer("/definition/value/kind"),
        Some(&json!("native"))
    );
    assert_eq!(rows.unprojected, 1);
}

#[test]
fn a_resolved_sketch_keeps_its_plane_helper_dependency() {
    let plane = datum(
        1,
        "Source plane",
        "plane",
        construction(json!({
            "origin":xyz([0.0;3]), "normal":xyz([0.0,0.0,1.0]), "x_axis":xyz([1.0,0.0,0.0])
        })),
    );
    let (mut sketch, entities) = square_sketch(1, 2);
    sketch["plane"]["inputs"] = json!([{
        "role":{"subject":"whole","relation":{"kind":"coincident"}},
        "reference":{"kind":"picks","value":{"at":{"kind":"input"},
            "picks":{"kind":"named","value":[{"target":{"kind":"datum",
                "value":{"feature":feature_id(1)}}}]}}}
    }]);
    let ir = design_only(
        vec![
            plane,
            feature(
                2,
                "Attached sketch",
                json!({"kind":"sketch","value":sketch_id(1)}),
            ),
        ],
        vec![(sketch, entities)],
        None,
    );
    let (rows, _) = super::project(&ir, &mut Report::default()).unwrap();
    let attached = rows["features"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == feature_id(2))
        .unwrap();
    assert_eq!(attached["dependencies"], json!([feature_id(1)]));
    assert_eq!(
        attached.pointer("/definition/value/kind"),
        Some(&json!("sketch"))
    );
}

#[test]
fn a_native_derived_insert_explains_why_no_companion_is_written() {
    for kind in ["onshape:derived", "onshape:importDerived"] {
        let ir = design_only(vec![feature(1, "Derived", native(kind))], vec![], None);
        let (rows, summary) = super::project(&ir, &mut Report::default()).unwrap();
        assert_eq!(summary.unprojected, 1);
        let row = &rows["features"][0];
        assert_eq!(operation(row)["kind"], "native");
        let reason = operation(row)["value"]["projection_reason"]
            .as_str()
            .unwrap();
        assert!(
            reason.contains("referenced Part Studio as a design"),
            "{reason}"
        );
        assert!(reason.contains("no companion can be written"), "{reason}");
        assert!(reason.contains("final geometry is kept"), "{reason}");
        assert!(
            reason.contains("Export the referenced Part Studio as STEP"),
            "{reason}"
        );
        assert_eq!(ir.geometry.bodies.len(), 1);
    }
}

#[test]
fn stored_plane_with_unread_members_projects_with_a_warning() {
    let plane = json!({"origin":xyz([0.0,0.0,3.0]),"normal":xyz([0.0,0.0,1.0]),"x_axis":xyz([1.0,0.0,0.0])});
    let mut source = datum(1, "Synthetic plane", "plane", construction(plane));
    source["unstated"] = json!("members");
    let ir = design_only(vec![source], vec![], None);
    let mut report = Report::default();
    let (rows, _) = super::project(&ir, &mut report).unwrap();
    assert_eq!(operation(&rows["features"][0])["kind"], "datum_plane");
    assert!(report.losses().iter().any(|loss| {
        loss.code.as_deref() == Some("design-history/datum-members-unread")
            && loss.severity == crate::report::Severity::Degraded
    }));
}

#[test]
fn linked_planes_use_resolved_source_or_current_input_witness() {
    let plane = json!({"origin":xyz([0.0,0.0,20.0]),"normal":xyz([0.0,0.0,1.0]),"x_axis":xyz([1.0,0.0,0.0])});
    for mode in [
        "resolved",
        "source",
        "coincident",
        "pinned",
        "witness",
        "surface",
        "no-evaluation",
        "stale",
        "broken",
    ] {
        let source = datum(1, "Source plane", "plane", construction(plane.clone()));
        let mut linked = datum(2, "DatumReference", "plane", construction(plane.clone()));
        let mut pick = json!({"target":{"kind":"datum","value":{"feature":feature_id(1)}}});
        if matches!(mode, "witness" | "surface" | "no-evaluation" | "stale") {
            pick = json!({"target":{"kind":"native","value":{}},"witness":{"curves":[],"frame":{
                "origin":xyz([0.0,0.0,20.0]),"x_axis":xyz([1.0,0.0,0.0]),
                "y_axis":xyz([0.0,1.0,0.0]),"z_axis":xyz([0.0,0.0,1.0])}}});
        }
        linked["definition"]["operation"]["value"]["link"] = json!({"source":{
            "at":{"kind":"input"},"picks":{"kind":"named","value":[pick]}}});
        if mode == "pinned" {
            linked["definition"]["operation"]["value"]["link"]["source"]["at"] = json!({
                "kind":"pinned","value":{"kind":"after","value":{"kind":"feature","value":feature_id(1)}}});
        }
        if mode == "surface" {
            linked["definition"]["operation"]["value"]["link"]["source"]["picks"]["value"][0]
                ["witness"] = json!({
                "curves":[], "surface":{"kind":"plane","origin":xyz([0.0,0.0,20.0]),
                    "normal":xyz([0.0,0.0,1.0]),"u_axis":xyz([1.0,0.0,0.0])}});
        }
        if mode == "broken" {
            linked["definition"]["operation"]["value"]["link"]["state"] = json!("broken");
        }
        if !matches!(mode, "resolved" | "broken") {
            linked["definition"]["operation"]["value"]["element"]["value"]
                .as_object_mut()
                .unwrap()
                .remove("resolved");
        }
        if mode == "coincident" {
            let selection = linked["definition"]["operation"]["value"]
                .as_object_mut()
                .unwrap()
                .remove("link")
                .unwrap()["source"]
                .clone();
            linked["definition"]["operation"]["value"]["element"]["value"]["inputs"] = json!([{
                "role":{"subject":"whole","relation":{"kind":"coincident"}},
                "reference":{"kind":"picks","value":selection}}]);
        }
        let mut ir = design_only(vec![source, linked], vec![], None);
        if matches!(mode, "witness" | "surface" | "stale") {
            let mut wire = serde_json::to_value(&ir).unwrap();
            wire["design"]["evaluations"] = json!([{
                "id":"test:design:evaluation#linked-plane", "scope":SCOPE,"status":"current",
                "of":{"kind":"state","value":{"kind":"after","value":{"kind":"feature","value":feature_id(1)}}},
                "content":{"base":{"kind":"empty"},"delta":{"records":wire["geometry"],
                    "removed":[],"names":[],"owners":{},"members":{},"instance_bodies":[],"poses":[]}}}]);
            if mode == "stale" {
                wire["design"]["evaluations"][0]["status"] = json!("stale");
            }
            ir = crate::ir_wire::from_value(wire).unwrap();
        }
        let (rows, _) = super::project(&ir, &mut Report::default()).unwrap();
        let linked = rows["features"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"] == feature_id(2))
            .unwrap();
        if matches!(mode, "no-evaluation" | "stale" | "broken") {
            assert_eq!(operation(linked)["kind"], "native", "{mode}: {linked}");
        } else {
            assert_eq!(operation(linked)["kind"], "datum_plane", "{mode}: {linked}");
            assert_eq!(operation(linked)["value"]["frame"]["origin"]["z"], 20.0);
        }
        if matches!(mode, "resolved" | "source" | "pinned" | "broken") {
            assert_eq!(linked["dependencies"], json!([feature_id(1)]));
        }
    }
}

#[test]
fn opaque_fusion_without_result_leaves_later_extrude_projectable() {
    let mut ir = design_only(
        vec![
            feature(1, "", native("f3d:opaque")),
            feature(2, "Block", extrude(1, Some(blind(5.0)), new_body())),
        ],
        vec![square_sketch(1, 2)],
        None,
    );
    project(&mut ir, &mut Report::default()).unwrap();
    let rows = rows(&ir);
    assert_eq!(
        rows[0]["source_properties"]["skipped_opaque_fusion"],
        "true"
    );
    assert_eq!(operation(rows.last().unwrap())["kind"], "extrude");
}

#[test]
fn several_unidentified_fusion_operations_leave_independent_features_projectable() {
    let mut ir = design_only(
        vec![
            feature(1, "", native("f3d:opaque")),
            feature(2, "", native("f3d:opaque")),
            feature(
                3,
                "Independent solid",
                extrude(1, Some(blind(7.0)), new_body()),
            ),
        ],
        vec![square_sketch(1, 3)],
        None,
    );
    project(&mut ir, &mut Report::default()).unwrap();
    let rows = rows(&ir);
    for row in rows.iter().take(2) {
        assert_eq!(row["source_properties"]["skipped_opaque_fusion"], "true");
    }
    assert_eq!(operation(rows.last().unwrap())["kind"], "extrude");
}

#[test]
fn opaque_fusion_with_after_evaluation_stays_a_blocker() {
    let mut ir = with_final_cube(design_only(
        vec![feature(1, "", native("f3d:opaque"))],
        vec![],
        None,
    ));
    assert_eq!(
        project(&mut ir, &mut Report::default())
            .unwrap()
            .unprojected,
        1
    );
    assert!(rows(&ir)[0]["source_properties"]
        .get("skipped_opaque_fusion")
        .is_none());
}

#[test]
fn opaque_fusion_with_later_input_stays_a_blocker() {
    let ir = design_only(
        vec![
            feature(1, "", native("f3d:opaque")),
            feature(2, "Consumer", native("f3d:opaque")),
        ],
        vec![],
        None,
    );
    let mut design = serde_json::to_value(&ir.design).unwrap();
    design["features"][1]["inputs"] = json!([{"kind":"feature", "value":feature_id(1)}]);
    let plan = super::Plan::new(&design).unwrap();
    let feature = plan.features[&feature_id(1)];
    assert!(!plan.skippable_opaque(feature, &feature["definition"]["operation"], &feature_id(1)));
}

#[test]
fn origin_neutral_one_sided_taper_reaches_the_writer() {
    for neutral in ["origin", "start"] {
        let mut extrusion = extrude(1, Some(blind(3.0)), new_body());
        extrusion["value"]["draft"] = json!({"end":{"kind":"literal","value":0.1},
            "neutral":neutral,"holes":{"kind":"with_region"}});
        let ir = design_only(
            vec![
                feature(1, "Sketch", json!({"kind":"sketch","value":sketch_id(1)})),
                feature(2, "Tapered pad", extrusion),
            ],
            vec![square_sketch(1, 1)],
            None,
        );
        let (rows, _) = super::project(&ir, &mut Report::default()).unwrap();
        let pad = rows["features"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"] == feature_id(2))
            .unwrap();
        if neutral == "origin" {
            assert_eq!(
                operation(pad).get("kind").and_then(Value::as_str),
                Some("extrude")
            );
            assert_eq!(
                pad.pointer("/definition/value/value/extent/side/draft"),
                Some(&json!(-0.1))
            );
        } else {
            assert_eq!(
                operation(pad).get("kind").and_then(Value::as_str),
                Some("native")
            );
            assert!(operation(pad)["value"]["projection_reason"]
                .as_str()
                .unwrap()
                .contains("neutral plane"));
        }
    }
}

#[test]
fn sketches_outside_the_timeline_remain_references_without_extra_features() {
    let ir = design_only(
        vec![
            feature(1, "Base", json!({"kind":"sketch","value":sketch_id(1)})),
            feature(2, "Block", extrude(1, Some(blind(10.0)), new_body())),
            feature(
                3,
                "Reference",
                json!({"kind":"sketch","value":sketch_id(3)}),
            ),
        ],
        vec![square_sketch(1, 1), square_sketch(3, 3)],
        None,
    );
    let mut wire = serde_json::to_value(&ir).unwrap();
    wire["design"]["containers"][0]["value"]["members"]
        .as_array_mut()
        .unwrap()
        .retain(|member| member["value"] != feature_id(3));
    let ir = crate::ir_wire::from_value(wire).unwrap();
    let (rows, projected) = super::project(&ir, &mut Report::default()).unwrap();
    assert_eq!(projected.features, 2);
    assert_eq!(projected.sketches, 2);
    assert_eq!(projected.unprojected, 0);
    assert_eq!(rows["sketch_entities"].as_array().unwrap().len(), 8);
    assert!(rows["sketches"]
        .as_array()
        .unwrap()
        .iter()
        .any(|s| s["id"] == sketch_id(3)));
    assert!(rows["features"]
        .as_array()
        .unwrap()
        .iter()
        .all(|f| f["id"] != feature_id(3)));
}

#[test]
fn sketch_dimensions_require_one_numeric_design_parameter() {
    for resolved in [false, true] {
        let ir = design_only(
            vec![feature(
                1,
                "Sketch",
                json!({"kind":"sketch","value":sketch_id(1)}),
            )],
            vec![square_sketch(1, 1)],
            None,
        );
        let mut wire = crate::ir_wire::to_value(&ir).unwrap();
        let parameter = "test:design:parameter#length";
        if resolved {
            wire["design"]["parameters"] = json!([{
                "id":parameter,"scope":SCOPE,"owner":{"kind":"feature","value":feature_id(1)},"name":"Length",
                "kind":{"kind":"quantity","value":{"length":1,"mass":0,"angle":0,"time":0}},
                "unit":[{"symbol":"mm","power":1}],"definition":{"kind":"driven"},
                "value":{"kind":"number","value":10.0},"native_options":{},"source_settings":{}
            }]);
        }
        wire["design"]["sketch_constraints"] = json!([{
            "id":"test:design:sketch-constraint#length","sketch":sketch_id(1),
            "relation":{"kind":"length","value":{"of":["test:design:sketch-entity#10"],
                "value":{"kind":"parameter","value":parameter}}},
            "native_options":{},"source_settings":{}
        }]);
        let ir = crate::ir_wire::from_value(wire).unwrap();
        let projected = crate::ir_wire::to_value(&ir).unwrap();
        let constraints = projected["model"]["sketch_constraints"].as_array().unwrap();
        assert_eq!(constraints.len(), 1);
        let definition = &constraints[0]["definition"];
        if resolved {
            assert_eq!(definition["kind"], "distance");
            assert_eq!(definition["parameter"], parameter);
        } else {
            assert_eq!(definition["kind"], "native");
            assert_eq!(
                definition["native_kind"],
                "dimension with unresolved parameter"
            );
            assert!(definition.get("parameter").is_none());
        }
    }
}

/// Exercise CADIR deserialization, timeline projection, and the legacy group field gate.
/// No input snapshot is supplied: accepted corner styles must reach the edge resolver,
/// while unsupported styles must stop with their own reason before resolving edges.
#[test]
fn fillet_corner_styles_reach_edge_resolution_through_full_projection() {
    for (style, reason) in [
        (None, "its resolved historical input topology is missing"),
        (
            Some(json!({"kind":"rolling_ball"})),
            "its resolved historical input topology is missing",
        ),
        (
            Some(json!({"kind":"setback"})),
            "setback fillet corners are not supported yet",
        ),
        (
            Some(json!({"kind":"native","value":"synthetic"})),
            "its corner style is not supported yet",
        ),
    ] {
        // Typed sets, with the corner style among the shared controls. An absent style is
        // omitted: the wire has no null spelling for it.
        let mut operands = json!({
            "sets": [{
                "kind": "edges",
                "edges": {"at":{"kind":"input"},"picks":{"kind":"named","value":[
                    {"target":{"kind":"entity","value":{"kind":"generated","value":{
                        "kind":"edge","feature":feature_id(1)}}}}
                ]}},
                "section": {"size":{"kind":"radius","value":lit(json!(2.0))}},
                "hold": [null, null]
            }],
            "controls": {"corners":[],"limits":[],"transitions":[]},
            "native_options":{}, "source_settings":{}
        });
        if let Some(style) = style {
            operands["controls"]["corner_style"] = style;
        }
        let ir = design_only(
            vec![feature(
                1,
                "Synthetic round",
                json!({"kind":"fillet","value":operands}),
            )],
            Vec::new(),
            None,
        );
        let mut report = Report::default();
        let (rows, written) = super::project(&ir, &mut report).unwrap();
        assert_eq!(written.features, 1);
        if reason == "its resolved historical input topology is missing" {
            assert_eq!(written.unprojected, 0);
            let operation = &rows["features"][0]["definition"]["value"];
            assert_eq!(operation["kind"], "fillet");
            let edges = &operation["value"]["groups"][0]["edges"];
            assert_eq!(edges["kind"], "unresolved");
            assert_eq!(edges["value"]["reason"], reason);
            assert_eq!(edges["value"]["operand"], "edges");
            continue;
        }
        assert_eq!(written.unprojected, 1);
        let operation = &rows["features"][0]["definition"]["value"];
        // A refused feature is a native row, the only kind whose reason the mappers repeat.
        assert_eq!(operation["kind"], "native");
        assert_eq!(operation["value"]["kind"], "fillet");
        assert_eq!(operation["value"]["projection_reason"], reason);
        let refusals: Vec<_> = report
            .losses()
            .iter()
            .filter(|loss| loss.code.as_deref() == Some(CODE_FEATURE))
            .map(|loss| loss.detail.as_str())
            .collect();
        assert_eq!(refusals.len(), 1);
        assert!(refusals[0].contains(reason), "{:?}", refusals);
        assert!(!refusals[0].contains("states corner_style"));
    }
}

/// A source that keeps only its final body stores no evaluations: a blend's witness carriers
/// reach the writer, unless a state of its scope exists or a pick has no carrier.
#[test]
fn blends_without_evaluations_keep_their_witness_carriers() {
    let line = json!({"kind":"line","origin":xyz([0.0,0.0,5.0]),"direction":xyz([1.0,0.0,0.0])});
    let pick = json!({"target":{"kind":"entity","value":{"kind":"generated","value":{
        "kind":"edge","feature":feature_id(1)}}},"witness":{"curves":[line]}});
    let mut bare = pick.clone();
    bare.as_object_mut().unwrap().remove("witness");
    let ir = design_only(
        vec![
            feature(1, "Block", extrude(1, Some(blind(5.0)), new_body())),
            feature(2, "Round", native("test:synthetic")),
        ],
        vec![square_sketch(1, 2)],
        None,
    );
    // A stored state after the blend is no input of it: the gap stays refused.
    let mut wire = serde_json::to_value(&ir).unwrap();
    wire["design"]["evaluations"] = json!([{
        "id":"test:design:evaluation#after-blend","scope":SCOPE,"status":"current",
        "of":{"kind":"state","value":{"kind":"after","value":{"kind":"feature","value":feature_id(2)}}},
        "content":{"base":{"kind":"empty"},"delta":{"records":wire["geometry"],
            "removed":[],"names":[],"owners":{},"members":{},"instance_bodies":[],"poses":[]}}}]);
    let stored = crate::ir_wire::from_value(wire).unwrap();
    for (ir, pick, projected) in [
        (&ir, pick.clone(), true),
        (&stored, pick, false),
        (&ir, bare, false),
    ] {
        let mut design = serde_json::to_value(&ir.design).unwrap();
        design["features"][1]["definition"]["operation"] = json!({"kind":"fillet","value":{"groups":[{
            "edges":{"at":{"kind":"input"},"picks":{"kind":"named","value":[pick]}},
            "radius":{"kind":"constant","radius":lit(json!(1.0))}}]}});
        let (rows, _) = super::project_design(ir, &design, &mut Report::default()).unwrap();
        let row = rows["features"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"] == feature_id(2))
            .unwrap();
        if projected {
            assert_eq!(operation(row)["kind"], "fillet");
            assert_eq!(
                operation(row)["value"]["groups"][0]["edges"],
                json!({"kind":"carrier_edge","value":{"edges":[
                    {"curve":line,"feature":feature_id(1)}]}})
            );
        } else {
            assert_eq!(
                operation(row)["value"]["groups"][0]["edges"]["value"]["reason"],
                "its resolved historical input topology is missing"
            );
        }
    }
}

/// Use the serialized-design entry used by `project`, so a schema round trip cannot
/// silently discard the nested field under test before the timeline sees it.
#[test]
fn nested_blend_corner_styles_pass_the_full_projection_field_gates() {
    let ir = design_only(
        vec![feature(1, "Synthetic blend", native("test:synthetic"))],
        vec![],
        None,
    );
    let selection = json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[
        {"target":{"kind":"edge","value":"test:geometry:edge#1"}}
    ]}});
    for (family, operands, locations) in [
        (
            "fillet",
            json!({
                "sets":[{"kind":"edges","edges":selection,
                    "section":{"size":{"kind":"radius","value":lit(json!(2.0))}}}],
                "controls":{"corners":[],"limits":[],"transitions":[]}
            }),
            vec!["", "/controls", "/sets/0", "/sets/0/section"],
        ),
        (
            "fillet",
            json!({"groups":[{"edges":selection,
            "radius":{"kind":"constant","radius":lit(json!(2.0))}}]}),
            vec!["", "/groups/0"],
        ),
        (
            "chamfer",
            json!({"sets":[{"edges":selection,
            "size":{"kind":"distance","value":lit(json!(2.0))}}]}),
            vec!["", "/sets/0"],
        ),
    ] {
        for location in locations {
            for (style, expected) in [
                (
                    Value::Null,
                    "its resolved historical input topology is missing",
                ),
                (
                    json!({"kind":"rolling_ball"}),
                    if family == "fillet" {
                        "its resolved historical input topology is missing"
                    } else {
                        "its corner style is not supported yet"
                    },
                ),
                (
                    json!({"kind":"setback"}),
                    if family == "fillet" {
                        "setback fillet corners are not supported yet"
                    } else {
                        "its corner style is not supported yet"
                    },
                ),
                (
                    json!({"kind":"native","value":"synthetic"}),
                    "its corner style is not supported yet",
                ),
                (
                    json!({"kind":"native","value":"f3d:chamfer"}),
                    if family == "chamfer" {
                        "its resolved historical input topology is missing"
                    } else {
                        "its corner style is not supported yet"
                    },
                ),
                (
                    json!({"kind":"native","value":"f3d:miter"}),
                    if family == "chamfer" {
                        "mitered chamfer corners are not supported yet"
                    } else {
                        "its corner style is not supported yet"
                    },
                ),
                (
                    json!({"kind":"native","value":"f3d:blend"}),
                    if family == "chamfer" {
                        "blended chamfer corners are not supported yet"
                    } else {
                        "its corner style is not supported yet"
                    },
                ),
            ] {
                let mut operands = operands.clone();
                operands.pointer_mut(location).unwrap()["corner_style"] = style;
                let mut design = serde_json::to_value(&ir.design).unwrap();
                design["features"][0]["definition"]["operation"] =
                    json!({"kind":family,"value":operands});
                let mut report = Report::default();
                let (rows, written) = super::project_design(&ir, &design, &mut report).unwrap();
                assert_eq!(written.features, 1);
                let operation = &rows["features"][0]["definition"]["value"];
                let reason = if expected == "its resolved historical input topology is missing" {
                    assert_eq!(operation["kind"], family);
                    assert_eq!(written.unprojected, 0);
                    assert_eq!(
                        operation["value"]["groups"][0]["edges"]["kind"],
                        "unresolved"
                    );
                    &operation["value"]["groups"][0]["edges"]["value"]["reason"]
                } else {
                    &operation["value"]["projection_reason"]
                };
                assert_eq!(reason, expected, "{family} at {location}");
                assert!(!report
                    .losses()
                    .iter()
                    .any(|loss| loss.detail.contains("states corner_style")));
            }
        }
    }
}

#[test]
fn coincident_fragment_carriers_project_one_selection() {
    for disagree in [false, true] {
        let (sketch, mut entities) = square_sketch(1, 1);
        let mut duplicate = entities[0].clone();
        duplicate["id"] = json!("test:design:sketch-entity#duplicate");
        if disagree {
            duplicate["definition"]["value"]["value"]["end"]["u"] = json!(12.);
        }
        entities.push(duplicate);
        let mut op = extrude(1, Some(blind(5.)), new_body());
        let mut boundary: Vec<Value> = (0..4)
            .map(|k| {
                json!({"entity":format!("test:design:sketch-entity#1{k}"),
                    "fragment":{"index":0,"count":1}})
            })
            .collect();
        boundary.push(json!({"entity":"test:design:sketch-entity#duplicate",
            "fragment":{"index":0,"count":1}}));
        op["value"]["profile"] = json!({"at":{"kind":"input"},
            "picks":{"kind":"named","value":[{"target":{"kind":"sketch_region",
                "value":{"sketch":sketch_id(1),"region":{"outer":boundary,"holes":[]}}}}]}});
        let mut ir = design_only(
            vec![feature(1, "Block", op)],
            vec![(sketch, entities)],
            None,
        );
        let mut report = Report::default();
        let written = project(&mut ir, &mut report).unwrap();
        if disagree {
            assert!(written.unprojected > 0);
            assert!(report.losses().iter().any(|loss| loss
                .detail
                .contains("coincident fragment carriers are not supported yet")));
        } else {
            assert_eq!(written.unprojected, 0);
            let projected = rows(&ir);
            let extrude = projected
                .iter()
                .find(|row| operation(row)["kind"] == "extrude")
                .unwrap();
            fn trimmed_outer(value: &Value) -> Option<&Vec<Value>> {
                if value.get("kind") == Some(&json!("trimmed")) {
                    return value.get("outer_boundary").and_then(Value::as_array);
                }
                match value {
                    Value::Object(fields) => fields.values().find_map(trimmed_outer),
                    Value::Array(rows) => rows.iter().find_map(trimmed_outer),
                    _ => None,
                }
            }
            assert_eq!(trimmed_outer(operation(extrude)).unwrap().len(), 4);
        }
    }
}

#[test]
fn origin_neutral_tapers_keep_each_side_and_signed_angle() {
    let cases = [
        (blind(3.0), None, "one_sided", "side"),
        (
            json!({"kind":"symmetric","measure":"total","amount":lit(json!(8.0))}),
            None,
            "symmetric",
            "side",
        ),
        (
            json!({"kind":"between","start":{"kind":"amount","value":lit(json!(2.0))},
            "end":{"kind":"amount","value":lit(json!(3.0))}}),
            Some(-0.2),
            "two_sided",
            "first",
        ),
        (
            json!({"kind":"between","start":{"kind":"amount","value":lit(json!(-2.0))},
            "end":{"kind":"amount","value":lit(json!(8.0))}}),
            Some(0.0),
            "two_sided",
            "first",
        ),
        (
            json!({"kind":"between","start":{"kind":"through_all"},"end":{"kind":"through_all"}}),
            Some(0.04),
            "two_sided",
            "first",
        ),
    ];
    for (span, start, extent_kind, side) in cases {
        for end in [-0.1, 0.1] {
            let mut op = extrude(1, Some(span.clone()), new_body());
            let mut draft =
                json!({"end":lit(json!(end)),"neutral":"origin","holes":{"kind":"with_region"}});
            if let Some(start) = start {
                draft["start"] = lit(json!(start));
            }
            op["value"]["draft"] = draft;
            let ir = design_only(
                vec![
                    feature(1, "Base", json!({"kind":"sketch","value":sketch_id(1)})),
                    feature(2, "Tapered", op),
                ],
                vec![square_sketch(1, 1)],
                None,
            );
            let rows = rows(&ir);
            let pad = rows.iter().find(|row| row["id"] == feature_id(2)).unwrap();
            assert_eq!(operation(pad)["kind"], "extrude");
            let extent = &operation(pad)["value"]["extent"];
            assert_eq!(extent["kind"], extent_kind);
            assert_eq!(extent[side]["draft"], -end);
            if let Some(start) = start {
                assert_eq!(extent["second"]["draft"], -start);
            }
        }
    }
}

#[test]
fn a_profile_sketch_no_step_carries_is_named_by_why_it_is_missing() {
    let ir = design_only(
        vec![feature(
            1,
            "Sketch",
            json!({"kind":"sketch","value":sketch_id(1)}),
        )],
        vec![square_sketch(1, 1)],
        None,
    );
    let mut design = serde_json::to_value(&ir.design).unwrap();
    let mut orphan = design["sketches"][0].clone();
    orphan["id"] = json!(sketch_id(8));
    orphan["owner"] = json!(feature_id(8));
    design["sketches"].as_array_mut().unwrap().push(orphan);
    let plan = super::Plan::new(&design).unwrap();
    let sketches = super::sketch::Sketches::new(&design);
    for (sketch, why) in [
        (8, "no step of this history carries it"),
        (9, "was not read from the source design"),
    ] {
        let reason =
            super::ops::carrier(&sketch_id(sketch), &feature_id(1), &plan, &sketches).unwrap_err();
        assert!(reason.contains(why), "{reason}");
    }
}

#[test]
fn non_origin_taper_neutral_planes_remain_refused() {
    let mut op = extrude(1, Some(blind(3.0)), new_body());
    op["value"]["draft"] =
        json!({"end":lit(json!(0.1)),"neutral":"start","holes":{"kind":"with_region"}});
    let ir = design_only(
        vec![
            feature(1, "Base", json!({"kind":"sketch","value":sketch_id(1)})),
            feature(2, "Tapered", op),
        ],
        vec![square_sketch(1, 1)],
        None,
    );
    let rows = rows(&ir);
    let pad = rows.iter().find(|row| row["id"] == feature_id(2)).unwrap();
    assert_eq!(operation(pad)["kind"], "native");
    assert!(operation(pad)["value"]["projection_reason"]
        .as_str()
        .unwrap()
        .contains("neutral plane"));
}

/// The operation projected for an extrude over `span` that keeps `options` in the source's terms.
fn row_with_options(span: Value, options: Value) -> Value {
    let mut op = extrude(1, Some(span), new_body());
    op["value"]["native_options"] = options;
    let ir = design_only(
        vec![
            feature(1, "Base", json!({"kind":"sketch","value":sketch_id(1)})),
            feature(2, "Drafted", op),
        ],
        vec![square_sketch(1, 1)],
        None,
    );
    let rows = rows(&ir);
    let row = rows.iter().find(|row| row["id"] == feature_id(2)).unwrap();
    operation(row).clone()
}

#[test]
fn a_draft_kept_in_the_source_terms_is_carried_for_the_writer_to_prove() {
    let angle = |value: f64| json!({"kind":"angle","value":lit(json!(value))});
    for value in [-0.1, 0.1] {
        let row = row_with_options(blind(3.0), json!({"f3d:TaperAngle":angle(value)}));
        assert_eq!(row["kind"], "extrude", "{row}");
        // The writer's positive draft grows, as the source's does.
        assert_eq!(row["value"]["extent"]["side"]["draft"], value);
        assert_eq!(row["value"]["draft_proof"], "stored_result");
    }
    let both = json!({"kind":"between","start":{"kind":"amount","value":lit(json!(2.0))},
        "end":{"kind":"amount","value":lit(json!(3.0))}});
    let row = row_with_options(
        both,
        json!({"f3d:TaperAngle":angle(0.1),"f3d:Side2TaperAngle":angle(-0.2)}),
    );
    assert_eq!(row["value"]["extent"]["first"]["draft"], 0.1, "{row}");
    assert_eq!(row["value"]["extent"]["second"]["draft"], -0.2);
    assert_eq!(row["value"]["draft_proof"], "stored_result");
    // No angle is no draft, and leaves nothing to prove.
    let row = row_with_options(blind(3.0), json!({"f3d:TaperAngle":angle(0.0)}));
    assert_eq!(row["kind"], "extrude", "{row}");
    assert!(row["value"]["extent"]["side"].get("draft").is_none());
    assert!(row["value"].get("draft_proof").is_none());
}

#[test]
fn a_draft_in_the_source_terms_that_fits_no_side_is_refused() {
    let angle = json!({"kind":"angle","value":lit(json!(0.1))});
    for (options, reason) in [
        (json!({"f3d:Side2TaperAngle":angle}), "second side"),
        (
            json!({"f3d:TaperAngle":{"kind":"integer","value":lit(json!(1))}}),
            "draft angle is not resolved",
        ),
    ] {
        let row = row_with_options(blind(3.0), options);
        assert_eq!(row["kind"], "native", "{row}");
        let stated = row["value"]["projection_reason"].as_str().unwrap();
        assert!(stated.contains(reason), "{stated}");
    }
}

/// The extrude row projected for a taper of 0.1 on a feature with the given id.
fn tapered_row(id: &str, draft: Value) -> Value {
    let mut op = extrude(1, Some(blind(3.0)), new_body());
    op["value"]["draft"] = draft;
    let mut tapered = feature(2, "Tapered", op);
    tapered["id"] = json!(id);
    let ir = design_only(
        vec![
            feature(1, "Base", json!({"kind":"sketch","value":sketch_id(1)})),
            tapered,
        ],
        vec![square_sketch(1, 1)],
        None,
    );
    let rows = rows(&ir);
    let row = rows.iter().find(|row| row["id"] == id).unwrap();
    operation(row).clone()
}

#[test]
fn an_onshape_taper_that_omits_inner_loops_leaves_the_proof_to_the_writer() {
    let draft = json!({"end":lit(json!(0.1)),"neutral":"origin"});
    let row = tapered_row("onshape:model:feature#Tapered", draft.clone());
    assert_eq!(row["kind"], "extrude");
    assert_eq!(row["value"]["inner_wire_taper"], "unstated");
    assert_eq!(row["value"]["extent"]["side"]["draft"], -0.1);

    let row = tapered_row(&feature_id(2), draft);
    assert_eq!(row["kind"], "native");
    assert!(row["value"]["projection_reason"]
        .as_str()
        .unwrap()
        .contains("does not state how inner loops taper"));
}

#[test]
fn a_freecad_pads_taper_runs_from_the_drawn_profile() {
    let draft = |end: f64| json!({"end":lit(json!(end)),"holes":{"kind":"with_outer"}});
    for end in [-0.1, 0.1] {
        let pad = tapered_row("fcstd:design:feature#Pad", draft(end));
        assert_eq!(pad["kind"], "extrude", "{pad}");
        assert_eq!(pad["value"]["extent"]["side"]["draft"], -end);
        // A pocket's neutral plane is not proven.
        let mut op = extrude(1, Some(blind(3.0)), cut());
        op["value"]["draft"] = draft(end);
        let ir = design_only(
            vec![
                feature(1, "Base", json!({"kind":"sketch","value":sketch_id(1)})),
                json!({"id":"fcstd:design:feature#Pocket","name":"Pocket",
                    "definition":{"operation":op}}),
            ],
            vec![square_sketch(1, 1)],
            None,
        );
        let rows = rows(&ir);
        let pocket = rows
            .iter()
            .find(|row| row["id"] == "fcstd:design:feature#Pocket")
            .unwrap();
        assert_eq!(operation(pocket)["kind"], "native");
        assert!(operation(pocket)["value"]["projection_reason"]
            .as_str()
            .unwrap()
            .contains("neutral plane"));
        // Another format that leaves the neutral plane out proves nothing about it.
        let other = tapered_row("onshape:model:feature#Tapered", draft(end));
        assert_eq!(other["kind"], "native");
    }
}

#[test]
fn each_remaining_taper_refusal_names_what_is_missing() {
    for (draft, reason) in [
        (
            json!({"end":lit(json!(0.1)),"holes":{"kind":"with_region"}}),
            "does not state a neutral plane",
        ),
        (
            json!({"end":lit(json!(0.1)),"neutral":"origin",
                "holes":{"kind":"angles","end":lit(json!(0.2))}}),
            "inner loops their own angles",
        ),
    ] {
        let row = tapered_row("onshape:model:feature#Tapered", draft);
        assert_eq!(row["kind"], "native");
        let stated = row["value"]["projection_reason"].as_str().unwrap();
        assert!(stated.contains(reason), "{stated}");
    }
}

#[test]
fn a_datum_plane_limit_ends_the_extrude_on_its_frame() {
    let xyz = |v: [f64; 3]| json!({"x": v[0], "y": v[1], "z": v[2]});
    let plane = json!({"kind":"datum","value":{"element":{"kind":"plane","value":{
        "inputs":[],"after":[],"resolved_in":{},"resolved":{"origin":xyz([0.0,0.0,12.0]),
        "normal":xyz([0.0,0.0,1.0]),"x_axis":xyz([1.0,0.0,0.0])}}},
        "native_options":{},"source_settings":{}}});
    let target = json!({"at":{"kind":"input"},"native":["UpToFace"],
        "picks":{"kind":"named","value":[{"target":{"kind":"datum",
        "value":{"feature":feature_id(2)}}}]}});
    let span = json!({"kind":"between","start":{"kind":"at_origin"},
        "end":{"kind":"to_geometry","value":{"target":target}}});
    let ir = design_only(
        vec![
            feature(1, "Base", json!({"kind":"sketch","value":sketch_id(1)})),
            feature(2, "Limit", plane),
            feature(3, "Pad", extrude(1, Some(span), new_body())),
        ],
        vec![square_sketch(1, 1)],
        None,
    );
    let rows = rows(&ir);
    let pad = rows.iter().find(|row| row["id"] == feature_id(3)).unwrap();
    assert_eq!(operation(pad)["kind"], "extrude", "{pad}");
    let termination = &operation(pad)["value"]["extent"]["side"]["termination"];
    assert_eq!(termination["kind"], "to_plane");
    assert_eq!(termination["plane"]["origin"]["z"], 12.0);
}

#[test]
fn synthetic_history_scope_has_a_real_product_definition() {
    let ir = design_with_parameters(
        vec![feature(
            1,
            "Sketch",
            json!({"kind":"sketch","value":sketch_id(1)}),
        )],
        vec![square_sketch(1, 1)],
        None,
        vec![length_parameter(1, "width", Some(10.0))],
    );
    assert!(ir
        .model
        .product_definitions
        .iter()
        .any(|definition| definition.id.as_str() == SCOPE));
    let validation = cadmpeg_ir::validate_neutral(&ir).unwrap();
    assert!(
        validation.is_ok(),
        "{}",
        crate::design_history::tests::validation_failure_summary(&validation)
    );
}

/// A schema-checked synthetic planar carrier for focused region resolver tests.
pub(crate) fn typed_region_carrier(sketch: &str, id: &str, kind: &str, value: Value) -> Value {
    let entity: cadmpeg_ir::design::ops::sketch::SketchEntity<
        cadmpeg_ir::design::ops::sketch::Planar,
    > = serde_json::from_value(json!({"id":id,"sketch":sketch,
            "definition":{"kind":"free","value":{"kind":kind,"value":value}},
            "roles":[],"native_options":{},"source_settings":{}}))
    .unwrap();
    serde_json::to_value(entity).unwrap()
}

/// Put validation rules before the potentially very large arena census in CI output.
pub(crate) fn validation_failure_summary(report: &impl std::fmt::Debug) -> String {
    let full = format!("{report:#?}");
    let Some(field) = full.find("entity_counts:") else {
        return full;
    };
    let Some(start) = full
        .get(field..)
        .and_then(|text| text.find('{'))
        .map(|offset| field + offset)
    else {
        return full;
    };
    let mut depth = 0usize;
    for (offset, character) in full.get(start..).unwrap_or_default().char_indices() {
        if character == '{' {
            depth = depth.saturating_add(1);
        }
        if character == '}' {
            depth = depth.saturating_sub(1);
            if depth == 0 {
                let end = start + offset + character.len_utf8();
                let details = full
                    .get(end..)
                    .unwrap_or_default()
                    .trim_start_matches(|c: char| c == ',' || c.is_whitespace());
                let census = full.get(field..end).unwrap_or_default();
                return format!("Validation diagnostics: {details}\nEntity census: {census}");
            }
        }
    }
    full
}

#[test]
fn public_projection_maps_whole_sketch_revolve_with_endpoint_points_and_datum_axis() {
    for datum_reference in [false, true] {
        let (sketch, mut entities) = square_sketch(1, 2);
        let mut annotations = Vec::new();
        for (i, edge) in entities.iter().enumerate() {
            for (j, end) in ["start", "end"].into_iter().enumerate() {
                annotations.push(json!({"id":format!("test:design:sketch-entity#endpoint{i}{j}"),
                    "sketch":sketch_id(1),"construction":false,
                    "definition":{"kind":"free","value":{"kind":"point","value":edge["definition"]["value"]["value"][end]}},
                    "roles":[],"native_options":{},"source_settings":{}}));
            }
        }
        entities.extend(annotations);
        let origin = json!({"x":-3.0,"y":0.0,"z":0.0});
        let direction = json!({"x":0.0,"y":1.0,"z":0.0});
        let mut turn = revolve(1, blind(std::f64::consts::FRAC_PI_2));
        turn["value"]["axis"]["resolved"] = json!({"origin":origin,"direction":direction});
        if datum_reference {
            turn["value"]["axis"]["inputs"] = json!([{
                "role":{"subject":"whole","relation":{"kind":"coincident"}},
                "reference":{"kind":"picks","value":{"at":{"kind":"input"},
                    "picks":{"kind":"named","value":[{"target":{"kind":"datum","value":{"feature":feature_id(1)}}}]}}}
            }]);
        }
        let axis = datum(
            1,
            "Axis",
            "axis",
            construction(json!({"origin":origin,"direction":direction})),
        );
        let ir = design_only(
            vec![axis, feature(2, "Turn", turn)],
            vec![(sketch, entities)],
            None,
        );
        // Serialize and project typed CADIR through the public conversion entry point.
        let (projected, counts) = super::project(&ir, &mut Report::default()).unwrap();
        assert_eq!(counts.unprojected, 0);
        let turn = projected["features"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"] == feature_id(2))
            .unwrap();
        assert_eq!(operation(turn)["kind"], "revolve");
        let construction = &operation(turn)["value"]["construction"];
        assert_eq!(construction["kind"], "resolved");
        assert_eq!(
            construction["value"]["profile"],
            json!({"kind":"sketch_profiles","value":{"sketch":sketch_id(1),"profiles":[0]}})
        );
        assert_eq!(construction["value"]["axis"]["origin"], origin);
        assert!(construction["value"]["axis"].get("reference").is_none());
        let boundary = &projected["sketches"][0]["profiles"][0];
        assert_eq!(boundary.as_array().unwrap().len(), 4);
        for edge in boundary.as_array().unwrap() {
            assert!(!edge["entity"].as_str().unwrap().contains("endpoint"));
        }
    }
}

#[test]
fn extrusion_vectors_follow_the_selected_sketch_normal_and_span_side() {
    for normal in [[0.0_f64, 0.0, 1.0], [0.0, 0.0, -1.0]] {
        for (opposite, noise) in [(false, 0.0), (false, 1e-13), (true, 0.0), (true, 1e-13)] {
            for (span, against, symmetric) in [
                (blind(5.0), false, false),
                (blind(-5.0), true, false),
                (
                    json!({"kind":"symmetric", "amount":lit(json!(8.0)), "measure":"total"}),
                    false,
                    true,
                ),
            ] {
                let mut travel = normal.map(|v| if opposite { -v } else { v });
                travel[0] = noise;
                let [x, y, z] = travel;
                let length = x.hypot(y).hypot(z);
                let travel = travel.map(|v| v / length);
                let mut op = extrude(1, Some(span), new_body());
                op["value"]["direction"] = json!({"kind":"along", "direction":{
                    "inputs":[], "after":[], "resolved_in":{},
                    "resolved":{"x":travel[0], "y":travel[1], "z":travel[2]}}});
                let (mut sketch, entities) = square_sketch(1, 1);
                sketch["plane"] = frame([0.0; 3], normal, [1.0, 0.0, 0.0]);
                let mut ir = design_only(
                    vec![feature(1, "Block", op)],
                    vec![(sketch, entities)],
                    None,
                );
                let projected = project(&mut ir, &mut Report::default()).unwrap();
                assert_eq!(projected.unprojected, 0);
                let rows = rows(&ir);
                let value = &operation(&rows[1])["value"];
                assert_eq!(
                    value["direction"]["kind"],
                    if opposite ^ against {
                        "reversed_profile_normal"
                    } else {
                        "profile_normal"
                    }
                );
                assert_eq!(
                    value["extent"]["kind"],
                    if symmetric { "symmetric" } else { "one_sided" }
                );
            }
        }
    }
}

#[test]
fn oblique_extrusion_vectors_remain_unprojected() {
    let length = 0.001_f64.hypot(1.0);
    for resolved in [
        Some(json!({"x":0.001 / length,"y":0.0,"z":1.0 / length})),
        Some(json!({"x":1.0,"y":0.0,"z":0.0})),
    ] {
        let mut op = extrude(1, Some(blind(5.0)), new_body());
        op["value"]["direction"] = json!({"kind":"along", "direction":{
            "inputs":[], "after":[], "resolved_in":{}}});
        if let Some(resolved) = resolved {
            op["value"]["direction"]["direction"]["resolved"] = resolved;
        }
        let mut ir = design_only(
            vec![feature(1, "Block", op)],
            vec![square_sketch(1, 1)],
            None,
        );
        let projected = project(&mut ir, &mut Report::default()).unwrap();
        assert_eq!(projected.unprojected, 1);
    }
}

#[test]
fn unsupported_extrusion_direction_names_only_kind_and_field_names() {
    let direction = json!({"kind":"synthetic_axis", "value":{
        "reference":"private operand", "resolved":{"x":0.0,"y":0.0,"z":1.0}
    }});
    assert_eq!(super::ops::extrusion_direction_refusal(&direction),
        "its extrusion direction kind synthetic_axis is not supported yet (fields: [kind, value]; payload fields: [reference, resolved])");
    assert_eq!(super::ops::extrusion_direction_refusal(&Value::Null),
        "its extrusion direction kind unstated is not supported yet (fields: []; payload fields: [])");
}

#[test]
fn oblique_extrusion_refusal_reports_the_direction_angle() {
    let mut op = extrude(1, Some(blind(5.0)), new_body());
    op["value"]["direction"] = json!({"kind":"along", "direction":{
        "inputs":[], "after":[], "resolved_in":{},
        "resolved":{"x":1.0,"y":0.0,"z":0.0}}});
    let mut ir = design_only(
        vec![feature(1, "Block", op)],
        vec![square_sketch(1, 1)],
        None,
    );
    let mut report = Report::default();
    let projected = project(&mut ir, &mut report).unwrap();
    assert_eq!(projected.unprojected, 1);
    assert!(report.losses().iter().any(|loss| loss.detail.contains(
        "its extrusion direction kind along is 90.000000000 degrees from the profile normal; oblique extrusion is not supported yet"
    )));
}

#[test]
fn a_missing_extrusion_vector_is_refused_at_the_projection_boundary() {
    // Exercise unresolved wire operands directly: typed CADIR may reject a
    // construction without either a resolved value or construction inputs.
    let ir = block(Some(blind(5.0)));
    let wire = crate::ir_wire::to_value(&ir).unwrap();
    let design = &wire["design"];
    let plan = super::Plan::new(design).unwrap();
    let sketches = super::sketch::Sketches::new(design);
    let binder = super::parameters::Binder::new(design);
    for resolved in [None, Some(Value::Null)] {
        let mut op = extrude(1, Some(blind(5.0)), new_body());
        op["value"]["direction"] = json!({"kind":"along", "direction":{
            "inputs":[], "after":[], "resolved_in":{}}});
        if let Some(resolved) = resolved {
            op["value"]["direction"]["direction"]["resolved"] = resolved;
        }
        let error =
            super::ops::project(&op, &feature_id(1), &plan, &sketches, &binder).unwrap_err();
        assert_eq!(error, "its extrusion vector is not resolved");
    }
}

#[test]
fn sheet_metal_side_roots_keep_the_main_timeline() {
    let mut design = ordered_with(
        json!([{"kind":"feature","value":"base"}]),
        vec![
            json!({"kind":"ordered","value":{"id":"flat","kind":"timeline",
                "members":[{"kind":"feature","value":"flat-feature"}]}}),
            json!({"kind":"ordered","value":{"id":"cut-list","kind":"timeline",
                "members":[{"kind":"feature","value":"folder"}]}}),
        ],
    );
    // The main timeline need not be the first root.
    design["scopes"][0]["roots"] = json!(["flat", "root", "cut-list"]);
    design["features"].as_array_mut().unwrap().extend([
        json!({"id":"flat-feature","definition":{"operation":{"kind":"sheet_metal",
            "value":{"kind":{"kind":"flat_pattern","value":{}}}}}}),
        json!({"id":"folder","definition":{"operation":native("sldprt:tree_node")}}),
    ]);
    let order = super::timeline::order(&design).unwrap();
    assert_eq!(order.members, ["base", "flat-feature", "folder"]);
    assert!(order.refusals.is_empty());

    // A modeling operation hidden beneath an innocuous root name is not skipped.
    design["features"]
        .as_array_mut()
        .unwrap()
        .last_mut()
        .unwrap()["definition"]["operation"] = json!({"kind":"extrude","value":{}});
    let order = super::timeline::order(&design).unwrap();
    assert_eq!(order.members, ["base", "flat-feature", "folder"]);
    assert_eq!(order.refusals, std::collections::BTreeMap::from([(
        "folder".to_owned(),
        "the independent root cut-list is kept as imported geometry; multiple modeling timelines are not supported yet".to_owned(),
    )]));
}

#[test]
fn fragment_closure_uses_only_the_uniquely_selected_cadir_boundary() {
    use std::f64::consts::{PI, TAU};
    let line = |a: (f64, f64), b: (f64, f64)| {
        json!({"kind":"line","value":{"start":{"u":a.0,"v":a.1},
            "end":{"u":b.0,"v":b.1}}})
    };
    let arc = |x: f64, a: f64, b: f64| {
        json!({"kind":"arc","value":{"center":{"u":x,"v":0.},
            "radius":2.,"start":a,"end":b}})
    };
    let pick = |i: usize, k: u64, n: u64| {
        json!({"entity":format!("test:design:sketch-entity#closure{i}"),
            "fragment":{"index":k,"count":n}})
    };
    let square = |gap: f64| {
        vec![
            line((0., 0.), (4., 0.)),
            line((4. + gap, 0.), (4., 4.)),
            line((4., 4.), (0., 4.)),
            line((0., 4.), (0., 0.)),
        ]
    };
    let four: Vec<_> = (0..4).map(|i| pick(i, 0, 1)).collect();
    let mut duplicate = square(0.);
    duplicate.push(line((4., 0.), (0., 0.)));
    let mut duplicate_picks = four.clone();
    duplicate_picks.push(pick(4, 0, 1));
    let mut junction = square(0.);
    junction.push(line((4., 0.), (6., -2.)));
    let mut ambiguous = four.clone();
    ambiguous.push(pick(4, 0, 1));
    let mut two_regions = square(0.);
    two_regions.extend([
        line((4., 0.), (6., -2.)),
        line((6., -2.), (6., 0.)),
        line((6., 0.), (4., 0.)),
    ]);
    let cases = vec![
        (
            "two regions sharing a vertex",
            two_regions,
            (0..7).map(|i| pick(i, 0, 1)).collect(),
            false,
        ),
        ("reversed duplicate", duplicate, duplicate_picks, true),
        (
            "periodic duplicate arc",
            vec![
                arc(0., 0., PI),
                arc(0., TAU, TAU + PI),
                line((-2., 0.), (2., 0.)),
            ],
            vec![pick(0, 0, 1), pick(1, 0, 1), pick(2, 0, 1)],
            true,
        ),
        (
            "tangent arcs",
            vec![
                arc(0., PI / 2., 3. * PI / 2.),
                arc(4., -PI / 2., PI / 2.),
                line((0., -2.), (4., -2.)),
                line((4., 2.), (0., 2.)),
            ],
            four.clone(),
            true,
        ),
        ("sub-tolerance gap", square(5e-8), four.clone(), true),
        ("above-tolerance gap", square(2e-7), four.clone(), false),
        ("unselected T branch", junction.clone(), four.clone(), true),
        ("selected T branch", junction, ambiguous, false),
        (
            "trimmed carrier",
            vec![
                line((0., 0.), (8., 0.)),
                line((4., 0.), (4., 4.)),
                line((4., 4.), (0., 4.)),
                line((0., 4.), (0., 0.)),
            ],
            vec![pick(0, 0, 2), pick(1, 0, 1), pick(2, 0, 1), pick(3, 0, 1)],
            true,
        ),
    ];
    for (name, geometries, boundary, accepted) in cases {
        let (sketch, _) = square_sketch(1, 1);
        let entities = geometries
            .into_iter()
            .enumerate()
            .map(|(i, geometry)| {
                json!({"id":format!("test:design:sketch-entity#closure{i}"),"sketch":sketch_id(1),
                    "definition":{"kind":"free","value":geometry},
                    "roles":[],"native_options":{},"source_settings":{}})
            })
            .collect();
        let mut op = extrude(1, Some(blind(3.)), new_body());
        op["value"]["profile"] = json!({"at":{"kind":"input"},
            "picks":{"kind":"named","value":[{"target":{"kind":"sketch_region",
                "value":{"sketch":sketch_id(1),"region":{"outer":boundary,"holes":[]}}}}]}});
        let mut ir = design_only(vec![feature(1, name, op)], vec![(sketch, entities)], None);
        let mut report = Report::default();
        let written = project(&mut ir, &mut report).unwrap();
        assert_eq!(
            written.unprojected == 0,
            accepted,
            "{name}: {:?}",
            report.losses()
        );
    }
}

#[test]
fn no_effect_options_preserve_projected_geometry() {
    // The projected history holds the sketch row first; the options belong to the swept row.
    let swept = |ir: &CadIr| {
        rows(ir)
            .into_iter()
            .find(|row| operation(row)["kind"] != "sketch")
            .unwrap()
    };
    for (name, option, value) in [
        ("extrude", "outside", lit(json!(false))),
        (
            "extrude",
            "fit",
            json!({"outer":lit(json!(0.0)), "inner":lit(json!(0.0))}),
        ),
        (
            "revolve",
            "fit",
            json!({"outer":lit(json!(0.0)), "inner":lit(json!(0.0))}),
        ),
        (
            "extrude",
            "draft",
            json!({"start":lit(json!(0.0)), "end":lit(json!(0.0)), "neutral":"origin", "holes":{"kind":"with_region"}}),
        ),
    ] {
        let stated = if name == "extrude" {
            extrude(1, Some(blind(5.0)), new_body())
        } else {
            revolve(1, blind(std::f64::consts::TAU))
        };
        let make = |op| {
            design_only(
                vec![feature(1, "Block", op)],
                vec![square_sketch(1, 1)],
                None,
            )
        };
        let mut baseline = make(stated.clone());
        let mut baseline_report = Report::default();
        project(&mut baseline, &mut baseline_report).unwrap();
        let mut changed = stated.clone();
        changed["value"][option] = value;
        let mut ir = make(changed);
        let mut report = Report::default();
        assert_eq!(project(&mut ir, &mut report).unwrap().unprojected, 0);
        assert_eq!(
            operation(&swept(&ir)),
            operation(&swept(&baseline)),
            "{name}/{option} must leave the projected geometry unchanged"
        );
        assert!(report
            .losses()
            .iter()
            .any(|loss| loss.code.as_deref() == Some("design-history/option-ignored")));

        let mut active = stated;
        active["value"][option] = match option {
            "outside" => lit(json!(true)),
            "fit" => json!({"outer":lit(json!(1.0)), "inner":lit(json!(0.0))}),
            _ => json!({"start":lit(json!(0.0)), "end":lit(json!(0.1)), "neutral":"start"}),
        };
        let mut ir = make(active);
        let result = project(&mut ir, &mut Report::default()).unwrap();
        if option == "outside" {
            // Unlike outside=false, outside=true sweeps the complement of the
            // profile regions and must survive projection.
            assert_eq!(result.unprojected, 0);
            assert_eq!(
                operation(&swept(&ir))["value"]["outside"],
                lit(json!(true)),
                "{:#}",
                swept(&ir)
            );
            assert_ne!(operation(&swept(&ir)), operation(&swept(&baseline)));
        } else {
            assert_eq!(result.unprojected, 1);
        }
    }
}

#[test]
fn sheet_cut_options_that_are_on_are_named_one_by_one() {
    use crate::Severity::Degraded;
    let across_loss = ("Slot", "design-history/sheet-cut-across-bend", Degraded);
    let normal_loss = ("Slot", "design-history/sheet-cut-normal", Degraded);
    let project_cut = |options: Value, refused: bool| {
        let mut slot = extrude(2, Some(blind(1.0)), cut());
        if refused {
            slot["value"]["fit"] = json!({"outer": lit(json!(1.0)), "inner": lit(json!(0.0))});
        }
        slot["value"]["native_options"] = options;
        let mut ir = design_only(
            vec![
                feature(1, "Plate", extrude(1, Some(blind(2.0)), new_body())),
                feature(2, "Slot", slot),
            ],
            vec![square_sketch(1, 1), square_sketch(2, 2)],
            None,
        );
        let mut report = Report::default();
        let written = project(&mut ir, &mut report).unwrap();
        (rows(&ir), written.unprojected, report)
    };
    let named = |report: &Report| {
        report
            .losses()
            .iter()
            .filter_map(|loss| {
                let code = loss.code.clone()?;
                code.starts_with("design-history/sheet-cut-").then(|| {
                    assert_eq!(loss.stage, crate::Stage::Map);
                    (loss.subject.clone(), code, loss.severity)
                })
            })
            .collect::<Vec<_>>()
    };
    let owned = |losses: &[(&str, &str, crate::Severity)]| {
        losses
            .iter()
            .map(|(subject, code, severity)| (subject.to_string(), code.to_string(), *severity))
            .collect::<Vec<_>>()
    };
    let options = |across: bool, normal: bool| {
        json!({
            "inventor:cut_across_bends": {"kind": "bool", "value": lit(json!(across))},
            "inventor:cut_normal_to_flat": {"kind": "bool", "value": lit(json!(normal))}})
    };
    let (plain, _, report) = project_cut(json!({}), false);
    assert!(named(&report).is_empty(), "{report:?}");
    for (across, normal, expected) in [
        (false, false, vec![]),
        (true, false, vec![across_loss]),
        (false, true, vec![normal_loss]),
        (true, true, vec![across_loss, normal_loss]),
    ] {
        let (projected, unprojected, report) = project_cut(options(across, normal), false);
        assert_eq!(unprojected, 0, "{report:?}");
        assert_eq!(named(&report), owned(&expected), "{report:?}");
        assert_eq!(projected, plain, "an option must not change the history");
    }
    // A Cut that is itself refused still names the option.
    let (_, unprojected, report) = project_cut(options(true, false), true);
    assert_eq!(unprojected, 1, "{report:?}");
    assert_eq!(named(&report), owned(&[across_loss]), "{report:?}");
}

#[test]
fn split_box_native_options_do_not_prove_the_kept_side() {
    // Public encoder-generated cube; the plane crosses its middle at z = 5.
    let cube = cadmpeg_ir::examples::unit_cube().unwrap();
    let wire = crate::ir_wire::to_value(&cube).unwrap();
    let body = wire["geometry"]["bodies"][0]["id"].clone();
    let selection = |kind: &str, id: Value| {
        let pick = if kind == "body" {
            json!({"target":{"kind":"entity","value":{"kind":"root","value":{"container":TIMELINE}}},
                "resolved":[{"kind":"body","value":id}]})
        } else {
            json!({"target":{"kind":kind,"value":id}})
        };
        json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[pick]}})
    };
    let plane = datum(
        1,
        "Split plane",
        "plane",
        construction(json!({"origin":xyz([0.0, 0.0, 5.0]),
            "normal":xyz([0.0, 0.0, 1.0]), "x_axis":xyz([1.0, 0.0, 0.0])})),
    );
    let split = json!({"kind":"split","value":{"native_options":{},"source_settings":{},
        "mode":{"kind":"by_tools","targets":selection("body", body),
            "tools":{"kind":"geometry","tools":selection("feature_result", json!(feature_id(1))),
                "extend":{"kind":"off"}},"method":{"kind":"intersect"}}}});
    let mut ir = design_only(
        vec![plane.clone(), feature(2, "Split", split.clone())],
        vec![],
        None,
    );
    let mut report = Report::default();
    project(&mut ir, &mut report).unwrap();
    assert_eq!(operation(&rows(&ir)[1])["kind"], "split_body");

    // A source setting nobody reads does not stop the split here: the row names it, and the
    // writer keeps the split only when the rebuilt pieces match the recorded ones.
    let mut settled = split.clone();
    settled["value"]["source_settings"] =
        json!({"test:setting":{"kind":"bool","value":{"kind":"literal","value":true}}});
    let mut ir = design_only(
        vec![plane.clone(), feature(2, "Split", settled)],
        vec![],
        None,
    );
    let mut report = Report::default();
    project(&mut ir, &mut report).unwrap();
    assert_eq!(operation(&rows(&ir)[1])["kind"], "split_body");

    // A matching flag and an opposite flag are equally opaque. Neither may
    // bypass the refusal, even when the typed kept side is also supplied.
    for native_side in [false, true] {
        let mut candidate = split.clone();
        candidate["value"]["mode"]["kept"] =
            json!({"kind":"side","value":{"side":{"kind":"literal","value":false}}});
        candidate["value"]["native_options"] = json!({"test:reverse_side":{
            "kind":"bool","value":{"kind":"literal","value":native_side}}});
        let mut ir = design_only(
            vec![plane.clone(), feature(2, "Split", candidate)],
            vec![],
            None,
        );
        let geometry = serde_json::to_value(&ir.geometry).unwrap();
        let mut report = Report::default();
        project(&mut ir, &mut report).unwrap();
        assert_eq!(super::json::kind(operation(&rows(&ir)[1])), Some("native"));
        assert!(report.losses().iter().any(|loss| {
            loss.code.as_deref() == Some(CODE_FEATURE)
                && loss
                    .detail
                    .contains("split native_options is not supported yet")
        }));
        assert_eq!(serde_json::to_value(&ir.geometry).unwrap(), geometry);
    }
}

#[test]
fn a_body_split_with_unread_options_names_them_for_the_writer() {
    let picks = |pick: Value| {
        json!({"at":{"kind":"input"},
            "picks":{"kind":"named","value":[pick]}})
    };
    let body = json!({"target":{"kind":"feature_result","value":feature_id(1)},
        "resolved":[{"kind":"body","value":"synthetic:cube:body#0"}]});
    let plane = datum(
        1,
        "Split plane",
        "plane",
        construction(json!({"origin":xyz([0.0, 0.0, 5.0]),
            "normal":xyz([0.0, 0.0, 1.0]), "x_axis":xyz([1.0, 0.0, 0.0])})),
    );
    let option = json!({"test:side":{"kind":"bool","value":{"kind":"literal","value":false}}});
    let project_split = |options: Value, settings: Value, target: Value| {
        let split = json!({"kind":"split","value":{"native_options":options,
            "source_settings":settings,"mode":{"kind":"by_tools","targets":picks(target),
                "tools":{"kind":"geometry",
                    "tools":picks(json!({"target":{"kind":"feature_result","value":feature_id(1)}})),
                    "extend":{"kind":"off"}},"method":{"kind":"intersect"}}}});
        let mut ir = design_only(
            vec![plane.clone(), feature(2, "Split", split)],
            vec![],
            None,
        );
        let result = project(&mut ir, &mut Report::default()).unwrap();
        (operation(&rows(&ir)[1]).clone(), result.unprojected)
    };
    let (read, unprojected) = project_split(json!({}), json!({}), body.clone());
    assert_eq!(
        (read["kind"].as_str(), unprojected),
        (Some("split_body"), 0)
    );
    assert!(read["value"].get("unread_options").is_none());
    let (unread, unprojected) = project_split(option.clone(), json!({}), body.clone());
    assert_eq!(
        (unread["kind"].as_str(), unprojected),
        (Some("split_body"), 0)
    );
    assert_eq!(unread["value"]["unread_options"], json!(["test:side"]));
    // A source setting nobody reads is named the same way, alone and beside an option.
    let setting = json!({"test:setting":{"kind":"bool","value":{"kind":"literal","value":true}}});
    let (unread, unprojected) = project_split(json!({}), setting.clone(), body.clone());
    assert_eq!(
        (unread["kind"].as_str(), unprojected),
        (Some("split_body"), 0)
    );
    assert_eq!(unread["value"]["unread_options"], json!(["test:setting"]));
    let (unread, _) = project_split(option, setting, body);
    assert_eq!(
        unread["value"]["unread_options"],
        json!(["test:side", "test:setting"])
    );
}

fn helix_after_a_block(options: Value) -> CadIr {
    let helix = json!({"kind": "helical_sweep", "value": {
        "section": {"kind": "profile", "at": {"kind": "input"}, "picks": {"kind": "named",
            "value": [{"target": {"kind": "sketch", "value": sketch_id(2)}}]}},
        "helix": {
            "placement": {"inputs": [], "after": [], "resolved_in": {}, "resolved": {
                "origin": {"x": 0.0, "y": 0.0, "z": 0.0},
                "x_axis": {"x": 1.0, "y": 0.0, "z": 0.0},
                "y_axis": {"x": 0.0, "y": 1.0, "z": 0.0},
                "z_axis": {"x": 0.0, "y": 0.0, "z": 1.0}}},
            "shape": {"kind": "helix", "value": {"law": {"kind": "pitch_height", "value": {
                "pitch": lit(json!(5.0)), "height": lit(json!(20.0))}}}},
            "hand": lit(json!("right"))},
        "output": {"boolean": new_body()},
        "native_options": options, "source_settings": {}}});
    design_only(
        vec![
            feature(1, "Block", extrude(1, Some(blind(5.0)), new_body())),
            feature(3, "Section", json!({"kind":"sketch","value":sketch_id(2)})),
            feature(2, "Coil", helix),
        ],
        vec![square_sketch(1, 1), square_sketch(2, 3)],
        None,
    )
}

#[test]
fn a_helix_option_map_is_left_unread_with_an_info_note() {
    let options =
        json!({"test:flag": {"kind": "integer", "value": {"kind": "literal", "value": 3}}});
    let mut ir = helix_after_a_block(options);
    let mut report = Report::default();
    let written = project(&mut ir, &mut report).unwrap();
    assert_eq!(written.unprojected, 0, "{report:?}");
    let projected = rows(&ir);
    assert_eq!(operation(&projected[3])["kind"], "helical_sweep");
    let notes: Vec<_> = report
        .losses()
        .iter()
        .filter(|loss| loss.code.as_deref() == Some("design-history/native-options-unread"))
        .collect();
    assert_eq!(notes.len(), 1, "{report:?}");
    assert_eq!(notes[0].severity, crate::Severity::Info);
    assert_eq!(notes[0].subject, "Coil");
    assert!(notes[0].detail.contains("test:flag"));
}

#[test]
fn a_helix_with_no_options_gets_no_note() {
    let mut ir = helix_after_a_block(json!({}));
    let mut report = Report::default();
    let written = project(&mut ir, &mut report).unwrap();
    assert_eq!(written.unprojected, 0, "{report:?}");
    assert!(!codes(&report)
        .iter()
        .any(|code| code == "design-history/native-options-unread"));
}

#[test]
fn spatial_unknown_construction_converts_with_the_flat_sketch_note() {
    let ir = design_only(
        vec![feature(
            1,
            "Spatial sketch",
            json!({
                "kind":"spatial_sketch","value":"test:design:spatial-sketch#1"
            }),
        )],
        vec![],
        None,
    );
    let mut wire = crate::ir_wire::to_value(&ir).unwrap();
    wire["design"]["spatial_sketches"] = json!([{
        "id":"test:design:spatial-sketch#1","owner":feature_id(1),"solve":{"status":"current"},
        "native_options":{},"source_settings":{}
    }]);
    wire["design"]["spatial_sketch_entities"] = json!([{
        "id":"test:design:spatial-sketch-entity#1","sketch":"test:design:spatial-sketch#1",
        "roles":[],"native_options":{},"source_settings":{},"definition":{"kind":"free","value":{
            "kind":"point","value":{"x":0.0,"y":0.0,"z":0.0}
        }}
    }]);
    let mut ir = crate::ir_wire::from_value(wire).unwrap();
    let mut report = Report::default();
    project(&mut ir, &mut report).unwrap();
    assert_eq!(
        rows(&ir)[0]["source_properties"]["construction_stated"],
        "false"
    );
    let notes: Vec<_> = report
        .losses()
        .iter()
        .filter(|loss| loss.code.as_deref() == Some(CODE_CONSTRUCTION))
        .collect();
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0].detail, "the source did not state which sketch entities are construction geometry; they were read as profile geometry");
}

#[test]
fn geometry_free_native_requires_equal_stored_states_and_no_consumers() {
    for case in [
        "equal",
        "different",
        "missing",
        "consumer",
        "stale",
        "duplicate",
        "specific_native",
    ] {
        let mut later = feature(2, "Later", native("test:tree_node"));
        if case == "consumer" {
            later["definition"]["operation"]["value"]["source_settings"] = json!({"test:consumer":{"kind":"selection","value":{"at":{"kind":"input"},"picks":{"kind":"named","value":[{"target":{"kind":"feature_result","value":feature_id(1)}}]}}}});
        }
        let ir = design_only(
            vec![
                feature(1, "Editable display name", native("sldprt:unknown")),
                later,
            ],
            vec![],
            None,
        );
        let mut wire = crate::ir_wire::to_value(&ir).unwrap();
        if case == "specific_native" {
            wire["design"]["features"][0]["definition"]["operation"] =
                native("sldprt:mirror_shape");
        }
        let records = serde_json::to_value(&ir.geometry).unwrap();
        let content = json!({"base":{"kind":"empty"},"delta":{
            "records":records,"removed":[],"names":[],"owners":{},
            "members":{},"instance_bodies":[],"poses":[]}});
        let before = json!({"id":"test:design:evaluation#1","scope":SCOPE,
            "status":"current","of":{"kind":"state","value":{"kind":"start","value":TIMELINE}},
            "content":content});
        let mut after = json!({"id":"test:design:evaluation#2","scope":SCOPE,
            "status":"current","of":{"kind":"state","value":{"kind":"after",
                "value":{"kind":"feature","value":feature_id(1)}}},"content":content});
        if case == "different" {
            after["content"]["delta"]["records"] =
                serde_json::to_value(cadmpeg_ir::document::Topology::default()).unwrap();
        }
        if case == "stale" {
            after["status"] = json!("stale");
        }
        let mut evaluations = vec![before];
        if case != "missing" {
            evaluations.push(after.clone());
        }
        if case == "duplicate" {
            after["id"] = json!("test:design:evaluation#3");
            evaluations.push(after);
        }
        wire["design"]["evaluations"] = json!(evaluations);
        let ir = crate::ir_wire::from_value(wire).unwrap();
        let mut report = Report::default();
        let (rows, projected) = super::project(&ir, &mut report).unwrap();
        if case == "equal" {
            assert_eq!(projected.unprojected, 0);
            assert_eq!(rows["features"][0]["id"], feature_id(2));
            assert!(report.losses().iter().any(|loss| {
                loss.detail
                    .contains("left out because it makes no solid geometry")
            }));
        } else {
            assert_eq!(projected.unprojected, 1, "{case}");
            assert!(
                report.losses().iter().any(|loss| {
                    loss.detail.contains(if case == "specific_native" {
                        "replacing a source shape with its mirror"
                    } else {
                        "the source states only its own kind"
                    })
                }),
                "{case}"
            );
        }
    }
}

#[test]
fn only_a_fusion_sketch_item_that_places_no_sketch_stays_a_sketch_row() {
    let operation = json!({"kind":"unresolved",
        "value":{"family":"sketch","native_options":{},"source_settings":{}}});
    for (id, unprojected, kind) in [
        ("f3d:design:feature#1", 0, "sketch"),
        ("test:design:feature#1", 1, "native"),
    ] {
        let item = json!({"id":id,"name":"Sketch","definition":{"operation":operation}});
        let ir = design_only(vec![item], Vec::new(), None);
        let mut report = Report::default();
        let (projected, counts) = super::project(&ir, &mut report).unwrap();
        assert_eq!(counts.unprojected, unprojected, "{id}: {report:?}");
        assert_eq!(
            projected["features"][0]["definition"]["value"]["kind"], kind,
            "{id}"
        );
    }
}

#[test]
fn a_joint_that_cannot_be_read_does_not_stop_the_history() {
    for family in ["joint", "rigid_group"] {
        for (suppressed, rolled_back) in [(false, false), (true, false), (false, true)] {
            let unread = json!({"kind":"unresolved",
                "value":{"family":family,"native_options":{},"source_settings":{}}});
            let mut step = feature(1, "Step", unread);
            step["suppressed"] = json!({"kind":"literal","value":suppressed});
            let ir = design_only(vec![step], Vec::new(), rolled_back.then_some(1));
            let mut report = Report::default();
            let (projected, counts) = super::project(&ir, &mut report).unwrap();
            assert_eq!(counts.unprojected, 0, "{family}");
            let row = &projected["features"][0];
            assert_eq!(row["definition"]["value"]["kind"], "assembly_joint");
            assert_eq!(row["source_properties"]["unread_joint"], "true");
            assert_eq!(
                report
                    .losses()
                    .iter()
                    .filter(|loss| loss.detail.contains(super::UNREAD_JOINT))
                    .count(),
                usize::from(!suppressed && !rolled_back),
                "{family} {suppressed} {rolled_back}"
            );
        }
    }
}

#[test]
fn a_reference_step_without_readable_geometry_stops_only_the_steps_that_need_it() {
    let unread = json!({"kind":"unresolved",
        "value":{"family":"datum","native_options":{},"source_settings":{}}});
    for needed in [false, true] {
        let (mut sketch, entities) = square_sketch(1, 2);
        if needed {
            sketch["plane"]["inputs"] = json!([{"role":{"subject":"whole","relation":{"kind":"coincident"}},"reference":{"kind":"picks","value":{"at":{"kind":"input"},"picks":{"kind":"named","value":[{"target":{"kind":"datum","value":{"feature":feature_id(1)}}}]}}}}]);
            sketch["plane"].as_object_mut().unwrap().remove("resolved");
        }
        let ir = design_only(
            vec![
                feature(1, "Frame", unread.clone()),
                feature(2, "Sketch", json!({"kind":"sketch","value":sketch_id(1)})),
            ],
            vec![(sketch, entities)],
            None,
        );
        let mut report = Report::default();
        let (projected, counts) = super::project(&ir, &mut report).unwrap();
        assert_eq!(counts.unprojected, usize::from(needed), "{report:?}");
        assert_eq!(
            projected["features"][0]["definition"]["value"]["kind"],
            "tree_node"
        );
        assert_eq!(
            report
                .losses()
                .iter()
                .any(|loss| loss.detail.contains(&feature_id(1))),
            needed,
            "{report:?}"
        );
    }
}

#[test]
fn refused_operations_name_only_the_typed_kind_or_family() {
    for (operation, expected) in [
        (
            native("sldprt:synthetic_kind"),
            "the source states only its own kind (\"sldprt:synthetic_kind\")",
        ),
        (
            json!({"kind":"unresolved","value":{"family":"extrude","native_options":{},"source_settings":{}}}),
            "the source states only its family (\"extrude\")",
        ),
    ] {
        let ir = design_only(
            vec![feature(1, "Private feature name", operation)],
            Vec::new(),
            None,
        );
        let mut report = Report::default();
        let (projected, counts) = super::project(&ir, &mut report).unwrap();
        assert_eq!(counts.unprojected, 1);
        assert_eq!(
            projected["features"][0]["definition"]["value"]["value"]["projection_reason"],
            expected
        );
        assert!(!expected.contains("Private feature name"));
    }
}

#[test]
fn an_incomplete_base_mesh_stops_by_name() {
    let mut mesh = feature(
        1,
        "Base mesh",
        json!({"kind":"stored","value":{
        "bodies":[],"tessellations":["test:model:tessellation#1"],"origin":{"kind":"base"},
        "native_options":{},"source_settings":{}}}),
    );
    mesh["unstated"] = json!("members");
    let mut ir = design_only(vec![mesh], vec![], None);
    let mut report = Report::default();
    project(&mut ir, &mut report).unwrap();
    assert!(report
        .losses()
        .iter()
        .any(|loss| loss.to_string().contains("Base mesh")
            && loss.to_string().contains("a mesh is not stated")));
    assert!(!rows(&ir).iter().any(|row| row
        .pointer("/definition/value/kind")
        .and_then(Value::as_str)
        == Some("mesh_import")));
}

#[test]
fn placed_occurrences_stand_as_component_markers() {
    for (name, operation) in [
        (
            "one occurrence",
            json!({"kind":"place","value":{"occurrence":"test:model:occ#1","constraints":[],
                "native_options":{},"source_settings":{"f3d:item_kind":{"kind":"text","value":{"kind":"literal","value":"NewComponent"}}}}}),
        ),
        (
            "several occurrences",
            json!({"kind":"place_set","value":{"occurrences":["test:model:occ#1","test:model:occ#2"],
                "native_options":{},"source_settings":{}}}),
        ),
    ] {
        let mut ir = design_only(
            vec![
                feature(1, "First body", extrude(1, Some(blind(3.0)), new_body())),
                feature(2, "Placed", operation),
                // Keep the later profile explicitly in the timeline after the placement.
                feature(
                    3,
                    "Later profile",
                    json!({"kind":"sketch","value":sketch_id(2)}),
                ),
                feature(4, "Later body", extrude(2, Some(blind(5.0)), new_body())),
            ],
            vec![square_sketch(1, 1), square_sketch(2, 3)],
            None,
        );
        let mut report = Report::default();
        let written = project(&mut ir, &mut report).unwrap();
        assert_eq!(written.unprojected, 0, "{name}: {report:?}");
        let kinds: Vec<_> = rows(&ir).iter().map(row_operation_kind).collect();
        assert_eq!(
            kinds,
            ["sketch", "extrude", "insert_component", "sketch", "extrude"],
            "{name}"
        );
    }
}

#[test]
fn placements_with_a_stored_pose_or_unjoined_members_stand_as_component_markers() {
    let fixed = json!({"inputs":[],"after":[{"kind":"fixed","value":[
        [1.0,0.0,0.0,0.0],[0.0,1.0,0.0,0.0],[0.0,0.0,1.0,0.0]]}],"resolved_in":{}});
    for (name, operation) in [
        (
            "a moved occurrence with its stored pose",
            json!({"kind":"place","value":{"occurrence":"test:model:occ#1","base":"parent","placement":fixed,"constraints":[],
                "native_options":{
                    "f3d:source_owner":{"kind":"integer","value":{"kind":"literal","value":2}},
                    "f3d:target_owner":{"kind":"integer","value":{"kind":"literal","value":3}},
                    "f3d:source_world_transform_cm":{"kind":"list","value":[]}},
                "source_settings":{"f3d:item_kind":{"kind":"text","value":{"kind":"literal","value":"CutPaste"}}}}}),
        ),
        (
            "an inserted part whose stored matrix is also stated as a frame",
            json!({"kind":"place","value":{"occurrence":"test:model:occ#1","base":"parent",
                "placement":{"inputs":[],"after":[{"kind":"fixed","value":[
                    [1.0,0.0,0.0,70.0],[0.0,1.0,0.0,0.0],[0.0,0.0,1.0,0.0]]}],
                    "resolved":{"origin":{"x":70.0,"y":0.0,"z":0.0},"x_axis":{"x":1.0,"y":0.0,"z":0.0},
                        "y_axis":{"x":0.0,"y":1.0,"z":0.0},"z_axis":{"x":0.0,"y":0.0,"z":1.0}},
                    "resolved_in":{}},
                "constraints":[],"native_options":{},"source_settings":{}}}),
        ),
        (
            "an insert with members that join no occurrence",
            json!({"kind":"place_set","value":{"occurrences":["test:model:occ#1","test:model:occ#2"],
                "native_options":{"f3d:insert_members":{"kind":"list","value":[
                    {"kind":"integer","value":{"kind":"literal","value":4}}]}},
                "source_settings":{}}}),
        ),
        (
            "a single occurrence of an insert with an unjoined member",
            json!({"kind":"place_set","value":{"occurrences":["test:model:occ#1"],
                "native_options":{"f3d:insert_members":{"kind":"list","value":[]}},"source_settings":{}}}),
        ),
    ] {
        let mut ir = design_only(
            vec![
                feature(1, "First body", extrude(1, Some(blind(3.0)), new_body())),
                feature(2, "Placed", operation),
                // Keep the later profile explicitly in the timeline after the placement.
                feature(
                    3,
                    "Later profile",
                    json!({"kind":"sketch","value":sketch_id(2)}),
                ),
                feature(4, "Later body", extrude(2, Some(blind(5.0)), new_body())),
            ],
            vec![square_sketch(1, 1), square_sketch(2, 3)],
            None,
        );
        let mut report = Report::default();
        let written = project(&mut ir, &mut report).unwrap();
        assert_eq!(written.unprojected, 0, "{name}: {report:?}");
        let kinds: Vec<_> = rows(&ir).iter().map(row_operation_kind).collect();
        assert_eq!(
            kinds,
            ["sketch", "extrude", "insert_component", "sketch", "extrude"],
            "{name}"
        );
    }
}

fn row_operation_kind(row: &Value) -> String {
    operation(row)["kind"].as_str().unwrap().to_owned()
}

#[test]
fn placements_it_cannot_map_are_refused_by_name() {
    for (operation, reason) in [
        (
            json!({"kind":"place","value":{"occurrence":"test:model:occ#1","placement":{"resolved_in":{},"inputs":[],"after":[]}}}),
            "a placement of its own",
        ),
        (
            json!({"kind":"place","value":{"occurrence":"test:model:occ#1","constraints":[{"id":"j"}]}}),
            "constraints of its own",
        ),
        (
            json!({"kind":"place_set","value":{"occurrences":["test:model:occ#1"],
                "native_options":{"f3d:insert_members_unknown":[3]}}}),
            "the source option f3d:insert_members_unknown",
        ),
        (
            json!({"kind":"place","value":{"occurrence":"test:model:occ#1","base":"parent"}}),
            "what its placement is relative to",
        ),
        (
            json!({"kind":"place","value":{"occurrence":"test:model:occ#1","base":"own_occurrence",
                "placement":{"resolved_in":{},"inputs":[],"after":[{"kind":"fixed","value":[
                    [1.0,0.0,0.0,0.0],[0.0,1.0,0.0,0.0],[0.0,0.0,1.0,0.0]]}]}}}),
            "not relative to the parent",
        ),
        (
            json!({"kind":"place","value":{"occurrence":"test:model:occ#1","base":"parent",
                "placement":{"resolved_in":{},"inputs":[{"role":null}],"after":[{"kind":"fixed","value":[
                    [1.0,0.0,0.0,0.0],[0.0,1.0,0.0,0.0],[0.0,0.0,1.0,0.0]]}]}}}),
            "not a stored matrix",
        ),
        (
            json!({"kind":"place","value":{"occurrence":"test:model:occ#1","base":"parent",
                "placement":{"resolved_in":{},"inputs":[],"after":[{"kind":"flip","value":{"kind":"literal","value":true}}]}}}),
            "not a stored matrix",
        ),
        (
            json!({"kind":"place","value":{"occurrence":"test:model:occ#1","base":"parent",
                "placement":{"resolved_in":{},"inputs":[],"after":[],
                    "resolved":{"origin":{"x":70.0,"y":0.0,"z":0.0},"x_axis":{"x":1.0,"y":0.0,"z":0.0},
                        "y_axis":{"x":0.0,"y":1.0,"z":0.0},"z_axis":{"x":0.0,"y":0.0,"z":1.0}}}}}),
            "not a stored matrix",
        ),
        (
            json!({"kind":"place","value":{"occurrence":"test:model:occ#1","scale":{"kind":"uniform"}}}),
            "a scale of its own",
        ),
        (
            json!({"kind":"place","value":{"occurrence":"test:model:occ#1","native_options":{"f3d:mode":{"kind":"text","value":{"kind":"literal","value":"copy"}}}}}),
            "the source option f3d:mode",
        ),
        (
            json!({"kind":"place_set","value":{"occurrences":[]}}),
            "the occurrences it places are not resolved",
        ),
        (
            json!({"kind":"component_pattern","value":{}}),
            "repeating components along a layout is not supported yet",
        ),
        (
            json!({"kind":"mirror_components","value":{}}),
            "mirroring components across a plane is not supported yet",
        ),
    ] {
        // These deliberately incomplete operands test the projection's named
        // refusals, rather than the wire reader's required-field diagnostics.
        // Start with a current typed document and edit only its projection view.
        let ir = design_only(
            vec![feature(
                1,
                "Placed",
                json!({"kind":"place_set","value":{
                "occurrences":[],"native_options":{},"source_settings":{}}}),
            )],
            Vec::new(),
            None,
        );
        let mut design = serde_json::to_value(&ir.design).unwrap();
        design["features"][0]["definition"]["operation"] = operation;
        let mut report = Report::default();
        let (_, written) = super::project_design(&ir, &design, &mut report).unwrap();
        assert_eq!(written.unprojected, 1, "{reason}");
        assert!(
            report
                .losses()
                .iter()
                .any(|loss| loss.detail.contains(reason)),
            "{reason}"
        );
    }
}

#[test]
fn blend_order_uses_the_design_input_instead_of_final_geometry() {
    let ir = block(Some(blind(10.0)));
    let mut wire = crate::ir_wire::to_value(&ir).unwrap();
    let records = wire["geometry"].clone();
    wire["design"]["evaluations"] = json!([{
        "id":"test:design:evaluation#blend-input", "scope":SCOPE, "status":"current",
        "of":{"kind":"state","value":{"kind":"start","value":TIMELINE}},
        "content":{"base":{"kind":"empty"},"delta":{"records":records,
            "removed":[],"names":[],"owners":{},"members":{},"instance_bodies":[],"poses":[]}}
    }]);
    let mut ir = crate::ir_wire::from_value(wire).unwrap();
    ir.geometry = Default::default();
    let resolved = super::resolve_blend_input(&ir, &feature_id(1)).unwrap();
    assert_eq!(resolved["edges"], records["edges"]);
    assert_eq!(resolved["coedges"], records["coedges"]);
    assert_eq!(resolved["surfaces"], records["surfaces"]);
    assert!(super::resolve_blend_input(&ir, "missing").is_err());
    ir.design.evaluations.clear();
    assert!(super::resolve_blend_input(&ir, &feature_id(1)).is_err());
}

#[test]
fn first_body_output_reuses_the_timeline_proof_for_all_swept_readers() {
    for earlier in [
        json!({"kind":"sketch","value":sketch_id(1)}),
        extrude(1, Some(blind(4.0)), new_body()),
        native("test:unread"),
        json!({"kind":"import","value":{}}),
    ] {
        let ir = design_only(
            vec![
                feature(1, "Earlier", native("test:placeholder")),
                feature(2, "Consumer", native("test:consumer")),
            ],
            vec![square_sketch(1, 1)],
            None,
        );
        let mut source = serde_json::to_value(ir).unwrap();
        source["design"]["features"][0]["definition"]["operation"] = earlier.clone();
        let mut plan = super::Plan::new(&source["design"]).unwrap();
        let output = output(unread_join());
        let works = earlier["kind"] == "sketch";
        let normalized = super::ops::first_body_output(&output, &feature_id(2), &plan);
        assert_eq!(normalized["boolean"]["kind"] == "new_body", works);
        if !works {
            assert_eq!(normalized, output);
        }
        plan.stored_inputs.insert(feature_id(2));
        let normalized = super::ops::first_body_output(&output, &feature_id(2), &plan);
        assert_eq!(normalized, output);
    }
}

#[test]
fn a_stored_input_state_that_is_not_proven_empty_keeps_the_join() {
    let mut op = revolve(
        1,
        json!({"kind":"between","start":{"kind":"at_origin"},"end":{"kind":"amount","value":lit(json!(1.0))}}),
    );
    op["value"]["output"] = output(unread_join());
    let ir = design_only(
        vec![
            feature(1, "Sketch", json!({"kind":"sketch","value":sketch_id(1)})),
            feature(2, "Revolve", op),
        ],
        vec![square_sketch(1, 1)],
        None,
    );
    let cube = serde_json::to_string(&ir.geometry).unwrap();
    let mut empty: Value = serde_json::from_str(&cube).unwrap();
    for arena in empty.as_object_mut().unwrap().values_mut() {
        *arena = json!([]);
    }
    // 334 cubes hold 2004 faces, past the bound on a sampled input state.
    let mut large = empty.clone();
    for n in 0..334 {
        let copy: Value = serde_json::from_str(
            &cube.replace("synthetic:cube:", &format!("synthetic:earlier{n}:")),
        )
        .unwrap();
        for (arena, rows) in copy.as_object().unwrap() {
            large[arena]
                .as_array_mut()
                .unwrap()
                .extend(rows.as_array().unwrap().iter().cloned());
        }
    }
    for case in ["empty", "large", "ambiguous", "unreadable"] {
        let records = if case == "large" { &large } else { &empty };
        let mut wire = crate::ir_wire::to_value(&ir).unwrap();
        wire["design"]["evaluations"] = json!([{
            "id":"test:design:evaluation#input", "scope":SCOPE, "status":"current",
            "of":{"kind":"state","value":{"kind":"after",
                "value":{"kind":"feature","value":feature_id(1)}}},
            "content":{"base":{"kind":"empty"},"delta":{"records":records,
                "removed":[],"names":[],"owners":{},"members":{},"instance_bodies":[],"poses":[]}}
        }]);
        let mut ir = crate::ir_wire::from_value(wire).unwrap();
        let evaluation = ir.design.evaluations[0].clone();
        match case {
            "ambiguous" => {
                let mut second = evaluation;
                second.id = serde_json::from_value(json!("test:design:evaluation#other")).unwrap();
                ir.design.evaluations.push(second);
            }
            "unreadable" => {
                // A state based on itself never resolves.
                ir.design.evaluations[0].content.as_mut().unwrap().base =
                    cadmpeg_ir::design::evaluation::StateBase::Evaluation(evaluation.id);
            }
            _ => {}
        }
        let mut report = Report::default();
        project(&mut ir, &mut report).unwrap();
        let rows = rows(&ir);
        let row = operation(rows.last().unwrap());
        if case == "empty" {
            assert_eq!(row["value"]["op"], "new_body");
        } else {
            assert_eq!(row["kind"], "native", "{case}");
            assert!(
                report
                    .losses()
                    .iter()
                    .any(|loss| loss.code.as_deref() == Some(CODE_FEATURE)
                        && loss.subject == "Revolve"),
                "{case}"
            );
        }
    }
}

#[test]
fn first_body_eligibility_is_kept_per_component_across_interleaved_features() {
    let members = [
        (1, "a", "sketch"),
        (2, "b", "extrude"),
        (3, "a", "revolve"),
        (4, "b", "revolve"),
        (5, "a", "revolve"),
    ];
    let design = json!({
        "scopes":[{"definition":"part","roots":["root"]}],
        "containers":[{"kind":"ordered","value":{"id":"root","kind":"timeline",
            "members":members.map(|(n, _, _)| json!({"kind":"feature","value":feature_id(n)}))}}],
        "features":members.map(|(n, component, kind)| json!({"id":feature_id(n),
            "component":component,"definition":{"operation":{"kind":kind,"value":{}}}})),
    });
    let plan = super::Plan::new(&design).unwrap();
    assert_eq!(
        plan.after_possible_body,
        BTreeSet::from([feature_id(4), feature_id(5)])
    );
    for (n, first) in [(3, true), (4, false), (5, false)] {
        let normalized =
            super::ops::first_body_output(&output(unread_join()), &feature_id(n), &plan);
        assert_eq!(normalized["boolean"]["kind"] == "new_body", first, "{n}");
    }
}

#[test]
fn a_first_join_revolve_becomes_a_new_body() {
    let mut op = revolve(
        1,
        json!({"kind":"between","start":{"kind":"at_origin"},"end":{"kind":"amount","value":lit(json!(1.0))}}),
    );
    op["value"]["output"] = output(unread_join());
    let mut ir = design_only(
        vec![
            feature(1, "Sketch", json!({"kind":"sketch","value":sketch_id(1)})),
            feature(2, "Revolve", op),
        ],
        vec![square_sketch(1, 1)],
        None,
    );
    let written = project(&mut ir, &mut Report::default()).unwrap();
    assert_eq!(written.unprojected, 0);
    assert_eq!(
        operation(rows(&ir).last().unwrap())["value"]["op"],
        "new_body"
    );
}

#[test]
fn a_complete_sketch_outside_history_is_carried_once_before_its_first_consumer() {
    let (sketch, entities) = square_sketch(1, 1);
    let ir = design_only(
        vec![
            feature(1, "First", extrude(1, Some(blind(2.0)), new_body())),
            feature(2, "Second", extrude(1, Some(blind(3.0)), new_body())),
        ],
        vec![(sketch, entities)],
        None,
    );
    let mut design = serde_json::to_value(&ir.design).unwrap();
    design["sketches"][0]["owner"] = json!(feature_id(99));
    let (projected, _) = super::project_design(&ir, &design, &mut Report::default()).unwrap();
    let features = projected["features"].as_array().unwrap();
    assert_eq!(features.len(), 3);
    assert_eq!(operation(&features[0])["kind"], "sketch");
    assert_eq!(operation(&features[1])["kind"], "extrude");
    assert_eq!(operation(&features[2])["kind"], "extrude");
    assert_eq!(features[1]["dependencies"][0], features[0]["id"]);
}

#[test]
fn an_unresolved_outside_history_sketch_stays_refused_without_exposing_its_id() {
    let (sketch, entities) = square_sketch(1, 1);
    let ir = design_only(
        vec![feature(
            1,
            "First",
            extrude(1, Some(blind(2.0)), new_body()),
        )],
        vec![(sketch, entities)],
        None,
    );
    let mut design = serde_json::to_value(&ir.design).unwrap();
    design["sketches"][0]["owner"] = json!(feature_id(99));
    design["sketches"][0]["plane"] = json!({"kind":"unresolved"});
    let mut report = Report::default();
    let (projected, _) = super::project_design(&ir, &design, &mut report).unwrap();
    assert_eq!(operation(&projected["features"][0])["kind"], "native");
    assert!(report
        .losses()
        .iter()
        .any(|l| l.detail.contains("not supported yet")));
    assert!(report
        .losses()
        .iter()
        .all(|l| !l.detail.contains(&sketch_id(1))));
}

#[test]
fn encoded_profile_picks_project_to_the_canonical_sketch_identity() {
    let (mut sketch, mut entities) = square_sketch(1, 1);
    let canonical = "f3d:model:sketch#f3d%3ASynthetic/path@7";
    sketch["id"] = json!(canonical);
    for entity in &mut entities {
        entity["sketch"] = json!(canonical);
    }
    let mut op = extrude(1, Some(blind(2.0)), new_body());
    op["value"]["profile"]["picks"]["value"][0]["target"]["value"] =
        json!("f3d:model:sketch#f3d:Synthetic/path@7");
    let ir = design_only(
        vec![feature(1, "First", op)],
        vec![(sketch, entities)],
        None,
    );
    let design = serde_json::to_value(&ir.design).unwrap();
    let (projected, _) = super::project_design(&ir, &design, &mut Report::default()).unwrap();
    assert_eq!(operation(&projected["features"][1])["kind"], "extrude");
    assert_eq!(projected["sketches"][0]["id"], canonical);
}

#[test]
fn encoded_cross_component_profiles_order_the_builder_before_the_consumer() {
    let ir = two_scopes(
        vec![
            feature(1, "Block", extrude(2, Some(blind(5.0)), new_body())),
            feature(2, "Layout", extrude(2, Some(blind(1.0)), new_body())),
        ],
        vec![square_sketch(2, 2)],
        &[2],
    );
    let mut design = serde_json::to_value(&ir.design).unwrap();
    for feature in design["features"].as_array_mut().unwrap() {
        feature["definition"]["operation"]["value"]["profile"]["picks"]["value"][0]["target"]
            ["value"] = json!(sketch_id(2).replace(':', "%3A"));
    }
    let (projected, written) = super::project_design(&ir, &design, &mut Report::default()).unwrap();
    assert_eq!(written.unprojected, 0);
    assert_eq!(projected["features"][0]["name"], "Sketch 2");
    assert_eq!(projected["features"][1]["name"], "Layout");
    assert_eq!(projected["features"][2]["name"], "Block");
    assert_eq!(owner(&projected["features"][0]), Some(OTHER_SCOPE));
    assert_eq!(owner(&projected["features"][2]), Some(SCOPE));
}

#[test]
fn entity_references_both_ways_do_not_decline_components_with_no_stated_sketch_cycle() {
    let ir = two_scopes(
        vec![
            feature(1, "Block", extrude(1, Some(blind(5.0)), new_body())),
            feature(2, "Other", extrude(2, Some(blind(1.0)), new_body())),
        ],
        vec![square_sketch(1, 1), square_sketch(2, 2)],
        &[2],
    );
    let mut design = serde_json::to_value(&ir.design).unwrap();
    for (position, other) in [(0, 2), (1, 1)] {
        design["features"][position]["definition"]["operation"]["value"]["source_settings"] =
            json!({"reference": format!("test:design:sketch-entity#{other}0")});
    }
    assert!(super::project_design(&ir, &design, &mut Report::default()).is_some());
}

fn native_region_selection(sketch: u32) -> Value {
    let outer: Vec<Value> = (0..4)
        .map(|k| {
            json!({
                "entity":format!("test:design:sketch-entity#{sketch}{k}"),"reversed":false
            })
        })
        .collect();
    json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[{
        "target":{"kind":"native","value":{"codec":"synthetic","value":{"kind":"bytes","value":[0,1]}}},
        "resolved":[{"kind":"sketch_region","value":{"sketch":sketch_id(sketch),
            "region":{"outer":outer,"holes":[]}}}]}]}})
}

#[test]
fn a_native_region_profile_uses_its_explicit_earlier_sketch_boundary() {
    let ir = design_only(
        vec![
            feature(1, "Layout", json!({"kind":"sketch","value":sketch_id(1)})),
            feature(2, "Sweep", extrude(1, Some(blind(2.0)), new_body())),
        ],
        vec![square_sketch(1, 1)],
        None,
    );
    let mut design = serde_json::to_value(&ir.design).unwrap();
    design["features"][1]["definition"]["operation"]["value"]["profile"] =
        native_region_selection(1);
    let (projected, written) = super::project_design(&ir, &design, &mut Report::default()).unwrap();
    assert_eq!(written.unprojected, 0);
    let profile = &operation(&projected["features"][1])["value"]["profile"]["value"];
    assert_eq!(profile["kind"], "sketch_regions");
    assert_eq!(profile["value"]["sketch"], sketch_id(1));
    assert_eq!(profile["value"]["regions"].as_array().unwrap().len(), 1);
    let region = &profile["value"]["regions"][0];
    assert_eq!(region["kind"], "trimmed");
    assert_eq!(region["outer_boundary"].as_array().unwrap().len(), 4);
    assert_eq!(
        projected["features"][1]["dependencies"],
        json!([feature_id(1)])
    );
}

#[test]
fn ambiguous_native_regions_are_refused_without_a_whole_sketch_fallback() {
    let ir = design_only(
        vec![
            feature(1, "Layout", json!({"kind":"sketch","value":sketch_id(1)})),
            feature(
                2,
                "Other layout",
                json!({"kind":"sketch","value":sketch_id(2)}),
            ),
            feature(3, "Sweep", extrude(1, Some(blind(2.0)), new_body())),
        ],
        vec![square_sketch(1, 1), square_sketch(2, 2)],
        None,
    );
    let mut design = serde_json::to_value(&ir.design).unwrap();
    let mut selection = native_region_selection(1);
    let another = native_region_selection(2)["picks"]["value"][0]["resolved"][0].clone();
    selection["picks"]["value"][0]["resolved"]
        .as_array_mut()
        .unwrap()
        .push(another);
    design["features"][2]["definition"]["operation"]["value"]["profile"] = selection;
    let mut report = Report::default();
    let (projected, _) = super::project_design(&ir, &design, &mut report).unwrap();
    assert_eq!(operation(&projected["features"][2])["kind"], "native");
    assert!(report
        .losses()
        .iter()
        .any(|loss| loss.detail.contains("ambiguous")));
    assert!(report
        .losses()
        .iter()
        .all(|loss| !loss.detail.contains(&sketch_id(1))));
}

#[test]
fn a_native_region_cannot_borrow_a_later_sketch_or_an_unresolved_name() {
    let ir = design_only(
        vec![
            feature(1, "Sweep", extrude(2, Some(blind(2.0)), new_body())),
            feature(2, "Layout", json!({"kind":"sketch","value":sketch_id(2)})),
        ],
        vec![square_sketch(2, 2)],
        None,
    );
    let mut design = serde_json::to_value(&ir.design).unwrap();
    design["features"][0]["definition"]["operation"]["value"]["profile"] =
        native_region_selection(2);
    let mut report = Report::default();
    super::project_design(&ir, &design, &mut report).unwrap();
    assert!(report
        .losses()
        .iter()
        .any(|loss| loss.detail.contains("not available before")));
    design["features"][0]["definition"]["operation"]["value"]["profile"]["picks"]["value"][0]
        .as_object_mut()
        .unwrap()
        .remove("resolved");
    let mut report = Report::default();
    super::project_design(&ir, &design, &mut report).unwrap();
    assert!(report
        .losses()
        .iter()
        .any(|loss| loss.detail.contains("not supported yet")));
}

#[test]
fn a_native_region_can_carry_a_complete_reference_sketch() {
    let ir = design_only(
        vec![feature(
            2,
            "Sweep",
            extrude(1, Some(blind(2.0)), new_body()),
        )],
        vec![square_sketch(1, 1)],
        None,
    );
    let mut design = serde_json::to_value(&ir.design).unwrap();
    design["features"][0]["definition"]["operation"]["value"]["profile"] =
        native_region_selection(1);
    let (projected, written) = super::project_design(&ir, &design, &mut Report::default()).unwrap();
    assert_eq!(written.unprojected, 0);
    assert_eq!(projected["features"].as_array().unwrap().len(), 2);
    assert_eq!(
        projected["features"][1]["dependencies"],
        json!([projected["features"][0]["id"]])
    );
}

#[test]
fn a_native_resolution_leaves_the_sketch_profile_list_to_its_other_consumers() {
    let ir = design_only(
        vec![
            feature(1, "Layout", json!({"kind":"sketch","value":sketch_id(1)})),
            feature(2, "Ring", extrude(1, Some(blind(2.0)), new_body())),
            feature(3, "Pin", extrude(1, Some(blind(3.0)), new_body())),
        ],
        vec![square_sketch(1, 1)],
        None,
    );
    let mut design = serde_json::to_value(&ir.design).unwrap();
    let circle = |id: &str, radius: f64| {
        json!({"id":id,"sketch":sketch_id(1),"construction":false,"definition":{"kind":"free",
            "value":{"kind":"circle","value":{"center":{"u":0.0,"v":0.0},"radius":radius}}}})
    };
    design["sketch_entities"] = json!([circle("outer", 5.0), circle("inner", 2.0)]);
    let whole = super::project_design(&ir, &design, &mut Report::default())
        .unwrap()
        .0;
    assert_eq!(
        whole["sketches"][0]["profiles"].as_array().unwrap().len(),
        2
    );
    design["features"][2]["definition"]["operation"]["value"]["profile"] = json!({
        "at":{"kind":"input"},"picks":{"kind":"named","value":[{
            "target":{"kind":"native"},"resolved":[{"kind":"sketch_region",
                "value":{"sketch":sketch_id(1),
                    "region":{"outer":[{"entity":"inner"}],"holes":[]}}}]}]}});
    let (projected, written) = super::project_design(&ir, &design, &mut Report::default()).unwrap();
    assert_eq!(written.unprojected, 0);
    assert_eq!(
        projected["sketches"][0]["profiles"],
        whole["sketches"][0]["profiles"]
    );
}

#[test]
fn a_sketch_feature_naming_no_stated_sketch_says_it_cannot_be_read() {
    let ir = design_only(
        vec![feature(
            1,
            "Layout",
            json!({"kind":"sketch","value":sketch_id(1)}),
        )],
        vec![square_sketch(1, 1)],
        None,
    );
    let mut design = serde_json::to_value(&ir.design).unwrap();
    design["features"][0]["definition"]["operation"]["value"] = json!(sketch_id(9));
    let mut report = Report::default();
    super::project_design(&ir, &design, &mut report).unwrap();
    assert!(report
        .losses()
        .iter()
        .any(|loss| loss.detail.contains("reading this sketch reference")));
}

#[test]
fn a_curve_reference_back_to_a_component_does_not_decline_both_histories() {
    let mut picked = extrude(1, Some(blind(1.0)), new_body());
    picked["value"]["profile"]["picks"]["value"] = json!([{"target":{
        "kind":"sketch_entity","value":"test:design:sketch-entity#10"}}]);
    let ir = two_scopes(
        vec![
            feature(1, "Block", extrude(2, Some(blind(5.0)), new_body())),
            feature(2, "Layout", picked),
        ],
        vec![square_sketch(1, 1), square_sketch(2, 2)],
        &[2],
    );
    let design = serde_json::to_value(&ir.design).unwrap();
    assert!(super::project_design(&ir, &design, &mut Report::default()).is_some());
}

#[test]
fn an_owned_sketch_stays_with_the_history_of_its_owner() {
    let ir = design_only(
        vec![feature(
            1,
            "Block",
            extrude(1, Some(blind(2.0)), new_body()),
        )],
        vec![square_sketch(1, 1)],
        None,
    );
    let mut design = serde_json::to_value(&ir.design).unwrap();
    design["sketches"][0]["component"] = json!("test:design:product-definition#9");
    let (projected, _) = super::project_design(&ir, &design, &mut Report::default()).unwrap();
    assert_eq!(owner(&projected["features"][0]), None);
}

#[test]
fn dimension_parameter_lookup_preserves_member_qualifiers() {
    let mut root = length_parameter(1, "RootDepth", Some(3.0));
    root["scope"] = json!(SCOPE);
    let mut left = length_parameter(2, "Depth", Some(5.0));
    left["scope"] = json!("Assembly/Left");
    let mut right = length_parameter(3, "Depth", Some(9.0));
    right["scope"] = json!("Assembly/Right");
    let design = json!({"parameters": [root, left, right]});
    let resolve = |name: &str| {
        super::parameters::bound(&design, &json!({"kind": "parameter", "value": name}))
    };
    assert_eq!(resolve("RootDepth").unwrap().unwrap().value, 3.0);
    assert_eq!(resolve("Assembly/Left:Depth").unwrap().unwrap().value, 5.0);
    assert_eq!(resolve("Assembly/Right:Depth").unwrap().unwrap().value, 9.0);
    assert_eq!(resolve("Assembly/Left:Depth").unwrap().unwrap().value, 5.0);
    assert_eq!(
        resolve("Depth").unwrap_err(),
        "dimension parameter Depth is ambiguous"
    );
    assert_eq!(
        resolve("Assembly/Absent:Depth").unwrap_err(),
        "dimension parameter Assembly/Absent:Depth is missing"
    );
    // A stable identity wins even when display names collide.
    assert_eq!(
        super::parameters::bound(&design, &bound(2))
            .unwrap()
            .unwrap()
            .value,
        5.0
    );
    assert_eq!(
        super::parameters::bound(
            &design,
            &json!({"kind": "negated", "value": "Assembly/Right:Depth"})
        )
        .unwrap()
        .unwrap()
        .value,
        -9.0
    );
}

#[test]
fn a_long_design_is_borrowed_and_only_its_linked_planes_are_copied() {
    let plane = json!({"origin":xyz([0.0,0.0,20.0]),"normal":xyz([0.0,0.0,1.0]),
        "x_axis":xyz([1.0,0.0,0.0])});
    let mut features = vec![datum(
        1,
        "Source plane",
        "plane",
        construction(plane.clone()),
    )];
    let mut sketches = Vec::new();
    for n in 2..=64 {
        let mut row = super::datum::tests::principal("xy_plane");
        row["id"] = json!(feature_id(n));
        if n % 2 == 0 {
            row["definition"]["operation"]["value"]["link"] = json!({"source":{
                "at":{"kind":"input"},"picks":{"kind":"named","value":[
                    {"target":{"kind":"datum","value":{"feature":feature_id(1)}}}]}}});
        }
        features.push(row);
        sketches.push(
            json!({"id":sketch_id(n),"plane":{"kind":"placed","inputs":[{
            "role":{"subject":"whole","relation":{"kind":"coincident"}},
            "reference":{"kind":"picks","value":{"at":{"kind":"input"},
                "picks":{"kind":"named","value":[{"target":{
                    "kind":"datum","value":{"feature":feature_id(n)}}}]}}}
        }],"after":[],"resolved_in":{}}}),
        );
    }
    let members: Vec<Value> = (1..=64)
        .map(|n| json!({"kind":"feature","value":feature_id(n)}))
        .collect();
    let design = json!({"scopes":[{"definition":"part","roots":["root"]}],
        "containers":[{"kind":"ordered","value":{"id":"root","kind":"timeline","members":members}}],
        "features":features,"sketches":sketches});
    let plan = super::Plan::new(&design).unwrap();
    assert!(std::ptr::eq(plan.design, &design));
    for (index, row) in design["features"].as_array().unwrap().iter().enumerate() {
        assert!(std::ptr::eq(
            plan.features[&feature_id(index as u32 + 1)],
            row
        ));
    }
    let linked = plan.linked_planes();
    assert_eq!(linked.len(), 32);
    // The same sketches as a whole copy of the design that states each linked plane.
    let mut whole = design.clone();
    for n in (2..=64).step_by(2) {
        whole["features"][n - 1]["definition"]["operation"]["value"]["element"]["value"]
            ["resolved"] = plane.clone();
    }
    let expected = super::sketch::Sketches::new(&whole);
    let actual = super::sketch::Sketches::with_linked_planes(&design, &linked);
    for n in 2..=64 {
        let built = actual.build(&sketch_id(n)).unwrap();
        assert_eq!(built, expected.build(&sketch_id(n)).unwrap());
        assert_eq!(
            built.0["placement"]["frame"]["origin"],
            xyz([0.0, 0.0, if n % 2 == 0 { 20.0 } else { 0.0 }])
        );
    }
}

/// A cylinder or cone feature that states no sweep angle.
fn turned_primitive(n: u32, label: &str) -> Value {
    let radius = |v: f64| json!({"kind":"radius","value":lit(json!(v))});
    let mut shape = json!({"kind":label,"value":{"height":lit(json!(8.0))}});
    if label == "cylinder" {
        shape["value"]["radius"] = radius(3.0);
    } else {
        shape["value"]["radii"] = json!([radius(3.0), radius(1.0)]);
    }
    feature(
        n,
        label,
        json!({"kind":"primitive","value":{"shape":shape,"output":output(new_body()),
            "native_options":{},"source_settings":{}}}),
    )
}

#[test]
fn a_primitive_without_a_sweep_angle_does_not_stop_the_history() {
    for label in ["cylinder", "cone"] {
        let features = vec![
            turned_primitive(1, label),
            feature(2, "Block", extrude(1, Some(blind(7.0)), new_body())),
        ];
        let mut ir = design_only(features, vec![square_sketch(1, 2)], None);
        let mut report = Report::default();
        let written = project(&mut ir, &mut report).unwrap();
        assert_eq!(written.unprojected, 0, "{:?}", report.losses());
        let rows = rows(&ir);
        assert_eq!(operation(&rows[0])["kind"], "primitive");
        assert_eq!(
            operation(&rows[0])["value"]["solid"]["angle"],
            std::f64::consts::TAU
        );
        assert_eq!(operation(rows.last().unwrap())["kind"], "extrude");
    }
}

#[test]
fn design_history_body_free_items_keep_the_timeline() {
    for source in ["f3d:Canvas", "f3d:CoordinateSystem", "f3d:Unknown"] {
        for position in 0..=2 {
            let mut features = vec![
                feature(1, "Sketch", json!({"kind":"sketch","value":sketch_id(1)})),
                feature(2, "Block", extrude(1, Some(blind(10.0)), new_body())),
            ];
            features.insert(position, feature(3, "Reference", native(source)));
            let ir = design_only(features, vec![square_sketch(1, 1)], None);
            let mut report = Report::default();
            let (rows, summary) = super::project(&ir, &mut report).unwrap();
            assert_eq!(summary.unprojected, usize::from(source == "f3d:Unknown"));
            let reference = rows["features"]
                .as_array()
                .unwrap()
                .iter()
                .find(|row| row["id"] == feature_id(3))
                .unwrap();
            assert_eq!(
                reference["definition"]["value"]["kind"],
                match source {
                    "f3d:Canvas" => "reference_image",
                    "f3d:CoordinateSystem" => "tree_node",
                    _ => "native",
                }
            );
        }
    }
}

#[test]
fn design_history_coordinate_reference_requires_resolved_geometry() {
    for resolved in [false, true] {
        let (mut sketch, entities) = square_sketch(1, 2);
        sketch["plane"]["inputs"] = json!([{"role":{"subject":"whole","relation":{"kind":"coincident"}},"reference":{"kind":"picks","value":{"at":{"kind":"input"},"picks":{"kind":"named","value":[{"target":{"kind":"datum","value":{"feature":feature_id(1)}}}]}}}}]);
        if !resolved {
            sketch["plane"].as_object_mut().unwrap().remove("resolved");
        }
        let ir = design_only(
            vec![
                feature(1, "Frame", native("f3d:CoordinateSystem")),
                feature(2, "Sketch", json!({"kind":"sketch","value":sketch_id(1)})),
            ],
            vec![(sketch, entities)],
            None,
        );
        let mut report = Report::default();
        let (_, summary) = super::project(&ir, &mut report).unwrap();
        assert_eq!(summary.unprojected, usize::from(!resolved), "{report:?}");
        if !resolved {
            assert!(report
                .losses()
                .iter()
                .any(|loss| loss.detail.contains(&feature_id(1))));
        }
    }
}

#[test]
fn design_history_body_free_markers_are_explicit() {
    let mut operation = native("f3d:RenamedImage");
    operation["value"]["marker"] = json!("reference_image");
    assert_eq!(
        super::ops::body_free_marker(&operation),
        Some("reference_image")
    );
    operation["value"]["marker"] = json!("unknown");
    assert_eq!(super::ops::body_free_marker(&operation), None);
}

#[test]
fn design_history_coordinate_axis_reference_is_named_unless_resolved() {
    let frame = feature(1, "Frame", native("f3d:CoordinateSystem"));
    let features = [(feature_id(1), &frame)].into_iter().collect();
    let mut axis = json!({"inputs":[{"kind":"datum","value":{"feature":feature_id(1)}}],
        "after":[],"resolved_in":{}});
    assert!(super::unresolved_body_free_reference(&axis, &features)
        .unwrap()
        .contains(&feature_id(1)));
    axis["resolved"] = json!({"origin":{"x":0.,"y":0.,"z":0.},"direction":{"x":0.,"y":0.,"z":1.}});
    assert!(super::unresolved_body_free_reference(&axis, &features).is_none());
}

fn native_name() -> Value {
    json!({"codec": "synthetic", "value": {"kind": "text", "value": "7"}})
}

/// A pick of an unnamed part of sketch `n`, with cached geometry as a source may add it.
fn part_of_sketch(n: u32) -> Value {
    json!({"target": {"kind": "native", "value": {
            "within": {"kind": "sketch", "value": sketch_id(n)}}},
        "native": native_name(),
        "witness": {"point": {"x": 1.0, "y": 1.0, "z": 0.0}, "curves": []}})
}

fn picked(picks: Vec<Value>) -> Value {
    json!({"at": {"kind": "input"}, "picks": {"kind": "named", "value": picks}})
}

/// Projects one feature with `sketches`, and returns how many features were not projected
/// and the refusal.
fn one_feature(operation: Value, sketches: Vec<(Value, Vec<Value>)>) -> (CadIr, usize, String) {
    let mut ir = design_only(vec![feature(1, "Feature", operation)], sketches, None);
    let mut report = Report::default();
    let written = project(&mut ir, &mut report).unwrap();
    let refusal = report
        .losses()
        .iter()
        .find(|loss| loss.code.as_deref() == Some(CODE_FEATURE))
        .map_or_else(String::new, |loss| loss.detail.clone());
    (ir, written.unprojected, refusal)
}

#[test]
fn a_part_of_a_sketch_with_one_region_is_that_region() {
    let mut operation = extrude(1, Some(blind(5.0)), new_body());
    operation["value"]["profile"] = picked(vec![part_of_sketch(1)]);
    let (ir, unprojected, refusal) = one_feature(operation, vec![square_sketch(1, 1)]);
    assert_eq!(unprojected, 0, "{refusal}");
    assert_eq!(
        rows(&ir),
        rows(&{
            let mut whole = block(Some(blind(5.0)));
            let mut wire = crate::ir_wire::to_value(&whole).unwrap();
            wire["design"]["features"][0]["name"] = json!("Feature");
            whole = crate::ir_wire::from_value(wire).unwrap();
            project(&mut whole, &mut Report::default()).unwrap();
            whole
        })
    );
}

#[test]
fn a_part_of_a_sketch_that_may_hold_two_regions_waits_for_a_body_check() {
    let line = |k: u32, a: [f64; 2], b: [f64; 2]| {
        json!({"id": format!("test:design:sketch-entity#9{k}"), "sketch": sketch_id(1),
            "definition": {"kind": "free", "value": {"kind": "line", "value": {
                "start": {"u": a[0], "v": a[1]}, "end": {"u": b[0], "v": b[1]}}}},
            "roles": [], "native_options": {}, "source_settings": {}})
    };
    let mut operation = extrude(1, Some(blind(5.0)), new_body());
    operation["value"]["profile"] = picked(vec![part_of_sketch(1)]);
    let (sketch, mut entities) = square_sketch(1, 1);
    entities.push(line(0, [0.0, 0.0], [10.0, 10.0]));
    let (ir, unprojected, refusal) = one_feature(operation.clone(), vec![(sketch, entities)]);
    assert_eq!(unprojected, 0, "{refusal}");
    // No region is chosen here: the mapper keeps the step only if a measured replay matches.
    let (rows, _) = super::project(&ir, &mut Report::default()).unwrap();
    let written = rows.to_string();
    assert!(written.contains("\"needs_body_check\":true"), "{written}");

    // Two sketches leave the profile's own sketch open.
    operation["value"]["profile"] = picked(vec![part_of_sketch(1), part_of_sketch(2)]);
    let (_, unprojected, refusal) =
        one_feature(operation, vec![square_sketch(1, 1), square_sketch(2, 1)]);
    assert_eq!(unprojected, 1);
    assert!(refusal.contains("several sketches"), "{refusal}");
}

/// A revolve of sketch 1 about the Y axis whose axis names the curves of `picks`.
fn revolve_about(picks: Vec<Value>) -> Value {
    let mut operation = revolve(1, blind(1.0));
    operation["value"]["axis"]["inputs"] = json!([{
        "role": {"subject": "whole", "relation": {"kind": "coincident"}},
        "reference": {"kind": "picks", "value": picked(picks)}}]);
    operation
}

/// Side `k` of square sketch `n`, picked with the source's name for it.
fn side(n: u32, k: u32) -> Value {
    json!({"target": {"kind": "sketch_entity",
            "value": format!("test:design:sketch-entity#{n}{k}")},
        "native": native_name()})
}

#[test]
fn a_named_axis_curve_on_the_stated_axis_is_kept() {
    // Side 3 of the square runs along the Y axis, in the profile sketch and in a second one.
    for sketch in [1, 2] {
        let (ir, unprojected, refusal) = one_feature(
            revolve_about(vec![side(sketch, 3)]),
            vec![square_sketch(1, 1), square_sketch(2, 1)],
        );
        assert_eq!(unprojected, 0, "{refusal}");
        let projected = json!(rows(&ir)).to_string();
        assert!(
            projected.contains(&format!("\"sketch\":\"{}\"", sketch_id(sketch))),
            "{projected}"
        );
        assert!(projected.contains("sketch_curves"), "{projected}");
    }
}

#[test]
fn an_unproven_axis_reference_is_refused_with_its_own_reason() {
    let sketches = || vec![square_sketch(1, 1), square_sketch(2, 1)];
    let mut restricted = side(1, 3);
    restricted["context"] = json!({"kind": "definition", "value": {"definition": SCOPE}});
    for (picks, reason) in [
        (vec![side(1, 1)], "does not lie on the axis"),
        (vec![side(1, 3), side(2, 3)], "several sketches"),
        (vec![restricted], "another component"),
    ] {
        let (_, unprojected, refusal) = one_feature(revolve_about(picks), sketches());
        assert_eq!(unprojected, 1);
        assert!(refusal.contains(reason), "{reason}: {refusal}");
    }
}

#[test]
fn open_cut_sides_reach_the_projected_row() {
    for side in ["left", "right"] {
        let (sketch, mut entities) = square_sketch(1, 1);
        entities.truncate(2);
        let mut cut_op = extrude(1, Some(blind(3.0)), cut());
        cut_op["value"]["native_options"]["solidedge:open-profile-side"] =
            json!({"kind":"text","value":{"kind":"literal","value":side}});
        let mut ir = design_only(
            vec![feature(1, "Cut", cut_op)],
            vec![(sketch, entities)],
            None,
        );
        let mut report = Report::default();
        project(&mut ir, &mut report).unwrap();
        let cut_row = rows(&ir)
            .into_iter()
            .find(|r| operation(r)["value"]["open_side"] == side)
            .unwrap();
        assert_eq!(operation(&cut_row)["value"]["op"], "cut");
    }
}
#[test]
fn open_join_sides_reach_the_projected_row() {
    for side in ["left", "right"] {
        let (sketch, mut entities) = square_sketch(1, 1);
        entities.truncate(2);
        let mut join_op = extrude(
            1,
            Some(blind(3.0)),
            json!({"kind":"apply","op":{"kind":"join"}}),
        );
        join_op["value"]["native_options"]["solidedge:open-profile-side"] =
            json!({"kind":"text","value":{"kind":"literal","value":side}});
        let mut ir = design_only(
            vec![feature(1, "Join", join_op)],
            vec![(sketch, entities)],
            None,
        );
        let mut report = Report::default();
        project(&mut ir, &mut report).unwrap();
        let join_row = rows(&ir)
            .into_iter()
            .find(|r| operation(r)["value"]["open_side"] == side)
            .unwrap();
        assert_eq!(operation(&join_row)["value"]["op"], "join");
    }
}

#[test]
fn solidworks_imported_uses_ordinal_state_or_safe_final_body() {
    let imported = || feature(1, "Imported", native("sldprt:Imported"));
    for ir in [
        design_only(vec![imported()], vec![], None),
        with_final_cube(design_only(vec![imported()], vec![], None)),
    ] {
        let design = serde_json::to_value(&ir.design).unwrap();
        let mut plan = super::Plan::new(&design).unwrap();
        super::imported::prepare(&mut plan, &ir, &super::states::StateIndex::new(&ir));
        assert_eq!(
            plan.imported[&feature_id(1)].as_ref().unwrap()["kind"],
            "base_feature"
        );
    }
}

/// The reader states some imports as a stored solid that names no body.
#[test]
fn solidworks_unbound_import_takes_the_final_body_unless_it_is_off() {
    let stored = json!({"kind":"stored","value":{
        "tessellations":[], "origin":{"kind":"imported"},
        "native_options":{}, "source_settings":{}}});
    let mut ir = design_only(vec![feature(1, "Imported", stored)], vec![], None);
    let id = "sldprt:design:feature#1".to_owned();
    let renamed = serde_json::to_string(&ir.design)
        .unwrap()
        .replace(&format!("\"{}\"", feature_id(1)), &format!("\"{id}\""));
    let mut design: Value = serde_json::from_str(&renamed).unwrap();
    ir.design = serde_json::from_value(design.clone()).unwrap();
    let mut plan = super::Plan::new(&design).unwrap();
    super::imported::prepare(&mut plan, &ir, &super::states::StateIndex::new(&ir));
    assert_eq!(plan.imported[&id].as_ref().unwrap()["kind"], "base_feature");
    design["features"][0]["suppressed"] = json!({"kind":"literal","value":true});
    let mut plan = super::Plan::new(&design).unwrap();
    super::imported::prepare(&mut plan, &ir, &super::states::StateIndex::new(&ir));
    assert!(plan.imported.is_empty());
}

#[test]
fn solidworks_imported_refuses_a_changed_final_body() {
    let ir = design_only(
        vec![
            feature(1, "Imported", native("sldprt:Imported")),
            feature(2, "Cut", extrude(1, Some(blind(2.0)), cut())),
        ],
        vec![],
        None,
    );
    let design = serde_json::to_value(&ir.design).unwrap();
    let mut plan = super::Plan::new(&design).unwrap();
    super::imported::prepare(&mut plan, &ir, &super::states::StateIndex::new(&ir));
    let reason = plan.imported[&feature_id(1)].as_ref().unwrap_err();
    assert!(reason.contains("no feature body payload or unique body state"));
    assert!(!reason.contains("states only its own kind"));
}

#[test]
fn solidworks_imported_payload_uses_existing_stored_solid_projection() {
    let mut ir = design_only(vec![], vec![], None);
    let body = ir.geometry.bodies.first().unwrap().id.as_str().to_owned();
    ir = design_only(
        vec![feature(
            1,
            "Imported",
            json!({"kind":"stored","value":{
                "bodies":[body], "tessellations":[], "origin":{"kind":"imported"},
                "native_options":{}, "source_settings":{}
            }}),
        )],
        vec![],
        None,
    );
    assert!(project(&mut ir, &mut Report::default()).is_some());
}

#[test]
fn solidworks_imported_final_body_survives_later_independent_body() {
    use cadmpeg_ir::design::names::{GenerationRole, NameEntry, NameKind, TopoName};
    use cadmpeg_ir::design::refs::EntityRef;
    let mut ir = design_only(
        vec![
            feature(1, "Imported", native("sldprt:Imported")),
            feature(2, "Separate", extrude(1, Some(blind(2.0)), new_body())),
        ],
        vec![],
        None,
    );
    let mut second = ir.geometry.bodies.first().unwrap().clone();
    second.id = "test:model:body#second".try_into().unwrap();
    let mut entries = ir.design.names.entries().clone();
    entries.insert(
        EntityRef::Body(second.id.clone()),
        NameEntry {
            name: Some(TopoName::Generated {
                kind: NameKind::Body,
                feature: feature_id(2).try_into().unwrap(),
                role: Some(GenerationRole::Body),
                generator: None,
                index: None,
            }),
            native: None,
        },
    );
    ir.design.names = entries.into();
    ir.geometry.bodies.push(second);
    let design = serde_json::to_value(&ir.design).unwrap();
    let mut plan = super::Plan::new(&design).unwrap();
    super::imported::prepare(&mut plan, &ir, &super::states::StateIndex::new(&ir));
    let row = plan.imported[&feature_id(1)].as_ref().unwrap();
    assert_eq!(
        row["value"]["bodies"]["value"]["bodies"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        row.pointer("/value/bodies/value/native").unwrap(),
        "final_count_and_creator_attribution"
    );
}

/// A generated body name proves survival without needing names for all later
/// independent extrusions. A fillet's edge pick still prevents that fallback.
#[test]
fn solidworks_imported_identity_proof_checks_later_edge_picks() {
    use cadmpeg_ir::design::names::{GenerationRole, NameEntry, NameKind, TopoName};
    use cadmpeg_ir::design::refs::EntityRef;
    let mut ir = design_only(
        vec![
            feature(1, "Imported", native("sldprt:Imported")),
            feature(2, "Separate", extrude(1, Some(blind(2.0)), new_body())),
        ],
        vec![],
        None,
    );
    let mut separate = ir.geometry.bodies.first().unwrap().clone();
    separate.id = "test:model:body#separate".try_into().unwrap();
    ir.geometry.bodies.push(separate);
    let body = ir.geometry.bodies.first().unwrap().id.clone();
    let mut entries = ir.design.names.entries().clone();
    entries.insert(
        EntityRef::Body(body),
        NameEntry {
            name: Some(TopoName::Generated {
                kind: NameKind::Body,
                feature: feature_id(1).try_into().unwrap(),
                role: Some(GenerationRole::Body),
                generator: None,
                index: None,
            }),
            native: None,
        },
    );
    ir.design.names = entries.into();
    let design = serde_json::to_value(&ir.design).unwrap();
    let mut plan = super::Plan::new(&design).unwrap();
    let states = super::states::StateIndex::new(&ir);
    super::imported::prepare(&mut plan, &ir, &states);
    assert_eq!(
        plan.imported[&feature_id(1)]
            .as_ref()
            .unwrap()
            .pointer("/value/bodies/value/native")
            .unwrap(),
        "surviving_body_identity"
    );
    let mut changed = design.clone();
    changed["features"][1]["definition"]["operation"] = json!({"kind":"fillet","value":{
        "groups":[{"edges":{"at":{"kind":"input"},"picks":{"kind":"named","value":[{
            "target":{"kind":"entity","value":{"kind":"generated","value":{
                "kind":"edge","feature":feature_id(1)}}}
        }]}},"radius":{"kind":"constant","radius":lit(json!(1.0))}}]}});
    let mut plan = super::Plan::new(&changed).unwrap();
    super::imported::prepare(&mut plan, &ir, &states);
    assert!(plan.imported[&feature_id(1)].is_err());

    // Even a new-body operation cannot borrow an edge from the imported body.
    let edge = ir.geometry.edges.first().unwrap().id.as_str();
    let mut picked = design;
    picked["features"][1]["definition"]["operation"]["value"]["reference"] =
        json!({"kind":"edge","value":edge});
    let mut plan = super::Plan::new(&picked).unwrap();
    super::imported::prepare(&mut plan, &ir, &states);
    assert!(plan.imported[&feature_id(1)]
        .as_ref()
        .unwrap_err()
        .contains("targets or picks"));
}

/// One historical output must not hide a second, unchanged output of the import.
#[test]
fn solidworks_imported_accounts_for_complete_mixed_output() {
    for mixed in [false, true] {
        let mut ir = design_only(
            vec![
                feature(1, "Imported", native("sldprt:Imported")),
                feature(2, "Later", native("test:changed")),
            ],
            vec![],
            None,
        );
        let original = serde_json::to_value(&ir.geometry).unwrap();
        let mut captured = original.clone();
        if mixed {
            // A second independent synthetic cube with distinct topology identities.
            let ids: Vec<String> = original
                .as_object()
                .unwrap()
                .values()
                .filter_map(Value::as_array)
                .flatten()
                .filter_map(|r| r["id"].as_str().map(str::to_owned))
                .collect();
            fn rename(v: &mut Value, ids: &[String]) {
                match v {
                    Value::String(s) if ids.contains(s) => s.push_str("-second"),
                    Value::Array(a) => a.iter_mut().for_each(|v| rename(v, ids)),
                    Value::Object(o) => o.values_mut().for_each(|v| rename(v, ids)),
                    _ => {}
                }
            }
            let mut second = original.clone();
            rename(&mut second, &ids);
            for (key, rows) in second.as_object().unwrap() {
                if let Some(rows) = rows.as_array() {
                    captured[key].as_array_mut().unwrap().extend(rows.clone());
                }
            }
        }
        let mut wire = crate::ir_wire::to_value(&ir).unwrap();
        wire["geometry"] = captured.clone();
        // Only the first body's face inventory changes in the final state.
        wire["geometry"]["faces"].as_array_mut().unwrap().remove(0);
        wire["design"]["evaluations"] = json!([{
            "id":"test:design:evaluation#import", "scope":SCOPE, "status":"current",
            "of":{"kind":"state","value":{"kind":"after","value":{"kind":"feature","value":feature_id(1)}}},
            "content":{"base":{"kind":"empty"},"delta":{"records":captured,
                "removed":[],"names":[],"owners":{},"members":{},"instance_bodies":[],"poses":[]}}
        }]);
        ir = crate::ir_wire::from_value(wire).unwrap();
        let states = super::states::StateIndex::new(&ir);
        assert_eq!(states.made_by(&feature_id(1)).len(), 1);
        let design = serde_json::to_value(&ir.design).unwrap();
        let mut plan = super::Plan::new(&design).unwrap();
        super::imported::prepare(&mut plan, &ir, &states);
        let result = &plan.imported[&feature_id(1)];
        if mixed {
            assert!(result
                .as_ref()
                .unwrap_err()
                .contains("mixed historical and unchanged"));
        } else {
            assert_eq!(result.as_ref().unwrap()["kind"], "base_feature");
            let (rows, _) = super::project(&ir, &mut Report::default()).unwrap();
            assert_eq!(
                rows["features"][0]["definition"]["value"]["kind"],
                "base_feature"
            );
        }
    }
}

#[test]
fn named_source_boundary_refuses_only_the_middle_feature() {
    let ir = design_only(
        vec![
            feature(1, "First", extrude(1, Some(blind(2.0)), new_body())),
            feature(2, "Middle", extrude(2, Some(blind(3.0)), new_body())),
            feature(3, "Last", extrude(3, Some(blind(4.0)), new_body())),
        ],
        vec![
            square_sketch(1, 1),
            square_sketch(2, 2),
            square_sketch(3, 3),
        ],
        None,
    );
    let mut report = Report::default();
    report.push_coded(
        crate::Severity::Degraded,
        "history",
        "onshape/history.evaluation-boundary-partial",
        "no proven input state; subject: Middle",
    );
    let (model, _) = super::project(&ir, &mut report).unwrap();
    let features = model["features"].as_array().unwrap();
    let operation = |id: String| {
        features
            .iter()
            .find(|row| row["id"] == id)
            .unwrap()
            .pointer("/definition/value/kind")
            .unwrap()
            .as_str()
            .unwrap()
    };
    assert_eq!(operation(feature_id(1)), "extrude");
    assert_eq!(operation(feature_id(2)), "native");
}

#[test]
fn unscoped_source_boundary_keeps_editable_history() {
    let ir = block(Some(blind(2.0)));
    let mut report = Report::default();
    report.push_coded(
        crate::Severity::Degraded,
        "history",
        "onshape/history.evaluation-boundary-partial",
        "some historical states have no rollback evidence",
    );
    let (_, projected) = super::project(&ir, &mut report).unwrap();
    assert_eq!(projected.unprojected, 0);
    assert!(projected.features > 0);
}

#[test]
fn source_boundary_prefers_identity_and_declines_ambiguous_display_names() {
    let ir = design_only(
        vec![
            feature(1, "Shared", extrude(1, Some(blind(2.0)), new_body())),
            feature(2, "Shared", extrude(2, Some(blind(3.0)), new_body())),
        ],
        vec![square_sketch(1, 1), square_sketch(2, 2)],
        None,
    );
    for (subject, refused) in [(feature_id(2), true), ("Shared".to_owned(), false)] {
        let mut report = Report::default();
        report.push_coded(
            crate::Severity::Degraded,
            "history",
            "onshape/history.evaluation-boundary-partial",
            format!("no proven input state; subject: {subject}"),
        );
        let (model, projected) = super::project(&ir, &mut report).unwrap();
        assert_eq!(projected.unprojected, usize::from(refused));
        let features = model["features"].as_array().unwrap();
        for (id, expected) in [
            (feature_id(1), "extrude"),
            (feature_id(2), if refused { "native" } else { "extrude" }),
        ] {
            let row = features.iter().find(|row| row["id"] == id).unwrap();
            assert_eq!(row["definition"]["value"]["kind"], expected);
        }
    }
}

/// A scope variable carries its feature's id. Its position is its row in the variable table, so
/// the history position alone does not find it.
#[test]
fn a_scope_variable_is_found_by_the_id_of_its_feature() {
    let mut parameter = length_parameter(2, "Depth", Some(7.5));
    parameter["position"] = json!(9);
    parameter["definition"] = json!({"kind":"expression","value":{"kind":"neutral",
        "value":{"text":"7.5[mm]","refs":[],"measures":[]}}});
    let mut ir = design_with_parameters(
        vec![feature(2, "Assignment", native("onshape:assignVariable"))],
        vec![],
        None,
        vec![parameter],
    );
    let projected = project(&mut ir, &mut Report::default()).unwrap();
    assert_eq!(projected.unprojected, 0);
    assert_eq!(operation(&rows(&ir)[0])["kind"], "tree_node");
}

/// The first assignment has no variable. The second one's stands in the variable table at the
/// first one's place in the history.
#[test]
fn an_assignment_without_a_variable_does_not_take_that_of_another() {
    let mut parameter = length_parameter(2, "Depth", Some(7.5));
    parameter["position"] = json!(0);
    parameter["definition"] = json!({"kind":"expression","value":{"kind":"neutral",
        "value":{"text":"7.5[mm]","refs":[],"measures":[]}}});
    let mut ir = design_with_parameters(
        vec![
            feature(1, "Unread", native("onshape:assignVariable")),
            feature(2, "Assignment", native("onshape:assignVariable")),
        ],
        vec![],
        None,
        vec![parameter],
    );
    let mut report = Report::default();
    let projected = project(&mut ir, &mut report).unwrap();
    assert!(projected.unprojected > 0);
    let first = &rows(&ir)[0];
    assert_eq!(operation(first)["kind"], "native");
    assert!(first.to_string().contains("no decoded design parameter"));
}

#[test]
fn a_step_the_reader_left_out_ends_the_history_where_its_place_is_in_doubt() {
    let ir = design_only(
        vec![
            feature(1, "Block", extrude(1, Some(blind(2.0)), new_body())),
            feature(2, "Boss", extrude(2, Some(blind(3.0)), new_body())),
        ],
        vec![square_sketch(1, 1), square_sketch(2, 2)],
        None,
    );
    let second = feature_id(2);
    let (_, key) = second.rsplit_once('#').unwrap();
    for (detail, kinds) in [
        (
            // Two records state this step differently: it alone is in doubt.
            format!("a feature repeats an earlier feature id with different content; omitted the feature; subject: {key}"),
            ["extrude", "native"],
        ),
        (
            // A step without an id can stand before any other.
            "featureId is missing; omitted the feature; subject: feature #1".to_owned(),
            ["native", "extrude"],
        ),
        (
            format!("a feature repeats an earlier feature with the same id and content; kept the earlier feature; subject: {key}"),
            ["extrude", "extrude"],
        ),
    ] {
        let mut report = Report::default();
        report.push_coded(
            crate::Severity::Degraded,
            "history",
            "onshape/record.malformed",
            detail.clone(),
        );
        let (model, _) = super::project(&ir, &mut report).unwrap();
        let rows = model["features"].as_array().unwrap();
        for (id, expected) in [feature_id(1), feature_id(2)].iter().zip(kinds) {
            let row = rows.iter().find(|row| row["id"] == *id).unwrap();
            assert_eq!(row["definition"]["value"]["kind"], expected, "{detail}");
        }
    }
}

#[test]
fn onshape_variable_step_keeps_parameter_bound_design_history() {
    for reassign in [false, true] {
        let mut parameter = length_parameter(1, "Depth", Some(7.5));
        parameter["position"] = json!(0);
        parameter["definition"] = json!({"kind":"expression","value":{"kind":"neutral",
            "value":{"text":"7.5[mm]","refs":[],"measures":[]}}});
        let mut parameters = vec![parameter.clone()];
        let mut features = vec![feature(2, "Assignment", native("onshape:assignVariable"))];
        if reassign {
            parameter["id"] = json!("test:design:parameter#2");
            parameter["position"] = json!(1);
            parameters.push(parameter);
            features.push(feature(
                3,
                "Assignment again",
                native("onshape:assignVariable"),
            ));
        }
        features.push(feature(
            1,
            "Block",
            extrude(1, Some(blind_to(bound(1))), new_body()),
        ));
        let mut ir = design_with_parameters(features, vec![square_sketch(1, 1)], None, parameters);
        let mut report = Report::default();
        let projected = project(&mut ir, &mut report).unwrap();
        let rows = rows(&ir);
        if reassign {
            assert!(projected.unprojected > 0);
            assert!(serde_json::to_string(&rows)
                .unwrap()
                .contains("position-scoped variable reassignment"));
        } else {
            assert_eq!(projected.unprojected, 0);
            assert_eq!(operation(&rows[0])["kind"], "tree_node");
            assert!(serde_json::to_string(&rows).unwrap().contains("Depth"));
            let parameters = super::parameters(&ir);
            assert_eq!(parameters[0].entry.expression, "7.5 mm");
        }
    }
}

/// A sweep of sketch 2 along sketch 3 that states `boolean` and no body form.
fn sweep_without_body_form(boolean: Value) -> Value {
    let mut section = whole_sketch(2);
    section["kind"] = json!("profile");
    json!({"kind": "sweep", "value": {"section": section, "path": whole_sketch(3),
        "controls": {}, "guides": [], "limits": {}, "output": {"boolean": boolean},
        "native_options": {}, "source_settings": {}}})
}

/// A loft from sketch 2 to sketch 3 that states `boolean` and no body form.
fn loft_without_body_form(boolean: Value) -> Value {
    let section = |sketch| {
        let mut form = whole_sketch(sketch);
        form["kind"] = json!("profile");
        json!({"form": form})
    };
    json!({"kind": "loft", "value": {"sections": [section(2), section(3)], "cross": [],
        "guides": [], "shape": {}, "output": {"boolean": boolean},
        "native_options": {}, "source_settings": {}}})
}

/// The row and report of `consumer`, which follows its two sketches and, with `block`, a solid
/// block. The synthetic cube is the one saved body.
fn consumer_of_two_sketches(consumer: Value, block: bool) -> (Value, Report) {
    let active = |mut row: Value| {
        row["suppressed"] = lit(json!(false));
        row
    };
    let sketch = |n| json!({"kind": "sketch", "value": sketch_id(n)});
    let mut features = Vec::new();
    let mut sketches = vec![square_sketch(2, 3), square_sketch(3, 4)];
    if block {
        features.push(active(feature(
            1,
            "Block",
            extrude(1, Some(blind(10.0)), new_body()),
        )));
        sketches.push(square_sketch(1, 1));
    }
    features.push(active(feature(3, "Section", sketch(2))));
    features.push(active(feature(4, "Path", sketch(3))));
    features.push(active(feature(2, "Consumer", consumer)));
    let mut ir = design_only(features, sketches, None);
    let mut report = Report::default();
    project(&mut ir, &mut report).unwrap();
    let row = rows(&ir)
        .into_iter()
        .find(|row| row["name"] == "Consumer")
        .unwrap();
    (operation(&row).clone(), report)
}

#[test]
fn a_sweep_or_loft_with_no_body_form_takes_the_only_body() {
    let cases = [
        (sweep_without_body_form(unread_join()), "/value/shape/op"),
        (loft_without_body_form(unread_join()), "/value/op"),
    ];
    for (consumer, op) in cases {
        let (row, report) = consumer_of_two_sketches(consumer, true);
        assert_eq!(
            row.pointer(op).and_then(Value::as_str),
            Some("join"),
            "{report:?}"
        );
        let codes = codes(&report);
        assert!(codes.iter().any(|code| code == super::CODE_BODY_FORM));
        assert!(codes.iter().any(|code| code == super::CODE_INFERRED_TARGET));
    }
}

#[test]
fn a_sweep_or_loft_with_no_body_form_and_no_body_before_it_makes_the_first() {
    let cases = [
        (sweep_without_body_form(unread_join()), "/value/shape/op"),
        (loft_without_body_form(unread_join()), "/value/op"),
    ];
    for (consumer, op) in cases {
        let (row, report) = consumer_of_two_sketches(consumer, false);
        assert_eq!(
            row.pointer(op).and_then(Value::as_str),
            Some("new_body"),
            "{report:?}"
        );
        let codes = codes(&report);
        assert!(codes.iter().any(|code| code == super::CODE_BODY_FORM));
        assert!(!codes.iter().any(|code| code == super::CODE_INFERRED_TARGET));
    }
}

#[test]
fn a_revolve_with_an_unread_join_takes_the_only_body() {
    let mut turn = revolve(1, blind(std::f64::consts::TAU));
    turn["value"]["output"]["boolean"] = unread_join();
    let active = |mut row: Value| {
        row["suppressed"] = lit(json!(false));
        row
    };
    let mut ir = design_only(
        vec![
            active(feature(
                1,
                "Block",
                extrude(1, Some(blind(10.0)), new_body()),
            )),
            active(feature(2, "Consumer", turn)),
        ],
        vec![square_sketch(1, 1)],
        None,
    );
    let mut report = Report::default();
    project(&mut ir, &mut report).unwrap();
    let row = rows(&ir)
        .into_iter()
        .find(|row| row["name"] == "Consumer")
        .unwrap();
    assert_eq!(operation(&row)["value"]["op"], "join", "{report:?}");
    assert!(codes(&report)
        .iter()
        .any(|code| code == super::CODE_INFERRED_TARGET));
}

#[test]
fn a_sweep_or_loft_holding_a_further_sketch_is_refused() {
    let held = |sketch| json!({"kind": "ordered_selection", "value": whole_sketch(sketch)});
    for (mut consumer, refusal) in [
        (
            sweep_without_body_form(new_body()),
            "neither its section nor its path names",
        ),
        (
            loft_without_body_form(new_body()),
            "none of its sections or paths names",
        ),
    ] {
        consumer["value"]["native_options"]["creo:section"] = held(2);
        let (row, report) = consumer_of_two_sketches(consumer.clone(), true);
        assert_ne!(row["kind"], "native", "{report:?}");
        consumer["value"]["native_options"]["creo:section"] = held(1);
        let (_, report) = consumer_of_two_sketches(consumer, true);
        assert!(
            report.losses().iter().any(|l| l.detail.contains(refusal)),
            "{report:?}"
        );
    }
}

#[test]
fn a_sweep_or_loft_note_names_a_recorded_recipe() {
    for (family, mut consumer) in [
        ("sweep", sweep_without_body_form(new_body())),
        ("loft", loft_without_body_form(new_body())),
    ] {
        consumer["value"]["source_settings"] = json!({"creo:recipe":
            {"kind": "text", "value": {"kind": "literal", "value": "synthetic"}}});
        let (_, report) = consumer_of_two_sketches(consumer, true);
        let note = report
            .losses()
            .iter()
            .find(|loss| loss.code.as_deref() == Some("design-history/native-options-unread"))
            .unwrap();
        assert!(
            note.detail
                .starts_with(&format!("{family} options were not read: creo:recipe;")),
            "{}",
            note.detail
        );
    }
}

#[test]
fn a_partly_read_primitive_without_a_sweep_angle_is_named() {
    for label in ["cylinder", "cone"] {
        let mut partly_read = turned_primitive(1, label);
        partly_read["unstated"] = json!("members");
        let mut ir = design_only(vec![partly_read], vec![], None);
        let mut report = Report::default();
        let written = project(&mut ir, &mut report).unwrap();
        assert_eq!(written.unprojected, 1);
        assert!(
            report
                .losses()
                .iter()
                .any(|loss| loss.detail.contains("sweep angle is not known")),
            "{:?}",
            report.losses()
        );
    }
}

/// What a reader states for a text outline: one loop region for each face, lines and quadratic
/// splines, a hole in one of them.
#[test]
fn a_sketch_of_letter_shaped_regions_keeps_each_outline_and_its_hole() {
    let entity = |n: usize| format!("test:design:sketch-entity#{n}");
    // A ringed shape with one curved side, its hole, and a separate shape beside it.
    let squares = [(0.0, 10.0), (3.0, 4.0), (20.0, 5.0)];
    let mut entities = Vec::new();
    let mut loops = Vec::new();
    for (at, size) in squares {
        let corners = [
            [at, at % 20.0],
            [at + size, at % 20.0],
            [at + size, at % 20.0 + size],
            [at, at % 20.0 + size],
        ];
        let mut boundary = Vec::new();
        for k in 0..4 {
            let (a, b) = (corners[k], corners[(k + 1) % 4]);
            let (a, b) = (json!({"u": a[0], "v": a[1]}), json!({"u": b[0], "v": b[1]}));
            let curve = if entities.len() == 1 {
                json!({"kind": "nurbs", "value": {"degree": 2,
                    "knots": [0.0, 0.0, 0.0, 1.0, 1.0, 1.0], "periodic": false,
                    "poles": {"kind": "polynomial",
                        "points": [a, {"u": 12.0, "v": 5.0}, b]}}})
            } else {
                json!({"kind": "line", "value": {"start": a, "end": b}})
            };
            boundary.push(json!({"entity": entity(entities.len()), "reversed": false}));
            entities.push(json!({"id": entity(entities.len()), "sketch": sketch_id(1),
                "definition": {"kind": "free", "value": curve},
                "roles": [], "native_options": {}, "source_settings": {}}));
        }
        loops.push(json!({"kind": "boundary", "value": boundary}));
    }
    let (mut sketch, _) = square_sketch(1, 1);
    sketch["loops"] = json!(loops);
    let region = |outer: u32, holes: Value| {
        json!({"target": {"kind": "sketch_loop_region",
            "value": {"sketch": sketch_id(1), "outer": outer, "holes": holes}}})
    };
    let mut pad = extrude(1, Some(blind(2.0)), new_body());
    pad["value"]["profile"]["picks"]["value"] =
        json!([region(0, json!([1])), region(2, json!([]))]);
    let mut ir = design_only(
        vec![
            feature(1, "Label", json!({"kind": "sketch", "value": sketch_id(1)})),
            feature(2, "Raised", pad),
        ],
        vec![(sketch, entities)],
        None,
    );
    let mut report = Report::default();
    let written = project(&mut ir, &mut report).unwrap();
    assert_eq!(written.unprojected, 0, "{report:?}");
    let wire = crate::ir_wire::to_value(&ir).unwrap();
    assert_eq!(
        wire["model"]["sketch_entities"].as_array().unwrap().len(),
        12
    );
    let extrude = rows(&ir)[1].to_string();
    assert!(extrude.contains("sketch_regions"), "{extrude}");
    assert!(extrude.contains(r#""holes":[1]"#), "{extrude}");
    assert!(extrude.contains(r#""outer":2"#), "{extrude}");
}

/// The design an Alibre part states for a loft between two whole sketches that makes the
/// part's first solid.
#[test]
fn a_loft_between_two_whole_sketches_is_projected() {
    let (base, base_entities) = square_sketch(1, 1);
    let (mut top, top_entities) = square_sketch(2, 2);
    top["plane"] = frame([0.0, 0.0, 20.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]);
    let section = |n| {
        let mut form = whole_sketch(n);
        form["kind"] = json!("profile");
        json!({"form": form})
    };
    let mut ir = design_only(
        vec![
            feature(1, "Base", json!({"kind": "sketch", "value": sketch_id(1)})),
            feature(2, "Top", json!({"kind": "sketch", "value": sketch_id(2)})),
            feature(
                3,
                "Transition",
                json!({"kind": "loft", "value": {
                    "sections": [section(1), section(2)], "cross": [], "guides": [],
                    "shape": {}, "output": output(new_body()),
                    "native_options": {}, "source_settings": {}}}),
            ),
        ],
        vec![(base, base_entities), (top, top_entities)],
        None,
    );
    let mut report = Report::default();
    let written = project(&mut ir, &mut report).unwrap();
    assert_eq!(written.unprojected, 0, "{report:?}");
    let rows = rows(&ir);
    let loft = operation(rows.last().unwrap());
    assert_eq!(loft["kind"], "loft");
    assert_eq!(loft["value"]["op"], "new_body");
    assert_eq!(loft["value"]["solid"], true);
    assert_eq!(loft["value"]["sections"].as_array().unwrap().len(), 2);
}

/// A sweep of a whole sketch along the two lines of a 3D sketch, as an Alibre part states
/// it, with `output` as the sweep's output.
fn sweep_along_a_3d_sketch(output: Value) -> CadIr {
    let (profile, entities) = square_sketch(1, 1);
    let spatial = "test:design:spatial-sketch#1";
    let line = |n: u32| format!("test:design:spatial-sketch-entity#{n}");
    let ir = design_only(
        vec![
            feature(
                1,
                "Section",
                json!({"kind": "sketch", "value": sketch_id(1)}),
            ),
            feature(
                2,
                "Path",
                json!({"kind": "spatial_sketch", "value": spatial}),
            ),
            feature(3, "Sweep", native("test:placeholder")),
        ],
        vec![(profile, entities)],
        None,
    );
    let mut wire = crate::ir_wire::to_value(&ir).unwrap();
    let mut section = whole_sketch(1);
    section["kind"] = json!("profile");
    wire["design"]["features"][2]["definition"]["operation"] = json!({"kind": "sweep", "value": {
        "section": section,
        "path": {"at": {"kind": "input"}, "picks": {"kind": "named", "value": [
            {"target": {"kind": "spatial_sketch_entity", "value": line(1)}},
            {"target": {"kind": "spatial_sketch_entity", "value": line(2)}}]}},
        "controls": {}, "guides": [], "limits": {}, "output": output,
        "native_options": {}, "source_settings": {}}});
    wire["design"]["spatial_sketches"] = json!([{"id": spatial, "owner": feature_id(2),
        "solve": {"status": "current"}, "native_options": {}, "source_settings": {}}]);
    let entity = |n, origin: [f64; 3], direction: [f64; 3]| {
        let xyz = |v: [f64; 3]| json!({"x": v[0], "y": v[1], "z": v[2]});
        json!({"id": line(n), "sketch": spatial, "roles": [],
            "native_options": {}, "source_settings": {},
            "definition": {"kind": "free", "value": {"kind": "bounded", "value": {
                "carrier": {"kind": "line", "origin": xyz(origin), "direction": xyz(direction)},
                "range": [0.0, 10.0]}}}})
    };
    wire["design"]["spatial_sketch_entities"] = json!([
        entity(1, [0.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
        entity(2, [0.0, 0.0, 10.0], [1.0, 0.0, 0.0]),
    ]);
    crate::ir_wire::from_value(wire).unwrap()
}

#[test]
fn a_sweep_along_the_lines_of_a_3d_sketch_is_projected() {
    let mut ir = sweep_along_a_3d_sketch(output(new_body()));
    let mut report = Report::default();
    let written = project(&mut ir, &mut report).unwrap();
    assert_eq!(written.unprojected, 0, "{report:?}");
    let rows = rows(&ir);
    let sweep = operation(rows.last().unwrap());
    assert_eq!(sweep["kind"], "sweep");
    assert_eq!(sweep["value"]["shape"]["op"], "new_body");
    assert_eq!(sweep["value"]["path"]["kind"], "spatial_sketch_curves");
    assert_eq!(
        sweep["value"]["path"]["value"]["curves"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
}

#[test]
fn a_sweep_along_a_3d_sketch_without_a_stated_combination_is_refused() {
    let mut ir = sweep_along_a_3d_sketch(json!({"body": {"kind": "solid"}}));
    let mut report = Report::default();
    let written = project(&mut ir, &mut report).unwrap();
    assert_eq!(written.unprojected, 1, "{report:?}");
    assert!(
        report.losses().iter().any(|loss| loss
            .detail
            .contains("its sweep combination is not resolved")),
        "{report:?}"
    );
}

#[test]
fn a_block_definition_is_a_step_that_draws_nothing() {
    let (mut block, square) = square_sketch(1, 1);
    block["plane"] = json!({"kind": "block"});
    let ir = design_only(
        vec![feature(
            1,
            "Block1",
            json!({"kind": "sketch", "value": sketch_id(1)}),
        )],
        vec![(block, square)],
        None,
    );
    let mut report = Report::default();
    let (rows, written) = super::project(&ir, &mut report).unwrap();
    assert_eq!(written.unprojected, 0, "{:?}", report.losses());
    assert_eq!(
        rows["features"][0]["definition"]["value"]["kind"],
        "sketch_block_definition"
    );
    assert!(rows["sketch_entities"].as_array().is_none_or(Vec::is_empty));
}

#[test]
fn extrude_face_rules_read_their_stated_result_from_face_to_face() {
    let extrudes = |selections: Option<[Value; 2]>| {
        let mut second = extrude(2, Some(blind(5.0)), new_body());
        if let Some([from, to]) = selections {
            second["value"]["origin"] = json!({"kind":"faces","value":{"faces":from}});
            second["value"]["span"] = json!({"kind":"between","start":{"kind":"at_origin"},
                "end":{"kind":"to_geometry","value":{"target":to}}});
        }
        with_final_cube(design_only(
            vec![
                feature(1, "Block", extrude(1, Some(blind(5.0)), new_body())),
                feature(2, "Boss", second),
            ],
            vec![square_sketch(1, 1), square_sketch(2, 2)],
            None,
        ))
    };
    // Witness each selection with the surface of one face of the input state.
    let geometry = serde_json::to_value(&extrudes(None).geometry).unwrap();
    let face = |n: usize| {
        let face = &geometry["faces"][n];
        let surface = geometry["surfaces"]
            .as_array()
            .unwrap()
            .iter()
            .find(|surface| surface["id"] == face["surface"])
            .unwrap()["geometry"]["value"]
            .clone();
        let pick = json!({"target":{"kind":"native"},"witness":{"surface":surface}});
        let selection = json!({"at":{"kind":"pinned","value":{"kind":"after",
                "value":{"kind":"feature","value":feature_id(1)}}},
            "picks":{"kind":"rule","value":{
                "terms":[{"rule":{"kind":"native","value":"f3d:operand_group"},
                    "seeds":[pick]}],
                "excluded":[],"resolved":[pick]}}});
        (face["id"].as_str().unwrap().to_owned(), selection)
    };
    let ((from_id, from), (to_id, to)) = (face(0), face(1));
    let mut ir = extrudes(Some([from, to]));
    let mut report = Report::default();
    let written = project(&mut ir, &mut report).unwrap();
    let rows = rows(&ir);
    assert_eq!(written.unprojected, 0, "{rows:?}");
    let boss = operation(rows.last().unwrap()).to_string();
    for id in [from_id, to_id] {
        assert!(boss.contains(&format!("\"{id}\"")), "{boss}");
    }
}
