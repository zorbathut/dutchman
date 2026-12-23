//! The two closed section sketches of a loft that is a thin wall between two open sections.
//!
//! SolidCraft lofts closed profiles, so each open section becomes the outline of its wall: the
//! section's lines, their copies one wall thickness to the stated side, and a line across each
//! end. At a corner both faces of the wall turn about one center, the inner face with the
//! inside radius and the outer face with that radius plus the thickness.
//!
//! The outlines give the source's shape only where every wall between the sections is flat and
//! every bend keeps its angle. That holds for sections in parallel planes whose lines have the
//! same directions one by one; anything else is refused by name. The thickness is laid out in
//! the section planes, so the caller asks for a check of the rebuilt body.
//!
//! Each sketch keeps the thickness and the inside radius as dimensions, and the source's own
//! section as fixed lines, so an edit of either value moves only the wall.

use serde_json::{json, Value};

use super::sketch::{cross, dot, number, synthesized, unit, COINCIDENT, P2, V3};
use super::Context;

/// The shortest edge an outline may have, in mm: sketch points closer than a tenth of this
/// become one point.
const SHORTEST: f64 = 1e-3;
/// Directions closer than this, in radians, are one direction.
const ALIGNED: f64 = 1e-7;
/// The most lines a section may have.
const MAX_LINES: usize = 50;
/// The chords an arc is checked with for walls that run into each other.
const CHORDS: u32 = 8;

fn sub(a: P2, b: P2) -> P2 {
    let ([ax, ay], [bx, by]) = (a, b);
    [ax - bx, ay - by]
}

fn along(a: P2, d: P2, t: f64) -> P2 {
    let ([ax, ay], [dx, dy]) = (a, d);
    [ax + dx * t, ay + dy * t]
}

fn turn(a: P2, b: P2) -> f64 {
    let ([ax, ay], [bx, by]) = (a, b);
    (ax * by - ay * bx).atan2(ax * bx + ay * by)
}

fn near(a: P2, b: P2) -> bool {
    let [x, y] = sub(a, b);
    x.hypot(y) <= COINCIDENT
}

/// The left normal of a direction.
fn left_of([x, y]: P2) -> P2 {
    [-y, x]
}

/// One straight stretch of an open section.
#[derive(Clone, Copy, Debug)]
struct Line {
    start: P2,
    direction: P2,
    length: f64,
}

/// An open section in its sketch's coordinates.
struct Section {
    lines: Vec<Line>,
    /// Sketch origin and axes, in model space.
    frame: (V3, V3, V3),
    normal: V3,
}

impl Section {
    /// A direction in the sketch, in model space.
    fn world(&self, [u, v]: P2) -> V3 {
        let (_, x, y) = self.frame;
        add(scale(x, u), scale(y, v))
    }
}

fn scale([x, y, z]: V3, k: f64) -> V3 {
    [x * k, y * k, z * k]
}

fn add([ax, ay, az]: V3, [bx, by, bz]: V3) -> V3 {
    [ax + bx, ay + by, az + bz]
}

/// The wall of a thin loft.
#[derive(Clone, Copy, Debug)]
struct Wall {
    thickness: f64,
    /// 1 when the wall lies on the left of its sections, -1 on the right.
    side: f64,
    /// The inside bend radius, zero for sharp corners; `None` when the source leaves it out.
    radius: Option<f64>,
}

impl Wall {
    fn read(wall: &Value) -> Result<Self, String> {
        let thickness = number(wall.get("thickness"))
            .filter(|t| *t >= SHORTEST)
            .ok_or("its wall has no thickness SolidCraft can draw")?;
        let side = match wall.get("side").and_then(Value::as_str) {
            Some("left") => 1.0,
            Some("right") => -1.0,
            _ => return Err("the side its wall lies on is not stated".to_owned()),
        };
        let radius = number(wall.get("inside_radius"));
        if radius.is_some_and(|r| r != 0.0 && r < SHORTEST) {
            return Err("its inside bend radius is too small for SolidCraft to draw".to_owned());
        }
        Ok(Wall {
            thickness,
            side,
            radius,
        })
    }
}

