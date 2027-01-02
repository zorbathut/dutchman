//! The bodies the stored states of the design layer hold that the final geometry does not: the
//! body a feature made and a later feature consumed, and the earlier state of a body a later
//! feature changed.
//!
//! The design layer states each stored state as an evaluation of a position of the history: the
//! model after a member, or at the start of a container. The bodies a feature's input state
//! holds and its own state does not are the bodies it consumed; the bodies its own state holds
//! and its input state does not are the bodies it made. A body the final geometry does not hold,
//! or holds with other faces, exists only in these states, so a conversion that wants it reads
//! the state again through [`topology`].

use std::cell::{OnceCell, RefCell};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::rc::Rc;

use cadmpeg_core::decode::{DecodeArena, DecodeContext, ResourceLimits};
use cadmpeg_ir::design::container::Container;
use cadmpeg_ir::design::dimension::Dimension;
use cadmpeg_ir::design::edit::state_view::{EvaluationResolver, ResolvedState};
use cadmpeg_ir::design::evaluation::{
    CurrentState, Evaluation, EvaluationStatus, StateBase, StateDelta,
};
use cadmpeg_ir::design::feature::FeatureOperation;
use cadmpeg_ir::design::ids::{ContainerId, FeatureId};
use cadmpeg_ir::design::names::{GenerationRole, NameKind, TopoName};
use cadmpeg_ir::design::ops::sheet_metal::SheetMetalKind;
use cadmpeg_ir::design::refs::{EntityRef, Evaluated, Member, Position};
use cadmpeg_ir::design::scope::DesignScope;
use cadmpeg_ir::document::Topology;
use cadmpeg_ir::geometry::SolvedSurfaceGeometry;
use cadmpeg_ir::schema::EntitySchema;
use cadmpeg_ir::CadIr;
use serde_json::{json, Value};

use super::omitted::OmittedBodies;

mod body_rows;
mod chains;
mod hole_change;
pub mod measures;
mod qualified;
pub mod solid;

use chains::Chains;

/// Stands in an input topology's body list for the bodies its state leaves out, so that no rule
/// reads the listed bodies as all of them. No body has this id.
pub(super) const OMITTED_BODIES: &str = "dutchman:omitted-state-bodies";

/// Why the state right after a feature gives no one body that is the feature's result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResultGap {
    /// No state is stored there.
    Missing,
    /// Several states are stored there.
    Ambiguous,
    /// The state, or one it builds on, is out of date.
    NotCurrent,
    /// The state does not resolve to records.
    Unread,
    /// A state around the feature leaves bodies out.
    LeavesOut,
    /// The state holds no body with faces.
    NoBody,
    /// The state holds this many bodies.
    Several(usize),
    /// The state repeats the final shape's own faces.
    FinalShape,
    /// The state equals the one before the feature.
    Unchanged,
    /// The feature's own tool is another body.
    OtherBody,
}

impl ResultGap {
    /// What is wrong with the state, for a report.
    pub fn reason(self) -> String {
        match self {
            Self::Missing => "the file stores no body state right after it".to_owned(),
            Self::Ambiguous => "the file stores several body states right after it".to_owned(),
            Self::NotCurrent => "the body state stored right after it is out of date".to_owned(),
            Self::Unread => "the body state stored right after it could not be read".to_owned(),
            Self::LeavesOut => {
                "a body state stored around it is incomplete: it leaves bodies out".to_owned()
            }
            Self::NoBody => "the body state stored right after it holds no body".to_owned(),
            Self::Several(count) => format!(
                "the body state stored right after it holds {count} bodies, and which of them it changed is not known"
            ),
            Self::FinalShape => {
                "the body state stored right after it repeats the finished shape".to_owned()
            }
            Self::Unchanged => {
                "the body state stored right after it is the same as the one before it".to_owned()
            }
            Self::OtherBody => {
                "the body state stored right after it holds another body than its own result"
                    .to_owned()
            }
        }
    }
}

/// What the state reads of this thread's tests did.
#[cfg(test)]
#[derive(Default)]
pub(crate) struct StateWork {
    /// How often each evaluation's state was composed, failures included.
    pub composed: BTreeMap<String, usize>,
    /// How often each composed state was sampled.
    pub sampled: BTreeMap<String, usize>,
}

#[cfg(test)]
thread_local! {
    pub(crate) static STATE_WORK: RefCell<StateWork> = const {
        RefCell::new(StateWork {
            composed: BTreeMap::new(),
            sampled: BTreeMap::new(),
        })
    };
}

/// The most resolved states kept at once.
const KEPT_STATES: usize = 64;

/// The most records the kept states hold together. A state is a whole copy of the model at one
/// step, so a large design reaches this long before [`KEPT_STATES`].
const KEPT_RECORDS: usize = 600_000;

/// The states kept whatever their size: a step is read with the states on both sides of it.
const FEWEST_KEPT_STATES: usize = 4;

pub(super) use hole_change::{HoleChange, NoChange};
pub(crate) use qualified::Doubts;

/// A body only a stored state of the history holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StateBody {
    /// The body's id in the state that holds it.
    pub id: String,
    /// The body's name, when the state gives it one.
    pub name: Option<String>,
    /// The evaluation that holds the state.
    pub evaluation: String,
    /// The body of the final geometry this is an earlier state of, when the final geometry holds
    /// a body of the same id with other faces.
    pub state_of: Option<String>,
}

/// A body a stored state holds after a step, with what places it beside a plane. Everything is
/// placed by the body's own transform.
#[derive(Clone, Debug, PartialEq)]
pub struct StoredPiece {
    /// The body's id in the state.
    pub id: String,
    /// The body's name, when the state gives it one.
    pub name: Option<String>,
    /// The positions of its vertices.
    pub vertices: Vec<[f64; 3]>,
    /// The planes of its flat faces: a point on each and its normal.
    pub flat_faces: Vec<([f64; 3], [f64; 3])>,
}

/// The surface of each picked face a pinned state holds, by face id, or why it cannot prove
/// anything about that face.
pub(super) type PinnedFaces = BTreeMap<String, Result<Value, &'static str>>;

/// The edges of one flat stored face, each as points along it.
pub(super) type FlatFace = Vec<Vec<[f64; 3]>>;

/// What the stored state at a pinned position proves to the feature that picks from it.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct PinnedState {
    /// The pinned feature comes after the picking one, so the link to it cannot be kept.
    pub(super) later: bool,
    pub(super) faces: PinnedFaces,
}

/// What a step did to the bodies of its input state.
#[derive(Debug)]
pub(super) struct Touched {
    /// The bodies the input state holds.
    pub(super) held: Vec<String>,
    /// Those the output state holds in another form.
    pub(super) changed: Vec<String>,
    /// Those the output state no longer holds.
    pub(super) gone: Vec<String>,
    /// Whether the output state holds a body the input state does not.
    pub(super) made: bool,
    /// The shapes of the bodies of the input and of the output state, where
    /// [`StateIndex::measure_touched`] read them.
    pub(super) before: Shapes,
    pub(super) after: Shapes,
}

/// The box and the volume of each body of a state that has them, by the body's id.
pub(super) type Shapes = BTreeMap<String, Shape>;

/// The measured shape of a body.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Shape {
    pub(super) bounds: Option<measures::StoredBox>,
    /// The volume of a solid and the error stated for it, in cubic millimeters.
    pub(super) volume: Option<(f64, f64)>,
}

/// Where a feature stands: its scope, the position before it and the position after it.
struct Place<'a> {
    scope: &'a DesignScope,
    /// Which of the scope's root timelines holds the feature.
    timeline: usize,
    before: Position,
    after: Position,
    /// The nearest feature before this one in its own container whose end state is this
    /// feature's input state: the members between that feature and this one (sketches,
    /// datums, spreadsheets, and steps without a stored result that leave every body) change no
    /// body. `None` when the walk back reaches the start of the container or a nested container.
    input_after: Option<FeatureId>,
}

/// A feature's walk-out row: the feature, the position before it, the position after it, and
/// the feature its input state follows.
type Walked = (FeatureId, Position, Position, Option<FeatureId>);

/// The members of `container` in order, nested containers flattened, as `(feature, the position
/// before it, the position after it, the feature its input state follows)`. `bodyless` holds the
/// features that never change a body.
fn walk(
    containers: &BTreeMap<&str, &Container>,
    bodyless: &BTreeSet<&str>,
    id: &ContainerId,
    seen: &mut BTreeSet<String>,
    out: &mut Vec<Walked>,
    positions: &mut BTreeMap<Position, usize>,
) {
    if !seen.insert(id.as_str().to_owned()) {
        return;
    }
    let Some(container) = containers.get(id.as_str()) else {
        return;
    };
    let members: Vec<&Member> = match container {
        Container::Ordered { members, .. } => members.iter().collect(),
        // No order is stated in a container of another kind, so no position before a member of
        // it is.
        Container::Unordered { .. } | Container::Unstated { .. } => return,
    };
    let mut before = Position::Start(id.clone());
    positions.insert(before.clone(), out.len());
    let mut anchor: Option<FeatureId> = None;
    for member in members {
        let after = Position::After(member.clone());
        match member {
            Member::Feature(feature) => {
                out.push((
                    feature.clone(),
                    before.clone(),
                    after.clone(),
                    anchor.clone(),
                ));
                if !bodyless.contains(feature.as_str()) {
                    anchor = Some(feature.clone());
                }
            }
            Member::Container(inner) => {
                walk(containers, bodyless, inner, seen, out, positions);
                anchor = None;
            }
        }
        positions.insert(after.clone(), out.len());
        before = after;
    }
}

/// Timeline positions shared by all output lookups in one projection.
pub(super) struct OutputIndex<'a> {
    places: BTreeMap<String, Place<'a>>,
    bodyless: BTreeSet<&'a str>,
    named: BTreeMap<&'a str, Vec<String>>,
    positions: BTreeMap<Position, usize>,
    new_body_births: BTreeMap<String, (String, usize)>,
    #[cfg(test)]
    names_read: usize,
}

impl<'a> OutputIndex<'a> {
    pub(super) fn new(ir: &'a CadIr) -> Self {
        let containers: BTreeMap<&str, &Container> = ir
            .design
            .containers
            .iter()
            .map(|container| (container.id().as_str(), container))
            .collect();
        // One pass over the name entries: the features any name says made a body, and the bodies
        // named as each feature's own result.
        let mut producers: BTreeSet<&str> = BTreeSet::new();
        let mut named: BTreeMap<&str, Vec<String>> = BTreeMap::new();
        #[cfg(test)]
        let names_read = std::cell::Cell::new(0_usize);
        for (entity, entry) in ir.design.names.entries() {
            #[cfg(test)]
            names_read.set(names_read.get() + 1);
            let Some(TopoName::Generated {
                kind: NameKind::Body,
                feature,
                role,
                ..
            }) = &entry.name
            else {
                continue;
            };
            producers.insert(feature.as_str());
            if let (EntityRef::Body(body), Some(GenerationRole::Body)) = (entity, role) {
                named
                    .entry(feature.as_str())
                    .or_default()
                    .push(body.as_str().to_owned());
            }
        }
        let stored: BTreeSet<&str> = ir
            .design
            .evaluations
            .iter()
            .filter(|evaluation| evaluation.content.is_some())
            .filter_map(|evaluation| match &evaluation.of {
                Evaluated::State(Position::After(Member::Feature(feature)))
                | Evaluated::Tool(feature) => Some(feature.as_str()),
                Evaluated::State(_) => None,
            })
            .collect();
        // Features that only state a sketch, a datum or a spreadsheet, and those that do nothing
        // to a body and store no result: the model after one is the model before it.
        let bodyless: BTreeSet<&str> = ir
            .design
            .features
            .iter()
            .filter(|feature| {
                !producers.contains(feature.id.as_str())
                    && (matches!(
                        feature.definition.operation,
                        FeatureOperation::Sketch(_)
                            | FeatureOperation::SpatialSketch(_)
                            | FeatureOperation::Spreadsheet(_)
                            | FeatureOperation::Datum(_)
                    ) || (!stored.contains(feature.id.as_str())
                        && (feature.suppressed == Some(Dimension::Literal(true))
                            || leaves_every_body(&feature.definition.operation))))
            })
            .map(|feature| feature.id.as_str())
            .collect();
        let mut places = BTreeMap::new();
        let mut positions = BTreeMap::new();
        let mut order = Vec::new();
        for scope in &ir.design.scopes {
            let first = order.len();
            let mut seen = BTreeSet::new();
            let mut timelines = Vec::new();
            for (timeline, root) in scope.roots.iter().enumerate() {
                walk(
                    &containers,
                    &bodyless,
                    root,
                    &mut seen,
                    &mut order,
                    &mut positions,
                );
                timelines.resize(order.len() - first, timeline);
            }
            for ((id, before, after, input_after), timeline) in
                order.iter().skip(first).zip(timelines)
            {
                // The scan returned the first occurrence, including across scopes.
                places.entry(id.as_str().to_owned()).or_insert(Place {
                    scope,
                    timeline,
                    before: before.clone(),
                    after: after.clone(),
                    input_after: input_after.clone(),
                });
            }
        }
        let new_bodies: BTreeSet<&str> = ir
            .design
            .features
            .iter()
            .filter_map(|feature| {
                let FeatureOperation::Extrude(extrude) = &feature.definition.operation else {
                    return None;
                };
                let output = serde_json::to_value(&extrude.output).ok()?;
                (output.pointer("/boolean/kind").and_then(Value::as_str) == Some("new_body"))
                    .then_some(feature.id.as_str())
            })
            .collect();
        let mut new_body_births = BTreeMap::new();
        for (producer, bodies) in &named {
            if !new_bodies.contains(producer) {
                continue;
            }
            let Some(place) = places.get(*producer) else {
                continue;
            };
            let Some(rank) = positions.get(&place.after) else {
                continue;
            };
            for body in bodies {
                new_body_births.insert(
                    body.clone(),
                    (place.scope.definition.as_str().to_owned(), *rank),
                );
            }
        }
        Self {
            bodyless,
            places,
            named,
            positions,
            new_body_births,
            #[cfg(test)]
            names_read: names_read.get(),
        }
    }

    #[cfg(test)]
    pub(super) fn final_outputs(&self, ir: &CadIr, feature: &str) -> Vec<String> {
        StateIndex::new(ir).final_outputs(feature)
    }

    pub(super) fn named_outputs(&self, feature: &str) -> Vec<String> {
        if self.bodyless.contains(feature) {
            return Vec::new();
        }
        self.named.get(feature).cloned().unwrap_or_default()
    }
}

/// The bodies a feature can have made when no stored state isolates it: those in the first
/// stored state from its end on that the last stored state before it does not hold.
pub(super) struct BodyWindow {
    pub(super) bodies: Vec<String>,
    /// The feature at whose end, or after whose end, that first state stands.
    pub(super) stored_after: String,
}

/// A position with a stored state, as [`StateIndex::windows`] meets it.
struct Stop<'s> {
    /// Counts the changes of scope up to here: a window ends with its scope.
    run: usize,
    scope: &'s DesignScope,
    position: &'s Position,
    closer: &'s str,
}

/// Where the window of one feature starts: the last stop before the feature's end, and the first
/// one from there on.
struct Span {
    run: usize,
    before: Option<usize>,
    next: usize,
}

/// The stored states that bound the [`BodyWindow`]s of some features.
#[derive(Default)]
pub(super) struct Windows<'s> {
    stops: Vec<Stop<'s>>,
    spans: BTreeMap<&'s str, Span>,
    /// For each stop, one no later than the first from it on that can bound a window: every
    /// stop between the two was read and cannot.
    readable: RefCell<Vec<usize>>,
}

/// Borrowed evaluation lookups. Keep source order within buckets, including duplicate ids:
/// the former scans selected the first matching record.
struct Evaluations<'a> {
    /// The scopes with any evaluation at all.
    scopes: BTreeSet<&'a str>,
    ids: BTreeMap<&'a str, &'a Evaluation>,
    /// The scopes and configurations with an evaluation that is not current.
    stale: BTreeSet<(&'a str, Option<&'a str>)>,
    /// The state evaluations of each position of a scope, those without content included.
    /// Ids that more than one evaluation states.
    repeated: BTreeSet<&'a str>,
    states: BTreeMap<(&'a str, u8, &'a str), Vec<&'a Evaluation>>,
    tools: BTreeMap<&'a str, Vec<&'a Evaluation>>,
    #[cfg(test)]
    visited: std::cell::Cell<usize>,
}

/// The scope and configuration an evaluation belongs to.
fn evaluated_in(evaluation: &Evaluation) -> (&str, Option<&str>) {
    (
        evaluation.scope.as_str(),
        evaluation.configuration.as_ref().map(|id| id.as_str()),
    )
}

fn position_key(position: &Position) -> (u8, &str) {
    match position {
        Position::Start(id) => (0, id.as_str()),
        Position::After(Member::Feature(id)) => (1, id.as_str()),
        Position::After(Member::Container(id)) => (2, id.as_str()),
    }
}

impl<'a> Evaluations<'a> {
    fn new(evaluations: &'a [Evaluation]) -> Self {
        let mut index = Self {
            scopes: evaluations.iter().map(|e| e.scope.as_str()).collect(),
            ids: BTreeMap::new(),
            stale: BTreeSet::new(),
            repeated: BTreeSet::new(),
            states: BTreeMap::new(),
            tools: BTreeMap::new(),
            #[cfg(test)]
            visited: std::cell::Cell::new(0),
        };
        for evaluation in evaluations {
            let first = *index
                .ids
                .entry(evaluation.id.as_str())
                .or_insert(evaluation);
            if evaluation.status != EvaluationStatus::Current {
                index.stale.insert(evaluated_in(evaluation));
            }
            if !std::ptr::eq(first, evaluation) {
                index.repeated.insert(evaluation.id.as_str());
            }
            match &evaluation.of {
                Evaluated::State(position) => {
                    let (kind, id) = position_key(position);
                    index
                        .states
                        .entry((evaluation.scope.as_str(), kind, id))
                        .or_default()
                        .push(evaluation);
                }
                Evaluated::Tool(feature) => {
                    index
                        .tools
                        .entry(feature.as_str())
                        .or_default()
                        .push(evaluation);
                }
            }
        }
        index
    }

    /// Every evaluation of the state at `position` in the scope's active configuration, in
    /// source order.
    fn states_at<'s>(
        &'s self,
        scope: &'s DesignScope,
        position: &'s Position,
    ) -> impl Iterator<Item = &'a Evaluation> + 's {
        let (kind, id) = position_key(position);
        self.states
            .get(&(scope.definition.as_str(), kind, id))
            .into_iter()
            .flatten()
            .copied()
            .filter(move |evaluation| {
                #[cfg(test)]
                self.visited.set(self.visited.get() + 1);
                evaluation.configuration == scope.active_configuration
            })
    }

    /// The first evaluation at `position` that stores a state.
    fn at(&self, scope: &DesignScope, position: &Position) -> Option<&'a Evaluation> {
        self.states_at(scope, position)
            .find(|evaluation| evaluation.content.is_some())
    }

    /// The evaluation at `position` when it is the only one there and stores a state.
    fn only(&self, scope: &DesignScope, position: &Position) -> Option<&'a Evaluation> {
        let mut found = self.states_at(scope, position);
        let evaluation = found.next()?;
        (found.next().is_none() && evaluation.content.is_some()).then_some(evaluation)
    }

    /// Whether any evaluation of the scope's active configuration is not current.
    fn any_stale(&self, scope: &DesignScope) -> bool {
        self.stale.contains(&(
            scope.definition.as_str(),
            scope.active_configuration.as_ref().map(|id| id.as_str()),
        ))
    }
}

