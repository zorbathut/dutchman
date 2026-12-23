use super::*;
fn enclose(rows: &[Value], corners: [P; 4], side: Option<&str>) -> Result<Vec<Value>, String> {
    super::enclose(rows, corners, side).map(|closed| closed.rows)
}
const BOX: [P; 4] = [[-5.0, -5.0], [5.0, -5.0], [5.0, 5.0], [-5.0, 5.0]];
fn assert_crossing_sides(rows: &[Value], expected: f64) {
    for (side, complement) in [("left", false), ("right", true)] {
        let result = enclose(rows, BOX, Some(side)).unwrap();
        let rectangle = result
            .iter()
            .filter(|r| r["id"].as_str().unwrap().starts_with("outside-boundary-"))
            .count();
        assert_eq!(rectangle, if complement { 4 } else { 0 });
        let curves: Vec<_> = result
            .iter()
            .take(result.len() - rectangle)
            .map(|r| Curve::read(r).unwrap())
            .collect();
        assert!(near(curves.first().unwrap().a, curves.last().unwrap().b));
        let area: f64 = curves
            .iter()
            .map(|c| {
                cross(c.a, c.b)
                    + c.arc
                        .map_or(0.0, |(_, r, s, e)| r * r * ((e - s) - (e - s).sin()))
            })
            .sum::<f64>()
            / 2.0;
        assert!((area - expected).abs() < EPS);
    }
}
#[test]
fn meeting_line_extensions_preserve_both_material_sides() {
    let rows = vec![
        line([-1.0, 0.0], [-2.0, 1.0], 0).row,
        line([-2.0, 1.0], [2.0, 1.0], 1).row,
        line([2.0, 1.0], [1.0, 0.0], 2).row,
    ];
    // The directed loop is clockwise; reversing the chain swaps the sides.
    let reversed: Vec<_> = rows
        .iter()
        .rev()
        .enumerate()
        .map(|(i, r)| {
            let c = Curve::read(r).unwrap();
            line(c.b, c.a, i).row
        })
        .collect();
    assert_crossing_sides(&reversed, 4.0);
}
#[test]
fn meeting_arc_tangents_preserve_both_material_sides() {
    let arc = json!({"id":"arc","geometry":{"kind":"arc",
        "center":{"u":0.0,"v":0.0},"radius":1.0,
        "start_angle":0.0,"end_angle":3.0 * std::f64::consts::FRAC_PI_2}});
    assert_crossing_sides(&[arc], 1.0 + 3.0 * std::f64::consts::PI / 4.0);
}
/// The area `enclose` leaves inside its one closed loop.
fn area(rows: &[Value], side: &str) -> f64 {
    let result = enclose(rows, BOX, Some(side)).unwrap();
    let mut rest: Vec<_> = result.iter().map(|r| Curve::read(r).unwrap()).collect();
    for c in &rest {
        let meets = rest
            .iter()
            .filter(|d| near(c.b, d.a) || near(c.b, d.b))
            .count();
        assert_eq!(meets, 2);
    }
    // Source curves keep their stored direction; orient each by a boundary walk.
    let first = rest.remove(0);
    let origin = first.a;
    let mut p = first.b;
    let mut twice = first.twice_area([0.0, 0.0]).0;
    while !rest.is_empty() {
        let i = rest
            .iter()
            .position(|c| near(p, c.a) || near(p, c.b))
            .unwrap();
        let c = rest.remove(i);
        let c = if near(p, c.a) { c } else { c.reversed() };
        twice += c.twice_area([0.0, 0.0]).0;
        p = c.b;
    }
    assert!(near(p, origin));
    twice.abs() / 2.0
}
/// The side belongs to the first listed curve as it is stored, however the others run.
#[test]
fn the_first_listed_curve_gives_the_direction_of_its_chain() {
    const P0: P = [-3.0, -1.0];
    const P1: P = [-1.0, 1.0];
    const P2: P = [1.0, 1.0];
    const P3: P = [3.0, -0.5];
    let rows = |ends: &[(P, P)]| -> Vec<Value> {
        ends.iter()
            .enumerate()
            .map(|(id, (a, b))| line(*a, *b, id).row)
            .collect()
    };
    let forward = rows(&[(P0, P1), (P1, P2), (P2, P3)]);
    let (above, below) = (area(&forward, "left"), area(&forward, "right"));
    assert!((above + below - 100.0).abs() < EPS && (above - below).abs() > 1.0);
    for along in [
        [(P0, P1), (P2, P1), (P2, P3)],
        [(P0, P1), (P3, P2), (P2, P1)],
        [(P1, P2), (P0, P1), (P2, P3)],
        [(P1, P2), (P3, P2), (P1, P0)],
        [(P2, P3), (P1, P2), (P0, P1)],
    ] {
        assert!(
            (area(&rows(&along), "left") - above).abs() < EPS,
            "{along:?}"
        );
        assert!(
            (area(&rows(&along), "right") - below).abs() < EPS,
            "{along:?}"
        );
    }
    for against in [
        [(P1, P0), (P1, P2), (P2, P3)],
        [(P2, P1), (P0, P1), (P2, P3)],
        [(P3, P2), (P2, P1), (P1, P0)],
    ] {
        assert!(
            (area(&rows(&against), "left") - below).abs() < EPS,
            "{against:?}"
        );
        assert!(
            (area(&rows(&against), "right") - above).abs() < EPS,
            "{against:?}"
        );
    }
}
#[test]
fn a_reversed_arc_closes_the_same_region() {
    let quarter = |start: f64, end: f64| json!({"id":"arc","geometry":{"kind":"arc","center":{"u":1.0,"v":1.0},"radius":1.0,"start_angle":start,"end_angle":end}});
    let straight = line([-1.0, 0.0], [1.0, 0.0], 0).row;
    let turn = std::f64::consts::FRAC_PI_2;
    for side in ["left", "right"] {
        let forward = area(&[straight.clone(), quarter(-turn, 0.0)], side);
        let backward = area(&[straight.clone(), quarter(0.0, -turn)], side);
        assert!((forward - backward).abs() < EPS, "{side}");
    }
}
#[test]
fn l_chain_sides_partition_the_rectangle() {
    let rows = vec![
        line([-2.0, 0.0], [0.0, 0.0], 0).row,
        line([0.0, 0.0], [0.0, 2.0], 1).row,
    ];
    let areas = ["left", "right"].map(|side| area(&rows, side));
    assert!((areas.iter().sum::<f64>() - 100.0).abs() < EPS);
}
/// An end on an edge of the body, short of it, or past it gives one region: the extension goes on
/// to the rectangle in every case.
#[test]
fn the_place_of_an_end_along_its_extension_does_not_change_the_region() {
    for side in ["left", "right"] {
        let [short, edge, past] = [1.0, 3.0, 4.0].map(|reach| {
            let rows = [
                line([-reach, 0.0], [0.0, 0.0], 0).row,
                line([0.0, 0.0], [0.0, reach], 1).row,
            ];
            area(&rows, side)
        });
        assert!((short - edge).abs() < EPS && (past - edge).abs() < EPS);
    }
}
/// Rounding must not turn the touch of a large arc and its extension into a second crossing.
#[test]
fn a_large_tangent_arc_at_an_end_closes_on_both_sides() {
    const WIDE: [P; 4] = [
        [-5000.0, -5000.0],
        [5000.0, -5000.0],
        [5000.0, 5000.0],
        [-5000.0, 5000.0],
    ];
    let turn = std::f64::consts::FRAC_PI_2;
    for angle in [0.3_f64, 0.7, 1.1] {
        let along = [angle.cos(), angle.sin()];
        let [u, v] = mul([-angle.sin(), angle.cos()], 1000.0);
        let straight = line(mul(along, -2000.0), [0.0, 0.0], 0).row;
        let ends = [(angle - turn, angle), (angle, angle - turn)];
        for (start, end) in ends {
            let arc = json!({"id":"arc","geometry":{"kind":"arc","center":{"u":u,"v":v},
                "radius":1000.0,"start_angle":start,"end_angle":end}});
            for side in ["left", "right"] {
                let rows = enclose(&[straight.clone(), arc.clone()], WIDE, Some(side));
                assert!(rows.unwrap().contains(&arc), "{angle} {side}");
            }
        }
    }
}
#[test]
fn single_line_and_line_arc_close_exactly() {
    let straight = line([-1.0, 0.0], [1.0, 0.0], 0).row;
    for side in ["left", "right"] {
        assert!(enclose(std::slice::from_ref(&straight), BOX, Some(side)).is_ok());
    }
    let arc = json!({"id":"arc","geometry":{"kind":"arc","center":{"u":1.0,"v":1.0},"radius":1.0,"start_angle":-std::f64::consts::FRAC_PI_2,"end_angle":0.0}});
    for side in ["left", "right"] {
        let region = enclose(&[straight.clone(), arc.clone()], BOX, Some(side)).unwrap();
        assert!(region.contains(&arc));
    }
}
/// Separate chains are found with their extensions crossing, meeting nowhere, or parallel, and
/// each closes a region of its own.
#[test]
fn separate_chains_are_cut_one_by_one() {
    let row = |a: P, b: P, id: usize| line(a, b, id).row;
    let mut helper = row([-3.0, 0.0], [3.0, 0.0], 9);
    helper["construction"] = json!(true);
    let cases = [
        // Parallel lines, 3 and 2 from the left and the right side of the rectangle.
        (
            row([-2.0, -1.0], [-2.0, 1.0], 0),
            row([3.0, 1.0], [3.0, -1.0], 1),
            30.0,
            20.0,
        ),
        // The extension of the first line crosses that of the second line.
        (
            row([-1.0, -1.0], [-1.0, -2.0], 0),
            row([1.0, 1.0], [2.0, 1.0], 1),
            60.0,
            40.0,
        ),
    ];
    for (first, second, one, two) in cases {
        let rows = [first.clone(), helper.clone(), second.clone()];
        let ids = |row: &Value| vec![row["id"].clone()];
        assert_eq!(separate_chains(&rows).unwrap(), [ids(&first), ids(&second)]);
        for side in ["left", "right"] {
            assert!(enclose(&rows, BOX, Some(side))
                .unwrap_err()
                .contains("several separate chains"));
        }
        for (row, left) in [(first, one), (second, two)] {
            let row = std::slice::from_ref(&row);
            assert!((area(row, "left") - left).abs() < EPS, "{row:?}");
            assert!((area(row, "right") - (100.0 - left)).abs() < EPS, "{row:?}");
        }
    }
    let chain = [
        row([-1.0, 0.0], [0.0, 0.0], 0),
        row([0.0, 0.0], [0.0, 1.0], 1),
    ];
    assert!(separate_chains(&chain).is_none());
    let mut closed = vec![
        row([-1.0, -1.0], [1.0, -1.0], 0),
        row([1.0, -1.0], [0.0, 1.0], 1),
        row([0.0, 1.0], [-1.0, -1.0], 2),
        row([-3.0, 2.0], [3.0, 2.0], 3),
    ];
    closed.push(row([-3.0, 3.0], [3.0, 3.0], 4));
    assert!(separate_chains(&closed).is_none());
}
#[test]
fn crossing_extensions_and_mixed_loops_are_refused() {
    let crossing = vec![
        line([-1.0, 0.0], [-2.0, 1.0], 0).row,
        line([-2.0, 1.0], [2.0, -1.0], 1).row,
        line([2.0, -1.0], [-2.0, -1.0], 3).row,
        line([-2.0, -1.0], [2.0, 1.0], 4).row,
        line([2.0, 1.0], [1.0, 0.0], 2).row,
    ];
    assert!(enclose(&crossing, BOX, Some("left"))
        .unwrap_err()
        .contains("cross"));
    let mut mixed = vec![
        line([-1.0, -1.0], [1.0, -1.0], 0).row,
        line([1.0, -1.0], [0.0, 1.0], 1).row,
        line([0.0, 1.0], [-1.0, -1.0], 2).row,
    ];
    mixed.push(line([-3.0, 2.0], [3.0, 2.0], 3).row);
    assert!(enclose(&mixed, BOX, Some("left"))
        .unwrap_err()
        .contains("closed loop mixed"));
    assert!(enclose(&crossing, BOX, None)
        .unwrap_err()
        .contains("material side"));
}

