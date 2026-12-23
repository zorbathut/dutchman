//! Conservative analytic reconstruction of design fragment references.
use super::{scalar, text};
use serde_json::{json, Value};
use std::{borrow::Cow, collections::BTreeMap, f64::consts::TAU};
#[path = "sketch_cells.rs"]
pub(in crate::design_history) mod cells;
#[path = "outlined.rs"]
mod outlined;
#[path = "separate_loops.rs"]
mod separate;
#[path = "spline_cuts.rs"]
mod spline_cuts;
pub(super) use outlined::follow;
pub(super) use separate::chains;
use spline_cuts::{meet, Path, BUDGET};
const EPS: f64 = 1e-7;
/// Curves whose carriers overlap by no more than this touch in one point. The root of a
/// rounding error is far longer than `EPS`, and would split the touch point into two cuts.
const TOUCH: f64 = 1e-10;
type P = (f64, f64);
fn sub(a: P, b: P) -> P {
    (a.0 - b.0, a.1 - b.1)
}
fn dot(a: P, b: P) -> f64 {
    a.0 * b.0 + a.1 * b.1
}
fn cross(a: P, b: P) -> f64 {
    a.0 * b.1 - a.1 * b.0
}
/// Whether two sketch points are one point, within the tolerance every boundary proof uses.
fn near(a: P, b: P) -> bool {
    let d = sub(a, b);
    dot(d, d) <= EPS * EPS
}
/// The corners of a sketch outline. Points that are `near` share one number.
#[derive(Default)]
pub(super) struct Corners {
    points: Vec<[f64; 2]>,
    cells: BTreeMap<[i64; 2], Vec<usize>>,
}
impl Corners {
    /// Twice the tolerance, so that rounding never puts two near points more than one cell apart.
    const CELL: f64 = 2.0 * EPS;

    /// The number of the first known corner near `point`, or a new number.
    pub(super) fn number(&mut self, point: [f64; 2]) -> usize {
        let [u, v] = point;
        let [column, row] = point.map(|value| (value / Self::CELL).floor() as i64);
        let known = (-1..=1)
            .flat_map(|c| (-1..=1).map(move |r| [column.saturating_add(c), row.saturating_add(r)]))
            .filter_map(|cell| self.cells.get(&cell))
            .flatten()
            .copied()
            .filter(|&index| {
                self.points
                    .get(index)
                    .is_some_and(|&[a, b]| near((a, b), (u, v)))
            })
            .min();
        known.unwrap_or_else(|| {
            let index = self.points.len();
            self.points.push(point);
            self.cells.entry([column, row]).or_default().push(index);
            index
        })
    }
    pub(super) fn points(&self) -> &[[f64; 2]] {
        &self.points
    }
}
fn point(v: &Value) -> Result<P, String> {
    Ok((scalar(v, "u")?, scalar(v, "v")?))
}
#[derive(Clone, Copy, PartialEq)]
struct Ellipse {
    center: P,
    axis: P,
    radii: P,
    start: f64,
    end: f64,
    closed: bool,
}
impl Ellipse {
    fn local(self, p: P) -> P {
        let d = sub(p, self.center);
        (
            dot(d, self.axis) / self.radii.0,
            cross(self.axis, d) / self.radii.1,
        )
    }
    fn world(self, p: P) -> P {
        let (x, y) = (p.0 * self.radii.0, p.1 * self.radii.1);
        (
            self.center.0 + self.axis.0 * x - self.axis.1 * y,
            self.center.1 + self.axis.1 * x + self.axis.0 * y,
        )
    }
}
#[derive(Clone, Copy, PartialEq)]
enum Curve<'a> {
    Line(P, P),
    Round(P, f64, f64, f64, bool),
    Oval(Ellipse),
    /// A spline and the used part of its parameters.
    Spline(&'a Path, f64, f64),
}
/// The splines of a sketch by their curve, each read once for all its uses.
type Paths = BTreeMap<String, Result<Path, String>>;
fn paths(geometries: &BTreeMap<String, Value>) -> Paths {
    geometries
        .iter()
        .take(4096)
        .filter(|(_, g)| text(g, "kind") == Some("nurbs"))
        .map(|(id, g)| {
            (
                id.clone(),
                Path::spline(g.get("curve").unwrap_or(&Value::Null)),
            )
        })
        .collect()
}
impl<'a> Curve<'a> {
    /// [`Curve::read`], with the splines of the sketch.
    fn among(id: &str, v: &Value, paths: &'a Paths) -> Result<Self, String> {
        match paths.get(id) {
            Some(Ok(path)) => {
                let (a, b) = path.bounds();
                Ok(Self::Spline(path, a, b))
            }
            Some(Err(reason)) => Err(reason.clone()),
            None => Self::read(v),
        }
    }
    fn read(v: &Value) -> Result<Self, String> {
        let p = |k| point(v.get(k).unwrap_or(&Value::Null));
        match text(v, "kind") {
            Some("line") => Ok(Self::Line(p("start")?, p("end")?)),
            Some("circle" | "arc") => {
                let closed = text(v, "kind") == Some("circle");
                let a = if closed {
                    0.
                } else {
                    scalar(v, "start_angle")?
                };
                let b = if closed {
                    TAU
                } else {
                    a + (scalar(v, "end_angle")? - a).rem_euclid(TAU)
                };
                let r = scalar(v, "radius")?;
                if r <= EPS {
                    return Err("fragment circle radius is too small".into());
                }
                Ok(Self::Round(p("center")?, r, a, b, closed))
            }
            Some("ellipse") => {
                let angle = scalar(v, "major_angle")?;
                let radii = (scalar(v, "major_radius")?, scalar(v, "minor_radius")?);
                if radii.0 <= EPS || radii.1 <= EPS || radii.1 > radii.0 {
                    return Err("fragment ellipse radii are not supported yet".into());
                }
                let (start, end, closed) = match v.get("bounds") {
                    None => (0., TAU, true),
                    Some(bounds) => {
                        let [start, end] = bounds
                            .as_array()
                            .map(Vec::as_slice)
                            .ok_or("fragment ellipse bounds are missing")?
                        else {
                            return Err("fragment ellipse bounds are missing".into());
                        };
                        let start = start.as_f64().ok_or("fragment ellipse start is missing")?;
                        let end = end.as_f64().ok_or("fragment ellipse end is missing")?;
                        if end <= start || end - start > TAU {
                            return Err("fragment ellipse interval is not supported yet".into());
                        }
                        (start, end, false)
                    }
                };
                Ok(Self::Oval(Ellipse {
                    center: p("center")?,
                    axis: (angle.cos(), angle.sin()),
                    radii,
                    start,
                    end,
                    closed,
                }))
            }
            other => Err(format!(
                "fragment intersections with {} are not supported yet",
                other.unwrap_or("unstated curves")
            )),
        }
    }
    // Only equivalent bounded carriers can share fragment numbering.
    fn same_carrier(self, other: Self) -> bool {
        match (self, other) {
            (Self::Line(a, b), Self::Line(c, d)) => {
                !near(a, b) && ((near(a, c) && near(b, d)) || (near(a, d) && near(b, c)))
            }
            // CADIR angles need not share a parameter origin. A full-turn
            // offset describes the same bounded arc, including its direction.
            // Require exact periodic equality here; nearby arcs are not duplicates.
            (Self::Round(c, r, a, b, closed), Self::Round(d, s, x, y, other_closed)) => {
                c == d
                    && r == s
                    && closed == other_closed
                    && (a - x).rem_euclid(TAU) == 0.
                    && (b - y).rem_euclid(TAU) == 0.
            }
            _ => self == other,
        }
    }
    // Carrier identity alone is insufficient: the caller also proves the
    // endpoints and the interior of the selected path.
    fn same_line_or_circle(self, other: Self) -> bool {
        match (self, other) {
            (Self::Line(..), Self::Line(..)) => self.shares_stretch(other),
            (Self::Round(c, r, ..), Self::Round(d, s, ..)) => one_circle(c, r, d, s),
            _ => false,
        }
    }
    // Whether parameters on this carrier run the opposite way from `other`'s.
    // Circles always run counterclockwise.
    fn runs_against(self, other: Self) -> bool {
        matches!((self, other), (Self::Line(p, q), Self::Line(r, s)) if dot(sub(q, p), sub(s, r)) < 0.)
    }
    // Whether two lines on one line, or two arcs on one circle, run together
    // over some length. Meeting end to end is not sharing.
    fn shares_stretch(self, other: Self) -> bool {
        match (self, other) {
            (Self::Line(p, q), Self::Line(r, s)) => {
                let d = sub(q, p);
                let length = dot(d, d);
                if length <= EPS * EPS || cross(d, sub(s, r)).abs() >= EPS {
                    return false;
                }
                let off = EPS * length.sqrt().min(1.);
                if [r, s].iter().any(|x| cross(sub(*x, p), d).abs() >= off) {
                    return false;
                }
                let along = |x| dot(sub(x, p), d) / length;
                let (from, to) = (along(r), along(s));
                (from.max(to).min(1.) - from.min(to).max(0.)) * length.sqrt() > EPS
            }
            (Self::Round(c, r, a, b, closed), Self::Round(d, s, x, y, other_closed)) => {
                if !one_circle(c, r, d, s) {
                    return false;
                }
                if closed || other_closed {
                    return true;
                }
                // The other arc may run past a full turn and meet this one again.
                let (width, offset) = (b - a, (x - a).rem_euclid(TAU));
                let end = offset + (y - x);
                let shared = (end.min(width) - offset).max(0.) + (end - TAU).min(width).max(0.);
                shared * r > EPS
            }
            _ => false,
        }
    }
    // Curves on one carrier have no crossing: the ends of the other one cut this
    // one, and a full circle has none. `None` leaves the pair to `intersections`.
    fn cut_ends(self, other: Self) -> Option<Vec<P>> {
        let one_carrier = match (self, other) {
            (Self::Line(..), Self::Line(..)) => self.shares_stretch(other),
            (Self::Round(c, r, ..), Self::Round(d, s, ..)) => one_circle(c, r, d, s),
            _ => false,
        };
        one_carrier.then(|| {
            if other.closed() {
                return vec![];
            }
            let (a, b) = other.bounds();
            vec![other.at(a), other.at(b)]
        })
    }
    // The part of this curve between two parameters.
    fn span(self, a: f64, b: f64) -> Self {
        match self {
            Self::Line(..) => Self::Line(self.at(a), self.at(b)),
            Self::Round(c, r, ..) => Self::Round(c, r, a, b, false),
            Self::Oval(e) => Self::Oval(Ellipse {
                start: a,
                end: b,
                closed: false,
                ..e
            }),
            Self::Spline(path, ..) => Self::Spline(path, a, b),
        }
    }
    /// This curve as Bézier spans, to intersect it with a spline.
    fn path(self) -> Result<Cow<'a, Path>, String> {
        match self {
            Self::Spline(path, ..) => return Ok(Cow::Borrowed(path)),
            Self::Line(a, b) => Path::line(a, b),
            Self::Round(c, r, a, b, closed) => Path::conic(c, (r, 0.), (0., r), a, b, closed),
            Self::Oval(e) => {
                let ((x, y), (major, minor)) = (e.axis, e.radii);
                let (x, y) = ((x * major, y * major), (-y * minor, x * minor));
                Path::conic(e.center, x, y, e.start, e.end, e.closed)
            }
        }
        .map(Cow::Owned)
        .ok_or_else(|| "a curve that meets a spline exceeds the supported size".into())
    }
    /// How far the parameter of a closed curve runs in one turn.
    fn period(self) -> f64 {
        match self {
            Self::Spline(path, ..) => {
                let (a, b) = path.bounds();
                b - a
            }
            _ => TAU,
        }
    }
    /// Whether a parameter of an open curve lies between its ends, not at one of them.
    fn inside(self, t: f64) -> bool {
        let (a, b) = self.bounds();
        match self {
            // The parameters of a spline have no scale of their own.
            Self::Spline(..) => {
                t > a && t < b && !near(self.at(t), self.at(a)) && !near(self.at(t), self.at(b))
            }
            _ => t > a + EPS && t < b - EPS,
        }
    }
    fn coincident_refusal(self) -> &'static str {
        match self {
            Self::Round(..) => "coincident fragment circles are not supported yet",
            _ => "coincident fragment carriers are not supported yet",
        }
    }
    fn bounds(self) -> (f64, f64) {
        match self {
            Self::Line(..) => (0., 1.),
            Self::Round(_, _, a, b, _) => (a, b),
            Self::Oval(e) => (e.start, e.end),
            Self::Spline(_, a, b) => (a, b),
        }
    }
    fn closed(self) -> bool {
        match self {
            Self::Line(..) => false,
            Self::Round(_, _, _, _, closed) => closed,
            Self::Oval(e) => e.closed,
            Self::Spline(path, a, b) => path.closed() && path.bounds() == (a, b),
        }
    }
    fn at(self, t: f64) -> P {
        match self {
            Self::Line(a, b) => (a.0 + t * (b.0 - a.0), a.1 + t * (b.1 - a.1)),
            Self::Round(c, r, ..) => (c.0 + r * t.cos(), c.1 + r * t.sin()),
            Self::Oval(e) => e.world((t.cos(), t.sin())),
            Self::Spline(path, ..) => path.at(t),
        }
    }
    fn parameter(self, p: P) -> Option<f64> {
        let (a, b) = self.bounds();
        let t = match self {
            Self::Line(x, y) => {
                let d = sub(y, x);
                if dot(d, d) <= EPS * EPS {
                    return None;
                }
                dot(sub(p, x), d) / dot(d, d)
            }
            Self::Round(c, _, start, ..) => start + (p.1 - c.1).atan2(p.0 - c.0).sub_angle(start),
            Self::Oval(e) => {
                let p = e.local(p);
                e.start + p.1.atan2(p.0).sub_angle(e.start)
            }
            Self::Spline(path, ..) => {
                return path.parameter(p).filter(|t| (a..=b).contains(t));
            }
        };
        (t >= a - EPS && t <= b + EPS).then_some(t.clamp(a, b))
    }
}
// Fragment ends are in carrier parameter direction, independent of use direction.
fn stated_span(c: Curve, ends: &Value) -> Result<(f64, f64), String> {
    let pair = ends.as_array().ok_or("fragment ends are not stated")?;
    let [start, end] = pair.as_slice() else {
        return Err("fragment ends must state two points".into());
    };
    let start = point(start)?;
    let end = point(end)?;
    // An angle a rounding error below an open arc's start reads as almost a full turn, so an end
    // that is the carrier's own end is taken from the carrier.
    let (first, last) = c.bounds();
    let parameter = |p, own: f64| {
        if !c.closed() && near(c.at(own), p) {
            return Ok(own);
        }
        c.parameter(p)
            .filter(|t| near(c.at(*t), p))
            .ok_or("fragment ends do not lie on their carrier")
    };
    let a = parameter(start, first)?;
    let mut b = parameter(end, last)?;
    if near(start, end) {
        return Err("coincident fragment ends do not state a unique span yet".into());
    }
    if c.closed() && b < a {
        b += c.period();
    }
    if b <= a {
        return Err("fragment ends oppose their carrier parameter direction".into());
    }
    Ok((a, b))
}

