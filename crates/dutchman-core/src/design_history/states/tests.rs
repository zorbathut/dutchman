//! Tests of the bodies only a stored state holds, on synthetic CADIR built in code.

#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use cadmpeg_ir::CadIr;

use serde_json::{json, Value};

use super::{consumed_by, input_topology, made_by, topology};

use crate::design_history::stored_profile::tests::{block, together};
use crate::design_history::tests::{
    blind, construction, cut, datum, design_only, extrude, feature, feature_id, native, new_body,
    sketch_id, square_sketch, xyz,
};
use crate::Report;

const SCOPE: &str = "test:design:product-definition#1";

/// The unit cube's geometry with every id renamed, so that it is a body the final geometry
/// does not hold.
fn elsewhere(ir: &CadIr) -> Value {
    let text = serde_json::to_string(&ir.geometry).unwrap();
    serde_json::from_str(&text.replace("synthetic:cube:", "synthetic:earlier:")).unwrap()
}

/// An evaluation of the state after `feature` holding `records`.
fn state(n: u32, feature: u32, records: &Value) -> Value {
    json!({
        "id": format!("test:design:evaluation#{n}"), "scope": SCOPE, "status": "current",
        "of": {"kind": "state", "value": {"kind": "after",
            "value": {"kind": "feature", "value": feature_id(feature)}}},
        "content": {"base": {"kind": "empty"}, "delta": {"records": records, "removed": [],
            "names": [], "owners": {}, "members": {}, "instance_bodies": [], "poses": []}}
    })
}

/// The cube, then a cut of it, with the evaluations `evaluations` states.
fn history(evaluations: impl FnOnce(&Value, &Value) -> Vec<Value>) -> CadIr {
    let ir = design_only(
        vec![
            feature(1, "Base", extrude(1, Some(blind(5.0)), new_body())),
            feature(2, "Hole", extrude(2, Some(blind(2.0)), cut())),
        ],
        vec![square_sketch(1, 1), square_sketch(2, 2)],
        None,
    );
    let earlier = elsewhere(&ir);
    let mut nothing = earlier.clone();
    for arena in nothing.as_object_mut().unwrap().values_mut() {
        *arena = json!([]);
    }
    let mut wire = crate::ir_wire::to_value(&ir).unwrap();
    wire["design"]["evaluations"] = Value::Array(evaluations(&earlier, &nothing));
    crate::ir_wire::from_str(&wire.to_string()).unwrap()
}

#[test]
fn captured_tools_supplement_state_outputs_without_duplicating_bodies() {
    for distinct in [false, true] {
        let ir = history(|earlier, nothing| {
            let tool_records = if distinct {
                serde_json::from_str::<Value>(
                    &serde_json::to_string(earlier)
                        .unwrap()
                        .replace("synthetic:earlier:", "synthetic:tool:"),
                )
                .unwrap()
            } else {
                earlier.clone()
            };
            let mut tool = state(3, 1, &tool_records);
            tool["of"] = json!({"kind":"tool","value":feature_id(1)});
            vec![state(1, 1, earlier), state(2, 2, nothing), tool]
        });
        let made = made_by(&ir, &feature_id(1));
        assert_eq!(made.len(), if distinct { 2 } else { 1 }, "{made:?}");
        assert_eq!(made[0].id, "synthetic:earlier:body#0");
        for body in &made {
            let records = topology(&ir, body).unwrap();
            assert!(records
                .bodies
                .iter()
                .any(|record| record.id.as_str() == body.id));
            assert!(!records.faces.is_empty());
        }
        if distinct {
            assert_eq!(made[1].id, "synthetic:tool:body#0");
        } else {
            assert_eq!(made[0].evaluation, "test:design:evaluation#1");
        }
    }
}

#[test]
fn a_body_only_a_stored_state_holds_is_the_one_its_feature_made() {
    let ir = history(|earlier, nothing| vec![state(1, 1, earlier), state(2, 2, nothing)]);
    let made = made_by(&ir, &feature_id(1));
    assert_eq!(made.len(), 1, "{made:?}");
    assert_eq!(made[0].id, "synthetic:earlier:body#0");
    assert_eq!(made[0].state_of, None);
    // The second feature made nothing: its state holds no body.
    assert!(made_by(&ir, &feature_id(2)).is_empty());
}

/// Two bodies, the second made after a sketch and removed by a later cut.
fn second_body_after_a_sketch() -> (CadIr, String, String) {
    let ir = design_only(
        vec![
            feature(1, "Base", extrude(1, Some(blind(5.0)), new_body())),
            sketch_feature(2),
            feature(3, "Second", extrude(2, Some(blind(2.0)), new_body())),
            feature(4, "Hole", extrude(2, Some(blind(1.0)), cut())),
        ],
        vec![square_sketch(1, 1), square_sketch(2, 2)],
        None,
    );
    let first = serde_json::to_value(&ir.geometry).unwrap();
    let second = elsewhere(&ir);
    let mut both = first.clone();
    for (arena, rows) in both.as_object_mut().unwrap() {
        if let (Some(rows), Some(more)) = (rows.as_array_mut(), second[arena].as_array()) {
            rows.extend(more.iter().cloned());
        }
    }
    let mut wire = crate::ir_wire::to_value(&ir).unwrap();
    // No state is stored after the sketch, as in a file that stores one per solid step.
    wire["design"]["evaluations"] =
        json!([state(1, 1, &first), state(2, 3, &both), state(3, 4, &first)]);
    (
        crate::ir_wire::from_str(&wire.to_string()).unwrap(),
        "synthetic:cube:body#0".to_owned(),
        "synthetic:earlier:body#0".to_owned(),
    )
}

#[test]
fn a_step_after_a_sketch_makes_only_the_bodies_the_step_before_the_sketch_did_not_leave() {
    let (ir, first, second) = second_body_after_a_sketch();
    let made: Vec<String> = made_by(&ir, &feature_id(3))
        .into_iter()
        .map(|body| body.id)
        .collect();
    assert_eq!(made, std::slice::from_ref(&second));
    let index = super::StateIndex::new(&ir);
    assert_eq!(index.new_bodies(&feature_id(3)), Some(vec![second]));
    assert_eq!(index.final_outputs(&feature_id(1)), [first]);
    assert!(index.final_outputs(&feature_id(3)).is_empty());
}

#[test]
fn a_first_step_after_a_sketch_makes_only_what_the_state_at_the_start_does_not_hold() {
    // A component's history can begin while the model already holds another body.
    let ir = design_only(
        vec![
            sketch_feature(1),
            feature(2, "Block", extrude(1, Some(blind(5.0)), new_body())),
        ],
        vec![square_sketch(1, 1)],
        None,
    );
    let already = elsewhere(&ir);
    let added: Value = serde_json::from_str(
        &already
            .to_string()
            .replace("synthetic:earlier:", "synthetic:added:"),
    )
    .unwrap();
    let mut both = already.clone();
    for (arena, rows) in both.as_object_mut().unwrap() {
        if let (Some(rows), Some(more)) = (rows.as_array_mut(), added[arena].as_array()) {
            rows.extend(more.iter().cloned());
        }
    }
    let root = ir.design.scopes[0].roots[0].as_str().to_owned();
    let mut start = state(1, 2, &already);
    start["of"]["value"] = json!({"kind":"start","value":root});
    let mut wire = crate::ir_wire::to_value(&ir).unwrap();
    wire["design"]["evaluations"] = json!([start, state(2, 2, &both)]);
    let ir = crate::ir_wire::from_str(&wire.to_string()).unwrap();

    let made: Vec<String> = made_by(&ir, &feature_id(2))
        .into_iter()
        .map(|body| body.id)
        .collect();
    assert_eq!(made, ["synthetic:added:body#0"]);
    let index = super::StateIndex::new(&ir);
    assert_eq!(
        index.new_bodies(&feature_id(2)),
        Some(vec!["synthetic:added:body#0".to_owned()])
    );
}

#[test]
fn a_step_that_only_takes_bodies_out_of_the_model_shows_which() {
    let (ir, _, second) = second_body_after_a_sketch();
    let index = super::StateIndex::new(&ir);
    assert_eq!(index.removed_bodies(&feature_id(4)), Some(vec![second]));
    // The other two steps each add a body.
    assert_eq!(index.removed_bodies(&feature_id(3)), None);
    assert_eq!(index.removed_bodies(&feature_id(1)), None);
}

#[test]
fn the_current_model_is_the_state_after_the_last_step_of_a_part() {
    let (ir, _, second) = second_body_after_a_sketch();
    let mut wire = crate::ir_wire::to_value(&ir).unwrap();
    wire["design"]["evaluations"].as_array_mut().unwrap().pop();
    wire["design"]["scopes"][0]["current"] = json!([{
        "at":{"kind":"after","value":{"kind":"feature","value":feature_id(4)}},
        "bodies":["synthetic:cube:body#0"],"poses":[],"status":"current"}]);
    let ir = crate::ir_wire::from_str(&wire.to_string()).unwrap();
    let index = super::StateIndex::new(&ir);
    assert_eq!(
        index.removed_bodies(&feature_id(4)),
        Some(vec![second.clone()])
    );
    let touched = index.touched_bodies(&feature_id(4)).unwrap();
    assert_eq!(touched.gone, [second]);
    assert!(touched.made.is_empty());
}

#[test]
fn a_body_the_state_before_a_feature_holds_and_after_it_does_not_is_consumed_by_it() {
    let ir = history(|earlier, nothing| vec![state(1, 1, earlier), state(2, 2, nothing)]);
    let consumed = consumed_by(&ir, &feature_id(2));
    assert_eq!(consumed.len(), 1, "{consumed:?}");
    assert_eq!(consumed[0].id, "synthetic:earlier:body#0");
    assert!(consumed_by(&ir, &feature_id(1)).is_empty());
    let records = topology(&ir, &consumed[0]).unwrap();
    assert_eq!(records.bodies.len(), 1);
    assert_eq!(records.bodies[0].id.as_str(), "synthetic:earlier:body#0");
    assert!(!records.faces.is_empty());
}

#[test]
fn no_stored_state_means_no_history_body() {
    let ir = history(|_, _| Vec::new());
    assert!(made_by(&ir, &feature_id(1)).is_empty());
    assert!(consumed_by(&ir, &feature_id(2)).is_empty());
    // Only the state after the consumer is stored: nothing says what it consumed.
    let ir = history(|_, nothing| vec![state(2, 2, nothing)]);
    assert!(consumed_by(&ir, &feature_id(2)).is_empty());
    assert!(made_by(&ir, &feature_id(3)).is_empty());
}

#[test]
fn the_earlier_state_of_a_body_the_final_geometry_still_holds_is_kept_only_when_it_differs() {
    // The same body, the same faces: nothing to keep.
    let same = history(|_, _| Vec::new());
    let geometry = serde_json::to_value(&same.geometry).unwrap();
    let ir = history(|_, nothing| vec![state(1, 1, &geometry), state(2, 2, nothing)]);
    assert!(made_by(&ir, &feature_id(1)).is_empty());
    // The same body with one face fewer: the state a later feature changed.
    let mut fewer = geometry.clone();
    fewer["faces"].as_array_mut().unwrap().pop();
    let ir = history(|_, nothing| vec![state(1, 1, &fewer), state(2, 2, nothing)]);
    let made = made_by(&ir, &feature_id(1));
    assert_eq!(made.len(), 1, "{made:?}");
    assert_eq!(made[0].state_of.as_deref(), Some("synthetic:cube:body#0"));
}

#[test]
fn the_input_topology_of_a_feature_is_the_state_stored_before_it() {
    let ir = history(|earlier, nothing| vec![state(1, 1, earlier), state(2, 2, nothing)]);
    let input = input_topology(&ir, &feature_id(2)).unwrap();
    assert_eq!(input["input_of"], feature_id(2));
    assert_eq!(input["faces"].as_array().unwrap().len(), 6, "{input}");
    assert_eq!(input["edges"].as_array().unwrap().len(), 12);
    let samples = input["edge_geometry"].as_array().unwrap();
    assert_eq!(samples.len(), 12);
    // Each cube edge borders two faces.
    assert!(samples
        .iter()
        .all(|sample| sample["faces"].as_array().unwrap().len() == 2));
    // And names the vertex at each end, apart on an open edge.
    assert!(samples.iter().all(|sample| {
        sample["ends_vertices"]["start"].is_string()
            && sample["ends_vertices"]["start"] != sample["ends_vertices"]["end"]
    }));
    let view = crate::ir_wire::to_value(&ir).unwrap();
    // What proves a shell's side stays in the plan; the written design does not state it.
    let mut written = input.clone();
    let proof = written.as_object_mut().unwrap().remove("shell_complete");
    assert_eq!(proof, Some(json!(true)));
    let mut unshared = view.clone();
    crate::state_parts::unshare(&mut unshared);
    assert_eq!(
        unshared["model"]["feature_input_topologies"],
        json!([written])
    );
    let again = crate::ir_wire::from_value(view).unwrap();
    assert_eq!(
        input_topology(&again, &feature_id(2)),
        input_topology(&ir, &feature_id(2))
    );
    // The first feature has no stored state before it.
    assert!(input_topology(&ir, &feature_id(1)).is_none());
}

#[test]
fn final_outputs_bind_only_bodies_first_appearing_after_the_feature() {
    let mut ir = history(|_, _| Vec::new());
    let geometry = serde_json::to_value(&ir.geometry).unwrap();
    let mut wire = crate::ir_wire::to_value(&ir).unwrap();
    wire["design"]["evaluations"] = json!([state(1, 1, &geometry), state(2, 2, &geometry)]);
    ir = crate::ir_wire::from_value(wire).unwrap();
    assert_eq!(
        super::final_outputs(&ir, &feature_id(1)),
        vec!["synthetic:cube:body#0"]
    );
    assert!(super::final_outputs(&ir, &feature_id(2)).is_empty());
    let mut report = crate::Report::default();
    let (rows, _) = crate::design_history::project(&ir, &mut report).unwrap();
    assert_eq!(
        rows["features"][1]["outputs"],
        json!(["synthetic:cube:body#0"])
    );
    assert!(!report
        .losses()
        .iter()
        .any(|loss| loss.code.as_deref() == Some(crate::design_history::CODE_UNBOUND_PARTS)));
}

#[test]
fn indexed_outputs_match_stored_state_bindings() {
    let base = history(|_, _| Vec::new());
    let geometry = serde_json::to_value(&base.geometry).unwrap();
    let ir = history(|_, nothing| vec![state(1, 1, &geometry), state(2, 2, nothing)]);
    let index = super::OutputIndex::new(&ir);
    for id in [feature_id(1), feature_id(2), feature_id(99)] {
        assert_eq!(
            index.final_outputs(&ir, &id),
            super::final_outputs(&ir, &id)
        );
    }
}

#[test]
fn indexed_output_positions_scale_without_changing_order() {
    let ir = design_only(
        (1..=2_000)
            .map(|n| feature(n, "Base", extrude(1, Some(blind(5.0)), new_body())))
            .collect(),
        vec![square_sketch(1, 1)],
        None,
    );
    let index = super::OutputIndex::new(&ir);
    assert_eq!(index.places.len(), 2_000);
    // Check every position against the previous feature, without quadratic reference scans.
    for n in 2..=2_000 {
        let previous = index.places.get(&feature_id(n - 1)).unwrap();
        let current = index.places.get(&feature_id(n)).unwrap();
        assert_eq!(current.before, previous.after);
        assert!(index.final_outputs(&ir, &feature_id(n)).is_empty());
        assert!(index.named_outputs(&feature_id(n)).is_empty());
    }
}

#[test]
fn feature_and_body_reads_share_one_resolution_per_evaluation() {
    let ir = history(|earlier, nothing| vec![state(1, 1, earlier), state(2, 2, nothing)]);
    let index = super::StateIndex::new(&ir);
    let made = index.made_by(&feature_id(1));
    assert_eq!(made, made_by(&ir, &feature_id(1)));
    assert_eq!(
        index.consumed_by(&feature_id(2)),
        consumed_by(&ir, &feature_id(2))
    );
    assert_eq!(index.topology(&made[0]), topology(&ir, &made[0]));
    let first = index.records("test:design:evaluation#1").unwrap();
    let second = index.records("test:design:evaluation#1").unwrap();
    assert!(std::rc::Rc::ptr_eq(&first, &second));
    assert_eq!(index.resolved.borrow().len(), 2);
}

#[test]
fn evaluation_lookup_visits_only_the_requested_position_at_scale() {
    let ir = history(|_, _| Vec::new());
    let scope = ir.design.scopes.first().unwrap();
    let records = serde_json::to_value(cadmpeg_ir::document::Topology::default()).unwrap();
    for n in [64, 256, 1024] {
        let evaluations: Vec<cadmpeg_ir::design::evaluation::Evaluation> = (1..=n)
            .map(|i| serde_json::from_value(state(i, i, &records)).unwrap())
            .collect();
        let index = super::Evaluations::new(&evaluations);
        // Reverse order makes a whole-document scan examine a quadratic number
        // of candidates. Repeated reads model several picks of each feature.
        for i in (1..=n).rev() {
            let position = cadmpeg_ir::design::refs::Position::After(
                cadmpeg_ir::design::refs::Member::Feature(
                    serde_json::from_value(json!(feature_id(i))).unwrap(),
                ),
            );
            for _ in 0..4 {
                let found = index.at(scope, &position).unwrap();
                assert_eq!(found.id.as_str(), format!("test:design:evaluation#{i}"));
                assert!(std::ptr::eq(
                    found,
                    *index.ids.get(found.id.as_str()).unwrap()
                ));
            }
        }
        assert_eq!(index.visited.get(), n as usize * 4);
    }
}

#[test]
fn evaluation_indexes_keep_the_first_matching_duplicate() {
    let ir = history(|_, _| Vec::new());
    let scope = ir.design.scopes.first().unwrap();
    let records = serde_json::to_value(cadmpeg_ir::document::Topology::default()).unwrap();
    let mut no_content = state(1, 1, &records);
    no_content.as_object_mut().unwrap().remove("content");
    let evaluations = vec![
        serde_json::from_value(no_content).unwrap(),
        serde_json::from_value(state(1, 1, &records)).unwrap(),
        serde_json::from_value(state(2, 1, &records)).unwrap(),
    ];
    let index = super::Evaluations::new(&evaluations);
    let position =
        cadmpeg_ir::design::refs::Position::After(cadmpeg_ir::design::refs::Member::Feature(
            serde_json::from_value(json!(feature_id(1))).unwrap(),
        ));
    assert!(std::ptr::eq(
        index.at(scope, &position).unwrap(),
        &evaluations[1]
    ));
    assert!(std::ptr::eq(
        *index.ids.get("test:design:evaluation#1").unwrap(),
        &evaluations[0]
    ));
}

#[test]
fn historical_output_bindings_require_the_producers_stored_geometry() {
    for captured in [false, true] {
        let ir = history(|earlier, nothing| {
            if captured {
                vec![state(1, 1, earlier), state(2, 2, nothing)]
            } else {
                Vec::new()
            }
        });
        let mut wire = serde_json::to_value(&ir).unwrap();
        wire["design"]["names"] = json!([[{"kind":"body","value":"synthetic:earlier:body#0"},
            {"name":{"kind":"generated","value":{"kind":"body","feature":feature_id(1),"role":{"kind":"body"}}}}]]);
        let ir = crate::ir_wire::from_value(wire).unwrap();
        let (rows, _) = crate::design_history::project(&ir, &mut crate::Report::default()).unwrap();
        let base = rows["features"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"] == feature_id(1))
            .unwrap();
        assert_eq!(
            base["outputs"],
            if captured {
                json!(["synthetic:earlier:body#0"])
            } else {
                json!([])
            }
        );
    }
}

/// The Base Feature's evaluation is in one stream/scope; the blend and an
/// intervening unevaluated feature are in another. Only the global order connects them.
fn cross_stream_blend() -> Value {
    let ir = crate::design_history::tests::two_scopes(
        vec![
            feature(1, "Base", extrude(1, Some(blind(5.0)), new_body())),
            feature(
                2,
                "Unevaluated",
                crate::design_history::tests::native("test:edit"),
            ),
            feature(
                3,
                "Fillet",
                json!({"kind":"fillet","value":{
                "sets":[{"kind":"edges","edges":{"at":{"kind":"input"},
                    "picks":{"kind":"named","value":[{"target":{"kind":"feature_result","value":feature_id(1)},
                        "resolved":[{"kind":"edge","value":"synthetic:earlier:edge#0"}]}]}},
                    "section":{"size":{"kind":"radius","value":{"kind":"literal","value":1.0}}},
                    "hold":[null,null]}],
                "controls":{"corners":[],"limits":[],"transitions":[]},
                "native_options":{},"source_settings":{}}}),
            ),
        ],
        vec![square_sketch(1, 1)],
        &[2, 3],
    );
    let records = elsewhere(&ir);
    let edge = records["edges"][0]["id"].clone();
    let mut wire = crate::ir_wire::to_value(&ir).unwrap();
    wire["design"]["features"][2]["definition"]["operation"]["value"]["sets"][0]["edges"]
        ["picks"]["value"][0]["resolved"][0]["value"] = edge;
    wire["design"]["evaluations"] = json!([state(1, 1, &records)]);
    wire
}

fn projected_blend(wire: Value) -> Value {
    let ir = crate::ir_wire::from_value(wire).unwrap();
    let (rows, _) = crate::design_history::project(&ir, &mut crate::Report::default()).unwrap();
    rows["features"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == feature_id(3))
        .unwrap()["definition"]["value"]
        .clone()
}

#[test]
fn blend_input_uses_the_nearest_global_evaluation_across_streams() {
    let wire = cross_stream_blend();
    let edge =
        wire["design"]["evaluations"][0]["content"]["delta"]["records"]["edges"][0]["id"].clone();
    let operation = projected_blend(wire.clone());
    assert_eq!(operation["kind"], "fillet", "{operation}");
    assert_eq!(
        operation["value"]["groups"][0]["edges"]["value"]["edges"],
        json!([edge])
    );
    // An evaluation at or after the consumer cannot supply its input, even if it
    // contains exactly the requested ids.
    let mut only_later = wire.clone();
    only_later["design"]["evaluations"][0]["of"]["value"]["value"]["value"] = json!(feature_id(3));
    only_later["design"]["evaluations"][0]["scope"] = json!("test:design:product-definition#2");
    assert_unresolved_blend(projected_blend(only_later));
    let mut missing_ids = wire.clone();
    missing_ids["design"]["features"][2]["definition"]["operation"]["value"]["sets"][0]["edges"]
        ["picks"]["value"][0]["resolved"][0]["value"] = json!("test:brep:edge#missing");
    assert_unresolved_blend(projected_blend(missing_ids));
    // A newer evaluated boundary supersedes the old one. Never search farther
    // back just to find ids that are absent from the nearest state.
    let mut nearer = wire;
    let geometry =
        serde_json::to_value(cadmpeg_ir::examples::unit_cube().unwrap().geometry).unwrap();
    let mut evaluation = state(2, 2, &geometry);
    evaluation["scope"] = json!("test:design:product-definition#2");
    nearer["design"]["evaluations"]
        .as_array_mut()
        .unwrap()
        .push(evaluation);
    assert_unresolved_blend(projected_blend(nearer));
}

#[test]
fn an_input_state_is_never_another_scopes_when_the_scope_states_its_own() {
    let mut wire = cross_stream_blend();
    let geometry =
        serde_json::to_value(cadmpeg_ir::examples::unit_cube().unwrap().geometry).unwrap();
    // The second scope states only the result of the step that needs an input.
    let mut result = state(2, 3, &geometry);
    result["scope"] = json!("test:design:product-definition#2");
    wire["design"]["evaluations"]
        .as_array_mut()
        .unwrap()
        .push(result);
    let ir = crate::ir_wire::from_value(wire).unwrap();
    assert!(input_topology(&ir, &feature_id(3)).is_none());
}

#[test]
fn pinned_capture_cannot_supply_a_body_before_its_new_body_extrude() {
    let ir = history(|_, _| Vec::new());
    let mut wire = crate::ir_wire::to_value(&ir).unwrap();
    let geometry = serde_json::to_value(&ir.geometry).unwrap();
    let root = wire["design"]["scopes"][0]["roots"][0].clone();
    let body = geometry["bodies"][0]["id"].clone();
    wire["design"]["names"] = json!([[{"kind":"body","value":body},
        {"name":{"kind":"generated","value":{"kind":"body","feature":feature_id(1),
        "role":{"kind":"body"},"index":0}}}]]);
    let mut captured = state(77, 1, &geometry);
    captured["of"]["value"] = json!({"kind":"start","value":root});
    wire["design"]["evaluations"] = json!([captured]);
    let early = crate::ir_wire::from_value(wire.clone()).unwrap();
    let at = json!({"kind":"pinned","value":{"kind":"start","value":root}});
    assert!(super::StateIndex::new(&early)
        .pinned_input_topology(&feature_id(2), &at)
        .is_none());

    // The identical geometry is admissible once its producer has executed.
    let at = json!({"kind":"pinned","value":{"kind":"after","value":{"kind":"feature","value":feature_id(1)}}});
    wire["design"]["evaluations"][0]["of"]["value"] = at["value"].clone();
    let after = crate::ir_wire::from_value(wire).unwrap();
    assert!(super::StateIndex::new(&after)
        .pinned_input_topology(&feature_id(2), &at)
        .is_some());
}

#[test]
fn pinned_blend_input_honors_the_exact_position_without_fallback() {
    let mut wire = cross_stream_blend();
    let at = json!({"kind":"pinned","value":{"kind":"after","value":{"kind":"feature","value":feature_id(1)}}});
    wire["design"]["features"][2]["definition"]["operation"]["value"]["sets"][0]["edges"]["at"] =
        at;
    let geometry =
        serde_json::to_value(cadmpeg_ir::examples::unit_cube().unwrap().geometry).unwrap();
    let mut evaluation = state(2, 2, &geometry);
    evaluation["scope"] = json!("test:design:product-definition#2");
    wire["design"]["evaluations"]
        .as_array_mut()
        .unwrap()
        .push(evaluation);
    assert_eq!(projected_blend(wire.clone())["kind"], "fillet");
    // The pin exists, but its geometry has none of the requested ids.
    wire["design"]["features"][2]["definition"]["operation"]["value"]["sets"][0]["edges"]["at"]
        ["value"]["value"]["value"] = json!(feature_id(2));
    assert_unresolved_blend(projected_blend(wire.clone()));
    // Removing the pinned evaluation must not fall back to the older Base Feature.
    wire["design"]["evaluations"].as_array_mut().unwrap().pop();
    assert_unresolved_blend(projected_blend(wire));
}

#[test]
fn blend_input_refuses_ambiguous_boundaries_and_future_pins() {
    let wire = cross_stream_blend();
    let mut ambiguous = wire.clone();
    let mut duplicate = ambiguous["design"]["evaluations"][0].clone();
    duplicate["id"] = json!("test:design:evaluation#2");
    ambiguous["design"]["evaluations"]
        .as_array_mut()
        .unwrap()
        .push(duplicate);
    assert_unresolved_blend(projected_blend(ambiguous.clone()));

    let at = json!({"kind":"pinned","value":{"kind":"after","value":{"kind":"feature","value":feature_id(1)}}});
    ambiguous["design"]["features"][2]["definition"]["operation"]["value"]["sets"][0]["edges"]
        ["at"] = at.clone();
    assert_unresolved_blend(projected_blend(ambiguous));

    let mut future = wire;
    future["design"]["features"][2]["definition"]["operation"]["value"]["sets"][0]["edges"]["at"] =
        at;
    future["design"]["features"][2]["definition"]["operation"]["value"]["sets"][0]["edges"]["at"]
        ["value"]["value"]["value"] = json!(feature_id(3));
    future["design"]["evaluations"][0]["of"]["value"]["value"]["value"] = json!(feature_id(3));
    future["design"]["evaluations"][0]["scope"] = json!("test:design:product-definition#2");
    assert_unresolved_blend(projected_blend(future));
}

#[test]
fn current_base_delta_samples_unranged_line_edges_for_bounded_blends() {
    let mut wire = cross_stream_blend();
    let mut records =
        serde_json::to_value(cadmpeg_ir::examples::unit_cube().unwrap().geometry).unwrap();
    // SolidWorks evaluation deltas retain curve carriers and endpoint vertices,
    // but omit parameter intervals. Keep the face loops and coedge adjacency.
    for edge in records["edges"].as_array_mut().unwrap() {
        let curve = edge["carrier"]["curve"].clone();
        edge["carrier"] = json!({"curve":curve});
    }
    let edge = records["edges"][0]["id"].clone();
    let mut evaluation = state(1, 1, &records);
    evaluation["content"]["base"] = json!({"kind":"current","value":{
        "kind":"after","value":{"kind":"feature","value":feature_id(1)}}});
    wire["design"]["evaluations"] = json!([evaluation]);
    // Declare which history position the scope's current geometry represents.
    wire["design"]["scopes"][0]["current"] = json!([{
        "at":{"kind":"after","value":{"kind":"feature","value":feature_id(1)}},
        "bodies":["synthetic:cube:body#0"],"poses":[],"status":"current"}]);
    let ir = crate::ir_wire::from_str(&wire.to_string()).unwrap();
    let evaluation = ir.design.evaluations.first().unwrap();
    let resolved = ir.resolved_evaluation_state(
        &evaluation.id,
        &cadmpeg_core::decode::ResourceLimits::default(),
    );
    assert!(resolved.is_ok(), "{resolved:?}");
    let input = input_topology(&ir, &feature_id(3)).unwrap();
    assert_eq!(input["edge_geometry"].as_array().unwrap().len(), 12);
    let chosen = input["edge_geometry"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["edge"] == edge)
        .unwrap();
    assert_eq!(chosen["faces"].as_array().unwrap().len(), 2);
    let face_name = |i: usize| {
        json!({"kind":"generated","value":{
        "kind":"face","feature":feature_id(1),"role":{"kind":"side"},
        "generator":{"kind":"sketch_entity","value":format!("test:sketch:entity#{i}")}}})
    };
    let faces = records["faces"].as_array().unwrap();
    let names: Vec<_> = faces
        .iter()
        .enumerate()
        .map(|(i, f)| json!([{"kind":"face","value":f["id"]},{"name":face_name(i)}]))
        .collect();
    wire["design"]["evaluations"][0]["content"]["delta"]["names"] = json!(names);
    let beside = chosen["faces"].as_array().unwrap();
    let adjacent: Vec<_> = faces
        .iter()
        .enumerate()
        .filter(|(_, f)| beside.contains(&f["id"]))
        .map(|(i, _)| face_name(i))
        .collect();
    let ends: Vec<_> = faces
        .iter()
        .enumerate()
        .filter(|(_, f)| !beside.contains(&f["id"]))
        .take(2)
        .map(|(i, _)| face_name(i))
        .collect();
    wire["design"]["features"][2]["definition"]["operation"]["value"]["sets"][0]["edges"]
        ["picks"]["value"][0] = json!({"target":{"kind":"entity","value":{"kind":"bounded","value":{"faces":adjacent,"ends":ends}}},
            "resolved":[{"kind":"edge","value":edge}]});
    let projected = projected_blend(wire);
    assert_eq!(projected["kind"], "fillet", "{projected}");
    assert_eq!(
        projected["value"]["groups"][0]["edges"]["kind"],
        "historical"
    );
}

#[test]
fn input_topology_keeps_native_only_edge_names() {
    let native = json!({"codec":"synthetic","value":{"kind":"text","value":"edge pick"}});
    let ir = history(|earlier, nothing| {
        let mut before = state(1, 1, earlier);
        let edge = earlier["edges"][0]["id"].clone();
        before["content"]["delta"]["names"] = json!([
            [{"kind":"edge","value":edge}, {"native":native}]
        ]);
        vec![before, state(2, 2, nothing)]
    });
    let input = input_topology(&ir, &feature_id(2)).unwrap();
    let rows = input["entity_names"].as_array().unwrap();
    assert!(rows.iter().any(|row| row["native"] == native));
}

#[test]
fn every_input_topology_consumer_requests_the_recorded_previous_state() {
    // Synthetic CADIR supplies the same recorded cube to each consumer. Operation
    // payloads are irrelevant to admission, so vary only the projected kind here.
    let ir = history(|earlier, nothing| vec![state(1, 1, earlier), state(2, 2, nothing)]);
    for kind in [
        "datum",
        "extrude",
        "sweep",
        "loft",
        "revolve",
        "hole",
        "fillet",
        "chamfer",
        "shell",
        "draft",
        "offset",
        "sheet_metal",
        "move_faces",
        "delete_faces",
        "replace_faces",
        "split",
        "pattern",
    ] {
        let mut wire = crate::ir_wire::to_value(&ir).unwrap();
        wire["design"]["features"][1]["definition"]["operation"]["kind"] = json!(kind);
        let plan = crate::design_history::Plan::new(&wire["design"]).unwrap();
        assert!(plan.reads_input_topology(&feature_id(2)), "{kind}");
        let index = super::StateIndex::new(&ir);
        let input = if kind == "pattern" {
            index.input_bodies(&feature_id(2))
        } else {
            index.input_topology(&feature_id(2))
        }
        .unwrap();
        assert_eq!(
            input["bodies"],
            json!(["synthetic:earlier:body#0"]),
            "{kind}"
        );
    }
}

#[test]
fn replace_faces_uses_the_previous_recorded_state_and_refuses_two_candidates() {
    for ambiguous in [false, true] {
        let mut ir = history(|earlier, nothing| {
            let mut evaluations = vec![state(1, 1, earlier), state(2, 2, nothing)];
            if ambiguous {
                evaluations.push(state(3, 1, earlier));
            }
            evaluations
        });
        let unambiguous =
            history(|earlier, nothing| vec![state(1, 1, earlier), state(2, 2, nothing)]);
        let face = input_topology(&unambiguous, &feature_id(2)).unwrap()["faces"][0].clone();
        let faces = json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[{
            "target":{"kind":"entity","value":{"kind":"generated","value":{
                "kind":"face","feature":feature_id(1)}}},"resolved":[{"kind":"face","value":face}]
        }]}});
        let mut wire = crate::ir_wire::to_value(&ir).unwrap();
        wire["design"]["features"][1]["definition"]["operation"] = json!({
            "kind":"replace_faces","value":{"faces":faces,"replacement":faces,"native_options":{},"source_settings":{}}
        });
        ir = crate::ir_wire::from_value(wire).unwrap();
        let mut report = crate::Report::default();
        let (rows, _) = crate::design_history::project(&ir, &mut report).unwrap();
        let inputs = rows["feature_input_topologies"].as_array().unwrap();
        assert_eq!(inputs.len(), usize::from(!ambiguous), "{rows}");
        let wire = crate::ir_wire::to_value(&ir).unwrap();
        let mut plan = crate::design_history::Plan::new(&wire["design"]).unwrap();
        plan.input_topologies = inputs
            .iter()
            .map(|row| crate::state_parts::whole(&rows, row).into_owned())
            .collect();
        let result = crate::design_history::body::historical(Some(&faces), &feature_id(2), &plan);
        if ambiguous {
            assert_eq!(result.unwrap_err(), "its input topology is missing");
        } else {
            assert_eq!(result.unwrap()["value"]["faces"], json!([face]));
        }
    }
}

