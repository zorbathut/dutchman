//! A point inside a round face whose surface the source states.
//!
//! The edges around a face often leave its surface open: two equal circles bound a cylinder, but
//! also a barrel. An input state that keeps the face's surface settles that. The point is given
//! only where the boundary leaves one possible face on that surface: a whole band between two
//! circles about its axis, a cone from its one circle to its tip, or the piece of a band between
//! two straight edges. Two circles on a torus, and one on a sphere, bound two pieces each, so
//! those faces give no point.
//!
//! Where the state also says which way each face runs along its edges ([`beside`]), the face
//! lies to the left of that way, seen from outside. The point then lies a short way from one
//! edge to that side, closer to it than to any other edge, so no edge runs between them.

use super::*;

/// The least distance, in millimeters, between the point and each circle around the face.
const CLEARANCE: f64 = 1e-3;

/// A surface of revolution about `axis`, by its radius at each height along it.
struct Round {
    origin: V3,
    axis: V3,
    shape: Shape,
}

enum Shape {
    /// The radius at height 0, and how much it grows per unit of height.
    Straight {
        radius: f64,
        growth: f64,
    },
    Sphere {
        radius: f64,
    },
}

impl Round {
    fn read(surface: &Value) -> Option<Self> {
        let length = |key: &str| number(surface.get(key)).filter(|v| v.is_finite());
        let (at, shape) = match surface.get("kind")?.as_str()? {
            "cylinder" => {
                let radius = length("radius").filter(|r| *r > NEAR)?;
                (
                    "origin",
                    Shape::Straight {
                        radius,
                        growth: 0.0,
                    },
                )
            }
            "cone" => {
                // An elliptical cone is not a surface of revolution.
                if surface.get("ratio").is_some() && length("ratio") != Some(1.0) {
                    return None;
                }
                let radius = length("radius").filter(|r| *r >= 0.0)?;
                let growth = length("half_angle")?.tan();
                if !growth.is_finite() || growth.abs() <= ANGLE {
                    return None;
                }
                ("origin", Shape::Straight { radius, growth })
            }
            "sphere" => {
                let radius = length("radius").filter(|r| *r > NEAR)?;
                ("center", Shape::Sphere { radius })
            }
            _ => return None,
        };
        Some(Self {
            origin: v3(surface.get(at))?,
            axis: v3(surface.get("axis")).and_then(unit)?,
            shape,
        })
    }

    fn radius(&self, height: f64) -> f64 {
        match self.shape {
            Shape::Straight { radius, growth } => radius + growth * height,
            Shape::Sphere { radius } => (radius * radius - height * height).max(0.0).sqrt(),
        }
    }

    /// The height of a cone's tip.
    fn tip(&self) -> Option<f64> {
        match self.shape {
            Shape::Straight { radius, growth } if growth != 0.0 => Some(-radius / growth),
            _ => None,
        }
    }

    /// The height of `point` along the axis, and its offset square to it.
    fn split(&self, point: V3) -> (f64, V3) {
        let from = sub(point, self.origin);
        let height = dot(from, self.axis);
        (height, sub(from, scale(self.axis, height)))
    }

    /// The height of `point` when it lies on the surface.
    fn on(&self, point: V3) -> Option<f64> {
        let (height, across) = self.split(point);
        ((norm(across) - self.radius(height)).abs() <= NEAR).then_some(height)
    }

    /// The height of a circle about the axis that lies on the surface.
    fn ring(&self, center: V3, radius: f64, axis: V3) -> Option<f64> {
        let (height, across) = self.split(center);
        (norm(across) <= NEAR
            && norm(cross(axis, self.axis)) <= ANGLE
            && radius > NEAR
            && (radius - self.radius(height)).abs() <= NEAR)
            .then_some(height)
    }
}

