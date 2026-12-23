use std::f64::consts::PI;

use super::*;

const UP: (V3, V3) = ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
/// Two L sections, 20 by 10 mm and 30 by 16 mm; both turn left.
const SMALL: [P2; 3] = [[0.0, 0.0], [20.0, 0.0], [20.0, 10.0]];
const LARGE: [P2; 3] = [[0.0, 0.0], [30.0, 0.0], [30.0, 16.0]];

fn wall(side: &str, radius: Option<f64>) -> Value {
    let mut wall = json!({"thickness": 2.0, "side": side});
    if let Some(radius) = radius {
        wall["inside_radius"] = json!(radius);
    }
    wall
}

fn chain(sketch: &str, points: &[P2]) -> Vec<Value> {
    points
        .windows(2)
        .enumerate()
        .map(|(index, pair)| {
            json!({"id": format!("{sketch}{index}"), "sketch": sketch, "construction": false,
                "geometry": {"kind": "line",
                    "start": {"u": pair[0][0], "v": pair[0][1]},
                    "end": {"u": pair[1][0], "v": pair[1][1]}}})
        })
        .collect()
}

/// A source sketch: its rows, origin and axes.
type Source = (Vec<Value>, V3, (V3, V3));

fn map_for(
    first: Source,
    second: Source,
    wall: &Value,
    target: crate::SolidCraftVersion,
) -> Result<(Vec<Value>, Vec<Value>), String> {
    let mut entities = first.0.clone();
    entities.extend(second.0.clone());
    let model = json!({"sketch_entities": entities});
    let mut ctx = Context::testing(&model);
    ctx.target_version = target;
    for (id, name, (rows, origin, (x, y))) in [(1, "a", first), (2, "b", second)] {
        let (_, mapped) = synthesized(id, name, (origin, x, y), &rows).unwrap();
        ctx.sketches.insert(name.to_owned(), mapped);
    }
    ctx.next_id = 3;
    let section = |sketch: &str| {
        json!({"kind": "profile",
            "value": {"kind": "planar", "value": {"kind": "sketch", "value": sketch}}})
    };
    sections(
        &json!({"id": "loft", "name": "Flange"}),
        &[section("a"), section("b")],
        wall,
        &mut ctx,
        &[],
    )
}

fn map(first: Source, second: Source, wall: &Value) -> Result<(Vec<Value>, Vec<Value>), String> {
    map_for(first, second, wall, crate::SolidCraftVersion::default())
}

fn lower(points: &[P2]) -> Source {
    (chain("a", points), [0.0; 3], UP)
}

fn upper(points: &[P2]) -> Source {
    (chain("b", points), [0.0, 0.0, 10.0], UP)
}

/// The area a section's boundary encloses: the polygon of its corners, and the circle segment
/// each arc adds or takes away.
fn area(sketch: &Value, section: &Value) -> f64 {
    let sketch = &sketch["sketch"];
    let position = |index: &Value| -> P2 {
        let at = &sketch["points"][usize::try_from(index.as_u64().unwrap()).unwrap()]["pos"];
        [at[0].as_f64().unwrap(), at[1].as_f64().unwrap()]
    };
    let curves: Vec<&Value> = section["profiles"]["loops"][0]
        .as_array()
        .unwrap()
        .iter()
        .map(|id| {
            sketch["curves"]
                .as_array()
                .unwrap()
                .iter()
                .find(|curve| curve["id"] == *id)
                .unwrap()
        })
        .collect();
    let next = curves[1];
    let mut at = if curves[0]["b"] == next["a"] || curves[0]["b"] == next["b"] {
        curves[0]["a"].clone()
    } else {
        curves[0]["b"].clone()
    };
    let first = at.clone();
    let mut sum = 0.0;
    for curve in curves {
        let forward = curve["a"] == at;
        assert!(forward || curve["b"] == at, "the boundary is one ring");
        let to = if forward { &curve["b"] } else { &curve["a"] }.clone();
        let ([ax, ay], [bx, by]) = (position(&at), position(&to));
        sum += (ax * by - ay * bx) / 2.0;
        if curve["type"] == "arc" {
            let center = position(&curve["c"]);
            let angle = |point: &Value| {
                let [x, y] = sub(position(point), center);
                y.atan2(x)
            };
            let sweep = (angle(&curve["b"]) - angle(&curve["a"])).rem_euclid(2.0 * PI);
            let [x, y] = sub(position(&curve["a"]), center);
            let segment = (x * x + y * y) / 2.0 * (sweep - sweep.sin());
            sum += if forward { segment } else { -segment };
        }
        at = to;
    }
    assert_eq!(at, first, "the boundary is closed");
    sum.abs()
}

fn freedom(sketch: &Value, skip: Option<&str>) -> Option<usize> {
    let rows = |key: &str| sketch["sketch"][key].as_array().unwrap().clone();
    let constraints: Vec<Value> = rows("constraints")
        .into_iter()
        .filter(|row| skip.is_none_or(|kind| row["type"] != kind))
        .collect();
    super::super::dof::freedom(&rows("points"), &rows("curves"), &constraints)
}