#[test]
fn unread_join_uses_one_changed_body_in_adjacent_cadir_states() {
    // Synthetic cube topology only. A retained face and an added face witness
    // the joined body; an independent renamed cube must remain untouched.
    for (two_bodies, touch_both) in [(false, false), (true, false), (true, true)] {
        let ir = history(|earlier, _| {
            let mut before = earlier.clone();
            if two_bodies {
                let second: Value = serde_json::from_str(
                    &earlier
                        .to_string()
                        .replace("synthetic:earlier:", "synthetic:second:"),
                )
                .unwrap();
                for (arena, rows) in second.as_object().unwrap() {
                    before[arena]
                        .as_array_mut()
                        .unwrap()
                        .extend(rows.as_array().unwrap().clone());
                }
            }
            let mut after = before.clone();
            let faces = after["faces"].as_array_mut().unwrap();
            let mut added = faces[0].clone();
            added["id"] = json!("synthetic:joined:face#1");
            faces.push(added);
            if touch_both {
                let mut added = faces
                    .iter()
                    .find(|face| {
                        face["id"]
                            .as_str()
                            .unwrap()
                            .starts_with("synthetic:second:")
                    })
                    .unwrap()
                    .clone();
                added["id"] = json!("synthetic:joined:face#2");
                faces.push(added);
            }
            vec![state(1, 1, &before), state(2, 2, &after)]
        });
        let target = super::StateIndex::new(&ir).unique_join(&feature_id(2));
        let mut wire = crate::ir_wire::to_value(&ir).unwrap();
        wire["design"]["features"][1]["definition"]["operation"]["value"]["output"] = json!({"body":{"kind":"solid"},"boolean":{"kind":"apply",
                "op":{"kind":"join"},"targets":{"kind":"selected","at":{"kind":"input"},
                "picks":{"kind":"unread"}}}});
        let mut plan = crate::design_history::Plan::new(&wire["design"]).unwrap();
        crate::design_history::state_pass::read(
            &mut plan,
            &super::StateIndex::new(&ir),
            &std::collections::BTreeSet::new(),
        );
        assert_eq!(plan.proven_joins.get(&feature_id(2)), target.as_ref());
        assert_eq!(
            target.as_deref(),
            if touch_both {
                None
            } else {
                Some("synthetic:earlier:body#0")
            }
        );
    }
}

/// A cube feature, `between` members that leave the bodies as they are, then a cut. The state
/// after the cube is stored; the cut is the last feature.
fn input_after_of_cut_after(between: Vec<Value>) -> Option<String> {
    let consumer = between.len() as u32 + 2;
    let mut features = vec![feature(1, "Base", extrude(1, Some(blind(5.0)), new_body()))];
    features.extend(between);
    features.push(feature(
        consumer,
        "Hole",
        extrude(2, Some(blind(2.0)), cut()),
    ));
    let ir = design_only(
        features,
        vec![square_sketch(1, 1), square_sketch(2, consumer)],
        None,
    );
    let earlier = elsewhere(&ir);
    let mut wire = crate::ir_wire::to_value(&ir).unwrap();
    wire["design"]["evaluations"] = json!([state(1, 1, &earlier)]);
    let ir = crate::ir_wire::from_str(&wire.to_string()).unwrap();
    let input = input_topology(&ir, &feature_id(consumer)).unwrap();
    input["input_after"].as_str().map(str::to_owned)
}

fn sketch_feature(n: u32) -> Value {
    feature(
        n,
        "Section",
        json!({"kind": "sketch", "value": sketch_id(2)}),
    )
}

fn plane_feature(n: u32) -> Value {
    let plane = construction(
        json!({"origin": xyz([0.0; 3]), "normal": xyz([0.0, 0.0, 1.0]),
        "x_axis": xyz([1.0, 0.0, 0.0])}),
    );
    datum(n, "Plane", "plane", plane)
}

#[test]
fn input_after_names_the_feature_right_before_the_consumer() {
    assert_eq!(input_after_of_cut_after(Vec::new()), Some(feature_id(1)));
}

#[test]
fn input_after_skips_a_sketch_between_the_feature_and_the_consumer() {
    assert_eq!(
        input_after_of_cut_after(vec![sketch_feature(2)]),
        Some(feature_id(1))
    );
}

#[test]
fn input_after_skips_planes_and_sketches_between_the_feature_and_the_consumer() {
    assert_eq!(
        input_after_of_cut_after(vec![plane_feature(2), sketch_feature(3)]),
        Some(feature_id(1))
    );
}

#[test]
fn input_after_is_unset_when_only_sketches_come_before_the_consumer() {
    // The state stored after the cube is not this feature's input: nothing precedes it.
    let ir = design_only(
        vec![
            sketch_feature(1),
            feature(2, "Hole", extrude(2, Some(blind(2.0)), cut())),
        ],
        vec![square_sketch(2, 1)],
        None,
    );
    let earlier = elsewhere(&ir);
    let mut wire = crate::ir_wire::to_value(&ir).unwrap();
    wire["design"]["evaluations"] = json!([state(1, 1, &earlier)]);
    let ir = crate::ir_wire::from_str(&wire.to_string()).unwrap();
    let input = input_topology(&ir, &feature_id(2)).unwrap();
    assert!(input.get("input_after").is_none(), "{input}");
}

#[test]
fn datums_do_not_claim_bodies_or_resolve_output_snapshots() {
    let ir = history(|earlier, nothing| vec![state(1, 1, earlier), state(2, 2, nothing)]);
    let mut wire = serde_json::to_value(&ir).unwrap();
    wire["design"]["features"][0]["definition"]["operation"] =
        plane_feature(1)["definition"]["operation"].clone();
    let ir = crate::ir_wire::from_value(wire).unwrap();
    let index = super::StateIndex::new(&ir);
    let id = feature_id(1);
    assert!(index.made_by(&id).is_empty());
    assert!(index.final_outputs(&id).is_empty());
    assert!(index.named_outputs(&id).is_empty());
    assert!(index.unique_join(&id).is_none());
    assert!(index.resolved.borrow().is_empty());
}

#[test]
fn chained_state_keeps_body_replaces_face_and_removes_edge() {
    let mut changed_face = Value::Null;
    let mut removed_edge = Value::Null;
    let ir = history(|earlier, nothing| {
        let mut delta = nothing.clone();
        changed_face = earlier["faces"][0].clone();
        changed_face["loops"] = json!({"kind":"unspecified","loops":[]});
        delta["faces"] = json!([changed_face]);
        removed_edge = earlier["edges"][0]["id"].clone();
        let mut later = state(2, 2, &delta);
        later["content"]["base"] = json!({"kind":"evaluation","value":"test:design:evaluation#1"});
        later["content"]["delta"]["removed"] = json!([{"kind":"edge","value":removed_edge}]);
        vec![state(1, 1, earlier), later]
    });
    let index = super::StateIndex::new(&ir);
    let base = index.records("test:design:evaluation#1").unwrap();
    let later = index.records("test:design:evaluation#2").unwrap();
    assert_eq!(later.bodies, base.bodies);
    assert_eq!(later.edges.len() + 1, base.edges.len());
    assert!(!later
        .edges
        .iter()
        .any(|edge| json!(edge.id) == removed_edge));
    let face = later
        .faces
        .iter()
        .find(|face| json!(face.id) == changed_face["id"])
        .unwrap();
    assert_eq!(serde_json::to_value(face).unwrap(), changed_face);
}

#[test]
fn design_history_empty_deltas_share_base_state() {
    let ir = history(|records, nothing| {
        let base = state(1, 1, records);
        let mut first = state(2, 2, nothing);
        first["content"]["base"] =
            json!({"kind": "evaluation", "value": "test:design:evaluation#1"});
        let mut second = state(3, 2, nothing);
        second["content"]["base"] =
            json!({"kind": "evaluation", "value": "test:design:evaluation#2"});
        vec![base, first, second]
    });
    let index = super::StateIndex::new(&ir);
    let last = index.resolve(&ir.design.evaluations[2]).unwrap();
    for evaluation in &ir.design.evaluations {
        let stored = index.resolve(evaluation).unwrap();
        assert!(std::rc::Rc::ptr_eq(&last, &stored));
        assert_eq!(last.state, stored.state);
        let original = ir
            .resolved_evaluation_state(
                &evaluation.id,
                &cadmpeg_core::decode::ResourceLimits::default(),
            )
            .unwrap();
        assert_eq!(*stored.state, original);
    }
    assert_eq!(index.resolver.borrow().stats().applied_deltas, 1);
}

#[test]
fn design_history_empty_delta_cycles_are_not_states() {
    let mut ir = history(|_, nothing| vec![state(1, 1, nothing), state(2, 2, nothing)]);
    let first = ir.design.evaluations[0].id.clone();
    let second = ir.design.evaluations[1].id.clone();
    ir.design.evaluations[0].content.as_mut().unwrap().base =
        cadmpeg_ir::design::evaluation::StateBase::Evaluation(second);
    ir.design.evaluations[1].content.as_mut().unwrap().base =
        cadmpeg_ir::design::evaluation::StateBase::Evaluation(first);
    let index = super::StateIndex::new(&ir);
    assert!(index.resolve(&ir.design.evaluations[0]).is_none());
}

#[test]
fn design_history_empty_delta_cache_is_bounded() {
    let ir = history(|records, nothing| {
        let mut evaluations = vec![state(1, 1, records)];
        for n in 2..=70 {
            let mut evaluation = state(n, 2, nothing);
            evaluation["content"]["base"] =
                json!({"kind": "evaluation", "value": format!("test:design:evaluation#{}", n - 1)});
            evaluations.push(evaluation);
        }
        evaluations
    });
    let index = super::StateIndex::new(&ir);
    for evaluation in &ir.design.evaluations {
        assert!(index.resolve(evaluation).is_some());
        assert!(index.resolved.borrow().len() <= 64);
    }
    assert_eq!(index.resolver.borrow().stats().applied_deltas, 1);
}

#[test]
fn design_history_duplicate_evaluation_ids_keep_first_record() {
    let mut ir = history(|records, nothing| vec![state(1, 1, records), state(2, 2, nothing)]);
    ir.design.evaluations[1].id = ir.design.evaluations[0].id.clone();
    let index = super::StateIndex::new(&ir);
    let duplicate = index.resolve(&ir.design.evaluations[1]).unwrap();
    let original = ir
        .resolved_evaluation_state(
            &ir.design.evaluations[0].id,
            &cadmpeg_core::decode::ResourceLimits::default(),
        )
        .unwrap();
    assert_eq!(*duplicate.state, original);
}

// A missing input now retains the fillet recipe with an unresolved operand;
// neither that form nor an earlier refusal may claim a proven edge selection.
fn assert_unresolved_blend(operation: Value) {
    if operation["kind"] != "native" {
        assert_eq!(operation["kind"], "fillet");
        assert_eq!(
            operation["value"]["groups"][0]["edges"]["kind"],
            "unresolved"
        );
    }
}

#[test]
fn exact_input_position_survives_a_shared_traversal_boundary() {
    let ir = history(|earlier, nothing| vec![state(1, 1, earlier), state(2, 2, nothing)]);
    let mut index = super::StateIndex::new(&ir);
    let place = index.outputs.places.get(&feature_id(2)).unwrap();
    let position = place.before.clone();
    let rank = *index.outputs.positions.get(&position).unwrap();
    let scope = place.scope.definition.as_str();
    // Model two container positions sharing this traversal boundary. The
    // rank alone is ambiguous; the exact stored position remains unique.
    index.input_evaluations.insert(rank, None);
    index
        .scope_evaluations
        .get_mut(scope)
        .unwrap()
        .insert(rank, None);
    assert!(index.input_topology(&feature_id(2)).is_some());
    // Another scope stating this position does not make ours ambiguous.
    index.pinned_evaluations.insert(position.clone(), None);
    assert!(index.input_topology(&feature_id(2)).is_some());
    // Two evaluations of the exact position in our scope must still be refused.
    index.scoped_positions.insert((scope, position), None);
    assert!(index.input_topology(&feature_id(2)).is_none());
}

#[test]
fn non_join_history_does_not_resolve_large_states_for_join_proofs() {
    // Generated cubes with generic identities; no imported design or timing bound.
    let seed = history(|_, _| Vec::new());
    let mut records = elsewhere(&seed);
    let template = records.clone();
    for body in 1..32 {
        let cube: Value = serde_json::from_str(
            &template
                .to_string()
                .replace("synthetic:earlier:", &format!("synthetic:body{body}:")),
        )
        .unwrap();
        for (arena, rows) in cube.as_object().unwrap() {
            records[arena]
                .as_array_mut()
                .unwrap()
                .extend(rows.as_array().unwrap().clone());
        }
    }
    let count = 64;
    let ir = design_only(
        (1..=count)
            .map(|n| feature(n, "Cut", extrude(n, Some(blind(2.0)), cut())))
            .collect(),
        (1..=count).map(|n| square_sketch(n, n)).collect(),
        None,
    );
    let mut wire = crate::ir_wire::to_value(&ir).unwrap();
    wire["design"]["evaluations"] = json!((1..=count)
        .map(|n| state(n, n, &records))
        .collect::<Vec<_>>());
    let ir = crate::ir_wire::from_value(wire.clone()).unwrap();
    let plan = crate::design_history::Plan::new(&wire["design"]).unwrap();
    let index = super::StateIndex::new(&ir);
    assert!(!plan
        .order
        .members
        .iter()
        .any(|id| plan.reads_join_proof(id)));
    // The fixture really has resolvable adjacent states: the previous eager loop
    // would visit them even though no cut can read the resulting proof.
    assert!(index.unique_join(&feature_id(2)).is_none());
    assert!(index.resolve_calls.get() >= 2);
    let place = index.outputs.places.get(feature_id(2).as_str()).unwrap();
    assert!(super::bodies(&index, place.scope, &place.before).is_some());
}

#[test]
fn displaced_start_checkpoint_crosses_only_bodyless_steps() {
    let base = design_only(
        vec![
            feature(1, "Base", extrude(1, Some(blind(5.0)), new_body())),
            feature(2, "Section", json!({"kind":"sketch","value":sketch_id(2)})),
            feature(3, "Cut", extrude(2, Some(blind(2.0)), cut())),
            feature(4, "Later", extrude(2, Some(blind(1.0)), cut())),
        ],
        vec![square_sketch(1, 1), square_sketch(2, 2)],
        None,
    );
    let records = serde_json::to_value(&base.geometry).unwrap();
    for (position, status, expected) in [
        (1, "current", true),
        (2, "current", true),
        (3, "current", false),
        (1, "stale", false),
    ] {
        let mut wire = crate::ir_wire::to_value(&base).unwrap();
        let mut evaluation = state(1, position, &records);
        evaluation["status"] = json!(status);
        wire["design"]["evaluations"] = json!([evaluation]);
        let ir = crate::ir_wire::from_str(&wire.to_string()).unwrap();
        let topology = super::StateIndex::new(&ir).result_topology(&feature_id(1));
        assert_eq!(topology.is_some(), expected, "{position} {status}");
        if let Some(topology) = topology {
            assert_eq!(topology["output_of"], feature_id(1));
            assert!(!topology["edge_geometry"].as_array().unwrap().is_empty());
        }
    }
    assert!(super::StateIndex::new(&base)
        .result_topology(&feature_id(1))
        .is_none());
    let mut wire = crate::ir_wire::to_value(&base).unwrap();
    wire["design"]["evaluations"] = json!([state(1, 1, &records), state(2, 1, &records)]);
    let ir = crate::ir_wire::from_str(&wire.to_string()).unwrap();
    assert!(super::StateIndex::new(&ir)
        .result_topology(&feature_id(1))
        .is_none());
}

/// Gives the first body of `records` the name `name` and stands it elsewhere.
fn change(records: &mut Value, name: &str) {
    records["bodies"][0]["name"] = json!(name);
    records["bodies"][0]["transform"] = json!([
        [1.0, 0.0, 0.0, 5.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0]
    ]);
}

#[test]
fn only_an_edge_of_a_wire_body_without_faces_is_marked_as_saved() {
    let id = |of: &str| format!("synthetic:earlier:{of}#saved");
    // The edges marked after the cut, where a body of `kind` holds `edge` and `change` is made.
    let marked = |kind: &str, own_edge: bool, change: &dyn Fn(&mut Value)| -> Vec<String> {
        let ir = history(|earlier, _| {
            let mut after = earlier.clone();
            let mut edge = after["edges"][0].clone();
            if own_edge {
                edge["id"] = json!(id("edge"));
                after["edges"].as_array_mut().unwrap().push(edge.clone());
            }
            for (arena, record) in [
                ("bodies", json!({"id": id("body"), "kind": kind})),
                (
                    "regions",
                    json!({"id": id("region"), "body": id("body"), "shells": [id("shell")]}),
                ),
                (
                    "shells",
                    json!({"id": id("shell"), "region": id("region"),
                        "members": [{"kind": "wire_edge", "id": edge["id"]}]}),
                ),
            ] {
                after[arena].as_array_mut().unwrap().push(record);
            }
            change(&mut after);
            vec![state(1, 1, earlier), state(2, 2, &after)]
        });
        let topology = super::StateIndex::new(&ir)
            .result_topology(&feature_id(2))
            .unwrap();
        let edges = topology["edge_geometry"].as_array().unwrap();
        // It stays an edge that a pick can name.
        let named = |edge: &Value| edge["edge"] == json!(id("edge"));
        assert_eq!(edges.iter().any(named), own_edge);
        edges
            .iter()
            .filter(|edge| edge.get("saved_edge").is_some())
            .map(|edge| edge["edge"].as_str().unwrap().to_owned())
            .collect()
    };
    let none: [String; 0] = [];
    assert_eq!(marked("wire", true, &|_| {}), [id("edge")]);
    // The same edge bounds two faces of the cube.
    assert_eq!(marked("wire", false, &|_| {}), none);
    // A sheet body is no wire, also where its faces were not read.
    assert_eq!(marked("sheet", true, &|_| {}), none);
    // A body with a face is a sheet, whatever its kind says.
    let faced = |after: &mut Value| after["faces"][0]["shell"] = json!(id("shell"));
    assert_eq!(marked("wire", true, &faced), none);
    // The cube holds the edge as well.
    let shared = |after: &mut Value| {
        let member = json!({"kind": "wire_edge", "id": id("edge")});
        let shell = &mut after["shells"][0];
        if shell["members"].is_null() {
            shell["members"] = json!([]);
        }
        shell["members"].as_array_mut().unwrap().push(member);
    };
    assert_eq!(marked("wire", true, &shared), none);
    // A saved edge has a body with one region, one shell and one edge.
    let last = |rows: &mut Value| -> Value { rows.as_array().unwrap().last().unwrap().clone() };
    let two_edges = |after: &mut Value| {
        let first = after["edges"][0]["id"].clone();
        let shells = after["shells"].as_array_mut().unwrap();
        let members = shells.last_mut().unwrap()["members"].as_array_mut();
        members
            .unwrap()
            .push(json!({"kind": "wire_edge", "id": first}));
    };
    let two_regions = |after: &mut Value| {
        let mut region = last(&mut after["regions"]);
        region["id"] = json!("synthetic:earlier:region#lost");
        region["shells"] = json!([]);
        after["regions"].as_array_mut().unwrap().push(region);
    };
    assert_eq!(marked("wire", true, &two_edges), none);
    assert_eq!(marked("wire", true, &two_regions), none);

    // Where a face may be missing, an edge can be all that is left to show it.
    let row = |arena: &'static str, key: &'static str, value: Value| {
        move |after: &mut Value| after[arena][0][key] = value.clone()
    };
    let loops = |after: &mut Value| {
        let boundary = &mut after["faces"][0]["loops"];
        *boundary = json!({"kind": "partial_unspecified", "loops": []});
    };
    // Its only face was not read, so nothing is left of a sheet but its body.
    let hollow = |after: &mut Value| {
        let body = json!({"id": "synthetic:earlier:body#lost", "kind": "wire"});
        after["bodies"].as_array_mut().unwrap().push(body);
    };
    let without_body = |after: &mut Value| {
        after["faces"][0]["shell"] = json!("synthetic:earlier:shell#lost");
    };
    type Change<'a> = &'a dyn Fn(&mut Value);
    let lost: [(&str, Change); 6] = [
        ("body", &row("bodies", "unstated", json!("members"))),
        (
            "region",
            &row("regions", "unstated", json!({"kind": "voids"})),
        ),
        ("shell", &row("shells", "unstated", json!("members"))),
        ("loops", &loops),
        ("hollow body", &hollow),
        ("face without a body", &without_body),
    ];
    for (what, change) in lost {
        assert_eq!(marked("wire", true, change), none, "{what}");
    }
}

