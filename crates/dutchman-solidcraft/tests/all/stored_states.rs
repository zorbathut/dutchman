//! Whole conversions of a synthetic Fusion design that stops part way, against the bodies it
//! stores after each step. The design is built in code over cadmpeg's 10 mm example cube.

#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use std::io::Cursor;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use dutchman_core::{FeatureStatus, Format, Model, Report, Writer};
use dutchman_solidcraft::{SolidCraftEvaluator, SolidCraftWriter, Verification};
use serde_json::{json, Value};
use zip::ZipArchive;

const SCOPE: &str = "test:design:product-definition#1";

fn feature_id(n: usize) -> String {
    format!("test:design:feature#{n}")
}

/// `geometry` with ids of its own, moved by `x` along X.
fn moved(geometry: &Value, space: &str, x: f64) -> Value {
    fn shift(value: &mut Value, x: f64) {
        match value {
            Value::Object(fields) => {
                for (key, child) in fields {
                    let point = matches!(key.as_str(), "position" | "origin" | "center");
                    if let Some(at) = child.get_mut("x").filter(|_| point) {
                        *at = json!(at.as_f64().unwrap() + x);
                    } else {
                        shift(child, x);
                    }
                }
            }
            Value::Array(rows) => rows.iter_mut().for_each(|row| shift(row, x)),
            _ => {}
        }
    }
    let text = geometry.to_string().replace("synthetic:cube:", space);
    let mut geometry: Value = serde_json::from_str(&text).unwrap();
    shift(&mut geometry, x);
    geometry
}

fn extrude(n: usize) -> Value {
    json!({"kind": "extrude", "value": {
        "profile": {"at": {"kind": "input"}, "picks": {"kind": "named", "value": [
            {"target": {"kind": "sketch", "value": format!("test:design:sketch#{n}")}}]}},
        "direction": {"kind": "profile_normal"}, "origin": {"kind": "profile_plane"},
        "span": {"kind": "between", "start": {"kind": "at_origin"},
            "end": {"kind": "amount", "value": {"kind": "literal", "value": 10.0}}},
        "output": {"body": {"kind": "solid"}, "boolean": {"kind": "new_body"}},
        "native_options": {}, "source_settings": {}}})
}

/// A cube at the origin, a second one whose sketch puts it at x = 50 mm, and a step Dutchman
/// doesn't map. The design stores the second cube at `stored`.
fn design(stored: f64, states: &[usize]) -> Model {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../dutchman-core/tests/fixtures/generated_unit_cube.f3d");
    let mut model =
        dutchman_core::read(Format::FusionArchive, &path, &mut Report::default()).unwrap();
    let cube = cadmpeg_ir::examples::unit_cube().unwrap();
    let mut wire = dutchman_core::ir_wire::to_value(&cube).unwrap();
    let first = wire["geometry"].clone();
    let second = moved(&first, "synthetic:second:", stored);
    let mut both = first.clone();
    let mut nothing = first.clone();
    for (arena, rows) in both.as_object_mut().unwrap() {
        let more = second[arena].as_array().unwrap().iter().cloned();
        rows.as_array_mut().unwrap().extend(more);
        nothing[arena] = json!([]);
    }
    wire["geometry"] = both;
    let bodies = json!(["synthetic:cube:body#0", "synthetic:second:body#0"]);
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
    let state = |n: usize, records: &Value, base: Value| {
        json!({"id": format!("test:design:evaluation#{n}"), "scope": SCOPE, "status": "current",
            "of": {"kind": "state", "value": at(n)},
            "content": {"base": base, "delta": {"records": records, "removed": [], "names": [],
                "owners": {}, "members": {}, "instance_bodies": [], "poses": []}}})
    };
    let feature = |n: usize, name: &str, operation: Value| json!({"id": feature_id(n), "name": name, "definition": {"operation": operation}});
    let members: Vec<Value> = (1..4)
        .map(|n| json!({"kind": "feature", "value": feature_id(n)}))
        .collect();
    let xyz = |x: f64, y: f64, z: f64| json!({"x": x, "y": y, "z": z});
    let mut sketches = Vec::new();
    let mut entities = Vec::new();
    for (n, x) in [(1, 0.0), (2, 50.0)] {
        let id = format!("test:design:sketch#{n}");
        sketches.push(
            json!({"id": id, "owner": feature_id(n), "name": format!("Sketch {n}"),
            "plane": {"kind": "placed", "inputs": [], "after": [], "resolved_in": {},
                "resolved": {"origin": xyz(0.0, 0.0, 0.0), "x_axis": xyz(1.0, 0.0, 0.0),
                    "y_axis": xyz(0.0, 1.0, 0.0), "z_axis": xyz(0.0, 0.0, 1.0)}},
            "solve": {"status": "current"}, "loops": [], "native_options": {},
            "source_settings": {}}),
        );
        let corners = [[x, 0.0], [x + 10.0, 0.0], [x + 10.0, 10.0], [x, 10.0]];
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
    let design = &mut wire["design"];
    design["scopes"] = json!([{"definition": SCOPE, "roots": ["test:design:timeline#1"],
        "active_arrangements": [], "occurrences": {}, "unproduced": [],
        "current": [{"at": at(3), "bodies": bodies, "poses": [], "status": "current"}]}]);
    design["containers"] = json!([{"kind": "ordered", "value": {"id": "test:design:timeline#1",
        "kind": "timeline", "members": members, "folders": [], "rollback": {"kind": "end"}}}]);
    design["features"] = json!([
        feature(1, "First", extrude(1)),
        feature(2, "Second", extrude(2)),
        feature(
            3,
            "Unmapped",
            json!({"kind": "native", "value": {"kind": "f3d:Align",
            "native_options": {}, "source_settings": {}}})
        ),
    ]);
    design["sketches"] = json!(sketches);
    design["sketch_entities"] = json!(entities);
    design["evaluations"] = [
        (1, state(1, &first, json!({"kind": "empty"}))),
        (
            2,
            state(2, &nothing, json!({"kind": "current", "value": at(3)})),
        ),
    ]
    .into_iter()
    .filter(|(n, _)| states.contains(n))
    .map(|(_, state)| state)
    .collect();
    let source = model.ir.source.clone();
    *model.ir = dutchman_core::ir_wire::from_value(wire).unwrap();
    model.ir.source = source;
    model
}

/// Answers as SolidCraft does for [`design`]: the extrudes build cubes where their sketches are,
/// and a design without a live extrude holds the source's own bodies.
#[derive(Debug)]
struct Cubes {
    stored: f64,
}

impl SolidCraftEvaluator for Cubes {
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
        let places = match live {
            0 => vec![0.0, self.stored],
            1 => vec![0.0],
            _ => vec![0.0, 50.0],
        };
        let bodies: Vec<Value> = places
            .iter()
            .map(|x| {
                json!({"name": format!("Cube at {x}"), "volume_mm3": 1000.0, "area_mm2": 600.0,
                    "faces": 6, "face_types": {"plane": 6}, "closed": true,
                    "center_of_mass": [x + 5.0, 5.0, 5.0],
                    "bbox": {"min": [x, 0.0, 0.0], "max": [x + 10.0, 10.0, 10.0]}})
            })
            .collect();
        Ok(json!({"bodies": bodies, "timeline": [], "total": {"faces": 6 * places.len()}}))
    }

    fn run(&self, _: &[u8], _: &[Value], _: Duration, _: &str) -> Result<Vec<Value>, String> {
        Err("scripted host without commands".to_owned())
    }
}