#[test]
fn two_l_sections_enclose_the_hand_calculated_volume() {
    // Straight walls are 2 mm times their length; the bend is a quarter ring of radii 1 and
    // 3 mm, 2 pi mm2. The section area grows evenly over the 10 mm between the sections.
    let ring = 2.0 * PI;
    for (side, radius, areas) in [
        ("left", 1.0, [48.0 + ring, 80.0 + ring]),
        ("right", 1.0, [56.0 + ring, 88.0 + ring]),
        ("left", 0.0, [56.0, 88.0]),
        ("right", 0.0, [64.0, 96.0]),
    ] {
        let (sketches, sections) =
            map(lower(&SMALL), upper(&LARGE), &wall(side, Some(radius))).unwrap();
        let found: Vec<f64> = sketches
            .iter()
            .zip(&sections)
            .map(|(sketch, section)| area(sketch, section))
            .collect();
        let volume = 10.0 * (found[0] + found[1]) / 2.0;
        let expected = 10.0 * (areas[0] + areas[1]) / 2.0;
        assert!(
            (volume - expected).abs() < 1e-6,
            "{side} {radius}: {volume}, expected {expected}"
        );
        for (found, expected) in found.iter().zip(areas) {
            assert!((found - expected).abs() < 1e-6, "{side} {radius}: {found}");
        }
    }
}

#[test]
fn section_sketches_come_before_the_loft_in_the_section_planes() {
    let (sketches, sections) = map(lower(&SMALL), upper(&LARGE), &wall("left", Some(1.0))).unwrap();
    assert_eq!(sketches[0]["name"], "Flange section 1");
    assert_eq!(sketches[1]["name"], "Flange section 2");
    assert_eq!(sections[0]["sketch"], 3);
    assert_eq!(sections[1]["sketch"], 4);
    assert_eq!(
        sketches[1]["plane"]["plane"]["origin"],
        json!([0.0, 0.0, 10.0])
    );
    // Two faces of two lines and a bend, and the two ends; the source's lines are not part.
    assert_eq!(
        sections[0]["profiles"]["loops"][0]
            .as_array()
            .unwrap()
            .len(),
        8
    );
}

#[test]
fn the_thickness_and_the_inside_radius_are_all_that_drives_a_section() {
    let u: [P2; 4] = [[0.0, 20.0], [0.0, 0.0], [30.0, 0.0], [30.0, 20.0]];
    let z: [P2; 4] = [[0.0, 0.0], [20.0, 0.0], [20.0, 15.0], [40.0, 15.0]];
    let slanted: [P2; 3] = [[0.0, 0.0], [20.0, 0.0], [30.0, 15.0]];
    for points in [&SMALL[..], &u, &z, &slanted] {
        for side in ["left", "right"] {
            let (sketches, _) = map(lower(points), upper(points), &wall(side, Some(1.5))).unwrap();
            let sketch = &sketches[0];
            assert_eq!(freedom(sketch, None), Some(0), "{side} {points:?}");
            assert_eq!(freedom(sketch, Some("point_line_distance")), Some(1));
            assert_eq!(freedom(sketch, Some("radius")), Some(1));
            let value = |kind: &str| {
                let rows = sketch["sketch"]["constraints"].as_array().unwrap();
                let found: Vec<&Value> = rows.iter().filter(|row| row["type"] == kind).collect();
                assert_eq!(found.len(), 1, "one {kind} for the whole section");
                found[0]["value"].as_f64().unwrap()
            };
            assert!((value("point_line_distance") - 2.0).abs() < 1e-12);
            assert!((value("radius") - 1.5).abs() < 1e-12);

            let (sketches, _) = map(lower(points), upper(points), &wall(side, Some(0.0))).unwrap();
            assert_eq!(
                freedom(&sketches[0], None),
                Some(0),
                "sharp {side} {points:?}"
            );
        }
    }
}

#[test]
fn a_flat_wall_needs_no_radius_and_lines_in_one_direction_are_one_wall() {
    let straight = [[0.0, 0.0], [8.0, 0.0], [20.0, 0.0]];
    let (sketches, sections) =
        map(lower(&straight), upper(&straight), &wall("left", None)).unwrap();
    assert!((area(&sketches[0], &sections[0]) - 40.0).abs() < 1e-9);
    assert_eq!(freedom(&sketches[0], None), Some(0));
}

#[test]
fn the_order_the_sketch_lists_its_lines_in_does_not_matter() {
    let mut first = lower(&SMALL);
    first.0.reverse();
    let (sketches, sections) = map(first, upper(&LARGE), &wall("left", Some(1.0))).unwrap();
    assert!((area(&sketches[0], &sections[0]) - (48.0 + 2.0 * PI)).abs() < 1e-6);
}

