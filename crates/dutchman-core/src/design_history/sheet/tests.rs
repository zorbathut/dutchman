#![allow(clippy::unwrap_used, clippy::indexing_slicing)]
use super::super::tests::{feature_id, sketch_id, square_sketch};

use super::*;

fn sheet(kind: &str, value: Value) -> Value {
    json!({"kind":{"kind":kind,"value":value},"native_options":{},"source_settings":{}})
}

fn design() -> Value {
    let (sketch, entities) = square_sketch(1, 1);
    json!({"scopes":[{"definition":"part","roots":["root"]}],
        "containers":[{"kind":"ordered","value":{"id":"root","kind":"timeline","members":[
            {"kind":"feature","value":feature_id(1)}, {"kind":"feature","value":feature_id(2)}]}}],
        "features":[{"id":feature_id(1),"definition":{"operation":{"kind":"sketch","value":sketch_id(1)}}},
            {"id":feature_id(2),"definition":{"operation":{"kind":"sheet_metal","value":sheet("flat_pattern",json!({}))}}}],
        "sketches":[sketch],"sketch_entities":entities})
}

fn run(value: Value) -> Result<(Value, Vec<String>), String> {
    let d = design();
    project(
        &value,
        &feature_id(2),
        &Plan::new(&d).unwrap(),
        &Sketches::new(&d),
        &Binder::new(&Value::Null),
    )
}

fn selection(target: Value) -> Value {
    json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[{"target":target}]}})
}

#[test]
fn wall_preserves_thickness_side_and_dependency() {
    let (row, dependencies) = run(sheet(
        "wall",
        json!({"profile":selection(json!({"kind":"sketch","value":sketch_id(1)})),
        "thickness":{"kind":"literal","value":1.25},"side":"against"}),
    ))
    .unwrap();
    assert_eq!(row["kind"], "sheet_metal_base_flange");
    assert_eq!(row["value"]["thickness"], 1.25);
    assert_eq!(row["value"]["side"], "reverse");
    assert_eq!(dependencies, vec![feature_id(1)]);
}

#[test]
fn symmetric_wall_reaches_the_writers_named_refusal() {
    let (row, _) = run(sheet(
        "wall",
        json!({
            "profile":selection(json!({"kind":"sketch","value":sketch_id(1)})),
            "thickness":{"kind":"literal","value":1.25}, "side":"symmetric"
        }),
    ))
    .unwrap();
    assert_eq!(row["value"]["side"], "symmetric");
}

#[test]
fn contour_preserves_entity_order_and_travel() {
    let mut profile =
        selection(json!({"kind":"sketch_entity","value":"test:design:sketch-entity#11"}));
    profile["picks"]["value"]
        .as_array_mut()
        .unwrap()
        .push(json!({"target":{"kind":"sketch_entity","value":"test:design:sketch-entity#10"}}));
    let (row, _) = run(sheet("contour_flange",json!({"profile":profile,
        "extent":{"kind":"between","start":{"kind":"at_origin"},"end":{"kind":"amount","value":{"kind":"literal","value":12.0}}},
        "thickness":{"kind":"one_side","value":{"value":{"kind":"literal","value":2.0},"side":{"kind":"right"}}},
        "bend":{"radius":{"kind":"literal","value":3.0},"radius_side":"inside"},"vertex_bends":[]}))).unwrap();
    assert_eq!(
        row["value"]["construction"]["profile"]["value"]["entities"],
        json!([
            "test:design:sketch-entity#11",
            "test:design:sketch-entity#10"
        ])
    );
    assert_eq!(
        row["value"]["construction"]["direction"],
        json!({"x":0.0,"y":0.0,"z":1.0})
    );
}

#[test]
fn flat_pattern_is_the_existing_noop() {
    assert_eq!(
        run(sheet("flat_pattern", json!({}))).unwrap().0["value"]["kind"],
        "FlatPattern"
    );
}

#[test]
fn unsupported_kinds_keep_the_existing_reasons() {
    for kind in ["unfold", "refold", "closed_corner", "hem"] {
        let reason = run(sheet(kind, json!({}))).unwrap_err();
        assert!(reason.contains(kind));
    }
}

#[test]
fn options_rules_and_fixed_flat_patterns_are_not_silently_dropped() {
    let mut value = sheet("flat_pattern", json!({}));
    value["native_options"] = json!({"synthetic:option":true});
    assert!(run(value).unwrap_err().contains("native_options"));
    // A rule is stated by reference; the projection does not resolve one yet.
    assert!(run(sheet(
        "wall",
        json!({"profile":selection(json!({"kind":"sketch","value":sketch_id(1)})), "rule":"r"})
    ))
    .unwrap_err()
    .contains("rule"));
    assert!(run(sheet(
        "flat_pattern",
        json!({"fixed":selection(json!({"kind":"face","value":"f"}))})
    ))
    .unwrap_err()
    .contains("fixed"));
}

#[test]
fn flange_uses_only_its_own_input_edges() {
    let d = design();
    let mut plan = Plan::new(&d).unwrap();
    plan.input_topologies
        .push(json!({"id":"before","input_of":feature_id(2),"edges":["e"]}));
    let value = sheet(
        "flange",
        json!({"edges":selection(json!({"kind":"edge","value":"e"})),
        "height":{"kind":"distance","value":{"kind":"literal","value":5.0}},
        "angle":{"kind":"literal","value":1.0},"width":{"kind":"full"},
        "bend":{"radius":{"kind":"literal","value":1.0},"radius_side":"inside"},
        "height_datum":"outer_sharp","position":"material_outside",
        "rule":{"thickness":{"kind":"literal","value":1.5},"bend_radius":{"kind":"literal","value":1.0}}}),
    );
    let row = project(
        &value,
        &feature_id(2),
        &plan,
        &Sketches::new(&d),
        &Binder::new(&Value::Null),
    )
    .unwrap()
    .0;
    assert_eq!(row["kind"], "sheet_metal_edge_flange");
    assert_eq!(row["value"]["thickness"], 1.5);
    assert_eq!(row["value"]["bend_radius"], 1.0);
    assert_eq!(row["value"]["edges"]["value"]["state"], "before");
    assert_eq!(row["value"]["bend_position"], "material_outside");
    let mut inside = value.clone();
    inside["kind"]["value"]["position"] = json!("material_inside");
    let inside = project(
        &inside,
        &feature_id(2),
        &plan,
        &Sketches::new(&d),
        &Binder::new(&Value::Null),
    )
    .unwrap()
    .0;
    assert_eq!(inside["value"]["bend_position"], "inside");
    // A radius of 0 the flange states itself is no reason to use its rule's.
    let mut sharp = value.clone();
    sharp["kind"]["value"]["bend"] = json!({"radius_side":"inside"});
    sharp["native_options"]["f3d:bend_radius"] =
        json!({"kind":"length","value":{"kind":"parameter","value":"test:design:parameter#1"}});
    let refused = project(
        &sharp,
        &feature_id(2),
        &plan,
        &Sketches::new(&d),
        &Binder::new(&Value::Null),
    );
    assert!(refused.unwrap_err().contains("sharp bend"));
    // The flip has no typed field: without it, the wall would start at the wrong sheet face.
    let mut flipped = value.clone();
    flipped["native_options"]["f3d:flange_flipped"] =
        json!({"kind":"bool","value":{"kind":"literal","value":true}});
    let refused = project(
        &flipped,
        &feature_id(2),
        &plan,
        &Sketches::new(&d),
        &Binder::new(&Value::Null),
    );
    assert!(refused.unwrap_err().contains("flipped"));
    plan.input_topologies[0]["input_of"] = json!(feature_id(1));
    assert!(project(
        &value,
        &feature_id(2),
        &plan,
        &Sketches::new(&d),
        &Binder::new(&Value::Null)
    )
    .unwrap_err()
    .contains("input state"));
}

#[test]
fn resolved_flange_edges_still_require_historical_membership() {
    let d = design();
    let mut plan = Plan::new(&d).unwrap();
    plan.input_topologies
        .push(json!({"id":"before","input_of":feature_id(2),"edges":["edge"]}));
    let mut value = sheet(
        "flange",
        json!({"edges":{"at":{"kind":"input"},"picks":{"kind":"named","value":[{
        "target":{"kind":"feature_result","value":feature_id(1)},
        "resolved":[{"kind":"edge","value":"edge"}]}]}},"bend":{"radius_side":"inside"}}),
    );
    let project_row = |value: &Value| {
        project(
            value,
            &feature_id(2),
            &plan,
            &Sketches::new(&d),
            &Binder::new(&Value::Null),
        )
    };
    assert_eq!(
        project_row(&value).unwrap().0["value"]["edges"]["value"]["edges"],
        json!(["edge"])
    );
    value["kind"]["value"]["edges"]["picks"]["value"][0]["resolved"][0]["value"] =
        json!("final-edge");
    assert_eq!(
        project_row(&value).unwrap_err(),
        "its selected flange edge does not belong to its input body"
    );
    value["kind"]["value"]["edges"]["picks"]["value"][0]["resolved"][0]["kind"] = json!("face");
    assert!(project_row(&value).is_err());
}

#[test]
fn wall_rule_preserves_dimensions_and_refuses_unknown_fields() {
    let mut value = sheet(
        "wall",
        json!({"profile":selection(json!({"kind":"sketch","value":sketch_id(1)})),
        "rule":{"thickness":{"kind":"literal","value":1.5},"bend_radius":{"kind":"literal","value":2.5},"k_factor":{"kind":"literal","value":0.42}}}),
    );
    let row = run(value.clone()).unwrap().0;
    assert_eq!(row["value"]["thickness"], 1.5);
    assert_eq!(row["value"]["bend_radius"], 2.5);
    assert_eq!(row["value"]["neutral_factor"], 0.42);
    value["kind"]["value"]["rule"]["relief"] = json!("custom");
    let reason = run(value).unwrap_err();
    assert!(
        reason.contains("rule") && reason.contains("relief"),
        "{reason}"
    );
}

#[test]
fn negative_contour_travel_reverses_the_axis_and_keeps_the_distance() {
    let profile = selection(json!({"kind":"sketch_entity","value":"test:design:sketch-entity#11"}));
    let (row, _) = run(sheet("contour_flange",json!({"profile":profile,
        "extent":{"kind":"between","start":{"kind":"at_origin"},"end":{"kind":"amount","value":{"kind":"literal","value":-12.0}}},
        "thickness":{"kind":"one_side","value":{"value":{"kind":"literal","value":2.0},"side":{"kind":"right"}}},
        "bend":{"radius":{"kind":"literal","value":3.0},"radius_side":"inside"}}))).unwrap();
    assert_eq!(row["value"]["construction"]["direction"]["z"], -1.0);
    assert_eq!(
        row["value"]["construction"]["extent"]["side"]["termination"]["length"],
        12.0
    );
}

