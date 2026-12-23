//! Decoding native files through cadmpeg, on synthetic and public CC0 fixtures.

// Test helpers outside `#[test]` functions are not covered by clippy.toml's test allowances.
#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};

use dutchman_core::{read, read_bytes, Error, Format, Report};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

fn scratch(name: &str, bytes: &[u8]) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("dutchman-decode-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    std::fs::write(&path, bytes).unwrap();
    path
}

#[test]
fn reading_a_files_bytes_gives_the_model_reading_its_path_does() {
    let path = fixture("generated_unit_cube.f3d");
    let from_path = read(Format::FusionArchive, &path, &mut Report::default()).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    let name = Path::new("generated_unit_cube.f3d");
    let from_bytes =
        read_bytes(Format::FusionArchive, name, &bytes, &mut Report::default()).unwrap();

    assert_eq!(from_bytes.name, from_path.name);
    assert_eq!(from_bytes.source_file, from_path.source_file);
    assert_eq!(
        dutchman_core::ir_wire::to_value(&from_bytes.ir).unwrap(),
        dutchman_core::ir_wire::to_value(&from_path.ir).unwrap()
    );

    // A file whose extension names no format Dutchman reads is refused.
    let unknown = Path::new("generated_unit_cube.xyz");
    assert_eq!(Format::from_path(unknown), None);
    assert!(read_bytes(
        Format::UnclassifiedPart,
        unknown,
        &bytes,
        &mut Report::default()
    )
    .is_err());
    // So is one whose contents are another format than its extension says.
    assert!(read_bytes(
        Format::InventorPart,
        Path::new("cube.ipt"),
        &bytes,
        &mut Report::default()
    )
    .is_err());
}

#[test]
fn decodes_a_fusion_unit_cube() {
    let mut report = Report::default();
    let model = read(
        Format::FusionArchive,
        &fixture("generated_unit_cube.f3d"),
        &mut report,
    )
    .unwrap();

    assert_eq!(model.name, "generated_unit_cube");
    assert_eq!(model.ir.geometry.bodies.len(), 1);
    assert_eq!(model.ir.geometry.faces.len(), 6);
    assert!(model.fidelity.is_some());
}

#[test]
fn decodes_an_inventor_unit_cube() {
    let mut report = Report::default();
    let model = read(
        Format::InventorPart,
        &fixture("synthetic_cube.ipt"),
        &mut report,
    )
    .unwrap();

    assert_eq!(model.name, "synthetic_cube");
    assert_eq!(model.source_file.as_deref(), Some("synthetic_cube.ipt"));
    assert_eq!(model.ir.geometry.bodies.len(), 1);
    assert_eq!(model.ir.geometry.faces.len(), 6);
}

// These mutations use only the generated, public synthetic envelope documented in
// fixtures/README.md. No native parsing is performed by Dutchman.
fn assert_incomplete_inventor(bytes: &[u8]) {
    let err = read_bytes(
        Format::InventorPart,
        Path::new("incomplete.ipt"),
        bytes,
        &mut Report::default(),
    )
    .unwrap_err();
    let message = err.to_string();
    assert!(message.contains("looks incomplete"), "{message}");
    assert!(message.contains("save it again"), "{message}");
    assert!(!message.contains("failed unexpectedly"), "{message}");
    // cadmpeg's cause is preserved verbatim; Dutchman's advice must use plain wording.
    let advice = message.split("retry.").next().unwrap();
    assert!(!advice.to_lowercase().contains("invalid"), "{message}");
}

#[test]
fn inventor_truncated_inputs_explain_how_to_save_again() {
    let bytes = std::fs::read(fixture("synthetic_cube.ipt")).unwrap();
    for length in [8, 511, 512, bytes.len() / 2] {
        assert_incomplete_inventor(&bytes[..length]);
    }
}

#[test]
fn inventor_damaged_compound_header_explains_how_to_save_again() {
    let mut bytes = std::fs::read(fixture("synthetic_cube.ipt")).unwrap();
    // Break the CFB byte-order marker while retaining the compound-file signature.
    bytes[28] = 0;
    bytes[29] = 0;
    assert_incomplete_inventor(&bytes);
}

#[test]
fn decodes_an_edrawings_cube() {
    let mut report = Report::default();
    let model = read(
        Format::EdrawingsPart,
        &fixture("synthetic_cube.eprt"),
        &mut report,
    )
    .unwrap();

    assert_eq!(model.name, "synthetic_cube");
    assert_eq!(model.source_file.as_deref(), Some("synthetic_cube.eprt"));
    assert_eq!(model.ir.geometry.bodies.len(), 1);
    assert_eq!(model.ir.geometry.faces.len(), 6);
    assert!(
        model.ir.design.features.is_empty(),
        "eDrawings files carry no history"
    );
    assert!(
        format!("{report:?}").contains("shapes without history"),
        "{report:?}"
    );
}

#[test]
fn decodes_an_edrawings_assembly_from_its_one_file() {
    // Both formats share one codec; the extension tells them apart.
    assert_eq!(Format::EdrawingsPart.codec_id(), Some("edrawings"));
    assert_eq!(Format::EdrawingsAssembly.codec_id(), Some("edrawings"));
    // Its parts are inside the file, not beside it.
    assert!(!Format::EdrawingsAssembly.is_assembly());

    let mut report = Report::default();
    let model = read(
        Format::EdrawingsAssembly,
        &fixture("synthetic_assembly.easm"),
        &mut report,
    )
    .unwrap();

    assert_eq!(model.name, "synthetic_assembly");
    assert_eq!(model.ir.geometry.bodies.len(), 2);
    let assembly = model.assembly.as_ref().unwrap();
    assert!(!assembly.placements.is_empty());
    assert!(assembly.left_out.is_empty(), "{:?}", assembly.left_out);
    assert!(
        format!("{report:?}").contains("shapes without history"),
        "{report:?}"
    );
}

