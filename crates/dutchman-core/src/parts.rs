//! The parts of a decoded design, numbered, so one can be looked at, converted or reported on
//! alone.
//!
//! A design that places components is read as an [`Assembly`] of part models; a sub-assembly
//! is a part whose model holds an assembly of its own. Every part gets a number, counted from
//! 1 in the order [`catalog`] lists them: a part, then (when it is a sub-assembly) the parts
//! inside it, then the next part beside it. The number depends only on the design's
//! structure, so it is the same on every run and every machine, and it says nothing about
//! the part: it is what `dutchman diagnose` reports and `dutchman convert --part` takes.
//!
//! A design that places no components is one part, number 1.
//!
//! A part's history can be cut short too: [`stop_at_feature`] keeps its first N features and
//! leaves its stored shape alone, so writing it again tries the history up to feature N. N
//! counts the features in timeline order, leaving out those the source suppresses
//! ([`history_length`] says how many there are). A later spreadsheet stays too when a kept
//! dimension reads one of its cells: it shapes nothing.
//!
//! Part names are private. [`PartInfo::name`] is for the key that stays on the user's
//! machine, never for anything shared.

use cadmpeg_ir::design::edit::EditError;
use cadmpeg_ir::design::evaluation::{EvaluationStatus, StateBase, StateContent, StateDelta};
use cadmpeg_ir::design::feature::FeatureOperation;
use cadmpeg_ir::design::refs::{Evaluated, Member, Position};
use cadmpeg_ir::report::strictness::Strictness;
use cadmpeg_ir::topology::Unstated;
use serde_json::Value;
use std::collections::BTreeSet;

use crate::{Assembly, Model};

/// One numbered part of a design.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PartInfo {
    /// Its number, from 1.
    pub number: usize,
    /// The number of the sub-assembly that holds it, when one does.
    pub parent: Option<usize>,
    /// How many sub-assemblies it sits inside.
    pub depth: usize,
    /// Whether it is a sub-assembly: it holds other parts.
    pub assembly: bool,
    /// How many bodies it holds itself.
    pub bodies: usize,
    /// How many entities (bodies, faces, edges, features, sketches…) it holds itself.
    pub entities: u64,
    /// The same for it and everything inside it.
    pub subtree_entities: u64,
    /// Its name in the design. Private: keep it on this machine.
    pub name: String,
}

/// Why a part number cannot be used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SelectError {
    /// The design has no such part.
    Missing { number: usize, total: usize },
    /// The part only holds other parts, and has no geometry of its own.
    HoldsOnly { number: usize },
}

impl std::fmt::Display for SelectError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Missing { number, total } if *total == 0 => {
                write!(f, "there is no part {number}: this design has no parts")
            }
            Self::Missing { number, total } => write!(
                f,
                "there is no part {number}: this design has {total} {} (numbered 1 to {total}, \
                 as `dutchman diagnose` numbers them)",
                if *total == 1 { "part" } else { "parts" }
            ),
            Self::HoldsOnly { number } => write!(
                f,
                "part {number} only holds other parts and has no geometry of its own; add \
                 --with-children to convert it with the parts inside it, or choose one of them"
            ),
        }
    }
}

/// The entities a model holds (its bodies, faces, edges, features, sketches and the rest of
/// CADIR's arenas), as a size to rank parts by.
pub fn entity_count(model: &Model) -> u64 {
    let m = &model.ir.model;
    let g = &model.ir.geometry;
    let mut total = 0usize;
    macro_rules! count { ($($arena:ident),+ $(,)?) => { $( total = total.saturating_add(g.$arena.len()); )+ }; }
    count!(
        bodies, regions, shells, faces, loops, coedges, edges, vertices, points, curves, surfaces,
        pcurves,
    );
    macro_rules! count { ($($arena:ident),+ $(,)?) => { $( total = total.saturating_add(m.$arena.len()); )+ }; }
    count!(product_definitions, occurrences);
    let d = &model.ir.design;
    total = total.saturating_add(d.features.len());
    total = total.saturating_add(d.sketches.len());
    total = total.saturating_add(d.parameters.len());
    total as u64
}

/// Every part of `model`, in number order.
pub fn catalog(model: &Model) -> Vec<PartInfo> {
    let mut out = Vec::new();
    match &model.assembly {
        None => out.push(PartInfo {
            number: 1,
            parent: None,
            depth: 0,
            assembly: false,
            bodies: model.ir.geometry.bodies.len(),
            entities: entity_count(model),
            subtree_entities: entity_count(model),
            name: model.name.clone(),
        }),
        Some(assembly) => list(assembly, None, 0, &mut out),
    }
    out
}

fn list(assembly: &Assembly, parent: Option<usize>, depth: usize, out: &mut Vec<PartInfo>) {
    for part in &assembly.parts {
        let number = out.len() + 1;
        let at = out.len();
        out.push(PartInfo {
            number,
            parent,
            depth,
            assembly: part.assembly.is_some(),
            bodies: part.ir.geometry.bodies.len(),
            entities: entity_count(part),
            subtree_entities: 0,
            name: part.name.clone(),
        });
        if let Some(inner) = &part.assembly {
            list(inner, Some(number), depth + 1, out);
        }
        let inside: u64 = out.iter().skip(at + 1).map(|p| p.entities).sum();
        if let Some(this) = out.get_mut(at) {
            this.subtree_entities = this.entities.saturating_add(inside);
        }
    }
}

/// Why a part is placed with no bodies.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EmptyCause {
    /// The file stores the part's shape as a mesh and as no solid or surface.
    MeshOnly,
    /// The part is a design the file links to and does not hold.
    UnresolvedLink,
    /// The decoded design names no body for the part and does not say why.
    Unstated,
}

impl EmptyCause {
    /// What the report says after naming the part: what happened, then what to do next.
    pub fn words(self) -> &'static str {
        match self {
            Self::MeshOnly => {
                "the file stores its shape only as a mesh, not as a solid; convert the mesh to a \
                 solid in the source program, then convert again to get a solid part"
            }
            Self::UnresolvedLink => {
                "it links to a design that is not in this file; export again with the linked \
                 design included, then convert again"
            }
            Self::Unstated => {
                "no bodies were found for it in this file; open it in the source program to see \
                 whether it should have any"
            }
        }
    }
}

