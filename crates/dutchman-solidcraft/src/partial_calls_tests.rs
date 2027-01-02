//! What the check of a partial history asks SolidCraft to compute, on synthetic histories.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]
use super::*;
use serde_json::json;
use std::sync::{Arc, Mutex};

/// One evaluation: its label, the type of each feature with whether it is suppressed, and how
/// many STEP payloads the design holds.
type Call = (String, Vec<(String, bool)>, usize);

/// Answers every design with one 10 mm cube, or with no body when nothing live builds one, and
/// refuses the sketch named `refused`.
#[derive(Debug, Default)]
struct Recording {
    calls: Mutex<Vec<Call>>,
    refused: Option<&'static str>,
}

impl SolidCraftEvaluator for Recording {
    fn evaluate(&self, design: &[u8], _: Duration, label: &str) -> Result<Value, String> {
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(design)).unwrap();
        let doc: Value =
            serde_json::from_reader(archive.by_name("document.json").unwrap()).unwrap();
        let steps = archive
            .file_names()
            .filter_map(Result::ok)
            .filter(|name| name.ends_with(".step"))
            .count();
        let features = doc["features"].as_array().unwrap();
        let rows: Vec<(String, bool)> = features
            .iter()
            .map(|feature| {
                (
                    feature["type"].as_str().unwrap().to_owned(),
                    feature["suppressed"] == true,
                )
            })
            .collect();
        let builds = rows
            .iter()
            .any(|(kind, suppressed)| kind != "sketch" && !suppressed);
        let timeline: Vec<Value> = features
            .iter()
            .filter(|feature| {
                feature["suppressed"] != true
                    && self.refused.is_some_and(|name| feature["name"] == name)
            })
            .map(|feature| json!({"name": feature["name"], "error": "Synthetic refusal"}))
            .collect();
        self.calls
            .lock()
            .unwrap()
            .push((label.to_owned(), rows, steps));
        let bodies = if builds {
            json!([{"name": "Body1", "volume_mm3": 1000.0, "area_mm2": 600.0, "faces": 6,
                "closed": true, "bbox": {"min": [0, 0, 0], "max": [10, 10, 10]}}])
        } else {
            json!([])
        };
        Ok(json!({"bodies": bodies, "timeline": timeline}))
    }

    fn run(&self, _: &[u8], _: &[Value], _: Duration, _: &str) -> Result<Vec<Value>, String> {
        Err("no commands expected".to_owned())
    }
}

/// A stopped history of features of the types `kinds`, one for each source row.
fn stopped(kinds: &[&str]) -> (Model, String, history::Mapping) {
    let model = crate::testing::cube();
    let step = step::restate(&model, &mut Report::default()).unwrap();
    let mut mapping = history::map(&model, &mut Report::default(), SolidCraftVersion::default());
    let mut kept = history::History {
        next_id: kinds.len() as u64 + 1,
        stop: Some("feature \"Later\": not supported yet".to_owned()),
        ..Default::default()
    };
    for (row, kind) in kinds.iter().enumerate() {
        let id = row as u64 + 1;
        kept.features
            .push(json!({"id": id, "type": kind, "name": format!("Step {id}"),
            "suppressed": false}));
        kept.sources.insert(id, row);
    }
    mapping.result = Ok(kept);
    (model, step, mapping)
}

fn writer(host: &Arc<Recording>) -> SolidCraftWriter {
    SolidCraftWriter::new()
        .evaluator(host.clone())
        .target_version(Some(SolidCraftVersion::default()))
}

fn kinds(rows: &[(&str, bool)]) -> Vec<(String, bool)> {
    rows.iter()
        .map(|(kind, suppressed)| ((*kind).to_owned(), *suppressed))
        .collect()
}

