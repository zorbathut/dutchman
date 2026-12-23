//! Construction helper regressions: synthetic design records and CC0 recipes.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use crate::common;

use serde_json::json;
use std::io::{Cursor, Read, Write};
use std::path::Path;

use dutchman_core::{Check, FeatureStatus, Format, Report, Writer};
use dutchman_solidcraft::{SolidCraftWriter, CLI_ENV};
use zip::{write::SimpleFileOptions, ZipArchive, ZipWriter};

fn fixture(name: &str) -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

fn convert(path: &Path) -> Report {
    let mut report = Report::default();
    let model = dutchman_core::read(Format::FreeCadDocument, path, &mut report).unwrap();
    SolidCraftWriter::default()
        .write(&model, &mut Vec::new(), &mut report)
        .unwrap();
    report
}

fn helper_pad(with_point: bool) -> dutchman_core::Model {
    let source = dutchman_core::Model {
        ir: cadmpeg_ir::examples::unit_cube().unwrap().into(),
        fidelity: None,
        name: "Helper and pad".into(),
        source_file: None,
        assembly: None,
        source_step: None,
        configuration_geometry: Default::default(),
        preview: None,
        linked_copies: Default::default(),
        merge_bodies: false,
        openscad: None,
    };
    // A frame is a placement helper in typed design history. Its presence must
    // not flatten a pad, regardless of any former reader's object naming.
    let frame = common::feature(
        1,
        "Coordinate system",
        json!({"kind":"datum","value":{
        "element":{"kind":"frame","value":{"inputs":[],"after":[],"resolved_in":{},
            "resolved":{"origin":common::xyz([0.0;3]),"x_axis":common::xyz([1.0,0.0,0.0]),
                "y_axis":common::xyz([0.0,1.0,0.0]),"z_axis":common::xyz([0.0,0.0,1.0])}}},
        "native_options":{},"source_settings":{}}}),
    );
    let mut model = common::with_design(
        source,
        vec![
            frame,
            common::feature(
                2,
                "Sketch",
                json!({"kind":"sketch","value":common::sketch_id(1)}),
            ),
            common::feature(
                3,
                "Pad",
                common::extrude(1, Some(common::blind(10.0)), common::new_body()),
            ),
        ],
        vec![common::square_sketch(1, 2, 10.0)],
        vec![],
    );
    if with_point {
        let mut wire = serde_json::to_value(&model.ir).unwrap();
        let point = common::feature(
            0,
            "Point",
            json!({"kind":"datum","value":{
            "element":{"kind":"points","value":[{"inputs":[],"after":[],"resolved_in":{},
                "resolved":common::xyz([0.0;3])}]},"native_options":{},"source_settings":{}}}),
        );
        wire["design"]["features"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|row| row["id"] == common::feature_id(1))
            .unwrap()["definition"]["operation"]["value"]["element"]["value"]["inputs"] = json!([{
            "role":{"subject":"whole","relation":{"kind":"coincident"}},
            "reference":{"kind":"picks","value":{"at":{"kind":"input"},
                "picks":{"kind":"named","value":[{"target":{"kind":"datum",
                    "value":{"feature":common::feature_id(0)}}}]}}}
        }]);
        wire["design"]["features"]
            .as_array_mut()
            .unwrap()
            .push(point);
        let root = wire["design"]["scopes"][0]["roots"][0].clone();
        wire["design"]["containers"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|row| row["value"]["id"] == root)
            .unwrap()["value"]["members"]
            .as_array_mut()
            .unwrap()
            .insert(0, json!({"kind":"feature","value":common::feature_id(0)}));
        *model.ir = dutchman_core::ir_wire::from_value(wire).unwrap();
    }
    model
}