/// A part that is placed with no bodies and holds no other parts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EmptyPart {
    /// Its number, as [`catalog`] numbers it.
    pub number: usize,
    /// Its name in the design. Private: keep it on this machine.
    pub name: String,
    /// Why it has no bodies.
    pub cause: EmptyCause,
}

/// Every part of the assembly `model` that has no bodies and holds no parts, in number order.
pub fn empty_parts(model: &Model) -> Vec<EmptyPart> {
    let mut out = Vec::new();
    if let Some(assembly) = &model.assembly {
        let mut number = 0;
        list_empty(assembly, &mut vec![&model.ir], &mut number, &mut out);
    }
    out
}

/// `homes` are the documents that can state a part's definition, the outermost first: a
/// sub-assembly read from its own file states its own components.
fn list_empty<'a>(
    assembly: &'a Assembly,
    homes: &mut Vec<&'a cadmpeg_ir::CadIr>,
    number: &mut usize,
    out: &mut Vec<EmptyPart>,
) {
    for (index, part) in assembly.parts.iter().enumerate() {
        *number += 1;
        if let Some(inner) = &part.assembly {
            homes.push(&part.ir);
            list_empty(inner, homes, number, out);
            homes.pop();
            continue;
        }
        if !part.ir.geometry.bodies.is_empty() {
            continue;
        }
        let cause = assembly
            .definitions
            .get(index)
            .and_then(Option::as_deref)
            .and_then(|key| homes.iter().rev().find_map(|ir| empty_cause(ir, key)))
            .unwrap_or(EmptyCause::Unstated);
        // A linked design has no definition here to name it; its placement has the name.
        let placed = assembly
            .placements
            .iter()
            .find(|placement| placement.part == index)
            .and_then(|placement| placement.name.clone())
            .filter(|name| cause == EmptyCause::UnresolvedLink && !name.trim().is_empty());
        out.push(EmptyPart {
            number: *number,
            name: placed.unwrap_or_else(|| part.name.clone()),
            cause,
        });
    }
}

/// Why `ir` holds no bodies for the part built from `key` (see [`Assembly::definitions`]), when
/// it says: `key` is a definition's id, or for a linked design its occurrence's.
fn empty_cause(ir: &cadmpeg_ir::CadIr, key: &str) -> Option<EmptyCause> {
    use cadmpeg_ir::products::Storage;
    use cadmpeg_ir::tessellation::Meshed;
    let meshed = ir.model.tessellations.iter().any(|mesh| {
        mesh.state.is_none()
            && matches!(&mesh.of, Meshed::Definition { definition, .. } if definition.as_str() == key)
    });
    if meshed {
        return Some(EmptyCause::MeshOnly);
    }
    let source = crate::assembly::products::source_occurrence_id(key);
    let occurrence = ir
        .model
        .occurrences
        .iter()
        .find(|occurrence| occurrence.id.as_str() == source)?;
    let linked = ir
        .model
        .product_definitions
        .iter()
        .find(|definition| definition.id == occurrence.prototype)
        .is_none_or(|definition| matches!(definition.storage, Storage::External(_)));
    linked.then_some(EmptyCause::UnresolvedLink)
}

/// The model of part `number` alone: its bodies and their history. With `children`, a
/// sub-assembly is kept with the parts inside it; without, only what it holds itself.
pub fn select(model: &Model, number: usize, children: bool) -> Result<Model, SelectError> {
    let total = catalog(model).len();
    let missing = SelectError::Missing { number, total };
    if number == 0 || number > total {
        return Err(missing);
    }
    let Some(assembly) = &model.assembly else {
        return Ok(model.clone());
    };
    let mut seen = 0usize;
    let part = walk(assembly, number, &mut seen).ok_or(missing)?;
    let Some(inner) = &part.assembly else {
        let mut alone = part.clone();
        alone.assembly = None;
        return Ok(alone);
    };
    if children {
        return Ok(part.clone());
    }
    match inner.own_part.and_then(|at| inner.parts.get(at)) {
        Some(own) => {
            let mut alone = own.clone();
            alone.assembly = None;
            Ok(alone)
        }
        None => Err(SelectError::HoldsOnly { number }),
    }
}

/// How many features of `model`'s history a conversion would try: those of its design layer's
/// timeline that are not suppressed.
pub fn history_length(model: &Model) -> usize {
    if let Some(order) = reader_order(model) {
        return order.iter().filter(|(_, suppressed)| !suppressed).count();
    }
    let suppressed = crate::contents::suppressed(model);
    let Ok(view) = crate::ir_read::ReadView::new(&model.ir) else {
        return 0;
    };
    let scopes: Vec<String> = view
        .design()
        .rows("scopes")
        .iter()
        .filter_map(|row| row.get("definition").and_then(Value::as_str))
        .map(str::to_owned)
        .collect();
    scopes
        .iter()
        .flat_map(|definition| crate::design_history::timeline_read(&view, definition))
        .map(|timeline| timeline.members.len())
        .sum::<usize>()
        .saturating_sub(suppressed.len())
}

/// Why a history cannot be cut at a feature.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PastTheEnd {
    /// The feature asked for.
    pub number: usize,
    /// How many features the history has.
    pub total: usize,
    /// Why a feature the history has cannot be cut after: its design layer does not state one
    /// order of its features, or the cut would break a record that is kept.
    pub refused: Option<String>,
}

impl std::fmt::Display for PastTheEnd {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if let Some(why) = &self.refused {
            return write!(
                f,
                "the history cannot be cut after feature {} of {}: {why}",
                self.number, self.total
            );
        }
        write!(
            f,
            "there is no feature {}: this history has {} {}",
            self.number,
            self.total,
            if self.total == 1 {
                "feature"
            } else {
                "features"
            }
        )
    }
}

impl std::error::Error for PastTheEnd {}

/// `model` with its history cut after feature `number`: the features before it and that one
/// stay (with any suppressed feature among them), and those after it go. 0 leaves no history.
/// The stored shape stays as it is, so a failure in the stored shape fails at every `number`.
pub fn stop_at_feature(model: &Model, number: usize) -> Result<Model, PastTheEnd> {
    let mut cut = model.clone();
    cut_history(&mut cut, number)?;
    Ok(cut)
}

