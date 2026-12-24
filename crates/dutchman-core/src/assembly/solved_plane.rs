//! The solved planes that steps take from construction planes of other components.
//!
//! A step can mirror across a construction plane of another component, or start or end at one.
//! It then states the solved plane beside the pick, in the coordinates of the component that
//! holds the plane, and nothing else brings it into the part. So where that component sits
//! differently from the part, the plane moves as the sketches and planes the part takes over do.
//!
//! Which coordinates a step's plane is in is not assumed: it moves only while it is the plane its
//! component states. A plane that is already where the movement takes that one stays.
//!
//! The components can have moved since, and one can be placed more than once. Then the faces of
//! the step's result can show where the plane was. When they don't, the plane stays as stated and
//! the report says that its place isn't certain: nothing shows that it is wrong.
//!
//! A sketch or a construction plane made from another component's plane states its own place, in
//! its own component's coordinates, and has nothing to move.

use std::collections::{BTreeMap, BTreeSet};

use cadmpeg_ir::document::{Design, Topology};
use serde_json::{json, Value};

use super::foreign::Places;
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

/// Why it isn't certain in whose coordinates a plane is.
pub(super) const ELSEWHERE: &str =
    "the step states it at another place than the component it belongs to does";
pub(super) const UNREAD: &str = "the design doesn't state where the component it belongs to has it";

pub(super) const OFFSET: &str = "the distance the step keeps from it was not read";

/// Why a step stops whose plane no placement of the components puts where the step states it.
pub(super) const REPEATED: &str = "one of the components is placed more than once, and nothing shows which of its places the step was made at";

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

    /// The plane of the design's `sketch`, moved by `by`.
    pub fn of_sketch(sketch: &Value, by: &Placement3x4) -> Option<Self> {
        let frame = sketch.pointer("/plane/resolved")?;
        let normal = cross(field(frame, "x_axis")?, field(frame, "y_axis")?);
        Self::new(field(frame, "origin")?, normal)?.by(by)
    }

    fn by(&self, by: &Placement3x4) -> Option<Self> {
        Some(Self {
            origin: self.origin.map(|origin| moved(origin, by)),
            normal: unit(turned(self.normal, by))?,
        })
    }

    /// Whether both lie at one place, whichever way they face.
    fn on(&self, other: &Self) -> bool {
        self.along(other)
            && self
                .origin
                .zip(other.origin)
                .is_none_or(|(a, b)| dot(minus(a, b), self.normal).abs() <= NEAR)
    }

    fn along(&self, other: &Self) -> bool {
        length(cross(self.normal, other.normal)) <= NEAR
    }

    fn same(&self, other: &Self) -> bool {
        self.on(other) && dot(self.normal, other.normal) > 0.0
    }
}

/// What a step does with a plane, as far as the faces of its result can show it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Role {
    /// It starts or ends there, and can leave a cap on it. An end is told from a start cap by the
    /// sketch's plane when the step starts on its sketch (`from_sketch`). An extrude's side faces
    /// are square to the sketch (`straight`).
    Limit {
        from_sketch: bool,
        straight: bool,
    },
    /// It mirrors across it.
    Mirror,
    Other,
}

/// How far from the picked plane a step's plane lies, along the plane's normal.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Offset {
    By(f64),
    Unread,
}

/// One solved plane of a step that picks one construction plane.
#[derive(Clone, Debug)]
pub(super) struct Use {
    /// Where the step's definition states the construction.
    at: String,
    /// The construction plane.
    pub datum: String,
    plane: Plane,
    offset: Offset,
    role: Role,
}

