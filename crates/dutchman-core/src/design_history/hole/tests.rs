//! Tests of the hole and thread projection on synthetic design JSON.

#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use serde_json::{json, Value};

use super::super::tests::{
    blind, design_only, extrude, feature, feature_id, new_body, sketch_id, square_sketch,
};

use crate::Report;

fn lit(value: Value) -> Value {
    json!({"kind": "literal", "value": value})
}

fn xyz(v: [f64; 3]) -> Value {
    json!({"x": v[0], "y": v[1], "z": v[2]})
}

/// A sketch 10 mm up on XY owned by feature 2, holding a point at (5, 5) and a circle about (2, 2).
fn hole_sketch() -> (Value, Vec<Value>) {
    let sketch = json!({"id": sketch_id(2), "owner": feature_id(2), "name": "Holes",
        "plane": {"kind": "placed", "inputs": [], "after": [], "resolved_in": {},
            "resolved": {"origin": xyz([0.0, 0.0, 10.0]), "x_axis": xyz([1.0, 0.0, 0.0]),
                "y_axis": xyz([0.0, 1.0, 0.0]), "z_axis": xyz([0.0, 0.0, 1.0])}},
        "solve": {"status": "current"}, "loops": [], "native_options": {}, "source_settings": {}});
    let entities = vec![
        json!({"id": "test:design:sketch-entity#21", "sketch": sketch_id(2),
            "definition": {"kind": "free", "value": {"kind": "point", "value": {"u": 5.0, "v": 5.0}}},
            "roles": [], "native_options": {}, "source_settings": {}}),
        json!({"id": "test:design:sketch-entity#22", "sketch": sketch_id(2),
            "definition": {"kind": "free", "value": {"kind": "circle", "value": {
                "center": {"u": 2.0, "v": 2.0}, "radius": 1.0}}},
            "roles": [], "native_options": {}, "source_settings": {}}),
    ];
    (sketch, entities)
}

fn whole_hole_sketch() -> Value {
    json!({"at": {"kind": "input"},
        "picks": {"kind": "named", "value": [{"target": {"kind": "sketch", "value": sketch_id(2)}}]}})
}

fn drilling_down() -> Value {
    json!({"inputs": [], "after": [], "resolved_in": {}, "resolved": xyz([0.0, 0.0, -1.0])})
}

/// A hole of `shape` through the cube at the sketch's points.
fn hole(shape: Value, change: impl FnOnce(&mut Value)) -> Value {
    let mut value = json!({
        "positions": {"kind": "points", "value": {"points": whole_hole_sketch(),
            "centers": ["points"]}},
        "direction": drilling_down(),
        "shape": shape,
        "extent": {"kind": "through_all"},
        "series": [], "native_options": {}, "source_settings": {}});
    change(&mut value);
    json!({"kind": "hole", "value": value})
}

fn bore(diameter: f64) -> Value {
    json!({"kind": "bore", "diameter": lit(json!(diameter))})
}

fn project_hole(operation: Value) -> (Vec<Value>, Report) {
    let ir = design_only(
        vec![
            feature(1, "Block", extrude(1, Some(blind(10.0)), new_body())),
            feature(2, "Hole", operation),
        ],
        vec![square_sketch(1, 1), hole_sketch()],
        None,
    );
    let mut report = Report::default();
    super::super::project(&ir, &mut report);
    let mut rows = crate::ir_wire::to_value(&ir).unwrap()["model"]["features"]
        .as_array()
        .unwrap()
        .clone();
    rows.sort_by_key(|row| row["ordinal"].as_u64().unwrap());
    (rows, report)
}

/// The hole row, the last of the history.
fn hole_row(operation: Value) -> Value {
    let (rows, _) = project_hole(operation);
    rows.last().unwrap()["definition"]["value"].clone()
}

fn refusal(operation: Value) -> String {
    let (rows, report) = project_hole(operation);
    assert_eq!(
        rows.last().unwrap()["definition"]["value"]["kind"],
        "native"
    );
    report
        .losses()
        .iter()
        .find(|loss| loss.code.as_deref() == Some(super::super::CODE_FEATURE))
        .unwrap()
        .detail
        .clone()
}

#[test]
fn a_simple_through_hole_at_sketch_points_is_a_hole_row() {
    let (rows, _) = project_hole(hole(bore(4.0), |_| {}));
    let row = rows.last().unwrap();
    assert_eq!(row["definition"]["value"]["kind"], "hole");
    // The hole depends on the sketch feature it reads, which the owner's own row carries.
    assert_eq!(row["dependencies"].as_array().unwrap().len(), 1);
    let value = &row["definition"]["value"]["value"];
    assert_eq!(
        value["profile"],
        json!({"kind": "sketch", "value": sketch_id(2)})
    );
    assert_eq!(value["profile_filter"], "points");
    assert_eq!(value["direction"], xyz([0.0, 0.0, -1.0]));
    assert_eq!(value["shape"]["diameter"], 4.0);
    assert_eq!(
        value["shape"]["construction"],
        json!({"kind": "form", "value": {"kind": {"kind": "simple"}}})
    );
    assert_eq!(value["extent"], json!({"kind": "through_all"}));
    assert!(value.get("bottom").is_none() && value.get("face").is_none());
}

#[test]
fn position_sources_and_entity_picks_become_the_profile() {
    for (centers, filter) in [
        (json!(["circles"]), "circles"),
        (json!(["points", "circles"]), "points_and_circles"),
        (json!(["arcs"]), "arcs"),
        (json!(["circles", "arcs"]), "circles_and_arcs"),
        (json!(["points", "circles", "arcs"]), "all"),
    ] {
        let row = hole_row(hole(bore(4.0), |hole| {
            hole["positions"]["value"]["centers"] = centers;
        }));
        assert_eq!(row["value"]["profile_filter"], filter);
    }
    let row = hole_row(hole(bore(4.0), |hole| {
        hole["positions"]["value"] = json!({"points": {"at": {"kind": "input"},
            "picks": {"kind": "named", "value": [
                {"target": {"kind": "sketch_entity", "value": "test:design:sketch-entity#22"}}]}}});
    }));
    assert_eq!(
        row["value"]["profile"],
        json!({"kind": "sketch_entities", "value": {"sketch": sketch_id(2),
            "entities": ["test:design:sketch-entity#22"]}})
    );
    // A whole sketch with no stated position source is not guessed at.
    let why = refusal(hole(bore(4.0), |hole| {
        hole["positions"]["value"]
            .as_object_mut()
            .unwrap()
            .remove("centers");
    }));
    assert!(why.contains("does not state which geometry"), "{why}");
}

#[test]
fn counterbores_countersinks_and_drill_points_keep_their_dimensions() {
    let counterbore = hole_row(hole(
        json!({"kind": "bore", "diameter": lit(json!(4.0)),
            "head": {"kind": "counterbore", "value": {
                "diameter": lit(json!(8.0)), "depth": lit(json!(3.0))}},
            "bottom": {"kind": "drill_point", "value": {
                "angle": lit(json!(2.0)), "depth_to": "shoulder"}}}),
        |hole| hole["extent"] = json!({"kind": "amount", "value": lit(json!(6.0))}),
    ));
    let value = &counterbore["value"];
    assert_eq!(
        value["shape"]["construction"]["value"]["kind"],
        json!({"kind": "counterbore", "diameter": 8.0, "depth": 3.0})
    );
    assert_eq!(value["extent"], json!({"kind": "blind", "length": 6.0}));
    assert_eq!(
        value["bottom"],
        json!({"kind": "angled", "included_angle": 2.0, "depth_to_tip": false})
    );

    let countersink = hole_row(hole(
        json!({"kind": "bore", "diameter": lit(json!(4.0)),
            "head": {"kind": "countersink", "value": {
                "diameter": lit(json!(8.0)), "angle": lit(json!(1.5))}}}),
        |_| {},
    ));
    assert_eq!(
        countersink["value"]["shape"]["construction"]["value"]["kind"],
        json!({"kind": "countersink", "diameter": 8.0, "angle": 1.5})
    );

    let drilled = hole_row(hole(
        json!({"kind": "bore", "diameter": lit(json!(4.0)),
            "bottom": {"kind": "drill_point", "value": {
                "angle": lit(json!(2.0)), "depth_to": "tip"}}}),
        |hole| hole["extent"] = json!({"kind": "amount", "value": lit(json!(6.0))}),
    ));
    assert_eq!(
        drilled["value"]["shape"]["construction"]["value"]["kind"],
        json!({"kind": "simple_drilled", "drill_point_angle": 2.0})
    );
    assert_eq!(drilled["value"]["bottom"]["depth_to_tip"], true);

    // A recess missing one of its dimensions is the row's own partial state.
    let partial = hole_row(hole(
        json!({"kind": "bore", "diameter": lit(json!(4.0)),
            "head": {"kind": "counterbore", "value": {"diameter": lit(json!(8.0))}}}),
        |_| {},
    ));
    assert_eq!(
        partial["value"]["shape"]["construction"]["value"]["kind"]["kind"],
        "partial_counterbore"
    );
    // An entry chamfer is the row's chamfer form; an exit chamfer is left for the mapper to refuse.
    let chamfer = hole_row(hole(
        json!({"kind": "bore", "diameter": lit(json!(4.0)),
            "near_chamfer": {"diameter": lit(json!(6.0)), "angle": lit(json!(1.5))},
            "far_chamfer": {"diameter": lit(json!(6.0)), "angle": lit(json!(1.5))}}),
        |_| {},
    ));
    assert_eq!(
        chamfer["value"]["shape"]["construction"]["value"]["kind"]["kind"],
        "chamfer"
    );
    assert!(chamfer["value"]["shape"]["exit_kind"].is_object());
}

