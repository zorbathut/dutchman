use super::*;

fn selection(target: impl Into<Value>) -> Value {
    let target: Value = target.into();
    json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[{"target":target}]}})
}
fn position(id: &str, side: &str) -> Value {
    json!({"kind":"state","value":{"kind":side,"value":{"kind":"feature","value":id}}})
}
fn document() -> Value {
    let mut section = selection(json!({"kind":"sketch","value":"test:model:sketch#s"}));
    section["kind"] = json!("profile");
    let delta = json!({"records":{},"removed":[],"names":[],"owners":{},"members":{},"instance_bodies":[],"poses":[]});
    json!({"design":{
        "scopes":[{"definition":"part","roots":["t"]}],
        "containers":[{"kind":"ordered","value":{"id":"t","members":[
            {"kind":"feature","value":"sk"},{"kind":"feature","value":"sw"}]}}],
        "features":[{"id":"sw","name":"Sweep","suppressed":false,
            "definition":{"operation":{"kind":"sweep","value":{
                "section":section,"path":selection(json!({"kind":"sketch","value":"test:model:sketch#s"})),"controls":{},"guides":[],
                "limits":{},"output":{"body":{"kind":"solid"},"boolean":{"kind":"new_body"}},
                "native_options":{},"source_settings":{}}}}}, {"id":"sk"}],
        "sketches":[{"id":"test:model:sketch#s","owner":"sk"}],
        "evaluations":[
            {"id":"in","scope":"part","status":"current","of":position("sw","before"),"content":{"base":{"kind":"empty"},"delta":delta}},
            {"id":"out","scope":"part","status":"current","of":position("sw","after"),"content":{"base":{"kind":"evaluation","value":"in"},"delta":delta}}]
    }})
}

fn operand(doc: &Value) -> Result<Value, String> {
    let design = &doc["design"];
    let sketches_rows: Vec<Value> = super::super::json::rows(design, "sketches")
        .cloned()
        .collect();
    let sketches = index(&sketches_rows)?;
    let entities = BTreeMap::new();
    let positions = BTreeMap::from([("sk", 0), ("sw", 1)]);
    let curves = BTreeSet::new();
    let selections = Selections {
        curves: &curves,
        sketches: &sketches,
        entities: &entities,
        positions: &positions,
        consumer: "sw",
        topologies: &[],
    };
    let op = &design["features"][0]["definition"]["operation"]["value"];
    normalize(op, &selections, &Binder::new(design))
}
#[test]
fn projects_source_operands_and_refuses_unknown_options() {
    let doc = document();
    let row = operand(&doc).unwrap();
    assert!(row.is_object());
    let mut doc = doc;
    doc["design"]["features"][0]["definition"]["operation"]["value"]["path"] =
        json!({"at":{"kind":"input"},"picks":{"kind":"unresolved"}});
    assert!(operand(&doc).is_err());
}

/// `document` with a parameter of `value` in the unit of `power` bound at `place`.
fn bound(place: &str, power: Value, value: Value) -> Value {
    let mut doc = document();
    doc["design"]["parameters"] = json!([{
        "id":"test:design:parameter#1", "name":"part",
        "kind":{"kind":"quantity","value":power}, "value":value
    }]);
    let sweep = &mut doc["design"]["features"][0]["definition"]["operation"]["value"];
    let dimension = json!({"kind":"parameter","value":"test:design:parameter#1"});
    if place == "twist" {
        sweep["controls"]["twist"] = json!({"kind":"angle","value":dimension});
    } else {
        sweep["extent"] = json!({"along":{"kind":"literal","value":1.0}});
        sweep["extent"][place] = dimension;
    }
    doc
}

fn plain() -> Value {
    json!({"length":0,"mass":0,"angle":0,"time":0})
}