fn cut_history(model: &mut Model, number: usize) -> Result<(), PastTheEnd> {
    let total = history_length(model);
    if number > total {
        return Err(PastTheEnd {
            number,
            total,
            refused: None,
        });
    }
    if number == total {
        return Ok(());
    }
    if let Some(order) = reader_order(model) {
        cut_reader_rows(model, &order, number);
        return Ok(());
    }
    if number == 0 {
        model.ir.design = Default::default();
        return Ok(());
    }
    let refuse = |why: String| PastTheEnd {
        number,
        total,
        refused: Some(why),
    };
    let Some((definition, order)) = timeline(model) else {
        return Err(refuse(
            "the design layer does not state one order of its features".to_owned(),
        ));
    };
    // The features after the one asked for, counting only those the source does not suppress,
    // are the ones that go. A suppressed feature before that one stays.
    let suppressed = crate::contents::suppressed(model);
    let mut active = 0usize;
    let mut last = None;
    for (at, _) in order.iter().enumerate() {
        if suppressed.contains(&(at as u64)) {
            continue;
        }
        active += 1;
        if active == number {
            last = Some(at);
            break;
        }
    }
    let Some(last) = last else {
        return Err(refuse("that feature is not on the timeline".to_owned()));
    };
    let mut ir = model.ir.clone();
    let mut doomed = Vec::new();
    let mut sheets = Vec::new();
    for id in order.iter().skip(last.saturating_add(1)) {
        let Some(feature) = ir
            .design
            .features
            .iter()
            .find(|feature| feature.id.as_str() == id)
        else {
            return Err(refuse(format!(
                "the timeline names {id}, which is not stated"
            )));
        };
        let member = Member::Feature(feature.id.clone());
        if matches!(
            feature.definition.operation,
            FeatureOperation::Spreadsheet(_)
        ) {
            sheets.push(member.clone());
        }
        doomed.push(member);
    }
    let released = release_finished_shape(&mut ir, &definition, &doomed).map_err(&refuse)?;
    drop_colors_of_removed_shapes(&mut ir, &doomed, released.records).map_err(&refuse)?;
    let mut editor = ir
        .edit(&Strictness::default())
        .map_err(|why| refuse(why.to_string()))?;
    // A spreadsheet shapes nothing, and a kept dimension may read a cell of one that comes later
    // in the timeline, so such a sheet stays. What reads a sheet may itself be on its way out:
    // try again until every sheet left is one that something kept reads.
    let mut pending: Vec<Member> = doomed.into_iter().rev().collect();
    loop {
        let before = pending.len();
        let mut read = Vec::new();
        for member in pending {
            match editor.remove_member(&member) {
                Ok(()) => {}
                Err(EditError::Referenced(_)) if sheets.contains(&member) => read.push(member),
                Err(why) => return Err(refuse(edit_refusal(&why))),
            }
        }
        pending = read;
        if pending.is_empty() || pending.len() == before {
            break;
        }
    }
    if released.unread && reads_a_dropped_state(&model.ir, &ir).map_err(&refuse)? {
        return Err(refuse(
            "a kept feature reads a stored state that cannot be read".to_owned(),
        ));
    }
    model.ir = ir;
    Ok(())
}

/// Whether `cut` has a pick that states what it resolved to in a state the document does not
/// store, where `whole` has no such finding.
fn reads_a_dropped_state(
    whole: &cadmpeg_ir::CadIr,
    cut: &cadmpeg_ir::CadIr,
) -> Result<bool, String> {
    let unstored = |ir: &cadmpeg_ir::CadIr| -> Result<Vec<_>, String> {
        Ok(cadmpeg_ir::validate::validate_neutral(ir)
            .map_err(|why| why.to_string())?
            .findings
            .into_iter()
            .filter(|finding| {
                matches!(
                    finding.rule.as_str(),
                    "design.resolved-without-stored-state"
                        | "design.candidates-without-stored-state"
                )
            })
            .map(|finding| (finding.rule.as_str().to_owned(), finding.entity))
            .collect())
    };
    let before = unstored(whole)?;
    Ok(unstored(cut)?
        .iter()
        .any(|finding| !before.contains(finding)))
}

/// Why cadmpeg refused an edit, with the first problem named where it only counts them.
fn edit_refusal(why: &EditError) -> String {
    match why {
        EditError::Invalid(findings) => match findings.first() {
            Some(first) => format!("{why}; the first is: {}", first.message),
            None => why.to_string(),
        },
        _ => why.to_string(),
    }
}

/// Whether the state `of` goes with the features in `doomed`.
fn goes(of: &Evaluated, doomed: &[Member]) -> bool {
    match of {
        Evaluated::State(Position::After(member)) => doomed.contains(member),
        Evaluated::Tool(id) => doomed.contains(&Member::Feature(id.clone())),
        Evaluated::State(_) => false,
    }
}

/// What [`release_finished_shape`] could not carry over.
struct Released {
    /// Whether a stored state could not be read, and is no longer stored.
    unread: bool,
    /// The ids of the records those states stated.
    records: BTreeSet<String>,
}

