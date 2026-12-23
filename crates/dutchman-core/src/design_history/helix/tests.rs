use super::*;
fn position(id: &str, side: &str) -> Value {
    json!({"kind":"state","value":{"kind":side,"value":{"kind":"feature","value":id}}})
}
fn document(law: &str, hand: &str) -> Value {
    let delta = json!({"records":{},"removed":[],"names":[],"owners":{},"members":{},"instance_bodies":[],"poses":[]});
    json!({"design":{
        "scopes":[{"definition":"part","roots":["root"]}],
        "containers":[{"kind":"ordered","value":{"id":"root","kind":"timeline","members":[{"kind":"feature","value":"sketch-owner"},{"kind":"feature","value":"coil"}]}}],
        "sketches":[{"id":"test:model:sketch#s","owner":"sketch-owner"}],
        "features":[{"id":"sketch-owner","definition":{"operation":{"kind":"sketch"}}},
            {"id":"coil","name":"Helix","suppressed":{"kind":"literal","value":false},"definition":{"operation":{"kind":"helical_sweep","value":{
                "section":{"kind":"profile","at":{"kind":"input"},"picks":{"kind":"named","value":[{"target":{"kind":"sketch","value":"test:model:sketch#s"}}]}},
                "helix":{"placement":{"inputs":[],"after":[],"resolved_in":{},"resolved":{"origin":{"x":0.0,"y":0.0,"z":0.0},"x_axis":{"x":1.0,"y":0.0,"z":0.0},"y_axis":{"x":0.0,"y":1.0,"z":0.0},"z_axis":{"x":0.0,"y":0.0,"z":1.0}}},
                    "shape":{"kind":"helix","value":{"law":{"kind":law,"value":{"pitch":{"kind":"literal","value":5.0},"height":{"kind":"literal","value":20.0}}}}},
                    "hand":{"kind":"literal","value":hand}},
                "output":{"boolean":{"kind":"new_body"}},"native_options":{},"source_settings":{}}}}}],
        "evaluations":[{"id":"in","scope":"part","status":"current","of":position("coil","before"),"content":{"base":{"kind":"empty"},"delta":delta}},
            {"id":"out","scope":"part","status":"current","of":position("coil","after"),"content":{"base":{"kind":"evaluation","value":"in"},"delta":delta}}]}})
}

fn operand(doc: &Value) -> Result<Value, String> {
    let design = &doc["design"];
    let sketches_rows: Vec<Value> = super::super::json::rows(design, "sketches")
        .cloned()
        .collect();
    let sketches = sketches_rows
        .iter()
        .filter_map(|r| Some((text(r, "id")?, r)))
        .collect();
    let earlier = BTreeMap::from([("sketch-owner", &design["features"][0])]);
    normalize(
        &design["features"][1]["definition"]["operation"]["value"],
        &sketches,
        &earlier,
        &Binder::new(design),
        None,
    )
}
#[test]
fn projects_source_operands_and_leaves_an_option_map_unread() {
    let doc = document("pitch_height", "left");
    let row = operand(&doc).unwrap();
    assert!(row.is_object());
    let mut doc = doc;
    doc["design"]["features"][1]["definition"]["operation"]["value"]["native_options"] =
        json!({"synthetic:unknown":{"kind":"bool","value":{"kind":"literal","value":true}}});
    let with_options = operand(&doc).unwrap();
    assert_eq!(with_options, row);
}

#[test]
fn recorded_dependencies_do_not_stop_a_helix() {
    let mut doc = document("pitch_height", "left");
    let plain = operand(&doc).unwrap();
    doc["design"]["features"][1]["definition"]["operation"]["value"]["source_settings"] =
        json!({"onshape:dependency_feature_ids":{"kind":"list","value":[]}});
    assert_eq!(operand(&doc).unwrap(), plain);
}

#[test]
fn source_settings_and_malformed_option_maps_stay_refused() {
    let mut doc = document("pitch_height", "left");
    let operation = &mut doc["design"]["features"][1]["definition"]["operation"]["value"];
    operation["source_settings"] =
        json!({"synthetic:unknown":{"kind":"bool","value":{"kind":"literal","value":true}}});
    assert_eq!(
        operand(&doc).unwrap_err(),
        "helix source_settings are not supported yet"
    );
    let mut doc = document("pitch_height", "left");
    doc["design"]["features"][1]["definition"]["operation"]["value"]["native_options"] = json!([]);
    assert!(operand(&doc).is_err());
}

#[test]
fn parameter_laws_keep_the_binding_as_well_as_the_resolved_number() {
    let mut doc = document("pitch_height", "right");
    doc["design"]["parameters"] = json!([{
        "id":"test:design:parameter#1", "name":"pitch",
        "kind":{"kind":"quantity","value":{"length":1,"mass":0,"angle":0,"time":0}},
        "unit":[{"symbol":"mm","power":1}],
        "value":{"kind":"number","value":5.0}
    }]);
    doc["design"]["features"][1]["definition"]["operation"]["value"]["helix"]["shape"]["value"]
        ["law"]["value"]["pitch"] = json!({"kind":"parameter","value":"test:design:parameter#1"});
    let design = &doc["design"];
    let sketches = BTreeMap::from([("test:model:sketch#s", &design["sketches"][0])]);
    let earlier = BTreeMap::from([("sketch-owner", &design["features"][0])]);
    let binder = Binder::new(design);
    let row = normalize(
        &design["features"][1]["definition"]["operation"]["value"],
        &sketches,
        &earlier,
        &binder,
        None,
    )
    .unwrap();
    assert_eq!(row["construction"]["pitch"], 5.0);
    assert_eq!(binder.take(), ["pitch"]);
}