#[test]
fn values_bound_to_a_parameter_keep_their_number_and_name() {
    let angle = json!({"length":0,"mass":0,"angle":1,"time":0});
    for (place, power, value, at) in [
        ("along", plain(), 1.0, "/path_extent/along_fraction"),
        ("against", plain(), 0.0, "/path_extent/against_fraction"),
        ("twist", angle, 0.5, "/twist"),
    ] {
        let doc = bound(place, power, json!({"kind":"number","value":value}));
        let row = operand(&doc).unwrap();
        assert_eq!(row.pointer(at), Some(&json!(value)), "{place}");
        let design = &doc["design"];
        let binder = Binder::new(design);
        let operation = &design["features"][0]["definition"]["operation"];
        super::project(
            &operation["value"],
            "sw",
            &Plan::new(design).unwrap(),
            &Sketches::new(design),
            &binder,
        )
        .unwrap();
        assert_eq!(binder.take(), ["part"], "{place}");
        // SolidCraft has no field for the covered part of the path; a twist it can follow.
        assert_eq!(fixed_dimensions(operation).is_empty(), place == "twist");
    }
}

#[test]
fn a_bound_value_without_a_number_stays_refused() {
    let mut doc = bound("along", plain(), Value::Null);
    doc["design"]["parameters"][0]
        .as_object_mut()
        .unwrap()
        .remove("value");
    let why = operand(&doc).unwrap_err();
    assert!(why.contains("no resolved value"), "{why}");
}

#[test]
fn native_edge_picks_require_unique_members_of_the_captured_input() {
    let sketches = BTreeMap::new();
    let entities = BTreeMap::new();
    let positions = BTreeMap::new();
    let states = vec![
        json!({"id":"test:design:evaluation#input","input_of":"sweep",
        "edges":["test:brep:edge#rail"]}),
    ];
    let curves = BTreeSet::new();
    let reader = Selections {
        curves: &curves,
        sketches: &sketches,
        entities: &entities,
        positions: &positions,
        consumer: "sweep",
        topologies: &states,
    };
    let mut selection = json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[{
        "target":{"kind":"native","value":{}},"resolved":[{"kind":"edge","value":"test:brep:edge#rail"}]
    }]}});
    let _: cadmpeg_ir::design::selection::SetSelection =
        serde_json::from_value(selection.clone()).unwrap();
    // A state another selection of the sweep pins is not a second input.
    let mut with_pin = states.to_vec();
    with_pin.push(
        json!({"id":"test:design:evaluation#pin","input_of":"sweep","selection_at":{"kind":"pinned"},
        "edges":["test:brep:edge#rail"]}),
    );
    let pinned_reader = Selections {
        curves: &curves,
        sketches: &sketches,
        entities: &entities,
        positions: &positions,
        consumer: "sweep",
        topologies: &with_pin,
    };
    assert_eq!(
        pinned_reader.read(&selection, "path").unwrap()["value"]["state"],
        "test:design:evaluation#input"
    );
    let path = reader.read(&selection, "path").unwrap();
    assert_eq!(path["kind"], "historical_edges");
    assert_eq!(path["value"]["edges"], json!(["test:brep:edge#rail"]));
    selection["picks"]["value"][0]["resolved"][0]["value"] = json!("test:brep:edge#other");
    assert!(reader
        .read(&selection, "path")
        .unwrap_err()
        .contains("not in its historical input topology"));
    selection["picks"]["value"][0]["resolved"] = json!([]);
    assert!(reader.read(&selection, "path").is_err());
}

#[test]
fn native_path_picks_name_the_unresolved_selection() {
    let mut doc = document();
    doc["design"]["features"][0]["definition"]["operation"]["value"]["path"] =
        selection(json!({"kind":"native","value":{}}));
    let reason = operand(&doc).unwrap_err();
    assert!(reason.contains("native selection records"), "{reason}");
    assert!(reason.contains("select resolved sketch curves"), "{reason}");
}