#[test]
fn a_tapped_hole_keeps_its_designation_hand_class_and_thread_length() {
    let row = hole_row(hole(bore(5.0), |hole| {
        hole["thread"] = json!({
            "standard": {"standard": "ISO", "size": lit(json!("M6")), "class": "6H"},
            "pitch": lit(json!(1.0)), "hand": "left",
            "length": {"kind": "blind", "value": lit(json!(8.0))},
            "modeled": lit(json!(false))});
    }));
    assert_eq!(
        row["value"]["shape"]["construction"]["value"]["specification"],
        json!({"kind": "threaded", "standard": "ISO", "designation": "M6", "class": "6H", "pitch": 1.0,
            "hand": "left", "modeled": false, "depth": {"kind": "blind", "depth": 8.0}})
    );
}

#[test]
fn a_full_tapped_length_stays_distinct_from_an_unstated_thread_length() {
    for length in [None, Some(json!({"kind":"full"}))] {
        let row = hole_row(hole(bore(5.0), |hole| {
            hole["thread"] = json!({"standard":{"standard":"ISO","size":lit(json!("M6"))},
                "modeled":lit(json!(false))});
            if let Some(value) = &length {
                hole["thread"]["length"] = value.clone();
            }
        }));
        let spec = &row["value"]["shape"]["construction"]["value"]["specification"];
        if length.is_some() {
            assert_eq!(spec["depth"], json!({"kind":"hole_depth"}));
        } else {
            assert!(spec.get("depth").is_none());
        }
    }
}

#[test]
fn tapped_holes_keep_the_selected_standard_and_its_designation_together() {
    for own_standard in [false, true] {
        let row = hole_row(hole(bore(5.0), |hole| {
            hole["standard"] = json!({"standard":"ISO", "size":lit(json!("M6"))});
            hole["thread"] = json!({"modeled":lit(json!(false))});
            if own_standard {
                hole["thread"]["standard"] =
                    json!({"standard":"ANSI", "size":lit(json!("1/4-20"))});
            }
        }));
        let spec = &row["value"]["shape"]["construction"]["value"]["specification"];
        assert_eq!(spec["standard"], if own_standard { "ANSI" } else { "ISO" });
        assert_eq!(
            spec["designation"],
            if own_standard { "1/4-20" } else { "M6" }
        );
        assert_eq!(spec["modeled"], false);
    }
}

#[test]
fn placed_holes_state_their_position_and_drilling_direction() {
    let point =
        |x, y, z| json!({"inputs": [], "after": [], "resolved_in": {}, "resolved": xyz([x, y, z])});
    let placed = |hole: &mut Value| {
        hole["positions"] = json!({"kind": "placed", "value": [point(5.0, 5.0, 10.0)]});
    };
    let row = hole_row(hole(bore(4.0), placed));
    assert_eq!(
        row["value"]["placements"],
        json!([{"kind": "directed", "position": xyz([5.0, 5.0, 10.0]),
            "direction": xyz([0.0, 0.0, -1.0])}])
    );
    assert!(row["value"].get("profile").is_none());
    let why = refusal(hole(bore(4.0), |hole| {
        placed(hole);
        hole.as_object_mut().unwrap().remove("direction");
    }));
    assert!(why.contains("drilling direction is not stated"), "{why}");
    let why = refusal(hole(bore(4.0), |hole| {
        hole["positions"] = json!({"kind": "placed",
            "value": [{"inputs": [], "after": [], "resolved_in": {}}]});
    }));
    assert!(why.contains("not resolved"), "{why}");
}

#[test]
fn a_start_face_the_pick_resolved_is_carried_as_faces() {
    let pick = json!({"at": {"kind": "input"}, "picks": {"kind": "named", "value": [{
        "target": {"kind": "feature_result", "value": feature_id(1)},
        "resolved": [{"kind": "face", "value": "synthetic:cube:face#top"}]}]}});
    let row = hole_row(hole(bore(4.0), |hole| hole["start"] = pick));
    assert_eq!(
        row["value"]["face"],
        json!({"kind": "faces", "value": ["synthetic:cube:face#top"]})
    );
    // A start the design neither resolves nor holds in its input topology is refused.
    let unresolved = json!({"at": {"kind": "input"}, "picks": {"kind": "named", "value": [{
        "target": {"kind": "feature_result", "value": feature_id(1)}}]}});
    let why = refusal(hole(bore(4.0), |hole| hole["start"] = unresolved));
    assert!(why.contains("start face"), "{why}");
}

#[test]
fn extents_and_what_the_row_cannot_state() {
    for (limit, kind) in [
        (json!({"kind": "next"}), "to_first"),
        (json!({"kind": "last"}), "to_last"),
        (json!({"kind": "native", "value": "x"}), "unresolved"),
    ] {
        let row = hole_row(hole(bore(4.0), |hole| hole["extent"] = limit));
        assert_eq!(row["value"]["extent"]["kind"], kind);
    }
    let tapered = hole_row(hole(
        json!({"kind": "bore", "diameter": lit(json!(4.0)), "taper": lit(json!(0.1))}),
        |_| {},
    ));
    assert_eq!(tapered["value"]["taper_angle"], 0.1);
    let negative = hole_row(hole(bore(4.0), |hole| {
        hole["extent"] = json!({"kind": "amount", "value": lit(json!(-3.0))});
    }));
    assert_eq!(
        negative["value"]["extent"],
        json!({"kind": "blind", "length": -3.0})
    );
    let why = refusal(hole(
        json!({"kind": "bore", "diameter": lit(json!(4.0)),
            "head": {"kind": "spotface", "value": {"diameter": lit(json!(8.0))}}}),
        |_| {},
    ));
    assert!(why.contains("spotface"), "{why}");
    let why = refusal(hole(
        json!({"kind": "bore", "diameter": lit(json!(4.0)),
            "bottom": {"kind": "drill_point", "value": {"angle": lit(json!(2.0))}}}),
        |hole| hole["extent"] = json!({"kind": "amount", "value": lit(json!(6.0))}),
    ));
    assert!(why.contains("tip or its shoulder"), "{why}");
    let why = refusal(hole(bore(4.0), |hole| {
        hole["shape"] = json!({"kind": "slot", "bore": {"diameter": lit(json!(4.0))},
            "direction": drilling_down()});
    }));
    assert!(why.contains("slot"), "{why}");
}

fn thread_operation(change: impl FnOnce(&mut Value)) -> Value {
    let mut value = json!({
        "face": {"at": {"kind": "input"}, "picks": {"kind": "named", "value": [{
            "target": {"kind": "feature_result", "value": feature_id(1)},
            "resolved": [{"kind": "face", "value": "synthetic:cube:face#right"}]}]}},
        "spec": {"standard": {"standard": "ISO Metric profile", "size": lit(json!("M8x1.25"))},
            "pitch": lit(json!(1.25)), "modeled": lit(json!(false)),
            "length": {"kind": "blind", "value": lit(json!(5.0))}},
        "native_options": {}, "source_settings": {}});
    change(&mut value);
    json!({"kind": "thread", "value": value})
}

#[test]
fn a_cosmetic_thread_names_its_face_size_pitch_and_length() {
    let row = hole_row(thread_operation(|_| {}));
    assert_eq!(row["kind"], "cosmetic_thread");
    assert_eq!(
        row["value"],
        json!({"face": {"kind": "faces", "value": ["synthetic:cube:face#right"]},
            "standard": {"standard": "ISO Metric profile", "size": "M8x1.25"},
            "designation": "M8x1.25", "pitch": 1.25, "modeled": false,
            "extent": {"kind": "blind", "length": 5.0}})
    );
    let through = hole_row(thread_operation(|thread| {
        thread["spec"]["length"] = json!({"kind": "full"});
    }));
    assert_eq!(through["value"]["extent"], json!({"kind": "through"}));
    // A designation-less thread states its diameter instead.
    let sized = hole_row(thread_operation(|thread| {
        thread["spec"]["standard"]
            .as_object_mut()
            .unwrap()
            .remove("size");
        thread["spec"]["major_diameter"] = lit(json!(8.0));
    }));
    assert_eq!(sized["value"]["diameter"], 8.0);
    assert!(sized["value"].get("designation").is_none());
    assert_eq!(sized["value"]["standard"], "ISO Metric profile");
    let why = refusal(thread_operation(|thread| {
        thread["spec"]["length"] = json!({"kind": "standard"});
    }));
    assert!(why.contains("tapped-hole rule"), "{why}");
}

fn axis_position(resolved: Option<Value>) -> Value {
    let mut position = json!({"inputs":[{
        "role":{"subject":"whole","relation":{"kind":"coincident"}},
        "reference":{"kind":"built","value":{"kind":"axis",
            "inputs":[],"after":[],"resolved_in":{},
            "resolved":{"origin":xyz([5.0,5.0,6.0]),"direction":xyz([0.0,0.0,1.0])}}}
    }],"after":[],"resolved_in":{}});
    if let Some(resolved) = resolved {
        position["resolved"] = resolved;
    }
    position
}

