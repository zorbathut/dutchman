//! Whole conversions of a synthetic Fusion part whose second step names a target body the reader
//! can't identify. The step takes the only body there is, and only the finished shape can keep it.

#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use std::io::Cursor;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use dutchman_core::{FeatureStatus, Format, Model, Report, Writer};
use dutchman_solidcraft::{SolidCraftEvaluator, SolidCraftWriter};
use serde_json::{json, Value};
use zip::ZipArchive;

const SCOPE: &str = "test:design:product-definition#1";

fn feature_id(n: usize) -> String {
    format!("test:design:feature#{n}")
}

fn extrude(n: usize, length: f64, boolean: &Value) -> Value {
    json!({"id": feature_id(n), "name": format!("Step {n}"),
        "suppressed": {"kind": "literal", "value": false},
        "definition": {"operation": {"kind": "extrude", "value": {
            "profile": {"at": {"kind": "input"}, "picks": {"kind": "named", "value": [
                {"target": {"kind": "sketch", "value": format!("test:design:sketch#{n}")}}]}},
            "direction": {"kind": "profile_normal"}, "origin": {"kind": "profile_plane"},
            "span": {"kind": "between", "start": {"kind": "at_origin"},
                "end": {"kind": "amount", "value": {"kind": "literal", "value": length}}},
            "output": {"body": {"kind": "solid"}, "boolean": boolean},
            "native_options": {}, "source_settings": {}}}}})
}

/// A part that ends as a 10 mm cube: its first step makes a body, its second is a cut 4 mm deep
/// into one body that only the source's own reference names. `split_out` when the part was cut
/// out of a design with other components.
fn design(split_out: bool) -> Model {
    part(
        split_out,
        &[
            (14.0, json!({"kind": "new_body"})),
            (4.0, cut(&one_unidentified_body())),
        ],
    )
}

/// The source's own reference to one body, which the reader can't identify.
fn one_unidentified_body() -> Value {
    json!({"kind": "named", "value": [{"target": {"kind": "native", "value": {}},
        "native": {"codec": "test", "value": {"kind": "integers", "value": [7]}}}]})
}

fn cut(picks: &Value) -> Value {
    json!({"kind": "apply", "op": {"kind": "cut"},
        "targets": {"kind": "selected", "at": {"kind": "input"}, "picks": picks}})
}

/// A part that ends as a 10 mm cube, with one extrude for each of `steps`: its length and its
/// Boolean.
fn part(split_out: bool, steps: &[(f64, Value)]) -> Model {
    let numbers = 1..=steps.len();
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../dutchman-core/tests/fixtures/generated_unit_cube.f3d");
    let mut model =
        dutchman_core::read(Format::FusionArchive, &path, &mut Report::default()).unwrap();
    let cube = cadmpeg_ir::examples::unit_cube().unwrap();
    let mut wire = dutchman_core::ir_wire::to_value(&cube).unwrap();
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
        json!({"kind": "after", "value": {"kind": "feature", "value": feature_id(steps.len())}});
    let xyz = |x: f64, y: f64, z: f64| json!({"x": x, "y": y, "z": z});
    let (mut sketches, mut entities) = (Vec::new(), Vec::new());
    for n in numbers.clone() {
        let id = format!("test:design:sketch#{n}");
        sketches.push(
            json!({"id": id, "owner": feature_id(n), "name": format!("Sketch {n}"),
            "plane": {"kind": "placed", "inputs": [], "after": [], "resolved_in": {},
                "resolved": {"origin": xyz(0.0, 0.0, 0.0), "x_axis": xyz(1.0, 0.0, 0.0),
                    "y_axis": xyz(0.0, 1.0, 0.0), "z_axis": xyz(0.0, 0.0, 1.0)}},
            "solve": {"status": "current"}, "loops": [], "native_options": {},
            "source_settings": {}}),
        );
        let corners = [[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]];
        for k in 0..4 {
            let (a, b) = (corners[k], corners[(k + 1) % 4]);
            entities.push(
                json!({"id": format!("test:design:sketch-entity#{n}{k}"), "sketch": id,
                "definition": {"kind": "free", "value": {"kind": "line", "value": {
                    "start": {"u": a[0], "v": a[1]}, "end": {"u": b[0], "v": b[1]}}}},
                "roles": [], "native_options": {}, "source_settings": {}}),
            );
        }
    }
    let members = numbers
        .map(|n| json!({"kind": "feature", "value": feature_id(n)}))
        .collect::<Vec<_>>();
    let design = &mut wire["design"];
    design["scopes"] = json!([{"definition": SCOPE, "roots": ["test:design:timeline#1"],
        "active_arrangements": [], "occurrences": {}, "unproduced": [],
        "current": [{"at": at, "bodies": bodies, "poses": [], "status": "current"}]}]);
    design["containers"] = json!([{"kind": "ordered", "value": {"id": "test:design:timeline#1",
        "kind": "timeline", "folders": [], "rollback": {"kind": "end"},
        "members": members}}]);
    design["features"] = steps
        .iter()
        .enumerate()
        .map(|(at, (length, boolean))| extrude(at + 1, *length, boolean))
        .collect();
    design["sketches"] = json!(sketches);
    design["sketch_entities"] = json!(entities);
    let source = model.ir.source.clone();
    *model.ir = dutchman_core::ir_wire::from_value(wire).unwrap();
    model.ir.source = source;
    model.ir.fragment = split_out;
    model
}