impl Use {
    /// Whether the step's plane is what it takes from `base`, the picked plane at some place.
    fn takes(&self, base: &Plane) -> bool {
        let Some((at, from)) = self.plane.origin.zip(base.origin) else {
            // A direction can be stated turned round.
            return self.plane.along(base);
        };
        let apart = minus(at, from);
        self.plane.along(base)
            && dot(self.plane.normal, base.normal) > 0.0
            && match self.offset {
                Offset::By(distance) => (dot(apart, base.normal) - distance).abs() <= NEAR,
                // The step keeps the plane's origin and moves it along the normal.
                Offset::Unread => length(cross(apart, base.normal)) <= NEAR,
            }
    }
}

/// The planes of other features that the step `definition` of `design` states solved. A sketch and
/// a datum have none: what they state is their own place.
pub(super) fn uses(definition: &Value, design: &Design) -> Vec<Use> {
    let kind = definition
        .pointer("/operation/kind")
        .and_then(Value::as_str);
    let Some(operation) = definition
        .pointer("/operation/value")
        .filter(|_| !matches!(kind, None | Some("sketch" | "spatial_sketch" | "datum")))
    else {
        return Vec::new();
    };
    let mut found = Vec::new();
    walk(operation, "/operation/value".to_owned(), 0, &mut found);
    let text = |path: &str| operation.pointer(path).and_then(Value::as_str);
    let on_sketch = matches!(text("/origin/kind"), None | Some("profile_plane"))
        && text("/span/start/kind") == Some("at_origin");
    let straight = kind == Some("extrude");
    found
        .into_iter()
        .map(|(at, solved)| {
            let role = if at.contains("/span/") {
                Role::Limit {
                    from_sketch: on_sketch,
                    straight,
                }
            } else if at.ends_with("/origin/value") {
                Role::Limit {
                    from_sketch: false,
                    straight,
                }
            } else if at.ends_with("/layout/value/plane") {
                Role::Mirror
            } else {
                Role::Other
            };
            let offset = solved.offset.map_or(Offset::By(0.0), |value| {
                measure(value, design).map_or(Offset::Unread, Offset::By)
            });
            Use {
                at,
                datum: solved.datum,
                plane: solved.plane,
                offset,
                role,
            }
        })
        .collect()
}

/// The number a length states, as itself or by a parameter.
fn measure(value: &Value, design: &Design) -> Option<f64> {
    let stated = value.pointer("/value/value")?;
    match value.pointer("/value/kind")?.as_str()? {
        "literal" => stated.as_f64(),
        "parameter" => {
            let id = stated.as_str()?;
            let row = design.parameters.iter().find(|row| row.id.as_str() == id)?;
            serde_json::to_value(&row.value)
                .ok()?
                .get("value")?
                .as_f64()
        }
        _ => None,
    }
}

/// A construction that lies on one construction plane and states its own.
struct Solved<'a> {
    datum: String,
    plane: Plane,
    /// The stated distance between them, when there is one.
    offset: Option<&'a Value>,
}

fn walk<'a>(value: &'a Value, at: String, depth: usize, found: &mut Vec<(String, Solved<'a>)>) {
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
            if let Some(solved) = solved(value) {
                found.push((at, solved));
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

fn solved(construction: &Value) -> Option<Solved<'_>> {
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
    let relation = input.pointer("/role/relation/kind").and_then(Value::as_str);
    let resolved = construction.get("resolved")?;
    let plane = if let Some(normal) = field(resolved, "normal") {
        Plane::new(field(resolved, "origin")?, normal)?
    } else {
        // The direction square to a plane, such as the pull of a draft.
        if relation != Some("perpendicular") {
            return None;
        }
        Plane {
            origin: None,
            normal: unit(vector(resolved)?)?,
        }
    };
    let offset = (relation == Some("offset")).then(|| input.get("value").unwrap_or(&Value::Null));
    Some(Solved {
        datum,
        plane,
        offset,
    })
}

/// What becomes of a step's plane.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Verdict {
    /// It is right as it is.
    Stays,
    Moves(Placement3x4),
    /// It moves with a sketch of its component that the step uses too, though that place isn't
    /// certain, and why.
    Follows(Placement3x4, String),
    /// It stays, but its place isn't certain, and why.
    Unsure(String),
    /// Something shows that it isn't right as it is, and nothing where it belongs.
    Stops(String),
}

