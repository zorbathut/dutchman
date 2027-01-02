//! Extrudes of a face of the model as it was earlier in the timeline.
//!
//! CADIR gives such a profile as faces of the feature's own input topology. It carries no
//! surface for them, but it keeps the sampled geometry of every edge that bounds a selected
//! face (its ends, the point halfway along its carrier and the tangent there), and each
//! edge's faces. So the face is rebuilt from its boundary:
//!
//! - Every edge must be a straight line, a circular arc, a full circle, or a piece of an
//!   ellipse, all in one plane.
//!   The plane comes from the boundary's points, never from the final model.
//! - The edges must chain into closed loops. Loops inside loops are holes, as SolidCraft's
//!   own profile rule has them.
//! - The loops become a sketch on that plane, and the extrude takes every profile of it.
//!
//! The sketch's side is not known from the boundary alone: the extrude runs along the face's
//! outward normal, which only the body knows. Mapping assumes a side ([`Proof`]); once
//! SolidCraft has replayed the history before the extrude, [`prove`] finds the face among the
//! rebuilt ones (same plane, same area, every boundary edge on it) and either confirms the
//! side or says the sketch has to be mirrored ([`Proof::sketch`]). A face it cannot find
//! exactly once refuses the extrude.
//!
//! A planar hole entry with circular boundary edges uses the same source plane and
//! complete-boundary replay proof, without creating a profile sketch. Its placement must
//! lie within the filled face; the proven outward normal signs an unsigned drilling axis.

use serde_json::{json, Value};

use super::first_face::{first_plane, rectangle, Curve, Depth, Region, Sheet, Stop};
use super::sketch::{cross, dot, number, synthesized, unit, v3, V3};
use super::Context;
use crate::verify::{Replay, ReplayedEdge, ReplayedFace};

pub(crate) mod carried;
mod ellipse;
pub(super) mod moved_cylinder;
mod stated;

/// Most faces one profile may select, and edges all of them may have.
const FACES: usize = 64;
const EDGES: usize = 4096;
/// How far apart, in millimeters, two positions may be and still be the same.
const NEAR: f64 = crate::tolerances::FACE_POSITION_MM;
/// How far from square or parallel two unit directions may be.
const ANGLE: f64 = crate::tolerances::FACE_DIRECTION;
const TAU: f64 = std::f64::consts::TAU;

/// One boundary edge of a face, as its samples describe it.
#[derive(Clone, Debug)]
pub(super) enum Edge {
    Line {
        start: V3,
        end: V3,
    },
    /// A circular arc from `start` through `mid` to `end`; `axis` is the normal about which
    /// that order runs counter-clockwise.
    Arc {
        start: V3,
        mid: V3,
        end: V3,
        center: V3,
        radius: f64,
        axis: V3,
    },
    Circle {
        start: V3,
        mid: V3,
        center: V3,
        radius: f64,
        axis: V3,
    },
    Ellipse(ellipse::Ellipse),
}

impl Edge {
    fn ends(&self) -> (V3, V3) {
        match self {
            Edge::Line { start, end } | Edge::Arc { start, end, .. } => (*start, *end),
            Edge::Circle { start, .. } => (*start, *start),
            Edge::Ellipse(piece) => (piece.start, piece.end),
        }
    }

    /// The edge's length.
    fn length(&self) -> f64 {
        match self {
            Edge::Line { start, end } => norm(sub(*end, *start)),
            Edge::Arc {
                start,
                mid,
                end,
                center,
                radius,
                axis,
            } => {
                let sweep = |a: V3, b: V3| signed_angle(sub(a, *center), sub(b, *center), *axis);
                let first = sweep(*start, *mid).abs();
                let second = sweep(*mid, *end).abs();
                radius * (first + second)
            }
            Edge::Circle { radius, .. } => TAU * radius,
            Edge::Ellipse(piece) => piece.length(),
        }
    }
}

/// Compare complete ordered boundaries, allowing a cyclic start and reversed traversal.
pub(super) fn same_outline(a: &[Edge], b: &[Edge]) -> bool {
    let equal = |a: &Edge, b: &Edge| {
        let (a0, a1) = a.ends();
        let (b0, b1) = b.ends();
        // Keep the original polygon cap's endpoint tolerance.
        let near = |a: V3, b: V3| dot(sub(a, b), sub(a, b)) < 1e-16;
        let ends = (near(a0, b0) && near(a1, b1)) || (near(a0, b1) && near(a1, b0));
        match (a, b) {
            (Edge::Line { .. }, Edge::Line { .. }) => ends,
            (
                Edge::Arc {
                    center: ac,
                    radius: ar,
                    mid: am,
                    ..
                },
                Edge::Arc {
                    center: bc,
                    radius: br,
                    mid: bm,
                    ..
                },
            ) => ends && close(*ac, *bc) && (ar - br).abs() < NEAR && close(*am, *bm),
            (
                Edge::Circle {
                    center: ac,
                    radius: ar,
                    axis: aa,
                    ..
                },
                Edge::Circle {
                    center: bc,
                    radius: br,
                    axis: ba,
                    ..
                },
            ) => close(*ac, *bc) && (ar - br).abs() < NEAR && dot(*aa, *ba).abs() > 1.0 - ANGLE,
            (Edge::Ellipse(a), Edge::Ellipse(b)) => a.same(b),
            _ => false,
        }
    };
    let (Ok(ar), Ok(br)) = (loops(a), loops(b)) else {
        return false;
    };
    let ([ar], [br]) = (ar.as_slice(), br.as_slice()) else {
        return false;
    };
    let n = br.len();
    if ar.len() != n || n == 0 {
        return false;
    }
    let matches = |offset: usize, reverse: bool| {
        ar.iter().enumerate().all(|(i, &(ai, _))| {
            let j = if reverse { n - i } else { i };
            br.get((offset + j) % n)
                .and_then(|&(bi, _)| a.get(ai).zip(b.get(bi)))
                .is_some_and(|(a, b)| equal(a, b))
        })
    };
    (0..n).any(|offset| matches(offset, false) || matches(offset, true))
}

/// A supported final-topology edge, expressed with the same samples as face picks.
pub(super) fn resolved_edge(edge_row: &Value, ctx: &Context) -> Result<Edge, String> {
    let geometry = edge_row
        .pointer("/carrier/curve")
        .and_then(Value::as_str)
        .and_then(|id| ctx.row("curves", id))
        .and_then(|row| row.pointer("/geometry/value"))
        .ok_or("its face's curve is missing")?;
    let kind = geometry
        .get("kind")
        .and_then(Value::as_str)
        .unwrap_or("unresolved");
    let vertex = |end: &str| {
        edge_row
            .get("ends")
            .and_then(|ends| ends.get(end))
            .and_then(Value::as_str)
            .and_then(|id| ctx.row("vertices", id))
            .and_then(|row| row.get("point"))
            .and_then(Value::as_str)
            .and_then(|id| ctx.row("points", id))
            .and_then(|row| v3(row.get("position")))
    };
    if kind == "line" {
        let start = vertex("start").ok_or(BAD)?;
        let end = vertex("end").ok_or(BAD)?;
        return Ok(Edge::Line { start, end });
    }
    if kind != "circle" {
        return Err(format!(
            "a hole referring to a face with an edge of curve kind {kind} is not mapped yet"
        ));
    }
    let center = v3(geometry.get("center")).ok_or(BAD)?;
    let axis = v3(geometry.get("axis")).and_then(unit).ok_or(BAD)?;
    let x = v3(geometry.get("ref_direction"))
        .and_then(unit)
        .ok_or("a circular edge of its face has no start direction")?;
    let y = cross(axis, x);
    let radius = geometry
        .get("radius")
        .and_then(Value::as_f64)
        .filter(|radius| *radius > NEAR)
        .ok_or(BAD)?;
    let range = edge_row
        .pointer("/carrier/param_range")
        .and_then(Value::as_array)
        .ok_or(BAD)?;
    let a = range.first().and_then(Value::as_f64).ok_or(BAD)?;
    let b = range.get(1).and_then(Value::as_f64).ok_or(BAD)?;
    if !a.is_finite() || !b.is_finite() || (b - a).abs() > TAU + ANGLE {
        return Err(BAD.to_owned());
    }
    let at = |t: f64| {
        let radial = add(scale(x, t.cos()), scale(y, t.sin()));
        add(center, scale(radial, radius))
    };
    if vertex("start").is_some_and(|p| !close(p, at(a)))
        || vertex("end").is_some_and(|p| !close(p, at(b)))
    {
        return Err("its circular edge ends do not agree with its carrier".to_owned());
    }
    let mid = (a + b) / 2.0;
    let tangent = add(scale(x, -mid.sin()), scale(y, mid.cos()));
    let vector = |p: V3| json!({"x": p[0], "y": p[1], "z": p[2]});
    edge(&json!({"start": vector(at(a)), "end": vector(at(b)),
        "interior": vector(at(mid)), "tangent": vector(tangent)}))
}

/// Whether any edge of an outline is curved.
pub(super) fn is_curved(edges: &[Edge]) -> bool {
    edges.iter().any(|edge| !matches!(edge, Edge::Line { .. }))
}

/// The outline as a polygon inscribed in it. Matching uses the exact edges, and
/// [`outline_contains`] corrects the chords.
pub(super) fn outline_points(edges: &[Edge], normal: V3, u: V3, v: V3) -> Result<Vec<V3>, String> {
    let face = outline(edges);
    let origin = edges.first().ok_or(BAD)?.ends().0;
    let rings = planar_rings(&face, origin, normal, u, v)?;
    let [ring] = rings.as_slice() else {
        return Err("a face with several outer boundaries is not mapped yet".to_owned());
    };
    Ok(ring
        .iter()
        .map(|p| add(origin, add(scale(u, p[0]), scale(v, p[1]))))
        .collect())
}

/// The area the outline encloses, with its arcs as short chords.
pub(super) fn outline_area(edges: &[Edge], normal: V3, u: V3, v: V3) -> Result<f64, String> {
    let points = outline_points(edges, normal, u, v)?;
    let twice: f64 = points
        .iter()
        .zip(points.iter().cycle().skip(1))
        .map(|(a, b)| dot(cross(*a, *b), normal))
        .sum();
    Ok((twice / 2.0).abs())
}

/// A point well inside the outline, clear of its exact curves.
pub(super) fn outline_interior(edges: &[Edge], normal: V3) -> Result<V3, String> {
    let origin = edges.first().ok_or(BAD)?.ends().0;
    planar_point_with_clearance(&outline(edges), origin, normal, true)
}

fn outline(edges: &[Edge]) -> Boundary {
    Boundary {
        source_id: None,
        edges: edges.to_vec(),
        area: 0.0,
    }
}

/// Whether `point`, on the face's plane, is inside its exact outline. `corners` are the
/// [`outline_points`] of the same edges: each of their chords cuts a sliver off its circle,
/// and a point in a sliver is on the other side of the outline than the polygon says.
pub(super) fn outline_contains(edges: &[Edge], corners: &[V3], u: V3, v: V3, point: V3) -> bool {
    let flat = |p: V3| [dot(p, u), dot(p, v)];
    let polygon: Vec<[f64; 2]> = corners.iter().map(|p| flat(*p)).collect();
    let p = flat(point);
    let side = |a: [f64; 2], b: [f64; 2], p: [f64; 2]| {
        (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])
    };
    let mut within = inside(&polygon, p);
    for edge in edges {
        match edge {
            Edge::Line { .. } => {}
            Edge::Circle { center, radius, .. } => {
                let c = flat(*center);
                return (p[0] - c[0]).hypot(p[1] - c[1]) < *radius;
            }
            Edge::Arc {
                start,
                center,
                radius,
                axis,
                ..
            } => {
                let c = flat(*center);
                if (p[0] - c[0]).hypot(p[1] - c[1]) >= *radius {
                    continue;
                }
                let (x, sweep) = (sub(*start, *center), edge_sweep(edge));
                let y = cross(*axis, x);
                let at = |k: u32| {
                    let turn = sweep * f64::from(k) / f64::from(ARC_STEPS);
                    let radial = add(scale(x, turn.cos()), scale(y, turn.sin()));
                    flat(add(*center, radial))
                };
                for k in 0..ARC_STEPS {
                    let (a, b) = (at(k), at(k + 1));
                    if side(a, b, p) * side(a, b, c) < 0.0 {
                        within = !within;
                    }
                }
            }
            Edge::Ellipse(piece) => {
                if !piece.encloses(point) {
                    continue;
                }
                let c = flat(piece.center);
                let along = piece.points();
                for (a, b) in along.iter().zip(along.iter().skip(1)) {
                    if side(flat(*a), flat(*b), p) * side(flat(*a), flat(*b), c) < 0.0 {
                        within = !within;
                    }
                }
            }
        }
    }
    within
}

/// Holes on faces with circular boundaries extend what maps only within the current release
/// window; older targets keep their original geometry with a named blocker.
pub(super) fn circular_boundary_supported(ctx: &Context) -> Result<(), String> {
    let minimum: crate::SolidCraftVersion = "0.40.0".parse()?;
    if ctx.target_version < minimum {
        return Err(format!(
            "holes on planar faces with circular boundaries need SolidCraft {minimum} or newer \
             (target SolidCraft {})",
            ctx.target_version
        ));
    }
    Ok(())
}

/// The boundary of one selected face.
#[derive(Clone, Debug)]
struct Boundary {
    source_id: Option<String>,
    edges: Vec<Edge>,
    /// The area of the face: its loops with holes taken away.
    area: f64,
}

/// What the replay has to confirm about a mapped face profile.
#[derive(Clone, Debug)]
pub(crate) struct Proof {
    /// The id of the sketch feature written for a profile; unused for a hole entry.
    pub(crate) sketch: u64,
    name: String,
    origin: V3,
    x: V3,
    y: V3,
    faces: Vec<Boundary>,
    /// A hole entry instead of a generated profile sketch: its provisional drilling
    /// direction and whether the source gave that direction a sign.
    entry: Option<(V3, bool)>,
    placements: Vec<V3>,
    cylindrical_terminal: bool,
    /// Face transforms keep their original refusal if proof fails and need no profile sketch.
    pub(crate) transform_refusal: Option<&'static str>,
    /// The start offset to write when the sketch is mirrored, for an extrude that starts at a
    /// plane: the plane stays where it is while the direction offsets are measured in turns.
    pub(crate) mirrored_start: Option<f64>,
    /// An extrude whose travel was read toward a fixed end: it turns when the sketch mirrors.
    pub(crate) world_side: bool,
    /// Through-next needs a bijection with every face of the replayed input.
    input_faces: Vec<Proof>,
    pub(crate) inferred_target: bool,
    pub(crate) inferred_body: bool,
    pub(crate) inferred_point_side: bool,
    /// The entry of a stepped hole that starts on a datum: only confirmed, never written.
    pub(crate) datum_entry: bool,
    /// Faces known only by their planes, to find on the replayed input ([`carried`]).
    pub(crate) carried: Option<carried::Carried>,
}

/// Maps the faces `value` selects (a `historical_faces` profile) of `feature` to a sketch of
/// their boundary, left in `ctx` for the history, and returns its key in `ctx.sketches` and
/// the profile selection.
///
/// `section` is the position of a loft section the faces are, when they are one: such a section
/// is one face with one outer loop (a loft section with several loops, or a hole, is not
/// proven), and its sketch is kept apart from the other sections' of the same feature.
pub(super) fn map(
    feature: &Value,
    value: &Value,
    ctx: &mut Context,
    section: Option<usize>,
) -> Result<(String, Value), String> {
    let mut faces = boundaries(feature, value, ctx)?;
    // Faces of two bodies name their common edges apart, so a hole they surround together
    // shows in neither face's loops.
    if meet_along_an_edge(&faces) {
        return Err(
            "its selected faces meet along an edge that each of them lists on its own, so \
             which loops they surround together isn't known; this is not supported yet"
                .to_owned(),
        );
    }
    if section.is_some() {
        let [face] = faces.as_slice() else {
            return Err("a loft section of several faces is not mapped yet".to_owned());
        };
        if loops(&face.edges)?.len() != 1 {
            return Err(
                "a loft section that is a face with a hole is not mapped yet: whether the \
                 inner loop is a hole in the lofted shape is not known"
                    .to_owned(),
            );
        }
    }
    let points: Vec<V3> = faces
        .iter()
        .flat_map(|face| &face.edges)
        .flat_map(|edge| {
            let (start, end) = edge.ends();
            let mid = match edge {
                Edge::Line { start, end } => scale(add(*start, *end), 0.5),
                Edge::Arc { mid, .. } | Edge::Circle { mid, .. } => *mid,
                Edge::Ellipse(piece) => piece.mid,
            };
            [start, mid, end]
        })
        .collect();
    let (origin, normal) = plane(&faces, &points)?;
    let helper = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]
        .into_iter()
        .min_by(|a, b| dot(*a, normal).abs().total_cmp(&dot(*b, normal).abs()))
        .ok_or("its face has no plane")?;
    let x = unit(cross(helper, normal)).ok_or("its face has no plane")?;
    let y = unit(cross(normal, x)).ok_or("its face has no plane")?;
    for face in &mut faces {
        face.area = area(face, origin, x, y)?;
    }
    let id = ctx.id();
    let name = format!("Face Sketch{id}");
    let proof = Proof {
        sketch: id,
        name,
        origin,
        x,
        y,
        faces,
        entry: None,
        placements: Vec::new(),
        cylindrical_terminal: false,
        transform_refusal: None,
        mirrored_start: None,
        world_side: false,
        input_faces: Vec::new(),
        inferred_target: false,
        inferred_body: false,
        inferred_point_side: false,
        datum_entry: false,
        carried: None,
    };
    let (sketch, mapped) = proof.sketch(false)?;
    let key = format!(
        "historical-face:{}{}",
        feature.get("id").and_then(Value::as_str).unwrap_or("?"),
        section.map_or(String::new(), |section| format!(":{section}"))
    );
    let profiles = selection(&proof.faces, proof.origin, proof.x, proof.y, &mapped)?;
    ctx.sketches.insert(key.clone(), mapped);
    ctx.extra.push(sketch);
    ctx.blends.push(super::blend::Pending {
        feature: 0,
        outcome: 0,
        subject: String::new(),
        edges: Vec::new(),
        named_edges: Vec::new(),
        carriers: Vec::new(),
        angle_chamfer: false,
        offset_chamfer: false,
        curvature: false,
        square_faces: false,
        unequal: None,
        face: Some(proof),
        extra: None,
        trimmed: false,
        path: false,
        chain: false,
    });
    Ok((key, profiles))
}

impl Proof {
    /// The sketch feature of the boundary and the sketch as later features see it, on the side
    /// the face's normal `origin → x × y` points to, or the other one when `mirrored`.
    pub(crate) fn sketch(&self, mirrored: bool) -> Result<(Value, super::sketch::Mapped), String> {
        let y = if mirrored {
            scale(self.y, -1.0)
        } else {
            self.y
        };
        let normal = unit(cross(self.x, y)).ok_or("its face has no plane")?;
        let mut entities = Vec::new();
        for (k, edge) in self.faces.iter().flat_map(|face| &face.edges).enumerate() {
            let at = |p: V3| {
                let d = sub(p, self.origin);
                json!({"u": dot(d, self.x), "v": dot(d, y)})
            };
            let geometry = match edge {
                Edge::Line { start, end } => {
                    json!({"kind": "line", "start": at(*start), "end": at(*end)})
                }
                Edge::Circle { center, radius, .. } => {
                    json!({"kind": "circle", "center": at(*center), "radius": radius})
                }
                Edge::Arc {
                    start,
                    end,
                    center,
                    radius,
                    axis,
                    ..
                } => {
                    let angle = |p: V3| {
                        let d = sub(p, *center);
                        dot(d, y).atan2(dot(d, self.x))
                    };
                    // Counter-clockwise on this sketch's side runs from the start to the end
                    // when the arc turns about the same way as the sketch normal.
                    let (from, to) = if dot(*axis, normal) > 0.0 {
                        (*start, *end)
                    } else {
                        (*end, *start)
                    };
                    let start = angle(from);
                    let end = angle(to);
                    let end = if end < start { end + TAU } else { end };
                    json!({
                        "kind": "arc",
                        "center": at(*center),
                        "radius": radius,
                        "start_angle": start,
                        "end_angle": end,
                    })
                }
                Edge::Ellipse(piece) => piece.entity(at, self.x, y),
            };
            entities.push(json!({
                "id": format!("face-edge-{k}"),
                "construction": false,
                "geometry": geometry,
            }));
        }
        synthesized(self.sketch, &self.name, (self.origin, self.x, y), &entities)
    }
}

/// The least and greatest of `at` over the boundary of the face mapped last by [`map`] (every
/// sampled end and midpoint of its edges, and the whole carrier disk of a full circle). `at`
/// must measure along a unit direction, as the circle's bound adds its radius to it.
pub(super) fn bounds_by(ctx: &Context, at: impl Fn(V3) -> f64) -> Option<(f64, f64)> {
    let proof = ctx.blends.last()?.face.as_ref()?;
    let mut low = f64::INFINITY;
    let mut high = f64::NEG_INFINITY;
    let mut take = |value: f64| {
        low = low.min(value);
        high = high.max(value);
    };
    for edge in proof.faces.iter().flat_map(|face| &face.edges) {
        match edge {
            Edge::Line { start, end } => {
                take(at(*start));
                take(at(*end));
            }
            Edge::Arc {
                start, mid, end, ..
            } => {
                take(at(*start));
                take(at(*mid));
                take(at(*end));
            }
            Edge::Circle { center, radius, .. } => {
                // The carrier disk bounds a circle, whatever its direction.
                for sign in [-1.0, 1.0] {
                    let probe = at(*center) + sign * radius;
                    take(probe);
                }
            }
            Edge::Ellipse(piece) => piece.points().into_iter().for_each(|p| take(at(p))),
        }
    }
    (low.is_finite() && high.is_finite()).then_some((low, high))
}

/// One point on each face `value` selects, from the boundary samples of its input topology:
/// inside a planar face (clear of its edges and its holes), on the middle of a cylindrical one,
/// and on the middle of another round face whose surface the state gives ([`stated`]).
/// Faces of any other surface, and boundaries that are not lines, arcs and circles, are refused.
pub(super) fn interior_points(
    feature: &Value,
    value: &Value,
    ctx: &Context,
) -> Result<Vec<V3>, String> {
    points_on(feature, value, ctx, false)
}

/// A point inside the planar face `id` of the input topology `state`, more than `reach` from each
/// of its edges, and the unit normal that points from it into the body. The body must be closed
/// with all faces planar and straight-edged, nothing of it may lie beyond the face's plane, and
/// every face beside it must be square to it. Then a wall of another thickness behind this face
/// is the common shell with its inner face offset.
pub(super) fn wall_point(
    feature: &Value,
    state: &str,
    id: &str,
    ctx: &Context,
    reach: f64,
) -> Result<(V3, V3), String> {
    const SHAPE: &str = "faces with their own shell thickness are supported only on a body whose \
                         faces are all planar with straight edges";
    let read = |face: &Value| boundaries(feature, &json!({"state": state, "faces": [face]}), ctx);
    let own = read(&json!(id))?;
    let row = ctx.row("feature_input_topologies", state).ok_or(BAD)?;
    let row = ctx.whole(row);
    let members = row
        .get("faces")
        .and_then(Value::as_array)
        .filter(|faces| faces.len() <= FACES)
        .ok_or("its input body has more faces than the face limit")?;
    let edges = row
        .get("edge_geometry")
        .and_then(Value::as_array)
        .ok_or(NO_EDGE_GEOMETRY)?;
    let mut beside: Vec<&Value> = Vec::new();
    for edge in edges {
        let pair = edge
            .get("faces")
            .and_then(Value::as_array)
            .map(Vec::as_slice);
        let Some([a, b]) = pair else {
            return Err(SHAPE.to_owned());
        };
        if a == b || !members.contains(a) || !members.contains(b) {
            return Err(SHAPE.to_owned());
        }
        for (face, other) in [(a, b), (b, a)] {
            if face.as_str() == Some(id) {
                beside.push(other);
            }
        }
    }
    let [face] = own.as_slice() else {
        return Err(BAD.to_owned());
    };
    let (origin, normal) = plane(&own, &samples(face)).map_err(|_| SHAPE)?;
    let (mut low, mut high) = (0.0_f64, 0.0_f64);
    for member in members {
        let other = read(member)?;
        let [boundary] = other.as_slice() else {
            return Err(BAD.to_owned());
        };
        if !boundary
            .edges
            .iter()
            .all(|edge| matches!(edge, Edge::Line { .. }))
        {
            return Err(SHAPE.to_owned());
        }
        let points = samples(boundary);
        let (_, across) = plane(&other, &points).map_err(|_| SHAPE)?;
        if beside.contains(&member) && dot(across, normal).abs() > ANGLE {
            return Err(
                "a face with its own shell thickness that meets a neighbor at another than a \
                 right angle is not supported yet"
                    .to_owned(),
            );
        }
        for point in points {
            let beyond = dot(sub(point, origin), normal);
            low = low.min(beyond);
            high = high.max(beyond);
        }
    }
    let inward = if high <= NEAR && low < -NEAR {
        scale(normal, -1.0)
    } else if low >= -NEAR && high > NEAR {
        normal
    } else {
        return Err(
            "a face with its own shell thickness that is not on the outside of its body is not \
             supported yet"
                .to_owned(),
        );
    };
    let point = point_in(face, true, true)?;
    let clear = face.edges.iter().all(|edge| {
        let (start, end) = edge.ends();
        let along = sub(end, start);
        let at = (dot(sub(point, start), along) / dot(along, along)).clamp(0.0, 1.0);
        norm(sub(point, add(start, scale(along, at)))) > reach + NEAR
    });
    if !clear {
        return Err(
            "a face with its own shell thickness is too narrow to pick its wall".to_owned(),
        );
    }
    Ok((point, inward))
}

/// Like [`interior_points`], but every face must be planar.
pub(super) fn planar_points(
    feature: &Value,
    value: &Value,
    ctx: &Context,
) -> Result<Vec<V3>, String> {
    points_on(feature, value, ctx, true)
}

/// Preserve the planar pick, or pick one whole periodic cylinder. A full cylinder's
/// two rims prove its carrier without an artificial parameter seam in the source.
pub(super) fn transform_points(
    feature: &Value,
    value: &Value,
    ctx: &Context,
) -> Result<Vec<V3>, String> {
    if let Ok(points) = planar_points(feature, value, ctx) {
        return Ok(points);
    }
    let faces = boundaries(feature, value, ctx)?;
    let [face] = faces.as_slice() else {
        return Err("transforming several faces is not supported yet".into());
    };
    let cylinder = cylinder_carrier(face, false)?;
    if !cylinder.curved.iter().all(|c| c.3) {
        return Err("transforming part of a cylinder is not supported yet".into());
    }
    Ok(vec![cylinder_pick(cylinder)?])
}

/// Queue a complete-boundary replay proof for a single planar or whole cylindrical face edit.
pub(super) fn transform_proof(
    feature: &Value,
    value: &Value,
    ctx: &mut Context,
    refusal: &'static str,
) -> Result<(), String> {
    let mut faces = boundaries(feature, value, ctx)?;
    let (Some(face), true) = (faces.pop(), faces.is_empty()) else {
        return Err("transforming several faces is not supported yet".into());
    };
    let mut proof = stored_proof(face)?;
    proof.transform_refusal = Some(refusal);
    let normal = unit(cross(proof.x, proof.y)).ok_or("its face has no plane")?;
    ctx.blends.push(
        EntryFace {
            point: proof.origin,
            normal,
            rings: Vec::new(),
            sagitta: 0.0,
            proof,
        }
        .existing(),
    );
    Ok(())
}

/// What finds one stored planar or whole cylindrical face on the rebuilt bodies by its complete
/// boundary.
fn stored_proof(mut face: Boundary) -> Result<Proof, String> {
    let (origin, normal, cylindrical) = match plane(std::slice::from_ref(&face), &samples(&face)) {
        Ok((origin, normal)) => (origin, normal, false),
        Err(_) => {
            let cylinder = cylinder_carrier(&face, false)?;
            if !cylinder.curved.iter().all(|c| c.3) {
                return Err("transforming part of a cylinder is not supported yet".into());
            }
            let center = cylinder.origin;
            let axis = cylinder.axis;
            let area = std::f64::consts::TAU * cylinder.radius * (cylinder.high - cylinder.low);
            let origin = cylinder_pick(cylinder)?;
            let delta = sub(origin, center);
            let normal = unit(sub(delta, scale(axis, dot(delta, axis))))
                .ok_or("its cylindrical face has no radial direction")?;
            face.area = area;
            (origin, normal, true)
        }
    };
    let helper = if normal[0].abs() < 0.9 {
        [1.0, 0.0, 0.0]
    } else {
        [0.0, 1.0, 0.0]
    };
    let x = unit(cross(helper, normal)).ok_or("its face has no plane")?;
    let y = cross(normal, x);
    if !cylindrical {
        face.area = area(&face, origin, x, y)?;
    }
    Ok(Proof {
        sketch: 0,
        name: String::new(),
        origin,
        x,
        y,
        faces: vec![face],
        entry: None,
        placements: Vec::new(),
        cylindrical_terminal: cylindrical,
        transform_refusal: None,
        mirrored_start: None,
        world_side: false,
        input_faces: Vec::new(),
        inferred_target: false,
        inferred_body: false,
        inferred_point_side: false,
        datum_entry: false,
        carried: None,
    })
}

fn points_on(
    feature: &Value,
    value: &Value,
    ctx: &Context,
    planar_only: bool,
) -> Result<Vec<V3>, String> {
    let state = value.get("state").cloned().unwrap_or(Value::Null);
    let ids = value
        .get("faces")
        .and_then(Value::as_array)
        .filter(|ids| !ids.is_empty() && ids.len() <= FACES)
        .ok_or("its face selection is empty or exceeds the face limit")?;
    let mut points = Vec::new();
    for id in ids {
        let one = json!({"state": state, "faces": [id]});
        let faces = boundaries(feature, &one, ctx)?;
        let [face] = faces.as_slice() else {
            return Err(BAD.to_owned());
        };
        let surface = super::faces::historical_carrier(ctx, feature, Some(&one))
            .and_then(|row| row.get("surface"));
        let kind = surface.and_then(|surface| surface.get("kind")?.as_str());
        let mut add_point = || -> Result<(), String> {
            points.push(point_in(
                face,
                planar_only,
                planar_only && ctx.target_version >= crate::SolidCraftVersion::V0_45_0,
            )?);
            Ok(())
        };
        let found = if matches!(kind, Some("cone" | "sphere" | "torus")) {
            // One circle around such a face is flat, but the face is not.
            Err(if planar_only {
                MOVE_NOT_FLAT
            } else {
                NOT_ROUND
            }
            .to_owned())
        } else {
            add_point()
        };
        match (found, surface) {
            (Err(why), Some(surface)) if why == NOT_ROUND => {
                points.push(stated::point(face, surface).ok_or(why)?);
            }
            (found, _) => found?,
        }
    }
    Ok(points)
}

/// The one plane every face `value` selects lies on, as a point on the first face and the
/// plane's unit normal (its side is not known from the boundaries). Faces that do not all lie
/// on one plane are refused.
pub(super) fn coplanar_faces(
    feature: &Value,
    value: &Value,
    ctx: &Context,
) -> Result<(V3, V3), String> {
    let ids = value
        .get("faces")
        .and_then(Value::as_array)
        .filter(|ids| !ids.is_empty() && ids.len() <= FACES)
        .ok_or("its face selection is empty or exceeds the face limit")?;
    let mut faces = Vec::new();
    let mut total = 0usize;
    for (index, id) in ids.iter().enumerate() {
        if ids.iter().take(index).any(|previous| previous == id) {
            return Err("its splitting face is selected more than once".to_owned());
        }
        // Tool faces may meet at an edge. Read each boundary independently so the
        // disjoint-profile rule for extrusions does not reject adjacent coplanar tools.
        let one = json!({"state": value.get("state"), "faces": [id]});
        let boundary = boundaries(feature, &one, ctx)?;
        let [face] = boundary.as_slice() else {
            return Err(BAD.to_owned());
        };
        total = total.saturating_add(face.edges.len());
        if total > EDGES {
            return Err("its faces have more boundary edges than the face limit".to_owned());
        }
        plane(&boundary, &samples(face))?;
        faces.extend(boundary);
    }
    let points: Vec<V3> = faces.iter().flat_map(samples).collect();
    plane(&faces, &points).map_err(|_| "its faces are not planar together".to_owned())
}

/// A point inside the one planar face `value` selects, clear of its edges and its holes, and
/// the unit normal of its plane, from the boundary samples of its input topology.
pub(super) fn planar_face(
    feature: &Value,
    value: &Value,
    ctx: &Context,
) -> Result<(V3, V3), String> {
    let faces = boundaries(feature, value, ctx)?;
    let [face] = faces.as_slice() else {
        return Err("a selection without exactly one face is not supported yet".to_owned());
    };
    let (origin, normal) = plane(std::slice::from_ref(face), &samples(face))
        .map_err(|_| "an extrude face that is not planar is not supported yet".to_owned())?;
    Ok((planar_point(face, origin, normal)?, normal))
}

const STOP: &str = "a to-shape sweep ending on multiple faces, or without a unique first target face, is not supported yet";

/// Where a sweep that ends on one of several faces takes those faces from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Reach {
    /// The faces the source names as its end.
    Named,
    /// Every face of the input: the sweep ends at the first one it meets.
    Next {
        /// It removes material, so where it meets no face it changes nothing.
        cut: bool,
    },
}

