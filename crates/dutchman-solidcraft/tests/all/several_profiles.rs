//! Whole conversions of synthetic designs whose extrude names only its sketch, which has several
//! separate profiles. A scripted host builds the boxes the written design describes, so each
//! reading of the sketch gives the solids it would give in SolidCraft.

#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use std::io::Cursor;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use dutchman_core::{FeatureStatus, Format, InferredAgainst, Model, Report, Severity, Writer};
use dutchman_solidcraft::{SolidCraftEvaluator, SolidCraftWriter};
use serde_json::{json, Value};
use zip::ZipArchive;

const SCOPE: &str = "test:design:product-definition#1";
const HEIGHT: f64 = 10.0;
const REFUSED: &str = "its profile is the whole of a sketch with several profiles, and \
    SolidCraft's check could not confirm which it takes";

/// A rectangle: its lowest corner, then its sides.
type Rect = [f64; 4];

/// A 10 mm square at `x`.
fn square(x: f64) -> Rect {
    [x, 0.0, 10.0, 10.0]
}

fn feature_id(n: usize) -> String {
    format!("test:design:feature#{n}")
}

/// The example cube as a box over `rect`, with ids of its own.
fn block(cube: &Value, index: usize, rect: Rect) -> Value {
    fn place(value: &mut Value, rect: Rect) {
        match value {
            Value::Object(fields) => {
                for (key, child) in fields {
                    let point = matches!(key.as_str(), "position" | "origin" | "center");
                    if point && child.get("x").is_some() {
                        for (axis, low, side) in [("x", rect[0], rect[2]), ("y", rect[1], rect[3])]
                        {
                            let at = child[axis].as_f64().unwrap();
                            child[axis] = json!(low + at / 10.0 * side);
                        }
                    } else {
                        place(child, rect);
                    }
                }
            }
            Value::Array(rows) => rows.iter_mut().for_each(|row| place(row, rect)),
            _ => {}
        }
    }
    let text = cube
        .to_string()
        .replace("synthetic:cube:", &format!("synthetic:block{index}:"));
    let mut geometry: Value = serde_json::from_str(&text).unwrap();
    place(&mut geometry, rect);
    geometry
}

/// What one design states.
struct Design<'a> {
    /// The rectangles of the sketch, one closed loop each.
    sketch: &'a [Rect],
    /// The bodies the source has after the extrude, as the rectangles they stand on.
    bodies: &'a [Rect],
    /// Whether it stores that state.
    stored: bool,
    /// Whether a step Dutchman can't map follows.
    followed: bool,
}

