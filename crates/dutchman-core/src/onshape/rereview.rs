//! Code-built bundles: no account, stored design or private identifiers.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]
use super::review::{decode, kind, loss, parameter, validate, wire};
use super::History;
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    io::{Cursor, Read, Write},
};

fn sketch(native: &str) -> Value {
    json!({"btType":"BTMSketch-151","featureType":"newSketch","featureId":native,"parameters":[
        {"parameterId":"sketchPlane","queries":[{"btType":"BTMIndividualCreatedByQuery-137","featureId":"Top"}]}],
        "entities":[{"btType":"BTMSketchCurveSegment-155","entityId":"line","startPointId":"a","endPointId":"b","startParam":0.0,"endParam":0.02,
        "geometry":{"btType":"BTCurveGeometryLine-117","dirX":1.0}},
        {"btType":"BTMSketchCurveSegment-155","entityId":"right","startParam":0.0,"endParam":0.01,"geometry":{"btType":"BTCurveGeometryLine-117","pntX":0.02,"dirY":1.0}},
        {"btType":"BTMSketchCurveSegment-155","entityId":"top","startParam":0.0,"endParam":0.02,"geometry":{"btType":"BTCurveGeometryLine-117","pntX":0.02,"pntY":0.01,"dirX":-1.0}},
        {"btType":"BTMSketchCurveSegment-155","entityId":"left","startParam":0.0,"endParam":0.01,"geometry":{"btType":"BTCurveGeometryLine-117","pntY":0.01,"dirY":-1.0}},
        {"btType":"BTMSketchPoint-158","entityId":"middle","x":0.01,"y":0.005}],"constraints":[]})
}
fn extrude(native: &str, source: &str) -> Value {
    json!({"featureType":"extrude","featureId":native,"parameters":[
        {"parameterId":"bodyType","value":"SOLID"},{"parameterId":"operationType","value":"NEW"},
        {"parameterId":"entities","queries":[{"btType":"BTMIndividualSketchRegionQuery-140","featureId":source}]},
        {"parameterId":"endBound","value":"BLIND"},{"parameterId":"depth","expression":"2 mm"}]})
}
/// One solid whose top face is a closed rectangle of four stored edges. The edge named "edge" is
/// the straight edge the fillet and axis fixtures pick; "face" is the face they terminate at.
pub(super) fn body() -> Value {
    let points = [
        [0.0, 0.0, 0.002],
        [0.02, 0.0, 0.002],
        [0.02, 0.01, 0.002],
        [0.0, 0.01, 0.002],
    ];
    let point = |p: [f64; 3]| json!({"x":p[0],"y":p[1],"z":p[2]});
    let edges: Vec<Value> = (0..4)
        .map(|index| {
            let (a, b) = (points[index], points[(index + 1) % 4]);
            let direction = [
                [1.0, 0.0, 0.0],
                [0.0, 1.0, 0.0],
                [-1.0, 0.0, 0.0],
                [0.0, -1.0, 0.0],
            ][index];
            json!({"id": if index == 0 { "edge".to_owned() } else { format!("side{index}") },
                "curve":{"type":"LINE","origin":point(a),"direction":point(direction)},
                "geometry":{"startPoint":point(a),"endPoint":point(b),
                    "midPoint":point(std::array::from_fn(|i| f64::midpoint(a[i], b[i]))),
                    "startVector":point(direction),"endVector":point(direction)},
                "vertices":[]})
        })
        .collect();
    let coedges: Vec<Value> = edges
        .iter()
        .map(|edge| json!({"edgeId":edge["id"],"orientation":true}))
        .collect();
    json!({"id":"body","type":"SOLID","edges":edges,
        "faces":[{"id":"face","surface":{"type":"PLANE","origin":point(points[0]),"normal":point([0.0,0.0,1.0])},
            "loops":[{"isOuter":true,"coedges":coedges}]}],"vertices":[]})
}
fn bundle(features: Vec<Value>, states: &[(usize, Value)]) -> Vec<u8> {
    let mut members = BTreeMap::from([
        (
            "manifest.json".to_owned(),
            json!({"schema":"dutchman.onshape-bundle/1","document":{"microversion":"synthetic"},"elements":[{"id":"studio","type":"PARTSTUDIO"}]}),
        ),
        (
            "partstudios/studio/features.json".into(),
            json!({"rollbackIndex":features.len(),"features":features}),
        ),
        (
            "partstudios/studio/bodydetails/index.json".into(),
            json!(states.iter().map(|(i, _)| i).collect::<Vec<_>>()),
        ),
    ]);
    for (index, bodies) in states {
        members.insert(
            format!("partstudios/studio/bodydetails/{index}.json"),
            json!({"bodies":bodies}),
        );
    }
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (path, value) in members {
        zip.start_file(path, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(&serde_json::to_vec(&value).unwrap()).unwrap();
    }
    // Body-detail snapshots are history witnesses, not final geometry. The design
    // reader also needs a geometry export. Reuse only the STEP member of the public,
    // synthetic plate fixture; the per-test history and snapshots stay independent.
    let mut source = zip::ZipArchive::new(Cursor::new(
        include_bytes!("../../tests/fixtures/onshape-default-plane-regions.onshape-bundle")
            .as_slice(),
    ))
    .unwrap();
    let mut step = Vec::new();
    source
        .by_name("partstudios/studio/export.step")
        .unwrap()
        .read_to_end(&mut step)
        .unwrap();
    zip.start_file(
        "partstudios/studio/export.step",
        zip::write::SimpleFileOptions::default(),
    )
    .unwrap();
    zip.write_all(&step).unwrap();
    zip.finish().unwrap().into_inner()
}
/// Keep decoder evidence in assertion failures at the codec/projection boundary.
fn decoded_boundary(result: &super::review::ResultModel) -> Value {
    let design = serde_json::to_value(&result.ir().design).unwrap();
    json!({"features":design["features"], "evaluations":design["evaluations"]})
}

/// A bundle whose one sketch is a circle drawn with no radius and solved at 3 mm.
fn variable_circle_bundle(solved: &Value) -> Vec<u8> {
    let mut drawn = sketch("drawn");
    drawn["entities"] = json!([{"btType":"BTMSketchCurve-4","entityId":"hole","centerId":"hole.center",
        "isConstruction":false,"geometry":{"btType":"BTCurveGeometryCircle-115","radius":0.0,
        "clockwise":false,"xDir":1.0,"yDir":0.0,"xCenter":0.0,"yCenter":0.01}}]);
    let bytes = bundle(vec![drawn], &[]);
    super::review::members(&bytes, |members| {
        members.insert(
            "partstudios/studio/sketches.json".into(),
            serde_json::to_vec(&json!({"sketches":[{"featureId":"drawn","entities":solved}]}))
                .unwrap(),
        );
    })
}

#[test]
fn a_circle_drawn_without_a_radius_converts_at_its_solved_size() {
    let bytes = variable_circle_bundle(&json!([
        {"sketchEntityType":"skCircle","sketchEntityId":"hole","geometry":{"clockWise":false,"radius":0.003,
            "center2d":{"x":0.0,"y":0.02}}},
        {"sketchEntityType":"skPoint","sketchEntityId":"hole.center","position2d":{"x":0.0,"y":0.02}}]));
    let mut report = crate::Report::default();
    let model = crate::read_onshape_in_tree(
        std::path::Path::new("synthetic.onshape-bundle"),
        &bytes,
        &mut report,
    )
    .unwrap();
    let wire = crate::ir_wire::to_value(&model.ir).unwrap();
    assert_eq!(kind(&wire, 0), "sketch");
    let circle = &wire["model"]["sketch_entities"][0]["geometry"];
    assert_eq!(circle["kind"], "circle");
    assert!((circle["radius"].as_f64().unwrap() - 3.0).abs() < 1e-9);
    assert!((circle["center"]["v"].as_f64().unwrap() - 20.0).abs() < 1e-9);
}

#[test]
fn a_solved_circle_the_reader_cannot_use_stops_its_sketch_with_the_reason() {
    // The solved center moved, but the solved curve has no radius.
    let bytes = variable_circle_bundle(&json!([
        {"sketchEntityType":"skCircle","sketchEntityId":"hole","geometry":{"center2d":{"x":0.0,"y":0.02}}},
        {"sketchEntityType":"skPoint","sketchEntityId":"hole.center","position2d":{"x":0.0,"y":0.02}}]));
    let mut report = crate::Report::default();
    let model = crate::read_onshape_in_tree(
        std::path::Path::new("synthetic.onshape-bundle"),
        &bytes,
        &mut report,
    )
    .unwrap();
    let wire = crate::ir_wire::to_value(&model.ir).unwrap();
    assert_eq!(kind(&wire, 0), "native");
    assert!(
        report.losses().iter().any(|loss| {
            loss.detail.contains("solved form of sketch entity hole")
                && loss.detail.contains("radius")
        }),
        "{:?}",
        report.losses()
    );
}

/// What a fillet with these overflow settings becomes in the in-tree reader.
fn overflow_fillet(settings: &[(&str, bool)]) -> (Value, crate::Report) {
    let mut rounding = fillet();
    for (key, value) in settings {
        rounding["parameters"]
            .as_array_mut()
            .unwrap()
            .push(json!({"parameterId":key,"value":value}));
    }
    let bytes = bundle(
        vec![sketch("drawn"), extrude("plate", "drawn"), rounding],
        &[(1, json!([])), (2, json!([body()])), (3, json!([body()]))],
    );
    let mut report = crate::Report::default();
    let model = crate::read_onshape_in_tree(
        std::path::Path::new("synthetic.onshape-bundle"),
        &bytes,
        &mut report,
    )
    .unwrap();
    let mut wire = crate::ir_wire::to_value(&model.ir).unwrap();
    let features = wire["model"]["features"].as_array_mut().unwrap();
    features.sort_by_key(|feature| feature["ordinal"].as_u64());
    (kind(&wire, 2).clone(), report)
}

#[test]
fn a_fillet_with_onshapes_default_overflow_is_an_ordinary_fillet() {
    for settings in [&[][..], &[("allowEdgeOverflow", true)]] {
        let (kind, report) = overflow_fillet(settings);
        assert_eq!(kind, "fillet", "{settings:?}: {:?}", report.losses());
    }
    let (kind, report) = overflow_fillet(&[("allowEdgeOverflow", false)]);
    assert_eq!(kind, "native");
    assert!(
        report
            .losses()
            .iter()
            .any(|loss| loss.detail.contains("keeps edges")),
        "{:?}",
        report.losses()
    );
}

fn selection(key: &str, selected: &str) -> Value {
    json!({"parameterId":key,"queries":[{"deterministicIds":[selected]}]})
}
fn fillet() -> Value {
    json!({"featureType":"fillet","featureId":"round","parameters":[selection("entities","edge"),{"parameterId":"radius","expression":"1 mm"},{"parameterId":"crossSection","value":"CIRCULAR"}]})
}

#[test]
fn dependencies_prove_producers_across_independent_sketches_and_refuse_missing_transitions() {
    for target in ["fillet", "revolve", "face"] {
        for present in [true, false] {
            let mut operation = match target {
                "fillet" => fillet(),
                "revolve" => {
                    json!({"featureType":"revolve","featureId":"turn","parameters":[selection("axis","edge"),
                    {"parameterId":"entities","queries":[{"btType":"BTMIndividualSketchRegionQuery-140","featureId":"independent"}]},
                    {"parameterId":"bodyType","value":"SOLID"},{"parameterId":"operationType","value":"NEW"},{"parameterId":"revolveType","value":"FULL"}]})
                }
                _ => extrude("to-face", "independent"),
            };
            if target == "face" {
                parameter(&mut operation, "endBound")["value"] = json!("UP_TO_SURFACE");
                // Source operand order places the profile before the terminating face.
                operation["parameters"]
                    .as_array_mut()
                    .unwrap()
                    .push(selection("endBoundEntityFace", "face"));
            }
            let states = if present {
                vec![
                    (0, json!([])),
                    (1, json!([])),
                    (2, json!([body()])),
                    (3, json!([body()])),
                ]
            } else {
                vec![(2, json!([])), (3, json!([body()]))]
            };
            let result = decode(&bundle(
                vec![
                    sketch("profile"),
                    extrude("producer", "profile"),
                    sketch("independent"),
                    operation,
                ],
                &states,
            ));
            let output = wire(&result);
            if present {
                assert_eq!(
                    kind(&output, 3),
                    if target == "face" { "extrude" } else { target },
                    "{:?}; decoded boundary: {}",
                    result.report().losses(),
                    decoded_boundary(&result)
                );
                let ids: Vec<_> = match target {
                    "fillet" => vec![super::id("feature", "producer")],
                    "revolve" => vec![
                        super::id("feature", "producer"),
                        super::id("feature", "independent"),
                    ],
                    _ => vec![
                        super::id("feature", "independent"),
                        super::id("feature", "producer"),
                    ],
                };
                assert_eq!(output["model"]["features"][3]["dependencies"], json!(ids));
            } else {
                assert_eq!(kind(&output, 3), "native");
                assert!(loss(&result, "onshape/history.not-supported"));
            }
            validate(result);
        }
    }
}

#[test]
fn scope_lists_admit_empty_and_proved_targets_and_refuse_malformed_or_unresolved_operands() {
    for target in ["extrude", "revolve", "hole"] {
        for datum in [
            "empty",
            "present",
            "string",
            "null",
            "absent-list",
            "unknown",
        ] {
            let mut operation = match target {
                "extrude" => extrude("scoped", "profile"),
                "revolve" => json!({"featureType":"revolve","featureId":"scoped","parameters":[
                    {"parameterId":"bodyType","value":"SOLID"},{"parameterId":"operationType","value":"ADD"},
                    {"parameterId":"entities","queries":[{"btType":"BTMIndividualSketchRegionQuery-140","featureId":"profile"}]},
                    selection("axis","edge"),{"parameterId":"revolveType","value":"FULL"}]}),
                _ => json!({"featureType":"hole","featureId":"scoped","parameters":[
                    {"parameterId":"locations","queries":[{"queryString":"query=qCompressed(1.0,\"%M5Sa$entityTypeS6$VERTEXSb$historyTypeS8$CREATIONSb$operationIdA1Se$profile.wireOpS9$queryTypeSd$SKETCH_ENTITYSe$sketchEntityIdS6$middle\",id);"}]},
                    {"parameterId":"style","value":"SIMPLE"},{"parameterId":"endStyle","value":"THROUGH"},{"parameterId":"holeDiameter","expression":"3 mm"}]}),
            };
            let key = if target == "hole" {
                "scope"
            } else {
                "booleanScope"
            };
            let mut scope = selection(
                key,
                if datum == "unknown" {
                    "missing"
                } else {
                    "body"
                },
            );
            match datum {
                "empty" => scope["queries"] = json!([]),
                "string" => scope["queries"] = json!("body"),
                "null" => scope["queries"] = Value::Null,
                "absent-list" => {
                    scope.as_object_mut().unwrap().remove("queries");
                }
                _ => {}
            }
            operation["parameters"].as_array_mut().unwrap().push(scope);
            let result = decode(&bundle(
                vec![sketch("profile"), extrude("producer", "profile"), operation],
                &[(1, json!([])), (2, json!([body()]))],
            ));
            let good = matches!(datum, "empty" | "present");
            // A scope whose queries are not a list, or that names a body absent
            // from the rollback state, keeps the operation native.
            let malformed = matches!(datum, "string" | "null" | "absent-list");
            let decoded = good;
            assert_eq!(
                kind(&wire(&result), 2),
                if decoded { target } else { "native" },
                "{target}/{datum}: {:?}; decoded boundary: {}",
                result.report().losses(),
                decoded_boundary(&result)
            );
            if !good {
                assert!(loss(&result, "onshape/history.not-supported"));
            }
            if malformed && target != "hole" {
                assert!(loss(&result, "onshape/history.scope-malformed"));
            }
            validate(result);
        }
    }
}

#[test]
fn three_midpoints_charge_complete_output_before_projection_and_keep_resource_operation() {
    use cadmpeg_core::decode::{DecodeArena, DecodeContext};
    let mut feature = sketch("profile");
    feature["entities"]
        .as_array_mut()
        .unwrap()
        .retain(|entity| matches!(entity["entityId"].as_str(), Some("line" | "middle")));
    feature["entities"][1]["y"] = json!(0.0);
    feature["constraints"]=json!((0..3).map(|i|json!({"constraintType":"MIDPOINT","entityId":format!("m{i}"),"parameters":[
        {"parameterId":"localMidpoint","value":"middle"},{"parameterId":"localEntity1","value":"a"},{"parameterId":"localEntity2","value":"b"}]})).collect::<Vec<_>>());
    for maximum in [17, 18, 19] {
        let mut policy = crate::decode::policy();
        policy.limits.max_entities = maximum;
        let arena = DecodeArena::new();
        let (ctx, _) = DecodeContext::from_root_bytes(&[], &arena, &policy).unwrap();
        ctx.charge_entities(2, "synthetic assets").unwrap();
        let mut model = History::default();
        let result = super::admit_history(&ctx, &feature, &mut model);
        // Two stored entities, three carriers, nine constraints, one sketch and one feature.
        if maximum < 18 {
            let error = result.unwrap_err().to_string();
            assert!(
                error.contains("Entities") && error.contains("Onshape history admission"),
                "{error}"
            );
            assert!(model.features.is_empty() && model.sketch_entities.is_empty());
        } else {
            result.unwrap();
            assert!(model.sketch_entities.capacity() >= 5);
            assert!(model.sketch_constraints.capacity() >= 9);
        }
    }
    let mut policy = crate::decode::policy();
    policy.limits.max_entities = 1;
    let arena = DecodeArena::new();
    let (ctx, _) = DecodeContext::from_root_bytes(&[], &arena, &policy).unwrap();
    assert!(ctx.charge_entities(2, "synthetic asset admission").is_err());
    let mut model = History::default();
    let error = super::admit_history(&ctx, &feature, &mut model)
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("Entities") && error.contains("synthetic asset admission"),
        "{error}"
    );
    assert!(model.features.is_empty() && model.sketch_entities.is_empty());
    let result = decode(&bundle(vec![feature], &[]));
    assert_eq!(kind(&wire(&result), 0), "sketch");
    // The design reader retains two explicit endpoint points for each line.
    // Keep the original four lines and midpoint, and account for all eight
    // endpoint records rather than comparing the legacy five-row wire layout.
    let typed = crate::ir_wire::from_value(serde_json::to_value(result.ir()).unwrap()).unwrap();
    assert_eq!(typed.design, result.ir().design);
    let (projected, _) =
        crate::design_history::project(&typed, &mut crate::Report::default()).unwrap();
    let entities = projected["sketch_entities"].as_array().unwrap();
    let lines: Vec<_> = entities
        .iter()
        .filter(|entity| entity["geometry"]["kind"] == "line")
        .collect();
    let points: Vec<_> = entities
        .iter()
        .filter(|entity| entity["geometry"]["kind"] == "point")
        .collect();
    assert_eq!(entities.len(), 13);
    assert_eq!(lines.len(), 4);
    assert_eq!(points.len(), 9);
    for line in &lines {
        for end in ["start", "end"] {
            assert!(
                points
                    .iter()
                    .any(|point| point["geometry"]["position"] == line["geometry"][end]),
                "line endpoint {end} is missing: {line}"
            );
        }
    }
    assert_eq!(projected["sketch_constraints"].as_array().unwrap().len(), 9);
    assert_eq!(
        wire(&result)["model"]["sketch_constraints"]
            .as_array()
            .unwrap()
            .len(),
        9
    );
    validate(result);
}

