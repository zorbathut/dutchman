//! Selections the source does not record, inferred by measuring candidates in SolidCraft.
//!
//! Two plausible readings of an unresolved sketch pick come first, each admitted by the
//! source body check as soon as one passes. When neither does, every region of the sketch
//! the pick can name is rebuilt in SolidCraft and measured against the source; the one
//! candidate that matches is kept, and a tie or no match keeps the refusal.

use crate::work::Budget;
use std::time::Duration;

use super::{describe, map_feature, profile, stored_body_centers, Context, History, Mapped};
use dutchman_core::{Inferred, InferredAgainst, InferredSelection, Model, Report, Severity};
use serde_json::{json, Value};

#[path = "infer_line_rings.rs"]
pub(super) mod line_rings;
#[path = "infer_split.rs"]
mod split;
pub(super) use split::refusal as split_refusal;
#[path = "infer_whole_sketch.rs"]
pub(crate) mod whole_sketch;

/// What measuring one candidate's replay against the source found.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Fit {
    /// It matches within the check's tolerances.
    Matches(Measure),
    /// It replays, and does not match.
    Differs(String),
    /// It could not be measured (no SolidCraft, a timeout, nothing stored to compare with).
    Unknown,
    /// A deterministic proof-work limit was reached.
    Exhausted(String),
}

/// How a matching candidate was measured.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Measure {
    pub(crate) against: InferredAgainst,
    /// The candidate's solid and the source's compared directly, when asked for and possible.
    pub(crate) deviation: Option<crate::verify::Deviation>,
}

/// The measurement the writer supplies: the existing body comparison (body count, box,
/// volume and area against the source's final shape, or the centers of the bodies the source
/// stores after the feature). `final_state` means no later active feature builds geometry, so
/// the final source is also this feature's state; `compare` also loads the source's solid
/// beside the replay, when it has one body, for the distance between their surfaces.
pub(crate) trait Host {
    /// Complete final-body measurements and a surface comparison for every body.
    fn extent_fit(&mut self, _prefix: &History, _budget: Duration) -> Fit {
        Fit::Unknown
    }

    /// Compare every replayed body's count, box, center, volume, and area with `recorded`, the
    /// bodies the source holds at the same point. Only a measured shape is `Differs`.
    fn recorded_fit(&mut self, _prefix: &History, _recorded: &Model) -> Fit {
        Fit::Unknown
    }

    fn fit(
        &mut self,
        prefix: &History,
        stored: Option<&[crate::verify::StoredBody]>,
        final_state: bool,
        compare: bool,
    ) -> Fit;

    /// Measure with a counted evaluator-call budget for this candidate.
    fn fit_bounded(
        &mut self,
        prefix: &History,
        stored: Option<&[crate::verify::StoredBody]>,
        final_state: bool,
        _budget: Duration,
    ) -> Fit {
        self.fit(prefix, stored, final_state, true)
    }

    /// The stored state right after one step as an original of its own, from `records`.
    fn checkpoint(&mut self, _records: cadmpeg_ir::document::Topology) -> Option<Checkpoint> {
        None
    }

    /// The complete body measurements and surface comparison of `fit_bounded`, against the
    /// state stored right after the step instead of the final shape.
    fn checkpoint_fit(&mut self, _: &Checkpoint, _prefix: &History, _budget: Duration) -> Fit {
        Fit::Unknown
    }

    /// Whether every candidate is taken to match without being measured, as a plan made
    /// without SolidCraft takes it.
    fn assumes_match(&self) -> bool {
        false
    }

    /// Whether the caller compares the copies SolidCraft makes for source feature `feature` with
    /// the original, so that a pattern whose compute option isn't known can be written until
    /// that comparison refutes it.
    fn copies(&self, _feature: &str) -> Copies {
        Copies::Unchecked
    }

    /// Whether a sweep of a SolidWorks part that turns its section becomes a step.
    fn builds_twists(&self) -> bool {
        false
    }

    /// Begin a search over several candidates for one feature. Until the next search begins
    /// its candidates share one allowance of counted work and one evaluation of the original.
    /// `false` when this host can't measure anything.
    fn start_search(&mut self, _budget: Duration) -> bool {
        true
    }

    /// Measure one candidate of the search, comparing its surface with the original's.
    fn search_fit(&mut self, prefix: &History) -> Fit {
        self.fit(prefix, None, true, true)
    }

    /// Count SolidCraft's regions in one discovery proof step.
    /// Centroids alone cannot prove selections for these regions.
    fn regions(&mut self, _prefix: &History, _sketch: u64, _budget: Duration) -> Option<usize> {
        None
    }

    /// The bodies a Fusion design stores right after the source feature with this id, when all
    /// of them are known exactly.
    fn stored(&mut self, _feature: &str) -> Option<Vec<crate::verify::StoredBody>> {
        None
    }

    /// The bodies a Fusion design shows right after the source feature with this id, all known
    /// exactly, where the design may hold more of them. Only [`Self::state_fit`] can use them: it
    /// also counts, so a body the source leaves out can't pass as one the replay should have.
    fn shown(&mut self, _feature: &str) -> Option<Vec<crate::verify::StoredBody>> {
        None
    }

    /// The one body of this part a Fusion design shows right after the source feature with this
    /// id, by its source id, known exactly. For [`Self::state_fit`] alone, as [`Self::shown`] is.
    fn shown_alone(&mut self, _feature: &str) -> Option<(String, crate::verify::StoredBody)> {
        None
    }

    /// What to do with the extrude of this source feature id, when the check rejected its
    /// whole sketch in an earlier pass over the same design.
    fn retry(&mut self, _feature: &str) -> Option<whole_sketch::Retry> {
        None
    }

    /// The time left for measuring which profiles the extrudes of this design take.
    fn sketch_time(&mut self) -> Duration {
        MEASURE_BUDGET
    }

    /// Remembers the profiles measured for the extrude of this source feature id.
    fn chosen(&mut self, _feature: &str, _choice: whole_sketch::Choice) {}

    /// Compare the replay with exactly the bodies `stored`: as many, with the same boxes,
    /// volumes and face counts.
    fn state_fit(&mut self, _prefix: &History, _stored: &[crate::verify::StoredBody]) -> Fit {
        Fit::Unknown
    }

    /// How many bodies the steps of `prefix` end with. `None` when that was not measured.
    fn bodies_after(&mut self, _prefix: &History) -> Option<usize> {
        None
    }

    /// Whether the two histories make the same solids. `None` when that was not measured.
    fn same_solids(&mut self, _one: &History, _other: &History) -> Option<bool> {
        None
    }
}

/// Planning measures nothing: every candidate is unknown, so the refusal stands.
pub(crate) struct Unmeasured;

impl Host for Unmeasured {
    fn start_search(&mut self, _: Duration) -> bool {
        false
    }

    fn fit(
        &mut self,
        _: &History,
        _: Option<&[crate::verify::StoredBody]>,
        _: bool,
        _: bool,
    ) -> Fit {
        Fit::Unknown
    }
}

/// Whether the copies of a pattern are compared with the original.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Copies {
    /// Nothing compares them: verification is off, or there is no SolidCraft.
    #[default]
    Unchecked,
    /// They were compared, and nothing bore them out.
    Refuted,
    /// As [`Self::Refuted`], and an earlier step is not confirmed, so the stored result does
    /// not stand in either.
    Unconfirmed,
    /// The caller judges no more patterns for this design: none is written or replaced.
    Limit,
    /// The pattern is written, and the caller compares it.
    Compared,
}

/// As [`Unmeasured`], for a plan of what converting would do: where conversion can compare the
/// copies of a pattern, which `.0` says, the plan shows the pattern.
pub(crate) struct Planned<'a>(pub(crate) &'a dyn Fn() -> bool);

impl Host for Planned<'_> {
    fn copies(&self, _: &str) -> Copies {
        if (self.0)() {
            Copies::Compared
        } else {
            Copies::Unchecked
        }
    }

    fn start_search(&mut self, budget: Duration) -> bool {
        Unmeasured.start_search(budget)
    }

    fn fit(
        &mut self,
        prefix: &History,
        stored: Option<&[crate::verify::StoredBody]>,
        final_state: bool,
        compare: bool,
    ) -> Fit {
        Unmeasured.fit(prefix, stored, final_state, compare)
    }
}

/// The one body stored right after a step, ready to compare a candidate with.
pub(crate) struct Checkpoint {
    pub(crate) model: dutchman_core::Model,
    pub(crate) step: String,
}

/// The measuring host, as the mapper takes it.
pub(crate) type Check<'a> = dyn Host + 'a;

const UNCONFIRMED: &str =
    "its inferred profile region could not be confirmed by the source body check";

/// Regions measured for one feature, at most. Each costs one SolidCraft replay of the history
/// up to the feature; the pull request that set this gives the measurements.
pub(crate) const MAX_CANDIDATES: usize = 24;

/// Per-call transport timeout, not a candidate-selection allowance. Searches are
/// bounded by EXTENT_PLANES and MAX_CANDIDATES, regardless of elapsed time.
pub(crate) const MEASURE_BUDGET: Duration = Duration::from_secs(120);
pub(super) const EXTENT_PLANES: usize = 8;