/// What becomes of the plane `used`, which its component `stated`, by the ways the two components
/// lie to each other. `drawn` is the plane of the sketch the step takes its profile from, in the
/// part, and `faces` are those of the step's result, when stored.
pub(super) fn place(
    used: &Use,
    stated: Option<Plane>,
    places: &Places,
    drawn: Option<Plane>,
    faces: Option<&Faces>,
) -> Verdict {
    let shown =
        |plane: &Plane| faces.is_some_and(|faces| faces.show(used.role, plane, drawn.as_ref()));
    // Where each way takes the plane, each place once. A way that takes it onto itself is one of
    // them.
    let mut ways: Vec<(Placement3x4, Plane)> = Vec::new();
    for by in &places.now {
        if let Some(there) = used.plane.by(by) {
            if !ways.iter().any(|(_, held)| held.same(&there)) {
                ways.push((*by, there));
            }
        }
    }
    let here = |plane: &Plane| plane.same(&used.plane);
    if places.settled && !ways.is_empty() && ways.iter().all(|(_, plane)| here(plane)) {
        return Verdict::Stays;
    }
    let from_component = stated.is_some_and(|stated| used.takes(&stated));
    if !from_component {
        let already = |by: &Placement3x4| {
            stated.is_some_and(|stated| stated.by(by).is_some_and(|at| used.takes(&at)))
        };
        if places.now.iter().any(already) || shown(&used.plane) {
            return Verdict::Stays;
        }
        return Verdict::Unsure(if stated.is_some() { ELSEWHERE } else { UNREAD }.to_owned());
    }
    // An offset that wasn't read can also be the way the plane has been moved already.
    let moved_already = used.offset == Offset::Unread
        && places
            .now
            .iter()
            .filter_map(|by| stated?.by(by))
            .any(|at| used.takes(&at));
    let mut there = ways
        .iter()
        .filter(|(_, plane)| !here(plane) && shown(plane));
    let (first, second) = (there.next(), there.next());
    if shown(&used.plane) && first.is_none() {
        return Verdict::Stays;
    }
    if moved_already {
        return Verdict::Unsure(OFFSET.to_owned());
    }
    match (ways.as_slice(), first, second) {
        ([(by, _)], _, _) if places.settled => return Verdict::Moves(*by),
        (_, Some((by, _)), None) if !shown(&used.plane) => return Verdict::Moves(*by),
        _ => {}
    }
    if places.settled && !ways.iter().any(|(_, plane)| here(plane)) {
        return Verdict::Stops(REPEATED.to_owned());
    }
    let why = places.why.clone().unwrap_or_else(|| REPEATED.to_owned());
    match ways.as_slice() {
        [(by, plane)] if places.follows && !here(plane) => Verdict::Follows(*by, why),
        _ => Verdict::Unsure(why),
    }
}