#[test]
fn a_rewrite_lists_the_changed_bodies_and_leaves_the_others_and_the_wires_out() {
    let named = |records: &Value, name: &str| -> Value {
        let text = serde_json::to_string(records).unwrap();
        serde_json::from_str(&text.replace("synthetic:earlier:", name)).unwrap()
    };
    let add = |records: &mut Value, more: &Value| {
        for (arena, rows) in more.as_object().unwrap() {
            let rows = rows.as_array().unwrap().iter().cloned();
            records[arena].as_array_mut().unwrap().extend(rows);
        }
    };
    let wired = |mut records: Value| {
        let wire = json!({"id": "synthetic:saved:body#0", "kind": "wire"});
        records["bodies"].as_array_mut().unwrap().push(wire);
        records
    };
    let ir = history(|earlier, _| {
        let other = named(earlier, "synthetic:other:");
        let mut before = earlier.clone();
        add(&mut before, &other);
        let mut after = before.clone();
        change(&mut after, "Grid");
        // Another name and color are no change of the shape.
        after["bodies"][1]["name"] = json!("Lid");
        after["bodies"][1]["visible"] = json!(false);
        add(&mut after, &named(earlier, "synthetic:made:"));
        vec![state(1, 1, &wired(before)), state(2, 2, &wired(after))]
    });
    let rewritten = super::StateIndex::new(&ir)
        .rewritten(&feature_id(2))
        .unwrap();
    let (earlier, other) = ("synthetic:earlier:body#0", "synthetic:other:body#0");
    assert_eq!(rewritten.held, [earlier, other]);
    assert_eq!(rewritten.replaced, [earlier]);
    // Its edges are known by the body that held them; those of the other one are not there.
    assert_eq!(rewritten.edges.len(), 12);
    assert!(rewritten
        .edges
        .iter()
        .all(|(edge, body)| { edge.starts_with("synthetic:earlier:") && body == earlier }));
    let made = "synthetic:made:body#0";
    assert_eq!(
        rewritten.results,
        [
            (earlier.to_owned(), Some("Grid".to_owned())),
            // The copy keeps the name of the cube it was made from.
            (made.to_owned(), Some("unit cube".to_owned()))
        ]
    );
}

#[test]
fn a_rewritten_body_of_another_component_is_refused() {
    let ir = history(|_, _| Vec::new());
    let other = ir
        .model
        .product_definitions
        .iter()
        .map(|definition| definition.id.as_str())
        .find(|id| *id != SCOPE)
        .unwrap()
        .to_owned();
    for (owner, own) in [(None, true), (Some(other), false)] {
        let ir = history(|earlier, _| {
            let mut after = earlier.clone();
            change(&mut after, "Grid");
            let mut second = state(2, 2, &after);
            if let Some(owner) = &owner {
                second["content"]["delta"]["owners"] = json!({"synthetic:earlier:body#0": owner});
            }
            vec![state(1, 1, earlier), second]
        });
        let index = super::StateIndex::new(&ir);
        let change = index.rewritten(&feature_id(2)).unwrap();
        let stays = index.stays_in_component(&feature_id(2), &change);
        assert_eq!(stays.is_ok(), own, "{stays:?}");
    }
}

/// The states of a body that the second of three steps changes, each a step by its number.
fn three_steps(third: Value) -> CadIr {
    let ir = design_only(
        vec![
            feature(1, "Base", extrude(1, Some(blind(5.0)), new_body())),
            feature(2, "Hole", extrude(2, Some(blind(2.0)), cut())),
            feature(3, "Third", third),
        ],
        vec![square_sketch(1, 1), square_sketch(2, 2)],
        None,
    );
    let before = elsewhere(&ir);
    let mut after = before.clone();
    change(&mut after, "Grid");
    let mut wire = crate::ir_wire::to_value(&ir).unwrap();
    wire["design"]["evaluations"] = json!([state(1, 1, &before), state(2, 2, &after)]);
    crate::ir_wire::from_str(&wire.to_string()).unwrap()
}

fn doubts(ir: &CadIr, code: &str, detail: &str) -> super::Doubts {
    let mut report = crate::Report::default();
    report.push_coded(crate::Severity::Info, "history", code, detail);
    super::Doubts::read(report.losses(), ir)
}

#[test]
fn a_rewrite_needs_states_the_file_itself_places() {
    const STREAM: &str = "Asset[Active]/Breps.BlobParts/BREP.1.smbh";
    let ir = three_steps(extrude(2, Some(blind(1.0)), cut()));
    let timeline = ir.design.scopes[0].roots[0].as_str().to_owned();
    let inferred = |step: u32| {
        (
            "f3d/history.state-inferred",
            format!("scope {SCOPE}: the state after feature {} is taken to be state 7 of {STREAM}: its parameter scope binds none of them.", feature_id(step)),
        )
    };
    let short = |step: u32| {
        (
            "f3d/history.state-tail-assumed",
            format!("scope {SCOPE}: no timeline position joins the states 8, 9 of {STREAM}, which it stores after state 7 of feature {}. They are the states of scopes that the timeline does not list.", feature_id(step)),
        )
    };
    let damaged = "An ASM history span remains opaque because record framing failed: x.";
    for ((code, detail), usable) in [
        // The state before the step, the one after it, and a later one.
        (inferred(1), false),
        (inferred(2), false),
        (inferred(3), true),
        (short(1), false),
        (short(2), false),
        (short(3), true),
        (
            (
                "f3d/history.state-inferred",
                format!("scope {SCOPE}: worded in another way."),
            ),
            false,
        ),
        (
            ("f3d/history.record-framing-failed", damaged.to_owned()),
            false,
        ),
        (
            (
                "f3d/history.record-framing-failed",
                format!("xref Bracket: {damaged}"),
            ),
            true,
        ),
        (
            (
                "f3d/history.rollback-unread",
                format!("timeline {timeline}: rollback marker not read"),
            ),
            false,
        ),
        (
            (
                "f3d/history.rollback-bound-unread",
                "timeline test:other: the item is unread".to_owned(),
            ),
            false,
        ),
    ] {
        let mut index = super::StateIndex::new(&ir);
        assert!(index.rewritten(&feature_id(2)).is_ok());
        index.doubt(doubts(&ir, code, &detail));
        let read = index.rewritten(&feature_id(2));
        assert_eq!(read.is_ok(), usable, "{detail}");
        // The readings that ask less keep what they had.
        assert!(!index.rests_on_assumed(&feature_id(2)), "{detail}");
        assert!(index.touched_bodies(&feature_id(2)).is_ok());
    }
}

#[test]
fn a_later_step_that_may_give_the_body_away_leaves_its_owner_unknown() {
    let body_to_component = || crate::design_history::tests::native("f3d:BodyToComponent");
    let stays = |ir: &CadIr| {
        let index = super::StateIndex::new(ir);
        let change = index.rewritten(&feature_id(2)).unwrap();
        index.stays_in_component(&feature_id(2), &change).is_ok()
    };
    assert!(stays(&three_steps(extrude(2, Some(blind(1.0)), cut()))));
    let given = three_steps(body_to_component());
    assert!(!stays(&given));
    // With one component there is no other to give it to.
    let mut single = given.clone();
    single
        .model
        .product_definitions
        .retain(|definition| definition.id.as_str() == SCOPE);
    assert!(stays(&single));
    // A body that is gone before that step is not the one it moves.
    let ir = design_only(
        vec![
            feature(1, "Base", extrude(1, Some(blind(5.0)), new_body())),
            feature(2, "Hole", extrude(2, Some(blind(2.0)), cut())),
            feature(3, "Join", extrude(2, Some(blind(1.0)), cut())),
            feature(4, "Give", body_to_component()),
        ],
        vec![square_sketch(1, 1), square_sketch(2, 2)],
        None,
    );
    let before = elsewhere(&ir);
    let mut after = before.clone();
    change(&mut after, "Grid");
    let other = named_body(&before, "other");
    let mut wire = crate::ir_wire::to_value(&ir).unwrap();
    wire["design"]["evaluations"] = json!([
        state(1, 1, &before),
        state(2, 2, &after),
        state(3, 3, &other)
    ]);
    let ir = crate::ir_wire::from_str(&wire.to_string()).unwrap();
    assert!(stays(&ir));
}

#[test]
fn an_assumed_owner_is_a_doubt_only_beside_another_component() {
    let body = "synthetic:earlier:body#0";
    let several = three_steps(extrude(2, Some(blind(1.0)), cut()));
    let mut single = several.clone();
    single
        .model
        .product_definitions
        .retain(|definition| definition.id.as_str() == SCOPE);
    let named = format!("scope {SCOPE}: the states after its timeline items give the consumed bodies {body} of x/BREP.1.smbh the owner {SCOPE} that their entity cluster places them in, because their body-map pairs state no Body-container component owner.");
    let counted =
        "2 solved body binding(s) have no unique admitted Body-container component owner.";
    let code = "f3d/assembly.component-body-owner-fallback";
    let unresolved = "f3d/assembly.component-body-owner-unresolved";
    for (code, detail, sure) in [
        (code, named, false),
        (unresolved, counted.to_owned(), false),
        // The owners of an inserted design say nothing about this one's.
        (unresolved, format!("xref Bracket: {counted}"), true),
    ] {
        for (ir, expected) in [(&several, sure), (&single, true)] {
            let mut index = super::StateIndex::new(ir);
            index.doubt(doubts(ir, code, &detail));
            let change = index.rewritten(&feature_id(2)).unwrap();
            let stays = index.stays_in_component(&feature_id(2), &change);
            assert_eq!(stays.is_ok(), expected, "{detail}");
        }
    }
}

#[test]
fn a_part_slice_rewrites_only_bodies_the_part_ends_with() {
    let whole = history(|_, _| Vec::new());
    let cube = crate::ir_wire::to_value(&whole).unwrap()["geometry"].clone();
    let hole = || extrude(2, Some(blind(1.0)), cut());
    let given = || crate::design_history::tests::native("f3d:BodyToComponent");
    for (own, last, foreign) in [
        (true, hole(), false),
        (false, hole(), true),
        // The part ends with the body because a later step gave it to the part.
        (true, given(), true),
    ] {
        let mut wire = crate::ir_wire::to_value(&three_steps(last)).unwrap();
        let earlier = elsewhere(&whole);
        let before = if own { &cube } else { &earlier };
        let mut after = before.clone();
        change(&mut after, "Grid");
        wire["design"]["evaluations"] = json!([state(1, 1, before), state(2, 2, &after)]);
        let timeline = wire["design"]["containers"][0]["value"]["id"].to_string();
        let text = wire
            .to_string()
            .replace(&timeline, "\"dutchman:slice:container#timeline\"");
        let ir = crate::ir_wire::from_str(&text).unwrap();
        assert!(crate::assembly::is_slice(&ir.design));
        let index = super::StateIndex::new(&ir);
        let change = index.rewritten(&feature_id(2)).unwrap();
        let stays = index.stays_in_component(&feature_id(2), &change);
        assert_eq!(stays.is_err(), foreign, "{stays:?}");
    }
}

#[test]
fn a_rewrite_by_the_last_step_leaves_the_finished_design() {
    let ir = history(|_, _| Vec::new());
    let geometry = crate::ir_wire::to_value(&ir).unwrap()["geometry"].clone();
    let ir = history(|_, _| {
        let mut before = geometry.clone();
        change(&mut before, "Seed");
        vec![state(1, 1, &before)]
    });
    // Nothing says that the finished design is what the last step left.
    assert!(super::StateIndex::new(&ir)
        .rewritten(&feature_id(2))
        .is_err());
    let mut wire = crate::ir_wire::to_value(&ir).unwrap();
    let cube = "synthetic:cube:body#0";
    wire["design"]["scopes"][0]["current"] = json!([{"status": "current",
        "at": {"kind": "after", "value": {"kind": "feature", "value": feature_id(2)}},
        "bodies": [cube], "poses": []}]);
    let ir = crate::ir_wire::from_str(&wire.to_string()).unwrap();
    let rewritten = super::StateIndex::new(&ir)
        .rewritten(&feature_id(2))
        .unwrap();
    assert_eq!(rewritten.replaced, [cube]);
    assert_eq!(rewritten.results.len(), 1);
    assert_eq!(rewritten.results[0].0, cube);
}

#[test]
fn a_projection_copies_the_design_once_and_no_stored_geometry() {
    use crate::design_history::{project, project_design, DESIGN_COPIES};
    let ir = history(|earlier, nothing| vec![state(1, 1, earlier), state(2, 2, nothing)]);
    assert!(ir.design.evaluations.iter().all(|e| e.content.is_some()));
    let full = serde_json::to_value(&ir.design).unwrap();

    DESIGN_COPIES.with(|copies| copies.set(0));
    let mut report = crate::Report::default();
    let (rows, written) = project(&ir, &mut report).unwrap();
    assert_eq!(DESIGN_COPIES.with(std::cell::Cell::get), 1);

    // The feature still reads its input faces, and the rows and the report are the ones a
    // copy of the whole design gives.
    assert_eq!(
        rows["feature_input_topologies"][0]["faces"]
            .as_array()
            .unwrap()
            .len(),
        6
    );
    let mut full_report = crate::Report::default();
    assert_eq!(
        project_design(&ir, &full, &mut full_report).unwrap(),
        (rows, written)
    );
    assert_eq!(
        format!("{:?}", report.losses()),
        format!("{:?}", full_report.losses())
    );
}

/// The cube, then a second extrusion that `op` combines with the bodies `picks` name.
fn combined(op: &str, picks: &Value, evaluations: impl FnOnce(&Value) -> Vec<Value>) -> CadIr {
    let ir = history(|earlier, _| evaluations(earlier));
    let mut wire = crate::ir_wire::to_value(&ir).unwrap();
    wire["design"]["features"][1]["definition"]["operation"]["value"]["output"]["boolean"] = json!({
        "kind":"apply","op":{"kind":op},"targets":{"kind":"selected","at":{"kind":"input"},
        "picks":{"kind":"named","value":picks}}});
    crate::ir_wire::from_str(&wire.to_string()).unwrap()
}

fn twin(records: &Value) -> Value {
    serde_json::from_str(
        &records
            .to_string()
            .replace("synthetic:earlier:", "synthetic:twin:"),
    )
    .unwrap()
}

fn both(records: &Value) -> Value {
    let mut all = records.clone();
    for (arena, rows) in twin(records).as_object().unwrap() {
        let rows = rows.as_array().unwrap().clone();
        all[arena].as_array_mut().unwrap().extend(rows);
    }
    all
}

#[test]
fn a_boolean_target_named_by_its_feature_is_the_body_that_feature_made() {
    for op in ["join", "cut"] {
        let rows = |pick: Value| {
            let ir = combined(op, &json!([pick]), |earlier| vec![state(1, 1, earlier)]);
            crate::design_history::project(&ir, &mut crate::Report::default())
                .unwrap()
                .0
        };
        let by_feature = rows(
            json!({"target":{"kind":"feature_result","value":feature_id(1)},
            "native":{"codec":"inventor","value":{"kind":"text","value":"synthetic"}}}),
        );
        let by_body = rows(json!({"target":{"kind":"native","value":{}},
            "resolved":[{"kind":"body","value":"synthetic:earlier:body#0"}]}));
        assert_eq!(by_feature["features"], by_body["features"]);
        let made = by_feature["features"].as_array().unwrap();
        assert!(
            made.iter()
                .any(|row| row.pointer("/definition/value/value/op") == Some(&json!(op))),
            "{by_feature}"
        );
    }
}

#[test]
fn a_boolean_target_named_by_its_feature_is_refused_without_one_held_body() {
    let first = json!([{"target":{"kind":"feature_result","value":feature_id(1)}}]);
    let itself = json!([{"target":{"kind":"feature_result","value":feature_id(2)}}]);
    let refusal = |picks: &Value, records: fn(&Value) -> Value| {
        let ir = combined("join", picks, |earlier| {
            vec![state(1, 1, &records(earlier))]
        });
        let mut report = crate::Report::default();
        let (rows, _) = crate::design_history::project(&ir, &mut report).unwrap();
        format!("{rows}{report:?}")
    };
    let several = refusal(&first, both);
    assert!(
        several.contains("named by a feature that made 2 bodies"),
        "{several}"
    );
    let own = refusal(&itself, Value::clone);
    assert!(own.contains("does not come earlier"), "{own}");
}

/// Two extrusions that each make a body, then one that `op` combines with both by naming the
/// two features. States are stored only after the second and the third.
fn both_named(op: &str) -> CadIr {
    let targets = json!({"kind":"selected","at":{"kind":"input"},"picks":{"kind":"named","value":[
        {"target":{"kind":"feature_result","value":feature_id(1)},
            "native":{"codec":"inventor","value":{"kind":"text","value":"synthetic"}}},
        {"target":{"kind":"feature_result","value":feature_id(2)},
            "native":{"codec":"inventor","value":{"kind":"text","value":"synthetic"}}}]}});
    let ir = design_only(
        vec![
            feature(1, "First", extrude(1, Some(blind(5.0)), new_body())),
            feature(2, "Second", extrude(2, Some(blind(5.0)), new_body())),
            feature(
                3,
                "Both",
                extrude(
                    3,
                    Some(blind(2.0)),
                    json!({"kind":"apply","op":{"kind":op},"targets":targets}),
                ),
            ),
        ],
        vec![
            square_sketch(1, 1),
            square_sketch(2, 2),
            square_sketch(3, 3),
        ],
        None,
    );
    let records = both(&elsewhere(&ir));
    let mut wire = crate::ir_wire::to_value(&ir).unwrap();
    wire["design"]["evaluations"] = json!([state(1, 2, &records), state(2, 3, &records)]);
    crate::ir_wire::from_str(&wire.to_string()).unwrap()
}

#[test]
fn a_boolean_that_names_the_features_of_every_input_body_is_projected() {
    for op in ["join", "cut"] {
        let mut report = crate::Report::default();
        let (rows, _) = crate::design_history::project(&both_named(op), &mut report).unwrap();
        let combined = rows["features"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row.pointer("/definition/value/value/op") == Some(&json!(op)));
        assert!(combined.is_some(), "{rows}{report:?}");
    }
}

#[test]
fn hole_target_uses_complete_topology_at_its_own_endpoints() {
    for case in [
        "one",
        "none",
        "both",
        "missing",
        "appeared",
        "vanished",
        "forward_base",
        "name_collision",
        "two_outputs",
        "two_outputs_reversed",
        "two_inputs",
        "two_inputs_reversed",
        "stale_input",
    ] {
        let ir = history(|earlier, nothing| {
            let second: Value = serde_json::from_str(
                &earlier
                    .to_string()
                    .replace("synthetic:earlier:", "synthetic:second:"),
            )
            .unwrap();
            let mut before = earlier.clone();
            for (arena, rows) in second.as_object().unwrap() {
                before[arena]
                    .as_array_mut()
                    .unwrap()
                    .extend(rows.as_array().unwrap().clone());
            }
            if case == "name_collision" {
                // An unchanged body's name spells the changed body's identity.
                before["bodies"][1]["name"] = before["bodies"][0]["id"].clone();
            }
            let mut after = before.clone();
            // Retain all topology identities: a changed carrier is still a change.
            if case != "none" {
                after["points"][0]["position"]["x"] = json!(19.0);
            }
            let move_second = |records: &mut Value| {
                let point = records["points"]
                    .as_array_mut()
                    .unwrap()
                    .iter_mut()
                    .find(|p| p["id"].as_str().unwrap().starts_with("synthetic:second:"))
                    .unwrap();
                point["position"]["x"] = json!(23.0);
            };
            if case == "both" {
                move_second(&mut after);
            }
            // The second capture of a position contradicts the first: it changes the
            // other body. Arenas are read in id order, so swapping the records swaps
            // which capture comes first.
            if case.starts_with("two_outputs") {
                let mut other = before.clone();
                move_second(&mut other);
                if case.ends_with("reversed") {
                    std::mem::swap(&mut after, &mut other);
                }
                return vec![
                    state(1, 1, &before),
                    state(2, 2, &after),
                    state(3, 2, &other),
                ];
            }
            if case.starts_with("two_inputs") {
                let mut other = before.clone();
                move_second(&mut other);
                if case.ends_with("reversed") {
                    std::mem::swap(&mut before, &mut other);
                }
                return vec![
                    state(1, 1, &before),
                    state(2, 2, &after),
                    state(3, 1, &other),
                ];
            }
            if case == "stale_input" {
                let mut input = state(1, 1, &before);
                input["status"] = json!("stale");
                return vec![input, state(2, 2, &after)];
            }
            if case == "missing" {
                return vec![state(1, 1, &before)];
            }
            if case == "appeared" {
                before = earlier.clone();
            }
            if case == "vanished" {
                after = earlier.clone();
            }
            if case == "forward_base" {
                let output = state(2, 2, &after);
                let mut input = state(1, 1, nothing);
                input["content"]["base"] =
                    json!({"kind":"evaluation","value":"test:design:evaluation#2"});
                input["content"]["delta"]["records"] = before;
                return vec![output, input];
            }
            vec![state(1, 1, &before), state(2, 2, &after)]
        });
        let index = super::StateIndex::new(&ir);
        let result = index.unique_hole_target(&feature_id(2));
        match case {
            "one" | "forward_base" | "name_collision" => {
                assert_eq!(result.unwrap(), "synthetic:earlier:body#0", "{case}");
            }
            "two_outputs" | "two_outputs_reversed" => {
                assert!(result.unwrap_err().contains("output state is ambiguous"));
            }
            "two_inputs" | "two_inputs_reversed" => {
                assert!(result.unwrap_err().contains("input state is ambiguous"));
            }
            "stale_input" => {
                assert!(result.unwrap_err().contains("input state is not current"));
            }
            "none" => assert!(result.unwrap_err().contains("no body changed")),
            "both" => assert!(result.unwrap_err().contains("several bodies changed")),
            "missing" => assert!(result.unwrap_err().contains("state is missing")),
            _ => assert!(result.unwrap_err().contains("appeared or vanished")),
        }
    }
}

#[test]
fn empty_outputs_do_not_read_the_predecessor() {
    let ir = history(|records, nothing| vec![state(1, 1, records), state(2, 2, nothing)]);
    for final_only in [false, true] {
        let index = super::StateIndex::new(&ir);
        let place = index.outputs.places.get(feature_id(2).as_str()).unwrap();
        let outputs = if final_only {
            super::final_outputs_at(&index, Some(place))
        } else {
            super::made_by_in(&index, &feature_id(2))
                .into_iter()
                .map(|b| b.id)
                .collect()
        };
        assert!(outputs.is_empty());
        assert_eq!(index.resolve_calls.get(), 1);
        assert_eq!(index.resolver.borrow().stats().applied_deltas, 1);
    }
}

#[test]
fn wire_report_projects_long_history_once_and_preserves_rows_and_diagnostics() {
    let ir = design_only(
        (1..=64)
            .map(|n| feature(n, "Step", extrude(n, Some(blind(2.0)), new_body())))
            .collect(),
        (1..=64).map(|n| square_sketch(n, n)).collect(),
        None,
    );
    let mut expected_report = crate::Report::default();
    let mut expected = crate::ir_wire::to_value(&ir).unwrap();
    let (rows, _) = crate::design_history::project(&ir, &mut expected_report).unwrap();
    expected["model"]
        .as_object_mut()
        .unwrap()
        .extend(rows.as_object().unwrap().clone());
    crate::design_history::PROJECTION_CALLS.with(|calls| calls.set(0));
    let mut report = crate::Report::default();
    let actual = crate::ir_wire::to_value_with_report(&ir, &mut report).unwrap();
    crate::design_history::PROJECTION_CALLS.with(|calls| assert_eq!(calls.get(), 1));
    assert_eq!(actual, expected);
    assert_eq!(format!("{report:?}"), format!("{expected_report:?}"));
}

/// Whether the states around `feature` are equal, by a scan of every evaluation: what the index
/// must answer.
fn scanned_unchanged(index: &super::StateIndex<'_>, feature: &str) -> bool {
    use cadmpeg_ir::design::evaluation::EvaluationStatus;
    use cadmpeg_ir::design::refs::{Evaluated, Position};
    let Some(place) = index.outputs.places.get(feature) else {
        return false;
    };
    let evaluations = &index.ir.design.evaluations;
    if evaluations.iter().any(|evaluation| {
        evaluation.scope == place.scope.definition
            && evaluation.configuration == place.scope.active_configuration
            && evaluation.status != EvaluationStatus::Current
    }) {
        return false;
    }
    let unique = |position: &Position| {
        let mut matches = evaluations.iter().filter(|evaluation| {
            evaluation.scope == place.scope.definition
                && evaluation.configuration == place.scope.active_configuration
                && evaluation.of == Evaluated::State(position.clone())
        });
        let evaluation = matches.next()?;
        if matches.next().is_some() || evaluation.content.is_none() {
            return None;
        }
        index.resolve(evaluation)
    };
    match (unique(&place.before), unique(&place.after)) {
        (Some(before), Some(after)) => before.state == after.state,
        _ => false,
    }
}

#[test]
fn unchanged_keeps_its_answer_with_duplicates_and_several_scopes() {
    const SECOND: &str = "test:design:product-definition#2";
    let mut ir = crate::design_history::tests::two_scopes(
        (1..=4)
            .map(|n| feature(n, "Step", extrude(n, Some(blind(2.0)), new_body())))
            .collect(),
        (1..=4).map(|n| square_sketch(n, n)).collect(),
        &[3, 4],
    );
    let records = elsewhere(&ir);
    let nothing = serde_json::to_value(cadmpeg_ir::document::Topology::default()).unwrap();
    let second = |mut evaluation: Value| {
        evaluation["scope"] = json!(SECOND);
        evaluation
    };
    let equal = || {
        vec![
            state(1, 1, &records),
            state(2, 2, &records),
            second(state(3, 3, &records)),
            second(state(4, 4, &records)),
        ]
    };
    let with = |extra: Value| {
        let mut rows = equal();
        rows.push(extra);
        rows
    };
    let mut no_content = state(5, 2, &records);
    no_content.as_object_mut().unwrap().remove("content");
    let mut stale = equal();
    stale[3]["status"] = json!("stale");
    // Each case, and whether features 2 and 4 leave their scope's bodies as they were.
    let cases = [
        ("equal in both scopes", equal(), [true, true]),
        (
            "a second state at the position",
            with(state(5, 2, &records)),
            [false, true],
        ),
        (
            "a second evaluation without content",
            with(no_content),
            [false, true],
        ),
        (
            "the position in the other scope",
            with(second(state(5, 2, &nothing))),
            [true, true],
        ),
        ("stale in the second scope", stale, [true, false]),
        (
            "a repeated id reads the first record",
            vec![state(1, 1, &records), state(1, 2, &nothing)],
            [true, false],
        ),
        (
            "changed",
            vec![state(1, 1, &records), state(2, 2, &nothing)],
            [false, false],
        ),
    ];
    for (case, rows, expected) in cases {
        for other_configuration in [false, true] {
            ir.design.evaluations = rows
                .iter()
                .map(|row| serde_json::from_value(row.clone()).unwrap())
                .collect();
            if other_configuration {
                // A stale state of a configuration that is not active says nothing here.
                let mut other = state(9, 2, &nothing);
                other["status"] = json!("stale");
                let mut other: cadmpeg_ir::design::evaluation::Evaluation =
                    serde_json::from_value(other).unwrap();
                other.configuration =
                    serde_json::from_value(json!("test:design:configuration#1")).unwrap();
                ir.design.evaluations.push(other);
            }
            let index = super::StateIndex::new(&ir);
            for n in 1..=4 {
                assert_eq!(
                    index.unchanged(&feature_id(n)),
                    scanned_unchanged(&index, &feature_id(n)),
                    "{case}: feature {n}"
                );
            }
            assert_eq!(
                [
                    index.unchanged(&feature_id(2)),
                    index.unchanged(&feature_id(4))
                ],
                expected,
                "{case}"
            );
        }
    }
}