#[test]
fn supported_sweep_defaults_are_admitted_and_unknown_options_still_refuse() {
    for arena in ["native_options", "source_settings"] {
        for (key, value) in [
            ("dutchman:path_tangent", json!(false)),
            ("dutchman:linearize", json!(false)),
            ("dutchman:extra_sections", json!(false)),
            ("dutchman:transformation", json!("constant")),
        ] {
            let mut operation = json!({"native_options":{},"source_settings":{}});
            operation
                .get_mut(arena)
                .unwrap()
                .as_object_mut()
                .unwrap()
                .insert(
                    key.to_owned(),
                    json!({"kind":if value.is_boolean() {"bool"} else {"text"},
                    "value":{"kind":"literal","value":value}}),
                );
            assert!(!native_options(&operation).unwrap());
        }
        let mut operation = json!({"native_options":{},"source_settings":{}});
        operation
            .get_mut(arena)
            .unwrap()
            .as_object_mut()
            .unwrap()
            .insert(
                "synthetic:unknown".to_owned(),
                json!({"kind":"bool","value":{"kind":"literal","value":false}}),
            );
        assert!(native_options(&operation)
            .unwrap_err()
            .contains("not supported yet"));
    }
}

#[test]
fn explicit_sweep_targets_are_preserved_or_refused() {
    for operation in ["join", "cut", "intersect"] {
        let mut doc = document();
        doc["design"]["features"][0]["definition"]["operation"]["value"]["output"]["boolean"] = json!({"kind":"apply","op":{"kind":operation},"targets":{
                "kind":"selected","at":{"kind":"input"},"picks":{"kind":"named","value":[
                    {"target":{"kind":"body","value":"body-a"}},
                    {"target":{"kind":"body","value":"body-a"}}]}}});
        assert_eq!(
            operand(&doc).unwrap()["targets"],
            json!({"kind":"bodies","value":["body-a"]})
        );
        let targets = &mut doc["design"]["features"][0]["definition"]["operation"]["value"]
            ["output"]["boolean"]["targets"];
        *targets = json!({"kind":"all"});
        assert!(operand(&doc).unwrap().get("targets").is_none());
        doc["design"]["features"][0]["definition"]["operation"]["value"]["output"]["boolean"]
            ["targets"] =
            json!({"kind":"selected","at":{"kind":"input"},"picks":{"kind":"unread"}});
        assert_eq!(
            operand(&doc).unwrap_err(),
            "its sweep target members are not read yet"
        );
    }
}

#[test]
fn sweep_target_refusals_identify_the_typed_form() {
    for (anchor, reason) in [
        (
            json!({"kind":"pinned","value":{"kind":"start","value":"container"}}),
            "its sweep targets at a pinned position are not supported yet",
        ),
        (
            json!({"kind":"current"}),
            "its sweep targets at the current state are not supported yet",
        ),
        (
            json!({"kind":"native","value":"state"}),
            "its sweep targets at a native state are not supported yet",
        ),
    ] {
        let mut value = selection(json!({"kind":"body","value":"body-a"}));
        value["kind"] = json!("selected");
        value["at"] = anchor;
        assert_eq!(targets(&value).unwrap_err(), reason);
    }
    let mut value = selection(json!({"kind":"body","value":"body-a"}));
    value["kind"] = json!("selected");
    value["picks"] = json!({"kind":"rule","terms":[],"excluded":[]});
    assert_eq!(
        targets(&value).unwrap_err(),
        "its sweep target selection rule is not supported yet"
    );
    value["picks"] = json!({"kind":"named","value":[{"target":{"kind":"native"}}]});
    assert_eq!(
        targets(&value).unwrap_err(),
        "its sweep target pick is not an explicit body"
    );
    value["picks"] = json!({"kind":"named","value":[{"target":{"kind":"body","value":"body-a"},"resolved":[{"kind":"body","value":"body-b"}]}]});
    assert_eq!(
        targets(&value).unwrap_err(),
        "its sweep target pick qualifiers are not supported yet"
    );
    value["native"] = json!({});
    assert_eq!(
        targets(&value).unwrap_err(),
        "its sweep targets with a native selection record are not supported yet"
    );
}

