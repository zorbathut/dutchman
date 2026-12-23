//! Deadline-limited checking of an immutable, already constructed archive.
use std::time::Duration;

use dutchman_core::{Check, Report, Severity, StepKind};
use serde_json::{json, Value};

use crate::{SolidCraftWriter, Verification};

// One launch checks up to 64 source features, preserving completed batches if a
// later launch reaches a limit. This is the existing rollback batch bound.
const BATCH: usize = crate::verify::checkpoints::LIMIT;
const MAX_FEATURES: usize = 100_000;

impl SolidCraftWriter {
    pub(crate) fn verify_written(
        &self,
        model: &dutchman_core::Model,
        bytes: &[u8],
        report: &mut Report,
        progress: Option<&dutchman_core::Progress<'_>>,
    ) {
        if crate::parameters_only(model) || crate::empty_assembly(model) {
            return;
        }
        if matches!(self.verification, Verification::Off) {
            return;
        }
        let mut verifier = self.clone();
        verifier.memory_skip = std::sync::Arc::new(std::sync::OnceLock::new());
        if let Some(initial) = self.memory_skip.get() {
            let _ = verifier.memory_skip.set(*initial);
        }
        let available = verifier.selected_evaluator(&verifier.verification);
        if matches!(&available, Err(crate::NoCli::NotFound(_)))
            && verifier.memory_refusal().is_none()
        {
            return;
        }
        let total_features = report.outcome().map_or(0, |outcome| {
            outcome
                .features
                .iter()
                .filter(|feature| !feature.output.ids.is_empty())
                .count()
        });
        let mut features: Vec<Value> = report
            .outcome()
            .into_iter()
            .flat_map(|outcome| &outcome.features)
            .filter(|feature| !feature.output.ids.is_empty())
            .take(MAX_FEATURES)
            .map(|feature| {
                json!({"source_id":feature.source_id,"name":feature.name,
                "output_ids":feature.output.ids,"status":"not_checked"})
            })
            .collect();
        // Sketches and datums build no body, so rolling back to each of them measures nothing of
        // its own. Opening the design replays them all and names one that fails, and a rollback
        // launch would compute the stored body once more only to say the same.
        let builds = report.outcome().is_some_and(|outcome| {
            outcome.features.iter().any(|feature| {
                !feature.output.ids.is_empty()
                    && !matches!(feature.kind.as_str(), "sketch" | "spatial_sketch")
                    && !feature.kind.starts_with("datum")
            })
        });
        let allowance = self.opening_timeout.unwrap_or(self.timeout);
        let started = dutchman_core::time::Instant::now();
        let _checking = progress.map(|p| {
            p.step(
                StepKind::Checking,
                Some("saved design"),
                Some(allowance),
                Some(crate::work::TRANSPORT_STOP),
            )
        });
        let mut step = "saved design".to_owned();
        let result = (|| -> Result<(), String> {
            if let Some(why) = verifier.memory_refusal() {
                return Err(format!("memory limit: {why}"));
            }
            let cli = available.map_err(|why| limit_reason(why.to_string(), started.elapsed()))?;
            if builds && cli.supports_measured_rollbacks() {
                for chunk in features.chunks_mut(BATCH) {
                    step = format!(
                        "checkpoint batch starting at {}",
                        chunk
                            .first()
                            .and_then(|f| f.get("name"))
                            .and_then(Value::as_str)
                            .unwrap_or("checkpoint")
                    );
                    if let Some(why) = verifier.memory_refusal() {
                        return Err(format!("memory limit: {why}"));
                    }
                    let remaining = remaining(allowance, started)?;
                    let mut script = Vec::new();
                    for feature in chunk.iter() {
                        let id = feature
                            .get("output_ids")
                            .and_then(Value::as_array)
                            .and_then(|ids| ids.last())
                            .and_then(Value::as_u64)
                            .ok_or_else(|| "the saved feature has no checkpoint id".to_owned())?;
                        script.push(json!({"command":"timeline.roll_to","params":{"feature":id}}));
                        script
                            .push(json!({"command":"document.inspect","params":{"measure":true}}));
                    }
                    let results = cli
                        .run(bytes, &script, remaining, "saved design checkpoints")
                        .map_err(|why| limit_reason(why, started.elapsed()))?;
                    if results.len() != script.len() {
                        return Err("the evaluator did not return every checkpoint".to_owned());
                    }
                    for (feature, pair) in chunk.iter_mut().zip(results.as_chunks::<2>().0) {
                        for value in pair {
                            accepted(value)?;
                        }
                        if let Some(fields) = feature.as_object_mut() {
                            fields.insert("status".to_owned(), json!("checked"));
                        }
                    }
                }
            }
            if total_features > MAX_FEATURES {
                return Err(format!(
                    "feature work limit reached after {MAX_FEATURES} source features"
                ));
            }
            step = "saved design opening".to_owned();
            if let Some(why) = verifier.memory_refusal() {
                return Err(format!("memory limit: {why}"));
            }
            let result = cli
                .measure(
                    bytes,
                    remaining(allowance, started)?,
                    "saved design opening",
                )
                .map_err(|why| limit_reason(why, started.elapsed()))?;
            accepted(&result)?;
            // Hosts without measured rollbacks can confirm the complete replay only.
            for feature in &mut features {
                if let Some(fields) = feature.as_object_mut() {
                    fields.insert("status".to_owned(), json!("checked"));
                }
            }
            Ok(())
        })();
        let incomplete = result.err().map(|why| format!("Incomplete verification at {step}: {why}; the design was written as built; remaining features were not checked"));
        if let Some(why) = &incomplete {
            report.push_coded(
                Severity::Info,
                "verification",
                "verification/incomplete",
                why,
            );
            if let Some(outcome) = report.outcome_mut() {
                outcome.check = match &outcome.check {
                    Check::Partial(previous) => Check::Partial(format!("{previous}; {why}")),
                    Check::Flattened(previous) => Check::Flattened(format!("{previous}; {why}")),
                    Check::Differs(previous) => Check::Differs(format!("{previous}; {why}")),
                    _ => Check::Unverified(why.clone()),
                };
            }
        }
        let checked = features
            .iter()
            .filter(|feature| feature.get("status").and_then(Value::as_str) == Some("checked"))
            .count();
        report.record_verification_checks(
            json!({"subject":"saved design", "kind":"saved_design_replay",
            "status":if incomplete.is_some() {"incomplete"} else {"complete"},
            "step":step,"reason":incomplete,"checked":checked,"not_checked":total_features.saturating_sub(checked),"features":features}),
        );
    }
}

