//! Where the sketch of an extrude or revolve lies in the coordinates of the body the step changed.
//!
//! A timeline can hold such a step without saying which component owns it, and the component its
//! body ended in can have moved since. The stored state after the step holds the body in its own
//! coordinates, with faces on the sketch's plane, or about the axis, and along the curves the
//! step took. A placement
//! of the sketch that puts it on those faces is the one the step was made at. Nothing else about
//! the step is taken as evidence.
//!
//! A step can also take its profile from a sketch of another component, and either component can
//! have moved since. The same faces then say whether the sketch lay where the components' current
//! positions put it, or where its own coordinates do ([`stays`]).

use std::collections::{BTreeMap, BTreeSet};

use cadmpeg_ir::design::feature::Feature;
use cadmpeg_ir::document::{Design, Topology};
use serde_json::Value;

use super::primitive_frame::{
    cross, dot, face_surfaces, field, length, minus, parallel, unit, vector, Vector, NEAR,
};
use crate::design_history::ScopeHistory;
use crate::placement::{Placement3x4, IDENTITY};

/// The most faces a body can have for its step to be placed by them.
const MAX_FACES: usize = 20_000;

/// The most curves a profile can have for its step to be placed by them.
const MAX_CURVES: usize = 2_000;

/// A face of the body that can lie along an extruded curve or on a sketch's plane.
#[derive(Clone)]
enum Face {
    Plane {
        origin: Vector,
        normal: Vector,
    },
    Cylinder {
        origin: Vector,
        axis: Vector,
        radius: f64,
    },
}

/// A curve the extrude took, in the coordinates its sketch states.
enum Curve {
    Line(Vector, Vector),
    Round(Vector, f64),
}

/// The sketch one step took its profile from, and the faces its body had right after it.
pub(super) struct Evidence {
    /// The sketch every pick of the profile names.
    pub sketch: String,
    origin: Vector,
    normal: Vector,
    /// The origin and direction of the axis a revolve turns about.
    axis: Option<(Vector, Vector)>,
    /// Whether a revolve goes all the way round, so that it starts at no plane of its own.
    full_turn: bool,
    /// Whether the step states points or directions besides its sketch. They stay as they are
    /// when the sketch is moved, so such a step has to be drawn where the body is.
    fixed: bool,
    /// Whether the step starts on its sketch's plane, so that a face can show the plane.
    on_plane: bool,
    curves: Vec<Curve>,
    faces: Vec<Face>,
    /// Whether the sketch, at its own coordinates, lies on faces the step made. Only a step whose
    /// sketch or body another component owns is asked. See [`Evidence::shows`].
    pub unmoved: bool,
    /// The faces the step made, where that is known. Those it found show no place by themselves.
    new: Vec<Face>,
}

/// Where the sketch of another component lay when a step took its profile from it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Drawn {
    /// Where the components' current positions put it.
    Moved,
    /// At its own coordinates, read as the part's.
    Unmoved,
    /// The faces show neither for certain.
    Unknown,
}

/// The one sketch the profile of an extrude or revolve names.
pub(super) fn profile_sketch(feature: &Feature) -> Option<String> {
    let definition = serde_json::to_value(&feature.definition).ok()?;
    let picks = definition
        .pointer("/operation/value/profile/picks/value")?
        .as_array()?;
    let mut sketches = BTreeSet::new();
    for pick in picks {
        let value = pick.pointer("/target/value")?;
        sketches.insert(value.get("sketch").unwrap_or(value).as_str()?);
    }
    let sketch = sketches.pop_first()?;
    sketches.is_empty().then(|| sketch.to_owned())
}

/// Whether the sketch that `steps` of one part take from another component stays at its own
/// coordinates, though the components' current positions would move it by `by`. The first of the
/// steps decides, as the others build on what it made, and no step may show the opposite.
/// `evidence` gives what is known of a step's sketch in the part's coordinates.
pub(super) fn stays<'a>(
    steps: &BTreeSet<String>,
    histories: &[ScopeHistory],
    by: &Placement3x4,
    evidence: impl Fn(&str) -> Option<&'a Evidence>,
) -> bool {
    if super::poses::close(by, &IDENTITY) {
        return false;
    }
    let mut timelines = BTreeSet::new();
    let mut drawn = BTreeMap::new();
    for step in steps {
        let Some((timeline, rank)) = histories.iter().enumerate().find_map(|(at, history)| {
            let rank = history.members.iter().position(|id| id == step)?;
            Some((at, rank))
        }) else {
            return false;
        };
        timelines.insert(timeline);
        drawn.insert(
            rank,
            evidence(step).map_or(Drawn::Unknown, |found| found.drawn(by)),
        );
    }
    timelines.len() == 1
        && drawn.values().next() == Some(&Drawn::Unmoved)
        && !drawn.values().any(|drawn| *drawn == Drawn::Moved)
}