/// How far from the point where a spline meets its curve a stated end may lie, in millimeters.
/// The source finds these points by approximation and can state one of them differently for
/// each of the two curves.
const ROUNDED: f64 = 1e-4;

/// A point where another curve of the sketch cuts a curve, and whether a spline takes part.
type Cut = (P, bool);

/// Every point where the other curves of the sketch cut this one.
fn cut_points(
    id: &str,
    curves: &BTreeMap<String, Curve>,
    budget: &mut usize,
) -> Result<Vec<Cut>, String> {
    let c = *curves.get(id).ok_or("a fragment has no carrier")?;
    let mut cuts = Vec::new();
    for (other, d) in curves {
        if other == id || c.same_carrier(*d) {
            continue;
        }
        if matches!(c, Curve::Spline(..)) || matches!(d, Curve::Spline(..)) {
            let (one, two) = (c.path()?, d.path()?);
            let met = meet(one.as_ref(), two.as_ref(), budget)?;
            cuts.extend(met.into_iter().map(|p| (p, true)));
            continue;
        }
        let points = match c.cut_ends(*d) {
            Some(ends) => ends,
            None => intersections(c, *d)?
                .into_iter()
                .filter(|p| d.parameter(*p).is_some())
                .collect(),
        };
        cuts.extend(points.into_iter().map(|p| (p, false)));
    }
    Ok(cuts)
}

/// A stated end moved to the one point where a spline meets the curve there. Without exactly
/// one such point the end stays as stated.
fn settled(c: Curve, t: f64, cuts: &[Cut]) -> f64 {
    let (first, last) = c.bounds();
    if !c.closed() && (t == first || t == last) {
        return t;
    }
    let at = c.at(t);
    let within = |a: P, b: P, reach: f64| {
        let d = sub(a, b);
        dot(d, d) <= reach * reach
    };
    let close: Vec<&Cut> = cuts
        .iter()
        .filter(|(p, _)| within(*p, at, ROUNDED))
        .collect();
    let Some((point, _)) = close.iter().find(|(_, spline)| *spline) else {
        return t;
    };
    if close.iter().any(|(p, _)| !within(*p, *point, 10. * EPS)) {
        return t;
    }
    match c.parameter(*point) {
        Some(exact) if c.closed() => exact + ((t - exact) / c.period()).round() * c.period(),
        Some(exact) => exact,
        None => t,
    }
}

trait Angle {
    fn sub_angle(self, a: f64) -> f64;
}
impl Angle for f64 {
    fn sub_angle(self, a: f64) -> f64 {
        (self - a).rem_euclid(TAU)
    }
}
fn one_circle(c: P, r: f64, d: P, s: f64) -> bool {
    let delta = sub(d, c);
    dot(delta, delta).sqrt() <= EPS && (r - s).abs() <= EPS
}
// Each ellipse lies inside its major-radius circle and contains its minor-radius
// disk. Strict separation of these disks proves that the boundaries cannot meet.
fn separated(c: P, radii: P, d: P, other: P) -> bool {
    let delta = sub(d, c);
    let distance = delta.0.hypot(delta.1);
    distance.is_finite()
        && (distance > radii.0 + other.0 + EPS
            || distance + other.0 < radii.1 - EPS
            || distance + radii.0 < other.1 - EPS)
}

fn intersections(a: Curve, b: Curve) -> Result<Vec<P>, String> {
    match (a, b) {
        (Curve::Spline(..), _) | (_, Curve::Spline(..)) => {
            meet(a.path()?.as_ref(), b.path()?.as_ref(), &mut { BUDGET })
        }
        (Curve::Line(p, q), Curve::Oval(e)) => {
            let p = e.local(p);
            let q = e.local(q);
            if ![p.0, p.1, q.0, q.1]
                .iter()
                .all(|n| n.is_finite() && n.abs() <= 1e50)
            {
                return Err("fragment ellipse intersection exceeds the supported size".into());
            }
            let points =
                intersections(Curve::Line(p, q), Curve::Round((0., 0.), 1., 0., TAU, true))?;
            let points: Vec<_> = points.into_iter().map(|p| e.world(p)).collect();
            if points.iter().any(|p| !p.0.is_finite() || !p.1.is_finite()) {
                return Err("fragment ellipse intersection exceeds the supported size".into());
            }
            Ok(points)
        }
        (Curve::Oval(_), Curve::Line(..)) => intersections(b, a),
        (Curve::Oval(e), Curve::Oval(f)) if e.axis == f.axis && e.radii == f.radii => {
            let center = e.local(f.center);
            if ![center.0, center.1]
                .iter()
                .all(|n| n.is_finite() && n.abs() <= 1e50)
            {
                return Err("ellipse intersection exceeds the supported size".into());
            }
            let points = intersections(
                Curve::Round((0., 0.), 1., 0., TAU, true),
                Curve::Round(center, 1., 0., TAU, true),
            )
            .map_err(|reason| {
                if reason.contains("coincident") {
                    "coincident ellipse curves are not supported yet".to_owned()
                } else {
                    reason
                }
            })?;
            let points: Vec<_> = points.into_iter().map(|p| e.world(p)).collect();
            if points.iter().any(|p| !p.0.is_finite() || !p.1.is_finite()) {
                return Err("ellipse intersection exceeds the supported size".into());
            }
            Ok(points)
        }
        (Curve::Oval(e), Curve::Oval(f)) if separated(e.center, e.radii, f.center, f.radii) => {
            Ok(vec![])
        }
        (Curve::Oval(e), Curve::Oval(f))
            if e.center == f.center
                && e.axis == f.axis
                && ((e.radii.0 < f.radii.0 - EPS && e.radii.1 < f.radii.1 - EPS)
                    || (f.radii.0 < e.radii.0 - EPS && f.radii.1 < e.radii.1 - EPS)) =>
        {
            Ok(vec![])
        }
        (Curve::Oval(e), Curve::Round(c, r, ..)) | (Curve::Round(c, r, ..), Curve::Oval(e))
            if separated(e.center, e.radii, c, (r, r)) =>
        {
            Ok(vec![])
        }
        (Curve::Oval(_), _) | (_, Curve::Oval(_)) => {
            Err("intersections between these ellipse curves are not supported yet".into())
        }
        (Curve::Line(p, q), Curve::Line(r, s)) => {
            let d = sub(q, p);
            let e = sub(s, r);
            let det = cross(d, e);
            if det.abs() < EPS {
                let length = dot(d, d);
                if cross(sub(r, p), d).abs() < EPS {
                    // Collinear segments that are apart, or meet end to end, cut nothing.
                    let along = |point| dot(sub(point, p), d) / length;
                    let (from, to) = (along(r), along(s));
                    let shared = from.max(to).min(1.) - from.min(to).max(0.);
                    if length <= EPS * EPS || shared * length.sqrt() > EPS {
                        return Err("coincident fragment carriers are not supported yet".into());
                    }
                }
                return Ok(vec![]);
            }
            Ok(vec![a.at(cross(sub(r, p), e) / det)])
        }
        (Curve::Line(p, q), Curve::Round(c, r, ..)) => {
            let d = sub(q, p);
            let f = sub(p, c);
            let aa = dot(d, d);
            if aa <= EPS * EPS {
                return Err("a fragment carrier has zero length".into());
            }
            // Measure the distance to the infinite line directly. Subtracting
            // two large quadratic terms loses a tangent (or a shallow secant)
            // when the endpoints are far from the circle.
            let length = aa.sqrt();
            let distance = cross(f, d).abs() / length;
            if distance > r + EPS {
                return Ok(vec![]);
            }
            let middle = -dot(f, d) / aa;
            if r - distance <= TOUCH {
                return Ok(vec![a.at(middle)]);
            }
            let offset = ((r - distance) * (r + distance)).sqrt() / length;
            Ok(vec![a.at(middle - offset), a.at(middle + offset)])
        }
        (Curve::Round(..), Curve::Line(..)) => intersections(b, a),
        (Curve::Round(c, r, ..), Curve::Round(d, s, ..)) => {
            let delta = sub(d, c);
            let length = dot(delta, delta).sqrt();
            if length <= EPS {
                if (r - s).abs() <= EPS {
                    return Err("coincident fragment circles are not supported yet".into());
                }
                return Ok(vec![]);
            }
            if length > r + s + EPS || length < (r - s).abs() - EPS {
                return Ok(vec![]);
            }
            let x = (r * r - s * s + length * length) / (2. * length);
            let base = (c.0 + x * delta.0 / length, c.1 + x * delta.1 / length);
            if r - x.abs() <= TOUCH {
                return Ok(vec![base]);
            }
            let h = ((r - x.abs()) * (r + x.abs())).sqrt();
            Ok(vec![
                (base.0 - h * delta.1 / length, base.1 + h * delta.0 / length),
                (base.0 + h * delta.1 / length, base.1 - h * delta.0 / length),
            ])
        }
    }
}
/// Whether `curves` bound exactly one region: one closed curve alone, or one chain of curves
/// that closes and meets itself nowhere else. Every other arrangement may hold a second
/// region, or cannot be judged.
pub(super) fn one_region(curves: &[&Value]) -> bool {
    if curves.is_empty() || curves.len() > 256 {
        return false;
    }
    let Ok(curves) = curves
        .iter()
        .map(|v| Curve::read(v))
        .collect::<Result<Vec<_>, _>>()
    else {
        return false;
    };
    if let [only] = curves.as_slice() {
        return only.closed();
    }
    if curves.iter().any(|c| c.closed()) {
        return false;
    }
    let ends: Vec<[P; 2]> = curves
        .iter()
        .map(|c| {
            let (a, b) = c.bounds();
            [c.at(a), c.at(b)]
        })
        .collect();
    // Every end meets exactly one other end, and no curve closes on itself.
    let meets = |p: P| ends.iter().flatten().filter(|end| near(**end, p)).count();
    if ends
        .iter()
        .any(|[a, b]| near(*a, *b) || meets(*a) != 2 || meets(*b) != 2)
    {
        return false;
    }
    // One chain: every curve is reachable from the first.
    let mut reached = vec![false; ends.len()];
    let mut pending = vec![0];
    while let Some(at) = pending.pop() {
        let (Some(seen), Some(from)) = (reached.get_mut(at), ends.get(at)) else {
            return false;
        };
        if std::mem::replace(seen, true) {
            continue;
        }
        for (next, to) in ends.iter().enumerate() {
            if from.iter().any(|a| to.iter().any(|b| near(*a, *b))) {
                pending.push(next);
            }
        }
    }
    if reached.contains(&false) {
        return false;
    }
    // No two curves meet away from their ends: a crossing would make a second region.
    for (i, (a, a_ends)) in curves.iter().zip(&ends).enumerate() {
        for (b, b_ends) in curves.iter().zip(&ends).skip(i + 1) {
            let Ok(points) = intersections(*a, *b) else {
                return false;
            };
            let crossed = points.into_iter().any(|p| {
                a.parameter(p).is_some()
                    && b.parameter(p).is_some()
                    && !(a_ends.iter().any(|end| near(*end, p))
                        && b_ends.iter().any(|end| near(*end, p)))
            });
            if crossed {
                return false;
            }
        }
    }
    true
}

/// What one stated boundary means.
#[derive(Debug, PartialEq)]
pub(super) enum Loops {
    /// One closed loop.
    One(Value),
    /// One loop around all the others, which are its holes.
    Holed { outer: Value, holes: Vec<Value> },
    /// Loops side by side, each the outline of its own region.
    Several(Vec<Value>),
    /// Several material regions, each with its direct holes.
    Regions(Vec<(Value, Vec<Value>)>),
}

/// The curves a boundary of whole carriers names. `None` when it names another curve family,
/// which keeps its existing whole-loop representation.
fn whole_carriers(
    boundary: &Value,
    geometries: &BTreeMap<String, Value>,
) -> Result<Option<BTreeMap<String, Value>>, String> {
    let edges = boundary
        .as_array()
        .ok_or("the selected boundary is not stated")?;
    if edges.is_empty() {
        return Err("it selects a sketch profile that does not exist".into());
    }
    if edges.len() > 4096 {
        return Err("the selected boundary exceeds the supported size".into());
    }
    let mut selected = BTreeMap::new();
    for edge in edges {
        let id = text(edge, "entity").ok_or("a region boundary has no curve")?;
        let geometry = geometries
            .get(id)
            .ok_or("a region boundary curve is not stated")?;
        if !matches!(
            text(geometry, "kind"),
            Some("line" | "arc" | "circle" | "ellipse")
        ) {
            return Ok(None);
        }
        selected.insert(id.to_owned(), geometry.clone());
    }
    Ok(Some(selected))
}

fn without_intervals(mut ring: Value) -> Value {
    for edge in ring.as_array_mut().into_iter().flatten() {
        if let Some(fields) = edge.as_object_mut() {
            fields.remove("interval");
        }
    }
    ring
}

