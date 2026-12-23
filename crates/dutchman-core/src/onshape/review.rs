//! Synthetic regressions ported from the reviewed cadmpeg reader.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::{Cursor, Read, Write};
fn fixture(name: &str) -> Vec<u8> {
    let bytes = std::fs::read(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(format!("tests/fixtures/onshape-{name}.onshape-bundle")),
    )
    .unwrap();
    if name != "revolve" {
        return bytes;
    }
    // Quantity controls use an explicit source-sketch axis, so they test quantity
    // admission independently of missing historical-producer data in the old bundle.
    edit(&bytes, |path, response| {
        if !path.ends_with("features.json") {
            return;
        }
        let sketch = response["features"][0]["featureId"]
            .as_str()
            .unwrap()
            .to_owned();
        response["features"][0]["entities"].as_array_mut().unwrap().push(json!({"btType":"BTMSketchCurveSegment-155","entityId":"quantity-axis","isConstruction":true,"geometry":{"btType":"BTCurveGeometryLine-117","dirY":1.0},"startParam":0.0,"endParam":0.015}));
        let query = json!({"entityType":"EDGE","historyType":"CREATION","queryType":"SKETCH_ENTITY","operationId":[format!("{sketch}.wireOp")],"sketchEntityId":"quantity-axis"});
        let encoded =
            serde_json::to_string(&format!("%{}", super::tests::compact(&query))).unwrap();
        parameter(&mut response["features"][1], "axis")["queries"] =
            json!([{"queryString":format!("query=qCompressed(1.0,{encoded},id);")}]);
    })
}
pub(super) fn loss(result: &ResultModel, code: &str) -> bool {
    result
        .report()
        .losses()
        .iter()
        .any(|l| l.code.as_deref() == Some(code))
}
pub(super) fn kind(wire: &Value, ordinal: usize) -> &Value {
    &wire["model"]["features"][ordinal]["definition"]["value"]["kind"]
}
pub(crate) fn members(bytes: &[u8], edit: impl FnOnce(&mut BTreeMap<String, Vec<u8>>)) -> Vec<u8> {
    let mut source = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut members = BTreeMap::new();
    for index in 0..source.len() {
        let mut member = source.by_index(index).unwrap();
        let mut bytes = Vec::new();
        member.read_to_end(&mut bytes).unwrap();
        members.insert(member.name().unwrap().into_owned(), bytes);
    }
    edit(&mut members);
    let mut output = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, bytes) in members {
        output
            .start_file(
                name,
                zip::write::SimpleFileOptions::default()
                    .compression_method(zip::CompressionMethod::Stored),
            )
            .unwrap();
        output.write_all(&bytes).unwrap();
    }
    output.finish().unwrap().into_inner()
}
pub(crate) fn edit(bytes: &[u8], mut edit: impl FnMut(&str, &mut Value)) -> Vec<u8> {
    members(bytes, |members| {
        for (path, bytes) in members.iter_mut().filter(|(path, _)| {
            path.rsplit_once('.')
                .is_some_and(|(_, extension)| extension == "json")
        }) {
            let mut value = serde_json::from_slice(bytes).unwrap();
            edit(path, &mut value);
            *bytes = serde_json::to_vec(&value).unwrap();
        }
    })
}
pub(super) struct ResultModel {
    model: crate::Model,
    report: crate::Report,
}
impl ResultModel {
    pub(super) fn ir(&self) -> &cadmpeg_ir::CadIr {
        &self.model.ir
    }
    pub(super) fn report(&self) -> &crate::Report {
        &self.report
    }
}
/// Decode through exactly the route a user's conversion takes.
pub(super) fn decode(bytes: &[u8]) -> ResultModel {
    let mut report = crate::Report::default();
    let model = crate::read_bytes(
        crate::Format::OnshapeBundle,
        std::path::Path::new("synthetic.onshape-bundle"),
        bytes,
        &mut report,
    )
    .unwrap_or_else(|error| {
        let fallback = report
            .losses()
            .iter()
            .find(|loss| loss.code.as_deref() == Some("onshape/in-tree-reader"));
        panic!("public Onshape decode failed: {error}; fallback marker: {fallback:?}");
    });
    ResultModel { model, report }
}

// Admission checks for typed operations exercise the codec boundary directly:
// the established public fallback deliberately refuses thin-wall conversion.
pub(super) fn decode_codec(bytes: &[u8]) -> ResultModel {
    let mut report = crate::Report::default();
    let model = crate::read_onshape_codec(
        std::path::Path::new("synthetic.onshape-bundle"),
        bytes,
        &mut report,
    )
    .unwrap();
    ResultModel { model, report }
}