impl Evidence {
    /// What `feature`, an extrude or a revolve, and `body`, as `records` hold it right after the step, say of
    /// where the sketch lies. `None` for another step, or a profile that names no curve. `before`
    /// are the faces the model held right before the step, when they are asked for and known.
    pub fn of(
        feature: &Feature,
        design: &Design,
        body: &str,
        records: &Topology,
        before: Option<&BTreeSet<String>>,
    ) -> Option<Self> {
        let definition = serde_json::to_value(&feature.definition).ok()?;
        let row = definition.get("operation")?;
        let operation = row.get("value")?;
        let axis = match row.get("kind")?.as_str()? {
            "extrude" => None,
            "revolve" => {
                let axis = operation.pointer("/axis/resolved")?;
                Some((field(axis, "origin")?, unit(field(axis, "direction")?)?))
            }
            _ => return None,
        };
        let picks = operation.pointer("/profile/picks/value")?.as_array()?;
        let mut sketches = BTreeSet::new();
        let mut entities = BTreeSet::new();
        for pick in picks {
            let target = pick.get("target")?;
            let value = target.get("value")?;
            match target.get("kind")?.as_str()? {
                "sketch_region" => {
                    sketches.insert(value.get("sketch")?.as_str()?);
                    named(value.get("region")?, &mut entities);
                }
                "sketch" => {
                    let sketch = value.as_str()?;
                    sketches.insert(sketch);
                    entities.extend(
                        design
                            .sketch_entities
                            .iter()
                            .filter(|row| row.sketch.as_str() == sketch)
                            .map(|row| row.id.as_str().to_owned()),
                    );
                }
                _ => return None,
            }
        }
        if sketches.len() != 1 || entities.is_empty() || entities.len() > MAX_CURVES {
            return None;
        }
        let sketch = design
            .sketches
            .iter()
            .find(|row| sketches.contains(row.id.as_str()))?;
        let plane = serde_json::to_value(&sketch.plane).ok()?;
        if plane
            .get("resolved_in")
            .and_then(Value::as_object)
            .is_some_and(|configurations| !configurations.is_empty())
        {
            return None;
        }
        let frame = plane.get("resolved")?;
        let origin = field(frame, "origin")?;
        let x = unit(field(frame, "x_axis")?)?;
        let y = unit(field(frame, "y_axis")?)?;
        let curves = design
            .sketch_entities
            .iter()
            .filter(|row| entities.contains(row.id.as_str()))
            .filter_map(|row| curve(&serde_json::to_value(&row.definition).ok()?, origin, x, y))
            .collect();
        let found = face_surfaces(body, records, MAX_FACES)?;
        let mut faces = Vec::new();
        let mut made = Vec::new();
        for (id, kind, surface) in &found {
            let Some(face) = read(kind, surface) else {
                continue;
            };
            if before.is_some_and(|before| !before.contains(*id)) {
                made.push(face.clone());
            }
            faces.push(face);
        }
        let mut evidence = Self {
            sketch: sketch.id.as_str().to_owned(),
            origin,
            normal: unit(cross(x, y))?,
            axis,
            full_turn: turns_fully(operation, design),
            fixed: states_a_vector(operation),
            on_plane: starts_on_plane(operation),
            curves,
            faces,
            unmoved: false,
            new: made,
        };
        evidence.unmoved = evidence.shows(&IDENTITY);
        Some(evidence)
    }

    /// Whether the sketch, moved by `by`, lies on the body, with its sides along faces the step
    /// made. Faces that were there before say nothing about the sides, but a pocket starts on one.
    fn shows(&self, by: &Placement3x4) -> bool {
        self.on_plane
            && match self.axis {
                Some(axis) => self.axes(axis, by).into_iter().any(|(origin, direction)| {
                    self.about(origin, direction, by, &self.new)
                        && self.begins(origin, by, &self.new)
                }),
                None => self.sided(by, &self.new) && self.based(by, &self.faces),
            }
    }

    /// Where the axis of a revolve can lie when its sketch is moved by `by`: it can be stated in
    /// the coordinates of the sketch or of the step.
    fn axes(&self, axis: (Vector, Vector), by: &Placement3x4) -> Vec<(Vector, Vector)> {
        let carried = unit(turned(axis.1, by)).map(|along| (moved(axis.0, by), along));
        std::iter::once(axis).chain(carried).collect()
    }

