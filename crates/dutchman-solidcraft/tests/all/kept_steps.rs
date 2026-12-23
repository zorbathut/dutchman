//! Whole conversions of a synthetic Fusion part whose finished shape differs from its rebuilt
//! history. One step takes the whole of a sketch with two squares, which is an assumption. The
//! part is built in code over cadmpeg's 10 mm example cube.

#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use std::io::Cursor;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use dutchman_core::{FeatureStatus, Format, Model, Report, Writer};
use dutchman_solidcraft::{SolidCraftEvaluator, SolidCraftWriter};
use serde_json::{json, Value};
use zip::ZipArchive;
use FeatureStatus::{Blocked, Mapped};

const SCOPE: &str = "test:design:product-definition#1";

fn feature_id(n: usize) -> String {
    format!("test:design:feature#{n}")
}

/// Step `n`, an extrude of its own sketch: a new body, or a cut where `cut`.
fn extrude(n: usize, cut: bool) -> Value {
    let boolean = if cut {
        json!({"kind": "apply", "op": {"kind": "cut"}, "targets": {"kind": "all"}})
    } else {
        json!({"kind": "new_body"})
    };
    json!({"id": feature_id(n), "name": format!("Step {n}"),
        "suppressed": {"kind": "literal", "value": false},
        "definition": {"operation": {"kind": "extrude", "value": {
            "profile": {"at": {"kind": "input"}, "picks": {"kind": "named", "value": [
                {"target": {"kind": "sketch", "value": format!("test:design:sketch#{n}")}}]}},
            "direction": {"kind": "profile_normal"}, "origin": {"kind": "profile_plane"},
            "span": {"kind": "between", "start": {"kind": "at_origin"},
                "end": {"kind": "amount", "value": {"kind": "literal", "value": 10.0}}},
            "output": {"body": {"kind": "solid"}, "boolean": boolean},
            "native_options": {}, "source_settings": {}}}}})
}

/// A part with one step for each of `cuts`, whose last one takes a sketch with two squares.
/// `state`: the file stores the body after the first step.
fn part(cuts: &[bool], state: bool) -> Model {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../dutchman-core/tests/fixtures/generated_unit_cube.f3d");
    let mut model =
        dutchman_core::read(Format::FusionArchive, &path, &mut Report::default()).unwrap();
    let cube = cadmpeg_ir::examples::unit_cube().unwrap();
    let mut wire = dutchman_core::ir_wire::to_value(&cube).unwrap();
    let geometry = wire["geometry"].clone();
    let bodies = json!(["synthetic:cube:body#0"]);
    let definitions = wire["model"]["product_definitions"].as_array_mut().unwrap();
    for definition in definitions.iter_mut() {
        definition["bodies"] = json!([]);
    }
    definitions.push(
        json!({"id": SCOPE, "storage": {"kind": "embedded"}, "bom_properties": {},
        "bodies": bodies, "occurrences": [], "instance_bodies": []}),
    );
    let at =
        |n: usize| json!({"kind": "after", "value": {"kind": "feature", "value": feature_id(n)}});
    let xyz = |x: f64, y: f64, z: f64| json!({"x": x, "y": y, "z": z});
    let (mut sketches, mut entities) = (Vec::new(), Vec::new());
    for n in 1..=cuts.len() {
        let id = format!("test:design:sketch#{n}");
        let squares: &[f64] = if n == cuts.len() {
            &[0.0, 20.0]
        } else {
            &[0.0]
        };
        let loops: Vec<_> = (0..squares.len())
            .map(|square| {
                let uses: Vec<_> = (0..4)
                    .map(|k| json!({"entity": format!("test:design:sketch-entity#{n}{square}{k}")}))
                    .collect();
                json!({"kind": "boundary", "value": uses})
            })
            .collect();
        sketches.push(
            json!({"id": id, "owner": feature_id(n), "name": format!("Sketch {n}"),
            "plane": {"kind": "placed", "inputs": [], "after": [], "resolved_in": {},
                "resolved": {"origin": xyz(0.0, 0.0, 0.0), "x_axis": xyz(1.0, 0.0, 0.0),
                    "y_axis": xyz(0.0, 1.0, 0.0), "z_axis": xyz(0.0, 0.0, 1.0)}},
            "solve": {"status": "current"}, "loops": loops, "native_options": {},
            "source_settings": {}}),
        );
        for (square, x) in squares.iter().enumerate() {
            let corners = [[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]];
            for k in 0..4 {
                let (a, b) = (corners[k], corners[(k + 1) % 4]);
                entities.push(
                    json!({"id": format!("test:design:sketch-entity#{n}{square}{k}"),
                    "sketch": id, "definition": {"kind": "free", "value": {"kind": "line",
                        "value": {"start": {"u": x + a[0], "v": a[1]},
                            "end": {"u": x + b[0], "v": b[1]}}}},
                    "roles": [], "native_options": {}, "source_settings": {}}),
                );
            }
        }
    }
    let design = &mut wire["design"];
    design["scopes"] = json!([{"definition": SCOPE, "roots": ["test:design:timeline#1"],
        "active_arrangements": [], "occurrences": {}, "unproduced": [],
        "current": [{"at": at(cuts.len()), "bodies": bodies, "poses": [], "status": "current"}]}]);
    design["containers"] = json!([{"kind": "ordered", "value": {"id": "test:design:timeline#1",
        "kind": "timeline", "folders": [], "rollback": {"kind": "end"},
        "members": (1..=cuts.len())
            .map(|n| json!({"kind": "feature", "value": feature_id(n)}))
            .collect::<Vec<_>>()}}]);
    design["features"] = cuts
        .iter()
        .enumerate()
        .map(|(at, cut)| extrude(at + 1, *cut))
        .collect();
    design["sketches"] = json!(sketches);
    design["sketch_entities"] = json!(entities);
    if state {
        design["evaluations"] = json!([{"id": "test:design:evaluation#1", "scope": SCOPE,
            "status": "current", "of": {"kind": "state", "value": at(1)},
            "content": {"base": {"kind": "empty"}, "delta": {"records": geometry, "removed": [],
                "names": [], "owners": {}, "members": {}, "instance_bodies": [], "poses": []}}}]);
    }
    let source = model.ir.source.clone();
    *model.ir = dutchman_core::ir_wire::from_value(wire).unwrap();
    model.ir.source = source;
    model
}

