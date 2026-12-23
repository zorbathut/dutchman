//! The first face a straight sweep meets, for every point of the swept region.
//!
//! The sweep starts on a plane and runs square to it. Seen along the sweep, each face of the
//! body covers an area bounded by lines and circular arcs. All those boundaries, together with
//! the region's own, divide the plane into cells, and inside one cell the same faces lie ahead
//! in the same order. So one look at each cell decides it for all of its points: this is a
//! division of the whole region, not a set of samples.
//!
//! The cells come from upright strips. A strip runs between two neighboring positions at which
//! a boundary starts, ends, turns back, or crosses another one, so within it the boundaries
//! only lie above each other.

use super::sketch::P2;

/// How far apart two positions may be and still be the same, in millimeters.
const NEAR: f64 = crate::tolerances::FACE_POSITION_MM;
/// Strip limits closer together than this are one limit, in millimeters.
const SAME: f64 = 1e-9;
const MAX_PIECES: usize = 1024;
const MAX_CUTS: usize = 8192;
const PI: f64 = std::f64::consts::PI;
const TAU: f64 = std::f64::consts::TAU;

/// One boundary curve, in the coordinates of the start plane.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Curve {
    Line {
        start: P2,
        end: P2,
    },
    /// From the angle `from`, turning by `turn` radians; a whole circle turns by 2π.
    Arc {
        center: P2,
        radius: f64,
        from: f64,
        turn: f64,
    },
}

/// How far along the sweep a face lies. A face that is not parallel to the start plane gives
/// its nearest distance.
#[derive(Clone, Copy, Debug)]
pub(super) enum Depth {
    Flat(f64),
    Slanted(f64),
    Curved(f64),
}

/// A face ahead of the start plane, as the sweep sees it.
#[derive(Clone, Debug)]
pub(super) struct Sheet {
    pub(super) rings: Vec<Vec<Curve>>,
    pub(super) depth: Depth,
}

/// The swept region: inside the closed loops, or everything outside them. A loop inside
/// another one is a hole in it.
pub(super) enum Region {
    /// Added material: every point must meet the end.
    Inside(Vec<Curve>),
    /// Removed material inside the loops: a point with no face ahead takes nothing away.
    Cut(Vec<Curve>),
    /// Removed material outside the loops, on the same terms.
    Outside(Vec<Curve>),
}

/// Why no single plane ends the sweep.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Stop {
    /// Flat faces at different distances come first in different parts.
    Several,
    Slanted,
    Curved,
    /// A face ahead has a hole in the region, with nothing behind it.
    Hole,
    /// Part of a region bounded by its own loops meets no face.
    Open,
    /// The region meets no face at all.
    Nothing,
    /// Too many boundaries, or one without finite coordinates.
    Unread,
}

/// The sides of the rectangle around `low` and `high`.
pub(super) fn rectangle([a, b]: P2, [c, d]: P2) -> Vec<Curve> {
    [
        ([a, b], [c, b]),
        ([c, b], [c, d]),
        ([c, d], [a, d]),
        ([a, d], [a, b]),
    ]
    .map(|(start, end)| Curve::Line { start, end })
    .to_vec()
}

/// A part of a boundary curve that has one height at each position.
struct Piece {
    ring: usize,
    low: f64,
    high: f64,
    shape: Shape,
}

#[derive(Clone, Copy)]
enum Shape {
    Line {
        start: P2,
        end: P2,
    },
    Arc {
        center: P2,
        radius: f64,
        upper: bool,
    },
}

impl Piece {
    /// The height at the position `u`, and how steep the curve is there.
    fn at(&self, u: f64) -> (f64, f64) {
        match self.shape {
            Shape::Line { start, end } => {
                let run = end[0] - start[0];
                let t = ((u - start[0]) / run).clamp(0.0, 1.0);
                let rise = end[1] - start[1];
                (start[1] + t * rise, (rise / run).abs())
            }
            Shape::Arc {
                center,
                radius,
                upper,
            } => {
                let d = (u - center[0]).clamp(-radius, radius);
                let h = (radius * radius - d * d).max(0.0).sqrt();
                let steep = if h > 0.0 {
                    (d / h).abs()
                } else {
                    f64::INFINITY
                };
                (center[1] + if upper { h } else { -h }, steep)
            }
        }
    }
}

