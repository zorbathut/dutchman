//! Bodies the history made and the finished design no longer has.
//!
//! A step that only shaped such a body leaves nothing behind, unless another step used the body
//! first: as the tool of a Boolean, or through a face, an edge or the step that made it. The
//! stored states prove that a body is gone; the operands of the steps between its first and its
//! last state say who used it. What an operand doesn't state is never read as "not used".

use std::collections::{BTreeMap, BTreeSet};

use cadmpeg_ir::design::evaluation::EvaluationStatus;
use cadmpeg_ir::design::feature::{Feature, FeatureOperation as Operation};
use cadmpeg_ir::design::refs::{Member, Position};
use cadmpeg_ir::CadIr;
use serde_json::Value;

use super::strings;
use crate::design_history::ScopeHistory;

/// The most nested values read of one step.
const MAX_NESTED: usize = 64;

/// Where the stored states hold a body that the final geometry doesn't.
struct Life {
    scope: String,
    first: usize,
    last: usize,
}

/// What the stored states of every timeline say of the bodies the design doesn't end with.
#[derive(Default)]
pub(super) struct Lives {
    /// `None` for a body that two timelines hold.
    bodies: BTreeMap<String, Option<Life>>,
    /// The positions with a stored state, and whether it is the only one there and complete.
    states: BTreeMap<String, BTreeMap<usize, bool>>,
}

impl Lives {
    /// Notes the state stored after the first `at` members of the timeline of `scope`. `gone`
    /// lists its bodies that the finished design does not have.
    pub fn read(&mut self, scope: &str, at: usize, complete: bool, gone: &[String]) {
        self.states
            .entry(scope.to_owned())
            .or_default()
            .entry(at)
            .and_modify(|only| *only = false)
            .or_insert(complete);
        for id in gone {
            match self.bodies.get_mut(id) {
                None => {
                    let life = Life {
                        scope: scope.to_owned(),
                        first: at,
                        last: at,
                    };
                    self.bodies.insert(id.clone(), Some(life));
                }
                Some(Some(life)) if life.scope == scope => {
                    life.first = life.first.min(at);
                    life.last = life.last.max(at);
                }
                Some(held) => *held = None,
            }
        }
    }
}

/// A step that uses a body, or that may.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct User {
    pub step: String,
    /// Whether the step states that it does. Otherwise the source leaves it open.
    pub stated: bool,
    /// The step stores its own result (a sketch, a plane), so it counts only when a shape uses it.
    pub drawn: bool,
}

/// The use of bodies that are proven to be gone at the end of the history.
#[derive(Clone, Default)]
pub(crate) struct Consumed {
    /// The steps that use each such body, those that made it included, in timeline order.
    pub users: BTreeMap<String, Vec<User>>,
    /// The steps each active step's operands name, sketches by the step that draws them.
    names: BTreeMap<String, BTreeSet<String>>,
    /// The sketches, planes and other steps that never change a body.
    drawn: BTreeSet<String>,
}

/// What the stored states of a document show of the bodies its steps change.
#[derive(Clone, Default)]
pub(crate) struct StepBodies {
    /// The bodies each step changes, followed to the finished design.
    pub feature_bodies: BTreeMap<String, BTreeSet<String>>,
    /// The steps whose whole change is known.
    pub settled: BTreeSet<String>,
    pub consumed: Consumed,
}

/// The steps that can be left out, and for each other step what keeps it: the user, and whether
/// the source states that use.
pub(crate) type Spare = (BTreeSet<String>, BTreeMap<String, (String, bool)>);

/// What one step names.
#[derive(Default)]
struct Named {
    bodies: BTreeSet<String>,
    steps: BTreeSet<String>,
}

fn draws(feature: &Feature) -> bool {
    matches!(
        feature.definition.operation,
        Operation::Sketch(_)
            | Operation::SpatialSketch(_)
            | Operation::Spreadsheet(_)
            | Operation::Datum(_)
    )
}

/// Whether the step only places components.
fn places(row: &Value) -> bool {
    let text = |path: &str| row.pointer(path).and_then(Value::as_str);
    match text("/operation/kind") {
        Some("place" | "place_set" | "joint" | "rigid_group") => true,
        Some("unresolved") => matches!(text("/operation/value/family"), Some("place" | "joint")),
        Some("native") => {
            text("/operation/value/kind").is_some_and(crate::is_native_occurrence_item)
        }
        _ => false,
    }
}

