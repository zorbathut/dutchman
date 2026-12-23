//! Bounded region inference from the complete geometry of a native pick's sketch.
//! No native text is interpreted, and cached selections from other consumers are unused.
use super::super::stored_solid as space;
use super::cells::{Cell, Cells};
use super::*;
const EPS: f64 = 1e-7;
type Point = [f64; 2];
const REFUSAL: &str = "its native sketch profile does not identify one proven closed region; resolved boundary curves are needed";

impl Sketches<'_> {
    pub(in super::super) fn native_region(
        &self,
        sketch: &str,
        witness: Option<&Value>,
    ) -> Result<Value, String> {
        let curves = self.native_curves(sketch)?;
        let point = match witness.filter(|w| !w.is_null()) {
            Some(w) => self.native_point(sketch, w)?,
            None => None,
        };
        match Self::plain_region(&curves, point) {
            Err(reason) if reason == REFUSAL => divided_region(&curves, point).ok_or(reason),
            found => found,
        }
    }

    /// The region of a sketch of separate circles, one convex outline of lines, or one closed
    /// spline.
    fn plain_region(
        curves: &BTreeMap<String, Value>,
        point: Option<Point>,
    ) -> Result<Value, String> {
        let mut candidates = Vec::new();
        if curves.values().all(|g| kind(g) == Some("circle")) {
            let mut circles: Vec<(Point, f64)> = Vec::new();
            for (id, geometry) in curves {
                let center = uv(geometry.get("center").ok_or(REFUSAL)?)?;
                let radius = scalar(geometry, "radius")?;
                if !radius.is_finite() || radius <= EPS || radius > 1e12 {
                    return Err(REFUSAL.into());
                }
                // Separation excludes intersections, tangencies, and nesting,
                // so every circle bounds exactly one independent region.
                for (other, r) in &circles {
                    if distance(center, *other) + radius.min(*r) < radius.max(*r) - EPS {
                        return Err("native sketch regions with holes are not supported yet".into());
                    }
                    if distance(center, *other) <= radius + r + EPS {
                        return Err(REFUSAL.into());
                    }
                }
                circles.push((center, radius));
                if point.is_none_or(|p| distance(p, center) < radius - EPS) {
                    candidates.push(json!([{"entity":id,"reversed":false,"interval":[0.0,std::f64::consts::TAU]}]));
                }
            }
        } else if curves.values().all(|g| kind(g) == Some("line")) {
            let boundary = json!(curves
                .keys()
                .map(|id| json!({"entity":id}))
                .collect::<Vec<_>>());
            let ring = fragments::whole_ring(&boundary, curves, false)
                .map_err(|reason| format!("its profile is a pick inside a sketch that does not name its boundary curves, and the sketch does not prove one region (open curves or multiple regions are not supported yet): {reason}"))?;
            let mut vertices = Vec::new();
            for edge in ring.as_array().ok_or(REFUSAL)? {
                let geometry = curves
                    .get(text(edge, "entity").ok_or(REFUSAL)?)
                    .ok_or(REFUSAL)?;
                let key = if edge.get("reversed").and_then(Value::as_bool) == Some(true) {
                    "end"
                } else {
                    "start"
                };
                vertices.push(uv(geometry.get(key).ok_or(REFUSAL)?)?);
            }
            if vertices.len() < 3 {
                return Err(REFUSAL.into());
            }
            let mut orientation: Option<bool> = None;
            for (i, a) in vertices.iter().enumerate() {
                let b = vertices.get((i + 1) % vertices.len()).ok_or(REFUSAL)?;
                let length = distance(*a, *b);
                if !length.is_finite() || length <= EPS {
                    return Err(REFUSAL.into());
                }
                // Every other vertex must lie strictly on the same side of
                // every edge: this proves a simple, strictly convex polygon.
                for (j, p) in vertices.iter().enumerate() {
                    if j == i || j == (i + 1) % vertices.len() {
                        continue;
                    }
                    let side = cross(*a, *b, *p) / length;
                    if !side.is_finite()
                        || side.abs() <= EPS
                        || orientation.is_some_and(|sign| sign != (side > 0.0))
                    {
                        return Err(REFUSAL.into());
                    }
                    orientation = Some(side > 0.0);
                }
                if let Some(p) = point {
                    let side = cross(*a, *b, p) / length;
                    if !side.is_finite() || side.abs() <= EPS || orientation != Some(side > 0.0) {
                        return Err(REFUSAL.into());
                    }
                }
            }
            // Keep complete intervals on this consumer's boundary. Inferring
            // indices into another consumer's cached profile list is unsound.
            let mut ring = ring;
            for edge in ring.as_array_mut().ok_or(REFUSAL)? {
                edge.as_object_mut()
                    .ok_or(REFUSAL)?
                    .insert("interval".into(), json!([0.0, 1.0]));
            }
            candidates.push(ring);
        } else if let (1, Some((id, geometry))) = (curves.len(), curves.first_key_value()) {
            if kind(geometry) != Some("nurbs") {
                return Err(REFUSAL.into());
            }
            simple_closed_spline(geometry)?;
            // The control polygon bounds the curve, but does not say which side of it a
            // point lies on.
            if point.is_some() {
                return Err("its native sketch profile is one spline and its pick states a point; which side of the spline that point lies on is not proven".into());
            }
            candidates.push(json!([{"entity":id,"reversed":false}]));
        } else {
            return Err(REFUSAL.into());
        }
        let [outer] = candidates.as_slice() else {
            return Err(match candidates.len() {
                0 => "the native sketch profile has no selected region; this is not supported yet".into(),
                count => format!("the native sketch profile has multiple possible regions ({count} fit); this is not supported yet"),
            });
        };
        Ok(json!({"outer":outer,"holes":[]}))
    }

    /// Every ordinary curve of a sketch, by id. A sketch with one that is not read has none.
    fn native_curves(&self, sketch: &str) -> Result<BTreeMap<String, Value>, String> {
        let entities = self.entities.get(sketch).ok_or(REFUSAL)?;
        if entities.len() > 256 {
            return Err(
                "native sketch profiles of more than 256 sketch entities are not supported yet"
                    .into(),
            );
        }
        let mut curves = BTreeMap::new();
        for entity in entities {
            if entity.get("construction").and_then(Value::as_bool) == Some(true) {
                continue;
            }
            if entity
                .pointer("/definition/value/kind")
                .and_then(Value::as_str)
                == Some("text")
            {
                return Err("native sketch profiles containing text are not supported yet".into());
            }
            let row = entity_row(entity, sketch)
                .map_err(|reason| format!("native sketch profiles with unread curves or text are not supported yet: {reason}"))?
                .ok_or("native sketch profiles with unread curves are not supported yet")?;
            let geometry = row.get("geometry").ok_or(REFUSAL)?;
            if kind(geometry) == Some("point") {
                continue;
            }
            let id = text(entity, "id").ok_or(REFUSAL)?;
            if curves.insert(id.to_owned(), geometry.clone()).is_some() {
                return Err(REFUSAL.into());
            }
        }
        if curves.is_empty() {
            return Err(REFUSAL.into());
        }
        Ok(curves)
    }

    /// The region of `sketch` whose outline one of the flat faces in `flats` keeps: the
    /// section a solid was made from is still its end face. The face has to lie in the sketch's
    /// plane and its whole edge has to follow whole curves of the sketch.
    pub(in super::super) fn outlined_region(
        &self,
        sketch: &str,
        flats: &[super::super::states::FlatFace],
    ) -> Result<Value, String> {
        let curves = self.native_curves(sketch)?;
        let [o, u, v, n] = self.frame_axes(sketch)?;
        let dot = |a: [f64; 3], b: [f64; 3]| a.into_iter().zip(b).map(|(x, y)| x * y).sum::<f64>();
        let local = |[x, y, z]: [f64; 3]| {
            let [ox, oy, oz] = o;
            let d = [x - ox, y - oy, z - oz];
            [dot(d, u), dot(d, v), dot(d, n)]
        };
        let ends: Vec<_> = flats
            .iter()
            .map(|face| {
                face.iter()
                    .map(|edge| edge.iter().copied().map(local).collect::<Vec<_>>())
                    .collect::<Vec<_>>()
            })
            .filter(|face| {
                face.iter()
                    .flatten()
                    .all(|[_, _, height]| height.abs() <= END_PLANE)
            })
            .collect();
        if ends.is_empty() {
            return Err(
                "the step left no end face in the sketch's plane; the section can lie inside the body"
                    .into(),
            );
        }
        let several = ends.len() > 1;
        let mut found: Vec<Result<Value, String>> = Vec::new();
        for end in ends {
            let outer = closed_outline(end).and_then(|end| fragments::follow(&end, &curves));
            if !found.contains(&outer) {
                found.push(outer);
            }
        }
        if several {
            let count = found.iter().filter(|outer| outer.is_ok()).count();
            return Err(format!(
                "the step left several end faces in the sketch's plane, and {count} closed outlines of the sketch fit them"
            ));
        }
        let outer = found.pop().ok_or(REFUSAL)??;
        Ok(json!({"outer":outer,"holes":[]}))
    }

    /// How many closed regions the curves of a sketch bound, where that is proven.
    pub(in super::super) fn closed_regions(&self, sketch: &str) -> Option<usize> {
        let curves = self.native_curves(sketch).ok()?;
        Some(Cells::read(&curves).ok()?.cells.len())
    }

    /// The one closed region of `sketch` whose whole boundary runs along the lines and circles
    /// `witness` states, each of them used. `None` when the witness states no curves.
    pub(in super::super) fn witnessed_region(
        &self,
        sketch: &str,
        witness: &Value,
    ) -> Result<Option<Value>, String> {
        let stated: Vec<&Value> = rows(witness, "curves").collect();
        if stated.is_empty() {
            return Ok(None);
        }
        let carriers = stated
            .into_iter()
            .map(Carrier::read)
            .collect::<Option<Vec<_>>>()
            .ok_or("the boundary curves its native sketch profile states are not all lines and circles; this is not supported yet")?;
        let mut points = Vec::new();
        for (key, value) in witness.as_object().into_iter().flatten() {
            if key != "curves" {
                let mut one = serde_json::Map::new();
                one.insert(key.clone(), value.clone());
                points.extend(self.native_point(sketch, &Value::Object(one))?);
            }
        }
        let [o, u, v, _] = self.frame_axes(sketch)?;
        let place = |p: (f64, f64)| space::along(space::along(o, u, p.0), v, p.1);
        let fits = |cell: &Cell| {
            let mut used = vec![false; carriers.len()];
            let bounded = cell.runs().into_iter().all(|run| {
                let mut met = false;
                for (carrier, used) in carriers.iter().zip(&mut used) {
                    if run.iter().all(|p| carrier.holds(place(*p))) {
                        *used = true;
                        met = true;
                    }
                }
                met
            });
            bounded
                && used.into_iter().all(|used| used)
                && points
                    .iter()
                    .all(|[u, v]| cell.contains((*u, *v)) == Some(true))
        };
        let cells = Cells::read(&self.native_curves(sketch)?)?.cells;
        let fitting: Vec<&Cell> = cells.iter().filter(|cell| fits(cell)).collect();
        match fitting.as_slice() {
            [cell] => Ok(Some(cell.region())),
            [] => Err("the boundary curves its native sketch profile states fit no closed region of the sketch; this is not supported yet".into()),
            several => Err(format!(
                "the boundary curves its native sketch profile states fit {} closed regions of the sketch; this is not supported yet",
                several.len()
            )),
        }
    }

    /// A sketch's origin, its two axes and its normal, all of them finite and square.
    fn frame_axes(&self, sketch: &str) -> Result<[[f64; 3]; 4], String> {
        let placed = self.placement(self.sketches.get(sketch).ok_or(REFUSAL)?);
        let frame = placed.get("frame").ok_or(REFUSAL)?;
        let read = |key: &str| frame.get(key).and_then(vector).ok_or(REFUSAL);
        let (o, u, n) = (read("origin")?, read("u_axis")?, read("normal")?);
        let dot = |a: [f64; 3], b: [f64; 3]| a.into_iter().zip(b).map(|(x, y)| x * y).sum::<f64>();
        if o.into_iter()
            .chain(u)
            .chain(n)
            .any(|x| !x.is_finite() || x.abs() > 1e12)
            || [u, n].into_iter().any(|a| (dot(a, a) - 1.0).abs() > EPS)
            || dot(u, n).abs() > EPS
        {
            return Err(REFUSAL.into());
        }
        let ([ux, uy, uz], [nx, ny, nz]) = (u, n);
        let v = [ny * uz - nz * uy, nz * ux - nx * uz, nx * uy - ny * ux];
        Ok([o, u, v, n])
    }

    /// The point a witness states in the sketch's plane, or none when it states only that plane.
    pub(in super::super) fn native_point(
        &self,
        sketch: &str,
        witness: &Value,
    ) -> Result<Option<Point>, String> {
        let stated = witness
            .as_object()
            .ok_or(REFUSAL)?
            .iter()
            .filter(|(_, value)| !value.is_null() && value.as_array().is_none_or(|v| !v.is_empty()))
            .collect::<Vec<_>>();
        let (field, value) = match stated.as_slice() {
            [] => return Ok(None),
            [one] => *one,
            _ => return Err(REFUSAL.into()),
        };
        let [o, u, v, n] = self.frame_axes(sketch)?;
        let on_plane = field.as_str() == "surface";
        let (p, m) = match field.as_str() {
            "point" => (vector(value).ok_or(REFUSAL)?, n),
            "surface" if kind(value) == Some("plane") => {
                let plane = value.get("value").unwrap_or(value);
                let read = |key: &str| plane.get(key).and_then(vector).ok_or(REFUSAL);
                (read("origin")?, read("normal")?)
            }
            _ => return Err(REFUSAL.into()),
        };
        let dot = |a: [f64; 3], b: [f64; 3]| a.into_iter().zip(b).map(|(x, y)| x * y).sum::<f64>();
        if p.into_iter()
            .chain(m)
            .any(|x| !x.is_finite() || x.abs() > 1e12)
            || (dot(m, m) - 1.0).abs() > EPS
        {
            return Err(REFUSAL.into());
        }
        let [px, py, pz] = p;
        let [ox, oy, oz] = o;
        let [nx, ny, nz] = n;
        let [mx, my, mz] = m;
        let d = [px - ox, py - oy, pz - oz];
        // Either side of the plane may state its normal.
        let tilt = [ny * mz - nz * my, nz * mx - nx * mz, nx * my - ny * mx];
        if dot(d, n).abs() > EPS || dot(tilt, tilt).sqrt() > EPS {
            return Err(REFUSAL.into());
        }
        if on_plane {
            return Ok(None);
        }
        Ok(Some([dot(d, u), dot(d, v)]))
    }
}
/// The region of a sketch of lines and arcs that its exact curves prove: the only one they bound,
/// or the one that holds the stated point. `None` when several are left, the point lies on a
/// curve, or the curves can't be divided.
fn divided_region(curves: &BTreeMap<String, Value>, point: Option<Point>) -> Option<Value> {
    /// How far, in millimeters, the stated point has to stay from every curve.
    const CLEAR: f64 = 1e-5;
    if !curves
        .values()
        .all(|geometry| matches!(kind(geometry), Some("line" | "arc")))
    {
        return None;
    }
    let divided = cells::Cells::read(curves).ok()?;
    let Some([u, v]) = point else {
        let [only] = divided.cells.as_slice() else {
            return None;
        };
        return Some(only.region());
    };
    if divided.on_a_curve((u, v), CLEAR) {
        return None;
    }
    let mut found = None;
    for cell in &divided.cells {
        // A region that can't be compared with the point leaves the choice open.
        if cell.contains((u, v))? && found.replace(cell).is_some() {
            return None;
        }
    }
    found.map(cells::Cell::region)
}