/// The names of the kept features that build a body, and why the second one stopped, if it did.
fn converted(stored: f64, writer: &SolidCraftWriter) -> (Vec<String>, Option<String>) {
    let mut report = Report::default();
    writer
        .write(&design(stored, &[1, 2]), &mut Vec::new(), &mut report)
        .unwrap();
    let outcome = report.outcome().unwrap();
    let named = |name: &str| {
        let mut features = outcome.features.iter();
        features
            .find(|feature| feature.name.as_deref() == Some(name))
            .unwrap()
    };
    let kept = ["First", "Second", "Unmapped"]
        .into_iter()
        .filter(|name| named(name).status == FeatureStatus::Mapped)
        .map(str::to_owned)
        .collect();
    let second = named("Second");
    let why = (second.status == FeatureStatus::Blocked).then(|| second.reason.clone().unwrap());
    (kept, why)
}

fn assert_displaced_step_stops(writer: impl Fn(f64) -> SolidCraftWriter) {
    // The source has the second cube where its sketch puts it: both steps stay.
    let (kept, why) = converted(50.0, &writer(50.0));
    assert_eq!((kept, why), (vec!["First".into(), "Second".into()], None));
    // The source has it 50 mm further on: the history stops before that step.
    let (kept, why) = converted(100.0, &writer(100.0));
    let why = why.unwrap();
    assert_eq!(kept, ["First"], "{why}");
    assert!(
        why.contains("Second: body differs from the source after this feature")
            && why.contains("box is 50.0 mm off"),
        "{why}"
    );
}

#[test]
fn only_a_step_that_was_compared_loses_its_unchecked_mark() {
    let _integration_test = crate::parallel_test();
    for (states, marked) in [
        (&[1, 2][..], &[][..]),
        (&[1], &["Second"]),
        (&[2], &["First"]),
        (&[], &["First", "Second"]),
    ] {
        let mut report = Report::default();
        SolidCraftWriter::new()
            .evaluator(Arc::new(Cubes { stored: 50.0 }))
            .write(&design(50.0, states), &mut Vec::new(), &mut report)
            .unwrap();
        let unchecked: Vec<&str> = report
            .outcome()
            .unwrap()
            .features
            .iter()
            .filter(|feature| feature.body_unchecked)
            .filter_map(|feature| feature.name.as_deref())
            .collect();
        assert_eq!(unchecked, marked, "states after {states:?}");
    }
}

#[test]
fn a_step_whose_body_is_displaced_stops_the_history() {
    let _integration_test = crate::parallel_test();
    assert_displaced_step_stops(|stored| {
        SolidCraftWriter::new().evaluator(Arc::new(Cubes { stored }))
    });
}

#[test]
fn solidcraft_finds_a_step_whose_body_is_displaced() {
    let _integration_test = crate::parallel_test();
    let Some(cli) = std::env::var_os("SOLIDCRAFT_CLI") else {
        eprintln!("skipped: set SOLIDCRAFT_CLI to replay the design in SolidCraft");
        return;
    };
    assert_displaced_step_stops(|_| {
        SolidCraftWriter::new().verification(Verification::With(cli.clone().into()))
    });
}

