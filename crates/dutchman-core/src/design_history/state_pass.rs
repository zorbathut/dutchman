//! The one pass over the stored states of a history.
//!
//! A state holds the whole geometry of the model at a step, so only a few are kept, and one that
//! is asked for again is composed again. Everything the projection reads from the states is
//! therefore read here, state by state in the order they build on each other, and only the
//! answers stay: the input topologies, which are part of the rows, the proofs a reader of one
//! step asks for, and the ids of the bodies each step made.

use std::collections::{BTreeMap, BTreeSet};

use cadmpeg_ir::design::evaluation::Evaluation;
use serde_json::{json, Value};

use crate::state_parts::Parts;

use super::json::{kind, payload, state_input_after, text};
use super::states::{StateIndex, Touched};
use super::{
    body, construction, consumed_picks, extent, hole, imported, loft, ops, pattern,
    pinned_selections, Plan, EXTRUDE_FACE_SELECTIONS,
};

/// What the states around one step say of it.
#[derive(Default)]
pub(super) struct Step {
    /// The final bodies that first appear after the step.
    pub final_outputs: Vec<String>,
    /// The bodies named as the step's result. Read only when `final_outputs` is empty.
    pub named_outputs: Vec<String>,
    /// The bodies the step made that only the history keeps. Read when the step has no final
    /// output, or no tool result that names its bodies.
    pub made: Vec<String>,
    /// The step may be left out, and the states before and after it are equal.
    pub unchanged: bool,
}

/// What the pass read that is not part of the plan.
pub(super) struct Answers {
    /// By member of the timeline.
    pub steps: BTreeMap<String, Step>,
    /// The result rows of the timeline.
    pub result_topologies: Vec<Value>,
    /// What each step that makes construction geometry only made.
    pub entities: BTreeMap<String, BTreeSet<String>>,
}

/// A historical position a member pins picks to.
struct Pin<'a> {
    member: usize,
    at: &'a Value,
    /// The pinned feature, when only the start and end faces of an extrude are pinned there:
    /// they add a row only where that state is the extrude's own input.
    input_only: Option<&'a str>,
}