    /// The one of `places` that the faces the step made show its sketch at. `None` when they show
    /// none, or several.
    pub fn shown(&self, places: &[Placement3x4]) -> Option<Placement3x4> {
        let mut found: Option<Placement3x4> = None;
        for by in places.iter().filter(|by| self.shows(by)) {
            match &found {
                Some(held) if !super::poses::close(held, by) => return None,
                Some(_) => {}
                None => found = Some(*by),
            }
        }
        found
    }

    /// Drops the faces that [`Self::shown`] doesn't read.
    pub fn keep_for_shown(&mut self) {
        self.faces
            .retain(|face| self.axis.is_none() && matches!(face, Face::Plane { .. }));
    }

    /// Whether the sketch lay where `by` puts it or at its own coordinates when the step was
    /// made. A step need not leave a face on its sketch's plane, so a place that has the sides
    /// and only lacks that face is not ruled out: the sketch can have moved along its normal.
    pub fn drawn(&self, by: &Placement3x4) -> Drawn {
        if !self.on_plane {
            return Drawn::Unknown;
        }
        let (sides, start) = match self.axis {
            Some(axis) => {
                let axes: Vec<(Vector, Vector)> = self
                    .axes(axis, by)
                    .into_iter()
                    .filter(|(origin, axis)| self.about(*origin, *axis, by, &self.faces))
                    .collect();
                (
                    !axes.is_empty(),
                    axes.iter()
                        .any(|(origin, _)| self.begins(*origin, by, &self.faces)),
                )
            }
            None => (self.sided(by, &self.faces), self.based(by, &self.faces)),
        };
        match (sides, start) {
            (true, true) => Drawn::Moved,
            (true, false) => Drawn::Unknown,
            (false, _) if self.unmoved => Drawn::Unmoved,
            (false, _) => Drawn::Unknown,
        }
    }

    /// Whether the sketch, moved by `by`, lies on the body: a face on its plane, and faces square
    /// to it along two of the lines it took that aren't parallel, or, where it took no line,
    /// along every circle and arc. A slot, whose lines are all parallel, needs a face along each
    /// line and each arc. A revolve needs a cylinder and a flat face about its axis where its
    /// lines are.
    pub fn fits(&self, by: &Placement3x4) -> bool {
        if self.fixed && !super::poses::close(by, &IDENTITY) {
            return false;
        }
        if let Some((origin, direction)) = self.axis {
            return self.about(origin, direction, &IDENTITY, &self.faces)
                && self.begins(origin, &IDENTITY, &self.faces);
        }
        self.based(by, &self.faces) && self.sided(by, &self.faces)
    }

    /// Whether one of `faces` lies on the plane of the sketch, moved by `by`.
    fn based(&self, by: &Placement3x4, faces: &[Face]) -> bool {
        let origin = moved(self.origin, by);
        let Some(normal) = unit(turned(self.normal, by)) else {
            return false;
        };
        faces.iter().any(|face| {
            matches!(face, Face::Plane { origin: at, normal: up }
                if parallel(*up, normal) && dot(minus(*at, origin), normal).abs() <= NEAR)
        })
    }

    /// Whether enough of `faces` stand along the curves of the sketch, moved by `by`, to say
    /// where in its plane it lies.
    fn sided(&self, by: &Placement3x4, faces: &[Face]) -> bool {
        let Some(normal) = unit(turned(self.normal, by)) else {
            return false;
        };
        let mut directions: Vec<Vector> = Vec::new();
        let (mut lines, mut rounds, mut round_sides) = (0_usize, 0_usize, 0_usize);
        for curve in &self.curves {
            match curve {
                Curve::Line(start, end) => {
                    lines += 1;
                    let (start, end) = (moved(*start, by), moved(*end, by));
                    let along = unit(minus(end, start));
                    if let Some(along) = along.filter(|_| beside(faces, start, end, normal)) {
                        directions.push(along);
                    }
                }
                Curve::Round(center, radius) => {
                    rounds += 1;
                    round_sides += usize::from(around(faces, moved(*center, by), *radius, normal));
                }
            }
        }
        let all_round = rounds > 0 && round_sides == rounds;
        if lines == 0 {
            return all_round;
        }
        let slot = all_round && lines >= 2 && directions.len() == lines;
        slot || directions
            .iter()
            .any(|a| directions.iter().any(|b| !parallel(*a, *b)))
    }

