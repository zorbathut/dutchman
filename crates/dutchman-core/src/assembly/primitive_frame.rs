//! Whether a primitive's stated frame is in the coordinates of the body it built.
//!
//! A timeline can hold a primitive without saying which component owns it. The stored state after
//! the step holds the body it made, in that body's own coordinates. When every face of that body
//! lies where the stated frame puts it, the frame is in the same coordinates, wherever and however
//! often the body's component is placed. Nothing else about the step is taken as evidence.

use std::collections::{BTreeMap, BTreeSet};

use cadmpeg_ir::design::feature::Feature;
use cadmpeg_ir::document::Topology;
use serde_json::Value;

use crate::placement::IDENTITY;

/// How far, in millimeters, a point may lie from where the frame puts it.
pub(super) const NEAR: f64 = 1e-6;

/// The largest sine of the angle between two directions taken as parallel.
pub(super) const PARALLEL: f64 = 1e-9;

/// The most faces a whole primitive has: a box's six.
const MAX_FACES: usize = 6;

pub(super) type Vector = [f64; 3];

/// A primitive's stated frame.
struct Frame {
    origin: Vector,
    axes: [Vector; 3],
}

/// Whether the faces of `body`, the one body `feature` made, as `records` hold them right after
/// the step, all lie on the shape `feature` states in its own frame.
pub(super) fn matches_body(feature: &Feature, body: &str, records: &Topology) -> bool {
    let Ok(definition) = serde_json::to_value(&feature.definition) else {
        return false;
    };
    let Some(operation) = definition
        .get("operation")
        .filter(|row| row.get("kind").and_then(Value::as_str) == Some("primitive"))
        .and_then(|row| row.get("value"))
    else {
        return false;
    };
    let (Some(frame), Some(faces)) = (frame(operation), surfaces(body, records, MAX_FACES)) else {
        return false;
    };
    match operation.pointer("/shape/kind").and_then(Value::as_str) {
        Some(shape @ ("cylinder" | "cone")) => round(shape, &frame, &faces),
        Some(shape @ ("sphere" | "torus")) => centred(shape, &frame, &faces),
        Some("box") => cornered(&frame, &faces),
        _ => false,
    }
}

/// The frame a primitive states. One that states no placement stands at the origin.
fn frame(operation: &Value) -> Option<Frame> {
    let Some(placement) = operation.get("placement") else {
        let [x, y, z] = IDENTITY.map(|[a, b, c, _]| [a, b, c]);
        return Some(Frame {
            origin: [0.0; 3],
            axes: [x, y, z],
        });
    };
    if placement
        .get("resolved_in")
        .and_then(Value::as_object)
        .is_some_and(|configurations| !configurations.is_empty())
    {
        return None;
    }
    let resolved = placement.get("resolved")?;
    let axis = |key: &str| unit(vector(resolved.get(key)?)?);
    Some(Frame {
        origin: vector(resolved.get("origin")?)?,
        axes: [axis("x_axis")?, axis("y_axis")?, axis("z_axis")?],
    })
}

/// The faces of `body`.
pub(super) fn face_ids<'a>(body: &str, records: &'a Topology) -> BTreeSet<&'a str> {
    let regions: BTreeSet<&str> = records
        .regions
        .iter()
        .filter(|region| region.body.as_str() == body)
        .map(|region| region.id.as_str())
        .collect();
    let shells: BTreeSet<&str> = records
        .shells
        .iter()
        .filter(|shell| regions.contains(shell.region.as_str()))
        .map(|shell| shell.id.as_str())
        .collect();
    records
        .faces
        .iter()
        .filter(|face| shells.contains(face.shell.as_str()))
        .map(|face| face.id.as_str())
        .collect()
}

/// The solved surface of each face of `body`, as `(kind, value)`. `None` when the body is placed
/// away from its own records, has more than `most` faces, or has a face without one.
pub(super) fn surfaces(
    body: &str,
    records: &Topology,
    most: usize,
) -> Option<Vec<(String, Value)>> {
    let found = face_surfaces(body, records, most)?;
    Some(
        found
            .into_iter()
            .map(|(_, kind, surface)| (kind, surface))
            .collect(),
    )
}