/// Answers as SolidCraft would: the source's own body when no step is live, the first step's box,
/// and the box the second step leaves, `cut` mm tall.
#[derive(Debug)]
struct Boxes {
    first: f64,
    cut: f64,
}

impl SolidCraftEvaluator for Boxes {
    fn evaluate(&self, design: &[u8], _: Duration, _: &str) -> Result<Value, String> {
        let mut archive = ZipArchive::new(Cursor::new(design)).unwrap();
        let document: Value =
            serde_json::from_reader(archive.by_name("document.json").unwrap()).unwrap();
        let live = document["features"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|feature| feature["type"] == "extrude" && feature["suppressed"] != true)
            .count();
        let height = match live {
            0 => 10.0,
            1 => self.first,
            _ => self.cut,
        };
        Ok(
            json!({"bodies": [{"name": "Body1", "volume_mm3": 100.0 * height,
            "area_mm2": 200.0 + 40.0 * height, "faces": 6, "face_types": {"plane": 6},
            "closed": true, "center_of_mass": [5.0, 5.0, height / 2.0],
            "bbox": {"min": [0.0, 0.0, 0.0], "max": [10.0, 10.0, height]}}],
            "timeline": [], "total": {"faces": 6}}),
        )
    }

    fn run(&self, _: &[u8], _: &[Value], _: Duration, _: &str) -> Result<Vec<Value>, String> {
        Err("scripted host without commands".to_owned())
    }
}

/// The status of both steps, and why the second one stopped.
fn converted(split_out: bool, first: f64, cut: f64) -> (Vec<FeatureStatus>, Option<String>) {
    let mut report = Report::default();
    SolidCraftWriter::new()
        .evaluator(Arc::new(Boxes { first, cut }))
        .write(&design(split_out), &mut Vec::new(), &mut report)
        .unwrap();
    let steps: Vec<_> = report
        .outcome()
        .unwrap()
        .features
        .iter()
        .filter(|feature| feature.kind == "extrude")
        .collect();
    let why = steps.last().unwrap().reason.clone();
    (steps.iter().map(|step| step.status).collect(), why)
}

#[test]
fn the_finished_shape_keeps_a_step_on_the_only_body() {
    let _integration_test = crate::parallel_test();
    for split_out in [false, true] {
        let (steps, _) = converted(split_out, 14.0, 10.0);
        assert_eq!(steps, [FeatureStatus::Mapped; 2], "split out: {split_out}");
    }
}

#[test]
fn a_finished_shape_that_differs_keeps_no_step_on_the_body_the_cut_changes() {
    let _integration_test = crate::parallel_test();
    // The original holds the body only as the right cut left it, so nothing shows whether the
    // first step is right.
    let (steps, why) = converted(false, 14.0, 12.0);
    assert_eq!(steps, [FeatureStatus::Blocked; 2]);
    let why = why.unwrap();
    assert!(why.contains("no step could be confirmed"), "{why}");
}

/// The cut belongs to this component, but changes a body of the other one: this part ends as
/// its first step left it.
#[test]
fn a_cut_into_another_components_body_does_not_change_the_only_body_here() {
    let _integration_test = crate::parallel_test();
    let (steps, why) = converted(true, 10.0, 6.0);
    assert_eq!(steps, [FeatureStatus::Mapped, FeatureStatus::Blocked]);
    assert!(why.unwrap().contains("its target body can't be identified"));
}