#[test]
fn referenced_rule_keeps_neutral_factor_and_checks_conflicts() {
    let mut d = design();
    d["sheet_metal_rules"] = json!([{
        "id":"test:design:sheet-metal-rule#1", "scope":"part",
        "thickness":{"kind":"literal","value":2.0},
        "bend":{"radius":{"kind":"literal","value":2.0},"radius_side":"inside"},
        "allowance":{"kind":"k_factor","value":{"kind":"literal","value":0.4}},
        "native_options":{},"source_settings":{}
    }]);
    let plan = Plan::new(&d).unwrap();
    let data = json!({"rule":"test:design:sheet-metal-rule#1"});
    let mut operands = json!({"thickness":2.0,"bend_radius":2.0});
    rule(&data, "f", &mut operands, &plan, &Binder::new(&d)).unwrap();
    assert_eq!(operands["neutral_factor"], 0.4);
    // The operation's own radius is used in place of the rule's.
    let mut own = json!({"thickness":2.0,"bend_radius":5.0});
    rule(&data, "f", &mut own, &plan, &Binder::new(&d)).unwrap();
    assert_eq!(own["bend_radius"], 5.0);
    assert_eq!(own["neutral_factor"], 0.4);
    operands["thickness"] = json!(3.0);
    assert!(rule(&data, "f", &mut operands, &plan, &Binder::new(&d))
        .unwrap_err()
        .contains("conflicts"));
    assert!(rule(
        &json!({"rule":"test:design:sheet-metal-rule#missing"}),
        "f",
        &mut json!({}),
        &plan,
        &Binder::new(&d)
    )
    .unwrap_err()
    .contains("not resolved"));
    d["sheet_metal_rules"][0]["allowance"]["kind"] = json!("bend_table");
    assert!(rule(
        &data,
        "f",
        &mut json!({}),
        &Plan::new(&d).unwrap(),
        &Binder::new(&d)
    )
    .unwrap_err()
    .contains("not supported yet"));
}

#[test]
fn generated_flange_edge_targets_still_require_their_own_input_state() {
    let d = design();
    let mut plan = Plan::new(&d).unwrap();
    plan.input_topologies
        .push(json!({"id":"before","input_of":feature_id(2),"edges":["test:geometry:edge#edge-a","test:geometry:edge#edge-b"]}));
    let picks: Vec<_> = ["test:geometry:edge#edge-a", "test:geometry:edge#edge-b"]
        .iter()
        .enumerate()
        .map(|(index, edge)| {
            json!({
        "target":{"kind":"entity","value":{"kind":"generated","value":{
            "kind":"edge","feature":feature_id(1),"index":index}}},
        "resolved":[{"kind":"edge","value":edge}]})
        })
        .collect();
    let mut value = sheet(
        "flange",
        json!({"edges":{"at":{"kind":"input"},
        "picks":{"kind":"named","value":picks}},"bend":{"radius_side":"inside"}}),
    );
    let _: cadmpeg_ir::design::ops::sheet_metal::SheetMetal =
        serde_json::from_value(value.clone()).unwrap();
    let project_row = |value: &Value| {
        project(
            value,
            &feature_id(2),
            &plan,
            &Sketches::new(&d),
            &Binder::new(&Value::Null),
        )
    };
    assert_eq!(
        project_row(&value).unwrap().0["value"]["edges"]["value"]["edges"],
        json!(["test:geometry:edge#edge-a", "test:geometry:edge#edge-b"])
    );
    value["kind"]["value"]["edges"]["picks"]["value"][1]["resolved"][0]["value"] =
        json!("test:geometry:edge#final-edge");
    // The refusal names the one selected edge ("does not belong").
    assert!(project_row(&value)
        .unwrap_err()
        .contains("does not belong to its input body"));
    value["kind"]["value"]["edges"]["picks"]["value"][1]["resolved"][0]["value"] =
        json!("test:geometry:edge#edge-a");
    assert!(project_row(&value).unwrap_err().contains("repeated"));
    value["kind"]["value"]["edges"]["picks"]["value"][1]["target"]["value"]["value"]["kind"] =
        json!("face");
    assert!(project_row(&value)
        .unwrap_err()
        .contains("whole named input edges"));
}

#[test]
fn a_fold_along_a_line_names_what_the_source_leaves_out() {
    // A reader that has the radius and only a native reference to the line.
    let unread = sheet(
        "bend",
        json!({"line":{"at":{"kind":"input"},"picks":{"kind":"unread"},"native":"test:line"},
            "radius":{"kind":"literal","value":2.0},"radius_side":"inside"}),
    );
    let why = run(unread).unwrap_err();
    for what in [
        "which sketch line or edge it folds along",
        "its angle",
        "where the bend lies against the line",
        "which face of the sheet holds the line",
        "which side of the line stays put",
    ] {
        assert!(why.contains(what), "{why}");
    }
    assert!(!why.contains("its radius"), "{why}");

    let stated = sheet(
        "bend",
        json!({"line":selection(json!({"kind":"sketch_entity","value":"test:line"})),
            "angle":{"kind":"literal","value":1.0},
            "radius":{"kind":"literal","value":2.0},"radius_side":"inside",
            "zone":"centered","line_face":"inner","fixed_side":"left"}),
    );
    assert_eq!(
        run(stated).unwrap_err(),
        "its fold line is not in a sketch of this design"
    );
}

fn complete_fold() -> Value {
    json!({"line":selection(json!({"kind":"sketch_entity","value":"test:design:sketch-entity#10"})),
        "angle":{"kind":"literal","value":1.0},
        "radius":{"kind":"literal","value":2.0},"radius_side":"inside",
        "zone":"centered","line_face":"inner","fixed_side":"left"})
}

#[test]
fn a_complete_fold_keeps_what_the_source_states_and_its_sketch() {
    let (row, dependencies) = run(sheet("bend", complete_fold())).unwrap();
    assert_eq!(
        row,
        json!({"kind":"sheet_fold","value":{
            "line":{"sketch":sketch_id(1),"entity":"test:design:sketch-entity#10"},
            "angle":1.0,"radius":2.0,"radius_side":"inside",
            "zone":"centered","line_face":"inner","fixed_side":"left"}})
    );
    assert_eq!(dependencies, vec![feature_id(1)]);
}

#[test]
fn a_fold_the_row_cannot_hold_is_refused_by_name() {
    for (key, value, reason) in [
        (
            "flat_length",
            json!({"kind":"literal","value":4.0}),
            "flat length",
        ),
        ("zone", json!("other"), "position against the line"),
        ("line_face", json!("other"), "line face"),
        ("fixed_side", json!("other"), "fixed side"),
        ("radius_side", json!("other"), "radius side"),
        (
            "line",
            selection(json!({"kind":"edge","value":"test:edge"})),
            "a fold along an edge",
        ),
    ] {
        let mut data = complete_fold();
        data[key] = value;
        let why = run(sheet("bend", data)).unwrap_err();
        assert!(why.contains(reason), "{key}: {why}");
    }
    let mut data = complete_fold();
    let pick = data["line"]["picks"]["value"][0].clone();
    data["line"]["picks"]["value"]
        .as_array_mut()
        .unwrap()
        .push(pick);
    assert!(run(sheet("bend", data))
        .unwrap_err()
        .contains("more than one line"));
}

#[test]
fn attached_bends_preserve_the_explicit_plate_pair_and_own_input_edges() {
    let d = design();
    let mut plan = Plan::new(&d).unwrap();
    plan.input_topologies
        .push(json!({"id":"bend-input","input_of":feature_id(2),"edges":["test:geometry:edge#attachment"]}));
    for plate in [feature_id(1), feature_id(7)] {
        let value = sheet(
            "attached_bend",
            json!({"plate":plate,
            "attachment":{"at":{"kind":"input"},"picks":{"kind":"named","value":[{
                "target":{"kind":"feature_result","value":plate},
                "resolved":[{"kind":"edge","value":"test:geometry:edge#attachment"}]}]}},
            "inside_radius":{"kind":"literal","value":2.0},
            "relief":{"form":"style_default","width":{"kind":"literal","value":1.0},"depth":{"kind":"literal","value":0.5},"minimum_remnant":{"kind":"literal","value":0.0},"seam_gap":{"kind":"literal","value":0.0}},
            "transition_form":"style_default","transition_radius":{"kind":"literal","value":0.0}}),
        );
        // Exercise the pinned wire type as well as the projection.
        let _: cadmpeg_ir::design::ops::sheet_metal::SheetMetal =
            serde_json::from_value(value.clone()).unwrap();
        let (row, _) = project(
            &value,
            &feature_id(2),
            &plan,
            &Sketches::new(&d),
            &Binder::new(&Value::Null),
        )
        .unwrap();
        assert_eq!(row["kind"], "sheet_metal_bend");
        assert_eq!(row["value"]["plate"], plate);
        assert_eq!(row["value"]["inside_radius"], 2.0);
        assert_eq!(row["value"]["attachment"]["value"]["state"], "bend-input");
        assert_eq!(
            row["value"]["attachment"]["value"]["edges"],
            json!(["test:geometry:edge#attachment"])
        );
        assert_eq!(row["value"]["relief"]["width"], 1.0);
        assert_eq!(row["value"]["transition"]["form"], "style_default");
        assert_eq!(row["value"]["transition"]["radius"], 0.0);
    }
}

#[test]
fn attached_plate_keeps_profile_side_and_sketch_dependency() {
    let d = design();
    let mut plan = Plan::new(&d).unwrap();
    plan.input_topologies
        .push(json!({"id":"plate-input","input_of":feature_id(2),"edges":["test:geometry:edge#attachment"]}));
    let value = sheet(
        "attached_plate",
        json!({
        "profile":selection(json!({"kind":"sketch","value":sketch_id(1)})),
        "thickness":{"kind":"literal","value":1.0}, "side":"along",
        "attachment":{"at":{"kind":"input"},"picks":{"kind":"named","value":[{
            "target":{"kind":"feature_result","value":feature_id(1)},
            "resolved":[{"kind":"edge","value":"test:geometry:edge#attachment"}]}]}}}),
    );
    let _: cadmpeg_ir::design::ops::sheet_metal::SheetMetal =
        serde_json::from_value(value.clone()).unwrap();
    let (row, dependencies) = project(
        &value,
        &feature_id(2),
        &plan,
        &Sketches::new(&d),
        &Binder::new(&Value::Null),
    )
    .unwrap();
    let mut repeated = value.clone();
    repeated["native_options"]["inventor:attachment_edges"] =
        json!({"kind":"ordered_selection","value":value["kind"]["value"]["attachment"]});
    assert_eq!(
        project(
            &checked_attachment_options(&repeated).unwrap(),
            &feature_id(2),
            &plan,
            &Sketches::new(&d),
            &Binder::new(&Value::Null),
        )
        .unwrap(),
        (row.clone(), dependencies.clone())
    );
    assert_eq!(row["kind"], "sheet_metal_attached_plate");
    assert_eq!(row["value"]["profile"]["value"], sketch_id(1));
    assert_eq!(row["value"]["side"], "forward");
    assert_eq!(
        row["value"]["attachment"]["value"]["edges"],
        json!(["test:geometry:edge#attachment"])
    );
    assert_eq!(dependencies, vec![feature_id(1)]);
    assert!(run(sheet("bend", json!({})))
        .unwrap_err()
        .contains("plate reference is missing"));
    plan.input_topologies[0]["input_of"] = json!(feature_id(1));
    assert!(project(
        &value,
        &feature_id(2),
        &plan,
        &Sketches::new(&d),
        &Binder::new(&Value::Null)
    )
    .unwrap_err()
    .contains("input state"));
}

#[test]
fn an_unchanged_corner_stops_where_the_stored_body_changes() {
    let d = design();
    let corner = sheet("unchanged_corner", json!({"bend":feature_id(1)}));
    for (changes, stops) in [(true, true), (false, false)] {
        let mut plan = Plan::new(&d).unwrap();
        plan.input_topologies =
            vec![json!({"id":"input","input_of":feature_id(2),"corner_changes":changes})];
        let result = project(
            &corner,
            &feature_id(2),
            &plan,
            &Sketches::new(&d),
            &Binder::new(&Value::Null),
        );
        assert_eq!(result.is_err(), stops, "{result:?}");
    }
}