fn split(curve: &Curve, ring: usize, out: &mut Vec<Piece>) -> Option<()> {
    match *curve {
        Curve::Line { start, end } => {
            if !start.iter().chain(&end).all(|v| v.is_finite()) {
                return None;
            }
            let (start, end) = if start[0] <= end[0] {
                (start, end)
            } else {
                (end, start)
            };
            // An upright line only separates two strips.
            if end[0] - start[0] > SAME {
                out.push(Piece {
                    ring,
                    low: start[0],
                    high: end[0],
                    shape: Shape::Line { start, end },
                });
            }
        }
        Curve::Arc {
            center,
            radius,
            from,
            turn,
        } => {
            if ![center[0], center[1], radius, from, turn]
                .iter()
                .all(|v| v.is_finite())
                || radius <= 0.0
                || turn.abs() > TAU + SAME
            {
                return None;
            }
            let (from, turn) = if turn < 0.0 {
                (from + turn, -turn)
            } else {
                (from, turn)
            };
            let to = from + turn;
            // The curve turns back at the angles 0 and π.
            let mut angles = vec![from];
            let first = (from / PI).floor() + 1.0;
            angles.extend(
                (0..3)
                    .map(|k| (first + f64::from(k)) * PI)
                    .filter(|angle| *angle > from && *angle < to),
            );
            angles.push(to);
            for (&a, &b) in angles.iter().zip(angles.iter().skip(1)) {
                let (p, q) = (center[0] + radius * a.cos(), center[0] + radius * b.cos());
                if (p - q).abs() > SAME {
                    out.push(Piece {
                        ring,
                        low: p.min(q),
                        high: p.max(q),
                        shape: Shape::Arc {
                            center,
                            radius,
                            upper: ((a + b) / 2.0).sin() > 0.0,
                        },
                    });
                }
            }
        }
    }
    Some(())
}

/// The positions at which two pieces may cross. A position too many only divides a strip again.
fn crossings(a: &Piece, b: &Piece, out: &mut Vec<f64>) {
    let (low, high) = (a.low.max(b.low), a.high.min(b.high));
    if high - low <= SAME {
        return;
    }
    let mut take = |u: f64| {
        if u > low && u < high {
            out.push(u);
        }
    };
    match (a.shape, b.shape) {
        (Shape::Line { .. }, Shape::Line { .. }) => {
            let before = a.at(low).0 - b.at(low).0;
            let after = a.at(high).0 - b.at(high).0;
            if before * after < 0.0 {
                take(low + (high - low) * before / (before - after));
            }
        }
        (Shape::Line { start, end }, Shape::Arc { center, radius, .. })
        | (Shape::Arc { center, radius, .. }, Shape::Line { start, end }) => {
            let along = [end[0] - start[0], end[1] - start[1]];
            let from = [start[0] - center[0], start[1] - center[1]];
            let square = along[0] * along[0] + along[1] * along[1];
            let half = from[0] * along[0] + from[1] * along[1];
            let rest = from[0] * from[0] + from[1] * from[1] - radius * radius;
            let root = half * half - square * rest;
            if root > 0.0 {
                for t in [-root.sqrt(), root.sqrt()].map(|root| (root - half) / square) {
                    take(start[0] + t * along[0]);
                }
            }
        }
        (
            Shape::Arc { center, radius, .. },
            Shape::Arc {
                center: other,
                radius: second,
                ..
            },
        ) => {
            let between = [other[0] - center[0], other[1] - center[1]];
            let apart = between[0].hypot(between[1]);
            if apart <= SAME {
                return;
            }
            let [e, f] = between.map(|v| v / apart);
            let along = (radius * radius - second * second + apart * apart) / (2.0 * apart);
            let root = radius * radius - along * along;
            if root > 0.0 {
                for h in [-root.sqrt(), root.sqrt()] {
                    take(center[0] + along * e - h * f);
                }
            }
        }
    }
}

/// How wide the gap between two neighboring pieces is, measured across it.
fn gap(below: &Piece, above: &Piece, stations: [f64; 3]) -> f64 {
    stations
        .map(|u| {
            let ((low, a), (high, b)) = (below.at(u), above.at(u));
            (high - low).max(0.0) / a.min(b).hypot(1.0)
        })
        .into_iter()
        .fold(0.0, f64::max)
}

/// What comes first in one cell of the region.
#[derive(Clone, Copy)]
enum First {
    Plane(f64),
    Refused(Stop),
}