#[test]
fn explicit_sweep_targets_keep_source_order() {
    let picks: Vec<_> = (0..1024)
        .rev()
        .map(|i| {
            json!({"target":{"kind":"entity","value":{"kind":"generated","value":{
            "kind":"body","feature":format!("synthetic:design:feature#{:04}", 1023 - i)}}},
            "resolved":[{"kind":"body","value":format!("synthetic:design:body#{i:04}")}]})
        })
        .collect();
    let selection = json!({"kind":"selected","at":{"kind":"input"},
        "picks":{"kind":"named","value":picks}});
    let mut typed_selection = selection.clone();
    typed_selection.as_object_mut().unwrap().remove("kind");
    let typed: cadmpeg_ir::design::selection::SetSelection = {
        typed_selection["picks"]["value"]
            .as_array_mut()
            .unwrap()
            .sort_by_key(|pick| pick["target"].to_string());
        serde_json::from_value(typed_selection).unwrap()
    };
    // Read the serialized CADIR form, as production does after decoding a file.
    let mut selection = serde_json::to_value(typed).unwrap();
    let body_selection = selection.clone();
    selection["kind"] = json!("selected");
    let projected = targets(&selection).unwrap().unwrap();
    let expected: Vec<_> = (0..1024)
        .rev()
        .map(|i| format!("synthetic:design:body#{i:04}"))
        .collect();
    assert_eq!(projected["value"], json!(expected));
    assert_eq!(
        super::super::body::selection(Some(&body_selection)).unwrap(),
        expected
    );
    let pick = &mut selection["picks"]["value"][0];
    pick["resolved"] = json!([]);
    assert!(targets(&selection).is_err());
    selection["picks"]["value"][0]["resolved"] = json!([
        {"kind":"face","value":"synthetic:design:face#0"}]);
    assert!(targets(&selection).is_err());
}

#[test]
fn a_sketch_curve_path_pick_may_carry_its_native_name_and_cache() {
    let sketch = json!({"id":"test:model:sketch#s","owner":"sk"});
    let sketches = BTreeMap::from([("test:model:sketch#s", &sketch)]);
    let entity = json!({"id":"test:model:entity#c","sketch":"test:model:sketch#s"});
    let entities = BTreeMap::from([("test:model:entity#c", &entity)]);
    let positions = BTreeMap::from([("sk", 0), ("sw", 1)]);
    let reader = Selections {
        curves: &BTreeSet::new(),
        sketches: &sketches,
        entities: &entities,
        positions: &positions,
        consumer: "sw",
        topologies: &[],
    };
    let target = json!({"kind":"sketch_entity","value":"test:model:entity#c"});
    let with = |extra: Value| {
        let mut pick = json!({"target":target});
        pick.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        reader.read(
            &json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[pick]}}),
            "path",
        )
    };
    let row =
        with(json!({"native":{"kind":"name","value":"n"},"resolved":[target.clone()]})).unwrap();
    assert_eq!(row["kind"], "sketch_curves");
    assert_eq!(row["value"]["curves"], json!(["test:model:entity#c"]));
    let why = with(json!({"context":{"kind":"occurrence","value":[]}})).unwrap_err();
    assert!(why.contains("occurrence or orientation"), "{why}");
    assert_eq!(
        with(json!({"witness":{"curves":[]}})).unwrap(),
        with(json!({})).unwrap()
    );
    for field in ["domain", "resolution", "other"] {
        let mut extra = json!({"native":{"kind":"name","value":"n"}});
        extra[field] = json!({});
        let why = with(extra).unwrap_err();
        assert!(why.contains("occurrence or orientation"), "{field}: {why}");
    }
}

#[test]
fn several_faces_option_is_left_to_the_profile() {
    for allow in [true, false] {
        let operation = json!({"source_settings":{},"native_options":{
            "fcstd:AllowMultiFace":{"kind":"bool","value":{"kind":"literal","value":allow}}}});
        assert!(native_options(&operation).unwrap());
    }
}

