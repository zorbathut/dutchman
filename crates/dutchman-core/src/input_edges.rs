//! Edge sampling over the geometry of stored intermediate results.

use cadmpeg_core::decode::{DecodeArena, DecodeContext, DecodePolicy};
use cadmpeg_ir::geometry::SolvedCurveGeometry;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// How far (mm) a stored curve's trimmed ends may lie from its own vertices. CAD kernels fit
/// intersection curves to about this, so an exact match would refuse ordinary edges.
const END_MM: f64 = 1e-3;

#[cfg(test)]
pub(crate) fn sample(ir: &cadmpeg_ir::CadIr, id: &str, body: &str) -> Option<Value> {
    sample_in(&Records::new(&ir.geometry), id, body)
}

/// The records of a stored state that sampling reads, by id. The first record of a repeated id
/// counts, as in a search from the start.
pub(crate) struct Records<'a> {
    bodies: HashMap<&'a str, &'a cadmpeg_ir::topology::Body>,
    edges: HashMap<&'a str, &'a cadmpeg_ir::topology::Edge>,
    curves: HashMap<&'a str, &'a cadmpeg_ir::geometry::Curve>,
    vertices: HashMap<&'a str, &'a cadmpeg_ir::topology::Vertex>,
    points: HashMap<&'a str, &'a cadmpeg_ir::topology::Point>,
}

impl<'a> Records<'a> {
    pub(crate) fn new(geometry: &'a cadmpeg_ir::document::Topology) -> Self {
        Self {
            bodies: first_by_id(&geometry.bodies, |row| row.id.as_str()),
            edges: first_by_id(&geometry.edges, |row| row.id.as_str()),
            curves: first_by_id(&geometry.curves, |row| row.id.as_str()),
            vertices: first_by_id(&geometry.vertices, |row| row.id.as_str()),
            points: first_by_id(&geometry.points, |row| row.id.as_str()),
        }
    }

    /// Where `body` is placed, when it is stated.
    pub(crate) fn placement(&self, body: &str) -> Option<cadmpeg_ir::transform::Transform> {
        self.bodies.get(body).map(|row| {
            row.transform
                .unwrap_or_else(cadmpeg_ir::transform::Transform::identity)
        })
    }

    fn position(
        &self,
        vertex: &cadmpeg_ir::ids::VertexId,
    ) -> Option<cadmpeg_ir::units::FinitePoint3> {
        let vertex = self.vertices.get(vertex.as_str())?;
        self.points
            .get(vertex.point.as_str())
            .map(|point| point.position())
    }
}

fn first_by_id<'a, T>(rows: &'a [T], id: impl Fn(&'a T) -> &'a str) -> HashMap<&'a str, &'a T> {
    let mut found = HashMap::with_capacity(rows.len());
    for row in rows {
        found.entry(id(row)).or_insert(row);
    }
    found
}

/// [`sample`], over the records of a stored state.
pub(crate) fn sample_in(geometry: &Records<'_>, id: &str, body: &str) -> Option<Value> {
    // Evaluation is third-party code on file-controlled geometry, with the decoder's guard
    // and resource policy. Unsupported carriers leave a missing sample, never a guessed one.
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let transform = geometry.placement(body)?;
        if !rigid(transform) {
            return None;
        }
        let placed = |point: cadmpeg_ir::units::FinitePoint3| transform.apply_point(point.get());
        let edge = geometry.edges.get(id)?;
        let curve = geometry.curves.get(edge.curve()?.as_str())?;
        let kind = curve_kind(curve.geometry.solved()?)?;
        let curved = matches!(kind, "ellipse" | "nurbs");
        if edge.param_range().is_none() && kind == "line" {
            let start = placed(geometry.position(edge.start()?)?)?;
            let end = placed(geometry.position(edge.end()?)?)?;
            // A line's two vertices bound it even without a parameter interval.
            // Prove they lie on the stored carrier before deriving a midpoint.
            let carrier = serde_json::to_value(curve.geometry.solved()?).ok()?;
            let carrier = line_carrier(&carrier)?;
            let [x, y, z] = carrier.0;
            let carrier_origin = transform
                .apply_point(cadmpeg_ir::math::Point3::new(x, y, z))?
                .get();
            let [x, y, z] = carrier.1;
            let carrier_direction = transform
                .apply_vector(cadmpeg_ir::math::Vector3::new(x, y, z))?
                .get();
            let start = start.get();
            let end = end.get();
            return line_sample(
                id,
                [start.x, start.y, start.z],
                [end.x, end.y, end.z],
                [carrier_origin.x, carrier_origin.y, carrier_origin.z],
                [
                    carrier_direction.x,
                    carrier_direction.y,
                    carrier_direction.z,
                ],
            );
        }
        let [a, b] = edge.param_range()?.get();
        if matches!(kind, "circle" | "ellipse") && b - a > std::f64::consts::TAU {
            return None;
        }
        let mid = a * 0.5 + b * 0.5;
        let arena = DecodeArena::new();
        let policy = DecodePolicy::desktop();
        let (ctx, _) = DecodeContext::from_root_bytes(&[], &arena, &policy).ok()?;
        let interior = cadmpeg_ir::eval::decode::curve_point(&ctx, &curve.geometry, mid).ok()?;
        let tangent = cadmpeg_ir::eval::decode::curve_tangent(&ctx, &curve.geometry, mid).ok()?;
        let along = transform.apply_vector(tangent.get())?.get();
        let (x, y, z) = (along.x, along.y, along.z);
        let mut tangent = cadmpeg_ir::units::UnitVector3::normalized(along)?;
        let start = placed(geometry.position(edge.start()?)?)?;
        let end = placed(geometry.position(edge.end()?)?)?;
        if curved {
            if a >= b {
                return None;
            }
            let first =
                placed(cadmpeg_ir::eval::decode::curve_point(&ctx, &curve.geometry, a).ok()?)?;
            let last =
                placed(cadmpeg_ir::eval::decode::curve_point(&ctx, &curve.geometry, b).ok()?)?;
            let close = |a: cadmpeg_ir::units::FinitePoint3, b: cadmpeg_ir::units::FinitePoint3| {
                let (a, b) = (a.get(), b.get());
                (a.x - b.x).abs() <= END_MM
                    && (a.y - b.y).abs() <= END_MM
                    && (a.z - b.z).abs() <= END_MM
            };
            if !(close(first, start) && close(last, end)) {
                if !(close(first, end) && close(last, start)) {
                    return None;
                }
                tangent = cadmpeg_ir::units::UnitVector3::normalized(
                    cadmpeg_ir::math::Vector3::new(-x, -y, -z),
                )?;
            }
        }
        let mut sample = json!({"edge": id, "interior": placed(interior)?, "tangent": tangent,
            "curve_kind": kind, "faces": [], "supports": [], "start": start, "end": end});
        // Keep the exact carrier beside its samples: closed blends must prove
        // circularity from the source curve, not from three coincident samples.
        if let Some(carrier) =
            cadmpeg_ir::geometry::placement::placed_curve(transform, curve.geometry.solved()?)
                .and_then(|curve| serde_json::to_value(curve).ok())
        {
            if let Some(fields) = sample.as_object_mut() {
                fields.insert("carrier".into(), json!({"curve": carrier, "range": [a, b]}));
            }
        }
        ctx.finish_session().ok()?;
        Some(sample)
    }))
    .ok()
    .flatten()
}

/// Whether two faces are proven tangent at `point`. Only planes and cylinders are judged;
/// any other surface proves nothing.
pub(crate) fn tangent_faces(
    transform: cadmpeg_ir::transform::Transform,
    first: &Value,
    second: &Value,
    point: &Value,
) -> bool {
    let xyz = |value: &Value| -> Option<[f64; 3]> {
        Some([
            value.get("x")?.as_f64()?,
            value.get("y")?.as_f64()?,
            value.get("z")?.as_f64()?,
        ])
    };
    let dot = |a: [f64; 3], b: [f64; 3]| a.iter().zip(b).map(|(a, b)| a * b).sum::<f64>();
    let turned = |v: [f64; 3]| -> Option<[f64; 3]> {
        let [x, y, z] = v;
        let v = transform
            .apply_vector(cadmpeg_ir::math::Vector3::new(x, y, z))?
            .get();
        let v = [v.x, v.y, v.z];
        let length = dot(v, v).sqrt();
        (length > 1e-12).then(|| v.map(|c| c / length))
    };
    let normal = |surface: &Value, at: [f64; 3]| -> Option<[f64; 3]> {
        match surface.get("kind")?.as_str()? {
            "plane" => turned(xyz(surface.get("normal")?)?),
            "cylinder" => {
                let [x, y, z] = xyz(surface.get("origin")?)?;
                let origin = transform
                    .apply_point(cadmpeg_ir::math::Point3::new(x, y, z))?
                    .get();
                let axis = turned(xyz(surface.get("axis")?)?)?;
                let [px, py, pz] = at;
                let offset = [px - origin.x, py - origin.y, pz - origin.z];
                let along = dot(offset, axis);
                let radial: [f64; 3] = std::array::from_fn(|i| {
                    offset.get(i).copied().unwrap_or(0.0)
                        - along * axis.get(i).copied().unwrap_or(0.0)
                });
                let length = dot(radial, radial).sqrt();
                // The point must lie on the cylinder, or the normal says nothing about the edge.
                ((length - surface.get("radius")?.as_f64()?).abs() <= END_MM && length > 1e-12)
                    .then(|| radial.map(|c| c / length))
            }
            _ => None,
        }
    };
    let Some(at) = xyz(point) else {
        return false;
    };
    let (Some([ax, ay, az]), Some([bx, by, bz])) = (normal(first, at), normal(second, at)) else {
        return false;
    };
    let cross = [ay * bz - az * by, az * bx - ax * bz, ax * by - ay * bx];
    dot(cross, cross).sqrt() <= 1e-6
}