/// The faces of each body of the final geometry, as borrowed ids. Each level keeps the ids
/// directly under it, so the index grows with the number of records however ids repeat, and a
/// repeated id reaches every record under it, as [`faces`] does.
struct FinalFaces<'a> {
    bodies: BTreeSet<&'a str>,
    regions: BTreeMap<&'a str, Vec<&'a str>>,
    shells: BTreeMap<&'a str, Vec<&'a str>>,
    faces: BTreeMap<&'a str, Vec<&'a str>>,
}

impl<'a> FinalFaces<'a> {
    fn new(topology: &'a Topology) -> Self {
        let mut index = Self {
            bodies: topology
                .bodies
                .iter()
                .map(|body| body.id.as_str())
                .collect(),
            regions: BTreeMap::new(),
            shells: BTreeMap::new(),
            faces: BTreeMap::new(),
        };
        for region in &topology.regions {
            index
                .regions
                .entry(region.body.as_str())
                .or_default()
                .push(region.id.as_str());
        }
        for shell in &topology.shells {
            index
                .shells
                .entry(shell.region.as_str())
                .or_default()
                .push(shell.id.as_str());
        }
        for face in &topology.faces {
            index
                .faces
                .entry(face.shell.as_str())
                .or_default()
                .push(face.id.as_str());
        }
        index
    }

    /// The ids of the faces of `body`.
    fn of(&self, body: &str) -> BTreeSet<&'a str> {
        let regions: BTreeSet<&str> = self
            .regions
            .get(body)
            .into_iter()
            .flatten()
            .copied()
            .collect();
        let shells: BTreeSet<&str> = regions
            .iter()
            .filter_map(|region| self.shells.get(region))
            .flatten()
            .copied()
            .collect();
        shells
            .iter()
            .filter_map(|shell| self.faces.get(shell))
            .flatten()
            .copied()
            .collect()
    }

    /// Whether `body` has exactly the faces `held` names.
    fn same(&self, body: &str, held: &BTreeSet<String>) -> bool {
        self.of(body)
            .into_iter()
            .eq(held.iter().map(String::as_str))
    }
}

/// Stored evaluation records shared by all feature and body reads of one immutable document.
/// The bounded cache lives only for the caller's conversion.
pub struct StateIndex<'a> {
    #[cfg(test)]
    resolve_calls: std::cell::Cell<usize>,
    ir: &'a CadIr,
    omitted: OmittedBodies,
    /// What the states of the whole design prove of this part of it, by step.
    born: BTreeMap<String, String>,
    /// What the reader only assumed of the bodies in the stored states.
    doubts: Doubts,
    /// The records of the current geometry, read when a doubt asks.
    ends: OnceCell<body_rows::Rows<'a>>,
    /// Whether the state of an evaluation holds a body only assumed there, by the evaluation.
    assumed: RefCell<BTreeMap<&'a str, bool>>,
    outputs: OutputIndex<'a>,
    evaluations: Evaluations<'a>,
    /// The resolved states read last, at most [`KEPT_STATES`] of them and, past
    /// [`FEWEST_KEPT_STATES`], at most `record_room` records.
    resolved: RefCell<BTreeMap<&'a str, Rc<StoredState>>>,
    record_room: usize,
    /// The ids in `resolved`, the one read last at the end.
    cache_order: RefCell<VecDeque<&'a str>>,
    /// The evaluations whose state cannot be composed, or whose base cannot.
    failed: RefCell<BTreeSet<&'a str>>,
    /// Built when a state is first resolved.
    chains: OnceCell<Chains<'a>>,
    resolver: RefCell<EvaluationResolver<'a>>,
    input_evaluations: BTreeMap<usize, Option<&'a Evaluation>>,
    /// The same evaluations by the scope that states them.
    scope_evaluations: BTreeMap<&'a str, BTreeMap<usize, Option<&'a Evaluation>>>,
    pinned_evaluations: BTreeMap<Position, Option<&'a Evaluation>>,
    /// The same by the scope that states them: another scope's state is another shape.
    scoped_positions: BTreeMap<(&'a str, Position), Option<&'a Evaluation>>,
    /// Built when a feature's outputs are first compared with the final geometry.
    final_faces: OnceCell<FinalFaces<'a>>,
    #[cfg(test)]
    final_faces_built: std::cell::Cell<usize>,
    /// The input state sampled last. A sample is a large JSON copy of a state, so only one is
    /// kept; readers ask for all samples of one state in a row.
    sampled: RefCell<Option<Sample>>,
}

/// The id of a composed state and its sampled input rows.
type Sample = (String, Option<Value>);

struct StoredState {
    /// The evaluation this state was composed for. Evaluations that change nothing share the
    /// state of their base, and with it this id.
    id: String,
    body_names: OnceCell<BTreeMap<String, Option<String>>>,
    body_faces: RefCell<BTreeMap<String, BTreeSet<String>>>,
    state: Rc<ResolvedState>,
    shared_records: OnceCell<Rc<Topology>>,
}

impl StoredState {
    /// The records this state holds in memory, a shared copy of them included.
    fn held_records(&self) -> usize {
        let held = record_count(self.state.records());
        if self.shared_records.get().is_some() {
            held.saturating_mul(2)
        } else {
            held
        }
    }

    /// Whether the state is small enough for its names to be read.
    fn reads_names(&self) -> bool {
        self.state.records().bodies.len() <= SAMPLED_EDGES
            && self.state.records().faces.len() <= SAMPLED_EDGES
            && self.state.names().len() <= SAMPLED_EDGES
    }

    fn faces(&self, body: &str) -> BTreeSet<String> {
        self.body_faces
            .borrow_mut()
            .entry(body.to_owned())
            .or_insert_with(|| faces(self.state.records(), body))
            .clone()
    }
}

impl<'a> StateIndex<'a> {
    /// Index the timeline once, sharing resolutions within a bounded conversion cache.
    pub fn new(ir: &'a CadIr) -> Self {
        let outputs = OutputIndex::new(ir);
        let mut input_evaluations = BTreeMap::new();
        let mut scope_evaluations: BTreeMap<&str, BTreeMap<usize, Option<&Evaluation>>> =
            BTreeMap::new();
        let mut pinned_evaluations = BTreeMap::new();
        let mut scoped_positions = BTreeMap::new();
        let active_scopes: BTreeSet<_> = ir
            .design
            .scopes
            .iter()
            .map(|scope| (&scope.definition, &scope.active_configuration))
            .collect();
        for evaluation in &ir.design.evaluations {
            let Evaluated::State(position) = &evaluation.of else {
                continue;
            };
            if evaluation.content.is_none()
                || !active_scopes.contains(&(&evaluation.scope, &evaluation.configuration))
            {
                continue;
            }
            let Some(rank) = outputs.positions.get(position) else {
                continue;
            };
            pinned_evaluations
                .entry(position.clone())
                .and_modify(|entry| *entry = None)
                .or_insert(Some(evaluation));
            scoped_positions
                .entry((evaluation.scope.as_str(), position.clone()))
                .and_modify(|entry| *entry = None)
                .or_insert(Some(evaluation));
            // Two evaluations at the same global boundary do not establish a unique input.
            input_evaluations
                .entry(*rank)
                .and_modify(|entry| *entry = None)
                .or_insert(Some(evaluation));
            scope_evaluations
                .entry(evaluation.scope.as_str())
                .or_default()
                .entry(*rank)
                .and_modify(|entry| *entry = None)
                .or_insert(Some(evaluation));
        }
        Self {
            #[cfg(test)]
            resolve_calls: std::cell::Cell::new(0),
            ir,
            omitted: OmittedBodies::of(ir),
            born: super::omitted::born(ir),
            doubts: Doubts::default(),
            ends: OnceCell::new(),
            assumed: RefCell::default(),
            outputs,
            evaluations: Evaluations::new(&ir.design.evaluations),
            resolved: RefCell::new(BTreeMap::new()),
            record_room: KEPT_RECORDS,
            cache_order: RefCell::new(VecDeque::new()),
            failed: RefCell::new(BTreeSet::new()),
            chains: OnceCell::new(),
            resolver: RefCell::new(ir.evaluation_resolver().with_max_cached_states(0)),
            input_evaluations,
            scope_evaluations,
            pinned_evaluations,
            scoped_positions,
            final_faces: OnceCell::new(),
            #[cfg(test)]
            final_faces_built: std::cell::Cell::new(0),
            sampled: RefCell::new(None),
        }
    }

    fn sampled_input(&self, state: &StoredState) -> Option<Value> {
        let mut kept = self.sampled.borrow_mut();
        if let Some((_, sample)) = kept.as_ref().filter(|(id, _)| *id == state.id) {
            return sample.clone();
        }
        // Free the last sample before the next one is built.
        *kept = None;
        #[cfg(test)]
        STATE_WORK.with_borrow_mut(|work| *work.sampled.entry(state.id.clone()).or_default() += 1);
        let sample = sample_input(state);
        *kept = Some((state.id.clone(), sample.clone()));
        sample
    }

    /// Drop the kept states and sample, once nothing more is read from them.
    pub(super) fn release_states(&self) {
        *self.sampled.borrow_mut() = None;
        self.resolved.borrow_mut().clear();
        self.cache_order.borrow_mut().clear();
    }