    /// Whether `faces` lie about the axis as the lines of the profile, moved by `by`, do.
    fn about(&self, origin: Vector, axis: Vector, by: &Placement3x4, faces: &[Face]) -> bool {
        let Some(normal) = unit(turned(self.normal, by)) else {
            return false;
        };
        let distance = |point: Vector| length(cross(minus(point, origin), axis));
        let (mut round, mut flat) = (false, false);
        for curve in &self.curves {
            let Curve::Line(start, end) = curve else {
                continue;
            };
            let (start, end) = (moved(*start, by), moved(*end, by));
            let Some(along) = unit(minus(end, start)) else {
                continue;
            };
            round |= parallel(along, axis)
                && distance(start) > NEAR
                && around(faces, origin, distance(start), axis);
            flat |= square(along, axis)
                && faces.iter().any(|face| {
                    matches!(face, Face::Plane { origin: at, normal }
                        if parallel(*normal, axis) && dot(minus(start, *at), axis).abs() <= NEAR)
                });
        }
        round
            && flat
            && square(axis, normal)
            && dot(minus(origin, moved(self.origin, by)), normal).abs() <= NEAR
    }

    /// Whether a revolve about an axis through `origin` can start on the plane of the sketch,
    /// moved by `by`: a part turn starts at a flat face there.
    fn begins(&self, origin: Vector, by: &Placement3x4, faces: &[Face]) -> bool {
        let Some(normal) = unit(turned(self.normal, by)) else {
            return false;
        };
        self.full_turn
            || faces.iter().any(|face| {
                matches!(face, Face::Plane { origin: at, normal: up }
                    if parallel(*up, normal) && dot(minus(origin, *at), *up).abs() <= NEAR)
            })
    }
}

/// Whether a plane face square to the sketch holds the line from `start` to `end`.
fn beside(faces: &[Face], start: Vector, end: Vector, sketch: Vector) -> bool {
    faces.iter().any(|face| {
        matches!(face, Face::Plane { origin, normal }
            if square(sketch, *normal)
                && dot(minus(start, *origin), *normal).abs() <= NEAR
                && dot(minus(end, *origin), *normal).abs() <= NEAR)
    })
}

/// Whether a cylinder square to the sketch stands about `center`.
fn around(faces: &[Face], center: Vector, size: f64, sketch: Vector) -> bool {
    faces.iter().any(|face| {
        matches!(face, Face::Cylinder { origin, axis, radius }
            if parallel(*axis, sketch)
                && (radius - size).abs() <= NEAR
                && length(cross(minus(center, *origin), *axis)) <= NEAR)
    })
}

/// Whether an extrude or revolve starts on the plane of its sketch.
fn starts_on_plane(operation: &Value) -> bool {
    let kind = |path: &str| operation.pointer(path).and_then(Value::as_str);
    matches!(kind("/origin/kind"), None | Some("profile_plane"))
        && kind("/span/start/kind") == Some("at_origin")
}

/// Whether two unit vectors are square to each other.
fn square(a: Vector, b: Vector) -> bool {
    dot(a, b).abs() <= super::primitive_frame::PARALLEL
}

/// Whether a revolve turns by a full circle from its sketch.
fn turns_fully(operation: &Value, design: &Design) -> bool {
    let end = operation.pointer("/span/end");
    let amount = end
        .filter(|end| end.get("kind").and_then(Value::as_str) == Some("amount"))
        .and_then(|end| end.pointer("/value/value"))
        .and_then(Value::as_str);
    operation
        .pointer("/span/start/kind")
        .and_then(Value::as_str)
        == Some("at_origin")
        && amount
            .and_then(|id| design.parameters.iter().find(|row| row.id.as_str() == id))
            .and_then(|row| serde_json::to_value(&row.value).ok())
            .and_then(|value| value.get("value")?.as_f64())
            .is_some_and(|angle| (angle.abs() - std::f64::consts::TAU).abs() <= NEAR)
}

/// Whether anything in `value` is a point or a direction.
fn states_a_vector(value: &Value) -> bool {
    match value {
        Value::Object(fields) => {
            ["x", "y", "z"]
                .iter()
                .all(|axis| fields.contains_key(*axis))
                || fields.values().any(states_a_vector)
        }
        Value::Array(values) => values.iter().any(states_a_vector),
        _ => false,
    }
}

pub(super) fn moved(point: Vector, by: &Placement3x4) -> Vector {
    let [x, y, z] = point;
    by.map(|[a, b, c, t]| a * x + b * y + c * z + t)
}