/// A point in the middle of `face`, which lies on `surface`. `None` when an edge is not on that
/// surface, or when the boundary does not leave exactly one face.
pub(super) fn point(face: &Boundary, surface: &Value) -> Option<V3> {
    let mut round = Round::read(surface)?;
    if let (Shape::Sphere { .. }, Some(Edge::Circle { axis, .. })) =
        (&round.shape, face.edges.first())
    {
        // A sphere is round about every axis; its circles say which one they share.
        round.axis = unit(*axis)?;
    }
    let mut heights: Vec<f64> = Vec::new();
    // Where each circle starts, and the middle of each arc, as offsets from the axis.
    let (mut circles, mut arcs) = (Vec::new(), Vec::new());
    let mut lines = Vec::new();
    for edge in &face.edges {
        match edge {
            Edge::Circle {
                start,
                center,
                radius,
                axis,
                ..
            } => {
                heights.push(round.ring(*center, *radius, *axis)?);
                circles.push(unit(round.split(*start).1)?);
            }
            Edge::Arc {
                mid,
                center,
                radius,
                axis,
                ..
            } => {
                heights.push(round.ring(*center, *radius, *axis)?);
                arcs.push(unit(round.split(*mid).1)?);
            }
            Edge::Line { start, end } => {
                // Three points of a straight edge on a round surface put all of it there.
                round.on(scale(add(*start, *end), 0.5))?;
                lines.push((round.on(*start)?, round.on(*end)?));
            }
        }
    }
    // A cone with one circle or arc runs to its tip.
    if heights.len() == 1 {
        heights.push(round.tip()?);
    }
    let [a, b] = heights.as_slice() else {
        return None;
    };
    let (low, high) = (a.min(*b), a.max(*b));
    if high - low <= 2.0 * CLEARANCE {
        return None;
    }
    let spans = |(from, to): &(f64, f64)| {
        (from.min(*to) - low).abs() <= NEAR && (from.max(*to) - high).abs() <= NEAR
    };
    if !lines.iter().all(spans) {
        return None;
    }
    let direction = match (circles.as_slice(), arcs.as_slice(), lines.len()) {
        // A whole band, with or without the seam some kernels draw across it. The point lies
        // across from where the first circle starts, away from that seam.
        ([first] | [first, _], [], 0 | 1) => scale(*first, -1.0),
        // One closed outline: two straight edges joined by arcs on the same side of the axis.
        ([], [first, rest @ ..], 2)
            if rest.iter().all(|other| dot(*first, *other) > 1.0 - ANGLE)
                && loops(&face.edges).is_ok_and(|rings| rings.len() == 1) =>
        {
            *first
        }
        _ => return None,
    };
    let height = (low + high) / 2.0;
    let found = add(
        round.origin,
        add(
            scale(round.axis, height),
            scale(direction, round.radius(height)),
        ),
    );
    found.iter().all(|v| v.is_finite()).then_some(found)
}

/// The whole cylinder `face` is when its boundary is exactly two whole circles, with no seam
/// between them, and the input state gives it the cylinder `surface` they lie on: a point on the
/// axis, the axis, the radius, and the heights of the two circles from that point.
pub(super) fn seamless_cylinder(
    face: &Boundary,
    surface: &Value,
) -> Option<(V3, V3, f64, (f64, f64))> {
    let round = Round::read(surface)?;
    let Shape::Straight { radius, growth } = round.shape else {
        return None;
    };
    // A cylinder's radius is the same at every height.
    if growth != 0.0 {
        return None;
    }
    let height = |edge: &Edge| match edge {
        Edge::Circle {
            center,
            radius,
            axis,
            ..
        } => round.ring(*center, *radius, *axis),
        _ => None,
    };
    let [first, second] = face.edges.as_slice() else {
        return None;
    };
    let (a, b) = (height(first)?, height(second)?);
    ((a - b).abs() > NEAR).then_some((round.origin, round.axis, radius, (a.min(b), a.max(b))))
}

/// A surface with a nearest point and an outward normal in closed form.
struct Form {
    origin: V3,
    axis: V3,
    kind: Kind,
}

enum Kind {
    Cylinder { radius: f64 },
    Cone { radius: f64, growth: f64 },
    Sphere { radius: f64 },
    Torus { major: f64, minor: f64 },
}

