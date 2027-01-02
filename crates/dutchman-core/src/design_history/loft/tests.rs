use super::*;

fn position(id: &str, side: &str) -> Value {
    json!({"kind":"state","value":{"kind":side,"value":{"kind":"feature","value":id}}})
}

fn document() -> Value {
    let pick = |id| json!({"kind":"profile","at":{"kind":"input"},"picks":{"kind":"named","value":[{"target":{"kind":"sketch","value":id}}]}});
    let delta = json!({"records":{},"removed":[],"names":[],"owners":{},"members":{},"instance_bodies":[],"poses":[]});
    json!({"design":{
        "scopes":[{"definition":"part","roots":["root"]}],
        "containers":[{"kind":"ordered","value":{"id":"root","kind":"timeline","members":[
            {"kind":"feature","value":"a"},{"kind":"feature","value":"b"},
            {"kind":"feature","value":"loft"}]}}],
        "features":[{"id":"a","definition":{"operation":{"kind":"sketch"}}},
            {"id":"b","definition":{"operation":{"kind":"sketch"}}},
            {"id":"loft","name":"Transition","suppressed":false,"definition":{"operation":{"kind":"loft","value":{
                "sections":[{"form":pick("test:design:sketch#2")},{"form":pick("test:design:sketch#1")}],
                "cross":[],"guides":[],"shape":{},"output":{"body":{"kind":"solid"},"boolean":{"kind":"new_body"}},
                "native_options":{},"source_settings":{}}}}}],
        "sketches":[{"id":"test:design:sketch#1","owner":"a"},{"id":"test:design:sketch#2","owner":"b"}],
        "evaluations":[{"id":"in","scope":"part","status":"current","of":position("loft","before"),"content":{"base":{"kind":"empty"},"delta":delta}},
            {"id":"out","scope":"part","status":"current","of":position("loft","after"),"content":{"base":{"kind":"evaluation","value":"in"},"delta":delta}}]
    }})
}

fn operand(doc: &Value) -> Result<Value, String> {
    operand_with(doc, &[])
}

fn operand_with(doc: &Value, own: &[String]) -> Result<Value, String> {
    let design = &doc["design"];
    let sketches_rows: Vec<Value> = super::super::json::rows(design, "sketches")
        .cloned()
        .collect();
    let sketches = index(&sketches_rows)?;
    let entities = BTreeMap::new();
    let positions = BTreeMap::from([("a", 0), ("b", 1), ("loft", 2)]);
    let projected = Sketches::new(design);
    let selections = Selections {
        input_after: None,
        own,
        profile: &|_| Err("this document has no mapped profile".to_owned()),
        faces: &|_| Err("this document has no input topology".to_owned()),
        projected: &projected,
        sketches: &sketches,
        entities: &entities,
        positions: &positions,
        consumer: 2,
    };
    let op = &design["features"][2]["definition"]["operation"]["value"];
    normalize(op, &selections, &Binder::new(design))
}

#[test]
fn a_loft_takes_its_own_sketches_that_no_timeline_feature_carries() {
    let mut doc = document();
    for sketch in [0, 1] {
        doc["design"]["sketches"][sketch]["owner"] = json!("loft");
    }
    let own = |doc: &Value| Plan::new(&doc["design"]).unwrap().owned.remove("loft");
    assert_eq!(
        own(&doc).unwrap(),
        ["test:design:sketch#1", "test:design:sketch#2"]
    );
    assert!(operand_with(&doc, &own(&doc).unwrap()).is_ok());
    // One carried by a timeline feature keeps the order check, and so does one it does not own.
    let mut carried = doc.clone();
    carried["design"]["features"][1]["definition"]["operation"]["value"] =
        json!("test:design:sketch#2");
    carried["design"]["containers"][0]["value"]["members"] = json!([
        {"kind":"feature","value":"a"},{"kind":"feature","value":"loft"},
        {"kind":"feature","value":"b"}]);
    assert_eq!(own(&carried).unwrap(), ["test:design:sketch#1"]);
    assert!(operand_with(&carried, &own(&carried).unwrap())
        .unwrap_err()
        .contains("not available before"));
}

#[test]
fn projects_source_operands_and_refuses_unknown_settings() {
    let doc = document();
    let row = operand(&doc).unwrap();
    assert!(row.is_object());
    let mut doc = doc;
    doc["design"]["features"][2]["definition"]["operation"]["value"]["source_settings"] =
        json!({"unknown":true});
    assert!(operand(&doc).is_err());
}

#[test]
fn recorded_dependencies_do_not_stop_a_loft() {
    let mut doc = document();
    let plain = operand(&doc).unwrap();
    doc["design"]["features"][2]["definition"]["operation"]["value"]["source_settings"] =
        json!({"onshape:dependency_operation_ids":{"kind":"list","value":[]}});
    assert_eq!(operand(&doc).unwrap(), plain);
}

#[test]
fn a_solid_section_naming_one_sketch_edge_is_that_sketchs_outline() {
    let mut doc = document();
    let edge = json!({"kind":"profile","at":{"kind":"input"},"native":["test:property#Sections"],"picks":{"kind":"named","value":[
        {"target":{"kind":"native","value":{"within":{"kind":"feature","value":"a"}}},
         "native":{"codec":"fcstd","value":{"kind":"text","value":"Edge5"}}}]}});
    doc["design"]["features"][2]["definition"]["operation"]["value"]["sections"][1]["form"] = edge;
    let row = operand(&doc).unwrap();
    assert_eq!(
        row["sections"][1],
        json!({"kind":"profile","value":{"kind":"sketch","value":"test:design:sketch#1"}})
    );
    // A surface loft can run through the edge itself, so it keeps the stated selection.
    doc["design"]["features"][2]["definition"]["operation"]["value"]["output"]["body"]["kind"] =
        json!("sheet");
    assert!(operand(&doc).is_err());
}