/// None means the ordinary mapping applies. Every trial has its own mapping state and
/// report, so a refused candidate cannot leave names, parameters, or helper sketches behind.
pub(super) fn map(
    feature: &Value,
    ctx: &mut Context,
    report: &mut Report,
    history: &mut History,
    params: &[Value],
    final_state: bool,
    check: &mut Check<'_>,
) -> Option<Result<Mapped, String>> {
    if let Some(mapped) =
        whole_sketch::map(feature, ctx, report, history, params, final_state, check)
    {
        return Some(Ok(mapped));
    }
    // Datum frames are resolved entirely from source data. In particular a
    // principal plane must never enter candidate replay, even at the end of a
    // long timeline. Leave validation and frame registration to datum::map.
    if matches!(
        super::operation_kind(feature),
        Some("datum_principal_plane" | "datum_plane" | "datum_offset_plane")
    ) {
        return None;
    }
    if super::operation_kind(feature) == Some("shell")
        && super::operation(feature)
            .get("direction_unstated")
            .and_then(Value::as_bool)
            == Some(true)
    {
        return Some(shell_direction(
            feature,
            ctx,
            report,
            history,
            params,
            final_state,
            check,
        ));
    }
    if split::has_unread_options(feature) {
        let recorded = split::recorded(feature, ctx, final_state);
        return Some(split::map(
            feature,
            ctx,
            report,
            history,
            params,
            recorded.as_ref(),
            check,
        ));
    }
    if super::operation_kind(feature) == Some("sheet_metal_edge_flange")
        && super::operation(feature)
            .pointer("/edges/kind")
            .and_then(Value::as_str)
            == Some(super::sheet::UNSTATED_EDGE)
    {
        return Some(flange_edge(
            feature,
            ctx,
            report,
            history,
            params,
            final_state,
            check,
        ));
    }
    if super::operation_kind(feature) == Some("sheet_metal_edge_flange")
        && super::sheet::only_height_datum_unstated(super::operation(feature))
    {
        return Some(flange_datum(
            feature,
            ctx,
            report,
            history,
            params,
            final_state,
            check,
        ));
    }
    if final_state {
        if let Some(found) = circular_start(feature, ctx, report, history, params, check) {
            return Some(found);
        }
    }
    let spatial = ctx.target_version >= crate::SolidCraftVersion::V0_44_0
        && super::operation_kind(feature) == Some("extrude")
        && super::operation(feature)
            .pointer("/profile/kind")
            .and_then(Value::as_str)
            == Some("spatial_sketch_profiles");
    // A join that leaves the source with as many bodies as before merged nothing into its
    // output: the extrude targets exactly that body, as the source's body list shows. Without
    // the target, SolidCraft joins every body the profile touches.
    if !final_state && !spatial {
        if let Some(targets) = unchanged_join_targets(feature, ctx, history) {
            if let Some(trial) =
                Trial::map(feature, Some(&targets), ctx, history, params, &mut None)
            {
                *ctx = trial.ctx;
                history.features = trial.preceding;
                report.append(trial.notes);
                report.push_coded(
                    Severity::Info,
                    describe(feature),
                    "history/body-scope-confirmed",
                    "The source's body list confirmed the extrude's target body: the join merged no other body into it",
                );
                return Some(Ok(Mapped::Feature(trial.mapped)));
            }
        }
    }
    let scope = body_scope(feature, ctx).filter(|_| final_state);
    let first = if spatial {
        vec![feature.clone()]
    } else {
        candidates(feature, ctx)
    };
    let unconfirmed = if spatial {
        "its planar 3D sketch profile has not been confirmed against the source body"
    } else {
        UNCONFIRMED
    };
    let inferred_profile = !spatial && !first.is_empty();
    if first.is_empty() && scope.is_none() {
        return None;
    }
    let candidates = if first.is_empty() {
        vec![feature.clone()]
    } else {
        first
    };
    // Design history stores checkpoint topology, not the legacy body's center
    // strings. Use the same complete, current, local-state proof used when
    // retaining a checkpoint; do not infer from final-geometry alias caches.
    let mut stored = super::captured_centers(feature, ctx).or_else(|| stored_body_centers(feature));
    if inferred_profile && !final_state {
        if let Some(centers) = stored.as_mut() {
            // Candidate admission precedes checkpoint insertion: load the stored
            // topology's measures here too, before the first fit can accept it.
            super::stored_body_faces(feature, ctx, centers);
        }
    }
    // A Fusion design stores whole states: a candidate is confirmed by the volume and the faces
    // there, not only by its place.
    if stored.is_none() && !final_state {
        stored = feature
            .get("id")
            .and_then(Value::as_str)
            .and_then(|id| check.stored(id));
    }
    let shown = if spatial && stored.is_none() && !final_state {
        feature
            .get("id")
            .and_then(Value::as_str)
            .and_then(|id| check.shown(id))
    } else {
        None
    };
    let mut mapping_failure = None;
    let mut tried = 0usize;
    let mut difference = None;
    // Before a later step the stored bodies are not held against extra ones, so a whole
    // sketch that takes more than the pick would pass beside the one body it should give.
    let too_wide = (inferred_profile && !final_state)
        .then(|| {
            let bodies = stored.as_ref().map_or(0, Vec::len);
            whole_takes_more(feature, ctx, bodies)
        })
        .flatten();
    // Only final-source comparison can establish every participant in a scope.
    let trials: Vec<_> = scope
        .iter()
        .flat_map(|targets| {
            candidates
                .iter()
                .map(move |candidate| (candidate, Some(targets)))
        })
        .chain(
            candidates
                .iter()
                .filter(|_| inferred_profile || spatial)
                .map(|candidate| (candidate, None)),
        )
        .filter(|(candidate, _)| {
            too_wide.as_ref().is_none_or(|path| {
                candidate
                    .pointer(path)
                    .and_then(|slot| slot.get("kind"))
                    .and_then(Value::as_str)
                    != Some("sketch")
            })
        })
        .collect();
    // A center alone fits any region around the same point, so every reading is tried and a
    // second match keeps the step stopped.
    let center_only = inferred_profile
        && !final_state
        && stored.as_ref().is_some_and(|bodies| {
            bodies
                .iter()
                .all(|body| body.volume.is_none() && body.faces.is_none())
        });
    let mut center_matches = Vec::new();
    let mut center_unknown = 0usize;
    for (candidate, targets) in trials {
        let Some(trial) = Trial::map(
            candidate,
            targets,
            ctx,
            history,
            params,
            &mut mapping_failure,
        ) else {
            continue;
        };
        if inferred_profile && candidates.len() == 1 && trial.ctx.profile_exact {
            let mapped = trial.admit(
                ctx,
                history,
                report,
                Measure {
                    against: InferredAgainst::OriginalShape,
                    deviation: None,
                },
                1,
                1,
            );
            report.push_coded(Severity::Degraded, describe(feature),
                "history/profile-region-inferred",
                "Dutchman inferred the profile region; its straight boundary matches the stored end cap within tolerance");
            return Some(Ok(mapped));
        }
        tried += 1;
        let fit = match &shown {
            Some(shown) => check.state_fit(&trial.prefix, shown),
            None => check.fit(&trial.prefix, stored.as_deref(), final_state, false),
        };
        let measure = match fit {
            Fit::Matches(measure) => measure,
            Fit::Differs(why) => {
                difference = Some(why);
                continue;
            }
            Fit::Exhausted(why) => return Some(Err(why)),
            Fit::Unknown => {
                center_unknown += 1;
                continue;
            }
        };
        if center_only {
            center_matches.push((trial, measure));
            continue;
        }
        if spatial {
            if targets.is_some() {
                report.push_coded(
                    Severity::Info,
                    describe(feature),
                    "history/body-scope-confirmed",
                    "The source body check confirmed the extrude's selected target bodies",
                );
            }
            *ctx = trial.ctx;
            ctx.profile_unverified = false;
            history.features = trial.preceding;
            report.append(trial.notes);
            report.push(Severity::Info, describe(feature), "its planar 3D sketch profile is written as a separate planar sketch; the source body check confirmed it");
            return Some(Ok(Mapped::Feature(trial.mapped)));
        }
        let mapped = if inferred_profile {
            trial.admit(ctx, history, report, measure, tried, 1)
        } else {
            *ctx = trial.ctx;
            history.features = trial.preceding;
            report.append(trial.notes);
            Mapped::Feature(trial.mapped)
        };
        if targets.is_some() {
            report.push_coded(
                Severity::Info,
                describe(feature),
                "history/body-scope-confirmed",
                "The source body check confirmed the extrude's selected target bodies",
            );
        }
        if inferred_profile {
            report.push_coded(
            Severity::Degraded,
            describe(feature),
            "history/profile-region-inferred",
            "Dutchman inferred the profile region from the sketch selection; the source body check confirmed it",
        );
        }
        return Some(Ok(mapped));
    }
    if center_only && !center_matches.is_empty() {
        let remaining = center_matches.len() + center_unknown;
        if remaining != 1 {
            return Some(Err(format!(
                "its inferred profile region is ambiguous: {remaining} candidates remain, and the \
                 source stores only the body's center after this step"
            )));
        }
        if let Some((trial, measure)) = center_matches.pop() {
            let mapped = trial.admit(ctx, history, report, measure, tried, 1);
            report.push_coded(
                Severity::Degraded,
                describe(feature),
                "history/profile-region-inferred",
                "Dutchman inferred the profile region from the sketch selection; the source body check confirmed it",
            );
            return Some(Ok(mapped));
        }
    }
    // Scope trials cannot replace ordinary mapping without confirmation.
    if !inferred_profile && !spatial {
        return None;
    }
    if !spatial {
        let mut compared = false;
        let measured_failure = match measured(
            feature,
            ctx,
            report,
            history,
            params,
            final_state,
            check,
            &mut compared,
        ) {
            Some(Ok(mapped)) => return Some(Ok(mapped)),
            // The stored cap stands in for a measurement; it does not overrule one.
            Some(Err(why)) if compared => return Some(Err(why)),
            Some(Err(why)) => Some(why),
            None => None,
        };
        if let Some(found) = cap_confirmed(feature, ctx, report, history, params) {
            return Some(found);
        }
        if let Some(why) = measured_failure {
            return Some(Err(why));
        }
    }
    if let Some(why) = difference.filter(|why| {
        inferred_profile && !final_state && (why.contains("volume") || why.contains("face count"))
    }) {
        let reason = format!("{unconfirmed}: {why}");
        report.push_coded(
            Severity::Degraded,
            describe(feature),
            "history/profile-region-inferred",
            &reason,
        );
        return Some(Err(reason));
    }
    Some(Err(if tried > 0 {
        unconfirmed.to_owned()
    } else {
        mapping_failure.unwrap_or_else(|| unconfirmed.to_owned())
    }))
}

/// Where the profile pick of `feature` stands, when taking its whole sketch would take more
/// separate outlines than the pick names regions, and more than the `bodies` the source stores
/// after the step. A pick that names curves of the sketch is read by those, not counted.
fn whole_takes_more(feature: &Value, ctx: &Context, bodies: usize) -> Option<String> {
    let refs = unresolved(feature, ctx)?;
    let [(path, selection)] = refs.as_slice() else {
        return None;
    };
    let sketch = selection.pointer("/value/sketch")?.as_str()?;
    let picks = selection.pointer("/value/selections")?.as_array()?;
    let mapped = ctx.sketches.get(sketch)?;
    if !(1..=2).contains(&picks.len())
        || picks
            .iter()
            .any(|id| id.as_str().is_some_and(|id| mapped.curve(id).is_some()))
    {
        return None;
    }
    let row = ctx.row("sketches", sketch)?;
    let entities = profile::sketch_entities(ctx, sketch);
    let recovered = row
        .get("profiles")
        .and_then(Value::as_array)
        .filter(|profiles| profiles.is_empty())
        .and_then(|_| line_rings::recover(&entities));
    let loops = super::crossing::loop_regions(recovered.as_ref().unwrap_or(row), &entities)?;
    // Each region lists its own loop first, then the loops directly inside it.
    let inside: std::collections::BTreeSet<usize> = loops
        .iter()
        .flat_map(|region| region.iter().skip(1))
        .copied()
        .collect();
    let outlines = loops.len().saturating_sub(inside.len());
    (outlines > picks.len() && outlines > bodies).then(|| path.clone())
}

/// Both readings are built, and each is compared by volume, area, box and surface with a shape
/// that tells them apart: the source's final solid when no later step changes it, else the state
/// the source stores right after the shell. Body centers never decide, because a symmetrical
/// part keeps them in both directions. An unavailable second reading cannot prove uniqueness.
fn shell_direction(
    feature: &Value,
    ctx: &mut Context,
    report: &mut Report,
    history: &mut History,
    params: &[Value],
    final_state: bool,
    check: &mut Check<'_>,
) -> Result<Mapped, String> {
    const UNRESOLVED: &str = "its shell direction is not resolved";
    let unresolved = |why: &str| format!("{UNRESOLVED}: {why}");
    if ctx.target_version < crate::SolidCraftVersion::V0_69_0 {
        return Err(unresolved(
            "finding it in the stored body needs SolidCraft 0.69 or newer",
        ));
    }
    let recorded = if final_state {
        None
    } else {
        split::recorded(feature, ctx, false)
    };
    // One stored body compares with its surface; several compare by their measures.
    let checkpoint = recorded
        .as_ref()
        .filter(|model| model.ir.geometry.bodies.len() == 1)
        .and_then(|model| check.checkpoint(model.ir.geometry.clone()));
    let work = Budget::new(MAX_CANDIDATES, "shell direction inference");
    let mut winner = None;
    let mut matches = 0usize;
    for outward in [false, true] {
        work.charge().map_err(|_| UNRESOLVED.to_owned())?;
        let mut candidate = feature.clone();
        let mut definition = super::operation(feature).clone();
        let fields = definition.as_object_mut().ok_or(UNRESOLVED)?;
        fields.insert("outward".to_owned(), json!(outward));
        fields.remove("direction_unstated");
        *candidate.get_mut("definition").ok_or(UNRESOLVED)? =
            json!({"kind": "operation", "value": {"kind": "shell", "value": definition}});
        // A shell that does not map either way keeps its own reason, not the direction's.
        let mut failure = None;
        let Some(trial) = Trial::map(&candidate, None, ctx, history, params, &mut failure) else {
            return Err(failure.unwrap_or_else(|| UNRESOLVED.to_owned()));
        };
        let fit = match (&checkpoint, &recorded) {
            (Some(checkpoint), _) => {
                check.checkpoint_fit(checkpoint, &trial.prefix, MEASURE_BUDGET)
            }
            (None, Some(recorded)) => check.recorded_fit(&trial.prefix, recorded),
            (None, None) if final_state => {
                check.fit_bounded(&trial.prefix, None, true, MEASURE_BUDGET)
            }
            (None, None) => {
                return Err(unresolved(
                    "later steps change the shape, and the file stores no state right after \
                     this one that tells the two directions apart",
                ))
            }
        };
        match fit {
            // Equal volume, area, and box do not make equal shapes: a compared surface must agree.
            Fit::Matches(measure) if measure.deviation.is_none_or(|d| d.within()) => {
                matches += 1;
                winner = Some((trial, measure));
            }
            Fit::Matches(_) | Fit::Differs(_) => {}
            Fit::Unknown | Fit::Exhausted(_) => {
                return Err(unresolved(
                    "SolidCraft could not measure both directions against the original",
                ))
            }
        }
    }
    if matches > 1 {
        return Err(unresolved("both directions match the original shape"));
    }
    let (trial, measure) =
        winner.ok_or_else(|| unresolved("neither direction matches the original shape"))?;
    let mapped = trial.admit(ctx, history, report, measure, 2, 1);
    if let Some(inferred) = ctx.inferred.as_mut() {
        inferred.selection = InferredSelection::ShellDirection;
    }
    report.push_coded(
        Severity::Degraded,
        describe(feature),
        "history/shell-direction-inferred",
        "its direction is not stated in the file; Dutchman used the one that gives the original shape",
    );
    Ok(mapped)
}

