//! The solved planes that steps take from construction planes of other components.
//!
//! A step can mirror across a construction plane of another component, or start or end at one.
//! It then states the solved plane beside the pick, in the coordinates of the component that
//! holds the plane, and nothing else brings it into the part. So where that component sits
//! differently from the part, the plane moves as the sketches and planes the part takes over do.
//!
//! Which coordinates a step's plane is in is not assumed: it moves only while it is the plane its
//! component states. A plane that is already where the movement takes that one stays. So does one
//! the faces of the step's result show in place, as the components can have moved since.
//!
//! A sketch or a construction plane made from another component's plane states its own place, in
//! its own component's coordinates, and has nothing to move.

use std::collections::{BTreeMap, BTreeSet};

use cadmpeg_ir::document::{Design, Topology};
use serde_json::{json, Value};

use super::poses::close;
use super::primitive_frame::{cross, dot, field, length, minus, parallel, unit, vector, Vector};
use super::profile_frame::{moved, turned};
use crate::placement::{Placement3x4, IDENTITY};

/// The most nested values read of one step.
const MAX_DEPTH: usize = 64;

/// The most faces read of one step's result.
const MAX_FACES: usize = 20_000;

/// How far apart, in millimeters, two planes taken as one may be, and the largest sine of the
/// angle between their normals.
const NEAR: f64 = 1e-6;

/// Why a step stops whose plane is neither where its component states it nor in the part.
pub(super) const ELSEWHERE: &str =
    "the step states it at another place than the component it belongs to does";

/// A plane, or the direction square to it when a step takes no more of it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Plane {
    origin: Option<Vector>,
    normal: Vector,
}

impl Plane {
    pub fn new(origin: Vector, normal: Vector) -> Option<Self> {
        Some(Self {
            origin: Some(origin),
            normal: unit(normal)?,
        })
    }

    fn by(&self, by: &Placement3x4) -> Option<Self> {
        Some(Self {
            origin: self.origin.map(|origin| moved(origin, by)),
            normal: unit(turned(self.normal, by))?,
        })
    }

    /// Whether both lie at one place, whichever way they face.
    fn on(&self, other: &Self) -> bool {
        length(cross(self.normal, other.normal)) <= NEAR
            && self
                .origin
                .zip(other.origin)
                .is_none_or(|(a, b)| dot(minus(a, b), self.normal).abs() <= NEAR)
    }

    fn same(&self, other: &Self) -> bool {
        self.on(other) && dot(self.normal, other.normal) > 0.0
    }
}

/// What a step does with a plane, as far as the faces of its result can show it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Role {
    /// It starts or ends there, and can leave a face on it.
    Limit,
    /// It mirrors across it.
    Mirror,
    Other,
}

/// One solved plane of a step that picks one construction plane.
#[derive(Clone, Debug)]
pub(super) struct Use {
    /// Where the step's definition states the construction.
    at: String,
    /// The construction plane.
    pub datum: String,
    plane: Plane,
    role: Role,
}

/// The planes of other features that the step `definition` states solved. A sketch and a datum
/// have none: what they state is their own place.
pub(super) fn uses(definition: &Value) -> Vec<Use> {
    let mut found = Vec::new();
    let kind = definition
        .pointer("/operation/kind")
        .and_then(Value::as_str);
    if !matches!(kind, None | Some("sketch" | "spatial_sketch" | "datum")) {
        if let Some(operation) = definition.pointer("/operation/value") {
            walk(operation, "/operation/value".to_owned(), 0, &mut found);
        }
    }
    found
}