/// Most points kept of one outline edge.
const OUTLINE_POINTS: usize = 16_384;
/// How far (mm) a stored edge may bulge from the straight lines between its outline points.
const OUTLINE_FLAT: f64 = 1e-4;

/// Points along a stored edge, ends included, so close together that the straight lines between
/// them follow it. `None` where the edge has no readable curve or needs too many points.
pub(crate) fn outline_in(
    geometry: &cadmpeg_ir::document::Topology,
    id: &str,
    body: &str,
) -> Option<Vec<[f64; 3]>> {
    // The same guard as [`sample_in`]: evaluation is third-party code on file-controlled geometry.
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let transform = geometry
            .bodies
            .iter()
            .find(|row| row.id.as_str() == body)?
            .transform
            .unwrap_or_else(cadmpeg_ir::transform::Transform::identity);
        if !rigid(transform) {
            return None;
        }
        let placed = |point: cadmpeg_ir::units::FinitePoint3| {
            let point = transform.apply_point(point.get())?.get();
            Some([point.x, point.y, point.z])
        };
        let edge = geometry.edges.iter().find(|edge| edge.id.as_str() == id)?;
        let curve = geometry
            .curves
            .iter()
            .find(|curve| Some(&curve.id) == edge.curve())?;
        let kind = curve_kind(curve.geometry.solved()?)?;
        if kind == "line" {
            let position = |id: &cadmpeg_ir::ids::VertexId| {
                let vertex = geometry.vertices.iter().find(|v| v.id == *id)?;
                geometry
                    .points
                    .iter()
                    .find(|p| p.id == vertex.point)
                    .map(|p| p.position())
            };
            return Some(vec![
                placed(position(edge.start()?)?)?,
                placed(position(edge.end()?)?)?,
            ]);
        }
        let [a, b] = edge.param_range()?.get();
        if a >= b || (matches!(kind, "circle" | "ellipse") && b - a > std::f64::consts::TAU) {
            return None;
        }
        let arena = DecodeArena::new();
        let policy = DecodePolicy::desktop();
        let (ctx, _) = DecodeContext::from_root_bytes(&[], &arena, &policy).ok()?;
        let at = |parameter: f64| {
            placed(cadmpeg_ir::eval::decode::curve_point(&ctx, &curve.geometry, parameter).ok()?)
        };
        let cut = |piece: u32| {
            if piece == 64 {
                b
            } else {
                a + (b - a) * f64::from(piece) / 64.0
            }
        };
        let mut points = vec![at(a)?];
        // The next stretch along the edge is always the last entry.
        let mut open: Vec<(f64, f64, u8)> = (0..64_u32)
            .rev()
            .map(|piece| (cut(piece), cut(piece + 1), 0))
            .collect();
        while let Some((from, to, depth)) = open.pop() {
            let (start, end) = (*points.last()?, at(to)?);
            let mut flat = true;
            for part in [0.25, 0.5, 0.75] {
                let between = at(from + (to - from) * part)?;
                flat &= off_segment(between, start, end) <= OUTLINE_FLAT;
            }
            if flat {
                points.push(end);
                if points.len() > OUTLINE_POINTS {
                    return None;
                }
            } else if depth == 24 {
                return None;
            } else {
                let middle = from + (to - from) * 0.5;
                open.push((middle, to, depth + 1));
                open.push((from, middle, depth + 1));
            }
        }
        ctx.finish_session().ok()?;
        Some(points)
    }))
    .ok()
    .flatten()
}

/// The distance from `p` to the straight line between `a` and `b`, its ends included.
pub(crate) fn off_segment([x, y, z]: [f64; 3], a: [f64; 3], b: [f64; 3]) -> f64 {
    let ([ax, ay, az], [bx, by, bz]) = (a, b);
    let (dx, dy, dz) = (bx - ax, by - ay, bz - az);
    let length = dx * dx + dy * dy + dz * dz;
    let along = if length > 0.0 {
        (((x - ax) * dx + (y - ay) * dy + (z - az) * dz) / length).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (x - ax - along * dx)
        .hypot(y - ay - along * dy)
        .hypot(z - az - along * dz)
}

fn curve_kind(mut geometry: &SolvedCurveGeometry) -> Option<&'static str> {
    for _ in 0..64 {
        match geometry {
            SolvedCurveGeometry::Line(_) => return Some("line"),
            SolvedCurveGeometry::Circle(_) => return Some("circle"),
            SolvedCurveGeometry::Ellipse(_) => return Some("ellipse"),
            SolvedCurveGeometry::Nurbs(_) => return Some("nurbs"),
            SolvedCurveGeometry::Transformed(placed) if rigid(*placed.transform()) => {
                geometry = placed.basis();
            }
            _ => return None,
        }
    }
    None
}

/// Reflections preserve lines and circles too; neither scale nor shear does in general.
fn rigid(transform: cadmpeg_ir::transform::Transform) -> bool {
    if transform.is_proper_rigid() {
        return true;
    }
    let mut rows = transform.affine_rows();
    for row in &mut rows {
        if let Some(x) = row.first_mut() {
            *x = -*x;
        }
    }
    cadmpeg_ir::transform::Transform::affine(rows).is_some_and(|t| t.is_proper_rigid())
}

/// Only a directly stated analytic line may replace an absent parameter range.
fn line_carrier(value: &Value) -> Option<([f64; 3], [f64; 3])> {
    if value.get("kind")?.as_str()? != "line" {
        return None;
    }
    let xyz = |key| {
        let v = value.get(key)?;
        Some([
            v.get("x")?.as_f64()?,
            v.get("y")?.as_f64()?,
            v.get("z")?.as_f64()?,
        ])
    };
    Some((xyz("origin")?, xyz("direction")?))
}

fn line_sample(
    id: &str,
    start: [f64; 3],
    end: [f64; 3],
    origin: [f64; 3],
    direction: [f64; 3],
) -> Option<Value> {
    if start
        .iter()
        .chain(&end)
        .chain(&origin)
        .chain(&direction)
        .any(|v| !v.is_finite())
    {
        return None;
    }
    let length = |v: [f64; 3]| v.iter().map(|x| x * x).sum::<f64>().sqrt();
    let delta = std::array::from_fn(|i| {
        end.get(i).copied().unwrap_or(0.0) - start.get(i).copied().unwrap_or(0.0)
    });
    let chord = length(delta);
    let scale = length(direction);
    if !chord.is_finite() || chord <= 1e-9 || !scale.is_finite() || scale <= 1e-12 {
        return None;
    }
    let unit = direction.map(|x| x / scale);
    for point in [start, end] {
        let offset: [f64; 3] = std::array::from_fn(|i| {
            point.get(i).copied().unwrap_or(0.0) - origin.get(i).copied().unwrap_or(0.0)
        });
        let parameter = offset.iter().zip(unit).map(|(a, b)| a * b).sum::<f64>();
        let residual: [f64; 3] = std::array::from_fn(|i| {
            offset.get(i).copied().unwrap_or(0.0) - parameter * unit.get(i).copied().unwrap_or(0.0)
        });
        if !parameter.is_finite() || length(residual) > 1e-7 {
            return None;
        }
    }
    let midpoint: [f64; 3] = std::array::from_fn(|i| {
        start.get(i).copied().unwrap_or(0.0) * 0.5 + end.get(i).copied().unwrap_or(0.0) * 0.5
    });
    let xyz = |p: [f64; 3]| json!({"x":p.first(),"y":p.get(1),"z":p.get(2)});
    Some(
        json!({"edge":id,"start":xyz(start),"end":xyz(end),"interior":xyz(midpoint),
        "tangent":xyz(delta.map(|v|v/chord)),"curve_kind":"line","faces":[],"supports":[]}),
    )
}

const LIMIT: usize = 10_000;

pub(crate) fn reachable<'a>(
    body: &'a Value,
    rows: &BTreeMap<&'a str, &'a Value>,
    children: &BTreeMap<&'a str, Vec<&'a Value>>,
    remaining: &mut usize,
) -> Option<BTreeSet<&'a str>> {
    let mut reached = BTreeSet::new();
    let mut visited = BTreeSet::new();
    let mut queue = vec![(body, 0)];
    while let Some((row, level)) = queue.pop() {
        *remaining = remaining.checked_sub(1)?;
        if level == 5 {
            reached.insert(row.get("edge")?.as_str()?);
            continue;
        }
        let mut ids = Vec::new();
        if level == 0 || level == 2 {
            let id = row.get("id")?.as_str()?;
            for candidate in children.get(id).into_iter().flatten() {
                *remaining = remaining.checked_sub(1)?;
                ids.push(candidate.get("id")?.as_str()?);
            }
            if level == 2 {
                for member in row.get("members")?.as_array()? {
                    if member.get("kind").and_then(Value::as_str) == Some("wire_edge") {
                        reached.insert(member.get("id")?.as_str()?);
                    }
                }
            }
        } else {
            let path = match level {
                1 => "/shells",
                3 => "/loops/loops",
                4 => "/boundary/coedges",
                _ => return None,
            };
            for member in row.pointer(path)?.as_array()? {
                ids.push(member.as_str()?);
            }
        }
        if ids.len() > LIMIT || reached.len() > LIMIT {
            return None;
        }
        for id in ids {
            *remaining = remaining.checked_sub(1)?;
            if visited.insert(id) {
                if visited.len() > LIMIT {
                    return None;
                }
                queue.push((*rows.get(id)?, level + 1));
            }
        }
    }
    Some(reached)
}

/// Each projected feature row's timeline ordinal and dependencies: all that binding a stored
/// edge pick reads of the history rows.
#[derive(Default)]
pub struct FeatureOrder {
    rows: BTreeMap<String, (Option<u64>, BTreeSet<String>)>,
}