    fn chains(&self) -> &Chains<'a> {
        self.chains.get_or_init(|| {
            Chains::new(&self.evaluations.ids, |evaluation| {
                let position = match &evaluation.of {
                    Evaluated::State(position) => position,
                    Evaluated::Tool(feature) => &self.outputs.places.get(feature.as_str())?.after,
                };
                self.outputs.positions.get(position).copied()
            })
        })
    }

    /// Where `evaluation` comes when every state is read right after the one it is stored as a
    /// change of. Zero for one that has no state: nothing is composed for it.
    fn visit(&self, evaluation: Option<&Evaluation>) -> usize {
        evaluation
            .and_then(|evaluation| self.chains().visit(evaluation.id.as_str()))
            .unwrap_or_default()
    }

    /// When both states around `feature` are at hand, in the order of [`Self::visit`].
    pub(crate) fn step_visit(&self, feature: &str) -> usize {
        self.outputs.places.get(feature).map_or(0, |place| {
            [&place.before, &place.after]
                .into_iter()
                .map(|position| self.visit(self.evaluations.at(place.scope, position)))
                .max()
                .unwrap_or_default()
        })
    }

    /// The document whose states these are.
    pub(super) fn document(&self) -> &'a CadIr {
        self.ir
    }

    /// When the state just after `feature` is at hand.
    pub(super) fn after_visit(&self, feature: &str) -> usize {
        self.outputs.places.get(feature).map_or(0, |place| {
            self.visit(self.evaluations.at(place.scope, &place.after))
        })
    }

    /// When the state [`Self::input_may_hold_bodies`] reads is at hand.
    pub(super) fn nearest_visit(&self, feature: &str) -> usize {
        self.visit(self.nearest_to(feature).flatten())
    }

    /// When the state [`Self::result_topology_of`] samples is at hand.
    pub(crate) fn result_visit(&self, evaluation: &Evaluation) -> usize {
        self.visit(Some(evaluation))
    }

    /// When the state just before `feature` is at hand.
    pub(super) fn before_visit(&self, feature: &str) -> usize {
        self.outputs.places.get(feature).map_or(0, |place| {
            self.visit(self.evaluations.at(place.scope, &place.before))
        })
    }

    /// When the state [`Self::input_topology`] samples is at hand.
    pub(super) fn input_visit(&self, feature: &str) -> usize {
        self.visit(input_evaluation(self, feature, None))
    }

    /// When the state that `at` pins a selection to is at hand.
    pub(super) fn pinned_visit(&self, at: &Value) -> usize {
        let position = at
            .get("value")
            .and_then(|value| serde_json::from_value::<Position>(value.clone()).ok());
        self.visit(position.and_then(|at| self.pinned_evaluations.get(&at).copied().flatten()))
    }

    fn final_faces(&self) -> &FinalFaces<'a> {
        self.final_faces.get_or_init(|| {
            #[cfg(test)]
            self.final_faces_built.set(self.final_faces_built.get() + 1);
            FinalFaces::new(&self.ir.geometry)
        })
    }

    fn resolve(&self, evaluation: &Evaluation) -> Option<Rc<StoredState>> {
        #[cfg(test)]
        self.resolve_calls.set(self.resolve_calls.get() + 1);
        // Match cadmpeg's first-record semantics for duplicate evaluation ids.
        let evaluation = self.evaluations.ids.get(evaluation.id.as_str()).copied()?;
        if let Some(state) = self.kept(evaluation.id.as_str()) {
            return Some(state);
        }
        // Without a place in the chains its ancestry is cyclic, incomplete or too deep, which
        // refuses an evaluation that changes nothing too.
        self.chains().visit(evaluation.id.as_str())?;
        // Composition starts at the nearest ancestor still kept.
        let mut chain = Vec::new();
        let mut current = evaluation;
        let mut parent: Option<(&Evaluation, Rc<StoredState>)> = None;
        loop {
            if self.failed.borrow().contains(current.id.as_str()) {
                self.fail(&chain);
                return None;
            }
            if let Some(state) = self.kept(current.id.as_str()) {
                parent = Some((current, state));
                break;
            }
            chain.push(current);
            let StateBase::Evaluation(base) = &current.content.as_ref()?.base else {
                break;
            };
            current = self.evaluations.ids.get(base.as_str()).copied()?;
        }
        while let Some(item) = chain.pop() {
            let unchanged = item
                .content
                .as_ref()
                .is_some_and(|content| content.delta == StateDelta::default());
            let state = match &parent {
                Some((base, state))
                    if unchanged
                        && base.scope == item.scope
                        && base.configuration == item.configuration =>
                {
                    state.clone()
                }
                _ => {
                    let Some(state) = self.compose(item, parent.as_ref()) else {
                        chain.push(item);
                        self.fail(&chain);
                        return None;
                    };
                    state
                }
            };
            self.keep(item.id.as_str(), &state);
            parent = Some((item, state));
        }
        parent.map(|(_, state)| state)
    }

    /// The kept state of the evaluation `id`, now the one read last.
    fn kept(&self, id: &str) -> Option<Rc<StoredState>> {
        let state = self.resolved.borrow().get(id).cloned()?;
        let mut order = self.cache_order.borrow_mut();
        if let Some(held) = order
            .iter()
            .position(|held| *held == id)
            .and_then(|at| order.remove(at))
        {
            order.push_back(held);
        }
        Some(state)
    }

    /// Keep `state`, in place of the one not read for longest when there is no room.
    fn keep(&self, id: &'a str, state: &Rc<StoredState>) {
        let mut kept = self.resolved.borrow_mut();
        let mut order = self.cache_order.borrow_mut();
        // Bound retained states, including those that share one, to the resolver's own ceiling.
        while kept.len() >= KEPT_STATES
            || (kept.len() >= FEWEST_KEPT_STATES && kept_records(&kept, state) > self.record_room)
        {
            let Some(oldest) = order.pop_front() else {
                break;
            };
            kept.remove(oldest);
        }
        if kept.insert(id, state.clone()).is_none() {
            order.push_back(id);
        }
    }

    /// Remember that none of `chain` has a state, so that later reads do not try again.
    fn fail(&self, chain: &[&'a Evaluation]) {
        self.failed
            .borrow_mut()
            .extend(chain.iter().map(|evaluation| evaluation.id.as_str()));
    }

    fn compose(
        &self,
        item: &Evaluation,
        parent: Option<&(&'a Evaluation, Rc<StoredState>)>,
    ) -> Option<Rc<StoredState>> {
        #[cfg(test)]
        STATE_WORK.with_borrow_mut(|work| {
            *work
                .composed
                .entry(item.id.as_str().to_owned())
                .or_default() += 1;
        });
        let limits = ResourceLimits::default();
        let mut resolver = self.resolver.borrow_mut();
        let state = match parent {
            Some((base, state)) => {
                resolver.resolve_with_parent(&base.id, &state.state, &item.id, &limits)
            }
            None => resolver.resolve(&item.id, &limits),
        }
        .ok()?;
        Some(Rc::new(StoredState {
            id: item.id.as_str().to_owned(),
            body_names: OnceCell::new(),
            body_faces: RefCell::new(BTreeMap::new()),
            shared_records: OnceCell::new(),
            state: Rc::new(state),
        }))
    }

    /// Resolve a stored evaluation using this conversion's bounded shared cache.
    pub fn resolved_state(&self, evaluation: &Evaluation) -> Option<Rc<ResolvedState>> {
        self.resolve(evaluation).map(|stored| stored.state.clone())
    }

    fn hides(&self, evaluation: &Evaluation, state: &StoredState) -> bool {
        self.omitted
            .hides(evaluation.scope.as_str(), state.state.records())
    }

    fn omits_at(&self, scope: &DesignScope, position: &Position) -> bool {
        !self.omitted.is_empty()
            && self
                .evaluations
                .at(scope, position)
                .is_some_and(|evaluation| {
                    self.resolve(evaluation)
                        .is_some_and(|state| self.hides(evaluation, &state))
                })
    }

    fn omits_around(&self, place: &Place<'_>) -> bool {
        self.omits_at(place.scope, &place.before) || self.omits_at(place.scope, &place.after)
    }

    /// Where the state right before a step stands when only sketches and datums, which store none,
    /// lie between: after the step they follow, or at the start of the timeline when no step that
    /// can build a body comes before.
    fn earlier_position(&self, place: &Place<'_>) -> Option<Position> {
        match &place.input_after {
            Some(previous) => Some(Position::After(Member::Feature(previous.clone()))),
            None if self.opens_history(place) => timeline_start(place),
            None => None,
        }
    }

    /// Whether the state right before a step leaves bodies out and stands before the sketches and
    /// datums the step follows.
    fn omits_earlier(&self, place: &Place<'_>) -> bool {
        !self.omitted.is_empty()
            && self.evaluations.at(place.scope, &place.before).is_none()
            && self
                .earlier_position(place)
                .is_some_and(|earlier| self.omits_at(place.scope, &earlier))
    }

    /// Whether `evaluation` states every body of the model at its position: it and the states it
    /// builds on are current, and it leaves no body out.
    pub(crate) fn complete(&self, evaluation: &Evaluation) -> bool {
        !self.evaluations.repeated.contains(evaluation.id.as_str())
            && self.current(evaluation)
            && self
                .resolve(evaluation)
                .is_some_and(|state| !self.hides(evaluation, &state))
    }

    /// Whether the source says that states of `scope` leave bodies out.
    pub(crate) fn omits_in(&self, scope: &str) -> bool {
        self.omitted.concerns(scope)
    }

    /// Whether a stored state right before or after `feature` leaves bodies out, so that no
    /// comparison of the two says what the feature made or consumed.
    pub fn omits_bodies(&self, feature: &str) -> bool {
        self.outputs
            .places
            .get(feature)
            .is_some_and(|place| self.omits_around(place) || self.omits_earlier(place))
    }

    /// Bodies made by a feature, using the shared state resolutions.
    /// The bodies a feature's tool result names without stating any geometry for them. They
    /// prove which body the feature made, and nothing about its shape.
    pub(super) fn identity_results(&self, feature: &str) -> Vec<String> {
        let Some(place) = self.outputs.places.get(feature) else {
            return Vec::new();
        };
        let mut found = BTreeSet::new();
        for evaluation in self.evaluations.tools.get(feature).into_iter().flatten() {
            if evaluation.scope != place.scope.definition
                || evaluation.configuration != place.scope.active_configuration
            {
                continue;
            }
            let Some(state) = self.resolve(evaluation) else {
                continue;
            };
            for body in &state.state.records().bodies {
                let id = body.id.as_str();
                if state.faces(id).is_empty() {
                    found.insert(id.to_owned());
                }
            }
        }
        found.into_iter().collect()
    }

    pub fn made_by(&self, feature: &str) -> Vec<StateBody> {
        if self.outputs.bodyless.contains(feature) {
            return Vec::new();
        }
        // Where the states leave bodies out, only the tool's own result says what it made, and
        // the states themselves for a step that makes one body.
        let mut found = if self.omits_bodies(feature) {
            // The state before leaves bodies out too, so it decides nothing here: the body named
            // is the one proven to stand there first.
            self.born_beside_omitted(feature)
                .zip(self.outputs.places.get(feature))
                .map_or_else(Vec::new, |(born, place)| {
                    let mut made = new_after(self, place, || Some(BTreeSet::new()));
                    made.retain(|body| body.id == born);
                    made
                })
        } else {
            made_by_in(self, feature)
        };
        // A producer may have both a state-transition output and a separately
        // captured tool result. Neither form of evidence replaces the other.
        let seen: BTreeSet<String> = found.iter().map(|body| body.id.clone()).collect();
        found.extend(self.captured_by(feature, seen));
        found
    }

    /// Whether the state right after `feature` holds a body other than as the design ends, and no
    /// readable state says what stood before the step. It can have made that body or found it.
    pub fn may_have_made(&self, feature: &str) -> bool {
        !self.outputs.bodyless.contains(feature)
            && !self.omits_bodies(feature)
            && self.outputs.places.get(feature).is_some_and(|place| {
                self.known_before(place).is_none()
                    && !new_after(self, place, || Some(BTreeSet::new())).is_empty()
            })
    }

    /// `body` as the state right after `feature` holds it. `None` when that state shows no face
    /// of it, leaves bodies out, is out of date, or is not the only one there.
    pub fn stood_after(&self, feature: &str, body: &str) -> Option<StateBody> {
        if self.omits_bodies(feature) {
            return None;
        }
        let place = self.outputs.places.get(feature)?;
        let (evaluation, _, records) = self.proven_bodies(place.scope, &place.after)?;
        if records.faces(body).is_empty() {
            return None;
        }
        let evaluation = self.evaluations.ids.get(evaluation.as_str())?;
        let held = records.state.records();
        let body = held.bodies.iter().find(|held| held.id.as_str() == body)?;
        Some(self.state_body(evaluation, body))
    }

    /// The body `feature` made, where the states around it leave out the bodies of one stopped
    /// history. The decode names those, so any other one that first stands after the step is new
    /// there. The step can't have made a body left out as well, because it sweeps regions that
    /// hang together into one solid. With several stopped histories, one can return with a body the
    /// decode doesn't name while another leaves the step's own out. `None` where any of this is not
    /// certain.
    pub(crate) fn born_beside_omitted(&self, feature: &str) -> Option<String> {
        if let Some(body) = self.born.get(feature) {
            return Some(body.clone());
        }
        let place = self.outputs.places.get(feature)?;
        let omitted = self
            .omitted
            .of_one_history(place.scope.definition.as_str())?;
        let before = if self.evaluations.at(place.scope, &place.before).is_some() {
            place.before.clone()
        } else {
            Position::After(Member::Feature(place.input_after.clone()?))
        };
        let (_, before, _) = self.proven_bodies(place.scope, &before)?;
        let (_, after, _) = self.proven_bodies(place.scope, &place.after)?;
        let mut born = after
            .into_keys()
            .filter(|id| !before.contains_key(id) && !omitted.contains(id));
        let body = born.next()?;
        if born.next().is_some() {
            return None;
        }
        let step = self
            .ir
            .design
            .features
            .iter()
            .find(|step| step.id.as_str() == feature)?;
        sweeps_one_solid(&step.definition.operation).then_some(body)
    }

    /// The ids of the bodies `feature` made, and of their faces and edges, as far as the design
    /// stores them.
    pub(super) fn entities_made_by(&self, feature: &str) -> BTreeSet<String> {
        let mut found = BTreeSet::new();
        for body in self.made_by(feature) {
            if let Some(evaluation) = self.evaluations.ids.get(body.evaluation.as_str()) {
                if let Some(state) = self.resolve(evaluation) {
                    add_entities(state.state.records(), &body.id, &mut found);
                }
            }
            found.insert(body.id);
        }
        for body in self.final_outputs(feature) {
            add_entities(&self.ir.geometry, &body, &mut found);
            found.insert(body);
        }
        found
    }

    /// The state that stands right before a step. Sketches and datums store no state and change no
    /// body, so after them it is the state stored after the step they follow, or at the start of
    /// the timeline when no step that can build a body comes before. `None` when none is stored,
    /// or when the earlier one leaves bodies out.
    fn bodies_before(&self, place: &Place<'_>) -> Option<StateBodies> {
        if self.evaluations.at(place.scope, &place.before).is_some() {
            return bodies(self, place.scope, &place.before);
        }
        let earlier = self.earlier_position(place)?;
        if self.omits_at(place.scope, &earlier) {
            return None;
        }
        bodies(self, place.scope, &earlier)
    }

    /// The ids of the bodies the model holds right before a step. `None` when no readable state
    /// says, except before the first step that can build a body in a timeline that stores no
    /// state at its start: the model is empty there.
    fn known_before(&self, place: &Place<'_>) -> Option<BTreeSet<String>> {
        if let Some((_, before, _)) = self.bodies_before(place) {
            return Some(before.into_keys().collect());
        }
        let nothing_stored =
            |position: &Position| self.evaluations.at(place.scope, position).is_none();
        (nothing_stored(&place.before)
            && place.input_after.is_none()
            && self.opens_history(place)
            && timeline_start(place).is_none_or(|start| nothing_stored(&start)))
        .then(BTreeSet::new)
    }

    /// The bodies of the state at `position`, when it is the only one stored there and builds on
    /// current states alone. Any other state proves nothing about the model at that step.
    fn proven_bodies(&self, scope: &DesignScope, position: &Position) -> Option<StateBodies> {
        let mut stored = self
            .evaluations
            .states_at(scope, position)
            .filter(|evaluation| evaluation.content.is_some());
        let evaluation = stored.next()?;
        if stored.next().is_some()
            || self.evaluations.repeated.contains(evaluation.id.as_str())
            || !self.current(evaluation)
        {
            return None;
        }
        bodies(self, scope, position)
    }

    /// The bodies `feature` took out of the model, when the states stored around it show that it
    /// did nothing else to the list of bodies.
    pub(super) fn removed_bodies(&self, feature: &str) -> Option<Vec<String>> {
        let place = self.outputs.places.get(feature)?;
        let before = self.held_before(place)?;
        // The last step of a part has no stored state after it: the current model is that state.
        let after: BTreeSet<String> = match self.proven_bodies(place.scope, &place.after) {
            Some((_, after, _)) => after.into_keys().collect(),
            None if self.evaluations.at(place.scope, &place.after).is_none()
                && !self.evaluations.any_stale(place.scope) =>
            {
                self.step_state(place, true)
                    .ok()?
                    .records()
                    .bodies
                    .iter()
                    .map(|body| body.id.as_str().to_owned())
                    .collect()
            }
            None => return None,
        };
        if !after.iter().all(|id| before.contains(id)) {
            return None;
        }
        let removed: Vec<String> = before
            .into_iter()
            .filter(|id| !after.contains(id))
            .collect();
        (!removed.is_empty()).then_some(removed)
    }

    /// The bodies the model holds right before `feature`, or `None` when no stored state says,
    /// or the one there is out of date or not the only one.
    /// Sketches and datums before the step store no state of their own and change no body, so the
    /// state after the step before them is the input.
    fn held_before(&self, place: &Place<'_>) -> Option<BTreeSet<String>> {
        if self.omits_around(place) {
            return None;
        }
        let held = |position: &Position| {
            self.proven_bodies(place.scope, position)
                .map(|(_, bodies, _)| bodies.into_keys().collect::<BTreeSet<_>>())
        };
        if self.evaluations.at(place.scope, &place.before).is_some() {
            return held(&place.before);
        }
        if let Some(earlier) = &place.input_after {
            let earlier = Position::After(Member::Feature(earlier.clone()));
            // A body that state leaves out is not a new one.
            if self.omits_at(place.scope, &earlier) {
                return None;
            }
            return held(&earlier);
        }
        if !self.opens_history(place) {
            return None;
        }
        // Before the first step of a scope that can build a body, the model holds what the
        // state at the timeline's start states, and nothing where none is stored there.
        match timeline_start(place)
            .filter(|start| self.evaluations.at(place.scope, start).is_some())
        {
            Some(start) if self.omits_at(place.scope, &start) => None,
            Some(start) => held(&start),
            None => Some(BTreeSet::new()),
        }
    }

    /// The faces the model holds right before `feature`, or `None` when no stored state says.
    pub fn faces_before(&self, feature: &str) -> Option<BTreeSet<String>> {
        let place = self.outputs.places.get(feature)?;
        let Some(position) = self.input_position(place)? else {
            return Some(BTreeSet::new());
        };
        let (_, _, state) = bodies(self, place.scope, &position)?;
        let faces = &state.state.records().faces;
        Some(
            faces
                .iter()
                .map(|face| face.id.as_str().to_owned())
                .collect(),
        )
    }

    /// Where the state right before the step at `place` stands: `Some(None)` when the model holds
    /// nothing there, and `None` when no stored state says.
    fn input_position(&self, place: &Place<'_>) -> Option<Option<Position>> {
        if self.omits_around(place) {
            return None;
        }
        if self.evaluations.at(place.scope, &place.before).is_some() {
            return Some(Some(place.before.clone()));
        }
        if let Some(earlier) = &place.input_after {
            let earlier = Position::After(Member::Feature(earlier.clone()));
            return (!self.omits_at(place.scope, &earlier)).then_some(Some(earlier));
        }
        if !self.opens_history(place) {
            return None;
        }
        // Before the first step of a scope that can build a body, the model holds what the
        // state at the timeline's start states, and nothing where none is stored there.
        match timeline_start(place)
            .filter(|start| self.evaluations.at(place.scope, start).is_some())
        {
            Some(start) if self.omits_at(place.scope, &start) => None,
            start => Some(start),
        }
    }

    /// Whether no step of the scope that can build a body comes before `place`.
    fn opens_history(&self, place: &Place<'_>) -> bool {
        let Some(rank) = self.outputs.positions.get(&place.after) else {
            return false;
        };
        !self.outputs.places.iter().any(|(id, other)| {
            other.scope.definition == place.scope.definition
                && !self.outputs.bodyless.contains(id.as_str())
                && self
                    .outputs
                    .positions
                    .get(&other.after)
                    .is_none_or(|other| other < rank)
        })
    }

    /// The bodies stored states prove `feature` made. [`Self::made_by`] also reads a state before
    /// the step that is out of date or not the only one there; this one leaves out the bodies
    /// only such a state decides. What a captured result of
    /// the step's own tool holds is its own either way.
    pub fn proven_made_by(&self, feature: &str) -> Vec<StateBody> {
        let mut found = self.made_by(feature);
        let Some(place) = self.outputs.places.get(feature) else {
            return found;
        };
        let before = self.held_before(place);
        let tools: BTreeSet<String> = self
            .made_by_tool(feature)
            .into_iter()
            .map(|body| body.id)
            .collect();
        found.retain(|body| {
            tools.contains(&body.id)
                || before
                    .as_ref()
                    .is_some_and(|before| !before.contains(&body.id))
        });
        found
    }

    /// The one body `feature` added to the model, final or not, with the records of the state
    /// right after it. `None` when it added several or none, or when no state says.
    pub fn sole_new_body(&self, feature: &str) -> Option<(String, Rc<Topology>)> {
        let place = self.outputs.places.get(feature)?;
        let before = self.held_before(place)?;
        let (evaluation, after, _) = bodies(self, place.scope, &place.after)?;
        let mut new = after.into_keys().filter(|id| !before.contains(id));
        let body = new.next()?;
        if new.next().is_some() {
            return None;
        }
        Some((body, self.records(&evaluation)?))
    }

    /// Whether each body of `ids` stood right after `feature` exactly as the final geometry holds
    /// it, with every record it reaches. A later step that lists such a body as its result left
    /// it, in the end, as this feature made it. `false` when no state says, or the one there is
    /// out of date or not the only one.
    pub fn stands_as_final(&self, feature: &str, ids: &[&str]) -> bool {
        if ids.is_empty() || self.omits_bodies(feature) {
            return false;
        }
        let Some((then, last)) = self
            .outputs
            .places
            .get(feature)
            .and_then(|place| self.proven_bodies(place.scope, &place.after))
            .and_then(|(_, _, state)| body_records(state.state.records()))
            .zip(body_records(&self.ir.geometry))
        else {
            return false;
        };
        ids.iter().all(|id| {
            // A body without faces states no shape to compare.
            then.get(*id).is_some_and(|records| {
                !faces(&self.ir.geometry, id).is_empty() && last.get(*id) == Some(records)
            })
        })
    }

    /// The bodies `ids` as they stood right after `feature`, when a later step moved them or
    /// faces of them: the state holds the faces of the final geometry, some on another surface,
    /// or a body at another place. A step that moves faces keeps their identities, so the identities alone show no change. `None`
    /// when the state doesn't hold every one of the bodies that way, is out of date, or is not
    /// the only one there.
    pub fn stood_elsewhere(&self, feature: &str, ids: &[&str]) -> Option<Vec<StateBody>> {
        if self.omits_bodies(feature) {
            return None;
        }
        let place = self.outputs.places.get(feature)?;
        let (evaluation, after, records) = self.proven_bodies(place.scope, &place.after)?;
        let mut held = BTreeSet::new();
        let mut found = Vec::new();
        for id in ids {
            let faces = records.faces(id);
            if faces.is_empty() || !self.final_faces().same(id, &faces) {
                return None;
            }
            held.extend(faces);
            found.push(StateBody {
                id: (*id).to_owned(),
                name: after.get(*id)?.clone(),
                evaluation: evaluation.clone(),
                state_of: Some((*id).to_owned()),
            });
        }
        let placed = |topology: &Topology| {
            topology
                .bodies
                .iter()
                .filter(|body| ids.contains(&body.id.as_str()))
                .map(|body| {
                    Some((
                        body.id.to_string(),
                        serde_json::to_value(body.transform).ok()?,
                    ))
                })
                .collect::<Option<BTreeMap<String, Value>>>()
        };
        let shown =
            |topology: &Topology| Some((placed(topology)?, face_surfaces(topology, &held)?));
        (shown(records.state.records())? != shown(&self.ir.geometry)?).then_some(found)
    }

    /// The records of the state right after `feature`. `None` when no state says.
    pub fn records_after(&self, feature: &str) -> Option<Rc<Topology>> {
        let place = self.outputs.places.get(feature)?;
        let (evaluation, _, _) = bodies(self, place.scope, &place.after)?;
        self.records(&evaluation)
    }

    /// The bodies only a captured result of `feature`'s own tool holds: its complete result, as
    /// the producer stated it, rather than the state of the model where a later feature's input
    /// was sampled.
    pub fn made_by_tool(&self, feature: &str) -> Vec<StateBody> {
        self.captured_by(feature, BTreeSet::new())
    }

    fn captured_by(&self, feature: &str, mut seen: BTreeSet<String>) -> Vec<StateBody> {
        // A feature's unmerged tool can retain its full result after a later
        // input checkpoint replaces the model state at the same position.
        let Some(place) = self.outputs.places.get(feature) else {
            return Vec::new();
        };
        let tools = self
            .evaluations
            .tools
            .get(feature)
            .into_iter()
            .flatten()
            .copied()
            .filter(|evaluation| {
                matches!(&evaluation.of, Evaluated::Tool(id) if id.as_str() == feature)
                    && evaluation.scope == place.scope.definition
                    && evaluation.configuration == place.scope.active_configuration
            })
            .filter_map(|evaluation| Some((evaluation, self.resolve(evaluation)?)))
            .flat_map(|(evaluation, state)| {
                state
                    .state
                    .records()
                    .bodies
                    .iter()
                    .filter_map(|body| {
                        let id = body.id.as_str();
                        let held_faces = state.faces(id);
                        if held_faces.is_empty() {
                            return None;
                        }
                        let final_body = self.final_faces().bodies.contains(id);
                        if final_body && self.final_faces().same(id, &held_faces) {
                            return None;
                        }
                        Some(StateBody {
                            id: id.to_owned(),
                            name: body.name.clone(),
                            evaluation: evaluation.id.as_str().to_owned(),
                            state_of: final_body.then(|| id.to_owned()),
                        })
                    })
                    .collect::<Vec<_>>()
            })
            .filter(|body| seen.insert(body.id.clone()));
        tools.collect()
    }
    /// Bodies consumed by a feature, using the shared state resolutions.
    pub fn consumed_by(&self, feature: &str) -> Vec<StateBody> {
        consumed_by_in(self, feature)
    }
    /// A decoded body at the exact input position of a feature. This establishes
    /// its shape there; callers must prove it was unchanged at an earlier position.
    pub fn captured_input_body(&self, feature: &str, body: &str) -> Option<StateBody> {
        let place = self.outputs.places.get(feature)?;
        let mut captures = self.ir.design.evaluations.iter().filter(|evaluation| {
            evaluation.scope == place.scope.definition
                && evaluation.configuration == place.scope.active_configuration
                && evaluation.of == Evaluated::State(place.before.clone())
        });
        let capture = captures.next()?;
        if captures.next().is_some()
            || capture.status != cadmpeg_ir::design::evaluation::EvaluationStatus::Current
        {
            return None;
        }
        let (evaluation, held, records) = bodies(self, place.scope, &place.before)?;
        let name = held.get(body)?.clone();
        if records.faces(body).is_empty() {
            return None;
        }
        Some(StateBody {
            id: body.to_owned(),
            name,
            evaluation,
            state_of: Some(body.to_owned()),
        })
    }

    /// Records of a stored evaluation, resolved once for this index.
    pub fn records(&self, id: &str) -> Option<Rc<Topology>> {
        let evaluation = self.evaluations.ids.get(id)?;
        let state = self.resolve(evaluation)?;
        Some(
            state
                .shared_records
                .get_or_init(|| Rc::new(state.state.records().clone()))
                .clone(),
        )
    }
    /// The whole input shape of a fillet or chamfer as JSON. It copies every record of that
    /// state, so ask [`Self::blend_input_holds_edges`] when only the picks matter.
    pub fn blend_input(&self, feature: &str) -> Option<Value> {
        let state = self.resolve(input_evaluation(self, feature, None)?)?;
        serde_json::to_value(state.state.records()).ok()
    }
    /// Whether the input shape of a fillet or chamfer holds every edge in `edges`.
    pub fn blend_input_holds_edges(&self, feature: &str, edges: &BTreeSet<&str>) -> bool {
        let Some(state) =
            input_evaluation(self, feature, None).and_then(|evaluation| self.resolve(evaluation))
        else {
            return false;
        };
        let held: BTreeSet<&str> = state
            .state
            .records()
            .edges
            .iter()
            .map(|edge| edge.id.as_str())
            .filter(|id| edges.contains(id))
            .collect();
        held.len() == edges.len()
    }
    /// Records held by a historical body.
    pub fn topology(&self, body: &StateBody) -> Option<Topology> {
        let evaluation = self.evaluations.ids.get(body.evaluation.as_str())?;
        Some(self.resolve(evaluation)?.state.records().clone())
    }
    pub(super) fn final_outputs(&self, feature: &str) -> Vec<String> {
        if self.outputs.bodyless.contains(feature) {
            return Vec::new();
        }
        final_outputs_at(self, self.outputs.places.get(feature))
    }
    /// The bodies first appearing after the last step that changes bodies. A Fusion file stores
    /// no state after that step: the current model is its end state. Nothing is claimed unless
    /// the state before the step is stored too, or no earlier step can have built a body.
    fn born_into_current(&self, place: &Place<'a>) -> Vec<String> {
        let fusion = self.ir.source.as_ref().map(|source| source.format()) == Some("f3d");
        if !fusion || self.evaluations.any_stale(place.scope) {
            return Vec::new();
        }
        let Some(current) = self.current_after(place) else {
            return Vec::new();
        };
        let Some(before) = self.known_before(place) else {
            return Vec::new();
        };
        current
            .bodies
            .iter()
            .filter(|body| !place.scope.unproduced.contains(*body))
            .map(|body| body.as_str())
            .filter(|id| !before.contains(*id) && self.final_faces().bodies.contains(*id))
            .map(str::to_owned)
            .collect()
    }

    /// The scope's one current state, when it is the state right after `place`: at its
    /// position, or past nothing but steps that never change a body, with no state stored
    /// anywhere on the way.
    fn current_after(&self, place: &Place<'a>) -> Option<&'a CurrentState> {
        let scope: &'a DesignScope = place.scope;
        let [current] = scope.current.as_slice() else {
            return None;
        };
        if current.status != EvaluationStatus::Current {
            return None;
        }
        let mut at = &place.after;
        for _ in 0..=self.outputs.places.len() {
            if self.evaluations.states_at(scope, at).next().is_some() {
                return None;
            }
            if current.at == *at {
                if !self.omitted.is_empty() {
                    let state = self.ir.resolved_current_state(&scope.definition, at).ok()?;
                    if self
                        .omitted
                        .hides(scope.definition.as_str(), state.records())
                    {
                        return None;
                    }
                }
                return Some(current);
            }
            let (_, next) = self.outputs.places.iter().find(|(id, other)| {
                other.scope.definition == scope.definition
                    && self.outputs.bodyless.contains(id.as_str())
                    && other.before == *at
            })?;
            at = &next.after;
        }
        None
    }
    /// Body identities explicitly named as outputs of this feature, including
    /// modified bodies that already existed in its input state.
    pub fn named_outputs(&self, feature: &str) -> Vec<String> {
        if self.outputs.bodyless.contains(feature) {
            return Vec::new();
        }
        let local = self
            .outputs
            .places
            .get(feature)
            .and_then(|place| self.evaluations.at(place.scope, &place.after))
            .and_then(|evaluation| self.resolve(evaluation))
            .filter(|state| state.reads_names())
            .map(|state| {
                state
                    .state
                    .names()
                    .iter()
                    .filter_map(|(entity, entry)| {
                        let EntityRef::Body(body) = entity else {
                            return None;
                        };
                        let name = serde_json::to_value(&entry.name).ok()?;
                        (name.pointer("/value/feature").and_then(Value::as_str) == Some(feature))
                            .then(|| body.as_str().to_owned())
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        if local.is_empty() {
            self.outputs.named_outputs(feature)
        } else {
            local
        }
    }
    /// A unique join witnessed by adjacent stored states: one body gains faces
    /// while retaining an earlier face, and every other body's face inventory stays put.
    pub fn unique_join(&self, feature: &str) -> Option<String> {
        if self.outputs.bodyless.contains(feature) {
            return None;
        }
        let place = self.outputs.places.get(feature)?;
        if self.omits_around(place) {
            return None;
        }
        let (_, before, input) = bodies(self, place.scope, &place.before)?;
        let (_, after, output) = bodies(self, place.scope, &place.after)?;
        if before.is_empty() || !before.keys().eq(after.keys()) {
            return None;
        }
        let mut target = None;
        for id in before.keys() {
            let old = input.faces(id);
            let new = output.faces(id);
            if old == new {
                continue;
            }
            if target.is_some() || old.is_disjoint(&new) || new.difference(&old).next().is_none() {
                return None;
            }
            target = Some(id.clone());
        }
        target
    }

    /// Whether adjacent stored states show that a join merged nothing: every earlier body keeps
    /// exactly its faces, and the step adds at least one body, made of new faces only. A program
    /// that merges only bodies that touch leaves the others apart like this.
    pub(super) fn joins_nothing(&self, feature: &str) -> bool {
        self.separate_bodies(feature).unwrap_or(false)
    }

    fn separate_bodies(&self, feature: &str) -> Option<bool> {
        if self.outputs.bodyless.contains(feature) {
            return None;
        }
        let place = self.outputs.places.get(feature)?;
        if self.omits_around(place) {
            return None;
        }
        // The state before may stand in front of the sketches the step follows.
        let (_, before, input) = self.bodies_before(place)?;
        let stored = bodies(self, place.scope, &place.after).map(|(_, _, state)| state);
        let output = match &stored {
            Some(stored) => stored.state.clone(),
            None => self.finished_after(place)?,
        };
        let output = output.records();
        let after: BTreeSet<&str> = output.bodies.iter().map(|body| body.id.as_str()).collect();
        // The names are at hand; the faces are only read where a body was added.
        if before.is_empty()
            || after.len() <= before.len()
            || !before.keys().all(|id| after.contains(id.as_str()))
        {
            return Some(false);
        }
        let mut earlier = BTreeSet::new();
        for id in before.keys() {
            let kept = input.faces(id);
            if kept.is_empty() || kept != faces(output, id) {
                return Some(false);
            }
            earlier.extend(kept);
        }
        Some(
            after
                .iter()
                .filter(|id| !before.contains_key(**id))
                .all(|id| {
                    let added = faces(output, id);
                    !added.is_empty() && added.is_disjoint(&earlier)
                }),
        )
    }

    /// The finished model, when it is the state right after `place`. A source that stores the
    /// states before its last step only has no other state there.
    fn finished_after(&self, place: &Place<'a>) -> Option<Rc<ResolvedState>> {
        if self.evaluations.any_stale(place.scope) {
            return None;
        }
        let current = self.current_after(place)?;
        self.ir
            .resolved_current_state(&place.scope.definition, &current.at)
            .ok()
            .map(Rc::new)
    }

    /// The modified bodies, using the feature's timeline endpoints rather than the storage
    /// base (which may point forward in the timeline). Where several bodies changed, each of
    /// them has to gain a wall of the hole.
    pub(super) fn hole_targets(&self, feature: &str) -> Result<Vec<String>, String> {
        let missing = "its input or output state is missing";
        let place = self.outputs.places.get(feature).ok_or(missing)?;
        if self.omits_around(place) {
            return Err("its input or output state leaves bodies out".into());
        }
        let input = self.sole_current_state(place.scope, &place.before, "input")?;
        let output = self.sole_current_state(place.scope, &place.after, "output")?;
        // A saved free edge is a body of its own, which no hole changes.
        let solid = |state: &StoredState| {
            let records = state.state.records();
            let wires = hole_change::wires(records);
            let mut bodies = body_records(records)?;
            bodies.retain(|id, _| !wires.contains(id));
            Some(bodies)
        };
        let old = solid(&input).ok_or(missing)?;
        let new = solid(&output).ok_or(missing)?;
        if !old.keys().eq(new.keys()) {
            return Err("a body appeared or vanished across the hole".into());
        }
        let targets: Vec<String> = old
            .iter()
            .filter(|(id, records)| new.get(*id) != Some(*records))
            .map(|(id, _)| id.clone())
            .collect();
        let (before, after) = (input.state.records(), output.state.records());
        match targets.as_slice() {
            [] => Err("no body changed across the hole".into()),
            [_] => Ok(targets),
            several => {
                if several
                    .iter()
                    .all(|body| hole_change::gains_wall(before, after, body))
                {
                    Ok(targets)
                } else {
                    Err("several bodies changed across the hole, and not each of them gained a wall of it".into())
                }
            }
        }
    }

    /// The input bodies a step changed, read from the stored states on each side of it. A body
    /// that appears or vanishes across the step leaves the answer open.
    pub(super) fn changed_bodies(&self, feature: &str) -> Result<Vec<String>, String> {
        let touched = self.touched_bodies(feature)?;
        if touched.made || !touched.gone.is_empty() {
            return Err("a body appeared or vanished across the step".into());
        }
        if touched.changed.is_empty() {
            return Err("the stored states show no body changed by this step".into());
        }
        Ok(touched.changed)
    }

    /// Whether the states stored on each side of `feature` hold the same bodies, record for record
    /// and at the same place, saved free edges left out. A state that is not stored, not current, not readable or leaves
    /// bodies out proves nothing.
    pub fn changes_nothing(&self, feature: &str) -> bool {
        let same = || {
            let place = self.outputs.places.get(feature)?;
            let touched = self.touched_bodies(feature).ok()?;
            let (before, after) = (
                self.step_state(place, false).ok()?,
                self.step_state(place, true).ok()?,
            );
            // A saved free edge is held as a wire body, but no step takes, makes or changes one.
            let bodies = |state: &ResolvedState| -> BTreeSet<String> {
                let bodies = state.records().bodies.iter();
                bodies
                    .filter(|body| body.kind != cadmpeg_ir::topology::BodyKind::Wire)
                    .map(|body| body.id.as_str().to_owned())
                    .collect()
            };
            let held = bodies(&before);
            let kept = !held.is_empty()
                && held == bodies(&after)
                && !touched.changed.iter().any(|body| held.contains(body));
            Some(
                kept && before.poses() == after.poses()
                    && before.instance_bodies() == after.instance_bodies(),
            )
        };
        same() == Some(true)
    }

    /// Takes what the reader reported as assumed, for [`Self::rests_on_assumed`].
    pub(crate) fn doubt(&mut self, doubts: Doubts) {
        self.doubts = doubts;
        self.assumed.take();
    }

    /// Whether a comparison of the stored shapes on both sides of `feature` rests on a body the
    /// reader only assumed there. A body that both sides state in a shape of its own counts.
    pub(crate) fn rests_on_assumed(&self, feature: &str) -> bool {
        if self.doubts.is_empty() {
            return false;
        }
        if self.doubts.unread() {
            return true;
        }
        let Some(place) = self.outputs.places.get(feature) else {
            return false;
        };
        [false, true].into_iter().any(|after| {
            // The current geometry itself is no assumption, and a side that is not stored gives
            // no comparison.
            let Ok(Side::Stored(evaluation)) = self.step_side(place, after) else {
                return false;
            };
            let known = self.assumed.borrow().get(evaluation.id.as_str()).copied();
            known.unwrap_or_else(|| {
                self.resolve(evaluation)
                    .is_some_and(|stored| self.note_assumed(evaluation, stored.state.records()))
            })
        })
    }

    /// Whether `records`, the state of `evaluation`, holds a body the reader only assumed there.
    /// The answer is kept for [`Self::rests_on_assumed`]: states are stored as changes of each
    /// other, so one is asked about while it is at hand.
    pub(crate) fn note_assumed(&self, evaluation: &'a Evaluation, records: &Topology) -> bool {
        if self.doubts.is_empty() || self.doubts.unread() {
            return self.doubts.unread();
        }
        if let Some(known) = self.assumed.borrow().get(evaluation.id.as_str()) {
            return *known;
        }
        let ends = self
            .ends
            .get_or_init(|| body_rows::Rows::new(&self.ir.geometry));
        let held = OnceCell::new();
        let assumed = records.bodies.iter().any(|body| {
            let id = body.id.as_str();
            if !ends.holds(id) {
                return self.doubts.lingers(id);
            }
            // References that do not read are no proof that the state has a shape of its own.
            self.doubts.inherits(id)
                && held
                    .get_or_init(|| body_rows::Rows::new(records))
                    .same_body(ends, id)
                    .unwrap_or(true)
        });
        self.assumed
            .borrow_mut()
            .insert(evaluation.id.as_str(), assumed);
        assumed
    }

    /// What a step did to the bodies of its input, read from the stored states on each side.
    pub(super) fn touched_bodies(&self, feature: &str) -> Result<Touched, String> {
        let missing = "its input or output state is missing";
        let place = self.outputs.places.get(feature).ok_or(missing)?;
        if self.evaluations.any_stale(place.scope) {
            return Err("a stored state of its component is not current".into());
        }
        let input = self.step_state(place, false)?;
        let output = self.step_state(place, true)?;
        let ids = |state: &ResolvedState| -> BTreeSet<String> {
            let bodies = state.records().bodies.iter();
            bodies.map(|body| body.id.as_str().to_owned()).collect()
        };
        let (old, new) = (ids(&input), ids(&output));
        let mut changed = Vec::new();
        // States that change nothing share one geometry.
        if !Rc::ptr_eq(&input, &output) {
            let before = body_rows::Rows::new(input.records());
            let after = body_rows::Rows::new(output.records());
            for id in old.intersection(&new) {
                if !before.same_body(&after, id).ok_or(missing)? {
                    changed.push(id.clone());
                }
            }
        }
        // Every test that asks also compares complete copies of the records.
        #[cfg(test)]
        if let (Some(before), Some(after)) = (
            body_records(input.records()),
            body_records(output.records()),
        ) {
            let copies: Vec<String> = before
                .iter()
                .filter(|(id, records)| after.get(*id).is_some_and(|after| after != *records))
                .map(|(id, _)| id.clone())
                .collect();
            assert_eq!(changed, copies, "{feature}");
        }
        Ok(Touched {
            changed,
            gone: old.difference(&new).cloned().collect(),
            made: !new.is_subset(&old),
            held: old.into_iter().collect(),
            before: Shapes::new(),
            after: Shapes::new(),
        })
    }

    /// Adds the shapes of the bodies on each side of the step to `touched`.
    pub(super) fn measure_touched(&self, feature: &str, touched: &mut Touched) {
        let Some(place) = self.outputs.places.get(feature) else {
            return;
        };
        let shapes = |after| {
            self.step_state(place, after)
                .map(|state| measures::shapes(self.ir, state.records().clone()))
                .unwrap_or_default()
        };
        touched.before = shapes(false);
        touched.after = shapes(true);
    }

    /// The state `feature` starts from, when the design stores exactly one there, no stored state
    /// of its component is out of date, and it leaves no body out.
    pub(super) fn input_state(&self, feature: &str) -> Option<Rc<ResolvedState>> {
        let place = self.outputs.places.get(feature)?;
        if self.evaluations.any_stale(place.scope) {
            return None;
        }
        self.step_state(place, false).ok()
    }

    /// The state just before a step, or just after it. Only steps that never change a body
    /// may lie between the step and the state read.
    fn step_state(&self, place: &Place<'a>, after: bool) -> Result<Rc<ResolvedState>, String> {
        match self.step_side(place, after)? {
            Side::Stored(evaluation) => self
                .resolve(evaluation)
                .map(|stored| stored.state.clone())
                .ok_or_else(|| "its input or output state is missing".to_owned()),
            Side::Current(state) => Ok(state),
        }
    }

    /// Where [`Self::step_state`] reads the state.
    fn step_side(&self, place: &Place<'a>, after: bool) -> Result<Side<'a>, String> {
        let missing = || "its input or output state is missing".to_owned();
        let side = if after { "output" } else { "input" };
        let scope = place.scope;
        let mut at = if after { &place.after } else { &place.before };
        for _ in 0..=self.outputs.places.len() {
            if self.omits_at(scope, at) {
                return Err(format!("its {side} state leaves bodies out"));
            }
            if self.evaluations.at(scope, at).is_some() {
                return self
                    .sole_current_evaluation(scope, at, side)
                    .map(Side::Stored);
            }
            if let [current] = scope.current.as_slice() {
                if after && current.at == *at && current.status == EvaluationStatus::Current {
                    let state = self
                        .ir
                        .resolved_current_state(&scope.definition, at)
                        .map_err(|_| missing())?;
                    if self
                        .omitted
                        .hides(scope.definition.as_str(), state.records())
                    {
                        return Err(format!("its {side} state leaves bodies out"));
                    }
                    return Ok(Side::Current(Rc::new(state)));
                }
            }
            let (_, neighbour) = self
                .outputs
                .places
                .iter()
                .find(|(id, other)| {
                    other.scope.definition == scope.definition
                        && self.outputs.bodyless.contains(id.as_str())
                        && if after {
                            other.before == *at
                        } else {
                            other.after == *at
                        }
                })
                .ok_or_else(missing)?;
            at = if after {
                &neighbour.after
            } else {
                &neighbour.before
            };
        }
        Err(missing())
    }

    /// The only stored state of `scope` at `position`, when it is current.
    fn sole_current_state(
        &self,
        scope: &DesignScope,
        position: &Position,
        side: &str,
    ) -> Result<Rc<StoredState>, String> {
        let evaluation = self.sole_current_evaluation(scope, position, side)?;
        self.resolve(evaluation)
            .ok_or_else(|| "its input or output state is missing".to_owned())
    }

    /// The evaluation [`Self::sole_current_state`] reads.
    fn sole_current_evaluation(
        &self,
        scope: &DesignScope,
        position: &Position,
        side: &str,
    ) -> Result<&'a Evaluation, String> {
        let missing = || "its input or output state is missing".to_owned();
        let mut stored = self
            .evaluations
            .states_at(scope, position)
            .filter(|evaluation| evaluation.content.is_some());
        let evaluation = stored.next().ok_or_else(missing)?;
        if stored.next().is_some() {
            return Err(format!(
                "its {side} state is ambiguous: several states are stored there"
            ));
        }
        if evaluation.status != cadmpeg_ir::design::evaluation::EvaluationStatus::Current {
            return Err(format!("its {side} state is not current"));
        }
        Ok(evaluation)
    }

    /// Exact equality of two uniquely stored, current states, including topology,
    /// names, ownership, membership, and placements. Missing content is no proof.
    pub(super) fn unchanged(&self, feature: &str) -> bool {
        let Some(place) = self.outputs.places.get(feature) else {
            return false;
        };
        // A stale base is not evidence, even if the endpoint claims to be current.
        if self.evaluations.any_stale(place.scope) {
            return false;
        }
        let unique = |position: &Position| {
            self.evaluations
                .only(place.scope, position)
                .and_then(|evaluation| self.resolve(evaluation))
        };
        if self.omits_around(place) {
            return false;
        }
        match (unique(&place.before), unique(&place.after)) {
            (Some(before), Some(after)) => before.state == after.state,
            _ => false,
        }
    }

    /// Complete retained output inventory, without substituting final geometry.
    pub fn result_bodies(&self, feature: &str) -> Option<Vec<StateBody>> {
        let place = self.outputs.places.get(feature)?;
        if self.omits_at(place.scope, &place.after) {
            return None;
        }
        let (evaluation, held, records) = bodies(self, place.scope, &place.after)?;
        if held.is_empty()
            || held.len() > 10_000
            || held.keys().any(|id| records.faces(id).is_empty())
        {
            return None;
        }
        Some(
            held.into_iter()
                .map(|(id, name)| StateBody {
                    state_of: Some(id.clone()),
                    id,
                    name,
                    evaluation: evaluation.clone(),
                })
                .collect(),
        )
    }

    /// The bodies that exist right after `feature` and not right before it, final or not.
    /// `None` when no readable state says what the model held before it.
    pub(super) fn new_bodies(&self, feature: &str) -> Option<Vec<String>> {
        let place = self.outputs.places.get(feature)?;
        if self.omits_around(place) || self.omits_earlier(place) {
            return None;
        }
        let (_, after, _) = bodies(self, place.scope, &place.after)?;
        let before = self.known_before(place)?;
        Some(
            after
                .into_keys()
                .filter(|id| !before.contains(id))
                .collect(),
        )
    }

    #[cfg(test)]
    fn body_windows(&self, named: &BTreeSet<&str>) -> BTreeMap<String, BodyWindow> {
        let windows = self.windows(named);
        named
            .iter()
            .filter_map(|id| Some(((*id).to_owned(), self.body_window(&windows, id)?)))
            .collect()
    }

    /// Where the [`BodyWindow`] of each feature of `named` is read, in one walk over the
    /// timelines. No state is resolved for it.
    pub(super) fn windows(&self, named: &BTreeSet<&str>) -> Windows<'_> {
        let mut windows = Windows::default();
        if named.is_empty() {
            return windows;
        }
        let mut order: Vec<_> = self
            .outputs
            .places
            .iter()
            .filter_map(|(id, place)| {
                Some((
                    self.outputs.positions.get(&place.after)?,
                    id.as_str(),
                    place,
                ))
            })
            .collect();
        order.sort_unstable_by_key(|(rank, ..)| **rank);
        let mut scope = None;
        let mut run = 0_usize;
        let mut last = None;
        let mut previous = "";
        for (_, id, place) in order {
            if scope != Some(&place.scope.definition) {
                scope = Some(&place.scope.definition);
                run = run.saturating_add(1);
                last = None;
            }
            for (position, closer) in [(&place.before, previous), (&place.after, id)] {
                let next = windows.stops.len();
                if position == &place.after && named.contains(id) {
                    windows.spans.insert(
                        id,
                        Span {
                            run,
                            before: last,
                            next,
                        },
                    );
                }
                if self.evaluations.at(place.scope, position).is_some() {
                    last = Some(next);
                    windows.stops.push(Stop {
                        run,
                        scope: place.scope,
                        position,
                        closer,
                    });
                }
            }
            previous = id;
        }
        windows.readable = RefCell::new((0..windows.stops.len()).collect());
        windows
    }

    /// When the states on both sides of the window of `feature` are at hand.
    pub(super) fn window_visit(&self, windows: &Windows<'_>, feature: &str) -> usize {
        let Some(span) = windows.spans.get(feature) else {
            return 0;
        };
        [span.before, Some(span.next)]
            .into_iter()
            .flatten()
            .filter_map(|at| windows.stops.get(at))
            .filter(|stop| stop.run == span.run)
            .map(|stop| self.visit(self.evaluations.at(stop.scope, stop.position)))
            .max()
            .unwrap_or_default()
    }

    /// The [`BodyWindow`] of `feature`, when a stored state follows it.
    pub(super) fn body_window(&self, windows: &Windows<'_>, feature: &str) -> Option<BodyWindow> {
        let span = windows.spans.get(feature)?;
        let held = |stop: &Stop<'_>| -> Option<BTreeSet<String>> {
            // A state that leaves bodies out bounds no window: what it lacks would read as new.
            if self.omits_at(stop.scope, stop.position) {
                return None;
            }
            Some(
                bodies(self, stop.scope, stop.position)?
                    .1
                    .into_keys()
                    .collect(),
            )
        };
        let before = match span.before.and_then(|at| windows.stops.get(at)) {
            Some(stop) if self.omits_at(stop.scope, stop.position) => return None,
            Some(stop) => held(stop).unwrap_or_default(),
            None => BTreeSet::new(),
        };
        let mut passed = Vec::new();
        let mut at = span.next;
        let found = loop {
            // Past the states an earlier window found to bound nothing.
            let known = windows.readable.borrow().get(at).copied();
            let Some(stop) = known
                .and_then(|known| windows.stops.get(known))
                .filter(|stop| stop.run == span.run)
            else {
                break None;
            };
            passed.push(at);
            at = known?;
            if let Some(after) = held(stop) {
                break Some((stop.closer, after));
            }
            passed.push(at);
            at = at.saturating_add(1);
        };
        let mut readable = windows.readable.borrow_mut();
        for skipped in passed {
            if let Some(entry) = readable.get_mut(skipped) {
                *entry = at;
            }
        }
        let (closer, after) = found?;
        Some(BodyWindow {
            bodies: after.difference(&before).cloned().collect(),
            stored_after: closer.to_owned(),
        })
    }

    /// Complete new-body inventory at an import, including unchanged final bodies.
    /// A missing input checkpoint is safe only at the container start.
    pub(super) fn imported_outputs(&self, feature: &str) -> Option<BTreeSet<String>> {
        let place = self.outputs.places.get(feature)?;
        if self.omits_around(place) {
            return None;
        }
        let (_, after, _) = bodies(self, place.scope, &place.after)?;
        let before = match bodies(self, place.scope, &place.before) {
            Some((_, held, _)) => held,
            None if matches!(place.before, Position::Start(_)) => BTreeMap::new(),
            None => return None,
        };
        Some(
            after
                .into_keys()
                .filter(|id| !before.contains_key(id))
                .collect(),
        )
    }

    /// The one body the state right after `feature` holds, when the feature made or changed it:
    /// the complete result of that step, before any later feature. `None` when the state is not
    /// stored, is stored twice, is not current, holds no body or several, or equals the state
    /// before the feature. A body with the faces of a final body is refused too: a source can
    /// bind its final geometry to an earlier state, which says nothing about this step's shape.
    pub fn sole_result(&self, feature: &str) -> Option<StateBody> {
        self.stored_result(feature).ok()
    }

    /// [`Self::sole_result`], with the reason when there is none.
    pub fn stored_result(&self, feature: &str) -> Result<StateBody, ResultGap> {
        if self.outputs.bodyless.contains(feature) {
            return Err(ResultGap::NoBody);
        }
        let place = self.outputs.places.get(feature).ok_or(ResultGap::Missing)?;
        // A state that leaves bodies out holds no "one body", and cannot say the step changed it.
        if self.omits_around(place) {
            return Err(ResultGap::LeavesOut);
        }
        let (evaluation, state) = self.state_after(place)?;
        let body = match state.state.records().bodies.as_slice() {
            [body] => body,
            [] => return Err(ResultGap::NoBody),
            several => return Err(ResultGap::Several(several.len())),
        };
        let id = body.id.as_str();
        let held = state.faces(id);
        if held.is_empty() {
            return Err(ResultGap::NoBody);
        }
        if self.is_final_shape(&held) {
            return Err(ResultGap::FinalShape);
        }
        if bodies(self, place.scope, &place.before)
            .is_some_and(|(_, _, before)| before.state.records() == state.state.records())
        {
            return Err(ResultGap::Unchanged);
        }
        // Another body captured from this step's own tool leaves its result ambiguous.
        if self.made_by_tool(feature).iter().any(|made| made.id != id) {
            return Err(ResultGap::OtherBody);
        }
        Ok(self.state_body(evaluation, body))
    }

    /// The one body `feature` added, when the states right before and after it are both stored
    /// and every body of the first stands unchanged in the second. `None` in every other case.
    pub fn sole_addition(&self, feature: &str) -> Option<StateBody> {
        if self.outputs.bodyless.contains(feature) {
            return None;
        }
        let place = self.outputs.places.get(feature)?;
        if self.omits_around(place) {
            return None;
        }
        let (evaluation, after) = self.state_after(place).ok()?;
        let earlier = self.evaluations.only(place.scope, &place.before)?;
        if !self.current(earlier) {
            return None;
        }
        let before = body_records(self.resolve(earlier)?.state.records())?;
        let held = body_records(after.state.records())?;
        if before.is_empty()
            || before
                .iter()
                .any(|(body, records)| held.get(body) != Some(records))
        {
            return None;
        }
        let mut added = after
            .state
            .records()
            .bodies
            .iter()
            .filter(|body| !before.contains_key(body.id.as_str()));
        let body = added.next()?;
        let faces = after.faces(body.id.as_str());
        if added.next().is_some() || faces.is_empty() || self.is_final_shape(&faces) {
            return None;
        }
        Some(self.state_body(evaluation, body))
    }

    /// The only state stored right after the feature at `place`, when it is current.
    fn state_after(
        &self,
        place: &Place<'_>,
    ) -> Result<(&'a Evaluation, Rc<StoredState>), ResultGap> {
        let mut stored = self.evaluations.states_at(place.scope, &place.after);
        let evaluation = stored.next().ok_or(ResultGap::Missing)?;
        if stored.next().is_some() {
            return Err(ResultGap::Ambiguous);
        }
        if evaluation.content.is_none() {
            return Err(ResultGap::Missing);
        }
        if !self.current(evaluation) {
            return Err(ResultGap::NotCurrent);
        }
        let state = self.resolve(evaluation).ok_or(ResultGap::Unread)?;
        Ok((evaluation, state))
    }

    /// Whether a final body has exactly the faces `held`.
    fn is_final_shape(&self, held: &BTreeSet<String>) -> bool {
        self.ir
            .geometry
            .bodies
            .iter()
            .any(|body| faces(&self.ir.geometry, body.id.as_str()) == *held)
    }

    fn state_body(&self, evaluation: &Evaluation, body: &cadmpeg_ir::topology::Body) -> StateBody {
        let id = body.id.as_str();
        StateBody {
            id: id.to_owned(),
            name: body.name.clone(),
            evaluation: evaluation.id.as_str().to_owned(),
            state_of: self
                .ir
                .geometry
                .bodies
                .iter()
                .any(|body| body.id.as_str() == id)
                .then(|| id.to_owned()),
        }
    }

    /// Whether `evaluation` and every state it builds on are current.
    fn current(&self, evaluation: &Evaluation) -> bool {
        let mut seen = BTreeSet::new();
        let mut at = evaluation;
        loop {
            if at.status != cadmpeg_ir::design::evaluation::EvaluationStatus::Current
                || !seen.insert(at.id.as_str())
            {
                return false;
            }
            match at.content.as_ref().map(|content| &content.base) {
                Some(StateBase::Evaluation(parent)) => {
                    let Some(parent) = self.evaluations.ids.get(parent.as_str()).copied() else {
                        return false;
                    };
                    at = parent;
                }
                Some(_) => return true,
                None => return false,
            }
        }
    }

    /// The sampled model state right after `feature`, in the form of an input topology row
    /// without its id. `None` when it is not stored, or past the sampling bound.
    pub fn bodies_after(&self, feature: &str) -> Option<Value> {
        let place = self.outputs.places.get(feature)?;
        let evaluation = self.evaluations.at(place.scope, &place.after)?;
        let state = self.resolve(evaluation)?;
        let records = state.state.records();
        if records.bodies.is_empty()
            || records.bodies.len() > SAMPLED_EDGES
            || records.faces.len() > SAMPLED_EDGES
            || state.state.names().len() > SAMPLED_EDGES
        {
            return None;
        }
        self.sampled_input(&state)
    }

    /// The states stored right before and right after `feature`, each the only one there and
    /// built on current states alone. After the last step that is the finished model. No state
    /// before is stated as `None`, and only where nothing earlier in the feature's scope can
    /// have made a body.
    pub(super) fn around(
        &self,
        feature: &str,
    ) -> Option<(Option<Rc<ResolvedState>>, Rc<ResolvedState>)> {
        let place = self.outputs.places.get(feature)?;
        if self.outputs.bodyless.contains(feature) || self.omits_around(place) {
            return None;
        }
        let sole = |position: &Position| -> Option<Option<Rc<ResolvedState>>> {
            let mut stored = self
                .evaluations
                .states_at(place.scope, position)
                .filter(|evaluation| evaluation.content.is_some());
            let Some(evaluation) = stored.next() else {
                return Some(None);
            };
            if stored.next().is_some()
                || self.evaluations.repeated.contains(evaluation.id.as_str())
                || !self.current(evaluation)
            {
                return None;
            }
            Some(Some(self.resolved_state(evaluation)?))
        };
        let after = match sole(&place.after)? {
            Some(after) => after,
            None => self.finished_after(place)?,
        };
        if let Some(before) = sole(&place.before)? {
            return Some((Some(before), after));
        }
        if let Some(input) = &place.input_after {
            let position = Position::After(Member::Feature(input.clone()));
            if self.omits_at(place.scope, &position) {
                return None;
            }
            return Some((Some(sole(&position)??), after));
        }
        let rank = self.outputs.positions.get(&place.before)?;
        let first = self.outputs.places.iter().all(|(id, other)| {
            other.scope.definition != place.scope.definition
                || self.outputs.bodyless.contains(id.as_str())
                || self
                    .outputs
                    .positions
                    .get(&other.before)
                    .is_some_and(|other| other >= rank)
        });
        first.then_some((None, after))
    }

    /// What `feature` left of `body`, a body of its input state: the bodies the state after it
    /// holds that its input state does not, and `body` itself when it is still there with other
    /// faces. Refused unless both states are stored and current, every other body is unchanged,
    /// and each piece states its shape.
    pub fn pieces_of(&self, feature: &str, body: &str) -> Result<Vec<StoredPiece>, String> {
        const UNSTORED: &str = "the source does not store the bodies before and after it";
        let current = |evaluation: &&Evaluation| {
            evaluation.status == cadmpeg_ir::design::evaluation::EvaluationStatus::Current
        };
        let place = self.outputs.places.get(feature).ok_or(UNSTORED)?;
        // A state that leaves bodies out cannot show that no other body changes.
        if self.omits_around(place) {
            return Err("a state around it leaves bodies out".into());
        }
        let held_by = |evaluation: &'a Evaluation| {
            let state = self.resolve(evaluation)?;
            // A state that leaves bodies out can't show every piece.
            (!self.hides(evaluation, &state)).then_some(state)
        };
        let before = input_evaluation(self, feature, None)
            .filter(current)
            .and_then(held_by)
            .ok_or(UNSTORED)?;
        let after = self
            .pinned_evaluations
            .get(&place.after)
            .copied()
            .flatten()
            .filter(current)
            .and_then(held_by)
            .ok_or(UNSTORED)?;
        let ids = |state: &StoredState| -> BTreeSet<String> {
            let bodies = state.state.records().bodies.iter();
            bodies.map(|body| body.id.as_str().to_owned()).collect()
        };
        let (held, left) = (ids(&before), ids(&after));
        if !held.contains(body) {
            return Err("the body it cuts is not in the state before it".into());
        }
        if held
            .iter()
            .any(|id| id != body && (!left.contains(id) || before.faces(id) != after.faces(id)))
        {
            return Err("another body changes in the same step".into());
        }
        if left.contains(body) && before.faces(body) == after.faces(body) {
            return Err("the state after it still holds the whole body".into());
        }
        let records = after.state.records();
        let mut pieces = Vec::new();
        for row in &records.bodies {
            let id = row.id.as_str();
            if id != body && held.contains(id) {
                continue;
            }
            pieces.push(
                stored_piece(records, row, &after.faces(id))
                    .ok_or("the state after it does not state the shape of every piece")?,
            );
        }
        if pieces.is_empty() {
            return Err("the state after it holds no piece of the body".into());
        }
        Ok(pieces)
    }

    /// Counts of the stored model bodies immediately before and after a feature.
    pub fn body_counts(&self, feature: &str) -> Option<(usize, usize)> {
        let place = self.outputs.places.get(feature)?;
        if self.omits_around(place) {
            return None;
        }
        let (_, before, _) = bodies(self, place.scope, &place.before)?;
        let (_, after, _) = bodies(self, place.scope, &place.after)?;
        Some((before.len(), after.len()))
    }
    /// The solids of the states around `feature`: per body before it, and in all after it.
    /// The state after the last feature of a scope is its current geometry.
    pub(super) fn solids_around(&self, feature: &str) -> Option<Solids> {
        let place = self.outputs.places.get(feature)?;
        let (_, _, before) = bodies(self, place.scope, &place.before)?;
        let mut held = BTreeMap::new();
        for region in &before.state.records().regions {
            let count: &mut usize = held.entry(region.body.as_str().to_owned()).or_default();
            *count = count.saturating_add(1);
        }
        let after = match bodies(self, place.scope, &place.after) {
            Some((_, _, state)) => state.state.records().regions.len(),
            None => {
                let current = place.scope.current.iter().find(|current| {
                    current.at == place.after
                        && current.status
                            == cadmpeg_ir::design::evaluation::EvaluationStatus::Current
                })?;
                let ids: BTreeSet<&str> = current.bodies.iter().map(|id| id.as_str()).collect();
                self.ir
                    .geometry
                    .regions
                    .iter()
                    .filter(|region| ids.contains(region.body.as_str()))
                    .count()
            }
        };
        Some(Solids {
            before: held,
            after,
        })
    }

    /// Body inventory for a pattern, including states with several bodies so the
    /// mapper can report the ambiguity rather than falling back to final identities.
    pub(super) fn input_bodies(&self, feature: &str) -> Option<Value> {
        let place = self.outputs.places.get(feature)?;
        let (id, held, _) = bodies(self, place.scope, &place.before)?;
        let mut held = held.into_keys().collect::<Vec<_>>();
        if self.omits_at(place.scope, &place.before) {
            held.push(OMITTED_BODIES.to_owned());
        }
        Some(json!({"id":id,"input_of":feature,"bodies":held,
            "faces":[],"edges":[],"vertices":[],"edge_geometry":[],"face_owners":[],"face_geometry":[],"body_writers":[]}))
    }

    /// The bodies a step that moves whole bodies finds, without their faces and edges: from the
    /// current state at its input, or the last one before it with only steps between them that
    /// change no body. `None` when several states stand there.
    pub(super) fn moved_input(&self, feature: &str) -> Option<Value> {
        let place = self.outputs.places.get(feature)?;
        let scope = place.scope.definition.as_str();
        let exact = self.scoped_positions.get(&(scope, place.before.clone()));
        let evaluation = match (exact, &place.input_after) {
            (Some(evaluation), _) => (*evaluation)?,
            // Every step from the end of `previous` to this one leaves the bodies as they are.
            (None, Some(previous)) => {
                let end = Position::After(Member::Feature(previous.clone()));
                let since = *self.outputs.positions.get(&end)?;
                let before = *self.outputs.positions.get(&place.before)?;
                if since > before {
                    return None;
                }
                let states = self.scope_evaluations.get(scope)?;
                let (_, evaluation) = states.range(since..=before).next_back()?;
                (*evaluation)?
            }
            (None, None) => return None,
        };
        if evaluation.status != EvaluationStatus::Current {
            return None;
        }
        let state = self.resolve(evaluation)?;
        let records = state.state.records();
        if records.bodies.is_empty() {
            return None;
        }
        let mut bodies: Vec<&str> = records.bodies.iter().map(|body| body.id.as_str()).collect();
        if self.hides(evaluation, &state) {
            bodies.push(OMITTED_BODIES);
        }
        // The source can name a body only by its own record.
        let names: Vec<Value> = state
            .state
            .names()
            .iter()
            .filter(|(entity, _)| matches!(entity, EntityRef::Body(_)))
            .map(|(entity, entry)| {
                json!({"entity": entity, "name": entry.name, "native": entry.native})
            })
            .collect();
        let mut row = json!({"id":format!("{feature}:design-input"),"input_of":feature,
            "bodies":bodies,"entity_names":names,
            "faces":[],"edges":[],"vertices":[],"edge_geometry":[],"face_owners":[],"face_geometry":[],"body_writers":[]});
        if let (Some(previous), Some(fields)) = (&place.input_after, row.as_object_mut()) {
            fields.insert("input_after".into(), json!(previous.as_str()));
        }
        Some(row)
    }

    pub(super) fn has_current_input(&self, feature: &str) -> bool {
        let Some(place) = self.outputs.places.get(feature) else {
            return false;
        };
        self.evaluations
            .at(place.scope, &place.before)
            .is_some_and(|evaluation| {
                evaluation.status == EvaluationStatus::Current && self.resolve(evaluation).is_some()
            })
    }

    /// Whether the design layer stores any evaluation in `feature`'s scope.
    pub(super) fn has_evaluations(&self, feature: &str) -> bool {
        self.outputs.places.get(feature).is_some_and(|place| {
            self.evaluations
                .scopes
                .contains(place.scope.definition.as_str())
        })
    }

    /// Whether the anchor has a stored state, without sampling or requiring body geometry.
    pub(crate) fn selection_has_anchor(&self, feature: &str, at: &Value) -> bool {
        let Some(place) = self.outputs.places.get(feature) else {
            return false;
        };
        let evaluation = match at.get("kind").and_then(Value::as_str) {
            Some("input") => self.evaluations.at(place.scope, &place.before),
            Some("pinned") => {
                let Some(position) = at
                    .get("value")
                    .and_then(|v| serde_json::from_value::<Position>(v.clone()).ok())
                else {
                    return false;
                };
                self.evaluations.at(place.scope, &position)
            }
            _ => return true,
        };
        evaluation.is_some_and(|evaluation| self.resolve(evaluation).is_some())
    }

    /// The nearest stored state at or before the input of `feature`, see [`nearest_input`].
    fn nearest_to(&self, feature: &str) -> Option<Option<&'a Evaluation>> {
        let place = self.outputs.places.get(feature)?;
        nearest_input(self, place, *self.outputs.positions.get(&place.before)?)
    }

    /// Whether the stored input state of `feature` leaves a body possible: it holds one, does
    /// not resolve or is not unique. The sampling bounds of [`Self::input_topology`] play no part.
    pub(super) fn input_may_hold_bodies(&self, feature: &str) -> bool {
        self.nearest_to(feature).is_some_and(|evaluation| {
            evaluation
                .and_then(|evaluation| self.resolve(evaluation))
                .is_none_or(|state| !state.state.records().bodies.is_empty())
                || evaluation.is_some_and(|evaluation| {
                    self.resolve(evaluation)
                        .is_some_and(|state| self.hides(evaluation, &state))
                })
        })
    }

    /// Whether `body` stands unmoved in the stored state just before `feature`, so its surfaces
    /// and its edges share one frame.
    pub(super) fn input_body_unmoved(&self, feature: &str, body: &str) -> bool {
        input_evaluation(self, feature, None)
            .and_then(|evaluation| self.resolve(evaluation))
            .is_some_and(|state| {
                state
                    .state
                    .records()
                    .bodies
                    .iter()
                    .find(|row| row.id.as_str() == body)
                    .is_some_and(|row| {
                        row.transform.is_none_or(|transform| {
                            transform == cadmpeg_ir::transform::Transform::identity()
                        })
                    })
            })
    }

    /// The exact stored input evaluation projected to selection topology.
    pub fn input_topology(&self, feature: &str) -> Option<Value> {
        input_topology_in(self, feature, None)
    }
    /// Whether the state [`Self::input_topology`] samples is the one right before `feature`.
    /// Says nothing about faces or edges that could not be sampled.
    pub fn input_is_right_before(&self, feature: &str) -> bool {
        self.outputs
            .places
            .get(feature)
            .zip(input_evaluation(self, feature, None))
            .is_some_and(|(place, evaluation)| stands_right_before(place, evaluation))
    }
    /// Sample the model immediately after a feature, without crossing a body change.
    #[cfg(test)]
    fn result_topology(&self, feature: &str) -> Option<Value> {
        self.result_topology_of(feature, self.result_evaluation(feature)?)
    }

    /// The current state that holds the model as it is immediately after `feature`.
    pub(super) fn result_evaluation(&self, feature: &str) -> Option<&'a Evaluation> {
        let place = self.outputs.places.get(feature)?;
        let exact = |position: &Position| -> Option<Option<&'a Evaluation>> {
            let (kind, id) = position_key(position);
            let candidates: Vec<_> = self
                .evaluations
                .states
                .get(&(place.scope.definition.as_str(), kind, id))
                .into_iter()
                .flatten()
                .copied()
                .filter(|evaluation| evaluation.configuration == place.scope.active_configuration)
                .collect();
            match candidates.as_slice() {
                [] => Some(None),
                [evaluation] => Some(Some(*evaluation)),
                _ => None,
            }
        };
        let evaluation = match exact(&place.after)? {
            Some(evaluation) => evaluation,
            None => {
                let mut later: Vec<_> = self
                    .outputs
                    .places
                    .values()
                    .filter(|later| {
                        later.scope.definition == place.scope.definition
                            && later.input_after.as_ref().map(FeatureId::as_str) == Some(feature)
                    })
                    .collect();
                later.sort_by_key(|later| self.outputs.positions.get(&later.before));
                let mut found = None;
                for place in later {
                    if let Some(evaluation) = exact(&place.before)? {
                        found = Some(evaluation);
                        break;
                    }
                }
                found?
            }
        };
        (evaluation.status == EvaluationStatus::Current).then_some(evaluation)
    }

    /// The sample of `evaluation`, the state [`Self::result_evaluation`] found for `feature`.
    pub(super) fn result_topology_of(
        &self,
        feature: &str,
        evaluation: &Evaluation,
    ) -> Option<Value> {
        let (state, omits) = self.result_state(feature, evaluation)?;
        let mut topology = self.sampled_input(&state)?;
        if omits {
            mark_omitted(&mut topology)?;
        }
        let fields = topology.as_object_mut()?;
        fields.insert("id".into(), json!(format!("design-result:{feature}")));
        fields.insert("output_of".into(), json!(feature));
        Some(topology)
    }

    /// The flat faces of the one solid `feature` made, from the model stored immediately after
    /// it. `None` unless exactly one body is new there and each of its faces can be read.
    pub(super) fn new_solid_flats(&self, feature: &str) -> Option<Vec<FlatFace>> {
        let (state, omits) = self.result_state(feature, self.result_evaluation(feature)?)?;
        if omits || self.omits_bodies(feature) {
            return None;
        }
        let records = state.state.records();
        // Without a stored input every body counts as new, so a second one refuses.
        let before: BTreeSet<String> = match input_evaluation(self, feature, None) {
            Some(evaluation) => self
                .resolve(evaluation)?
                .state
                .records()
                .bodies
                .iter()
                .map(|body| body.id.as_str().to_owned())
                .collect(),
            None => BTreeSet::new(),
        };
        let mut new = records
            .bodies
            .iter()
            .map(|body| body.id.as_str())
            .filter(|body| !before.contains(*body));
        let body = new.next()?;
        if new.next().is_some() {
            return None;
        }
        let topology = self.sampled_input(&state)?;
        let rows = |key: &str| topology.get(key).and_then(Value::as_array);
        if !rows("solid_bodies")?.iter().any(|solid| solid == body) {
            return None;
        }
        let owned: BTreeSet<&str> = rows("face_owners")?
            .iter()
            .filter(|row| row.get("body").and_then(Value::as_str) == Some(body))
            .filter_map(|row| row.get("face")?.as_str())
            .collect();
        let face_of = |row: &Value| {
            row.get("face")
                .and_then(Value::as_str)
                .is_some_and(|face| owned.contains(face))
        };
        if rows("unsampled_faces")?.iter().any(face_of) {
            return None;
        }
        let mut flats = Vec::new();
        for row in rows("face_geometry")?.iter().filter(|row| face_of(row)) {
            if row.pointer("/surface/kind").and_then(Value::as_str) != Some("plane") {
                continue;
            }
            let edges = edges_of(rows("edge_geometry")?, row.get("face")?);
            flats.push(outlines(records, &edges, body)?);
        }
        Some(flats)
    }

    /// The flat faces a joining `feature` added to the solids stored immediately after it, each
    /// with its whole outline. Left out are faces in a plane the model before already had a
    /// face in, and faces that meet an earlier face: such a face can be what an earlier one
    /// left, or be cut short by the body the feature joined. `None` unless the model right
    /// before the feature is stored too and every new face can be read.
    pub(super) fn joined_flats(&self, feature: &str) -> Option<Vec<FlatFace>> {
        // An older state would make the faces of the steps between look new.
        let (Some(before), _) = self.around(feature)? else {
            return self.new_solid_flats(feature);
        };
        let (state, omits) = self.result_state(feature, self.result_evaluation(feature)?)?;
        let earlier = before.records();
        if omits
            || earlier.bodies.iter().any(|body| {
                body.transform
                    .is_some_and(|placed| placed != cadmpeg_ir::transform::Transform::identity())
            })
        {
            return None;
        }
        let known: BTreeSet<&str> = earlier.faces.iter().map(|face| face.id.as_str()).collect();
        let surfaces = earlier
            .surfaces
            .iter()
            .map(|surface| {
                serde_json::to_value(surface)
                    .ok()?
                    .pointer_mut("/geometry/value")
                    .map(Value::take)
            })
            .collect::<Option<Vec<_>>>()?;
        let records = state.state.records();
        let topology = self.sampled_input(&state)?;
        let rows = |key: &str| topology.get(key).and_then(Value::as_array);
        let named = |row: &Value| -> Option<bool> {
            Some(known.contains(row.get("face").and_then(Value::as_str)?))
        };
        // A new face that is not read could be a second end face in the same plane.
        if rows("unsampled_faces")?
            .iter()
            .any(|row| named(row) != Some(true))
        {
            return None;
        }
        let mut new = BTreeMap::new();
        for row in rows("face_geometry")? {
            let surface = row.get("surface")?;
            if !named(row)? && !surfaces.iter().any(|old| same_surface(old, surface)) {
                new.insert(row.get("face")?.as_str()?, surface);
            }
        }
        let mut flats = Vec::new();
        for (face, surface) in &new {
            if super::json::kind(surface) != Some("plane") {
                continue;
            }
            let edges = edges_of(rows("edge_geometry")?, &json!(face));
            let trimmed = edges
                .iter()
                .flat_map(|edge| super::json::rows(edge, "faces"))
                .any(|beside| {
                    beside
                        .as_str()
                        .is_none_or(|beside| !new.contains_key(beside))
                });
            if trimmed {
                continue;
            }
            let body = rows("face_owners")?
                .iter()
                .find(|row| row.get("face").and_then(Value::as_str) == Some(*face))?
                .get("body")?;
            if !rows("solid_bodies")?.contains(body) {
                return None;
            }
            flats.push(outlines(records, &edges, body.as_str()?)?);
        }
        Some(flats)
    }

    /// The state of `evaluation`, stored immediately after `feature`, and whether it leaves
    /// bodies out. `None` when it is too large to sample or holds a later body.
    fn result_state(
        &self,
        feature: &str,
        evaluation: &Evaluation,
    ) -> Option<(Rc<StoredState>, bool)> {
        let place = self.outputs.places.get(feature)?;
        let state = self.resolve(evaluation)?;
        let records = state.state.records();
        if records.bodies.is_empty()
            || records.bodies.len() > SAMPLED_EDGES
            || records.faces.len() > SAMPLED_EDGES
            || state.state.names().len() > SAMPLED_EDGES
        {
            return None;
        }
        let rank = self.outputs.positions.get(&place.after)?;
        if records.bodies.iter().any(|body| {
            self.outputs
                .new_body_births
                .get(body.id.as_str())
                .is_some_and(|(scope, birth)| {
                    scope == place.scope.definition.as_str() && birth > rank
                })
        }) {
            return None;
        }
        let omits = self.hides(evaluation, &state);
        Some((state, omits))
    }

    /// Whether the states stored exactly before and after `feature` hold different numbers of
    /// bodies, faces, edges or vertices. `false` where either state is not stored or leaves
    /// bodies out.
    pub(super) fn changes_topology(&self, feature: &str) -> bool {
        let Some(place) = self.outputs.places.get(feature) else {
            return false;
        };
        if self.omits_around(place) {
            return false;
        }
        let counts = |at: &Position| {
            let mut evaluations = self.ir.design.evaluations.iter().filter(|evaluation| {
                evaluation.scope == place.scope.definition
                    && evaluation.configuration == place.scope.active_configuration
                    && evaluation.of == Evaluated::State(at.clone())
            });
            let evaluation = evaluations.next()?;
            if evaluations.next().is_some()
                || evaluation.status != cadmpeg_ir::design::evaluation::EvaluationStatus::Current
            {
                return None;
            }
            let state = self.resolve(evaluation)?;
            let records = state.state.records();
            Some([
                records.bodies.len(),
                records.faces.len(),
                records.edges.len(),
                records.vertices.len(),
            ])
        };
        matches!((counts(&place.before), counts(&place.after)), (Some(a), Some(b)) if a != b)
    }

    /// Complete sampled geometry at the shell's own stored endpoint. Never use
    /// the final model as a substitute for a missing evaluation.
    pub(super) fn shell_result(&self, feature: &str) -> Option<Value> {
        self.sampled_after(feature, 1)
    }

    /// The sampled shape just after a step that changes faces of the bodies there are, such as a
    /// fillet, a chamfer, or a thread, with all its bodies.
    pub fn blend_result(&self, feature: &str) -> Option<Value> {
        self.sampled_after(feature, SAMPLED_EDGES)
    }

    /// The sampled shape of the one current state stored right after `feature`, when it holds
    /// between one and `bodies` bodies and every face of it was sampled.
    fn sampled_after(&self, feature: &str, bodies: usize) -> Option<Value> {
        let place = self.outputs.places.get(feature)?;
        let mut evaluations = self.ir.design.evaluations.iter().filter(|evaluation| {
            evaluation.scope == place.scope.definition
                && evaluation.configuration == place.scope.active_configuration
                && evaluation.of == Evaluated::State(place.after.clone())
        });
        let evaluation = evaluations.next()?;
        if evaluations.next().is_some()
            || evaluation.status != cadmpeg_ir::design::evaluation::EvaluationStatus::Current
        {
            return None;
        }
        let state = self.resolve(evaluation)?;
        let records = state.state.records();
        if !(1..=bodies).contains(&records.bodies.len())
            || records.faces.len() > SAMPLED_EDGES
            || self.hides(evaluation, &state)
        {
            return None;
        }
        let sampled = self.sampled_input(&state)?;
        (sampled.get("faces")?.as_array()?.len() == records.faces.len()).then_some(sampled)
    }

    /// The surfaces of `faces` in the state after another feature that `at` pins a pick of
    /// `feature` to. `None` unless that feature comes before `feature` in its scope, or after it
    /// in the same timeline. A face the state does not hold, and every face when no current
    /// state is stored at exactly that position, is absent.
    pub(super) fn pinned_faces(
        &self,
        feature: &str,
        at: &Value,
        faces: &BTreeSet<&str>,
    ) -> Option<PinnedState> {
        let position: Position = serde_json::from_value(at.get("value")?.clone()).ok()?;
        let Position::After(Member::Feature(after)) = &position else {
            return None;
        };
        let place = self.outputs.places.get(feature)?;
        let pinned = self.outputs.places.get(after.as_str())?;
        let pin_rank = self.outputs.positions.get(&position)?;
        let later = pin_rank > self.outputs.positions.get(&place.before)?;
        if pinned.scope.definition != place.scope.definition
            || (later && (after.as_str() == feature || pinned.timeline != place.timeline))
        {
            return None;
        }
        let nothing = Some(PinnedState {
            later,
            faces: PinnedFaces::new(),
        });
        // An input state never follows its feature, so a later position is looked up as is.
        let evaluation = if later {
            self.pinned_evaluations.get(&position).copied().flatten()
        } else {
            input_evaluation(self, feature, Some(&position))
        };
        let state = evaluation
            .filter(|evaluation| {
                evaluation.scope == place.scope.definition
                    && evaluation.status
                        == cadmpeg_ir::design::evaluation::EvaluationStatus::Current
            })
            .and_then(|evaluation| self.resolve(evaluation));
        let Some(state) = state else {
            return nothing;
        };
        let records = state.state.records();
        if holds_later_body(self, place.scope, records, *pin_rank) {
            return nothing;
        }
        let held = records
            .faces
            .iter()
            .filter(|face| faces.contains(face.id.as_str()))
            .map(|face| {
                let body = records
                    .shells
                    .iter()
                    .find(|shell| shell.id.as_str() == face.shell.as_str())
                    .and_then(|shell| {
                        records
                            .regions
                            .iter()
                            .find(|region| region.id.as_str() == shell.region.as_str())
                    })
                    .and_then(|region| {
                        records
                            .bodies
                            .iter()
                            .find(|body| body.id.as_str() == region.body.as_str())
                    });
                let surface = match body {
                    None => Err("its pinned extent face has no owning body"),
                    Some(body)
                        if body.transform.is_some_and(|transform| {
                            transform != cadmpeg_ir::transform::Transform::identity()
                        }) =>
                    {
                        Err("its pinned extent face is on a moved body, which is not supported yet")
                    }
                    Some(_) => records
                        .surfaces
                        .iter()
                        .find(|surface| surface.id.as_str() == face.surface.as_str())
                        .and_then(|surface| serde_json::to_value(surface).ok())
                        .and_then(|surface| surface.pointer("/geometry/value").cloned())
                        .ok_or("its pinned extent face has no stored surface"),
                };
                (face.id.as_str().to_owned(), surface)
            })
            .collect();
        Some(PinnedState { later, faces: held })
    }

    /// A pinned selection names an exact position, never a nearest-state fallback.
    pub(super) fn pinned_input_topology(&self, feature: &str, at: &Value) -> Option<Value> {
        let position: Position = serde_json::from_value(at.get("value")?.clone()).ok()?;
        let mut topology = input_topology_in(self, feature, Some(&position))?;
        topology
            .as_object_mut()?
            .insert("selection_at".into(), at.clone());
        Some(topology)
    }
}