pub(super) fn wire(result: &ResultModel) -> Value {
    let mut wire = crate::ir_wire::to_value(result.ir()).unwrap();
    wire["model"]["features"]
        .as_array_mut()
        .unwrap()
        .sort_by_key(|f| f["ordinal"].as_u64());
    let order: BTreeMap<String, u64> = wire["model"]["features"]
        .as_array()
        .unwrap()
        .iter()
        .map(|feature| {
            (
                feature["id"].as_str().unwrap().to_owned(),
                feature["ordinal"].as_u64().unwrap(),
            )
        })
        .collect();
    wire["design"]["features"]
        .as_array_mut()
        .unwrap()
        .sort_by_key(|feature| order.get(feature["id"].as_str().unwrap()).copied());
    wire
}
pub(super) fn validate(result: ResultModel) {
    let validation = cadmpeg_ir::validate_neutral(&result.model.ir).unwrap();
    assert!(
        validation.is_ok(),
        "{}",
        crate::design_history::tests::validation_failure_summary(&validation)
    );
    if let Some(fidelity) = result.model.fidelity {
        let validation =
            cadmpeg_ir::validate_neutral_with_source_fidelity(&result.model.ir, &fidelity).unwrap();
        assert!(
            validation.is_ok(),
            "{}",
            crate::design_history::tests::validation_failure_summary(&validation)
        );
    }
}
pub(crate) fn parameter<'a>(feature: &'a mut Value, name: &str) -> &'a mut Value {
    feature["parameters"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|p| p["parameterId"] == name)
        .unwrap()
}
pub(crate) fn variable(name: &str, id: &str, kind: &str, expression: &str) -> Value {
    let key = if kind == "ANGLE" {
        "angleValue"
    } else {
        "lengthValue"
    };
    json!({"featureId":id,"featureType":"assignVariable","parameters":[
        {"parameterId":"name","value":name},{"parameterId":"variableType","value":kind},
        {"parameterId":key,"expression":expression}]})
}

// The codec route is pinned: the established reader handled variables already.
#[test]
fn a_single_variable_assignment_binds_its_scope_variable() {
    let bytes = edit(&fixture("plate-fillet"), |path, value| {
        if !path.ends_with("features.json") {
            return;
        }
        let features = value["features"].as_array_mut().unwrap();
        parameter(&mut features[1], "depth")["expression"] = json!("#span");
        features.insert(1, variable("span", "only", "LENGTH", "3 mm"));
    });
    let result = decode_codec(&bytes);
    let wire = wire(&result);
    assert_eq!(kind(&wire, 1), "tree_node");
    assert_eq!(kind(&wire, 2), "extrude");
    assert_eq!(
        wire["model"]["features"][2]["definition"]["value"]["value"]["extent"]["side"]
            ["termination"]["length"],
        3.0
    );
    validate(result);
}

#[test]
fn a_later_variable_assignment_gives_later_consumers_its_value() {
    let bytes = edit(&fixture("plate-fillet"), |path, value| {
        if !path.ends_with("features.json") {
            return;
        }
        let features = value["features"].as_array_mut().unwrap();
        parameter(&mut features[1], "depth")["expression"] = json!("#span");
        features.insert(1, variable("span", "replacement", "LENGTH", "2 mm"));
        features.insert(1, variable("span", "original", "LENGTH", "1 mm"));
    });
    let result = decode(&bytes);
    let wire = wire(&result);
    assert_eq!(kind(&wire, 3), "extrude");
    assert_eq!(
        wire["model"]["features"][3]["definition"]["value"]["value"]["extent"]["side"]
            ["termination"]["length"],
        2.0
    );
    validate(result);
}

#[test]
fn latest_refused_variable_binding_blocks_later_consumers() {
    for replacement in ["unsupported(2 mm)", "repeated-name", "missing-name"] {
        let bytes = edit(&fixture("plate-fillet"), |path, value| {
            if !path.ends_with("features.json") {
                return;
            }
            let features = value["features"].as_array_mut().unwrap();
            parameter(&mut features[1], "depth")["expression"] = json!("#span");
            let mut replaced = variable(
                "span",
                "replacement",
                "LENGTH",
                if replacement == "repeated-name" {
                    "2 mm"
                } else {
                    replacement
                },
            );
            if replacement == "missing-name" {
                replaced["parameters"]
                    .as_array_mut()
                    .unwrap()
                    .retain(|p| p["parameterId"] != "name");
            }
            if replacement == "repeated-name" {
                replaced["parameters"]
                    .as_array_mut()
                    .unwrap()
                    .push(json!({"parameterId":"name","value":"span"}));
            }
            features.insert(1, replaced);
            features.insert(1, variable("span", "original", "LENGTH", "1 mm"));
        });
        let result = decode(&bytes);
        let wire = wire(&result);
        assert_eq!(kind(&wire, 2), "native");
        assert_eq!(kind(&wire, 3), "native");
        assert!(result
            .report()
            .losses()
            .iter()
            .any(|l| l.detail.contains("unresolved latest binding")));
        assert!(loss(&result, "onshape/history.not-supported"));
        validate(result);
    }
}