#[test]
fn an_explicitly_unchanged_corner_reaches_the_writers_no_op() {
    let source = sheet("unchanged_corner", json!({"bend":feature_id(1)}));
    let _: cadmpeg_ir::design::feature::FeatureOperation =
        serde_json::from_value(json!({"kind":"sheet_metal","value":source})).unwrap();
    let (row, dependencies) = run(source).unwrap();
    assert_eq!(
        row,
        json!({"kind":"sheet_metal_corner","value":{
        "bend":feature_id(1),"effect":"unchanged"}})
    );
    assert!(dependencies.is_empty());
    assert!(run(sheet("unchanged_corner", json!({}))).is_err());
    assert!(run(sheet(
        "unchanged_corner",
        json!({"bend":feature_id(1),"relief":1.0})
    ))
    .is_err());
}

#[test]
fn sheet_rule_resolves_bound_dimensions_and_names_missing_values() {
    for resolved in [true, false] {
        let mut d = design();
        d["parameters"] = json!([{"id":"size","name":"Thickness",
            "kind":{"kind":"quantity","value":{"length":1,"mass":0,"angle":0,"time":0}},
            "unit":[{"symbol":"mm","power":1}],"definition":{"kind":"driven"}}]);
        if resolved {
            d["parameters"][0]["value"] = json!({"kind":"number","value":2.0});
        }
        let binder = Binder::new(&d);
        let plan = Plan::new(&d).unwrap();
        let mut row = json!({});
        let result = rule(
            &json!({"rule":{"thickness":{"kind":"parameter","value":"size"}}}),
            "f",
            &mut row,
            &plan,
            &binder,
        );
        if resolved {
            result.unwrap();
            assert_eq!(row["thickness"], 2.0);
            assert_eq!(binder.take(), ["Thickness"]);
        } else {
            let why = result.unwrap_err();
            assert!(
                why.contains("Thickness") && why.contains("resolved value"),
                "{why}"
            );
        }
    }
}

#[test]
fn wall_thickness_uses_the_parameter_cache() {
    let mut d = design();
    d["parameters"] = json!([{"id":"size","name":"Thickness",
        "kind":{"kind":"quantity","value":{"length":1,"mass":0,"angle":0,"time":0}},
        "definition":{"kind":"driven"},"value":{"kind":"number","value":1.5}}]);
    let binder = Binder::new(&d);
    let value = sheet(
        "wall",
        json!({"profile":selection(json!({"kind":"sketch","value":sketch_id(1)})),
        "thickness":{"kind":"parameter","value":"size"},"side":"along"}),
    );
    let (row, _) = project(
        &value,
        &feature_id(2),
        &Plan::new(&d).unwrap(),
        &Sketches::new(&d),
        &binder,
    )
    .unwrap();
    assert_eq!(row["value"]["thickness"], 1.5);
    assert_eq!(binder.take(), ["Thickness"]);
}

#[test]
fn seam_and_remnant_options_are_not_silently_dropped() {
    for key in ["inventor:seam_gap", "inventor:minimum_remnant"] {
        let mut value = sheet("flat_pattern", json!({}));
        value["native_options"][key] =
            json!({"kind":"length","value":{"kind":"parameter","value":"size"}});
        let why = run(value).unwrap_err();
        assert!(
            why.contains(key) && why.contains("not supported yet"),
            "{why}"
        );
    }
}

// Without the named refusal, a seam stops on its option keys, its source settings, or "native".
#[test]
fn an_inventor_corner_seam_is_refused_by_name_whatever_it_states() {
    let gap = json!({"inventor:gap":{"kind":"length","value":{"kind":"literal","value":0.5}}});
    for (options, settings) in [
        (json!({}), json!({})),
        (gap.clone(), json!({})),
        (json!({}), gap.clone()),
    ] {
        let mut seam = json!({"kind":{"kind":"native","value":"inventor:SheetMetalCornerSeam"}});
        seam["native_options"] = options;
        seam["source_settings"] = settings;
        assert_eq!(
            run(seam).unwrap_err(),
            "Inventor corner seams aren't supported yet"
        );
    }
    // Another native sheet-metal kind keeps its own reason.
    let other = run(
        json!({"kind":{"kind":"native","value":"inventor:Synthetic"},
        "native_options":{},"source_settings":{}}),
    )
    .unwrap_err();
    assert!(!other.contains("corner seam"), "{other}");
}

#[test]
fn source_settings_require_checked_constructions_and_preserve_typed_refusals() {
    let mut value = sheet(
        "wall",
        json!({"profile":selection(json!({"kind":"sketch","value":sketch_id(1)})),
        "thickness":{"kind":"literal","value":1.25},"side":"against"}),
    );
    value["source_settings"] =
        json!({"test:setting":{"kind":"text","value":{"kind":"literal","value":"private-value"}}});
    let row = run(value.clone()).unwrap().0;
    assert_eq!(row["value"]["unread_sheet_options"], true);
    assert_eq!(row["value"]["unread_source_settings_count"], 1);
    assert_eq!(row["value"]["thickness"], 1.25);
    assert_eq!(row["value"]["side"], "reverse");
    value["kind"]["value"]["side"] = json!("unresolved");
    assert!(run(value.clone()).unwrap_err().contains("side"));
    value["kind"] = json!({"kind":"flat_pattern","value":{}});
    assert!(run(value).unwrap_err().contains("source_settings"));
}

#[test]
fn referenced_source_settings_do_not_hide_typed_rule_operands() {
    let mut d = design();
    d["sheet_metal_rules"] = json!([{
        "id":"test:design:sheet-metal-rule#1", "scope":"part",
        "thickness":{"kind":"literal","value":2.0},
        "bend":{"radius":{"kind":"literal","value":2.0},"radius_side":"inside"},
        "allowance":{"kind":"k_factor","value":{"kind":"literal","value":0.4}},
        "native_options":{},"source_settings":{"test:setting":{"kind":"bool","value":{"kind":"literal","value":true}}}
    }]);
    let data = json!({"rule":"test:design:sheet-metal-rule#1"});
    let mut operands = json!({});
    rule(
        &data,
        "f",
        &mut operands,
        &Plan::new(&d).unwrap(),
        &Binder::new(&d),
    )
    .unwrap();
    assert_eq!(operands["thickness"], 2.0);
    assert_eq!(operands["bend_radius"], 2.0);
    assert_eq!(operands["neutral_factor"], 0.4);
    let value = sheet("wall", data.clone());
    assert_eq!(unread_source_settings(&value, &Plan::new(&d).unwrap()), 1);
    for (field, replacement, reason) in [
        (
            "bend",
            json!({"radius":{"kind":"literal","value":2.0},"radius_side":"outside"}),
            "radius side",
        ),
        ("allowance", json!({"kind":"table"}), "allowance"),
        ("relief", json!({"kind":"native"}), "relief"),
    ] {
        let mut refused = d.clone();
        refused["sheet_metal_rules"][0][field] = replacement;
        assert!(rule(
            &data,
            "f",
            &mut json!({}),
            &Plan::new(&refused).unwrap(),
            &Binder::new(&refused)
        )
        .unwrap_err()
        .contains(reason));
    }
    assert!(rule(
        &data,
        "f",
        &mut json!({"thickness":3.0}),
        &Plan::new(&d).unwrap(),
        &Binder::new(&d)
    )
    .unwrap_err()
    .contains("thickness conflicts"));
}

#[test]
fn attached_options_require_complete_exact_typed_duplicates() {
    let attachment = json!({"at":{"kind":"input"},"native":["test:attachment"],
        "picks":{"kind":"named","value":[
            {"target":{"kind":"native","value":{}},
             "native":{"codec":"inventor","value":{"kind":"integers","value":[901]}},
             "witness":{"point":{"x":3.0,"y":4.0,"z":0.0}}},
            {"target":{"kind":"edge","value":"test:other-edge"}}]}});
    let mut source = sheet(
        "attached_bend",
        json!({"attachment":attachment,
        "plate":"test:plate", "transition_radius":{"kind":"literal","value":2.0},
        "relief":{"minimum_remnant":{"kind":"literal","value":0.5},
            "width":{"kind":"literal","value":1.0},
            "depth":{"kind":"parameter","value":"test:depth"},
            "seam_gap":{"kind":"literal","value":0.25}}}),
    );
    let data = source["kind"]["value"].clone();
    source["native_options"] = json!({
        "inventor:attachment_edges":{"kind":"ordered_selection","value":attachment},
        "inventor:attachment":{"kind":"text","value":{"kind":"literal","value":"test:attachment"}},
        "inventor:paired_plate":{"kind":"text","value":{"kind":"literal","value":"test:plate"}},
        "inventor:transition_radius":{"kind":"length","value":data["transition_radius"]},
        "inventor:minimum_remnant":{"kind":"length","value":data["relief"]["minimum_remnant"]},
        "inventor:relief_width":{"kind":"length","value":data["relief"]["width"]},
        "inventor:relief_depth":{"kind":"length","value":data["relief"]["depth"]},
        "inventor:seam_gap":{"kind":"length","value":data["relief"]["seam_gap"]}});
    let checked = checked_attachment_options(&source).unwrap();
    assert_eq!(checked["native_options"], json!({}));
    assert_eq!(checked["kind"], source["kind"]);
    for name in source["native_options"].as_object().unwrap().keys() {
        for replacement in [Value::Null, json!({"kind":"text","value":"different"})] {
            let mut changed = source.clone();
            changed["native_options"][name] = replacement;
            let why = checked_attachment_options(&changed).unwrap_err();
            assert!(why.contains(name) && why.contains("differs"), "{why}");
        }
    }
    for field in ["attachment", "plate", "relief", "transition_radius"] {
        let mut missing = source.clone();
        missing["kind"]["value"]
            .as_object_mut()
            .unwrap()
            .remove(field);
        assert!(checked_attachment_options(&missing)
            .unwrap_err()
            .contains("no matching typed operand"));
    }
    let mut unknown = source.clone();
    unknown["native_options"]["inventor:unknown"] = json!(true);
    assert!(checked_attachment_options(&unknown)
        .unwrap_err()
        .contains("inventor:unknown"));
    for mutation in ["order", "witness", "native", "context", "extra"] {
        let mut changed = source.clone();
        let option = &mut changed["native_options"]["inventor:attachment_edges"];
        match mutation {
            "order" => option["value"]["picks"]["value"]
                .as_array_mut()
                .unwrap()
                .reverse(),
            "witness" => option["value"]["picks"]["value"][0]["witness"]["point"]["x"] = json!(8.0),
            "native" => {
                option["value"]["picks"]["value"][0]["native"]["value"]["value"] = json!([902])
            }
            "context" => option["value"]["at"] = json!({"kind":"current"}),
            _ => option["extra"] = json!(true),
        }
        assert!(checked_attachment_options(&changed)
            .unwrap_err()
            .contains("inventor:attachment_edges"));
    }
    // Equality only discharges the duplicate option. Existing recipe checks still run.
    assert!(run(checked).is_err());
}

