use super::*;

fn pick() -> Value {
    json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[{"target":{"kind":"face","value":"face"}}]}})
}
fn state() -> Value {
    json!({"id":"f:design-input","input_of":"f","faces":["face"],"bodies":["body"],"face_geometry":[{"face":"face","surface":{"kind":"plane","normal":{"x":0.0,"y":0.0,"z":1.0}},"reversed":false}]})
}
fn operands(family: &str) -> Value {
    match family {
        "shell" => {
            json!({"removed":pick(),"thickness":{"kind":"one_side","value":{"value":{"kind":"literal","value":2.0},"side":{"kind":"inside"}}},"faces":[]})
        }
        "offset" => {
            json!({"sets":[{"faces":pick(),"distance":{"kind":"literal","value":2.0}}],"result":{"kind":"move"}})
        }
        _ => {
            json!({"sets":[{"faces":pick(),"angle":{"kind":"one","value":{"kind":"literal","value":0.1}}}],"neutral":{"inputs":[{"reference":{"kind":"picks","value":pick()}}],"resolved":{"normal":{"x":0.0,"y":0.0,"z":1.0}}},"pull":{"resolved":{"x":0.0,"y":0.0,"z":1.0}}})
        }
    }
}
#[test]
fn shell_keeps_removed_faces_and_wall_side() {
    let design = json!({});
    let binder = Binder::new(&design);
    let (row, _) = project(
        "shell",
        &operands("shell"),
        "f",
        &[state()],
        false,
        None,
        &binder,
    )
    .unwrap();
    assert_eq!(row["value"]["thickness"], 2.0);
    assert_eq!(row["value"]["outward"], false);
    assert_eq!(
        row["value"]["removed_faces"]["value"]["state"],
        "f:design-input"
    );
}
#[test]
fn shell_admits_only_the_plain_one_wall_offset() {
    let design = json!({});
    let binder = Binder::new(&design);
    let mode = |mode: i64| json!({"fcstd:Mode":{"kind":"integer","value":{"kind":"literal","value":mode}}});
    let mut op = operands("shell");
    op["face_meeting"] = json!("neighbours");
    op["source_settings"] = mode(0);
    let (row, _) = project("shell", &op, "f", &[state()], false, None, &binder).unwrap();
    assert_eq!(row["value"]["outward"], false);
    for (value, name) in [(1, "Pipe"), (2, "RectoVerso")] {
        op["source_settings"] = mode(value);
        let reason = project("shell", &op, "f", &[state()], false, None, &binder).unwrap_err();
        assert!(reason.contains(name), "{reason}");
    }
}
#[test]
fn offset_keeps_signed_distance_in_move_face_row() {
    let design = json!({});
    let binder = Binder::new(&design);
    let (row, _) = project(
        "offset",
        &operands("offset"),
        "f",
        &[state()],
        false,
        None,
        &binder,
    )
    .unwrap();
    assert_eq!(row["kind"], "move_face");
    assert_eq!(
        row["value"]["motion"],
        json!({"kind":"offset","distance":2.0})
    );
}
#[test]
fn draft_keeps_neutral_face_and_angle() {
    let design = json!({});
    let binder = Binder::new(&design);
    let (row, _) = project(
        "draft",
        &operands("draft"),
        "f",
        &[state()],
        false,
        None,
        &binder,
    )
    .unwrap();
    assert_eq!(row["value"]["angle"], 0.1);
    assert_eq!(
        row["value"]["anchor"]["plane"]["value"]["faces"],
        json!(["face"])
    );
}
#[test]
fn missing_or_ambiguous_input_never_uses_final_geometry() {
    let design = json!({});
    let binder = Binder::new(&design);
    for family in ["shell", "draft", "offset"] {
        let missing_state = project(family, &operands(family), "f", &[], false, None, &binder);
        if family != "offset" {
            assert!(missing_state.is_err());
        } else {
            let (row, _) = missing_state.unwrap();
            let operand = if family == "shell" {
                "removed_faces"
            } else {
                "faces"
            };
            assert_eq!(row["value"][operand]["kind"], "unresolved");
            assert_eq!(row["value"][operand]["value"]["source"], pick());
        }
        assert!(project(
            family,
            &operands(family),
            "f",
            &[state(), state()],
            false,
            None,
            &binder
        )
        .is_err());
        let mut missing = state();
        missing["faces"] = json!([]);
        assert!(project(
            family,
            &operands(family),
            "f",
            &[missing],
            false,
            None,
            &binder
        )
        .is_err());
    }
}
#[test]
fn selections_reject_wrong_states_instances_duplicates_and_missing_members() {
    for selection in [
        json!({"at":{"kind":"result"},"picks":pick()["picks"]}),
        json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[{"target":{"kind":"face","value":"missing"}}]}}),
        json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[{"target":{"kind":"face","value":"face"},"instance":"other"}]}}),
        json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[pick()["picks"]["value"][0],pick()["picks"]["value"][0]]}}),
    ] {
        assert!(selection_ids(&selection, "face", &state(), "f").is_err());
    }
}
#[test]
fn unsupported_laws_remain_refusals() {
    let design = json!({});
    let binder = Binder::new(&design);
    for (family, key, value) in [
        ("shell", "face_meeting", json!("all")),
        ("shell", "faces", json!([{"faces":pick()}])),
        ("offset", "result", json!({"kind":"copy"})),
        ("offset", "sets", json!([])),
        (
            "draft",
            "sets",
            json!([{"faces":pick(),"angle":{"kind":"symmetric","value":{"kind":"literal","value":0.1}}}]),
        ),
        (
            "draft",
            "pull",
            json!({"resolved":{"x":1.0,"y":0.0,"z":0.0}}),
        ),
        ("draft", "neutral", json!({"inputs":[]})),
    ] {
        let mut op = operands(family);
        op[key] = value;
        assert!(
            project(family, &op, "f", &[state()], false, None, &binder).is_err(),
            "{family}/{key}"
        );
    }
}