/// One box: its name, where it starts along X, and its height.
type Block = (&'static str, f64, f64);

/// Answers as SolidCraft would: `original` when no step is live, else what `replay` gives for
/// the numbers of the live steps.
struct Blocks {
    original: Vec<Block>,
    replay: fn(&[usize]) -> Vec<Block>,
}

impl std::fmt::Debug for Blocks {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Blocks")
    }
}

impl SolidCraftEvaluator for Blocks {
    fn evaluate(&self, design: &[u8], _: Duration, _: &str) -> Result<Value, String> {
        let mut archive = ZipArchive::new(Cursor::new(design)).unwrap();
        let document: Value =
            serde_json::from_reader(archive.by_name("document.json").unwrap()).unwrap();
        let live: Vec<usize> = document["features"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|feature| feature["type"] == "extrude" && feature["suppressed"] != true)
            .map(|feature| {
                let name = feature["name"].as_str().unwrap();
                name.trim_start_matches("Step ").parse().unwrap()
            })
            .collect();
        let blocks = if live.is_empty() {
            self.original.clone()
        } else {
            (self.replay)(&live)
        };
        let bodies: Vec<Value> = blocks
            .iter()
            .map(|(name, x, height)| {
                json!({"name": name, "volume_mm3": 100.0 * height,
                    "area_mm2": 200.0 + 40.0 * height, "faces": 6, "face_types": {"plane": 6},
                    "closed": true, "center_of_mass": [x + 5.0, 5.0, height / 2.0],
                    "bbox": {"min": [x, 0.0, 0.0], "max": [x + 10.0, 10.0, height]}})
            })
            .collect();
        Ok(json!({"bodies": bodies, "timeline": [], "total": {"faces": 6 * blocks.len()}}))
    }

    fn run(&self, _: &[u8], _: &[Value], _: Duration, _: &str) -> Result<Vec<Value>, String> {
        Err("scripted host without commands".to_owned())
    }
}

/// The status of each step, whether it is marked as not compared, and the reasons.
fn converted(model: &Model, host: Blocks) -> (Vec<FeatureStatus>, Vec<bool>, Vec<String>) {
    let mut report = Report::default();
    SolidCraftWriter::new()
        .evaluator(Arc::new(host))
        .write(model, &mut Vec::new(), &mut report)
        .unwrap();
    let steps: Vec<_> = report
        .outcome()
        .unwrap()
        .features
        .iter()
        .filter(|feature| feature.kind == "extrude")
        .collect();
    (
        steps.iter().map(|step| step.status).collect(),
        steps.iter().map(|step| step.body_unchecked).collect(),
        steps
            .iter()
            .map(|step| step.reason.clone().unwrap_or_default())
            .collect(),
    )
}

/// Step 1 makes body A, step 2 makes body B, and step 3 cuts A from 14 mm down to 12 mm.
fn cut_of_the_first(live: &[usize]) -> Vec<Block> {
    let mut blocks = Vec::new();
    if live.contains(&1) {
        blocks.push(("A", 0.0, if live.contains(&3) { 12.0 } else { 14.0 }));
    }
    if live.contains(&2) {
        blocks.push(("B", 50.0, 10.0));
    }
    blocks
}