// A plate or bend as Inventor states it: native picks proven by their witnesses, and options
// that repeat the typed operands before those proofs.
#[test]
fn a_bend_stored_as_one_change_with_its_plate_takes_the_plates_edges() {
    let point = |x: f64| json!({"x":x,"y":0.0,"z":0.0});
    let attachment = json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[{
        "target":{"kind":"native","value":{}},
        "native":{"codec":"inventor","value":{"kind":"integers","value":[1]}},
        "witness":{"point":point(2.0),"direction":{"x":1.0,"y":0.0,"z":0.0},
            "endpoints":[point(0.0),point(4.0)],"curves":[]},
        "resolved":[{"kind":"edge","value":"test:edge#joined"}]}]}});
    let plate = sheet(
        "attached_plate",
        json!({"profile":selection(json!({"kind":"sketch","value":sketch_id(1)})),
            "thickness":{"kind":"literal","value":1.0},"side":"along","attachment":attachment}),
    );
    let bend = sheet(
        "attached_bend",
        json!({"plate":feature_id(2),"attachment":attachment,
            "inside_radius":{"kind":"literal","value":2.0}}),
    );
    // The state before the plate holds the edge. The one after it is the finished flange,
    // where that edge is gone.
    let states = [
        json!({"id":"before-plate","input_of":feature_id(2),"edges":["test:edge#joined"],
            "edge_geometry":[{"edge":"test:edge#joined","start":point(0.0),"end":point(4.0),
                "interior":point(2.0),"tangent":{"x":1.0,"y":0.0,"z":0.0},"curve_kind":"line"}]}),
        json!({"id":"finished","input_of":feature_id(3),"input_after":feature_id(2),
            "edges":["test:edge#outer"],
            "edge_geometry":[{"edge":"test:edge#outer","start":point(-9.0),"end":point(9.0),
                "interior":point(5.0),"tangent":{"x":1.0,"y":0.0,"z":0.0},"curve_kind":"line"}]}),
    ];
    let run = |plate: &Value, bend: &Value, states: &[Value]| {
        let mut d = design();
        d["containers"][0]["value"]["members"]
            .as_array_mut()
            .unwrap()
            .push(json!({"kind":"feature","value":feature_id(3)}));
        d["features"][1]["definition"]["operation"]["value"] = plate.clone();
        d["features"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id":feature_id(3),
            "definition":{"operation":{"kind":"sheet_metal","value":bend}}}));
        let mut plan = Plan::new(&d).unwrap();
        plan.input_topologies = states.to_vec();
        super::super::ops::project(
            &json!({"kind":"sheet_metal","value":bend}),
            &feature_id(3),
            &plan,
            &Sketches::new(&d),
            &Binder::new(&Value::Null),
        )
    };
    let (row, _) = run(&plate, &bend, &states).unwrap();
    assert_eq!(row["kind"], "sheet_metal_bend");
    assert_eq!(row["value"]["plate"], feature_id(2));
    assert_eq!(row["value"]["attachment"]["value"]["state"], "before-plate");
    assert_eq!(
        row["value"]["attachment"]["value"]["edges"],
        json!(["test:edge#joined"])
    );

    // A plate that states another edge, one with a step between, and one whose own state does
    // not hold the edge prove nothing about the bend.
    let reason = "its selected flange edge does not belong to its input body";
    let mut other = plate.clone();
    other["kind"]["value"]["attachment"]["picks"]["value"][0]["native"]["value"]["value"] =
        json!([2]);
    assert_eq!(run(&other, &bend, &states).unwrap_err(), reason);
    let mut between = states.clone();
    between[1]["input_after"] = json!("test:design:feature#between");
    assert_eq!(run(&plate, &bend, &between).unwrap_err(), reason);
    let mut absent = states.clone();
    absent[0]["edges"] = json!(["test:edge#outer"]);
    absent[0]["edge_geometry"] = states[1]["edge_geometry"].clone();
    assert_eq!(run(&plate, &bend, &absent).unwrap_err(), reason);
}

#[test]
fn repeated_options_and_witnessed_native_picks_reach_the_attached_rows() {
    let d = design();
    let point = |x: f64, y: f64| json!({"x":x,"y":y,"z":0.0});
    let direction = json!({"x":1.0,"y":0.0,"z":0.0});
    let edges = ["test:geometry:edge#a", "test:geometry:edge#b"];
    let sample = |edge: &str, y: f64| {
        json!({"edge":edge,"start":point(0.0,y),"end":point(4.0,y),"interior":point(2.0,y),
            "tangent":direction,"curve_kind":"line"})
    };
    let mut plan = Plan::new(&d).unwrap();
    plan.input_topologies
        .push(json!({"id":"input","input_of":feature_id(2),"edges":edges,
            "edge_geometry":[sample(edges[0], 0.0), sample(edges[1], 3.0)]}));
    let pick = |name: u32, y: f64| {
        json!({"target":{"kind":"native","value":{}},
            "native":{"codec":"inventor","value":{"kind":"integers","value":[name]}},
            "witness":{"point":point(2.0,y),"direction":direction,
                "endpoints":[point(0.0,y),point(4.0,y)],"curves":[]}})
    };
    let attachment = json!({"at":{"kind":"input"},
        "picks":{"kind":"named","value":[pick(1, 0.0), pick(2, 3.0)]},
        "native":["inventor:pmdc:feature-property#183"]});
    let option = json!({"kind":"ordered_selection","value":attachment});
    let project_value = |plan: &Plan, value: &Value| {
        super::super::ops::project(
            &json!({"kind":"sheet_metal","value":value}),
            &feature_id(2),
            plan,
            &Sketches::new(&d),
            &Binder::new(&Value::Null),
        )
    };

    let mut plate = sheet(
        "attached_plate",
        json!({"profile":selection(json!({"kind":"sketch","value":sketch_id(1)})),
            "thickness":{"kind":"literal","value":1.0},"side":"along","attachment":attachment}),
    );
    plate["native_options"]["inventor:attachment_edges"] = option.clone();
    let (row, dependencies) = project_value(&plan, &plate).unwrap();
    assert_eq!(row["kind"], "sheet_metal_attached_plate");
    assert_eq!(row["value"]["attachment"]["value"]["edges"], json!(edges));
    assert!(row["value"].get("unread_sheet_options").is_none());
    assert_eq!(dependencies, vec![feature_id(1)]);

    let mut bend = sheet(
        "attached_bend",
        json!({"plate":feature_id(1),"attachment":attachment,
            "inside_radius":{"kind":"literal","value":2.0}}),
    );
    bend["native_options"]["inventor:attachment_edges"] = option;
    bend["native_options"]["inventor:attachment"] = json!({"kind":"text",
        "value":{"kind":"literal","value":"inventor:pmdc:feature-property#183"}});
    let (row, _) = project_value(&plan, &bend).unwrap();
    assert_eq!(row["value"]["attachment"]["value"]["edges"], json!(edges));

    // A stated identity is not taken when the input state cannot check its witness.
    let mut swapped = plate.clone();
    swapped["native_options"] = json!({});
    let attachment = &mut swapped["kind"]["value"]["attachment"];
    attachment.as_object_mut().unwrap().remove("native");
    attachment["picks"]["value"][0]["resolved"] = json!([{"kind":"edge","value":edges[0]}]);
    attachment["picks"]["value"]
        .as_array_mut()
        .unwrap()
        .truncate(1);
    plan.input_topologies[0]["edge_geometry"] = json!([sample(edges[1], 3.0)]);
    assert_eq!(
        project_value(&plan, &swapped).unwrap_err(),
        super::super::native_picks::DISAGREEMENT
    );
}

#[test]
fn apply_rule_validates_operands_without_building_geometry() {
    let operands = json!({"thickness":{"kind":"literal","value":2.0},
        "bend_radius":{"kind":"literal","value":3.0},
        "k_factor":{"kind":"literal","value":0.4}});
    let source = sheet("apply_rule", json!({"rule":operands}));
    let (row, dependencies) = run(source.clone()).unwrap();
    assert_eq!(row["kind"], "sheet_metal_rule");
    assert!(dependencies.is_empty());
    let mut selected = source.clone();
    selected["kind"]["value"]["bodies"] = selection(json!({"kind":"body","value":"b"}));
    assert!(run(selected).unwrap_err().contains("body selection"));
    let mut incomplete = source;
    incomplete["kind"]["value"]["rule"]["k_factor"] = Value::Null;
    assert!(run(incomplete).unwrap_err().contains("neutral_factor"));
}

#[test]
fn wall_inherits_only_one_preceding_rule_in_its_scope() {
    let mut d = design();
    let application = sheet(
        "apply_rule",
        json!({"rule":{
        "thickness":{"kind":"literal","value":2.0},
        "bend_radius":{"kind":"literal","value":3.0},
        "k_factor":{"kind":"literal","value":0.4}}}),
    );
    d["features"][0]["definition"]["operation"] = json!({"kind":"sheet_metal","value":application});
    let value = sheet("wall", json!({}));
    let plan = Plan::new(&d).unwrap();
    let resolved = governing_sheet(&value, &feature_id(2), &plan, &Binder::new(&d)).unwrap();
    let mut operands = json!({});
    rule(
        &resolved["kind"]["value"],
        &feature_id(2),
        &mut operands,
        &plan,
        &Binder::new(&d),
    )
    .unwrap();
    assert_eq!(
        operands,
        json!({"thickness":2.0,"bend_radius":3.0,"neutral_factor":0.4})
    );
    // A later application cannot govern an earlier operation.
    assert_eq!(
        governing_sheet(&value, &feature_id(1), &plan, &Binder::new(&d)).unwrap(),
        value
    );
}

/// The SolidWorks reader keeps the step's own dimensions in its options map.
#[test]
fn unread_options_of_an_applied_rule_reach_the_steps_it_governs() {
    let options = json!({"sldprt:D1":{"kind":"length","value":{"kind":"literal","value":3.0}}});
    let mut application = sheet(
        "apply_rule",
        json!({"rule":{
        "thickness":{"kind":"literal","value":2.0},
        "bend_radius":{"kind":"literal","value":3.0},
        "k_factor":{"kind":"literal","value":0.4}}}),
    );
    let mut d = design();
    d["features"][0]["definition"]["operation"] =
        json!({"kind":"sheet_metal","value":application.clone()});
    let wall = sheet("wall", json!({}));
    let unread = |d: &Value| {
        governed(
            &wall,
            &feature_id(2),
            &Plan::new(d).unwrap(),
            &Binder::new(d),
        )
        .unwrap()
        .1
    };
    assert!(!unread(&d));
    application["native_options"] = options;
    assert_eq!(
        run(application.clone()).unwrap().0["value"]["unread_sheet_options"],
        true
    );
    d["features"][0]["definition"]["operation"] = json!({"kind":"sheet_metal","value":application});
    assert!(unread(&d));
    d["features"][0]["component"] = json!("other");
    assert!(governed(
        &wall,
        &feature_id(2),
        &Plan::new(&d).unwrap(),
        &Binder::new(&d)
    )
    .unwrap_err()
    .contains("another component"));
}

#[test]
fn multiple_rule_applications_do_not_choose_a_default() {
    let mut d = design();
    let application = sheet(
        "apply_rule",
        json!({"rule":{
        "thickness":{"kind":"literal","value":2.0},
        "bend_radius":{"kind":"literal","value":3.0},
        "k_factor":{"kind":"literal","value":0.4}}}),
    );
    d["features"][0]["definition"]["operation"] = json!({"kind":"sheet_metal","value":application});
    let mut second = d["features"][0].clone();
    second["id"] = json!(feature_id(3));
    d["features"].as_array_mut().unwrap().push(second);
    d["containers"][0]["value"]["members"] = json!([
        {"kind":"feature","value":feature_id(1)},
        {"kind":"feature","value":feature_id(3)},
        {"kind":"feature","value":feature_id(2)}]);
    assert!(governing_sheet(
        &sheet("wall", json!({})),
        &feature_id(2),
        &Plan::new(&d).unwrap(),
        &Binder::new(&d)
    )
    .unwrap_err()
    .contains("ambiguous"));
}

