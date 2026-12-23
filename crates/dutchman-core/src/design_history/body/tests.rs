use super::*;

#[test]
fn boolean_disposition_is_preserved() {
    for (disposition, keep) in [("kept", true), ("consumed", false)] {
        let op = json!({"kind":"combine","value":{"tools_after":disposition,"op":{"kind":"cut"},"native_options":{},"source_settings":{}}});
        let mapped = normalize(&op).unwrap();
        assert_eq!(mapped.pointer("/value/keep_tools"), Some(&json!(keep)));
        assert_eq!(mapped.pointer("/value/op"), Some(&json!("cut")));
    }
}
#[test]
fn boolean_options_cannot_disappear() {
    for (key, value) in [
        ("tools_after", json!("absorbed")),
        ("new_component", json!({"occurrence":"synthetic"})),
        ("native_options", json!({"unknown":true})),
    ] {
        let mut op = json!({"kind":"combine","value":{"tools_after":"kept","native_options":{},"source_settings":{}}});
        op["value"][key] = value;
        assert!(normalize(&op).is_err());
    }
}
#[test]
fn an_unknown_setting_stops_a_split_but_not_a_boolean() {
    let mut op = json!({"kind":"split","value":{"native_options":{},"source_settings":{"unknown":true},
        "mode":{"kind":"mutual"}}});
    assert_eq!(
        normalize(&op).unwrap_err(),
        "split source_settings is not supported yet: unknown"
    );
    op["value"]["source_settings"] = json!({});
    op["value"]["native_options"] = json!({"unknown":true});
    assert!(normalize(&op).unwrap_err().contains("native_options"));
    let boolean = json!({"kind":"combine","value":{"tools_after":"kept","op":{"kind":"cut"},
        "native_options":{},"source_settings":{"unknown":true}}});
    assert!(normalize(&boolean).is_ok());
}
#[test]
fn unresolved_motion_is_refused() {
    assert!(motion(&json!({"steps":[]})).is_err());
    assert!(motion(&json!({"steps":[{"kind":"scale","value":{}}]})).is_err());
}
#[test]
fn an_incomplete_motion_names_the_missing_part() {
    let known = json!({"resolved":{"x":0.0,"y":0.0,"z":0.0}});
    let up = json!({"resolved":{"x":0.0,"y":0.0,"z":1.0}});
    for (step, missing) in [
        (
            json!({"kind":"translate","value":{"distance":{"kind":"literal","value":7}}}),
            "the direction",
        ),
        (
            json!({"kind":"translate","value":{"direction":up}}),
            "distance",
        ),
        (
            json!({"kind":"point_to_point","value":{"from":{},"to":known}}),
            "the start point",
        ),
        (
            json!({"kind":"point_to_point","value":{"from":known}}),
            "the end point",
        ),
        (
            json!({"kind":"components","value":{"delta":[]}}),
            "the frame",
        ),
        (
            json!({"kind":"rotate","value":{"angle":{"kind":"literal","value":1}}}),
            "the axis",
        ),
    ] {
        let reason = motion(&json!({"steps":[step]})).unwrap_err();
        assert!(reason.contains(missing), "{reason}");
    }
}
#[test]
fn translation_preserves_coordinates() {
    let (delta, rotation) = motion(&json!({"steps":[{"kind":"translate","value":{"direction":{"resolved":[0,1,0]},"distance":{"kind":"literal","value":7}}}]})).unwrap();
    assert_eq!(delta, [0.0, 7.0, 0.0]);
    assert!(rotation.is_none());
}
/// A stored placement as cadmpeg states a Fusion Move: one fixed step and the same matrix as
/// the result of the steps.
fn fixed(matrix: &Value) -> Value {
    json!({"steps":[{"kind":"fixed","value":matrix}],"resolved":matrix})
}

#[test]
fn a_fixed_translation_keeps_its_stored_coordinates() {
    let matrix = json!([
        [1.0, 0.0, 0.0, 12.3],
        [0.0, 1.0, 0.0, -4.7],
        [0.0, 0.0, 1.0, 0.0]
    ]);
    let (delta, rotation) = motion(&fixed(&matrix)).unwrap();
    assert_eq!(delta, [12.3, -4.7, 0.0]);
    assert!(rotation.is_none());
}

#[test]
fn a_fixed_turn_becomes_an_axis_an_angle_and_the_translation_after_it() {
    let (sin, cos) = 0.3_f64.sin_cos();
    let turns = [
        // A quarter turn, half turns about an axis and between two axes, and a small one.
        (
            json!([[0, -1, 0, 5], [1, 0, 0, 6], [0, 0, 1, 7]]),
            std::f64::consts::FRAC_PI_2,
        ),
        (
            json!([[1, 0, 0, 5], [0, -1, 0, 6], [0, 0, -1, 7]]),
            std::f64::consts::PI,
        ),
        (
            json!([[0, 1, 0, 5], [1, 0, 0, 6], [0, 0, -1, 7]]),
            std::f64::consts::PI,
        ),
        (
            json!([[cos, 0, sin, 5], [0, 1, 0, 6], [-sin, 0, cos, 7]]),
            0.3,
        ),
        (
            json!([[-cos, 0, sin, 5], [0, 1, 0, 6], [-sin, 0, -cos, 7]]),
            std::f64::consts::PI - 0.3,
        ),
    ];
    for (matrix, angle) in turns {
        let (delta, rotation) = motion(&fixed(&matrix)).unwrap();
        assert_eq!(delta, [5.0, 6.0, 7.0], "{matrix}");
        let rotation = rotation.unwrap();
        assert_eq!(rotation["origin"], xyz([0.0; 3]));
        assert!((rotation["angle"].as_f64().unwrap() - angle).abs() < 1e-9);
        // Axis and angle together say the same turn as the matrix, sign included.
        let written = turned(
            [0.0; 3],
            vector(&rotation["direction"]).unwrap(),
            rotation["angle"].as_f64().unwrap(),
            delta,
        )
        .unwrap();
        assert!(same_placement(&written, &placement(&matrix).unwrap()));
    }
}

#[test]
fn a_fixed_transform_that_is_no_rigid_motion_is_refused_by_name() {
    for (matrix, reason) in [
        (
            json!([[2, 0, 0, 0], [0, 2, 0, 0], [0, 0, 2, 0]]),
            "scales or shears",
        ),
        (
            json!([[1, 0.5, 0, 0], [0, 1, 0, 0], [0, 0, 1, 0]]),
            "scales or shears",
        ),
        (
            json!([[-1, 0, 0, 0], [0, 1, 0, 0], [0, 0, 1, 0]]),
            "mirrors",
        ),
        (json!([[1, 0, 0, 0], [0, 1, 0, 0]]), "3 by 4 matrix"),
        (json!([[1, 0, 0], [0, 1, 0], [0, 0, 1]]), "3 by 4 matrix"),
        (
            json!([[1, 0, 0, null], [0, 1, 0, 0], [0, 0, 1, 0]]),
            "3 by 4 matrix",
        ),
    ] {
        let why = motion(&fixed(&matrix)).unwrap_err();
        assert!(why.contains(reason), "{matrix}: {why}");
    }
}

#[test]
fn a_stored_transform_result_only_confirms_the_steps() {
    let matrix = json!([[1, 0, 0, 3], [0, 1, 0, 0], [0, 0, 1, 0]]);
    let mut value = fixed(&matrix);
    value["resolved"][0][3] = json!(4);
    assert!(motion(&value).unwrap_err().contains("disagree"));
    // Steps of other kinds are checked the same way.
    let mut value = json!({"steps":[{"kind":"rotate","value":{
        "axis":{"resolved":{"origin":xyz([1.0,0.0,0.0]),"direction":xyz([0.0,0.0,1.0])}},
        "angle":{"kind":"literal","value":std::f64::consts::FRAC_PI_2}}}],
        "resolved":[[0,-1,0,1],[1,0,0,-1],[0,0,1,0]]});
    assert!(motion(&value).unwrap().1.is_some());
    value["resolved"][1][3] = json!(1);
    assert!(motion(&value).unwrap_err().contains("disagree"));
}

#[test]
fn a_body_split_by_sketch_curves_names_its_tool() {
    let line = |id: &str| {
        json!({"target":{"kind":"sketch_entity","value":id},
        "native":{"codec":"f3d","value":{"kind":"integers","value":[4]}}})
    };
    let why = normalize(
        &json!({"kind":"split","value":{"native_options":{},"source_settings":{},
        "mode":{"kind":"by_tools",
            "targets":{"at":{"kind":"input"},"picks":{"kind":"named","value":[{
                "target":{"kind":"native","value":{}},
                "native":{"codec":"f3d","value":{"kind":"integers","value":[3]}},
                "resolved":[{"kind":"body","value":"test:model:body#1"}]}]}},
            "tools":{"kind":"geometry","extend":{"kind":"off"},
                "tools":{"at":{"kind":"input"},"picks":{"kind":"named",
                    "value":[line("test:sketch:line#1"), line("test:sketch:line#2")]}}},
            "method":{"kind":"project","value":{"kind":"sketch_normal"}},
            "kept":{"kind":"all","value":{"form":"bodies"}}}}}),
    )
    .unwrap_err();
    assert!(why.contains("by sketch curves"), "{why}");
}

#[test]
fn a_fixed_turn_after_another_step_is_refused() {
    let shift = json!({"kind":"fixed","value":[[1,0,0,3],[0,1,0,0],[0,0,1,0]]});
    let turn = json!({"kind":"fixed","value":[[0,-1,0,0],[1,0,0,0],[0,0,1,0]]});
    let why = motion(&json!({"steps":[shift, turn]})).unwrap_err();
    assert!(why.contains("after an earlier step"), "{why}");
    // The other way round it is one turn and one translation.
    let (delta, rotation) = motion(&json!({"steps":[turn, shift]})).unwrap();
    assert_eq!(delta, [3.0, 0.0, 0.0]);
    assert!(rotation.is_some());
}

#[test]
fn split_refuses_unstated_kept_pieces_and_methods() {
    assert!(normalize(&json!({"kind":"split","value":{"native_options":{},"source_settings":{},"mode":{"kind":"mutual"}}})).is_err());
}

#[test]
fn resolved_picks_preserve_identity_and_refuse_instance_options() {
    let mut selection = json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[{
        "target":{"kind":"feature_result","value":"test:design:feature#1"},
        "resolved":[{"kind":"body","value":"test:model:body#1"}]}]}});
    assert_eq!(
        named(Some(&selection), "body").unwrap(),
        ["test:model:body#1"]
    );
    assert!(named(Some(&selection), "face").is_err());
    // The source's own name for the pick does not change the identity.
    selection["picks"]["value"][0]["native"] =
        json!({"codec":"test","value":{"kind":"integers","value":[4]}});
    assert_eq!(
        named(Some(&selection), "body").unwrap(),
        ["test:model:body#1"]
    );
    selection["picks"]["value"][0]["context"] = json!({"occurrence":"instance"});
    assert!(named(Some(&selection), "body").is_err());
}

#[test]
fn resolved_face_profiles_require_input_membership() {
    let design = json!({"scopes":[{"definition":"part","roots":["root"]}], "containers":[{"kind":"ordered","value":{"id":"root","kind":"timeline","members":[]}}]});
    let mut plan = Plan::new(&design).unwrap();
    let selection = json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[{
        "target":{"kind":"feature_result","value":"test:design:feature#1"},
        "resolved":[{"kind":"face","value":"test:brep:face#1"}]}]}});
    assert!(historical(Some(&selection), "consumer", &plan).is_err());
    plan.input_topologies =
        vec![json!({"id":"input","input_of":"consumer","faces":["test:brep:face#1"]})];
    assert_eq!(
        historical(Some(&selection), "consumer", &plan).unwrap()["value"]["faces"],
        json!(["test:brep:face#1"])
    );
    plan.input_topologies[0]["faces"] = json!([]);
    assert!(historical(Some(&selection), "consumer", &plan).is_err());
}

#[test]
fn unresolved_native_body_picks_keep_the_named_refusal() {
    let selection = json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[{"target":{"kind":"native","value":{}}}]}});
    let design = json!({"scopes":[{"definition":"part","roots":["root"]}],
        "containers":[{"kind":"ordered","value":{"id":"root","kind":"timeline","members":[]}}]});
    let plan = Plan::new(&design).unwrap();
    assert!(moved_bodies(Some(&selection), "move", &plan)
        .unwrap_err()
        .contains("native body reference"));
    assert!(named(Some(&selection), "body")
        .unwrap_err()
        .contains("native body reference"));
}

#[test]
fn split_dispatch_uses_resolved_topology_instead_of_the_producer() {
    let selection = |kind: &str| {
        json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[{
        "target":{"kind":"feature_result","value":"test:design:feature#1"},
        "resolved":[{"kind":kind,"value":format!("test:model:{kind}#1")}]}]}})
    };
    for (target, label) in [("body", "split_body"), ("face", "split_face")] {
        for tool in ["body", "face"] {
            let operation = json!({"kind":"split","value":{"native_options":{},"source_settings":{},
                "mode":{"kind":"by_tools","targets":selection(target),
                    "tools":{"kind":"geometry","tools":selection(tool),"extend":{"kind":"off"}},
                    "method":{"kind":"intersect"}}}});
            let row = normalize(&operation).unwrap();
            assert_eq!(row["kind"], label);
            assert_eq!(
                row["value"]["tool"]["kind"],
                if tool == "face" { "faces" } else { "body" }
            );
        }
    }
    let ambiguous = json!({"target":{"kind":"feature_result","value":"test:design:feature#1"},
        "resolved":[{"kind":"body","value":"test:model:body#1"},{"kind":"face","value":"test:model:face#1"}]});
    assert!(selection_kind(&ambiguous).is_none());
}

/// A Fusion split by one plane, as cadmpeg states it: every piece kept, the picked record
/// beside the plane, and "Extend Splitting Tool" as a setting without effect. A body split
/// states no method.
fn fusion_split(target: &str, pieces: &str, plane: Value, extend: bool) -> Value {
    let mut split = json!({"kind":"split","value":{"mode":{"kind":"by_tools",
        "targets":{"at":{"kind":"input"},"picks":{"kind":"named","value":[{
            "target":{"kind":"native","value":{}},
            "native":{"codec":"f3d","value":{"kind":"integers","value":[103]}},
            "resolved":[{"kind":target,"value":format!("test:model:{target}#1")}]}]}},
        "tools":{"kind":"plane","inputs":[{
            "role":{"subject":"whole","relation":{"kind":"coincident"}},
            "reference":{"kind":"picks","value":{"at":{"kind":"input"},
                "picks":{"kind":"named","value":[{"target":plane,
                    "native":{"codec":"f3d","value":{"kind":"integers","value":[101]}}}]}}}}],
            "after":[],"resolved_in":{}},
        "kept":{"kind":"all","value":{"form":pieces}}},
        "native_options":{},
        "source_settings":{"f3d:extend_splitting_tool":{"kind":"bool",
            "value":{"kind":"literal","value":extend}}}}});
    if pieces == "faces" {
        split["value"]["mode"]["method"] = json!({"kind":"intersect"});
    }
    split
}

fn datum_target() -> Value {
    json!({"kind":"datum","value":{"feature":"test:design:feature#plane"}})
}