#[test]
fn long_history_reads_each_state_and_the_final_faces_once() {
    const STEPS: u32 = 64;
    let mut ir = design_only(
        (1..=STEPS)
            .map(|n| feature(n, "Step", extrude(n, Some(blind(2.0)), new_body())))
            .collect(),
        (1..=STEPS).map(|n| square_sketch(n, n)).collect(),
        None,
    );
    let geometry = serde_json::to_value(&ir.geometry).unwrap();
    let nothing = serde_json::to_value(cadmpeg_ir::document::Topology::default()).unwrap();
    ir.design.evaluations = (1..=STEPS)
        .map(|n| {
            let records = if n % 2 == 1 { &geometry } else { &nothing };
            serde_json::from_value(state(n, n, records)).unwrap()
        })
        .collect();
    let index = super::StateIndex::new(&ir);
    for n in 1..=STEPS {
        assert!(!index.unchanged(&feature_id(n)));
    }
    // One evaluation at each position, looked at from the feature before it and the one after.
    assert!(index.evaluations.visited.get() <= STEPS as usize * 2);
    for n in 1..=STEPS {
        let expected = if n % 2 == 1 {
            vec!["synthetic:cube:body#0".to_owned()]
        } else {
            Vec::new()
        };
        assert_eq!(index.final_outputs(&feature_id(n)), expected);
        assert!(index.made_by(&feature_id(n)).is_empty());
    }
    assert_eq!(index.final_faces_built.get(), 1);
}

#[test]
fn indexed_final_faces_match_a_scan_with_repeated_ids() {
    let ir = history(|_, _| Vec::new());
    let mut topology = ir.geometry.clone();
    let second: cadmpeg_ir::document::Topology = serde_json::from_value(elsewhere(&ir)).unwrap();
    topology.bodies.extend(second.bodies.iter().cloned());
    topology.regions.extend(second.regions.iter().cloned());
    topology.shells.extend(second.shells.iter().cloned());
    topology.faces.extend(second.faces.iter().cloned());
    let compare = |topology: &cadmpeg_ir::document::Topology, counts: [usize; 2]| {
        let index = super::FinalFaces::new(topology);
        for (body, count) in [
            ("synthetic:cube:body#0", counts[0]),
            ("synthetic:earlier:body#0", counts[1]),
            ("synthetic:missing:body#0", 0),
        ] {
            let mut scanned = super::faces(topology, body);
            assert_eq!(scanned.len(), count, "{body}");
            assert!(index.same(body, &scanned), "{body}");
            assert!(index
                .of(body)
                .into_iter()
                .eq(scanned.iter().map(String::as_str)));
            if scanned.pop_first().is_some() {
                assert!(!index.same(body, &scanned), "{body}");
            }
        }
    };
    compare(&topology, [6, 6]);
    // The first body's region is stated again for the second body, the second body's shell again
    // for the first body's region, and one face twice.
    let mut region = topology.regions[0].clone();
    region.body = second.bodies[0].id.clone();
    let mut shell = second.shells[0].clone();
    shell.region = topology.regions[0].id.clone();
    let face = topology.faces[0].clone();
    topology.regions.push(region);
    topology.shells.push(shell);
    topology.faces.push(face);
    compare(&topology, [12, 12]);
}

#[test]
fn name_entries_are_read_once_for_every_feature_and_scope() {
    let ir = crate::design_history::tests::two_scopes(
        vec![
            feature(1, "One", json!({"kind":"sketch","value":sketch_id(1)})),
            feature(2, "Two", extrude(2, Some(blind(2.0)), new_body())),
            feature(3, "Three", json!({"kind":"sketch","value":sketch_id(3)})),
            feature(4, "Four", json!({"kind":"sketch","value":sketch_id(4)})),
        ],
        (1..=4).map(|n| square_sketch(n, n)).collect(),
        &[3, 4],
    );
    let named = |body: &str, feature: u32, role: bool| {
        let mut name = json!({"kind":"body","feature":feature_id(feature)});
        if role {
            name["role"] = json!({"kind":"body"});
        }
        json!([{"kind":"body","value":format!("synthetic:named:body#{body}")},
            {"name":{"kind":"generated","value":name}}])
    };
    let mut wire = serde_json::to_value(&ir).unwrap();
    // Two bodies of one feature, and a sketch whose body is named without a role.
    wire["design"]["names"] = json!([
        named("a", 1, true),
        named("b", 2, true),
        named("c", 2, true),
        named("d", 3, false),
    ]);
    let ir = crate::ir_wire::from_value(wire).unwrap();
    let index = super::OutputIndex::new(&ir);
    assert_eq!(index.names_read, 4);
    let four = feature_id(4);
    assert_eq!(
        index.bodyless.iter().copied().collect::<Vec<_>>(),
        [four.as_str()]
    );
    let body = |id: &str| format!("synthetic:named:body#{id}");
    assert_eq!(index.named_outputs(&feature_id(1)), [body("a")]);
    assert_eq!(index.named_outputs(&feature_id(2)), [body("b"), body("c")]);
    assert!(index.named_outputs(&feature_id(3)).is_empty());
    assert!(index.named_outputs(&feature_id(4)).is_empty());
}

#[test]
fn finishing_the_rows_moves_them_instead_of_copying_them() {
    let ir = history(|_, _| Vec::new());
    let design = crate::design_history::history_design(&ir).unwrap();
    let mut plan = crate::design_history::Plan::new(&design).unwrap();
    plan.input_topologies = vec![json!({"id": "input", "input_of": "feature"})];
    let input = plan.input_topologies[0]["id"].as_str().unwrap().as_ptr();
    let mut out = crate::design_history::Rows::default();
    out.features.push(json!({"id": "feature"}));
    let feature = out.features[0]["id"].as_str().unwrap().as_ptr();
    let (rows, _) = out
        .finish(&mut crate::Report::default(), &mut plan)
        .unwrap();
    assert_eq!(
        rows["feature_input_topologies"][0]["id"]
            .as_str()
            .unwrap()
            .as_ptr(),
        input
    );
    assert_eq!(
        rows["features"][0]["id"].as_str().unwrap().as_ptr(),
        feature
    );
}

#[test]
fn the_plan_keeps_the_input_of_a_step_whose_row_has_none() {
    let ir = history(|_, _| Vec::new());
    let design = crate::design_history::history_design(&ir).unwrap();
    let mut plan = crate::design_history::Plan::new(&design).unwrap();
    plan.input_topologies = vec![
        json!({"id": "a", "input_of": "onshape:refused"}),
        json!({"id": "b", "input_of": "feature"}),
    ];
    let mut out = crate::design_history::Rows::default();
    out.features.push(json!({"id": "onshape:refused",
        "definition": {"kind": "operation", "value": {"kind": "native"}}}));
    out.features.push(json!({"id": "feature"}));
    let (rows, _) = out
        .finish(&mut crate::Report::default(), &mut plan)
        .unwrap();
    assert_eq!(
        rows["feature_input_topologies"],
        json!([{"id": "b", "input_of": "feature"}])
    );
    assert_eq!(
        plan.input_topologies,
        [json!({"id": "a", "input_of": "onshape:refused"})]
    );
}

#[test]
fn the_history_readers_get_no_stored_records_of_an_evaluation() {
    let ir = history(|earlier, nothing| vec![state(1, 1, earlier), state(2, 2, nothing)]);
    let read = crate::design_history::history_design(&ir).unwrap();
    let mut stated = serde_json::to_value(&ir.design).unwrap();
    for evaluation in stated["evaluations"].as_array_mut().unwrap() {
        *evaluation = json!({"of": evaluation["of"]});
    }
    assert_eq!(read, stated);
}

/// The input row of `feature` as the written design states it: without what proves a shell's
/// side.
fn written_input(ir: &CadIr, feature: &str) -> Option<Value> {
    let mut row = input_topology(ir, feature)?;
    row.as_object_mut()?.remove("shell_complete");
    Some(row)
}

/// What the reads since the last call did.
fn work() -> super::StateWork {
    super::STATE_WORK.take()
}

#[test]
fn a_sample_is_found_again_by_the_state_it_was_made_for() {
    let mut ir = history(|earlier, _| (1..=70).map(|n| state(n, 1, earlier)).collect());
    // The last evaluation changes nothing in the first one, and shares its state.
    let base = ir.design.evaluations[0].id.clone();
    let alias = ir.design.evaluations[69].content.as_mut().unwrap();
    alias.base = cadmpeg_ir::design::evaluation::StateBase::Evaluation(base);
    alias.delta = cadmpeg_ir::design::evaluation::StateDelta::default();
    let index = super::StateIndex::new(&ir);
    work();
    let first = index.resolve(&ir.design.evaluations[0]).unwrap();
    let sample = index.sampled_input(&first);
    assert!(sample.is_some());
    for evaluation in &ir.design.evaluations[1..69] {
        index.resolve(evaluation).unwrap();
    }
    // The first state made room for others, and is composed again.
    let again = index.resolve(&ir.design.evaluations[0]).unwrap();
    assert!(!std::rc::Rc::ptr_eq(&first, &again));
    assert_eq!(index.sampled_input(&again), sample);
    let alias = index.resolve(&ir.design.evaluations[69]).unwrap();
    assert_eq!(index.sampled_input(&alias), sample);
    assert_eq!(work().sampled.into_values().collect::<Vec<_>>(), [1]);
    // Only one sample is kept.
    let second = index.resolve(&ir.design.evaluations[1]).unwrap();
    index.sampled_input(&second);
    index.sampled_input(&again);
    assert_eq!(work().sampled.into_values().collect::<Vec<_>>(), [1, 1]);
    index.release_states();
    assert!(index.sampled.borrow().is_none());
    assert!(index.resolved.borrow().is_empty());
}

/// How the states of a history are stored.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Stored {
    /// Each one whole.
    Whole,
    /// The first one whole, each later one as a change of the one before it.
    Forward,
    /// The last one whole, each earlier one as a change of the next, as Fusion stores them.
    Backward,
}

const STEPS: u32 = 150;

fn pin(n: u32) -> Value {
    json!({"kind":"pinned","value":{"kind":"after","value":{"kind":"feature","value":feature_id(n)}}})
}

/// `STEPS` steps that read their states in every way the projection does, with a state after
/// each step. Every fifth step leaves the state as it was.
fn long_history(stored: Stored) -> CadIr {
    let mut features = vec![feature(1, "Base", extrude(1, Some(blind(5.0)), new_body()))];
    let mut sketches = vec![square_sketch(1, 1)];
    for n in 2..=STEPS {
        let operation = match n % 5 {
            2 => crate::design_history::tests::native("sldprt:Remark"),
            3 if n > 5 => {
                let set = |at: Value| {
                    json!({"kind":"edges","edges":{"at":at,"picks":{"kind":"named","value":[{
                        "target":{"kind":"feature_result","value":feature_id(1)},
                        "resolved":[{"kind":"edge","value":"synthetic:earlier:edge#0"}]}]}},
                        "section":{"size":{"kind":"radius","value":{"kind":"literal","value":1.0}}},
                        "hold":[null,null]})
                };
                json!({"kind":"fillet","value":{"sets":[set(pin(3)),set(pin(4)),set(pin(3))],
                    "controls":{"corners":[],"limits":[],"transitions":[]},
                    "native_options":{},"source_settings":{}}})
            }
            kind => {
                sketches.push(square_sketch(n, n));
                let mut operation = extrude(n, Some(blind(2.0)), cut());
                let picks = match kind {
                    0 => json!({"kind":"unread"}),
                    _ => json!({"kind":"named","value":[
                        {"target":{"kind":"feature_result","value":feature_id(1)}}]}),
                };
                operation["value"]["output"]["boolean"] = json!({"kind":"apply",
                    "op":{"kind":"join"},"targets":{"kind":"selected","at":{"kind":"input"},
                    "picks":picks}});
                operation
            }
        };
        features.push(feature(n, "Step", operation));
    }
    let ir = design_only(features, sketches, None);
    let whole = elsewhere(&ir);
    let nothing = serde_json::to_value(cadmpeg_ir::document::Topology::default()).unwrap();
    // The state after a step that changes nothing is the one before it.
    let look = |n: u32| if n % 5 == 2 { n - 1 } else { n };
    let body = |n: u32| {
        let mut body = whole["bodies"][0].clone();
        body["name"] = json!(format!("Look {}", look(n)));
        json!([body])
    };
    let evaluations: Vec<Value> = (1..=STEPS)
        .map(|n| {
            let base = match stored {
                Stored::Whole => None,
                Stored::Forward => (n > 1).then(|| n - 1),
                Stored::Backward => (n < STEPS).then(|| n + 1),
            };
            let Some(base) = base else {
                let mut records = whole.clone();
                records["bodies"] = body(n);
                return state(n, n, &records);
            };
            let mut records = nothing.clone();
            if look(base) != look(n) {
                records["bodies"] = body(n);
            }
            let mut change = state(n, n, &records);
            change["content"]["base"] =
                json!({"kind":"evaluation","value":format!("test:design:evaluation#{base}")});
            change
        })
        .collect();
    let mut wire = crate::ir_wire::to_value(&ir).unwrap();
    wire["design"]["evaluations"] = Value::Array(evaluations);
    crate::ir_wire::from_value(wire).unwrap()
}

/// The features whose implicit input state is among the projected rows.
fn implicit_inputs(rows: &Value) -> Vec<&Value> {
    rows["feature_input_topologies"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row.get("selection_at").is_none())
        .collect()
}

#[test]
fn a_projection_composes_and_samples_each_state_of_a_long_history_once() {
    let mut expected: Option<(Value, String)> = None;
    for stored in [Stored::Whole, Stored::Forward, Stored::Backward] {
        let ir = long_history(stored);
        let mut report = crate::Report::default();
        work();
        let (rows, _) = crate::design_history::project(&ir, &mut report).unwrap();
        let done = work();
        // A state that repeats its base is not composed at all.
        let shared = if stored == Stored::Whole {
            0
        } else {
            STEPS / 5
        };
        assert_eq!(done.composed.len(), (STEPS - shared) as usize, "{stored:?}");
        assert!(done.composed.values().all(|n| *n == 1), "{stored:?}");
        assert!(done.sampled.len() > 64, "{stored:?}");
        assert!(done.sampled.values().all(|n| *n == 1), "{stored:?}");
        // The answers are those of a reader that asks one question only.
        let inputs = implicit_inputs(&rows);
        for row in [inputs[0], inputs[70], inputs[inputs.len() - 1]] {
            let id = row["input_of"].as_str().unwrap();
            let row = crate::state_parts::whole(&rows, row);
            assert_eq!(written_input(&ir, id).as_ref(), Some(&*row), "{stored:?}");
        }
        // Each blend has the two positions it pins, one of them named twice.
        let pinned: Vec<&Value> = rows["feature_input_topologies"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|row| row["input_of"] == feature_id(148) && row.get("selection_at").is_some())
            .map(|row| &row["selection_at"])
            .collect();
        assert_eq!(pinned, [&pin(3), &pin(4)], "{stored:?}");
        // Steps between two equal states are left out.
        assert!(!rows["features"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["id"] == feature_id(147)));
        // Which evaluation last wrote a body depends on how the states are stored.
        let mut rows = rows;
        for state in rows["feature_input_topologies"].as_array_mut().unwrap() {
            state["body_writers"].take();
        }
        let found = (rows, format!("{report:?}"));
        match &expected {
            Some(expected) => assert!(found == *expected, "{stored:?} reads other rows"),
            None => expected = Some(found),
        }
    }
}

#[test]
fn a_missing_state_ends_the_states_built_on_it_and_is_not_tried_again() {
    // The state after step 40 is stated without content.
    let mut ir = long_history(Stored::Forward);
    for evaluation in &mut ir.design.evaluations {
        if evaluation.id.as_str() == "test:design:evaluation#40" {
            evaluation.content = None;
        }
    }
    work();
    let (rows, _) = crate::design_history::project(&ir, &mut crate::Report::default()).unwrap();
    let done = work();
    assert!(done.composed.values().all(|n| *n == 1));
    assert!(done.composed.contains_key("test:design:evaluation#39"));
    assert!(!done.composed.contains_key("test:design:evaluation#41"));
    // Step 41 reads the nearest earlier state. No later step falls back to it.
    let inputs = implicit_inputs(&rows);
    let last = inputs[inputs.len() - 1];
    assert_eq!(last["input_of"], feature_id(41));
    let last = crate::state_parts::whole(&rows, last);
    assert_eq!(Some(&*last), written_input(&ir, &feature_id(41)).as_ref());

    // The first state builds on a position the design does not have: composing it fails, once.
    let mut wire = serde_json::to_value(long_history(Stored::Forward)).unwrap();
    wire["design"]["evaluations"][0]["content"]["base"] = json!({"kind":"current","value":
        {"kind":"after","value":{"kind":"feature","value":feature_id(999)}}});
    let ir = crate::ir_wire::from_value(wire).unwrap();
    work();
    let (rows, _) = crate::design_history::project(&ir, &mut crate::Report::default()).unwrap();
    assert!(implicit_inputs(&rows).is_empty());
    let done = work();
    assert_eq!(
        done.composed.into_iter().collect::<Vec<_>>(),
        [("test:design:evaluation#1".to_owned(), 1)]
    );
}

#[test]
fn many_tool_results_do_not_push_out_the_state_they_build_on() {
    let ir = history(|earlier, nothing| {
        let on_first = |mut evaluation: Value, name: &str| {
            let mut body = earlier["bodies"][0].clone();
            body["name"] = json!(name);
            evaluation["content"]["delta"]["records"]["bodies"] = json!([body]);
            evaluation["content"]["base"] =
                json!({"kind":"evaluation","value":"test:design:evaluation#1"});
            evaluation
        };
        let mut evaluations = vec![
            state(1, 1, earlier),
            on_first(state(2, 2, nothing), "After"),
        ];
        for n in 3..=90 {
            let mut tool = on_first(state(n, 2, nothing), "Tool");
            tool["of"] = json!({"kind":"tool","value":feature_id(2)});
            evaluations.push(tool);
        }
        evaluations
    });
    work();
    let (rows, _) = crate::design_history::project(&ir, &mut crate::Report::default()).unwrap();
    let done = work();
    assert_eq!(done.composed["test:design:evaluation#1"], 1);
    assert_eq!(done.composed.len(), 90);
    // The tools are read for the bodies they name, then for the bodies they hold.
    assert!(
        done.composed.values().all(|n| *n <= 2),
        "{:?}",
        done.composed
    );
    let results = rows["feature_result_topologies"].as_array().unwrap();
    assert_eq!(results.len(), 2);
    assert_eq!(
        results[1]["members"],
        json!([{"kind":"body","id":"synthetic:earlier:body#0"}])
    );
}

fn pinned_at(feature: u32) -> Value {
    json!({"kind":"pinned","value":{"kind":"after",
        "value":{"kind":"feature","value":feature_id(feature)}}})
}

/// The id and surface of a face of `records` that faces up or down.
fn level_face(records: &Value) -> (String, Value) {
    records["faces"]
        .as_array()
        .unwrap()
        .iter()
        .find_map(|face| {
            let surface = records["surfaces"]
                .as_array()
                .unwrap()
                .iter()
                .find(|surface| surface["id"] == face["surface"])?;
            let plane = &surface["geometry"]["value"];
            (plane["normal"]["z"].as_f64()?.abs() > 0.5)
                .then(|| (face["id"].as_str().unwrap().to_owned(), plane.clone()))
        })
        .unwrap()
}

#[test]
fn a_pinned_state_proves_only_the_faces_it_holds_after_another_feature() {
    let face = level_face(&elsewhere(&history(|_, _| Vec::new())));
    let ir = history(|earlier, nothing| vec![state(1, 1, earlier), state(2, 2, nothing)]);
    let wanted: std::collections::BTreeSet<&str> = [face.0.as_str(), "synthetic:absent:face#0"]
        .into_iter()
        .collect();
    let index = super::StateIndex::new(&ir);
    let held = index
        .pinned_faces(&feature_id(2), &pinned_at(1), &wanted)
        .unwrap();
    assert!(!held.later);
    assert_eq!(held.faces.len(), 1);
    assert_eq!(held.faces[&face.0], Ok(face.1.clone()));
    // The consumer itself states nothing it could be built on.
    assert!(index
        .pinned_faces(&feature_id(2), &pinned_at(2), &wanted)
        .is_none());
    // A later feature of the same timeline is read too, and marked as later. The state after
    // it holds nothing here, and then the face.
    let held = index
        .pinned_faces(&feature_id(1), &pinned_at(2), &wanted)
        .unwrap();
    assert!(held.later && held.faces.is_empty());
    let ir = history(|earlier, _| vec![state(2, 2, earlier)]);
    let held = super::StateIndex::new(&ir)
        .pinned_faces(&feature_id(1), &pinned_at(2), &wanted)
        .unwrap();
    assert!(held.later);
    assert_eq!(held.faces[&face.0], Ok(face.1.clone()));
    // No state at the position, or only a stale one, holds nothing.
    for stale in [false, true] {
        let ir = history(|earlier, _| {
            let mut evaluation = state(1, 1, earlier);
            evaluation["status"] = json!("stale");
            if stale {
                vec![evaluation]
            } else {
                Vec::new()
            }
        });
        let held = super::StateIndex::new(&ir)
            .pinned_faces(&feature_id(2), &pinned_at(1), &wanted)
            .unwrap();
        assert!(held.faces.is_empty(), "stale: {stale}");
    }
    // A moved body's surfaces are not the design's planes.
    let ir = history(|earlier, _| {
        let mut moved = earlier.clone();
        moved["bodies"][0]["transform"] = json!([
            [1.0, 0.0, 0.0, 5.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0]
        ]);
        vec![state(1, 1, &moved)]
    });
    let held = super::StateIndex::new(&ir)
        .pinned_faces(&feature_id(2), &pinned_at(1), &wanted)
        .unwrap();
    assert!(held.faces[&face.0]
        .clone()
        .unwrap_err()
        .contains("moved body"));
}

#[test]
fn a_later_pin_into_another_timeline_or_scope_states_nothing() {
    let wanted = std::collections::BTreeSet::new();
    // A second root timeline of the one scope, then a scope of its own.
    let one = history(|_, _| Vec::new());
    let mut wire = crate::ir_wire::to_value(&one).unwrap();
    let design = &mut wire["design"];
    let mut second = design["containers"][0].clone();
    second["value"]["id"] = json!("test:design:container#2");
    second["value"]["members"] = json!([{"kind":"feature","value":feature_id(2)}]);
    design["containers"][0]["value"]["members"] = json!([{"kind":"feature","value":feature_id(1)}]);
    design["containers"].as_array_mut().unwrap().push(second);
    design["scopes"][0]["roots"]
        .as_array_mut()
        .unwrap()
        .push(json!("test:design:container#2"));
    let roots = crate::ir_wire::from_str(&wire.to_string()).unwrap();
    let scopes = crate::design_history::tests::two_scopes(
        vec![
            feature(1, "Base", extrude(1, Some(blind(5.0)), new_body())),
            feature(2, "Other", extrude(2, Some(blind(2.0)), new_body())),
        ],
        vec![square_sketch(1, 1), square_sketch(2, 2)],
        &[2],
    );
    for ir in [roots, scopes] {
        assert!(super::StateIndex::new(&ir)
            .pinned_faces(&feature_id(1), &pinned_at(2), &wanted)
            .is_none());
    }
}

#[test]
fn an_extrude_ends_and_starts_on_a_face_pinned_to_an_earlier_state() {
    let base = design_only(
        vec![
            feature(1, "Base", extrude(1, Some(blind(5.0)), new_body())),
            feature(2, "Between", extrude(2, Some(blind(2.0)), new_body())),
            feature(3, "To face", extrude(3, Some(blind(1.0)), new_body())),
        ],
        vec![
            square_sketch(1, 1),
            square_sketch(2, 2),
            square_sketch(3, 3),
        ],
        None,
    );
    let earlier = elsewhere(&base);
    let (face, plane) = level_face(&earlier);
    for agrees in [true, false] {
        let mut recorded = plane.clone();
        if !agrees {
            let z = recorded["origin"]["z"].as_f64().unwrap();
            recorded["origin"]["z"] = json!(z + 1.0);
        }
        let selection = json!({"at":pinned_at(1),"picks":{"kind":"named","value":[{
            "target":{"kind":"native","value":{}},"witness":{"curves":[],"surface":recorded},
            "resolved":[{"kind":"face","value":face}]}]}});
        let mut wire = crate::ir_wire::to_value(&base).unwrap();
        let operation = &mut wire["design"]["features"][2]["definition"]["operation"]["value"];
        operation["span"] = json!({"kind":"between","start":{"kind":"at_origin"},
            "end":{"kind":"to_geometry","value":{"target":selection}}});
        operation["origin"] = json!({"kind":"faces","value":{"faces":selection}});
        wire["design"]["evaluations"] = json!([state(1, 1, &earlier)]);
        let ir = crate::ir_wire::from_str(&wire.to_string()).unwrap();
        let view = crate::ir_wire::to_value(&ir).unwrap();
        let row = view["model"]["features"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["name"] == "To face")
            .unwrap();
        let extrude = &row["definition"]["value"]["value"];
        if agrees {
            assert_eq!(extrude["start"]["kind"], "from_plane", "{row}");
            let end = &extrude["extent"]["side"]["termination"];
            assert_eq!(end["kind"], "to_plane", "{row}");
            assert_eq!(end["plane"]["origin"], plane["origin"]);
        } else {
            assert!(extrude.get("extent").is_none(), "{row}");
        }
        // The pinned state is a proof only: the extrude keeps its one input topology.
        let inputs = view["model"]["feature_input_topologies"]
            .as_array()
            .unwrap();
        assert_eq!(
            inputs
                .iter()
                .filter(|state| state["input_of"] == feature_id(3))
                .count(),
            1
        );
    }
}

/// Projects [`history`] with its second feature restated as `operation`, given a native
/// pick of one face and of the body of the state before it, and returns that feature's row.
fn restated_second_feature(operation: impl FnOnce(&Value, &Value) -> Value) -> Value {
    let ir = history(|earlier, nothing| vec![state(1, 1, earlier), state(2, 2, nothing)]);
    let input = input_topology(&ir, &feature_id(2)).unwrap();
    let held = &input["face_geometry"][0];
    let native = json!({"codec":"f3d","value":{"kind":"integers","value":[3]}});
    let faces = json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[{
        "target":{"kind":"native","value":{}},"native":native,
        "witness":{"curves":[],"surface":held["surface"]},
        "resolved":[{"kind":"face","value":held["face"]}]}]}});
    let bodies = json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[{
        "target":{"kind":"native","value":{}},"native":native,
        "resolved":[{"kind":"body","value":input["bodies"][0]}]}]}});
    let mut wire = crate::ir_wire::to_value(&ir).unwrap();
    let current = &mut wire["design"]["features"][1]["definition"]["operation"];
    let mut restated = operation(&faces, &bodies);
    // An extrude keeps everything the history states but its profile.
    if restated["kind"] == "extrude" {
        let profile = restated["value"]["profile"].take();
        restated = current.clone();
        restated["value"]["profile"] = profile;
    }
    *current = restated;
    let ir = crate::ir_wire::from_value(wire).unwrap();
    let mut report = crate::Report::default();
    let (rows, _) = crate::design_history::project(&ir, &mut report).unwrap();
    rows["features"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["name"] == "Hole")
        .unwrap()["definition"]["value"]
        .clone()
}

#[test]
fn a_delete_face_with_a_native_pick_is_projected() {
    let row = restated_second_feature(|faces, _| {
        json!({"kind":"delete_faces","value":{"faces":faces,"heal":{"kind":"extend"},
            "native_options":{},"source_settings":{}}})
    });
    assert_eq!(row["kind"], "delete_face", "{row}");
    assert_eq!(row["value"]["faces"]["kind"], "historical");
}