#[test]
fn axis_positions_keep_an_unresolved_entry_intersection() {
    let operation = hole(bore(4.0), |value| {
        value.as_object_mut().unwrap().remove("direction");
        value["positions"] = json!({"kind":"placed","value":[axis_position(None)]});
    });
    let row = hole_row(operation);
    assert_eq!(row["kind"], "hole");
    assert_eq!(
        row["value"]["placements"][0],
        json!({"kind":"axis",
        "origin":xyz([5.0,5.0,6.0]),"axis":xyz([0.0,0.0,1.0])})
    );
}

#[test]
fn resolved_points_on_axes_keep_each_drilling_direction() {
    let operation = hole(bore(4.0), |value| {
        value.as_object_mut().unwrap().remove("direction");
        let first = axis_position(Some(xyz([5.0, 5.0, 10.0])));
        let mut second = axis_position(Some(xyz([7.0, 7.0, 10.0])));
        second["inputs"][0]["reference"]["value"]["resolved"]["origin"] = xyz([7.0, 7.0, 6.0]);
        second["inputs"][0]["reference"]["value"]["resolved"]["direction"] = xyz([0.0, 0.0, -1.0]);
        value["positions"] = json!({"kind":"placed","value":[first,second]});
    });
    let row = hole_row(operation);
    assert_eq!(
        row["value"]["placements"][0]["direction"],
        xyz([0.0, 0.0, 1.0])
    );
    assert_eq!(
        row["value"]["placements"][1]["direction"],
        xyz([0.0, 0.0, -1.0])
    );
}

#[test]
fn an_axis_position_with_additional_steps_is_refused() {
    let mut position = axis_position(None);
    position["after"] = json!([{"kind":"flip"}]);
    assert!(super::placement_axis(&position)
        .unwrap_err()
        .contains("additional constraints"));
}

#[test]
fn native_and_offset_face_limits_keep_their_meaning() {
    let native = json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[{"target":{"kind":"native","value":{}}}]}});
    for offset in [None, Some(1.0)] {
        let operation = hole(bore(4.0), |v| {
            v["extent"] = json!({"kind":"to_geometry","value":{"target":native}});
            if let Some(offset) = offset {
                v["extent"]["value"]["offset"] =
                    json!({"kind":"translated","value":lit(json!(offset))});
            }
        });
        let row = hole_row(operation);
        let extent = &row["value"]["extent"];
        assert_eq!(extent["kind"], "to_face");
        assert_eq!(extent["face"]["kind"], "native");
        if let Some(offset) = offset {
            assert_eq!(extent["offset"], offset);
        }
    }
}

#[test]
fn geometric_threads_keep_the_native_geometry_refusal() {
    let operation = hole(bore(4.0), |v| {
        v["thread"] = json!({"major_diameter":lit(json!(6.0)),"pitch":lit(json!(1.0)),"modeled":lit(json!(true))});
    });
    assert!(refusal(operation).contains("a hole with native thread geometry is not mapped yet"));
}

#[test]
fn exit_chamfers_are_preserved_for_the_mapper_to_refuse() {
    let row = hole_row(hole(bore(4.0), |v| {
        v["shape"]["far_chamfer"] = json!({"diameter":lit(json!(6.0)),"angle":lit(json!(1.5))});
    }));
    assert_eq!(row["value"]["shape"]["exit_kind"]["kind"], "chamfer");
}

#[test]
fn a_native_recess_keeps_the_hole_with_an_unresolved_entry_form() {
    let mut shape = bore(4.0);
    shape["head"] = json!({"kind":"native","value":"chamfer"});
    let row = hole_row(hole(shape, |_| {}));
    assert_eq!(row["kind"], "hole");
    assert_eq!(
        row["value"]["shape"]["construction"]["value"]["kind"]["kind"],
        "unresolved"
    );
}

#[test]
fn explicit_hole_targets_require_the_complete_unique_input_body_set() {
    let ir = design_only(
        vec![
            feature(1, "Block", extrude(1, Some(blind(10.0)), new_body())),
            feature(2, "Hole", hole(bore(4.0), |_| {})),
        ],
        vec![square_sketch(1, 1), hole_sketch()],
        None,
    );
    let design = serde_json::to_value(&ir.design).unwrap();
    let targets = |bodies: &[&str]| {
        json!({"at":{"kind":"input"},
        "picks":{"kind":"named","value":bodies.iter().map(|body| json!({
            "target":{"kind":"feature_result","value":feature_id(1)},
            "resolved":[{"kind":"body","value":body}]})).collect::<Vec<_>>()}})
    };
    let body = "test:geometry:body#block";
    let other = "test:geometry:body#other";
    let check = |selected: Value, states: Vec<Value>| {
        let mut plan = super::Plan::new(&design).unwrap();
        plan.input_topologies = states;
        let mut operation = hole(bore(4.0), |_| {});
        operation["value"]["targets"] = selected;
        super::project(
            &operation["value"],
            &feature_id(2),
            &plan,
            &super::Sketches::new(&design),
            &super::Binder::new(&design),
        )
    };
    let state = |bodies: Value| {
        json!({"id":"test:design:input-topology#hole",
        "input_of":feature_id(2),"bodies":bodies})
    };
    for absent in [Value::Null, json!([]), json!({}), json!("")] {
        assert_eq!(check(absent, vec![]).unwrap().0["kind"], "hole");
    }
    let before = state(json!([body]));
    // "All bodies" needs no proof: a hole without a list goes through every body.
    assert_eq!(
        check(json!({"kind":"all"}), vec![]).unwrap().0["kind"],
        "hole"
    );
    let (projected, _) = check(targets(&[body]), vec![before.clone()]).unwrap();
    assert_eq!(projected["kind"], "hole");
    assert_eq!(projected["value"]["shape"]["diameter"], 4.0);
    assert!(check(targets(&[body]), vec![])
        .unwrap_err()
        .contains("missing"));
    assert!(check(targets(&[body]), vec![before.clone(), before])
        .unwrap_err()
        .contains("ambiguous"));
    // Only some of the bodies there: the hole names the ones it drills.
    let (some, _) = check(targets(&[body]), vec![state(json!([body, other]))]).unwrap();
    assert_eq!(
        some["value"]["targets"],
        json!({"kind":"bodies","value":[body]})
    );
    assert!(projected["value"].get("targets").is_none());
    // One source record that lists several of them.
    let third = "test:geometry:body#third";
    let mut listed = targets(&[body]);
    listed["picks"]["value"] = json!([{"target":{"kind":"native","value":{}},
        "native":{"codec":"test","value":{"kind":"integer","value":7}},
        "resolved":[{"kind":"body","value":third},{"kind":"body","value":body}]}]);
    let (several, _) = check(listed.clone(), vec![state(json!([body, other, third]))]).unwrap();
    assert_eq!(
        several["value"]["targets"],
        json!({"kind":"bodies","value":[third, body]})
    );
    // A listed body that the input does not hold.
    assert!(check(listed, vec![state(json!([body, other]))]).is_err());
    // Two picks of one body are one target.
    let (repeated, _) = check(targets(&[body, body]), vec![state(json!([body]))]).unwrap();
    assert_eq!(repeated, projected);
    assert!(
        check(targets(&[body, other]), vec![state(json!([body, body]))])
            .unwrap_err()
            .contains("some input bodies")
    );
    let mut wrong_feature = state(json!([body]));
    wrong_feature["input_of"] = json!(feature_id(1));
    assert!(check(targets(&[body]), vec![wrong_feature])
        .unwrap_err()
        .contains("missing"));
}

#[test]
fn unread_through_hole_targets_keep_resolved_parameter_bound_positions_for_replay() {
    let operation = hole(bore(2.0), |v| {
        v["targets"] = json!({"kind":"selected","at":{"kind":"input"},"picks":{"kind":"unread"}});
        v["positions"] = json!({"kind":"placed","value":[{
            "inputs":[{"value":{"kind":"length","value":{"kind":"parameter","value":"test:design:parameter#offset"}}}],"after":[],"resolved_in":{},"resolved":xyz([3.0,4.0,10.0])}]});
    });
    let row = hole_row(operation);
    assert_eq!(row["kind"], "hole");
    assert_eq!(row["value"]["infer_target_face"], true);
    assert_eq!(
        row["value"]["placements"][0]["position"],
        xyz([3.0, 4.0, 10.0])
    );
}

#[test]
fn unread_hole_body_target_requires_one_stored_input_body() {
    let design = json!({"scopes":[{"definition":"part","roots":["root"]}],
        "containers":[{"kind":"ordered","value":{"id":"root","kind":"timeline","members":[]}}]});
    let mut plan = super::super::Plan::new(&design).unwrap();
    let target = json!({"kind":"selected","at":{"kind":"input"},"picks":{"kind":"unread"}});
    plan.input_topologies
        .push(json!({"input_of":"hole","bodies":["body"]}));
    assert!(super::unread_target_body(Some(&target), "hole", &plan).unwrap());
    plan.input_topologies[0]["bodies"] = json!([]);
    assert!(super::unread_target_body(Some(&target), "hole", &plan)
        .unwrap_err()
        .contains("exactly one body"));
    plan.input_topologies[0]["bodies"] = json!(["first", "second"]);
    assert!(super::unread_target_body(Some(&target), "hole", &plan)
        .unwrap_err()
        .contains("state is missing"));
}

