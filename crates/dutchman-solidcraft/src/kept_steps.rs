//! Which steps of a history may stay when its finished shape differs from the original and the
//! source stores no body states: only those whose finished bodies were compared.
//!
//! The first step that rests on an assumption is the suspect, but the error may as well lie
//! before it. So the steps before it stay only where the bodies they leave match the original's.
//! A body that a left-out step changes can't be compared: the original holds it only as that
//! later step left it. Its steps are left out too, unless the body already matches one of the
//! original's: then the later step was meant for another body.
//!
//! A replay that makes fewer bodies than the original keeps every step when each body it makes
//! is one of the original's: nothing in the history is wrong about the bodies it has.
//!
//! Where the source stores body states but none of them settles the steps, the last steps are
//! given up one by one ([`Difference`]). That shows which steps can stay, and confirms none.
use super::*;
use crate::verify::finished::{self, Body};
use std::collections::{BTreeMap, BTreeSet};

/// The most steps before the assumed one to replay one by one, to see which bodies each changes.
const STEP_LAUNCHES: usize = 32;

/// The steps to keep.
#[derive(Debug, PartialEq)]
pub(crate) struct Kept {
    /// The source row of the first step that rests on an assumption, which stops the history.
    pub(crate) source: usize,
    /// Why it does.
    pub(crate) why: String,
    /// The earlier rows that are left out as well.
    pub(crate) dropped: BTreeSet<usize>,
    /// The rows that stay, each with a body that was compared.
    pub(crate) compared: history::Confirmed,
}

/// The most evaluations that [`Difference`] takes: the original, the whole history, and each
/// shorter one the check of a partial history tries.
const DIFFERENCE_LAUNCHES: usize = 18;

/// A whole history whose final shape differs from the original, though nothing names the step.
/// Both sides are measured once, for every shorter history that is held against them.
#[derive(Debug)]
pub(crate) struct Difference {
    whole: Vec<Body>,
    original: Vec<Body>,
    work: work::Budget,
}

impl Difference {
    /// `None` when a side can't be measured, or `history` makes more or fewer bodies than the
    /// original: then what it lacks is not known.
    pub(crate) fn measure(
        writer: &SolidCraftWriter,
        model: &Model,
        history: &history::History,
        step: &str,
    ) -> Option<Self> {
        if history.timeline_marker().is_some() {
            return None;
        }
        let work = work::Budget::new(DIFFERENCE_LAUNCHES, "comparison with the finished bodies");
        let sides = {
            let cli = writer.selected_evaluator(&writer.verification).ok()?;
            let cli = evaluator::Counted {
                evaluator: cli.as_ref(),
                work: &work,
            };
            let measure = |live| writer.unnamed_bodies(&cli, model, history, step, live).ok();
            (measure(Live::History)?, measure(Live::Original)?)
        };
        let (whole, original) = sides;
        (whole.len() == original.len()).then_some(Self {
            whole,
            original,
            work,
        })
    }

    /// Whether `history`, the whole one without its last steps, can stay: the steps given up left
    /// each of its bodies as it was, so they only added bodies, and each is a finished one of the
    /// original, no two the same one.
    ///
    /// That confirms no step. A body can stand where its equal twin belongs, and a later step can
    /// have cut away what an earlier one got wrong.
    pub(crate) fn spares(
        &self,
        writer: &SolidCraftWriter,
        model: &Model,
        history: &history::History,
        step: &str,
    ) -> bool {
        let Ok(cli) = writer.selected_evaluator(&writer.verification) else {
            return false;
        };
        let cli = evaluator::Counted {
            evaluator: cli.as_ref(),
            work: &self.work,
        };
        let Ok(left) = writer.unnamed_bodies(&cli, model, history, step, Live::History) else {
            return false;
        };
        !left.is_empty()
            && left
                .iter()
                .all(|body| self.whole.iter().any(|after| body.unchanged(after)))
            && finished::all_match(&left, &self.original).is_ok()
    }
}

/// One earlier step: its source row and the names of the bodies it makes, changes, or uses up.
#[derive(Debug)]
struct Step {
    row: usize,
    touched: BTreeSet<String>,
    /// It took material away from a body until nothing was left. What that body looked like
    /// shows in no finished body.
    erased: bool,
}

type Bodies = BTreeMap<String, Body>;

impl SolidCraftWriter {
    /// The steps before the first assumed one that the original's finished bodies confirm.
    /// `None` where the source stores body states, which locate a difference better. `Err` says
    /// why nothing could be confirmed.
    pub(crate) fn kept_steps(
        &self,
        model: &Model,
        history: &history::History,
        step: &str,
    ) -> Option<Result<Kept, String>> {
        if !history.stored_bodies.is_empty()
            || !history.stored_results.is_empty()
            || !history.stored_states.is_empty()
        {
            return None;
        }
        Some(self.compared_steps(model, history, step))
    }