/// [`surfaces`], each after the id of its face.
pub(super) fn face_surfaces<'a>(
    body: &str,
    records: &'a Topology,
    most: usize,
) -> Option<Vec<(&'a str, String, Value)>> {
    let row = records.bodies.iter().find(|row| row.id.as_str() == body)?;
    if let Some(transform) = &row.transform {
        if serde_json::to_value(transform).ok()? != serde_json::to_value(IDENTITY).ok()? {
            return None;
        }
    }
    let regions: BTreeSet<&str> = records
        .regions
        .iter()
        .filter(|region| region.body.as_str() == body)
        .map(|region| region.id.as_str())
        .collect();
    let shells: BTreeSet<&str> = records
        .shells
        .iter()
        .filter(|shell| regions.contains(shell.region.as_str()))
        .map(|shell| shell.id.as_str())
        .collect();
    let carriers: BTreeMap<&str, &cadmpeg_ir::geometry::Surface> = records
        .surfaces
        .iter()
        .map(|surface| (surface.id.as_str(), surface))
        .collect();
    let mut found = Vec::new();
    for face in records
        .faces
        .iter()
        .filter(|face| shells.contains(face.shell.as_str()))
    {
        if found.len() >= most {
            return None;
        }
        let surface = carriers.get(face.surface.as_str())?;
        let geometry = serde_json::to_value(&surface.geometry).ok()?;
        if geometry.get("kind").and_then(Value::as_str) != Some("solved") {
            return None;
        }
        let solved = geometry.get("value")?;
        found.push((
            face.id.as_str(),
            solved.get("kind")?.as_str()?.to_owned(),
            solved.clone(),
        ));
    }
    (!found.is_empty()).then_some(found)
}

/// A whole cylinder or cone: one side about the frame's z axis, a base on its xy plane, and any
/// other cap above it. A cone that ends in a point has only its base.
fn round(shape: &str, frame: &Frame, faces: &[(String, Value)]) -> bool {
    let [_, _, z] = frame.axes;
    let (mut sides, mut bases, mut caps) = (0, 0, 0);
    for (kind, surface) in faces {
        if kind == shape {
            let on_axis = field(surface, "origin")
                .zip(field(surface, "axis").and_then(unit))
                .is_some_and(|(origin, axis)| {
                    let from = minus(origin, frame.origin);
                    parallel(axis, z) && length(cross(from, z)) <= NEAR
                });
            if !on_axis {
                return false;
            }
            sides += 1;
        } else if kind == "plane" {
            match height(surface, frame.origin, z) {
                Some(height) if height.abs() <= NEAR => bases += 1,
                Some(height) if height > 0.0 => caps += 1,
                _ => return false,
            }
        } else {
            return false;
        }
    }
    // Without the second cap, nothing says to which side of the base the solid stands.
    sides == 1 && bases == 1 && caps == 1
}

/// A whole sphere or torus about the frame's origin.
fn centred(shape: &str, frame: &Frame, faces: &[(String, Value)]) -> bool {
    let [_, _, z] = frame.axes;
    let [(kind, surface)] = faces else {
        return false;
    };
    kind == shape
        && field(surface, "center")
            .is_some_and(|center| length(minus(center, frame.origin)) <= NEAR)
        && (shape == "sphere"
            || field(surface, "axis")
                .and_then(unit)
                .is_some_and(|axis| parallel(axis, z)))
}

/// A box in the frame's positive octant: for each axis, one side through the origin and one
/// further along it.
fn cornered(frame: &Frame, faces: &[(String, Value)]) -> bool {
    let mut left = faces.iter().collect::<Vec<_>>();
    for axis in frame.axes {
        let (mut near, mut far) = (0, 0);
        let mut wrong = false;
        left.retain(|(kind, surface)| {
            let Some(height) = (kind == "plane")
                .then(|| height(surface, frame.origin, axis))
                .flatten()
            else {
                return true;
            };
            if height.abs() <= NEAR {
                near += 1;
            } else if height > 0.0 {
                far += 1;
            } else {
                wrong = true;
            }
            false
        });
        if wrong || (near, far) != (1, 1) {
            return false;
        }
    }
    left.is_empty()
}

/// How far a plane square to `axis` lies from `origin` along it. `None` for any other plane.
fn height(plane: &Value, origin: Vector, axis: Vector) -> Option<f64> {
    let normal = unit(field(plane, "normal")?)?;
    parallel(normal, axis).then_some(())?;
    Some(dot(minus(field(plane, "origin")?, origin), axis))
}

pub(super) fn field(row: &Value, key: &str) -> Option<Vector> {
    vector(row.get(key)?)
}