#[test]
fn fusion_splits_by_a_plane_ignore_the_extension_and_keep_every_piece() {
    for extend in [true, false] {
        for (target, pieces, label) in [
            ("body", "bodies", "split_body"),
            ("face", "faces", "split_face"),
        ] {
            let operation = fusion_split(target, pieces, datum_target(), extend);
            // The test states what cadmpeg's own type writes.
            let typed: cadmpeg_ir::design::ops::body::Split =
                serde_json::from_value(payload(&operation).clone()).unwrap();
            assert_eq!(&serde_json::to_value(&typed).unwrap(), payload(&operation));
            let row = normalize(&operation).unwrap();
            assert_eq!(row["kind"], label);
            assert_eq!(row["value"]["pieces"], "all");
            assert_eq!(
                row["value"]["tool"],
                json!({"kind":"plane","value":{"plane":"test:design:feature#plane"}})
            );
            assert_eq!(
                row["value"].get("method"),
                (label == "split_face")
                    .then(|| json!({"kind":"surface_intersection","extend":true}))
                    .as_ref()
            );
        }
    }
    // Unresolved picks are what the source says the pieces are.
    let mut native = fusion_split("face", "faces", datum_target(), true);
    native["value"]["mode"]["targets"]["picks"]["value"][0]
        .as_object_mut()
        .unwrap()
        .remove("resolved");
    assert_eq!(normalize(&native).unwrap()["kind"], "split_face");
}

#[test]
fn an_origin_plane_splits_by_its_own_frame() {
    for (entity, normal) in [
        ("xy_plane", [0.0, 0.0, 1.0]),
        ("xz_plane", [0.0, 1.0, 0.0]),
        ("yz_plane", [1.0, 0.0, 0.0]),
    ] {
        let target = json!({"kind":"principal","value":{"entity":entity}});
        let row = normalize(&fusion_split("body", "bodies", target, true)).unwrap();
        let frame = &row["value"]["tool"]["value"]["frame"];
        assert_eq!(frame["origin"], xyz([0.0; 3]), "{entity}");
        assert_eq!(frame["normal"], xyz(normal), "{entity}");
    }
    for value in [
        json!({"entity":"x_axis"}),
        json!({"entity":"xy_plane","container":"test:design:container#body"}),
    ] {
        let target = json!({"kind":"principal","value":value});
        assert!(normalize(&fusion_split("body", "bodies", target, true))
            .unwrap_err()
            .contains("not one whole datum or origin plane"));
    }
}

#[test]
fn a_split_that_states_anything_else_is_refused_by_name() {
    let refusal = |edit: &dyn Fn(&mut Value)| {
        let mut operation = fusion_split("body", "bodies", datum_target(), true);
        edit(&mut operation["value"]);
        normalize(&operation).unwrap_err()
    };
    for (option, value) in [
        (
            "f3d:other",
            json!({"kind":"bool","value":{"kind":"literal","value":true}}),
        ),
        (
            "f3d:extend_splitting_tool",
            json!({"kind":"bool","value":{"kind":"parameter","value":"test:model:parameter#1"}}),
        ),
        (
            "f3d:extend_splitting_tool",
            json!({"kind":"integer","value":{"kind":"literal","value":1}}),
        ),
    ] {
        let why = refusal(&|split| split["source_settings"] = json!({option: value}));
        if option == "f3d:other" {
            assert!(
                why.contains("source_settings") && why.contains(option),
                "{why}"
            );
        } else {
            assert!(why.contains("set it to one of the two"), "{why}");
            assert!(!why.contains(option), "{why}");
        }
        let why = refusal(&|split| {
            split["source_settings"] = json!({});
            split["native_options"] = json!({option: value});
        });
        assert!(
            why.contains("split native_options is not supported yet"),
            "{why}"
        );
    }
    for kept in [
        json!({"kind":"side","value":{"side":{"kind":"literal","value":false}}}),
        json!({"kind":"pieces","value":{}}),
        json!({"kind":"native","value":"f3d:kept"}),
        json!({"kind":"all","value":{}}),
        json!({"kind":"all","value":{"form":"regions"}}),
        json!({"kind":"all","value":{"form":"faces"}}),
    ] {
        let why = refusal(&|split| split["mode"]["kept"] = kept.clone());
        assert!(why.contains("kept pieces"), "{why}");
    }
    // A plane the split does not take as it stands.
    for (key, value) in [
        ("after", json!([{"kind":"flip"}])),
        ("solution", json!(1)),
        ("inputs", json!([])),
    ] {
        let why = refusal(&|split| split["mode"]["tools"][key] = value.clone());
        assert!(why.contains("not one whole datum"), "{key}: {why}");
    }
    for (key, value) in [
        ("context", json!({"occurrence":"instance"})),
        ("resolution", json!({"kind":"unresolved"})),
    ] {
        let why = refusal(&|split| {
            split["mode"]["tools"]["inputs"][0]["reference"]["value"]["picks"]["value"][0][key] =
                value.clone();
        });
        assert!(why.contains("not one whole datum"), "{key}: {why}");
    }
    let method = json!({"kind":"project","value":{"kind":"surface_normal"}});
    let why = refusal(&|split| split["mode"]["method"] = method.clone());
    assert!(why.contains("split method"), "{why}");

    // cadmpeg states the setting of any other tool beside the tool, never here.
    let mut operation = split_by_a_face("body", "bodies", "off");
    operation["value"]["source_settings"] =
        fusion_split("body", "bodies", datum_target(), true)["value"]["source_settings"].clone();
    let why = normalize(&operation).unwrap_err();
    assert!(why.contains("\"Extend Splitting Tool\""), "{why}");
    assert!(why.contains("split by a construction plane"), "{why}");
    assert!(!why.contains("f3d:"), "{why}");
}

/// A Fusion split by a face, as cadmpeg states it: every piece kept, the extension beside the
/// tool, and a method for faces only.
fn split_by_a_face(target: &str, pieces: &str, extend: &str) -> Value {
    let mut operation = fusion_split(target, pieces, datum_target(), true);
    operation["value"]["source_settings"] = json!({});
    operation["value"]["mode"]["tools"] = json!({"kind":"geometry","tools":{
        "at":{"kind":"input"},"picks":{"kind":"named","value":[{
            "target":{"kind":"feature_result","value":"test:design:feature#1"},
            "resolved":[{"kind":"face","value":"test:model:face#tool"}]}]}},
        "extend":{"kind":extend}});
    operation
}

#[test]
fn every_tool_may_keep_all_pieces_and_a_body_split_needs_no_method() {
    for (tool, mapped) in [
        ("face", "faces"),
        ("body", "body"),
        ("feature_result", "plane"),
        ("sketch", "sketch"),
    ] {
        let mut operation = split_by_a_face("body", "bodies", "off");
        operation["value"]["mode"]["tools"]["tools"]["picks"]["value"] = if tool == "sketch" {
            json!([{"target":{"kind":"sketch","value":"test:model:sketch#1"}}])
        } else if tool == "feature_result" {
            json!([{"target":{"kind":"feature_result","value":"test:design:feature#plane"}}])
        } else {
            json!([{"target":{"kind":"feature_result","value":"test:design:feature#1"},
                "resolved":[{"kind":tool,"value":"test:model:tool#1"}]}])
        };
        let row = normalize(&operation).unwrap();
        assert_eq!(row["kind"], "split_body", "{tool}");
        assert_eq!(row["value"]["tool"]["kind"], mapped, "{tool}");
        assert_eq!(row["value"]["pieces"], "all", "{tool}");

        // A trim states neither a method nor that every piece stays.
        operation["value"]["mode"]
            .as_object_mut()
            .unwrap()
            .remove("kept");
        assert!(normalize(&operation).unwrap_err().contains("split method"));
        // With a method, a source that states no pieces maps as before, without the mark.
        operation["value"]["mode"]["method"] = json!({"kind":"intersect"});
        assert!(normalize(&operation).unwrap()["value"]
            .get("pieces")
            .is_none());
    }

    for extend in ["extended", "off"] {
        let row = normalize(&split_by_a_face("face", "faces", extend)).unwrap();
        assert_eq!(row["kind"], "split_face");
        assert_eq!(row["value"]["pieces"], "all");
        assert_eq!(
            row["value"]["method"],
            json!({"kind":"surface_intersection","extend":extend == "extended"})
        );
    }

    let mut unread = split_by_a_face("body", "bodies", "off");
    unread["value"]["mode"]["tools"]
        .as_object_mut()
        .unwrap()
        .remove("extend");
    assert!(normalize(&unread)
        .unwrap_err()
        .contains("Extend Splitting Tool"));

    // A face split without a method is one whose method was not read, and a sketch curve
    // projected along its normal is another method.
    let mut faces = split_by_a_face("face", "faces", "extended");
    faces["value"]["mode"]
        .as_object_mut()
        .unwrap()
        .remove("method");
    let mut projected = split_by_a_face("body", "bodies", "off");
    projected["value"]["mode"]["method"] =
        json!({"kind":"project","value":{"kind":"sketch_normal"}});
    for operation in [faces, projected] {
        assert!(normalize(&operation).unwrap_err().contains("split method"));
    }
}

#[test]
fn an_extended_tool_of_a_body_split_is_a_face_or_a_plane() {
    let row = normalize(&split_by_a_face("body", "bodies", "extended")).unwrap();
    assert_eq!(row["value"]["extend"], true);
    let off = normalize(&split_by_a_face("body", "bodies", "off")).unwrap();
    assert!(off["value"].get("extend").is_none());

    let picking = |target: Value| {
        let mut operation = split_by_a_face("body", "bodies", "extended");
        operation["value"]["mode"]["tools"]["tools"]["picks"]["value"] =
            json!([{"target": target}]);
        normalize(&operation)
    };
    // A datum plane has no end.
    let row =
        picking(json!({"kind":"feature_result","value":"test:design:feature#plane"})).unwrap();
    assert_eq!(row["value"]["tool"]["kind"], "plane");
    assert!(row["value"].get("extend").is_none());
    let sketch = picking(json!({"kind":"sketch","value":"test:model:sketch#1"})).unwrap_err();
    assert!(sketch.contains("by sketch curves"), "{sketch}");
    let mut surface = split_by_a_face("body", "bodies", "extended");
    surface["value"]["mode"]["tools"]["tools"]["picks"]["value"] = json!([{
        "target":{"kind":"feature_result","value":"test:design:feature#1"},
        "resolved":[{"kind":"body","value":"test:model:tool#1"}]}]);
    let surface = normalize(&surface).unwrap_err();
    assert!(surface.contains("by a surface body"), "{surface}");
    for why in [sketch, surface] {
        assert!(why.contains("the final shape is kept"), "{why}");
    }

    // With a method but no kept pieces, as for a plane tool, the kept side is not known.
    let mut unstated = split_by_a_face("body", "bodies", "extended");
    let mode = unstated["value"]["mode"].as_object_mut().unwrap();
    mode.remove("kept");
    mode.insert("method".into(), json!({"kind":"intersect"}));
    assert_eq!(
        normalize(&unstated).unwrap_err(),
        "which pieces its split keeps is not read"
    );
}

#[test]
fn a_split_by_a_face_uses_its_input_topology_and_is_refused_when_partly_read() {
    let design = json!({"scopes":[{"definition":"part","roots":["root"]}],
        "containers":[{"kind":"ordered","value":{"id":"root","kind":"timeline","members":[]}}]});
    let mut plan = Plan::new(&design).unwrap();
    plan.input_topologies = vec![json!({"id":"input","input_of":"split",
        "bodies":["test:model:body#1"],"faces":["test:model:face#tool"]})];
    let sketches = Sketches::new(&design);
    let binder = Binder::new(&design);
    let mut operation = split_by_a_face("body", "bodies", "off");
    operation["value"]["mode"]["targets"]["picks"]["value"] = json!([{
        "target":{"kind":"feature_result","value":"test:design:feature#1"},
        "resolved":[{"kind":"body","value":"test:model:body#1"}]}]);
    let (row, _) = project(&operation, "split", &plan, &sketches, &binder).unwrap();
    assert_eq!(row["kind"], "split_body");
    assert_eq!(row["value"]["pieces"], "all");
    assert_eq!(
        row["value"]["tool"]["value"]["value"]["faces"],
        json!(["test:model:face#tool"])
    );

    plan.features.insert(
        "split".into(),
        Box::leak(Box::new(json!({"id":"split","unstated":"members"}))),
    );
    assert!(project(&operation, "split", &plan, &sketches, &binder)
        .unwrap_err()
        .contains("part of its split is not read"));
    // A source that states no kept pieces keeps the outcome it had.
    let mode = operation["value"]["mode"].as_object_mut().unwrap();
    mode.remove("kept");
    mode.insert("method".into(), json!({"kind":"intersect"}));
    assert!(project(&operation, "split", &plan, &sketches, &binder).is_ok());
}

#[test]
fn a_split_tool_face_is_taken_only_where_its_cached_surface_agrees() {
    let design = json!({"scopes":[{"definition":"part","roots":["root"]}],
        "containers":[{"kind":"ordered","value":{"id":"root","kind":"timeline","members":[]}}]});
    let mut plan = Plan::new(&design).unwrap();
    let plane = |x: f64| {
        json!({"kind":"plane","origin":{"x":x,"y":0.0,"z":0.0},
            "normal":{"x":1.0,"y":0.0,"z":0.0},"u_axis":{"x":0.0,"y":1.0,"z":0.0}})
    };
    plan.input_topologies = vec![json!({"id":"input","input_of":"split",
        "bodies":["test:model:body#1"],"faces":["test:model:face#tool"],
        "face_geometry":[{"face":"test:model:face#tool","surface":plane(15.0)}]})];
    let sketches = Sketches::new(&design);
    let binder = Binder::new(&design);
    // Fusion's form of a picked face: its record, the surface read for it, and the face.
    let picking = |extension: &str, surface: Value, face: &str| {
        let mut operation = split_by_a_face("body", "bodies", extension);
        let picks = &mut operation["value"]["mode"];
        picks["targets"]["picks"]["value"] = json!([{
            "target":{"kind":"feature_result","value":"test:design:feature#1"},
            "resolved":[{"kind":"body","value":"test:model:body#1"}]}]);
        picks["tools"]["tools"]["picks"]["value"] = json!([{
            "target":{"kind":"native","value":{}},
            "native":{"codec":"f3d","value":{"kind":"integers","value":[3]}},
            "witness":{"curves":[],"surface":surface},
            "resolved":[{"kind":"face","value":face}]}]);
        project(&operation, "split", &plan, &sketches, &binder)
    };
    let (row, _) = picking("extended", plane(15.0), "test:model:face#tool").unwrap();
    assert_eq!(row["value"]["extend"], true);
    assert_eq!(
        row["value"]["tool"]["value"]["value"]["faces"],
        json!(["test:model:face#tool"])
    );
    // Another plane, or a face the input state does not hold, leaves the tool's place open.
    for (surface, face) in [
        (plane(16.0), "test:model:face#tool"),
        (plane(15.0), "test:model:face#gone"),
    ] {
        let why = picking("extended", surface.clone(), face).unwrap_err();
        assert!(why.contains("\"Extend Splitting Tool\" on"), "{why}");
        assert!(why.contains("the final shape is kept"), "{why}");
        let off = picking("off", surface, face).unwrap_err();
        assert!(!off.contains("Extend Splitting Tool"), "{off}");
    }
}