fn whole_result(ring: Value, selected: &BTreeMap<String, Value>, hole: bool) -> Value {
    let mut result = without_intervals(ring);
    // Several picked curves can resolve to one edge, so the resolved edges are counted.
    let alone = match result.as_array().map(Vec::as_slice) {
        Some([edge]) => text(edge, "entity").and_then(|id| selected.get(id)),
        _ => None,
    };
    let closed_hole = hole
        && alone.is_some_and(|g| {
            text(g, "kind") == Some("circle")
                || (text(g, "kind") == Some("ellipse") && g.get("bounds").is_none())
        });
    // A single closed hole has no endpoint to determine its direction;
    // its interior lies on the opposite side from the outer boundary.
    if closed_hole {
        for edge in result.as_array_mut().into_iter().flatten() {
            if let Some(fields) = edge.as_object_mut() {
                fields.insert("reversed".into(), json!(true));
            }
        }
    }
    result
}

/// Whole CurveRefs omit direction. Recover it from a unique endpoint chain,
/// without turning whole carriers into trimmed operands or considering unpicked
/// curves. Other curve families retain their existing whole-loop representation.
pub(super) fn whole_ring(
    boundary: &Value,
    geometries: &BTreeMap<String, Value>,
    hole: bool,
) -> Result<Value, String> {
    let Some(selected) = whole_carriers(boundary, geometries)? else {
        return Ok(boundary.clone());
    };
    Ok(whole_result(ring(boundary, &selected)?, &selected, hole))
}

/// [`whole_ring`] for a boundary that may state several separate closed loops.
pub(super) fn whole_loops(
    boundary: &Value,
    geometries: &BTreeMap<String, Value>,
    hole: bool,
) -> Result<Loops, String> {
    let Some(selected) = whole_carriers(boundary, geometries)? else {
        return Ok(Loops::One(boundary.clone()));
    };
    Ok(match loops(boundary, &selected)? {
        Loops::One(ring) => Loops::One(whole_result(ring, &selected, hole)),
        Loops::Holed { outer, holes } => Loops::Holed {
            outer: without_intervals(outer),
            holes: holes.into_iter().map(without_intervals).collect(),
        },
        Loops::Regions(regions) => Loops::Regions(
            regions
                .into_iter()
                .map(|(outer, holes)| {
                    (
                        without_intervals(outer),
                        holes.into_iter().map(without_intervals).collect(),
                    )
                })
                .collect(),
        ),
        Loops::Several(rings) => Loops::Several(rings.into_iter().map(without_intervals).collect()),
    })
}

/// Two curves of one ring may meet this close to an end of both, in millimeters. Where a line
/// runs into an arc without a corner, a rounding of 1e-9 moves the computed point by up to 1e-4.
const JOINT: f64 = 1e-3;

/// Whether the curves of a ring meet only where their ends join. `whole_ring` follows the ends
/// and does not see two sides that cross, as in a bow tie. A pair with a curve of another
/// family, such as a spline, stays unchecked, as `whole_ring` leaves it.
pub(super) fn meets_only_at_ends(geometries: &BTreeMap<String, Value>) -> Result<(), String> {
    let mut curves = Vec::new();
    for geometry in geometries.values() {
        if !matches!(
            text(geometry, "kind"),
            Some("line" | "arc" | "circle" | "ellipse")
        ) {
            continue;
        }
        let curve = Curve::read(geometry)?;
        if matches!(curve, Curve::Line(a, b) if near(a, b)) {
            return Err("a boundary line has no length".into());
        }
        curves.push(curve);
    }
    let at_end = |curve: Curve, p: P| {
        let (a, b) = curve.bounds();
        !curve.closed()
            && [a, b].into_iter().any(|end| {
                let d = sub(curve.at(end), p);
                dot(d, d) <= JOINT * JOINT
            })
    };
    for (index, a) in curves.iter().enumerate() {
        for b in curves.iter().skip(index + 1) {
            if a.shares_stretch(*b) {
                return Err("two boundary curves run along each other".into());
            }
            // Two arcs of one circle that share no stretch meet only at their ends.
            if a.cut_ends(*b).is_some() {
                continue;
            }
            let crossed = intersections(*a, *b)?.into_iter().any(|p| {
                a.parameter(p).is_some()
                    && b.parameter(p).is_some()
                    && !(at_end(*a, p) && at_end(*b, p))
            });
            if crossed {
                return Err("two boundary curves cross or touch between their ends".into());
            }
        }
    }
    Ok(())
}

// Diagnose only after the existing chain proof fails. These counts never select
// a continuation or change the tolerance. Endpoint neighborhoods are not merged:
// tolerance proximity need not be transitive.
fn boundary_failure(uses: &[(Value, P, P)], duplicates: usize) -> String {
    let mut unmatched = 0;
    let mut close = 0;
    let mut junctions = Vec::new();
    let mut missing = 0;
    let mut degrees = Vec::new();
    for (i, (_, a, b)) in uses.iter().enumerate() {
        if ![a.0, a.1, b.0, b.1].iter().all(|v| v.is_finite()) {
            missing += 1;
        }
        let mut degree = 0;
        for p in [a, b] {
            let neighbors: Vec<_> = uses
                .iter()
                .enumerate()
                .filter(|(j, _)| *j != i)
                .flat_map(|(_, (_, c, d))| [c, d])
                .collect();
            let count = neighbors.iter().filter(|q| near(***q, *p)).count();
            degree += count;
            if count == 0 && !near(*a, *b) {
                unmatched += 1;
                if neighbors.iter().any(|q| {
                    let d = sub(**q, *p);
                    dot(d, d) <= 100. * EPS * EPS
                }) {
                    close += 1;
                }
            }
            if count > 1 && !junctions.iter().any(|q| near(*q, *p)) {
                junctions.push(*p);
            }
        }
        degrees.push(degree);
    }
    let mut visited = vec![false; uses.len()];
    let mut loops = 0;
    for (i, _) in uses.iter().enumerate() {
        if visited.get(i) == Some(&true) {
            continue;
        }
        let mut pending = vec![i];
        let mut closed = true;
        while let Some(j) = pending.pop() {
            if visited.get(j) == Some(&true) {
                continue;
            }
            let Some(seen) = visited.get_mut(j) else {
                continue;
            };
            *seen = true;
            let Some((_, c, d)) = uses.get(j) else {
                continue;
            };
            closed &= degrees.get(j) == Some(&2) || (near(*c, *d) && degrees.get(j) == Some(&0));
            for (k, (_, e, f)) in uses.iter().enumerate() {
                if k != j && (near(*c, *e) || near(*c, *f) || near(*d, *e) || near(*d, *f)) {
                    pending.push(k);
                }
            }
        }
        if closed {
            loops += 1;
        }
    }
    format!(
        "fragment boundary is not uniquely closed: unmatched ends={unmatched} (nearest other end within 10 times sketch tolerance={close}, farther={}); junctions with more than two incident ends={}; fragments with missing ends={missing}; duplicate fragments={duplicates}; separate closed loops={loops}; a stated use direction or guaranteed traversal order is not available to resolve ambiguity yet",
        unmatched - close,
        junctions.len()
    )
}

/// The boundary as one closed loop.
pub(super) fn ring(
    boundary: &Value,
    geometries: &BTreeMap<String, Value>,
) -> Result<Value, String> {
    let paths = paths(geometries);
    let read = uses(boundary, geometries, &paths)?;
    chain(read.rows, read.duplicates)
}

/// [`ring`] for a boundary that may state several separate closed loops.
pub(super) fn loops(
    boundary: &Value,
    geometries: &BTreeMap<String, Value>,
) -> Result<Loops, String> {
    if geometries.len() > 4096 {
        return Err("the fragment arrangement exceeds the supported size".into());
    }
    let labels = geometries
        .keys()
        .enumerate()
        .map(|(index, id)| (id.clone(), format!("curve {}", index + 1)))
        .collect();
    let paths = paths(geometries);
    let read = uses_named(boundary, geometries, &labels, &paths)?;
    read_loops(&read).unwrap_or_else(Err)
}

/// One closed loop or several separate ones. The outer error is the refusal of a boundary that
/// is neither.
fn read_loops(read: &Uses) -> Result<Result<Loops, String>, String> {
    match chain(read.rows.clone(), read.duplicates) {
        Ok(ring) => Ok(Ok(Loops::One(ring))),
        // Two picks of one piece leave no proof that every loop was meant once.
        Err(reason) if read.duplicates > 0 => Ok(Err(reason)),
        Err(reason) => separate::read(&read.rows, &read.spans).ok_or(reason),
    }
}

/// [`loops`] for the outer boundary of a stated region or for the boundary of one `hole`, which
/// can also touch itself in single points, and whether it does. An outer boundary is then the
/// outline and the holes that touch it, and a hole the several holes that touch each other.
pub(super) fn region_loops(
    boundary: &Value,
    geometries: &BTreeMap<String, Value>,
    labels: &BTreeMap<String, String>,
    hole: bool,
) -> Result<(Loops, bool), String> {
    let paths = paths(geometries);
    let read = uses_named(boundary, geometries, labels, &paths)?;
    let found = read_loops(&read);
    let touching = || separate::touching(&read.rows, &read.spans, hole);
    match found {
        // A walk with stated directions that starts where two loops touch closes as one loop, and
        // no choice along it shows the point it passes twice. Where the curves leave the
        // loops unproved, the stated walk stands.
        Ok(Ok(one @ Loops::One(_))) if read.duplicates == 0 => match touching() {
            Some(separate::Touching::Read(loops)) => Ok((loops, true)),
            Some(separate::Touching::NotOneRegion(why)) => Err(format!(
                "the fragment boundary is not one region's: {why}; this is not supported yet"
            )),
            Some(separate::Touching::Unproved(_)) | None => Ok((one, false)),
        },
        Ok(found) => found.map(|loops| (loops, false)),
        Err(reason) => match touching() {
            Some(separate::Touching::Read(loops)) => Ok((loops, true)),
            Some(separate::Touching::NotOneRegion(why) | separate::Touching::Unproved(why)) => {
                Err(format!("{reason}; {why}"))
            }
            None => Err(reason),
        },
    }
}

/// The uses of a boundary, each with its ends in use direction.
struct Uses<'a> {
    rows: Vec<(Value, P, P)>,
    /// The carrier and the used part of it, for each entry of `rows`.
    spans: Vec<(Curve<'a>, Curve<'a>)>,
    duplicates: usize,
}

/// Where `points` cut `c`, as sorted parameters of `c`.
fn cuts(c: Curve, points: &[Cut]) -> Vec<f64> {
    let (a, _) = c.bounds();
    let mut cuts = Vec::new();
    for (p, _) in points {
        if let Some(t) = c.parameter(*p) {
            // A cut at the seam of a closed curve is its origin,
            // never the end of a full turn.
            if c.closed() {
                cuts.push(if near(c.at(t), c.at(a)) { a } else { t })
            } else if c.inside(t) {
                cuts.push(t)
            }
        }
    }
    cuts.sort_by(f64::total_cmp);
    cuts.dedup_by(|x, y| near(c.at(*x), c.at(*y)));
    cuts
}

/// The outline around whole curves that form several closed rings crossing each other, as the
/// pieces of each ring that lie outside every other ring. It proves that the regions the curves
/// make fill this outline: each ring alone is simple, each has a piece on the outline (so none
/// lies inside the others), and the outline is one loop (so nothing between the rings is
/// enclosed without being inside one). `geometries` holds the boundary's own curves only.
pub(super) fn crossed_outline(
    boundary: &Value,
    geometries: &BTreeMap<String, Value>,
) -> Result<Value, String> {
    const MAX_PIECES: usize = 4096;
    let paths = paths(geometries);
    let read = uses(boundary, geometries, &paths)?;
    if read.duplicates > 0 {
        return Err("a curve is stated twice".into());
    }
    let rings = separate::rings(&read.rows, &read.spans)
        .ok_or("the curves are not several closed rings")?;
    separate::simple(&rings)?;
    let curves: BTreeMap<String, Curve> = read
        .rows
        .iter()
        .zip(&read.spans)
        .filter_map(|((row, _, _), (carrier, _))| Some((text(row, "entity")?.to_owned(), *carrier)))
        .collect();
    let mut outline = Vec::new();
    let mut pieces = 0usize;
    let mut budget = BUDGET;
    for (index, ring) in rings.iter().enumerate() {
        let before = outline.len();
        for id in ring.iter().filter_map(|piece| text(&piece.row, "entity")) {
            let curve = *curves.get(id).ok_or("a ring curve is not stated")?;
            let mut ends = cuts(curve, &cut_points(id, &curves, &mut budget)?);
            let (start, end) = curve.bounds();
            if curve.closed() {
                let first = ends.first().copied();
                if first.is_none() {
                    ends.push(start);
                }
                ends.push(first.unwrap_or(start) + curve.period());
            } else {
                ends.insert(0, start);
                ends.push(end);
            }
            let count = ends.len() - 1;
            pieces += count;
            if pieces > MAX_PIECES {
                return Err("the rings cross too often to compare".into());
            }
            for (k, (a, b)) in ends.iter().zip(ends.iter().skip(1)).enumerate() {
                let middle = curve.at((a + b) / 2.);
                let mut outside = true;
                for (other, ring) in rings.iter().enumerate() {
                    if other != index
                        && separate::surrounds(ring, middle)
                            .ok_or("whether a piece lies inside another ring is not proved")?
                    {
                        outside = false;
                        break;
                    }
                }
                if outside {
                    outline.push(json!({"entity":id,"fragment":{"index":k,"count":count}}));
                }
            }
        }
        if outline.len() == before {
            return Err("one ring lies inside the others".into());
        }
    }
    match loops(&json!(outline), geometries)? {
        Loops::One(ring) => Ok(ring),
        _ => Err("the rings do not have one outline".into()),
    }
}

fn uses<'a>(
    boundary: &Value,
    geometries: &BTreeMap<String, Value>,
    paths: &'a Paths,
) -> Result<Uses<'a>, String> {
    if geometries.len() > 4096 {
        return Err("the fragment arrangement exceeds the supported size".into());
    }
    let labels = geometries
        .keys()
        .enumerate()
        .map(|(index, id)| (id.clone(), format!("curve {}", index + 1)))
        .collect();
    uses_named(boundary, geometries, &labels, paths)
}