#[test]
fn a_native_target_can_name_the_only_earlier_extrusion_without_evaluation() {
    let ir = design_only(
        vec![
            feature(1, "Block", extrude(1, Some(blind(10.0)), new_body())),
            feature(2, "Hole", hole(bore(4.0), |_| {})),
        ],
        vec![square_sketch(1, 1), hole_sketch()],
        None,
    );
    let design = serde_json::to_value(&ir.design).unwrap();
    let other = feature(3, "Other body", extrude(1, Some(blind(8.0)), new_body()));
    let mut plan = super::Plan::new(&design).unwrap();
    assert!(plan.input_topologies.is_empty());
    let mut operation = hole(bore(4.0), |v| {
        v.as_object_mut().unwrap().remove("direction");
        v["positions"]["value"] = json!({"points":{"at":{"kind":"input"},
            "picks":{"kind":"named","value":[{"target":{"kind":"sketch_entity",
                "value":"test:design:sketch-entity#21"}}]}}});
        v["targets"] = json!({"kind":"selected","at":{"kind":"input"},
            "picks":{"kind":"named","value":[{"target":{"kind":"native",
                "value":{"within":{"kind":"feature","value":feature_id(1)}}},
                "native":{"codec":"onshape","value":{"kind":"text","value":"body"}}}]}});
    });
    let project = |plan: &super::Plan, operation: &Value| {
        super::project(
            &operation["value"],
            &feature_id(2),
            plan,
            &super::Sketches::new(&design),
            &super::Binder::new(&design),
        )
    };
    let row = project(&plan, &operation).unwrap().0;
    assert_eq!(row["kind"], "hole");
    assert_eq!(row["value"]["prove_design_entry"], true);
    assert_eq!(
        row["value"]["profile"]["value"]["entities"],
        json!(["test:design:sketch-entity#21"])
    );
    operation["value"]["targets"]["picks"]["value"][0]["target"]["value"]["within"]["value"] =
        json!(feature_id(2));
    assert!(project(&plan, &operation)
        .unwrap_err()
        .contains("unique earlier"));
    operation["value"]["targets"]["picks"]["value"][0]["target"]["value"]["within"]["value"] =
        json!(feature_id(1));
    plan.features.insert(feature_id(3), &other);
    plan.positions.insert(feature_id(3), 0);
    plan.owners.insert(
        feature_id(3),
        plan.owners.get(&feature_id(1)).unwrap().clone(),
    );
    assert!(project(&plan, &operation)
        .unwrap_err()
        .contains("ambiguous"));
}

#[test]
fn native_annotation_keeps_a_typed_start_face_in_its_input_state() {
    let mut plan = super::Plan::new(Box::leak(Box::new(json!({
        "scopes":[{"definition":"part","roots":["root"]}],
        "containers":[{"kind":"ordered","value":{
            "id":"root","kind":"timeline","members":[]}}]
    }))))
    .unwrap();
    let selection = json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[{
        "target":{"kind":"face","value":"synthetic:face"},
        "native":{"codec":"f3d","value":{"kind":"text","value":"synthetic"}}
    }]}});
    plan.input_topologies = vec![json!({"id":"synthetic:input","input_of":"hole",
        "faces":["synthetic:face"]})];
    assert_eq!(
        super::start_face(&selection, "hole", &plan).unwrap(),
        json!({"kind":"historical","value":{"state":"synthetic:input",
            "faces":["synthetic:face"],"native":"design input faces"}})
    );
    plan.input_topologies[0]["faces"] = json!(["synthetic:other"]);
    assert!(super::start_face(&selection, "hole", &plan)
        .unwrap_err()
        .contains("not in its historical input topology"));
    plan.input_topologies.clear();
    assert!(super::start_face(&selection, "hole", &plan).is_err());
}

#[test]
fn native_start_annotation_does_not_resolve_a_target_or_trim() {
    let mut plan = super::Plan::new(Box::leak(Box::new(json!({
        "scopes":[{"definition":"part","roots":["root"]}],
        "containers":[{"kind":"ordered","value":{
            "id":"root","kind":"timeline","members":[]}}]
    }))))
    .unwrap();
    plan.input_topologies = vec![json!({"id":"synthetic:input","input_of":"hole",
        "faces":["synthetic:face"]})];
    for target in ["native", "feature_result", "datum"] {
        let selection = json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[{
            "target":{"kind":target,"value":"synthetic:face"},"native":"synthetic"
        }]}});
        assert!(super::start_face(&selection, "hole", &plan).is_err());
    }
    for field in ["context", "domain", "witness", "unknown"] {
        let mut selection = json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[{
            "target":{"kind":"face","value":"synthetic:face"},"native":"synthetic"
        }]}});
        selection["picks"]["value"][0][field] = json!({});
        assert!(super::start_face(&selection, "hole", &plan).is_err());
    }
}

#[test]
fn labeled_and_witnessed_points_keep_the_positions_and_qualifiers_still_refuse() {
    let annotate = |target: Value| {
        json!({"target": target, "native": {"codec": "f3d", "value": {"kind": "integers", "value": [42]}},
            "witness": {"point": xyz([5.0, 5.0, 10.0]), "curves": []}})
    };
    let selected =
        |pick: Value| json!({"at": {"kind": "input"}, "picks": {"kind": "named", "value": [pick]}});
    for target in [
        json!({"kind": "sketch", "value": sketch_id(2)}),
        json!({"kind": "sketch_entity", "value": "test:design:sketch-entity#21"}),
    ] {
        let row = |pick: Value| {
            hole_row(hole(bore(4.0), |hole| {
                hole["positions"]["value"]["points"] = selected(pick);
            }))
        };
        let plain = row(json!({"target": target}));
        assert_eq!(plain["kind"], "hole");
        assert_eq!(row(annotate(target)), plain);
    }

    let (sketch, entities) = hole_sketch();
    let design = json!({"sketches": [sketch], "sketch_entities": entities});
    let sketches = super::Sketches::new(&design);
    let plan = super::Plan::new(Box::leak(Box::new(json!({"scopes": [{"definition": "part", "roots": ["root"]}],
        "containers": [{"kind": "ordered", "value": {"id": "root", "kind": "timeline", "members": []}}]}))))
    .unwrap();
    for field in ["context", "domain", "resolution", "other"] {
        let mut pick =
            annotate(json!({"kind": "sketch_entity", "value": "test:design:sketch-entity#21"}));
        pick[field] = json!({});
        let positions = json!({"points": selected(pick), "centers": ["points"]});
        assert_eq!(
            super::points(
                &positions,
                &feature_id(2),
                &plan,
                &sketches,
                &mut serde_json::Map::new(),
                "a hole point is not resolved"
            )
            .unwrap_err(),
            format!("a point pick states its {field}, which is not projected yet"),
            "{field}"
        );
    }
}

#[test]
fn a_hole_in_a_body_named_by_its_feature_maps_like_the_resolved_body() {
    let rows = |pick: Value| {
        let ir = design_only(
            vec![
                feature(1, "Block", extrude(1, Some(blind(10.0)), new_body())),
                feature(
                    2,
                    "Hole",
                    hole(bore(4.0), |value| {
                        value["targets"] = json!({"kind": "selected", "at": {"kind": "input"},
                            "picks": {"kind": "named", "value": [pick]}});
                    }),
                ),
            ],
            vec![square_sketch(1, 1), hole_sketch()],
            None,
        );
        let mut wire = crate::ir_wire::to_value(&ir).unwrap();
        let records: Value = serde_json::from_str(
            &serde_json::to_string(&ir.geometry)
                .unwrap()
                .replace("synthetic:cube:", "synthetic:earlier:"),
        )
        .unwrap();
        wire["design"]["evaluations"] = json!([{
            "id": "test:design:evaluation#1", "scope": "test:design:product-definition#1",
            "status": "current",
            "of": {"kind": "state", "value": {"kind": "after",
                "value": {"kind": "feature", "value": feature_id(1)}}},
            "content": {"base": {"kind": "empty"}, "delta": {"records": records, "removed": [],
                "names": [], "owners": {}, "members": {}, "instance_bodies": [], "poses": []}}
        }]);
        let ir = crate::ir_wire::from_str(&wire.to_string()).unwrap();
        super::super::project(&ir, &mut Report::default())
            .unwrap()
            .0
    };
    let by_feature = rows(json!({"target": {"kind": "feature_result", "value": feature_id(1)}}));
    let by_body = rows(json!({"target": {"kind": "native", "value": {}},
        "resolved": [{"kind": "body", "value": "synthetic:earlier:body#0"}]}));
    assert_eq!(by_feature["features"], by_body["features"]);
    let made = by_feature["features"].as_array().unwrap();
    assert!(
        made.iter()
            .any(|row| row.pointer("/definition/value/kind") == Some(&json!("hole"))),
        "{by_feature}"
    );
}

#[test]
fn a_proven_multibody_hole_writes_only_its_target() {
    let ir = design_only(
        vec![
            feature(1, "Block", extrude(1, Some(blind(10.0)), new_body())),
            feature(2, "Hole", hole(bore(4.0), |_| {})),
        ],
        vec![square_sketch(1, 1), hole_sketch()],
        None,
    );
    let design = serde_json::to_value(&ir.design).unwrap();
    let mut plan = super::Plan::new(&design).unwrap();
    plan.input_topologies
        .push(json!({"input_of":feature_id(2),"bodies":["first","second"]}));
    plan.hole_targets.insert(feature_id(2), Ok("second".into()));
    let operation = hole(bore(4.0), |v| {
        v["targets"] = json!({"kind":"selected","at":{"kind":"input"},"picks":{"kind":"unread"}});
    });
    let row = super::project(
        &operation["value"],
        &feature_id(2),
        &plan,
        &super::Sketches::new(&design),
        &super::Binder::new(&design),
    )
    .unwrap()
    .0;
    assert_eq!(
        row["value"]["targets"],
        json!({"kind":"bodies","value":["second"]})
    );
    assert!(row["value"].get("infer_target_body").is_none());
}