#[test]
fn one_malformed_feature_keeps_the_other_features_and_one_named_loss() {
    use crate::design_history::tests::{blind, extrude, feature, native, new_body, sketch_id};
    // The codec retains a malformed source feature as an unsupported design operation.
    // Supply that typed boundary directly, with an explicit end-of-timeline rollback
    // state, so this regression checks isolation from independent valid history.
    let (wire, report) = super::review::projected_parameter_design(
        vec![
            feature(1, "Profile", json!({"kind":"sketch","value":sketch_id(1)})),
            feature(2, "Broken extrude", native("onshape:unresolved_extrude")),
            feature(3, "Good extrude", extrude(1, Some(blind(2.0)), new_body())),
        ],
        Vec::new(),
    );
    assert_eq!(wire["geometry"]["bodies"].as_array().unwrap().len(), 1);
    assert_eq!(kind(&wire, 0), "sketch");
    assert_eq!(kind(&wire, 1), "native");
    assert_eq!(kind(&wire, 2), "extrude");
    assert_eq!(
        wire["model"]["features"][2]["definition"]["value"]["value"]["extent"]["side"]
            ["termination"]["length"],
        2.0
    );
    let refusals: Vec<_> = report
        .losses()
        .iter()
        .filter(|loss| loss.code.as_deref() == Some(crate::design_history::CODE_FEATURE))
        .collect();
    assert_eq!(refusals.len(), 1, "{:?}", report.losses());
    assert_eq!(refusals[0].subject, "Broken extrude");
    assert!(refusals[0]
        .detail
        .contains("not projected from the design layer yet"));
    assert!(!report
        .losses()
        .iter()
        .any(|loss| loss.code.as_deref() == Some("onshape/history.rollback-unread")));
}