#[test]
fn unused_coordinate_system_does_not_flatten_a_pad() {
    let _integration_test = crate::parallel_test();
    let model = helper_pad(false);
    let mut report = Report::default();
    SolidCraftWriter::default()
        .write(&model, &mut Vec::new(), &mut report)
        .unwrap();
    let outcome = report.outcome().unwrap();
    let helper = outcome
        .features
        .iter()
        .find(|f| f.kind == "datum_frame")
        .unwrap();
    // The design layer states a coordinate system as a frame, which builds no geometry.
    assert_eq!(helper.status, FeatureStatus::NotNeeded);
    assert_eq!(
        outcome
            .features
            .iter()
            .find(|feature| feature.name.as_deref() == Some("Pad"))
            .unwrap()
            .status,
        FeatureStatus::Mapped
    );
    assert!(!matches!(outcome.check, Check::Flattened(_)));
    if std::env::var_os(CLI_ENV).is_some() {
        assert_eq!(outcome.check, Check::Verified);
    }
}

#[test]
fn used_point_is_carried_by_the_primitive_it_places() {
    if !Format::FreeCadDocument.can_convert() {
        eprintln!("enable dutchman-core/freecad to run the CC0 helper regression");
        return;
    }
    let report = convert(&fixture("freecad_0_21_2_F14b.FCStd"));
    let helper = report
        .outcome()
        .unwrap()
        .features
        .iter()
        .find(|f| f.kind == "datum_point")
        .unwrap();
    // The design layer states the attached box's resolved frame, so the point is not needed to
    // place it. The point comes after the box in the body's history, so no later feature uses
    // it and the helper is reported as unused.
    assert_eq!(helper.status, FeatureStatus::NotNeeded);
    assert!(report.losses().iter().any(|loss| loss
        .detail
        .contains("helper not converted: nothing uses it")));
}

#[test]
fn a_datum_point_ordered_after_the_features_around_it_builds_nothing() {
    let _integration_test = crate::parallel_test();
    let model = helper_pad(false);
    let mut wire = serde_json::to_value(&model.ir).unwrap();
    wire["design"]["features"]
        .as_array_mut()
        .unwrap()
        .push(common::feature(
            4,
            "Unused point",
            json!({"kind":"datum","value":{
            "element":{"kind":"points","value":[{"inputs":[],"after":[],"resolved_in":{},
                "resolved":common::xyz([0.0;3])}]},"native_options":{},"source_settings":{}}}),
        ));
    let root = wire["design"]["scopes"][0]["roots"][0].clone();
    wire["design"]["containers"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|row| row["value"]["id"] == root)
        .unwrap()["value"]["members"]
        .as_array_mut()
        .unwrap()
        .push(json!({"kind":"feature","value":common::feature_id(4)}));
    let model = dutchman_core::Model {
        ir: dutchman_core::ir_wire::from_value(wire).unwrap().into(),
        ..model
    };
    let mut report = Report::default();
    SolidCraftWriter::new()
        .verification(dutchman_solidcraft::Verification::Off)
        .write(&model, &mut Vec::new(), &mut report)
        .unwrap();
    let helper = report
        .outcome()
        .unwrap()
        .features
        .iter()
        .find(|f| f.kind == "datum_point")
        .unwrap();
    assert_eq!(helper.status, FeatureStatus::NotNeeded);
    assert!(report.losses().iter().any(|loss| loss
        .detail
        .contains("helper not converted: nothing uses it")));
}