/// The section sketches of a thin loft, to write just before it, and the loft's sections.
pub(super) fn sections(
    feature: &Value,
    sources: &[Value],
    wall: &Value,
    ctx: &mut Context,
    preceding: &[Value],
) -> Result<(Vec<Value>, Vec<Value>), String> {
    if !crate::VersionGate::ThinLoft.supported(ctx.target_version) {
        return Err(
            "thin-wall lofts need SolidCraft 0.69 or newer; kept the final geometry".to_owned(),
        );
    }
    let wall = Wall::read(wall)?;
    let [first, second] = sources else {
        return Err("a thin loft through more than two sections is not supported yet".to_owned());
    };
    let (first, second) = (read(first, ctx)?, read(second, ctx)?);
    matching(&first, &second)?;
    let base = super::name(feature).unwrap_or("Loft").to_owned();
    let thickness = driver(feature, ctx, wall.thickness);
    let radius = wall
        .radius
        .filter(|r| *r > 0.0)
        .and_then(|r| driver(feature, ctx, r));
    let mut sketches: Vec<Value> = Vec::new();
    let mut picks = Vec::new();
    for (index, section) in [first, second].iter().enumerate() {
        let outline = Outline::new(&section.lines, wall)?;
        let name = ctx.unique_name(
            &json!({"name": format!("{base} section {}", index + 1)}),
            preceding.iter().chain(&sketches),
        );
        let id = ctx.id();
        let (sketch, curves) = outline.sketch(
            id,
            &name,
            section.frame,
            thickness.as_deref(),
            radius.as_deref(),
        )?;
        sketches.push(sketch);
        picks.push(json!({"sketch": id, "profiles": {"type": "curves", "loops": [curves]}}));
    }
    Ok((sketches, picks))
}

/// The parameter that drives `value`, when the source binds one that holds it unsigned.
fn driver(feature: &Value, ctx: &Context, value: f64) -> Option<String> {
    ctx.bound_parameter(feature, value)
        .filter(|name| ctx.params.values().any(|written| written == name))
}

/// Reads an open section: lines that form one chain, whatever order the sketch lists them in.
fn read(section: &Value, ctx: &Context) -> Result<Section, String> {
    let reference = super::profile::planar(
        section
            .get("value")
            .ok_or("its loft section has no value")?,
    );
    let value = reference.get("value").unwrap_or(&Value::Null);
    let (sketch, ids): (&str, Vec<&str>) = match reference.get("kind").and_then(Value::as_str) {
        Some("sketch") => {
            let sketch = value.as_str().ok_or("its loft section is malformed")?;
            let ids = super::profile::sketch_entities(ctx, sketch)
                .into_iter()
                .filter(|row| row.get("construction").and_then(Value::as_bool) != Some(true))
                .filter(|row| {
                    !matches!(
                        row.pointer("/geometry/kind").and_then(Value::as_str),
                        Some("point" | "reference_line")
                    )
                })
                .map(|row| row.get("id").and_then(Value::as_str))
                .collect::<Option<_>>();
            (sketch, ids.ok_or("its loft section is malformed")?)
        }
        Some("sketch_entities") => {
            let ids = value.get("entities").and_then(Value::as_array);
            let ids = ids.map(|ids| ids.iter().map(Value::as_str).collect::<Option<_>>());
            (
                value
                    .get("sketch")
                    .and_then(Value::as_str)
                    .ok_or("its loft section is malformed")?,
                ids.flatten().ok_or("its loft section is malformed")?,
            )
        }
        _ => {
            return Err(
                "a thin loft section that is not a sketch or a list of its lines is not \
                 supported yet"
                    .to_owned(),
            )
        }
    };
    if ids.len() > MAX_LINES {
        return Err(format!(
            "a thin loft section of more than {MAX_LINES} lines is not supported yet"
        ));
    }
    let mapped = ctx
        .sketches
        .get(sketch)
        .ok_or("a section's sketch is not an earlier mapped sketch")?;
    let mut open = Vec::with_capacity(ids.len());
    for id in ids {
        let curve = mapped
            .curve(id)
            .ok_or("its loft section uses a curve the sketch does not carry")?;
        let ("line", Some(start), Some(end)) = (curve.kind, curve.start, curve.end) else {
            return Err(
                "a thin loft section with a curve that is not a line is not supported yet"
                    .to_owned(),
            );
        };
        open.push((start, end));
    }
    let mut points = Vec::with_capacity(open.len() + 1);
    for index in walk(open)? {
        points.push(
            mapped
                .points
                .get(index)
                .map(|(_, at)| *at)
                .ok_or("its loft section uses a point the sketch does not carry")?,
        );
    }
    let normal = unit(cross(mapped.x_dir, mapped.y_dir)).ok_or("a section has no plane")?;
    if dot(normal, mapped.normal) <= 0.0 {
        return Err("the left and right of a section's sketch are not known".to_owned());
    }
    Ok(Section {
        lines: straighten(&points)?,
        frame: (mapped.origin, mapped.x_dir, mapped.y_dir),
        normal,
    })
}

