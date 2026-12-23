//! Synthetic REST bundles only; fixture provenance and generator live in fixtures/.
#![cfg(feature = "onshape")]
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};

use dutchman_core::{read_bytes, Format, Model, Report, Severity};
use serde_json::{json, Value};

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(format!("tests/fixtures/onshape-{name}.onshape-bundle")),
    )
    .unwrap()
}

/// The in-tree REST reader alone: the tests below pin what it states, which the fallback keeps.
fn read(bytes: &[u8]) -> Result<(Model, Report), dutchman_core::Error> {
    let mut report = Report::default();
    let model =
        dutchman_core::read_onshape_in_tree(Path::new("test.onshape-bundle"), bytes, &mut report)?;
    Ok((model, report))
}

fn changed(bytes: &[u8], mut edit: impl FnMut(&str, &mut Value)) -> Vec<u8> {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for i in 0..archive.len() {
        let mut member = archive.by_index(i).unwrap();
        let mut data = Vec::new();
        member.read_to_end(&mut data).unwrap();
        if member.name().unwrap().ends_with(".json") {
            let mut value = serde_json::from_slice(&data).unwrap();
            edit(&member.name().unwrap(), &mut value);
            data = serde_json::to_vec(&value).unwrap();
        }
        zip.start_file(
            member.name().unwrap().as_ref(),
            zip::write::SimpleFileOptions::default(),
        )
        .unwrap();
        zip.write_all(&data).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

/// The rows of a model-history arena, as the history mappers read them.
fn arena(model: &Model, name: &str) -> Vec<Value> {
    dutchman_core::ir_wire::to_value(&model.ir).unwrap()["model"][name]
        .as_array()
        .cloned()
        .unwrap_or_default()
}

#[test]
fn rest_history_replaces_the_step_members_snapshot_design() {
    let (model, _) = read(&fixture("plate-fillet")).unwrap();
    assert!(model.ir.design.features.is_empty());
    assert!(model.ir.design.containers.is_empty());
    assert!(!model.ir.geometry.bodies.is_empty());
    assert!(model.source_step.is_some());
    let mut features = arena(&model, "features");
    features.sort_by_key(|row| row["ordinal"].as_u64());
    assert_eq!(
        features
            .iter()
            .map(|row| row["definition"]["value"]["kind"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["sketch", "extrude", "fillet"]
    );
}

fn timeline(model: &Model) -> Value {
    let mut wire = dutchman_core::ir_wire::to_value(&model.ir).unwrap();
    // Tests read the topology rows' lists, which the document shares.
    dutchman_core::state_parts::unshare(&mut wire);
    wire["model"]["features"]
        .as_array_mut()
        .unwrap()
        .sort_by_key(|f| f["ordinal"].as_u64());
    wire
}

fn kinds(model: &Model) -> Vec<String> {
    timeline(model)["model"]["features"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| {
            f["definition"]["value"]["kind"]
                .as_str()
                .unwrap()
                .to_owned()
        })
        .collect()
}

#[test]
fn synthetic_bundles_retain_the_expected_cadir_rows_and_final_step() {
    for (name, expected) in [
        ("plate-fillet", vec!["sketch", "extrude", "fillet"]),
        ("revolve", vec!["sketch", "native"]),
        ("hole", vec!["sketch", "extrude", "sketch", "hole"]),
        ("unsupported", vec!["sketch", "extrude", "native"]),
    ] {
        let (model, report) = read(&fixture(name)).unwrap();
        assert_eq!(kinds(&model), expected, "{name}: {:?}", report.losses());
        assert_eq!(model.ir.geometry.bodies.len(), 1);
        let wire = timeline(&model);
        // The CADIR wire reader refuses the design arenas the wire omits, so the full document
        // is read back through `ir_wire`, and the bare wire is read as the reader states it.
        let roundtrip = dutchman_core::ir_wire::from_value(
            dutchman_core::ir_wire::to_value(&model.ir).unwrap(),
        )
        .unwrap();
        assert_eq!(roundtrip, model.ir);
        let bare: cadmpeg_ir::CadIr =
            serde_json::from_value(serde_json::to_value(&model.ir).unwrap()).unwrap();
        assert_eq!(bare.geometry, model.ir.geometry);
        assert!(wire["model"].get("bodies").is_none());
        assert!(!wire["geometry"]["edges"].as_array().unwrap().is_empty());
        for edge in wire["geometry"]["edges"].as_array().unwrap() {
            assert!(edge.get("start").is_none());
            assert!(edge["ends"].is_object());
        }
        for arena in ["curves", "surfaces"] {
            for carrier in wire["geometry"][arena].as_array().unwrap() {
                assert_eq!(carrier["geometry"]["kind"], "solved");
                assert!(carrier["geometry"]["value"]["kind"].is_string());
            }
        }
        assert_eq!(
            wire["model"]["features"][1]["outputs"],
            if name == "revolve" {
                json!([])
            } else {
                json!([model.ir.geometry.bodies[0].id])
            }
        );
        assert!(model
            .source_step
            .as_ref()
            .unwrap()
            .starts_with("ISO-10303-21;"));
        assert_eq!(model.source_file.as_deref(), Some("test.onshape-bundle"));
        let losses: Vec<_> = report
            .losses()
            .iter()
            .filter(|loss| {
                loss.code
                    .as_deref()
                    .is_some_and(|s| s.starts_with("onshape/"))
            })
            .collect();
        if matches!(name, "unsupported" | "revolve") {
            assert_eq!(losses.len(), 1);
            assert_eq!(
                losses[0].code.as_deref(),
                Some("onshape/history.not-supported")
            );
            assert!(losses[0].detail.contains(if name == "unsupported" {
                "custom FeatureScript"
            } else {
                "producer"
            }));
        } else {
            assert!(losses.is_empty(), "{name}: {losses:?}");
        }
    }
}

#[test]
fn custom_features_name_the_missing_frozen_shape_even_with_rollback_details() {
    let source = fixture("plate-fillet");
    let (original, _) = read(&source).unwrap();
    for ordinal in [1, 2] {
        let bytes = changed(&source, |path, value| {
            if path.ends_with("features.json") {
                // A custom studio can use the same feature type as a built-in.
                value["features"][ordinal]["namespace"] = json!("synthetic");
            }
        });
        let (model, report) = read(&bytes).unwrap();
        let wire = timeline(&model);
        let feature = &wire["model"]["features"][ordinal];
        assert_eq!(feature["definition"]["value"]["kind"], "native");
        assert_eq!(feature["outputs"], json!([]));
        let name = feature["name"].as_str().unwrap();
        let unsupported: Vec<_> = report
            .losses()
            .iter()
            .filter(|l| l.code.as_deref() == Some("onshape/history.not-supported"))
            .collect();
        // The custom feature has exactly one loss. A later feature that consumed its result can
        // add its own (its producer is unproved); nothing earlier may.
        let later: Vec<&str> = wire["model"]["features"]
            .as_array()
            .unwrap()
            .iter()
            .skip(ordinal + 1)
            .filter_map(|f| f["name"].as_str())
            .collect();
        let losses: Vec<_> = unsupported.iter().filter(|l| l.subject == name).collect();
        assert_eq!(losses.len(), 1, "{unsupported:?}");
        for other in unsupported.iter().filter(|l| l.subject != name) {
            assert!(later.contains(&other.subject.as_str()), "{other:?}");
        }
        let loss = losses[0];
        assert_eq!(loss.subject, name);
        assert_eq!(loss.severity, Severity::Degraded);
        let reason = format!(
            "custom FeatureScript feature {name} is not supported yet: bundle format 1 \
             lacks complete per-feature body geometry to prove a frozen step"
        );
        assert_eq!(
            loss.detail,
            format!("{reason}; kept the final STEP geometry")
        );
        assert!(feature["definition"]["value"]["value"]["kind"]
            .as_str()
            .unwrap()
            .contains(&reason));
        assert_eq!(model.source_step, original.source_step);
        assert_eq!(model.ir.geometry, original.ir.geometry);
    }
}

#[test]
fn custom_feature_stop_uses_its_id_when_the_name_is_absent() {
    let bytes = changed(&fixture("unsupported"), |path, value| {
        if path.ends_with("features.json") {
            value["features"][2].as_object_mut().unwrap().remove("name");
        }
    });
    let (_, report) = read(&bytes).unwrap();
    assert!(report.losses().iter().any(|l| l.subject == "Custom feature"
        && l.detail
            .contains("custom FeatureScript feature Custom feature")));
}

#[test]
fn suppressed_custom_features_do_not_report_a_frozen_shape_gap() {
    for key in ["suppressed", "parentSuppressed"] {
        let bytes = changed(&fixture("unsupported"), |path, value| {
            if path.ends_with("features.json") {
                value["features"][2][key] = json!(true);
            }
        });
        let (_, report) = read(&bytes).unwrap();
        assert!(!report.losses().iter().any(|l| l
            .code
            .as_deref()
            .is_some_and(|code| code.starts_with("onshape/"))));
    }
}

#[test]
fn built_in_plane_queries_preserve_quoted_identity() {
    for (plane, expected) in [
        ("Top", vec!["sketch", "native"]),
        ("T op", vec!["native", "native"]),
    ] {
        let bytes = changed(&fixture("revolve"), |path, value| {
            if path.ends_with("features.json") {
                let query = &mut value["features"][0]["parameters"][0]["queries"][0];
                *query = json!({
                    "btType": "BTMIndividualQuery-138",
                    "queryString": format!("qCreatedBy ( makeId ( \"{plane}\" ), EntityType.FACE ) ;")
                });
            }
        });
        let (model, report) = read(&bytes).unwrap();
        assert_eq!(kinds(&model), expected, "{plane}: {:?}", report.losses());
        if plane == "T op" {
            assert!(report
                .losses()
                .iter()
                .any(|loss| loss.detail.contains("sketch plane query")));
        }
    }
}

#[test]
fn exact_input_edges_are_converted_from_meters_at_the_feature_rollback() {
    let (model, _) = read(&fixture("plate-fillet")).unwrap();
    let wire = timeline(&model);
    let state = &wire["model"]["feature_input_topologies"][0];
    assert_eq!(state["input_of"], "onshape:model:feature#Corner%20round");
    assert_eq!(
        state["edge_geometry"][0]["interior"],
        json!({"x": 0.0, "y": 0.0, "z": 1.0})
    );
    assert_eq!(state["edge_geometry"][0]["end"]["z"], 2.0);
    assert_eq!(
        wire["model"]["sketch_entities"][0]["geometry"]["end"]["u"],
        20.0
    );
    assert_eq!(
        wire["model"]["sketch_constraints"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(wire["model"]["parameters"][0]["value"]["value"], 20.0);
}

#[test]
fn unresolved_edges_never_fall_back_to_final_topology_or_another_rollback() {
    for failure in ["id", "index", "microversion", "curve", "duplicate"] {
        let bytes = changed(&fixture("plate-fillet"), |path, value| {
            if path.ends_with("bodydetails/2.json") {
                match failure {
                    "id" => value["bodies"][0]["edges"][0]["id"] = json!("other"),
                    "microversion" => value["microversionId"]["theId"] = json!("other"),
                    "curve" => value["bodies"][0]["edges"][0]["curve"]["type"] = json!("BCURVE"),
                    "duplicate" => {
                        let row = value["bodies"][0]["edges"][0].clone();
                        value["bodies"][0]["edges"]
                            .as_array_mut()
                            .unwrap()
                            .push(row);
                    }
                    _ => {}
                }
            }
            if path.ends_with("bodydetails/index.json") && failure == "index" {
                *value = json!([1]);
            }
        });
        let (model, report) = read(&bytes).unwrap();
        assert_eq!(kinds(&model), ["sketch", "extrude", "native"]);
        assert!(arena(&model, "feature_input_topologies").is_empty());
        assert!(
            report
                .losses()
                .iter()
                .any(|loss| loss.code.as_deref() == Some("onshape/history.not-supported")),
            "{failure}: {:?}",
            report.losses()
        );
    }
}

#[test]
fn wrong_magic_schema_and_microversion_are_refused() {
    assert!(read(b"not a zip").is_err());
    for failure in [
        "schema",
        "microversion",
        "assembly",
        "multiple",
        "path",
        "duplicate",
    ] {
        let bytes = changed(&fixture("revolve"), |path, value| {
            if path == "manifest.json" {
                match failure {
                    "schema" => value["schema"] = json!("dutchman.onshape-bundle/2"),
                    "assembly" => value["elements"][0]["type"] = json!("ASSEMBLY"),
                    "multiple" => {
                        let row = value["elements"][0].clone();
                        value["elements"].as_array_mut().unwrap().push(row);
                    }
                    "path" => value["elements"][0]["id"] = json!("../studio"),
                    _ => {}
                }
            }
            if path.ends_with("features.json") {
                if failure == "microversion" {
                    value["sourceMicroversion"] = json!("other");
                }
                if failure == "duplicate" {
                    value["features"][1]["featureId"] = value["features"][0]["featureId"].clone();
                }
            }
        });
        if matches!(failure, "microversion" | "duplicate") {
            let (_, report) = read(&bytes).unwrap();
            assert!(!report.losses().is_empty(), "{failure}");
        } else {
            assert!(read(&bytes).is_err(), "{failure}");
        }
    }
    assert_eq!(
        Format::from_path(&PathBuf::from("Plate.ONSHAPE-BUNDLE")),
        Some(Format::OnshapeBundle)
    );
    assert!(read_bytes(
        Format::InventorPart,
        Path::new("renamed.ipt"),
        &fixture("hole"),
        &mut Report::default()
    )
    .is_err());
}

#[test]
fn consistency_flag_refuses_mixed_snapshots_and_preserves_legacy_v1() {
    // The checked-in v1 fixtures predate the optional consistency/provenance fields.
    let legacy = fixture("revolve");
    let (original, _) = read(&legacy).unwrap();
    let consistent = changed(&legacy, |path, value| {
        if path == "manifest.json" {
            value["consistent"] = json!(true);
        }
    });
    let (current, _) = read(&consistent).unwrap();
    assert_eq!(current.ir, original.ir);
    assert_eq!(current.source_step, original.source_step);

    let inconsistent = changed(&legacy, |path, value| {
        if path == "manifest.json" {
            value["consistent"] = json!(false);
        }
        // This must be refused before trying to decode construction history.
        if path.ends_with("features.json") {
            value["features"] = Value::Null;
        }
    });
    let reason = read(&inconsistent).unwrap_err().to_string();
    assert!(reason.contains("marked inconsistent"), "{reason}");
    assert!(
        reason.contains("fetch it again, or use a version link"),
        "{reason}"
    );
    for flag in [Value::Null, json!("false"), json!(0)] {
        let malformed = changed(&legacy, |path, value| {
            if path == "manifest.json" {
                value["consistent"] = flag.clone();
            }
        });
        assert!(read(&malformed)
            .unwrap_err()
            .to_string()
            .contains("consistency flag must be true or false"));
    }
}

#[test]
fn unsupported_sketch_constraints_keep_exact_curves_with_a_named_loss() {
    let bytes = changed(&fixture("revolve"), |path, value| {
        if path.ends_with("features.json") {
            value["features"][0]["constraints"][0]["constraintType"] = json!("FREEZE");
        }
    });
    let (model, report) = read(&bytes).unwrap();
    assert_eq!(kinds(&model), ["sketch", "native"]);
    assert_eq!(arena(&model, "sketch_entities").len(), 4);
    assert_eq!(arena(&model, "sketch_constraints").len(), 1);
    assert!(report.losses().iter().any(|loss| loss.code.as_deref()
        == Some("onshape/sketch.constraint-not-supported")
        && loss.detail.contains("FREEZE")));
}

#[test]
fn extrude_operations_through_all_and_equal_chamfers_map() {
    for operation in ["NEW", "ADD", "REMOVE", "INTERSECT"] {
        let bytes = changed(&fixture("plate-fillet"), |path, value| {
            if path.ends_with("features.json") {
                value["features"][1]["parameters"][1]["value"] = json!(operation);
                value["features"][1]["parameters"][3]["value"] = json!("THROUGH_ALL");
                value["features"][2]["featureType"] = json!("chamfer");
                value["features"][2]["parameters"][1]["parameterId"] = json!("width");
                value["features"][2]["parameters"].as_array_mut().unwrap().push(json!({"btType": "BTMParameterEnum-145", "parameterId": "chamferType", "value": "EQUAL_OFFSETS"}));
            }
        });
        let (model, report) = read(&bytes).unwrap();
        assert_eq!(
            kinds(&model),
            ["sketch", "extrude", "chamfer"],
            "{:?}",
            report.losses()
        );
        let wire = timeline(&model);
        assert_eq!(
            wire["model"]["features"][1]["definition"]["value"]["value"]["extent"]["side"]
                ["termination"]["kind"],
            "through_all"
        );
        assert_eq!(
            wire["model"]["features"][2]["source_properties"],
            json!({"tangent_propagation": "off"})
        );
        assert_eq!(wire["model"]["features"][1]["source_properties"], json!({}));
    }
}

#[test]
fn up_to_face_uses_analytic_boundaries_of_that_feature_input() {
    let bytes = changed(&fixture("plate-fillet"), |path, value| {
        if path.ends_with("features.json") {
            value["features"][2] = json!({"btType": "BTMFeature-134", "featureType": "extrude", "featureId": "toFace", "name": "To face", "parameters": [
                {"parameterId": "bodyType", "value": "SOLID"}, {"parameterId": "operationType", "value": "NEW"},
                {"parameterId": "entities", "queries": [{"btType": "BTMIndividualSketchRegionQuery-140", "featureId": "Base sketch"}]},
                {"parameterId": "endBound", "value": "UP_TO_SURFACE"},
                {"parameterId": "endBoundEntityFace", "queries": [{"btType": "BTMIndividualQuery-138", "deterministicIds": ["top"]}]}
            ]});
        }
        if path.ends_with("bodydetails/2.json") {
            let points = [
                [0.0, 0.0, 0.002],
                [0.02, 0.0, 0.002],
                [0.02, 0.01, 0.002],
                [0.0, 0.01, 0.002],
            ];
            let point = |p: [f64; 3]| json!({"x": p[0], "y": p[1], "z": p[2]});
            let edges: Vec<_> = (0..4).map(|i| {
                let a = points[i];
                let b = points[(i+1)%4];
                let delta = std::array::from_fn::<_,3,_>(|j| b[j]-a[j]);
                let length = delta.iter().map(|v| v*v).sum::<f64>().sqrt();
                json!({"id": format!("edge{i}"), "curve": {"type": "LINE", "origin": point(a), "direction": point(delta.map(|v| v/length))},
                    "geometry": {"startPoint": point(a), "endPoint": point(b), "midPoint": point(std::array::from_fn(|j| (a[j]+b[j])/2.0))}})
            }).collect();
            value["bodies"][0]["edges"] = json!(edges);
            value["bodies"][0]["faces"] = json!([{"id": "top", "surface": {"type": "PLANE", "origin": point(points[0]), "normal": point([0.0,0.0,1.0])},
                "loops": [{"isOuter": true, "coedges": (0..4).map(|i| json!({"edgeId": format!("edge{i}"), "orientation": true})).collect::<Vec<_>>()}]}]);
        }
    });
    let (model, report) = read(&bytes).unwrap();
    assert_eq!(
        kinds(&model),
        ["sketch", "extrude", "extrude"],
        "{:?}",
        report.losses()
    );
    let wire = timeline(&model);
    let termination = &wire["model"]["features"][2]["definition"]["value"]["value"]["extent"]
        ["side"]["termination"];
    assert_eq!(termination["kind"], "to_face");
    assert_eq!(
        termination["face"]["value"]["state"],
        "onshape:model:input#toFace"
    );
    assert_eq!(
        wire["model"]["feature_input_topologies"][0]["edge_geometry"][0]["faces"],
        json!(["top"])
    );

    let curved = changed(&bytes, |path, value| {
        if path.ends_with("bodydetails/2.json") {
            value["bodies"][0]["faces"][0]["surface"]["type"] = json!("CYLINDER");
        }
    });
    let (model, report) = read(&curved).unwrap();
    assert_eq!(kinds(&model), ["sketch", "extrude", "native"]);
    assert!(report
        .losses()
        .iter()
        .any(|loss| loss.detail.contains("non-planar terminating")));
}

/// A synthetic box body in meters: twelve straight edges and six planar faces whose
/// `orientation` says whether the outward side follows the stored surface normal.
fn box_body(low: [f64; 3], high: [f64; 3], tag: &str) -> (Vec<Value>, Vec<Value>) {
    let corner = |i: usize| -> [f64; 3] {
        std::array::from_fn(|axis| {
            if i >> axis & 1 == 1 {
                high[axis]
            } else {
                low[axis]
            }
        })
    };
    let point = |p: [f64; 3]| json!({"x": p[0], "y": p[1], "z": p[2]});
    let mut edges = Vec::new();
    let mut ends = Vec::new();
    for a in 0..8usize {
        for axis in 0..3 {
            if a >> axis & 1 == 0 {
                let b = a | 1 << axis;
                let (p, q) = (corner(a), corner(b));
                let mut direction = [0.0; 3];
                direction[axis] = 1.0;
                edges.push(json!({"id": format!("{tag}e{a}{b}"), "curve": {"type": "LINE", "origin": point(p), "direction": point(direction)},
                    "geometry": {"startPoint": point(p), "endPoint": point(q), "midPoint": point(std::array::from_fn(|j| (p[j] + q[j]) / 2.0))}}));
                ends.push((a, b));
            }
        }
    }
    let mut faces = Vec::new();
    for axis in 0..3 {
        for (side, name) in [(0, "low"), (1, "high")] {
            let mut normal = [0.0; 3];
            normal[axis] = 1.0;
            let (min, max) = (
                corner(side << axis),
                corner(7 & !(usize::from(side == 0) << axis)),
            );
            let coedges: Vec<_> = ends
                .iter()
                .filter(|(a, b)| a >> axis & 1 == side && b >> axis & 1 == side)
                .map(|(a, b)| json!({"edgeId": format!("{tag}e{a}{b}"), "orientation": true}))
                .collect();
            faces.push(
                json!({"id": format!("{tag}{name}{axis}"), "orientation": side == 1,
                "surface": {"type": "PLANE", "origin": point(min), "normal": point(normal)},
                "box": {"minCorner": point(min), "maxCorner": point(max)},
                "loops": [{"isOuter": true, "coedges": coedges}]}),
            );
        }
    }
    (edges, faces)
}

fn up_to_next(operation: &str, extra: Option<([f64; 3], [f64; 3])>) -> Vec<u8> {
    changed(&fixture("plate-fillet"), |path, value| {
        if path.ends_with("features.json") {
            value["features"][2] = json!({"btType": "BTMFeature-134", "featureType": "extrude", "featureId": "toNext", "name": "To next", "parameters": [
                {"parameterId": "bodyType", "value": "SOLID"}, {"parameterId": "operationType", "value": operation},
                {"parameterId": "entities", "queries": [{"btType": "BTMIndividualSketchRegionQuery-140", "featureId": "Base sketch"}]},
                {"parameterId": "endBound", "value": "UP_TO_NEXT"}
            ]});
        }
        if path.ends_with("bodydetails/2.json") {
            let (mut edges, mut faces) = box_body([0.0; 3], [0.02, 0.01, 0.002], "");
            if let Some((low, high)) = extra {
                let (more_edges, more_faces) = box_body(low, high, "boss");
                edges.extend(more_edges);
                faces.extend(more_faces);
            }
            value["bodies"][0]["edges"] = json!(edges);
            value["bodies"][0]["faces"] = json!(faces);
        }
    })
}

#[test]
fn up_to_next_maps_exact_stored_coverage_and_refuses_an_earlier_recess() {
    for (bytes, typed) in [
        (up_to_next("REMOVE", None), true),
        (up_to_next("NEW", None), false),
        (
            up_to_next(
                "REMOVE",
                Some(([0.005, 0.002, 0.0005], [0.008, 0.004, 0.001])),
            ),
            false,
        ),
    ] {
        let (model, report) = read(&bytes).unwrap();
        assert_eq!(
            kinds(&model),
            [
                "sketch",
                "extrude",
                if typed { "extrude" } else { "native" }
            ]
        );
        if typed {
            continue;
        }
        assert!(report.losses().iter().any(|l| l.code.as_deref()
            == Some("onshape/history.not-supported")
            && l.detail.contains("complete profile")));
        assert!(model.source_step.is_some());
    }
}

#[test]
fn up_to_next_proves_a_slanted_stored_target_over_the_complete_profile() {
    // Raise the top of a synthetic box linearly along X, leaving its bottom on XY.
    let bytes = changed(&up_to_next("REMOVE", None), |path, value| {
        if !path.ends_with("bodydetails/2.json") {
            return;
        }
        let point = |p: &mut Value| {
            let x = p["x"].as_f64().unwrap();
            let z = p["z"].as_f64().unwrap();
            p["z"] = json!(z * (1.0 + 10.0 * x));
        };
        for edge in value["bodies"][0]["edges"].as_array_mut().unwrap() {
            for key in ["startPoint", "midPoint", "endPoint"] {
                point(&mut edge["geometry"][key]);
            }
            point(&mut edge["curve"]["origin"]);
            let start = &edge["geometry"]["startPoint"];
            let end = &edge["geometry"]["endPoint"];
            edge["curve"]["direction"] = json!({
                "x": end["x"].as_f64().unwrap() - start["x"].as_f64().unwrap(),
                "y": end["y"].as_f64().unwrap() - start["y"].as_f64().unwrap(),
                "z": end["z"].as_f64().unwrap() - start["z"].as_f64().unwrap()
            });
        }
        for face in value["bodies"][0]["faces"].as_array_mut().unwrap() {
            point(&mut face["surface"]["origin"]);
            point(&mut face["box"]["minCorner"]);
            point(&mut face["box"]["maxCorner"]);
            if face["id"] == "high2" {
                face["surface"]["normal"] = json!({"x": -0.02, "y": 0.0, "z": 1.0});
            }
        }
    });
    let (model, report) = read(&bytes).unwrap();
    assert_eq!(
        kinds(&model),
        ["sketch", "extrude", "extrude"],
        "{:?}",
        report.losses()
    );
}

#[test]
fn symmetric_non_blind_extrudes_keep_a_specific_loss() {
    for bound in ["UP_TO_NEXT", "UP_TO_SURFACE", "THROUGH_ALL"] {
        let bytes = changed(&up_to_next("REMOVE", None), |path, value| {
            if path.ends_with("features.json") {
                let parameters = value["features"][2]["parameters"].as_array_mut().unwrap();
                parameters
                    .iter_mut()
                    .find(|p| p["parameterId"] == "endBound")
                    .unwrap()["value"] = json!(bound);
                parameters.push(json!({"parameterId": "symmetric", "value": true}));
            }
        });
        let (model, report) = read(&bytes).unwrap();
        assert_eq!(kinds(&model), ["sketch", "extrude", "native"]);
        assert!(
            report.losses().iter().any(|loss| loss
                .detail
                .contains("symmetric extrudes with this bound are not supported yet")),
            "{:?}",
            report.losses()
        );
    }
}

#[test]
fn circles_arcs_and_simple_splines_remain_exact_sketch_entities() {
    let bytes = changed(&fixture("revolve"), |path, value| {
        if path.ends_with("features.json") {
            value["features"][0]["constraints"] = json!([]);
            value["features"][0]["entities"] = json!([
                {"btType": "BTMSketchCurve-4", "entityId": "circle", "geometry": {"btType": "BTCurveGeometryCircle-115", "xCenter": 0.0, "yCenter": 0.0, "radius": 0.005}},
                {"btType": "BTMSketchCurveSegment-155", "entityId": "arc", "startParam": 0.0, "endParam": std::f64::consts::FRAC_PI_2,
                 "geometry": {"btType": "BTCurveGeometryCircle-115", "xCenter": 0.01, "yCenter": 0.0, "radius": 0.002, "xDir": 1.0, "yDir": 0.0}},
                {"btType": "BTMSketchCurve-4", "entityId": "spline", "isConstruction": true,
                 "geometry": {"btType": "BTCurveGeometrySpline-118", "degree": 3, "dimension": 2, "controlPointCount": 4,
                 "controlPoints": [0.0,0.0, 0.001,0.002, 0.003,0.002, 0.004,0.0], "knots": [0.0,0.0,0.0,0.0,1.0,1.0,1.0,1.0]}}
            ]);
        }
    });
    let (model, report) = read(&bytes).unwrap();
    assert_eq!(kinds(&model), ["sketch", "native"], "{:?}", report.losses());
    let wire = timeline(&model);
    let entities = wire["model"]["sketch_entities"].as_array().unwrap();
    assert_eq!(
        entities
            .iter()
            .map(|e| e["geometry"]["kind"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["arc", "circle", "nurbs"]
    );
    assert_eq!(entities[1]["geometry"]["radius"], 5.0);
    assert_eq!(
        entities[2]["geometry"]["curve"]["poles"]["points"][1],
        json!({"u": 1.0, "v": 2.0})
    );
}

#[test]
fn archive_allocation_and_expansion_are_bounded_before_decode() {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    zip.start_file(
        "manifest.json",
        zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated),
    )
    .unwrap();
    zip.write_all(&vec![b' '; (32 << 20) + 1]).unwrap();
    let bytes = zip.finish().unwrap().into_inner();
    assert!(read(&bytes)
        .unwrap_err()
        .to_string()
        .contains("expanded data"));

    let mut bytes = fixture("revolve");
    let end = bytes.windows(4).rposition(|w| w == b"PK\x05\x06").unwrap();
    bytes[end + 8..end + 12].copy_from_slice(&[0xff; 4]);
    assert!(read(&bytes)
        .unwrap_err()
        .to_string()
        .contains("ZIP directory"));

    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    zip.start_file("../manifest.json", zip::write::SimpleFileOptions::default())
        .unwrap();
    zip.write_all(b"{}").unwrap();
    assert!(read(&zip.finish().unwrap().into_inner()).is_err());
}

#[test]
fn rest_zero_defaults_and_empty_constraints_can_be_omitted() {
    let bytes = changed(&fixture("plate-fillet"), |path, value| {
        if path.ends_with("features.json") {
            value["features"][0]
                .as_object_mut()
                .unwrap()
                .remove("constraints");
            for entity in value["features"][0]["entities"].as_array_mut().unwrap() {
                if let Some(geometry) = entity.get_mut("geometry").and_then(Value::as_object_mut) {
                    geometry.retain(|_, value| value.as_f64() != Some(0.0));
                }
                entity.as_object_mut().unwrap().remove("startParam");
            }
        }
        if path.ends_with("bodydetails/2.json") {
            let edge = &mut value["bodies"][0]["edges"][0];
            for key in ["origin", "direction"] {
                edge["curve"][key]
                    .as_object_mut()
                    .unwrap()
                    .retain(|_, v| v.as_f64() != Some(0.0));
            }
        }
    });
    let (model, report) = read(&bytes).unwrap();
    assert_eq!(
        kinds(&model),
        ["sketch", "extrude", "fillet"],
        "{:?}",
        report.losses()
    );
    assert!(arena(&model, "sketch_constraints").is_empty());
}

#[test]
fn unsupported_variants_and_unresolved_quantities_get_named_losses() {
    for (field, expected) in [
        ("radius", "radius"),
        (
            "tangentPropagation",
            "tangent propagation needs complete input vertices and endpoint tangents",
        ),
        ("isVariable", "isVariable"),
        ("deterministicIds", "deterministic"),
        ("crossSection", "circular constant-radius"),
    ] {
        let bytes = changed(&fixture("plate-fillet"), |path, value| {
            if path.ends_with("features.json") {
                let parameters = value["features"][2]["parameters"].as_array_mut().unwrap();
                match field {
                    "radius" => {
                        parameters[1] = json!({"parameterId": "radius", "expression": "#unknown"})
                    }
                    "deterministicIds" => {
                        parameters[0]["queries"][0]["deterministicIds"] = json!([])
                    }
                    "crossSection" => parameters[2]["value"] = json!("CONIC"),
                    _ => parameters.push(json!({"parameterId": field, "value": true})),
                }
            }
        });
        let (model, report) = read(&bytes).unwrap();
        assert_eq!(kinds(&model), ["sketch", "extrude", "native"]);
        assert!(
            report.losses().iter().any(|loss| loss.code.as_deref()
                == Some("onshape/history.not-supported")
                && loss.detail.contains(expected)),
            "{field}: {:?}",
            report.losses()
        );
    }
}

#[test]
fn boolean_scopes_must_resolve_to_the_sole_rollback_body() {
    for operation in ["ADD", "REMOVE", "INTERSECT"] {
        let bytes = changed(&fixture("plate-fillet"), |path, value| {
            if path.ends_with("features.json") {
                value["features"][2] = json!({"btType": "BTMFeature-134", "featureType": "extrude", "featureId": "scoped", "name": "Scoped extrude", "parameters": [
                    {"parameterId": "bodyType", "value": "SOLID"}, {"parameterId": "operationType", "value": operation},
                    {"parameterId": "entities", "queries": [{"btType": "BTMIndividualSketchRegionQuery-140", "featureId": "Base sketch"}]},
                    {"parameterId": "endBound", "value": "THROUGH_ALL"},
                    {"parameterId": "booleanScope", "queries": [{"btType": "BTMIndividualQuery-138", "deterministicIds": ["body"]}]}
                ]});
            }
        });
        let (model, report) = read(&bytes).unwrap();
        assert_eq!(
            kinds(&model),
            ["sketch", "extrude", "extrude"],
            "{:?}",
            report.losses()
        );
        let wire = timeline(&model);
        assert_eq!(
            wire["model"]["features"][1]["outputs"],
            json!([model.ir.geometry.bodies[0].id])
        );
        let bad_scope = changed(&bytes, |path, value| {
            if path.ends_with("features.json") {
                value["features"][2]["parameters"][4]["queries"][0]["deterministicIds"] =
                    json!(["other"]);
            }
        });
        let (model, report) = read(&bad_scope).unwrap();
        assert_eq!(kinds(&model), ["sketch", "extrude", "native"]);
        assert!(report
            .losses()
            .iter()
            .any(|loss| loss.detail.contains("Boolean scope does not select")));
    }
}

#[test]
fn diameter_dimensions_use_the_length_parameter() {
    let bytes = changed(&fixture("hole"), |path, value| {
        if path.ends_with("features.json") {
            value["features"][2]["entities"] = json!([{"btType":"BTMSketchCurve-4","entityId":"circle",
                "geometry":{"btType":"BTCurveGeometryCircle-115","radius":0.003}}]);
            value["features"][2]["constraints"] = json!([{"constraintType":"DIAMETER","entityId":"diameter-dimension",
                "parameters":[{"parameterId":"localFirst","value":"circle"},{"parameterId":"length","expression":"6 mm"}]}]);
        }
    });
    let (model, report) = read(&bytes).unwrap();
    let wire = timeline(&model);
    assert!(
        wire["model"]["sketch_constraints"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["definition"]["kind"] == "diameter"),
        "{:?}",
        report.losses()
    );
    assert!(wire["model"]["parameters"]
        .as_array()
        .unwrap()
        .iter()
        .any(|p| p["value"]["value"] == 6.0));
}

#[test]
fn holes_use_locations_and_retain_entry_forms() {
    for (style, form, extra) in [
        ("SIMPLE", "simple", json!([])),
        (
            "C_BORE",
            "counterbore",
            json!([{"parameterId":"cBoreDiameter","expression":"4 mm"},{"parameterId":"cBoreDepth","expression":"1 mm"}]),
        ),
        (
            "C_SINK",
            "countersink",
            json!([{"parameterId":"cSinkDiameter","expression":"4 mm"},{"parameterId":"cSinkAngle","expression":"90 deg"}]),
        ),
    ] {
        let bytes = changed(&fixture("hole"), |path, value| {
            if path.ends_with("features.json") {
                let params = value["features"][3]["parameters"].as_array_mut().unwrap();
                params[0]["parameterId"] = json!("locations");
                params
                    .iter_mut()
                    .find(|p| p["parameterId"] == "style")
                    .unwrap()["value"] = json!(style);
                params.extend(extra.as_array().unwrap().clone());
            }
        });
        let (model, report) = read(&bytes).unwrap();
        let wire = timeline(&model);
        assert_eq!(
            kinds(&model).last().unwrap(),
            "hole",
            "{:?}",
            report.losses()
        );
        assert_eq!(
            wire["model"]["features"][3]["definition"]["value"]["value"]["shape"]["construction"]
                ["value"]["kind"]["kind"],
            form
        );
    }
}

#[test]
fn a_versioned_hole_is_read_from_its_current_rows() {
    for (version, expected) in [(true, 1.5), (false, 1.0)] {
        let bytes = changed(&fixture("hole"), |path, value| {
            if path.ends_with("features.json") {
                let params = value["features"][3]["parameters"].as_array_mut().unwrap();
                params.retain(|p| {
                    !matches!(
                        p["parameterId"].as_str(),
                        Some("holeDiameter" | "isV2" | "holeDiameterV2" | "holeVersion")
                    )
                });
                params.extend([
                    json!({"parameterId":"isV2","value":version}),
                    json!({"parameterId":"holeDiameter","expression":"2 mm"}),
                    json!({"parameterId":"holeDiameterV2","expression":"3 mm"}),
                ]);
            }
        });
        let (model, report) = read(&bytes).unwrap();
        let wire = timeline(&model);
        assert_eq!(
            kinds(&model).last().unwrap(),
            "hole",
            "{:?}",
            report.losses()
        );
        let diameter = wire["model"]["features"][3]["definition"]["value"]["value"]["shape"]
            ["diameter"]
            .as_f64()
            .unwrap();
        assert!((diameter - 2.0 * expected).abs() < 1e-9, "{diameter}");
    }
}

#[test]
fn counterbored_countersunk_and_tapped_holes_keep_their_forms_threads_and_drill_points() {
    let (model, report) = read(&fixture("hole-forms")).unwrap();
    assert_eq!(
        kinds(&model),
        ["sketch", "extrude", "sketch", "hole", "hole", "hole"],
        "{:?}",
        report.losses()
    );
    let wire = timeline(&model);
    let hole = |i: usize| wire["model"]["features"][i]["definition"]["value"]["value"].clone();
    let counterbore = hole(3);
    assert_eq!(counterbore["profile"]["kind"], "sketch_entities");
    assert_eq!(
        counterbore["profile"]["value"]["entities"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        counterbore["shape"]["construction"]["value"]["kind"],
        json!({"kind": "counterbore", "diameter": 6.0, "depth": 2.0})
    );
    assert_eq!(counterbore["extent"]["kind"], "through_all");
    let countersink = hole(4)["shape"]["construction"]["value"]["kind"].clone();
    assert_eq!(countersink["kind"], "countersink");
    assert!((countersink["angle"].as_f64().unwrap() - std::f64::consts::FRAC_PI_2).abs() < 1e-12);
    let tapped = hole(5);
    assert_eq!(tapped["shape"]["diameter"], 3.3);
    assert_eq!(tapped["extent"], json!({"kind": "blind", "length": 6.0}));
    assert_eq!(tapped["bottom"]["kind"], "angled");
    assert_eq!(tapped["bottom"]["depth_to_tip"], false);
    assert!(
        (tapped["bottom"]["included_angle"].as_f64().unwrap() - 118f64.to_radians()).abs() < 1e-12
    );
    let thread = &tapped["shape"]["construction"]["value"]["specification"];
    assert_eq!(thread["kind"], "threaded");
    assert_eq!(thread["standard"], "ISO");
    assert_eq!(thread["designation"], "M4");
    assert_eq!(thread["major_diameter"], 4.0);
    assert!((thread["pitch"].as_f64().unwrap() - 0.7).abs() < 1e-12);
    assert_eq!(thread["depth"], json!({"kind": "blind", "depth": 5.0}));
}

#[test]
fn hole_standards_and_drill_points_outside_the_mapping_name_their_loss() {
    for (edit, reason) in [
        (
            json!({"parameterId": "standardTappedOrClearance", "value": {"standard": "ISO", "size": "M4", "type": "Pipe"}}),
            "hole standard type is not supported yet",
        ),
        (
            json!({"parameterId": "standardBlindInLast", "value": {"standard": "ISO"}}),
            "hole standard table is not supported yet",
        ),
        (
            json!({"parameterId": "tipAngle", "expression": "200 deg"}),
            "drill point angle is not supported yet",
        ),
    ] {
        let bytes = changed(&fixture("hole-forms"), |path, value| {
            if path.ends_with("features.json") {
                let params = value["features"][5]["parameters"].as_array_mut().unwrap();
                params.retain(|p| p["parameterId"] != edit["parameterId"]);
                params.push(edit.clone());
            }
        });
        let (model, report) = read(&bytes).unwrap();
        assert_eq!(kinds(&model).last().unwrap(), "native", "{reason}");
        assert!(
            report.losses().iter().any(|l| l.detail.contains(reason)),
            "{reason}: {:?}",
            report.losses()
        );
    }
    // A flat-bottomed blind hole states a 180 degree tip.
    let bytes = changed(&fixture("hole-forms"), |path, value| {
        if path.ends_with("features.json") {
            value["features"][5]["parameters"]
                .as_array_mut()
                .unwrap()
                .iter_mut()
                .find(|p| p["parameterId"] == "tipAngle")
                .unwrap()["expression"] = json!("180 deg");
        }
    });
    let (model, report) = read(&bytes).unwrap();
    assert_eq!(
        kinds(&model).last().unwrap(),
        "hole",
        "{:?}",
        report.losses()
    );
    assert_eq!(
        timeline(&model)["model"]["features"][5]["definition"]["value"]["value"]["bottom"]["kind"],
        "flat"
    );
}

#[test]
fn a_resolvable_default_tangent_fillet_maps_and_missing_tangents_name_the_loss() {
    for complete in [true, false] {
        let bytes = changed(&fixture("plate-fillet"), |path, value| {
            if path.ends_with("features.json") {
                value["features"][2]["parameters"]
                    .as_array_mut()
                    .unwrap()
                    .push(json!({"parameterId":"tangentPropagation","value":true}));
            }
            if path.ends_with("bodydetails/2.json") && complete {
                value["bodies"][0]["vertices"] =
                    json!([{"id":"bottom-vertex"},{"id":"top-vertex"}]);
                let edge = &mut value["bodies"][0]["edges"][0];
                edge["vertices"] = json!(["bottom-vertex", "top-vertex"]);
                edge["geometry"]["startVector"] = json!({"z":1.0});
                edge["geometry"]["endVector"] = json!({"z":1.0});
            }
        });
        let (model, report) = read(&bytes).unwrap();
        assert_eq!(
            kinds(&model).last().unwrap(),
            if complete { "fillet" } else { "native" },
            "{:?}",
            report.losses()
        );
        if complete {
            // The resolved chain is every edge the fillet blends: nothing propagates past it.
            assert_eq!(
                timeline(&model)["model"]["features"][2]["source_properties"],
                json!({"tangent_propagation": "resolved"})
            );
        } else {
            assert!(report.losses().iter().any(|l| {
                l.detail
                    .contains("tangent propagation needs complete input vertices")
            }));
        }
    }
}

#[test]
fn missing_step_does_not_bypass_body_history_validation() {
    let source = fixture("plate-fillet");
    let mut input = zip::ZipArchive::new(Cursor::new(source)).unwrap();
    let mut output = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for i in 0..input.len() {
        let mut entry = input.by_index(i).unwrap();
        if entry.name().unwrap().ends_with("export.step") {
            continue;
        }
        let mut data = Vec::new();
        entry.read_to_end(&mut data).unwrap();
        output
            .start_file(
                entry.name().unwrap().as_ref(),
                zip::write::SimpleFileOptions::default(),
            )
            .unwrap();
        output.write_all(&data).unwrap();
    }
    let bytes = output.finish().unwrap().into_inner();
    let (model, _) = read(&bytes).unwrap();
    assert_eq!(kinds(&model), ["sketch", "extrude", "fillet"]);
    assert!(model.source_step.is_none());
}

#[test]
fn ellipses_and_elliptical_arcs_keep_axes_units_bounds_and_endpoint_loci() {
    for clockwise in [false, true] {
        let bytes = changed(&fixture("plate-fillet"), |path, value| {
            if !path.ends_with("features.json") {
                return;
            }
            let entities = value["features"][0]["entities"].as_array_mut().unwrap();
            let ellipse = json!({"btType":"BTMSketchCurve-4", "entityId":"oval", "isConstruction":true,
                "geometry":{"btType":"BTCurveGeometryEllipse-1189", "xCenter":0.03,"yCenter":0.04,
                    "xDir":0.0,"yDir":1.0,"radius":0.006,"minorRadius":0.002,"clockwise":clockwise}});
            entities.push(ellipse.clone());
            let mut arc = ellipse;
            arc["entityId"] = json!("oval-arc");
            arc["btType"] = json!("BTMSketchCurveSegment-155");
            arc["startParam"] = json!(0.2);
            arc["endParam"] = json!(2.4);
            arc["startPointId"] = json!("oval-arc.start");
            arc["endPointId"] = json!("oval-arc.end");
            entities.push(arc);
            value["features"][0]["constraints"]
                .as_array_mut()
                .unwrap()
                .push(json!({
                "entityId":"oval-joint","constraintType":"COINCIDENT","parameters":[
                    {"parameterId":"localFirst","value":"oval-arc.start"},
                    {"parameterId":"localSecond","value":"line0.start"}]}));
        });
        let (model, report) = read(&bytes).unwrap();
        assert_eq!(
            kinds(&model),
            ["sketch", "extrude", "fillet"],
            "{:?}",
            report.losses()
        );
        let wire = timeline(&model);
        let entities = wire["model"]["sketch_entities"].as_array().unwrap();
        let ellipses: Vec<_> = entities
            .iter()
            .filter(|e| e["geometry"]["kind"] == "ellipse")
            .collect();
        assert_eq!(ellipses.len(), 2);
        let joint = wire["model"]["sketch_constraints"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["definition"]["kind"] == "coincident_loci")
            .unwrap();
        assert_eq!(
            joint["definition"]["loci"][0]["kind"],
            if clockwise { "end" } else { "start" }
        );
        let whole = &ellipses[0]["geometry"];
        assert_eq!(whole["center"], json!({"u":30.0,"v":40.0}));
        assert_eq!(whole["major_radius"], 6.0);
        assert_eq!(whole["minor_radius"], 2.0);
        assert_eq!(whole["major_angle"], std::f64::consts::FRAC_PI_2);
        assert!(whole.get("bounds").is_none());
        assert_eq!(
            ellipses[1]["geometry"]["bounds"],
            if clockwise {
                json!([-2.4, -0.2])
            } else {
                json!([0.2, 2.4])
            }
        );
    }
}

#[test]
fn thin_extrusions_name_unresolved_scope_and_sides_for_every_variant() {
    for midplane in [false, true] {
        for flip in [false, true] {
            for second in [0.0, 0.2] {
                let bytes = changed(&fixture("plate-fillet"), |path, value| {
                    if !path.ends_with("features.json") {
                        return;
                    }
                    let params = value["features"][1]["parameters"].as_array_mut().unwrap();
                    params[0]["value"] = json!("THIN");
                    params
                        .iter_mut()
                        .find(|p| p["parameterId"] == "entities")
                        .unwrap()["parameterId"] = json!("wallShape");
                    params.push(json!({"parameterId":"entities","queries":[]}));
                    params.extend([
                        json!({"parameterId":"midplane","value":midplane}),
                        json!({"parameterId":"flipWall","value":flip}),
                        json!({"parameterId":"thickness","expression":"0.3 mm"}),
                        json!({"parameterId":"thickness1","expression":"0.1 mm"}),
                        json!({"parameterId":"thickness2","expression":format!("{second} mm")}),
                    ]);
                });
                let (model, report) = read(&bytes).unwrap();
                assert_eq!(kinds(&model)[1], "native", "{:?}", report.losses());
                assert!(model.ir.design.features.is_empty());
                assert!(report
                    .losses()
                    .iter()
                    .any(|l| l.code.as_deref() == Some("onshape/extrude.thin-not-supported")));
            }
        }
    }
}

#[test]
fn chamfer_forms_keep_both_dimensions_and_direction() {
    for (form, expected) in [
        (
            "TWO_OFFSETS",
            json!({"kind":"two_distances","first":0.4,"second":0.8}),
        ),
        (
            "DISTANCE_ANGLE",
            json!({"kind":"distance_angle","distance":0.4,"angle":std::f64::consts::FRAC_PI_6}),
        ),
    ] {
        let bytes = changed(&fixture("plate-fillet"), |path, value| {
            if !path.ends_with("features.json") {
                return;
            }
            let feature = &mut value["features"][2];
            feature["featureType"] = json!("chamfer");
            feature["parameters"].as_array_mut().unwrap().extend([
                json!({"parameterId":"chamferType","value":form}),
                json!({"parameterId":"width","expression":"0.4 mm"}),
                json!({"parameterId":"width1","expression":"0.4 mm"}),
                json!({"parameterId":"width2","expression":"0.8 mm"}),
                json!({"parameterId":"angle","expression":"30 deg"}),
                json!({"parameterId":"oppositeDirection","value":true}),
            ]);
        });
        let (model, report) = read(&bytes).unwrap();
        assert_eq!(
            kinds(&model),
            ["sketch", "extrude", "chamfer"],
            "{:?}",
            report.losses()
        );
        let wire = timeline(&model);
        let chamfer = &wire["model"]["features"][2]["definition"]["value"]["value"];
        let mut actual = chamfer["groups"][0]["spec"].clone();
        let mut expected = expected;
        if form == "DISTANCE_ANGLE" {
            let angle = actual
                .as_object_mut()
                .unwrap()
                .remove("angle")
                .unwrap()
                .as_f64()
                .unwrap();
            let expected_angle = expected
                .as_object_mut()
                .unwrap()
                .remove("angle")
                .unwrap()
                .as_f64()
                .unwrap();
            assert!((angle - expected_angle).abs() <= f64::EPSILON);
        }
        assert_eq!(actual, expected);
        assert_eq!(chamfer["flip_direction"], true);
    }
}

#[test]
fn an_unused_ellipse_does_not_block_an_explicit_line_region() {
    let bytes = changed(&fixture("default-plane-regions"), |path, value| {
        if !path.ends_with("features.json") {
            return;
        }
        value["features"][0]["entities"]
            .as_array_mut()
            .unwrap()
            .push(json!({
            "btType":"BTMSketchCurve-4","entityId":"separate-oval","isConstruction":false,
            "geometry":{"btType":"BTCurveGeometryEllipse-1189","xCenter":0.04,"yCenter":0.04,
                "xDir":1.0,"yDir":0.0,"radius":0.003,"minorRadius":0.001}}));
    });
    let (model, report) = read(&bytes).unwrap();
    assert_eq!(
        kinds(&model),
        ["sketch", "extrude"],
        "{:?}",
        report.losses()
    );
    assert!(timeline(&model)["model"]["sketch_entities"]
        .as_array()
        .unwrap()
        .iter()
        .any(|e| e["geometry"]["kind"] == "ellipse" && e["construction"] == false));
}

#[test]
fn inch_variable_arithmetic_keeps_canonical_values_and_source_units() {
    let bytes = changed(&fixture("plate-fillet"), |path, value| {
        if !path.ends_with("features.json") {
            return;
        }
        let rows = value["features"].as_array_mut().unwrap();
        rows.truncate(2);
        for (at, name, expression) in [(0, "stock", "0.5 inch"), (1, "reach", "#stock + 1 cm")] {
            rows.insert(
                at,
                json!({"featureId":name,"featureType":"assignVariable","parameters":[
                {"parameterId":"name","value":name},{"parameterId":"variableType","value":"LENGTH"},
                {"parameterId":"lengthValue","expression":expression}]}),
            );
        }
    });
    let (model, report) = read(&bytes).unwrap();
    assert_eq!(
        kinds(&model),
        ["tree_node", "tree_node", "sketch", "extrude"],
        "{:?}",
        report.losses()
    );
    let wire = timeline(&model);
    let parameters = wire["model"]["parameters"].as_array().unwrap();
    let stock = parameters.iter().find(|p| p["name"] == "stock").unwrap();
    assert_eq!(stock["expression"], "0.5 in");
    assert_eq!(stock["value"]["value"], 12.7);
    assert_eq!(stock["properties"]["display_unit"], "in");
    let reach = parameters.iter().find(|p| p["name"] == "reach").unwrap();
    assert_eq!(reach["value"]["value"], 22.7);
    assert_eq!(reach["expression"], "(stock + 1 cm)");
    assert_eq!(reach["dependencies"], json!([stock["id"]]));
}

#[test]
fn elliptical_curves_with_unresolved_axes_or_bounds_leave_a_named_loss() {
    for bad in ["axis", "radius", "backward", "multi-turn"] {
        let bytes = changed(&fixture("plate-fillet"), |path, value| {
            if !path.ends_with("features.json") {
                return;
            }
            let mut curve = json!({"btType":"BTMSketchCurveSegment-155","entityId":"bad-oval",
                "startParam":0.0,"endParam":1.0,
                "geometry":{"btType":"BTCurveGeometryEllipse-1189","xDir":1.0,"radius":0.004,"minorRadius":0.002}});
            match bad {
                "axis" => curve["geometry"]["xDir"] = json!(0.0),
                "radius" => curve["geometry"]["minorRadius"] = json!(-0.002),
                "backward" => curve["endParam"] = json!(-1.0),
                _ => curve["endParam"] = json!(7.0),
            }
            value["features"][0]["entities"]
                .as_array_mut()
                .unwrap()
                .push(curve);
        });
        let (model, report) = read(&bytes).unwrap();
        assert_eq!(kinds(&model)[0], "native");
        assert!(report
            .losses()
            .iter()
            .any(|l| l.code.as_deref() == Some("onshape/history.not-supported")));
        assert!(timeline(&model)["model"]["sketch_entities"]
            .as_array()
            .unwrap()
            .is_empty());
        assert!(model.source_step.is_some());
    }
}

#[path = "../fixtures/onshape_regions.rs"]
mod region_fixture;

#[test]
fn an_open_divider_cannot_expand_the_selected_frame_face() {
    for divider in [false, true] {
        let bytes = changed(&fixture("default-plane-regions"), |path, value| {
            if path.ends_with("features.json") {
                region_fixture::frame(value, divider);
            }
        });
        let (model, report) = read(&bytes).unwrap();
        assert_eq!(
            kinds(&model),
            if divider {
                vec!["sketch", "native"]
            } else {
                vec!["sketch", "extrude"]
            }
        );
        assert_eq!(
            report.losses().iter().any(|l| l.code.as_deref()
                == Some("onshape/history.not-supported")
                && l.detail.contains("open divider")),
            divider,
            "{:?}",
            report.losses()
        );
    }
}

#[test]
fn repeated_exterior_consumers_exhaust_the_bundle_budget_early() {
    let bytes = changed(&fixture("default-plane-regions"), |path, value| {
        if !path.ends_with("features.json") {
            return;
        }
        region_fixture::frame(value, false);
        let entities = value["features"][0]["entities"].as_array_mut().unwrap();
        for i in 0..128 {
            entities.push(json!({"btType":"BTMSketchCurve-4","entityId":format!("small-hole-{i}"),"geometry":{
                "btType":"BTCurveGeometryCircle-115","radius":0.00005,
                "xCenter":0.011 + f64::from(i % 16)*0.0004,"yCenter":0.001 + f64::from(i / 16)*0.0004,"xDir":1.0}}));
        }
        let template = value["features"][1].clone();
        let features = value["features"].as_array_mut().unwrap();
        for i in 0..128 {
            let mut feature = template.clone();
            feature["featureId"] = json!(format!("repeat-{i}"));
            if i == 127 {
                feature["parameters"][0]["value"] = json!("THIN");
            }
            features.push(feature);
        }
    });
    let started = std::time::Instant::now();
    let (model, report) = read(&bytes).unwrap();
    let elapsed = started.elapsed();
    let kinds = kinds(&model);
    assert_eq!(kinds[1], "extrude");
    let first_loss = kinds.iter().position(|k| k == "native").unwrap();
    assert!(
        first_loss < 100,
        "refuse well before expanding every consumer: {first_loss}"
    );
    assert!(kinds[first_loss..].iter().all(|k| k == "native"));
    let wire = timeline(&model);
    let boundary_bytes: usize = wire["model"]["features"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|f| f.pointer("/definition/value/value/profile/value/value/regions"))
        .map(|regions| serde_json::to_vec(regions).unwrap().len())
        .sum();
    eprintln!(
        "Cumulative recovery: refused at consumer {first_loss} of 129 (128 extra holes); emitted {boundary_bytes} region JSON bytes; reader {elapsed:?}"
    );
    assert!(
        report
            .losses()
            .iter()
            .any(|l| l.detail.contains("budget is exhausted")),
        "{:?}",
        report.losses()
    );
    assert!(report
        .losses()
        .iter()
        .filter(|l| l.detail.contains("budget is exhausted"))
        .all(|l| l.code.as_deref() == Some("onshape/history.not-supported")));
}

fn isolated_arcs(response: &mut Value) {
    region_fixture::frame(response, false);
    let entities = response["features"][0]["entities"].as_array_mut().unwrap();
    for (name, radius, from, to) in [
        ("free-main", 0.003, 0.0, 1.5 * std::f64::consts::PI),
        (
            "free-gap",
            0.003,
            5.0 * std::f64::consts::PI / 3.0,
            11.0 * std::f64::consts::PI / 6.0,
        ),
        (
            "free-inner",
            0.001,
            std::f64::consts::PI / 4.0,
            3.0 * std::f64::consts::PI / 4.0,
        ),
    ] {
        entities.push(json!({"btType":"BTMSketchCurveSegment-155","entityId":name,
            "startParam":from,"endParam":to,"geometry":{"btType":"BTCurveGeometryCircle-115",
            "xCenter":0.014,"yCenter":0.010,"radius":radius,"xDir":1.0}}));
    }
}

#[test]
fn isolated_arcs_do_not_partition_a_face_but_an_attached_arc_does() {
    for attached in [false, true] {
        let bytes = changed(&fixture("default-plane-regions"), |path, value| {
            if path.ends_with("features.json") {
                if attached {
                    region_fixture::arc_divider(value);
                } else {
                    isolated_arcs(value);
                }
            }
        });
        let (model, report) = read(&bytes).unwrap();
        assert_eq!(
            kinds(&model),
            if attached {
                vec!["sketch", "native"]
            } else {
                vec!["sketch", "extrude"]
            },
            "{:?}",
            report.losses()
        );
        if attached {
            assert!(report
                .losses()
                .iter()
                .any(|l| l.detail.contains("open divider")));
        } else {
            let wire = timeline(&model);
            let region = &wire["model"]["features"][1]["definition"]["value"]["value"]["profile"]
                ["value"]["value"]["regions"][0];
            assert_eq!(region["outer_boundary"].as_array().unwrap().len(), 4);
            assert_eq!(region["hole_boundaries"].as_array().unwrap().len(), 1);
            let free: Vec<_> = wire["model"]["sketch_entities"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|e| e["id"].as_str().unwrap().contains("/free-"))
                .collect();
            assert_eq!(free.len(), 3);
            assert!(free.iter().all(|e| e["construction"] == false));
        }
    }
}

#[test]
fn overlapping_dividers_are_not_lost_as_a_zero_area_ring() {
    let bytes = changed(&fixture("default-plane-regions"), |path, value| {
        if path.ends_with("features.json") {
            region_fixture::coincident_dividers(value);
        }
    });
    let (model, report) = read(&bytes).unwrap();
    assert_eq!(kinds(&model), vec!["sketch", "native"]);
    assert!(report
        .losses()
        .iter()
        .any(|l| l.detail.contains("open divider")));
}

#[test]
fn next_face_boundary_samples_cannot_prove_coverage_across_an_interior_hole() {
    let bytes = changed(&up_to_next("REMOVE", None), |path, value| {
        if !path.ends_with("bodydetails/2.json") {
            return;
        }
        // A small square hole inside the top face misses every outer-profile ray.
        let corners = [
            [0.009, 0.004, 0.002],
            [0.011, 0.004, 0.002],
            [0.011, 0.006, 0.002],
            [0.009, 0.006, 0.002],
        ];
        let point = |p: [f64; 3]| json!({"x":p[0],"y":p[1],"z":p[2]});
        let mut coedges = Vec::new();
        for i in 0..4 {
            let start = corners[i];
            let end = corners[(i + 1) % 4];
            let name = format!("interior-edge-{i}");
            value["bodies"][0]["edges"].as_array_mut().unwrap().push(json!({
                "id":name,"curve":{"type":"LINE","origin":point(start),"direction":point([end[0]-start[0],end[1]-start[1],0.0])},
                "geometry":{"startPoint":point(start),"endPoint":point(end),"midPoint":point([(start[0]+end[0])/2.0,(start[1]+end[1])/2.0,0.002])}}));
            coedges.push(json!({"edgeId":name,"orientation":false}));
        }
        value["bodies"][0]["faces"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|f| f["id"] == "high2")
            .unwrap()["loops"]
            .as_array_mut()
            .unwrap()
            .push(json!({"isOuter":false,"coedges":coedges}));
    });
    let (model, report) = read(&bytes).unwrap();
    assert_eq!(kinds(&model), ["sketch", "extrude", "native"]);
    assert!(report
        .losses()
        .iter()
        .any(|l| l.detail.contains("exact coverage and first intersection")));
    assert!(model.source_step.is_some());
}

#[test]
fn up_to_next_missing_or_contradictory_target_geometry_has_a_named_loss() {
    for datum in [
        "missing-normal",
        "missing-boundary",
        "contradictory-line",
        "open-boundary",
    ] {
        let bytes = changed(&up_to_next("REMOVE", None), |path, response| {
            if !path.ends_with("bodydetails/2.json") {
                return;
            }
            match datum {
                "missing-normal" => {
                    response["bodies"][0]["faces"][5]["surface"]
                        .as_object_mut()
                        .unwrap()
                        .remove("normal");
                }
                "missing-boundary" => {
                    response["bodies"][0]["faces"][5]["loops"] = json!([]);
                }
                "contradictory-line" => {
                    response["bodies"][0]["edges"][0]["curve"]["direction"] =
                        json!({"x":0.0,"y":1.0,"z":0.0});
                }
                _ => {
                    assert_eq!(datum, "open-boundary");
                    response["bodies"][0]["faces"][5]["loops"][0]["coedges"]
                        .as_array_mut()
                        .unwrap()
                        .pop();
                }
            }
        });
        let (model, report) = read(&bytes).unwrap();
        assert_eq!(kinds(&model), ["sketch", "extrude", "native"], "{datum}");
        assert!(
            report.losses().iter().any(|l| l.code.as_deref()
                == Some("onshape/history.not-supported")
                && l.detail.contains("exact coverage and first intersection")),
            "{datum}"
        );
    }
}

#[test]
fn derived_studio_keeps_neutral_reference_and_generated_boolean_operands() {
    let (model, report) = read(&fixture("derived")).unwrap();
    assert_eq!(
        kinds(&model),
        ["sketch", "extrude", "stored_geometry", "combine"],
        "{:?}",
        report.losses()
    );
    let wire = timeline(&model);
    let reference: Value = serde_json::from_str(
        wire["model"]["features"][2]["source_properties"]["design_reference"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(reference["bodies"][0]["name"], "Tool");
    assert_eq!(
        reference["ir"]["model"]["features"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert!(reference["step"]
        .as_str()
        .unwrap()
        .starts_with("ISO-10303-21;"));
    assert_eq!(
        wire["model"]["feature_result_topologies"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    let operands = &wire["model"]["features"][3]["definition"]["value"]["value"]["operands"];
    assert_eq!(operands["target"]["kind"], "generated");
    assert_eq!(operands["tools"]["kind"], "generated");
    let dependencies = wire["model"]["features"][3]["dependencies"]
        .as_array()
        .unwrap();
    assert!(dependencies.contains(&wire["model"]["features"][1]["id"]));
    assert!(dependencies.contains(&wire["model"]["features"][2]["id"]));
    assert_eq!(
        model.ir.geometry.bodies.len(),
        1,
        "intermediate bodies must not enter final geometry"
    );
    assert!(
        !report
            .losses()
            .iter()
            .any(|loss| loss.code.as_deref() == Some("onshape/history.not-supported")),
        "{:?}",
        report.losses()
    );
}

#[test]
fn derived_resolved_parts_can_select_the_entire_referenced_studio() {
    let bytes = changed(&fixture("derived"), |path, value| {
        if path == "partstudios/studio/features.json" {
            value["features"][2]["parameters"]
                .as_array_mut()
                .unwrap()
                .push(json!({"parameterId":"parts", "queries":[{"deterministicIds":["tool"]}]}));
        }
    });
    let (model, report) = read(&bytes).unwrap();
    assert_eq!(
        kinds(&model),
        ["sketch", "extrude", "stored_geometry", "combine"],
        "{:?}",
        report.losses()
    );
}

#[test]
fn derived_reference_mismatches_and_unresolved_boolean_bodies_stop_history() {
    for failure in [
        "missing",
        "version",
        "microversion",
        "source-final-parts",
        "configuration",
        "placement",
        "subset",
        "source-query",
        "tools",
        "duplicate",
        "body-name",
        "replaced-body",
        "custom",
        "boolean-option",
        "changed-producer",
        "boolean-query-namespace",
        "unknown-source-body",
    ] {
        let bytes = changed(&fixture("derived"), |path, value| {
            if path == "partstudios/studio/features.json" {
                match failure {
                    "custom" => value["features"][2]["namespace"] = json!("custom"),
                    "boolean-query-namespace" => {
                        value["features"][3]["parameters"][2]["queries"][0]["namespace"] =
                            json!("custom")
                    }
                    "boolean-option" => value["features"][3]["parameters"]
                        .as_array_mut()
                        .unwrap()
                        .push(json!({"parameterId":"offset","value":true})),
                    "missing" => {
                        value["features"][2]["parameters"][0]["elementId"] =
                            json!("555555555555555555555555")
                    }
                    "version" => {
                        value["features"][2]["parameters"][0]["versionId"] =
                            json!("666666666666666666666666")
                    }
                    "configuration" => {
                        value["features"][2]["parameters"][0]["configuration"] = json!("size=large")
                    }
                    "placement" => value["features"][2]["parameters"]
                        .as_array_mut()
                        .unwrap()
                        .push(json!({"parameterId":"mateConnector","value":true})),
                    "subset" => {
                        value["features"][2]["parameters"][0]["queries"] =
                            json!([{"deterministicIds":["another-source-part"]}])
                    }
                    "source-query" => {
                        value["features"][2]["parameters"][0]["queries"] = json!([{"deterministicIds":["tool"],"queryString":"opaque source selection"}])
                    }
                    "tools" => {
                        value["features"][3]["parameters"][2]["queries"][0]["deterministicIds"] =
                            json!(["absent"])
                    }
                    "duplicate" => {
                        value["features"][3]["parameters"][2]["queries"][0]["deterministicIds"] =
                            json!(["inserted", "inserted"])
                    }
                    _ => {}
                }
            }
            if path == "partstudios/studio/bodydetails/3.json" {
                if failure == "changed-producer" {
                    value["bodies"][0]["properties"]["changed"] = json!(true);
                }
                if failure == "body-name" {
                    value["bodies"][1]["properties"]["name"] = json!("Unmatched");
                }
                if failure == "replaced-body" {
                    value["bodies"].as_array_mut().unwrap().remove(0);
                }
            }
            if failure == "unknown-source-body"
                && path.starts_with("references/")
                && path.ends_with("bodydetails/2.json")
            {
                value["bodies"]
                    .as_array_mut()
                    .unwrap()
                    .push(json!({"id":"unknown"}));
            }
            if failure == "microversion"
                && path.starts_with("references/")
                && path.ends_with("features.json")
            {
                value["sourceMicroversion"] = json!("other");
            }
            if failure == "source-final-parts"
                && path.starts_with("references/")
                && path.ends_with("bodydetails/index.json")
            {
                *value = json!([0, 1]);
            }
        });
        let (model, report) = read(&bytes).unwrap();
        if matches!(
            failure,
            "microversion" | "source-final-parts" | "unknown-source-body"
        ) {
            // The reference's records are refused or skipped, so the derived studio keeps its
            // geometry as stored bodies with a combine instead of a native feature.
            assert!(
                kinds(&model).contains(&"stored_geometry".into()),
                "{failure}: {:?}",
                kinds(&model)
            );
            if failure == "microversion" {
                assert!(
                    report.losses().iter().any(|loss| loss.code.as_deref()
                        == Some("onshape/member.not-supported")
                        && loss.detail.contains("sourceMicroversion")),
                    "{failure}: {:?}",
                    report.losses()
                );
            }
            assert!(model.source_step.is_some());
            continue;
        }
        assert!(kinds(&model).contains(&"native".into()), "{failure}");
        assert!(
            report
                .losses()
                .iter()
                .any(|loss| loss.code.as_deref() == Some("onshape/history.not-supported")),
            "{failure}: {:?}",
            report.losses()
        );
        assert!(model.source_step.is_some());
    }
}

#[test]
fn derived_booleans_keep_operation_and_tools_choice_without_guessing_body_order() {
    for (source, op, keep) in [
        ("UNION", "join", false),
        ("INTERSECTION", "intersect", true),
        ("SUBTRACTION", "cut", true),
    ] {
        let bytes = changed(&fixture("derived"), |path, value| {
            if path == "partstudios/studio/features.json" {
                value["features"][3]["parameters"][0]["value"] = json!(source);
                value["features"][3]["parameters"]
                    .as_array_mut()
                    .unwrap()
                    .iter_mut()
                    .find(|p| p["parameterId"] == "keepTools")
                    .unwrap()["value"] = json!(keep);
            }
        });
        let (model, report) = read(&bytes).unwrap();
        let wire = timeline(&model);
        let operation = &wire["model"]["features"][3]["definition"]["value"]["value"];
        assert_eq!(operation["op"], op, "{:?}", report.losses());
        assert_eq!(operation["keep_tools"], keep);
    }
}

#[test]
fn derived_studios_validate_their_own_pin_and_continue_after_a_bad_reference_record() {
    for bad_record in [false, true] {
        let bytes = changed(&fixture("derived"), |path, value| {
            if !path.starts_with("references/") {
                return;
            }
            if path.ends_with("manifest.json") {
                value["document"]["microversion"] = json!("referenced-microversion");
            }
            for key in ["sourceMicroversion", "microversionId"] {
                if value.get(key).is_some() {
                    value[key] = json!("referenced-microversion");
                }
            }
            if bad_record && path.ends_with("features.json") {
                value["features"][1]
                    .as_object_mut()
                    .unwrap()
                    .remove("featureId");
            }
        });
        let (model, report) = read(&bytes).unwrap();
        assert_eq!(
            kinds(&model),
            ["sketch", "extrude", "stored_geometry", "combine"],
            "{:?}",
            report.losses()
        );
        let wire = timeline(&model);
        let captured: Value = serde_json::from_str(
            wire["model"]["features"][2]["source_properties"]["design_reference"]
                .as_str()
                .unwrap(),
        )
        .unwrap();
        assert_eq!(
            captured["ir"]["model"]["features"]
                .as_array()
                .unwrap()
                .len(),
            if bad_record { 1 } else { 2 }
        );
        assert_eq!(
            report
                .losses()
                .iter()
                .any(|loss| loss.code.as_deref() == Some("onshape/history.not-supported")),
            bad_record,
            "{:?}",
            report.losses()
        );
    }
}

#[test]
fn derived_boolean_requires_a_stored_keep_tools_choice_and_keeps_later_records() {
    for choice in [Value::Null, json!("false")] {
        let bytes = changed(&fixture("derived"), |path, value| {
            if path == "partstudios/studio/features.json" {
                let parameters = value["features"][3]["parameters"].as_array_mut().unwrap();
                if choice.is_null() {
                    parameters.retain(|p| p["parameterId"] != "keepTools");
                } else {
                    parameters
                        .iter_mut()
                        .find(|p| p["parameterId"] == "keepTools")
                        .unwrap()["value"] = choice.clone();
                }
                let mut later = value["features"][0].clone();
                later["featureId"] = json!("later-sketch");
                value["features"].as_array_mut().unwrap().push(later);
            }
        });
        let (model, report) = read(&bytes).unwrap();
        assert_eq!(
            kinds(&model),
            ["sketch", "extrude", "stored_geometry", "native", "sketch"],
            "{:?}",
            report.losses()
        );
        assert!(
            report.losses().iter().any(|loss| loss.code.as_deref()
                == Some("onshape/history.not-supported")
                && (loss.detail.contains("keepTools") || loss.detail.contains("keep-tools"))),
            "{:?}",
            report.losses()
        );
        assert!(model.source_step.is_some());
    }
}

#[test]
fn refused_host_creator_cannot_prove_a_derived_boolean_operand() {
    let bytes = changed(&fixture("derived"), |path, value| {
        if path == "partstudios/studio/features.json" {
            value["features"][1]["parameters"]
                .as_array_mut()
                .unwrap()
                .retain(|p| p["parameterId"] != "depth");
        }
    });
    let (model, report) = read(&bytes).unwrap();
    assert_eq!(
        kinds(&model),
        ["sketch", "native", "stored_geometry", "native"],
        "{:?}",
        report.losses()
    );
    assert!(model.source_step.is_some());
}

#[test]
fn derived_bundle_admits_the_selected_root_when_it_is_not_the_first_element() {
    let bytes = changed(&fixture("derived"), |path, value| {
        if path == "manifest.json" {
            value["elements"]
                .as_array_mut()
                .unwrap()
                .insert(0, json!({"id":"unrelated","type":"PARTSTUDIO"}));
        }
    });
    let (model, report) = read(&bytes).unwrap();
    assert_eq!(
        kinds(&model),
        ["sketch", "extrude", "stored_geometry", "combine"],
        "{:?}",
        report.losses()
    );
}

#[test]
fn derived_boolean_dependencies_follow_stored_operand_order() {
    let bytes = changed(&fixture("derived"), |path, value| {
        if path == "partstudios/studio/features.json" {
            value["features"][3]["parameters"]
                .as_array_mut()
                .unwrap()
                .swap(1, 2);
        }
    });
    let (model, report) = read(&bytes).unwrap();
    assert_eq!(
        kinds(&model),
        ["sketch", "extrude", "stored_geometry", "combine"],
        "{:?}",
        report.losses()
    );
    let wire = timeline(&model);
    let features = wire["model"]["features"].as_array().unwrap();
    assert_eq!(
        features[3]["dependencies"],
        json!([features[2]["id"], features[1]["id"]])
    );
}

/// Build an assembly entirely from the public synthetic Part Studio fixture.
/// Each studio deliberately uses the same STEP bytes and history IDs: file scopes,
/// rather than global body names, must distinguish them.
fn assembly_bundle(missing: bool) -> Vec<u8> {
    let source = fixture("plate-fillet");
    let mut archive = zip::ZipArchive::new(Cursor::new(&source)).unwrap();
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let mut put = |name: &str, data: &[u8]| {
        zip.start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(data).unwrap();
    };
    let (single, _) = read(&source).unwrap();
    let body_name = single.ir.geometry.bodies[0].name.clone().unwrap();
    let mut manifest = Value::Null;
    for i in 0..archive.len() {
        let mut member = archive.by_index(i).unwrap();
        let name = member.name().unwrap().into_owned();
        let mut bytes = Vec::new();
        member.read_to_end(&mut bytes).unwrap();
        if name == "manifest.json" {
            manifest = serde_json::from_slice(&bytes).unwrap();
        } else if let Some(tail) = name.strip_prefix("partstudios/studio/") {
            for eid in ["first", "second"] {
                put(&format!("partstudios/{eid}/{tail}"), &bytes);
            }
        }
    }
    manifest["root_element"] = json!("assembly");
    manifest["elements"] = json!([
        {"id":"first", "type":"PARTSTUDIO"},
        {"id":"second", "type":"PARTSTUDIO"},
        {"id":"assembly", "type":"ASSEMBLY"}
    ]);
    put("manifest.json", &serde_json::to_vec(&manifest).unwrap());
    let instance = |id: &str, eid: &str| json!({"id":id, "type":"Part", "elementId":eid, "partId":"part", "name":id});
    let mut instances = vec![
        instance("one", "first"),
        instance("two", "first"),
        instance("three", "second"),
    ];
    let mut occurrences = vec![
        json!({"path":["one"],"transform":[1,0,0,0,0,1,0,0,0,0,1,0,0,0,0,1]}),
        json!({"path":["two"],"transform":[0,-1,0,0.04,1,0,0,0.02,0,0,1,0.003,0,0,0,1]}),
        json!({"path":["three"],"transform":[1,0,0,-0.01,0,1,0,0,0,0,1,0,0,0,0,1]}),
    ];
    if missing {
        instances.push(instance("absent", "not-captured"));
        occurrences.push(json!({"path":["absent"],"transform":[1,0,0,0,0,1,0,0,0,0,1,0,0,0,0,1]}));
    }
    let definition = json!({
        "rootAssembly":{"elementId":"assembly", "instances":instances, "occurrences":occurrences},
        "subAssemblies":[],
        "parts":[{"elementId":"first","partId":"part","name":body_name},
            {"elementId":"second","partId":"part","name":body_name}]
    });
    put(
        "assemblies/assembly/definition.json",
        &serde_json::to_vec(&definition).unwrap(),
    );
    zip.finish().unwrap().into_inner()
}

#[test]
fn assembly_instances_keep_studio_history_and_saved_transforms() {
    let (single, _) = read(&fixture("plate-fillet")).unwrap();
    let (model, report) = read(&assembly_bundle(false)).unwrap();
    let assembly = model.assembly.as_ref().unwrap();
    assert_eq!(assembly.parts.len(), 2, "{:?}", report.losses());
    assert_eq!(assembly.placements.len(), 3, "{:?}", report.losses());
    assert_eq!(assembly.placements[0].part, assembly.placements[1].part);
    assert_ne!(assembly.placements[0].part, assembly.placements[2].part);
    assert_eq!(
        assembly.placements[1].transform,
        [[0., -1., 0., 40.], [1., 0., 0., 20.], [0., 0., 1., 3.]]
    );
    assert_eq!(assembly.placements[2].transform[0][3], -10.);
    assert!(assembly.joints.is_empty());
    assert!(model.ir.geometry.bodies.is_empty());
    for part in &assembly.parts {
        assert_eq!(part.ir.geometry, single.ir.geometry);
        assert_eq!(kinds(part), kinds(&single));
        assert_eq!(arena(part, "features"), arena(&single, "features"));
        assert_eq!(part.source_step, single.source_step);
    }
}

/// The public route nests an assembly as cadmpeg places it and reads each Part Studio as that
/// studio alone; its instances stand where the legacy reader puts them.
#[test]
fn assembly_read_through_the_public_route_keeps_an_empty_holder_and_every_instance() {
    let public = |bytes: &[u8]| {
        let mut report = Report::default();
        let model = read_bytes(
            Format::OnshapeBundle,
            Path::new("test.onshape-bundle"),
            bytes,
            &mut report,
        )
        .unwrap();
        (model, report)
    };
    let (single, _) = public(&fixture("plate-fillet"));
    let bytes = assembly_bundle(false);
    let (direct, _) = read(&bytes).unwrap();
    let (model, report) = public(&bytes);
    assert!(model.ir.geometry.bodies.is_empty());
    assert!(model.ir.design.features.is_empty());
    assert!(model.ir.design.sketches.is_empty());
    assert!(model.ir.design.parameters.is_empty());
    let assembly = model.assembly.as_ref().unwrap();
    let expected = direct.assembly.as_ref().unwrap();
    assert_eq!(assembly.placements.len(), 3, "{:?}", report.losses());
    for (placement, expected) in assembly.placements.iter().zip(&expected.placements) {
        assert_eq!(placement.transform, expected.transform);
        assert_eq!(placement.name, expected.name);
    }
    assert!(assembly.left_out.is_empty());
    assert_eq!(assembly.parts.len(), 2);
    for part in assembly.parts.iter() {
        assert_eq!(part.ir.geometry, single.ir.geometry);
        assert_eq!(kinds(part), kinds(&single));
        assert_eq!(arena(part, "features"), arena(&single, "features"));
    }
}

#[test]
fn assembly_missing_studio_keeps_the_other_instances_and_reports_loss() {
    let (model, report) = read(&assembly_bundle(true)).unwrap();
    let assembly = model.assembly.as_ref().unwrap();
    assert_eq!(assembly.placements.len(), 3, "{:?}", report.losses());
    assert_eq!(assembly.left_out.len(), 1);
    assert!(
        report
            .losses()
            .iter()
            .any(|loss| loss.code.as_deref() == Some("onshape/assembly.reference-unresolved")),
        "{:?}",
        report.losses()
    );
}

#[test]
fn an_assembly_whose_parts_are_all_missing_stays_an_assembly_and_names_them() {
    let bytes = changed(&assembly_bundle(false), |path, value| {
        if path == "assemblies/assembly/definition.json" {
            for instance in value["rootAssembly"]["instances"].as_array_mut().unwrap() {
                instance["documentId"] = json!("not-captured-document");
            }
        }
    });
    let (model, report) = read(&bytes).unwrap();
    let assembly = model.assembly.as_ref().unwrap();
    assert!(assembly.placements.is_empty(), "{:?}", report.losses());
    assert_eq!(assembly.left_out.len(), 3);
    assert!(assembly.left_out.iter().all(|part| part
        .reason
        .contains("No body in this bundle could be matched to the part")));
}

#[test]
fn assembly_unavailable_external_document_keeps_captured_instances() {
    let bytes = changed(&assembly_bundle(false), |path, value| {
        if path == "assemblies/assembly/definition.json" {
            value["rootAssembly"]["instances"][0]["documentId"] = json!("not-captured-document");
        }
    });
    let (model, report) = read(&bytes).unwrap();
    let assembly = model.assembly.as_ref().unwrap();
    assert_eq!(assembly.placements.len(), 2, "{:?}", report.losses());
    assert_eq!(assembly.left_out.len(), 1);
    assert!(report
        .losses()
        .iter()
        .any(|loss| loss.code.as_deref() == Some("onshape/assembly.reference-unresolved")));
}

#[test]
fn assembly_subassembly_placements_keep_saved_world_positions() {
    let bytes = changed(&assembly_bundle(false), |path, value| {
        if path != "assemblies/assembly/definition.json" {
            return;
        }
        let instances = value["rootAssembly"]["instances"]
            .as_array()
            .unwrap()
            .clone();
        value["subAssemblies"] =
            json!([{"elementId":"inner", "instances":[instances[0], instances[1]]}]);
        value["rootAssembly"]["instances"] = json!([
            {"id":"sub", "type":"Assembly", "elementId":"inner"}, instances[2]
        ]);
        let occurrences = value["rootAssembly"]["occurrences"].as_array_mut().unwrap();
        occurrences[0]["path"] = json!(["sub", "one"]);
        occurrences[1]["path"] = json!(["sub", "two"]);
        occurrences.push(json!({"path":["sub"], "transform":[0,-1,0,0.1,1,0,0,0,0,0,1,0,0,0,0,1]}));
    });
    let (model, report) = read(&bytes).unwrap();
    let assembly = model.assembly.as_ref().unwrap();
    assert_eq!(assembly.placements.len(), 3, "{:?}", report.losses());
    assert_eq!(
        assembly.placements[0].transform,
        dutchman_core::placement::IDENTITY
    );
    let rotated = assembly.placements[1].transform;
    assert_eq!(
        [rotated[0][0], rotated[0][1], rotated[1][0], rotated[1][1]],
        [0., -1., 1., 0.]
    );
    for (actual, expected) in [rotated[0][3], rotated[1][3], rotated[2][3]]
        .into_iter()
        .zip([40., 20., 3.])
    {
        assert!((actual - expected).abs() < 1e-9);
    }
}

#[test]
fn assembly_mates_become_joints_at_the_saved_positions() {
    // `two` is turned a quarter turn at (40, 20, 3) mm; `three` is at x = -10 mm. Both connect to
    // `one`, at the origin: the hinge at `two`'s origin, the slide 5 mm above `three`'s.
    let cs = |origin: [f64; 3]| json!({"origin": origin, "xAxis": [1., 0., 0.], "yAxis": [0., 1., 0.], "zAxis": [0., 0., 1.]});
    let mate = |id: &str, kind: &str, a: [f64; 3], other: &str, b: [f64; 3]| {
        json!({"id": id, "featureType": "mate", "suppressed": false, "featureData": {
            "mateType": kind, "matedEntities": [
                {"matedOccurrence": ["one"], "matedCS": cs(a)},
                {"matedOccurrence": [other], "matedCS": cs(b)}]}})
    };
    let bytes = changed(&assembly_bundle(false), |path, value| {
        if path != "assemblies/assembly/definition.json" {
            return;
        }
        value["rootAssembly"]["occurrences"][0]["fixed"] = json!(true);
        value["rootAssembly"]["features"] = json!([
            mate(
                "hinge",
                "REVOLUTE",
                [0.04, 0.02, 0.003],
                "two",
                [0., 0., 0.]
            ),
            mate("slide", "SLIDER", [-0.01, 0., 0.], "three", [0., 0., 0.005]),
            mate("round", "BALL", [-0.01, 0., 0.], "three", [0., 0., 0.]),
        ]);
    });
    let (model, report) = read(&bytes).unwrap();
    let assembly = model.assembly.as_ref().unwrap();
    let near = |value: f64, expected: f64| (value - expected).abs() < 1e-9;
    let [hinge, slide, ground] = assembly.joints.as_slice() else {
        panic!("{:?} {:?}", assembly.joints, report.losses());
    };
    assert_eq!((hinge.a.clone(), hinge.b.clone()), (vec![0], vec![1]));
    assert!(matches!(hinge.motion,
        dutchman_core::Motion::Revolute { angle, limits: None }
            if near(angle, std::f64::consts::FRAC_PI_2)));
    assert_eq!((slide.a.clone(), slide.b.clone()), (vec![0], vec![2]));
    assert!(matches!(slide.motion,
        dutchman_core::Motion::Slider { distance, limits: None } if near(distance, 5.0)));
    assert!(ground.a.is_empty());
    assert_eq!(ground.b, [0]);
    // Joints are numbered in the order of their mate ids: hinge, round, slide.
    assert_eq!(
        assembly.joint_notes[0].text,
        "joint 2: ball joints are not converted yet; its parts stay at their saved positions"
    );
    assert!(report.losses().iter().any(|loss| loss.code.as_deref()
        == Some("onshape/assembly.mates-not-supported")
        && loss.detail.starts_with("1 of 3 ")));
}

/// Mutate only archive members of the owner-authored synthetic fixtures.
fn incomplete_bundle(bytes: &[u8], missing_reference: bool) -> Vec<u8> {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut output = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for i in 0..archive.len() {
        let mut member = archive.by_index(i).unwrap();
        let name = member.name().unwrap().into_owned();
        if missing_reference && name.starts_with("references/") {
            continue;
        }
        let mut data = Vec::new();
        member.read_to_end(&mut data).unwrap();
        if !missing_reference && name == "partstudios/studio/features.json" {
            data.truncate(data.len() / 2);
        }
        output
            .start_file(name.as_str(), zip::write::SimpleFileOptions::default())
            .unwrap();
        output.write_all(&data).unwrap();
    }
    output.finish().unwrap().into_inner()
}

#[test]
fn incomplete_bundles_name_missing_data_and_keep_present_parts() {
    for (fixture_name, missing_reference, missing) in [
        ("derived", true, "derived Part Studio is missing"),
        ("plate-fillet", false, "partstudios/studio/features.json"),
    ] {
        let original = fixture(fixture_name);
        let (complete, _) = read(&original).unwrap();
        let bytes = incomplete_bundle(&original, missing_reference);
        let (partial, report) = read(&bytes).unwrap();
        assert!(!partial.ir.geometry.bodies.is_empty());
        assert_eq!(partial.ir.geometry, complete.ir.geometry);
        assert_eq!(partial.source_step, complete.source_step);
        let diagnostics = format!("{:?}", report.losses());
        assert!(diagnostics.contains(missing), "{diagnostics}");
        assert!(
            diagnostics.contains("download the bundle again with CAD Lifeboat"),
            "{diagnostics}"
        );
    }
}

// Synthetic REST mutations only; the plate fixture is generated in-tree.
#[test]
fn blind_start_offsets_follow_the_sketch_normal_in_all_four_directions() {
    // Sketch at z=0, depth=5 mm, offset=2 mm. CADIR origin follows
    // travel (cadmpeg Onshape codec); model origin follows the sketch normal
    // (092ee08de). Hand computed occupied z intervals:
    for (reverse, offset_reverse, z_min, z_max) in [
        (false, false, 2.0_f64, 7.0_f64),
        (false, true, -2.0, 3.0),
        (true, false, -7.0, -2.0),
        (true, true, -3.0, 2.0),
    ] {
        for tail in ["alone", "fillet", "unknown", "rollback"] {
            let bytes = changed(&fixture("plate-fillet"), |path, response| {
                if !path.ends_with("features.json") {
                    return;
                }
                let features = response["features"].as_array_mut().unwrap();
                let params = features[1]["parameters"].as_array_mut().unwrap();
                params.retain(|p| {
                    !matches!(
                        p["parameterId"].as_str(),
                        Some("depth" | "oppositeDirection")
                    )
                });
                params.extend([
                    json!({"parameterId":"depth","value":5.0,"units":"millimeter"}),
                    json!({"parameterId":"oppositeDirection","value":reverse}),
                    json!({"parameterId":"startOffset","value":true}),
                    json!({"parameterId":"startOffsetBound","value":"BLIND"}),
                    json!({"parameterId":"startOffsetDistance","value":2.0,"units":"millimeter"}),
                    json!({"parameterId":"startOffsetOppositeDirection","value":offset_reverse}),
                ]);
                if tail == "alone" {
                    features.truncate(2);
                }
                if tail == "unknown" {
                    features[2]["featureType"] = json!("syntheticUnknown");
                }
                response["rollbackIndex"] = json!(if matches!(tail, "rollback" | "alone") {
                    2
                } else {
                    3
                });
            });
            let (model, report) = read(&bytes).unwrap();
            if tail == "unknown" {
                let mut public_report = Report::default();
                let public_model = read_bytes(
                    Format::OnshapeBundle,
                    Path::new("synthetic.onshape-bundle"),
                    &bytes,
                    &mut public_report,
                )
                .unwrap();
                // The codec accepts the bundle and reports the step it can't read, so
                // this route is the incomplete-history one, not a refusal.
                let losses = public_report.losses();
                assert!(
                    losses
                        .iter()
                        .any(|loss| loss.detail.contains("syntheticUnknown"))
                        && !losses
                            .iter()
                            .any(|loss| loss.detail.contains("Dutchman's own Onshape reader")),
                    "{losses:?}"
                );
                // Both readers must build the extrude from the same start to the same end.
                let public = timeline(&public_model);
                let own = timeline(&model);
                for field in ["start", "extent"] {
                    let path = format!("/model/features/1/definition/value/value/{field}");
                    assert_eq!(public.pointer(&path), own.pointer(&path), "{field}");
                    assert!(own.pointer(&path).is_some(), "{field}");
                }
            }
            let wire = timeline(&model);
            let operation = &wire["model"]["features"][1]["definition"]["value"]["value"];
            let start = operation["start"]["offset"]
                .as_f64()
                .unwrap_or_else(|| panic!("{tail}: {:?}", report.losses()));
            assert_eq!(operation["start"]["kind"], "offset_profile_plane");
            let end = start + if reverse { -5.0 } else { 5.0 };
            assert_eq!((start.min(end), start.max(end)), (z_min, z_max));
            if tail == "fillet" {
                assert_eq!(kinds(&model), ["sketch", "extrude", "fillet"]);
            }
        }
    }
}

#[test]
fn fallback_refuses_unknown_enabled_options_and_nonblind_starts_by_name() {
    for (key, value) in [
        ("futureShapeOption", json!(true)),
        ("startOffsetBound", json!("ENTITY")),
        ("symmetric", json!(true)),
        ("startOffsetOppositeDirection", json!("true")),
    ] {
        let bytes = changed(&fixture("plate-fillet"), |path, response| {
            if path.ends_with("features.json") {
                let params = response["features"][1]["parameters"]
                    .as_array_mut()
                    .unwrap();
                params.retain(|p| p["parameterId"] != key);
                params.push(json!({"parameterId":"startOffset","value":true}));
                if key != "startOffsetBound" {
                    params.push(json!({"parameterId":"startOffsetBound","value":"BLIND"}));
                }
                params.extend([
                    json!({"parameterId":"startOffsetDistance","value":2.0,"units":"millimeter"}),
                    json!({"parameterId":key,"value":value}),
                ]);
            }
        });
        let (model, report) = read(&bytes).unwrap();
        assert!(!kinds(&model).contains(&"extrude".into()));
        assert!(
            report.losses().iter().any(|loss| loss.detail.contains(key)),
            "{:?}",
            report.losses()
        );
    }
}

#[test]
fn variable_start_offset_keeps_its_value_and_reports_the_cut_link() {
    let bytes = changed(&fixture("plate-fillet"), |path, response| {
        if !path.ends_with("features.json") {
            return;
        }
        let features = response["features"].as_array_mut().unwrap();
        features.truncate(2);
        features[1]["parameters"].as_array_mut().unwrap().extend([
            json!({"parameterId":"startOffset","value":true}),
            json!({"parameterId":"startOffsetBound","value":"BLIND"}),
            json!({"parameterId":"startOffsetDistance","expression":"#lift"}),
        ]);
        features.insert(
            0,
            json!({"featureId":"lift","featureType":"assignVariable","parameters":[
            {"parameterId":"name","value":"lift"}, {"parameterId":"variableType","value":"LENGTH"},
            {"parameterId":"lengthValue","expression":"2 mm"}]}),
        );
        response["rollbackIndex"] = json!(3);
    });
    let (model, report) = read(&bytes).unwrap();
    assert_eq!(
        kinds(&model),
        ["tree_node", "sketch", "extrude"],
        "{:?}",
        report.losses()
    );
    let start = &timeline(&model)["model"]["features"][2]["definition"]["value"]["value"]["start"];
    assert_eq!(start["kind"], "offset_profile_plane");
    assert_eq!(start["offset"], 2.0);
    assert!(
        report.losses().iter().any(|loss| {
            loss.code.as_deref() == Some("onshape/history.variable-evaluated")
                && loss.detail.contains("startOffsetDistance")
        }),
        "{:?}",
        report.losses()
    );
}

/// A fillet sized by anything but its radius is left out by name.
#[test]
fn a_fillet_stated_by_width_stops_with_its_reason() {
    for control in ["RADIUS", "WIDTH"] {
        let bytes = changed(&fixture("plate-fillet"), |path, response| {
            if !path.ends_with("features.json") {
                return;
            }
            let parameters = response["features"][2]["parameters"]
                .as_array_mut()
                .unwrap();
            parameters.retain(|p| p["parameterId"] != "blendControlType");
            parameters.push(json!({"parameterId":"blendControlType","value":control}));
        });
        let (model, report) = read(&bytes).unwrap();
        let refused = control == "WIDTH";
        assert_eq!(kinds(&model).contains(&"fillet".into()), !refused);
        assert_eq!(
            report
                .losses()
                .iter()
                .any(|loss| loss.detail.contains("blendControlType WIDTH")),
            refused,
            "{:?}",
            report.losses()
        );
    }
}