fn uses_named<'a>(
    boundary: &Value,
    geometries: &BTreeMap<String, Value>,
    labels: &BTreeMap<String, String>,
    paths: &'a Paths,
) -> Result<Uses<'a>, String> {
    let label = |id: &str| {
        labels
            .get(id)
            .map(String::as_str)
            .unwrap_or("a selected curve")
    };

    let edges = boundary
        .as_array()
        .ok_or("the fragment boundary is not stated")?;
    if edges.is_empty() || edges.len() > 4096 || geometries.len() > 4096 {
        return Err("the fragment arrangement exceeds the supported size".into());
    }
    let missing_ends = geometries
        .values()
        .filter(|g| {
            text(g, "kind") == Some("line")
                && ["start", "end"]
                    .iter()
                    .any(|key| g.get(*key).and_then(|v| point(v).ok()).is_none())
        })
        .count();
    if missing_ends > 0 {
        return Err(format!(
            "fragment boundary has fragments with missing ends={missing_ends}"
        ));
    }
    let mut curves: BTreeMap<String, Curve<'a>> = BTreeMap::new();
    // A curve that can't be read matters only when it is picked itself, or when a piece without
    // stated ends needs every point where the sketch divides its curve.
    let mut unread: BTreeMap<&str, String> = BTreeMap::new();
    for (id, g) in geometries {
        // Sketch points have no span and cannot split a profile carrier. A point
        // named by a boundary still fails the carrier lookup below.
        if text(g, "kind") == Some("point") {
            continue;
        }
        match Curve::among(id, g, paths) {
            Ok(c) => {
                curves.insert(id.clone(), c);
            }
            Err(e) => {
                unread.insert(id, format!("{}: {e}", label(id)));
            }
        }
    }
    let splines = curves.values().any(|c| matches!(c, Curve::Spline(..)));
    let mut budget = BUDGET;
    let mut known: BTreeMap<&str, Result<Vec<Cut>, String>> = BTreeMap::new();
    let mut uses = Vec::new();
    let mut spans: Vec<(Curve<'a>, Curve<'a>)> = Vec::new();
    let mut duplicates = 0;
    let mut overlap = None;
    for edge in edges {
        let id = text(edge, "entity").ok_or("a fragment has no carrier")?;
        if let Some(reason) = unread.get(id) {
            return Err(reason.clone());
        }
        let c = *curves
            .get(id)
            .ok_or_else(|| format!("{} has no stated geometry", label(id)))?;
        let (mut a, mut b) = c.bounds();
        if let Some(f) = edge.get("fragment") {
            let k = f
                .get("index")
                .and_then(Value::as_u64)
                .ok_or("a fragment index is not stated")?;
            let n = f
                .get("count")
                .and_then(Value::as_u64)
                .ok_or("a fragment count is not stated")?;
            if n == 0 || n > 4096 || k >= n {
                return Err(format!(
                    "{} has an unsupported fragment number or count",
                    label(id)
                ));
            }
            if let Some(ends) = f.get("ends") {
                (a, b) = stated_span(c, ends)?;
                if splines {
                    // Where the cuts are not decided, the ends stay as the source states them:
                    // they lie on this curve, and the boundary still has to close with them.
                    let cuts = known
                        .entry(id)
                        .or_insert_with(|| cut_points(id, &curves, &mut budget));
                    if let Ok(cuts) = cuts {
                        let (from, to) = (settled(c, a, cuts), settled(c, b, cuts));
                        if from < to {
                            (a, b) = (from, to);
                        }
                    }
                }
            } else {
                if let Some(reason) = unread.values().next() {
                    return Err(reason.clone());
                }
                let points = known
                    .entry(id)
                    .or_insert_with(|| cut_points(id, &curves, &mut budget))
                    .clone()?;
                let mut cuts = cuts(c, &points);
                // A single explicit fragment of an unsplit closed carrier starts at
                // its own parameter origin. Intersected carriers still need cut proof.
                if c.closed() && n == 1 && cuts.is_empty() {
                    cuts.push(a);
                }
                let expected = if c.closed() { n } else { n - 1 };
                if cuts.len() as u64 != expected {
                    if std::env::var_os("DUTCHMAN_REGION_COUNTS").is_some() {
                        eprintln!(
                        "REGION_COUNTS cut_proof closed={} index={} count={} expected={} found={}",
                        c.closed(),
                        k,
                        n,
                        expected,
                        cuts.len()
                    );
                    }
                    // With an overlap on this curve, the count is what proves the
                    // cuts, so the refusal keeps the overlap's name.
                    if curves.iter().any(|(other, d)| {
                        other != id && !c.same_carrier(*d) && c.shares_stretch(*d)
                    }) {
                        return Err(format!(
                        "{}: {} states a piece count the overlap does not give: expected {expected} cuts, found {}",
                        c.coincident_refusal(), label(id),
                        cuts.len()
                    ));
                    }
                    return Err(format!(
                        "{}: the source divides this curve at {expected} points, but {} were found; this profile is not supported yet",
                        label(id), cuts.len()
                    ));
                }
                if c.closed() {
                    let first = *cuts.first().ok_or("a closed fragment has no cuts")?;
                    cuts.push(first + c.period());
                } else {
                    cuts.insert(0, a);
                    cuts.push(b);
                }
                let i = usize::try_from(k).map_err(|_| "the fragment index is too large")?;
                a = *cuts.get(i).ok_or("the fragment start is missing")?;
                b = *cuts.get(i + 1).ok_or("the fragment end is missing")?;
            }
        }
        // Several picks can name the same bounded carrier and interval. Keep
        // one operand, but never collapse distinct spans merely by endpoints
        // (the two halves of a circle have the same endpoints).
        let stated = edge
            .get("reversed")
            .map(|value| {
                value
                    .as_bool()
                    .ok_or("a fragment use direction is not stated")
            })
            .transpose()?;
        let duplicate = uses.iter().position(|(row, start, end): &(Value, P, P)| {
            let Some(other) = text(row, "entity").and_then(|id| curves.get(id)) else {
                return false;
            };
            let midpoint = row
                .get("interval")
                .and_then(Value::as_array)
                .and_then(|v| Some((v.first()?.as_f64()? + v.get(1)?.as_f64()?) / 2.));
            (c.same_carrier(*other) || c.same_line_or_circle(*other))
                && ((near(*start, c.at(a)) && near(*end, c.at(b)))
                    || (near(*end, c.at(a)) && near(*start, c.at(b))))
                && midpoint.is_some_and(|t| near(other.at(t), c.at((a + b) / 2.)))
        });
        if let Some(index) = duplicate {
            if let (Some(row), Some((other, _))) = (uses.get_mut(index), spans.get(index)) {
                merge_direction(row, *other, stated, c)?;
            }
            duplicates += 1;
            continue;
        }
        // Picks on different carriers that run together over part of a stretch are
        // divided below, once every pick is read.
        let span = c.span(a, b);
        if spans
            .iter()
            .any(|(carrier, used)| !c.same_carrier(*carrier) && span.shares_stretch(*used))
        {
            overlap = Some(c.coincident_refusal());
        }
        spans.push((c, span));
        let mut row = json!({"entity":id,"interval":[a,b]});
        if let (Some(value), Some(fields)) = (stated, row.as_object_mut()) {
            fields.insert("reversed".into(), json!(value));
        }
        let reversed = stated == Some(true);
        let (start, end) = if reversed {
            (c.at(b), c.at(a))
        } else {
            (c.at(a), c.at(b))
        };
        uses.push((row, start, end));
    }
    if let Some(refusal) = overlap {
        let open = || {
            format!(
                "{refusal}: two picked pieces run along one stretch, and using each stretch once \
                 does not make one closed outline"
            )
        };
        duplicates += split_overlaps(&mut uses, &mut spans)?;
        chain(uses.clone(), duplicates).map_err(|_| open())?;
    }
    split_at_seams(&mut uses, &mut spans);
    Ok(Uses {
        rows: uses,
        spans,
        duplicates,
    })
}

/// Keeps one direction for two picks of one stretch. A pick on another carrier states its
/// direction in that carrier's terms; the kept row holds it in its own.
fn merge_direction(
    kept: &mut (Value, P, P),
    carrier: Curve,
    stated: Option<bool>,
    other: Curve,
) -> Result<(), String> {
    let Some(value) = stated.filter(|_| !other.same_carrier(carrier)) else {
        return Ok(());
    };
    let value = value != other.runs_against(carrier);
    let (row, start, end) = kept;
    match row.get("reversed").and_then(Value::as_bool) {
        Some(held) if held != value => {
            return Err("two picks of one stretch state opposite directions".into());
        }
        Some(_) => {}
        None => {
            if let Some(fields) = row.as_object_mut() {
                fields.insert("reversed".into(), json!(value));
            }
            if value {
                std::mem::swap(start, end);
            }
        }
    }
    Ok(())
}

/// Divides every picked line or arc where another pick on the same line or circle ends inside
/// it, then keeps each stretch once. Returns how many repeated stretches it dropped.
fn split_overlaps<'a>(
    uses: &mut Vec<(Value, P, P)>,
    spans: &mut Vec<(Curve<'a>, Curve<'a>)>,
) -> Result<usize, String> {
    const MAX_PIECES: usize = 4096;
    let picked = std::mem::take(spans);
    let rows = std::mem::take(uses);
    let mut dropped = 0;
    let mut pieces = 0;
    for ((row, _, _), (carrier, used)) in rows.into_iter().zip(&picked) {
        let (carrier, used) = (*carrier, *used);
        let interval = row
            .get("interval")
            .and_then(Value::as_array)
            .and_then(|v| Some((v.first()?.as_f64()?, v.get(1)?.as_f64()?)));
        let (from, to) = interval.ok_or("a fragment interval is not stated")?;
        let (first, last) = used.bounds();
        let (start, stop) = (used.at(first), used.at(last));
        let mut cuts = vec![from, to];
        for (_, other) in picked
            .iter()
            .filter(|(_, other)| used.shares_stretch(*other))
        {
            let (a, b) = other.bounds();
            for point in [other.at(a), other.at(b)] {
                if near(point, start) || near(point, stop) {
                    continue;
                }
                let Some(t) = used.parameter(point).filter(|t| used.inside(*t)) else {
                    continue;
                };
                // The span of a line counts from 0 to 1; an arc keeps its carrier's angles.
                cuts.push(match used {
                    Curve::Line(..) => from + t * (to - from),
                    _ => t,
                });
            }
        }
        cuts.sort_by(f64::total_cmp);
        // The two ends of a whole closed curve are one point, and both stay.
        let loops = carrier.closed() && near(start, stop);
        let (low, high) = (from.min(to), from.max(to));
        cuts.dedup_by(|x, y| {
            near(carrier.at(*x), carrier.at(*y)) && !(loops && *y <= low && *x >= high)
        });
        pieces += cuts.len() - 1;
        if pieces > MAX_PIECES {
            return Err("the fragment arrangement exceeds the supported size".into());
        }
        let stated = row.get("reversed").and_then(Value::as_bool);
        for (a, b) in cuts.iter().zip(cuts.iter().skip(1)) {
            let (a, b) = (*a, *b);
            let part = if cuts.len() == 2 {
                used
            } else {
                carrier.span(a, b)
            };
            let (low, high) = part.bounds();
            let middle = part.at((low + high) / 2.);
            let (one, two) = (carrier.at(a), carrier.at(b));
            let same =
                uses.iter()
                    .zip(spans.iter())
                    .position(|((_, start, end), (other, held))| {
                        let (low, high) = held.bounds();
                        (carrier.same_carrier(*other) || carrier.same_line_or_circle(*other))
                            && ((near(*start, one) && near(*end, two))
                                || (near(*end, one) && near(*start, two)))
                            && near(held.at((low + high) / 2.), middle)
                    });
            if let Some(index) = same {
                if let (Some(kept), Some((other, _))) = (uses.get_mut(index), spans.get(index)) {
                    merge_direction(kept, *other, stated, carrier)?;
                }
                dropped += 1;
                continue;
            }
            let mut row = row.clone();
            if let Some(fields) = row.as_object_mut() {
                fields.insert("interval".into(), json!([a, b]));
            }
            uses.push(if stated == Some(true) {
                (row, two, one)
            } else {
                (row, one, two)
            });
            spans.push((carrier, part));
        }
    }
    Ok(dropped)
}

/// The parameters of a closed spline end at its seam, so a piece across the seam becomes two.
fn split_at_seams<'a>(uses: &mut Vec<(Value, P, P)>, spans: &mut Vec<(Curve<'a>, Curve<'a>)>) {
    for at in 0..uses.len() {
        let (Some((row, start, end)), Some((carrier, used))) =
            (uses.get_mut(at), spans.get_mut(at))
        else {
            return;
        };
        let (a, b) = used.bounds();
        let (first, last) = carrier.bounds();
        if !matches!(carrier, Curve::Spline(..)) || b <= last {
            continue;
        }
        let (seam, stop) = (carrier.at(first), b - carrier.period());
        let mut rest = row.clone();
        for (row, interval) in [(row, [a, last]), (&mut rest, [first, stop])] {
            if let Some(fields) = row.as_object_mut() {
                fields.insert("interval".into(), json!(interval));
            }
        }
        *used = carrier.span(a, last);
        let part = (*carrier, carrier.span(first, stop));
        // The ends are in use direction.
        let rest = if rest.get("reversed").and_then(Value::as_bool) == Some(true) {
            (rest, std::mem::replace(start, seam), seam)
        } else {
            (rest, seam, std::mem::replace(end, seam))
        };
        uses.push(rest);
        spans.push(part);
    }
}