#[test]
fn used_subshape_binder_reports_missing_source_geometry() {
    let _integration_test = crate::parallel_test();
    let mut model = helper_pad(false);
    let mut wire = serde_json::to_value(&model.ir).unwrap();
    wire["design"]["features"]
        .as_array_mut()
        .unwrap()
        .push(common::native(
            0,
            "DatumReference",
            "fcstd:PartDesign::SubShapeBinder",
        ));
    let root = wire["design"]["scopes"][0]["roots"][0].clone();
    wire["design"]["containers"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|row| row["value"]["id"] == root)
        .unwrap()["value"]["members"]
        .as_array_mut()
        .unwrap()
        .insert(0, json!({"kind":"feature","value":common::feature_id(0)}));
    wire["design"]["sketches"][0]["plane"]["inputs"] = json!([{
        "role":{"subject":"whole","relation":{"kind":"coincident"}},
        "reference":{"kind":"picks","value":{"at":{"kind":"input"},
            "picks":{"kind":"named","value":[{"target":{"kind":"datum",
                "value":{"feature":common::feature_id(0)}}}]}}}
    }]);
    *model.ir = dutchman_core::ir_wire::from_value(wire).unwrap();
    let projected = dutchman_core::ir_wire::to_value(&model.ir).unwrap();
    let sketch = projected["model"]["features"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == common::feature_id(2))
        .unwrap();
    assert!(sketch["dependencies"]
        .as_array()
        .unwrap()
        .contains(&json!(common::feature_id(0))));
    let mut report = Report::default();
    SolidCraftWriter::default()
        .write(&model, &mut Vec::new(), &mut report)
        .unwrap();
    let helper = report
        .outcome()
        .unwrap()
        .features
        .iter()
        .find(|f| f.name.as_deref() == Some("DatumReference"))
        .unwrap();
    assert_eq!(helper.status, FeatureStatus::Blocked);
    assert!(helper
        .reason
        .as_deref()
        .unwrap()
        .contains("a binder used by a later feature is not mapped yet"));
}

/// The CC0 two-body recipe, with its sub-shape binder read as a plain shape binder.
fn two_body_shape_binder() -> dutchman_core::Model {
    let original = std::fs::read(fixture("freecad_0_21_2_F16b.FCStd")).unwrap();
    let mut archive = ZipArchive::new(Cursor::new(original)).unwrap();
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).unwrap();
        let mut bytes = Vec::new();
        entry.read_to_end(&mut bytes).unwrap();
        if entry.name().unwrap() == "Document.xml" {
            bytes = String::from_utf8(bytes)
                .unwrap()
                .replace("PartDesign::SubShapeBinder", "PartDesign::ShapeBinder")
                .into_bytes();
        }
        writer
            .start_file(entry.name().unwrap(), SimpleFileOptions::default())
            .unwrap();
        writer.write_all(&bytes).unwrap();
    }
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("shape_binder.FCStd");
    std::fs::write(&path, writer.finish().unwrap().into_inner()).unwrap();
    dutchman_core::read(Format::FreeCadDocument, &path, &mut Report::default()).unwrap()
}

#[test]
fn a_two_body_shape_binder_design_keeps_its_editable_history() {
    let _integration_test = crate::parallel_test();
    if !Format::FreeCadDocument.can_convert() {
        eprintln!("enable dutchman-core/freecad to run the CC0 helper regression");
        return;
    }
    let mapping = dutchman_solidcraft::mapped_history_prefix(
        &two_body_shape_binder(),
        &mut Report::default(),
    );
    let Ok(dutchman_solidcraft::HistoryPrefix::Whole(rows)) = mapping.history else {
        panic!("{:?}", mapping.history);
    };
    assert_eq!(
        rows.iter().filter(|row| row["type"] == "extrude").count(),
        2
    );
}

#[test]
fn binder_source_plane_is_carried_in_the_attached_sketch() {
    let _integration_test = crate::parallel_test();
    if !Format::FreeCadDocument.can_convert() {
        eprintln!("enable dutchman-core/freecad to run the CC0 helper regression");
        return;
    }
    let sub_shape = dutchman_core::read(
        Format::FreeCadDocument,
        &fixture("freecad_0_21_2_F16b.FCStd"),
        &mut Report::default(),
    )
    .unwrap();
    for model in [two_body_shape_binder(), sub_shape] {
        let mut report = Report::default();
        let mapping = dutchman_solidcraft::mapped_history(&model, &mut report);
        let attached = mapping
            .features
            .as_ref()
            .unwrap()
            .iter()
            .find(|feature| {
                feature.get("name").and_then(serde_json::Value::as_str) == Some("Sketch001")
            })
            .unwrap();
        assert_eq!(
            attached.pointer("/plane/plane/origin"),
            Some(&serde_json::json!([0.0, 0.0, 20.0]))
        );
        let helper = mapping
            .outcomes
            .iter()
            .find(|f| f.name.as_deref() == Some("DatumReference"))
            .unwrap();
        assert_eq!(helper.status, FeatureStatus::NotNeeded);
        assert!(report.losses().iter().any(|loss| loss
            .detail
            .contains("its source plane is carried by the sketches")));
    }
}