#[test]
fn complete_region_and_entity_picks_share_the_profile_resolver() {
    let sketch = "test:model:sketch#s";
    let entity = "test:model:sketch-entity#circle";
    let mut doc = document("pitch_height", "right");
    doc["design"]["sketch_entities"] = json!([crate::design_history::tests::typed_region_carrier(
        sketch,
        entity,
        "circle",
        json!({"center":{"u":0.,"v":0.},"radius":3.}),
    )]);
    let region = json!({"kind":"sketch_region","value":{"sketch":sketch,
        "region":{"outer":[{"entity":entity}],"holes":[]}}});
    for target in [region, json!({"kind":"sketch_entity","value":entity})] {
        let selection =
            json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[{"target":target}]}});
        let sketches = Sketches::new(&doc["design"]);
        let selection = sketches.profile_selection(&selection, sketch).unwrap();
        let selected = sketches.selected(&selection, sketch);
        sketches
            .require_complete_profile(&selected, sketch)
            .unwrap();
    }
}

#[test]
fn incomplete_trimmed_duplicate_and_unresolved_loops_stay_refused() {
    let sketch = "test:model:sketch#s";
    let design = json!({"sketch_entities":[
        crate::design_history::tests::typed_region_carrier(sketch,
            "test:model:sketch-entity#a", "circle",
            json!({"center":{"u":0.,"v":0.},"radius":3.})),
        crate::design_history::tests::typed_region_carrier(sketch,
            "test:model:sketch-entity#b", "circle",
            json!({"center":{"u":10.,"v":0.},"radius":2.}))
    ]});
    let sketches = Sketches::new(&design);
    for regions in [
        json!([{"kind":"loops","outer":0,"holes":[]}]),
        json!([{"kind":"loops","outer":0,"holes":[0]}]),
        json!([{"kind":"loops","outer":null,"holes":[1]}]),
        json!([{"kind":"trimmed","outer_boundary":[],"hole_boundaries":[]}]),
        json!([{"kind":"unresolved","reason":"ambiguous boundary"}]),
    ] {
        assert!(sketches
            .require_complete_profile(
                &json!({"kind":"sketch_regions","value":{"sketch":sketch,"regions":regions}}),
                sketch,
            )
            .is_err());
    }
    sketches
        .require_complete_profile(
            &json!({"kind":"sketch_regions","value":{
        "sketch":sketch,"regions":[{"kind":"loops","outer":0,"holes":[1]}]}}),
            sketch,
        )
        .unwrap();
}

#[test]
fn unsupported_target_kinds_have_distinct_reasons() {
    for target in [
        json!({"kind":"native","value":{}}),
        json!({"kind":"feature","value":"test:model:feature#source"}),
        json!({"kind":"feature_result","value":"test:model:feature#source"}),
        json!({"kind":"sketch_frame","value":{"sketch":"test:model:sketch#s","entity":"origin"}}),
    ] {
        let mut doc = document("pitch_height", "right");
        doc["design"]["features"][1]["definition"]["operation"]["value"]["section"]["picks"]
            ["value"][0]["target"] = target.clone();
        let reason = operand(&doc).unwrap_err();
        assert!(
            reason.contains(target["kind"].as_str().unwrap()),
            "{reason}"
        );
    }
}

#[test]
fn resolved_region_keeps_earlier_sketch_and_suppression_guards() {
    let mut doc = document("pitch_height", "right");
    doc["design"]["features"][1]["definition"]["operation"]["value"]["section"]["picks"]["value"]
        [0]["target"] = json!({"kind":"sketch_region","value":{"sketch":"test:model:sketch#s",
            "region":{"outer":[],"holes":[]}}});
    let design = &doc["design"];
    let sketches = BTreeMap::from([("test:model:sketch#s", &design["sketches"][0])]);
    let operation = &design["features"][1]["definition"]["operation"]["value"];
    let earlier = BTreeMap::from([("sketch-owner", &design["features"][0])]);
    let binder = Binder::new(design);
    assert!(normalize(
        operation,
        &sketches,
        &earlier,
        &binder,
        Some("test:model:sketch#s")
    )
    .is_ok());
    assert!(normalize(
        operation,
        &sketches,
        &BTreeMap::new(),
        &binder,
        Some("test:model:sketch#s")
    )
    .is_err());
    for (state, reason) in [
        (json!({"kind":"literal","value":true}), "its helix profile is suppressed"),
        (
            json!({"kind":"parameter","value":"test:design:parameter#1"}),
            "its helix profile cannot be used: its suppression is bound to a parameter, which is not projected yet",
        ),
    ] {
        let owner = json!({"suppressed":state});
        let earlier = BTreeMap::from([("sketch-owner", &owner)]);
        assert_eq!(
            normalize(
                operation,
                &sketches,
                &earlier,
                &binder,
                Some("test:model:sketch#s")
            )
            .unwrap_err(),
            reason
        );
    }
}

#[test]
fn cylindrical_taper_and_all_laws_keep_hand() {
    for law in ["pitch_height", "pitch_turns", "height_turns"] {
        let mut doc = document(law, "left");
        let shape = &mut doc["design"]["features"][1]["definition"]["operation"]["value"]["helix"]
            ["shape"]["value"];
        if law != "pitch_height" {
            shape["law"]["value"]["turns"] = json!({"kind":"literal","value":4.0});
            shape["law"]["value"]
                .as_object_mut()
                .unwrap()
                .remove(if law == "pitch_turns" {
                    "height"
                } else {
                    "pitch"
                });
        }
        shape["taper"] = json!({"kind":"angle","value":{"kind":"literal","value":0.0}});
        let row = operand(&doc).unwrap();
        assert_eq!(row["construction"]["cone_angle"], 0.0);
        assert_eq!(row["construction"]["left_handed"], true);
        assert_eq!(row["construction"]["pitch"], 5.0);
    }
}

