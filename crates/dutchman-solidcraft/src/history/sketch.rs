//! Planar sketches, as SolidCraft sketch features.
//!
//! Geometry is written at its solved positions, so a sketch is exact whatever happens to its
//! constraints. Curves that meet share a SolidCraft point: by the source's endpoint records
//! where it gives them, else by position.

use std::collections::BTreeMap;

use dutchman_core::{Report, Severity};
use serde_json::{json, Value};

use super::{constraints, name, Context};

/// Positions closer than this (mm) are one point.
pub(super) const COINCIDENT: f64 = 1e-6;

/// The widest gap between two source points that are still one point: Fusion's modeling
/// tolerance. An arc's end comes from its angles and can miss the line that meets it by this
/// much, and SolidCraft cannot extrude a profile left open there.
pub(super) const GAP: f64 = 1e-4;

/// Why a line whose ends are one point stops a sketch.
const NO_LENGTH: &str = "its line has zero length; give it a length or remove it before converting";

/// Why a profile that names a left-out line is refused.
const OPEN_WITHOUT_LINE: &str = "its profile uses a sketch line of zero length, and its other curves do not close without it; remove the line or close the profile before converting";

/// How many left-out lines a loss names before it only counts them.
const LISTED: usize = 8;

/// Directions closer than this are the same axis.
pub(super) const PARALLEL: f64 = 1e-9;

/// A 2D point in sketch coordinates.
pub(crate) type P2 = [f64; 2];

/// A 3D vector.
pub(crate) type V3 = [f64; 3];

/// A mapped sketch, as later features refer to it.
#[derive(Clone)]
pub(crate) struct Mapped {
    /// The SolidCraft sketch feature's id.
    pub(crate) feature: u64,
    /// The sketch plane's unit normal, in model space.
    pub(crate) normal: V3,
    /// The sketch plane's origin, in model space.
    pub(crate) origin: V3,
    /// The sketch plane's unit x and y axes, in model space.
    pub(crate) x_dir: V3,
    pub(crate) y_dir: V3,
    /// The SolidCraft sketch's points, by index: their ids and positions in the sketch.
    pub(crate) points: Vec<(String, P2)>,
    /// Largest displacement of a defining point when reusing an emitted point (mm).
    pub(crate) point_displacement: f64,
    /// What each source entity became, by its id.
    pub(crate) shapes: BTreeMap<String, Shape>,
}

impl Mapped {
    /// Expand source boundaries into every exact emitted piece in traversal order.
    pub(crate) fn boundaries(
        &self,
        entities: Vec<Vec<String>>,
    ) -> Result<Vec<Vec<String>>, String> {
        entities
            .into_iter()
            .map(|ring| self.ring(ring.iter().map(|entity| (Some(entity.as_str()), false))))
            .collect()
    }

    /// The SolidCraft curves of one closed boundary, in traversal order, each source entity with
    /// whether the boundary runs it backwards. A line left out for having no length bounds
    /// nothing, so the boundary goes on without it, but only when its other curves still close.
    pub(crate) fn ring<'a>(
        &self,
        members: impl IntoIterator<Item = (Option<&'a str>, bool)>,
    ) -> Result<Vec<String>, String> {
        let mut left_out = false;
        let mut curves = Vec::new();
        for (entity, reversed) in members {
            if entity.is_some_and(|entity| self.left_out(entity)) {
                left_out = true;
                continue;
            }
            let curve = entity
                .and_then(|entity| self.curve(entity))
                .ok_or("its profile uses a curve the sketch does not carry")?;
            curves.push((curve, reversed));
        }
        if left_out && !closes(&curves) {
            return Err(OPEN_WITHOUT_LINE.to_owned());
        }
        Ok(curves
            .into_iter()
            .flat_map(|(curve, reversed)| {
                let mut ids = curve.ids();
                if reversed {
                    ids.reverse();
                }
                ids
            })
            .collect())
    }

    /// Whether the source entity `entity` was left out because it has no length.
    pub(crate) fn left_out(&self, entity: &str) -> bool {
        matches!(self.shapes.get(entity), Some(Shape::Collapsed(_)))
    }

    /// Where the sketch point `at` is in model space.
    pub(crate) fn world(&self, at: P2) -> V3 {
        let [u, v] = at;
        [0, 1, 2].map(|i| {
            self.origin.get(i).copied().unwrap_or(0.0)
                + u * self.x_dir.get(i).copied().unwrap_or(0.0)
                + v * self.y_dir.get(i).copied().unwrap_or(0.0)
        })
    }
}

impl Mapped {
    /// The SolidCraft curve the source entity `entity` became.
    pub(crate) fn curve(&self, entity: &str) -> Option<&Curve> {
        match self.shapes.get(entity)? {
            Shape::Curve(curve) if curve.kind != "compound_conic" || !curve.pieces.is_empty() => {
                Some(curve)
            }
            Shape::Curve(_) => None,
            Shape::Point(_) | Shape::Collapsed(_) | Shape::Center(_) => None,
        }
    }
}

/// Whether the curves, in order, run from point to shared point back to the first one and can
/// enclose an area.
fn closes(curves: &[(&Curve, bool)]) -> bool {
    let Some(((first, _), rest)) = curves.split_first() else {
        return false;
    };
    let Some((start, end)) = first.start.zip(first.end) else {
        // A circle or an ellipse is closed by itself.
        return rest.is_empty() && first.center.is_some();
    };
    // Two straight lines between the same points enclose nothing.
    if curves.len() < 3 && curves.iter().all(|(curve, _)| curve.kind == "line") {
        return false;
    }
    [(start, end), (end, start)].into_iter().any(|(from, to)| {
        let mut at = to;
        rest.iter()
            .all(|(curve, _)| match curve.start.zip(curve.end) {
                Some((a, b)) if a == at => {
                    at = b;
                    true
                }
                Some((a, b)) if b == at => {
                    at = a;
                    true
                }
                _ => false,
            })
            && at == from
    })
}

/// Maps a sketch feature whose operation is `definition`.
pub(crate) fn map(
    feature: &Value,
    definition: &Value,
    ctx: &mut Context,
    report: &mut Report,
) -> Result<Value, String> {
    let binding = definition.get("sketch").unwrap_or(&Value::Null);
    if binding.get("kind").and_then(Value::as_str) != Some("planar") {
        return Err("only planar sketches are mapped".to_owned());
    }
    let sketch_id = binding
        .get("sketch")
        .and_then(Value::as_str)
        .ok_or("the sketch it binds is not resolved")?;
    let sketch = ctx
        .arena("sketches")
        .iter()
        .find(|row| row.get("id").and_then(Value::as_str) == Some(sketch_id))
        .ok_or("the sketch it binds is missing")?;
    if let Some(note) = sketch.get("block_expansion_note").and_then(Value::as_str) {
        report.push_coded(
            Severity::Info,
            name(feature).unwrap_or("Sketch"),
            "history/sketch-block-expanded",
            note,
        );
    }
    let (plane, frame) = plane(sketch)?;
    let source_origin = frame.origin;
    let (plane, frame) = source_plane_origin(sketch_id, plane, frame, ctx);
    if source_origin
        .iter()
        .zip(frame.origin)
        .any(|(a, b)| (a - b).abs() > COINCIDENT)
    {
        report.push(
            Severity::Degraded,
            format!("sketch \"{}\"", name(feature).unwrap_or(sketch_id)),
            "the datum-plane anchor was replaced by the projected model origin; check the sketch placement before editing",
        );
    }
    let entities: Vec<&Value> = ctx
        .arena("sketch_entities")
        .iter()
        .filter(|row| row.get("sketch").and_then(Value::as_str) == Some(sketch_id))
        .collect();
    // Refused here, before any step can use it: the replayed shape has the same outer box as the
    // right one, so a later comparison need not notice.
    if super::crossing::corners_out_of_order(&entities) {
        return Err(
            "the lines of its outline cross each other: its corners were read in the wrong order"
                .to_owned(),
        );
    }
    // A plane at the height an earlier sketch's dimensions reach is offset by them.
    let (plane, frame, turn) = match follow_plane(ctx, &frame, &entities) {
        Some((plane, frame, turn)) => (plane, frame, Some(turn)),
        None => (plane, frame, None),
    };
    let Frame {
        normal,
        origin,
        x,
        y,
    } = frame;
    let super::crossing::Demoted {
        mut crossing,
        stray,
    } = super::crossing::demoted(
        sketch,
        &entities,
        ctx.arena("features"),
        crate::VersionGate::PinchedRegion.supported(ctx.target_version),
    );
    let stray_count = stray.difference(&crossing).count();
    let crossing_count = crossing.len();
    crossing.extend(stray);
    let mut builder = Builder::on_plane([origin, x, y]);
    for source in &entities {
        let moved = turn.and_then(|turn| turned(source, turn));
        let entity: &Value = moved.as_ref().unwrap_or(source);
        let is_crossing = entity
            .get("id")
            .and_then(Value::as_str)
            .is_some_and(|id| crossing.contains(id));
        let entity_name = entity
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or("unnamed");
        let failure = |why| format!("sketch entity \"{entity_name}\": {why}");
        if let Some(why) = unsized_but_dimensioned(entity, ctx) {
            return Err(failure(why));
        }
        if is_crossing {
            let mut construction = entity.clone();
            if let Some(fields) = construction.as_object_mut() {
                fields.insert("construction".to_owned(), Value::Bool(true));
            }
            builder.entity(&construction, report).map_err(failure)?;
        } else {
            builder.entity(entity, report).map_err(failure)?;
        }
    }
    let id = ctx.id();
    let name = name(feature)
        .map(str::to_owned)
        .unwrap_or_else(|| format!("Sketch{id}"));
    if builder.point_displacement > 0.0 {
        report.push(
            Severity::Degraded,
            format!("sketch \"{name}\""),
            format!(
                "sharing sketch endpoints moved a defining point by up to {} mm; \
                 check the sketch's closed regions before editing",
                builder.point_displacement,
            ),
        );
    }
    if let Some(loss) = no_length_loss(&builder.no_length) {
        report.push(Severity::Degraded, format!("sketch \"{name}\""), loss);
    }
    if stray_count > 0 {
        report.push(
            Severity::Info,
            format!("sketch \"{name}\""),
            format!(
                "{stray_count} sketch curve{} bounding no profile a feature uses written as \
                 construction",
                if stray_count == 1 { "" } else { "s" },
            ),
        );
    }
    if crossing_count > 0 {
        report.push(
            Severity::Info,
            format!("sketch \"{name}\""),
            format!(
                "{} drawn across a profile the sketch takes whole written as construction: \
                 solid, {} would split it",
                if crossing_count == 1 {
                    "1 line".to_owned()
                } else {
                    format!("{crossing_count} lines")
                },
                if crossing_count == 1 { "it" } else { "they" },
            ),
        );
    }
    let constraints = constraints::map(
        sketch_id,
        &format!("sketch \"{name}\""),
        ctx,
        &mut builder,
        report,
    );
    let mut constraints = constraints;
    for mut joint in builder.joints.clone() {
        if let Some(fields) = joint.as_object_mut() {
            fields.insert(
                "id".to_owned(),
                json!(format!("k{}", constraints.len() + 1)),
            );
        }
        constraints.push(joint);
    }
    let ties: Vec<&Value> = ctx
        .arena("sketch_constraints")
        .iter()
        .filter(|row| row.get("sketch").and_then(Value::as_str) == Some(sketch_id))
        .collect();
    if projected_origin(&entities) || origin_point_tied(&entities, &ties) {
        builder.anchor_at_origin(&mut constraints);
    }
    for mut hold in super::dof::holds(&builder.points, &builder.curves, &constraints) {
        if let Some(fields) = hold.as_object_mut() {
            fields.insert(
                "id".to_owned(),
                json!(format!("k{}", constraints.len() + 1)),
            );
        }
        constraints.push(hold);
    }
    ctx.coordinates.insert(
        sketch_id.to_owned(),
        super::chain::coordinates(&builder.points, &builder.curves, &constraints),
    );

    ctx.sketches.insert(
        sketch_id.to_owned(),
        Mapped {
            feature: id,
            normal,
            origin,
            x_dir: x,
            y_dir: y,
            points: builder
                .points
                .iter()
                .zip(&builder.positions)
                .map(|(point, at)| {
                    let id = point.get("id").and_then(Value::as_str).unwrap_or("");
                    (id.to_owned(), *at)
                })
                .collect(),
            point_displacement: builder.point_displacement,
            shapes: builder.shapes.clone(),
        },
    );
    let mut sketch = json!({
        "points": builder.points,
        "curves": builder.curves,
        "constraints": constraints,
    });
    if !builder.links.is_empty() {
        // The letters' own ids come after every id written here.
        let counter = |prefix: &str| builder.counters.get(prefix).copied().unwrap_or(0);
        if let Some(fields) = sketch.as_object_mut() {
            fields.insert("links".to_owned(), Value::Array(builder.links.clone()));
            fields.insert(
                "counters".to_owned(),
                json!({
                    "j": builder.links.len(),
                    "l": counter("l"),
                    "p": counter("p"),
                }),
            );
        }
    }
    Ok(json!({
        "id": id,
        "name": name,
        "type": "sketch",
        "suppressed": false,
        "plane": plane,
        "sketch": sketch,
    }))
}

/// Why a circle of no radius cannot be left out: a radius or diameter dimension of the sketch
/// gives it a size, so the stored zero is not what the source shows.
fn unsized_but_dimensioned(entity: &Value, ctx: &Context) -> Option<String> {
    let geometry = entity.get("geometry")?;
    if geometry.get("kind").and_then(Value::as_str) != Some("circle")
        || number(geometry.get("radius")) != Some(0.0)
    {
        return None;
    }
    let id = entity.get("id")?;
    let size = ctx
        .arena("sketch_constraints")
        .iter()
        .filter(|row| {
            row.get("sketch") == entity.get("sketch")
                && row.get("active").and_then(Value::as_bool) != Some(false)
        })
        .filter_map(|row| row.get("definition"))
        .filter(|definition| {
            matches!(
                definition.get("kind").and_then(Value::as_str),
                Some("radius" | "diameter")
            ) && definition.get("entity") == Some(id)
        })
        .filter_map(|definition| definition.get("parameter")?.as_str())
        .filter_map(|parameter| number(ctx.row("parameters", parameter)?.pointer("/value/value")))
        .find(|size| *size > 0.0)?;
    Some(format!(
        "a sketch circle has no radius, but its dimension is {size} mm; repair the circle before converting"
    ))
}

/// A sketch made by the writer rather than read from the source: SolidCraft's feature, and the
/// mapped sketch later features refer to, for `entities` (CADIR sketch entity rows, in the
/// frame `origin`, `x`, `y`) on an explicit plane.
pub(crate) fn synthesized(
    id: u64,
    name: &str,
    frame: (V3, V3, V3),
    entities: &[Value],
) -> Result<(Value, Mapped), String> {
    let (origin, x, y) = frame;
    let normal = unit(cross(x, y)).ok_or("its plane's axes are parallel")?;
    let mut builder = Builder::default();
    let mut report = Report::default();
    for entity in entities {
        builder.entity(entity, &mut report)?;
        // These curves are the caller's own, and nothing here could report a missing one.
        if !builder.no_length.is_empty() {
            return Err(NO_LENGTH.to_owned());
        }
    }
    let mapped = Mapped {
        feature: id,
        normal,
        origin,
        x_dir: x,
        y_dir: y,
        points: builder
            .points
            .iter()
            .zip(&builder.positions)
            .map(|(point, at)| {
                let id = point.get("id").and_then(Value::as_str).unwrap_or("");
                (id.to_owned(), *at)
            })
            .collect(),
        point_displacement: builder.point_displacement,
        shapes: builder.shapes.clone(),
    };
    let feature = json!({
        "id": id,
        "name": name,
        "type": "sketch",
        "suppressed": false,
        "plane": {"type": "custom", "plane": {"origin": origin, "x_dir": x, "y_dir": y}},
        "sketch": {
            "points": builder.points,
            "curves": builder.curves,
            "constraints": [],
        },
    });
    Ok((feature, mapped))
}

