//! Sketch constraints and dimensions, as SolidCraft sketch constraints.
//!
//! Geometry is already exact (sketches are written at their solved positions), so constraints
//! carry design intent only: a constraint that does not map is dropped and reported, never a
//! reason to flatten. A dimension's value is measured from the solved geometry, so the solver
//! starts satisfied, and it is linked to its SolidCraft parameter where the source names one.

use std::collections::{BTreeMap, BTreeSet};
use std::f64::consts::{PI, TAU};

use dutchman_core::{Report, Severity};
use serde_json::{json, Value};

use super::sketch::{distance, number, Builder, Curve, Shape, P2};
use super::Context;
use crate::VersionGate;

/// The constraints of sketch `sketch_id`, mapped onto `builder`'s points and curves. What does
/// not map is reported under `label`.
pub(crate) fn map(
    sketch_id: &str,
    label: &str,
    ctx: &Context,
    builder: &mut Builder,
    report: &mut Report,
) -> Vec<Value> {
    let mut out = Vec::new();
    let mut dropped: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut total = 0usize;
    let mut position = 0usize;
    let mut mapper = Mapper { ctx, builder };
    for row in ctx
        .arena("sketch_constraints")
        .iter()
        .filter(|row| row.get("sketch").and_then(Value::as_str) == Some(sketch_id))
    {
        position += 1;
        if row.get("active").and_then(Value::as_bool) == Some(false) {
            continue;
        }
        total += 1;
        if row.get("virtual_space").and_then(Value::as_bool) == Some(true) {
            dropped
                .entry(
                    "virtual sketch space: SolidCraft has no separate virtual solver space"
                        .to_owned(),
                )
                .or_default()
                .push(constraint_label(position, row, ctx));
            continue;
        }
        let definition = row.get("definition").unwrap_or(&Value::Null);
        match mapper.map(definition) {
            Ok(mapped) => {
                let driven = row.get("driving").and_then(Value::as_bool) == Some(false);
                for mut constraint in mapped {
                    if let Some(note) = mapper.parameter_mismatch(&constraint, definition) {
                        report.push(Severity::Info, label, note);
                    }
                    if let Some(fields) = constraint.as_object_mut() {
                        if driven {
                            fields.insert("driven".to_owned(), json!(true));
                        }
                    }
                    out.push(constraint);
                }
            }
            Err(kind) => {
                fn names_chain(value: &Value, shapes: &BTreeMap<String, Shape>) -> bool {
                    match value {
                        Value::String(id) => {
                            matches!(shapes.get(id), Some(Shape::Curve(c)) if !c.pieces.is_empty())
                        }
                        Value::Array(values) => values.iter().any(|v| names_chain(v, shapes)),
                        Value::Object(fields) => fields.values().any(|v| names_chain(v, shapes)),
                        _ => false,
                    }
                }
                let name = constraint_label(position, row, ctx);
                if names_chain(definition, &mapper.builder.shapes) {
                    report.push(Severity::Info, label, format!("a constraint on an exact spline chain is not carried ({name}: {kind}); its geometry is exact"));
                } else {
                    dropped.entry(kind).or_default().push(name);
                }
            }
        }
    }
    let mut out = unheld_mirrors(out);
    for (index, constraint) in out.iter_mut().enumerate() {
        if let Some(fields) = constraint.as_object_mut() {
            fields.insert("id".to_owned(), json!(format!("k{}", index + 1)));
        }
    }
    if !dropped.is_empty() {
        let count: usize = dropped.values().map(Vec::len).sum();
        let kinds: Vec<String> = dropped
            .iter()
            .map(|(kind, names)| {
                let n = names.len();
                let listed = listed_labels(names);
                if n == 1 {
                    format!("{kind} [{listed}]")
                } else {
                    format!("{kind} ×{n} [{listed}]")
                }
            })
            .collect();
        report.push(
            Severity::Degraded,
            label,
            format!(
                "{count} of {total} constraints not carried ({}); its geometry is exact",
                kinds.join(", ")
            ),
        );
    }
    out
}

/// How many dropped constraints a reason names before it says how many more there are.
const LISTED: usize = 8;

/// Names a constraint for a person: `#N`, its position among the sketch's constraints, then
/// the source's name for it in double quotes when the source gives one (the constraint's own
/// name, or else the name of the parameter a dimension drives, such as `"d3"`). Quoted, so an
/// anonymous report hides the name and keeps the position.
fn constraint_label(position: usize, row: &Value, ctx: &Context) -> String {
    let nonblank = |value: Option<&Value>| {
        value
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .map(str::to_owned)
    };
    let definition = row.get("definition");
    let name = nonblank(row.get("name")).or_else(|| {
        ["parameter", "distance_parameter"].iter().find_map(|key| {
            let id = definition?.get(*key)?.as_str()?;
            nonblank(ctx.row("parameters", id)?.get("name"))
        })
    });
    match name {
        Some(name) => format!("#{position} \"{}\"", name.replace('"', "'")),
        None => format!("#{position}"),
    }
}

/// The first [`LISTED`] labels, then how many more were dropped for the same reason.
fn listed_labels(names: &[String]) -> String {
    let shown = names
        .iter()
        .take(LISTED)
        .cloned()
        .collect::<Vec<_>>()
        .join(", ");
    match names.len().saturating_sub(LISTED) {
        0 => shown,
        more => format!("{shown} and {more} more"),
    }
}

/// Maps one constraint definition onto the sketch's points and curves.
struct Mapper<'a, 'model> {
    ctx: &'a Context<'model>,
    builder: &'a mut Builder,
}

/// What holds one entity as the mirror image of another.
struct Mirrored {
    /// Each point and its image.
    points: Vec<(usize, usize)>,
    /// The two circles, whose radii must be held equal too.
    circles: Option<(usize, usize)>,
}

impl Mapper<'_, '_> {
    /// The SolidCraft constraints for one CADIR constraint definition (none when it is already
    /// true by construction), or the kind that did not map.
    fn map(&mut self, definition: &Value) -> Result<Vec<Value>, String> {
        let kind = definition
            .get("kind")
            .and_then(Value::as_str)
            .unwrap_or("unknown");
        let field = |key: &str| definition.get(key).unwrap_or(&Value::Null);
        let unmapped = || match kind {
            "native" => format!(
                "native {}",
                definition
                    .get("native_kind")
                    .and_then(Value::as_str)
                    .unwrap_or("constraint")
            ),
            "internal_alignment" => format!(
                "internal alignment {}",
                definition
                    .get("alignment")
                    .and_then(|value| value.get("kind"))
                    .and_then(Value::as_str)
                    .unwrap_or("helper")
            ),
            other => other.replace('_', " "),
        };
        let mapped = match kind {
            "disabled" => Some(Vec::new()),
            "projected_copy" => {
                self.copy_relation(field("source"), field("result"), None, 0.0, [0.0, 0.0])
            }
            "rectangular_pattern" => self.rectangular_pattern(field("pattern")),
            "circular_pattern" => self.circular_pattern(field("pattern")),
            "linear_pattern" => self.linear_pattern(definition),
            "offset" => self.offset(definition),
            "same_coordinate" => self.same_coordinate(field("relation")),
            "point_coordinate_values" => self.point_coordinate_values(definition),
            "at_intersection" => self.intersection(definition),
            "coradial" => self
                .pair("concentric", definition, &["circle", "arc"])
                .zip(self.equal(definition))
                .map(|(mut center, radius)| {
                    center.extend(radius);
                    center
                }),
            "tangent_loci" => self.tangent_loci(definition),
            "curvature" => self.curvature(definition),
            "point_symmetric" => self.point_symmetric(definition),
            "polygon" => self.polygon(field("polygon")),
            "distance_loci_value" => self.loci_distance("distance_loci", definition),
            "repeated_distance" => self.repeated_distance(definition),
            "repeated_length" | "repeated_radius" | "repeated_diameter" => {
                self.repeated(kind, definition)
            }
            "parallel_line_set_distance" => self.line_set_distance(definition),
            "arc_angle" => self.arc_angle(definition),
            "polar_distance" => self.polar_distance(definition),
            "equal_distance" => self.equal_distance(definition),
            "midpoint_coordinate" => self.midpoint_coordinate(definition),
            "coincident" => self.entity_coincident(field("entities")),
            "coincident_loci" => field("loci").as_array().and_then(|loci| {
                match loci
                    .iter()
                    .map(|l| self.point(l))
                    .collect::<Option<Vec<_>>>()
                {
                    Some(points) => Some(coincident(&points)),
                    None => self
                        .center_alignment(loci)
                        .or_else(|| self.loci_on_curve(loci))
                        .or_else(|| {
                            let entities: Option<Vec<_>> = loci
                                .iter()
                                .map(|locus| {
                                    (locus.get("kind")?.as_str()? == "entity")
                                        .then(|| locus.get("value").cloned())
                                        .flatten()
                                })
                                .collect();
                            self.entity_coincident(&json!(entities?))
                        }),
                }
            }),
            "point_on_object" => {
                let p = self.point(field("point"));
                match (p, self.shape(field("entity"))) {
                    (Some(p), Some(Shape::Curve(c)))
                        if !matches!(c.kind, "compound_conic" | "compound_spline") =>
                    {
                        Some(vec![
                            json!({"type": "point_on_curve", "p": p, "c": c.index}),
                        ])
                    }
                    (Some(p), Some(Shape::Point(q))) => Some(coincident(&[p, *q])),
                    _ => None,
                }
            }
            "midpoint" => self
                .point(field("point"))
                .zip(self.curve(field("entity"), &["line"]))
                .map(|(p, l)| vec![json!({"type": "midpoint", "p": p, "l": l.index})]),
            "concentric" => self.concentric(definition),
            "collinear" => self.pair("collinear", definition, &["line"]),
            "parallel" => self.pair("parallel", definition, &["line"]),
            "perpendicular" => self.pair("perpendicular", definition, &["line"]),
            "tangent" => self.pair(
                "tangent",
                definition,
                &["line", "circle", "arc", "spline", "conic"],
            ),
            "equal" => self.equal(definition),
            "horizontal" | "vertical" => self
                .curve(field("entity"), &["line"])
                .map(|l| vec![json!({"type": kind, "l": l.index})]),
            "fixed" => match self.shape(field("entity")).cloned() {
                Some(Shape::Point(p)) => Some(vec![json!({"type": "fix", "p": p})]),
                Some(Shape::Curve(c)) => {
                    let count = if c.kind == "compound_conic" {
                        4
                    } else {
                        c.pieces.len().max(1)
                    };
                    (c.index..c.index + count)
                        .map(|index| self.builder.fix_curve(index))
                        .collect::<Option<Vec<_>>>()
                        .map(|_| Vec::new())
                }
                _ => None,
            },
            "symmetric" => self.symmetric(definition),
            "distance_loci" | "horizontal_distance" | "vertical_distance" => {
                self.loci_distance(kind, definition)
            }
            "distance" => self.entity_distance(definition),
            "radius" | "diameter" => self.radius(kind, definition),
            "angle" => self.angle(definition),
            "angle_to_axis" => self.angle_to_axis(definition),
            "native" => self.native(definition),
            _ => None,
        };
        mapped.ok_or_else(|| {
            let reason = match kind {
                "angle_difference" | "scalar_equality" => "solver scalar identities have no sketch entity binding",
                "snells_law" => "SolidCraft has no refraction constraint",
                "weight" => "SolidCraft has no driving rational spline weight dimension",
                "ellipse_angle" => "SolidCraft has no elliptical parameter sweep dimension",
                "internal_alignment" => "the source helper relation has no matching SolidCraft constraint",
                "midpoint_coordinate" => "requires two resolved point loci and a matching solved coordinate",
                "equal_distance" => "requires two resolved point pairs for equal-length construction carriers",
                "polar_distance" => "requires resolved points and a displacement matching their solved positions",
                "rectangular_pattern" | "circular_pattern" | "linear_pattern" => "requires resolved matching instances, no driving count or span parameters, and at most 500 instances per direction",
                "offset" => "requires pairs of parallel lines, or of concentric circles or arcs, at the stated distance; concentric pairs need SolidCraft 0.69.0 or newer",
                "projected_copy" => "requires matching resolved point or curve carriers; no external projection link can be reconstructed",
                "spline_group" => "SolidCraft has no source spline helper group constraint",
                "text_frame" | "text_path" | "text" => "the source text has no mapped SolidCraft text link",
                "group" => "SolidCraft has no source construction handle constraint",
                "native" if definition.get("outside").is_some() =>
                    "SolidCraft holds no link from this sketch to that geometry",
                "symmetric" => "its pair does not mirror in the solved sketch about a sketch line, or about a default plane seen edge-on",
                "distance_loci" => "its operands or value cannot be expressed; a distance to a circle or arc must match the solved gap and needs SolidCraft 0.69.0 or newer",
                "native" if matches!(definition.get("native_kind").and_then(Value::as_str),
                    Some("angle_difference" | "scalar_equality")) =>
                    "solver scalar identities have no sketch entity binding",
                "native" => "its native operands have no resolved neutral relation",
                "distance" => "requires a resolved line length, point pair, point and line, or parallel line pair; nonparallel line spacing and unresolved external entities have no unambiguous distance; its value must match the solved line or endpoint measurement",
                "coincident" => "requires resolved points or a point and curve; curve-only entity loci do not identify which points must coincide",
                _ => "its operands or dimension value cannot be expressed by this SolidCraft constraint",
            };
            format!("{}: {reason}", unmapped())
        })
    }

    /// A native relation the built sketch proves. Only its kind, entities and parameter are
    /// read, never its raw operands, flags or state: an Inventor circle center alignment
    /// between a circle or arc and a point is kept when that point is the curve's own center,
    /// an Inventor angle dimension between two lines when its parameter's value names
    /// exactly one of the angles the solved lines make, and an Inventor distance dimension
    /// measured to an axis line when its parameter is twice the solved distance.
    fn native(&self, definition: &Value) -> Option<Vec<Value>> {
        let kind = definition.get("native_kind")?.as_str()?;
        let [first, second] = definition.get("entities")?.as_array()?.as_slice() else {
            return None;
        };
        if kind == "angle_dimension" {
            return self.native_angle(first, second, definition.get("parameter")?);
        }
        if kind == "axis_distance_dimension" {
            return self.native_axis_distance(first, second, definition);
        }
        if kind != "circle_center_alignment" {
            return None;
        }
        match (self.shape(first)?, self.shape(second)?) {
            (Shape::Curve(c), Shape::Point(p)) | (Shape::Point(p), Shape::Curve(c))
                if matches!(c.kind, "circle" | "arc") && c.center == Some(*p) =>
            {
                Some(Vec::new())
            }
            _ => None,
        }
    }

    /// An Inventor angle dimension between two lines. The source keeps which of the angles
    /// between the lines it shows in native flags Dutchman does not read, so the parameter's
    /// value must name exactly one way to state the angle the solved lines make. An angle
    /// with no value, or a multiple of a right angle (where an angle and its supplement both
    /// fit), is not carried, so the parameter never drives the other angle.
    fn native_angle(&self, first: &Value, second: &Value, parameter: &Value) -> Option<Vec<Value>> {
        let definition = json!({"first": first, "second": second, "parameter": parameter});
        let a = self.curve(first, &["line"])?;
        let b = self.curve(second, &["line"])?;
        let measured = signed_angle(self.direction(a)?, self.direction(b)?)?;
        let value = self.angle_value(&definition)?;
        if angle_statements(measured, value).count() != 1 {
            return None;
        }
        self.angle(&definition)
    }