#[test]
fn through_bore_keeps_thread_depth_from_its_own_controls() {
    for datum in ["finite", "through", "missing-depth", "missing-flag"] {
        let mut hole = json!({"featureType":"hole","featureId":"thread","parameters":[
            {"parameterId":"locations","queries":[{"queryString":"query=qCompressed(1.0,\"%M5Sa$entityTypeS6$VERTEXSb$historyTypeS8$CREATIONSb$operationIdA1Se$profile.wireOpS9$queryTypeSd$SKETCH_ENTITYSe$sketchEntityIdS6$middle\",id);"}]},
            {"parameterId":"style","value":"SIMPLE"},{"parameterId":"endStyle","value":"THROUGH"},{"parameterId":"holeDiameter","expression":"3 mm"},
            {"parameterId":"isTappedThrough","value":datum=="through"},{"parameterId":"tappedDepth","expression":"5 mm"},
            {"parameterId":"standardTappedOrClearance","value":{"type":"Tapped","standard":"ISO","size":"M4","pitch":"0.7 mm","hand":"right","modeled":false,"cosmetic":true}}]});
        if datum.starts_with("missing") {
            hole["parameters"].as_array_mut().unwrap().retain(|p| {
                p["parameterId"]
                    != if datum == "missing-depth" {
                        "tappedDepth"
                    } else {
                        "isTappedThrough"
                    }
            });
        }
        // A drilled hole requires a plate and an explicit body scope. The
        // snapshots prove that the selected body was made by this extrusion.
        hole["parameters"]
            .as_array_mut()
            .unwrap()
            .push(selection("scope", "body"));
        let result = decode(&bundle(
            vec![sketch("profile"), extrude("producer", "profile"), hole],
            &[(1, json!([])), (2, json!([body()]))],
        ));
        let output = wire(&result);
        assert_eq!(
            kind(&output, 2),
            "hole",
            "{:?}; decoded boundary: {}",
            result.report().losses(),
            decoded_boundary(&result)
        );
        if datum == "missing-depth" {
            assert!(loss(&result, "onshape/history.hole-default-assumed"));
        } else {
            let construction = &output["model"]["features"][2]["definition"]["value"]["value"]
                ["shape"]["construction"]["value"]["specification"];
            assert_eq!(
                construction["depth"]["kind"],
                if matches!(datum, "finite" | "missing-flag") {
                    "blind"
                } else {
                    "hole_depth"
                },
                "{construction}"
            );
            if matches!(datum, "finite" | "missing-flag") {
                assert_eq!(construction["depth"]["depth"], json!(5.0));
            }
        }
        validate(result);
    }
}