#[test]
fn thin_curve_profile_uses_the_existing_extrusion_projection() {
    use crate::design_history::tests::{
        blind, design_only, extrude, feature, feature_id, new_body, square_sketch,
    };
    let mut operation = extrude(1, Some(blind(5.0)), new_body());
    operation["value"]["output"]["body"] = json!({"kind":"thin","thickness":{"kind":"symmetric","value":{"kind":"literal","value":1.0}}});
    operation["value"]["profile"] = json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[{"target":{"kind":"sketch_entity","value":"test:design:sketch-entity#10"}}]}});
    let ir = design_only(
        vec![feature(1, "Thin", operation.clone())],
        vec![square_sketch(1, 1)],
        None,
    );
    let design = serde_json::to_value(&ir.design).unwrap();
    let plan = super::super::Plan::new(&design).unwrap();
    let sketches = super::super::sketch::Sketches::new(&design);
    let binder = Binder::new(&design);
    let (row, _) =
        super::super::ops::project(&operation, &feature_id(1), &plan, &sketches, &binder).unwrap();
    assert_eq!(row["value"]["profile"]["value"]["kind"], "sketch_entities");
    operation["value"]["profile"]["picks"]["value"][0]["target"]["value"] = json!("missing");
    assert!(
        super::super::ops::project(&operation, &feature_id(1), &plan, &sketches, &binder).is_err()
    );
}

#[test]
fn thin_region_profile_is_resolved_as_a_solid_extrusion_resolves_it() {
    use crate::design_history::tests::{
        blind, design_only, extrude, feature, feature_id, new_body, square_sketch,
    };
    let mut operation = extrude(1, Some(blind(5.0)), new_body());
    let edges: Vec<_> = (10..14)
        .map(|i| json!({"entity": format!("test:design:sketch-entity#{i}")}))
        .collect();
    operation["value"]["profile"] = json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[{"target":{"kind":"sketch_region","value":{"sketch":"test:design:sketch#1","region":{"outer":edges,"holes":[]}}}}]}});
    let mut thin = operation.clone();
    thin["value"]["output"]["body"] = json!({"kind":"thin","thickness":{"kind":"symmetric","value":{"kind":"literal","value":1.0}}});
    let ir = design_only(
        vec![feature(1, "Thin", thin.clone())],
        vec![square_sketch(1, 1)],
        None,
    );
    let design = serde_json::to_value(&ir.design).unwrap();
    let plan = super::super::Plan::new(&design).unwrap();
    let sketches = super::super::sketch::Sketches::new(&design);
    let binder = Binder::new(&design);
    let project = |operation: &serde_json::Value| {
        super::super::ops::project(operation, &feature_id(1), &plan, &sketches, &binder)
            .unwrap()
            .0
    };
    assert_eq!(
        project(&thin)["value"]["profile"],
        project(&operation)["value"]["profile"]
    );
}

#[test]
fn a_thin_extrusion_settles_its_targets_as_a_solid_extrusion_does() {
    use crate::design_history::tests::{
        blind, design_only, extrude, feature, feature_id, new_body, square_sketch,
    };
    let mut operation = extrude(1, Some(blind(5.0)), new_body());
    operation["value"]["output"] = json!({
        "body":{"kind":"thin","thickness":{"kind":"symmetric",
            "value":{"kind":"literal","value":1.0}}},
        "boolean":{"kind":"apply","op":{"kind":"join"},"targets":{"kind":"selected",
            "at":{"kind":"input"},"picks":{"kind":"named","value":[{
                "target":{"kind":"native","value":{}},
                "native":{"codec":"test","value":{"kind":"integers","value":[1]}},
                "resolved":[{"kind":"body","value":"test:geometry:body#1"}]}]}}}});
    // A curve pick keeps the source's record of it.
    operation["value"]["profile"] = json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[{
        "target":{"kind":"sketch_entity","value":"test:design:sketch-entity#10"},
        "native":{"codec":"test","value":{"kind":"integers","value":[2]}}}]}});
    let ir = design_only(
        vec![feature(1, "Thin", operation.clone())],
        vec![square_sketch(1, 1)],
        None,
    );
    let design = serde_json::to_value(&ir.design).unwrap();
    let sketches = super::super::sketch::Sketches::new(&design);
    let binder = Binder::new(&design);
    let project = |bodies: &[&str]| {
        let mut plan = super::super::Plan::new(&design).unwrap();
        plan.input_topologies
            .push(json!({"id":"input","input_of":feature_id(1),"bodies":bodies}));
        super::super::ops::project(&operation, &feature_id(1), &plan, &sketches, &binder)
            .map(|(row, _)| row)
    };
    // Proven to be every body before the step.
    let row = project(&["test:geometry:body#1"]).unwrap();
    assert_eq!(row["value"]["every_input_body"], true);
    assert!(row["value"].get("targets").is_none());
    // Proven to be only one of them.
    let row = project(&["test:geometry:body#1", "test:geometry:body#2"]).unwrap();
    assert_eq!(
        row["value"]["targets"]["value"]["bodies"],
        json!(["test:geometry:body#1"])
    );
    // Not a body of the input.
    assert!(project(&["test:geometry:body#2", "test:geometry:body#3"]).is_err());
}

