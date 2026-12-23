//! Which profiles of a sketch an extrude takes, when its source names only the sketch.
//!
//! Such a step is written with every profile first. Only when SolidCraft's check rejects that
//! are the other readings rebuilt, each with a mapping state and a report of its own, and
//! compared with the bodies the source stores right after the step, or with its final bodies
//! when no later step changes them. One solid has to match, and every trial has to be measured;
//! anything else keeps the refusal the check gave.

use std::time::Duration;

use dutchman_core::time::Instant;
use serde_json::{json, Value};

use super::super::{cap, crossing, describe, operation, operation_kind, profile};
use super::super::{Context, History, Mapped};
use super::{nanometres, Check, Fit, Measure, Trial};
use crate::verify::StoredBody;
use dutchman_core::{Inferred, InferredAgainst, InferredSelection, Report, Severity};

/// Trials of one step, at most. Each costs one SolidCraft replay of the history up to it.
pub(crate) const MAX_TRIALS: usize = 32;

/// The time all of one design's profile measurements and the rebuilds between them share,
/// counted from the first of them. Without it the trials of each step, and the steps, would
/// only be bounded one by one.
#[derive(Debug)]
pub(crate) struct Clock {
    pub(crate) budget: Duration,
    since: Option<Instant>,
}

impl Default for Clock {
    fn default() -> Self {
        Self {
            budget: super::MEASURE_BUDGET,
            since: None,
        }
    }
}

impl Clock {
    /// The time left, starting the clock when this is the first call.
    pub(crate) fn left(&mut self) -> Duration {
        let since = *self.since.get_or_insert_with(Instant::now);
        self.budget.saturating_sub(since.elapsed())
    }
}

/// What to do with an extrude whose whole sketch the check has rejected.
#[derive(Clone, Debug)]
pub(crate) enum Retry {
    /// Measure its candidates. The history before the step, as the rejected pass proved it:
    /// its fillets and chamfers hold their edges, which mapping alone cannot find.
    Measure(Box<History>),
    /// An earlier pass measured them; take the same profiles again.
    Taken(Choice),
}

/// The profiles measurement found for one extrude.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Choice {
    candidate: Candidate,
    /// How many profiles the sketch has.
    of: usize,
    inferred: Inferred,
}

/// One reading of the sketch.
#[derive(Clone, Debug, PartialEq)]
struct Candidate {
    /// The source loops it takes, or `None` for the whole sketch as the source names it.
    loops: Option<Vec<usize>>,
    /// How many profiles that is.
    taken: usize,
}

/// What the trials are compared with.
enum Evidence {
    Stored(Vec<StoredBody>),
    Final,
}

/// Maps an extrude the host asks to retry. `None` leaves it to the ordinary mapping, and so to
/// the refusal it had.
pub(super) fn map(
    feature: &Value,
    ctx: &mut Context,
    report: &mut Report,
    history: &mut History,
    params: &[Value],
    final_state: bool,
    check: &mut Check<'_>,
) -> Option<Mapped> {
    let id = feature.get("id")?.as_str()?;
    match check.retry(id)? {
        Retry::Taken(choice) => {
            let sketch = whole_sketch(feature, ctx)?;
            let row = choice.candidate.select(feature, &sketch)?;
            let trial = Trial::map(&row, None, ctx, history, params, &mut None)?;
            Some(keep(trial, choice, feature, &sketch, ctx, history, report))
        }
        Retry::Measure(before) => measure(
            feature,
            ctx,
            report,
            history,
            params,
            final_state,
            check,
            Some(before.as_ref()),
        ),
    }
}

/// Maps the only step that builds geometry, after the area of its end cap showed that it does
/// not take the whole sketch. `None` keeps that refusal.
pub(in crate::history) fn after_mismatch(
    feature: &Value,
    ctx: &mut Context,
    report: &mut Report,
    history: &mut History,
    params: &[Value],
    final_state: bool,
    check: &mut Check<'_>,
) -> Option<Mapped> {
    measure(
        feature,
        ctx,
        report,
        history,
        params,
        final_state,
        check,
        None,
    )
}