#[test]
fn taper_parameter_is_reported_as_bound() {
    let mut doc = document("pitch_height", "right");
    doc["design"]["parameters"] = json!([{
        "id":"test:design:parameter#angle", "name":"cone",
        "kind":{"kind":"quantity","value":{"length":0,"mass":0,"angle":1,"time":0}},
        "value":{"kind":"number","value":0.0}
    }]);
    doc["design"]["features"][1]["definition"]["operation"]["value"]["helix"]["shape"]["value"]
        ["taper"] =
        json!({"kind":"angle","value":{"kind":"parameter","value":"test:design:parameter#angle"}});
    let design = &doc["design"];
    let binder = Binder::new(design);
    let sketches = BTreeMap::from([("test:model:sketch#s", &design["sketches"][0])]);
    let earlier = BTreeMap::from([("sketch-owner", &design["features"][0])]);
    normalize(
        &design["features"][1]["definition"]["operation"]["value"],
        &sketches,
        &earlier,
        &binder,
        None,
    )
    .unwrap();
    assert_eq!(binder.take(), ["cone"]);
}

#[test]
fn taper_is_refused_and_spiral_has_radial_travel() {
    for (taper, reason) in [
        (
            json!({"kind":"angle","value":{"kind":"literal","value":0.2}}),
            "non-zero",
        ),
        (json!({"kind":"angle","value":{"kind":"unread"}}), "unread"),
        (
            json!({"kind":"growth","value":{"kind":"literal","value":0.0}}),
            "kind growth",
        ),
    ] {
        let mut doc = document("pitch_height", "right");
        doc["design"]["features"][1]["definition"]["operation"]["value"]["helix"]["shape"]
            ["value"]["taper"] = taper;
        assert!(operand(&doc).unwrap_err().contains(reason));
    }
    let mut doc = document("pitch_height", "right");
    doc["design"]["features"][1]["definition"]["operation"]["value"]["helix"]["shape"] = json!({"kind":"spiral","value":{"law":{"kind":"pitch_turns",
            "pitch":{"kind":"literal","value":5.0},"turns":{"kind":"literal","value":4.0}}}});
    assert_eq!(
        operand(&doc).unwrap()["construction"]["travel"]["kind"],
        "radial"
    );
    doc["design"]["features"][1]["definition"]["operation"]["value"]["helix"]["shape"]["value"]
        ["law"]["pitch"]["value"] = json!(-5.0);
    assert_eq!(
        operand(&doc).unwrap_err(),
        "a spiral that shrinks toward its axis is not supported yet"
    );
}

#[test]
fn flat_end_requires_off_and_zero() {
    let mut doc = document("pitch_height", "right");
    let path = "/design/features/1/definition/operation/value/native_options";
    *doc.pointer_mut(path).unwrap() =
        json!({"inventor:flat_end":{"kind":"bool","value":{"kind":"literal","value":false}}});
    assert!(operand(&doc).is_ok());
    doc.pointer_mut(path).unwrap()["inventor:flat_end"]["value"]["value"] = json!(true);
    assert!(operand(&doc).unwrap_err().contains("flat_end"));
    for key in [
        "inventor:start_flat_angle",
        "inventor:end_flat_angle",
        "inventor:start_transition_angle",
        "inventor:end_transition_angle",
    ] {
        *doc.pointer_mut(path).unwrap() =
            json!({key:{"kind":"angle","value":{"kind":"literal","value":0.0}}});
        assert!(operand(&doc).is_ok());
        doc.pointer_mut(path).unwrap()[key]["value"]["value"] = json!(0.1);
        assert!(operand(&doc).unwrap_err().contains(key));
    }
}

#[test]
fn first_solid_join_needs_no_earlier_body_and_a_readable_prefix() {
    let doc = document("pitch_height", "right");
    let output = json!({"body":{"kind":"solid"},"boolean":{"kind":"apply","op":{"kind":"join"},
        "targets":{"kind":"selected","at":{"kind":"input"},"picks":{"kind":"unread"}}}});
    let mut plan = Plan::new(&doc["design"]).unwrap();
    // Without a stored input state, the timeline alone proves that no body comes before.
    plan.input_topologies.clear();
    assert_eq!(
        super::super::ops::scoped_op(&output, "coil", &plan).unwrap(),
        "new_body"
    );
    // The same timeline with a possible body producer before the coil.
    let after = |operation: &str| {
        let mut doc = doc.clone();
        doc["design"]["features"][0]["definition"]["operation"] =
            json!({"kind":operation,"value":{}});
        let design: &Value = Box::leak(Box::new(doc["design"].take()));
        Plan::new(design).unwrap()
    };
    for operation in ["extrude", "unread", "import"] {
        assert!(super::super::ops::scoped_op(&output, "coil", &after(operation)).is_err());
    }
    set_input_bodies(&mut plan, json!([]));
    assert_eq!(
        super::super::ops::scoped_op(&output, "coil", &plan).unwrap(),
        "new_body"
    );
    set_input_bodies(&mut plan, json!(["body"]));
    assert_eq!(
        super::super::ops::scoped_op(&output, "coil", &plan).unwrap(),
        "join"
    );
    set_input_bodies(&mut plan, json!(["body", "other"]));
    assert!(super::super::ops::scoped_op(&output, "coil", &plan).is_err());
    set_input_bodies(&mut plan, json!([]));
    for operation in ["extrude", "unread", "import"] {
        let mut plan = after(operation);
        set_input_bodies(&mut plan, json!([]));
        assert!(super::super::ops::scoped_op(&output, "coil", &plan).is_err());
    }
    for op in ["cut", "intersect"] {
        let mut output = output.clone();
        output["boolean"]["op"]["kind"] = json!(op);
        assert!(super::super::ops::scoped_op(&output, "coil", &plan).is_err());
    }
}

fn set_input_bodies(plan: &mut Plan, bodies: Value) {
    plan.input_topologies = vec![json!({"input_of":"coil","bodies":bodies})];
    plan.input_index.take();
}