#[test]
fn a_trim_by_a_plane_is_never_a_split() {
    // cadmpeg states a Fusion Trim whose removed pieces it did not read as a split by the
    // plane with no kept pieces and no method.
    for (target, pieces) in [("body", "bodies"), ("face", "faces")] {
        for method in [None, Some(json!({"kind":"intersect"}))] {
            let mut operation = fusion_split(target, pieces, datum_target(), true);
            operation["value"]["source_settings"] = json!({});
            let mode = operation["value"]["mode"].as_object_mut().unwrap();
            mode.remove("kept");
            mode.remove("method");
            mode.extend(method.map(|method| ("method".to_owned(), method)));
            assert!(normalize(&operation)
                .unwrap_err()
                .contains("which pieces its split keeps is not read"));
        }
    }
}

#[test]
fn an_inventor_split_by_a_work_plane_keeps_both_pieces() {
    // Inventor names the body in text, states the method, and has no extension setting.
    let operation = json!({"kind":"split","value":{"mode":{"kind":"by_tools",
        "targets":{"at":{"kind":"input"},"picks":{"kind":"named","value":[{
            "target":{"kind":"native","value":{}},
            "native":{"codec":"inventor","value":{"kind":"text","value":"inventor:body#1"}}}]}},
        "tools":{"kind":"plane","inputs":[{
            "role":{"subject":"whole","relation":{"kind":"coincident"}},
            "reference":{"kind":"picks","value":{"at":{"kind":"input"},
                "picks":{"kind":"named","value":[{"target":datum_target()}]}}}}],
            "after":[],"resolved_in":{}},
        "method":{"kind":"intersect"},
        "kept":{"kind":"all","value":{"form":"bodies"}}},
        "native_options":{},"source_settings":{}}});
    let typed: cadmpeg_ir::design::ops::body::Split =
        serde_json::from_value(payload(&operation).clone()).unwrap();
    assert_eq!(&serde_json::to_value(&typed).unwrap(), payload(&operation));
    let row = normalize(&operation).unwrap();
    assert_eq!(row["kind"], "split_body");
    assert_eq!(row["value"]["pieces"], "all");
    assert_eq!(
        row["value"]["tool"],
        json!({"kind":"plane","value":{"plane":"test:design:feature#plane"}})
    );
}

#[test]
fn a_split_depends_on_its_plane_and_refuses_another_components() {
    let plane = "test:design:feature#plane";
    let design = json!({"scopes":[{"definition":"part","roots":["root"]}],
        "containers":[{"kind":"ordered","value":{"id":"root","kind":"timeline","members":[]}}]});
    let mut plan = Plan::new(&design).unwrap();
    plan.features.insert(
        plane.into(),
        Box::leak(Box::new(
            json!({"id":plane,"definition":{"operation":{"kind":"datum","value":{}}}}),
        )),
    );
    plan.input_topologies =
        vec![json!({"id":"input","input_of":"split","bodies":["test:model:body#1"]})];
    let sketches = Sketches::new(&design);
    let binder = Binder::new(&design);
    // The body pick as the shared native-pick step leaves it.
    let mut operation = fusion_split("body", "bodies", datum_target(), true);
    let body = json!({"kind":"body","value":"test:model:body#1"});
    operation["value"]["mode"]["targets"]["picks"]["value"] = json!([{
        "target":{"kind":"feature_result","value":"test:design:feature#1"},"resolved":[body]}]);
    let (row, dependencies) = project(&operation, "split", &plan, &sketches, &binder).unwrap();
    assert_eq!(row["kind"], "split_body");
    assert_eq!(row["value"]["targets"]["value"]["state"], "input");
    assert_eq!(row["value"]["tool"]["value"]["plane"], plane);
    assert_eq!(dependencies, [plane]);

    plan.owners
        .insert(plane.into(), Some("test:model:component#other".into()));
    assert!(project(&operation, "split", &plan, &sketches, &binder)
        .unwrap_err()
        .contains("another component"));
    plan.owners
        .insert("split".into(), Some("test:model:component#other".into()));
    assert!(project(&operation, "split", &plan, &sketches, &binder).is_ok());

    plan.features.insert(
        "split".into(),
        Box::leak(Box::new(json!({"id":"split","unstated":"members"}))),
    );
    assert!(project(&operation, "split", &plan, &sketches, &binder)
        .unwrap_err()
        .contains("part of its split is not read"));
}

#[test]
fn boolean_projection_keeps_both_produced_operands() {
    let d = json!({"scopes":[{"definition":"part","roots":["root"]}],"containers":[{"kind":"ordered","value":{"id":"root","kind":"timeline","members":[]}}]});
    let mut plan = Plan::new(&d).unwrap();
    for (id, position) in [("target-maker", 0), ("tool-maker", 1), ("f", 2)] {
        plan.positions.insert(id.into(), position);
    }
    plan.result_topologies = vec![
        json!({"output_of":"target-maker","members":[{"kind":"body","id":"test:model:body#target"}]}),
        json!({"output_of":"tool-maker","members":[{"kind":"body","id":"test:model:body#tool"}]}),
    ];
    let sketches = Sketches::new(&d);
    let binder = Binder::new(&d);
    // The design wire states a native pick's source name beside its target.
    let pick = |id: &str| json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[{"target":{"kind":"native","value":{}},"native":{"codec":"synthetic","value":{"kind":"text","value":"opaque"}},"resolved":[{"kind":"body","value":id}]}]}});
    for op in ["join", "cut", "intersect"] {
        for keep in [true, false] {
            let mut operation = json!({"kind":"combine","value":{"target":pick("test:model:body#target"),"tools":pick("test:model:body#tool"),"op":{"kind":op},"tools_after":if keep {"kept"} else {"consumed"},"native_options":{},"source_settings":{}}});
            let (row, dependencies) = project(&operation, "f", &plan, &sketches, &binder).unwrap();
            assert_eq!(row["value"]["op"], op);
            assert_eq!(row["value"]["keep_tools"], keep);
            for (operand, producer, body) in [
                ("target", "target-maker", "target"),
                ("tools", "tool-maker", "tool"),
            ] {
                assert_eq!(
                    row["value"]["operands"][operand],
                    json!({"kind":"generated","value":{"bodies":[{"feature":producer,"local_id":format!("test:model:body#{body}")}]}})
                );
            }
            assert_eq!(dependencies, ["target-maker", "tool-maker"]);
            operation["value"]["tools"] = pick("test:model:body#never-produced");
            assert!(project(&operation, "f", &plan, &sketches, &binder)
                .unwrap_err()
                .contains("no unique earlier stored result"));
        }
    }
    plan.positions.insert("tool-maker".into(), 3);
    assert!(combine_selection(
        Some(&pick("test:model:body#tool")),
        "f",
        &plan,
        input_body_list
    )
    .is_err());
}

#[test]
fn a_combine_body_of_the_input_state_without_a_stored_result_keeps_that_state() {
    let d = json!({"scopes":[{"definition":"part","roots":["root"]}],"containers":[{"kind":"ordered","value":{"id":"root","kind":"timeline","members":[]}}]});
    let pick = json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[{
        "target":{"kind":"native","value":{}},
        "resolved":[{"kind":"body","value":"test:model:body#import"}]}]}});
    for feature in ["test:design:feature#3", "onshape:design:feature#3"] {
        let mut plan = Plan::new(&d).unwrap();
        plan.positions.insert(feature.into(), 2);
        plan.input_topologies =
            vec![json!({"id":"input","input_of":feature,"bodies":["test:model:body#import"]})];
        let (selection, dependencies) =
            combine_selection(Some(&pick), feature, &plan, input_bodies).unwrap();
        assert_eq!(
            selection,
            json!({"kind":"historical","value":{"state":"input","bodies":["test:model:body#import"]}})
        );
        assert!(dependencies.is_empty());
        // An earlier stored result doesn't change that.
        plan.positions.insert("maker".into(), 0);
        plan.result_topologies = vec![
            json!({"output_of":"maker","members":[{"kind":"body","id":"test:model:body#import"}]}),
        ];
        let (selection, _) = combine_selection(Some(&pick), feature, &plan, input_bodies).unwrap();
        assert_eq!(selection["kind"], "historical");
    }
}

#[test]
fn native_face_picks_keep_the_named_refusal() {
    let selection = json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[{"target":{"kind":"native","value":{}}}]}});
    assert_eq!(
        named(Some(&selection), "face").unwrap_err(),
        "a native face reference is not supported yet"
    );
}

#[test]
fn accepted_combine_operands_do_not_require_stored_result_resolution() {
    let d = json!({"scopes":[{"definition":"part","roots":["root"]}],"containers":[{"kind":"ordered","value":{"id":"root","kind":"timeline","members":[]}}]});
    let plan = Plan::new(&d).unwrap();
    let selection = json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[{
        "target":{"kind":"feature_result","value":"test:design:feature#1"},
        "resolved":[{"kind":"body","value":"test:model:body#1"}]}]}});
    let (row, dependencies) =
        combine_selection(Some(&selection), "consumer", &plan, input_bodies).unwrap();
    assert_eq!(row, json!({"kind":"bodies","value":["test:model:body#1"]}));
    assert!(dependencies.is_empty());
    let native = json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[{
        "target":{"kind":"native","value":{}}}]}});
    assert_eq!(
        combine_selection(Some(&native), "consumer", &plan, input_bodies).unwrap_err(),
        // The refusal now also says why no body could be bound.
        "a native body reference is not supported yet: no resolved body in an earlier evaluation"
    );
}

#[test]
fn body_operands_bind_only_to_the_consumers_evaluation() {
    let design = json!({"scopes":[{"definition":"part","roots":["root"]}],
        "containers":[{"kind":"ordered","value":{"id":"root","kind":"timeline","members":[]}}]});
    let mut plan = Plan::new(&design).unwrap();
    plan.input_topologies = vec![json!({"id":"input","input_of":"consumer",
        "bodies":["test:model:body#1"],"faces":["test:model:face#1"],
        "face_owners":[{"face":"test:model:face#1","body":"test:model:body#1"}],
        "edges":["test:model:edge#1"],"edge_geometry":[{"edge":"test:model:edge#1","faces":["test:model:face#1"]}]})];
    for (target, resolved) in [
        (json!({"kind":"body","value":"test:model:body#1"}), None),
        (
            json!({"kind":"feature_result","value":"test:design:feature#1"}),
            Some(json!({"kind":"body","value":"test:model:body#1"})),
        ),
        (
            json!({"kind":"native","value":{}}),
            Some(json!({"kind":"body","value":"test:model:body#1"})),
        ),
        (
            json!({"kind":"native","value":{}}),
            Some(json!({"kind":"face","value":"test:model:face#1"})),
        ),
        (
            json!({"kind":"native","value":{}}),
            Some(json!({"kind":"edge","value":"test:model:edge#1"})),
        ),
    ] {
        let mut pick = json!({"target":target});
        if let Some(resolved) = resolved {
            pick["resolved"] = json!([resolved]);
        }
        let selection = json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[pick]}});
        assert_eq!(
            input_bodies(&selection, "consumer", &plan).unwrap(),
            ["test:model:body#1"]
        );
        assert!(input_bodies(&selection, "later", &plan).is_err());
    }
    let selection = json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[{
        "target":{"kind":"native","value":{}},"resolved":[{"kind":"body","value":"test:model:body#later"}]}]}});
    assert!(input_bodies(&selection, "consumer", &plan)
        .unwrap_err()
        .contains("names a body that this step's input does not hold"));
}

#[test]
fn native_body_face_witness_uses_the_extent_resolver() {
    let design = json!({"scopes":[{"definition":"part","roots":["root"]}],
        "containers":[{"kind":"ordered","value":{"id":"root","kind":"timeline","members":[]}}]});
    let mut plan = Plan::new(&design).unwrap();
    let surface = json!({"kind":"plane","origin":{"x":0,"y":0,"z":7},"normal":{"x":0,"y":0,"z":1}});
    plan.input_topologies = vec![json!({"id":"input","input_of":"consumer",
        "bodies":["body"],"faces":["face"],"face_owners":[{"face":"face","body":"body"}],
        "face_geometry":[{"face":"face","surface":surface,"reversed":false}]})];
    // Match the index built alongside stored topologies by project_design.
    plan.input_topologies_by_feature
        .insert("consumer".to_owned(), vec![0]);
    let selection = json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[{
        "target":{"kind":"native","value":{}},"witness":{"surface":surface}}]}});
    assert_eq!(
        input_bodies(&selection, "consumer", &plan).unwrap(),
        ["body"]
    );
    plan.input_topologies[0]["bodies"] = json!([]);
    assert!(input_bodies(&selection, "consumer", &plan).is_err());
}

#[test]
fn native_body_edge_witness_requires_unique_input_ownership() {
    let design = json!({"scopes":[{"definition":"part","roots":["root"]}],
        "containers":[{"kind":"ordered","value":{"id":"root","kind":"timeline","members":[]}}]});
    let mut plan = Plan::new(&design).unwrap();
    let start = json!({"x":0,"y":0,"z":0});
    let end = json!({"x":2,"y":0,"z":0});
    let point = json!({"x":1,"y":0,"z":0});
    plan.input_topologies = vec![json!({"id":"input","input_of":"consumer",
        "bodies":["body"],"edges":["edge"],
        "face_owners":[{"face":"face","body":"body"}],
        "edge_geometry":[{"edge":"edge","faces":["face"],"start":start,"end":end,"interior":point}]})];
    let selection = json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[{
        "target":{"kind":"native","value":{}},"witness":{"endpoints":[start,end],"point":point}}]}});
    assert_eq!(
        input_bodies(&selection, "consumer", &plan).unwrap(),
        ["body"]
    );
    plan.input_topologies[0]["face_owners"] = json!([]);
    assert!(input_bodies(&selection, "consumer", &plan).is_err());
}

#[test]
fn a_pinned_selection_state_leaves_the_input_bodies_unambiguous() {
    let design = json!({"scopes":[{"definition":"part","roots":["root"]}],
        "containers":[{"kind":"ordered","value":{"id":"root","kind":"timeline","members":[]}}]});
    let mut plan = Plan::new(&design).unwrap();
    let pin = json!({"kind":"pinned","value":{"kind":"after","value":{"kind":"feature","value":"earlier"}}});
    plan.input_topologies = vec![
        json!({"id":"input","input_of":"consumer","bodies":["test:model:body#1"]}),
        json!({"id":"pinned","input_of":"consumer","bodies":["test:model:body#1"],"selection_at":pin}),
    ];
    let selection = json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[{
        "target":{"kind":"body","value":"test:model:body#1"}}]}});
    assert_eq!(
        input_bodies(&selection, "consumer", &plan).unwrap(),
        ["test:model:body#1"]
    );
    let boolean = crate::design_history::ops::all_input_bodies(&selection, "consumer", &plan);
    assert!(!boolean.is_err_and(|e| e.contains("ambiguous")));
    plan.input_topologies
        .push(json!({"id":"second","input_of":"consumer","bodies":[]}));
    assert!(input_bodies(&selection, "consumer", &plan)
        .unwrap_err()
        .contains("ambiguous"));
}