mod splines {
    use super::*;
    const BOX: [P; 4] = [[-5.0, -5.0], [5.0, -5.0], [5.0, 5.0], [-5.0, 5.0]];

    /// A clamped Bezier spline with these poles.
    fn spline(poles: &[P]) -> Value {
        let knots: Vec<f64> = [0.0, 1.0]
            .iter()
            .flat_map(|k| std::iter::repeat_n(*k, poles.len()))
            .collect();
        let points: Vec<Value> = poles.iter().map(|[u, v]| json!({"u":u,"v":v})).collect();
        json!({"id":"spline","geometry":{"kind":"nurbs","curve":{"degree":poles.len() - 1,
            "periodic":false,"knots":knots,"poles":{"kind":"polynomial","points":points}}}})
    }
    fn area(rows: &[Value], side: &str) -> f64 {
        let result = enclose(rows, BOX, Some(side)).unwrap();
        for row in rows {
            assert!(result.contains(row), "the source curve changed: {row}");
        }
        let mut rest: Vec<_> = result.iter().map(|r| Curve::read(r).unwrap()).collect();
        let first = rest.remove(0);
        let origin = first.a;
        let mut p = first.b;
        let mut twice = first.twice_area([0.0, 0.0]).0;
        while !rest.is_empty() {
            let i = rest
                .iter()
                .position(|c| near(p, c.a) || near(p, c.b))
                .unwrap();
            let c = rest.remove(i);
            let c = if near(p, c.a) { c } else { c.reversed() };
            twice += c.twice_area([0.0, 0.0]).0;
            p = c.b;
        }
        assert!(near(p, origin));
        twice.abs() / 2.0
    }
    #[test]
    fn a_line_and_a_spline_close_on_both_sides() {
        const POLES: [P; 4] = [[-1.0, 0.0], [0.0, 0.0], [1.0, 1.0], [1.0, 2.0]];
        let straight = line([-3.0, 0.0], [-1.0, 0.0], 0).row;
        let curved = spline(&POLES);
        let mut back = POLES;
        back.reverse();
        let back = spline(&back);
        // Above the line and left of the spline, less the area under the spline.
        let (above, below) = (30.0 - 0.95, 70.95);
        for (rows, left, right) in [
            ([straight.clone(), curved.clone()], above, below),
            ([straight.clone(), back.clone()], above, below),
            ([curved, straight.clone()], above, below),
            ([back, straight], below, above),
        ] {
            assert!((area(&rows, "left") - left).abs() < EPS, "{rows:?}");
            assert!((area(&rows, "right") - right).abs() < EPS, "{rows:?}");
        }
    }
    #[test]
    fn a_hull_over_an_extension_is_split_until_the_spline_is_proven_clear() {
        // The middle pole is above the last line and its extension; the curve stops below them.
        let curved = spline(&[[-3.0, 0.0], [0.0, 2.0], [3.0, 0.0]]);
        let turned = |height: f64| {
            [
                curved.clone(),
                line([3.0, 0.0], [3.0, height], 1).row,
                line([3.0, height], [0.2, height], 2).row,
            ]
        };
        for side in ["left", "right"] {
            assert!(enclose(&turned(1.5), BOX, Some(side)).is_ok());
            assert!(enclose(&turned(0.5), BOX, Some(side))
                .unwrap_err()
                .contains("spline cannot be proven clear"));
        }
    }
    #[test]
    fn an_unclamped_spline_is_enclosed_over_its_active_knots() {
        // On its active span [2, 3] this is the parabola with poles (-0.5, 0.5), (0, 1), (0.5, 0.5).
        let rows = [unclamped([0.0, 1.0, 2.0, 3.0, 4.0, 5.0])];
        // The end tangents reach the box at (-5, -4) and (5, -4).
        let below = 2.0 * 14.625 + 5.5 + 1.0 / 6.0;
        assert!((area(&rows, "left") - (100.0 - below)).abs() < EPS);
        assert!((area(&rows, "right") - below).abs() < EPS);
    }
    fn unclamped(knots: [f64; 6]) -> Value {
        json!({"id":"spline","geometry":{"kind":"nurbs","curve":{"degree":2,
            "periodic":false,"knots":knots,"poles":{"kind":"polynomial",
            "points":[{"u":-1.0,"v":0.0},{"u":0.0,"v":1.0},{"u":1.0,"v":0.0}]}}}})
    }
    #[test]
    fn unproven_splines_are_refused() {
        // Without an active span there is no curve to clamp.
        assert!(enclose(
            &[unclamped([0.0, 1.0, 2.0, 2.0, 3.0, 4.0])],
            BOX,
            Some("left")
        )
        .unwrap_err()
        .contains("cannot be clamped"));
        let looped = spline(&[[-1.0, 0.0], [2.0, 2.0], [-2.0, 2.0], [1.0, 0.0]]);
        assert!(enclose(&[looped], BOX, Some("left"))
            .unwrap_err()
            .contains("crossing itself"));
        let outside = spline(&[[-1.0, 0.0], [0.0, 20.0], [1.0, 0.0]]);
        assert!(enclose(&[outside], BOX, Some("left"))
            .unwrap_err()
            .contains("inside the helper rectangle"));
    }
}