#[test]
fn decodes_a_solidworks_written_edrawings_assembly() {
    let mut report = Report::default();
    let model = read(
        Format::EdrawingsAssembly,
        &fixture("synthetic_sw_assembly.easm"),
        &mut report,
    )
    .unwrap();

    assert_eq!(model.name, "synthetic_sw_assembly");
    assert_eq!(model.ir.geometry.bodies.len(), 5);
    let assembly = model.assembly.as_ref().unwrap();
    assert!(!assembly.placements.is_empty());
    assert!(assembly.left_out.is_empty(), "{:?}", assembly.left_out);
}

#[test]
fn decodes_a_solidworks_unit_cube() {
    let mut report = Report::default();
    let model = read(
        Format::SolidWorksPart,
        &fixture("solidworks_cube.sldprt"),
        &mut report,
    )
    .unwrap();

    assert_eq!(model.name, "solidworks_cube");
    assert_eq!(model.source_file.as_deref(), Some("solidworks_cube.sldprt"));
    assert_eq!(model.ir.geometry.bodies.len(), 1);
    assert_eq!(model.ir.geometry.faces.len(), 6);
    assert!(
        model.ir.design.features.is_empty(),
        "the cube has no history"
    );
    assert!(model.fidelity.is_some(), "the native envelope is retained");
    assert!(
        report
            .losses()
            .iter()
            .any(|loss| loss.code.as_deref() == Some("sldprt/source.dialect-unverified")),
        "cadmpeg's losses are kept: {:?}",
        report.losses()
    );
}

#[test]
fn a_solidworks_file_named_f3d_is_refused() {
    let bytes = std::fs::read(fixture("solidworks_cube.sldprt")).unwrap();
    let path = scratch("renamed.f3d", &bytes);
    let err = read(Format::FusionArchive, &path, &mut Report::default()).unwrap_err();
    assert_eq!(
        err.to_string(),
        "cannot read this design: its contents are SolidWorks part (.sldprt), not Fusion archive \
         (.f3d); rename it to match"
    );
}

#[test]
fn a_fusion_file_named_ipt_is_refused() {
    let bytes = std::fs::read(fixture("generated_unit_cube.f3d")).unwrap();
    let path = scratch("renamed.ipt", &bytes);
    let err = read(Format::InventorPart, &path, &mut Report::default()).unwrap_err();
    assert_eq!(
        err.to_string(),
        "cannot read this design: its contents are Fusion archive (.f3d), not Inventor part \
         (.ipt); rename it to match"
    );
}

#[test]
fn a_file_without_geometry_is_an_error() {
    for (format, file) in [
        (Format::FusionArchive, "container_metadata_only.f3d"),
        (Format::SolidWorksPart, "container_metadata.sldprt"),
    ] {
        let mut report = Report::default();
        let err = read(format, &fixture(file), &mut report).unwrap_err();
        assert!(
            err.to_string().contains("no geometry could be read"),
            "{file}: {err}"
        );
    }
}

#[test]
fn hostile_inputs_are_errors_not_panics() {
    let cube = std::fs::read(fixture("generated_unit_cube.f3d")).unwrap();
    let mut flipped = cube.clone();
    for byte in flipped.iter_mut().skip(64).step_by(97) {
        *byte ^= 0x5a;
    }
    let cases: [(&str, &[u8]); 5] = [
        ("empty.f3d", b""),
        ("text.f3d", b"ISO-10303-21;\nHEADER;\nENDSEC;\n"),
        ("noise.f3d", &[0xff; 4096]),
        ("truncated.f3d", cube.get(..cube.len() / 2).unwrap()),
        ("flipped.f3d", &flipped),
    ];
    for (name, bytes) in cases {
        let path = scratch(name, bytes);
        let mut report = Report::default();
        let result = read(Format::FusionArchive, &path, &mut report);
        // A cut-short archive is read for what it still holds, and says it is incomplete.
        let expected = if name == "truncated.f3d" {
            matches!(result, Err(Error::Decode(_) | Error::EmptyExport(_)))
        } else {
            matches!(result, Err(Error::Decode(_)))
        };
        assert!(expected, "{name}: {result:?}");
    }
}

#[test]
fn solidworks_assemblies_reach_the_reader() {
    assert_eq!(Format::SolidWorksAssembly.codec_id(), Some("sldprt"));
    assert!(Format::SolidWorksAssembly.can_convert());
    let path = scratch("assembly.sldasm", b"anything");
    let err = read(Format::SolidWorksAssembly, &path, &mut Report::default()).unwrap_err();
    assert!(!matches!(err, Error::NotSupportedYet { .. }));
}

