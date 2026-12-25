//! Onshape uses the same history writer and source-geometry verifier as native files.
// Tests run their programs directly.
#![allow(clippy::disallowed_methods)]
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use crate::common;

use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use dutchman_core::{Check, FeatureStatus, Format, Model, Report, Writer};
#[cfg(feature = "onshape")]
use dutchman_solidcraft::{solidcraft_version, VersionGate};
use dutchman_solidcraft::{SolidCraftEvaluator, SolidCraftVersion, SolidCraftWriter, Verification};
use serde_json::{json, Value};

#[allow(clippy::panic)] // Test fixture failure includes the reader diagnostic.
fn model(name: &str) -> (Model, Report) {
    if name == "sketch-axis-revolve" {
        return synthetic_bundle_named("revolve", |response| {
            response["features"][0]["entities"]
                .as_array_mut()
                .unwrap()
                .push(
                    json!({"btType":"BTMSketchCurveSegment-155", "entityId":"sketch-axis",
                    "isConstruction":true, "startParam":0.0, "endParam":0.01,
                    "geometry":{"btType":"BTCurveGeometryLine-117", "dirY":1.0}}),
                );
            let axis = response["features"][1]["parameters"]
                .as_array_mut()
                .unwrap()
                .iter_mut()
                .find(|p| p["parameterId"] == "axis")
                .unwrap();
            axis["queries"] = json!([{"queryString": concat!(
                "query=qCompressed(1.0,\"%M5Sa$entityTypeS4$EDGESb$historyTypeS8$CREATION",
                "Sb$operationIdA1S12$Ring sketch.wireOpS9$queryTypeSd$SKETCH_ENTITY",
                "Se$sketchEntityIdSb$sketch-axis\",id);"
            )}]);
        });
    }
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!(
        "../dutchman-core/tests/fixtures/onshape-{name}.onshape-bundle"
    ));
    let mut report = Report::default();
    let model =
        dutchman_core::read(Format::OnshapeBundle, &path, &mut report).unwrap_or_else(|error| {
            let fallback = report
                .losses()
                .iter()
                .find(|loss| loss.code.as_deref() == Some("onshape/in-tree-reader"));
            panic!("public Onshape bundle {name} failed: {error}; fallback marker: {fallback:?}");
        });
    (model, report)
}

/// The plate fixture with its sketch length and extrude depth written as Part Studio
/// variables (`#span`, and `#thick` defined from it), evaluating to the fixture's own values.
fn variable_model_with_reader(established: bool) -> (Model, Report) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../dutchman-core/tests/fixtures/onshape-plate-fillet.onshape-bundle");
    let source = std::fs::read(path).unwrap();
    let mut archive = zip::ZipArchive::new(Cursor::new(source)).unwrap();
    let mut output = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for i in 0..archive.len() {
        let mut member = archive.by_index(i).unwrap();
        let mut name = member.name().unwrap().into_owned();
        let mut bytes = Vec::new();
        member.read_to_end(&mut bytes).unwrap();
        // The two variables move every feature, and the body details captured at its
        // rollback position, two places down.
        if name.ends_with("bodydetails/index.json") {
            let indices: Vec<u64> = serde_json::from_slice(&bytes).unwrap();
            let moved: Vec<u64> = indices.iter().map(|i| i + 2).collect();
            bytes = serde_json::to_vec(&moved).unwrap();
        } else if let Some((folder, file)) = name.clone().rsplit_once("bodydetails/") {
            let index: u64 = file.strip_suffix(".json").unwrap().parse().unwrap();
            name = format!("{folder}bodydetails/{}.json", index + 2);
        }
        if name.ends_with("features.json") {
            let mut response: Value = serde_json::from_slice(&bytes).unwrap();
            let features = response["features"].as_array_mut().unwrap();
            for row in features[0]["constraints"].as_array_mut().unwrap() {
                for p in row["parameters"].as_array_mut().unwrap() {
                    if p["parameterId"] == "length" {
                        p["expression"] = json!("#span");
                    }
                }
            }
            for p in features[1]["parameters"].as_array_mut().unwrap() {
                if p["parameterId"] == "depth" {
                    p["expression"] = json!("#thick");
                }
            }
            for (at, (feature, name, expression)) in [
                ("span-variable", "span", "20 mm"),
                ("thick-variable", "thick", "#span / 10"),
            ]
            .into_iter()
            .enumerate()
            {
                features.insert(at, json!({"featureId": feature, "featureType": "assignVariable", "name": format!("Variable {name}"),
                    "parameters": [{"parameterId": "mode", "value": "ASSIGNED"}, {"parameterId": "variableType", "value": "LENGTH"},
                    {"parameterId": "name", "value": name}, {"parameterId": "lengthValue", "expression": expression}]}));
            }
            bytes = serde_json::to_vec(&response).unwrap();
        }
        output
            .start_file(name.as_str(), zip::write::SimpleFileOptions::default())
            .unwrap();
        output.write_all(&bytes).unwrap();
    }
    let bytes = output.finish().unwrap().into_inner();
    let mut report = Report::default();
    let model = read_bundle_for_replay(
        established,
        Path::new("variables.onshape-bundle"),
        &bytes,
        &mut report,
    )
    .unwrap();
    (model, report)
}

fn document(bytes: &[u8]) -> Value {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut data = String::new();
    archive
        .by_name("document.json")
        .unwrap()
        .read_to_string(&mut data)
        .unwrap();
    serde_json::from_str(&data).unwrap()
}

/// Transport responses exercise the shared verifier even when no kernel is installed.
/// These tests assert reference routing and deliberate volume/position/box mismatches;
/// the separate CLI test below performs the actual geometric replay.
#[derive(Debug)]
struct Measurements {
    step: String,
    calls: Mutex<Vec<String>>,
    mismatch: &'static str,
}

impl SolidCraftEvaluator for Measurements {
    fn evaluate(&self, design: &[u8], _: Duration, label: &str) -> Result<Value, String> {
        self.calls.lock().unwrap().push(label.to_owned());
        if label == "original" {
            // The one live feature is the original; a stored body has a STEP of its own.
            let doc = document(design);
            let live: Vec<_> = doc["features"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|feature| feature["suppressed"] != true)
                .collect();
            assert_eq!(live.len(), 1, "{doc}");
            assert_eq!(live[0]["type"], "import", "{doc}");
            let mut archive = zip::ZipArchive::new(Cursor::new(design)).unwrap();
            let mut data = String::new();
            archive
                .by_name(live[0]["step_blob"].as_str().unwrap())
                .unwrap()
                .read_to_string(&mut data)
                .unwrap();
            // Only the PRODUCT id changes; names and geometry remain byte-identical.
            assert_eq!(
                data,
                self.step.replace("PRODUCT('export',", "PRODUCT('root',")
            );
        }
        let shifted = label == "history" && self.mismatch == "position";
        let resized = label == "history" && self.mismatch == "box";
        Ok(
            json!({"bodies": [{"volume_mm3": if label == "history" && self.mismatch == "volume" { 300.0 } else { 400.0 },
            "area_mm2": 520.0, "bbox": {"min": if shifted { [30,0,0] } else { [0,0,0] },
                "max": if shifted { [50,10,2] } else if resized { [21,10,2] } else { [20,10,2] }}}],
            "timeline": [], "total": {"faces": 6}}),
        )
    }

    fn run(
        &self,
        _: &[u8],
        commands: &[Value],
        _: Duration,
        label: &str,
    ) -> Result<Vec<Value>, String> {
        self.calls.lock().unwrap().push(label.to_owned());
        commands.iter().map(|command| Ok(match command["command"].as_str().unwrap() {
            "timeline.roll_to" => json!({"marker": command["params"]["feature"]}),
            "document.inspect" => json!({"bodies": [{"name": "Plate"}], "timeline": []}),
            "model.edges" => json!({"body": "Plate", "edges": [{"name": "upright", "start": [0,0,0], "end": [0,0,2], "mid": [0,0,1], "length": 2.0}]}),
            other => return Err(format!("Unexpected command {other}")),
        })).collect()
    }
}

#[test]
fn each_bundle_converts_with_expected_history_rows_and_losses() {
    let _integration_test = crate::parallel_test();
    for (name, kinds) in [
        ("plate-fillet", vec!["sketch", "extrude", "fillet"]),
        ("revolve", vec!["sketch", "native"]),
        ("sketch-axis-revolve", vec!["sketch", "revolve"]),
        ("hole", vec!["sketch", "extrude", "sketch", "hole"]),
        (
            "hole-forms",
            vec!["sketch", "extrude", "sketch", "hole", "hole", "hole"],
        ),
        ("unsupported", vec!["sketch", "extrude", "native"]),
    ] {
        let (model, mut report) = model(name);
        let host = Arc::new(Measurements {
            step: model.source_step.clone().unwrap(),
            calls: Mutex::default(),
            mismatch: "",
        });
        let writer = SolidCraftWriter::new()
            .evaluator(host)
            .target_version(Some(SolidCraftVersion::default()));
        let mut output = Vec::new();
        writer.write(&model, &mut output, &mut report).unwrap();
        let outcome = report.outcome().unwrap();
        assert_eq!(
            outcome
                .features
                .iter()
                .map(|f| f.kind.as_str())
                .collect::<Vec<_>>(),
            kinds,
            "{name}: {:?}",
            report.losses()
        );
        let doc = document(&output);
        assert!(doc["features"].is_array());
        if name == "hole-forms" {
            let holes: Vec<&Value> = doc["features"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|f| f["type"] == "hole")
                .collect();
            assert_eq!(holes.len(), 3);
            assert_eq!(holes[0]["hole"]["type"], "counterbore");
            assert_eq!(holes[1]["hole"]["type"], "countersink");
            assert_eq!(holes[2]["hole"]["type"], "drilled");
            let tip: f64 = holes[2]["hole"]["tip_angle"]
                .as_str()
                .unwrap()
                .parse()
                .unwrap();
            assert!((tip - 118.0).abs() < 1e-9);
            assert_eq!(holes[2]["thread"], "M4x0.7");
            assert_eq!(holes[2]["depth"], "6 mm");
            assert_eq!(holes[2]["thread_depth"], "5 mm");
        }
        if matches!(name, "unsupported" | "revolve") {
            assert_eq!(
                outcome.features.last().unwrap().status,
                FeatureStatus::Blocked
            );
            assert!(report.losses().iter().any(|loss| loss.code.as_deref()
                == Some("onshape/history.not-supported")
                && loss.detail.contains(if name == "unsupported" {
                    "custom FeatureScript"
                } else {
                    "producer"
                })));
            assert_ne!(outcome.check, Check::Verified);
            assert!(doc["features"]
                .as_array()
                .unwrap()
                .iter()
                .any(|f| f["type"] == "import"));
        } else {
            assert!(
                outcome
                    .features
                    .iter()
                    .all(|f| f.status == FeatureStatus::Mapped),
                "{name}: {:?}",
                report.losses()
            );
            assert_eq!(
                outcome.check,
                Check::Verified,
                "{name}: {:?}",
                report.losses()
            );
        }
    }
}