#[test]
fn malformed_members_and_oversized_tables_keep_independent_history() {
    let mut failures = Vec::new();
    for datum in ["json", "table", "step", "index", "body", "sketch"] {
        let bytes = bundle(
            vec![sketch("profile"), extrude("good", "profile")],
            &[(1, json!([]))],
        );
        let bytes = super::review::members(&bytes, |members| {
            let (path, bytes) = match datum {
                "json" => ("configuration.json", b"{".to_vec()),
                "table" => (
                    "bodydetails/1.json",
                    serde_json::to_vec(
                        &json!({"bodies":[{"id":"body","edges":vec![json!({});super::ROWS+1]}]}),
                    )
                    .unwrap(),
                ),
                "step" => ("export.step", b"not a STEP export".to_vec()),
                "index" => ("bodydetails/index.json", b"null".to_vec()),
                "sketch" => (
                    "sketches.json",
                    serde_json::to_vec(&json!({"sketches":[{"no-id":true}]})).unwrap(),
                ),
                _ => (
                    "bodydetails/1.json",
                    serde_json::to_vec(&json!({"bodies":[{"id":"body","edges":"unreadable"}]}))
                        .unwrap(),
                ),
            };
            members.insert(format!("partstudios/studio/{path}"), bytes);
        });
        let result = decode(&bytes);
        assert_eq!(
            kind(&wire(&result), 0),
            "sketch",
            "{datum}: {:?}",
            result.report().losses()
        );
        assert_eq!(kind(&wire(&result), 1), "extrude");
        let reported = result.report().losses().iter().any(|l| {
            if datum == "json" {
                l.code.as_deref() == Some("decode/record.unreadable")
                    && l.detail.contains("partstudios/studio/configuration.json")
                    && l.detail.contains("onshape/member.unreadable")
            } else if datum == "table" {
                l.code.as_deref() == Some("decode/record.undecoded")
                    && l.detail.contains("bodydetails/1.json")
                    && l.detail.contains("topology exceeds the row limit")
            } else if datum == "index" {
                l.code.as_deref() == Some("onshape/record.malformed")
                    && l.detail.contains("bodydetails index")
            } else if matches!(datum, "body" | "sketch") {
                // A feature that reads neither member is unaffected, so nothing is lost.
                true
            } else if datum == "step" {
                // The unreadable final export is dropped by name and the history is kept.
                l.code.as_deref() == Some("decode/record.unreadable")
                    && l.detail.contains("partstudios/studio/export.step")
            } else {
                l.code.as_deref() == Some("onshape/member.not-supported")
            }
        });
        if !reported {
            failures.push(format!("{datum}: {:?}", result.report().losses()));
        }
        validate(result);
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn ambiguous_topology_producers_remain_native_instead_of_selecting_the_previous_feature() {
    let result = decode(&bundle(
        vec![
            sketch("profile"),
            extrude("first", "profile"),
            extrude("second", "profile"),
            fillet(),
        ],
        &[(0, json!([])), (3, json!([body()]))],
    ));
    assert_eq!(kind(&wire(&result), 3), "native");
    assert!(result
        .report()
        .losses()
        .iter()
        .any(
            |loss| loss.code.as_deref() == Some("onshape/history.not-supported")
                && loss.detail.contains("ambiguous")
        ));
    validate(result);
}

#[test]
fn an_identical_repeated_feature_record_is_kept_once() {
    let bytes = bundle(
        vec![
            sketch("profile"),
            extrude("producer", "profile"),
            extrude("producer", "profile"),
            fillet(),
            extrude("independent", "profile"),
        ],
        &[
            (0, json!([])),
            (1, json!([])),
            (2, json!([body()])),
            (3, json!([body()])),
        ],
    );
    let result = decode(&bytes);
    let output = wire(&result);
    let features = output["model"]["features"].as_array().unwrap();
    assert_eq!(
        features
            .iter()
            .find(|feature| feature["id"] == super::id("feature", "round"))
            .unwrap()["definition"]["value"]["kind"],
        "fillet",
        "decoded boundary: {}",
        decoded_boundary(&result)
    );
    assert_eq!(
        features
            .iter()
            .find(|feature| feature["id"] == super::id("feature", "independent"))
            .unwrap()["definition"]["value"]["kind"],
        "extrude"
    );
    // An identical repeated record is one feature, not a contradictory second definition of
    // the producer, so the step that names it stays; the repeat is still reported.
    assert!(loss(&result, "onshape/record.malformed"));
    assert!(result.report().losses().iter().any(|loss| {
        loss.code.as_deref() == Some("onshape/record.malformed")
            && loss.detail.contains("same id and content")
    }));
    validate(result);
}

#[test]
fn created_body_scope_survives_modification_but_refuses_contradictions_and_id_reuse() {
    let hole = |native: &str| {
        json!({"featureType":"hole","featureId":native,"parameters":[
            {"parameterId":"locations","queries":[{"queryString":"query=qCompressed(1.0,\"%M5Sa$entityTypeS6$VERTEXSb$historyTypeS8$CREATIONSb$operationIdA1Se$profile.wireOpS9$queryTypeSd$SKETCH_ENTITYSe$sketchEntityIdS6$middle\",id);"}]},
            {"parameterId":"style","value":"SIMPLE"},{"parameterId":"endStyle","value":"THROUGH"},
            {"parameterId":"holeDiameter","expression":"3 mm"}]})
    };
    for case in [
        "creator",
        "latest",
        "unrelated",
        "reused",
        "ambiguous",
        "ambiguous-creation",
    ] {
        let mut changed = body();
        changed["faces"][0]["surface"]["origin"]["z"] = json!(0.001);
        let mut consumer = hole("consumer");
        let mut scope = selection("scope", "body");
        let query = json!({"entityType":"BODY", "historyType":"CREATION",
        "queryType":"SWEPT_BODY", "operationId":[format!(
            "{}.opExtrude",
            match case {
                "latest" => "first-hole",
                "unrelated" => "profile",
                _ => "producer",
            }
        )]});
        let encoded =
            serde_json::to_string(&format!("%{}", super::tests::compact(&query))).unwrap();
        scope["queries"][0]["queryString"] = json!(format!("query=qCompressed(1.0,{encoded},id);"));
        consumer["parameters"].as_array_mut().unwrap().push(scope);
        let mut states = vec![
            (1, json!([])),
            (2, json!([body()])),
            (3, json!([changed.clone()])),
            (4, json!([changed])),
        ];
        if case == "reused" {
            states[2].1 = json!([]);
        }
        if case == "ambiguous-creation" {
            // The latest revision is unique even though the creator cannot be
            // separated from another body feature in the earlier snapshot gap.
            states[3].1[0]["faces"][0]["surface"]["origin"]["z"] = json!(0.0005);
        }
        if matches!(case, "ambiguous" | "ambiguous-creation") {
            states.remove(1);
        }
        let result = decode(&bundle(
            vec![
                sketch("profile"),
                extrude("producer", "profile"),
                hole("first-hole"),
                hole("modifier"),
                consumer,
            ],
            &states,
        ));
        let output = wire(&result);
        if matches!(case, "creator" | "latest") {
            assert_eq!(
                kind(&output, 4),
                "hole",
                "{case}: {:?}; decoded boundary: {}",
                result.report().losses(),
                decoded_boundary(&result)
            );
            assert_eq!(
                output["model"]["features"][4]["dependencies"],
                json!([
                    super::id("feature", "profile"),
                    super::id("feature", "first-hole")
                ])
            );
        } else {
            assert_eq!(kind(&output, 4), "native", "{case}");
            let reason = if case == "ambiguous" {
                "topology producer is ambiguous"
            } else {
                "explicit producer contradicts stored topology"
            };
            assert!(
                result
                    .report()
                    .losses()
                    .iter()
                    .any(|l| l.detail.contains(reason)),
                "{case}: {:?}; decoded boundary: {}",
                result.report().losses(),
                decoded_boundary(&result)
            );
        }
        validate(result);
    }
}
