//! The stored history states a component's slice keeps.
//!
//! A design stores each state of its history as the difference from another state, and the first
//! of them from the bodies the whole design ends with. No row a slice keeps names a state, and a
//! state copied whole would name bodies the slice does not hold, which the reader refuses. So a
//! slice restates the states of its own timeline over the bodies its steps change, read or end
//! with. Selecting the same records from every state keeps each difference exact: a record is
//! stated, removed or inherited in the slice where it is in the source.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use cadmpeg_ir::design::evaluation::{
    Evaluation, EvaluationStatus, StateBase, StateContent, StateDelta,
};
use cadmpeg_ir::design::ids::ContainerId;
use cadmpeg_ir::design::refs::{EntityRef, Evaluated, Member, Position, RecordRef};
use cadmpeg_ir::design::scope::DesignScope;
use cadmpeg_ir::document::{Design, Topology};
use cadmpeg_ir::CadIr;
use serde_json::Value;

use super::strings;
use crate::design_history::states::Doubts;
use crate::ir_retain;

/// The most faces and corners kept for all the steps that share a sketch of another component.
const MAX_SHARED: usize = 500_000;

/// The records of a whole document by the bodies they belong to, in every state that holds them.
/// Built once and shared by all component slices.
pub(super) struct Index {
    ids: HashMap<String, usize>,
    /// Changed bodies followed to final identities. Unresolved historical identities remain
    /// in the set, so that a known output cannot hide an unproven one during adoption.
    pub feature_bodies: BTreeMap<String, BTreeSet<String>>,
    /// The primitives whose stated frame is proven to be in the coordinates of the one body
    /// they made.
    pub framed: BTreeSet<String>,
    /// What the body an extrude or revolve changed says of where its sketch lies, for a step of
    /// another component than the one that holds the body, or than the one that owns the sketch.
    pub evidence: BTreeMap<String, super::profile_frame::Evidence>,
    /// The faces of the part right after a step that takes a solved plane of another component.
    pub faces: BTreeMap<String, super::solved_plane::Faces>,
    /// The steps whose whole change is known: the states on both sides of them are complete, or
    /// they state every body they add.
    pub settled: BTreeSet<String>,
    /// The bodies the history made that are gone at its end, and the steps that use them.
    pub consumed: super::consumed::Consumed,
    /// The features with two stored states that only they stand between, so that the difference
    /// shows everything they change.
    pub isolated: BTreeSet<String>,
    /// The final bodies, or the unresolved identity, each body followed to.
    descendants: BTreeMap<usize, BTreeSet<String>>,
    /// The bodies whose geometry reaches a record, in any state.
    bodies_of: Vec<Vec<usize>>,
    /// The records each body reaches in any state, itself included.
    reach: BTreeMap<usize, Vec<usize>>,
    /// The evaluations that state or remove a record.
    touched: Vec<Vec<usize>>,
    /// The records of each current state an evaluation starts from, by that evaluation.
    extents: BTreeMap<usize, Extent>,
}

/// One question to the stored states.
enum Read<'a> {
    /// The records of a state.
    State(&'a Evaluation),
    /// The bodies a step made.
    Step(&'a str),
}

/// What is noted of a stored state while it is at hand.
struct Stated {
    /// Whether it states every body of the model at its position.
    complete: bool,
    /// Its bodies that the finished design does not have.
    gone: Vec<String>,
}

/// The current state a chain of evaluations starts from.
struct Extent {
    records: Vec<usize>,
    names: BTreeMap<EntityRef, cadmpeg_ir::design::names::NameEntry>,
}

/// The bodies of the current geometry that are the state right after `feature`, when a scope
/// states that its current state stands there. A source stores no other state after the last
/// step of a timeline.
fn current_bodies<'a>(design: &'a Design, feature: &str) -> Option<BTreeSet<&'a str>> {
    design
        .scopes
        .iter()
        .flat_map(|scope| &scope.current)
        .find(|current| {
            current.status == EvaluationStatus::Current
                && matches!(&current.at, Position::After(Member::Feature(id)) if id.as_str() == feature)
        })
        .map(|current| current.bodies.iter().map(|id| id.as_str()).collect())
}

/// The bodies a cut or an intersection works on, when it names every one of them and each is in
/// `finals`. Such a step changes no other body. `None` when the source leaves any of them open.
fn named_targets(
    feature: &cadmpeg_ir::design::feature::Feature,
    finals: &BTreeSet<&str>,
) -> Option<BTreeSet<String>> {
    let row = serde_json::to_value(feature).ok()?;
    let boolean = row.pointer("/definition/operation/value/output/boolean")?;
    let text = |at: &str| boolean.pointer(at).and_then(serde_json::Value::as_str);
    if text("/kind") != Some("apply")
        || !matches!(text("/op/kind"), Some("cut" | "intersect"))
        || text("/targets/kind") != Some("selected")
        || text("/targets/picks/kind") != Some("named")
    {
        return None;
    }
    let picks = boolean.pointer("/targets/picks/value")?.as_array()?;
    let named = picks
        .iter()
        .map(|pick| {
            let [body] = pick.get("resolved")?.as_array()?.as_slice() else {
                return None;
            };
            let id = body.get("value")?.as_str()?;
            (body.get("kind")?.as_str() == Some("body") && finals.contains(id))
                .then(|| id.to_owned())
        })
        .collect::<Option<BTreeSet<String>>>()?;
    (!named.is_empty()).then_some(named)
}