fn walk(value: &Value, at: String, depth: usize, found: &mut Vec<Use>) {
    if depth > MAX_DEPTH {
        return;
    }
    match value {
        Value::Array(values) => {
            for (index, value) in values.iter().enumerate() {
                walk(value, format!("{at}/{index}"), depth + 1, found);
            }
        }
        Value::Object(fields) => {
            if let Some((datum, plane)) = solved(value) {
                let role = if at.contains("/span/") || at.ends_with("/origin/value") {
                    Role::Limit
                } else if at.ends_with("/layout/value/plane") {
                    Role::Mirror
                } else {
                    Role::Other
                };
                found.push(Use {
                    at,
                    datum,
                    plane,
                    role,
                });
                return;
            }
            for (key, value) in fields {
                if !matches!(
                    key.as_str(),
                    "at" | "native"
                        | "resolved"
                        | "resolved_in"
                        | "witness"
                        | "native_options"
                        | "source_settings"
                ) {
                    let key = key.replace('~', "~0").replace('/', "~1");
                    walk(value, format!("{at}/{key}"), depth + 1, found);
                }
            }
        }
        _ => {}
    }
}

/// The construction plane and the solved plane of a construction that lies on the one and states
/// the other.
fn solved(construction: &Value) -> Option<(String, Plane)> {
    let [input] = construction.get("inputs")?.as_array()?.as_slice() else {
        return None;
    };
    let [pick] = input
        .pointer("/reference/value/picks/value")?
        .as_array()?
        .as_slice()
    else {
        return None;
    };
    let target = pick.get("target")?;
    if target.get("kind")?.as_str()? != "datum" {
        return None;
    }
    let datum = target.pointer("/value/feature")?.as_str()?.to_owned();
    let resolved = construction.get("resolved")?;
    let plane = if let Some(normal) = field(resolved, "normal") {
        Plane::new(field(resolved, "origin")?, normal)?
    } else {
        // The direction square to a plane, such as the pull of a draft.
        if input.pointer("/role/relation/kind")?.as_str()? != "perpendicular" {
            return None;
        }
        Plane {
            origin: None,
            normal: unit(vector(resolved)?)?,
        }
    };
    Some((datum, plane))
}

/// The movement of the plane `used`, which its component `stated`, by where the components are
/// (`by`). `None` where it stays as it is, or why the step has to stop. `faces` are those of the
/// step's result, when stored.
pub(super) fn place(
    used: &Use,
    stated: Option<Plane>,
    by: Result<Placement3x4, String>,
    faces: Option<&Faces>,
) -> Result<Option<Placement3x4>, String> {
    let shown = |plane: &Plane| faces.is_some_and(|faces| faces.show(used.role, plane));
    let by = match by {
        Ok(by) if close(&by, &IDENTITY) => return Ok(None),
        Ok(by) => by,
        Err(_) if shown(&used.plane) => return Ok(None),
        Err(why) => return Err(why),
    };
    let there = used.plane.by(&by).ok_or("its normal has no length")?;
    if there.same(&used.plane) {
        return Ok(None);
    }
    if shown(&used.plane) && !shown(&there) {
        return Ok(None);
    }
    let stated = stated.ok_or(ELSEWHERE)?;
    if used.plane.on(&stated) {
        return Ok(Some(by));
    }
    if stated.by(&by).is_some_and(|at| used.plane.on(&at)) {
        return Ok(None);
    }
    Err(ELSEWHERE.to_owned())
}

/// Moves the planes of the steps in `design` by `moves`, each step's planes with their movement.
pub(super) fn settle(
    design: &mut Design,
    moves: &BTreeMap<String, Vec<(Use, Placement3x4)>>,
) -> Result<(), String> {
    if moves.is_empty() {
        return Ok(());
    }
    for feature in &mut design.features {
        let Some(moves) = moves.get(feature.id.as_str()) else {
            continue;
        };
        let mut definition =
            serde_json::to_value(&feature.definition).map_err(|err| err.to_string())?;
        for (used, by) in moves {
            carry(&mut definition, used, by).ok_or("a step's plane is malformed")?;
        }
        feature.definition = serde_json::from_value(definition).map_err(|err| err.to_string())?;
    }
    Ok(())
}

