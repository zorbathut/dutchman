//! Plain measures of the bodies a Fusion design stores after each feature: their boxes, face
//! counts and volumes, for a writer that compares its own replay with the source step by step.
//!
//! A state describes the whole design, so a component's part reads the design it was sliced from
//! and keeps the bodies its own definition owns. Everything is in the space of the owner's own
//! records, with each body's transform applied: occurrence placements and the state's poses move
//! no body here.
//!
//! Only Fusion's states are measured. What other formats store at a step has not been compared
//! with their files yet.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::OnceLock;

use cadmpeg_core::decode::{DecodeArena, DecodeContext, DecodePolicy, ResourceLimits};
use cadmpeg_core::parallelism::serially;
use cadmpeg_ir::design::edit::state_view::ResolvedState;
use cadmpeg_ir::design::evaluation::{Evaluation, EvaluationStatus, StateBase, StateDelta};
use cadmpeg_ir::design::feature::{Feature, FeatureOperation, OperationFamily};
use cadmpeg_ir::design::refs::RecordRef;
use cadmpeg_ir::document::Topology;
use cadmpeg_ir::geometry::SolvedSurfaceGeometry;
use cadmpeg_ir::schema::EntitySchema;
use cadmpeg_ir::topology::BodyKind;
use cadmpeg_ir::units::FinitePoint3;
use cadmpeg_ir::CadIr;
use cadmpeg_measure::value::{BoxKind, BoxValue, Quantity, Reading};
use cadmpeg_measure::{MeasureInput, MeasureOptions, Measurer, Selection, WorkProfile};
use serde_json::Value;

use super::qualified::{history_of, Assumed, At as AssumedAt, Qualifiers};
use super::StateIndex;
use crate::{Loss, Model};

/// Ceilings against a hostile file, for a whole design: the records one state may hold, the
/// records all states may hold together, and the faces measured over all of them. Past them a
/// state is unknown. They are not measured costs.
#[derive(Clone, Copy, Debug)]
struct Limits {
    state_records: usize,
    records: usize,
    faces: usize,
}

const LIMITS: Limits = Limits {
    state_records: 1_000_000,
    records: 20_000_000,
    faces: 200_000,
};

/// How far apart (mm, and in each component of a unit direction) two carriers of one surface may
/// be stored for the faces on them to count as one.
const SAME_SURFACE: f64 = 1e-6;

/// The lowest and the highest corner of a box, in millimeters.
pub type Corners = ([f64; 3], [f64; 3]);

/// The box of a stored body, as closely as it is known.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StoredBox {
    /// A box that contains the body.
    pub outer: Corners,
    /// A box the body reaches on every side, when one is known. The same box as `outer` when
    /// that one is tight.
    pub inner: Option<Corners>,
}

/// A solid or sheet body of a stored state. A measure that isn't known is `None`.
#[derive(Clone, Debug, PartialEq)]
pub struct MeasuredBody {
    /// The body's id in the state.
    pub id: String,
    pub bounds: Option<StoredBox>,
    /// The number of its faces with adjacent pieces of one surface counted once, and as stored.
    /// Known only for a body with nothing but planes, cylinders, cones and spheres.
    pub faces: Option<(u64, u64)>,
    /// The volume of a solid and the error stated for it, in cubic millimeters.
    pub volume: Option<(f64, f64)>,
    /// The center of mass of a solid and the error stated for it, in millimeters.
    pub centroid: Option<([f64; 3], f64)>,
    /// The part of the volume's error that comes from computing it. The rest is what the file
    /// leaves open: the tolerances it declares, and gaps and offsets between its faces and edges.
    pub volume_computing: f64,
    /// The number of separate pieces the body has.
    pub pieces: usize,
    /// The design ends with this body exactly as it is here: no later step changes it.
    pub as_it_ends: bool,
}

/// The bodies a design stores after one step.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StoredStep {
    pub bodies: Vec<MeasuredBody>,
    /// Whether the number of `bodies` is evidence. Not when the reader left bodies out of the
    /// states, or put some in on an assumption.
    pub counted: bool,
    /// Whether `bodies` is certain to hold every body the component has here. A step can't be
    /// confirmed without that: the body it makes may be the one left out.
    pub complete: bool,
    /// The state may lack the step's last changes, and nothing in the file says so: Fusion can
    /// store a state for each instance of a pattern and each body of an import, and name one of
    /// the earlier ones as the step's.
    pub may_be_short: bool,
}

/// The stored states of one design, measured together the first time any of them is asked for
/// and shared by all its components.
pub struct DesignStates<'a> {
    design: &'a Model,
    qualifiers: Qualifiers,
    limits: Limits,
    measured: OnceLock<Measured>,
}

/// Everything measured, as plain values.
#[derive(Debug, Default)]
struct Measured {
    /// By the feature the state comes after.
    steps: BTreeMap<String, Step>,
    owned: Owned,
}

/// The stored histories each definition has bodies of, in any state and at the end. `None` stands
/// for a body whose id names no history. Filled only when a history may lack its last changes.
#[derive(Debug, Default)]
struct Owned {
    histories: BTreeMap<String, BTreeSet<Option<String>>>,
    /// The design ends with a solid or sheet that no definition owns: it can be anyone's.
    unsure: bool,
}

impl Owned {
    /// Whether `owner` has bodies, and none of them can be of one of `histories`.
    fn outside(&self, owner: &str, histories: &BTreeSet<String>) -> bool {
        let of = |history: &Option<String>| {
            history
                .as_ref()
                .is_none_or(|history| histories.contains(history))
        };
        !self.unsure
            && self
                .histories
                .get(owner)
                .is_some_and(|own| !own.iter().any(of))
    }

    fn add(&mut self, body: &str, owner: &str) {
        let own = self.histories.entry(owner.to_owned()).or_default();
        own.insert(history_of(body).map(str::to_owned));
    }

    /// Takes the bodies of `state`, a state of `scope`. cadmpeg gives a body without a stated
    /// owner to the scope. A saved wire can be one, so the scope has a wire, or a body shown by an
    /// instance, only where the design ends with it there. `last` has the owners at the end.
    fn add_state(&mut self, state: &ResolvedState, scope: &str, last: &HashMap<&str, &str>) {
        let shown: BTreeSet<&str> = state
            .instance_bodies()
            .values()
            .flatten()
            .map(|body| body.as_str())
            .collect();
        for body in &state.records().bodies {
            let id = body.id.as_str();
            let Some(owner) = state.owners().get(&body.id).map(|owner| owner.as_str()) else {
                continue;
            };
            let loose = body.kind == BodyKind::Wire || shown.contains(id);
            if !loose || owner != scope || last.get(id) == Some(&scope) {
                self.add(id, owner);
            }
        }
    }