#[test]
fn recognizes_all_format_extensions_and_shared_part_contents() {
    // Synthetic signatures only; no vendor files are needed to identify the formats.
    for (name, bytes, expected) in [
        ("x.f3d", b"PK\x03\x04".as_slice(), Format::FusionArchive),
        ("x.f3z", b"PK\x03\x04", Format::FusionMultiDocument),
        ("x.ipt", b"\xd0\xcf\x11\xe0", Format::InventorPart),
        ("x.iam", b"\xd0\xcf\x11\xe0", Format::InventorAssembly),
        ("x.sldprt", b"\xd0\xcf\x11\xe0", Format::SolidWorksPart),
        ("x.sldasm", b"\xd0\xcf\x11\xe0", Format::SolidWorksAssembly),
        ("x.CATPart", b"V5_CFV2", Format::CatiaPart),
        ("creo.prt", b"#UGC:2", Format::CreoPart),
        ("creo.prt.12", b"#UGC:1", Format::CreoPart),
        ("nx.prt", b"SPLMSSTR", Format::NxPart),
        ("nx.prt.3", b"SPLMSSTR", Format::NxPart),
        ("x.eprt", b"PK\x03\x04", Format::EdrawingsPart),
        ("x.easm", b"PK\x03\x04", Format::EdrawingsAssembly),
        ("x.pvz", b"PK\x03\x04", Format::CreoView),
        (
            "x.AD_PRT",
            b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1",
            Format::AlibrePart,
        ),
        (
            "x.AD_SMP",
            b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1",
            Format::AlibrePart,
        ),
        (
            "x.AD_ASM",
            b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1",
            Format::AlibreAssembly,
        ),
        ("x.3dm", b"3D Geometry File Format       80", Format::Rhino),
        ("x.sat", b"700 0 0 0\n", Format::Acis),
        ("x.sab", b"ACIS BinaryFile", Format::Acis),
        ("x.smt", b"700 0 0 0\n", Format::Acis),
        ("x.smb", b"ASM BinaryFile", Format::Acis),
        ("x.step", b"ISO-10303-21;", Format::Step),
        ("x.stp", b"ISO-10303-21;", Format::Step),
        (
            "x.igs",
            b"                                                                        S      1",
            Format::Iges,
        ),
        (
            "x.iges",
            b"                                                                        S      1",
            Format::Iges,
        ),
        ("x.FCStd", b"PK\x03\x04", Format::FreeCadDocument),
        ("unknown.prt", b"unknown", Format::UnclassifiedPart),
        ("unknown.prt.7", b"unknown", Format::UnclassifiedPart),
    ] {
        assert_eq!(
            Format::from_path(&scratch(name, bytes)),
            Some(expected),
            "{name}"
        );
        assert_eq!(
            Format::from_path(&scratch(&name.to_ascii_uppercase(), bytes)),
            Some(expected),
            "{name}"
        );
    }
    assert_eq!(Format::from_path(Path::new("x.txt")), None);
    assert_eq!(Format::from_path(Path::new("x.prt.3.7")), None);
}

#[test]
fn a_numbered_save_strips_one_suffix_and_uses_contents_for_its_program() {
    let path = scratch("bracket.prt.7", b"#UGC:2");
    let (part, revision) = Format::part_revision(&path).unwrap();
    assert_eq!(part.file_name().unwrap(), "bracket.prt");
    assert_eq!(revision, "7");
    assert_eq!(Format::source_extension(&path).as_deref(), Some("prt.7"));
    for (bytes, format, words) in [
        (b"#UGC:2".as_slice(), Format::CreoPart, "reads geometry"),
        (b"SPLMSSTR".as_slice(), Format::NxPart, "reads geometry"),
        (
            b"unknown".as_slice(),
            Format::UnclassifiedPart,
            "recognized, not read yet",
        ),
    ] {
        std::fs::write(&path, bytes).unwrap();
        assert_eq!(Format::from_path(&path), Some(format));
        assert_eq!(
            format.status_for(&path),
            format!("{} .prt.7: {words}", format.family())
        );
    }
    assert!(Format::part_revision(Path::new("bracket.prt.3.7")).is_none());
    assert!(Format::part_revision(Path::new("bracket.prt.x")).is_none());
}

#[test]
fn conversion_requires_geometry_and_an_available_codec() {
    for format in Format::ALL {
        let geometry =
            !matches!(format, Format::UnclassifiedPart | Format::Iges) && !format.is_drawing();
        assert_eq!(format.reads_geometry(), geometry, "{}", format.name());
        assert_eq!(
            format.can_convert(),
            format.is_drawing() || (geometry && format.codec_id().is_some())
        );
    }
}

#[test]
fn published_headlines_are_independent_of_codec_availability() {
    assert_eq!(
        Format::FusionArchive.headline_level().as_deref(),
        Some("L5")
    );
    assert_eq!(
        Format::FreeCadDocument.headline_level().as_deref(),
        Some("L5")
    );
    assert_eq!(Format::Iges.headline_level().as_deref(), Some("L9"));
    assert_eq!(
        Format::SolidWorksAssembly.headline_level(),
        Format::SolidWorksPart.headline_level()
    );
    assert_eq!(Format::UnclassifiedPart.headline_level(), None);
}

#[test]
fn inputs_without_geometry_are_refused_before_decoding() {
    let path = scratch("low-unclassified.prt", b"unknown");
    let err = read(Format::UnclassifiedPart, &path, &mut Report::default()).unwrap_err();
    assert!(matches!(err, Error::NotSupportedYet { .. }));
    assert!(err.to_string().contains("not supported yet"));
}

#[test]
fn creo_parts_reach_the_decoder_and_a_truncated_one_is_an_error() {
    // A signature with no body: Creo is read now, so this gets to cadmpeg's Creo decoder and
    // comes back as an error rather than the old "no geometry yet" refusal or a crash.
    let path = scratch("truncated-creo.prt", b"#UGC:2");
    assert_eq!(Format::from_path(&path), Some(Format::CreoPart));
    assert!(Format::CreoPart.can_convert());
    let err = read(Format::CreoPart, &path, &mut Report::default()).unwrap_err();
    assert!(!matches!(err, Error::NotSupportedYet { .. }), "{err}");
    assert!(!err.to_string().contains("no geometry yet"), "{err}");
}