/// The points of an open chain, from its lines' start and end points, in the direction in which
/// the first line the sketch lists runs from its start to its end. The side of the wall is given
/// relative to that line, as for a contour flange; the other lines may be stored either way.
fn walk(mut lines: Vec<(usize, usize)>) -> Result<Vec<usize>, String> {
    const BROKEN: &str = "the lines of a thin loft section do not form one open chain, so the \
                          side of its wall is not known";
    if lines.is_empty() {
        return Err("a thin loft section has no lines".to_owned());
    }
    let (start, end) = lines.remove(0);
    if start == end {
        return Err(BROKEN.to_owned());
    }
    let mut points = vec![start, end];
    // Once past the end of the first line, and once past its start.
    for _ in 0..2 {
        while let Some(&at) = points.last() {
            let mut touching = lines.iter().enumerate().filter_map(|(index, &(a, b))| {
                if a == at {
                    Some((index, b))
                } else if b == at {
                    Some((index, a))
                } else {
                    None
                }
            });
            let Some((index, next)) = touching.next() else {
                break;
            };
            if touching.next().is_some() {
                return Err(BROKEN.to_owned());
            }
            if points.contains(&next) {
                return Err(if points.first() == Some(&next) {
                    "a thin loft with a closed section is not supported yet".to_owned()
                } else {
                    BROKEN.to_owned()
                });
            }
            lines.swap_remove(index);
            points.push(next);
        }
        points.reverse();
    }
    if !lines.is_empty() {
        return Err(BROKEN.to_owned());
    }
    Ok(points)
}

/// The straight stretches through `points`, taking lines that go on in one direction as one.
fn straighten(points: &[P2]) -> Result<Vec<Line>, String> {
    let mut lines: Vec<Line> = Vec::with_capacity(points.len());
    for pair in points.windows(2) {
        let &[start, end] = pair else { continue };
        let [dx, dy] = sub(end, start);
        let length = dx.hypot(dy);
        if !(length.is_finite() && length > COINCIDENT) {
            return Err("a line of a thin loft section has no length".to_owned());
        }
        let direction = [dx / length, dy / length];
        if let Some(last) = lines.last_mut() {
            let angle = turn(last.direction, direction);
            if angle.abs() <= ALIGNED {
                last.length += length;
                continue;
            }
            if angle.abs() >= std::f64::consts::PI - ALIGNED {
                return Err(
                    "a thin loft section that folds back on itself is not supported yet".to_owned(),
                );
            }
        }
        lines.push(Line {
            start,
            direction,
            length,
        });
    }
    Ok(lines)
}

/// Whether the wall between two sections is flat at every line: one to one, in parallel planes.
fn matching(first: &Section, second: &Section) -> Result<(), String> {
    if first.lines.len() != second.lines.len() {
        return Err(format!(
            "a thin loft between sections with {} and {} corners is not supported yet: which \
             corners belong together is not known",
            first.lines.len().saturating_sub(1),
            second.lines.len().saturating_sub(1)
        ));
    }
    let across = cross(first.normal, second.normal);
    if dot(across, across).sqrt() > ALIGNED {
        return Err(
            "a thin loft between sections that are not parallel is not supported yet: the wall \
             is not equally thick between them"
                .to_owned(),
        );
    }
    if dot(first.normal, second.normal) < 0.0 {
        return Err(
            "the sections of the thin loft face opposite ways, so the side of its wall is not \
             known"
                .to_owned(),
        );
    }
    let apart = add(second.frame.0, scale(first.frame.0, -1.0));
    if dot(apart, first.normal).abs() < SHORTEST {
        return Err(
            "a thin loft between two sections in one plane is not supported yet".to_owned(),
        );
    }
    for (index, (a, b)) in first.lines.iter().zip(&second.lines).enumerate() {
        let gap = add(
            first.world(a.direction),
            scale(second.world(b.direction), -1.0),
        );
        if dot(gap, gap).sqrt() > ALIGNED {
            return Err(format!(
                "line {} of the two sections runs in different directions; a thin loft with a \
                 twisted wall is not supported yet",
                index + 1
            ));
        }
    }
    Ok(())
}