    /// Takes the bodies the design ends with. A saved wire without an owner is no body of a
    /// component.
    fn add_end(&mut self, ir: &CadIr, last: &HashMap<&str, &str>) {
        for body in &ir.geometry.bodies {
            match last.get(body.id.as_str()) {
                Some(owner) => self.add(body.id.as_str(), owner),
                None => self.unsure |= body.kind != BodyKind::Wire,
            }
        }
    }
}

/// The definition that owns each body the design ends with.
fn last_owners(ir: &CadIr) -> HashMap<&str, &str> {
    let mut owners = HashMap::new();
    for definition in &ir.model.product_definitions {
        let shown = definition.instance_bodies.iter();
        let shown = shown.flat_map(|instance| &instance.bodies);
        for body in definition.bodies.iter().chain(shown) {
            owners
                .entry(body.as_str())
                .or_insert(definition.id.as_str());
        }
    }
    owners
}

#[derive(Debug)]
struct Step {
    rank: usize,
    scope: String,
    counted: bool,
    /// The histories whose last changes the state may lack, when nothing else makes the number of
    /// bodies uncertain. A component without a body of them lacks none.
    short_of: BTreeSet<String>,
    /// The state is the design as it ends, standing for the step.
    as_current: bool,
    /// Which component a body belonged to here may not be its owner now.
    owners_unsure: bool,
    may_be_short: bool,
    bodies: Vec<Held>,
}

/// A body of a state.
#[derive(Debug)]
struct Held {
    /// The definition that owns it, now.
    owner: String,
    /// The feature after which it first exists, when that is certain.
    born: Option<String>,
    body: MeasuredBody,
}

/// Whose bodies of a state to keep.
enum Owner {
    /// The part is the whole design: every body, as long as one definition owns them all.
    Whole,
    /// The product definition with this id.
    Definition(String),
    /// The definition whose history the state belongs to.
    Scope,
}

impl<'a> DesignStates<'a> {
    /// The states of `design`, qualified by what the reader reported in `losses`. `top` when it
    /// is the converted design itself, not a file one refers to.
    pub fn new(design: &'a Model, losses: &[Loss], top: bool) -> Self {
        Self {
            design,
            qualifiers: Qualifiers::read(losses, &design.ir, &design.name, top),
            limits: LIMITS,
            measured: OnceLock::new(),
        }
    }

    /// The bodies of `part` the source stores after `feature`. `part` is the design or a slice
    /// of it. `None` when nothing usable is stored there, which is unknown, not "no bodies".
    pub fn after(&self, part: &Model, feature: &str) -> Option<StoredStep> {
        let owner = self.owner(part)?;
        let step = self.measured().steps.get(feature)?;
        let wanted = match &owner {
            Owner::Definition(id) => Some(id.as_str()),
            Owner::Scope => Some(step.scope.as_str()),
            Owner::Whole => {
                let owners: BTreeSet<&str> =
                    step.bodies.iter().map(|held| held.owner.as_str()).collect();
                if owners.len() > 1 {
                    return None;
                }
                None
            }
        };
        // A state gives each body its owner now. One that came into the component later was not
        // built by the component's own features, so its history can't be expected to hold it.
        let built = |held: &Held| {
            held.born.as_deref().is_some_and(|born| {
                let mut features = part.ir.design.features.iter();
                features.any(|feature| feature.id.as_str() == born)
            })
        };
        // Where owners aren't certain, a body left out may have been the component's here: its own
        // one that nothing says the part built, or another's that the part may have built.
        let doubtful = |held: &Held| {
            wanted.is_some_and(|wanted| {
                if held.owner == wanted {
                    !built(held)
                } else {
                    held.born.is_none() || built(held)
                }
            })
        };
        // A component's bodies can be of several histories, and a history can hold bodies of
        // several components. What a history lacks is no doubt about a component that is never
        // seen with a body of it, as long as no body can have changed hands. One case stays
        // unseen: a body of this component that the missing changes make and a later step uses
        // up. No state shows it and cadmpeg doesn't report it. A replay lacks it as well, since no
        // step with a known state makes it.
        let counted = step.counted
            || !step.short_of.is_empty()
                && !step.owners_unsure
                && wanted
                    .is_some_and(|wanted| self.measured().owned.outside(wanted, &step.short_of));
        let complete = counted && !(step.owners_unsure && step.bodies.iter().any(doubtful));
        Some(StoredStep {
            bodies: step
                .bodies
                .iter()
                .filter(|held| {
                    wanted.is_none_or(|wanted| {
                        held.owner == wanted && (!step.owners_unsure || built(held))
                    })
                })
                .map(|held| held.body.clone())
                .collect(),
            counted,
            complete,
            may_be_short: step.may_be_short,
        })
    }

    fn measured(&self) -> &Measured {
        self.measured.get_or_init(|| {
            let ir = &self.design.ir;
            let fusion = ir
                .source
                .as_ref()
                .is_some_and(|source| source.format() == "f3d");
            if !fusion || ir.fragment || ir.design.evaluations.is_empty() {
                return Measured::default();
            }
            // Measuring is third-party code on file-controlled geometry, as decoding is.
            // The passes are many and short: worker threads would keep the memory each one frees.
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                serially(|| measure_all(ir, &self.qualifiers, self.limits))
            }))
            .unwrap_or_default()
        })
    }

    /// Whose bodies `part` holds. A slice keeps its scope's body list but not the geometry of
    /// other components, so its own document can't resolve a state.
    fn owner(&self, part: &Model) -> Option<Owner> {
        if !part.ir.fragment {
            return std::ptr::eq(part, self.design).then_some(Owner::Whole);
        }
        // A part read from another file has ids of its own, which mean nothing in this design.
        if self.design.source_file != part.source_file {
            return None;
        }
        let mut owners = part.ir.geometry.bodies.iter().map(|body| {
            self.design
                .ir
                .model
                .product_definitions
                .iter()
                .find(|definition| definition.bodies.contains(&body.id))
                .map(|definition| definition.id.as_str())
        });
        let owner = owners.next()?;
        if owners.any(|other| other != owner) {
            return None;
        }
        Some(owner.map_or(Owner::Scope, |id| Owner::Definition(id.to_owned())))
    }
}

/// The state the walk stands at, and what is known of its bodies.
struct At<'a> {
    evaluation: &'a Evaluation,
    state: ResolvedState,
    /// The measures of its bodies made so far.
    known: BTreeMap<String, MeasuredBody>,
    /// The bodies that are here as the design ends with them.
    ends: BTreeSet<String>,
}