#[test]
fn wall_keeps_a_proven_region_boundary() {
    let mut d = design();
    let region = json!({"outer":(0..4).map(|k| json!({"entity":format!("test:design:sketch-entity#1{k}")})).collect::<Vec<_>>(),"holes":[]});
    let operation = sheet(
        "wall",
        json!({"profile":selection(json!({"kind":"sketch_region","value":{"sketch":sketch_id(1),"region":region}})),"thickness":{"kind":"literal","value":1.0}}),
    );
    d["features"][1]["definition"]["operation"]["value"] = operation.clone();
    let (row, dependencies) = project(
        &operation,
        &feature_id(2),
        &Plan::new(&d).unwrap(),
        &Sketches::new(&d),
        &Binder::new(&Value::Null),
    )
    .unwrap();
    assert_eq!(row["value"]["profile"]["kind"], "sketch_profiles");
    assert_eq!(row["value"]["profile"]["value"]["profiles"], json!([0]));
    assert_eq!(dependencies, vec![feature_id(1)]);
}

#[test]
fn wall_refuses_a_region_with_a_missing_carrier() {
    let profile = selection(
        json!({"kind":"sketch_region","value":{"sketch":sketch_id(1),"region":{"outer":[{"entity":"missing"}],"holes":[]}}}),
    );
    assert!(run(sheet("wall", json!({"profile":profile}))).is_err());
}