fn unread_target(op: &str) -> Value {
    json!({"body":{"kind":"solid"},"boolean":{"kind":"apply","op":{"kind":op},
        "targets":{"kind":"selected","at":{"kind":"input"},"picks":{"kind":"unread"}}}})
}

/// A coil with unread targets after a sketch that carries its section.
fn targeted_document(op: &str) -> Value {
    let mut doc = document("pitch_height", "right");
    doc["design"]["features"][0]["definition"]["operation"]["value"] = json!("test:model:sketch#s");
    doc["design"]["features"][1]["definition"]["operation"]["value"]["output"] = unread_target(op);
    doc
}

fn projected(doc: &Value, plan: &Plan) -> Result<(Value, Vec<String>), String> {
    project(
        &doc["design"]["features"][1]["definition"]["operation"]["value"],
        "coil",
        plan,
        &Sketches::new(&doc["design"]),
        &Binder::new(&doc["design"]),
    )
}

#[test]
fn an_option_of_another_namespace_stays_unread() {
    for (key, option) in [
        (
            "synthetic:flat_end",
            json!({"kind":"bool","value":{"kind":"literal","value":true}}),
        ),
        (
            "synthetic:render_start_angle",
            json!({"kind":"bool","value":{"kind":"literal","value":false}}),
        ),
        (
            "synthetic:end_flat_angle",
            json!({"kind":"angle","value":{"kind":"literal","value":0.1}}),
        ),
    ] {
        let mut doc = document("pitch_height", "right");
        let plain = operand(&doc).unwrap();
        doc["design"]["features"][1]["definition"]["operation"]["value"]["native_options"] =
            json!({key: option});
        assert_eq!(operand(&doc).unwrap(), plain, "{key}");
    }
}

#[test]
fn a_projected_first_join_makes_a_new_body() {
    let doc = targeted_document("join");
    let plan = Plan::new(&doc["design"]).unwrap();
    let (row, dependencies) = projected(&doc, &plan).unwrap();
    assert_eq!(row["kind"], "helical_sweep");
    assert_eq!(row["value"]["op"], "new_body");
    assert_eq!(dependencies, ["sketch-owner"]);
}

#[test]
fn a_projected_cut_or_intersect_of_one_stored_body_is_refused() {
    for op in ["cut", "intersect"] {
        let doc = targeted_document(op);
        let mut plan = Plan::new(&doc["design"]).unwrap();
        set_input_bodies(&mut plan, json!(["body"]));
        assert_eq!(
            projected(&doc, &plan).unwrap_err(),
            "its helix target bodies are not supported yet for cut or intersect"
        );
    }
}

#[test]
fn coil_input_states_are_indexed_once_and_duplicates_stay_ambiguous() {
    let doc = targeted_document("join");
    let output = unread_target("join");
    let state = json!({"input_of":"coil","bodies":["body"]});
    let mut plan = Plan::new(&doc["design"]).unwrap();
    plan.input_topologies = vec![state.clone(), state.clone()];
    assert_eq!(plan.input_states("coil").count(), 2);
    assert!(super::super::ops::scoped_op(&output, "coil", &plan).is_err());
    set_input_bodies(&mut plan, json!(["body"]));
    assert_eq!(plan.input_states("coil").count(), 1);
    // A later row is not in the index, so the lookup did not scan the states again.
    plan.input_topologies.push(state);
    assert_eq!(
        super::super::ops::scoped_op(&output, "coil", &plan).unwrap(),
        "join"
    );
}

#[test]
fn a_resolved_taper_parameter_is_reported_on_the_feature() {
    let mut doc = targeted_document("join");
    doc["design"]["parameters"] = json!([{
        "id":"test:design:parameter#angle", "name":"cone",
        "kind":{"kind":"quantity","value":{"length":0,"mass":0,"angle":1,"time":0}},
        "value":{"kind":"number","value":0.0}
    }]);
    doc["design"]["features"][1]["definition"]["operation"]["value"]["helix"]["shape"]["value"]
        ["taper"] =
        json!({"kind":"angle","value":{"kind":"parameter","value":"test:design:parameter#angle"}});
    let plan = Plan::new(&doc["design"]).unwrap();
    let mut out = super::super::Rows::default();
    let mut report = crate::Report::default();
    plan.feature(
        "coil",
        &Sketches::new(&doc["design"]),
        &Binder::new(&doc["design"]),
        &mut out,
        &mut report,
    );
    assert_eq!(out.unprojected, 0, "{report:?}");
    assert_eq!(
        out.features[0]["source_properties"]["bound_parameter"],
        "cone"
    );
    assert!(report.losses().iter().any(|loss| {
        loss.code.as_deref() == Some("design-history/helix-taper-resolved")
            && loss.severity == crate::Severity::Degraded
            && loss.subject == "Helix"
    }));
}

#[test]
fn standalone_helix_names_missing_operands_and_never_becomes_a_solid() {
    let binder = Binder::new(&Value::Null);
    let mut curve_op = json!({"definition":{"kind":"helix","value":{}}});
    assert!(validate_curve(&curve_op, &binder)
        .unwrap_err()
        .contains("placement.resolved"));
    curve_op["definition"]["value"]["placement"] = document("pitch_height", "right")["design"]
        ["features"][1]["definition"]["operation"]["value"]["helix"]["placement"]
        .clone();
    assert!(validate_curve(&curve_op, &binder)
        .unwrap_err()
        .contains("start"));
    curve_op["definition"]["value"]["start"] = json!({"kind":"radius","radius":{"kind":"radius","value":{"kind":"literal","value":9.0}},"angle":{"kind":"literal","value":0.0}});
    assert!(validate_curve(&curve_op, &binder)
        .unwrap_err()
        .contains("law values"));
    curve_op["definition"]["value"]["shape"] = json!({"kind":"helix","value":{"law":{"kind":"pitch_turns","value":{"pitch":{"kind":"literal","value":3.0}}}}});
    assert!(validate_curve(&curve_op, &binder)
        .unwrap_err()
        .contains("turns is missing"));
    curve_op["definition"]["value"]["shape"]["value"]["law"]["value"]["turns"] =
        json!({"kind":"literal","value":2.0});
    assert!(validate_curve(&curve_op, &binder).is_ok());
    assert_eq!(super::curve(&curve_op).unwrap().0["kind"], "tree_node");
}