/// Measures every stored state of `ir`, from the last step back. Fusion states each state as a
/// change of the next later one, so each is one change away from the state just resolved, and
/// only the bodies the change touches need measuring.
fn measure_all(ir: &CadIr, qualifiers: &Qualifiers, limits: Limits) -> Measured {
    let index = StateIndex::new(ir);
    let mut steps: Vec<(usize, &str, &Evaluation)> = index
        .outputs
        .places
        .iter()
        .filter_map(|(feature, place)| {
            // `None` as well when two states claim this position.
            let evaluation = index.pinned_evaluations.get(&place.after).copied()??;
            let rank = *index.outputs.positions.get(&place.after)?;
            (evaluation.scope == place.scope.definition).then_some((
                rank,
                feature.as_str(),
                evaluation,
            ))
        })
        .collect();
    steps.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(b.1)));
    let chain_limits = ResourceLimits::default();
    let mut resolver = ir.evaluation_resolver().with_max_cached_states(0);
    let mut sizes: HashMap<&str, usize> = HashMap::new();
    let mut current: HashMap<&str, bool> = HashMap::new();
    let mut held: BTreeSet<String> = ir
        .geometry
        .bodies
        .iter()
        .map(|body| body.id.as_str().to_owned())
        .collect();
    let (mut records_left, mut faces_left) = (limits.records, limits.faces);
    let mut out = Measured::default();
    // The bodies each resolved state holds, whether or not it turns out to be evidence.
    let mut present: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let last = if qualifiers.short() {
        last_owners(ir)
    } else {
        HashMap::new()
    };
    let mut at: Option<At<'_>> = None;
    for (rank, feature, evaluation) in steps {
        // Decided on the stated sizes: resolving a state copies all of its records.
        let size = stated_size(&index, evaluation, &mut sizes);
        let fits = size <= limits.state_records && size <= records_left;
        records_left = records_left.saturating_sub(size.max(1));
        if !fits {
            at = None;
            continue;
        }
        if !is_current(&index, evaluation, &mut current) {
            at = None;
            continue;
        }
        let resolved = match &at {
            Some(at) => resolver.resolve_with_parent(
                &at.evaluation.id,
                &at.state,
                &evaluation.id,
                &chain_limits,
            ),
            None => resolver.resolve(&evaluation.id, &chain_limits),
        };
        let Ok(state) = resolved else {
            at = None;
            continue;
        };
        sizes.insert(
            evaluation.id.as_str(),
            crate::ir_retain::identities(state.records()).len(),
        );
        let (mut known, ends) = carried(ir, at.take(), evaluation, &state);
        let here: BTreeSet<String> = state
            .records()
            .bodies
            .iter()
            .map(|body| body.id.as_str().to_owned())
            .collect();
        held.extend(here.iter().cloned());
        present.insert(feature.to_owned(), here);
        // A body whose own new-body feature runs later can't be part of this state.
        let early = state.records().bodies.iter().any(|body| {
            index
                .outputs
                .new_body_births
                .get(body.id.as_str())
                .is_some_and(|(scope, birth)| scope == evaluation.scope.as_str() && *birth > rank)
        });
        if qualifiers.short() {
            let scope = evaluation.scope.as_str();
            out.owned.add_state(&state, scope, &last);
        }
        if !early {
            let left_out: BTreeSet<&str> = state
                .instance_bodies()
                .values()
                .flatten()
                .map(|body| body.as_str())
                .collect();
            if let Some(bodies) = step(ir, &state, &left_out, &ends, &mut known, &mut faces_left) {
                out.steps.insert(
                    feature.to_owned(),
                    Step {
                        rank,
                        scope: evaluation.scope.as_str().to_owned(),
                        counted: true,
                        short_of: BTreeSet::new(),
                        as_current: evaluation.content.as_ref().is_some_and(|content| {
                            matches!(content.base, StateBase::Current(_))
                                && content.delta == StateDelta::default()
                        }),
                        owners_unsure: qualifiers.owners_unsure,
                        may_be_short: false,
                        bodies,
                    },
                );
            }
        }
        at = Some(At {
            evaluation,
            state,
            known,
            ends,
        });
    }
    if qualifiers.short() {
        out.owned.add_end(ir, &last);
    }
    // Last, because a loss may name any body some state holds.
    let mut timelines = BTreeMap::new();
    out.steps.retain(|feature, step| {
        let (assumed, timeline) = timelines.entry(step.scope.clone()).or_insert_with(|| {
            (
                qualifiers.of(&step.scope, |body| held.contains(body)),
                Timeline::read(&index, &step.scope, &present),
            )
        });
        assumed
            .as_ref()
            .is_some_and(|assumed| timeline.settle(ir, feature, step, assumed))
    });
    out
}

/// What the timeline of a scope itself says about its states.
#[derive(Debug, Default)]
struct Timeline {
    ranks: BTreeMap<String, usize>,
    /// The feature after which each body first exists, when that is certain.
    born: BTreeMap<String, Option<String>>,
    /// Where the first feature stands that may change bodies and has no state.
    first_gap: Option<usize>,
    /// A feature that may change bodies has no state that could be read, and another such feature
    /// follows it: what bodies there were between the two is not known. After the last one, the
    /// design stands as it ends.
    unseen: bool,
    /// Where the last feature stands that may move a body to another component.
    last_giver: Option<usize>,
    /// The features at which a body that a stored-geometry feature brought in is still missing.
    late: BTreeSet<String>,
    /// The features that can store several states and name an earlier one ([`stores_several`]).
    several: BTreeSet<String>,
    /// The stored histories the ids of the bodies name.
    histories: BTreeSet<String>,
}