#[test]
fn an_extrude_of_a_natively_picked_face_is_projected() {
    let row =
        restated_second_feature(|faces, _| json!({"kind":"extrude","value":{"profile":faces}}));
    assert_eq!(row["kind"], "extrude", "{row}");
    assert_eq!(row["value"]["profile"]["value"]["kind"], "historical");
}

#[test]
fn mirrors_and_linear_patterns_of_a_natively_picked_body_are_projected() {
    let vector = |x: f64, y: f64, z: f64| json!({"x":x,"y":y,"z":z});
    let construction =
        |resolved: Value| json!({"inputs":[],"after":[],"resolved_in":{},"resolved":resolved});
    let mirror = json!({"kind":"mirror","value":{"plane":construction(json!({
        "origin":vector(0.0, 0.0, 0.0),"normal":vector(1.0, 0.0, 0.0),
        "x_axis":vector(0.0, 1.0, 0.0)}))}});
    let linear = json!({"kind":"linear","value":{"first":{
        "direction":construction(vector(1.0, 0.0, 0.0)),
        "run":{"spacing":{"kind":"pitch","value":{
            "count":{"kind":"literal","value":3},"pitch":{"kind":"literal","value":20.0}}},
            "increments":[]}}}});
    for layout in [mirror, linear] {
        let row = restated_second_feature(|_, bodies| {
            json!({"kind":"pattern","value":{
                "seeds":{"kind":"bodies","bodies":bodies},"layout":layout,
                "instances":{"kind":"implicit","value":[]},
                "native_options":{},"source_settings":{}}})
        });
        assert_eq!(row["kind"], "pattern", "{row}");
        assert_eq!(row["value"]["seeds"][0]["value"]["kind"], "historical");
    }
}

#[test]
fn unchanged_writer_requires_complete_empty_deltas() {
    use cadmpeg_ir::design::evaluation::{StateBase, StateDelta};

    let mut ir = history(|earlier, nothing| {
        let mut shared = state(2, 2, nothing);
        shared["content"]["base"] = json!({
            "kind": "evaluation", "value": "test:design:evaluation#1"
        });
        vec![state(1, 1, earlier), shared]
    });
    let writer = |ir: &CadIr, n: usize| {
        super::unchanged_writer(&super::StateIndex::new(ir), &ir.design.evaluations[n])
    };
    assert_eq!(writer(&ir, 0), writer(&ir, 1));
    let projected = input_topology(&ir, &feature_id(2)).unwrap();
    assert_eq!(
        projected["body_writers"][0]["writer"],
        writer(&ir, 0).unwrap()
    );

    // A replaced body record is a barrier, even when its content compares equal.
    let records = ir.design.evaluations[0]
        .content
        .as_ref()
        .unwrap()
        .delta
        .records
        .clone();
    ir.design.evaluations[1]
        .content
        .as_mut()
        .unwrap()
        .delta
        .records = records;
    assert_ne!(writer(&ir, 0), writer(&ir, 1));

    // Names and placements also break the proof without changing topology.
    for field in ["names", "poses"] {
        let mut delta = serde_json::to_value(StateDelta::default()).unwrap();
        delta[field] = if field == "names" {
            json!([[{"kind":"body","value":"synthetic:earlier:body#0"}, null]])
        } else {
            json!([[[], null]])
        };
        ir.design.evaluations[1].content.as_mut().unwrap().delta =
            serde_json::from_value(delta).unwrap();
        assert_ne!(writer(&ir, 0), writer(&ir, 1), "{field}");
    }
    ir.design.evaluations[1].content.as_mut().unwrap().delta = StateDelta::default();
    ir.design.evaluations[0].content = None;
    assert_eq!(writer(&ir, 1), None);
    let id = ir.design.evaluations[1].id.clone();
    ir.design.evaluations[1].content.as_mut().unwrap().base = StateBase::Evaluation(id);
    assert_eq!(writer(&ir, 1), None);
}

#[test]
fn unchanged_writer_refuses_duplicate_and_cross_scope_ancestry() {
    let base = history(|earlier, nothing| {
        let mut shared = state(2, 2, nothing);
        shared["content"]["base"] = json!({
            "kind": "evaluation", "value": "test:design:evaluation#1"
        });
        vec![state(1, 1, earlier), shared]
    });
    let mut duplicate = base.clone();
    duplicate
        .design
        .evaluations
        .push(base.design.evaluations[0].clone());
    assert_eq!(
        super::unchanged_writer(
            &super::StateIndex::new(&duplicate),
            &duplicate.design.evaluations[1]
        ),
        None
    );
    let mut other_scope = base.clone();
    other_scope.design.evaluations[0].scope =
        serde_json::from_value(json!("test:design:product-definition#2")).unwrap();
    assert_eq!(
        super::unchanged_writer(
            &super::StateIndex::new(&other_scope),
            &other_scope.design.evaluations[1]
        ),
        None
    );
}

/// `records` followed by a renamed copy of the body in it.
fn with_second(records: &Value, from: &str) -> Value {
    let second: Value =
        serde_json::from_str(&records.to_string().replace(from, "synthetic:second:")).unwrap();
    let mut both = records.clone();
    for (arena, rows) in second.as_object().unwrap() {
        both[arena]
            .as_array_mut()
            .unwrap()
            .extend(rows.as_array().unwrap().clone());
    }
    both
}

fn move_body(records: &mut Value, body: &str) {
    let point = records["points"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|point| point["id"].as_str().unwrap().starts_with(body))
        .unwrap();
    point["position"]["x"] = json!(23.0);
}

/// Projects a cut whose `picks` targets each name the feature that made two bodies, and
/// returns the cut's row.
fn cut_of_one_producer(mut wire: Value, picks: usize) -> Value {
    let picks: Vec<_> = (0..picks)
        .map(|n| {
            json!({"target":{"kind":"feature_result","value":feature_id(1)},
                "native":{"codec":"synthetic","value":{"kind":"text","value":format!("body {n}")}}})
        })
        .collect();
    wire["design"]["features"][1]["definition"]["operation"]["value"]["output"]["boolean"]
        ["targets"] =
        json!({"kind":"selected","at":{"kind":"input"},"picks":{"kind":"named","value":picks}});
    let ir = crate::ir_wire::from_str(&wire.to_string()).unwrap();
    let (rows, _) = crate::design_history::project(&ir, &mut crate::Report::default()).unwrap();
    rows["features"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == feature_id(2))
        .unwrap()["definition"]["value"]
        .clone()
}

#[test]
fn a_cut_naming_a_feature_of_two_bodies_takes_the_bodies_the_states_show_changed() {
    let (first, second) = ("synthetic:earlier:", "synthetic:second:");
    for (changed, picks) in [
        (&[first][..], 1),
        (&[second][..], 1),
        (&[first, second][..], 2),
    ] {
        let ir = history(|earlier, _| {
            let before = with_second(earlier, first);
            let mut after = before.clone();
            for body in changed {
                move_body(&mut after, body);
            }
            vec![state(1, 1, &before), state(2, 2, &after)]
        });
        let row = cut_of_one_producer(crate::ir_wire::to_value(&ir).unwrap(), picks);
        assert_eq!(row["kind"], "extrude", "{row}");
        assert_eq!(row["value"]["op"], "cut");
        if changed.len() == 2 {
            assert_eq!(row["value"]["every_input_body"], true, "{row}");
            assert_eq!(row["value"]["targets"], Value::Null, "{row}");
        } else {
            assert_eq!(
                row["value"]["targets"]["value"]["bodies"],
                json!([format!("{}body#0", changed[0])]),
                "{row}"
            );
        }
    }
}

#[test]
fn a_sole_result_is_the_one_body_a_step_made_or_changed() {
    // Synthetic cubes only. The first step makes a body and the second changes it in place.
    let changed = |earlier: &Value| {
        let mut after = earlier.clone();
        let faces = after["faces"].as_array_mut().unwrap();
        let mut added = faces[0].clone();
        added["id"] = json!("synthetic:changed:face#1");
        faces.push(added);
        after
    };
    let ir = history(|earlier, _| vec![state(1, 1, earlier), state(2, 2, &changed(earlier))]);
    let states = super::StateIndex::new(&ir);
    for (feature, evaluation) in [
        (1, "test:design:evaluation#1"),
        (2, "test:design:evaluation#2"),
    ] {
        let body = states.sole_result(&feature_id(feature)).unwrap();
        assert_eq!(body.id, "synthetic:earlier:body#0");
        assert_eq!(body.evaluation, evaluation);
    }
}

#[test]
fn a_missing_result_says_what_is_wrong_with_the_state() {
    use super::ResultGap;
    let gap = |ir: &CadIr, feature: u32| {
        super::StateIndex::new(ir)
            .stored_result(&feature_id(feature))
            .unwrap_err()
    };
    let stale = |earlier: &Value| {
        let mut stale = state(1, 1, earlier);
        stale["status"] = json!("stale");
        stale
    };
    for (ir, feature, expected) in [
        (
            history(|earlier, _| vec![state(1, 1, earlier)]),
            2,
            ResultGap::Missing,
        ),
        (
            history(|earlier, _| vec![state(1, 1, earlier), state(2, 1, earlier)]),
            1,
            ResultGap::Ambiguous,
        ),
        (
            history(|earlier, _| vec![stale(earlier)]),
            1,
            ResultGap::NotCurrent,
        ),
        (
            history(|_, nothing| vec![state(1, 1, nothing)]),
            1,
            ResultGap::NoBody,
        ),
        (
            history(|earlier, _| vec![state(1, 1, earlier), state(2, 2, earlier)]),
            2,
            ResultGap::Unchanged,
        ),
    ] {
        assert_eq!(gap(&ir, feature), expected);
    }
}

#[test]
fn a_sole_addition_leaves_every_earlier_body_as_it_was() {
    // Both cubes in one state, the second under ids of its own.
    let both = |earlier: &Value| {
        let second: Value = serde_json::from_str(
            &earlier
                .to_string()
                .replace("synthetic:earlier:", "synthetic:second:"),
        )
        .unwrap();
        let mut both = earlier.clone();
        for (arena, rows) in second.as_object().unwrap() {
            both[arena]
                .as_array_mut()
                .unwrap()
                .extend(rows.as_array().unwrap().iter().cloned());
        }
        both
    };
    let ir = history(|earlier, _| vec![state(1, 1, earlier), state(2, 2, &both(earlier))]);
    let states = super::StateIndex::new(&ir);
    assert_eq!(
        states.stored_result(&feature_id(2)),
        Err(super::ResultGap::Several(2))
    );
    let added = states.sole_addition(&feature_id(2)).unwrap();
    assert_eq!(added.id, "synthetic:second:body#0");
    // The first body lost a face too, so the step did more than add one.
    let ir = history(|earlier, _| {
        let mut after = both(earlier);
        after["faces"].as_array_mut().unwrap().remove(0);
        vec![state(1, 1, earlier), state(2, 2, &after)]
    });
    assert_eq!(
        super::StateIndex::new(&ir).sole_addition(&feature_id(2)),
        None
    );
    // Without the state before it, nothing says which body is new.
    let ir = history(|earlier, _| vec![state(2, 2, &both(earlier))]);
    assert_eq!(
        super::StateIndex::new(&ir).sole_addition(&feature_id(2)),
        None
    );
}

#[test]
fn the_current_geometry_is_the_output_state_of_the_last_step() {
    let ir = history(|earlier, _| vec![state(1, 1, earlier)]);
    let mut wire = crate::ir_wire::to_value(&ir).unwrap();
    let geometry = with_second(
        &serde_json::to_value(&ir.geometry).unwrap(),
        "synthetic:cube:",
    );
    let mut before = geometry.clone();
    move_body(&mut before, "synthetic:second:");
    wire["geometry"] = geometry;
    wire["design"]["evaluations"] = json!([state(1, 1, &before)]);
    wire["design"]["scopes"][0]["current"] = json!([{
        "at":{"kind":"after","value":{"kind":"feature","value":feature_id(2)}},
        "bodies":["synthetic:cube:body#0","synthetic:second:body#0"],
        "poses":[],"status":"current"}]);
    let row = cut_of_one_producer(wire, 1);
    assert_eq!(
        row["value"]["targets"]["value"]["bodies"],
        json!(["synthetic:second:body#0"]),
        "{row}"
    );
}

#[test]
fn changed_bodies_need_both_states_and_the_same_bodies_on_each_side() {
    for (case, reason) in [
        ("none", "no body changed"),
        ("missing", "state is missing"),
        ("appeared", "appeared or vanished"),
        ("vanished", "appeared or vanished"),
        ("stale", "not current"),
        ("two_outputs", "ambiguous"),
    ] {
        let ir = history(|earlier, _| {
            let one = earlier.clone();
            let both = with_second(earlier, "synthetic:earlier:");
            let mut moved = both.clone();
            move_body(&mut moved, "synthetic:second:");
            match case {
                "none" => vec![state(1, 1, &both), state(2, 2, &both)],
                "missing" => vec![state(1, 1, &both)],
                "appeared" => vec![state(1, 1, &one), state(2, 2, &both)],
                "vanished" => vec![state(1, 1, &both), state(2, 2, &one)],
                "stale" => {
                    let mut output = state(2, 2, &moved);
                    output["status"] = json!("stale");
                    vec![state(1, 1, &both), output]
                }
                _ => vec![state(1, 1, &both), state(2, 2, &moved), state(3, 2, &both)],
            }
        });
        let error = super::StateIndex::new(&ir)
            .changed_bodies(&feature_id(2))
            .unwrap_err();
        assert!(error.contains(reason), "{case}: {error}");
    }
}

/// Sketch `n` at `height`: a square, a smaller one inside it, one side drawn twice and one
/// drawn past its corners.
fn nested_rings(n: u32, height: f64) -> (Value, Vec<Value>) {
    let line = |k: usize, a: [f64; 2], b: [f64; 2]| {
        json!({"id": format!("test:design:sketch-entity#{n}{k}"), "sketch": sketch_id(n),
            "definition": {"kind": "free", "value": {"kind": "line", "value": {
                "start": {"u": a[0], "v": a[1]}, "end": {"u": b[0], "v": b[1]}}}},
            "roles": [], "native_options": {}, "source_settings": {}})
    };
    let (mut sketch, mut entities) = square_sketch(n, n);
    sketch["plane"]["resolved"]["origin"]["z"] = json!(height);
    let corners = [[3.0, 3.0], [7.0, 3.0], [7.0, 7.0], [3.0, 7.0]];
    for k in 0..4 {
        entities.push(line(4 + k, corners[k], corners[(k + 1) % 4]));
    }
    entities.push(line(8, [10.0, 0.0], [0.0, 0.0]));
    entities.push(line(9, [0.0, -2.0], [0.0, 9.0]));
    (sketch, entities)
}

fn sketch_step(n: u32) -> Value {
    feature(
        n,
        &format!("Sketch step {n}"),
        json!({"kind": "sketch", "value": sketch_id(n)}),
    )
}

/// A loft from sketch 1 to sketch 2 whose sections name only their sketch.
fn unnamed_loft(boolean: Value) -> Value {
    let section = |n: u32| {
        json!({"form": {"kind": "profile", "at": {"kind": "input"}, "picks": {"kind": "named",
            "value": [{"target": {"kind": "native", "value": {"within": {"kind": "sketch",
                "value": sketch_id(n)}}},
                "native": {"codec": "test", "value": {"kind": "integers", "value": [7]}}}]}}})
    };
    let loft = json!({"kind": "loft", "value": {"sections": [section(1), section(2)],
        "cross": [], "guides": [], "shape": {},
        "output": {"body": {"kind": "solid"}, "boolean": boolean},
        "native_options": {}, "source_settings": {}}});
    feature(3, "Transition", loft)
}

/// The mapped loft of `wire`, or everything said about it.
fn mapped_loft(wire: Value) -> Result<Value, String> {
    let ir = crate::ir_wire::from_value(wire).unwrap();
    let mut report = crate::Report::default();
    let rows = crate::design_history::project(&ir, &mut report);
    rows.and_then(|(rows, _)| {
        rows["features"]
            .as_array()?
            .iter()
            .find(|row| row["name"] == "Transition")
            .map(|row| row["definition"]["value"].clone())
            .filter(|definition| definition["kind"] == "loft")
    })
    .ok_or_else(|| format!("{report:?}"))
}

/// A new body lofted between two sketches of nested rings, and the solid stored right after it.
fn loft_between_nested_rings(change: impl FnOnce(&mut Value)) -> Result<Value, String> {
    let base = design_only(
        vec![sketch_step(1), sketch_step(2), unnamed_loft(new_body())],
        vec![nested_rings(1, 0.0), nested_rings(2, 10.0)],
        None,
    );
    let mut wire = crate::ir_wire::to_value(&base).unwrap();
    wire["design"]["evaluations"] = json!([state(1, 3, &elsewhere(&base))]);
    change(&mut wire["design"]);
    mapped_loft(wire)
}

/// The same loft joined to the body of an earlier extrude, with the bodies stored right before
/// it and right after it.
fn joined_loft(before: Option<&[Value]>, after: Option<&[Value]>) -> Result<Value, String> {
    let join = json!({"kind": "apply", "op": {"kind": "join"}});
    let base = design_only(
        vec![
            sketch_step(1),
            sketch_step(2),
            feature(4, "Base", extrude(4, Some(blind(5.0)), new_body())),
            unnamed_loft(join),
        ],
        vec![
            nested_rings(1, 0.0),
            nested_rings(2, 10.0),
            square_sketch(4, 4),
        ],
        None,
    );
    let mut wire = crate::ir_wire::to_value(&base).unwrap();
    let states: Vec<Value> = [(1, 4, before), (2, 3, after)]
        .into_iter()
        .filter_map(|(n, step, bodies)| Some(state(n, step, &together(bodies?))))
        .collect();
    wire["design"]["evaluations"] = json!(states);
    mapped_loft(wire)
}

/// Each section's sketch curves, in order.
fn section_curves(row: &Value) -> Vec<Vec<String>> {
    let sections = row["value"]["sections"].as_array().unwrap();
    sections
        .iter()
        .map(|section| {
            let regions = section["value"]["value"]["regions"].as_array().unwrap();
            assert_eq!(regions.len(), 1, "{row}");
            let mut curves: Vec<String> = regions[0]["outer_boundary"]
                .as_array()
                .unwrap()
                .iter()
                .map(|edge| edge["entity"].as_str().unwrap().to_owned())
                .collect();
            curves.sort_unstable();
            curves
        })
        .collect()
}

fn sides(n: u32, of: [u32; 4]) -> Vec<String> {
    of.map(|k| format!("test:design:sketch-entity#{n}{k}"))
        .to_vec()
}

#[test]
fn a_joining_loft_takes_the_regions_its_own_end_faces_show() {
    let base = block("base", [20., 1., 1.], [30., 9., 5.]);
    for (low, high, of) in [(0., 10., [0, 1, 2, 3]), (3., 7., [4, 5, 6, 7])] {
        let loft = block("loft", [low, low, 0.], [high, high, 10.]);
        let row = joined_loft(
            Some(std::slice::from_ref(&base)),
            Some(&[base.clone(), loft]),
        )
        .unwrap();
        assert_eq!(row["value"]["op"], "join");
        assert_eq!(section_curves(&row), [sides(1, of), sides(2, of)], "{row}");
    }
}

#[test]
fn a_joining_loft_without_end_faces_of_its_own_is_refused() {
    let loft = block("loft", [0.; 3], [10.; 3]);
    let refused = |base: Value| {
        joined_loft(
            Some(std::slice::from_ref(&base)),
            Some(&[base.clone(), loft.clone()]),
        )
        .unwrap_err()
    };
    for reason in [
        // The body before already had a face in the first section's plane.
        refused(block("base", [20., 1., 0.], [30., 9., 5.])),
        // A wall continues a face of the body before, which can have cut the end face short.
        refused(block("base", [0., 20., 1.], [9., 30., 5.])),
    ] {
        assert!(
            reason.contains("no end face in the sketch's plane"),
            "{reason}"
        );
        assert!(
            reason.contains("the sketch has 2 closed regions"),
            "{reason}"
        );
    }
}

#[test]
fn a_joining_loft_with_two_fitting_regions_is_refused_with_their_number() {
    let base = block("base", [20., 1., 1.], [30., 9., 5.]);
    let outer = block("loft", [0.; 3], [10.; 3]);
    let inner = block("other", [3., 3., 0.], [7., 7., 10.]);
    let reason = joined_loft(
        Some(std::slice::from_ref(&base)),
        Some(&[base.clone(), outer, inner]),
    )
    .unwrap_err();
    assert!(
        reason.contains("2 closed outlines of the sketch fit"),
        "{reason}"
    );
}

#[test]
fn a_joining_loft_without_both_stored_states_is_refused() {
    let base = block("base", [20., 1., 1.], [30., 9., 5.]);
    let loft = block("loft", [0.; 3], [10.; 3]);
    let after = [base.clone(), loft];
    for reason in [
        joined_loft(Some(std::slice::from_ref(&base)), None).unwrap_err(),
        joined_loft(None, Some(&after)).unwrap_err(),
        joined_loft(None, None).unwrap_err(),
    ] {
        assert!(
            reason.contains("the sketch has 2 closed regions"),
            "{reason}"
        );
        assert!(!reason.contains("stored result does not name"), "{reason}");
    }
}

#[test]
fn loft_sections_that_name_only_their_sketch_follow_the_stored_end_faces() {
    let row = loft_between_nested_rings(|_| {}).unwrap();
    for (section, n) in row["value"]["sections"]
        .as_array()
        .unwrap()
        .iter()
        .zip([1, 2])
    {
        let profile = &section["value"];
        assert_eq!(profile["kind"], "sketch_regions", "{row}");
        assert_eq!(profile["value"]["sketch"], sketch_id(n));
        let regions = profile["value"]["regions"].as_array().unwrap();
        assert_eq!(regions.len(), 1, "{row}");
        assert_eq!(regions[0]["kind"], "trimmed");
        assert_eq!(regions[0]["hole_boundaries"], json!([]));
        let mut curves: Vec<&str> = regions[0]["outer_boundary"]
            .as_array()
            .unwrap()
            .iter()
            .map(|edge| edge["entity"].as_str().unwrap())
            .collect();
        curves.sort_unstable();
        // The side drawn twice counts once, under the first of its two ids.
        let sides = [0, 1, 2, 3].map(|k| format!("test:design:sketch-entity#{n}{k}"));
        assert_eq!(curves, sides, "{row}");
    }
}

#[test]
fn loft_sections_without_a_matching_stored_end_face_stay_refused() {
    let refused = |change: fn(&mut Value)| loft_between_nested_rings(change).unwrap_err();
    // No stored result, or one that is not current: the sketch alone names no region.
    for reason in [
        refused(|design| design["evaluations"] = json!([])),
        refused(|design| design["evaluations"][0]["status"] = json!("stale")),
    ] {
        assert!(reason.contains("multiple regions"), "{reason}");
        assert!(!reason.contains("stored result does not name"), "{reason}");
    }
    // The second section's plane is off the solid's end face.
    let reason = refused(|design| {
        design["sketches"][1]["plane"]["resolved"]["origin"]["z"] = json!(12.0);
    });
    assert!(
        reason.contains("no end face in the sketch's plane"),
        "{reason}"
    );
    // A side of the outline is not drawn.
    let reason = refused(|design| {
        let entities = design["sketch_entities"].as_array_mut().unwrap();
        entities.retain(|entity| entity["id"] != "test:design:sketch-entity#12");
    });
    assert!(reason.contains("stored result does not name"), "{reason}");
}

#[test]
fn a_sole_result_is_refused_without_one_current_state_of_its_own_step() {
    let absent = |ir: &CadIr, feature: u32| {
        assert_eq!(
            super::StateIndex::new(ir).sole_result(&feature_id(feature)),
            None
        );
    };
    // Only another step's state is stored.
    absent(&history(|earlier, _| vec![state(1, 1, earlier)]), 2);
    absent(&history(|earlier, _| vec![state(2, 2, earlier)]), 1);
    // Two states claim the same position.
    absent(
        &history(|earlier, _| vec![state(1, 1, earlier), state(2, 1, earlier)]),
        1,
    );
    // The step left the body as it was.
    absent(
        &history(|earlier, _| vec![state(1, 1, earlier), state(2, 2, earlier)]),
        2,
    );
    // The state is out of date, or holds no body.
    absent(
        &history(|earlier, _| {
            let mut stale = state(1, 1, earlier);
            stale["status"] = json!("stale");
            vec![stale]
        }),
        1,
    );
    absent(&history(|_, nothing| vec![state(1, 1, nothing)]), 1);
    // Two bodies stand after the step.
    absent(
        &history(|earlier, _| {
            let second: Value = serde_json::from_str(
                &earlier
                    .to_string()
                    .replace("synthetic:earlier:", "synthetic:second:"),
            )
            .unwrap();
            let mut both = earlier.clone();
            for (arena, rows) in second.as_object().unwrap() {
                both[arena]
                    .as_array_mut()
                    .unwrap()
                    .extend(rows.as_array().unwrap().clone());
            }
            vec![state(1, 1, &both)]
        }),
        1,
    );
    // The stored state is the final geometry under its own ids.
    let geometry = serde_json::to_value(&history(|_, _| Vec::new()).geometry).unwrap();
    absent(&history(|_, _| vec![state(1, 1, &geometry)]), 1);
}

/// `ir` as the decode that stated `losses` leaves it.
fn with_losses(ir: &CadIr, losses: &[cadmpeg_ir::report::loss::LossNote]) -> crate::ModelIr {
    let mut report = crate::Report::default();
    report.extend_from_cadmpeg(losses);
    let mut ir = crate::ModelIr::from(ir.clone());
    ir.read_doubts(report.losses());
    ir
}

#[test]
fn a_step_leaves_a_body_alone_only_when_both_states_hold_the_same_records() {
    let geometry = serde_json::to_value(&history(|_, _| Vec::new()).geometry).unwrap();
    let mut elsewhere = geometry.clone();
    elsewhere["points"][0]["position"] = geometry["points"][1]["position"].clone();
    let unchanged = |ir: &CadIr, step: u32| {
        super::StateIndex::of_model(&with_losses(ir, &[])).unchanged_by(&feature_id(step), CUBE)
    };
    let same = history(|_, _| vec![state(1, 1, &geometry), state(2, 2, &geometry)]);
    assert!(unchanged(&same, 2));
    // No state before the first step holds it.
    assert!(!unchanged(&same, 1));
    let other = history(|_, _| vec![state(1, 1, &elsewhere), state(2, 2, &geometry)]);
    assert!(!unchanged(&other, 2));
    let alone = history(|_, _| vec![state(2, 2, &geometry)]);
    assert!(!unchanged(&alone, 2));
    let given = loss_of(
        "history.state-body-inherited",
        format!("scope {SCOPE}: the states after its timeline items hold the current bodies {CUBE} as the current geometry does, also before the item that makes them."),
    );
    let given = with_losses(&same, &[given]);
    assert!(!super::StateIndex::of_model(&given).unchanged_by(&feature_id(2), CUBE));
}