#[test]
fn boolean_operands_refuse_invalid_and_repeated_values_and_keep_valid_controls() {
    use crate::design_history::tests::{blind, extrude, feature, native, new_body, sketch_id};
    for key in [
        "oppositeDirection",
        "hasDraft",
        "symmetric",
        "hasSecondDirection",
    ] {
        for values in [
            vec![json!(false)],
            vec![json!(true)],
            vec![json!("true")],
            vec![json!(1)],
            vec![json!(false), json!(true)],
        ] {
            let source = json!({"parameters":values.iter().map(|value|
                json!({"parameterId":key,"value":value})).collect::<Vec<_>>()});
            let parsed = super::features::enabled(&source, key);
            let valid = values.len() == 1 && values[0].is_boolean();
            assert_eq!(parsed.is_ok(), valid, "{key} {values:?}");
            if valid {
                assert_eq!(parsed.as_ref().unwrap(), &values[0].as_bool().unwrap());
            }
            let gated = matches!(key, "hasDraft" | "hasSecondDirection") && values[0] == true;
            // The codec retains unread controls as a native feature. Direction and
            // symmetry have direct typed counterparts; draft/second-side admission
            // remains a source-codec responsibility.
            let operation = if !valid || gated {
                native("onshape:unresolved_extrude_controls")
            } else {
                let mut operation = extrude(1, Some(blind(3.0)), new_body());
                if key == "oppositeDirection" {
                    operation["value"]["direction"]["reversed"] =
                        json!({"kind":"literal","value":parsed.unwrap()});
                } else if key == "symmetric" && parsed.unwrap() {
                    operation["value"]["span"] = json!({"kind":"symmetric",
                        "amount":{"kind":"literal","value":3.0},"measure":"total"});
                }
                operation
            };
            let (wire, report) = projected_parameter_design(
                vec![
                    feature(1, "Sketch", json!({"kind":"sketch","value":sketch_id(1)})),
                    feature(2, "Boolean controls", operation),
                ],
                Vec::new(),
            );
            assert_eq!(
                kind(&wire, 1),
                if valid && !gated { "extrude" } else { "native" },
                "{key} {values:?}"
            );
            if valid && !gated && key == "oppositeDirection" {
                assert_eq!(
                    wire["model"]["features"][1]["definition"]["value"]["value"]["direction"]
                        ["kind"],
                    if values[0] == true {
                        "reversed_profile_normal"
                    } else {
                        "profile_normal"
                    }
                );
            }
            if valid && !gated && key == "symmetric" {
                assert_eq!(
                    wire["model"]["features"][1]["definition"]["value"]["value"]["extent"]["kind"],
                    if values[0] == true {
                        "symmetric"
                    } else {
                        "one_sided"
                    }
                );
            }
            if !valid || gated {
                assert!(report.losses().iter().any(|loss| loss.code.as_deref()
                    == Some(crate::design_history::CODE_FEATURE)
                    && loss.subject == "Boolean controls"));
            }
        }
    }
    for key in ["suppressed", "parentSuppressed"] {
        for value in [json!("false"), json!(0), json!(null)] {
            let mut source = json!({});
            source[key] = value;
            assert!(super::suppression(&source).is_err());
            let (wire, report) = projected_parameter_design(
                vec![
                    feature(1, "Sketch", json!({"kind":"sketch","value":sketch_id(1)})),
                    feature(
                        2,
                        "Unread suppression",
                        native("onshape:unresolved_suppression"),
                    ),
                ],
                Vec::new(),
            );
            assert_eq!(kind(&wire, 1), "native");
            assert!(wire["model"]["features"][1].get("suppressed").is_none());
            assert!(report.losses().iter().any(|loss| loss.code.as_deref()
                == Some(crate::design_history::CODE_FEATURE)
                && loss.subject == "Unread suppression"));
        }
    }
}

// Preserve source-quantity admission checks independently of typed projection.
fn quantity_design(source: &Value, angle: bool) -> (Value, crate::Report, Option<f64>) {
    use crate::design_history::tests::{
        extrude, feature, feature_id, new_body, revolve, sketch_id,
    };
    let resolved = super::features::quantity(
        source,
        angle,
        &super::History::default(),
        &Default::default(),
    )
    .ok();
    let name = if angle { "Angle" } else { "Depth" };
    let mut parameter = super::tests::design_parameter(1, name, resolved.unwrap_or(0.), angle);
    parameter["owner"] = json!({"kind":"feature","value":feature_id(2)});
    if resolved.is_none() {
        // An unread source quantity has no cache. Never substitute the raw default.
        parameter.as_object_mut().unwrap().remove("value");
    }
    let span = json!({"kind":"between","start":{"kind":"at_origin"},
        "end":{"kind":"amount","value":{"kind":"parameter","value":"test:design:parameter#1"}}});
    let operation = if angle {
        revolve(1, span)
    } else {
        extrude(1, Some(span), new_body())
    };
    let (wire, report) = projected_parameter_design(
        vec![
            feature(1, "Sketch", json!({"kind":"sketch","value":sketch_id(1)})),
            feature(2, "Quantity consumer", operation),
        ],
        vec![parameter],
    );
    (wire, report, resolved)
}