impl Timeline {
    fn read(
        index: &StateIndex<'_>,
        scope: &str,
        present: &BTreeMap<String, BTreeSet<String>>,
    ) -> Self {
        let features: HashMap<&str, &Feature> = index
            .ir
            .design
            .features
            .iter()
            .map(|feature| (feature.id.as_str(), feature))
            .collect();
        let mut order: Vec<(usize, &Feature, &super::Place<'_>)> = index
            .outputs
            .places
            .iter()
            .filter(|(_, place)| place.scope.definition.as_str() == scope)
            .filter_map(|(id, place)| {
                let rank = *index.outputs.positions.get(&place.after)?;
                Some((rank, *features.get(id.as_str())?, place))
            })
            .collect();
        order.sort_by_key(|(rank, ..)| *rank);
        let mut timeline = Self {
            histories: present
                .values()
                .flatten()
                .filter_map(|body| history_of(body))
                .map(str::to_owned)
                .collect(),
            ..Self::default()
        };
        // Bodies stored-geometry features brought in, until one state holds them all: cadmpeg
        // 0.7.11 can show some of them one state too late.
        let mut awaited: BTreeSet<&str> = BTreeSet::new();
        let mut gap = false;
        let mut pending = false;
        for (rank, feature, place) in order {
            let id = feature.id.as_str();
            timeline.ranks.insert(id.to_owned(), rank);
            let operation = &feature.definition.operation;
            let configuration = place.scope.active_configuration.as_ref();
            // Suppressed, or of a kind that changes no state.
            let stateless = index
                .ir
                .is_stateless(&feature.id, configuration)
                .unwrap_or(false);
            if !stateless {
                if let FeatureOperation::Stored {
                    bodies: Some(bodies),
                    ..
                } = operation
                {
                    awaited.extend(bodies.iter().map(|body| body.as_str()));
                }
                if gives_bodies(operation) {
                    timeline.last_giver = Some(rank);
                }
                if stores_several(operation) {
                    timeline.several.insert(id.to_owned());
                }
            }
            let changes =
                !stateless && !index.outputs.bodyless.contains(id) && !only_occurrences(operation);
            // One behind the timeline's marker has done nothing yet.
            let done = match place.scope.current.as_slice() {
                [current] => index.outputs.positions.get(&current.at),
                _ => None,
            };
            if changes && done.is_none_or(|done| rank <= *done) {
                timeline.unseen |= pending;
                pending = !present.contains_key(id);
            }
            if let Some(here) = present.get(id) {
                if awaited.iter().all(|body| here.contains(*body)) {
                    awaited.clear();
                } else {
                    timeline.late.insert(id.to_owned());
                }
                for body in here {
                    timeline
                        .born
                        .entry(body.clone())
                        .or_insert_with(|| (!gap).then(|| id.to_owned()));
                }
                gap = false;
            } else if changes {
                gap = true;
                timeline.first_gap.get_or_insert(rank);
            }
        }
        timeline
    }

    /// Takes from `step`, the state after `feature`, what isn't evidence. False when nothing in
    /// it is.
    fn settle(&self, ir: &CadIr, feature: &str, step: &mut Step, assumed: &Assumed) -> bool {
        if self.late.contains(feature) {
            return false;
        }
        // cadmpeg inferred which state of a history stands after the feature.
        let inferred: Vec<&AssumedAt> = assumed
            .inferred
            .iter()
            .filter(|(at, _)| at == feature)
            .collect();
        // Before such a feature, a state holds bodies of its history that may not exist yet.
        let unborn: Vec<&AssumedAt> = assumed
            .unborn
            .iter()
            .filter(|(later, _)| self.ranks.get(later).is_none_or(|later| step.rank < *later))
            .collect();
        // The state of such a feature may lack its history's last changes, and so may one that
        // only stands for the end.
        let short: Vec<&AssumedAt> = assumed
            .short
            .iter()
            .filter(|(short, _)| short == feature || step.as_current)
            .collect();
        // Every state after such a feature holds that history as the short state left it. A body
        // it shares with the finished design was not touched by the changes it lacks.
        let after_short: Vec<&AssumedAt> = assumed
            .short
            .iter()
            .filter(|(short, _)| self.ranks.get(short).is_none_or(|short| step.rank > *short))
            .collect();
        // A feature without a state may have deleted a body that the later states still hold.
        // One the design ends with was not.
        let after_gap = assumed.missing && self.first_gap.is_none_or(|gap| step.rank > gap);
        let counted = !assumed.too_few
            && assumed.bodies.is_empty()
            && !after_gap
            && inferred.is_empty()
            && unborn.is_empty();
        step.counted = counted && short.is_empty() && after_short.is_empty();
        if counted && !self.unseen {
            // One that no body names was not understood: it can be any.
            let lacking = short.iter().chain(&after_short);
            let histories: Option<BTreeSet<String>> = lacking
                .map(|(_, history)| {
                    let known = |history: &&String| self.histories.contains(*history);
                    history.as_ref().filter(known).cloned()
                })
                .collect();
            step.short_of = histories.unwrap_or_default();
        }
        step.may_be_short = self.several.contains(feature);
        step.owners_unsure |= self.last_giver.is_some_and(|giver| step.rank < giver);
        step.bodies.retain_mut(|held| {
            let id = held.body.id.as_str();
            held.born = self.born.get(id).cloned().flatten();
            let ends = || ir.geometry.bodies.iter().any(|body| body.id.as_str() == id);
            !assumed.bodies.contains(id)
                && !inferred
                    .iter()
                    .chain(&unborn)
                    .chain(&short)
                    .any(|at| self.concerns(at, id))
                && (!after_gap || ends())
                && (held.body.as_it_ends || !after_short.iter().any(|at| self.concerns(at, id)))
        });
        !step.bodies.is_empty() || inferred.is_empty() && unborn.is_empty() && short.is_empty()
    }

    /// Whether a loss about one history may be about `body`: it is of that history, or one of
    /// the two can't be told.
    fn concerns(&self, (_, history): &AssumedAt, body: &str) -> bool {
        match (history, history_of(body)) {
            (Some(history), Some(own)) => history == own || !self.histories.contains(history),
            _ => true,
        }
    }
}

/// The kinds of a native timeline item that create, place, join or display occurrences, as
/// cadmpeg names them. `CutPaste` and `CopyPaste` transfer occurrences; their relatives for
/// bodies have kinds of their own.
pub(crate) const OCCURRENCE_ITEMS: [&str; 8] = [
    "f3d:NewComponent",
    "f3d:Ground",
    "f3d:MotionLink",
    "f3d:Canvas",
    "f3d:Position",
    "f3d:GeometricRelationship",
    "f3d:CopyPaste",
    "f3d:CutPaste",
];

/// The type of the Remove of a component, which cadmpeg gives as the kind of the item.
const COMPONENT_REMOVE: &str = "D3DC9613-9714-4DBE-99C4-0A76DB3327F1";

/// Whether a native timeline item of this kind is the Remove of a component. It takes one
/// occurrence away and gives no body to another component. That is no proof that it left every
/// body as it was: cadmpeg can find a state for it that no other step accounts for. So it is none
/// of [`OCCURRENCE_ITEMS`].
fn removes_component(kind: &str) -> bool {
    kind.strip_prefix("f3d:")
        .is_some_and(|kind| kind.eq_ignore_ascii_case(COMPONENT_REMOVE))
}

/// The kinds of a native item that change or copy bodies where they are.
const BODY_ITEMS: [&str; 4] = [
    "f3d:Align",
    "f3d:OffsetFaces",
    "f3d:ReverseNormal",
    "f3d:CopyPasteBodies",
];

/// Whether an operation touches occurrences only: it leaves every body and its owner alone.
fn only_occurrences(operation: &FeatureOperation) -> bool {
    match operation {
        FeatureOperation::Joint(_)
        | FeatureOperation::Place(_)
        | FeatureOperation::PlaceSet(_)
        | FeatureOperation::ComponentPattern(_)
        | FeatureOperation::MirrorComponents(_)
        | FeatureOperation::RigidGroup(_)
        | FeatureOperation::Decal(_) => true,
        FeatureOperation::Unresolved { family, .. } => matches!(
            family,
            OperationFamily::Joint
                | OperationFamily::Place
                | OperationFamily::PlaceSet
                | OperationFamily::ComponentPattern
                | OperationFamily::MirrorComponents
                | OperationFamily::RigidGroup
        ),
        FeatureOperation::Native { kind, .. } => OCCURRENCE_ITEMS.contains(&kind.as_str()),
        _ => false,
    }
}

/// Whether an operation certainly leaves every body as it was: one that can't change a state,
/// one that touches occurrences only, or a native item whose known effect is on no body.
pub(crate) fn leaves_bodies(operation: &FeatureOperation) -> bool {
    operation.cannot_change_state()
        || only_occurrences(operation)
        || matches!(
            operation,
            FeatureOperation::Native {
                marker: Some(_),
                ..
            }
        )
}

/// The type of a Mirror Component, which cadmpeg gives as the kind of the item.
const COMPONENT_MIRROR: &str = "71BBEDD5-81F8-4585-816B-05908C207204";

/// Whether a native timeline item of this kind is a Mirror Component. It makes a mirrored component
/// with bodies of its own, and gives no existing body to another one.
fn mirrors_component(kind: &str) -> bool {
    kind.strip_prefix("f3d:")
        .is_some_and(|kind| kind.eq_ignore_ascii_case(COMPONENT_MIRROR))
}

/// Whether an operation may move an existing body to another component. Such an item stores no
/// state of its own, and cadmpeg then gives the body its final owner at every earlier step
/// without saying so. Only native items can: a body-to-component item, or one whose kind isn't
/// known to do something else.
pub(super) fn gives_bodies(operation: &FeatureOperation) -> bool {
    match operation {
        FeatureOperation::Native { kind, .. } => {
            !OCCURRENCE_ITEMS.contains(&kind.as_str())
                && !BODY_ITEMS.contains(&kind.as_str())
                && !removes_component(kind.as_str())
                && !mirrors_component(kind.as_str())
        }
        _ => false,
    }
}

/// Whether an operation can store a state for each thing it makes and name an earlier one as its
/// own: a pattern or mirror, which Fusion both states as patterns, and an import of several
/// bodies.
fn stores_several(operation: &FeatureOperation) -> bool {
    match operation {
        FeatureOperation::Pattern(_)
        | FeatureOperation::Unresolved {
            family: OperationFamily::Pattern,
            ..
        } => true,
        FeatureOperation::Stored {
            bodies: Some(bodies),
            ..
        } => bodies.len() > 1,
        _ => false,
    }
}

/// The measures and the final bodies of the state before that still hold in `state`: those of
/// every body its change doesn't touch.
fn carried(
    ir: &CadIr,
    before: Option<At<'_>>,
    evaluation: &Evaluation,
    state: &ResolvedState,
) -> (BTreeMap<String, MeasuredBody>, BTreeSet<String>) {
    let nothing = (BTreeMap::new(), BTreeSet::new());
    let Some(content) = &evaluation.content else {
        return nothing;
    };
    let holders = holders(state.records());
    match (&content.base, before) {
        (StateBase::Evaluation(base), Some(before)) if *base == before.evaluation.id => {
            let At {
                state: later,
                mut known,
                mut ends,
                ..
            } = before;
            let earlier = self::holders(later.records());
            let touched = touched(&content.delta, &[&holders, &earlier]);
            match touched {
                Some(touched) => {
                    known.retain(|body, _| !touched.contains(body.as_str()));
                    ends.retain(|body| !touched.contains(body.as_str()));
                    (known, ends)
                }
                None => nothing,
            }
        }
        // The design as it ends, with the change: what it doesn't touch is as it ends.
        (StateBase::Current(_), _) => {
            // A record only the finished design has is one the change takes away.
            let finished = self::holders(&ir.geometry);
            let Some(touched) = touched(&content.delta, &[&holders, &finished]) else {
                return nothing;
            };
            let ends = state
                .records()
                .bodies
                .iter()
                .map(|body| body.id.as_str())
                .filter(|body| !touched.contains(body))
                .map(str::to_owned)
                .collect();
            (BTreeMap::new(), ends)
        }
        _ => nothing,
    }
}

/// The measured bodies of `state` with their owners, measuring those not `known` yet. `None`
/// when that would pass the limit on faces.
fn step(
    ir: &CadIr,
    state: &ResolvedState,
    left_out: &BTreeSet<&str>,
    ends: &BTreeSet<String>,
    known: &mut BTreeMap<String, MeasuredBody>,
    faces_left: &mut usize,
) -> Option<Vec<Held>> {
    let records = state.records();
    let kept: Vec<&cadmpeg_ir::topology::Body> = records
        .bodies
        .iter()
        .filter(|body| body.kind != BodyKind::Wire && !left_out.contains(body.id.as_str()))
        .collect();
    if kept
        .iter()
        .any(|body| !known.contains_key(body.id.as_str()))
    {
        let mut fresh = records.clone();
        fresh.bodies.retain(|body| {
            body.kind != BodyKind::Wire
                && !left_out.contains(body.id.as_str())
                && !known.contains_key(body.id.as_str())
        });
        crate::ir_retain::drop_unowned_shells(&mut fresh);
        *faces_left = faces_left.checked_sub(fresh.faces.len())?;
        for body in measure(ir, fresh) {
            known.insert(body.id.clone(), body);
        }
    }
    let owners = state.owners();
    Some(
        kept.into_iter()
            .filter_map(|body| {
                let mut found = known.get(body.id.as_str())?.clone();
                found.as_it_ends = ends.contains(body.id.as_str());
                Some(Held {
                    owner: owners.get(&body.id)?.as_str().to_owned(),
                    born: None,
                    body: found,
                })
            })
            .collect(),
    )
}

/// The most records `evaluation` can hold: those of the state it is stated from, and its own.
fn stated_size<'a>(
    index: &StateIndex<'a>,
    evaluation: &'a Evaluation,
    sizes: &mut HashMap<&'a str, usize>,
) -> usize {
    let mut path = Vec::new();
    let mut at = Some(evaluation);
    let mut size = 0usize;
    while let Some(evaluation) = at.take() {
        if let Some(found) = sizes.get(evaluation.id.as_str()) {
            size = *found;
            break;
        }
        // A cycle of bases ends here too. It resolves to nothing.
        sizes.insert(evaluation.id.as_str(), 0);
        let Some(content) = &evaluation.content else {
            break;
        };
        path.push((
            evaluation.id.as_str(),
            crate::ir_retain::identities(&content.delta.records).len(),
        ));
        match &content.base {
            StateBase::Evaluation(base) => {
                at = index.evaluations.ids.get(base.as_str()).copied();
            }
            StateBase::Current(_) => {
                size = crate::ir_retain::identities(&index.ir.geometry).len();
            }
            StateBase::Empty => {}
        }
    }
    for (id, own) in path.into_iter().rev() {
        size = size.saturating_add(own);
        sizes.insert(id, size);
    }
    size
}