#[test]
fn a_thin_ring_sketch_stays_a_whole_sketch_and_no_loop_becomes_a_hole() {
    use crate::design_history::tests::{
        blind, design_only, extrude, feature, feature_id, new_body, sketch_id, square_sketch,
    };
    // A 10 mm square around a circle of radius 2 mm, taken as one whole sketch.
    let (sketch, mut entities) = square_sketch(1, 1);
    let mut circle = entities[0].clone();
    circle["id"] = json!("test:design:sketch-entity#1ring");
    circle["definition"]["value"] =
        json!({"kind":"circle","value":{"center":{"u":5.0,"v":5.0},"radius":2.0}});
    entities.push(circle);
    let wall = json!({"kind":"literal","value":1.0});
    for thickness in [
        json!({"kind":"one_side","value":{"side":{"kind":"outside"},"value":wall}}),
        json!({"kind":"one_side","value":{"side":{"kind":"inside"},"value":wall}}),
        json!({"kind":"symmetric","value":wall}),
        json!({"kind":"offsets","value":{"inside":wall,"outside":wall}}),
    ] {
        let mut operation = extrude(1, Some(blind(5.0)), new_body());
        operation["value"]["output"]["body"] = json!({"kind":"thin","thickness":thickness});
        let ir = design_only(
            vec![feature(1, "Thin", operation.clone())],
            vec![(sketch.clone(), entities.clone())],
            None,
        );
        let design = serde_json::to_value(&ir.design).unwrap();
        let plan = super::super::Plan::new(&design).unwrap();
        let sketches = super::super::sketch::Sketches::new(&design);
        let binder = Binder::new(&design);
        let (row, _) =
            super::super::ops::project(&operation, &feature_id(1), &plan, &sketches, &binder)
                .unwrap();
        // The row names the sketch, not regions: a region would state the circle as a hole.
        assert_eq!(
            row["value"]["profile"],
            json!({"kind":"planar","value":{"kind":"sketch","value":sketch_id(1)}}),
            "{thickness}"
        );
    }
}

#[test]
fn independently_stated_pull_is_not_an_implicit_neutral_normal() {
    let mut op = operands("draft");
    op["pull"] =
        json!({"inputs":[],"after":[],"resolved_in":{},"resolved":{"x":0.0,"y":0.0,"z":1.0}});
    assert!(project(
        "draft",
        &op,
        "f",
        &[state()],
        false,
        None,
        &Binder::new(&json!({}))
    )
    .unwrap_err()
    .contains("a pull direction of its own"));
}

#[test]
fn resolved_draft_faces_keep_input_membership_checks() {
    let mut op = operands("draft");
    let selection = json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[{
        "target":{"kind":"feature_result","value":"test:design:feature#1"},
        "resolved":[{"kind":"face","value":"face"}]}]}});
    op["sets"][0]["faces"] = selection.clone();
    op["neutral"]["inputs"][0]["reference"]["value"] = selection;
    assert!(project(
        "draft",
        &op,
        "f",
        &[state()],
        false,
        None,
        &Binder::new(&json!({}))
    )
    .is_ok());
    let mut state = state();
    state["faces"] = json!([]);
    assert!(project(
        "draft",
        &op,
        "f",
        &[state],
        false,
        None,
        &Binder::new(&json!({}))
    )
    .is_err());
}

#[test]
fn symmetric_shell_keeps_the_whole_thickness_on_both_sides() {
    let design = json!({});
    let binder = Binder::new(&design);
    let mut op = operands("shell");
    op["thickness"] = json!({"kind":"symmetric","value":{"kind":"literal","value":2.0}});
    let (row, _) = project("shell", &op, "f", &[state()], false, None, &binder).unwrap();
    assert_eq!(row["value"]["mode"], "both_sides");
    assert_eq!(row["value"]["thickness"], 2.0);
    assert!(row["value"].get("outward").is_none());
}

#[test]
fn shell_equal_face_thickness_still_requires_proven_faces() {
    let design = json!({});
    let binder = Binder::new(&design);
    let mut op = operands("shell");
    op["faces"] = json!([{"faces":pick(),"thickness":{"kind":"literal","value":2.0}}]);
    let (row, _) = project("shell", &op, "f", &[state()], false, None, &binder).unwrap();
    assert_eq!(row["value"]["thickness"], 2.0);
    op["faces"][0]["thickness"]["value"] = json!(3.0);
    assert_eq!(
        project("shell", &op, "f", &[state()], false, None, &binder).unwrap_err(),
        "variable shell thickness is not supported yet"
    );
    op["faces"][0]["thickness"]["value"] = json!(2.0);
    op["faces"][0]["faces"]["picks"]["value"][0]["target"]["value"] = json!("missing");
    assert!(project("shell", &op, "f", &[state()], false, None, &binder).is_err());
}

