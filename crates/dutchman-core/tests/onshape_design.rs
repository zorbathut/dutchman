//! Onshape bundles read through cadmpeg's Onshape codec and the design layer. Synthetic bundles
//! only: the fixtures are built by `fixtures/onshape.py`, and the refusal bundle is edited here.
#![cfg(feature = "onshape")]
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use std::io::{Cursor, Read, Write};
use std::path::PathBuf;

use dutchman_core::{read_bytes, Format, Model, Report};
use serde_json::{json, Value};

// JSON responses are constructed in code from the existing synthetic generator's shapes.
// Only the synthetic STEP geometry is reused; no network or fixture generation is needed.
fn fixture(name: &str) -> Vec<u8> {
    let source = include_bytes!("fixtures/onshape-plate-fillet.onshape-bundle");
    let mut archive = zip::ZipArchive::new(Cursor::new(source)).unwrap();
    let mut step = Vec::new();
    archive
        .by_name("partstudios/studio/export.step")
        .unwrap()
        .read_to_end(&mut step)
        .unwrap();
    let mut members: Vec<(&str, Value)> = vec![
        (
            "manifest.json",
            json!({"api_version": "v1", "calls": 0, "document": {"id": "synthetic-document", "microversion": "synthetic-microversion", "name": "onshape-plate-fillet", "workspace_or_version": "w", "wvid": "synthetic-workspace"}, "elements": [{"files": {"bodydetails": "partstudios/studio/bodydetails/index.json", "features": "partstudios/studio/features.json", "step": "partstudios/studio/export.step"}, "id": "studio", "name": "onshape-plate-fillet", "type": "PARTSTUDIO"}], "fetched_at": "2026-11-11T00:00:00Z", "fetcher": "synthetic fixture generator", "schema": "dutchman.onshape-bundle/1"}),
        ),
        (
            "partstudios/studio/features.json",
            json!({"btType": "BTFeatureListResponse-2457", "defaultFeatures": [], "features": [{"btType": "BTMSketch-151", "constraints": [{"btType": "BTMSketchConstraint-2", "constraintType": "HORIZONTAL", "entityId": "horizontal", "parameters": [{"btType": "BTMParameterString-149", "parameterId": "localFirst", "value": "line0"}]}, {"btType": "BTMSketchConstraint-2", "constraintType": "LENGTH", "entityId": "length", "parameters": [{"btType": "BTMParameterString-149", "parameterId": "localFirst", "value": "line0"}, {"btType": "BTMParameterQuantity-147", "expression": "20.0 mm", "parameterId": "length"}]}], "entities": [{"btType": "BTMSketchCurveSegment-155", "endParam": 0.02, "endPointId": "line0.end", "entityId": "line0", "geometry": {"btType": "BTCurveGeometryLine-117", "dirX": 1.0, "dirY": 0.0, "pntX": 0, "pntY": 0}, "startParam": 0, "startPointId": "line0.start"}, {"btType": "BTMSketchCurveSegment-155", "endParam": 0.01, "endPointId": "line1.end", "entityId": "line1", "geometry": {"btType": "BTCurveGeometryLine-117", "dirX": 0.0, "dirY": 1.0, "pntX": 0.02, "pntY": 0}, "startParam": 0, "startPointId": "line1.start"}, {"btType": "BTMSketchCurveSegment-155", "endParam": 0.02, "endPointId": "line2.end", "entityId": "line2", "geometry": {"btType": "BTCurveGeometryLine-117", "dirX": -1.0, "dirY": 0.0, "pntX": 0.02, "pntY": 0.01}, "startParam": 0, "startPointId": "line2.start"}, {"btType": "BTMSketchCurveSegment-155", "endParam": 0.01, "endPointId": "line3.end", "entityId": "line3", "geometry": {"btType": "BTCurveGeometryLine-117", "dirX": 0.0, "dirY": -1.0, "pntX": 0, "pntY": 0.01}, "startParam": 0, "startPointId": "line3.start"}], "featureId": "Base sketch", "featureType": "newSketch", "name": "Base sketch", "parameters": [{"btType": "BTMParameterQueryList-148", "parameterId": "sketchPlane", "queries": [{"btType": "BTMIndividualCreatedByQuery-137", "featureId": "Top"}]}]}, {"btType": "BTMFeature-134", "featureId": "Plate", "featureType": "extrude", "name": "Plate", "parameters": [{"btType": "BTMParameterEnum-145", "parameterId": "bodyType", "value": "SOLID"}, {"btType": "BTMParameterEnum-145", "parameterId": "operationType", "value": "NEW"}, {"btType": "BTMParameterQueryList-148", "parameterId": "entities", "queries": [{"btType": "BTMIndividualSketchRegionQuery-140", "featureId": "Base sketch"}]}, {"btType": "BTMParameterEnum-145", "parameterId": "endBound", "value": "BLIND"}, {"btType": "BTMParameterQuantity-147", "expression": "2 mm", "parameterId": "depth"}]}, {"btType": "BTMFeature-134", "featureId": "Corner round", "featureType": "fillet", "name": "Corner round", "parameters": [{"btType": "BTMParameterQueryList-148", "parameterId": "entities", "queries": [{"btType": "BTMIndividualQuery-138", "deterministicIds": ["upright"]}]}, {"btType": "BTMParameterQuantity-147", "expression": "1 mm", "parameterId": "radius"}, {"btType": "BTMParameterEnum-145", "parameterId": "crossSection", "value": "CIRCULAR"}]}], "sourceMicroversion": "synthetic-microversion"}),
        ),
        ("partstudios/studio/bodydetails/index.json", json!([2])),
        (
            "partstudios/studio/bodydetails/2.json",
            json!({"bodies": [{"btType": "BTExportModelBody-1272", "edges": [{"btType": "BTExportModelEdge-1782", "curve": {"btType": "BTLineDescription-1559", "direction": {"x": 0.0, "y": 0.0, "z": 1.0}, "origin": {"x": 0, "y": 0, "z": 0}, "type": "LINE"}, "geometry": {"btType": "BTExportModelEdgeGeometry-1125", "endPoint": {"x": 0, "y": 0, "z": 0.002}, "endVector": {"x": 0.0, "y": 0.0, "z": 1.0}, "length": 0.002, "midPoint": {"x": 0.0, "y": 0.0, "z": 0.001}, "startPoint": {"x": 0, "y": 0, "z": 0}, "startVector": {"x": 0.0, "y": 0.0, "z": 1.0}}, "id": "upright", "vertices": []}], "faces": [], "id": "body", "type": "SOLID", "vertices": []}], "btType": "BTExportModelBodiesResponse-734", "microversionId": {"theId": "synthetic-microversion"}}),
        ),
    ];
    if name == "unsupported" {
        let (_, features) = members
            .iter_mut()
            .find(|(name, _)| name.ends_with("/features.json"))
            .unwrap();
        features["features"].as_array_mut().unwrap().push(json!({
            "btType": "BTMFeature-134", "featureType": "fixtureCustom",
            "featureId": "Custom feature", "name": "Custom feature",
            "parameters": [], "namespace": "synthetic"
        }));
    }
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, value) in members {
        zip.start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(&serde_json::to_vec(&value).unwrap()).unwrap();
    }
    zip.start_file(
        "partstudios/studio/export.step",
        zip::write::SimpleFileOptions::default(),
    )
    .unwrap();
    zip.write_all(&step).unwrap();
    zip.finish().unwrap().into_inner()
}

