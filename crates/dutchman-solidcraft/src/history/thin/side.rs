//! Which side of its picked curves a one-sided thin wall lies on.
//!
//! The source states left or right of an open chain as it runs along its first picked curve.
//! SolidCraft's `inside` is the side an open chain bends toward, whichever way it is drawn; only
//! a straight chain has its inside on the left of its first listed curve.
use std::collections::BTreeMap;

use super::super::sketch::{distance, Curve, Mapped, P2};

/// SolidCraft takes a chain as straight up to this signed area between the chain and its chord,
/// over the square of its length. Its inside is then the left of the first listed curve.
const STRAIGHT: f64 = 1e-9;

/// How far SolidCraft's solver is taken to move a point of a chain: this many millimeters, or this
/// share of the chain's length where that is more. An estimate, not a limit SolidCraft states.
///
/// SolidCraft solves a sketch again whenever it evaluates it. Constraints that hold within 1e-9
/// move nothing, and others are solved down to rounding. Dutchman writes dimensions that are off
/// by up to 1e-6 mm or 1e-6 radians, and SolidCraft accepts a solution within 1e-6 mm. Relations
/// such as collinear are written as the source states them, which trusts the source to meet them
/// as closely.
const SOLVED: f64 = 1e-6;

const NOT_ONE_CHAIN: &str = "the thin extrude states its wall on the left or right of curves that \
    are not one open chain, so its side is not known; this thin extrude is not supported yet";

/// One picked curve, as written.
pub(super) struct Link<'a> {
    pub curve: &'a Curve,
    /// Whether the source runs an arc clockwise. SolidCraft draws it the other way.
    pub clockwise: bool,
}

/// SolidCraft's side for a one-sided wall the source states as `side`, along `links` in the order
/// they are written.
pub(super) fn written(
    side: &str,
    links: &[Link<'_>],
    mapped: &Mapped,
) -> Result<&'static str, String> {
    let left = match side {
        "inside" => return Ok("inside"),
        "outside" => return Ok("outside"),
        "left" => true,
        "right" => false,
        _ => return Err(format!("the thin-wall side {side} is not supported yet")),
    };
    // Closed loops have no first curve to run along: left is the area they enclose.
    let bends_right = !closed(links) && bends_right(&bend(links, mapped)?)?;
    Ok(if left == bends_right {
        "outside"
    } else {
        "inside"
    })
}

/// Whether SolidCraft finds the chain bent to the right. A straight chain and one that bends left
/// both have their inside on the left, so straightening a chain that bends left turns nothing.
///
/// The solver could also bend a straight chain to the right, which is not refused: a dimension
/// that is off by 1e-6 mm can give a chain of 20 mm a bend of about -2.5e-8.
fn bends_right(chain: &Bend) -> Result<bool, String> {
    // A chain and its chord are at most twice as long as the chain, so points that move this far
    // change the area between them by no more than twice the move times the length.
    let straightened = 2.0 * SOLVED * chain.length.recip().max(1.0);
    if chain.area >= -STRAIGHT {
        Ok(false)
    } else if chain.area < -STRAIGHT - straightened {
        Ok(true)
    } else {
        Err(
            "the curves of the thin extrude bend to the right so little that SolidCraft could take \
             them as straight, which would turn the side of its wall; this thin extrude is not \
             supported yet"
                .to_owned(),
        )
    }
}

/// How one open chain bends, run along its first curve.
struct Bend {
    /// The signed area between the chain and its chord, over the square of its length: positive
    /// where the chain bends left.
    area: f64,
    length: f64,
}