/// How many solids the states around a feature hold.
pub(super) struct Solids {
    /// By body, before the feature.
    pub before: BTreeMap<String, usize>,
    /// In all, after it.
    pub after: usize,
}

/// A stored state's evaluation id, body names by body id, and records.
type StateBodies = (String, BTreeMap<String, Option<String>>, Rc<StoredState>);

/// The start of the root timeline that holds `place`.
fn timeline_start(place: &Place<'_>) -> Option<Position> {
    let root = place.scope.roots.get(place.timeline)?;
    Some(Position::Start(root.clone()))
}

/// The bodies of the state of `scope` at `position`, with their names, when it is stored and
/// resolves.
fn bodies(index: &StateIndex<'_>, scope: &DesignScope, position: &Position) -> Option<StateBodies> {
    let evaluation = index.evaluations.at(scope, position)?;
    let state = index.resolve(evaluation)?;
    let named = state
        .body_names
        .get_or_init(|| {
            state
                .state
                .records()
                .bodies
                .iter()
                .map(|body| (body.id.as_str().to_owned(), body.name.clone()))
                .collect()
        })
        .clone();
    Some((evaluation.id.as_str().to_owned(), named, state))
}

/// Where the state on one side of a step comes from.
enum Side<'a> {
    Stored(&'a Evaluation),
    Current(Rc<ResolvedState>),
}