impl Form {
    fn read(surface: &Value) -> Option<Self> {
        let length = |key: &str| number(surface.get(key)).filter(|v| v.is_finite());
        let (at, kind) = match surface.get("kind")?.as_str()? {
            "cylinder" => {
                let radius = length("radius").filter(|r| *r > NEAR)?;
                ("origin", Kind::Cylinder { radius })
            }
            "cone" => {
                if surface.get("ratio").is_some() && length("ratio") != Some(1.0) {
                    return None;
                }
                let radius = length("radius").filter(|r| *r >= 0.0)?;
                let growth = length("half_angle")?.tan();
                if !growth.is_finite() {
                    return None;
                }
                ("origin", Kind::Cone { radius, growth })
            }
            // A negative radius turns the surface's own normal inward.
            "sphere" => {
                let radius = length("radius").filter(|r| r.abs() > NEAR)?;
                ("center", Kind::Sphere { radius })
            }
            "torus" => {
                // The other parameter frame turns the normal in a way not read here.
                if surface.get("parameter_frame").is_some() {
                    return None;
                }
                let major = length("major_radius")?;
                let minor = length("minor_radius")?.abs();
                // A tube that reaches the axis crosses itself.
                if minor <= NEAR || major - minor <= NEAR {
                    return None;
                }
                ("center", Kind::Torus { major, minor })
            }
            _ => return None,
        };
        Some(Self {
            origin: v3(surface.get(at))?,
            axis: v3(surface.get("axis")).and_then(unit)?,
            kind,
        })
    }

    /// The point of the surface at `p`, the surface's own normal there, and the radius of its
    /// tightest bend there.
    fn foot(&self, p: V3) -> Option<(V3, V3, f64)> {
        let from = sub(p, self.origin);
        let height = dot(from, self.axis);
        let level = add(self.origin, scale(self.axis, height));
        let out = || unit(sub(from, scale(self.axis, height)));
        Some(match self.kind {
            Kind::Cylinder { radius } => {
                let out = out()?;
                (add(level, scale(out, radius)), out, radius)
            }
            Kind::Cone { radius, growth } => {
                let out = out()?;
                let wide = radius + growth * height;
                if wide <= NEAR {
                    return None;
                }
                let normal = unit(sub(out, scale(self.axis, growth)))?;
                (add(level, scale(out, wide)), normal, wide)
            }
            Kind::Sphere { radius } => {
                let out = unit(from)?;
                let normal = scale(out, radius.signum());
                (
                    add(self.origin, scale(out, radius.abs())),
                    normal,
                    radius.abs(),
                )
            }
            Kind::Torus { major, minor } => {
                let middle = add(self.origin, scale(out()?, major));
                let out = unit(sub(p, middle))?;
                let bend = minor.min(major - minor);
                (add(middle, scale(out, minor)), out, bend)
            }
        })
    }
}

/// The point `part` of the way along `edge`, and the way the edge runs there.
fn along(edge: &Edge, part: f64) -> Option<(V3, V3)> {
    let (start, center, axis, turn) = match edge {
        Edge::Line { start, end } => {
            let way = sub(*end, *start);
            return Some((add(*start, scale(way, part)), unit(way)?));
        }
        Edge::Arc {
            start,
            center,
            axis,
            ..
        } => (*start, *center, *axis, edge_sweep(edge)),
        Edge::Circle {
            start,
            center,
            axis,
            ..
        } => (*start, *center, *axis, TAU),
    };
    let from = sub(start, center);
    let angle = turn * part;
    let spoke = add(
        scale(from, angle.cos()),
        scale(cross(axis, from), angle.sin()),
    );
    Some((add(center, spoke), unit(cross(axis, spoke))?))
}

/// How far `p` is from `edge`.
fn gap(p: V3, edge: &Edge) -> f64 {
    let (center, radius, axis) = match edge {
        Edge::Line { start, end } => {
            let way = sub(*end, *start);
            let part =
                (dot(sub(p, *start), way) / dot(way, way).max(f64::MIN_POSITIVE)).clamp(0.0, 1.0);
            return norm(sub(p, add(*start, scale(way, part))));
        }
        Edge::Arc {
            center,
            radius,
            axis,
            ..
        }
        | Edge::Circle {
            center,
            radius,
            axis,
            ..
        } => (*center, *radius, *axis),
    };
    let from = sub(p, center);
    let off = dot(from, axis);
    let flat = sub(from, scale(axis, off));
    if let Edge::Arc { start, end, .. } = edge {
        let turned = signed_angle(sub(*start, center), flat, axis).rem_euclid(TAU);
        if turned > edge_sweep(edge) {
            return norm(sub(p, *start)).min(norm(sub(p, *end)));
        }
    }
    (norm(flat) - radius).hypot(off)
}