#[test]
fn split_face_normalization_preserves_sketch_tools() {
    for (kind, ids) in [
        ("sketch", vec!["test:model:sketch#1"]),
        (
            "sketch_entity",
            vec!["test:model:sketch-entity#1", "test:model:sketch-entity#2"],
        ),
    ] {
        let picks: Vec<_> = ids
            .iter()
            .map(|id| json!({"target":{"kind":kind,"value":id}}))
            .collect();
        let selection = json!({"at":{"kind":"input"},"picks":{"kind":"named","value":picks}});
        let operation = json!({"kind":"split","value":{"native_options":{},"source_settings":{},
            "mode":{"kind":"by_tools","targets":{"at":{"kind":"input"},"picks":{"kind":"named","value":[{
                "target":{"kind":"entity","value":{}},"resolved":[{"kind":"face","value":"test:model:face#1"}]}]}},
                "tools":{"kind":"geometry","tools":selection,"extend":{"kind":"extended"}},"method":{"kind":"intersect"}}}});
        let row = normalize(&operation).unwrap();
        assert_eq!(row["kind"], "split_face");
        assert_eq!(
            row["value"]["method"],
            json!({"kind":"surface_intersection","extend":true})
        );
        if kind == "sketch" {
            assert_eq!(
                row["value"]["tool"],
                json!({"kind":"sketch","value":ids[0]})
            );
        } else {
            assert_eq!(
                row["value"]["tool"],
                json!({"kind":"path","value":selection})
            );
        }
    }
}

#[test]
fn a_witnessed_combine_pick_needs_its_body_in_the_input() {
    let design = json!({"scopes":[{"definition":"part","roots":["root"]}],
        "containers":[{"kind":"ordered","value":{"id":"root","kind":"timeline","members":[]}}]});
    let mut plan = Plan::new(&design).unwrap();
    plan.positions.insert("maker".into(), 0);
    plan.positions.insert("consumer".into(), 1);
    plan.result_topologies =
        vec![json!({"output_of":"maker","members":[{"kind":"body","id":"test:model:body#a"}]})];
    plan.input_topologies =
        vec![json!({"id":"before","input_of":"consumer","bodies":["test:model:body#b"]})];
    let pick = |target: Value, witness: bool| {
        let mut one =
            json!({"target":target,"resolved":[{"kind":"body","value":"test:model:body#a"}]});
        if witness {
            one["witness"] = json!({"point":{"x":0,"y":0,"z":0}});
        }
        json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[one]}})
    };
    let native = json!({"kind":"native","value":{}});
    let result = json!({"kind":"feature_result","value":"test:design:feature#1"});
    // An earlier step made the body, but the Combine's own input does not hold it.
    for target in [&native, &result] {
        assert!(combine_selection(
            Some(&pick(target.clone(), true)),
            "consumer",
            &plan,
            input_bodies
        )
        .unwrap_err()
        .contains("not in this step's input"));
        assert!(combine_selection(
            Some(&pick(target.clone(), false)),
            "consumer",
            &plan,
            input_bodies
        )
        .is_ok());
    }
    // Once the input holds it, the witness changes nothing.
    plan.input_topologies =
        vec![json!({"id":"before","input_of":"consumer","bodies":["test:model:body#a"]})];
    for target in [native, result] {
        let (row, _) =
            combine_selection(Some(&pick(target, true)), "consumer", &plan, input_bodies).unwrap();
        assert_eq!(
            row,
            json!({"kind":"historical","value":{"state":"before","bodies":["test:model:body#a"]}})
        );
    }
}

#[test]
fn repeated_resolved_body_picks_form_one_operand() {
    let design = json!({"scopes":[{"definition":"part","roots":["root"]}],
        "containers":[{"kind":"ordered","value":{"id":"root","kind":"timeline","members":[]}}]});
    let mut plan = Plan::new(&design).unwrap();
    plan.input_topologies = vec![
        json!({"input_of":"consumer","bodies":["test:geometry:body#a","test:geometry:body#b"]}),
    ];
    let selection = json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[
        {"target":{"kind":"feature_result","value":"test:design:feature#1"},
         "resolved":[{"kind":"body","value":"test:geometry:body#a"}]},
        {"target":{"kind":"feature_result","value":"test:design:feature#2"},
         "resolved":[{"kind":"body","value":"test:geometry:body#a"}]},
        {"target":{"kind":"feature_result","value":"test:design:feature#3"},
         "resolved":[{"kind":"body","value":"test:geometry:body#b"}]}
    ]}});
    assert_eq!(
        named(Some(&selection), "body").unwrap_err(),
        "its body selection repeats a body"
    );
    assert_eq!(
        input_bodies(&selection, "consumer", &plan).unwrap(),
        ["test:geometry:body#a", "test:geometry:body#b"]
    );
    let mut ambiguous = selection.clone();
    ambiguous["picks"]["value"][1]["resolved"] = json!([
        {"kind":"body","value":"test:geometry:body#a"},{"kind":"body","value":"test:geometry:body#b"}]);
    assert!(named(Some(&ambiguous), "body").is_err());
    assert!(input_bodies(&ambiguous, "consumer", &plan).is_err());
    let mut absent = selection;
    absent["picks"]["value"][1]["resolved"] =
        json!([{"kind":"body","value":"test:geometry:body#absent"}]);
    assert!(input_bodies(&absent, "consumer", &plan).is_err());
}

#[test]
fn a_body_named_by_its_feature_needs_one_held_result_of_an_earlier_feature() {
    let design = json!({"scopes":[{"definition":"part","roots":["root"]}],
        "containers":[{"kind":"ordered","value":{"id":"root","kind":"timeline","members":[]}}]});
    let mut plan = Plan::new(&design).unwrap();
    plan.positions = [("maker", 0), ("consumer", 1), ("later", 2)]
        .map(|(id, at)| (id.to_owned(), at))
        .into();
    plan.target_producers = [("maker", vec!["body"]), ("later", vec!["body"])]
        .map(|(id, made)| (id.to_owned(), made.into_iter().map(str::to_owned).collect()))
        .into();
    plan.input_topologies = vec![json!({"id":"input","input_of":"consumer","bodies":["body"]})];
    let named = |feature: &str| {
        json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[{
        "target":{"kind":"feature_result","value":feature}}]}})
    };
    let maker = named("maker");
    assert_eq!(input_bodies(&maker, "consumer", &plan).unwrap(), ["body"]);
    let later = input_bodies(&named("later"), "consumer", &plan).unwrap_err();
    assert!(later.contains("does not come earlier"), "{later}");

    // The pick's own resolution decides, not the feature.
    let mut resolved = maker.clone();
    resolved["picks"]["value"][0]["resolved"] = json!([{"kind":"body","value":"absent"}]);
    assert!(input_bodies(&resolved, "consumer", &plan).is_err());

    // A body the pick does not name stays outside the Boolean, so the Boolean is refused.
    plan.input_topologies[0]["bodies"] = json!(["body", "other"]);
    assert_eq!(input_bodies(&maker, "consumer", &plan).unwrap(), ["body"]);
    let some = crate::design_history::ops::all_input_bodies(&maker, "consumer", &plan).unwrap_err();
    assert!(some.contains("only some input bodies"), "{some}");

    plan.input_topologies[0]["bodies"] = json!(["other"]);
    let consumed = input_bodies(&maker, "consumer", &plan).unwrap_err();
    assert!(consumed.contains("consumed"), "{consumed}");

    plan.target_producers
        .insert("maker".into(), vec!["body".into(), "other".into()]);
    let several = input_bodies(&maker, "consumer", &plan).unwrap_err();
    assert!(several.contains("made 2 bodies"), "{several}");
    plan.target_producers.clear();
    let unstored = input_bodies(&maker, "consumer", &plan).unwrap_err();
    assert!(unstored.contains("without a stored result"), "{unstored}");
}

/// Producers `p0`, `p1`, ... in timeline order before `consumer`, none with a single known
/// body; `windows` states what each can have made.
fn unknown_producers(windows: &[&[&str]], held: &[&str]) -> Plan<'static> {
    // The plan borrows the design; a test can leave this one allocated.
    let design = Box::leak(Box::new(
        json!({"scopes":[{"definition":"part","roots":["root"]}],
        "containers":[{"kind":"ordered","value":{"id":"root","kind":"timeline","members":[]}}]}),
    ));
    let mut plan = Plan::new(design).unwrap();
    for (at, bodies) in windows.iter().enumerate() {
        let id = format!("p{at}");
        plan.positions.insert(id.clone(), at);
        plan.target_windows.insert(
            id.clone(),
            crate::design_history::states::BodyWindow {
                bodies: bodies.iter().map(|body| (*body).to_owned()).collect(),
                stored_after: id,
            },
        );
    }
    plan.positions.insert("consumer".into(), windows.len());
    plan.positions.insert("later".into(), windows.len() + 1);
    plan.input_topologies = vec![json!({"id":"input","input_of":"consumer","bodies":held})];
    plan
}

fn every_body(plan: &Plan, producers: &[&str]) -> Result<(), String> {
    let picks: Vec<_> = producers
        .iter()
        .map(|id| json!({"target":{"kind":"feature_result","value":id}}))
        .collect();
    let selection = json!({"at":{"kind":"input"},"picks":{"kind":"named","value":picks}});
    crate::design_history::ops::all_input_bodies(&selection, "consumer", plan)
}

#[test]
fn producers_that_cannot_be_told_apart_select_every_body_only_together() {
    let two: &[&str] = &["a", "b"];
    let plan = unknown_producers(&[two, two], two);
    every_body(&plan, &["p0", "p1"]).unwrap();
    // The bodies stay unassigned: a consumer of single bodies is still refused.
    let selection = json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[
        {"target":{"kind":"feature_result","value":"p0"}},
        {"target":{"kind":"feature_result","value":"p1"}}]}});
    assert!(input_bodies(&selection, "consumer", &plan).is_err());

    // The first pick gives way when the second can only take its body.
    let mut narrow = unknown_producers(&[two, &["a"]], two);
    every_body(&narrow, &["p0", "p1"]).unwrap();
    narrow
        .target_producers
        .insert("p1".into(), vec!["a".into()]);
    every_body(&narrow, &["p0", "p1"]).unwrap();

    let refused = |plan: &Plan, producers: &[&str], reason: &str| {
        let error = every_body(plan, producers).unwrap_err();
        assert!(error.contains(reason), "{error}");
    };
    refused(&plan, &["p0"], "named by 1 features and its input holds 2");
    refused(&plan, &["p0", "p0"], "names one feature twice");
    refused(&plan, &["p0", "later"], "does not come earlier");
    let same = unknown_producers(&[&["a"], &["a"]], two);
    refused(&same, &["p0", "p1"], "cannot be matched one to one");
    let three: &[&str] = &["a", "b", "c"];
    let plan_of_three = unknown_producers(&[three, three, three], three);
    refused(
        &plan_of_three,
        &["p0", "p1"],
        "named by 2 features and its input holds 3",
    );

    let gone = unknown_producers(&[two, &["consumed"]], two);
    refused(&gone, &["p0", "p1"], "consumed it");
    let mut known_gone = unknown_producers(&[two, two], two);
    known_gone
        .target_producers
        .insert("p1".into(), vec!["consumed".into()]);
    refused(&known_gone, &["p0", "p1"], "consumed it");

    let none = unknown_producers(&[two, &[]], two);
    refused(&none, &["p0", "p1"], "made no new body");
    let mut unstored = unknown_producers(&[two, two], two);
    unstored.target_windows.remove("p1");
    refused(&unstored, &["p0", "p1"], "without a stored result");
    // A state stored only from the consumer on says nothing about the producer.
    let mut late = unknown_producers(&[two, two], two);
    if let Some(window) = late.target_windows.get_mut("p1") {
        window.stored_after = "consumer".into();
    }
    refused(&late, &["p0", "p1"], "without a stored result");
}

#[test]
fn a_producer_that_made_no_body_is_named_in_plain_words() {
    let mut plan = unknown_producers(&[&[]], &["a"]);
    plan.target_producers.insert("p0".into(), Vec::new());
    let selection = json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[
        {"target":{"kind":"feature_result","value":"p0"}}]}});
    let error = input_bodies(&selection, "consumer", &plan).unwrap_err();
    assert!(error.contains("made no new body"), "{error}");
}

#[test]
fn a_combine_says_what_is_wrong_with_the_feature_that_names_its_body() {
    let mut plan = unknown_producers(&[&[]], &["a"]);
    plan.target_producers.insert("p0".into(), Vec::new());
    let selection = json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[
        {"target":{"kind":"feature_result","value":"p0"}}]}});
    let error = combine_selection(Some(&selection), "consumer", &plan, input_bodies).unwrap_err();
    assert_eq!(
        error,
        "its target body is named by a feature that made no new body"
    );
}

#[test]
fn an_unusable_body_selection_names_its_own_cause() {
    let plan = input_plan();
    let refused = |picks: Value| {
        let selection = json!({"at":{"kind":"input"},"picks":picks});
        input_bodies(&selection, "consumer", &plan).unwrap_err()
    };
    assert_eq!(
        refused(json!({"kind":"named","value":[]})),
        "its body selection is empty"
    );
    assert_eq!(
        refused(json!({"kind":"unread"})),
        "its body picks are not resolved"
    );
    assert_eq!(
        refused(json!({"kind":"named","value":[
            {"target":{"kind":"body","value":"test:model:body#3"}}]})),
        "its body pick names a body that this step's input does not hold"
    );
}

#[test]
fn a_body_selection_may_state_the_record_that_lists_its_named_bodies() {
    let mut selection = json!({"at":{"kind":"input"},"native":["record"],
        "picks":{"kind":"named","value":[{"target":{"kind":"body","value":"body"}}]}});
    let mut plan = Plan::new(Box::leak(Box::new(
        json!({"scopes":[{"definition":"part","roots":["root"]}],
        "containers":[{"kind":"ordered","value":{"id":"root","kind":"timeline","members":[]}}]}),
    )))
    .unwrap();
    plan.input_topologies = vec![json!({"id":"input","input_of":"consumer","bodies":["body"]})];
    assert_eq!(
        input_bodies(&selection, "consumer", &plan).unwrap(),
        ["body"]
    );

    // The record never replaces a body that a pick leaves unnamed.
    let mut unnamed = selection.clone();
    unnamed["picks"]["value"]
        .as_array_mut()
        .unwrap()
        .push(json!({"target":{"kind":"native","value":{}}}));
    assert!(input_bodies(&unnamed, "consumer", &plan).is_err());

    for records in [json!(["record", "other"]), json!([" "]), json!("record")] {
        selection["native"] = records;
        let refused = input_bodies(&selection, "consumer", &plan).unwrap_err();
        assert!(refused.contains("exactly one source record"), "{refused}");
    }

    let unread = json!({"at":{"kind":"input"},"native":["record"],"picks":{"kind":"unread"}});
    let refused = input_bodies(&unread, "consumer", &plan).unwrap_err();
    assert!(refused.contains("only a source record"), "{refused}");
}

/// A pick of one synthetic body; `name` keeps two picks of one body distinct, as real ones are.
fn picked(name: u8, body: u8) -> Value {
    json!({"target":{"kind":"feature_result","value":format!("test:design:feature#{name}")},
        "resolved":[{"kind":"body","value":format!("test:model:body#{body}")}]})
}

fn named_picks(picks: &[Value]) -> Value {
    json!({"at":{"kind":"input"},"picks":{"kind":"named","value":picks}})
}

fn input_plan() -> Plan<'static> {
    // The plan borrows the design; a test can leave this one allocated.
    let design = Box::leak(Box::new(
        json!({"scopes":[{"definition":"part","roots":["root"]}],
        "containers":[{"kind":"ordered","value":{"id":"root","kind":"timeline","members":[]}}]}),
    ));
    let mut plan = Plan::new(design).unwrap();
    plan.input_topologies = vec![json!({"id":"input","input_of":"consumer",
        "bodies":["test:model:body#1","test:model:body#2"]})];
    plan
}