#[test]
fn custom_feature_without_a_proven_shape_blocks_later_topology_features() {
    let _integration_test = crate::parallel_test();
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../dutchman-core/tests/fixtures/onshape-plate-fillet.onshape-bundle");
    let mut input = zip::ZipArchive::new(Cursor::new(std::fs::read(path).unwrap())).unwrap();
    let mut bundle = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for i in 0..input.len() {
        let mut member = input.by_index(i).unwrap();
        let mut name = member.name().unwrap().into_owned();
        let mut data = Vec::new();
        member.read_to_end(&mut data).unwrap();
        if name.ends_with("features.json") {
            let mut response: Value = serde_json::from_slice(&data).unwrap();
            response["features"].as_array_mut().unwrap().insert(
                2,
                json!({"btType":"BTMFeature-134","featureId":"custom", "name":"Custom shape",
                    "suppressed":false,"namespace":"synthetic", "featureType":"fixtureCustom", "parameters":[]}),
            );
            response["rollbackIndex"] = json!(response["features"].as_array().unwrap().len());
            data = serde_json::to_vec(&response).unwrap();
        } else if name.ends_with("bodydetails/index.json") {
            data = serde_json::to_vec(&json!([3])).unwrap();
        } else if name.ends_with("bodydetails/2.json") {
            // The later fillet still has its own rollback selection geometry.
            name = name.replace("bodydetails/2.json", "bodydetails/3.json");
        }
        bundle
            .start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        bundle.write_all(&data).unwrap();
    }
    let bytes = bundle.finish().unwrap().into_inner();
    let mut report = Report::default();
    let source = dutchman_core::read_bytes(
        Format::OnshapeBundle,
        Path::new("synthetic.onshape-bundle"),
        &bytes,
        &mut report,
    )
    .unwrap();
    // The custom feature has no proven shape, so the fillet's stored edge has no
    // proven producer and the reader keeps no input topology for it.
    assert!(
        dutchman_core::ir_wire::to_value(&source.ir).unwrap()["model"]["feature_input_topologies"]
            .as_array()
            .is_none_or(Vec::is_empty)
    );
    let mut output = Vec::new();
    SolidCraftWriter::new()
        .verification(Verification::Off)
        .write(&source, &mut output, &mut report)
        .unwrap();
    let outcome = report.outcome().unwrap();
    assert_eq!(outcome.features[2].status, FeatureStatus::Blocked);
    assert_eq!(outcome.features[2].name.as_deref(), Some("Custom shape"));
    // The typed reader retains the native operation; projection reports the
    // missing recipe, rather than the retired REST reader's custom-feature loss.
    let native = serde_json::to_value(&source.ir.design.features).unwrap();
    assert!(native.as_array().unwrap().iter().any(|feature| {
        feature.get("name").and_then(Value::as_str) == Some("Custom shape")
            && feature
                .pointer("/definition/operation/kind")
                .and_then(Value::as_str)
                == Some("native")
    }));
    let loss = report
        .losses()
        .iter()
        .find(|loss| {
            loss.subject == "Custom shape"
                && loss.code.as_deref() == Some(dutchman_core::design_history::CODE_FEATURE)
        })
        .unwrap();
    assert!(report
        .losses()
        .iter()
        .any(|note| { note.code.as_deref() == Some("onshape/history.not-supported") }));
    assert_eq!(loss.severity, dutchman_core::Severity::Degraded);
    // With no proven input edge the reader keeps the fillet as a native step.
    assert_eq!(outcome.features[3].kind, "native");
    assert_eq!(outcome.features[3].status, FeatureStatus::Blocked);
    assert!(outcome.features[3]
        .reason
        .as_deref()
        .unwrap()
        .contains("after the first blocking feature"));
    assert_ne!(outcome.check, Check::Verified);
    let doc = document(&output);
    assert!(doc["features"]
        .as_array()
        .unwrap()
        .iter()
        .any(|f| f["type"] == "import"));
    assert!(!doc["features"]
        .as_array()
        .unwrap()
        .iter()
        .any(|f| f["type"] == "fillet"));
    let mut written = zip::ZipArchive::new(Cursor::new(output)).unwrap();
    let mut found_step = false;
    for i in 0..written.len() {
        let mut member = written.by_index(i).unwrap();
        if member.name().unwrap().ends_with(".step") {
            let mut step = String::new();
            member.read_to_string(&mut step).unwrap();
            assert_eq!(
                Some(step),
                source
                    .source_step
                    .as_ref()
                    .map(|step| step.replace("PRODUCT('export',", "PRODUCT('root',"))
            );
            found_step = true;
        }
    }
    assert!(found_step);
}

/// A box between two corners, in meters, as a rollback `bodydetails` body states it: each face
/// lists its boundary counterclockwise seen from outside. The face at the high z is `top`.
fn stored_box(id: &str, low: [f64; 3], high: [f64; 3]) -> Value {
    let xyz = |p: [f64; 3]| json!({"x": p[0], "y": p[1], "z": p[2]});
    // Bit k of a corner's number picks the high side of axis k.
    let corner = |n: usize| {
        std::array::from_fn(|axis| {
            if n >> axis & 1 == 1 {
                high[axis]
            } else {
                low[axis]
            }
        })
    };
    let faces = [
        ("bottom", [0, 2, 3, 1], [0.0, 0.0, -1.0]),
        ("top", [4, 5, 7, 6], [0.0, 0.0, 1.0]),
        ("front", [0, 1, 5, 4], [0.0, -1.0, 0.0]),
        ("back", [2, 6, 7, 3], [0.0, 1.0, 0.0]),
        ("left", [0, 4, 6, 2], [-1.0, 0.0, 0.0]),
        ("right", [1, 3, 7, 5], [1.0, 0.0, 0.0]),
    ];
    let mut edges = std::collections::BTreeMap::new();
    let faces: Vec<Value> = faces
        .iter()
        .map(|(name, corners, normal)| {
            let coedges: Vec<Value> = (0..4)
                .map(|at| {
                    let (from, to): (usize, usize) = (corners[at], corners[(at + 1) % 4]);
                    let (first, last) = (from.min(to), from.max(to));
                    let edge = format!("edge{first}{last}");
                    let (start, end): ([f64; 3], [f64; 3]) = (corner(first), corner(last));
                    let axis = (first ^ last).trailing_zeros() as usize;
                    let mut direction = [0.0; 3];
                    direction[axis] = 1.0;
                    edges.insert(
                        edge.clone(),
                        json!({"id": edge, "vertices": [format!("v{first}"), format!("v{last}")],
                            "curve": {"type": "LINE", "origin": xyz(start),
                                "direction": xyz(direction)},
                            "geometry": {"startPoint": xyz(start), "endPoint": xyz(end)}}),
                    );
                    json!({"edgeId": edge, "orientation": from == first})
                })
                .collect();
            json!({"id": name, "orientation": true,
                "surface": {"type": "PLANE", "origin": xyz(corner(corners[0])),
                    "normal": xyz(*normal)},
                "loops": [{"isOuter": true, "coedges": coedges}]})
        })
        .collect();
    let vertices: Vec<Value> = (0..8)
        .map(|n| json!({"id": format!("v{n}"), "point": xyz(corner(n))}))
        .collect();
    let edges: Vec<Value> = edges.into_values().collect();
    json!({"id": id, "type": "SOLID", "faces": faces, "edges": edges, "vertices": vertices})
}

/// The plate as a custom feature makes its lower half: a 20 x 10 x 1 mm box, then a sketch on
/// the box's top face and an extrude that joins the upper half.
fn custom_plate() -> Vec<u8> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../dutchman-core/tests/fixtures/onshape-plate-fillet.onshape-bundle");
    let mut input = zip::ZipArchive::new(Cursor::new(std::fs::read(path).unwrap())).unwrap();
    let mut bundle = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let mut write = |name: &str, data: &[u8]| {
        bundle
            .start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        bundle.write_all(data).unwrap();
    };
    for i in 0..input.len() {
        let mut member = input.by_index(i).unwrap();
        let name = member.name().unwrap().into_owned();
        let mut data = Vec::new();
        member.read_to_end(&mut data).unwrap();
        if name.ends_with("bodydetails/2.json") {
            // The states before the sketch and before the extrude: the box alone.
            let state = json!({"btType": "BTExportModelBodiesResponse-734",
                "microversionId": {"theId": "synthetic-microversion"},
                "bodies": [stored_box("base", [0.0; 3], [0.02, 0.01, 0.001])]});
            let state = serde_json::to_vec(&state).unwrap();
            write("partstudios/studio/bodydetails/1.json", &state);
            data = state;
        } else if name.ends_with("bodydetails/index.json") {
            data = serde_json::to_vec(&json!([1, 2])).unwrap();
        } else if name.ends_with("features.json") {
            let mut response: Value = serde_json::from_slice(&data).unwrap();
            let mut sketch = response["features"][0].clone();
            sketch["parameters"][0]["queries"] =
                json!([{"btType": "BTMIndividualQuery-138", "deterministicIds": ["top"]}]);
            sketch["plane"] = json!({"origin": {"x": 0, "y": 0, "z": 0.001},
                "normal": {"x": 0, "y": 0, "z": 1}, "x": {"x": 1, "y": 0, "z": 0}});
            let mut join = response["features"][1].clone();
            let parameters = join["parameters"].as_array_mut().unwrap();
            for parameter in parameters.iter_mut() {
                if parameter["parameterId"] == "operationType" {
                    parameter["value"] = json!("ADD");
                } else if parameter["parameterId"] == "depth" {
                    parameter["expression"] = json!("1 mm");
                }
            }
            parameters.push(json!({"parameterId": "booleanScope", "queries": [
                {"btType": "BTMIndividualQuery-138", "deterministicIds": ["base"]}]}));
            response["features"] = json!([
                {"btType": "BTMFeature-134", "featureId": "custom", "name": "Custom base",
                    "suppressed": false, "namespace": "synthetic",
                    "featureType": "fixtureCustom", "parameters": []},
                sketch,
                join,
            ]);
            response["rollbackIndex"] = json!(3);
            data = serde_json::to_vec(&response).unwrap();
        }
        write(&name, &data);
    }
    bundle.finish().unwrap().into_inner()
}