#[test]
fn nx_parts_reach_the_decoder_and_a_truncated_one_is_an_error() {
    // A signature with no body: NX is read now, so this gets to cadmpeg's NX decoder and
    // comes back as an error rather than the old "no geometry yet" refusal or a crash.
    let path = scratch("truncated-nx.prt", b"SPLMSSTR");
    assert_eq!(Format::from_path(&path), Some(Format::NxPart));
    assert!(Format::NxPart.can_convert());
    let err = read(Format::NxPart, &path, &mut Report::default()).unwrap_err();
    assert!(!matches!(err, Error::NotSupportedYet { .. }), "{err}");
    assert!(!err.to_string().contains("no geometry yet"), "{err}");
}

// Synthetic CATIA signature documented in fixtures/README.md; no design bytes.
const CATIA_HEADER: &[u8] = b"V5_CFV2";

fn assert_incomplete_catpart(bytes: &[u8]) {
    let error = read_bytes(
        Format::CatiaPart,
        Path::new("synthetic.CATPart"),
        bytes,
        &mut Report::default(),
    )
    .unwrap_err();
    let message = error.to_string();
    assert!(matches!(error, Error::Decode(_)), "{message}");
    assert!(message.contains("looks incomplete"), "{message}");
    assert!(message.contains("save it again"), "{message}");
    assert!(
        !message
            .split("Reader detail:")
            .next()
            .unwrap()
            .split("Details:")
            .next()
            .unwrap()
            .to_lowercase()
            .contains("invalid"),
        "{message}"
    );
    assert!(!message.to_lowercase().contains("panic"), "{message}");
}

#[test]
fn catpart_truncated_headers_offer_recovery() {
    for length in 1..=CATIA_HEADER.len() {
        assert_incomplete_catpart(&CATIA_HEADER[..length]);
    }
}

#[test]
fn catpart_damaged_headers_offer_recovery() {
    for offset in 0..CATIA_HEADER.len() {
        let mut bytes = CATIA_HEADER.to_vec();
        bytes[offset] = 0;
        assert_incomplete_catpart(&bytes);
    }
}

#[test]
fn iges_is_recognized_and_refused_before_opening_the_file() {
    for suffix in ["igs", "iges", "IGS", "IGES"] {
        let path = scratch(&format!("refused.{suffix}"), b"not IGES data");
        std::fs::remove_file(&path).unwrap();
        assert_eq!(Format::from_path(&path), Some(Format::Iges));
        assert_eq!(
            Format::Iges.status_for(&path),
            format!("IGES .{suffix}: open it in SolidCraft directly")
        );
        let err = read(Format::Iges, &path, &mut Report::default()).unwrap_err();
        assert!(matches!(
            err,
            Error::NotSupportedYet {
                format: Format::Iges
            }
        ));
        assert_eq!(
            err.to_string(),
            "Dutchman doesn't convert IGES yet: open it in SolidCraft directly (File > Import)."
        );
        assert_eq!(err.upstream(), None);
    }
    assert!(!Format::Iges.can_convert());
    assert!(!Format::supported_names().contains("IGES"));
}

// These inputs exercise Dutchman's public boundary, which refuses IGES before
// decoding. Section/line diagnostics belong in cadmpeg when IGES conversion is enabled.
fn assert_incomplete_iges_is_refused(name: &str, bytes: &[u8]) {
    let path = scratch(name, bytes);
    for result in [
        read(Format::Iges, &path, &mut Report::default()),
        read_bytes(Format::Iges, &path, bytes, &mut Report::default()),
    ] {
        let error = result.unwrap_err();
        assert!(matches!(
            error,
            Error::NotSupportedYet {
                format: Format::Iges
            }
        ));
        assert_eq!(
            error.to_string(),
            "Dutchman doesn't convert IGES yet: open it in SolidCraft directly (File > Import)."
        );
        assert!(!error.to_string().to_lowercase().contains("invalid"));
    }
}

#[test]
fn empty_iges_keeps_the_plain_refusal() {
    assert_incomplete_iges_is_refused("empty.iges", b"");
}

#[test]
fn iges_cut_off_mid_section_keeps_the_plain_refusal() {
    let bytes = format!("{:<72}S{:>7}\n1H,,1H;", "Synthetic start", 1);
    assert_incomplete_iges_is_refused("cut-off.iges", bytes.as_bytes());
}

#[test]
fn iges_directory_past_end_keeps_the_plain_refusal() {
    // The directory points at parameter record 99, but no parameter records follow.
    let bytes = format!(
        "{:<72}S{:>7}\n{:<72}G{:>7}\n{:>8}{:>8}{:56}D{:>7}\n{:>8}{:64}D{:>7}\n",
        "Synthetic start", 1, "1H,,1H;;", 1, 110, 99, "", 1, 110, "", 2
    );
    assert_incomplete_iges_is_refused("directory-past-end.iges", bytes.as_bytes());
}