/// One read, for the member at an index, the pin or the extent at an index, or a feature.
enum Read<'r> {
    Input(usize),
    Axis(usize),
    Pinned(usize),
    Extent(usize),
    ShellResult(usize),
    BlendResult(usize),
    Result(usize, &'r Evaluation),
    Flats(usize),
    Hole(usize),
    Moved(usize),
    MayHoldBodies(usize),
    Step(usize),
    Seeds(&'r str),
    Producer(&'r str),
    Window(&'r str),
}

/// The most features whose input state is sampled. With more, none is.
const INPUT_READERS: usize = 10_000;

/// Reads the states into `plan`, and returns what else they say of the timeline.
/// `may_be_empty` holds the members to compare the states around.
pub(super) fn read(
    plan: &mut Plan<'_>,
    index: &StateIndex<'_>,
    may_be_empty: &BTreeSet<String>,
) -> Answers {
    let members = &plan.order.members;
    // Count consumers before resolving or cloning any stored input topology.
    let mut readers: Vec<usize> = members
        .iter()
        .enumerate()
        .filter(|(_, id)| plan.reads_input_topology(id))
        .map(|(at, _)| at)
        .take(INPUT_READERS.saturating_add(1))
        .collect();
    let limit_exceeded = readers.len() > INPUT_READERS;
    let mut pins = Vec::new();
    if limit_exceeded {
        readers.clear();
    } else {
        pins = self::pins(plan);
    }
    let extents = plan.pinned_extents();
    let producers = plan.named_producers();
    let seeded = plan.seeded_by_results();
    let (construction_steps, sheets) = construction::candidates(plan);
    let construction_steps: BTreeSet<String> = construction_steps
        .into_iter()
        .chain(sheets)
        .map(str::to_owned)
        .collect();
    let windows = index.windows(&producers);
    let first_import = imported::first(plan);

    let mut reads = Vec::new();
    let mut holes = Vec::new();
    for at in readers {
        let Some(id) = members.get(at) else { continue };
        let visit = if reads_bodies_only(plan, id) {
            index.before_visit(id)
        } else {
            index.input_visit(id)
        };
        reads.push((visit, Read::Input(at)));
        if plan.has_unread_hole_targets(id) {
            // After the hole's own input row, which says whether the states are asked.
            let visit = index.input_visit(id).max(index.step_visit(id));
            holes.push((visit, Read::Hole(at)));
        }
        if operation(plan, id).and_then(kind) == Some("transform_bodies") {
            // After the move's own input row, which says whether its picks are in it.
            let visit = visit.max(index.step_visit(id));
            holes.push((visit, Read::Moved(at)));
        }
        if operation(plan, id).and_then(kind) == Some("shell") {
            reads.push((index.after_visit(id), Read::ShellResult(at)));
        }
        if operation(plan, id).is_some_and(consumed_picks::needed) {
            reads.push((index.after_visit(id), Read::BlendResult(at)));
        }
    }
    reads.extend(holes);
    if members.iter().any(|id| id.starts_with("onshape:")) {
        for (at, id) in members.iter().enumerate() {
            reads.push((index.input_visit(id), Read::Axis(at)));
        }
    }
    for (at, pin) in pins.iter().enumerate() {
        let visit = match (pin.input_only, members.get(pin.member)) {
            (Some(_), Some(id)) => index.input_visit(id),
            _ => index.pinned_visit(pin.at),
        };
        reads.push((visit, Read::Pinned(at)));
    }
    for (at, extent) in extents.iter().enumerate() {
        let visit = index.pinned_visit(extent.at);
        reads.push((visit, Read::Extent(at)));
    }
    for (at, id) in members.iter().enumerate() {
        if operation(plan, id).and_then(kind) == Some("extrude") {
            if let Some(evaluation) = index.result_evaluation(id) {
                let visit = index.result_visit(evaluation);
                reads.push((visit, Read::Result(at, evaluation)));
            }
        }
        if plan.reads_made_solid(id) {
            if let Some(evaluation) = index.result_evaluation(id) {
                reads.push((index.result_visit(evaluation), Read::Flats(at)));
            }
        }
        if plan.joins_unread_targets(id) {
            reads.push((index.nearest_visit(id), Read::MayHoldBodies(at)));
        }
        reads.push((index.step_visit(id), Read::Step(at)));
    }
    for id in &producers {
        reads.push((index.step_visit(id), Read::Producer(id)));
        reads.push((index.window_visit(&windows, id), Read::Window(id)));
    }
    for id in &seeded {
        reads.push((index.step_visit(id), Read::Seeds(id)));
    }
    // A stable sort: the samples of one state follow each other, so it is sampled once.
    reads.sort_by_key(|(visit, _)| *visit);

    // The rows hold each distinct sampled entry once.
    let mut parts = Parts::default();
    let mut inputs: BTreeMap<usize, Value> = BTreeMap::new();
    let mut axis_states = BTreeMap::new();
    let mut pinned: BTreeMap<usize, Value> = BTreeMap::new();
    let mut extent_faces = BTreeMap::new();
    let mut shell_results = BTreeMap::new();
    let mut blend_results = BTreeMap::new();
    let mut corner_changes = BTreeSet::new();
    let mut result_samples = BTreeMap::new();
    let mut result_bodies: BTreeMap<usize, Vec<String>> = BTreeMap::new();
    let mut steps = BTreeMap::new();
    let mut stored_inputs = BTreeSet::new();
    let mut proven_joins = BTreeMap::new();
    let mut removed_bodies = BTreeMap::new();
    let mut touched_bodies = BTreeMap::new();
    let mut hole_targets = BTreeMap::new();
    let mut hole_changes = BTreeMap::new();
    let mut hole_wires = BTreeMap::new();
    let mut seed_solids = BTreeMap::new();
    let mut made_flats = BTreeMap::new();
    let mut entities = BTreeMap::new();
    let mut target_producers = BTreeMap::new();
    let mut target_windows = BTreeMap::new();
    let mut step_changes = BTreeMap::new();
    let mut datum_inputs = BTreeSet::new();
    let mut imports = imported::Answers::default();
    for (_, read) in reads {
        match read {
            Read::Input(at) => {
                let Some(id) = members.get(at) else { continue };
                if let Some(mut input) = input(plan, index, id) {
                    // A pattern's row lists no more than its bodies, or stays whole.
                    if operation(plan, id).and_then(kind) != Some("pattern") {
                        parts.share(&mut input);
                    }
                    inputs.insert(at, input);
                }
            }
            Read::Axis(at) => {
                if let Some(state) = members
                    .get(at)
                    .and_then(|id| index.input_topology(id).or_else(|| empty_input(index, id)))
                {
                    axis_states.insert(at, state);
                }
            }
            Read::Pinned(at) => {
                let Some(pin) = pins.get(at) else { continue };
                let own = inputs.get(&pin.member).and_then(state_input_after);
                if pin.input_only.is_some() && pin.input_only != own {
                    continue;
                }
                if let Some(mut input) = members
                    .get(pin.member)
                    .and_then(|id| index.pinned_input_topology(id, pin.at))
                {
                    parts.share(&mut input);
                    pinned.insert(at, input);
                }
            }
            Read::Extent(at) => {
                if let Some(faces) = extents.get(at).and_then(|extent| {
                    index.pinned_faces(&extent.feature, extent.at, &extent.faces)
                }) {
                    extent_faces.insert(at, faces);
                }
            }
            Read::ShellResult(at) => {
                if let Some(mut result) = members.get(at).and_then(|id| index.shell_result(id)) {
                    parts.share(&mut result);
                    shell_results.insert(at, result);
                }
            }
            Read::BlendResult(at) => {
                let proven = members.get(at).filter(|id| !index.rests_on_assumed(id));
                if let Some(mut result) = proven.and_then(|id| index.blend_result(id)) {
                    parts.share(&mut result);
                    blend_results.insert(at, result);
                }
            }
            Read::Result(at, evaluation) => {
                if let Some(mut sample) = members
                    .get(at)
                    .and_then(|id| index.result_topology_of(id, evaluation))
                {
                    parts.share(&mut sample);
                    result_samples.insert(at, sample);
                }
            }
            Read::Flats(at) => {
                let Some(id) = members.get(at) else { continue };
                let flats = if operation(plan, id).is_some_and(loft::joins) {
                    // New faces are told from old ones by comparing the two sides.
                    (!index.rests_on_assumed(id))
                        .then(|| index.joined_flats(id))
                        .flatten()
                } else {
                    index.new_solid_flats(id)
                };
                if let Some(flats) = flats {
                    made_flats.insert(id.clone(), flats);
                }
            }
            Read::Hole(at) => {
                let Some(id) = members.get(at) else { continue };
                let Some(bodies) = inputs
                    .get(&at)
                    .and_then(|state| state.get("bodies"))
                    .and_then(Value::as_array)
                    .filter(|bodies| bodies.len() > 1)
                else {
                    continue;
                };
                let wires = index.input_wires(id);
                let several =
                    hole::drillable(bodies, Some(&wires)).is_none_or(|held| held.len() > 1);
                if hole::omits(bodies) || (several && index.omits_bodies(id)) {
                    hole_changes.insert(id.clone(), index.hole_change(id));
                } else if several {
                    hole_targets.insert(id.clone(), index.unique_hole_target(id));
                }
                if !wires.is_empty() {
                    hole_wires.insert(id.clone(), wires);
                }
            }
            Read::Moved(at) => {
                let Some((id, input)) = members.get(at).zip(inputs.get(&at)) else {
                    continue;
                };
                let Some(step) =
                    operation(plan, id).filter(|step| super::body::needs_states(step, input))
                else {
                    continue;
                };
                touched_bodies.insert(id.clone(), moved_bodies(index, id, step));
            }
            Read::Seeds(id) => {
                if let Some(solids) = index.solids_around(id) {
                    seed_solids.insert(id.to_owned(), solids);
                }
            }
            Read::MayHoldBodies(at) => {
                // Read from the states themselves: a state too large to sample has no
                // topology row, and still holds its bodies.
                if let Some(id) = members.get(at).filter(|id| index.input_may_hold_bodies(id)) {
                    stored_inputs.insert(id.clone());
                }
            }
            Read::Producer(id) => {
                if let Some(bodies) = index.new_bodies(id) {
                    target_producers.insert(id.to_owned(), bodies);
                }
            }
            Read::Window(id) => {
                if let Some(window) = index.body_window(&windows, id) {
                    target_windows.insert(id.to_owned(), window);
                }
            }
            Read::Step(at) => {
                let Some(id) = members.get(at) else { continue };
                if links_a_datum(plan, id) && index.has_current_input(id) {
                    datum_inputs.insert(id.clone());
                }
                if plan.reads_join_proof(id) {
                    if let Some(body) = index.unique_join(id) {
                        proven_joins.insert(id.clone(), body);
                    }
                }
                if operation(plan, id).is_some_and(super::body::removes_an_unread_body) {
                    if let Some(bodies) = index.removed_bodies(id) {
                        removed_bodies.insert(id.clone(), bodies);
                    }
                }
                if operation(plan, id).is_some_and(super::body::reads_touched_bodies) {
                    let touched = if index.rests_on_assumed(id) {
                        Err("a body in the stored states around it is only assumed there".into())
                    } else {
                        index.touched_bodies(id)
                    };
                    touched_bodies.insert(id.clone(), touched);
                }
                if changes_a_corner(plan, id) && index.changes_topology(id) {
                    corner_changes.insert(at);
                }
                if construction_steps.contains(id) {
                    entities.insert(id.clone(), index.entities_made_by(id));
                }
                if first_import.is_some_and(|first| at >= first) {
                    imports.read(plan, index, id);
                }
                // Read here, while the states are at hand. Whether the producer it names made
                // several bodies is only known once every producer is read.
                if plan.named_targets(id).next().is_some() {
                    step_changes.insert(id.clone(), index.changed_bodies(id));
                }
                let (step, bodies) = step(index, id, may_be_empty.contains(id));
                result_bodies.insert(at, bodies);
                steps.insert(id.clone(), step);
            }
        }
    }
    for (at, input) in &mut inputs {
        let Some(fields) = input.as_object_mut() else {
            continue;
        };
        if let Some(result) = shell_results.remove(at) {
            fields.insert("shell_result".into(), result);
        }
        if let Some(result) = blend_results.remove(at) {
            fields.insert(consumed_picks::RESULT.into(), result);
        }
        if corner_changes.contains(at) {
            fields.insert("corner_changes".into(), json!(true));
        }
    }
    let axis_states: Vec<Value> = axis_states.into_values().collect();
    let pinned_rows = pinned_rows(plan, &pins, &inputs, pinned);

    plan.input_topology_limit_exceeded = limit_exceeded;
    collect_producers(plan, &axis_states);
    drop(axis_states);
    let mut result_topologies: Vec<Value> = plan
        .order
        .members
        .iter()
        .enumerate()
        .filter_map(|(at, id)| {
            let mut bodies = result_bodies.remove(&at).unwrap_or_default();
            if bodies.is_empty() {
                bodies.extend(
                    plan.creation_producers
                        .iter()
                        .filter(|(_, producer)| *producer == id)
                        .map(|(body, _)| body.clone()),
                );
            }
            if let Some(step) = steps
                .get(id)
                .filter(|_| bodies.is_empty() && id.starts_with("onshape:"))
            {
                bodies.clone_from(if step.final_outputs.is_empty() {
                    &step.named_outputs
                } else {
                    &step.final_outputs
                });
            }
            bodies.sort();
            bodies.dedup();
            result_row(id, &bodies, result_samples.remove(&at))
        })
        .collect();
    // The rows keep the order of the timeline, the pinned states after the implicit ones.
    plan.input_topologies = inputs.into_values().chain(pinned_rows).collect();
    // The entries were met in the order of the states.
    parts.follow(
        plan.input_topologies
            .iter_mut()
            .chain(&mut result_topologies),
    );
    plan.parts = parts;
    for (row, state) in plan.input_topologies.iter().enumerate() {
        if let Some(feature) = text(state, "input_of") {
            plan.input_topologies_by_feature
                .entry(feature.to_owned())
                .or_default()
                .push(row);
        }
    }
    plan.stored_inputs = stored_inputs;
    plan.proven_joins = proven_joins;
    plan.removed_bodies = removed_bodies;
    plan.touched_bodies = touched_bodies;
    plan.hole_targets = hole_targets;
    plan.hole_changes = hole_changes;
    plan.hole_wires = hole_wires;
    plan.seed_solids = seed_solids;
    plan.made_flats = made_flats;
    plan.target_producers = target_producers;
    plan.target_windows = target_windows;
    plan.datum_inputs = datum_inputs;
    step_changes.retain(|id, _| plan.targets_one_of_several(id));
    plan.step_changes = step_changes;
    plan.collect_pinned_faces(&extents, extent_faces);
    imported::prepare(plan, index.document(), &imports);
    index.release_states();
    Answers {
        steps,
        result_topologies,
        entities,
    }
}

/// Keeps which step made each body of `states`, the inputs of all steps, and which body the
/// axis of each step belongs to.
fn collect_producers(plan: &mut Plan<'_>, states: &[Value]) {
    if states.is_empty() {
        return;
    }
    let bodies: BTreeSet<&str> = states
        .iter()
        .filter_map(|state| state.get("bodies").and_then(Value::as_array))
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    for body in bodies {
        if let Some(producer) = body::body_creation_producer(body, plan, states) {
            plan.creation_proofs.insert(body.to_owned());
            plan.creation_producers.insert(body.to_owned(), producer);
        }
    }
    let axes: Vec<_> = plan
        .order
        .members
        .iter()
        .filter_map(|id| Some((id.clone(), ops::input_axis_producer(id, plan, states)?)))
        .collect();
    plan.axis_producers.extend(axes);
}

fn operation<'a>(plan: &Plan<'a>, id: &str) -> Option<&'a Value> {
    plan.features
        .get(id)
        .and_then(|feature| feature.pointer("/definition/operation"))
}

/// The bodies the stored states show moved by `id`, as `step` states it.
fn moved_bodies(index: &StateIndex<'_>, id: &str, step: &Value) -> Result<Touched, String> {
    if index.rests_on_assumed(id) {
        return Err("a body in the stored states around it is only assumed there".into());
    }
    let motion = super::body::stated_motion(step)?;
    let touched = index.touched_bodies(id)?;
    index.shows_motion(id, &touched, &motion)?;
    Ok(touched)
}

fn links_a_datum(plan: &Plan<'_>, id: &str) -> bool {
    operation(plan, id).is_some_and(|operation| operation.pointer("/value/link").is_some())
}

/// Whether the feature picks bodies of its input state, and no faces or edges.
fn reads_bodies_only(plan: &Plan<'_>, id: &str) -> bool {
    // Only a mirror whose plane is a picked face, and a run or axis against its picked
    // reference, read the shape of what is picked.
    operation(plan, id).is_some_and(|operation| {
        kind(operation) == Some("pattern")
            && !pattern::mirrors_across_a_pick(operation)
            && !pattern::reverses_a_pick(operation, id)
    })
}

/// The input state of `id` when it holds no body: that proves that nothing precedes the feature.
fn empty_input(index: &StateIndex<'_>, id: &str) -> Option<Value> {
    index.input_bodies(id).filter(|state| {
        state
            .get("bodies")
            .and_then(Value::as_array)
            .is_some_and(Vec::is_empty)
    })
}

fn changes_a_corner(plan: &Plan<'_>, id: &str) -> bool {
    operation(plan, id)
        .and_then(|operation| operation.pointer("/value/kind/kind"))
        .and_then(Value::as_str)
        == Some("unchanged_corner")
}

/// The faces and edges a pick can only name in the state just before its feature.
fn input(plan: &Plan<'_>, index: &StateIndex<'_>, id: &str) -> Option<Value> {
    if reads_bodies_only(plan, id) {
        return index.input_bodies(id);
    }
    let topology = index
        .input_topology(id)
        .or_else(|| {
            operation(plan, id)
                .and_then(kind)
                .filter(|kind| matches!(*kind, "pattern" | "transform_bodies" | "delete_bodies"))
                .and_then(|kind| {
                    // A move of whole bodies needs none of their faces or edges.
                    if kind == "transform_bodies" {
                        index.moved_input(id)
                    } else {
                        index.input_bodies(id)
                    }
                })
        })
        .or_else(|| empty_input(index, id))?;
    if let Some(operation) =
        operation(plan, id).filter(|operation| kind(operation) == Some("thread"))
    {
        // A nearby base snapshot is not the thread's captured input
        // face. Keep only states containing the selected identity.
        let picks = operation.pointer("/value/face/picks/value")?.as_array()?;
        let [pick] = picks.as_slice() else {
            return None;
        };
        let resolved = pick.get("resolved")?.as_array()?;
        let [face] = resolved.as_slice() else {
            return None;
        };
        if kind(face) != Some("face")
            || !topology
                .get("faces")?
                .as_array()?
                .contains(face.get("value")?)
        {
            return None;
        }
    }
    Some(topology)
}

/// The historical positions picks are pinned to, each once for a feature: those of the blends,
/// then those of the extent and face selections of other features. They are kept separate from
/// the implicit input so a missing pin cannot use a nearby state.
fn pins<'a>(plan: &Plan<'a>) -> Vec<Pin<'a>> {
    let mut pins = Vec::new();
    for (member, id) in plan.order.members.iter().enumerate() {
        let Some(operation) = operation(plan, id)
            .filter(|operation| matches!(kind(operation), Some("fillet" | "chamfer")))
        else {
            continue;
        };
        let mut own: Vec<&Value> = Vec::new();
        for key in ["sets", "groups"] {
            for group in payload(operation)
                .get(key)
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .take(256)
            {
                if let Some(at) = group
                    .pointer("/edges/at")
                    .filter(|at| kind(at) == Some("pinned"))
                {
                    if !own.contains(&at) {
                        own.push(at);
                    }
                }
            }
        }
        pins.extend(own.into_iter().map(|at| Pin {
            member,
            at,
            input_only: None,
        }));
    }
    for (member, id) in plan.order.members.iter().enumerate() {
        let Some(operation) = operation(plan, id)
            .filter(|operation| !matches!(kind(operation), Some("fillet" | "chamfer")))
        else {
            continue;
        };
        let limits = pinned_limits(operation);
        let (mut own, mut other) = (Vec::new(), Vec::new());
        pinned_selections(payload(operation), &[], 0, &mut own);
        pinned_selections(payload(operation), &limits, 0, &mut other);
        pins.extend(own.into_iter().map(|at| {
            Pin {
                member,
                at,
                input_only: limits
                    .iter()
                    .copied()
                    .filter(|_| !other.contains(&at))
                    .find(|limit| limit.get("at") == Some(at))
                    .and_then(extent::pinned_after),
            }
        }));
    }
    pins
}