/// Whether an operand of the step is not read, so that it can be any body.
fn leaves_open(row: &Value) -> bool {
    unread(row) || reads_open(row, false)
}

/// Whether the step's operation itself is not read.
fn unread(row: &Value) -> bool {
    matches!(
        row.pointer("/operation/kind").and_then(Value::as_str),
        Some("native" | "unresolved")
    )
}

/// Whether a pick of the step is not read. With `meshes`, only one that can name a mesh body: a
/// mesh has no faces or edges, and a Boolean of solids that lists no targets takes none.
fn reads_open(row: &Value, meshes: bool) -> bool {
    let mut pending = vec![(row, 0_usize)];
    while let Some((value, depth)) = pending.pop() {
        if depth > MAX_NESTED {
            return true;
        }
        let kind = |key: &str| {
            value
                .get(key)
                .and_then(|value| value.get("kind"))
                .and_then(Value::as_str)
        };
        let resolved = || {
            value
                .get("resolved")
                .and_then(Value::as_array)
                .is_some_and(|found| !found.is_empty())
        };
        // A face or edge pick the source did not resolve can be one of any body.
        if ((kind("target") == Some("native")
            || !meshes && kind("resolution") == Some("unresolved"))
            && !resolved())
            || kind("picks") == Some("unread")
        {
            return true;
        }
        // A Boolean that doesn't list its bodies works on any it meets.
        if !meshes
            && value.get("kind").and_then(Value::as_str) == Some("apply")
            && value.get("op").is_some()
            && kind("targets") != Some("selected")
        {
            return true;
        }
        let below = depth.saturating_add(1);
        match value {
            Value::Array(values) => pending.extend(values.iter().map(|value| (value, below))),
            Value::Object(fields) => pending.extend(fields.values().map(|value| (value, below))),
            _ => {}
        }
    }
    false
}

/// Whether the step can make a solid of a mesh, or take one as an operand.
fn may_take_mesh(feature: &Feature, row: &Value) -> bool {
    if draws(feature)
        || places(row)
        || matches!(
            feature.definition.operation,
            Operation::Stored { .. } | Operation::DeleteBodies(_)
        )
    {
        return false;
    }
    let operation = row.pointer("/operation");
    if operation.is_some_and(crate::only_meshes) {
        return false;
    }
    let kind = row.pointer("/operation/kind").and_then(Value::as_str);
    let converts = kind == Some("mesh")
        && row
            .pointer("/operation/value/kind/kind")
            .and_then(Value::as_str)
            != Some("section");
    converts || unread(row) || reads_open(row, true)
}

/// The steps that make or change meshes only, when no step after them can make a solid of a mesh
/// or use one. A step of another timeline has no place in this one, so it can come after.
pub(crate) fn idle_meshes(ir: &CadIr) -> BTreeSet<String> {
    let meshes: BTreeSet<&str> = ir
        .design
        .features
        .iter()
        .filter(|feature| {
            matches!(
                feature.definition.operation,
                Operation::Native { .. } | Operation::Mesh(_)
            ) && serde_json::to_value(&feature.definition.operation)
                .is_ok_and(|operation| crate::only_meshes(&operation))
        })
        .map(|feature| feature.id.as_str())
        .collect();
    let mut idle = BTreeSet::new();
    if meshes.is_empty() {
        return idle;
    }
    let Some(histories) = crate::design_history::histories(&ir.design) else {
        return idle;
    };
    let takers: BTreeSet<&str> = ir
        .design
        .features
        .iter()
        .filter(|feature| !suppressed(feature))
        .filter(|feature| {
            serde_json::to_value(&feature.definition)
                .map_or(true, |row| may_take_mesh(feature, &row))
        })
        .map(|feature| feature.id.as_str())
        .collect();
    let running = |history: &ScopeHistory, step: &String| {
        takers.contains(step.as_str()) && !history.rolled_back.contains(step)
    };
    for (own, history) in histories.iter().enumerate() {
        for (at, step) in history.members.iter().enumerate() {
            if !meshes.contains(step.as_str()) {
                continue;
            }
            let taken = histories.iter().enumerate().any(|(other, history)| {
                let after = if other == own { at + 1 } else { 0 };
                history
                    .members
                    .iter()
                    .skip(after)
                    .any(|step| running(history, step))
            });
            if !taken {
                idle.insert(step.clone());
            }
        }
    }
    idle
}

