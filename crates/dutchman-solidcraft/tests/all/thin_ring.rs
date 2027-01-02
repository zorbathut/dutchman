//! Thin extrudes of a whole sketch in which one closed loop lies inside another.
//!
//! Each loop gives a wall of its own. The inner loop is not a hole of the outer one: its
//! outside wall grows away from its own middle, exactly as it would with no loop around it.
//!
//! And thin extrudes of picked curves that form an open chain.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use std::f64::consts::PI;
use std::io::Cursor;
use std::path::Path;
use std::time::Duration;

use dutchman_core::{FeatureStatus, Model, Report, Writer};
use dutchman_solidcraft::{
    solidcraft_version, CliEvaluator, SolidCraftEvaluator, SolidCraftVersion, SolidCraftWriter,
    Verification, VersionGate,
};
use serde_json::{json, Value};

use super::{common, solidcraft};

/// The height of every extrude here, in millimeters.
const HEIGHT: f64 = 4.0;

/// A closed loop, with made-up sizes in millimeters.
#[derive(Clone, Copy)]
enum Loop {
    Circle { center: [f64; 2], radius: f64 },
    Rectangle { low: [f64; 2], high: [f64; 2] },
}

impl Loop {
    /// The loop's sketch curves, with keys from `key` on.
    fn curves(self, key: u32) -> Vec<Value> {
        match self {
            Self::Circle { center, radius } => vec![common::entity(
                1,
                key,
                json!({"kind":"circle","value":{
                    "center":{"u":center[0],"v":center[1]},"radius":radius}}),
            )],
            Self::Rectangle { low, high } => {
                let corners = [low, [high[0], low[1]], high, [low[0], high[1]]];
                (0..4)
                    .map(|k| common::line(1, key + k as u32, corners[k], corners[(k + 1) % 4]))
                    .collect()
            }
        }
    }

    /// The exact volume of this loop's own wall, reaching `inside` into the area the loop
    /// encloses and `outside` away from it.
    ///
    /// The wall is what lies between two offsets of the loop, so its volume is
    /// (area inside the outer offset - area inside the inner offset) * height.
    ///
    /// Circle of radius r: the offsets are circles of radius r + o and r - i, so the area is
    ///   pi * ((r + o)^2 - (r - i)^2).
    /// Rectangle w by h: SolidCraft miters the corners, so the offsets are rectangles
    /// w + 2o by h + 2o and w - 2i by h - 2i, and the area is
    ///   (w + 2o)(h + 2o) - (w - 2i)(h - 2i).
    fn wall(self, inside: f64, outside: f64) -> f64 {
        let area = match self {
            Self::Circle { radius, .. } => {
                PI * ((radius + outside).powi(2) - (radius - inside).powi(2))
            }
            Self::Rectangle { low, high } => {
                let (w, h) = (high[0] - low[0], high[1] - low[1]);
                (w + 2.0 * outside) * (h + 2.0 * outside) - (w - 2.0 * inside) * (h - 2.0 * inside)
            }
        };
        area * HEIGHT
    }

    /// The box of this loop's own wall in the sketch plane: the loop's box grown by `outside`.
    fn wall_box(self, outside: f64) -> [[f64; 2]; 2] {
        let (low, high) = match self {
            Self::Circle { center, radius } => (
                [center[0] - radius, center[1] - radius],
                [center[0] + radius, center[1] + radius],
            ),
            Self::Rectangle { low, high } => (low, high),
        };
        [low.map(|v| v - outside), high.map(|v| v + outside)]
    }
}

/// Two concentric circles; a circle off center in a rectangle; and, as the control, two loops
/// side by side. The gap between the two loops is wider than any two walls in it.
const SKETCHES: [(&str, [Loop; 2]); 3] = [
    (
        "concentric circles",
        [
            Loop::Circle {
                center: [0.0, 0.0],
                radius: 12.0,
            },
            Loop::Circle {
                center: [0.0, 0.0],
                radius: 5.0,
            },
        ],
    ),
    (
        "a rectangle around a circle",
        [
            Loop::Rectangle {
                low: [-15.0, -10.0],
                high: [15.0, 10.0],
            },
            Loop::Circle {
                center: [3.0, -1.0],
                radius: 5.0,
            },
        ],
    ),
    (
        "side by side",
        [
            Loop::Rectangle {
                low: [-15.0, -10.0],
                high: [15.0, 10.0],
            },
            Loop::Circle {
                center: [30.0, 0.0],
                radius: 5.0,
            },
        ],
    ),
];