/// `feature` with its operation's payload replaced.
fn with_definition(feature: &Value, definition: Value) -> Option<Value> {
    let path = match feature.pointer("/definition/kind").and_then(Value::as_str) {
        Some("post_process") => "/definition/value/operation/value",
        _ => "/definition/value/value",
    };
    let mut candidate = feature.clone();
    *candidate.pointer_mut(path)? = definition;
    Some(candidate)
}

/// A flange whose edge was not read: it is tried along every edge of the base sheet, and
/// kept only where one replay matches the source's final solid. That takes a flange no later
/// step changes, and every candidate measured.
fn flange_edge(
    feature: &Value,
    ctx: &mut Context,
    report: &mut Report,
    history: &mut History,
    params: &[Value],
    final_state: bool,
    check: &mut Check<'_>,
) -> Result<Mapped, String> {
    use super::sheet::UNREAD_EDGE;
    let definition = super::operation(feature);
    let absent = |key: &str| definition.get(key).is_none_or(Value::is_null);
    // Only the edge, the bend position and the width can be found by trying them.
    let missing: Vec<&str> = [
        ("height", "flange height"),
        ("angle", "angle"),
        ("bend_radius", "bend radius"),
        ("height_datum", "height datum"),
    ]
    .into_iter()
    .filter(|(key, _)| absent(key))
    .map(|(_, name)| name)
    .collect();
    if !missing.is_empty() {
        return Err(format!(
            "{UNREAD_EDGE}; also not read: {}",
            missing.join(", ")
        ));
    }
    if !final_state {
        return Err(format!(
            "{UNREAD_EDGE}, and a later step changes the body, so the original shape can't show it"
        ));
    }
    let mut inferred = vec!["edge"];
    if absent("bend_position") {
        inferred.push("bend position");
    }
    if absent("width") {
        inferred.push("width (the whole edge)");
    }
    let definitions = super::sheet::edge_candidates(definition, ctx, &history.features)?;
    let total = definitions.len();
    let search = flange_search(
        feature,
        definitions,
        UNREAD_EDGE,
        ctx,
        history,
        params,
        check,
    )?;
    let matches = search.matches;
    if search.kept.is_none() && matches > 0 {
        return Err(format!(
            "{UNREAD_EDGE}, and {matches} of {total} candidate flanges match the original equally"
        ));
    }
    let Some((_, trial, measure)) = search.kept else {
        let mut none =
            format!("{UNREAD_EDGE}, and none of {total} candidate flanges matches the original");
        none.push_str(super::sheet::untried_position(
            definition,
            ctx.target_version,
        ));
        // Each candidate is one flange along one whole edge, so none can stand for these.
        if absent("width") && super::sheet::from_creo(ctx) {
            none.push_str(
                " (its file may also give it several edges, part of an edge, or a corner gap \
                 or relief, and none of those was read)",
            );
        }
        return Err(match search.closest {
            Some(why) => format!("{none}; closest candidate: {why}"),
            None => none,
        });
    };
    let mapped = trial.admit(ctx, history, report, measure, total, matches);
    if let Some(inferred) = ctx.inferred.as_mut() {
        inferred.selection = InferredSelection::Edges;
    }
    report.push_coded(
        Severity::Degraded,
        describe(feature),
        "history/flange-edge-inferred",
        format!(
            "Dutchman found the flange's {} by comparing every candidate with the original shape",
            inferred.join(", ")
        ),
    );
    Ok(mapped)
}

/// What measuring every candidate of a flange found.
struct FlangeSearch<'a> {
    /// The one candidate that matches, with its place in the list.
    kept: Option<(usize, Trial<'a>, Measure)>,
    /// How many candidates matched.
    matches: usize,
    /// The refusal of the candidate that passed the most checks.
    closest: Option<String>,
}

/// Replays each candidate definition of a flange and measures it against the source's final
/// solid. Of several matches, only one with the source's face count is kept. `unstated` is
/// what the source leaves out, which the refusals start with.
fn flange_search<'a>(
    feature: &Value,
    definitions: Vec<Value>,
    unstated: &str,
    ctx: &Context<'a>,
    history: &History,
    params: &[Value],
    check: &mut Check<'_>,
) -> Result<FlangeSearch<'a>, String> {
    let work = Budget::new(MAX_CANDIDATES, "flange inference");
    // Every candidate is mapped before any is measured: one that can't be written is a
    // refusal of the flange, whether or not anything can be measured.
    let mut trials = Vec::new();
    for definition in definitions {
        work.charge()?;
        let candidate =
            with_definition(feature, definition).ok_or("its flange construction is malformed")?;
        let mut failure = None;
        let Some(trial) = Trial::map(&candidate, None, ctx, history, params, &mut failure) else {
            return Err(
                failure.unwrap_or_else(|| "its flange construction is malformed".to_owned())
            );
        };
        trials.push(trial);
    }
    if !check.start_search(MEASURE_BUDGET) {
        return Err(format!(
            "{unstated}; it can be found only by comparing with the original in SolidCraft, \
             while converting with that check on"
        ));
    }
    let mut found: Vec<(usize, Trial, Measure)> = Vec::new();
    // The refusal of the candidate that passed the most checks, and how far it got.
    let mut closest: Option<(u8, String)> = None;
    for (index, trial) in trials.into_iter().enumerate() {
        let difference = match check.search_fit(&trial.prefix) {
            Fit::Matches(measure) if measure.deviation.is_none_or(|d| d.within()) => {
                found.push((index, trial, measure));
                if check.assumes_match() {
                    break;
                }
                None
            }
            Fit::Matches(measure) => measure
                .deviation
                .map(|d| (crate::verify::SURFACE_STAGE, surface_difference(d))),
            Fit::Differs(why) => Some((crate::verify::mismatch_stage(&why), why)),
            Fit::Exhausted(why) => return Err(why),
            // One unmeasured candidate already leaves no match shown to be the only one.
            Fit::Unknown => {
                return Err(format!(
                    "{unstated}, and a candidate flange could not be compared with the \
                     original in SolidCraft"
                ))
            }
        };
        if let Some((stage, why)) = difference {
            if closest.as_ref().is_none_or(|(best, _)| stage >= *best) {
                closest = Some((stage, why));
            }
        }
    }
    let matches = found.len();
    if matches > 1 {
        found.retain(|(_, _, measure)| {
            measure
                .deviation
                .and_then(|d| d.faces)
                .is_some_and(|(replayed, source)| replayed == source)
        });
    }
    Ok(FlangeSearch {
        kept: if found.len() == 1 { found.pop() } else { None },
        matches,
        closest: closest.map(|(_, why)| why),
    })
}

/// A flange whose edge was read and whose height datum the source doesn't state: it is built
/// from the outer and from the inner faces, and kept only where one of the two matches the
/// source's final solid.
fn flange_datum(
    feature: &Value,
    ctx: &mut Context,
    report: &mut Report,
    history: &mut History,
    params: &[Value],
    final_state: bool,
    check: &mut Check<'_>,
) -> Result<Mapped, String> {
    use super::sheet::UNSTATED_DATUM;
    if !final_state {
        return Err(format!(
            "{UNSTATED_DATUM}, and a later step changes the body, so the original shape can't \
             show it"
        ));
    }
    let mut definitions = Vec::new();
    for datum in ["outer_faces", "inner_faces"] {
        let mut definition = super::operation(feature).clone();
        definition
            .as_object_mut()
            .ok_or("its flange construction is malformed")?
            .insert("height_datum".to_owned(), json!(datum));
        definitions.push(definition);
    }
    let search = flange_search(
        feature,
        definitions,
        UNSTATED_DATUM,
        ctx,
        history,
        params,
        check,
    )?;
    let Some((index, trial, measure)) = search.kept else {
        return Err(match (search.matches, search.closest) {
            (0, Some(why)) => format!(
                "{UNSTATED_DATUM}, and measured from neither the outer nor the inner faces does \
                 it match the original; closest candidate: {why}"
            ),
            (0, None) => format!(
                "{UNSTATED_DATUM}, and measured from neither the outer nor the inner faces does \
                 it match the original"
            ),
            _ => format!(
                "{UNSTATED_DATUM}, and the original matches the outer and the inner faces equally"
            ),
        });
    };
    let mapped = trial.admit(ctx, history, report, measure, 2, search.matches);
    // The height datum is not a selection, so the feature has no `inferred` object.
    ctx.inferred = None;
    let faces = if index == 0 { "outer" } else { "inner" };
    report.push_coded(
        Severity::Degraded,
        describe(feature),
        "history/flange-datum-inferred",
        format!(
            "The source doesn't state where the flange height is measured from; Dutchman \
             measured it from the {faces} faces after comparing both with the original shape"
        ),
    );
    Ok(mapped)
}

/// Why a candidate whose body measures match is still not the source's shape.
fn surface_difference(deviation: crate::verify::Deviation) -> String {
    let faces = match deviation.faces {
        Some((got, want)) => format!("; face count is {got}, the source’s {want}"),
        None => String::new(),
    };
    format!(
        "the candidate surface differs by {:.6} mm over a {:.6} mm body{faces}",
        deviation.max, deviation.size
    )
}

fn circular_start(
    feature: &Value,
    ctx: &mut Context,
    report: &mut Report,
    history: &mut History,
    params: &[Value],
    check: &mut Check<'_>,
) -> Option<Result<Mapped, String>> {
    let candidates = super::faces::circular_start_candidates(feature, ctx)?;
    let mut trials = Vec::new();
    let chosen = choose_extent_candidate(candidates.len(), MEASURE_BUDGET, |index, remaining| {
        let candidate = candidates.get(index)?;
        let mut failure = None;
        let trial = Trial::map(candidate, None, ctx, history, params, &mut failure);
        let fit = trial.as_ref().map(|trial| {
            if remaining.is_zero() {
                Fit::Unknown
            } else {
                check.extent_fit(&trial.prefix, remaining)
            }
        });
        trials.push(trial);
        fit
    })?;
    let index = match chosen {
        Ok(index) => index,
        Err(why) => return Some(Err(why)),
    };
    let trial = trials.get_mut(index)?.take()?;
    *ctx = trial.ctx;
    history.features = trial.preceding;
    report.append(trial.notes);
    if index != 0 {
        ctx.measured = Some("starting face");
        report.push_coded(
            Severity::Degraded,
            describe(feature),
            "history/extent-face-inferred",
            format!("The decoded starting face disagrees with the source checkpoint; Dutchman inferred a unique planar starting face from {} candidates by comparing every replayed body and its surfaces with the source", candidates.len()),
        );
    }
    Some(Ok(Mapped::Feature(trial.mapped)))
}

fn choose_extent_candidate(
    count: usize,
    budget: Duration,
    mut measure: impl FnMut(usize, Duration) -> Option<Fit>,
) -> Option<Result<usize, String>> {
    let work = Budget::new(EXTENT_PLANES, "circular starting face inference");
    let mut winner = None;
    let mut matches = 0usize;
    for index in 0..count {
        if let Err(why) = work.charge() {
            return Some(Err(why));
        }
        let remaining = budget;
        let fit = match measure(index, remaining) {
            None if index == 0 => return None,
            None => return Some(Err("its circular starting face could not be inferred: a candidate input plane could not be mapped".to_owned())),
            Some(Fit::Matches(measure)) if !measure.deviation.is_some_and(|d| d.max.is_finite() && d.size.is_finite() && d.faces.is_some_and(|(a,b)| a > 0 && b > 0) && d.within()) => Fit::Unknown,
            Some(fit) => fit,
        };
        match fit {
            Fit::Exhausted(why) => return Some(Err(why)),
            Fit::Unknown if index == 0 => return None,
            Fit::Unknown => return Some(Err("its circular starting face could not be inferred: a candidate input plane could not be measured, so no match is shown to be unique".to_owned())),
            Fit::Matches(_) if index == 0 => return Some(Ok(0)),
            Fit::Matches(_) => { matches += 1; winner = Some(index); }
            Fit::Differs(_) if index == 0 && count > EXTENT_PLANES => {
                return Some(Err("inferring a circular starting face from more than eight input planes is not supported yet".to_owned()));
            }
            Fit::Differs(_) => {}
        }
    }
    if matches != 1 {
        return Some(Err(if matches == 0 {
            "its circular starting face could not be inferred: no candidate input plane matches the source checkpoint"
        } else {
            "its circular starting face could not be inferred: several candidate input planes match the source checkpoint"
        }.to_owned()));
    }
    Some(Ok(winner?))
}