fn suppressed(feature: &Feature) -> bool {
    serde_json::to_value(feature).ok().is_some_and(|row| {
        row.get("suppressed")
            .and_then(crate::design_history::literal_bool)
            == Some(true)
    })
}

/// The bodies a removal names, when it removes those it names.
fn removes(row: &Value) -> Vec<&str> {
    let operation = row.pointer("/operation");
    let at = |path: &str| operation.and_then(|operation| operation.pointer(path));
    if at("/kind").and_then(Value::as_str) != Some("delete_bodies")
        || at("/value/retain").and_then(Value::as_str) != Some("delete_selected")
    {
        return Vec::new();
    }
    let picks = match at("/value/bodies/picks/kind").and_then(Value::as_str) {
        Some("named") => at("/value/bodies/picks/value"),
        Some("rule") => at("/value/bodies/picks/value/resolved"),
        _ => None,
    };
    picks
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|pick| pick.get("resolved").and_then(Value::as_array))
        .flatten()
        .filter(|entity| entity.get("kind").and_then(Value::as_str) == Some("body"))
        .filter_map(|entity| entity.get("value").and_then(Value::as_str))
        .collect()
}

/// The number of members of `history` up to and with `position`.
fn rank(history: &ScopeHistory, position: &Position) -> Option<usize> {
    match position {
        Position::Start(_) => Some(0),
        Position::After(Member::Feature(id)) => history
            .members
            .iter()
            .position(|member| member == id.as_str())
            .map(|at| at.saturating_add(1)),
        Position::After(Member::Container(_)) => None,
    }
}