/// A thin wall: the typed thickness, how far it reaches to each side of a loop, and the
/// `side`, `thickness` and `thickness2` SolidCraft is given.
struct Wall {
    typed: Value,
    inside: f64,
    outside: f64,
    written: (Option<&'static str>, &'static str, Option<&'static str>),
}

fn walls() -> Vec<Wall> {
    let mm = |value: f64| common::lit(json!(value));
    let one_side =
        |side: &str| json!({"kind":"one_side","value":{"side":{"kind":side},"value":mm(1.0)}});
    vec![
        Wall {
            typed: one_side("outside"),
            inside: 0.0,
            outside: 1.0,
            written: (Some("outside"), "1 mm", None),
        },
        Wall {
            typed: one_side("inside"),
            inside: 1.0,
            outside: 0.0,
            written: (Some("inside"), "1 mm", None),
        },
        // Mid-plane: the stated thickness is the whole wall, half of it on each side.
        Wall {
            typed: json!({"kind":"symmetric","value":mm(2.0)}),
            inside: 1.0,
            outside: 1.0,
            written: (None, "2 mm", None),
        },
        Wall {
            typed: json!({"kind":"offsets","value":{"inside":mm(0.5),"outside":mm(1.5)}}),
            inside: 0.5,
            outside: 1.5,
            written: (Some("two_sides"), "0.5 mm", Some("1.5 mm")),
        },
    ]
}

/// A thin extrude of the whole sketch that holds `loops`.
fn thin_model(loops: &[Loop; 2], thickness: &Value) -> Model {
    let mut curves = Vec::new();
    for shape in loops {
        let key = curves.len() as u32 + 1;
        curves.extend(shape.curves(key));
    }
    thin_model_along(curves, None, thickness)
}

/// A thin extrude of a sketch that holds `curves`, along `picks` or the whole sketch.
fn thin_model_along(curves: Vec<Value>, picks: Option<Vec<Value>>, thickness: &Value) -> Model {
    let mut extrude = common::extrude(1, Some(common::blind(HEIGHT)), common::new_body());
    // A thin extrude states whether it runs against the sketch normal.
    extrude["value"]["direction"]["reversed"] = common::lit(json!(false));
    extrude["value"]["output"]["body"] = json!({"kind":"thin","thickness":thickness});
    if let Some(picks) = picks {
        extrude["value"]["profile"]["picks"]["value"] = json!(picks);
    }
    let base = Model {
        ir: cadmpeg_ir::examples::unit_cube().unwrap().into(),
        fidelity: None,
        name: "thin-ring".to_owned(),
        source_file: None,
        source_step: None,
        configuration_geometry: Default::default(),
        preview: None,
        linked_copies: Default::default(),
        merge_bodies: false,
        openscad: None,
        assembly: None,
    };
    let sketch = common::sketch_on(1, 1, "Loops", [0.0; 3], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]);
    common::with_design(
        base,
        vec![
            common::feature(
                1,
                "Loops",
                json!({"kind":"sketch","value":common::sketch_id(1)}),
            ),
            common::feature(2, "Walls", extrude),
        ],
        vec![(sketch, curves)],
        vec![],
    )
}

/// Writes the history without the check against the stored cube, which is not this design's
/// result; the replay test measures the written file itself.
fn write(model: &Model) -> (Vec<u8>, Report) {
    let mut report = Report::default();
    let mut output = Vec::new();
    SolidCraftWriter::new()
        .verification(Verification::Off)
        .target_version(Some(SolidCraftVersion::V0_44_0))
        .write(model, &mut output, &mut report)
        .unwrap();
    (output, report)
}

fn document(design: &[u8]) -> Value {
    let mut archive = zip::ZipArchive::new(Cursor::new(design)).unwrap();
    let member = archive.by_name("document.json").unwrap();
    serde_json::from_reader(member).unwrap()
}