#[test]
fn offset_missing_input_topology_keeps_distance_and_operand() {
    let design = json!({});
    let binder = Binder::new(&design);
    let (row, _) = project(
        "offset",
        &operands("offset"),
        "f",
        &[],
        false,
        None,
        &binder,
    )
    .unwrap();
    assert_eq!(row["kind"], "move_face");
    assert_eq!(
        row["value"]["motion"],
        json!({"kind":"offset","distance":2.0})
    );
    assert_eq!(row["value"]["faces"]["kind"], "unresolved");
    assert_eq!(row["value"]["faces"]["value"]["source"], pick());
}

/// A shell whose removed face keeps its source name, its resolved identity and a witness.
fn native_shell(witness: Value) -> Result<(Value, Vec<String>), String> {
    let design = json!({});
    let binder = Binder::new(&design);
    let mut state = state();
    state["face_geometry"][0]["surface"]["origin"] = json!({"x":0.0,"y":0.0,"z":2.0});
    let mut op = operands("shell");
    op["removed"]["picks"]["value"] = json!([{
        "target":{"kind":"native","value":{"within":{"kind":"feature","value":"earlier"}}},
        "native":{"codec":"onshape","value":{"kind":"text","value":"opening"}},
        "resolved":[{"kind":"face","value":"face"}],
        "witness":witness
    }]);
    project("shell", &op, "f", &[state], false, None, &binder)
}

#[test]
fn shell_takes_a_native_face_whose_witness_point_and_normal_lie_on_it() {
    for (x, normal) in [(0.0, 1.0), (7.0, 1.0), (0.0, -1.0)] {
        let (row, _) = native_shell(json!({
            "curves":[],
            "point":{"x":x,"y":0.0,"z":2.0},
            "direction":{"x":0.0,"y":0.0,"z":normal}
        }))
        .unwrap();
        assert_eq!(
            row["value"]["removed_faces"]["value"]["faces"],
            json!(["face"])
        );
    }
}

#[test]
fn shell_refuses_a_native_face_whose_witness_describes_another_plane() {
    for (point, direction) in [
        ([0.0, 0.0, 3.0], [0.0, 0.0, 1.0]),
        ([0.0, 0.0, 2.0], [1.0, 0.0, 0.0]),
    ] {
        let vector = |v: [f64; 3]| json!({"x":v[0],"y":v[1],"z":v[2]});
        assert!(native_shell(json!({
            "curves":[],"point":vector(point),"direction":vector(direction)
        }))
        .is_err());
    }
}

fn recorded(mut pick_fields: Value) -> Value {
    let fields = pick_fields.as_object_mut().unwrap();
    fields.insert("target".into(), json!({"kind":"native","value":{}}));
    fields.insert(
        "native".into(),
        json!({"codec":"synthetic","value":{"kind":"integers","value":[7]}}),
    );
    json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[pick_fields]}})
}
fn with_faces(family: &str, faces: &Value) -> Value {
    let mut op = operands(family);
    let slot = match family {
        "shell" => op.get_mut("removed"),
        _ => op.pointer_mut("/sets/0/faces"),
    };
    *slot.unwrap() = faces.clone();
    op
}
#[test]
fn a_face_pick_may_state_its_source_record_beside_the_resolved_face() {
    let design = json!({});
    let binder = Binder::new(&design);
    let surface = state()["face_geometry"][0]["surface"].clone();
    for picked in [
        recorded(
            json!({"resolved":[{"kind":"face","value":"face"}],"witness":{"surface":surface}}),
        ),
        recorded(json!({"resolved":[{"kind":"face","value":"face"}]})),
        recorded(json!({"witness":{"surface":surface}})),
    ] {
        for family in ["shell", "offset", "draft"] {
            let expected = project(
                family,
                &operands(family),
                "f",
                &[state()],
                false,
                None,
                &binder,
            )
            .unwrap();
            let row = project(
                family,
                &with_faces(family, &picked),
                "f",
                &[state()],
                false,
                None,
                &binder,
            );
            assert_eq!(row.unwrap(), expected, "{family}");
        }
    }
}
#[test]
fn a_source_record_alone_never_names_a_face() {
    let design = json!({});
    let binder = Binder::new(&design);
    let surface = state()["face_geometry"][0]["surface"].clone();
    let mut twins = state();
    twins["faces"] = json!(["face", "twin"]);
    twins["face_geometry"] = json!([
        {"face":"face","surface":surface,"reversed":false},
        {"face":"twin","surface":surface,"reversed":false}
    ]);
    let other = json!({"kind":"plane","normal":{"x":1.0,"y":0.0,"z":0.0}});
    for (picked, input) in [
        (recorded(json!({})), state()),
        (
            recorded(json!({"resolved":[{"kind":"face","value":"later"}]})),
            state(),
        ),
        (recorded(json!({"witness":{"surface":other}})), state()),
        (recorded(json!({"witness":{"surface":surface}})), twins),
    ] {
        for family in ["shell", "offset"] {
            let refused = project(
                family,
                &with_faces(family, &picked),
                "f",
                std::slice::from_ref(&input),
                false,
                None,
                &binder,
            )
            .unwrap_err();
            assert!(
                refused.contains("neither a resolved input face"),
                "{refused}"
            );
        }
    }
    let mut twice = recorded(json!({"resolved":[{"kind":"face","value":"face"}]}));
    let picks = twice["picks"]["value"].as_array_mut().unwrap();
    picks.push(picks[0].clone());
    let refused = project(
        "shell",
        &with_faces("shell", &twice),
        "f",
        &[state()],
        false,
        None,
        &binder,
    )
    .unwrap_err();
    assert!(refused.contains("not unique members"), "{refused}");
}
#[test]
fn a_shell_body_pick_needs_its_resolved_input_body() {
    let design = json!({});
    let binder = Binder::new(&design);
    let mut op = operands("shell");
    op["bodies"] = recorded(json!({"resolved":[{"kind":"body","value":"body"}]}));
    let (row, _) = project("shell", &op, "f", &[state()], false, None, &binder).unwrap();
    assert_eq!(
        row["value"]["bodies"],
        json!({"kind":"bodies","value":["body"]})
    );
    for unproven in [
        json!({}),
        json!({"resolved":[{"kind":"body","value":"later"}]}),
    ] {
        op["bodies"] = recorded(unproven);
        assert!(project("shell", &op, "f", &[state()], false, None, &binder).is_err());
    }
}