#[test]
fn quantities_require_dimensioned_expressions_or_explicit_units() {
    for (source, expected) in [
        (json!({"value":1.0}), None),
        (json!({"value":1.0,"units":1}), None),
        (json!({"value":1.0,"units":""}), None),
        (json!({"value":1.0,"units":"mm"}), Some(1.0)),
        (json!({"value":1.0,"units":"m"}), Some(1000.0)),
        (json!({"expression":"1 mm + 2 mm","value":0.0}), Some(3.0)),
        (
            json!({"expression":"(1 cm + 2 mm) / 2","value":0.0}),
            Some(6.0),
        ),
        (
            json!({"expression":"2 * (1 mm + 2 mm)","value":0.0}),
            Some(6.0),
        ),
    ] {
        let (wire, report, resolved) = quantity_design(&source, false);
        assert_eq!(resolved, expected, "{source}");
        if let Some(expected) = expected {
            assert_eq!(kind(&wire, 1), "extrude");
            assert_eq!(
                wire["model"]["features"][1]["definition"]["value"]["value"]["extent"]["side"]
                    ["termination"]["length"],
                expected
            );
        } else {
            assert_eq!(kind(&wire, 1), "native");
            assert!(report.losses().iter().any(|loss| loss.code.as_deref()
                == Some(crate::design_history::CODE_FEATURE)
                && loss.subject == "Quantity consumer"
                && loss.detail.contains("Depth")));
            assert_eq!(
                wire["model"]["parameters"][0]["value"]["kind"],
                "unresolved"
            );
        }
    }
    for (units, value, expected) in [
        (json!(null), 1.0, None),
        (json!(17), 1.0, None),
        (json!("deg"), 90.0, Some(std::f64::consts::FRAC_PI_2)),
        (json!("rad"), 1.0, Some(1.0)),
    ] {
        let source = json!({"value":value,"units":units});
        let (wire, report, resolved) = quantity_design(&source, true);
        assert_eq!(resolved, expected, "{source}");
        if let Some(expected) = expected {
            assert_eq!(kind(&wire, 1), "revolve");
            let angle = wire["model"]["features"][1]["definition"]["value"]["value"]
                ["construction"]["value"]["extent"]["termination"]["angle"]
                .as_f64()
                .unwrap();
            assert!((angle - expected).abs() <= f64::EPSILON);
        } else {
            assert_eq!(kind(&wire, 1), "native");
            assert!(report.losses().iter().any(|loss| loss.code.as_deref()
                == Some(crate::design_history::CODE_FEATURE)
                && loss.subject == "Quantity consumer"
                && loss.detail.contains("Angle")));
            assert_eq!(
                wire["model"]["parameters"][0]["value"]["kind"],
                "unresolved"
            );
        }
    }
}

// Thin features now have typed design records. Check their refusal through the
// design projection itself, rather than requiring the legacy reader's empty arena.
pub(super) fn assert_typed_native_fallback(result: &ResultModel, ordinal: usize) {
    let source = wire(result);
    let feature_id = source["model"]["features"][ordinal]["id"].as_str().unwrap();
    let typed = crate::ir_wire::from_value(serde_json::to_value(result.ir()).unwrap()).unwrap();
    assert!(!typed.design.features.is_empty());
    assert_eq!(typed.design, result.ir().design);
    assert_eq!(typed.geometry, result.ir().geometry);
    let validation = cadmpeg_ir::validate_neutral(&typed).unwrap();
    assert!(
        validation.is_ok(),
        "{}",
        crate::design_history::tests::validation_failure_summary(&validation)
    );
    let (projected, _) =
        crate::design_history::project(&typed, &mut crate::Report::default()).unwrap();
    let feature = projected["features"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == feature_id)
        .unwrap();
    assert_eq!(feature["definition"]["value"]["kind"], "native");
    assert_eq!(feature["source_properties"]["projected_from"], "design");
}

#[test]
fn thin_open_curves_refuse_unresolved_sides_for_both_directions_and_flips() {
    for reversed in [false, true] {
        for flip in [false, true] {
            let bytes = edit(&fixture("plate-fillet"), |path, response| {
                if !path.ends_with("features.json") {
                    return;
                }
                response["features"][0]["entities"]
                    .as_array_mut()
                    .unwrap()
                    .truncate(1);
                response["features"][0]["constraints"] = json!([]);
                if reversed {
                    response["features"][0]["entities"][0]["geometry"]["pntX"] = json!(0.02);
                    response["features"][0]["entities"][0]["geometry"]["dirX"] = json!(-1.0);
                }
                let feature = &mut response["features"][1];
                parameter(feature, "bodyType")["value"] = json!("THIN");
                parameter(feature, "entities")["parameterId"] = json!("wallShape");
                feature["parameters"].as_array_mut().unwrap().extend([
                    json!({"parameterId":"midplane","value":false}),
                    json!({"parameterId":"flipWall","value":flip}),
                    json!({"parameterId":"thickness1","expression":"1 mm"}),
                    json!({"parameterId":"thickness2","expression":"0 mm"}),
                ]);
            });
            let result = decode(&bytes);
            assert_eq!(kind(&wire(&result), 1), "native");
            assert_typed_native_fallback(&result, 1);
            assert!(loss(&result, "onshape/extrude.thin-not-supported"));
            validate(result);
        }
    }
}

