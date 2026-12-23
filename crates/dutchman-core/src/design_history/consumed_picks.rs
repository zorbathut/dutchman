//! Edge picks of a fillet or chamfer that name no single edge, settled by the stored shapes
//! before and after the step.
//!
//! An edge of the shape before is consumed when no edge after it runs through its middle, and
//! one new face lies along it, with a rail on each of the two faces the edge was between. It is
//! kept when an edge after still runs through its middle. It is gone when neither holds but a
//! new face lies beside it: that alone does not say it was picked, only a full count does.
//! Anything else is not known, and proves nothing.
//!
//! Bodies that touch can hold an edge each in one place, so an edge is only compared with what
//! its own body has after the step.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use serde_json::{json, Value};

use super::json::{kind, payload, text, vector};

/// The row of an input state that holds the shape after the step.
pub(super) const RESULT: &str = "blend_result";

/// How far apart two stored positions of one point may be, in millimetres.
const NEAR: f64 = 1e-6;
/// The most edges of a shape that are judged for a pick that states no candidate.
const UNSTATED: usize = 4096;

/// Why a pick that did not resolve can still be settled from the shapes.
fn open(pick: &Value) -> bool {
    pick.pointer("/resolution/kind").and_then(Value::as_str) == Some("unresolved")
        && matches!(
            pick.pointer("/resolution/reason").and_then(Value::as_str),
            Some("multiple_candidates" | "not_found")
        )
        && ["context", "domain"]
            .iter()
            .all(|key| pick.get(*key).is_none_or(Value::is_null))
}

/// The lists of picks a blend selection states, as JSON pointers into the selection. These are
/// the lists [`super::ops::blend_picks`] reads.
fn lists(selection: &Value) -> Vec<String> {
    if selection.pointer("/picks/kind").and_then(Value::as_str) != Some("rule") {
        return vec!["/picks/value".to_owned()];
    }
    let cached = selection
        .pointer("/picks/value/resolved")
        .and_then(Value::as_array)
        .is_some_and(|picks| !picks.is_empty());
    if cached {
        return vec!["/picks/value/resolved".to_owned()];
    }
    let terms = selection
        .pointer("/picks/value/terms")
        .and_then(Value::as_array)
        .map_or(0, Vec::len);
    (0..terms.min(256))
        .map(|term| format!("/picks/value/terms/{term}/seeds"))
        .collect()
}

/// The sets of a fillet or chamfer, under the key the operation states them.
fn sets(operation: &Value) -> Option<(&'static str, &Vec<Value>)> {
    if !matches!(kind(operation), Some("fillet" | "chamfer")) {
        return None;
    }
    ["sets", "groups"].into_iter().find_map(|key| {
        let sets = payload(operation).get(key)?.as_array()?;
        (sets.len() <= 256).then_some((key, sets))
    })
}

/// One stated pick, and where it stands.
struct Listed<'a> {
    set: usize,
    list: String,
    at: usize,
    pick: &'a Value,
}

fn listed(sets: &[Value]) -> Vec<Listed<'_>> {
    let mut out = Vec::new();
    for (set, row) in sets.iter().enumerate() {
        let Some(selection) = row.get("edges") else {
            continue;
        };
        for list in lists(selection) {
            let picks = selection.pointer(&list).and_then(Value::as_array);
            for (at, pick) in picks.into_iter().flatten().enumerate().take(257) {
                out.push(Listed {
                    set,
                    list: list.clone(),
                    at,
                    pick,
                });
            }
        }
    }
    out
}

/// Whether the shape after this step is needed to read its picks.
pub(super) fn needed(operation: &Value) -> bool {
    sets(operation).is_some_and(|(_, sets)| listed(sets).iter().any(|row| open(row.pick)))
}