/// The outlines, in mm, of 10 mm thick plates: one with two posts, and a tool plate whose first
/// side lies on y = 20 and covers the left post only.
const POSTS: &[[f64; 2]] = &[
    [0.0, 0.0],
    [35.0, 0.0],
    [35.0, 30.0],
    [25.0, 30.0],
    [25.0, 10.0],
    [10.0, 10.0],
    [10.0, 30.0],
    [0.0, 30.0],
];
const TOOL: &[[f64; 2]] = &[[-5.0, 20.0], [15.0, 20.0], [15.0, 30.0], [-5.0, 30.0]];
/// What Fusion leaves of the posts with "Extend Splitting Tool" off: the right post is whole.
const LEFT_TOP: &[[f64; 2]] = &[[0.0, 20.0], [10.0, 20.0], [10.0, 30.0], [0.0, 30.0]];
const ONE_CUT: &[[f64; 2]] = &[
    [0.0, 0.0],
    [35.0, 0.0],
    [35.0, 30.0],
    [25.0, 30.0],
    [25.0, 10.0],
    [10.0, 10.0],
    [10.0, 20.0],
    [0.0, 20.0],
];
/// What the whole plane y = 20 leaves beside [`LEFT_TOP`]: both posts are cut.
const RIGHT_TOP: &[[f64; 2]] = &[[25.0, 20.0], [35.0, 20.0], [35.0, 30.0], [25.0, 30.0]];
const BOTH_CUT: &[[f64; 2]] = &[
    [0.0, 0.0],
    [35.0, 0.0],
    [35.0, 20.0],
    [25.0, 20.0],
    [25.0, 10.0],
    [10.0, 10.0],
    [10.0, 20.0],
    [0.0, 20.0],
];

/// The same with a right post that ends at y = 15, before the plane of the splitting face: the
/// face and its whole plane cut alike.
const SHORT_POSTS: &[[f64; 2]] = &[
    [0.0, 0.0],
    [35.0, 0.0],
    [35.0, 15.0],
    [25.0, 15.0],
    [25.0, 10.0],
    [10.0, 10.0],
    [10.0, 30.0],
    [0.0, 30.0],
];
const SHORT_CUT: &[[f64; 2]] = &[
    [0.0, 0.0],
    [35.0, 0.0],
    [35.0, 15.0],
    [25.0, 15.0],
    [25.0, 10.0],
    [10.0, 10.0],
    [10.0, 20.0],
    [0.0, 20.0],
];

/// The records of the body `body`: `outline`, counterclockwise, from z = 0 to 10. The other ids
/// are in `space`, and the face on side `i` of the outline has the key `i`.
pub(super) fn plate(space: &str, body: &str, name: &str, outline: &[[f64; 2]]) -> Value {
    let sides = outline.len();
    let id = |kind: &str, key: &str| format!("synthetic:{space}:{kind}#{key}");
    let numbered = |kind: &str, n: usize| id(kind, &n.to_string());
    let xyz = |[x, y, z]: [f64; 3]| json!({"x": x, "y": y, "z": z});
    let corner = |n: usize| {
        let [x, y] = outline[n % sides];
        [x, y, if n < sides { 0.0 } else { 10.0 }]
    };
    let cube = cadmpeg_ir::examples::unit_cube().unwrap();
    let mut out = dutchman_core::ir_wire::to_value(&cube).unwrap()["geometry"].clone();
    for rows in out.as_object_mut().unwrap().values_mut() {
        *rows = json!([]);
    }
    let mut add = |arena: &str, row: Value| out[arena].as_array_mut().unwrap().push(row);
    add("bodies", json!({"id": body, "kind": "solid", "name": name}));
    add(
        "regions",
        json!({"id": id("region", "0"), "body": body, "shells": [id("shell", "0")]}),
    );
    add(
        "shells",
        json!({"id": id("shell", "0"), "region": id("region", "0"), "members": []}),
    );
    for n in 0..2 * sides {
        let point = numbered("point", n);
        add("points", json!({"id": point, "position": xyz(corner(n))}));
        add(
            "vertices",
            json!({"id": numbered("vertex", n), "point": point}),
        );
    }
    // The edges around the bottom, around the top, and up each corner.
    let around = |n: usize| (n + 1) % sides;
    for n in 0..3 * sides {
        let at = n % sides;
        let (from, to) = match n / sides {
            0 => (at, around(at)),
            1 => (sides + at, sides + around(at)),
            _ => (at, sides + at),
        };
        let (a, b) = (corner(from), corner(to));
        let along = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let length = along.iter().map(|v| v * v).sum::<f64>().sqrt();
        let curve = numbered("curve", n);
        add(
            "curves",
            json!({"id": curve, "geometry": {"kind": "solved", "value": {"kind": "line",
                "origin": xyz(a), "direction": xyz(along.map(|v| v / length))}}}),
        );
        add(
            "edges",
            json!({"id": numbered("edge", n),
                "carrier": {"curve": curve, "param_range": [0.0, length]},
                "ends": {"start": numbered("vertex", from), "end": numbered("vertex", to)}}),
        );
    }
    // Each face: a point on it, its outward normal, a direction in it, and its boundary
    // counterclockwise about the normal, as edges and whether each runs forward.
    let mut faces = Vec::new();
    for n in 0..sides {
        let ([x, y, _], [to_x, to_y, _]) = (corner(n), corner(around(n)));
        let length = (to_x - x).hypot(to_y - y);
        let normal = [(to_y - y) / length, (x - to_x) / length, 0.0];
        let ring = vec![
            (n, true),
            (2 * sides + around(n), true),
            (sides + n, false),
            (2 * sides + n, false),
        ];
        faces.push((corner(n), normal, [0.0, 0.0, 1.0], ring));
    }
    let bottom = (0..sides).rev().map(|n| (n, false)).collect();
    faces.push((corner(0), [0.0, 0.0, -1.0], [1.0, 0.0, 0.0], bottom));
    let top = (0..sides).map(|n| (sides + n, true)).collect();
    faces.push((corner(sides), [0.0, 0.0, 1.0], [1.0, 0.0, 0.0], top));
    let mut uses: Vec<Vec<String>> = vec![Vec::new(); 3 * sides];
    for (face, (_, _, _, ring)) in faces.iter().enumerate() {
        for (n, (edge, _)) in ring.iter().enumerate() {
            uses[*edge].push(id("coedge", &format!("{face}:{n}")));
        }
    }
    for (face, (origin, normal, u_axis, ring)) in faces.iter().enumerate() {
        let (surface, boundary) = (numbered("surface", face), numbered("loop", face));
        add(
            "surfaces",
            json!({"id": surface, "geometry": {"kind": "solved", "value": {"kind": "plane",
                "origin": xyz(*origin), "normal": xyz(*normal), "u_axis": xyz(*u_axis)}}}),
        );
        let mut coedges = Vec::new();
        for (n, (edge, forward)) in ring.iter().enumerate() {
            let own = id("coedge", &format!("{face}:{n}"));
            let other = uses[*edge].iter().find(|other| **other != own).unwrap();
            add(
                "coedges",
                json!({"id": own, "owner_loop": boundary, "edge": numbered("edge", *edge),
                    "radial_next": other, "sense": if *forward { "forward" } else { "reversed" },
                    "pcurves": []}),
            );
            coedges.push(own);
        }
        add(
            "loops",
            json!({"id": boundary, "face": numbered("face", face),
                "boundary": {"kind": "ring", "coedges": coedges, "vertex_uses": []}}),
        );
        add(
            "faces",
            json!({"id": numbered("face", face), "shell": id("shell", "0"), "surface": surface,
                "sense": "forward", "loops": {"kind": "unspecified", "loops": [boundary]}}),
        );
    }
    out
}