/// A corner of a wall whose two faces turn about `center`.
#[derive(Clone, Copy, Debug)]
struct Bend {
    center: P2,
    /// The signed angle the section turns by.
    angle: f64,
    /// The radius of the face on the section's lines, and of the face one thickness away.
    front: f64,
    back: f64,
}

/// A stretch of one face of the wall.
type Edge = (P2, P2);

/// The outline of a wall: its two faces, line by line, and the bends between them.
#[derive(Debug)]
struct Outline {
    lines: Vec<Line>,
    front: Vec<Edge>,
    back: Vec<Edge>,
    /// One for each corner; empty when the corners are sharp.
    bends: Vec<Bend>,
    wall: Wall,
}

impl Outline {
    fn new(lines: &[Line], wall: Wall) -> Result<Self, String> {
        let turns: Vec<f64> = lines
            .windows(2)
            .filter_map(|pair| match pair {
                [a, b] => Some(turn(a.direction, b.direction)),
                _ => None,
            })
            .collect();
        let radius =
            match wall.radius {
                Some(radius) => radius,
                None if turns.is_empty() => 0.0,
                None => return Err(
                    "the inside radius of its bends is not stated, so its corners are not known"
                        .to_owned(),
                ),
            };
        // How far a corner takes each face's end back along the line.
        let set_back = |angle: Option<f64>| -> (f64, f64) {
            let Some(angle) = angle else {
                return (0.0, 0.0);
            };
            let half = (angle.abs() / 2.0).tan();
            let inside = angle * wall.side > 0.0;
            if radius > 0.0 {
                let front = if inside {
                    radius + wall.thickness
                } else {
                    radius
                };
                (front * half, front * half)
            } else if inside {
                (0.0, wall.thickness * half)
            } else {
                (0.0, -wall.thickness * half)
            }
        };
        let mut front = Vec::with_capacity(lines.len());
        let mut back = Vec::with_capacity(lines.len());
        let mut bends = Vec::new();
        for (index, line) in lines.iter().enumerate() {
            let before = set_back(index.checked_sub(1).and_then(|i| turns.get(i)).copied());
            let after = set_back(turns.get(index).copied());
            let face = |from: f64, to: f64, away: f64| -> Result<Edge, String> {
                if line.length - from - to < SHORTEST {
                    return Err(format!(
                        "line {} of a section is too short for the wall and the bends at its ends",
                        index + 1
                    ));
                }
                let base = along(line.start, left_of(line.direction), wall.side * away);
                Ok((
                    along(base, line.direction, from),
                    along(base, line.direction, line.length - to),
                ))
            };
            let edge = face(before.0, after.0, 0.0)?;
            front.push(edge);
            back.push(face(before.1, after.1, wall.thickness)?);
            if let Some(&angle) = turns.get(index).filter(|_| radius > 0.0) {
                if radius * (angle.abs() / 2.0).tan() < SHORTEST {
                    return Err(format!(
                        "corner {} of a section turns too little for SolidCraft to draw its bend",
                        index + 1
                    ));
                }
                let inside = angle * wall.side > 0.0;
                let (near, far) = if inside {
                    (radius + wall.thickness, radius)
                } else {
                    (radius, radius + wall.thickness)
                };
                bends.push(Bend {
                    center: along(edge.1, left_of(line.direction), angle.signum() * near),
                    angle,
                    front: near,
                    back: far,
                });
            }
        }
        let outline = Outline {
            lines: lines.to_vec(),
            front,
            back,
            bends,
            wall,
        };
        if outline.meets_itself() {
            return Err(
                "a thin loft whose wall runs into itself in a section is not supported yet"
                    .to_owned(),
            );
        }
        Ok(outline)
    }

