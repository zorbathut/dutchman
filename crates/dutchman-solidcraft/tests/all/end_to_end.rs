//! A native file converted end to end, checked against SolidCraft's design container layout
//! and a golden copy of the design document.
//!
//! Set `UPDATE_GOLDEN=1` to rewrite the golden file after an intended change.

// Test helpers outside `#[test]` functions are not covered by clippy.toml's test allowances.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};

use dutchman_core::convert;
use dutchman_solidcraft::{SolidCraftWriter, Verification};
use serde_json::Value;
use sha2::{Digest, Sha256};
use zip::{CompressionMethod, ZipArchive};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../dutchman-core/tests/fixtures")
        .join(name)
}

fn golden(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/golden")
        .join(name)
}

fn entry(archive: &mut ZipArchive<Cursor<Vec<u8>>>, name: &str) -> (Vec<u8>, CompressionMethod) {
    let mut file = archive.by_name(name).unwrap();
    let method = file.compression();
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).unwrap();
    (bytes, method)
}

#[test]
fn fusion_unit_cube_becomes_a_solidcraft_import() {
    let _integration_test = crate::parallel_test();
    converts_to_an_import("generated_unit_cube.f3d");
}

#[test]
fn inventor_unit_cube_becomes_a_solidcraft_import() {
    let _integration_test = crate::parallel_test();
    converts_to_an_import("synthetic_cube.ipt");
}

#[test]
fn solidworks_unit_cube_becomes_a_solidcraft_import() {
    let _integration_test = crate::parallel_test();
    converts_to_an_import("solidworks_cube.sldprt");
}

#[test]
fn edrawings_cube_becomes_a_solidcraft_import() {
    let _integration_test = crate::parallel_test();
    // The golden has its own name: `synthetic_cube.document.json` is the Inventor cube's.
    converts_to_a_named_import("synthetic_cube.eprt", "synthetic_cube_eprt");
}

/// An eDrawings assembly carries every part in its one file, so it converts through the
/// components Dutchman reads from a single file, not through part files beside it.
#[test]
fn edrawings_assembly_becomes_solidcraft_components() {
    let _integration_test = crate::parallel_test();
    converts_an_edrawings_assembly("synthetic_assembly", 3);
}

/// The same for an assembly in the dialect SolidWorks writes directly: nested groups, a part
/// of two bodies, a re-used body set and hidden parts.
#[test]
fn solidworks_written_edrawings_assembly_becomes_solidcraft_components() {
    let _integration_test = crate::parallel_test();
    converts_an_edrawings_assembly("synthetic_sw_assembly", 3);
}