    fn compared_steps(
        &self,
        model: &Model,
        history: &history::History,
        step: &str,
    ) -> Result<Kept, String> {
        let (source, why) = history
            .first_unconfirmed(&Default::default())
            .ok_or("no step is known to rest on an assumption")?;
        if history.timeline_marker().is_some() {
            return Err("the timeline is rolled back".to_owned());
        }
        let cli = self
            .selected_evaluator(&self.verification)
            .map_err(|why| why.to_string())?;
        // Calls of its own: running out here keeps no step, but costs the other checks nothing.
        let work = work::Budget::calls(self.timeout, "comparison with the finished bodies");
        let cli = evaluator::Counted {
            evaluator: cli.as_ref(),
            work: &work,
        };
        let measure = |history: &history::History, live: Live| {
            self.finished_bodies(&cli, model, history, step, live)
        };

        let before = before(history, source);
        let rows = body_rows(&before);
        if rows.is_empty() {
            return Err("no step before the assumed one makes a body".to_owned());
        }
        let left = named(measure(&before, Live::History)?);
        let whole = named(measure(history, Live::History)?);
        let original = measure(history, Live::Original)?;
        let changed: BTreeSet<String> = left
            .iter()
            .filter(|(name, body)| {
                // A body that is already a finished one was compared, whatever the assumed step
                // does to it here: that step belongs to another body.
                !whole.get(*name).is_some_and(|other| body.unchanged(other))
                    && finished::all_match([*body], &original).is_err()
            })
            .map(|(name, _)| name.clone())
            .collect();
        if changed.len() == left.len() {
            return Err(
                "the assumed step or a later one changes every body the earlier steps leave"
                    .to_owned(),
            );
        }
        let untouched = left.values().filter(|body| !changed.contains(&body.name));
        finished::all_match(untouched, &original)
            .map_err(|why| format!("a body that only the earlier steps make differs too: {why}"))?;

        // Which bodies each earlier step changes, from the replay after it.
        if rows.len() > STEP_LAUNCHES {
            return Err(format!(
                "more than {STEP_LAUNCHES} steps come before the assumed one"
            ));
        }
        let mut steps = Vec::new();
        let mut earlier = Bodies::new();
        for (at, row) in rows.iter().enumerate() {
            let now = if at.saturating_add(1) == rows.len() {
                left.clone()
            } else {
                named(measure(&through_row(&before, *row), Live::History)?)
            };
            steps.push(Step {
                row: *row,
                touched: touched(&earlier, &now),
                erased: earlier.keys().any(|name| !now.contains_key(name)) && !joins(&before, *row),
            });
            earlier = now;
        }
        let compared = comparable(&steps, &left.keys().cloned().collect(), changed);
        if !edits(&before, &compared) {
            return Err(
                "no earlier step changes only bodies that the later steps leave alone".to_owned(),
            );
        }
        let dropped: BTreeSet<usize> = rows
            .into_iter()
            .filter(|row| !compared.contains(row))
            .collect();
        // A kept step can rest on a dropped one. Only the replay without those can tell.
        let mut kept = before;
        kept.drop_rows(&dropped);
        let bodies = measure(&kept, Live::History)?;
        if bodies.is_empty() {
            return Err("the steps to keep leave no body".to_owned());
        }
        finished::all_match(&bodies, &original)
            .map_err(|why| format!("the steps to keep don't rebuild their bodies alone: {why}"))?;
        Ok(Kept {
            source,
            why,
            dropped,
            compared,
        })
    }
}

impl SolidCraftWriter {
    /// The bodies of one side of the history's design, `live`.
    fn finished_bodies(
        &self,
        cli: &(impl SolidCraftEvaluator + ?Sized),
        model: &Model,
        history: &history::History,
        step: &str,
        live: Live,
    ) -> Result<Vec<Body>, String> {
        self.live_bodies(cli, model, history, step, live, live != Live::Original)
    }

    /// [`Self::finished_bodies`], for bodies told apart by their place: nothing says that
    /// SolidCraft gives the copies of a mirror names of their own.
    fn unnamed_bodies(
        &self,
        cli: &(impl SolidCraftEvaluator + ?Sized),
        model: &Model,
        history: &history::History,
        step: &str,
        live: Live,
    ) -> Result<Vec<Body>, String> {
        self.live_bodies(cli, model, history, step, live, false)
    }