/// Reduce a target set to the one face the sweep ends at: the face that all sampled profile
/// rays hit first, or the one the whole swept region ends at, as [`next_coverage`] and
/// [`cut_end`] prove it. The caller must also demand a matching source result after replay.
pub(super) fn sweep_target(
    feature: &Value,
    value: &Value,
    ctx: &Context,
    origins: &[V3],
    travel: V3,
    reach: Reach,
) -> Result<(Value, EntryFace), String> {
    let ids = value
        .get("faces")
        .and_then(Value::as_array)
        .filter(|v| v.len() <= FACES)
        .ok_or(STOP)?;
    let (candidates, walls, index) = match reach {
        Reach::Named => {
            let mut candidates = Vec::new();
            for id in ids {
                let one = json!({"state": value.get("state"), "faces": [id], "native": value.get("native")});
                let face = match entry_face(feature, &one, ctx, true) {
                    Err(why) if why.starts_with(NOT_FLAT) => {
                        return Err(format!(
                            "an extrude ending on several faces, one of them not planar, is not \
                             supported yet{}",
                            why.trim_start_matches(NOT_FLAT)
                        ))
                    }
                    face => face?.ok_or(STOP)?,
                };
                candidates.push((one, face));
            }
            let index = first_hit(&candidates, origins, travel)?.0;
            (candidates, Vec::new(), index)
        }
        Reach::Next { cut } => {
            let (candidates, walls) = input_set(feature, value, ids, ctx)?;
            let index = if cut {
                let (sweep, region) = cut_region(origins, travel).ok_or(STOP)?;
                cut_end(&candidates, &walls, &sweep, &region)?.0
            } else {
                let (index, distance) = first_hit(&candidates, origins, travel)?;
                next_coverage(&candidates, &walls, index, origins, travel, distance)?;
                index
            };
            (candidates, walls, index)
        }
    };
    let input_faces = if reach == Reach::Named {
        Vec::new()
    } else {
        input_proofs(&candidates, walls)
    };
    let (value, mut face) = candidates.into_iter().nth(index).ok_or(STOP)?;
    face.proof.input_faces = input_faces;
    Ok((value, face))
}

/// The one face every ray from `origins` along `travel` meets first, and how far away it is.
fn first_hit(
    candidates: &[(Value, EntryFace)],
    origins: &[V3],
    travel: V3,
) -> Result<(usize, f64), String> {
    let mut chosen = None;
    let mut distance: Option<f64> = None;
    for &origin in origins {
        let mut first: Option<(usize, f64)> = None;
        for (index, (_, face)) in candidates.iter().enumerate() {
            let along = dot(face.normal, travel);
            if along.abs() <= ANGLE {
                continue;
            }
            let t = dot(sub(face.point, origin), face.normal) / along;
            if !t.is_finite() || t <= NEAR {
                continue;
            }
            let hit = add(origin, scale(travel, t));
            let d = sub(hit, face.proof.origin);
            let p = [dot(d, face.proof.x), dot(d, face.proof.y)];
            let boundary = face.sagitta == 0.0
                && face.rings.iter().any(|ring| {
                    (0..ring.len()).any(|i| match (ring.get(i), ring.get((i + 1) % ring.len())) {
                        (Some(a), Some(b)) => segment_distance(p, *a, *b) <= NEAR,
                        _ => false,
                    })
                });
            if !face.contains(hit) && !boundary {
                continue;
            }
            if let Some((_, old)) = first {
                if (t - old).abs() <= NEAR {
                    return Err(STOP.to_owned());
                }
                if t > old {
                    continue;
                }
            }
            first = Some((index, t));
        }
        let (index, t) = first.ok_or(STOP)?;
        if chosen.is_some_and(|old| old != index)
            || distance.is_some_and(|old| (old - t).abs() > NEAR)
        {
            return Err(STOP.to_owned());
        }
        chosen.get_or_insert(index);
        // Compare every ray to the first hit, so small adjacent differences
        // cannot accumulate into a slanted termination across a dense profile.
        distance.get_or_insert(t);
    }
    Ok((chosen.ok_or(STOP)?, distance.ok_or(STOP)?))
}

/// The flat faces of an input, each with the selection that picks it.
type Flats = Vec<(Value, EntryFace)>;
/// The cylinders of an input.
type Rounds = Vec<(Proof, Cylinder)>;

/// Every face of a feature's input, which `ids` lists.
fn input_set(
    feature: &Value,
    value: &Value,
    ids: &[Value],
    ctx: &Context,
) -> Result<(Flats, Rounds), String> {
    let mut flats = Vec::new();
    let mut rounds = Vec::new();
    for id in ids {
        let one =
            json!({"state": value.get("state"), "faces": [id], "native": value.get("native")});
        match input_face(feature, &one, ctx)? {
            InputFace::Flat(face) => flats.push((one, face)),
            InputFace::Round(proof, cylinder) => rounds.push((proof, cylinder)),
        }
    }
    Ok((flats, rounds))
}

/// What the replay has to find again before the feature: every face of its input.
fn input_proofs(flats: &[(Value, EntryFace)], rounds: Rounds) -> Vec<Proof> {
    flats
        .iter()
        .map(|(_, face)| face.proof.clone())
        .chain(rounds.into_iter().map(|(proof, _)| proof))
        .collect()
}

/// The start plane and swept region of a cut whose profile `origins` enclose, corner by corner.
fn cut_region(origins: &[V3], travel: V3) -> Option<(Sweep, Region)> {
    let origin = *origins.first()?;
    let x = unit(sub(*origins.get(1)?, origin))?;
    let sweep = Sweep {
        origin,
        x,
        y: cross(travel, x),
        travel,
    };
    // NaN must refuse too.
    if !origins
        .iter()
        .all(|point| sweep.height(*point).abs() <= NEAR)
    {
        return None;
    }
    let outline = origins
        .iter()
        .zip(origins.iter().cycle().skip(1))
        .map(|(start, end)| Curve::Line {
            start: sweep.flat(*start),
            end: sweep.flat(*end),
        })
        .collect();
    Some((sweep, Region::Cut(outline)))
}

/// The flat face that ends a cut of `region`, its distance from the start plane, and whether
/// a face of the body lies farther than that. The end comes first wherever the body lies
/// ahead; where nothing does, the cut takes nothing away.
fn cut_end(
    flats: &[(Value, EntryFace)],
    rounds: &[(Proof, Cylinder)],
    sweep: &Sweep,
    region: &Region,
) -> Result<(usize, f64, bool), String> {
    let mut sheets = Vec::new();
    let mut ends = Vec::new();
    for (index, (_, face)) in flats.iter().enumerate() {
        if let Some(sheet) = sweep.flat_sheet(face)? {
            if let Depth::Flat(at) = sheet.depth {
                ends.push((at, index));
            }
            sheets.push(sheet);
        }
    }
    sheets.extend(
        rounds
            .iter()
            .filter_map(|(_, wall)| sweep.round_sheet(wall)),
    );
    let end = first_plane(region, &sheets).map_err(|stop| {
        let why = match stop {
            Stop::Several => "flat faces at different depths come first in different parts of it",
            Stop::Slanted => "a slanted face comes first in part of it",
            Stop::Curved => "a curved face comes first in part of it",
            Stop::Hole => "the end face has a hole there, where the cut would run on",
            Stop::Open | Stop::Nothing => "no face lies ahead of the sketch there",
            Stop::Unread => "the body or the sketch has too many edges there to compare",
        };
        format!("a cut that ends at the next face is not supported yet when no single flat face ends its whole region: {why}")
    })?;
    let (_, index) = ends
        .into_iter()
        .min_by(|a, b| (a.0 - end).abs().total_cmp(&(b.0 - end).abs()))
        .ok_or("the end face of its cut is not found")?;
    let past = sheets.iter().any(|sheet| {
        let (Depth::Flat(at) | Depth::Slanted(at) | Depth::Curved(at)) = sheet.depth;
        at > end + NEAR
    });
    Ok((index, end, past))
}

/// A face of the body before a feature: flat, or a cylinder with the proof that finds it again.
enum InputFace {
    Flat(EntryFace),
    Round(Proof, Cylinder),
}

fn input_face(feature: &Value, one: &Value, ctx: &Context) -> Result<InputFace, String> {
    let kind = super::faces::historical_surface(ctx, feature, Some(one));
    let curved = || {
        format!(
            "a through-next extrude is not supported yet when its input has a curved face other \
             than a plane or a plain round wall{}",
            surface_named(kind)
        )
    };
    let faces = boundaries(feature, one, ctx)?;
    let [face] = faces.as_slice() else {
        return Err("a selection without exactly one face is not supported yet".to_owned());
    };
    if plane(&faces, &samples(face)).is_err() {
        // A part of a torus can be bounded like a cylinder, so a named kind decides.
        if kind.is_some_and(|kind| kind != "cylinder") {
            return Err(curved());
        }
        let cylinder = cylinder_carrier(face, false).map_err(|_| curved())?;
        let proof = cylinder_proof(face.clone(), &cylinder).map_err(|_| curved())?;
        return Ok(InputFace::Round(proof, cylinder));
    }
    entry_face(feature, one, ctx, true)?
        .map(InputFace::Flat)
        .ok_or_else(curved)
}

/// The replay proof of a cylindrical face, which is found by its carrier and its rims.
fn wall_proof(origin: V3, face: Boundary) -> Proof {
    Proof {
        sketch: 0,
        name: String::new(),
        origin,
        x: [1.0, 0.0, 0.0],
        y: [0.0, 1.0, 0.0],
        faces: vec![face],
        entry: None,
        placements: Vec::new(),
        cylindrical_terminal: true,
        transform_refusal: None,
        mirrored_start: None,
        world_side: false,
        input_faces: Vec::new(),
        inferred_target: false,
        inferred_body: false,
        inferred_point_side: false,
        datum_entry: false,
        carried: None,
    }
}

/// The replay proof of a plain round wall: a whole cylinder between two circles, or the part
/// of one between two equal arcs and two straight edges, as on a rounded corner. Only those
/// have a known area.
fn cylinder_proof(mut face: Boundary, cylinder: &Cylinder) -> Result<Proof, String> {
    let turning = face
        .edges
        .iter()
        .filter(|edge| !matches!(edge, Edge::Line { .. }))
        .count();
    let whole = cylinder.curved.iter().all(|curve| curve.3);
    if turning != 2 || (!whole && face.edges.len() != turning + 2) {
        return Err(NOT_ROUND.to_owned());
    }
    let (mut below, mut above) = (0.0, 0.0);
    for edge in &face.edges {
        let (center, turn) = match edge {
            Edge::Line { .. } => continue,
            Edge::Arc { center, .. } => (*center, edge_sweep(edge).abs()),
            Edge::Circle { center, .. } => (*center, TAU),
            Edge::Ellipse(_) => return Err(NOT_ROUND.to_owned()),
        };
        let along = dot(sub(center, cylinder.origin), cylinder.axis);
        if (along - cylinder.low).abs() <= NEAR {
            below += turn;
        } else if (along - cylinder.high).abs() <= NEAR {
            above += turn;
        } else {
            return Err(NOT_ROUND.to_owned());
        }
    }
    if (below - above).abs() > TURN_SLACK || below <= ANGLE || below > TAU + ANGLE {
        return Err(NOT_ROUND.to_owned());
    }
    face.area = cylinder.radius * below * (cylinder.high - cylinder.low);
    Ok(wall_proof(cylinder.origin, face))
}

/// The start plane of a sweep, its axes, and the direction it runs in, square to that plane.
#[derive(Clone, Copy)]
pub(super) struct Sweep {
    pub(super) origin: V3,
    pub(super) x: V3,
    pub(super) y: V3,
    pub(super) travel: V3,
}

impl Sweep {
    fn flat(&self, point: V3) -> [f64; 2] {
        let d = sub(point, self.origin);
        [dot(d, self.x), dot(d, self.y)]
    }

    fn height(&self, point: V3) -> f64 {
        dot(sub(point, self.origin), self.travel)
    }

    /// A rectangle around points, each with its own reach, as seen along the sweep.
    fn around(&self, points: &[(V3, f64)]) -> Vec<Curve> {
        let mut low = [f64::INFINITY; 2];
        let mut high = [f64::NEG_INFINITY; 2];
        for (point, reach) in points {
            for ((low, high), at) in low.iter_mut().zip(&mut high).zip(self.flat(*point)) {
                *low = low.min(at - reach);
                *high = high.max(at + reach);
            }
        }
        rectangle(low, high)
    }

    /// The area a flat face covers. `None` for a face the sweep runs along, and for one that
    /// does not lie ahead of the start plane.
    fn flat_sheet(&self, face: &EntryFace) -> Result<Option<Sheet>, String> {
        if dot(face.normal, self.travel).abs() <= ANGLE {
            return Ok(None);
        }
        let tilt = norm(cross(face.normal, self.travel));
        let mut around = Vec::new();
        let (mut low, mut high) = (f64::INFINITY, f64::NEG_INFINITY);
        let edges = || face.proof.faces.iter().flat_map(|face| &face.edges);
        for edge in edges() {
            let (ends, reach) = match edge {
                Edge::Line { start, end } => ([*start, *end], 0.0),
                Edge::Arc { center, radius, .. } | Edge::Circle { center, radius, .. } => {
                    ([*center, *center], *radius)
                }
                Edge::Ellipse(piece) => ([piece.center, piece.center], piece.reach()),
            };
            for point in ends {
                low = low.min(self.height(point) - reach * tilt);
                high = high.max(self.height(point) + reach * tilt);
                around.push((point, reach));
            }
        }
        if !low.is_finite() || !high.is_finite() {
            return Err(BAD.to_owned());
        }
        if high <= NEAR {
            return Ok(None);
        }
        let level = high - low <= NEAR;
        // Seen at a slant, an arc is no arc: the rectangle around the face stands for it.
        if !level && !edges().all(|edge| matches!(edge, Edge::Line { .. })) {
            return Ok(Some(Sheet {
                rings: vec![self.around(&around)],
                depth: Depth::Slanted(low),
            }));
        }
        let mut rings = Vec::new();
        for boundary in &face.proof.faces {
            for ring in loops(&boundary.edges)? {
                let mut curves = Vec::new();
                for (index, _) in ring {
                    curves.extend(self.curves(boundary.edges.get(index).ok_or(BAD)?));
                }
                rings.push(curves);
            }
        }
        Ok(Some(Sheet {
            rings,
            depth: if level {
                Depth::Flat(low)
            } else {
                Depth::Slanted(low)
            },
        }))
    }

    /// An edge parallel to the start plane, or a straight one, as the sweep sees it.
    /// An ellipse's piece is seen as short straight lines.
    fn curves(&self, edge: &Edge) -> Vec<Curve> {
        let line = |start: V3, end: V3| Curve::Line {
            start: self.flat(start),
            end: self.flat(end),
        };
        let (center, radius) = match edge {
            Edge::Line { start, end } => return vec![line(*start, *end)],
            Edge::Ellipse(piece) => {
                let along = piece.points();
                return along
                    .iter()
                    .zip(along.iter().skip(1))
                    .map(|(a, b)| line(*a, *b))
                    .collect();
            }
            Edge::Arc { center, radius, .. } | Edge::Circle { center, radius, .. } => {
                (self.flat(*center), *radius)
            }
        };
        let [u, v] = self.flat(edge.ends().0);
        let turn = match edge {
            Edge::Arc { axis, .. } => edge_sweep(edge) * dot(*axis, cross(self.x, self.y)).signum(),
            _ => TAU,
        };
        vec![Curve::Arc {
            center,
            radius,
            from: (v - center[1]).atan2(u - center[0]),
            turn,
        }]
    }

    /// The area a cylinder covers, at least. `None` for one the sweep runs along.
    fn round_sheet(&self, cylinder: &Cylinder) -> Option<Sheet> {
        if norm(cross(cylinder.axis, self.travel)) <= ANGLE {
            return None;
        }
        let ends = [cylinder.low, cylinder.high].map(|along| {
            let center = add(cylinder.origin, scale(cylinder.axis, along));
            (center, cylinder.radius)
        });
        let heights = ends.map(|(center, _)| self.height(center));
        let nearest = heights.iter().copied().fold(f64::INFINITY, f64::min);
        let farthest = heights.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        (farthest + cylinder.radius > NEAR).then(|| Sheet {
            rings: vec![self.around(&ends)],
            depth: Depth::Curved(nearest - cylinder.radius),
        })
    }
}

/// Prove that the whole enclosed profile, including its interior, reaches this one flat end
/// first. The enclosure is a rectangle around the profile, so an end that covers the profile
/// but not the rectangle is still refused.
fn next_coverage(
    candidates: &[(Value, EntryFace)],
    walls: &[(Proof, Cylinder)],
    index: usize,
    origins: &[V3],
    travel: V3,
    distance: f64,
) -> Result<(), String> {
    const STOP: &str = "through-next extrude is not supported yet without complete profile coverage by one planar end and no earlier input face";
    let (_, target) = candidates.get(index).ok_or(STOP)?;
    if dot(target.normal, travel).abs() < 1.0 - ANGLE {
        return Err(STOP.to_owned());
    }
    let sweep = Sweep {
        origin: *origins.first().ok_or(STOP)?,
        x: target.proof.x,
        y: target.proof.y,
        travel,
    };
    let (mut low, mut high) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    for &point in origins {
        // NaN must refuse too.
        if sweep.height(point).abs().partial_cmp(&NEAR) != Some(std::cmp::Ordering::Less) {
            return Err(STOP.to_owned());
        }
        for ((low, high), at) in low.iter_mut().zip(&mut high).zip(sweep.flat(point)) {
            *low = low.min(at);
            *high = high.max(at);
        }
    }
    if low.iter().zip(high).any(|(low, high)| high - low <= NEAR) {
        return Err(STOP.to_owned());
    }
    let mut sheets = Vec::new();
    for (_, face) in candidates {
        sheets.extend(sweep.flat_sheet(face)?);
    }
    sheets.extend(walls.iter().filter_map(|(_, wall)| sweep.round_sheet(wall)));
    match first_plane(&Region::Inside(rectangle(low, high)), &sheets) {
        Ok(end) if (end - distance).abs() <= NEAR => Ok(()),
        _ => Err(STOP.to_owned()),
    }
}

/// The distance from the start plane to the one plane that a cut outside the loops `kept`
/// ends at, and the proof that the replay has exactly the stored faces before it. `value`
/// selects every face of the feature's input. The flag says that more of the body lies past
/// the plane; without that, a cut through everything is the same cut.
///
/// The cut takes everything outside the loops, up to the first face. Past the body there is
/// nothing to take, so the first face matters only where the body lies ahead of the plane.
pub(super) fn outside_next(
    feature: &Value,
    value: &Value,
    ctx: &Context,
    sweep: Sweep,
    kept: Vec<Curve>,
) -> Result<(f64, bool, super::blend::Pending), String> {
    let ids = value
        .get("faces")
        .and_then(Value::as_array)
        .filter(|ids| ids.len() <= FACES)
        .ok_or("its face selection is empty or exceeds the face limit")?;
    let (flats, rounds) = input_set(feature, value, ids, ctx).map_err(|why| {
        format!("an outside cut that ends at the next face needs every face of the body before it: {why}")
    })?;
    let (index, end, past) = cut_end(&flats, &rounds, &sweep, &Region::Outside(kept))?;
    let proofs = input_proofs(&flats, rounds);
    let (_, mut face) = flats
        .into_iter()
        .nth(index)
        .ok_or("the end face of its outside cut is not found")?;
    face.proof.input_faces = proofs;
    Ok((end, past, face.existing()))
}

/// The plane of one historical entry face, without requiring a separate interior
/// pick. The hole's own placement is checked against the complete filled boundary.
pub(super) fn planar_normal(feature: &Value, value: &Value, ctx: &Context) -> Result<V3, String> {
    let faces = boundaries(feature, value, ctx)?;
    let [face] = faces.as_slice() else {
        return Err("a selection without exactly one face is not supported yet".to_owned());
    };
    plane(std::slice::from_ref(face), &samples(face)).map(|(_, normal)| normal)
}

/// The unit normal of the plane of the one face `value` selects (its side is not known from
/// the boundary) and the corners of its single straight-edged outline, in order. A face with
/// a curved edge or with holes is refused.
pub(super) fn polygon(
    feature: &Value,
    value: &Value,
    ctx: &Context,
) -> Result<(V3, Vec<V3>), String> {
    let faces = boundaries(feature, value, ctx)?;
    let [face] = faces.as_slice() else {
        return Err("a selection without exactly one face is not supported yet".to_owned());
    };
    let (_, normal) = plane(std::slice::from_ref(face), &samples(face))
        .map_err(|_| "an extrude face that is not planar is not supported yet".to_owned())?;
    if face
        .edges
        .iter()
        .any(|edge| !matches!(edge, Edge::Line { .. }))
    {
        return Err("a face with curved edges is not mapped yet".to_owned());
    }
    let rings = loops(&face.edges)?;
    let [ring] = rings.as_slice() else {
        return Err("a face with holes is not mapped yet".to_owned());
    };
    let corners = ring
        .iter()
        .map(|&(index, forward)| {
            let (start, end) = face.edges.get(index).ok_or(BAD)?.ends();
            Ok(if forward { start } else { end })
        })
        .collect::<Result<Vec<V3>, String>>()?;
    Ok((normal, corners))
}

/// A planar historical hole entry. The sampled boundary proves its plane; replay
/// must still find exactly that bounded face before the hole, and supply its outward side.
pub(super) struct EntryFace {
    pub(super) point: V3,
    pub(super) normal: V3,
    proof: Proof,
    rings: Vec<Vec<[f64; 2]>>,
    /// Maximum distance between a circular boundary and its inscribed chords.
    sagitta: f64,
}

impl EntryFace {
    pub(super) fn contains(&self, point: V3) -> bool {
        let d = sub(point, self.proof.origin);
        let p = [dot(d, self.proof.x), dot(d, self.proof.y)];
        self.rings.iter().filter(|ring| inside(ring, p)).count() % 2 == 1
            && self.rings.iter().all(|ring| {
                (0..ring.len()).all(|i| {
                    let (Some(a), Some(b)) = (ring.get(i), ring.get((i + 1) % ring.len())) else {
                        return false;
                    };
                    // A point farther from every chord than the maximum sagitta
                    // has the same containment against the exact circular boundary.
                    segment_distance(p, *a, *b) > self.sagitta + NEAR
                })
            })
    }

    pub(super) fn pending_at(
        mut self,
        direction: V3,
        fixed: bool,
        point: V3,
    ) -> super::blend::Pending {
        self.proof.placements.push(point);
        self.pending(direction, fixed)
    }

    pub(super) fn pending(mut self, direction: V3, fixed: bool) -> super::blend::Pending {
        self.proof.entry = Some((direction, fixed));
        self.into_pending()
    }

    /// A proof that exactly this bounded face exists before the feature, for a face the
    /// hole ends at: it never changes the hole's direction.
    pub(super) fn existing(self) -> super::blend::Pending {
        self.into_pending()
    }

    fn into_pending(self) -> super::blend::Pending {
        super::blend::Pending {
            feature: 0,
            outcome: 0,
            subject: String::new(),
            edges: Vec::new(),
            named_edges: Vec::new(),
            carriers: Vec::new(),
            angle_chamfer: false,
            offset_chamfer: false,
            curvature: false,
            square_faces: false,
            unequal: None,
            face: Some(self.proof),
            extra: None,
            trimmed: false,
            path: false,
            chain: false,
        }
    }
}

/// Keep the existing straight cap proof and its output unchanged. Circular edges
/// or inner loops instead need the complete source boundary and a replay proof.
pub(super) fn curved_hole_face(
    feature: &Value,
    value: &Value,
    ctx: &Context,
) -> Result<Option<EntryFace>, String> {
    entry_face(feature, value, ctx, false)
}

/// A straight-edged entry face no earlier cap accounts for, such as an extrusion's side
/// wall or a cap with another feature in between: replay proves it exists instead.
pub(super) fn replayed_hole_face(
    feature: &Value,
    value: &Value,
    ctx: &Context,
) -> Result<Option<EntryFace>, String> {
    entry_face(feature, value, ctx, true)
}

const NOT_FLAT: &str = "a hole entry face that is not planar is not supported yet";

/// The surface of a refused face, for the end of its reason, when the input state names one
/// that is not a plane or a cylinder.
fn surface_named(kind: Option<&str>) -> String {
    kind.filter(|kind| !matches!(*kind, "plane" | "cylinder"))
        .map_or_else(String::new, |kind| format!(": it is a {kind} surface"))
}

/// Two unit directions that span the plane with the unit normal `normal`.
fn axes(normal: V3) -> Result<(V3, V3), String> {
    let helper = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]
        .into_iter()
        .min_by(|a, b| dot(*a, normal).abs().total_cmp(&dot(*b, normal).abs()))
        .ok_or("its face has no plane")?;
    let x = unit(cross(helper, normal)).ok_or("its face has no plane")?;
    let y = unit(cross(normal, x)).ok_or("its face has no plane")?;
    Ok((x, y))
}

/// The most a curved edge of `face` lies from the chords [`planar_rings`] draws for it.
fn sagitta(face: &Boundary) -> f64 {
    face.edges
        .iter()
        .map(|edge| match edge {
            Edge::Line { .. } => 0.0,
            Edge::Arc { radius, .. } => {
                radius
                    * (2.0
                        * (edge_sweep(edge) / (4.0 * f64::from(ARC_STEPS)))
                            .sin()
                            .powi(2))
            }
            Edge::Circle { radius, .. } => {
                radius * (2.0 * (TAU / (4.0 * f64::from(CIRCLE_STEPS))).sin().powi(2))
            }
            Edge::Ellipse(piece) => piece.sagitta(),
        })
        .fold(0.0, f64::max)
}

/// Most crossings of a splitting plane looked at to find one outside the splitting faces.
const CROSSINGS: usize = 1024;

/// Whether the plane of the flat input faces `value` selects cuts the body `body` where none of
/// those faces reaches: a straight edge the body has right before the step crosses the plane
/// outside all of them, or in a hole. An edge that lies in the plane, ends on it, or crosses it
/// on a face's boundary shows nothing, and a curved edge is not judged. `None` when the state
/// right before the step is not stored, or a splitting face could not be read whole there.
pub(super) fn plane_cuts_beyond(
    feature: &Value,
    value: &Value,
    body: &str,
    plane: (V3, V3),
    ctx: &Context,
) -> Option<bool> {
    let id = feature.get("id")?.as_str()?;
    let states = ctx.states()?;
    // An earlier state that is merely the nearest one can hold edges the body has lost since.
    if !states.input_is_right_before(id) {
        return None;
    }
    let input = states.input_topology(id)?;
    crosses_beyond(&input, feature, value, body, plane, ctx)
}

/// [`plane_cuts_beyond`], from the sampled state `input`. An edge it lacks can only hide a
/// crossing. A splitting face with such an edge is no member of the state, so it is refused.
pub(super) fn crosses_beyond(
    input: &Value,
    feature: &Value,
    value: &Value,
    body: &str,
    (origin, normal): (V3, V3),
    ctx: &Context,
) -> Option<bool> {
    let rows = |key: &str| input.get(key).and_then(Value::as_array);
    let own: std::collections::BTreeSet<&str> = rows("face_owners")?
        .iter()
        .filter(|owner| owner.get("body").and_then(Value::as_str) == Some(body))
        .filter_map(|owner| owner.get("face").and_then(Value::as_str))
        .collect();
    let (x, y) = axes(normal).ok()?;
    let ids = value.get("faces")?.as_array()?;
    if ids.is_empty() || ids.len() > FACES {
        return None;
    }
    // One by one, as coplanar splitting faces may share an edge.
    let mut faces = Vec::new();
    for id in ids {
        let one = json!({"state": value.get("state"), "faces": [id]});
        let boundary = boundaries(feature, &one, ctx).ok()?;
        let [face] = boundary.as_slice() else {
            return None;
        };
        let rings = planar_rings(face, origin, normal, x, y).ok()?;
        faces.push((rings, sagitta(face)));
    }
    let mut crossings = 0usize;
    for sample in rows("edge_geometry")? {
        let of_body = sample
            .get("faces")
            .and_then(Value::as_array)
            .is_some_and(|beside| {
                let mut beside = beside.iter().filter_map(Value::as_str);
                beside.any(|face| own.contains(face))
            });
        let curved = sample
            .get("curve_kind")
            .and_then(Value::as_str)
            .is_some_and(|kind| kind != "line");
        if !of_body || curved {
            continue;
        }
        let Ok(Edge::Line { start, end }) = edge(sample) else {
            continue;
        };
        let (from, to) = (sub(start, origin), sub(end, origin));
        // As flat as `plane` takes the faces to be, as far out as this edge reaches.
        let flat = NEAR * norm(from).max(norm(to)).max(1.0);
        let (from, to) = (dot(from, normal), dot(to, normal));
        if from.abs() <= flat || to.abs() <= flat || (from > 0.0) == (to > 0.0) {
            continue;
        }
        crossings = crossings.saturating_add(1);
        if crossings > CROSSINGS {
            return None;
        }
        let (along, gap) = (sub(end, start), from.abs() + to.abs());
        let at = sub(add(start, scale(along, from.abs() / gap)), origin);
        // An edge that runs almost along the plane crosses it at a less certain point.
        let room = flat * (norm(along) / gap).max(1.0);
        let at = [dot(at, x), dot(at, y)];
        if faces
            .iter()
            .all(|(rings, sagitta)| lies_outside(rings, at, sagitta + room))
        {
            return Some(true);
        }
    }
    Some(false)
}

/// Whether `p` lies outside the face bounded by `rings`, or in a hole of it, and farther than
/// `room` from every boundary.
fn lies_outside(rings: &[Vec<[f64; 2]>], p: [f64; 2], room: f64) -> bool {
    rings.iter().filter(|ring| inside(ring, p)).count() % 2 == 0
        && rings.iter().all(|ring| {
            ring.iter()
                .zip(ring.iter().cycle().skip(1))
                .all(|(a, b)| segment_distance(p, *a, *b) > room)
        })
}

fn entry_face(
    feature: &Value,
    value: &Value,
    ctx: &Context,
    terminal: bool,
) -> Result<Option<EntryFace>, String> {
    let mut faces = boundaries(feature, value, ctx)?;
    let [face] = faces.as_mut_slice() else {
        return Err("a selection without exactly one face is not supported yet".to_owned());
    };
    let (origin, normal) = plane(std::slice::from_ref(face), &samples(face)).map_err(|_| {
        let kind = super::faces::historical_surface(ctx, feature, Some(value));
        format!("{NOT_FLAT}{}", surface_named(kind))
    })?;
    if !terminal
        && face
            .edges
            .iter()
            .all(|edge| matches!(edge, Edge::Line { .. }))
        && loops(&face.edges)?.len() == 1
    {
        return Ok(None);
    }
    circular_boundary_supported(ctx)?;
    let (x, y) = axes(normal)?;
    let rings = planar_rings(face, origin, normal, x, y)?;
    let sagitta = sagitta(face);
    face.area = area(face, origin, x, y)?;
    Ok(Some(EntryFace {
        point: origin,
        normal,
        rings,
        sagitta,
        proof: Proof {
            sketch: 0,
            name: String::new(),
            origin,
            x,
            y,
            faces,
            entry: None,
            placements: Vec::new(),
            cylindrical_terminal: false,
            transform_refusal: None,
            mirrored_start: None,
            world_side: false,
            input_faces: Vec::new(),
            inferred_target: false,
            inferred_body: false,
            inferred_point_side: false,
            datum_entry: false,
            carried: None,
        },
    }))
}

impl Proof {
    /// A directed placement keeps its sign and must enter the proven face. An
    /// unsigned axis takes its sign from the face SolidCraft actually rebuilt.
    pub(crate) fn entry_direction(&self, mirrored: bool) -> Result<Option<V3>, String> {
        let Some((direction, fixed)) = self.entry else {
            return Ok(None);
        };
        let normal = unit(cross(self.x, self.y)).ok_or("its face has no plane")?;
        let outward = scale(normal, if mirrored { -1.0 } else { 1.0 });
        if dot(direction, outward) < 0.0 {
            Ok(Some(direction))
        } else if fixed {
            Err("its placement does not drill into its entry face".to_owned())
        } else {
            Ok(Some(scale(direction, -1.0)))
        }
    }
}

/// The ends and middle of every boundary edge of `face`.
fn samples(face: &Boundary) -> Vec<V3> {
    face.edges
        .iter()
        .flat_map(|edge| {
            let (start, end) = edge.ends();
            let mid = match edge {
                Edge::Line { start, end } => scale(add(*start, *end), 0.5),
                Edge::Arc { mid, .. } | Edge::Circle { mid, .. } => *mid,
                Edge::Ellipse(piece) => piece.mid,
            };
            [start, mid, end]
        })
        .collect()
}

/// A point on one face: planar when its boundary is flat, else the cylinder it is part of.
fn point_in(face: &Boundary, planar_only: bool, deep: bool) -> Result<V3, String> {
    let samples: Vec<V3> = face
        .edges
        .iter()
        .flat_map(|edge| {
            let (start, end) = edge.ends();
            let mid = match edge {
                Edge::Line { start, end } => scale(add(*start, *end), 0.5),
                Edge::Arc { mid, .. } | Edge::Circle { mid, .. } => *mid,
                Edge::Ellipse(piece) => piece.mid,
            };
            [start, mid, end]
        })
        .collect();
    match plane(std::slice::from_ref(face), &samples) {
        Ok((origin, normal)) => planar_point_with_clearance(face, origin, normal, deep),
        Err(_) if planar_only => Err(MOVE_NOT_FLAT.to_owned()),
        Err(_) => cylinder_point(face),
    }
}