#[test]
fn contour_accepts_a_whole_open_sketch() {
    let mut d = design();
    d["sketch_entities"].as_array_mut().unwrap().truncate(2);
    let operation = sheet(
        "contour_flange",
        json!({
        "profile":selection(json!({"kind":"sketch","value":sketch_id(1)})),
        "extent":{"kind":"between","start":{"kind":"at_origin"},"end":{"kind":"amount","value":{"kind":"literal","value":8.0}}},
        "thickness":{"kind":"one_side","value":{"value":{"kind":"literal","value":1.0},"side":{"kind":"left"}}},
        "bend":{"radius":{"kind":"literal","value":2.0},"radius_side":"inside"}}),
    );
    let (row, deps) = project(
        &operation,
        &feature_id(2),
        &Plan::new(&d).unwrap(),
        &Sketches::new(&d),
        &Binder::new(&Value::Null),
    )
    .unwrap();
    assert_eq!(
        row["value"]["construction"]["profile"]["value"]["entities"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(deps, vec![feature_id(1)]);
}

#[test]
fn a_stored_states_own_sketch_can_feed_a_later_sheet() {
    let mut d = design();
    d["features"][0]["definition"]["operation"] = json!({"kind":"stored","value":{}});
    let operation = sheet(
        "wall",
        json!({"profile":selection(json!({"kind":"sketch","value":sketch_id(1)}))}),
    );
    d["features"][1]["definition"]["operation"]["value"] = operation.clone();
    let plan = Plan::new(&d).unwrap();
    let (_, deps) = project(
        &operation,
        &feature_id(2),
        &plan,
        &Sketches::new(&d),
        &Binder::new(&Value::Null),
    )
    .unwrap();
    assert_eq!(deps.len(), 1);
    assert_ne!(deps[0], feature_id(2));
}

#[test]
fn a_projected_curve_needs_its_own_solved_geometry() {
    let mut d = design();
    d["sketch_entities"][0]["definition"] = json!({"kind":"defined","value":{"form":{"kind":"projection"},"solved":{"kind":"line","value":{"start":{"u":0.0,"v":0.0},"end":{"u":10.0,"v":0.0}}}}});
    let operation = sheet(
        "wall",
        json!({"profile":selection(json!({"kind":"sketch","value":sketch_id(1)}))}),
    );
    assert!(project(
        &operation,
        &feature_id(2),
        &Plan::new(&d).unwrap(),
        &Sketches::new(&d),
        &Binder::new(&Value::Null)
    )
    .is_ok());
}

#[test]
fn sheet_profile_refuses_a_forward_sketch_carrier() {
    let mut d = design();
    d["containers"][0]["value"]["members"]
        .as_array_mut()
        .unwrap()
        .reverse();
    let operation = sheet(
        "wall",
        json!({"profile":selection(json!({"kind":"sketch","value":sketch_id(1)}))}),
    );
    assert!(project(
        &operation,
        &feature_id(2),
        &Plan::new(&d).unwrap(),
        &Sketches::new(&d),
        &Binder::new(&Value::Null),
    )
    .is_err());
}

#[test]
fn sheet_profile_refuses_a_projected_curve_without_solved_geometry() {
    let mut d = design();
    d["sketch_entities"][0]["definition"] =
        json!({"kind":"defined","value":{"form":{"kind":"projection"}}});
    let operation = sheet(
        "wall",
        json!({"profile":selection(json!({"kind":"sketch","value":sketch_id(1)}))}),
    );
    assert!(project(
        &operation,
        &feature_id(2),
        &Plan::new(&d).unwrap(),
        &Sketches::new(&d),
        &Binder::new(&Value::Null),
    )
    .is_err());
}

#[test]
fn sheet_geometric_profile_keeps_trimmed_boundary_and_history_dependency() {
    let d = design();
    let edges = d["sketch_entities"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entity| entity["definition"]["value"].clone())
        .collect::<Vec<_>>();
    let boundary = json!({"kind":"sketch_profile","value":{"sketch":sketch_id(1),"loops":[edges]}});
    let operation = sheet(
        "wall",
        json!({"profile":selection(json!({"kind":"native","value":{
            "codec":"test","value":{"kind":"text","value":boundary.to_string()}}}))}),
    );
    let (row, dependencies) = project(
        &operation,
        &feature_id(2),
        &Plan::new(&d).unwrap(),
        &Sketches::new(&d),
        &Binder::new(&Value::Null),
    )
    .unwrap();
    assert_eq!(row["value"]["profile"]["kind"], "sketch_regions");
    assert_eq!(
        row["value"]["profile"]["value"]["regions"][0]["kind"],
        "trimmed"
    );
    assert_eq!(dependencies, vec![feature_id(1)]);
}

/// `selection` with a label and a witness on its first pick, and `field` beside them.
fn annotated(mut selection: Value, field: Option<&str>) -> Value {
    let pick = &mut selection["picks"]["value"][0];
    pick["native"] = json!({"codec":"f3d","value":{"kind":"text","value":"source name"}});
    pick["witness"] = json!({"point":{"x":1.0,"y":2.0,"z":0.0},"curves":[]});
    if let Some(field) = field {
        pick[field] = json!({});
    }
    selection
}

#[test]
fn labeled_sheet_profiles_keep_their_target_and_qualifiers_still_refuse() {
    let wall = |profile: Value| {
        run(sheet(
            "wall",
            json!({"profile":profile,"thickness":{"kind":"literal","value":1.25},"side":"against"}),
        ))
    };
    let contour = |profile: Value| {
        run(sheet(
            "contour_flange",
            json!({"profile":profile,
            "extent":{"kind":"between","start":{"kind":"at_origin"},"end":{"kind":"amount","value":{"kind":"literal","value":12.0}}},
            "thickness":{"kind":"one_side","value":{"value":{"kind":"literal","value":2.0},"side":{"kind":"right"}}},
            "bend":{"radius":{"kind":"literal","value":3.0},"radius_side":"inside"},"vertex_bends":[]}),
        ))
    };
    let whole = selection(json!({"kind":"sketch","value":sketch_id(1)}));
    let curve = selection(json!({"kind":"sketch_entity","value":"test:design:sketch-entity#11"}));
    assert_eq!(
        wall(annotated(whole.clone(), None)).unwrap(),
        wall(whole.clone()).unwrap()
    );
    assert_eq!(
        contour(annotated(curve.clone(), None)).unwrap(),
        contour(curve.clone()).unwrap()
    );
    for field in ["context", "domain", "resolved", "resolution", "other"] {
        assert_eq!(
            wall(annotated(whole.clone(), Some(field))).unwrap_err(),
            "its profile picks are not boundaries of one sketch",
            "{field}"
        );
        assert_eq!(
            contour(annotated(curve.clone(), Some(field))).unwrap_err(),
            "its contour profile is not an ordered sketch-entity chain",
            "{field}"
        );
    }
}

#[test]
fn labeled_flange_edges_keep_their_identity_and_qualifiers_still_refuse() {
    let d = design();
    let mut plan = Plan::new(&d).unwrap();
    plan.input_topologies
        .push(json!({"id":"before","input_of":feature_id(2),"edges":["e"]}));
    let read = |edges: Value| {
        project(
            &sheet(
                "flange",
                json!({"edges":edges,"bend":{"radius_side":"inside"}}),
            ),
            &feature_id(2),
            &plan,
            &Sketches::new(&d),
            &Binder::new(&Value::Null),
        )
    };
    let edge = selection(json!({"kind":"edge","value":"e"}));
    assert_eq!(
        read(annotated(edge.clone(), None)).unwrap(),
        read(edge.clone()).unwrap()
    );
    for field in ["context", "domain", "resolution", "other"] {
        assert_eq!(
            read(annotated(edge.clone(), Some(field))).unwrap_err(),
            "its flange does not select whole named input edges",
            "{field}"
        );
    }
    // A label cannot stand in for membership in the feature's own input state.
    let other = selection(json!({"kind":"edge","value":"later"}));
    assert_eq!(
        read(annotated(other, None)).unwrap_err(),
        "its selected flange edge does not belong to its input body"
    );
}

fn onshape_plate(thickness: f64) -> Value {
    let (mut sketch, mut entities) = square_sketch(1, 1);
    sketch["id"] = json!("onshape:model:sketch#s");
    sketch["owner"] = json!("onshape:model:feature#sketch");
    for entity in &mut entities {
        entity["sketch"] = json!("onshape:model:sketch#s");
    }
    json!({"scopes":[{"definition":"part","roots":["root"]}],
        "containers":[{"kind":"ordered","value":{"id":"root","kind":"timeline","members":[
            {"kind":"feature","value":"onshape:model:feature#sketch"},
            {"kind":"feature","value":"onshape:model:feature#wall"}]}}],
        "features":[
            {"id":"onshape:model:feature#sketch","definition":{"operation":{"kind":"sketch","value":"onshape:model:sketch#s"}}},
            {"id":"onshape:model:feature#wall","definition":{"operation":{"kind":"sheet_metal","value":sheet("flat_pattern",json!({}))}}}],
        "sheet_metal_rules":[{"id":"r","thickness":{"kind":"literal","value":thickness},
            "bend":{"radius":{"kind":"literal","value":1.0},"radius_side":"inside",
                "relief":{"shape":{"kind":"obround"}}},
            "allowance":{"kind":"k_factor","value":{"kind":"literal","value":0.4}}}],
        "sketches":[sketch],"sketch_entities":entities})
}

fn onshape_wall(d: &Value) -> Result<(Value, Vec<String>), String> {
    let wall = sheet(
        "wall",
        json!({"profile":selection(json!({"kind":"sketch","value":"onshape:model:sketch#s"})),
            "thickness":{"kind":"literal","value":2.0},"side":"along","rule":"r"}),
    );
    project(
        &wall,
        "onshape:model:feature#wall",
        &Plan::new(d).unwrap(),
        &Sketches::new(d),
        &Binder::new(&Value::Null),
    )
}

#[test]
fn an_onshape_wall_keeps_its_rule_and_names_the_relief_shape() {
    let (row, _) = onshape_wall(&onshape_plate(2.0)).unwrap();
    assert_eq!(row["value"]["bend_radius"], 1.0);
    assert_eq!(row["value"]["neutral_factor"], 0.4);
    assert_eq!(row["value"]["unread_bend_relief"], "obround");
}

#[test]
fn an_onshape_relief_with_a_size_is_not_dropped() {
    let mut d = onshape_plate(2.0);
    d["sheet_metal_rules"][0]["bend"]["relief"]["width"] = json!({"kind":"literal","value":3.0});
    assert!(onshape_wall(&d).unwrap_err().contains("bend relief"));
}

fn input_edge(id: &str, y: f64) -> Value {
    json!({"edge":id,"curve_kind":"line",
        "start":{"x":10.0,"y":y,"z":2.0},"end":{"x":0.0,"y":y,"z":2.0},
        "interior":{"x":5.0,"y":y,"z":2.0},"tangent":{"x":-1.0,"y":0.0,"z":0.0}})
}

#[test]
fn an_onshape_edge_pick_is_the_input_edge_its_witness_lies_on() {
    let state = json!({"edge_geometry":[input_edge("near", 0.0), input_edge("far", 10.0)]});
    let members = [json!("near"), json!("far")];
    let sample = input_edge("far", 10.0);
    let pick = json!({"target":{"kind":"native","value":{}},"witness":{
        "point":sample["interior"],"direction":sample["tangent"],
        "endpoints":[sample["end"], sample["start"]],"curves":[]}});
    assert_eq!(
        super::super::ops::witnessed_edge(&pick, &state, &members),
        Ok("far")
    );
    let twice = json!({"edge_geometry":[input_edge("near", 10.0), sample]});
    assert!(super::super::ops::witnessed_edge(&pick, &twice, &members).is_err());
    assert!(super::super::ops::witnessed_edge(&json!({}), &state, &members).is_err());
}

#[test]
fn only_the_sheet_replay_diagnostic_refuses_no_step() {
    let replay = super::super::replay_only_diagnostic;
    assert!(replay(
        "sheet-metal stored geometry replay is unresolved; design controls are projected separately; kept the final STEP geometry; subject: Wall"
    ));
    assert!(!replay(
        "loft: stored geometry replay is unresolved; design sections are projected separately; subject: Loft"
    ));
}

/// A wall as the FreeCAD reader states it.
fn freecad_wall(edit: impl FnOnce(&mut Value)) -> Result<Value, String> {
    let literal = |value: f64| json!({"kind":"literal","value":value});
    let mut value = sheet(
        "flange",
        json!({"edges":{"at":{"kind":"input"},"picks":{"kind":"named","value":[{
            "target":{"kind":"native","value":{}},
            "resolved":[{"kind":"edge","value":"test:geometry:edge#e"}]}]}},
        "height":{"kind":"distance","value":literal(20.0)},
        "angle":literal(1.5),"width":{"kind":"full"},
        "bend":{"radius":literal(1.0),"radius_side":"inside","relief":{
            "shape":{"kind":"native","value":"fcstd:Rectangle"},
            "width":literal(0.8),"depth":literal(1.0)}},
        "height_datum":"inner_sharp","position":"at_edge"}),
    );
    value["native_options"] = json!({"fcstd:kfactor":{"kind":"real","value":literal(0.44)}});
    edit(&mut value);
    // Exercise the pinned wire type as well as the projection.
    let _: cadmpeg_ir::design::ops::sheet_metal::SheetMetal =
        serde_json::from_value(value.clone()).unwrap();
    let d = design();
    let mut plan = Plan::new(&d).unwrap();
    plan.input_topologies
        .push(json!({"id":"before","input_of":feature_id(2),"edges":["test:geometry:edge#e"]}));
    project(
        &value,
        &feature_id(2),
        &plan,
        &Sketches::new(&d),
        &Binder::new(&Value::Null),
    )
    .map(|(row, _)| row["value"].clone())
}

#[test]
fn freecad_walls_keep_their_position_gaps_relief_and_k_factor() {
    let row = freecad_wall(|_| {}).unwrap();
    assert_eq!(row["height_datum"], "inner_faces");
    assert_eq!(row["bend_position"], "at_edge");
    assert_eq!(row["width"]["kind"], "full_edge");
    assert_eq!(
        row["relief"],
        json!({"shape":"rectangle","width":0.8,"depth":1.0})
    );
    assert_eq!(row["neutral_factor"], 0.44);
    assert_eq!(row["read_sheet_options"], json!(["fcstd:kfactor"]));
    assert!(row.get("thickness").is_none() && row.get("miter_gap").is_none());

    let row = freecad_wall(|wall| {
        wall["kind"]["value"]["width"] = json!({"kind":"from_ends","value":{
            "first":{"kind":"literal","value":30.0},"second":{"kind":"literal","value":20.0}}});
        wall["native_options"]["fcstd:AutoMiter"] =
            json!({"kind":"bool","value":{"kind":"literal","value":true}});
        wall["native_options"]["fcstd:minGap"] =
            json!({"kind":"length","value":{"kind":"literal","value":0.5}});
    })
    .unwrap();
    assert_eq!(
        row["width"],
        json!({"kind":"from_ends","start":30.0,"end":20.0})
    );
    assert_eq!(row["miter_gap"], 0.5);
}

#[test]
fn unknown_reliefs_and_one_sided_gaps_are_refused_by_name() {
    assert!(freecad_wall(|wall| {
        wall["kind"]["value"]["bend"]["relief"]["shape"] =
            json!({"kind":"native","value":"fcstd:Scratch"});
    })
    .unwrap_err()
    .contains("bend relief shape"));
    assert!(freecad_wall(|wall| {
        wall["kind"]["value"]["width"] = json!({"kind":"from_ends","value":{
            "first":{"kind":"literal","value":30.0}}});
    })
    .unwrap_err()
    .contains("no distance from an end"));
}

const BREAK: &str = "onshape:model:feature#break";

fn named_edge(id: &str) -> Value {
    json!({"codec":"onshape","value":{"kind":"text","value":id}})
}

/// A 2 mm sheet, then a corner break. The input state holds the 2 mm edge at the sheet's corner,
/// stored as `C`, a 10 mm edge along the sheet, `L`, and a face, `F`.
fn corner_break(picks: &[&str], shape: &str, change: impl FnOnce(&mut Value)) -> Projection {
    let mut d = onshape_plate(2.0);
    d["features"][1]["definition"]["operation"]["value"] = sheet(
        "wall",
        json!({"profile":selection(json!({"kind":"sketch","value":"onshape:model:sketch#s"})),
            "side":"along","rule":"r"}),
    );
    let corners: Vec<_> = picks
        .iter()
        .map(|id| json!({"target":{"kind":"native","value":{}},"native":named_edge(id)}))
        .collect();
    let operation = sheet(
        "break_corner",
        json!({"corners":{"at":{"kind":"input"},"picks":{"kind":"named","value":corners}},
            "size":{"kind":"literal","value":3.0},"shape":{"kind":shape}}),
    );
    let _: cadmpeg_ir::design::ops::sheet_metal::SheetMetal =
        serde_json::from_value(operation.clone()).unwrap();
    d["containers"][0]["value"]["members"]
        .as_array_mut()
        .unwrap()
        .push(json!({"kind":"feature","value":BREAK}));
    d["features"].as_array_mut().unwrap().push(
        json!({"id":BREAK,"definition":{"operation":{"kind":"sheet_metal","value":operation}}}),
    );
    let long = input_edge("long", 0.0);
    let state = json!({"id":"before","input_of":BREAK,"edges":["corner","long"],
        "edge_geometry":[{"edge":"corner","curve_kind":"line",
            "start":{"x":0.0,"y":0.0,"z":0.0},"end":{"x":0.0,"y":0.0,"z":2.0},
            "interior":{"x":0.0,"y":0.0,"z":1.0},"tangent":{"x":0.0,"y":0.0,"z":1.0}}, long],
        "entity_names":[
            {"entity":{"kind":"edge","value":"corner"},"native":named_edge("C")},
            {"entity":{"kind":"edge","value":"long"},"native":named_edge("L")},
            {"entity":{"kind":"face","value":"top"},"native":named_edge("F")}]});
    let mut input = json!({"operation":operation,"state":state});
    change(&mut input);
    let mut plan = Plan::new(&d).unwrap();
    // The state pass hands the row on with its lists in the shared store.
    let mut state = input["state"].clone();
    plan.parts.share(&mut state);
    assert!(state["edge_geometry"].as_array().is_none_or(Vec::is_empty));
    plan.input_topologies.push(state);
    project(
        &input["operation"],
        BREAK,
        &plan,
        &Sketches::new(&d),
        &Binder::new(&d),
    )
}

type Projection = Result<(Value, Vec<String>), String>;

#[test]
fn a_corner_break_is_a_blend_of_the_edge_across_the_sheet() {
    let edges = json!({"kind":"historical","value":{
        "state":"before","edges":["corner"],"native":"design input edges"}});
    let (round, _) = corner_break(&["C"], "round", |_| {}).unwrap();
    assert_eq!(
        round,
        json!({"kind":"fillet","value":{"groups":[
            {"edges":edges,"radius":{"kind":"constant","radius":3.0}}]}})
    );
    let (chamfer, _) = corner_break(&["C"], "chamfer", |_| {}).unwrap();
    assert_eq!(
        chamfer,
        json!({"kind":"chamfer","value":{"flip_direction":false,"groups":[
            {"edges":edges,"spec":{"kind":"distance","distance":3.0}}]}})
    );
}

#[test]
fn a_corner_break_that_names_no_single_corner_says_why() {
    for (pick, reason) in [
        ("L", "doesn't run straight across the sheet's thickness"),
        ("F", "is a face"),
        ("X", "names nothing"),
    ] {
        let why = corner_break(&[pick], "round", |_| {}).unwrap_err();
        assert!(why.contains(reason), "{pick}: {why}");
    }
    // One pick that names no corner stops the whole step: none is left out silently.
    assert!(corner_break(&["C", "L"], "round", |_| {}).is_err());
    let twice = corner_break(&["C"], "round", |input| {
        input["state"]["entity_names"][1]["native"] = named_edge("C");
    });
    assert!(twice.unwrap_err().contains("more than one entity"));
    let other = corner_break(&["C"], "round", |input| {
        input["state"]["input_of"] = json!("onshape:model:feature#wall");
    });
    assert!(other.unwrap_err().contains("no stored model before it"));
}

#[test]
fn a_corner_break_takes_the_edge_its_pick_states_beside_the_name() {
    let stated = |resolved: Value| {
        corner_break(&["C"], "round", |input| {
            input["operation"]["kind"]["value"]["corners"]["picks"]["value"][0]["resolved"] =
                resolved;
        })
    };
    let (row, _) = stated(json!([{"kind":"edge","value":"corner"}])).unwrap();
    assert_eq!(
        row["value"]["groups"][0]["edges"]["value"]["edges"],
        json!(["corner"])
    );
    // The name and the entity beside it must be the same edge of the model before it.
    let other = stated(json!([{"kind":"edge","value":"long"}])).unwrap_err();
    assert!(other.contains("disagree"), "{other}");
    let several = stated(json!([{"kind":"edge","value":"corner"},{"kind":"edge","value":"long"}]));
    assert!(several.unwrap_err().contains("no single entity"));
    let unnamed = |edge: &str| {
        corner_break(&["C"], "round", |input| {
            input["state"]["entity_names"] = json!([]);
            input["operation"]["kind"]["value"]["corners"]["picks"]["value"][0]["resolved"] =
                json!([{"kind":"edge","value":edge}]);
        })
    };
    assert!(unnamed("corner").is_ok());
    assert!(unnamed("gone").unwrap_err().contains("not an edge"));
}

#[test]
fn a_corner_break_without_a_known_shape_or_size_is_not_guessed() {
    let native = corner_break(&["C"], "round", |input| {
        input["operation"]["kind"]["value"]["shape"] = json!({"kind":"native","value":"conic"});
    });
    assert!(native
        .unwrap_err()
        .contains("neither a round nor a chamfer"));
    let unsized_break = corner_break(&["C"], "round", |input| {
        input["operation"]["kind"]["value"]
            .as_object_mut()
            .unwrap()
            .remove("size");
    });
    assert!(unsized_break.unwrap_err().contains("states no size"));
    let option = corner_break(&["C"], "round", |input| {
        input["operation"]["native_options"] = json!({"onshape:other":
            {"kind":"bool","value":{"kind":"literal","value":true}}});
    });
    assert!(option.unwrap_err().contains("onshape:other"));
}

#[test]
fn a_whole_onshape_flange_spans_its_edge() {
    let d = onshape_plate(2.0);
    let mut plan = Plan::new(&d).unwrap();
    let edge = input_edge("far", 10.0);
    plan.input_topologies.push(
        json!({"id":"before","input_of":"onshape:model:feature#wall",
            "edges":["far"],"edge_geometry":[edge]}),
    );
    let flange = sheet(
        "flange",
        json!({"edges":{"at":{"kind":"input"},"picks":{"kind":"named","value":[{
            "target":{"kind":"native","value":{}},"native":named_edge("E"),
            "witness":{"point":edge["interior"],"direction":edge["tangent"],
                "endpoints":[edge["start"],edge["end"]],"curves":[]}}]}},
            "bend":{"radius":{"kind":"literal","value":1.0},"radius_side":"inside"}}),
    );
    let (row, _) = project(
        &flange,
        "onshape:model:feature#wall",
        &plan,
        &Sketches::new(&d),
        &Binder::new(&d),
    )
    .unwrap();
    assert_eq!(row["value"]["width"], json!({"kind":"full_edge"}));
    assert_eq!(row["value"]["edges"]["value"]["edges"], json!(["far"]));
}

#[test]
fn a_flange_with_no_stated_edge_is_left_to_the_mapper() {
    let edges = json!({"at":{"kind":"input"},"picks":{"kind":"unread"}});
    let value = sheet(
        "flange",
        json!({"edges":edges,"height":{"kind":"distance","value":{"kind":"literal","value":5.0}},
        "angle":{"kind":"literal","value":1.0},"height_datum":"inner_sharp",
        "bend":{"radius":{"kind":"literal","value":1.0},"radius_side":"inside"}}),
    );
    let (row, _) = run(value.clone()).unwrap();
    assert_eq!(row["value"]["edges"], json!({"kind":"unread"}));
    assert_eq!(row["value"]["height_datum"], "inner_faces");
    assert!(row["value"].get("width").is_none());
    assert!(row["value"].get("bend_position").is_none());
    // A native remainder is a selection Dutchman did not read in full.
    let mut native = value;
    native["kind"]["value"]["edges"]["native"] = json!("synthetic");
    assert!(run(native).unwrap_err().contains("complete named"));
}

/// A design whose sketch is an open L of two lines, listed with the second line first.
fn open_design() -> Value {
    let mut d = design();
    let line = |id: u32, a: [f64; 2], b: [f64; 2]| {
        json!({"id":format!("test:design:sketch-entity#{id}"),"sketch":sketch_id(1),
            "construction":false,"definition":{"kind":"free","value":{"kind":"line",
                "value":{"start":{"u":a[0],"v":a[1]},"end":{"u":b[0],"v":b[1]}}}}})
    };
    d["sketch_entities"] = json!([
        line(12, [20.0, 0.0], [20.0, 15.0]),
        line(11, [0.0, 0.0], [20.0, 0.0]),
    ]);
    d
}

fn contour(extent: Value) -> Value {
    sheet(
        "contour_flange",
        json!({"profile":selection(json!({"kind":"sketch","value":sketch_id(1)})),
            "extent":extent,
            "thickness":{"kind":"one_side","value":{"value":{"kind":"literal","value":2.0},"side":{"kind":"left"}}},
            "bend":{"radius":{"kind":"literal","value":3.0},"radius_side":"inside"},"vertex_bends":[]}),
    )
}

fn run_in(d: &Value, value: &Value) -> Result<(Value, Vec<String>), String> {
    project(
        value,
        &feature_id(2),
        &Plan::new(d).unwrap(),
        &Sketches::new(d),
        &Binder::new(&Value::Null),
    )
}

#[test]
fn a_whole_sketch_contour_lists_its_curves_along_the_chain() {
    let value = contour(json!({"kind":"between","start":{"kind":"at_origin"},
        "end":{"kind":"amount","value":{"kind":"literal","value":12.0}}}));
    let (row, dependencies) = run_in(&open_design(), &value).unwrap();
    let construction = &row["value"]["construction"];
    assert_eq!(
        construction["profile"]["value"]["entities"],
        json!([
            "test:design:sketch-entity#11",
            "test:design:sketch-entity#12"
        ])
    );
    assert_eq!(construction["side"], "left");
    assert_eq!(dependencies, vec![feature_id(1)]);
    assert!(row["value"].get("assumptions").is_none());
    // The square is closed, so it is no contour profile.
    assert!(run_in(&design(), &value)
        .unwrap_err()
        .contains("closed profile"));
}

/// A native option that holds a real number.
fn real(value: f64) -> Value {
    json!({"kind":"real","value":{"kind":"literal","value":value}})
}

#[test]
fn a_contour_neutral_factor_becomes_the_rule_factor_and_a_bad_one_is_reported() {
    let mut value = contour(json!({"kind":"symmetric","measure":"total",
        "amount":{"kind":"literal","value":12.0}}));
    value["native_options"] = json!({"test:neutral_factor":real(0.3)});
    let row = run_in(&open_design(), &value).unwrap().0;
    assert_eq!(row["value"]["construction"]["extent"]["kind"], "symmetric");
    assert_eq!(row["value"]["construction"]["neutral_factor"], 0.3);
    assert!(row["value"].get("assumptions").is_none());
    assert!(row["value"].get("unread_sheet_options").is_none());

    value["native_options"] = json!({"test:neutral_factor":real(1.5)});
    let row = run_in(&open_design(), &value).unwrap().0;
    assert_eq!(row["value"]["assumptions"], json!([FACTOR_DROPPED]));
    assert_eq!(row["value"]["unread_sheet_options"], true);
}

#[test]
fn a_contour_width_that_differs_to_each_side_is_reported() {
    let amount = |length: f64| json!({"kind":"amount","value":{"kind":"literal","value":length}});
    let value = contour(json!({"kind":"between","start":amount(3.0),"end":amount(8.0)}));
    let row = run_in(&open_design(), &value).unwrap().0;
    assert_eq!(row["value"]["assumptions"], json!([TWO_SIDED_WIDTH]));
}

#[test]
fn a_contour_keeps_the_stated_side_of_its_first_listed_curve() {
    let value = |side: &str| {
        let mut value = contour(json!({"kind":"symmetric","measure":"total",
            "amount":{"kind":"literal","value":12.0}}));
        value["kind"]["value"]["thickness"]["value"]["side"] = json!({"kind":side});
        value
    };
    // The first listed line drawn the other way turns the chain around with it, so the
    // stated side stays relative to that line.
    for backwards in [false, true] {
        let mut d = open_design();
        if backwards {
            let line = &mut d["sketch_entities"][0]["definition"]["value"]["value"];
            let start = line["start"].take();
            line["start"] = line["end"].take();
            line["end"] = start;
        }
        let mut ids: Vec<Value> = d["sketch_entities"]
            .as_array()
            .unwrap()
            .iter()
            .map(|entity| entity["id"].clone())
            .collect();
        // The sketch lists the upright line first; the chain otherwise starts at the other.
        if !backwards {
            ids.reverse();
        }
        for side in ["left", "right"] {
            let construction = &run_in(&d, &value(side)).unwrap().0["value"]["construction"];
            assert_eq!(construction["side"], side);
            assert_eq!(
                construction["profile"]["value"]["entities"],
                json!(ids),
                "{backwards}"
            );
        }
    }
}

#[test]
fn a_contour_whose_side_is_only_a_code_is_refused() {
    let mut d = open_design();
    table_rule(&mut d);
    let mut value = contour(json!({"kind":"symmetric","measure":"total",
        "amount":{"kind":"literal","value":12.0}}));
    value["native_options"] = json!({"solidedge:thickness_side":real(2.0)});
    value["kind"]["value"]
        .as_object_mut()
        .unwrap()
        .remove("thickness");
    let why = run_in(&d, &value).unwrap_err();
    assert!(why.contains("which side"), "{why}");
}

/// A contour flange along the whole of one stored edge.
fn attached_contour() -> Value {
    let mut value = contour(Value::Null);
    let edges = stored_edge_flange()["kind"]["value"]["edges"].clone();
    let fields = value["kind"]["value"].as_object_mut().unwrap();
    fields.remove("extent");
    fields.insert("edges".into(), edges);
    fields.insert("width".into(), json!({"kind":"full"}));
    fields.insert("rule".into(), json!("test:design:sheet-metal-rule#1"));
    // Not the radius of the rule: the feature's own one counts.
    fields["bend"] = json!({"radius":{"kind":"literal","value":4.0},"radius_side":"inside",
        "relief":{"width":{"kind":"literal","value":1.0}}});
    value["native_options"] = json!({"solidedge:neutral_factor":real(0.33)});
    value
}

#[test]
fn a_contour_attached_to_an_edge_keeps_its_edge_and_its_own_bend() {
    let mut d = open_design();
    table_rule(&mut d);
    let row = run_in(&d, &attached_contour()).unwrap().0;
    assert_eq!(row["kind"], "sheet_metal_contour_flange");
    let construction = &row["value"]["construction"];
    assert_eq!(construction["edges"]["kind"], "stored_edges");
    assert_eq!(construction["edges"]["value"][0]["end"]["x"], 10.0);
    assert_eq!(construction["inside_radius"], 4.0);
    assert!(construction.get("extent").is_none());
    assert_eq!(
        row["value"]["assumptions"],
        json!([RELIEF_DROPPED, ATTACHED_FACTOR_DROPPED])
    );
}

#[test]
fn an_attached_contour_with_an_unknown_width_side_or_thickness_is_refused() {
    let mut d = open_design();
    table_rule(&mut d);
    for (field, change, reason) in [
        ("width", Value::Null, "how far it runs"),
        (
            "width",
            json!({"kind":"centered"}),
            "only part of its edges",
        ),
        ("thickness", Value::Null, "thickness is missing"),
        (
            "thickness",
            json!({"kind":"one_side","value":{"value":{"kind":"literal","value":2.0}}}),
            "thickness side",
        ),
        (
            "thickness",
            json!({"kind":"one_side","value":{"value":{"kind":"literal","value":5.0},
                "side":{"kind":"right"}}}),
            "thickness conflicts",
        ),
        (
            "extent",
            json!({"kind":"symmetric","measure":"total","amount":{"kind":"literal","value":12.0}}),
            "both attached edges and an extent",
        ),
    ] {
        let mut value = attached_contour();
        value["kind"]["value"][field] = change;
        let why = run_in(&d, &value).unwrap_err();
        assert!(why.contains(reason), "{field}: {why}");
    }
}

/// A rule as a document variable table states it: no side for the radius, and a relief.
fn table_rule(d: &mut Value) {
    d["sheet_metal_rules"] = json!([{
        "id":"test:design:sheet-metal-rule#1", "scope":"part",
        "thickness":{"kind":"literal","value":2.0},
        "bend":{"radius":{"kind":"literal","value":3.0},
            "relief":{"width":{"kind":"literal","value":1.0},"depth":{"kind":"literal","value":1.0}}},
        "allowance":{"kind":"k_factor","value":{"kind":"literal","value":0.4}},
        "native_options":{},"source_settings":{}
    }]);
}

#[test]
fn a_wall_keeps_its_thickness_when_the_rule_states_a_relief_and_no_radius_side() {
    let mut d = design();
    table_rule(&mut d);
    let value = sheet(
        "wall",
        json!({"profile":selection(json!({"kind":"sketch","value":sketch_id(1)})),
        "thickness":{"kind":"literal","value":2.0},"side":"along",
        "rule":"test:design:sheet-metal-rule#1"}),
    );
    let row = run_in(&d, &value).unwrap().0;
    assert_eq!(row["value"]["thickness"], 2.0);
    assert_eq!(row["value"]["bend_radius"], 3.0);
    assert_eq!(row["value"]["neutral_factor"], 0.4);
    assert_eq!(
        row["value"]["assumptions"],
        json!([RADIUS_ASSUMED, RULE_RELIEF_DROPPED])
    );
    d["sheet_metal_rules"][0]["bend"]["radius_side"] = json!("outside");
    assert!(run_in(&d, &value).unwrap_err().contains("radius side"));
}

fn stored_edge_flange() -> Value {
    let point = |x: f64| json!({"x":x,"y":0.0,"z":2.0});
    sheet(
        "flange",
        json!({"edges":{"at":{"kind":"input"},"picks":{"kind":"named","value":[{
            "target":{"kind":"native","value":{}},
            "witness":{"direction":{"x":1.0,"y":0.0,"z":0.0},
                "endpoints":[point(0.0),point(10.0)],"curves":[]}}]}},
        "height":{"kind":"distance","value":{"kind":"literal","value":15.0}},
        "angle":{"kind":"literal","value":1.0},"width":{"kind":"full"},
        "bend":{"radius_side":"inside",
            "relief":{"width":{"kind":"literal","value":1.0}}},
        "height_datum":"inner_sharp","position":"material_inside",
        "rule":"test:design:sheet-metal-rule#1"}),
    )
}

#[test]
fn a_flange_keeps_the_stored_ends_of_its_edge_without_an_input_state() {
    let mut d = design();
    table_rule(&mut d);
    let row = run_in(&d, &stored_edge_flange()).unwrap().0;
    assert_eq!(row["value"]["edges"]["kind"], "stored_edges");
    assert_eq!(row["value"]["edges"]["value"][0]["end"]["x"], 10.0);
    assert_eq!(row["value"]["bend_radius"], 3.0);
    assert_eq!(row["value"]["height_datum"], "inner_faces");
    assert_eq!(
        row["value"]["assumptions"],
        json!([RELIEF_DROPPED, RADIUS_ASSUMED, RULE_RELIEF_DROPPED])
    );
}

#[test]
fn a_flange_whose_stored_edge_or_relief_is_not_complete_is_refused() {
    let mut d = design();
    table_rule(&mut d);
    let witness = "/kind/value/edges/picks/value/0/witness";
    for (path, change, reason) in [
        (
            format!("{witness}/endpoints"),
            Value::Null,
            "without both end points",
        ),
        (
            format!("{witness}/curves"),
            json!([{"kind":"circle","value":{}}]),
            "without both end points",
        ),
        (
            "/kind/value/width".to_owned(),
            json!({"kind":"centered"}),
            "only part of its edge",
        ),
    ] {
        let mut value = stored_edge_flange();
        *value.pointer_mut(&path).unwrap() = change;
        let why = run_in(&d, &value).unwrap_err();
        assert!(why.contains(reason), "{path}: {why}");
    }
}

#[test]
fn a_flange_set_back_from_its_ends_names_the_end_its_first_setback_is_measured_from() {
    let mut d = design();
    table_rule(&mut d);
    let mut value = stored_edge_flange();
    let fields = value["kind"]["value"].as_object_mut().unwrap();
    fields.insert(
        "width".into(),
        json!({"kind":"from_ends","value":{"first":{"kind":"literal","value":2.0},
            "second":{"kind":"literal","value":3.0}}}),
    );
    fields.insert("bend".into(), json!({"radius_side":"inside"}));
    let row = run_in(&d, &value).unwrap().0;
    assert_eq!(
        row["value"]["width"],
        json!({"kind":"from_ends","start":2.0,"end":3.0,
            "first_end":{"x":0.0,"y":0.0,"z":2.0}})
    );
    assert_eq!(
        row["value"]["assumptions"],
        json!([RADIUS_ASSUMED, PARTIAL_RELIEF])
    );
}

/// The options of a sheet-metal start or flange as cadmpeg keeps them.
fn onshape_options(rows: &[(&str, Value)]) -> Value {
    let rows = rows.iter().map(|(name, value)| {
        let kind = if value.is_boolean() { "bool" } else { "text" };
        (
            format!("onshape:{name}"),
            json!({"kind":kind,"value":{"kind":"literal","value":value}}),
        )
    });
    Value::Object(rows.collect())
}

/// Flanges on two edges of a sheet 2 mm thick with 1 mm bends and K-factor 0.4, whose start
/// keeps `start` and whose flange keeps `flange`.
fn onshape_corner(start: &[(&str, Value)], flange: &[(&str, Value)]) -> Value {
    let mut d = onshape_plate(2.0);
    let mut wall = sheet("wall", json!({"rule":"r"}));
    wall["native_options"] = onshape_options(start);
    d["features"][1]["definition"]["operation"]["value"] = wall;
    let mut plan = Plan::new(&d).unwrap();
    let edges = [input_edge("near", 0.0), input_edge("far", 10.0)];
    plan.input_topologies.push(
        json!({"id":"before","input_of":"onshape:model:feature#wall",
            "edges":["near","far"],"edge_geometry":edges}),
    );
    let picks: Vec<_> = edges
        .iter()
        .map(|edge| {
            json!({"target":{"kind":"native","value":{}},"native":named_edge("E"),
                "witness":{"point":edge["interior"],"direction":edge["tangent"],
                    "endpoints":[edge["start"],edge["end"]],"curves":[]}})
        })
        .collect();
    let mut value = sheet(
        "flange",
        json!({"rule":"r","edges":{"at":{"kind":"input"},"picks":{"kind":"named","value":picks}},
            "bend":{"radius":{"kind":"literal","value":1.0},"radius_side":"inside"}}),
    );
    value["native_options"] = onshape_options(flange);
    let sketches = Sketches::new(&d);
    let binder = Binder::new(&d);
    let (row, _) = project(
        &value,
        "onshape:model:feature#wall",
        &plan,
        &sketches,
        &binder,
    )
    .unwrap();
    row["value"].clone()
}

#[test]
fn walls_that_meet_keep_the_onshape_gap_and_the_relief_that_reaches_the_sheet() {
    let miter = [
        ("autoMiter", json!(true)),
        ("holdAdjacentEdges", json!(false)),
    ];
    // Half the flat bend is 0.7854 * (1 + 0.4 * 2) = 1.4137 mm, so a circle reaches the corner of
    // the sheet from a radius of 1.9993 mm on.
    let round = |size: &str| {
        vec![
            ("minimalClearance", json!("0.3 mm * 2")),
            ("defaultCornerStyle", json!("SIZED_ROUND")),
            ("defaultRoundReliefDiameter", json!(size)),
        ]
    };
    let square = |size: &str| {
        vec![
            ("minimalClearance", json!("0.6 mm")),
            ("defaultCornerStyle", json!("SIZED_RECTANGLE")),
            ("defaultSquareReliefWidth", json!(size)),
        ]
    };
    let simple = vec![
        ("minimalClearance", json!("0.6 mm")),
        ("defaultCornerStyle", json!("SIMPLE")),
    ];
    for (start, relief) in [
        (simple.clone(), Value::Null),
        (round("3.9 mm"), Value::Null),
        (round("4.1 mm"), json!({"shape":"round","size":4.1})),
        (square("3 mm"), json!({"shape":"rectangular","size":3.0})),
    ] {
        let row = onshape_corner(&start, &miter);
        assert!(row.get("corner_refusal").is_none(), "{row}");
        assert_eq!(row["corner"]["gap"], 0.6);
        assert_eq!(row["corner"]["relief"], relief);
    }
    let mut spaced = simple.clone();
    spaced.push(("clearance", json!("1 mm")));
    for (start, flange, reason) in [
        (square("2.5 mm"), miter.to_vec(), "too small to reach"),
        (round("#hole"), miter.to_vec(), "plain positive length"),
        (
            simple.get(1..).unwrap().to_vec(),
            miter.to_vec(),
            "minimal gap",
        ),
        (
            simple.get(..1).unwrap().to_vec(),
            miter.to_vec(),
            "relief style",
        ),
        (spaced, miter.to_vec(), "extra clearance"),
        (
            simple.clone(),
            vec![("autoMiter", json!(true))],
            "automatic miter",
        ),
        (
            simple,
            vec![
                ("autoMiter", json!(false)),
                ("holdAdjacentEdges", json!(false)),
            ],
            "automatic miter",
        ),
    ] {
        let row = onshape_corner(&start, &flange);
        assert!(row.get("corner").is_none(), "{row}");
        let why = row["corner_refusal"].as_str().unwrap();
        assert!(why.contains(reason), "{reason}: {why}");
    }
}

#[test]
fn an_onshape_flange_over_part_of_its_edge_says_why_it_stops() {
    let d = onshape_plate(2.0);
    let mut plan = Plan::new(&d).unwrap();
    let edge = input_edge("far", 10.0);
    plan.input_topologies.push(
        json!({"id":"before","input_of":"onshape:model:feature#wall",
            "edges":["far"],"edge_geometry":[edge]}),
    );
    let run = |first: f64, second: f64| {
        let flange = sheet(
            "flange",
            json!({"edges":{"at":{"kind":"input"},"picks":{"kind":"named","value":[{
                "target":{"kind":"native","value":{}},"native":named_edge("E"),
                "witness":{"point":edge["interior"],"direction":edge["tangent"],
                    "endpoints":[edge["start"],edge["end"]],"curves":[]}}]}},
                "width":{"kind":"from_ends","value":{"first":{"kind":"literal","value":first},
                    "second":{"kind":"literal","value":second}}},
                "bend":{"radius":{"kind":"literal","value":1.0},"radius_side":"inside"}}),
        );
        project(
            &flange,
            "onshape:model:feature#wall",
            &plan,
            &Sketches::new(&d),
            &Binder::new(&d),
        )
    };
    for (first, second) in [(2.0, 3.0), (0.0, 3.0), (2.0, 0.0)] {
        assert_eq!(run(first, second).unwrap_err(), ONSHAPE_PARTIAL);
    }
    let (row, _) = run(0.0, 0.0).unwrap();
    assert_eq!(row["value"]["width"], json!({"kind":"full_edge"}));
}