#[test]
fn a_custom_feature_keeps_its_stored_body_and_the_steps_on_it() {
    let _integration_test = crate::parallel_test();
    let mut report = Report::default();
    let model = dutchman_core::read_bytes(
        Format::OnshapeBundle,
        Path::new("synthetic.onshape-bundle"),
        &custom_plate(),
        &mut report,
    )
    .unwrap();
    let host = Arc::new(Measurements {
        step: model.source_step.clone().unwrap(),
        calls: Mutex::default(),
        mismatch: "",
    });
    let mut output = Vec::new();
    SolidCraftWriter::new()
        .evaluator(host)
        .target_version(Some(SolidCraftVersion::default()))
        .write(&model, &mut output, &mut report)
        .unwrap();
    let outcome = report.outcome().unwrap();
    let statuses: Vec<_> = outcome.features.iter().map(|row| row.status).collect();
    assert_eq!(
        statuses,
        [
            FeatureStatus::Frozen,
            FeatureStatus::Mapped,
            FeatureStatus::Mapped
        ],
        "{:?}",
        report.losses()
    );
    let doc = document(&output);
    let features = doc["features"].as_array().unwrap();
    let kinds: Vec<_> = features
        .iter()
        .map(|feature| feature["type"].as_str().unwrap())
        .collect();
    assert_eq!(kinds[..3], ["import", "sketch", "extrude"], "{doc}");
    assert_eq!(features[0]["name"], "Custom base");
    // The fixed body is the stored box as a closed solid: it reaches 1 mm, not the plate's 2 mm.
    let blob = features[0]["step_blob"].as_str().unwrap();
    let mut archive = zip::ZipArchive::new(Cursor::new(&output)).unwrap();
    let mut step = String::new();
    archive
        .by_name(blob)
        .unwrap()
        .read_to_string(&mut step)
        .unwrap();
    assert!(step.contains("MANIFOLD_SOLID_BREP"), "{step}");
    let heights: Vec<f64> = step
        .split("CARTESIAN_POINT")
        .skip(1)
        .filter_map(|point| {
            let z = point.split('(').nth(2)?.split(')').next()?;
            z.split(',').nth(2)?.trim().parse().ok()
        })
        .collect();
    let highest = heights.into_iter().fold(f64::NEG_INFINITY, f64::max);
    assert!((highest - 1.0).abs() < 1e-9, "{highest}");
    // The loss that names the custom feature stays.
    assert!(report.losses().iter().any(|loss| {
        loss.code.as_deref() == Some("onshape/history.not-supported")
            && loss
                .detail
                .contains("custom FeatureScript feature Custom base")
    }));
}

#[test]
fn export_step_is_the_reference_and_body_mismatches_preserve_it() {
    let _integration_test = crate::parallel_test();
    for mismatch in ["", "position", "box", "volume"] {
        let (model, mut report) = typed_plate(|_| {});
        let host = Arc::new(Measurements {
            step: model.source_step.clone().unwrap(),
            calls: Mutex::default(),
            mismatch,
        });
        let writer = SolidCraftWriter::new()
            .evaluator(host.clone())
            .target_version(Some(SolidCraftVersion::default()));
        let mut output = Vec::new();
        writer.write(&model, &mut output, &mut report).unwrap();
        let calls = host.calls.lock().unwrap();
        assert!(calls.iter().any(|s| s == "original"));
        assert!(calls.iter().any(|s| s == "history"));
        assert_eq!(
            report.outcome().unwrap().check == Check::Verified,
            mismatch.is_empty(),
            "{mismatch}: {:?}",
            report.losses()
        );
        assert!(document(&output)["features"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["type"] == "import"));
    }
}

#[test]
fn onshape_blends_blend_only_their_listed_edges() {
    let _integration_test = crate::parallel_test();
    // Onshape lists every edge a fillet blends (its tangent chain resolved, or propagation
    // off), so SolidCraft must not extend the pick along tangent edges of its own.
    let (source, mut report) = typed_listed_fillet();
    let host = Arc::new(Measurements {
        step: source.source_step.clone().unwrap(),
        calls: Mutex::default(),
        mismatch: "",
    });
    let mut output = Vec::new();
    SolidCraftWriter::new()
        .evaluator(host)
        .target_version(Some(SolidCraftVersion::default()))
        .write(&source, &mut output, &mut report)
        .unwrap();
    let doc = document(&output);
    let fillet = doc["features"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["type"] == "fillet")
        .unwrap();
    assert_eq!(fillet["tangent_chain"], json!(false), "{fillet}");
    // Before SolidCraft 0.40 every blend follows tangent chains: the fillet is a named loss.
    let (source, mut report) = typed_listed_fillet();
    let mut output = Vec::new();
    SolidCraftWriter::new()
        .target_version(Some(SolidCraftVersion::V0_30_0))
        .write(&source, &mut output, &mut report)
        .unwrap();
    assert!(!document(&output)["features"]
        .as_array()
        .unwrap()
        .iter()
        .any(|f| f["type"] == "fillet"));
    assert!(
        report
            .losses()
            .iter()
            .any(|l| l.detail.contains("needs SolidCraft 0.40 or newer")),
        "{:?}",
        report.losses()
    );
}

#[test]
fn real_solidcraft_replays_the_synthetic_bodies_against_the_step_exports() {
    let _integration_test = crate::parallel_test();
    let Some(cli) = std::env::var_os(dutchman_solidcraft::CLI_ENV).map(PathBuf::from) else {
        eprintln!("Set SOLIDCRAFT_CLI to replay Onshape fixture histories");
        return;
    };
    for name in [
        "plate-fillet",
        "revolve",
        "sketch-axis-revolve",
        "hole",
        "hole-forms",
        "variables",
    ] {
        let (model, mut report) = if name == "variables" {
            variable_model_with_reader(true)
        } else if name == "sketch-axis-revolve" {
            model(name)
        } else {
            synthetic_bundle_with_reader(name, true, |_| {})
        };
        let writer = SolidCraftWriter::new().verification(Verification::With(cli.clone()));
        let mut output = Vec::new();
        writer.write(&model, &mut output, &mut report).unwrap();
        if name == "revolve" {
            // This older fixture stores an axis edge but no body feature producing it.
            // Its STEP export remains usable; that edge cannot establish editable history.
            assert_ne!(report.outcome().unwrap().check, Check::Verified);
            assert!(report.losses().iter().any(|loss| loss.code.as_deref()
                == Some("onshape/history.not-supported")
                && loss.detail.contains("producer")));
            assert!(document(&output)["features"]
                .as_array()
                .unwrap()
                .iter()
                .any(|f| f["type"] == "import"));
            continue;
        }
        assert_eq!(
            report.outcome().unwrap().check,
            Check::Verified,
            "{name}: {:?}",
            report.losses()
        );
    }
}

#[test]
fn sketch_only_history_writes_without_an_import_or_step_blob() {
    let _integration_test = crate::parallel_test();
    let (model, mut report) = sketch_only_model();
    let writer = SolidCraftWriter::new().verification(Verification::Off);
    writer.convertible(&model).unwrap();
    let mut bytes = Vec::new();
    writer.write(&model, &mut bytes, &mut report).unwrap();
    let doc = document(&bytes);
    assert_eq!(doc["features"].as_array().unwrap().len(), 1);
    assert_eq!(doc["features"][0]["type"], "sketch");
    assert!(matches!(
        report.outcome().unwrap().check,
        Check::NotApplicable(_)
    ));
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    for i in 0..zip.len() {
        assert!(!zip.by_index(i).unwrap().name().unwrap().ends_with(".step"));
    }
}

/// Rebuild an owner-authored synthetic fixture in memory, changing REST responses only.
fn synthetic_bundle(edit: impl FnMut(&mut Value)) -> (Model, Report) {
    synthetic_bundle_named("plate-fillet", edit)
}

#[allow(clippy::panic)] // Test fixture failure includes the reader diagnostic.
fn synthetic_bundle_named(name: &str, edit: impl FnMut(&mut Value)) -> (Model, Report) {
    synthetic_bundle_with_reader(name, false, edit)
}

// Replay the established reader explicitly; public-route coverage above keeps its own reader.
fn read_bundle_for_replay(
    established: bool,
    path: &Path,
    bytes: &[u8],
    report: &mut Report,
) -> Result<Model, dutchman_core::Error> {
    if established {
        dutchman_core::read_onshape_in_tree(path, bytes, report)
    } else {
        dutchman_core::read_bytes(Format::OnshapeBundle, path, bytes, report)
    }
}