/// A body the source gave to every state shows nothing of any step.
#[test]
fn a_body_given_to_every_state_is_no_evidence() {
    let geometry = serde_json::to_value(&history(|_, _| Vec::new()).geometry).unwrap();
    let ir = history(|_, _| vec![state(1, 1, &geometry)]);
    let given = |body: &str| {
        format!("scope {SCOPE}: the states after its timeline items hold the current bodies {body} as the current geometry does, also before the item that makes them: they lie in no model blob with a history, and no timeline item is joined to them.")
    };
    for (code, text, shown) in [
        ("history.state-body-inherited", given(CUBE), false),
        ("history.state-member-body-inherited", given(CUBE), false),
        (
            "history.state-body-inherited",
            given("synthetic:other:body#0"),
            true,
        ),
        // Words that no longer read can mean any body.
        (
            "history.state-body-inherited",
            format!("scope {SCOPE}: some bodies are inherited."),
            false,
        ),
    ] {
        let ir = with_losses(&ir, &[loss_of(code, text.clone())]);
        let index = super::StateIndex::of_model(&ir);
        assert_eq!(
            index.stands_as_final(&feature_id(1), &[CUBE]),
            shown,
            "{text}"
        );
        let settled = index.settled_body(&feature_id(1), &[], None, CUBE);
        assert_eq!(
            matches!(settled, super::SettledBody::Held(_)),
            shown,
            "{text}"
        );
    }
}

/// The states from one that fills a gap on can hold the change of a step that comes later.
#[test]
fn a_state_that_fills_a_gap_settles_no_body() {
    let ir = |at: u32| cut_after_a_sketch(|ir| vec![state(1, at, &cube_at(ir, 3.0))]);
    let sketch = feature_id(2);
    let held = |ir: &CadIr, losses: &[_]| {
        let ir = with_losses(ir, losses);
        let settled = settled_in(&super::StateIndex::of_model(&ir));
        matches!(settled, super::SettledBody::Held(_))
    };
    let filled = loss_of(
        "history.state-inferred",
        format!("scope {SCOPE}: the states after features {sketch} are inferred: no timeline item joins the states of Design/BREP.x after state 1."),
    );
    assert!(held(&ir(2), &[]));
    assert!(!held(&ir(2), std::slice::from_ref(&filled)));
    // The state before that step still counts.
    assert!(held(&ir(1), &[filled]));
    // What a step does is known from its kind, also when its own state is not read.
    let unread = loss_of(
        "history.state-unread",
        format!("scope {SCOPE}: the state after feature {sketch} is not stated: its scope tail is not read."),
    );
    assert!(held(&ir(2), &[unread]));
    // Where the rollback marker stands says which steps the design ends with, and nothing of a
    // state stored after a step before it.
    let timeline = ir(2).design.scopes[0].roots[0].as_str().to_owned();
    for timeline in [timeline.as_str(), "test:other"] {
        for code in ["history.rollback-unread", "history.rollback-bound-unread"] {
            let text = format!(
                "timeline {timeline}: rollback marker not read; stated built through its last item"
            );
            assert!(held(&ir(2), &[loss_of(code, text)]), "{timeline}: {code}");
        }
    }
    // These make every state unusable, as they do for the measures of the states.
    for (code, text) in [
        (
            "history.record-framing-failed",
            "a record is cut short.".to_owned(),
        ),
        (
            "history.state-of-a-new-kind",
            format!("scope {SCOPE}: some words."),
        ),
    ] {
        assert!(!held(&ir(2), &[loss_of(code, text)]), "{code}");
    }
}

/// The loss a Fusion decode states, with `message`.
fn loss(message: String) -> cadmpeg_ir::report::loss::LossNote {
    loss_of("history.state-body-omitted", message)
}

fn loss_of(code: &str, message: String) -> cadmpeg_ir::report::loss::LossNote {
    use cadmpeg_ir::report::loss::{LossNote, LossTaxonomy, NamespacedLossKind};
    LossNote::new(
        NamespacedLossKind::new_owned(
            "f3d".to_owned(),
            code.to_owned(),
            LossTaxonomy::GeometryNotTransferred,
        )
        .unwrap(),
        message,
    )
}

/// The loss of a stopped history that holds `bodies`.
fn stopped(bodies: &str) -> cadmpeg_ir::report::loss::LossNote {
    loss(format!(
        "scope {SCOPE}: the states after its timeline items omit the bodies {bodies} of the head of BREP.x: feature test:design:feature#9 stores state 4 of BREP.x, and the items after it leave that history at state 3."
    ))
}

/// The cube history with a body after its first feature and none after its second, as the
/// decode that stated `losses` leaves it.
fn decoded(losses: &[cadmpeg_ir::report::loss::LossNote]) -> CadIr {
    let ir = history(|earlier, nothing| vec![state(1, 1, earlier), state(2, 2, nothing)]);
    let mut wire = crate::ir_wire::to_value(&ir).unwrap();
    wire["source"] = json!({"identity":{"kind":"unclassified","format":"f3d"},"attributes":{}});
    let mut ir = crate::ir_wire::from_str(&wire.to_string()).unwrap();
    crate::design_history::omitted::record(&mut ir, losses);
    ir
}

#[test]
fn states_that_omit_a_history_prove_no_body_absent_or_alone() {
    for losses in [
        vec![stopped("synthetic:stopped:body#0, synthetic:stopped:body#1")],
        vec![loss(format!(
            "scope {SCOPE}: the states after its timeline items omit the states of BREP.x, whose head names no body: feature test:design:feature#9 stores state 4 of BREP.x, and the items after it leave that history at no state."
        ))],
    ] {
        let ir = decoded(&losses);
        let index = super::StateIndex::new(&ir);
        assert!(index.omits_bodies(&feature_id(2)));
        assert!(index.made_by(&feature_id(1)).is_empty());
        assert!(index.consumed_by(&feature_id(2)).is_empty());
        assert_eq!(index.body_counts(&feature_id(2)), None);
        let unproven = index.changed_bodies(&feature_id(2)).unwrap_err();
        assert!(unproven.contains("leaves bodies out"), "{unproven}");
        assert_eq!(index.new_bodies(&feature_id(2)), None);
        // The body the state does hold stays listed, but not as the only one.
        let input = index.input_topology(&feature_id(2)).unwrap();
        assert_eq!(
            input["bodies"],
            json!(["synthetic:earlier:body#0", "dutchman:omitted-state-bodies"])
        );
    }
}

#[test]
fn a_state_that_holds_the_stopped_history_is_complete() {
    let ir = decoded(&[stopped("synthetic:earlier:body#0")]);
    let index = super::StateIndex::new(&ir);
    // The state before the first feature is not stored; the state after it holds the body.
    assert_eq!(index.made_by(&feature_id(1)).len(), 1);
    assert_eq!(
        index.input_topology(&feature_id(2)).unwrap()["bodies"],
        json!(["synthetic:earlier:body#0"])
    );
    // The state after the second feature holds none of the history.
    assert!(index.consumed_by(&feature_id(2)).is_empty());
}

#[test]
fn other_losses_of_omitted_bodies_change_nothing() {
    let hidden = loss(format!(
        "scope {SCOPE}: the states after its timeline items omit the bodies synthetic:hidden:body#0 of the head of BREP.x: the current geometry omits them, no timeline item consumes them, and no stated state holds them."
    ));
    let ir = decoded(&[hidden]);
    assert!(ir.source.as_ref().unwrap().attributes.is_empty());
    let index = super::StateIndex::new(&ir);
    assert_eq!(index.consumed_by(&feature_id(2)).len(), 1);
    assert_eq!(index.body_counts(&feature_id(2)), Some((1, 0)));
    assert_eq!(
        index.input_topology(&feature_id(2)).unwrap()["bodies"],
        json!(["synthetic:earlier:body#0"])
    );
}

#[test]
fn states_that_omit_a_history_name_no_sole_result_and_bound_no_window() {
    let ir = decoded(&[stopped("synthetic:stopped:body#0")]);
    let index = super::StateIndex::new(&ir);
    assert_eq!(index.sole_result(&feature_id(1)), None);
    assert!(index.input_may_hold_bodies(&feature_id(2)));
    assert!(index.unique_hole_target(&feature_id(2)).is_err());
    let feature = feature_id(2);
    assert!(index
        .body_windows(&std::collections::BTreeSet::from([feature.as_str()]))
        .is_empty());
}

/// The cube as a stored body, with ids of `name`.
fn named_body(earlier: &Value, name: &str) -> Value {
    serde_json::from_str(
        &earlier
            .to_string()
            .replace("synthetic:earlier:", &format!("synthetic:{name}:")),
    )
    .unwrap()
}

fn add(records: &mut Value, more: &Value) {
    for (arena, rows) in more.as_object().unwrap() {
        records[arena]
            .as_array_mut()
            .unwrap()
            .extend(rows.as_array().unwrap().clone());
    }
}

/// Adds the wall of a bore along Z at (5, 5) to the first body of `name`.
fn bore_into(records: &mut Value, name: &str) {
    let mut face = records["faces"]
        .as_array()
        .unwrap()
        .iter()
        .find(|face| {
            face["id"]
                .as_str()
                .unwrap()
                .starts_with(&format!("synthetic:{name}:"))
        })
        .unwrap()
        .clone();
    face["id"] = json!(format!("synthetic:{name}:face#bore"));
    face["surface"] = json!(format!("synthetic:{name}:surface#bore"));
    records["faces"].as_array_mut().unwrap().push(face);
    records["surfaces"].as_array_mut().unwrap().push(json!({
        "id": format!("synthetic:{name}:surface#bore"),
        "geometry": {"kind": "solved", "value": {"kind": "cylinder",
            "origin": xyz([5.0, 5.0, 3.0]), "axis": xyz([0.0, 0.0, 1.0]),
            "ref_direction": xyz([1.0, 0.0, 0.0]), "radius": 2.0}}
    }));
}

/// The history whose decode said that its states leave `omitted` out.
fn leaving_out(omitted: &str, evaluations: impl FnOnce(&Value) -> Vec<Value>) -> CadIr {
    let ir = history(|earlier, _| evaluations(earlier));
    let mut wire = crate::ir_wire::to_value(&ir).unwrap();
    wire["source"] = json!({"identity":{"kind":"unclassified","format":"f3d"},"attributes":{}});
    let mut ir = crate::ir_wire::from_str(&wire.to_string()).unwrap();
    crate::design_history::omitted::record(&mut ir, &[stopped(omitted)]);
    ir
}

#[test]
fn a_change_beside_omitted_bodies_names_the_body_and_its_new_faces() {
    use super::NoChange;

    let final_body = "synthetic:cube:body#0";
    let run = |omitted: &str, bored: &[&str]| {
        let ir = leaving_out(omitted, |earlier| {
            let mut before = earlier.clone();
            add(&mut before, &named_body(earlier, "second"));
            let mut after = before.clone();
            for name in bored {
                bore_into(&mut after, name);
            }
            vec![state(1, 1, &before), state(2, 2, &after)]
        });
        let index = super::StateIndex::new(&ir);
        index.hole_change(&feature_id(2))
    };
    let change = run(final_body, &["second"]).unwrap();
    assert_eq!(change.body, "synthetic:second:body#0");
    assert_eq!(change.new_faces.len(), 1);
    assert_eq!(change.new_faces[0]["kind"], "cylinder");
    // The final faces of the body left out are the cube's six.
    assert_eq!(change.omitted_faces.len(), 6);

    let refused = |result: Result<super::HoleChange, NoChange>| match result {
        Err(NoChange::Refused(reason)) => reason,
        other => panic!("{other:?}"),
    };
    assert!(refused(run(final_body, &["earlier", "second"])).contains("several bodies changed"));
    assert!(refused(run(final_body, &[])).contains("no stored body changed"));
    // A body that the final model doesn't hold can't be compared with the hole.
    assert!(refused(run("synthetic:gone:body#0", &["second"])).contains("final faces"));

    let ir = leaving_out(final_body, |earlier| vec![state(1, 1, earlier)]);
    assert!(matches!(
        super::StateIndex::new(&ir).hole_change(&feature_id(2)),
        Err(NoChange::Unknown(_))
    ));
}

#[test]
fn a_saved_free_edge_is_no_body_that_a_hole_changes() {
    let ir = history(|earlier, _| {
        let mut before = earlier.clone();
        add(&mut before, &named_body(earlier, "second"));
        let mut after = before.clone();
        bore_into(&mut after, "earlier");
        // The free edge exists only after the hole.
        after["bodies"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id":"synthetic:edge:body#0","kind":"wire"}));
        vec![state(1, 1, &before), state(2, 2, &after)]
    });
    let index = super::StateIndex::new(&ir);
    assert_eq!(
        index.unique_hole_target(&feature_id(2)).unwrap(),
        "synthetic:earlier:body#0"
    );
    assert!(index.input_wires(&feature_id(2)).is_empty());
}

#[test]
fn a_saved_free_edge_is_no_body_of_the_input() {
    let input = |free_edges: usize| {
        let ir = history(|earlier, _| {
            let mut before = earlier.clone();
            for at in 0..free_edges {
                before["bodies"]
                    .as_array_mut()
                    .unwrap()
                    .push(json!({"id": format!("synthetic:edge:body#{at}"), "kind": "wire"}));
            }
            vec![state(1, 1, &before)]
        });
        input_topology(&ir, &feature_id(2)).unwrap()
    };
    let plain = input(0);
    assert_eq!(plain["bodies"].as_array().unwrap().len(), 1, "{plain}");
    let saved = input(3);
    for list in ["bodies", "solid_bodies", "faces", "edges", "face_owners"] {
        assert_eq!(saved[list], plain[list], "{list}");
    }
}

#[test]
fn steps_on_an_unchanged_body_share_the_entries_of_their_input_rows() {
    const STEPS: u32 = 8;
    let design = design_only(
        (1..=STEPS)
            .map(|step| feature(step, "Cut", extrude(step, Some(blind(2.0)), cut())))
            .collect(),
        (1..=STEPS).map(|step| square_sketch(step, step)).collect(),
        None,
    );
    let body = elsewhere(&design);
    let mut wire = crate::ir_wire::to_value(&design).unwrap();
    wire["design"]["evaluations"] = (1..=STEPS).map(|step| state(step, step, &body)).collect();
    let ir = crate::ir_wire::from_str(&wire.to_string()).unwrap();
    let mut report = crate::Report::default();
    let (model, _) = crate::design_history::project(&ir, &mut report).unwrap();
    let rows = model["feature_input_topologies"].as_array().unwrap();
    assert!(rows.len() >= 6, "{rows:?}");
    let mut held = None;
    for row in rows {
        let feature = row["input_of"].as_str().unwrap();
        let sampled = written_input(&ir, feature).unwrap();
        // A reader sees the row as it was sampled.
        assert_eq!(*crate::state_parts::whole(&model, row), sampled);
        let entries: usize = [
            "edge_geometry",
            "entity_names",
            "face_geometry",
            "face_owners",
        ]
        .iter()
        .map(|key| sampled[*key].as_array().unwrap().len())
        .sum();
        assert_eq!(*held.get_or_insert(entries), entries);
    }
    // One state's entries, however many steps read it.
    assert!(held.is_some_and(|entries| entries > 0));
    assert_eq!(
        model[crate::state_parts::ARENA].as_array().map(Vec::len),
        held
    );
}

/// Adds a second body, with ids of its own, to each state of `design` that is stored whole.
fn add_a_second_body(design: &mut Value) {
    for evaluation in design["evaluations"].as_array_mut().unwrap() {
        let records = &mut evaluation["content"]["delta"]["records"];
        if records["faces"].as_array().is_none_or(Vec::is_empty) {
            continue;
        }
        let second: Value = serde_json::from_str(
            &records
                .to_string()
                .replace("synthetic:earlier:", "synthetic:second:"),
        )
        .unwrap();
        for (arena, rows) in records.as_object_mut().unwrap() {
            if let (Some(rows), Some(more)) = (rows.as_array_mut(), second[arena].as_array()) {
                rows.extend(more.iter().cloned());
            }
        }
    }
}

/// The input row of the feature `n` that no selection pins.
fn own_input(plan: &crate::design_history::Plan<'_>, n: u32) -> Value {
    let id = feature_id(n);
    plan.input_topologies
        .iter()
        .find(|row| row["input_of"] == id && row.get("selection_at").is_none())
        .map(|row| plan.whole(row).into_owned())
        .unwrap()
}

#[test]
fn the_pass_gives_each_reader_the_answer_it_gets_alone() {
    use std::collections::{BTreeMap, BTreeSet};
    for (stored, two_bodies) in [
        (Stored::Whole, false),
        (Stored::Forward, false),
        (Stored::Backward, false),
        (Stored::Whole, true),
        (Stored::Forward, true),
        (Stored::Backward, true),
    ] {
        let case = format!("{stored:?}, two bodies: {two_bodies}");
        let mut wire = crate::ir_wire::to_value(&long_history(stored)).unwrap();
        if two_bodies {
            add_a_second_body(&mut wire["design"]);
        }
        let ir = crate::ir_wire::from_value(wire.clone()).unwrap();
        let from_pinned = |n: u32| {
            let mut operation = extrude(1, Some(blind(2.0)), new_body());
            operation["value"]["span"] = json!({"start":{"value":{"target":{
                "at":pin(n),"picks":{"kind":"named","value":[{
                    "target":{"kind":"feature_result","value":feature_id(1)},
                    "resolved":[{"kind":"face","value":"synthetic:earlier:face#0"}]}]}}}}});
            operation
        };
        let unread = json!({"kind":"selected","at":{"kind":"input"},"picks":{"kind":"unread"}});
        for (n, operation) in [
            (100, json!({"kind":"shell","value":{}})),
            (110, json!({"kind":"hole","value":{"targets":unread}})),
            (120, from_pinned(4)),
            // The state before the step is its input, not an earlier state.
            (125, from_pinned(124)),
        ] {
            wire["design"]["features"]
                .as_array_mut()
                .unwrap()
                .iter_mut()
                .find(|row| row["id"] == feature_id(n))
                .unwrap()["definition"]["operation"] = operation;
        }
        let mut plan = crate::design_history::Plan::new(&wire["design"]).unwrap();
        work();
        crate::design_history::state_pass::read(
            &mut plan,
            &super::StateIndex::new(&ir),
            &BTreeSet::new(),
        );
        let done = work();
        assert!(done.composed.values().all(|n| *n == 1), "{case}");
        assert!(done.sampled.values().all(|n| *n == 1), "{case}");

        // Each answer again, from an index that is asked for nothing else.
        let alone = || super::StateIndex::new(&ir);
        let shell = alone().shell_result(&feature_id(100));
        assert_eq!(shell.is_some(), !two_bodies, "{case}");
        assert_eq!(own_input(&plan, 100).get("shell_result"), shell.as_ref());
        let holes = if two_bodies {
            BTreeMap::from([(
                feature_id(110),
                alone().unique_hole_target(&feature_id(110)),
            )])
        } else {
            BTreeMap::new()
        };
        assert_eq!(plan.hole_targets, holes, "{case}");
        let faces = BTreeSet::from(["synthetic:earlier:face#0"]);
        let held = alone()
            .pinned_faces(&feature_id(120), &pin(4), &faces)
            .unwrap();
        assert_eq!(
            plan.pinned_faces,
            BTreeMap::from([((feature_id(120), feature_id(4)), held)]),
            "{case}"
        );
        assert!(!plan.stored_inputs.is_empty(), "{case}");
        for id in &plan.order.members {
            assert_eq!(
                plan.stored_inputs.contains(id),
                plan.joins_unread_targets(id) && alone().input_may_hold_bodies(id),
                "{case} {id}"
            );
        }
        let named = plan.named_producers();
        assert!(!named.is_empty());
        for id in named {
            let window = alone()
                .body_windows(&BTreeSet::from([id]))
                .remove(id)
                .map(|window| (window.bodies, window.stored_after));
            let read = plan
                .target_windows
                .get(id)
                .map(|window| (window.bodies.clone(), window.stored_after.clone()));
            assert_eq!(read, window, "{case} {id}");
            assert_eq!(
                plan.target_producers.get(id).cloned(),
                alone().new_bodies(id),
                "{case} {id}"
            );
        }
    }
}

#[test]
fn the_pass_marks_a_corner_whose_step_changes_the_stored_body() {
    for changes in [false, true] {
        let ir = history(|earlier, nothing| {
            let after = if changes { nothing } else { earlier };
            vec![state(1, 1, earlier), state(2, 2, after)]
        });
        let mut wire = crate::ir_wire::to_value(&ir).unwrap();
        wire["design"]["features"][1]["definition"]["operation"] =
            json!({"kind":"sheet_metal","value":{"kind":{"kind":"unchanged_corner"}}});
        let mut plan = crate::design_history::Plan::new(&wire["design"]).unwrap();
        crate::design_history::state_pass::read(
            &mut plan,
            &super::StateIndex::new(&ir),
            &std::collections::BTreeSet::new(),
        );
        assert_eq!(
            own_input(&plan, 2).get("corner_changes"),
            changes.then_some(json!(true)).as_ref()
        );
    }
}

/// States that bound no window are passed over by every window that meets them.
#[test]
fn a_window_ends_at_the_next_state_that_resolves() {
    let mut ir = long_history(Stored::Whole);
    // The states after steps 3 to 6 build on a position the design does not have.
    let unresolved = [3, 4, 5, 6].map(|n| format!("test:design:evaluation#{n}"));
    for evaluation in ir
        .design
        .evaluations
        .iter_mut()
        .filter(|evaluation| unresolved.iter().any(|id| id == evaluation.id.as_str()))
    {
        evaluation.content.as_mut().unwrap().base =
            serde_json::from_value(json!({"kind":"current","value":
                {"kind":"after","value":{"kind":"feature","value":feature_id(999)}}}))
            .unwrap();
    }
    let index = super::StateIndex::new(&ir);
    let ids: Vec<String> = (1..=8).map(feature_id).collect();
    let named = ids.iter().map(String::as_str).collect();
    let windows = index.windows(&named);
    // In any order, each window ends where it does when it is read alone.
    for at in [4, 2, 5, 3, 0, 7, 1, 6] {
        let window = index.body_window(&windows, &ids[at]).unwrap();
        let expected = if (2..6).contains(&at) { 6 } else { at };
        assert_eq!(window.stored_after, ids[expected], "{at}");
        // The last state before steps 4 to 7 does not resolve, so all bodies count as new.
        let unknown = at == 0 || (3..=6).contains(&at);
        assert_eq!(window.bodies.is_empty(), !unknown, "{at}");
    }
}

/// A step that moves faces keeps their identities: only the surfaces show that the body stood
/// elsewhere before it.
#[test]
fn a_body_stood_elsewhere_when_its_faces_lie_on_other_surfaces() {
    for (moved, renumbered, renamed, expected) in [
        (true, false, false, true),
        (false, false, false, false),
        (false, true, false, false),
        (true, false, true, false),
    ] {
        let ir = history(|earlier, _| {
            let mut text = serde_json::to_string(earlier).unwrap();
            if !renamed {
                text = text.replace("synthetic:earlier:", "synthetic:cube:");
            }
            let mut records: Value = serde_json::from_str(&text).unwrap();
            let surface = records["faces"][0]["surface"].as_str().unwrap().to_owned();
            if moved {
                let row = records["surfaces"]
                    .as_array_mut()
                    .unwrap()
                    .iter_mut()
                    .find(|row| row["id"] == surface.as_str())
                    .unwrap();
                let origin = &mut row["geometry"]["value"]["origin"]["x"];
                *origin = json!(origin.as_f64().unwrap() + 5.0);
            }
            if renumbered {
                let text = records.to_string().replace(
                    &format!("\"{surface}\""),
                    "\"synthetic:cube:surface#again\"",
                );
                records = serde_json::from_str(&text).unwrap();
            }
            vec![state(1, 1, &records)]
        });
        let index = super::StateIndex::new(&ir);
        let body = "synthetic:cube:body#0";
        let stood = index.stood_elsewhere(&feature_id(1), &[body]);
        assert_eq!(
            stood.is_some_and(|stood| stood.len() == 1 && stood[0].id == body),
            expected,
            "moved {moved}, renumbered {renumbered}, renamed {renamed}"
        );
        assert!(index.stood_elsewhere(&feature_id(2), &[body]).is_none());
    }
}

/// A state right after the first step holding the final cube proves it stood there as the
/// design ends; one point elsewhere, or another body, proves nothing.
#[test]
fn a_body_stands_as_final_only_when_every_record_matches() {
    for (moved, renamed, expected) in [
        (false, false, true),
        (true, false, false),
        (false, true, false),
    ] {
        let ir = history(|earlier, _| {
            let mut records = earlier.clone();
            if !renamed {
                let text = serde_json::to_string(earlier).unwrap();
                records =
                    serde_json::from_str(&text.replace("synthetic:earlier:", "synthetic:cube:"))
                        .unwrap();
            }
            if moved {
                records["points"][0]["position"] = records["points"][1]["position"].clone();
            }
            vec![state(1, 1, &records)]
        });
        let index = super::StateIndex::new(&ir);
        assert_eq!(
            index.stands_as_final(&feature_id(1), &["synthetic:cube:body#0"]),
            expected,
            "moved {moved}, renamed {renamed}"
        );
        assert!(!index.stands_as_final(&feature_id(2), &["synthetic:cube:body#0"]));
        assert!(!index.stands_as_final(&feature_id(1), &[]));
    }
}

#[test]
fn the_bodies_each_step_changes_are_found_from_states_composed_at_most_twice() {
    let steps: Vec<String> = (1..=STEPS).map(feature_id).collect();
    let mut expected = None;
    for stored in [Stored::Whole, Stored::Forward, Stored::Backward] {
        let ir: crate::ModelIr = long_history(stored).into();
        work();
        let reasons = crate::assembly::unclaimed_steps(&ir, &steps);
        let done = work();
        assert!(done.composed.len() > super::KEPT_STATES, "{stored:?}");
        // Once for what each step made, and once for where a sketch of another part lies.
        assert!(done.composed.values().all(|n| *n <= 2), "{stored:?}");
        assert_eq!(reasons.len(), steps.len(), "{stored:?}");
        // A state stored whole is no difference around one step, so it shows less than a state
        // stored as a change. Both orders of changes show the same.
        if stored != Stored::Whole {
            assert_eq!(
                *expected.get_or_insert_with(|| reasons.clone()),
                reasons,
                "{stored:?}"
            );
        }
    }
}

#[test]
fn large_states_make_room_by_their_records() {
    let ir = long_history(Stored::Whole);
    let mut index = super::StateIndex::new(&ir);
    let size = index
        .resolve(&ir.design.evaluations[0])
        .unwrap()
        .held_records();
    assert!(size > 0);
    index.record_room = size * 6;
    for evaluation in &ir.design.evaluations[1..20] {
        index.resolve(evaluation).unwrap();
    }
    assert_eq!(index.resolved.borrow().len(), 6);
    // The states on both sides of a step stay whatever their size.
    index.record_room = 0;
    for evaluation in &ir.design.evaluations[20..30] {
        index.resolve(evaluation).unwrap();
    }
    assert_eq!(index.resolved.borrow().len(), super::FEWEST_KEPT_STATES);
}

/// Projects a Move of the cube, picked by the source's own record, as [`stepped_after`] does.
fn moved_after(
    between: Vec<Value>,
    pick: &Value,
    to: &Value,
    evaluations: impl FnOnce(&Value) -> Vec<Value>,
) -> (Value, String) {
    let shift = json!({"kind":"transform_bodies","value":{
        "bodies":{"at":{"kind":"input"},"picks":{"kind":"named","value":[pick]}},
        "mode":{"kind":"move"},
        "transformation":{"steps":[{"kind":"point_to_point","value":{
            "from":construction(xyz([0.0; 3])),"to":to}}]},
        "native_options":{},"source_settings":{}}});
    stepped_after(between, "Shift", shift, evaluations)
}

/// Projects the step `name` that does `operation`, after a base extrude and the steps `between`.
/// `evaluations` gets the state's records with more faces than are sampled, so that only its
/// bodies can be read. Returns the step's operation and the report's messages.
fn stepped_after(
    between: Vec<Value>,
    name: &str,
    operation: Value,
    evaluations: impl FnOnce(&Value) -> Vec<Value>,
) -> (Value, String) {
    let mut features = vec![feature(1, "Base", extrude(1, Some(blind(5.0)), new_body()))];
    features.extend(between);
    let mover = u32::try_from(features.len()).unwrap() + 1;
    features.push(feature(mover, name, operation));
    let mut sketches = vec![square_sketch(1, 1)];
    if mover > 2 {
        sketches.push(square_sketch(2, 2));
    }
    let ir = design_only(features, sketches, None);
    let mut records = serde_json::to_value(&ir.geometry).unwrap();
    let faces = records["faces"].as_array_mut().unwrap();
    let face = faces[0].clone();
    for n in 0..=super::SAMPLED_EDGES {
        let mut more = face.clone();
        more["id"] = json!(format!("synthetic:many:face#{n}"));
        faces.push(more);
    }
    let mut wire = crate::ir_wire::to_value(&ir).unwrap();
    wire["design"]["evaluations"] = Value::Array(evaluations(&records));
    let ir = crate::ir_wire::from_str(&wire.to_string()).unwrap();
    assert!(input_topology(&ir, &feature_id(mover)).is_none());
    let mut report = crate::Report::default();
    let (rows, _) = crate::design_history::project(&ir, &mut report).unwrap();
    let row = rows["features"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == feature_id(mover))
        .unwrap()["definition"]["value"]
        .clone();
    let messages = report
        .losses()
        .iter()
        .map(|loss| loss.detail.clone())
        .collect::<Vec<_>>()
        .join("\n");
    (row, messages)
}

/// A pick that names the cube by the source's own record and by the body it resolves to.
fn native_cube() -> Value {
    json!({"target":{"kind":"native","value":{}},
        "native":{"codec":"f3d","value":{"kind":"integers","value":[3]}},
        "resolved":[{"kind":"body","value":"synthetic:cube:body#0"}]})
}

/// A split of the picked `body` by the XY plane, which keeps every piece.
fn split_by_the_xy_plane(body: &str) -> Value {
    let mut pick = native_cube();
    pick["resolved"][0]["value"] = json!(body);
    json!({"kind":"split","value":{"mode":{"kind":"by_tools",
        "targets":{"at":{"kind":"input"},"picks":{"kind":"named","value":[pick]}},
        "tools":{"kind":"plane","inputs":[{
            "role":{"subject":"whole","relation":{"kind":"coincident"}},
            "reference":{"kind":"picks","value":{"at":{"kind":"input"},"picks":{"kind":"named",
                "value":[{"target":{"kind":"principal","value":{"entity":"xy_plane"}}}]}}}}],
            "after":[],"resolved_in":{}},
        "kept":{"kind":"all","value":{"form":"bodies"}}},
        "native_options":{},"source_settings":{}}})
}

#[test]
fn a_split_of_a_whole_body_by_a_plane_needs_only_the_bodies_of_its_input() {
    let cube = "synthetic:cube:body#0";
    // The state right before the split, and one that only a sketch and a plane follow.
    for between in [vec![], vec![sketch_feature(2), plane_feature(3)]] {
        let (row, messages) =
            stepped_after(between, "Split", split_by_the_xy_plane(cube), |records| {
                vec![state(1, 1, records)]
            });
        assert_eq!(row["kind"], "split_body", "{row} {messages}");
        assert_eq!(row["value"]["targets"]["value"]["bodies"], json!([cube]));
        assert_eq!(row["value"]["pieces"], "all");
    }
}

#[test]
fn a_split_takes_only_a_body_that_its_large_input_holds() {
    let other = "synthetic:other:body#0";
    for (picked, held) in [(other, true), ("synthetic:cube:body#0", false)] {
        let (row, messages) =
            stepped_after(vec![], "Split", split_by_the_xy_plane(picked), |records| {
                let mut records = records.clone();
                records["bodies"][0]["id"] = json!(other);
                records["regions"][0]["body"] = json!(other);
                vec![state(1, 1, &records)]
            });
        assert_eq!(row["kind"] == "split_body", held, "{row} {messages}");
    }
}

#[test]
fn a_move_of_a_whole_body_needs_only_the_bodies_of_its_input() {
    let to = construction(xyz([3.0, 0.0, 0.0]));
    // The state right before the Move, and one that only a sketch and a plane follow.
    for (between, stored) in [
        (vec![], 1),
        (vec![sketch_feature(2), plane_feature(3)], 1),
        (vec![sketch_feature(2), plane_feature(3)], 2),
    ] {
        let (row, messages) = moved_after(between, &native_cube(), &to, |records| {
            vec![state(1, stored, records)]
        });
        assert_eq!(row["kind"], "move_body", "{row} {messages}");
        assert_eq!(row["value"]["translation"], xyz([3.0, 0.0, 0.0]));
        assert_eq!(
            row["value"]["bodies"]["value"]["bodies"],
            json!(["synthetic:cube:body#0"])
        );
    }
}

#[test]
fn a_move_after_an_unstored_change_or_an_unsure_state_is_refused() {
    let to = construction(xyz([3.0, 0.0, 0.0]));
    let changed = || vec![feature(2, "Hole", extrude(2, Some(blind(2.0)), cut()))];
    let (row, messages) = moved_after(changed(), &native_cube(), &to, |records| {
        vec![state(1, 1, records)]
    });
    assert_ne!(row["kind"], "move_body", "{row}");
    assert!(
        messages.contains("its input topology is missing"),
        "{messages}"
    );
    // Two states at one place prove nothing either.
    let (row, _) = moved_after(vec![sketch_feature(2)], &native_cube(), &to, |records| {
        vec![state(1, 1, records), state(2, 1, records)]
    });
    assert_ne!(row["kind"], "move_body", "{row}");
    // A state that is out of date at another place is not carried to the Move.
    let (row, _) = moved_after(vec![sketch_feature(2)], &native_cube(), &to, |records| {
        let mut first = state(1, 1, records);
        first["status"] = json!("stale");
        vec![first]
    });
    assert_ne!(row["kind"], "move_body", "{row}");
}

#[test]
fn a_move_takes_the_bodies_of_an_out_of_date_state_at_its_own_place() {
    let to = construction(xyz([3.0, 0.0, 0.0]));
    // With no step between them, the state after the first step stands right before the Move.
    let (row, messages) = moved_after(Vec::new(), &native_cube(), &to, |records| {
        let mut first = state(1, 1, records);
        first["status"] = json!("stale");
        vec![first]
    });
    assert_eq!(row["kind"], "move_body", "{row} {messages}");
}

#[test]
fn a_move_of_a_body_its_input_does_not_hold_takes_the_one_the_states_show_moved() {
    // Two bodies; the second goes `moved` along X, under the id `after`, and the Move states 3.
    let project = |moved: f64, after: &str| {
        let pick = json!({"target":{"kind":"native","value":{}},
            "native":{"codec":"f3d","value":{"kind":"integers","value":[3]}},
            "resolved":[{"kind":"body","value":"synthetic:later:body#0"}]});
        let ir = design_only(
            vec![
                feature(1, "Base", extrude(1, Some(blind(5.0)), new_body())),
                feature(
                    2,
                    "Shift",
                    json!({"kind":"transform_bodies","value":{
                        "bodies":{"at":{"kind":"input"},"picks":{"kind":"named","value":[pick]}},
                        "mode":{"kind":"move"},
                        "transformation":{"steps":[{"kind":"point_to_point","value":{
                            "from":construction(xyz([0.0; 3])),
                            "to":construction(xyz([3.0, 0.0, 0.0]))}}]},
                        "native_options":{},"source_settings":{}}}),
                ),
            ],
            vec![square_sketch(1, 1)],
            None,
        );
        let earlier = elsewhere(&ir);
        let still = placed_copy(&earlier, "still", 50.0);
        let before = joined(&still, &placed_copy(&earlier, "mover", 20.0));
        let after = joined(&still, &placed_copy(&earlier, after, 20.0 + moved));
        let mut wire = crate::ir_wire::to_value(&ir).unwrap();
        wire["design"]["evaluations"] = json!([state(1, 1, &before), state(2, 2, &after)]);
        let ir = crate::ir_wire::from_str(&wire.to_string()).unwrap();
        let mut report = crate::Report::default();
        let (rows, _) = crate::design_history::project(&ir, &mut report).unwrap();
        let row = rows["features"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"] == feature_id(2))
            .unwrap()["definition"]["value"]
            .clone();
        let messages: Vec<String> = report.losses().iter().map(|l| l.detail.clone()).collect();
        (row, messages.join("\n"))
    };
    for after in ["mover", "later"] {
        let (row, messages) = project(3.0, after);
        assert_eq!(row["kind"], "move_body", "{row} {messages}");
        assert_eq!(
            row["value"]["bodies"]["value"]["bodies"],
            json!(["synthetic:mover:body#0"])
        );
    }
    // The body that changed did not move as the step states, so it need not be the picked one.
    let (row, messages) = project(4.0, "mover");
    assert_ne!(row["kind"], "move_body", "{row}");
    assert!(messages.contains("moved as the step states"), "{messages}");
}

/// The records of `earlier` renamed to `name` and placed `x` along X.
fn placed_copy(earlier: &Value, name: &str, x: f64) -> Value {
    let mut copy: Value = serde_json::from_str(
        &earlier
            .to_string()
            .replace("synthetic:earlier:", &format!("synthetic:{name}:")),
    )
    .unwrap();
    copy["bodies"][0]["transform"] = json!([
        [1.0, 0.0, 0.0, x],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0]
    ]);
    copy
}

fn joined(first: &Value, second: &Value) -> Value {
    let mut all = first.clone();
    for (arena, rows) in second.as_object().unwrap() {
        all[arena]
            .as_array_mut()
            .unwrap()
            .extend(rows.as_array().unwrap().clone());
    }
    all
}

const PASTE: &str = "f3d:design:feature#2";
const OTHER: &str = "test:design:product-definition#2";

/// The one source a paste states: the body `resolved`, or only the source's own record of it.
fn paste_source(resolved: Option<&str>) -> Value {
    let mut pick = json!({"target":{"kind":"native","value":{}},
        "native":{"codec":"f3d","value":{"kind":"integers","value":[41]}}});
    if let Some(body) = resolved {
        pick["resolved"] = json!([{"kind":"body","value":body}]);
    }
    json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[pick]}})
}