pub(super) fn turned(direction: Vector, by: &Placement3x4) -> Vector {
    let [x, y, z] = direction;
    by.map(|[a, b, c, _]| a * x + b * y + c * z)
}

/// Every sketch curve a region names.
fn named(value: &Value, out: &mut BTreeSet<String>) {
    match value {
        Value::Object(fields) => {
            out.extend(
                fields
                    .get("entity")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
            );
            fields.values().for_each(|value| named(value, out));
        }
        Value::Array(values) => values.iter().for_each(|value| named(value, out)),
        _ => {}
    }
}

/// The drawn or solved form of a sketch curve, when it is a line, a circle or an arc.
fn curve(definition: &Value, origin: Vector, x: Vector, y: Vector) -> Option<Curve> {
    let stated = definition.get("value")?;
    let geometry = match definition.get("kind")?.as_str()? {
        "free" => stated,
        _ => stated.get("solved")?,
    };
    let value = geometry.get("value")?;
    let at = |key: &str| {
        let point = value.get(key)?;
        let (u, v) = (point.get("u")?.as_f64()?, point.get("v")?.as_f64()?);
        let [ox, oy, oz] = origin;
        let ([xx, xy, xz], [yx, yy, yz]) = (x, y);
        Some([
            ox + u * xx + v * yx,
            oy + u * xy + v * yy,
            oz + u * xz + v * yz,
        ])
    };
    match geometry.get("kind")?.as_str()? {
        "line" => Some(Curve::Line(at("start")?, at("end")?)),
        "circle" | "arc" => Some(Curve::Round(at("center")?, value.get("radius")?.as_f64()?)),
        _ => None,
    }
}