#[allow(clippy::panic)]
fn synthetic_bundle_with_reader(
    name: &str,
    established: bool,
    mut edit: impl FnMut(&mut Value),
) -> (Model, Report) {
    use std::io::Write;
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!(
        "../dutchman-core/tests/fixtures/onshape-{name}.onshape-bundle"
    ));
    let mut archive = zip::ZipArchive::new(Cursor::new(std::fs::read(path).unwrap())).unwrap();
    let mut output = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for i in 0..archive.len() {
        let mut member = archive.by_index(i).unwrap();
        let name = member.name().unwrap().into_owned();
        let mut bytes = Vec::new();
        member.read_to_end(&mut bytes).unwrap();
        if name.ends_with("features.json") {
            let mut value = serde_json::from_slice(&bytes).unwrap();
            edit(&mut value);
            bytes = serde_json::to_vec(&value).unwrap();
        }
        output
            .start_file(name.as_str(), zip::write::SimpleFileOptions::default())
            .unwrap();
        output.write_all(&bytes).unwrap();
    }
    let bytes = output.finish().unwrap().into_inner();
    let mut report = Report::default();
    let model = read_bundle_for_replay(
        established,
        Path::new("synthetic.onshape-bundle"),
        &bytes,
        &mut report,
    )
    .unwrap_or_else(|error| {
        let fallback = report
            .losses()
            .iter()
            .find(|loss| loss.code.as_deref() == Some("onshape/in-tree-reader"));
        panic!("public synthetic Onshape bundle failed: {error}; fallback marker: {fallback:?}");
    });
    (model, report)
}

/// Shared-writer input: the public synthetic plate STEP with typed sketch operands.
/// Reader behavior stays covered by the bundle conversion tests.
fn typed_plate(edit: impl FnOnce(&mut Vec<Value>)) -> (Model, Report) {
    let source =
        include_bytes!("../../../dutchman-core/tests/fixtures/onshape-plate-fillet.onshape-bundle");
    let mut archive = zip::ZipArchive::new(Cursor::new(source)).unwrap();
    let mut step = Vec::new();
    archive
        .by_name("partstudios/studio/export.step")
        .unwrap()
        .read_to_end(&mut step)
        .unwrap();
    let mut report = Report::default();
    let base = dutchman_core::read_bytes(
        Format::Step,
        Path::new("synthetic.step"),
        &step,
        &mut report,
    )
    .unwrap();
    assert_eq!(
        base.source_step.as_deref(),
        Some(std::str::from_utf8(&step).unwrap()),
        "the verifier must receive the original synthetic export bytes"
    );
    let sketch = common::sketch_on(1, 1, "Base", [0.0; 3], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]);
    let mut entities = vec![
        common::line(1, 1, [0.0, 0.0], [20.0, 0.0]),
        common::line(1, 2, [20.0, 0.0], [20.0, 10.0]),
        common::line(1, 3, [20.0, 10.0], [0.0, 10.0]),
        common::line(1, 4, [0.0, 10.0], [0.0, 0.0]),
    ];
    edit(&mut entities);
    let boundary: Vec<Value> = (1..=4)
        .map(|key| json!({"entity":format!("synthetic:design:sketch-entity#1.{key}")}))
        .collect();
    let mut extrude = common::extrude(1, Some(common::blind(2.0)), common::new_body());
    extrude["value"]["profile"] = json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[{
        "target":{"kind":"sketch_region","value":{"sketch":common::sketch_id(1),
            "region":{"outer":boundary,"holes":[]}}}
    }]}});
    let model = common::with_design(
        base,
        vec![
            common::feature(
                1,
                "Base sketch",
                json!({"kind":"sketch","value":common::sketch_id(1)}),
            ),
            common::feature(2, "Plate", extrude),
        ],
        vec![(sketch, entities)],
        vec![],
    );
    (model, report)
}

#[derive(Clone, Copy)]
enum ParameterPlate {
    Millimetres,
    Inches,
    UnresolvedSketch,
}

/// Bind dimensions and expression dependencies by design identity, independently of REST.
fn typed_parameter_plate(kind: ParameterPlate) -> (Model, Report) {
    let fallback = matches!(kind, ParameterPlate::UnresolvedSketch);
    let inches = !matches!(kind, ParameterPlate::Millimetres);
    let (mut model, report) = typed_plate(|_| {});
    let mut wire = serde_json::to_value(&model.ir).unwrap();
    let reference = |key| {
        json!({"kind":"reference","value":{
            "target":{"kind":"parameter","value":common::parameter_id(key)}
        }})
    };
    let (first, second, amount, expression) = if inches {
        ("stock", "reach", 25.4, "1 in")
    } else {
        ("span", "thick", 20.0, "20 mm")
    };
    let mut first = common::parameter(1, first, expression, "length", Some(amount), None);
    let mut second = common::parameter(
        2,
        second,
        "",
        "length",
        Some(if inches { 25.4 } else { 2.0 }),
        None,
    );
    second["definition"]["value"]["value"]["tokens"] = json!([
        {"kind":"text","value":"("}, reference(1),
        {"kind":"text","value":if inches {" * 1)"} else {" / 10)"}}
    ]);
    if inches {
        first["unit"] = json!([{"symbol":"in","power":1}]);
        second["unit"] = first["unit"].clone();
    }
    if fallback {
        for parameter in [&mut first, &mut second] {
            parameter
                .get_mut("source_settings")
                .unwrap()
                .as_object_mut()
                .unwrap()
                .insert(
                    "dutchman:retain_without_sketches".to_owned(),
                    json!({"kind":"bool","value":{"kind":"literal","value":true}}),
                );
        }
        // A complete typed sketch whose attachment has not been resolved cannot map.
        wire["design"]["sketches"][0]["plane"]
            .as_object_mut()
            .unwrap()
            .remove("resolved");
        wire["design"]["parameters"] = json!([first, second]);
    } else {
        let mut length = common::parameter(3, "side", "", "length", Some(20.0), Some(1));
        length["definition"]["value"]["value"]["tokens"] = json!([reference(1)]);
        let mut depth = common::parameter(4, "depth", "", "length", Some(2.0), Some(2));
        depth["definition"]["value"]["value"]["tokens"] = json!([reference(2)]);
        if inches {
            length["unit"] = first["unit"].clone();
            depth["unit"] = first["unit"].clone();
            length["definition"]["value"]["value"]["tokens"] = json!([
                {"kind":"text","value":"("}, reference(1),
                {"kind":"text","value":" * (20 / 25.4))"}
            ]);
            depth["definition"]["value"]["value"]["tokens"] = json!([
                {"kind":"text","value":"("}, reference(2),
                {"kind":"text","value":" / 12.7)"}
            ]);
        }
        wire["design"]["parameters"] = json!([first, second, length, depth]);
        wire["design"]["features"][1]["definition"]["operation"]["value"]["span"]["end"]["value"] =
            json!({"kind":"parameter","value":common::parameter_id(4)});
        if inches {
            wire["design"]["features"][1]["definition"]["operation"]["value"]["span"] = json!({"kind":"symmetric","measure":"total",
                    "amount":{"kind":"parameter","value":common::parameter_id(4)}});
        }
        wire["design"]["sketch_constraints"] = json!([{
            "id":"synthetic:design:sketch-constraint#1", "sketch":common::sketch_id(1),
            "relation":{"kind":"length","value":{
                "of":["synthetic:design:sketch-entity#1.1"],
                "value":{"kind":"parameter","value":common::parameter_id(3)}
            }}, "native_options":{},"source_settings":{}
        }]);
    }
    *model.ir = dutchman_core::ir_wire::from_value(wire).unwrap();
    (model, report)
}

/// A complete source edge list and captured input samples for listed-only blending.
fn typed_listed_fillet() -> (Model, Report) {
    let (mut model, report) = typed_plate(|_| {});
    let mut wire = dutchman_core::ir_wire::to_value(&model.ir).unwrap();
    let edge = "synthetic:input:edge#upright";
    let state = "synthetic:input:evaluation#fillet";
    wire["model"]["features"]
        .as_array_mut()
        .unwrap()
        .push(json!({
            "id":common::feature_id(3),"ordinal":2,"name":"Corner round","suppressed":false,
            "definition":{"kind":"operation","value":{"kind":"fillet","value":{
                "groups":[{"edges":{"kind":"historical","value":{"state":state,"edges":[edge]}},
                    "radius":{"kind":"constant","radius":1.0}}]
            }}},"source_properties":{"tangent_propagation":"off"},"outputs":[]
        }));
    wire["model"]["feature_input_topologies"] = json!([{
        "id":state,"input_of":common::feature_id(3),"bodies":[wire["geometry"]["bodies"][0]["id"]],
        "edges":[edge],"faces":["synthetic:input:face#front","synthetic:input:face#left"],
        "edge_geometry":[{"edge":edge,"interior":{"x":0.0,"y":0.0,"z":1.0},
            "start":{"x":0.0,"y":0.0,"z":0.0},"end":{"x":0.0,"y":0.0,"z":2.0},
            "tangent":{"x":0.0,"y":0.0,"z":1.0},"supports":[],
            "faces":["synthetic:input:face#front","synthetic:input:face#left"]}],
        "face_geometry":[],"face_owners":[],"vertices":[],"body_writers":[]
    }]);
    *model.ir = common::legacy::from_value(wire).unwrap();
    let projected = dutchman_core::ir_wire::to_value(&model.ir).unwrap();
    let feature = projected["model"]["features"]
        .as_array()
        .unwrap()
        .iter()
        .find(|feature| feature["id"] == common::feature_id(3))
        .unwrap();
    assert_eq!(feature["source_properties"]["tangent_propagation"], "off");
    (model, report)
}

fn write_synthetic(model: &Model, report: &mut Report) -> Value {
    write_synthetic_target(model, report, SolidCraftVersion::default())
}

fn write_synthetic_latest(model: &Model, report: &mut Report) -> Value {
    write_synthetic_target(model, report, SolidCraftVersion::V0_44_0)
}

fn write_synthetic_target(model: &Model, report: &mut Report, target: SolidCraftVersion) -> Value {
    let host = Arc::new(Measurements {
        step: model.source_step.clone().unwrap(),
        calls: Mutex::default(),
        mismatch: "",
    });
    let mut output = Vec::new();
    SolidCraftWriter::new()
        .target_version(Some(target))
        .evaluator(host)
        .write(model, &mut output, report)
        .unwrap();
    document(&output)
}