/// Compare complete reachable topology, including edits that retain face identities.
/// Parent links supply the downward ownership edges; typed identity references supply
/// geometry and boundary dependencies. Shared carriers are included in both bodies.
fn body_records(topology: &Topology) -> Option<BTreeMap<String, BTreeMap<String, Value>>> {
    let wire = serde_json::to_value(topology).ok()?;
    let rows: BTreeMap<&str, &Value> = wire
        .as_object()?
        .values()
        .filter_map(Value::as_array)
        .flatten()
        .filter_map(|row| Some((row.get("id")?.as_str()?, row)))
        .collect();
    let mut children: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for row in rows.values() {
        for key in ["body", "region", "shell", "face", "loop"] {
            if let Some(parent) = row.get(key).and_then(Value::as_str) {
                children
                    .entry(parent)
                    .or_default()
                    .push(row.get("id")?.as_str()?);
            }
        }
    }
    let arena = DecodeArena::new();
    let policy = crate::decode::policy();
    let ctx = DecodeContext::for_loaded_input(&arena, &policy, 0).ok()?;
    let mut links = BTreeMap::new();
    reference_links(&ctx, &topology.bodies, &mut links)?;
    reference_links(&ctx, &topology.regions, &mut links)?;
    reference_links(&ctx, &topology.shells, &mut links)?;
    reference_links(&ctx, &topology.faces, &mut links)?;
    reference_links(&ctx, &topology.loops, &mut links)?;
    reference_links(&ctx, &topology.coedges, &mut links)?;
    reference_links(&ctx, &topology.edges, &mut links)?;
    reference_links(&ctx, &topology.vertices, &mut links)?;
    reference_links(&ctx, &topology.points, &mut links)?;
    reference_links(&ctx, &topology.surfaces, &mut links)?;
    reference_links(&ctx, &topology.curves, &mut links)?;
    reference_links(&ctx, &topology.subds, &mut links)?;
    reference_links(&ctx, &topology.pcurves, &mut links)?;
    reference_links(&ctx, &topology.procedural_surfaces, &mut links)?;
    reference_links(&ctx, &topology.procedural_curves, &mut links)?;
    let mut result = BTreeMap::new();
    for body in &topology.bodies {
        let mut queue = vec![body.id.as_str()];
        let mut records = BTreeMap::new();
        while let Some(id) = queue.pop() {
            if records.contains_key(id) {
                continue;
            }
            let row = rows.get(id)?;
            records.insert(id.to_owned(), (*row).clone());
            queue.extend(children.get(id).into_iter().flatten().copied());
            // A reference to a record outside the topology arenas has no row to compare.
            queue.extend(
                links
                    .get(id)
                    .into_iter()
                    .flatten()
                    .map(String::as_str)
                    .filter(|target| rows.contains_key(target)),
            );
        }
        result.insert(body.id.as_str().to_owned(), records);
    }
    Some(result)
}