    /// An Inventor distance dimension measured to an axis line, whose parameter is twice the
    /// distance between its operands. It is kept as that distance, driven by half the
    /// parameter, only when the parameter's value is exactly twice the nonzero perpendicular
    /// distance the solved sketch shows between a point and a line, or between two parallel
    /// lines. `half_of` names the source parameter until `params::unsigned_dimensions` gives
    /// the half a parameter of its own, so the constraint never names the source itself.
    fn native_axis_distance(
        &self,
        first: &Value,
        second: &Value,
        definition: &Value,
    ) -> Option<Vec<Value>> {
        let source = self.param(definition)?;
        let expected = self.distance_value(definition)?;
        let (mut out, p, line) = match (self.shape(first)?, self.shape(second)?) {
            (Shape::Point(p), Shape::Curve(c)) | (Shape::Curve(c), Shape::Point(p))
                if c.kind == "line" =>
            {
                (Vec::new(), *p, c)
            }
            _ => {
                let a = self.curve(first, &["line"])?;
                let b = self.curve(second, &["line"])?;
                let u = self.direction(a)?;
                let v = self.direction(b)?;
                let scale = u[0].hypot(u[1]) * v[0].hypot(v[1]);
                if scale <= 1e-12 || (u[0] * v[1] - u[1] * v[0]).abs() > scale * 1e-9 {
                    return None;
                }
                let parallel = json!({"type": "parallel", "a": a.index, "b": b.index});
                (vec![parallel], a.start?, b)
            }
        };
        let value = point_line(
            self.position(p)?,
            self.position(line.start?)?,
            self.position(line.end?)?,
        )?;
        let coincident = super::sketch::COINCIDENT;
        if value <= coincident || (expected - 2.0 * value).abs() > coincident {
            return None;
        }
        out.push(json!({
            "type": "point_line_distance",
            "p": p,
            "l": line.index,
            "value": value,
            "half_of": source,
        }));
        Some(out)
    }

    fn shape_points(&self, entity: &Value) -> Option<Vec<usize>> {
        match self.shape(entity)? {
            Shape::Point(p) => Some(vec![*p]),
            Shape::Collapsed(_) => None,
            Shape::Center(_) => None,
            Shape::Curve(c) => {
                let row = self.builder_curve(c.index)?;
                if c.kind == "compound_spline" {
                    return c
                        .pieces
                        .iter()
                        .map(|piece| {
                            self.builder_curve(piece.index)?
                                .get("pts")?
                                .as_array()?
                                .iter()
                                .map(|p| usize::try_from(p.as_u64()?).ok())
                                .collect::<Option<Vec<_>>>()
                        })
                        .collect::<Option<Vec<_>>>()
                        .map(|pieces| {
                            pieces
                                .into_iter()
                                .enumerate()
                                .flat_map(|(index, points)| {
                                    points.into_iter().skip(usize::from(index > 0))
                                })
                                .collect()
                        });
                }
                if c.kind == "spline" {
                    return row
                        .get("pts")?
                        .as_array()?
                        .iter()
                        .map(|p| usize::try_from(p.as_u64()?).ok())
                        .collect();
                }
                let keys: &[&str] = match c.kind {
                    "line" => &["a", "b"],
                    "circle" => &["c"],
                    "arc" => &["c", "a", "b"],
                    "ellipse" => &["c", "m"],
                    "conic" => &["a", "b", "apex"],
                    _ => return None,
                };
                keys.iter()
                    .map(|key| usize::try_from(row.get(*key)?.as_u64()?).ok())
                    .collect()
            }
        }
    }

    fn copy_relation(
        &self,
        source: &Value,
        result: &Value,
        center: Option<usize>,
        angle: f64,
        offset: P2,
    ) -> Option<Vec<Value>> {
        let a = self.shape(source)?;
        let b = self.shape(result)?;
        let mut out = Vec::new();
        match (a, b) {
            (Shape::Point(_), Shape::Point(_)) => {}
            (Shape::Curve(a), Shape::Curve(b)) if a.kind == b.kind => {
                let first = self.builder_curve(a.index)?;
                let second = self.builder_curve(b.index)?;
                if a.kind == "conic" && first.get("rho") != second.get("rho") {
                    return None;
                }
                if a.kind == "compound_spline"
                    && (a.pieces.len() != b.pieces.len()
                        || a.pieces.iter().zip(&b.pieces).any(|(a, b)| {
                            self.builder_curve(a.index).and_then(|c| c.get("degree"))
                                != self.builder_curve(b.index).and_then(|c| c.get("degree"))
                        }))
                {
                    return None;
                }
                if a.kind == "spline" && first.get("degree") != second.get("degree") {
                    return None;
                }
                if matches!(a.kind, "circle" | "ellipse") {
                    if (number(first.get("r"))? - number(second.get("r"))?).abs() > 1e-6 {
                        return None;
                    }
                    out.push(json!({"type": "pattern_radius", "a": a.index, "b": b.index}));
                }
            }
            _ => return None,
        }
        let source = self.shape_points(source)?;
        let result = self.shape_points(result)?;
        if source.len() != result.len() || angle.abs() > TAU {
            return None;
        }
        let c = match center {
            Some(p) => self.position(p)?,
            None => [0.0, 0.0],
        };
        for (p, q) in source.into_iter().zip(result) {
            let at = self.position(p)?;
            let d = [at[0] - c[0], at[1] - c[1]];
            let expected = [
                c[0] + d[0] * angle.cos() - d[1] * angle.sin() + offset[0],
                c[1] + d[0] * angle.sin() + d[1] * angle.cos() + offset[1],
            ];
            if distance(expected, self.position(q)?) > 1e-6 {
                return None;
            }
            if p != q {
                out.push(
                    json!({"type": "pattern_point", "p": p, "q": q, "center": center,
                    "angle": angle, "offset": offset, "directions": [null, null]}),
                );
            }
        }
        Some(out)
    }

    fn rectangular_pattern(&self, pattern: &Value) -> Option<Vec<Value>> {
        let directions = pattern.get("directions")?.as_array()?;
        let displacement = |direction: &Value| {
            if direction.get("distance").is_some_and(|v| !v.is_null())
                || direction
                    .get("count_parameter")
                    .is_some_and(|v| !v.is_null())
            {
                return None;
            }
            let dir = direction.get("direction")?.as_array()?;
            let spacing = number(direction.get("spacing"))?;
            Some([
                number(dir.first())? * spacing,
                number(dir.get(1))? * spacing,
            ])
        };
        let first = displacement(directions.first()?)?;
        let second = displacement(directions.get(1)?)?;
        let rows = pattern.get("rows")?.as_array()?;
        let seed = rows
            .first()?
            .as_array()?
            .first()?
            .get("entities")?
            .as_array()?;
        if rows.len() > 500
            || rows
                .iter()
                .any(|row| row.as_array().is_none_or(|row| row.len() > 500))
        {
            return None;
        }
        let mut out = Vec::new();
        for (i, row) in rows.iter().enumerate() {
            for (j, instance) in row.as_array()?.iter().enumerate() {
                if i == 0 && j == 0 {
                    continue;
                }
                let entities = instance.get("entities")?.as_array()?;
                if entities.len() != seed.len() {
                    return None;
                }
                let offset = [
                    first[0] * i as f64 + second[0] * j as f64,
                    first[1] * i as f64 + second[1] * j as f64,
                ];
                for (a, b) in seed.iter().zip(entities) {
                    out.extend(self.copy_relation(a, b, None, 0.0, offset)?);
                }
            }
        }
        Some(out)
    }

    fn circular_pattern(&self, pattern: &Value) -> Option<Vec<Value>> {
        if ["angle_parameter", "count_parameter"]
            .iter()
            .any(|key| pattern.get(*key).is_some_and(|v| !v.is_null()))
        {
            return None;
        }
        let center = pattern.get("center")?;
        let center = if center.is_string() {
            self.point(&json!({"kind": "entity", "value": center}))?
        } else {
            self.point(center)?
        };
        let seed = pattern.get("seed")?.as_array()?;
        let instances = pattern.get("instances")?.as_array()?;
        if instances.len() >= 500 {
            return None;
        }
        let mut out = Vec::new();
        for instance in instances {
            let angle = number(instance.get("angle"))?;
            let entities = instance.get("entities")?.as_array()?;
            if entities.len() != seed.len() {
                return None;
            }
            for (a, b) in seed.iter().zip(entities) {
                out.extend(self.copy_relation(a, b, Some(center), angle, [0.0, 0.0])?);
            }
        }
        Some(unique(out))
    }

    /// Copies in equal steps along a sketch line. Each copied point is stated as a displacement
    /// along that line, so the copies follow it when it turns.
    fn linear_pattern(&self, pattern: &Value) -> Option<Vec<Value>> {
        let line = self.curve(pattern.get("line")?, &["line"])?;
        let [u, v] = self.direction(line)?;
        let length = u.hypot(v);
        let reversed = pattern.get("reversed").and_then(Value::as_bool) == Some(true);
        let pitch = number(pattern.get("pitch"))? * if reversed { -1.0 } else { 1.0 };
        let seed = pattern.get("seed")?.as_array()?;
        let instances = pattern.get("instances")?.as_array()?;
        if length <= 1e-12 || instances.len() >= 500 {
            return None;
        }
        let mut out = Vec::new();
        for instance in instances {
            let along = pitch * number(instance.get("index"))?;
            let offset = [u / length * along, v / length * along];
            let entities = instance.get("entities")?.as_array()?;
            if entities.len() != seed.len() {
                return None;
            }
            for (a, b) in seed.iter().zip(entities) {
                for mut constraint in self.copy_relation(a, b, None, 0.0, offset)? {
                    let fields = constraint.as_object_mut()?;
                    if fields.contains_key("offset") {
                        fields.insert("offset".to_owned(), json!([0.0, 0.0]));
                        fields.insert(
                            "directions".to_owned(),
                            json!([[line.index, [along, 0.0]], null]),
                        );
                    }
                    out.push(constraint);
                }
            }
        }
        Some(unique(out))
    }

    /// The line a mirror is about: two points of it in the sketch, and the sketch curve when
    /// it is one.
    fn mirror_line(&self, axis: &Value) -> Option<([P2; 2], Option<&Curve>)> {
        // A sketch line is named by its id alone.
        if axis.is_string() {
            let line = self.curve(axis, &["line"])?;
            let ends = [self.position(line.start?)?, self.position(line.end?)?];
            return Some((ends, Some(line)));
        }
        let name = axis.get("value")?;
        match axis.get("kind")?.as_str()? {
            "sketch_axis" => {
                let [u, v] = match name.as_str()? {
                    "x_axis" => [1.0, 0.0],
                    "y_axis" => [0.0, 1.0],
                    _ => return None,
                };
                Some(([[u, v], [2.0 * u, 2.0 * v]], None))
            }
            // A default plane shows as a line where its normal lies in the sketch plane.
            "principal" => {
                let across = match name.as_str()? {
                    "yz_plane" => 0,
                    "xz_plane" => 1,
                    "xy_plane" => 2,
                    _ => return None,
                };
                let [origin, x, y] = self.builder.frame?;
                let (o, u, v) = (*origin.get(across)?, *x.get(across)?, *y.get(across)?);
                if (u * u + v * v - 1.0).abs() > 1e-9 {
                    return None;
                }
                let foot = [-o * u, -o * v];
                let at = |along: f64| [foot[0] - along * v, foot[1] + along * u];
                Some(([at(1.0), at(2.0)], None))
            }
            _ => None,
        }
    }

    /// What holds `first` as the mirror image of `second` in the line through `ends`, where the
    /// solved sketch shows it.
    fn mirrored_points(&self, first: &Value, second: &Value, ends: [P2; 2]) -> Option<Mirrored> {
        let mirrors = |p: usize, q: usize| {
            let (at, to) = (self.position(p)?, self.position(q)?);
            Some(distance(reflect(at, ends)?, to) <= super::sketch::COINCIDENT)
        };
        let all =
            |pairs: &[(usize, usize)]| pairs.iter().all(|&(p, q)| mirrors(p, q) == Some(true));
        let mut circles = None;
        let points = match (self.point(first), self.point(second)) {
            (Some(p), Some(q)) => vec![(p, q)],
            (None, None) => {
                let whole = |locus: &Value| {
                    if locus.get("kind")?.as_str()? != "entity" {
                        return None;
                    }
                    self.curve(locus.get("value")?, &["line", "circle", "arc"])
                };
                let (a, b) = (whole(first)?, whole(second)?);
                match (a.kind, b.kind) {
                    ("line", "line") => {
                        let straight = vec![(a.start?, b.start?), (a.end?, b.end?)];
                        let turned = vec![(a.start?, b.end?), (a.end?, b.start?)];
                        if all(&straight) {
                            straight
                        } else {
                            turned
                        }
                    }
                    ("circle", "circle") => {
                        let radius = |c: &Curve| number(self.builder_curve(c.index)?.get("r"));
                        if (radius(a)? - radius(b)?).abs() > super::sketch::COINCIDENT {
                            return None;
                        }
                        circles = Some((a.index, b.index));
                        vec![(a.center?, b.center?)]
                    }
                    ("arc", "arc") => {
                        // Both run counterclockwise as written, so a mirror swaps their ends.
                        let end = |c: &Curve, key: &str| {
                            usize::try_from(self.builder_curve(c.index)?.get(key)?.as_u64()?).ok()
                        };
                        vec![
                            (a.center?, b.center?),
                            (end(a, "a")?, end(b, "b")?),
                            (end(a, "b")?, end(b, "a")?),
                        ]
                    }
                    _ => return None,
                }
            }
            _ => return None,
        };
        all(&points).then_some(Mirrored { points, circles })
    }

    /// Two points, lines, circles or arcs mirrored about a line, written only where the solved
    /// sketch shows the mirror.
    fn symmetric(&mut self, definition: &Value) -> Option<Vec<Value>> {
        let (ends, line) = self.mirror_line(definition.get("axis")?)?;
        let line = line.map(|line| (line.index, line.start, line.end));
        let mirrored =
            self.mirrored_points(definition.get("first")?, definition.get("second")?, ends)?;
        let (l, start, end) = match line {
            Some(line) => line,
            None => (self.axis(ends)?, None, None),
        };
        let mut out = Vec::new();
        if let Some((a, b)) = mirrored.circles.filter(|(a, b)| a != b) {
            out.push(json!({"type": "equal", "a": a, "b": b, "mirrored": true}));
        }
        for (p, q) in mirrored.points {
            if p != q {
                out.push(json!({"type": "symmetric", "p": p, "q": q, "l": l}));
            } else if start != Some(p) && end != Some(p) {
                // One point that is its own image stays on the line.
                out.push(json!({"type": "point_on_curve", "p": p, "c": l, "mirrored": true}));
            }
        }
        Some(out)
    }

    /// The fixed construction line through `ends`, drawn once.
    fn axis(&mut self, ends: [P2; 2]) -> Option<usize> {
        let [from, to] = ends;
        let drawn = self.builder.axes.iter().copied().find(|&index| {
            let Some(row) = self.builder_curve(index) else {
                return false;
            };
            ["a", "b"].iter().zip([from, to]).all(|(key, at)| {
                row.get(*key)
                    .and_then(Value::as_u64)
                    .and_then(|p| self.position(usize::try_from(p).ok()?))
                    .is_some_and(|p| distance(p, at) <= super::sketch::COINCIDENT)
            })
        });
        if drawn.is_some() {
            return drawn;
        }
        let a = self.builder.own_point(from);
        let b = self.builder.own_point(to);
        let line = self.carrier(a, b)?;
        self.builder.fix_curve(line)?;
        self.builder.axes.push(line);
        Some(line)
    }

    /// The center point and radius of the circle or arc the source entity `id` became.
    fn round(&self, id: &Value) -> Option<(usize, usize, f64)> {
        let c = self.curve(id, &["circle", "arc"])?;
        let center = c.center?;
        let radius = if c.kind == "circle" {
            number(self.builder_curve(c.index)?.get("r"))?
        } else {
            distance(self.position(center)?, self.position(c.start?)?)
        };
        Some((c.index, center, radius))
    }

    /// Whether the dimension's parameter states what the solved sketch measures.
    fn states(&self, definition: &Value, measured: f64) -> Option<()> {
        ((self.distance_value(definition)? - measured).abs() <= super::sketch::COINCIDENT)
            .then_some(())
    }