fn carry(definition: &mut Value, used: &Use, by: &Placement3x4) -> Option<()> {
    let construction = definition.pointer_mut(&used.at)?;
    let resolved = construction.get_mut("resolved")?;
    let xyz = |[x, y, z]: Vector| json!({"x": x, "y": y, "z": z});
    if used.plane.origin.is_none() {
        *resolved = xyz(unit(turned(vector(resolved)?, by))?);
        return Some(());
    }
    let origin = moved(field(resolved, "origin")?, by);
    let normal = unit(turned(field(resolved, "normal")?, by))?;
    let x_axis = match resolved.get("x_axis") {
        Some(axis) => Some(unit(turned(vector(axis)?, by))?),
        None => None,
    };
    let fields = resolved.as_object_mut()?;
    fields.insert("origin".to_owned(), xyz(origin));
    fields.insert("normal".to_owned(), xyz(normal));
    if let Some(axis) = x_axis {
        fields.insert("x_axis".to_owned(), xyz(axis));
    }
    Some(())
}

#[derive(Clone, Copy, Debug)]
enum Face {
    Plane(Plane),
    Cylinder {
        origin: Vector,
        axis: Vector,
        radius: f64,
    },
}

/// The plane and cylinder faces of a part right after a step, in the part's coordinates.
pub(super) struct Faces {
    /// Those the step made.
    made: Vec<Face>,
    all: Vec<Face>,
}

impl Faces {
    /// The faces of `bodies` in `records`. `before` are the faces the model held before the step.
    pub fn of(
        bodies: &BTreeSet<&str>,
        records: &Topology,
        before: &BTreeSet<String>,
    ) -> Option<Self> {
        for body in &records.bodies {
            // A body placed away from its own records shows another place.
            if let Some(transform) = body
                .transform
                .as_ref()
                .filter(|_| bodies.contains(body.id.as_str()))
            {
                if serde_json::to_value(transform).ok()? != serde_json::to_value(IDENTITY).ok()? {
                    return None;
                }
            }
        }
        let regions: BTreeSet<&str> = records
            .regions
            .iter()
            .filter(|region| bodies.contains(region.body.as_str()))
            .map(|region| region.id.as_str())
            .collect();
        let shells: BTreeSet<&str> = records
            .shells
            .iter()
            .filter(|shell| regions.contains(shell.region.as_str()))
            .map(|shell| shell.id.as_str())
            .collect();
        let surfaces: BTreeMap<&str, &cadmpeg_ir::geometry::Surface> = records
            .surfaces
            .iter()
            .map(|surface| (surface.id.as_str(), surface))
            .collect();
        let mut faces = Self {
            made: Vec::new(),
            all: Vec::new(),
        };
        for face in &records.faces {
            if !shells.contains(face.shell.as_str()) {
                continue;
            }
            if faces.all.len() >= MAX_FACES {
                return None;
            }
            let Some(read) = surfaces
                .get(face.surface.as_str())
                .and_then(|surface| read(&serde_json::to_value(&surface.geometry).ok()?))
            else {
                continue;
            };
            faces.all.push(read);
            if !before.contains(face.id.as_str()) {
                faces.made.push(read);
            }
        }
        (!faces.made.is_empty()).then_some(faces)
    }

    fn show(&self, role: Role, plane: &Plane) -> bool {
        match (role, plane.origin) {
            (Role::Limit, _) => self
                .made
                .iter()
                .any(|face| matches!(face, Face::Plane(face) if face.on(plane))),
            (Role::Mirror, Some(origin)) => {
                // A face square to the plane is its own mirror image, wherever the plane is.
                let mut apart = false;
                self.made.iter().all(|face| {
                    let image = mirrored(face, origin, plane.normal);
                    let own = alike(face, &image);
                    apart |= !own;
                    own || self.all.iter().any(|other| alike(other, &image))
                }) && apart
            }
            _ => false,
        }
    }
}

fn read(geometry: &Value) -> Option<Face> {
    if geometry.get("kind")?.as_str()? != "solved" {
        return None;
    }
    let surface = geometry.get("value")?;
    let origin = field(surface, "origin")?;
    match surface.get("kind")?.as_str()? {
        "plane" => Some(Face::Plane(Plane::new(origin, field(surface, "normal")?)?)),
        "cylinder" => Some(Face::Cylinder {
            origin,
            axis: unit(field(surface, "axis")?)?,
            radius: surface.get("radius")?.as_f64()?,
        }),
        _ => None,
    }
}

