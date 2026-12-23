#![allow(clippy::unwrap_used, clippy::indexing_slicing)]
use crate::{convert, resolve, Options};
use serde_json::Value;
use std::path::Path;
const CUBE: &[u8] = include_bytes!("../../dutchman-core/tests/fixtures/generated_unit_cube.f3d");
fn document(bytes: &[u8]) -> Value {
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    serde_json::from_reader(archive.by_name("document.json").unwrap()).unwrap()
}
#[test]
fn native_options_and_structured_report() {
    let run = |params: &str| {
        convert(
            "cube.f3d",
            serde_json::from_str::<Options>(params).unwrap(),
            &|_, _| Ok(CUBE.into()),
            &|_, _| None,
            None,
        )
        .unwrap()
    };
    let (design, report) = run("{}");
    let report: Value = serde_json::from_str(&report).unwrap();
    assert!(report["summary"].as_str().unwrap().len() <= 240);
    assert!(report["items"].is_array());
    let details = &report["details"];
    assert_eq!(details["schema"], "dutchman.plugin.report/2");
    assert!(details["shape_check"]["result"] != "Checked against the original shape");
    // The default is automatic, and a design whose source states no up axis keeps its axes.
    assert!(matches!(Options::default().up_axis, crate::UpAxis::Auto));
    assert!(matches!(
        serde_json::from_str::<Options>("{}").unwrap().up_axis,
        crate::UpAxis::Auto
    ));
    let (kept, kept_report) = run(r#"{"up_axis":"as_is"}"#);
    assert_eq!(document(&kept), document(&design));
    let kept_report: Value = serde_json::from_str(&kept_report).unwrap();
    assert!(kept_report
        .to_string()
        .contains("Kept the file's axes as asked"));
    let (stood, stood_report) = run(r#"{"up_axis":"stand_up"}"#);
    assert!(stood_report.contains("Stood up as asked"));
    let original = document(&design);
    let stood = document(&stood);
    assert_eq!(
        stood["features"].as_array().unwrap().len(),
        original["features"].as_array().unwrap().len()
    );
    assert_eq!(
        stood["components"].as_array().unwrap().len(),
        original["components"].as_array().unwrap().len() + 1
    );
    for occurrence in stood["occurrences"].as_array().unwrap() {
        let parent = occurrence["parent"].as_u64().unwrap();
        assert!(
            parent == 0
                || stood["components"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|c| c["id"] == parent),
            "occurrence parent must resolve to a component: {occurrence}"
        );
    }
    assert!(serde_json::from_str::<Options>(r#"{"up_axis":"other"}"#).is_err());
    assert!(serde_json::from_str::<Options>(r#"{"extra":true}"#).is_err());
}

#[test]
fn an_automatic_up_axis_stands_a_solidworks_part_up() {
    const PART: &[u8] = include_bytes!("../../dutchman-core/tests/fixtures/solidworks_cube.sldprt");
    let run = |params: &str| {
        let (design, report) = convert(
            "cube.sldprt",
            serde_json::from_str::<Options>(params).unwrap(),
            &|_, _| Ok(PART.into()),
            &|_, _| None,
            None,
        )
        .unwrap();
        (document(&design), report)
    };
    // SolidWorks parts are Y-up, so the default is the design that standing up gives.
    let (auto, report) = run("{}");
    let (stood, _) = run(r#"{"up_axis":"stand_up"}"#);
    let (kept, _) = run(r#"{"up_axis":"as_is"}"#);
    assert_eq!(auto["occurrences"], stood["occurrences"]);
    assert_eq!(auto["components"], stood["components"]);
    assert_ne!(auto["occurrences"], kept["occurrences"]);
    assert!(!report.contains("Stood up as asked"), "{report}");
}
#[test]
fn member_lookup_stays_relative_and_handles_stored_windows_names() {
    assert_eq!(
        resolve(r"C:\saved\part.ipt", Path::new(""), &|p| p
            == Path::new("part.ipt")),
        Some(std::path::PathBuf::from("part.ipt"))
    );
    assert_eq!(
        resolve(r"C:\project\parts\Pin.ipt", Path::new("assemblies"), &|p| p
            == Path::new("parts/Pin.ipt")),
        Some(std::path::PathBuf::from("parts/Pin.ipt"))
    );
    // SolidCraft refuses any hidden name in a folder read, and a refusal ends the import, so
    // a stored path that goes through one (a synced drive's `.shortcut-targets-by-id`) is never
    // asked for: the shorter tails are, and the part beside the assembly is found.
    let asked = std::cell::RefCell::new(Vec::new());
    let found = resolve(
        r"C:\Drive\.shortcut-targets-by-id\abc\Parts\Swerve\Gear.iam",
        Path::new(""),
        &|p| {
            asked.borrow_mut().push(p.to_path_buf());
            p == Path::new("Gear.iam")
        },
    );
    assert_eq!(found, Some(std::path::PathBuf::from("Gear.iam")));
    assert!(asked
        .borrow()
        .iter()
        .all(|p| !p.to_string_lossy().contains("shortcut")));
    assert_eq!(
        resolve(".part.ipt", Path::new(""), &|p| p == Path::new(".part.ipt")),
        None
    );
    for name in ["../secret", "/etc/passwd", ".", "..", "C:secret"] {
        let found = resolve(name, Path::new(""), &|p| p == Path::new(name));
        assert!(found.is_none(), "{name}");
    }
}
#[test]
fn rejects_non_cad_inputs_and_bad_names() {
    assert!(crate::validate_name(".cube.f3d").is_ok());
    for name in ["../cube.f3d", "part.step", "", ".", "..", "part\0.f3d"] {
        assert!(convert(
            name,
            Options::default(),
            &|_, _| Ok(CUBE.into()),
            &|_, _| None,
            None
        )
        .is_err());
    }
}
#[test]
fn history_off_is_worded_as_the_plugin_option() {
    let (_, report) = convert(
        "cube.f3d",
        serde_json::from_str::<Options>(r#"{"editable_history":false}"#).unwrap(),
        &|_, _| Ok(CUBE.into()),
        &|_, _| None,
        None,
    )
    .unwrap();
    assert!(!report.contains("--import-only"), "{report}");
    let report: Value = serde_json::from_str(&report).unwrap();
    let verification = &report["details"]["shape_check"];
    assert_eq!(verification["result"], "No editable history to check");
    assert_eq!(verification["reason"], crate::EDITABLE_HISTORY_OFF);
    assert!(report["summary"]
        .as_str()
        .unwrap()
        .starts_with("Converted, no history"));
}
#[test]
fn history_off_keeps_the_command_line_wording_elsewhere() {
    use dutchman_core::{Check, Report, Writer};
    let mut report = Report::default();
    let model = dutchman_core::source::read(
        dutchman_core::Format::FusionArchive,
        Path::new("cube.f3d"),
        false,
        dutchman_core::PartPositions::Smart,
        &|_, _| Ok(CUBE.into()),
        &|_, _| None,
        &mut report,
    )
    .unwrap();
    dutchman_solidcraft::SolidCraftWriter::new()
        .threads(1)
        .verification(dutchman_solidcraft::Verification::Off)
        .import_only(true)
        .write(&model, &mut Vec::new(), &mut report)
        .unwrap();
    assert_eq!(
        report.outcome().unwrap().check,
        Check::NotApplicable("--import-only".to_owned())
    );
}

#[test]
fn every_stood_up_assembly_occurrence_has_a_component_parent() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../dutchman-core/tests/fixtures/freecad-1.1.4-A01");
    let (design, _) = convert(
        "A01a.FCStd",
        Options {
            editable_history: false,
            up_axis: crate::UpAxis::StandUp,
            ..Options::default()
        },
        &|path, _| {
            std::fs::read(root.join(path)).map_err(|e| dutchman_core::Error::Decode(e.to_string()))
        },
        &|stored, folder| resolve(stored, folder, &|path| root.join(path).is_file()),
        None,
    )
    .unwrap();
    let doc = document(&design);
    assert!(doc["occurrences"].as_array().unwrap().len() > 2);
    for occurrence in doc["occurrences"].as_array().unwrap() {
        let parent = occurrence["parent"].as_u64().unwrap();
        assert!(
            parent == 0
                || doc["components"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|c| c["id"] == parent),
            "occurrence parent must resolve to a component: {occurrence}"
        );
    }
}

#[test]
fn large_synthetic_design_is_refused_before_native_decoding() {
    use std::{cell::Cell, io::Write};
    // This is deliberately not a CAD model: decoding it would fail with no geometry.
    // The ZIP directory advertises a large stream without allocating its contents.
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    zip.start_file("synthetic", zip::write::SimpleFileOptions::default())
        .unwrap();
    zip.write_all(b"not native CAD").unwrap();
    let mut data = zip.finish().unwrap().into_inner();
    let directory = data.windows(4).position(|w| w == b"PK\x01\x02").unwrap();
    data[directory + 24..directory + 28].copy_from_slice(&400_000_000u32.to_le_bytes());
    let reads = Cell::new(0);
    let error = convert(
        "synthetic.f3d",
        Options::default(),
        &|_, _| {
            reads.set(reads.get() + 1);
            Ok(data.clone())
        },
        &|_, _| panic!("Refused before assembly resolution"),
        None,
    )
    .unwrap_err();
    assert!(
        matches!(error, dutchman_core::Error::MemoryBudget(_)),
        "{error}"
    );
    let message = crate::notice::failure(&error);
    assert!(
        message.starts_with("This design is too large to open inside SolidCraft: it needs about "),
        "{message}"
    );
    assert!(message
        .contains("Open it in the Dutchman app, which converts it to a .sc you can open here."));
    assert!(message.contains(crate::preflight::DOWNLOAD));
    assert_eq!(reads.get(), 1);
    // The error kind and single read prove refusal before native decoding.
}

#[test]
fn report_and_failure_offer_discord_before_github_without_archive_paths() {
    let reason =
        "Feature Fillet1: FusionAssetName[Active]/Breps.BlobParts/opaque is not supported yet";
    let failure = crate::notice::failure(&dutchman_core::Error::Decode(reason.into()));
    assert!(failure.contains("Fillet1"));
    assert!(!failure.contains("FusionAssetName"));
    assert!(!failure.contains("BlobParts"));
    assert!(failure.contains(
        "If this file opens in the app that made it, it's a bug in Dutchman. Help us fix it:"
    ));
    let (_, report) = convert(
        "cube.f3d",
        Options::default(),
        &|_, _| Ok(CUBE.into()),
        &|_, _| None,
        None,
    )
    .unwrap();
    let report: Value = serde_json::from_str(&report).unwrap();
    for text in [
        failure,
        report["details"]["help"].as_str().unwrap().to_owned(),
    ] {
        assert!(text.contains(crate::notice::QUESTION));
        assert!(text.find("Join our Discord").unwrap() < text.find("DM Dutchy").unwrap());
        assert!(text.find("DM Dutchy").unwrap() < text.find("GitHub issue").unwrap());
        assert!(text.contains("https://discord.gg/yTcseBEdeu"));
        assert!(text.contains("https://discord.com/users/1563591265810129088"));
    }
    let details = report["details"].to_string();
    assert!(!details.contains("not_applicable"));
    assert!(report["details"].get("mode").is_none());
    assert!(!report["items"].to_string().contains("Notes about"));
}

#[test]
fn all_conversion_results_use_the_desktop_words() {
    use dutchman_core::{Check, Mode, Outcome, Report};
    for (mode, check, expected) in [
        (Mode::History, Check::Verified, "Converted"),
        (
            Mode::PartialHistory,
            Check::Unverified("Not checked".into()),
            "Partly converted",
        ),
        (
            Mode::Import,
            Check::NotApplicable(crate::EDITABLE_HISTORY_OFF.into()),
            "Converted, no history",
        ),
        (
            Mode::History,
            Check::Flattened("Original shape retained".into()),
            "Converted, no history",
        ),
    ] {
        let mut report = Report::default();
        report.set_outcome(Outcome {
            mode,
            check,
            features: Vec::new(),
        });
        let host = crate::report::host(&report, false);
        assert_eq!(host["summary"], expected);
        assert_eq!(host["details"]["result"], expected);
    }
}

#[test]
fn manifest_entries_reference_the_packaged_ship_icon() {
    let manifest: Value = serde_json::from_str(include_str!("../plugin.json")).unwrap();
    for entry in manifest["runtime"]["entries"].as_array().unwrap() {
        assert_eq!(
            entry["input_schema"]["x-solidcraft-icon"],
            "icons/dutchman.svg"
        );
    }
    let icon = include_str!("../icons/dutchman.svg");
    assert!(icon.len() <= 64 * 1024);
    assert!(icon.contains("viewBox=\"0 0 64 64\""));
}

#[test]
fn manifest_tells_people_where_to_open_files() {
    let manifest: Value = serde_json::from_str(include_str!("../plugin.json")).unwrap();
    // SolidCraft 0.52 refuses to install a plugin whose description is over 240 printable characters.
    assert!(manifest["description"].as_str().unwrap().chars().count() <= 240);
    assert_eq!(
        manifest["description"],
        "Open Fusion, Inventor, SolidWorks, Solid Edge, and FreeCAD files and designs exported from Onshape with the Dutchman app or CAD Lifeboat, with File > Open. In active development, provided as is: keep a copy of your designs."
    );
}

#[test]
fn loss_rows_keep_readable_feature_names_and_match_desktop_counts() {
    use dutchman_core::{Report, Severity};
    let mut report = Report::default();
    report.push(Severity::Info, "Sketch1", "Sketch retained");
    report.push(
        Severity::Degraded,
        "Fillet1",
        "FusionAssetName[Active]/Breps.BlobParts/opaque is not supported yet",
    );
    report.push(Severity::Dropped, "Hole1", "Hole left out");
    let host = crate::report::host(&report, false);
    assert_eq!(
        host["summary"],
        "Converted; Losses: 1 Info, 1 Degraded, 1 Dropped"
    );
    assert_eq!(host["items"][1]["subject"], "Fillet1");
    assert!(!host.to_string().contains("FusionAssetName"));
    assert!(!host.to_string().contains("BlobParts"));
    assert!(!host.to_string().contains("Notes about"));
}

#[test]
fn failures_keep_a_readable_part_name_without_its_folders() {
    let text = crate::notice::plain(r"Parts/bracket.ipt: feature Fillet1 is not supported yet");
    assert!(text.contains("bracket.ipt"));
    assert!(text.contains("Fillet1"));
    assert!(!text.contains("Parts/"));
}

#[test]
fn folder_refusal_names_the_grant_and_its_purpose() {
    assert!(crate::notice::needs_part_folder("Frame.IAM"));
    assert!(crate::notice::needs_part_folder("rig.sldasm"));
    assert!(crate::notice::needs_part_folder("gearbox.asm"));
    assert!(!crate::notice::needs_part_folder("plate.par"));
    assert!(!crate::notice::needs_part_folder("bracket.ipt"));
    assert!(!crate::notice::needs_part_folder("arm.f3z"));
    let text = crate::notice::folder_access("rig.sldasm", "Input folder only");
    for needle in [
        "rig.sldasm",
        "part files",
        "read access to the input folder",
        "never writes",
        "Preferences > Plugins",
        "Input folder only",
    ] {
        assert!(text.contains(needle), "{needle}: {text}");
    }
}

#[test]
fn assembly_parts_are_read_once_each_and_only_after_the_assembly() {
    use std::cell::RefCell;
    use std::path::PathBuf;
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../dutchman-core/tests/fixtures/freecad-1.1.4-A01");
    let asked: RefCell<Vec<PathBuf>> = RefCell::new(Vec::new());
    // The reader hands out one file's bytes per call and keeps none: the plugin holds a part's
    // bytes only while the core decodes that part, so no two parts' bytes are held together.
    let reader = |path: &Path, limit: u64| {
        asked.borrow_mut().push(path.into());
        let bytes = std::fs::read(dir.join(path))
            .map_err(|e| dutchman_core::Error::Decode(e.to_string()))?;
        assert!(bytes.len() as u64 <= limit);
        Ok(bytes)
    };
    let resolve = |stored: &str, folder: &Path| resolve(stored, folder, &|c| dir.join(c).is_file());
    let (design, _) = convert("A01a.FCStd", Options::default(), &reader, &resolve, None).unwrap();
    assert!(!design.is_empty());
    let asked = asked.into_inner();
    assert_eq!(
        asked[0],
        Path::new("A01a.FCStd"),
        "the assembly comes first"
    );
    assert!(asked.len() >= 2, "{asked:?}");
    let mut unique = asked.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), asked.len(), "a file is read once: {asked:?}");
}

#[test]
fn a_failure_carries_the_full_convert_report_with_its_reason_codes() {
    use dutchman_core::Error;
    let error = Error::Decode("Parts/bracket.ipt: feature Fillet1 is not supported yet".into());
    let report = crate::notice::failure_report("bracket.ipt", &error);
    assert_eq!(report["schema"], "dutchman.convert/1");
    assert_eq!(report["ok"], false);
    assert_eq!(report["input"]["path"], "bracket.ipt");
    assert_eq!(report["input"]["extension"], "ipt");
    assert!(report["input"]["format_name"].is_string());
    assert_eq!(report["error"]["kind"], "decode");
    assert!(report["error"]["stage"].is_string());
    assert!(report["error"].get("upstream").is_some());
    assert!(!report.to_string().contains("Parts/"), "{report}");
    // The message holds the same report, after the plain reason and the help links.
    let text = crate::notice::failure_in("bracket.ipt", &error);
    assert!(text.starts_with("feature Fillet1 is not supported yet") || text.contains("Fillet1"));
    assert!(text.contains("bracket.failed.json"), "{text}");
    assert!(
        text.contains("dutchman.convert/1") && text.contains("Dutchman app"),
        "{text}"
    );
    assert!(text.contains(crate::preflight::DOWNLOAD), "{text}");
    let last = text.lines().last().unwrap();
    assert_eq!(serde_json::from_str::<Value>(last).unwrap(), report);
    // A size refusal stays one plain line that points to the app.
    let big = Error::MemoryBudget("This design is too large".into());
    assert_eq!(
        crate::notice::failure_in("big.iam", &big),
        crate::notice::failure(&big)
    );
    // A very long reason never makes the report unbounded.
    let long = Error::Decode("x ".repeat(50_000));
    assert!(crate::notice::failure_in("a.ipt", &long).len() < 6_000);
}

fn manifest() -> Value {
    serde_json::from_str(include_str!("../plugin.json")).unwrap()
}

// SolidCraft uses this manifest version in the import dialog's about line.
#[test]
fn dialog_manifest_version_matches_the_built_crate() {
    assert_eq!(manifest()["version"], env!("CARGO_PKG_VERSION"));
}

const PLATE: &[u8] =
    include_bytes!("../../dutchman-core/tests/fixtures/onshape-plate-fillet.onshape-bundle");
const CUSTOM: &[u8] =
    include_bytes!("../../dutchman-core/tests/fixtures/onshape-unsupported.onshape-bundle");

fn convert_bundle(name: &str, bytes: &'static [u8]) -> (Vec<u8>, Value) {
    let (design, report) = convert(
        name,
        Options::default(),
        &|_, _| Ok(bytes.into()),
        &|_, _| None,
        None,
    )
    .unwrap();
    (design, serde_json::from_str(&report).unwrap())
}

#[test]
fn downloaded_onshape_bundles_open_offline_with_the_reader_losses() {
    for (name, bytes) in [
        ("plate.onshape-bundle", PLATE),
        ("plate.onshapebundle", PLATE),
        ("custom.onshape-bundle", CUSTOM),
    ] {
        let (design, report) = convert_bundle(name, bytes);
        let document = document(&design);
        assert!(
            !document["features"].as_array().unwrap().is_empty(),
            "{name}"
        );
        // Every loss the Onshape reader reports reaches the plugin's report, as with
        // `dutchman convert`.
        let mut read = dutchman_core::Report::default();
        dutchman_core::read_bytes(
            dutchman_core::Format::OnshapeBundle,
            Path::new(name),
            bytes,
            &mut read,
        )
        .unwrap();
        let reasons: Vec<&str> = report["details"]["losses"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|loss| loss["reason"].as_str())
            .collect();
        for loss in read.losses() {
            // The host report carries every reader loss through its public
            // plain-language rendering, including removal of archive paths.
            let expected = crate::notice::plain(&loss.detail);
            assert!(!expected.is_empty(), "{name}: empty reader loss");
            assert!(
                reasons.iter().any(|reason| reason.contains(&expected)),
                "{name}: {expected} missing from {report:#}"
            );
        }
        if name == "plate.onshape-bundle" {
            assert!(
                reasons.iter().any(|reason| reason.contains(
                    "rollbackIndex is absent; stated the rollback bar after the last feature"
                )),
                "{report:#}"
            );
            assert_eq!(
                reasons
                    .iter()
                    .filter(|reason| reason.contains(
                        "rollbackIndex is absent; stated the rollback bar after the last feature"
                    ))
                    .count(),
                1,
                "{report:#}"
            );
            assert!(reasons
                .iter()
                .all(|reason| !reason.contains("partstudios/")));
        }
    }
    let (_, report) = convert_bundle("custom.onshape-bundle", CUSTOM);
    // The reader retains the typed native operation; projection reports its gap.
    let mut source_report = dutchman_core::Report::default();
    let source = dutchman_core::read_bytes(
        dutchman_core::Format::OnshapeBundle,
        Path::new("custom.onshape-bundle"),
        CUSTOM,
        &mut source_report,
    )
    .unwrap();
    let features = serde_json::to_value(&source.ir.design.features).unwrap();
    assert!(features.as_array().unwrap().iter().any(|feature| feature
        .pointer("/definition/operation/kind")
        .and_then(serde_json::Value::as_str)
        == Some("native")));
    let code = dutchman_core::design_history::CODE_FEATURE;
    assert!(source_report
        .losses()
        .iter()
        .any(|loss| loss.code.as_deref() == Some(code)));
    // The report folds the reader's notes into one item that names each code in words.
    assert!(
        report["items"].as_array().unwrap().iter().any(|item| {
            item["code"] == "dutchman.reader-notes"
                && item["message"].as_str().is_some_and(|message| {
                    message.contains("feature not projected")
                        && message.contains("history not supported")
                })
        }),
        "{report:#}"
    );
}

#[test]
fn a_file_that_is_not_an_onshape_bundle_gets_a_plain_refusal() {
    let error = convert(
        "plate.onshape-bundle",
        Options::default(),
        &|_, _| Ok(CUBE.into()),
        &|_, _| None,
        None,
    )
    .unwrap_err();
    let text = crate::notice::failure_in("plate.onshape-bundle", &error);
    let lower = text.to_lowercase();
    assert!(
        !lower.contains("corrupt") && !lower.contains("invalid"),
        "{text}"
    );
}

#[test]
fn the_manifest_asks_for_no_network_access() {
    let manifest = manifest();
    let permissions: Vec<_> = manifest["runtime"]["permissions"]
        .as_object()
        .unwrap()
        .keys()
        .cloned()
        .collect();
    assert_eq!(permissions, ["input_folder"]);
    assert!(!manifest.to_string().to_lowercase().contains("network"));
}

#[test]
fn manifest_registers_one_importer_for_every_format_dutchman_reads() {
    let manifest = manifest();
    let entries = manifest["runtime"]["entries"].as_array().unwrap();
    assert_eq!(entries.len(), 1);
    let entry = &entries[0];
    assert_eq!(
        (entry["name"].as_str(), entry["kind"].as_str()),
        (Some("convert"), Some("importer"))
    );
    let extensions: Vec<_> = entry["extensions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e.as_str().unwrap())
        .collect();
    assert_eq!(
        extensions,
        [
            "f3d",
            "f3z",
            "ipt",
            "iam",
            "sldprt",
            "sldasm",
            "par",
            "psm",
            "asm",
            "fcstd",
            "onshapebundle",
            "onshape-bundle"
        ]
    );
    // Each registered extension is a file the plugin converts, and the other way round.
    for extension in &extensions {
        let name = format!("design.{extension}");
        let format = dutchman_core::Format::from_path(Path::new(&name)).unwrap();
        assert!(
            !matches!(format, dutchman_core::Format::Step),
            "{extension}: not a native CAD format"
        );
    }
    // The manifest has an input form for exactly the plugin's options and nothing else.
    let mut properties: Vec<_> = entry["input_schema"]["properties"]
        .as_object()
        .unwrap()
        .keys()
        .cloned()
        .collect();
    properties.sort();
    assert_eq!(
        properties,
        [
            "editable_history",
            "include_hidden_bodies",
            "parts_folder",
            "up_axis"
        ]
    );
}

#[test]
fn manifest_asks_for_the_file_first_and_a_read_only_parts_folder() {
    let manifest = manifest();
    let entry = &manifest["runtime"]["entries"][0];
    assert_eq!(entry["file_first"], true);
    let folder = &entry["input_schema"]["properties"][crate::PARTS_FOLDER];
    assert_eq!(folder["type"], "string");
    assert_eq!(folder["format"], "directory");
    // Read only, and never a default: SolidCraft counts only a folder the person picks.
    assert_eq!(folder["x-solidcraft-grant"], "read");
    assert!(folder.get("default").is_none());
    // The install grant for assemblies whose parts sit beside them stays.
    assert_eq!(manifest["runtime"]["permissions"]["input_folder"], true);
    assert!(manifest["runtime"]["permissions"].get("files").is_none());
}

#[test]
fn manifest_names_the_oldest_solidcraft_that_serves_what_it_uses() {
    let manifest = manifest();
    let minimum = manifest["min_host_version"].as_str().unwrap();
    // A strict semantic version with a patch number, as SolidCraft requires.
    let parts: Vec<_> = minimum.split('.').collect();
    assert_eq!(parts.len(), 3, "{minimum}");
    assert!(parts.iter().all(|p| p.parse::<u32>().is_ok()), "{minimum}");
    // Importer support (#20425) first shipped in SolidCraft 0.50.0; 0.49.1 lacks it.
    let numbers: Vec<u32> = parts.iter().map(|p| p.parse().unwrap()).collect();
    // The static `craft:host/limits` import (capability `host@0.1`) first shipped in 0.52.0.
    assert!(numbers >= vec![0, 52, 0], "{minimum}");
    // Hyphenated extension registration first shipped in 0.55.0.
    assert_eq!(numbers, vec![0, 55, 0], "{minimum}");
    let capabilities: Vec<_> = manifest["capabilities"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c.as_str().unwrap())
        .collect();
    // Everything the component imports or exports is required: a static import cannot be optional.
    assert_eq!(
        capabilities,
        [
            "dialog@0.1",
            "evaluate@0.2",
            "folders@0.1",
            "formats@0.2",
            "host@0.1",
            "user-storage@0.1"
        ]
    );
    assert!(manifest.get("optional_capabilities").is_none());
}

#[test]
fn only_the_three_dialog_options_are_saved_and_offered() {
    use crate::settings::{encode, field_defaults};
    let options = Options {
        editable_history: false,
        up_axis: crate::UpAxis::StandUp,
        include_hidden_bodies: true,
        parts_folder: Some("/a/folder/that/is/not/saved".into()),
        locale: Some("de-DE".into()),
    };
    let saved = encode(&options, "f3d", None);
    assert_eq!(
        serde_json::from_str::<Value>(&saved).unwrap(),
        serde_json::json!({
            "editable_history": false, "up_axis": "stand_up", "include_hidden_bodies": true,
            "formats": {"fusion": {
                "editable_history": false, "up_axis": "stand_up", "include_hidden_bodies": true
            }}
        })
    );
    // What is saved comes back as the form's defaults, and the manifest offers every one.
    let offered: Value = serde_json::from_str(&field_defaults(Some(&saved), "f3d")).unwrap();
    let schema = &manifest()["runtime"]["entries"][0]["input_schema"]["properties"];
    for (field, default) in [
        ("editable_history", serde_json::json!(false)),
        ("up_axis", serde_json::json!("stand_up")),
        ("include_hidden_bodies", serde_json::json!(true)),
    ] {
        assert_eq!(offered["fields"][field]["default"], default);
        assert!(schema.get(field).is_some());
    }
    assert!(offered["fields"].get(crate::PARTS_FOLDER).is_none());
    let stored: Value = serde_json::from_str(&saved).unwrap();
    assert!(
        serde_json::from_str::<Options>(&stored["formats"]["fusion"].to_string()).is_ok(),
        "stored options are valid options"
    );
    // The automatic axis, the default, is saved and offered like the others.
    let automatic = encode(&Options::default(), "ipt", None);
    assert_eq!(
        serde_json::from_str::<Value>(&field_defaults(Some(&automatic), "ipt")).unwrap()["fields"]
            ["up_axis"]["default"],
        "auto"
    );
    // Nothing, damage or unknown values change nothing; one valid value still applies.
    for stored in [
        None,
        Some("not json"),
        Some("[]"),
        Some("{}"),
        Some(r#"{"up_axis":"left"}"#),
    ] {
        assert_eq!(
            field_defaults(stored, "f3d"),
            r#"{"fields":{}}"#,
            "{stored:?}"
        );
    }
    assert_eq!(
        field_defaults(
            Some(r#"{"editable_history":"yes","include_hidden_bodies":false}"#),
            "f3d"
        ),
        r#"{"fields":{"include_hidden_bodies":{"default":false}}}"#
    );
}

#[test]
fn options_are_remembered_for_each_format_separately() {
    use crate::settings::{encode, field_defaults, format_key};
    let fusion = Options {
        editable_history: false,
        ..Options::default()
    };
    let inventor = Options {
        up_axis: crate::UpAxis::StandUp,
        include_hidden_bodies: true,
        ..Options::default()
    };
    // An Inventor import after a Fusion one keeps both formats' choices.
    let after_fusion = encode(&fusion, "F3D", None);
    let both = encode(&inventor, "iam", Some(&after_fusion));
    let defaults = |extension: &str| -> Value {
        serde_json::from_str(&field_defaults(Some(&both), extension)).unwrap()
    };
    assert_eq!(
        defaults("f3z")["fields"],
        serde_json::json!({
            "editable_history": {"default": false},
            "include_hidden_bodies": {"default": false},
            "up_axis": {"default": "auto"}
        })
    );
    assert_eq!(
        defaults("ipt")["fields"],
        serde_json::json!({
            "editable_history": {"default": true},
            "include_hidden_bodies": {"default": true},
            "up_axis": {"default": "stand_up"}
        })
    );
    // A format with no choices of its own is offered the latest choice (Inventor's here).
    assert_eq!(defaults("sldprt")["fields"], defaults("iam")["fields"]);
    // So is a file of a format Dutchman does not know, or no file at all.
    assert_eq!(defaults("")["fields"], defaults("iam")["fields"]);
    // Damaged earlier settings are dropped instead of failing the save.
    let fresh = encode(&fusion, "fcstd", Some("not json"));
    assert_eq!(
        serde_json::from_str::<Value>(&fresh).unwrap()["formats"]
            .as_object()
            .unwrap()
            .keys()
            .collect::<Vec<_>>(),
        ["freecad"]
    );
    // Every extension the manifest registers belongs to a format.
    for extension in manifest()["runtime"]["entries"][0]["extensions"]
        .as_array()
        .unwrap()
    {
        assert!(
            format_key(extension.as_str().unwrap()).is_some(),
            "{extension}"
        );
    }
}

#[test]
fn parts_folder_is_shown_only_for_files_that_can_have_parts() {
    let folder =
        &manifest()["runtime"]["entries"][0]["input_schema"]["properties"][crate::PARTS_FOLDER];
    assert_eq!(
        folder["x-solidcraft-visible-when"],
        serde_json::json!({"file": "extension", "in": ["iam", "sldasm", "asm", "f3d", "f3z"]})
    );
    // The other options apply to every format and carry no condition.
    for field in ["editable_history", "up_axis", "include_hidden_bodies"] {
        assert!(
            manifest()["runtime"]["entries"][0]["input_schema"]["properties"][field]
                .get("x-solidcraft-visible-when")
                .is_none(),
            "{field}"
        );
    }
}

#[test]
fn picked_folder_refusal_names_its_own_grant_and_not_the_install_grant() {
    let text = crate::notice::parts_folder_access("rig.sldasm", "no approved directory");
    for needle in [
        "parts folder for rig.sldasm",
        "\"Folder with the parts\"",
        "not granted",
        "never writes",
        "no approved directory",
    ] {
        assert!(text.contains(needle), "{needle}: {text}");
    }
    assert!(!text.contains("input folder"), "{text}");
    // The field's title in the message is the title in the manifest.
    assert_eq!(
        manifest()["runtime"]["entries"][0]["input_schema"]["properties"][crate::PARTS_FOLDER]
            ["title"],
        "Folder with the parts"
    );
}

/// `std::time::Instant::now()` panics on wasm32-unknown-unknown, where the plugin runs. History
/// inference and the host check read it and the guest hit `unreachable` on a large Fusion design
/// (#1243).
/// Code on the plugin's path takes its clock from `dutchman_core::time`; the few uses left are
/// command-line-only (the SolidCraft CLI runner, version probing, and a test).
#[test]
fn the_plugin_path_never_reads_the_std_clock() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let native_only = [
        "dutchman-core/src/time.rs",
        "dutchman-core/src/package.rs",
        // Runs a board module as a process, which the plugin cannot start.
        "dutchman-core/src/module.rs",
        // Compiled out on wasm.
        "dutchman-solidcraft/src/drawing.rs",
        "dutchman-solidcraft/src/compare.rs",
        "dutchman-solidcraft/src/version_cache.rs",
    ];
    let mut found = Vec::new();
    let mut folders = vec![
        root.join("dutchman-core/src"),
        root.join("dutchman-solidcraft/src"),
    ];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(&folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
                continue;
            }
            let relative = path
                .strip_prefix(&root)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            if !relative.ends_with(".rs") || native_only.contains(&relative.as_str()) {
                continue;
            }
            for (number, line) in std::fs::read_to_string(&path).unwrap().lines().enumerate() {
                let code = line.split("//").next().unwrap_or("");
                // The CLI runner stages a file and starts a process: it never runs in the guest.
                let cli = relative == "dutchman-solidcraft/src/evaluator.rs"
                    && code.contains("let deadline = std::time::Instant::now() + timeout;");
                if code.contains("std::time::") && code.contains("Instant") && !cli {
                    found.push(format!("{relative}:{}", number + 1));
                }
            }
        }
    }
    assert!(
        found.is_empty(),
        "use dutchman_core::time::Instant, which never panics on wasm32: {found:?}"
    );
}

#[test]
fn plugin_dialog_catalog_selects_german_without_changing_options() {
    use crate::settings::field_updates;
    let saved = r#"{"editable_history":false,"up_axis":"as_is","include_hidden_bodies":true}"#;
    for locale in ["de", "de-DE", "de_AT", "DE-ch"] {
        let context = serde_json::json!({"locale":locale,"values":{},"file":{}}).to_string();
        let patch: Value = serde_json::from_str(&field_updates(Some(saved), &context)).unwrap();
        assert_eq!(
            patch["fields"]["editable_history"]["title"],
            "Bearbeitbaren Verlauf beibehalten"
        );
        assert_eq!(patch["fields"]["editable_history"]["default"], false);
        assert_eq!(patch["fields"]["up_axis"]["default"], "as_is");
        assert_eq!(patch["fields"]["include_hidden_bodies"]["default"], true);
        assert_eq!(patch["fields"]["up_axis"]["oneOf"][0]["const"], "auto");
        assert!(patch["fields"]["parts_folder"].get("default").is_none());
    }
    for context in [
        "{}",
        "null",
        "broken",
        r#"{"locale":42}"#,
        r#"{"locale":"fr-FR"}"#,
        r#"{"locale":"deutsch"}"#,
    ] {
        assert_eq!(
            field_updates(Some(saved), context),
            crate::settings::field_defaults(Some(saved), "")
        );
    }
}

#[test]
fn translated_dialog_keeps_the_selected_formats_saved_options() {
    use crate::settings::{encode, field_updates};
    let fusion = Options {
        editable_history: false,
        up_axis: crate::UpAxis::AsIs,
        include_hidden_bodies: true,
        ..Options::default()
    };
    let saved = encode(&fusion, "f3d", None);
    let saved = encode(&Options::default(), "ipt", Some(&saved));
    for locale in ["de-DE", "en-US"] {
        for extension in ["f3d", "ipt", "unknown"] {
            let context = serde_json::json!({
                "locale": locale, "file": {"extension": extension}
            })
            .to_string();
            let patch: Value =
                serde_json::from_str(&field_updates(Some(&saved), &context)).unwrap();
            let defaults: Value =
                serde_json::from_str(&crate::settings::field_defaults(Some(&saved), extension))
                    .unwrap();
            for field in ["editable_history", "up_axis", "include_hidden_bodies"] {
                assert_eq!(
                    patch["fields"][field]["default"],
                    defaults["fields"][field]["default"]
                );
            }
            if locale == "de-DE" {
                assert_eq!(patch["fields"]["up_axis"]["title"], "Aufwärtsachse");
            }
        }
    }
}

#[test]
fn plugin_catalogs_cover_manifest_text_and_preserve_choice_values() {
    let manifest: Value = serde_json::from_str(include_str!("../plugin.json")).unwrap();
    let english: Value = serde_json::from_str(include_str!("../locales/en.json")).unwrap();
    let german: Value = serde_json::from_str(include_str!("../locales/de.json")).unwrap();
    assert_eq!(english["description"], manifest["description"]);
    assert!(german["description"]
        .as_str()
        .is_some_and(|text| !text.is_empty()));
    let fields = &manifest["runtime"]["entries"][0]["input_schema"]["properties"];
    for (name, field) in fields.as_object().unwrap() {
        for key in ["title", "description", "oneOf"] {
            if let Some(text) = field.get(key) {
                assert_eq!(&english["fields"][name][key], text);
                assert!(german["fields"][name].get(key).is_some());
            }
        }
    }
    // Compare the whole tree: zip alone misses a choice at the end, and checking only
    // field presence misses empty labels or untranslated choice titles.
    fn bilingual(source: &Value, translated: &Value, path: &str) {
        match source {
            Value::Object(object) => {
                let other = translated.as_object().expect(path);
                assert_eq!(object.len(), other.len(), "{path}");
                for (key, value) in object {
                    let next = format!("{path}.{key}");
                    let translation = other.get(key).expect(&next);
                    if key == "const" {
                        assert_eq!(value, translation, "{next}");
                    } else {
                        bilingual(value, translation, &next);
                    }
                }
            }
            Value::Array(array) => {
                let other = translated.as_array().expect(path);
                assert_eq!(array.len(), other.len(), "{path}");
                for (index, (value, translation)) in array.iter().zip(other).enumerate() {
                    bilingual(value, translation, &format!("{path}.{index}"));
                }
            }
            Value::String(text) => {
                assert!(!text.trim().is_empty(), "{path}");
                assert!(
                    translated.as_str().is_some_and(|s| !s.trim().is_empty()),
                    "{path}"
                );
            }
            _ => assert_eq!(source, translated, "{path}"),
        }
    }
    bilingual(&english, &german, "catalog");
}

#[test]
fn solid_edge_imports_reach_the_source_reader() {
    // No native bytes are needed: a host read refusal proves the importer accepts the
    // suffix and hands the file to the shared conversion path before decoding.
    for extension in ["par", "psm", "asm", "PAR", "PSM", "ASM"] {
        let name = format!("synthetic.{extension}");
        let error = convert(
            &name,
            Options::default(),
            &|path, limit| {
                assert_eq!(path, Path::new(&name));
                assert_eq!(limit, dutchman_core::MAX_INPUT_BYTES);
                Err(dutchman_core::Error::Decode(
                    "Synthetic host read refusal".into(),
                ))
            },
            &|_, _| None,
            None,
        )
        .unwrap_err();
        assert!(matches!(error, dutchman_core::Error::Decode(ref message)
            if message == "Synthetic host read refusal"));
    }
}

/// Every moment the plugin is the limit says what it can't do, then "Use the Dutchman app" with
/// the download link.
fn says_use_the_app(text: &str) {
    assert!(text.contains("Use the Dutchman app: "), "{text}");
    assert!(text.contains(crate::preflight::DOWNLOAD), "{text}");
}

#[test]
fn an_opened_onshape_download_says_the_app_fetches_onshape_with_or_without_keys() {
    let (_, report) = convert_bundle("plate.onshape-bundle", PLATE);
    let first = &report["items"][0];
    assert_eq!(first["code"], "dutchman.app");
    let line = first["message"].as_str().unwrap();
    says_use_the_app(line);
    assert!(
        line.contains(".onshape-bundle file") && line.contains("already downloaded"),
        "{line}"
    );
    assert!(
        line.contains("can't download from Onshape or open an Onshape link"),
        "{line}"
    );
    assert!(
        line.contains("with or without an Onshape API key (CAD Lifeboat, no keys needed)"),
        "{line}"
    );
    assert_eq!(report["details"]["use_the_dutchman_app"], line);
    // A file that is not an Onshape download gets no such line.
    let (_, cube) = convert(
        "cube.f3d",
        Options::default(),
        &|_, _| Ok(CUBE.into()),
        &|_, _| None,
        None,
    )
    .unwrap();
    assert!(!cube.contains("dutchman.app"), "{cube}");
}

#[test]
fn a_design_with_missing_parts_says_the_plugin_cannot_fetch_them() {
    for inserted in [false, true] {
        let mut report = dutchman_core::Report::default();
        if inserted {
            report.record_missing_inserted_designs(&["Washer".into()]);
        } else {
            report.record_missing_links(&["Bolt".into()]);
        }
        let host = crate::report::host(&report, false);
        assert!(host["summary"].as_str().unwrap().starts_with("Incomplete."));
        let first = &host["items"][0];
        assert_eq!(first["title"], "Use the Dutchman app");
        let line = first["message"].as_str().unwrap();
        says_use_the_app(line);
        assert!(
            line.contains("can't look for or download the missing parts"),
            "{line}"
        );
        assert!(line.contains("Fusion and Google Drive links"), "{line}");
        assert!(host.to_string().contains("Use the Dutchman app"));
    }
}

#[test]
fn the_app_line_survives_a_report_trimmed_to_fit_the_host() {
    let mut report = dutchman_core::Report::default();
    report.record_missing_links(&["Bolt".into()]);
    for n in 0..6000 {
        report.push(
            dutchman_core::Severity::Dropped,
            format!("Feature{n}"),
            "x".repeat(300),
        );
    }
    let text = crate::report::encode(&report, false).unwrap();
    assert!(text.len() <= crate::MAX_REPORT_BYTES);
    let report: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(report["items"][0]["code"], "dutchman.app");
    says_use_the_app(report["items"][0]["message"].as_str().unwrap());
}

#[test]
fn files_the_plugin_does_not_open_say_what_the_app_opens() {
    use dutchman_core::Error;
    let mut seen = Vec::new();
    for (name, error, expect) in [
        (
            "part.step",
            Error::NotSupportedYet {
                format: dutchman_core::Format::Step,
            },
            "opens only Fusion, Inventor, SolidWorks, and FreeCAD files and downloaded Onshape files, one file at a time",
        ),
        (
            "design.url",
            Error::UnknownFormat {
                path: "design.url".into(),
            },
            "can't open a link or download anything",
        ),
        (
            "board.kicad_pcb",
            Error::NotSupportedYet {
                format: dutchman_core::Format::ModuleBoard,
            },
            "can't open circuit boards",
        ),
        (
            "folder.zip",
            Error::UnknownFormat {
                path: "folder.zip".into(),
            },
            "whole folders, and batches",
        ),
    ] {
        let text = crate::notice::failure_in(name, &error);
        says_use_the_app(&text);
        assert!(text.contains(expect), "{name}: {text}");
        seen.push(text);
    }
    assert!(seen[1].contains("Onshape, Fusion, and Google Drive links"));
    assert!(seen[2].contains("electronics boards"));
}

#[test]
fn a_file_or_result_over_the_plugin_size_says_use_the_app() {
    use dutchman_core::Error;
    let too_large = Error::TooLarge {
        path: "big.f3d".into(),
        bytes: 2 << 30,
        limit: 1 << 30,
    };
    let result =
        Error::Encode("Converted design exceeds 256 MiB; convert fewer parts at once".into());
    for error in [too_large, result] {
        let text = crate::notice::failure_in("big.f3d", &error);
        says_use_the_app(&text);
        assert!(
            text.contains("can't take a file or a result this large"),
            "{text}"
        );
    }
}

#[test]
fn a_refused_folder_says_the_app_reads_folders_itself() {
    for text in [
        crate::notice::folder_access("rig.sldasm", "Input folder only"),
        crate::notice::parts_folder_access("rig.sldasm", "no approved directory"),
    ] {
        says_use_the_app(&text);
        assert!(text.contains("SolidCraft said:"), "{text}");
    }
}

#[test]
fn plugin_dialog_can_switch_back_to_english() {
    use crate::settings::field_updates;
    let english: Value = serde_json::from_str(include_str!("../locales/en.json")).unwrap();
    for locale in ["en", "en-US", "en_GB", "EN-ca"] {
        let context = serde_json::json!({"locale": locale}).to_string();
        let patch: Value = serde_json::from_str(&field_updates(None, &context)).unwrap();
        assert_eq!(patch["fields"], english["fields"]);
    }
}

#[test]
fn readable_assembly_summary_includes_all_omissions() {
    let mut report = dutchman_core::Report::default();
    report.set_completeness(dutchman_core::Completeness {
        placed: 4,
        unplaced: [("Spacer".to_owned(), 3)].into(),
        left_out: vec![dutchman_core::LeftOutGroup {
            file: Some("Plate".to_owned()),
            reason: "not found".to_owned(),
            stage: dutchman_core::Stage::Input,
            count: 2,
        }],
        ..Default::default()
    });
    assert_eq!(
        crate::report::readable(&report)["assembly"]["summary"],
        "assembly: 4 of 9 placements placed; 5 left out:"
    );
}