/// [`place`] for the planes of one step. A direction goes with the plane of the same construction
/// plane that the step states beside it: turned round, it doesn't show by itself whether it has
/// been moved already.
pub(super) fn place_all(
    uses: Vec<Use>,
    mut place: impl FnMut(&Use) -> Option<Verdict>,
) -> Vec<(Use, Verdict)> {
    let (planes, directions): (Vec<Use>, Vec<Use>) = uses
        .into_iter()
        .partition(|used| used.plane.origin.is_some());
    let mut found: Vec<(Use, Verdict)> = Vec::new();
    for used in planes.into_iter().chain(directions) {
        let beside = found
            .iter()
            .find(|(held, _)| used.plane.origin.is_none() && held.datum == used.datum)
            .map(|(_, verdict)| verdict.clone());
        if let Some(verdict) = beside.or_else(|| place(&used)) {
            found.push((used, verdict));
        }
    }
    found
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
    /// Those that were there before.
    old: Vec<Face>,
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
            old: Vec::new(),
        };
        for face in &records.faces {
            if !shells.contains(face.shell.as_str()) {
                continue;
            }
            if faces.made.len().saturating_add(faces.old.len()) >= MAX_FACES {
                return None;
            }
            let Some(read) = surfaces
                .get(face.surface.as_str())
                .and_then(|surface| read(&serde_json::to_value(&surface.geometry).ok()?))
            else {
                continue;
            };
            if before.contains(face.id.as_str()) {
                faces.old.push(read);
            } else {
                faces.made.push(read);
            }
        }
        (!faces.made.is_empty()).then_some(faces)
    }

    /// Whether the step did what its `role` says at `plane`. `drawn` is the plane of its sketch.
    fn show(&self, role: Role, plane: &Plane, drawn: Option<&Plane>) -> bool {
        match (role, plane.origin) {
            (
                Role::Limit {
                    from_sketch,
                    straight,
                },
                Some(_),
            ) => {
                let Some(drawn) = drawn else {
                    return false;
                };
                // Such a plane can hold a side face.
                if straight && dot(plane.normal, drawn.normal).abs() <= NEAR {
                    return false;
                }
                let mut caps: Vec<&Plane> = Vec::new();
                for face in &self.made {
                    if let Face::Plane(face) = face {
                        // A cut can split an old face and give a piece a new identity.
                        let left = self
                            .old
                            .iter()
                            .any(|old| matches!(old, Face::Plane(old) if old.on(face)));
                        if !left && face.along(plane) && !caps.iter().any(|cap| cap.on(face)) {
                            caps.push(face);
                        }
                    }
                }
                // One cap alone can be the other end of the step.
                let told = if from_sketch {
                    !plane.on(drawn)
                } else {
                    caps.len() > 1
                };
                told && caps.iter().any(|cap| cap.on(plane))
            }
            (Role::Mirror, Some(origin)) => {
                // A face square to the plane is its own mirror image, wherever the plane is. The
                // image of any other has to be one that was there before: what the step made can
                // be symmetric in itself.
                let mut apart = false;
                self.made.iter().all(|face| {
                    let image = mirrored(face, origin, plane.normal);
                    let own = alike(face, &image);
                    apart |= !own;
                    own || self.old.iter().any(|other| alike(other, &image))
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
        let mut found = uses(definition, &Design::default());
        assert_eq!(found.len(), 1);
        found.remove(0)
    }

    fn extrude() -> Value {
        json!({"operation": {"kind": "extrude", "value": {"origin": {"kind": "profile_plane"},
            "span": {"kind": "between", "start": {"kind": "at_origin"},
                "end": {"kind": "to_plane", "value": on_plane()}}}}})
    }

    fn unsure(now: &[Placement3x4]) -> Places {
        Places {
            now: now.to_vec(),
            settled: false,
            why: Some("unsure".to_owned()),
            follows: false,
        }
    }

    fn repeated(now: &[Placement3x4]) -> Places {
        Places {
            settled: true,
            ..unsure(now)
        }
    }

    /// Faces square to x at these places, with one square to z that the step made.
    fn faces(made: &[f64], old: &[f64]) -> Faces {
        let read =
            |rows: &[f64]| -> Vec<Face> { rows.iter().map(|x| Face::Plane(at(*x))).collect() };
        let mut made = read(made);
        made.push(Face::Plane(Plane::new([0.0; 3], [0.0, 0.0, 1.0]).unwrap()));
        Faces {
            made,
            old: read(old),
        }
    }

    #[test]
    fn every_use_of_a_solved_construction_plane_is_found() {
        let limit = json!({"kind": "to_plane", "value": on_plane()});
        let mut pull = on_plane();
        pull["inputs"][0]["role"]["relation"]["kind"] = json!("perpendicular");
        pull["resolved"] = xyz([-1.0, 0.0, 0.0]);
        let limits = |from_sketch, straight| Role::Limit {
            from_sketch,
            straight,
        };
        for (kind, value, roles) in [
            (
                "extrude",
                json!({"origin": {"kind": "plane", "value": on_plane()},
                    "span": {"kind": "between", "start": limit, "end": limit}}),
                vec![limits(false, true); 3],
            ),
            (
                "revolve",
                json!({"span": {"start": {"kind": "at_origin"}, "end": limit}}),
                vec![limits(true, false)],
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
            let definition = json!({"operation": {"kind": kind, "value": value}});
            let found = uses(&definition, &Design::default());
            let found: Vec<Role> = found.iter().map(|used| used.role).collect();
            assert_eq!(found, roles, "{kind}");
        }
        assert_eq!(sole(&mirror()).role, Role::Mirror);
        assert_eq!(sole(&extrude()).role, limits(true, true));
        // Without a solved plane the step reads the construction plane itself.
        let mut open = mirror();
        open["operation"]["value"]["layout"]["value"]["plane"]
            .as_object_mut()
            .unwrap()
            .remove("resolved");
        assert!(uses(&open, &Design::default()).is_empty());
    }

    /// Half a turn about z through x = 5, which takes the plane x = 5 to itself, turned round.
    const HALF: Placement3x4 = [
        [-1.0, 0.0, 0.0, 10.0],
        [0.0, -1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
    ];

    #[test]
    fn a_plane_moves_once_from_its_component_into_the_part() {
        for (by, origin, normal) in [
            (SHIFTED, [35.0, 0.0, 0.0], [1.0, 0.0, 0.0]),
            (TURNED, [8.0, 5.0, 0.0], [0.0, 1.0, 0.0]),
            (HALF, [5.0, 0.0, 0.0], [-1.0, 0.0, 0.0]),
        ] {
            let mut definition = mirror();
            let used = sole(&definition);
            let places = Places::sure(by);
            let found = place(&used, Some(at(5.0)), &places, None, None);
            assert_eq!(found, Verdict::Moves(by));
            carry(&mut definition, &used, &by).unwrap();
            let plane = &definition["operation"]["value"]["layout"]["value"]["plane"]["resolved"];
            assert_eq!(field(plane, "origin"), Some(origin));
            assert_eq!(field(plane, "normal"), Some(normal));
            // Stated in the part already, it does not move again.
            let used = sole(&definition);
            let again = place(&used, Some(at(5.0)), &places, None, None);
            assert_eq!(again, Verdict::Stays);
        }
    }

    #[test]
    fn a_pull_goes_with_the_neutral_plane_beside_it() {
        // The pull runs against the plane's normal.
        let mut pull = on_plane();
        pull["inputs"][0]["role"]["relation"]["kind"] = json!("perpendicular");
        pull["resolved"] = xyz([-1.0, 0.0, 0.0]);
        let places = Places::sure(HALF);
        let mut draft = json!({"operation": {"kind": "draft", "value":
            {"pull": pull, "neutral": on_plane()}}});
        for expected in [Verdict::Moves(HALF), Verdict::Stays] {
            let found = place_all(uses(&draft, &Design::default()), |used| {
                Some(place(used, Some(at(5.0)), &places, None, None))
            });
            assert_eq!(found.len(), 2);
            for (used, verdict) in &found {
                assert_eq!(*verdict, expected, "{}", used.at);
                if let Verdict::Moves(by) = verdict {
                    carry(&mut draft, used, by).unwrap();
                }
            }
            let pull = &draft["operation"]["value"]["pull"]["resolved"];
            assert_eq!(vector(pull), Some([1.0, 0.0, 0.0]));
        }
    }

    #[test]
    fn an_offset_from_the_plane_moves_with_it() {
        for (value, offset) in [
            (json!({"kind": "literal", "value": 2.0}), Offset::By(2.0)),
            (
                json!({"kind": "parameter", "value": "lost"}),
                Offset::Unread,
            ),
        ] {
            let mut definition = extrude();
            let end = &mut definition["operation"]["value"]["span"]["end"]["value"];
            end["inputs"][0]["role"]["relation"]["kind"] = json!("offset");
            end["inputs"][0]["value"] = json!({"kind": "length", "value": value});
            end["resolved"]["origin"]["x"] = json!(7.0);
            let used = sole(&definition);
            assert_eq!(used.offset, offset);
            let places = Places::sure(TURNED);
            let found = place(&used, Some(at(5.0)), &places, None, None);
            assert_eq!(found, Verdict::Moves(TURNED));
            carry(&mut definition, &used, &TURNED).unwrap();
            let used = sole(&definition);
            let again = place(&used, Some(at(5.0)), &places, None, None);
            assert_eq!(again, Verdict::Stays);
        }
    }

    #[test]
    fn an_unread_offset_along_the_movement_is_not_certain() {
        let mut definition = extrude();
        let end = &mut definition["operation"]["value"]["span"]["end"]["value"];
        end["inputs"][0]["role"]["relation"]["kind"] = json!("offset");
        end["resolved"]["origin"]["x"] = json!(37.0);
        let used = sole(&definition);
        assert_eq!(used.offset, Offset::Unread);
        // Either 32 mm from the plane at 5, or 2 mm from it where the movement takes it.
        assert_eq!(
            place(&used, Some(at(5.0)), &Places::sure(SHIFTED), None, None),
            Verdict::Unsure(OFFSET.to_owned())
        );
    }

    #[test]
    fn a_plane_goes_with_a_sketch_of_its_component() {
        let used = sole(&mirror());
        let placed = |by, moved: bool| {
            let places = Places::with_sketch(by, moved.then_some("moved"));
            place(&used, Some(at(5.0)), &places, None, None)
        };
        assert_eq!(placed(SHIFTED, false), Verdict::Moves(SHIFTED));
        assert_eq!(placed(IDENTITY, false), Verdict::Stays);
        assert!(matches!(placed(SHIFTED, true), Verdict::Follows(by, _) if by == SHIFTED));
        assert!(matches!(placed(IDENTITY, true), Verdict::Unsure(_)));
    }

    #[test]
    fn a_plane_without_a_certain_place_stays_and_is_named() {
        let used = sole(&mirror());
        let stays = |stated, places: &Places| place(&used, stated, places, None, None);
        let sure = Places::sure(SHIFTED);
        assert_eq!(stays(None, &sure), Verdict::Unsure(UNREAD.to_owned()));
        assert_eq!(
            stays(Some(at(7.0)), &sure),
            Verdict::Unsure(ELSEWHERE.to_owned())
        );
        // The components can have moved since, though they are at one place now.
        for now in [&[][..], &[IDENTITY], &[SHIFTED]] {
            assert_eq!(
                stays(Some(at(5.0)), &unsure(now)),
                Verdict::Unsure("unsure".to_owned())
            );
        }
        // Moved along itself, the plane stays the same one.
        let mut along = IDENTITY;
        along[1][3] = 12.0;
        for by in [IDENTITY, along] {
            assert_eq!(stays(Some(at(5.0)), &Places::sure(by)), Verdict::Stays);
        }
    }

    #[test]
    fn a_repeated_part_stops_only_when_no_place_has_the_plane_as_stated() {
        let used = sole(&mirror());
        let placed = |now: &[Placement3x4], faces: Option<&Faces>| {
            place(&used, Some(at(5.0)), &repeated(now), None, faces)
        };
        assert_eq!(
            placed(&[IDENTITY, SHIFTED], None),
            Verdict::Unsure("unsure".to_owned())
        );
        assert_eq!(
            placed(&[TURNED, SHIFTED], None),
            Verdict::Stops(REPEATED.to_owned())
        );
        // Every place has it at the same spot.
        let mut along = SHIFTED;
        along[1][3] = 12.0;
        assert_eq!(placed(&[SHIFTED, along], None), Verdict::Moves(SHIFTED));
        let away = faces(&[68.0, 70.0], &[0.0, 2.0]);
        assert_eq!(
            placed(&[IDENTITY, SHIFTED], Some(&away)),
            Verdict::Moves(SHIFTED)
        );
    }

    #[test]
    fn a_mirror_is_shown_by_the_faces_that_were_there_before() {
        let used = sole(&mirror());
        let placed =
            |places: &Places, faces: &Faces| place(&used, Some(at(5.0)), places, None, Some(faces));
        // A boss from 0 to 2, mirrored across x = 5 to 8 to 10.
        let mirrored = faces(&[8.0, 10.0], &[0.0, 2.0]);
        for places in [Places::sure(SHIFTED), unsure(&[SHIFTED]), unsure(&[])] {
            assert_eq!(placed(&places, &mirrored), Verdict::Stays);
        }
        // Mirrored across the moved plane instead.
        let away = faces(&[68.0, 70.0], &[0.0, 2.0]);
        for places in [Places::sure(SHIFTED), unsure(&[SHIFTED])] {
            assert_eq!(placed(&places, &away), Verdict::Moves(SHIFTED));
        }
        // A copy that is symmetric about the stated plane shows nothing by itself.
        let symmetric = faces(&[4.0, 6.0], &[64.0, 66.0]);
        assert_eq!(
            placed(&Places::sure(SHIFTED), &symmetric),
            Verdict::Moves(SHIFTED)
        );
        let nothing = faces(&[], &[0.0, 2.0]);
        assert_eq!(
            placed(&unsure(&[SHIFTED]), &nothing),
            Verdict::Unsure("unsure".to_owned())
        );
    }

    #[test]
    fn an_end_is_shown_by_a_cap_that_is_not_the_start() {
        let end = sole(&extrude());
        let mut from_plane = extrude();
        from_plane["operation"]["value"]["origin"] = json!({"kind": "plane", "value": on_plane()});
        from_plane["operation"]["value"]["span"]["end"] = json!({"kind": "through_all"});
        let start = sole(&from_plane);
        let sure = Places::sure(SHIFTED);
        let moves = Verdict::Moves(SHIFTED);
        for (used, drawn, made, expected) in [
            (&end, Some(at(0.0)), &[0.0, 5.0][..], Verdict::Stays),
            (&end, Some(at(0.0)), &[0.0, 35.0], moves.clone()),
            // The sketch lies on the stated plane, so that cap is the start.
            (&end, Some(at(5.0)), &[5.0], moves.clone()),
            (&end, None, &[0.0, 5.0], moves.clone()),
            // One cap can be either end of a step that starts away from its sketch.
            (&start, Some(at(0.0)), &[5.0], moves.clone()),
            (&start, Some(at(0.0)), &[5.0, 9.0], Verdict::Stays),
        ] {
            let result = faces(made, &[]);
            let found = place(used, Some(at(5.0)), &sure, drawn, Some(&result));
            assert_eq!(found, expected, "{made:?} {drawn:?}");
        }
        // The plane is square to the sketch, so a side face can lie on it.
        let upright = Plane::new([0.0; 3], [0.0, 1.0, 0.0]);
        let sides = faces(&[0.0, 5.0], &[]);
        let found = place(&end, Some(at(5.0)), &sure, upright, Some(&sides));
        assert_eq!(found, moves);
        // A face that was there before says nothing about where the step ends, nor does a piece
        // of it.
        for made in [&[][..], &[5.0]] {
            let before = faces(made, &[5.0]);
            let found = place(&end, Some(at(5.0)), &sure, Some(at(0.0)), Some(&before));
            assert_eq!(found, moves);
        }
    }
}