    /// The outline's corners in order, with chords for its arcs.
    fn samples(&self) -> Vec<P2> {
        let face = |edges: &[Edge], back: bool| {
            let mut out = Vec::new();
            for (index, &(start, end)) in edges.iter().enumerate() {
                out.extend([start, end]);
                let Some(bend) = self.bends.get(index) else {
                    continue;
                };
                let [dx, dy] = sub(end, bend.center);
                let radius = if back { bend.back } else { bend.front };
                let from = dy.atan2(dx);
                out.extend((1..CHORDS).map(|step| {
                    let at = from + bend.angle * f64::from(step) / f64::from(CHORDS);
                    along(bend.center, [at.cos(), at.sin()], radius)
                }));
            }
            out
        };
        let mut out = face(&self.front, false);
        let mut back = face(&self.back, true);
        back.reverse();
        out.extend(back);
        // Neighboring edges share a corner that each computes for itself.
        out.dedup_by(|a, b| near(*a, *b));
        if let (Some(&first), Some(&last)) = (out.first(), out.last()) {
            if out.len() > 1 && near(first, last) {
                out.pop();
            }
        }
        out
    }

    /// Whether two edges of the outline that are not neighbors touch.
    fn meets_itself(&self) -> bool {
        let points = self.samples();
        let edges: Vec<Edge> = points
            .iter()
            .copied()
            .zip(points.iter().copied().cycle().skip(1))
            .collect();
        let count = edges.len();
        edges.iter().enumerate().any(|(i, &a)| {
            edges
                .iter()
                .enumerate()
                .skip(i + 2)
                .any(|(j, &b)| !(i == 0 && j + 1 == count) && touch(a, b))
        })
    }

