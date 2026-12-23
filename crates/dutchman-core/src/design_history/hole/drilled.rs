//! Whether the new faces of a body are the walls of a hole.

use serde_json::{Map, Value};

use super::super::json::{kind, payload, vector};
use super::super::sketch::Sketches;
use super::super::states::HoleChange;
use super::unit;

/// How far, in millimeters, a stored wall may lie from the hole's own axis or size.
const DISTANCE: f64 = 1e-4;
/// How far, in radians, a stored wall may turn from the hole's own axis or angle.
const ANGLE: f64 = 1e-6;

/// The walls a hole leaves: coaxial cylinders of its radii and cones of its angles.
struct Walls {
    /// A point on each axis, and its unit direction.
    axes: Vec<([f64; 3], [f64; 3])>,
    bore: f64,
    head: Option<f64>,
    half_angles: Vec<f64>,
}

/// Refuses unless every new face of the changed body belongs to the hole of `rows`, which
/// differ only in their positions, every position has its bore there, and no body that the states leave out has a wall
/// like it.
pub(super) fn prove(
    rows: &[Map<String, Value>],
    change: &HoleChange,
    sketches: &Sketches<'_>,
) -> Result<(), String> {
    let walls = Walls::of(rows, sketches)?;
    let bored = |axis: &([f64; 3], [f64; 3])| {
        change
            .new_faces
            .iter()
            .any(|face| cylinder(face, axis, &[walls.bore]))
    };
    if !walls.axes.iter().all(bored)
        || !change
            .new_faces
            .iter()
            .all(|face| walls.has(face) || walls.floor(face))
    {
        return Err("the new faces of the one stored body that changed are not cylinders and cones of the hole's size on its axis".into());
    }
    if change.omitted_faces.iter().any(|face| walls.has(face)) {
        return Err(
            "a body that its stored states leave out has a wall of the hole's size on its axis too"
                .into(),
        );
    }
    Ok(())
}

impl Walls {
    fn of(rows: &[Map<String, Value>], sketches: &Sketches<'_>) -> Result<Self, String> {
        const UNKNOWN: &str =
            "the hole's size is not known, so its walls can't be compared with the stored states";
        let row = rows.first().ok_or(UNKNOWN)?;
        if row.contains_key("taper_angle") {
            return Err(
                "the walls of a tapered hole can't be compared with the stored states yet".into(),
            );
        }
        let shape = row.get("shape").ok_or(UNKNOWN)?;
        let bore = shape
            .get("diameter")
            .and_then(Value::as_f64)
            .filter(|diameter| diameter.is_finite() && *diameter > 0.0)
            .ok_or(UNKNOWN)?
            / 2.0;
        let form = shape
            .pointer("/construction/value/kind")
            .unwrap_or(&Value::Null);
        let number = |key: &str| form.get(key).and_then(Value::as_f64);
        let head = (kind(form) == Some("counterbore"))
            .then(|| number("diameter"))
            .flatten()
            .map(|diameter| diameter / 2.0);
        let entry = matches!(kind(form), Some("countersink" | "chamfer"))
            .then(|| number("angle"))
            .flatten();
        let tip = row
            .get("bottom")
            .and_then(|bottom| bottom.get("included_angle"))
            .and_then(Value::as_f64);
        let axes = rows
            .iter()
            .map(|row| axes(row, sketches))
            .collect::<Option<Vec<_>>>()
            .ok_or(
                "the hole's axis is not known, so its walls can't be compared with the stored states",
            )?
            .concat();
        Ok(Self {
            axes,
            bore,
            head,
            half_angles: entry.into_iter().chain(tip).map(|a| a / 2.0).collect(),
        })
    }

    /// Whether `face` is one of the hole's cylinders or cones.
    fn has(&self, face: &Value) -> bool {
        let radii: Vec<f64> = self.head.into_iter().chain([self.bore]).collect();
        self.axes
            .iter()
            .any(|axis| cylinder(face, axis, &radii) || self.cone(face, axis))
    }

    fn cone(&self, face: &Value, axis: &([f64; 3], [f64; 3])) -> bool {
        let number = |key: &str| face.get(key).and_then(Value::as_f64);
        kind(face) == Some("cone")
            && coaxial(face, axis)
            && number("ratio").is_none_or(|ratio| (ratio - 1.0).abs() <= ANGLE)
            && number("half_angle").is_some_and(|found| {
                self.half_angles
                    .iter()
                    .any(|angle| (found.abs() - angle).abs() <= ANGLE)
            })
    }

    /// The flat bottom of the hole or of its counterbore, square to the axis.
    fn floor(&self, face: &Value) -> bool {
        let Some(normal) = face.get("normal").and_then(vector).and_then(unit) else {
            return false;
        };
        kind(face) == Some("plane")
            && self
                .axes
                .iter()
                .any(|(_, axis)| length(cross(normal, *axis)) <= ANGLE)
    }
}

fn cylinder(face: &Value, axis: &([f64; 3], [f64; 3]), radii: &[f64]) -> bool {
    kind(face) == Some("cylinder")
        && coaxial(face, axis)
        && face
            .get("radius")
            .and_then(Value::as_f64)
            .is_some_and(|found| {
                radii
                    .iter()
                    .any(|radius| (found - radius).abs() <= DISTANCE)
            })
}

fn coaxial(face: &Value, (point, direction): &([f64; 3], [f64; 3])) -> bool {
    let axis = face.get("axis").and_then(vector).and_then(unit);
    let origin = face.get("origin").and_then(vector);
    let (Some(axis), Some([x, y, z])) = (axis, origin) else {
        return false;
    };
    let [px, py, pz] = *point;
    length(cross(axis, *direction)) <= ANGLE
        && length(cross([x - px, y - py, z - pz], *direction)) <= DISTANCE
}

fn cross([ax, ay, az]: [f64; 3], [bx, by, bz]: [f64; 3]) -> [f64; 3] {
    [ay * bz - az * by, az * bx - ax * bz, ax * by - ay * bx]
}

fn length([x, y, z]: [f64; 3]) -> f64 {
    (x * x + y * y + z * z).sqrt()
}

/// The axis of each position. `None` when one of them is not a known point and direction.
fn axes(row: &Map<String, Value>, sketches: &Sketches<'_>) -> Option<Vec<([f64; 3], [f64; 3])>> {
    if let Some(placements) = row.get("placements").and_then(Value::as_array) {
        return placements
            .iter()
            .map(|placement| {
                let (point, direction) = match kind(placement)? {
                    "directed" => ("position", "direction"),
                    "axis" => ("origin", "axis"),
                    _ => return None,
                };
                Some((
                    vector(placement.get(point)?)?,
                    unit(vector(placement.get(direction)?)?)?,
                ))
            })
            .collect();
    }
    // A whole sketch also gives positions by a filter; only picked points are certain.
    let profile = row
        .get("profile")
        .filter(|profile| kind(profile) == Some("sketch_entities"))
        .map(payload)?;
    let direction = match row.get("direction") {
        Some(direction) => vector(direction)?,
        None => sketches.normal(profile.get("sketch")?.as_str()?)?,
    };
    let direction = unit(direction)?;
    profile
        .get("entities")?
        .as_array()?
        .iter()
        .map(|entity| Some((sketches.point_in_model(entity.as_str()?)?, direction)))
        .collect()
}