/// The source id of the body `feature` makes, where the source doesn't say which one that is: the
/// state before the step can be missing, and the one after it can list the bodies of other parts
/// as well. When the part holds one body right after the step and the
/// replay up to it makes exactly that one, in the same place and as large, it is the step's.
/// Asked only for a new body that a later step picks and nothing names.
pub(super) fn made_alone(
    feature: &Value,
    ctx: &Context,
    history: &History,
    params: &[Value],
    check: &mut Check<'_>,
) -> Option<String> {
    let operation = super::operation(feature);
    let id = feature.get("id").and_then(Value::as_str)?;
    if super::operation_kind(feature) != Some("extrude")
        || operation.get("op").and_then(Value::as_str) != Some("new_body")
        || feature
            .get("outputs")
            .and_then(Value::as_array)
            .is_some_and(|outputs| !outputs.is_empty())
    {
        return None;
    }
    // The bodies the state after the step lists, where it gives none of them to the step.
    let mut states: Vec<Vec<&str>> = Vec::new();
    for state in ctx.arena("feature_result_topologies") {
        if state.get("output_of").and_then(Value::as_str) != Some(id) {
            continue;
        }
        let own = super::extrude::own_bodies(state).unwrap_or_default();
        // One names the body already. Several say that the step made more than the one shown.
        if !own.is_empty() {
            return None;
        }
        let all = state.get("bodies").and_then(Value::as_array);
        states.push(
            all.into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .collect(),
        );
    }
    let (body, shown) = check.shown_alone(id)?;
    if !states.iter().all(|held| held.contains(&body.as_str())) {
        return None;
    }
    let named = ctx.named_bodies.iter().any(|(known, _)| *known == body)
        || ctx
            .generated_bodies
            .iter()
            .any(|((_, known), _)| *known == body);
    let at = feature.get("ordinal").and_then(Value::as_u64)?;
    let picked = ctx.arena("features").iter().any(|row| {
        row.get("ordinal")
            .and_then(Value::as_u64)
            .is_some_and(|later| later > at)
            && super::operation(row)
                .pointer("/targets/value/bodies")
                .and_then(Value::as_array)
                .is_some_and(|bodies| bodies.iter().any(|picked| picked.as_str() == Some(&body)))
    });
    if named || !picked {
        return None;
    }
    let trial = Trial::map(feature, None, ctx, history, params, &mut None)?;
    matches!(check.state_fit(&trial.prefix, &[shown]), Fit::Matches(_)).then_some(body)
}

/// One candidate mapped on a copy of the mapping state, with the history it would end.
struct Trial<'a> {
    ctx: Context<'a>,
    notes: Report,
    preceding: Vec<Value>,
    mapped: Value,
    prefix: History,
}

impl<'a> Trial<'a> {
    fn map(
        candidate: &Value,
        targets: Option<&Vec<String>>,
        ctx: &Context<'a>,
        history: &History,
        params: &[Value],
        mapping_failure: &mut Option<String>,
    ) -> Option<Self> {
        let mut trial = ctx.clone();
        trial.profile_exact = false;
        let mut notes = Report::default();
        let mut preceding = history.features.clone();
        let mut mapped = match map_feature(candidate, &mut trial, &mut notes, &mut preceding) {
            Ok(Mapped::Feature(mapped)) => mapped,
            Err(why) => {
                mapping_failure.get_or_insert(why);
                return None;
            }
            Ok(_) => return None,
        };
        // Target bodies the typed record states win: an inferred scope that names other
        // bodies is not tried, leaving the trial without a scope or the ordinary mapping.
        if let (Some(targets), Some(stored)) = (targets, mapped.get("targets")) {
            if *stored != json!(targets) {
                return None;
            }
        }
        if let (Some(targets), Some(fields)) = (targets, mapped.as_object_mut()) {
            fields.insert("targets".to_owned(), json!(targets));
            // A split extrude must apply both sweeps to the same confirmed scope.
            for extra in &mut trial.extra {
                if extra.get("type").and_then(Value::as_str) == Some("extrude")
                    && matches!(
                        extra.get("operation").and_then(Value::as_str),
                        Some("join" | "cut")
                    )
                {
                    if let Some(fields) = extra.as_object_mut() {
                        fields.insert("targets".to_owned(), json!(targets));
                    }
                }
            }
        }
        let name = trial.unique_name(&mapped, preceding.iter());
        if let Some(fields) = mapped.as_object_mut() {
            fields.insert("name".to_owned(), json!(name));
        }
        let mut prefix = history.clone();
        prefix.features = preceding.clone();
        prefix.features.extend(trial.extra.iter().cloned());
        prefix.features.push(mapped.clone());
        prefix.params = params.to_vec();
        prefix.next_id = trial.next_id;
        prefix.looks = trial.looks.clone();
        prefix.default_bodies = trial.default_bodies.clone();
        super::params::unsigned_dimensions(&mut prefix, &trial);
        prefix.sheet_rules = trial
            .sheet_rules
            .iter()
            .map(super::sheet::SheetRule::value)
            .collect();
        Some(Trial {
            ctx: trial,
            notes,
            preceding,
            mapped,
            prefix,
        })
    }

    /// Keep this candidate: its mapping state becomes the mapping's, and the feature is
    /// reported as inferred.
    fn admit(
        self,
        ctx: &mut Context<'a>,
        history: &mut History,
        report: &mut Report,
        measure: Measure,
        candidates: usize,
        matches: usize,
    ) -> Mapped {
        *ctx = self.ctx;
        ctx.inferred = Some(Inferred {
            selection: InferredSelection::ProfileRegion,
            candidates,
            matches,
            against: measure.against,
            deviation_nm: measure.deviation.and_then(|d| nanometres(d.max)),
        });
        history.features = self.preceding;
        report.append(self.notes);
        Mapped::Feature(self.mapped)
    }
}

/// A distance in whole nanometres, so the report compares equal.
pub(crate) fn nanometres(mm: f64) -> Option<u64> {
    let nm = (mm * 1e6).round();
    // Bounded first, so the conversion cannot saturate.
    (nm.is_finite() && (0.0..1e15).contains(&nm)).then_some(nm as u64)
}

/// Measure every region the pick can name, and keep the only one that matches: within the
/// check's tolerances and, where the solids were compared, the surface distance allowed. Of
/// several, only one with as many faces as the source's solid; otherwise it is a tie.
/// `None` when the feature has no such regions, so the earlier refusal stands. `compared` is set
/// once a region was compared with the source, whatever that found.
#[allow(clippy::too_many_arguments)]
fn measured(
    feature: &Value,
    ctx: &mut Context,
    report: &mut Report,
    history: &mut History,
    params: &[Value],
    final_state: bool,
    check: &mut Check<'_>,
    compared: &mut bool,
) -> Option<Result<Mapped, String>> {
    let stored = stored_body_centers(feature);
    // Before a later step, only the one complete body stored right after this one can prove an
    // unrecorded region's shape: never its center, and never the final body.
    let checkpoint = if final_state {
        None
    } else {
        let states = ctx.states()?;
        let body = states.sole_result(feature.get("id")?.as_str()?)?;
        Some(check.checkpoint(states.topology(&body)?)?)
    };
    let discovery = Budget::new(1, "profile region discovery");
    let features = match discover(&discovery, MEASURE_BUDGET, |_| {
        regions(feature, ctx, history, params, check)
    })? {
        Ok(features) => features,
        Err(why) => return Some(Err(why)),
    };
    let total = features.len();
    let mut found: Vec<(Trial, Measure)> = Vec::new();
    let mut measured = 0usize;
    let mut ruled_out = 0usize;
    let mut unknown = false;
    // The refusal of the candidate that passed the most checks, and how far it got.
    let mut difference: Option<(u8, String)> = None;
    let mut keep = |stage: u8, why: String| {
        if difference.as_ref().is_none_or(|(best, _)| stage >= *best) {
            difference = Some((stage, why));
        }
    };
    let mut mapping_failure = None;
    let work = Budget::new(MAX_CANDIDATES, "profile region inference");
    for candidate in &features {
        if let Err(why) = work.charge() {
            return Some(Err(why));
        }
        let Some(trial) = Trial::map(candidate, None, ctx, history, params, &mut mapping_failure)
        else {
            if checkpoint.is_some() {
                unknown = true;
                break;
            }
            continue;
        };
        let remaining = MEASURE_BUDGET;
        measured += 1;
        let fit = match &checkpoint {
            Some(checkpoint) => check.checkpoint_fit(checkpoint, &trial.prefix, remaining),
            None => check.fit_bounded(&trial.prefix, stored.as_deref(), final_state, remaining),
        };
        *compared |= matches!(fit, Fit::Matches(_) | Fit::Differs(_));
        match fit {
            Fit::Matches(measure) if measure.deviation.is_none_or(|d| d.within()) => {
                found.push((trial, measure));
            }
            Fit::Differs(why) => {
                ruled_out += 1;
                keep(crate::verify::mismatch_stage(&why), why);
            }
            Fit::Matches(measure) => {
                ruled_out += 1;
                if let Some(deviation) = measure.deviation {
                    keep(crate::verify::SURFACE_STAGE, surface_difference(deviation));
                }
            }
            // Nothing measured at all (planning, or no SolidCraft): the earlier refusal stands.
            Fit::Exhausted(why) => return Some(Err(why)),
            Fit::Unknown if measured == 1 && checkpoint.is_none() => return None,
            // One candidate without a measurement already leaves no match provably the only one,
            // so the rest of the step's time is not spent.
            Fit::Unknown => {
                unknown = true;
                break;
            }
        }
    }
    if unknown {
        let left = total.saturating_sub(ruled_out);
        return Some(Err(format!(
            "its profile region could not be inferred: some candidate regions could not be \
             measured in SolidCraft, so no match is shown to be the only one; {left} of {total} \
             candidates remain"
        )));
    }
    let matches = found.len();
    if matches > 1 {
        // Several candidates with the same body measures: only a face count that alone
        // agrees with the source's solid tells them apart.
        found.retain(|(_, measure)| {
            measure
                .deviation
                .and_then(|d| d.faces)
                .is_some_and(|(replayed, source)| replayed == source)
        });
        if found.len() != 1 {
            return Some(Err(format!(
                "its profile region could not be inferred: {matches} of {total} candidate \
                 regions match the source equally"
            )));
        }
    }
    let Some((trial, measure)) = found.pop() else {
        return Some(Err(if measured == 0 {
            mapping_failure.unwrap_or_else(|| UNCONFIRMED.to_owned())
        } else {
            let reason = format!(
                "its profile region could not be inferred: none of {measured} candidate regions \
                 matches the source"
            );
            match difference {
                Some((_, why)) => format!("{reason}; closest candidate: {why}"),
                None => reason,
            }
        }));
    };
    let against = match measure.against {
        InferredAgainst::OriginalShape => "the source's final shape",
        InferredAgainst::StoredBodies => "the bodies the source stores after it",
    };
    let mapped = trial.admit(ctx, history, report, measure, measured, matches);
    ctx.measured = Some("profile region");
    report.push_coded(
        Severity::Degraded,
        describe(feature),
        "history/profile-region-measured",
        format!(
            "Dutchman inferred the profile region by rebuilding {measured} candidate regions in \
             SolidCraft; it is the only one that matches {against}"
        ),
    );
    Some(Ok(mapped))
}