/// A point inside the one face `value` selects, found from the side of an edge the face lies
/// on. `None` when the state does not say that side or the surface, or no point is clear.
pub(super) fn beside(feature: &Value, value: &Value, ctx: &Context) -> Result<Option<V3>, String> {
    let Some(row) = super::super::faces::historical_carrier(ctx, feature, Some(value)) else {
        return Ok(None);
    };
    let (Some(form), Some(uses), Some(reversed)) = (
        row.get("surface").and_then(Form::read),
        row.get("coedges").and_then(Value::as_array),
        row.get("reversed").and_then(Value::as_bool),
    ) else {
        return Ok(None);
    };
    let Some(state) = value
        .get("state")
        .and_then(Value::as_str)
        .and_then(|id| ctx.row("feature_input_topologies", id))
    else {
        return Ok(None);
    };
    let state = ctx.whole(state);
    let Some(id) = value.pointer("/faces/0") else {
        return Ok(None);
    };
    // The same rows, in the same order, as the boundary read for this face.
    let names: Vec<&str> = state
        .get("edge_geometry")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|row| {
            row.get("faces")
                .and_then(Value::as_array)
                .is_some_and(|faces| faces.contains(id))
        })
        .filter_map(|row| row.get("edge")?.as_str())
        .collect();
    let faces = boundaries(feature, value, ctx)?;
    let [face] = faces.as_slice() else {
        return Ok(None);
    };
    if names.len() != face.edges.len() {
        return Ok(None);
    }
    // An edge off the stated surface means the surface is not the face's.
    let on_surface = face.edges.iter().all(|edge| {
        [0.0, 0.25, 0.5, 0.75, 1.0].iter().all(|part| {
            along(edge, *part).is_some_and(|(p, _)| {
                // The tip of a cone has no radius to measure from.
                form.foot(p)
                    .is_none_or(|(foot, _, _)| norm(sub(foot, p)) <= CLEARANCE)
            })
        })
    });
    if !on_surface {
        return Ok(None);
    }
    let mut best: Option<(f64, V3)> = None;
    for (index, (name, edge)) in names.iter().zip(&face.edges).enumerate() {
        let mut used = uses
            .iter()
            .filter(|used| used.get("edge").and_then(Value::as_str) == Some(*name));
        // A seam runs both ways and has the face on both sides.
        let (Some(used), None) = (used.next(), used.next()) else {
            continue;
        };
        let Some(backward) = used.get("reversed").and_then(Value::as_bool) else {
            continue;
        };
        let turn = match edge {
            Edge::Line { .. } => f64::INFINITY,
            Edge::Arc { radius, .. } | Edge::Circle { radius, .. } => *radius,
        };
        for part in [0.5, 0.25, 0.75] {
            let Some((p, way)) = along(edge, part) else {
                continue;
            };
            let Some((_, normal, bend)) = form.foot(p) else {
                continue;
            };
            let outward = scale(normal, if reversed { -1.0 } else { 1.0 });
            let way = scale(way, if backward { -1.0 } else { 1.0 });
            let Some(inward) = unit(cross(outward, way)) else {
                continue;
            };
            let room = face
                .edges
                .iter()
                .enumerate()
                .filter(|(other, _)| *other != index)
                .map(|(_, other)| gap(p, other))
                .fold(f64::INFINITY, f64::min);
            let step = (room / 2.0).min(bend / 4.0).min(turn / 4.0);
            let Some((point, _, _)) = form.foot(add(p, scale(inward, step))) else {
                continue;
            };
            let clear = face
                .edges
                .iter()
                .map(|other| gap(point, other))
                .fold(f64::INFINITY, f64::min);
            if clear >= step / 2.0
                && clear > CLEARANCE
                && point.iter().all(|v| v.is_finite())
                && best.is_none_or(|(most, _)| clear > most)
            {
                best = Some((clear, point));
            }
        }
    }
    Ok(best.map(|(_, point)| point))
}