/// The record that owns `row`, for the arenas whose records have one owner.
fn owners(topology: &Topology) -> Vec<(&str, &str)> {
    let mut out = Vec::new();
    out.extend(
        topology
            .regions
            .iter()
            .map(|r| (r.id.as_str(), r.body.as_str())),
    );
    out.extend(
        topology
            .shells
            .iter()
            .map(|r| (r.id.as_str(), r.region.as_str())),
    );
    out.extend(
        topology
            .faces
            .iter()
            .map(|r| (r.id.as_str(), r.shell.as_str())),
    );
    out.extend(
        topology
            .loops
            .iter()
            .map(|r| (r.id.as_str(), r.face.as_str())),
    );
    out.extend(
        topology
            .coedges
            .iter()
            .map(|r| (r.id.as_str(), r.owner_loop.as_str())),
    );
    out
}

fn removed_id(record: &RecordRef) -> &str {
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

impl Index {
    /// What is kept beside the document for the readers after the slices.
    pub fn step_bodies(&self) -> super::consumed::StepBodies {
        super::consumed::StepBodies {
            feature_bodies: self.feature_bodies.clone(),
            settled: self.settled.clone(),
            consumed: self.consumed.clone(),
        }
    }

    /// The index of a document whose states the reader reported nothing about.
    #[cfg(test)]
    pub fn new(ir: &CadIr) -> Result<Self, String> {
        Self::doubting(ir, &Doubts::default())
    }

    /// The index of a document, with what the reader reported as assumed in its states.
    pub fn doubting(ir: &CadIr, doubts: &Doubts) -> Result<Self, String> {
        let mut index = Self {
            ids: HashMap::new(),
            feature_bodies: BTreeMap::new(),
            framed: BTreeSet::new(),
            evidence: BTreeMap::new(),
            faces: BTreeMap::new(),
            settled: BTreeSet::new(),
            consumed: super::consumed::Consumed::default(),
            isolated: BTreeSet::new(),
            descendants: BTreeMap::new(),
            bodies_of: Vec::new(),
            reach: BTreeMap::new(),
            touched: Vec::new(),
            extents: BTreeMap::new(),
        };
        if ir
            .design
            .evaluations
            .iter()
            .all(|evaluation| evaluation.content.is_none())
        {
            return Ok(index);
        }
        let held: Vec<&Topology> = std::iter::once(&ir.geometry)
            .chain(
                ir.design
                    .evaluations
                    .iter()
                    .filter_map(|evaluation| Some(&evaluation.content.as_ref()?.delta.records)),
            )
            .collect();
        for topology in &held {
            ir_retain::each_identity(topology, &mut |id| {
                let next = index.ids.len();
                index.ids.entry(id.to_owned()).or_insert(next);
            });
        }
        let count = index.ids.len();
        index.touched = vec![Vec::new(); count];
        for (at, evaluation) in ir.design.evaluations.iter().enumerate() {
            let Some(content) = &evaluation.content else {
                continue;
            };
            let (ids, touched) = (&index.ids, &mut index.touched);
            let mut touch = |id: &str| {
                if let Some(list) = ids.get(id).and_then(|id| touched.get_mut(*id)) {
                    if list.last() != Some(&at) {
                        list.push(at);
                    }
                }
            };
            ir_retain::each_identity(&content.delta.records, &mut touch);
            for removed in &content.delta.removed {
                touch(removed_id(removed));
            }
            for entity in content.delta.names.keys() {
                touch(entity.id());
            }
        }
        index.reaches(&held)?;
        index.current_extents(ir);
        index.attribute_features(ir, doubts);
        Ok(index)
    }

    /// A stored difference proves ownership only when exactly one shape step lies between
    /// its endpoints. Shared record identities follow historical bodies to final bodies;
    /// carrier geometry shared by adjacent bodies never establishes that relationship.
    fn attribute_features(&mut self, ir: &CadIr, doubts: &Doubts) {
        let Some(histories) = crate::design_history::histories(&ir.design) else {
            return;
        };
        let shape: BTreeSet<&str> = ir
            .design
            .features
            .iter()
            .filter(|f| {
                serde_json::to_value(f).ok().is_some_and(|row| {
                    !matches!(
                        row.pointer("/definition/operation/kind")
                            .and_then(Value::as_str),
                        Some(
                            "sketch"
                                | "spatial_sketch"
                                | "datum"
                                | "assembly_joint"
                                | "insert_component"
                                | "component_transfer"
                        )
                    ) && !row
                        .pointer("/definition/operation/value/kind")
                        .and_then(Value::as_str)
                        .is_some_and(crate::is_native_occurrence_item)
                        && !row
                            .pointer("/definition/operation")
                            .is_some_and(crate::only_meshes)
                })
            })
            .map(|f| f.id.as_str())
            .collect();
        let mut stored = crate::design_history::states::StateIndex::new(ir);
        stored.doubt(doubts.clone());
        let mut record_bodies: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        let mut observe = |topology: &Topology| {
            let parents: BTreeMap<&str, &str> = owners(topology).into_iter().collect();
            let bodies: BTreeSet<&str> = topology.bodies.iter().map(|b| b.id.as_str()).collect();
            for &record in parents.keys().chain(bodies.iter()) {
                let mut at = record;
                for _ in 0..super::MAX_DEPTH {
                    if bodies.contains(at) {
                        record_bodies
                            .entry(record.to_owned())
                            .or_default()
                            .insert(at.to_owned());
                        break;
                    }
                    let Some(parent) = parents.get(at) else { break };
                    at = parent;
                }
            }
        };
        observe(&ir.geometry);
        // A state is a copy of the whole model, composed from the one it is stored as a change
        // of. All questions about one are asked while it is at hand.
        let states = ir
            .design
            .evaluations
            .iter()
            .filter(|evaluation| {
                ir.design.scopes.iter().any(|scope| {
                    scope.definition == evaluation.scope
                        && scope.active_configuration == evaluation.configuration
                })
            })
            .map(|evaluation| (stored.result_visit(evaluation), Read::State(evaluation)));
        let steps = shape
            .iter()
            .map(|&feature| (stored.step_visit(feature), Read::Step(feature)));
        let mut reads: Vec<(usize, Read<'_>)> = states.chain(steps).collect();
        reads.sort_by_key(|(visit, _)| *visit);
        let finals: BTreeSet<&str> = ir.geometry.bodies.iter().map(|b| b.id.as_str()).collect();
        let mut stated: BTreeMap<&str, Stated> = BTreeMap::new();
        let mut made = Vec::new();
        for (_, read) in reads {
            match read {
                Read::State(evaluation) => {
                    if let Some(state) = stored.resolved_state(evaluation) {
                        observe(state.records());
                        let gone = state.records().bodies.iter().map(|body| body.id.as_str());
                        let gone = gone.filter(|id| !finals.contains(id)).map(str::to_owned);
                        stated.insert(
                            evaluation.id.as_str(),
                            Stated {
                                complete: stored.complete(evaluation),
                                gone: gone.collect(),
                            },
                        );
                    }
                }
                Read::Step(feature) => made.push((feature, stored.proven_made_by(feature))),
            }
        }
        let mut links: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
        for bodies in record_bodies.values() {
            let Some(first) = bodies.first() else {
                continue;
            };
            for body in bodies {
                links
                    .entry(first.as_str())
                    .or_default()
                    .insert(body.as_str());
                links
                    .entry(body.as_str())
                    .or_default()
                    .insert(first.as_str());
            }
        }
        let mut descendants: BTreeMap<usize, BTreeSet<String>> = BTreeMap::new();
        for (body, &number) in &self.ids {
            if !self.reach.contains_key(&number) {
                continue;
            }
            let mut pending = vec![body.as_str()];
            let mut seen = BTreeSet::new();
            while let Some(body) = pending.pop() {
                if seen.insert(body) {
                    pending.extend(links.get(body).into_iter().flatten().copied());
                }
            }
            let targets: BTreeSet<String> = seen
                .intersection(&finals)
                .map(|id| (*id).to_owned())
                .collect();
            // An unresolved historical body must prevent adoption, rather than disappear
            // from a feature that also changes a known body.
            descendants.insert(
                number,
                if targets.is_empty() {
                    BTreeSet::from([body.clone()])
                } else {
                    targets
                },
            );
        }
        let evaluations: BTreeMap<&str, &Evaluation> = ir
            .design
            .evaluations
            .iter()
            .map(|e| (e.id.as_str(), e))
            .collect();
        for (feature, bodies) in made {
            for body in bodies {
                let targets = self.ids.get(&body.id).and_then(|id| descendants.get(id));
                self.feature_bodies
                    .entry(feature.to_owned())
                    .or_default()
                    .extend(
                        targets
                            .cloned()
                            .unwrap_or_else(|| BTreeSet::from([body.id])),
                    );
            }
        }
        let mut lives = super::consumed::Lives::default();
        for history in &histories {
            let ranks: BTreeMap<&str, usize> = history
                .members
                .iter()
                .enumerate()
                .map(|(i, id)| (id.as_str(), i.saturating_add(1)))
                .collect();
            let rank = |p: &Position| match p {
                Position::Start(id) => ir
                    .design
                    .scopes
                    .iter()
                    .find(|scope| scope.definition.as_str() == history.definition)
                    .filter(|scope| scope.roots.contains(id))
                    .map(|_| 0),
                Position::After(Member::Feature(id)) => ranks.get(id.as_str()).copied(),
                Position::After(Member::Container(_)) => None,
            };
            for evaluation in &ir.design.evaluations {
                if evaluation.scope.as_str() != history.definition
                    || !ir.design.scopes.iter().any(|scope| {
                        scope.definition == evaluation.scope
                            && scope.active_configuration == evaluation.configuration
                    })
                {
                    continue;
                }
                let Some(content) = &evaluation.content else {
                    continue;
                };
                let Some(state) = stated.get(evaluation.id.as_str()) else {
                    continue;
                };
                let Evaluated::State(position) = &evaluation.of else {
                    continue;
                };
                if let Some(at) = rank(position) {
                    lives.read(&history.definition, at, state.complete, &state.gone);
                }
                let base = match &content.base {
                    StateBase::Empty => Some(0),
                    StateBase::Current(p) => rank(p),
                    StateBase::Evaluation(id) => evaluations
                        .get(id.as_str())
                        .filter(|e| {
                            e.scope == evaluation.scope
                                && e.configuration == evaluation.configuration
                        })
                        .and_then(|e| match &e.of {
                            Evaluated::State(p) => rank(p),
                            _ => None,
                        }),
                };
                let (Some(a), Some(b)) = (rank(position), base) else {
                    continue;
                };
                let mut steps = ranks
                    .iter()
                    .filter(|(id, r)| **r > a.min(b) && **r <= a.max(b) && shape.contains(**id));
                let Some((&feature, _)) = steps.next() else {
                    continue;
                };
                if steps.next().is_some() {
                    continue;
                }
                let from_complete = match &content.base {
                    StateBase::Empty => true,
                    StateBase::Current(_) => !stored.omits_in(&history.definition),
                    StateBase::Evaluation(id) => evaluations.get(id.as_str()).is_some_and(|base| {
                        stated
                            .get(id.as_str())
                            .map_or_else(|| stored.complete(base), |state| state.complete)
                    }),
                };
                if state.complete && from_complete && !stored.rests_on_assumed(feature) {
                    self.settled.insert(feature.to_owned());
                }
                // A body the reader only assumed on one side shows nothing about the step.
                if !stored.rests_on_assumed(feature) {
                    self.isolated.insert(feature.to_owned());
                }
                let mut changed = BTreeSet::new();
                ir_retain::each_identity(&content.delta.records, &mut |id| {
                    changed.extend(self.bodies(id));
                });
                for record in &content.delta.removed {
                    changed.extend(self.bodies(removed_id(record)));
                }
                let targets = self.feature_bodies.entry(feature.to_owned()).or_default();
                for body in changed {
                    targets.extend(descendants.get(&body).into_iter().flatten().cloned());
                }
            }
        }
        for feature in &ir.design.features {
            let Some(changed) = self.feature_bodies.get_mut(feature.id.as_str()) else {
                continue;
            };
            // A state difference also holds bodies that only stood between two steps.
            if changed.iter().all(|body| finals.contains(body.as_str())) {
                continue;
            }
            if named_targets(feature, &finals)
                .is_some_and(|targets| targets.iter().all(|body| changed.contains(body)))
            {
                changed.retain(|body| finals.contains(body.as_str()));
            }
        }
        let mut features: Vec<_> = ir.design.features.iter().collect();
        features.sort_by_cached_key(|feature| stored.step_visit(feature.id.as_str()));
        for feature in &ir.design.features {
            // An import adds the bodies it states and changes no other.
            if let cadmpeg_ir::design::feature::FeatureOperation::Stored {
                bodies: Some(added),
                ..
            } = &feature.definition.operation
            {
                let id = feature.id.as_str();
                if !added.is_empty()
                    && self.feature_bodies.get(id).is_some_and(|changed| {
                        added.iter().all(|body| changed.contains(body.as_str()))
                    })
                {
                    self.settled.insert(id.to_owned());
                }
            }
        }
        let names: HashMap<usize, &str> = self
            .ids
            .iter()
            .filter(|(_, number)| self.reach.contains_key(number))
            .map(|(id, number)| (*number, id.as_str()))
            .collect();
        let consumed = super::consumed::find(
            ir,
            &histories,
            &lives,
            &self.feature_bodies,
            &|id| {
                self.bodies(id)
                    .filter_map(|number| names.get(&number))
                    .map(|id| (*id).to_owned())
                    .collect()
            },
            &|scope| stored.omits_in(scope),
        );
        self.consumed = consumed;
        for feature in &features {
            let id = feature.id.as_str();
            if !matches!(
                feature.definition.operation,
                cadmpeg_ir::design::feature::FeatureOperation::Primitive(_)
            ) {
                continue;
            }
            let Some(changed) = self
                .feature_bodies
                .get(id)
                .filter(|changed| changed.len() == 1)
            else {
                continue;
            };
            let Some((body, records)) = stored.sole_new_body(id) else {
                continue;
            };
            let same = self
                .ids
                .get(&body)
                .and_then(|body| descendants.get(body))
                .is_some_and(|targets| targets == changed);
            if same && super::primitive_frame::matches_body(feature, &body, &records) {
                self.framed.insert(id.to_owned());
            }
        }
        let mut homes: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
        for part in &ir.model.product_definitions {
            for body in &part.bodies {
                homes
                    .entry(body.as_str())
                    .or_default()
                    .insert(part.id.as_str());
            }
        }
        let timelines: BTreeMap<&str, &str> = histories
            .iter()
            .flat_map(|history| {
                history
                    .members
                    .iter()
                    .map(|id| (id.as_str(), history.definition.as_str()))
            })
            .collect();
        let holders: BTreeMap<&str, &str> = ir
            .design
            .features
            .iter()
            .filter_map(|feature| {
                let id = feature.id.as_str();
                let stated = feature.component.as_ref().map(|id| id.as_str());
                Some((id, stated.or_else(|| timelines.get(id).copied())?))
            })
            .collect();
        for feature in &features {
            let id = feature.id.as_str();
            let Some(changed) = self.feature_bodies.get(id) else {
                continue;
            };
            let away = serde_json::to_value(&feature.definition).is_ok_and(|definition| {
                super::solved_plane::uses(&definition, &ir.design)
                    .iter()
                    .any(|used| holders.get(used.datum.as_str()) != holders.get(id))
            });
            // Bodies the reader only assumed around the step don't show which faces it made.
            if !away || stored.rests_on_assumed(id) {
                continue;
            }
            let mut parts = changed.iter().map(|body| homes.get(body.as_str()));
            let Some(Some(part)) = parts.next() else {
                continue;
            };
            if part.len() != 1 || !parts.all(|other| other == Some(part)) {
                continue;
            }
            let Some(before) = stored.faces_before(id) else {
                continue;
            };
            let after = stored.records_after(id);
            let current = current_bodies(&ir.design, id);
            let Some(records) = after.as_deref().or(current.as_ref().map(|_| &ir.geometry)) else {
                continue;
            };
            let bodies: BTreeSet<&str> = records
                .bodies
                .iter()
                .map(|body| body.id.as_str())
                .filter(|body| {
                    self.ids
                        .get(*body)
                        .and_then(|number| descendants.get(number))
                        .is_some_and(|targets| {
                            targets
                                .iter()
                                .all(|body| homes.get(body.as_str()) == Some(part))
                        })
                })
                .collect();
            if let Some(found) = super::solved_plane::Faces::of(&bodies, records, &before) {
                self.faces.insert(id.to_owned(), found);
            }
        }
        let owner_of = |feature: &cadmpeg_ir::design::feature::Feature| {
            feature
                .component
                .as_ref()
                .map(|id| id.as_str().to_owned())
                .or_else(|| {
                    timelines
                        .get(feature.id.as_str())
                        .map(|id| (*id).to_owned())
                })
        };
        let owners: BTreeMap<&str, Option<String>> = features
            .iter()
            .map(|&feature| (feature.id.as_str(), owner_of(feature)))
            .collect();
        let builders: BTreeMap<&str, &str> = ir
            .design
            .sketches
            .iter()
            .map(|sketch| (sketch.id.as_str(), sketch.owner.as_str()))
            .collect();
        let mut evidence = BTreeMap::new();
        // The steps whose evidence only says where the sketch of another component lay.
        let mut sharing = BTreeSet::new();
        let mut weight = 0_usize;
        // Nobody asks where a sketch was in a design whose components never move.
        let moves = features
            .iter()
            .any(|feature| super::foreign::moves_components(&feature.definition));
        for feature in features {
            let id = feature.id.as_str();
            if !matches!(
                feature.definition.operation,
                cadmpeg_ir::design::feature::FeatureOperation::Extrude(_)
                    | cadmpeg_ir::design::feature::FeatureOperation::Revolve(_)
            ) {
                continue;
            }
            let Some(changed) = self
                .feature_bodies
                .get(id)
                .filter(|changed| changed.len() == 1)
            else {
                continue;
            };
            let owner = owners.get(id).and_then(Option::as_deref);
            let home = |body: &String| {
                homes
                    .get(body.as_str())
                    .is_some_and(|parts| owner.is_some_and(|owner| parts.contains(owner)))
            };
            // Whether another component owns the sketch the step takes its profile from.
            let shared = super::profile_frame::profile_sketch(feature)
                .and_then(|sketch| builders.get(sketch.as_str()))
                .and_then(|builder| owners.get(builder))
                .is_some_and(|builder| builder.is_some() && builder.as_deref() != owner);
            let at_home = changed.iter().any(home);
            if !shared && at_home {
                continue;
            }
            let after = stored.records_after(id);
            let current = current_bodies(&ir.design, id);
            let Some(records) = after.as_deref().or(current.as_ref().map(|_| &ir.geometry)) else {
                continue;
            };
            let mut held = records.bodies.iter().filter(|body| {
                (after.is_some()
                    || current
                        .as_ref()
                        .is_some_and(|current| current.contains(body.id.as_str())))
                    && self
                        .ids
                        .get(body.id.as_str())
                        .and_then(|number| descendants.get(number))
                        .is_some_and(|targets| targets == changed)
            });
            let (Some(body), None) = (held.next(), held.next()) else {
                continue;
            };
            // Bodies the reader only assumed around the step don't show which faces it made.
            let before = if (shared || moves) && !stored.rests_on_assumed(id) {
                let among = super::primitive_frame::face_ids(body.id.as_str(), records);
                stored.faces_kept(id, &among)
            } else {
                None
            };
            if let Some(found) = super::profile_frame::Evidence::of(
                feature,
                &ir.design,
                body.id.as_str(),
                records,
                before.as_ref(),
            ) {
                if at_home {
                    // Without its faces, a step has no certain place, and the report names it.
                    weight = weight.saturating_add(found.weight());
                    if weight > MAX_SHARED {
                        continue;
                    }
                    sharing.insert(id.to_owned());
                }
                evidence.insert(id.to_owned(), found);
            }
        }
        // A sketch only stays unmoved when a step shows it. Without one, the faces that the steps
        // sharing it hold only say whether it was already where it is now.
        let unmoved: BTreeSet<String> = evidence
            .values()
            .filter(|found| found.unmoved)
            .map(|found| found.sketch.clone())
            .collect();
        evidence.retain(|id, found| {
            if !sharing.contains(id) || unmoved.contains(&found.sketch) {
                return true;
            }
            found.keep_for_shown();
            moves
        });
        self.evidence = evidence;
        self.descendants = descendants;
    }

    /// Follows each body down through its regions, shells, faces, loops and coedges, and from
    /// those to the edges and carriers they name. A record that another body owns is not followed:
    /// a reference to an adjacent body does not bring that body along.
    fn reaches(&mut self, held: &[&Topology]) -> Result<(), String> {
        let count = self.ids.len();
        let mut below: Vec<Vec<usize>> = vec![Vec::new(); count];
        let mut owned = vec![false; count];
        for topology in held {
            for body in &topology.bodies {
                if let Some(&id) = self.ids.get(body.id.as_str()) {
                    self.reach.entry(id).or_default();
                    if let Some(flag) = owned.get_mut(id) {
                        *flag = true;
                    }
                }
            }
            for (child, parent) in owners(topology) {
                let Some(&child) = self.ids.get(child) else {
                    continue;
                };
                if let Some(flag) = owned.get_mut(child) {
                    *flag = true;
                }
                if let Some(list) = self
                    .ids
                    .get(parent)
                    .and_then(|parent| below.get_mut(*parent))
                {
                    list.push(child);
                }
            }
        }
        for topology in held {
            ir_retain::each_record(topology, &mut |id, row: Value| {
                let Some(&from) = self.ids.get(id) else {
                    return;
                };
                let mut refs = Vec::new();
                strings(&row, &mut refs);
                if let Some(list) = below.get_mut(from) {
                    list.extend(
                        refs.into_iter()
                            .filter_map(|to| self.ids.get(to).copied())
                            .filter(|to| {
                                *to != from && !owned.get(*to).copied().unwrap_or_default()
                            }),
                    );
                }
            })?;
        }
        for list in &mut below {
            list.sort_unstable();
            list.dedup();
        }
        self.bodies_of = vec![Vec::new(); count];
        for (&body, reach) in &mut self.reach {
            let mut seen = BTreeSet::from([body]);
            let mut pending = vec![body];
            while let Some(id) = pending.pop() {
                for &next in below.get(id).into_iter().flatten() {
                    if seen.insert(next) {
                        pending.push(next);
                    }
                }
            }
            for &id in &seen {
                if let Some(list) = self.bodies_of.get_mut(id) {
                    list.push(body);
                }
            }
            *reach = seen.into_iter().collect();
        }
        Ok(())
    }

    /// Reads the current state of every evaluation stated against one. One the reader refuses is
    /// left out, with the evaluations that build on it.
    fn current_extents(&mut self, ir: &CadIr) {
        let mut resolver = ir.evaluation_resolver().with_max_cached_states(0);
        for (at, evaluation) in ir.design.evaluations.iter().enumerate() {
            let Some(StateBase::Current(position)) =
                evaluation.content.as_ref().map(|content| &content.base)
            else {
                continue;
            };
            let Ok(state) = resolver.resolve_current(&evaluation.scope, position) else {
                continue;
            };
            let mut records = Vec::new();
            ir_retain::each_identity(state.records(), &mut |id| {
                records.extend(self.ids.get(id).copied());
            });
            records.sort_unstable();
            self.extents.insert(
                at,
                Extent {
                    records,
                    names: state.names().clone(),
                },
            );
        }
    }

    /// The final bodies, or unresolved identities, of the bodies that reach the record `id`.
    pub fn holders(&self, id: &str) -> BTreeSet<String> {
        self.bodies(id)
            .filter_map(|body| self.descendants.get(&body))
            .flatten()
            .cloned()
            .collect()
    }

    fn bodies(&self, id: &str) -> impl Iterator<Item = usize> + '_ {
        self.ids
            .get(id)
            .and_then(|id| self.bodies_of.get(*id))
            .into_iter()
            .flatten()
            .copied()
    }
}

/// A chain of differences read as one: what a state holds instead of its base's records.
#[derive(Default)]
struct Difference {
    records: Topology,
    removed: BTreeMap<String, RecordRef>,
    names: BTreeMap<EntityRef, Option<cadmpeg_ir::design::names::NameEntry>>,
}

impl Difference {
    /// Applies `delta`, of which only the records `keep` accepts belong to the slice.
    fn apply(&mut self, delta: &StateDelta, keep: &dyn Fn(&str) -> bool) {
        for record in &delta.removed {
            let id = removed_id(record);
            if keep(id) {
                self.removed.insert(id.to_owned(), record.clone());
            }
        }
        let gone = &self.removed;
        ir_retain::retain_geometry(&mut self.records, &|id| !gone.contains_key(id));
        let stated = ir_retain::geometry(&delta.records, keep);
        ir_retain::each_identity(&stated, &mut |id| {
            self.removed.remove(id);
        });
        ir_retain::overlay(&mut self.records, stated);
        for (entity, entry) in &delta.names {
            if keep(entity.id()) {
                self.names.insert(entity.clone(), entry.clone());
            }
        }
    }

    fn delta(mut self, from_nothing: bool) -> StateDelta {
        if from_nothing {
            self.removed.clear();
            self.names.retain(|_, entry| entry.is_some());
        }
        StateDelta {
            records: self.records,
            removed: self.removed.into_values().collect(),
            names: self.names,
            ..StateDelta::default()
        }
    }
}

/// The timeline a slice restates its states on.
pub(super) struct Timeline<'a> {
    /// The scope the slice keeps, as the slice states it.
    pub scope: &'a DesignScope,
    /// The scope's configuration in the source.
    pub configuration: Option<&'a cadmpeg_ir::design::ids::ConfigurationId>,
    /// The members of the scope's source history, in order.
    pub members: &'a [String],
    /// The container the slice's kept features stand in.
    pub container: &'a ContainerId,
}

