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

/// The most pairs of a new and an old face that are compared for one step.
const MAX_PAIRS: usize = 4_000_000;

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
    /// The angle a revolve turns by from its sketch, by the right-hand rule about its axis.
    turn: Option<f64>,
    /// How far an extrude goes from its sketch along the sketch's normal, when it states that.
    depth: Option<f64>,
    /// Whether the profile has a curve of a kind that isn't read here.
    unread: bool,
    /// Whether the step states points or directions besides its sketch. They stay as they are
    /// when the sketch is moved, so such a step has to be drawn where the body is.
    fixed: bool,
    /// Whether the step starts on its sketch's plane, so that a face can show the plane.
    on_plane: bool,
    curves: Vec<Curve>,
    faces: Vec<Face>,
    /// The faces the step made, each with its corners, where that is known.
    made: Vec<(Face, Vec<Vector>)>,
    /// Whether the sketch, at its own coordinates, lies on faces the step made. Only a step whose
    /// sketch or body another component owns is asked. See [`Evidence::made_at`].
    pub unmoved: bool,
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
        let mut curves = Vec::new();
        let mut unread = false;
        for row in &design.sketch_entities {
            if !entities.contains(row.id.as_str()) {
                continue;
            }
            let definition = serde_json::to_value(&row.definition).ok()?;
            match curve(&definition, origin, x, y) {
                Some(curve) => curves.push(curve),
                None => unread |= !is_point(&definition),
            }
        }
        let found = face_surfaces(body, records, MAX_FACES)?;
        let mut faces = Vec::new();
        let mut old = Vec::new();
        let mut made = Vec::new();
        let mut made_ids = Vec::new();
        for (id, kind, surface) in &found {
            let Some(face) = read(kind, surface) else {
                continue;
            };
            match before {
                Some(before) if !before.contains(*id) => {
                    made.push(face.clone());
                    made_ids.push(*id);
                }
                Some(_) => old.push(face.clone()),
                None => {}
            }
            faces.push(face);
        }
        // A cut can split an old face and give a piece a new identity.
        let told = made.len().saturating_mul(old.len()) <= MAX_PAIRS;
        let mut corners = corners(&made_ids, records);
        let made = made
            .into_iter()
            .zip(&made_ids)
            .filter(|(face, _)| told && !old.iter().any(|old| alike(old, face)))
            .map(|(face, id)| (face, corners.remove(id).unwrap_or_default()))
            .collect();
        let mut evidence = Self {
            sketch: sketch.id.as_str().to_owned(),
            origin,
            normal: unit(cross(x, y))?,
            axis,
            full_turn: turn(operation, design)
                .is_some_and(|angle| (angle.abs() - std::f64::consts::TAU).abs() <= NEAR),
            turn: turn(operation, design),
            depth: depth(operation, design, unit(cross(x, y))?),
            unread,
            fixed: states_a_vector(operation),
            on_plane: starts_on_plane(operation),
            curves,
            faces,
            made,
            unmoved: false,
        };
        evidence.unmoved = evidence.made_at(&IDENTITY);
        Some(evidence)
    }

    /// Whether the step made its body from the sketch at the place `by` moves it to. Planes have no
    /// bounds here, so some sides of another place can lie on them by chance, and the sketch can
    /// be taken to lie at the other end of the step: the step must have made a face along every
    /// curve, between the sketch and its end, and the one it ends with as far from the sketch as it
    /// states. What was there before
    /// says nothing, but a pocket starts on such a face.
    ///
    /// A place that differs only by a turn that lays the profile onto itself passes too. It gives
    /// the same body.
    fn made_at(&self, by: &Placement3x4) -> bool {
        self.on_plane
            && !self.unread
            && match self.axis {
                Some(axis) => self
                    .axes(axis, by)
                    .into_iter()
                    .any(|(origin, along)| self.made_about(origin, along, by)),
                None => self.based(by, &self.faces) && self.ended(by) && self.made_along(by),
            }
    }

    /// Whether the step made a flat face where it ends when its sketch is moved by `by`.
    fn ended(&self, by: &Placement3x4) -> bool {
        self.depth.is_some_and(|depth| self.flat_at(by, depth))
    }

    /// Whether the step made a flat face `height` along the normal from the plane of the sketch,
    /// moved by `by`.
    fn flat_at(&self, by: &Placement3x4, height: f64) -> bool {
        let Some(normal) = unit(turned(self.normal, by)) else {
            return false;
        };
        let origin = moved(self.origin, by);
        self.made.iter().any(|(face, _)| {
            matches!(face, Face::Plane { origin: at, normal: up }
                if parallel(*up, normal)
                    && (dot(minus(*at, origin), normal) - height).abs() <= NEAR)
        })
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
        for by in places.iter().filter(|by| self.made_at(by)) {
            match &found {
                Some(held) if !super::poses::close(held, by) => return None,
                Some(_) => {}
                None => found = Some(*by),
            }
        }
        found
    }

    /// Whether the place `at`, which the faces show, holds for all of the sketch's component, and
    /// not for this profile alone. A profile with a symmetry looks the same after some turns of the
    /// component: a circle or a rectangle turned about its middle, a whole revolve turned about its
    /// axis, or a mirror-symmetric profile turned over, when the step made both of its ends.
    pub fn places_component(&self, at: &Placement3x4) -> bool {
        let Some(middle) = self.middle() else {
            return false;
        };
        let turns = (2..=8).any(|parts| {
            let angle = std::f64::consts::TAU / f64::from(parts);
            self.repeats(middle, |arm| about_axis(arm, self.normal, angle))
        });
        let turned_over = || {
            (self.axis.is_some() || self.flat_at(at, 0.0))
                && self.mirrors(middle).into_iter().any(|along| {
                    self.repeats(middle, |arm| {
                        let ([x, y, z], [a, b, c]) = (arm, along);
                        let twice = 2.0 * dot(arm, along);
                        [twice * a - x, twice * b - y, twice * c - z]
                    })
                })
        };
        !self.full_turn && !turns && !turned_over()
    }

    /// The middle of the profile's curves, by their length: it doesn't depend on how many parts a
    /// side is drawn in. An arc counts as its circle, once.
    fn middle(&self) -> Option<Vector> {
        let mut circles: Vec<(Vector, f64)> = Vec::new();
        let mut parts: Vec<(Vector, f64)> = Vec::new();
        for curve in &self.curves {
            match curve {
                Curve::Line(start, end) => {
                    let ([a, b, c], [x, y, z]) = (*start, *end);
                    let half = [(a + x) / 2.0, (b + y) / 2.0, (c + z) / 2.0];
                    parts.push((half, length(minus(*end, *start))));
                }
                Curve::Round(center, radius) => {
                    let known = circles.iter().any(|(at, size)| {
                        length(minus(*at, *center)) <= NEAR && (size - radius).abs() <= NEAR
                    });
                    if !known {
                        circles.push((*center, *radius));
                    }
                }
            }
        }
        parts.extend(circles);
        let whole: f64 = parts.iter().map(|(_, size)| size).sum();
        let [x, y, z] = parts.iter().fold([0.0; 3], |[x, y, z], ([a, b, c], size)| {
            [x + a * size, y + b * size, z + c * size]
        });
        (whole > NEAR).then(|| [x / whole, y / whole, z / whole])
    }

    /// The directions in the sketch's plane of the lines through `middle` that the profile can be
    /// symmetric about: those that take its first curve to one of its curves.
    fn mirrors(&self, middle: Vector) -> Vec<Vector> {
        let arms = |curve: &Curve| match curve {
            Curve::Line(start, end) => unit(minus(*end, *start)),
            Curve::Round(..) => None,
        };
        let mut arms: Vec<Vector> = self.curves.iter().filter_map(arms).collect();
        if arms.is_empty() {
            // Circles only.
            arms = self
                .curves
                .iter()
                .filter_map(|curve| match curve {
                    Curve::Round(center, _) => unit(minus(*center, middle)),
                    Curve::Line(..) => None,
                })
                .collect();
        }
        // Circles about one middle: any line will do.
        let Some(first) = arms.first().copied().or_else(|| {
            unit(cross(self.normal, [1.0, 0.0, 0.0]))
                .or_else(|| unit(cross(self.normal, [0.0, 1.0, 0.0])))
        }) else {
            return Vec::new();
        };
        let mut found = vec![first, cross(self.normal, first)];
        for [x, y, z] in arms {
            let [a, b, c] = first;
            found.extend(unit([a + x, b + y, c + z]));
            found.extend(unit([a - x, b - y, c - z]));
        }
        found
    }

    /// Whether `image`, of the arm from `middle` to a point, lays the lines and circles of the
    /// profile onto one another. How far each line goes doesn't count, as a face along any part of
    /// it is enough for [`Self::made_at`].
    fn repeats(&self, middle: Vector, image: impl Fn(Vector) -> Vector) -> bool {
        let laid = |point: Vector| {
            let ([x, y, z], [a, b, c]) = (image(minus(point, middle)), middle);
            [a + x, b + y, c + z]
        };
        self.curves.iter().all(|curve| match curve {
            Curve::Line(start, end) => {
                let (start, end) = (laid(*start), laid(*end));
                self.curves.iter().any(|other| {
                    let Curve::Line(from, to) = other else {
                        return false;
                    };
                    unit(minus(*to, *from)).is_some_and(|along| {
                        [start, end]
                            .into_iter()
                            .all(|point| length(cross(minus(point, *from), along)) <= NEAR)
                    })
                })
            }
            Curve::Round(center, radius) => {
                let center = laid(*center);
                self.curves.iter().any(|other| {
                    matches!(other, Curve::Round(at, size)
                        if length(minus(center, *at)) <= NEAR && (radius - size).abs() <= NEAR)
                })
            }
        })
    }

    /// How much the faces take up, in faces and corners.
    pub fn weight(&self) -> usize {
        self.made
            .iter()
            .map(|(_, corners)| corners.len().saturating_add(1))
            .fold(self.faces.len(), usize::saturating_add)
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

    /// Whether the step made a face about the axis for every line of the sketch, moved by `by`,
    /// and, for a part turn, the faces it starts and ends with. A line along the axis turns into a
    /// cylinder and one square to it into a flat face; one on the axis makes no face. No other
    /// curve is proven. The face has to reach some of the line, between the face's own corners.
    fn made_about(&self, origin: Vector, axis: Vector, by: &Placement3x4) -> bool {
        let made: Vec<Face> = self.made.iter().map(|(face, _)| face.clone()).collect();
        let from_axis = |point: Vector| length(cross(minus(point, origin), axis));
        self.about(origin, axis, by, &made)
            && self.curves.iter().all(|curve| {
                let Curve::Line(start, end) = curve else {
                    return false;
                };
                let (start, end) = (moved(*start, by), moved(*end, by));
                let Some(along) = unit(minus(end, start)) else {
                    return false;
                };
                let (near, far) = range([start, end].into_iter().map(from_axis));
                if far <= NEAR {
                    return true;
                }
                self.made.iter().any(|(face, corners)| match face {
                    Face::Cylinder { .. } => {
                        if !parallel(along, axis)
                            || !around(std::slice::from_ref(face), origin, far, axis)
                        {
                            return false;
                        }
                        let (low, high) = range(
                            corners
                                .iter()
                                .map(|corner| dot(minus(*corner, start), along)),
                        );
                        high.min(length(minus(end, start))) - low.max(0.0) > NEAR
                    }
                    Face::Plane { origin: at, normal } => {
                        if !square(along, axis)
                            || !parallel(*normal, axis)
                            || dot(minus(start, *at), axis).abs() > NEAR
                        {
                            return false;
                        }
                        // A full disc has corners on its rim only.
                        let (low, high) = range(corners.iter().map(|corner| from_axis(*corner)));
                        high > near + NEAR && (low < far - NEAR || high <= far + NEAR)
                    }
                })
            })
            && (self.full_turn || self.turned_from(origin, axis, by))
    }

    /// Whether a part turn made a face on the sketch's plane with a corner at every end of the
    /// profile's lines, moved by `by`, and a flat face through the axis with one where the turn
    /// takes each end. The second tells the axis from its reverse.
    fn turned_from(&self, origin: Vector, axis: Vector, by: &Placement3x4) -> bool {
        let (Some(normal), Some(turn)) = (unit(turned(self.normal, by)), self.turn) else {
            return false;
        };
        let turn = |vector: Vector| about_axis(vector, axis, turn);
        let ends: Vec<Vector> = self
            .curves
            .iter()
            .filter_map(|curve| match curve {
                Curve::Line(start, end) => Some([moved(*start, by), moved(*end, by)]),
                Curve::Round(..) => None,
            })
            .flatten()
            .collect();
        let far_ends: Vec<Vector> = ends
            .iter()
            .map(|end| {
                let [x, y, z] = turn(minus(*end, origin));
                let [ox, oy, oz] = origin;
                [ox + x, oy + y, oz + z]
            })
            .collect();
        let holds = |normal: Vector, ends: &[Vector]| {
            self.made.iter().any(|(face, corners)| {
                matches!(face, Face::Plane { origin: at, normal: up }
                    if parallel(*up, normal) && dot(minus(origin, *at), *up).abs() <= NEAR)
                    && ends.iter().all(|end| {
                        corners
                            .iter()
                            .any(|corner| length(minus(*corner, *end)) <= NEAR)
                    })
            })
        };
        holds(normal, &ends) && holds(turn(normal), &far_ends)
    }

    /// Whether the step made a face along every line, circle and arc of the sketch, moved by
    /// `by`, and none that goes past the ends of the step. A flat face has to reach some of its
    /// line, between the face's own corners.
    fn made_along(&self, by: &Placement3x4) -> bool {
        let Some(normal) = unit(turned(self.normal, by)) else {
            return false;
        };
        let base = moved(self.origin, by);
        // Between the sketch and the end of the step. A face without corners has no known bounds.
        let within = |corners: &[Vector]| {
            let (low, high) = range(
                corners
                    .iter()
                    .map(|corner| dot(minus(*corner, base), normal)),
            );
            !corners.is_empty()
                && self.depth.is_none_or(|depth| {
                    low >= depth.min(0.0) - NEAR && high <= depth.max(0.0) + NEAR
                })
        };
        self.curves.iter().all(|curve| match curve {
            Curve::Line(start, end) => {
                let (start, end) = (moved(*start, by), moved(*end, by));
                let Some(along) = unit(minus(end, start)) else {
                    return false;
                };
                self.made.iter().any(|(face, corners)| {
                    // First, so that only faces on the line have their corners read.
                    if !beside(std::slice::from_ref(face), start, end, normal) || !within(corners) {
                        return false;
                    }
                    let (low, high) = range(
                        corners
                            .iter()
                            .map(|corner| dot(minus(*corner, start), along)),
                    );
                    high.min(length(minus(end, start))) - low.max(0.0) > NEAR
                })
            }
            Curve::Round(center, radius) => self.made.iter().any(|(face, corners)| {
                around(
                    std::slice::from_ref(face),
                    moved(*center, by),
                    *radius,
                    normal,
                ) && within(corners)
            }),
        })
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

/// The least and the greatest of `values`.
fn range(values: impl Iterator<Item = f64>) -> (f64, f64) {
    values.fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), at| {
        (low.min(at), high.max(at))
    })
}