/// The point of a planar face farthest from its boundary among the centers of the triangles
/// its outline corners make that lie inside it, holes left out. If those all land in holes,
/// try interval midpoints on bounded scan lines through the same loops.
fn planar_point(face: &Boundary, origin: V3, normal: V3) -> Result<V3, String> {
    planar_point_with_clearance(face, origin, normal, false)
}

/// Offset faces compare scan-line candidates even when a corner triangle fits.
/// On circular trims those triangles hug the rim; subtract the maximum chord
/// error from every candidate's clearance to prove room from the exact curves.
fn planar_point_with_clearance(
    face: &Boundary,
    origin: V3,
    normal: V3,
    deep: bool,
) -> Result<V3, String> {
    let helper = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]
        .into_iter()
        .min_by(|a, b| dot(*a, normal).abs().total_cmp(&dot(*b, normal).abs()))
        .ok_or("its face has no plane")?;
    let x = unit(cross(helper, normal)).ok_or("its face has no plane")?;
    let y = unit(cross(normal, x)).ok_or("its face has no plane")?;
    let rings = planar_rings(face, origin, normal, x, y)?;
    let inside_face = |p: [f64; 2]| rings.iter().filter(|ring| inside(ring, p)).count() % 2 == 1;
    let clearance = |p: [f64; 2]| {
        rings
            .iter()
            .flat_map(|ring| {
                (0..ring.len()).filter_map(move |i| {
                    Some(segment_distance(
                        p,
                        *ring.get(i)?,
                        *ring.get((i + 1) % ring.len())?,
                    ))
                })
            })
            .fold(f64::INFINITY, f64::min)
    };
    let mut best: Option<([f64; 2], f64)> = None;
    let chord_error = face.edges.iter().fold(0.0_f64, |error, edge| {
        let sagitta = match edge {
            Edge::Line { .. } => 0.0,
            Edge::Arc { radius, .. } => {
                radius * (1.0 - (edge_sweep(edge).abs() / f64::from(ARC_STEPS) / 2.0).cos())
            }
            Edge::Circle { radius, .. } => {
                radius * (1.0 - (TAU / f64::from(CIRCLE_STEPS) / 2.0).cos())
            }
            Edge::Ellipse(piece) => piece.sagitta(),
        };
        error.max(sagitta)
    });
    for ring in &rings {
        let n = ring.len();
        for i in 0..n {
            let (Some(a), Some(b), Some(c)) = (
                ring.get((i + n - 1) % n),
                ring.get(i),
                ring.get((i + 1) % n),
            ) else {
                continue;
            };
            let centre = [(a[0] + b[0] + c[0]) / 3.0, (a[1] + b[1] + c[1]) / 3.0];
            if !inside_face(centre) {
                continue;
            }
            let room = clearance(centre) - if deep { chord_error } else { 0.0 };
            if room > 1e-3 && best.is_none_or(|(_, most)| room > most) {
                best = Some((centre, room));
            }
        }
    }
    if deep || best.is_none() {
        // Corner triangles can all land in holes (or the opening of a thin frame).
        // Intersections with every trim ring split a scan line into intervals; their
        // midpoints also find narrow strips that a uniform point grid would miss.
        // Keep the old picks when available, and apply the same containment and
        // clearance proof to every new candidate. Curve chords need extra room:
        // their sagitta bounds the difference from the actual circular boundary.
        for centre in scan_candidates(&rings) {
            if !inside_face(centre) {
                continue;
            }
            let room = clearance(centre) - if deep { chord_error } else { 0.0 };
            let minimum = 1e-3 + if deep { 0.0 } else { chord_error };
            if room > minimum && best.is_none_or(|(_, most)| room > most) {
                best = Some((centre, room));
            }
        }
    }
    let ([u, v], _) = best.ok_or("its face has no resolved planar interior point")?;
    Ok(add(origin, add(scale(x, u), scale(y, v))))
}

/// Bounded inscribed polygons used for interior candidates. Circular placement
/// admission separately accounts for their exact maximum chord error.
fn planar_rings(
    face: &Boundary,
    origin: V3,
    normal: V3,
    x: V3,
    y: V3,
) -> Result<Vec<Vec<[f64; 2]>>, String> {
    let flat = |p: V3| {
        let d = sub(p, origin);
        [dot(d, x), dot(d, y)]
    };
    let mut rings: Vec<Vec<[f64; 2]>> = Vec::new();
    for ring in loops(&face.edges)? {
        let mut polygon = Vec::new();
        for (index, forward) in ring {
            let edge = face.edges.get(index).ok_or(BAD)?;
            let (a, b) = edge.ends();
            let from = if forward { a } else { b };
            polygon.push(flat(from));
            match edge {
                Edge::Line { .. } => {}
                Edge::Arc {
                    center,
                    radius,
                    axis,
                    ..
                } => {
                    let c = flat(*center);
                    let p = flat(from);
                    let turn = edge_sweep(edge) * dot(*axis, normal).signum();
                    let turn = if forward { turn } else { -turn };
                    let first = (p[1] - c[1]).atan2(p[0] - c[0]);
                    for k in 1..ARC_STEPS {
                        let at = first + turn * f64::from(k) / f64::from(ARC_STEPS);
                        polygon.push([c[0] + radius * at.cos(), c[1] + radius * at.sin()]);
                    }
                }
                Edge::Ellipse(piece) => polygon.extend(inner_points(piece, forward).map(flat)),
                Edge::Circle { center, radius, .. } => {
                    let c = flat(*center);
                    polygon.clear();
                    for k in 0..CIRCLE_STEPS {
                        let at = TAU * f64::from(k) / f64::from(CIRCLE_STEPS);
                        polygon.push([c[0] + radius * at.cos(), c[1] + radius * at.sin()]);
                    }
                }
            }
        }
        rings.push(polygon);
    }
    Ok(rings)
}

/// Midpoints of the widest scan intervals, with fixed work and candidate limits.
fn scan_candidates(rings: &[Vec<[f64; 2]>]) -> Vec<[f64; 2]> {
    let mut candidates = Vec::new();
    for swapped in [false, true] {
        let orient = |[u, v]: [f64; 2]| if swapped { [v, u] } else { [u, v] };
        let low = rings
            .iter()
            .flatten()
            .map(|p| orient(*p)[0])
            .fold(f64::INFINITY, f64::min);
        let high = rings
            .iter()
            .flatten()
            .map(|p| orient(*p)[0])
            .fold(f64::NEG_INFINITY, f64::max);
        for k in 1..16 {
            let at = low + (high - low) * f64::from(k) / 16.0;
            let mut crossings = Vec::new();
            for ring in rings {
                for (a, b) in ring
                    .iter()
                    .zip(ring.iter().cycle().skip(1))
                    .take(ring.len())
                {
                    let ([a0, a1], [b0, b1]) = (orient(*a), orient(*b));
                    if (a0 > at) != (b0 > at) {
                        crossings.push(a1 + (at - a0) * (b1 - a1) / (b0 - a0));
                    }
                }
            }
            crossings.sort_by(f64::total_cmp);
            // Pairing sorted crossings is the even-odd fill rule, across all rings.
            for [a, b] in crossings.as_chunks::<2>().0 {
                candidates.push((b - a, orient([at, (a + b) / 2.0])));
            }
            // Retain only the widest intervals seen so far, bounding allocation
            // by one scan line plus the candidate limit even on hostile inputs.
            candidates.sort_by(|a, b| b.0.total_cmp(&a.0));
            candidates.truncate(256);
        }
    }
    candidates.into_iter().map(|(_, p)| p).collect()
}

/// How far `p` is from the segment `a`-`b`.
fn segment_distance(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let length = dx * dx + dy * dy;
    let t = if length > 0.0 {
        (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / length).clamp(0.0, 1.0)
    } else {
        0.0
    };
    ((p[0] - a[0] - t * dx).powi(2) + (p[1] - a[1] - t * dy).powi(2)).sqrt()
}

/// A cylinder rebuilt from the boundary of one face: circles or arcs of one radius about one
/// axis, joined by straight edges along the axis.
struct Cylinder {
    /// The center of the first curved edge, a point on the axis.
    origin: V3,
    axis: V3,
    radius: f64,
    /// The extent of the face along the axis, from `origin`.
    low: f64,
    high: f64,
    /// The curved edges: their centers, their middle (a circle's start), and whether each is a
    /// whole circle.
    curved: Vec<(V3, f64, V3, bool)>,
}

const MOVE_NOT_FLAT: &str = "a face that is not planar cannot be moved yet";
const NOT_ROUND: &str = "a face other than a plane or a cylinder is not supported yet";

fn cylinder_of(face: &Boundary) -> Result<Cylinder, String> {
    cylinder_carrier(face, true)
}

fn cylinder_carrier(face: &Boundary, require_seam: bool) -> Result<Cylinder, String> {
    let curved: Vec<(V3, f64, V3, bool)> = face
        .edges
        .iter()
        .filter_map(|edge| match edge {
            Edge::Arc {
                mid,
                center,
                radius,
                ..
            } => Some((*center, *radius, *mid, false)),
            Edge::Circle {
                start,
                center,
                radius,
                ..
            } => Some((*center, *radius, *start, true)),
            Edge::Line { .. } | Edge::Ellipse(_) => None,
        })
        .collect();
    let (first, rest) = curved.split_first().ok_or(NOT_ROUND)?;
    let far = rest
        .iter()
        .max_by(|a, b| norm(sub(a.0, first.0)).total_cmp(&norm(sub(b.0, first.0))))
        .ok_or(NOT_ROUND)?;
    let axis = unit(sub(far.0, first.0)).ok_or(NOT_ROUND)?;
    let radius = first.1;
    let seams = face
        .edges
        .iter()
        .filter(|edge| matches!(edge, Edge::Line { .. }))
        .count();
    if (seams == 0 && (require_seam || !curved.iter().all(|c| c.3)))
        || curved.iter().any(|(center, r, _, _)| {
            (r - radius).abs() > NEAR * radius.max(1.0)
                || norm(cross(axis, sub(*center, first.0))) > NEAR * radius.max(1.0)
        })
        || face.edges.iter().any(|edge| match edge {
            Edge::Line { start, end } => {
                unit(sub(*end, *start)).is_none_or(|line| norm(cross(line, axis)) > ANGLE)
            }
            // A slanted cut leaves no wall of one height.
            Edge::Ellipse(_) => true,
            Edge::Arc { .. } | Edge::Circle { .. } => false,
        })
    {
        return Err(NOT_ROUND.to_owned());
    }
    let along: Vec<f64> = curved
        .iter()
        .map(|c| dot(sub(c.0, first.0), axis))
        .collect();
    let low = along.iter().copied().fold(f64::INFINITY, f64::min);
    let high = along.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    if high - low <= NEAR {
        return Err(NOT_ROUND.to_owned());
    }
    Ok(Cylinder {
        origin: first.0,
        axis,
        radius,
        low,
        high,
        curved,
    })
}

/// A point in the middle of a cylindrical face: its boundary is circles or arcs of one radius
/// about one axis, joined by straight edges along the axis. A full cylinder gets the point
/// opposite its seam, a partial one the middle of its arcs.
fn cylinder_point(face: &Boundary) -> Result<V3, String> {
    cylinder_pick(cylinder_of(face)?)
}

fn cylinder_pick(cylinder: Cylinder) -> Result<V3, String> {
    let Cylinder {
        origin,
        axis,
        radius,
        low,
        high,
        curved,
    } = cylinder;
    let middle = add(origin, scale(axis, (low + high) / 2.0));
    let radial = |point: V3, center: V3| {
        let d = sub(point, center);
        sub(d, scale(axis, dot(d, axis)))
    };
    let direction = match curved.iter().find(|c| c.3) {
        Some(circle) => scale(radial(circle.2, circle.0), -1.0),
        None => curved
            .iter()
            .filter_map(|c| unit(radial(c.2, c.0)))
            .fold([0.0; 3], add),
    };
    let direction = unit(direction).ok_or(NOT_ROUND)?;
    Ok(add(middle, scale(direction, radius)))
}

/// Refuses an emboss on the one cylindrical face `value` selects unless the face is a whole
/// wall, or a plain patch of one between two arcs and two lines along its axis, so that a point
/// picked on it is on the wall and in no hole; and unless the sketch plane, through `origin`
/// with the unit `normal`, touches that cylinder.
pub(super) fn emboss_wall(
    feature: &Value,
    value: &Value,
    ctx: &Context,
    origin: V3,
    normal: V3,
) -> Result<(), String> {
    let faces = boundaries(feature, value, ctx)?;
    let [face] = faces.as_slice() else {
        return Err("an emboss onto several faces is not supported yet".to_owned());
    };
    let cylinder = cylinder_carrier(face, false)?;
    let circles = cylinder.curved.iter().filter(|c| c.3).count();
    let arcs = cylinder.curved.len() - circles;
    let lines = face.edges.len() - cylinder.curved.len();
    let whole = circles == 2 && arcs == 0 && lines <= 1;
    let patch = circles == 0 && arcs == 2 && lines == 2;
    if !(whole || patch) {
        return Err("its cylindrical face is cut by a hole or a notch, so a point on it is not proven; an emboss on such a face is not supported yet".to_owned());
    }
    let distance = dot(sub(origin, cylinder.origin), normal).abs();
    if dot(normal, cylinder.axis).abs() > ANGLE
        || (distance - cylinder.radius).abs() > NEAR * cylinder.radius.max(1.0)
    {
        return Err("its sketch plane does not touch the cylinder it embosses, and how the source places a profile from there is not established".to_owned());
    }
    Ok(())
}

/// Planar picks retain their original result, including release-specific refusals.
pub(super) fn is_cylinder_end(feature: &Value, value: &Value, ctx: &Context) -> bool {
    let Ok(faces) = boundaries(feature, value, ctx) else {
        return false;
    };
    let [face] = faces.as_slice() else {
        return false;
    };
    plane(&faces, &samples(face)).is_err() && cylinder_carrier(face, false).is_ok()
}

/// An axial cylinder cannot stop a sweep. Only a captured result and independent
/// input plane (or stated length) can establish a replacement plane.
pub(super) fn axial_cylinder_end(
    feature: &Value,
    value: &Value,
    ctx: &Context,
    direction: V3,
) -> Result<Option<V3>, String> {
    let faces = boundaries(feature, value, ctx)?;
    let [face] = faces.as_slice() else {
        return Ok(None);
    };
    let cylinder = cylinder_carrier(face, false)?;
    // Preserve the original radial test, including tiny resolvable slopes.
    if unit(sub(
        direction,
        scale(cylinder.axis, dot(direction, cylinder.axis)),
    ))
    .is_some()
    {
        return Ok(None);
    }
    let why = "an extrude along its terminal cylinder axis is not supported yet";
    if ctx.target_version < crate::SolidCraftVersion::V0_69_0 {
        return Err(format!("{why}: this target needs SolidCraft 0.69 or newer"));
    }
    if !cylinder.curved.iter().any(|c| c.3) {
        return Err(format!("{why}: a complete terminal cylinder is missing"));
    }
    let op = super::operation(feature);
    if ctx.source.is_none() {
        return Err(format!(
            "{why}: no body is stored immediately after the step"
        ));
    }
    if number(op.pointer("/extent/side/termination/offset")).is_some_and(|v| v != 0.0) {
        return Err(format!(
            "{why}: a terminal offset cannot be independently resolved"
        ));
    }
    let start = straight_start(op, ctx).map_err(|reason| format!("{why}: {reason}"))?;
    let state = ctx
        .arena("feature_input_topologies")
        .iter()
        .find(|s| s.get("id") == value.get("state"))
        .ok_or(why)?;
    let state = ctx.whole(state);
    let state: &Value = &state;
    let caps = new_caps(feature, state, ctx, start, direction)
        .map_err(|reason| format!("{why}: {reason}"))?;
    let agreement = state
        .get("face_geometry")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|f| axial_plane_height(f.get("surface")?, start, direction))
        .chain(number(op.pointer("/extent/side/termination/length")))
        .collect::<Vec<_>>();
    let height =
        unique_axial_cap(&caps, &agreement).map_err(|reason| format!("{why}: {reason}"))?;
    Ok(Some(add(start, scale(direction, height))))
}

/// The end plane of a straight sweep along `direction` that ends `amount` to an unstated side
/// of the plane through `target`. The step's stored result has to hold one new end plane, and
/// that plane has to lie at that distance from `target`.
pub(super) fn offset_end_plane(
    feature: &Value,
    ctx: &Context,
    target: V3,
    amount: f64,
    direction: V3,
) -> Result<V3, String> {
    let start = straight_start(super::operation(feature), ctx)?;
    let mut states = ctx.implicit_input_states(feature);
    let state = states
        .next()
        .ok_or("the body before the step is not stored")?;
    if states.next().is_some() {
        return Err("more than one body is stored before the step".to_owned());
    }
    let state = ctx.whole(state);
    let state: &Value = &state;
    let caps = new_caps(feature, state, ctx, start, direction)?;
    let height = dot(sub(target, start), direction);
    let height = offset_side(&caps, height, amount)?;
    Ok(add(start, scale(direction, height)))
}

/// The height of the one new end plane, when it lies `amount` before or after `target`.
fn offset_side(caps: &[f64], target: f64, amount: f64) -> Result<f64, String> {
    let sides = [target + amount.abs(), target - amount.abs()];
    // Closer than this, both sides would agree with one stored plane.
    if !amount.is_finite() || amount.abs() <= 2.0 * NEAR {
        return Err("the offset is too small to tell its sides apart".to_owned());
    }
    let cap = unique_axial_cap(caps, &sides).map_err(str::to_owned)?;
    // The stated position is exact, while the stored plane is only near it.
    sides
        .into_iter()
        .find(|side| (side - cap).abs() <= NEAR)
        .ok_or_else(|| "the new end plane is not at the stated offset".to_owned())
}

/// Where a straight, one-sided, undrafted sweep of a sketch starts.
fn straight_start(op: &Value, ctx: &Context) -> Result<V3, String> {
    if op.pointer("/extent/kind").and_then(Value::as_str) != Some("one_sided")
        || number(op.pointer("/extent/side/draft")).is_some_and(|v| v != 0.0)
        || !matches!(
            op.pointer("/start/kind").and_then(Value::as_str),
            None | Some("profile_plane" | "offset_profile_plane")
        )
    {
        return Err(
            "a straight, one-sided sweep from a resolved sketch start is missing".to_owned(),
        );
    }
    let (sketch_id, _) =
        super::profile::profile(op.get("profile").map(super::profile::planar), ctx)?;
    let sketch = ctx
        .sketches
        .get(&sketch_id)
        .ok_or("its sketch frame is missing")?;
    let offset =
        if op.pointer("/start/kind").and_then(Value::as_str) == Some("offset_profile_plane") {
            number(op.pointer("/start/offset")).ok_or("its start offset is missing")?
        } else {
            0.0
        };
    Ok(add(sketch.origin, scale(sketch.normal, offset)))
}

/// The heights along `direction`, from `start`, of the end planes that `feature` adds to the
/// stored `state` before it, read from the one current result stored immediately after it.
fn new_caps(
    feature: &Value,
    state: &Value,
    ctx: &Context,
    start: V3,
    direction: V3,
) -> Result<Vec<f64>, String> {
    const UNREAD: &str = "its stored topology is incomplete";
    let source = ctx
        .source
        .ok_or("no body is stored immediately after the step")?;
    use cadmpeg_ir::design::refs::{Evaluated, Member, Position};
    if source.ir.design.evaluations.len() > 100_000 {
        return Err("stored evaluation count exceeds the proof limit".to_owned());
    }
    let mut captures = source.ir.design.evaluations.iter().filter(|e| {
        e.content.is_some() && matches!(&e.of,
            Evaluated::State(Position::After(Member::Feature(id))) if Some(id.as_str()) == feature.get("id").and_then(Value::as_str))
    });
    let capture = captures
        .next()
        .ok_or("no body is stored immediately after the step")?;
    if captures.next().is_some() || capture.native_ref.is_some() {
        return Err("the stored result is not a unique independent capture".to_owned());
    }
    // A stale result predates an edit, and a failed one was never computed.
    if !matches!(
        &capture.status,
        cadmpeg_ir::design::evaluation::EvaluationStatus::Current
    ) {
        return Err("the body stored after the step is not current".to_owned());
    }
    let content = capture.content.as_ref().ok_or(UNREAD)?;
    if !matches!(
        &content.base,
        cadmpeg_ir::design::evaluation::StateBase::Empty
    ) || !content.delta.poses.is_empty()
        || !content.delta.instance_bodies.is_empty()
    {
        return Err("a complete independent result capture is missing".to_owned());
    }
    let records = ctx
        .states()
        .and_then(|s| s.records(capture.id.as_str()))
        .ok_or("stored result topology is missing")?;
    if records.bodies.len() != 1
        || ctx.source.is_some_and(|source| {
            dutchman_core::design_history::omitted::OmittedBodies::of(&source.ir)
                .hides(capture.scope.as_str(), &records)
        })
        || records.faces.len() > 10_000
        || records.surfaces.len() > 10_000
        || records.edges.len() > 10_000
        || records.coedges.len() > 20_000
        || records.loops.len() > 10_000
        || records.points.len() > 20_000
        || records.bodies.iter().any(|b| b.transform.is_some())
    {
        return Err("a bounded, unplaced single result body is missing".to_owned());
    }
    let rows = serde_json::to_value(records.as_ref())
        .map_err(|_| "stored result topology cannot be read")?;
    let old = state.get("faces").and_then(Value::as_array).ok_or(UNREAD)?;
    let surfaces = rows
        .get("surfaces")
        .and_then(Value::as_array)
        .ok_or(UNREAD)?;
    let mut caps = Vec::new();
    for face in rows.get("faces").and_then(Value::as_array).ok_or(UNREAD)? {
        let surface = surfaces
            .iter()
            .find(|s| s.get("id") == face.get("surface"))
            .and_then(|s| s.pointer("/geometry/value"))
            .ok_or(UNREAD)?;
        if old.iter().any(|id| Some(id) == face.get("id")) {
            let unchanged = state
                .get("face_geometry")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .any(|f| {
                    f.get("face") == face.get("id")
                        && f.get("surface").is_some_and(|held| {
                            dutchman_core::state_parts::same_surface(held, surface)
                        })
                });
            if unchanged {
                continue;
            }
        }
        // A new slanted or curved face could be another end. Without its
        // trim proof it cannot be classified as a longitudinal wall.
        if surface.get("kind").and_then(Value::as_str) != Some("plane") {
            return Err("a new curved face has no cap classification proof".to_owned());
        }
        let normal = v3(surface.get("normal")).and_then(unit).ok_or(UNREAD)?;
        if dot(normal, direction).abs() > ANGLE && norm(cross(normal, direction)) > ANGLE {
            return Err("a new slanted face prevents one transverse end".to_owned());
        }
        if let Some(height) = axial_plane_height(surface, start, direction) {
            if height.abs() > NEAR {
                caps.push(height);
            }
        }
    }
    Ok(caps)
}

fn axial_plane_height(surface: &Value, start: V3, direction: V3) -> Option<f64> {
    if surface.get("kind").and_then(Value::as_str) != Some("plane") {
        return None;
    }
    let normal = unit(v3(surface.get("normal"))?)?;
    if norm(cross(normal, direction)) > ANGLE {
        return None;
    }
    Some(dot(sub(v3(surface.get("origin"))?, start), direction))
}

fn unique_axial_cap(caps: &[f64], agreement: &[f64]) -> Result<f64, &'static str> {
    let height = *caps.first().ok_or("no new transverse cap is stored")?;
    if !height.is_finite()
        || height <= NEAR
        || caps
            .iter()
            .any(|h| !h.is_finite() || (h - height).abs() > NEAR)
    {
        return Err("the new caps do not prove one forward end plane");
    }
    if !agreement
        .iter()
        .any(|h| h.is_finite() && (h - height).abs() <= NEAR)
    {
        return Err("the cap plane agrees with no stated input plane or distance");
    }
    Ok(height)
}

/// A cylindrical terminal face, admitted only after its complete boundary and
/// carrier are found uniquely in the replay before the extrusion.
pub(super) fn cylinder_end(
    feature: &Value,
    value: &Value,
    ctx: &mut Context,
    direction: V3,
) -> Result<V3, String> {
    if !crate::VersionGate::CylindricalTerminalFace.supported(ctx.target_version) {
        return Err("a curved terminal face needs SolidCraft 0.51.2 or newer; not supported yet on this target".to_owned());
    }
    let mut faces = boundaries(feature, value, ctx)?;
    let [face] = faces.as_mut_slice() else {
        return Err("a selection without exactly one face is not supported yet".to_owned());
    };
    let cylinder = cylinder_carrier(face, false)?;
    if !cylinder.curved.iter().any(|c| c.3) {
        return Err("an extrude ending at part of a cylinder is not supported yet".to_owned());
    }
    let radial = unit(sub(
        direction,
        scale(cylinder.axis, dot(direction, cylinder.axis)),
    ))
    .ok_or("an extrude along its terminal cylinder axis is not supported yet")?;
    let point = add(
        add(
            cylinder.origin,
            scale(cylinder.axis, (cylinder.low + cylinder.high) / 2.0),
        ),
        scale(radial, cylinder.radius),
    );
    face.area = TAU * cylinder.radius * (cylinder.high - cylinder.low);
    ctx.terminal_faces.push(wall_proof(point, face.clone()));
    Ok(point)
}

/// Reduce only an axial end whose own stored cap identifies one rim plane.
/// The ordinary complete-boundary replay proof is retained: input-state ownership
/// alone does not prove that a face existed before the feature (or its chronology).
pub(super) fn axial_end_plane(
    feature: &Value,
    value: &Value,
    ctx: &mut Context,
    profile: Option<&Value>,
    end: &super::cap::End,
) -> Option<V3> {
    let faces = boundaries(feature, value, ctx).ok()?;
    let [face] = faces.as_slice() else {
        return None;
    };
    let cylinder = cylinder_carrier(face, false).ok()?;
    // Exactly two complete rims; partial bands and extra trims stay refused.
    if cylinder.curved.len() != 2
        || !cylinder.curved.iter().all(|c| c.3)
        || norm(cross(cylinder.axis, end.normal)) > 1e-9
    {
        return None;
    }
    let heights: Vec<f64> = cylinder
        .curved
        .iter()
        .map(|c| dot(sub(c.0, end.origin), end.normal))
        .collect();
    let [a, b] = heights.as_slice() else {
        return None;
    };
    let height = super::cap::stored_axial_cap(feature, ctx, profile, end, [*a, *b])?;
    let (center, _, start, _) = *cylinder.curved.first()?;
    // This point only identifies the carrier for the prior-state replay; it is
    // never emitted as a To Object end or used to infer the extrusion depth.
    cylinder_end(feature, value, ctx, unit(sub(start, center))?).ok()?;
    Some(add(end.origin, scale(end.normal, height)))
}

/// The one whole cylinder `value` selects: a point on its axis, the axis direction, its radius
/// and the extent of the face along the axis from that point. Part of a cylinder (arcs only,
/// with no whole circle around it) is refused, as is any other surface.
pub(super) fn whole_cylinder(
    feature: &Value,
    value: &Value,
    ctx: &Context,
) -> Result<(V3, V3, f64, (f64, f64)), String> {
    let faces = boundaries(feature, value, ctx)?;
    let [face] = faces.as_slice() else {
        return Err("a selection without exactly one face is not supported yet".to_owned());
    };
    let cylinder = cylinder_of(face).map_err(|_| {
        let kind = super::faces::historical_surface(ctx, feature, Some(value));
        format!(
            "a hole on a face other than a plane or a whole cylinder is not mapped yet{}",
            surface_named(kind)
        )
    })?;
    if !cylinder.curved.iter().any(|c| c.3) {
        return Err("a hole on part of a cylinder is not mapped yet".to_owned());
    }
    Ok((
        cylinder.origin,
        cylinder.axis,
        cylinder.radius,
        (cylinder.low, cylinder.high),
    ))
}

/// The refusal for a selected face whose input topology states no boundary edges for it.
pub(super) const NO_EDGE_GEOMETRY: &str = "its input topology carries no edge geometry for the selected face, so the face's boundary is not known";

/// Reads the boundary of every selected face from the feature's input topology.
fn boundaries(feature: &Value, value: &Value, ctx: &Context) -> Result<Vec<Boundary>, String> {
    let state_id = value
        .get("state")
        .and_then(Value::as_str)
        .ok_or("its input topology is not resolved")?;
    let states = ctx.arena("feature_input_topologies");
    if states.len() > 10_000 {
        return Err("its input topology exceeds the face resolution limit".to_owned());
    }
    let mut states = states
        .iter()
        .filter(|state| state.get("id").and_then(Value::as_str) == Some(state_id));
    let state = states.next().ok_or("its input topology is missing")?;
    if states.next().is_some() || state.get("input_of") != feature.get("id") {
        return Err("its input topology does not uniquely belong to this feature".to_owned());
    }
    let state = ctx.whole(state);
    let state: &Value = &state;
    let ids = value
        .get("faces")
        .and_then(Value::as_array)
        .filter(|ids| !ids.is_empty() && ids.len() <= FACES)
        .ok_or("its face selection is empty or exceeds the face limit")?;
    let members = state
        .get("faces")
        .and_then(Value::as_array)
        .ok_or("its input faces are missing")?;
    let geometry = state
        .get("edge_geometry")
        .and_then(Value::as_array)
        .filter(|rows| rows.len() <= 10_000)
        .ok_or(NO_EDGE_GEOMETRY)?;
    let mut used: Vec<&str> = Vec::new();
    let mut faces = Vec::new();
    let mut total = 0usize;
    for id in ids {
        if !id.is_string() || members.iter().filter(|member| *member == id).count() != 1 {
            return Err(
                "its selected face is not a unique member of its input topology".to_owned(),
            );
        }
        let mut edges = Vec::new();
        for row in geometry.iter().filter(|row| {
            row.get("faces")
                .and_then(Value::as_array)
                .is_some_and(|faces| faces.contains(id))
        }) {
            let name = row.get("edge").and_then(Value::as_str).ok_or(BAD)?;
            if used.contains(&name) {
                return Err(
                    "its selected faces share an edge, or an edge is sampled twice".to_owned(),
                );
            }
            used.push(name);
            edges.push(edge(row)?);
        }
        if edges.is_empty() {
            return Err(NO_EDGE_GEOMETRY.to_owned());
        }
        total = total.saturating_add(edges.len());
        if total > EDGES {
            return Err("its faces have more boundary edges than the face limit".to_owned());
        }
        faces.push(Boundary {
            source_id: id.as_str().map(str::to_owned),
            edges,
            area: 0.0,
        });
    }
    Ok(faces)
}

/// Whether edges of two different faces run along each other, whatever the source calls them.
fn meet_along_an_edge(faces: &[Boundary]) -> bool {
    faces.iter().enumerate().any(|(i, face)| {
        faces.iter().skip(i + 1).any(|other| {
            face.edges
                .iter()
                .any(|a| other.edges.iter().any(|b| coincide(a, b)))
        })
    })
}

/// Whether two edges lie on one line or circle and share a length of it.
fn coincide(a: &Edge, b: &Edge) -> bool {
    match (a, b) {
        (
            Edge::Line { start, end },
            Edge::Line {
                start: from,
                end: to,
            },
        ) => {
            let Some(direction) = unit(sub(*end, *start)) else {
                return false;
            };
            let along = |p: V3| dot(sub(p, *start), direction);
            let off = |p: V3| norm(sub(sub(p, *start), scale(direction, along(p))));
            let (low, high) = (along(*from).min(along(*to)), along(*from).max(along(*to)));
            off(*from) <= NEAR && off(*to) <= NEAR && high.min(a.length()) - low.max(0.0) > NEAR
        }
        (Edge::Ellipse(a), Edge::Ellipse(b)) => a.overlaps(b),
        (Edge::Line { .. } | Edge::Ellipse(_), _) | (_, Edge::Line { .. } | Edge::Ellipse(_)) => {
            false
        }
        _ => {
            let (Some((center, radius, axis)), Some((other, size, turned))) =
                (carrier(a), carrier(b))
            else {
                return false;
            };
            norm(sub(center, other)) <= NEAR
                && (radius - size).abs() <= NEAR
                && norm(cross(axis, turned)) <= ANGLE
                && match (turn_from(a, axis), turn_from(b, axis)) {
                    (Some((first, width)), Some((second, other_width))) => {
                        let to = signed_angle(sub(first, center), sub(second, center), axis);
                        // The second arc's start, seen from the first's, and a turn earlier.
                        let to = to.rem_euclid(TAU);
                        [to, to - TAU].into_iter().any(|from| {
                            let shared = width.min(from + other_width) - from.max(0.0);
                            shared * radius > NEAR
                        })
                    }
                    // A whole circle runs along every arc of it.
                    _ => true,
                }
        }
    }
}

/// The end of an arc from which it runs counterclockwise about `axis`, and how far it turns, in
/// radians. `None` for another edge.
fn turn_from(edge: &Edge, axis: V3) -> Option<(V3, f64)> {
    let Edge::Arc {
        start,
        end,
        axis: own,
        ..
    } = edge
    else {
        return None;
    };
    let turn = edge_sweep(edge);
    let forward = (turn >= 0.0) == (dot(*own, axis) >= 0.0);
    Some((if forward { *start } else { *end }, turn.abs()))
}

const BAD: &str = "a boundary edge of its face is malformed";