pub(super) fn vector(value: &Value) -> Option<Vector> {
    let at = |key: &str| {
        value
            .get(key)
            .and_then(Value::as_f64)
            .filter(|n| n.is_finite())
    };
    Some([at("x")?, at("y")?, at("z")?])
}

pub(super) fn dot([a, b, c]: Vector, [x, y, z]: Vector) -> f64 {
    a * x + b * y + c * z
}

pub(super) fn cross([a, b, c]: Vector, [x, y, z]: Vector) -> Vector {
    [b * z - c * y, c * x - a * z, a * y - b * x]
}

pub(super) fn minus([a, b, c]: Vector, [x, y, z]: Vector) -> Vector {
    [a - x, b - y, c - z]
}

pub(super) fn length(v: Vector) -> f64 {
    dot(v, v).sqrt()
}

pub(super) fn unit(v: Vector) -> Option<Vector> {
    let size = length(v);
    (size.is_finite() && size > PARALLEL).then(|| v.map(|n| n / size))
}

/// Whether two unit directions lie along one line, either way.
pub(super) fn parallel(a: Vector, b: Vector) -> bool {
    length(cross(a, b)) <= PARALLEL
}

#[cfg(test)]
mod tests {
    #![allow(clippy::indexing_slicing)]

    use super::*;
    use serde_json::json;

    fn at(origin: Vector) -> Frame {
        Frame {
            origin,
            axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        }
    }

    fn xyz([x, y, z]: Vector) -> Value {
        json!({"x": x, "y": y, "z": z})
    }

    fn plane(origin: Vector, normal: Vector) -> (String, Value) {
        (
            "plane".to_owned(),
            json!({"origin": xyz(origin), "normal": xyz(normal)}),
        )
    }

    fn side(kind: &str, origin: Vector, axis: Vector) -> (String, Value) {
        (
            kind.to_owned(),
            json!({"origin": xyz(origin), "axis": xyz(axis)}),
        )
    }

    #[test]
    fn a_cylinder_matches_only_the_frame_it_stands_on() {
        let up = [0.0, 0.0, 1.0];
        let faces = [
            side("cylinder", [3.0, 4.0, 9.0], up),
            plane([3.0, 4.0, 1.0], [0.0, 0.0, -1.0]),
            plane([3.0, 4.0, 6.0], up),
        ];
        assert!(round("cylinder", &at([3.0, 4.0, 1.0]), &faces));
        // Beside the axis, off the base, and on the far cap, where the solid would stand below.
        for origin in [[0.0, 4.0, 1.0], [3.0, 4.0, 0.0], [3.0, 4.0, 6.0]] {
            assert!(!round("cylinder", &at(origin), &faces));
        }
        // Without a second cap nothing states the direction.
        assert!(!round("cylinder", &at([3.0, 4.0, 1.0]), &faces[..2]));
        assert!(!round("cone", &at([3.0, 4.0, 1.0]), &faces));
    }

    #[test]
    fn a_sphere_and_a_torus_match_their_center_and_axis() {
        let ball = [(
            "sphere".to_owned(),
            json!({"center": xyz([1.0, 2.0, 3.0]), "axis": xyz([1.0, 0.0, 0.0])}),
        )];
        assert!(centred("sphere", &at([1.0, 2.0, 3.0]), &ball));
        assert!(!centred("sphere", &at([0.0; 3]), &ball));
        let ring = |axis| {
            [(
                "torus".to_owned(),
                json!({"center": xyz([0.0; 3]), "axis": xyz(axis)}),
            )]
        };
        assert!(centred("torus", &at([0.0; 3]), &ring([0.0, 0.0, -1.0])));
        assert!(!centred("torus", &at([0.0; 3]), &ring([1.0, 0.0, 0.0])));
    }

    #[test]
    fn a_box_matches_only_its_own_corner() {
        let faces: Vec<_> = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]
            .into_iter()
            .flat_map(|axis: Vector| [plane([0.0; 3], axis), plane(axis.map(|n| n * 5.0), axis)])
            .collect();
        assert!(cornered(&at([0.0; 3]), &faces));
        assert!(!cornered(&at([5.0, 0.0, 0.0]), &faces));
        assert!(!cornered(&at([1.0, 0.0, 0.0]), &faces));
        assert!(!cornered(&at([0.0; 3]), &faces[..5]));
    }
}