/// The start and end faces of an extrude that are picked in the state after another feature.
fn pinned_limits(operation: &Value) -> Vec<&Value> {
    EXTRUDE_FACE_SELECTIONS
        .iter()
        .filter(|_| kind(operation) == Some("extrude"))
        .filter_map(|pointer| operation.pointer(pointer))
        .filter(|selection| extent::pinned_after(selection).is_some())
        .collect()
}

/// The rows of `read`, the states of `pins`, in the order the operations name them. An
/// extrude's start and end faces pinned away from its input are proofs only, which
/// [`Plan::collect_pinned_faces`] keeps: they add no row.
fn pinned_rows(
    plan: &Plan<'_>,
    pins: &[Pin<'_>],
    inputs: &BTreeMap<usize, Value>,
    mut read: BTreeMap<usize, Value>,
) -> Vec<Value> {
    let mut rows: Vec<Value> = Vec::new();
    let mut next = 0_usize;
    while let Some(first) = pins.get(next) {
        let own: Vec<(usize, &Pin<'_>)> = pins
            .iter()
            .enumerate()
            .skip(next)
            .take_while(|(_, pin)| pin.member == first.member)
            .collect();
        next = next.saturating_add(own.len());
        let limits = plan
            .order
            .members
            .get(first.member)
            .and_then(|id| operation(plan, id))
            .map(|operation| (operation, pinned_limits(operation)))
            .filter(|(_, limits)| !limits.is_empty());
        let mut order: Vec<usize> = own.iter().map(|(at, _)| *at).collect();
        if let Some((operation, mut proofs)) = limits {
            let input = inputs.get(&first.member).and_then(state_input_after);
            proofs.retain(|selection| extent::pinned_after(selection) != input);
            let mut named = Vec::new();
            pinned_selections(payload(operation), &proofs, 0, &mut named);
            order = named
                .into_iter()
                .filter_map(|at| own.iter().find(|(_, pin)| pin.at == at))
                .map(|(at, _)| *at)
                .collect();
        }
        for row in order.into_iter().filter_map(|at| read.remove(&at)) {
            if !rows.contains(&row) {
                rows.push(row);
            }
        }
    }
    rows
}

/// What the states say of the step `id`, and the bodies of its result.
fn step(index: &StateIndex<'_>, id: &str, may_be_empty: bool) -> (Step, Vec<String>) {
    let unchanged = may_be_empty && index.unchanged(id);
    let final_outputs = index.final_outputs(id);
    let named_outputs = if final_outputs.is_empty() {
        index.named_outputs(id)
    } else {
        Vec::new()
    };
    // An explicit tool result names this feature's result independently of the
    // model checkpoint, which may contain unrelated or later sampled bodies.
    let identities = index.identity_results(id);
    let made: Vec<String> = if identities.is_empty() || final_outputs.is_empty() {
        index.made_by(id).into_iter().map(|body| body.id).collect()
    } else {
        Vec::new()
    };
    let bodies = if identities.is_empty() {
        made.clone()
    } else {
        identities
    };
    let step = Step {
        final_outputs,
        named_outputs,
        made,
        unchanged,
    };
    (step, bodies)
}

/// The result row of the feature `id`: `sample` when its end state was sampled, else the
/// identities of its bodies alone. Tool identities stay independent of the sampled model state.
fn result_row(id: &str, bodies: &[String], sample: Option<Value>) -> Option<Value> {
    let members: Vec<Value> = bodies
        .iter()
        .map(|body| json!({"kind":"body","id":body}))
        .collect();
    if let Some(mut topology) = sample {
        topology
            .as_object_mut()?
            .insert("members".into(), json!(members));
        return Some(topology);
    }
    (!members.is_empty())
        .then(|| json!({"id":format!("design-result:{id}"),"output_of":id,"members":members}))
}