/// The surface each face of `faces` lies on, by the face's identity.
fn face_surfaces(topology: &Topology, faces: &BTreeSet<String>) -> Option<BTreeMap<String, Value>> {
    let surfaces: BTreeMap<&str, _> = topology
        .surfaces
        .iter()
        .map(|surface| (surface.id.as_str(), surface))
        .collect();
    topology
        .faces
        .iter()
        .filter(|face| faces.contains(face.id.as_str()))
        .map(|face| {
            // The same surface can be stored again under another identity.
            let surface = surfaces.get(face.surface.as_str())?;
            let shape = serde_json::to_value(&surface.geometry).ok()?;
            Some((face.id.as_str().to_owned(), shape))
        })
        .collect()
}

/// The identities each record's typed reference fields name. Names and other text are
/// not references, even when they spell an identity.
fn reference_links<'a, T: EntitySchema>(
    ctx: &DecodeContext<'_>,
    records: &'a [T],
    links: &mut BTreeMap<&'a str, Vec<String>>,
) -> Option<()> {
    for record in records {
        let targets = links.entry(record.identity()).or_default();
        record
            .visit_references(ctx, &mut |target| {
                targets.push(target.to_owned());
                Ok(())
            })
            .ok()?;
    }
    Some(())
}

/// The number of records in `topology`.
fn record_count(topology: &Topology) -> usize {
    [
        topology.bodies.len(),
        topology.regions.len(),
        topology.shells.len(),
        topology.faces.len(),
        topology.loops.len(),
        topology.coedges.len(),
        topology.edges.len(),
        topology.vertices.len(),
        topology.points.len(),
        topology.surfaces.len(),
        topology.curves.len(),
        topology.subds.len(),
        topology.pcurves.len(),
        topology.procedural_surfaces.len(),
        topology.procedural_curves.len(),
    ]
    .into_iter()
    .fold(0, usize::saturating_add)
}

