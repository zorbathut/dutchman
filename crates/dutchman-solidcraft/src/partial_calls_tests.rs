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
    let (model, step, mut mapping) = stopped(&["sketch", "extrude"]);
    if let Ok(history) = &mut mapping.result {
        history.stop = None;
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