impl FeatureOrder {
    /// From feature rows the caller has already projected. The first row of an id counts.
    #[must_use]
    pub fn from_rows(rows: &[Value]) -> Self {
        let mut order = Self::default();
        for row in rows {
            let Some(id) = row.get("id").and_then(Value::as_str) else {
                continue;
            };
            order.rows.entry(id.to_owned()).or_insert_with(|| {
                (
                    row.get("ordinal").and_then(Value::as_u64),
                    row.get("dependencies")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect(),
                )
            });
        }
        order
    }

    /// From a projection of `ir`, for a caller that holds no rows. It projects the whole
    /// history, so it is built once for a model and kept.
    #[must_use]
    pub fn projected(ir: &cadmpeg_ir::CadIr) -> Self {
        crate::design_history::project(ir, &mut crate::Report::default())
            .and_then(|(rows, _)| {
                rows.get("features")
                    .and_then(Value::as_array)
                    .map(|rows| Self::from_rows(rows))
            })
            .unwrap_or_default()
    }

    /// Whether `consumer` comes after `producer` and depends on it.
    fn follows(&self, consumer: &str, producer: &str) -> bool {
        let (Some((Some(at), dependencies)), Some((Some(made), _))) =
            (self.rows.get(consumer), self.rows.get(producer))
        else {
            return false;
        };
        made < at && dependencies.contains(producer)
    }
}

/// The stored state that the last blend read its picked edges from, so that blends which follow
/// one another on one state resolve it once. One cache serves one design: its key is the id of the
/// state's evaluation.
#[derive(Default)]
pub struct BlendStates {
    /// `None` for a state that no pick can be bound in.
    last: Option<(String, Option<PickedState>)>,
    #[cfg(test)]
    resolutions: usize,
}

impl BlendStates {
    /// The state of `evaluation`, resolved unless the call before read the same one.
    fn read(&mut self, ir: &cadmpeg_ir::CadIr, evaluation: &str) -> Option<&PickedState> {
        if !matches!(&self.last, Some((held, _)) if held == evaluation) {
            // Two states are not held at once.
            self.last = None;
            #[cfg(test)]
            {
                self.resolutions += 1;
            }
            self.last = Some((evaluation.to_owned(), PickedState::resolve(ir, evaluation)));
        }
        self.last.as_ref()?.1.as_ref()
    }
}

/// A resolved state that picks can be bound in.
struct PickedState {
    state: cadmpeg_ir::design::edit::state_view::ResolvedState,
    /// Each body, with the ids of the edges and other records it reaches.
    bodies: Vec<(String, BTreeSet<String>)>,
}

impl PickedState {
    fn resolve(ir: &cadmpeg_ir::CadIr, evaluation: &str) -> Option<Self> {
        let evaluation = ir
            .design
            .evaluations
            .iter()
            .find(|row| row.id.as_str() == evaluation)?;
        let state = ir
            .evaluation_resolver()
            .resolve(
                &evaluation.id,
                &cadmpeg_core::decode::ResourceLimits::desktop(),
            )
            .ok()?;
        // Records placed apart from their own coordinates are not where the pick states them.
        if !state.poses().is_empty() || !state.instance_bodies().is_empty() {
            return None;
        }
        let bodies = body_reach(state.records())?;
        Some(Self { state, bodies })
    }
}

/// What each body of `geometry` reaches. `None` when the records are past the limits, repeat an
/// id, or do not state the whole of a body.
fn body_reach(
    geometry: &cadmpeg_ir::document::Topology,
) -> Option<Vec<(String, BTreeSet<String>)>> {
    let records = serde_json::to_value(geometry).ok()?;
    let count = records
        .as_object()?
        .values()
        .try_fold(0usize, |n, rows| n.checked_add(rows.as_array()?.len()))?;
    if count > LIMIT {
        return None;
    }
    let rows: BTreeMap<&str, &Value> = records
        .as_object()?
        .values()
        .filter_map(Value::as_array)
        .flatten()
        .filter_map(|row| Some((row.get("id")?.as_str()?, row)))
        .collect();
    if rows.len() != count {
        return None;
    }
    let mut children: BTreeMap<&str, Vec<&Value>> = BTreeMap::new();
    for (arena, key) in [("regions", "body"), ("faces", "shell")] {
        for row in records.get(arena)?.as_array()? {
            children
                .entry(row.get(key)?.as_str()?)
                .or_default()
                .push(row);
        }
    }
    let mut work = 100_000;
    let mut bodies = Vec::new();
    for body in records.get("bodies")?.as_array()? {
        let reached = reachable(body, &rows, &children, &mut work)?;
        bodies.push((
            body.get("id")?.as_str()?.to_owned(),
            reached.into_iter().map(str::to_owned).collect(),
        ));
    }
    Some(bodies)
}

/// Retain a resolved design pick from the state stored after the feature it names. A state based
/// on an earlier one is read with what it inherits and removes.
/// The caller must still prove the sampled edge on the rebuilt body.
///
/// `order` is asked for only when the feature holds a resolved pick. `states` is one cache for all
/// the blends of `ir`.
pub fn resolved_blend_input<'o>(
    ir: &cadmpeg_ir::CadIr,
    feature: &str,
    order: impl FnOnce() -> &'o FeatureOrder,
    states: &mut BlendStates,
) -> Result<Option<Value>, String> {
    let unreadable = |_: serde_json::Error| "its stored design could not be read".to_owned();
    // Most blends hold no resolved pick, so look at this feature alone first.
    let own = ir
        .design
        .features
        .iter()
        .filter(|row| row.id.as_str() == feature)
        .map(serde_json::to_value)
        .collect::<Result<Vec<_>, _>>()
        .map_err(unreadable)?;
    let resolved = picks(&own).any(|pick| {
        pick.get("resolved")
            .and_then(Value::as_array)
            .is_some_and(|edges| !edges.is_empty())
    });
    if !resolved {
        return Ok(None);
    }
    blend_design(ir, feature, &own)
        .map_err(unreadable)?
        .and_then(|design| resolved_blend_state(ir, &design, order(), feature, states))
        .map(Some)
        .ok_or_else(|| {
            "its native edge pick carries a resolved edge, but Dutchman could not bind it to a unique stored dependency edge; this selection is not supported yet".to_owned()
        })
}

/// The edge picks of the sets of each of `features`.
fn picks(features: &[Value]) -> impl Iterator<Item = &Value> {
    features
        .iter()
        .filter_map(|row| {
            row.pointer("/definition/operation/value/sets")
                .and_then(Value::as_array)
        })
        .flatten()
        .filter_map(|set| set.pointer("/edges/picks/value").and_then(Value::as_array))
        .flatten()
}

/// The part of the design that binding the picks of `id` reads, as JSON: the feature, the
/// features its picks are within, the one scope, and the states stored after the one producer.
/// The whole design holds every stored state, and its JSON is many times its size.
/// `None` when the design is past the limits or states other than one scope.
fn blend_design(
    ir: &cadmpeg_ir::CadIr,
    id: &str,
    own: &[Value],
) -> Result<Option<Value>, serde_json::Error> {
    use cadmpeg_ir::design::refs::{Evaluated, Member, Position};
    let design = &ir.design;
    let [scope] = design.scopes.as_slice() else {
        return Ok(None);
    };
    if design.features.len() > LIMIT || design.evaluations.len() > LIMIT {
        return Ok(None);
    }
    let producers: BTreeSet<&str> = picks(own)
        .filter_map(|pick| pick.pointer("/target/value/within/value")?.as_str())
        .collect();
    // Every row of a repeated id is kept, so that it is still seen to be repeated.
    let features = design
        .features
        .iter()
        .filter(|row| row.id.as_str() == id || producers.contains(row.id.as_str()))
        .map(serde_json::to_value)
        .collect::<Result<Vec<_>, _>>()?;
    // Picks within several features are refused. A second state of the producer refuses too,
    // so two are enough to see that.
    let mut evaluations = Vec::new();
    if let (Some(producer), 1) = (producers.first(), producers.len()) {
        for evaluation in design
            .evaluations
            .iter()
            .filter(|evaluation| {
                matches!(&evaluation.of, Evaluated::State(Position::After(Member::Feature(after)))
                    if after.as_str() == *producer)
            })
            .take(2)
        {
            // The resolver reads the records, which are many times the size of the rest.
            let mut row = json!({
                "id": evaluation.id.as_str(),
                "scope": serde_json::to_value(&evaluation.scope)?,
                "status": serde_json::to_value(evaluation.status)?,
                "of": serde_json::to_value(&evaluation.of)?,
            });
            if let (Some(configuration), Some(fields)) =
                (&evaluation.configuration, row.as_object_mut())
            {
                fields.insert(
                    "configuration".to_owned(),
                    serde_json::to_value(configuration)?,
                );
            }
            evaluations.push(row);
        }
    }
    Ok(Some(json!({
        "scopes": [serde_json::to_value(scope)?],
        "features": features,
        "evaluations": evaluations,
    })))
}