mod refusals {
    use super::*;
    #[test]
    fn only_sketches_without_a_free_end_count_as_closed() {
        let circle = json!({"geometry":{"kind":"circle","center":{"u":0.0,"v":0.0},"radius":1.0}});
        let open = line([-1.0, 0.0], [1.0, 0.0], 0).row;
        let corners = [[0.0, 0.0], [2.0, 0.0], [0.0, 2.0]];
        let triangle: Vec<Value> = (0..3)
            .map(|i| line(corners[i], corners[(i + 1) % 3], i).row)
            .collect();
        assert!(only_closed(std::slice::from_ref(&circle)));
        assert!(only_closed(&triangle));
        assert!(!only_closed(std::slice::from_ref(&open)));
        assert!(!only_closed(&[circle, open.clone()]));
        assert!(!only_closed(&triangle[..2]));
        assert!(!only_closed(&[]));
        // A construction line bounds nothing.
        let mut axis = open;
        axis["construction"] = json!(true);
        assert!(only_closed(&[triangle, vec![axis]].concat()));
    }

    #[test]
    fn branching_unsupported_curves_and_extra_chains_have_reasons() {
        let bounds = [[-5.0, -5.0], [5.0, -5.0], [5.0, 5.0], [-5.0, 5.0]];
        let branch = vec![
            line([-1.0, 0.0], [0.0, 0.0], 0).row,
            line([0.0, 0.0], [1.0, 0.0], 1).row,
            line([0.0, 0.0], [0.0, 1.0], 2).row,
        ];
        assert!(enclose(&branch, bounds, Some("left"))
            .unwrap_err()
            .contains("two free ends"));
        let circle = json!({"geometry":{"kind":"circle","center":{"u":0.0,"v":0.0},"radius":1.0}});
        assert!(enclose(&[circle], bounds, Some("left"))
            .unwrap_err()
            .contains("other curves"));
        let chains = vec![
            line([-1.0, -2.0], [1.0, -2.0], 0).row,
            line([-1.0, 0.0], [1.0, 0.0], 1).row,
            line([-1.0, 2.0], [1.0, 2.0], 2).row,
        ];
        assert!(enclose(&chains, bounds, Some("left"))
            .unwrap_err()
            .contains("several separate chains"));
    }
}