/// Proves that a spline bounds exactly one region: it starts and ends at one point, and its
/// control polygon is convex and turns once. With positive weights and unbroken knots a line
/// then meets the curve no more often than the polygon, so the curve can't cross itself. A
/// spline that fails this can still be simple; it is refused all the same.
fn simple_closed_spline(geometry: &Value) -> Result<(), String> {
    const UNPROVEN: &str = "its native sketch profile is one spline that is not proven free of self-crossings; resolved boundary curves are needed";
    // Turns this small, in radians, are a straight continuation.
    const STRAIGHT: f64 = 1e-9;
    let curve = geometry.get("curve").ok_or(REFUSAL)?;
    let degree = curve
        .get("degree")
        .and_then(Value::as_u64)
        .and_then(|d| usize::try_from(d).ok())
        .filter(|d| (1..=9).contains(d))
        .ok_or(REFUSAL)?;
    let rows = curve
        .pointer("/poles/points")
        .and_then(Value::as_array)
        .filter(|rows| rows.len() > degree && rows.len() <= 500)
        .ok_or(REFUSAL)?;
    let rational = curve.pointer("/poles/kind").and_then(Value::as_str) == Some("rational");
    let poles = rows
        .iter()
        .map(|row| {
            if !rational {
                return uv(row);
            }
            if scalar(row, "weight")? <= 0.0 {
                return Err(REFUSAL.into());
            }
            uv(row.get("point").ok_or(REFUSAL)?)
        })
        .collect::<Result<Vec<_>, String>>()?;
    let knots = curve
        .get("knots")
        .and_then(Value::as_array)
        .and_then(|knots| knots.iter().map(Value::as_f64).collect::<Option<Vec<_>>>())
        .filter(|knots| knots.len() == poles.len() + degree + 1)
        .ok_or(REFUSAL)?;
    // Full end knots put the curve's ends on the first and last poles, and no inner knot
    // repeats often enough to break the curve apart.
    let knot = |i: usize| knots.get(i).copied().ok_or(REFUSAL);
    let count = poles.len();
    if knots.iter().any(|k| !k.is_finite())
        || knots.windows(2).any(|w| w.first() > w.get(1))
        || knot(0)? != knot(degree)?
        || knot(count)? != knot(count + degree)?
    {
        return Err(UNPROVEN.into());
    }
    for i in 1..count {
        if knot(i)? >= knot(i + degree)? {
            return Err(UNPROVEN.into());
        }
    }
    if poles.first() != poles.last() {
        return Err("its native sketch profile is one spline whose ends are not proven to meet; a closed boundary is needed".into());
    }
    let edges: Vec<Point> = poles
        .iter()
        .zip(poles.iter().skip(1))
        .filter(|(a, b)| distance(**a, **b) > EPS)
        .map(|([ax, ay], [bx, by])| [bx - ax, by - ay])
        .collect();
    let mut orientation: Option<bool> = None;
    let mut total = 0.0;
    for ([ax, ay], [bx, by]) in edges.iter().zip(edges.iter().cycle().skip(1)) {
        let turn = (ax * by - ay * bx).atan2(ax * bx + ay * by);
        total += turn;
        if turn.abs() <= STRAIGHT {
            continue;
        }
        // A reversal folds the polygon onto itself; turns both ways make it concave.
        if std::f64::consts::PI - turn.abs() <= STRAIGHT
            || orientation.is_some_and(|sign| sign != (turn > 0.0))
        {
            return Err(UNPROVEN.into());
        }
        orientation = Some(turn > 0.0);
    }
    if orientation.is_none() || (total.abs() - std::f64::consts::TAU).abs() > 1e-6 {
        return Err(UNPROVEN.into());
    }
    Ok(())
}