/// Confirm a straight-sided region by its stored end cap, where no region could be compared.
fn cap_confirmed(
    feature: &Value,
    ctx: &mut Context,
    report: &mut Report,
    history: &mut History,
    params: &[Value],
) -> Option<Result<Mapped, String>> {
    if super::operation_kind(feature) != Some("extrude")
        || super::operation(feature).get("op").and_then(Value::as_str) != Some("new_body")
    {
        return None;
    }
    let discovery = Budget::new(1, "profile region discovery");
    let features = match discover(&discovery, MEASURE_BUDGET, |_| {
        regions(feature, ctx, history, params, &mut Unmeasured)
    })? {
        Ok(features) => features,
        Err(why) => return Some(Err(why)),
    };
    let work = Budget::new(MAX_CANDIDATES, "profile cap confirmation");
    // Inspect every discovered candidate before admitting a boundary match. A tie
    // remains a refusal, even when each candidate has the same area.
    let mut exact = Vec::new();
    for candidate in &features {
        if let Err(why) = work.charge() {
            return Some(Err(why));
        }
        if let Some(trial) = Trial::map(candidate, None, ctx, history, params, &mut None) {
            if trial.ctx.profile_exact {
                exact.push(trial);
            }
        }
    }
    if exact.len() > 1 {
        return Some(Err(
            "its inferred profile is ambiguous: several candidate regions match the stored end cap"
                .to_owned(),
        ));
    }
    if let Some(trial) = exact.pop() {
        let mapped = trial.admit(
            ctx,
            history,
            report,
            Measure {
                against: InferredAgainst::OriginalShape,
                deviation: None,
            },
            features.len(),
            1,
        );
        report.push_coded(Severity::Degraded, describe(feature),
            "history/profile-region-inferred",
            "Dutchman inferred the profile region; its straight boundary matches the stored end cap within tolerance");
        return Some(Ok(mapped));
    }
    None
}

/// Discovery costs one proof step; host speed cannot discard a completed answer.
fn discover<T>(
    work: &Budget,
    timeout: Duration,
    inspect: impl FnOnce(Duration) -> Option<Result<T, String>>,
) -> Option<Result<T, String>> {
    if let Err(why) = work.charge() {
        return Some(Err(why));
    }
    inspect(timeout)
}

/// The regions an unresolved native pick can name, as features selecting them: every choice of
/// as many loop regions as the pick has selections (one or two), each set of loops once. A
/// region bounded by every loop (an outline and its holes) is one of them: naming its loops is
/// not the whole-sketch reading tried first. `None` when the feature has no single unresolved
/// sketch pick whose sketch's loops alone bound its regions; the reason when there are more
/// regions than are measured.
fn regions(
    feature: &Value,
    ctx: &Context,
    history: &History,
    params: &[Value],
    check: &mut Check<'_>,
) -> Option<Result<Vec<Value>, String>> {
    let refs = unresolved(feature, ctx)?;
    let [(path, selection)] = refs.as_slice() else {
        return None;
    };
    let sketch = selection.pointer("/value/sketch")?.as_str()?;
    let picks = selection.pointer("/value/selections")?.as_array()?.len();
    if !(1..=2).contains(&picks) {
        return None;
    }
    let row = ctx.row("sketches", sketch)?;
    let entities = profile::sketch_entities(ctx, sketch);
    // A native design pick can retain solved lines without the old reader's
    // profile table. Recover candidate rings locally; never add source evidence
    // to the sketch or bypass the later uniqueness and body-measure checks.
    let recovered = row
        .get("profiles")
        .and_then(Value::as_array)
        .filter(|profiles| profiles.is_empty())
        .and_then(|_| line_rings::recover(&entities));
    let candidate_row = recovered.as_ref().unwrap_or(row);
    let Some(loops) = super::crossing::loop_regions(candidate_row, &entities) else {
        // Other curves divide the source loops. SolidCraft reports centroids, which may
        // select a different region (an annulus and its inner disc share one), so refuse.
        return solidcraft_regions(sketch, ctx, history, params, check);
    };
    let count = loops.len();
    if count <= picks {
        return None;
    }
    let choices = match choices(count, picks) {
        Ok(choices) => choices,
        Err(why) => return Some(Err(why)),
    };
    let mut features = Vec::new();
    let mut seen: Vec<Vec<usize>> = Vec::new();
    for choice in choices {
        // Under even-odd nesting a union of regions is the loops in an odd number of them.
        let mut taken: Vec<usize> = Vec::new();
        for region in choice.iter().filter_map(|&index| loops.get(index)) {
            for &member in region {
                if let Some(at) = taken.iter().position(|&loop_index| loop_index == member) {
                    taken.remove(at);
                } else {
                    taken.push(member);
                }
            }
        }
        taken.sort_unstable();
        // All the loops can bound one region (an outline with its holes), so that choice is
        // measured too. `seen` keeps each set of loops to one candidate.
        if taken.is_empty() || seen.contains(&taken) {
            continue;
        }
        let mut candidate = feature.clone();
        let slot = candidate.pointer_mut(path)?;
        *slot = if let Some(recovered) = &recovered {
            let ids: Option<Vec<&Vec<Value>>> = taken
                .iter()
                .map(|index| recovered.get("profiles")?.get(*index)?.as_array())
                .collect();
            let ids: Vec<_> = ids?
                .into_iter()
                .flatten()
                .filter_map(|edge| edge.get("entity"))
                .collect();
            json!({"kind":"sketch_entities","value":{"sketch":sketch,"entities":ids}})
        } else {
            json!({"kind": "sketch_profiles", "value": {"sketch": sketch, "profiles": taken}})
        };
        seen.push(taken);
        features.push(candidate);
    }
    (!features.is_empty()).then_some(Ok(features))
}

/// Every choice of `picks` (one or two) of `count` regions, or the reason when there are more
/// than are measured.
fn choices(count: usize, picks: usize) -> Result<Vec<Vec<usize>>, String> {
    // Reject before allocating or enumerating a file-controlled number of combinations.
    let total = if picks == 1 {
        Some(count)
    } else {
        count.checked_mul(count.saturating_sub(1)).map(|n| n / 2)
    };
    if total.is_none_or(|total| total > MAX_CANDIDATES) {
        return Err(format!(
            "its profile region could not be inferred: its sketch has more than the \
             {MAX_CANDIDATES} candidate regions measured"
        ));
    }
    let mut choices: Vec<Vec<usize>> = Vec::new();
    if picks == 1 {
        choices.extend((0..count).map(|a| vec![a]));
    } else {
        for a in 0..count {
            for b in a + 1..count {
                choices.push(vec![a, b]);
            }
        }
    }
    Ok(choices)
}

/// The steps mapped so far, ready to replay on their own.
pub(super) fn before(ctx: &Context, history: &History, params: &[Value]) -> History {
    let mut prefix = history.clone();
    prefix.params = params.to_vec();
    prefix.next_id = ctx.next_id;
    prefix.looks = ctx.looks.clone();
    prefix.default_bodies = ctx.default_bodies.clone();
    super::params::unsigned_dimensions(&mut prefix, ctx);
    prefix.sheet_rules = ctx
        .sheet_rules
        .iter()
        .map(super::sheet::SheetRule::value)
        .collect();
    prefix
}

/// Refuse discovery without a proven selection for every region. Do not deduplicate
/// centroid points: equal points need not identify equal regions.
fn solidcraft_regions(
    sketch: &str,
    ctx: &Context,
    history: &History,
    params: &[Value],
    check: &mut Check<'_>,
) -> Option<Result<Vec<Value>, String>> {
    let id = ctx.sketches.get(sketch)?.feature;
    let prefix = before(ctx, history, params);
    let remaining = MEASURE_BUDGET;
    let count = check.regions(&prefix, id, remaining)?;
    Some(Err(format!(
        "its profile region could not be inferred: the sketch has {count} regions without \
         proven interior selections; region centroids do not prove a unique selection"
    )))
}

/// The feature's unresolved sketch picks: each one's JSON pointer and its selection. `None`
/// when it has none, or a pick names no earlier mapped sketch.
fn unresolved(feature: &Value, ctx: &Context) -> Option<Vec<(String, Value)>> {
    fn visit(
        value: &Value,
        path: String,
        depth: usize,
        ctx: &Context,
        refs: &mut Vec<(String, Value)>,
    ) -> Option<()> {
        // The supported loft has at most fifty sections. Do not expand unbounded selections.
        if depth > 32 || refs.len() > 50 {
            return None;
        }
        if value.get("kind").and_then(Value::as_str) == Some("sketch_selection") {
            if profile::profile(Some(value), ctx).is_ok() {
                return Some(());
            }
            let sketch = value.pointer("/value/sketch")?.as_str()?;
            ctx.sketches.get(sketch)?;
            if value.pointer("/value/selections")?.as_array()?.len() > 10_000 {
                return None;
            }
            refs.push((path, value.clone()));
            return Some(());
        }
        match value {
            Value::Object(fields) => {
                for (key, child) in fields {
                    visit(
                        child,
                        format!("{path}/{}", key.replace('~', "~0").replace('/', "~1")),
                        depth + 1,
                        ctx,
                        refs,
                    )?;
                }
            }
            Value::Array(values) => {
                for (index, child) in values.iter().enumerate() {
                    visit(child, format!("{path}/{index}"), depth + 1, ctx, refs)?;
                }
            }
            _ => {}
        }
        Some(())
    }
    let mut refs = Vec::new();
    visit(
        feature.get("definition").unwrap_or(&Value::Null),
        "/definition".to_owned(),
        0,
        ctx,
        &mut refs,
    )?;
    (!refs.is_empty()).then_some(refs)
}

/// CADIR extrudes carry modified body identities in their outputs, but no participant
/// operand. Try those identities as targets only when every one is already named. A join's
/// outputs need not name every consumed input, so even resolved identities require replay
/// against the source state before this candidate can be used. Never interpret native ids.
fn body_scope(feature: &Value, ctx: &Context) -> Option<Vec<String>> {
    if !crate::VersionGate::ScopedBodies.supported(ctx.target_version)
        || super::operation_kind(feature) != Some("extrude")
        || !matches!(
            super::operation(feature).get("op").and_then(Value::as_str),
            Some("join" | "cut" | "intersect")
        )
        || ctx.named_bodies.len() < 2
    {
        return None;
    }
    let mut outputs = feature.get("outputs")?.as_array()?.clone();
    // A checkpoint can expose a newly added body while the name table also
    // identifies modified existing bodies. Neither is the complete target set
    // alone; only a complete source comparison can admit their union.
    if ctx.target_version >= crate::SolidCraftVersion::V0_69_0 {
        if let Some(named) = feature
            .get("id")
            .and_then(Value::as_str)
            .and_then(|id| ctx.states().map(|states| states.named_outputs(id)))
        {
            outputs.extend(named.into_iter().map(Value::String));
            outputs.sort_by(|a, b| a.as_str().cmp(&b.as_str()));
            outputs.dedup();
        }
    }

    if outputs.is_empty() {
        return None;
    }
    // A multi-target join may consume names. CADIR outputs do not establish which name
    // survives each union, so leave those to the ordinary checked mapping.
    if outputs.len() > 1
        && super::operation(feature).get("op").and_then(Value::as_str) == Some("join")
    {
        return None;
    }
    let selection = json!({"kind": "bodies", "value": outputs});
    super::modify::body_names(feature, &selection, ctx).ok()
}

/// The one body a join extrude's output names, when the source stores as many bodies right
/// after it as right before it, so the join consumed none. `None` when either state is not
/// stored, or the join has several outputs.
fn unchanged_join_targets(
    feature: &Value,
    ctx: &Context,
    history: &History,
) -> Option<Vec<String>> {
    if super::operation(feature).get("op").and_then(Value::as_str) != Some("join") {
        return None;
    }
    let targets = body_scope(feature, ctx).filter(|targets| targets.len() == 1)?;
    if let Some((before, after)) = feature
        .get("id")
        .and_then(Value::as_str)
        .and_then(|id| ctx.states()?.body_counts(id))
    {
        return (before > 0 && before == after).then_some(targets);
    }
    let after = stored_body_centers(feature)?;
    let before = history.stored_bodies_at_end()?;
    (after.len() == before.len()).then_some(targets)
}