/// The records of `parts` together, each arena in the order of its ids.
pub(super) fn together(parts: &[&Value]) -> Value {
    let mut out = parts[0].clone();
    for (arena, rows) in out.as_object_mut().unwrap() {
        let rows = rows.as_array_mut().unwrap();
        for part in &parts[1..] {
            rows.extend(part[arena].as_array().unwrap().iter().cloned());
        }
        rows.sort_by(|a, b| a["id"].as_str().cmp(&b["id"].as_str()));
    }
    out
}

/// What the right post and "Extend Splitting Tool" are in [`posts_split_by_a_short_face`].
#[derive(Clone, Copy, Debug, PartialEq)]
enum Right {
    /// The plane of the face crosses the post, which the face does not reach.
    Beyond,
    /// The same with the setting on.
    Extended,
    /// The post ends before the plane.
    Short,
}

/// A plate with two posts, a tool plate, and a split of the first by the side of the second that
/// covers the left post only, with "Extend Splitting Tool" off unless `right` says otherwise. The
/// body that is split keeps its id, as in Fusion. `later` adds a step Dutchman doesn't map, so
/// that the history stops after the split. The design stores the bodies after `states`.
fn posts_split_by_a_short_face(later: bool, states: &[usize], right: Right) -> Model {
    let (outline, cut) = if right == Right::Short {
        (SHORT_POSTS, SHORT_CUT)
    } else {
        (POSTS, ONE_CUT)
    };
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../dutchman-core/tests/fixtures/generated_unit_cube.f3d");
    let mut model =
        dutchman_core::read(Format::FusionArchive, &path, &mut Report::default()).unwrap();
    let cube = cadmpeg_ir::examples::unit_cube().unwrap();
    let mut wire = dutchman_core::ir_wire::to_value(&cube).unwrap();
    let (posts, top, tool) = (
        "synthetic:posts:body#0",
        "synthetic:top:body#0",
        "synthetic:tool:body#0",
    );
    let before = plate("posts", posts, "Posts", outline);
    let cutter = plate("tool", tool, "Tool", TOOL);
    let after = plate("rest", posts, "Posts", cut);
    let cut_off = plate("top", top, "Posts (1)", LEFT_TOP);
    wire["geometry"] = together(&[&after, &cut_off, &cutter]);
    let mut nothing = before.clone();
    for rows in nothing.as_object_mut().unwrap().values_mut() {
        *rows = json!([]);
    }
    let bodies = json!([posts, tool, top]);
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
    let last = if later { 4 } else { 3 };
    let xyz = |x: f64, y: f64, z: f64| json!({"x": x, "y": y, "z": z});
    let mut sketches = Vec::new();
    let mut entities = Vec::new();
    for (n, outline) in [(1, outline), (2, TOOL)] {
        let id = format!("test:design:sketch#{n}");
        sketches.push(
            json!({"id": id, "owner": feature_id(n), "name": format!("Sketch {n}"),
            "plane": {"kind": "placed", "inputs": [], "after": [], "resolved_in": {},
                "resolved": {"origin": xyz(0.0, 0.0, 0.0), "x_axis": xyz(1.0, 0.0, 0.0),
                    "y_axis": xyz(0.0, 1.0, 0.0), "z_axis": xyz(0.0, 0.0, 1.0)}},
            "solve": {"status": "current"}, "loops": [], "native_options": {},
            "source_settings": {}}),
        );
        for (k, a) in outline.iter().enumerate() {
            let b = outline[(k + 1) % outline.len()];
            entities.push(
                json!({"id": format!("test:design:sketch-entity#{n}{k}"), "sketch": id,
                "definition": {"kind": "free", "value": {"kind": "line", "value": {
                    "start": {"u": a[0], "v": a[1]}, "end": {"u": b[0], "v": b[1]}}}},
                "roles": [], "native_options": {}, "source_settings": {}}),
            );
        }
    }
    let pick = |made_by: usize, kind: &str, id: &str| {
        json!({"at": {"kind": "input"}, "picks": {"kind": "named", "value": [{
            "target": {"kind": "feature_result", "value": feature_id(made_by)},
            "resolved": [{"kind": kind, "value": id}]}]}})
    };
    let split = json!({"kind": "split", "value": {"mode": {"kind": "by_tools",
        "targets": pick(1, "body", posts),
        "tools": {"kind": "geometry", "tools": pick(2, "face", "synthetic:tool:face#0"),
            "extend": {"kind": if right == Right::Extended { "extended" } else { "off" }}},
        "kept": {"kind": "all", "value": {"form": "bodies"}}},
        "native_options": {}, "source_settings": {}}});
    let unmapped = json!({"kind": "native", "value": {"kind": "f3d:Align",
        "native_options": {}, "source_settings": {}}});
    let steps = [
        ("Posts", extrude(1)),
        ("Tool", extrude(2)),
        ("Split", split),
        ("Unmapped", unmapped),
    ];
    let members: Vec<Value> = (1..=last)
        .map(|n| json!({"kind": "feature", "value": feature_id(n)}))
        .collect();
    let design = &mut wire["design"];
    design["scopes"] = json!([{"definition": SCOPE, "roots": ["test:design:timeline#1"],
        "active_arrangements": [], "occurrences": {}, "unproduced": [],
        "current": [{"at": at(last), "bodies": bodies, "poses": [], "status": "current"}]}]);
    design["containers"] = json!([{"kind": "ordered", "value": {"id": "test:design:timeline#1",
        "kind": "timeline", "members": members, "folders": [], "rollback": {"kind": "end"}}}]);
    design["features"] = steps
        .iter()
        .take(last)
        .enumerate()
        .map(|(n, (name, operation))| {
            json!({"id": feature_id(n + 1), "name": name,
                "definition": {"operation": operation}})
        })
        .collect();
    design["sketches"] = json!(sketches);
    design["sketch_entities"] = json!(entities);
    design["evaluations"] = [
        (1, before.clone(), json!({"kind": "empty"})),
        (2, together(&[&before, &cutter]), json!({"kind": "empty"})),
        // The bodies after the split are the ones the design ends with.
        (3, nothing, json!({"kind": "current", "value": at(last)})),
    ]
    .into_iter()
    .filter(|(n, _, _)| states.contains(n))
    .map(|(n, records, base)| {
        json!({"id": format!("test:design:evaluation#{n}"), "scope": SCOPE, "status": "current",
            "of": {"kind": "state", "value": at(n)},
            "content": {"base": base, "delta": {"records": records, "removed": [], "names": [],
                "owners": {}, "members": {}, "instance_bodies": [], "poses": []}}})
    })
    .collect();
    let source = model.ir.source.clone();
    *model.ir = dutchman_core::ir_wire::from_value(wire).unwrap();
    model.ir.source = source;
    model
}