/// The operation with every pick the shapes prove replaced by the edges it names. A pick they
/// do not prove stays as it is, for its reader to refuse.
pub(super) fn settle(operation: &Value, feature: &str, states: &[Value]) -> Option<Value> {
    if !needed(operation) {
        return None;
    }
    let (key, rows) = sets(operation)?;
    if rows
        .iter()
        .any(|set| set.pointer("/edges/at/kind").and_then(Value::as_str) != Some("input"))
    {
        return None;
    }
    let mut inputs = states
        .iter()
        .filter(|state| super::implicit_input_of(state, feature));
    let before = inputs.next()?;
    if inputs.next().is_some() {
        return None;
    }
    let shapes = Shapes::new(before, before.get(RESULT)?)?;
    let found = prove(&shapes, before, &listed(rows))?;

    let mut settled = operation.clone();
    let sets = settled.get_mut("value")?.get_mut(key)?.as_array_mut()?;
    for (set, row) in sets.iter_mut().enumerate() {
        let Some(selection) = row.get_mut("edges") else {
            continue;
        };
        for list in lists(selection) {
            let Some(picks) = selection.pointer_mut(&list).and_then(Value::as_array_mut) else {
                continue;
            };
            let mut next = Vec::with_capacity(picks.len());
            for (at, pick) in std::mem::take(picks).into_iter().enumerate() {
                match found.get(&(set, list.clone(), at)) {
                    Some(edges) => next.extend(edges.iter().map(|edge| {
                        let edge = json!({"kind":"edge","value":edge});
                        json!({"target":edge,"resolved":[edge]})
                    })),
                    None => next.push(pick),
                }
            }
            *picks = next;
        }
    }
    Some(settled)
}

/// The edges each open pick names, by set, list and place.
type Found = BTreeMap<(usize, String, usize), Vec<String>>;

fn prove(shapes: &Shapes<'_>, before: &Value, picks: &[Listed<'_>]) -> Option<Found> {
    let members: Vec<&str> = before
        .get("edges")?
        .as_array()
        .filter(|members| members.len() <= 10_000)?
        .iter()
        .filter_map(Value::as_str)
        .collect();
    let held: BTreeSet<&str> = members.iter().copied().collect();

    // Every pick that already names its edge has to fit the same comparison.
    let mut claimed: BTreeSet<String> = BTreeSet::new();
    // Picks that state the same candidates are one group. No candidates is the empty group.
    let mut groups: BTreeMap<BTreeSet<&str>, Vec<&Listed<'_>>> = BTreeMap::new();
    for row in picks {
        match row.pick.pointer("/resolution/kind").and_then(Value::as_str) {
            Some("alias") => {}
            None => {
                let named =
                    super::native_picks::resolve_members(row.pick, before, Some("edge"), true);
                let edges: Vec<String> = match named {
                    Some(named) => named
                        .iter()
                        .map(|edge| payload(edge).as_str().map(str::to_owned))
                        .collect::<Option<_>>()?,
                    None => vec![super::ops::resolve_blend_edge(
                        row.pick,
                        before,
                        before.get("edges")?.as_array()?,
                    )
                    .ok()?
                    .to_owned()],
                };
                if edges.iter().any(|edge| shapes.judge(edge) == Fate::Kept) {
                    return None;
                }
                claimed.extend(edges);
            }
            Some(_) if open(row.pick) => {
                let stated = row.pick.pointer("/resolution/candidates");
                let mut candidates = BTreeSet::new();
                for candidate in stated.and_then(Value::as_array).into_iter().flatten() {
                    if kind(candidate) != Some("edge") {
                        return None;
                    }
                    candidates.insert(*held.get(payload(candidate).as_str()?)?);
                }
                groups.entry(candidates).or_default().push(row);
            }
            Some(_) => return None,
        }
    }

    // Candidates that two groups share leave neither group its own count.
    let mut stated = BTreeSet::new();
    let mut shared = BTreeSet::new();
    for candidates in groups.keys() {
        for candidate in candidates {
            if !stated.insert(*candidate) {
                shared.insert(*candidate);
            }
        }
    }

    let mut found = Found::new();
    // The empty set sorts first; it is read last, from what the other groups leave.
    let unstated = groups.remove(&BTreeSet::new());
    for (candidates, rows) in &groups {
        if candidates.iter().any(|edge| shared.contains(edge)) {
            continue;
        }
        let open: Vec<&str> = candidates
            .iter()
            .copied()
            .filter(|edge| !claimed.contains(*edge))
            .collect();
        assign(shapes, rows, &open, candidates.len(), &mut found);
    }
    if let Some(rows) = unstated {
        if members.len() <= UNSTATED {
            let left: Vec<&str> = members
                .iter()
                .copied()
                .filter(|edge| !claimed.contains(*edge) && !stated.contains(edge))
                .collect();
            assign(shapes, &rows, &left, 0, &mut found);
        }
    }
    Some(found)
}