#[test]
fn a_loft_without_its_guide_list_is_refused() {
    let mut doc = document();
    doc["design"]["features"][2]["definition"]["operation"]["value"]
        .as_object_mut()
        .unwrap()
        .remove("guides");
    assert_eq!(operand(&doc).unwrap_err(), "loft guides are missing");
}

#[test]
fn a_creo_recipe_setting_is_named_and_other_settings_are_refused() {
    let mut doc = document();
    let recipe = json!({"kind":"text","value":{"kind":"literal","value":"protblend"}});
    doc["design"]["features"][2]["definition"]["operation"]["value"]["source_settings"] =
        json!({"creo:recipe": recipe});
    let row = operand(&doc).unwrap();
    assert_eq!(row["native_option_names"], json!(["creo:recipe"]));
    doc["design"]["features"][2]["definition"]["operation"]["value"]["source_settings"]
        ["creo:other"] = recipe;
    assert!(operand(&doc).is_err());
}

#[test]
fn only_a_plain_loft_end_maps_and_another_is_refused_by_name() {
    use cadmpeg_ir::design::{ops::swept::PointCondition, options::SectionCondition};
    let doc = document();
    let plain = operand(&doc).unwrap();
    let loft = "/design/features/2/definition/operation/value";
    let with = |place: &str, value: Value| {
        let mut doc = doc.clone();
        *doc.pointer_mut(loft).unwrap().pointer_mut(place).unwrap() = value;
        operand(&doc)
    };
    let section = |condition: &Value| {
        let _: SectionCondition = serde_json::from_value(condition.clone()).unwrap();
        let mut section = doc.pointer(loft).unwrap()["sections"][0].clone();
        section["condition"] = condition.clone();
        with("/sections/0", section)
    };
    // Stating that an end is free is the same as not stating a condition.
    assert_eq!(section(&json!({"kind":"free","value":{}})).unwrap(), plain);
    for name in ["tangent", "curvature", "normal_to_profile"] {
        let refused = section(&json!({"kind":name,"value":{}})).unwrap_err();
        assert!(refused.contains(&name.replace('_', " ")), "{refused}");
    }
    let point = |condition: &Value| {
        let _: PointCondition = serde_json::from_value(condition.clone()).unwrap();
        let mut doc = doc.clone();
        doc.pointer_mut(loft).unwrap()["start"] = json!({"condition":condition,
            "point":{"resolved":{"x":0.,"y":0.,"z":9.},"resolved_in":{}}});
        operand(&doc)
    };
    let sharp = point(&json!({"kind":"sharp"})).unwrap();
    assert_eq!(sharp["sections"][0]["kind"], "point");
    assert!(point(&json!({"kind":"tangent"}))
        .unwrap_err()
        .contains("tangent"));
    // A point picked in another component is solved in that one's coordinates.
    let mut doc = doc.clone();
    doc.pointer_mut(loft).unwrap()["start"] = json!({"condition":{"kind":"sharp"},
        "point":{"resolved":{"x":0.,"y":0.,"z":9.},"resolved_in":{},"inputs":[
            {"reference":{"kind":"picks","value":{"picks":{"kind":"named","value":[
                {"context":{"kind":"occurrence","value":[]}}]}}}}]}});
    assert!(operand(&doc).unwrap_err().contains("another component"));
}

#[test]
fn unread_topological_edge_rails_keep_the_named_refusal() {
    let mut doc = document();
    let path =
        json!({"at":{"kind":"input"},"picks":{"kind":"unread"},"native":["topological-edge rail"]});
    let _: cadmpeg_ir::design::selection::OrderedSelection =
        serde_json::from_value(path.clone()).unwrap();
    doc["design"]["features"][2]["definition"]["operation"]["value"]["guides"] =
        json!([{"path":path}]);
    assert_eq!(
        operand(&doc).unwrap_err(),
        "a guide rail of topological edges is not mapped yet"
    );
}

#[test]
fn selected_section_regions_survive_projection_and_keep_timeline_checks() {
    let mut doc = document();
    doc["design"]["sketch_entities"] = json!([crate::design_history::tests::typed_region_carrier(
        "test:design:sketch#1",
        "test:design:sketch-entity#1",
        "circle",
        json!({"center":{"u":0.,"v":0.},"radius":5.})
    )]);
    let region = json!({"kind":"profile","at":{"kind":"input"},"picks":{"kind":"named","value":[{"target":{"kind":"sketch_region","value":{"sketch":"test:design:sketch#1","region":{"outer":[{"entity":"test:design:sketch-entity#1"}],"holes":[]}}}}]}});
    doc["design"]["features"][2]["definition"]["operation"]["value"]["sections"][0]["form"] =
        region.clone();
    // Shared projection keeps the explicit region; loft consumes whole loop indices.
    let projected = Sketches::new(&doc["design"]);
    assert_eq!(
        projected.selected(&region, "test:design:sketch#1"),
        json!({"kind":"sketch_regions","value":{"sketch":"test:design:sketch#1","regions":[{"kind":"loops","outer":0,"holes":[]}]}})
    );
    let row = operand(&doc).unwrap();
    assert_eq!(
        row["sections"][0]["value"],
        json!({"kind":"sketch_profiles","value":{"sketch":"test:design:sketch#1","profiles":[0]}})
    );
    doc["design"]["sketches"][0]["owner"] = json!("loft");
    assert!(operand(&doc).unwrap_err().contains("not available before"));
}

