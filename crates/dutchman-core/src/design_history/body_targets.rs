//! Boolean targets that a design names by the step that made each body.
//!
//! A reader of a file without stored bodies between the steps can still state which bodies a
//! step changes: the body that step A made, and the body that step B made. This module follows
//! the bodies through the timeline and compares each such list with the bodies that exist
//! before the step. A list of all of them is the same as no list. A shorter list is written as
//! a list of bodies where SolidCraft takes one. A body whose history the design does not state
//! stops the history at the step that names it, with the reason.

use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet};

use serde_json::{json, Value};

use super::json::{kind, payload, text};
use super::{suppressed, timeline, Plan};

/// The name of the body of a step in the result rows made here. The design states no identity
/// for it but the step.
const MADE_BODY: &str = "made-body";

/// Marks a result row that states only that the step makes the body a later step names.
const NAMED_BY_TARGET: &str = "named_by_target";

/// What the targets of a design's steps resolve to.
#[derive(Default)]
pub(super) struct BodyTargets {
    /// The steps whose list names every body before them.
    whole: BTreeSet<String>,
    /// The steps that change only some bodies, with the steps that made those bodies.
    some: BTreeMap<String, Vec<String>>,
    /// The steps that made a body a resolved list names.
    makers: BTreeSet<String>,
    /// The steps whose target body has copies that a pattern made.
    copied: BTreeSet<String>,
    /// Why each other step with such a list stops the history.
    refusals: BTreeMap<String, String>,
}

/// One body, or several that later steps joined.
struct Body {
    /// The steps that made it.
    makers: BTreeSet<String>,
    /// Several bodies became this one, so its name after the join is not known.
    joined: bool,
    /// A pattern or a mirror repeated its material. The copies count as this body.
    copied: bool,
}

/// The bodies of one component at a point of the timeline.
#[derive(Default)]
struct Bodies {
    bodies: Vec<Body>,
    /// The first step whose effect on the bodies the design does not state.
    unknown: Option<String>,
    /// For each earlier step, the makers of the bodies it added material to. Empty for a step
    /// that changes a body in place.
    material: BTreeMap<String, BTreeSet<String>>,
}

/// What a step does to the bodies before it.
enum Effect {
    /// It builds no solid.
    None,
    /// It changes bodies in place, and a copy of it does too.
    InPlace,
    /// It makes a body of its own.
    Makes,
    /// It adds material to bodies.
    Joins,
    /// It repeats these steps.
    Repeats(Vec<String>),
    /// The design does not state it.
    Unknown,
}

/// The place of the target list in an operation.
fn targets_path(operation: &Value) -> Option<&'static str> {
    match kind(operation)? {
        "hole" => Some("/value/targets"),
        "extrude" | "revolve" | "sweep" | "helical_sweep" | "loft" => {
            Some("/value/output/boolean/targets")
        }
        _ => None,
    }
}

/// The steps that made the bodies a target list names, when every pick names a body only by
/// the step that made it.
fn makers_of(targets: &Value) -> Option<Vec<String>> {
    let only = |value: &Value, keys: &[&str]| {
        value.as_object().is_some_and(|fields| {
            fields
                .iter()
                .all(|(key, value)| value.is_null() || keys.contains(&key.as_str()))
        })
    };
    if kind(targets) != Some("selected")
        || !only(targets, &["kind", "at", "picks"])
        || targets.get("at") != Some(&json!({"kind": "input"}))
        || targets.get("picks").and_then(kind) != Some("named")
    {
        return None;
    }
    let picks = payload(targets.get("picks")?).as_array()?;
    if picks.is_empty() || picks.len() > 10_000 {
        return None;
    }
    picks
        .iter()
        .map(|pick| {
            let target = pick.get("target")?;
            let name = target.get("value").filter(|_| {
                only(pick, &["target"])
                    && kind(target) == Some("entity")
                    && target.pointer("/value/kind").and_then(Value::as_str) == Some("generated")
            })?;
            let body = payload(name);
            (kind(body) == Some("body") && only(body, &["kind", "feature"]))
                .then(|| text(body, "feature").map(str::to_owned))?
        })
        .collect()
}