#[allow(clippy::too_many_arguments)]
fn measure(
    feature: &Value,
    ctx: &mut Context,
    report: &mut Report,
    history: &mut History,
    params: &[Value],
    final_state: bool,
    check: &mut Check<'_>,
    before: Option<&History>,
) -> Option<Mapped> {
    let id = feature.get("id")?.as_str()?;
    let sketch = whole_sketch(feature, ctx)?;
    let profiles = profiles(ctx, &sketch)?;
    let candidates = candidates(&profiles)?;
    let evidence = match check
        .stored(id)
        .filter(|bodies| !bodies.is_empty() && bodies.iter().all(shaped))
    {
        Some(bodies) => Evidence::Stored(bodies),
        None if final_state => Evidence::Final,
        None => return None,
    };
    let trials = candidates.len();
    let mut matches = 0usize;
    let mut found: Option<(Candidate, Trial, Measure)> = None;
    for candidate in candidates {
        // A trial that there is no time for is one not measured.
        let left = check.sketch_time();
        if left.is_zero() {
            report.push_coded(
                Severity::Info,
                describe(feature),
                crate::evaluator::OUT_OF_TIME,
                format!(
                    "which profiles of its sketch the step takes was not checked: {}",
                    crate::evaluator::ran_out(super::MEASURE_BUDGET)
                ),
            );
            return None;
        }
        let row = candidate.select(feature, &sketch)?;
        let mut failure = None;
        let Some(mut trial) = Trial::map(&row, None, ctx, history, params, &mut failure) else {
            // The source's own end cap rules this one out. Any other refusal measures nothing.
            if failure.is_some_and(|why| why.starts_with(cap::MISMATCH)) {
                continue;
            }
            return None;
        };
        if let Some(before) = before {
            trial.prefix = proven(&trial.prefix, history, before)?;
        }
        let fit = match &evidence {
            Evidence::Stored(bodies) => check.state_fit(&trial.prefix, bodies),
            Evidence::Final => complete(check.extent_fit(&trial.prefix, left)),
        };
        let measure = match fit {
            Fit::Matches(measure) => measure,
            Fit::Differs(_) => continue,
            Fit::Unknown | Fit::Exhausted(_) => return None,
        };
        matches += 1;
        match &found {
            None => found = Some((candidate, trial, measure)),
            // Another list of profiles can make the same solid, as when a cut's profile lies
            // beside the body. Two solids that both match leave the choice open.
            Some((_, kept, _)) => {
                if check.same_solids(&kept.prefix, &trial.prefix) != Some(true) {
                    return None;
                }
            }
        }
    }
    let (candidate, trial, measure) = found?;
    let choice = Choice {
        candidate,
        of: profiles.len(),
        inferred: Inferred {
            selection: InferredSelection::ProfileRegion,
            candidates: trials,
            matches,
            against: measure.against,
            deviation_nm: measure.deviation.and_then(|d| nanometres(d.max)),
        },
    };
    check.chosen(id, choice.clone());
    Some(keep(trial, choice, feature, &sketch, ctx, history, report))
}

/// Makes `trial` the mapping's own state and says which profiles it takes.
fn keep<'a>(
    trial: Trial<'a>,
    choice: Choice,
    feature: &Value,
    sketch: &str,
    ctx: &mut Context<'a>,
    history: &mut History,
    report: &mut Report,
) -> Mapped {
    *ctx = trial.ctx;
    ctx.inferred = Some(choice.inferred);
    ctx.profile_unverified = false;
    ctx.profile_mismatch = false;
    ctx.profiles_measured = true;
    history.features = trial.preceding;
    report.append(trial.notes);
    let name = ctx
        .row("sketches", sketch)
        .and_then(|row| row.get("name"))
        .and_then(Value::as_str)
        .filter(|name| !name.trim().is_empty())
        .map_or_else(
            || "its sketch".to_owned(),
            |name| format!("sketch \"{name}\""),
        );
    let against = match choice.inferred.against {
        InferredAgainst::OriginalShape => "the source's final shape",
        InferredAgainst::StoredBodies => "the bodies the source stores after this step",
    };
    report.push_coded(
        Severity::Info,
        describe(feature),
        "history/sketch-profiles-measured",
        format!(
            "The source names only {name}, not which of its profiles the step takes; Dutchman \
             took {} of {}, the only choice whose solid in SolidCraft matches {against}",
            choice.candidate.taken, choice.of
        ),
    );
    Mapped::Feature(trial.mapped)
}

/// A match with the final bodies counts only with their surfaces compared as well.
fn complete(fit: Fit) -> Fit {
    match fit {
        Fit::Matches(measure) => match measure.deviation {
            Some(deviation) if deviation.within() => Fit::Matches(measure),
            Some(deviation) => Fit::Differs(format!(
                "the candidate surface differs by {:.6} mm",
                deviation.max
            )),
            None => Fit::Unknown,
        },
        fit => fit,
    }
}

/// Whether a stored body is known well enough to tell one profile from another: its place
/// alone, or its box, cannot.
fn shaped(body: &StoredBody) -> bool {
    body.exact && body.lengths.is_some() && body.volume.is_some()
}

/// The sketch of an extrude whose profile is a whole sketch with several loops.
fn whole_sketch(feature: &Value, ctx: &Context) -> Option<String> {
    if operation_kind(feature) != Some("extrude") || !super::super::whole_of_several(feature, ctx) {
        return None;
    }
    profile::planar(operation(feature).get("profile")?)
        .get("value")?
        .as_str()
        .map(str::to_owned)
}