#[test]
fn named_native_regions_reuse_the_extrude_profile_proof() {
    use super::super::tests::{feature_id, sketch_id, square_sketch};
    let (sketch, entities) = square_sketch(1, 1);
    let design = json!({"scopes":[{"definition":"part","roots":["root"]}],
        "containers":[{"kind":"ordered","value":{"id":"root","kind":"timeline","members":[
            {"kind":"feature","value":feature_id(1)},
            {"kind":"feature","value":feature_id(2)}]}}],
        "features":[{"id":feature_id(1),"definition":{"operation":{"kind":"sketch","value":sketch_id(1)}}},
            {"id":feature_id(2),"definition":{"operation":{"kind":"loft","value":{}}}}],
        "sketches":[sketch],"sketch_entities":entities});
    let plan = Plan::new(&design).unwrap();
    let projected = Sketches::new(&design);
    let profile = |selection: &Value| {
        let (sketch, _) =
            super::super::ops::profile(Some(selection), &feature_id(2), &plan, &projected)?;
        let selection = projected.profile_selection(selection, sketch)?;
        Ok(projected.selected(&selection, sketch))
    };
    let selections = Selections {
        input_after: None,
        own: &[],
        profile: &profile,
        faces: &|_| Err("no topology".into()),
        projected: &projected,
        sketches: &BTreeMap::new(),
        entities: &BTreeMap::new(),
        positions: &BTreeMap::new(),
        consumer: 1,
    };
    let mut selection = json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[
        {"target":{"kind":"sketch","value":sketch_id(1)}},
        {"target":{"kind":"native","value":{"codec":"inventor","value":{"kind":"text","value":"synthetic-region"}}}}]}});
    assert_eq!(
        selections.selection(&selection, false).unwrap(),
        json!({"kind":"sketch_selection","value":{"sketch":sketch_id(1),"selections":["synthetic-region"]}})
    );
    selection["picks"]["value"][0]["target"]["value"] = json!("missing-sketch");
    assert!(selections.selection(&selection, false).is_err());
    selection["picks"]["value"][0]["target"]["value"] = json!(sketch_id(1));
    selection["picks"]["value"][1]["context"] = json!({});
    assert!(selections.selection(&selection, false).is_err());
}

#[test]
fn a_named_native_section_stays_native_but_a_context_stops() {
    let profile = |_: &Value| -> Result<Value, String> { Err("no profile".into()) };
    let projected_document = document();
    let projected = crate::design_history::sketch::Sketches::new(&projected_document);
    let selections = Selections {
        own: &[],
        input_after: None,
        profile: &profile,
        faces: &|_| Err("no topology".into()),
        projected: &projected,
        sketches: &BTreeMap::new(),
        entities: &BTreeMap::new(),
        positions: &BTreeMap::new(),
        consumer: 1,
    };
    let mut selection = json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[{
        "target":{"kind":"native","value":{}},
        "native":{"codec":"f3d","value":{"kind":"integers","value":[3]}}}]}});
    assert_eq!(
        selections.selection(&selection, false).unwrap(),
        json!({"kind":"native","value":"design native section"})
    );
    selection["picks"]["value"][0]["context"] = json!({});
    assert!(selections.selection(&selection, false).is_err());
}

#[test]
fn a_native_face_pick_is_a_loft_face_section() {
    let design = json!({"scopes":[{"definition":"part","roots":["root"]}],
        "containers":[{"kind":"ordered","value":{"id":"root","kind":"timeline","members":[]}}]});
    let mut plan = Plan::new(&design).unwrap();
    plan.input_topologies =
        vec![json!({"id":"input","input_of":"consumer","faces":["test:brep:face#1"]})];
    let profile = |_: &Value| -> Result<Value, String> { Err("no profile".into()) };
    let faces = |selection: &Value| {
        crate::design_history::body::historical(Some(selection), "consumer", &plan)
    };
    let projected_document = document();
    let projected = crate::design_history::sketch::Sketches::new(&projected_document);
    let selections = Selections {
        own: &[],
        input_after: None,
        profile: &profile,
        faces: &faces,
        projected: &projected,
        sketches: &BTreeMap::new(),
        entities: &BTreeMap::new(),
        positions: &BTreeMap::new(),
        consumer: 1,
    };
    let selection = json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[{
        "target":{"kind":"native","value":{}},
        "native":{"codec":"f3d","value":{"kind":"integers","value":[3]}},
        "witness":{"curves":[],"point":{"x":0.0,"y":0.0,"z":0.0}},
        "resolved":[{"kind":"face","value":"test:brep:face#1"}]}]}});
    let section = selections.selection(&selection, false).unwrap();
    assert_eq!(section["kind"], "historical_faces");
    assert_eq!(section["value"]["faces"], json!(["test:brep:face#1"]));
}

#[test]
fn face_sections_require_input_membership_and_preserve_the_checkpoint() {
    let doc = document();
    let mut plan = Plan::new(&doc["design"]).unwrap();
    plan.input_topologies =
        vec![json!({"id":"checkpoint","input_of":"loft","faces":["test:brep:face#1"]})];
    let projected = Sketches::new(&doc["design"]);
    let faces = |selection: &Value| super::super::body::historical(Some(selection), "loft", &plan);
    let selections = Selections {
        input_after: None,
        own: &[],
        profile: &|_| Err("this document has no mapped profile".to_owned()),
        faces: &faces,
        projected: &projected,
        sketches: &BTreeMap::new(),
        entities: &BTreeMap::new(),
        positions: &BTreeMap::new(),
        consumer: 2,
    };
    // The target names the producer; the resolved identity is the face.
    let mut pick = json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[{
        "target":{"kind":"entity","value":{"kind":"generated","value":{
            "kind":"face","feature":"test:design:feature#1","index":0}}},
        "resolved":[{"kind":"face","value":"test:brep:face#1"}]}]}});
    let section = selections.selection(&pick, false).unwrap();
    assert_eq!(section["kind"], "historical_faces");
    assert_eq!(section["value"]["state"], "checkpoint");
    assert_eq!(section["value"]["faces"], json!(["test:brep:face#1"]));
    pick["picks"]["value"][0]["resolved"][0]["value"] = json!("test:brep:face#2");
    let refusal = selections.selection(&pick, false).unwrap_err();
    assert!(
        refusal.contains("not resolved in its input topology"),
        "{refusal}"
    );
    // A held face is still refused when it is picked in another state.
    pick["picks"]["value"][0]["resolved"][0]["value"] = json!("test:brep:face#1");
    pick["at"]["kind"] = json!("output");
    let refusal = selections.selection(&pick, false).unwrap_err();
    assert!(
        refusal.contains("not selected in its input state"),
        "{refusal}"
    );
    // The design has no pick target that is a face itself, so one is refused, held or not.
    for face in ["test:brep:face#1", "test:brep:face#2"] {
        let bare = json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[{
            "target":{"kind":"face","value":face}}]}});
        assert!(
            serde_json::from_value::<cadmpeg_ir::design::selection::OrderedSelection>(bare.clone())
                .is_err()
        );
        let refusal = selections.selection(&bare, false).unwrap_err();
        assert!(refusal.contains("pick of kind face"), "{refusal}");
    }
}