#[test]
fn sketches_alone_are_checked_without_the_stored_body() {
    let (model, step, mut mapping) = stopped(&["sketch", "sketch"]);
    let host = Arc::new(Recording::default());
    let check = writer(&host)
        .partial(
            &model,
            &mut mapping,
            &step,
            None,
            &mut Report::default(),
            None,
            None,
        )
        .unwrap();
    assert_eq!(
        *host.calls.lock().unwrap(),
        [(
            "prefix".to_owned(),
            kinds(&[("sketch", false), ("sketch", false)]),
            0
        )]
    );
    // Both sketches stay, and nothing claims they were compared with the stored body.
    assert_eq!(mapping.result.unwrap().features.len(), 2);
    let Check::Partial(why) = &check else {
        panic!("{check:?}");
    };
    assert!(
        why.contains("the full history is not verified") && !why.contains("match"),
        "{why}"
    );
}

#[test]
fn a_step_that_builds_a_body_is_checked_as_before() {
    let (model, step, mut mapping) = stopped(&["sketch", "extrude"]);
    let host = Arc::new(Recording::default());
    let check = writer(&host)
        .partial(
            &model,
            &mut mapping,
            &step,
            None,
            &mut Report::default(),
            None,
            None,
        )
        .unwrap();
    assert!(matches!(check, Check::Partial(_)), "{check:?}");
    assert_eq!(
        *host.calls.lock().unwrap(),
        [(
            "prefix".to_owned(),
            kinds(&[("sketch", false), ("extrude", false), ("import", true)]),
            1
        )]
    );
}

#[test]
fn a_sketch_that_does_not_replay_is_dropped_with_its_reason() {
    let (model, step, mut mapping) = stopped(&["sketch", "sketch"]);
    let host = Arc::new(Recording {
        refused: Some("Step 2"),
        ..Recording::default()
    });
    let check = writer(&host)
        .partial(
            &model,
            &mut mapping,
            &step,
            None,
            &mut Report::default(),
            None,
            None,
        )
        .unwrap();
    assert!(matches!(check, Check::Flattened(_)), "{check:?}");
    let Err(why) = mapping.result else {
        panic!("the refused sketch was kept");
    };
    assert!(
        why.contains("feature \"Step 2\" failed: Synthetic refusal"),
        "{why}"
    );
    assert!(host.calls.lock().unwrap().iter().all(|call| call.2 == 0));
}

/// A history that stops at a round is also measured against the final shape. The import check
/// opens the same design next, so one evaluation of it serves both.
#[test]
fn the_check_of_the_kept_steps_hands_the_final_shape_to_the_import_check() {
    let mut reports = Vec::new();
    for reuse in [false, true] {
        let (model, step, mut mapping) = stopped(&["sketch", "extrude"]);
        if let Ok(history) = &mut mapping.result {
            history.growth = vec![
                history::Growth::Inert,
                history::Growth::Builds,
                history::Growth::Rounds,
            ];
        }
        let host = Arc::new(Recording::default());
        let mut writer = writer(&host);
        writer.reuse_evaluations = reuse;
        let evaluator = writer.final_evaluator();
        let mut report = Report::default();
        let check = writer
            .partial(
                &model,
                &mut mapping,
                &step,
                None,
                &mut report,
                None,
                evaluator.as_ref(),
            )
            .unwrap();
        assert!(matches!(check, Check::Partial(_)), "{check:?}");
        let history = mapping.result.unwrap();
        let original = writer
            .history_design(&model, &history, &step, Live::Original, false)
            .unwrap();
        writer.check_import(&model, &original, &mut report, None, evaluator.as_ref());
        let labels: Vec<String> = host
            .calls
            .lock()
            .unwrap()
            .iter()
            .map(|call| call.0.clone())
            .collect();
        assert_eq!(
            labels,
            if reuse {
                vec!["prefix", "original"]
            } else {
                vec!["prefix", "prefix", "original", "import"]
            }
        );
        reports.push(format!("{check:?} {report:?}"));
    }
    assert_eq!(reports[0], reports[1]);
}

/// Answers the original with cubes at the x positions `original`, and a replay with cubes at
/// `made`; a replay without "Step 3" has them at `earlier`.
#[derive(Debug)]
struct Cubes {
    original: Vec<f64>,
    earlier: Vec<f64>,
    made: Vec<f64>,
}