#[test]
fn an_error_in_the_assumed_step_keeps_the_steps_on_an_untouched_body() {
    let _integration_test = crate::parallel_test();
    let host = Blocks {
        original: vec![("One", 0.0, 10.0), ("Two", 50.0, 10.0)],
        replay: cut_of_the_first,
    };
    let (steps, unchecked, why) = converted(&part(&[false, false, true], false), host);
    // Step 1 made the body that step 3 changes, so nothing shows whether it is right.
    assert_eq!(steps, [Blocked, Mapped, Blocked], "{why:?}");
    assert_eq!(unchecked, [false; 3], "step 2 was compared");
    assert!(why[0].contains("could not be compared"), "{why:?}");
    assert!(
        why[2].contains("Step 3") && why[2].contains("several profiles"),
        "{why:?}"
    );
}

#[test]
fn an_error_before_the_assumed_step_keeps_no_wrong_step() {
    let _integration_test = crate::parallel_test();
    // The original has the second body 13 mm tall: step 2 is wrong, not only step 3.
    let host = Blocks {
        original: vec![("One", 0.0, 12.0), ("Two", 50.0, 13.0)],
        replay: cut_of_the_first,
    };
    let (steps, _, why) = converted(&part(&[false, false, true], false), host);
    assert_eq!(steps, [Blocked; 3], "{why:?}");
    assert!(
        why[1].contains("no step could be confirmed") && why[1].contains("\"B\""),
        "{why:?}"
    );
}

#[test]
fn a_body_the_assumed_step_only_adds_to_the_part_leaves_the_others_compared() {
    let _integration_test = crate::parallel_test();
    fn replay(live: &[usize]) -> Vec<Block> {
        [("A", 0.0, 14.0), ("B", 50.0, 10.0), ("C", 90.0, 10.0)]
            .into_iter()
            .enumerate()
            .filter(|(at, _)| live.contains(&(at + 1)))
            .map(|(_, block)| block)
            .collect()
    }
    let host = |first: f64| Blocks {
        original: vec![
            ("One", 0.0, first),
            ("Two", 50.0, 10.0),
            ("Three", 90.0, 5.0),
        ],
        replay,
    };
    let model = part(&[false; 3], false);
    let (steps, unchecked, why) = converted(&model, host(14.0));
    assert_eq!(steps, [Mapped, Mapped, Blocked], "{why:?}");
    assert_eq!(unchecked, [false; 3]);
    // One of the earlier bodies is wrong: the other one's match doesn't clear them.
    let (steps, _, why) = converted(&model, host(15.0));
    assert_eq!(steps, [Blocked; 3], "{why:?}");
}

#[test]
fn a_part_with_one_body_that_the_assumed_step_changes_keeps_nothing() {
    let _integration_test = crate::parallel_test();
    let host = Blocks {
        original: vec![("One", 0.0, 10.0)],
        replay: |live| vec![("A", 0.0, if live.contains(&2) { 12.0 } else { 14.0 })],
    };
    let (steps, _, why) = converted(&part(&[false, true], false), host);
    assert_eq!(steps, [Blocked; 2], "{why:?}");
    assert!(
        why[0].contains("no step could be confirmed")
            && why[0].contains("changes every body the earlier steps leave"),
        "{why:?}"
    );
}

#[test]
fn a_file_with_a_stored_state_is_checked_against_that() {
    let _integration_test = crate::parallel_test();
    // The file stores the 10 mm cube after step 1, and step 1 rebuilds it.
    let host = |first: f64| Blocks {
        original: vec![("One", 0.0, 10.0)],
        replay: if first == 10.0 {
            |live| vec![("A", 0.0, if live.contains(&2) { 12.0 } else { 10.0 })]
        } else {
            |live| vec![("A", 0.0, if live.contains(&2) { 12.0 } else { 14.0 })]
        },
    };
    let model = part(&[false, true], true);
    let (steps, unchecked, why) = converted(&model, host(10.0));
    assert_eq!(steps, [Mapped, Blocked], "{why:?}");
    assert_eq!(unchecked, [false; 2]);
    assert!(
        why[1].contains("the last step that matches the bodies the source stores"),
        "{why:?}"
    );
    // A step that differs from its stored state goes, for that reason.
    let (steps, _, why) = converted(&model, host(14.0));
    assert_eq!(steps, [Blocked; 2], "{why:?}");
    assert!(
        why[0].contains("body differs from the source after this feature")
            && !why[0].contains("no step could be confirmed"),
        "{why:?}"
    );
}