#[test]
fn unresolved_selection_kinds_have_distinct_stops() {
    let cases = [
        (
            json!({"kind":"profile","at":{"kind":"current"},"picks":{"kind":"unread"}}),
            "not selected in its input state",
        ),
        (
            json!({"kind":"profile","at":{"kind":"input"}}),
            "has no picks",
        ),
        (
            json!({"kind":"profile","at":{"kind":"input"},"picks":{"kind":"unread"}}),
            "has unread picks",
        ),
        (
            json!({"kind":"profile","at":{"kind":"input"},"picks":{"kind":"rule","terms":[],"excluded":[]}}),
            "selection rules are not supported yet",
        ),
        (
            json!({"kind":"profile","at":{"kind":"input"},"picks":{"kind":"named","value":[]}}),
            "selection is empty",
        ),
        (
            json!({"kind":"profile","at":{"kind":"input"},"native":["synthetic"],"picks":{"kind":"named","value":[]}}),
            "native selection record",
        ),
        (
            json!({"kind":"profile","at":{"kind":"input"},"picks":{"kind":"named","value":[{"target":{"kind":"sketch","value":"a"}},{"target":{"kind":"sketch","value":"b"}}]}}),
            "several loft sketch picks",
        ),
        (
            json!({"kind":"profile","at":{"kind":"input"},"picks":{"kind":"named","value":[{"target":{"kind":"entity","value":{}}}]}}),
            "pick of kind entity",
        ),
        (
            json!({"kind":"profile","at":{"kind":"input"},"picks":{"kind":"named","value":[{"target":{"kind":"principal","value":{"entity":{"kind":"origin"}}}}]}}),
            "pick of kind principal",
        ),
    ];
    for (form, reason) in cases {
        let mut doc = document();
        doc["design"]["features"][2]["definition"]["operation"]["value"]["sections"][0]["form"] =
            form;
        assert!(operand(&doc).unwrap_err().contains(reason), "{reason}");
    }
}

#[test]
fn native_sketch_sections_use_the_shared_region_proof_before_faces() {
    use super::super::tests::{feature_id, sketch_id, square_sketch};
    let (sketch, entities) = square_sketch(1, 1);
    let mut design = json!({"scopes":[{"definition":"part","roots":["root"]}],
        "containers":[{"kind":"ordered","value":{"id":"root","kind":"timeline","members":[
            {"kind":"feature","value":feature_id(1)}, {"kind":"feature","value":feature_id(2)}]}}],
        "features":[{"id":feature_id(1),"definition":{"operation":{"kind":"sketch","value":sketch_id(1)}}},
            {"id":feature_id(2),"definition":{"operation":{"kind":"loft","value":{}}}}],
        "sketches":[sketch],"sketch_entities":entities});
    let selection = json!({"kind":"profile","at":{"kind":"input"},"picks":{"kind":"named","value":[{
        "target":{"kind":"native","value":{"within":{"kind":"sketch","value":sketch_id(1)}}},
        "native":{"codec":"test","value":{"kind":"integer","value":7}}}]}});
    let run = |design: &Value, selection: &Value| {
        let plan = Plan::new(design).unwrap();
        let projected = Sketches::new(design);
        let profile = |s: &Value| {
            let held = json!({"at":s.get("at"),"picks":s.get("picks")});
            let normalized =
                super::super::ops::native_sketch_profile(&held, &feature_id(2), &plan, &projected)?
                    .unwrap();
            Ok(projected.selected(&normalized, &sketch_id(1)))
        };
        let selections = Selections {
            own: &[],
            input_after: None,
            profile: &profile,
            faces: &|_| {
                Ok(json!({"kind":"historical_faces","value":{"faces":[{
                "surface":{"kind":"plane","origin":{"x":0.0,"y":0.0,"z":0.0},
                    "normal":{"x":0.0,"y":0.0,"z":1.0}}}]}}))
            },
            projected: &projected,
            sketches: &BTreeMap::new(),
            entities: &BTreeMap::new(),
            positions: &BTreeMap::new(),
            consumer: 1,
        };
        selections.selection(selection, false)
    };
    assert_eq!(run(&design, &selection).unwrap()["kind"], "sketch_regions");
    let mut with_face = selection.clone();
    with_face["picks"]["value"][0]["resolved"] = json!([{"kind":"face"}]);
    assert_eq!(
        run(&design, &with_face).unwrap()["kind"],
        "historical_faces"
    );
    let complete = design.clone();
    design["sketch_entities"][0]["definition"] =
        json!({"kind":"defined","value":{"form":{"kind":"text"}}});
    assert!(run(&design, &selection).unwrap_err().contains("text"));
    design = complete.clone();
    design["sketch_entities"][0]["definition"] =
        json!({"kind":"defined","value":{"form":{"kind":"line"}}});
    assert!(run(&design, &selection)
        .unwrap_err()
        .contains("unread curves"));
    design = complete;
    design["sketch_entities"].as_array_mut().unwrap().pop();
    assert!(run(&design, &selection)
        .unwrap_err()
        .contains("open curves"));
    let circle = |id: &str, u: f64, radius: f64| {
        json!({"id":id,"sketch":sketch_id(1),"construction":false,
        "definition":{"kind":"free","value":{"kind":"circle","value":{"center":{"u":u,"v":0.0},"radius":radius}}}})
    };
    design["sketch_entities"] = json!([circle("a", 0.0, 2.0), circle("b", 8.0, 2.0)]);
    assert!(run(&design, &selection)
        .unwrap_err()
        .contains("multiple possible regions"));
    design["sketch_entities"] = json!([circle("a", 0.0, 2.0), circle("b", 0.0, 1.0)]);
    assert!(run(&design, &selection).unwrap_err().contains("holes"));
}