/// What SolidCraft measures of the plate over `outline`.
pub(super) fn measured(outline: &[[f64; 2]]) -> Value {
    let (mut area, mut around, mut x, mut y) = (0.0, 0.0, 0.0, 0.0);
    let (mut low, mut high) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    for (n, a) in outline.iter().enumerate() {
        let b = outline[(n + 1) % outline.len()];
        let cross = a[0] * b[1] - b[0] * a[1];
        area += cross / 2.0;
        x += (a[0] + b[0]) * cross / 6.0;
        y += (a[1] + b[1]) * cross / 6.0;
        around += (b[0] - a[0]).hypot(b[1] - a[1]);
        low = [low[0].min(a[0]), low[1].min(a[1])];
        high = [high[0].max(a[0]), high[1].max(a[1])];
    }
    let faces = outline.len() + 2;
    json!({"name": format!("Plate at {low:?}"), "volume_mm3": area * 10.0,
        "area_mm2": 2.0 * area + around * 10.0, "faces": faces, "face_types": {"plane": faces},
        "closed": true, "center_of_mass": [x / area, y / area, 5.0],
        "bbox": {"min": [low[0], low[1], 0.0], "max": [high[0], high[1], 10.0]}})
}

/// Answers as SolidCraft does for [`posts_split_by_a_short_face`]: a split cuts the whole body
/// along its plane, both posts, and a design without a live extrude holds the source's bodies.
#[derive(Debug)]
struct Plates {
    /// Whether the right post ends before the plane.
    short: bool,
}

impl SolidCraftEvaluator for Plates {
    fn evaluate(&self, design: &[u8], _: Duration, _: &str) -> Result<Value, String> {
        let mut archive = ZipArchive::new(Cursor::new(design)).unwrap();
        let document: Value =
            serde_json::from_reader(archive.by_name("document.json").unwrap()).unwrap();
        let live: Vec<&Value> = document["features"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|feature| feature["suppressed"] != true)
            .collect();
        for split in live.iter().filter(|feature| feature["type"] == "split") {
            let origin = split["plane"]["plane"]["origin"][1].as_f64().unwrap();
            assert!((origin - 20.0).abs() < 1e-9, "{split}");
        }
        let count = |kind: &str| live.iter().filter(|row| row["type"] == kind).count();
        let outlines = match (count("extrude"), count("split")) {
            (0, _) | (2, 1) if self.short => vec![SHORT_CUT, LEFT_TOP, TOOL],
            (1, _) if self.short => vec![SHORT_POSTS],
            (_, 0) if self.short => vec![SHORT_POSTS, TOOL],
            (0, _) => vec![ONE_CUT, LEFT_TOP, TOOL],
            (1, _) => vec![POSTS],
            (_, 0) => vec![POSTS, TOOL],
            _ => vec![BOTH_CUT, LEFT_TOP, RIGHT_TOP, TOOL],
        };
        let bodies: Vec<Value> = outlines.into_iter().map(measured).collect();
        let faces: u64 = bodies
            .iter()
            .map(|body| body["faces"].as_u64().unwrap())
            .sum();
        Ok(json!({"bodies": bodies, "timeline": [], "total": {"faces": faces}}))
    }