/// The surface moved out along its normal, stated from another origin as a source would.
fn offset_surface(surface: &Value, distance: f64) -> Value {
    let mut offset = surface.clone();
    if surface["kind"] == "cylinder" {
        offset["radius"] = json!(surface["radius"].as_f64().unwrap() + distance);
        offset["origin"]["z"] = json!(5.);
        offset["axis"]["z"] = json!(-1.);
        return offset;
    }
    let normal = super::super::json::vector(&surface["normal"]).unwrap();
    let mut origin = super::super::json::vector(&surface["origin"]).unwrap();
    for (i, n) in normal.iter().enumerate() {
        origin[i] += n * distance + if *n == 0. { 3. } else { 1e-10 };
    }
    offset["origin"] = super::super::json::xyz(origin);
    offset
}

// Synthetic analytic boxes and a cylinder; coordinates have no external origin.
fn shell_geometry(cylinder: bool, removed: usize, outward: bool) -> (Value, Value) {
    let surfaces = if cylinder {
        vec![
            json!({"kind":"cylinder","origin":{"x":0.,"y":0.,"z":0.},"axis":{"x":0.,"y":0.,"z":1.},"radius":8.}),
            json!({"kind":"plane","origin":{"x":0.,"y":0.,"z":0.},"normal":{"x":0.,"y":0.,"z":-1.}}),
            json!({"kind":"plane","origin":{"x":0.,"y":0.,"z":12.},"normal":{"x":0.,"y":0.,"z":1.}}),
        ]
    } else {
        (0..3).flat_map(|axis| [-1., 1.].map(move |sign| {
            let mut normal = [0.; 3]; normal[axis] = sign;
            let mut origin = [0.; 3]; origin[axis] = sign * 8.;
            json!({"kind":"plane","origin":super::super::json::xyz(origin),"normal":super::super::json::xyz(normal)})
        })).collect()
    };
    let faces: Vec<_> = (0..surfaces.len())
        .map(|i| json!(format!("face{i}")))
        .collect();
    let before: Vec<_> = surfaces
        .iter()
        .zip(&faces)
        .map(|(surface, face)| json!({"face":face,"surface":surface,"reversed":false}))
        .collect();
    let mut after = Vec::new();
    for (i, surface) in surfaces.iter().enumerate() {
        if i >= surfaces.len() - removed {
            continue;
        }
        after.push(json!({"face":format!("old{i}"),"surface":surface,"reversed":outward}));
        after.push(json!({"face":format!("new{i}"),"surface":offset_surface(surface, if outward {2.} else {-2.}),"reversed":!outward}));
    }
    let result_faces: Vec<_> = after.iter().map(|g| g["face"].clone()).collect();
    let result = json!({"bodies":["body"],"faces":result_faces,"face_geometry":after});
    let state = json!({"id":"f:design-input","input_of":"f","shell_complete":true,"bodies":["body"],"faces":faces,"face_geometry":before,"shell_result":result});
    let mut op = operands("shell");
    op["thickness"]["value"]["side"] =
        json!({"kind":"native","value":"source side not established"});
    op["removed"]["picks"]["value"] = json!(faces
        .iter()
        .skip(faces.len() - removed)
        .map(|f| json!({"target":{"kind":"face","value":f}}))
        .collect::<Vec<_>>());
    (state, op)
}

#[test]
fn shell_proves_box_inside_outside_cylinder_two_removed_and_closed() {
    for (cylinder, removed, outward) in [
        (false, 1, false),
        (false, 1, true),
        (true, 1, false),
        (true, 1, true),
        (false, 2, false),
        (false, 0, false),
    ] {
        let (state, op) = shell_geometry(cylinder, removed, outward);
        let (row, _) = project(
            "shell",
            &op,
            "f",
            &[state],
            false,
            None,
            &Binder::new(&json!({})),
        )
        .unwrap();
        assert_eq!(row["value"]["outward"], outward);
    }
}