#[test]
fn unread_region_holes_contexts_and_unproven_faces_still_stop() {
    let mut doc = document();
    let form = &mut doc["design"]["features"][2]["definition"]["operation"]["value"]["sections"][0]
        ["form"];
    *form = json!({"kind":"profile","at":{"kind":"input"},"picks":{"kind":"named","value":[
        {"target":{"kind":"sketch_region","value":{"sketch":"test:design:sketch#1","region":{"outer":[]}}}}]}});
    assert!(operand(&doc).unwrap_err().contains("no readable hole list"));
    doc["design"]["features"][2]["definition"]["operation"]["value"]["sections"][0]["form"] = json!({"kind":"profile","at":{"kind":"input"},"picks":{"kind":"named","value":[
            {"target":{"kind":"sketch","value":"test:design:sketch#1"},"context":{}}]}});
    assert!(operand(&doc).unwrap_err().contains("selection contexts"));
    doc["design"]["features"][2]["definition"]["operation"]["value"]["sections"][0]["form"] = json!({"kind":"profile","at":{"kind":"input"},"picks":{"kind":"named","value":[
            {"target":{"kind":"entity","value":{}},"resolved":[{}]}]}});
    assert_eq!(
        operand(&doc).unwrap_err(),
        "this document has no input topology"
    );
}

#[test]
fn loft_region_inner_loop_survives_projection() {
    let mut doc = document();
    doc["design"]["sketch_entities"] =
        json!(
            [1, 2].map(|i| crate::design_history::tests::typed_region_carrier(
                "test:design:sketch#1",
                &format!("test:design:sketch-entity#{i}"),
                "circle",
                json!({"center":{"u":0.,"v":0.},"radius":if i == 1 {5.} else {1.}})
            ))
        );
    doc["design"]["features"][2]["definition"]["operation"]["value"]["sections"][0]["form"] = json!({"kind":"profile","at":{"kind":"input"},"picks":{"kind":"named","value":[
            {"target":{"kind":"sketch_region","value":{"sketch":"test:design:sketch#1",
                "region":{"outer":[{"entity":"test:design:sketch-entity#1"}],
                "holes":[[{"entity":"test:design:sketch-entity#2"}]]}}}}]}});
    let row = operand(&doc).unwrap();
    assert_eq!(row["sections"][0]["value"]["kind"], "sketch_regions");
    assert_eq!(
        row["sections"][0]["value"]["value"]["regions"][0]["holes"],
        json!([1])
    );
    // The same two circles stated as one boundary: the hole is only read, not stated.
    doc["design"]["features"][2]["definition"]["operation"]["value"]["sections"][0]["form"]
        ["picks"]["value"][0]["target"]["value"]["region"] = json!({
        "outer":[{"entity":"test:design:sketch-entity#1"},{"entity":"test:design:sketch-entity#2"}],
        "holes":[]});
    assert_eq!(
        operand(&doc).unwrap_err(),
        "loft regions with holes are not supported yet"
    );
}

#[test]
fn a_loft_that_ends_at_its_sections_is_projected() {
    let mut doc = document();
    doc["design"]["features"][2]["definition"]["operation"]["value"]["shape"] = json!({
        "closed":{"kind":"literal","value":false},"relimit":{"kind":"literal","value":true}});
    let row = operand(&doc).unwrap();
    assert_eq!(row["closed"], false);
    assert!(row.get("relimit").is_none());
}

#[test]
fn each_remaining_loft_control_is_refused_by_name() {
    let literal = |value: bool| json!({"kind":"literal","value":value});
    for (pointer, value, reason) in [
        (
            "/shape",
            json!({"relimit":literal(false)}),
            "extended past its end sections",
        ),
        (
            "/shape",
            json!({"style":{"kind":"normal"}}),
            "its loft shape style control (normal) is not supported yet",
        ),
        (
            "/correspondence",
            json!({}),
            "its loft vertex correspondence control (empty) is not supported yet",
        ),
        (
            "/sections/0/condition",
            json!({"kind":"default"}),
            "its loft section condition control (default) is not supported yet",
        ),
    ] {
        let mut doc = document();
        let op = &mut doc["design"]["features"][2]["definition"]["operation"]["value"];
        match pointer {
            "/shape" => op["shape"] = value,
            "/correspondence" => op["correspondence"] = value,
            _ => op["sections"][0]["condition"] = value,
        }
        let stated = operand(&doc).unwrap_err();
        assert!(stated.contains(reason), "{stated}");
    }
}

#[test]
fn controls_that_ask_for_nothing_are_accepted() {
    let off = json!({"kind":"literal","value":false});
    let mut doc = document();
    let op = &mut doc["design"]["features"][2]["definition"]["operation"]["value"];
    op["sections"][0]["condition"] = json!({"kind":"free"});
    op["sections"][0]["flip"] = off.clone();
    op["sections"][0]["trim_support"] = off;
    op["sections"][1]["condition"] = json!({"kind":"free"});
    let row = operand(&doc).unwrap();
    assert_eq!(row["sections"], operand(&document()).unwrap()["sections"]);
    // A free end that names a support asks for something after all.
    let mut supported = document();
    supported["design"]["features"][2]["definition"]["operation"]["value"]["sections"][1]
        ["condition"] = json!({"kind":"free","value":{"support":{"kind":"computed"}}});
    assert!(operand(&supported)
        .unwrap_err()
        .contains("section condition control (free)"));
    assert!(absent(
        &json!({"condition":{"kind":"sharp"}}),
        "point",
        &["condition"]
    )
    .is_ok());
    assert!(absent(&json!({"tangency":{"kind":"free"}}), "guide", &["tangency"]).is_ok());
}