#[test]
fn a_helix_path_and_sweep_share_the_existing_coil_projection() {
    use super::super::tests::{feature_id, sketch_id, square_sketch};
    let mut doc = document("pitch_height", "right");
    let mut helix =
        doc["design"]["features"][1]["definition"]["operation"]["value"]["helix"].clone();
    helix["start"] = json!({"kind":"radius","radius":{"kind":"diameter","value":{"kind":"literal","value":16.0}},"angle":{"kind":"literal","value":std::f64::consts::FRAC_PI_2}});
    let (sketch, entities) = square_sketch(1, 1);
    doc["design"]["sketches"] = json!([sketch]);
    doc["design"]["sketch_entities"] = json!(entities);
    doc["design"]["features"] = json!([
        {"id":feature_id(1),"definition":{"operation":{"kind":"sketch","value":sketch_id(1)}}},
        {"id":feature_id(2),"definition":{"operation":{"kind":"curve","value":{"definition":{"kind":"helix","value":helix}}}}},
        {"id":feature_id(3),"definition":{"operation":{"kind":"sweep","value":{}}}}
    ]);
    doc["design"]["containers"][0]["value"]["members"] = json!([
        {"kind":"feature","value":feature_id(1)},
        {"kind":"feature","value":feature_id(2)},
        {"kind":"feature","value":feature_id(3)}]);
    let design = &doc["design"];
    let plan = Plan::new(design).unwrap();
    let sketches = Sketches::new(design);
    let binder = Binder::new(design);
    let mut operation = json!({"section":{"kind":"profile","at":{"kind":"input"},"picks":{"kind":"named","value":[{"target":{"kind":"sketch","value":sketch_id(1)}}]}},
        "path":{"at":{"kind":"input"},"picks":{"kind":"named","value":[{"target":{"kind":"feature_result","value":feature_id(2)}}]}},
        "output":{"body":{"kind":"solid"},"boolean":{"kind":"new_body"}},
        "controls":{},"guides":[],"limits":{},"native_options":{},"source_settings":{}});
    for boolean in [
        json!({"kind":"new_body"}),
        json!({"kind":"apply","op":{"kind":"cut"}}),
    ] {
        operation["output"]["boolean"] = boolean;
        let (row, dependencies) = sweep(&operation, &feature_id(3), &plan, &sketches, &binder)
            .unwrap()
            .unwrap();
        assert_eq!(row["kind"], "helical_sweep");
        assert_eq!(row["value"]["construction"]["pitch"], 5.0);
        assert_eq!(row["value"]["construction"]["turns"], 4.0);
        assert!(dependencies.contains(&feature_id(2)));
        assert!(
            row["value"]["construction"]["require_axis_plane"]["x"]
                .as_f64()
                .unwrap()
                .abs()
                < 1e-12
        );
        assert_eq!(row["value"]["construction"]["require_axis_plane"]["y"], 8.0);
    }
    operation["controls"]["twist"] = json!({"kind":"angle","value":{"kind":"literal","value":1.0}});
    assert!(sweep(&operation, &feature_id(3), &plan, &sketches, &binder)
        .unwrap()
        .unwrap_err()
        .contains("twist"));
    operation["controls"] = json!({});
    operation["path"]["at"] = json!({"kind":"current"});
    assert!(sweep(&operation, &feature_id(3), &plan, &sketches, &binder).is_none());
}

#[test]
fn an_unused_unresolved_helix_is_reference_geometry() {
    let (row, dependencies) =
        super::curve(&json!({"definition":{"kind":"helix","value":{}}})).unwrap();
    assert_eq!(row["kind"], "tree_node");
    assert!(dependencies.is_empty());
}

#[test]
fn codec_start_radius_and_diameter_keep_the_angle_and_reject_missing_values() {
    use cadmpeg_ir::design::ops::swept::HelixStart;
    let binder = Binder::new(&Value::Null);
    for (tag, size) in [("radius", 8.0), ("diameter", 16.0)] {
        let start = json!({"kind":"radius","radius":{"kind":tag,"value":{"kind":"literal","value":size}},
            "angle":{"kind":"literal","value":std::f64::consts::FRAC_PI_2}});
        let _: HelixStart = serde_json::from_value(start.clone()).unwrap();
        let helix = json!({"start":start});
        assert_eq!(
            start_values(&helix, &binder).unwrap(),
            (8.0, std::f64::consts::FRAC_PI_2)
        );
        let mut missing = helix.clone();
        missing["start"].as_object_mut().unwrap().remove("radius");
        assert!(start_values(&missing, &binder)
            .unwrap_err()
            .contains("radius is missing"));
        missing = helix.clone();
        missing["start"].as_object_mut().unwrap().remove("angle");
        assert!(start_values(&missing, &binder)
            .unwrap_err()
            .contains("angle is missing"));
    }
}

/// The axis of the synthetic helix: off the origin and tilted. `RADIAL` is square to it.
const BASE: [f64; 3] = [10.0, -5.0, 2.0];
const AXIS: [f64; 3] = [0.0, 0.6, 0.8];
const RADIAL: [f64; 3] = [1.0, 0.0, 0.0];
const RADIUS: f64 = 6.0;

fn along(radial: f64, axial: f64) -> [f64; 3] {
    std::array::from_fn(|i| BASE[i] + radial * RADIAL[i] + axial * AXIS[i])
}