#[test]
fn a_thin_extrude_of_nested_loops_writes_every_curve_and_no_region() {
    let _integration_test = crate::parallel_test();
    for (name, loops) in SKETCHES {
        for wall in walls() {
            let (output, report) = write(&thin_model(&loops, &wall.typed));
            assert!(
                report
                    .outcome()
                    .unwrap()
                    .features
                    .iter()
                    .all(|f| f.status == FeatureStatus::Mapped),
                "{name}: {:?}",
                report.outcome()
            );
            let document = document(&output);
            let features = document["features"].as_array().unwrap();
            // One sketch and one extrude build the walls. The original geometry follows them,
            // switched off, as after every history that isn't checked: it stands in for nothing.
            assert_eq!(
                features
                    .iter()
                    .map(|f| (f["type"].as_str().unwrap(), f["suppressed"] == true))
                    .collect::<Vec<_>>(),
                [("sketch", false), ("extrude", false), ("import", true)],
                "{name}"
            );
            let (sketch, extrude) = (&features[0], &features[1]);
            assert_eq!(extrude["sketch"], sketch["id"], "{name}");
            assert_eq!(extrude["operation"], "new_body", "{name}");
            // A picked region would make the inner loop a hole of the outer one.
            assert_eq!(extrude["profiles"], json!({"type":"all"}), "{name}");
            let thin = &extrude["thin"];
            let (side, thickness, thickness2) = wall.written;
            assert_eq!(thin["side"].as_str(), side, "{name}");
            assert_eq!(thin["thickness"], thickness, "{name}");
            assert_eq!(thin["thickness2"].as_str(), thickness2, "{name}");
            // The wall follows every drawn curve, of both loops, once.
            let ids = |rows: &Value, id: fn(&Value) -> Value| {
                let mut ids: Vec<String> = rows
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|row| id(row).as_str().unwrap().to_owned())
                    .collect();
                ids.sort();
                ids
            };
            let drawn = ids(&sketch["sketch"]["curves"], |row| row["id"].clone());
            let count: usize = loops.iter().map(|shape| shape.curves(1).len()).sum();
            assert_eq!(drawn.len(), count, "{name}");
            assert_eq!(ids(&thin["curves"], Value::clone), drawn, "{name}");
        }
    }
}

#[test]
fn a_thin_extrude_of_nested_loops_replays_as_one_exact_wall_per_loop() {
    let _integration_test = crate::parallel_test();
    let Some(cli) = solidcraft() else {
        return;
    };
    if !replays_thin(&cli) {
        return;
    }
    let evaluator = CliEvaluator::new(cli);
    for (name, loops) in SKETCHES {
        for wall in walls() {
            let (output, _) = write(&thin_model(&loops, &wall.typed));
            let measured = evaluator
                .evaluate(&output, Duration::from_secs(120), "thin-ring")
                .unwrap();
            let bodies = measured["bodies"].as_array().unwrap();
            // Walls joined into one region would be one body, not two.
            assert_eq!(bodies.len(), 2, "{name}: {measured}");
            for shape in loops {
                // Reading the inner loop as a hole would swap its two sides: for the 5 mm
                // circle with a 1 mm wall outside, 9 * pi * 4 instead of 11 * pi * 4.
                let expected = shape.wall(wall.inside, wall.outside);
                let [low, high] = shape.wall_box(wall.outside);
                let near = |value: &Value, expected: f64| {
                    (value.as_f64().unwrap() - expected).abs() < 1e-6
                };
                let found = bodies.iter().filter(|body| {
                    near(&body["volume_mm3"], expected)
                        && (0..2).all(|axis| {
                            near(&body["bbox"]["min"][axis], low[axis])
                                && near(&body["bbox"]["max"][axis], high[axis])
                        })
                        && near(&body["bbox"]["min"][2], 0.0)
                        && near(&body["bbox"]["max"][2], HEIGHT)
                });
                assert_eq!(
                    found.count(),
                    1,
                    "{name}, {}: no single wall of {expected} mm3 in {low:?} to {high:?}: {measured}",
                    wall.typed
                );
            }
        }
    }
}

/// A 1 mm wall on the left or right of an L that runs 10 mm along x and turns clockwise.
fn clockwise_corner(side: &str) -> Model {
    let curves = vec![
        common::line(1, 1, [0.0, 0.0], [10.0, 0.0]),
        common::line(1, 2, [10.0, 0.0], [10.0, -10.0]),
    ];
    wall_beside(curves, side)
}