    /// The outline as a sketch, and the ids of the curves that bound its profile.
    fn sketch(
        &self,
        id: u64,
        name: &str,
        frame: (V3, V3, V3),
        thickness: Option<&str>,
        radius: Option<&str>,
    ) -> Result<(Value, Vec<String>), String> {
        let bent = !self.bends.is_empty();
        let line = |id: String, a: P2, b: P2, construction: bool| {
            let ([au, av], [bu, bv]) = (a, b);
            json!({"id": id, "construction": construction, "geometry": {"kind": "line",
                "start": {"u": au, "v": av}, "end": {"u": bu, "v": bv}}})
        };
        let arc = |id: String, bend: &Bend, from: P2, radius: f64, sweep: f64| {
            let [u, v] = bend.center;
            let [dx, dy] = sub(from, bend.center);
            let start = dy.atan2(dx);
            json!({"id": id, "construction": false, "geometry": {"kind": "arc",
                "center": {"u": u, "v": v}, "radius": radius,
                "start_angle": start, "end_angle": start + sweep}})
        };
        let mut rows = Vec::new();
        // The source's lines, sharp at the corners, carry the rounded face.
        if bent {
            for (index, l) in self.lines.iter().enumerate() {
                let end = along(l.start, l.direction, l.length);
                rows.push(line(format!("rail{index}"), l.start, end, true));
            }
        }
        let carriers = rows.len();
        for (index, &(start, end)) in self.front.iter().enumerate() {
            rows.push(line(format!("front{index}"), start, end, false));
            if let Some(bend) = self.bends.get(index) {
                let id = format!("front bend{index}");
                rows.push(arc(id, bend, end, bend.front, bend.angle));
            }
        }
        let ends = |edges: &[Edge]| Some((edges.first()?.0, edges.last()?.1));
        let ((front_start, front_end), (back_start, back_end)) = ends(&self.front)
            .zip(ends(&self.back))
            .ok_or("a thin loft section has no lines")?;
        rows.push(line("last end".to_owned(), front_end, back_end, false));
        for (index, &(start, end)) in self.back.iter().enumerate().rev() {
            if let Some((bend, &(next, _))) = self.bends.get(index).zip(self.back.get(index + 1)) {
                let id = format!("back bend{index}");
                rows.push(arc(id, bend, next, bend.back, -bend.angle));
            }
            rows.push(line(format!("back{index}"), end, start, false));
        }
        rows.push(line("first end".to_owned(), back_start, front_start, false));

        let (mut sketch, mapped) = synthesized(id, name, frame, &rows)?;
        let curve = |id: &str| {
            mapped
                .curve(id)
                .ok_or("a thin loft section could not be drawn")
        };
        let mut boundary = Vec::new();
        for row in rows.iter().skip(carriers) {
            let id = row.get("id").and_then(Value::as_str).unwrap_or("");
            boundary.extend(curve(id)?.ids());
        }

        let carrier = if bent { "rail" } else { "front" };
        let dimension = |mut row: Value, name: Option<&str>| {
            if let (Some(name), Some(fields)) = (name, row.as_object_mut()) {
                fields.insert("param".to_owned(), json!(name));
            }
            row
        };
        let mut ties = Vec::new();
        let last = self.lines.len().saturating_sub(1);
        for index in 0..self.lines.len() {
            let along = curve(&format!("{carrier}{index}"))?.index;
            let front = curve(&format!("front{index}"))?;
            let back = curve(&format!("back{index}"))?;
            ties.push(json!({"type": "parallel", "a": back.index, "b": along}));
            // Bends carry the thickness on from the first line; sharp corners do not.
            if index == 0 || !bent {
                ties.push(dimension(
                    json!({"type": "point_line_distance", "p": back.start, "l": along,
                        "value": self.wall.thickness}),
                    thickness,
                ));
            }
            for (at_corner, point) in [(index > 0, front.start), (index < last, front.end)] {
                if bent && at_corner {
                    ties.push(json!({"type": "point_on_curve", "p": point, "c": along}));
                }
            }
        }
        for (end, index) in [("first end", 0), ("last end", last)] {
            ties.push(json!({"type": "perpendicular", "a": curve(end)?.index,
                "b": curve(&format!("{carrier}{index}"))?.index}));
        }
        let mut first_inner = None;
        for (index, bend) in self.bends.iter().enumerate() {
            for face in ["front", "back"] {
                let arc = curve(&format!("{face} bend{index}"))?.index;
                for neighbor in [index, index + 1] {
                    let line = curve(&format!("{face}{neighbor}"))?.index;
                    ties.push(json!({"type": "tangent", "a": line, "b": arc}));
                }
            }
            // One radius for all bends, so one edit changes them together.
            let (inner, value) = if bend.front < bend.back {
                ("front", bend.front)
            } else {
                ("back", bend.back)
            };
            let inner = curve(&format!("{inner} bend{index}"))?.index;
            ties.push(match first_inner {
                Some(first) => json!({"type": "equal", "a": first, "b": inner}),
                None => dimension(
                    json!({"type": "radius", "c": inner, "value": value}),
                    radius,
                ),
            });
            first_inner.get_or_insert(inner);
        }
        for (index, tie) in ties.iter_mut().enumerate() {
            if let Some(fields) = tie.as_object_mut() {
                fields.insert("id".to_owned(), json!(format!("k{}", index + 1)));
            }
        }
        for index in 0..self.lines.len() {
            let at = curve(&format!("{carrier}{index}"))?.index;
            if let Some(fields) = sketch
                .pointer_mut(&format!("/sketch/curves/{at}"))
                .and_then(Value::as_object_mut)
            {
                fields.insert("fixed".to_owned(), json!(true));
            }
        }
        if let Some(fields) = sketch.get_mut("sketch").and_then(Value::as_object_mut) {
            fields.insert("constraints".to_owned(), Value::Array(ties));
        }
        Ok((sketch, boundary))
    }
}

/// Whether two segments come within [`COINCIDENT`] of each other.
fn touch((a, b): Edge, (c, d): Edge) -> bool {
    let side = |p: P2, q: P2, r: P2| {
        let ([ux, uy], [vx, vy]) = (sub(q, p), sub(r, p));
        ux * vy - uy * vx
    };
    let on = |p: P2, q: P2, r: P2| {
        let ([ux, uy], [vx, vy]) = (sub(q, p), sub(r, p));
        let length = ux * ux + uy * uy;
        let t = if length > 0.0 {
            ((ux * vx + uy * vy) / length).clamp(0.0, 1.0)
        } else {
            0.0
        };
        (vx - ux * t).hypot(vy - uy * t) <= COINCIDENT
    };
    (side(a, b, c) * side(a, b, d) < 0.0 && side(c, d, a) * side(c, d, b) < 0.0)
        || on(a, b, c)
        || on(a, b, d)
        || on(c, d, a)
        || on(c, d, b)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests;