impl SolidCraftEvaluator for Cubes {
    fn evaluate(&self, design: &[u8], _: Duration, label: &str) -> Result<Value, String> {
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(design)).unwrap();
        let doc: Value =
            serde_json::from_reader(archive.by_name("document.json").unwrap()).unwrap();
        let through_third = doc["features"]
            .as_array()
            .unwrap()
            .iter()
            .any(|feature| feature["name"] == "Step 3");
        let places = if label == "original" {
            &self.original
        } else if through_third {
            &self.made
        } else {
            &self.earlier
        };
        let bodies: Vec<Value> = places
            .iter()
            .enumerate()
            .map(|(at, x)| {
                json!({"name": format!("Body{at}"), "volume_mm3": 1000.0, "area_mm2": 600.0,
                    "faces": 6, "closed": true,
                    "bbox": {"min": [x, 0.0, 0.0], "max": [x + 10.0, 10.0, 10.0]}})
            })
            .collect();
        Ok(json!({"bodies": bodies, "timeline": []}))
    }

    fn run(&self, _: &[u8], _: &[Value], _: Duration, _: &str) -> Result<Vec<Value>, String> {
        Err("no commands expected".to_owned())
    }
}

/// What the check makes of a whole history of one extrude whose replay differs as `why` says.
fn differing(original: &[f64], made: &[f64], why: &str) -> (Check, history::Mapping) {
    differing_steps(&["sketch", "extrude"], false, original, made, why)
}

/// The same for a history of `kinds`. `beyond`: the last step stands for a split whose plane
/// cuts the body beyond the splitting face.
fn differing_steps(
    kinds: &[&str],
    beyond: bool,
    original: &[f64],
    made: &[f64],
    why: &str,
) -> (Check, history::Mapping) {
    let (model, step, mut mapping) = stopped(kinds);
    if let Ok(history) = &mut mapping.result {
        history.stop = None;
        if beyond {
            let last = history.features.last().unwrap()["id"].as_u64().unwrap();
            history.splits_beyond_tool.insert(last, Default::default());
        }
    }
    let host = Arc::new(Cubes {
        original: original.to_vec(),
        earlier: made.to_vec(),
        made: made.to_vec(),
    });
    let check = SolidCraftWriter::new()
        .evaluator(host)
        .target_version(Some(SolidCraftVersion::default()))
        .partial(
            &model,
            &mut mapping,
            &step,
            Some(format!("replay differs ({why})")),
            &mut Report::default(),
            None,
            None,
        )
        .unwrap();
    (check, mapping)
}

fn keeps_the_extrude(mapping: &history::Mapping) -> bool {
    mapping.result.as_ref().is_ok_and(|history| {
        history
            .features
            .iter()
            .any(|feature| feature["type"] == "extrude")
    })
}

#[test]
fn a_history_that_makes_one_of_three_bodies_keeps_its_steps() {
    let (check, mapping) = differing(
        &[0.0, 50.0, 100.0],
        &[50.0],
        "1 bodies replayed, 3 expected",
    );
    assert!(keeps_the_extrude(&mapping));
    let Check::Partial(why) = check else {
        panic!("{check:?}");
    };
    assert!(why.contains("1 of the original's 3 bodies"), "{why}");
    assert!(why.contains("2 other bodies come"), "{why}");
}

#[test]
fn a_body_that_is_none_of_the_originals_is_not_kept() {
    let (_, mapping) = differing(
        &[0.0, 50.0, 100.0],
        &[25.0],
        "1 bodies replayed, 3 expected",
    );
    assert!(!keeps_the_extrude(&mapping));
}

#[test]
fn two_bodies_do_not_both_match_one_original_body() {
    let (_, mapping) = differing(
        &[0.0, 50.0, 100.0],
        &[50.0, 50.0],
        "2 bodies replayed, 3 expected",
    );
    assert!(!keeps_the_extrude(&mapping));
}