/// How far (mm) a region's boundary may lie from the curves a pick states around it.
const ON_CARRIER: f64 = 1e-4;

/// The endless line or whole circle a boundary curve of a witness runs along.
enum Carrier {
    /// A point and the unit direction.
    Line(space::V, space::V),
    /// Center, unit axis and radius.
    Circle(space::V, space::V, f64),
}

impl Carrier {
    fn read(row: &Value) -> Option<Self> {
        let stated = row.get("value").unwrap_or(row);
        let read = |key: &str| {
            stated
                .get(key)
                .and_then(vector)
                .filter(|v| v.iter().all(|x| x.is_finite() && x.abs() <= 1e12))
        };
        let unit = |key: &str| read(key).filter(|v| (space::dot(*v, *v) - 1.0).abs() <= EPS);
        match kind(row)? {
            "line" => Some(Self::Line(read("origin")?, unit("direction")?)),
            "circle" => {
                let radius = stated.get("radius")?.as_f64()?;
                (radius.is_finite() && radius > ON_CARRIER).then_some(Self::Circle(
                    read("center")?,
                    unit("axis")?,
                    radius,
                ))
            }
            _ => None,
        }
    }

    fn holds(&self, p: space::V) -> bool {
        match self {
            Self::Line(origin, way) => {
                space::norm(space::cross(space::sub(p, *origin), *way)) <= ON_CARRIER
            }
            Self::Circle(center, axis, radius) => {
                let from = space::sub(p, *center);
                let height = space::dot(from, *axis);
                let wide = space::norm(space::along(from, *axis, -height));
                height.abs() <= ON_CARRIER && (wide - radius).abs() <= ON_CARRIER
            }
        }
    }
}