/// The records `kept` and `state` hold together. States that share one count once.
fn kept_records(kept: &BTreeMap<&str, Rc<StoredState>>, state: &Rc<StoredState>) -> usize {
    let mut seen = BTreeSet::new();
    kept.values()
        .chain(std::iter::once(state))
        .filter(|state| seen.insert(Rc::as_ptr(state)))
        .map(|state| state.held_records())
        .fold(0, usize::saturating_add)
}

/// The ids of the faces of `body` in `topology`.
pub(super) fn faces(topology: &Topology, body: &str) -> BTreeSet<String> {
    let regions: BTreeSet<&str> = topology
        .regions
        .iter()
        .filter(|region| region.body.as_str() == body)
        .map(|region| region.id.as_str())
        .collect();
    let shells: BTreeSet<&str> = topology
        .shells
        .iter()
        .filter(|shell| regions.contains(shell.region.as_str()))
        .map(|shell| shell.id.as_str())
        .collect();
    topology
        .faces
        .iter()
        .filter(|face| shells.contains(face.shell.as_str()))
        .map(|face| face.id.as_str().to_owned())
        .collect()
}

/// Adds the ids of the faces and edges of `body` in `topology`.
pub(super) fn add_entities(topology: &Topology, body: &str, out: &mut BTreeSet<String>) {
    let faces = faces(topology, body);
    let loops: BTreeSet<&str> = topology
        .loops
        .iter()
        .filter(|ring| faces.contains(ring.face.as_str()))
        .map(|ring| ring.id.as_str())
        .collect();
    out.extend(
        topology
            .coedges
            .iter()
            .filter(|coedge| loops.contains(coedge.owner_loop.as_str()))
            .map(|coedge| coedge.edge.as_str().to_owned()),
    );
    out.extend(faces);
}

/// The vertices and flat faces of `body`, whose faces are `held`. `None` when it has no faces or
/// no vertices, or when a record it names is missing.
fn stored_piece(
    topology: &Topology,
    body: &cadmpeg_ir::topology::Body,
    held: &BTreeSet<String>,
) -> Option<StoredPiece> {
    let transform = body
        .transform
        .unwrap_or_else(cadmpeg_ir::transform::Transform::identity);
    let mut surfaces = BTreeSet::new();
    for face in &topology.faces {
        if held.contains(face.id.as_str()) {
            surfaces.insert(face.surface.as_str());
        }
    }
    let mut loops = BTreeSet::new();
    let mut vertices = BTreeSet::new();
    for ring in &topology.loops {
        if held.contains(ring.face.as_str()) {
            loops.insert(ring.id.as_str());
            vertices.extend(ring.vertices().map(|vertex| vertex.as_str()));
        }
    }
    let edges: BTreeSet<&str> = topology
        .coedges
        .iter()
        .filter(|coedge| loops.contains(coedge.owner_loop.as_str()))
        .map(|coedge| coedge.edge.as_str())
        .collect();
    let mut found = 0_usize;
    for edge in &topology.edges {
        if edges.contains(edge.id.as_str()) {
            found += 1;
            vertices.extend(edge.vertices().map(|vertex| vertex.as_str()));
        }
    }
    if found != edges.len() {
        return None;
    }
    let points: BTreeSet<&str> = topology
        .vertices
        .iter()
        .filter(|vertex| vertices.contains(vertex.id.as_str()))
        .map(|vertex| vertex.point.as_str())
        .collect();
    let mut positions = Vec::new();
    for point in &topology.points {
        if points.contains(point.id.as_str()) {
            let at = transform.apply_point(point.position().get())?.get();
            positions.push([at.x, at.y, at.z]);
        }
    }
    if held.is_empty() || positions.is_empty() || positions.len() != points.len() {
        return None;
    }
    let mut flat_faces = Vec::new();
    for surface in &topology.surfaces {
        if !surfaces.contains(surface.id.as_str()) {
            continue;
        }
        let Some(plane) = surface.geometry.solved().filter(|geometry| {
            matches!(
                geometry,
                cadmpeg_ir::geometry::SolvedSurfaceGeometry::Plane(_)
            )
        }) else {
            continue;
        };
        let row = serde_json::to_value(plane).ok()?;
        let triple = |key: &str| {
            let value = row.get(key)?;
            Some([
                value.get("x")?.as_f64()?,
                value.get("y")?.as_f64()?,
                value.get("z")?.as_f64()?,
            ])
        };
        let ([x, y, z], [i, j, k]) = (triple("origin")?, triple("normal")?);
        let origin = transform
            .apply_point(cadmpeg_ir::math::Point3::new(x, y, z))?
            .get();
        let normal = transform
            .apply_vector(cadmpeg_ir::math::Vector3::new(i, j, k))?
            .get();
        flat_faces.push((
            [origin.x, origin.y, origin.z],
            [normal.x, normal.y, normal.z],
        ));
    }
    Some(StoredPiece {
        id: body.id.as_str().to_owned(),
        name: body.name.clone(),
        vertices: positions,
        flat_faces,
    })
}

/// The bodies the state after `feature` holds that the state before it does not, and the final
/// geometry does not hold either (or holds with other faces): the bodies the feature made that
/// only the history keeps. Empty when the design layer stores no state on either side of it.
pub fn made_by(ir: &CadIr, feature: &str) -> Vec<StateBody> {
    StateIndex::new(ir).made_by(feature)
}

/// Whether `operation` leaves every body as it is: a sheet metal rule and a flat pattern, which
/// SolidWorks puts before the first wall, its picture in a sketch and its camera, and Fusion's New
/// Component item, which starts an empty component. A component made from bodies is an item of
/// another type.
fn leaves_every_body(operation: &FeatureOperation) -> bool {
    match operation {
        FeatureOperation::Native { kind, .. } => matches!(
            kind.as_str(),
            "f3d:NewComponent" | "sldprt:Sketch Picture" | "sldprt:Camera"
        ),
        FeatureOperation::SheetMetal(sheet) => matches!(
            sheet.kind,
            SheetMetalKind::ApplyRule { .. } | SheetMetalKind::FlatPattern { .. }
        ),
        FeatureOperation::Place(place) => serde_json::to_value(place).is_ok_and(|place| {
            place
                .pointer("/source_settings/f3d:item_kind/value/value")
                .and_then(Value::as_str)
                == Some("NewComponent")
        }),
        _ => false,
    }
}

/// Whether `operation` is an extrude that sweeps one region of a sketch, or several that hang
/// together, into a new solid by stated lengths. The area is connected, so the solid is one body.
/// A draft, a thin wall, or an end at a face could part it, and any other setting is not known to
/// keep it whole.
fn sweeps_one_solid(operation: &FeatureOperation) -> bool {
    const PLAIN: [&str; 7] = [
        "profile",
        "direction",
        "origin",
        "span",
        "output",
        "native_options",
        "source_settings",
    ];
    let FeatureOperation::Extrude(extrude) = operation else {
        return false;
    };
    let Ok(value) = serde_json::to_value(extrude) else {
        return false;
    };
    let kind = |at: &str| value.pointer(at).and_then(Value::as_str);
    let stated_end = |end: &str| matches!(kind(end), Some("at_origin" | "amount"));
    let stated_span = match kind("/span/kind") {
        Some("symmetric") => {
            value.pointer("/span/amount").is_some() && value.pointer("/span/limit").is_none()
        }
        Some("between") => stated_end("/span/start/kind") && stated_end("/span/end/kind"),
        _ => false,
    };
    let one_area = value
        .pointer("/profile/picks/value")
        .and_then(Value::as_array)
        .is_some_and(|picks| hang_together(picks));
    // A setting without a place of its own could be a draft or a wall.
    let nothing_unread = ["/native_options", "/source_settings"].iter().all(|at| {
        value
            .pointer(at)
            .is_none_or(|kept| kept.as_object().is_some_and(serde_json::Map::is_empty))
    });
    stated_span
        && nothing_unread
        && one_area
        && kind("/profile/picks/kind") == Some("named")
        && kind("/output/body/kind") == Some("solid")
        && kind("/output/boolean/kind") == Some("new_body")
        && value
            .as_object()
            .is_some_and(|fields| fields.keys().all(|key| PLAIN.contains(&key.as_str())))
}

/// A curve, and which of its pieces: its number and how many there are. A whole curve has none.
type Piece<'a> = (&'a str, Option<(u64, u64)>);

/// The most regions a profile can have to be followed from one to the next.
const MAX_REGIONS: usize = 256;

/// Whether `picks` are regions of one sketch that each share a piece of their boundary with
/// another, so that no part of the area stands alone. Regions that only touch at a point do not
/// share a piece.
fn hang_together(picks: &[Value]) -> bool {
    if picks.len() > MAX_REGIONS {
        return false;
    }
    let mut sketches = BTreeSet::new();
    let mut areas: Vec<BTreeSet<Piece<'_>>> = Vec::new();
    for pick in picks {
        if pick.pointer("/target/kind").and_then(Value::as_str) != Some("sketch_region") {
            return false;
        }
        let Some(region) = pick.pointer("/target/value/region") else {
            return false;
        };
        sketches.insert(pick.pointer("/target/value/sketch").and_then(Value::as_str));
        let holes = region.get("holes").and_then(Value::as_array);
        let rings = region
            .get("outer")
            .into_iter()
            .chain(holes.into_iter().flatten());
        areas.push(
            rings
                .filter_map(Value::as_array)
                .flatten()
                .filter_map(boundary_piece)
                .collect(),
        );
    }
    if areas.len() == 1 {
        return true;
    }
    let Some(mut reached) = areas.pop() else {
        return false;
    };
    while !areas.is_empty() {
        let (joined, apart): (Vec<_>, Vec<_>) = areas
            .into_iter()
            .partition(|area| !area.is_disjoint(&reached));
        if joined.is_empty() {
            return false;
        }
        reached.extend(joined.into_iter().flatten());
        areas = apart;
    }
    sketches.len() == 1 && !sketches.contains(&None)
}

/// The curve, and which of its pieces, that one side of a region runs along. `None` when the
/// piece is not stated by its number.
fn boundary_piece(side: &Value) -> Option<Piece<'_>> {
    let entity = side.get("entity")?.as_str()?;
    let Some(fragment) = side.get("fragment").filter(|fragment| !fragment.is_null()) else {
        return Some((entity, None));
    };
    let number = |key: &str| fragment.get(key).and_then(Value::as_u64);
    Some((entity, Some((number("index")?, number("count")?))))
}

fn made_by_in(index: &StateIndex<'_>, feature: &str) -> Vec<StateBody> {
    let Some(place) = index.outputs.places.get(feature) else {
        return Vec::new();
    };
    new_after(index, place, || index.known_before(place))
}

/// The bodies of the state after `place` that are not in `before` and that the final geometry
/// does not hold as they stand there. `before` is asked only when that state holds a body; none
/// is new where it does not say.
fn new_after(
    index: &StateIndex<'_>,
    place: &Place<'_>,
    before: impl FnOnce() -> Option<BTreeSet<String>>,
) -> Vec<StateBody> {
    let Some((evaluation, after, records)) = bodies(index, place.scope, &place.after) else {
        return Vec::new();
    };
    if after.is_empty() {
        return Vec::new();
    }
    let Some(before) = before() else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for (id, name) in after {
        if before.contains(&id) {
            continue;
        }
        // A body the state names without any face states no shape: it is an identity, which
        // `identity_results` reports, and no body a conversion could read again.
        if records.faces(&id).is_empty() {
            continue;
        }
        let state_of = if index.final_faces().bodies.contains(id.as_str()) {
            // The final geometry holds this body: the state is only of use when a later feature
            // has changed it.
            if index.final_faces().same(&id, &records.faces(&id)) {
                continue;
            }
            Some(id.clone())
        } else {
            None
        };
        found.push(StateBody {
            id,
            name,
            evaluation: evaluation.clone(),
            state_of,
        });
    }
    found
}

/// Final bodies first appearing in the stored state after this feature. These are
/// ordinary output bindings, rather than historical bodies requiring an import.
#[cfg(test)]
pub(super) fn final_outputs(ir: &CadIr, feature: &str) -> Vec<String> {
    StateIndex::new(ir).final_outputs(feature)
}

fn final_outputs_at<'a>(index: &StateIndex<'a>, place: Option<&Place<'a>>) -> Vec<String> {
    let Some(place) =
        place.filter(|place| !index.omits_around(place) && !index.omits_earlier(place))
    else {
        return Vec::new();
    };
    let Some((_, after, records)) = bodies(index, place.scope, &place.after) else {
        return index.born_into_current(place);
    };
    if after.is_empty() {
        return Vec::new();
    }
    let Some(before) = index.known_before(place) else {
        return Vec::new();
    };
    after
        .into_keys()
        .filter(|id| {
            !before.contains(id)
                && index.final_faces().bodies.contains(id.as_str())
                && index.final_faces().same(id, &records.faces(id))
        })
        .collect()
}

/// Final bodies the design layer's name table states `feature` generated as a body. A source
/// with no stored states binds its parts through these names.
#[cfg(test)]
pub(super) fn named_outputs(ir: &CadIr, feature: &str) -> Vec<String> {
    ir.design
        .names
        .entries()
        .iter()
        .filter_map(|(entity, entry)| match (entity, &entry.name) {
            (
                EntityRef::Body(body),
                Some(TopoName::Generated {
                    kind: NameKind::Body,
                    feature: producer,
                    role: Some(GenerationRole::Body),
                    ..
                }),
            ) if producer.as_str() == feature => Some(body.as_str()),
            _ => None,
        })
        .filter(|id| {
            ir.geometry
                .bodies
                .iter()
                .any(|body| body.id.as_str() == *id)
        })
        .map(str::to_owned)
        .collect()
}

/// The bodies the state before `feature` holds that the state after it does not: the bodies the
/// feature consumed. Empty when the design layer stores no state on either side of it.
pub fn consumed_by(ir: &CadIr, feature: &str) -> Vec<StateBody> {
    StateIndex::new(ir).consumed_by(feature)
}

fn consumed_by_in(index: &StateIndex<'_>, feature: &str) -> Vec<StateBody> {
    let Some(place) = index.outputs.places.get(feature) else {
        return Vec::new();
    };
    if index.omits_around(place) {
        return Vec::new();
    }
    let Some((_, after, _)) = bodies(index, place.scope, &place.after) else {
        return Vec::new();
    };
    let Some((evaluation, before, _)) = bodies(index, place.scope, &place.before) else {
        return Vec::new();
    };
    before
        .into_iter()
        .filter(|(id, _)| !after.contains_key(id))
        .map(|(id, name)| StateBody {
            id,
            name,
            evaluation: evaluation.clone(),
            state_of: None,
        })
        .collect()
}

/// The records of the stored state that holds `body`.
pub fn topology(ir: &CadIr, body: &StateBody) -> Option<Topology> {
    StateIndex::new(ir).topology(body)
}

/// The most edges of a stored input state the projection samples.
const SAMPLED_EDGES: usize = 2_000;