/// The sketch's profiles, each as its outer loop and the holes directly inside it. `None` when
/// its loops touch or cross, so that they alone don't say what its profiles are.
fn profiles(ctx: &Context, sketch: &str) -> Option<Vec<Vec<usize>>> {
    let row = ctx.row("sketches", sketch)?;
    let entities = profile::sketch_entities(ctx, sketch);
    let every: Vec<usize> = (0..profile::profile_count(ctx, sketch)).collect();
    if let Some(nesting) = crossing::nesting(row, &entities, &every) {
        return Some(
            nesting
                .into_iter()
                .map(|(outer, holes)| std::iter::once(outer).chain(holes).collect())
                .collect(),
        );
    }
    // Nothing nests, or no nesting is certain: only the first leaves every loop by itself.
    crossing::loop_regions(row, &entities)
        .filter(|regions| regions.iter().all(|region| region.len() == 1))
}

/// Every profile, each one alone, and all but one. `None` when there is nothing to choose, or
/// when that takes more than [`MAX_TRIALS`].
fn candidates(profiles: &[Vec<usize>]) -> Option<Vec<Candidate>> {
    let count = profiles.len();
    // Of two profiles, all but one is the other one alone.
    let trials = match count {
        0 | 1 => return None,
        2 => 3,
        _ => count.checked_mul(2)?.checked_add(1)?,
    };
    if trials > MAX_TRIALS {
        return None;
    }
    let taking = |wanted: &dyn Fn(usize) -> bool| {
        let taken: Vec<&Vec<usize>> = profiles
            .iter()
            .enumerate()
            .filter(|(index, _)| wanted(*index))
            .map(|(_, loops)| loops)
            .collect();
        let mut loops: Vec<usize> = taken.iter().copied().flatten().copied().collect();
        loops.sort_unstable();
        Candidate {
            loops: Some(loops),
            taken: taken.len(),
        }
    };
    let mut out = vec![Candidate {
        loops: None,
        taken: count,
    }];
    out.extend((0..count).map(|one| taking(&|index| index == one)));
    if count > 2 {
        out.extend((0..count).map(|one| taking(&|index| index != one)));
    }
    Some(out)
}

impl Candidate {
    /// `feature` with this reading in place of the whole sketch.
    fn select(&self, feature: &Value, sketch: &str) -> Option<Value> {
        let mut row = feature.clone();
        let Some(loops) = &self.loops else {
            return Some(row);
        };
        let mut path = match row.pointer("/definition/kind")?.as_str()? {
            "post_process" => "/definition/value/operation/value/profile",
            "operation" => "/definition/value/value/profile",
            _ => return None,
        }
        .to_owned();
        if row.pointer(&path)?.get("kind").and_then(Value::as_str) == Some("planar") {
            path.push_str("/value");
        }
        *row.pointer_mut(&path)? =
            json!({"kind": "sketch_profiles", "value": {"sketch": sketch, "profiles": loops}});
        Some(row)
    }
}