#[test]
fn progress_counts_successful_documents_and_preserves_read_results() {
    use dutchman_core::{read_with_progress, PartSearch, Progress, Stage};
    use std::sync::Mutex;
    let events = Mutex::new(Vec::new());
    let callback = |event| events.lock().unwrap().push(event);
    let progress = Progress::new(&callback);
    let model = read_with_progress(
        Format::FusionArchive,
        &fixture("generated_unit_cube.f3d"),
        &PartSearch::default(),
        &mut Report::default(),
        Some(&progress),
    )
    .unwrap();
    assert_eq!(model.ir.geometry.bodies.len(), 1);
    let events = events.into_inner().unwrap();
    assert_eq!(events.last().unwrap().designs_read, 1);
    assert_eq!(events.last().unwrap().designs_total, Some(1));
    let decode = events
        .iter()
        .position(|event| event.stage == Stage::Decode)
        .unwrap();
    let project = events
        .iter()
        .position(|event| event.stage == Stage::Project)
        .unwrap();
    assert!(decode < project);
    assert!(events
        .iter()
        .take(project)
        .all(|event| event.designs_read == 0));

    let events = Mutex::new(Vec::new());
    let callback = |event| events.lock().unwrap().push(event);
    let progress = Progress::new(&callback);
    assert!(read_with_progress(
        Format::FusionArchive,
        &fixture("container_metadata_only.f3d"),
        &PartSearch::default(),
        &mut Report::default(),
        Some(&progress),
    )
    .is_err());
    assert!(events
        .lock()
        .unwrap()
        .iter()
        .all(|event| event.designs_read == 0));
}

#[test]
fn solidworks_assembly_resolves_parts_and_keeps_reader_losses() {
    let mut report = Report::default();
    let model = read(
        Format::SolidWorksAssembly,
        &fixture("placed_cubes.sldasm"),
        &mut report,
    )
    .unwrap();
    assert_eq!(
        model
            .ir
            .model
            .product_definitions
            .iter()
            .filter(|definition| definition.is_root())
            .count(),
        1
    );
    // The file is the assembly container, so its components are placed directly.
    let assembly = model.assembly.unwrap();
    assert_eq!(assembly.placements.len(), 2);
    assert_eq!(assembly.parts.len(), 1);
    assert!(assembly.parts[0].assembly.is_none());
    assert_eq!(
        assembly.placements[1].transform,
        [
            [0.0, -1.0, 0.0, 30.0],
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0]
        ]
    );
    for word in ["suppressed", "mirrored"] {
        assert!(
            report
                .losses()
                .iter()
                .any(|loss| loss.detail.to_lowercase().contains(word)),
            "{report:?}"
        );
    }
}

/// FreeCAD saves a feature that failed its last recompute as `Invalid="1"` with its message
/// on the object. The fixture's Fillet (labeled "Edge rounding") has that; its Body is only
/// touched, which is not an error.
#[cfg(feature = "freecad")]
#[test]
fn errors_a_freecad_file_already_had_are_reported_apart_from_losses() {
    let mut report = Report::default();
    read(
        Format::FreeCadDocument,
        &fixture("freecad_preexisting_error.FCStd"),
        &mut report,
    )
    .unwrap();
    let errors = report.source_errors();
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert_eq!(errors[0].name, "Fillet");
    assert_eq!(errors[0].label, "Edge rounding");
    assert_eq!(
        errors[0].message.as_deref(),
        Some("BRep_API: command not done")
    );
    assert_eq!(
        report.source_errors_message().unwrap(),
        "This file already had errors in FreeCAD before converting: Edge rounding (fix them in \
         FreeCAD for a full conversion)."
    );
    assert!(
        report
            .losses()
            .iter()
            .all(|loss| !loss.detail.contains("already had errors")),
        "{report:?}"
    );

    // A file with no failed feature says nothing.
    let mut clean = Report::default();
    read(
        Format::FreeCadDocument,
        &fixture("design_history.FCStd"),
        &mut clean,
    )
    .unwrap();
    assert!(clean.source_errors().is_empty());
    assert_eq!(clean.source_errors_message(), None);
}

#[test]
fn a_step_file_with_a_product_and_no_shapes_says_it_is_an_empty_export() {
    let err = read(
        Format::Step,
        &fixture("empty_export.step"),
        &mut Report::default(),
    )
    .unwrap_err();
    assert!(matches!(err, Error::EmptyExport(_)), "{err}");
    assert_eq!(err.kind(), "decode");
    assert_eq!(err.cause(), Some("empty_export"));
    // Counted as the file's own problem (stage input), not as a reader failure.
    assert_eq!(err.stage(), dutchman_core::Stage::Input);
    assert_eq!(
        err.to_string(),
        "This STEP file contains no shapes: it has a product but no solids, surfaces, or curves, so the program that wrote it exported an empty design. Check the design has bodies, then export it again; mesh bodies are not written to STEP, so turn a design's meshes into solid bodies before exporting (in Fusion: Mesh > Modify > Convert Mesh), or export the mesh as STL and open that in SolidCraft directly."
    );
    assert!(err
        .to_string()
        .starts_with("This STEP file contains no shapes"));
}

#[test]
fn a_step_file_with_only_a_curve_reads_and_is_not_an_empty_export() {
    let text = std::fs::read_to_string(fixture("empty_export.step"))
        .unwrap()
        .replace(
            "#25 = COLOUR_RGB",
            "#26 = CARTESIAN_POINT('',(0.,0.,0.));\n#27 = DIRECTION('',(1.,0.,0.));\n#28 = VECTOR('',#27,1.);\n#29 = LINE('',#26,#28);\n#25 = COLOUR_RGB",
        );
    let path = scratch("with_curve.step", text.as_bytes());
    // A curve is geometry, so the file is read; it is never reported as an empty export.
    if let Err(err) = read(Format::Step, &path, &mut Report::default()) {
        panic!("a STEP file holding a curve must read, got: {err}");
    }
}

fn first(bytes: &[u8], signature: &[u8; 4]) -> usize {
    bytes.windows(4).position(|w| w == signature).unwrap()
}