/// The stored states of `timeline` over the bodies of `slice`, for the features `slice` keeps.
pub(super) fn retain(
    slice: &Design,
    kept_bodies: &Topology,
    source: &CadIr,
    index: &Index,
    timeline: &Timeline<'_>,
) -> Result<Vec<Evaluation>, String> {
    let rows = &source.design.evaluations;
    // The number of members of the source history that stand before a position.
    let ranks: HashMap<&str, usize> = timeline
        .members
        .iter()
        .enumerate()
        .map(|(at, id)| (id.as_str(), at.saturating_add(1)))
        .collect();
    let start = source
        .design
        .scopes
        .iter()
        .find(|scope| scope.definition == timeline.scope.definition)
        .and_then(|scope| scope.roots.first());
    let rank = |position: &Position| match position {
        Position::Start(id) => (start == Some(id)).then_some(0),
        Position::After(Member::Feature(id)) => ranks.get(id.as_str()).copied(),
        Position::After(Member::Container(_)) => None,
    };
    let state = |at: usize| -> Option<(&Evaluation, &StateContent, &Position)> {
        let row = rows.get(at)?;
        let Evaluated::State(position) = &row.of else {
            return None;
        };
        (row.scope == timeline.scope.definition
            && row.configuration.as_ref() == timeline.configuration)
            .then_some((row, row.content.as_ref()?, position))
    };
    let by_id: HashMap<&str, usize> = rows
        .iter()
        .enumerate()
        .rev()
        .map(|(at, row)| (row.id.as_str(), at))
        .collect();
    let kept: BTreeMap<usize, &str> = slice
        .features
        .iter()
        .filter_map(|feature| Some((*ranks.get(feature.id.as_str())?, feature.id.as_str())))
        .collect();
    if kept.is_empty() {
        return Ok(Vec::new());
    }

    // The bodies of the slice: those it ends with, those its features name, and those its
    // features change.
    let mut bodies: BTreeSet<usize> = kept_bodies
        .bodies
        .iter()
        .filter_map(|body| index.ids.get(body.id.as_str()).copied())
        .collect();
    for feature in &slice.features {
        let row = serde_json::to_value(feature).map_err(|err| err.to_string())?;
        let mut refs = Vec::new();
        strings(&row, &mut refs);
        for id in refs {
            bodies.extend(index.bodies(id));
        }
    }
    let mut candidates = Vec::new();
    for at in 0..rows.len() {
        let Some((_, content, position)) = state(at) else {
            continue;
        };
        let here = rank(position);
        if let Some(here) = here {
            candidates.push((here, at));
        }
        let base = match &content.base {
            StateBase::Empty => Some(0),
            StateBase::Current(position) => rank(position),
            StateBase::Evaluation(id) => by_id
                .get(id.as_str())
                .and_then(|at| state(*at))
                .and_then(|(_, _, position)| rank(position)),
        };
        // The difference between two states is the work of the members between them.
        let (Some(here), Some(base)) = (here, base) else {
            continue;
        };
        let (from, to) = (here.min(base), here.max(base));
        if !kept
            .keys()
            .any(|rank| (from..to).contains(&rank.saturating_sub(1)))
        {
            continue;
        }
        ir_retain::each_identity(&content.delta.records, &mut |id| {
            bodies.extend(index.bodies(id));
        });
        for record in &content.delta.removed {
            bodies.extend(index.bodies(removed_id(record)));
        }
    }
    candidates.sort_unstable();
    let ids: BTreeSet<usize> = bodies
        .iter()
        .filter_map(|body| index.reach.get(body))
        .flatten()
        .copied()
        .collect();
    let keep = |id: &str| index.ids.get(id).is_some_and(|id| ids.contains(id));
    let touched: BTreeSet<usize> = ids
        .iter()
        .filter_map(|id| index.touched.get(*id))
        .flatten()
        .copied()
        .collect();

    // One state per position of the slice's timeline. After a kept feature that is the state the
    // source holds there, else the first one it holds before the next kept feature. The members
    // left out before the first kept feature all stand at the timeline's start.
    let mut chosen: BTreeMap<usize, (usize, Position)> = BTreeMap::new();
    for &(at_rank, at) in &candidates {
        match kept.range(..=at_rank).next_back() {
            None => {
                chosen.insert(0, (at, Position::Start(timeline.container.clone())));
            }
            Some((&feature_rank, feature)) => {
                if let std::collections::btree_map::Entry::Vacant(entry) =
                    chosen.entry(feature_rank)
                {
                    let member = serde_json::from_value(Value::String((*feature).to_owned()))
                        .map_err(|err| err.to_string())?;
                    entry.insert((at, Position::After(Member::Feature(member))));
                }
            }
        }
    }

    // Each chosen state's chain back to the state its source chain starts from.
    let mut chains = Vec::new();
    for (at, position) in chosen.into_values() {
        let mut chain = vec![at];
        let mut seen = BTreeSet::from([at]);
        let mut current = at;
        let complete = loop {
            let Some(content) = rows.get(current).and_then(|row| row.content.as_ref()) else {
                break false;
            };
            match &content.base {
                StateBase::Empty => break true,
                StateBase::Current(_) => break index.extents.contains_key(&current),
                StateBase::Evaluation(id) => {
                    let Some(&base) = by_id.get(id.as_str()) else {
                        break false;
                    };
                    if !seen.insert(base) {
                        break false;
                    }
                    chain.push(base);
                    current = base;
                }
            }
        };
        if complete {
            chains.push((chain, position));
        }
    }
    // A state is written after the one it builds on, so a base is always one already written.
    chains.sort_by_key(|(chain, _)| chain.len());
    let mut written: BTreeSet<usize> = BTreeSet::new();
    let mut out = Vec::new();
    for (chain, position) in chains {
        let Some(&at) = chain.first() else { continue };
        let Some(row) = rows.get(at) else { continue };
        let split = chain
            .iter()
            .position(|link| written.contains(link))
            .unwrap_or(chain.len());
        let base = chain.get(split).and_then(|link| rows.get(*link));
        let mut difference = Difference::default();
        if base.is_none() {
            if let Some(extent) = chain.last().and_then(|root| index.extents.get(root)) {
                difference.records = ir_retain::geometry(&source.geometry, &|id| {
                    keep(id)
                        && index
                            .ids
                            .get(id)
                            .is_some_and(|id| extent.records.binary_search(id).is_ok())
                });
                difference.names = extent
                    .names
                    .iter()
                    .filter(|(entity, _)| keep(entity.id()))
                    .map(|(entity, entry)| (entity.clone(), Some(entry.clone())))
                    .collect();
            }
        }
        for link in chain.iter().take(split).rev() {
            if !touched.contains(link) {
                continue;
            }
            if let Some(content) = rows.get(*link).and_then(|row| row.content.as_ref()) {
                difference.apply(&content.delta, &keep);
            }
        }
        out.push(Evaluation {
            id: row.id.clone(),
            scope: timeline.scope.definition.clone(),
            configuration: timeline.scope.active_configuration.clone(),
            of: Evaluated::State(position),
            status: row.status,
            content: Some(StateContent {
                base: base.map_or(StateBase::Empty, |base| {
                    StateBase::Evaluation(base.id.clone())
                }),
                delta: difference.delta(base.is_none()),
            }),
            native_ref: row.native_ref.clone(),
        });
        written.insert(at);
    }
    Ok(out)
}