/// One sampled edge as a line, an arc, a circle, or a piece of an ellipse.
fn edge(row: &Value) -> Result<Edge, String> {
    let mid = v3(row.get("interior")).ok_or(BAD)?;
    let start = v3(row.get("start")).ok_or("a boundary edge of its face has no end position")?;
    let end = v3(row.get("end")).ok_or("a boundary edge of its face has no end position")?;
    let tangent = v3(row.get("tangent")).and_then(unit);
    let chord = sub(end, start);
    if norm(chord) <= NEAR {
        // A closed edge: the circle whose diameter runs from its end to its far point.
        let diameter = sub(mid, start);
        let tangent = tangent.ok_or("a closed boundary edge of its face has no tangent")?;
        let radius = norm(diameter) / 2.0;
        let straight = unit(diameter).ok_or(BAD)?;
        if radius <= NEAR || dot(straight, tangent).abs() > ANGLE {
            return Err("a closed boundary edge of its face is not a circle".to_owned());
        }
        // A whole ellipse that starts on one of its axes has the same samples.
        if ellipse::on_one(row) {
            return Err("a closed boundary edge of its face is not a circle".to_owned());
        }
        let axis = unit(cross(diameter, tangent)).ok_or(BAD)?;
        return Ok(Edge::Circle {
            start,
            mid,
            center: scale(add(start, mid), 0.5),
            radius,
            axis,
        });
    }
    let along = cross(sub(mid, start), chord);
    if norm(along) <= NEAR * norm(chord) {
        let t = dot(sub(mid, start), chord) / dot(chord, chord);
        if !(0.0..=1.0).contains(&t) {
            return Err(BAD.to_owned());
        }
        if let Some(tangent) = tangent {
            if (dot(unit(chord).ok_or(BAD)?, tangent).abs() - 1.0).abs() > ANGLE {
                return Err(BAD.to_owned());
            }
        }
        return Ok(Edge::Line { start, end });
    }
    // The circle through the ends and the midpoint, if the tangent there is square to its
    // radius and along the chord, as it is on a circular arc.
    let (ab, ac) = (sub(mid, start), chord);
    let w = cross(ab, ac);
    let center = add(
        start,
        scale(
            add(
                scale(cross(w, ab), dot(ac, ac)),
                scale(cross(ac, w), dot(ab, ab)),
            ),
            1.0 / (2.0 * dot(w, w)),
        ),
    );
    let radius = norm(sub(center, start));
    let tangent = tangent
        .ok_or("a boundary edge of its face is neither a line nor an arc with a known tangent")?;
    let radial = unit(sub(mid, center)).ok_or(BAD)?;
    if !radius.is_finite()
        || dot(radial, tangent).abs() > ANGLE
        || norm(cross(unit(chord).ok_or(BAD)?, tangent)) > ANGLE
    {
        return Err("a boundary edge of its face is neither a line nor a circular arc".to_owned());
    }
    // An ellipse's piece that lies evenly about one of its axes has the samples of an arc.
    if let Some(piece) = ellipse::Ellipse::read(row)? {
        return Ok(Edge::Ellipse(piece));
    }
    Ok(Edge::Arc {
        start,
        mid,
        end,
        center,
        radius,
        axis: unit(w).ok_or(BAD)?,
    })
}

/// A point on the faces' plane and its unit normal, which every boundary point must lie on.
fn plane(faces: &[Boundary], points: &[V3]) -> Result<(V3, V3), String> {
    let origin = *points.first().ok_or("its face has no boundary")?;
    let far = points
        .iter()
        .copied()
        .max_by(|a, b| norm(sub(*a, origin)).total_cmp(&norm(sub(*b, origin))))
        .ok_or("its face has no boundary")?;
    let size = norm(sub(far, origin)).max(1.0);
    let line = unit(sub(far, origin));
    let third = line.and_then(|line| {
        points
            .iter()
            .copied()
            .map(|p| (p, norm(cross(line, sub(p, origin)))))
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .filter(|(_, off)| *off > NEAR * size)
            .map(|(p, _)| p)
    });
    // A boundary of one circle, or of points on one line, takes its normal from the curve.
    let normal = match third {
        Some(third) => unit(cross(sub(far, origin), sub(third, origin))),
        None => faces
            .iter()
            .flat_map(|face| &face.edges)
            .find_map(|edge| match edge {
                Edge::Arc { axis, .. } | Edge::Circle { axis, .. } => Some(*axis),
                Edge::Ellipse(piece) => piece.normal(),
                Edge::Line { .. } => None,
            }),
    }
    .ok_or("its face boundary does not span a plane")?;
    let flat = NEAR * size;
    let off = points
        .iter()
        .map(|p| dot(sub(*p, origin), normal).abs())
        .fold(0.0, f64::max);
    if off > flat {
        // Say how far off, so a curved face (a cylinder wall has a boundary circle at each
        // end, in two planes) is told apart from a boundary only a rounding error off.
        return Err(format!(
            "its face boundary is not planar: its edges lie up to {off:.4} mm off the plane \
             through the first three (tolerance {flat:.5} mm), as on the wall of a cylinder \
             or another curved face; only a flat face can be sketched"
        ));
    }
    if faces
        .iter()
        .flat_map(|face| &face.edges)
        .any(|edge| match edge {
            Edge::Arc { axis, .. } | Edge::Circle { axis, .. } => {
                norm(cross(*axis, normal)) > ANGLE
            }
            Edge::Ellipse(piece) => piece
                .normal()
                .is_none_or(|axis| norm(cross(axis, normal)) > ANGLE),
            Edge::Line { .. } => false,
        })
    {
        return Err(
            "its face boundary is not planar: its circles and arcs are not square to one \
             plane (the two end circles of a cylinder wall face opposite ways), so it is a \
             curved face; only a flat face can be sketched"
                .to_owned(),
        );
    }
    Ok((origin, normal))
}

/// One closed loop of a face's boundary, flattened into the frame of its plane.
struct Ring {
    /// The area it encloses.
    size: f64,
    /// Points along it, enough to tell what lies inside it.
    polygon: Vec<[f64; 2]>,
    /// The face's edges it follows, by position in the face's edge list.
    edges: Vec<usize>,
}

/// The loops of a face chained from its edges, in the frame `origin`, `x`, `y`.
fn rings(face: &Boundary, origin: V3, x: V3, y: V3) -> Result<Vec<Ring>, String> {
    let normal = unit(cross(x, y)).ok_or("its face has no plane")?;
    let loops = loops(&face.edges)?;
    let flat = |p: V3| {
        let d = sub(p, origin);
        [dot(d, x), dot(d, y)]
    };
    let mut rings: Vec<Ring> = Vec::new();
    for ring in &loops {
        let mut twice = 0.0;
        let mut polygon = Vec::new();
        for &(index, forward) in ring {
            let edge = face.edges.get(index).ok_or(BAD)?;
            let (a, b) = edge.ends();
            let (from, to) = if forward { (a, b) } else { (b, a) };
            let (p, q) = (flat(from), flat(to));
            polygon.push(p);
            match edge {
                Edge::Line { .. } => twice += p[0] * q[1] - p[1] * q[0],
                Edge::Arc {
                    center,
                    radius,
                    axis,
                    ..
                } => {
                    let c = flat(*center);
                    let turn = edge_sweep(edge) * dot(*axis, normal).signum();
                    let turn = if forward { turn } else { -turn };
                    twice += radius * radius * turn + c[0] * (q[1] - p[1]) - c[1] * (q[0] - p[0]);
                    let first = (p[1] - c[1]).atan2(p[0] - c[0]);
                    for k in 1..ARC_STEPS {
                        let at = first + turn * f64::from(k) / f64::from(ARC_STEPS);
                        polygon.push([c[0] + radius * at.cos(), c[1] + radius * at.sin()]);
                    }
                }
                Edge::Ellipse(piece) => {
                    let c = flat(piece.center);
                    let swept = piece.swept(normal);
                    twice += if forward { swept } else { -swept } + c[0] * (q[1] - p[1])
                        - c[1] * (q[0] - p[0]);
                    polygon.extend(inner_points(piece, forward).map(flat));
                }
                Edge::Circle { center, radius, .. } => {
                    let c = flat(*center);
                    twice += TAU * radius * radius;
                    for k in 0..CIRCLE_STEPS {
                        let at = TAU * f64::from(k) / f64::from(CIRCLE_STEPS);
                        polygon.push([c[0] + radius * at.cos(), c[1] + radius * at.sin()]);
                    }
                }
            }
        }
        rings.push(Ring {
            size: twice.abs() / 2.0,
            polygon,
            edges: ring.iter().map(|&(index, _)| index).collect(),
        });
    }
    Ok(rings)
}

/// How many of the other rings each ring lies inside.
fn depths(rings: &[Ring]) -> Result<Vec<usize>, String> {
    rings
        .iter()
        .enumerate()
        .map(|(i, ring)| {
            let Some(at) = ring.polygon.first() else {
                return Err(BAD.to_owned());
            };
            Ok(rings
                .iter()
                .enumerate()
                .filter(|(j, other)| *j != i && inside(&other.polygon, *at))
                .count())
        })
        .collect()
}

/// The area of a face: its loops chained from its edges, with the loops inside an odd number
/// of others taken away, in the frame `origin`, `x`, `y`.
fn area(face: &Boundary, origin: V3, x: V3, y: V3) -> Result<f64, String> {
    let rings = rings(face, origin, x, y)?;
    let depth = depths(&rings)?;
    let total: f64 = rings
        .iter()
        .zip(&depth)
        .map(|(ring, depth)| {
            if depth % 2 == 0 {
                ring.size
            } else {
                -ring.size
            }
        })
        .sum();
    if total.is_finite() && total > 0.0 {
        Ok(total)
    } else {
        Err("its face has no positive area".to_owned())
    }
}

/// The profiles of the sketch of `faces` an extrude takes: every one of them when no face has a
/// hole, else each face's outer loop with its holes, so a loop inside another is a hole in the
/// extrude and not a disc it fills, as the faces the source extruded have them. Faces that share
/// an edge draw it twice, so no loop of theirs can be told from its double: they stay every
/// profile too, but only where they leave no hole between them.
fn selection(
    faces: &[Boundary],
    origin: V3,
    x: V3,
    y: V3,
    mapped: &super::sketch::Mapped,
) -> Result<Value, String> {
    let mut profiles = Vec::new();
    let mut holed = false;
    let mut before = 0usize;
    for face in faces {
        let rings = rings(face, origin, x, y)?;
        let depth = depths(&rings)?;
        let entities = |ring: &Ring| -> Vec<String> {
            ring.edges
                .iter()
                .map(|index| format!("face-edge-{}", before.saturating_add(*index)))
                .collect()
        };
        for (i, ring) in rings.iter().enumerate() {
            if depth.get(i).is_some_and(|depth| depth % 2 == 1) {
                continue;
            }
            let outer_depth = depth.get(i).copied().unwrap_or(0);
            let holes: Vec<Vec<String>> = rings
                .iter()
                .enumerate()
                .filter(|(j, hole)| {
                    depth.get(*j).copied() == Some(outer_depth.saturating_add(1))
                        && hole
                            .polygon
                            .first()
                            .is_some_and(|at| inside(&ring.polygon, *at))
                })
                .map(|(_, hole)| entities(hole))
                .collect();
            holed |= !holes.is_empty();
            profiles.push((entities(ring), holes));
        }
        before = before.saturating_add(face.edges.len());
    }
    // Each face taken with its own holes fills nothing, and no loop here has a double.
    if holed && !share_an_edge(faces) {
        return super::profile::whole_faces(profiles, mapped);
    }
    let sides = split_sides(faces);
    if share_an_edge(&sides) {
        let open = leave_a_hole(&sides, origin, x, y).map_err(|_| {
            "its profile is several faces that share an edge, and their common outline does not \
             close, so a hole between them is not ruled out; this is not supported yet"
                .to_owned()
        })?;
        if open {
            return Err(
                "its profile is several faces that share an edge and leave a hole, which is not \
                 supported yet"
                    .to_owned(),
            );
        }
    }
    Ok(json!({"type": "all"}))
}

/// The faces with every straight edge parted where an edge of another face ends on it, so that
/// sides that run together only in part have those parts in common.
fn split_sides(faces: &[Boundary]) -> Vec<Boundary> {
    let mut split = faces.to_vec();
    if faces.len() < 2 {
        return split;
    }
    for (i, face) in split.iter_mut().enumerate() {
        let ends: Vec<V3> = faces
            .iter()
            .enumerate()
            .filter(|(j, _)| *j != i)
            .flat_map(|(_, other)| &other.edges)
            .filter(|edge| !matches!(edge, Edge::Circle { .. }))
            .flat_map(|edge| {
                let (start, end) = edge.ends();
                [start, end]
            })
            .collect();
        face.edges = std::mem::take(&mut face.edges)
            .into_iter()
            .flat_map(|edge| {
                let Edge::Line { start, end } = edge else {
                    return vec![edge];
                };
                let mut cuts: Vec<(f64, V3)> = ends
                    .iter()
                    .filter(|&&at| {
                        !close(at, start) && !close(at, end) && on_segment(at, start, end)
                    })
                    .map(|&at| (norm(sub(at, start)), at))
                    .collect();
                cuts.sort_by(|a, b| a.0.total_cmp(&b.0));
                cuts.dedup_by(|a, b| close(a.1, b.1));
                let mut from = start;
                let mut pieces = Vec::with_capacity(cuts.len().saturating_add(1));
                for at in cuts.into_iter().map(|(_, at)| at).chain([end]) {
                    pieces.push(Edge::Line {
                        start: from,
                        end: at,
                    });
                    from = at;
                }
                pieces
            })
            .collect();
    }
    split
}

/// Whether `faces` together leave a hole: the edges only one of them has bound what they cover
/// together, and a loop of those inside another is a hole no face fills.
fn leave_a_hole(faces: &[Boundary], origin: V3, x: V3, y: V3) -> Result<bool, String> {
    let edges = faces
        .iter()
        .enumerate()
        .flat_map(|(i, face)| {
            face.edges.iter().filter(move |edge| {
                !faces.iter().enumerate().any(|(j, other)| {
                    j != i && other.edges.iter().any(|theirs| same_edge(edge, theirs))
                })
            })
        })
        .cloned()
        .collect();
    let outline = Boundary {
        source_id: None,
        edges,
        area: 0.0,
    };
    let rings = rings(&outline, origin, x, y)?;
    Ok(rings.iter().enumerate().any(|(i, ring)| {
        rings
            .iter()
            .enumerate()
            .any(|(j, other)| i != j && lies_inside(&ring.polygon, &other.polygon))
    }))
}

/// Whether one loop lies inside another, told by its first corner or side middle that is clear
/// of the other's line: loops that only touch have points in common.
fn lies_inside(ring: &[[f64; 2]], other: &[[f64; 2]]) -> bool {
    let sides = |polygon: &[[f64; 2]]| -> Vec<([f64; 2], [f64; 2])> {
        polygon
            .iter()
            .copied()
            .zip(polygon.iter().copied().cycle().skip(1))
            .collect()
    };
    let around = sides(other);
    sides(ring)
        .into_iter()
        .flat_map(|(a, b)| [a, [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0]])
        .find(|&at| {
            around
                .iter()
                .all(|&(a, b)| segment_distance(at, a, b) > NEAR)
        })
        .is_some_and(|at| inside(other, at))
}

/// Whether two edges are in the same place.
fn same_edge(a: &Edge, b: &Edge) -> bool {
    match (a, b) {
        (Edge::Line { start, end }, Edge::Line { start: c, end: d }) => {
            (close(*start, *c) && close(*end, *d)) || (close(*start, *d) && close(*end, *c))
        }
        (
            Edge::Arc {
                start, mid, end, ..
            },
            Edge::Arc {
                start: c,
                mid: m,
                end: d,
                ..
            },
        ) => {
            close(*mid, *m)
                && ((close(*start, *c) && close(*end, *d))
                    || (close(*start, *d) && close(*end, *c)))
        }
        (
            Edge::Circle { center, radius, .. },
            Edge::Circle {
                center: c,
                radius: r,
                ..
            },
        ) => close(*center, *c) && (radius - r).abs() <= NEAR,
        _ => false,
    }
}

/// Whether two of `faces` have an edge in the same place.
fn share_an_edge(faces: &[Boundary]) -> bool {
    faces.iter().enumerate().any(|(i, face)| {
        faces
            .iter()
            .skip(i.saturating_add(1))
            .flat_map(|other| &other.edges)
            .any(|b| face.edges.iter().any(|a| same_edge(a, b)))
    })
}

/// The points along an ellipse's piece between its ends, in the order it is walked.
fn inner_points(piece: &ellipse::Ellipse, forward: bool) -> impl Iterator<Item = V3> {
    let mut points = piece.points();
    if !forward {
        points.reverse();
    }
    points.pop();
    points.into_iter().skip(1)
}

const ARC_STEPS: u32 = 16;
const CIRCLE_STEPS: u32 = 64;

/// The signed angle an arc turns from its start through its midpoint to its end, about its axis.
fn edge_sweep(edge: &Edge) -> f64 {
    match edge {
        Edge::Arc {
            start,
            mid,
            end,
            center,
            axis,
            ..
        } => {
            signed_angle(sub(*start, *center), sub(*mid, *center), *axis)
                + signed_angle(sub(*mid, *center), sub(*end, *center), *axis)
        }
        _ => 0.0,
    }
}

/// Chains edges into closed loops, each as (edge index, whether it runs start to end).
fn loops(edges: &[Edge]) -> Result<Vec<Vec<(usize, bool)>>, String> {
    let mut left: Vec<usize> = Vec::new();
    let mut out = Vec::new();
    for (index, edge) in edges.iter().enumerate() {
        if matches!(edge, Edge::Circle { .. }) {
            out.push(vec![(index, true)]);
        } else {
            left.push(index);
        }
    }
    while let Some(first) = left.pop() {
        let (begin, mut at) = edges.get(first).ok_or(BAD)?.ends();
        let mut ring = vec![(first, true)];
        while !close(at, begin) {
            let mut next = left.iter().copied().filter(|&i| {
                edges.get(i).is_some_and(|edge| {
                    let (a, b) = edge.ends();
                    close(a, at) || close(b, at)
                })
            });
            let (Some(found), None) = (next.next(), next.next()) else {
                return Err("its face boundary does not close into loops".to_owned());
            };
            left.retain(|&i| i != found);
            let (a, b) = edges.get(found).ok_or(BAD)?.ends();
            let forward = close(a, at);
            at = if forward { b } else { a };
            ring.push((found, forward));
        }
        out.push(ring);
    }
    Ok(out)
}

fn close(a: V3, b: V3) -> bool {
    norm(sub(a, b)) <= NEAR
}

/// Whether `p` is inside the polygon (even-odd).
fn inside(polygon: &[[f64; 2]], p: [f64; 2]) -> bool {
    let mut inside = false;
    let n = polygon.len();
    for i in 0..n {
        let (Some(a), Some(b)) = (polygon.get(i), polygon.get((i + 1) % n)) else {
            continue;
        };
        if (a[1] > p[1]) != (b[1] > p[1])
            && p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0]
        {
            inside = !inside;
        }
    }
    inside
}

/// Whether the replayed edge name `edge`, the names of the faces it joins separated by `|`,
/// names the face `face`. SolidCraft numbers the pieces an edge is split into with a `~` and the
/// number after a name, as in `wall|top~2`; every piece of an edge joins the same faces. A name
/// one of the body's `faces` carries in full is that face, and not a piece.
fn joins_face(edge: &str, face: &str, faces: &[ReplayedFace]) -> bool {
    edge.split('|').any(|name| {
        name == face
            || (name.rsplit_once('~').is_some_and(|(head, piece)| {
                head == face && !piece.is_empty() && piece.bytes().all(|byte| byte.is_ascii_digit())
            }) && !faces.iter().any(|other| other.name == name))
    })
}

/// Finds each mapped face among the faces SolidCraft rebuilt before the extrude, and says
/// whether the sketch has to be mirrored to run along their outward normal.
#[cfg(test)]
fn prove(proof: &Proof, replay: &Replay) -> Result<bool, String> {
    prove_for_outcome(proof, replay, None)
}

/// Attach unresolved source picks to the report without changing the refusal text.
pub(crate) fn prove_for_outcome(
    proof: &Proof,
    replay: &Replay,
    outcome: Option<&mut dutchman_core::FeatureOutcome>,
) -> Result<bool, String> {
    let mut selected = Vec::new();
    let result = prove_covered(proof, replay, &mut selected);
    if let Some(outcome) = outcome {
        outcome.selected_face_ids = selected;
    }
    result
}

fn prove_covered(
    proof: &Proof,
    replay: &Replay,
    selected: &mut Vec<String>,
) -> Result<bool, String> {
    if !proof.input_faces.is_empty() {
        const INCOMPLETE: &str = "through-next needs complete input face coverage: the stored faces do not uniquely account for every face rebuilt before it";
        let count = replay
            .faces
            .iter()
            .try_fold(0usize, |n, faces| n.checked_add(faces.len()))
            .ok_or(INCOMPLETE)?;
        if proof.input_faces.len() > FACES || count != proof.input_faces.len() {
            return Err(INCOMPLETE.to_owned());
        }
        let mut used = std::collections::BTreeSet::new();
        for face in &proof.input_faces {
            let (_, identities) = prove_selected(face, replay, selected)?;
            for identity in identities {
                if !used.insert(identity) {
                    return Err(INCOMPLETE.to_owned());
                }
            }
        }
        if used.len() != count {
            return Err(INCOMPLETE.to_owned());
        }
    }
    prove_selected(proof, replay, selected).map(|(mirrored, _)| mirrored)
}

fn prove_selected(
    proof: &Proof,
    replay: &Replay,
    selected: &mut Vec<String>,
) -> Result<(bool, Vec<(usize, usize)>), String> {
    if replay.faces.len() != replay.bodies.len() {
        return Err("SolidCraft's replay of the history before it has no faces".to_owned());
    }
    let normal = unit(cross(proof.x, proof.y)).ok_or("its face has no plane")?;
    let mut sides = Vec::new();
    let mut identities = Vec::new();
    for face in &proof.faces {
        // SolidCraft measures a face with curved edges from its mesh, a little under the exact
        // area, so those faces are compared to a percent and the edges decide.
        let curved = face
            .edges
            .iter()
            .any(|edge| !matches!(edge, Edge::Line { .. }));
        let slack = if curved {
            crate::tolerances::FACE_AREA_CURVED
        } else {
            crate::tolerances::FACE_AREA_STRAIGHT
        };
        let mut found = Vec::new();
        // The nearest in area of the faces on its plane, for the reason a face is not found.
        let mut nearest: Option<Nearest<'_>> = None;
        for (body_index, ((_, edges), faces)) in replay.bodies.iter().zip(&replay.faces).enumerate()
        {
            for (face_index, candidate) in faces.iter().enumerate() {
                let cylindrical = if proof.cylindrical_terminal {
                    Some(cylinder_carrier(face, false)?)
                } else {
                    None
                };
                let outward = if let Some(source) = &cylindrical {
                    let Some(rebuilt) = candidate.cylinder else {
                        continue;
                    };
                    let delta = sub(rebuilt.origin, source.origin);
                    if (dot(rebuilt.axis, source.axis).abs() - 1.0).abs() > ANGLE
                        || (rebuilt.radius - source.radius).abs() > NEAR
                        || norm(sub(delta, scale(source.axis, dot(delta, source.axis)))) > NEAR
                    {
                        continue;
                    }
                    normal
                } else {
                    let Some(outward) = candidate.normal.and_then(unit) else {
                        continue;
                    };
                    if (dot(outward, normal).abs() - 1.0).abs() > ANGLE
                        || dot(sub(candidate.point, proof.origin), normal).abs()
                            > crate::tolerances::FACE_PLANE_MM
                    {
                        continue;
                    }
                    outward
                };
                let off = (candidate.area - face.area).abs();
                if nearest.is_none_or(|(best, _, _, _)| off < best) {
                    nearest = Some((off, candidate, edges, faces));
                }

                // Its edges are the face's, no more and no fewer.
                let named: Vec<&ReplayedEdge> = edges
                    .iter()
                    .filter(|rebuilt| {
                        joins_face(&rebuilt.name, &candidate.name, faces)
                            || (cylindrical.is_none()
                                && inherited_side(face, candidate, outward, rebuilt))
                    })
                    .collect();
                if proof.entry.is_some()
                    && !proof.placements.is_empty()
                    && candidate.area >= face.area
                    && contains_hole_face(proof, face, candidate, &named)
                {
                    found.push((dot(outward, normal) < 0.0, (body_index, face_index)));
                    continue;
                }
                if off > slack * face.area.max(1.0) {
                    continue;
                }
                // Part of a cylinder has straight sides, and those are edges like any other.
                let whole = |source: &&Cylinder| source.curved.iter().any(|c| c.3);
                let bounded = if let Some(source) = cylindrical.as_ref().filter(whole) {
                    // A whole cylinder has no physical axial boundary. Kernels may
                    // expose a parameter seam, whose azimuth is arbitrary on replay.
                    // Prove such edges lie on the same carrier between its two rims.
                    let physical: Vec<&ReplayedEdge> = named
                        .iter()
                        .copied()
                        .filter(|edge| {
                            let delta = sub(edge.end, edge.start);
                            let axial =
                                norm(cross(delta, source.axis)) <= NEAR && norm(delta) > NEAR;
                            let on = |p: V3| {
                                let d = sub(p, source.origin);
                                let h = dot(d, source.axis);
                                h >= source.low - NEAR
                                    && h <= source.high + NEAR
                                    && (norm(sub(d, scale(source.axis, h))) - source.radius).abs()
                                        <= NEAR
                            };
                            !(source.curved.iter().all(|c| c.3)
                                && axial
                                && on(edge.start)
                                && on(edge.mid)
                                && on(edge.end))
                        })
                        .collect();
                    let mut rims = face.clone();
                    rims.edges.retain(|edge| !matches!(edge, Edge::Line { .. }));
                    bounds(&rims, &physical)
                } else {
                    bounds(face, &named)
                };
                if bounded {
                    found.push((dot(outward, normal) < 0.0, (body_index, face_index)));
                }
            }
        }
        match found.as_slice() {
            [(side, identity)] => {
                sides.push(*side);
                identities.push(*identity);
            }
            [] => {
                selected.extend(face.source_id.clone());
                return Err(not_found(face, nearest));
            }
            _ => {
                return Err(
                    "its face matches several faces SolidCraft rebuilds before it".to_owned(),
                )
            }
        }
    }
    let mirrored = sides.first().copied().ok_or("its face is not found")?;
    if moved_cylinder::moves_others(proof, replay, &identities)? {
        return Err(MOVE_NOT_FLAT.to_owned());
    }
    if sides.iter().any(|side| *side != mirrored) {
        return Err("its faces do not face the same way".to_owned());
    }
    Ok((mirrored, identities))
}

/// Reuse the planar boundary and clearance checks for a merged hole entry.
/// Only measured circular carriers or proven straight edges describe a rebuilt boundary.
fn contains_hole_face(
    proof: &Proof,
    source: &Boundary,
    candidate: &ReplayedFace,
    named: &[&ReplayedEdge],
) -> bool {
    let mut edges = Vec::new();
    if named.is_empty() || named.len() > EDGES {
        return false;
    }
    for rebuilt in named {
        let edge = if is_straight(rebuilt) {
            Edge::Line {
                start: rebuilt.start,
                end: rebuilt.end,
            }
        } else if let Some(circle) = &rebuilt.circle {
            if circle.whole {
                Edge::Circle {
                    start: rebuilt.start,
                    mid: rebuilt.mid,
                    center: circle.center,
                    radius: circle.radius,
                    axis: circle.axis,
                }
            } else {
                Edge::Arc {
                    start: rebuilt.start,
                    mid: rebuilt.mid,
                    end: rebuilt.end,
                    center: circle.center,
                    radius: circle.radius,
                    axis: circle.axis,
                }
            }
        } else {
            return false;
        };
        edges.push(edge);
    }
    let boundary = Boundary {
        source_id: None,
        edges,
        area: candidate.area,
    };
    let Some(normal) = unit(cross(proof.x, proof.y)) else {
        return false;
    };
    let Ok(rings) = planar_rings(&boundary, proof.origin, normal, proof.x, proof.y) else {
        return false;
    };
    let sagitta = boundary
        .edges
        .iter()
        .map(|edge| match edge {
            Edge::Line { .. } => 0.0,
            Edge::Arc { radius, .. } => {
                radius * (1.0 - (edge_sweep(edge).abs() / f64::from(ARC_STEPS) / 2.0).cos())
            }
            Edge::Circle { radius, .. } => {
                radius * (1.0 - (TAU / f64::from(CIRCLE_STEPS) / 2.0).cos())
            }
            Edge::Ellipse(piece) => piece.sagitta(),
        })
        .fold(0.0, f64::max);
    let entry = EntryFace {
        point: proof.origin,
        normal,
        proof: proof.clone(),
        rings,
        sagitta,
    };
    let Ok(source_rings) = planar_rings(source, proof.origin, normal, proof.x, proof.y) else {
        return false;
    };
    proof.placements.iter().all(|p| entry.contains(*p))
        && source_rings.iter().flatten().all(|&[u, v]| {
            entry.contains(add(proof.origin, add(scale(proof.x, u), scale(proof.y, v))))
        })
}

/// A circular face of radius 10 at height `z` for a sketch feature `sketch`, as a mapped face
/// profile would hold it, for the tests of the history proof.
#[cfg(test)]
pub(super) fn testing_disc(z: f64, sketch: u64) -> Proof {
    let at = |x: f64, y: f64| [x, y, z];
    Proof {
        sketch,
        name: format!("Face Sketch{sketch}"),
        origin: at(0.0, 0.0),
        x: [1.0, 0.0, 0.0],
        y: [0.0, 1.0, 0.0],
        faces: vec![Boundary {
            source_id: None,
            edges: vec![Edge::Circle {
                start: at(10.0, 0.0),
                mid: at(-10.0, 0.0),
                center: at(0.0, 0.0),
                radius: 10.0,
                axis: [0.0, 0.0, 1.0],
            }],
            area: std::f64::consts::PI * 100.0,
        }],
        entry: None,
        placements: Vec::new(),
        input_faces: Vec::new(),
        inferred_target: false,
        inferred_body: false,
        cylindrical_terminal: false,
        transform_refusal: None,
        mirrored_start: None,
        world_side: false,
        inferred_point_side: false,
        datum_entry: false,
        carried: None,
    }
}

/// Another plane on the rebuilt bodies that carries a face the same as a mapped face moved
/// along its normal: a face of the same boundary at the other end of a prism, say.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Cap {
    /// How far along the face's normal the plane is from the mapped face's.
    pub(crate) shift: f64,
    /// Whether the sketch has to be mirrored to run along that face's outward normal.
    pub(crate) mirrored: bool,
}

/// How close, in millimeters, the end of an extrude must come to the plane of a face the next
/// feature starts from.
const END_MM: f64 = 1e-3;

fn moved(edge: &Edge, by: V3) -> Edge {
    match edge {
        Edge::Line { start, end } => Edge::Line {
            start: add(*start, by),
            end: add(*end, by),
        },
        Edge::Arc {
            start,
            mid,
            end,
            center,
            radius,
            axis,
        } => Edge::Arc {
            start: add(*start, by),
            mid: add(*mid, by),
            end: add(*end, by),
            center: add(*center, by),
            radius: *radius,
            axis: *axis,
        },
        Edge::Circle {
            start,
            mid,
            center,
            radius,
            axis,
        } => Edge::Circle {
            start: add(*start, by),
            mid: add(*mid, by),
            center: add(*center, by),
            radius: *radius,
            axis: *axis,
        },
        Edge::Ellipse(piece) => Edge::Ellipse(piece.moved(by)),
    }
}

impl Proof {
    /// The unit normal of the sketch as first written: `origin → x × y`.
    fn normal(&self) -> Option<V3> {
        unit(cross(self.x, self.y))
    }

    /// Where the face's plane is along its own normal, and that normal.
    pub(crate) fn height(&self) -> Option<(V3, f64)> {
        let normal = self.normal()?;
        Some((normal, dot(self.origin, normal)))
    }

    /// The same face `by` millimeters along its normal.
    pub(crate) fn shifted(&self, by: f64) -> Option<Proof> {
        let offset = scale(self.normal()?, by);
        let mut moved_proof = self.clone();
        moved_proof.origin = add(self.origin, offset);
        for face in &mut moved_proof.faces {
            face.edges = face.edges.iter().map(|edge| moved(edge, offset)).collect();
        }
        Some(moved_proof)
    }
}

/// The other planes of the replay that hold the face again: each one a face of the same
/// boundary and area on a parallel plane, found exactly as [`prove`] finds the mapped face.
/// The recorded face and these are the same shape, so which one an extrude starts from is for
/// the result to say; every one here is still a real face of the rebuilt body.
pub(crate) fn caps(proof: &Proof, replay: &Replay) -> Vec<Cap> {
    const MOST: usize = 16;
    let Some(normal) = proof.normal() else {
        return Vec::new();
    };
    let mut offsets: Vec<f64> = Vec::new();
    for candidate in replay.faces.iter().flatten() {
        let Some(outward) = candidate.normal.and_then(unit) else {
            continue;
        };
        if (dot(outward, normal).abs() - 1.0).abs() > ANGLE {
            continue;
        }
        let by = dot(sub(candidate.point, proof.origin), normal);
        if by.abs() <= crate::tolerances::FACE_PLANE_MM
            || offsets
                .iter()
                .any(|seen| (seen - by).abs() <= crate::tolerances::FACE_PLANE_MM)
        {
            continue;
        }
        offsets.push(by);
        if offsets.len() >= MOST {
            break;
        }
    }
    offsets
        .into_iter()
        .filter_map(|shift| {
            let mirrored = prove_for_outcome(&proof.shifted(shift)?, replay, None).ok()?;
            Some(Cap { shift, mirrored })
        })
        .collect()
}