fn chain(mut uses: Vec<(Value, P, P)>, duplicates: usize) -> Result<Value, String> {
    if uses.is_empty() {
        return Err("the fragment boundary is not stated".into());
    }
    let original = uses.clone();
    let (row, start, mut end) = uses.remove(0);
    let mut ordered = vec![row];
    while !uses.is_empty() {
        let matches: Vec<_> = uses
            .iter()
            .enumerate()
            .flat_map(|(i, (row, a, b))| {
                [(i, false, *a), (i, true, *b)]
                    .into_iter()
                    .filter(move |(_, reverse, _)| !*reverse || row.get("reversed").is_none())
            })
            .filter(|(_, _, p)| near(*p, end))
            .collect();
        let [(i, reverse, _)] = matches.as_slice() else {
            return Err(boundary_failure(&original, duplicates));
        };
        let (mut row, a, b) = uses.remove(*i);
        if let Some(o) = row.as_object_mut() {
            if !o.contains_key("reversed") {
                o.insert("reversed".into(), json!(reverse));
            }
        }
        end = if *reverse { a } else { b };
        ordered.push(row);
    }
    if !near(start, end) {
        return Err(boundary_failure(&original, duplicates));
    }
    Ok(json!(ordered))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_two_end_cuts_of_a_closed_piece_are_never_merged() {
        // A closed spline whose whole parameter range is under one.
        let path = Path::spline(&json!({"degree":3,"periodic":false,
            "knots":[0.0, 0.0, 0.0, 0.0, 0.5, 0.5, 0.5, 0.5],
            "poles":{"kind":"polynomial","points":[{"u":0.0,"v":0.0},{"u":2.0,"v":2.0},
                {"u":-2.0,"v":2.0},{"u":0.0,"v":0.0}]}}))
        .unwrap();
        let curve = Curve::Spline(&path, 0.0, 0.5);
        let row = json!({"entity":"loop","interval":[0.0, 0.5]});
        let mut uses = vec![(row, curve.at(0.0), curve.at(0.5))];
        let mut spans = vec![(curve, curve)];
        assert_eq!(split_overlaps(&mut uses, &mut spans).unwrap(), 0);
        assert_eq!(uses.len(), 1);
    }

    #[test]
    fn corners_within_the_tolerance_share_the_first_number() {
        let mut corners = Corners::default();
        // Zero is the border of a cell, so the second point lies in another cell.
        assert_eq!(corners.number([0.0, 0.0]), 0);
        assert_eq!(corners.number([-0.9 * EPS, 0.0]), 0);
        assert_eq!(corners.number([-1.1 * EPS, 0.0]), 1);
        // Both corners are in reach, and the first one counts.
        assert_eq!(corners.number([-0.5 * EPS, 0.0]), 0);
        assert_eq!(corners.number([5.0, -5.0]), 2);
        assert_eq!(corners.number([5.0, -5.0 - 0.9 * EPS]), 2);
        assert_eq!(corners.points().len(), 3);
    }

    #[test]
    fn fragment_circle_four_crossings_use_stated_ends_and_direction() {
        let curves = BTreeMap::from([
            ("round".into(), circle(0.)),
            ("chord".into(), line((-1., 0.), (1., 0.))),
            ("crossing".into(), line((0., -2.), (0., 2.))),
        ]);
        let mut boundary = json!([
            {"entity":"round","fragment":{"index":0,"count":2,
                "ends":[{"u":1.,"v":0.},{"u":-1.,"v":0.}]}},
            {"entity":"chord","reversed":false}
        ]);
        let resolved = ring(&boundary, &curves).unwrap();
        assert_eq!(resolved[0]["interval"], json!([0., std::f64::consts::PI]));
        boundary[0]["fragment"]["ends"] = json!([{"u":-1.,"v":0.},{"u":1.,"v":0.}]);
        // Swapping the ends states the complementary half; use direction must
        // change on the chord as well to prove a closed traversal.
        assert!(ring(&boundary, &curves).is_err());
        boundary[1]["reversed"] = json!(true);
        let resolved = ring(&boundary, &curves).unwrap();
        assert_eq!(resolved[0]["interval"], json!([std::f64::consts::PI, TAU]));
        boundary[0]["fragment"]
            .as_object_mut()
            .unwrap()
            .remove("ends");
        assert!(ring(&boundary, &curves)
            .unwrap_err()
            .contains("source divides this curve at 2 points, but 4"));
    }

    #[test]
    fn fragment_line_four_crossings_require_valid_ordered_ends() {
        let mut curves = BTreeMap::from([
            ("base".into(), line((0., 0.), (6., 0.))),
            ("side".into(), line((3., 0.), (0., 3.))),
            ("back".into(), line((0., 3.), (0., 0.))),
        ]);
        for x in 1..=4 {
            curves.insert(
                format!("crossing {x}"),
                line((f64::from(x), -1.), (f64::from(x), 1.)),
            );
        }
        let mut boundary = json!([
            {"entity":"base","fragment":{"index":0,"count":3,
                "ends":[{"u":0.,"v":0.},{"u":3.,"v":0.}]}},
            {"entity":"side"}, {"entity":"back"}
        ]);
        let resolved = ring(&boundary, &curves).unwrap();
        assert_eq!(resolved[0]["interval"], json!([0., 0.5]));
        for ends in [
            json!([{"u":0.,"v":1.},{"u":3.,"v":0.}]),
            json!([{"u":3.,"v":0.},{"u":0.,"v":0.}]),
            json!([{"u":0.,"v":0.},{"u":0.,"v":0.}]),
        ] {
            boundary[0]["fragment"]["ends"] = ends;
            assert!(ring(&boundary, &curves).is_err());
        }
        boundary[0]["fragment"]
            .as_object_mut()
            .unwrap()
            .remove("ends");
        assert!(ring(&boundary, &curves)
            .unwrap_err()
            .contains("source divides this curve at 2 points, but 4"));
    }

    #[test]
    fn explicit_fragment_ends_replace_arrangement_numbering_and_keep_direction() {
        let curves = BTreeMap::from([
            (
                "base".into(),
                json!({"kind":"line","start":{"u":0.,"v":0.},"end":{"u":8.,"v":0.}}),
            ),
            (
                "side".into(),
                json!({"kind":"line","start":{"u":4.,"v":0.},"end":{"u":0.,"v":3.}}),
            ),
            (
                "back".into(),
                json!({"kind":"line","start":{"u":0.,"v":0.},"end":{"u":0.,"v":3.}}),
            ),
        ]);
        let boundary = json!([
            {"entity":"base","fragment":{"index":2,"count":4,"ends":[{"u":0.,"v":0.},{"u":4.,"v":0.}]},"reversed":false},
            {"entity":"side","reversed":false},
            {"entity":"back","reversed":true}
        ]);
        let resolved = ring(&boundary, &curves).unwrap();
        assert_eq!(resolved[0]["interval"], json!([0., 0.5]));
        assert_eq!(resolved[2]["reversed"], true);
        let mut opposed = boundary.clone();
        opposed[2]["reversed"] = json!(false);
        assert!(ring(&opposed, &curves).is_err());
        let mut unstated = boundary;
        unstated[0]["fragment"]
            .as_object_mut()
            .unwrap()
            .remove("ends");
        assert!(ring(&unstated, &curves).is_err());
    }

    #[test]
    fn fragment_ends_validate_carrier_and_wrap_the_closed_seam() {
        let circle = Curve::Round((0., 0.), 3., 0., TAU, true);
        let (a, b) = stated_span(circle, &json!([{"u":0.,"v":-3.},{"u":3.,"v":0.}])).unwrap();
        assert!(b > a && b == TAU);
        for ends in [
            json!([{"u":0.,"v":0.},{"u":3.,"v":0.}]),
            json!([{"u":3.,"v":0.},{"u":3.,"v":0.}]),
            json!([]),
        ] {
            assert!(stated_span(circle, &ends).is_err());
        }
    }

    #[test]
    fn a_fragment_may_begin_and_end_at_its_own_arc_ends() {
        let mut rounded_below = 0;
        for degrees in 1..360_u32 {
            let start = f64::from(degrees).to_radians();
            let middle = start + 0.5;
            let arc = Curve::Round((7.3, -2.9), 4.7, start, start + 1., false);
            let ellipse = Curve::read(&json!({"kind":"ellipse","center":{"u":7.3,"v":-2.9},
                "major_angle":0.3,"major_radius":4.7,"minor_radius":2.1,
                "bounds":[start, start + 1.]}))
            .unwrap();
            for curve in [arc, ellipse] {
                let at = |t| {
                    let (u, v) = curve.at(t);
                    json!({"u":u,"v":v})
                };
                rounded_below += usize::from(curve.parameter(curve.at(start)).is_none());
                let (a, b) = stated_span(curve, &json!([at(start), at(middle)])).unwrap();
                assert!(a == start && (b - middle).abs() < 1e-9, "{degrees}");
                let (a, b) = stated_span(curve, &json!([at(middle), at(start + 1.)])).unwrap();
                assert!((a - middle).abs() < 1e-9 && b == start + 1., "{degrees}");
                assert!(stated_span(curve, &json!([at(middle), at(start)])).is_err());
            }
        }
        // Some of these starts must round down, or the test proves nothing.
        assert!(rounded_below > 0);
    }

    #[test]
    fn boundary_refusals_report_counts_without_identifiers() {
        let row = json!({"entity":"private-name"});
        let gap = |distance| {
            vec![
                (row.clone(), (0., 0.), (1., 0.)),
                (row.clone(), (1. + distance, 0.), (0., 0.)),
            ]
        };
        let close = boundary_failure(&gap(5. * EPS), 0);
        assert!(close.contains("unmatched ends=2"));
        assert!(close.contains("tolerance=2, farther=0"));
        assert!(!close.contains("private-name"));
        assert!(boundary_failure(&gap(20. * EPS), 0).contains("tolerance=0, farther=2"));
        let junction = vec![
            (row.clone(), (0., 0.), (1., 0.)),
            (row.clone(), (0., 0.), (0., 1.)),
            (row.clone(), (0., 0.), (-1., 0.)),
        ];
        assert!(boundary_failure(&junction, 1).contains("incident ends=1"));
        assert!(boundary_failure(&junction, 1).contains("duplicate fragments=1"));
        let loops = vec![
            (row.clone(), (0., 0.), (0., 0.)),
            (row.clone(), (3., 0.), (3., 0.)),
        ];
        assert!(boundary_failure(&loops, 0).contains("separate closed loops=2"));
        let missing = BTreeMap::from([("a".into(), json!({"kind":"line"}))]);
        assert_eq!(
            ring(&json!([{"entity":"a"}]), &missing).unwrap_err(),
            "fragment boundary has fragments with missing ends=1"
        );
    }

    #[test]
    fn one_region_needs_one_closed_chain_without_crossings() {
        let region = |curves: &[Value]| one_region(&curves.iter().collect::<Vec<_>>());
        let chain =
            |points: &[P]| -> Vec<Value> { points.windows(2).map(|w| line(w[0], w[1])).collect() };
        let square = chain(&[(0., 0.), (4., 0.), (4., 4.), (0., 4.), (0., 0.)]);
        assert!(region(&square));
        assert!(region(&[circle(0.)]));
        assert!(!region(&[]));
        assert!(!region(&square[..3]));
        assert!(!region(&[circle(0.), circle(9.)]));
        // A bow tie closes, but its two sides cross.
        assert!(!region(&chain(&[
            (0., 0.),
            (4., 4.),
            (4., 0.),
            (0., 4.),
            (0., 0.)
        ])));
        let mut split = square.clone();
        split.push(line((0., 0.), (4., 4.)));
        assert!(!region(&split));
        let mut apart = square;
        apart.extend(chain(&[(9., 0.), (11., 0.), (10., 2.), (9., 0.)]));
        assert!(!region(&apart));
    }

    #[test]
    fn disconnected_closed_carriers_remain_refused() {
        let curves = BTreeMap::from([("a".into(), circle(0.)), ("b".into(), circle(4.))]);
        let error = ring(&json!([{"entity":"a"},{"entity":"b"}]), &curves).unwrap_err();
        assert!(error.contains("separate closed loops=2"));
        let single = ring(&json!([{"entity":"a"},{"entity":"a"}]), &curves).unwrap();
        assert_eq!(single.as_array().unwrap().len(), 1);
    }

    #[test]
    fn whole_carriers_recover_the_return_edge_without_trimming() {
        let geometries = BTreeMap::from([
            ("bottom".into(), line((0., 0.), (1., 0.))),
            ("diagonal".into(), line((1., 0.), (0., 1.))),
            ("return".into(), line((0., 0.), (0., 1.))),
            // Unselected geometry must not prevent the selected loop closing.
            ("unused".into(), json!({"kind":"nurbs"})),
        ]);
        let boundary = json!([{"entity":"bottom"},{"entity":"diagonal"},{"entity":"return"}]);
        let result = whole_ring(&boundary, &geometries, false).unwrap();
        assert_eq!(result[2]["reversed"], true);
        assert!(result
            .as_array()
            .unwrap()
            .iter()
            .all(|edge| edge.get("interval").is_none()));
    }

    #[test]
    fn whole_closed_hole_runs_opposite_to_the_outer_circle() {
        let geometries = BTreeMap::from([("circle".into(), circle(0.))]);
        let boundary = json!([{"entity":"circle"}]);
        let outer = whole_ring(&boundary, &geometries, false).unwrap();
        let hole = whole_ring(&boundary, &geometries, true).unwrap();
        assert_ne!(outer[0]["reversed"], true);
        assert_eq!(hole[0]["reversed"], true);
        assert_eq!(hole[0]["entity"], "circle");
        assert!(hole[0].get("interval").is_none());
    }

    #[test]
    fn whole_spline_boundaries_keep_the_existing_carrier_representation() {
        let geometries = BTreeMap::from([("spline".into(), json!({"kind":"nurbs"}))]);
        let boundary = json!([{"entity":"spline"}]);
        assert_eq!(whole_ring(&boundary, &geometries, false).unwrap(), boundary);
    }

    fn circle(x: f64) -> Value {
        json!({"kind":"circle","center":{"u":x,"v":0.},"radius":1.})
    }
    fn line(a: P, b: P) -> Value {
        json!({"kind":"line","start":{"u":a.0,"v":a.1},"end":{"u":b.0,"v":b.1}})
    }
    fn edge(id: &str, k: u64, n: u64) -> Value {
        json!({"entity":id,"fragment":{"index":k,"count":n}})
    }
    #[test]
    fn explicit_whole_fragments_keep_intervals_and_require_complete_cut_counts() {
        let curves = BTreeMap::from([("round".into(), circle(0.))]);
        let resolved = ring(&json!([edge("round", 0, 1)]), &curves).unwrap();
        assert_eq!(resolved[0]["interval"], json!([0., TAU]));
        let intersected = BTreeMap::from([
            ("round".into(), circle(0.)),
            ("across".into(), line((-2., 0.), (2., 0.))),
        ]);
        assert!(ring(&json!([edge("round", 0, 1)]), &intersected)
            .unwrap_err()
            .contains("the source divides this curve"));
        let square = BTreeMap::from([
            ("bottom".into(), line((0., 0.), (1., 0.))),
            ("right".into(), line((1., 0.), (1., 1.))),
            ("top".into(), line((1., 1.), (0., 1.))),
            ("left".into(), line((0., 1.), (0., 0.))),
        ]);
        let resolved = ring(
            &json!([
                edge("bottom", 0, 1),
                edge("right", 0, 1),
                edge("top", 0, 1),
                edge("left", 0, 1)
            ]),
            &square,
        )
        .unwrap();
        assert_eq!(resolved.as_array().unwrap().len(), 4);
        for edge in resolved.as_array().unwrap() {
            assert_eq!(edge["interval"], json!([0., 1.]));
        }
    }

    #[test]
    fn duplicate_reversed_carriers_preserve_cut_numbering() {
        let curves = BTreeMap::from([
            ("a".into(), line((0., 0.), (4., 0.))),
            ("b".into(), line((4., 0.), (0., 0.))),
            ("right".into(), line((2., 0.), (2., 2.))),
            ("top".into(), line((2., 2.), (0., 0.))),
        ]);
        // The duplicate selection runs backwards but names the same left half.
        let boundary = json!([edge("a", 0, 2), edge("b", 1, 2),
            {"entity":"right"}, {"entity":"top"}]);
        let resolved = ring(&boundary, &curves).unwrap();
        assert_eq!(resolved.as_array().unwrap().len(), 3);
        let mut mismatch = boundary;
        mismatch[1]["fragment"]["count"] = json!(3);
        assert!(ring(&mismatch, &curves)
            .unwrap_err()
            .contains("the source divides this curve"));
    }
    /// The rounding of these centers and radii puts each curve a hair inside its neighbor.
    #[test]
    fn a_curve_that_only_touches_cuts_once() {
        let round = |u: f64, v: f64, radius: f64| json!({"kind":"circle","center":{"u":u,"v":v},"radius":radius});
        let curves = BTreeMap::from([
            ("bottom".into(), line((0., 0.), (13.9, 0.))),
            ("right".into(), line((13.9, 0.), (13.9, 20.))),
            ("top".into(), line((13.9, 20.), (0., 20.))),
            ("left".into(), line((0., 20.), (0., 0.))),
            ("round".into(), round(8.100000000000001, 8., 5.8)),
        ]);
        let resolved = ring(
            &json!([
                edge("bottom", 0, 1),
                edge("right", 0, 2),
                edge("right", 1, 2),
                edge("top", 0, 1),
                edge("left", 0, 1)
            ]),
            &curves,
        )
        .unwrap();
        assert_eq!(resolved.as_array().unwrap().len(), 5);
        let cut = resolved[1]["interval"][1].as_f64().unwrap();
        assert!((cut - 0.4).abs() < 1e-7, "{cut}");
        assert_eq!(resolved[2]["interval"][0], resolved[1]["interval"][1]);

        let circles = BTreeMap::from([
            ("a".into(), round(0.1, 0., 3.8)),
            ("b".into(), round(10.799999999999999, 0., 6.9)),
        ]);
        assert!(ring(&json!([edge("a", 0, 1)]), &circles).is_ok());
    }
    /// A chord of half a thousandth of a millimeter is a crossing, not a touch.
    #[test]
    fn a_shallow_crossing_still_cuts_twice() {
        let circle = Curve::Round((0., 0.), 5., 0., TAU, true);
        let height = 5. - 1e-8;
        let points = intersections(Curve::Line((-9., height), (9., height)), circle).unwrap();
        assert_eq!(points.len(), 2);
        assert!(!near(points[0], points[1]));
    }
    #[test]
    fn sketch_points_do_not_poison_fragment_arrangements() {
        let mut curves = BTreeMap::from([("a".into(), circle(0.)), ("b".into(), circle(1.))]);
        let boundary = json!([edge("a", 1, 2), edge("b", 0, 2)]);
        let expected = ring(&boundary, &curves).unwrap();
        curves.insert(
            "p".into(),
            json!({"kind":"point", "position":{"u":7.,"v":9.}}),
        );
        assert_eq!(ring(&boundary, &curves).unwrap(), expected);
        assert!(ring(&json!([{"entity":"p"}]), &curves).is_err());
    }
    #[test]
    fn overlapping_circles_prove_lens_and_crescent() {
        let curves = BTreeMap::from([("a".into(), circle(0.)), ("b".into(), circle(1.))]);
        // First cut after zero is the upper intersection on both circles.
        for b in [0, 1] {
            let resolved = ring(&json!([edge("a", 1, 2), edge("b", b, 2)]), &curves).unwrap();
            assert_eq!(resolved.as_array().unwrap().len(), 2);
            assert!(resolved[0]["interval"][1].as_f64().unwrap() > TAU);
        }
    }
    fn arc(start: f64, end: f64) -> Value {
        json!({"kind":"arc","center":{"u":0.,"v":0.},"radius":10.,
            "start_angle":start.to_radians(),"end_angle":end.to_radians()})
    }
    fn sketch(curves: &[(&str, Value)]) -> BTreeMap<String, Value> {
        curves
            .iter()
            .map(|(id, curve)| ((*id).to_owned(), curve.clone()))
            .collect()
    }
    // A square of side 10 without its bottom side, plus the given curves.
    fn open_square(curves: &[(&str, Value)]) -> BTreeMap<String, Value> {
        let mut all = sketch(curves);
        all.insert("right".into(), line((10., 0.), (10., 10.)));
        all.insert("top".into(), line((10., 10.), (0., 10.)));
        all.insert("left".into(), line((0., 10.), (0., 0.)));
        all
    }
    fn close(bottom: &[(&str, u64, u64)]) -> Value {
        let mut edges: Vec<_> = bottom.iter().map(|(id, k, n)| edge(id, *k, *n)).collect();
        edges.extend(["right", "top", "left"].map(|id| edge(id, 0, 1)));
        json!(edges)
    }
    fn assert_coincident(boundary: &Value, curves: &BTreeMap<String, Value>, what: &str) {
        let error = ring(boundary, curves).unwrap_err();
        let expected = format!("coincident fragment {what} are not supported yet");
        assert!(error.contains(&expected), "{error}");
    }
    fn assert_intervals(resolved: &Value, expected: &[(f64, f64)]) {
        for (i, (from, to)) in expected.iter().enumerate() {
            let interval = &resolved[i]["interval"];
            assert!((interval[0].as_f64().unwrap() - from).abs() < 1e-9, "{i}");
            assert!((interval[1].as_f64().unwrap() - to).abs() < 1e-9, "{i}");
        }
    }

    #[test]
    fn a_partial_overlap_cuts_both_lines() {
        let curves = open_square(&[
            ("bottom", line((0., 0.), (10., 0.))),
            ("extra", line((4., 0.), (14., 0.))),
        ]);
        let resolved = ring(&close(&[("bottom", 0, 2), ("bottom", 1, 2)]), &curves).unwrap();
        assert_intervals(&resolved, &[(0., 0.4), (0.4, 1.)]);
        let resolved = ring(&close(&[("bottom", 0, 2), ("extra", 0, 2)]), &curves).unwrap();
        assert_intervals(&resolved, &[(0., 0.4), (0., 0.6)]);
        for count in [1, 3] {
            let boundary = close(&[("bottom", 0, count)]);
            assert_coincident(&boundary, &curves, "carriers");
        }
        let both = close(&[("bottom", 0, 2), ("bottom", 1, 2), ("extra", 0, 2)]);
        assert_eq!(ring(&both, &curves).unwrap().as_array().unwrap().len(), 5);
        let partial = json!([{"entity":"bottom"},{"entity":"extra"}]);
        assert_coincident(&partial, &curves, "carriers");
    }

    #[test]
    fn a_line_inside_another_cuts_only_the_outer_one() {
        let curves = open_square(&[
            ("bottom", line((0., 0.), (10., 0.))),
            ("inner", line((7., 0.), (3., 0.))),
        ]);
        let boundary = close(&[("bottom", 0, 3), ("inner", 0, 1), ("bottom", 2, 3)]);
        let resolved = ring(&boundary, &curves).unwrap();
        assert_intervals(&resolved, &[(0., 0.3), (0., 1.), (0.7, 1.)]);
        assert_eq!(resolved[1]["reversed"], true);
    }

    #[test]
    fn three_overlapping_lines_in_a_row_make_one_side() {
        let curves = open_square(&[
            ("a", line((0., 0.), (4., 0.))),
            ("b", line((3., 0.), (7., 0.))),
            ("c", line((6., 0.), (10., 0.))),
        ]);
        let pieces = [
            ("a", 0, 2),
            ("b", 0, 3),
            ("b", 1, 3),
            ("c", 0, 2),
            ("c", 1, 2),
        ];
        let resolved = ring(&close(&pieces), &curves).unwrap();
        assert_eq!(resolved.as_array().unwrap().len(), 8);
        let both = close(&[("a", 0, 2), ("a", 1, 2), ("b", 0, 3)]);
        assert!(ring(&both, &curves)
            .unwrap_err()
            .contains("not uniquely closed"));
    }

    #[test]
    fn overlaps_away_from_the_boundary_do_not_stop_it() {
        let mut curves = open_square(&[
            ("bottom", line((0., 0.), (10., 0.))),
            ("far", line((20., 20.), (30., 20.))),
            ("farther", line((25., 20.), (35., 20.))),
            ("round", arc(0., 90.)),
            ("again", arc(45., 135.)),
        ]);
        for id in ["round", "again"] {
            curves.get_mut(id).unwrap()["center"] = json!({"u":50.,"v":50.});
        }
        assert!(ring(&close(&[("bottom", 0, 1)]), &curves).is_ok());
    }

    #[test]
    fn lines_that_touch_end_to_end_keep_one_piece_each() {
        let curves = open_square(&[
            ("a", line((0., 0.), (5., 0.))),
            ("b", line((5., 0.), (10., 0.))),
        ]);
        let resolved = ring(&close(&[("a", 0, 1), ("b", 0, 1)]), &curves).unwrap();
        assert_intervals(&resolved, &[(0., 1.), (0., 1.)]);
    }

    #[test]
    fn arcs_on_one_circle_cut_each_other_across_angle_zero() {
        let at = |degrees: f64| {
            let angle = degrees.to_radians();
            (10. * angle.cos(), 10. * angle.sin())
        };
        let curves = sketch(&[
            ("a", arc(270., 90.)),
            ("b", arc(330., 120.)),
            ("chord", line(at(120.), at(270.))),
        ]);
        let boundary = json!([
            edge("a", 0, 2),
            edge("b", 0, 2),
            edge("b", 1, 2),
            {"entity":"chord"}
        ]);
        let resolved = ring(&boundary, &curves).unwrap();
        let radians = |a: f64, b: f64| (a.to_radians(), b.to_radians());
        assert_intervals(
            &resolved,
            &[
                radians(270., 330.),
                radians(330., 450.),
                radians(450., 480.),
            ],
        );
        assert_coincident(&json!([edge("a", 0, 3)]), &curves, "circles");
        let both = json!([edge("a", 1, 2), edge("b", 0, 2)]);
        assert!(ring(&both, &curves)
            .unwrap_err()
            .contains("not uniquely closed"));
    }

    #[test]
    fn an_arc_ending_at_the_seam_keeps_circle_piece_numbering() {
        let mut full = circle(0.);
        full["radius"] = json!(10.);
        let curves = sketch(&[("full", full), ("quarter", arc(270., 0.))]);
        let boundary = json!([edge("full", 0, 2), edge("quarter", 0, 1)]);
        let resolved = ring(&boundary, &curves).unwrap();
        assert_intervals(
            &resolved,
            &[(0., 270_f64.to_radians()), (270_f64.to_radians(), TAU)],
        );
    }

    #[test]
    fn identical_full_circles_have_no_cut_points() {
        let mut near_copy = circle(0.);
        near_copy["radius"] = json!(1. + EPS / 10.);
        let curves = sketch(&[("a", circle(0.)), ("b", near_copy)]);
        let resolved = ring(&json!([edge("a", 0, 1)]), &curves).unwrap();
        assert_eq!(resolved[0]["interval"], json!([0., TAU]));
        let both = json!([edge("a", 0, 1), edge("b", 0, 1)]);
        assert_eq!(ring(&both, &curves).unwrap().as_array().unwrap().len(), 1);
        // One circle is left, so as a hole it still runs against the outline.
        let whole = json!([{"entity":"a"},{"entity":"b"}]);
        assert_eq!(
            whole_ring(&whole, &curves, true).unwrap(),
            json!([{"entity":"a","reversed":true}])
        );
    }

    #[test]
    fn shared_arc_keeps_one_edge_and_complementary_arcs_close() {
        let curves = sketch(&[
            ("a", arc(0., 180.)),
            ("b", arc(90., 270.)),
            ("chord", line((0., 10.), (-10., 0.))),
        ]);
        let boundary = json!([edge("a", 1, 2), edge("b", 0, 2), {"entity":"chord"}]);
        assert_eq!(
            ring(&boundary, &curves).unwrap().as_array().unwrap().len(),
            2
        );
        let halves = sketch(&[("a", arc(0., 180.)), ("b", arc(180., 360.))]);
        let resolved = ring(&json!([{"entity":"a"},{"entity":"b"}]), &halves).unwrap();
        assert_eq!(resolved.as_array().unwrap().len(), 2);
        assert_eq!(resolved[0]["entity"], "a");
        assert_eq!(resolved[1]["entity"], "b");
        assert_eq!(resolved[1]["reversed"], false);
        let half = 180_f64.to_radians();
        assert_intervals(&resolved, &[(0., half), (half, TAU)]);
    }

    #[test]
    fn a_shared_arc_keeps_the_stated_direction_and_refuses_a_contradiction() {
        let curves = sketch(&[
            ("a", arc(0., 180.)),
            ("b", arc(90., 270.)),
            ("chord", line((0., 10.), (-10., 0.))),
        ]);
        let mut boundary = json!([edge("a", 1, 2), edge("b", 0, 2), {"entity":"chord"}]);
        boundary[1]["reversed"] = json!(true);
        let resolved = ring(&boundary, &curves).unwrap();
        assert_eq!(resolved.as_array().unwrap().len(), 2);
        assert_eq!(resolved[0]["entity"], "a");
        assert_eq!(resolved[0]["reversed"], true);
        assert_eq!(resolved[1]["reversed"], false);
        boundary[0]["reversed"] = json!(false);
        assert_eq!(
            ring(&boundary, &curves).unwrap_err(),
            "two picks of one stretch state opposite directions"
        );
        boundary[1]["reversed"] = json!("true");
        assert_eq!(
            ring(&boundary, &curves).unwrap_err(),
            "a fragment use direction is not stated"
        );
    }

    #[test]
    fn shared_line_directions_are_compared_along_the_geometry() {
        // `extra` runs from right to left, against `bottom`.
        let curves = open_square(&[
            ("bottom", line((0., 0.), (10., 0.))),
            ("extra", line((14., 0.), (4., 0.))),
        ]);
        let mut boundary = close(&[("bottom", 0, 2), ("bottom", 1, 2), ("extra", 1, 2)]);
        boundary[1]["reversed"] = json!(false);
        boundary[2]["reversed"] = json!(true);
        assert_eq!(
            ring(&boundary, &curves).unwrap().as_array().unwrap().len(),
            5
        );
        boundary[2]["reversed"] = json!(false);
        assert_eq!(
            ring(&boundary, &curves).unwrap_err(),
            "two picks of one stretch state opposite directions"
        );
    }

    #[test]
    fn shared_stretch_does_not_absorb_hole_boundaries() {
        let mut curves = open_square(&[
            ("bottom", line((0., 0.), (10., 0.))),
            ("extra", line((4., 0.), (14., 0.))),
        ]);
        for (id, x) in [("hole_a", 3.), ("hole_b", 7.)] {
            curves.insert(
                id.into(),
                json!({"kind":"circle", "center":{"u":x,"v":5.},"radius":1.}),
            );
        }
        let outer = close(&[("bottom", 0, 2), ("bottom", 1, 2), ("extra", 0, 2)]);
        assert_eq!(ring(&outer, &curves).unwrap().as_array().unwrap().len(), 5);
        for id in ["hole_a", "hole_b"] {
            let hole = ring(&json!([{"entity":id}]), &curves).unwrap();
            assert_eq!(hole.as_array().unwrap().len(), 1);
            assert_eq!(hole[0]["entity"], id);
        }
    }

    #[test]
    fn a_tangent_within_position_tolerance_supplies_one_cut() {
        let curves = BTreeMap::from([
            ("round".into(), circle(0.)),
            ("diameter".into(), line((-2., 0.), (2., 0.))),
            (
                "touch".into(),
                line((-2., 1. + EPS / 100.), (2., 1. + EPS / 100.)),
            ),
        ]);
        // Two diameter intersections and one tangent touch split the circle
        // into three fragments. The last fragment and diameter close a half disk.
        let boundary = json!([edge("round", 2, 3), edge("diameter", 1, 3)]);
        assert!(ring(&boundary, &curves).is_ok());
        let mut separated = curves.clone();
        separated.insert(
            "touch".into(),
            line((-2., 1. + EPS * 10.), (2., 1. + EPS * 10.)),
        );
        assert!(ring(&boundary, &separated)
            .unwrap_err()
            .contains("the source divides this curve"));
    }

    #[test]
    fn long_tangent_lines_do_not_lose_their_touch_to_cancellation() {
        let line = Curve::Line((-1e8, 1.), (1e8, 1.));
        let round = Curve::Round((0., 0.), 1., 0., TAU, true);
        let points = intersections(line, round).unwrap();
        assert!(points.iter().all(|p| near(*p, (0., 1.))));
        // A shallow secant is still two distinct intersections.
        let points = intersections(Curve::Line((-1e8, 0.5), (1e8, 0.5)), round).unwrap();
        assert_eq!(points.len(), 2);
        assert!(!near(points[0], points[1]));
    }

    #[test]
    fn tangent_fragment_intersections_keep_bounded_and_symmetric_proofs() {
        let round = Curve::Round((3., 4.), 2., 0., TAU, true);
        let tangent = Curve::Line((-5., 6.), (11., 6.));
        let forward = intersections(tangent, round).unwrap();
        assert_eq!(forward, intersections(round, tangent).unwrap());
        assert!(forward.iter().all(|p| near(*p, (3., 6.))));
        assert!(intersections(Curve::Line((0., 0.), (0., 0.)), round)
            .unwrap_err()
            .contains("zero length"));
        let bounded = Curve::Line((7., 6.), (11., 6.));
        assert!(intersections(bounded, round)
            .unwrap()
            .iter()
            .all(|p| bounded.parameter(*p).is_none()));
    }

    #[test]
    fn coincident_fragment_port_preserves_the_existing_no_cut_cases() {
        let base = Curve::Line((0., 0.), (4., 0.));
        for start in [4., 6., 4. - EPS / 2.] {
            assert!(intersections(base, Curve::Line((start, 0.), (8., 0.)))
                .unwrap()
                .is_empty());
        }
        assert!(intersections(Curve::Line((0., 0.), (0., 0.)), base).is_err());
    }

    #[test]
    fn coincident_fragment_port_keeps_distinct_carrier_retraces_refused() {
        let curves = BTreeMap::from([
            ("long".into(), line((0., 0.), (6., 0.))),
            ("short".into(), line((2., 0.), (6., 0.))),
            ("right".into(), line((6., 0.), (6., 2.))),
            ("top".into(), line((6., 2.), (2., 0.))),
        ]);
        // The whole of `long` runs further than `short`: the two name different paths.
        let reason = ring(
            &json!([{"entity":"long"}, edge("short", 0, 1),
                {"entity":"right"}, {"entity":"top"}]),
            &curves,
        )
        .unwrap_err();
        assert!(reason.contains("two picked pieces run along one stretch"));
        // The second piece of `long` is exactly `short`: one edge of the boundary.
        let shared = ring(
            &json!([edge("long", 1, 2), edge("short", 0, 1),
                {"entity":"right"}, {"entity":"top"}]),
            &curves,
        )
        .unwrap();
        let picked: Vec<_> = shared
            .as_array()
            .unwrap()
            .iter()
            .map(|edge| edge["entity"].as_str().unwrap())
            .collect();
        assert_eq!(picked, ["long", "right", "top"]);
    }

    #[test]
    fn a_line_over_part_of_a_longer_line_is_used_once() {
        let curves = open_square(&[
            ("bottom", line((0., 0.), (10., 0.))),
            ("part", line((10., 0.), (4., 0.))),
        ]);
        let boundary = json!([{"entity":"bottom"},{"entity":"part"},
            {"entity":"right"},{"entity":"top"},{"entity":"left"}]);
        let resolved = ring(&boundary, &curves).unwrap();
        assert_eq!(resolved.as_array().unwrap().len(), 5);
        assert_intervals(&resolved, &[(0., 0.4), (0.4, 1.)]);
    }

    #[test]
    fn two_lines_that_overlap_partly_make_one_side() {
        let curves = open_square(&[
            ("a", line((0., 0.), (6., 0.))),
            ("b", line((4., 0.), (10., 0.))),
        ]);
        let boundary = json!([{"entity":"a"},{"entity":"b"},
            {"entity":"right"},{"entity":"top"},{"entity":"left"}]);
        let resolved = ring(&boundary, &curves).unwrap();
        assert_eq!(resolved.as_array().unwrap().len(), 6);
    }

    #[test]
    fn two_equal_lines_are_used_once() {
        let curves = open_square(&[
            ("a", line((0., 0.), (10., 0.))),
            ("b", line((10., 0.), (0., 0.))),
        ]);
        let boundary = json!([{"entity":"a"},{"entity":"b"},
            {"entity":"right"},{"entity":"top"},{"entity":"left"}]);
        let resolved = ring(&boundary, &curves).unwrap();
        assert_eq!(resolved.as_array().unwrap().len(), 4);
    }

    #[test]
    fn equal_and_partly_shared_arcs_are_used_once() {
        let chord = line((-10., 0.), (10., 0.));
        for other in [arc(0., 180.), arc(90., 180.)] {
            let curves = sketch(&[("a", arc(0., 180.)), ("b", other), ("chord", chord.clone())]);
            let boundary = json!([{"entity":"a"},{"entity":"b"},{"entity":"chord"}]);
            let resolved = ring(&boundary, &curves).unwrap();
            let arcs = resolved
                .as_array()
                .unwrap()
                .iter()
                .filter(|edge| edge["entity"] != "chord");
            let turned: f64 = arcs
                .map(|edge| {
                    edge["interval"][1].as_f64().unwrap() - edge["interval"][0].as_f64().unwrap()
                })
                .sum();
            assert!((turned - std::f64::consts::PI).abs() < 1e-9);
        }
    }

    #[test]
    fn overlapping_pieces_with_a_gap_or_a_second_outline_are_refused() {
        let gap = open_square(&[
            ("a", line((0., 0.), (6., 0.))),
            ("b", line((4., 0.), (8., 0.))),
        ]);
        // A second rectangle hangs from the overlapping side: the picks bound two outlines.
        let two = open_square(&[
            ("a", line((0., 0.), (6., 0.))),
            ("b", line((4., 0.), (10., 0.))),
            ("down", line((0., 0.), (0., -5.))),
            ("under", line((0., -5.), (10., -5.))),
            ("up", line((10., -5.), (10., 0.))),
        ]);
        let outer = json!([{"entity":"a"},{"entity":"b"},
            {"entity":"right"},{"entity":"top"},{"entity":"left"}]);
        let mut divided = outer.clone();
        divided
            .as_array_mut()
            .unwrap()
            .extend(["down", "under", "up"].map(|id| json!({"entity":id})));
        for (boundary, curves) in [(&outer, &gap), (&divided, &two)] {
            let reason = ring(boundary, curves).unwrap_err();
            assert!(
                reason.contains("does not make one closed outline"),
                "{reason}"
            );
        }
    }

    #[test]
    fn rectangle_and_circle_on_right_edge() {
        let curves = BTreeMap::from([
            ("bottom".into(), line((-2., -2.), (0., -2.))),
            ("right".into(), line((0., -2.), (0., 2.))),
            ("top".into(), line((0., 2.), (-2., 2.))),
            ("left".into(), line((-2., 2.), (-2., -2.))),
            ("c".into(), circle(0.)),
        ]);
        let inside = json!([edge("right",0,3),edge("c",0,2),edge("right",2,3),{"entity":"top"},{"entity":"left"},{"entity":"bottom"}]);
        assert!(ring(&inside, &curves).is_ok());
        assert!(ring(&json!([edge("right", 1, 3), edge("c", 1, 2)]), &curves).is_ok());
        let err = ring(&json!([edge("right", 0, 2)]), &curves).unwrap_err();
        assert!(err.contains("the source divides this curve"));
    }
}