#[test]
fn delete_face_missing_input_topology_keeps_heal_and_native_operand() {
    let d = json!({"scopes":[{"definition":"part","roots":["root"]}],"containers":[{"kind":"ordered","value":{"id":"root","kind":"timeline","members":[]}}]});
    let plan = Plan::new(&d).unwrap();
    let sketches = Sketches::new(&d);
    let binder = Binder::new(&d);
    let faces = json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[{"target":{"kind":"native","value":{}}}]}});
    let operation = json!({"kind":"delete_faces","value":{"faces":faces,"heal":{"kind":"extend"}}});
    let (row, _) = project(&operation, "f", &plan, &sketches, &binder).unwrap();
    assert_eq!(row["kind"], "delete_face");
    assert_eq!(row["value"]["heal"], true);
    assert_eq!(row["value"]["faces"]["kind"], "unresolved");
    assert_eq!(row["value"]["faces"]["value"]["source"], faces);
}

#[test]
fn a_move_projects_a_native_resolved_body_only_from_its_own_input() {
    let design = json!({"scopes":[{"definition":"part","roots":["root"]}],
        "containers":[{"kind":"ordered","value":{"id":"root","kind":"timeline","members":[]}}]});
    let mut plan = Plan::new(&design).unwrap();
    let sketches = Sketches::new(&design);
    let binder = Binder::new(&design);
    let operation = json!({"kind":"transform_bodies","value":{
        "bodies":{"at":{"kind":"input"},"picks":{"kind":"named","value":[{
            "target":{"kind":"native","value":{}},"native":{"codec":"f3d","value":{"kind":"integers","value":[7]}},
            "resolved":[{"kind":"body","value":"test:model:body#1"}]}]}},
        "mode":{"kind":"move"},"transformation":{"steps":[{"kind":"point_to_point","value":{
            "from":{"resolved":{"x":0.0,"y":0.0,"z":0.0}},
            "to":{"resolved":{"x":3.0,"y":0.0,"z":0.0}}}}]}}});
    plan.input_topologies =
        vec![json!({"id":"input","input_of":"move","bodies":["test:model:body#1"]})];
    let (mapped, _) =
        super::super::ops::project(&operation, "move", &plan, &sketches, &binder).unwrap();
    assert_eq!(mapped["kind"], "move_body");
    assert_eq!(
        mapped["value"]["bodies"]["value"]["bodies"],
        json!(["test:model:body#1"])
    );
    let mut alias = operation.clone();
    alias["value"]["bodies"]["picks"]["value"][0]["resolution"] = json!({"kind":"alias"});
    let (mapped, _) =
        super::super::ops::project(&alias, "move", &plan, &sketches, &binder).unwrap();
    assert_eq!(mapped["kind"], "move_body");
    plan.input_topologies[0]["bodies"] = json!(["test:model:body#2"]);
    assert!(super::super::ops::project(&operation, "move", &plan, &sketches, &binder).is_err());
    plan.input_topologies[0]["bodies"] = json!(["test:model:body#1"]);
    plan.input_topologies[0]["input_of"] = json!("other");
    assert!(super::super::ops::project(&operation, "move", &plan, &sketches, &binder).is_err());
}

#[test]
fn a_face_two_bodies_claim_names_neither() {
    let design = json!({"scopes":[{"definition":"part","roots":["root"]}],
        "containers":[{"kind":"ordered","value":{"id":"root","kind":"timeline","members":[]}}]});
    let mut plan = Plan::new(&design).unwrap();
    let selection = json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[{
        "target":{"kind":"native","value":{}},"resolved":[{"kind":"face","value":"f"}]}]}});
    plan.input_topologies = vec![json!({"id":"input","input_of":"mirror","bodies":["a","b"],
        "faces":["f"],"face_owners":[{"face":"f","body":"a"}]})];
    assert_eq!(
        input_bodies(&selection, "mirror", &plan).unwrap(),
        vec!["a".to_owned()]
    );
    plan.input_topologies[0]["face_owners"] =
        json!([{"face":"f","body":"a"},{"face":"f","body":"b"}]);
    assert!(input_bodies(&selection, "mirror", &plan).is_err());
}

fn inventor_split(kept: Value, flag: bool) -> Value {
    json!({"kind":"split","value":{"native_options":{"inventor:property_6_boolean":{"kind":"bool","value":{"kind":"literal","value":flag}}},"source_settings":{},"mode":{"kind":"by_tools","kept":kept,"targets":{"at":{"kind":"input"},"picks":{"kind":"named","value":[{"target":{"kind":"native","value":{}}}]}},"tools":{"kind":"plane","inputs":[{"role":{"subject":"whole","relation":{"kind":"coincident"}},"reference":{"kind":"picks","value":{"at":{"kind":"input"},"picks":{"kind":"named","value":[{"target":{"kind":"datum","value":{"feature":"test:design:feature#1"}}}]}}}}],"after":[],"resolved_in":{}},"method":{"kind":"intersect"}}}})
}

#[test]
fn inventor_all_accepts_both_controls_and_keeps_the_plane() {
    for flag in [false, true] {
        let op = inventor_split(json!({"kind":"all","value":{"form":"bodies"}}), flag);
        let row = normalize(&op).unwrap();
        assert_eq!(row["value"]["kept"], op["value"]["mode"]["kept"]);
        assert_eq!(row["value"]["tool"]["kind"], "plane");
    }
}

#[test]
fn inventor_side_requires_a_complementary_control() {
    for side in [false, true] {
        let kept = json!({"kind":"side","value":{"side":{"kind":"literal","value":side}}});
        let row = normalize(&inventor_split(kept.clone(), !side)).unwrap();
        assert_eq!(row["value"]["kept"], kept);
        assert!(normalize(&inventor_split(kept, side))
            .unwrap_err()
            .contains("contradicts"));
    }
}

#[test]
fn inventor_unread_tool_stays_refused() {
    let mut op = inventor_split(json!({"kind":"all","value":{}}), false);
    op["value"]["mode"]["tools"] = json!({"kind":"unread"});
    assert!(normalize(&op).unwrap_err().contains("splitting tool"));
    op["value"]["mode"].as_object_mut().unwrap().remove("kept");
    assert!(normalize(&op).unwrap_err().contains("not stated"));
}

#[test]
fn split_one_body_proof_refuses_two_body_timeline() {
    let design = json!({"scopes":[{"definition":"part","roots":["root"]}],"containers":[{"kind":"ordered","value":{"id":"root","kind":"timeline","members":[]}}]});
    let mut plan = Plan::new(&design).unwrap();
    for (id, position) in [("seed", 0), ("second", 1), ("split", 2)] {
        plan.positions.insert(id.into(), position);
    }
    let seed = json!({"suppressed":{"kind":"literal","value":false},"definition":{"operation":{"kind":"extrude","value":{"profile":{},"output":{"boolean":{"kind":"new_body"}}}}}});
    plan.features.insert("seed".into(), &seed);
    plan.features.insert("second".into(), &seed);
    assert!(!super::super::ops::single_body_proof("split", &plan).unwrap());
    plan.positions.remove("second");
    assert!(super::super::ops::single_body_proof("split", &plan).unwrap());
}

#[test]
fn split_producer_target_requires_one_earlier_stored_body() {
    let design = json!({"scopes":[{"definition":"part","roots":["root"]}],"containers":[{"kind":"ordered","value":{"id":"root","kind":"timeline","members":[]}}]});
    let mut plan = Plan::new(&design).unwrap();
    let (producer, body) = ("test:design:feature#1", "test:model:body#1");
    plan.positions.insert(producer.into(), 0);
    plan.positions.insert("split".into(), 1);
    plan.result_topologies =
        vec![json!({"output_of":producer,"members":[{"kind":"body","id":body}]})];
    let selection = json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[{"target":{"kind":"feature_result","value":producer}}]}});
    let resolved = producer_bodies(&selection, "split", &plan).unwrap();
    assert_eq!(
        resolved["picks"]["value"][0]["resolved"],
        json!([{"kind":"body","value":body}])
    );
    assert!(combine_selection(Some(&resolved), "split", &plan, input_bodies).is_ok());
    plan.input_topologies = vec![json!({"input_of":"split","bodies":[body]})];
    assert_eq!(
        input_bodies(&selection, "split", &plan).unwrap(),
        vec![body]
    );
    plan.positions.insert(producer.into(), 2);
    assert!(producer_bodies(&selection, "split", &plan).is_none());
    plan.positions.insert(producer.into(), 0);
    plan.result_topologies[0]["members"] =
        json!([{"kind":"body","id":"a"},{"kind":"body","id":"b"}]);
    assert!(producer_bodies(&selection, "split", &plan).is_none());
}

#[test]
fn known_control_is_checked_before_unread_options_and_other_sources_stay_refused() {
    let kept = json!({"kind":"side","value":{"side":{"kind":"literal","value":true}}});
    let mut op = inventor_split(kept, true);
    op["value"]["native_options"]["synthetic:unread"] = json!({"kind":"unread"});
    assert!(normalize(&op).unwrap_err().contains("contradicts"));
    op["value"]["native_options"] = json!({});
    assert!(normalize(&op).unwrap_err().contains("kept pieces"));
}

#[test]
fn split_projection_needs_one_body_for_an_unread_or_native_target() {
    let design = json!({"scopes":[{"definition":"part","roots":["root"]}],"containers":[{"kind":"ordered","value":{"id":"root","kind":"timeline","members":[]}}]});
    let mut plan = Plan::new(&design).unwrap();
    let datum = "test:design:feature#1";
    for (id, position) in [("seed", 0), (datum, 1), ("second", 2), ("split", 3)] {
        plan.positions.insert(id.into(), position);
    }
    let seed = json!({"suppressed":{"kind":"literal","value":false},"definition":{"operation":{"kind":"extrude","value":{"profile":{},"output":{"boolean":{"kind":"new_body"}}}}}});
    plan.features.insert("seed".into(), &seed);
    let datum_row = json!({"definition":{"operation":{"kind":"datum","value":{}}}});
    let sketch_row = json!({"definition":{"operation":{"kind":"sketch","value":{}}}});
    plan.features.insert(datum.into(), &datum_row);
    plan.features.insert("second".into(), &sketch_row);
    let sketches = Sketches::new(&design);
    let binder = Binder::new(&design);
    let native = inventor_split(json!({"kind":"all","value":{}}), false);
    let mut unread = native.clone();
    unread["value"]["mode"]["targets"]["picks"] = json!({"kind":"unread"});
    for (op, refusal) in [(&native, "native split target"), (&unread, "unread")] {
        plan.features.insert("second".into(), &sketch_row);
        let (row, _) = project(op, "split", &plan, &sketches, &binder).unwrap();
        assert_eq!(row["value"]["targets"], json!({"kind":"only_body"}));
        plan.features.insert("second".into(), &seed);
        let why = project(op, "split", &plan, &sketches, &binder).unwrap_err();
        assert!(why.contains(refusal), "{why}");
    }
    let mut unstated = seed.clone();
    unstated.as_object_mut().unwrap().remove("suppressed");
    plan.features.insert("second".into(), &unstated);
    let why = project(&unread, "split", &plan, &sketches, &binder).unwrap_err();
    assert!(why.contains("whether it is suppressed"), "{why}");
}

#[test]
fn repeated_picks_of_one_body_count_once_in_a_combine() {
    let plan = input_plan();
    let alias = {
        let mut pick = picked(4, 2);
        pick["resolution"] = json!({"kind":"alias"});
        pick
    };
    for picks in [
        vec![picked(1, 2), picked(2, 1), picked(3, 2)],
        vec![picked(1, 2), picked(2, 1), picked(1, 2)],
        vec![picked(1, 2), picked(2, 1), alias.clone()],
    ] {
        let (row, _) =
            combine_selection(Some(&named_picks(&picks)), "consumer", &plan, input_bodies).unwrap();
        assert_eq!(
            row,
            json!({"kind":"bodies","value":["test:model:body#2","test:model:body#1"]})
        );
        // Outside a set of bodies the repeat is still refused.
        assert!(selection(Some(&named_picks(&picks))).is_err());
    }
    // A mark with no other pick to repeat is not proof of anything.
    assert!(combine_selection(
        Some(&named_picks(&[alias])),
        "consumer",
        &plan,
        input_bodies
    )
    .is_err());
}

#[test]
fn repeated_picks_of_one_body_move_it_once() {
    let plan = input_plan();
    let twice = named_picks(&[picked(1, 2), picked(2, 1), picked(3, 2)]);
    assert_eq!(
        moved_bodies(Some(&twice), "consumer", &plan).unwrap(),
        ["test:model:body#2", "test:model:body#1"]
    );
    // A pick with several resolutions is refused: one moved pick names one body.
    let mut several = picked(3, 2);
    several["resolved"] = json!([{"kind":"body","value":"test:model:body#2"},
        {"kind":"body","value":"test:model:body#1"}]);
    let refused = moved_bodies(
        Some(&named_picks(&[picked(1, 2), several])),
        "consumer",
        &plan,
    )
    .unwrap_err();
    assert!(refused.contains("resolve to one identity"), "{refused}");
}

#[test]
fn repeated_picks_of_one_input_body_count_once() {
    let plan = input_plan();
    let twice = named_picks(&[picked(1, 2), picked(2, 1), picked(3, 2)]);
    assert_eq!(
        input_bodies(&twice, "consumer", &plan).unwrap(),
        ["test:model:body#2", "test:model:body#1"]
    );
}

#[test]
fn a_repeat_does_not_hide_a_pick_that_is_refused_on_its_own() {
    let plan = input_plan();
    let mut other_body = picked(3, 2);
    other_body["target"] = json!({"kind":"body","value":"test:model:body#1"});
    for picks in [
        [picked(1, 2), other_body.clone()],
        [other_body.clone(), picked(1, 2)],
    ] {
        let selected = named_picks(&picks);
        for error in [
            input_bodies(&selected, "consumer", &plan).unwrap_err(),
            moved_bodies(Some(&selected), "consumer", &plan).unwrap_err(),
            combine_selection(Some(&selected), "consumer", &plan, input_bodies).unwrap_err(),
        ] {
            assert!(error.contains("ambiguous"), "{error}");
        }
    }
    let mut several = picked(3, 2);
    several["resolved"] = json!([{"kind":"body","value":"test:model:body#2"},
        {"kind":"body","value":"test:model:body#1"}]);
    let mut instance = picked(3, 2);
    instance["context"] = json!({"occurrence":"instance"});
    for bad in [several, instance] {
        let selected = named_picks(&[picked(1, 2), bad]);
        assert!(input_bodies(&selected, "consumer", &plan).is_err());
        assert!(combine_selection(Some(&selected), "consumer", &plan, input_bodies).is_err());
    }
    let mut ambiguous = input_plan();
    let state = ambiguous.input_topologies[0].clone();
    ambiguous.input_topologies.push(state);
    let twice = named_picks(&[picked(1, 2), picked(3, 2)]);
    assert!(input_bodies(&twice, "consumer", &ambiguous)
        .unwrap_err()
        .contains("ambiguous"));
}

#[test]
fn repeated_faces_and_edges_stay_refused() {
    for expected in ["face", "edge"] {
        let pick = |name: u8| {
            json!({"target":{"kind":"feature_result","value":format!("test:design:feature#{name}")},
                "resolved":[{"kind":expected,"value":format!("test:model:{expected}#1")}]})
        };
        assert_eq!(
            named(Some(&named_picks(&[pick(1), pick(2)])), expected).unwrap_err(),
            "its body selection repeats a body"
        );
    }
}