fn copy_of(resolved: Option<&str>) -> Value {
    json!({"kind":"extract","value":{"source":paste_source(resolved),
        "native_options":{},"source_settings":{}}})
}

/// The bodies `(name, x)` of one state, and the definition that owns each, where it is stated.
type Held<'a> = &'a [(&'a str, f64, Option<&'a str>)];

/// Projects a base extrude and the paste `operation`, with `before` and `after` stored around
/// the paste. Returns the paste's row and the report's messages.
fn project_paste(operation: Value, before: Option<Held>, after: Held) -> (Value, String) {
    project_paste_with(operation, before, after, &[], |_| {})
}

/// [`project_paste`], after the reader reported `losses` as `(code, text)`, with the document
/// changed by `edit`.
fn project_paste_with(
    operation: Value,
    before: Option<Held>,
    after: Held,
    losses: &[(&str, &str)],
    edit: impl FnOnce(&mut Value),
) -> (Value, String) {
    let ir = design_only(
        vec![
            feature(1, "Base", extrude(1, Some(blind(5.0)), new_body())),
            feature(2, "Paste", operation),
        ],
        vec![square_sketch(1, 1)],
        None,
    );
    let earlier = elsewhere(&ir);
    let stored = |n: u32, held: Held| {
        let records = held
            .iter()
            .map(|(name, x, _)| placed_copy(&earlier, name, *x))
            .reduce(|all, more| joined(&all, &more))
            .unwrap();
        let mut row = state(n, n, &records);
        for (name, _, owner) in held {
            if let Some(owner) = owner {
                row["content"]["delta"]["owners"][format!("synthetic:{name}:body#0")] =
                    json!(owner);
            }
        }
        row
    };
    let mut wire = crate::ir_wire::to_value(&ir).unwrap();
    wire["model"]["product_definitions"]
        .as_array_mut()
        .unwrap()
        .push(
            json!({"id": OTHER, "storage": {"kind": "embedded"}, "bom_properties": {},
            "bodies": [], "occurrences": [], "instance_bodies": []}),
        );
    let mut states: Vec<Value> = before.map(|held| stored(1, held)).into_iter().collect();
    states.push(stored(2, after));
    wire["design"]["evaluations"] = Value::Array(states);
    edit(&mut wire);
    let text = wire.to_string().replace(&feature_id(2), PASTE);
    let ir = crate::ir_wire::from_str(&text).unwrap();
    let mut report = Report::default();
    for (code, text) in losses {
        let text = format!("scope {SCOPE}: {text}");
        report.push_coded(crate::Severity::Info, *code, code, text);
    }
    let (rows, _) = crate::design_history::project(&ir, &mut report).unwrap();
    let row = rows["features"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == PASTE)
        .unwrap()
        .clone();
    let messages: Vec<String> = report.losses().iter().map(|l| l.detail.clone()).collect();
    (row, messages.join("\n"))
}

const SOURCE: &str = "synthetic:source:body#0";

#[test]
fn a_paste_can_name_the_occurrence_its_source_was_picked_on() {
    let step = |id: &str| json!([{"occurrence": {"kind": "occurrence", "value": id}}]);
    let mut operation = copy_of(Some(SOURCE));
    operation["value"]["source"]["picks"]["value"][0]["context"] = json!({"kind": "in_context",
        "value": {"assembly": {"definition": SCOPE},
            "own": step("test:model:occurrence#1"), "target": step("test:model:occurrence#2")}});
    let source = ("source", 20.0, Some(SCOPE));
    let project = |pasted| {
        project_paste(
            operation.clone(),
            Some(&[source]),
            &[source, ("pasted", 20.0, Some(pasted))],
        )
    };
    let (row, messages) = project(SCOPE);
    let copy = &row["definition"]["value"];
    assert_eq!(copy["kind"], "move_body", "{row} {messages}");
    assert_eq!(copy["value"]["bodies"]["value"]["bodies"], json!([SOURCE]));
    // In another component it is a stored body, as it is without the occurrence.
    let (row, messages) = project(OTHER);
    let stored = &row["definition"]["value"];
    assert_eq!(stored["kind"], "base_feature", "{row} {messages}");
    assert_eq!(stored["value"].get("unsourced"), None, "{row}");
    // A body that lies elsewhere is no copy of the picked one, whichever occurrence it was on.
    let (row, messages) = project_paste(
        operation.clone(),
        Some(&[source]),
        &[source, ("pasted", 50.0, Some(SCOPE))],
    );
    assert_ne!(
        row["definition"]["value"]["kind"], "move_body",
        "{messages}"
    );
}

#[test]
fn a_copied_body_is_rebuilt_from_the_source_the_states_prove() {
    // With one component's owner on both sides, and with none stated, as in a part's slice.
    for owner in [None, Some(SCOPE)] {
        let source = ("source", 20.0, owner);
        let (row, messages) = project_paste(
            copy_of(Some(SOURCE)),
            Some(&[source, ("other", 60.0, owner)]),
            &[source, ("other", 60.0, owner), ("pasted", 20.0, owner)],
        );
        let operation = &row["definition"]["value"];
        assert_eq!(operation["kind"], "move_body", "{row} {messages}");
        assert_eq!(operation["value"]["copies"], 1);
        assert_eq!(operation["value"]["translation"], xyz([0.0; 3]));
        assert_eq!(
            operation["value"]["bodies"]["value"]["bodies"],
            json!([SOURCE])
        );
        // The writer has the stored copy at hand where it has no source body to copy.
        assert_eq!(
            operation["value"]["stored"],
            json!(["synthetic:pasted:body#0"])
        );
        assert_eq!(row["outputs"], json!(["synthetic:pasted:body#0"]));
    }
}

/// Why a paste's row holds its bodies as stored ones instead of a copy.
fn unsourced(row: &Value) -> &str {
    let why = row["definition"]["value"]["value"]["unsourced"]
        .as_str()
        .unwrap_or_default();
    // The step was written, so its note must not read like a refusal.
    assert!(!why.contains("not supported"), "{why}");
    why
}

#[test]
fn a_copy_whose_source_the_states_do_not_prove_is_a_stored_body() {
    let source = ("source", 20.0, None);
    let other = ("other", 60.0, None);
    let pasted = ("pasted", 20.0, None);
    let stored = |operation: Value, before: Held, after: Held, reason: &str| {
        let (row, messages) = project_paste(operation, Some(before), after);
        let held = &row["definition"]["value"];
        assert_eq!(held["kind"], "base_feature", "{row} {messages}");
        assert_eq!(
            held["value"]["bodies"]["value"]["bodies"],
            json!(["synthetic:pasted:body#0"])
        );
        assert_eq!(row["outputs"], json!(["synthetic:pasted:body#0"]));
        assert!(unsourced(&row).contains(reason), "{row}");
    };
    let shape = "is not the shape of the source body it states";
    // The pick names another body than the one that was copied.
    stored(
        copy_of(Some("synthetic:other:body#0")),
        &[source, other],
        &[source, other, pasted],
        shape,
    );
    stored(
        copy_of(Some(SOURCE)),
        &[source],
        &[source, ("pasted", 21.0, None)],
        shape,
    );
    stored(
        copy_of(None),
        &[source],
        &[source, pasted],
        "its source body is not resolved",
    );
    stored(
        copy_of(Some(SOURCE)),
        &[other],
        &[other, pasted],
        "its source body is not in the state before it",
    );
}

#[test]
fn a_copy_whose_stored_result_is_not_clear_is_refused() {
    let source = ("source", 20.0, None);
    let other = ("other", 60.0, None);
    let pasted = ("pasted", 20.0, None);
    let refused = |operation: Value, before: Option<Held>, after: Held, reason: &str| {
        let (row, messages) = project_paste(operation, before, after);
        assert_eq!(row["definition"]["value"]["kind"], "native", "{row}");
        assert!(messages.contains(reason), "{messages}");
    };
    let copy = || copy_of(Some(SOURCE));
    // Another body changes its shape or goes, more bodies come, or the state before is not
    // stored.
    refused(
        copy(),
        Some(&[source, other]),
        &[source, ("other", 61.0, None), pasted],
        "changing other bodies",
    );
    refused(copy(), Some(&[source]), &[pasted], "changing other bodies");
    refused(
        copy(),
        Some(&[source]),
        &[source, pasted, other],
        "2 new bodies where it pastes 1",
    );
    refused(copy(), None, &[source, pasted], "input");
    refused(copy_of(None), None, &[source, pasted], "input");
}

#[test]
fn a_paste_beside_a_body_that_only_changed_its_records_is_a_stored_body() {
    let source = ("source", 20.0, None);
    let (row, messages) = project_paste_with(
        copy_of(Some(SOURCE)),
        Some(&[source]),
        &[source, ("pasted", 20.0, None)],
        &[],
        |wire| {
            let records = &mut wire["design"]["evaluations"][1]["content"]["delta"]["records"];
            let body = records["bodies"]
                .as_array_mut()
                .unwrap()
                .iter_mut()
                .find(|row| row["id"] == SOURCE)
                .unwrap();
            body["name"] = json!("Renamed");
        },
    );
    let kind = &row["definition"]["value"]["kind"];
    assert_eq!(kind, "base_feature", "{row} {messages}");
    assert!(unsourced(&row).contains("changing other bodies"), "{row}");
}

#[test]
fn a_paste_beside_too_many_changed_bodies_is_refused() {
    let source = ("source", 20.0, None);
    for (count, kind) in [(16_u32, "base_feature"), (17, "native")] {
        let names: Vec<String> = (0..count).map(|n| format!("beside{n}")).collect();
        let mut held = vec![source];
        for (at, name) in names.iter().enumerate() {
            held.push((name.as_str(), 60.0 + 40.0 * at as f64, None));
        }
        let mut after = held.clone();
        after.push(("pasted", 20.0, None));
        let (row, messages) = project_paste_with(copy_of(None), Some(&held), &after, &[], |wire| {
            let records = &mut wire["design"]["evaluations"][1]["content"]["delta"]["records"];
            for body in records["bodies"].as_array_mut().unwrap() {
                if body["id"].as_str().unwrap().contains(":beside") {
                    body["name"] = json!("Renamed");
                }
            }
        });
        let found = &row["definition"]["value"]["kind"];
        assert_eq!(found, kind, "{count} {messages}");
    }
}

#[test]
fn a_pasted_body_of_an_open_component_has_to_end_where_it_was_pasted() {
    let source = ("source", 20.0, Some(SCOPE));
    // A later item can have moved the body to another component.
    for (end, kind) in [(20.0, "base_feature"), (25.0, "native")] {
        let later = feature(3, "Later", native("f3d:BodyToComponent"));
        let (row, messages) = project_paste_with(
            copy_of(None),
            Some(&[source]),
            &[source, ("pasted", 20.0, Some(SCOPE))],
            &[],
            move |wire| {
                let cube = wire["geometry"].to_string();
                let cube = cube.replace("synthetic:cube:", "synthetic:earlier:");
                let cube = serde_json::from_str(&cube).unwrap();
                wire["geometry"] = joined(&wire["geometry"], &placed_copy(&cube, "pasted", end));
                let member = json!({"kind":"feature","value":later["id"]});
                let design = &mut wire["design"];
                design["features"].as_array_mut().unwrap().push(later);
                let members = &mut design["containers"][0]["value"]["members"];
                members.as_array_mut().unwrap().push(member);
            },
        );
        let found = &row["definition"]["value"]["kind"];
        assert_eq!(found, kind, "{end} {messages}");
    }
}

#[test]
fn several_bodies_copied_in_one_paste_are_stored_bodies() {
    let mut copy = copy_of(Some(SOURCE));
    let picks = &mut copy["value"]["source"]["picks"]["value"];
    let mut second = picks[0].clone();
    second["native"]["value"]["value"] = json!([42]);
    second["resolved"][0]["value"] = json!("synthetic:other:body#0");
    picks.as_array_mut().unwrap().push(second);
    let held = [("source", 20.0, None), ("other", 60.0, None)];
    let made = [("pasted", 20.0, None), ("second", 60.0, None)];
    let (row, messages) = project_paste(
        copy.clone(),
        Some(&held),
        &[held[0], held[1], made[0], made[1]],
    );
    let operation = &row["definition"]["value"];
    assert_eq!(operation["kind"], "base_feature", "{row} {messages}");
    let all = json!(["synthetic:pasted:body#0", "synthetic:second:body#0"]);
    assert_eq!(operation["value"]["bodies"]["value"]["bodies"], all);
    assert!(unsourced(&row).contains("several bodies"), "{row}");
    // One of the two is not there, also when its pick is not resolved.
    let mut unread = copy.clone();
    let pick = unread["value"]["source"]["picks"]["value"][1].as_object_mut();
    pick.unwrap().remove("resolved");
    let one = [held[0], held[1], made[0]];
    for paste in [copy, unread.clone()] {
        let (row, _) = project_paste(paste, Some(&held), &one);
        assert_eq!(row["definition"]["value"]["kind"], "native", "{row}");
    }
    let (row, _) = project_paste(unread, Some(&held), &[held[0], held[1], made[0], made[1]]);
    assert_eq!(row["definition"]["value"]["kind"], "base_feature", "{row}");
}

#[test]
fn a_body_copied_into_another_component_is_a_stored_body() {
    let source = ("source", 20.0, Some(SCOPE));
    // In the other component's coordinates the copy can lie elsewhere.
    let (row, messages) = project_paste(
        copy_of(Some(SOURCE)),
        Some(&[source]),
        &[source, ("pasted", 5.0, Some(OTHER))],
    );
    let operation = &row["definition"]["value"];
    assert_eq!(operation["kind"], "base_feature", "{row} {messages}");
    assert_eq!(
        operation["value"]["bodies"]["value"]["bodies"],
        json!(["synthetic:pasted:body#0"])
    );
    assert!(!row.to_string().contains(SOURCE), "{row}");
    // The timeline is the other component's, and the step states no component.
    assert_eq!(row["product_definition"], OTHER);
    // A body whose owner no state gives belongs to the component whose timeline this is (CADIR
    // §5.4), whichever of the two it is.
    for (from, to, kind) in [
        (Some(SCOPE), None, "move_body"),
        (None, Some(SCOPE), "move_body"),
        (None, Some(OTHER), "base_feature"),
        (Some(OTHER), None, "base_feature"),
    ] {
        let source = ("source", 20.0, from);
        let (row, messages) = project_paste(
            copy_of(Some(SOURCE)),
            Some(&[source]),
            &[source, ("pasted", 20.0, to)],
        );
        let found = &row["definition"]["value"]["kind"];
        assert_eq!(found, kind, "{from:?} {to:?} {messages}");
    }
}

/// A cut and paste as cadmpeg states it: stored bodies linked to a source that goes.
fn cut_of(resolved: Option<&str>) -> Value {
    json!({"kind":"stored","value":{"bodies":["synthetic:pasted:body#0"],"tessellations":[],
        "origin":{"kind":"linked","source":paste_source(resolved)},
        "native_options":{"f3d:source_removed":
            {"kind":"bool","value":{"kind":"literal","value":true}}},
        "source_settings":{}}})
}

#[test]
fn a_cut_body_never_stays_beside_its_paste() {
    use crate::design_history::{kept_copy, KeptCopy};
    let source = ("source", 20.0, Some(SCOPE));
    let elsewhere = ("pasted", 5.0, Some(OTHER));
    let within = ("pasted", 20.0, Some(SCOPE));
    let project = |operation: &Value, after: Held| {
        let (row, messages) = project_paste(operation.clone(), Some(&[source]), after);
        let kept = match kept_copy(PASTE, operation, &row) {
            Some(KeptCopy::Stored(bodies)) => bodies,
            _ => Vec::new(),
        };
        let kind = row["definition"]["value"]["kind"].clone();
        (kind, kept, messages)
    };
    let cut = cut_of(Some(SOURCE));
    // The part the body lands in keeps it as a stored body; the whole design stops there.
    let (kind, kept, messages) = project(&cut, &[elsewhere]);
    assert_eq!(kind, "native");
    assert_eq!(kept, ["synthetic:pasted:body#0"]);
    assert!(messages.contains("into another component"), "{messages}");
    for (operation, after, reason) in [
        (&cut, &[within][..], "takes a body out of its component"),
        // The states still hold the source.
        (&cut, &[source, elsewhere][..], "changing other bodies"),
        (
            &cut_of(None),
            &[elsewhere][..],
            "its source body is not resolved",
        ),
    ] {
        let (kind, kept, messages) = project(operation, after);
        assert_eq!(kind, "native");
        assert!(kept.is_empty(), "{kept:?}");
        assert!(messages.contains(reason), "{messages}");
    }
    // Without the option the states show what goes: a body of the same component would be there
    // twice. One of another component is for its own part to leave.
    let mut plain = cut;
    plain["value"]["native_options"] = json!({});
    for (after, expected) in [
        (&[within][..], "native"),
        (&[elsewhere][..], "base_feature"),
        (&[source, within][..], "base_feature"),
    ] {
        let (kind, _, messages) = project(&plain, after);
        assert_eq!(kind, expected, "{messages}");
    }
}

#[test]
fn a_copy_is_compared_by_its_surfaces_and_not_by_its_corners_alone() {
    let source = ("source", 20.0, None);
    let project = |edit: fn(&mut Value)| {
        project_paste_with(
            copy_of(Some(SOURCE)),
            Some(&[source]),
            &[source, ("pasted", 20.0, None)],
            &[],
            edit,
        )
    };
    let (row, messages) = project(|_| {});
    assert_eq!(
        row["definition"]["value"]["kind"], "move_body",
        "{messages}"
    );
    // The copy's corners stay; one of its planes lies elsewhere.
    let (row, messages) = project(|wire| {
        let records = &mut wire["design"]["evaluations"][1]["content"]["delta"]["records"];
        let surface = records["surfaces"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|row| row["id"].as_str().unwrap().starts_with("synthetic:pasted:"))
            .unwrap();
        fn shift(value: &mut Value) -> bool {
            if let Some(x) = value.pointer_mut("/origin/x") {
                *x = json!(x.as_f64().unwrap() + 0.5);
                return true;
            }
            match value {
                Value::Object(fields) => fields.values_mut().any(shift),
                _ => false,
            }
        }
        assert!(shift(&mut surface["geometry"]));
    });
    let kind = &row["definition"]["value"]["kind"];
    assert_eq!(kind, "base_feature", "{row} {messages}");
    assert!(
        unsourced(&row).contains("is not the shape of the source"),
        "{row}"
    );
}