/// Try the selected neutral curve identities first, then the whole carrier sketch. Native
/// strings are opaque: only exact matches to mapped entity ids can supply curve identities.
/// There are at most two trials, including when a loft has several unresolved sections.
fn candidates(feature: &Value, ctx: &Context) -> Vec<Value> {
    let Some(refs) = unresolved(feature, ctx) else {
        return Vec::new();
    };
    let mut readings = Vec::new();
    for (path, selection) in refs {
        let Some(sketch) = selection.pointer("/value/sketch").and_then(Value::as_str) else {
            return Vec::new();
        };
        let (Some(ids), Some(mapped)) = (
            selection
                .pointer("/value/selections")
                .and_then(Value::as_array),
            ctx.sketches.get(sketch),
        ) else {
            return Vec::new();
        };
        let whole = json!({"kind": "sketch", "value": sketch});
        let selected_ids: Vec<&Value> = ids
            .iter()
            .filter(|id| id.as_str().is_some_and(|id| mapped.curve(id).is_some()))
            .collect();
        let selected = if !selected_ids.is_empty() {
            json!({"kind": "sketch_entities", "value": {"sketch": sketch, "entities": selected_ids}})
        } else {
            whole.clone()
        };
        readings.push((path, selected, whole));
    }
    let mut out = Vec::new();
    for whole in [false, true] {
        let mut candidate = feature.clone();
        for (path, selected, all) in &readings {
            let Some(slot) = candidate.pointer_mut(path) else {
                return Vec::new();
            };
            *slot = if whole { all } else { selected }.clone();
        }
        if !out.contains(&candidate) {
            out.push(candidate);
        }
    }
    out
}

/// Blend edges whose proof failed, inferred when the blend is the last feature that builds
/// geometry: each combination of nearby rebuilt edges ([`super::blend::candidates`]) is
/// written and the complete replay measured against the source's final shape. The one that
/// matches is kept, as for profile regions. `None` keeps the proof's refusal: the blend is not
/// last, or no candidate edges are near enough.
pub(super) fn edges(
    history: &History,
    at: usize,
    source: usize,
    pending: &super::blend::Pending,
    bodies: &crate::verify::ReplayedBodies,
    measure: &mut dyn FnMut(&History, Duration) -> Fit,
) -> Option<Result<(Vec<super::blend::Selection>, Inferred), String>> {
    let last = history
        .features
        .iter()
        .skip(at.saturating_add(1))
        .all(|feature| feature.get("type").and_then(Value::as_str) == Some("sketch"));
    if !last {
        return None;
    }
    let candidates = super::blend::candidates(pending, bodies, MAX_CANDIDATES)?;
    let total = candidates.len();
    let mut found = Vec::new();
    let mut unknown = false;
    let work = Budget::new(MAX_CANDIDATES, "edge selection inference");
    for (index, selections) in candidates.into_iter().enumerate() {
        if let Err(why) = work.charge() {
            return Some(Err(why));
        }
        let mut trial = history.clone();
        if super::split_blend(&mut trial, at, source, selections.clone()).is_err() {
            continue;
        }
        match measure(&trial, MEASURE_BUDGET) {
            Fit::Matches(measure) if measure.deviation.is_none_or(|d| d.within()) => {
                found.push((selections, measure));
            }
            Fit::Matches(_) | Fit::Differs(_) => {}
            Fit::Exhausted(why) => return Some(Err(why)),
            Fit::Unknown if index == 0 => return None,
            Fit::Unknown => unknown = true,
        }
    }
    if unknown {
        return Some(Err(
            "its edges could not be inferred: some candidate edge selections could not be \
             measured in SolidCraft, so no match is shown to be the only one"
                .to_owned(),
        ));
    }
    let matches = found.len();
    if matches > 1 {
        found.retain(|(_, measure)| {
            measure
                .deviation
                .and_then(|d| d.faces)
                .is_some_and(|(replayed, source)| replayed == source)
        });
        if found.len() != 1 {
            return Some(Err(format!(
                "its edges could not be inferred: {matches} of {total} candidate edge \
                 selections match the source equally"
            )));
        }
    }
    let Some((selections, measure)) = found.pop() else {
        return Some(Err(format!(
            "its edges could not be inferred: none of {total} candidate edge selections \
             matches the source"
        )));
    };
    Some(Ok((
        selections,
        Inferred {
            selection: InferredSelection::Edges,
            candidates: total,
            matches,
            against: measure.against,
            deviation_nm: measure.deviation.and_then(|d| nanometres(d.max)),
        },
    )))
}

#[cfg(test)]
mod tests {
    use super::{choices, choose_extent_candidate, discover, Fit, Measure, MAX_CANDIDATES};
    use crate::work::Budget;
    use std::time::Duration;

    #[derive(Default)]
    struct CountingHost(usize);

    impl super::Host for CountingHost {
        fn fit(
            &mut self,
            _: &super::History,
            _: Option<&[crate::verify::StoredBody]>,
            _: bool,
            _: bool,
        ) -> Fit {
            self.0 += 1;
            Fit::Unknown
        }
        fn extent_fit(&mut self, _: &super::History, _: Duration) -> Fit {
            self.0 += 1;
            Fit::Unknown
        }
        fn regions(&mut self, _: &super::History, _: u64, _: Duration) -> Option<usize> {
            self.0 += 1;
            None
        }
    }

    #[test]
    fn principal_plane_histories_request_no_evaluator_work() {
        for count in [1, 10_000] {
            use crate::testing::design;

            // History view rows are derived on read; build the actual design timeline.
            let mut features = vec![design::feature(
                count,
                "Synthetic block",
                serde_json::json!({"kind":"primitive","value":{
                    "shape":{"kind":"box","value":{"size":[
                        {"kind":"literal","value":1.0},
                        {"kind":"literal","value":1.0},
                        {"kind":"literal","value":1.0}]}},
                    "output":{"body":{"kind":"solid"},"boolean":{"kind":"new_body"}},
                    "native_options":{},"source_settings":{}}}),
            )];
            features.extend((0..count)
                .map(|i| {
                    design::feature(
                        i,
                        "Synthetic principal plane",
                        serde_json::json!({"kind":"datum","value":{
                            "element":{"kind":"plane","value":{
                                "inputs":[{"role":{"subject":"whole","relation":{"kind":"coincident"}},
                                    "reference":{"kind":"picks","value":{"at":{"kind":"input"},
                                        "picks":{"kind":"named","value":[{"target":{"kind":"principal",
                                            "value":{"entity":"xy_plane"}}}]}}}}],
                                "after":[],"resolved_in":{}}},
                            "native_options":{},"source_settings":{}}}),
                    )
                })
            );
            let model = design::with_design(crate::testing::cube(), features, vec![], vec![]);
            let mut host = CountingHost::default();
            let mapping = crate::history::map_with_profile_check(
                &model,
                &mut dutchman_core::Report::default(),
                crate::SolidCraftVersion::V0_52_0,
                true,
                &mut host,
                None,
            );
            assert!(
                mapping.result.is_ok(),
                "{:?}",
                mapping.result.as_ref().err()
            );
            assert_eq!(mapping.features.len(), count as usize + 1);
            assert_eq!(
                mapping.features[0].status,
                dutchman_core::FeatureStatus::Mapped
            );
            assert!(mapping
                .features
                .iter()
                .skip(1)
                .all(|feature| feature.status == dutchman_core::FeatureStatus::NotNeeded));
            assert_eq!(host.0, 0);
        }
    }

    fn extent_match() -> Fit {
        Fit::Matches(Measure {
            against: dutchman_core::InferredAgainst::OriginalShape,
            deviation: Some(crate::verify::Deviation {
                max: 0.0,
                size: 1.0,
                faces: Some((6, 6)),
            }),
        })
    }

    #[test]
    fn extent_inference_requires_a_unique_completely_measured_candidate() {
        let fits = [
            Fit::Differs("source differs".to_owned()),
            extent_match(),
            Fit::Differs("source differs".to_owned()),
        ];
        let mut measured = 0;
        let result =
            choose_extent_candidate(fits.len(), Duration::from_secs(1), |index, budget| {
                assert!(!budget.is_zero() && budget <= Duration::from_secs(1));
                measured += 1;
                fits.get(index).cloned()
            });
        assert_eq!(result, Some(Ok(1)));
        assert_eq!(measured, fits.len());
        for last in [extent_match(), Fit::Unknown] {
            let fits = [
                Fit::Differs("source differs".to_owned()),
                extent_match(),
                last,
            ];
            let result = choose_extent_candidate(fits.len(), Duration::from_secs(1), |index, _| {
                fits.get(index).cloned()
            });
            assert!(result.unwrap().is_err());
        }
    }

    #[test]
    fn extent_work_exhaustion_is_repeatable_with_slow_candidates() {
        for delay in [Duration::ZERO, Duration::from_millis(2)] {
            for _ in 0..4 {
                let result = crate::work::with_limit("circular starting face inference", 1, || {
                    choose_extent_candidate(3, Duration::from_secs(1), |index, _| {
                        std::thread::sleep(delay);
                        Some(if index == 0 {
                            Fit::Differs("source differs".to_owned())
                        } else {
                            extent_match()
                        })
                    })
                });
                assert_eq!(result, Some(Err("circular starting face inference exhausted its work budget of 1 proof steps".to_owned())));
            }
        }
    }

    struct RegionHost(Duration);
    impl super::Host for RegionHost {
        fn fit(
            &mut self,
            _: &super::History,
            _: Option<&[crate::verify::StoredBody]>,
            _: bool,
            _: bool,
        ) -> Fit {
            std::thread::sleep(self.0);
            Fit::Differs("synthetic whole-sketch mismatch".to_owned())
        }
        fn fit_bounded(
            &mut self,
            _: &super::History,
            _: Option<&[crate::verify::StoredBody]>,
            _: bool,
            _: Duration,
        ) -> Fit {
            std::thread::sleep(self.0);
            Fit::Matches(Measure {
                against: dutchman_core::InferredAgainst::OriginalShape,
                deviation: None,
            })
        }
    }

    #[test]
    fn region_candidate_work_exhaustion_is_independent_of_host_speed() {
        let mut model = crate::historical_profiles::tests::model();
        // Historical faces have their own mapping path. This budget bounds unresolved
        // sketch picks, so explicitly give the sweep that operand while retaining the
        // synthetic sketch's three loops and preceding base body.
        let mut wire = dutchman_core::ir_wire::to_value(&model.ir).unwrap();
        wire["model"]["features"][2]["definition"]["value"]["value"]["profile"]["value"] = serde_json::json!({"kind": "sketch_selection", "value": {
            "sketch": "synthetic:model:sketch#rings", "selections": ["synthetic pick"]
        }});
        *model.ir = crate::testing::design::legacy::from_value(wire).unwrap();
        for delay in [Duration::ZERO, Duration::from_millis(2)] {
            for _ in 0..4 {
                let mapping = crate::work::with_limit("profile region inference", 0, || {
                    crate::history::map_with_profile_check(
                        &model,
                        &mut dutchman_core::Report::default(),
                        crate::SolidCraftVersion::default(),
                        true,
                        &mut RegionHost(delay),
                        None,
                    )
                });
                let reasons: Vec<_> = mapping
                    .features
                    .iter()
                    .filter_map(|f| f.reason.as_deref())
                    .collect();
                assert!(
                    reasons.iter().any(|why| why.contains(
                        "profile region inference exhausted its work budget of 0 proof steps"
                    )),
                    "{reasons:?}"
                );
            }
        }
    }

    #[test]
    fn extent_inference_preserves_a_confirmed_reference_independent_of_speed() {
        let result = choose_extent_candidate(2, Duration::from_secs(1), |index, _| {
            assert_eq!(index, 0);
            Some(extent_match())
        });
        assert_eq!(result, Some(Ok(0)));
        let result = choose_extent_candidate(9, Duration::from_secs(1), |index, _| {
            assert_eq!(index, 0);
            Some(extent_match())
        });
        assert_eq!(result, Some(Ok(0)));
        let result = choose_extent_candidate(9, Duration::from_secs(1), |index, _| {
            assert_eq!(index, 0);
            Some(Fit::Differs("source differs".to_owned()))
        });
        assert!(result.unwrap().unwrap_err().contains("eight input planes"));
        assert_eq!(
            choose_extent_candidate(2, Duration::from_secs(1), |_, _| Some(Fit::Unknown)),
            None
        );
        let result = choose_extent_candidate(1, Duration::from_millis(1), |_, _| {
            std::thread::sleep(Duration::from_millis(2));
            Some(extent_match())
        });
        assert_eq!(result, Some(Ok(0)));
    }

    #[test]
    fn extent_inference_refuses_incomplete_surface_evidence() {
        for deviation in [
            None,
            Some(crate::verify::Deviation {
                max: 0.0,
                size: 1.0,
                faces: None,
            }),
            Some(crate::verify::Deviation {
                max: 0.0,
                size: 1.0,
                faces: Some((0, 6)),
            }),
            Some(crate::verify::Deviation {
                max: 1.0,
                size: 1.0,
                faces: Some((6, 6)),
            }),
        ] {
            let fits = [
                Fit::Differs("source differs".to_owned()),
                Fit::Matches(Measure {
                    against: dutchman_core::InferredAgainst::OriginalShape,
                    deviation,
                }),
            ];
            let result = choose_extent_candidate(fits.len(), Duration::from_secs(1), |index, _| {
                fits.get(index).cloned()
            });
            assert!(result.unwrap().is_err());
        }
    }