/// The mirror image of `face` across the plane through `at` square to the unit `normal`.
fn mirrored(face: &Face, at: Vector, normal: Vector) -> Face {
    let across = |v: Vector, height: f64| {
        let [x, y, z] = v;
        let [a, b, c] = normal;
        [
            x - 2.0 * height * a,
            y - 2.0 * height * b,
            z - 2.0 * height * c,
        ]
    };
    let point = |p: Vector| across(p, dot(minus(p, at), normal));
    let direction = |d: Vector| across(d, dot(d, normal));
    match *face {
        Face::Plane(plane) => Face::Plane(Plane {
            origin: plane.origin.map(point),
            normal: direction(plane.normal),
        }),
        Face::Cylinder {
            origin,
            axis,
            radius,
        } => Face::Cylinder {
            origin: point(origin),
            axis: direction(axis),
            radius,
        },
    }
}

fn alike(a: &Face, b: &Face) -> bool {
    match (a, b) {
        (Face::Plane(a), Face::Plane(b)) => a.on(b),
        (
            Face::Cylinder {
                origin: at,
                axis,
                radius,
            },
            Face::Cylinder {
                origin,
                axis: other,
                radius: size,
            },
        ) => {
            parallel(*axis, *other)
                && (radius - size).abs() <= NEAR
                && length(cross(minus(*at, *origin), *axis)) <= NEAR
        }
        _ => false,
    }
}

#[cfg(test)]
#[allow(clippy::indexing_slicing)]
mod tests {
    use super::*;
    use crate::design_history::tests::xyz;