    fn live_bodies(
        &self,
        cli: &(impl SolidCraftEvaluator + ?Sized),
        model: &Model,
        history: &history::History,
        step: &str,
        live: Live,
        by_name: bool,
    ) -> Result<Vec<Body>, String> {
        if let Some(why) = self.memory_refusal() {
            return Err(why);
        }
        let design = self
            .history_design(model, history, step, live, false)
            .map_err(unprepared::steps)?;
        let rebuilt = live != Live::Original;
        let label = if rebuilt { "prefix" } else { "original" };
        finished::bodies(cli, self.timeout, label, &design, by_name)
    }

    /// Whether the whole `history` rebuilds only some of the original's bodies, and each of them
    /// rightly: then what to say of the bodies it lacks. That confirms no step, since one of
    /// them may have made nothing where the original has a body. `None` when a
    /// body is no finished one, when a step may have taken a body away that the source didn't
    /// say it takes, and where the source stores body states or a step rests on an assumption:
    /// those have checks of their own.
    pub(crate) fn some_bodies(
        &self,
        model: &Model,
        history: &history::History,
        step: &str,
    ) -> Option<String> {
        if !history.stored_bodies.is_empty()
            || !history.stored_results.is_empty()
            || !history.stored_states.is_empty()
            || !history.unsided.is_empty()
            || history.timeline_marker().is_some()
            || history.first_unconfirmed(&Default::default()).is_some()
            || history.first_unproven_holes(&Default::default()).is_some()
        {
            return None;
        }
        let cli = self.selected_evaluator(&self.verification).ok()?;
        let work = work::Budget::calls(self.timeout, "comparison with the finished bodies");
        let cli = evaluator::Counted {
            evaluator: cli.as_ref(),
            work: &work,
        };
        let measure = |history: &history::History, live: Live| {
            self.finished_bodies(&cli, model, history, step, live).ok()
        };
        let made = measure(history, Live::History)?;
        let original = measure(history, Live::Original)?;
        if made.is_empty() || made.len() >= original.len() {
            return None;
        }
        finished::all_match(&made, &original).ok()?;
        // A body that a step erased is missing from the replay like one the history never made.
        let rows = body_rows(history);
        if rows.len() > STEP_LAUNCHES {
            return None;
        }
        let mut earlier = BTreeSet::new();
        for (at, row) in rows.iter().enumerate() {
            let now = if at.saturating_add(1) == rows.len() {
                named(made.clone())
            } else {
                named(measure(&through_row(history, *row), Live::History)?)
            };
            let now: BTreeSet<String> = now.into_keys().collect();
            if !earlier.is_subset(&now) && !takes_bodies(history, *row) {
                return None;
            }
            earlier = now;
        }
        let missing = original.len().saturating_sub(made.len());
        Some(format!(
            "the history makes {} of the original's {} bodies, each the same as one of them; \
             {} only with the imported final shape",
            made.len(),
            original.len(),
            count(missing, "other body comes", "other bodies come")
        ))
    }
}

fn row_of(history: &history::History, feature: &Value) -> Option<usize> {
    history.sources.get(&feature.get("id")?.as_u64()?).copied()
}

fn is_sketch(feature: &Value) -> bool {
    feature.get("type").and_then(Value::as_str) == Some("sketch")
}

/// `history` as [`history::shorten`] leaves it before `source`: the earlier rows, and every
/// sketch.
fn before(history: &history::History, source: usize) -> history::History {
    let mut before = history.clone();
    before.features.retain(|feature| {
        is_sketch(feature) || row_of(history, feature).is_some_and(|row| row < source)
    });
    before.blends.clear();
    before
}

/// `history` up to the end of source row `row`.
fn through_row(history: &history::History, row: usize) -> history::History {
    let ids: Vec<u64> = history
        .features
        .iter()
        .filter(|feature| !is_sketch(feature) && row_of(history, feature) == Some(row))
        .filter_map(|feature| feature.get("id")?.as_u64())
        .collect();
    through_last(history, &ids).unwrap_or_else(|| history.clone())
}

/// The source rows of `history` that may change a body, in timeline order.
fn body_rows(history: &history::History) -> Vec<usize> {
    let mut rows = Vec::new();
    for feature in history.features.iter().filter(|f| !is_sketch(f)) {
        let Some(row) = row_of(history, feature) else {
            continue;
        };
        let inert = history.growth.get(row) == Some(&history::Growth::Inert);
        if !inert && !rows.contains(&row) {
            rows.push(row);
        }
    }
    rows
}