#[test]
fn a_refused_loft_control_states_its_value_kind() {
    let on = json!({"kind":"literal","value":true});
    for (part, key, value, reason) in [
        (
            "section",
            "condition",
            json!({"kind":"native","value":"synthetic:condition:2"}),
            "section condition control (native synthetic:condition:2)",
        ),
        (
            "section",
            "condition",
            json!({"kind":"normal_to_profile","value":{}}),
            "section condition control (normal to profile)",
        ),
        ("section", "flip", on, "section flip control (true)"),
        (
            "point",
            "condition",
            json!({"kind":"tangent"}),
            "point condition control (tangent)",
        ),
        (
            "guide",
            "influence",
            json!("next_guide"),
            "guide influence control (next guide)",
        ),
        (
            "vertex",
            "correspondence",
            json!({"mode":{"kind":"arc_length"},"connectors":[]}),
            "vertex correspondence control (arc length)",
        ),
        (
            "shape",
            "smoothing",
            json!({"angle":{"kind":"parameter","value":"p"}}),
            "shape smoothing control (angle)",
        ),
    ] {
        let mut held = serde_json::Map::new();
        held.insert(key.to_owned(), value);
        let stated = absent(&Value::Object(held), part, &[key]).unwrap_err();
        assert!(stated.contains(reason), "{stated}");
    }
    let mut doc = document();
    doc["design"]["features"][2]["definition"]["operation"]["value"]["source_settings"] =
        json!({"synthetic:setting":{}});
    assert!(operand(&doc)
        .unwrap_err()
        .contains("source setting control (synthetic:setting)"));
}

#[test]
fn only_a_default_section_condition_is_dropped() {
    let mut operation = json!({"sections":[
        {"condition":{"kind":"default"}},{"condition":{"kind":"free"}}]});
    drop_default_conditions(&mut operation);
    assert_eq!(
        operation,
        json!({"sections":[{},{"condition":{"kind":"free"}}]})
    );
}

#[test]
fn a_loft_stored_as_a_join_with_no_body_before_it_makes_the_first_one() {
    let mut doc = document();
    doc["design"]["features"][2]["definition"]["operation"]["value"]["output"]["boolean"] = json!({
        "kind":"apply","op":{"kind":"join"},
        "targets":{"kind":"selected","at":{"kind":"input"},"picks":{"kind":"unread"}}});
    let design = &doc["design"];
    let (row, _) = super::project(
        &design["features"][2]["definition"]["operation"]["value"],
        "loft",
        &Plan::new(design).unwrap(),
        &Sketches::new(design),
        &super::super::parameters::Binder::new(&Value::Null),
    )
    .unwrap();
    assert_eq!(row["value"]["op"], "new_body");
}

fn with(path: &str, value: Value) -> Result<Value, String> {
    let mut doc = document();
    let loft = &mut doc["design"]["features"][2]["definition"]["operation"]["value"];
    let (parent, key) = path.rsplit_once('/').expect("a path below the loft");
    loft.pointer_mut(parent).expect("the parent is in the loft")[key] = value;
    operand(&doc)
}

fn literal(state: bool) -> Value {
    json!({"kind":"literal","value":state})
}

#[test]
fn controls_that_state_the_plain_loft_are_accepted() {
    let plain = operand(&document()).unwrap();
    for (path, value) in [
        ("/shape/relimit", literal(true)),
        ("/shape/smoothing", json!({})),
        ("/sections/0/flip", literal(false)),
        ("/sections/0/trim_support", literal(false)),
        ("/sections/1/condition", json!({"kind":"free"})),
        ("/correspondence", json!({"connectors":[]})),
    ] {
        assert_eq!(with(path, value).as_ref(), Ok(&plain), "{path}");
    }
}

#[test]
fn a_loft_along_a_spine_is_refused() {
    let refusal = with("/spine", json!({"kind":"computed"})).unwrap_err();
    assert!(refusal.contains("spine control"), "{refusal}");
}

/// The thin wall the source states, in place of the solid body of `document`.
fn thin(body: Value) -> Result<Value, String> {
    let mut doc = document();
    doc["design"]["features"][2]["definition"]["operation"]["value"]["output"]["body"] = body;
    let _: cadmpeg_ir::design::ops::swept::Loft = serde_json::from_value(
        doc["design"]["features"][2]["definition"]["operation"]["value"].clone(),
    )
    .unwrap();
    operand(&doc)
}

fn length(value: f64) -> Value {
    json!({"kind":"literal","value":value})
}

fn one_side(side: &str) -> Value {
    json!({"kind":"one_side","value":{"value":length(2.0),"side":{"kind":side}}})
}

#[test]
fn a_thin_loft_keeps_its_wall() {
    for (corners, radius) in [
        (json!({"kind":"round","value":length(1.5)}), 1.5),
        (json!({"kind":"sharp"}), 0.0),
    ] {
        for side in ["left", "right"] {
            let row = thin(
                json!({"kind":"thin","thickness":one_side(side),"corner_round":corners.clone()}),
            )
            .unwrap();
            assert_eq!(row["solid"], true);
            assert_eq!(row["op"], "new_body");
            assert_eq!(
                row["wall"],
                json!({"thickness":2.0,"side":side,"inside_radius":radius})
            );
        }
    }
    // Unstated corners stay unstated, and a solid loft has no wall.
    let row = thin(json!({"kind":"thin","thickness":one_side("left")})).unwrap();
    assert_eq!(row["wall"], json!({"thickness":2.0,"side":"left"}));
    assert!(operand(&document()).unwrap().get("wall").is_none());
}