#[cfg(test)]
mod spline_tests {
    use super::*;

    fn line(a: P, b: P) -> Value {
        json!({"kind":"line","start":{"u":a.0,"v":a.1},"end":{"u":b.0,"v":b.1}})
    }
    fn spline(poles: &[P]) -> Value {
        let order = poles.len();
        let knots: Vec<f64> = (0..2 * order)
            .map(|i| f64::from(u8::from(i >= order)))
            .collect();
        json!({"kind":"nurbs","curve":{"degree":order - 1,"periodic":false,"knots":knots,
            "poles":{"kind":"polynomial","points":poles.iter()
                .map(|p| json!({"u":p.0,"v":p.1})).collect::<Vec<_>>()}}})
    }
    /// `v = 2u - u²` from (0, 0) to (2, 0), with its top at (1, 1). `u` is twice the parameter.
    fn hill() -> Value {
        spline(&[(0., 0.), (1., 2.), (2., 0.)])
    }
    fn sketch(curves: &[(&str, Value)]) -> BTreeMap<String, Value> {
        curves
            .iter()
            .map(|(id, curve)| ((*id).to_owned(), curve.clone()))
            .collect()
    }
    fn piece(id: &str, k: u64, n: u64) -> Value {
        json!({"entity":id,"fragment":{"index":k,"count":n}})
    }
    fn stated(id: &str, k: u64, n: u64, from: P, to: P) -> Value {
        json!({"entity":id,"fragment":{"index":k,"count":n,
            "ends":[{"u":from.0,"v":from.1},{"u":to.0,"v":to.1}]}})
    }
    fn assert_interval(row: &Value, from: f64, to: f64) {
        let at = |i: usize| row["interval"][i].as_f64().unwrap();
        assert!(
            (at(0) - from).abs() < 1e-9 && (at(1) - to).abs() < 1e-9,
            "{row}"
        );
    }