impl Design<'_> {
    fn model(&self) -> Model {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../dutchman-core/tests/fixtures/generated_unit_cube.f3d");
        let mut model =
            dutchman_core::read(Format::FusionArchive, &path, &mut Report::default()).unwrap();
        let cube = cadmpeg_ir::examples::unit_cube().unwrap();
        let mut wire = dutchman_core::ir_wire::to_value(&cube).unwrap();
        let mut all = wire["geometry"].clone();
        for rows in all.as_object_mut().unwrap().values_mut() {
            *rows = json!([]);
        }
        let mut bodies = Vec::new();
        for (index, rect) in self.bodies.iter().enumerate() {
            let one = block(&wire["geometry"], index, *rect);
            bodies.push(json!(format!("synthetic:block{index}:body#0")));
            for (arena, rows) in all.as_object_mut().unwrap() {
                let more = one[arena].as_array().unwrap().iter().cloned();
                rows.as_array_mut().unwrap().extend(more);
            }
        }
        wire["geometry"] = all.clone();
        let definitions = wire["model"]["product_definitions"].as_array_mut().unwrap();
        for definition in definitions.iter_mut() {
            definition["bodies"] = json!([]);
        }
        definitions.push(
            json!({"id": SCOPE, "storage": {"kind": "embedded"}, "bom_properties": {},
            "bodies": bodies, "occurrences": [], "instance_bodies": []}),
        );
        let last = if self.followed { 2 } else { 1 };
        let at = |n: usize| json!({"kind": "after", "value": {"kind": "feature", "value": feature_id(n)}});
        let xyz = |x: f64, y: f64, z: f64| json!({"x": x, "y": y, "z": z});
        let mut entities = Vec::new();
        let mut loops = Vec::new();
        for (index, [x, y, width, depth]) in self.sketch.iter().copied().enumerate() {
            let corners = [
                [x, y],
                [x + width, y],
                [x + width, y + depth],
                [x, y + depth],
            ];
            let mut ring = Vec::new();
            for side in 0..4 {
                let id = format!("test:design:sketch-entity#{index}.{side}");
                let (a, b) = (corners[side], corners[(side + 1) % 4]);
                ring.push(json!({"entity": id, "reversed": false}));
                entities.push(json!({"id": id, "sketch": "test:design:sketch#1",
                    "definition": {"kind": "free", "value": {"kind": "line", "value": {
                        "start": {"u": a[0], "v": a[1]}, "end": {"u": b[0], "v": b[1]}}}},
                    "roles": [], "native_options": {}, "source_settings": {}}));
            }
            loops.push(json!({"kind": "boundary", "value": ring}));
        }
        let members: Vec<Value> = (1..=last)
            .map(|n| json!({"kind": "feature", "value": feature_id(n)}))
            .collect();
        let mut features = vec![json!({"id": feature_id(1), "name": "Blocks",
            "definition": {"operation": {"kind": "extrude", "value": {
                "profile": {"at": {"kind": "input"}, "picks": {"kind": "named", "value": [
                    {"target": {"kind": "sketch", "value": "test:design:sketch#1"}}]}},
                "direction": {"kind": "profile_normal"}, "origin": {"kind": "profile_plane"},
                "span": {"kind": "between", "start": {"kind": "at_origin"},
                    "end": {"kind": "amount", "value": {"kind": "literal", "value": HEIGHT}}},
                "output": {"body": {"kind": "solid"}, "boolean": {"kind": "new_body"}},
                "native_options": {}, "source_settings": {}}}}})];
        if self.followed {
            features.push(json!({"id": feature_id(2), "name": "Unmapped",
                "definition": {"operation": {"kind": "native", "value": {"kind": "f3d:Align",
                    "native_options": {}, "source_settings": {}}}}}));
        }
        let design = &mut wire["design"];
        design["scopes"] = json!([{"definition": SCOPE, "roots": ["test:design:timeline#1"],
            "active_arrangements": [], "occurrences": {}, "unproduced": [],
            "current": [{"at": at(last), "bodies": bodies, "poses": [], "status": "current"}]}]);
        design["containers"] = json!([{"kind": "ordered", "value": {"id": "test:design:timeline#1",
            "kind": "timeline", "members": members, "folders": [], "rollback": {"kind": "end"}}}]);
        design["features"] = json!(features);
        design["sketches"] = json!([{"id": "test:design:sketch#1", "owner": feature_id(1),
            "name": "Outline",
            "plane": {"kind": "placed", "inputs": [], "after": [], "resolved_in": {},
                "resolved": {"origin": xyz(0.0, 0.0, 0.0), "x_axis": xyz(1.0, 0.0, 0.0),
                    "y_axis": xyz(0.0, 1.0, 0.0), "z_axis": xyz(0.0, 0.0, 1.0)}},
            "solve": {"status": "current"}, "loops": loops, "native_options": {},
            "source_settings": {}}]);
        design["sketch_entities"] = json!(entities);
        design["evaluations"] = if self.stored {
            json!([{"id": "test:design:evaluation#1", "scope": SCOPE, "status": "current",
                "of": {"kind": "state", "value": at(1)},
                "content": {"base": {"kind": "empty"}, "delta": {"records": all, "removed": [],
                    "names": [], "owners": {}, "members": {}, "instance_bodies": [],
                    "poses": []}}}])
        } else {
            json!([])
        };
        let source = model.ir.source.clone();
        *model.ir = dutchman_core::ir_wire::from_value(wire).unwrap();
        model.ir.source = source;
        model
    }
}

/// What the host measures of where a body is.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Sight {
    Clear,
    /// Every box is at the origin, and only the center of mass says where the body is, as for
    /// one of two mirrored holes in a plate: the plate's box, volume and faces are the same.
    MassOnly,
    /// Nothing does: every reading makes one and the same solid.
    None,
}

/// Builds the boxes of a written design: one for every loop its live extrudes take. A design
/// without a live extrude holds the source's own bodies.
#[derive(Debug)]
struct Boxes {
    original: Vec<Rect>,
    /// Says nothing of the design that takes this many profiles.
    silent_at: Option<usize>,
    /// How well it tells bodies at two places apart.
    sight: Sight,
    /// How many profiles each replayed design took.
    replays: Mutex<Vec<usize>>,
}