#[test]
fn onshape_ellipses_and_arcs_reach_the_shared_sketch_writer() {
    let _integration_test = crate::parallel_test();
    for span in [1.0, 4.0] {
        let (model, mut report) = typed_plate(|entities| {
            for (key, range) in [(5, None), (6, Some(span))] {
                let mut curve = json!({"center":{"u":30.0,"v":40.0},
                    "major":[0.0,1.0],"radii":[6.0,2.0]});
                if let Some(end) = range {
                    curve["range"] = json!([0.0, end]);
                }
                let mut entity = common::entity(1, key, json!({"kind":"ellipse","value":curve}));
                entity["construction"] = json!(true);
                entities.push(entity);
            }
        });
        let doc = write_synthetic(&model, &mut report);
        let sketch = doc["features"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["type"] == "sketch")
            .unwrap();
        let curves = sketch["sketch"]["curves"].as_array().unwrap();
        assert!(curves.iter().any(|c| c["type"] == "ellipse"), "{sketch}");
        assert_eq!(
            curves.iter().filter(|c| c["type"] == "conic").count(),
            if span < std::f64::consts::PI { 1 } else { 4 }
        );
        assert!(
            report
                .outcome()
                .unwrap()
                .features
                .iter()
                .all(|f| matches!(f.status, FeatureStatus::Mapped | FeatureStatus::NotNeeded)),
            "{:?}",
            report.losses()
        );
    }
}

fn inch_variables(value: &mut Value) {
    let rows = value["features"].as_array_mut().unwrap();
    rows.truncate(2);
    rows[0]["constraints"][1]["parameters"][1]["expression"] = json!("#stock * (20 / 25.4)");
    rows[1]["parameters"][4]["expression"] = json!("#reach / 12.7");
    rows[1]["parameters"]
        .as_array_mut()
        .unwrap()
        .push(json!({"parameterId":"symmetric","value":true}));
    for (id, name, expression) in [
        ("stock-variable", "stock", "1 inch"),
        ("reach-variable", "reach", "#stock * 1"),
    ] {
        let variable = json!({"featureId":id,"featureType":"assignVariable","parameters":[
            {"parameterId":"mode","value":"ASSIGNED"},{"parameterId":"variableType","value":"LENGTH"},
            {"parameterId":"name","value":name},{"parameterId":"lengthValue","expression":expression}]});
        let at = if name == "stock" { 0 } else { 1 };
        rows.insert(at, variable);
    }
}

#[test]
fn inch_variables_keep_expressions_units_and_drive_dimensions_and_symmetric_depths() {
    let _integration_test = crate::parallel_test();
    let (model, mut report) = typed_parameter_plate(ParameterPlate::Inches);
    let doc = write_synthetic(&model, &mut report);
    let params = doc["params"].as_array().unwrap();
    let stock = params.iter().find(|p| p["name"] == "stock").unwrap();
    assert_eq!(stock["expr"], "1 in");
    assert_eq!(stock["unit"], "in");
    assert_eq!(stock["model"], false);
    let reach = params.iter().find(|p| p["name"] == "reach").unwrap();
    assert_eq!(reach["expr"], "(stock * 1)");
    assert_eq!(reach["unit"], "in");
    let features = doc["features"].as_array().unwrap();
    let sketch = features.iter().find(|f| f["type"] == "sketch").unwrap();
    let dimension = sketch["sketch"]["constraints"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["type"] == "length")
        .unwrap();
    let name = dimension["param"].as_str().unwrap();
    assert_eq!(
        params.iter().find(|p| p["name"] == name).unwrap()["expr"],
        "(stock * (20 / 25.4))"
    );
    let extrude = features.iter().find(|f| f["type"] == "extrude").unwrap();
    let depth = extrude["extent"]["distance"].as_str().unwrap();
    assert_eq!(
        params.iter().find(|p| p["name"] == depth).unwrap()["expr"],
        "(reach / 12.7)"
    );
    assert_eq!(extrude["extent"]["direction"], "symmetric");
    assert_eq!(extrude["extent"]["convention"], "total_distance");
}

#[test]
#[allow(clippy::panic)] // A missing extrude shows the losses.
fn a_start_offset_bound_to_a_parameter_keeps_the_parameter() {
    let _integration_test = crate::parallel_test();
    for (binding, expected) in [("parameter", "reach"), ("negated", "-reach")] {
        let (mut model, mut report) = typed_parameter_plate(ParameterPlate::Inches);
        let mut wire = serde_json::to_value(&model.ir).unwrap();
        wire["design"]["features"][1]["definition"]["operation"]["value"]["origin"] =
            json!({"kind":"offset","value":{"kind":binding,"value":common::parameter_id(2)}});
        *model.ir = dutchman_core::ir_wire::from_value(wire).unwrap();
        let doc = write_synthetic(&model, &mut report);
        let extrude = doc["features"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["type"] == "extrude")
            .unwrap_or_else(|| panic!("{binding}: {:?}", report.losses()));
        assert_eq!(extrude["extent"]["start_offset"], expected);
    }
}

#[test]
#[allow(clippy::panic)] // A missing extrude shows the losses.
fn a_start_offset_bound_to_a_parameter_that_is_zero_keeps_its_name_and_sign() {
    let _integration_test = crate::parallel_test();
    for (binding, expected) in [("parameter", "lift"), ("negated", "-lift")] {
        let (mut model, mut report) = typed_parameter_plate(ParameterPlate::Inches);
        let mut wire = serde_json::to_value(&model.ir).unwrap();
        wire["design"]["parameters"]
            .as_array_mut()
            .unwrap()
            .push(common::parameter(
                5,
                "lift",
                "0 mm",
                "length",
                Some(0.0),
                None,
            ));
        wire["design"]["features"][1]["definition"]["operation"]["value"]["origin"] =
            json!({"kind":"offset","value":{"kind":binding,"value":common::parameter_id(5)}});
        *model.ir = dutchman_core::ir_wire::from_value(wire).unwrap();
        let doc = write_synthetic(&model, &mut report);
        let extrude = doc["features"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["type"] == "extrude")
            .unwrap_or_else(|| panic!("{binding}: {:?}", report.losses()));
        assert_eq!(extrude["extent"]["start_offset"], expected);
    }
}

#[test]
fn design_parameters_survive_a_fallback_with_no_mapped_sketch() {
    let _integration_test = crate::parallel_test();
    let (model, mut report) = typed_parameter_plate(ParameterPlate::UnresolvedSketch);
    let doc = write_synthetic(&model, &mut report);
    assert!(doc["features"]
        .as_array()
        .unwrap()
        .iter()
        .all(|feature| feature["type"] != "sketch"));
    assert_eq!(doc["params"].as_array().unwrap().len(), 2);
    assert!(doc["params"]
        .as_array()
        .unwrap()
        .iter()
        .any(|p| p["name"] == "reach" && p["expr"] == "(stock * 1)"));
    assert!(
        !report
            .losses()
            .iter()
            .any(|l| l.subject == "parameters" && l.detail.contains("non-parametric body")),
        "{:?}",
        report.losses()
    );
}

#[test]
fn unequal_chamfers_keep_a_named_loss_when_the_shared_writer_cannot_prove_them() {
    let _integration_test = crate::parallel_test();
    for form in ["TWO_OFFSETS", "DISTANCE_ANGLE"] {
        let (mut model, mut report) = typed_plate(|_| {});
        let size = if form == "TWO_OFFSETS" {
            json!({"kind":"distances","value":{
                "first":common::lit(json!(0.4)),"second":common::lit(json!(0.8))
            }})
        } else {
            json!({"kind":"distance_angle","value":{
                "distance":common::lit(json!(0.4)),
                "angle":common::lit(json!(std::f64::consts::PI / 6.0))
            }})
        };
        let mut wire = serde_json::to_value(&model.ir).unwrap();
        // No captured input-edge witness is supplied: replay must not guess a pick.
        wire["design"]["features"]
            .as_array_mut()
            .unwrap()
            .push(common::feature(
                3,
                "Chamfer",
                json!({"kind":"chamfer","value":{
                    "sets":[{"edges":{"at":{"kind":"input"},"picks":{"kind":"unread"}},
                        "size":size,"flip":common::lit(json!(false))}],
                    "controls":{"corners":[],"limits":[],"transitions":[]},
                    "native_options":{},"source_settings":{}
                }}),
            ));
        wire["design"]["containers"][0]["value"]["members"]
            .as_array_mut()
            .unwrap()
            .push(json!({"kind":"feature","value":common::feature_id(3)}));
        *model.ir = dutchman_core::ir_wire::from_value(wire).unwrap();
        let doc = write_synthetic(&model, &mut report);
        assert!(doc["features"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["type"] == "import"));
        assert!(
            report
                .outcome()
                .unwrap()
                .features
                .iter()
                .any(|f| f.kind == "chamfer"
                    && f.status == FeatureStatus::Blocked
                    && f.reason.as_deref().is_some_and(|r| !r.is_empty())),
            "{:?}",
            report.outcome()
        );
    }
}

#[test]
fn selected_line_regions_keep_their_extrude_beside_an_unused_ellipse() {
    let _integration_test = crate::parallel_test();
    let (model, mut report) = typed_plate(|entities| {
        entities.push(common::entity(
            1,
            5,
            json!({"kind":"ellipse","value":{
                "center":{"u":40.0,"v":40.0},"major":[1.0,0.0],"radii":[3.0,1.0]
            }}),
        ));
    });
    let doc = write_synthetic(&model, &mut report);
    let sketch = doc["features"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["type"] == "sketch")
        .unwrap();
    assert!(sketch["sketch"]["curves"]
        .as_array()
        .unwrap()
        .iter()
        .any(|c| c["type"] == "ellipse"));
    assert!(
        report
            .outcome()
            .unwrap()
            .features
            .iter()
            .all(|f| f.status == FeatureStatus::Mapped),
        "{:?}",
        report.outcome()
    );
}