/// States that no feature of the scope `definition` makes the finished shape, so features can
/// be removed from the end of the history while that shape stays. A scope's current state is the
/// one after its last feature. Left in place, it would come to describe the feature the cut ends
/// at, whose own stored state says otherwise, and cadmpeg refuses two states for one moment.
///
/// Fusion, Inventor and SolidWorks files describe earlier states as changes from the finished
/// one, or from each other in a chain that starts there. Those based on it directly get their
/// records in full first, so every state of the chain still resolves to what it did.
///
/// The bodies of the finished shape are then listed as bodies no feature produces. cadmpeg
/// allows no stored state to hold such a body, and none of them to have a structured name. Where
/// a state that stays holds one (the chained formats keep a body's id from state to state), or
/// the shape has such names, the scope is marked as not stating its members instead.
///
/// A state based on the finished shape that cannot be read is no longer stored, and neither is
/// any state chained on it. The other states are not affected.
fn release_finished_shape(
    ir: &mut cadmpeg_ir::CadIr,
    definition: &str,
    doomed: &[Member],
) -> Result<Released, String> {
    use cadmpeg_ir::process::state::ProcessBase;
    let on_finished = |base: &StateBase| matches!(base, StateBase::Current(_));
    if ir.process.states.iter().any(|state| {
        state.content.as_ref().is_some_and(
            |content| matches!(&content.base, ProcessBase::Design(base) if on_finished(base)),
        )
    }) {
        return Err("a manufacturing step is based on the finished shape".to_owned());
    }
    let finished: BTreeSet<_> = ir
        .design
        .scopes
        .iter()
        .filter(|scope| scope.definition.as_str() == definition)
        .flat_map(|scope| &scope.current)
        .flat_map(|current| current.bodies.iter().map(|body| body.as_str().to_owned()))
        .collect();
    let limits = cadmpeg_core::decode::ResourceLimits::default();
    let mut whole = Vec::new();
    let mut unread = BTreeSet::new();
    let mut held = false;
    let mut resolver = ir.evaluation_resolver();
    for (at, evaluation) in ir.design.evaluations.iter().enumerate() {
        let Some(content) = &evaluation.content else {
            continue;
        };
        if evaluation.scope.as_str() != definition {
            continue;
        }
        let stays = !goes(&evaluation.of, doomed);
        let direct = on_finished(&content.base);
        if !stays && !direct {
            continue;
        }
        let Ok(state) = resolver.resolve(&evaluation.id, &limits) else {
            if direct {
                unread.insert(evaluation.id.as_str().to_owned());
            }
            continue;
        };
        held |= stays
            && state
                .records()
                .bodies
                .iter()
                .any(|body| finished.contains(body.id.as_str()));
        if !direct {
            continue;
        }
        let stated = &content.delta;
        whole.push((
            at,
            StateContent {
                base: StateBase::Empty,
                delta: StateDelta {
                    removed: Vec::new(),
                    names: some_values(state.names()),
                    // What the state itself says of owners and members; the rest still follows
                    // from the product definitions, which the cut leaves alone.
                    owners: without_removals(&stated.owners),
                    members: without_removals(&stated.members),
                    instance_bodies: some_values(state.instance_bodies()),
                    poses: some_values(state.poses()),
                    records: state.into_records(),
                },
            },
        ));
    }
    drop(resolver);
    // A state chained on one that cannot be read cannot be read either.
    loop {
        let chained: Vec<_> = ir
            .design
            .evaluations
            .iter()
            .filter(|evaluation| !unread.contains(evaluation.id.as_str()))
            .filter(|evaluation| {
                matches!(
                    &evaluation.content,
                    Some(StateContent { base: StateBase::Evaluation(base), .. })
                        if unread.contains(base.as_str())
                )
            })
            .map(|evaluation| evaluation.id.as_str().to_owned())
            .collect();
        if chained.is_empty() {
            break;
        }
        unread.extend(chained);
    }
    if ir.process.states.iter().any(|state| {
        state.content.as_ref().is_some_and(|content| {
            matches!(
                &content.base,
                ProcessBase::Design(StateBase::Evaluation(base)) if unread.contains(base.as_str())
            )
        })
    }) {
        return Err(
            "a manufacturing step is based on a stored state that cannot be read".to_owned(),
        );
    }
    for (at, content) in whole {
        if let Some(evaluation) = ir.design.evaluations.get_mut(at) {
            evaluation.content = Some(content);
        }
    }
    let mut records = BTreeSet::new();
    for evaluation in &mut ir.design.evaluations {
        if !unread.contains(evaluation.id.as_str()) {
            continue;
        }
        if let Some(content) = evaluation.content.take() {
            records.extend(record_ids(&content.delta.records).map(str::to_owned));
        }
        // A state that is not stored cannot be a current one.
        if evaluation.status == EvaluationStatus::Current {
            evaluation.status = EvaluationStatus::Stale;
        }
    }
    let named = ir
        .design
        .names
        .entries()
        .values()
        .any(|entry| entry.name.is_some());
    for scope in &mut ir.design.scopes {
        if scope.definition.as_str() != definition || scope.current.is_empty() {
            continue;
        }
        let current = std::mem::take(&mut scope.current);
        if held || named {
            scope.unstated = Some(Unstated::Members);
        } else {
            for state in current {
                scope.unproduced.extend(state.bodies);
            }
        }
    }
    Ok(Released {
        unread: !unread.is_empty(),
        records,
    })
}

/// Drops each color of a shape that only a feature in `doomed` made. A FreeCAD file colors the
/// shape after each feature. A cut takes the later shapes away, and a color left behind would name
/// nothing, which cadmpeg refuses. `unread` are the records of states that are no longer stored.
fn drop_colors_of_removed_shapes(
    ir: &mut cadmpeg_ir::CadIr,
    doomed: &[Member],
    unread: BTreeSet<String>,
) -> Result<(), String> {
    let mut gone = unread;
    for evaluation in &ir.design.evaluations {
        if let (true, Some(content)) = (goes(&evaluation.of, doomed), &evaluation.content) {
            gone.extend(record_ids(&content.delta.records).map(str::to_owned));
        }
    }
    for id in record_ids(&ir.geometry) {
        gone.remove(id);
    }
    let colored =
        ir.model.appearance_bindings.iter().any(|binding| {
            colored_record(&binding.target.entity).is_some_and(|id| gone.contains(id))
        });
    if !colored {
        return Ok(());
    }
    // A state that stays may take records from one that goes: those stay too.
    let limits = cadmpeg_core::decode::ResourceLimits::default();
    let mut resolver = ir.evaluation_resolver();
    for evaluation in &ir.design.evaluations {
        let Some(content) = &evaluation.content else {
            continue;
        };
        if goes(&evaluation.of, doomed) {
            continue;
        }
        // Of a state that cannot be read, cut or not, keep what it states itself.
        match resolver.resolve(&evaluation.id, &limits) {
            Ok(state) => {
                for id in record_ids(state.records()) {
                    gone.remove(id);
                }
            }
            Err(_) => {
                for id in record_ids(&content.delta.records) {
                    gone.remove(id);
                }
            }
        }
    }
    drop(resolver);
    ir.model.appearance_bindings.retain(|binding| {
        colored_record(&binding.target.entity).is_none_or(|id| !gone.contains(id))
    });
    Ok(())
}