fn entity_points(pick: Value) -> impl FnOnce(&mut Value) {
    move |hole| {
        hole["positions"]["value"] = json!({"points": {"at": {"kind": "input"},
            "picks": {"kind": "named", "value": [pick]}}});
    }
}

#[test]
fn a_point_pick_with_resolved_and_witness_projects_from_its_target() {
    let entity = json!({"kind": "sketch_entity", "value": "test:design:sketch-entity#22"});
    let pick = json!({"target": entity,
        "resolved": [{"kind": "vertex", "value": "test:design:vertex#5"}],
        "witness": {"point": {"x": 1.0, "y": 2.0, "z": 0.0}, "curves": []},
        "native": {"codec": "fusion", "value": {"kind": "text", "value": "pt"}}});
    let row = hole_row(hole(bore(4.0), entity_points(pick)));
    assert_eq!(
        row["value"]["profile"],
        json!({"kind": "sketch_entities", "value": {"sketch": sketch_id(2),
            "entities": ["test:design:sketch-entity#22"]}})
    );
}

#[test]
fn a_hole_that_starts_on_its_own_sketch_plane_keeps_its_points() {
    let point =
        json!({"target": {"kind": "sketch_entity", "value": "test:design:sketch-entity#21"}});
    let start = |sketch: String, entity: &str| {
        json!({"at": {"kind": "input"}, "picks": {"kind": "named", "value": [{
            "target": {"kind": "sketch_frame", "value": {"sketch": sketch, "entity": entity}},
            "native": {"codec": "f3d", "value": {"kind": "integers", "value": [42]}}}]}})
    };
    let drilled = |start: Option<Value>| {
        let point = point.clone();
        hole(bore(4.0), |hole| {
            entity_points(point)(hole);
            if let Some(start) = start {
                hole["start"] = start;
            }
        })
    };
    let plain = hole_row(drilled(None));
    assert_eq!(plain["kind"], "hole");
    assert_eq!(
        hole_row(drilled(Some(start(sketch_id(2), "xy_plane")))),
        plain
    );
    // Another sketch's plane, and another part of this sketch's frame.
    for other in [
        start(sketch_id(1), "xy_plane"),
        start(sketch_id(2), "xz_plane"),
    ] {
        let why = refusal(drilled(Some(other)));
        assert!(why.contains("not the plane its points lie in"), "{why}");
    }
}

#[test]
fn a_point_pick_with_another_field_names_it() {
    let pick = json!({
        "target": {"kind": "sketch_entity", "value": "test:design:sketch-entity#22"},
        "domain": {"kind": "containing", "value": {"x": 0.0, "y": 0.0, "z": 0.0}}});
    let why = refusal(hole(bore(4.0), entity_points(pick)));
    assert!(why.contains("states its domain"), "{why}");
}

/// The start faces of a hole, each with the surface normal and sense its input state holds.
type StartFace = ([f64; 3], bool);

/// The row or refusal of a placed hole that states no direction, starting on `faces` of a
/// stored input state, or of no state when `stored` is false.
fn unaimed(
    faces: &[StartFace],
    stored: bool,
    change: impl FnOnce(&mut Value, &mut Value),
) -> Result<Value, String> {
    let design = json!({"scopes":[{"definition":"part","roots":["root"]}],
        "containers":[{"kind":"ordered","value":{"id":"root","kind":"timeline","members":[]}}]});
    let mut plan = super::super::Plan::new(&design).unwrap();
    let ids: Vec<String> = (0..faces.len())
        .map(|n| format!("test:model:face#{n}"))
        .collect();
    let mut state = json!({"id": "input", "input_of": "hole", "faces": ids,
        "solid_bodies": ["body"],
        "face_owners": ids.iter().map(|id| json!({"face": id, "body": "body"})).collect::<Vec<_>>(),
        "face_geometry": ids.iter().zip(faces).map(|(id, (normal, reversed))| json!({
            "face": id, "reversed": reversed,
            "surface": {"kind": "plane", "normal": xyz(*normal)}})).collect::<Vec<_>>()});
    let picks: Vec<Value> = ids
        .iter()
        .map(
            |id| json!({"target": {"kind": "native"}, "resolved": [{"kind": "face", "value": id}]}),
        )
        .collect();
    let mut operation = hole(bore(4.0), |v| {
        v.as_object_mut().unwrap().remove("direction");
        v["positions"] = json!({"kind": "placed", "value": [
            {"inputs": [], "after": [], "resolved_in": {}, "resolved": xyz([5.0, 5.0, 10.0])}]});
        v["start"] = json!({"at": {"kind": "input"},
            "picks": {"kind": "named", "value": picks}});
    });
    change(&mut operation["value"], &mut state);
    if stored {
        plan.input_topologies = vec![state];
    }
    super::project(
        &operation["value"],
        "hole",
        &plan,
        &super::Sketches::new(&design),
        &super::Binder::new(&design),
    )
    .map(|(row, _)| row["value"]["placements"][0].clone())
}

fn directed(direction: [f64; 3]) -> Value {
    json!({"kind": "directed", "position": xyz([5.0, 5.0, 10.0]), "direction": xyz(direction)})
}

const UP: [f64; 3] = [0.0, 0.0, 1.0];

const DOWN: [f64; 3] = [0.0, 0.0, -1.0];

#[test]
fn an_unstated_direction_runs_into_the_planar_start_face() {
    let row = |faces: &[StartFace]| unaimed(faces, true, |_, _| {}).unwrap();
    assert_eq!(row(&[(UP, false)]), directed(DOWN));
    assert_eq!(row(&[([1.0, 0.0, 0.0], false)]), directed([-1.0, 0.0, 0.0]));
    // A reversed face looks against its surface normal.
    assert_eq!(row(&[(DOWN, true)]), directed(DOWN));
    assert_eq!(row(&[(UP, false), (DOWN, true)]), directed(DOWN));
}

#[test]
fn a_start_face_that_does_not_give_one_side_is_refused() {
    let why = |faces: &[StartFace], stored, change: fn(&mut Value, &mut Value)| {
        let why = unaimed(faces, stored, change).unwrap_err();
        assert!(
            why.starts_with("its drilling direction is not stated"),
            "{why}"
        );
        why
    };
    let top = [(UP, false)];
    let differ = why(&[(UP, false), (UP, true)], true, |_, _| {});
    assert!(differ.contains("different ways"), "{differ}");
    let unstored = why(&top, false, |_, _| {});
    assert!(unstored.contains("input"), "{unstored}");
    let curved = why(&top, true, |_, state| {
        state["face_geometry"][0]["surface"]["kind"] = json!("cylinder");
    });
    assert!(curved.contains("curved"), "{curved}");
    let sheet = why(&top, true, |_, state| state["solid_bodies"] = json!([]));
    assert!(sheet.contains("solid body"), "{sheet}");
    let senseless = why(&top, true, |_, state| {
        state["face_geometry"][0]
            .as_object_mut()
            .unwrap()
            .remove("reversed");
    });
    assert!(senseless.contains("outward side"), "{senseless}");
    let startless = why(&top, true, |hole, _| {
        hole.as_object_mut().unwrap().remove("start");
    });
    assert_eq!(startless, "its drilling direction is not stated");
}

#[test]
fn a_stated_axis_or_direction_comes_before_the_start_face_normal() {
    let axis = unaimed(&[(UP, false)], true, |hole, _| {
        hole["native_options"]["f3d:hole_axis"] =
            json!({"kind": "vector", "value": xyz([0.0, 0.0, 2.0])});
    })
    .unwrap();
    assert_eq!(
        axis,
        json!({"kind": "axis", "origin": xyz([5.0, 5.0, 10.0]), "axis": xyz(UP)})
    );
    let stated = unaimed(&[(UP, false)], true, |hole, _| {
        hole["direction"] = drilling_down()
    });
    assert_eq!(stated.unwrap(), directed(DOWN));
    let against = unaimed(&[(DOWN, false)], true, |hole, _| {
        hole["direction"] = drilling_down();
    });
    assert_eq!(against.unwrap(), directed(DOWN));
}

/// The projected hole and its report, for a hole whose target body the source leaves unread.
/// `change` edits the design's features: the block, then the hole.
fn unread_target(change: impl FnOnce(&mut Vec<Value>)) -> (Value, Report) {
    let active = |mut row: Value| {
        row["suppressed"] = lit(json!(false));
        row
    };
    let mut features = vec![
        active(feature(
            1,
            "Block",
            extrude(1, Some(blind(10.0)), new_body()),
        )),
        active(feature(
            2,
            "Hole",
            hole(bore(4.0), |hole| {
                hole["targets"] = json!({"kind": "selected", "at": {"kind": "input"},
                    "picks": {"kind": "unread"}});
            }),
        )),
    ];
    change(&mut features);
    let ir = design_only(features, vec![square_sketch(1, 1), hole_sketch()], None);
    let mut report = Report::default();
    super::super::project(&ir, &mut report);
    let row = crate::ir_wire::to_value(&ir).unwrap()["model"]["features"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["name"] == "Hole")
        .unwrap()["definition"]["value"]
        .clone();
    (row, report)
}