#[test]
fn an_original_that_opens_as_a_shell_leaves_the_steps_unchecked() {
    let (check, mapping) = differing(
        &[0.0],
        &[0.0],
        "the original geometry cannot be compared with: SolidCraft gives 0 of its 1 solids a \
         volume; the others open as empty shells; keeping the original geometry",
    );
    assert!(keeps_the_extrude(&mapping));
    let Check::Partial(why) = check else {
        panic!("{check:?}");
    };
    assert!(why.contains("does not open as a closed solid"), "{why}");
}

/// Keeping every step says something of a split only where the finished bodies were compared.
#[test]
fn a_split_beyond_its_tool_goes_when_every_step_stays_uncompared() {
    let steps = ["sketch", "extrude", "extrude"];
    let left = |mapping: &history::Mapping| {
        let features = &mapping.result.as_ref().unwrap().features;
        let extrudes = features.iter().filter(|row| row["type"] == "extrude");
        extrudes.count()
    };
    let open = "the original geometry cannot be compared with: SolidCraft gives 0 of its 1 solids \
                a volume; the others open as empty shells; keeping the original geometry";
    for beyond in [false, true] {
        let (check, mapping) = differing_steps(&steps, beyond, &[0.0], &[0.0], open);
        assert_eq!(left(&mapping), if beyond { 1 } else { 2 }, "{check:?}");
        let said = format!("{check:?}").contains("ends before part of the body");
        assert_eq!(said, beyond, "{check:?}");
    }
    let some = "1 bodies replayed, 3 expected";
    let (check, mapping) = differing_steps(&steps, true, &[0.0, 50.0, 100.0], &[50.0], some);
    assert_eq!(left(&mapping), 2, "{check:?}");
}

/// A whole history of `kinds` whose rows the source lists as mapped, checked against `host`
/// after its replay differed as `why` says.
fn checked_whole(
    model: Option<Model>,
    kinds: &[&str],
    host: Cubes,
    why: &str,
) -> (Check, history::Mapping) {
    let (cube, step, mut mapping) = stopped(kinds);
    mapping.features = kinds
        .iter()
        .map(|kind| FeatureOutcome {
            source_id: None,
            selected_face_ids: Vec::new(),
            fillet_order_evidence: None,
            blend_diagnostics: Vec::new(),
            output: Default::default(),
            name: None,
            kind: (*kind).to_owned(),
            status: FeatureStatus::Mapped,
            reason: None,
            ordinal: None,
            variant: None,
            profile_unverified: false,
            body_unchecked: false,
            reapplied: false,
            final_body: false,
            inferred: None,
            stated: None,
        })
        .collect();
    if let Ok(history) = &mut mapping.result {
        history.stop = None;
        for feature in &mut history.features {
            if feature["type"] == "fillet" {
                feature["edges"] = json!([{}, {}]);
            }
        }
    }
    let check = SolidCraftWriter::new()
        .evaluator(Arc::new(host))
        .target_version(Some(SolidCraftVersion::V0_69_0))
        .partial(
            model.as_ref().unwrap_or(&cube),
            &mut mapping,
            &step,
            Some(format!("replay differs ({why})")),
            &mut Report::default(),
            None,
            None,
        )
        .unwrap();
    (check, mapping)
}

#[test]
fn a_missing_body_confirms_no_step() {
    // The last step makes nothing, though the original has another body.
    let host = Cubes {
        original: vec![0.0, 50.0],
        earlier: vec![0.0],
        made: vec![0.0],
    };
    let (check, mapping) = checked_whole(
        None,
        &["sketch", "extrude", "extrude"],
        host,
        "1 bodies replayed, 2 expected",
    );
    assert_eq!(mapping.result.unwrap().features.len(), 3);
    assert!(mapping.features[1].body_unchecked);
    assert!(mapping.features[2].body_unchecked);
    let Check::Partial(why) = check else {
        panic!("{check:?}");
    };
    assert!(why.contains("1 of the original's 2 bodies"), "{why}");
    assert!(why.contains("could not be confirmed"), "{why}");
    assert!(!why.contains("finished bodies"), "{why}");
}