    #[test]
    fn discovery_work_refusal_and_slow_answers_are_repeatable() {
        for delay in [Duration::ZERO, Duration::from_millis(2)] {
            for _ in 0..4 {
                let work = Budget::new(1, "profile region discovery");
                let result = discover(&work, Duration::from_millis(1), |_| {
                    std::thread::sleep(delay);
                    Some(Ok(vec!["candidate"]))
                });
                assert_eq!(result, Some(Ok(vec!["candidate"])));
                let result = discover::<()>(&work, Duration::from_secs(1), |_| {
                    panic!("exhausted discovery started")
                });
                assert_eq!(result, Some(Err(work.reason())));
            }
        }
    }

    #[test]
    fn two_picks_that_take_every_loop_are_a_candidate() {
        use super::{regions, Unmeasured};
        use crate::history::{Context, History};
        use serde_json::{json, Value};

        let circle = |id: &str, u: f64, radius: f64| {
            json!({"id": id, "sketch": "s", "geometry": {"kind": "circle",
                "center": {"u": u, "v": 0.0}, "radius": radius}})
        };
        let model = json!({
            "sketches": [{"id": "s", "profiles": [
                [{"entity": "outline", "reversed": false}],
                [{"entity": "hole", "reversed": false}],
                [{"entity": "other", "reversed": false}],
            ]}],
            "sketch_entities": [
                circle("outline", 0.0, 10.0), circle("hole", 0.0, 4.0), circle("other", 30.0, 3.0),
            ],
        });
        let mut ctx = Context::testing(&model);
        ctx.sketches.insert(
            "s".to_owned(),
            super::super::sketch::Mapped {
                feature: 1,
                normal: [0.0, 0.0, 1.0],
                origin: [0.0, 0.0, 0.0],
                x_dir: [1.0, 0.0, 0.0],
                y_dir: [0.0, 1.0, 0.0],
                point_displacement: 0.0,
                points: Default::default(),
                shapes: Default::default(),
            },
        );
        let feature = json!({"id": "e", "definition": {"kind": "sketch_selection",
            "value": {"sketch": "s", "selections": ["native#1", "native#2"]}}});
        let found = regions(&feature, &ctx, &History::default(), &[], &mut Unmeasured)
            .unwrap()
            .unwrap();
        let taken: Vec<&Value> = found
            .iter()
            .filter_map(|candidate| candidate.pointer("/definition/value/profiles"))
            .collect();
        // The ring with the other circle names every loop; it is measured like the rest.
        assert_eq!(taken, [&json!([0]), &json!([0, 1, 2]), &json!([1, 2])]);
    }

    #[test]
    fn oversized_region_sets_are_refused_before_enumeration() {
        assert_eq!(choices(MAX_CANDIDATES, 1).unwrap().len(), MAX_CANDIDATES);
        assert!(choices(MAX_CANDIDATES + 1, 1).is_err());
        assert_eq!(choices(7, 2).unwrap().len(), 21);
        assert!(choices(8, 2).is_err());
        assert!(choices(usize::MAX, 1).is_err());
        assert!(choices(usize::MAX, 2).is_err());
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]
mod flange_edge_tests {
    use std::collections::BTreeMap;

    use serde_json::{json, Value};

    use super::super::sketch::{Curve, Mapped as Sketch, Shape};
    use super::{map, Check, Fit, Host, Measure};
    use crate::history::{Context, History, Mapped};