/// Which of the faces an extrude may start from (the mapped one, `exact`, or one of `caps`)
/// leaves its far end on the plane the next feature's face `next` lies on, when `length` is how
/// far the extrude runs. `None` unless exactly one does: the next feature's own face is a
/// position the source records, so it settles which end the extrude grew.
pub(crate) fn cap_ending_at(
    proof: &Proof,
    exact: bool,
    caps: &[Cap],
    length: f64,
    next: &Proof,
) -> Option<Option<Cap>> {
    let (normal, at) = proof.height()?;
    let (next_normal, _) = next.height()?;
    if (dot(normal, next_normal).abs() - 1.0).abs() > ANGLE {
        return None;
    }
    // The next face's plane is the same plane whichever way its own normal points.
    let target = dot(next.origin, normal);
    let ends = |shift: f64, mirrored: bool| {
        let run = if mirrored { -length } else { length };
        ((at + shift + run) - target).abs() <= END_MM
    };
    let mut found: Vec<Option<Cap>> = Vec::new();
    if ends(0.0, exact) {
        found.push(None);
    }
    found.extend(
        caps.iter()
            .filter(|cap| ends(cap.shift, cap.mirrored))
            .map(|cap| Some(*cap)),
    );
    match found.as_slice() {
        [one] => Some(*one),
        _ => None,
    }
}

/// A rebuilt face with how far its area is off, and the edges and faces of its body.
type Nearest<'a> = (
    f64,
    &'a ReplayedFace,
    &'a [ReplayedEdge],
    &'a [ReplayedFace],
);

/// Why a face is not among the rebuilt ones: the face on its plane nearest in area, and how its
/// edges differ.
fn not_found(face: &Boundary, nearest: Option<Nearest<'_>>) -> String {
    let head = format!(
        "its face ({:.4} mm2, {} source boundary edges before joining collinear lines) is not among the faces SolidCraft rebuilds \
         before it",
        face.area,
        face.edges.len()
    );
    let Some((_, candidate, edges, faces)) = nearest else {
        return format!("{head}: none lies on its plane");
    };
    let named: Vec<&ReplayedEdge> = edges
        .iter()
        .filter(|rebuilt| joins_face(&rebuilt.name, &candidate.name, faces))
        .collect();
    let unmatched = face
        .edges
        .iter()
        .position(|edge| !named.iter().any(|rebuilt| lies_on(edge, rebuilt)));
    let detail = match unmatched {
        Some(k) => {
            let shown = |p: V3| format!("({:.3}, {:.3}, {:.3})", p[0], p[1], p[2]);
            let mine = face.edges.get(k).map_or_else(String::new, |edge| {
                let (a, b) = edge.ends();
                let kind = match edge {
                    Edge::Line { .. } => "line",
                    Edge::Arc { .. } => "arc",
                    Edge::Circle { .. } => "circle",
                    Edge::Ellipse(_) => "ellipse",
                };
                format!("{kind} {}-{} long {:.4}", shown(a), shown(b), edge.length())
            });
            let theirs: Vec<String> = named
                .iter()
                .take(4)
                .map(|rebuilt| {
                    format!(
                        "{}-{} long {:.4}",
                        shown(rebuilt.start),
                        shown(rebuilt.end),
                        rebuilt.length
                    )
                })
                .collect();
            format!(
                "its edge {k} of {} ({mine}) has no match among [{}]",
                face.edges.len(),
                theirs.join("; ")
            )
        }
        None => "its edges all match".to_owned(),
    };
    format!(
        "{head}: the nearest face on its plane is {:.4} mm2 with {} rebuilt edges before joining collinear lines, and {detail}",
        candidate.area,
        named.len()
    )
}

/// Whether a straight rebuilt edge that the candidate's name does not list still bounds it: a
/// later feature can rename the edges it splits, so a side of the face may carry another name.
/// Only an edge in the candidate's plane that lies wholly within a joined straight run of the
/// source outline counts; an edge anywhere else on the plane belongs to another face and is
/// ignored, and an edge running past the source run keeps the boundaries from matching.
fn inherited_side(
    face: &Boundary,
    candidate: &ReplayedFace,
    normal: V3,
    rebuilt: &ReplayedEdge,
) -> bool {
    if !is_straight(rebuilt)
        || unit(normal).is_none()
        || [rebuilt.start, rebuilt.mid, rebuilt.end]
            .iter()
            .any(|p| dot(sub(*p, candidate.point), normal).abs() > crate::tolerances::FACE_PLANE_MM)
    {
        return false;
    }
    let runs = straight_runs(
        face.edges
            .iter()
            .filter_map(|edge| match edge {
                Edge::Line { start, end } => Some((*start, *end)),
                _ => None,
            })
            .collect(),
    );
    runs.iter().any(|(a, b)| {
        [rebuilt.start, rebuilt.mid, rebuilt.end]
            .iter()
            .all(|p| on_segment(*p, *a, *b))
    })
}

/// Whether `p` lies on the segment from `start` to `end`.
fn on_segment(p: V3, start: V3, end: V3) -> bool {
    let along = sub(end, start);
    let t = dot(sub(p, start), along) / dot(along, along);
    (-1e-6..=1.0 + 1e-6).contains(&t) && norm(sub(p, add(start, scale(along, t)))) <= 1e-4
}

/// Whether SolidCraft's edge is a straight line: not a measured circle, its midpoint on its
/// chord between the ends, and no longer than the chord.
fn is_straight(edge: &ReplayedEdge) -> bool {
    let chord = sub(edge.end, edge.start);
    let length = norm(chord);
    edge.circle.is_none()
        && length > NEAR
        && norm(cross(sub(edge.mid, edge.start), chord)) / length <= NEAR
        && dot(sub(edge.mid, edge.start), sub(edge.end, edge.mid)) >= 0.0
        && (edge.length - length).abs() <= NEAR
}

/// Join only endpoint-connected, forward-running pieces of the same straight carrier.
/// Keep every original endpoint so repeated joins cannot gradually erase a bend.
fn straight_runs(lines: Vec<(V3, V3)>) -> Vec<(V3, V3)> {
    let mut runs: Vec<(V3, V3, Vec<V3>)> =
        lines.into_iter().map(|(a, b)| (a, b, vec![a, b])).collect();
    loop {
        let mut join = None;
        'pairs: for (i, (a, b, points)) in runs.iter().enumerate() {
            for (j, (c, d, other)) in runs.iter().enumerate().skip(i + 1) {
                for (start, at, next, end) in [
                    (*a, *b, *c, *d),
                    (*a, *b, *d, *c),
                    (*b, *a, *c, *d),
                    (*b, *a, *d, *c),
                ] {
                    if !close(at, next) || dot(sub(at, start), sub(end, next)) <= 0.0 {
                        continue;
                    }
                    let direction = sub(end, start);
                    let length = norm(direction);
                    if length <= NEAR {
                        continue;
                    }
                    let on = |p: &V3| norm(cross(sub(*p, start), direction)) / length <= NEAR;
                    if points.iter().chain(other).all(on) {
                        join = Some((i, j, start, end));
                        break 'pairs;
                    }
                }
            }
        }
        let Some((i, j, start, end)) = join else {
            break;
        };
        let (_, _, other) = runs.remove(j);
        if let Some(run) = runs.get_mut(i) {
            run.0 = start;
            run.1 = end;
            run.2.extend(other);
        }
    }
    runs.into_iter().map(|(a, b, _)| (a, b)).collect()
}

/// Whether `named`, the edges SolidCraft names for a face, are exactly the face's edges: each
/// lies along one of them, and together they run its whole length. SolidCraft may split a
/// circle in two, and measures a curved edge from its mesh: a short arc can come back as a
/// single chord. Straight runs are joined on both sides before comparing endpoints;
/// an arc or circle is covered by the turn its pieces span about its center.
fn bounds(face: &Boundary, named: &[&ReplayedEdge]) -> bool {
    let source_lines = straight_runs(
        face.edges
            .iter()
            .filter_map(|edge| match edge {
                Edge::Line { start, end } => Some((*start, *end)),
                _ => None,
            })
            .collect(),
    );
    let mut line_pieces = Vec::new();
    let mut curved = Vec::new();
    for rebuilt in named {
        if is_straight(rebuilt)
            && source_lines.iter().any(|(a, b)| {
                let direction = sub(*b, *a);
                [rebuilt.start, rebuilt.end]
                    .iter()
                    .all(|p| norm(cross(sub(*p, *a), direction)) / norm(direction) <= NEAR)
            })
        {
            line_pieces.push((rebuilt.start, rebuilt.end));
        } else {
            curved.push(*rebuilt);
        }
    }
    let rebuilt_lines = straight_runs(line_pieces);
    if source_lines.len() != rebuilt_lines.len()
        || source_lines.iter().any(|(a, b)| {
            rebuilt_lines
                .iter()
                .filter(|(c, d)| {
                    (close(*a, *c) && close(*b, *d)) || (close(*a, *d) && close(*b, *c))
                })
                .count()
                != 1
        })
    {
        return false;
    }
    let mut covered = vec![0.0; face.edges.len()];
    for rebuilt in curved {
        let mut along = face
            .edges
            .iter()
            .enumerate()
            .filter(|(_, edge)| lies_on(edge, rebuilt));
        let (Some((k, edge)), None) = (along.next(), along.next()) else {
            return false;
        };
        let part = match edge {
            Edge::Line { .. } => rebuilt.length,
            Edge::Ellipse(piece) => piece.covered_by(rebuilt),
            Edge::Arc { .. } | Edge::Circle { .. } => piece_turn(edge, rebuilt).unwrap_or(0.0),
        };
        if let Some(total) = covered.get_mut(k) {
            *total += part;
        }
    }
    face.edges
        .iter()
        .zip(&covered)
        .all(|(edge, total)| match edge {
            Edge::Line { .. } => *total == 0.0,
            Edge::Arc { .. } => (total - edge_sweep(edge).abs()).abs() <= TURN_SLACK,
            Edge::Circle { .. } => (total - TAU).abs() <= TURN_SLACK,
            Edge::Ellipse(piece) => (total - piece.turn().abs()).abs() <= TURN_SLACK,
        })
}

/// How far apart, in radians, the turn a curved edge's rebuilt pieces span may be from its own.
const TURN_SLACK: f64 = crate::tolerances::FACE_TURN_RAD;

/// The center, radius and axis of a round edge.
fn carrier(edge: &Edge) -> Option<(V3, f64, V3)> {
    match edge {
        Edge::Line { .. } | Edge::Ellipse(_) => None,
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
        } => Some((*center, *radius, *axis)),
    }
}

/// The turn, about a curved edge's center, that one rebuilt piece of it spans: from its start
/// through its midpoint to its end. A piece that closes on itself spans a whole turn.
fn piece_turn(edge: &Edge, rebuilt: &ReplayedEdge) -> Option<f64> {
    let (center, _, axis) = carrier(edge)?;
    let first = signed_angle(sub(rebuilt.start, center), sub(rebuilt.mid, center), axis);
    let second = signed_angle(sub(rebuilt.mid, center), sub(rebuilt.end, center), axis);
    Some(first.abs() + second.abs())
}

/// Whether SolidCraft's edge, by its ends and midpoint, lies along the sampled `edge`. A curved
/// edge's piece has its ends on the circle, within the edge's own turn; its midpoint may sit
/// inside the circle by as much as a chord spanning the piece's turn would, and its length
/// lies between that chord's and the arc's.
fn lies_on(edge: &Edge, rebuilt: &ReplayedEdge) -> bool {
    match edge {
        Edge::Line { start, end } => [rebuilt.start, rebuilt.mid, rebuilt.end]
            .into_iter()
            .all(|p| on_segment(p, *start, *end)),
        Edge::Ellipse(piece) => piece.holds(rebuilt),
        Edge::Arc { .. } | Edge::Circle { .. } => {
            let Some((center, radius, axis)) = carrier(edge) else {
                return false;
            };
            let Some(turn) = piece_turn(edge, rebuilt) else {
                return false;
            };
            let tolerance = crate::tolerances::FACE_ARC_RADIUS * radius.max(1.0);
            let on = |p: V3| (norm(sub(p, center)) - radius).abs() <= tolerance;
            let half = (turn / 2.0).min(std::f64::consts::FRAC_PI_2);
            let inner = radius * half.cos() - tolerance;
            let from_center = norm(sub(rebuilt.mid, center));
            let chord = 2.0 * radius * half.sin();
            let planar = dot(sub(rebuilt.mid, center), axis).abs() <= tolerance
                && dot(sub(rebuilt.start, center), axis).abs() <= tolerance;
            on(rebuilt.start)
                && on(rebuilt.end)
                && planar
                && (inner..=radius + tolerance).contains(&from_center)
                && (chord - tolerance..=radius * turn + tolerance).contains(&rebuilt.length)
                && [rebuilt.start, rebuilt.mid, rebuilt.end]
                    .into_iter()
                    .all(|p| within_turn(edge, center, axis, p))
        }
    }
}

/// Whether `p` lies, about `center`, within the turn of `edge`: anywhere for a circle, within
/// the arc's own turn (give or take its ends) for an arc.
fn within_turn(edge: &Edge, center: V3, axis: V3, p: V3) -> bool {
    let Edge::Arc { start, .. } = edge else {
        return true;
    };
    let turn = edge_sweep(edge);
    let at = signed_angle(sub(*start, center), sub(p, center), axis);
    let from_start = if turn >= 0.0 { at } else { -at };
    let from_start = if from_start < -1e-3 {
        from_start + TAU
    } else {
        from_start
    };
    from_start <= turn.abs() + 1e-3
}

fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn scale(a: V3, k: f64) -> V3 {
    [a[0] * k, a[1] * k, a[2] * k]
}

fn norm(a: V3) -> f64 {
    dot(a, a).sqrt()
}