/// The corners of each of `faces`, as `records` hold them: the ends of its edges. The records are
/// those of a whole model, so only what the faces reach is indexed.
fn corners<'a>(faces: &[&'a str], records: &Topology) -> BTreeMap<&'a str, Vec<Vector>> {
    let mut found: BTreeMap<&'a str, Vec<Vector>> = BTreeMap::new();
    if faces.is_empty() {
        return found;
    }
    let asked: BTreeMap<&str, &'a str> = faces.iter().map(|id| (*id, *id)).collect();
    let loops: BTreeMap<&str, &'a str> = records
        .loops
        .iter()
        .filter_map(|row| Some((row.id.as_str(), *asked.get(row.face.as_str())?)))
        .collect();
    let bounds: Vec<(&'a str, &str)> = records
        .coedges
        .iter()
        .filter_map(|row| Some((*loops.get(row.owner_loop.as_str())?, row.edge.as_str())))
        .collect();
    let reached: BTreeSet<&str> = bounds.iter().map(|(_, edge)| *edge).collect();
    let mut edges: BTreeMap<&str, [&str; 2]> = BTreeMap::new();
    for row in &records.edges {
        if reached.contains(row.id.as_str()) {
            if let Some(ends) = &row.ends {
                edges.insert(row.id.as_str(), [ends.start.as_str(), ends.end.as_str()]);
            }
        }
    }
    let reached: BTreeSet<&str> = edges.values().flatten().copied().collect();
    let vertices: BTreeMap<&str, &str> = records
        .vertices
        .iter()
        .filter(|row| reached.contains(row.id.as_str()))
        .map(|row| (row.id.as_str(), row.point.as_str()))
        .collect();
    let reached: BTreeSet<&str> = vertices.values().copied().collect();
    let points: BTreeMap<&str, Vector> = records
        .points
        .iter()
        .filter(|row| reached.contains(row.id.as_str()))
        .filter_map(|row| {
            let position = field(&serde_json::to_value(row).ok()?, "position")?;
            Some((row.id.as_str(), position))
        })
        .collect();
    for (face, edge) in bounds {
        let ends = edges.get(edge).into_iter().flatten();
        let at = ends.filter_map(|vertex| points.get(vertices.get(vertex)?).copied());
        found.entry(face).or_default().extend(at);
    }
    found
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

/// The angle a revolve states for a turn to one side, from its sketch.
fn turn(operation: &Value, design: &Design) -> Option<f64> {
    let end = operation.pointer("/span/end")?;
    if end.get("kind")?.as_str()? != "amount" {
        return None;
    }
    measured(end.get("value")?, design)
}

/// The number a dimension states, as itself or by a parameter.
fn measured(amount: &Value, design: &Design) -> Option<f64> {
    let stated = amount.get("value")?;
    let kind = amount.get("kind")?.as_str()?;
    match kind {
        "literal" => stated.as_f64(),
        "parameter" | "negated" => {
            let id = stated.as_str()?;
            let row = design.parameters.iter().find(|row| row.id.as_str() == id)?;
            let value = serde_json::to_value(&row.value).ok()?;
            let value = value.get("value")?.as_f64()?;
            Some(if kind == "negated" { -value } else { value })
        }
        _ => None,
    }
}

/// `vector` turned by `angle` about the unit vector `axis`, by the right-hand rule.
fn about_axis(vector: Vector, axis: Vector, angle: f64) -> Vector {
    let (sin, cos) = angle.sin_cos();
    let along = dot(vector, axis) * (1.0 - cos);
    let ([x, y, z], [cx, cy, cz], [ax, ay, az]) = (vector, cross(axis, vector), axis);
    [
        x * cos + cx * sin + ax * along,
        y * cos + cy * sin + ay * along,
        z * cos + cz * sin + az * along,
    ]
}

/// How far an extrude that goes straight to one side of its sketch goes along `normal`, the
/// sketch's own. `None` when it doesn't state that, or when it tapers.
fn depth(operation: &Value, design: &Design, normal: Vector) -> Option<f64> {
    let stated = |key: &str| operation.get(key).filter(|value| !value.is_null());
    // A step can state a taper of nothing.
    let tapered = stated("draft").is_some_and(|draft| {
        ["end", "start"].into_iter().any(|side| {
            draft
                .get(side)
                .filter(|angle| !angle.is_null())
                .is_some_and(|angle| measured(angle, design).is_none_or(|angle| angle.abs() > NEAR))
        })
    });
    if tapered || stated("fit").is_some() || stated("outside").is_some() {
        return None;
    }
    let start = operation
        .pointer("/span/start/kind")
        .and_then(Value::as_str);
    if start != Some("at_origin") {
        return None;
    }
    let direction = stated("direction")?;
    let sense = match direction.get("kind")?.as_str()? {
        "profile_normal" => match direction.get("reversed").filter(|value| !value.is_null()) {
            None => 1.0,
            Some(reversed) => {
                if reversed.get("kind")?.as_str()? != "literal" {
                    return None;
                }
                if reversed.get("value")?.as_bool()? {
                    -1.0
                } else {
                    1.0
                }
            }
        },
        "along" => {
            let along = unit(vector(direction.pointer("/direction/resolved")?)?)?;
            if !parallel(along, normal) {
                return None;
            }
            dot(along, normal).signum()
        }
        _ => return None,
    };
    // An extrude states its amount as a revolve states its angle.
    Some(sense * turn(operation, design)?)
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

/// Whether the definition of a sketch entity is a point, which bounds nothing.
fn is_point(definition: &Value) -> bool {
    let stated = definition.get("value");
    let geometry = stated.and_then(|value| value.get("solved")).or(stated);
    geometry
        .and_then(|geometry| geometry.get("kind"))
        .and_then(Value::as_str)
        == Some("point")
}

/// Whether two faces lie on one plane or cylinder.
fn alike(a: &Face, b: &Face) -> bool {
    match (a, b) {
        (
            Face::Plane { origin, normal },
            Face::Plane {
                origin: at,
                normal: up,
            },
        ) => parallel(*normal, *up) && dot(minus(*at, *origin), *normal).abs() <= NEAR,
        (
            Face::Cylinder {
                origin,
                axis,
                radius,
            },
            other,
        ) => around(std::slice::from_ref(other), *origin, *radius, *axis),
        _ => false,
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
#[allow(clippy::indexing_slicing)]
mod tests {
    use super::*;
    use serde_json::json;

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
            turn: None,
            depth: Some(5.0),
            unread: false,
            fixed: false,
            on_plane: true,
            unmoved: false,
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
            turn: None,
            depth: None,
            unread: false,
            fixed: true,
            on_plane: true,
            unmoved: false,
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
            turn: None,
            depth: Some(5.0),
            unread: false,
            fixed: false,
            on_plane: true,
            unmoved: false,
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
            turn: None,
            depth: Some(5.0),
            unread: false,
            fixed: false,
            on_plane: true,
            unmoved: false,
            made: Vec::new(),
            curves: vec![
                Curve::Line([0.0; 3], [4.0, 0.0, 0.0]),
                Curve::Round([4.0, 1.0, 0.0], 1.0),
                Curve::Line([4.0, 2.0, 0.0], [0.0, 2.0, 0.0]),
                Curve::Round([0.0, 1.0, 0.0], 1.0),
            ],
            faces: vec![
                plane([0.0; 3], [0.0, 0.0, -1.0]),
                plane([0.0, 0.0, 5.0], UP),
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

    /// `evidence` for a step that made the faces of its body `made` takes, by their place. The
    /// corners are the ends of the profile's curves, and where the step takes them.
    fn making(mut evidence: Evidence, made: impl Fn(usize) -> bool) -> Evidence {
        let mut ends = Vec::new();
        for curve in &evidence.curves {
            match curve {
                Curve::Line(start, end) => ends.extend([*start, *end]),
                Curve::Round([x, y, z], radius) => ends.push([x + radius, *y, *z]),
            }
        }
        for [x, y, z] in ends.clone() {
            if let Some(depth) = evidence.depth {
                ends.push([x, y, z + depth]);
            }
            if let (Some(turn), Some((_, axis))) = (evidence.turn, evidence.axis) {
                ends.push(about_axis([x, y, z], axis, turn));
            }
        }
        evidence.made = evidence
            .faces
            .iter()
            .enumerate()
            .filter(|(at, _)| made(*at))
            .map(|(_, face)| {
                let on = |point: &Vector| match face {
                    Face::Plane { origin, normal } => {
                        dot(minus(*point, *origin), *normal).abs() <= NEAR
                    }
                    Face::Cylinder {
                        origin,
                        axis,
                        radius,
                    } => (length(cross(minus(*point, *origin), *axis)) - radius).abs() <= NEAR,
                };
                (face.clone(), ends.iter().copied().filter(on).collect())
            })
            .collect();
        evidence.unmoved = evidence.made_at(&IDENTITY);
        evidence
    }

    fn all_made(evidence: Evidence) -> Evidence {
        making(evidence, |_| true)
    }

    /// `evidence` with the faces of its body moved by `by`.
    fn body_moved(mut evidence: Evidence, by: &Placement3x4) -> Evidence {
        let made = evidence.made.iter_mut().map(|(face, _)| face);
        for face in evidence.faces.iter_mut().chain(made) {
            let (Face::Plane { origin, .. } | Face::Cylinder { origin, .. }) = face;
            *origin = moved(*origin, by);
        }
        for corner in evidence.made.iter_mut().flat_map(|(_, corners)| corners) {
            *corner = moved(*corner, by);
        }
        evidence.unmoved = evidence.made_at(&IDENTITY);
        evidence
    }

    #[test]
    fn a_shared_sketch_lies_where_the_faces_its_step_made_show() {
        let away = shift(6.3, 0.0, 0.0);
        for of in [block, slot] {
            assert_eq!(all_made(of()).drawn(&away), Drawn::Unmoved);
            // Drawn at the current positions: the faces lie where the movement puts the curves.
            let current = body_moved(all_made(of()), &away);
            assert_eq!(current.drawn(&away), Drawn::Moved);
            assert_eq!(current.drawn(&shift(1.0, 0.0, 0.0)), Drawn::Unknown);
        }
        // The top of the block is 5 above the sketch: both places fit, so the current one counts.
        assert_eq!(all_made(block()).drawn(&shift(0.0, 0.0, 5.0)), Drawn::Moved);
    }

    #[test]
    fn faces_show_a_place_only_when_the_step_made_them() {
        let away = shift(6.3, 0.0, 0.0);
        for of in [block, slot] {
            let mut beside = body_moved(all_made(of()), &away);
            assert_eq!(beside.shown(&[IDENTITY, away]), Some(away));
            beside.keep_for_shown();
            assert_eq!(beside.shown(&[IDENTITY, away]), Some(away));
            assert_eq!(all_made(of()).shown(&[IDENTITY, away]), Some(IDENTITY));
            assert_eq!(all_made(of()).shown(&[away]), None);
            assert_eq!(of().shown(&[IDENTITY, away]), None);
        }
        assert_eq!(all_made(disc()).shown(&[IDENTITY, away]), Some(IDENTITY));
        // Turned by half a turn about its middle, the profile lies on the same faces.
        let half = [
            [-1.0, 0.0, 0.0, 4.0],
            [0.0, -1.0, 0.0, 2.0],
            [0.0, 0.0, 1.0, 0.0],
        ];
        assert_eq!(all_made(block()).shown(&[half]), Some(half));
        assert_eq!(all_made(block()).shown(&[IDENTITY, half]), None);
    }

    #[test]
    fn only_a_profile_without_symmetry_places_its_component() {
        let places = |evidence: &Evidence| evidence.places_component(&IDENTITY);
        assert!(!places(&block()));
        assert!(!places(&slot()));
        assert!(!places(&disc()));
        // However many parts a side is drawn in.
        let mut parts = block();
        parts.curves.remove(0);
        parts.curves.extend([
            Curve::Line([0.0, 0.0, 1.0], [1.0, 0.0, 1.0]),
            Curve::Line([1.0, 0.0, 1.0], [4.0, 0.0, 1.0]),
        ]);
        assert!(!places(&parts));
        let outline = |corners: [[f64; 2]; 3]| {
            let mut block = all_made(block());
            let [a, b, c] = corners.map(|[x, y]| [x, y, 1.0]);
            block.curves = vec![Curve::Line(a, b), Curve::Line(b, c), Curve::Line(c, a)];
            block
        };
        assert!(places(&outline([[0.0, 0.0], [4.0, 0.0], [4.0, 2.0]])));
        // Turned over, it looks the same, unless the step found one of its ends.
        let mut roof = outline([[0.0, 0.0], [4.0, 0.0], [2.0, 3.0]]);
        assert!(!places(&roof));
        roof.made.remove(0);
        assert!(places(&roof));
        let mut round = all_made(block());
        round.curves = vec![Curve::Round([1.0, 1.0, 1.0], 0.5)];
        assert!(!places(&round));
        // Holes of two sizes tell all turns but turning over.
        round.curves.push(Curve::Round([3.0, 1.0, 1.0], 0.3));
        assert!(!places(&round));
        round.made.remove(0);
        assert!(places(&round));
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
        // Its own coordinates put the sketch on the floor, where the pocket can't start: it would
        // end 5 below.
        pocket.depth = Some(-5.0);
        let mut pocket = making(pocket, |at| at < 5);
        assert!(!pocket.unmoved);
        assert_eq!(pocket.drawn(&shift(0.0, 0.0, 5.0)), Drawn::Unknown);
        // Had the plate been 5 thick there, only the new floor would tell.
        pocket.faces.push(plane([0.0, 0.0, -5.0], UP));
        assert!(!pocket.made_at(&IDENTITY));
        assert_eq!(pocket.drawn(&shift(6.3, 0.0, 5.0)), Drawn::Unknown);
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
        // The other sides of the block don't stand for the one that was there before.
        assert_eq!(making(block(), |at| at != 5).drawn(&away), Drawn::Unknown);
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
        part_turn.turn = Some(1.0);
        part_turn.faces.push(plane([0.0; 3], UP));
        let last = about_axis(UP, [1.0, 0.0, 0.0], 1.0);
        part_turn.faces.push(plane([0.0; 3], last));
        let part_turn = all_made(part_turn);
        assert!(part_turn.unmoved);
        assert_eq!(part_turn.drawn(&quarter), Drawn::Unknown);
        assert_eq!(part_turn.drawn(&away), Drawn::Unmoved);
    }

    #[test]
    fn a_body_past_the_end_of_its_step_was_made_elsewhere() {
        // A rib standing 5 above a face that was there before, at the place of the sketch: the
        // face the rib starts with is where one from there would end.
        let up = shift(0.0, 0.0, 5.0);
        let mut rib = body_moved(all_made(block()), &up);
        rib.faces.push(plane([0.0, 0.0, 1.0], UP));
        assert!(!rib.made_at(&IDENTITY));
        assert!(rib.made_at(&up));
    }

    /// What the unit cube from 0 to 10, made by an extrude of a 10 mm square by 10, says of the
    /// square drawn at `z`: whether it lay there. `edit` changes the extrude, and with `on_top` the
    /// cube's top was there before.
    fn drawn_at(z: f64, on_top: bool, edit: impl FnOnce(&mut Value)) -> bool {
        use crate::design_history::tests as design;
        let mut extrude = design::extrude(1, Some(design::blind(10.0)), design::new_body());
        edit(&mut extrude["value"]);
        let mut square = design::square_sketch(1, 1);
        square.0["plane"]["resolved"]["origin"] = design::xyz([0.0, 0.0, z]);
        let ir = design::design_only(
            vec![design::feature(1, "Block", extrude)],
            vec![square],
            None,
        );
        let body = "synthetic:cube:body#0";
        let before: BTreeSet<String> = face_surfaces(body, &ir.geometry, MAX_FACES)
            .unwrap()
            .into_iter()
            .filter(|(_, _, surface)| on_top && surface["origin"]["z"] == 10.0)
            .map(|(id, _, _)| id.to_owned())
            .collect();
        assert_eq!(before.len(), usize::from(on_top));
        Evidence::of(
            &ir.design.features[0],
            &ir.design,
            body,
            &ir.geometry,
            Some(&before),
        )
        .unwrap()
        .unmoved
    }

    #[test]
    fn a_step_ends_on_the_side_of_its_sketch_that_its_direction_states() {
        use crate::design_history::tests as design;
        let normal = |reversed: bool| {
            move |extrude: &mut Value| {
                extrude["direction"]["reversed"] = json!({"kind": "literal", "value": reversed});
            }
        };
        let along = |direction: [f64; 3]| {
            move |extrude: &mut Value| {
                extrude["direction"] = json!({"kind": "along",
                    "direction": design::construction(design::xyz(direction))});
            }
        };
        assert!(drawn_at(0.0, false, |_| {}));
        assert!(!drawn_at(10.0, false, |_| {}));
        assert!(drawn_at(0.0, false, normal(false)));
        // A new body and a pocket that go down from the top.
        for on_top in [false, true] {
            assert!(drawn_at(10.0, on_top, normal(true)), "{on_top}");
            assert!(!drawn_at(0.0, on_top, normal(true)), "{on_top}");
        }
        assert!(drawn_at(10.0, false, along([0.0, 0.0, -1.0])));
        assert!(drawn_at(0.0, false, along([0.0, 0.0, 1.0])));
        assert!(!drawn_at(0.0, false, along([0.0, 0.0, -1.0])));
        assert!(!drawn_at(0.0, false, along([0.0, 0.6, 0.8])));
        // No direction, a taper, and a second side say too little.
        assert!(!drawn_at(0.0, false, |extrude| {
            extrude.as_object_mut().unwrap().remove("direction");
        }));
        for angle in [0.0, 0.1] {
            let tapered = |extrude: &mut Value| {
                extrude["draft"] =
                    json!({"end": {"kind": "literal", "value": angle}, "neutral": "origin"});
            };
            assert_eq!(drawn_at(0.0, false, tapered), angle == 0.0);
        }
        assert!(!drawn_at(0.0, false, |extrude| {
            extrude["span"]["start"] =
                json!({"kind": "amount", "value": {"kind": "literal", "value": 2.0}});
        }));
    }

    #[test]
    fn a_place_beside_the_one_a_profile_was_drawn_at_is_not_taken_for_it() {
        // By the width of the block, one side lies on a new face and two on the planes of others.
        // By its height, the sketch lies on the other end.
        for by in [
            shift(4.0, 0.0, 0.0),
            shift(-4.0, 0.0, 0.0),
            shift(0.0, 2.0, 0.0),
            shift(0.0, 0.0, 5.0),
            shift(0.0, 0.0, -5.0),
        ] {
            let block = all_made(block());
            assert!(block.made_at(&IDENTITY));
            assert!(!block.made_at(&by), "{by:?}");
            assert!(!body_moved(block, &by).unmoved, "{by:?}");
        }
        // Three pins 10 apart, moved by that pitch: one has no face, unless the body had a pin
        // there before, which says nothing.
        let pins = |old: bool| {
            let pin = |x: f64| Face::Cylinder {
                origin: [x, 0.0, 0.0],
                axis: UP,
                radius: 1.5,
            };
            let mut pins = block();
            pins.origin = [0.0; 3];
            pins.curves = [0.0, 10.0, 20.0]
                .map(|x| Curve::Round([x, 0.0, 0.0], 1.5))
                .into();
            pins.faces = vec![plane([0.0; 3], UP), plane([0.0, 0.0, 5.0], UP)];
            pins.faces.extend([0.0, 10.0, 20.0].map(pin));
            if old {
                pins.faces.push(pin(30.0));
            }
            making(pins, |at| at < 5)
        };
        for old in [false, true] {
            assert!(pins(old).made_at(&IDENTITY));
            assert!(!pins(old).made_at(&shift(10.0, 0.0, 0.0)), "{old}");
        }
        // A curve that isn't read could be the one without a face.
        let mut unread = pins(false);
        unread.unread = true;
        assert!(!unread.made_at(&IDENTITY));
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
        let current = body_moved(all_made(block()), &away);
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