/// How far (mm) a stored end face may lie from the plane of the sketch it was made from.
const END_PLANE: f64 = 1e-6;
/// How far (mm) the ends of two edges of one face may lie apart where they meet.
const END_JOIN: f64 = 1e-3;

/// The edges of one face joined into one closed outline, its first point repeated at the end.
/// Refuses a face whose edges are several loops, or meet in more than one way.
fn closed_outline(mut edges: Vec<Vec<[f64; 3]>>) -> Result<Vec<[f64; 3]>, String> {
    const SEVERAL: &str = "the end face of the solid it made is not one closed outline";
    let meet = |a: Option<&[f64; 3]>, b: Option<&[f64; 3]>| {
        a.zip(b).is_some_and(|(a, b)| {
            a.iter().zip(b).map(|(x, y)| (x - y) * (x - y)).sum::<f64>() <= END_JOIN * END_JOIN
        })
    };
    let mut outline = edges.pop().ok_or(SEVERAL)?;
    while !edges.is_empty() {
        let next: Vec<(usize, bool)> = edges
            .iter()
            .enumerate()
            .flat_map(|(at, edge)| [(at, false, edge.first()), (at, true, edge.last())])
            .filter(|(_, _, end)| meet(*end, outline.last()))
            .map(|(at, reversed, _)| (at, reversed))
            .collect();
        let [(at, reversed)] = next.as_slice() else {
            return Err(SEVERAL.into());
        };
        let mut edge = edges.swap_remove(*at);
        if *reversed {
            edge.reverse();
        }
        outline.extend(edge);
    }
    if !meet(outline.first(), outline.last()) {
        return Err(SEVERAL.into());
    }
    outline.extend(outline.first().copied());
    Ok(outline)
}

fn uv(value: &Value) -> Result<Point, String> {
    let u = scalar(value, "u")?;
    let v = scalar(value, "v")?;
    if !u.is_finite() || !v.is_finite() || u.abs() > 1e12 || v.abs() > 1e12 {
        return Err(REFUSAL.into());
    }
    Ok([u, v])
}
fn distance([ax, ay]: Point, [bx, by]: Point) -> f64 {
    (ax - bx).hypot(ay - by)
}
fn cross([ax, ay]: Point, [bx, by]: Point, [px, py]: Point) -> f64 {
    (bx - ax) * (py - ay) - (by - ay) * (px - ax)
}