impl Boxes {
    fn new(original: &[Rect]) -> Self {
        Self {
            original: original.to_vec(),
            silent_at: None,
            sight: Sight::Clear,
            replays: Mutex::default(),
        }
    }

    /// The rectangles of the sketch, and the ones the extrude takes of them.
    fn taken(document: &Value) -> Option<Vec<Rect>> {
        let features = document["features"].as_array().unwrap();
        let extrude = features
            .iter()
            .find(|feature| feature["type"] == "extrude" && feature["suppressed"] != true)?;
        let sketch = features
            .iter()
            .find(|feature| feature["id"] == extrude["sketch"])
            .unwrap();
        let points = sketch["sketch"]["points"].as_array().unwrap();
        // Lines that share a point are one rectangle: the points it uses and its lines' ids.
        let mut rings: Vec<(Vec<u64>, Vec<String>)> = Vec::new();
        for line in sketch["sketch"]["curves"].as_array().unwrap() {
            let ends = [line["a"].as_u64().unwrap(), line["b"].as_u64().unwrap()];
            let id = line["id"].to_string();
            let mut joined = (ends.to_vec(), vec![id]);
            let (touching, apart) = rings
                .into_iter()
                .partition::<Vec<_>, _>(|(used, _)| ends.iter().any(|end| used.contains(end)));
            rings = apart;
            for (used, ids) in touching {
                joined.0.extend(used);
                joined.1.extend(ids);
            }
            rings.push(joined);
        }
        let profiles = &extrude["profiles"];
        let text = profiles.to_string();
        let taken = rings
            .iter()
            .filter(|(_, ids)| {
                profiles["type"] == "all" || ids.iter().any(|id| text.contains(id.as_str()))
            })
            .map(|(used, _)| {
                let along = |axis: usize| -> (f64, f64) {
                    let places = used.iter().map(|index| {
                        let point = &points[usize::try_from(*index).unwrap()];
                        point["pos"][axis].as_f64().unwrap()
                    });
                    places.fold((f64::MAX, f64::MIN), |(low, high), at| {
                        (low.min(at), high.max(at))
                    })
                };
                let ((left, right), (front, back)) = (along(0), along(1));
                [left, front, right - left, back - front]
            })
            .collect();
        Some(taken)
    }

    fn body(&self, name: &str, [x, y, width, depth]: Rect) -> Value {
        let mass = if self.sight == Sight::None { 0.0 } else { x };
        let x = if self.sight == Sight::Clear { x } else { 0.0 };
        json!({"name": name, "volume_mm3": width * depth * HEIGHT,
            "area_mm2": 2.0 * (width * depth + width * HEIGHT + depth * HEIGHT),
            "faces": 6, "face_types": {"plane": 6}, "closed": true,
            "center_of_mass": [mass + width / 2.0, y + depth / 2.0, HEIGHT / 2.0],
            "bbox": {"min": [x, y, 0.0], "max": [x + width, y + depth, HEIGHT]}})
    }

    fn bodies(&self, name: &str, rects: &[Rect]) -> Vec<Value> {
        rects
            .iter()
            .enumerate()
            .map(|(index, rect)| self.body(&format!("{name} {index}"), *rect))
            .collect()
    }

    fn document(design: &[u8]) -> Value {
        let mut archive = ZipArchive::new(Cursor::new(design)).unwrap();
        serde_json::from_reader(archive.by_name("document.json").unwrap()).unwrap()
    }
}

impl SolidCraftEvaluator for Boxes {
    fn evaluate(&self, design: &[u8], _: Duration, _: &str) -> Result<Value, String> {
        let rects = match Self::taken(&Self::document(design)) {
            Some(rects) => {
                self.replays.lock().unwrap().push(rects.len());
                if self.silent_at == Some(rects.len()) {
                    return Err("nothing measured".to_owned());
                }
                rects
            }
            None => self.original.clone(),
        };
        let bodies = self.bodies("Body", &rects);
        Ok(json!({"bodies": bodies, "timeline": [], "total": {"faces": 6 * rects.len()}}))
    }