#[test]
fn a_body_that_a_step_erased_is_not_passed_over() {
    // The first extrude leaves two bodies and the second one only one of them.
    let host = Cubes {
        original: vec![0.0, 50.0],
        earlier: vec![0.0, 50.0],
        made: vec![0.0],
    };
    let (_, mapping) = checked_whole(
        None,
        &["sketch", "extrude", "extrude"],
        host,
        "1 bodies replayed, 2 expected",
    );
    assert!(!mapping.result.is_ok_and(|history| history
        .features
        .iter()
        .any(|feature| feature["name"] == "Step 3")));
}

#[test]
fn an_original_with_one_good_solid_is_still_compared() {
    let why = "the original geometry cannot be compared with: SolidCraft gives 1 of its 2 \
        solids a volume; the others open as empty shells; keeping the original geometry";
    assert!(!verify::original_is_open(why));
    let host = Cubes {
        original: vec![0.0, 50.0],
        earlier: vec![25.0],
        made: vec![25.0],
    };
    let (_, mapping) = checked_whole(None, &["sketch", "extrude"], host, why);
    assert!(!keeps_the_extrude(&mapping));
}

#[test]
fn a_listed_edge_blend_that_still_differs_keeps_the_steps_before_it() {
    let host = Cubes {
        original: vec![0.0],
        earlier: vec![0.0],
        made: vec![0.0],
    };
    let (_, mapping) = checked_whole(
        Some(crate::testing::from_format("solidedge")),
        &["sketch", "extrude", "fillet"],
        host,
        "feature \"Step 3\" failed: with it off, tangent_chain: false, only the picked edges \
         are blended",
    );
    assert!(keeps_the_extrude(&mapping));
    let history = mapping.result.unwrap();
    assert!(history.features.iter().all(|f| f["type"] != "fillet"));
    assert!(history.stop.unwrap().contains("Step 3"));
}

#[test]
fn an_inside_out_original_is_not_an_open_one() {
    assert!(!verify::original_is_open(
        "the original geometry cannot be compared with: SolidCraft reads 1 body inside out, \
         with a negative volume; keeping the original geometry"
    ));
}

/// Answers the original with cubes at the x positions `original`, and a replay with cubes at
/// `made`, with one more at x = 50 when the design imports construction bodies.
#[derive(Debug)]
struct Surface {
    original: Vec<f64>,
    made: Vec<f64>,
}

impl SolidCraftEvaluator for Surface {
    fn evaluate(&self, design: &[u8], _: Duration, label: &str) -> Result<Value, String> {
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(design)).unwrap();
        let doc: Value =
            serde_json::from_reader(archive.by_name("document.json").unwrap()).unwrap();
        let imported = doc["features"]
            .as_array()
            .unwrap()
            .iter()
            .any(|feature| feature["name"] == "Construction bodies");
        let mut places = if label == "original" {
            self.original.clone()
        } else {
            self.made.clone()
        };
        if label != "original" && imported {
            places.push(50.0);
        }
        let bodies: Vec<Value> = places
            .iter()
            .enumerate()
            .map(|(at, x)| {
                json!({"name": format!("Body{at}"), "volume_mm3": 1000.0, "area_mm2": 600.0,
                    "faces": 6, "closed": true,
                    "bbox": {"min": [x, 0.0, 0.0], "max": [x + 10.0, 10.0, 10.0]}})
            })
            .collect();
        Ok(json!({"bodies": bodies, "timeline": []}))
    }

    fn run(&self, _: &[u8], _: &[Value], _: Duration, _: &str) -> Result<Vec<Value>, String> {
        Err("no commands expected".to_owned())
    }
}