/// The bodies of `lives` that are proven to be gone, with the steps that use them. `reached`
/// gives the bodies, in any state, that a record belongs to; `omits` whether the source says
/// that the states of a timeline leave bodies out.
pub(super) fn find(
    ir: &CadIr,
    histories: &[ScopeHistory],
    lives: &Lives,
    changed: &BTreeMap<String, BTreeSet<String>>,
    reached: &dyn Fn(&str) -> Vec<String>,
    omits: &dyn Fn(&str) -> bool,
) -> Consumed {
    let mut consumed = Consumed::default();
    if lives.bodies.is_empty() {
        return consumed;
    }
    let mut builders: BTreeMap<&str, &str> = ir
        .design
        .sketches
        .iter()
        .map(|sketch| (sketch.id.as_str(), sketch.owner.as_str()))
        .collect();
    for entity in &ir.design.sketch_entities {
        if let Some(owner) = builders.get(entity.sketch.as_str()).copied() {
            builders.insert(entity.id.as_str(), owner);
        }
    }
    // What the sketch a step draws takes from elsewhere.
    let mut drawn_from: BTreeMap<&str, Vec<Value>> = BTreeMap::new();
    for sketch in &ir.design.sketches {
        if let Ok(row) = serde_json::to_value(sketch) {
            drawn_from
                .entry(sketch.owner.as_str())
                .or_default()
                .push(row);
        }
    }
    for entity in &ir.design.sketch_entities {
        if let (Some(owner), Ok(row)) = (
            builders.get(entity.sketch.as_str()).copied(),
            serde_json::to_value(&entity.definition),
        ) {
            drawn_from.entry(owner).or_default().push(row);
        }
    }
    let rolled_back: BTreeSet<&str> = histories
        .iter()
        .flat_map(|history| history.rolled_back.iter().map(String::as_str))
        .collect();
    let steps: BTreeSet<&str> = ir.design.features.iter().map(|f| f.id.as_str()).collect();
    let mut rows: BTreeMap<&str, (&Feature, Value, Named)> = BTreeMap::new();
    for feature in &ir.design.features {
        let id = feature.id.as_str();
        if rolled_back.contains(id) || suppressed(feature) {
            continue;
        }
        let Ok(row) = serde_json::to_value(&feature.definition) else {
            continue;
        };
        let mut named = Named::default();
        for source in std::iter::once(&row).chain(drawn_from.get(id).into_iter().flatten()) {
            let mut refs = Vec::new();
            strings(source, &mut refs);
            for reference in refs {
                named.bodies.extend(reached(reference));
                let step = steps.get(reference).or_else(|| builders.get(reference));
                named
                    .steps
                    .extend(step.filter(|step| **step != id).map(|s| (*s).to_owned()));
            }
        }
        if draws(feature) {
            consumed.drawn.insert(id.to_owned());
        }
        consumed.names.insert(id.to_owned(), named.steps.clone());
        rows.insert(id, (feature, row, named));
    }

    for (body, life) in &lives.bodies {
        let Some(life) = life else { continue };
        let Some(history) = histories.iter().find(|h| h.definition == life.scope) else {
            continue;
        };
        let Some(states) = lives.states.get(&life.scope) else {
            continue;
        };
        let touching: BTreeSet<&str> = changed
            .iter()
            .filter(|(_, bodies)| bodies.contains(body))
            .map(|(step, _)| step.as_str())
            .collect();
        // Stored geometry is complete in itself, and a removal needs nothing of the body: a body
        // that vanishes in one of them was not used by it.
        let makers: BTreeSet<&str> = touching
            .iter()
            .filter(|step| {
                rows.get(**step)
                    .is_none_or(|(feature, _, _)| match &feature.definition.operation {
                        Operation::Stored { bodies, .. } => bodies
                            .iter()
                            .flatten()
                            .any(|added| added.as_str() == body.as_str()),
                        Operation::DeleteBodies(_) => false,
                        _ => true,
                    })
            })
            .copied()
            .collect();
        let start = states
            .range(..life.first)
            .rfind(|(_, complete)| **complete)
            .map_or(0, |(at, _)| *at);
        // A Remove step: the source can keep the body in its later states.
        let removal = history.members.iter().enumerate().find_map(|(at, step)| {
            let (_, row, _) = rows.get(step.as_str())?;
            let at = at.saturating_add(1);
            // The scan of the later steps is the costly part.
            (at > start
                && removes(row).contains(&body.as_str())
                && !history
                    .members
                    .iter()
                    .skip(at)
                    .any(|step| touching.contains(step.as_str())))
            .then_some(at)
        });
        let Some(until) = removal.or_else(|| gone_after(ir, history, life, states, body, omits))
        else {
            continue;
        };

        let mut users = Vec::new();
        let ordered = histories.iter().flat_map(|other| {
            other.members.iter().enumerate().map(move |(at, step)| {
                let here = other.definition == life.scope;
                (here.then(|| at.saturating_add(1)), step)
            })
        });
        for (at, step) in ordered {
            let Some((feature, row, named)) = rows.get(step.as_str()) else {
                continue;
            };
            let stated = named.bodies.contains(body)
                || makers.contains(step.as_str())
                || named
                    .steps
                    .iter()
                    .any(|step| makers.contains(step.as_str()));
            let drawn = draws(feature);
            let reads = makers.contains(step.as_str())
                || !(places(row)
                    || row.pointer("/operation").is_some_and(crate::only_meshes)
                    || matches!(
                        feature.definition.operation,
                        Operation::Stored { .. } | Operation::DeleteBodies(_)
                    ));
            // The step a body vanishes in can have used it up without naming it.
            // A step of another timeline has no place in this one, so it can come at any time.
            let open = !drawn
                && at.map_or_else(
                    || leaves_open(row),
                    |at| {
                        at > start
                            && at <= until
                            && (at > life.last && removal.is_none() || leaves_open(row))
                    },
                );
            if reads && (stated || open) {
                users.push(User {
                    step: step.clone(),
                    stated,
                    drawn,
                });
            }
        }
        consumed.users.insert(body.clone(), users);
    }
    consumed
}

/// The first position at which the stored states show that `body` is gone for good.
fn gone_after(
    ir: &CadIr,
    history: &ScopeHistory,
    life: &Life,
    states: &BTreeMap<usize, bool>,
    body: &str,
    omits: &dyn Fn(&str) -> bool,
) -> Option<usize> {
    if states.range(life.last..).any(|(_, complete)| !complete) {
        return None;
    }
    let mut until = states
        .range(life.last.saturating_add(1)..)
        .next()
        .map(|(at, _)| *at);
    let mut ends = false;
    let scope = ir
        .design
        .scopes
        .iter()
        .find(|scope| scope.definition.as_str() == life.scope)?;
    for current in &scope.current {
        if current.bodies.iter().any(|id| id.as_str() == body) {
            return None;
        }
        let at = rank(history, &current.at).filter(|at| *at > life.last)?;
        if current.status == EvaluationStatus::Current && !omits(&life.scope) {
            ends = true;
            until = Some(until.map_or(at, |until| until.min(at)));
        }
    }
    // A design rolled back to before the removal still has the body.
    (ends || history.rolled_back.is_empty())
        .then_some(until)
        .flatten()
}