/// Whether a profile touching the sketch origin is tied to a point of the sketch's own there:
/// more point entities lie on it than line and arc ends do, so one is the projected origin.
fn projected_origin(entities: &[&Value]) -> bool {
    let at_origin = |p: Option<P2>| p.is_some_and(|p| distance(p, [0.0, 0.0]) <= COINCIDENT);
    let (mut points, mut ends) = (0usize, 0usize);
    for entity in entities {
        let geometry = entity.get("geometry").unwrap_or(&Value::Null);
        match geometry.get("kind").and_then(Value::as_str) {
            Some("point") => points += usize::from(at_origin(p2(geometry.get("position")))),
            Some("line") => {
                ends += usize::from(at_origin(p2(geometry.get("start"))))
                    + usize::from(at_origin(p2(geometry.get("end"))));
            }
            Some("arc") => {
                let (Some(c), Some(r), Some(a0), Some(a1)) = (
                    p2(geometry.get("center")),
                    geometry.get("radius").and_then(Value::as_f64),
                    geometry.get("start_angle").and_then(Value::as_f64),
                    geometry.get("end_angle").and_then(Value::as_f64),
                ) else {
                    continue;
                };
                for angle in [a0, a1] {
                    ends += usize::from(at_origin(Some([
                        c[0] + r * angle.cos(),
                        c[1] + r * angle.sin(),
                    ])));
                }
            }
            _ => {}
        }
    }
    ends > 0 && points > ends
}

/// Whether a point entity at the sketch origin is what two or more coincidences tie to: the
/// projected origin of a sketch whose profile touches it, which the end-point count in
/// `projected_origin` cannot tell from the profile's own points when each end has its own.
fn origin_point_tied(entities: &[&Value], constraints: &[&Value]) -> bool {
    entities.iter().any(|entity| {
        let geometry = entity.get("geometry").unwrap_or(&Value::Null);
        let at_origin = geometry.get("kind").and_then(Value::as_str) == Some("point")
            && p2(geometry.get("position")).is_some_and(|p| distance(p, [0.0, 0.0]) <= COINCIDENT);
        let Some(id) = entity
            .get("id")
            .and_then(Value::as_str)
            .filter(|_| at_origin)
        else {
            return false;
        };
        constraints
            .iter()
            .filter(|row| {
                let definition = row.get("definition").unwrap_or(&Value::Null);
                matches!(
                    definition.get("kind").and_then(Value::as_str),
                    Some("coincident" | "coincident_loci")
                ) && definition.to_string().contains(&format!("\"{id}\""))
            })
            .count()
            >= 2
    })
}