fn first_of(sheets: &[Sheet], inside: &[usize], cut: bool) -> Option<First> {
    let mut flat = f64::INFINITY;
    let mut bent: Option<(f64, Stop)> = None;
    let mut hole = false;
    for (sheet, &rings) in sheets.iter().zip(inside) {
        if rings.is_multiple_of(2) {
            hole |= rings > 0;
            continue;
        }
        let (low, stop) = match sheet.depth {
            Depth::Flat(at) => {
                flat = flat.min(at);
                continue;
            }
            Depth::Slanted(low) => (low, Stop::Slanted),
            Depth::Curved(low) => (low, Stop::Curved),
        };
        if bent.is_none_or(|(least, _)| low < least) {
            bent = Some((low, stop));
        }
    }
    match bent {
        Some((low, stop)) if low < flat - NEAR => Some(First::Refused(stop)),
        _ if flat.is_finite() => Some(First::Plane(flat)),
        _ if !cut => Some(First::Refused(Stop::Open)),
        _ if hole => Some(First::Refused(Stop::Hole)),
        // Nothing of the body lies ahead here, so the sweep takes nothing away.
        _ => None,
    }
}

/// The distance to the one plane that every point of `region` with material ahead meets first.
/// `sheets` must hold every face ahead of the start plane that is not parallel to the sweep.
pub(super) fn first_plane(region: &Region, sheets: &[Sheet]) -> Result<f64, Stop> {
    let (loops, outside, cut) = match region {
        Region::Inside(loops) => (loops, false, false),
        Region::Cut(loops) => (loops, false, true),
        Region::Outside(loops) => (loops, true, true),
    };
    // Ring 0 is the region's boundary, taken as one even-odd set of loops.
    let mut pieces = Vec::new();
    let mut owners = vec![None];
    for curve in loops {
        split(curve, 0, &mut pieces).ok_or(Stop::Unread)?;
    }
    for (index, sheet) in sheets.iter().enumerate() {
        for ring in &sheet.rings {
            for curve in ring {
                split(curve, owners.len(), &mut pieces).ok_or(Stop::Unread)?;
            }
            owners.push(Some(index));
            if pieces.len() > MAX_PIECES {
                return Err(Stop::Unread);
            }
        }
    }
    let mut cuts: Vec<f64> = pieces.iter().flat_map(|p| [p.low, p.high]).collect();
    for (i, a) in pieces.iter().enumerate() {
        for b in pieces.iter().skip(i + 1) {
            crossings(a, b, &mut cuts);
        }
        if cuts.len() > MAX_CUTS {
            return Err(Stop::Unread);
        }
    }
    cuts.sort_by(f64::total_cmp);
    cuts.dedup_by(|next, kept| *next - *kept <= SAME);

    // Each decided cell: its strip, the strip's width, what comes first, and its area.
    let mut cells: Vec<(usize, f64, First, f64)> = Vec::new();
    for (strip, (&left, &right)) in cuts.iter().zip(cuts.iter().skip(1)).enumerate() {
        let middle = (left + right) / 2.0;
        let mut across: Vec<(f64, &Piece)> = pieces
            .iter()
            .filter(|piece| piece.low <= middle && middle <= piece.high)
            .map(|piece| (piece.at(middle).0, piece))
            .collect();
        across.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut within = vec![false; owners.len()];
        let mut inside = vec![0usize; sheets.len()];
        for (&(low, below), &(high, above)) in across.iter().zip(across.iter().skip(1)) {
            let now = within.get_mut(below.ring).ok_or(Stop::Unread)?;
            *now = !*now;
            let entered = *now;
            if let Some(count) = owners
                .get(below.ring)
                .copied()
                .flatten()
                .and_then(|owner| inside.get_mut(owner))
            {
                *count = if entered {
                    count.saturating_add(1)
                } else {
                    count.saturating_sub(1)
                };
            }
            let in_loops = within.first() == Some(&true);
            if in_loops == outside || gap(below, above, [left, middle, right]) <= NEAR {
                continue;
            }
            if let Some(first) = first_of(sheets, &inside, cut) {
                cells.push((strip, right - left, first, (right - left) * (high - low)));
            }
        }
    }
    let largest = |wanted: &dyn Fn(&First) -> bool| {
        cells
            .iter()
            .filter(|(_, _, first, _)| wanted(first))
            .max_by(|a, b| a.3.total_cmp(&b.3))
            .map(|(_, _, first, _)| *first)
    };
    let end = match largest(&|first: &First| matches!(first, First::Plane(_))) {
        Some(First::Plane(end)) => end,
        _ => {
            return Err(match largest(&|_: &First| true) {
                Some(First::Refused(stop)) => stop,
                _ => Stop::Nothing,
            })
        }
    };
    let differs = |first: &First| !matches!(first, First::Plane(at) if (at - end).abs() <= NEAR);
    // Two boundaries that should coincide can be a rounding error apart and leave a sliver
    // between them. Neighboring strips add up, so a real area is never taken for one.
    let mut wide = 0.0;
    let mut previous: Option<usize> = None;
    for (strip, width, _, _) in cells.iter().filter(|cell| differs(&cell.2)) {
        if previous == Some(*strip) {
            continue;
        }
        let joined = previous.is_some_and(|last| last.saturating_add(1) == *strip);
        wide = if joined { wide + width } else { *width };
        previous = Some(*strip);
        if wide > NEAR {
            return Err(match largest(&differs) {
                Some(First::Refused(stop)) => stop,
                _ => Stop::Several,
            });
        }
    }
    Ok(end)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sheet(depth: Depth, rings: Vec<Vec<Curve>>) -> Sheet {
        Sheet { rings, depth }
    }

    fn circle(center: P2, radius: f64) -> Vec<Curve> {
        vec![Curve::Arc {
            center,
            radius,
            from: 0.4,
            turn: TAU,
        }]
    }

    /// An L-shaped end, so no convex rule could accept it.
    fn corner(depth: f64) -> Sheet {
        let points = [
            [0.0, 0.0],
            [12.0, 0.0],
            [12.0, 5.0],
            [4.0, 5.0],
            [4.0, 9.0],
            [0.0, 9.0],
        ];
        let ring = points
            .iter()
            .zip(points.iter().cycle().skip(1))
            .map(|(&start, &end)| Curve::Line { start, end })
            .collect();
        sheet(Depth::Flat(depth), vec![ring])
    }

    #[test]
    fn one_plane_ends_both_regions() {
        let sheets = [corner(3.0)];
        let kept = rectangle([1.0, 1.0], [3.0, 8.0]);
        assert_eq!(
            first_plane(&Region::Outside(kept.clone()), &sheets),
            Ok(3.0)
        );
        assert_eq!(first_plane(&Region::Inside(kept), &sheets), Ok(3.0));
        // An L-shaped end leaves part of a rectangle open. Outside, nothing is there to cut.
        let past = rectangle([1.0, 1.0], [8.0, 8.0]);
        assert_eq!(
            first_plane(&Region::Inside(past.clone()), &sheets),
            Err(Stop::Open)
        );
        assert_eq!(first_plane(&Region::Outside(past), &sheets), Ok(3.0));
    }

    #[test]
    fn a_loop_on_the_outline_and_round_corners_leave_no_sliver() {
        // A quarter-round corner drawn once by the body and once, a rounding error off, by
        // the sketch.
        let rounded = |r: f64, shift: f64| {
            vec![
                Curve::Line {
                    start: [0.0, 0.0],
                    end: [8.0 - r, shift],
                },
                Curve::Arc {
                    center: [8.0 - r, r],
                    radius: r + shift,
                    from: -PI / 2.0,
                    turn: PI / 2.0,
                },
                Curve::Line {
                    start: [8.0 + shift, r],
                    end: [8.0, 6.0],
                },
                Curve::Line {
                    start: [8.0, 6.0],
                    end: [0.0, 6.0],
                },
                Curve::Line {
                    start: [0.0, 6.0],
                    end: [0.0, 0.0],
                },
            ]
        };
        let sheets = [sheet(Depth::Flat(2.0), vec![rounded(2.0, 0.0)])];
        assert_eq!(
            first_plane(&Region::Outside(rounded(2.0, 1e-7)), &sheets),
            Err(Stop::Nothing)
        );
        assert_eq!(
            first_plane(&Region::Inside(rounded(2.0, 1e-7)), &sheets),
            Ok(2.0)
        );
        // A larger corner radius takes real material off, a smaller one runs past the end.
        assert_eq!(
            first_plane(&Region::Outside(rounded(3.0, 0.0)), &sheets),
            Ok(2.0)
        );
        assert_eq!(
            first_plane(&Region::Inside(rounded(1.0, 0.0)), &sheets),
            Err(Stop::Open)
        );
    }

    #[test]
    fn another_depth_stops_the_region_it_reaches() {
        let kept = rectangle([5.0, 1.0], [7.0, 4.0]);
        let step = |low, high| sheet(Depth::Flat(1.0), vec![rectangle(low, high)]);
        // Within the kept loop, the nearer face is never met.
        let hidden = [corner(3.0), step([5.5, 2.0], [6.5, 3.0])];
        assert_eq!(
            first_plane(&Region::Outside(kept.clone()), &hidden),
            Ok(3.0)
        );
        assert_eq!(
            first_plane(&Region::Inside(kept.clone()), &hidden),
            Err(Stop::Several)
        );
        let reached = [corner(3.0), step([6.5, 2.0], [7.5, 3.0])];
        assert_eq!(
            first_plane(&Region::Outside(kept.clone()), &reached),
            Err(Stop::Several)
        );
        // Behind the end it does not matter. Past the end's outline it does.
        let deeper = |low, high| sheet(Depth::Flat(6.0), vec![rectangle(low, high)]);
        let behind = [corner(3.0), deeper([8.0, 1.0], [11.0, 4.0])];
        assert_eq!(
            first_plane(&Region::Outside(kept.clone()), &behind),
            Ok(3.0)
        );
        let beside = [corner(3.0), deeper([8.0, 1.0], [15.0, 4.0])];
        assert_eq!(
            first_plane(&Region::Outside(kept), &beside),
            Err(Stop::Several)
        );
    }

    #[test]
    fn separate_ends_at_one_depth_are_one_plane() {
        let ends = [
            corner(3.0),
            sheet(Depth::Flat(3.0), vec![rectangle([20.0, 0.0], [23.0, 7.0])]),
        ];
        let mut kept = rectangle([1.0, 1.0], [3.0, 8.0]);
        kept.extend(circle([21.0, 3.0], 0.5));
        assert_eq!(first_plane(&Region::Outside(kept), &ends), Ok(3.0));
    }

    #[test]
    fn a_hole_in_the_end_counts_only_in_the_region() {
        let pierced = |center| {
            let mut face = corner(3.0);
            face.rings.push(circle(center, 0.5));
            [face]
        };
        let kept = rectangle([5.0, 1.0], [7.0, 4.0]);
        assert_eq!(
            first_plane(&Region::Outside(kept.clone()), &pierced([6.0, 2.0])),
            Ok(3.0)
        );
        // Outside the loop, and across it.
        for center in [[10.0, 2.0], [7.0, 2.0]] {
            assert_eq!(
                first_plane(&Region::Outside(kept.clone()), &pierced(center)),
                Err(Stop::Hole)
            );
        }
        assert_eq!(
            first_plane(&Region::Inside(kept), &pierced([6.0, 2.0])),
            Err(Stop::Open)
        );
    }

    #[test]
    fn slanted_and_curved_faces_stop_only_when_they_come_first() {
        let kept = rectangle([5.0, 1.0], [7.0, 4.0]);
        let patch = vec![rectangle([9.0, 1.0], [10.0, 2.0])];
        for (nearer, further, stop) in [
            (Depth::Slanted(2.0), Depth::Slanted(3.0), Stop::Slanted),
            (Depth::Curved(2.0), Depth::Curved(3.0), Stop::Curved),
        ] {
            let sheets = [corner(3.0), sheet(nearer, patch.clone())];
            assert_eq!(
                first_plane(&Region::Outside(kept.clone()), &sheets),
                Err(stop)
            );
            let sheets = [corner(3.0), sheet(further, patch.clone())];
            assert_eq!(
                first_plane(&Region::Outside(kept.clone()), &sheets),
                Ok(3.0)
            );
        }
    }

    #[test]
    fn a_thin_strip_is_not_lost_between_many_limits() {
        // A slot 0.004 mm wide, cut into many far narrower strips by the ends of other lines.
        let mut slot = rectangle([9.0, 1.0], [9.004, 2.0]);
        for k in 0..400 {
            let u = 9.0 + f64::from(k) * 1e-5;
            slot.extend(rectangle([u, 3.0], [u + 1e-5, 3.5]));
        }
        let sheets = [corner(3.0), sheet(Depth::Flat(1.0), vec![slot])];
        assert!(first_plane(&Region::Outside(rectangle([5.0, 1.0], [7.0, 4.0])), &sheets).is_err());
    }

    #[test]
    fn unreadable_boundaries_are_refused() {
        let kept = rectangle([5.0, 1.0], [f64::NAN, 4.0]);
        assert_eq!(
            first_plane(&Region::Outside(kept), &[corner(3.0)]),
            Err(Stop::Unread)
        );
        let kept = Region::Outside(rectangle([5.0, 1.0], [7.0, 4.0]));
        assert_eq!(first_plane(&kept, &[]), Err(Stop::Nothing));
    }
}