/// A 1 mm wall on the left or right of a line that runs 10 mm along x and the half circle of
/// radius 5 that leads on from it clockwise, drawn counterclockwise as every arc is.
fn clockwise_hook(side: &str) -> Model {
    let quarter = std::f64::consts::FRAC_PI_2;
    let curves = vec![
        common::line(1, 1, [0.0, 0.0], [10.0, 0.0]),
        common::entity(
            1,
            2,
            json!({"kind":"arc","value":{"center":{"u":10.0,"v":-5.0},"radius":5.0,
                "start":-quarter,"end":quarter}}),
        ),
    ];
    wall_beside(curves, side)
}

/// A 1 mm wall on the `side` of the open chain `curves`, picked in order.
fn wall_beside(curves: Vec<Value>, side: &str) -> Model {
    let picks = curves
        .iter()
        .map(|curve| json!({"target":{"kind":"sketch_entity","value":curve["id"]}}))
        .collect();
    let wall = json!({"kind":"one_side","value":{
        "side":{"kind":side},"value":common::lit(json!(1.0))}});
    thin_model_along(curves, Some(picks), &wall)
}

#[test]
fn a_wall_beside_a_clockwise_open_chain_is_written_for_the_side_the_chain_bends_to() {
    let _integration_test = crate::parallel_test();
    for (model, side, written) in [
        (clockwise_corner("left"), "left", "outside"),
        (clockwise_corner("right"), "right", "inside"),
        (clockwise_hook("left"), "left", "outside"),
        (clockwise_hook("right"), "right", "inside"),
    ] {
        let (output, report) = write(&model);
        assert!(
            report
                .outcome()
                .unwrap()
                .features
                .iter()
                .all(|f| f.status == FeatureStatus::Mapped),
            "{side}: {:?}",
            report.outcome()
        );
        let document = document(&output);
        let extrude = document["features"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["type"] == "extrude")
            .unwrap();
        assert_eq!(extrude["thin"]["side"], written, "{side}");
    }
}

#[test]
fn a_wall_beside_a_clockwise_open_chain_replays_on_the_stated_side() {
    let _integration_test = crate::parallel_test();
    let Some(cli) = solidcraft() else {
        return;
    };
    if !replays_thin(&cli) {
        return;
    }
    let evaluator = CliEvaluator::new(cli);
    // Left of the chain is outside its corner or arc, right is inside it.
    for (model, side, low, high, area) in [
        (
            clockwise_corner("left"),
            "left",
            [0.0, -10.0],
            [11.0, 1.0],
            21.0,
        ),
        (
            clockwise_corner("right"),
            "right",
            [0.0, -10.0],
            [10.0, 0.0],
            19.0,
        ),
        // Half a ring from 5 to 6 mm, and from 4 to 5 mm.
        (
            clockwise_hook("left"),
            "left",
            [0.0, -11.0],
            [16.0, 1.0],
            10.0 + 5.5 * PI,
        ),
        (
            clockwise_hook("right"),
            "right",
            [0.0, -10.0],
            [15.0, 0.0],
            10.0 + 4.5 * PI,
        ),
    ] {
        let (output, _) = write(&model);
        let measured = evaluator
            .evaluate(&output, Duration::from_secs(120), "thin-corner")
            .unwrap();
        let [body] = measured["bodies"].as_array().unwrap().as_slice() else {
            panic!("{side}: {measured}");
        };
        let near = |value: &Value, expected: f64| (value.as_f64().unwrap() - expected).abs() < 1e-6;
        assert!(
            near(&body["volume_mm3"], area * HEIGHT),
            "{side}: {measured}"
        );
        for axis in 0..2 {
            assert!(
                near(&body["bbox"]["min"][axis], low[axis])
                    && near(&body["bbox"]["max"][axis], high[axis]),
                "{side}: {measured}"
            );
        }
    }
}

/// Whether the SolidCraft the tests use can open a thin extrude at all.
fn replays_thin(cli: &Path) -> bool {
    let version = solidcraft_version(&Verification::With(cli.to_path_buf()))
        .and_then(|line| {
            let release = line.split_whitespace().last()?;
            release.trim_start_matches('v').parse().ok()
        })
        .unwrap();
    let supported = VersionGate::ThinExtrude.supported(version);
    if !supported {
        eprintln!("skipped: thin extrudes need SolidCraft 0.44 or newer");
    }
    supported
}