    fn run(&self, _: &[u8], _: &[Value], _: Duration, _: &str) -> Result<Vec<Value>, String> {
        Err("scripted host without commands".to_owned())
    }
}

/// The written design's features and what became of the source's.
fn split_posts(
    later: bool,
    states: &[usize],
    right: Right,
    writer: &SolidCraftWriter,
) -> (Vec<Value>, dutchman_core::Outcome) {
    let (mut bytes, mut report) = (Vec::new(), Report::default());
    writer
        .write(
            &posts_split_by_a_short_face(later, states, right),
            &mut bytes,
            &mut report,
        )
        .unwrap();
    let mut archive = ZipArchive::new(Cursor::new(bytes)).unwrap();
    let document: Value =
        serde_json::from_reader(archive.by_name("document.json").unwrap()).unwrap();
    (
        document["features"].as_array().unwrap().clone(),
        report.outcome().unwrap().clone(),
    )
}

fn split_step(outcome: &dutchman_core::Outcome) -> &dutchman_core::FeatureOutcome {
    let mut features = outcome.features.iter();
    features
        .find(|feature| feature.name.as_deref() == Some("Split"))
        .unwrap()
}

/// SolidCraft cuts both posts where Fusion cut one, so the split must not be written, whether it
/// ends the history or a step after it does. The two extrudes before it are right and stay.
fn assert_the_wrong_split_is_dropped(writer: &SolidCraftWriter) {
    for later in [false, true] {
        let (written, outcome) = split_posts(later, &[1, 2, 3], Right::Beyond, writer);
        let split = split_step(&outcome);
        let why = split.reason.as_deref().unwrap_or_default();
        assert_eq!(split.status, FeatureStatus::Blocked, "{:?}", outcome.check);
        assert!(
            why.contains("Split: body differs from the source after this feature"),
            "later step {later}: {why}"
        );
        let count = |kind: &str| written.iter().filter(|row| row["type"] == kind).count();
        assert_eq!(
            (count("extrude"), count("split")),
            (2, 0),
            "later step {later}: {why}"
        );
    }
}

fn scripted(short: bool) -> SolidCraftWriter {
    SolidCraftWriter::new()
        .evaluator(Arc::new(Plates { short }))
        .target_version(Some(dutchman_solidcraft::SolidCraftVersion::V0_52_0))
}

#[test]
fn a_split_by_a_face_over_one_of_two_posts_is_not_kept_when_it_cuts_both() {
    let _integration_test = crate::parallel_test();
    assert_the_wrong_split_is_dropped(&scripted(false));
}

#[test]
fn solidcraft_finds_that_a_split_over_one_of_two_posts_cuts_both() {
    let _integration_test = crate::parallel_test();
    let Some(cli) = std::env::var_os("SOLIDCRAFT_CLI") else {
        eprintln!("skipped: set SOLIDCRAFT_CLI to replay the design in SolidCraft");
        return;
    };
    let verification = Verification::With(cli.into());
    if dutchman_solidcraft::SolidCraftVersion::detected(&verification)
        < dutchman_solidcraft::SolidCraftVersion::V0_40_0
    {
        eprintln!("skipped: splitting by input faces needs SolidCraft 0.40 or newer");
        return;
    }
    assert_the_wrong_split_is_dropped(&SolidCraftWriter::new().verification(verification));
}

/// Without the bodies Fusion stores after the split, no comparison shows that a partial history
/// cuts one post too many. The body right before the split does: edges of the right post cross
/// the plane beyond the face. So the history stops there, with or without a check.
#[test]
fn a_split_over_one_of_two_posts_without_a_stored_result_is_refused() {
    let _integration_test = crate::parallel_test();
    let unchecked = SolidCraftWriter::new()
        .verification(Verification::Off)
        .target_version(Some(dutchman_solidcraft::SolidCraftVersion::V0_52_0));
    for writer in [scripted(false), unchecked] {
        let (written, outcome) = split_posts(true, &[1, 2], Right::Beyond, &writer);
        let split = split_step(&outcome);
        assert_eq!(split.status, FeatureStatus::Blocked, "{:?}", outcome.check);
        let why = split.reason.as_deref().unwrap_or_default();
        assert!(why.contains("ends before part of the body"), "{why}");
        let said = matches!(&outcome.check, dutchman_core::Check::Partial(check)
            if check.contains("ends before part of the body"));
        assert!(said, "{:?}", outcome.check);
        let count = |kind: &str| written.iter().filter(|row| row["type"] == kind).count();
        assert_eq!((count("extrude"), count("split")), (2, 0), "{why}");
    }
}