fn inferred(report: &Report) -> bool {
    report.losses().iter().any(|loss| {
        loss.subject == "Hole" && loss.code.as_deref() == Some(super::super::CODE_INFERRED_TARGET)
    })
}

#[test]
fn an_unread_target_is_the_only_body_before_the_hole() {
    let (row, report) = unread_target(|_| {});
    assert_eq!(row["kind"], "hole");
    assert_eq!(row["value"]["infer_target_body"], true);
    assert!(inferred(&report));
}

#[test]
fn an_unread_target_stays_unread_with_two_bodies() {
    let (row, report) = unread_target(|features| {
        let mut other = features[0].clone();
        other["id"] = json!(feature_id(3));
        other["name"] = json!("Other");
        features.insert(1, other);
    });
    assert_eq!(row["kind"], "native");
    assert!(!inferred(&report));
    assert!(report.losses().iter().any(|loss| loss.subject == "Hole"
        && loss
            .detail
            .contains("don't prove that exactly one body exists")));
}

#[test]
fn an_unread_target_stays_unread_when_an_earlier_step_may_be_inactive() {
    for state in [None, Some(json!(true))] {
        let (row, report) = unread_target(|features| {
            let block = features[0].as_object_mut().unwrap();
            match state {
                Some(state) => block.insert("suppressed".into(), lit(state)),
                None => block.remove("suppressed"),
            };
        });
        assert_eq!(row["kind"], "native");
        assert!(!inferred(&report));
    }
}

#[test]
fn an_unread_target_stops_when_another_component_builds_a_body() {
    let (row, report) = unread_target(|features| {
        let mut other = features[0].clone();
        other["id"] = json!(feature_id(3));
        other["name"] = json!("Other");
        other["component"] = json!("test:design:product-definition#3");
        features.insert(1, other);
    });
    assert_eq!(row["kind"], "native");
    assert!(!inferred(&report));
    assert!(report
        .losses()
        .iter()
        .any(|loss| loss.subject == "Hole" && loss.detail.contains("a body of another component")));
}

#[test]
fn an_unread_join_takes_the_only_body_and_says_so() {
    let (row, report) = unread_target(|features| {
        let mut boss = features[0].clone();
        boss["id"] = json!(feature_id(2));
        boss["name"] = json!("Hole");
        boss["definition"]["operation"]["value"]["output"]["boolean"] = json!({"kind": "apply",
            "op": {"kind": "join"}, "targets": {"kind": "selected", "at": {"kind": "input"},
            "picks": {"kind": "unread"}}});
        features[1] = boss;
    });
    assert_eq!(row["kind"], "extrude", "{report:?}");
    assert_eq!(row["value"]["op"], "join");
    assert!(inferred(&report));
}

/// A Creo entry pick: a generated face with the plane it lies on.
fn entry_start(normal: [f64; 3]) -> Value {
    json!({"at": {"kind": "input"}, "picks": {"kind": "named", "value": [{
        "target": {"kind": "entity", "value": {"kind": "generated",
            "value": {"kind": "face", "feature": feature_id(1)}}},
        "native": {"codec": "creo", "value": {"kind": "integers", "value": [1]}},
        "witness": {"curves": [], "surface": {"kind": "plane",
            "origin": xyz([0.0, 0.0, 10.0]), "normal": xyz(normal),
            "u_axis": xyz([1.0, 0.0, 0.0])}}}]},
        "native": ["synthetic:surface#1"]})
}

#[test]
fn an_unread_target_of_a_creo_hole_with_a_restated_entry_face_is_inferred() {
    let ir = design_only(
        vec![feature(
            1,
            "Block",
            extrude(1, Some(blind(10.0)), new_body()),
        )],
        vec![square_sketch(1, 1), hole_sketch()],
        None,
    );
    let design = serde_json::to_value(&ir.design).unwrap();
    let plan = super::Plan::new(&design).unwrap();
    let operation = hole(bore(4.0), |v| {
        v["positions"] = json!({"kind": "placed", "value": [{"inputs": [], "after": [],
            "resolved_in": {}, "resolved": xyz([3.0, 4.0, 10.0])}]});
        v["targets"] = json!({"kind": "selected", "at": {"kind": "input"},
            "picks": {"kind": "unread"}});
        v["start"] = entry_start([0.0, 0.0, 1.0]);
    });
    let (row, _) = super::project(
        &operation["value"],
        "creo:model:feature#2",
        &plan,
        &super::Sketches::new(&design),
        &super::Binder::new(&design),
    )
    .unwrap();
    assert_eq!(row["value"]["infer_target_face"], true, "{row:?}");
}

#[test]
fn a_creo_entry_face_that_restates_its_placements_is_not_bound() {
    let ir = design_only(
        vec![feature(
            1,
            "Block",
            extrude(1, Some(blind(10.0)), new_body()),
        )],
        vec![square_sketch(1, 1), hole_sketch()],
        None,
    );
    let design = serde_json::to_value(&ir.design).unwrap();
    let plan = super::Plan::new(&design).unwrap();
    let project = |feature: &str, start: Value, at: [f64; 3]| {
        let mut operation = hole(bore(4.0), |v| {
            v["positions"] = json!({"kind": "placed", "value": [{"inputs": [], "after": [],
                "resolved_in": {}, "resolved": xyz(at)}]});
            v["extent"] = json!({"kind": "amount", "value": lit(json!(10.0))});
        });
        if !start.is_null() {
            operation["value"]["start"] = start;
        }
        super::project(
            &operation["value"],
            feature,
            &plan,
            &super::Sketches::new(&design),
            &super::Binder::new(&design),
        )
        .map(|(row, _)| row["value"].clone())
    };
    let creo = "creo:model:feature#2";
    let on_top = [3.0, 4.0, 10.0];
    let up = [0.0, 0.0, 1.0];
    let row = project(creo, entry_start(up), on_top).unwrap();
    assert!(row.get("face").is_none());
    // The dropped face leaves the direction to the writer's check.
    assert_eq!(row["direction_assumed"], true);
    let row = project(creo, Value::Null, on_top).unwrap();
    assert_eq!(row["direction_assumed"], true);
    // Another source, a position off the plane, or a face the hole does not enter.
    for (feature, start, at) in [
        (feature_id(2).as_str(), entry_start(up), on_top),
        (creo, entry_start(up), [3.0, 4.0, 9.0]),
        (creo, entry_start([0.0, 0.0, -1.0]), on_top),
        (creo, entry_start([1.0, 0.0, 0.0]), on_top),
    ] {
        assert!(project(feature, start, at)
            .unwrap_err()
            .contains("native selection"));
    }
}

fn hole_side(value: Value) -> Value {
    hole(bore(4.0), |hole| {
        hole["native_options"] = json!({"solidedge:hole-side": value});
    })
}

#[test]
fn a_hole_to_both_sides_is_marked_and_keeps_the_stated_direction() {
    for extent in ["through_all", "next"] {
        let mut operation = hole_side(json!({"kind": "text", "value": lit(json!("both"))}));
        operation["value"]["extent"] = json!({"kind": extent});
        let row = hole_row(operation);
        assert_eq!(row["value"]["both_sides"], true, "{extent}");
        assert_eq!(row["value"]["direction"], xyz([0.0, 0.0, -1.0]));
    }
    // Another key says nothing about the side.
    let other = hole_row(hole(bore(4.0), |hole| {
        hole["native_options"] =
            json!({"test:hole-side": {"kind": "text", "value": lit(json!("both"))}});
    }));
    assert!(other["value"].get("both_sides").is_none());
}

#[test]
fn a_hole_side_that_is_not_known_is_refused() {
    let why = refusal(hole_side(
        json!({"kind": "text", "value": lit(json!("left"))}),
    ));
    assert!(why.contains("side its hole drills to"), "{why}");
    for value in [
        json!({"kind": "text", "value": lit(json!("Both"))}),
        json!({"kind": "integer", "value": lit(json!(3))}),
        json!({"kind": "text", "value": {"kind": "parameter", "value": "both"}}),
        json!("both"),
    ] {
        let operation = json!({"native_options": {"solidedge:hole-side": value}});
        assert!(super::both_sides(&operation).is_err(), "{operation}");
    }
}

#[test]
fn a_later_blind_hole_takes_the_only_body_only_beside_a_saved_solid() {
    fn step(key: u32, name: &str, operation: Value) -> Value {
        let mut row = feature(key, name, operation);
        row["suppressed"] = lit(json!(false));
        row
    }
    fn blind_hole() -> Value {
        hole(bore(4.0), |value| {
            value["extent"] = json!({"kind": "amount", "value": lit(json!(5.0))});
        })
    }
    fn only_body(plan: &super::Plan, key: u32) -> bool {
        super::super::ops::sole_body_without_state(&feature_id(key), plan)
    }
    let ir = design_only(
        vec![
            step(1, "Block", extrude(1, Some(blind(10.0)), new_body())),
            step(2, "First", blind_hole()),
            step(3, "Later", blind_hole()),
        ],
        vec![square_sketch(1, 1), hole_sketch()],
        None,
    );
    let design = serde_json::to_value(&ir.design).unwrap();
    let mut plan = super::Plan::new(&design).unwrap();

    plan.final_body_count = Some(1);
    assert!(only_body(&plan, 2));
    assert!(only_body(&plan, 3));

    // A general body can be a piece the first hole left, so it confirms no count.
    plan.final_body_count = Some(0);
    plan.saved_general_count = 1;
    assert!(only_body(&plan, 2));
    assert!(!only_body(&plan, 3));
}