/// The steps a pattern repeats, when it names whole steps.
pub(super) fn seeds(operation: &Value) -> Option<Vec<String>> {
    let seeds = operation.pointer("/value/seeds")?;
    if kind(seeds) != Some("features") {
        return None;
    }
    let picks = seeds.pointer("/features/picks")?;
    if kind(picks) != Some("named") {
        return None;
    }
    let picks = payload(picks)
        .as_array()
        .filter(|picks| !picks.is_empty())?;
    picks
        .iter()
        .map(|pick| {
            let target = pick.get("target")?;
            (kind(target) == Some("feature_result"))
                .then(|| payload(target).as_str().map(str::to_owned))?
        })
        .collect()
}

/// What `feature` does to the bodies. `named` holds the steps that some target list names as
/// the maker of a body, which states the effect of a step that is otherwise not read.
fn effect(id: &str, feature: &Value, named: &BTreeSet<String>) -> Effect {
    let Some(operation) = feature.pointer("/definition/operation") else {
        return Effect::Unknown;
    };
    if timeline::independent_group_feature(feature) {
        return Effect::None;
    }
    let unread = if named.contains(id) {
        Effect::Makes
    } else {
        Effect::Unknown
    };
    match kind(operation) {
        Some("datum" | "joint" | "rigid_group") => Effect::None,
        Some("hole" | "thread" | "fillet" | "chamfer" | "shell" | "draft") => Effect::InPlace,
        Some("pattern") => seeds(operation).map_or(Effect::Unknown, Effect::Repeats),
        Some("extrude" | "revolve" | "sweep" | "helical_sweep" | "loft") => {
            let output = operation.pointer("/value/output").unwrap_or(&Value::Null);
            if output.get("body").and_then(kind) == Some("sheet") {
                return unread;
            }
            let boolean = output.get("boolean").unwrap_or(&Value::Null);
            match (kind(boolean), boolean.get("op").and_then(kind)) {
                (Some("new_body"), _) => Effect::Makes,
                (Some("apply"), Some("join")) => Effect::Joins,
                (Some("apply"), Some("cut" | "intersect")) => Effect::InPlace,
                _ => unread,
            }
        }
        _ => unread,
    }
}

impl Bodies {
    /// The positions of the bodies that `makers` made.
    fn find(&self, makers: &[String]) -> Result<BTreeSet<usize>, String> {
        if let Some(step) = &self.unknown {
            return Err(format!(
                "its target bodies can't be followed yet: the design does not state what the earlier step \"{step}\" does to them"
            ));
        }
        makers
            .iter()
            .map(|maker| {
                self.bodies
                    .iter()
                    .position(|body| body.makers.contains(maker))
                    .ok_or_else(|| {
                        "it targets the body of a step that makes no body before it, which is not supported yet"
                            .to_owned()
                    })
            })
            .collect()
    }

    fn make(&mut self, id: &str) {
        let makers = BTreeSet::from([id.to_owned()]);
        self.material.insert(id.to_owned(), makers.clone());
        self.bodies.push(Body {
            makers,
            joined: false,
            copied: false,
        });
    }

    /// Makes one body of those at `positions`, with the material that the step `id` adds.
    fn join(&mut self, id: &str, positions: &BTreeSet<usize>) {
        let mut one = Body {
            makers: BTreeSet::new(),
            joined: positions.len() > 1,
            copied: false,
        };
        let mut rest = Vec::with_capacity(self.bodies.len());
        for (at, body) in std::mem::take(&mut self.bodies).into_iter().enumerate() {
            if positions.contains(&at) {
                one.makers.extend(body.makers);
                one.joined |= body.joined;
                one.copied |= body.copied;
            } else {
                rest.push(body);
            }
        }
        self.material.insert(id.to_owned(), one.makers.clone());
        rest.push(one);
        self.bodies = rest;
    }

    /// Repeats the steps `seeds`: a copy of added material counts as the body of its seed.
    fn repeat(&mut self, id: &str, seeds: &[String]) -> bool {
        let mut makers = BTreeSet::new();
        for seed in seeds {
            let Some(material) = self.material.get(seed) else {
                return false;
            };
            makers.extend(material.iter().cloned());
        }
        for body in &mut self.bodies {
            body.copied |= !body.makers.is_disjoint(&makers);
        }
        self.material.insert(id.to_owned(), makers);
        true
    }
}