fn remaining(
    allowance: Duration,
    started: dutchman_core::time::Instant,
) -> Result<Duration, String> {
    allowance
        .checked_sub(started.elapsed())
        .filter(|time| !time.is_zero())
        .ok_or_else(|| limit_reason(crate::evaluator::ran_out(allowance), started.elapsed()))
}

/// `why`, with the limit that stopped the check `elapsed` after it started.
fn limit_reason(why: String, elapsed: Duration) -> String {
    if why.to_ascii_lowercase().contains("memory") {
        format!("memory limit: {why}")
    } else if crate::evaluator::out_of_time(&why) {
        format!(
            "time limit: {}",
            crate::evaluator::whole_check(why, elapsed)
        )
    } else {
        why
    }
}

fn accepted(value: &Value) -> Result<(), String> {
    for key in ["error", "evaluation_failed"] {
        if let Some(why) = value.get(key).filter(|v| !v.is_null()) {
            return Err(format!("the evaluator could not complete the check: {why}"));
        }
    }
    if value.get("ok").and_then(Value::as_bool) == Some(false) {
        return Err("the evaluator refused the checkpoint".to_owned());
    }
    for row in value
        .get("timeline")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        if row.get("rolled_back").and_then(Value::as_bool) == Some(true)
            || row.get("suppressed").and_then(Value::as_bool) == Some(true)
        {
            continue;
        }
        if let Some(error) = row
            .get("error")
            .and_then(Value::as_str)
            .filter(|why| !why.is_empty())
        {
            return Err(format!(
                "feature {} did not replay: {error}",
                row.get("name").and_then(Value::as_str).unwrap_or("unnamed")
            ));
        }
    }
    Ok(())
}