    #[test]
    fn pieces_of_a_spline_are_numbered_along_it() {
        // The level line cuts the hill at u = 0.5 and 1.5.
        let curves = sketch(&[("hill", hill()), ("level", line((-1., 0.75), (3., 0.75)))]);
        let cap = json!([piece("hill", 1, 3), piece("level", 1, 3)]);
        let resolved = ring(&cap, &curves).unwrap();
        assert_interval(&resolved[0], 0.25, 0.75);
        assert_interval(&resolved[1], 0.375, 0.625);
        for count in [2, 4] {
            let error = ring(&json!([piece("hill", 1, count)]), &curves).unwrap_err();
            assert!(error.contains("but 2 were found"), "{error}");
        }
    }

    #[test]
    fn a_tangent_refuses_only_pieces_without_stated_ends() {
        let curves = sketch(&[
            ("hill", hill()),
            ("base", line((0., 0.), (2., 0.))),
            ("top", line((-1., 1.), (3., 1.))),
        ]);
        let error = ring(&json!([piece("hill", 0, 1), piece("base", 0, 1)]), &curves).unwrap_err();
        assert!(
            error.contains("the point where they meet is not decided"),
            "{error}"
        );
        let whole = json!([
            stated("hill", 0, 1, (0., 0.), (2., 0.)),
            stated("base", 0, 1, (0., 0.), (2., 0.))
        ]);
        assert_eq!(ring(&whole, &curves).unwrap().as_array().unwrap().len(), 2);
    }