fn resolved_blend_state(
    ir: &cadmpeg_ir::CadIr,
    design: &Value,
    order: &FeatureOrder,
    id: &str,
    states: &mut BlendStates,
) -> Option<Value> {
    let features = design
        .get("features")?
        .as_array()
        .filter(|rows| rows.len() <= LIMIT)?;
    let unique = |id: &str| {
        let mut found = features
            .iter()
            .filter(|row| row.get("id").and_then(Value::as_str) == Some(id));
        let row = found.next()?;
        found.next().is_none().then_some(row)
    };
    let feature = unique(id)?;
    let operation = feature.pointer("/definition/operation")?;
    if !matches!(operation.get("kind")?.as_str()?, "fillet" | "chamfer") {
        return None;
    }
    let sets = operation.pointer("/value/sets")?.as_array()?;
    let [set] = sets.as_slice() else { return None };
    let selection = set.get("edges")?;
    if selection.pointer("/at/kind")?.as_str()? != "input"
        || selection.pointer("/picks/kind")?.as_str()? != "named"
    {
        return None;
    }
    let picks = selection
        .pointer("/picks/value")?
        .as_array()
        .filter(|p| !p.is_empty() && p.len() <= 256)?;
    let mut producer = None;
    let mut edges = Vec::new();
    for pick in picks {
        if pick
            .as_object()?
            .keys()
            .any(|key| !matches!(key.as_str(), "target" | "native" | "resolved"))
            || pick.pointer("/target/value")?.as_object()?.len() != 1
        {
            return None;
        }
        if pick.pointer("/target/kind")?.as_str()? != "native"
            || pick.pointer("/target/value/within/kind")?.as_str()? != "feature"
        {
            return None;
        }
        let owner = pick.pointer("/target/value/within/value")?.as_str()?;
        unique(owner)?;
        if producer.is_some_and(|previous| previous != owner) || owner == id {
            return None;
        }
        producer = Some(owner);
        let resolved = pick.get("resolved")?.as_array()?;
        let [edge] = resolved.as_slice() else {
            return None;
        };
        if edge.get("kind")?.as_str()? != "edge" {
            return None;
        }
        let edge = edge.get("value")?.as_str()?;
        if edges.contains(&edge) {
            return None;
        }
        edges.push(edge);
    }
    let producer = producer?;
    // Dependencies and timeline order are independently retained in the projected rows.
    if !order.follows(id, producer) {
        return None;
    }
    let evaluations = design
        .get("evaluations")?
        .as_array()
        .filter(|rows| rows.len() <= LIMIT)?;
    let mut evaluations = evaluations.iter().filter(|row| {
        row.pointer("/of/kind").and_then(Value::as_str) == Some("state")
            && row.pointer("/of/value/kind").and_then(Value::as_str) == Some("after")
            && row.pointer("/of/value/value/kind").and_then(Value::as_str) == Some("feature")
            && row.pointer("/of/value/value/value").and_then(Value::as_str) == Some(producer)
    });
    let evaluation = evaluations.next()?;
    let scopes = design.get("scopes")?.as_array()?;
    let [scope] = scopes.as_slice() else {
        return None;
    };
    if scope.get("definition")? != evaluation.get("scope")? {
        return None;
    }
    if evaluations.next().is_some()
        || evaluation.get("status")?.as_str()? != "current"
        || evaluation.get("configuration").is_some()
    {
        return None;
    }
    let picked = states.read(ir, evaluation.get("id")?.as_str()?)?;
    let owners: Vec<&str> = picked
        .bodies
        .iter()
        .filter(|(_, reached)| edges.iter().all(|edge| reached.contains(*edge)))
        .map(|(body, _)| body.as_str())
        .collect();
    let [body] = owners.as_slice() else {
        return None;
    };
    let lookup = Records::new(picked.state.records());
    let samples: Option<Vec<_>> = edges
        .iter()
        .map(|edge| sample_in(&lookup, edge, body))
        .collect();
    Some(json!({"input_of": id, "edges": edges, "edge_geometry": samples?, "bodies": []}))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use super::*;
    #[test]
    fn only_planes_and_cylinders_that_run_on_are_tangent() {
        let identity = cadmpeg_ir::transform::Transform::identity();
        let xyz = |x: f64, y: f64, z: f64| json!({"x": x, "y": y, "z": z});
        let plane = |normal: Value| json!({"kind": "plane", "normal": normal});
        let cylinder = json!({"kind": "cylinder", "origin": xyz(0., 0., 0.),
            "axis": xyz(0., 0., 1.), "radius": 2.});
        let at = xyz(0., 2., 5.);
        let side = plane(xyz(0., -1., 0.));
        let cap = plane(xyz(0., 0., 1.));
        assert!(tangent_faces(identity, &side, &cylinder, &at));
        assert!(!tangent_faces(identity, &cap, &cylinder, &at));
        assert!(!tangent_faces(identity, &side, &cylinder, &xyz(0., 3., 5.)));
        assert!(!tangent_faces(
            identity,
            &side,
            &json!({"kind": "cone"}),
            &at
        ));
    }

    #[test]
    fn unranged_lines_require_two_distinct_endpoints_on_the_carrier() {
        let carrier = json!({"kind":"line","origin":{"x":1.,"y":2.,"z":3.},"direction":{"x":0.,"y":0.,"z":1.}});
        let (origin, direction) = line_carrier(&carrier).unwrap();
        let start = [1., 2., 4.];
        let end = [1., 2., 8.];
        let sample = line_sample("edge", start, end, origin, direction).unwrap();
        assert_eq!(sample["interior"], json!({"x":1.,"y":2.,"z":6.}));
        assert_eq!(sample["tangent"], json!({"x":0.,"y":0.,"z":1.}));
        assert!(line_sample("edge", start, start, origin, direction).is_none());
        assert!(line_sample("edge", start, [2., 2., 8.], origin, direction).is_none());
        assert!(line_sample("edge", start, end, origin, [0.; 3]).is_none());
        assert!(line_carrier(&json!({"kind":"circle"})).is_none());
    }
}

#[cfg(test)]
mod curved_tests {
    use super::*;
    use crate::{Format, Report};
    use std::path::Path;

    fn point(x: f64, y: f64) -> Value {
        json!({"x": x, "y": y, "z": 0.0})
    }

    fn ellipse() -> Value {
        json!({"kind":"ellipse","center":point(0.,0.),
            "axis":{"x":0.,"y":0.,"z":1.},"major_direction":point(1.,0.),
            "major_radius":4.,"minor_radius":2.})
    }

    fn spline(rational: bool, closed: bool) -> Value {
        let points = if closed {
            vec![point(0., 0.), point(2., 4.), point(-2., 4.), point(0., 0.)]
        } else {
            vec![point(0., 0.), point(2., 4.), point(4., 0.)]
        };
        let poles = if rational {
            json!({"kind":"rational","points":points.iter().enumerate().map(|(i,p)|
                json!({"point":p,"weight":if i == 1 { 2. } else { 1. }})).collect::<Vec<_>>()})
        } else {
            json!({"kind":"polynomial","points":points})
        };
        json!({"kind":"nurbs","degree":if closed { 3 } else { 2 },"knots":if closed { vec![0.,0.,0.,0.,1.,1.,1.,1.] } else { vec![0.,0.,0.,1.,1.,1.] },
            "poles":poles,"periodic":false})
    }

    fn model(curve: Value, range: Value, ends: [Value; 2]) -> cadmpeg_ir::CadIr {
        let mut ir = cadmpeg_ir::examples::unit_cube().unwrap();
        let mut rows = serde_json::to_value(&ir.geometry).unwrap();
        let edge = rows["edges"][0].clone();
        let curve_id = edge["carrier"]["curve"].clone();
        for row in rows["curves"].as_array_mut().unwrap() {
            if row["id"] == curve_id {
                row["geometry"] = json!({"kind":"solved","value":curve});
            }
        }
        rows["edges"][0]["carrier"]["param_range"] = range;
        for (key, position) in ["start", "end"].into_iter().zip(ends) {
            let vertex = rows["vertices"]
                .as_array()
                .unwrap()
                .iter()
                .find(|v| v["id"] == edge["ends"][key])
                .unwrap();
            let id = vertex["point"].clone();
            for row in rows["points"].as_array_mut().unwrap() {
                if row["id"] == id {
                    row["position"] = position.clone();
                }
            }
        }
        ir.geometry = serde_json::from_value(rows).unwrap();
        ir.geometry.bodies[0].transform = Some(cadmpeg_ir::transform::Transform::identity());
        ir
    }

    fn sampled(ir: &cadmpeg_ir::CadIr) -> Option<Value> {
        sample(
            ir,
            ir.geometry.edges[0].id.as_str(),
            ir.geometry.bodies[0].id.as_str(),
        )
    }