/// Follows the bodies of the timeline and resolves each target list that names bodies by the
/// steps that made them.
fn find(plan: &Plan) -> BodyTargets {
    let mut lists: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    let active = |id: &String| {
        !plan.constructions.contains(id)
            && !plan.order.rolled_back.contains(id)
            && plan
                .features
                .get(id)
                .is_some_and(|feature| !matches!(suppressed(feature), Ok(Some(true))))
    };
    for id in plan.order.members.iter().filter(|id| active(id)) {
        let list = plan
            .features
            .get(id)
            .and_then(|feature| feature.pointer("/definition/operation"))
            .and_then(|operation| operation.pointer(targets_path(operation)?))
            .and_then(makers_of);
        if let Some(makers) = list {
            lists.insert(id, makers);
        }
    }
    let mut found = BodyTargets::default();
    if lists.is_empty() {
        return found;
    }
    let named: BTreeSet<String> = lists.values().flatten().cloned().collect();
    let mut components: BTreeMap<Option<&str>, Bodies> = BTreeMap::new();
    for id in plan.order.members.iter().filter(|id| active(id)) {
        let Some(feature) = plan.features.get(id) else {
            continue;
        };
        let owner = plan.owners.get(id).and_then(Option::as_deref);
        let bodies = components.entry(owner).or_default();
        let targets = lists.get(id.as_str()).map(|makers| {
            let positions = bodies.find(makers);
            // A step with a stored input body is resolved from that body.
            let stored = plan
                .input_topologies
                .iter()
                .any(|state| text(state, "input_of") == Some(id.as_str()));
            if !stored {
                found.resolve(id, makers, &positions, bodies);
            }
            positions.ok()
        });
        let known = match effect(id, feature, &named) {
            Effect::None => true,
            Effect::InPlace => {
                bodies.material.insert(id.clone(), BTreeSet::new());
                true
            }
            Effect::Makes => {
                bodies.make(id);
                true
            }
            Effect::Repeats(seeds) => bodies.repeat(id, &seeds),
            Effect::Joins if bodies.bodies.is_empty() => {
                bodies.make(id);
                true
            }
            Effect::Joins => {
                let every = || (0..bodies.bodies.len()).collect::<BTreeSet<_>>();
                let positions = match targets {
                    Some(positions) => positions,
                    None => {
                        let list =
                            feature.pointer("/definition/operation/value/output/boolean/targets");
                        // Without a readable list, only one body leaves no choice.
                        (bodies.bodies.len() == 1
                            || list.is_none_or(|list| kind(list) == Some("all")))
                        .then(every)
                    }
                };
                positions.is_some_and(|positions| {
                    bodies.join(id, &positions);
                    true
                })
            }
            Effect::Unknown => false,
        };
        if !known && bodies.unknown.is_none() {
            bodies.unknown = Some(text(feature, "name").unwrap_or(id).to_owned());
        }
    }
    found
}

impl BodyTargets {
    fn resolve(
        &mut self,
        id: &str,
        makers: &[String],
        positions: &Result<BTreeSet<usize>, String>,
        bodies: &Bodies,
    ) {
        let positions = match positions {
            Ok(positions) => positions,
            Err(reason) => {
                self.refusals.insert(id.to_owned(), reason.clone());
                return;
            }
        };
        let chosen: Vec<&Body> = positions
            .iter()
            .filter_map(|at| bodies.bodies.get(*at))
            .collect();
        let copied = chosen.iter().any(|body| body.copied);
        if positions.len() == bodies.bodies.len() {
            self.whole.insert(id.to_owned());
        } else if chosen.iter().any(|body| body.joined) {
            self.refusals.insert(
                id.to_owned(),
                "it changes only some of the bodies before it, and one of those was joined from several bodies; choosing it by name is not supported yet".to_owned(),
            );
            return;
        } else if copied {
            self.refusals.insert(
                id.to_owned(),
                "it changes only some of the bodies before it, and a pattern or mirror repeats one of those; choosing its copies by name is not supported yet".to_owned(),
            );
            return;
        } else {
            self.some.insert(id.to_owned(), makers.to_vec());
        }
        if copied {
            self.copied.insert(id.to_owned());
        }
        self.makers.extend(makers.iter().cloned());
    }

    /// Whether the target body of the step has copies that a pattern or mirror made.
    pub(super) fn counts_copies(&self, id: &str) -> bool {
        self.copied.contains(id)
    }