#[test]
fn a_pinned_combine_operand_counts_one_body_once_and_a_seed_list_does_not() {
    let mut plan = input_plan();
    plan.positions.insert("test:design:feature#1".into(), 0);
    plan.positions.insert("consumer".into(), 1);
    let pick = json!({"target":{"kind":"feature_result","value":"test:design:feature#1"},
        "resolved":[{"kind":"body","value":"test:model:body#1"}]});
    let mut selected = named_picks(&[pick.clone(), pick]);
    selected["at"] = json!({"kind":"pinned","value":{"kind":"after",
        "value":{"kind":"feature","value":"test:design:feature#1"}}});
    let (row, _) = combine_selection(Some(&selected), "consumer", &plan, input_bodies).unwrap();
    assert_eq!(
        row,
        json!({"kind":"generated","value":{"bodies":[
            {"feature":"test:design:feature#1","local_id":"test:model:body#1"}]}})
    );
    assert!(
        crate::design_history::pattern::generated_seeds(&selected, "consumer", &plan, false)
            .is_err()
    );
}

#[test]
fn face_edits_accept_a_source_record_beside_a_proven_input_face() {
    let design = json!({"scopes":[{"definition":"part","roots":["root"]}],
        "containers":[{"kind":"ordered","value":{"id":"root","kind":"timeline","members":[]}}]});
    let mut plan = Plan::new(&design).unwrap();
    let plane =
        |z: i32| json!({"kind":"plane","origin":{"x":0,"y":0,"z":z},"normal":{"x":0,"y":0,"z":1}});
    plan.input_topologies = vec![json!({"id":"input","input_of":"consumer",
        "faces":["low","high"],"face_geometry":[
            {"face":"low","surface":plane(0),"reversed":false},
            {"face":"high","surface":plane(7),"reversed":false}]})];
    let sketches = Sketches::new(&design);
    let binder = Binder::new(&design);
    let delete = |picks: Value| {
        let operation = json!({"kind":"delete_faces","value":{
            "faces":{"at":{"kind":"input"},"picks":{"kind":"named","value":picks}},
            "heal":{"kind":"extend"},"native_options":{},"source_settings":{}}});
        project(&operation, "consumer", &plan, &sketches, &binder).map(|(row, _)| row)
    };
    let record = json!({"codec":"synthetic","value":{"kind":"integers","value":[7]}});
    let low = json!({"target":{"kind":"feature_result","value":"test:design:feature#1"},
        "resolved":[{"kind":"face","value":"low"}]});
    for high in [
        json!({"target":{"kind":"native","value":{}},"native":record,
            "resolved":[{"kind":"face","value":"high"}]}),
        json!({"target":{"kind":"feature_result","value":"test:design:feature#1"},
            "native":record,"resolved":[{"kind":"face","value":"high"}]}),
        json!({"target":{"kind":"native","value":{}},"native":record,
            "witness":{"surface":plane(7)}}),
    ] {
        let row = delete(json!([low, high])).unwrap();
        assert_eq!(row["kind"], "delete_face");
        assert_eq!(
            row["value"]["faces"]["value"]["faces"],
            json!(["low", "high"])
        );
        assert_eq!(row["value"]["faces"]["value"]["state"], "input");
    }
    for unproven in [
        json!({"target":{"kind":"native","value":{}},"native":record}),
        json!({"target":{"kind":"native","value":{}},"native":record,
            "resolved":[{"kind":"face","value":"later"}]}),
        json!({"target":{"kind":"native","value":{}},"witness":{"surface":plane(3)}}),
    ] {
        let refused = delete(json!([low, unproven])).unwrap_err();
        assert!(
            refused.contains("neither a resolved input face"),
            "{refused}"
        );
    }
}

#[test]
fn face_picks_bind_by_identity_beside_a_source_name_and_witness() {
    let design = json!({"scopes":[{"definition":"part","roots":["root"]}], "containers":[{"kind":"ordered","value":{"id":"root","kind":"timeline","members":[]}}]});
    let mut plan = Plan::new(&design).unwrap();
    plan.input_topologies =
        vec![json!({"id":"input","input_of":"consumer","faces":["test:brep:face#1"]})];
    let mut selection = json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[{
        "target":{"kind":"native","value":{}},
        "native":{"codec":"f3d","value":{"kind":"integers","value":[3]}},
        "witness":{"point":{"x":1.0,"y":2.0,"z":3.0},"curves":[]},
        "resolved":[{"kind":"face","value":"test:brep:face#1"}]}]}});
    assert_eq!(
        historical(Some(&selection), "consumer", &plan).unwrap()["value"]["faces"],
        json!(["test:brep:face#1"])
    );

    // A part of the entity changes what is picked, so it is still refused.
    let mut restricted = selection.clone();
    restricted["picks"]["value"][0]["domain"] =
        json!({"kind":"fragment","value":{"index":0,"count":2}});
    assert!(historical(Some(&restricted), "consumer", &plan).is_err());

    // Without a resolved identity the name alone picks nothing.
    selection["picks"]["value"][0]
        .as_object_mut()
        .unwrap()
        .remove("resolved");
    assert_eq!(
        historical(Some(&selection), "consumer", &plan).unwrap_err(),
        "one of its face picks has neither a resolved input face nor a surface that only one input face has"
    );
}

#[test]
fn native_picks_refuse_what_their_identity_does_not_settle() {
    let design = json!({"scopes":[{"definition":"part","roots":["root"]}], "containers":[{"kind":"ordered","value":{"id":"root","kind":"timeline","members":[]}}]});
    let mut plan = Plan::new(&design).unwrap();
    let plane = json!({"kind":"plane","origin":{"x":0.0,"y":0.0,"z":7.0},"normal":{"x":0.0,"y":0.0,"z":1.0},"u_axis":{"x":1.0,"y":0.0,"z":0.0}});
    plan.input_topologies = vec![json!({"id":"input","input_of":"consumer",
        "faces":["test:brep:face#1","test:brep:face#2"],"bodies":["test:model:body#1"],
        "face_geometry":[{"face":"test:brep:face#1","surface":plane}]})];
    let face = json!({"kind":"face","value":"test:brep:face#1"});
    let selection = |resolved: Value, extra: Value| {
        let mut pick = json!({"target":{"kind":"native","value":{}},"resolved":resolved});
        pick.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[pick]}})
    };
    let context = json!({"context":{"kind":"definition","value":{"definition":"test:model:product-definition#1"}}});
    let resolution = json!({"resolution":{"kind":"alias"}});
    for extra in [context, resolution] {
        assert!(historical(
            Some(&selection(json!([face]), extra.clone())),
            "consumer",
            &plan
        )
        .is_err());
        let body = json!([{"kind":"body","value":"test:model:body#1"}]);
        assert!(input_bodies(&selection(body, extra), "consumer", &plan).is_err());
    }
    let outside = json!([{"kind":"face","value":"test:brep:face#9"}]);
    assert_eq!(
        historical(Some(&selection(outside, json!({}))), "consumer", &plan).unwrap_err(),
        "one of its face picks has neither a resolved input face nor a surface that only one input face has"
    );
    // A face operand is a list: one pick may name several faces, each held by the input.
    let two = json!([face, {"kind":"face","value":"test:brep:face#2"}]);
    let both = historical(Some(&selection(two, json!({}))), "consumer", &plan).unwrap();
    assert_eq!(
        both["value"]["faces"],
        json!(["test:brep:face#1", "test:brep:face#2"])
    );
    let one_outside = json!([face, {"kind":"face","value":"test:brep:face#9"}]);
    assert!(historical(Some(&selection(one_outside, json!({}))), "consumer", &plan).is_err());

    // The same plane stated from another of its points, facing the other way, agrees.
    let witness = |z: f64, normal: f64| {
        json!({"witness":{"curves":[],"surface":{"kind":"plane",
        "origin":{"x":4.0,"y":5.0,"z":z},"normal":{"x":0.0,"y":0.0,"z":normal},
        "u_axis":{"x":1.0,"y":0.0,"z":0.0}}}})
    };
    assert!(historical(
        Some(&selection(json!([face]), witness(7.0, -1.0))),
        "consumer",
        &plan
    )
    .is_ok());
    assert!(historical(
        Some(&selection(json!([face]), witness(8.0, 1.0))),
        "consumer",
        &plan
    )
    .unwrap_err()
    .contains("differs from that face"));
    // A normal rounded in its tenth digit, stated from an origin 500 mm along the plane.
    let rounded = json!({"witness":{"curves":[],"surface":{"kind":"plane",
        "origin":{"x":500.0,"y":0.0,"z":7.0},"normal":{"x":1e-10,"y":0.0,"z":1.0},
        "u_axis":{"x":1.0,"y":0.0,"z":0.0}}}});
    assert!(historical(Some(&selection(json!([face]), rounded)), "consumer", &plan).is_ok());
    // A face whose surface the state does not state has nothing to differ from.
    let other = json!([{"kind":"face","value":"test:brep:face#2"}]);
    assert!(historical(
        Some(&selection(other, witness(8.0, 1.0))),
        "consumer",
        &plan
    )
    .is_ok());
}

#[test]
fn an_earlier_result_is_not_bound_by_a_witnessed_native_pick() {
    let design = json!({"scopes":[{"definition":"part","roots":["root"]}], "containers":[{"kind":"ordered","value":{"id":"root","kind":"timeline","members":[]}}]});
    let mut plan = Plan::new(&design).unwrap();
    plan.positions.insert("maker".into(), 0);
    plan.positions.insert("consumer".into(), 1);
    plan.result_topologies =
        vec![json!({"output_of":"maker","members":[{"kind":"body","id":"test:model:body#1"}]})];
    let mut selection = json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[{
        "target":{"kind":"native","value":{}},"witness":{"curves":[],"point":{"x":0.0,"y":0.0,"z":0.0}},
        "resolved":[{"kind":"body","value":"test:model:body#1"}]}]}});
    assert_eq!(
        combine_selection(Some(&selection), "consumer", &plan, input_bodies).unwrap_err(),
        "its body pick states a witness, but the body is not in this step's input"
    );
    selection["picks"]["value"][0]
        .as_object_mut()
        .unwrap()
        .remove("witness");
    let (row, _) = combine_selection(Some(&selection), "consumer", &plan, input_bodies).unwrap();
    assert_eq!(row["kind"], "generated");
}

#[test]
fn a_split_body_with_the_sources_record_beside_it_binds_in_the_input_state() {
    let plane = "test:design:feature#plane";
    let design = json!({"scopes":[{"definition":"part","roots":["root"]}],
        "containers":[{"kind":"ordered","value":{"id":"root","kind":"timeline","members":[]}}]});
    let mut plan = Plan::new(&design).unwrap();
    plan.features.insert(
        plane.into(),
        Box::leak(Box::new(
            json!({"id":plane,"definition":{"operation":{"kind":"datum","value":{}}}}),
        )),
    );
    let sketches = Sketches::new(&design);
    let binder = Binder::new(&design);
    let operation = fusion_split("body", "bodies", datum_target(), true);
    plan.input_topologies =
        vec![json!({"id":"input","input_of":"split","bodies":["test:model:body#1"]})];
    let (row, _) = project(&operation, "split", &plan, &sketches, &binder).unwrap();
    assert_eq!(
        row["value"]["targets"],
        json!({"kind":"historical","value":{"state":"input","bodies":["test:model:body#1"]}})
    );
    // The geometry cadmpeg may cache beside a body pick does not change which body it is.
    let mut witnessed = operation.clone();
    witnessed["value"]["mode"]["targets"]["picks"]["value"][0]["witness"] =
        json!({"curves":[],"point":{"x":0.0,"y":0.0,"z":0.0}});
    let (same, _) = project(&witnessed, "split", &plan, &sketches, &binder).unwrap();
    assert_eq!(same["value"]["targets"], row["value"]["targets"]);
    // A body that is not in the split's input state is not taken from elsewhere.
    plan.input_topologies[0]["bodies"] = json!(["test:model:body#2"]);
    assert!(project(&operation, "split", &plan, &sketches, &binder).is_err());
}

#[test]
fn a_producer_of_several_bodies_is_settled_only_by_the_bodies_the_step_changed() {
    let design = json!({"scopes":[{"definition":"part","roots":["root"]}],
        "containers":[{"kind":"ordered","value":{"id":"root","kind":"timeline","members":[]}}]});
    let mut plan = Plan::new(&design).unwrap();
    plan.positions = [("maker", 0), ("other", 1), ("consumer", 2), ("later", 3)]
        .map(|(id, at)| (id.to_owned(), at))
        .into();
    plan.target_producers = [
        ("maker", vec!["a", "b"]),
        ("other", vec!["c"]),
        ("later", vec!["a"]),
    ]
    .map(|(id, made)| (id.to_owned(), made.into_iter().map(str::to_owned).collect()))
    .into();
    plan.input_topologies =
        vec![json!({"id":"input","input_of":"consumer","bodies":["a","b","c"]})];
    let selection = |producers: &[&str]| {
        let picks: Vec<_> = producers
            .iter()
            .map(|id| json!({"target":{"kind":"feature_result","value":id}}))
            .collect();
        json!({"kind":"selected","at":{"kind":"input"},"picks":{"kind":"named","value":picks}})
    };
    let mut proof = |changed: Result<&[&str], &str>, producers: &[&str]| {
        plan.step_changes.insert(
            "consumer".into(),
            changed
                .map(|bodies| bodies.iter().map(|body| (*body).to_owned()).collect())
                .map_err(str::to_owned),
        );
        changed_targets(&selection(producers), "consumer", &plan).unwrap()
    };
    assert_eq!(
        proof(Ok(&["b"]), &["maker"]),
        Ok(Some(vec!["b".to_owned()]))
    );
    assert_eq!(
        proof(Ok(&["a", "b", "c"]), &["maker", "other", "maker"]),
        Ok(None)
    );
    for (changed, producers, reason) in [
        (
            Err("no state"),
            &["maker"][..],
            "made 2 bodies, and no state",
        ),
        (Ok(&["a", "b"][..]), &["maker"][..], "name 1 bodies"),
        (Ok(&["c"][..]), &["maker"][..], "are not the ones"),
        (Ok(&["gone"][..]), &["maker"][..], "not in its input"),
        (
            Ok(&["a", "b"][..]),
            &["maker", "later"][..],
            "does not come earlier",
        ),
        (
            Ok(&["a", "b"][..]),
            &["maker", "unknown"][..],
            "does not come earlier",
        ),
    ] {
        let error = proof(changed, producers).unwrap_err();
        assert!(error.contains(reason), "{error}");
    }
    let many = proof(Ok(&["a"]), &["maker"; 17]).unwrap_err();
    assert!(many.contains("at most 16"), "{many}");
    plan.positions.insert("unstored".into(), 0);
    plan.step_changes
        .insert("consumer".into(), Ok(vec!["a".into(), "c".into()]));
    let error = changed_targets(&selection(&["maker", "unstored"]), "consumer", &plan)
        .unwrap()
        .unwrap_err();
    assert!(error.contains("no stored result"), "{error}");
    // Without the states of a step, the earlier reading stands.
    plan.step_changes.clear();
    assert!(changed_targets(&selection(&["maker"]), "consumer", &plan).is_none());
}