    /// Which record of a repeated id a sample reads: the first, in every arena.
    #[test]
    fn the_first_record_of_a_repeated_id_is_sampled() {
        let ir = cadmpeg_ir::examples::unit_cube().unwrap();
        let expected = sampled(&ir).unwrap();
        let edge = ir.geometry.edges[0].clone();
        let vertex = |id: &cadmpeg_ir::ids::VertexId| {
            let mut rows = ir.geometry.vertices.iter();
            rows.find(|row| row.id == *id).unwrap().clone()
        };
        let point = |id: &cadmpeg_ir::ids::PointId| {
            let mut rows = ir.geometry.points.iter();
            rows.find(|row| row.id == *id).unwrap().clone()
        };
        let (start, end) = (vertex(edge.start().unwrap()), vertex(edge.end().unwrap()));
        // States another record under the id the sample looks up: at the end, at the start, or
        // in place of the record itself.
        macro_rules! repeat {
            ($arena:ident, $other:expr) => {{
                let other = $other;
                let (mut last, mut first, mut only) = (ir.clone(), ir.clone(), ir.clone());
                last.geometry.$arena.push(other.clone());
                first.geometry.$arena.insert(0, other.clone());
                let mut rows = only.geometry.$arena.iter_mut();
                let own = rows.find(|row| row.id == other.id).unwrap();
                *own = other;
                let name = stringify!($arena);
                let read = |ir: &cadmpeg_ir::CadIr| {
                    sample(ir, edge.id.as_str(), ir.geometry.bodies[0].id.as_str())
                };
                assert_eq!(read(&last).as_ref(), Some(&expected), "{name}");
                assert_eq!(read(&first), read(&only), "{name}");
                assert_ne!(read(&first).as_ref(), Some(&expected), "{name}");
            }};
        }
        let mut body = ir.geometry.bodies[0].clone();
        body.transform = cadmpeg_ir::transform::Transform::affine([
            [1.0, 0.0, 0.0, 5.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
        ]);
        repeat!(bodies, body);
        let mut other = ir.geometry.edges[1].clone();
        other.id = edge.id.clone();
        repeat!(edges, other);
        let id = edge.curve().unwrap();
        let mut curves = ir.geometry.curves.iter();
        let mut other = curves.find(|curve| curve.id != *id).unwrap().clone();
        other.id = id.clone();
        repeat!(curves, other);
        let mut other = end.clone();
        other.id = start.id.clone();
        repeat!(vertices, other);
        let mut other = point(&end.point);
        other.id = start.point.clone();
        repeat!(points, other);
        // A record that is not stated leaves no sample.
        let mut without = ir.clone();
        without.geometry.curves.clear();
        assert!(sampled(&without).is_none());
    }

    #[test]
    fn closed_circle_samples_retain_the_analytic_carrier() {
        let circle = json!({"kind":"circle","center":point(0.,0.),
            "axis":{"x":0.,"y":0.,"z":1.},"ref_direction":point(1.,0.),"radius":4.});
        let range = json!([0., std::f64::consts::TAU]);
        let ir = model(
            circle.clone(),
            range.clone(),
            [point(4., 0.), point(4., 0.)],
        );
        let sample = sampled(&ir).unwrap();
        assert_eq!(sample["carrier"]["curve"], circle);
        assert_eq!(sample["carrier"]["range"], range);
    }

    #[test]
    fn an_outline_follows_a_curved_edge_and_keeps_the_ends_of_a_straight_one() {
        let circle = json!({"kind":"circle","center":point(0.,0.),
            "axis":{"x":0.,"y":0.,"z":1.},"ref_direction":point(1.,0.),"radius":4.});
        let whole = json!([0., std::f64::consts::TAU]);
        let ir = model(circle, whole, [point(4., 0.), point(4., 0.)]);
        let body = ir.geometry.bodies[0].id.as_str();
        let outline = |edge: &str| outline_in(&ir.geometry, edge, body);
        let round = outline(ir.geometry.edges[0].id.as_str()).unwrap();
        for pair in round.windows(2) {
            let middle = [0, 1, 2].map(|k| (pair[0][k] + pair[1][k]) / 2.);
            assert!((pair[0][0].hypot(pair[0][1]) - 4.).abs() < 1e-8);
            assert!((middle[0].hypot(middle[1]) - 4.).abs() <= OUTLINE_FLAT);
        }
        assert!(off_segment(round[0], round[round.len() - 1], round[round.len() - 1]) < 1e-8);
        assert_eq!(outline(ir.geometry.edges[1].id.as_str()).unwrap().len(), 2);
        assert!(outline("no such edge").is_none());
    }

    #[test]
    fn curved_edges_forward_reversed_and_closed() {
        let mut cases = vec![(
            ellipse(),
            json!([0., std::f64::consts::PI]),
            [point(4., 0.), point(-4., 0.)],
            point(0., 2.),
        )];
        cases.push((
            ellipse(),
            json!([0., std::f64::consts::TAU]),
            [point(4., 0.), point(4., 0.)],
            point(-4., 0.),
        ));
        for rational in [false, true] {
            // Open polynomial and rational quadratics have different interior points.
            cases.push((
                spline(rational, false),
                json!([0., 1.]),
                [point(0., 0.), point(4., 0.)],
                point(2., if rational { 8. / 3. } else { 2. }),
            ));
        }
        for (curve, range, ends, interior) in cases {
            for reversed in [false, true] {
                let ends = if reversed {
                    [ends[1].clone(), ends[0].clone()]
                } else {
                    ends.clone()
                };
                let ir = model(curve.clone(), range.clone(), ends);
                let sample = sampled(&ir).unwrap();
                assert_eq!(sample["carrier"]["range"], range);
                let carrier = ir
                    .geometry
                    .curves
                    .iter()
                    .find(|curve| Some(&curve.id) == ir.geometry.edges[0].curve())
                    .unwrap();
                assert_eq!(
                    sample["carrier"]["curve"],
                    serde_json::to_value(carrier.geometry.solved().unwrap()).unwrap()
                );
                for axis in ["x", "y", "z"] {
                    assert!(
                        (sample["interior"][axis].as_f64().unwrap()
                            - interior[axis].as_f64().unwrap())
                        .abs()
                            < 1e-8
                    );
                }
                let tangent = &sample["tangent"];
                let norm: f64 = ["x", "y", "z"]
                    .iter()
                    .map(|a| tangent[a].as_f64().unwrap().powi(2))
                    .sum();
                assert!((norm - 1.).abs() < 1e-8);
            }
        }
    }

    #[test]
    fn curved_edges_use_body_placement_and_refuse_scale() {
        for curve in [ellipse(), spline(false, false), spline(true, false)] {
            let is_ellipse = curve["kind"] == "ellipse";
            let mut ir = model(
                curve,
                if is_ellipse {
                    json!([0., std::f64::consts::PI])
                } else {
                    json!([0., 1.])
                },
                if is_ellipse {
                    [point(4., 0.), point(-4., 0.)]
                } else {
                    [point(0., 0.), point(4., 0.)]
                },
            );
            let original = sampled(&ir).unwrap();
            ir.geometry.bodies[0].transform = cadmpeg_ir::transform::Transform::affine([
                [0., -1., 0., 10.],
                [1., 0., 0., 20.],
                [0., 0., 1., 30.],
            ]);
            let placed = sampled(&ir).unwrap();
            assert!(
                (placed["interior"]["x"].as_f64().unwrap()
                    - (10. - original["interior"]["y"].as_f64().unwrap()))
                .abs()
                    < 1e-8
            );
            assert!(
                (placed["interior"]["y"].as_f64().unwrap()
                    - (20. + original["interior"]["x"].as_f64().unwrap()))
                .abs()
                    < 1e-8
            );
            ir.geometry.bodies[0].transform = cadmpeg_ir::transform::Transform::affine([
                [2., 0., 0., 0.],
                [0., 1., 0., 0.],
                [0., 0., 1., 0.],
            ]);
            assert!(sampled(&ir).is_none());
        }
    }

    #[test]
    fn curved_edges_refuse_unproven_facts() {
        for curve in [ellipse(), spline(false, false), spline(true, false)] {
            let ellipse = curve["kind"] == "ellipse";
            let range = if ellipse {
                json!([0., std::f64::consts::PI])
            } else {
                json!([0., 1.])
            };
            let ends = if ellipse {
                [point(4., 0.), point(-4., 0.)]
            } else {
                [point(0., 0.), point(4., 0.)]
            };
            let ir = model(curve, range, ends);
            assert!(sampled(&ir).is_some());
            // A body that states no placement is not moved.
            let mut unplaced = ir.clone();
            unplaced.geometry.bodies[0].transform = None;
            assert_eq!(sampled(&unplaced), sampled(&ir));
            let mut missing = ir.clone();
            missing.geometry.edges[0].set_param_range(None);
            assert!(sampled(&missing).is_none());
            missing = ir.clone();
            missing.geometry.edges[0].ends = None;
            assert!(sampled(&missing).is_none());
            let wrong = model(
                if ellipse {
                    self::ellipse()
                } else {
                    spline(false, false)
                },
                if ellipse {
                    json!([0., 1.])
                } else {
                    json!([0., 0.5])
                },
                [point(4., 0.), point(-4., 0.)],
            );
            assert!(sampled(&wrong).is_none());
        }
        for rational in [false, true] {
            let ir = model(
                spline(rational, true),
                json!([0., 1.]),
                [point(0., 0.), point(0., 0.)],
            );
            assert!(sampled(&ir).is_some());
        }
        for weight in [Value::Null, json!(0.)] {
            let mut curve = spline(true, false);
            curve["poles"]["points"][0]["weight"] = weight;
            assert!(serde_json::from_value::<SolvedCurveGeometry>(curve).is_err());
        }
        let mut curve = ellipse();
        curve["major_radius"] = Value::Null;
        assert!(serde_json::from_value::<SolvedCurveGeometry>(curve).is_err());
        for (field, value) in [
            ("knots", json!([0., 1.])),
            ("knots", json!([0., 0., 1., 0., 1., 1.])),
            (
                "poles",
                json!({"kind":"rational","points":[{"point":point(0.,0.)}]}),
            ),
        ] {
            let mut curve = spline(true, false);
            curve[field] = value;
            assert!(serde_json::from_value::<SolvedCurveGeometry>(curve).is_err());
        }
    }
    pub(super) fn cube() -> cadmpeg_ir::CadIr {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/synthetic_cube.ipt");
        crate::read(Format::InventorPart, &path, &mut Report::default())
            .unwrap()
            .ir
            .into_inner()
    }

    pub(super) fn selection(ir: &cadmpeg_ir::CadIr) -> Value {
        let mut wire = crate::ir_wire::to_value(ir).unwrap();
        let body = wire["geometry"]["bodies"][0]["id"].clone();
        let edge = wire["geometry"]["edges"][0]["id"].clone();
        wire["geometry"].get_mut("bodies").unwrap()[0]["visible"] = json!(false);
        wire["model"].as_object_mut().unwrap().insert(
            "features".to_owned(),
            json!([
                {"id": "test:model:feature#base", "ordinal": 0, "outputs": [body]},
                {"id": "test:model:feature#blend", "ordinal": 1, "dependencies": ["test:model:feature#base"], "definition": {"kind": "operation", "value": {"kind": "fillet", "value": {"groups": [{"edges": {
                        "kind": "resolved", "value": {"edges": [edge], "native": "base edges"}}}]}}}, "source_properties": {}, "source_content": [], "outputs": []}
            ]),
        );
        wire
    }

    fn sample_edge(ir: &cadmpeg_ir::CadIr, edge: &str) -> Option<Value> {
        sample(ir, edge, ir.geometry.bodies.first()?.id.as_str())
    }
    fn preserve(wire: &mut Value, ir: &cadmpeg_ir::CadIr) {
        let changes = legacy::plan(wire, ir);
        legacy::apply_json(wire, &changes);
    }
    mod legacy {
        use super::super::{reachable, sample, LIMIT};
        use serde_json::{json, Value};
        use std::collections::{BTreeMap, BTreeSet};
        /// One feature's stored input edges: its position in the feature list and the feature, the
        /// input state that holds them, the selection that now names them, and whether the feature
        /// is a sweep (its path) rather than a blend.
        pub(crate) struct Change {
            index: usize,
            #[allow(dead_code)]
            feature: String,
            state: Value,
            selection: Value,
            path: bool,
        }

        /// The features whose resolved blend edges or sweep path become stored input edges.
        pub(crate) fn plan(document: &Value, ir: &cadmpeg_ir::CadIr) -> Vec<Change> {
            let Some(wire) = document.get("model").and_then(Value::as_object) else {
                return Vec::new();
            };
            let Some(features) = wire.get("features").and_then(Value::as_array) else {
                return Vec::new();
            };
            if features.len() > LIMIT {
                return Vec::new();
            }
            let available = LIMIT.saturating_sub(
                wire.get("feature_input_topologies")
                    .and_then(Value::as_array)
                    .map_or(0, Vec::len),
            );
            let rows: BTreeMap<&str, &Value> = wire
                .values()
                .chain(
                    document
                        .get("geometry")
                        .and_then(Value::as_object)
                        .into_iter()
                        .flat_map(|home| home.values()),
                )
                .filter_map(Value::as_array)
                .flatten()
                .filter_map(|row| Some((row.get("id")?.as_str()?, row)))
                .collect();
            let mut children: BTreeMap<&str, Vec<&Value>> = BTreeMap::new();
            for (arena, key) in [("regions", "body"), ("faces", "shell")] {
                for row in document
                    .pointer(&format!("/geometry/{arena}"))
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                {
                    if let Some(parent) = row.get(key).and_then(Value::as_str) {
                        children.entry(parent).or_default().push(row);
                    }
                }
            }
            let mut changes = Vec::new();
            let mut remaining_edges = LIMIT;
            let mut remaining_work = 100_000usize;
            for (index, feature) in features.iter().enumerate() {
                if remaining_work == 0 || changes.len() == available {
                    break;
                }
                let Some(id) = feature.get("id").and_then(Value::as_str) else {
                    continue;
                };
                let Some(ordinal) = feature.get("ordinal").and_then(Value::as_u64) else {
                    continue;
                };
                let state_id = format!("{id}:stored-input-edges");
                if rows.contains_key(state_id.as_str()) {
                    continue;
                }
                let Some((edges, native, path)) = selection(feature) else {
                    continue;
                };
                if edges.is_empty() || edges.len() > 256 {
                    continue;
                }
                if edges
                    .iter()
                    .filter_map(Value::as_str)
                    .collect::<BTreeSet<_>>()
                    .len()
                    != edges.len()
                {
                    continue;
                }
                if edges.len() > remaining_edges {
                    continue;
                }
                let dependencies = feature.get("dependencies").and_then(Value::as_array);
                let Some(dependencies) = dependencies.filter(|d| d.len() <= LIMIT) else {
                    continue;
                };
                let mut owners = BTreeSet::new();
                let mut bounded = true;
                for dependency in dependencies {
                    let Some(remaining) = remaining_work.checked_sub(1) else {
                        bounded = false;
                        break;
                    };
                    remaining_work = remaining;
                    let Some(base) = dependency.as_str().and_then(|id| rows.get(id)).copied()
                    else {
                        continue;
                    };
                    if base
                        .get("ordinal")
                        .and_then(Value::as_u64)
                        .is_none_or(|base| base >= ordinal)
                    {
                        continue;
                    }
                    let Some(outputs) = base
                        .get("outputs")
                        .and_then(Value::as_array)
                        .filter(|o| o.len() <= LIMIT)
                    else {
                        bounded = false;
                        break;
                    };
                    for body in outputs {
                        let Some(remaining) = remaining_work.checked_sub(1) else {
                            bounded = false;
                            break;
                        };
                        remaining_work = remaining;
                        let Some(body) =
                            body.as_str()
                                .and_then(|id| rows.get(id))
                                .copied()
                                .filter(|body| {
                                    body.get("visible").and_then(Value::as_bool) == Some(false)
                                })
                        else {
                            continue;
                        };
                        if let Some(reached) =
                            reachable(body, &rows, &children, &mut remaining_work)
                        {
                            if edges
                                .iter()
                                .all(|edge| edge.as_str().is_some_and(|id| reached.contains(id)))
                            {
                                if let Some(id) = body.get("id").and_then(Value::as_str) {
                                    owners.insert(id);
                                }
                            }
                        } else {
                            bounded = false;
                        }
                    }
                }
                if !bounded || owners.len() != 1 {
                    continue;
                }
                let Some(body) = owners.first().copied() else {
                    continue;
                };
                remaining_edges = remaining_edges.saturating_sub(edges.len());
                let geometry: Vec<Value> = edges
                    .iter()
                    .filter_map(|edge| sample(ir, edge.as_str()?, body))
                    .collect();
                let bodies: Vec<&str> = if path { vec![body] } else { Vec::new() };
                let state = json!({"id": state_id, "input_of": id, "edges": edges, "edge_geometry": geometry, "bodies": bodies, "faces": [], "face_owners": [], "face_geometry": [], "body_writers": [], "vertices": []});
                let selection = json!({"kind": if path { "historical_edges" } else { "historical" }, "value": {
            "state": state_id, "edges": edges, "native": native}});
                changes.push(Change {
                    index,
                    feature: id.to_owned(),
                    state,
                    selection,
                    path,
                });
            }
            changes
        }

        #[cfg(test)]
        pub(crate) fn apply_json(document: &mut Value, changes: &[Change]) {
            let Some(wire) = document.get_mut("model").and_then(Value::as_object_mut) else {
                return;
            };
            for Change {
                index,
                state,
                selection,
                path,
                ..
            } in changes
            {
                let (index, state, selection, path) =
                    (*index, state.clone(), selection.clone(), *path);
                if let Some(feature) = wire
                    .get_mut("features")
                    .and_then(Value::as_array_mut)
                    .and_then(|f| f.get_mut(index))
                {
                    let wrapped = feature.pointer("/definition/kind").and_then(Value::as_str)
                        == Some("post_process");
                    let root = if wrapped {
                        "/definition/value/operation/value"
                    } else {
                        "/definition/value/value"
                    };
                    let path = format!("{root}/{}", if path { "path" } else { "groups/0/edges" });
                    if let Some(edges) = feature.pointer_mut(&path) {
                        *edges = selection;
                    }
                }
                if let Some(states) = wire
                    .entry("feature_input_topologies")
                    .or_insert_with(|| json!([]))
                    .as_array_mut()
                {
                    states.push(state);
                }
            }
        }

        /// A resolved blend selection or an ordered topological sweep path. These refer only
        /// to CADIR geometry; no source-native bytes or edge numbers are interpreted here.
        fn selection(feature: &Value) -> Option<(&[Value], &str, bool)> {
            let definition = operation(feature);
            match operation_kind(feature)? {
                "fillet" | "chamfer" => {
                    let groups = definition
                        .get("groups")?
                        .as_array()
                        .filter(|g| g.len() == 1)?;
                    let selection = groups.first()?.get("edges")?;
                    if selection.get("kind")?.as_str()? != "resolved" {
                        return None;
                    }
                    let native = selection
                        .pointer("/value/native")?
                        .as_str()
                        .filter(|native| !native.trim().is_empty())?;
                    Some((
                        selection.pointer("/value/edges")?.as_array()?,
                        native,
                        false,
                    ))
                }
                "sweep" => {
                    let path = definition.get("path")?;
                    if path.get("kind")?.as_str()? != "edges" {
                        return None;
                    }
                    // PathRef::Edges already names neutral edge identities in order. The
                    // consuming feature id records provenance for the temporary input state.
                    Some((
                        path.get("value")?.as_array()?,
                        feature.get("id")?.as_str()?,
                        true,
                    ))
                }
                _ => None,
            }
        }

        fn operation_enum(feature: &Value) -> &Value {
            match feature.pointer("/definition/kind").and_then(Value::as_str) {
                Some("operation") => feature.pointer("/definition/value").unwrap_or(&Value::Null),
                Some("post_process") => feature
                    .pointer("/definition/value/operation")
                    .unwrap_or(&Value::Null),
                _ => &Value::Null,
            }
        }
        fn operation_kind(feature: &Value) -> Option<&str> {
            operation_enum(feature).get("kind").and_then(Value::as_str)
        }
        fn operation(feature: &Value) -> &Value {
            operation_enum(feature).get("value").unwrap_or(&Value::Null)
        }
    }
    /// A sketch, then a fillet of an edge that the state stored after the sketch holds, and
    /// that edge's id.
    fn picked_blend() -> (cadmpeg_ir::CadIr, Value) {
        use crate::design_history::tests::{design_only, feature, sketch_id, square_sketch};
        let mut ir = design_only(
            vec![
                feature(1, "Base", json!({"kind":"sketch","value":sketch_id(1)})),
                feature(
                    2,
                    "Consumer",
                    json!({"kind":"fillet","value":{
                        "sets":[{"kind":"edges","edges":{
                            "at":{"kind":"input"},"picks":{"kind":"named","value":[{
                                "target":{"kind":"native","value":{"within":{"kind":"feature","value":"test:design:feature#1"}}},
                                "resolved":[{"kind":"edge","value":"test:geometry:edge#placeholder"}]
                            }]}
                        },"section":{"size":{"kind":"radius","value":{"kind":"literal","value":1.0}}},"hold":[null,null]}],
                        "controls":{"corners":[],"limits":[],"transitions":[]},
                        "native_options":{},"source_settings":{}
                    }}),
                ),
            ],
            vec![square_sketch(1, 1)],
            None,
        );
        let geometry = serde_json::to_value(&ir.geometry).unwrap();
        let edge = geometry["edges"][0]["id"].clone();
        edit_design(&mut ir, |design| {
            pick_edge(design, &edge);
            design["evaluations"] = json!([after_base(design, "dependency", &geometry)]);
        });
        (ir, edge)
    }

    /// The state stored after the sketch of [`picked_blend`], holding `records` alone.
    fn after_base(design: &Value, key: &str, records: &Value) -> Value {
        json!({
            "id":format!("test:design:evaluation#{key}"),
            "status":"current","scope":design["scopes"][0]["definition"],
            "of":{"kind":"state","value":{"kind":"after","value":{"kind":"feature","value":"test:design:feature#1"}}},
            "content":{"base":{"kind":"empty"},"delta":{
                "removed":[],"poses":[],"instance_bodies":[],"names":[],
                "members":{},"owners":{},"records":records
            }}
        })
    }

    fn pick_edge(design: &mut Value, edge: &Value) {
        design["features"][1]["definition"]["operation"]["value"]["sets"][0]["edges"]["picks"]
            ["value"][0]["resolved"][0]["value"] = edge.clone();
    }

    fn edit_design(ir: &mut cadmpeg_ir::CadIr, edit: impl FnOnce(&mut Value)) {
        let mut design = serde_json::to_value(&ir.design).unwrap();
        edit(&mut design);
        ir.design = serde_json::from_value(design).unwrap();
    }

    /// What the fillet of [`picked_blend`] binds, or `None` when its pick is refused.
    fn bound(ir: &cadmpeg_ir::CadIr) -> Option<Value> {
        let order = FeatureOrder::projected(ir);
        resolved_blend_input(
            ir,
            "test:design:feature#2",
            || &order,
            &mut BlendStates::default(),
        )
        .ok()
        .map(|state| state.expect("the blend holds a resolved pick"))
    }

    #[test]
    fn design_resolved_native_picks_require_unique_dependency_geometry() {
        let (baseline, edge) = picked_blend();
        let order = FeatureOrder::projected(&baseline);
        // Binding reads the rows it is given and projects nothing, however many blends ask.
        let projections = || crate::design_history::PROJECTION_CALLS.with(std::cell::Cell::get);
        let before = projections();
        for _ in 0..3 {
            let state = resolved_blend_input(
                &baseline,
                "test:design:feature#2",
                || &order,
                &mut BlendStates::default(),
            )
            .unwrap()
            .unwrap();
            assert_eq!(state["edges"], json!([edge]));
            assert_eq!(state["edge_geometry"].as_array().unwrap().len(), 1);
        }
        assert_eq!(projections(), before);
        let refused = |edit: fn(&mut Value)| {
            let mut ir = baseline.clone();
            edit_design(&mut ir, edit);
            assert!(bound(&ir).is_none());
        };
        refused(|design| pick_edge(design, &json!("test:model:edge#missing")));
        refused(|design| design["evaluations"][0]["status"] = json!("stale"));
        refused(|design| {
            let mut repeated = design["evaluations"][0].clone();
            repeated["id"] = json!("test:design:evaluation#duplicate");
            design["evaluations"].as_array_mut().unwrap().push(repeated);
        });
        // A refused consumer keeps its native pick, but its projected row
        // proves no dependency. Geometry alone must not admit that selection.
        refused(|design| {
            design["features"][1]["definition"]["operation"]["value"]["source_settings"] = json!({
                "dutchman:projection_refusal":{"kind":"text","value":{"kind":"literal","value":"its synthetic dependency is not supported yet"}}
            });
        });
    }

    #[test]
    fn blends_on_one_state_resolve_it_once() {
        let (first, edge) = picked_blend();
        // The same design with the pick on another edge of the same state.
        let other = json!(first.geometry.edges[1].id);
        assert_ne!(edge, other);
        let mut second = first.clone();
        edit_design(&mut second, |design| pick_edge(design, &other));
        let order = FeatureOrder::projected(&first);
        let mut states = BlendStates::default();
        for ir in [&first, &second, &first, &second] {
            let cached =
                resolved_blend_input(ir, "test:design:feature#2", || &order, &mut states).unwrap();
            assert_eq!(cached, bound(ir));
        }
        assert_eq!(states.resolutions, 1);
    }

    #[test]
    fn a_picked_edge_is_read_from_a_state_based_on_an_earlier_one() {
        let (alone, edge) = picked_blend();
        let expected = bound(&alone).unwrap();
        let geometry = serde_json::to_value(&alone.geometry).unwrap();
        let mut nothing = geometry.clone();
        for arena in nothing.as_object_mut().unwrap().values_mut() {
            *arena = json!([]);
        }
        // The state after the sketch only says what differs from the state at the start.
        let based = |removed: Value| {
            let mut ir = alone.clone();
            edit_design(&mut ir, |design| {
                let mut start = after_base(design, "start", &geometry);
                start["of"]["value"] =
                    json!({"kind":"start","value":design["scopes"][0]["definition"]});
                let mut later = after_base(design, "dependency", &nothing);
                later["content"]["base"] =
                    json!({"kind":"evaluation","value":"test:design:evaluation#start"});
                later["content"]["delta"]["removed"] = removed;
                design["evaluations"] = json!([start, later]);
            });
            ir
        };
        assert_eq!(bound(&based(json!([]))).unwrap(), expected);
        // An edge that the later state removed is not in it, though the earlier one holds it.
        assert!(bound(&based(json!([{"kind":"edge","value":edge}]))).is_none());
    }

    #[test]
    fn final_later_missing_and_repeated_edges_do_not_become_input_edges() {
        let ir = cube();
        let base = selection(&ir);
        let changed = |edit: fn(&mut Value)| {
            let mut wire = base.clone();
            edit(&mut wire);
            preserve(&mut wire, &ir);
            assert_eq!(
                wire["model"]["features"][1]["definition"]["value"]["value"]["groups"][0]["edges"]
                    ["kind"],
                "resolved"
            );
            assert!(wire["model"]
                .get("feature_input_topologies")
                .and_then(Value::as_array)
                .is_none_or(Vec::is_empty));
        };
        changed(|wire| wire["geometry"].get_mut("bodies").unwrap()[0]["visible"] = json!(true));
        changed(|wire| wire["model"].get_mut("features").unwrap()[0]["ordinal"] = json!(2));
        changed(|wire| wire["model"].get_mut("features").unwrap()[1]["dependencies"] = json!([]));
        changed(|wire| wire["model"].get_mut("features").unwrap()[0]["outputs"] = json!([]));
        changed(|wire| {
            let edge = wire["geometry"]["edges"][0]["id"].clone();
            wire["geometry"]["regions"] = json!([]);
            wire["geometry"].get_mut("bodies").unwrap()[0]["name"] = edge;
        });
        changed(|wire| {
            wire["model"].get_mut("features").unwrap()[1]["definition"]["value"]["value"]
                ["groups"][0]["edges"]["value"]["edges"] = json!(["missing"])
        });
        changed(|wire| {
            let edges = &mut wire["model"].get_mut("features").unwrap()[1]["definition"]["value"]
                ["value"]["groups"][0]["edges"]["value"]["edges"];
            *edges = json!([edges[0], edges[0]]);
        });
        changed(|wire| {
            let mut body = wire["geometry"]["bodies"][0].clone();
            body["id"] = json!("test:model:body#other");
            wire["geometry"]
                .get_mut("bodies")
                .unwrap()
                .as_array_mut()
                .unwrap()
                .push(body);
            let mut region = wire["geometry"]["regions"][0].clone();
            region["id"] = json!("test:model:region#other");
            region["body"] = json!("test:model:body#other");
            wire["geometry"]["regions"]
                .as_array_mut()
                .unwrap()
                .push(region);
            wire["model"].get_mut("features").unwrap()[0]["outputs"]
                .as_array_mut()
                .unwrap()
                .push(json!("test:model:body#other"));
        });
        changed(|wire| {
            let edge = wire["geometry"]["edges"][0]["id"].clone();
            wire["geometry"]
                .get_mut("bodies")
                .unwrap()
                .as_array_mut()
                .unwrap()
                .push(json!({"id": "test:model:body#wire", "kind": "wire", "visible": false}));
            wire["geometry"]
                .get_mut("regions")
                .unwrap()
                .as_array_mut()
                .unwrap()
                .push(json!({
                "id": "test:model:region#wire", "body": "test:model:body#wire",
                "shells": ["test:model:shell#wire"]}));
            wire["geometry"]
                .get_mut("shells")
                .unwrap()
                .as_array_mut()
                .unwrap()
                .push(json!({
                "id": "test:model:shell#wire", "region": "test:model:region#wire",
                "members": [{"kind": "wire_edge", "id": edge}]}));
            wire["model"].get_mut("features").unwrap()[0]["outputs"]
                .as_array_mut()
                .unwrap()
                .push(json!("test:model:body#wire"));
        });
    }

    #[test]
    fn sweep_paths_preserve_only_edges_of_an_earlier_stored_result() {
        let ir = cube();
        let base = selection(&ir);
        for refusal in [
            None,
            Some("visible"),
            Some("later"),
            Some("foreign"),
            Some("repeated"),
        ] {
            let mut wire = base.clone();
            let edge = wire["geometry"]["edges"][0]["id"].clone();
            wire["model"]["features"][1]["definition"]["value"] = json!({"kind": "sweep", "value": {
                "path": {"kind": "edges", "value": [edge]}}});
            match refusal {
                Some("visible") => wire["geometry"]["bodies"][0]["visible"] = json!(true),
                Some("later") => wire["model"]["features"][0]["ordinal"] = json!(2),
                Some("foreign") => wire["model"]["features"][1]["dependencies"] = json!([]),
                Some("repeated") => {
                    wire["model"]["features"][1]["definition"]["value"]["value"]["path"]["value"] =
                        json!([edge, edge])
                }
                _ => {}
            }
            preserve(&mut wire, &ir);
            let path = &wire["model"]["features"][1]["definition"]["value"]["value"]["path"];
            if refusal.is_some() {
                assert_eq!(path["kind"], "edges");
            } else {
                assert_eq!(path["kind"], "historical_edges");
                assert_eq!(path["value"]["edges"], json!([edge]));
                let state = &wire["model"]["feature_input_topologies"][0];
                assert_eq!(state["input_of"], "test:model:feature#blend");
                assert_eq!(state["edge_geometry"][0]["edge"], edge);
                assert_eq!(
                    state["bodies"],
                    json!([wire["geometry"]["bodies"][0]["id"]])
                );
            }
        }
    }

    #[test]
    fn stored_circular_arcs_keep_the_parameter_midpoint_and_tangent() {
        let ir = cube();
        let mut wire = crate::ir_wire::to_value(&ir).unwrap();
        let geometry = json!({"kind": "circle", "center": {"x": 0.0, "y": 0.0, "z": 0.0},
            "axis": {"x": 0.0, "y": 0.0, "z": 1.0},
            "ref_direction": {"x": 1.0, "y": 0.0, "z": 0.0}, "radius": 2.0});
        let arc = json!({
            "bodies": [{"id": "test:arc:body#1", "kind": "wire"}],
            "regions": [{"id": "test:arc:region#1", "body": "test:arc:body#1", "shells": ["test:arc:shell#1"]}],
            "shells": [{"id": "test:arc:shell#1", "region": "test:arc:region#1", "members": [{"kind": "wire_edge", "id": "test:arc:edge#1"}]}],
            "edges": [{"id": "test:arc:edge#1", "carrier": {
                "curve": "test:arc:curve#1", "param_range": [0.0, std::f64::consts::FRAC_PI_2]}, "ends": {"start": "test:arc:vertex#0", "end": "test:arc:vertex#1"}}],
            "vertices": [{"id": "test:arc:vertex#0", "point": "test:arc:point#0"}, {"id": "test:arc:vertex#1", "point": "test:arc:point#1"}],
            "points": [{"id": "test:arc:point#0", "position": {"x": 2.0, "y": 0.0, "z": 0.0}},
                {"id": "test:arc:point#1", "position": {"x": 0.0, "y": 2.0, "z": 0.0}}],
            "curves": [{"id": "test:arc:curve#1", "geometry": {"kind":"solved", "value": geometry}}]
        });
        let model = wire["geometry"].as_object_mut().unwrap();
        for rows in model.values_mut() {
            if let Some(rows) = rows.as_array_mut() {
                rows.clear();
            }
        }
        model.extend(arc.as_object().unwrap().clone());
        let ir = crate::ir_wire::from_str(&wire.to_string()).unwrap();
        let sampled = sample_edge(&ir, "test:arc:edge#1").unwrap();
        let root = 2.0_f64.sqrt();
        assert!((sampled["interior"]["x"].as_f64().unwrap() - root).abs() < 1e-12);
        assert!((sampled["interior"]["y"].as_f64().unwrap() - root).abs() < 1e-12);
        assert!((sampled["tangent"]["x"].as_f64().unwrap() + 1.0 / root).abs() < 1e-12);
        assert!((sampled["tangent"]["y"].as_f64().unwrap() - 1.0 / root).abs() < 1e-12);
        assert_eq!(sampled["start"], json!({"x": 2.0, "y": 0.0, "z": 0.0}));
        assert_eq!(sampled["end"], json!({"x": 0.0, "y": 2.0, "z": 0.0}));
        let curve = &mut wire["geometry"]["curves"][0];
        let basis = curve["geometry"]["value"].clone();
        curve["geometry"]["value"] = json!({"kind": "transformed", "basis": basis,
            "transform": [[1.0, 0.0, 0.0, 3.0], [0.0, 1.0, 0.0, -4.0], [0.0, 0.0, 1.0, 2.0]]});
        wire["geometry"]["points"][0]["position"] = json!({"x": 5.0, "y": -4.0, "z": 2.0});
        wire["geometry"]["points"][1]["position"] = json!({"x": 3.0, "y": -2.0, "z": 2.0});
        let placed = crate::ir_wire::from_str(&wire.to_string()).unwrap();
        let sampled = sample_edge(&placed, "test:arc:edge#1").unwrap();
        assert!((sampled["interior"]["x"].as_f64().unwrap() - root - 3.0).abs() < 1e-12);
        assert!((sampled["interior"]["y"].as_f64().unwrap() - root + 4.0).abs() < 1e-12);
        assert_eq!(sampled["interior"]["z"], 2.0);
        wire["geometry"]["edges"][0]["carrier"]["param_range"] =
            json!([0.0, 2.0 * std::f64::consts::TAU]);
        wire["geometry"]["edges"][0]["ends"]["end"] = json!("test:arc:vertex#0");
        let ir = crate::ir_wire::from_str(&wire.to_string()).unwrap();
        assert!(sample_edge(&ir, "test:arc:edge#1").is_none());
        wire["geometry"]["edges"][0]["carrier"]["param_range"] =
            json!([0.0, std::f64::consts::TAU]);
        wire["geometry"]["edges"][0]
            .as_object_mut()
            .unwrap()
            .remove("ends");
        let ring = crate::ir_wire::from_str(&wire.to_string()).unwrap();
        assert!(ring.geometry.edges[0].vertices().next().is_none());
        assert!(sample_edge(&ring, "test:arc:edge#1").is_none());
    }

    #[test]
    fn missing_or_unsupported_carriers_are_not_sampled() {
        let ir = cube();
        let mut wire = crate::ir_wire::to_value(&ir).unwrap();
        let edge = wire["geometry"]["edges"][0].clone();
        wire["geometry"]["curves"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|row| row["id"] == edge["carrier"]["curve"])
            .unwrap()["geometry"] = json!({"kind": "solved", "value": {"kind": "unknown"}});
        let unsupported = crate::ir_wire::from_str(&wire.to_string()).unwrap();
        assert!(sample_edge(&unsupported, edge["id"].as_str().unwrap()).is_none());
        wire["geometry"]["edges"][0]["carrier"] = json!({});
        let missing = crate::ir_wire::from_str(&wire.to_string()).unwrap();
        assert!(sample_edge(&missing, edge["id"].as_str().unwrap()).is_none());
    }

    #[test]
    fn samples_follow_the_stored_body_placement() {
        let ir = cube();
        let id = ir.geometry.edges.first().unwrap().id.as_str();
        let before = sample_edge(&ir, id).unwrap();
        let mut wire = crate::ir_wire::to_value(&ir).unwrap();
        wire["geometry"]["bodies"][0]["transform"] = json!([
            [0.0, -1.0, 0.0, 3.0],
            [1.0, 0.0, 0.0, -4.0],
            [0.0, 0.0, 1.0, 2.0]
        ]);
        let placed = crate::ir_wire::from_str(&wire.to_string()).unwrap();
        let after = sample_edge(&placed, id).unwrap();
        for key in ["interior", "start", "end"] {
            assert_eq!(
                after[key]["x"].as_f64().unwrap(),
                3.0 - before[key]["y"].as_f64().unwrap()
            );
            assert_eq!(
                after[key]["y"].as_f64().unwrap(),
                before[key]["x"].as_f64().unwrap() - 4.0
            );
            assert_eq!(
                after[key]["z"].as_f64().unwrap(),
                before[key]["z"].as_f64().unwrap() + 2.0
            );
        }
        assert_eq!(
            after["tangent"]["x"].as_f64().unwrap(),
            -before["tangent"]["y"].as_f64().unwrap()
        );
        assert_eq!(
            after["tangent"]["y"].as_f64().unwrap(),
            before["tangent"]["x"].as_f64().unwrap()
        );
        wire["geometry"]["bodies"][0]["transform"] = json!([
            [-1.0, 0.0, 0.0, 3.0],
            [0.0, 1.0, 0.0, -4.0],
            [0.0, 0.0, 1.0, 2.0]
        ]);
        let mirrored = crate::ir_wire::from_str(&wire.to_string()).unwrap();
        let after = sample_edge(&mirrored, id).unwrap();
        assert_eq!(
            after["interior"]["x"].as_f64().unwrap(),
            3.0 - before["interior"]["x"].as_f64().unwrap()
        );
        assert_eq!(
            after["tangent"]["x"].as_f64().unwrap(),
            -before["tangent"]["x"].as_f64().unwrap()
        );
        wire["geometry"]["bodies"][0]["transform"][0][0] = json!(2.0);
        let scaled = crate::ir_wire::from_str(&wire.to_string()).unwrap();
        assert!(sample_edge(&scaled, id).is_none());
    }

    #[test]
    fn post_processed_blends_preserve_the_wrapped_selection() {
        let ir = cube();
        let mut wire = selection(&ir);
        let blend = &mut wire["model"].get_mut("features").unwrap()[1];
        let operation = blend["definition"]["value"].clone();
        blend["definition"] = json!({"kind": "post_process", "value": {"operation": operation}});
        preserve(&mut wire, &ir);
        assert_eq!(
            wire["model"]["features"][1]["definition"]["value"]["operation"]["value"]["groups"][0]
                ["edges"]["kind"],
            "historical"
        );
        assert_eq!(
            wire["model"]["feature_input_topologies"][0]["input_of"],
            "test:model:feature#blend"
        );
    }
}