/// The state whose change last wrote the bodies `evaluation` holds. Two states share it only when
/// every state between them records an empty difference. A change to any body, a name or a
/// placement ends the search, because the difference doesn't say which body it belongs to.
fn unchanged_writer(index: &StateIndex<'_>, evaluation: &Evaluation) -> Option<String> {
    let mut current = evaluation;
    let mut seen = BTreeSet::new();
    for _ in 0..SAMPLED_EDGES {
        if !seen.insert(current.id.as_str())
            || current.scope != evaluation.scope
            || current.configuration != evaluation.configuration
            || index.evaluations.repeated.contains(current.id.as_str())
        {
            return None;
        }
        // A missing or unreadable state never supplies an unchanged-body proof.
        index.resolve(current)?;
        let content = current.content.as_ref()?;
        if content.delta != StateDelta::default() {
            return Some(current.id.as_str().to_owned());
        }
        match &content.base {
            StateBase::Evaluation(id) => current = *index.evaluations.ids.get(id.as_str())?,
            // Do not join independent current-state or empty roots.
            StateBase::Current(_) | StateBase::Empty => {
                return Some(current.id.as_str().to_owned());
            }
        }
    }
    None
}

/// The input topology of `feature` as the history mappers read it: the faces and edges of the
/// state stored just before it, with each edge sampled and the faces beside it named. A face
/// that borders an edge the projection cannot sample (a carrier other than a line or a circle)
/// is left out, so a pick of it is refused rather than read from a partial boundary. `None`
/// when the design layer stores no state before the feature, or the state exceeds the sampling bounds.
#[cfg(test)]
pub(crate) fn input_topology(ir: &CadIr, feature: &str) -> Option<Value> {
    StateIndex::new(ir).input_topology(feature)
}

/// The nearest stored state at or before `rank` that is the input of a feature at `place`:
/// `Some(None)` when several states stand at that boundary.
fn nearest_input<'a>(
    index: &StateIndex<'a>,
    place: &Place<'_>,
    rank: usize,
) -> Option<Option<&'a Evaluation>> {
    // A scope that states its own evaluations has its input among them: the nearest
    // earlier one of another component is that component's shape. Streams that state
    // none are connected only by the global order.
    let states = index
        .scope_evaluations
        .get(place.scope.definition.as_str())
        .unwrap_or(&index.input_evaluations);
    states
        .range(..=rank)
        .next_back()
        .map(|(_, evaluation)| *evaluation)
}

/// The sampled edges that bound `face`.
fn edges_of<'v>(edges: &'v [Value], face: &Value) -> Vec<&'v Value> {
    edges
        .iter()
        .filter(|edge| {
            edge.get("faces")
                .and_then(Value::as_array)
                .is_some_and(|faces| faces.contains(face))
        })
        .collect()
}

/// Points along each of `edges` of `body`.
fn outlines(
    records: &cadmpeg_ir::document::Topology,
    edges: &[&Value],
    body: &str,
) -> Option<FlatFace> {
    edges
        .iter()
        .map(|edge| crate::input_edges::outline_in(records, edge.get("edge")?.as_str()?, body))
        .collect()
}

/// Whether two stored surfaces are the same one, or planes that lie in each other.
fn same_surface(a: &Value, b: &Value) -> bool {
    // Wider than the distance at which an end face counts as lying in a sketch's plane.
    const APART: f64 = 1e-5;
    const TILT: f64 = 1e-6;
    let plane = |surface: &Value| {
        (super::json::kind(surface) == Some("plane"))
            .then(|| {
                Some((
                    super::json::vector(surface.get("origin")?)?,
                    super::json::vector(surface.get("normal")?)?,
                ))
            })
            .flatten()
    };
    a == b
        || plane(a).zip(plane(b)).is_some_and(|((p, n), (q, m))| {
            use super::stored_solid::{cross, dot, norm, sub};
            norm(cross(n, m)) <= TILT && dot(sub(p, q), n).abs() <= APART
        })
}

fn input_evaluation<'a>(
    index: &StateIndex<'a>,
    feature: &str,
    pinned: Option<&Position>,
) -> Option<&'a Evaluation> {
    let place = index.outputs.places.get(feature)?;
    let rank = index.outputs.positions.get(&place.before)?;
    let evaluation = if let Some(position) = pinned {
        if index.outputs.positions.get(position)? > rank {
            return None;
        }
        (*index.pinned_evaluations.get(position)?)?
    } else if let Some(evaluation) = exact_evaluation(index, place) {
        // Adjacent container boundaries can share a traversal rank. The exact
        // position before this consumer is stronger evidence than that rank.
        evaluation?
    } else {
        nearest_input(index, place, *rank)??
    };
    Some(evaluation)
}

/// What the consumer's own scope states at the position just before it; any scope's when
/// its scope states no evaluations. `None` when nothing is stated there.
fn exact_evaluation<'a>(
    index: &StateIndex<'a>,
    place: &Place<'a>,
) -> Option<Option<&'a Evaluation>> {
    let scope = place.scope.definition.as_str();
    if index.scope_evaluations.contains_key(scope) {
        index
            .scoped_positions
            .get(&(scope, place.before.clone()))
            .copied()
    } else {
        index.pinned_evaluations.get(&place.before).copied()
    }
}

/// Full topology from the same input evaluation used by blend selection projection.
pub(super) fn blend_input(ir: &CadIr, feature: &str) -> Option<Value> {
    StateIndex::new(ir).blend_input(feature)
}

/// Whether `evaluation` is the current state right before the feature at `place`, not an earlier
/// one that is merely the nearest.
fn stands_right_before(place: &Place<'_>, evaluation: &Evaluation) -> bool {
    evaluation.scope == place.scope.definition
        && evaluation.configuration == place.scope.active_configuration
        && evaluation.status == EvaluationStatus::Current
        && (evaluation.of == Evaluated::State(place.before.clone())
            || place.input_after.as_ref().is_some_and(|previous| {
                evaluation.of
                    == Evaluated::State(Position::After(Member::Feature(previous.clone())))
            }))
}

fn input_topology_in(
    index: &StateIndex<'_>,
    feature: &str,
    pinned: Option<&Position>,
) -> Option<Value> {
    let place = index.outputs.places.get(feature)?;
    let evaluation = input_evaluation(index, feature, pinned)?;
    let state = index.resolve(evaluation)?;
    // A state past the sampling bound is never sampled. Decide that on the typed
    // records before copying them to JSON: the copy of a
    // whole assembly's geometry for each blend ran a large assembly out of memory.
    if state.state.records().bodies.is_empty()
        || state.state.records().bodies.len() > SAMPLED_EDGES
        || state.state.records().faces.len() > SAMPLED_EDGES
        || state.state.records().edges.len() > SAMPLED_EDGES
    {
        return None;
    }
    if state.state.names().len() > SAMPLED_EDGES {
        return None;
    }
    if let Some(position) = pinned {
        let pin_rank = index.outputs.positions.get(position)?;
        if holds_later_body(index, place.scope, state.state.records(), *pin_rank) {
            return None;
        }
    }
    let proven_shell_input = stands_right_before(place, evaluation);
    let complete_face_count = state.state.records().faces.len();
    let omits = index.hides(evaluation, &state);
    let mut state = index.sampled_input(&state)?;
    if omits {
        mark_omitted(&mut state)?;
    }
    let complete =
        proven_shell_input && state.get("faces")?.as_array()?.len() == complete_face_count;
    let fields = state.as_object_mut()?;
    fields.insert("shell_complete".into(), json!(complete));
    fields.insert(
        "id".to_owned(),
        json!(if pinned.is_some() {
            format!("{feature}:{}:design-input", evaluation.id.as_str())
        } else {
            format!("{feature}:design-input")
        }),
    );
    fields.insert("input_of".to_owned(), json!(feature));
    let body_writers = unchanged_writer(index, evaluation)
        .and_then(|writer| {
            Some(
                state
                    .get("bodies")?
                    .as_array()?
                    .iter()
                    .map(|body| json!({"body": body, "writer": writer}))
                    .collect::<Vec<_>>(),
            )
        })
        .unwrap_or_default();
    state
        .as_object_mut()?
        .insert("body_writers".into(), json!(body_writers));
    // The feature whose end state is the input the consumer reads, so a pick pinned
    // to that state is recognized as an input pick.
    if let (None, Some(previous), Some(fields)) =
        (pinned, &place.input_after, state.as_object_mut())
    {
        fields.insert("input_after".to_owned(), json!(previous.as_str()));
    }
    Some(state)
}

fn mark_omitted(topology: &mut Value) -> Option<()> {
    topology
        .get_mut("bodies")?
        .as_array_mut()?
        .push(json!(OMITTED_BODIES));
    Some(())
}

/// A complete capture is not proof of an input body when that body's declared new-body
/// extrude has not executed at the pinned position.
fn holds_later_body(
    index: &StateIndex<'_>,
    scope: &DesignScope,
    records: &Topology,
    pin_rank: usize,
) -> bool {
    records.bodies.iter().any(|body| {
        index
            .outputs
            .new_body_births
            .get(body.id.as_str())
            .is_some_and(|(owner, birth)| owner == scope.definition.as_str() && *birth > pin_rank)
    })
}

/// Geometry sampling depends only on the resolved state, not the requesting feature.
fn sample_input(state: &StoredState) -> Option<Value> {
    let records = state.state.records();
    if records.faces.len() > SAMPLED_EDGES {
        return None;
    }
    let entity_names: Vec<Value> = if state.reads_names() {
        state
            .state
            .names()
            .iter()
            .map(|(entity, entry)| {
                json!({"entity": entity, "name": entry.name, "native": entry.native})
            })
            .collect()
    } else {
        Vec::new()
    };
    // One record at a time becomes JSON, and only the fields read here are kept: the JSON of
    // a whole state is many times its records.
    let faces = by_id(&records.faces, |mut row| {
        let fields = row.as_object_mut()?;
        Some(FaceRow {
            shell: fields.remove("shell"),
            loops: fields.remove("loops"),
            surface: fields.remove("surface"),
            sense: fields.remove("sense"),
        })
    })?;
    let loops = by_id(&records.loops, |mut row| {
        Some(row.pointer_mut("/boundary/coedges").map(Value::take))
    })?;
    let coedges = by_id(&records.coedges, |row| Some(text(&row, "edge")))?;
    let shells = by_id(&records.shells, |row| Some(text(&row, "region")))?;
    let regions = by_id(&records.regions, |row| Some(text(&row, "body")))?;
    let bodies: BTreeSet<&str> = records.bodies.iter().map(|body| body.id.as_str()).collect();
    let surfaces: BTreeMap<&str, _> = records
        .surfaces
        .iter()
        .map(|surface| (surface.id.as_str(), surface))
        .collect();
    let owner = |face: &str| -> Option<&str> {
        let shell = faces.get(face)?.shell.as_ref()?.as_str()?;
        let region = shells.get(shell)?.as_deref()?;
        let body = regions.get(region)?.as_deref()?;
        bodies.contains(body).then_some(body)
    };
    // The faces each edge borders.
    let mut edge_faces: BTreeMap<String, Vec<&str>> = BTreeMap::new();
    for (face, row) in &faces {
        let face = face.as_str();
        let loop_ids: Vec<&Value> = match &row.loops {
            Some(set) if set.get("kind").and_then(Value::as_str) == Some("classified") => {
                let mut ids = vec![set.get("outer")?];
                ids.extend(set.get("inner")?.as_array()?);
                ids
            }
            Some(set) => set.get("loops")?.as_array()?.iter().collect(),
            None => return None,
        };
        for id in loop_ids {
            let ring = loops.get(id.as_str()?)?;
            for coedge in ring.as_ref()?.as_array()? {
                let edge = coedges.get(coedge.as_str()?)?.clone()?;
                edge_faces.entry(edge).or_default().push(face);
            }
        }
    }
    // Wire edges are input geometry too, even when no face borders them.
    let stored_edges = by_id(&records.edges, |mut row| {
        Some(row.as_object_mut()?.remove("ends"))
    })?;
    if stored_edges.len() > SAMPLED_EDGES {
        return None;
    }
    for edge in stored_edges.keys() {
        edge_faces.entry(edge.clone()).or_default();
    }
    if edge_faces.len() > SAMPLED_EDGES {
        return None;
    }
    let lookup = crate::input_edges::Records::new(records);
    // All faces incident to each vertex, including faces reached through other
    // edges. Build this before sampling so an unread carrier cannot hide adjacency.
    let mut vertex_faces: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for (edge, beside) in &edge_faces {
        if let Some(ends) = stored_edges.get(edge.as_str()).and_then(Option::as_ref) {
            for at in ["start", "end"] {
                if let Some(vertex) = ends.get(at).and_then(Value::as_str) {
                    vertex_faces
                        .entry(vertex)
                        .or_default()
                        .extend(beside.iter().copied());
                }
            }
        }
    }
    let mut sampled = Vec::new();
    let mut unsampled: BTreeSet<&str> = BTreeSet::new();
    for (edge, beside) in &edge_faces {
        // Shared carriers can border faces from different bodies. Sampling is
        // unambiguous only when those bodies have the same placement. A wire edge
        // borders no face, so every body of the state is a candidate for it.
        let owning: Vec<&str> = if beside.is_empty() {
            bodies.iter().copied().collect()
        } else {
            beside.iter().filter_map(|face| owner(face)).collect()
        };
        let first_body = bodies.first().copied()?;
        let edge_body = owning.first().copied().unwrap_or(first_body);
        let placed = lookup.placement(edge_body);
        let same_placement = owning.iter().all(|body| lookup.placement(body) == placed);
        match same_placement
            .then(|| crate::input_edges::sample_in(&lookup, edge, edge_body))
            .flatten()
        {
            Some(mut sample) => {
                if let Some(fields) = sample.as_object_mut() {
                    fields.insert("faces".to_owned(), json!(beside));
                    // Which vertex each sampled end is, for selections that name a vertex.
                    if let Some(ends) = stored_edges.get(edge.as_str()).and_then(Option::as_ref) {
                        fields.insert("ends_vertices".to_owned(), ends.clone());
                        let at = |key: &str| {
                            ends.get(key)
                                .and_then(Value::as_str)
                                .and_then(|id| vertex_faces.get(id))
                                .into_iter()
                                .flatten()
                                .copied()
                                .collect::<Vec<_>>()
                        };
                        fields.insert(
                            "ends_faces".to_owned(),
                            json!({"start": at("start"), "end": at("end")}),
                        );
                    }
                    // Faces that run on tangentially leave a blend nothing to take.
                    if let [first, second] = beside.as_slice() {
                        let surface = |face: &str| -> Option<Value> {
                            let id = faces.get(face)?.surface.as_ref()?.as_str()?;
                            // Only these two are judged; a spline's JSON can be large.
                            let surface = surfaces.get(id).filter(|surface| {
                                matches!(
                                    surface.geometry.solved(),
                                    Some(
                                        SolvedSurfaceGeometry::Plane(_)
                                            | SolvedSurfaceGeometry::Cylinder(_)
                                    )
                                )
                            })?;
                            serde_json::to_value(surface)
                                .ok()?
                                .pointer_mut("/geometry/value")
                                .map(Value::take)
                        };
                        let tangent = first != second
                            && lookup
                                .placement(edge_body)
                                .zip(surface(first))
                                .zip(surface(second))
                                .zip(fields.get("interior"))
                                .is_some_and(|(((transform, a), b), point)| {
                                    crate::input_edges::tangent_faces(transform, &a, &b, point)
                                });
                        if tangent {
                            fields.insert("smooth".to_owned(), json!(true));
                        }
                    }
                }
                sampled.push(sample);
            }
            None => unsampled.extend(beside.iter().copied()),
        }
    }
    let mut kept = Vec::new();
    let mut face_geometry = Vec::new();
    let mut unsampled_faces = Vec::new();
    let mut owners = Vec::new();
    for (face, row) in &faces {
        let face = face.as_str();
        if let Some(body) = owner(face) {
            owners.push(json!({"face": face, "body": body}));
        }
        let Some(surface) = row
            .surface
            .as_ref()
            .and_then(Value::as_str)
            .and_then(|id| surfaces.get(id))
            .and_then(|surface| serde_json::to_value(surface).ok())
            .and_then(|mut surface| surface.pointer_mut("/geometry/value").map(Value::take))
            .map(|mut surface| {
                crate::state_parts::pack_poles(&mut surface);
                surface
            })
        else {
            continue;
        };
        // Left out of the members, but its surface still makes a witness of it ambiguous.
        if unsampled.contains(face) {
            unsampled_faces.push(object([("face", json!(face)), ("surface", surface)]));
            continue;
        }
        let reversed = match row.sense.as_ref().and_then(Value::as_str) {
            Some("forward") => false,
            Some("reversed") => true,
            _ => continue,
        };
        kept.push(face);
        face_geometry.push(object([
            ("face", json!(face)),
            ("surface", surface),
            ("reversed", json!(reversed)),
        ]));
    }
    let edges: Vec<&str> = edge_faces.keys().map(String::as_str).collect();
    // A saved free edge is an edge a pick can name, but no body that a step takes or changes.
    let held: BTreeSet<&str> = records
        .bodies
        .iter()
        .filter(|body| body.kind != cadmpeg_ir::topology::BodyKind::Wire)
        .map(|body| body.id.as_str())
        .collect();
    // The bodies of a kind whose surfaces are stated where the model has them.
    let unmoved = |kind: cadmpeg_ir::topology::BodyKind| -> Vec<&str> {
        records
            .bodies
            .iter()
            .filter(|body| body.kind == kind)
            .filter(|body| {
                body.transform
                    .is_none_or(|placed| placed == cadmpeg_ir::transform::Transform::identity())
            })
            .map(|body| body.id.as_str())
            .collect()
    };
    let solids = unmoved(cadmpeg_ir::topology::BodyKind::Solid);
    let general = unmoved(cadmpeg_ir::topology::BodyKind::General);
    // `json!` copies what it is given, so the large rows are moved in.
    let mut row = object([
        ("bodies", json!(held)),
        ("solid_bodies", json!(solids)),
        ("faces", json!(kept)),
        ("edges", json!(edges)),
        ("edge_geometry", Value::Array(sampled)),
        ("entity_names", Value::Array(entity_names)),
        ("face_geometry", Value::Array(face_geometry)),
        ("face_owners", Value::Array(owners)),
        ("unsampled_faces", Value::Array(unsampled_faces)),
        ("body_writers", json!([])),
        ("vertices", json!([])),
    ]);
    if let Some(fields) = row.as_object_mut().filter(|_| !general.is_empty()) {
        fields.insert("general_bodies".to_owned(), json!(general));
    }
    Some(row)
}

/// The fields of a face that sampling reads.
struct FaceRow {
    shell: Option<Value>,
    loops: Option<Value>,
    surface: Option<Value>,
    sense: Option<Value>,
}

fn text(row: &Value, key: &str) -> Option<String> {
    row.get(key).and_then(Value::as_str).map(str::to_owned)
}

/// An object holding `fields`, without copying their values.
fn object<const N: usize>(fields: [(&str, Value); N]) -> Value {
    Value::Object(
        fields
            .into_iter()
            .map(|(key, value)| (key.to_owned(), value))
            .collect(),
    )
}

/// What `keep` holds of each record's JSON, by record id. The last of a repeated id wins.
fn by_id<T: serde::Serialize, R>(
    records: &[T],
    keep: impl Fn(Value) -> Option<R>,
) -> Option<BTreeMap<String, R>> {
    let mut rows = BTreeMap::new();
    for record in records {
        let row = serde_json::to_value(record).ok()?;
        let Some(id) = text(&row, "id") else {
            continue;
        };
        if let Some(kept) = keep(row) {
            rows.insert(id, kept);
        }
    }
    Some(rows)
}

#[cfg(test)]
pub(crate) mod tests;