#[test]
fn a_fusion_file_missing_its_end_record_still_converts_what_it_holds() {
    let cube = std::fs::read(fixture("generated_unit_cube.f3d")).unwrap();
    let cut = &cube[..first(&cube, b"PK\x01\x02")];
    let path = scratch("no_end_record.f3d", cut);
    let mut report = Report::default();
    read(Format::FusionArchive, &path, &mut report).unwrap();
    let loss = report
        .losses()
        .iter()
        .find(|loss| loss.subject == "incomplete-export")
        .unwrap_or_else(|| panic!("the loss is reported: {:?}", report.losses()));
    assert!(loss.detail.contains("ends early"), "{}", loss.detail);
    assert!(
        loss.detail.contains("Re-export it from Fusion"),
        "{}",
        loss.detail
    );
}

#[test]
fn a_fusion_file_cut_before_its_geometry_says_what_is_missing() {
    let cube = std::fs::read(fixture("generated_unit_cube.f3d")).unwrap();
    // The geometry member is the last one written: cut inside it.
    let geometry = cube
        .windows(4)
        .enumerate()
        .filter(|(_, w)| *w == b"PK\x03\x04")
        .map(|(at, _)| at)
        .next_back()
        .unwrap();
    let path = scratch("cut_in_geometry.f3d", &cube[..geometry + 100]);
    let err = read(Format::FusionArchive, &path, &mut Report::default()).unwrap_err();
    assert!(matches!(err, Error::EmptyExport(_)), "{err:?}");
    let message = err.to_string();
    assert!(message.contains("This export is incomplete"), "{message}");
    assert!(message.contains("Breps part is missing"), "{message}");
    assert!(message.contains("ends early"), "{message}");
    assert!(message.contains("File > Export > .f3d"), "{message}");
}

#[test]
fn a_fusion_file_without_its_geometry_member_says_so() {
    let cube = std::fs::read(fixture("design_copy_paste.f3d")).unwrap();
    let mut source = zip::ZipArchive::new(std::io::Cursor::new(cube)).unwrap();
    let mut out = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for index in 0..source.len() {
        let mut member = source.by_index(index).unwrap();
        let name = member.name().unwrap().into_owned();
        if name.contains("Breps.BlobParts/") {
            continue;
        }
        out.start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        std::io::copy(&mut member, &mut out).unwrap();
    }
    let bytes = out.finish().unwrap().into_inner();
    let path = scratch("no_breps.f3d", &bytes);
    let err = read(Format::FusionArchive, &path, &mut Report::default()).unwrap_err();
    assert!(matches!(err, Error::EmptyExport(_)), "{err:?}");
    let message = err.to_string();
    assert!(
        message.starts_with("cannot read this design: no geometry could be read"),
        "{message}"
    );
    assert!(
        message.contains("This export is incomplete: it holds the design's structure"),
        "{message}"
    );
    assert!(message.contains("or send the .f3z"), "{message}");
    assert!(!message.contains("download or copy it again"), "{message}");
}

#[test]
fn solidworks_synthetic_parts_and_assemblies_report_y_up_convention() {
    for (format, name) in [
        (Format::SolidWorksPart, "solidworks_cube.sldprt"),
        (Format::SolidWorksAssembly, "placed_cubes.sldasm"),
    ] {
        let mut report = Report::default();
        read(format, &fixture(name), &mut report).unwrap();
        let found = &report.up_axis().unwrap().found;
        assert_eq!(found.axis, dutchman_core::SourceUpAxis::Y);
        assert_eq!(found.origin, dutchman_core::UpAxisOrigin::FormatConvention);
        assert!(dutchman_core::Orientation::Auto.stands_up(found));
        assert!(!dutchman_core::Orientation::KeepAxes.stands_up(found));
    }
}

// Generated in memory from cadmpeg's synthetic cube; no external CAD file is used.
fn encoded_step_cube() -> String {
    use cadmpeg_ir::codec::write::target::TargetRequest;
    use cadmpeg_ir::codec::write::EncodeInput;

    let ir = cadmpeg_ir::examples::unit_cube().unwrap();
    let plan = cadmpeg_registry::build_encoder(cadmpeg_registry::Format::Step)
        .plan(EncodeInput::new(&ir, None).with_target(TargetRequest::Explicit("ap214")))
        .unwrap();
    let mut bytes = Vec::new();
    plan.write_to(&mut bytes).unwrap();
    String::from_utf8(bytes).unwrap()
}

// Missing envelope terminators can still leave all geometry readable.
fn assert_recoverable_step(text: &str) {
    let model = read_bytes(
        Format::Step,
        Path::new("incomplete.step"),
        text.as_bytes(),
        &mut Report::default(),
    )
    .unwrap();
    assert!(!model.ir.geometry.faces.is_empty());
}

#[test]
fn incomplete_step_cut_off_mid_data_requests_a_new_export() {
    let text = encoded_step_cube();
    let data = text.find("DATA;").unwrap() + "DATA;".len();
    let end = text.rfind("ENDSEC;").unwrap();
    let cut = data + (end - data) / 2;
    let message = read_bytes(
        Format::Step,
        Path::new("incomplete.step"),
        &text.as_bytes()[..cut],
        &mut Report::default(),
    )
    .unwrap_err()
    .to_string();
    assert!(
        message.contains("This STEP file looks incomplete"),
        "{message}"
    );
    assert!(message.contains("convert the new export"), "{message}");
}

#[test]
fn incomplete_step_without_end_marker_keeps_recoverable_geometry() {
    let text = encoded_step_cube();
    let cut = text.rfind("END-ISO-10303-21;").unwrap();
    assert_recoverable_step(&text[..cut]);
}