#[test]
fn a_thin_loft_without_one_stated_side_is_refused() {
    for (thickness, reason) in [
        (
            json!({"kind":"symmetric","value":length(2.0)}),
            "on both sides of the sections",
        ),
        (one_side("inside"), "not the left or right"),
        (
            json!({"kind":"one_side","value":{"value":length(2.0)}}),
            "side of the thin loft's wall is not stated",
        ),
        (
            json!({"kind":"one_side","value":{"side":{"kind":"left"}}}),
            "wall thickness is not stated",
        ),
    ] {
        let error = thin(json!({"kind":"thin","thickness":thickness})).unwrap_err();
        assert!(error.contains(reason), "{reason}: {error}");
    }
}

/// A circle around the origin split by a line, and what a pick of one part of it can state.
#[test]
fn a_section_that_states_its_boundary_curves_takes_the_one_region_they_fit() {
    use super::super::tests::{sketch_id, square_sketch};
    let (mut sketch, _) = square_sketch(1, 1);
    sketch["plane"]["resolved"]["origin"]["z"] = json!(4.0);
    let row = |id: &str, value: Value| {
        json!({"id":id,"sketch":sketch_id(1),"construction":false,
            "definition":{"kind":"free","value":value}})
    };
    let circle = |id: &str, radius: f64| {
        row(
            id,
            json!({"kind":"circle","value":{"center":{"u":0.0,"v":0.0},"radius":radius}}),
        )
    };
    let chord = row(
        "chord",
        json!({"kind":"line","value":{"start":{"u":-6.0,"v":1.0},"end":{"u":6.0,"v":1.0}}}),
    );
    let round = |radius: f64, z: f64| {
        json!({"kind":"circle","center":{"x":0.0,"y":0.0,"z":z},
            "axis":{"x":0.0,"y":0.0,"z":-1.0},"radius":radius})
    };
    let straight = json!({"kind":"line","origin":{"x":90.0,"y":1.0,"z":4.0},
        "direction":{"x":-1.0,"y":0.0,"z":0.0}});
    let run = |entities: Value, witness: Value| {
        let design = json!({"sketches":[sketch.clone()],"sketch_entities":entities});
        let sketches = Sketches::new(&design);
        sketches.witnessed_region(&sketch_id(1), &witness)
    };
    let rings = json!([circle("outer", 5.0), circle("inner", 2.0)]);
    let region = run(rings.clone(), json!({"curves":[round(2.0, 4.0)]}))
        .unwrap()
        .unwrap();
    assert_eq!(region["outer"][0]["entity"], "inner");
    assert_eq!(region["holes"], json!([]));
    let region = run(
        rings.clone(),
        json!({"curves":[round(2.0, 4.0), round(5.0, 4.0)]}),
    )
    .unwrap()
    .unwrap();
    assert_eq!(region["outer"][0]["entity"], "outer");
    assert_eq!(region["holes"][0][0]["entity"], "inner");
    // Another size, another plane, and the edge of a region without its hole.
    for curve in [round(3.0, 4.0), round(2.0, 4.5), round(5.0, 4.0)] {
        let reason = run(rings.clone(), json!({"curves":[curve]})).unwrap_err();
        assert!(reason.contains("fit no closed region"), "{reason}");
    }
    // Both parts of a split circle run along the same circle and line.
    let split = json!([circle("outer", 5.0), chord]);
    let curves = json!([round(5.0, 4.0), straight]);
    let reason = run(split.clone(), json!({"curves":curves})).unwrap_err();
    assert!(reason.contains("fit 2 closed regions"), "{reason}");
    let at = json!({"curves":curves,"point":{"x":0.0,"y":3.0,"z":4.0}});
    assert!(run(split, at).unwrap().is_some());
    // No curves at all, and one of another kind.
    assert_eq!(run(rings.clone(), json!({"curves":[]})), Ok(None));
    let reason = run(rings, json!({"curves":[{"kind":"nurbs"}]})).unwrap_err();
    assert!(reason.contains("not all lines and circles"), "{reason}");
}

/// A lofted flange as the Solid Edge reader states it, after another one that made the part's
/// only body: a join whose target is unread, a one-sided wall, round corners and two native
/// options.
#[test]
fn a_lofted_flange_joins_the_only_body_before_it() {
    let mut doc = document();
    let mut flange = doc["design"]["features"][2]["definition"]["operation"]["value"].clone();
    flange["output"] = json!({
        "body":{"kind":"thin","thickness":one_side("right"),
            "corner_round":{"kind":"round","value":length(3.0)}},
        "boolean":{"kind":"apply","op":{"kind":"join"},
            "targets":{"kind":"selected","at":{"kind":"input"},"picks":{"kind":"unread"}}}});
    flange["native_options"] = json!({
        "solidedge:neutral_factor":{"kind":"real","value":length(0.33)},
        "solidedge:lofted_flange_option_code":{"kind":"integer","value":{"kind":"literal","value":57}}});
    let literal = |state: bool| json!({"kind":"literal","value":state});
    doc["design"]["features"][2]["suppressed"] = literal(false);
    let mut first = doc["design"]["features"][2].clone();
    first["id"] = json!("first");
    first["definition"]["operation"]["value"] = flange.clone();
    first["definition"]["operation"]["value"]["output"]["boolean"] = json!({"kind":"new_body"});
    doc["design"]["features"][2]["definition"]["operation"]["value"] = flange.clone();
    doc["design"]["features"]
        .as_array_mut()
        .unwrap()
        .push(first);
    doc["design"]["containers"][0]["value"]["members"] = json!([
        {"kind":"feature","value":"a"},{"kind":"feature","value":"b"},
        {"kind":"feature","value":"first"},{"kind":"feature","value":"loft"}]);
    doc["design"]["evaluations"] = json!([]);
    for (index, sketch) in [(0, 1), (1, 2)] {
        doc["design"]["features"][index]["definition"]["operation"]["value"] =
            json!(format!("test:design:sketch#{sketch}"));
    }
    let settled = |doc: &Value| {
        let plan = Plan::new(&doc["design"]).unwrap();
        let mut doc = doc.clone();
        let output =
            &mut doc["design"]["features"][2]["definition"]["operation"]["value"]["output"];
        *output = settle_sole_body(output, "loft", &plan);
        operand(&doc)
    };
    let row = settled(&doc).unwrap();
    assert_eq!(row["op"], "join");
    assert_eq!(row["solid"], true);
    assert_eq!(
        row["wall"],
        json!({"thickness":2.0,"side":"right","inside_radius":3.0})
    );
    assert_eq!(row["native_option_names"].as_array().map(Vec::len), Some(2));
    // With no body before it, the unread target stays refused.
    doc["design"]["features"][3]["suppressed"] = literal(true);
    let refusal = settled(&doc).unwrap_err();
    assert!(refusal.contains("combination targets"), "{refusal}");
}