#[test]
fn new_synthetic_sketches_and_inch_parameters_replay_against_the_source() {
    let _integration_test = crate::parallel_test();
    let Some(cli) = std::env::var_os(dutchman_solidcraft::CLI_ENV).map(PathBuf::from) else {
        eprintln!("Set SOLIDCRAFT_CLI to replay elliptical sketches and inch parameters");
        return;
    };
    for parameters in [false, true] {
        let (model, mut report) = synthetic_bundle_with_reader(
            "default-plane-regions",
            true,
            |value| {
                if parameters {
                    value["features"][0]["constraints"] = json!([
                        {"entityId":"horizontal","constraintType":"HORIZONTAL","parameters":[
                            {"parameterId":"localFirst","value":"outline.side0"}]},
                        {"entityId":"length","constraintType":"LENGTH","parameters":[
                            {"parameterId":"localFirst","value":"outline.side0"},
                            {"parameterId":"length","expression":"20 mm"}]}
                    ]);
                    inch_variables(value);
                    value["features"][3]["parameters"][4]["expression"] = json!("#reach / 5.08");
                    // Keep this fixture's original 5 mm, one-sided extrusion.
                    value["features"][3]["parameters"]
                        .as_array_mut()
                        .unwrap()
                        .retain(|p| p["parameterId"] != "symmetric");
                } else {
                    let curves = value["features"][0]["entities"].as_array_mut().unwrap();
                    for span in [None, Some(1.0), Some(4.0)] {
                        let mut curve = json!({"btType":"BTMSketchCurve-4","entityId":format!("oval-{span:?}"),"isConstruction":true,
                        "geometry":{"btType":"BTCurveGeometryEllipse-1189","xCenter":0.03,"yCenter":0.04,
                            "xDir":0.0,"yDir":1.0,"radius":0.006,"minorRadius":0.002}});
                        if let Some(span) = span {
                            curve["btType"] = json!("BTMSketchCurveSegment-155");
                            curve["startParam"] = json!(0.0);
                            curve["endParam"] = json!(span);
                        }
                        curves.push(curve);
                    }
                }
            },
        );
        SolidCraftWriter::new()
            .verification(Verification::With(cli.clone()))
            .write(&model, &mut Vec::new(), &mut report)
            .unwrap();
        assert_eq!(
            report.outcome().unwrap().check,
            Check::Verified,
            "{:?}",
            report.losses()
        );
    }
}

/// State the typed plate's extrusion as a thin wall along its drawn curves.
fn neutral_thin(mut model: Model, midplane: bool, flip: bool, second: f64) -> Model {
    let mut wire = serde_json::to_value(&model.ir).unwrap();
    let picks: Vec<Value> = wire["design"]["sketch_entities"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["sketch"] == common::sketch_id(1) && e["construction"] == false)
        .map(|e| json!({"target":{"kind":"sketch_entity","value":e["id"]}}))
        .collect();
    let literal = |v: f64| common::lit(json!(v));
    let thickness = if midplane {
        json!({"kind":"symmetric","value":literal(2.0)})
    } else if second == 0.0 {
        json!({"kind":"one_side","value":{"value":literal(1.0),"side":{"kind":if flip {"inside"} else {"outside"}}}})
    } else {
        json!({"kind":"offsets","value":{"outside":literal(if flip {second} else {1.0}),"inside":literal(if flip {1.0} else {second})}})
    };
    let extrude = &mut wire["design"]["features"][1]["definition"]["operation"]["value"];
    // The thin mapping needs the direction's sense stated, not assumed.
    extrude["direction"]["reversed"] = common::lit(json!(false));
    extrude["profile"] = json!({"at":{"kind":"input"},"picks":{"kind":"named","value":picks}});
    extrude["output"]["body"] = json!({"kind":"thin","thickness":thickness});
    *model.ir = dutchman_core::ir_wire::from_value(wire).unwrap();
    model
}

fn thin_bundle(midplane: bool, flip: bool, second: f64) -> (Model, Report) {
    let (model, report) = typed_plate(|_| {});
    (neutral_thin(model, midplane, flip, second), report)
}

#[test]
fn typed_thin_outputs_write_exact_curves_sides_and_thicknesses() {
    let _integration_test = crate::parallel_test();
    for (midplane, flip, second, side, thickness, thickness2) in [
        (false, false, 0.0, Some("outside"), "1 mm", None),
        (false, true, 0.0, Some("inside"), "1 mm", None),
        (true, false, 0.0, None, "2 mm", None),
        (false, false, 2.0, Some("two_sides"), "2 mm", Some("1 mm")),
    ] {
        let (model, mut report) = thin_bundle(midplane, flip, second);
        let doc = write_synthetic_latest(&model, &mut report);
        let extrude = doc["features"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["type"] == "extrude")
            .unwrap();
        assert_eq!(extrude["thin"]["side"].as_str(), side);
        assert_eq!(extrude["thin"]["thickness"], thickness);
        assert_eq!(extrude["thin"]["thickness2"].as_str(), thickness2);
        assert_eq!(extrude["thin"]["curves"].as_array().unwrap().len(), 4);
        assert!(
            report
                .outcome()
                .unwrap()
                .features
                .iter()
                .all(|f| f.status == FeatureStatus::Mapped),
            "{:?}",
            report.outcome()
        );
    }
}

#[test]
fn typed_one_side_walls_map_every_stated_side_from_the_design_record() {
    let _integration_test = crate::parallel_test();
    // Left and right along the chain are SolidCraft's inside and outside walls.
    for (side, expected) in [
        ("outside", "outside"),
        ("inside", "inside"),
        ("left", "inside"),
        ("right", "outside"),
    ] {
        let (mut model, mut report) = thin_bundle(false, false, 0.0);
        let mut wire = serde_json::to_value(&model.ir).unwrap();
        // The design rows are the only history: no reader's rows supply the wall.
        assert!(wire.pointer("/native/onshape").is_none());
        wire["design"]["features"][1]["definition"]["operation"]["value"]["output"]["body"]
            ["thickness"]["value"]["side"]["kind"] = json!(side);
        *model.ir = dutchman_core::ir_wire::from_value(wire).unwrap();
        let doc = write_synthetic_latest(&model, &mut report);
        let extrude = doc["features"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["type"] == "extrude");
        let thin = &extrude.unwrap()["thin"];
        assert_eq!(thin["side"], expected, "{side}");
        assert_eq!(thin["thickness"], "1 mm");
        assert_eq!(thin["curves"].as_array().unwrap().len(), 4);
    }
}

#[test]
fn thin_outputs_without_profile_curves_are_refused_by_name() {
    let _integration_test = crate::parallel_test();
    // A whole sketch with only construction geometry projects, but cannot supply the
    // thin writer with any profile curves. An empty pick stops at the projection, and the
    // thin writer still names the operand it cannot use.
    let expected = "typed thin extrusion's profile/curves is not supported yet";
    for (whole_sketch, projects) in [(true, true), (false, false)] {
        let (mut model, mut report) = thin_bundle(false, false, 0.0);
        let mut wire = serde_json::to_value(&model.ir).unwrap();
        let profile =
            &mut wire["design"]["features"][1]["definition"]["operation"]["value"]["profile"];
        if whole_sketch {
            *profile = common::whole_sketch(1);
            for entity in wire["design"]["sketch_entities"].as_array_mut().unwrap() {
                entity["construction"] = json!(true);
            }
        } else {
            profile["picks"]["value"] = json!([]);
        }
        *model.ir = dutchman_core::ir_wire::from_value(wire).unwrap();
        let (projected, _) =
            dutchman_core::design_history::project(&model.ir, &mut Report::default()).unwrap();
        assert_eq!(
            projected["features"]
                .as_array()
                .unwrap()
                .iter()
                .any(|f| f["definition"]["value"]["kind"] == "extrude"),
            projects,
            "{expected}"
        );
        let doc = write_synthetic_latest(&model, &mut report);
        assert!(!doc["features"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["type"] == "extrude"));
        assert!(
            report
                .outcome()
                .unwrap()
                .features
                .iter()
                .any(|f| f.reason.as_deref().is_some_and(|r| r.contains(expected))),
            "{expected}: {:?}",
            report.outcome()
        );
        if !projects {
            assert!(report.outcome().unwrap().features.iter().any(|f| f
                .stated
                .as_ref()
                .and_then(|stated| stated.reason.as_deref())
                == Some("its profile is not a named pick")));
        }
    }
}

#[test]
fn thin_outputs_keep_the_final_geometry_for_solidcraft_0_18_2() {
    let _integration_test = crate::parallel_test();
    let (model, mut report) = thin_bundle(false, false, 0.0);
    let mut output = Vec::new();
    SolidCraftWriter::new()
        .verification(Verification::Off)
        .target_version(Some("0.18.2".parse().unwrap()))
        .write(&model, &mut output, &mut report)
        .unwrap();
    assert!(report.outcome().unwrap().features.iter().any(|f| f
        .reason
        .as_deref()
        .is_some_and(|r| r.contains("thin extrudes need SolidCraft"))));
    let doc = document(&output);
    let features = doc["features"].as_array().unwrap();
    assert!(features.iter().any(|f| f["type"] == "import"));
    assert!(!features.iter().any(|f| f["type"] == "extrude"));
}