#[test]
fn a_body_inside_a_hidden_part_does_not_add_a_solid() {
    let _integration_test = crate::parallel_test();
    if !Format::FreeCadDocument.can_convert() {
        eprintln!("enable dutchman-core/freecad to run the CC0 helper regression");
        return;
    }
    let original = std::fs::read(fixture("freecad_0_21_2_F16b.FCStd")).unwrap();
    let mut archive = ZipArchive::new(Cursor::new(original)).unwrap();
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).unwrap();
        let mut bytes = Vec::new();
        entry.read_to_end(&mut bytes).unwrap();
        if entry.name().unwrap() == "Document.xml" {
            let text = String::from_utf8(bytes)
                .unwrap()
                .replace("<Objects Count=\"22\"", "<Objects Count=\"23\"")
                .replace("<ObjectData Count=\"22\"", "<ObjectData Count=\"23\"");
            let text = text.replacen("<Object type=", "<ObjectDeps Name=\"HiddenPart\" Count=\"1\"><Dep Name=\"Body\"/></ObjectDeps><Object type=", 1);
            let text = text.replacen(
                "</Objects>",
                "<Object type=\"App::Part\" name=\"HiddenPart\" id=\"1000\"/></Objects>",
                1,
            );
            bytes = text.replacen("</ObjectData>", "<Object name=\"HiddenPart\"><Properties Count=\"2\"><Property name=\"Visibility\" type=\"App::PropertyBool\"><Bool value=\"false\"/></Property><Property name=\"Group\" type=\"App::PropertyLinkList\"><LinkList count=\"1\"><Link value=\"Body\"/></LinkList></Property></Properties></Object></ObjectData>", 1).into_bytes();
        }
        writer
            .start_file(entry.name().unwrap(), SimpleFileOptions::default())
            .unwrap();
        writer.write_all(&bytes).unwrap();
    }
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("hidden_container.FCStd");
    std::fs::write(&path, writer.finish().unwrap().into_inner()).unwrap();
    let model =
        dutchman_core::read(Format::FreeCadDocument, &path, &mut Report::default()).unwrap();
    assert_eq!(model.ir.geometry.bodies.len(), 1);
}

#[test]
fn a_point_used_by_a_resolved_coordinate_system_keeps_history() {
    let _integration_test = crate::parallel_test();
    let model = helper_pad(true);
    let projected = dutchman_core::ir_wire::to_value(&model.ir).unwrap();
    let frame = projected["model"]["features"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == common::feature_id(1))
        .unwrap();
    assert!(frame["dependencies"]
        .as_array()
        .unwrap()
        .contains(&json!(common::feature_id(0))));

    let mut report = Report::default();
    SolidCraftWriter::default()
        .write(&model, &mut Vec::new(), &mut report)
        .unwrap();
    let outcome = report.outcome().unwrap();
    assert_eq!(
        outcome
            .features
            .iter()
            .filter(|f| f.kind == "datum_point")
            .count(),
        1
    );
    assert_eq!(
        outcome
            .features
            .iter()
            .filter(|f| f.kind == "datum_frame")
            .count(),
        1
    );
    assert!(outcome
        .features
        .iter()
        .filter(|f| matches!(f.kind.as_str(), "datum_point" | "datum_frame"))
        .all(|f| f.status == FeatureStatus::NotNeeded));
    assert!(!matches!(outcome.check, Check::Flattened(_)));
    if std::env::var_os(CLI_ENV).is_some() {
        assert_eq!(outcome.check, Check::Verified);
    }
}