/// The angle from `a` to `b` about `axis`, in (-pi, pi].
fn signed_angle(a: V3, b: V3, axis: V3) -> f64 {
    dot(cross(a, b), axis).atan2(dot(a, b))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]

    use super::*;

    /// A flat face at height `z` with one straight-edged outline.
    fn flat(z: f64, ring: &[[f64; 2]]) -> (Value, EntryFace) {
        let edges = ring
            .iter()
            .zip(ring.iter().cycle().skip(1))
            .take(ring.len())
            .map(|(a, b)| Edge::Line {
                start: [a[0], a[1], z],
                end: [b[0], b[1], z],
            })
            .collect();
        let face = EntryFace {
            point: [ring[0][0], ring[0][1], z],
            normal: [0.0, 0.0, 1.0],
            rings: vec![ring.to_vec()],
            sagitta: 0.0,
            proof: Proof {
                sketch: 0,
                name: String::new(),
                origin: [0.0, 0.0, z],
                x: [1.0, 0.0, 0.0],
                y: [0.0, 1.0, 0.0],
                faces: vec![Boundary {
                    edges,
                    area: 1.0,
                    source_id: None,
                }],
                entry: None,
                placements: Vec::new(),
                cylindrical_terminal: false,
                transform_refusal: None,
                mirrored_start: None,
                world_side: false,
                input_faces: Vec::new(),
                inferred_target: false,
                inferred_body: false,
                inferred_point_side: false,
                datum_entry: false,
                carried: None,
            },
        };
        (Value::Null, face)
    }

    fn square(z: f64, low: f64, high: f64) -> (Value, EntryFace) {
        flat(z, &[[low, low], [high, low], [high, high], [low, high]])
    }

    /// The same face with a square hole from `low` to `high` in it.
    fn pierced(mut face: (Value, EntryFace), low: f64, high: f64) -> (Value, EntryFace) {
        let hole = square(face.1.point[2], low, high).1.proof.faces[0]
            .edges
            .clone();
        face.1.proof.faces[0].edges.extend(hole);
        face
    }

    /// The enclosure of a 10 by 10 profile at height 10, swept down.
    const PROFILE: [V3; 4] = [
        [0.0, 0.0, 10.0],
        [10.0, 0.0, 10.0],
        [10.0, 10.0, 10.0],
        [0.0, 10.0, 10.0],
    ];
    const DOWN: V3 = [0.0, 0.0, -1.0];

    /// Whether an addition of [`PROFILE`] ends at the first of `faces`, 2 mm down.
    fn covered(faces: &[(Value, EntryFace)]) -> bool {
        next_coverage(faces, &[], 0, &PROFILE, DOWN, 2.0).is_ok()
    }

    /// The end of a cut of [`PROFILE`] through `faces`.
    fn cut(faces: &[(Value, EntryFace)]) -> Result<(usize, f64), String> {
        let (sweep, region) = cut_region(&PROFILE, DOWN).unwrap();
        cut_end(faces, &[], &sweep, &region).map(|(index, end, _)| (index, end))
    }

    /// The end of a cut outside `kept`, a rectangle drawn where [`PROFILE`] lies.
    fn outside_cut(faces: &[(Value, EntryFace)], kept: Vec<Curve>) -> Result<(usize, f64), String> {
        let (sweep, _) = cut_region(&PROFILE, DOWN).unwrap();
        cut_end(faces, &[], &sweep, &Region::Outside(kept)).map(|(index, end, _)| (index, end))
    }

    fn xyz(p: V3) -> Value {
        json!({"x": p[0], "y": p[1], "z": p[2]})
    }

    /// A point `radius` from the z axis at `turn` radians and height `z`.
    fn about_z(radius: f64, turn: f64, z: f64) -> V3 {
        [radius * turn.cos(), radius * turn.sin(), z]
    }

    /// An arc about the z axis over `turn` radians from the x axis; a whole circle for a full
    /// turn.
    fn ring_row(radius: f64, turn: f64, z: f64) -> Value {
        let middle = turn / 2.0;
        // A whole circle's tangent is the one where it closes.
        let at = if turn == TAU { 0.0 } else { middle };
        json!({"start": xyz(about_z(radius, 0.0, z)), "end": xyz(about_z(radius, turn, z)),
            "interior": xyz(about_z(radius, middle, z)),
            "tangent": xyz([-at.sin(), at.cos(), 0.0])})
    }

    fn line_row(start: V3, end: V3) -> Value {
        json!({"start": xyz(start), "end": xyz(end), "interior": xyz(scale(add(start, end), 0.5)),
            "tangent": xyz(sub(end, start))})
    }

    /// The point given for a face with the boundary `rows` on `surface`, when the state has one.
    fn round_point(rows: &[Value], surface: Option<Value>, planar: bool) -> Result<V3, String> {
        let edges: Vec<Value> = rows
            .iter()
            .enumerate()
            .map(|(k, row)| {
                let mut row = row.clone();
                row["edge"] = json!(format!("edge{k}"));
                row["faces"] = json!(["face"]);
                row
            })
            .collect();
        let geometry: Vec<Value> = surface
            .into_iter()
            .map(|surface| json!({"face": "face", "surface": surface, "reversed": false}))
            .collect();
        let model = json!({"feature_input_topologies": [{"id": "before", "input_of": "step",
            "faces": ["face"], "edge_geometry": edges, "face_geometry": geometry}]});
        let feature = json!({"id": "step"});
        let selection = json!({"state": "before", "faces": ["face"]});
        let ctx = Context::testing(&model);
        points_on(&feature, &selection, &ctx, planar).map(|points| points[0])
    }

    fn surface(kind: &str, sizes: Value) -> Option<Value> {
        let mut surface = json!({"kind": kind, "axis": xyz([0.0, 0.0, 1.0]),
            "ref_direction": xyz([1.0, 0.0, 0.0])});
        let at = if matches!(kind, "sphere" | "torus") {
            "center"
        } else {
            "origin"
        };
        surface[at] = xyz([0.0; 3]);
        for (key, value) in sizes.as_object().unwrap() {
            surface[key] = value.clone();
        }
        Some(surface)
    }

    fn assert_at(found: Result<V3, String>, expected: V3) {
        let found = found.unwrap();
        assert!(norm(sub(found, expected)) < 1e-9, "{found:?} {expected:?}");
    }

    #[test]
    fn a_face_between_two_equal_circles_takes_its_point_from_the_stated_surface() {
        let rims = [ring_row(4.0, TAU, -3.0), ring_row(4.0, TAU, 3.0)];
        let cylinder = |radius: f64| surface("cylinder", json!({ "radius": radius }));
        assert_at(round_point(&rims, cylinder(4.0), false), [-4.0, 0.0, 0.0]);
        let ball = surface("sphere", json!({"radius": 5.0}));
        assert_at(round_point(&rims, ball, false), [-5.0, 0.0, 0.0]);
        // Nothing says which surface it is, its circles are not on the stated one, or they
        // bound two pieces of it.
        let ring = surface("torus", json!({"major_radius": 4.0, "minor_radius": 3.0}));
        for unproven in [None, cylinder(5.0), ring] {
            let reason = round_point(&rims, unproven, false).unwrap_err();
            assert_eq!(reason, NOT_ROUND);
        }
    }

    #[test]
    fn a_cone_takes_a_point_only_where_its_boundary_leaves_one_face() {
        // Radius 4 at z = 0, 5 at z = 2 and 7 at z = 6; the tip is at z = -8.
        let cone = || {
            surface(
                "cone",
                json!({"radius": 4.0, "half_angle": 0.5_f64.atan(), "ratio": 1.0}),
            )
        };
        let band = [ring_row(5.0, TAU, 2.0), ring_row(7.0, TAU, 6.0)];
        assert_at(round_point(&band, cone(), false), [-6.0, 0.0, 4.0]);
        let mut seamed = band.to_vec();
        seamed.push(line_row([5.0, 0.0, 2.0], [7.0, 0.0, 6.0]));
        assert_at(round_point(&seamed, cone(), false), [-6.0, 0.0, 4.0]);
        // One circle is flat, and the cone inside it is not.
        let rim = [ring_row(5.0, TAU, 2.0)];
        assert_at(round_point(&rim, cone(), false), [-2.5, 0.0, -3.0]);
        assert_eq!(round_point(&rim, cone(), true).unwrap_err(), MOVE_NOT_FLAT);
        let ball = surface("sphere", json!({"radius": 29.0_f64.sqrt()}));
        assert_eq!(round_point(&rim, ball, false).unwrap_err(), NOT_ROUND);

        let quarter = TAU / 4.0;
        let piece = |upper: f64| {
            [
                ring_row(5.0, quarter, 2.0),
                ring_row(7.0, upper, 6.0),
                line_row([5.0, 0.0, 2.0], [7.0, 0.0, 6.0]),
                line_row([0.0, 5.0, 2.0], [0.0, 7.0, 6.0]),
            ]
        };
        assert_at(
            round_point(&piece(quarter), cone(), false),
            about_z(6.0, quarter / 2.0, 4.0),
        );
        // The upper arc runs the other way round, so the outline is not that of one piece.
        let around = round_point(&piece(quarter - TAU), cone(), false);
        assert_eq!(around.unwrap_err(), NOT_ROUND);
    }

    #[test]
    fn a_boundary_read_refuses_more_input_states_than_the_limit() {
        let feature = json!({"id": "feature"});
        let selection = json!({"state": "state#0", "faces": ["face"]});
        let read = |count: usize| {
            let states: Vec<Value> = (0..count)
                .map(|i| {
                    json!({"id": format!("state#{i}"), "input_of": "feature",
                        "faces": ["face"], "edge_geometry": []})
                })
                .collect();
            let model = json!({ "feature_input_topologies": states });
            boundaries(&feature, &selection, &Context::testing(&model)).err()
        };
        // At the limit the state is read, and only its missing edges refuse it.
        assert_eq!(read(10_000).as_deref(), Some(NO_EDGE_GEOMETRY));
        assert_eq!(
            read(10_001).as_deref(),
            Some("its input topology exceeds the face resolution limit")
        );
    }

    #[test]
    fn resolved_circular_edges_use_face_pick_samples() {
        let model = json!({"curves": [{"id": "rim", "geometry": {"kind": "solved", "value": {
            "kind": "circle", "center": {"x": 0.0, "y": 0.0, "z": 0.0},
            "axis": {"x": 0.0, "y": 0.0, "z": 1.0},
            "ref_direction": {"x": 1.0, "y": 0.0, "z": 0.0}, "radius": 3.0}}}]});
        let ctx = Context::testing(&model);
        let turned = |end: f64| {
            let row = json!({"carrier": {"curve": "rim", "param_range": [0.0, end]}});
            resolved_edge(&row, &ctx).unwrap()
        };
        assert!(matches!(turned(TAU), Edge::Circle { .. }));
        let top = turned(std::f64::consts::PI);
        let bottom = turned(-std::f64::consts::PI);
        let (start, end) = ([3.0, 0.0, 0.0], [-3.0, 0.0, 0.0]);
        let line = Edge::Line { start, end };
        assert!(!same_outline(&[top, line.clone()], &[bottom, line]));
    }

    #[test]
    fn complete_outlines_keep_arc_bulges_and_circle_carriers() {
        let (start, end) = ([-1.0, 0.0, 0.0], [1.0, 0.0, 0.0]);
        let arc = |mid| Edge::Arc {
            start,
            mid,
            end,
            center: [0.0; 3],
            radius: 1.0,
            axis: [0.0, 0.0, 1.0],
        };
        let line = Edge::Line { start, end };
        let upper = vec![arc([0.0, 1.0, 0.0]), line.clone()];
        let lower = vec![arc([0.0, -1.0, 0.0]), line];
        assert!(same_outline(&upper, &upper));
        assert!(!same_outline(&upper, &lower));
        let circle = |radius: f64| Edge::Circle {
            start: [radius, 0.0, 0.0],
            mid: [-radius, 0.0, 0.0],
            center: [0.0; 3],
            radius,
            axis: [0.0, 0.0, 1.0],
        };
        assert!(same_outline(&[circle(2.0)], &[circle(2.0)]));
        assert!(!same_outline(&[circle(2.0)], &[circle(3.0)]));
        let model = json!({"curves": [
            {"id": "s", "geometry": {"kind": "solved", "value": {"kind": "nurbs"}}}]});
        let ctx = Context::testing(&model);
        let reason = resolved_edge(&json!({"carrier": {"curve": "s"}}), &ctx).unwrap_err();
        assert!(reason.contains("nurbs"));
    }

    #[test]
    fn outline_containment_follows_the_arcs_rather_than_their_chords() {
        let normal = [0.0, 0.0, 1.0];
        let (u, v) = ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        // A 20 x 15 plate whose top side is a half circle that bulges out of it or into it.
        let line = |start: V3, end: V3| Edge::Line { start, end };
        let plate = |bulge: f64| {
            vec![
                line([-10.0, 0.0, 0.0], [10.0, 0.0, 0.0]),
                line([10.0, 0.0, 0.0], [10.0, 15.0, 0.0]),
                Edge::Arc {
                    start: [10.0, 15.0, 0.0],
                    mid: [0.0, 15.0 + 10.0 * bulge, 0.0],
                    end: [-10.0, 15.0, 0.0],
                    center: [0.0, 15.0, 0.0],
                    radius: 10.0,
                    axis: [0.0, 0.0, bulge],
                },
                line([-10.0, 15.0, 0.0], [-10.0, 0.0, 0.0]),
            ]
        };
        // Halfway along the first chord, just outside it: between the chord and the arc.
        let turn = std::f64::consts::PI / f64::from(ARC_STEPS) / 2.0;
        let depth = 10.0 * (1.0 + turn.cos()) / 2.0;
        for (bulge, expected) in [(1.0, true), (-1.0, false)] {
            let edges = plate(bulge);
            let corners = outline_points(&edges, normal, u, v).unwrap();
            let contains = |p: V3| outline_contains(&edges, &corners, u, v, p);
            let sliver = [depth * turn.cos(), 15.0 + bulge * depth * turn.sin(), 0.0];
            assert_eq!(contains(sliver), expected, "bulge {bulge}");
            assert!(contains([0.0, 2.0, 0.0]));
            assert!(!contains([0.0, 26.0, 0.0]));
            assert_eq!(contains([0.0, 20.0, 0.0]), expected);
            let point = outline_interior(&edges, normal).unwrap();
            assert!(contains(point), "{point:?}");
        }
        let circle = [Edge::Circle {
            start: [5.0, 0.0, 0.0],
            mid: [-5.0, 0.0, 0.0],
            center: [0.0; 3],
            radius: 5.0,
            axis: normal,
        }];
        let point = outline_interior(&circle, normal).unwrap();
        // Well clear of the rim, where the side face begins.
        assert!(norm(point) < 2.5, "{point:?}");
    }

    #[test]
    fn rounded_rectangle_matches_only_its_ordered_complete_boundary() {
        let mut edges = Vec::new();
        for i in 0..4 {
            let (sin, cos) = (f64::from(i) * std::f64::consts::FRAC_PI_2).sin_cos();
            let rotate = |x: f64, y: f64| [x * cos - y * sin, x * sin + y * cos, 0.0];
            let (start, end) = (rotate(2.0, -1.0), rotate(2.0, 1.0));
            edges.push(Edge::Line { start, end });
            let middle = 1.0 + 0.5_f64.sqrt();
            edges.push(Edge::Arc {
                start: end,
                mid: rotate(middle, middle),
                end: rotate(1.0, 2.0),
                center: rotate(1.0, 1.0),
                radius: 1.0,
                axis: [0.0, 0.0, 1.0],
            });
        }
        assert!(same_outline(&edges, &edges));
        let (normal, u, v) = ([0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        let points = outline_points(&edges, normal, u, v).unwrap();
        assert!(points.len() > edges.len());
        assert!(outline_contains(&edges, &points, u, v, [0.0; 3]));
        assert!(!outline_contains(&edges, &points, u, v, [3.0, 3.0, 0.0]));
        let mut reversed = edges.clone();
        reversed.reverse();
        assert!(same_outline(&edges, &reversed));
        let mut wrong = edges.clone();
        if let Some(Edge::Arc { mid, .. }) = wrong.get_mut(1) {
            *mid = [0.0; 3];
        }
        assert!(!same_outline(&edges, &wrong));
    }

    #[test]
    fn next_face_coverage_checks_the_profile_interior() {
        let mut faces = vec![square(8.0, 0.0, 10.0), square(0.0, 0.0, 10.0)];
        assert!(covered(&faces));
        // Boundary samples miss this earlier interior patch.
        faces.push(square(9.0, 3.0, 7.0));
        assert!(!covered(&faces));
        faces.pop();
        faces.push(square(9.0, 20.0, 22.0));
        assert!(covered(&faces));
        // A hole in the end lets part of the profile run on.
        let end = faces.remove(0);
        faces.insert(0, pierced(end, 3.0, 7.0));
        assert!(!covered(&faces));
    }

    #[test]
    fn a_concave_next_face_covers_a_profile_it_leaves_no_part_of() {
        // The outline steps in beside the profile, and runs along two of its sides.
        let mut step = vec![
            [-5.0, 0.0],
            [10.0, 0.0],
            [10.0, 10.0],
            [4.0, 10.0],
            [4.0, 15.0],
            [-5.0, 15.0],
        ];
        assert!(covered(&[flat(8.0, &step)]));
        step.reverse();
        assert!(covered(&[flat(8.0, &step)]));
        // An outside cut ends there too: nothing of the face lies past its outline.
        let kept = rectangle([1.0, 1.0], [4.0, 3.0]);
        let (_, end) = outside_cut(&[flat(8.0, &step)], kept).unwrap();
        assert!((end - 2.0).abs() < 1e-9);

        // Every corner of the profile is on the face, but a slot enters between two.
        let slot = [
            [0.0, 0.0],
            [10.0, 0.0],
            [10.0, 10.0],
            [6.0, 10.0],
            [6.0, 7.0],
            [4.0, 7.0],
            [4.0, 10.0],
            [0.0, 10.0],
        ];
        assert!(!covered(&[flat(8.0, &slot)]));
        // The face leaves out one corner of the profile.
        let short = [
            [-5.0, -5.0],
            [15.0, -5.0],
            [15.0, 9.0],
            [9.0, 9.0],
            [9.0, 15.0],
            [-5.0, 15.0],
        ];
        assert!(!covered(&[flat(8.0, &short)]));
        // The profile lies wholly in the notch, where no edge enters it either.
        let around = [
            [-5.0, -5.0],
            [15.0, -5.0],
            [15.0, 15.0],
            [12.0, 15.0],
            [12.0, -2.0],
            [-2.0, -2.0],
            [-2.0, 15.0],
            [-5.0, 15.0],
        ];
        assert!(!covered(&[flat(8.0, &around)]));

        // A concave end does not excuse an earlier face.
        assert!(!covered(&[flat(8.0, &step), square(9.0, 3.0, 7.0)]));
    }

    #[test]
    fn a_cut_ends_at_the_flat_face_that_comes_first_where_the_body_is() {
        // The cap the cut starts on, a face behind the start, and the far cap in two pieces.
        let mut faces = vec![
            square(10.0, 0.0, 10.0),
            square(12.0, 0.0, 10.0),
            flat(2.0, &[[0.0, 0.0], [5.0, 0.0], [5.0, 10.0], [0.0, 10.0]]),
            flat(2.0, &[[5.0, 0.0], [10.0, 0.0], [10.0, 10.0], [5.0, 10.0]]),
        ];
        let (index, end) = cut(&faces).unwrap();
        assert!(index >= 2 && (end - 8.0).abs() < 1e-9);
        // A step on the way leaves the end open.
        faces.push(square(6.0, 2.0, 4.0));
        assert!(cut(&faces).unwrap_err().contains("different depths"));
        // The end may have any outline: past it there is nothing to cut, though an
        // addition would have nowhere to end.
        let part = [square(2.0, -5.0, 6.0)];
        assert!(cut(&part).is_ok());
        assert!(!covered(&part));
        // A hole in the end is refused, for both kinds of cut.
        let holed = [pierced(square(2.0, 0.0, 10.0), 6.0, 8.0)];
        assert!(cut(&holed).unwrap_err().contains("has a hole"));
        let kept = rectangle([1.0, 1.0], [4.0, 3.0]);
        assert!(outside_cut(&holed, kept)
            .unwrap_err()
            .contains("has a hole"));
        // Nothing ahead, or a start that is not one plane across the sweep.
        assert!(cut(&faces[..2]).unwrap_err().contains("no face lies ahead"));
        let tilted = [[0.0; 3], [1.0, 0.0, 0.0], [1.0, 1.0, 1.0], [0.0, 1.0, 1.0]];
        assert!(cut_region(&tilted, DOWN).is_none());
        assert!(cut_region(&[], DOWN).is_none());
    }

    #[test]
    fn a_concave_end_and_a_round_wall_along_the_sweep_end_one_step() {
        let end = vec![
            [20.0, 0.0, 2.0],
            [30.0, 0.0, 2.0],
            [30.0, 4.0, 2.0],
            [25.0, 4.0, 2.0],
            [25.0, 9.0, 2.0],
            [20.0, 9.0, 2.0],
        ];
        let mut model = stored(&[("bottom", vec![end])]);
        let state = &mut model["feature_input_topologies"][0];
        state["faces"] = json!(["bottom", "wall"]);
        for (k, mut row) in quarter_wall_rows().into_iter().enumerate() {
            row["edge"] = json!(format!("wall-{k}"));
            row["faces"] = json!(["wall"]);
            state["edge_geometry"].as_array_mut().unwrap().push(row);
        }
        let mut ctx = Context::testing(&model);
        ctx.target_version = "0.60.0".parse().unwrap();
        let origins = [
            [21.0, 1.0, 7.0],
            [23.0, 1.0, 7.0],
            [23.0, 3.0, 7.0],
            [21.0, 3.0, 7.0],
        ];
        for cut in [false, true] {
            let (one, face) = sweep_target(
                &json!({"id": "cut"}),
                &json!({"state": "state", "faces": ["bottom", "wall"]}),
                &ctx,
                &origins,
                DOWN,
                Reach::Next { cut },
            )
            .unwrap();
            assert_eq!(one["faces"], json!(["bottom"]));
            // The replay must find the wall again too.
            assert_eq!(face.proof.input_faces.len(), 2);
        }
    }

    /// A face from closed rings of points, and the stored rows of its edges.
    fn stored(faces: &[(&str, Vec<Vec<V3>>)]) -> Value {
        let xyz = |p: V3| json!({"x": p[0], "y": p[1], "z": p[2]});
        let mut rows = Vec::new();
        for (name, rings) in faces {
            for (r, ring) in rings.iter().enumerate() {
                for (k, (&a, &b)) in ring.iter().zip(ring.iter().cycle().skip(1)).enumerate() {
                    rows.push(json!({"edge": format!("{name}-{r}-{k}"), "faces": [name],
                        "start": xyz(a), "end": xyz(b), "interior": xyz(scale(add(a, b), 0.5)),
                        "tangent": xyz(unit(sub(b, a)).unwrap())}));
                }
            }
        }
        let names: Vec<&str> = faces.iter().map(|(name, _)| *name).collect();
        json!({"feature_input_topologies": [{"id": "state", "input_of": "cut",
            "faces": names, "edge_geometry": rows}]})
    }

    /// The end of an outside cut of `model` that starts at Z = 7 and runs down, keeping the
    /// rectangle from (1, 1) to (4, 3).
    fn outside_end(model: &Value) -> Result<(f64, super::super::blend::Pending), String> {
        let mut ctx = Context::testing(model);
        ctx.target_version = "0.60.0".parse().unwrap();
        outside_next(
            &json!({"id": "cut"}),
            &json!({"state": "state", "faces": model["feature_input_topologies"][0]["faces"]}),
            &ctx,
            Sweep {
                origin: [0.0, 0.0, 7.0],
                x: [1.0, 0.0, 0.0],
                y: [0.0, 1.0, 0.0],
                travel: [0.0, 0.0, -1.0],
            },
            rectangle([1.0, 1.0], [4.0, 3.0]),
        )
        .map(|(depth, _, pending)| (depth, pending))
    }

    fn patch(z: f64, [a, b]: [f64; 2], [c, d]: [f64; 2]) -> Vec<V3> {
        vec![[a, b, z], [c, b, z], [c, d, z], [a, d, z]]
    }

    #[test]
    fn an_outside_cut_ends_at_the_one_flat_face_of_its_whole_region() {
        let top = ("top", vec![patch(7.0, [0.0, 0.0], [9.0, 5.0])]);
        let side = |name, x: f64| {
            (
                name,
                vec![vec![
                    [x, 0.0, 2.0],
                    [x, 5.0, 2.0],
                    [x, 5.0, 7.0],
                    [x, 0.0, 7.0],
                ]],
            )
        };
        let bottom = |low, high| patch(2.0, low, high);
        let one = [
            top.clone(),
            ("bottom", vec![bottom([0.0, 0.0], [9.0, 5.0])]),
            side("left", 0.0),
            side("right", 9.0),
        ];
        let (depth, pending) = outside_end(&stored(&one)).unwrap();
        assert!((depth - 5.0).abs() < 1e-9);
        // The replay must find every stored face, not only the end.
        assert_eq!(pending.face.unwrap().input_faces.len(), 4);

        let several = [
            top.clone(),
            ("near", vec![patch(4.0, [0.0, 0.0], [5.0, 5.0])]),
            ("far", vec![bottom([5.0, 0.0], [9.0, 5.0])]),
        ];
        let slanted = [
            top.clone(),
            ("bottom", vec![bottom([0.0, 0.0], [5.0, 5.0])]),
            (
                "ramp",
                vec![vec![
                    [5.0, 0.0, 2.0],
                    [9.0, 0.0, 4.0],
                    [9.0, 5.0, 4.0],
                    [5.0, 5.0, 2.0],
                ]],
            ),
        ];
        let hole = |low, high| {
            [
                top.clone(),
                (
                    "bottom",
                    vec![bottom([0.0, 0.0], [9.0, 5.0]), bottom(low, high)],
                ),
            ]
        };
        for (faces, reason) in [
            (several.to_vec(), "different depths"),
            (hole([6.0, 2.0], [7.0, 3.0]).to_vec(), "has a hole"),
        ] {
            let why = outside_end(&stored(&faces)).err().unwrap();
            assert!(why.contains(reason), "{why}");
        }
        let why = outside_end(&stored(&slanted)).err().unwrap();
        assert!(why.contains("slanted face"), "{why}");
        // A hole within the kept loop is not in the region.
        let within = hole([2.0, 1.5], [3.0, 2.5]);
        assert!(outside_end(&stored(&within)).is_ok());
        // Nothing lies ahead of the plane.
        let why = outside_end(&stored(&[top])).err().unwrap();
        assert!(why.contains("no face lies ahead"), "{why}");
    }

    /// The quarter-round side of a plate from Z = 2 to Z = 7: its axis runs through (7, 3).
    fn round_corner() -> Boundary {
        let half = std::f64::consts::FRAC_1_SQRT_2 * 2.0;
        let arc = |z: f64| Edge::Arc {
            start: [9.0, 3.0, z],
            mid: [7.0 + half, 3.0 + half, z],
            end: [7.0, 5.0, z],
            center: [7.0, 3.0, z],
            radius: 2.0,
            axis: [0.0, 0.0, 1.0],
        };
        let side = |x: f64, y: f64| Edge::Line {
            start: [x, y, 2.0],
            end: [x, y, 7.0],
        };
        Boundary {
            source_id: None,
            edges: vec![arc(2.0), arc(7.0), side(9.0, 3.0), side(7.0, 5.0)],
            area: 0.0,
        }
    }

    #[test]
    fn a_round_corner_is_a_side_along_the_sweep_and_a_curved_face_across_it() {
        let face = round_corner();
        let cylinder = cylinder_carrier(&face, false).unwrap();
        let proof = cylinder_proof(face.clone(), &cylinder).unwrap();
        assert!((proof.faces[0].area - 2.0 * TAU / 4.0 * 5.0).abs() < 1e-9);
        let sweep = |travel: V3, x: V3, y: V3| Sweep {
            origin: [0.0; 3],
            x,
            y,
            travel,
        };
        let (x, y, z) = ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]);
        assert!(sweep(z, x, y).round_sheet(&cylinder).is_none());
        let across = sweep(x, y, z).round_sheet(&cylinder).unwrap();
        assert!(matches!(across.depth, Depth::Curved(at) if (at - 5.0).abs() < 1e-9));
        // Behind the start plane it is never met.
        let behind = Sweep {
            origin: [20.0, 0.0, 0.0],
            ..sweep(x, y, z)
        };
        assert!(behind.round_sheet(&cylinder).is_none());
        // Ends that do not turn equally far bound no plain part of a cylinder.
        let mut uneven = face;
        uneven.edges.remove(1);
        uneven.edges.push(ring([7.0, 3.0, 7.0], 2.0, z, x));
        assert!(cylinder_proof(uneven, &cylinder).is_err());
    }

    #[test]
    fn a_round_corner_is_found_again_only_with_its_whole_boundary() {
        let face = round_corner();
        let cylinder = cylinder_carrier(&face, false).unwrap();
        let proof = cylinder_proof(face.clone(), &cylinder).unwrap();
        let edges: Vec<ReplayedEdge> = face
            .edges
            .iter()
            .map(|edge| {
                let (start, end) = edge.ends();
                ReplayedEdge {
                    name: "corner".into(),
                    start,
                    end,
                    mid: match edge {
                        Edge::Arc { mid, .. } | Edge::Circle { mid, .. } => *mid,
                        Edge::Ellipse(piece) => piece.mid,
                        Edge::Line { .. } => scale(add(start, end), 0.5),
                    },
                    length: edge.length(),
                    index: None,
                    circle: None,
                }
            })
            .collect();
        let replay = |edges: Vec<ReplayedEdge>, radius: f64| Replay {
            bodies: vec![("plate".into(), edges)],
            faces: vec![vec![ReplayedFace {
                name: "corner".into(),
                area: proof.faces[0].area,
                normal: None,
                cylinder: Some(crate::verify::ReplayedCylinder {
                    origin: [7.0, 3.0, 0.0],
                    axis: [0.0, 0.0, 1.0],
                    radius,
                }),
                point: [9.0, 3.0, 4.0],
            }]],
        };
        assert!(prove(&proof, &replay(edges.clone(), 2.0)).is_ok());
        assert!(prove(&proof, &replay(edges.clone(), 2.1)).is_err());
        let mut open = edges;
        open.pop();
        assert!(prove(&proof, &replay(open, 2.0)).is_err());
    }

    fn wall_from_rows(mut rows: Vec<Value>, travel: V3) -> Result<(Proof, Cylinder), String> {
        for (k, row) in rows.iter_mut().enumerate() {
            row["edge"] = json!(format!("edge{k}"));
            row["faces"] = json!(["face"]);
        }
        let model = json!({"feature_input_topologies": [{"id": "state", "input_of": "cut",
            "faces": ["face"], "edge_geometry": rows}]});
        let face = input_face(
            &json!({"id": "cut"}),
            &json!({"state": "state", "faces": ["face"]}),
            &Context::testing(&model),
        )?;
        let InputFace::Round(proof, cylinder) = face else {
            return Err("flat".to_owned());
        };
        // The sweep runs along the wall or across it.
        let along = norm(cross(cylinder.axis, travel)) <= ANGLE;
        let sweep = Sweep {
            origin: [0.0, 0.0, -100.0],
            x: if travel[0] == 0.0 {
                [1.0, 0.0, 0.0]
            } else {
                [0.0, 1.0, 0.0]
            },
            y: if travel[2] == 0.0 {
                [0.0, 0.0, 1.0]
            } else {
                [0.0, 1.0, 0.0]
            },
            travel,
        };
        assert_eq!(sweep.round_sheet(&cylinder).is_none(), along);
        Ok((proof, cylinder))
    }

    fn quarter_wall_rows() -> Vec<Value> {
        let quarter = std::f64::consts::FRAC_PI_2;
        let line = |angle: f64| {
            let at = |z: f64| json!({"x": 5.0 * angle.cos(), "y": 5.0 * angle.sin(), "z": z});
            json!({"edge": "e", "interior": at(5.0), "start": at(0.0), "end": at(10.0),
                "tangent": {"x": 0.0, "y": 0.0, "z": 1.0}, "faces": []})
        };
        vec![
            arc_row(0.0, 0.0, quarter),
            arc_row(10.0, 0.0, quarter),
            line(0.0),
            line(quarter),
        ]
    }

    /// An outside cut takes over from through all only where the body goes on past its end.
    #[test]
    fn an_outside_cut_says_whether_the_body_goes_on_past_its_end() {
        let (sweep, _) = cut_region(&PROFILE, DOWN).unwrap();
        let past = |faces: &[(Value, EntryFace)]| {
            let kept = rectangle([1.0, 1.0], [4.0, 3.0]);
            cut_end(faces, &[], &sweep, &Region::Outside(kept))
                .unwrap()
                .2
        };
        assert!(!past(&[square(10.0, -5.0, 15.0), square(8.0, -5.0, 15.0)]));
        assert!(past(&[
            square(10.0, -5.0, 15.0),
            square(8.0, -5.0, 15.0),
            square(2.0, -5.0, 15.0)
        ]));
    }

    #[test]
    fn a_curved_input_face_the_source_names_otherwise_is_refused_by_that_name() {
        let mut rows = quarter_wall_rows();
        for (k, row) in rows.iter_mut().enumerate() {
            row["edge"] = json!(format!("edge{k}"));
            row["faces"] = json!(["face"]);
        }
        let read = |kind: &str| {
            let model = json!({"feature_input_topologies": [{"id": "state", "input_of": "cut",
                "faces": ["face"], "edge_geometry": &rows,
                "face_geometry": [{"face": "face", "surface": {"kind": kind}}]}]});
            input_face(
                &json!({"id": "cut"}),
                &json!({"state": "state", "faces": ["face"]}),
                &Context::testing(&model),
            )
        };
        assert!(matches!(read("cylinder"), Ok(InputFace::Round(..))));
        for kind in ["cone", "torus"] {
            let why = read(kind).err().unwrap();
            assert!(why.ends_with(&format!(": it is a {kind} surface")), "{why}");
        }
        assert_eq!(surface_named(Some("cone")), ": it is a cone surface");
        for kind in [None, Some("plane"), Some("cylinder")] {
            assert_eq!(surface_named(kind), "");
        }
    }

    /// Whole round walls against the 10 x 10 profile swept from height 10 down to 8.
    #[test]
    fn a_round_wall_stops_a_next_face_only_where_it_comes_first() {
        let faces = [square(8.0, 0.0, 10.0)];
        let up = [0.0, 0.0, 1.0];
        let side = [1.0, 0.0, 0.0];
        let wall = |at: V3, axis: V3, out: V3, radius: f64, length: f64| {
            let face = Boundary {
                source_id: None,
                edges: [0.0, length]
                    .map(|h| ring(add(at, scale(axis, h)), radius, axis, out))
                    .to_vec(),
                area: 0.0,
            };
            let cylinder = cylinder_carrier(&face, false).unwrap();
            let proof = cylinder_proof(face, &cylinder).unwrap();
            [(proof, cylinder)]
        };
        for (walls, clear) in [
            // Beside the profile, and around the whole of it.
            (wall([20.0, 5.0, 8.0], up, side, 2.0, 2.0), true),
            (wall([5.0, 5.0, 8.0], up, side, 20.0, 2.0), true),
            // Along the sweep the flat faces decide, whatever the wall crosses.
            (wall([10.0, 5.0, 8.0], up, side, 2.0, 2.0), true),
            // A cross hole between the start and the end, and one below the end.
            (wall([0.0, 5.0, 9.0], side, up, 0.5, 10.0), false),
            (wall([0.0, 5.0, 4.0], side, up, 0.5, 10.0), true),
        ] {
            let found = next_coverage(&faces, &walls, 0, &PROFILE, DOWN, 2.0);
            assert_eq!(found.is_ok(), clear, "{:?}", walls[0].1.origin);
        }
    }

    #[test]
    fn a_round_wall_along_the_sweep_never_stops_it() {
        let quarter = std::f64::consts::FRAC_PI_2;
        for travel in [[0.0, 0.0, -1.0], [0.0, 0.0, 1.0]] {
            let (proof, _) = wall_from_rows(quarter_wall_rows(), travel).unwrap();
            assert!((proof.faces[0].area - 5.0 * quarter * 10.0).abs() < 1e-9);
        }
        // With a side missing it is no plain wall, and is refused by name.
        assert!(
            wall_from_rows(quarter_wall_rows()[..3].to_vec(), [0.0, 0.0, 1.0])
                .err()
                .unwrap()
                .contains("other than a plane or a plain round wall")
        );
    }

    #[test]
    fn part_of_a_round_wall_is_proven_by_its_whole_boundary() {
        let (proof, _) = wall_from_rows(quarter_wall_rows(), [0.0, 0.0, 1.0]).unwrap();
        let rebuilt: Vec<ReplayedEdge> = proof.faces[0]
            .edges
            .iter()
            .map(|edge| {
                let (start, end) = edge.ends();
                ReplayedEdge {
                    start,
                    end,
                    mid: match edge {
                        Edge::Arc { mid, .. } => *mid,
                        _ => scale(add(start, end), 0.5),
                    },
                    length: edge.length(),
                    name: "wall".to_owned(),
                    index: None,
                    circle: None,
                }
            })
            .collect();
        let mut replay = Replay {
            bodies: vec![("Plate".to_owned(), rebuilt)],
            faces: vec![vec![ReplayedFace {
                name: "wall".to_owned(),
                area: proof.faces[0].area,
                normal: None,
                cylinder: Some(crate::verify::ReplayedCylinder {
                    origin: [0.0; 3],
                    axis: [0.0, 0.0, 1.0],
                    radius: 5.0,
                }),
                point: [5.0, 0.0, 5.0],
            }]],
        };
        assert!(prove(&proof, &replay).is_ok());
        // Another radius, or a missing straight side, is another wall.
        replay.faces[0][0].cylinder.as_mut().unwrap().radius = 5.5;
        assert!(prove(&proof, &replay).is_err());
        replay.faces[0][0].cylinder.as_mut().unwrap().radius = 5.0;
        replay.bodies[0].1.pop();
        assert!(prove(&proof, &replay).is_err());
    }

    fn point(x: f64, y: f64) -> Value {
        json!({"x": x, "y": y, "z": 0.0})
    }

    #[test]
    fn two_half_rings_of_two_bodies_are_refused() {
        // Each half has one loop, and each body names the ends the two share by its own ids.
        let half = |face: &str, side: f64| {
            let row = |name: &str, a: (f64, f64), mid: (f64, f64), b: (f64, f64), t: (f64, f64)| {
                json!({"edge": format!("{face}-{name}"), "faces": [face], "start": point(a.0, a.1),
                    "interior": point(mid.0, mid.1), "end": point(b.0, b.1),
                    "tangent": point(t.0, t.1)})
            };
            vec![
                row(
                    "outer",
                    (10.0, 0.0),
                    (0.0, 10.0 * side),
                    (-10.0, 0.0),
                    (-side, 0.0),
                ),
                row("left", (-10.0, 0.0), (-7.5, 0.0), (-5.0, 0.0), (1.0, 0.0)),
                row(
                    "inner",
                    (-5.0, 0.0),
                    (0.0, 5.0 * side),
                    (5.0, 0.0),
                    (side, 0.0),
                ),
                row("right", (5.0, 0.0), (7.5, 0.0), (10.0, 0.0), (1.0, 0.0)),
            ]
        };
        let edges: Vec<Value> = half("upper", 1.0)
            .into_iter()
            .chain(half("lower", -1.0))
            .collect();
        let model = json!({"feature_input_topologies": [{"id": "state", "input_of": "feature",
            "faces": ["upper", "lower"], "edge_geometry": edges}]});
        let feature = json!({"id": "feature"});
        let mut ctx = Context::testing(&model);
        let both = json!({"state": "state", "faces": ["upper", "lower"]});
        let why = map(&feature, &both, &mut ctx, None).unwrap_err();
        assert!(
            why.starts_with("its selected faces meet along an edge"),
            "{why}"
        );
        // One half alone has nothing to meet.
        let one = json!({"state": "state", "faces": ["upper"]});
        let alone = map(&feature, &one, &mut ctx, None).err();
        assert!(
            alone.is_none_or(|why| !why.starts_with("its selected faces meet")),
            "one half ring was refused for meeting another"
        );
    }

    #[test]
    fn arcs_of_one_circle_meet_where_their_turns_overlap() {
        // An arc about (2, 1) between two angles in degrees, seen from either side of its plane.
        let arc = |from: f64, to: f64, radius: f64, up: f64| {
            let at = |degrees: f64| {
                let angle = degrees.to_radians();
                [2.0 + radius * angle.cos(), 1.0 + radius * angle.sin(), 0.0]
            };
            let (start, end) = if up > 0.0 { (from, to) } else { (to, from) };
            Edge::Arc {
                start: at(start),
                mid: at((from + to) / 2.0),
                end: at(end),
                center: [2.0, 1.0, 0.0],
                radius,
                axis: [0.0, 0.0, up],
            }
        };
        for (first, second, meet) in [
            // Neither holds the middle of the other.
            ((0.0, 100.0), (60.0, 200.0), true),
            ((300.0, 400.0), (20.0, 140.0), true),
            // One inside the other, and the same one again.
            ((0.0, 200.0), (90.0, 120.0), true),
            ((10.0, 80.0), (10.0, 80.0), true),
            // Two long ones that share both ends of their turns.
            ((0.0, 200.0), (180.0, 380.0), true),
            // End to end, and apart.
            ((0.0, 90.0), (90.0, 180.0), false),
            ((0.0, 180.0), (180.0, 360.0), false),
            ((0.0, 60.0), (100.0, 200.0), false),
        ] {
            for (up, down) in [(1.0, 1.0), (1.0, -1.0), (-1.0, 1.0), (-1.0, -1.0)] {
                let a = arc(first.0, first.1, 5.0, up);
                let b = arc(second.0, second.1, 5.0, down);
                assert_eq!(coincide(&a, &b), meet, "{first:?} {second:?} {up} {down}");
                assert_eq!(coincide(&b, &a), meet, "{second:?} {first:?} {down} {up}");
            }
        }
        let other = arc(60.0, 200.0, 6.0, 1.0);
        assert!(!coincide(&arc(0.0, 100.0, 5.0, 1.0), &other));
    }

    fn row(start: (f64, f64), mid: (f64, f64), end: (f64, f64), tangent: (f64, f64)) -> Value {
        json!({"edge": "e", "interior": point(mid.0, mid.1), "start": point(start.0, start.1), "end": point(end.0, end.1), "tangent": point(tangent.0, tangent.1), "faces": []})
    }

    const FRAME: (V3, V3, V3) = ([0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);

    fn face(edges: Vec<Edge>) -> f64 {
        let boundary = Boundary {
            source_id: None,
            edges,
            area: 0.0,
        };
        area(&boundary, FRAME.0, FRAME.1, FRAME.2).unwrap()
    }

    fn circle(radius: f64) -> Edge {
        let r = row((radius, 0.0), (-radius, 0.0), (radius, 0.0), (0.0, -1.0));
        edge(&r).unwrap()
    }

    fn ring(at: V3, radius: f64, axis: V3, side: V3) -> Edge {
        Edge::Circle {
            start: add(at, scale(side, radius)),
            mid: add(at, scale(side, -radius)),
            center: at,
            radius,
            axis,
        }
    }

    #[test]
    fn planar_boundaries_far_from_the_origin_pass() {
        // A circle on X = 240.80785, a circle of radius 3.933 on Y = -150, and a square
        // at 600 mm: planar however far from the origin.
        let x = ring(
            [240.80785, 60.0, 150.0],
            1.75,
            [1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0],
        );
        let (_, normal) = plane(
            &[Boundary {
                source_id: None,
                edges: vec![x.clone()],
                area: 0.0,
            }],
            &samples(&Boundary {
                source_id: None,
                edges: vec![x],
                area: 0.0,
            }),
        )
        .unwrap();
        assert!(normal[0].abs() > 1.0 - 1e-9, "{normal:?}");
        let y = ring(
            [140.0, -150.0, 30.0],
            3.933,
            [0.0, -1.0, 0.0],
            [1.0, 0.0, 0.0],
        );
        let boundary = Boundary {
            source_id: None,
            edges: vec![y],
            area: 0.0,
        };
        let (_, normal) = plane(std::slice::from_ref(&boundary), &samples(&boundary)).unwrap();
        assert!(normal[1].abs() > 1.0 - 1e-9, "{normal:?}");
        let corners = [
            [600.0, 3.0, 1.0],
            [610.0, 3.0, 1.0],
            [610.0, 3.0, 9.0],
            [600.0, 3.0, 9.0],
        ];
        let edges = (0..4)
            .map(|k| Edge::Line {
                start: corners[k],
                end: corners[(k + 1) % 4],
            })
            .collect();
        let boundary = Boundary {
            source_id: None,
            edges,
            area: 0.0,
        };
        assert!(plane(std::slice::from_ref(&boundary), &samples(&boundary)).is_ok());
    }

    #[test]
    fn a_boundary_a_little_off_its_plane_is_still_refused_with_the_distance() {
        let mut corners = [
            [0.0, 0.0, 240.0],
            [10.0, 0.0, 240.0],
            [10.0, 10.0, 240.0],
            [0.0, 10.0, 240.0],
        ];
        corners[2][2] += 0.01;
        let edges = (0..4)
            .map(|k| Edge::Line {
                start: corners[k],
                end: corners[(k + 1) % 4],
            })
            .collect();
        let boundary = Boundary {
            source_id: None,
            edges,
            area: 0.0,
        };
        let reason = plane(std::slice::from_ref(&boundary), &samples(&boundary)).unwrap_err();
        assert!(
            reason.starts_with("its face boundary is not planar: its edges lie up to 0.0"),
            "{reason}"
        );
    }

    #[test]
    fn a_cylinder_wall_boundary_is_refused_naming_the_curved_face() {
        // The two end circles of a 398 mm shaft: planes 398 mm apart.
        let edges = vec![
            ring(
                [140.0, 248.0, 30.0],
                3.933,
                [0.0, 1.0, 0.0],
                [1.0, 0.0, 0.0],
            ),
            ring(
                [140.0, -150.0, 30.0],
                3.933,
                [0.0, -1.0, 0.0],
                [1.0, 0.0, 0.0],
            ),
        ];
        let boundary = Boundary {
            source_id: None,
            edges,
            area: 0.0,
        };
        let reason = plane(std::slice::from_ref(&boundary), &samples(&boundary)).unwrap_err();
        assert!(
            reason.contains("not planar") && reason.contains("cylinder"),
            "{reason}"
        );
    }

    #[test]
    fn offset_annulus_pick_stays_well_inside_both_exact_rims() {
        // Concentric synthetic trims. The old corner-triangle candidate is
        // barely inside the outer rim; the scan intervals reach the ring's middle.
        let face = Boundary {
            source_id: None,
            edges: vec![circle(10.0), circle(4.0)],
            area: 0.0,
        };
        let old = point_in(&face, true, false).unwrap();
        let p = point_in(&face, true, true).unwrap();
        assert!(norm(old) > 9.9, "{old:?}");
        assert!(norm(p) > 6.0 && norm(p) < 8.0, "{p:?}");
        assert_eq!(p[2], 0.0);
    }

    fn entry_from_rows(mut rows: Vec<Value>) -> Result<Option<EntryFace>, String> {
        for (k, row) in rows.iter_mut().enumerate() {
            row["edge"] = json!(format!("edge{k}"));
            row["faces"] = json!(["face"]);
        }
        let model = json!({"feature_input_topologies": [{"id": "state", "input_of": "hole",
            "faces": ["face"], "edge_geometry": rows}]});
        curved_hole_face(
            &json!({"id": "hole"}),
            &json!({"state": "state", "faces": ["face"]}),
            &Context::testing(&model),
        )
    }

    #[test]
    fn circular_hole_entry_placement_stays_clear_of_the_exact_inner_and_outer_rims() {
        let face = entry_from_rows(vec![
            row((10.0, 0.0), (-10.0, 0.0), (10.0, 0.0), (0.0, 1.0)),
            row((4.0, 0.0), (-4.0, 0.0), (4.0, 0.0), (0.0, 1.0)),
        ])
        .unwrap()
        .unwrap();
        assert!(face.contains([7.0, 0.0, 0.0]));
        assert!(!face.contains([0.0, 0.0, 0.0]));
        assert!(!face.contains([11.0, 0.0, 0.0]));
        // Between an inner chord and its true arc: must never enter the old hole.
        let at = std::f64::consts::PI / 64.0;
        assert!(!face.contains([3.999 * at.cos(), 3.999 * at.sin(), 0.0]));
        assert!(!face.contains([4.0, 0.0, 0.0]));
    }

    #[test]
    fn a_small_planar_entry_uses_the_placement_instead_of_a_separate_interior_pick() {
        let face = entry_from_rows(vec![row((0.1, 0.0), (-0.1, 0.0), (0.1, 0.0), (0.0, 1.0))])
            .unwrap()
            .unwrap();
        assert!(face.contains([0.0; 3]));
        assert!(!face.contains([0.2, 0.0, 0.0]));
    }

    #[test]
    fn nonplanar_hole_entry_boundaries_have_a_named_refusal() {
        let mut top = row((10.0, 0.0), (-10.0, 0.0), (10.0, 0.0), (0.0, 1.0));
        for key in ["start", "interior", "end"] {
            top[key]["z"] = json!(2.0);
        }
        let why = entry_from_rows(vec![
            row((10.0, 0.0), (-10.0, 0.0), (10.0, 0.0), (0.0, 1.0)),
            top,
        ])
        .err()
        .unwrap();
        assert_eq!(
            why,
            "a hole entry face that is not planar is not supported yet"
        );
    }

    #[test]
    fn a_curved_face_a_hole_ends_at_is_proven_without_a_direction() {
        // A ring face with a circular outer and inner boundary.
        let face = entry_from_rows(vec![
            row((10.0, 0.0), (-10.0, 0.0), (10.0, 0.0), (0.0, 1.0)),
            row((3.0, 0.0), (-3.0, 0.0), (3.0, 0.0), (0.0, 1.0)),
        ])
        .unwrap()
        .unwrap();
        assert!(face.contains([6.0, 0.0, 0.0]));
        assert!(!face.contains([0.0, 0.0, 0.0]));
        let proof = face.existing().face.unwrap();
        assert!(proof.entry.is_none());
        assert_eq!(proof.entry_direction(false).unwrap(), None);
    }

    #[test]
    fn a_historical_cylinder_maps_only_as_an_end() {
        let mut rows: Vec<Value> = [0.0, 8.0]
            .into_iter()
            .enumerate()
            .map(|(i, z)| {
                json!({"edge": format!("edge{i}"), "faces": ["wall"],
                "start": {"x": 5.0, "y": 0.0, "z": z},
                "end": {"x": 5.0, "y": 0.0, "z": z},
                "interior": {"x": -5.0, "y": 0.0, "z": z},
                "tangent": {"x": 0.0, "y": 1.0, "z": 0.0}})
            })
            .collect();
        rows.push(json!({"edge": "seam", "faces": ["wall"],
            "start": {"x": 5.0, "y": 0.0, "z": 0.0},
            "end": {"x": 5.0, "y": 0.0, "z": 8.0},
            "interior": {"x": 5.0, "y": 0.0, "z": 4.0},
            "tangent": {"x": 0.0, "y": 0.0, "z": 1.0}}));
        let model = json!({"feature_input_topologies": [{"id": "state", "input_of": "extrude",
            "faces": ["wall"], "edge_geometry": rows}]});
        let feature = json!({"id": "extrude"});
        let value = json!({"state": "state", "faces": ["wall"]});
        let selection = json!({"kind": "historical", "value": value});
        let mut ctx = Context::testing(&model);
        ctx.target_version = "0.51.2".parse().unwrap();
        assert!(cylinder_end(&feature, &value, &mut ctx, [1.0, 0.0, 0.0]).is_ok());
        assert_eq!(ctx.terminal_faces.len(), 1);
        // Mapping a terminal must not create a blend with placeholder bookkeeping.
        assert!(ctx.blends.is_empty());
        let positive = cylinder_end(&feature, &value, &mut ctx, [1.0, 0.0, 0.0]).unwrap();
        let negative = cylinder_end(&feature, &value, &mut ctx, [-1.0, 0.0, 0.0]).unwrap();
        assert!(positive[0] > 0.0 && negative[0] < 0.0);
        assert!(cylinder_end(&feature, &value, &mut ctx, [0.6, 0.0, 0.8]).is_ok());
        assert!(ctx.terminal_faces[0].cylindrical_terminal);
        // A generator parallel to the cylinder either never meets it or lies on it:
        // neither case supplies a unique terminal depth. Keep the named loss.
        for direction in [[0.0, 0.0, 1.0], [0.0, 0.0, -1.0]] {
            let count = ctx.terminal_faces.len();
            let reason = cylinder_end(&feature, &value, &mut ctx, direction).unwrap_err();
            assert!(reason.starts_with("an extrude along its terminal cylinder axis"));
            assert_eq!(ctx.terminal_faces.len(), count);
            let older = axial_cylinder_end(&feature, &value, &ctx, direction).unwrap_err();
            assert!(older.contains("needs SolidCraft 0.69 or newer"), "{older}");
            let supported = ctx.target_version;
            ctx.target_version = crate::SolidCraftVersion::V0_69_0;
            let missing = axial_cylinder_end(&feature, &value, &ctx, direction).unwrap_err();
            ctx.target_version = supported;
            assert!(
                missing.contains("no body is stored immediately after"),
                "{missing}"
            );
            let mut report = dutchman_core::Report::default();
            super::super::refusal::report(&feature, &reason, &mut report);
            assert_eq!(
                report.losses()[0].code.as_deref(),
                Some("history/terminal-cylinder-axis")
            );
        }

        let reason =
            super::super::faces::pick(&ctx, &feature, Some(&selection), [1.0, 0.0, 0.0], true)
                .unwrap_err();
        assert!(reason.contains("not planar") && reason.contains("not supported yet"));
        assert!(!crate::VersionGate::CylindricalTerminalFace.supported("0.51.1".parse().unwrap()));
        ctx.target_version = "0.18.2".parse().unwrap();
        assert!(cylinder_end(&feature, &value, &mut ctx, [1.0, 0.0, 0.0])
            .unwrap_err()
            .contains("0.51.2"));
    }

    #[test]
    fn axial_end_uses_only_the_matching_own_result_cap_near_far_or_neither() {
        // Public synthetic cube geometry; no native or member-file measurements.
        let ir = cadmpeg_ir::examples::unit_cube().unwrap();
        let wire = dutchman_core::ir_wire::to_value(&ir).unwrap();
        let topology = wire.get("geometry").unwrap_or(&wire["model"]).clone();
        let feature = json!({"id":"extrude"});
        let selection = json!({"state":"input", "faces":["wall"]});
        let profile = json!({"kind":"sketch", "value":"sketch"});
        let end = super::super::cap::End {
            origin: [0.0; 3],
            normal: [0.0, 0.0, 1.0],
            x: [1.0, 0.0, 0.0],
            y: [0.0, 1.0, 0.0],
            height: 0.0,
            travel: 1.0,
        };
        for (rims, expected) in [
            ([10.0, 20.0], Some(10.0)),
            ([2.0, 10.0], Some(10.0)),
            ([2.0, 3.0], None),
        ] {
            let rows: Vec<Value> = rims
                .into_iter()
                .enumerate()
                .map(|(i, z)| {
                    json!({
                        "edge":format!("rim{i}"), "faces":["wall"],
                        "start":{"x":5.0,"y":0.0,"z":z},
                        "end":{"x":5.0,"y":0.0,"z":z},
                        "interior":{"x":-5.0,"y":0.0,"z":z},
                        "tangent":{"x":0.0,"y":1.0,"z":0.0}
                    })
                })
                .collect();
            let corners = [[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]];
            let entities: Vec<Value> = (0..4)
                .map(|i| {
                    json!({
                        "id":format!("line{i}"), "sketch":"sketch", "construction":false,
                        "geometry":{"kind":"line", "start":{"u":corners[i][0],"v":corners[i][1]},
                            "end":{"u":corners[(i+1)%4][0],"v":corners[(i+1)%4][1]}}
                    })
                })
                .collect();
            let mut model = json!({
                "sketches":[{"id":"sketch", "profiles":[[
                    {"entity":"line0","reversed":false}, {"entity":"line1","reversed":false},
                    {"entity":"line2","reversed":false}, {"entity":"line3","reversed":false}]]}],
                "sketch_entities":entities,
                "feature_input_topologies":[{"id":"input","input_of":"extrude",
                    "faces":["wall"],"edge_geometry":rows}],
                "history_bodies":[{"produced_by":"extrude","topology":topology}]
            });
            let mut ctx = Context::testing(&model);
            ctx.target_version = "0.63.0".parse().unwrap();
            let result = axial_end_plane(&feature, &selection, &mut ctx, Some(&profile), &end);
            assert_eq!(result.map(|p| p[2]), expected);
            assert_eq!(ctx.terminal_faces.len(), usize::from(expected.is_some()));
            if expected.is_none() {
                assert!(
                    cylinder_end(&feature, &selection, &mut ctx, [0.0, 0.0, 1.0])
                        .unwrap_err()
                        .contains("along its terminal cylinder axis")
                );
            }
            let backwards = super::super::cap::End {
                height: 30.0,
                travel: -1.0,
                ..end
            };
            let mut ctx = Context::testing(&model);
            ctx.target_version = "0.69.0".parse().unwrap();
            assert_eq!(
                axial_end_plane(&feature, &selection, &mut ctx, Some(&profile), &backwards)
                    .map(|p| p[2]),
                expected
            );
            let wrong_way = super::super::cap::End {
                travel: -1.0,
                ..end
            };
            let mut ctx = Context::testing(&model);
            ctx.target_version = "0.69.0".parse().unwrap();
            assert!(
                axial_end_plane(&feature, &selection, &mut ctx, Some(&profile), &wrong_way)
                    .is_none()
            );
            assert!(ctx.terminal_faces.is_empty());
            let mut old = Context::testing(&model);
            old.target_version = "0.18.2".parse().unwrap();
            assert!(
                axial_end_plane(&feature, &selection, &mut old, Some(&profile), &end).is_none()
            );
            // Missing, duplicate, pre-existing and mismatched evidence cannot choose a rim.
            for mutation in 0..6 {
                let mut refused = model.clone();
                match mutation {
                    0 => refused["history_bodies"] = json!([]),
                    1 => {
                        let state = refused["history_bodies"][0].clone();
                        refused["history_bodies"]
                            .as_array_mut()
                            .unwrap()
                            .push(state);
                    }
                    2 => {
                        let state = refused["feature_input_topologies"][0].clone();
                        refused["feature_input_topologies"]
                            .as_array_mut()
                            .unwrap()
                            .push(state);
                    }
                    3 => {
                        let ids: Vec<Value> = refused["history_bodies"][0]["topology"]["faces"]
                            .as_array()
                            .unwrap()
                            .iter()
                            .map(|f| f["id"].clone())
                            .collect();
                        refused["feature_input_topologies"][0]["faces"] = json!(ids);
                    }
                    4 => {
                        let faces = refused["history_bodies"][0]["topology"]["faces"]
                            .as_array_mut()
                            .unwrap();
                        faces.extend(faces.clone());
                    }
                    _ => refused["sketch_entities"] = json!([]),
                }
                let mut ctx = Context::testing(&refused);
                ctx.target_version = "0.69.0".parse().unwrap();
                assert!(
                    axial_end_plane(&feature, &selection, &mut ctx, Some(&profile), &end).is_none()
                );
                assert!(ctx.terminal_faces.is_empty());
            }
            // A result captured at a later feature cannot determine this end.
            model["history_bodies"][0]["produced_by"] = json!("later");
            let mut ctx = Context::testing(&model);
            ctx.target_version = "0.63.0".parse().unwrap();
            assert!(
                axial_end_plane(&feature, &selection, &mut ctx, Some(&profile), &end).is_none()
            );
            assert!(ctx.terminal_faces.is_empty());
        }
    }

    #[test]
    fn cylindrical_terminal_requires_unique_carrier_and_complete_boundary() {
        let mut edges: Vec<Edge> = [0.0, 8.0]
            .into_iter()
            .map(|z| ring([0.0, 0.0, z], 5.0, [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]))
            .collect();
        edges.push(Edge::Line {
            start: [5.0, 0.0, 0.0],
            end: [5.0, 0.0, 8.0],
        });
        let area = TAU * 5.0 * 8.0;
        let proof = Proof {
            sketch: 0,
            name: String::new(),
            origin: [5.0, 0.0, 4.0],
            x: [1.0, 0.0, 0.0],
            y: [0.0, 1.0, 0.0],
            faces: vec![Boundary {
                source_id: None,
                edges: edges.clone(),
                area,
            }],
            entry: None,
            placements: Vec::new(),
            cylindrical_terminal: true,
            transform_refusal: None,
            mirrored_start: None,
            world_side: false,
            input_faces: Vec::new(),
            inferred_target: false,
            inferred_body: false,
            inferred_point_side: false,
            datum_entry: false,
            carried: None,
        };
        let rebuilt = edges
            .iter()
            .map(|edge| {
                let (start, end) = edge.ends();
                let mid = match edge {
                    Edge::Circle { mid, .. } => *mid,
                    _ => scale(add(start, end), 0.5),
                };
                ReplayedEdge {
                    start,
                    end,
                    mid,
                    length: if matches!(edge, Edge::Circle { .. }) {
                        TAU * 5.0
                    } else {
                        8.0
                    },
                    name: "wall".to_owned(),
                    index: None,
                    circle: None,
                }
            })
            .collect();
        let wall = ReplayedFace {
            name: "wall".to_owned(),
            area,
            normal: None,
            cylinder: Some(crate::verify::ReplayedCylinder {
                origin: [0.0; 3],
                axis: [0.0, 0.0, 1.0],
                radius: 5.0,
            }),
            point: [5.0, 0.0, 4.0],
        };
        let mut replay = Replay {
            bodies: vec![("Target".to_owned(), rebuilt)],
            faces: vec![vec![wall]],
        };
        assert!(prove(&proof, &replay).is_ok());
        let mut seamless = proof.clone();
        seamless.faces[0]
            .edges
            .retain(|edge| !matches!(edge, Edge::Line { .. }));
        assert!(prove(&seamless, &replay).is_ok());
        assert!(cylinder_of(&seamless.faces[0]).is_err());
        assert!(cylinder_carrier(&seamless.faces[0], false).is_ok());
        replay.faces[0][0].cylinder.as_mut().unwrap().radius = 6.0;
        assert!(prove(&proof, &replay).is_err());
        replay.faces[0][0].cylinder.as_mut().unwrap().radius = 5.0;
        let duplicate = replay.faces[0][0].clone();
        replay.faces[0].push(duplicate);
        assert!(prove(&proof, &replay).is_err());
        replay.faces[0].pop();
        replay.bodies[0].1.remove(0);
        assert!(prove(&proof, &replay).is_err());
        // The same cylindrical boundary cannot be admitted as a start plane.
        assert!(plane(&proof.faces, &samples(&proof.faces[0])).is_err());
    }

    #[test]
    fn planar_full_circle_proves_and_hole_entry_uses_the_rebuilt_face() {
        let face = entry_from_rows(vec![row(
            (10.0, 0.0),
            (-10.0, 0.0),
            (10.0, 0.0),
            (0.0, 1.0),
        )])
        .unwrap()
        .unwrap();
        let mut proof = face.pending([0.0, 0.0, 1.0], false).face.unwrap();
        let edge = ReplayedEdge {
            start: [10.0, 0.0, 0.0],
            mid: [-10.0, 0.0, 0.0],
            end: [10.0, 0.0, 0.0],
            length: TAU * 10.0,
            name: "cap".to_owned(),
            index: None,
            circle: None,
        };
        let cap = ReplayedFace {
            name: "cap".to_owned(),
            area: std::f64::consts::PI * 100.0,
            normal: Some([0.0, 0.0, 1.0]),
            cylinder: None,
            point: [0.0; 3],
        };
        let mut replay = Replay {
            bodies: vec![("body".to_owned(), vec![edge])],
            faces: vec![vec![cap]],
        };
        let mut planar = proof.clone();
        planar.entry = None;
        assert!(!planar.cylindrical_terminal);
        assert!(prove(&planar, &replay).is_ok());
        let mirrored = prove(&proof, &replay).unwrap();
        assert_eq!(
            proof.entry_direction(mirrored).unwrap(),
            Some([0.0, 0.0, -1.0])
        );
        proof.entry = Some(([0.0, 0.0, 1.0], true));
        assert!(proof.entry_direction(mirrored).is_err());
        // Equal area and plane alone are insufficient: the radius/center must match.
        replay.bodies[0].1[0].start[0] = 9.0;
        assert!(prove(&proof, &replay).is_err());
        replay.bodies[0].1[0].start[0] = 10.0;
        let duplicate = replay.faces[0][0].clone();
        replay.faces[0].push(duplicate);
        assert!(prove(&proof, &replay)
            .unwrap_err()
            .contains("several faces"));
    }

    #[test]
    fn a_circular_boss_entry_maps_to_a_larger_coplanar_face() {
        let source = Boundary {
            source_id: None,
            edges: vec![circle(2.0)],
            area: std::f64::consts::PI * 4.0,
        };
        let mut proof = proof_of(source);
        proof.entry = Some(([0.0, 0.0, -1.0], false));
        proof.placements = vec![[0.0; 3], [1.0, 0.0, 0.0]];
        let boundary = Boundary {
            source_id: None,
            edges: vec![
                Edge::Line {
                    start: [-10.0, -10.0, 0.0],
                    end: [10.0, -10.0, 0.0],
                },
                Edge::Line {
                    start: [10.0, -10.0, 0.0],
                    end: [10.0, 10.0, 0.0],
                },
                Edge::Line {
                    start: [10.0, 10.0, 0.0],
                    end: [-10.0, 10.0, 0.0],
                },
                Edge::Line {
                    start: [-10.0, 10.0, 0.0],
                    end: [-10.0, -10.0, 0.0],
                },
            ],
            area: 400.0,
        };
        let mut edges = replay_lines(&boundary);
        for edge in &mut edges {
            edge.name = "cap".to_owned();
        }
        let mut cap = flat_face("cap");
        cap.area = 400.0;
        let mut replay = Replay {
            bodies: vec![("boss".to_owned(), edges)],
            faces: vec![vec![cap]],
        };
        assert!(prove(&proof, &replay).is_ok());
        proof.placements.push([11.0, 0.0, 0.0]);
        assert!(prove(&proof, &replay).is_err());
        proof.placements.pop();
        replay.faces[0][0].point[2] = 1.0;
        assert!(prove(&proof, &replay).is_err());
        replay.faces[0][0].point[2] = 0.0;
        let duplicate = replay.faces[0][0].clone();
        replay.faces[0].push(duplicate);
        assert!(prove(&proof, &replay)
            .unwrap_err()
            .contains("several faces"));
    }

    #[test]
    fn a_circle_inside_a_circle_is_a_hole() {
        let area = face(vec![circle(10.0), circle(4.0)]);
        assert!((area - std::f64::consts::PI * 84.0).abs() < 1e-6, "{area}");
    }

    #[test]
    fn an_arc_and_its_chord_close_a_half_disc_either_way_round() {
        for flip in [1.0, -1.0] {
            let top = edge(&row(
                (10.0, 0.0),
                (0.0, 10.0 * flip),
                (-10.0, 0.0),
                (-1.0, 0.0),
            ))
            .unwrap();
            assert!(matches!(top, Edge::Arc { .. }));
            let chord = edge(&row((-10.0, 0.0), (0.0, 0.0), (10.0, 0.0), (1.0, 0.0))).unwrap();
            let area = face(vec![top.clone(), chord]);
            assert!(
                (area - std::f64::consts::PI * 50.0).abs() < 1e-6,
                "{flip}: {area}"
            );
            assert!((top.length() - std::f64::consts::PI * 10.0).abs() < 1e-6);
        }
    }

    fn rebuilt(start: (f64, f64), mid: (f64, f64), end: (f64, f64)) -> ReplayedEdge {
        let at = |p: (f64, f64)| [p.0, p.1, 0.0];
        let length = norm(sub(at(mid), at(start))) + norm(sub(at(end), at(mid)));
        ReplayedEdge {
            start: at(start),
            end: at(end),
            mid: at(mid),
            length,
            name: "f".to_owned(),
            index: None,
            circle: None,
        }
    }

    fn square_boundary(split: bool) -> Boundary {
        let points = if split {
            vec![
                (0.0, 0.0),
                (4.0, 0.0),
                (10.0, 0.0),
                (10.0, 3.0),
                (10.0, 7.0),
                (10.0, 10.0),
                (0.0, 10.0),
                (0.0, 0.0),
            ]
        } else {
            vec![
                (0.0, 0.0),
                (10.0, 0.0),
                (10.0, 10.0),
                (0.0, 10.0),
                (0.0, 0.0),
            ]
        };
        Boundary {
            source_id: None,
            area: 100.0,
            edges: points
                .windows(2)
                .map(|pair| Edge::Line {
                    start: [pair[0].0, pair[0].1, 0.0],
                    end: [pair[1].0, pair[1].1, 0.0],
                })
                .collect(),
        }
    }

    fn replay_lines(face: &Boundary) -> Vec<ReplayedEdge> {
        face.edges
            .iter()
            .map(|edge| {
                let (a, b) = edge.ends();
                rebuilt(
                    (a[0], a[1]),
                    ((a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0),
                    (b[0], b[1]),
                )
            })
            .collect()
    }

    fn proof_of(face: Boundary) -> Proof {
        Proof {
            sketch: 0,
            name: String::new(),
            origin: [0.0; 3],
            x: [1.0, 0.0, 0.0],
            y: [0.0, 1.0, 0.0],
            faces: vec![face],
            entry: None,
            placements: Vec::new(),
            cylindrical_terminal: false,
            transform_refusal: None,
            mirrored_start: None,
            world_side: false,
            input_faces: Vec::new(),
            inferred_target: false,
            inferred_body: false,
            inferred_point_side: false,
            datum_entry: false,
            carried: None,
        }
    }

    fn flat_face(name: &str) -> ReplayedFace {
        ReplayedFace {
            name: name.to_owned(),
            area: 100.0,
            normal: Some([0.0, 0.0, 1.0]),
            cylinder: None,
            point: [0.0; 3],
        }
    }

    /// The rebuilt body: each edge named as given, the first name being the face's own.
    fn named_replay(edges: &mut [ReplayedEdge], faces: Vec<ReplayedFace>) -> Replay {
        for (k, edge) in edges.iter_mut().enumerate() {
            edge.name = if k % 2 == 0 { "face" } else { "Chamfer1" }.to_owned();
        }
        Replay {
            bodies: vec![("body".to_owned(), edges.to_vec())],
            faces: vec![faces],
        }
    }

    #[test]
    fn a_face_whose_side_a_later_feature_split_is_found_either_way_round() {
        for (source, target) in [(true, false), (false, true)] {
            let proof = proof_of(square_boundary(source));
            let mut edges = replay_lines(&square_boundary(target));
            let replay = named_replay(&mut edges, vec![flat_face("face")]);
            assert!(prove_selected(&proof, &replay, &mut Vec::new()).is_ok());
        }
    }

    #[test]
    fn an_equal_area_face_with_another_outline_is_refused() {
        let points = [
            (0.0, 0.0),
            (14.0, 0.0),
            (14.0, 4.0),
            (4.0, 4.0),
            (4.0, 15.0),
            (0.0, 15.0),
            (0.0, 0.0),
        ];
        let l_shape = Boundary {
            source_id: None,
            area: 100.0,
            edges: points
                .windows(2)
                .map(|pair| Edge::Line {
                    start: [pair[0].0, pair[0].1, 0.0],
                    end: [pair[1].0, pair[1].1, 0.0],
                })
                .collect(),
        };
        let mut edges = replay_lines(&square_boundary(false));
        let replay = named_replay(&mut edges, vec![flat_face("face")]);
        assert!(prove_selected(&proof_of(l_shape.clone()), &replay, &mut Vec::new()).is_err());
        let mut edges = replay_lines(&l_shape);
        let replay = named_replay(&mut edges, vec![flat_face("face")]);
        assert!(
            prove_selected(&proof_of(square_boundary(true)), &replay, &mut Vec::new()).is_err()
        );
    }

    #[test]
    fn two_faces_that_both_match_after_joining_are_ambiguous() {
        let mut edges = replay_lines(&square_boundary(false));
        for edge in &mut edges {
            edge.name = "face|twin".to_owned();
        }
        let replay = Replay {
            bodies: vec![("body".to_owned(), edges)],
            faces: vec![vec![flat_face("face"), flat_face("twin")]],
        };
        let reason =
            prove_selected(&proof_of(square_boundary(true)), &replay, &mut Vec::new()).unwrap_err();
        assert!(reason.contains("several faces"), "{reason}");
    }

    #[test]
    fn a_coplanar_edge_off_the_outline_is_not_taken_for_a_side() {
        let mut edges = replay_lines(&square_boundary(false));
        let mut replay = named_replay(&mut edges, vec![flat_face("face")]);
        replay.bodies[0]
            .1
            .push(rebuilt((20.0, 0.0), (25.0, 0.0), (30.0, 0.0)));
        assert!(prove_selected(&proof_of(square_boundary(true)), &replay, &mut Vec::new()).is_ok());
    }

    #[test]
    fn collinear_partition_matches_in_both_directions() {
        for (source, target) in [(true, false), (false, true)] {
            let source = square_boundary(source);
            let mut target = replay_lines(&square_boundary(target));
            // Naming order and edge orientation need not follow loop traversal.
            target.reverse();
            for edge in &mut target {
                std::mem::swap(&mut edge.start, &mut edge.end);
            }
            assert!(bounds(&source, &target.iter().collect::<Vec<_>>()));
        }
    }

    #[test]
    fn collinear_partition_rejects_a_real_turn_gap_or_overlap() {
        for offset in [0.001, -0.001] {
            let mut source = square_boundary(true);
            if let Some(Edge::Line { end, .. }) = source.edges.get_mut(0) {
                end[0] += offset;
            }
            let target = replay_lines(&square_boundary(false));
            assert!(!bounds(&source, &target.iter().collect::<Vec<_>>()));
            let split = replay_lines(&source);
            assert!(!bounds(
                &square_boundary(false),
                &split.iter().collect::<Vec<_>>()
            ));
        }
        let mut source = square_boundary(true);
        if let Some(Edge::Line { end, .. }) = source.edges.get_mut(0) {
            end[1] = 0.001;
        }
        if let Some(Edge::Line { start, .. }) = source.edges.get_mut(1) {
            start[1] = 0.001;
        }
        let target = replay_lines(&square_boundary(false));
        assert!(!bounds(&source, &target.iter().collect::<Vec<_>>()));
        let split = replay_lines(&source);
        assert!(!bounds(
            &square_boundary(false),
            &split.iter().collect::<Vec<_>>()
        ));
    }

    #[test]
    fn missing_face_pick_records_source_ids_on_the_row() {
        let mut boundary = quarter_disc();
        boundary.source_id = Some("face-a".to_owned());
        let mut other = boundary.clone();
        other.source_id = Some("face-b".to_owned());
        let proof = Proof {
            sketch: 0,
            name: String::new(),
            origin: [0.0; 3],
            x: [1.0, 0.0, 0.0],
            y: [0.0, 1.0, 0.0],
            faces: vec![boundary, other],
            entry: None,
            placements: Vec::new(),
            cylindrical_terminal: false,
            transform_refusal: None,
            mirrored_start: None,
            world_side: false,
            input_faces: Vec::new(),
            inferred_target: false,
            inferred_body: false,
            inferred_point_side: false,
            datum_entry: false,
            carried: None,
        };
        let mut row = dutchman_core::FeatureOutcome {
            source_id: Some("feature-a".to_owned()),
            selected_face_ids: Vec::new(),
            fillet_order_evidence: None,
            blend_diagnostics: Vec::new(),
            output: Default::default(),
            name: None,
            kind: "extrude".to_owned(),
            status: dutchman_core::FeatureStatus::Blocked,
            reason: None,
            ordinal: None,
            variant: None,
            profile_unverified: false,
            body_unchecked: false,
            reapplied: false,
            final_body: false,
            inferred: None,
            stated: None,
        };
        let replay = Replay {
            bodies: Vec::new(),
            faces: Vec::new(),
        };
        let reason = prove_for_outcome(&proof, &replay, Some(&mut row)).unwrap_err();
        assert!(reason.contains("is not among the faces SolidCraft rebuilds before it"));
        // Only the face that was not found is named, not every face of the pick.
        assert_eq!(row.selected_face_ids, ["face-a"]);
        assert_eq!(row.source_id.as_deref(), Some("feature-a"));
    }

    /// A unit quarter disc: an arc from (1, 0) to (0, 1) about the origin, closed by two lines.
    fn quarter_disc() -> Boundary {
        let half = std::f64::consts::FRAC_1_SQRT_2;
        let arc = edge(&row((1.0, 0.0), (half, half), (0.0, 1.0), (-1.0, 1.0))).unwrap();
        let line = |a: (f64, f64), b: (f64, f64)| {
            edge(&row(
                a,
                ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0),
                b,
                (b.0 - a.0, b.1 - a.1),
            ))
            .unwrap()
        };
        Boundary {
            source_id: None,
            edges: vec![
                arc,
                line((0.0, 1.0), (0.0, 0.0)),
                line((0.0, 0.0), (1.0, 0.0)),
            ],
            area: std::f64::consts::FRAC_PI_4,
        }
    }

    #[test]
    fn a_short_arc_meshed_as_one_chord_still_bounds_its_face() {
        let face = quarter_disc();
        let sides = [
            rebuilt((0.0, 1.0), (0.0, 0.5), (0.0, 0.0)),
            rebuilt((0.0, 0.0), (0.5, 0.0), (1.0, 0.0)),
        ];
        // One chord, as SolidCraft reports a small rounded corner.
        let chord = rebuilt((1.0, 0.0), (0.5, 0.5), (0.0, 1.0));
        let named: Vec<&ReplayedEdge> = sides.iter().chain([&chord]).collect();
        assert!(bounds(&face, &named));
        // Two chords meeting on the arc.
        let half = std::f64::consts::FRAC_1_SQRT_2;
        let first = rebuilt((1.0, 0.0), ((1.0 + half) / 2.0, half / 2.0), (half, half));
        let second = rebuilt((half, half), (half / 2.0, (1.0 + half) / 2.0), (0.0, 1.0));
        let named: Vec<&ReplayedEdge> = sides.iter().chain([&first, &second]).collect();
        assert!(bounds(&face, &named));
    }

    #[test]
    fn a_chord_that_leaves_the_arc_or_stops_short_does_not_bound_it() {
        let face = quarter_disc();
        let sides = [
            rebuilt((0.0, 1.0), (0.0, 0.5), (0.0, 0.0)),
            rebuilt((0.0, 0.0), (0.5, 0.0), (1.0, 0.0)),
        ];
        // Its midpoint lies outside the circle: another curve.
        let bulging = rebuilt((1.0, 0.0), (0.9, 0.9), (0.0, 1.0));
        let named: Vec<&ReplayedEdge> = sides.iter().chain([&bulging]).collect();
        assert!(!bounds(&face, &named));
        // It covers only part of the arc's turn.
        let half = std::f64::consts::FRAC_1_SQRT_2;
        let short = rebuilt((1.0, 0.0), ((1.0 + half) / 2.0, half / 2.0), (half, half));
        let named: Vec<&ReplayedEdge> = sides.iter().chain([&short]).collect();
        assert!(!bounds(&face, &named));
    }

    #[test]
    fn an_open_boundary_is_refused() {
        let line = |a: (f64, f64), b: (f64, f64)| {
            edge(&row(
                a,
                ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0),
                b,
                (b.0 - a.0, b.1 - a.1),
            ))
            .unwrap()
        };
        let boundary = Boundary {
            source_id: None,
            edges: vec![
                line((0.0, 0.0), (10.0, 0.0)),
                line((10.0, 0.0), (10.0, 10.0)),
            ],
            area: 0.0,
        };
        assert!(area(&boundary, FRAME.0, FRAME.1, FRAME.2)
            .unwrap_err()
            .contains("does not close"));
    }

    #[test]
    fn a_curve_that_is_not_a_circle_is_refused() {
        // Its tangent at the midpoint is not along the chord.
        let bad = edge(&row((0.0, 0.0), (5.0, 3.0), (10.0, 0.0), (1.0, 1.0)));
        assert!(bad.is_err());
    }

    fn arc_row(centre_z: f64, from: f64, to: f64) -> Value {
        // A quarter arc of radius 5 about the z axis at height `center_z`.
        let at = |a: f64| json!({"x": 5.0 * a.cos(), "y": 5.0 * a.sin(), "z": centre_z});
        let mid = (from + to) / 2.0;
        json!({"edge": "e", "interior": at(mid), "start": at(from), "end": at(to), "tangent": {"x": -mid.sin(), "y": mid.cos(), "z": 0.0}, "faces": []})
    }

    #[test]
    fn a_partial_cylinder_gets_a_point_on_its_middle() {
        let quarter = std::f64::consts::FRAC_PI_2;
        let line = |angle: f64| {
            let at = |z: f64| json!({"x": 5.0 * angle.cos(), "y": 5.0 * angle.sin(), "z": z});
            json!({"edge": "e", "interior": at(5.0), "start": at(0.0), "end": at(10.0), "tangent": {"x": 0.0, "y": 0.0, "z": 1.0}, "faces": []})
        };
        let rows = [
            arc_row(0.0, 0.0, quarter),
            arc_row(10.0, 0.0, quarter),
            line(0.0),
            line(quarter),
        ];
        let edges: Vec<Edge> = rows.iter().map(|r| edge(r).unwrap()).collect();
        let p = point_in(
            &Boundary {
                source_id: None,
                edges,
                area: 1.0,
            },
            false,
            false,
        )
        .unwrap();
        let half = quarter / 2.0;
        assert!((p[0] - 5.0 * half.cos()).abs() < 1e-6, "{p:?}");
        assert!((p[1] - 5.0 * half.sin()).abs() < 1e-6, "{p:?}");
        assert!((p[2] - 5.0).abs() < 1e-6, "{p:?}");
    }

    #[test]
    fn a_thin_frame_with_many_holes_gets_a_point_outside_every_hole() {
        // Synthetic rectangular frame: every old corner-triangle center lies in
        // the central opening. Twenty circular perforations occupy the top rail.
        let rectangle = |low: [f64; 2], high: [f64; 2]| {
            let corners = [low, [high[0], low[1]], high, [low[0], high[1]]];
            (0..4).map(move |k| Edge::Line {
                start: [corners[k][0], corners[k][1], 0.0],
                end: [corners[(k + 1) % 4][0], corners[(k + 1) % 4][1], 0.0],
            })
        };
        let holes: Vec<V3> = (0..20)
            .map(|k| [5.0 + 5.0 * f64::from(k), 79.0, 0.0])
            .collect();
        let mut edges: Vec<Edge> = rectangle([0.0, 0.0], [120.0, 80.0])
            .chain(rectangle([2.0, 2.0], [118.0, 78.0]))
            .collect();
        edges.extend(holes.iter().map(|&center| Edge::Circle {
            start: add(center, [0.35, 0.0, 0.0]),
            mid: add(center, [-0.35, 0.0, 0.0]),
            center,
            radius: 0.35,
            axis: [0.0, 0.0, 1.0],
        }));
        let p = point_in(
            &Boundary {
                source_id: None,
                edges,
                area: 0.0,
            },
            true,
            false,
        )
        .unwrap();
        assert_eq!(p[2], 0.0);
        assert!(
            p[0] > 0.001 && p[0] < 119.999 && p[1] > 0.001 && p[1] < 79.999,
            "{p:?}"
        );
        assert!(
            p[0] < 1.999 || p[0] > 118.001 || p[1] < 1.999 || p[1] > 78.001,
            "{p:?}"
        );
        assert!(holes.iter().all(|&c| norm(sub(p, c)) > 0.351), "{p:?}");
    }

    #[test]
    fn a_square_face_gets_a_point_well_inside() {
        let corners = [(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)];
        let edges: Vec<Edge> = (0..4)
            .map(|k| {
                let (a, b) = (corners[k], corners[(k + 1) % 4]);
                edge(&row(
                    a,
                    ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0),
                    b,
                    ((b.0 - a.0) / 10.0, (b.1 - a.1) / 10.0),
                ))
                .unwrap()
            })
            .collect();
        let p = point_in(
            &Boundary {
                source_id: None,
                edges,
                area: 100.0,
            },
            false,
            false,
        )
        .unwrap();
        assert!(
            p[0] > 1.0 && p[0] < 9.0 && p[1] > 1.0 && p[1] < 9.0,
            "{p:?}"
        );
    }

    /// A body whose two ends, at heights 0 and 40, are faces of the same circle.
    fn drum() -> Replay {
        let ring = |name: &str, z: f64| ReplayedEdge {
            start: [10.0, 0.0, z],
            mid: [-10.0, 0.0, z],
            end: [10.0, 0.0, z],
            length: TAU * 10.0,
            name: name.to_owned(),
            index: None,
            circle: None,
        };
        let end = |name: &str, z: f64, side: f64| ReplayedFace {
            name: name.to_owned(),
            area: std::f64::consts::PI * 100.0,
            normal: Some([0.0, 0.0, side]),
            cylinder: None,
            point: [0.0, 0.0, z],
        };
        Replay {
            bodies: vec![(
                "body".to_owned(),
                vec![ring("low", 0.0), ring("high", 40.0)],
            )],
            faces: vec![vec![end("low", 0.0, -1.0), end("high", 40.0, 1.0)]],
        }
    }

    #[test]
    fn the_other_end_of_a_prism_is_a_face_the_mapped_face_could_stand_for() {
        let proof = testing_disc(0.0, 2);
        let replay = drum();
        let mirrored = prove(&proof, &replay).unwrap();
        let caps = caps(&proof, &replay);
        let [cap] = caps.as_slice() else {
            panic!("{caps:?}");
        };
        assert!((cap.shift.abs() - 40.0).abs() < 1e-9, "{cap:?}");
        // The other end faces the other way.
        assert_eq!(cap.mirrored, !mirrored);
        // Its sketch is a copy of the mapped one on that plane.
        let moved = proof.shifted(cap.shift).unwrap();
        assert!((moved.origin[2] - 40.0).abs() < 1e-9);
        assert_eq!(prove(&moved, &replay).unwrap(), cap.mirrored);
        // A face of another size is no other end.
        let mut thin = replay.clone();
        thin.faces[0][1].area = 10.0;
        assert!(super::caps(&proof, &thin).is_empty());
    }

    #[test]
    fn the_next_face_settles_which_end_an_extrude_grew() {
        let proof = testing_disc(0.0, 2);
        let replay = drum();
        let exact = prove(&proof, &replay).unwrap();
        let caps = caps(&proof, &replay);
        // Grown 55 mm outward from the high end, the extrude ends at 95: the face the next
        // feature takes is there.
        let picked = cap_ending_at(&proof, exact, &caps, 55.0, &testing_disc(95.0, 4));
        assert_eq!(picked, Some(caps.first().copied()));
        // Grown from the low end it ends at -55.
        let picked = cap_ending_at(&proof, exact, &caps, 55.0, &testing_disc(-55.0, 4));
        assert_eq!(picked, Some(None));
        // Nowhere either end reaches: no choice.
        assert_eq!(
            cap_ending_at(&proof, exact, &caps, 55.0, &testing_disc(300.0, 4)),
            None
        );
        // Without another end, the mapped one is all there is to be chosen.
        assert_eq!(
            cap_ending_at(&proof, exact, &[], 55.0, &testing_disc(-55.0, 4)),
            Some(None)
        );
    }

    /// A ring face: a circle of radius 10 with a circle of radius 4 inside it, at height 0.
    fn ring_face() -> Proof {
        let mut proof = testing_disc(0.0, 2);
        let at = |x: f64| [x, 0.0, 0.0];
        proof.faces[0].edges.push(Edge::Circle {
            start: at(4.0),
            mid: at(-4.0),
            center: at(0.0),
            radius: 4.0,
            axis: [0.0, 0.0, 1.0],
        });
        proof.faces[0].area = std::f64::consts::PI * 84.0;
        proof
    }

    /// Two square faces side by side, the first with a round hole: taken as every profile, the
    /// hole would be filled, and nothing tells the loops of the shared side apart.
    #[test]
    fn faces_that_share_an_edge_never_fill_a_hole_between_them() {
        let square = |left: f64| {
            let at = |x: f64, y: f64| [left + x, y, 0.0];
            let corners = [at(0.0, 0.0), at(10.0, 0.0), at(10.0, 10.0), at(0.0, 10.0)];
            (0..4)
                .map(|k| Edge::Line {
                    start: corners[k],
                    end: corners[(k + 1) % 4],
                })
                .collect::<Vec<_>>()
        };
        let hole = Edge::Circle {
            start: [7.0, 5.0, 0.0],
            mid: [3.0, 5.0, 0.0],
            center: [5.0, 5.0, 0.0],
            radius: 2.0,
            axis: [0.0, 0.0, 1.0],
        };
        let face = |edges: Vec<Edge>| Boundary {
            source_id: None,
            edges,
            area: 0.0,
        };
        let picked = |faces: Vec<Boundary>| {
            let mut proof = testing_disc(0.0, 2);
            proof.faces = faces;
            let (_, mapped) = proof.sketch(false).unwrap();
            selection(&proof.faces, proof.origin, proof.x, proof.y, &mapped)
        };
        let drilled = || {
            let mut edges = square(0.0);
            edges.push(hole.clone());
            face(edges)
        };
        let box_of = |low: [f64; 2], high: [f64; 2]| {
            let at = |x: f64, y: f64| [x, y, 0.0];
            let corners = [
                at(low[0], low[1]),
                at(high[0], low[1]),
                at(high[0], high[1]),
                at(low[0], high[1]),
            ];
            face(
                (0..4)
                    .map(|k| Edge::Line {
                        start: corners[k],
                        end: corners[(k + 1) % 4],
                    })
                    .collect(),
            )
        };
        let whole = Ok(json!({"type": "all"}));
        assert_eq!(picked(vec![face(square(0.0)), face(square(10.0))]), whole);
        let left = picked(vec![drilled(), face(square(10.0))]).unwrap_err();
        assert!(left.contains("leave a hole"), "{left}");
        // A shorter box on a part of the drilled face's side: each is taken as it is.
        let beside = picked(vec![drilled(), box_of([10.0, 2.0], [20.0, 8.0])]).unwrap();
        assert_eq!(beside["type"], "whole_boundaries", "{beside}");
        let holes: Vec<usize> = beside["profiles"]
            .as_array()
            .unwrap()
            .iter()
            .map(|profile| profile["holes"].as_array().unwrap().len())
            .collect();
        assert_eq!(holes.iter().sum::<usize>(), 1, "{beside}");
        assert_eq!(holes.len(), 2, "{beside}");
        // Two half rings, neither with a hole of its own.
        let arc = |radius: f64, side: f64| Edge::Arc {
            start: [radius, 0.0, 0.0],
            mid: [0.0, side * radius, 0.0],
            end: [-radius, 0.0, 0.0],
            center: [0.0, 0.0, 0.0],
            radius,
            axis: [0.0, 0.0, side],
        };
        let line = |from: f64, to: f64| Edge::Line {
            start: [from, 0.0, 0.0],
            end: [to, 0.0, 0.0],
        };
        let half = |inner: f64, side: f64| {
            let mut edges = vec![arc(10.0, side)];
            if inner > 0.0 {
                edges.extend([line(-10.0, -inner), arc(inner, side), line(inner, 10.0)]);
            } else {
                edges.push(line(-10.0, 10.0));
            }
            face(edges)
        };
        let ring = picked(vec![half(4.0, 1.0), half(4.0, -1.0)]).unwrap_err();
        assert!(ring.contains("leave a hole"), "{ring}");
        assert_eq!(picked(vec![half(0.0, 1.0), half(0.0, -1.0)]), whole);
        // Four strips around an opening, the end of each on a part of the next one's side.
        let frame = vec![
            box_of([0.0, 0.0], [7.0, 3.0]),
            box_of([7.0, 0.0], [10.0, 7.0]),
            box_of([3.0, 7.0], [10.0, 10.0]),
            box_of([0.0, 3.0], [3.0, 10.0]),
        ];
        assert!(!share_an_edge(&frame));
        let framed = picked(frame).unwrap_err();
        assert!(framed.contains("leave a hole"), "{framed}");
        // Two faces along one side of the first: nothing stays open.
        let along = vec![
            face(square(0.0)),
            box_of([10.0, 0.0], [20.0, 5.0]),
            box_of([10.0, 5.0], [20.0, 10.0]),
        ];
        let (x, y) = ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        assert_eq!(
            leave_a_hole(&split_sides(&along), [0.0; 3], x, y),
            Ok(false)
        );
        assert_eq!(picked(along), whole);
        // A side that three faces have leaves an outline with loose ends.
        let loose = picked(vec![
            face(square(0.0)),
            box_of([10.0, 0.0], [20.0, 10.0]),
            box_of([10.0, 0.0], [15.0, 10.0]),
        ])
        .unwrap_err();
        assert!(loose.contains("does not close"), "{loose}");
        // The disc in the hole is a face of the selection too, so nothing stays open.
        let filled = vec![drilled(), face(square(10.0)), face(vec![hole.clone()])];
        assert_eq!(picked(filled), whole);
    }

    #[test]
    fn an_extrude_of_a_face_with_a_hole_takes_the_ring_and_not_the_disc_in_the_hole() {
        let ring = ring_face();
        let (_, mapped) = ring.sketch(false).unwrap();
        let chosen = selection(&ring.faces, ring.origin, ring.x, ring.y, &mapped).unwrap();
        assert_eq!(chosen["type"], "whole_boundaries", "{chosen}");
        let [profile] = chosen["profiles"].as_array().unwrap().as_slice() else {
            panic!("{chosen}");
        };
        assert_eq!(profile["outer"].as_array().unwrap().len(), 1, "{chosen}");
        let [hole] = profile["holes"].as_array().unwrap().as_slice() else {
            panic!("{chosen}");
        };
        assert_eq!(hole.as_array().unwrap().len(), 1, "{chosen}");
        assert_ne!(profile["outer"], *hole, "{chosen}");
        // A face without a hole stays every profile of its sketch.
        let disc = testing_disc(0.0, 2);
        let (_, mapped) = disc.sketch(false).unwrap();
        assert_eq!(
            selection(&disc.faces, disc.origin, disc.x, disc.y, &mapped).unwrap(),
            json!({"type": "all"})
        );
        // With the disc in the hole selected as well, both faces draw the hole's circle.
        let mut both = ring_face();
        let filling = both.faces[0].edges[1].clone();
        both.faces.push(Boundary {
            source_id: None,
            edges: vec![filling],
            area: std::f64::consts::PI * 16.0,
        });
        let (_, mapped) = both.sketch(false).unwrap();
        assert_eq!(
            selection(&both.faces, both.origin, both.x, both.y, &mapped).unwrap(),
            json!({"type": "all"})
        );
    }

    #[test]
    fn the_pieces_of_a_split_edge_still_bound_the_face() {
        let proof = testing_disc(0.0, 2);
        let mut replay = drum();
        // The circle comes back as two half circles, as SolidCraft numbers the pieces of a split edge.
        let half = |name: &str, from: f64, to: f64| ReplayedEdge {
            start: [10.0 * from, 0.0, 0.0],
            mid: [0.0, 10.0 * if from > 0.0 { 1.0 } else { -1.0 }, 0.0],
            end: [10.0 * to, 0.0, 0.0],
            length: std::f64::consts::PI * 10.0,
            name: name.to_owned(),
            index: None,
            circle: None,
        };
        replay.bodies[0].1 = vec![half("wall|low~1", 1.0, -1.0), half("wall|low~2", -1.0, 1.0)];
        replay.faces[0].truncate(1);
        assert!(prove(&proof, &replay).is_ok());
        assert!(joins_face("wall|low~12", "low", &[]));
        assert!(!joins_face("wall|lower~1", "low", &[]));
        assert!(!joins_face("wall|low~x", "low", &[]));
        // A face of that very name is the one the edge joins.
        let mut other = replay.faces[0][0].clone();
        other.name = "low~2".to_owned();
        assert!(!joins_face("wall|low~2", "low", &[other]));
    }
}