#[test]
fn a_path_across_sketches_keeps_each_curve_with_its_sketch() {
    let rows = [
        json!({"id":"s1","owner":"f1"}),
        json!({"id":"s2","owner":"f2"}),
    ];
    let curves = [
        json!({"id":"e1","sketch":"s1"}),
        json!({"id":"e2","sketch":"s2"}),
    ];
    let sketches = index(&rows).unwrap();
    let entities = index(&curves).unwrap();
    let mut positions = BTreeMap::from([("f1", 0), ("f2", 1), ("sweep", 2)]);
    let selection = json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[
        {"target":{"kind":"sketch_entity","value":"e1"}},
        {"target":{"kind":"sketch_entity","value":"e2"}}]}});
    let read = |positions: &BTreeMap<&str, usize>, what: &str| {
        Selections {
            curves: &BTreeSet::new(),
            sketches: &sketches,
            entities: &entities,
            positions,
            consumer: "sweep",
            topologies: &[],
        }
        .read(&selection, what)
    };
    assert_eq!(
        read(&positions, "path").unwrap(),
        json!({"kind":"sketch_chain","value":[
            {"sketch":"s1","curve":"e1"},{"sketch":"s2","curve":"e2"}]})
    );
    assert!(read(&positions, "guide rail")
        .unwrap_err()
        .contains("spans several sketches"));
    positions.insert("f1", 3);
    assert!(read(&positions, "path")
        .unwrap_err()
        .contains("not available at input"));
}

#[test]
fn a_sweep_stored_as_a_join_with_no_body_before_it_makes_the_first_one() {
    let mut doc = document();
    doc["design"]["features"][1] = json!({"id":"sk","definition":{"operation":{"kind":"sketch"}}});
    doc["design"]["containers"] = json!([{"kind":"ordered","value":{"id":"t","kind":"timeline",
        "members":[{"kind":"feature","value":"sk"},{"kind":"feature","value":"sw"}]}}]);
    doc["design"].as_object_mut().unwrap().remove("evaluations");
    let operation = &mut doc["design"]["features"][0]["definition"]["operation"]["value"];
    operation["section"] = json!({"kind":"generated","shape":{"kind":"circle",
        "value":{"diameter":{"kind":"literal","value":2.0}}}});
    operation["output"]["boolean"] = json!({"kind":"apply","op":{"kind":"join"},
        "targets":{"kind":"selected","at":{"kind":"input"},"picks":{"kind":"unread"}}});
    let design = &doc["design"];
    let (row, _) = super::project(
        &design["features"][0]["definition"]["operation"]["value"],
        "sw",
        &Plan::new(design).unwrap(),
        &Sketches::new(design),
        &super::super::parameters::Binder::new(&Value::Null),
    )
    .unwrap();
    assert_eq!(row["value"]["shape"]["op"], "new_body");
}

#[test]
fn recorded_dependencies_are_no_sweep_option() {
    let ids = json!({"onshape:dependency_feature_ids":{"kind":"list","value":[]},
        "onshape:dependency_operation_ids":{"kind":"list","value":[]}});
    assert!(native_options(&json!({"native_options":{},"source_settings":ids})).is_ok());
    assert!(native_options(&json!({"native_options":ids,"source_settings":{}})).is_err());
    let other = json!({"onshape:synthetic":{"kind":"list","value":[]}});
    assert!(native_options(&json!({"native_options":{},"source_settings":other})).is_err());
}

#[test]
fn only_one_outline_counts_as_one_face() {
    let circle = |id: &str, u: f64, radius: f64| {
        json!({"id":id,"sketch":"s","definition":{"kind":"free","value":{"kind":"circle","value":{
            "center":{"u":u,"v":0.0},"radius":radius}}}})
    };
    #[allow(clippy::let_and_return)]
    let one = |entities: Vec<Value>| {
        let design = json!({"sketches":[{"id":"s"}],"sketch_entities":entities});
        let sketches = Sketches::new(&design);
        let proved = sketches.one_face(&json!({"kind":"sketch","value":"s"}));
        proved
    };
    assert!(one(vec![circle("a", 0.0, 2.0)]));
    assert!(one(vec![circle("a", 0.0, 2.0), circle("b", 0.0, 1.0)]));
    assert!(!one(vec![circle("a", 0.0, 2.0), circle("b", 10.0, 1.0)]));
    assert!(!one(Vec::new()));
}