/// The ids of the records of `shape` that a color can name.
fn record_ids(shape: &cadmpeg_ir::document::Topology) -> impl Iterator<Item = &str> {
    let bodies = shape.bodies.iter().map(|record| record.id.as_str());
    bodies
        .chain(shape.faces.iter().map(|record| record.id.as_str()))
        .chain(shape.edges.iter().map(|record| record.id.as_str()))
        .chain(shape.vertices.iter().map(|record| record.id.as_str()))
        .chain(shape.surfaces.iter().map(|record| record.id.as_str()))
        .chain(shape.curves.iter().map(|record| record.id.as_str()))
        .chain(shape.points.iter().map(|record| record.id.as_str()))
}

/// The id of the shape record a color is for, if it is for one.
fn colored_record(target: &cadmpeg_ir::appearance::AppearanceTarget) -> Option<&str> {
    use cadmpeg_ir::appearance::AppearanceTarget;
    match target {
        AppearanceTarget::Body(id) => Some(id.as_str()),
        AppearanceTarget::Face(id) => Some(id.as_str()),
        AppearanceTarget::Edge(id) => Some(id.as_str()),
        AppearanceTarget::Vertex(id) => Some(id.as_str()),
        AppearanceTarget::Surface(id) => Some(id.as_str()),
        AppearanceTarget::Curve(id) => Some(id.as_str()),
        AppearanceTarget::Point(id) => Some(id.as_str()),
        _ => None,
    }
}

/// `map` as entries a state sets.
fn some_values<K: Ord + Clone, V: Clone>(
    map: &std::collections::BTreeMap<K, V>,
) -> std::collections::BTreeMap<K, Option<V>> {
    map.iter()
        .map(|(key, value)| (key.clone(), Some(value.clone())))
        .collect()
}

/// `map` without the entries that only take one away from a state's base.
fn without_removals<K: Ord + Clone, V: Clone>(
    map: &std::collections::BTreeMap<K, Option<V>>,
) -> std::collections::BTreeMap<K, Option<V>> {
    map.iter()
        .filter(|(_, value)| value.is_some())
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect()
}

/// The arena of the Onshape bundle reader's own history rows that holds its features.
const READER_FEATURES: &str = "features";

/// The storage ids of the features Dutchman's own Onshape reader keeps in the document's native
/// records, in history order, with whether each is suppressed. A conversion maps those rows
/// instead of the design layer's, so they decide where its history ends. `None` when no such
/// reader made the model.
fn reader_order(model: &Model) -> Option<Vec<(String, bool)>> {
    let namespace = model.ir.native.namespace_any("onshape")?;
    let (_, records) = namespace
        .arenas()
        .iter()
        .find(|(name, _)| name.as_str() == READER_FEATURES)?;
    let mut order: Vec<_> = records
        .iter()
        .map(|record| {
            let ordinal = record.field("ordinal").and_then(|value| value.as_u64());
            let suppressed = record.field("suppressed").and_then(|value| value.as_bool());
            (ordinal, record.id().to_owned(), suppressed == Some(true))
        })
        .collect();
    order.sort();
    Some(
        order
            .into_iter()
            .map(|(_, id, suppressed)| (id, suppressed))
            .collect(),
    )
}

/// Cuts the Onshape bundle reader's rows after the unsuppressed feature `number` (none stay at
/// 0). The design layer beside them describes the whole history, so it goes: nothing converts
/// from it here, and it would still name the features that were cut.
fn cut_reader_rows(model: &mut Model, order: &[(String, bool)], number: usize) {
    let mut active = 0usize;
    let mut kept = std::collections::BTreeSet::new();
    for (id, suppressed) in order {
        if active == number {
            break;
        }
        if !suppressed {
            active += 1;
        }
        kept.insert(id.as_str());
    }
    let namespace = model
        .ir
        .native
        .namespace_any_mut(cadmpeg_ir::codec_id!("onshape"));
    for (name, records) in namespace.arenas_mut() {
        if name.as_str() == READER_FEATURES {
            records.retain(|record| kept.contains(record.id()));
        }
    }
    model.ir.design = Default::default();
}

/// The scope that holds `model`'s history and its features in order, when the design layer
/// states one timeline for the whole design.
fn timeline(model: &Model) -> Option<(String, Vec<String>)> {
    let view = crate::ir_read::ReadView::new(&model.ir).ok()?;
    let mut found = None;
    for scope in view.design().rows("scopes") {
        let definition = scope.get("definition").and_then(Value::as_str)?;
        for timeline in crate::design_history::timeline_read(&view, definition) {
            if found.is_some() {
                return None;
            }
            found = Some((definition.to_owned(), timeline.members));
        }
    }
    found
}

/// A sub-assembly's parts, or the design's, around part `number`.
fn holder<'a>(
    owner: &'a Model,
    assembly: &'a Assembly,
    number: usize,
    seen: &mut usize,
) -> Option<(&'a Model, &'a Assembly, usize)> {
    for (at, part) in assembly.parts.iter().enumerate() {
        *seen += 1;
        if *seen == number {
            return Some((owner, assembly, at));
        }
        if let Some(inner) = &part.assembly {
            if let Some(found) = holder(part, inner, number, seen) {
                return Some(found);
            }
        }
    }
    None
}

/// Part `number` with the parts listed either side of it in what holds it, each where it is
/// placed and with no joints between them, its history cut after feature `stop_at` when given.
/// A design of one part is that part.
pub fn with_neighbours(
    model: &Model,
    number: usize,
    stop_at: Option<usize>,
) -> Result<Model, NeighbourError> {
    let total = catalog(model).len();
    let missing = NeighbourError::Part(SelectError::Missing { number, total });
    if number == 0 || number > total {
        return Err(missing);
    }
    let Some(assembly) = &model.assembly else {
        return match stop_at {
            Some(stop_at) => stop_at_feature(model, stop_at).map_err(NeighbourError::Feature),
            None => Ok(model.clone()),
        };
    };
    let mut seen = 0usize;
    let (owner, assembly, at) = holder(model, assembly, number, &mut seen).ok_or(missing)?;
    let wanted = at.saturating_sub(1)..=at.saturating_add(1);
    let mut parts = Vec::new();
    let mut definitions = Vec::new();
    let mut identities = Vec::new();
    let mut moved = vec![None; assembly.parts.len()];
    for (index, part) in assembly.parts.iter().enumerate() {
        if !wanted.contains(&index) {
            continue;
        }
        if let Some(slot) = moved.get_mut(index) {
            *slot = Some(parts.len());
        }
        let mut part = part.clone();
        if index == at {
            if let Some(stop_at) = stop_at {
                cut_history(&mut part, stop_at).map_err(NeighbourError::Feature)?;
            }
        }
        parts.push(part);
        definitions.push(assembly.definitions.get(index).cloned().flatten());
        // A part cut short is no longer the same as another with its identity.
        let cut = index == at && stop_at.is_some();
        identities.push(
            assembly
                .identities
                .get(index)
                .cloned()
                .flatten()
                .filter(|_| !cut),
        );
    }
    let placements = assembly
        .placements
        .iter()
        .filter_map(|placement| {
            let part = moved.get(placement.part).copied().flatten()?;
            let mut placement = placement.clone();
            placement.part = part;
            Some(placement)
        })
        .collect();
    let mut view = owner.clone();
    view.assembly = Some(Assembly {
        own_part: assembly
            .own_part
            .and_then(|part| moved.get(part).copied().flatten()),
        parts: parts.into(),
        definitions,
        identities,
        placements,
        joints: Vec::new(),
        left_out: Vec::new(),
        held: Vec::new(),
        joint_notes: Vec::new(),
        stored_placements: Vec::new(),
    });
    Ok(view)
}