/// A right post that ends before the plane is cut by neither the face nor its plane, and with
/// the setting on Fusion cuts along the whole plane too. The split stays, and without a stored
/// result the report has to say that it was not confirmed.
#[test]
fn a_split_that_cuts_as_its_face_does_is_marked_unchecked_without_a_stored_result() {
    let _integration_test = crate::parallel_test();
    for right in [Right::Short, Right::Extended] {
        let writer = scripted(right == Right::Short);
        let (written, outcome) = split_posts(true, &[1, 2], right, &writer);
        let split = split_step(&outcome);
        assert_eq!(split.status, FeatureStatus::Mapped, "{:?}", outcome.check);
        assert!(split.body_unchecked, "{right:?}: {:?}", outcome.check);
        assert!(written.iter().any(|row| row["type"] == "split"));
        let said = matches!(&outcome.check, dutchman_core::Check::Partial(why)
            if why.contains("1 rebuilt feature could not be confirmed"));
        assert!(said, "{right:?}: {:?}", outcome.check);
    }
}

/// With the check off nobody finds the wrong cut, so the split may only be in the suppressed
/// copy beside the original shape, and the report has to say that nothing was checked.
#[test]
fn an_unchecked_split_over_one_of_two_posts_stays_suppressed() {
    let _integration_test = crate::parallel_test();
    let writer = SolidCraftWriter::new()
        .verification(Verification::Off)
        .target_version(Some(dutchman_solidcraft::SolidCraftVersion::V0_52_0));
    for later in [false, true] {
        let (written, outcome) = split_posts(later, &[1, 2, 3], Right::Beyond, &writer);
        assert_eq!(outcome.mode, dutchman_core::Mode::PartialHistory);
        let split = written.iter().find(|row| row["type"] == "split").unwrap();
        assert_eq!(split["suppressed"], true, "later step {later}");
        let said = match &outcome.check {
            dutchman_core::Check::Unverified(_) => !later,
            dutchman_core::Check::Partial(why) => {
                later && why.contains("prefix unverified") && split_step(&outcome).body_unchecked
            }
            _ => false,
        };
        assert!(said, "later step {later}: {:?}", outcome.check);
    }
}

/// `wire` with the ids its sketches would have from the Fusion reader.
fn with_fusion_sketch_ids(wire: &Value) -> Value {
    let text = wire
        .to_string()
        .replace("test:design:sketch#", "f3d:design:sketch#");
    serde_json::from_str(&text).unwrap()
}

/// Where the second cube's sketch is written, when it lies on a construction plane that has the
/// sketch's own origin as its anchor and the design states `starts_at` for the sketch.
fn origin_on_a_construction_plane(starts_at: Option<&str>) -> Value {
    let mut model = design(50.0, &[1, 2]);
    let source = model.ir.source.clone();
    let wire = dutchman_core::ir_wire::to_value(&model.ir).unwrap();
    // Only a sketch with an id of the Fusion reader can be moved to the projected origin.
    let mut wire = with_fusion_sketch_ids(&wire);
    let anchor = json!({"x": 55.0, "y": 5.0, "z": 0.0});
    let design = &mut wire["design"];
    let sketch = &mut design["sketches"][1];
    assert_eq!(sketch["id"], "f3d:design:sketch#2");
    sketch["plane"]["resolved"]["origin"] = anchor.clone();
    if let Some(stated) = starts_at {
        sketch["origin"] = json!(stated);
    }
    for entity in design["sketch_entities"].as_array_mut().unwrap() {
        if entity["sketch"] == "f3d:design:sketch#2" {
            for end in ["start", "end"] {
                let at = &mut entity["definition"]["value"]["value"][end];
                at["u"] = json!(at["u"].as_f64().unwrap() - 55.0);
                at["v"] = json!(at["v"].as_f64().unwrap() - 5.0);
            }
        }
    }
    let plane = json!({"inputs": [], "after": [], "resolved_in": {}, "resolved": {
        "origin": anchor, "normal": {"x": 0.0, "y": 0.0, "z": 1.0},
        "x_axis": {"x": 1.0, "y": 0.0, "z": 0.0}}});
    design["features"].as_array_mut().unwrap().push(json!({
        "id": feature_id(4), "name": "Plane", "definition": {"operation": {"kind": "datum",
            "value": {"element": {"kind": "plane", "value": plane}, "native_options": {},
                "source_settings": {}}}}}));
    design["containers"][0]["value"]["members"]
        .as_array_mut()
        .unwrap()
        .insert(0, json!({"kind": "feature", "value": feature_id(4)}));
    *model.ir = dutchman_core::ir_wire::from_value(wire).unwrap();
    model.ir.source = source;
    let mut bytes = Cursor::new(Vec::new());
    SolidCraftWriter::new()
        .verification(Verification::Off)
        .write(&model, &mut bytes, &mut Report::default())
        .unwrap();
    let mut package = ZipArchive::new(bytes).unwrap();
    let document: Value =
        serde_json::from_reader(package.by_name("document.json").unwrap()).unwrap();
    let sketches: Vec<Value> = document["features"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|feature| feature["type"] == "sketch")
        .map(|feature| feature["plane"]["plane"]["origin"].clone())
        .collect();
    assert_eq!(sketches.len(), 2, "{document}");
    sketches[1].clone()
}

#[test]
fn a_sketch_keeps_the_origin_its_design_states_on_a_plane_with_the_same_anchor() {
    let _integration_test = crate::parallel_test();
    for stated in ["stored", "design_origin_foot"] {
        assert_eq!(
            origin_on_a_construction_plane(Some(stated)),
            json!([55.0, 5.0, 0.0]),
            "{stated}"
        );
    }
    // Without that statement the older reading stays: the model origin projected onto the plane.
    assert_eq!(origin_on_a_construction_plane(None), json!([0.0, 0.0, 0.0]));
}