    /// A distance to the edge of a circle or arc, from a point or from another circle or arc.
    /// It is written only when the stated value is the gap the solved sketch shows.
    fn circle_distance(
        &self,
        first: &Value,
        second: &Value,
        definition: &Value,
    ) -> Option<Vec<Value>> {
        if !VersionGate::SketchCircleDistance.supported(self.ctx.target_version) {
            return None;
        }
        let whole = |locus: &Value| {
            (locus.get("kind")?.as_str()? == "entity")
                .then(|| self.round(locus.get("value")?))
                .flatten()
        };
        let near = super::sketch::COINCIDENT;
        let (constraint, measured) = match (whole(first), whole(second)) {
            (Some((a, center_a, ra)), Some((b, center_b, rb))) => {
                let between = distance(self.position(center_a)?, self.position(center_b)?);
                let (circles, gap) = if between >= ra + rb - near {
                    ("apart", between - ra - rb)
                } else if between <= (ra - rb).abs() + near {
                    ("nested", (ra - rb).abs() - between)
                } else {
                    return None;
                };
                let gap = gap.max(0.0);
                let mut row =
                    json!({"type": "circle_circle_distance", "a": a, "b": b, "value": gap});
                if circles != "apart" {
                    row.as_object_mut()?
                        .insert("circles".to_owned(), json!(circles));
                }
                (row, gap)
            }
            (Some(round), None) | (None, Some(round)) => {
                let (c, center, radius) = round;
                let p = self.point(if whole(first).is_some() {
                    second
                } else {
                    first
                })?;
                let away = distance(self.position(p)?, self.position(center)?);
                // Every point of the circle is nearest to its center, which fixes no direction.
                if away <= near {
                    return None;
                }
                let value = (away - radius).abs();
                let mut row =
                    json!({"type": "point_circle_distance", "p": p, "c": c, "value": value});
                if away < radius {
                    row.as_object_mut()?
                        .insert("inside".to_owned(), json!(true));
                }
                (row, value)
            }
            (None, None) => return None,
        };
        self.states(definition, measured)?;
        Some(self.dimension(constraint, definition))
    }

    /// The pairs of an offset, each held at the distance the solved sketch shows: parallel
    /// lines by their spacing, concentric circles or arcs by the gap between them. A pair that
    /// does not show the stated distance refuses the whole relation.
    fn offset(&self, definition: &Value) -> Option<Vec<Value>> {
        let near = super::sketch::COINCIDENT;
        let bound = definition.get("parameter").is_some_and(|v| !v.is_null());
        let mut out = Vec::new();
        for pair in definition.get("pairs")?.as_array()? {
            let [source, result] = pair.as_array()?.as_slice() else {
                return None;
            };
            let (constraint, measured) = if let (Some(a), Some(b)) =
                (self.curve(source, &["line"]), self.curve(result, &["line"]))
            {
                let (from, to) = (self.position(a.start?)?, self.position(a.end?)?);
                let value = point_line(self.position(b.start?)?, from, to)?;
                let other = point_line(self.position(b.end?)?, from, to)?;
                let (u, v) = (self.direction(a)?, self.direction(b)?);
                let scale = u[0].hypot(u[1]) * v[0].hypot(v[1]);
                if scale <= 1e-12
                    || (u[0] * v[1] - u[1] * v[0]).abs() > scale * 1e-9
                    || (value - other).abs() > near
                {
                    return None;
                }
                out.push(json!({"type": "parallel", "a": a.index, "b": b.index}));
                let row = json!({"type": "point_line_distance", "p": b.start?, "l": a.index,
                    "value": value});
                (row, value)
            } else {
                if !VersionGate::SketchCircleDistance.supported(self.ctx.target_version) {
                    return None;
                }
                let (a, center_a, ra) = self.round(source)?;
                let (b, center_b, rb) = self.round(result)?;
                if distance(self.position(center_a)?, self.position(center_b)?) > near {
                    return None;
                }
                if center_a != center_b {
                    out.push(json!({"type": "concentric", "a": a, "b": b}));
                }
                let value = (ra - rb).abs();
                let row = json!({"type": "circle_circle_distance", "a": a, "b": b,
                    "value": value, "circles": "nested"});
                (row, value)
            };
            if measured <= near {
                return None;
            }
            if bound {
                self.states(definition, measured)?;
            } else if (number(definition.get("distance"))?.abs() - measured).abs() > near {
                // The sign only says on which side the result lies, which the solved sketch shows.
                return None;
            }
            out.extend(self.dimension(constraint, definition));
        }
        (!out.is_empty()).then_some(out)
    }

    /// A construction carrier lets SolidCraft express relations between existing loci
    /// without replacing the profile's original entities.
    fn carrier(&mut self, p: usize, q: usize) -> Option<usize> {
        if p == q {
            return None;
        }
        let l = self.builder.curve_count();
        self.builder.curve(
            None,
            "l",
            true,
            json!({"type": "line", "a": p, "b": q}),
            &[],
        );
        Some(l)
    }

    fn polar_distance(&mut self, definition: &Value) -> Option<Vec<Value>> {
        let p = self.point(definition.get("first")?)?;
        let q = self.point(definition.get("second")?)?;
        let value = number(definition.get("distance"))?;
        if value <= 1e-12 {
            return Some(coincident(&[p, q]));
        }
        let a = self.position(p)?;
        let b = self.position(q)?;
        let angle = number(definition.get("angle"))?;
        if (distance(a, b) - value).abs() > 1e-6
            || wrap((b[1] - a[1]).atan2(b[0] - a[0]) - angle).abs() > ANGLE_TOLERANCE
        {
            return None;
        }
        let l = self.carrier(p, q)?;
        let mut dimension = definition.clone();
        dimension.as_object_mut()?.insert(
            "parameter".to_owned(),
            definition
                .get("distance_parameter")
                .cloned()
                .unwrap_or(Value::Null),
        );
        let mut out = self.dimension(
            json!({"type": "length", "l": l, "value": value}),
            &dimension,
        );
        out.push(json!({"type": "line_angle", "l": l, "value": angle}));
        Some(out)
    }

    fn equal_distance(&mut self, definition: &Value) -> Option<Vec<Value>> {
        let pair = |key| {
            let pair = definition.get(key)?;
            Some((
                self.point(pair.get("first")?)?,
                self.point(pair.get("second")?)?,
            ))
        };
        let (p, q) = pair("first")?;
        let (r, s) = pair("second")?;
        if p == q || r == s {
            return Some([coincident(&[p, q]), coincident(&[r, s])].concat());
        }
        let a = self.carrier(p, q)?;
        let b = self.carrier(r, s)?;
        Some(vec![json!({"type": "equal", "a": a, "b": b})])
    }

    fn midpoint_coordinate(&mut self, definition: &Value) -> Option<Vec<Value>> {
        let p = self.point(definition.get("first")?)?;
        let q = self.point(definition.get("second")?)?;
        let a = self.position(p)?;
        let b = self.position(q)?;
        let midpoint = [a[0] * 0.5 + b[0] * 0.5, a[1] * 0.5 + b[1] * 0.5];
        let (axis, kind) = match definition.get("axis")?.as_str()? {
            "u" => (0, "distance_x"),
            "v" => (1, "distance_y"),
            _ => return None,
        };
        let value = number(definition.get("value"))?;
        if (midpoint.get(axis)? - value).abs() > 1e-6 {
            return None;
        }
        let (point, mut out) = if p == q {
            (p, Vec::new())
        } else {
            let l = self.carrier(p, q)?;
            let point = self.builder.own_point(midpoint);
            (point, vec![json!({"type": "midpoint", "p": point, "l": l})])
        };
        out.push(json!({"type": kind, "p": 0, "q": point, "value": value.abs()}));
        Some(out)
    }

    fn same_coordinate(&self, relation: &Value) -> Option<Vec<Value>> {
        let p = self.point(relation.get("first")?)?;
        let q = self.point(relation.get("second")?)?;
        if p == q {
            return Some(Vec::new());
        }
        // A point level with the origin was proven by nothing but the solved sketch.
        if p == 0 || q == 0 {
            let coordinate = usize::from(relation.get("axis")?.as_str()? == "v");
            let apart = self.position(p)?.get(coordinate)? - self.position(q)?.get(coordinate)?;
            if apart.abs() > super::sketch::COINCIDENT {
                return None;
            }
        }
        let kind = match relation.get("axis")?.as_str()? {
            "u" => "vertical_points",
            "v" => "horizontal_points",
            _ => return None,
        };
        Some(vec![json!({"type": kind, "p": p, "q": q})])
    }

    fn point_coordinate_values(&self, definition: &Value) -> Option<Vec<Value>> {
        let p = self.point(definition.get("point")?)?;
        let values = definition.get("values")?.as_array()?;
        let [u, v] = self.position(p)?;
        if (number(values.first())? - u).abs() > 1e-6 || (number(values.get(1))? - v).abs() > 1e-6 {
            return None;
        }
        // A point held at the sketch origin is coincident with SolidCraft's own origin point,
        // as drawing it there would make it; anywhere else it is fixed in place.
        if p != 0 && u.abs() <= 1e-6 && v.abs() <= 1e-6 {
            return Some(coincident(&[p, 0]));
        }
        Some(vec![json!({"type": "fix", "p": p})])
    }

    fn intersection(&self, definition: &Value) -> Option<Vec<Value>> {
        let p = self.point(definition.get("point")?)?;
        ["first", "second"]
            .into_iter()
            .map(|key| {
                let c = self.curve(
                    definition.get(key)?,
                    &["line", "circle", "arc", "ellipse", "spline", "conic"],
                )?;
                Some(json!({"type": "point_on_curve", "p": p, "c": c.index}))
            })
            .collect()
    }

    fn concentric(&self, definition: &Value) -> Option<Vec<Value>> {
        let a = self.curve(
            definition.get("first")?,
            &["circle", "arc", "ellipse", "compound_conic"],
        )?;
        let b = self.curve(
            definition.get("second")?,
            &["circle", "arc", "ellipse", "compound_conic"],
        )?;
        // SolidCraft's Concentric accepts circular curves only; shared centers also
        // express the neutral relation for ellipses.
        if matches!(a.kind, "ellipse" | "compound_conic")
            || matches!(b.kind, "ellipse" | "compound_conic")
        {
            Some(coincident(&[a.center?, b.center?]))
        } else {
            self.pair("concentric", definition, &["circle", "arc"])
        }
    }

    fn tangent_loci(&self, definition: &Value) -> Option<Vec<Value>> {
        let first = definition.get("first")?;
        let second = definition.get("second")?;
        let endpoint = |locus: &Value| {
            matches!(
                locus.get("kind").and_then(Value::as_str),
                Some("start" | "end")
            )
        };
        if !endpoint(first) || !endpoint(second) {
            return None;
        }
        let p = self.point(first)?;
        let q = self.point(second)?;
        let endpoint_curve = |locus: &Value| {
            let Shape::Curve(curve) = self.shape(locus.get("value")?)? else {
                return None;
            };
            let piece = if curve.pieces.is_empty() {
                curve
            } else if locus.get("kind")?.as_str()? == "start" {
                curve.pieces.first()?
            } else {
                curve.pieces.last()?
            };
            matches!(piece.kind, "line" | "arc" | "spline" | "conic").then_some(piece)
        };
        let a = endpoint_curve(first)?;
        let b = endpoint_curve(second)?;
        let kind = if a.kind == "line" && b.kind == "line" {
            "collinear"
        } else {
            "tangent"
        };
        let mut out = vec![json!({"type": kind, "a": a.index, "b": b.index})];
        out.extend(coincident(&[p, q]));
        Some(out)
    }

    fn curvature(&self, definition: &Value) -> Option<Vec<Value>> {
        self.pair("smooth", definition, &["line", "arc", "spline", "conic"])
    }

    fn point_symmetric(&mut self, definition: &Value) -> Option<Vec<Value>> {
        let p = self.point(definition.get("first")?)?;
        let q = self.point(definition.get("second")?)?;
        let center = self.point(definition.get("center")?)?;
        let a = self.position(p)?;
        let b = self.position(q)?;
        if distance(
            self.position(center)?,
            [a[0] * 0.5 + b[0] * 0.5, a[1] * 0.5 + b[1] * 0.5],
        ) > 1e-6
        {
            return None;
        }
        if p == q {
            return Some(coincident(&[p, center]));
        }
        let l = self.builder.curve_count();
        self.builder.curve(
            None,
            "l",
            true,
            json!({"type": "line", "a": p, "b": q}),
            &[],
        );
        Some(vec![json!({"type": "midpoint", "p": center, "l": l})])
    }

    fn polygon(&mut self, polygon: &Value) -> Option<Vec<Value>> {
        let lines: Vec<Curve> = polygon
            .get("entities")?
            .as_array()?
            .iter()
            .map(|id| self.curve(id, &["line"]).cloned())
            .collect::<Option<_>>()?;
        if !(3..=200).contains(&lines.len()) {
            return None;
        }
        let mut corners = Vec::new();
        let mut degrees = BTreeMap::new();
        for line in &lines {
            for p in [line.start?, line.end?] {
                *degrees.entry(p).or_insert(0usize) += 1;
                if !corners.contains(&p) {
                    corners.push(p);
                }
            }
        }
        if corners.len() != lines.len() || degrees.values().any(|n| *n != 2) {
            return None;
        }
        let positions: Vec<P2> = corners
            .iter()
            .map(|p| self.position(*p))
            .collect::<Option<_>>()?;
        let center = positions
            .iter()
            .fold([0.0, 0.0], |[x, y], p| [x + p[0], y + p[1]])
            .map(|v| v / positions.len() as f64);
        let radius =
            positions.iter().map(|p| distance(*p, center)).sum::<f64>() / positions.len() as f64;
        let length = lines
            .first()
            .and_then(|l| Some(distance(self.position(l.start?)?, self.position(l.end?)?)))?;
        if radius <= 1e-9
            || positions
                .iter()
                .any(|p| (distance(*p, center) - radius).abs() > 1e-6)
            || lines.iter().any(|l| {
                l.start
                    .zip(l.end)
                    .and_then(|(a, b)| Some(distance(self.position(a)?, self.position(b)?)))
                    .is_none_or(|v| (v - length).abs() > 1e-6)
            })
        {
            return None;
        }
        let c = self.builder.own_point(center);
        let circle = self.builder.curve_count();
        self.builder.curve(
            None,
            "c",
            true,
            json!({"type": "circle", "c": c, "r": radius}),
            &[],
        );
        let mut out: Vec<Value> = lines
            .windows(2)
            .filter_map(|pair| {
                Some(json!({"type": "equal", "a": pair.first()?.index, "b": pair.get(1)?.index}))
            })
            .collect();
        out.extend(
            corners
                .into_iter()
                .map(|p| json!({"type": "point_on_curve", "p": p, "c": circle})),
        );
        Some(out)
    }

    fn repeated_distance(&self, definition: &Value) -> Option<Vec<Value>> {
        let mut out = Vec::new();
        for measurement in definition.get("measurements")?.as_array()? {
            let kind = match measurement.get("kind")?.as_str()? {
                "distance" => "distance_loci",
                "horizontal" => "horizontal_distance",
                "vertical" => "vertical_distance",
                _ => return None,
            };
            let mut dimension = measurement.clone();
            dimension
                .as_object_mut()?
                .insert("parameter".to_owned(), definition.get("parameter")?.clone());
            out.extend(self.loci_distance(kind, &dimension)?);
        }
        Some(out)
    }

    fn repeated(&self, kind: &str, definition: &Value) -> Option<Vec<Value>> {
        let mut out = Vec::new();
        for entity in definition.get("entities")?.as_array()? {
            let dimension = json!({"entity": entity, "entities": [entity], "parameter": definition.get("parameter")?});
            out.extend(match kind {
                "repeated_length" => self.entity_distance(&dimension)?,
                "repeated_radius" => self.radius("radius", &dimension)?,
                "repeated_diameter" => self.radius("diameter", &dimension)?,
                _ => return None,
            });
        }
        Some(out)
    }

    fn line_set_distance(&self, definition: &Value) -> Option<Vec<Value>> {
        let first: Vec<&Curve> = definition
            .get("first")?
            .as_array()?
            .iter()
            .map(|id| self.curve(id, &["line"]))
            .collect::<Option<_>>()?;
        let second: Vec<&Curve> = definition
            .get("second")?
            .as_array()?
            .iter()
            .map(|id| self.curve(id, &["line"]))
            .collect::<Option<_>>()?;
        let a = *first.first()?;
        let b = *second.first()?;
        let mut out = vec![json!({"type": "parallel", "a": a.index, "b": b.index})];
        for set in [&first, &second] {
            for pair in set.windows(2) {
                out.push(
                    json!({"type": "collinear", "a": pair.first()?.index, "b": pair.get(1)?.index}),
                );
            }
        }
        let p = a.start?;
        let value = point_line(
            self.position(p)?,
            self.position(b.start?)?,
            self.position(b.end?)?,
        )?;
        out.extend(self.dimension(
            json!({"type": "point_line_distance", "p": p, "l": b.index, "value": value}),
            definition,
        ));
        Some(out)
    }