/// Whether the source holds the evaluation, and every state it is stated from, to be up to date.
fn is_current<'a>(
    index: &StateIndex<'a>,
    evaluation: &'a Evaluation,
    known: &mut HashMap<&'a str, bool>,
) -> bool {
    let mut path = Vec::new();
    let mut at = Some(evaluation);
    let mut answer = true;
    while let Some(evaluation) = at {
        if let Some(found) = known.get(evaluation.id.as_str()) {
            answer = *found;
            break;
        }
        // Until the walk ends, so that a cycle of bases stops here as not current.
        known.insert(evaluation.id.as_str(), false);
        path.push(evaluation.id.as_str());
        if evaluation.status != EvaluationStatus::Current {
            answer = false;
            break;
        }
        at = match evaluation.content.as_ref().map(|content| &content.base) {
            Some(StateBase::Evaluation(base)) => {
                let base = index.evaluations.ids.get(base.as_str()).copied();
                answer = base.is_some();
                base
            }
            _ => None,
        };
    }
    for id in path {
        known.insert(id, answer);
    }
    answer
}

/// The body that holds each record, by the record's id. `None` for a record several share.
type Holders<'t> = HashMap<&'t str, Option<&'t str>>;

fn holders(records: &Topology) -> Holders<'_> {
    let mut held: Holders<'_> = HashMap::new();
    /// `id` is held by whatever holds `by`.
    fn hold<'t>(held: &mut Holders<'t>, id: &'t str, by: &str) {
        let Some(body) = held.get(by).copied() else {
            return;
        };
        held.entry(id)
            .and_modify(|before| {
                if *before != body {
                    *before = None;
                }
            })
            .or_insert(body);
    }
    for body in &records.bodies {
        held.insert(body.id.as_str(), Some(body.id.as_str()));
    }
    for region in &records.regions {
        hold(&mut held, region.id.as_str(), region.body.as_str());
    }
    for shell in &records.shells {
        hold(&mut held, shell.id.as_str(), shell.region.as_str());
    }
    for face in &records.faces {
        hold(&mut held, face.id.as_str(), face.shell.as_str());
        hold(&mut held, face.surface.as_str(), face.shell.as_str());
    }
    for boundary in &records.loops {
        hold(&mut held, boundary.id.as_str(), boundary.face.as_str());
    }
    for coedge in &records.coedges {
        let by = coedge.owner_loop.as_str();
        hold(&mut held, coedge.id.as_str(), by);
        hold(&mut held, coedge.edge.as_str(), by);
        for used in &coedge.pcurves {
            hold(&mut held, used.pcurve.as_str(), by);
        }
        if let Some(own) = &coedge.use_curve {
            hold(&mut held, own.curve.as_str(), by);
        }
    }
    for edge in &records.edges {
        if let Some(curve) = edge.curve() {
            hold(&mut held, curve.as_str(), edge.id.as_str());
        }
        for vertex in edge.vertices() {
            hold(&mut held, vertex.as_str(), edge.id.as_str());
        }
    }
    for vertex in &records.vertices {
        hold(&mut held, vertex.point.as_str(), vertex.id.as_str());
    }
    for surface in &records.surfaces {
        if let Some(made) = surface.geometry.procedural_construction() {
            hold(&mut held, made.as_str(), surface.id.as_str());
        }
    }
    for curve in &records.curves {
        if let Some(made) = curve.geometry.procedural_construction() {
            hold(&mut held, made.as_str(), curve.id.as_str());
        }
    }
    hold_supports(records, &mut held);
    held
}