/// Defer an unstated hole target to the actual body before the hole.
pub(super) fn inferred_hole_target(placements: &[Value]) -> Result<super::blend::Pending, String> {
    if placements.is_empty() || placements.len() > EDGES {
        return Err("its hole positions are empty or exceed the resolution limit".into());
    }
    let first = placements.first().ok_or("its hole positions are missing")?;
    let direction = v3(first.get("direction"))
        .and_then(unit)
        .ok_or("its hole direction is not resolved")?;
    let points = placements
        .iter()
        .map(|p| {
            let along = v3(p.get("direction"))
                .and_then(unit)
                .ok_or("its hole direction is not resolved")?;
            if dot(along, direction) < 1.0 - 1e-9 {
                return Err("its hole positions have different drilling directions".to_owned());
            }
            v3(p.get("position")).ok_or_else(|| "its hole position is not resolved".to_owned())
        })
        .collect::<Result<Vec<_>, String>>()?;
    let normal = scale(direction, -1.0);
    let helper = if normal.first().copied().unwrap_or(0.0).abs() < 0.9 {
        [1.0, 0.0, 0.0]
    } else {
        [0.0, 1.0, 0.0]
    };
    let x = unit(cross(helper, normal)).ok_or("its hole direction is not resolved")?;
    let proof = Proof {
        sketch: 0,
        name: String::new(),
        origin: *points.first().ok_or("its hole positions are missing")?,
        x,
        y: cross(normal, x),
        faces: Vec::new(),
        entry: Some((direction, true)),
        placements: points,
        cylindrical_terminal: false,
        transform_refusal: None,
        mirrored_start: None,
        world_side: false,
        input_faces: Vec::new(),
        inferred_target: true,
        inferred_body: false,
        inferred_point_side: false,
        datum_entry: false,
        carried: None,
    };
    Ok(EntryFace {
        point: proof.origin,
        normal,
        proof,
        rings: Vec::new(),
        sagitta: 0.0,
    }
    .into_pending())
}