    fn arc_angle(&self, definition: &Value) -> Option<Vec<Value>> {
        let c = self.curve(definition.get("entity")?, &["arc"])?;
        let value = number(definition.get("angle"))?;
        if value > TAU {
            return None;
        }
        let center = self.position(c.center?)?;
        // Sweep constraints address the emitted CCW arc; endpoint loci retain source order.
        let row = self.builder_curve(c.index)?;
        let endpoint = |key: &str| self.position(usize::try_from(row.get(key)?.as_u64()?).ok()?);
        let a = endpoint("a")?;
        let b = endpoint("b")?;
        let sweep = signed_angle(
            [a[0] - center[0], a[1] - center[1]],
            [b[0] - center[0], b[1] - center[1]],
        )?
        .rem_euclid(TAU);
        if wrap(sweep - value).abs() > ANGLE_TOLERANCE {
            return None;
        }
        Some(vec![
            json!({"type": "arc_sweep", "c": c.index, "value": value}),
        ])
    }

    /// What the source entity `id` became.
    fn shape(&self, id: &Value) -> Option<&Shape> {
        self.builder.shapes.get(id.as_str()?)
    }

    /// The curve the source entity `id` became, if it is one of `kinds`.
    fn curve(&self, id: &Value, kinds: &[&str]) -> Option<&Curve> {
        match self.shape(id)? {
            Shape::Curve(curve) if kinds.contains(&curve.kind) => Some(curve),
            _ => None,
        }
    }

    /// A circle or arc and the sketch point that is its own center: the circle is built on that
    /// point, so the relation holds by construction and adds no constraint.
    fn center_alignment(&self, loci: &[Value]) -> Option<Vec<Value>> {
        let [first, second] = loci else {
            return None;
        };
        let named = |locus: &Value| {
            (locus.get("kind")?.as_str()? == "entity")
                .then(|| self.shape(locus.get("value")?))
                .flatten()
        };
        match (named(first)?, named(second)?) {
            (Shape::Curve(c), Shape::Point(p)) | (Shape::Point(p), Shape::Curve(c))
                if matches!(c.kind, "circle" | "arc") && c.center == Some(*p) =>
            {
                Some(Vec::new())
            }
            _ => None,
        }
    }

    /// The point a CADIR locus names: a point entity, or a curve's start, end or center.
    fn point(&self, locus: &Value) -> Option<usize> {
        if locus.get("kind").and_then(Value::as_str) == Some("origin") {
            return Some(0);
        }
        let shape = self.shape(locus.get("value")?)?;
        match (locus.get("kind")?.as_str()?, shape) {
            ("entity", Shape::Point(p)) => Some(*p),
            ("start", Shape::Curve(c)) => c.start,
            ("end", Shape::Curve(c)) => c.end,
            ("center", Shape::Curve(c)) => c.center,
            ("start" | "end", Shape::Collapsed(p)) => Some(*p),
            ("center", Shape::Center(p)) => Some(*p),
            _ => None,
        }
    }

    fn position(&self, point: usize) -> Option<P2> {
        self.builder.positions.get(point).copied()
    }

    /// A two-curve relation of SolidCraft type `kind` between `first` and `second`.
    fn pair(&self, kind: &str, definition: &Value, kinds: &[&str]) -> Option<Vec<Value>> {
        let first = self.shape(definition.get("first")?)?;
        let second = self.shape(definition.get("second")?)?;
        let (Shape::Curve(first), Shape::Curve(second)) = (first, second) else {
            return None;
        };
        let candidates = |curve: &Curve| {
            if curve.pieces.is_empty() {
                vec![curve.clone()]
            } else {
                curve.pieces.clone()
            }
        };
        let a_candidates = candidates(first);
        let b_candidates = candidates(second);
        let mut pairs = a_candidates
            .iter()
            .flat_map(|a| b_candidates.iter().map(move |b| (a, b)))
            .filter(|(a, b)| kinds.contains(&a.kind) && kinds.contains(&b.kind))
            .filter(|(a, b)| {
                let meet = [a.start, a.end]
                    .into_iter()
                    .flatten()
                    .any(|p| [b.start, b.end].contains(&Some(p)));
                if kind == "smooth" {
                    a.index != b.index && meet
                } else {
                    first.pieces.is_empty() && second.pieces.is_empty() || kind == "tangent" && meet
                }
            });
        let (a, b) = pairs.next()?;
        if pairs.next().is_some() {
            return None;
        }
        let kind = if kind == "tangent" && a.kind == "line" && b.kind == "line" {
            "collinear"
        } else {
            kind
        };
        Some(vec![json!({"type": kind, "a": a.index, "b": b.index})])
    }

    fn equal(&self, definition: &Value) -> Option<Vec<Value>> {
        let a = self.curve(definition.get("first")?, &["line", "circle", "arc"])?;
        let b = self.curve(definition.get("second")?, &["line", "circle", "arc"])?;
        let round = |kind: &str| kind == "circle" || kind == "arc";
        (a.kind == b.kind || (round(a.kind) && round(b.kind)))
            .then(|| vec![json!({"type": "equal", "a": a.index, "b": b.index})])
    }

    /// The SolidCraft parameter a dimension's `parameter` drives, as a `param` field.
    fn param(&self, definition: &Value) -> Option<String> {
        self.ctx
            .params
            .get(definition.get("parameter")?.as_str()?)
            .cloned()
    }

    /// Compare the named parameter with the dimension measured from the solved sketch.
    fn parameter_mismatch(&self, constraint: &Value, definition: &Value) -> Option<String> {
        // Angles already check solved directions in radians in angle/angle_to_axis.
        // Keep that check separate from this millimeter length comparison.
        if matches!(
            constraint.get("type").and_then(Value::as_str),
            Some("angle" | "line_angle")
        ) {
            return None;
        }
        let id = definition
            .get("parameter")
            .or_else(|| {
                (constraint.get("type").and_then(Value::as_str) == Some("length"))
                    .then(|| definition.get("distance_parameter"))
                    .flatten()
            })?
            .as_str()?;
        let parameter = self.ctx.row("parameters", id)?;
        if parameter.pointer("/value/kind")?.as_str()? != "length" {
            return None;
        }
        let mut expected = number(parameter.pointer("/value/value"))?;
        // An axis distance dimension's parameter is twice the distance it drives.
        if constraint.get("half_of").is_some() {
            expected /= 2.0;
        }
        // Axis distances use a positive magnitude parameter in `unsigned_dimensions`.
        if matches!(
            constraint.get("type").and_then(Value::as_str),
            Some("distance_x" | "distance_y")
        ) {
            expected = expected.abs();
        }
        let measured = number(constraint.get("value"))?;
        // CADIR lengths and solved sketch coordinates are both mm, regardless of
        // the expression's display unit. Use the sketch point coincidence tolerance.
        if (expected - measured).abs() <= super::sketch::COINCIDENT {
            return None;
        }
        let name = parameter.get("name").and_then(Value::as_str).unwrap_or(id);
        Some(format!(
            "dimension parameter {name} value {expected} disagrees with the solved sketch dimension {measured}; kept the measured literal value"
        ))
    }

    fn dimension(&self, mut constraint: Value, definition: &Value) -> Vec<Value> {
        // A parameter without an evaluated value can't be compared, so it keeps its binding
        // as before; only a measured disagreement drops it (with a note).
        if self.parameter_mismatch(&constraint, definition).is_none() {
            if let (Some(param), Some(fields)) =
                (self.param(definition), constraint.as_object_mut())
            {
                fields.insert("param".to_owned(), json!(param));
            }
        }
        vec![constraint]
    }

    fn loci_distance(&self, kind: &str, definition: &Value) -> Option<Vec<Value>> {
        let first = definition.get("first")?;
        let second = definition.get("second")?;
        let round = |locus: &Value| {
            locus.get("kind").and_then(Value::as_str) == Some("entity")
                && locus
                    .get("value")
                    .is_some_and(|id| self.round(id).is_some())
        };
        if kind == "distance_loci" && (round(first) || round(second)) {
            return self.circle_distance(first, second, definition);
        }
        let (p, q) = (self.point(first), self.point(second));
        let constraint = match (kind, p, q) {
            ("distance_loci", Some(p), Some(q)) => {
                let value = distance(self.position(p)?, self.position(q)?);
                json!({"type": "distance", "p": p, "q": q, "value": value})
            }
            ("distance_loci", Some(p), None) | ("distance_loci", None, Some(p)) => {
                let line = if q.is_none() { second } else { first };
                let l = self.curve(line.get("value")?, &["line"])?;
                let value = point_line(
                    self.position(p)?,
                    self.position(l.start?)?,
                    self.position(l.end?)?,
                )?;
                json!({"type": "point_line_distance", "p": p, "l": l.index, "value": value})
            }
            ("horizontal_distance", Some(p), Some(q)) => {
                let value = (self.position(q)?[0] - self.position(p)?[0]).abs();
                json!({"type": "distance_x", "p": p, "q": q, "value": value})
            }
            ("vertical_distance", Some(p), Some(q)) => {
                let value = (self.position(q)?[1] - self.position(p)?[1]).abs();
                json!({"type": "distance_y", "p": p, "q": q, "value": value})
            }
            _ => return None,
        };
        Some(self.dimension(constraint, definition))
    }

    /// A point locus can coincide with a whole curve without becoming its endpoint.
    fn loci_on_curve(&self, loci: &[Value]) -> Option<Vec<Value>> {
        let [a, b] = loci else { return None };
        for (point, object) in [(a, b), (b, a)] {
            // Endpoint and center loci keep their point identity. Only a whole
            // entity operand can stand for the curve on which that point lies.
            if object.get("kind").and_then(Value::as_str) != Some("entity") {
                continue;
            }
            match (
                self.point(point),
                object.get("value").and_then(|id| self.shape(id)),
            ) {
                (Some(p), Some(Shape::Curve(c)))
                    if !matches!(c.kind, "compound_conic" | "compound_spline") =>
                {
                    return Some(vec![json!({"type":"point_on_curve","p":p,"c":c.index})]);
                }
                _ => {}
            }
        }
        None
    }

    /// Entity coincidences include point-on-curve relations, not only point pairs.
    fn entity_coincident(&self, entities: &Value) -> Option<Vec<Value>> {
        let entities = entities.as_array()?;
        let first = entities.first()?;
        let mut out = Vec::new();
        for second in entities.iter().skip(1) {
            match (self.shape(first)?, self.shape(second)?) {
                (Shape::Point(p), Shape::Point(q)) => out.extend(coincident(&[*p, *q])),
                (Shape::Point(p), Shape::Curve(c)) | (Shape::Curve(c), Shape::Point(p))
                    if !matches!(c.kind, "compound_conic" | "compound_spline") =>
                {
                    out.push(json!({"type": "point_on_curve", "p": p, "c": c.index}));
                }
                _ => return None,
            }
        }
        Some(out)
    }

    fn distance_value(&self, definition: &Value) -> Option<f64> {
        definition
            .get("parameter")
            .and_then(Value::as_str)
            .and_then(|id| self.ctx.row("parameters", id))
            .and_then(|parameter| number(parameter.pointer("/value/value")))
    }

    /// A generic entity distance may refer to the infinite line or its finite end.
    /// Use the source-evaluated dimension to distinguish them, never force a value
    /// onto geometry that does not measure it.
    fn point_entity_distance(
        &self,
        p: usize,
        line: &Curve,
        definition: &Value,
    ) -> Option<Vec<Value>> {
        let a = self.position(line.start?)?;
        let b = self.position(line.end?)?;
        let at = self.position(p)?;
        let value = point_line(at, a, b)?;
        let expected = self.distance_value(definition);
        if let Some(expected) = expected {
            if (expected - value).abs() > 1e-6 {
                if self
                    .builder_curve(line.index)?
                    .get("infinite")
                    .and_then(Value::as_bool)
                    == Some(true)
                {
                    return None;
                }
                let delta = [b[0] - a[0], b[1] - a[1]];
                let t = ((at[0] - a[0]) * delta[0] + (at[1] - a[1]) * delta[1])
                    / (delta[0] * delta[0] + delta[1] * delta[1]);
                let q = if t < 0.0 {
                    line.start?
                } else if t > 1.0 {
                    line.end?
                } else {
                    return None;
                };
                let value = distance(at, self.position(q)?);
                if (expected - value).abs() > 1e-6 {
                    return None;
                }
                return Some(self.dimension(
                    json!({"type": "distance", "p": p, "q": q, "value": value}),
                    definition,
                ));
            }
        }
        Some(self.dimension(
            json!({"type": "point_line_distance", "p": p, "l": line.index, "value": value}),
            definition,
        ))
    }

    /// Disjoint parallel finite segments can instead measure between their nearest ends.
    /// A unique closest pair and the source value must both prove that interpretation.
    fn parallel_end_distance(&self, a: &Curve, b: &Curve, definition: &Value) -> Option<Value> {
        let expected = self.distance_value(definition)?;
        for line in [a, b] {
            if self
                .builder_curve(line.index)?
                .get("infinite")
                .and_then(Value::as_bool)
                == Some(true)
            {
                return None;
            }
        }
        let start = self.position(a.start?)?;
        let delta = self.direction(a)?;
        let length = delta[0].hypot(delta[1]);
        if length <= 1e-12 {
            return None;
        }
        let project =
            |p: P2| ((p[0] - start[0]) * delta[0] + (p[1] - start[1]) * delta[1]) / length;
        let t = project(self.position(b.start?)?);
        let u = project(self.position(b.end?)?);
        if t.max(u) >= 0.0 && t.min(u) <= length {
            return None;
        }
        let mut pairs = Vec::new();
        for p in [a.start?, a.end?] {
            for q in [b.start?, b.end?] {
                pairs.push((p, q, distance(self.position(p)?, self.position(q)?)));
            }
        }
        pairs.sort_by(|a, b| a.2.total_cmp(&b.2));
        let (p, q, value) = *pairs.first()?;
        if (value - expected).abs() > 1e-6
            || pairs
                .get(1)
                .is_some_and(|other| (other.2 - value).abs() <= 1e-6)
        {
            return None;
        }
        Some(json!({"type": "distance", "p": p, "q": q, "value": value}))
    }

    fn entity_distance(&self, definition: &Value) -> Option<Vec<Value>> {
        let entities = definition.get("entities")?.as_array()?;
        match entities.as_slice() {
            [line] => {
                let l = self.curve(line, &["line"])?;
                let value = distance(self.position(l.start?)?, self.position(l.end?)?);
                Some(self.dimension(
                    json!({"type": "length", "l": l.index, "value": value}),
                    definition,
                ))
            }
            [first, second] => {
                match (self.shape(first)?, self.shape(second)?) {
                    (Shape::Point(p), Shape::Curve(c)) | (Shape::Curve(c), Shape::Point(p))
                        if c.kind == "line" =>
                    {
                        return self.point_entity_distance(*p, c, definition);
                    }
                    _ => {}
                }
                if let (Some(a), Some(b)) =
                    (self.curve(first, &["line"]), self.curve(second, &["line"]))
                {
                    let u = self.direction(a)?;
                    let v = self.direction(b)?;
                    let scale = u[0].hypot(u[1]) * v[0].hypot(v[1]);
                    if scale <= 1e-12 || (u[0] * v[1] - u[1] * v[0]).abs() > scale * 1e-9 {
                        return None;
                    }
                    let p = a.start?;
                    let value = point_line(
                        self.position(p)?,
                        self.position(b.start?)?,
                        self.position(b.end?)?,
                    )?;
                    let mut out = vec![json!({"type": "parallel", "a": a.index, "b": b.index})];
                    let constraint = if self
                        .distance_value(definition)
                        .is_some_and(|expected| (expected - value).abs() > 1e-6)
                    {
                        self.parallel_end_distance(a, b, definition)?
                    } else {
                        json!({"type": "point_line_distance", "p": p, "l": b.index, "value": value})
                    };
                    out.extend(self.dimension(constraint, definition));
                    return Some(out);
                }
                let mut loci = definition.clone();
                let fields = loci.as_object_mut()?;
                fields.insert(
                    "first".to_owned(),
                    json!({"kind": "entity", "value": first}),
                );
                fields.insert(
                    "second".to_owned(),
                    json!({"kind": "entity", "value": second}),
                );
                self.loci_distance("distance_loci", &loci)
            }
            _ => None,
        }
    }

