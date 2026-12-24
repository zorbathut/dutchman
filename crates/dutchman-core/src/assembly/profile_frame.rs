//! Where the sketch of an extrude or revolve lies in the coordinates of the body the step changed.
//!
//! A timeline can hold such a step without saying which component owns it, and the component its
//! body ended in can have moved since. The stored state after the step holds the body in its own
//! coordinates, with faces on the sketch's plane, or about the axis, and along the curves the
//! step took. A placement
//! of the sketch that puts it on those faces is the one the step was made at. Nothing else about
//! the step is taken as evidence.

use std::collections::BTreeSet;

use cadmpeg_ir::design::feature::Feature;
use cadmpeg_ir::document::{Design, Topology};
use serde_json::Value;

use super::primitive_frame::{
    cross, dot, field, length, minus, parallel, surfaces, unit, vector, Vector, NEAR,
};
use crate::placement::Placement3x4;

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
    curves: Vec<Curve>,
    faces: Vec<Face>,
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
            curves,
            faces: faces(body, records)?,
        })
    }

    /// Whether the sketch, moved by `by`, lies on the body: a face on its plane, and faces square
    /// to it along two of the lines it took that aren't parallel, or, where it took no line,
    /// along every circle and arc. A revolve needs a cylinder and a flat face about its axis
    /// where its lines are.
    pub fn fits(&self, by: &Placement3x4) -> bool {
        if self.fixed && !super::poses::close(by, &crate::placement::IDENTITY) {
            return false;
        }
        if let Some((origin, direction)) = self.axis {
            return self.turned_about(origin, direction);
        }
        let origin = moved(self.origin, by);
        let Some(normal) = unit(turned(self.normal, by)) else {
            return false;
        };
        let based = self.faces.iter().any(|face| {
            matches!(face, Face::Plane { origin: at, normal: up }
                if parallel(*up, normal) && dot(minus(*at, origin), normal).abs() <= NEAR)
        });
        if !based {
            return false;
        }
        let mut directions: Vec<Vector> = Vec::new();
        let (mut lines, mut rounds, mut round_sides) = (0_usize, 0_usize, 0_usize);
        for curve in &self.curves {
            match curve {
                Curve::Line(start, end) => {
                    lines += 1;
                    let (start, end) = (moved(*start, by), moved(*end, by));
                    let along = unit(minus(end, start));
                    if let Some(along) = along.filter(|_| self.beside(start, end, normal)) {
                        directions.push(along);
                    }
                }
                Curve::Round(center, radius) => {
                    rounds += 1;
                    round_sides += usize::from(self.around(moved(*center, by), *radius, normal));
                }
            }
        }
        if lines == 0 {
            return rounds > 0 && round_sides == rounds;
        }
        directions
            .iter()
            .any(|a| directions.iter().any(|b| !parallel(*a, *b)))
    }

    /// Whether the faces of the body lie about the axis as the lines of the profile do.
    fn turned_about(&self, origin: Vector, axis: Vector) -> bool {
        let distance = |point: Vector| length(cross(minus(point, origin), axis));
        let (mut round, mut flat) = (false, false);
        for curve in &self.curves {
            let Curve::Line(start, end) = curve else {
                continue;
            };
            let Some(along) = unit(minus(*end, *start)) else {
                continue;
            };
            round |= parallel(along, axis)
                && distance(*start) > NEAR
                && self.around(origin, distance(*start), axis);
            flat |= square(along, axis)
                && self.faces.iter().any(|face| {
                    matches!(face, Face::Plane { origin: at, normal }
                        if parallel(*normal, axis) && dot(minus(*start, *at), axis).abs() <= NEAR)
                });
        }
        // A part turn starts at a flat face on the sketch's plane.
        let started = self.faces.iter().any(|face| {
            matches!(face, Face::Plane { origin: at, normal }
                if parallel(*normal, self.normal)
                    && dot(minus(origin, *at), *normal).abs() <= NEAR)
        });
        round
            && flat
            && square(axis, self.normal)
            && dot(minus(origin, self.origin), self.normal).abs() <= NEAR
            && (self.full_turn || started)
    }

    /// Whether a plane face square to the sketch holds the line from `start` to `end`.
    fn beside(&self, start: Vector, end: Vector, sketch: Vector) -> bool {
        self.faces.iter().any(|face| {
            matches!(face, Face::Plane { origin, normal }
                if square(sketch, *normal)
                    && dot(minus(start, *origin), *normal).abs() <= NEAR
                    && dot(minus(end, *origin), *normal).abs() <= NEAR)
        })
    }

    /// Whether a cylinder square to the sketch stands about `center`.
    fn around(&self, center: Vector, size: f64, sketch: Vector) -> bool {
        self.faces.iter().any(|face| {
            matches!(face, Face::Cylinder { origin, axis, radius }
                if parallel(*axis, sketch)
                    && (radius - size).abs() <= NEAR
                    && length(cross(minus(center, *origin), *axis)) <= NEAR)
        })
    }
}

/// Whether two unit vectors are square to each other.
fn square(a: Vector, b: Vector) -> bool {
    dot(a, b).abs() <= super::primitive_frame::PARALLEL
}

/// Whether a revolve turns by a full circle from its sketch.
pub(super) fn turns_fully(operation: &Value, design: &Design) -> bool {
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

/// The plane and cylinder faces of `body`.
fn faces(body: &str, records: &Topology) -> Option<Vec<Face>> {
    let found = surfaces(body, records, MAX_FACES)?;
    Some(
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
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::placement::IDENTITY;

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
}