#[test]
fn a_hole_to_both_sides_needs_a_direction_and_no_fixed_depth() {
    let both = || hole_side(json!({"kind": "text", "value": lit(json!("both"))}));
    let mut fixed = both();
    fixed["value"]["extent"] = json!({"kind": "amount", "value": lit(json!(6.0))});
    let why = refusal(fixed);
    assert!(why.contains("how the depth divides"), "{why}");
    let mut undirected = both();
    undirected["value"]
        .as_object_mut()
        .unwrap()
        .remove("direction");
    let why = refusal(undirected);
    assert!(why.contains("side of its entry form"), "{why}");
}

/// How a stored state beside the hole of [`beside_states`] differs from the block alone.
#[derive(Clone, Copy, Default)]
struct Stored {
    /// The states leave the final cube out.
    omits: bool,
    /// A second body, drilled or not.
    second: Option<bool>,
    /// The radius of the wall the hole leaves in the first body.
    wall: Option<f64>,
    /// The state before the hole holds a saved free edge.
    free_edge: bool,
    /// No state is stored after the hole.
    no_output: bool,
    /// Another component builds the second body.
    other_component: bool,
}

/// The projected 4 mm hole at (5, 5), whose target the source leaves unread, beside stored
/// states, and the report.
fn beside_states(stored: Stored) -> (Value, Report) {
    use cadmpeg_ir::report::loss::{LossNote, LossTaxonomy, NamespacedLossKind};

    let active = |mut row: Value| {
        row["suppressed"] = lit(json!(false));
        row
    };
    let mut features = vec![active(feature(
        1,
        "Block",
        extrude(1, Some(blind(10.0)), new_body()),
    ))];
    if stored.other_component {
        let mut other = active(feature(
            3,
            "Other",
            extrude(1, Some(blind(10.0)), new_body()),
        ));
        other["component"] = json!("test:design:product-definition#3");
        features.insert(0, other);
    }
    features.push(active(feature(
        2,
        "Hole",
        hole(bore(4.0), |hole| {
            hole["positions"] = json!({"kind": "placed", "value": [{"inputs": [], "after": [],
                "resolved_in": {}, "resolved": xyz([5.0, 5.0, 10.0])}]});
            hole["targets"] = json!({"kind": "selected", "at": {"kind": "input"},
                "picks": {"kind": "unread"}});
        }),
    )));
    let ir = design_only(features, vec![square_sketch(1, 1), hole_sketch()], None);
    let mut wire = crate::ir_wire::to_value(&ir).unwrap();
    let geometry = serde_json::to_string(&ir.geometry).unwrap();
    let body = |name: &str| -> Value {
        serde_json::from_str(&geometry.replace("synthetic:cube:", &format!("synthetic:{name}:")))
            .unwrap()
    };
    let push = |records: &mut Value, arena: &str, row: Value| {
        records[arena].as_array_mut().unwrap().push(row);
    };
    let drill = |records: &mut Value, name: &str, radius: f64| {
        let mut face = body(name)["faces"][0].clone();
        face["id"] = json!(format!("synthetic:{name}:face#bore"));
        face["surface"] = json!(format!("synthetic:{name}:surface#bore"));
        push(records, "faces", face);
        push(
            records,
            "surfaces",
            json!({"id": format!("synthetic:{name}:surface#bore"),
                "geometry": {"kind": "solved", "value": {"kind": "cylinder",
                    "origin": xyz([5.0, 5.0, 3.0]), "axis": xyz([0.0, 0.0, 1.0]),
                    "ref_direction": xyz([1.0, 0.0, 0.0]), "radius": radius}}}),
        );
    };
    let mut before = body("first");
    if stored.second.is_some() {
        for (arena, rows) in body("second").as_object().unwrap() {
            for row in rows.as_array().unwrap() {
                push(&mut before, arena, row.clone());
            }
        }
    }
    if stored.free_edge {
        push(
            &mut before,
            "bodies",
            json!({"id": "synthetic:edge:body#0", "kind": "wire"}),
        );
    }
    let mut after = before.clone();
    if let Some(radius) = stored.wall {
        drill(&mut after, "first", radius);
    }
    if stored.second == Some(true) {
        drill(&mut after, "second", 2.0);
    }
    let state = |n: u32, records: &Value| {
        json!({"id": format!("test:design:evaluation#{n}"),
            "scope": "test:design:product-definition#1", "status": "current",
            "of": {"kind": "state", "value": {"kind": "after",
                "value": {"kind": "feature", "value": feature_id(n)}}},
            "content": {"base": {"kind": "empty"}, "delta": {"records": records, "removed": [],
                "names": [], "owners": {}, "members": {}, "instance_bodies": [], "poses": []}}})
    };
    let mut evaluations = vec![state(1, &before)];
    if !stored.no_output {
        evaluations.push(state(2, &after));
    }
    wire["design"]["evaluations"] = Value::Array(evaluations);
    wire["source"] = json!({"identity":{"kind":"unclassified","format":"f3d"},"attributes":{}});
    let mut ir = crate::ir_wire::from_str(&wire.to_string()).unwrap();
    if stored.omits {
        let loss = LossNote::new(
            NamespacedLossKind::new_owned(
                "f3d".to_owned(),
                "history.state-body-omitted".to_owned(),
                LossTaxonomy::GeometryNotTransferred,
            )
            .unwrap(),
            "scope test:design:product-definition#1: the states after its timeline items omit the bodies synthetic:cube:body#0 of the head of BREP.x: feature test:design:feature#9 stores state 4 of BREP.x, and the items after it leave that history at state 3.".to_owned(),
        );
        super::super::omitted::record(&mut ir, &[loss]);
    }
    let mut report = Report::default();
    let (rows, _) = super::super::project(&ir, &mut report).unwrap();
    let row = rows["features"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["name"] == "Hole")
        .unwrap()["definition"]["value"]
        .clone();
    (row, report)
}

/// Why the hole beside `stored` keeps no row.
fn stopped_by(stored: Stored) -> String {
    let (row, report) = beside_states(stored);
    assert_eq!(row["kind"], "native", "{row}");
    report
        .losses()
        .iter()
        .find(|loss| loss.subject == "Hole" && loss.detail.contains("its target body"))
        .unwrap()
        .detail
        .clone()
}

const FIRST: &str = "synthetic:first:body#0";

#[test]
fn a_saved_free_edge_does_not_hide_the_one_body_before_a_hole() {
    let (row, _) = beside_states(Stored {
        free_edge: true,
        wall: Some(2.0),
        ..Stored::default()
    });
    assert_eq!(row["kind"], "hole");
    assert_eq!(row["value"]["infer_target_body"], true);
}

#[test]
fn a_state_that_omits_bodies_settles_the_body_that_has_the_holes_wall() {
    let omits = Stored {
        omits: true,
        ..Stored::default()
    };
    for second in [None, Some(false)] {
        let (row, report) = beside_states(Stored {
            second,
            wall: Some(2.0),
            ..omits
        });
        assert_eq!(row["kind"], "hole", "{:?}", report.losses());
        assert_eq!(
            row["value"]["targets"],
            json!({"kind": "bodies", "value": [FIRST]})
        );
        assert!(row["value"].get("infer_target_body").is_none());
        assert!(inferred(&report));
    }
    let both = stopped_by(Stored {
        second: Some(true),
        wall: Some(2.0),
        ..omits
    });
    assert!(both.contains("several bodies changed"), "{both}");
    let other_size = stopped_by(Stored {
        wall: Some(3.0),
        ..omits
    });
    assert!(
        other_size.contains("not cylinders and cones"),
        "{other_size}"
    );
    let unchanged = stopped_by(omits);
    assert!(unchanged.contains("no stored body changed"), "{unchanged}");
}

#[test]
fn a_state_that_omits_bodies_leaves_the_timeline_to_prove_the_one_body() {
    let incomplete = Stored {
        omits: true,
        no_output: true,
        ..Stored::default()
    };
    let (row, report) = beside_states(incomplete);
    assert_eq!(row["kind"], "hole", "{:?}", report.losses());
    assert_eq!(row["value"]["infer_target_body"], true);
    assert!(inferred(&report));
    // A second stored body speaks against the timeline, and another component's body could be
    // the target.
    let two = stopped_by(Stored {
        second: Some(false),
        ..incomplete
    });
    assert!(two.contains("leaves bodies out"), "{two}");
    let other = stopped_by(Stored {
        other_component: true,
        ..incomplete
    });
    assert!(other.contains("another component"), "{other}");
}

#[test]
fn a_body_of_another_component_beside_the_hole_keeps_its_shape() {
    // The complete states hold both bodies, and only the first one changes.
    let (row, _) = beside_states(Stored {
        second: Some(false),
        wall: Some(2.0),
        other_component: true,
        ..Stored::default()
    });
    assert_eq!(row["kind"], "hole");
    assert_eq!(
        row["value"]["targets"],
        json!({"kind": "bodies", "value": [FIRST]})
    );
}