    fn radius(&self, kind: &str, definition: &Value) -> Option<Vec<Value>> {
        let kinds: &[&str] = if kind == "radius" {
            &["circle", "arc", "ellipse"]
        } else {
            &["circle", "arc"]
        };
        let c = self.curve(definition.get("entity")?, kinds)?;
        let radius = match c.kind {
            "circle" | "ellipse" => number(self.builder_curve(c.index)?.get("r"))?,
            _ => distance(self.position(c.center?)?, self.position(c.start?)?),
        };
        let value = if kind == "diameter" {
            radius * 2.0
        } else {
            radius
        };
        Some(self.dimension(
            json!({"type": kind, "c": c.index, "value": value}),
            definition,
        ))
    }

    /// An angle between two lines. SolidCraft holds the signed counter-clockwise angle from
    /// `a` to `b` (plus a half turn with `flip`); the source's parameter holds the angle as
    /// shown. Of the four ways to state it, the one the solved geometry satisfies with the
    /// parameter's value is written, so the parameter keeps driving the same angle.
    fn angle(&self, definition: &Value) -> Option<Vec<Value>> {
        let a = self.curve(definition.get("first")?, &["line"])?;
        let b = self.curve(definition.get("second")?, &["line"])?;
        let measured = signed_angle(self.direction(a)?, self.direction(b)?)?;
        let constraint = match self.angle_value(definition) {
            Some(value) => {
                let (reverse, flip) = angle_statements(measured, value).next()?;
                let (x, y) = if reverse { (b, a) } else { (a, b) };
                let mut constraint =
                    json!({"type": "angle", "a": x.index, "b": y.index, "value": value});
                if let (true, Some(fields)) = (flip, constraint.as_object_mut()) {
                    fields.insert("flip".to_owned(), json!(true));
                }
                constraint
            }
            None => json!({"type": "angle", "a": a.index, "b": b.index,
                           "value": measured.rem_euclid(TAU)}),
        };
        Some(self.dimension(constraint, definition))
    }

    /// A line's angle from the sketch's horizontal axis, as SolidCraft's signed line angle.
    /// Only written when the geometry and the parameter agree on the sign, so the parameter
    /// drives it the same way.
    fn angle_to_axis(&mut self, definition: &Value) -> Option<Vec<Value>> {
        if definition.get("axis")?.as_str()? == "vertical" {
            let l = self.curve(definition.get("entity")?, &["line"])?.clone();
            let d = self.direction(&l)?;
            let measured = d[1].atan2(d[0]) - PI * 0.5;
            let value = self.angle_value(definition).unwrap_or(measured);
            let (reverse, flip) = [(false, false), (false, true), (true, false), (true, true)]
                .into_iter()
                .find(|(reverse, flip)| {
                    let turn = if *reverse { -measured } else { measured };
                    wrap(turn - value - if *flip { PI } else { 0.0 }).abs() <= ANGLE_TOLERANCE
                })?;
            let a = self.builder.own_point([0.0, 0.0]);
            let b = self.builder.own_point([0.0, 1.0]);
            let axis = self.carrier(a, b)?;
            self.builder.fix_curve(axis)?;
            let (first, second) = if reverse {
                (l.index, axis)
            } else {
                (axis, l.index)
            };
            return Some(self.dimension(
                json!({"type": "angle", "a": first, "b": second, "value": value, "flip": flip}),
                definition,
            ));
        }
        if definition.get("axis")?.as_str()? != "horizontal" {
            return None;
        }
        let l = self.curve(definition.get("entity")?, &["line"])?;
        let d = self.direction(l)?;
        let measured = d[1].atan2(d[0]);
        let value = match self.angle_value(definition) {
            Some(value) if wrap(measured - value).abs() <= ANGLE_TOLERANCE => value,
            Some(_) => return None,
            None => measured,
        };
        Some(self.dimension(
            json!({"type": "line_angle", "l": l.index, "value": value}),
            definition,
        ))
    }

    /// A line's stored start-to-end direction.
    fn direction(&self, line: &Curve) -> Option<P2> {
        let (a, b) = (self.position(line.start?)?, self.position(line.end?)?);
        Some([b[0] - a[0], b[1] - a[1]])
    }

    /// The evaluated angle (radians) of a dimension's parameter.
    fn angle_value(&self, definition: &Value) -> Option<f64> {
        let id = definition.get("parameter")?.as_str()?;
        let value = self.ctx.row("parameters", id)?.get("value")?;
        (value.get("kind")?.as_str()? == "angle")
            .then(|| number(value.get("value")))
            .flatten()
    }

    fn builder_curve(&self, index: usize) -> Option<&Value> {
        self.builder.curve_json(index)
    }
}

/// The image of `p` in the line through `ends`.
fn reflect(p: P2, ends: [P2; 2]) -> Option<P2> {
    let [a, b] = ends;
    let along = [b[0] - a[0], b[1] - a[1]];
    let square = along[0] * along[0] + along[1] * along[1];
    (square > 0.0).then(|| {
        let t = ((p[0] - a[0]) * along[0] + (p[1] - a[1]) * along[1]) / square;
        [
            2.0 * (a[0] + along[0] * t) - p[0],
            2.0 * (a[1] + along[1] * t) - p[1],
        ]
    })
}

/// The indices a constraint row holds under `first` and `second`, in ascending order.
fn held_pair(row: &Value, first: &str, second: &str) -> Option<(u64, u64)> {
    let a = row.get(first)?.as_u64()?;
    let b = row.get(second)?.as_u64()?;
    Some((a.min(b), a.max(b)))
}

/// Leaves out what a mirror would constrain a second time. A pair that a pattern holds needs no
/// mirror, a pair made coincident is one point on the line, and two mirrors may name one pair.
/// The `mirrored` mark is taken off the rows that stay.
fn unheld_mirrors(rows: Vec<Value>) -> Vec<Value> {
    let kind = |row: &Value| row.get("type").and_then(Value::as_str).map(str::to_owned);
    let (mut patterned, mut joined, mut sized, mut lying) = (
        BTreeSet::new(),
        BTreeSet::new(),
        BTreeSet::new(),
        BTreeSet::new(),
    );
    for row in &rows {
        if row.get("mirrored").is_some() {
            continue;
        }
        match kind(row).as_deref() {
            Some("pattern_point") => patterned.extend(held_pair(row, "p", "q")),
            Some("coincident") => joined.extend(held_pair(row, "p", "q")),
            Some("equal" | "pattern_radius") => sized.extend(held_pair(row, "a", "b")),
            Some("point_on_curve") => {
                lying.extend(
                    row.get("p")
                        .and_then(Value::as_u64)
                        .zip(row.get("c").and_then(Value::as_u64)),
                );
            }
            _ => {}
        }
    }
    let mut mirrored = BTreeSet::new();
    let mut out = Vec::new();
    for mut row in rows {
        let marked = row
            .as_object_mut()
            .and_then(|fields| fields.remove("mirrored"))
            .is_some();
        let keep = match kind(&row).as_deref() {
            Some("symmetric") => {
                let line = row.get("l").and_then(Value::as_u64);
                match (held_pair(&row, "p", "q"), line) {
                    (Some(pair), Some(line)) => {
                        if patterned.contains(&pair) || !mirrored.insert((pair, line)) {
                            false
                        } else if joined.contains(&pair) {
                            if lying.insert((pair.0, line)) {
                                out.push(json!({"type": "point_on_curve", "p": pair.0, "c": line}));
                            }
                            false
                        } else {
                            true
                        }
                    }
                    _ => true,
                }
            }
            Some("equal") if marked => {
                held_pair(&row, "a", "b").is_some_and(|pair| sized.insert(pair))
            }
            Some("point_on_curve") if marked => row
                .get("p")
                .and_then(Value::as_u64)
                .zip(row.get("c").and_then(Value::as_u64))
                .is_some_and(|on| lying.insert(on)),
            _ => true,
        };
        if keep {
            out.push(row);
        }
    }
    out
}

/// Rows that name an end of a curve beside the curve itself would hold that point twice.
fn unique(rows: Vec<Value>) -> Vec<Value> {
    let mut seen = BTreeSet::new();
    rows.into_iter()
        .filter(|row| seen.insert(row.to_string()))
        .collect()
}

/// How far apart (radians) two angles may be and still be the same.
const ANGLE_TOLERANCE: f64 = 1e-6;

/// The ways an angle of `value` can be stated between two lines whose signed
/// counter-clockwise angle is `measured`, in order of preference: whether the lines are taken
/// in reverse order, and whether a half turn is added (SolidCraft's `flip`).
fn angle_statements(measured: f64, value: f64) -> impl Iterator<Item = (bool, bool)> {
    [(false, false), (false, true), (true, false), (true, true)]
        .into_iter()
        .filter(move |(reverse, flip)| {
            let turn = if *reverse { -measured } else { measured };
            let target = value + if *flip { PI } else { 0.0 };
            wrap(turn - target).abs() <= ANGLE_TOLERANCE
        })
}

/// The signed angle from `a` to `b`, counter-clockwise.
fn signed_angle(a: P2, b: P2) -> Option<f64> {
    let cross = a[0] * b[1] - a[1] * b[0];
    let dot = a[0] * b[0] + a[1] * b[1];
    (cross != 0.0 || dot != 0.0).then(|| cross.atan2(dot))
}

/// An angle wrapped into (-π, π].
fn wrap(angle: f64) -> f64 {
    let wrapped = angle.rem_euclid(TAU);
    if wrapped > PI {
        wrapped - TAU
    } else {
        wrapped
    }
}

/// Coincidences joining every point to the first, leaving out points that are already one.
fn coincident(points: &[usize]) -> Vec<Value> {
    let Some((first, rest)) = points.split_first() else {
        return Vec::new();
    };
    rest.iter()
        .filter(|p| *p != first)
        .map(|q| json!({"type": "coincident", "p": first, "q": q}))
        .collect()
}

/// The distance from `p` to the line through `a` and `b`.
fn point_line(p: P2, a: P2, b: P2) -> Option<f64> {
    let length = distance(a, b);
    (length > 0.0)
        .then(|| ((b[0] - a[0]) * (a[1] - p[1]) - (a[0] - p[0]) * (b[1] - a[1])).abs() / length)
}