#[test]
fn thin_circle_walls_replay_with_the_stated_side_and_volume() {
    let _integration_test = crate::parallel_test();
    let Some(cli) = std::env::var_os(dutchman_solidcraft::CLI_ENV).map(PathBuf::from) else {
        eprintln!("Set SOLIDCRAFT_CLI to replay thin circle walls");
        return;
    };
    let evaluator = dutchman_solidcraft::CliEvaluator::new(cli);
    for (midplane, flip, second, area) in [
        (false, false, 0.0, 11.0),
        (false, true, 0.0, 9.0),
        (true, false, 0.0, 20.0),
        (false, false, 2.0, 27.0),
    ] {
        let (model, mut report) = typed_plate(|entities| {
            *entities = vec![common::entity(
                1,
                1,
                json!({"kind":"circle","value":{"center":{"u":0.0,"v":0.0},"radius":5.0}}),
            )];
        });
        let model = neutral_thin(model, midplane, flip, second);
        let host = Arc::new(Measurements {
            step: model.source_step.clone().unwrap(),
            calls: Mutex::default(),
            mismatch: "",
        });
        let mut output = Vec::new();
        SolidCraftWriter::new()
            .target_version(Some(SolidCraftVersion::V0_44_0))
            .evaluator(host)
            .write(&model, &mut output, &mut report)
            .unwrap();
        // The transport double above exercises archive writing; the kernel's
        // independent measurement must match the analytic annulus, not that double.
        let measured = evaluator
            .evaluate(&output, Duration::from_secs(120), "thin-circle")
            .unwrap();
        let bodies = measured["bodies"].as_array().unwrap();
        assert_eq!(bodies.len(), 1, "{measured}");
        let volume = bodies[0]["volume_mm3"].as_f64().unwrap();
        assert!(
            (volume - area * std::f64::consts::PI * 2.0).abs() < 1e-7,
            "{measured}"
        );
    }
}

#[path = "../../../dutchman-core/tests/fixtures/onshape_regions.rs"]
mod region_fixture;

#[test]
fn an_open_divider_is_refused_before_writing_even_without_verification() {
    let _integration_test = crate::parallel_test();
    for divider in ["line", "arc", "coincident"] {
        for verification_off in [false, true] {
            let (model, mut report) =
                synthetic_bundle_named("default-plane-regions", |value| match divider {
                    "arc" => region_fixture::arc_divider(value),
                    "coincident" => region_fixture::coincident_dividers(value),
                    _ => region_fixture::frame(value, true),
                });
            assert!(report
                .losses()
                .iter()
                .any(|l| l.detail.contains("open divider")));
            let mut output = Vec::new();
            let mut writer =
                SolidCraftWriter::new().target_version(Some(SolidCraftVersion::V0_44_0));
            if verification_off {
                writer = writer.verification(Verification::Off);
            } else {
                writer = writer.evaluator(Arc::new(Measurements {
                    step: model.source_step.clone().unwrap(),
                    calls: Mutex::default(),
                    mismatch: "",
                }));
            }
            writer.write(&model, &mut output, &mut report).unwrap();
            let doc = document(&output);
            assert!(doc["features"]
                .as_array()
                .unwrap()
                .iter()
                .all(|f| f["type"] != "extrude"));
            assert!(doc["features"]
                .as_array()
                .unwrap()
                .iter()
                .any(|f| f["type"] == "import"));
            assert_eq!(
                report.outcome().unwrap().features[1].status,
                FeatureStatus::Blocked
            );
        }
    }
}

/// A reference image beside the sketches builds no geometry, so the design is still written
/// as sketches instead of being refused for having no bodies.
#[test]
fn a_reference_image_beside_sketches_keeps_a_design_sketch_only() {
    let _integration_test = crate::parallel_test();
    let (mut model, mut report) = model("plate-fillet");
    model.source_step = None;
    model.ir.geometry = Default::default();
    let mut wire = dutchman_core::ir_wire::to_value(&model.ir).unwrap();
    let features = wire["model"]["features"].as_array_mut().unwrap();
    features.retain(|feature| feature["ordinal"] == 0);
    let mut image = features[0].clone();
    image["id"] = json!("synthetic:test:feature#image");
    image["ordinal"] = json!(1);
    image["name"] = json!("Image");
    image["dependencies"] = json!([]);
    image["outputs"] = json!([]);
    image["definition"] = json!({"kind": "operation", "value": {"kind": "reference_image", "value": {
        "asset": "synthetic:test:asset#image", "visible": true, "mirror_u": false, "mirror_v": false,
        "frame": {"origin": {"x": 0.0, "y": 0.0, "z": 0.0},
            "u_axis": {"x": 1.0, "y": 0.0, "z": 0.0}, "v_axis": {"x": 0.0, "y": 1.0, "z": 0.0}},
        "bounds": [{"u": 10.0, "v": 10.0}, {"u": -10.0, "v": -10.0}]}}});
    features.push(image);
    *model.ir = common::legacy::from_value(wire).unwrap();
    let writer = SolidCraftWriter::new().verification(Verification::Off);
    writer.write(&model, &mut Vec::new(), &mut report).unwrap();
    assert!(
        report
            .result_note()
            .is_some_and(|note| note.contains("only sketches")),
        "{:?}",
        report.result_note()
    );
}

/// A sketch-only design has no source bodies: a replay must run without a feature error and
/// build no body, and one that builds a body or fails says so.
#[test]
fn sketch_only_designs_are_checked_by_a_clean_replay_without_bodies() {
    let _integration_test = crate::parallel_test();
    for (eval, expected) in [
        (json!({"bodies": [], "timeline": []}), "verified"),
        (
            json!({"bodies": [{"volume_mm3": 1.0}], "timeline": []}),
            "differs",
        ),
        (
            json!({"bodies": [], "timeline": [{"name": "Sketch", "error": "unsolved"}]}),
            "refused",
        ),
    ] {
        #[derive(Debug)]
        struct Fixed(Value);
        impl SolidCraftEvaluator for Fixed {
            fn evaluate(&self, _: &[u8], _: Duration, _: &str) -> Result<Value, String> {
                Ok(self.0.clone())
            }
            fn run(
                &self,
                _: &[u8],
                _: &[Value],
                _: Duration,
                _: &str,
            ) -> Result<Vec<Value>, String> {
                Err("not used".to_owned())
            }
        }
        let (model, mut report) = sketch_only_model();
        let writer = SolidCraftWriter::new().evaluator(Arc::new(Fixed(eval)));
        let written = writer.write(&model, &mut Vec::new(), &mut report);
        if expected == "refused" {
            let error = written.unwrap_err().to_string();
            assert!(error.contains("unsolved"), "{error}");
            assert!(
                error.contains("no editable history remains that can open"),
                "{error}"
            );
            continue;
        }
        written.unwrap();
        let check = &report.outcome().unwrap().check;
        match expected {
            "verified" => assert_eq!(check, &Check::Verified),
            _ => assert!(matches!(check, Check::Differs(_)), "{check:?}"),
        }
    }
}

#[test]
fn part_studio_variables_drive_the_sketch_dimension_and_extrude_depth() {
    let _integration_test = crate::parallel_test();
    let (model, mut report) = typed_parameter_plate(ParameterPlate::Millimetres);
    let host = Arc::new(Measurements {
        step: model.source_step.clone().unwrap(),
        calls: Mutex::default(),
        mismatch: "",
    });
    let writer = SolidCraftWriter::new()
        .evaluator(host)
        .target_version(Some(SolidCraftVersion::default()));
    let mut output = Vec::new();
    writer.write(&model, &mut output, &mut report).unwrap();
    let outcome = report.outcome().unwrap();
    assert!(
        outcome
            .features
            .iter()
            .all(|f| matches!(f.status, FeatureStatus::Mapped | FeatureStatus::NotNeeded)),
        "{:?}",
        report.losses()
    );
    assert_eq!(outcome.check, Check::Verified, "{:?}", report.losses());
    let doc = document(&output);
    let params = doc["params"].as_array().unwrap();
    let expr = |name: &str| {
        params.iter().find(|p| p["name"] == name).unwrap()["expr"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    assert_eq!(expr("span"), "20 mm");
    assert_eq!(expr("thick"), "(span / 10)");
    // The extrude distance and the sketch length name parameters that read the variables.
    let features = doc["features"].as_array().unwrap();
    let extrude = features.iter().find(|f| f["type"] == "extrude").unwrap();
    fn find<'a>(v: &'a Value, key: &str) -> Option<&'a Value> {
        match v {
            Value::Object(o) => o.get(key).or_else(|| o.values().find_map(|v| find(v, key))),
            Value::Array(a) => a.iter().find_map(|v| find(v, key)),
            _ => None,
        }
    }
    let depth = find(extrude, "distance").and_then(Value::as_str).unwrap();
    assert_eq!(expr(depth), "thick");
    let sketch = features.iter().find(|f| f["type"] == "sketch").unwrap();
    let driven: Vec<_> = sketch["sketch"]["constraints"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|c| c["param"].as_str())
        .map(expr)
        .collect();
    assert_eq!(driven, ["span"]);
}

// The reference reader is behind the crate's `onshape` feature.
#[cfg(feature = "onshape")]
#[test]
fn derived_design_writes_insert_design_links_and_keeps_boolean_editable() {
    let _integration_test = crate::parallel_test();
    for (target, linked) in [
        ("0.44.0", true),
        ("0.44.1", true),
        ("0.43.0", false),
        ("0.18.2", false),
    ] {
        let (model, mut report) = model("derived");
        let writer = SolidCraftWriter::new()
            .target_version(Some(target.parse().unwrap()))
            .verification(Verification::Off);
        let mut bytes = Vec::new();
        writer.write(&model, &mut bytes, &mut report).unwrap();
        let doc = document(&bytes);
        let combine = doc["features"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["type"] == "combine");
        assert!(combine.is_some(), "{doc:#}\n{:?}", report.losses());
        let combine = combine.unwrap();
        assert_eq!(combine["target"], "Plate");
        assert_eq!(combine["tools"], json!(["Tool"]));
        assert_eq!(combine["operation"], "cut");
        let companions = writer.companion_files(&bytes).unwrap();
        assert_eq!(!companions.is_empty(), linked);
        assert_eq!(doc.get("links").is_some(), linked);
        assert_eq!(
            report
                .losses()
                .iter()
                .any(|loss| loss.code.as_deref() == Some("design/reference.frozen")),
            !linked
        );
        if linked {
            let link = doc["links"].as_object().unwrap().values().next().unwrap();
            assert_eq!(link["path"], companions[0].0);
            assert!(document(&companions[0].1)["features"]
                .as_array()
                .unwrap()
                .iter()
                .any(|f| f["type"] == "extrude"));
            assert_eq!(doc["components"].as_array().unwrap().len(), 1);
            assert_eq!(doc["occurrences"].as_array().unwrap().len(), 1);
        }
    }
}