/// The full replay check of a history, with the model's body marked and hidden as a
/// construction body when `marked`: the outcome, the history's last feature and the report.
fn checked_with_construction(
    original: &[f64],
    made: &[f64],
    marked: bool,
) -> (verify::Outcome, Value, usize, Report) {
    let (mut model, step, mapping) = stopped(&["sketch", "extrude"]);
    if marked {
        model.ir.geometry.bodies[0].visible = Some(false);
        let id = model.ir.geometry.bodies[0].id.as_str().to_owned();
        model.ir.set_construction_bodies([id].into_iter().collect());
    }
    let mut history = mapping.result.unwrap();
    history.stop = None;
    let writer = SolidCraftWriter::new()
        .evaluator(Arc::new(Surface {
            original: original.to_vec(),
            made: made.to_vec(),
        }))
        .target_version(Some(SolidCraftVersion::default()));
    let written = writer
        .history_design(&model, &history, &step, Live::History, false)
        .unwrap();
    let mut report = Report::default();
    let outcome = writer
        .check_replay(&model, &mut history, &step, &written, None, &mut report)
        .unwrap();
    let last = history.features.last().unwrap().clone();
    (outcome, last, history.features.len(), report)
}

#[test]
fn a_hidden_construction_body_that_no_step_builds_is_no_missing_body() {
    let (outcome, last, features, report) = checked_with_construction(&[0.0, 50.0], &[0.0], true);
    assert_eq!(outcome, verify::Outcome::Matches);
    assert_eq!(features, 3);
    assert_eq!(last["type"], "import");
    assert_eq!(last["name"], "Construction bodies");
    assert_eq!(last["suppressed"], false);
    assert!(report
        .losses()
        .iter()
        .any(|loss| loss.detail.contains("no step builds 1 construction body")));
}

#[test]
fn a_design_body_is_not_passed_over_beside_a_construction_body() {
    for (original, made) in [
        // A design body the history does not make.
        (&[0.0, 25.0, 50.0][..], &[0.0][..]),
        // A design body the history makes in the wrong place.
        (&[0.0, 50.0][..], &[25.0][..]),
    ] {
        let (outcome, _, features, _) = checked_with_construction(original, made, true);
        assert!(
            matches!(outcome, verify::Outcome::Differs(_)),
            "{outcome:?}"
        );
        assert_eq!(features, 2);
    }
}

#[test]
fn a_body_no_decoder_marked_stays_missing() {
    let (outcome, _, features, _) = checked_with_construction(&[0.0, 50.0], &[0.0], false);
    assert!(
        matches!(outcome, verify::Outcome::Differs(_)),
        "{outcome:?}"
    );
    assert_eq!(features, 2);
}

/// The names of the live import's bodies, and those the design written from `history` hides.
fn hidden_in_design(model: &Model, history: &history::History, step: &str) -> (Value, Value) {
    let design = SolidCraftWriter::new()
        .target_version(Some(SolidCraftVersion::default()))
        .history_design(model, history, step, Live::History, false)
        .unwrap();
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(design)).unwrap();
    let doc: Value = serde_json::from_reader(archive.by_name("document.json").unwrap()).unwrap();
    // The design ends with the original as a suppressed import.
    let live = |feature: &&Value| feature["type"] == "import" && feature["suppressed"] == false;
    let features = doc["features"].as_array().unwrap();
    let import = features.iter().find(live).unwrap();
    (
        import["body_names"].clone(),
        doc["visibility"]["hidden_bodies"].clone(),
    )
}

#[test]
fn a_hidden_body_imported_beside_a_rebuilt_step_stays_hidden() {
    for (stated, taken, expected) in [
        (Some("Skin"), "Block", "Skin"),
        // A name of another body would hide that one too.
        (Some("Skin"), "Skin", "Skin (2)"),
        (Some("Body 1"), "Block", "Construction body"),
        (None, "Block", "Construction body"),
    ] {
        let (mut model, step, mapping) = stopped(&["sketch", "extrude"]);
        model.ir.geometry.bodies[0].visible = Some(false);
        model.ir.geometry.bodies[0].name = stated.map(str::to_owned);
        let id = model.ir.geometry.bodies[0].id.as_str().to_owned();
        model.ir.set_construction_bodies([id].into_iter().collect());
        let mut history = mapping.result.unwrap();
        history.stop = None;
        history.features[1]["body_names"] = json!([taken]);
        let (kept, note) = history::base::with_construction(&history, &model).unwrap();
        assert!(
            note.losses()[0].detail.contains("hidden imported shape"),
            "{note:?}"
        );
        let (names, hidden) = hidden_in_design(&model, &kept, &step);
        assert_eq!(names, json!([expected]));
        assert_eq!(hidden, json!([expected]));
    }
}