/// Gives the picks of one group the consumed edges of its `pool`, when the count settles which.
/// `candidates` is how many edges the source stated, zero when it stated none.
fn assign(
    shapes: &Shapes<'_>,
    rows: &[&Listed<'_>],
    pool: &[&str],
    candidates: usize,
    found: &mut Found,
) {
    // Picks of two sets may differ in size, and a count does not say which is which.
    if rows.windows(2).any(|pair| match pair {
        [a, b] => a.set != b.set,
        _ => false,
    }) {
        return;
    }
    let mut consumed = Vec::new();
    let mut gone = 0_usize;
    for edge in pool {
        match shapes.judge(edge) {
            Fate::Consumed => consumed.push(*edge),
            Fate::Gone => gone += 1,
            Fate::Kept => {}
            Fate::Unknown => return,
        }
    }
    let witnessed = |row: &Listed<'_>| row.pick.get("witness").filter(|w| !w.is_null()).cloned();
    if gone > 0 {
        // A blend can take a small edge beside its picks with it, so an edge that is gone may
        // not be a pick. As many picks as candidates, none of them left, are all of them.
        if candidates > 0
            && rows.len() == pool.len()
            && consumed.len().saturating_add(gone) == pool.len()
            && rows.iter().all(|row| witnessed(row).is_none())
        {
            for (row, edge) in rows.iter().zip(pool) {
                found.insert(
                    (row.set, row.list.clone(), row.at),
                    vec![(*edge).to_owned()],
                );
            }
        }
        return;
    }
    if consumed.len() == rows.len() {
        let fits = rows.iter().zip(&consumed).all(|(row, edge)| {
            witnessed(row).is_none_or(|witness| {
                // Which pick of several is which edge is not proved, so none may say.
                rows.len() == 1
                    && shapes.edge(edge).is_some_and(|sample| {
                        super::ops::blend_witness_compares(&witness, sample) != Some(false)
                    })
            })
        });
        if fits {
            for (row, edge) in rows.iter().zip(consumed) {
                found.insert((row.set, row.list.clone(), row.at), vec![edge.to_owned()]);
            }
        }
        return;
    }
    // One pick of a chain that the source holds in pieces: every piece has to be consumed.
    if let [row] = rows {
        if candidates > 1
            && consumed.len() == candidates
            && witnessed(row).is_none()
            && shapes.one_chain(&consumed)
        {
            let edges = consumed.into_iter().map(str::to_owned).collect();
            found.insert((row.set, row.list.clone(), row.at), edges);
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Fate {
    Consumed,
    /// No longer there, with a new face beside it that is not proved to be its own.
    Gone,
    Kept,
    Unknown,
}

type Point = [f64; 3];

fn sub(a: Point, b: Point) -> Point {
    std::array::from_fn(|i| a.get(i).copied().unwrap_or(0.0) - b.get(i).copied().unwrap_or(0.0))
}

fn dot(a: Point, b: Point) -> f64 {
    a.iter().zip(b).map(|(a, b)| a * b).sum()
}

fn length(a: Point) -> f64 {
    dot(a, a).sqrt()
}

fn unit(a: Point) -> Option<Point> {
    let norm = length(a);
    (norm.is_finite() && norm > 1e-12).then(|| a.map(|v| v / norm))
}

/// The part of `a` square to the unit direction `along`.
fn across(a: Point, along: Point) -> Point {
    let run = dot(a, along);
    sub(a, along.map(|v| v * run))
}

fn parallel(a: Point, b: Point) -> bool {
    dot(a, b).abs() >= 1.0 - 1e-9
}

fn point(row: &Value, key: &str) -> Option<Point> {
    row.get(key).and_then(vector)
}

/// The line or circle a sampled edge lies on, with the stretch of it the edge covers.
enum Run {
    Line {
        start: Point,
        along: Point,
        length: f64,
    },
    Circle {
        center: Point,
        axis: Point,
        radius: f64,
        middle: Point,
        half: f64,
    },
}

impl Run {
    fn of(sample: &Value) -> Option<Self> {
        let start = point(sample, "start")?;
        match text(sample, "curve_kind")? {
            "line" => {
                let delta = sub(point(sample, "end")?, start);
                Some(Self::Line {
                    start,
                    along: unit(delta)?,
                    length: length(delta),
                })
            }
            "circle" => {
                let curve = sample.pointer("/carrier/curve")?;
                let center = point(curve, "center")?;
                let axis = unit(point(curve, "axis")?)?;
                let radial = |at: Point| unit(across(sub(at, center), axis));
                let middle = radial(point(sample, "interior")?)?;
                Some(Self::Circle {
                    center,
                    axis,
                    radius: curve.get("radius")?.as_f64()?,
                    middle,
                    half: dot(middle, radial(start)?).clamp(-1.0, 1.0).acos(),
                })
            }
            _ => None,
        }
    }

    /// Whether `other` runs beside this one: a parallel line, or a circle about the same axis.
    fn beside(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Line { along: a, .. }, Self::Line { along: b, .. }) => parallel(*a, *b),
            (
                Self::Circle {
                    center: c, axis: a, ..
                },
                Self::Circle {
                    center: d, axis: b, ..
                },
            ) => parallel(*a, *b) && length(across(sub(*d, *c), *a)) <= NEAR,
            _ => false,
        }
    }

    /// Whether both lie on the same line or circle.
    fn same_curve(&self, other: &Self) -> bool {
        match (self, other) {
            (
                Self::Line { start, along, .. },
                Self::Line {
                    start: other_start, ..
                },
            ) => self.beside(other) && length(across(sub(*other_start, *start), *along)) <= NEAR,
            (
                Self::Circle { center, radius, .. },
                Self::Circle {
                    center: other_center,
                    radius: other_radius,
                    ..
                },
            ) => {
                self.beside(other)
                    && length(sub(*other_center, *center)) <= NEAR
                    && (radius - other_radius).abs() <= NEAR
            }
            _ => false,
        }
    }

    /// Whether `at`, brought onto this curve, falls in the stretch the edge covers.
    fn spans(&self, at: Point) -> bool {
        match self {
            Self::Line {
                start,
                along,
                length,
            } => {
                let run = dot(sub(at, *start), *along);
                run >= -NEAR && run <= length + NEAR
            }
            Self::Circle {
                center,
                axis,
                middle,
                half,
                ..
            } => unit(across(sub(at, *center), *axis))
                .is_some_and(|at| dot(at, *middle).clamp(-1.0, 1.0).acos() <= half + 1e-7),
        }
    }
}

/// Whether an edge after the step is an edge before it, or another stretch of its curve that
/// still holds its middle. For curves other than lines and circles.
fn still_there(before: &Value, after: &Value) -> bool {
    const CURVE: &str = "/carrier/curve";
    if text(before, "curve_kind") != text(after, "curve_kind") {
        return false;
    }
    let near = |a: Point, b: Point| length(sub(a, b)) <= NEAR;
    let place = |sample: &Value| {
        Some((
            point(sample, "start")?,
            point(sample, "end")?,
            point(sample, "interior")?,
        ))
    };
    let same = place(before)
        .zip(place(after))
        .is_some_and(|((a, b, middle), (c, d, other))| {
            near(middle, other) && ((near(a, c) && near(b, d)) || (near(a, d) && near(b, c)))
        });
    let range = |sample: &Value| {
        let from = sample.pointer("/carrier/range/0")?.as_f64()?;
        Some((from, sample.pointer("/carrier/range/1")?.as_f64()?))
    };
    same || range(before)
        .zip(range(after))
        .is_some_and(|((a, b), (from, to))| {
            let middle = a * 0.5 + b * 0.5;
            from < middle
                && middle < to
                && before.pointer(CURVE).is_some()
                && before.pointer(CURVE) == after.pointer(CURVE)
        })
}

fn same_surface(a: &Value, b: &Value) -> bool {
    if kind(a) == Some("plane") && kind(b) == Some("plane") {
        if let (Some((o, n)), Some((p, m))) =
            (super::native_picks::plane(a), super::native_picks::plane(b))
        {
            return parallel(n, m) && dot(sub(p, o), n).abs() <= NEAR;
        }
    }
    a == b
}

fn surfaces(state: &Value) -> HashMap<&str, &Value> {
    ["face_geometry", "unsampled_faces"]
        .iter()
        .filter_map(|key| state.get(*key)?.as_array())
        .flatten()
        .filter_map(|row| Some((text(row, "face")?, row.get("surface")?)))
        .collect()
}

/// The body each face belongs to.
fn owners(state: &Value) -> HashMap<&str, &str> {
    state
        .get("face_owners")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|row| Some((text(row, "face")?, text(row, "body")?)))
        .collect()
}

fn samples(state: &Value) -> Option<Vec<&Value>> {
    let samples = state.get("edge_geometry")?.as_array()?;
    (samples.len() <= 10_000).then(|| samples.iter().collect())
}

fn faces_of(sample: &Value) -> Vec<&str> {
    sample
        .get("faces")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect()
}

/// The shapes before and after the step, indexed for the comparison.
struct Shapes<'a> {
    before: HashMap<&'a str, &'a Value>,
    before_surfaces: HashMap<&'a str, &'a Value>,
    before_owners: HashMap<&'a str, &'a str>,
    /// Every edge after the step, with its line or circle.
    after: Vec<(&'a Value, Option<Run>)>,
    after_surfaces: HashMap<&'a str, &'a Value>,
    after_owners: HashMap<&'a str, &'a str>,
    /// The faces after the step that have an edge which could not be read.
    after_unread: Vec<&'a str>,
    /// The edges after the step of each face whose surface the shape before did not have.
    new_faces: BTreeMap<&'a str, Vec<usize>>,
}

impl<'a> Shapes<'a> {
    fn new(before: &'a Value, after: &'a Value) -> Option<Self> {
        let before_surfaces = surfaces(before);
        let after_surfaces = surfaces(after);
        let new: BTreeSet<&str> = after_surfaces
            .iter()
            .filter(|(_, surface)| {
                !before_surfaces
                    .values()
                    .any(|old| same_surface(old, surface))
            })
            .map(|(face, _)| *face)
            .collect();
        let after_owners = owners(after);
        let after_unread = after
            .get("unsampled_faces")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|row| text(row, "face"))
            .collect();
        let after: Vec<(&Value, Option<Run>)> = samples(after)?
            .into_iter()
            .map(|sample| (sample, Run::of(sample)))
            .collect();
        let mut new_faces: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
        for (at, (sample, _)) in after.iter().enumerate() {
            for face in faces_of(sample) {
                if new.contains(face) {
                    new_faces.entry(face).or_default().push(at);
                }
            }
        }
        Some(Self {
            before: samples(before)?
                .into_iter()
                .filter_map(|sample| Some((text(sample, "edge")?, sample)))
                .collect(),
            before_surfaces,
            before_owners: owners(before),
            after,
            after_surfaces,
            after_owners,
            after_unread,
            new_faces,
        })
    }

    fn edge(&self, id: &str) -> Option<&'a Value> {
        self.before.get(id).copied()
    }

    /// The one body that holds all of `faces`, when the shape after the step has it too.
    fn body(&self, faces: &[&str]) -> Option<&'a str> {
        let mut bodies = faces
            .iter()
            .map(|face| self.before_owners.get(face).copied());
        let body = bodies.next()??;
        (bodies.all(|other| other == Some(body))
            && self.after_owners.values().any(|held| *held == body))
        .then_some(body)
    }

    fn judge(&self, id: &str) -> Fate {
        let Some(sample) = self.edge(id) else {
            return Fate::Unknown;
        };
        let Some(middle) = point(sample, "interior") else {
            return Fate::Unknown;
        };
        let run = Run::of(sample);
        let beside = faces_of(sample);
        let body = self.body(&beside);
        // Where the body is not known, every body counts.
        let own = |face: &str| body.is_none_or(|body| self.after_owners.get(face) == Some(&body));
        let kept = self.after.iter().any(|(rail, other)| {
            let there = match (&run, other) {
                (Some(run), Some(other)) => run.same_curve(other) && other.spans(middle),
                (None, None) => still_there(sample, rail),
                _ => false,
            };
            there && (body.is_none() || faces_of(rail).into_iter().any(own))
        });
        if kept {
            return Fate::Kept;
        }
        let [first, second] = beside.as_slice() else {
            return Fate::Unknown;
        };
        let (Some(first), Some(second)) = (
            self.before_surfaces.get(*first),
            self.before_surfaces.get(*second),
        ) else {
            return Fate::Unknown;
        };
        if same_surface(first, second) {
            return Fate::Unknown;
        }
        let on = |face: &str, surface: &Value| {
            own(face)
                && self
                    .after_surfaces
                    .get(face)
                    .is_some_and(|held| same_surface(held, surface))
        };
        // The edge itself may be one that could not be read.
        if self
            .after_unread
            .iter()
            .any(|face| on(face, first) || on(face, second))
        {
            return Fate::Unknown;
        }
        // For each new face of the body, whether it has a rail on either face of the edge.
        let rails = self
            .new_faces
            .iter()
            .filter(|(face, _)| own(face))
            .map(|(face, edges)| {
                [first, second].map(|surface| {
                    edges
                        .iter()
                        .filter_map(|at| self.after.get(*at))
                        .any(|(rail, other)| {
                            // A rail runs beside a piece of the edge when either reaches the other.
                            // Beside another curve only the faces can be compared.
                            let along = match (&run, other) {
                                (Some(run), Some(other)) => {
                                    run.beside(other)
                                        && (other.spans(middle)
                                            || point(rail, "interior")
                                                .is_some_and(|at| run.spans(at)))
                                }
                                (Some(_), None) => false,
                                (None, _) => true,
                            };
                            along
                                && faces_of(rail)
                                    .into_iter()
                                    .any(|next| next != *face && on(next, surface))
                        })
                })
            });
        let (mut both, mut either) = (0_usize, false);
        for [one, other] in rails {
            both += usize::from(one && other);
            either |= one || other;
        }
        if run.is_some() {
            return match (both, either) {
                (1, _) => Fate::Consumed,
                (_, true) => Fate::Gone,
                _ => Fate::Unknown,
            };
        }
        // Another edge between the same two faces may be what is left of this one.
        let between = self.after.iter().any(|(rail, _)| {
            let faces = faces_of(rail);
            [first, second]
                .iter()
                .all(|surface| faces.iter().any(|face| on(face, surface)))
        });
        if both > 0 && !between {
            Fate::Gone
        } else {
            Fate::Unknown
        }
    }

    /// Whether the edges lie on one line or circle and meet end to end.
    fn one_chain(&self, edges: &[&str]) -> bool {
        let Some(samples) = edges
            .iter()
            .map(|edge| self.edge(edge))
            .collect::<Option<Vec<_>>>()
        else {
            return false;
        };
        let Some(first) = samples.first().and_then(|sample| Run::of(sample)) else {
            return false;
        };
        if !samples
            .iter()
            .all(|sample| Run::of(sample).is_some_and(|run| first.same_curve(&run)))
        {
            return false;
        }
        let ends = |sample: &Value| [point(sample, "start"), point(sample, "end")];
        let meet = |a: &Value, b: &Value| {
            ends(a).into_iter().flatten().any(|a| {
                ends(b)
                    .into_iter()
                    .flatten()
                    .any(|b| length(sub(a, b)) <= NEAR)
            })
        };
        let mut reached = vec![0];
        let mut next = 0;
        while let Some(from) = reached.get(next).and_then(|at: &usize| samples.get(*at)) {
            for (at, sample) in samples.iter().enumerate() {
                if !reached.contains(&at) && meet(from, sample) {
                    reached.push(at);
                }
            }
            next += 1;
        }
        reached.len() == samples.len()
    }
}

#[cfg(test)]
mod tests;