#[test]
fn blind_holes_require_drill_point_and_depth_reference_and_read_thread_facts() {
    for case in [
        "missing-angle",
        "repeated-angle",
        "missing-depth-reference",
        "invalid-depth-reference",
        "left",
        "tip",
        "missing-thread-hand",
        "missing-thread-mode",
    ] {
        let bytes = edit(&fixture("hole-forms"), |path, response| {
            if !path.ends_with("features.json") {
                return;
            }
            let feature = &mut response["features"][5];
            match case {
                "missing-angle" => feature["parameters"]
                    .as_array_mut()
                    .unwrap()
                    .retain(|p| p["parameterId"] != "tipAngle"),
                "repeated-angle" => feature["parameters"]
                    .as_array_mut()
                    .unwrap()
                    .push(json!({"parameterId":"tipAngle","expression":"90 deg"})),
                "missing-depth-reference" => feature["parameters"]
                    .as_array_mut()
                    .unwrap()
                    .retain(|p| p["parameterId"] != "depthToTip"),
                "invalid-depth-reference" => {
                    parameter(feature, "depthToTip")["value"] = json!("false");
                }
                "left" => {
                    let thread = &mut parameter(feature, "standardTappedOrClearance")["value"];
                    thread["hand"] = json!("left");
                    thread["modeled"] = json!(true);
                    thread["cosmetic"] = json!(false);
                }
                "tip" => parameter(feature, "depthToTip")["value"] = json!(true),
                "missing-thread-hand" => {
                    parameter(feature, "standardTappedOrClearance")["value"]
                        .as_object_mut()
                        .unwrap()
                        .remove("hand");
                }
                "missing-thread-mode" => {
                    parameter(feature, "standardTappedOrClearance")["value"]
                        .as_object_mut()
                        .unwrap()
                        .remove("modeled");
                }
                _ => panic!("unknown synthetic case"),
            }
        });
        // Each rollback response states the plate present before drilling.
        // Final STEP geometry alone cannot witness a hole's historical input.
        let bytes = members(&bytes, |members| {
            members.insert(
                "partstudios/studio/bodydetails/index.json".into(),
                serde_json::to_vec(&json!([0, 1, 2, 3, 4, 5])).unwrap(),
            );
            for index in 0..=5 {
                let bodies = if index < 2 {
                    json!([])
                } else {
                    let mut body = super::rereview::body();
                    body["faces"][0]["surface"]["origin"]["z"] = json!(-0.01);
                    json!([body])
                };
                members.insert(
                    format!("partstudios/studio/bodydetails/{index}.json"),
                    serde_json::to_vec(&json!({"bodies":bodies})).unwrap(),
                );
            }
        });
        let result = decode(&bytes);
        let wire = wire(&result);
        if matches!(case, "left" | "tip") {
            assert_eq!(
                kind(&wire, 5),
                "hole",
                "{case}: {:?}",
                result.report().losses()
            );
            let hole = &wire["model"]["features"][5]["definition"]["value"]["value"];
            if case == "left" {
                let thread = &hole["shape"]["construction"]["value"]["specification"];
                assert_eq!(thread["hand"], "left");
                assert_eq!(thread["modeled"], true);
                assert_eq!(thread["cosmetic"], false);
            } else {
                assert_eq!(hole["bottom"]["depth_to_tip"], true);
            }
        } else {
            let assumed = matches!(
                case,
                "missing-angle" | "missing-thread-hand" | "missing-thread-mode"
            );
            // A value the reader assumes keeps the hole; the loss names the assumption.
            let expected = if assumed { "hole" } else { "native" };
            assert_eq!(kind(&wire, 5), expected, "{case}");
            if assumed {
                let design = serde_json::to_value(&result.ir().design).unwrap();
                let feature = design["features"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|feature| feature["name"] == "Tapped")
                    .unwrap();
                assert_eq!(feature["definition"]["operation"]["kind"], "hole");
                assert!(
                    loss(&result, "onshape/history.hole-default-assumed"),
                    "{case}: {:?}",
                    result.report().losses()
                );
            } else {
                assert!(loss(&result, "onshape/history.not-supported"));
            }
        }
        validate(result);
    }
}

// Parameter regressions begin at the typed design boundary. The source evaluator
// belongs to cadmpeg; a refused source assignment is retained as a native operation.
pub(super) fn projected_parameter_design(
    features: Vec<Value>,
    parameters: Vec<Value>,
) -> (Value, crate::Report) {
    let ir = crate::design_history::tests::design_with_parameters(
        features,
        vec![crate::design_history::tests::square_sketch(1, 1)],
        None,
        parameters,
    );
    let validation = cadmpeg_ir::validate_neutral(&ir).unwrap();
    assert!(
        validation.is_ok(),
        "{}",
        crate::design_history::tests::validation_failure_summary(&validation)
    );
    let mut report = crate::Report::default();
    crate::design_history::project(&ir, &mut report).unwrap();
    let mut wire = crate::ir_wire::to_value(&ir).unwrap();
    wire["model"]["features"]
        .as_array_mut()
        .unwrap()
        .sort_by_key(|f| f["ordinal"].as_u64());
    (wire, report)
}