#[test]
fn shell_refuses_neither_missing_partial_and_conflicting_walls() {
    let (state, op) = shell_geometry(false, 1, false);
    for mode in 0..4 {
        let mut state = state.clone();
        match mode {
            0 => {
                state.as_object_mut().unwrap().remove("shell_result");
            }
            1 => state["shell_result"]["face_geometry"][1]["surface"]["origin"]["x"] = json!(50.),
            2 => state["shell_complete"] = json!(false),
            _ => state["shell_result"]["face_geometry"][1]["reversed"] = json!(false),
        }
        assert!(project(
            "shell",
            &op,
            "f",
            &[state],
            false,
            None,
            &Binder::new(&json!({}))
        )
        .is_err());
    }
}

#[test]
fn shell_absent_side_can_be_proven_but_directional_rules_cannot() {
    let (state, mut op) = shell_geometry(false, 1, false);
    op["thickness"]["value"]
        .as_object_mut()
        .unwrap()
        .remove("side");
    assert!(project(
        "shell",
        &op,
        "f",
        std::slice::from_ref(&state),
        false,
        None,
        &Binder::new(&json!({}))
    )
    .is_ok());
    for side in ["left", "right", "unresolved"] {
        op["thickness"]["value"]["side"] = json!({"kind":side});
        assert!(project(
            "shell",
            &op,
            "f",
            std::slice::from_ref(&state),
            false,
            None,
            &Binder::new(&json!({}))
        )
        .is_err());
    }
}

#[test]
fn shell_side_holds_for_slanted_walls_and_for_a_rounding_that_vanishes() {
    let h = 0.5_f64.sqrt();
    let plane = |face: &str, n: [f64; 3], d: f64, reversed: bool| {
        json!({"face":face,"reversed":reversed,"surface":{"kind":"plane",
            "origin":super::super::json::xyz(n.map(|x| x * d)),"normal":super::super::json::xyz(n)}})
    };
    let round = |face: &str, r: f64, reversed: bool| {
        json!({"face":face,"reversed":reversed,"surface":{"kind":"cylinder","radius":r,
            "origin":{"x":0.,"y":0.,"z":0.},"axis":{"x":0.,"y":0.,"z":1.}}})
    };
    for (radius, inner) in [(5., true), (1.5, false)] {
        let before = vec![
            plane("slant", [h, h, 0.], 9., false),
            plane("side", [-1., 0., 0.], 9., false),
            round("round", radius, false),
            plane("open", [0., 0., 1.], 4., false),
        ];
        let mut after = before.clone();
        after.push(plane("slant2", [h, h, 0.], 7., true));
        after.push(plane("side2", [-1., 0., 0.], 7., true));
        if inner {
            after.push(round("round2", radius - 2., true));
        }
        let names = |rows: &[Value]| rows.iter().map(|g| g["face"].clone()).collect::<Vec<_>>();
        let state = json!({"id":"f:design-input","input_of":"f","shell_complete":true,
            "bodies":["body"],"faces":names(&before),"face_geometry":before,
            "shell_result":{"bodies":["body"],"faces":names(&after),"face_geometry":after}});
        let removed = json!({"value":{"faces":["open"]}});
        assert_eq!(shell_side(&state, &removed, 2.), Ok(false));
        assert!(shell_side(&state, &removed, 2.5).is_err());
    }
}

fn explicit_rule(propagation: Option<Value>, excluded: Value) -> Value {
    let mut term = json!({"rule":{"kind":"explicit"},"seeds":[{
        "target":{"kind":"native","value":{}},
        "native":{"codec":"test","value":{"kind":"integers","value":[3]}},
        "resolved":[{"kind":"face","value":"face"}]}]});
    if let Some(propagation) = propagation {
        term["propagation"] = propagation;
    }
    json!({"at":{"kind":"input"},"picks":{"kind":"rule","value":{"terms":[term],"excluded":excluded}}})
}

#[test]
fn an_explicit_rule_of_named_seeds_selects_exactly_its_resolved_faces() {
    for propagation in [None, Some(json!({"kind":"off"}))] {
        let rule = explicit_rule(propagation, json!([]));
        let ids = selection_ids(&rule, "face", &state(), "f").unwrap();
        assert_eq!(ids["value"]["faces"], json!(["face"]));
    }
}

#[test]
fn the_source_record_of_a_whole_selection_does_not_hide_its_proven_picks() {
    let mut rule = explicit_rule(None, json!([]));
    rule["native"] = json!({"codec":"test","value":{"kind":"integers","value":[9]}});
    let ids = selection_ids(&rule, "face", &state(), "f").unwrap();
    assert_eq!(ids["value"]["faces"], json!(["face"]));
}

#[test]
fn a_rule_that_grows_or_excludes_picks_is_still_not_resolved() {
    for rule in [
        explicit_rule(Some(json!({"kind":"tangent"})), json!([])),
        explicit_rule(None, json!([{"kind":"face","value":"x"}])),
    ] {
        let why = selection_ids(&rule, "face", &state(), "f").unwrap_err();
        assert!(why.contains("not completely resolved"), "{why}");
    }
    let mut rule = explicit_rule(None, json!([]));
    rule["picks"]["value"]["terms"][0]["rule"] = json!({"kind":"all"});
    assert!(selection_ids(&rule, "face", &state(), "f").is_err());
}

#[test]
fn a_native_seed_without_a_resolved_face_is_refused() {
    let mut rule = explicit_rule(None, json!([]));
    rule["picks"]["value"]["terms"][0]["seeds"][0]
        .as_object_mut()
        .unwrap()
        .remove("resolved");
    assert!(selection_ids(&rule, "face", &state(), "f").is_err());
}