/// Gives the surfaces and curves a construction is made from, such as the two sides of a fillet,
/// to the body that holds the construction, and so on through the constructions of those. No face
/// or edge need lie on them. One that several bodies reach is shared.
fn hold_supports<'t>(records: &'t Topology, held: &mut Holders<'t>) {
    if records.procedural_surfaces.is_empty() && records.procedural_curves.is_empty() {
        return;
    }
    // Each surface and curve a construction can name, and the construction it has itself.
    let mut carriers: HashMap<&'t str, (&'t str, Option<&'t str>)> = HashMap::new();
    for surface in &records.surfaces {
        let made = surface.geometry.procedural_construction();
        let id = surface.id.as_str();
        carriers.insert(id, (id, made.map(|made| made.as_str())));
    }
    for curve in &records.curves {
        let made = curve.geometry.procedural_construction();
        let id = curve.id.as_str();
        carriers.insert(id, (id, made.map(|made| made.as_str())));
    }
    for pcurve in &records.pcurves {
        let id = pcurve.id.as_str();
        carriers.insert(id, (id, None));
    }
    let mut named: HashMap<&'t str, Vec<&'t str>> = HashMap::new();
    // What can't be read stays held by nothing, and then any body may have changed.
    if name_carriers(&records.procedural_surfaces, &carriers, &mut named).is_none()
        || name_carriers(&records.procedural_curves, &carriers, &mut named).is_none()
    {
        return;
    }
    // Each record goes from no holder to one, and from one to several, and never back. So the
    // walk ends, also where constructions name each other in a circle.
    let mut queue: Vec<&'t str> = named.keys().copied().collect();
    while let Some(construction) = queue.pop() {
        let Some(body) = held.get(construction).copied() else {
            continue;
        };
        for carrier in named.get(construction).into_iter().flatten().copied() {
            if !claim(held, carrier, body) {
                continue;
            }
            let made = carriers.get(carrier).and_then(|(_, made)| *made);
            if let Some(made) = made.filter(|made| claim(held, made, body)) {
                queue.push(made);
            }
        }
    }
}

/// Notes the surfaces and curves each construction of `rows` names. `None` when one can't be read.
fn name_carriers<'t, T: EntitySchema>(
    rows: &'t [T],
    carriers: &HashMap<&'t str, (&'t str, Option<&'t str>)>,
    named: &mut HashMap<&'t str, Vec<&'t str>>,
) -> Option<()> {
    let arena = DecodeArena::new();
    let policy = crate::decode::policy();
    let ctx = DecodeContext::for_loaded_input(&arena, &policy, 0).ok()?;
    for row in rows {
        let targets = named.entry(row.identity()).or_default();
        row.visit_references(&ctx, &mut |target| {
            targets.extend(carriers.get(target).map(|(id, _)| *id));
            Ok(())
        })
        .ok()?;
    }
    Some(())
}

/// Gives `id` to `body` too, or to several bodies when `body` is `None`. Whether that changed who
/// holds it.
fn claim<'t>(held: &mut Holders<'t>, id: &'t str, body: Option<&'t str>) -> bool {
    let now = match held.get(id) {
        None => body,
        Some(before) if *before == body || before.is_none() => return false,
        Some(_) => None,
    };
    held.insert(id, now);
    true
}

/// The bodies `delta` changes, going by who holds its records before and after. `None` when a
/// record is shared or held by no body directly: then any body may have changed.
fn touched<'t>(delta: &StateDelta, holders: &[&Holders<'t>]) -> Option<BTreeSet<&'t str>> {
    let mut bodies = BTreeSet::new();
    let removed = delta.removed.iter().map(record_id);
    for id in crate::ir_retain::identities(&delta.records)
        .into_iter()
        .chain(removed)
    {
        let mut found = false;
        for held in holders {
            if let Some(body) = held.get(id) {
                bodies.insert((*body)?);
                found = true;
            }
        }
        if !found {
            return None;
        }
    }
    Some(bodies)
}