#[test]
fn delete_and_move_resolve_only_proven_input_bodies() {
    let design = json!({"scopes":[{"definition":"part","roots":["root"]}],
        "containers":[{"kind":"ordered","value":{"id":"root","kind":"timeline","members":[]}}]});
    let mut plan = Plan::new(&design).unwrap();
    let surface = json!({"kind":"plane","origin":{"x":0,"y":0,"z":7},"normal":{"x":0,"y":0,"z":1}});
    plan.input_topologies = vec![json!({"id":"input","input_of":"consumer",
        "bodies":["test:model:body#1","test:model:body#2"],"faces":["test:model:face#1"],
        "face_owners":[{"face":"test:model:face#1","body":"test:model:body#1"}],
        "face_geometry":[{"face":"test:model:face#1","surface":surface,"reversed":false}]})];
    plan.input_topologies_by_feature = [("consumer".to_owned(), vec![0])].into();
    let sketches = Sketches::new(&design);
    let binder = Binder::new(&design);
    for operation in ["delete_bodies", "transform_bodies"] {
        for pick in [
            json!({"target":{"kind":"feature_result","value":"test:design:feature#1"},"resolved":[{"kind":"body","value":"test:model:body#1"}]}),
            json!({"target":{"kind":"native","value":{}},"resolved":[{"kind":"body","value":"test:model:body#1"}]}),
            json!({"target":{"kind":"native","value":{}},"witness":{"surface":surface}}),
        ] {
            let mut op = json!({"kind":operation,"value":{
                "bodies":{"at":{"kind":"input"},"picks":{"kind":"named","value":[pick]}},
                "native_options":{},"source_settings":{}}});
            if operation == "delete_bodies" {
                op["value"]["retain"] = json!("delete_selected");
                if op
                    .pointer("/value/bodies/picks/value/0/target/kind")
                    .and_then(Value::as_str)
                    == Some("feature_result")
                {
                    let _: cadmpeg_ir::design::ops::body::DeleteBodies =
                        serde_json::from_value(op["value"].clone()).unwrap();
                }
            } else {
                op["value"]["mode"] = json!({"kind":"move"});
                op["value"]["transformation"] = json!({"steps":[{"kind":"translate","value":{
                    "direction":{"resolved":[0,1,0]},"distance":{"kind":"literal","value":7}}}]});
            }
            let (row, _) = project(&op, "consumer", &plan, &sketches, &binder).unwrap();
            // A Move the source already resolves keeps its plain identity; every other
            // selection is bound to the input state that proves it.
            let selected = &row["value"]["bodies"];
            if selected["kind"] == "bodies" {
                assert_eq!(operation, "transform_bodies");
                assert_eq!(selected["value"], json!(["test:model:body#1"]));
            } else {
                assert_eq!(selected["kind"], "historical");
                assert_eq!(selected["value"]["state"], "input");
                assert_eq!(selected["value"]["bodies"], json!(["test:model:body#1"]));
            }
            for bad in [
                json!({"target":{"kind":"native","value":{}}}),
                json!({"target":{"kind":"body","value":"unknown"}}),
                json!({"target":{"kind":"native","value":{}},"resolved":[]}),
                json!({"target":{"kind":"native","value":{}},"resolved":[{"kind":"body","value":"test:model:body#1"},{"kind":"body","value":"test:model:body#2"}]}),
                json!({"target":{"kind":"body","value":"test:model:body#1"},"context":{}}),
                json!({"target":{"kind":"body","value":"test:model:body#1"},"domain":{}}),
            ] {
                op["value"]["bodies"]["picks"]["value"] = json!([bad]);
                assert!(project(&op, "consumer", &plan, &sketches, &binder).is_err());
            }
            op["value"]["bodies"]["picks"]["value"] =
                json!([{"target":{"kind":"native","value":{}}}]);
            assert!(project(&op, "consumer", &plan, &sketches, &binder)
                .unwrap_err()
                .contains("provide a resolved input body or face/edge witness"));
        }
    }
    // A pick only the source can read is the body the states show was taken out, as long as
    // there are as many such bodies as different picks.
    let unread = |id: u32| {
        json!({"target":{"kind":"native","value":{}},
            "native":{"codec":"f3d","value":{"kind":"integers","value":[id]}}})
    };
    let removal = |picks: Vec<Value>| {
        json!({"kind":"delete_bodies","value":{"retain":"delete_selected",
            "bodies":{"at":{"kind":"input"},"picks":{"kind":"named","value":picks}},
            "native_options":{},"source_settings":{}}})
    };
    let removed = |plan: &Plan, picks: Vec<Value>| {
        project(&removal(picks), "consumer", plan, &sketches, &binder)
            .map(|(row, _)| row["value"]["bodies"]["value"]["bodies"].clone())
    };
    assert!(removes_an_unread_body(&removal(vec![unread(7)])));
    assert!(removed(&plan, vec![unread(7)]).is_err());
    plan.removed_bodies = [("consumer".to_owned(), vec!["test:model:body#2".to_owned()])].into();
    assert_eq!(
        removed(&plan, vec![unread(7)]).unwrap(),
        json!(["test:model:body#2"])
    );
    assert!(removed(&plan, vec![unread(7), unread(7)]).is_err());
    assert!(removed(&plan, vec![unread(7), unread(8)]).is_err());
    // Two bodies went and the step picks one: either could be meant, so the reason stays.
    plan.removed_bodies = [(
        "consumer".to_owned(),
        vec![
            "test:model:body#1".to_owned(),
            "test:model:body#2".to_owned(),
        ],
    )]
    .into();
    assert!(removed(&plan, vec![unread(7)])
        .unwrap_err()
        .contains("provide a resolved input body or face/edge witness"));
    assert_eq!(
        removed(&plan, vec![unread(7), unread(8)]).unwrap(),
        json!(["test:model:body#1", "test:model:body#2"])
    );
    plan.removed_bodies = [("consumer".to_owned(), vec!["test:model:body#9".to_owned()])].into();
    assert!(removed(&plan, vec![unread(7)]).is_err());
    let op = json!({"kind":"delete_bodies","value":{"retain":"keep_selected","native_options":{},"source_settings":{}}});
    assert!(project(&op, "consumer", &plan, &sketches, &binder)
        .unwrap_err()
        .contains("keep_selected"));
    // The source can resolve a Move to an identity its stored input state does not use, and
    // the order it states is kept; one pick naming two bodies is refused.
    let mut op = json!({"kind":"transform_bodies","value":{"mode":{"kind":"move"},
        "transformation":{"steps":[{"kind":"translate","value":{
            "direction":{"resolved":[0,1,0]},"distance":{"kind":"literal","value":7}}}]},
        "bodies":{"at":{"kind":"input"},"picks":{"kind":"named","value":[
            {"target":{"kind":"feature_result","value":"test:design:feature#1"},
             "resolved":[{"kind":"body","value":"test:model:body#9"}]},
            {"target":{"kind":"feature_result","value":"test:design:feature#2"},
             "resolved":[{"kind":"body","value":"test:model:body#8"}]}]}},
        "native_options":{},"source_settings":{}}});
    let (row, _) = project(&op, "consumer", &plan, &sketches, &binder).unwrap();
    assert_eq!(
        row["value"]["bodies"]["value"],
        json!(["test:model:body#9", "test:model:body#8"])
    );
    op["value"]["bodies"]["picks"]["value"] = json!([
        {"target":{"kind":"feature_result","value":"test:design:feature#1"},
         "resolved":[{"kind":"body","value":"test:model:body#1"},{"kind":"body","value":"test:model:body#2"}]}]);
    assert!(project(&op, "consumer", &plan, &sketches, &binder)
        .unwrap_err()
        .contains("resolve to one identity"));
    // Without a stored input state, a resolved Move still names its bodies; a native pick does not.
    let mut stateless = Plan::new(&design).unwrap();
    stateless.input_topologies.clear();
    let mut op = json!({"kind":"transform_bodies","value":{"mode":{"kind":"move"},
        "transformation":{"steps":[{"kind":"translate","value":{
            "direction":{"resolved":[0,1,0]},"distance":{"kind":"literal","value":7}}}]},
        "bodies":{"at":{"kind":"input"},"picks":{"kind":"named","value":[
            {"target":{"kind":"feature_result","value":"test:design:feature#1"},
             "resolved":[{"kind":"body","value":"test:model:body#1"}]}]}},
        "native_options":{},"source_settings":{}}});
    let (row, _) = project(&op, "consumer", &stateless, &sketches, &binder).unwrap();
    assert_eq!(
        row["value"]["bodies"]["value"],
        json!(["test:model:body#1"])
    );
    op["value"]["bodies"]["picks"]["value"][0]["target"] = json!({"kind":"native","value":{}});
    assert!(project(&op, "consumer", &stateless, &sketches, &binder).is_err());
    plan.input_topologies[0]["bodies"] = json!(["test:model:body#2"]);
    let selection = |id: &str| json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[{"target":{"kind":"body","value":id}}]}});
    assert_eq!(
        input_bodies(&selection("test:model:body#2"), "consumer", &plan).unwrap(),
        ["test:model:body#2"]
    );
    assert!(input_bodies(&selection("test:model:body#1"), "consumer", &plan).is_err());
}

#[test]
fn a_split_takes_dependency_identities_as_provenance() {
    let list = json!({"kind":"list","value":[
        {"kind":"text","value":{"kind":"literal","value":"synthetic"}}]});
    for name in [
        "onshape:dependency_feature_ids",
        "onshape:dependency_operation_ids",
    ] {
        let mut operation = split_by_a_face("face", "faces", "extended");
        operation["value"]["source_settings"] = json!({name: list});
        assert_eq!(
            normalize(&operation).unwrap()["kind"],
            "split_face",
            "{name}"
        );
        operation["value"]["source_settings"] =
            json!({name: {"kind":"bool","value":{"kind":"literal","value":true}}});
        let why = normalize(&operation).unwrap_err();
        assert!(why.contains(name), "{why}");
    }
}

#[test]
fn a_face_split_names_an_extension_that_is_not_read() {
    let mut operation = split_by_a_face("face", "faces", "extended");
    operation["value"]["mode"]["tools"]
        .as_object_mut()
        .unwrap()
        .remove("extend");
    let why = normalize(&operation).unwrap_err();
    assert!(why.contains("\"Extend Splitting Tool\""), "{why}");
    // A projected split states no extension: its method is what stops it.
    operation["value"]["mode"]["method"] =
        json!({"kind":"project","value":{"kind":"surface_normal"}});
    let why = normalize(&operation).unwrap_err();
    assert!(why.contains("split method"), "{why}");
}

#[test]
fn only_recorded_dependencies_are_no_boolean_option() {
    let ids = json!({"onshape:dependency_feature_ids":{"kind":"list","value":[]}});
    let op = |arena: &str| {
        let mut op = json!({"kind":"combine","value":{"tools_after":"kept","op":{"kind":"cut"},
            "native_options":{},"source_settings":{}}});
        op["value"][arena] = ids.clone();
        normalize(&op)
    };
    assert!(op("source_settings").is_ok());
    assert!(op("native_options").is_err());
}

fn unread_pick(id: u32) -> Value {
    json!({"target":{"kind":"native","value":{}},
        "native":{"codec":"f3d","value":{"kind":"integers","value":[id]}}})
}

/// A plan whose step `consumer` is `operation`, with `held` input bodies of which the states
/// show `changed` changed and `gone` gone.
fn touched_plan(operation: Value, held: &[&str], changed: &[&str], gone: &[&str]) -> Plan<'static> {
    let owned = |ids: &[&str]| ids.iter().map(|id| (*id).to_owned()).collect::<Vec<_>>();
    let mut plan = input_plan();
    plan.input_topologies[0]["bodies"] = json!(held);
    plan.features.insert(
        "consumer".to_owned(),
        Box::leak(Box::new(json!({"definition":{"operation":operation}}))),
    );
    plan.touched_bodies.insert(
        "consumer".to_owned(),
        Ok(crate::design_history::states::Touched {
            held: owned(held),
            changed: owned(changed),
            gone: owned(gone),
            made: Vec::new(),
        }),
    );
    plan
}

#[test]
fn the_states_around_a_join_settle_the_targets_only_the_source_reads() {
    let targets = named_picks(&[unread_pick(7), unread_pick(8)]);
    let join = json!({"kind":"extrude","value":{"output":{"boolean":
        {"kind":"apply","op":{"kind":"join"},"targets":targets}}}});
    assert!(reads_touched_bodies(&join));
    let held = ["a", "b", "c"];
    let plan = touched_plan(join.clone(), &held, &["a"], &["c"]);
    assert_eq!(
        input_body_list(&targets, "consumer", &plan).unwrap(),
        ["a", "c"]
    );
    // Three bodies changed for two picks: any two of them could be meant.
    let plan = touched_plan(join.clone(), &held, &["a", "b"], &["c"]);
    assert!(input_body_list(&targets, "consumer", &plan)
        .unwrap_err()
        .contains("where it picks 2"));
    // A resolved pick of a body the step left alone is contradicted.
    let mixed = named_picks(&[
        json!({"target":{"kind":"body","value":"b"}}),
        unread_pick(8),
    ]);
    let mut operation = join;
    operation["value"]["output"]["boolean"]["targets"] = mixed.clone();
    let plan = touched_plan(operation, &held, &["a"], &["c"]);
    assert!(input_body_list(&mixed, "consumer", &plan)
        .unwrap_err()
        .contains("no change to a body"));
}

#[test]
fn the_only_input_body_is_the_target_unless_the_step_made_another_beside_it() {
    let targets = named_picks(&[unread_pick(7)]);
    let join = json!({"kind":"extrude","value":{"output":{"boolean":
        {"kind":"apply","op":{"kind":"join"},"targets":targets}}}});
    let mut plan = touched_plan(join, &["a"], &[], &[]);
    assert_eq!(input_bodies(&targets, "consumer", &plan).unwrap(), ["a"]);
    if let Some(Ok(touched)) = plan.touched_bodies.get_mut("consumer") {
        touched.made = vec!["new".to_owned()];
    }
    assert!(input_bodies(&targets, "consumer", &plan)
        .unwrap_err()
        .contains("a new body beside"));
}

#[test]
fn the_states_around_a_move_settle_a_pick_of_a_body_its_input_does_not_hold() {
    let stated = |id: &str| {
        let mut pick = unread_pick(7);
        pick["resolved"] = json!([{"kind":"body","value":id}]);
        pick
    };
    let move_of = |mode: &str, picks: &[Value]| json!({"kind":"transform_bodies","value":{"mode":{"kind":mode},"bodies":named_picks(picks)}});
    let held = ["a", "b", "c"];
    let settle = |picks: &[Value], changed: &[&str], gone: &[&str], made: &[&str]| {
        let operation = move_of("move", picks);
        let mut plan = touched_plan(operation, &held, changed, gone);
        assert!(needs_states(
            plan.features["consumer"]
                .pointer("/definition/operation")
                .unwrap(),
            &plan.input_topologies[0]
        ));
        if let Some(Ok(touched)) = plan.touched_bodies.get_mut("consumer") {
            touched.made = made.iter().map(|id| (*id).to_owned()).collect();
        }
        input_bodies(&named_picks(picks), "consumer", &plan)
    };
    // The one moved body, under the same id or gone on under the one the pick states.
    assert_eq!(settle(&[stated("later")], &["b"], &[], &[]).unwrap(), ["b"]);
    assert_eq!(
        settle(&[stated("later")], &[], &["b"], &["later"]).unwrap(),
        ["b"]
    );
    assert_eq!(settle(&[unread_pick(7)], &["b"], &[], &[]).unwrap(), ["b"]);
    let beside = [
        stated("later"),
        json!({"target":{"kind":"body","value":"c"}}),
    ];
    assert_eq!(settle(&beside, &["b", "c"], &[], &[]).unwrap(), ["b", "c"]);
    let refused =
        |picks: &[Value], changed: &[&str], gone: &[&str], made: &[&str], reason: &str| {
            let why = settle(picks, changed, gone, made).unwrap_err();
            assert!(why.contains(reason), "{why}");
            assert!(why.starts_with(ABSENT), "{why}");
        };
    let one = [stated("later")];
    refused(&one, &["a", "b"], &[], &[], "where it picks 1");
    refused(&one, &[], &[], &[], "0 input bodies moved");
    refused(&one, &[], &["b"], &[], "no pick names");
    refused(&one, &[], &["b"], &["another"], "no pick names");
    refused(&beside, &["a", "b"], &[], &[], "no change to a body");
    // A copy leaves its body as it is, and a pick the input holds needs no states.
    let input = json!({"bodies":held});
    assert!(!needs_states(&move_of("copy", &[stated("later")]), &input));
    assert!(!needs_states(&move_of("move", &[stated("a")]), &input));
}