/// A shell of a face that only its producing extrude and its surface name.
fn produced(change: impl FnOnce(&mut Value)) -> Result<(Value, Vec<String>), String> {
    let mut op = operands("shell");
    op["removed"] = json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[{
        "target":{"kind":"entity","value":{"kind":"generated","value":{"kind":"face","feature":"block"}}},
        "native":{"codec":"test","value":{"kind":"integers","value":[7]}},
        "witness":{"surface":{"kind":"plane","origin":{"x":0.0,"y":0.0,"z":4.0},
            "normal":{"x":0.0,"y":0.0,"z":1.0}}}}]}});
    change(&mut op);
    let design = json!({});
    let block = Producer {
        id: "block",
        trim: Some((0.0, false)),
    };
    project(
        "shell",
        &op,
        "f",
        &[],
        false,
        Some(&block),
        &Binder::new(&design),
    )
}

#[test]
fn a_face_named_by_its_extrude_keeps_its_stated_surface() {
    let (row, dependencies) = produced(|_| {}).unwrap();
    let faces = &row["value"]["removed_faces"];
    assert_eq!(faces["kind"], "produced");
    assert_eq!(faces["value"]["feature"], "block");
    assert_eq!(faces["value"]["surfaces"][0]["origin"]["z"], 4.0);
    assert_eq!(dependencies, ["block"]);
}

#[test]
fn a_face_that_its_name_and_surface_do_not_settle_is_refused() {
    let name = "/removed/picks/value/0/target/value/value";
    for (pointer, value) in [
        (format!("{name}/feature"), json!("other")),
        (format!("{name}/kind"), json!("edge")),
        ("/removed/at/kind".into(), json!("current")),
        ("/removed/picks/kind".into(), json!("unread")),
        ("/removed/picks/value/0/witness".into(), json!({})),
        ("/thickness/value/side".into(), Value::Null),
        ("/thickness/value/value".into(), Value::Null),
    ] {
        let result = produced(|op| *op.pointer_mut(&pointer).unwrap() = value.clone());
        assert!(result.is_err(), "{pointer}");
    }
    let indexed = produced(|op| op.pointer_mut(name).unwrap()["index"] = json!(0));
    assert!(indexed.is_err());
    assert_eq!(
        project(
            "shell",
            &operands("shell"),
            "f",
            &[],
            false,
            None,
            &Binder::new(&json!({}))
        )
        .unwrap_err(),
        "shell requires faces from its own input topology"
    );
}

#[test]
fn only_solidworks_carries_an_unstated_shell_direction() {
    let design = json!({});
    let binder = Binder::new(&design);
    let mut op = operands("shell");
    op["thickness"]["value"]["side"] = json!({"kind":"native","value":"unresolved"});
    let mut input = state();
    input["input_of"] = json!("sldprt:design:feature#shell");
    let (row, _) = project(
        "shell",
        &op,
        "sldprt:design:feature#shell",
        &[input],
        false,
        None,
        &binder,
    )
    .unwrap();
    assert_eq!(row["value"]["direction_unstated"], true);
    assert!(row["value"]["outward"].is_null());
    assert_eq!(
        project("shell", &op, "f", &[state()], false, None, &binder).unwrap_err(),
        "its shell input surfaces are incomplete"
    );
}

#[test]
fn a_named_face_is_refused_when_a_blend_before_the_shell_has_an_unread_size() {
    let selection = json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[{
        "target":{"kind":"entity","value":{"kind":"generated","value":{"kind":"face","feature":"block"}}},
        "witness":{"surface":{"kind":"plane","origin":{"x":0.0,"y":0.0,"z":4.0},
            "normal":{"x":0.0,"y":0.0,"z":1.0}}}}]}});
    let mut op = operands("shell");
    op["removed"] = selection;
    let block = Producer {
        id: "block",
        trim: None,
    };
    let why = project(
        "shell",
        &op,
        "f",
        &[],
        false,
        Some(&block),
        &Binder::new(&json!({})),
    )
    .unwrap_err();
    assert!(why.contains("a size that is not read"), "{why}");
}

#[test]
fn without_stored_states_a_plane_decides_and_a_curved_face_takes_its_extrude() {
    let shell = |surface: Value| {
        let mut op = operands("shell");
        op["removed"] = json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[{
            "target":{"kind":"entity","value":{"kind":"generated",
                "value":{"kind":"face","feature":"block"}}},
            "witness":{"surface":surface}}]}});
        op
    };
    let plane = shell(json!({"kind":"plane","origin":{"x":0.0,"y":0.0,"z":4.0},
        "normal":{"x":0.0,"y":0.0,"z":1.0}}));
    let cylinder = shell(json!({"kind":"cylinder","origin":{"x":0.0,"y":0.0,"z":0.0},
        "axis":{"x":0.0,"y":0.0,"z":1.0},"radius":2.0}));
    let block = Producer {
        id: "block",
        trim: Some((0.0, false)),
    };
    let read = |op: &Value, producer: Option<&Producer<'_>>| {
        let design = json!({});
        project("shell", op, "f", &[], true, producer, &Binder::new(&design))
    };
    let (row, _) = read(&plane, Some(&block)).unwrap();
    assert_eq!(row["value"]["removed_faces"]["kind"], "carrier_face");
    let (row, _) = read(&cylinder, Some(&block)).unwrap();
    assert_eq!(row["value"]["removed_faces"]["kind"], "produced");
    assert!(read(&cylinder, None)
        .unwrap_err()
        .contains("only a curved surface"));

    // A Creo face takes its extrude first, and keeps its plane beside it.
    let design = json!({});
    let (row, dependencies) = project(
        "shell",
        &plane,
        "creo:model:feature#2",
        &[],
        true,
        Some(&block),
        &Binder::new(&design),
    )
    .unwrap();
    assert_eq!(row["value"]["removed_faces"]["kind"], "produced");
    assert_eq!(
        row["value"]["removed_faces"]["value"]["carrier"]["kind"],
        "carrier_face"
    );
    assert_eq!(dependencies, ["block"]);
}

