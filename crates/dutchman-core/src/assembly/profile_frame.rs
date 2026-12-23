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
    cross, dot, field, length, minus, parallel, surfaces, surfaces_of, unit, vector, Vector, NEAR,
};
use crate::design_history::ScopeHistory;
use crate::placement::{Placement3x4, IDENTITY};

/// The most faces a body can have for its step to be placed by them.
const MAX_FACES: usize = 20_000;

/// The most curves a profile can have for its step to be placed by them.
const MAX_CURVES: usize = 2_000;

/// A face of the body that can lie along an extruded curve or on a sketch's plane.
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
    /// Those of `faces` that the step made. Empty when no stored state says.
    made: Vec<Face>,
}

/// Where the sketch of another component lay when a step took its profile from it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Drawn {
    /// Where the components' current positions put it.
    Moved,
    /// At its own coordinates, read as the part's.
    Unmoved,
    /// The faces show neither.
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
    /// where the sketch lies. `None` for another step, or a profile that names no curve.
    pub fn of(feature: &Feature, design: &Design, body: &str, records: &Topology) -> Option<Self> {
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
        Some(Self {
            sketch: sketch.id.as_str().to_owned(),
            origin,
            normal: unit(cross(x, y))?,
            axis,
            full_turn: turns_fully(operation, design),
            fixed: states_a_vector(operation),
            on_plane: starts_on_plane(operation),
            curves,
            faces: read(&surfaces(body, records, MAX_FACES)?),
            made: Vec::new(),
        })
    }

    /// Keeps which faces of `body`, as `records` hold it right after the step, the model did not
    /// hold `before` it.
    pub fn note_made(&mut self, body: &str, records: &Topology, before: &BTreeSet<String>) {
        self.made = surfaces_of(body, records, MAX_FACES, &|face| !before.contains(face))
            .map(|found| read(&found))
            .unwrap_or_default();
    }

    /// Whether the sketch lay where `by` puts it or at its own coordinates when the step was
    /// made. Any faces of the body are enough for the first, as it is what the current positions
    /// say. For the second the step must have made the sides, and also the face on the sketch's
    /// plane, unless `by` takes the profile off the sides.
    fn drawn(&self, by: &Placement3x4) -> Drawn {
        if !self.on_plane {
            return Drawn::Unknown;
        }
        let (moved_fits, unmoved_fits) = if let Some((origin, direction)) = self.axis {
            // The axis can be stated in the coordinates of the sketch or of the step.
            let along = unit(turned(direction, by));
            (
                self.turned_about(origin, direction, by, &self.faces)
                    || along.is_some_and(|along| {
                        self.turned_about(moved(origin, by), along, by, &self.faces)
                    }),
                self.turned_about(origin, direction, &IDENTITY, &self.made),
            )
        } else {
            let sided = self.sided(by, &self.faces);
            (
                sided && self.based(by, &self.faces),
                self.sided(&IDENTITY, &self.made)
                    && (self.based(&IDENTITY, &self.made)
                        || (!sided && self.based(&IDENTITY, &self.faces))),
            )
        };
        match (moved_fits, unmoved_fits) {
            (true, _) => Drawn::Moved,
            (false, true) => Drawn::Unmoved,
            (false, false) => Drawn::Unknown,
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
            return self.turned_about(origin, direction, &IDENTITY, &self.faces);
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
    fn turned_about(
        &self,
        origin: Vector,
        axis: Vector,
        by: &Placement3x4,
        faces: &[Face],
    ) -> bool {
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
        // A part turn starts at a flat face on the sketch's plane.
        let started = faces.iter().any(|face| {
            matches!(face, Face::Plane { origin: at, normal: up }
                if parallel(*up, normal) && dot(minus(origin, *at), *up).abs() <= NEAR)
        });
        round
            && flat
            && square(axis, normal)
            && dot(minus(origin, moved(self.origin, by)), normal).abs() <= NEAR
            && (self.full_turn || started)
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

fn moved(point: Vector, by: &Placement3x4) -> Vector {
    let [x, y, z] = point;
    by.map(|[a, b, c, t]| a * x + b * y + c * z + t)
}

fn turned(direction: Vector, by: &Placement3x4) -> Vector {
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

/// The plane and cylinder faces among `found`, as [`surfaces`] gives them.
fn read(found: &[(String, Value)]) -> Vec<Face> {
    found
        .iter()
        .filter_map(|(kind, surface)| {
            let origin = vector(surface.get("origin")?)?;
            match kind.as_str() {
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
        })
        .collect()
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
            made: Vec::new(),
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
        // A quarter turn puts the long sides where no face is.
        assert!(!block.fits(&[
            [0.0, -1.0, 0.0, 0.0],
            [1.0, 0.0, 0.0, 0.0],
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
            made: Vec::new(),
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
            made: Vec::new(),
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
            made: Vec::new(),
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

    /// `of` as a step that made every face of its body.
    fn all_made(of: fn() -> Evidence) -> Evidence {
        Evidence {
            made: of().faces,
            ..of()
        }
    }

    #[test]
    fn a_shared_sketch_lies_where_the_faces_its_step_made_show() {
        let away = shift(6.3, 0.0, 0.0);
        for of in [block, slot] {
            let mut shared = all_made(of);
            assert_eq!(shared.drawn(&away), Drawn::Unmoved);
            // Drawn at the current positions: the faces lie where the movement puts the curves.
            for faces in [&mut shared.faces, &mut shared.made] {
                for face in faces {
                    let (Face::Plane { origin, .. } | Face::Cylinder { origin, .. }) = face;
                    *origin = moved(*origin, &away);
                }
            }
            assert_eq!(shared.drawn(&away), Drawn::Moved);
            assert_eq!(shared.drawn(&shift(1.0, 0.0, 0.0)), Drawn::Unknown);
        }
        // The top of the block is 5 above the sketch: both places fit, so the current one counts.
        assert_eq!(all_made(block).drawn(&shift(0.0, 0.0, 5.0)), Drawn::Moved);
    }

    #[test]
    fn a_shared_sketch_is_not_placed_by_faces_its_step_did_not_make() {
        let away = shift(6.3, 0.0, 0.0);
        assert_eq!(block().drawn(&away), Drawn::Unknown);
        // A pocket starts on a face that was there before.
        let mut pocket = all_made(block);
        pocket.made.remove(0);
        assert_eq!(pocket.drawn(&away), Drawn::Unmoved);
        // Along the sides, such a face says nothing about the height of the sketch.
        assert_eq!(pocket.drawn(&shift(0.0, 0.0, 0.7)), Drawn::Unknown);
        // A step that starts away from its sketch leaves no face on its plane.
        let mut offset = all_made(block);
        offset.on_plane = false;
        assert_eq!(offset.drawn(&away), Drawn::Unknown);
    }

    #[test]
    fn a_shared_revolve_lies_about_its_axis_where_it_was_drawn() {
        let away = shift(6.3, 0.0, 0.0);
        assert_eq!(all_made(disc).drawn(&away), Drawn::Unmoved);
        assert_eq!(disc().drawn(&away), Drawn::Unknown);
        // Turned about its own axis, the profile gives the same disc.
        let quarter = [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 0.0, -1.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
        ];
        assert_eq!(all_made(disc).drawn(&quarter), Drawn::Moved);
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
        let (unmoved, unknown) = (all_made(block), block());
        let mut current = block();
        current.origin = moved(current.origin, &shift(-6.3, 0.0, 0.0));
        for curve in &mut current.curves {
            if let Curve::Line(start, end) = curve {
                *start = moved(*start, &shift(-6.3, 0.0, 0.0));
                *end = moved(*end, &shift(-6.3, 0.0, 0.0));
            }
        }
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