// The reference reader is behind the crate's `onshape` feature.
#[cfg(feature = "onshape")]
#[test]
fn derived_boolean_requires_captured_results() {
    let _integration_test = crate::parallel_test();
    let (mut source, mut report) = model("derived");
    source
        .ir
        .native
        .namespace_any_mut(cadmpeg_ir::codec_id!("onshape"))
        .arenas_mut()
        .retain(|name, _| name.as_str() != "feature_result_topologies");
    // The design layer carries captured feature results as evaluations.
    source.ir.design.evaluations.clear();
    let mut bytes = Vec::new();
    SolidCraftWriter::new()
        .target_version(Some(SolidCraftVersion::V0_44_0))
        .verification(Verification::Off)
        .write(&source, &mut bytes, &mut report)
        .unwrap();
    assert!(!document(&bytes)["features"]
        .as_array()
        .unwrap()
        .iter()
        .any(|feature| feature["type"] == "combine"));
    assert!(
        report.losses().iter().any(|loss| loss
            .detail
            .contains("a named combine body has no unique earlier stored result")),
        "{report:?}"
    );
}

// The reference reader is behind the crate's `onshape` feature.
#[cfg(feature = "onshape")]
#[test]
fn derived_companion_conversion_losses_are_reported_under_the_insert() {
    let _integration_test = crate::parallel_test();
    let (mut source, mut report) = model("derived");
    let mut wire = dutchman_core::ir_wire::to_value(&source.ir).unwrap();
    // Change the captured typed recipe, rather than the retired native history
    // cache: the companion is rebuilt from its retained design scope.
    let reference_tool = wire["design"]["features"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|feature| {
            feature["name"] == "Tool" && feature["definition"]["operation"]["kind"] == "extrude"
        })
        .unwrap();
    reference_tool["definition"]["operation"] = json!({"kind":"native","value":{
        "kind":"synthetic:unsupported", "native_options":{}, "source_settings":{}
    }});
    *source.ir = dutchman_core::ir_wire::from_value(wire).unwrap();
    let mut bytes = Vec::new();
    SolidCraftWriter::new()
        .target_version(Some(SolidCraftVersion::V0_44_0))
        .verification(Verification::Off)
        .write(&source, &mut bytes, &mut report)
        .unwrap();
    assert!(document(&bytes)["links"].is_object());
    assert!(
        report
            .losses()
            .iter()
            .any(|loss| loss.subject.starts_with("Derived: ") && loss.detail.contains("native")),
        "{:?}",
        report.losses()
    );
}

// The reference reader is behind the crate's `onshape` feature.
#[cfg(feature = "onshape")]
#[test]
fn derived_file_conversion_publishes_companion_and_cli_replays_the_cut() {
    let _integration_test = crate::parallel_test();
    let dir = tempfile::tempdir().unwrap();
    let input = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../dutchman-core/tests/fixtures/onshape-derived.onshape-bundle");
    let output = dir.path().join("result.sc");
    let writer = SolidCraftWriter::new()
        .target_version(Some("0.44.1".parse().unwrap()))
        .verification(Verification::Off);
    dutchman_core::convert(&input, &output, &writer).unwrap();
    let doc = document(&std::fs::read(&output).unwrap());
    let link = doc["links"].as_object().unwrap().values().next().unwrap();
    assert!(dir.path().join(link["path"].as_str().unwrap()).is_file());
    let second = dir.path().join("second.sc");
    dutchman_core::convert(&input, &second, &writer).unwrap();
    assert_eq!(
        document(&std::fs::read(&second).unwrap())["links"],
        doc["links"]
    );
    let companion = dir.path().join(link["path"].as_str().unwrap());
    let saved = std::fs::read(&companion).unwrap();
    std::fs::write(&companion, b"a locally edited companion").unwrap();
    let third = dir.path().join("third.sc");
    let error = dutchman_core::convert(&input, &third, &writer).unwrap_err();
    assert!(matches!(error, dutchman_core::Error::Encode(_)));
    assert!(error.to_string().contains("choose another output folder"));
    assert!(!third.exists());
    assert_eq!(
        std::fs::read(&companion).unwrap(),
        b"a locally edited companion"
    );
    std::fs::write(&companion, saved).unwrap();
    if let Ok(artifact) = std::env::var("DUTCHMAN_DERIVED_ARTIFACT") {
        let artifact = Path::new(&artifact);
        std::fs::create_dir_all(artifact).unwrap();
        for file in std::fs::read_dir(dir.path()).unwrap() {
            let file = file.unwrap();
            std::fs::copy(file.path(), artifact.join(file.file_name())).unwrap();
        }
    }
    let Ok(cli) = std::env::var("SOLIDCRAFT_CLI") else {
        return;
    };
    let version = solidcraft_version(&Verification::With(PathBuf::from(&cli)))
        .unwrap()
        .split_whitespace()
        .find_map(|word| word.parse::<SolidCraftVersion>().ok())
        .unwrap();
    if !VersionGate::LinkedDesign.supported(version) {
        return;
    }
    let evaluation = std::process::Command::new(&cli)
        .arg("eval")
        .arg(&output)
        .output()
        .unwrap();
    assert!(
        evaluation.status.success(),
        "{}",
        String::from_utf8_lossy(&evaluation.stderr)
    );
    let measurements: Value = serde_json::from_slice(&evaluation.stdout).unwrap();
    assert_eq!(
        measurements["bodies"].as_array().unwrap().len(),
        1,
        "{measurements:#}"
    );
    assert!(
        (measurements["bodies"][0]["volume_mm3"].as_f64().unwrap() - 300.).abs() < 0.1,
        "{measurements:#}"
    );
    let replacement = dir.path().join("replacement.json");
    std::fs::write(&replacement,json!([{"command":"solid.box","params":{"length":10,"width":2,"height":4,"corner":[5,2,0],"body_name":"Tool"}}]).to_string()).unwrap();
    let replaced = std::process::Command::new(&cli)
        .arg("run")
        .arg(&replacement)
        .arg("--save")
        .arg(&companion)
        .arg("--quiet")
        .output()
        .unwrap();
    assert!(
        replaced.status.success(),
        "{}",
        String::from_utf8_lossy(&replaced.stderr)
    );
    let update = dir.path().join("update.json");
    std::fs::write(
        &update,
        json!([{"command":"component.update_links","params":{}}]).to_string(),
    )
    .unwrap();
    let refreshed = dir.path().join("refreshed.sc");
    let updated = std::process::Command::new(&cli)
        .arg("run")
        .arg(&update)
        .arg("--in")
        .arg(&output)
        .arg("--save")
        .arg(&refreshed)
        .arg("--results")
        .output()
        .unwrap();
    assert!(
        updated.status.success(),
        "{}",
        String::from_utf8_lossy(&updated.stderr)
    );
    let result: Value = serde_json::from_slice(&updated.stdout).unwrap();
    assert_eq!(result[0]["failed"], json!([]));
    assert_eq!(result[0]["updated"].as_array().unwrap().len(), 1);
    let evaluated = std::process::Command::new(&cli)
        .arg("eval")
        .arg(&refreshed)
        .output()
        .unwrap();
    assert!(
        evaluated.status.success(),
        "{}",
        String::from_utf8_lossy(&evaluated.stderr)
    );
    let measured: Value = serde_json::from_slice(&evaluated.stdout).unwrap();
    assert_eq!(measured["body_count"], 1);
    assert!(
        (measured["total"]["volume_mm3"].as_f64().unwrap() - 360.).abs() < 0.1,
        "{measured:#}"
    );
}

#[test]
fn unresolved_onshape_thin_walls_keep_final_geometry_with_verification_off() {
    let _integration_test = crate::parallel_test();
    for midplane in [false, true] {
        for flip in [false, true] {
            let (model, mut report) = synthetic_bundle(|value| {
                value["features"].as_array_mut().unwrap().truncate(2);
                let params = value["features"][1]["parameters"].as_array_mut().unwrap();
                params
                    .iter_mut()
                    .find(|p| p["parameterId"] == "bodyType")
                    .unwrap()["value"] = json!("THIN");
                params.extend([
                    json!({"parameterId":"midplane","value":midplane}),
                    json!({"parameterId":"flipWall","value":flip}),
                ]);
            });
            // The design layer retains the sketch and the refused operation;
            // absence from this arena was only a legacy reader storage detail.
            assert_eq!(model.ir.design.features.len(), 2);
            assert_eq!(model.ir.design.sketches.len(), 1);
            assert!(report
                .losses()
                .iter()
                .any(|l| l.code.as_deref() == Some("onshape/extrude.thin-not-supported")));
            let doc = write_synthetic_latest(&model, &mut report);
            let outcome = report.outcome().unwrap();
            assert_ne!(outcome.mode, dutchman_core::Mode::History);
            assert!(outcome
                .features
                .iter()
                .any(|feature| feature.status == FeatureStatus::Blocked));
            assert!(!doc["features"]
                .as_array()
                .unwrap()
                .iter()
                .any(|f| f["type"] == "extrude"));
            assert!(doc["features"]
                .as_array()
                .unwrap()
                .iter()
                .any(|f| f["type"] == "import"));
        }
    }
}

/// Writer-only sketch fixture: its input is the design layer, not native reader rows.
fn sketch_only_model() -> (Model, Report) {
    let mut ir = cadmpeg_ir::examples::unit_cube().unwrap();
    ir.geometry = Default::default();
    ir.design = Default::default();
    let base = Model {
        ir: ir.into(),
        fidelity: None,
        name: "Sketch".to_owned(),
        source_file: Some("synthetic.onshape-bundle".to_owned()),
        source_step: None,
        configuration_geometry: Default::default(),
        preview: None,
        linked_copies: Default::default(),
        merge_bodies: false,
        openscad: None,
        assembly: None,
    };
    let model = common::with_design(
        base,
        vec![common::feature(
            1,
            "Sketch",
            json!({"kind":"sketch","value":common::sketch_id(1)}),
        )],
        vec![common::square_sketch(1, 1, 10.0)],
        vec![],
    );
    (model, Report::default())
}