#[test]
fn complete_step_cube_still_reads() {
    let text = encoded_step_cube();
    let model = read_bytes(
        Format::Step,
        Path::new("cube.step"),
        text.as_bytes(),
        &mut Report::default(),
    )
    .unwrap();
    assert_eq!(model.ir.geometry.bodies.len(), 1);
}

#[test]
fn step_without_shapes_does_not_write_a_design() {
    struct RecordingWriter(std::cell::Cell<bool>);
    impl dutchman_core::Writer for RecordingWriter {
        fn extension(&self) -> &'static str {
            "sc"
        }

        fn write(
            &self,
            _: &dutchman_core::Model,
            _: &mut dyn std::io::Write,
            _: &mut Report,
        ) -> Result<(), Error> {
            self.0.set(true);
            Ok(())
        }
    }

    // Synthetic STEP exchange built here, with a product and a point.
    let text = "ISO-10303-21;\nHEADER;\nFILE_DESCRIPTION(('Synthetic'),'2;1');\nFILE_NAME('test.step','',(''),(''),'','','');\nFILE_SCHEMA(('AUTOMOTIVE_DESIGN'));\nENDSEC;\nDATA;\n#1 = APPLICATION_CONTEXT('mechanical design');\n#2 = PRODUCT_CONTEXT('',#1,'mechanical');\n#3 = PRODUCT('test','test','',(#2));\n#12 = CARTESIAN_POINT('',(0.,0.,0.));\nENDSEC;\nEND-ISO-10303-21;";
    let path = scratch("no_shapes_points.step", text.as_bytes());
    let output = path.with_extension("sc");
    let writer = RecordingWriter(std::cell::Cell::new(false));
    let message = dutchman_core::convert(&path, &output, &writer)
        .unwrap_err()
        .to_string();
    assert!(
        message.contains("This STEP file contains no shapes"),
        "{message}"
    );
    assert!(!writer.0.get());
    assert!(!output.exists());
}

// Authored in memory: a compound-file signature and a minimal version-3 header.
// No native design or third-party file is used.
#[test]
fn solid_edge_truncated_parts_offer_a_recovery_step() {
    let signature = [0xd0, 0xcf, 0x11, 0xe0, 0xa1, 0xb1, 0x1a, 0xe1];
    for len in 1..=signature.len() {
        assert_incomplete_solid_edge_part(&signature[..len]);
    }
}

#[test]
fn solid_edge_damaged_compound_headers_offer_a_recovery_step() {
    let mut header = [0u8; 512];
    header[..8].copy_from_slice(&[0xd0, 0xcf, 0x11, 0xe0, 0xa1, 0xb1, 0x1a, 0xe1]);
    header[24..26].copy_from_slice(&0x003eu16.to_le_bytes());
    header[26..28].copy_from_slice(&3u16.to_le_bytes());
    header[28..30].copy_from_slice(&0xfffeu16.to_le_bytes());
    header[30..32].copy_from_slice(&9u16.to_le_bytes());
    header[32..34].copy_from_slice(&6u16.to_le_bytes());
    // Damage the byte order, sector size, and signature independently.
    for offset in [28, 30, 0] {
        let mut damaged = header;
        damaged[offset] ^= 0xff;
        assert_incomplete_solid_edge_part(&damaged);
    }
}

fn assert_incomplete_solid_edge_part(bytes: &[u8]) {
    let err = read_bytes(
        Format::SolidEdgePart,
        Path::new("synthetic.par"),
        bytes,
        &mut Report::default(),
    )
    .unwrap_err();
    let message = err.to_string();
    assert!(
        message.contains("This Solid Edge file looks incomplete; save it again"),
        "{message}"
    );
    // The advice is Dutchman's; diagnostic details after it belong to cadmpeg.
    let advice = message.split("Details:").next().unwrap();
    assert!(!advice.to_lowercase().contains("invalid"), "{message}");
    assert!(!message.to_lowercase().contains("panic"), "{message}");
}

#[test]
fn solid_edge_recognized_format_mismatches_keep_their_message() {
    let bytes = std::fs::read(fixture("generated_unit_cube.f3d")).unwrap();
    let err = read_bytes(
        Format::SolidEdgePart,
        Path::new("renamed.par"),
        &bytes,
        &mut Report::default(),
    )
    .unwrap_err();
    let message = err.to_string();
    assert!(message.contains("rename it to match"), "{message}");
    assert!(!message.contains("looks incomplete"), "{message}");
}

#[test]
fn solidworks_truncated_parts_explain_how_to_recover() {
    let bytes = std::fs::read(fixture("solidworks_cube.sldprt")).unwrap();
    for end in [1, 8, 64, 511, 512, 1024, bytes.len() / 2] {
        let result = read_bytes(
            Format::SolidWorksPart,
            Path::new("cut.SLDPRT"),
            &bytes[..end],
            &mut Report::default(),
        );
        // Main may salvage a body from a later cut; keep that successful decode.
        let error = match result {
            Ok(model) => {
                assert!(!model.ir.geometry.bodies.is_empty(), "cut at {end}");
                continue;
            }
            Err(error) => error,
        };
        let message = error.to_string();
        assert!(
            message.contains("looks incomplete"),
            "cut at {end}: {message}"
        );
        assert!(message.contains("save it again"), "cut at {end}: {message}");
        assert!(
            !message
                .split("Reader detail:")
                .next()
                .unwrap()
                .split("Details:")
                .next()
                .unwrap()
                .to_lowercase()
                .contains("invalid"),
            "cut at {end}: {message}"
        );
    }
}