#[test]
fn negative_variable_angles_keep_their_signed_parameter_value() {
    use crate::design_history::tests::{feature, feature_id, native, revolve, sketch_id};
    let variable = super::tests::design_parameter(1, "sweep", -std::f64::consts::FRAC_PI_2, true);
    let span = json!({"kind":"between","start":{"kind":"at_origin"},
        "end":{"kind":"amount","value":{"kind":"parameter","value":"test:design:parameter#1"}}});
    let (wire, report) = projected_parameter_design(
        vec![
            feature(1, "Sketch", json!({"kind":"sketch","value":sketch_id(1)})),
            feature(2, "Variable", native("test:tree_node")),
            feature(3, "Ring", revolve(1, span)),
        ],
        vec![variable],
    );
    assert_eq!(kind(&wire, 2), "native");
    assert!(report.losses().iter().any(|l| l.code.as_deref()
        == Some(crate::design_history::CODE_FEATURE)
        && l.subject == "Ring"
        && l.detail.contains("negative revolve angle")));
    let parameters = wire["model"]["parameters"].as_array().unwrap();
    let variable = parameters
        .iter()
        .find(|p| p["name"] == "sweep" && p["owner"].is_null())
        .unwrap();
    assert!(
        (variable["value"]["value"].as_f64().unwrap() + std::f64::consts::FRAC_PI_2).abs()
            < f64::EPSILON
    );
    assert!(parameters
        .iter()
        .all(|p| p["owner"].as_str() != Some(feature_id(3).as_str())));
    assert!(wire["model"]["features"][2]["source_properties"]
        .get("bound_parameter")
        .is_none());
    // Typed serialization must retain the signed cache as well as its projected value.
    assert_eq!(
        wire["design"]["parameters"][0]["value"]["value"],
        -std::f64::consts::FRAC_PI_2
    );
}

#[test]
fn a_resolved_binding_after_a_refused_initial_assignment_can_drive_a_consumer() {
    use crate::design_history::tests::{extrude, feature, native, new_body, sketch_id};
    let parameter = super::tests::design_parameter(1, "span", 2.0, false);
    let span = json!({"kind":"between","start":{"kind":"at_origin"},
        "end":{"kind":"amount","value":{"kind":"parameter","value":"test:design:parameter#1"}}});
    let (wire, report) = projected_parameter_design(
        vec![
            feature(1, "Sketch", json!({"kind":"sketch","value":sketch_id(1)})),
            feature(
                2,
                "Refused assignment",
                native("test:unresolved_assignment"),
            ),
            feature(3, "Resolved binding", native("test:tree_node")),
            feature(4, "Extrude", extrude(1, Some(span), new_body())),
        ],
        vec![parameter],
    );
    assert_eq!(kind(&wire, 1), "native");
    assert_eq!(kind(&wire, 2), "tree_node");
    assert_eq!(kind(&wire, 3), "extrude");
    assert_eq!(
        wire["model"]["features"][3]["definition"]["value"]["value"]["extent"]["side"]
            ["termination"]["length"],
        2.0
    );
    assert_eq!(
        wire["model"]["features"][3]["source_properties"]["bound_parameter"],
        "span"
    );
    let refusals: Vec<_> = report
        .losses()
        .iter()
        .filter(|l| l.code.as_deref() == Some(crate::design_history::CODE_FEATURE))
        .collect();
    assert_eq!(refusals.len(), 1);
    assert_eq!(refusals[0].subject, "Refused assignment");
}