/// A plane or cylinder face, from the `kind` and `surface` that [`face_surfaces`] gives.
fn read(kind: &str, surface: &Value) -> Option<Face> {
    let origin = vector(surface.get("origin")?)?;
    match kind {
        "plane" => Some(Face::Plane {
            origin,
            normal: unit(field(surface, "normal")?)?,
        }),
        "cylinder" => Some(Face::Cylinder {
            origin,
            axis: unit(field(surface, "axis")?)?,
            radius: surface.get("radius")?.as_f64()?,
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const UP: Vector = [0.0, 0.0, 1.0];

    fn plane(origin: Vector, normal: Vector) -> Face {
        Face::Plane { origin, normal }
    }

    /// A 4 by 2 block standing on the plane at height 1, with its sketch drawn there.
    fn block() -> Evidence {
        let corners = [
            [0.0, 0.0, 1.0],
            [4.0, 0.0, 1.0],
            [4.0, 2.0, 1.0],
            [0.0, 2.0, 1.0],
        ];
        let [a, b, c, d] = corners;
        Evidence {
            sketch: "sketch".to_owned(),
            origin: [0.0, 0.0, 1.0],
            normal: UP,
            axis: None,
            full_turn: false,
            fixed: false,
            on_plane: true,
            unmoved: false,
            new: Vec::new(),
            curves: vec![
                Curve::Line(a, b),
                Curve::Line(b, c),
                Curve::Line(c, d),
                Curve::Line(d, a),
            ],
            faces: vec![
                plane([0.0, 0.0, 1.0], [0.0, 0.0, -1.0]),
                plane([0.0, 0.0, 6.0], UP),
                plane([0.0, 0.0, 0.0], [0.0, -1.0, 0.0]),
                plane([4.0, 0.0, 0.0], [1.0, 0.0, 0.0]),
                plane([0.0, 2.0, 0.0], [0.0, 1.0, 0.0]),
                plane([0.0, 0.0, 0.0], [-1.0, 0.0, 0.0]),
            ],
        }
    }

    fn shift(x: f64, y: f64, z: f64) -> Placement3x4 {
        [[1.0, 0.0, 0.0, x], [0.0, 1.0, 0.0, y], [0.0, 0.0, 1.0, z]]
    }

    #[test]
    fn a_profile_fits_the_faces_it_made_and_no_other_place() {
        let block = block();
        assert!(block.fits(&IDENTITY));
        for by in [
            shift(0.5, 0.0, 0.0),
            shift(0.0, 0.5, 0.0),
            shift(0.0, 0.0, 0.5),
        ] {
            assert!(!block.fits(&by));
        }
        // A quarter turn that leaves every side where no face is. A turn that happens to lay two
        // sides into face planes still passes: the faces are taken as whole planes.
        assert!(!block.fits(&[
            [0.0, -1.0, 0.0, -0.5],
            [1.0, 0.0, 0.0, 0.5],
            [0.0, 0.0, 1.0, 0.0],
        ]));
    }

    #[test]
    fn a_profile_drawn_before_its_component_moved_fits_where_it_was() {
        let mut block = block();
        let away = shift(-3.0, 5.0, 2.0);
        block.origin = moved(block.origin, &away);
        for curve in &mut block.curves {
            if let Curve::Line(start, end) = curve {
                *start = moved(*start, &away);
                *end = moved(*end, &away);
            }
        }
        assert!(!block.fits(&IDENTITY));
        assert!(block.fits(&shift(3.0, -5.0, -2.0)));
        // A direction the step states itself would stay behind.
        block.fixed = true;
        assert!(!block.fits(&shift(3.0, -5.0, -2.0)));
    }

    /// A disc of radius 3 from x = 1 to x = 5, turned about the x axis from the plane z = 0.
    fn disc() -> Evidence {
        const ALONG: Vector = [1.0, 0.0, 0.0];
        let corners = [
            [1.0, 0.0, 0.0],
            [1.0, 3.0, 0.0],
            [5.0, 3.0, 0.0],
            [5.0, 0.0, 0.0],
        ];
        let [a, b, c, d] = corners;
        Evidence {
            sketch: "sketch".to_owned(),
            origin: [0.0; 3],
            normal: UP,
            axis: Some(([0.0; 3], ALONG)),
            full_turn: true,
            fixed: true,
            on_plane: true,
            unmoved: false,
            new: Vec::new(),
            curves: vec![
                Curve::Line(a, b),
                Curve::Line(b, c),
                Curve::Line(c, d),
                Curve::Line(d, a),
            ],
            faces: vec![
                plane([1.0, 0.0, 0.0], [-1.0, 0.0, 0.0]),
                plane([5.0, 0.0, 0.0], ALONG),
                Face::Cylinder {
                    origin: [9.0, 0.0, 0.0],
                    axis: ALONG,
                    radius: 3.0,
                },
            ],
        }
    }

    #[test]
    fn a_revolve_fits_the_faces_about_its_axis() {
        assert!(disc().fits(&IDENTITY));
        let mut off_axis = disc();
        off_axis.axis = Some(([0.0, 1.0, 0.0], [1.0, 0.0, 0.0]));
        assert!(!off_axis.fits(&IDENTITY));
        let mut slid = disc();
        slid.faces.drain(..2);
        slid.faces.push(plane([2.0, 0.0, 0.0], [1.0, 0.0, 0.0]));
        assert!(!slid.fits(&IDENTITY));
        // Only a flat face on the sketch's plane shows where a part turn started.
        let mut part_turn = disc();
        part_turn.full_turn = false;
        assert!(!part_turn.fits(&IDENTITY));
        part_turn.faces.push(plane([0.0; 3], [0.0, 1.0, 0.0]));
        assert!(!part_turn.fits(&IDENTITY));
        part_turn.faces.push(plane([0.0; 3], UP));
        assert!(part_turn.fits(&IDENTITY));
    }

    #[test]
    fn sides_in_one_direction_do_not_place_a_profile() {
        let mut block = block();
        block.faces.truncate(3);
        assert!(!block.fits(&IDENTITY));
    }

    #[test]
    fn a_round_profile_fits_about_its_axis() {
        let pin = Evidence {
            sketch: "sketch".to_owned(),
            origin: [0.0; 3],
            normal: UP,
            axis: None,
            full_turn: false,
            fixed: false,
            on_plane: true,
            unmoved: false,
            new: Vec::new(),
            curves: vec![Curve::Round([3.0, 4.0, 0.0], 1.5)],
            faces: vec![
                plane([0.0; 3], [0.0, 0.0, -1.0]),
                Face::Cylinder {
                    origin: [3.0, 4.0, 9.0],
                    axis: UP,
                    radius: 1.5,
                },
            ],
        };
        assert!(pin.fits(&IDENTITY));
        assert!(!pin.fits(&shift(0.1, 0.0, 0.0)));
        assert!(!pin.fits(&shift(0.0, 0.0, 0.1)));
    }

    /// A 4 long slot of radius 1 standing on the plane at height 0.
    fn slot() -> Evidence {
        let round = |x: f64| Face::Cylinder {
            origin: [x, 1.0, 9.0],
            axis: UP,
            radius: 1.0,
        };
        Evidence {
            sketch: "sketch".to_owned(),
            origin: [0.0; 3],
            normal: UP,
            axis: None,
            full_turn: false,
            fixed: false,
            on_plane: true,
            unmoved: false,
            new: Vec::new(),
            curves: vec![
                Curve::Line([0.0; 3], [4.0, 0.0, 0.0]),
                Curve::Round([4.0, 1.0, 0.0], 1.0),
                Curve::Line([4.0, 2.0, 0.0], [0.0, 2.0, 0.0]),
                Curve::Round([0.0, 1.0, 0.0], 1.0),
            ],
            faces: vec![
                plane([0.0; 3], [0.0, 0.0, -1.0]),
                plane([0.0; 3], [0.0, -1.0, 0.0]),
                plane([0.0, 2.0, 0.0], [0.0, 1.0, 0.0]),
                round(0.0),
                round(4.0),
            ],
        }
    }

    #[test]
    fn a_slot_fits_the_faces_along_its_lines_and_arcs() {
        let mut slot = slot();
        assert!(slot.fits(&IDENTITY));
        for by in [
            shift(0.5, 0.0, 0.0),
            shift(4.0, 0.0, 0.0),
            shift(0.0, 0.5, 0.0),
            shift(0.0, 0.0, 0.5),
        ] {
            assert!(!slot.fits(&by));
        }
        // Without a face along one of its arcs, nothing places it along its lines for certain.
        slot.faces.pop();
        assert!(!slot.fits(&IDENTITY));
    }

    /// `evidence` for a step that made the faces of its body `made` takes, by their place.
    fn making(mut evidence: Evidence, made: impl Fn(usize) -> bool) -> Evidence {
        let made: Vec<Face> = evidence
            .faces
            .iter()
            .enumerate()
            .filter(|(at, _)| made(*at))
            .map(|(_, face)| face.clone())
            .collect();
        evidence.new = made;
        evidence.unmoved = evidence.shows(&IDENTITY);
        evidence
    }

    fn all_made(evidence: Evidence) -> Evidence {
        making(evidence, |_| true)
    }

    /// `evidence` with the faces of its body moved by `by`.
    fn body_moved(mut evidence: Evidence, by: &Placement3x4) -> Evidence {
        for face in &mut evidence.faces {
            let (Face::Plane { origin, .. } | Face::Cylinder { origin, .. }) = face;
            *origin = moved(*origin, by);
        }
        evidence
    }

    #[test]
    fn a_shared_sketch_lies_where_the_faces_its_step_made_show() {
        let away = shift(6.3, 0.0, 0.0);
        for of in [block, slot] {
            assert_eq!(all_made(of()).drawn(&away), Drawn::Unmoved);
            // Drawn at the current positions: the faces lie where the movement puts the curves.
            let current = all_made(body_moved(of(), &away));
            assert_eq!(current.drawn(&away), Drawn::Moved);
            assert_eq!(current.drawn(&shift(1.0, 0.0, 0.0)), Drawn::Unknown);
        }
        // The top of the block is 5 above the sketch: both places fit, so the current one counts.
        assert_eq!(all_made(block()).drawn(&shift(0.0, 0.0, 5.0)), Drawn::Moved);
    }

    #[test]
    fn faces_show_a_place_only_when_the_step_made_them_and_no_other_place_fits() {
        let away = shift(6.3, 0.0, 0.0);
        for of in [block, slot] {
            let mut moved = all_made(body_moved(of(), &away));
            assert_eq!(moved.shown(&[IDENTITY, away]), Some(away));
            moved.keep_for_shown();
            assert_eq!(moved.shown(&[IDENTITY, away]), Some(away));
            assert_eq!(all_made(of()).shown(&[IDENTITY, away]), Some(IDENTITY));
            assert_eq!(all_made(of()).shown(&[away]), None);
            let found = making(body_moved(of(), &away), |_| false);
            assert_eq!(found.shown(&[IDENTITY, away]), None);
        }
        // The bottom and the top of the block both fit.
        let up = shift(0.0, 0.0, 5.0);
        assert_eq!(all_made(block()).shown(&[IDENTITY, up]), None);
        assert_eq!(all_made(disc()).shown(&[IDENTITY, away]), Some(IDENTITY));
    }

    #[test]
    fn a_missing_start_face_does_not_rule_out_the_current_place() {
        // A plate from z = -2 to z = 3 with a pocket cut 5 down from a sketch at z = 5, whose
        // component stands there: the floor of the pocket is at z = 0, and no face at z = 5.
        let mut pocket = block();
        let down = shift(0.0, 0.0, -1.0);
        pocket.origin = moved(pocket.origin, &down);
        for curve in &mut pocket.curves {
            if let Curve::Line(start, end) = curve {
                *start = moved(*start, &down);
                *end = moved(*end, &down);
            }
        }
        pocket.faces = vec![
            plane([0.0, 0.0, 0.0], UP),
            plane([0.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
            plane([4.0, 0.0, 0.0], [-1.0, 0.0, 0.0]),
            plane([0.0, 2.0, 0.0], [0.0, -1.0, 0.0]),
            plane([0.0, 0.0, 0.0], [1.0, 0.0, 0.0]),
            plane([0.0, 0.0, -2.0], [0.0, 0.0, -1.0]),
            plane([0.0, 0.0, 3.0], UP),
        ];
        let pocket = making(pocket, |at| at < 5);
        assert!(pocket.unmoved);
        assert_eq!(pocket.drawn(&shift(0.0, 0.0, 5.0)), Drawn::Unknown);
        // Moved off the sides as well, the current place is ruled out.
        assert_eq!(pocket.drawn(&shift(6.3, 0.0, 5.0)), Drawn::Unmoved);
    }

    #[test]
    fn a_shared_sketch_is_not_placed_by_faces_its_step_did_not_make() {
        let away = shift(6.3, 0.0, 0.0);
        assert_eq!(making(block(), |_| false).drawn(&away), Drawn::Unknown);
        // Only one direction of the sides is new.
        assert_eq!(
            making(block(), |at| matches!(at, 0 | 2 | 4)).drawn(&away),
            Drawn::Unknown
        );
        // A pocket starts on a face that was there before.
        assert_eq!(making(block(), |at| at > 0).drawn(&away), Drawn::Unmoved);
        // A step that starts away from its sketch leaves no face on its plane.
        let mut offset = block();
        offset.on_plane = false;
        assert_eq!(all_made(offset).drawn(&away), Drawn::Unknown);
    }

    #[test]
    fn a_shared_revolve_lies_about_its_axis_where_it_was_drawn() {
        let away = shift(6.3, 0.0, 0.0);
        assert_eq!(all_made(disc()).drawn(&away), Drawn::Unmoved);
        assert_eq!(disc().drawn(&away), Drawn::Unknown);
        // Turned about its own axis, the profile gives the same disc.
        let quarter = [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 0.0, -1.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
        ];
        assert_eq!(all_made(disc()).drawn(&quarter), Drawn::Moved);
        // A part turn that lacks only its start face there is not ruled out.
        let mut part_turn = disc();
        part_turn.full_turn = false;
        part_turn.faces.push(plane([0.0; 3], UP));
        let part_turn = all_made(part_turn);
        assert!(part_turn.unmoved);
        assert_eq!(part_turn.drawn(&quarter), Drawn::Unknown);
        assert_eq!(part_turn.drawn(&away), Drawn::Unmoved);
    }

    #[test]
    fn the_first_step_of_a_shared_sketch_decides_where_it_stays() {
        let away = shift(6.3, 0.0, 0.0);
        let history = |definition: &str, members: &[&str]| ScopeHistory {
            definition: definition.to_owned(),
            members: members.iter().map(|id| (*id).to_owned()).collect(),
            rolled_back: BTreeSet::new(),
        };
        let one = [history("root", &["first", "second"])];
        let (unmoved, unknown) = (all_made(block()), block());
        let current = all_made(body_moved(block(), &away));
        assert_eq!(current.drawn(&away), Drawn::Moved);
        fn decide<'a>(
            histories: &[ScopeHistory],
            by: &Placement3x4,
            first: Option<&'a Evidence>,
            second: Option<&'a Evidence>,
        ) -> bool {
            let steps: BTreeSet<String> = ["first", "second"].map(str::to_owned).into();
            stays(&steps, histories, by, |step| {
                if step == "first" {
                    first
                } else {
                    second
                }
            })
        }
        assert!(decide(&one, &away, Some(&unmoved), Some(&unmoved)));
        assert!(decide(&one, &away, Some(&unmoved), Some(&unknown)));
        assert!(decide(&one, &away, Some(&unmoved), None));
        assert!(!decide(&one, &away, Some(&unmoved), Some(&current)));
        assert!(!decide(&one, &away, Some(&unknown), Some(&unmoved)));
        assert!(!decide(&one, &away, None, Some(&unmoved)));
        assert!(!decide(&one, &IDENTITY, Some(&unmoved), Some(&unmoved)));
        // Steps of two timelines have no order.
        let two = [history("a", &["first"]), history("b", &["second"])];
        assert!(!decide(&two, &away, Some(&unmoved), Some(&unmoved)));
    }
}