/// The design file of a cube and a loft from a circle of radius 6 mm on XY to one of radius 3 mm
/// on a construction plane 20 mm above it. The upper sketch starts at that plane's anchor,
/// (80, 12, 20), and its circle lies 2 mm along X and -2 mm along Y from there.
fn loft_to_a_construction_plane() -> Vec<u8> {
    let mut model = design(50.0, &[]);
    let source = model.ir.source.clone();
    let wire = dutchman_core::ir_wire::to_value(&model.ir).unwrap();
    let mut wire = with_fusion_sketch_ids(&wire);
    let design = &mut wire["design"];
    let anchor = json!({"x": 80.0, "y": 12.0, "z": 20.0});

    let sketches = design["sketches"].as_array_mut().unwrap();
    sketches[1]["origin"] = json!("stored");
    let mut upper = sketches[1].clone();
    upper["id"] = json!("f3d:design:sketch#3");
    upper["name"] = json!("Sketch 3");
    upper["plane"]["resolved"]["origin"] = anchor.clone();
    sketches.push(upper);

    let entities = design["sketch_entities"].as_array_mut().unwrap();
    entities.retain(|entity| entity["sketch"] == "f3d:design:sketch#1");
    for (n, at, radius) in [(2, [50.0, 5.0], 6.0), (3, [2.0, -2.0], 3.0)] {
        entities.push(json!({"id": format!("test:design:sketch-entity#{n}0"),
            "sketch": format!("f3d:design:sketch#{n}"),
            "definition": {"kind": "free", "value": {"kind": "circle", "value": {
                "center": {"u": at[0], "v": at[1]}, "radius": radius}}},
            "roles": [], "native_options": {}, "source_settings": {}}));
    }

    let section = |n: usize| {
        json!({"form": {"kind": "profile", "at": {"kind": "input"},
            "picks": {"kind": "named", "value": [{"target": {"kind": "sketch",
                "value": format!("f3d:design:sketch#{n}")}}]}}})
    };
    let features = design["features"].as_array_mut().unwrap();
    features[1]["definition"]["operation"] = json!({"kind": "loft", "value": {
        "sections": [section(2), section(3)], "cross": [], "guides": [],
        "shape": {"closed": {"kind": "literal", "value": false}},
        "output": {"body": {"kind": "solid"}, "boolean": {"kind": "new_body"}},
        "native_options": {}, "source_settings": {}}});
    features.push(
        json!({"id": feature_id(4), "name": "Plane", "definition": {"operation": {
        "kind": "datum", "value": {"element": {"kind": "plane", "value": {
            "inputs": [], "after": [], "resolved_in": {}, "resolved": {
                "origin": anchor, "normal": {"x": 0.0, "y": 0.0, "z": 1.0},
                "x_axis": {"x": 1.0, "y": 0.0, "z": 0.0}}}},
            "native_options": {}, "source_settings": {}}}}}),
    );
    design["containers"][0]["value"]["members"]
        .as_array_mut()
        .unwrap()
        .insert(0, json!({"kind": "feature", "value": feature_id(4)}));

    *model.ir = dutchman_core::ir_wire::from_value(wire).unwrap();
    model.ir.source = source;
    let mut bytes = Cursor::new(Vec::new());
    SolidCraftWriter::new()
        .verification(Verification::Off)
        .write(&model, &mut bytes, &mut Report::default())
        .unwrap();
    bytes.into_inner()
}

#[test]
fn a_loft_runs_to_the_section_where_its_sketch_starts_on_a_construction_plane() {
    let _integration_test = crate::parallel_test();
    let mut package = ZipArchive::new(Cursor::new(loft_to_a_construction_plane())).unwrap();
    let document: Value =
        serde_json::from_reader(package.by_name("document.json").unwrap()).unwrap();
    let features = document["features"].as_array().unwrap();
    let loft = features
        .iter()
        .find(|feature| feature["type"] == "loft")
        .unwrap();
    // The center of each section's circle in the model, in the order of the sections.
    let centers: Vec<[f64; 3]> = loft["sections"]
        .as_array()
        .unwrap()
        .iter()
        .map(|section| {
            let sketch = features
                .iter()
                .find(|feature| feature["id"] == section["sketch"])
                .unwrap();
            let circle = &sketch["sketch"]["curves"][0];
            assert_eq!(circle["type"], "circle", "{sketch}");
            let id = format!("p{}", circle["c"]);
            let points = sketch["sketch"]["points"].as_array().unwrap();
            let center = &points.iter().find(|point| point["id"] == id).unwrap()["pos"];
            let plane = &sketch["plane"];
            let named = plane["type"] == "origin";
            assert!(!named || plane["name"] == "XY", "{plane}");
            std::array::from_fn(|k| {
                let across = |u: f64, v: f64| {
                    center[0].as_f64().unwrap() * u + center[1].as_f64().unwrap() * v
                };
                if named {
                    return across(f64::from(k == 0), f64::from(k == 1));
                }
                let part = |key: &str| plane["plane"][key][k].as_f64().unwrap();
                part("origin") + across(part("x_dir"), part("y_dir"))
            })
        })
        .collect();
    let expected = [[50.0, 5.0, 0.0], [82.0, 10.0, 20.0]];
    assert_eq!(centers.len(), expected.len());
    for (at, want) in centers.iter().flatten().zip(expected.iter().flatten()) {
        assert!((at - want).abs() < 1e-9, "{centers:?}");
    }
}