fn point(v: [f64; 3]) -> Value {
    json!({"x": v[0], "y": v[1], "z": v[2]})
}

fn helix_definition(law: &Value, hand: &str, start: [f64; 3]) -> Value {
    json!({
        "placement": {"inputs": [], "after": [], "resolved_in": {}, "resolved": {
            "origin": point(BASE), "x_axis": point(RADIAL),
            "y_axis": point([0.0, 0.8, -0.6]), "z_axis": point(AXIS)}},
        "start": {"kind": "point", "inputs": [], "after": [], "resolved_in": {},
            "resolved": point(start)},
        "shape": {"kind": "helix", "value": {"law": law}},
        "hand": {"kind": "literal", "value": hand}})
}

fn law(kind: &str, first: (&str, f64), second: (&str, f64)) -> Value {
    json!({"kind": kind, "value": {
        first.0: {"kind": "literal", "value": first.1},
        second.0: {"kind": "literal", "value": second.1}}})
}

/// The rows of a sketch holding a circle at `center` (radial, axial) in a plane through the axis,
/// the helix curve, and the sweep of the circle along it.
fn history(helix: &Value, center: [f64; 2]) -> Vec<Value> {
    use crate::design_history::tests::{
        design_only, feature, feature_id, sketch_id, typed_region_carrier, whole_sketch,
    };
    let mut section = whole_sketch(1);
    section["kind"] = json!("profile");
    let sketch = json!({"id": sketch_id(1), "owner": feature_id(1), "name": "Profile",
        "plane": {"kind": "placed", "inputs": [], "after": [], "resolved_in": {}, "resolved": {
            "origin": point(BASE), "x_axis": point(RADIAL), "y_axis": point(AXIS),
            "z_axis": point([0.0, -0.8, 0.6])}},
        "solve": {"status": "current"}, "loops": [], "native_options": {}, "source_settings": {}});
    let circle = typed_region_carrier(
        &sketch_id(1),
        "test:design:sketch-entity#10",
        "circle",
        json!({"center": {"u": center[0], "v": center[1]}, "radius": 1.0}),
    );
    let ir = design_only(
        vec![
            feature(
                1,
                "Profile",
                json!({"kind": "sketch", "value": sketch_id(1)}),
            ),
            feature(
                2,
                "Path",
                json!({"kind": "curve", "value": {
                    "definition": {"kind": "helix", "value": helix},
                    "native_options": {}, "source_settings": {}}}),
            ),
            feature(
                3,
                "Thread",
                json!({"kind": "helical_sweep", "value": {
                    "section": section, "helix": helix,
                    "output": {"body": {"kind": "solid"}, "boolean": {"kind": "new_body"}},
                    "native_options": {}, "source_settings": {}}}),
            ),
        ],
        vec![(sketch, vec![circle])],
        None,
    );
    let (rows, _) = super::super::project(&ir, &mut crate::Report::default()).unwrap();
    rows["features"].as_array().unwrap().clone()
}

fn operation_of(row: &Value) -> &Value {
    &row["definition"]["value"]
}

#[test]
fn a_helix_curve_is_carried_and_the_sweep_along_it_keeps_place_and_hand() {
    let laws = [
        law("pitch_turns", ("pitch", 7.0), ("turns", 3.0)),
        law("pitch_height", ("pitch", 7.0), ("height", 21.0)),
        law("height_turns", ("height", 21.0), ("turns", 3.0)),
    ];
    for (stated, (hand, left)) in laws
        .iter()
        .flat_map(|law| [("right", false), ("left", true)].map(|hand| (law, hand)))
    {
        let helix = helix_definition(stated, hand, along(RADIUS, 0.0));
        let rows = history(&helix, [RADIUS, 0.0]);
        assert_eq!(rows.len(), 3, "{rows:?}");
        assert_eq!(operation_of(&rows[1])["kind"], "tree_node", "{rows:?}");
        assert_eq!(rows[1]["source_properties"]["helix_path"], "true");
        let sweep = operation_of(&rows[2]);
        assert_eq!(sweep["kind"], "helical_sweep", "{sweep}");
        let construction = &sweep["value"]["construction"];
        assert_eq!(construction["axis_origin"], point(BASE));
        assert_eq!(construction["axis_direction"], point(AXIS));
        assert_eq!(construction["left_handed"], left);
        assert_eq!(construction["reversed"], false);
        assert_eq!(construction["pitch"], 7.0);
        assert_eq!(construction["turns"], 3.0);
        assert_eq!(construction["travel"]["height"], 21.0);
    }
}

#[test]
fn a_start_away_from_the_profile_is_refused() {
    let stated = law("pitch_turns", ("pitch", 7.0), ("turns", 3.0));
    let off_plane: [f64; 3] = [BASE[0], BASE[1] + 3.2, BASE[2] - 2.4];
    for (start, center) in [
        // The point lies off the profile's plane.
        (off_plane, [RADIUS, 0.0]),
        // The profile is at a later turn, at the end, and across the axis.
        (along(RADIUS, 0.0), [RADIUS, 5.0]),
        (along(RADIUS, 0.0), [RADIUS, 21.0]),
        (along(RADIUS, 0.0), [-RADIUS, 0.0]),
    ] {
        let helix = helix_definition(&stated, "right", start);
        let rows = history(&helix, center);
        let sweep = operation_of(&rows[2]);
        assert_eq!(sweep["kind"], "native", "{sweep}");
        let reason = sweep["value"]["projection_reason"].as_str().unwrap();
        assert!(reason.contains("start point"), "{reason}");
    }
}

/// A start on the placement's x axis turned by `angle` radians, at `size` as `form`.
fn start_by(form: &str, size: f64, angle: Option<f64>) -> Value {
    let mut start = json!({"kind": "radius",
        "radius": {"kind": form, "value": {"kind": "literal", "value": size}}});
    if let Some(angle) = angle {
        start["angle"] = json!({"kind": "literal", "value": angle});
    }
    start
}