#[test]
fn a_copy_of_one_of_two_equal_bodies_in_one_place_is_a_stored_body() {
    let source = ("source", 20.0, Some(SCOPE));
    let pasted = ("pasted", 20.0, Some(SCOPE));
    for (twin, kind) in [
        (("twin", 20.0, Some(SCOPE)), "base_feature"),
        (("twin", 21.0, Some(SCOPE)), "move_body"),
        // In another component the same numbers are another place.
        (("twin", 20.0, Some(OTHER)), "move_body"),
    ] {
        let (row, messages) = project_paste(
            copy_of(Some(SOURCE)),
            Some(&[source, twin]),
            &[source, twin, pasted],
        );
        let found = &row["definition"]["value"]["kind"];
        assert_eq!(found, kind, "{messages}");
        let ambiguous = unsourced(&row).contains("another body with the same shape");
        assert_eq!(ambiguous, kind == "base_feature", "{row}");
    }
}

#[test]
fn an_assumed_owner_proves_no_component() {
    let source = ("source", 20.0, Some(SCOPE));
    let after = [source, ("pasted", 5.0, Some(OTHER))];
    let assumed = |body: &str| {
        format!("the states after its timeline items give the bodies {body} of x.smbh the owner {OTHER} of the current bodies of that history; the file states no owner for them.")
    };
    let fallback = |body: &str| {
        format!("the states after its timeline items give the consumed bodies {body} of x.smbh the owner {SCOPE} that their entity cluster places them in, because x.")
    };
    let pasted = "synthetic:pasted:body#0";
    for (code, text, kind) in [
        ("f3d/history.state-owner-assumed", assumed(pasted), "native"),
        (
            "f3d/assembly.component-body-owner-fallback",
            // The states still say for certain what was pasted, and where.
            fallback(SOURCE),
            "base_feature",
        ),
        // A text that names no body can mean any.
        (
            "f3d/assembly.component-body-owner-unresolved",
            "1 solved body binding has no owner.".to_owned(),
            "native",
        ),
        (
            "f3d/assembly.component-body-owner-roster-assumed",
            "1 solved body binding takes the component of a roster as its owner.".to_owned(),
            "native",
        ),
        (
            "f3d/history.state-owner-assumed",
            assumed("synthetic:cube:body#0"),
            "base_feature",
        ),
    ] {
        let (row, messages) = project_paste_with(
            copy_of(Some(SOURCE)),
            Some(&[source]),
            &after,
            &[(code, text.as_str())],
            |_| {},
        );
        assert_eq!(row["definition"]["value"]["kind"], kind, "{messages}");
        let unsure = "do not show for certain which component";
        assert_eq!(messages.contains(unsure), kind == "native", "{messages}");
        let source = text.contains(SOURCE);
        assert_eq!(unsourced(&row).contains(unsure), source, "{row}");
    }
}

#[test]
fn a_later_item_that_can_move_a_body_leaves_the_components_open() {
    let source = ("source", 20.0, Some(SCOPE));
    let project = |later: &str, to: &str| {
        let later = feature(3, "Later", native(later));
        project_paste_with(
            copy_of(Some(SOURCE)),
            Some(&[source]),
            &[source, ("pasted", 20.0, Some(to))],
            &[],
            move |wire| {
                let member = json!({"kind":"feature","value":later["id"]});
                let design = &mut wire["design"];
                design["features"].as_array_mut().unwrap().push(later);
                let members = &mut design["containers"][0]["value"]["members"];
                members.as_array_mut().unwrap().push(member);
            },
        )
    };
    for (later, to, kind) in [
        ("f3d:BodyToComponent", OTHER, "native"),
        ("f3d:Ground", OTHER, "base_feature"),
        // Both end in one component, so one part holds both.
        ("f3d:BodyToComponent", SCOPE, "move_body"),
    ] {
        let (row, messages) = project(later, to);
        let found = &row["definition"]["value"]["kind"];
        assert_eq!(found, kind, "{later} {messages}");
        // The stored copy can have the coordinates of another component.
        assert!(row["definition"]["value"]["value"]["stored"].is_null());
        let open = messages.contains("a later step can have moved");
        assert_eq!(open, kind == "native", "{messages}");
    }
}

#[test]
fn a_pasted_component_stops_the_history_only_when_it_changes_its_own_component() {
    let source = |owner| ("source", 20.0, owner);
    let pasted = |owner| ("pasted", 20.0, owner);
    let (here, there) = (Some(SCOPE), Some(OTHER));
    for (before, after, stops) in [
        (
            Some(&[source(None)][..]),
            &[source(None), pasted(None)][..],
            true,
        ),
        (
            Some(&[source(here)][..]),
            &[source(here), pasted(here)][..],
            true,
        ),
        // Paste New: the body is the new component's.
        (
            Some(&[source(here)][..]),
            &[source(here), pasted(there)][..],
            false,
        ),
        (Some(&[source(here)][..]), &[source(here)][..], false),
        (None, &[source(None), pasted(None)][..], false),
    ] {
        let (row, messages) = project_paste(native("f3d:CopyPaste"), before, after);
        let refused = messages.contains("a pasted component that changes the design's bodies");
        assert_eq!(refused, stops, "{messages}");
        // Under its own kind the writer leaves the step out; under another it stops.
        let own = row["definition"]["value"]["value"]["kind"] == "f3d:CopyPaste";
        assert_eq!(own, !stops, "{row}");
    }
}

#[test]
fn a_body_that_only_changes_its_id_is_no_change_of_a_pasted_component() {
    let source = |owner| ("source", 20.0, owner);
    let pasted = |owner| ("pasted", 20.0, owner);
    let (here, there) = (Some(SCOPE), Some(OTHER));
    for (after, faces, stops) in [
        (&[source(here)][..], "same", false),
        (&[source(here), pasted(there)][..], "same", false),
        // It moved to another component as well.
        (&[source(there)][..], "same", true),
        // Another body was made beside it.
        (&[source(here), pasted(here)][..], "same", true),
        // Its faces go on in two bodies.
        (&[source(here), pasted(here)][..], "split", true),
        // It was cut or joined as well, so one of its faces is another.
        (&[source(here)][..], "changed", true),
    ] {
        let (_, messages) = project_paste_with(
            native("f3d:CopyPaste"),
            Some(&[source(here)]),
            after,
            &[],
            |wire| {
                // The body keeps its faces under a new id.
                let states = wire["design"]["evaluations"].as_array_mut().unwrap();
                let renamed = states[1]
                    .to_string()
                    .replace(SOURCE, "synthetic:new:body#0");
                states[1] = serde_json::from_str(&renamed).unwrap();
                if faces == "changed" {
                    let rows = states[1].pointer("/content/delta/records/faces").unwrap();
                    let face = rows[0]["id"].to_string();
                    let changed = states[1]
                        .to_string()
                        .replace(&face, "\"synthetic:cut:face#0\"");
                    states[1] = serde_json::from_str(&changed).unwrap();
                }
                if faces == "split" {
                    let faces = states[1].pointer_mut("/content/delta/records/faces");
                    let faces = faces.unwrap().as_array_mut().unwrap();
                    let made = faces
                        .iter()
                        .find(|face| face["id"].as_str().unwrap().contains(":pasted:"))
                        .unwrap()["shell"]
                        .clone();
                    let kept = faces
                        .iter_mut()
                        .find(|face| face["id"].as_str().unwrap().contains(":source:"));
                    kept.unwrap()["shell"] = made;
                }
            },
        );
        let refused = messages.contains("a pasted component that changes the design's bodies");
        assert_eq!(refused, stops, "{after:?} {faces}: {messages}");
    }
}

#[test]
fn an_assumed_owner_does_not_show_that_a_renamed_body_stayed() {
    let made = "synthetic:new:body#0";
    let ir = history(|earlier, _| {
        let held = |n: u32, body: &str| {
            let mut row = state(n, n, &placed_copy(earlier, "source", 20.0));
            row["content"]["delta"]["owners"][SOURCE] = json!(SCOPE);
            serde_json::from_str(&row.to_string().replace(SOURCE, body)).unwrap()
        };
        vec![held(1, SOURCE), held(2, made)]
    });
    let mut index = super::StateIndex::new(&ir);
    assert_eq!(index.list_change(&feature_id(2)), None);
    let mut report = crate::Report::default();
    report.push_coded(
        crate::Severity::Info,
        "history",
        "f3d/assembly.component-body-owner-unresolved",
        format!("scope {SCOPE}: 1 solved body binding has no owner."),
    );
    index.doubt(super::Doubts::read(report.losses(), &ir));
    let change = index.list_change(&feature_id(2)).unwrap();
    assert_eq!(change.into_keys().collect::<Vec<_>>(), [made, SOURCE]);
}

#[test]
fn the_pieces_of_a_body_are_what_the_next_state_adds() {
    let body = "synthetic:earlier:body#0";
    let pieces = |ir: &CadIr| super::StateIndex::new(ir).pieces_of(&feature_id(2), body);
    let split = history(|earlier, _| {
        let after = joined(
            &placed_copy(earlier, "left", -20.0),
            &placed_copy(earlier, "right", 20.0),
        );
        vec![state(1, 1, earlier), state(2, 2, &after)]
    });
    let found = pieces(&split).unwrap();
    let ids: Vec<&str> = found.iter().map(|piece| piece.id.as_str()).collect();
    assert_eq!(ids, ["synthetic:left:body#0", "synthetic:right:body#0"]);
    for piece in &found {
        assert_eq!(piece.vertices.len(), 8);
        assert_eq!(piece.flat_faces.len(), 6);
    }
    // Each piece is placed by its own transform.
    assert!(found[0].vertices.iter().all(|at| at[0] < 0.0));
    assert!(found[1].vertices.iter().all(|at| at[0] > 0.0));
    assert!(found[1].flat_faces.iter().all(|(at, _)| at[0] > 0.0));

    // Another body that stays as it is does not matter; one that changes does.
    for (changed, reason) in [(false, None), (true, Some("another body changes"))] {
        let ir = history(|earlier, _| {
            let other = placed_copy(earlier, "other", 50.0);
            let piece = placed_copy(earlier, "left", 0.0);
            let after = if changed {
                piece
            } else {
                joined(&piece, &other)
            };
            vec![state(1, 1, &joined(earlier, &other)), state(2, 2, &after)]
        });
        match reason {
            None => assert_eq!(pieces(&ir).unwrap().len(), 1),
            Some(reason) => assert!(pieces(&ir).unwrap_err().contains(reason)),
        }
    }
}

#[test]
fn the_bodies_a_step_adds_are_those_the_state_before_it_lacks() {
    let ir = history(|earlier, _| {
        let left = placed_copy(earlier, "left", -20.0);
        let right = placed_copy(earlier, "right", 20.0);
        let both = joined(&joined(earlier, &right), &left);
        vec![state(1, 1, earlier), state(2, 2, &both)]
    });
    let index = super::StateIndex::new(&ir);
    let added = |step| index.proven_new_bodies(&feature_id(step));
    assert_eq!(added(1).unwrap(), ["synthetic:earlier:body#0"]);
    assert_eq!(
        added(2).unwrap(),
        ["synthetic:left:body#0", "synthetic:right:body#0"]
    );
    assert!(index.sole_new_body(&feature_id(1)).is_some());
    assert!(index.sole_new_body(&feature_id(2)).is_none());
    // Without a state after the step nothing says what it added.
    let ir = history(|earlier, _| vec![state(1, 1, earlier)]);
    assert_eq!(
        super::StateIndex::new(&ir).proven_new_bodies(&feature_id(2)),
        None
    );
}

#[test]
fn the_bodies_a_step_uses_up_are_read_from_the_states_after_the_steps() {
    let ir = history(|earlier, _| {
        let left = placed_copy(earlier, "left", -20.0);
        let right = placed_copy(earlier, "right", 20.0);
        vec![state(1, 1, &joined(&left, &right)), state(2, 2, &right)]
    });
    let index = super::StateIndex::new(&ir);
    let gone = index.proven_consumed(&feature_id(2)).unwrap();
    assert_eq!(
        gone.into_iter().collect::<Vec<_>>(),
        ["synthetic:left:body#0"]
    );
    assert!(index.proven_consumed(&feature_id(1)).unwrap().is_empty());
    // Without a state after the step nothing says what it used up.
    let ir = history(|earlier, _| vec![state(1, 1, earlier)]);
    assert_eq!(
        super::StateIndex::new(&ir).proven_consumed(&feature_id(2)),
        None
    );
}

#[test]
fn a_move_with_an_unresolved_end_point_names_it() {
    let open = json!({"inputs":[],"after":[],"resolved_in":{}});
    let (row, messages) = moved_after(vec![], &native_cube(), &open, |records| {
        vec![state(1, 1, records)]
    });
    assert_ne!(row["kind"], "move_body", "{row}");
    assert!(
        messages.contains("the end point of its body transform is not resolved"),
        "{messages}"
    );
}

/// The final cube's records, moved along x, as a state of the same body holds them.
fn cube_at(ir: &CadIr, x: f64) -> Value {
    let mut records = serde_json::to_value(&ir.geometry).unwrap();
    for point in records["points"].as_array_mut().unwrap() {
        point["position"]["x"] = json!(point["position"]["x"].as_f64().unwrap() + x);
    }
    records
}

const CUBE: &str = "synthetic:cube:body#0";

/// A body-making step, a sketch, and a cut, with the states `evaluations` gives.
fn cut_after_a_sketch(evaluations: impl FnOnce(&CadIr) -> Vec<Value>) -> CadIr {
    let ir = design_only(
        vec![
            feature(1, "Base", extrude(1, Some(blind(5.0)), new_body())),
            sketch_feature(2),
            feature(3, "Hole", extrude(2, Some(blind(2.0)), cut())),
        ],
        vec![square_sketch(1, 1), square_sketch(2, 2)],
        None,
    );
    let mut wire = crate::ir_wire::to_value(&ir).unwrap();
    wire["design"]["evaluations"] = Value::Array(evaluations(&ir));
    crate::ir_wire::from_str(&wire.to_string()).unwrap()
}

fn settled(ir: &CadIr) -> super::SettledBody {
    settled_in(&super::StateIndex::new(ir))
}

fn settled_in(index: &super::StateIndex<'_>) -> super::SettledBody {
    let (sketch, hole) = (feature_id(2), feature_id(3));
    index.settled_body(&feature_id(1), &[&sketch], Some(&hole), CUBE)
}

#[test]
fn a_body_is_settled_by_the_nearest_state_before_a_step_that_changes_it() {
    // Right after the step, or after the sketch that follows it. The body has the same faces in
    // the final geometry, elsewhere.
    for at in [1, 2] {
        let ir = cut_after_a_sketch(|ir| {
            vec![
                state(1, at, &cube_at(ir, 3.0)),
                state(2, 3, &cube_at(ir, 0.0)),
            ]
        });
        assert!(made_by(&ir, &feature_id(1)).is_empty());
        let super::SettledBody::Held(body) = settled(&ir) else {
            panic!("{at}: {:?}", settled(&ir));
        };
        assert_eq!(body.evaluation, "test:design:evaluation#1");
        assert_eq!(body.id, CUBE);
    }
    // A state after the change shows nothing of the body before it.
    let ir = cut_after_a_sketch(|ir| vec![state(1, 3, &cube_at(ir, 3.0))]);
    assert_eq!(settled(&ir), super::SettledBody::Missing);
    // Neither does one that is out of date.
    let ir = cut_after_a_sketch(|ir| {
        let mut stale = state(1, 1, &cube_at(ir, 3.0));
        stale["status"] = json!("stale");
        vec![stale]
    });
    assert_eq!(settled(&ir), super::SettledBody::Missing);
    // Nor a later one, when the body was not there right after the step.
    let ir =
        cut_after_a_sketch(|ir| vec![state(1, 1, &elsewhere(ir)), state(2, 2, &cube_at(ir, 3.0))]);
    assert_eq!(settled(&ir), super::SettledBody::Missing);
}

/// A step's own captured result can be a copy of the finished body.
#[test]
fn a_captured_result_that_looks_like_the_finished_body_settles_nothing() {
    let with_result = |shift: f64, after: bool| {
        cut_after_a_sketch(move |ir| {
            let mut records = cube_at(ir, shift);
            for surface in records["surfaces"].as_array_mut().unwrap() {
                let x = &mut surface["geometry"]["value"]["origin"]["x"];
                *x = json!(x.as_f64().unwrap() + shift);
            }
            let mut result = state(1, 1, &records);
            result["of"] = json!({"kind": "tool", "value": feature_id(1)});
            let mut states = vec![result];
            if after {
                states.push(state(2, 1, &cube_at(ir, 3.0)));
            }
            states
        })
    };
    let held_by = |ir: &CadIr| match settled(ir) {
        super::SettledBody::Held(body) => Some(body.evaluation),
        _ => None,
    };
    assert_eq!(
        settled(&with_result(0.0, false)),
        super::SettledBody::Missing
    );
    // It does settle the body when the design ends with it elsewhere.
    let own = Some("test:design:evaluation#1".to_owned());
    assert_eq!(held_by(&with_result(3.0, false)), own);
    // And it hides no state stored after the step.
    let stored = Some("test:design:evaluation#2".to_owned());
    assert_eq!(held_by(&with_result(0.0, true)), stored);
}

#[test]
fn a_body_two_states_of_one_place_show_differently_is_not_settled() {
    let twice = |second: f64| {
        cut_after_a_sketch(move |ir| {
            vec![
                state(1, 1, &cube_at(ir, 3.0)),
                state(2, 1, &cube_at(ir, second)),
            ]
        })
    };
    assert_eq!(settled(&twice(4.0)), super::SettledBody::Conflicting);
    // Two states that agree in every record are one shape.
    assert!(matches!(settled(&twice(3.0)), super::SettledBody::Held(_)));
}

#[test]
fn a_missing_or_unchanged_result_shows_no_pieces() {
    let body = "synthetic:earlier:body#0";
    for (case, reason) in [
        (0, "does not store the bodies"),
        (1, "still holds the whole body"),
        (2, "holds no piece"),
        (3, "does not store the bodies"),
        (4, "does not store the bodies"),
    ] {
        let ir = history(|earlier, nothing| {
            let before = state(1, 1, earlier);
            match case {
                0 => vec![before],
                1 => vec![before, state(2, 2, earlier)],
                2 => vec![before, state(2, 2, nothing)],
                // Two results for one step decide nothing.
                3 => vec![before, state(2, 2, nothing), state(3, 2, earlier)],
                _ => {
                    let mut after = state(2, 2, &placed_copy(earlier, "left", 0.0));
                    after["status"] = json!("stale");
                    vec![before, after]
                }
            }
        });
        let why = super::StateIndex::new(&ir)
            .pieces_of(&feature_id(2), body)
            .unwrap_err();
        assert!(why.contains(reason), "case {case}: {why}");
    }
    let ir = history(|earlier, nothing| vec![state(1, 1, earlier), state(2, 2, nothing)]);
    let why = super::StateIndex::new(&ir)
        .pieces_of(&feature_id(2), "synthetic:absent:body#0")
        .unwrap_err();
    assert!(why.contains("not in the state before"), "{why}");
}

#[test]
fn a_body_a_state_only_assumes_proves_nothing_about_a_step() {
    const BODY: &str = "synthetic:cube:body#0";
    let mut report = crate::Report::default();
    report.push_coded(
        crate::Severity::Degraded,
        "history",
        "f3d/history.state-body-inherited",
        format!(
            "scope {SCOPE}: the states after its timeline items hold the current bodies {BODY} \
             as the current geometry does"
        ),
    );
    // `None` is the body as the current geometry holds it, `Some` a shape of the state's own.
    for (before, after, assumed) in [
        (Some(1.0), None, true),
        (None, None, true),
        (Some(1.0), Some(2.0), false),
    ] {
        let ir = history(|earlier, _| {
            let shape = |at: Option<f64>| match at {
                Some(x) => placed_copy(earlier, "cube", x),
                None => serde_json::from_str(
                    &earlier
                        .to_string()
                        .replace("synthetic:earlier:", "synthetic:cube:"),
                )
                .unwrap(),
            };
            vec![state(1, 1, &shape(before)), state(2, 2, &shape(after))]
        });
        let mut index = super::StateIndex::new(&ir);
        assert!(!index.rests_on_assumed(&feature_id(2)));
        index.doubt(super::Doubts::read(report.losses(), &ir));
        assert_eq!(
            index.rests_on_assumed(&feature_id(2)),
            assumed,
            "{before:?} {after:?}"
        );
        assert_eq!(index.shapes_around(&feature_id(2)).is_err(), assumed);
        if !assumed {
            let touched = index.touched_bodies(&feature_id(2)).unwrap();
            assert_eq!(touched.changed, [BODY]);
        }
    }
}

#[test]
fn the_shape_after_a_step_is_judged_for_one_body() {
    // The current geometry holds the cube, and both states hold it just like that.
    const ASSUMED: &str = "synthetic:cube:body#0";
    const OTHER: &str = "synthetic:earlier:body#0";
    let mut report = crate::Report::default();
    report.push_coded(
        crate::Severity::Degraded,
        "history",
        "f3d/history.state-body-inherited",
        format!(
            "scope {SCOPE}: the states after its timeline items hold the current bodies {ASSUMED} \
             as the current geometry does"
        ),
    );
    let ir = history(|earlier, _| {
        let mut both = earlier.clone();
        add(&mut both, &named_body(earlier, "cube"));
        vec![state(1, 1, &both), state(2, 2, &both)]
    });
    let mut index = super::StateIndex::new(&ir);
    let step = feature_id(2);
    assert!(index.shape_after(&step, Some(ASSUMED)).is_some());
    index.doubt(super::Doubts::read(report.losses(), &ir));
    assert!(index.rests_on_assumed(&step));
    assert!(index.shape_after(&step, Some(OTHER)).is_some());
    assert!(index.shape_after(&step, Some(ASSUMED)).is_none());
    // Without a name, it may be any of them.
    assert!(index.shape_after(&step, None).is_none());
}

#[test]
fn a_body_left_out_of_the_shape_after_a_step_hides_only_itself() {
    const HELD: &str = "synthetic:earlier:body#0";
    const STOPPED: &str = "synthetic:stopped:body#0";
    let states = |earlier: &Value| vec![state(1, 1, earlier), state(2, 2, earlier)];
    let step = feature_id(2);

    let ir = leaving_out(STOPPED, states);
    let index = super::StateIndex::new(&ir);
    let shape = index.shape_after(&step, Some(HELD)).unwrap();
    assert_eq!(shape["bodies"], json!([HELD, super::OMITTED_BODIES]));
    assert!(index.shape_after(&step, Some(STOPPED)).is_none());
    assert!(index.shape_after(&step, None).is_none());

    // A shape that leaves nothing out is compared whatever it calls the body.
    let ir = history(|earlier, _| states(earlier));
    let index = super::StateIndex::new(&ir);
    assert!(index.shape_after(&step, Some(HELD)).is_some());
    assert!(index.shape_after(&step, Some(STOPPED)).is_some());
    assert!(index.shape_after(&step, None).is_some());
}

#[test]
fn the_shapes_around_a_step_are_only_the_whole_ones_right_beside_it() {
    let around = |evaluations: &dyn Fn(&Value) -> Vec<Value>| {
        let ir = history(|earlier, _| evaluations(earlier));
        super::StateIndex::new(&ir).shapes_around(&feature_id(2))
    };
    let grown = |earlier: &Value| {
        let mut records = earlier.clone();
        add(&mut records, &named_body(earlier, "grown"));
        records
    };
    let (before, after) =
        around(&|earlier| vec![state(1, 1, earlier), state(2, 2, &grown(earlier))]).unwrap();
    assert_eq!(before["faces"].as_array().unwrap().len(), 6);
    assert_eq!(after["faces"].as_array().unwrap().len(), 12);

    let no_result = around(&|earlier| vec![state(1, 1, earlier)]).unwrap_err();
    assert!(no_result.contains("right after"), "{no_result}");
    let no_input = around(&|earlier| vec![state(2, 2, &grown(earlier))]).unwrap_err();
    assert!(no_input.contains("right before"), "{no_input}");

    // A state that leaves out a body can hide another face that fits.
    let ir = decoded(&[stopped("synthetic:stopped:body#0")]);
    assert!(super::StateIndex::new(&ir)
        .shapes_around(&feature_id(2))
        .is_err());
}

#[test]
fn a_round_face_of_an_input_state_states_the_way_it_runs_its_edges() {
    let ir = history(|earlier, nothing| {
        let mut before = earlier.clone();
        bore_into(&mut before, "earlier");
        vec![state(1, 1, &before), state(2, 2, nothing)]
    });
    let input = input_topology(&ir, &feature_id(2)).unwrap();
    let rows = input["face_geometry"].as_array().unwrap();
    for row in rows {
        let round = row["surface"]["kind"] == "cylinder";
        assert_eq!(row.get("coedges").is_some(), round, "{row}");
        if round {
            let uses = row["coedges"].as_array().unwrap();
            assert!(!uses.is_empty());
            assert!(uses
                .iter()
                .all(|used| used["edge"].is_string() && used["reversed"].is_boolean()));
        }
    }
    assert!(rows.iter().any(|row| row["surface"]["kind"] == "cylinder"));
}

/// Pieces of a converted mesh have thousands of faces. A few flat ones are enough to find each.
#[test]
fn a_body_too_large_to_sample_is_read_by_a_few_of_its_flat_faces() {
    let step = feature_id(1);
    let with = |shared: bool| {
        history(|earlier, _| {
            let mut crowd: Value = serde_json::from_str(
                &earlier
                    .to_string()
                    .replace("synthetic:earlier:", "synthetic:crowd:"),
            )
            .unwrap();
            let faces = crowd["faces"].as_array_mut().unwrap();
            let face = faces[0].clone();
            for n in 0..=super::SAMPLED_EDGES {
                let mut more = face.clone();
                more["id"] = json!(format!("synthetic:crowd:more#{n}"));
                faces.push(more);
            }
            if shared {
                let edge = earlier["edges"][0]["id"].clone();
                for coedge in crowd["coedges"].as_array_mut().unwrap() {
                    coedge["edge"] = edge.clone();
                }
            }
            let mut both = earlier.clone();
            for (arena, rows) in crowd.as_object().unwrap() {
                let held = both[arena].as_array_mut().unwrap();
                held.extend(rows.as_array().unwrap().iter().cloned());
            }
            vec![state(1, 1, &both)]
        })
    };
    let bodies = ["synthetic:crowd:body#0", "synthetic:earlier:body#0"];
    let wanted = std::collections::BTreeSet::from(bodies);
    let ir = with(false);
    let index = super::StateIndex::new(&ir);
    assert!(index.bodies_after(&step).is_none());
    let row = index.wanted_bodies_after(&step, &wanted).unwrap();
    assert_eq!(row["bodies"], json!(bodies));
    let owners = row["face_owners"].as_array().unwrap();
    let edges = row["edge_geometry"].as_array().unwrap();
    for body in bodies {
        let own: Vec<&Value> = owners.iter().filter(|row| row["body"] == body).collect();
        assert!((1..=super::FLAT_FACES).contains(&own.len()), "{own:?}");
        for row in own {
            let around = edges
                .iter()
                .filter(|edge| edge["faces"].as_array().unwrap().contains(&row["face"]));
            assert_eq!(around.count(), 4, "{row}");
        }
    }
    // An edge that both bodies have could belong to either.
    let ir = with(true);
    let index = super::StateIndex::new(&ir);
    assert!(index.wanted_bodies_after(&step, &wanted).is_none());
}