    /// A result row for each step that made a named body and has no stored result, so the
    /// writer can give that body a name.
    pub(super) fn results(&self, known: &[Value]) -> Vec<Value> {
        self.makers
            .iter()
            .filter(|id| {
                !known
                    .iter()
                    .any(|row| text(row, "output_of") == Some(id.as_str()))
            })
            .map(|id| {
                json!({"id": format!("design-result:{id}"), "output_of": id,
                    (NAMED_BY_TARGET): true, "members": [{"kind": "body", "id": MADE_BODY}]})
            })
            .collect()
    }

    /// Adds the list of target bodies to the projected row of a step that changes only some.
    pub(super) fn restrict(
        &self,
        id: &str,
        built: super::ops::Projection,
        results: &[Value],
    ) -> super::ops::Projection {
        let Some(makers) = self.some.get(id) else {
            // A list of every body is written as all bodies. The writer must not read the
            // names from the design record again.
            if self.whole.contains(id) {
                return built.map(|(mut row, dependencies)| {
                    mark_every_body(&mut row);
                    (row, dependencies)
                });
            }
            return built;
        };
        let (mut row, mut dependencies) = built?;
        let key = match kind(&row) {
            Some("extrude") => "scoped_targets",
            Some("sweep" | "loft") => "targets",
            _ => {
                return Err("it changes only some of the bodies before it, which is supported only for extrudes, sweeps, and lofts yet".to_owned())
            }
        };
        let bodies = makers
            .iter()
            .map(|maker| {
                let mut members = results
                    .iter()
                    .filter(|row| text(row, "output_of") == Some(maker.as_str()))
                    .filter_map(|row| row.get("members").and_then(Value::as_array))
                    .flatten()
                    .filter_map(|member| text(member, "id"));
                match (members.next(), members.next()) {
                    (Some(local), None) => Ok(json!({"feature": maker, "local_id": local})),
                    _ => Err("one of its target bodies was made together with others; choosing it is not supported yet".to_owned()),
                }
            })
            .collect::<Result<Vec<_>, _>>()?;
        let targets = json!({"kind": "generated", "value": {"bodies": bodies}});
        let value = row
            .get_mut("value")
            .and_then(Value::as_object_mut)
            .ok_or("its row is malformed")?;
        for sweep in value
            .get_mut("additional_sweeps")
            .and_then(Value::as_array_mut)
            .into_iter()
            .flatten()
        {
            sweep
                .get_mut("value")
                .and_then(Value::as_object_mut)
                .ok_or("its row is malformed")?
                .insert(key.to_owned(), targets.clone());
        }
        value.insert(key.to_owned(), targets);
        for maker in makers {
            if !dependencies.contains(maker) {
                dependencies.push(maker.clone());
            }
        }
        Ok((row, dependencies))
    }
}

/// Marks each sweep of an extrude row as changing every body before it.
fn mark_every_body(row: &mut Value) {
    if kind(row) != Some("extrude") {
        return;
    }
    let Some(value) = row.get_mut("value").and_then(Value::as_object_mut) else {
        return;
    };
    for sweep in value
        .get_mut("additional_sweeps")
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
    {
        if let Some(fields) = sweep.get_mut("value").and_then(Value::as_object_mut) {
            fields.insert("every_input_body".to_owned(), json!(true));
        }
    }
    value.insert("every_input_body".to_owned(), json!(true));
}

/// Resolves the target lists of `plan`: a resolved list is written as "all bodies", and the
/// steps that change fewer keep theirs in the result. The others stop the history.
pub(super) fn settle<'a>(
    plan: &mut Plan<'a>,
    rewritten: &'a OnceCell<BTreeMap<String, Value>>,
) -> BodyTargets {
    let mut found = find(plan);
    let mut records = BTreeMap::new();
    for id in found.whole.iter().chain(found.some.keys()) {
        let Some(mut record) = plan.features.get(id).map(|feature| Value::clone(feature)) else {
            continue;
        };
        let Some(operation) = record.pointer_mut("/definition/operation") else {
            continue;
        };
        let Some(path) = targets_path(operation) else {
            continue;
        };
        if let Some(targets) = operation.pointer_mut(path) {
            *targets = json!({"kind": "all"});
            records.insert(id.clone(), record);
        }
    }
    for (id, record) in rewritten.get_or_init(|| records) {
        plan.features.insert(id.clone(), record);
    }
    for (id, reason) in std::mem::take(&mut found.refusals) {
        plan.order.refusals.entry(id).or_insert(reason);
    }
    found
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests;