fn read(bytes: &[u8]) -> (Result<Model, dutchman_core::Error>, Report) {
    let mut report = Report::default();
    let model = read_bytes(
        Format::OnshapeBundle,
        &PathBuf::from("test.onshape-bundle"),
        bytes,
        &mut report,
    );
    (model, report)
}

/// The bundle with the members `drop` names left out and its feature list emptied.
fn without_history(bytes: &[u8], drop: impl Fn(&str) -> bool) -> Vec<u8> {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for i in 0..archive.len() {
        let mut member = archive.by_index(i).unwrap();
        let name = member.name().unwrap().to_string();
        if drop(&name) {
            continue;
        }
        let mut data = Vec::new();
        member.read_to_end(&mut data).unwrap();
        if name.ends_with("/features.json") {
            let mut value: Value = serde_json::from_slice(&data).unwrap();
            value["features"] = Value::Array(Vec::new());
            data = serde_json::to_vec(&value).unwrap();
        }
        zip.start_file(&name, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(&data).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

/// The operation kinds of the design layer's features, in order.
/// `geometry` as JSON with each identity's occurrence prefix (`<scope>@`) removed, so a
/// part read inside an assembly compares with the same part read alone.
fn unscoped_geometry(model: &Model) -> Value {
    fn strip(value: &mut Value) {
        match value {
            Value::String(text) => {
                if let Some((namespace, rest)) = text.split_once(':') {
                    if let Some((_, local)) = rest.split_once('@') {
                        *text = format!("{namespace}:{local}");
                    }
                }
            }
            Value::Array(items) => items.iter_mut().for_each(strip),
            Value::Object(map) => map.values_mut().for_each(strip),
            _ => {}
        }
    }
    let mut value = serde_json::to_value(&model.ir.geometry).unwrap();
    strip(&mut value);
    value
}

fn design_kinds(model: &Model) -> Vec<String> {
    serde_json::to_value(&model.ir.design.features)
        .unwrap()
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|feature| {
            feature
                .pointer("/definition/operation/kind")
                .and_then(Value::as_str)
                .map(str::to_owned)
        })
        .collect()
}

/// A bundle the codec decodes leaves no rows in the in-tree reader's `onshape` namespace.
fn read_by_codec(model: &Model) -> bool {
    model.ir.native.namespace_any("onshape").is_none()
}

fn in_tree_note(report: &Report) -> Option<String> {
    report
        .losses()
        .iter()
        .find(|loss| loss.code.as_deref() == Some("onshape/in-tree-reader"))
        .map(|loss| loss.detail.clone())
}

#[test]
fn sketch_extrude_and_fillet_come_from_the_design_layer() {
    let bundle = fixture("plate-fillet");
    let mut archive = zip::ZipArchive::new(Cursor::new(&bundle)).unwrap();
    let mut exported = String::new();
    archive
        .by_name("partstudios/studio/export.step")
        .unwrap()
        .read_to_string(&mut exported)
        .unwrap();
    let mut report = Report::default();
    let model = dutchman_core::read_onshape_codec(
        PathBuf::from("synthetic.onshape-bundle").as_path(),
        &bundle,
        &mut report,
    );
    let model = model.unwrap();
    assert_eq!(model.source_step.as_deref(), Some(exported.as_str()));
    assert!(read_by_codec(&model), "{:?}", report.losses());
    assert!(in_tree_note(&report).is_none());
    let kinds = design_kinds(&model);
    for kind in ["sketch", "extrude", "fillet"] {
        assert!(kinds.iter().any(|k| k == kind), "{kind} in {kinds:?}");
    }
    assert!(!model.ir.design.sketches.is_empty());
    assert_eq!(model.ir.geometry.bodies.len(), 1);
}

#[test]
fn a_refused_feature_stays_a_native_row_in_the_design_layer() {
    let mut report = Report::default();
    let model = dutchman_core::read_onshape_codec(
        PathBuf::from("synthetic.onshape-bundle").as_path(),
        &fixture("unsupported"),
        &mut report,
    );
    let model = model.unwrap();
    assert!(read_by_codec(&model), "{:?}", report.losses());
    let kinds = design_kinds(&model);
    assert!(kinds.iter().any(|k| k == "extrude"), "{kinds:?}");
    assert!(kinds.iter().any(|k| k == "native"), "{kinds:?}");
    assert_eq!(model.ir.geometry.bodies.len(), 1);
}

#[test]
fn incomplete_history_keeps_the_codec_conversion_view() {
    let bytes = fixture("unsupported");
    let mut codec_report = Report::default();
    let codec = dutchman_core::read_onshape_codec(
        std::path::Path::new("synthetic.onshape-bundle"),
        &bytes,
        &mut codec_report,
    )
    .unwrap();
    let (model, _) = read(&bytes);
    let model = model.unwrap();
    assert_eq!(model.ir.design, codec.ir.design);
    assert!(read_by_codec(&model));
    assert!(cadmpeg_ir::validate_neutral(&model.ir).unwrap().is_ok());
}

#[test]
fn a_bundle_the_codec_refuses_falls_back_to_the_in_tree_reader_with_the_reason() {
    // No history and no final geometry: the codec refuses the intact bundle, and so does the
    // in-tree reader, but only after the report names the codec's reason.
    let bytes = without_history(&fixture("plate-fillet"), |name| {
        name.ends_with("export.step")
    });
    let (result, report) = read(&bytes);
    let note = in_tree_note(&report).expect("the fallback is named in the report");
    assert!(note.contains("no history or final geometry"), "{note}");
    assert!(result.is_err());
}

#[test]
fn a_malformed_bundle_is_not_a_refusal() {
    let (result, report) = read(b"PK\x03\x04 not a bundle");
    assert!(result.is_err());
    assert!(in_tree_note(&report).is_none());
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

/// Build an assembly entirely from the public synthetic Part Studio fixture.
/// Each studio deliberately uses the same STEP bytes and history IDs: file scopes,
/// rather than global body names, must distinguish them.
fn assembly_bundle(missing: bool) -> Vec<u8> {
    assembly_of(&plate("MODEL"), missing)
}

fn assembly_of(source: &[u8], missing: bool) -> Vec<u8> {
    let mut archive = zip::ZipArchive::new(Cursor::new(source)).unwrap();
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let mut put = |name: &str, data: &[u8]| {
        zip.start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(data).unwrap();
    };
    let (single, _) = read(source);
    let single = single.unwrap();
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
    let (single, _) = read(&plate("MODEL"));
    let single = single.unwrap();
    let (model, report) = read(&assembly_bundle(false));
    let model = model.unwrap();
    assert!(read_by_codec(&model), "{:?}", report.losses());
    assert!(in_tree_note(&report).is_none());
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
    for part in &assembly.parts {
        assert_eq!(unscoped_geometry(part), unscoped_geometry(&single));
        assert_eq!(design_kinds(part), design_kinds(&single));
        assert_eq!(part.source_step, single.source_step);
    }
}

#[test]
fn each_part_studio_of_an_assembly_goes_by_its_own_name() {
    for (names, expected) in [
        (
            ["Plate", "Lid"],
            ["Plate (Part Studio)", "Lid (Part Studio)"],
        ),
        (
            ["Plate", "Plate"],
            ["Plate (Part Studio)", "Plate (Part Studio second)"],
        ),
    ] {
        let bytes = changed(&assembly_bundle(false), |path, value| {
            if path == "manifest.json" {
                for (index, name) in names.iter().enumerate() {
                    value["elements"][index]["name"] = json!(name);
                }
            }
        });
        let (model, _) = read(&bytes);
        let model = model.unwrap();
        let mut files: Vec<_> = model
            .assembly
            .as_ref()
            .unwrap()
            .parts
            .iter()
            .filter_map(|part| part.source_file.as_deref())
            .collect();
        files.sort_unstable();
        let mut expected = expected.to_vec();
        expected.sort_unstable();
        assert_eq!(files, expected);
    }
}

#[test]
fn assembly_missing_studio_keeps_the_other_instances_and_reports_loss() {
    let (model, report) = read(&assembly_bundle(true));
    let model = model.unwrap();
    assert!(read_by_codec(&model), "{:?}", report.losses());
    assert!(in_tree_note(&report).is_none());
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
fn assembly_unavailable_external_document_keeps_captured_instances() {
    let bytes = changed(&assembly_bundle(false), |path, value| {
        if path == "assemblies/assembly/definition.json" {
            value["rootAssembly"]["instances"][0]["documentId"] = json!("not-captured-document");
        }
    });
    let (model, report) = read(&bytes);
    let model = model.unwrap();
    assert!(read_by_codec(&model), "{:?}", report.losses());
    assert!(in_tree_note(&report).is_none());
    let assembly = model.assembly.as_ref().unwrap();
    assert_eq!(assembly.placements.len(), 2, "{:?}", report.losses());
    assert_eq!(assembly.left_out.len(), 1);
    assert!(report
        .losses()
        .iter()
        .any(|loss| loss.code.as_deref() == Some("onshape/assembly.reference-unresolved")));
}

/// The assembly with instance `one` taken from the fetched Part Studio of another document. Its
/// export has a comment of its own, so it can't be taken for a local studio's.
fn with_referenced_part(bytes: &[u8]) -> (Vec<u8>, String) {
    let local = changed(bytes, |path, value| {
        if path == "assemblies/assembly/definition.json" {
            let instance = &mut value["rootAssembly"]["instances"][0];
            instance["documentId"] = json!("remote");
            instance["documentVersion"] = json!("v");
            instance["elementId"] = json!("studio");
        } else if path == "manifest.json" {
            value["external_format"] = json!(1);
            value["external"] = json!([{"documentId":"remote", "elementId":"studio",
                "versionId":"v", "configuration":"", "fetched":"external/0"}]);
        }
    });
    let mut step = String::new();
    let mut zip = zip::ZipWriter::new_append(Cursor::new(local.clone())).unwrap();
    let mut archive = zip::ZipArchive::new(Cursor::new(local)).unwrap();
    archive
        .by_name("partstudios/first/export.step")
        .unwrap()
        .read_to_string(&mut step)
        .unwrap();
    let step = step.replacen("HEADER;", "HEADER;\n/* referenced studio */", 1);
    assert!(step.contains("referenced studio"));
    let members = [
        ("features.json", json!({"features":[]}).to_string()),
        (
            "bodydetails.json",
            json!({"bodies":[{"id":"part"}]}).to_string(),
        ),
        ("export.step", step.clone()),
    ];
    for (name, text) in members {
        zip.start_file(
            format!("external/0/{name}"),
            zip::write::SimpleFileOptions::default(),
        )
        .unwrap();
        zip.write_all(text.as_bytes()).unwrap();
    }
    (zip.finish().unwrap().into_inner(), step)
}

#[test]
fn a_part_of_another_document_keeps_that_documents_step_export() {
    let (bytes, step) = with_referenced_part(&assembly_bundle(false));
    let (model, report) = read(&bytes);
    let model = model.unwrap();
    assert!(read_by_codec(&model), "{:?}", report.losses());
    let assembly = model.assembly.as_ref().unwrap();
    assert!(assembly.left_out.is_empty(), "{:?}", report.losses());
    assert_eq!(assembly.placements.len(), 3, "{:?}", report.losses());
    let export = |index: usize| {
        assembly.parts[assembly.placements[index].part]
            .source_step
            .as_deref()
    };
    assert_eq!(export(0), Some(step.as_str()));
    let (single, _) = read(&plate("MODEL"));
    let single = single.unwrap();
    assert!(single.source_step.is_some());
    assert_eq!(export(1), single.source_step.as_deref());
    assert_eq!(export(2), single.source_step.as_deref());
}

/// The first two instances of an assembly bundle, moved into a subassembly.
fn with_subassembly(bytes: &[u8]) -> Vec<u8> {
    changed(bytes, |path, value| {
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
    })
}

/// The index of the root placement that places a sub-assembly, and of the other one.
fn sub_and_leaf(model: &Model) -> (usize, usize) {
    let assembly = model.assembly.as_ref().unwrap();
    assert_eq!(assembly.placements.len(), 2);
    let sub = assembly
        .placements
        .iter()
        .position(|placement| assembly.parts[placement.part].assembly.is_some())
        .unwrap();
    (sub, 1 - sub)
}

/// Stored states after a step leave cadmpeg's rollback evidence incomplete, which is no reason
/// to lose the subassemblies or a history.
#[test]
fn an_assembly_with_stored_states_keeps_its_subassemblies() {
    let studio = fixture("plate-fillet");
    let (single, _) = read(&studio);
    let single = single.unwrap();
    let (model, report) = read(&with_subassembly(&assembly_of(&studio, false)));
    let model = model.unwrap();
    assert!(in_tree_note(&report).is_none(), "{:?}", report.losses());
    let (sub, leaf) = sub_and_leaf(&model);
    let assembly = model.assembly.as_ref().unwrap();
    let inner = assembly.parts[assembly.placements[sub].part]
        .assembly
        .as_ref()
        .unwrap();
    assert_eq!(inner.placements.len(), 2, "{:?}", report.losses());
    let world = |index: usize| {
        dutchman_core::placement::compose(
            &assembly.placements[sub].transform,
            &inner.placements[index].transform,
        )
    };
    for (transform, expected) in [
        (world(0), [0., 0., 0.]),
        (world(1), [40., 20., 3.]),
        (assembly.placements[leaf].transform, [-10., 0., 0.]),
    ] {
        for (row, expected) in transform.iter().zip(expected) {
            assert!((row[3] - expected).abs() < 1e-9, "{transform:?}");
        }
    }
    for part in [
        &inner.parts[inner.placements[0].part],
        &assembly.parts[assembly.placements[leaf].part],
    ] {
        assert_eq!(design_kinds(part), design_kinds(&single));
        assert_eq!(part.source_step, single.source_step);
    }
}

/// A connector on the instance at `path`, `origin` meters in that part, its z axis along the
/// part's z and its x axis along `x`.
fn mated(path: &[&str], origin: [f64; 3], x: [f64; 3]) -> Value {
    let y = [-x[1], x[0], 0.0];
    json!({"matedOccurrence": path, "matedCS": {
        "origin": origin, "xAxis": x, "yAxis": y, "zAxis": [0.0, 0.0, 1.0]}})
}

fn mate(kind: &str, first: Value, second: Value) -> Value {
    json!([{"id": "mate", "featureType": "mate",
        "featureData": {"mateType": kind, "matedEntities": [first, second]}}])
}

/// The assembly with instances `one` and `two` in a subassembly, and `features` in the
/// definition at `pointer`.
fn mated_assembly(pointer: &str, features: &Value) -> Vec<u8> {
    changed(&with_subassembly(&assembly_bundle(false)), |path, value| {
        if path == "assemblies/assembly/definition.json" {
            value.pointer_mut(pointer).unwrap()["features"] = features.clone();
        }
    })
}

#[test]
fn a_mate_inside_a_subassembly_joins_its_two_parts() {
    // `two` is turned a quarter turn about z and sits at (40, 20, 3) mm, so the world origin,
    // where `one` is, is at (-20, 40, -3) mm in it, and world x is its -y.
    let features = mate(
        "FASTENED",
        mated(&["one"], [0.0, 0.0, 0.0], [1.0, 0.0, 0.0]),
        mated(&["two"], [-0.02, 0.04, -0.003], [0.0, -1.0, 0.0]),
    );
    let (model, report) = read(&mated_assembly("/subAssemblies/0", &features));
    let model = model.unwrap();
    let (sub, _) = sub_and_leaf(&model);
    let joints = &model.assembly.as_ref().unwrap().joints;
    assert_eq!(joints.len(), 1, "{:?}", report.losses());
    assert_eq!(joints[0].a, [sub, 0]);
    assert_eq!(joints[0].b, [sub, 1]);
    assert_eq!(joints[0].motion, dutchman_core::Motion::Rigid);
    assert!(!joints[0].suppressed);
}

#[test]
fn a_mate_across_subassemblies_joins_parts_at_different_levels() {
    // `three` sits at (-10, 0, 0) mm, so the world origin is at (10, 0, 0) mm in it.
    let features = mate(
        "REVOLUTE",
        mated(&["sub", "one"], [0.0, 0.0, 0.0], [1.0, 0.0, 0.0]),
        mated(&["three"], [0.01, 0.0, 0.0], [1.0, 0.0, 0.0]),
    );
    let (model, report) = read(&mated_assembly("/rootAssembly", &features));
    let model = model.unwrap();
    let (sub, leaf) = sub_and_leaf(&model);
    let joints = &model.assembly.as_ref().unwrap().joints;
    assert_eq!(joints.len(), 1, "{:?}", report.losses());
    assert_eq!(joints[0].a, [sub, 0]);
    assert_eq!(joints[0].b, [leaf]);
    let dutchman_core::Motion::Revolute { angle, limits } = joints[0].motion else {
        panic!("{:?}", joints[0].motion);
    };
    assert!(angle.abs() < 1e-9, "{angle}");
    assert_eq!(limits, None);
}

/// The design features of the part placed by root placement `index`, as JSON text.
fn features_of(model: &Model, index: usize) -> String {
    let assembly = model.assembly.as_ref().unwrap();
    let part = &assembly.parts[assembly.placements[index].part];
    serde_json::to_string(&part.ir.design.features).unwrap()
}

#[test]
fn a_history_diagnostic_stays_in_the_studio_that_has_it() {
    let bytes = changed(&assembly_bundle(false), |path, value| {
        if path == "partstudios/second/features.json" {
            // Named as a step of the other studio is.
            value["features"].as_array_mut().unwrap().push(json!({
                "btType": "BTMFeature-134", "featureType": "fixtureCustom",
                "featureId": "Custom feature", "name": "Plate",
                "parameters": [], "namespace": "synthetic"
            }));
        }
    });
    let (model, report) = read(&bytes);
    let model = model.unwrap();
    assert!(in_tree_note(&report).is_none());
    assert_eq!(model.assembly.as_ref().unwrap().placements.len(), 3);
    assert!(!features_of(&model, 0).contains("dutchman:projection_refusal"));
    let native = |index: usize| {
        let assembly = model.assembly.as_ref().unwrap();
        design_kinds(&assembly.parts[assembly.placements[index].part])
            .iter()
            .any(|kind| kind == "native")
    };
    assert!(!native(0));
    assert!(native(2));
    let subjects: Vec<_> = report
        .losses()
        .iter()
        .filter(|loss| {
            loss.code
                .as_deref()
                .is_some_and(|code| code.starts_with("onshape/"))
        })
        .filter_map(|loss| loss.detail.rsplit_once("; subject: "))
        .map(|(_, subject)| subject)
        .collect();
    assert!(
        subjects.iter().any(|s| s.starts_with("second: ")),
        "{subjects:?}"
    );
    // No note names a step alone, which would be taken for a step of either studio.
    assert!(
        subjects
            .iter()
            .all(|s| s.starts_with("first: ") || s.starts_with("second: ")),
        "{subjects:?}"
    );
}

#[test]
fn an_option_left_out_in_an_assembly_is_named_and_refuses_its_step() {
    let bytes = changed(&assembly_bundle(false), |path, value| {
        if path == "partstudios/second/features.json" {
            for parameter in value["features"][1]["parameters"].as_array_mut().unwrap() {
                if parameter["parameterId"] == "domain" {
                    parameter["value"] = json!("FLAT");
                }
            }
        }
    });
    let (model, report) = read(&bytes);
    let model = model.unwrap();
    assert!(in_tree_note(&report).is_none(), "{:?}", report.losses());
    let loss = report
        .losses()
        .iter()
        .find(|loss| loss.code.as_deref() == Some("onshape/history.option-not-supported"))
        .unwrap();
    assert_eq!(loss.subject, "second: step \"Plate\"");
    assert!(loss.detail.contains("the option domain"), "{}", loss.detail);
    assert!(!features_of(&model, 0).contains("dutchman:projection_refusal"));
    assert!(features_of(&model, 2).contains("leaves out its option domain"));
}

#[test]
fn assembly_subassembly_placements_keep_saved_world_positions() {
    let bytes = with_subassembly(&assembly_bundle(false));
    let (model, report) = read(&bytes);
    let model = model.unwrap();
    assert!(read_by_codec(&model), "{:?}", report.losses());
    assert!(in_tree_note(&report).is_none());
    let assembly = model.assembly.as_ref().unwrap();
    // cadmpeg keeps the subassembly: the root places it and the leaf part studio, and the
    // subassembly places its two occurrences. Each leaf's world pose is the composition.
    assert_eq!(assembly.placements.len(), 2, "{:?}", report.losses());
    let sub = assembly
        .placements
        .iter()
        .find(|placement| assembly.parts[placement.part].assembly.is_some())
        .unwrap();
    let inner = assembly.parts[sub.part].assembly.as_ref().unwrap();
    assert_eq!(inner.placements.len(), 2, "{:?}", report.losses());
    assert!(assembly
        .placements
        .iter()
        .any(|placement| assembly.parts[placement.part].assembly.is_none()));
    let world = |index: usize| {
        dutchman_core::placement::compose(&sub.transform, &inner.placements[index].transform)
    };
    let first = world(0);
    for (row, expected_row) in first.iter().zip(dutchman_core::placement::IDENTITY) {
        for (actual, expected) in row.iter().zip(expected_row) {
            assert!((actual - expected).abs() < 1e-9, "{first:?}");
        }
    }
    let rotated = world(1);
    assert_eq!(
        [rotated[0][0], rotated[0][1], rotated[1][0], rotated[1][1]],
        [0., -1., 1., 0.]
    );
    for (actual, expected) in [rotated[0][3], rotated[1][3], rotated[2][3]]
        .into_iter()
        .zip([40., 20., 3.])
    {
        assert!((actual - expected).abs() < 1e-9, "{rotated:?}");
    }
}

#[test]
fn onshape_partial_boundary_keeps_codec_history_and_reasons_once() {
    let bytes = fixture("plate-fillet");
    let path = std::path::Path::new("synthetic.onshape-bundle");
    let mut codec_report = Report::default();
    dutchman_core::read_onshape_codec(path, &bytes, &mut codec_report).unwrap();
    assert!(codec_report.losses().iter().any(|loss| {
        loss.code.as_deref() == Some("onshape/history.evaluation-boundary-partial")
    }));
    assert!(codec_report
        .losses()
        .iter()
        .any(|loss| { loss.code.as_deref() == Some("onshape/history.rollback-unread") }));
    let (result, report) = read(&bytes);
    let model = result.unwrap();
    assert!(!model.ir.design.features.is_empty());
    assert!(read_by_codec(&model));
    assert!(in_tree_note(&report).is_none());
    for loss in codec_report.losses().iter().filter(|loss| {
        loss.code.as_deref().is_some_and(|code| {
            code.starts_with("onshape/history.") && code != "onshape/history.not-supported"
        })
    }) {
        assert_eq!(
            report
                .losses()
                .iter()
                .filter(|found| { found.code == loss.code && found.detail == loss.detail })
                .count(),
            1,
            "{loss:?}: {:?}",
            report.losses()
        );
    }
}

/// The features a conversion maps, by name: the model rows of the JSON view.
fn mapped_features(model: &Model) -> Vec<String> {
    let mut report = Report::default();
    let Some((projection, _)) = dutchman_core::design_history::project(&model.ir, &mut report)
    else {
        return Vec::new();
    };
    let mut rows = projection["features"].as_array().unwrap().clone();
    rows.sort_by_key(|row| row["ordinal"].as_u64());
    rows.iter()
        .map(|row| row["name"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn a_cut_history_stops_there_on_the_codec_route() {
    use dutchman_core::parts;
    let (result, _) = read(&fixture("plate-fillet"));
    let model = result.unwrap();
    assert!(read_by_codec(&model));
    let whole = mapped_features(&model);
    assert_eq!(whole.len(), 3, "{whole:?}");
    assert_eq!(parts::history_length(&model), whole.len());
    for number in 0..=whole.len() {
        let cut = parts::stop_at_feature(&model, number).unwrap();
        assert_eq!(mapped_features(&cut), whole[..number]);
        assert_eq!(parts::history_length(&cut), number);
    }
    assert_eq!(
        parts::stop_at_feature(&model, whole.len() + 1).unwrap_err(),
        parts::PastTheEnd {
            number: whole.len() + 1,
            total: whole.len(),
            refused: None,
        }
    );
}

/// The plate with its corner fillet variable: radii of 0.5 mm at the edge's first vertex and
/// 1.5 mm at its second. `edit` changes the fillet record.
fn variable_fillet(smooth: bool, edit: impl Fn(&mut Value)) -> Vec<u8> {
    let vertex = |id: &str, radius: &str| {
        json!({"parameters": [
            {"parameterId": "vertex", "queries": [{"deterministicIds": [id]}]},
            {"parameterId": "vertexRadius", "expression": radius},
            {"parameterId": "vertexFlipAsymmetric", "value": false}]})
    };
    changed(&fixture("plate-fillet"), |path, value| {
        if path.ends_with("/bodydetails/2.json") {
            let body = &mut value["bodies"][0];
            body["vertices"] = json!([
                {"id": "low", "point": {"x": 0.0, "y": 0.0, "z": 0.0}},
                {"id": "high", "point": {"x": 0.0, "y": 0.0, "z": 0.002}}]);
            body["edges"][0]["vertices"] = json!(["low", "high"]);
        }
        if path.ends_with("/features.json") {
            let fillet = &mut value["features"][2];
            fillet["parameters"].as_array_mut().unwrap().extend([
                json!({"parameterId": "isVariable", "value": true}),
                json!({"parameterId": "blendControlType", "value": "RADIUS"}),
                json!({"parameterId": "smoothTransition", "value": smooth}),
                json!({"parameterId": "tangentPropagation", "value": false}),
                // Listed against the edge's direction: the vertices decide, not the order.
                json!({"parameterId": "vertexSettings",
                    "items": [vertex("high", "1.5 mm"), vertex("low", "0.5 mm")]}),
            ]);
            edit(fillet);
        }
    })
}

/// The projected history row called `name`, and whether a note still says that variable
/// fillets are not supported.
fn projected_row(bytes: &[u8], name: &str) -> (Value, bool) {
    let (model, mut report) = read(bytes);
    let model = model.unwrap();
    let (rows, _) = dutchman_core::design_history::project(&model.ir, &mut report).unwrap();
    let row = rows["features"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["name"] == name)
        .unwrap()
        .clone();
    let noted = report
        .losses()
        .iter()
        .any(|loss| loss.detail.contains("isVariable is not supported yet"));
    (row, noted)
}

#[test]
fn a_variable_fillet_keeps_its_radius_at_each_end_and_its_law() {
    for (smooth, law) in [(false, "linear"), (true, "smooth")] {
        let (row, noted) = projected_row(&variable_fillet(smooth, |_| {}), "Corner round");
        assert!(!noted, "{row}");
        let definition = &row["definition"]["value"];
        assert_eq!(definition["kind"], "fillet", "{row}");
        let groups = definition["value"]["groups"].as_array().unwrap();
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0]["radius"]["kind"], "variable");
        let stations = &groups[0]["radius"]["stations"];
        assert_eq!(stations["law"]["kind"], law);
        assert!(
            stations["chain_start"]["vertex"]
                .as_str()
                .is_some_and(|vertex| vertex.ends_with("low")),
            "{stations}"
        );
        let ends: Vec<_> = stations["points"]
            .as_array()
            .unwrap()
            .iter()
            .map(|point| {
                assert_eq!(point["at"]["value"]["along"], json!({"kind": "chain"}));
                (
                    point["at"]["value"]["fraction"].as_f64().unwrap(),
                    point["value"].as_f64().unwrap(),
                )
            })
            .collect();
        assert_eq!(ends, [(0.0, 0.5), (1.0, 1.5)]);
    }
}

#[test]
fn a_variable_fillet_with_an_unread_setting_stays_a_stop() {
    let set = |key: &'static str, value: Value| {
        move |fillet: &mut Value| {
            let rows = fillet["parameters"].as_array_mut().unwrap();
            rows.retain(|row| row["parameterId"] != key);
            rows.push(json!({"parameterId": key, "value": value}));
        }
    };
    for bytes in [
        variable_fillet(false, set("isPartial", json!(true))),
        variable_fillet(false, set("isAsymmetric", json!(true))),
        variable_fillet(false, set("tangentPropagation", json!(true))),
        variable_fillet(false, set("crossSection", json!("CONIC"))),
        // No vertex states a radius, so nothing shows that the radius changes.
        variable_fillet(false, set("vertexSettings", Value::Null)),
    ] {
        let (row, _) = projected_row(&bytes, "Corner round");
        assert_eq!(row["definition"]["value"]["kind"], "native", "{row}");
    }
}

#[test]
fn a_suppressed_variable_fillet_stays_suppressed_and_stops_nothing() {
    let bytes = changed(
        &variable_fillet(false, |fillet| fillet["suppressed"] = json!(true)),
        |path, value| {
            if path.ends_with("/features.json") {
                let features = value["features"].as_array_mut().unwrap();
                let mut later = features[0].clone();
                later["featureId"] = json!("Later sketch");
                later["name"] = json!("Later sketch");
                features.push(later);
            }
        },
    );
    let (row, _) = projected_row(&bytes, "Corner round");
    assert_eq!(row["suppressed"], true, "{row}");
    let (later, _) = projected_row(&bytes, "Later sketch");
    assert_eq!(later["definition"]["value"]["kind"], "sketch", "{later}");
}

/// The plate alone: no step picks edges or faces, so the bundle needs no rollback states and the
/// codec reads its whole history.
fn plate(domain: &str) -> Vec<u8> {
    let mut archive = zip::ZipArchive::new(Cursor::new(fixture("plate-fillet"))).unwrap();
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for i in 0..archive.len() {
        let mut member = archive.by_index(i).unwrap();
        let name = member.name().unwrap().to_string();
        if name.ends_with("/bodydetails/2.json") {
            continue;
        }
        let mut data = Vec::new();
        member.read_to_end(&mut data).unwrap();
        if name.ends_with("/bodydetails/index.json") {
            data = b"[]".to_vec();
        }
        if name.ends_with("/features.json") {
            let mut value: Value = serde_json::from_slice(&data).unwrap();
            let features = value["features"].as_array_mut().unwrap();
            features.truncate(2);
            features[1]["parameters"]
                .as_array_mut()
                .unwrap()
                .push(json!({"parameterId": "domain", "value": domain}));
            data = serde_json::to_vec(&value).unwrap();
        }
        zip.start_file(&name, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(&data).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

#[test]
fn an_option_the_codec_leaves_out_sends_its_history_to_the_in_tree_reader() {
    let (model, report) = read(&plate("MODEL"));
    let model = model.unwrap();
    assert!(read_by_codec(&model), "{:?}", report.losses());
    let (model, report) = read(&plate("FLAT"));
    let model = model.unwrap();
    assert!(!read_by_codec(&model), "{:?}", report.losses());
    for reason in [
        "leaves out the option domain",
        "domain FLAT is not supported yet",
    ] {
        assert!(
            report
                .losses()
                .iter()
                .any(|loss| loss.detail.contains(reason)),
            "{reason}: {:?}",
            report.losses()
        );
    }
}

/// The plate bundle without its fillet, its sketch redrawn as closed rings of lines, in meters,
/// and its extrude taking the whole sketch by the query Onshape stores.
fn with_outlines(rings: &[&[[f64; 2]]]) -> Vec<u8> {
    let mut lines = Vec::new();
    for ring in rings {
        for (start, end) in ring.iter().zip(ring.iter().cycle().skip(1)) {
            let (dx, dy) = (end[0] - start[0], end[1] - start[1]);
            let length = dx.hypot(dy);
            let id = format!("line{}", lines.len());
            lines.push(
                json!({"btType": "BTMSketchCurveSegment-155", "entityId": id,
                "startPointId": format!("{id}.start"), "endPointId": format!("{id}.end"),
                "startParam": 0, "endParam": length,
                "geometry": {"btType": "BTCurveGeometryLine-117", "pntX": start[0],
                    "pntY": start[1], "dirX": dx / length, "dirY": dy / length}}),
            );
        }
    }
    let bytes = fixture("plate-fillet");
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes.as_slice())).unwrap();
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for i in 0..archive.len() {
        let mut member = archive.by_index(i).unwrap();
        let name = member.name().unwrap().to_string();
        let mut data = Vec::new();
        member.read_to_end(&mut data).unwrap();
        if name.ends_with("/features.json") {
            let mut value: Value = serde_json::from_slice(&data).unwrap();
            let features = value["features"].as_array_mut().unwrap();
            features.truncate(2);
            features[0]["constraints"] = json!([]);
            features[0]["entities"] = Value::Array(lines.clone());
            features[1]["parameters"][2]["queries"] = json!([{
                "btType": "BTMIndividualSketchRegionQuery-140", "featureId": "Base sketch",
                "filterInnerLoops": true,
                "queryString": "query = qSketchRegion(id + \"Base sketch\", true);"}]);
            data = serde_json::to_vec(&value).unwrap();
        }
        zip.start_file(&name, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(&data).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

/// The profile of the one extrude of a bundle, or nothing when the extrude is not editable.
fn extruded_profile(bytes: &[u8]) -> Option<Value> {
    let (model, _) = read(bytes);
    let mut report = Report::default();
    let (projection, _) =
        dutchman_core::design_history::project(&model.unwrap().ir, &mut report).unwrap();
    projection["features"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["definition"]["value"]["kind"] == "extrude")
        .map(|row| row["definition"]["value"]["value"]["profile"]["value"].clone())
}

#[test]
fn a_whole_sketch_of_crossing_outlines_stays_editable_and_a_bow_tie_does_not() {
    let first = [[0.0, 0.0], [0.012, 0.0], [0.012, 0.007], [0.0, 0.007]];
    let second = [
        [0.009, 0.003],
        [0.017, 0.003],
        [0.017, 0.015],
        [0.009, 0.015],
    ];
    let profile = extruded_profile(&with_outlines(&[&first, &second])).unwrap();
    assert_eq!(profile["kind"], "sketch", "{profile}");
    let bow_tie = [[0.0, 0.0], [0.01, 0.01], [0.0, 0.01], [0.01, 0.0]];
    assert_eq!(extruded_profile(&with_outlines(&[&bow_tie])), None);
}

/// A plate, then an extrude that ends on the flat face `top` of a round disc. The disc's rims are
/// whole circles, which the bundle stores without end vertices.
fn to_round_face(surface: &Value) -> Vec<u8> {
    let at = |x: f64, y: f64, z: f64| json!({"x": x, "y": y, "z": z});
    let rim = |id: &str, z: f64| {
        json!({"id": id, "vertices": [],
            "curve": {"type": "CIRCLE", "origin": at(0.0, 0.0, z), "radius": 0.007,
                "normal": at(0.0, 0.0, 1.0)},
            "geometry": {"startPoint": at(0.007, 0.0, z), "endPoint": at(0.007, 0.0, z),
                "midPoint": at(-0.007, 0.0, z), "arcSweep": std::f64::consts::TAU}})
    };
    let face = |id: &str, surface: Value, rims: &[&str]| {
        let loops: Vec<Value> = rims
            .iter()
            .map(|rim| {
                json!({"isOuter": rims.len() == 1,
                    "coedges": [{"edgeId": rim, "orientation": true}]})
            })
            .collect();
        json!({"id": id, "orientation": true, "surface": surface, "loops": loops})
    };
    let flat =
        |z: f64| json!({"type": "PLANE", "origin": at(0.0, 0.0, z), "normal": at(0.0, 0.0, 1.0)});
    let round = json!({"type": "CYLINDER", "origin": at(0.0, 0.0, 0.0),
        "axis": at(0.0, 0.0, 1.0), "radius": 0.007});
    changed(&fixture("plate-fillet"), |path, value| {
        if path.ends_with("features.json") {
            value["features"][2] = json!({"btType": "BTMFeature-134", "featureType": "extrude",
                "featureId": "toFace", "name": "To face", "parameters": [
                {"parameterId": "bodyType", "value": "SOLID"},
                {"parameterId": "operationType", "value": "NEW"},
                {"parameterId": "entities", "queries": [
                    {"btType": "BTMIndividualSketchRegionQuery-140", "featureId": "Base sketch"}]},
                {"parameterId": "endBound", "value": "UP_TO_SURFACE"},
                {"parameterId": "endBoundEntityFace", "queries": [
                    {"btType": "BTMIndividualQuery-138", "deterministicIds": ["top"]}]}
            ]});
        }
        if path.ends_with("bodydetails/2.json") {
            let body = &mut value["bodies"][0];
            body["edges"] = json!([rim("low", 0.0), rim("high", 0.013)]);
            body["faces"] = json!([
                face("bottom", flat(0.0), &["low"]),
                face("top", surface.clone(), &["high"]),
                face("side", round.clone(), &["low", "high"])
            ]);
        }
    })
}

#[test]
fn an_extrude_ends_on_a_flat_face_whose_rim_is_a_whole_circle() {
    let run = |surface: &Value| {
        let mut report = Report::default();
        let model = dutchman_core::read_onshape_codec(
            std::path::Path::new("synthetic.onshape-bundle"),
            &to_round_face(surface),
            &mut report,
        )
        .unwrap();
        let wire = dutchman_core::ir_wire::to_value(&model.ir).unwrap();
        let row = wire["model"]["features"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"].as_str().unwrap().ends_with("#toFace"))
            .unwrap()
            .clone();
        (row, format!("{:?}", report.losses()))
    };
    let at = |z: f64| json!({"x": 0.0, "y": 0.0, "z": z});
    let (row, losses) = run(&json!({"type": "PLANE", "origin": at(0.013), "normal": at(1.0)}));
    let end = &row["definition"]["value"]["value"]["extent"]["side"]["termination"];
    assert_eq!(end["kind"], "to_plane", "{losses}");
    assert_eq!(end["plane"]["origin"], at(13.0));
    assert!(
        losses.contains("design-history/plane-limit-fixed"),
        "{losses}"
    );
    // The same end on a curved face has no plane to stop at.
    let (row, losses) = run(
        &json!({"type": "CYLINDER", "origin": at(0.0), "axis": at(1.0),
        "radius": 0.007}),
    );
    assert_eq!(row["definition"]["value"]["kind"], "native");
    assert!(
        losses.contains("extended to a curved (cylinder) surface"),
        "{losses}"
    );
}