#[test]
fn a_stated_start_angle_places_the_start_for_both_hands() {
    use std::f64::consts::{FRAC_PI_2, PI};
    let stated = law("pitch_height", ("pitch", 7.0), ("height", 21.0));
    for (hand, left) in [("right", false), ("left", true)] {
        // The profile lies on the x axis at zero angle, and across the axis half a turn on.
        for (start, center) in [
            (start_by("radius", RADIUS, Some(0.0)), RADIUS),
            (start_by("diameter", 2.0 * RADIUS, Some(PI)), -RADIUS),
        ] {
            let mut helix = helix_definition(&stated, hand, along(RADIUS, 0.0));
            helix["start"] = start;
            let rows = history(&helix, [center, 0.0]);
            let sweep = operation_of(&rows[2]);
            assert_eq!(sweep["kind"], "helical_sweep", "{sweep}");
            assert_eq!(sweep["value"]["construction"]["left_handed"], left);
        }
        // A quarter turn puts the start off the profile's plane, half a turn across the axis.
        for angle in [FRAC_PI_2, PI] {
            let mut helix = helix_definition(&stated, hand, along(RADIUS, 0.0));
            helix["start"] = start_by("radius", RADIUS, Some(angle));
            let rows = history(&helix, [RADIUS, 0.0]);
            let sweep = operation_of(&rows[2]);
            assert_eq!(sweep["kind"], "native", "{sweep}");
            let reason = sweep["value"]["projection_reason"].as_str().unwrap();
            assert!(reason.contains("does not lie at its profile"), "{reason}");
        }
    }
}

#[test]
fn a_quarter_turn_start_follows_the_right_hand_rule() {
    let stated = law("pitch_turns", ("pitch", 7.0), ("turns", 3.0));
    let mut helix = helix_definition(&stated, "right", along(RADIUS, 0.0));
    helix["start"] = start_by("radius", RADIUS, Some(std::f64::consts::FRAC_PI_2));
    let design = json!({});
    let point = start_point(&helix, &Binder::new(&design)).unwrap();
    // AXIS x RADIAL = (0, 0.8, -0.6), 6 mm from BASE.
    for (got, want) in point.into_iter().zip([10.0, -0.2, -1.6]) {
        assert!((got - want).abs() < 1e-12, "{point:?}");
    }
}

#[test]
fn a_start_that_leaves_the_angle_open_is_refused() {
    let stated = law("pitch_turns", ("pitch", 7.0), ("turns", 3.0));
    let design = json!({});
    for (start, named) in [
        (start_by("radius", RADIUS, None), "states no start angle"),
        (json!({"kind": "circle"}), "is a circle"),
        (
            json!({"kind": "point", "resolved_in": {}}),
            "not a resolved point",
        ),
    ] {
        let mut helix = helix_definition(&stated, "right", along(RADIUS, 0.0));
        helix["start"] = start;
        let reason = start_point(&helix, &Binder::new(&design)).unwrap_err();
        assert!(reason.contains(named), "{reason}");
    }
}

#[test]
fn a_profile_at_the_end_of_a_short_helix_is_refused() {
    // A third of a turn rises 2 mm, less than half the pitch, so the end is near the start.
    let stated = law("pitch_height", ("pitch", 6.0), ("height", 2.0));
    let helix = helix_definition(&stated, "right", along(RADIUS, 0.0));
    let rows = history(&helix, [RADIUS, 2.0]);
    let sweep = operation_of(&rows[2]);
    assert_eq!(sweep["kind"], "native", "{sweep}");
    let reason = sweep["value"]["projection_reason"].as_str().unwrap();
    assert!(reason.contains("start point"), "{reason}");
}

#[test]
fn a_helix_without_a_hand_is_refused() {
    let mut doc = document("pitch_height", "right");
    doc["design"]["features"][1]["definition"]["operation"]["value"]["helix"]
        .as_object_mut()
        .unwrap()
        .remove("hand");
    let reason = operand(&doc).unwrap_err();
    assert!(reason.contains("left_handed"), "{reason}");
}

#[test]
fn a_spiral_that_states_its_start_is_refused() {
    let stated = law("pitch_turns", ("pitch", 7.0), ("turns", 3.0));
    let mut helix = helix_definition(&stated, "right", along(RADIUS, 0.0));
    // A spiral law states its values beside its tag.
    helix["shape"] = json!({"kind": "spiral", "value": {"law": {"kind": "pitch_turns",
        "pitch": {"kind": "literal", "value": 7.0},
        "turns": {"kind": "literal", "value": 3.0}}}});
    let rows = history(&helix, [RADIUS, 0.0]);
    let sweep = operation_of(&rows[2]);
    assert_eq!(sweep["kind"], "native", "{sweep}");
    let reason = sweep["value"]["projection_reason"].as_str().unwrap();
    assert!(reason.contains("spiral"), "{reason}");
}

const SECTION_SKETCH: &str = "test:model:sketch#section";

fn curve(name: &str, kind: &str, value: Value) -> Value {
    let id = format!("test:model:sketch-entity#{name}");
    crate::design_history::tests::typed_region_carrier(SECTION_SKETCH, &id, kind, value)
}

fn line(name: &str, a: [f64; 2], b: [f64; 2]) -> Value {
    curve(
        name,
        "line",
        json!({"start":{"u":a[0],"v":a[1]},"end":{"u":b[0],"v":b[1]}}),
    )
}

fn circle(name: &str, u: f64) -> Value {
    curve(name, "circle", json!({"center":{"u":u,"v":0.},"radius":2.}))
}