/// A history of an extrude, an offset surface named Skin and a later extrude, with `stop`.
fn with_surface(stop: Option<&str>) -> (Model, String, history::Mapping) {
    let (model, step, mut mapping) = stopped(&["extrude", "surface_offset", "extrude"]);
    if let Ok(history) = &mut mapping.result {
        history.features[1]["name"] = json!("Skin");
        history.stop = stop.map(str::to_owned);
    }
    (model, step, mapping)
}

fn types(mapping: &history::Mapping) -> Vec<String> {
    mapping.result.as_ref().map_or_else(
        |_| Vec::new(),
        |history| {
            history
                .features
                .iter()
                .map(|f| f["type"].as_str().unwrap().to_owned())
                .collect()
        },
    )
}

#[test]
fn a_refused_offset_surface_is_left_out_of_a_whole_history() {
    let (model, step, mut mapping) = with_surface(None);
    let host = Arc::new(Recording {
        refused: Some("Skin"),
        ..Recording::default()
    });
    let outcome = writer(&host)
        .check_whole(&model, &mut mapping, &step, None, &mut Report::default())
        .unwrap();
    assert_eq!(outcome, Some(verify::Outcome::Matches));
    assert_eq!(types(&mapping), ["extrude", "extrude"]);
    assert!(mapping.result.as_ref().unwrap().stop.is_none());
    assert!(mapping
        .notes
        .losses()
        .iter()
        .any(|loss| loss.detail.contains("the offset surface is left out")));
}

#[test]
fn a_refused_offset_surface_does_not_stop_a_partial_history() {
    let (model, step, mut mapping) = with_surface(Some("feature \"Later\": not supported yet"));
    let host = Arc::new(Recording {
        refused: Some("Skin"),
        ..Recording::default()
    });
    let check = writer(&host)
        .partial(
            &model,
            &mut mapping,
            &step,
            None,
            &mut Report::default(),
            None,
            None,
        )
        .unwrap();
    assert!(matches!(check, Check::Partial(_)), "{check:?}");
    assert_eq!(types(&mapping), ["extrude", "extrude"]);
    assert_eq!(
        mapping.result.unwrap().stop.as_deref(),
        Some("feature \"Later\": not supported yet")
    );
}

/// The cube with its body marked as a hidden construction body, and a second marked body when
/// `two`; a history whose offset surface builds the bodies `built`.
fn surfaces(two: bool, built: &[usize]) -> (Model, history::History, Vec<String>) {
    let (mut model, _, mapping) = stopped(&["surface_offset"]);
    model.ir.geometry.bodies[0].visible = Some(false);
    let mut ids = vec![model.ir.geometry.bodies[0].id.as_str().to_owned()];
    if two {
        let mut other = model.ir.geometry.bodies[0].clone();
        ids.push(format!("{}9", ids[0]));
        other.id = serde_json::from_value(json!(ids[1])).unwrap();
        model.ir.geometry.bodies.push(other);
    }
    model
        .ir
        .set_construction_bodies(ids.iter().cloned().collect());
    let mut history = mapping.result.unwrap();
    history.surface_bodies = built.iter().map(|at| (1, ids[*at].clone())).collect();
    (model, history, ids)
}

#[test]
fn only_the_construction_bodies_that_no_step_builds_are_imported() {
    // Every one is built by a step.
    let (model, history, _) = surfaces(false, &[0]);
    assert!(history::base::with_construction(&history, &model).is_none());
    // None is.
    let (model, history, ids) = surfaces(false, &[]);
    let (kept, _) = history::base::with_construction(&history, &model).unwrap();
    assert_eq!(kept.features.last().unwrap()["_bodies"], json!(ids));
    // One of two is.
    let (model, history, ids) = surfaces(true, &[1]);
    let (kept, note) = history::base::with_construction(&history, &model).unwrap();
    assert_eq!(kept.features.last().unwrap()["_bodies"], json!([ids[0]]));
    assert!(
        note.losses()[0]
            .detail
            .contains("no step builds 1 construction body"),
        "{note:?}"
    );
}