    /// The commands that compare each body of a replay with the source's own.
    fn run(
        &self,
        design: &[u8],
        commands: &[Value],
        _: Duration,
        _: &str,
    ) -> Result<Vec<Value>, String> {
        let built = Self::taken(&Self::document(design)).ok_or("no live extrude")?;
        let mut bodies = self.bodies("Body", &built);
        let mut results = Vec::new();
        for command in commands {
            let params = &command["params"];
            results.push(match command["command"].as_str().unwrap() {
                "timeline.suppress" => {
                    bodies.extend(self.bodies("Source", &self.original));
                    json!({})
                }
                "document.inspect" => json!({"bodies": bodies, "timeline": []}),
                "inspect.compare" => {
                    let side = |key: &str| {
                        bodies
                            .iter()
                            .find(|body| body["name"] == params[key])
                            .cloned()
                            .unwrap()
                    };
                    json!({"a": side("a"), "b": side("b"), "deviation": {"max_mm": 0.0}})
                }
                other => return Err(format!("scripted host without {other}")),
            });
        }
        Ok(results)
    }
}

/// What became of the extrude.
struct Converted {
    /// How many profiles it takes, when it is kept.
    kept: Option<usize>,
    reason: Option<String>,
    note: Option<(Severity, String)>,
    inferred: Option<dutchman_core::Inferred>,
    replays: Vec<usize>,
}

fn convert(design: &Design<'_>, host: Boxes) -> Converted {
    let host = Arc::new(host);
    let mut report = Report::default();
    let mut bytes = Vec::new();
    SolidCraftWriter::new()
        .evaluator(host.clone())
        .write(&design.model(), &mut bytes, &mut report)
        .unwrap();
    let mut document = Boxes::document(&bytes);
    // A partial history is written suppressed when the original stays the visible model.
    for feature in document["features"].as_array_mut().unwrap() {
        feature["suppressed"] = json!(false);
    }
    let feature = report
        .outcome()
        .unwrap()
        .features
        .iter()
        .find(|feature| feature.name.as_deref() == Some("Blocks"))
        .unwrap();
    let note = report
        .losses()
        .iter()
        .find(|loss| loss.code.as_deref() == Some("history/sketch-profiles-measured"))
        .map(|loss| (loss.severity, loss.detail.clone()));
    let replays = host.replays.lock().unwrap().clone();
    Converted {
        kept: (feature.status == FeatureStatus::Mapped)
            .then(|| Boxes::taken(&document).unwrap().len()),
        reason: feature.reason.clone(),
        note,
        inferred: feature.inferred,
        replays,
    }
}

fn assert_refused(converted: &Converted) {
    let reason = converted.reason.as_deref().unwrap_or_default();
    assert!(reason.contains(REFUSED), "{reason}");
    assert_eq!(converted.kept, None);
    assert_eq!(converted.note, None);
    assert_eq!(converted.inferred, None);
}

#[test]
fn a_body_on_one_of_two_rectangles_keeps_the_step_with_that_one() {
    let _integration_test = crate::parallel_test();
    let sketch = [square(0.0), [30.0, 0.0, 20.0, 10.0]];
    for wanted in sketch {
        let design = Design {
            sketch: &sketch,
            bodies: &[wanted],
            stored: true,
            followed: true,
        };
        let converted = convert(&design, Boxes::new(&[wanted]));
        assert_eq!(converted.kept, Some(1), "{:?}", converted.reason);
        let (severity, note) = converted.note.unwrap();
        assert_eq!(severity, Severity::Info);
        assert!(
            note.contains("sketch \"Outline\"") && note.contains("took 1 of 2"),
            "{note}"
        );
        let inferred = converted.inferred.unwrap();
        assert_eq!((inferred.candidates, inferred.matches), (3, 1));
        assert_eq!(inferred.against, InferredAgainst::StoredBodies);
    }
}

#[test]
fn all_but_one_of_three_rectangles_is_found() {
    let _integration_test = crate::parallel_test();
    let sketch = [square(0.0), square(30.0), square(70.0)];
    let bodies = [square(0.0), square(70.0)];
    let design = Design {
        sketch: &sketch,
        bodies: &bodies,
        stored: true,
        followed: true,
    };
    let converted = convert(&design, Boxes::new(&bodies));
    assert_eq!(converted.kept, Some(2), "{:?}", converted.reason);
    assert!(converted.note.unwrap().1.contains("took 2 of 3"));
}