fn converts_an_edrawings_assembly(stem: &str, min_occurrences: usize) {
    let dir = std::env::temp_dir().join(format!("dutchman-e2e-asm-{stem}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let output = dir.join(format!("{stem}.solidcraft"));
    let report = convert(
        &fixture(&format!("{stem}.easm")),
        &output,
        &SolidCraftWriter::new().verification(Verification::Off),
    )
    .unwrap();
    for loss in report.losses() {
        println!("{loss}");
    }

    let mut archive = ZipArchive::new(Cursor::new(std::fs::read(&output).unwrap())).unwrap();
    let names: Vec<String> = (0..archive.len())
        .map(|index| {
            archive
                .by_index(index)
                .unwrap()
                .name()
                .unwrap()
                .into_owned()
        })
        .collect();
    assert!(
        names.iter().any(|name| name == "container.json"),
        "{names:?}"
    );
    let (document, _) = entry(&mut archive, "document.json");
    let document: Value = serde_json::from_slice(&document).unwrap();
    assert!(
        document["occurrences"].as_array().unwrap().len() >= min_occurrences,
        "the leaf instances and their groups are placed"
    );

    // Payload names depend on cadmpeg's STEP writer, not on the document.
    let mut pretty = serde_json::to_string_pretty(&document).unwrap() + "\n";
    for (index, blob) in names.iter().filter(|n| n.starts_with("blobs/")).enumerate() {
        pretty = pretty.replace(blob.as_str(), &format!("blobs/<sha256-{index}>.step"));
    }
    let golden = golden(&format!("{stem}.document.json"));
    if std::env::var_os("UPDATE_GOLDEN").is_some() {
        std::fs::write(&golden, &pretty).unwrap();
    }
    let expected = std::fs::read_to_string(&golden).unwrap();
    assert_eq!(
        pretty,
        expected,
        "document.json differs from {}",
        golden.display()
    );
}

/// Converts fixture `file`, which has no history, and checks the result is SolidCraft's
/// import container with a document matching `tests/golden/<stem>.document.json`.
fn converts_to_an_import(file: &str) {
    let stem = file.rsplit_once('.').map_or(file, |(stem, _)| stem);
    converts_to_a_named_import(file, stem);
}

fn converts_to_a_named_import(file: &str, stem: &str) {
    let dir = std::env::temp_dir().join(format!("dutchman-e2e-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let output = dir.join(format!("{stem}.solidcraft"));

    let report = convert(
        &fixture(file),
        &output,
        &SolidCraftWriter::new().verification(Verification::Off),
    )
    .unwrap();
    for loss in report.losses() {
        println!("{loss}");
    }

    let bytes = std::fs::read(&output).unwrap();
    assert!(bytes.starts_with(b"PK\x03\x04"), "a zip container");
    let mut archive = ZipArchive::new(Cursor::new(bytes)).unwrap();

    // The layout SolidCraft writes: the STEP payload, then the document, then the stamp.
    let names: Vec<String> = (0..archive.len())
        .map(|index| {
            archive
                .by_index(index)
                .unwrap()
                .name()
                .unwrap()
                .into_owned()
        })
        .collect();
    assert_eq!(names.len(), 3, "{names:?}");
    let blob = names.first().unwrap().clone();
    assert_eq!(names.get(1..).unwrap(), ["document.json", "container.json"]);

    let (container, method) = entry(&mut archive, "container.json");
    assert_eq!(method, CompressionMethod::Stored);
    assert_eq!(container, br#"{"format":"solidcraft-container/1"}"#);

    let (step, method) = entry(&mut archive, &blob);
    assert_eq!(method, CompressionMethod::Deflated);
    let digest: String = Sha256::digest(&step)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    assert_eq!(blob, format!("blobs/{digest}.step"), "content-addressed");
    let step = String::from_utf8(step).unwrap();
    assert!(step.starts_with("ISO-10303-21;"), "STEP text");
    assert!(step.contains("AUTOMOTIVE_DESIGN"), "AP214");
    assert!(step.contains("MANIFOLD_SOLID_BREP"), "the cube is a solid");
    assert_eq!(step.matches("ADVANCED_FACE(").count(), 6, "six cube faces");

    let (document, method) = entry(&mut archive, "document.json");
    assert_eq!(method, CompressionMethod::Deflated);
    let document: Value = serde_json::from_slice(&document).unwrap();
    let import = document["features"].get(0).unwrap();
    assert_eq!(import["type"], "import");
    assert_eq!(import["step"], "");
    assert_eq!(import["step_blob"], blob.as_str());
    assert_eq!(import["file"], file);

    // The STEP blob's name depends on cadmpeg's STEP writer, not on the document.
    let pretty = (serde_json::to_string_pretty(&document).unwrap() + "\n")
        .replace(blob.as_str(), "blobs/<sha256>.step");
    let golden = golden(&format!("{stem}.document.json"));
    if std::env::var_os("UPDATE_GOLDEN").is_some() {
        std::fs::write(&golden, &pretty).unwrap();
    }
    let expected = std::fs::read_to_string(&golden).unwrap();
    assert_eq!(
        pretty,
        expected,
        "document.json differs from {}",
        golden.display()
    );
}

#[test]
fn fusion_unit_cube_defaults_to_preserving_source_axes() {
    let _integration_test = crate::parallel_test();
    let dir = std::env::temp_dir().join(format!("dutchman-e2e-default-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let output = dir.join("default.solidcraft");
    convert(
        &fixture("generated_unit_cube.f3d"),
        &output,
        &SolidCraftWriter::new().verification(Verification::Off),
    )
    .unwrap();
    let bytes = std::fs::read(&output).unwrap();
    let mut archive = ZipArchive::new(Cursor::new(bytes)).unwrap();
    let (document, _) = entry(&mut archive, "document.json");
    let document: Value = serde_json::from_slice(&document).unwrap();
    assert_eq!(
        document["occurrences"][0]["transform"],
        serde_json::json!([
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ])
    );
}

#[test]
fn fusion_unit_cube_with_stand_up_rotates_to_z_up() {
    let _integration_test = crate::parallel_test();
    let dir = std::env::temp_dir().join(format!("dutchman-e2e-standup-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let output = dir.join("standup.solidcraft");
    convert(
        &fixture("generated_unit_cube.f3d"),
        &output,
        &SolidCraftWriter::new()
            .stand_up(Some(true))
            .verification(Verification::Off),
    )
    .unwrap();
    let bytes = std::fs::read(&output).unwrap();
    let mut archive = ZipArchive::new(Cursor::new(bytes)).unwrap();
    let (document, _) = entry(&mut archive, "document.json");
    let document: Value = serde_json::from_slice(&document).unwrap();
    assert_eq!(
        document["occurrences"][0]["transform"],
        serde_json::json!([
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, -1.0, 0.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ])
    );
}

#[test]
fn solidcraft_shows_every_face_of_each_cube() {
    let _integration_test = crate::parallel_test();
    let Some(cli) = std::env::var_os(dutchman_solidcraft::CLI_ENV).map(PathBuf::from) else {
        eprintln!("skipped: set SOLIDCRAFT_CLI to open the designs in SolidCraft");
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    for file in [
        "generated_unit_cube.f3d",
        "synthetic_cube.ipt",
        "solidworks_cube.sldprt",
        "synthetic_cube.eprt",
    ] {
        let report = convert(
            &fixture(file),
            &dir.path().join("cube.solidcraft"),
            &SolidCraftWriter::new().verification(Verification::With(cli.clone())),
        )
        .unwrap();
        let geometry: Vec<String> = report
            .losses()
            .iter()
            .filter(|loss| loss.subject == "geometry")
            // A file without a second statement of its shape says so; that is no fault.
            .filter(|loss| loss.code.as_deref() != Some("geometry/shape-not-compared"))
            .map(ToString::to_string)
            .collect();
        assert!(geometry.is_empty(), "{file}: {geometry:?}");
    }
}

/// The cube is read whole, and its display mesh shows another body inside it or beside it.
#[test]
fn a_part_smaller_than_its_display_mesh_is_partial() {
    let _integration_test = crate::parallel_test();
    use dutchman_core::{read, Format, Preview, Report, Writer};
    let Some(cli) = std::env::var_os(dutchman_solidcraft::CLI_ENV).map(PathBuf::from) else {
        eprintln!("skipped: set SOLIDCRAFT_CLI to open the designs in SolidCraft");
        return;
    };
    let mut model = read(
        Format::SolidWorksPart,
        &fixture("solidworks_cube.sldprt"),
        &mut Report::default(),
    )
    .unwrap();
    let (mut low, mut high) = ([f64::MAX; 3], [f64::MIN; 3]);
    for point in &model.ir.geometry.points {
        let at = point.position().get();
        for (axis, at) in [at.x, at.y, at.z].into_iter().enumerate() {
            low[axis] = low[axis].min(at);
            high[axis] = high[axis].max(at);
        }
    }
    let side = high[0] - low[0];
    let whole = Preview {
        size: [side; 3],
        area: 6.0 * side * side,
        corners: [side; 3],
        apart: 0.0,
    };
    let writer = SolidCraftWriter::new().verification(Verification::With(cli));
    let mut said = |preview: Preview| {
        model.preview = Some(preview);
        let mut report = Report::default();
        let mut bytes = Vec::new();
        writer.write(&model, &mut bytes, &mut report).unwrap();
        assert!(!bytes.is_empty());
        report.incomplete_message()
    };
    assert_eq!(said(whole), None);
    let inside = said(Preview {
        area: 7.5 * side * side,
        ..whole
    })
    .unwrap();
    assert!(
        inside.contains("the preview in the file has an area of"),
        "{inside}"
    );
    let beside = said(Preview {
        size: [side, side, side * 4.0],
        area: 12.0 * side * side,
        ..whole
    })
    .unwrap();
    assert!(
        beside.contains("the preview in the file measures"),
        "{beside}"
    );
}

#[test]
fn interchange_codecs_convert_generated_geometry_through_step() {
    let _integration_test = crate::parallel_test();
    use cadmpeg_ir::codec::write::{target::TargetRequest, EncodeInput};
    use cadmpeg_registry::{build_encoder, Format};
    let dir = tempfile::tempdir().unwrap();
    let mut ir = cadmpeg_ir::examples::unit_cube().unwrap();
    for face in &mut ir.geometry.faces {
        face.name = None;
    }
    for (format, extension) in [(Format::Step, "stp"), (Format::Rhino, "3dm")] {
        let encoder = build_encoder(format);
        let (_, target) = encoder.targets().default().unwrap();
        let plan = encoder
            .plan(
                EncodeInput::new(&ir, None)
                    .with_target(TargetRequest::Explicit(target.id.as_str())),
            )
            .unwrap();
        let mut bytes = Vec::new();
        plan.write_to(&mut bytes).unwrap();
        let input = dir.path().join(format!("cube.{extension}"));
        let output = dir.path().join(format!("{extension}.solidcraft"));
        std::fs::write(&input, bytes).unwrap();
        let report = convert(
            &input,
            &output,
            &SolidCraftWriter::new().verification(Verification::Off),
        )
        .unwrap();
        assert!(output.is_file());
        assert!(!report
            .losses()
            .iter()
            .any(|loss| loss.detail.contains("no solids or surfaces")));
    }
}

#[test]
fn a_step_input_keeps_every_byte_except_its_product_id() {
    let _integration_test = crate::parallel_test();
    use cadmpeg_ir::codec::write::{target::TargetRequest, EncodeInput};
    use cadmpeg_registry::{build_encoder, Format};
    use sha2::Digest;
    use std::io::Read;
    let dir = tempfile::tempdir().unwrap();
    let ir = cadmpeg_ir::examples::unit_cube().unwrap();
    let encoder = build_encoder(Format::Step);
    let (_, target) = encoder.targets().default().unwrap();
    let plan = encoder
        .plan(EncodeInput::new(&ir, None).with_target(TargetRequest::Explicit(target.id.as_str())))
        .unwrap();
    let mut bytes = Vec::new();
    plan.write_to(&mut bytes).unwrap();
    // A comment cadmpeg's own STEP writer would never restate.
    let text = String::from_utf8(bytes).unwrap().replacen(
        "DATA;",
        "/* written by another program */\nDATA;",
        1,
    );
    let input = dir.path().join("cube.step");
    let output = dir.path().join("cube.solidcraft");
    std::fs::write(&input, &text).unwrap();
    let report = convert(
        &input,
        &output,
        &SolidCraftWriter::new().verification(Verification::Off),
    )
    .unwrap();
    assert!(report
        .losses()
        .iter()
        .any(|loss| loss.detail.contains("passed to SolidCraft as it is")));
    // Reading the file reports its own losses; restating it would add the writer's.
    assert!(!report.losses().iter().any(|loss| loss
        .code
        .as_deref()
        .is_some_and(|code| code.starts_with("step/") && !code.starts_with("step/decode."))));
    let mut archive = zip::ZipArchive::new(std::fs::File::open(&output).unwrap()).unwrap();
    // This synthetic cube has one product. Neutralize only its id: the comparison
    // still protects comments, product names, whitespace and all geometry bytes.
    assert_eq!(text.matches("PRODUCT('").count(), 1);
    let (prefix, product) = text.split_once("PRODUCT('").unwrap();
    let (_, remainder) = product.split_once("',").unwrap();
    let expected = format!("{prefix}PRODUCT('root',{remainder}");
    let digest = sha2::Sha256::digest(expected.as_bytes());
    let name = format!(
        "blobs/{}.step",
        digest
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    );
    let mut stored = String::new();
    archive
        .by_name(&name)
        .unwrap()
        .read_to_string(&mut stored)
        .unwrap();
    assert_eq!(stored, expected);
}

const IDENTITY: [[f64; 4]; 4] = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
    [0.0, 0.0, 0.0, 1.0],
];
const STOOD_UP: [[f64; 4]; 4] = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
    [0.0, -1.0, 0.0, 0.0],
    [0.0, 0.0, 0.0, 1.0],
];

/// Converts the unit cube from an export folder whose manifest entry carries `extra`, and
/// gives the written occurrence's transform and the report.
fn from_export(
    extra: Value,
    writer: SolidCraftWriter,
) -> (Value, dutchman_core::Report, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::copy(
        fixture("generated_unit_cube.f3d"),
        dir.path().join("Cube v1.f3d"),
    )
    .unwrap();
    let mut entry = serde_json::json!({
        "id": "urn:x:cube", "name": "Cube", "version": 1,
        "files": [{"path": "Cube v1.f3d"}], "references": [],
    });
    entry
        .as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    std::fs::write(
        dir.path().join("manifest.json"),
        serde_json::to_vec(&serde_json::json!({
            "schema": "cad-export-manifest/1", "entries": [entry]
        }))
        .unwrap(),
    )
    .unwrap();
    let output = dir.path().join("cube.solidcraft");
    let report = convert(&dir.path().join("Cube v1.f3d"), &output, &writer).unwrap();
    let bytes = std::fs::read(&output).unwrap();
    let mut archive = ZipArchive::new(Cursor::new(bytes)).unwrap();
    let (document, _) = entry_of(&mut archive);
    (document["occurrences"][0]["transform"].clone(), report, dir)
}

fn entry_of(archive: &mut ZipArchive<Cursor<Vec<u8>>>) -> (Value, CompressionMethod) {
    let (document, method) = entry(archive, "document.json");
    (serde_json::from_slice(&document).unwrap(), method)
}

fn auto() -> SolidCraftWriter {
    SolidCraftWriter::new().verification(Verification::Off)
}

fn sentence(report: &dutchman_core::Report) -> String {
    report
        .losses()
        .iter()
        .find(|loss| loss.subject == "orientation")
        .map(ToString::to_string)
        .unwrap_or_default()
}

#[test]
fn auto_stands_up_a_design_the_manifest_says_is_y_up() {
    let _integration_test = crate::parallel_test();
    let (transform, report, _dir) = from_export(serde_json::json!({"up_axis": "y"}), auto());
    assert_eq!(transform, serde_json::json!(STOOD_UP));
    let up = report.up_axis().unwrap().json();
    assert_eq!(up["found"], "y");
    assert_eq!(up["origin"], "export_manifest");
    assert_eq!(up["applied"], "stood_up");
    assert!(
        sentence(&report).contains("Stood up: the export says this design is Y-up"),
        "{}",
        sentence(&report)
    );
}

#[test]
fn auto_keeps_the_axes_of_a_z_up_design() {
    let _integration_test = crate::parallel_test();
    let (transform, report, _dir) = from_export(serde_json::json!({"up_axis": "z"}), auto());
    assert_eq!(transform, serde_json::json!(IDENTITY));
    let up = report.up_axis().unwrap().json();
    assert_eq!(
        (up["found"].as_str(), up["applied"].as_str()),
        (Some("z"), Some("kept_axes"))
    );
    assert!(sentence(&report).contains("Kept the file's axes: the export says this design is Z-up"));
}

#[test]
fn auto_keeps_the_axes_when_the_up_axis_is_unknown_and_says_why() {
    let _integration_test = crate::parallel_test();
    let (transform, report, _dir) = from_export(
        serde_json::json!({"up_axis": null, "up_axis_error": "no design settings"}),
        auto(),
    );
    assert_eq!(transform, serde_json::json!(IDENTITY));
    let up = report.up_axis().unwrap().json();
    assert_eq!(up["found"], "unknown");
    assert_eq!(up["reason"], "no design settings");
    assert!(
        sentence(&report).contains("Kept the file's axes: up axis unknown (no design settings)")
    );
    // An older export has no field at all.
    let (transform, report, _dir) = from_export(serde_json::json!({}), auto());
    assert_eq!(transform, serde_json::json!(IDENTITY));
    assert_eq!(report.up_axis().unwrap().json()["found"], "unknown");
    assert!(sentence(&report).contains("Kept the file's axes: up axis unknown"));
}

#[test]
fn explicit_choices_win_over_what_the_export_says() {
    let _integration_test = crate::parallel_test();
    let (transform, report, _dir) = from_export(
        serde_json::json!({"up_axis": "z"}),
        auto().stand_up(Some(true)),
    );
    assert_eq!(transform, serde_json::json!(STOOD_UP));
    assert_eq!(report.up_axis().unwrap().json()["applied"], "stood_up");
    let (transform, report, _dir) = from_export(
        serde_json::json!({"up_axis": "y"}),
        auto().stand_up(Some(false)),
    );
    assert_eq!(transform, serde_json::json!(IDENTITY));
    assert_eq!(report.up_axis().unwrap().json()["applied"], "kept_axes");
    assert_eq!(report.up_axis().unwrap().json()["found"], "y");
}

#[test]
fn a_design_outside_an_export_keeps_its_axes() {
    let _integration_test = crate::parallel_test();
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("cube.f3d");
    std::fs::copy(fixture("generated_unit_cube.f3d"), &input).unwrap();
    let output = dir.path().join("cube.solidcraft");
    let report = convert(&input, &output, &auto()).unwrap();
    let up = report.up_axis().unwrap().json();
    assert_eq!(
        (up["found"].as_str(), up["origin"].as_str()),
        (Some("unknown"), Some("none"))
    );
    assert_eq!(up["applied"], "kept_axes");
}

/// Generated cube only: changing its declared unit deliberately changes its physical size.
#[test]
fn step_input_units_keep_their_size_in_mm() {
    let _integration_test = crate::parallel_test();
    use cadmpeg_ir::codec::write::EncodeInput;
    use cadmpeg_registry::{build_encoder, Format};
    use dutchman_core::{read_bytes, Report};

    let ir = cadmpeg_ir::examples::unit_cube().unwrap();
    let encoder = build_encoder(Format::Step);
    let plan = encoder.plan(EncodeInput::new(&ir, None)).unwrap();
    let mut bytes = Vec::new();
    plan.write_to(&mut bytes).unwrap();
    let original = String::from_utf8(bytes).unwrap();
    assert!(original.contains("SI_UNIT(.MILLI.,.METRE.)"));
    for (name, declaration, extra, expected_mm) in [
        ("millimeter", "SI_UNIT(.MILLI.,.METRE.)", "", 10.0),
        ("meter", "SI_UNIT($,.METRE.)", "", 10000.0),
        (
            "inch",
            "CONVERSION_BASED_UNIT('inch',#900001)",
            "#900000=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.));\n#900001=LENGTH_MEASURE_WITH_UNIT(LENGTH_MEASURE(25.4),#900000);\n",
            254.0,
        ),
        ("no declared unit", "", "", 10.0),
    ] {
        let text = original
            .replace("SI_UNIT(.MILLI.,.METRE.)", declaration)
            .replacen(
                "ENDSEC;\nEND-ISO-10303-21;",
                &format!("{extra}ENDSEC;\nEND-ISO-10303-21;"),
                1,
            );
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("cube.step");
        let output = dir.path().join("cube.sc");
        std::fs::write(&input, &text).unwrap();
        convert(
            &input,
            &output,
            &SolidCraftWriter::new().verification(Verification::Off),
        )
        .unwrap();
        let mut archive = ZipArchive::new(std::fs::File::open(&output).unwrap()).unwrap();
        let blob = archive
            .file_names()
            .filter_map(Result::ok)
            .find(|name| name.ends_with(".step"))
            .unwrap()
            .into_owned();
        let mut payload = Vec::new();
        archive
            .by_name(&blob)
            .unwrap()
            .read_to_end(&mut payload)
            .unwrap();
        let model = read_bytes(
            dutchman_core::Format::Step,
            Path::new("output.step"),
            &payload,
            &mut Report::default(),
        )
        .unwrap();
        let mut low = f64::INFINITY;
        let mut high = f64::NEG_INFINITY;
        for vertex in &model.ir.geometry.vertices {
            let point = model
                .ir
                .geometry
                .points
                .iter()
                .find(|p| p.id == vertex.point)
                .unwrap()
                .position()
                .get();
            low = low.min(point.x);
            high = high.max(point.x);
        }
        assert!(
            (high - low - expected_mm).abs() < 1e-6,
            "{name}: extent {} mm",
            high - low
        );
    }
}