/// The origin planes, with their axes and normals in model space.
const ORIGIN_PLANES: [(&str, V3, V3, V3); 3] = [
    ("XY", [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]),
    ("XZ", [1.0, 0.0, 0.0], [0.0, 0.0, -1.0], [0.0, 1.0, 0.0]),
    ("YZ", [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
];

/// The plane of a sketch lying parallel to an origin plane at the height of a point of an
/// earlier sketch whose position the earlier sketch's dimensions set: that origin plane,
/// offset by those dimensions, so the sketch moves with them. Also the frame it then has and
/// how the source sketch's axes turn into that plane's (`[x.X, x.Y, y.X, y.Y]`; a sketch
/// drawn with its axes turned, as a face sketch often is, is written turned back). `None`
/// when the plane is not so placed or a curve could not be turned.
fn follow_plane(
    ctx: &Context,
    frame: &Frame,
    entities: &[&Value],
) -> Option<(Value, Frame, [f64; 4])> {
    let (name, xs, ys, ns) = ORIGIN_PLANES
        .into_iter()
        .find(|(_, _, _, ns)| same(frame.normal, *ns))?;
    let turn = [
        dot(frame.x, xs),
        dot(frame.x, ys),
        dot(frame.y, xs),
        dot(frame.y, ys),
    ];
    if !turn
        .iter()
        .all(|v| v.abs() <= 1e-9 || (v.abs() - 1.0).abs() <= 1e-9)
    {
        return None;
    }
    let height = dot(frame.origin, ns);
    if height.abs() <= COINCIDENT
        || dot(frame.origin, xs).abs() > COINCIDENT
        || dot(frame.origin, ys).abs() > COINCIDENT
    {
        return None;
    }
    let identity = (turn[0] - 1.0).abs() <= 1e-9 && (turn[3] - 1.0).abs() <= 1e-9;
    if !identity && !entities.iter().all(|e| turned(e, turn).is_some()) {
        return None;
    }
    let distance = earlier_height(ctx, ns, height)?;
    Some((
        json!({"type": "offset", "base": {"type": "origin", "name": name}, "distance": distance}),
        Frame {
            normal: ns,
            origin: [ns[0] * height, ns[1] * height, ns[2] * height],
            x: xs,
            y: ys,
        },
        turn,
    ))
}

/// The expression for `height` along `normal` (a principal axis) as an earlier sketch's
/// dimensions give it: a point of that sketch lies there, at a distance they set.
fn earlier_height(ctx: &Context, normal: V3, height: f64) -> Option<String> {
    let k = (0..3).find(|k| normal.get(*k).is_some_and(|n| n.abs() > 0.5))?;
    let sign = *normal.get(k)?;
    let mut sketches: Vec<(&String, &Mapped)> = ctx.sketches.iter().collect();
    sketches.sort_by_key(|(_, mapped)| std::cmp::Reverse(mapped.feature));
    for (id, mapped) in sketches {
        let Some(coordinates) = ctx.coordinates.get(id) else {
            continue;
        };
        let (cx, cy) = (*mapped.x_dir.get(k)?, *mapped.y_dir.get(k)?);
        let base = *mapped.origin.get(k)?;
        let axis = if (cx.abs() - 1.0).abs() <= 1e-9 && cy.abs() <= 1e-9 {
            0
        } else if (cy.abs() - 1.0).abs() <= 1e-9 && cx.abs() <= 1e-9 {
            1
        } else {
            continue;
        };
        let coefficient = if axis == 0 { cx } else { cy };
        for (index, (_, at)) in mapped.points.iter().enumerate() {
            let world = base + at.get(axis)? * coefficient;
            let Some(coordinate) = coordinates
                .get(index)
                .and_then(|c| c.get(axis)?.as_ref())
                .filter(|c| c.symbolic)
            else {
                continue;
            };
            if (world - height * sign).abs() > COINCIDENT {
                continue;
            }
            let term = if coefficient > 0.0 {
                coordinate.expression.clone()
            } else {
                format!("-({})", coordinate.expression)
            };
            let along = if base.abs() <= COINCIDENT {
                term
            } else {
                format!("{base} mm + ({term})")
            };
            return Some(if sign > 0.0 {
                along
            } else {
                format!("-({along})")
            });
        }
    }
    None
}

/// A source sketch entity with its coordinates in another plane's axes: `turn` is
/// `[x.X, x.Y, y.X, y.Y]`. `None` for a kind that is not turned.
fn turned(entity: &Value, turn: [f64; 4]) -> Option<Value> {
    let [a, b, c, d] = turn;
    let at = |value: Option<&Value>| -> Option<Value> {
        let [u, v] = p2(value)?;
        Some(json!({"u": a * u + c * v, "v": b * u + d * v}))
    };
    let angle =
        |theta: f64| (b * theta.cos() + d * theta.sin()).atan2(a * theta.cos() + c * theta.sin());
    let mut out = entity.clone();
    let geometry = out.get_mut("geometry")?.as_object_mut()?;
    match geometry.get("kind")?.as_str()? {
        "point" => {
            let position = at(geometry.get("position"))?;
            geometry.insert("position".to_owned(), position);
        }
        "line" => {
            let (start, end) = (at(geometry.get("start"))?, at(geometry.get("end"))?);
            geometry.insert("start".to_owned(), start);
            geometry.insert("end".to_owned(), end);
        }
        "circle" => {
            let center = at(geometry.get("center"))?;
            geometry.insert("center".to_owned(), center);
        }
        "arc" => {
            let center = at(geometry.get("center"))?;
            let start = geometry.get("start_angle")?.as_f64()?;
            let end = geometry.get("end_angle")?.as_f64()?;
            let s = angle(start);
            let e = angle(end);
            // Keep the signed interval across the seam while preserving the independently
            // transformed endpoints whenever they already describe the right interval.
            let sweep = (end - start) * (a * d - b * c).signum();
            let turns = ((s + sweep - e) / std::f64::consts::TAU).round();
            let e = if turns == 0.0 {
                e
            } else {
                e + turns * std::f64::consts::TAU
            };
            geometry.insert("center".to_owned(), center);
            geometry.insert("start_angle".to_owned(), json!(s));
            geometry.insert("end_angle".to_owned(), json!(e));
        }
        _ => return None,
    }
    Some(out)
}

/// A sketch plane in model space: its origin and unit axes.
struct Frame {
    normal: V3,
    origin: V3,
    x: V3,
    y: V3,
}

/// The SolidCraft plane of a sketch, and its frame: an origin plane when the frame is one
/// exactly, else an explicit plane with the frame's axes.
fn plane(sketch: &Value) -> Result<(Value, Frame), String> {
    let placement = sketch.get("placement").unwrap_or(&Value::Null);
    if placement.get("kind").and_then(Value::as_str) != Some("resolved") {
        return Err("its plane is not resolved".to_owned());
    }
    let frame = placement.get("frame").unwrap_or(&Value::Null);
    let origin = v3(frame.get("origin")).ok_or("its plane has no origin")?;
    crate::container::validate_numbers(&json!({"origin": origin}), "sketch plane", "").map_err(
        |_| {
            "numeric-range guard: sketch plane origin exceeds the supported length range".to_owned()
        },
    )?;
    let normal = unit(v3(frame.get("normal")).ok_or("its plane has no normal")?)
        .ok_or("its plane's normal is zero")?;
    let x = unit(v3(frame.get("u_axis")).ok_or("its plane has no u axis")?)
        .ok_or("its plane's u axis is zero")?;
    if dot(x, normal).abs() > PARALLEL.sqrt() {
        return Err("its plane's u axis is not in the plane".to_owned());
    }
    let y = unit(cross(normal, x)).ok_or("its plane's axes are parallel")?;

    let at_origin = origin.iter().all(|c| c.abs() <= COINCIDENT);
    let named = [
        ("XY", [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
        ("XZ", [1.0, 0.0, 0.0], [0.0, 0.0, -1.0]),
        ("YZ", [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]),
    ]
    .into_iter()
    .find(|(_, px, py)| same(x, *px) && same(y, *py))
    .map(|(name, _, _)| name);
    let plane = match named {
        Some(name) if at_origin => json!({"type": "origin", "name": name}),
        _ => json!({
            "type": "custom",
            "plane": {"origin": origin, "x_dir": x, "y_dir": y},
        }),
    };
    Ok((
        plane,
        Frame {
            normal,
            origin,
            x,
            y,
        },
    ))
}

// Only a Fusion sketch can carry its plane's anchor in place of its own origin. Every other
// source supplies the sketch's own model-space origin, even when it coincides with a datum
// anchor: the correction would erase its in-plane offset and move the profile.
fn source_plane_origin(id: &str, plane: Value, frame: Frame, ctx: &Context) -> (Value, Frame) {
    if id.starts_with("f3d:") {
        at_projected_origin(plane, frame, ctx)
    } else {
        (plane, frame)
    }
}

/// A Fusion sketch's coordinates start at the model origin projected onto its plane. The frame
/// of a sketch on a construction plane can carry the plane's own anchor point instead (a plane
/// offset from an origin plane whose anchor lies far along it), which moves every profile by the
/// anchor's in-plane part, so a cut through it misses its body. A frame that is exactly an
/// earlier datum plane's own anchor is put back at the projected origin; a moved sketch, whose
/// origin is its own, never matches one.
fn at_projected_origin(plane: Value, frame: Frame, ctx: &Context) -> (Value, Frame) {
    let height = dot(frame.origin, frame.normal);
    let projected = [
        frame.normal[0] * height,
        frame.normal[1] * height,
        frame.normal[2] * height,
    ];
    let anchored = frame
        .origin
        .iter()
        .zip(projected)
        .any(|(origin, projected)| (origin - projected).abs() > COINCIDENT)
        && ctx.planes.values().any(|datum| {
            dot(datum.normal, frame.normal).abs() > 1.0 - PARALLEL
                && datum
                    .origin
                    .iter()
                    .zip(frame.origin)
                    .all(|(a, b)| (a - b).abs() <= COINCIDENT)
        });
    if !anchored {
        return (plane, frame);
    }
    let named = plane.get("type").and_then(Value::as_str) == Some("origin");
    let plane = if named {
        plane
    } else {
        json!({"type": "custom", "plane": {"origin": projected, "x_dir": frame.x, "y_dir": frame.y}})
    };
    (
        plane,
        Frame {
            origin: projected,
            ..frame
        },
    )
}

/// Convert native sketch samples to model space before any emitted-plane rotation.
/// `follow_plane` may turn the written axes and coordinates together; native UV samples
/// must keep the original resolved frame when they are used for geometric ray proofs.
pub(super) fn source_points(sketch: &Value, points: &[P2]) -> Option<Vec<V3>> {
    let (_, Frame { origin, x, y, .. }) = plane(sketch).ok()?;
    Some(
        points
            .iter()
            .map(|&[u, v]| {
                let mut point = origin;
                for ((coordinate, x), y) in point.iter_mut().zip(x).zip(y) {
                    *coordinate += u * x + v * y;
                }
                point
            })
            .collect(),
    )
}

/// What to say about the solid lines a sketch lost for having no length.
fn no_length_loss(ids: &[String]) -> Option<String> {
    let named: Vec<String> = ids
        .iter()
        .take(LISTED)
        .map(|id| format!("\"{id}\""))
        .collect();
    let more = match ids.len().saturating_sub(LISTED) {
        0 => String::new(),
        more => format!(" and {more} more"),
    };
    let named = named.join(", ");
    match ids.len() {
        0 => None,
        1 => Some(format!(
            "line {named} has zero length and is left out; its two ends are one point"
        )),
        count => Some(format!(
            "{count} lines have zero length and are left out ({named}{more}); the two ends of each are one point"
        )),
    }
}

/// What a source sketch entity became.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Shape {
    /// A point, by index.
    Point(usize),
    /// A curve.
    Curve(Curve),
    /// A line of no length, or a construction arc of no sweep, that was left out: both ends are
    /// this point.
    Collapsed(usize),
    /// A construction circle of no radius that was left out: its center is this point.
    Center(usize),
}

/// A SolidCraft curve a source entity became.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Curve {
    /// Exact pieces, empty for a single curve. Aggregate endpoints belong to the whole chain.
    pub(crate) pieces: Vec<Curve>,
    /// Its index among the sketch's curves.
    pub(crate) index: usize,
    /// Its id.
    pub(crate) id: String,
    /// The SolidCraft curve family, including ellipses, splines and conics.
    pub(crate) kind: &'static str,
    /// Point indices of the source start, end and center, where it has them.
    pub(crate) start: Option<usize>,
    pub(crate) end: Option<usize>,
    pub(crate) center: Option<usize>,
}

impl Curve {
    /// All emitted ids in traversal order.
    pub(crate) fn ids(&self) -> Vec<String> {
        if self.pieces.is_empty() {
            vec![self.id.clone()]
        } else {
            self.pieces.iter().map(|piece| piece.id.clone()).collect()
        }
    }
}

/// SolidCraft sketch points and curves as they are built.
pub(crate) struct Builder {
    points: Vec<Value>,
    /// Positions of `points`, for sharing coincident ends.
    pub(crate) positions: Vec<P2>,
    /// Source endpoint records already placed, with their point index.
    endpoint_refs: Vec<(String, usize)>,
    curves: Vec<Value>,
    /// Continuity relations introduced between exact spline pieces.
    joints: Vec<Value>,
    /// Text links: SolidCraft sets the letters as outlines when it opens the sketch.
    links: Vec<Value>,
    /// The last number used per point or curve id prefix (conics use `q` to avoid constraint ids).
    counters: BTreeMap<&'static str, u64>,
    /// Largest displacement of a defining point when reusing an emitted point (mm).
    pub(crate) point_displacement: f64,
    /// What each source entity became, by its id.
    pub(crate) shapes: BTreeMap<String, Shape>,
    /// The solid lines left out because they have no length, by source id.
    no_length: Vec<String>,
    /// The model origin and the x and y directions of the sketch's plane, where it has one.
    pub(crate) frame: Option<[V3; 3]>,
    /// The fixed lines drawn to mirror about. They hold no profile to the sketch origin.
    pub(crate) axes: Vec<usize>,
}

impl Default for Builder {
    fn default() -> Self {
        Builder {
            points: vec![json!({"id": "origin", "pos": [0.0, 0.0], "fixed": true})],
            positions: vec![[0.0, 0.0]],
            endpoint_refs: Vec::new(),
            curves: Vec::new(),
            joints: Vec::new(),
            links: Vec::new(),
            counters: BTreeMap::new(),
            point_displacement: 0.0,
            shapes: BTreeMap::new(),
            no_length: Vec::new(),
            frame: None,
            axes: Vec::new(),
        }
    }
}

impl Builder {
    /// An empty sketch on the plane with this model origin and these x and y directions.
    pub(crate) fn on_plane(frame: [V3; 3]) -> Self {
        Builder {
            frame: Some(frame),
            ..Builder::default()
        }
    }

    /// The curve at `index`, as written.
    pub(crate) fn curve_json(&self, index: usize) -> Option<&Value> {
        self.curves.get(index)
    }

    fn fresh(&mut self, prefix: &'static str) -> String {
        let n = self.counters.entry(prefix).or_insert(0);
        *n = n.saturating_add(1);
        format!("{prefix}{n}")
    }

    /// The point at `pos`: the one already placed for `endpoint_ref` or at that position
    /// (never the fixed sketch origin), else a new one.
    fn point(&mut self, pos: P2, endpoint_ref: Option<&str>) -> usize {
        let by_ref = endpoint_ref.and_then(|r| {
            self.endpoint_refs
                .iter()
                .find(|(known, _)| known == r)
                .map(|(_, index)| *index)
        });
        let index = by_ref.or_else(|| {
            self.positions
                .iter()
                .enumerate()
                .skip(1)
                .map(|(index, at)| (index, distance(*at, pos)))
                .filter(|(_, away)| *away <= GAP)
                .min_by(|(_, a), (_, b)| a.total_cmp(b))
                .map(|(index, _)| index)
        });
        let index = index.unwrap_or_else(|| {
            let id = self.fresh("p");
            self.points
                .push(json!({"id": id, "pos": pos, "fixed": false}));
            self.positions.push(pos);
            self.positions.len() - 1
        });
        if let Some(&written) = self.positions.get(index) {
            self.point_displacement = self.point_displacement.max(distance(pos, written));
        }
        if let Some(r) = endpoint_ref {
            if !self.endpoint_refs.iter().any(|(known, _)| known == r) {
                self.endpoint_refs.push((r.to_owned(), index));
            }
        }
        index
    }

    /// Moves a shared point onto an arc's end: the line that meets it can follow, while an
    /// arc end off its own radius makes SolidCraft's solver shift the rest of the sketch.
    fn settle(&mut self, index: usize, pos: P2) {
        let Some(written) = self.positions.get_mut(index).filter(|_| index != 0) else {
            return;
        };
        if distance(*written, pos) <= COINCIDENT {
            return;
        }
        *written = pos;
        if let Some(point) = self.points.get_mut(index).and_then(Value::as_object_mut) {
            point.insert("pos".to_owned(), json!(pos));
        }
    }

    /// A new point at `pos`, never shared with another curve's.
    pub(crate) fn own_point(&mut self, pos: P2) -> usize {
        let id = self.fresh("p");
        self.points
            .push(json!({"id": id, "pos": pos, "fixed": false}));
        self.positions.push(pos);
        self.positions.len() - 1
    }

    /// Adds a curve, recording it as the one the source `entity` became. Its start, end and
    /// center are the `a`, `b` and `c` points of `kind`.
    pub(crate) fn curve(
        &mut self,
        entity: Option<&str>,
        prefix: &'static str,
        construction: bool,
        kind: Value,
        extra: &[(&str, Value)],
    ) {
        let id = self.fresh(prefix);
        if let Some(entity) = entity {
            let point = |key: &str| {
                kind.get(key)
                    .and_then(Value::as_u64)
                    .and_then(|i| usize::try_from(i).ok())
            };
            let curve = Curve {
                pieces: Vec::new(),
                index: self.curves.len(),
                id: id.clone(),
                kind: match kind.get("type").and_then(Value::as_str) {
                    Some("line") => "line",
                    Some("circle") => "circle",
                    Some("arc") => "arc",
                    Some("ellipse") => "ellipse",
                    Some("spline") => "spline",
                    Some("conic") => "conic",
                    _ => "",
                },
                start: point("a"),
                end: point("b"),
                center: point("c"),
            };
            self.shapes.insert(entity.to_owned(), Shape::Curve(curve));
        }
        let mut curve = json!({"id": id, "construction": construction});
        if let (Some(fields), Some(kind)) = (curve.as_object_mut(), kind.as_object()) {
            fields.extend(kind.clone());
            for (key, value) in extra {
                fields.insert((*key).to_owned(), value.clone());
            }
        }
        self.curves.push(curve);
    }

    /// Pins a sketch that nothing anchors to the origin its geometry touches. A source sketch
    /// is solved in place, so a profile that meets the sketch origin is tied to it there; the
    /// tie is a projected origin point that is not carried over, and without it a dimension
    /// edit slides the whole profile sideways (across a revolve axis, say). Only a sketch with
    /// no fixed point or curve, no reference line and no constraint on the origin gains the
    /// tie, to the first point lying exactly on it.
    pub(crate) fn anchor_at_origin(&self, constraints: &mut Vec<Value>) {
        let fixed = self
            .points
            .iter()
            .skip(1)
            .any(|p| p.get("fixed").and_then(Value::as_bool) == Some(true))
            || self.curves.iter().enumerate().any(|(index, c)| {
                !self.axes.contains(&index)
                    && (c.get("fixed").and_then(Value::as_bool) == Some(true)
                        || c.get("infinite").and_then(Value::as_bool) == Some(true))
            });
        let on_origin = constraints.iter().any(|c| {
            ["p", "q"]
                .iter()
                .any(|key| c.get(key).and_then(Value::as_u64) == Some(0))
                || c.get("type").and_then(Value::as_str) == Some("fix")
        });
        if fixed || on_origin {
            return;
        }
        let Some(point) = self
            .positions
            .iter()
            .enumerate()
            .skip(1)
            .find(|(_, at)| distance(**at, [0.0, 0.0]) <= COINCIDENT)
            .map(|(index, _)| index)
        else {
            return;
        };
        constraints.push(json!({
            "id": format!("k{}", constraints.len() + 1),
            "type": "coincident",
            "p": point,
            "q": 0,
        }));
    }

    /// Locks a complete curve, including its independent radius or conic shape.
    pub(crate) fn fix_curve(&mut self, index: usize) -> Option<()> {
        self.curves
            .get_mut(index)?
            .as_object_mut()?
            .insert("fixed".to_owned(), json!(true));
        Some(())
    }

    /// The index a newly appended helper curve will have.
    pub(crate) fn curve_count(&self) -> usize {
        self.curves.len()
    }

    /// Leaves out the construction `kind` entity `id` whose ends are both `point`, and says so.
    /// A constraint on one of its ends moves to `point`; any other constraint on it is dropped
    /// with its own loss.
    fn collapse(&mut self, id: &str, point: usize, kind: &str, report: &mut Report) {
        self.shapes.insert(id.to_owned(), Shape::Collapsed(point));
        report.push(
            Severity::Degraded,
            "sketch",
            format!(
                "construction {kind} \"{id}\" has zero length and is left out; constraints on its ends use the point where it sits"
            ),
        );
    }

    /// Adds one CADIR sketch entity.
    pub(crate) fn entity(&mut self, entity: &Value, report: &mut Report) -> Result<(), String> {
        let construction = entity
            .get("construction")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let refs: Vec<&str> = entity
            .get("endpoint_refs")
            .and_then(Value::as_array)
            .map(|refs| refs.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        let source = entity.get("id").and_then(Value::as_str);
        if let Some(id) = source {
            if self.shapes.contains_key(id) {
                return Err(format!(
                    "sketch entity \"{id}\" occurs more than once; resolve its duplicate identity before converting"
                ));
            }
        }
        let geometry = entity.get("geometry").unwrap_or(&Value::Null);
        let kind = geometry
            .get("kind")
            .and_then(Value::as_str)
            .unwrap_or("unknown");
        let bad = || format!("its {kind} sketch curve is malformed");
        match kind {
            "point" => {
                let at = p2(geometry.get("position")).ok_or_else(bad)?;
                let index = self.point(at, refs.first().copied());
                if let Some(source) = source {
                    self.shapes.insert(source.to_owned(), Shape::Point(index));
                }
            }
            "line" => {
                let start = p2(geometry.get("start")).ok_or_else(bad)?;
                let end = p2(geometry.get("end")).ok_or_else(bad)?;
                let a = self.point(start, refs.first().copied());
                let b = self.point(end, refs.get(1).copied());
                if a == b {
                    let id = source.ok_or(NO_LENGTH)?;
                    if construction {
                        self.collapse(id, a, "line", report);
                    } else if distance(start, end) <= GAP {
                        // The caller, which knows the sketch's name, reports it.
                        self.shapes.insert(id.to_owned(), Shape::Collapsed(a));
                        self.no_length.push(id.to_owned());
                    } else {
                        // Its ends share a point record but lie apart.
                        return Err(NO_LENGTH.to_owned());
                    }
                    return Ok(());
                }
                self.curve(
                    source,
                    "l",
                    construction,
                    json!({"type": "line", "a": a, "b": b}),
                    &[],
                );
            }
            "reference_line" => {
                // Infinite reference geometry is retained as a construction carrier,
                // including for driven dimensions. It was never profile geometry.
                let origin = p2(geometry.get("origin")).ok_or_else(bad)?;
                let direction = p2(geometry.get("direction")).ok_or_else(bad)?;
                let length = direction[0].hypot(direction[1]);
                if length <= PARALLEL {
                    return Err(bad());
                }
                let along = [
                    origin[0] + direction[0] / length,
                    origin[1] + direction[1] / length,
                ];
                let a = self.point(origin, None);
                let b = self.point(along, None);
                self.curve(
                    source,
                    "l",
                    true,
                    json!({"type": "line", "a": a, "b": b}),
                    &[("infinite", json!(true))],
                );
            }
            "circle" => {
                let center = p2(geometry.get("center")).ok_or_else(bad)?;
                let radius = number(geometry.get("radius")).ok_or_else(bad)?;
                if let Some(id) = source.filter(|_| construction && radius == 0.0) {
                    let c = self.point(center, None);
                    self.shapes.insert(id.to_owned(), Shape::Center(c));
                    report.push(
                        Severity::Degraded,
                        "sketch",
                        format!(
                            "construction circle \"{id}\" has zero radius and is left out; constraints on its center use the point where it sits"
                        ),
                    );
                    return Ok(());
                }
                if radius <= 0.0 {
                    return Err("a sketch circle has no positive radius; repair the circle before converting".to_owned());
                }
                let c = self.point(center, None);
                self.curve(
                    source,
                    "c",
                    construction,
                    json!({"type": "circle", "c": c, "r": radius}),
                    &[],
                );
            }
            "arc" => {
                let center = p2(geometry.get("center")).ok_or_else(bad)?;
                let radius = number(geometry.get("radius")).ok_or_else(bad)?;
                let start = number(geometry.get("start_angle")).ok_or_else(bad)?;
                let end = number(geometry.get("end_angle")).ok_or_else(bad)?;
                let sweep = (end - start).abs();
                if construction && radius > 0.0 && sweep <= PARALLEL {
                    if let Some(id) = source {
                        let here = [
                            center[0] + radius * start.cos(),
                            center[1] + radius * start.sin(),
                        ];
                        let a = self.point(here, refs.first().copied());
                        self.point(here, refs.get(1).copied());
                        self.collapse(id, a, "arc", report);
                        return Ok(());
                    }
                }
                if radius <= 0.0 || sweep <= PARALLEL || sweep >= std::f64::consts::TAU {
                    return Err("a sketch arc has a nonpositive radius, zero sweep, or at least one full turn; this arc is not supported yet, use a circle for a full turn".to_owned());
                }
                let at = |angle: f64| {
                    [
                        center[0] + radius * angle.cos(),
                        center[1] + radius * angle.sin(),
                    ]
                };
                let c = self.point(center, None);
                let a = self.point(at(start), refs.first().copied());
                let b = self.point(at(end), refs.get(1).copied());
                self.settle(a, at(start));
                self.settle(b, at(end));
                self.curve(
                    source,
                    "a",
                    construction,
                    json!({"type": "arc", "c": c, "a": a, "b": b}),
                    &[],
                );
                // CADIR angles retain their signed sweep in sketch coordinates. SolidCraft
                // arcs always run CCW from a to b. Reverse only the emitted endpoints:
                // source endpoint references and constraint loci still name the original ends.
                if end < start {
                    if let Some(fields) = self.curves.last_mut().and_then(Value::as_object_mut) {
                        fields.insert("a".to_owned(), json!(b));
                        fields.insert("b".to_owned(), json!(a));
                    }
                }
            }
            "nurbs" if rational_conic(geometry.get("curve")).is_some() => {
                let (start, apex, end, rho) = rational_conic(geometry.get("curve"))
                    .ok_or("its rational quadratic cannot be expressed by a SolidCraft conic")?;
                let a = self.point(start, refs.first().copied());
                let b = self.point(end, refs.get(1).copied());
                let apex = self.own_point(apex);
                self.curve(
                    source,
                    "q",
                    construction,
                    json!({"type": "conic", "a": a, "b": b, "apex": apex, "rho": rho}),
                    &[],
                );
            }
            "nurbs" => match spline(geometry.get("curve")) {
                Ok(Spline {
                    degree,
                    pieces,
                    smooth,
                }) => {
                    let mut chain = Vec::new();
                    let mut previous_end = None;
                    let count = pieces.len();
                    for (piece_index, poles) in pieces.iter().enumerate() {
                        let last = poles.len().saturating_sub(1);
                        let points: Vec<usize> = poles
                            .iter()
                            .enumerate()
                            .map(|(i, pole)| {
                                if i == 0 {
                                    previous_end
                                        .unwrap_or_else(|| self.point(*pole, refs.first().copied()))
                                } else if i == last {
                                    if piece_index + 1 == count {
                                        self.point(*pole, refs.get(1).copied())
                                    } else {
                                        self.own_point(*pole)
                                    }
                                } else {
                                    self.own_point(*pole)
                                }
                            })
                            .collect();
                        self.curve(source, "s", construction,
                            json!({"type": "spline", "pts": points, "control": true, "degree": degree}), &[]);
                        previous_end = points.last().copied();
                        if let Some(Shape::Curve(curve)) =
                            source.and_then(|id| self.shapes.get_mut(id))
                        {
                            curve.start = points.first().copied();
                            curve.end = previous_end;
                            chain.push(curve.clone());
                        }
                        if piece_index > 0 {
                            let before = pieces
                                .get(piece_index - 1)
                                .ok_or("its spline piece is missing")?;
                            let tangent = before.iter().rev().take(2).copied().collect::<Vec<_>>();
                            if let (Some(&end), Some(&a), Some(&start), Some(&b)) =
                                (tangent.first(), tangent.get(1), poles.first(), poles.get(1))
                            {
                                let u = [end[0] - a[0], end[1] - a[1]];
                                let v = [b[0] - start[0], b[1] - start[1]];
                                let scale = u[0].hypot(u[1]) * v[0].hypot(v[1]);
                                if smooth.get(piece_index - 1).copied().unwrap_or(false)
                                    || scale > 0.0
                                        && (u[0] * v[1] - u[1] * v[0]).abs() <= 1e-12 * scale
                                        && u[0] * v[0] + u[1] * v[1] > 0.0
                                {
                                    let index = self.curves.len() - 1;
                                    self.joints.push(
                                        json!({"type": "tangent", "a": index - 1, "b": index}),
                                    );
                                }
                            }
                        }
                    }
                    if chain.len() > 1 {
                        let mut whole = chain.first().cloned().ok_or("its spline has no pieces")?;
                        whole.kind = "compound_spline";
                        whole.end = chain.last().and_then(|piece| piece.end);
                        whole.pieces = chain;
                        if let Some(source) = source {
                            self.shapes.insert(source.to_owned(), Shape::Curve(whole));
                        }
                    }
                }
                Err(why) if construction => report.push(
                    Severity::Degraded,
                    "sketch",
                    format!("a construction spline is not carried: {why}"),
                ),
                Err(why) => return Err(why),
            },
            "ellipse" if geometry.get("bounds").is_none_or(Value::is_null) => {
                let center = p2(geometry.get("center")).ok_or_else(bad)?;
                let angle = number(geometry.get("major_angle")).ok_or_else(bad)?;
                let major = number(geometry.get("major_radius")).ok_or_else(bad)?;
                let minor = number(geometry.get("minor_radius")).ok_or_else(bad)?;
                if !(major > 0.0 && minor > 0.0) {
                    return Err(bad());
                }
                let end = [
                    center[0] + major * angle.cos(),
                    center[1] + major * angle.sin(),
                ];
                let c = self.point(center, None);
                let m = self.point(end, None);
                self.curve(
                    source,
                    "e",
                    construction,
                    json!({"type": "ellipse", "c": c, "m": m, "r": minor}),
                    &[],
                );
            }
            "ellipse"
                if geometry
                    .get("bounds")
                    .and_then(Value::as_array)
                    .is_some_and(|bounds| {
                        number(bounds.first())
                            .zip(number(bounds.get(1)))
                            .is_some_and(|(a, b)| (b - a).abs() >= std::f64::consts::PI - PARALLEL)
                    }) =>
            {
                let bounds = geometry
                    .get("bounds")
                    .and_then(Value::as_array)
                    .ok_or_else(bad)?;
                let first = number(bounds.first()).ok_or_else(bad)?;
                let last = number(bounds.get(1)).ok_or_else(bad)?;
                let span = last - first;
                if span.abs() > std::f64::consts::TAU + PARALLEL {
                    let why = "an elliptical arc spanning more than one turn is not supported yet";
                    if construction {
                        report.push(Severity::Degraded, "sketch", why);
                        return Ok(());
                    }
                    return Err(why.to_owned());
                }
                // Keep every exact piece under the source curve's identity so a region
                // selects the whole arc, rather than just its first conic.
                let count = 4usize;
                let index = self.curves.len();
                let mut ends = None;
                let mut id = String::new();
                let mut pieces = Vec::with_capacity(count);
                for piece in 0..count {
                    let start = first + span * piece as f64 / count as f64;
                    let end = first + span * (piece + 1) as f64 / count as f64;
                    let mut part = geometry.clone();
                    part.as_object_mut()
                        .ok_or_else(bad)?
                        .insert("bounds".to_owned(), json!([start, end]));
                    let (start, apex, end, rho) = conic(&part)?;
                    let a = self.point(
                        start,
                        if piece == 0 {
                            refs.first().copied()
                        } else {
                            None
                        },
                    );
                    let b = self.point(
                        end,
                        if piece + 1 == count {
                            refs.get(1).copied()
                        } else {
                            None
                        },
                    );
                    let apex = self.own_point(apex);
                    self.curve(
                        None,
                        "q",
                        construction,
                        json!({"type": "conic", "a": a, "b": b, "apex": apex, "rho": rho}),
                        &[],
                    );
                    let piece_index = self.curves.len().saturating_sub(1);
                    let piece_id = self
                        .curves
                        .get(piece_index)
                        .and_then(|c| c.get("id"))
                        .and_then(Value::as_str)
                        .ok_or_else(bad)?
                        .to_owned();
                    pieces.push(Curve {
                        pieces: Vec::new(),
                        index: piece_index,
                        id: piece_id,
                        kind: "conic",
                        start: Some(a),
                        end: Some(b),
                        center: None,
                    });
                    if piece == 0 {
                        id = self
                            .curves
                            .get(index)
                            .and_then(|curve| curve.get("id"))
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_owned();
                        ends = Some((a, b));
                    } else if let Some((_, end)) = &mut ends {
                        *end = b;
                    }
                }
                let center = self.point(p2(geometry.get("center")).ok_or_else(bad)?, None);
                if let (Some(source), Some((start, end))) = (source, ends) {
                    self.shapes.insert(
                        source.to_owned(),
                        Shape::Curve(Curve {
                            pieces,
                            index,
                            id,
                            kind: "compound_conic",
                            start: Some(start),
                            end: Some(end),
                            center: Some(center),
                        }),
                    );
                }
            }
            "ellipse" | "hyperbola" | "parabola" => match conic(geometry) {
                Ok((start, apex, end, rho)) => {
                    let a = self.point(start, refs.first().copied());
                    let b = self.point(end, refs.get(1).copied());
                    let apex = self.own_point(apex);
                    self.curve(
                        source,
                        "q",
                        construction,
                        json!({"type": "conic", "a": a, "b": b, "apex": apex, "rho": rho}),
                        &[],
                    );
                }
                Err(why) if construction => report.push(
                    Severity::Degraded,
                    "sketch",
                    format!("a construction {kind} is not carried: {why}"),
                ),
                Err(why) => return Err(why),
            },
            "text" => {
                if let Some(mut link) = text_link(geometry, report)? {
                    if let Some(fields) = link.as_object_mut() {
                        fields.insert("id".to_owned(), json!(format!("j{}", self.links.len() + 1)));
                    }
                    if construction {
                        report.push(
                            Severity::Degraded,
                            "sketch",
                            "a construction sketch text is written as solid text".to_owned(),
                        );
                    }
                    self.links.push(link);
                }
            }
            "external_reference" | "native" => {
                let why = match kind {
                    "external_reference" => {
                        "an external sketch reference has no solved sketch-space geometry"
                    }
                    _ => "source-native sketch geometry has no resolved neutral curve",
                };
                if construction {
                    report.push(
                        Severity::Degraded,
                        "sketch",
                        format!("a construction entity is not carried: {why}"),
                    );
                } else {
                    return Err(why.to_owned());
                }
            }
            other if construction => report.push(
                Severity::Degraded,
                "sketch",
                format!("a construction {other} curve is not carried"),
            ),
            other => return Err(format!("{other} sketch curves are not mapped yet")),
        }
        Ok(())
    }
}

/// A SolidCraft text link for a source sketch text, reporting what it cannot state.
///
/// SolidCraft sets the letters when it opens the sketch, from the text, the font, the height
/// (the capital height), the baseline start, the angle and the alignment. The source's
/// width scaling and a medium weight have no counterpart.
fn text_link(geometry: &Value, report: &mut Report) -> Result<Option<Value>, String> {
    let bad = || "its text sketch curve is malformed".to_owned();
    let text = geometry
        .get("text")
        .and_then(Value::as_str)
        .ok_or_else(bad)?;
    let height = number(geometry.get("height"))
        .filter(|height| *height > 0.0)
        .ok_or_else(bad)?;
    // A text laid out by references (along a curve, say) carries no placement of its own.
    let Some(placement) = geometry.get("placement").filter(|value| !value.is_null()) else {
        report.push(
            Severity::Degraded,
            "sketch",
            "a sketch text has no stored placement (it follows a reference the reader does not \
             resolve), so it is left out"
                .to_owned(),
        );
        return Ok(None);
    };
    let at = p2(placement.get("anchor")).ok_or_else(bad)?;
    let angle = number(placement.get("rotation")).unwrap_or(0.0);
    let mut style = serde_json::Map::new();
    let mut notes: Vec<&str> = Vec::new();
    match number(geometry.get("font_weight")) {
        Some(weight) if weight >= 700.0 => {
            style.insert("bold".to_owned(), json!(true));
        }
        Some(weight) if weight > 450.0 => {
            notes.push("a medium weight is set in the regular weight");
        }
        _ => {}
    }
    if geometry.get("italic").and_then(Value::as_bool) == Some(true) {
        style.insert("italic".to_owned(), json!(true));
    }
    let kind_of = |key: &str| {
        geometry
            .get(key)
            .filter(|value| !value.is_null())
            .map(|value| value.get("kind").and_then(Value::as_str))
    };
    match kind_of("horizontal_alignment") {
        Some(Some(kind @ ("left" | "center" | "right"))) => {
            style.insert("align".to_owned(), json!(kind));
        }
        Some(_) => {
            notes.push("a source horizontal alignment with no neutral meaning is set from the left")
        }
        None => {}
    }
    match kind_of("vertical_alignment") {
        Some(Some(kind @ ("top" | "middle" | "bottom"))) => {
            if kind != "middle" {
                notes.push(
                    "the source's top or bottom anchoring is set at the capitals' top or the \
                     descenders' bottom, which can differ from the source's font box",
                );
            }
            style.insert("vertical_align".to_owned(), json!(kind));
        }
        Some(_) => {
            notes.push("a source vertical alignment with no neutral meaning is set on the baseline")
        }
        None => {}
    }
    if let Some(factor) = number(geometry.get("width_factor")) {
        if (factor - 1.0).abs() > 1e-9 {
            notes.push(
                "the source's width scaling is not carried; the letters keep their natural width",
            );
        }
    }
    for note in notes {
        report.push(Severity::Degraded, "sketch", format!("sketch text: {note}"));
    }
    let mut source = json!({
        "type": "text",
        "text": text,
        "at": at,
        "height": height,
        "angle": angle,
    });
    if let Some(font) = geometry
        .get("font_family")
        .and_then(Value::as_str)
        .filter(|font| !font.trim().is_empty())
    {
        if let Some(fields) = source.as_object_mut() {
            fields.insert("font".to_owned(), json!(font));
        }
    }
    if !style.is_empty() {
        if let Some(fields) = source.as_object_mut() {
            fields.insert("style".to_owned(), Value::Object(style));
        }
    }
    Ok(Some(json!({"kind": "text", "source": source})))
}

/// A single rational quadratic Bézier has the same locus after normalizing its
/// endpoint weights to one. Other weighted splines need knots or weights that
/// SolidCraft's control spline does not store.
fn rational_conic(curve: Option<&Value>) -> Option<(P2, P2, P2, f64)> {
    let curve = curve?;
    if curve.get("degree")?.as_u64()? != 2 || curve.get("periodic")?.as_bool()? {
        return None;
    }
    let knots = curve.get("knots")?.as_array()?;
    if knots.len() != 6 {
        return None;
    }
    let first = number(knots.first())?;
    let last = number(knots.last())?;
    if last <= first
        || !knots.iter().take(3).all(|k| number(Some(k)) == Some(first))
        || !knots.iter().skip(3).all(|k| number(Some(k)) == Some(last))
    {
        return None;
    }
    let poles = curve.get("poles")?;
    if poles.get("kind")?.as_str()? != "rational" {
        return None;
    }
    let points = poles.get("points")?.as_array()?;
    if points.len() != 3 {
        return None;
    }
    let [a, apex, b] = [points.first()?, points.get(1)?, points.get(2)?];
    let [w0, w1, w2] = [
        number(a.get("weight"))?,
        number(apex.get("weight"))?,
        number(b.get("weight"))?,
    ];
    if w0.signum() != w1.signum() || w0.signum() != w2.signum() {
        return None;
    }
    let weight = (w1.abs() / w0.abs().sqrt()) / w2.abs().sqrt();
    let rho = weight / (1.0 + weight);
    if !(1e-6..1.0 - 1e-6).contains(&rho) || rho == 1e-6 {
        return None;
    }
    Some((
        p2(a.get("point"))?,
        p2(apex.get("point"))?,
        p2(b.get("point"))?,
        rho,
    ))
}

/// A bounded analytic conic as a rational quadratic Bézier. The middle pole is
/// the intersection of the endpoint tangents; its weight determines SolidCraft's rho.
fn conic(geometry: &Value) -> Result<(P2, P2, P2, f64), String> {
    let kind = geometry.get("kind").and_then(Value::as_str).unwrap_or("");
    let bounds = geometry
        .get("bounds")
        .and_then(Value::as_array)
        .ok_or_else(|| {
            format!("an unbounded {kind} cannot be expressed by SolidCraft's bounded conic")
        })?;
    let first = number(bounds.first()).ok_or("its conic has no start parameter")?;
    let last = number(bounds.get(1)).ok_or("its conic has no end parameter")?;
    let middle = first * 0.5 + last * 0.5;
    let half = (last - first) * 0.5;
    if !half.is_finite() || half.abs() <= PARALLEL {
        return Err("its conic parameter span is zero or too large".to_owned());
    }
    let (origin, angle, start, apex, end, weight) = if kind == "parabola" {
        let origin = p2(geometry.get("vertex")).ok_or("its parabola has no vertex")?;
        let angle = number(geometry.get("axis_angle")).ok_or("its parabola has no axis angle")?;
        let focal = number(geometry.get("focal_length"))
            .filter(|f| *f > 0.0)
            .ok_or("its parabola has no positive focal length")?;
        let at = |y: f64| [y * y / (4.0 * focal), y];
        (
            origin,
            angle,
            at(first),
            [first * last / (4.0 * focal), middle],
            at(last),
            1.0,
        )
    } else {
        let origin = p2(geometry.get("center")).ok_or("its conic has no center")?;
        let angle = number(geometry.get("major_angle")).ok_or("its conic has no major angle")?;
        let major = number(geometry.get("major_radius")).ok_or("its conic has no major radius")?;
        let minor = number(geometry.get("minor_radius")).ok_or("its conic has no minor radius")?;
        if kind == "ellipse" {
            if half.abs() >= std::f64::consts::FRAC_PI_2 - PARALLEL {
                return Err("an elliptical arc spanning 180 degrees or more is not supported yet: it needs multiple SolidCraft conics".to_owned());
            }
            let weight = half.cos();
            let at = |t: f64| [major * t.cos(), minor * t.sin()];
            (
                origin,
                angle,
                at(first),
                [major * middle.cos() / weight, minor * middle.sin() / weight],
                at(last),
                weight,
            )
        } else {
            let weight = half.cosh();
            let at = |t: f64| [major * t.cosh(), minor * t.sinh()];
            (
                origin,
                angle,
                at(first),
                [
                    major * middle.cosh() / weight,
                    minor * middle.sinh() / weight,
                ],
                at(last),
                weight,
            )
        }
    };
    let rho = weight / (1.0 + weight);
    let transform = |[x, y]: P2| {
        [
            origin[0] + x * angle.cos() - y * angle.sin(),
            origin[1] + x * angle.sin() + y * angle.cos(),
        ]
    };
    let points = [transform(start), transform(apex), transform(end)];
    if !points
        .iter()
        .flatten()
        .all(|v| v.is_finite() && v.abs() < 1e9)
        || !(1e-6..1.0 - 1e-6).contains(&rho)
        || rho == 1e-6
    {
        return Err("its conic exceeds SolidCraft's finite point or rho range".to_owned());
    }
    let [start, apex, end] = points;
    Ok((start, apex, end, rho))
}

/// SolidCraft's highest spline degree.
const MAX_DEGREE: u64 = 9;

/// SolidCraft's most spline points.
const MAX_POLES: usize = 500;

/// How far apart (relative to the knot span) knots may be and still be evenly spaced.
const EVEN: f64 = 1e-9;

/// Exact target geometry and the source's continuity at the inserted joints.
#[derive(Debug)]
pub(super) struct Spline {
    degree: u64,
    pub(super) pieces: Vec<Vec<P2>>,
    smooth: Vec<bool>,
}

/// A CADIR spline as one uniform control spline or exact Bézier pieces. Periodic
/// and unclamped curves are clamped first; nonuniform knots are inserted to full degree multiplicity.
fn spline(curve: Option<&Value>) -> Result<Spline, String> {
    spline_parts(curve, false)
}

pub(super) fn spline_parts(curve: Option<&Value>, bezier: bool) -> Result<Spline, String> {
    let curve = curve.ok_or("its spline is malformed")?;
    let periodic = curve.get("periodic").and_then(Value::as_bool) == Some(true);
    let poles = curve.get("poles").ok_or("its spline is malformed")?;
    let rows = poles
        .get("points")
        .and_then(Value::as_array)
        .ok_or("its spline is malformed")?;
    if rows.len() > MAX_POLES {
        return Err("its spline has more than SolidCraft's 500 control points".to_owned());
    }
    let rational = poles.get("kind").and_then(Value::as_str) == Some("rational");
    if rational {
        let first = rows
            .first()
            .and_then(|p| number(p.get("weight")))
            .filter(|w| *w != 0.0)
            .ok_or("its spline has no nonzero weight")?;
        if !rows.iter().all(|p| number(p.get("weight")) == Some(first)) {
            if periodic {
                return Err("weighted periodic splines are not supported yet: SolidCraft control splines have no weights".to_owned());
            }
            return Err("weighted splines other than a positive-weight quadratic Bézier are not supported yet: SolidCraft control splines have no weights".to_owned());
        }
    }
    let mut points: Vec<P2> = rows
        .iter()
        .map(|p| p2(if rational { p.get("point") } else { Some(p) }))
        .collect::<Option<_>>()
        .ok_or("its spline is malformed")?;
    let degree = curve
        .get("degree")
        .and_then(Value::as_u64)
        .filter(|d| (1..=MAX_DEGREE).contains(d))
        .ok_or("its spline degree is out of SolidCraft's range")?;
    let order = usize::try_from(degree).map_err(|_| "its spline degree is malformed")? + 1;
    if points.len() < order || points.len() > MAX_POLES {
        return Err("its spline has too few or too many control points".to_owned());
    }
    let knot_values = curve
        .get("knots")
        .and_then(Value::as_array)
        .ok_or("its spline is malformed")?;
    if knot_values.len() != points.len() + order {
        return Err("its spline's knots do not fit its control points".to_owned());
    }
    let mut knots: Vec<f64> = knot_values
        .iter()
        .map(Value::as_f64)
        .collect::<Option<_>>()
        .ok_or("its spline is malformed")?;
    let exact = knots.iter().take(order).all(|k| Some(k) == knots.first())
        && knots
            .iter()
            .rev()
            .take(order)
            .all(|k| Some(k) == knots.last());
    // End knots that differ only by rounding already read as clamped: an evenly spaced spline
    // of that kind stays as it has always been written. Exact pieces need exact end knots.
    let unclamped = !exact && (bezier || !uniform(&knots, order, EVEN));
    if periodic || unclamped {
        (knots, points) = clamp_spline_domain(order - 1, knots, points)
            .ok_or("its spline cannot be clamped on its active knot domain")?;
        if points.len() > MAX_POLES {
            return Err(
                "clamping its spline needs more than SolidCraft's 500 control points".to_owned(),
            );
        }
    }
    let (Some(&first), Some(&last)) = (knots.first(), knots.last()) else {
        return Err("its spline is malformed".to_owned());
    };
    let span = last - first;
    if !span.is_finite() {
        return Err("its spline knot span is not finite".to_owned());
    }
    let inner: Vec<f64> = knots
        .get(order..knots.len() - order)
        .unwrap_or_default()
        .to_vec();
    // Exact clamping must not round nearly uniform source knots into shape.
    let tolerance = if periodic || unclamped {
        8.0 * f64::EPSILON
    } else {
        EVEN
    };
    if knots.iter().any(|k| !k.is_finite()) || knots.windows(2).any(|w| w.first() > w.get(1)) {
        return Err("its spline knots are not finite and nondecreasing".to_owned());
    }
    if !bezier && uniform(&knots, order, tolerance) {
        return Ok(Spline {
            degree,
            pieces: vec![points],
            smooth: Vec::new(),
        });
    }
    // Decomposition requires actual clamping, without rounding endpoint knots.
    if !span.is_finite()
        || span <= 0.0
        || !knots.iter().take(order).all(|k| *k == first)
        || !knots.iter().rev().take(order).all(|k| *k == last)
    {
        return Err("its spline is not clamped; this knot layout is not supported yet".to_owned());
    }
    let mut interior = Vec::new();
    for knot in inner {
        if knot <= first || knot >= last {
            return Err("its spline interior knots are outside its active domain".to_owned());
        }
        if interior.last().is_none_or(|(value, _)| *value != knot) {
            interior.push((knot, 1usize));
        } else if let Some((_, count)) = interior.last_mut() {
            *count += 1;
        }
    }
    if interior.len() + 1 > 200 {
        return Err(
            "its spline needs more than 200 exact pieces; this is not supported yet".to_owned(),
        );
    }
    let degree_usize = order - 1;
    let smooth = interior
        .iter()
        .map(|(_, multiplicity)| *multiplicity < degree_usize)
        .collect();
    for (knot, multiplicity) in interior {
        if multiplicity > degree_usize {
            return Err("disconnected spline pieces are not supported yet".to_owned());
        }
        for _ in multiplicity..degree_usize {
            insert_spline_knot(degree_usize, &mut knots, &mut points, knot)
                .ok_or("its spline cannot be split by exact knot insertion")?;
        }
    }
    let pieces = points
        .windows(order)
        .step_by(degree_usize)
        .map(<[P2]>::to_vec)
        .collect();
    Ok(Spline {
        degree,
        pieces,
        smooth,
    })
}

/// Whether `knots` are clamped (within `EVEN` of their span) and evenly spaced (within
/// `tolerance` of it), for a spline of `order` poles a span.
fn uniform(knots: &[f64], order: usize, tolerance: f64) -> bool {
    let (Some(&first), Some(&last)) = (knots.first(), knots.last()) else {
        return false;
    };
    let span = last - first;
    let inner = knots
        .len()
        .checked_sub(order)
        .and_then(|end| knots.get(order..end))
        .unwrap_or_default();
    let pieces = inner.len() + 1;
    span > 0.0
        && knots
            .iter()
            .take(order)
            .all(|k| (k - first).abs() <= EVEN * span)
        && knots
            .iter()
            .rev()
            .take(order)
            .all(|k| (k - last).abs() <= EVEN * span)
        && inner.iter().enumerate().all(|(i, k)| {
            let want = first + span * (i + 1) as f64 / pieces as f64;
            (k - want).abs() <= tolerance * span
        })
}

/// Nesting-only polyline. Each Bézier span lies in its control hull; the
/// maximum pole distance to its chord bounds the entire span's chord error.
/// Subdivision preserves the curve and makes this bound tighter.
pub(super) fn spline_boundary(curve: Option<&Value>) -> Option<(Vec<P2>, f64)> {
    let (points, _, error) = spline_chords(curve, SPLINE_CHORD)?;
    Some((points, error + 2.0 * COINCIDENT))
}

/// How far the chords of [`spline_boundary`] may lie from the spline.
pub(super) const SPLINE_CHORD: f64 = 1e-4;

/// The part of a spline one trimmed boundary use covers, as chords within `tolerance` of it,
/// and poles whose convex hull contains it.
pub(super) fn spline_part(
    curve: Option<&Value>,
    from: f64,
    to: f64,
    tolerance: f64,
) -> Option<(Vec<P2>, Vec<P2>)> {
    let part = dutchman_core::spline::restricted(curve?, from, to)?;
    let (points, hull, _) = spline_chords(Some(&part), tolerance)?;
    Some((points, hull))
}

/// Chords, the poles of the pieces they span, and the largest distance of a pole from its chord.
fn spline_chords(curve: Option<&Value>, tolerance: f64) -> Option<(Vec<P2>, Vec<P2>, f64)> {
    let converted = spline_parts(curve, true).ok()?;
    let mut pending: Vec<_> = converted.pieces.into_iter().rev().map(|p| (p, 0)).collect();
    let mut out = Vec::new();
    let mut hull = Vec::new();
    let mut error = 0.0_f64;
    while let Some((poles, depth)) = pending.pop() {
        let a = *poles.first()?;
        let b = *poles.last()?;
        let dx = b[0] - a[0];
        let dy = b[1] - a[1];
        let length2 = dx * dx + dy * dy;
        let bound = poles
            .iter()
            .map(|p| {
                let t = if length2 > 0.0 {
                    (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / length2).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                distance(*p, [a[0] + t * dx, a[1] + t * dy])
            })
            .fold(0.0_f64, f64::max);
        if !bound.is_finite() {
            return None;
        }
        if bound <= tolerance {
            if out.is_empty() {
                out.push(a);
            }
            out.push(b);
            hull.extend(poles);
            error = error.max(bound);
            if out.len() > 2048 {
                return None;
            }
        } else {
            if depth >= 20 || pending.len() > 2048 {
                return None;
            }
            let mut row = poles;
            let mut left = vec![a];
            let mut right = vec![b];
            while row.len() > 1 {
                row = row
                    .windows(2)
                    .map(|w| {
                        let a = w.first()?;
                        let b = w.get(1)?;
                        Some([(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0])
                    })
                    .collect::<Option<Vec<_>>>()?;
                left.push(*row.first()?);
                right.push(*row.last()?);
            }
            right.reverse();
            pending.push((right, depth + 1));
            pending.push((left, depth + 1));
        }
    }
    Some((out, hull, error))
}

use dutchman_core::spline::{clamp_periodic as clamp_spline_domain, insert_spline_knot};

pub(crate) fn number(value: Option<&Value>) -> Option<f64> {
    let value = value?;
    value
        .as_f64()
        .or_else(|| value.get("value").and_then(Value::as_f64))
        .filter(|n| n.is_finite())
}

pub(crate) fn p2(value: Option<&Value>) -> Option<P2> {
    let value = value?;
    Some([number(value.get("u"))?, number(value.get("v"))?])
}

pub(crate) fn v3(value: Option<&Value>) -> Option<V3> {
    let value = value?;
    Some([
        number(value.get("x"))?,
        number(value.get("y"))?,
        number(value.get("z"))?,
    ])
}

pub(crate) fn distance(a: P2, b: P2) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// The vector from `b` to `a`.
pub(crate) fn minus(a: V3, b: V3) -> V3 {
    along(a, -1.0, b)
}

/// The point `distance` times `direction` away from `start`.
pub(crate) fn along(start: V3, distance: f64, direction: V3) -> V3 {
    let ([x, y, z], [dx, dy, dz]) = (start, direction);
    [x + distance * dx, y + distance * dy, z + distance * dz]
}

pub(crate) fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub(crate) fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

pub(crate) fn unit(v: V3) -> Option<V3> {
    let length = dot(v, v).sqrt();
    (length > PARALLEL && length.is_finite()).then(|| [v[0] / length, v[1] / length, v[2] / length])
}

fn same(a: V3, b: V3) -> bool {
    a.iter()
        .zip(b)
        .all(|(x, y)| (x - y).abs() <= PARALLEL.sqrt())
}

// Test helpers outside `#[test]` functions are not covered by clippy.toml's test allowances.
#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::path::Path;

    use super::*;

    fn frame(origin: V3, normal: V3, u: V3) -> Value {
        let v = |c: V3| json!({"x": c[0], "y": c[1], "z": c[2]});
        json!({"placement": {"kind": "resolved", "frame": {
            "origin": v(origin), "normal": v(normal), "u_axis": v(u)
        }}})
    }

    #[test]
    fn only_a_fusion_sketch_leaves_a_datum_anchor_for_the_projected_origin() {
        let model = json!({});
        let mut ctx = Context::new(&model);
        let normal = unit([0.0, 40.0, 3.0]).unwrap();
        let origin = [12.0, 0.0, 0.0];
        ctx.planes.insert(
            "anchor".into(),
            super::super::datum::Frame {
                origin,
                normal,
                x: [1.0, 0.0, 0.0],
            },
        );
        for (id, expected) in [
            ("sldprt:design:sketch#section", origin),
            ("solidedge:model:sketch#section", origin),
            ("creo:model:sketch#section", origin),
            ("inventor:model:sketch#section", origin),
            ("onshape:model:sketch#section", origin),
            ("freecad:model:sketch#section", origin),
            ("f3d:design:sketch#section", [0.0; 3]),
        ] {
            let frame = Frame {
                origin,
                normal,
                x: [1.0, 0.0, 0.0],
                y: cross(normal, [1.0, 0.0, 0.0]),
            };
            let (_, mapped) = source_plane_origin(id, json!({"type":"custom"}), frame, &ctx);
            assert_eq!(mapped.origin, expected);
            assert_eq!(mapped.normal, normal);
        }
    }

    #[test]
    fn refuses_extreme_and_non_finite_plane_origins() {
        for value in [1e80, -1e80, f64::NAN, f64::INFINITY] {
            assert!(plane(&frame([value, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0])).is_err());
        }
    }

    #[test]
    fn nesting_spline_boundary_bounds_the_exact_quadratic() {
        let curve = json!({"degree":2,"knots":[0,0,0,1,1,1],
            "poles":{"kind":"non_rational","points":[
                {"u":0,"v":0},{"u":2,"v":8},{"u":4,"v":0}]}});
        let (ring, error) = spline_boundary(Some(&curve)).unwrap();
        assert!(error > 0.0 && error < 0.00011);
        assert_eq!(ring.first(), Some(&[0.0, 0.0]));
        assert_eq!(ring.last(), Some(&[4.0, 0.0]));
        for i in 0..=1000 {
            let t = f64::from(i) / 1000.0;
            let p = [4.0 * t, 16.0 * t * (1.0 - t)];
            let distance_to_boundary = ring
                .windows(2)
                .map(|w| {
                    let a = w[0];
                    let b = w[1];
                    let dx = b[0] - a[0];
                    let dy = b[1] - a[1];
                    let t = (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / (dx * dx + dy * dy))
                        .clamp(0.0, 1.0);
                    distance(p, [a[0] + t * dx, a[1] + t * dy])
                })
                .fold(f64::INFINITY, f64::min);
            assert!(distance_to_boundary <= error);
        }
    }

    #[test]
    fn ray_samples_keep_the_native_frame_and_origin() {
        let sketch = frame([2.0, 3.0, 7.0], [0.0, 0.0, 1.0], [0.0, 1.0, 0.0]);
        assert_eq!(
            source_points(&sketch, &[[4.0, 5.0], [0.0, 0.0]]),
            Some(vec![[-3.0, 7.0, 7.0], [2.0, 3.0, 7.0]])
        );
    }

    #[test]
    fn principal_frames_become_origin_planes() {
        let o = [0.0; 3];
        let cases = [
            ([0.0, 0.0, 1.0], [1.0, 0.0, 0.0], "XY"),
            ([0.0, 1.0, 0.0], [1.0, 0.0, 0.0], "XZ"),
            ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], "YZ"),
        ];
        for (normal, u, name) in cases {
            let (plane, frame) = plane(&frame(o, normal, u)).unwrap();
            assert_eq!(plane, json!({"type": "origin", "name": name}));
            assert_eq!(frame.normal, normal);
        }
    }

    #[test]
    fn other_frames_become_explicit_planes() {
        let (offset, _) = plane(&frame([0.0, 0.0, 5.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0])).unwrap();
        assert_eq!(
            offset,
            json!({"type": "custom", "plane": {
                "origin": [0.0, 0.0, 5.0], "x_dir": [1.0, 0.0, 0.0], "y_dir": [0.0, 1.0, 0.0]
            }})
        );
        // XY seen from below: the normal is reversed, so it is not the XY origin plane.
        let (below, _) = plane(&frame([0.0; 3], [0.0, 0.0, -1.0], [1.0, 0.0, 0.0])).unwrap();
        assert_eq!(below["type"], "custom");
        assert_eq!(below["plane"]["y_dir"], json!([0.0, -1.0, 0.0]));
    }

    #[test]
    fn unresolved_or_degenerate_frames_are_refused() {
        assert!(plane(&json!({"placement": {"kind": "unresolved"}})).is_err());
        assert!(plane(&frame([0.0; 3], [0.0, 0.0, 1.0], [0.0, 0.0, 1.0])).is_err());
    }

    fn entity(geometry: Value) -> Value {
        json!({"construction": false, "geometry": geometry})
    }

    fn line(a: P2, b: P2) -> Value {
        entity(json!({"kind": "line",
            "start": {"u": a[0], "v": a[1]}, "end": {"u": b[0], "v": b[1]}}))
    }

    fn point(key: &str, at: P2) -> Value {
        json!({"id": key, "construction": false, "geometry": {"kind": "point", "position": {"u": at[0], "v": at[1]}}})
    }

    #[test]
    fn duplicate_curve_identity_is_refused_before_emitting_another_curve() {
        let mut builder = Builder::default();
        let mut report = Report::default();
        let mut first = line([0.0, 0.0], [4.0, 0.0]);
        first["id"] = json!("projected-edge");
        builder.entity(&first, &mut report).unwrap();
        let mut second = line([4.0, 0.0], [4.0, 3.0]);
        second["id"] = json!("projected-edge");
        let why = builder.entity(&second, &mut report).unwrap_err();
        assert!(why.contains("projected-edge"));
        assert_eq!(builder.curves.len(), 1);
    }

    #[test]
    fn arcs_that_endpoint_output_cannot_preserve_are_refused() {
        for (radius, sweep) in [
            (0.0, 1.0),
            (-2.0, 1.0),
            (2.0, 0.0),
            (2.0, std::f64::consts::TAU),
            (2.0, -7.0),
        ] {
            let mut builder = Builder::default();
            let arc = entity(json!({"kind": "arc", "center": {"u": 0.0, "v": 0.0},
                "radius": radius, "start_angle": 0.0, "end_angle": sweep}));
            assert!(builder.entity(&arc, &mut Report::default()).is_err());
            assert!(builder.curves.is_empty());
        }
        for sweep in [1.0, -1.0] {
            let mut builder = Builder::default();
            let arc = entity(json!({"kind": "arc", "center": {"u": 0.0, "v": 0.0},
                "radius": 2.0, "start_angle": 0.0, "end_angle": sweep}));
            builder.entity(&arc, &mut Report::default()).unwrap();
            assert_eq!(builder.curves.len(), 1);
        }
    }

    /// A sketch holding one circle of no radius, with `constraint` on it.
    fn zero_circle_sketch(construction: bool, constraint: &Value) -> Result<Value, String> {
        let mut plane = frame([0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]);
        plane["id"] = json!("s");
        let model = json!({
            "sketches": [plane],
            "sketch_entities": [
                {"id": "edge", "sketch": "s", "construction": false, "endpoint_refs": [],
                 "geometry": {"kind": "circle", "center": {"u": 0.0, "v": 0.0}, "radius": 9.0}},
                {"id": "ring", "sketch": "s", "construction": construction, "endpoint_refs": [],
                 "geometry": {"kind": "circle", "center": {"u": 1.0, "v": 2.0}, "radius": 0.0}}],
            "sketch_constraints": [{"id": "k", "sketch": "s", "definition": constraint}],
            "parameters": [{"id": "size", "value": {"kind": "length", "value": 6.0}}],
        });
        let mut ctx = Context::testing(&model);
        map(
            &json!({"id": "f", "name": "Sketch"}),
            &json!({"sketch": {"kind": "planar", "sketch": "s"}}),
            &mut ctx,
            &mut Report::default(),
        )
    }

    #[test]
    fn a_solid_line_without_length_is_left_out_with_a_loss_that_names_the_sketch() {
        let mut plane = frame([0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]);
        plane["id"] = json!("s");
        let line = |id: &str, a: P2, b: P2| {
            json!({"id": id, "sketch": "s", "construction": false, "endpoint_refs": [],
                "geometry": {"kind": "line", "start": {"u": a[0], "v": a[1]},
                    "end": {"u": b[0], "v": b[1]}}})
        };
        let model = json!({"sketches": [plane], "sketch_entities": [
            line("a", [0.0, 0.0], [4.0, 0.0]),
            line("sliver", [4.0, 0.0], [4.0, 1e-5]),
            line("b", [4.0, 1e-5], [4.0, 3.0]),
            line("c", [4.0, 3.0], [0.0, 0.0]),
        ]});
        let mut report = Report::default();
        let sketch = map(
            &json!({"id": "f", "name": "Rib"}),
            &json!({"sketch": {"kind": "planar", "sketch": "s"}}),
            &mut Context::testing(&model),
            &mut report,
        )
        .unwrap();
        let curves = sketch["sketch"]["curves"].as_array().unwrap();
        assert_eq!(curves.len(), 3);
        // The curves beside the line now meet at one point.
        assert_eq!(curves[0]["b"], curves[1]["a"]);
        assert!(report.losses().iter().any(|loss| {
            loss.subject == "sketch \"Rib\""
                && loss
                    .detail
                    .contains("\"sliver\" has zero length and is left out")
        }));
    }

    #[test]
    fn a_line_without_length_still_stops_a_sketch_the_writer_makes() {
        let frame = ([0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        let mut row = entity(json!({"kind": "line", "start": {"u": 1.0, "v": 1.0},
            "end": {"u": 1.0, "v": 1.0}}));
        row["id"] = json!("z");
        assert!(synthesized(1, "Helper", frame, &[row])
            .err()
            .unwrap()
            .contains("zero length"));
    }

    #[test]
    fn only_a_construction_circle_without_a_stated_size_is_left_out() {
        let free = json!({"kind": "fixed", "entity": "edge"});
        let sketch = zero_circle_sketch(true, &free).unwrap();
        assert_eq!(sketch["sketch"]["curves"].as_array().unwrap().len(), 1);
        // Its own dimension says it has a size, so the stored zero is not the design.
        let sized = json!({"kind": "diameter", "entity": "ring", "parameter": "size"});
        let why = zero_circle_sketch(true, &sized).unwrap_err();
        assert!(why.contains("ring") && why.contains("6 mm"), "{why}");
        for constraint in [&free, &sized] {
            let why = zero_circle_sketch(false, constraint).unwrap_err();
            assert!(why.contains("repair the circle"), "{why}");
        }
    }

    #[test]
    fn nonpositive_circles_are_refused() {
        for radius in [0.0, -1.0] {
            let mut builder = Builder::default();
            let circle =
                entity(json!({"kind": "circle", "center": {"u": 0.0, "v": 0.0}, "radius": radius}));
            assert!(builder.entity(&circle, &mut Report::default()).is_err());
            assert!(builder.curves.is_empty());
        }
    }

    #[test]
    fn a_profile_tied_to_the_projected_origin_is_pinned_there() {
        let mut builder = Builder::default();
        let mut report = Report::default();
        // A revolve profile touching the origin: its two line ends plus the projected origin.
        let entities = [
            line([0.0, 0.0], [10.0, 0.0]),
            line([10.0, 0.0], [10.0, -30.0]),
            line([10.0, -30.0], [0.0, -30.0]),
            line([0.0, -30.0], [0.0, 0.0]),
        ];
        for e in &entities {
            builder.entity(e, &mut report).unwrap();
        }
        // The source also lists a point per curve end, then the projected origin itself.
        let mut with_origin: Vec<Value> = entities.to_vec();
        with_origin.push(point("end1", [0.0, 0.0]));
        with_origin.push(point("end2", [0.0, 0.0]));
        let refs: Vec<&Value> = with_origin.iter().collect();
        assert!(!projected_origin(&refs));
        with_origin.push(point("origin", [0.0, 0.0]));
        let refs: Vec<&Value> = with_origin.iter().collect();
        assert!(projected_origin(&refs));
        // A lone point at the origin with no curve there is not a tie.
        assert!(!projected_origin(&[&point("origin", [0.0, 0.0])]));

        let mut constraints = vec![json!({"id": "k1", "type": "vertical", "l": 3})];
        builder.anchor_at_origin(&mut constraints);
        assert_eq!(
            constraints[1],
            json!({"id": "k2", "type": "coincident", "p": 1, "q": 0})
        );
        // Anchored already, by a dimension from the origin: nothing is added.
        let mut anchored =
            vec![json!({"id": "k1", "type": "distance", "p": 0, "q": 2, "value": 5.0})];
        builder.anchor_at_origin(&mut anchored);
        assert_eq!(anchored.len(), 1);
        // A sketch that does not touch the origin gains nothing.
        let mut away = Builder::default();
        away.entity(&line([1.0, 1.0], [5.0, 1.0]), &mut report)
            .unwrap();
        let mut none = Vec::new();
        away.anchor_at_origin(&mut none);
        assert!(none.is_empty());
    }

    #[test]
    fn a_rectangle_shares_its_corners() {
        let mut builder = Builder::default();
        let mut report = Report::default();
        for (a, b) in [
            ([0.0, 0.0], [40.0, 0.0]),
            ([40.0, 0.0], [40.0, 30.0]),
            ([40.0, 30.0], [0.0, 30.0]),
            ([0.0, 30.0], [0.0, 0.0]),
        ] {
            builder.entity(&line(a, b), &mut report).unwrap();
        }
        // The origin, then four corners: the corner at (0, 0) is not the fixed origin.
        assert_eq!(builder.points.len(), 5);
        assert_eq!(
            builder.curves,
            [
                json!({"id": "l1", "type": "line", "a": 1, "b": 2, "construction": false}),
                json!({"id": "l2", "type": "line", "a": 2, "b": 3, "construction": false}),
                json!({"id": "l3", "type": "line", "a": 3, "b": 4, "construction": false}),
                json!({"id": "l4", "type": "line", "a": 4, "b": 1, "construction": false}),
            ]
        );
    }

    #[test]
    fn an_arc_end_just_short_of_its_line_shares_the_lines_point() {
        for (gap, shared) in [(7e-5, true), (1e-3, false)] {
            let mut builder = Builder::default();
            for row in [
                json!({"kind": "line", "start": {"u": 30.0, "v": 0.0},
                    "end": {"u": 10.0 + gap, "v": 0.0}}),
                json!({"kind": "arc", "center": {"u": 0.0, "v": 0.0},
                    "radius": 10.0, "start_angle": 0.0, "end_angle": 1.0}),
            ] {
                builder
                    .entity(&entity(row), &mut Report::default())
                    .unwrap();
            }
            let line = builder.curves.first().unwrap();
            let arc = builder.curves.last().unwrap();
            assert_eq!(line["b"] == arc["a"], shared, "gap {gap}");
            // The arc keeps its exact end; the line moves to it.
            let end = arc["a"].as_u64().unwrap() as usize;
            assert_eq!(builder.positions[end], [10.0, 0.0]);
        }
    }

    #[test]
    fn arcs_run_counter_clockwise_between_their_angles() {
        let mut builder = Builder::default();
        let arc = entity(json!({"kind": "arc", "center": {"u": 10.0, "v": 20.0},
            "radius": 30.0, "start_angle": 0.0, "end_angle": std::f64::consts::PI}));
        builder.entity(&arc, &mut Report::default()).unwrap();
        let curve = builder.curves.first().unwrap();
        assert_eq!(curve["type"], "arc");
        let pos = |i: &Value| builder.positions[usize::try_from(i.as_u64().unwrap()).unwrap()];
        assert_eq!(pos(&curve["c"]), [10.0, 20.0]);
        assert_eq!(pos(&curve["a"]), [40.0, 20.0]);
        let end = pos(&curve["b"]);
        assert!(distance(end, [-20.0, 20.0]) < 1e-9, "{end:?}");
    }

    #[test]
    fn signed_quarter_arcs_keep_their_midpoints_and_source_endpoint_loci() {
        use std::f64::consts::{FRAC_PI_2, TAU};
        let mut builder = Builder::default();
        for (id, start, end) in [
            ("cw", 0.0, -FRAC_PI_2),
            ("ccw", 0.0, FRAC_PI_2),
            ("major", 0.0, -3.0 * FRAC_PI_2),
            ("seam", 7.0, 6.0),
        ] {
            let mut arc = entity(json!({"kind":"arc", "center":{"u":4.0,"v":5.0},
                "radius":3.0,"start_angle":start,"end_angle":end}));
            arc["id"] = json!(id);
            arc["endpoint_refs"] = json!([format!("{id}-start"), format!("{id}-end")]);
            builder.entity(&arc, &mut Report::default()).unwrap();
            let curve = builder.curves.last().unwrap();
            let at = |key: &str| builder.positions[curve[key].as_u64().unwrap() as usize];
            let a = at("a");
            let b = at("b");
            let angle = |p: P2| (p[1] - 5.0).atan2(p[0] - 4.0);
            let sweep = (angle(b) - angle(a)).rem_euclid(TAU);
            assert!((sweep - (end - start).abs()).abs() < 1e-9);
            let mid = angle(a) + sweep / 2.0;
            let source_mid = (start + end) / 2.0;
            assert!(distance([mid.cos(), mid.sin()], [source_mid.cos(), source_mid.sin()]) < 1e-9);
            let Shape::Curve(mapped) = &builder.shapes[id] else {
                panic!("missing curve")
            };
            let source_start = builder.positions[mapped.start.unwrap()];
            let source_end = builder.positions[mapped.end.unwrap()];
            assert!(
                distance(
                    source_start,
                    [4.0 + 3.0 * start.cos(), 5.0 + 3.0 * start.sin()]
                ) < 1e-9
            );
            assert!(distance(source_end, [4.0 + 3.0 * end.cos(), 5.0 + 3.0 * end.sin()]) < 1e-9);
        }
    }

    #[test]
    fn sketch_arc_plane_turns_preserve_signed_sweeps_across_the_seam() {
        let source = entity(json!({"kind":"arc","center":{"u":0.0,"v":0.0},
            "radius":2.0,"start_angle":3.0,"end_angle":4.0}));
        for (turn, sign) in [([0.0, 1.0, -1.0, 0.0], 1.0), ([1.0, 0.0, 0.0, -1.0], -1.0)] {
            let moved = turned(&source, turn).unwrap();
            let geometry = &moved["geometry"];
            let start = geometry["start_angle"].as_f64().unwrap();
            let end = geometry["end_angle"].as_f64().unwrap();
            assert!((end - start - sign).abs() < 1e-9);
            let mid = (start + end) / 2.0;
            let [a, b, c, d] = turn;
            let source_mid: f64 = 3.5;
            assert!((mid.cos() - (a * source_mid.cos() + c * source_mid.sin())).abs() < 1e-9);
            assert!((mid.sin() - (b * source_mid.cos() + d * source_mid.sin())).abs() < 1e-9);
        }
    }

    #[test]
    fn endpoint_records_join_curves_whatever_their_positions() {
        let mut builder = Builder::default();
        let mut first = line([0.0, 0.0], [10.0, 0.0]);
        first["endpoint_refs"] = json!(["s", "m"]);
        let mut second = line([10.0, 0.001], [10.0, 10.0]);
        second["endpoint_refs"] = json!(["m", "e"]);
        let mut report = Report::default();
        builder.entity(&first, &mut report).unwrap();
        builder.entity(&second, &mut report).unwrap();
        assert_eq!(builder.curves[0]["b"], builder.curves[1]["a"]);
    }

    fn nurbs(degree: u64, knots: &[f64], points: &[P2]) -> Value {
        json!({"degree": degree, "knots": knots, "periodic": false,
               "poles": {"kind": "polynomial", "points": points.iter().map(|p| json!({"u": p[0], "v": p[1]})).collect::<Vec<_>>()}})
    }

    #[test]
    fn clamped_splines_map_as_one_uniform_curve_or_exact_pieces() {
        let five = [[0.0, 0.0], [1.0, 1.0], [2.0, 0.0], [3.0, 1.0], [4.0, 0.0]];
        let uniform = nurbs(3, &[0.0, 0.0, 0.0, 0.0, 0.5, 1.0, 1.0, 1.0, 1.0], &five);
        assert_eq!(spline(Some(&uniform)).unwrap().degree, 3);
        assert_eq!(spline(Some(&uniform)).unwrap().pieces, vec![five.to_vec()]);
        let bezier = nurbs(2, &[0.0, 0.0, 0.0, 2.0, 2.0, 2.0], &five[..3]);
        assert!(spline(Some(&bezier)).is_ok());
        let uneven = nurbs(3, &[0.0, 0.0, 0.0, 0.0, 0.3, 1.0, 1.0, 1.0, 1.0], &five);
        let Spline { pieces, smooth, .. } = spline(Some(&uneven)).unwrap();
        assert_eq!(smooth, vec![true]);
        assert_eq!(pieces.len(), 2);
        assert_eq!(pieces[0].last(), pieces[1].first());
        for (i, piece) in pieces.iter().enumerate() {
            let (low, high) = if i == 0 { (0.0, 0.3) } else { (0.3, 1.0) };
            for j in 0..=20 {
                let t = j as f64 / 20.0;
                let actual = evaluate(3, &[0., 0., 0., 0., 1., 1., 1., 1.], piece, t);
                let expected = evaluate(
                    3,
                    &[0., 0., 0., 0., 0.3, 1., 1., 1., 1.],
                    &five,
                    low + (high - low) * t,
                );
                assert!(
                    distance(actual, expected) < 1e-12,
                    "{actual:?} != {expected:?}"
                );
            }
        }
        let mut rational = uniform.clone();
        rational["poles"]["kind"] = json!("rational");
        assert!(spline(Some(&rational)).is_err());
        let wrong_count = nurbs(3, &[0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0], &five);
        assert!(spline(Some(&wrong_count)).is_err());
    }

    #[test]
    fn full_multiplicity_spline_pieces_keep_the_source_poles() {
        let poles: Vec<P2> = (0..10).map(|i| [i as f64, (i % 3) as f64]).collect();
        let curve = nurbs(
            3,
            &[0., 0., 0., 0., 0.2, 0.2, 0.2, 0.7, 0.7, 0.7, 1., 1., 1., 1.],
            &poles,
        );
        let Spline { pieces, smooth, .. } = spline(Some(&curve)).unwrap();
        assert_eq!(smooth, vec![false, false]);
        assert_eq!(
            pieces,
            vec![
                poles[0..4].to_vec(),
                poles[3..7].to_vec(),
                poles[6..10].to_vec()
            ]
        );
        let mut builder = Builder::default();
        let source = json!({"id": "chain", "construction": true, "geometry": {"kind": "nurbs", "curve": curve}});
        builder.entity(&source, &mut Report::default()).unwrap();
        assert_eq!(builder.curves.len(), 3);
        assert!(builder.curves.iter().all(|c| c["construction"] == true));
        for pair in builder.curves.windows(2) {
            assert_eq!(
                pair[0]["pts"].as_array().unwrap().last(),
                pair[1]["pts"].as_array().unwrap().first()
            );
        }
        let Shape::Curve(mapped) = &builder.shapes["chain"] else {
            panic!("missing chain");
        };
        assert_eq!(mapped.ids(), vec!["s1", "s2", "s3"]);
    }

    #[test]
    fn spline_decomposition_bounds_work_and_rejects_unequal_weights() {
        let poles: Vec<P2> = (0..204).map(|i| [i as f64, 0.0]).collect();
        let mut knots = vec![0.; 4];
        knots.extend((1..=200).map(|i| (i as f64 / 201.).powi(2)));
        knots.extend([1.; 4]);
        let curve = nurbs(3, &knots, &poles);
        assert!(spline(Some(&curve))
            .unwrap_err()
            .contains("200 exact pieces"));
        let mut curve = nurbs(3, &[0., 0., 0., 0., 0.3, 1., 1., 1., 1.], &poles[..5]);
        curve["poles"] = json!({"kind": "rational", "points": poles[..5].iter().enumerate().map(|(i,p)|
            json!({"point": {"u": p[0], "v": p[1]}, "weight": i+1})).collect::<Vec<_>>()});
        assert!(spline(Some(&curve))
            .unwrap_err()
            .contains("weighted splines"));
        for p in curve["poles"]["points"].as_array_mut().unwrap() {
            p["weight"] = json!(2.0);
        }
        assert_eq!(spline(Some(&curve)).unwrap().pieces.len(), 2);
    }

    // Cox–de Boor basis evaluation, independent of the insertion implementation.
    #[allow(clippy::indexing_slicing)]
    fn evaluate(degree: usize, knots: &[f64], points: &[P2], t: f64) -> P2 {
        let mut basis: Vec<f64> = knots
            .windows(2)
            .map(|pair| {
                if (pair[0] <= t && t < pair[1] && t != knots[points.len()])
                    || (t == knots[points.len()] && pair[0] < t && t <= pair[1])
                {
                    1.0
                } else {
                    0.0
                }
            })
            .collect();
        for p in 1..=degree {
            basis = (0..basis.len() - 1)
                .map(|i| {
                    let a = knots[i + p] - knots[i];
                    let b = knots[i + p + 1] - knots[i + 1];
                    (if a > 0.0 {
                        (t - knots[i]) / a * basis[i]
                    } else {
                        0.0
                    }) + (if b > 0.0 {
                        (knots[i + p + 1] - t) / b * basis[i + 1]
                    } else {
                        0.0
                    })
                })
                .collect();
        }
        points
            .iter()
            .zip(basis)
            .fold([0.0, 0.0], |[x, y], (p, b)| [x + p[0] * b, y + p[1] * b])
    }

    fn periodic_curve(degree: usize) -> (Vec<f64>, Vec<P2>) {
        let count = degree + 3;
        let mut points: Vec<P2> = (0..count)
            .map(|i| {
                let angle = std::f64::consts::TAU * i as f64 / count as f64;
                [10.0 * angle.cos(), 10.0 * angle.sin()]
            })
            .collect();
        points.extend_from_within(..degree);
        let knots = (0..points.len() + degree + 1)
            .map(|i| i as f64 - degree as f64)
            .collect();
        (knots, points)
    }

    #[test]
    fn unclamped_splines_preserve_polynomial_and_rational_positions() {
        for degree in [2, 3, 5] {
            for periodic in [false, true] {
                let (knots, mut points) = periodic_curve(degree);
                if !periodic {
                    points.last_mut().unwrap()[1] += 3.0;
                }
                let mut curve = nurbs(degree as u64, &knots, &points);
                curve["periodic"] = json!(periodic);
                assert!(spline(Some(&curve)).is_ok());
                for rational in [false, true] {
                    let cycle = points.len() - degree;
                    let homogeneous: Vec<[f64; 3]> = points
                        .iter()
                        .enumerate()
                        .map(|(i, p)| {
                            let w = if rational {
                                1.0 + (i % cycle) as f64 / 4.0
                            } else {
                                1.0
                            };
                            [p[0] * w, p[1] * w, w]
                        })
                        .collect();
                    let (clamped, poles) =
                        clamp_spline_domain(degree, knots.clone(), homogeneous.clone()).unwrap();
                    let at = |knots: &[f64], poles: &[[f64; 3]], t| {
                        let xy: Vec<P2> = poles.iter().map(|p| [p[0], p[1]]).collect();
                        let weights: Vec<P2> = poles.iter().map(|p| [p[2], 0.0]).collect();
                        let numerator = evaluate(degree, knots, &xy, t);
                        let denominator = evaluate(degree, knots, &weights, t)[0];
                        [numerator[0] / denominator, numerator[1] / denominator]
                    };
                    for i in 0..=1000 {
                        let t = knots[degree]
                            + (knots[points.len()] - knots[degree]) * i as f64 / 1000.0;
                        assert!(
                            distance(at(&knots, &homogeneous, t), at(&clamped, &poles, t))
                                < 1e-9 * 20.0
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn unclamped_open_splines_keep_their_shape_and_ends() {
        for degree in [2, 3, 5] {
            let (knots, mut points) = periodic_curve(degree);
            points.last_mut().unwrap()[1] += 3.0;
            let (low, high) = (knots[degree], knots[points.len()]);
            // Evenly spaced knots stay one spline.
            let whole = spline(Some(&nurbs(degree as u64, &knots, &points))).unwrap();
            assert_eq!(whole.pieces.len(), 1);
            let poles = &whole.pieces[0];
            let mut clamped = vec![low; degree];
            clamped.extend((0..=points.len() - degree).map(|i| low + i as f64));
            clamped.extend(vec![high; degree]);
            for i in 0..=1000 {
                let t = low + (high - low) * i as f64 / 1000.0;
                assert!(
                    distance(
                        evaluate(degree, &knots, &points, t),
                        evaluate(degree, &clamped, poles, t)
                    ) < 1e-9
                );
            }
            // Uneven knots become exact pieces that start and end where the curve does.
            let mut uneven = knots.clone();
            uneven[degree + 1] += 0.25;
            let pieces = spline(Some(&nurbs(degree as u64, &uneven, &points)))
                .unwrap()
                .pieces;
            assert!(pieces.len() > 1);
            for (end, t) in [
                (pieces.first().unwrap().first().unwrap(), low),
                (pieces.last().unwrap().last().unwrap(), high),
            ] {
                assert!(distance(*end, evaluate(degree, &uneven, &points, t)) < 1e-9);
            }
        }
    }

    #[test]
    fn only_a_missing_end_clamp_is_added() {
        let five = [[0.0, 0.0], [1.0, 1.0], [2.0, 0.0], [3.0, 1.0], [4.0, 0.0]];
        // One clamped end: that end keeps its pole, the other moves onto the curve.
        let knots = [0.0, 0.0, 0.0, 0.0, 1.0, 2.0, 3.0, 4.0, 5.0];
        let half = spline(Some(&nurbs(3, &knots, &five))).unwrap();
        assert_eq!(half.pieces[0][0], five[0]);
        let end = *half.pieces.last().unwrap().last().unwrap();
        assert!(distance(end, evaluate(3, &knots, &five, 2.0)) < 1e-12);
        assert!(distance(end, five[4]) > 0.1);
        // End knots apart by rounding only: the poles stay as stated.
        let rounded = nurbs(3, &[0.0, 0.0, 0.0, 1e-13, 0.5, 1.0, 1.0, 1.0, 1.0], &five);
        assert_eq!(spline(Some(&rounded)).unwrap().pieces, vec![five.to_vec()]);
    }

    #[test]
    fn an_unclamped_spline_that_cannot_be_kept_names_why() {
        let (knots, points) = periodic_curve(3);
        let mut weighted = nurbs(3, &knots, &points);
        weighted["poles"] = json!({"kind": "rational", "points": points.iter().enumerate()
            .map(|(i, p)| json!({"point": {"u": p[0], "v": p[1]}, "weight": i + 1})).collect::<Vec<_>>()});
        assert!(spline(Some(&weighted))
            .unwrap_err()
            .contains("weighted splines"));
        let mut empty = knots.clone();
        for knot in &mut empty[3..=points.len()] {
            *knot = 0.0;
        }
        assert!(spline(Some(&nurbs(3, &empty, &points)))
            .unwrap_err()
            .contains("cannot be clamped"));
        let missing = nurbs(3, &knots[1..], &points);
        assert!(spline(Some(&missing))
            .unwrap_err()
            .contains("do not fit its control points"));
    }

    #[test]
    fn periodic_clamping_preserves_sampled_positions() {
        for degree in 1..=9 {
            let (knots, points) = periodic_curve(degree);
            let (clamped, poles) =
                clamp_spline_domain(degree, knots.clone(), points.clone()).unwrap();
            let start = knots[degree];
            let end = knots[points.len()];
            assert!(clamped[..=degree].iter().all(|k| *k == start));
            assert!(clamped[clamped.len() - degree - 1..]
                .iter()
                .all(|k| *k == end));
            assert!(distance(poles[0], *poles.last().unwrap()) < 1e-12);
            for i in 0..=2000 {
                let t = start + (end - start) * i as f64 / 2000.0;
                let a = evaluate(degree, &knots, &points, t);
                let b = evaluate(degree, &clamped, &poles, t);
                assert!(
                    distance(a, b) < 1e-9,
                    "degree {degree}, t {t}: {a:?} != {b:?}"
                );
            }
            assert!(
                distance(
                    evaluate(degree, &knots, &points, end),
                    *poles.last().unwrap()
                ) < 1e-9
            );
            let mut curve = nurbs(degree as u64, &knots, &points);
            curve["periodic"] = json!(true);
            assert!(spline(Some(&curve)).is_ok());
        }
    }

    #[test]
    fn clamping_handles_repeated_nonuniform_knots_and_clamped_ends() {
        let degree = 3;
        let knots = vec![-2.0, -1.0, 0.0, 0.0, 0.2, 0.2, 0.7, 1.0, 1.0, 2.0, 3.0];
        let points: Vec<P2> = (0..7).map(|i| [i as f64, (i * i % 5) as f64]).collect();
        let (clamped, poles) = clamp_spline_domain(degree, knots.clone(), points.clone()).unwrap();
        for i in 0..1000 {
            let t = i as f64 / 1000.0;
            assert!(
                distance(
                    evaluate(degree, &knots, &points, t),
                    evaluate(degree, &clamped, &poles, t)
                ) < 1e-9
            );
        }
        let (again, same) = clamp_spline_domain(degree, clamped.clone(), poles.clone()).unwrap();
        assert_eq!((again, same), (clamped, poles));
        let mut curve = nurbs(degree as u64, &knots, &points);
        curve["periodic"] = json!(true);
        let pieces = spline(Some(&curve)).unwrap().pieces;
        assert_eq!(pieces.len(), 3);
        for (piece, (low, high)) in pieces.iter().zip([(0., 0.2), (0.2, 0.7), (0.7, 1.)]) {
            for i in 0..=20 {
                let t = i as f64 / 20.;
                assert!(
                    distance(
                        evaluate(3, &[0., 0., 0., 0., 1., 1., 1., 1.], piece, t),
                        evaluate(3, &knots, &points, low + (high - low) * t)
                    ) < 1e-12
                );
            }
        }
    }

    #[test]
    fn periodic_spline_refusals_name_the_missing_target_data() {
        let (knots, points) = periodic_curve(3);
        let mut curve = nurbs(3, &knots, &points);
        curve["periodic"] = json!(true);
        curve["poles"] = json!({"kind": "rational", "points": points.iter().enumerate()
            .map(|(i, p)| json!({"point": {"u": p[0], "v": p[1]}, "weight": i + 1})).collect::<Vec<_>>()});
        assert!(spline(Some(&curve))
            .unwrap_err()
            .contains("weighted periodic splines"));
        for point in curve["poles"]["points"].as_array_mut().unwrap() {
            point["weight"] = json!(2.0);
        }
        assert!(spline(Some(&curve)).is_ok());
        assert!(clamp_spline_domain(3, vec![], Vec::<P2>::new()).is_none());
        assert!(clamp_spline_domain(3, vec![0.0; 11], points.clone()).is_none());
        assert!(clamp_spline_domain::<2>(3, vec![], vec![]).is_none());
        assert!(clamp_spline_domain(3, vec![0.0; 11], points.clone()).is_none());
        let mut almost_uniform = nurbs(3, &knots, &points);
        almost_uniform["periodic"] = json!(true);
        almost_uniform["knots"][4] = json!(1.0 + 1e-10);
        assert!(spline(Some(&almost_uniform)).unwrap().pieces.len() > 1);
        let mut decreasing = knots.clone();
        decreasing[4] = -100.0;
        assert!(clamp_spline_domain(3, decreasing, points.clone()).is_none());
        let mut nonfinite = knots;
        nonfinite[0] = f64::NAN;
        assert!(clamp_spline_domain(3, nonfinite, points).is_none());
    }

    #[test]
    fn a_periodic_spline_shares_its_seam_point() {
        let (knots, points) = periodic_curve(3);
        let mut curve = nurbs(3, &knots, &points);
        curve["periodic"] = json!(true);
        let mut builder = Builder::default();
        builder
            .entity(
                &entity(json!({"kind": "nurbs", "curve": curve})),
                &mut Report::default(),
            )
            .unwrap();
        let spline = &builder.curves[0];
        assert_eq!(spline["control"], true);
        assert_eq!(spline["degree"], 3);
        let pts = spline["pts"].as_array().unwrap();
        assert_eq!(pts.first(), pts.last());
        assert_eq!(pts.len(), points.len());
    }

    #[test]
    fn a_spline_shares_only_its_ends() {
        let mut builder = Builder::default();
        let mut report = Report::default();
        builder
            .entity(&line([0.0, 0.0], [30.0, 0.0]), &mut report)
            .unwrap();
        let arch = json!({"id": "arch", "construction": false, "geometry": {"kind": "nurbs",
            "curve": nurbs(2, &[0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
                           &[[0.0, 0.0], [15.0, 30.0], [30.0, 0.0]])}});
        builder.entity(&arch, &mut report).unwrap();
        let spline = builder.curves.last().unwrap();
        assert_eq!(spline["type"], "spline");
        assert_eq!(spline["control"], true);
        // The arch's ends are the line's; its middle control point is its own.
        assert_eq!(spline["pts"], json!([1, 3, 2]));
    }

    #[test]
    fn whole_ellipses_map_by_their_major_axis_end() {
        let mut builder = Builder::default();
        let ellipse = entity(json!({"kind": "ellipse", "center": {"u": 5.0, "v": 5.0},
            "major_angle": std::f64::consts::FRAC_PI_2, "major_radius": 4.0, "minor_radius": 2.0}));
        builder.entity(&ellipse, &mut Report::default()).unwrap();
        let curve = builder.curves.first().unwrap();
        assert_eq!(curve["type"], "ellipse");
        assert_eq!(curve["r"], 2.0);
        let m = builder.positions[usize::try_from(curve["m"].as_u64().unwrap()).unwrap()];
        assert!(distance(m, [5.0, 9.0]) < 1e-9, "{m:?}");
    }

    #[test]
    fn retained_construction_and_reference_curves_are_not_losses() {
        for construction in [false, true] {
            let mut builder = Builder::default();
            let mut report = Report::default();
            let reference = json!({"id": "axis", "construction": construction,
                "geometry": {"kind": "reference_line", "origin": {"u": 0.0, "v": 5.0},
                    "direction": {"u": 1.0, "v": 0.0}}});
            builder.entity(&reference, &mut report).unwrap();
            let Shape::Curve(curve) = builder.shapes.get("axis").unwrap() else {
                panic!("reference line must retain a curve carrier");
            };
            assert_eq!(builder.curves[curve.index]["construction"], true);
            assert_eq!(builder.curves[curve.index]["infinite"], true);
            assert!(report.losses().is_empty());
        }
        let mut builder = Builder::default();
        let mut report = Report::default();
        let mut retained = line([0.0, 0.0], [4.0, 0.0]);
        retained["id"] = json!("construction-edge");
        retained["construction"] = json!(true);
        builder.entity(&retained, &mut report).unwrap();
        let Shape::Curve(curve) = builder.shapes.get("construction-edge").unwrap() else {
            panic!("construction line must retain a curve carrier");
        };
        assert_eq!(builder.curves[curve.index]["construction"], true);
        assert!(report.losses().is_empty());
    }

    #[test]
    fn unresolved_curves_still_refuse_profiles_and_report_dropped_construction() {
        for kind in ["external_reference", "native"] {
            let mut builder = Builder::default();
            let mut report = Report::default();
            let mut unresolved = json!({"id": "missing-edge", "construction": false,
                "geometry": {"kind": kind}});
            assert!(builder.entity(&unresolved, &mut report).is_err());
            assert!(builder.curves.is_empty());
            assert!(!builder.shapes.contains_key("missing-edge"));
            unresolved["construction"] = json!(true);
            builder.entity(&unresolved, &mut report).unwrap();
            assert!(builder.curves.is_empty());
            assert!(!builder.shapes.contains_key("missing-edge"));
            assert_eq!(report.losses().len(), 1);
            assert!(report.losses()[0].detail.contains("not carried"));
        }
    }

    #[test]
    fn unsupported_curves_drop_only_as_construction() {
        let ellipse = json!({"kind": "hyperbola", "center": {"u": 0.0, "v": 0.0},
            "major_angle": 0.0, "major_radius": 2.0, "minor_radius": 1.0});
        let mut report = Report::default();
        let mut builder = Builder::default();
        let mut construction = entity(ellipse.clone());
        construction["construction"] = json!(true);
        builder.entity(&construction, &mut report).unwrap();
        assert_eq!(report.losses().len(), 1);
        assert_eq!(
            builder.entity(&entity(ellipse), &mut report).unwrap_err(),
            "an unbounded hyperbola cannot be expressed by SolidCraft's bounded conic"
        );
    }

    fn text(extra: Value) -> Value {
        let mut geometry = json!({"kind": "text", "text": "Hi", "font_family": "Arial",
            "font_weight": 400, "height": 5.0,
            "placement": {"anchor": {"u": 1.0, "v": 2.0}, "rotation": 0.5}});
        for (key, value) in extra.as_object().into_iter().flatten() {
            geometry[key] = value.clone();
        }
        entity(geometry)
    }

    #[test]
    fn sketch_text_becomes_a_text_link_with_its_stated_fields() {
        let mut report = Report::default();
        let mut builder = Builder::default();
        builder
            .entity(
                &text(json!({"font_weight": 750,
                    "horizontal_alignment": {"kind": "center"},
                    "vertical_alignment": {"kind": "middle"}})),
                &mut report,
            )
            .unwrap();
        assert_eq!(
            builder.links,
            vec![json!({"id": "j1", "kind": "text", "source": {
                "type": "text", "text": "Hi", "at": [1.0, 2.0], "height": 5.0, "angle": 0.5,
                "font": "Arial",
                "style": {"bold": true, "align": "center", "vertical_align": "middle"}}})]
        );
        assert!(builder.curves.is_empty());
        assert!(report.losses().is_empty());
    }

    #[test]
    fn sketch_text_in_an_italic_face_is_set_italic() {
        let mut builder = Builder::default();
        builder
            .entity(&text(json!({"italic": true})), &mut Report::default())
            .unwrap();
        assert_eq!(builder.links[0]["source"]["style"], json!({"italic": true}));
    }

    #[test]
    fn sketch_text_width_scaling_and_medium_weight_are_noted_not_refused() {
        let mut report = Report::default();
        let mut builder = Builder::default();
        builder
            .entity(
                &text(json!({"width_factor": 0.8, "font_weight": 500,
                    "vertical_alignment": {"kind": "top"}})),
                &mut report,
            )
            .unwrap();
        assert_eq!(builder.links.len(), 1);
        let notes: Vec<&str> = report.losses().iter().map(|l| l.detail.as_str()).collect();
        assert_eq!(notes.len(), 3, "{notes:?}");
        assert!(notes.iter().any(|n| n.contains("width scaling")));
        assert!(notes.iter().any(|n| n.contains("medium weight")));
        assert!(notes.iter().any(|n| n.contains("top or bottom anchoring")));
        assert!(report
            .losses()
            .iter()
            .all(|loss| loss.severity == Severity::Degraded));
        // A width factor of one states nothing the target cannot.
        let mut quiet = Report::default();
        Builder::default()
            .entity(&text(json!({"width_factor": 1.0})), &mut quiet)
            .unwrap();
        assert!(quiet.losses().is_empty());
    }

    #[test]
    fn sketch_text_without_a_placement_is_left_out_with_a_note() {
        let mut geometry = text(json!({}));
        geometry["geometry"]
            .as_object_mut()
            .unwrap()
            .remove("placement");
        let mut report = Report::default();
        let mut builder = Builder::default();
        builder.entity(&geometry, &mut report).unwrap();
        assert!(builder.links.is_empty());
        assert_eq!(report.losses().len(), 1);
        assert!(report.losses()[0].detail.contains("no stored placement"));
    }

    /// The sketch of cadmpeg's synthetic `design_sketch_constraints.f3d`, compared with a
    /// golden copy. Set `UPDATE_GOLDEN=1` to rewrite it after an intended change.
    #[test]
    fn a_decoded_fusion_sketch_matches_its_golden_copy() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let model = dutchman_core::read(
            dutchman_core::Format::FusionArchive,
            &root.join("../dutchman-core/tests/fixtures/design_sketch_constraints.f3d"),
            &mut Report::default(),
        )
        .unwrap();
        let wire = dutchman_core::ir_wire::to_value(&model.ir).unwrap()["model"].clone();
        let mut ctx = Context::testing(&wire);
        ctx.params = super::super::params::map(&model, &mut Report::default()).1;
        let feature = ctx.arena("features").first().unwrap();
        let sketch = map(
            feature,
            super::super::operation(feature),
            &mut ctx,
            &mut Report::default(),
        )
        .unwrap();

        let pretty = serde_json::to_string_pretty(&sketch).unwrap() + "\n";
        let golden = root.join("tests/golden/design_sketch_constraints.sketch.json");
        if std::env::var_os("UPDATE_GOLDEN").is_some() {
            std::fs::write(&golden, &pretty).unwrap();
        }
        assert_eq!(pretty, std::fs::read_to_string(&golden).unwrap());
    }
    #[test]
    fn long_elliptical_arcs_keep_every_exact_piece_for_profile_selection() {
        let mut builder = Builder::default();
        let mut arc = entity(json!({"kind":"ellipse","center":{"u":0.0,"v":0.0},
            "major_angle":0.0,"major_radius":6.0,"minor_radius":2.0,"bounds":[0.0,4.0]}));
        arc["id"] = json!("oval-arc");
        builder.entity(&arc, &mut Report::default()).unwrap();
        let Shape::Curve(curve) = builder.shapes.get("oval-arc").unwrap() else {
            return;
        };
        assert_eq!(curve.kind, "compound_conic");
        assert_eq!(curve.ids().len(), 4);
        assert_eq!(curve.pieces.len(), 4);
        assert_eq!(curve.start, curve.pieces.first().unwrap().start);
        assert_eq!(curve.end, curve.pieces.last().unwrap().end);
        assert!(curve
            .ids()
            .iter()
            .all(|id| builder.curves.iter().any(|c| c["id"] == *id)));
    }
}