/// The coil's verdict on a region bounded by `picked`, for a section that is a helical sweep
/// or a sweep along a helix.
fn coil_region(entities: Vec<Value>, picked: &[&str], along_helix: bool) -> Result<(), String> {
    let outer: Vec<Value> = picked
        .iter()
        .map(|name| json!({"entity":format!("test:model:sketch-entity#{name}"),"reversed":false}))
        .collect();
    let section = json!({"kind":"profile","at":{"kind":"input"},"picks":{"kind":"named","value":[
        {"target":{"kind":"sketch_region","value":{"sketch":SECTION_SKETCH,
            "region":{"outer":outer,"holes":[]}}}}]}});
    let consumer = if along_helix {
        json!({"kind":"sweep","value":{"section":section,"path":{"picks":{"value":[
            {"target":{"kind":"feature_result","value":"helix"}}]}}}})
    } else {
        json!({"kind":"helical_sweep","value":{"section":section}})
    };
    let design = json!({"sketches":[{"id":SECTION_SKETCH}],"sketch_entities":entities,
        "features":[
            {"id":"helix","definition":{"operation":{"kind":"curve",
                "value":{"definition":{"kind":"helix","value":{}}}}}},
            {"id":"coil","definition":{"operation":consumer}}]});
    let sketches = Sketches::new(&design);
    let selection = sketches.profile_selection(&section, SECTION_SKETCH)?;
    let selected = sketches.selected(&selection, SECTION_SKETCH);
    sketches.require_complete_profile(&selected, SECTION_SKETCH)
}

fn corners() -> Vec<Value> {
    vec![
        line("bottom", [0., 0.], [1., 0.]),
        line("right", [1., 0.], [1., 4.]),
        line("top", [1., 4.], [0., 4.]),
        line("left", [0., 4.], [0., 0.]),
    ]
}

#[test]
fn a_coil_section_of_lines_is_read_whole() {
    let picked = ["bottom", "right", "top", "left"];
    for along_helix in [false, true] {
        coil_region(corners(), &picked, along_helix).unwrap();
    }
    let mut doubled = corners();
    doubled.push(line("left-again", [0., 0.], [0., 4.]));
    coil_region(doubled, &picked, true).unwrap();
    let mut stray = corners();
    stray.push(line("stray", [3., 0.], [3., 4.]));
    let reason = coil_region(stray, &picked, true).unwrap_err();
    assert!(reason.contains("line 5"), "{reason}");
}

#[test]
fn a_coil_takes_one_circle_only_when_the_sketch_has_no_other_curve() {
    coil_region(vec![circle("a", 0.)], &["a"], true).unwrap();
    let mut guide = line("guide", [0., 0.], [9., 0.]);
    guide["construction"] = json!(true);
    coil_region(vec![circle("a", 0.), guide], &["a"], true).unwrap();
    let reason = coil_region(vec![circle("a", 0.), circle("b", 9.)], &["a"], true).unwrap_err();
    assert!(reason.contains("circle 2"), "{reason}");
}

#[test]
fn a_coil_section_may_close_an_arc_but_an_arc_alone_is_no_region() {
    let arc = curve(
        "arc",
        "arc",
        json!({"center":{"u":0.,"v":0.},"radius":3.,
            "start_angle":-std::f64::consts::FRAC_PI_2,"end_angle":std::f64::consts::FRAC_PI_2}),
    );
    let chord = line("chord", [0., 3.], [0., -3.]);
    coil_region(vec![arc.clone(), chord], &["arc", "chord"], true).unwrap();
    assert!(coil_region(vec![arc], &["arc"], true).is_err());
}

/// The listed loops of the sketch, and a sweep's pick of the region bounded by `corners`.
fn swept_region(entities: Vec<Value>, whole_consumer: bool) -> (usize, Value) {
    let outer: Vec<Value> = ["bottom", "right", "top", "left"]
        .iter()
        .map(|name| json!({"entity":format!("test:model:sketch-entity#{name}"),"reversed":false}))
        .collect();
    let section = json!({"kind":"profile","at":{"kind":"input"},"picks":{"kind":"named","value":[
        {"target":{"kind":"sketch_region","value":{"sketch":SECTION_SKETCH,
            "region":{"outer":outer,"holes":[]}}}}]}});
    let mut features = vec![
        json!({"id":"sweep","definition":{"operation":{"kind":"sweep",
        "value":{"section":section}}}}),
    ];
    if whole_consumer {
        features.push(
            json!({"id":"extrude","definition":{"operation":{"kind":"extrude",
            "value":{"profile":{"kind":"sketch","value":SECTION_SKETCH}}}}}),
        );
    }
    let design = json!({"sketches":[{"id":SECTION_SKETCH}],"sketch_entities":entities,
        "features":features});
    let sketches = Sketches::new(&design);
    let selection = sketches
        .profile_selection(&section, SECTION_SKETCH)
        .unwrap();
    let selected = sketches.selected_regions(&selection, SECTION_SKETCH, true);
    let listed = sketches.listed_loops(SECTION_SKETCH);
    (
        listed,
        crate::design_history::sketch::whole_loops_as_profiles(selected),
    )
}

#[test]
fn a_sweep_lists_the_one_region_it_picks_among_other_curves() {
    let mut two = corners();
    two.extend([
        line("b2", [5., 0.], [6., 0.]),
        line("r2", [6., 0.], [6., 4.]),
        line("t2", [6., 4.], [5., 4.]),
        line("l2", [5., 4.], [5., 0.]),
    ]);
    let mut stray = corners();
    stray.push(line("stray", [3., 0.], [3., 4.]));
    for entities in [corners(), two.clone(), stray] {
        let (listed, selected) = swept_region(entities, false);
        assert_eq!(listed, 1);
        assert_eq!(selected["kind"], "sketch_profiles");
        assert_eq!(selected["value"]["profiles"], json!([0]));
    }
    // Another feature takes the whole sketch, so the list stays as it was.
    assert_eq!(swept_region(two, true).0, 0);
}