#[test]
fn unresolved_variables_refuse_sketch_dimension_values_and_leave_inactive_values_unused() {
    use crate::design_history::tests::{
        blind, design_only, extrude, feature, feature_id, native, new_body, sketch_id,
        square_sketch,
    };
    for constraint_consumer in [false, true] {
        // Keep source-expression admission coverage without asking the removed
        // reader path to reconstruct its old parameter ownership table.
        let unresolved = std::collections::BTreeSet::from(["span".to_owned()]);
        let source_depth = json!({"expression":"#span"});
        if constraint_consumer {
            let reason = super::features::quantity(
                &source_depth,
                false,
                &super::History::default(),
                &unresolved,
            )
            .unwrap_err();
            assert!(reason.contains("unresolved latest binding"), "{reason}");
        }
        let span = if constraint_consumer {
            blind(5.0)
        } else {
            json!({"kind":"between","start":{"kind":"at_origin"},"end":{"kind":"through_all"}})
        };
        let ir = design_only(
            vec![
                feature(
                    1,
                    "Base sketch",
                    json!({"kind":"sketch","value":sketch_id(1)}),
                ),
                feature(2, "Original span", native("test:tree_node")),
                feature(3, "Replacement span", native("test:tree_node")),
                feature(4, "Plate", extrude(1, Some(span), new_body())),
            ],
            vec![square_sketch(1, 1)],
            None,
        );
        let mut document = crate::ir_wire::to_value(&ir).unwrap();
        if constraint_consumer {
            // A source dimension whose latest assignment could not be resolved
            // is retained as a native relation, with no invented cached value.
            document["design"]["sketch_constraints"] = json!([{
                "id":"test:design:sketch-constraint#unresolved-depth","sketch":sketch_id(1),
                "relation":{"kind":"native","value":{"kind":"onshape:LENGTH","operands":[],"values":[]}},
                "native_options":{},"source_settings":{}
            }]);
        }
        let ir = crate::ir_wire::from_value(document).unwrap();
        let mut wire = crate::ir_wire::to_value(&ir).unwrap();
        wire["model"]["features"]
            .as_array_mut()
            .unwrap()
            .sort_by_key(|f| f["ordinal"].as_u64());
        assert_eq!(kind(&wire, 3), "extrude");
        let consumer = feature_id(if constraint_consumer { 1 } else { 4 });
        assert!(wire["model"]["parameters"]
            .as_array()
            .into_iter()
            .flatten()
            .all(|p| p["owner"].as_str() != Some(consumer.as_str())));
        if constraint_consumer {
            let constraints = wire["model"]["sketch_constraints"].as_array().unwrap();
            assert_eq!(constraints.len(), 1);
            assert_eq!(constraints[0]["definition"]["kind"], "native");
            assert!(constraints[0]["definition"].get("parameter").is_none());
        } else {
            assert_eq!(
                wire["model"]["features"][3]["definition"]["value"]["value"]["extent"]["side"]
                    ["termination"]["kind"],
                "through_all"
            );
        }
        let validation = cadmpeg_ir::validate_neutral(&ir).unwrap();
        assert!(
            validation.is_ok(),
            "{}",
            crate::design_history::tests::validation_failure_summary(&validation)
        );
    }
}

#[test]
fn caller_context_bounds_json_and_history_before_step() {
    use cadmpeg_core::decode::{DecodeArena, DecodeContext};
    for resource in ["depth", "storage", "history", "topology"] {
        let bytes = edit(&fixture("plate-fillet"), |path, value| {
            if path.ends_with("features.json") {
                if resource == "depth" {
                    value["extra"] = json!([[[[[[[[0]]]]]]]]);
                }
                if resource == "storage" {
                    value["extra"] = json!(vec![0; 4096]);
                }
            }
            if resource == "topology" && path.ends_with("bodydetails/2.json") {
                value["bodies"][0]["faces"] = json!([{"id":"face","loops":[{"coedges":vec![json!({"edgeId":"edge","orientation":true});64]}]}]);
            }
        });
        let mut policy = crate::decode::policy();
        match resource {
            "depth" => policy.limits.max_recursion_depth = 7,
            "storage" => policy.limits.max_decompressed_bytes_total = 32_768,
            "history" => policy.limits.max_entities = 3,
            "topology" => policy.limits.max_entities = 32,
            _ => panic!("unknown synthetic resource"),
        }
        // No body-building STEP: entity exhaustion must happen before projection.
        let bytes = if resource == "history" {
            members(&bytes, |m| {
                m.remove("partstudios/studio/export.step");
                let p = m.get_mut("partstudios/studio/features.json").unwrap();
                let mut j: Value = serde_json::from_slice(p).unwrap();
                j["features"].as_array_mut().unwrap().truncate(1);
                *p = serde_json::to_vec(&j).unwrap();
            })
        } else {
            bytes
        };
        let arena = DecodeArena::new();
        let (ctx, _) = DecodeContext::from_root_bytes(&bytes, &arena, &policy).unwrap();
        let mut report = crate::Report::default();
        let result = super::read(
            &ctx,
            std::path::Path::new("synthetic.onshape-bundle"),
            &bytes,
            &mut report,
            None,
        );
        let error = result.unwrap_err();
        let message = error.to_string();
        assert!(
            message.contains(match resource {
                "storage" => "JSON",
                "history" | "topology" => "Entities",
                _ => "RecursionDepth",
            }),
            "{resource}: {message}"
        );
    }
}