    /// Matches the candidates whose edge midpoint and position are listed.
    struct Matching(Vec<(Value, &'static str)>, usize);

    impl Host for Matching {
        fn fit(
            &mut self,
            prefix: &History,
            _: Option<&[crate::verify::StoredBody]>,
            _: bool,
            compare: bool,
        ) -> Fit {
            assert!(compare);
            self.1 += 1;
            let flange = prefix.features.last().unwrap();
            let found = self.0.iter().any(|(edge, position)| {
                flange["edges"] == json!([edge]) && flange["position"] == *position
            });
            if !found {
                return Fit::Differs("synthetic mismatch".to_owned());
            }
            Fit::Matches(Measure {
                against: dutchman_core::InferredAgainst::OriginalShape,
                deviation: None,
            })
        }
    }

    /// A 10 x 20 rectangle on XY with a construction copy of its first side.
    fn sketch() -> Sketch {
        let line = |index: usize, a: usize, b: usize| {
            Shape::Curve(Curve {
                pieces: Vec::new(),
                index,
                id: format!("l{index}"),
                kind: "line",
                start: Some(a),
                end: Some(b),
                center: None,
            })
        };
        let shapes = [
            line(0, 0, 1),
            line(1, 1, 2),
            line(2, 2, 3),
            line(3, 3, 0),
            line(4, 0, 1),
        ];
        Sketch {
            feature: 7,
            normal: [0.0, 0.0, 1.0],
            origin: [0.0, 0.0, 0.0],
            x_dir: [1.0, 0.0, 0.0],
            y_dir: [0.0, 1.0, 0.0],
            point_displacement: 0.0,
            points: [[0.0, 0.0], [10.0, 0.0], [10.0, 20.0], [0.0, 20.0]]
                .into_iter()
                .enumerate()
                .map(|(index, point)| (format!("p{index}"), point))
                .collect(),
            shapes: shapes
                .into_iter()
                .enumerate()
                .map(|(index, shape)| (format!("l{index}"), shape))
                .collect::<BTreeMap<_, _>>(),
        }
    }

    /// Maps the flange on a 2 mm base sheet, with `changes` over its stated operands.
    fn run(
        check: &mut Check<'_>,
        final_state: bool,
        changes: Value,
    ) -> Result<(Value, Option<dutchman_core::Inferred>), String> {
        run_from(None, check, final_state, changes)
    }

    /// [`run`], with the history read from `source`.
    fn run_from(
        source: Option<&dutchman_core::Model>,
        check: &mut Check<'_>,
        final_state: bool,
        changes: Value,
    ) -> Result<(Value, Option<dutchman_core::Inferred>), String> {
        let model = Value::Null;
        let mut ctx = Context::testing(&model);
        ctx.source = source;
        ctx.sketches.insert("s".to_owned(), sketch());
        let rule = ctx.sheet_rule(2.0);
        let curves: Vec<_> = (0..5).map(|i| json!({"construction": i == 4})).collect();
        let mut history = History {
            features: vec![
                json!({"id": 7, "type": "sketch", "sketch": {"curves": curves}}),
                json!({"id": 8, "type": "sheet_base", "sketch": 7, "profiles": {"type": "all"},
                    "rule": rule}),
            ],
            ..History::default()
        };
        let mut operands = json!({
            "edges": {"kind": "unread"},
            "height": {"kind": "distance", "value": 20.0},
            "height_datum": "outer_faces",
            "angle": std::f64::consts::FRAC_PI_2,
            "bend_radius": 1.0,
        });
        for (key, value) in changes.as_object().unwrap() {
            operands[key.as_str()] = value.clone();
        }
        let feature = json!({"id": "flange", "definition": {"kind": "operation", "value": {
            "kind": "sheet_metal_edge_flange", "value": operands}}});
        let mut report = dutchman_core::Report::default();
        match map(
            &feature,
            &mut ctx,
            &mut report,
            &mut history,
            &[],
            final_state,
            check,
        ) {
            Some(Ok(Mapped::Feature(flange))) => Ok((flange, ctx.inferred)),
            Some(Err(why)) => Err(why),
            _ => panic!("such a flange is always inferred or refused"),
        }
    }

    /// Answers each measurement in turn, then differs.
    struct Scripted(Vec<Fit>, usize);

    impl Host for Scripted {
        fn fit(
            &mut self,
            _: &History,
            _: Option<&[crate::verify::StoredBody]>,
            _: bool,
            _: bool,
        ) -> Fit {
            let fit = self.0.get(self.1).cloned();
            self.1 += 1;
            fit.unwrap_or_else(|| Fit::Differs("synthetic mismatch".to_owned()))
        }
    }

    fn measured_match(max: f64, faces: usize) -> Fit {
        Fit::Matches(Measure {
            against: dutchman_core::InferredAgainst::OriginalShape,
            deviation: Some(crate::verify::Deviation {
                max,
                size: 30.0,
                faces: Some((faces, 10)),
            }),
        })
    }

    #[test]
    fn a_creo_flange_no_candidate_matches_says_what_one_whole_edge_cannot_stand_for() {
        const MORE: &str = "several edges, part of an edge, or a corner gap or relief";
        let creo = crate::testing::from_format("creo");
        let why = run_from(Some(&creo), &mut Scripted(Vec::new(), 0), true, json!({})).unwrap_err();
        assert!(why.contains("none of 24 candidate flanges"), "{why}");
        assert!(why.contains(MORE), "{why}");
        // A stated width, and every other format, keep their wording.
        let width = json!({"width": {"kind": "full_edge"}});
        let why = run_from(Some(&creo), &mut Scripted(Vec::new(), 0), true, width).unwrap_err();
        assert!(!why.contains(MORE), "{why}");
        let other = crate::testing::from_format("f3d");
        let why =
            run_from(Some(&other), &mut Scripted(Vec::new(), 0), true, json!({})).unwrap_err();
        assert!(!why.contains(MORE), "{why}");
    }

    #[test]
    fn the_one_matching_edge_and_position_are_kept() {
        let mut host = Matching(vec![(json!([5.0, 20.0, 2.0]), "outside")], 0);
        let inner = json!({"height_datum": "inner_faces"});
        let (flange, inferred) = run(&mut host, true, inner).unwrap();
        assert_eq!(flange["edges"], json!([[5.0, 20.0, 2.0]]));
        assert_eq!(flange["position"], "outside");
        // 20 from the inner faces, on a 2 mm sheet bent square.
        assert_eq!(flange["height"], "22 mm");
        assert_eq!(host.1, 24);
        let inferred = inferred.unwrap();
        assert_eq!((inferred.candidates, inferred.matches), (24, 1));
    }

    #[test]
    fn an_inner_face_height_grows_by_the_tangent_of_half_the_angle() {
        for (angle, height) in [
            (std::f64::consts::FRAC_PI_3, "21.1547005384 mm"),
            (2.0 * std::f64::consts::FRAC_PI_3, "23.4641016151 mm"),
        ] {
            let mut host = Matching(vec![(json!([5.0, 20.0, 2.0]), "outside")], 0);
            let changes = json!({"height_datum": "inner_faces", "angle": angle});
            let (flange, _) = run(&mut host, true, changes).unwrap();
            assert_eq!(flange["height"], height);
        }
    }

    #[test]
    fn a_stated_bend_position_is_the_only_one_tried() {
        let mut host = Matching(vec![(json!([5.0, 20.0, 2.0]), "inside")], 0);
        let changes = json!({"bend_position": "inside"});
        let (flange, inferred) = run(&mut host, true, changes).unwrap();
        assert_eq!(flange["position"], "inside");
        assert_eq!(host.1, 8);
        assert_eq!(inferred.unwrap().candidates, 8);
    }

    #[test]
    fn of_two_matches_the_one_with_the_sources_face_count_is_kept() {
        let mut host = Scripted(
            vec![measured_match(0.001, 12), measured_match(0.001, 10)],
            0,
        );
        let (flange, inferred) = run(&mut host, true, json!({})).unwrap();
        // The second candidate: the first edge, the other bend position.
        assert_eq!(flange["position"], "outside");
        assert_eq!(inferred.unwrap().matches, 2);
    }

    #[test]
    fn a_surface_that_differs_is_no_match_and_says_why() {
        let mut host = Scripted(vec![measured_match(1.0, 10)], 0);
        let why = run(&mut host, true, json!({})).unwrap_err();
        assert!(why.contains("none of 24"), "{why}");
        // The surface check is past the body measures the others failed.
        assert!(why.contains("surface differs by 1.000000 mm"), "{why}");
    }

    #[test]
    fn the_search_ends_at_the_first_candidate_it_cannot_measure() {
        let mut host = Scripted(vec![Fit::Unknown], 0);
        let why = run(&mut host, true, json!({})).unwrap_err();
        assert!(why.contains("could not be compared"), "{why}");
        assert_eq!(host.1, 1);
        let spent = "inference measurement exhausted its work budget of 3 proof steps";
        let mut host = Scripted(vec![Fit::Exhausted(spent.to_owned())], 0);
        assert_eq!(run(&mut host, true, json!({})).unwrap_err(), spent);
        assert_eq!(host.1, 1);
    }

    #[test]
    fn an_operand_that_was_not_read_is_named() {
        for (key, name) in [
            ("height", "flange height"),
            ("angle", "angle"),
            ("bend_radius", "bend radius"),
            ("height_datum", "height datum"),
        ] {
            let mut changes = json!({});
            changes[key] = Value::Null;
            let mut host = Scripted(Vec::new(), 0);
            let why = run(&mut host, true, changes).unwrap_err();
            assert!(why.ends_with(&format!("also not read: {name}")), "{why}");
            assert_eq!(host.1, 0);
        }
    }

    /// Matches the flange written with this height.
    struct Height(&'static str);

    impl Host for Height {
        fn fit(
            &mut self,
            prefix: &History,
            _: Option<&[crate::verify::StoredBody]>,
            _: bool,
            _: bool,
        ) -> Fit {
            if prefix.features.last().unwrap()["height"] != self.0 {
                return Fit::Differs("synthetic mismatch".to_owned());
            }
            Fit::Matches(Measure {
                against: dutchman_core::InferredAgainst::OriginalShape,
                deviation: None,
            })
        }
    }

    /// A flange on a read edge, bent 60 degrees on the 2 mm sheet, with no stated datum.
    fn unstated_datum() -> Value {
        let ends = json!({"start": {"x": 10.0, "y": 20.0, "z": 2.0},
            "end": {"x": 0.0, "y": 20.0, "z": 2.0}});
        json!({
            "edges": {"kind": "stored_edges", "value": [ends]},
            "height_datum": null,
            "angle": std::f64::consts::FRAC_PI_3,
            "bend_position": "inside",
            "width": {"kind": "full_edge"},
        })
    }

    #[test]
    fn an_unstated_height_datum_is_the_one_that_matches_the_original() {
        // 20 from the outer faces, or 20 + 2 tan 30 degrees written from the inner ones.
        for height in ["20 mm", "21.1547005384 mm"] {
            let (flange, inferred) = run(&mut Height(height), true, unstated_datum()).unwrap();
            assert_eq!(flange["height"], height);
            assert!(inferred.is_none());
        }
    }

    #[test]
    fn an_unstated_height_datum_stops_without_one_clear_match() {
        let why = run(&mut Height("19 mm"), true, unstated_datum()).unwrap_err();
        assert!(why.contains("neither the outer nor the inner"), "{why}");
        let mut both = Scripted(
            vec![measured_match(0.001, 10), measured_match(0.001, 10)],
            0,
        );
        let why = run(&mut both, true, unstated_datum()).unwrap_err();
        assert!(why.contains("equally"), "{why}");
        let why = run(&mut Height("20 mm"), false, unstated_datum()).unwrap_err();
        assert!(why.contains("a later step"), "{why}");
        let why = run(&mut super::Unmeasured, true, unstated_datum()).unwrap_err();
        assert!(why.starts_with("the source doesn't state"), "{why}");
        assert!(why.contains("only by comparing"), "{why}");
    }

    #[test]
    fn a_tie_no_match_or_a_later_change_keeps_the_refusal() {
        let both = vec![
            (json!([5.0, 0.0, 2.0]), "inside"),
            (json!([5.0, 20.0, 2.0]), "inside"),
        ];
        let why = run(&mut Matching(both, 0), true, json!({})).unwrap_err();
        assert!(why.contains("2 of 24"), "{why}");
        let why = run(&mut Matching(Vec::new(), 0), true, json!({})).unwrap_err();
        assert!(why.contains("none of 24"), "{why}");
        assert!(why.contains("synthetic mismatch"), "{why}");
        let mut host = Matching(Vec::new(), 0);
        let why = run(&mut host, false, json!({})).unwrap_err();
        assert!(why.contains("a later step"), "{why}");
        assert_eq!(host.1, 0);
        let why = run(&mut super::Unmeasured, true, json!({})).unwrap_err();
        assert!(why.contains("only by comparing"), "{why}");
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::panic)]
mod spatial_profile_tests {
    use serde_json::{json, Value};

    use super::{map, Fit, Host, Measure};
    use crate::history::{spatial, Context, History, Mapped};
    use crate::verify::StoredBody;

    /// A design that shows `shown` after the step and may hold more. The replay is `replayed`.
    struct Partial {
        shown: Option<Vec<StoredBody>>,
        replayed: Vec<StoredBody>,
    }

    impl Host for Partial {
        fn fit(&mut self, _: &History, stored: Option<&[StoredBody]>, _: bool, _: bool) -> Fit {
            // Nothing complete is stored, and the final geometry says nothing before the end.
            assert!(stored.is_none());
            Fit::Unknown
        }

        fn shown(&mut self, feature: &str) -> Option<Vec<StoredBody>> {
            assert_eq!(feature, "step");
            self.shown.clone()
        }

        fn shown_alone(&mut self, feature: &str) -> Option<(String, StoredBody)> {
            match self.shown(feature)?.as_slice() {
                [alone] => Some(("made".to_owned(), *alone)),
                _ => None,
            }
        }

        fn state_fit(&mut self, _: &History, stored: &[StoredBody]) -> Fit {
            if stored != self.replayed {
                return Fit::Differs("synthetic mismatch".to_owned());
            }
            Fit::Matches(Measure {
                against: dutchman_core::InferredAgainst::StoredBodies,
                deviation: None,
            })
        }
    }

    fn body(volume: f64) -> StoredBody {
        StoredBody {
            lengths: Some([5.0, 5.0, volume / 25.0]),
            center: [2.5, 2.5, volume / 50.0],
            exact: true,
            volume: Some(volume),
            faces: Some(6),
        }
    }

    /// An extrude of a closed square of a 3D sketch into a new body.
    fn step() -> Value {
        json!({"id": "step", "ordinal": 1, "definition": {"kind": "operation", "value": {
            "kind": "extrude", "value": {
                "profile": {"kind": "spatial_sketch_profiles",
                    "value": {"sketch": "s", "profiles": [0]}},
                "direction": {"kind": "profile_normal"}, "start": {"kind": "profile_plane"},
                "extent": {"kind": "one_sided", "side": {
                    "termination": {"kind": "blind", "length": 2.0}}},
                "op": "new_body", "solid": true}}}})
    }

    /// Maps that extrude, which a later step follows.
    fn run(shown: Option<Vec<StoredBody>>, replayed: Vec<StoredBody>) -> Result<Value, String> {
        let source = spatial::profile::square(Vec::new());
        let mut ctx = Context::testing(&source);
        ctx.spatial.insert(
            "s".to_owned(),
            spatial::Mapped {
                feature: 1,
                wires: Default::default(),
            },
        );
        let found = map(
            &step(),
            &mut ctx,
            &mut dutchman_core::Report::default(),
            &mut History::default(),
            &[],
            false,
            &mut Partial { shown, replayed },
        );
        match found {
            Some(Ok(Mapped::Feature(extrude))) => Ok(extrude),
            Some(Err(why)) => Err(why),
            _ => panic!("a 3D sketch profile is always confirmed or refused"),
        }
    }

    /// The body proven to be the step's own, and the names of the bodies the step makes then.
    fn alone(
        restate: impl FnOnce(&mut Value, &mut Vec<(String, String)>),
        shown: Option<Vec<StoredBody>>,
        replayed: Vec<StoredBody>,
    ) -> (Option<String>, Option<Vec<String>>) {
        let mut source = spatial::profile::square(Vec::new());
        source["features"] = json!([step(), {"id": "cut", "ordinal": 2,
            "definition": {"kind": "operation", "value": {"kind": "extrude", "value": {
                "op": "cut", "targets": {"kind": "historical",
                    "value": {"state": "input", "bodies": ["made"]}}}}}}]);
        let mut named = Vec::new();
        restate(&mut source, &mut named);
        let feature = source["features"][0].clone();
        let mut ctx = Context::testing(&source);
        ctx.named_bodies = named;
        ctx.spatial.insert(
            "s".to_owned(),
            spatial::Mapped {
                feature: 1,
                wires: Default::default(),
            },
        );
        let mut host = Partial { shown, replayed };
        let body = super::made_alone(&feature, &ctx, &History::default(), &[], &mut host);
        if let Some(body) = &body {
            ctx.made_alone.insert("step".to_owned(), body.clone());
        }
        let names = crate::history::extrude::body_names(&feature, &mut ctx, "new_body");
        if names.is_some() {
            let made = ("step".to_owned(), "made".to_owned());
            assert!(ctx.generated_bodies.iter().any(|(known, _)| *known == made));
        }
        (body, names)
    }

    #[test]
    fn the_one_body_a_part_shows_after_a_step_is_the_one_its_replay_makes() {
        let one = || Some(vec![body(50.0)]);
        let proven = alone(|_, _| (), one(), vec![body(50.0)]);
        assert_eq!(
            proven,
            (Some("made".to_owned()), Some(vec!["Body 1".to_owned()]))
        );
        // Another size, one body more or less, or nothing shown at all.
        for (shown, replayed) in [
            (Some(vec![body(75.0)]), vec![body(50.0)]),
            (one(), vec![body(50.0), body(25.0)]),
            (Some(vec![body(50.0), body(25.0)]), vec![body(50.0)]),
            (None, vec![body(50.0)]),
        ] {
            assert_eq!(alone(|_, _| (), shown, replayed), (None, None));
        }
        // The state after the step lists the bodies of other parts too, or not this body at all.
        let listing = |bodies: Value| {
            move |source: &mut Value, _: &mut Vec<(String, String)>| {
                source["feature_result_topologies"] =
                    json!([{"id": "after", "output_of": "step", "members": [], "bodies": bodies}]);
            }
        };
        let among = listing(json!(["other", "made", "dutchman:omitted-state-bodies"]));
        assert_eq!(alone(among, one(), vec![body(50.0)]), proven);
        let without = listing(json!(["other", "another"]));
        assert_eq!(alone(without, one(), vec![body(50.0)]).0, None);
        // The state gives the step two bodies of its own, though the part shows one.
        let several = |source: &mut Value, _: &mut Vec<(String, String)>| {
            source["feature_result_topologies"] = json!([{"id": "after", "output_of": "step",
                "members": [{"kind": "body", "id": "made"}, {"kind": "body", "id": "second"}],
                "bodies": ["made", "second"]}]);
        };
        assert_eq!(alone(several, one(), vec![body(50.0)]), (None, None));
        // A body that another step already made is not this one's.
        let known = |_: &mut Value, named: &mut Vec<(String, String)>| {
            named.push(("made".to_owned(), "Block".to_owned()));
        };
        assert_eq!(alone(known, one(), vec![body(50.0)]).0, None);
        // Nothing picks the body later, so no measuring is spent on it.
        let unpicked = |source: &mut Value, _: &mut Vec<(String, String)>| {
            source["features"][1]["definition"]["value"]["value"]["targets"]["value"]["bodies"] =
                json!(["other"]);
        };
        assert_eq!(alone(unpicked, one(), vec![body(50.0)]).0, None);
        // A join adds to a body that was there before.
        let join = |source: &mut Value, _: &mut Vec<(String, String)>| {
            source["features"][0]["definition"]["value"]["value"]["op"] = json!("join");
        };
        assert_eq!(alone(join, one(), vec![body(50.0)]).0, None);
    }

    #[test]
    fn a_3d_sketch_profile_is_confirmed_by_the_bodies_a_partial_state_shows() {
        let unconfirmed = "has not been confirmed against the source body";
        let extrude = run(Some(vec![body(50.0)]), vec![body(50.0)]).unwrap();
        assert_eq!(extrude.get("type"), Some(&json!("extrude")));
        // Another size, one body more or less, or nothing shown at all.
        for (shown, replayed) in [
            (Some(vec![body(75.0)]), vec![body(50.0)]),
            (Some(vec![body(50.0)]), vec![body(50.0), body(25.0)]),
            (Some(vec![body(50.0), body(25.0)]), vec![body(50.0)]),
            (None, vec![body(50.0)]),
        ] {
            let why = run(shown, replayed).unwrap_err();
            assert!(why.contains(unconfirmed), "{why}");
        }
    }
}