fn turned(mut source: Source, line: usize) -> Source {
    let geometry = source.0[line]["geometry"].clone();
    source.0[line]["geometry"]["start"] = geometry["end"].clone();
    source.0[line]["geometry"]["end"] = geometry["start"].clone();
    source
}

#[test]
fn the_first_listed_line_gives_the_direction_of_the_side() {
    let ring = 2.0 * PI;
    // A later line stored backwards changes nothing. The first line stored backwards turns the
    // walk around, so its left is the outside of the turn.
    for (line, areas) in [
        (1, [48.0 + ring, 80.0 + ring]),
        (0, [56.0 + ring, 88.0 + ring]),
    ] {
        let (sketches, sections) = map(
            turned(lower(&SMALL), line),
            turned(upper(&LARGE), line),
            &wall("left", Some(1.0)),
        )
        .unwrap();
        for ((sketch, section), expected) in sketches.iter().zip(&sections).zip(areas) {
            let found = area(sketch, section);
            assert!((found - expected).abs() < 1e-6, "line {line}: {found}");
        }
    }
    // Sections that walk opposite ways have no one side.
    let error = map(
        lower(&SMALL),
        turned(upper(&LARGE), 0),
        &wall("left", Some(1.0)),
    )
    .unwrap_err();
    assert!(error.contains("runs in different directions"), "{error}");
}

#[test]
fn thin_lofts_without_an_exact_outline_are_refused_by_name() {
    let round = wall("left", Some(1.0));
    let mut forked = lower(&SMALL);
    forked.0.extend(
        chain("a", &[[20.0, 0.0], [25.0, -5.0]])
            .into_iter()
            .map(|mut row| {
                row["id"] = json!("a8");
                row
            }),
    );
    let mut curved = lower(&SMALL);
    curved.0.push(
        json!({"id": "a9", "sketch": "a", "construction": false, "geometry": {
            "kind": "circle", "center": {"u": 50.0, "v": 50.0}, "radius": 1.0}}),
    );
    let tilted = (
        chain("b", &LARGE),
        [0.0, 0.0, 10.0],
        ([1.0, 0.0, 0.0], [0.0, 0.8, 0.6]),
    );
    let facing = (
        chain("b", &LARGE),
        [0.0, 0.0, 10.0],
        ([1.0, 0.0, 0.0], [0.0, -1.0, 0.0]),
    );
    let closed = [[0.0, 0.0], [20.0, 0.0], [20.0, 10.0], [0.0, 0.0]];
    let narrow = [[0.0, 20.0], [0.0, 0.0], [3.0, 0.0], [3.0, 20.0]];
    for (first, second, wall, reason) in [
        (
            lower(&SMALL),
            upper(&[[0.0, 0.0], [30.0, 0.0]]),
            &round,
            "with 1 and 0 corners",
        ),
        (
            lower(&SMALL),
            tilted,
            &round,
            "sections that are not parallel",
        ),
        (lower(&SMALL), facing, &round, "face opposite ways"),
        (
            lower(&SMALL),
            (chain("b", &LARGE), [0.0; 3], UP),
            &round,
            "two sections in one plane",
        ),
        (
            lower(&SMALL),
            upper(&[[0.0, 0.0], [30.0, 0.0], [35.0, 16.0]]),
            &round,
            "line 2 of the two sections runs in different directions",
        ),
        (forked, upper(&LARGE), &round, "one open chain"),
        (curved, upper(&LARGE), &round, "a curve that is not a line"),
        (lower(&closed), upper(&closed), &round, "a closed section"),
        (lower(&narrow), upper(&narrow), &round, "is too short"),
        (
            lower(&SMALL),
            upper(&LARGE),
            &wall("left", None),
            "inside radius of its bends is not stated",
        ),
    ] {
        let error = map(first, second, wall).unwrap_err();
        assert!(error.contains(reason), "{reason}: {error}");
    }
}

#[test]
fn a_wall_that_runs_into_itself_is_refused() {
    // The last line comes back to within one thickness of the first.
    let hook: [P2; 5] = [
        [0.0, 0.0],
        [30.0, 0.0],
        [30.0, 20.0],
        [10.0, 20.0],
        [10.0, 1.0],
    ];
    let error = map(lower(&hook), upper(&hook), &wall("left", Some(0.0))).unwrap_err();
    assert!(error.contains("runs into itself"), "{error}");
}

#[test]
fn a_third_section_and_an_older_target_keep_the_original() {
    let round = wall("left", Some(1.0));
    let model = json!({});
    let mut ctx = Context::testing(&model);
    let error = sections(
        &json!({}),
        &[json!({}), json!({}), json!({})],
        &round,
        &mut ctx,
        &[],
    )
    .unwrap_err();
    assert!(error.contains("more than two sections"), "{error}");
    let error = map_for(
        lower(&SMALL),
        upper(&LARGE),
        &round,
        crate::SolidCraftVersion::V0_52_0,
    )
    .unwrap_err();
    assert!(error.contains("SolidCraft 0.69 or newer"), "{error}");
}