/// An open box input: two parallel faces 10 mm apart and one cylinder, each with the plane
/// or axis that its surface states.
fn box_state() -> Value {
    let up = json!({"x":0.0,"y":0.0,"z":1.0});
    let plane = |z: f64| json!({"kind":"plane","origin":{"x":0.0,"y":0.0,"z":z},"normal":up.clone(),"u_axis":{"x":1.0,"y":0.0,"z":0.0}});
    json!({"id":"f:design-input","input_of":"f","faces":["low","top","round"],"bodies":["body"],"face_geometry":[
        {"face":"low","surface":plane(0.0),"reversed":true},
        {"face":"top","surface":plane(10.0),"reversed":false},
        {"face":"round","surface":{"kind":"cylinder","origin":{"x":5.0,"y":5.0,"z":0.0},"axis":up.clone(),"ref_direction":{"x":1.0,"y":0.0,"z":0.0},"radius":2.0},"reversed":false}]})
}

fn named(point: [f64; 3], direction: [f64; 3]) -> Value {
    let xyz = |v: [f64; 3]| json!({"x":v[0],"y":v[1],"z":v[2]});
    json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[{
        "target":{"kind":"native","value":{}},
        "native":{"codec":"onshape","value":{"kind":"text","value":"JHO"}},
        "witness":{"point":xyz(point),"direction":xyz(direction)}}]}})
}

#[test]
fn a_native_face_pick_is_the_one_face_its_witness_lies_on() {
    for (point, direction, face) in [
        ([3.0, 4.0, 10.0], [0.0, 0.0, 1.0], "top"),
        ([0.0, 0.0, 0.0], [0.0, 0.0, -1.0], "low"),
        ([5.0, 5.0, 7.0], [0.0, 0.0, 1.0], "round"),
    ] {
        let row = selection_ids(&named(point, direction), "face", &box_state(), "f").unwrap();
        assert_eq!(row["value"]["faces"], json!([face]));
    }
}

#[test]
fn a_native_face_pick_without_one_proven_face_is_refused() {
    for point in [[0.0, 0.0, 4.0], [1.0, 0.0, 10.5]] {
        assert!(
            selection_ids(&named(point, [0.0, 0.0, 1.0]), "face", &box_state(), "f")
                .unwrap_err()
                .contains("matches no face")
        );
    }
    let mut twice = box_state();
    let copy = twice["face_geometry"][1].clone();
    twice["face_geometry"][0] = copy;
    twice["face_geometry"][0]["face"] = json!("low");
    assert!(selection_ids(
        &named([0.0, 0.0, 10.0], [0.0, 0.0, 1.0]),
        "face",
        &twice,
        "f"
    )
    .unwrap_err()
    .contains("more than one"));
    // A second face on the plane or axis that the state could not sample may be the one meant.
    let mut beside = box_state();
    for (face, point) in [(1, [0.0, 0.0, 10.0]), (2, [5.0, 5.0, 7.0])] {
        beside["unsampled_faces"] =
            json!([{"face":"hidden","surface":beside["face_geometry"][face]["surface"]}]);
        assert!(
            selection_ids(&named(point, [0.0, 0.0, 1.0]), "face", &beside, "f")
                .unwrap_err()
                .contains("could not be sampled")
        );
        assert!(selection_ids(&named([0.0; 3], [0.0, 0.0, 1.0]), "face", &beside, "f").is_ok());
    }
    let mut bare = named([0.0, 0.0, 10.0], [0.0, 0.0, 1.0]);
    bare["picks"]["value"][0]
        .as_object_mut()
        .unwrap()
        .remove("witness");
    assert!(selection_ids(&bare, "face", &box_state(), "f")
        .unwrap_err()
        .contains("neither a resolved input face"));
}

#[test]
fn a_shell_that_leaves_out_an_open_face_is_refused() {
    let shell = |target: &str| {
        json!({"id": "f", "unstated": "members", "definition": {"operation": {"kind": "shell",
            "value": {"removed": {"at": {"kind": "input"}, "picks": {"kind": "named",
                "value": [{"target": {"kind": target, "value": {}}}]}}}}}})
    };
    let reason = super::super::unsupported_envelope(&shell("native")).unwrap();
    assert!(reason.contains("open faces"), "{reason}");
    assert!(super::super::unsupported_envelope(&shell("entity")).is_none());
    let mut whole = shell("native");
    whole.as_object_mut().unwrap().remove("unstated");
    assert!(super::super::unsupported_envelope(&whole).is_none());
}