/// Answers every design with one cube, `aside` from its place where a step turns by a negative
/// twist, and counts the designs that do.
#[derive(Debug, Default)]
struct Turned {
    aside: f64,
    negative: Mutex<usize>,
}

impl SolidCraftEvaluator for Turned {
    fn evaluate(&self, design: &[u8], _: Duration, _: &str) -> Result<Value, String> {
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(design)).unwrap();
        let doc: Value =
            serde_json::from_reader(archive.by_name("document.json").unwrap()).unwrap();
        let negative = doc["features"].as_array().unwrap().iter().any(|feature| {
            feature["twist"]
                .as_str()
                .is_some_and(|twist| twist.starts_with('-'))
        });
        let x = if negative {
            *self.negative.lock().unwrap() += 1;
            self.aside
        } else {
            0.0
        };
        Ok(
            json!({"timeline": [], "bodies": [{"name": "Body", "volume_mm3": 1000.0,
            "area_mm2": 600.0, "faces": 6, "closed": true,
            "bbox": {"min": [x, 0.0, 0.0], "max": [x + 10.0, 10.0, 10.0]}}]}),
        )
    }

    fn run(&self, _: &[u8], _: &[Value], _: Duration, _: &str) -> Result<Vec<Value>, String> {
        Err("no commands expected".to_owned())
    }
}

#[test]
fn an_assumed_sense_counts_only_where_its_mirror_image_differs() {
    let check = |assumed: bool, aside: f64| {
        let (model, step, mapping) = stopped(&["sketch", "extrude"]);
        let mut history = mapping.result.unwrap();
        history.stop = None;
        history.features[1]["twist"] = json!("90 deg");
        if assumed {
            history.assume_sense(2);
        }
        let host = Arc::new(Turned {
            aside,
            ..Turned::default()
        });
        let writer = SolidCraftWriter::new()
            .evaluator(host.clone())
            .target_version(Some(SolidCraftVersion::default()));
        let written = writer
            .history_design(&model, &history, &step, Live::History, false)
            .unwrap();
        let mut report = Report::default();
        let outcome = writer
            .check(&model, &history, &step, &written, None, &mut report)
            .unwrap();
        let negative = *host.negative.lock().unwrap();
        (outcome, negative)
    };
    assert_eq!(check(true, 5.0), (verify::Outcome::Matches, 1));
    let (same, tried) = check(true, 0.0);
    assert!(matches!(same, verify::Outcome::Unverified(_)), "{same:?}");
    assert_eq!(tried, 1);
    // A twist that the source states needs no second look.
    assert_eq!(check(false, 0.0), (verify::Outcome::Matches, 0));
}

#[test]
fn a_stored_state_does_not_confirm_an_assumed_sense() {
    let turns = |assumed: bool| {
        let (model, step, mut mapping) = stopped(&["sketch", "extrude"]);
        let history = mapping.result.as_mut().unwrap();
        history.features[1]["twist"] = json!("90 deg");
        let stored = verify::StoredBody {
            lengths: Some([10.0; 3]),
            center: [5.0; 3],
            exact: true,
            volume: Some(1000.0),
            faces: Some(6),
        };
        history.stored_bodies.insert(2, vec![stored]);
        if assumed {
            history.assume_sense(2);
        }
        let host = Arc::new(Recording::default());
        writer(&host)
            .partial(
                &model,
                &mut mapping,
                &step,
                None,
                &mut Report::default(),
                None,
                None,
            )
            .unwrap();
        mapping.result.is_ok_and(|history| {
            history
                .features
                .iter()
                .any(|feature| feature.get("twist").is_some())
        })
    };
    assert!(turns(false));
    assert!(!turns(true));
}