#[test]
fn a_whole_sketch_the_check_confirms_starts_no_trial() {
    let _integration_test = crate::parallel_test();
    let sketch = [square(0.0), square(30.0)];
    let design = Design {
        sketch: &sketch,
        bodies: &sketch,
        stored: true,
        followed: true,
    };
    let converted = convert(&design, Boxes::new(&sketch));
    assert_eq!(converted.kept, Some(2), "{:?}", converted.reason);
    assert_eq!(converted.note, None);
    assert_eq!(converted.inferred, None);
    assert!(
        converted.replays.iter().all(|taken| *taken == 2),
        "{:?}",
        converted.replays
    );
}

#[test]
fn two_mirrored_rectangles_that_both_match_stay_refused() {
    let _integration_test = crate::parallel_test();
    let sketch = [square(-20.0), square(10.0)];
    let design = Design {
        sketch: &sketch,
        bodies: &[square(0.0)],
        stored: true,
        followed: true,
    };
    let seen = |sight: Sight| {
        let host = Boxes {
            sight,
            ..Boxes::new(&[square(0.0)])
        };
        convert(&design, host)
    };
    // Both have the source's box, volume and faces, but they are not the same solid.
    let converted = seen(Sight::MassOnly);
    assert_eq!(converted.kept, None);
    assert_eq!(converted.note, None);
    assert_eq!(converted.inferred, None);
    // Two readings that make one solid are one match, and the first of them is kept.
    let converted = seen(Sight::None);
    assert_eq!(converted.kept, Some(1), "{:?}", converted.reason);
    assert_eq!(converted.inferred.unwrap().matches, 2);
}

#[test]
fn the_last_step_is_compared_with_the_final_bodies() {
    let _integration_test = crate::parallel_test();
    let sketch = [square(0.0), [30.0, 0.0, 20.0, 10.0], square(70.0)];
    for bodies in [&sketch[1..2], &sketch[1..]] {
        let design = Design {
            sketch: &sketch,
            bodies,
            stored: false,
            followed: false,
        };
        let converted = convert(&design, Boxes::new(bodies));
        assert_eq!(converted.kept, Some(bodies.len()), "{:?}", converted.reason);
        let inferred = converted.inferred.unwrap();
        assert_eq!((inferred.candidates, inferred.matches), (7, 1));
        assert_eq!(inferred.against, InferredAgainst::OriginalShape);
        let note = converted.note.unwrap().1;
        assert!(
            note.contains(&format!("took {} of 3", bodies.len()))
                && note.contains("the source's final shape"),
            "{note}"
        );
    }
}

#[test]
fn a_step_with_no_stored_state_and_a_later_change_stays_refused() {
    let _integration_test = crate::parallel_test();
    let sketch = [square(0.0), square(30.0)];
    let design = Design {
        sketch: &sketch,
        bodies: &[square(0.0)],
        stored: false,
        followed: true,
    };
    let converted = convert(&design, Boxes::new(&[square(0.0)]));
    assert_refused(&converted);
    // Nothing to compare with, so nothing was tried.
    assert!(converted.replays.iter().all(|taken| *taken == 2));
}

#[test]
fn a_reading_that_cannot_be_measured_or_matches_nothing_keeps_the_refusal() {
    let _integration_test = crate::parallel_test();
    let sketch = [square(0.0), [30.0, 0.0, 20.0, 10.0]];
    let elsewhere = square(100.0);
    let design = Design {
        sketch: &sketch,
        bodies: &[elsewhere],
        stored: true,
        followed: true,
    };
    let converted = convert(&design, Boxes::new(&[elsewhere]));
    assert_eq!(converted.kept, None);
    assert_eq!(converted.note, None);

    let design = Design {
        sketch: &sketch,
        bodies: &[sketch[0]],
        stored: true,
        followed: true,
    };
    let host = Boxes {
        silent_at: Some(1),
        ..Boxes::new(&[sketch[0]])
    };
    let converted = convert(&design, host);
    assert_eq!(converted.kept, None);
    assert_eq!(converted.note, None);
}

#[test]
fn a_sketch_that_needs_more_than_thirty_two_trials_is_not_measured() {
    let _integration_test = crate::parallel_test();
    let sketch: Vec<Rect> = (0..16).map(|n| square(f64::from(n) * 30.0)).collect();
    let design = Design {
        sketch: &sketch,
        bodies: &[sketch[0]],
        stored: true,
        followed: true,
    };
    let converted = convert(&design, Boxes::new(&[sketch[0]]));
    assert_eq!(converted.kept, None);
    assert_eq!(converted.note, None);
    assert!(
        converted.replays.iter().all(|taken| *taken == 16),
        "{:?}",
        converted.replays
    );
}