    #[test]
    fn stated_ends_move_to_the_point_where_the_spline_meets_the_curve() {
        // Each curve states the crossing at (1.5, 0.75) a little differently.
        let mut curves = sketch(&[
            ("hill", hill()),
            ("base", line((0., 0.), (2., 0.))),
            ("cut", line((1.5, -1.), (1.5, 2.))),
        ]);
        let u = 1.5 + 4e-6;
        let boundary = json!([
            stated("hill", 0, 2, (0., 0.), (u, 2. * u - u * u)),
            stated("cut", 1, 3, (1.5, 0.), (1.5, 0.75 - 5e-6)),
            stated("base", 0, 2, (0., 0.), (1.5, 0.))
        ]);
        let resolved = ring(&boundary, &curves).unwrap();
        assert_interval(&resolved[0], 0., 0.75);
        // A second crossing just as close leaves the stated ends alone, and they do not meet.
        curves.insert("near".into(), line((1.5 + 3e-5, -1.), (1.5 + 3e-5, 2.)));
        assert!(ring(&boundary, &curves)
            .unwrap_err()
            .contains("not uniquely closed"));
        // An end that is not on its curve stays refused.
        let off = json!([stated("hill", 0, 2, (0., 0.), (1.5, 0.76))]);
        assert!(ring(&off, &curves).unwrap_err().contains("do not lie on"));
    }

    #[test]
    fn a_curve_that_is_not_read_matters_only_when_it_can_cut() {
        let mut curves = sketch(&[
            ("a", line((0., 0.), (4., 0.))),
            ("b", line((4., 0.), (0., 3.))),
            ("c", line((0., 3.), (0., 0.))),
            ("other", json!({"kind":"nurbs"})),
        ]);
        let mut boundary = json!([
            stated("a", 0, 1, (0., 0.), (4., 0.)),
            {"entity":"b"},
            {"entity":"c"}
        ]);
        assert!(ring(&boundary, &curves).is_ok());
        boundary[0] = piece("a", 0, 1);
        assert!(ring(&boundary, &curves).is_err());
        curves.insert("other".into(), spline(&[(9., 9.), (10., 11.), (11., 9.)]));
        assert!(ring(&boundary, &curves).is_ok());
        assert!(ring(&json!([{"entity":"missing"}]), &curves).is_err());
    }

    #[test]
    fn a_piece_across_the_seam_of_a_closed_spline_is_two_parts() {
        // Symmetrical about u = 0, from its seam at (0, 0) to (0, 3) at the middle parameter.
        let drop = spline(&[(0., 0.), (6., 4.), (-6., 4.), (0., 0.)]);
        // v = 12 t (1 - t) is 2.25 at t = 0.25 and 0.75.
        let curves = sketch(&[("drop", drop), ("level", line((-9., 2.25), (9., 2.25)))]);
        for reversed in [None, Some(false), Some(true)] {
            let mut below = piece("drop", 1, 2);
            if let Some(reversed) = reversed {
                below["reversed"] = json!(reversed);
            }
            let resolved = ring(&json!([below, piece("level", 1, 3)]), &curves).unwrap();
            let rows = resolved.as_array().unwrap();
            assert_eq!(rows.len(), 3);
            let mut parts: Vec<_> = rows.iter().filter(|r| r["entity"] == "drop").collect();
            parts.sort_by(|a, b| {
                a["interval"][0]
                    .as_f64()
                    .unwrap()
                    .total_cmp(&b["interval"][0].as_f64().unwrap())
            });
            assert_interval(parts[0], 0., 0.25);
            assert_interval(parts[1], 0.75, 1.);
        }
        let above = ring(&json!([piece("drop", 0, 2), piece("level", 1, 3)]), &curves).unwrap();
        assert_interval(&above[0], 0.25, 0.75);
    }

    #[test]
    fn nesting_of_a_loop_with_a_spline_is_not_proved() {
        let curves = sketch(&[
            ("hill", hill()),
            ("base", line((0., 0.), (2., 0.))),
            (
                "round",
                json!({"kind":"circle","center":{"u":9.,"v":0.},"radius":1.}),
            ),
        ]);
        let boundary = json!([piece("hill", 0, 1), piece("base", 0, 1), {"entity":"round"}]);
        let error = loops(&boundary, &curves).unwrap_err();
        assert!(error.contains("is not proved for these curves"), "{error}");
    }
}

#[cfg(test)]
mod ellipse_tests {
    use super::*;
    fn ellipse(angle: f64, bounds: Option<[f64; 2]>) -> Value {
        let mut v = json!({"kind":"ellipse","center":{"u":17.,"v":-9.},
            "major_angle":angle,"major_radius":10.,"minor_radius":5.});
        if let Some(bounds) = bounds {
            v["bounds"] = json!(bounds);
        }
        v
    }
    fn line(a: P, b: P) -> Value {
        json!({"kind":"line","start":{"u":a.0,"v":a.1},"end":{"u":b.0,"v":b.1}})
    }
    #[test]
    fn rotated_ellipse_and_two_chords_preserve_both_seam_intervals() {
        let oval = ellipse(0.7, None);
        let Curve::Oval(e) = Curve::read(&oval).unwrap() else {
            panic!("ellipse")
        };
        let curves = BTreeMap::from([
            ("oval".into(), oval),
            (
                "upper".into(),
                line(e.world((-0.8, 0.6)), e.world((0.8, 0.6))),
            ),
            (
                "lower".into(),
                line(e.world((-0.8, -0.6)), e.world((0.8, -0.6))),
            ),
        ]);
        let boundary = json!([
            {"entity":"oval","fragment":{"index":3,"count":4}},
            {"entity":"upper"},
            {"entity":"oval","fragment":{"index":1,"count":4}},
            {"entity":"lower"}]);
        let resolved = ring(&boundary, &curves).unwrap();
        let edges = resolved.as_array().unwrap();
        assert_eq!(edges.len(), 4);
        let ranges: Vec<_> = edges
            .iter()
            .filter(|edge| edge["entity"] == "oval")
            .map(|edge| {
                (
                    edge["interval"][0].as_f64().unwrap(),
                    edge["interval"][1].as_f64().unwrap(),
                )
            })
            .collect();
        assert_eq!(ranges.len(), 2);
        let sweep: f64 = ranges.iter().map(|(a, b)| b - a).sum();
        assert!((sweep - 4. * 0.6_f64.asin()).abs() < 1e-12);
        assert!(ranges.iter().any(|(_, b)| *b > TAU));
        let mut missing = boundary.clone();
        missing[0]["fragment"]["count"] = json!(3);
        assert!(ring(&missing, &curves).is_err());
    }
    #[test]
    fn elliptical_arc_keeps_its_interval_and_closing_chord() {
        let oval = ellipse(0.3, Some([0., 4.]));
        let c = Curve::read(&oval).unwrap();
        let curves = BTreeMap::from([
            ("arc".into(), oval),
            ("chord".into(), line(c.at(4.), c.at(0.))),
        ]);
        let resolved = ring(&json!([{"entity":"arc"},{"entity":"chord"}]), &curves).unwrap();
        assert_eq!(resolved[0]["interval"], json!([0., 4.]));
        assert_eq!(resolved.as_array().unwrap().len(), 2);
    }
    #[test]
    fn translated_rotated_ellipses_keep_the_lens_intervals() {
        let left = ellipse(0.7, None);
        let Curve::Oval(e) = Curve::read(&left).unwrap() else {
            panic!("ellipse")
        };
        let mut right = left.clone();
        let center = e.world((1., 0.));
        right["center"] = json!({"u":center.0,"v":center.1});
        let curves = BTreeMap::from([("left".into(), left), ("right".into(), right)]);
        let boundary = json!([
            {"entity":"left","fragment":{"index":1,"count":2}},
            {"entity":"right","fragment":{"index":0,"count":2}}]);
        let resolved = ring(&boundary, &curves).unwrap();
        let edges = resolved.as_array().unwrap();
        assert_eq!(edges.len(), 2);
        for edge in edges {
            let start = edge["interval"][0].as_f64().unwrap();
            let end = edge["interval"][1].as_f64().unwrap();
            assert!((end - start - TAU / 3.).abs() < 1e-12);
        }
        let mut missing = boundary.clone();
        missing[0]["fragment"]["count"] = json!(3);
        assert!(ring(&missing, &curves).is_err());
        let c = Curve::read(&curves["left"]).unwrap();
        assert!(intersections(c, c)
            .unwrap_err()
            .contains("coincident ellipse"));
    }
    #[test]
    fn bounding_disks_prove_only_strictly_separated_conic_boundaries() {
        assert!(separated((0., 0.), (10., 5.), (20., 0.), (2., 2.)));
        assert!(separated((0., 0.), (10., 5.), (1., 0.), (2., 2.)));
        assert!(separated((0., 0.), (10., 5.), (1., 0.), (20., 20.)));
        assert!(!separated((0., 0.), (10., 5.), (12., 0.), (2., 2.)));
        assert!(!separated((0., 0.), (10., 5.), (0., 0.), (7., 7.)));
        assert!(!separated(
            (0., 0.),
            (10., 5.),
            (f64::MAX, f64::MAX),
            (2., 2.)
        ));
        let a = Curve::read(&ellipse(0.7, None)).unwrap();
        let far = Curve::Round((100., 100.), 1., 0., TAU, true);
        assert!(intersections(a, far).unwrap().is_empty());
        assert!(intersections(far, a).unwrap().is_empty());
    }
    #[test]
    fn identical_whole_ellipses_keep_one_edge_and_unequal_arcs_are_refused() {
        let curves = BTreeMap::from([
            ("first".into(), ellipse(0., None)),
            ("second".into(), ellipse(0., None)),
        ]);
        let resolved = ring(&json!([{"entity":"first"},{"entity":"second"}]), &curves).unwrap();
        assert_eq!(resolved, json!([{"entity":"first","interval":[0., TAU]}]));
        let overlapping = BTreeMap::from([
            ("first".into(), ellipse(0., None)),
            ("second".into(), ellipse(0., Some([0., 4.]))),
        ]);
        let boundary = json!([{"entity":"first","fragment":{"index":0,"count":1}}]);
        assert!(ring(&boundary, &overlapping)
            .unwrap_err()
            .contains("coincident ellipse"));
    }
    #[test]
    fn a_ring_meets_only_at_its_ends() {
        let line =
            |a: P, b: P| json!({"kind":"line","start":{"u":a.0,"v":a.1},"end":{"u":b.0,"v":b.1}});
        let arc = |c: P, r: f64, from: f64, to: f64| {
            json!({"kind":"arc","center":{"u":c.0,"v":c.1},"radius":r,
                "start_angle":from,"end_angle":to})
        };
        let check = |curves: Vec<Value>| {
            let named = curves.into_iter().enumerate();
            meets_only_at_ends(&named.map(|(i, curve)| (i.to_string(), curve)).collect())
        };
        let quarter = TAU / 4.;
        // A square with one rounded corner: both lines run into the arc without a corner.
        let rounded = |radius: f64| {
            vec![
                line((0., 0.), (10., 0.)),
                line((10., 0.), (10., 10. - radius)),
                arc((10. - radius, 10. - radius), radius, 0., quarter),
                line((10. - radius, 10.), (0., 10.)),
                line((0., 10.), (0., 0.)),
            ]
        };
        for radius in [0.1, 1. / 3., 3., 9.7] {
            check(rounded(radius)).unwrap();
        }
        // Two half circles make one ring.
        check(vec![
            arc((0., 0.), 5., 0., 2. * quarter),
            arc((0., 0.), 5., 2. * quarter, 4. * quarter),
        ])
        .unwrap();
        let bow_tie = [(0., 0.), (10., 10.), (0., 10.), (10., 0.), (0., 0.)];
        let sides = bow_tie.iter().zip(bow_tie.iter().skip(1));
        assert!(check(sides.map(|(a, b)| line(*a, *b)).collect()).is_err());
        // The arc bulges through the opposite side.
        assert!(check(vec![
            line((-5., 0.), (-5., 3.)),
            line((-5., 3.), (5., 3.)),
            line((5., 3.), (5., 0.)),
            arc((0., 0.), 5., 0., 2. * quarter),
        ])
        .is_err());
        // A corner that touches the middle of another side.
        assert!(check(vec![
            line((0., 0.), (10., 0.)),
            line((10., 0.), (5., 5.)),
            line((5., 5.), (5., 0.)),
        ])
        .is_err());
        // One line there and back, and a line without length.
        assert!(check(vec![line((0., 0.), (9., 0.)), line((9., 0.), (0., 0.))]).is_err());
        assert!(check(vec![line((1., 1.), (1., 1.))]).is_err());
    }
    #[test]
    fn crossed_rings_have_one_outline_of_their_outer_pieces() {
        // Radius 5 and centers 6 apart: the circles cross at u = 3, v = 4 and -4.
        let round = |u: f64| json!({"kind":"circle","center":{"u":u,"v":0.},"radius":5.});
        let curves = BTreeMap::from([("a".to_owned(), round(0.)), ("b".to_owned(), round(6.))]);
        let boundary = json!([{"entity":"a"},{"entity":"b"}]);
        let outline = crossed_outline(&boundary, &curves).unwrap();
        let pieces = outline.as_array().unwrap();
        assert_eq!(pieces.len(), 2);
        // The longer arc of each circle is on the outline. Half the shorter one is atan(4 / 3).
        for piece in pieces {
            let range = [0usize, 1].map(|end| piece["interval"][end].as_f64().unwrap());
            assert!((range[1] - range[0] - (TAU - 2. * 4f64.atan2(3.))).abs() < 1e-9);
        }
        // Apart, touching, and one inside the other.
        for (u, radius) in [(20., 5.), (10., 5.), (1., 2.)] {
            let other = json!({"kind":"circle","center":{"u":u,"v":0.},"radius":radius});
            let curves = BTreeMap::from([("a".to_owned(), round(0.)), ("b".to_owned(), other)]);
            assert!(crossed_outline(&boundary, &curves).is_err(), "{u}");
        }
    }

    #[test]
    fn unproved_ellipse_intersections_are_refused() {
        let a = Curve::read(&ellipse(0., None)).unwrap();
        let b = Curve::read(&ellipse(0.5, None)).unwrap();
        assert!(intersections(a, b)
            .unwrap_err()
            .contains("not supported yet"));
        let mut malformed = ellipse(0., Some([4., 0.]));
        assert!(Curve::read(&malformed).is_err());
        malformed["bounds"] = json!([0., TAU + 1.]);
        assert!(Curve::read(&malformed).is_err());
    }
}