impl Consumed {
    /// Which of `candidates`, steps that changed only the bodies `changed` lists for them, no
    /// other step needs. All of those bodies have to be gone.
    pub fn spare(
        &self,
        candidates: BTreeSet<String>,
        changed: &BTreeMap<String, BTreeSet<String>>,
    ) -> Spare {
        let mut spare = candidates;
        let mut needed = BTreeMap::new();
        loop {
            let shapes = self.used_drawings(&spare);
            let found: Vec<(String, (String, bool))> = spare
                .iter()
                .filter_map(|step| {
                    let user = changed
                        .get(step)?
                        .iter()
                        .filter_map(|body| self.users.get(body))
                        .flatten()
                        .filter(|user| !spare.contains(&user.step))
                        .filter(|user| !user.drawn || shapes.contains(user.step.as_str()))
                        // A use the source states names the reason better than a possible one.
                        .min_by_key(|user| !user.stated)?;
                    Some((step.clone(), (user.step.clone(), user.stated)))
                })
                .collect();
            if found.is_empty() {
                return (spare, needed);
            }
            for (step, user) in found {
                spare.remove(&step);
                needed.insert(step, user);
            }
        }
    }

    /// The sketches and planes that a shape outside `spare` uses, directly or through others.
    fn used_drawings(&self, spare: &BTreeSet<String>) -> BTreeSet<&str> {
        let mut found = BTreeSet::new();
        let mut pending: Vec<&str> = self
            .names
            .keys()
            .filter(|step| !self.drawn.contains(*step) && !spare.contains(*step))
            .map(String::as_str)
            .collect();
        while let Some(step) = pending.pop() {
            for named in self.names.get(step).into_iter().flatten() {
                if self.drawn.contains(named) && found.insert(named.as_str()) {
                    pending.push(named);
                }
            }
        }
        found
    }

    /// The steps that made a tool a step of the part with `bodies` used up, together with that
    /// step: they give the part's shape only as a whole. `fits` says whether a step can go into
    /// the part, `settled` whether everything it changed is known. A group that reaches beyond
    /// the part, or whose use the source leaves open, is left out.
    pub fn tool_steps(
        &self,
        bodies: &BTreeSet<&str>,
        changed: &BTreeMap<String, BTreeSet<String>>,
        settled: &BTreeSet<String>,
        fits: &dyn Fn(&str) -> bool,
    ) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        let mut seen = BTreeSet::new();
        for (first, touched) in changed {
            if seen.contains(first)
                || !touched.iter().any(|body| bodies.contains(body.as_str()))
                || !touched.iter().any(|body| self.users.contains_key(body))
            {
                continue;
            }
            let mut group = BTreeSet::from([first.clone()]);
            let mut pending = vec![first.clone()];
            let mut whole = true;
            while let Some(step) = pending.pop() {
                let known = changed.get(&step).filter(|_| settled.contains(&step));
                let Some(touched) = known.filter(|_| fits(&step)) else {
                    whole = false;
                    continue;
                };
                for body in touched {
                    if bodies.contains(body.as_str()) {
                        continue;
                    }
                    let Some(users) = self.users.get(body) else {
                        whole = false;
                        continue;
                    };
                    for user in users.iter().filter(|user| !user.drawn) {
                        whole &= user.stated || group.contains(&user.step);
                        if group.insert(user.step.clone()) {
                            pending.push(user.step.clone());
                        }
                    }
                }
            }
            seen.extend(group.iter().cloned());
            if whole {
                out.extend(group);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::leaves_open;

    #[test]
    fn an_unresolved_face_or_edge_pick_leaves_its_body_open() {
        let row = |resolution: serde_json::Value| {
            json!({"operation":{"kind":"extrude","value":{"extent":{"face":{"picks":{
                "kind":"named","value":[{"resolution":resolution}]}}}}}})
        };
        assert!(leaves_open(&row(
            json!({"kind":"unresolved","reason":"not_found"})
        )));
        assert!(!leaves_open(&row(json!({"kind":"alias"}))));
    }
}