/// A document whose last section, or whose guide with `path`, is 3D sketch curves `picks`.
fn spatial(picks: Value, path: bool) -> Result<Value, String> {
    let doc = document();
    let design = &doc["design"];
    let sketches: Vec<Value> = ["b", "loft"]
        .iter()
        .enumerate()
        .map(|(n, owner)| json!({"id":format!("test:design:spatial-sketch#{n}"),"owner":owner}))
        .collect();
    let entities: Vec<Value> = [0, 0, 1]
        .iter()
        .enumerate()
        .map(|(n, sketch)| {
            json!({"id":format!("test:design:spatial-sketch-entity#{n}"),
                "sketch":format!("test:design:spatial-sketch#{sketch}")})
        })
        .collect();
    let projected = Sketches::new(design);
    let selections = Selections {
        input_after: None,
        own: &[],
        profile: &|_| Err("this document has no mapped profile".to_owned()),
        faces: &|_| Err("this document has no input topology".to_owned()),
        projected: &projected,
        sketches: &index(&sketches)?,
        entities: &index(&entities)?,
        positions: &BTreeMap::from([("a", 0), ("b", 1), ("loft", 2)]),
        consumer: 2,
    };
    selections.selection(
        &json!({"at":{"kind":"input"},"picks":{"kind":"named","value":picks}}),
        path,
    )
}

fn curve_pick(n: usize) -> Value {
    json!({"target":{"kind":"spatial_sketch_entity",
        "value":format!("test:design:spatial-sketch-entity#{n}")}})
}

#[test]
fn curves_of_one_3d_sketch_are_a_loft_section_or_rail() {
    let mut named = curve_pick(1);
    named["native"] = json!({"codec":"f3d","value":{"kind":"integers","value":[4]}});
    named["witness"] = json!({"curves":[]});
    for path in [false, true] {
        assert_eq!(
            spatial(json!([curve_pick(0), named]), path).unwrap(),
            json!({"kind":"spatial_sketch_curves","value":{
                "sketch":"test:design:spatial-sketch#0",
                "curves":["test:design:spatial-sketch-entity#0",
                    "test:design:spatial-sketch-entity#1"]}})
        );
    }
}

#[test]
fn a_3d_section_or_rail_that_is_not_one_earlier_sketch_is_refused() {
    let mut elsewhere = curve_pick(1);
    elsewhere["context"] = json!({});
    let planar = json!({"target":{"kind":"sketch","value":"test:design:sketch#1"}});
    for (picks, reason) in [
        (json!([curve_pick(0), curve_pick(0)]), "twice"),
        (json!([curve_pick(0), planar]), "mixes"),
        (json!([curve_pick(0), elsewhere]), "contexts"),
        (json!([curve_pick(2)]), "not available before"),
        (json!([curve_pick(7)]), "missing"),
    ] {
        for path in [false, true] {
            let refusal = spatial(picks.clone(), path).unwrap_err();
            assert!(refusal.contains(reason), "{refusal}");
        }
    }
}

#[test]
fn a_loft_settles_its_target_bodies_as_an_extrude_does() {
    use super::super::states::Touched;
    let pick = |n: u32| {
        json!({"target":{"kind":"native","value":{}},
            "native":{"codec":"f3d","value":{"kind":"integers","value":[n]}}})
    };
    let loft = |picks: Value| {
        json!({"output":{"body":{"kind":"solid"},"boolean":{"kind":"apply","op":{"kind":"join"},
            "targets":{"kind":"selected","at":{"kind":"input"},
                "picks":{"kind":"named","value":picks}}}}})
    };
    let settled = |picks: Value, changed: &[&str]| {
        let mut doc = document();
        let operation = loft(picks);
        doc["design"]["features"][2]["definition"]["operation"]["value"] = operation.clone();
        let mut plan = Plan::new(&doc["design"]).unwrap();
        plan.input_topologies = vec![json!({"id":"in","input_of":"loft","bodies":["a","b","c"]})];
        plan.touched_bodies.insert(
            "loft".into(),
            Ok(Touched {
                held: ["a", "b", "c"].map(str::to_owned).into(),
                changed: changed.iter().map(|id| (*id).to_owned()).collect(),
                gone: Vec::new(),
                made: Vec::new(),
            }),
        );
        scoped(&operation, "loft", &plan)
    };
    let (row, targets) = settled(json!([pick(1)]), &["b"]).unwrap();
    assert!(row["output"]["boolean"].get("targets").is_none());
    assert_eq!(
        targets.unwrap(),
        json!({"kind":"historical","value":{"state":"in","bodies":["b"]}})
    );
    // Every input body needs no list.
    let every = settled(json!([pick(1), pick(2), pick(3)]), &["a", "b", "c"]).unwrap();
    assert_eq!(every.1, None);
    // Two bodies changed for one pick: either could be the target.
    assert!(settled(json!([pick(1)]), &["a", "b"]).is_err());
}