/// Select exactly one bounded face on the rebuilt input, never on final geometry.
pub(super) fn infer_hole_target(proof: &Proof, replay: &Replay) -> Result<String, String> {
    if proof.inferred_body {
        return match replay.bodies.as_slice() {
            [(body, _)] => Ok(body.clone()),
            _ => Err("its target body is not stated in the file; exactly one rebuilt body must exist before the hole".into()),
        };
    }
    const NONE: &str = "its target face is not stated in the file; no rebuilt face contains every hole position with the required inward direction";
    const MANY: &str = "its target face is not stated in the file; several rebuilt faces contain every hole position with the required inward direction";
    let direction = proof.entry.map(|e| e.0).ok_or(NONE)?;
    if replay.faces.len() != replay.bodies.len()
        || proof.placements.is_empty()
        || proof.placements.len() > EDGES
    {
        return Err(
            "its unstated hole target needs bounded faces of every rebuilt input body".into(),
        );
    }
    let mut planar = Vec::new();
    let mut cylindrical = Vec::new();
    for cylindrical_pass in [false, true] {
        for ((body, edges), faces) in replay.bodies.iter().zip(&replay.faces) {
            if faces.len() > EDGES || edges.len() > EDGES {
                return Err("its hole target topology exceeds the resolution limit".into());
            }
            for face in faces {
                if face.cylinder.is_some() != cylindrical_pass {
                    continue;
                }
                if let Some(normal) = face
                    .normal
                    .filter(|_| face.cylinder.is_none())
                    .and_then(unit)
                {
                    if dot(normal, direction).abs() < 1.0 - 1e-9
                        || (!proof.inferred_point_side && dot(normal, direction) > 0.0)
                        || !proof
                            .placements
                            .iter()
                            .all(|p| dot(sub(*p, face.point), normal).abs() <= NEAR)
                    {
                        continue;
                    }
                    let boundary = inferred_boundary(face, edges)?;
                    // A hole written with `flip` leaves the material and removes
                    // nothing, so its entry face faces along its direction. The
                    // frame follows the face; the stated direction is kept.
                    let mut frame = proof.clone();
                    frame.x = unit(sub(frame.x, scale(normal, dot(frame.x, normal))))
                        .ok_or("its inferred hole entry has no planar frame")?;
                    frame.y = cross(normal, frame.x);
                    let rings = planar_rings(&boundary, frame.origin, normal, frame.x, frame.y)?;
                    let sagitta = boundary
                        .edges
                        .iter()
                        .map(|edge| match edge {
                            Edge::Line { .. } => 0.0,
                            Edge::Arc { radius, .. } => {
                                radius
                                    * (1.0
                                        - (edge_sweep(edge).abs() / f64::from(ARC_STEPS) / 2.0)
                                            .cos())
                            }
                            Edge::Circle { radius, .. } => {
                                radius * (1.0 - (TAU / f64::from(CIRCLE_STEPS) / 2.0).cos())
                            }
                            Edge::Ellipse(piece) => piece.sagitta(),
                        })
                        .fold(0.0, f64::max);
                    let entry = EntryFace {
                        point: face.point,
                        normal,
                        proof: frame,
                        rings,
                        sagitta,
                    };
                    if proof.placements.iter().all(|p| entry.contains(*p)) {
                        planar.push(body.clone());
                    }
                } else if let Some(cylinder) = face.cylinder {
                    let Some(axis) = unit(cylinder.axis) else {
                        continue;
                    };
                    let radial = |p: V3| {
                        let delta = sub(p, cylinder.origin);
                        sub(delta, scale(axis, dot(delta, axis)))
                    };
                    if !proof.placements.iter().all(|p| {
                        let r = radial(*p);
                        (norm(r) - cylinder.radius).abs() <= NEAR
                    }) {
                        continue;
                    }
                    // Two measured full rims establish a whole bounded cylinder. Partial
                    // cylinders cannot supply a unique target proof without their trims.
                    let rims: Vec<_> = edges
                        .iter()
                        .filter(|e| e.name.split('|').any(|name| name == face.name))
                        .filter_map(|e| e.circle.as_ref())
                        .filter(|c| {
                            c.whole
                                && (c.radius - cylinder.radius).abs() <= NEAR
                                && dot(c.axis, axis).abs() > 1.0 - 1e-9
                                && norm(radial(c.center)) <= NEAR
                        })
                        .collect();
                    let [first, last] = rims.as_slice() else {
                        return Err("its unstated cylindrical hole target needs two complete measured rims, which is not supported yet".into());
                    };
                    let a = dot(sub(first.center, cylinder.origin), axis);
                    let b = dot(sub(last.center, cylinder.origin), axis);
                    if proof.placements.iter().all(|p| {
                        let h = dot(sub(*p, cylinder.origin), axis);
                        h > a.min(b) + NEAR && h < a.max(b) - NEAR
                    }) && cylinder_drills_inward(
                        proof,
                        first.center,
                        cylinder.radius,
                        axis,
                        edges,
                        faces,
                    )? {
                        cylindrical.push(body.clone());
                    }
                }
            }
        }
        let found = if cylindrical_pass {
            &cylindrical
        } else {
            &planar
        };
        match found.as_slice() {
            [target] => return Ok(target.clone()),
            [] => {}
            _ => return Err(MANY.into()),
        }
    }
    Err(NONE.into())
}

#[cfg(test)]
mod inferred_hole_tests {
    use super::*;
    use crate::verify::ReplayedFace;

    fn replay() -> Replay {
        let corners = [
            [0.0, 0.0, 0.0],
            [10.0, 0.0, 0.0],
            [10.0, 10.0, 0.0],
            [0.0, 10.0, 0.0],
        ];
        let edges = corners
            .iter()
            .zip(corners.iter().cycle().skip(1))
            .take(4)
            .map(|(a, b)| ReplayedEdge {
                start: *a,
                end: *b,
                mid: scale(add(*a, *b), 0.5),
                length: norm(sub(*b, *a)),
                name: "entry|side".into(),
                index: None,
                circle: None,
            })
            .collect();
        Replay {
            bodies: vec![("block".into(), edges)],
            faces: vec![vec![ReplayedFace {
                name: "entry".into(),
                area: 100.0,
                normal: Some([0.0, 0.0, 1.0]),
                cylinder: None,
                point: [0.0, 0.0, 0.0],
            }]],
        }
    }
    fn proof(points: &[[f64; 3]]) -> Proof {
        let placements: Vec<_> = points
            .iter()
            .map(|p| json!({"position":{"x":p[0],"y":p[1],"z":p[2]},"direction":{"x":0.0,"y":0.0,"z":-1.0}}))
            .collect();
        let pending = inferred_hole_target(&placements).unwrap();
        assert!(pending.needs_circle_carriers());
        pending.face.unwrap()
    }
    #[test]
    fn unstated_hole_target_keeps_measured_circular_planar_boundaries() {
        let p = proof(&[[0.0, 0.0, 0.0], [1.0, 1.0, 0.0]]);
        let circle = crate::verify::ReplayedCircle {
            center: [0.0, 0.0, 0.0],
            axis: [0.0, 0.0, 1.0],
            radius: 5.0,
            length: TAU * 5.0,
            whole: true,
        };
        let edge = ReplayedEdge {
            start: [5.0, 0.0, 0.0],
            end: [5.0, 0.0, 0.0],
            mid: [-5.0, 0.0, 0.0],
            length: TAU * 5.0,
            name: "entry|wall".into(),
            index: None,
            circle: Some(circle),
        };
        let mut r = Replay {
            bodies: vec![("round".into(), vec![edge])],
            faces: vec![vec![ReplayedFace {
                name: "entry".into(),
                area: std::f64::consts::PI * 25.0,
                normal: Some([0.0, 0.0, 1.0]),
                cylinder: None,
                point: [0.0, 0.0, 0.0],
            }]],
        };
        assert_eq!(infer_hole_target(&p, &r).unwrap(), "round");
        r.faces[0][0].normal = Some([0.0, 0.0, -1.0]);
        let mut flipped = p.clone();
        flipped.inferred_point_side = true;
        assert_eq!(infer_hole_target(&flipped, &r).unwrap(), "round");
        r.faces[0][0].normal = Some([0.0, 0.0, 1.0]);
        r.bodies[0].1[0].circle = None;
        assert!(infer_hole_target(&p, &r)
            .unwrap_err()
            .contains("boundary that is not supported yet"));
    }

    #[test]
    fn cylindrical_hole_targets_need_unique_rims_and_a_proven_material_side() {
        let circles: Vec<_> = [0.0, 10.0]
            .into_iter()
            .enumerate()
            .map(|(i, z)| ReplayedEdge {
                start: [5.0, 0.0, z],
                end: [5.0, 0.0, z],
                mid: [-5.0, 0.0, z],
                length: TAU * 5.0,
                name: format!("wall|cap{i}"),
                index: None,
                circle: Some(crate::verify::ReplayedCircle {
                    center: [0.0, 0.0, z],
                    axis: [0.0, 0.0, 1.0],
                    radius: 5.0,
                    length: TAU * 5.0,
                    whole: true,
                }),
            })
            .collect();
        let wall = ReplayedFace {
            name: "wall".into(),
            area: TAU * 50.0,
            normal: None,
            cylinder: Some(crate::verify::ReplayedCylinder {
                origin: [0.0, 0.0, 0.0],
                axis: [0.0, 0.0, 1.0],
                radius: 5.0,
            }),
            point: [5.0, 0.0, 5.0],
        };
        let cap = ReplayedFace {
            name: "cap0".into(),
            area: std::f64::consts::PI * 25.0,
            normal: Some([0.0, 0.0, -1.0]),
            cylinder: None,
            point: [0.0, 0.0, 0.0],
        };
        let mut r = Replay {
            bodies: vec![("round".into(), circles)],
            faces: vec![vec![wall, cap]],
        };
        let p = inferred_hole_target(&[
            json!({"position":{"x":5.0,"y":0.0,"z":5.0},"direction":{"x":-1.0,"y":0.0,"z":0.0}}),
        ])
        .unwrap()
        .face
        .unwrap();
        assert_eq!(infer_hole_target(&p, &r).unwrap(), "round");
        r.bodies.push(r.bodies[0].clone());
        r.faces.push(r.faces[0].clone());
        assert!(infer_hole_target(&p, &r)
            .unwrap_err()
            .contains("several rebuilt faces"));
        r.bodies.pop();
        r.faces.pop();
        r.faces[0].pop();
        assert!(infer_hole_target(&p, &r)
            .unwrap_err()
            .contains("material side"));
    }

    #[test]
    fn unstated_hole_body_uses_only_one_rebuilt_body() {
        let proof = inferred_hole_body([2.0, 2.0, 0.0], [0.0, 0.0, -1.0])
            .unwrap()
            .face
            .unwrap();
        let mut r = replay();
        r.faces.clear();
        assert_eq!(infer_hole_target(&proof, &r).unwrap(), "block");
        r.bodies.push(r.bodies[0].clone());
        assert!(infer_hole_target(&proof, &r)
            .unwrap_err()
            .contains("exactly one rebuilt body"));
        r.bodies.clear();
        assert!(infer_hole_target(&proof, &r)
            .unwrap_err()
            .contains("exactly one rebuilt body"));
    }

    #[test]
    fn a_stepped_hole_needs_its_datum_on_the_entry_face() {
        let on = proof(&[[2.0, 2.0, 0.0]]);
        assert_eq!(
            prove_datum_entry(&on, &replay()).unwrap(),
            on.entry.unwrap().0
        );
        assert!(prove_datum_entry(&proof(&[[2.0, 2.0, 1.0]]), &replay())
            .unwrap_err()
            .contains("not proven to lie on the face it enters"));
    }

    #[test]
    fn unstated_hole_target_requires_one_face_for_every_position() {
        let p = proof(&[[2.0, 2.0, 0.0], [7.0, 7.0, 0.0]]);
        let mut r = replay();
        assert_eq!(infer_hole_target(&p, &r).unwrap(), "block");
        r.bodies.push(r.bodies[0].clone());
        r.faces.push(r.faces[0].clone());
        assert!(infer_hole_target(&p, &r)
            .unwrap_err()
            .contains("several rebuilt faces"));
        assert!(
            infer_hole_target(&proof(&[[2.0, 2.0, 0.0], [12.0, 2.0, 0.0]]), &replay())
                .unwrap_err()
                .contains("no rebuilt face")
        );
        assert!(infer_hole_target(&proof(&[[2.0, 2.0, 1.0]]), &replay())
            .unwrap_err()
            .contains("no rebuilt face"));
        let mut reversed_plane_axis = replay();
        reversed_plane_axis.faces[0][0].normal = Some([0.0, 0.0, -1.0]);
        assert!(infer_hole_target(&p, &reversed_plane_axis)
            .unwrap_err()
            .contains("no rebuilt face"));
        let mut flipped = p.clone();
        flipped.inferred_point_side = true;
        let target = infer_hole_target(&flipped, &reversed_plane_axis).unwrap();
        assert_eq!(target, "block");
        // Opposite surface orientations cannot disambiguate coincident entries.
        reversed_plane_axis.bodies.push(r.bodies[0].clone());
        reversed_plane_axis.faces.push(r.faces[0].clone());
        assert!(infer_hole_target(&flipped, &reversed_plane_axis)
            .unwrap_err()
            .contains("several rebuilt faces"));
    }
}

/// Defer the entry of a stepped hole that starts on a datum: SolidCraft cuts the recess from
/// the face the hole enters, so that face has to lie on the datum.
pub(super) fn datum_hole_entry(placements: &[Value]) -> Result<super::blend::Pending, String> {
    let mut pending = inferred_hole_target(placements)?;
    if let Some(proof) = &mut pending.face {
        proof.datum_entry = true;
    }
    Ok(pending)
}

/// The unchanged drilling direction, once one rebuilt face holds every position.
pub(super) fn prove_datum_entry(proof: &Proof, replay: &Replay) -> Result<V3, String> {
    const GAP: &str = "its counterbore or countersink starts on a datum that is not proven to lie on the face it enters; SolidCraft would cut it from that face";
    infer_hole_target(proof, replay).map_err(|_| GAP)?;
    Ok(proof.entry.ok_or(GAP)?.0)
}

pub(super) fn inferred_hole_body(
    position: V3,
    direction: V3,
) -> Result<super::blend::Pending, String> {
    let xyz = |v: V3| {
        let [x, y, z] = v;
        json!({"x":x,"y":y,"z":z})
    };
    let mut pending =
        inferred_hole_target(&[json!({"position":xyz(position),"direction":xyz(direction)})])?;
    if let Some(proof) = &mut pending.face {
        proof.inferred_body = true;
    }
    Ok(pending)
}

fn inferred_boundary(face: &ReplayedFace, edges: &[ReplayedEdge]) -> Result<Boundary, String> {
    let mut boundary = Boundary {
        source_id: None,
        edges: Vec::new(),
        area: face.area,
    };
    for edge in edges
        .iter()
        .filter(|e| e.name.split('|').any(|name| name == face.name))
    {
        boundary.edges.push(if is_straight(edge) {
            Edge::Line {
                start: edge.start,
                end: edge.end,
            }
        } else if let Some(circle) = &edge.circle {
            if circle.whole {
                Edge::Circle {
                    start: edge.start,
                    mid: edge.mid,
                    center: circle.center,
                    axis: circle.axis,
                    radius: circle.radius,
                }
            } else {
                Edge::Arc {
                    start: edge.start,
                    mid: edge.mid,
                    end: edge.end,
                    center: circle.center,
                    axis: circle.axis,
                    radius: circle.radius,
                }
            }
        } else {
            return Err(
                "its unstated hole target has a rebuilt boundary that is not supported yet".into(),
            );
        });
    }
    Ok(boundary)
}

/// A cylindrical carrier has no outward side. The parity of the adjacent planar
/// cap's other loops proves whether material is radially inside or outside the rim.
fn cylinder_drills_inward(
    proof: &Proof,
    center: V3,
    radius: f64,
    axis: V3,
    edges: &[ReplayedEdge],
    faces: &[ReplayedFace],
) -> Result<bool, String> {
    const UNKNOWN: &str = "its unstated cylindrical hole target has no proven material side, which is not supported yet";
    let direction = proof.entry.map(|e| e.0).ok_or(UNKNOWN)?;
    for cap in faces {
        let Some(normal) = cap.normal.and_then(unit) else {
            continue;
        };
        if dot(normal, axis).abs() < 1.0 - 1e-9 || dot(sub(center, cap.point), normal).abs() > NEAR
        {
            continue;
        }
        let mut boundary = inferred_boundary(cap, edges)?;
        let before = boundary.edges.len();
        boundary.edges.retain(|edge| !matches!(edge, Edge::Circle {center:c,radius:r,..} if norm(sub(*c,center)) <= NEAR && (*r-radius).abs() <= NEAR));
        if before != boundary.edges.len().saturating_add(1) {
            continue;
        }
        let helper = if normal.first().copied().unwrap_or(0.0).abs() < 0.9 {
            [1.0, 0.0, 0.0]
        } else {
            [0.0, 1.0, 0.0]
        };
        let x = unit(cross(helper, normal)).ok_or(UNKNOWN)?;
        let y = cross(normal, x);
        let rings = planar_rings(&boundary, center, normal, x, y)?;
        let slack = boundary
            .edges
            .iter()
            .map(|e| match e {
                Edge::Line { .. } => 0.0,
                Edge::Ellipse(piece) => piece.sagitta(),
                Edge::Circle { radius, .. } => {
                    radius * (1.0 - (TAU / f64::from(CIRCLE_STEPS) / 2.0).cos())
                }
                Edge::Arc { radius, .. } => {
                    radius * (1.0 - (edge_sweep(e).abs() / f64::from(ARC_STEPS) / 2.0).cos())
                }
            })
            .fold(0.0, f64::max)
            + NEAR;
        for p in &proof.placements {
            let delta = sub(*p, center);
            let radial = unit(sub(delta, scale(axis, dot(delta, axis)))).ok_or(UNKNOWN)?;
            let on = scale(radial, radius);
            let uv = [dot(on, x), dot(on, y)];
            if !rings.iter().all(|ring| {
                ring.iter()
                    .zip(ring.iter().cycle().skip(1))
                    .take(ring.len())
                    .all(|(a, b)| segment_distance(uv, *a, *b) > slack)
            }) {
                return Err(UNKNOWN.into());
            }
            let inward = if rings.iter().filter(|ring| inside(ring, uv)).count() % 2 == 0 {
                scale(radial, -1.0)
            } else {
                radial
            };
            if dot(inward, direction) < 1.0 - 1e-9 {
                return Ok(false);
            }
        }
        return Ok(true);
    }
    Err(UNKNOWN.into())
}

#[cfg(test)]
mod axial_cylinder_tests {
    use super::*;

    fn plane_at(z: f64) -> Value {
        json!({"kind":"plane", "origin":{"x":0,"y":0,"z":z},
            "normal":{"x":0,"y":0,"z":1}})
    }

    #[test]
    fn cylinder_axial_cap_requires_independent_agreement() {
        assert_eq!(unique_axial_cap(&[7.0, 7.0], &[7.0]), Ok(7.0));
        assert!(unique_axial_cap(&[7.0], &[])
            .unwrap_err()
            .contains("no stated"));
        assert!(unique_axial_cap(&[7.0], &[8.0]).is_err());
    }

    #[test]
    fn cylinder_axial_cap_missing_or_two_heights_refuses() {
        assert!(unique_axial_cap(&[], &[7.0])
            .unwrap_err()
            .contains("no new"));
        assert!(unique_axial_cap(&[7.0, 9.0], &[7.0, 9.0])
            .unwrap_err()
            .contains("one forward"));
    }

    #[test]
    fn cylinder_axial_cap_opposite_direction() {
        let height = axial_plane_height(&plane_at(-7.0), [0.0; 3], [0.0, 0.0, -1.0]).unwrap();
        assert_eq!(unique_axial_cap(&[height], &[7.0]), Ok(7.0));
        assert!(unique_axial_cap(&[-height], &[7.0]).is_err());
    }

    #[test]
    fn cylinder_axial_cap_counts_from_offset_start() {
        let height = axial_plane_height(&plane_at(9.0), [0.0, 0.0, 2.0], [0.0, 0.0, 1.0]).unwrap();
        assert_eq!(unique_axial_cap(&[height], &[7.0]), Ok(7.0));
        assert!(unique_axial_cap(&[height], &[9.0]).is_err());
    }
}

#[cfg(test)]
mod offset_side_tests {
    use super::offset_side;

    #[test]
    fn one_new_end_plane_settles_the_side() {
        // A plane 10 mm ahead, whichever sign the source gave the 3 mm.
        for amount in [3.0, -3.0] {
            assert_eq!(offset_side(&[13.0], 10.0, amount), Ok(13.0));
            assert_eq!(offset_side(&[7.0, 7.0], 10.0, amount), Ok(7.0));
        }
        // The stated distance is kept, not the rounding of the stored plane.
        assert_eq!(offset_side(&[13.0 + 1e-9], 10.0, 3.0), Ok(13.0));
    }

    #[test]
    fn anything_else_settles_nothing() {
        for (caps, amount) in [
            (&[][..], 3.0),
            // On the face itself, at both sides, and somewhere else.
            (&[10.0][..], 3.0),
            (&[13.0, 7.0][..], 3.0),
            (&[12.0][..], 3.0),
            // Behind the start of the sweep.
            (&[-2.0][..], 12.0),
            // Too close to tell apart, and not a number.
            (&[10.0][..], 1e-9),
            (&[13.0][..], f64::NAN),
        ] {
            assert!(
                offset_side(caps, 10.0, amount).is_err(),
                "{caps:?} {amount}"
            );
        }
    }
}