#[test]
fn next_face_extents_refuse_recesses_and_uncovered_interiors() {
    use crate::design_history::tests::{design_only, feature, native, sketch_id, square_sketch};
    let ir = design_only(
        vec![feature(
            1,
            "Profile",
            json!({"kind":"sketch","value":sketch_id(1)}),
        )],
        vec![square_sketch(1, 1)],
        None,
    );
    let projected = crate::ir_wire::to_value(&ir).unwrap();
    let model = super::History {
        sketches: projected["model"]["sketches"].as_array().unwrap().clone(),
        sketch_entities: projected["model"]["sketch_entities"]
            .as_array()
            .unwrap()
            .clone(),
        ..Default::default()
    };
    let profile = json!({"kind":"sketch","value":sketch_id(1)});
    // Prove the test reaches target-face coverage, rather than failing on an
    // absent source sketch or an unsupported Boolean operation.
    super::regions::ClosedProfile::read(&profile, &model).unwrap();
    let source = json!({"parameters":[{"parameterId":"operationType","value":"ADD"}]});
    for obstruction in ["recess", "interior-gap", "none"] {
        let mut state = super::topology::State::testing(vec![]);
        state.row = json!({"id":"test:design:state#input","bodies":["test:geometry:body#1"]});
        // Preserve the original missing-loop-evidence cases: a plane alone
        // cannot prove complete coverage, regardless of its nominal role.
        state.faces.insert(obstruction.to_owned(),json!({
            "id":obstruction,"surface":{"type":"PLANE","origin":{"x":0.01,"y":0.005,"z":0.001},"normal":{"z":1.0}},
            "loops":[{"isOuter":true,"coedges":[]}]}));
        let reason = super::extent::next(&state, &source, &profile, &model).unwrap_err();
        assert!(
            reason.contains("complete profile"),
            "{obstruction}: {reason}"
        );
        let ir = design_only(
            vec![
                feature(1, "Profile", json!({"kind":"sketch","value":sketch_id(1)})),
                feature(2, "Body", native("test:tree_node")),
                feature(3, "Next", native("onshape:Extrude")),
            ],
            vec![square_sketch(1, 1)],
            None,
        );
        let mut report = crate::Report::default();
        crate::design_history::project(&ir, &mut report).unwrap();
        let mut wire = crate::ir_wire::to_value(&ir).unwrap();
        wire["model"]["features"]
            .as_array_mut()
            .unwrap()
            .sort_by_key(|f| f["ordinal"].as_u64());
        assert_eq!(kind(&wire, 2), "native");
        assert!(report
            .losses()
            .iter()
            .any(|l| l.code.as_deref() == Some(crate::design_history::CODE_FEATURE)));
        let validation = cadmpeg_ir::validate_neutral(&ir).unwrap();
        assert!(
            validation.is_ok(),
            "{}",
            crate::design_history::tests::validation_failure_summary(&validation)
        );
    }
}

#[test]
fn thin_variants_keep_source_fidelity_valid_and_native_design_fallback() {
    for midplane in [false, true] {
        for flip in [false, true] {
            for second in ["0 mm", "0.2 mm"] {
                let bytes = edit(&fixture("plate-fillet"), |path, response| {
                    if path.ends_with("features.json") {
                        let feature = &mut response["features"][1];
                        parameter(feature, "bodyType")["value"] = json!("THIN");
                        feature["parameters"].as_array_mut().unwrap().extend([
                            json!({"parameterId":"midplane","value":midplane}),
                            json!({"parameterId":"flipWall","value":flip}),
                            json!({"parameterId":"thickness1","expression":"0.1 mm"}),
                            json!({"parameterId":"thickness2","expression":second}),
                        ]);
                    }
                });
                let result = decode(&bytes);
                assert_eq!(kind(&wire(&result), 1), "native");
                assert_typed_native_fallback(&result, 1);
                assert!(loss(&result, "onshape/extrude.thin-not-supported"));
                validate(result);
            }
        }
    }
}

#[test]
fn embedded_step_consumes_the_parent_entity_allowance() {
    use cadmpeg_core::decode::{DecodeArena, DecodeContext};
    let bytes = members(&fixture("plate-fillet"), |members| {
        members.retain(|path, _| !path.contains("/bodydetails/"));
        members.insert(
            "partstudios/studio/bodydetails/index.json".into(),
            b"[]".to_vec(),
        );
        members.insert(
            "partstudios/studio/features.json".into(),
            br#"{"features":[]}"#.to_vec(),
        );
    });
    let mut policy = crate::decode::policy();
    policy.limits.max_entities = 3;
    let arena = DecodeArena::new();
    let (ctx, _) = DecodeContext::from_root_bytes(&bytes, &arena, &policy).unwrap();
    let error = super::read(
        &ctx,
        std::path::Path::new("synthetic.onshape-bundle"),
        &bytes,
        &mut crate::Report::default(),
        None,
    )
    .unwrap_err();
    assert!(error.to_string().contains("Entities"), "{error}");
}

#[test]
fn admitted_json_trees_are_reused_without_reparsing() {
    use cadmpeg_core::decode::{DecodeArena, DecodeContext};
    let bytes = fixture("plate-fillet");
    let arena = DecodeArena::new();
    let policy = crate::decode::policy();
    let (ctx, _) = DecodeContext::from_root_bytes(&bytes, &arena, &policy).unwrap();
    let bundle = super::archive::Bundle::open(&ctx, &bytes).unwrap();
    for path in [
        "manifest.json",
        "partstudios/studio/features.json",
        "partstudios/studio/bodydetails/2.json",
    ] {
        assert!(std::ptr::eq(
            bundle.json(path).unwrap(),
            bundle.json(path).unwrap()
        ));
    }
}

#[test]
fn opaque_json_attachments_are_not_admitted_as_studio_response_trees() {
    let bytes = members(&fixture("plate-fillet"), |members| {
        members.insert(
            "attachments/opaque.json".into(),
            b"opaque attachment".to_vec(),
        );
        members.insert(
            "partstudios/other/configuration.json".into(),
            b"opaque unrelated payload".to_vec(),
        );
    });
    let result = decode(&bytes);
    assert_eq!(kind(&wire(&result), 1), "extrude");
    validate(result);
}