/// Why [`with_neighbours`] has no view to give.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NeighbourError {
    /// The design has no such part.
    Part(SelectError),
    /// Its history has no such feature.
    Feature(PastTheEnd),
}

impl std::fmt::Display for NeighbourError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Part(why) => why.fmt(f),
            Self::Feature(why) => why.fmt(f),
        }
    }
}

fn walk<'a>(assembly: &'a Assembly, number: usize, seen: &mut usize) -> Option<&'a Model> {
    for part in &assembly.parts {
        *seen += 1;
        if *seen == number {
            return Some(part);
        }
        if let Some(inner) = &part.assembly {
            if let Some(found) = walk(inner, number, seen) {
                return Some(found);
            }
        }
    }
    None
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use super::*;

    use crate::design_history::tests::{
        blind, cut, design_only, extrude, feature, feature_id, new_body, square_sketch,
    };
    use serde_json::json;

    /// A model whose history holds `Base`, `Hole` (suppressed in the source), `Pocket`, then
    /// `Slot`, each the extrusion of a sketch it owns, in timeline order.
    fn with_history() -> Model {
        let mut hole = feature(2, "Hole", extrude(2, Some(blind(2.0)), cut()));
        hole["suppressed"] = json!({"kind": "literal", "value": true});
        let ir = design_only(
            vec![
                feature(1, "Base", extrude(1, Some(blind(5.0)), new_body())),
                hole,
                feature(3, "Pocket", extrude(3, Some(blind(1.0)), cut())),
                feature(4, "Slot", extrude(4, Some(blind(1.0)), cut())),
            ],
            vec![
                square_sketch(1, 1),
                square_sketch(2, 2),
                square_sketch(3, 3),
                square_sketch(4, 4),
            ],
            None,
        );
        Model {
            ir: ir.into(),
            fidelity: None,
            name: "part".to_owned(),
            source_file: None,
            assembly: None,
            source_step: None,
            merge_bodies: false,
            openscad: None,
            configuration_geometry: Default::default(),
            preview: None,
            linked_copies: Default::default(),
        }
    }

    fn names(model: &Model) -> Vec<String> {
        let view = crate::ir_read::ReadView::new(&model.ir).unwrap();
        let mut named = Vec::new();
        for scope in view.design().rows("scopes") {
            let definition = scope["definition"].as_str().unwrap();
            for timeline in crate::design_history::timeline_read(&view, definition) {
                for id in timeline.members {
                    let feature = view
                        .design()
                        .rows("features")
                        .iter()
                        .find(|row| row["id"] == id.as_str())
                        .unwrap();
                    named.push(feature["name"].as_str().unwrap().to_owned());
                }
            }
        }
        named
    }

    #[cfg(feature = "freecad")]
    fn timeline_order(model: &Model) -> Option<Vec<String>> {
        timeline(model).map(|(_, order)| order)
    }

    /// The state each evaluation of `ir` resolves to, its records and names, by what it is the
    /// state of.
    #[cfg(feature = "freecad")]
    fn stored_states(
        ir: &cadmpeg_ir::CadIr,
    ) -> Vec<(Evaluated, cadmpeg_ir::design::evaluation::HeldState)> {
        let limits = cadmpeg_core::decode::ResourceLimits::default();
        let mut resolver = ir.evaluation_resolver();
        ir.design
            .evaluations
            .iter()
            .filter(|evaluation| evaluation.content.is_some())
            .map(|evaluation| {
                let state = resolver.resolve(&evaluation.id, &limits).unwrap();
                let held = cadmpeg_ir::design::evaluation::HeldState {
                    names: state.names().clone(),
                    records: state.into_records(),
                };
                (evaluation.of.clone(), held)
            })
            .collect()
    }

    /// The Error findings of `ir`, each by its rule and record.
    #[cfg(feature = "freecad")]
    fn errors(ir: &cadmpeg_ir::CadIr) -> Vec<(String, Option<String>)> {
        cadmpeg_ir::validate::validate_neutral(ir)
            .unwrap()
            .findings
            .into_iter()
            .filter(|finding| finding.severity >= cadmpeg_ir::report::Severity::Error)
            .map(|finding| (finding.rule.as_str().to_owned(), finding.entity))
            .collect()
    }

    /// `cut` holds no Error finding beyond those in `before`, counting repeats: a new one does
    /// not pass for having replaced an old one.
    #[cfg(feature = "freecad")]
    fn assert_no_new_errors(
        before: &[(String, Option<String>)],
        cut: &cadmpeg_ir::CadIr,
        number: usize,
    ) {
        let mut held = before.to_vec();
        let mut added = errors(cut);
        added.retain(|finding| match held.iter().position(|old| old == finding) {
            Some(at) => {
                held.swap_remove(at);
                false
            }
            None => true,
        });
        assert!(added.is_empty(), "cut {number} adds errors: {added:?}");
    }

    /// Cuts `part` after each of its features. The finished shape stays, no error is added, and
    /// the stored states left are those of the kept features, each as it was.
    #[cfg(feature = "freecad")]
    fn cuts_everywhere(part: &Model) {
        let whole = stored_states(&part.ir);
        let before = errors(&part.ir);
        let total = history_length(part);
        assert!(total > 1);
        for number in 0..=total {
            let cut =
                stop_at_feature(part, number).unwrap_or_else(|why| panic!("cut {number}: {why}"));
            assert_eq!(history_length(&cut), number);
            assert_eq!(cut.ir.geometry, part.ir.geometry);
            if number == 0 {
                continue;
            }
            assert_no_new_errors(&before, &cut.ir, number);
            let kept = timeline_order(&cut).unwrap();
            let stays = |of: &Evaluated| match of {
                Evaluated::State(Position::After(Member::Feature(id))) => {
                    kept.iter().any(|feature| feature == id.as_str())
                }
                Evaluated::State(Position::Start(_)) => true,
                Evaluated::Tool(id) => kept.iter().any(|feature| feature == id.as_str()),
                Evaluated::State(Position::After(Member::Container(_))) => false,
            };
            let expected: Vec<_> = whole.iter().filter(|(of, _)| stays(of)).cloned().collect();
            assert_eq!(stored_states(&cut.ir), expected, "cut {number}");
        }
    }

    /// Part 1 of `design_history.FCStd`.
    #[cfg(feature = "freecad")]
    fn freecad_history() -> Model {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/design_history.FCStd");
        let model = crate::read(
            crate::Format::FreeCadDocument,
            &path,
            &mut crate::Report::default(),
        )
        .unwrap();
        select(&model, 1, false).unwrap()
    }

    #[test]
    #[cfg(feature = "freecad")]
    fn a_freecad_history_can_end_at_every_feature() {
        let part = freecad_history();
        assert!(!part.ir.design.evaluations.is_empty());
        cuts_everywhere(&part);

        // The same history as Fusion, Inventor and SolidWorks files state it: the state after
        // the last feature is the finished shape, and an earlier one is a change from it.
        let mut chained = part.clone();
        let scope = chained
            .ir
            .design
            .scopes
            .iter()
            .find(|scope| !scope.current.is_empty())
            .unwrap();
        let at = scope.current[0].at.clone();
        let finished = chained
            .ir
            .resolved_current_state(&scope.definition, &at)
            .unwrap();
        let limits = cadmpeg_core::decode::ResourceLimits::default();
        let last = chained.ir.design.evaluations.last().unwrap().id.clone();
        let earlier = chained
            .ir
            .resolved_evaluation_state(&last, &limits)
            .unwrap();
        let held = |state: cadmpeg_ir::design::edit::state_view::ResolvedState| {
            cadmpeg_ir::design::evaluation::HeldState {
                names: state.names().clone(),
                records: state.into_records(),
            }
        };
        let mut delta = StateDelta::between(&held(earlier), &held(finished));
        let content = chained
            .ir
            .design
            .evaluations
            .last_mut()
            .unwrap()
            .content
            .as_mut()
            .unwrap();
        delta.owners = without_removals(&content.delta.owners);
        delta.members = without_removals(&content.delta.members);
        *content = StateContent {
            base: StateBase::Current(at),
            delta,
        };
        cuts_everywhere(&chained);
    }

    #[test]
    #[cfg(feature = "freecad")]
    fn a_cut_drops_the_colors_of_the_shapes_it_removes() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/design_history.FCStd");
        let model = crate::read(
            crate::Format::FreeCadDocument,
            &path,
            &mut crate::Report::default(),
        )
        .unwrap();
        let mut part = select(&model, 1, false).unwrap();
        // The file has no colors. Color the finished body, and the body that only Pad makes.
        let finished = part.ir.geometry.bodies[0].id.as_str().to_owned();
        let padded = part.ir.design.evaluations[0]
            .content
            .as_ref()
            .unwrap()
            .delta
            .records
            .bodies[0]
            .id
            .as_str()
            .to_owned();
        assert_ne!(finished, padded);
        part.ir.model.appearances.push(
            serde_json::from_value(serde_json::json!({
                "id": "fcstd:appearance:object#Red",
                "base_color": {"r": 1.0, "g": 0.0, "b": 0.0, "a": 1.0},
                "properties": {}, "textures": []
            }))
            .unwrap(),
        );
        for (at, body) in [&finished, &padded].into_iter().enumerate() {
            part.ir.model.appearance_bindings.push(
                serde_json::from_value(serde_json::json!({
                    "id": format!("fcstd:appearance:binding#Red:{at}"),
                    "target": {"entity": {"kind": "body", "value": body}},
                    "appearance": "fcstd:appearance:object#Red", "channels": {}
                }))
                .unwrap(),
            );
        }
        let before = errors(&part.ir);
        let order = names(&part);
        let pad = order.iter().position(|name| name == "Pad").unwrap() + 1;
        for number in 1..order.len() {
            let cut =
                stop_at_feature(&part, number).unwrap_or_else(|why| panic!("cut {number}: {why}"));
            let colored: Vec<_> = cut
                .ir
                .model
                .appearance_bindings
                .iter()
                .filter_map(|binding| colored_record(&binding.target.entity))
                .collect();
            let expected: &[&str] = if number < pad {
                &[finished.as_str()]
            } else {
                &[finished.as_str(), padded.as_str()]
            };
            assert_eq!(colored, expected, "cut {number}");
            assert_no_new_errors(&before, &cut.ir, number);
        }
    }

    #[test]
    #[cfg(feature = "freecad")]
    fn a_cut_keeps_a_later_spreadsheet_that_a_kept_dimension_reads() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/spreadsheet_dimension.FCStd");
        let model = crate::read(
            crate::Format::FreeCadDocument,
            &path,
            &mut crate::Report::default(),
        )
        .unwrap();
        let part = select(&model, 1, false).unwrap();
        // The sketch's width is the cell Dimensions.w, and the sheet is last in the timeline.
        assert_eq!(names(&part), ["Sketch", "Pad", "Dimensions"]);
        let before = errors(&part.ir);
        for (number, kept) in [
            (1, &["Sketch", "Dimensions"][..]),
            (2, &["Sketch", "Pad", "Dimensions"][..]),
        ] {
            let cut =
                stop_at_feature(&part, number).unwrap_or_else(|why| panic!("cut {number}: {why}"));
            assert_eq!(names(&cut), kept);
            assert_eq!(cut.ir.geometry, part.ir.geometry);
            assert_no_new_errors(&before, &cut.ir, number);
        }
    }

    /// The number of the feature whose stored state is the first in the document.
    #[cfg(feature = "freecad")]
    fn first_stored(part: &Model) -> (usize, Position) {
        let Evaluated::State(at) = &part.ir.design.evaluations[0].of else {
            panic!("the first state is a feature's");
        };
        let Position::After(Member::Feature(id)) = at else {
            panic!("the first state is after a feature");
        };
        let order = timeline_order(part).unwrap();
        let number = order.iter().position(|row| row == id.as_str()).unwrap() + 1;
        (number, at.clone())
    }

    /// A chained format keeps a body's id from one state to the next, so a state that stays
    /// can hold a body of the finished shape. Such a body is not one no feature produces.
    #[test]
    #[cfg(feature = "freecad")]
    fn a_cut_keeps_a_state_that_holds_a_body_of_the_finished_shape() {
        let mut part = freecad_history();
        let (number, _) = first_stored(&part);
        assert!(number > 1 && number < history_length(&part));
        // Every state in full, then the first one as the finished shape, unchanged.
        let whole = stored_states(&part.ir);
        for (evaluation, (_, state)) in part.ir.design.evaluations.iter_mut().zip(whole) {
            let content = evaluation.content.as_mut().unwrap();
            content.base = StateBase::Empty;
            content.delta.removed.clear();
            content.delta.names = some_values(&state.names);
            content.delta.records = state.records;
        }
        let current = part.ir.design.scopes[0].current[0].clone();
        part.ir.design.evaluations[0].content = Some(StateContent {
            base: StateBase::Current(current.at),
            delta: StateDelta::default(),
        });
        let whole = stored_states(&part.ir);
        let before = errors(&part.ir);

        let cut = stop_at_feature(&part, number).unwrap();
        assert_no_new_errors(&before, &cut.ir, number);
        assert_eq!(cut.ir.geometry, part.ir.geometry);
        assert_eq!(stored_states(&cut.ir), whole[..1]);
        assert!(cut.ir.design.scopes[0].current.is_empty());
        assert!(cut.ir.design.scopes[0].unproduced.is_empty());
        assert_eq!(cut.ir.design.scopes[0].unstated, Some(Unstated::Members));

        // Cut before it, no state that stays holds the finished shape.
        let cut = stop_at_feature(&part, number - 1).unwrap();
        assert_no_new_errors(&before, &cut.ir, number - 1);
        assert_eq!(cut.ir.design.scopes[0].unstated, None);
        for body in &current.bodies {
            assert!(cut.ir.design.scopes[0].unproduced.contains(body));
        }
    }

    #[test]
    #[cfg(feature = "freecad")]
    fn a_state_that_cannot_be_read_does_not_refuse_the_cut() {
        let mut part = freecad_history();
        let (number, at) = first_stored(&part);
        assert!(number > 1 && number < history_length(&part));
        // Based on a current state the scope does not have.
        part.ir.design.evaluations[0].content.as_mut().unwrap().base = StateBase::Current(at);
        let limits = cadmpeg_core::decode::ResourceLimits::default();
        assert!(part
            .ir
            .resolved_evaluation_state(&part.ir.design.evaluations[0].id, &limits)
            .is_err());
        let before = errors(&part.ir);

        // Its feature goes: the state goes with it.
        let cut = stop_at_feature(&part, number - 1).unwrap();
        assert_no_new_errors(&before, &cut.ir, number - 1);
        assert_eq!(history_length(&cut), number - 1);
        assert!(cut
            .ir
            .design
            .evaluations
            .iter()
            .all(|evaluation| evaluation.of != part.ir.design.evaluations[0].of));

        // Its feature stays, and nothing kept reads it: only that state is no longer stored.
        let cut = stop_at_feature(&part, number).unwrap();
        assert_no_new_errors(&before, &cut.ir, number);
        assert_eq!(cut.ir.geometry, part.ir.geometry);
        let state = cut
            .ir
            .design
            .evaluations
            .iter()
            .find(|evaluation| evaluation.of == part.ir.design.evaluations[0].of)
            .unwrap();
        assert!(state.content.is_none());
        assert_ne!(state.status, EvaluationStatus::Current);
    }

    #[test]
    fn a_history_is_cut_in_timeline_order_counting_only_active_features() {
        let model = with_history();
        // Hole is suppressed, so the history has three features to try.
        assert_eq!(history_length(&model), 3);
        assert_eq!(names(&model), ["Base", "Hole", "Pocket", "Slot"]);
        assert!(names(&stop_at_feature(&model, 0).unwrap()).is_empty());
        assert_eq!(names(&stop_at_feature(&model, 1).unwrap()), ["Base"]);
        // The suppressed feature between stays with the one after it.
        assert_eq!(
            names(&stop_at_feature(&model, 2).unwrap()),
            ["Base", "Hole", "Pocket"]
        );
        assert_eq!(
            names(&stop_at_feature(&model, 3).unwrap()),
            ["Base", "Hole", "Pocket", "Slot"]
        );
        let past = stop_at_feature(&model, 4).unwrap_err();
        assert_eq!(
            past.to_string(),
            "there is no feature 4: this history has 3 features"
        );
    }

    #[test]
    fn a_cut_history_keeps_no_record_of_the_features_that_went() {
        let cut = stop_at_feature(&with_history(), 1).unwrap();
        let design = &cut.ir.design;
        let kept = feature_id(1);
        assert_eq!(design.features.len(), 1);
        assert_eq!(design.features[0].id.as_str(), kept);
        // The sketches the dropped features owned went with them.
        assert_eq!(design.sketches.len(), 1);
        assert_eq!(design.sketches[0].owner.as_str(), kept);
        let mut report = crate::Report::default();
        let rows = crate::design_history::project(&cut.ir, &mut report)
            .unwrap()
            .1;
        assert_eq!((rows.features, rows.sketches), (2, 1));
    }

    #[test]
    fn missing_part_messages_name_the_range() {
        let text = SelectError::Missing {
            number: 9,
            total: 3,
        }
        .to_string();
        assert!(text.contains("there is no part 9"), "{text}");
        assert!(text.contains("3 parts (numbered 1 to 3"), "{text}");
        assert!(SelectError::Missing {
            number: 2,
            total: 1
        }
        .to_string()
        .contains("1 part ("));
    }
}