    const SHIFTED: Placement3x4 = [
        [1.0, 0.0, 0.0, 30.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
    ];
    /// Moved 8 mm along x and turned a quarter turn about z.
    const TURNED: Placement3x4 = [
        [0.0, -1.0, 0.0, 8.0],
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
    ];

    /// The plane x = 5 of the construction plane `plane`, as a step takes it.
    fn on_plane() -> Value {
        json!({"inputs": [{
            "role": {"subject": "whole", "relation": {"kind": "coincident"}},
            "reference": {"kind": "picks", "value": {"at": {"kind": "input"},
                "picks": {"kind": "named", "value": [{"target":
                    {"kind": "datum", "value": {"feature": "plane"}}}]}}}}],
            "after": [], "resolved_in": {},
            "resolved": {"origin": xyz([5.0, 0.0, 0.0]), "normal": xyz([1.0, 0.0, 0.0]),
                "x_axis": xyz([0.0, 1.0, 0.0])}})
    }

    fn mirror() -> Value {
        json!({"operation": {"kind": "pattern", "value": {
            "layout": {"kind": "mirror", "value": {"plane": on_plane()}}}}})
    }

    fn at(x: f64) -> Plane {
        Plane::new([x, 0.0, 0.0], [1.0, 0.0, 0.0]).unwrap()
    }

    fn sole(definition: &Value) -> Use {
        let mut found = uses(definition);
        assert_eq!(found.len(), 1);
        found.remove(0)
    }

    #[test]
    fn every_use_of_a_solved_construction_plane_is_found() {
        let limit = json!({"kind": "to_plane", "value": on_plane()});
        let mut pull = on_plane();
        pull["inputs"][0]["role"]["relation"]["kind"] = json!("perpendicular");
        pull["resolved"] = xyz([-1.0, 0.0, 0.0]);
        for (kind, value, roles) in [
            (
                "extrude",
                json!({"origin": {"kind": "plane", "value": on_plane()},
                    "span": {"kind": "between", "start": limit, "end": limit}}),
                vec![Role::Limit; 3],
            ),
            (
                "revolve",
                json!({"span": {"end": limit}}),
                vec![Role::Limit],
            ),
            (
                "draft",
                json!({"pull": pull, "neutral": on_plane()}),
                vec![Role::Other; 2],
            ),
            // These state their own place.
            ("datum", json!({"element": {"value": on_plane()}}), vec![]),
            ("sketch", json!("own"), vec![]),
        ] {
            let found = uses(&json!({"operation": {"kind": kind, "value": value}}));
            let found: Vec<Role> = found.iter().map(|used| used.role).collect();
            assert_eq!(found, roles, "{kind}");
        }
        assert_eq!(sole(&mirror()).role, Role::Mirror);
        // Without a solved plane the step reads the construction plane itself.
        let mut open = mirror();
        open["operation"]["value"]["layout"]["value"]["plane"]
            .as_object_mut()
            .unwrap()
            .remove("resolved");
        assert!(uses(&open).is_empty());
    }

    #[test]
    fn a_mirror_plane_moves_once_from_its_component_into_the_part() {
        for (by, origin, normal) in [
            (SHIFTED, [35.0, 0.0, 0.0], [1.0, 0.0, 0.0]),
            (TURNED, [8.0, 5.0, 0.0], [0.0, 1.0, 0.0]),
        ] {
            let mut definition = mirror();
            let used = sole(&definition);
            let found = place(&used, Some(at(5.0)), Ok(by), None);
            assert_eq!(found, Ok(Some(by)));
            carry(&mut definition, &used, &by).unwrap();
            let plane = &definition["operation"]["value"]["layout"]["value"]["plane"]["resolved"];
            assert_eq!(field(plane, "origin"), Some(origin));
            assert_eq!(field(plane, "normal"), Some(normal));
            // Stated in the part already, it does not move again.
            let used = sole(&definition);
            assert_eq!(place(&used, Some(at(5.0)), Ok(by), None), Ok(None));
        }
    }

    #[test]
    fn a_plane_without_a_certain_place_stops_the_step() {
        let used = sole(&mirror());
        for stated in [None, Some(at(7.0))] {
            assert_eq!(
                place(&used, stated, Ok(SHIFTED), None),
                Err(ELSEWHERE.to_owned())
            );
            assert_eq!(place(&used, stated, Ok(IDENTITY), None), Ok(None));
        }
        let moved = || Err("the components can have moved".to_owned());
        assert_eq!(place(&used, Some(at(5.0)), moved(), None), moved());
        // Moved along itself, the plane stays the same one.
        let mut along = IDENTITY;
        along[1][3] = 12.0;
        assert_eq!(place(&used, Some(at(5.0)), Ok(along), None), Ok(None));
    }

    #[test]
    fn a_plane_the_result_shows_in_place_stays() {
        let faces = |made: &[f64], old: &[f64]| {
            let read =
                |rows: &[f64]| -> Vec<Face> { rows.iter().map(|x| Face::Plane(at(*x))).collect() };
            let mut made = read(made);
            made.push(Face::Plane(Plane::new([0.0; 3], [0.0, 0.0, 1.0]).unwrap()));
            let all = made.iter().copied().chain(read(old)).collect();
            Faces { made, all }
        };
        let unknown = || Err("unknown".to_owned());
        // A boss from 0 to 2, mirrored across x = 5 to 8 to 10.
        let mirrored = faces(&[8.0, 10.0], &[0.0, 2.0]);
        let used = sole(&mirror());
        for by in [Ok(SHIFTED), unknown()] {
            assert_eq!(place(&used, Some(at(5.0)), by, Some(&mirrored)), Ok(None));
        }
        // Mirrored across the moved plane instead, and one that shows no mirror image.
        let away = faces(&[68.0, 70.0], &[0.0, 2.0]);
        assert_eq!(
            place(&used, Some(at(5.0)), Ok(SHIFTED), Some(&away)),
            Ok(Some(SHIFTED))
        );
        let nothing = faces(&[], &[0.0, 2.0]);
        assert!(place(&used, Some(at(5.0)), unknown(), Some(&nothing)).is_err());

        let ends = json!({"operation": {"kind": "extrude", "value": {"span": {
            "end": {"kind": "to_plane", "value": on_plane()}}}}});
        let used = sole(&ends);
        let ended = faces(&[5.0], &[]);
        assert_eq!(
            place(&used, Some(at(5.0)), unknown(), Some(&ended)),
            Ok(None)
        );
        // A face that was there before says nothing about where the step ends.
        let before = faces(&[35.0], &[5.0]);
        assert!(place(&used, Some(at(5.0)), unknown(), Some(&before)).is_err());
    }
}