/// `trial` with the features before the step as `before` holds them, whose blends are proven.
/// `mapped` is the same history as mapping alone leaves it. `None` when the two cannot be told
/// apart safely: the trial changed a feature that the proof changed as well, or an id clashes.
fn proven(trial: &History, mapped: &History, before: &History) -> Option<History> {
    let id = |feature: &Value| feature.get("id").and_then(Value::as_u64);
    fn find(features: &[Value], wanted: u64) -> Option<&Value> {
        features
            .iter()
            .find(|feature| feature.get("id").and_then(Value::as_u64) == Some(wanted))
    }
    let mut features = Vec::with_capacity(trial.features.len());
    for feature in &before.features {
        let key = id(feature)?;
        features.push(
            match (find(&trial.features, key), find(&mapped.features, key)) {
                // Untouched by the trial.
                (Some(tried), Some(plain)) if tried == plain => feature.clone(),
                // Touched by the trial alone.
                (Some(tried), Some(plain)) if feature == plain => tried.clone(),
                // Added by the proof: the second half of a blend it split.
                (None, None) => feature.clone(),
                _ => return None,
            },
        );
    }
    for feature in &trial.features {
        let key = id(feature)?;
        if find(&before.features, key).is_none() {
            // A feature the proven history lacks is one of the step's own.
            if find(&mapped.features, key).is_some() {
                return None;
            }
            features.push(feature.clone());
        }
    }
    let mut out = trial.clone();
    out.features = features;
    // The proof numbers the features it adds from here on.
    out.next_id = trial.next_id.max(before.next_id);
    Some(out)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]
    use super::*;

    fn loops(profiles: &[Vec<usize>]) -> Vec<Option<Vec<usize>>> {
        candidates(profiles)
            .unwrap()
            .into_iter()
            .map(|candidate| candidate.loops)
            .collect()
    }

    #[test]
    fn candidates_are_all_each_one_and_all_but_one() {
        // Two profiles: all but one is the other one, so it is not tried twice.
        assert_eq!(
            loops(&[vec![0], vec![1]]),
            [None, Some(vec![0]), Some(vec![1])]
        );
        // The hole of the first profile goes with it.
        assert_eq!(
            loops(&[vec![0, 3], vec![1], vec![2]]),
            [
                None,
                Some(vec![0, 3]),
                Some(vec![1]),
                Some(vec![2]),
                Some(vec![1, 2]),
                Some(vec![0, 2, 3]),
                Some(vec![0, 1, 3]),
            ]
        );
        assert!(candidates(&[vec![0, 1]]).is_none());
        assert!(candidates(&[]).is_none());
    }

    #[test]
    fn more_than_thirty_two_trials_are_not_started() {
        let separate = |count: usize| (0..count).map(|index| vec![index]).collect::<Vec<_>>();
        assert_eq!(candidates(&separate(15)).unwrap().len(), 31);
        assert!(candidates(&separate(16)).is_none());
    }

    #[test]
    fn the_clock_runs_from_the_first_call() {
        let mut clock = Clock::default();
        let first = clock.left();
        assert!(first <= super::super::MEASURE_BUDGET);
        assert!(clock.left() <= first);
        clock.budget = Duration::ZERO;
        assert!(clock.left().is_zero());
    }

    #[test]
    fn only_the_profile_reference_of_a_candidate_changes() {
        let feature = crate::testing::feature(
            1,
            0,
            "Extrude",
            json!({"kind": "extrude", "value": {"op": "cut",
                "profile": {"kind": "planar", "value": {"kind": "sketch", "value": "two"}}}}),
        );
        let whole = Candidate {
            loops: None,
            taken: 2,
        };
        assert_eq!(whole.select(&feature, "two").unwrap(), feature);
        let one = Candidate {
            loops: Some(vec![1]),
            taken: 1,
        };
        let mut expected = feature.clone();
        expected["definition"]["value"]["value"]["profile"]["value"] =
            json!({"kind": "sketch_profiles", "value": {"sketch": "two", "profiles": [1]}});
        assert_eq!(one.select(&feature, "two").unwrap(), expected);
    }

    #[test]
    fn a_trial_keeps_the_edges_an_earlier_pass_proved() {
        let history = |features: Value, next_id: u64| History {
            features: features.as_array().unwrap().clone(),
            next_id,
            ..History::default()
        };
        let sketch = json!({"id": 1, "type": "sketch"});
        let plain = json!({"id": 2, "type": "fillet"});
        let edges = json!({"id": 2, "type": "fillet", "edges": [4]});
        let split = json!({"id": 9, "type": "fillet", "edges": [5]});
        let step = json!({"id": 3, "type": "extrude"});
        let mapped = history(json!([sketch, plain]), 3);
        let before = history(json!([sketch, edges, split]), 10);
        let trial = history(json!([sketch, plain, step]), 4);
        let found = proven(&trial, &mapped, &before).unwrap();
        assert_eq!(found.features, [sketch.clone(), edges, split, step.clone()]);
        assert_eq!(found.next_id, 10);

        // A sketch only the trial changed stays as the trial has it.
        let redrawn = json!({"id": 1, "type": "sketch", "copy": true});
        let trial = history(json!([redrawn, plain, step]), 4);
        assert_eq!(
            proven(&trial, &mapped, &before).unwrap().features[0],
            redrawn
        );
        // A fillet both changed, or an id the proof used too, cannot be merged.
        let moved = json!({"id": 2, "type": "fillet", "radius": 2});
        let trial = history(json!([sketch, moved, step]), 4);
        assert!(proven(&trial, &mapped, &before).is_none());
        let trial = history(json!([sketch, plain, {"id": 9, "type": "extrude"}]), 10);
        assert!(proven(&trial, &mapped, &before).is_none());
    }

    #[test]
    fn a_match_with_the_final_bodies_needs_their_surfaces() {
        let fit = |max: Option<f64>| {
            complete(Fit::Matches(Measure {
                against: InferredAgainst::OriginalShape,
                deviation: max.map(|max| crate::verify::Deviation {
                    max,
                    size: 1.0,
                    faces: Some((6, 6)),
                }),
            }))
        };
        assert!(matches!(fit(Some(0.0)), Fit::Matches(_)));
        assert!(matches!(fit(Some(1.0)), Fit::Differs(_)));
        assert_eq!(fit(None), Fit::Unknown);
    }
}