#[test]
fn the_walls_of_a_hole_are_coaxial_and_of_its_size() {
    use super::super::states::HoleChange;

    let row = json!({
        "placements": [directed(DOWN)],
        "shape": {"diameter": 4.0, "construction": {"value": {"kind":
            {"kind": "countersink", "diameter": 8.0, "angle": 1.5}}}},
        "bottom": {"kind": "angled", "included_angle": 2.0}});
    let design = json!({});
    let sketches = super::Sketches::new(&design);
    let round = |x: f64, radius: f64| {
        json!({"kind": "cylinder", "origin": xyz([x, 5.0, 2.0]), "axis": xyz(UP),
            "radius": radius})
    };
    let cone = |half_angle: f64| {
        json!({"kind": "cone", "origin": xyz([5.0, 5.0, 2.0]), "axis": xyz(DOWN), "radius": 1.0,
            "ratio": 1.0, "half_angle": half_angle})
    };
    let plane =
        |normal: [f64; 3]| json!({"kind": "plane", "origin": xyz(UP), "normal": xyz(normal)});
    let check = |new_faces: Vec<Value>, omitted_faces: Vec<Value>| {
        super::drilled::prove(
            &[row.as_object().unwrap().clone()],
            &HoleChange {
                body: FIRST.to_owned(),
                new_faces,
                omitted_faces,
            },
            &sketches,
        )
    };
    let whole = vec![round(5.0, 2.0), cone(0.75), cone(-1.0), plane(UP)];
    assert_eq!(check(whole.clone(), vec![]), Ok(()));
    for wrong in [
        round(5.0, 3.0),
        round(6.0, 2.0),
        cone(0.5),
        plane([1.0, 0.0, 0.0]),
        Value::Null,
    ] {
        let mut faces = whole.clone();
        faces.push(wrong);
        assert!(check(faces, vec![]).is_err());
    }
    // The bore itself has to be there.
    assert!(check(vec![cone(0.75)], vec![]).is_err());
    assert!(check(vec![], vec![]).is_err());
    // A body that the states leave out may lie beside the hole, but not have its wall.
    assert_eq!(
        check(whole.clone(), vec![round(9.0, 2.0), plane(UP)]),
        Ok(())
    );
    assert!(check(whole, vec![round(5.0, 2.0)])
        .unwrap_err()
        .contains("leave out"));
}

#[test]
fn a_picked_sketch_point_gives_the_axis_of_a_hole() {
    let (sketch, entities) = hole_sketch();
    let design = json!({"sketches": [sketch], "sketch_entities": entities});
    let sketches = super::Sketches::new(&design);
    assert_eq!(
        sketches.point_in_model("test:design:sketch-entity#21"),
        Some([5.0, 5.0, 10.0])
    );
    assert_eq!(
        sketches.point_in_model("test:design:sketch-entity#22"),
        Some([2.0, 2.0, 10.0])
    );
    assert_eq!(sketches.point_in_model("test:design:sketch-entity#9"), None);
}

#[test]
fn the_walls_of_one_step_are_compared_with_the_holes_of_all_its_sketches() {
    use super::super::states::HoleChange;

    let row = |x: f64| {
        let row = json!({
            "placements": [{"kind": "directed", "position": xyz([x, 5.0, 10.0]),
                "direction": xyz(DOWN)}],
            "shape": {"diameter": 4.0, "construction": {"value": {"kind": {"kind": "simple"}}}}});
        row.as_object().unwrap().clone()
    };
    let round = |x: f64| json!({"kind": "cylinder", "origin": xyz([x, 5.0, 2.0]), "axis": xyz(UP), "radius": 2.0});
    let design = json!({});
    let sketches = super::Sketches::new(&design);
    let change = HoleChange {
        body: FIRST.to_owned(),
        new_faces: vec![round(5.0), round(15.0)],
        omitted_faces: vec![],
    };
    let check = |rows: &[_]| super::drilled::prove(rows, &change, &sketches);
    assert_eq!(check(&[row(5.0), row(15.0)]), Ok(()));
    // One of the two holes alone does not explain both walls, and a third has no wall.
    assert!(check(&[row(5.0)]).is_err());
    assert!(check(&[row(5.0), row(15.0), row(25.0)]).is_err());
}

/// A blind countersunk hole at a point of each of two sketches of one plane.
fn two_sketch_hole(change: impl FnOnce(&mut Value)) -> Value {
    let shape = json!({"kind": "bore", "diameter": lit(json!(2.0)),
        "near_chamfer": {"diameter": lit(json!(3.0)), "angle": lit(json!(1.5))}});
    hole(shape, |hole| {
        let pick = |id: &str| json!({"target": {"kind": "sketch_entity", "value": id}});
        hole["positions"]["value"] = json!({"points": {"at": {"kind": "input"},
            "picks": {"kind": "named", "value": [
                pick("test:design:sketch-entity#21"), pick("test:design:sketch-entity#31")]}}});
        hole["extent"] = json!({"kind": "amount", "value": lit(json!(6.0))});
        hole["start"] = json!({"at": {"kind": "input"}, "picks": {"kind": "named", "value": [{
            "target": {"kind": "sketch_frame",
                "value": {"sketch": sketch_id(3), "entity": "xy_plane"}},
            "native": {"codec": "f3d", "value": {"kind": "integers", "value": [42]}}}]}});
        change(hole);
    })
}

/// The projection of `operation` when the second sketch has its one point at `at` and lies at
/// the height `up`.
fn over_two_sketches(
    operation: &Value,
    at: [f64; 2],
    up: f64,
) -> Result<(Value, Vec<String>), String> {
    let (first, mut entities) = hole_sketch();
    let mut second = first.clone();
    second["id"] = json!(sketch_id(3));
    second["owner"] = json!(feature_id(3));
    second["plane"]["resolved"]["origin"]["z"] = json!(up);
    let mut point = entities[0].clone();
    point["id"] = json!("test:design:sketch-entity#31");
    point["sketch"] = json!(sketch_id(3));
    point["definition"]["value"]["value"] = json!({"u": at[0], "v": at[1]});
    entities.push(point);
    let step = |n: u32, operation: Value| json!({"id": feature_id(n), "definition": {"operation": operation}});
    let member = |n: u32| json!({"kind": "feature", "value": feature_id(n)});
    let design = json!({"scopes": [{"definition": "part", "roots": ["root"]}],
        "containers": [{"kind": "ordered", "value": {"id": "root", "kind": "timeline",
            "members": [member(2), member(3), member(4)]}}],
        "features": [step(2, json!({"kind": "sketch", "value": sketch_id(2)})),
            step(3, json!({"kind": "sketch", "value": sketch_id(3)})),
            step(4, operation.clone())],
        "sketches": [first, second], "sketch_entities": entities});
    super::super::ops::project(
        operation,
        &feature_id(4),
        &super::Plan::new(&design).unwrap(),
        &super::Sketches::new(&design),
        &super::Binder::new(&Value::Null),
    )
}

#[test]
fn points_in_two_sketches_of_one_plane_become_a_hole_for_each_sketch() {
    let (row, dependencies) =
        over_two_sketches(&two_sketch_hole(|_| {}), [8.0, 2.0], 10.0).unwrap();
    assert_eq!(row["kind"], "hole");
    // The step reads both sketches.
    assert_eq!(dependencies, [feature_id(2), feature_id(3)]);
    let [other] = row["value"]["additional_holes"]
        .as_array()
        .unwrap()
        .as_slice()
    else {
        panic!("one more hole for the second sketch");
    };
    assert_eq!(other["kind"], "hole");
    for (value, sketch, entity) in [(&row["value"], 2, 21), (&other["value"], 3, 31)] {
        assert_eq!(
            value["profile"],
            json!({"kind": "sketch_entities", "value": {"sketch": sketch_id(sketch),
                "entities": [format!("test:design:sketch-entity#{entity}")]}})
        );
        assert_eq!(value["direction"], xyz([0.0, 0.0, -1.0]));
        assert_eq!(value["shape"]["diameter"], 2.0);
        assert_eq!(value["extent"], json!({"kind": "blind", "length": 6.0}));
        assert!(value.get("face").is_none());
    }
    assert_eq!(other["value"]["shape"], row["value"]["shape"]);
}

#[test]
fn points_in_several_sketches_stop_without_proof_of_each_hole() {
    let refused = |change: &dyn Fn(&mut Value), at: [f64; 2], up: f64, reason: &str| {
        let why = over_two_sketches(&two_sketch_hole(change), at, up).unwrap_err();
        assert!(why.contains(reason), "{why}");
    };
    let apart = [8.0, 2.0];
    refused(&|_| {}, apart, 12.0, "not in one plane");
    // Closer than the head is wide, though the bores leave a wall.
    refused(&|_| {}, [5.0, 7.5], 10.0, "touch each other");
    refused(
        &|hole| {
            hole.as_object_mut().unwrap().remove("direction");
        },
        apart,
        10.0,
        "direction is not stated",
    );
    refused(
        &|hole| hole["extent"] = json!({"kind": "to_first"}),
        apart,
        10.0,
        "stated depth or a hole through all",
    );
    refused(
        &|hole| {
            hole["start"]["picks"]["value"][0]["target"]["value"]["entity"] = json!("xz_plane");
        },
        apart,
        10.0,
        "somewhere other than on their plane",
    );
    // A whole sketch beside a point of another keeps the earlier reason.
    refused(
        &|hole| {
            hole["positions"]["value"]["points"]["picks"]["value"][0] =
                json!({"target": {"kind": "sketch", "value": sketch_id(2)}});
        },
        apart,
        10.0,
        "its points lie in several sketches",
    );
}