fn record_id(record: &RecordRef) -> &str {
    match record {
        RecordRef::Body(id) => id.as_str(),
        RecordRef::Region(id) => id.as_str(),
        RecordRef::Shell(id) => id.as_str(),
        RecordRef::Face(id) => id.as_str(),
        RecordRef::Loop(id) => id.as_str(),
        RecordRef::Coedge(id) => id.as_str(),
        RecordRef::Edge(id) => id.as_str(),
        RecordRef::Vertex(id) => id.as_str(),
        RecordRef::Point(id) => id.as_str(),
        RecordRef::Surface(id) => id.as_str(),
        RecordRef::Curve(id) => id.as_str(),
        RecordRef::Subd(id) => id.as_str(),
        RecordRef::Pcurve(id) => id.as_str(),
        RecordRef::ProceduralSurface(id) => id.as_str(),
        RecordRef::ProceduralCurve(id) => id.as_str(),
    }
}

/// The state's records as a document of their own, under the design's tolerances.
/// cadmpeg-measure has the same as `state_document` from cadmpeg #4146 on: use that once the
/// pin includes it.
fn state_document(ir: &CadIr, records: Topology) -> CadIr {
    let mut document = CadIr::empty();
    document.tolerances = ir.tolerances;
    document.geometry = records;
    document
}

/// The measures of every body of `records`; each is unknown when cadmpeg can't make the pass.
fn measure(ir: &CadIr, records: Topology) -> Vec<MeasuredBody> {
    let faces = face_counts(&records);
    let whole = fully_stated(&records);
    let mut pieces: BTreeMap<String, usize> = BTreeMap::new();
    for region in &records.regions {
        let count = pieces.entry(region.body.as_str().to_owned()).or_default();
        *count = count.saturating_add(1);
    }
    let document = state_document(ir, records);
    let mut found = passed(&document).unwrap_or_default();
    document
        .geometry
        .bodies
        .iter()
        .map(|body| {
            let id = body.id.as_str();
            let known = body.kind != BodyKind::General && whole.contains(id);
            let row = found.remove(id).filter(|_| known).unwrap_or_default();
            let solid = body.kind == BodyKind::Solid;
            MeasuredBody {
                id: id.to_owned(),
                bounds: row.bounds,
                faces: faces.get(id).copied().filter(|_| known),
                volume: row.volume.filter(|_| solid),
                centroid: row.centroid.filter(|_| solid),
                volume_computing: row.volume_computing,
                pieces: pieces.get(id).copied().unwrap_or(0),
                as_it_ends: false,
            }
        })
        .collect()
}

/// A body's box, and its volume and center of mass with the errors stated for them.
#[derive(Default)]
struct Row {
    bounds: Option<StoredBox>,
    volume: Option<(f64, f64)>,
    centroid: Option<([f64; 3], f64)>,
    volume_computing: f64,
}

fn passed(document: &CadIr) -> Option<BTreeMap<String, Row>> {
    let arena = DecodeArena::new();
    let context = DecodeContext::for_loaded_input(&arena, &DecodePolicy::service(), 0).ok()?;
    let input = MeasureInput {
        ir: document,
        fidelity: None,
        geometry_transferred: true,
    };
    let options = MeasureOptions {
        work: WorkProfile::Service,
        ..MeasureOptions::default()
    };
    let report = Measurer::new(input, options)
        .measure(&context, &Selection::default())
        .ok()?;
    Some(
        report
            .bodies()
            .iter()
            .map(|row| {
                let volume = row
                    .volume()
                    .as_ref()
                    .and_then(Quantity::measured)
                    .filter(|volume| volume.reading() != Some(Reading::Declared))
                    .map(|volume| {
                        (
                            volume.value().value.get(),
                            volume.numeric_error().get() + volume.model_uncertainty().get(),
                        )
                    });
                let centroid = row
                    .centroid()
                    .as_ref()
                    .and_then(Quantity::measured)
                    .filter(|at| at.reading() != Some(Reading::Declared))
                    .map(|at| {
                        let point = at.value().value.get();
                        (
                            [point.x, point.y, point.z],
                            at.numeric_error().get() + at.model_uncertainty().get(),
                        )
                    });
                let bounds = stored_box(row.bbox());
                let volume_computing = row
                    .volume()
                    .as_ref()
                    .and_then(Quantity::measured)
                    .map_or(f64::INFINITY, |volume| volume.numeric_error().get());
                (
                    row.body().clone(),
                    Row {
                        bounds,
                        volume,
                        centroid,
                        volume_computing,
                    },
                )
            })
            .collect(),
    )
}

/// The box as far as it is known; `None` when it rests on a face orientation nothing confirms,
/// because the body can then reach outside it.
fn stored_box(quantity: &Quantity<BoxValue>) -> Option<StoredBox> {
    let measured = quantity.measured()?;
    if measured.reading() == Some(Reading::Declared) {
        return None;
    }
    let value = measured.value();
    let corner = |point: FinitePoint3| {
        let point = point.get();
        [point.x, point.y, point.z]
    };
    let outer = (corner(value.min), corner(value.max));
    let inner = match value.kind {
        BoxKind::Tight => Some(outer),
        BoxKind::Conservative => value
            .boundary
            .map(|boundary| (corner(boundary.min), corner(boundary.max))),
    };
    Some(StoredBox { outer, inner })
}

/// The bodies the source states with all their regions and shells.
fn fully_stated(records: &Topology) -> BTreeSet<String> {
    let shells: BTreeSet<&str> = records
        .shells
        .iter()
        .filter(|shell| shell.unstated.is_some())
        .map(|shell| shell.region.as_str())
        .collect();
    let partial: BTreeSet<&str> = records
        .regions
        .iter()
        .filter(|region| region.unstated.is_some() || shells.contains(region.id.as_str()))
        .map(|region| region.body.as_str())
        .collect();
    records
        .bodies
        .iter()
        .filter(|body| body.unstated.is_none() && !partial.contains(body.id.as_str()))
        .map(|body| body.id.as_str().to_owned())
        .collect()
}

/// A surface as numbers that are the same for every way of storing the same carrier.
#[derive(Clone, Debug)]
enum Carrier {
    /// A unit normal and the plane's distance from the origin along it.
    Plane([f64; 3], f64),
    /// An axis direction, the axis point nearest the origin, and the radius.
    Cylinder([f64; 3], [f64; 3], f64),
    /// The axis direction toward the opening, the apex and the half-angle.
    Cone([f64; 3], [f64; 3], f64),
    /// A center and a radius.
    Sphere([f64; 3], f64),
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a.iter().zip(b).map(|(a, b)| a * b).sum()
}