/// Whether `rows` hold a step that builds or edits a body. An import is the source's own
/// geometry.
fn edits(history: &history::History, rows: &history::Confirmed) -> bool {
    history.features.iter().any(|feature| {
        !is_sketch(feature)
            && feature.get("type").and_then(Value::as_str) != Some("import")
            && row_of(history, feature).is_some_and(|row| rows.contains(&row))
    })
}

/// Whether source row `row` only joins bodies: one it uses up stays visible in the other.
fn joins(history: &history::History, row: usize) -> bool {
    history
        .features
        .iter()
        .filter(|feature| !is_sketch(feature) && row_of(history, feature) == Some(row))
        .all(|feature| feature.get("operation").and_then(Value::as_str) == Some("join"))
}

/// Whether source row `row` is stated to leave fewer bodies: it removes, combines or joins.
fn takes_bodies(history: &history::History, row: usize) -> bool {
    history
        .features
        .iter()
        .filter(|feature| !is_sketch(feature) && row_of(history, feature) == Some(row))
        .all(|feature| {
            matches!(
                feature.get("type").and_then(Value::as_str),
                Some("remove" | "combine")
            ) || feature.get("operation").and_then(Value::as_str) == Some("join")
        })
}

fn named(bodies: Vec<Body>) -> Bodies {
    bodies
        .into_iter()
        .map(|body| (body.name.clone(), body))
        .collect()
}

/// The names of the bodies that differ between two states, or that only one of them holds.
fn touched(before: &Bodies, after: &Bodies) -> BTreeSet<String> {
    before
        .keys()
        .chain(after.keys())
        .filter(|name| match (before.get(*name), after.get(*name)) {
            (Some(a), Some(b)) => !a.unchanged(b),
            _ => true,
        })
        .cloned()
        .collect()
}

/// The rows of the steps whose bodies can all be compared. `left` are the bodies the steps
/// leave, `changed` those of them that a left-out step changes. A step on several bodies ties
/// them together: without it, none of them is what was compared. A step that changes nothing
/// SolidCraft measures was not compared either.
fn comparable(
    steps: &[Step],
    left: &BTreeSet<String>,
    changed: BTreeSet<String>,
) -> history::Confirmed {
    let spread = |mut names: BTreeSet<String>| loop {
        let size = names.len();
        for step in steps {
            if !step.touched.is_disjoint(&names) {
                names.extend(step.touched.iter().cloned());
            }
        }
        if names.len() == size {
            return names;
        }
    };
    let mut out = changed;
    for step in steps.iter().filter(|step| step.erased) {
        out.extend(step.touched.iter().cloned());
    }
    let out = spread(out);
    // A body that is gone counts only through one that is still there.
    let shown = spread(left.difference(&out).cloned().collect());
    steps
        .iter()
        .filter(|step| !step.touched.is_empty() && step.touched.is_subset(&shown))
        .map(|step| step.row)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(names: &[&str]) -> BTreeSet<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    }

    fn step(row: usize, touched: &[&str]) -> Step {
        Step {
            row,
            touched: names(touched),
            erased: false,
        }
    }

    #[test]
    fn a_step_on_a_body_that_changes_later_is_left_out() {
        let steps = [step(0, &["A"]), step(1, &["B"]), step(2, &["A"])];
        let kept = comparable(&steps, &names(&["A", "B"]), names(&["A"]));
        assert_eq!(kept, BTreeSet::from([1]));
    }

    #[test]
    fn a_step_on_two_bodies_ties_them_together() {
        let steps = [step(0, &["A"]), step(1, &["B"]), step(2, &["A", "B"])];
        assert!(comparable(&steps, &names(&["A", "B"]), names(&["A"])).is_empty());
        let kept = comparable(&steps, &names(&["A", "B"]), BTreeSet::new());
        assert_eq!(kept, BTreeSet::from([0, 1, 2]));
    }

    #[test]
    fn a_step_no_finished_body_shows_is_left_out() {
        // One step changes nothing, and one makes a body that a later step deletes.
        let steps = [
            step(0, &["A"]),
            step(1, &[]),
            step(2, &["B"]),
            step(3, &["B"]),
        ];
        let kept = comparable(&steps, &names(&["A"]), BTreeSet::new());
        assert_eq!(kept, BTreeSet::from([0]));
        // A joined body still shows in the other one; one that was cut away doesn't.
        let mut steps = [step(0, &["A"]), step(1, &["B"]), step(2, &["A", "B"])];
        let kept = comparable(&steps, &names(&["A"]), BTreeSet::new());
        assert_eq!(kept, BTreeSet::from([0, 1, 2]));
        steps[2].erased = true;
        assert!(comparable(&steps, &names(&["A"]), BTreeSet::new()).is_empty());
    }
}