/// Whether the curves are closed in themselves or close with each other, with no free end.
fn closed(links: &[Link<'_>]) -> bool {
    let mut uses: BTreeMap<usize, usize> = BTreeMap::new();
    for (start, end) in links
        .iter()
        .filter_map(|link| link.curve.start.zip(link.curve.end))
    {
        for point in [start, end] {
            *uses.entry(point).or_default() += 1;
        }
    }
    uses.values().all(|count| *count != 1)
}

fn bend(links: &[Link<'_>], mapped: &Mapped) -> Result<Bend, String> {
    let (first, rest) = links.split_first().ok_or(NOT_ONE_CHAIN)?;
    let (start, end) = ends(first)?;
    let at = |index: usize| -> Result<P2, String> {
        let (_, at) = mapped.points.get(index).ok_or(NOT_ONE_CHAIN)?;
        Ok(*at)
    };
    // Measured from the chain itself: far from the sketch's origin, rounding hides a small area.
    let origin = at(start)?;
    let near = |index: usize| at(index).map(|[u, v]| [u - origin[0], v - origin[1]]);

    let (mut area, mut length) = piece(first, &near)?;
    let (mut head, mut tail) = (start, end);
    let mut rest: Vec<&Link<'_>> = rest.iter().collect();
    // On past the end of the first curve, then back past its start.
    for onward in [true, false] {
        loop {
            let from = if onward { tail } else { head };
            let mut touching = Vec::new();
            for (index, link) in rest.iter().enumerate() {
                let (a, b) = ends(link)?;
                if a == from || b == from {
                    touching.push((index, a, b));
                }
            }
            let (index, a, b) = match touching.as_slice() {
                [] => break,
                [only] => *only,
                _ => return Err(NOT_ONE_CHAIN.to_owned()),
            };
            let (swept, along) = piece(rest.swap_remove(index), &near)?;
            // Whether the chain runs the curve from its start to its end.
            let forward = if onward { a == from } else { b == from };
            area += if forward { swept } else { -swept };
            length += along;
            let next = if a == from { b } else { a };
            if onward {
                tail = next;
            } else {
                head = next;
            }
        }
    }
    if !rest.is_empty() || head == tail {
        return Err(NOT_ONE_CHAIN.to_owned());
    }
    let area = (area + 0.5 * cross(near(tail)?, near(head)?)) / (length * length);
    if !area.is_finite() {
        return Err(NOT_ONE_CHAIN.to_owned());
    }
    Ok(Bend { area, length })
}

fn ends(link: &Link<'_>) -> Result<(usize, usize), String> {
    link.curve
        .start
        .zip(link.curve.end)
        .ok_or_else(|| NOT_ONE_CHAIN.to_owned())
}

/// The signed area a curve sweeps about the origin from its start to its end, and its length,
/// both as SolidCraft draws the curve between its written points.
fn piece(link: &Link<'_>, at: &impl Fn(usize) -> Result<P2, String>) -> Result<(f64, f64), String> {
    let (start, end) = ends(link)?;
    let (a, b) = (at(start)?, at(end)?);
    let chord = 0.5 * cross(a, b);
    match (link.curve.kind, link.curve.center) {
        ("line", _) => Ok((chord, distance(a, b))),
        ("arc", Some(center)) if !link.clockwise => {
            let c = at(center)?;
            let angle = |p: P2| (p[1] - c[1]).atan2(p[0] - c[0]);
            let mut sweep = angle(b) - angle(a);
            if sweep <= 1e-12 {
                sweep += std::f64::consts::TAU;
            }
            let radius = distance(c, a);
            let segment = 0.5 * radius * radius * (sweep - sweep.sin());
            Ok((chord + segment, radius * sweep))
        }
        _ => Err(
            "the thin extrude states its wall on the left or right of a chain with curves other \
             than lines and counterclockwise arcs; this thin extrude is not supported yet"
                .to_owned(),
        ),
    }
}

fn cross(a: P2, b: P2) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}

#[cfg(test)]
mod tests {
    use super::super::super::sketch::Shape;
    use super::*;

    /// A curve between two points: a line, or an arc about a third one.
    type Drawn = (usize, usize, Option<usize>);

    /// What `left` and `right` of the curves `drawn`, in that order, are written as.
    fn sides(points: &[P2], drawn: &[Drawn]) -> [Result<&'static str, String>; 2] {
        let curves: Vec<Curve> = drawn
            .iter()
            .enumerate()
            .map(|(index, (start, end, center))| Curve {
                pieces: Vec::new(),
                index,
                id: format!("c{index}"),
                kind: if center.is_some() { "arc" } else { "line" },
                start: Some(*start),
                end: Some(*end),
                center: *center,
            })
            .collect();
        let mapped = Mapped {
            feature: 1,
            normal: [0.0, 0.0, 1.0],
            origin: [0.0; 3],
            x_dir: [1.0, 0.0, 0.0],
            y_dir: [0.0, 1.0, 0.0],
            point_displacement: 0.0,
            points: points
                .iter()
                .enumerate()
                .map(|(index, at)| (format!("p{index}"), *at))
                .collect(),
            shapes: curves
                .iter()
                .map(|curve| (curve.id.clone(), Shape::Curve(curve.clone())))
                .collect(),
        };
        let links: Vec<Link<'_>> = curves
            .iter()
            .map(|curve| Link {
                curve,
                clockwise: false,
            })
            .collect();
        ["left", "right"].map(|side| written(side, &links, &mapped))
    }

    const BENDS_LEFT: [Result<&str, String>; 2] = [Ok("inside"), Ok("outside")];
    const BENDS_RIGHT: [Result<&str, String>; 2] = [Ok("outside"), Ok("inside")];

    #[test]
    fn a_bent_chain_has_its_inside_where_it_bends_to() {
        let clockwise = [[0.0, 0.0], [10.0, 0.0], [10.0, -10.0]];
        assert_eq!(
            sides(&clockwise, &[(0, 1, None), (1, 2, None)]),
            BENDS_RIGHT
        );
        // The second line drawn the other way.
        assert_eq!(
            sides(&clockwise, &[(0, 1, None), (2, 1, None)]),
            BENDS_RIGHT
        );
        // Picked from its other end, the same L runs the other way and bends left.
        assert_eq!(sides(&clockwise, &[(2, 1, None), (1, 0, None)]), BENDS_LEFT);
        assert_eq!(sides(&clockwise, &[(2, 1, None), (0, 1, None)]), BENDS_LEFT);
        let counterclockwise = [[0.0, 0.0], [10.0, 0.0], [10.0, 10.0]];
        assert_eq!(
            sides(&counterclockwise, &[(0, 1, None), (1, 2, None)]),
            BENDS_LEFT
        );
        // The same far from the sketch's origin.
        let far = clockwise.map(|[u, v]| [u + 1e6, v - 1e6]);
        assert_eq!(sides(&far, &[(0, 1, None), (1, 2, None)]), BENDS_RIGHT);
    }

    #[test]
    fn a_z_bends_to_the_side_of_its_larger_area() {
        // Its walls on the two sides have one volume, so no volume shows a wrong side.
        let z = [[0.0, 0.0], [10.0, 0.0], [10.0, 5.0], [30.0, 5.0]];
        let drawn = [(0, 1, None), (1, 2, None), (2, 3, None)];
        assert_eq!(sides(&z, &drawn), BENDS_RIGHT);
        // Started in the middle, in the same direction.
        let middle = [(1, 2, None), (2, 3, None), (0, 1, None)];
        assert_eq!(sides(&z, &middle), BENDS_RIGHT);
        // With equal arms it has no area and counts as straight.
        let even = [[0.0, 0.0], [10.0, 0.0], [10.0, 5.0], [20.0, 5.0]];
        assert_eq!(sides(&even, &drawn), BENDS_LEFT);
    }

    #[test]
    fn a_straight_chain_keeps_the_left_of_its_first_curve() {
        let points = [[0.0, 0.0], [10.0, 0.0], [25.0, 0.0]];
        assert_eq!(sides(&points, &[(0, 1, None)]), BENDS_LEFT);
        assert_eq!(sides(&points, &[(1, 0, None)]), BENDS_LEFT);
        assert_eq!(sides(&points, &[(0, 1, None), (2, 1, None)]), BENDS_LEFT);
    }

    #[test]
    fn an_arc_bends_toward_its_center() {
        let points = [[5.0, 0.0], [-5.0, 0.0], [0.0, 0.0], [15.0, 0.0]];
        assert_eq!(sides(&points, &[(0, 1, Some(2))]), BENDS_LEFT);
        // The other half of the circle.
        assert_eq!(sides(&points, &[(1, 0, Some(2))]), BENDS_LEFT);
        assert_eq!(sides(&points, &[(3, 0, None), (0, 1, Some(2))]), BENDS_LEFT);
        // From a short line on, against the arc's own sense.
        assert_eq!(
            sides(
                &[[-5.0, -1.0], [-5.0, 0.0], [5.0, 0.0], [0.0, 0.0]],
                &[(0, 1, None), (2, 1, Some(3))]
            ),
            BENDS_RIGHT
        );
    }

    /// The sides of a wall along two equal lines, `leg` long, of which the second ends `rise`
    /// above the first. The bend is rise / (8 leg).
    fn nearly_straight(leg: f64, rise: f64) -> [Result<&'static str, String>; 2] {
        sides(
            &[[0.0, 0.0], [leg, 0.0], [2.0 * leg, rise]],
            &[(0, 1, None), (1, 2, None)],
        )
    }

    #[test]
    fn a_nearly_straight_chain_is_refused_only_where_solidcraft_could_turn_its_side() {
        // Every bend to the left, and to the right as far as SolidCraft takes it as straight:
        // 1e-9, here a rise of 8e-8 mm.
        for rise in [1e-4, 1e-6, 1e-8, 0.0, -1e-8, -7.9e-8] {
            assert_eq!(nearly_straight(10.0, rise), BENDS_LEFT, "{rise}");
        }
        // From there on to 2e-6, a rise of 1.6e-4 mm, SolidCraft's solver could straighten it.
        for rise in [-8.1e-8, -1e-6, -1.59e-4] {
            for side in nearly_straight(10.0, rise) {
                assert!(side.unwrap_err().contains("as straight"), "{rise}");
            }
        }
        for rise in [-1.61e-4, -1e-2] {
            assert_eq!(nearly_straight(10.0, rise), BENDS_RIGHT, "{rise}");
        }
        // The same move bends a chain shorter than 1 mm more: one of 0.2 mm up to 1e-5.
        for side in nearly_straight(0.1, -7.9e-6) {
            assert!(side.unwrap_err().contains("as straight"));
        }
        assert_eq!(nearly_straight(0.1, -8.1e-6), BENDS_RIGHT);
    }

    #[test]
    fn a_side_along_more_than_one_chain_is_refused() {
        let points = [[0.0, 0.0], [10.0, 0.0], [20.0, 9.0], [30.0, 0.0]];
        let apart: &[Drawn] = &[(0, 1, None), (2, 3, None)];
        let star: &[Drawn] = &[(0, 1, None), (1, 2, None), (1, 3, None)];
        for drawn in [apart, star] {
            for side in sides(&points, drawn) {
                assert!(side.unwrap_err().contains("not one open chain"));
            }
        }
    }

    #[test]
    fn a_closed_loop_keeps_its_stated_side() {
        // Clockwise.
        let points = [[0.0, 0.0], [0.0, 10.0], [10.0, 10.0]];
        let loop_ = [(0, 1, None), (1, 2, None), (2, 0, None)];
        assert_eq!(sides(&points, &loop_), BENDS_LEFT);
    }
}