// Test helpers outside `#[test]` functions are not covered by clippy.toml's test allowances.
#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use super::*;

    const SKETCH: &str = "f3d:model:sketch#1";

    fn entity(key: &str, geometry: Value) -> Value {
        json!({"id": key, "sketch": SKETCH, "geometry": geometry, "endpoint_refs": [], "construction": false})
    }

    fn line(key: &str, a: P2, b: P2) -> Value {
        entity(
            key,
            json!({"kind": "line",
            "start": {"u": a[0], "v": a[1]}, "end": {"u": b[0], "v": b[1]}}),
        )
    }

    #[test]
    fn sketch_clockwise_arc_sweep_constraint_uses_emitted_order() {
        let model = json!({});
        let ctx = Context::testing(&model);
        let mut builder = Builder::default();
        builder
            .entity(
                &entity(
                    "cw",
                    json!({"kind":"arc","center":{"u":0.0,"v":0.0},
            "radius":3.0,"start_angle":0.0,"end_angle":-std::f64::consts::FRAC_PI_2}),
                ),
                &mut Report::default(),
            )
            .unwrap();
        let mut mapper = Mapper {
            ctx: &ctx,
            builder: &mut builder,
        };
        let result = mapper
            .map(&json!({"kind":"arc_angle","entity":"cw",
            "angle":std::f64::consts::FRAC_PI_2}))
            .unwrap();
        assert_eq!(result[0]["type"], "arc_sweep");
        assert_eq!(result[0]["value"], std::f64::consts::FRAC_PI_2);
    }

    /// A 40 × 30 rectangle (`b`, `r`, `t`, `l`), a circle `c` of radius 5 at (20, 15), a
    /// diagonal construction line `d` and a point `m` at the middle of the bottom edge.
    fn entities() -> Vec<Value> {
        vec![
            line("b", [0.0, 0.0], [40.0, 0.0]),
            line("r", [40.0, 0.0], [40.0, 30.0]),
            line("t", [40.0, 30.0], [0.0, 30.0]),
            line("l", [0.0, 30.0], [0.0, 0.0]),
            entity(
                "c",
                json!({"kind": "circle", "center": {"u": 20.0, "v": 15.0}, "radius": 5.0}),
            ),
            line("d", [0.0, 0.0], [40.0, 30.0]),
            entity(
                "m",
                json!({"kind": "point", "position": {"u": 20.0, "v": 0.0}}),
            ),
        ]
    }

    fn run(constraints: Vec<Value>) -> (Vec<Value>, Report) {
        run_at_value(constraints, 30.0)
    }

    fn run_at_value(constraints: Vec<Value>, value: f64) -> (Vec<Value>, Report) {
        let rows: Vec<Value> = constraints
            .into_iter()
            .enumerate()
            .map(|(i, definition)| {
                json!({"id": format!("f3d:model:sketch-constraint#{i}"), "sketch": SKETCH,
                       "definition": definition})
            })
            .collect();
        let model = json!({"sketch_constraints": rows, "parameters": [{"id":"f3d:model:parameter#1", "value":{"kind":"length", "value":value}}]});
        let mut ctx = Context::testing(&model);
        ctx.params
            .insert("f3d:model:parameter#1".to_owned(), "width".to_owned());
        let mut builder = Builder::default();
        let mut report = Report::default();
        for e in entities() {
            builder.entity(&e, &mut report).unwrap();
        }
        let out = map(SKETCH, "sketch \"Base\"", &ctx, &mut builder, &mut report);
        (out, report)
    }

    fn locus(kind: &str, entity: &str) -> Value {
        json!({"kind": kind, "value": entity})
    }

    /// A rectangle plus a construction line `z` whose ends are both at (40, 0), where `b` ends.
    fn zero_line_sketch(construction: bool) -> (Builder, Report, Result<(), String>) {
        let mut builder = Builder::default();
        let mut report = Report::default();
        let mut outcome = Ok(());
        let mut z = line("z", [40.0, 0.0], [40.0, 0.0]);
        z["construction"] = json!(construction);
        for e in entities().into_iter().take(4).chain([z]) {
            if let Err(why) = builder.entity(&e, &mut report) {
                outcome = Err(why);
            }
        }
        (builder, report, outcome)
    }

    #[test]
    fn a_zero_length_construction_line_is_left_out_and_its_ends_move_to_its_point() {
        let (mut builder, mut report, outcome) = zero_line_sketch(true);
        assert_eq!(outcome, Ok(()));
        assert_eq!(builder.curve_count(), 4);
        let losses: Vec<String> = report.losses().iter().map(|l| l.detail.clone()).collect();
        assert_eq!(losses.len(), 1, "{losses:?}");
        assert!(losses[0].contains("\"z\"") && losses[0].contains("zero length"));
        let rows: Vec<Value> = [
            json!({"kind": "coincident_loci", "loci": [locus("end", "z"), locus("end", "b")]}),
            json!({"kind": "point_on_object", "point": locus("start", "z"), "entity": "r"}),
            json!({"kind": "horizontal", "entity": "z"}),
        ]
        .into_iter()
        .enumerate()
        .map(|(i, definition)| {
            json!({"id": format!("f3d:model:sketch-constraint#{i}"), "sketch": SKETCH,
                   "definition": definition})
        })
        .collect();
        let model = json!({"sketch_constraints": rows});
        let ctx = Context::testing(&model);
        let out = map(SKETCH, "sketch \"S\"", &ctx, &mut builder, &mut report);
        // The end-to-end coincidence is already true (one point); the end on `r` becomes a
        // point on that curve; the constraint on the line itself is dropped and named.
        let types: Vec<&str> = out.iter().map(|c| c["type"].as_str().unwrap()).collect();
        assert_eq!(types, ["point_on_curve"], "{out:?}");
        let losses = report.losses();
        assert_eq!(losses.len(), 2, "{losses:?}");
        assert!(losses[1].detail.contains("#3"), "{:?}", losses[1].detail);
    }

    #[test]
    fn a_zero_length_solid_line_is_left_out_with_its_dimension() {
        let (mut builder, mut report, outcome) = zero_line_sketch(false);
        assert_eq!(outcome, Ok(()));
        assert_eq!(builder.curve_count(), 4);
        assert!(matches!(builder.shapes.get("z"), Some(Shape::Collapsed(_))));
        let rows = json!([{"id": "f3d:model:sketch-constraint#0", "sketch": SKETCH,
            "definition": {"kind": "horizontal", "entity": "z"}}]);
        let model = json!({"sketch_constraints": rows});
        let ctx = Context::testing(&model);
        let out = map(SKETCH, "sketch \"S\"", &ctx, &mut builder, &mut report);
        assert!(out.is_empty(), "{out:?}");
        let losses = report.losses();
        assert_eq!(losses.len(), 1, "{losses:?}");
        assert!(losses[0].detail.contains("#1"), "{:?}", losses[0].detail);
    }

    #[test]
    fn a_line_whose_ends_share_a_record_but_lie_apart_still_refuses() {
        let mut builder = Builder::default();
        let mut apart = line("z", [0.0, 0.0], [5.0, 0.0]);
        apart["endpoint_refs"] = json!(["end", "end"]);
        let why = builder.entity(&apart, &mut Report::default()).unwrap_err();
        assert!(
            why.contains("zero length") && !why.contains("malformed"),
            "{why}"
        );
    }

    #[test]
    fn a_zero_sweep_construction_arc_is_left_out_like_a_zero_length_line() {
        let mut builder = Builder::default();
        let mut report = Report::default();
        let mut arc = entity(
            "za",
            json!({"kind": "arc", "center": {"u": 0.0, "v": 0.0}, "radius": 5.0,
                   "start_angle": 1.0, "end_angle": 1.0}),
        );
        arc["construction"] = json!(true);
        builder.entity(&arc, &mut report).unwrap();
        assert_eq!(builder.curve_count(), 0);
        assert_eq!(report.losses().len(), 1);
        arc["construction"] = json!(false);
        arc["id"] = json!("zb");
        assert!(builder.entity(&arc, &mut report).is_err());
    }

    #[test]
    fn a_construction_circle_of_no_radius_is_left_out_and_its_center_stays() {
        let mut builder = Builder::default();
        let mut report = Report::default();
        let mut z = entity(
            "z",
            json!({"kind": "circle", "center": {"u": 20.0, "v": 0.0}, "radius": 0.0}),
        );
        z["construction"] = json!(true);
        for e in entities().into_iter().take(4).chain([z]) {
            builder.entity(&e, &mut report).unwrap();
        }
        assert_eq!(builder.curve_count(), 4);
        assert_eq!(report.losses().len(), 1);
        let detail = &report.losses()[0].detail;
        assert!(detail.contains("\"z\"") && detail.contains("zero radius"));
        let rows: Vec<Value> = [
            json!({"kind": "point_on_object", "point": locus("center", "z"), "entity": "b"}),
            json!({"kind": "equal", "first": "z", "second": "b"}),
            json!({"kind": "tangent", "first": "z", "second": "b"}),
        ]
        .into_iter()
        .enumerate()
        .map(|(i, definition)| {
            json!({"id": format!("f3d:model:sketch-constraint#{i}"), "sketch": SKETCH,
                   "definition": definition})
        })
        .collect();
        let model = json!({"sketch_constraints": rows});
        let ctx = Context::testing(&model);
        let out = map(SKETCH, "sketch \"S\"", &ctx, &mut builder, &mut report);
        let types: Vec<&str> = out.iter().map(|c| c["type"].as_str().unwrap()).collect();
        assert_eq!(types, ["point_on_curve"], "{out:?}");
        // Both relations on the circle itself are dropped, counted and named.
        assert_eq!(report.losses().len(), 2);
        let detail = &report.losses()[1].detail;
        assert!(detail.starts_with("2 of 3 constraints"), "{detail}");
    }

    #[test]
    fn geometric_relations_map_onto_curves_and_points() {
        let (out, report) = run(vec![
            json!({"kind": "horizontal", "entity": "b"}),
            json!({"kind": "vertical", "entity": "r"}),
            json!({"kind": "parallel", "first": "b", "second": "t"}),
            json!({"kind": "perpendicular", "first": "b", "second": "l"}),
            json!({"kind": "midpoint", "point": locus("entity", "m"), "entity": "b"}),
            json!({"kind": "point_on_object", "point": locus("center", "c"), "entity": "d"}),
            json!({"kind": "fixed", "entity": "m"}),
            json!({"kind": "coincident_loci", "loci": [locus("end", "b"), locus("start", "r")]}),
        ]);
        assert!(report.losses().is_empty(), "{:?}", report.losses());
        let types: Vec<&str> = out.iter().map(|c| c["type"].as_str().unwrap()).collect();
        assert_eq!(
            types,
            [
                "horizontal",
                "vertical",
                "parallel",
                "perpendicular",
                "midpoint",
                "point_on_curve",
                "fix"
            ]
        );
        // The shared corner is one point already: its coincidence adds nothing.
        assert_eq!(out[0], json!({"id": "k1", "type": "horizontal", "l": 0}));
        assert_eq!(out[5]["c"], 5);
    }

    #[test]
    fn origin_dimensions_keep_their_signed_direction() {
        let origin = json!({"kind":"origin"});
        let point = json!({"kind":"entity","value":"m"});
        for (first, second, value) in [
            (origin.clone(), point.clone(), 20.0),
            (point, origin, -20.0),
        ] {
            let (out, report) = run_at_value(
                vec![json!({
                    "kind":"horizontal_distance","first":first,"second":second,
                    "parameter":"f3d:model:parameter#1"
                })],
                value,
            );
            assert!(report.losses().is_empty(), "{:?}", report.losses());
            assert_eq!(out.len(), 1);
            assert_eq!(out[0]["type"], "distance_x");
            let (origin_key, point_key) = if value > 0.0 { ("p", "q") } else { ("q", "p") };
            assert_eq!(out[0][origin_key], 0);
            assert!(out[0][point_key].as_u64().unwrap() > 0);
            assert_eq!(out[0]["value"], 20.0);
        }
    }

    #[test]
    fn projected_entity_coincidences_keep_point_on_curve_relations() {
        let (out, report) = run(vec![
            json!({"kind":"coincident_loci","loci":[
                {"kind":"entity","value":"m"},{"kind":"entity","value":"b"}]}),
            json!({"kind":"coincident_loci","loci":[
                {"kind":"entity","value":"b"},{"kind":"entity","value":"m"}]}),
            json!({"kind":"coincident_loci","loci":[
                {"kind":"end","value":"b"},{"kind":"entity","value":"r"}]}),
            json!({"kind":"coincident_loci","loci":[
                {"kind":"entity","value":"r"},{"kind":"end","value":"b"}]}),
        ]);
        assert!(report.losses().is_empty(), "{:?}", report.losses());
        assert_eq!(out.len(), 4);
        assert!(out
            .iter()
            .all(|constraint| constraint["type"] == "point_on_curve"));
    }

    #[test]
    fn entity_point_curve_coincidences_and_distances_map() {
        let (out, report) = run(vec![
            json!({"kind": "coincident", "entities": ["m", "b"]}),
            json!({"kind": "coincident", "entities": ["b", "m"]}),
            json!({"kind": "distance", "entities": ["m", "t"], "parameter": "f3d:model:parameter#1"}),
            json!({"kind": "distance", "entities": ["t", "m"], "parameter": "f3d:model:parameter#1"}),
            json!({"kind": "distance", "entities": ["b", "t"], "parameter": "f3d:model:parameter#1"}),
        ]);
        assert!(report.losses().is_empty(), "{:?}", report.losses());
        assert_eq!(out[0]["type"], "point_on_curve");
        assert_eq!(out[1]["type"], "point_on_curve");
        for i in [2, 3, 5] {
            assert_eq!(out[i]["type"], "point_line_distance");
            assert_eq!(out[i]["value"], 30.0);
            assert_eq!(out[i]["param"], "width");
        }
        assert_eq!(out[4]["type"], "parallel");
    }

    #[test]
    fn construction_and_reference_entities_keep_driven_dimensions() {
        let model = json!({"parameters":[{"id":"p", "value":{"kind":"length", "value":5.0}}], "sketch_constraints": [{"sketch": SKETCH, "driving": false,
            "definition": {"kind": "distance", "entities": ["m", "axis"], "parameter": "p"}}]});
        let mut ctx = Context::testing(&model);
        ctx.params.insert("p".to_owned(), "Length".to_owned());
        let mut builder = Builder::default();
        let mut report = Report::default();
        for e in entities() {
            builder.entity(&e, &mut report).unwrap();
        }
        builder
            .entity(
                &entity(
                    "axis",
                    json!({"kind": "reference_line",
            "origin": {"u": 0.0, "v": 5.0}, "direction": {"u": 1.0, "v": 0.0}}),
                ),
                &mut report,
            )
            .unwrap();
        let out = map(SKETCH, "sketch", &ctx, &mut builder, &mut report);
        assert!(report.losses().is_empty());
        assert_eq!(out[0]["type"], "point_line_distance");
        assert_eq!(out[0]["driven"], true);
        assert_eq!(out[0]["param"], "Length");
        assert_eq!(out[0]["value"], 5.0);
    }

    #[test]
    fn finite_point_line_distance_uses_the_endpoint_only_when_its_value_matches() {
        let model = json!({"parameters": [{"id": "p", "value": {"kind": "length", "value": 2.0}}]});
        let mut ctx = Context::testing(&model);
        ctx.params.insert("p".to_owned(), "Length".to_owned());
        let mut builder = Builder::default();
        let mut report = Report::default();
        builder
            .entity(&line("segment", [0.0, 0.0], [10.0, 0.0]), &mut report)
            .unwrap();
        builder
            .entity(
                &entity(
                    "outside",
                    json!({"kind": "point", "position": {"u": 12.0, "v": 0.0}}),
                ),
                &mut report,
            )
            .unwrap();
        let mut mapper = Mapper {
            ctx: &ctx,
            builder: &mut builder,
        };
        let d = json!({"kind": "distance", "entities": ["outside", "segment"], "parameter": "p"});
        let out = mapper.map(&d).unwrap();
        assert_eq!(out[0]["type"], "distance");
        assert_eq!(out[0]["value"], 2.0);
        assert_eq!(out[0]["q"], 2);
        assert_eq!(out[0]["param"], "Length");
        let mut reversed = d.clone();
        reversed["entities"] = json!(["segment", "outside"]);
        assert_eq!(mapper.map(&reversed).unwrap(), out);
        let mismatch =
            json!({"parameters": [{"id": "p", "value": {"kind": "length", "value": 3.0}}]});
        let ctx = Context::testing(&mismatch);
        assert!(Mapper {
            ctx: &ctx,
            builder: &mut builder
        }
        .map(&d)
        .is_err());
    }

    #[test]
    fn reference_axes_have_no_artificial_finite_end_distance() {
        let model = json!({"parameters": [{"id": "p", "value": {"kind": "length", "value": 2.0}}]});
        let ctx = Context::testing(&model);
        let mut builder = Builder::default();
        let mut report = Report::default();
        builder.entity(&entity("axis", json!({"kind": "reference_line", "origin": {"u": 0.0, "v": 0.0}, "direction": {"u": 1.0, "v": 0.0}})), &mut report).unwrap();
        builder
            .entity(
                &entity(
                    "p",
                    json!({"kind": "point", "position": {"u": 3.0, "v": 0.0}}),
                ),
                &mut report,
            )
            .unwrap();
        assert!(Mapper {
            ctx: &ctx,
            builder: &mut builder
        }
        .map(&json!({"kind": "distance", "entities": ["p", "axis"], "parameter": "p"}))
        .is_err());
    }

    #[test]
    fn disjoint_parallel_segments_can_measure_their_unique_nearest_ends() {
        let model = json!({"parameters": [{"id": "p", "value": {"kind": "length", "value": 5.0_f64.sqrt()}}]});
        let ctx = Context::testing(&model);
        let mut builder = Builder::default();
        let mut report = Report::default();
        builder
            .entity(&line("a", [0.0, 0.0], [1.0, 0.0]), &mut report)
            .unwrap();
        builder
            .entity(&line("b", [2.0, 2.0], [3.0, 2.0]), &mut report)
            .unwrap();
        let out = Mapper {
            ctx: &ctx,
            builder: &mut builder,
        }
        .map(&json!({"kind": "distance", "entities": ["a", "b"], "parameter": "p"}))
        .unwrap();
        assert_eq!(out[0]["type"], "parallel");
        assert_eq!(out[1]["type"], "distance");
        assert_eq!(out[1]["p"], 2);
        assert_eq!(out[1]["q"], 3);
        assert_eq!(out[1]["value"], 5.0_f64.sqrt());
    }

    #[test]
    fn nonparallel_entity_lines_have_no_spacing_dimension() {
        let (out, report) = run(vec![
            json!({"kind": "distance", "entities": ["b", "r"], "parameter": "p"}),
        ]);
        assert!(out.is_empty());
        assert!(report.losses()[0]
            .detail
            .contains("nonparallel line spacing"));
    }

    #[test]
    fn expression_only_dimension_keeps_its_binding_without_a_note() {
        let model = json!({
            "parameters": [{"id":"p", "name":"span", "expression":"20 mm * 2"}],
            "sketch_constraints": [{"sketch":SKETCH, "definition":{
                "kind":"horizontal_distance", "first":locus("start", "b"),
                "second":locus("end", "b"), "parameter":"p"}}]
        });
        let mut ctx = Context::testing(&model);
        ctx.params.insert("p".to_owned(), "span".to_owned());
        let mut builder = Builder::default();
        let mut report = Report::default();
        for e in entities() {
            builder.entity(&e, &mut report).unwrap();
        }
        let out = map(SKETCH, "sketch", &ctx, &mut builder, &mut report);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0]["value"], 40.0);
        assert_eq!(out[0]["param"], "span");
        assert!(report.losses().is_empty(), "{:?}", report.losses());
    }

    #[test]
    fn dimension_binding_requires_agreement_with_solved_geometry() {
        for (value, binds) in [(47.0, false), (40.0, true), (40.0000005, true)] {
            let model = json!({
                "parameters": [{"id":"p", "name":"span_in", "expression":"1.574803149606299 in", "value":{"kind":"length", "value":value}}],
                "sketch_constraints": [{"sketch":SKETCH, "definition":{
                    "kind":"horizontal_distance", "first":locus("start", "b"),
                    "second":locus("end", "b"), "parameter":"p"}}]
            });
            let mut ctx = Context::testing(&model);
            ctx.params.insert("p".to_owned(), "span_in".to_owned());
            let mut builder = Builder::default();
            let mut report = Report::default();
            for e in entities() {
                builder.entity(&e, &mut report).unwrap();
            }
            let out = map(SKETCH, "sketch", &ctx, &mut builder, &mut report);
            assert_eq!(out[0]["value"], 40.0);
            assert_eq!(out[0].get("param").is_some(), binds);
            let notes = format!("{:?}", report.losses());
            assert_eq!(
                notes.contains("disagrees with the solved sketch dimension"),
                !binds
            );
            if !binds {
                assert!(notes.contains("span"));
                assert!(report
                    .losses()
                    .iter()
                    .all(|loss| loss.severity == Severity::Info));
            }
        }
    }

    #[test]
    fn dimensions_measure_the_geometry_and_link_their_parameter() {
        let (out, _) = run_at_value(
            vec![
                json!({"kind": "distance", "entities": ["b"], "parameter": "f3d:model:parameter#1"}),
                json!({"kind": "horizontal_distance", "first": locus("start", "b"),
                   "second": locus("center", "c"), "parameter": "f3d:model:parameter#9"}),
                json!({"kind": "distance_loci", "first": locus("center", "c"),
                   "second": locus("entity", "b"), "parameter": "f3d:model:parameter#9"}),
                json!({"kind": "diameter", "entity": "c", "parameter": "f3d:model:parameter#9"}),
                json!({"kind": "distance_loci", "first": locus("entity", "b"),
                   "second": locus("center", "c"), "parameter": "f3d:model:parameter#9"}),
            ],
            40.0,
        );
        assert_eq!(
            out[0],
            json!({"id": "k1", "type": "length", "l": 0, "value": 40.0, "param": "width"})
        );
        assert_eq!(out[1]["type"], "distance_x");
        assert_eq!(out[1]["value"], 20.0);
        assert!(
            out[1].get("param").is_none(),
            "an unmapped parameter is not linked"
        );
        assert_eq!(out[2]["type"], "point_line_distance");
        assert_eq!(out[2]["value"], 15.0);
        assert_eq!(
            out[3],
            json!({"id": "k4", "type": "diameter", "c": 4, "value": 10.0})
        );
        assert_eq!(out[4]["type"], "point_line_distance");
        assert_eq!(out[4]["value"], 15.0);
    }

    fn run_with_params(constraints: Vec<Value>, parameters: Value) -> Vec<Value> {
        let rows: Vec<Value> = constraints
            .into_iter()
            .enumerate()
            .map(|(i, definition)| {
                json!({"id": format!("f3d:model:sketch-constraint#{i}"), "sketch": SKETCH,
                       "definition": definition})
            })
            .collect();
        let model = json!({"sketch_constraints": rows, "parameters": parameters});
        let mut ctx = Context::testing(&model);
        ctx.params.insert("a".to_owned(), "theta".to_owned());
        let mut builder = Builder::default();
        let mut report = Report::default();
        for e in entities() {
            builder.entity(&e, &mut report).unwrap();
        }
        map(SKETCH, "sketch", &ctx, &mut builder, &mut report)
    }

    fn angle_param(degrees: f64) -> Value {
        json!([{"id": "a", "name": "theta", "expression": format!("{degrees} deg"), "value": {"kind": "angle", "value": degrees.to_radians()}, "ordinal": 0, "dependencies": [], "properties": {}}])
    }

    #[test]
    fn bound_angle_in_radians_survives_the_length_guard() {
        let out = run_with_params(
            vec![json!({"kind": "angle", "first": "b", "second": "d", "parameter": "a"})],
            angle_param(30.0_f64.atan2(40.0).to_degrees()),
        );
        assert_eq!(out[0]["param"], "theta");
        assert!((out[0]["value"].as_f64().unwrap() - 30.0_f64.atan2(40.0)).abs() < 1e-12);
    }

    #[test]
    fn angles_keep_the_parameter_driving_the_same_angle() {
        // The diagonal `d` runs at atan2(30, 40) ≈ 36.87° from the bottom edge `b`.
        let theta = 30.0_f64.atan2(40.0).to_degrees();
        let shown = |degrees: f64| {
            run_with_params(
                vec![json!({"kind": "angle", "first": "b", "second": "d", "parameter": "a"})],
                angle_param(degrees),
            )
        };
        let acute = shown(theta);
        assert_eq!(acute[0]["a"], 0);
        assert_eq!(acute[0]["b"], 5);
        assert!(acute[0].get("flip").is_none());
        assert_eq!(acute[0]["param"], "theta");
        assert!((acute[0]["value"].as_f64().unwrap() - theta.to_radians()).abs() < 1e-12);
        // The obtuse angle between the same lines is the reversed direction of one of them.
        let obtuse = shown(180.0 - theta);
        assert_eq!(
            (obtuse[0]["a"].clone(), obtuse[0]["flip"].clone()),
            (json!(5), json!(true))
        );
        // An angle the geometry does not have is not written.
        assert!(shown(50.0).is_empty());
    }

    #[test]
    fn an_inventor_angle_dimension_keeps_the_angle_its_parameter_shows() {
        // The diagonal `d` runs at atan2(30, 40) ≈ 36.87° from the bottom edge `b`.
        let theta = 30.0_f64.atan2(40.0).to_degrees();
        let native = |entities: Value, degrees: f64| {
            run_with_params(
                vec![json!({"kind": "native", "native_kind": "angle_dimension",
                           "entities": entities, "parameter": "a", "native_flags": 1,
                           "operands": []})],
                angle_param(degrees),
            )
        };
        let acute = native(json!(["b", "d"]), theta);
        assert_eq!(acute.len(), 1, "{acute:?}");
        assert_eq!(acute[0]["type"], "angle");
        assert_eq!(
            (acute[0]["a"].clone(), acute[0]["b"].clone()),
            (json!(0), json!(5))
        );
        assert!(acute[0].get("flip").is_none());
        assert_eq!(acute[0]["param"], "theta");
        assert!((acute[0]["value"].as_f64().unwrap() - theta.to_radians()).abs() < 1e-12);
        // The supplement between the same lines keeps its own parameter value.
        let obtuse = native(json!(["b", "d"]), 180.0 - theta);
        assert_eq!(
            (obtuse[0]["a"].clone(), obtuse[0]["flip"].clone()),
            (json!(5), json!(true))
        );
        assert_eq!(obtuse[0]["param"], "theta");
        // Either order of the lines states the same angle.
        assert_eq!(native(json!(["d", "b"]), theta).len(), 1);
        // A right angle is its own supplement: which one the parameter drives is unknown.
        assert!(native(json!(["b", "r"]), 90.0).is_empty());
        // An angle the lines don't make, a circle, and a wrong entity count are not carried.
        assert!(native(json!(["b", "d"]), 50.0).is_empty());
        assert!(native(json!(["b", "c"]), theta).is_empty());
        assert!(native(json!(["b"]), theta).is_empty());
        assert!(native(json!(["b", "d", "t"]), theta).is_empty());
        // Without a parameter value there is no way to tell which angle it shows.
        assert!(run_with_params(
            vec![json!({"kind": "native", "native_kind": "angle_dimension",
                        "entities": ["b", "d"], "parameter": "a", "operands": []})],
            json!([]),
        )
        .is_empty());
        assert!(run_with_params(
            vec![json!({"kind": "native", "native_kind": "angle_dimension",
                        "entities": ["b", "d"], "operands": []})],
            angle_param(theta),
        )
        .is_empty());
        // A dropped one keeps the reason the report gave before.
        let report = run_rows(
            vec![
                json!({"id": "inventor:design:sketch-constraint#7-1", "sketch": SKETCH,
                        "definition": {"kind": "native", "native_kind": "angle_dimension",
                                       "entities": ["b", "r"], "parameter": "a",
                                       "operands": []}}),
            ],
            vec![json!({"id": "a", "name": "d4", "value": {"kind": "angle", "value": PI / 2.0}})],
        );
        let loss = report.losses().first().unwrap();
        assert_eq!(
            loss.detail,
            "1 of 1 constraints not carried (native angle_dimension: its native operands have no resolved neutral relation [#1 \"d4\"]); its geometry is exact"
        );
    }

    #[test]
    fn an_inventor_axis_distance_dimension_keeps_half_its_parameter() {
        let native = |entities: Value, value: f64| {
            run_at_value(
                vec![
                    json!({"kind": "native", "native_kind": "axis_distance_dimension",
                           "entities": entities, "parameter": "f3d:model:parameter#1",
                           "native_flags": 0, "operands": []}),
                ],
                value,
            )
        };
        // The point `m` at (20, 0) is 20 from the left edge `l`; the parameter is twice that.
        for entities in [json!(["m", "l"]), json!(["l", "m"])] {
            let (out, report) = native(entities, 40.0);
            assert_eq!(out.len(), 1, "{out:?}");
            assert_eq!(out[0]["type"], "point_line_distance");
            assert_eq!(out[0]["l"], 3);
            assert_eq!(out[0]["value"], 20.0);
            assert_eq!(out[0]["half_of"], "width");
            // The constraint never names the source parameter, whose value is the double.
            assert!(out[0].get("param").is_none());
            assert!(report.losses().is_empty(), "{:?}", report.losses());
        }
        // Two parallel lines 30 apart stay parallel at half the parameter.
        let (out, report) = native(json!(["b", "t"]), 60.0);
        assert_eq!(out.len(), 2, "{out:?}");
        assert_eq!(
            (
                out[0]["type"].clone(),
                out[0]["a"].clone(),
                out[0]["b"].clone()
            ),
            (json!("parallel"), json!(0), json!(2))
        );
        assert_eq!(out[1]["type"], "point_line_distance");
        assert_eq!(out[1]["l"], 2);
        assert_eq!(out[1]["value"], 30.0);
        assert_eq!(out[1]["half_of"], "width");
        assert!(report.losses().is_empty(), "{:?}", report.losses());
        // A parameter equal to the distance itself, or to neither, is not carried.
        assert!(native(json!(["m", "l"]), 20.0).0.is_empty());
        assert!(native(json!(["m", "l"]), 41.0).0.is_empty());
        // Lines that are not parallel, a circle, a point on the line and a wrong count are not.
        assert!(native(json!(["b", "d"]), 40.0).0.is_empty());
        assert!(native(json!(["c", "l"]), 40.0).0.is_empty());
        assert!(native(json!(["m", "b"]), 0.0).0.is_empty());
        assert!(native(json!(["m"]), 40.0).0.is_empty());
        assert!(native(json!(["m", "l", "b"]), 40.0).0.is_empty());
        // Without a parameter value the doubled distance can't be checked.
        assert!(run_with_params(
            vec![
                json!({"kind": "native", "native_kind": "axis_distance_dimension",
                        "entities": ["m", "l"], "parameter": "a", "operands": []})
            ],
            json!([]),
        )
        .is_empty());
        // A dropped one keeps the reason the report gave before.
        let report = run_rows(
            vec![
                json!({"id": "inventor:design:sketch-constraint#7-1", "sketch": SKETCH,
                        "definition": {"kind": "native", "native_kind": "axis_distance_dimension",
                                       "entities": ["m", "l"], "operands": []}}),
            ],
            Vec::new(),
        );
        let loss = report.losses().first().unwrap();
        assert_eq!(
            loss.detail,
            "1 of 1 constraints not carried (native axis_distance_dimension: its native operands have no resolved neutral relation [#1]); its geometry is exact"
        );
    }

    #[test]
    fn angles_to_the_horizontal_axis_are_line_angles() {
        let to_axis = |degrees: f64, axis: &str| {
            run_with_params(
                vec![json!({"kind": "angle_to_axis", "entity": "d", "axis": axis,
                            "parameter": "a"})],
                angle_param(degrees),
            )
        };
        let theta = 30.0_f64.atan2(40.0).to_degrees();
        let out = to_axis(theta, "horizontal");
        assert_eq!(out[0]["type"], "line_angle");
        assert_eq!(out[0]["l"], 5);
        assert!(to_axis(-theta, "horizontal").is_empty());
        assert_eq!(to_axis(90.0 - theta, "vertical")[0]["type"], "angle");
    }

    #[test]
    fn unmapped_constraints_are_dropped_and_counted() {
        let (out, report) = run(vec![
            json!({"kind": "native", "native_kind": "Linear Dimension-1", "entities": [], "native_properties": {}, "operands": []}),
            json!({"kind": "native", "native_kind": "Linear Dimension-1", "entities": [], "native_properties": {}, "operands": []}),
            json!({"kind": "angle", "first": "b", "second": "c", "parameter": "x"}),
            json!({"kind": "horizontal", "entity": "c"}),
            json!({"kind": "vertical", "entity": "l"}),
        ]);
        assert_eq!(out.len(), 1);
        let loss = report.losses().first().unwrap();
        assert_eq!(loss.severity, Severity::Degraded);
        assert_eq!(loss.subject, "sketch \"Base\"");
        assert!(loss.detail.starts_with("4 of 5 constraints not carried ("));
        assert!(loss.detail.contains(
            "native Linear Dimension-1: its native operands have no resolved neutral relation ×2 [#1, #2]"
        ));
        assert!(loss.detail.contains("[#4]"), "{}", loss.detail);
        assert!(loss.detail.ends_with("; its geometry is exact"));
    }

    #[test]
    fn a_circle_center_alignment_on_the_circles_own_center_is_kept() {
        let center = |entities: Value| {
            json!({"kind": "native", "native_kind": "circle_center_alignment",
                   "entities": entities, "operands": []})
        };
        let rows: Vec<Value> = [
            center(json!(["c", "o"])),
            center(json!(["o", "c"])),
            center(json!(["c", "m"])),
            center(json!(["b", "o"])),
            center(json!(["c"])),
            center(json!(["c", "o", "m"])),
            json!({"kind": "native", "native_kind": "spline_point", "entities": ["c", "o"],
                   "operands": []}),
        ]
        .into_iter()
        .enumerate()
        .map(|(i, definition)| {
            json!({"id": format!("inventor:design:sketch-constraint#{i}"), "sketch": SKETCH,
                   "definition": definition})
        })
        .collect();
        let model = json!({"sketch_constraints": rows});
        let ctx = Context::testing(&model);
        let mut builder = Builder::default();
        let mut report = Report::default();
        // The circle's center is also a sketch point, as Inventor writes a hole center.
        let mut sketch = entities();
        sketch.push(entity(
            "o",
            json!({"kind": "point", "position": {"u": 20.0, "v": 15.0}}),
        ));
        for e in sketch {
            builder.entity(&e, &mut report).unwrap();
        }
        let out = map(SKETCH, "sketch \"Base\"", &ctx, &mut builder, &mut report);
        assert!(out.is_empty(), "{out:?}");
        let loss = report.losses().first().unwrap();
        assert!(
            loss.detail.starts_with("5 of 7 constraints not carried ("),
            "{}",
            loss.detail
        );
        assert!(
            loss.detail.contains(
                "native circle_center_alignment: its native operands have no resolved neutral relation ×4 [#3, #4, #5, #6]"
            ),
            "{}",
            loss.detail
        );
        assert!(
            loss.detail.contains("native spline_point"),
            "{}",
            loss.detail
        );
    }

    /// Maps raw constraint rows, as a codec writes them, against the test sketch.
    fn run_rows(rows: Vec<Value>, parameters: Vec<Value>) -> Report {
        let model = json!({"sketch_constraints": rows, "parameters": parameters});
        let ctx = Context::testing(&model);
        let mut builder = Builder::default();
        let mut report = Report::default();
        for e in entities() {
            builder.entity(&e, &mut report).unwrap();
        }
        map(SKETCH, "sketch \"Base\"", &ctx, &mut builder, &mut report);
        report
    }

    #[test]
    fn dropped_constraints_are_named_by_position_and_source_name() {
        // Inventor gives its constraints no names: a dimension is named by its parameter.
        let row = |i: usize, definition: Value| {
            json!({"id": format!("inventor:design:sketch-constraint#7-{i}"), "sketch": SKETCH,
                   "definition": definition})
        };
        let report = run_rows(
            vec![
                row(0, json!({"kind": "horizontal", "entity": "b"})),
                row(
                    1,
                    json!({"kind": "angle", "first": "b", "second": "c", "parameter": "inventor:design:parameter#3"}),
                ),
                row(2, json!({"kind": "horizontal", "entity": "c"})),
                json!({"id": "x", "sketch": SKETCH, "active": false,
                       "definition": {"kind": "horizontal", "entity": "c"}}),
                json!({"id": "y", "sketch": SKETCH, "virtual_space": true, "name": "Hold",
                       "definition": {"kind": "horizontal", "entity": "b"}}),
                json!({"id": "z", "sketch": "elsewhere",
                       "definition": {"kind": "horizontal", "entity": "c"}}),
            ],
            vec![json!({"id": "inventor:design:parameter#3", "name": "d3",
                        "value": {"kind": "angle", "value": 1.0}})],
        );
        let losses = report.losses();
        assert_eq!(losses.len(), 1, "{losses:?}");
        let detail = &losses[0].detail;
        assert!(
            detail.starts_with("3 of 4 constraints not carried ("),
            "{detail}"
        );
        assert!(detail.contains("[#2 \"d3\"]"), "{detail}");
        assert!(detail.contains("[#3]"), "{detail}");
        assert!(
            detail.contains("virtual sketch space: SolidCraft has no separate virtual solver space [#5 \"Hold\"]"),
            "{detail}"
        );
        assert!(!detail.contains("inventor:design"), "{detail}");
        assert!(detail.ends_with("; its geometry is exact"));
    }

    #[test]
    fn a_long_list_of_dropped_constraints_is_capped() {
        let rows = (0..11)
            .map(|i| {
                json!({"id": format!("c{i}"), "sketch": SKETCH,
                       "definition": {"kind": "horizontal", "entity": "c"}})
            })
            .collect();
        let report = run_rows(rows, Vec::new());
        let detail = &report.losses()[0].detail;
        assert!(
            detail.contains("×11 [#1, #2, #3, #4, #5, #6, #7, #8 and 3 more]"),
            "{detail}"
        );
    }

    #[test]
    fn reference_dimensions_stay_reference() {
        let rows = vec![json!({"kind": "radius", "entity": "c", "parameter": "p"})];
        let (out, _) = run(rows);
        assert!(out[0].get("driven").is_none());
    }

    #[test]
    fn solver_only_native_relations_keep_the_specific_binding_refusal() {
        let (out, report) = run(vec![
            json!({"kind":"native","native_kind":"scalar_equality","entities":[],"operands":[],"native_properties":{}}),
            json!({"kind":"native","native_kind":"angle_difference","entities":[],"operands":[],"native_properties":{}}),
        ]);
        assert!(out.is_empty());
        let loss = report.losses().first().unwrap();
        assert_eq!(loss.severity, Severity::Degraded);
        assert!(loss.detail.starts_with("2 of 2 constraints not carried"));
        for kind in ["scalar_equality", "angle_difference"] {
            assert!(loss.detail.contains(&format!(
                "native {kind}: solver scalar identities have no sketch entity binding"
            )));
        }
    }

    /// The relations `rows` against a sketch of `shapes`, with one length parameter of `stated`.
    fn run_on(
        shapes: &[Value],
        rows: Vec<Value>,
        stated: f64,
        target: &str,
    ) -> (Vec<Value>, Report) {
        let rows: Vec<Value> = rows
            .into_iter()
            .enumerate()
            .map(|(i, definition)| {
                json!({"id": format!("f3d:model:sketch-constraint#{i}"), "sketch": SKETCH,
                       "definition": definition})
            })
            .collect();
        let model = json!({"sketch_constraints": rows, "parameters": [
            {"id":"d", "value":{"kind":"length", "value":stated}}]});
        let mut ctx = Context::testing(&model);
        ctx.target_version = target.parse().unwrap();
        ctx.params.insert("d".to_owned(), "gap".to_owned());
        let mut builder = Builder::default();
        let mut report = Report::default();
        for e in shapes {
            builder.entity(e, &mut report).unwrap();
        }
        let out = map(SKETCH, "sketch", &ctx, &mut builder, &mut report);
        (out, report)
    }

    fn circle(key: &str, u: f64, v: f64, radius: f64) -> Value {
        entity(
            key,
            json!({"kind": "circle", "center": {"u": u, "v": v}, "radius": radius}),
        )
    }

    fn dot(key: &str, u: f64, v: f64) -> Value {
        entity(key, json!({"kind": "point", "position": {"u": u, "v": v}}))
    }

    fn types(out: &[Value]) -> Vec<&str> {
        out.iter().map(|c| c["type"].as_str().unwrap()).collect()
    }

    #[test]
    fn an_offset_holds_line_and_circle_pairs_at_the_stated_distance() {
        let shapes = [
            line("a", [0.0, 0.0], [10.0, 0.0]),
            line("b", [1.0, 2.0], [9.0, 2.0]),
            circle("inner", 30.0, 0.0, 5.0),
            circle("outer", 30.0, 0.0, 7.0),
            line("slanted", [0.0, 5.0], [10.0, 6.0]),
            circle("aside", 31.0, 0.0, 7.0),
        ];
        let offset = |a: &str, b: &str| json!({"kind":"offset","pairs":[[a,b]],"parameter":"d"});
        let (out, report) = run_on(
            &shapes,
            vec![offset("a", "b"), offset("inner", "outer")],
            2.0,
            "0.69.0",
        );
        assert!(report.losses().is_empty(), "{:?}", report.losses());
        assert_eq!(
            types(&out),
            ["parallel", "point_line_distance", "circle_circle_distance"]
        );
        assert_eq!(out[1]["value"], 2.0);
        assert_eq!(out[1]["param"], "gap");
        assert_eq!(out[2]["circles"], "nested");
        // A distance stated as a plain number is held to the same proof.
        for (stated, written) in [(2.0, 2), (-2.0, 2), (3.0, 0)] {
            let literal = json!({"kind":"offset","pairs":[["a","b"]],"parameter":null,
                "distance":stated});
            let (out, report) = run_on(&shapes, vec![literal], 2.0, "0.69.0");
            assert_eq!(out.len(), written, "{stated}: {out:?}");
            assert_eq!(report.losses().is_empty(), written > 0);
        }
        for (pair, stated, target) in [
            (offset("a", "b"), 3.0, "0.69.0"),
            (offset("a", "slanted"), 5.0, "0.69.0"),
            (offset("inner", "aside"), 2.0, "0.69.0"),
            (offset("inner", "outer"), 2.0, "0.68.0"),
            (offset("a", "inner"), 2.0, "0.69.0"),
        ] {
            let (out, report) = run_on(&shapes, vec![pair.clone()], stated, target);
            assert!(out.is_empty(), "{pair} {out:?}");
            assert_eq!(report.losses().len(), 1);
        }
    }

    #[test]
    fn distances_to_circle_edges_are_written_only_at_the_solved_gap() {
        let shapes = [
            circle("c", 0.0, 0.0, 5.0),
            circle("far", 20.0, 0.0, 3.0),
            circle("in", 1.0, 0.0, 2.0),
            dot("p", 8.0, 0.0),
            dot("q", 2.0, 0.0),
            dot("middle", 0.0, 0.0),
        ];
        let between = |a: &str, b: &str| {
            json!({"kind":"distance_loci","first":locus("entity",a),"second":locus("entity",b),
                "parameter":"d"})
        };
        for (a, b, stated, written) in [
            ("p", "c", 3.0, "point_circle_distance"),
            ("c", "q", 3.0, "point_circle_distance"),
            ("c", "far", 12.0, "circle_circle_distance"),
            ("in", "c", 2.0, "circle_circle_distance"),
        ] {
            let (out, report) = run_on(&shapes, vec![between(a, b)], stated, "0.69.0");
            assert!(report.losses().is_empty(), "{:?}", report.losses());
            assert_eq!(types(&out), [written]);
            assert_eq!(out[0]["value"], stated);
            assert_eq!(out[0]["param"], "gap");
        }
        for (a, b, stated, target) in [
            // The farthest distance, not the gap.
            ("p", "c", 13.0, "0.69.0"),
            ("middle", "c", 5.0, "0.69.0"),
            ("p", "c", 3.0, "0.68.0"),
        ] {
            let (out, report) = run_on(&shapes, vec![between(a, b)], stated, target);
            assert!(out.is_empty(), "{out:?}");
            assert_eq!(report.losses().len(), 1);
        }
    }

    #[test]
    fn a_linear_pattern_follows_its_line_and_holds_each_point_once() {
        let shapes = [
            line("seed", [0.0, 0.0], [0.0, 1.0]),
            line("copy", [4.0, 0.0], [4.0, 1.0]),
            line("rail", [0.0, -2.0], [5.0, -2.0]),
            dot("end", 0.0, 1.0),
            dot("end1", 4.0, 1.0),
        ];
        let pattern = |pitch: f64| {
            json!({"kind":"linear_pattern","line":"rail","reversed":false,"pitch":pitch,
                "seed":["seed","end"],"instances":[{"index":1,"entities":["copy","end1"]}]})
        };
        let (out, report) = run_on(&shapes, vec![pattern(4.0)], 0.0, "0.69.0");
        assert!(report.losses().is_empty(), "{:?}", report.losses());
        assert_eq!(types(&out), ["pattern_point", "pattern_point"]);
        assert_eq!(out[0]["directions"][0][1], json!([4.0, 0.0]));
        assert_eq!(out[0]["offset"], json!([0.0, 0.0]));
        let (out, report) = run_on(&shapes, vec![pattern(5.0)], 0.0, "0.69.0");
        assert!(out.is_empty(), "{out:?}");
        assert_eq!(report.losses().len(), 1);
    }

    #[test]
    fn a_circular_pattern_about_the_origin_turns_its_seed() {
        let shapes = [
            circle("seed", 3.0, 0.0, 1.0),
            circle("copy", -3.0, 0.0, 1.0),
        ];
        let pattern = json!({"kind":"circular_pattern","pattern":{"center":{"kind":"origin"},
            "seed":["seed"],"instances":[{"angle":PI,"entities":["copy"]}]}});
        let (out, report) = run_on(&shapes, vec![pattern], 0.0, "0.69.0");
        assert!(report.losses().is_empty(), "{:?}", report.losses());
        assert_eq!(types(&out), ["pattern_radius", "pattern_point"]);
    }

    #[test]
    fn a_point_level_with_the_origin_must_be_solved_there() {
        let shapes = [dot("level", 3.0, 0.0), dot("above", 3.0, 1.0)];
        let level = |p: &str| {
            json!({"kind":"same_coordinate","relation":{"axis":"v",
                "first":locus("entity",p),"second":{"kind":"origin"}}})
        };
        let (out, _) = run_on(&shapes, vec![level("level")], 0.0, "0.69.0");
        assert_eq!(types(&out), ["horizontal_points"]);
        let (out, report) = run_on(&shapes, vec![level("above")], 0.0, "0.69.0");
        assert!(out.is_empty(), "{out:?}");
        assert_eq!(report.losses().len(), 1);
    }

    #[test]
    fn a_relation_to_outside_geometry_says_why_it_is_not_carried() {
        let (out, report) = run(vec![json!({"kind":"native",
            "native_kind":"tangent to an entity of another sketch",
            "entities":[],"operands":[],"native_properties":{},"outside":true})]);
        assert!(out.is_empty());
        let losses = format!("{:?}", report.losses());
        assert!(
            losses.contains("tangent to an entity of another sketch"),
            "{losses}"
        );
        assert!(losses.contains("holds no link"), "{losses}");
    }

    #[test]
    fn an_end_of_an_elliptical_arc_is_a_point_of_its_conic() {
        let shapes = [
            entity(
                "e",
                json!({"kind":"ellipse","center":{"u":0.0,"v":0.0},"major_angle":0.0,
                    "major_radius":4.0,"minor_radius":2.0,
                    "bounds":[0.0, std::f64::consts::FRAC_PI_2]}),
            ),
            line("l", [4.0, 0.0], [6.0, 0.0]),
        ];
        let tie = json!({"kind":"coincident_loci",
            "loci":[locus("start","e"), locus("start","l")]});
        let (out, report) = run_on(&shapes, vec![tie], 0.0, "0.69.0");
        // The conic's end and the line's end are one point already.
        assert!(report.losses().is_empty(), "{:?}", report.losses());
        assert!(out.is_empty(), "{out:?}");
    }

    fn mirrored(a: &str, b: &str, axis: Value) -> Value {
        json!({"kind":"symmetric","first":locus("entity",a),"second":locus("entity",b),
            "axis":axis})
    }

    fn about_line() -> Value {
        json!("mirror")
    }

    #[test]
    fn mirrored_points_lines_circles_and_arcs_are_held_about_their_line() {
        let quarter = |key: &str, u: f64, start: f64| {
            entity(
                key,
                json!({"kind":"arc","center":{"u":u,"v":10.0},"radius":1.0,
                    "start_angle":start,"end_angle":start + std::f64::consts::FRAC_PI_2}),
            )
        };
        let shapes = [
            line("mirror", [0.0, -5.0], [0.0, 20.0]),
            dot("p", -2.0, 1.0),
            dot("q", 2.0, 1.0),
            line("a", [-3.0, 2.0], [-4.0, 3.0]),
            line("b", [4.0, 3.0], [3.0, 2.0]),
            circle("c", -8.0, 0.0, 1.0),
            circle("d", 8.0, 0.0, 1.0),
            quarter("e", -5.0, 0.0),
            quarter("f", 5.0, std::f64::consts::FRAC_PI_2),
            dot("low", 2.0, 0.5),
            circle("wide", 8.0, 0.0, 2.0),
            line("long", [4.0, 3.0], [2.0, 1.0]),
        ];
        for (a, b, written) in [
            ("p", "q", vec!["symmetric"]),
            ("a", "b", vec!["symmetric", "symmetric"]),
            ("c", "d", vec!["equal", "symmetric"]),
            ("e", "f", vec!["symmetric", "symmetric", "symmetric"]),
        ] {
            let (out, report) = run_on(&shapes, vec![mirrored(a, b, about_line())], 0.0, "0.69.0");
            assert!(report.losses().is_empty(), "{a} {b} {:?}", report.losses());
            assert_eq!(types(&out), written, "{a} {b}");
            assert!(out.iter().all(|row| row.get("mirrored").is_none()));
        }
        for (a, b) in [("p", "low"), ("c", "wide"), ("a", "long"), ("p", "c")] {
            let (out, report) = run_on(&shapes, vec![mirrored(a, b, about_line())], 0.0, "0.69.0");
            assert!(out.is_empty(), "{a} {b} {out:?}");
            assert_eq!(report.losses().len(), 1);
        }
    }

    #[test]
    fn a_pair_another_relation_holds_is_not_mirrored_twice() {
        let shapes = [
            line("mirror", [0.0, -5.0], [0.0, 5.0]),
            dot("p", -2.0, 1.0),
            dot("q", 2.0, 1.0),
            line("left", [-3.0, 3.0], [0.0, 3.0]),
            line("right", [0.0, 3.0], [3.0, 3.0]),
        ];
        let once = mirrored("p", "q", about_line());
        let back = mirrored("q", "p", about_line());
        let (out, _) = run_on(&shapes, vec![once, back], 0.0, "0.69.0");
        assert_eq!(types(&out), ["symmetric"]);
        assert_eq!(out[0]["id"], "k1");
        // Mirrored lines that meet on the line share one point, which stays on it.
        let halves = mirrored("left", "right", about_line());
        let (out, report) = run_on(&shapes, vec![halves], 0.0, "0.69.0");
        assert!(report.losses().is_empty(), "{:?}", report.losses());
        assert_eq!(types(&out), ["symmetric", "point_on_curve"]);
        let held = [
            json!({"type":"coincident","p":1,"q":2}),
            json!({"type":"symmetric","p":2,"q":1,"l":0}),
            json!({"type":"pattern_point","p":3,"q":4}),
            json!({"type":"symmetric","p":4,"q":3,"l":0}),
        ];
        assert_eq!(
            types(&unheld_mirrors(held.to_vec())),
            ["coincident", "point_on_curve", "pattern_point"]
        );
    }

    /// The relations `rows` in a sketch whose x runs along the model's x, three units behind
    /// the plane x = 0.
    fn run_on_plane(shapes: &[Value], rows: &[Value]) -> (Vec<Value>, Report, Builder) {
        let rows: Vec<Value> = rows
            .iter()
            .enumerate()
            .map(|(i, definition)| {
                json!({"id": format!("f3d:model:sketch-constraint#{i}"), "sketch": SKETCH,
                       "definition": definition})
            })
            .collect();
        let model = json!({"sketch_constraints": rows});
        let ctx = Context::testing(&model);
        let mut builder = Builder::on_plane([[-3.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]);
        let mut report = Report::default();
        for e in shapes {
            builder.entity(e, &mut report).unwrap();
        }
        let out = map(SKETCH, "sketch", &ctx, &mut builder, &mut report);
        (out, report, builder)
    }

    #[test]
    fn a_default_plane_seen_edge_on_becomes_one_fixed_line() {
        let shapes = [
            dot("p", 1.0, 1.0),
            dot("q", 5.0, 1.0),
            dot("r", 1.0, 2.0),
            dot("s", 5.0, 2.0),
        ];
        let right = json!({"kind":"principal","value":"yz_plane"});
        let rows = [mirrored("p", "q", right.clone()), mirrored("r", "s", right)];
        let (out, report, builder) = run_on_plane(&shapes, &rows);
        assert!(report.losses().is_empty(), "{:?}", report.losses());
        assert_eq!(types(&out), ["symmetric", "symmetric"]);
        assert_eq!(out[0]["l"], out[1]["l"]);
        assert_eq!(builder.axes.len(), 1);
        assert_eq!(builder.curve_count(), 1);

        // The plane z = 0 is the sketch's own, so it shows as no line.
        let level = mirrored("p", "q", json!({"kind":"principal","value":"xy_plane"}));
        let (out, report, _) = run_on_plane(&shapes, &[level]);
        assert!(out.is_empty(), "{out:?}");
        assert_eq!(report.losses().len(), 1);
    }
}