#[test]
fn solidworks_damaged_storage_headers_explain_how_to_recover() {
    // The current cube is a native envelope, not compound storage. Use an authored
    // compound header so these offsets actually damage storage fields.
    let mut original = vec![0u8; 512];
    original[..8].copy_from_slice(&[0xd0, 0xcf, 0x11, 0xe0, 0xa1, 0xb1, 0x1a, 0xe1]);
    original[24..26].copy_from_slice(&0x003eu16.to_le_bytes());
    original[26..28].copy_from_slice(&3u16.to_le_bytes());
    original[28..30].copy_from_slice(&0xfffeu16.to_le_bytes());
    original[30..32].copy_from_slice(&9u16.to_le_bytes());
    original[32..34].copy_from_slice(&6u16.to_le_bytes());
    for offset in [0, 28, 30] {
        let mut bytes = original.clone();
        bytes[offset] ^= 0xff;
        let error = read_bytes(
            Format::SolidWorksPart,
            Path::new("header.SLDPRT"),
            &bytes,
            &mut Report::default(),
        )
        .unwrap_err();
        let message = error.to_string();
        assert!(
            message.contains("looks incomplete"),
            "header at {offset}: {message}"
        );
        assert!(
            message.contains("save it again"),
            "header at {offset}: {message}"
        );
        assert!(
            !message
                .split("Reader detail:")
                .next()
                .unwrap()
                .split("Details:")
                .next()
                .unwrap()
                .to_lowercase()
                .contains("invalid"),
            "header at {offset}: {message}"
        );
    }
}

/// Use the same encoder-generated public synthetic cube as the interchange tests.
#[cfg(feature = "rhino")]
#[test]
fn rhino_incomplete_inputs_suggest_saving_again() {
    use cadmpeg_ir::codec::write::{target::TargetRequest, EncodeInput};
    use cadmpeg_registry::{build_encoder, Format as CodecFormat};

    let mut ir = cadmpeg_ir::examples::unit_cube().unwrap();
    for face in &mut ir.geometry.faces {
        face.name = None;
    }
    let encoder = build_encoder(CodecFormat::Rhino);
    let (_, target) = encoder.targets().default().unwrap();
    let plan = encoder
        .plan(EncodeInput::new(&ir, None).with_target(TargetRequest::Explicit(target.id.as_str())))
        .unwrap();
    let mut bytes = Vec::new();
    plan.write_to(&mut bytes).unwrap();
    let path = Path::new("synthetic_cube.3dm");
    // Guard the working input as well as refusals: successful reads must stay unchanged.
    let model = read_bytes(Format::Rhino, path, &bytes, &mut Report::default()).unwrap();
    assert_eq!(model.ir.geometry.bodies.len(), 1);

    let mut damaged_header = bytes.clone();
    damaged_header[..16].fill(b'?');
    for (case, input) in [
        ("short header", &bytes[..16]),
        ("header only", &bytes[..32]),
        ("cut body", &bytes[..bytes.len() / 2]),
        ("damaged header", damaged_header.as_slice()),
    ] {
        // Any panic fails this test rather than being mistaken for an ordinary refusal.
        let error = read_bytes(Format::Rhino, path, input, &mut Report::default())
            .err()
            .unwrap();
        let message = error.to_string();
        assert!(message.contains("looks incomplete"), "{case}: {message}");
        assert!(message.contains("save it again"), "{case}: {message}");
        assert!(
            !message
                .split("Reader detail:")
                .next()
                .unwrap()
                .split("Details:")
                .next()
                .unwrap()
                .to_lowercase()
                .contains("invalid"),
            "{case}: {message}"
        );
        assert!(
            !message.to_lowercase().contains("panic"),
            "{case}: {message}"
        );
    }
}

/// Cut points through the synthetic cube archive: inside the first header, inside each member,
/// between members, before the directory, inside the directory, and inside the end record.
fn fusion_cut_points(cube: &[u8]) -> Vec<usize> {
    let directory = first(cube, b"PK\x01\x02");
    vec![
        2,
        10,
        29,
        100,
        400,
        613,
        640,
        700,
        1000,
        1316,
        1400,
        5000,
        directory - 1,
        directory,
        directory + 20,
        cube.len() - 30,
        cube.len() - 10,
        cube.len() - 1,
    ]
}

#[test]
fn a_fusion_file_cut_anywhere_says_it_looks_incomplete_and_to_export_again() {
    let cube = std::fs::read(fixture("generated_unit_cube.f3d")).unwrap();
    for cut in fusion_cut_points(&cube) {
        let path = scratch(&format!("cut_at_{cut}.f3d"), &cube[..cut]);
        let outcome =
            std::panic::catch_unwind(|| read(Format::FusionArchive, &path, &mut Report::default()));
        let outcome = outcome.unwrap_or_else(|_| panic!("a file cut at {cut} panicked"));
        let Err(err) = outcome else {
            // The parts before the cut were whole and converted; the loss says what is missing.
            continue;
        };
        let message = err.to_string();
        let lower = message.to_lowercase();
        assert!(
            (cut == 0 && lower.contains("empty (0 bytes)")) || lower.contains("incomplete"),
            "cut at {cut}: no 'incomplete' in: {message}"
        );
        assert!(
            lower.contains("export"),
            "cut at {cut}: no advice to export again in: {message}"
        );
        for word in ["invalid", "corrupt", "panic"] {
            assert!(
                !lower.contains(word),
                "cut at {cut}: '{word}' in: {message}"
            );
        }
    }
}