/// Answers for a block 18 mm tall and two cuts of 4 mm into it. `parts` is how many bodies the
/// first cut leaves; without it that state can't be measured.
#[derive(Debug)]
struct Pieces {
    parts: Option<usize>,
}

impl SolidCraftEvaluator for Pieces {
    fn evaluate(&self, design: &[u8], _: Duration, _: &str) -> Result<Value, String> {
        let mut archive = ZipArchive::new(Cursor::new(design)).unwrap();
        let document: Value =
            serde_json::from_reader(archive.by_name("document.json").unwrap()).unwrap();
        let live = document["features"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|feature| feature["type"] == "extrude" && feature["suppressed"] != true)
            .count();
        let (height, parts) = match live {
            1 => (18.0, 1),
            2 => (14.0, self.parts.ok_or("no measurement")?),
            _ => (10.0, 1),
        };
        let width = 10.0 / parts as f64;
        let bodies: Vec<Value> = (0..parts)
            .map(|at| {
                let low = width * at as f64;
                json!({"name": format!("Body{}", at + 1), "volume_mm3": width * 10.0 * height,
                    "area_mm2": 2.0 * (width * 10.0 + (width + 10.0) * height), "faces": 6,
                    "face_types": {"plane": 6}, "closed": true,
                    "center_of_mass": [low + width / 2.0, 5.0, height / 2.0],
                    "bbox": {"min": [low, 0.0, 0.0], "max": [low + width, 10.0, height]}})
            })
            .collect();
        Ok(json!({"bodies": bodies, "timeline": [], "total": {"faces": 6 * parts}}))
    }

    fn run(&self, _: &[u8], _: &[Value], _: Duration, _: &str) -> Result<Vec<Value>, String> {
        Err("scripted host without commands".to_owned())
    }
}

/// The status of two cuts whose target bodies are unread, in order, and why each stopped.
fn two_cuts(writer: &SolidCraftWriter) -> [(FeatureStatus, Option<String>); 2] {
    let unread = cut(&json!({"kind": "unread"}));
    let steps = [
        (18.0, json!({"kind": "new_body"})),
        (4.0, unread.clone()),
        (4.0, unread),
    ];
    let mut report = Report::default();
    writer
        .write(&part(false, &steps), &mut Vec::new(), &mut report)
        .unwrap();
    let features = &report.outcome().unwrap().features;
    let extrudes: Vec<_> = features
        .iter()
        .filter(|feature| feature.kind == "extrude")
        .map(|feature| (feature.status, feature.reason.clone()))
        .collect();
    let [_, first, second] = <[_; 3]>::try_from(extrudes).unwrap();
    [first, second]
}

#[test]
fn a_cut_with_an_unread_target_stays_where_the_steps_before_it_leave_one_body() {
    let _integration_test = crate::parallel_test();
    let writer = SolidCraftWriter::new().evaluator(Arc::new(Pieces { parts: Some(1) }));
    let kept = (FeatureStatus::Mapped, None);
    assert_eq!(two_cuts(&writer), [kept.clone(), kept]);
}

/// The finished shape is the original's in both cases, so only the count tells.
#[test]
fn a_cut_with_an_unread_target_stops_the_history_after_a_cut_that_parted_the_body() {
    let _integration_test = crate::parallel_test();
    for (parts, why) in [
        (Some(2), "the steps before it end with 2 bodies"),
        (None, "SolidCraft could not count the bodies before it"),
    ] {
        let writer = SolidCraftWriter::new().evaluator(Arc::new(Pieces { parts }));
        let [first, (status, reason)] = two_cuts(&writer);
        assert_eq!(first, (FeatureStatus::Mapped, None), "{parts:?}");
        assert_eq!(status, FeatureStatus::Blocked, "{parts:?}");
        assert!(
            reason.as_ref().is_some_and(|r| r.contains(why)),
            "{reason:?}"
        );
    }
}

#[test]
fn a_cut_with_an_unread_target_stops_the_history_without_a_check() {
    let _integration_test = crate::parallel_test();
    let writer = SolidCraftWriter::new().verification(dutchman_solidcraft::Verification::Off);
    let [(status, reason), _] = two_cuts(&writer);
    assert_eq!(status, FeatureStatus::Blocked);
    assert!(reason.unwrap().contains("could not count the bodies"));
}