/// `point` moved by `by` along `direction`.
fn along(point: [f64; 3], direction: [f64; 3], by: f64) -> [f64; 3] {
    let ([x, y, z], [dx, dy, dz]) = (point, direction);
    [x + dx * by, y + dy * by, z + dz * by]
}

fn near(a: [f64; 3], b: [f64; 3]) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() <= SAME_SURFACE)
}

impl Carrier {
    /// `None` for a free-form or other surface, whose pieces SolidCraft counts in its own way.
    fn of(geometry: &SolvedSurfaceGeometry) -> Option<Self> {
        if !matches!(
            geometry,
            SolvedSurfaceGeometry::Plane(_)
                | SolvedSurfaceGeometry::Cylinder(_)
                | SolvedSurfaceGeometry::Cone(_)
                | SolvedSurfaceGeometry::Sphere(_)
        ) {
            return None;
        }
        let row = serde_json::to_value(geometry).ok()?;
        let triple = |key: &str| -> Option<[f64; 3]> {
            let value = row.get(key)?;
            Some([
                value.get("x")?.as_f64()?,
                value.get("y")?.as_f64()?,
                value.get("z")?.as_f64()?,
            ])
        };
        let number = |key: &str| row.get(key).and_then(Value::as_f64);
        Some(match geometry {
            SolvedSurfaceGeometry::Plane(_) => {
                let normal = triple("normal")?;
                Self::Plane(normal, dot(triple("origin")?, normal))
            }
            SolvedSurfaceGeometry::Cylinder(_) => {
                let (origin, axis) = (triple("origin")?, triple("axis")?);
                Self::Cylinder(
                    axis,
                    along(origin, axis, -dot(origin, axis)),
                    number("radius")?,
                )
            }
            SolvedSurfaceGeometry::Cone(_) => {
                let (origin, axis) = (triple("origin")?, triple("axis")?);
                let (radius, angle) = (number("radius")?, number("half_angle")?);
                if (number("ratio")? - 1.0).abs() > SAME_SURFACE || angle.tan().abs() < 1e-9 {
                    return None;
                }
                let apex = along(origin, axis, -radius / angle.tan());
                let opening = if angle < 0.0 { axis.map(|v| -v) } else { axis };
                Self::Cone(opening, apex, angle.abs())
            }
            SolvedSurfaceGeometry::Sphere(_) => {
                Self::Sphere(triple("center")?, number("radius")?.abs())
            }
            _ => return None,
        })
    }

    fn same(&self, other: &Self) -> bool {
        let close = |a: f64, b: f64| (a - b).abs() <= SAME_SURFACE;
        match (self, other) {
            (Self::Plane(a, at), Self::Plane(b, to)) => {
                near(*a, *b) && close(*at, *to) || near(*a, b.map(|v| -v)) && close(*at, -to)
            }
            (Self::Cylinder(a, at, r), Self::Cylinder(b, to, s)) => {
                (near(*a, *b) || near(*a, b.map(|v| -v))) && near(*at, *to) && close(*r, *s)
            }
            (Self::Cone(a, at, angle), Self::Cone(b, to, other)) => {
                near(*a, *b) && near(*at, *to) && close(*angle, *other)
            }
            (Self::Sphere(at, r), Self::Sphere(to, s)) => near(*at, *to) && close(*r, *s),
            _ => false,
        }
    }
}

/// Each body's face count, with adjacent faces of one surface counted once, and as stored. A
/// body with any surface [`Carrier::of`] doesn't read has none.
fn face_counts(records: &Topology) -> BTreeMap<String, (u64, u64)> {
    let regions: BTreeMap<&str, &str> = records
        .regions
        .iter()
        .map(|region| (region.id.as_str(), region.body.as_str()))
        .collect();
    let shells: BTreeMap<&str, &str> = records
        .shells
        .iter()
        .filter_map(|shell| Some((shell.id.as_str(), *regions.get(shell.region.as_str())?)))
        .collect();
    let surfaces: BTreeMap<&str, &SolvedSurfaceGeometry> = records
        .surfaces
        .iter()
        .filter_map(|surface| Some((surface.id.as_str(), surface.geometry.solved()?)))
        .collect();
    let rows: Vec<(&str, Option<Carrier>)> = records
        .faces
        .iter()
        .map(|face| {
            (
                shells.get(face.shell.as_str()).copied().unwrap_or(""),
                surfaces
                    .get(face.surface.as_str())
                    .and_then(|geometry| Carrier::of(geometry)),
            )
        })
        .collect();
    let slots: BTreeMap<&str, usize> = records
        .faces
        .iter()
        .enumerate()
        .map(|(slot, face)| (face.id.as_str(), slot))
        .collect();
    let loops: BTreeMap<&str, usize> = records
        .loops
        .iter()
        .filter_map(|row| Some((row.id.as_str(), *slots.get(row.face.as_str())?)))
        .collect();
    let mut edges: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for coedge in &records.coedges {
        if let Some(slot) = loops.get(coedge.owner_loop.as_str()) {
            edges.entry(coedge.edge.as_str()).or_default().push(*slot);
        }
    }
    // Union of the faces that meet at an edge on one surface.
    let mut parent: Vec<usize> = (0..rows.len()).collect();
    // Each look shortens its path by half, so a long chain of faces stays cheap.
    fn root(parent: &mut [usize], mut at: usize) -> usize {
        while let Some(up) = parent.get(at).copied().filter(|up| *up != at) {
            let above = parent.get(up).copied().unwrap_or(up);
            if let Some(entry) = parent.get_mut(at) {
                *entry = above;
            }
            at = above;
        }
        at
    }
    for slots in edges.values() {
        for pair in slots.windows(2) {
            let [a, b] = pair else { continue };
            let one = match (rows.get(*a), rows.get(*b)) {
                (Some((body, Some(first))), Some((other, Some(second)))) => {
                    body == other && first.same(second)
                }
                _ => false,
            };
            if one {
                let (a, b) = (root(&mut parent, *a), root(&mut parent, *b));
                // The lower slot leads, so a chain never loops.
                if let Some(up) = parent.get_mut(a.max(b)) {
                    *up = a.min(b);
                }
            }
        }
    }
    let mut counts: BTreeMap<String, (u64, u64)> = BTreeMap::new();
    let mut unread: BTreeSet<&str> = BTreeSet::new();
    for (slot, (body, carrier)) in rows.iter().enumerate() {
        if carrier.is_none() {
            unread.insert(*body);
        }
        let count = counts.entry((*body).to_owned()).or_default();
        count.1 = count.1.saturating_add(1);
        if parent.get(slot) == Some(&slot) {
            count.0 = count.0.saturating_add(1);
        }
    }
    counts.retain(|body, _| !unread.contains(body.as_str()));
    counts
}

#[cfg(test)]
mod tests;