#[test]
fn a_combine_takes_the_changed_body_as_target_and_the_consumed_one_as_tool() {
    let target = named_picks(&[unread_pick(7)]);
    let tools = named_picks(&[unread_pick(8)]);
    let combine = json!({"kind":"combine","value":{"target":target,"tools":tools,
        "tools_after":"consumed"}});
    assert!(reads_touched_bodies(&combine));
    let held = ["a", "b", "c"];
    let plan = touched_plan(combine.clone(), &held, &["b"], &["a"]);
    assert_eq!(input_bodies(&target, "consumer", &plan).unwrap(), ["b"]);
    assert_eq!(input_body_list(&tools, "consumer", &plan).unwrap(), ["a"]);
    // Two bodies went for one tool, and two changed for one target.
    for (changed, gone) in [
        (["b"].as_slice(), ["a", "c"].as_slice()),
        (["b", "c"].as_slice(), ["a"].as_slice()),
    ] {
        let plan = touched_plan(combine.clone(), &held, changed, gone);
        assert!(input_bodies(&target, "consumer", &plan).is_err());
        assert!(input_body_list(&tools, "consumer", &plan).is_err());
    }
}

#[test]
fn a_split_by_a_face_takes_the_one_face_on_the_surface_that_holds_the_picked_point() {
    let design = json!({"scopes":[{"definition":"part","roots":["root"]}],
        "containers":[{"kind":"ordered","value":{"id":"root","kind":"timeline","members":[]}}]});
    let mut plan = Plan::new(&design).unwrap();
    let at = |x: f64, y: f64| json!({"x":x,"y":y,"z":7.0});
    let plane = json!({"kind":"plane","origin":at(-50.0, 0.0),"normal":{"x":0.0,"y":0.0,"z":1.0},
        "u_axis":{"x":1.0,"y":0.0,"z":0.0}});
    let mut edges = Vec::new();
    for (face, low) in [("left", 0.0), ("right", 20.0)] {
        let corners = [
            (low, 0.0),
            (low + 9.0, 0.0),
            (low + 9.0, 9.0),
            (low, 9.0),
            (low, 0.0),
        ];
        for (side, ends) in corners.windows(2).enumerate() {
            edges.push(
                json!({"edge":format!("{face}{side}"),"curve_kind":"line","faces":[face],
                "start":at(ends[0].0, ends[0].1),"end":at(ends[1].0, ends[1].1)}),
            );
        }
    }
    plan.input_topologies = vec![json!({"id":"input","input_of":"consumer",
        "bodies":["body"],"faces":["left","right"],"edge_geometry":edges,"face_geometry":[
            {"face":"left","surface":plane,"reversed":false},
            {"face":"right","surface":plane,"reversed":false}]})];
    let faces = |witness: Value| {
        let selection = json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[
            {"target":{"kind":"native","value":{}},"witness":witness}]}});
        historical(Some(&selection), "consumer", &plan).map(|row| row["value"]["faces"].clone())
    };
    let picked = |x: f64| faces(json!({"curves":[],"surface":plane,"point":at(x, 4.0)}));
    assert_eq!(picked(3.0).unwrap(), json!(["left"]));
    assert_eq!(picked(24.0).unwrap(), json!(["right"]));
    // Between the faces, or with the shared surface alone, no face is proven.
    for refused in [picked(15.0), faces(json!({"curves":[],"surface":plane}))] {
        assert!(refused
            .unwrap_err()
            .contains("neither a resolved input face"));
    }
}

/// The split feature's id: only a SolidWorks split is read from its stored result.
const SOLIDWORKS_SPLIT: &str = "sldprt:design:feature#split";

/// A plan with a body maker, two datum planes and a sketch around the feature `split`. The
/// split's input state holds one body with a flat and a round face.
fn split_plan(design: &Value) -> Plan<'_> {
    let mut plan = Plan::new(design).unwrap();
    for (id, position) in [
        ("maker", 0),
        ("plane", 1),
        (SOLIDWORKS_SPLIT, 2),
        ("later", 3),
    ] {
        plan.positions.insert(id.into(), position);
        let kind = if id == "maker" { "extrude" } else { "datum" };
        plan.features.insert(
            id.into(),
            Box::leak(Box::new(
                json!({"id":id,"definition":{"operation":{"kind":kind}}}),
            )),
        );
    }
    plan.input_topologies = vec![json!({"id":"input","input_of":SOLIDWORKS_SPLIT,
        "bodies":["test:model:body#1","test:model:body#2"],
        "faces":["test:model:face#flat","test:model:face#round"],
        "face_geometry":[
            {"face":"test:model:face#flat","surface":{"kind":"plane"},"reversed":false},
            {"face":"test:model:face#round","surface":{"kind":"cylinder"},"reversed":false}]})];
    plan
}

/// Native picks of entities the state before the split holds, with their source record names.
fn native_picks(expected: &str, ids: &[&str]) -> Value {
    let picks: Vec<Value> = ids
        .iter()
        .enumerate()
        .map(|(n, id)| {
            json!({"target":{"kind":"native","value":{}},
                "native":{"codec":"sldprt","value":{"kind":"integers","value":[n]}},
                "resolved":[{"kind":expected,"value":id}]})
        })
        .collect();
    json!({"at":{"kind":"input"},"native":["test:record#1"],"picks":{"kind":"named","value":picks}})
}

fn datum_picks(ids: &[&str]) -> Value {
    let picks: Vec<Value> = ids
        .iter()
        .map(|id| json!({"target":{"kind":"datum","value":{"feature":id}}}))
        .collect();
    json!({"at":{"kind":"input"},"picks":{"kind":"named","value":picks}})
}

fn plane_tool(id: &str) -> Value {
    json!({"kind":"plane","after":[],"resolved_in":{},"inputs":[{
        "role":{"subject":"whole","relation":{"kind":"coincident"}},
        "reference":{"kind":"picks","value":datum_picks(&[id])}}]})
}

fn split_operation(targets: Value, tools: Value) -> Value {
    json!({"kind":"split","value":{"native_options":{},"source_settings":{},
        "mode":{"kind":"by_tools","targets":targets,"tools":tools}}})
}

const EMPTY_DESIGN: &str = r#"{"scopes":[{"definition":"part","roots":["root"]}],
    "containers":[{"kind":"ordered","value":{"id":"root","kind":"timeline","members":[]}}]}"#;

fn projected_split(operation: &Value) -> Projection {
    let design: Value = serde_json::from_str(EMPTY_DESIGN).unwrap();
    let plan = split_plan(&design);
    project(
        operation,
        SOLIDWORKS_SPLIT,
        &plan,
        &Sketches::new(&design),
        &Binder::new(&design),
    )
}

#[test]
fn a_split_without_a_stated_result_keeps_its_one_body_and_its_plane_or_face() {
    let body = native_picks("body", &["test:model:body#1"]);
    let (row, used) = projected_split(&split_operation(body.clone(), plane_tool("plane"))).unwrap();
    assert_eq!(
        row,
        json!({"kind":"split_body","value":{
            "targets":{"kind":"historical","value":{"state":"input","bodies":["test:model:body#1"]}},
            "tool":{"kind":"plane","value":{"plane":"plane"}},
            "kept":{"kind":"stored_result"}}})
    );
    assert_eq!(used, ["plane"]);

    let face = json!({"kind":"geometry","tools":native_picks("face", &["test:model:face#flat"])});
    let (row, used) = projected_split(&split_operation(body, face)).unwrap();
    assert_eq!(row["value"]["tool"]["kind"], "faces");
    assert_eq!(
        row["value"]["tool"]["value"]["value"]["faces"],
        json!(["test:model:face#flat"])
    );
    assert!(used.is_empty());
}

#[test]
fn a_split_without_a_stated_result_names_the_operand_it_is_missing() {
    let one = || native_picks("body", &["test:model:body#1"]);
    let geometry = |tools: Value| json!({"kind":"geometry","tools":tools});
    let unread = json!({"at":{"kind":"input"},"picks":{"kind":"unread"}});
    let unresolved = json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[{
        "target":{"kind":"native","value":{}}}]}});
    let mut moved_plane = plane_tool("plane");
    moved_plane["after"] = json!([{"kind":"translate"}]);
    let mut part = plane_tool("plane");
    part["inputs"][0]["reference"]["value"]["picks"]["value"][0]["target"]["value"]["part"] =
        json!("x_axis");
    for (targets, tools, reason) in [
        (
            unread.clone(),
            plane_tool("plane"),
            "does not state which bodies it cuts",
        ),
        (
            unresolved.clone(),
            plane_tool("plane"),
            "not resolved in this feature's earlier input",
        ),
        (
            native_picks("body", &["test:model:body#1", "test:model:body#2"]),
            plane_tool("plane"),
            "splitting several bodies at once",
        ),
        (
            native_picks("body", &["test:model:body#absent"]),
            plane_tool("plane"),
            "names a body that this step's input does not hold",
        ),
        (one(), plane_tool("later"), "does not come before it"),
        (one(), plane_tool("maker"), "is not a datum plane"),
        (one(), plane_tool("absent"), "splitting datum is missing"),
        (one(), moved_plane, "not one stated datum plane"),
        (one(), part, "one part of a datum"),
        (one(), geometry(unread), "does not state what cuts the body"),
        (
            one(),
            geometry(unresolved),
            "splitting face is not resolved",
        ),
        (
            one(),
            geometry(datum_picks(&["plane", "maker"])),
            "multiple splitting datum planes",
        ),
        (
            one(),
            geometry(native_picks(
                "face",
                &["test:model:face#flat", "test:model:face#round"],
            )),
            "several faces or planes at once",
        ),
    ] {
        let why = projected_split(&split_operation(targets, tools)).unwrap_err();
        assert!(why.contains(reason), "{why} does not say {reason}");
    }
    let mut opaque = split_operation(one(), plane_tool("plane"));
    opaque["value"]["native_options"] = json!({"test:option":true});
    assert!(projected_split(&opaque)
        .unwrap_err()
        .contains("native_options"));
}

#[test]
fn a_split_that_states_its_method_still_keeps_every_piece() {
    // The neighbor: a stated intersection reads as before, without a stored-result proof.
    let operation = json!({"kind":"split","value":{"native_options":{},"source_settings":{},
        "mode":{"kind":"by_tools","targets":native_picks("body", &["test:model:body#1"]),
            "tools":{"kind":"geometry","tools":{"at":{"kind":"input"},"picks":{"kind":"named",
                "value":[{"target":{"kind":"feature_result","value":"plane"}}]}},
                "extend":{"kind":"off"}},
            "method":{"kind":"intersect"}}}});
    assert!(!leaves_result_unstated(payload(&operation)));
    assert!(!projects_a_sketch(payload(&operation)));
    let row = normalize(&operation).unwrap();
    assert!(row["value"].get("kept").is_none());
    assert_eq!(row["value"]["tool"]["value"]["plane"], "plane");
}

#[test]
fn a_projected_split_line_states_whether_its_faces_are_flat() {
    let line = |targets: Value| {
        json!({"kind":"split","value":{"native_options":{},"source_settings":{},
            "mode":{"kind":"by_tools","targets":targets,
                "tools":{"kind":"geometry","tools":{"at":{"kind":"input"},"picks":{"kind":"named",
                    "value":[{"target":{"kind":"sketch","value":"test:model:sketch#absent"}}]}}},
                "method":{"kind":"project","value":{"kind":"sketch_normal"}},
                "kept":{"kind":"all","value":{}}}}})
    };
    for (faces, flat) in [
        (&["test:model:face#flat"][..], true),
        (&["test:model:face#round"][..], false),
        (
            &["test:model:face#flat", "test:model:face#round"][..],
            false,
        ),
    ] {
        let (row, _) = projected_split(&line(native_picks("face", faces))).unwrap();
        assert_eq!(row["kind"], "split_face");
        assert_eq!(row["value"]["targets"]["value"]["faces"], json!(faces));
        assert_eq!(
            row["value"]["method"],
            json!({"kind":"sketch_projection","flat_targets":flat})
        );
        // A sketch outside the history is handed on unresolved, never replaced by another.
        assert_eq!(
            row["value"]["tool"],
            json!({"kind":"path","value":{"kind":"unresolved"}})
        );
    }
    let (row, _) =
        projected_split(&line(native_picks("face", &["test:model:face#absent"]))).unwrap();
    assert_eq!(row["value"]["targets"], json!({"kind":"unresolved"}));
}

/// Another program's unstated method or kept side is a value its reader did not read.
#[test]
fn another_programs_split_without_a_stated_result_stays_refused() {
    let body = native_picks("body", &["test:model:body#1"]);
    let face = json!({"kind":"geometry","tools":native_picks("face", &["test:model:face#flat"])});
    let design: Value = serde_json::from_str(EMPTY_DESIGN).unwrap();
    let plan = split_plan(&design);
    for tool in [plane_tool("plane"), face] {
        for id in [
            "f3d:model:feature#4",
            "nx:model:feature#4",
            "catia:design:feature#4",
        ] {
            let found = project(
                &split_operation(body.clone(), tool.clone()),
                id,
                &plan,
                &Sketches::new(&design),
                &Binder::new(&design),
            );
            let why = found.unwrap_err();
            assert!(
                why.contains("which pieces its split keeps is not read")
                    || why.contains("its split method is not supported yet"),
                "{id}: {why}"
            );
        }
    }
}

/// Another program's projected split line stays what it was: only SolidWorks' one is read as a
/// split face along its projected sketch.
#[test]
fn another_programs_projected_split_line_is_not_read_as_a_split_face() {
    let line = json!({"kind":"split","value":{"native_options":{},"source_settings":{},
        "mode":{"kind":"by_tools","targets":native_picks("face", &["test:model:face#flat"]),
            "tools":{"kind":"geometry","tools":{"at":{"kind":"input"},"picks":{"kind":"named",
                "value":[{"target":{"kind":"sketch","value":"test:model:sketch#absent"}}]}}},
            "method":{"kind":"project","value":{"kind":"sketch_normal"}},
            "kept":{"kind":"all","value":{}}}}});
    let design: Value = serde_json::from_str(EMPTY_DESIGN).unwrap();
    let plan = split_plan(&design);
    for id in [
        "f3d:model:feature#4",
        "nx:model:feature#4",
        "catia:design:feature#4",
    ] {
        let found = project(
            &line,
            id,
            &plan,
            &Sketches::new(&design),
            &Binder::new(&design),
        );
        if let Ok((row, _)) = found {
            assert_ne!(row["kind"], "split_face", "{id}: {row}");
        }
    }
}
