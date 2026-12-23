//! Host boundary for evaluating designs. Parsing and proof policy stay in the writer.
use std::time::Duration;

use serde_json::Value;

/// Evaluates isolated SolidCraft design archives without changing the user's open design.
///
/// Results use SolidCraft's existing eval and engine-command JSON schemas, unchanged.
/// `Err` means no answer (for example a timeout); an evaluated refusal is returned as
/// `{"evaluation_failed": "reason"}`, and timeline and body errors remain in the result JSON.
/// Implementations must respect `timeout`, bound output sizes, and isolate concurrent calls.
/// `Duration::MAX` denotes counted construction work with no verification deadline.
/// Finite deadlines are used for report-only verification of the finished archive.
/// `label` identifies the request for diagnostics; it is not a path supplied by the user.
/// Hosts that serialize engine access may use a lock. On wasm calls run serially.
/// Keep the engine version and evaluation options fixed during a conversion: final
/// checks may reuse successful evaluation fields for byte-identical archives.
pub trait SolidCraftEvaluator: std::fmt::Debug + Send + Sync {
    /// Whether ordered timeline rollbacks support `document.inspect` with `measure: true`.
    /// Hosts opt in only when these results describe the bodies at each requested marker.
    fn supports_measured_rollbacks(&self) -> bool {
        false
    }

    /// Open and evaluate the archive, returning the complete eval JSON: bodies with
    /// volume, area and bounding box, and timeline errors and warnings. This combines
    /// inspect.measure with document.inspect, just as CLI eval does.
    fn evaluate(&self, design: &[u8], timeout: Duration, label: &str) -> Result<Value, String>;

    /// Body measurements and timeline diagnostics for verification, without requiring
    /// rendering data or other full-evaluation fields. Hosts may provide a cheaper
    /// measured inspection; the default retains the complete evaluation path.
    fn measure(&self, design: &[u8], timeout: Duration, label: &str) -> Result<Value, String> {
        self.evaluate(design, timeout, label)
    }

    /// Every warning SolidCraft gives for reading the STEP file `step`. A feature of a design
    /// keeps only the first few of them. `None` when the host can't list them.
    fn import_warnings(&self, step: &[u8], timeout: Duration, label: &str) -> Option<Vec<String>> {
        let _ = (step, timeout, label);
        None
    }

    /// Open the archive and execute ordered engine commands, returning one raw result
    /// per command, including failures. The writer requests timeline.roll_to,
    /// document.inspect, model.edges and model.faces, plus inspect.measure for closed
    /// circular edge carriers. State persists within this call
    /// only; each call starts from the supplied archive.
    fn run(
        &self,
        design: &[u8],
        commands: &[Value],
        timeout: Duration,
        label: &str,
    ) -> Result<Vec<Value>, String>;
}

/// The native SolidCraft CLI transport, retaining launch retries, deadlines and memory watch.
#[cfg(not(target_family = "wasm"))]
#[derive(Clone, Debug)]
pub struct CliEvaluator {
    path: std::path::PathBuf,
}

#[cfg(not(target_family = "wasm"))]
impl CliEvaluator {
    /// Use an already selected CLI. Discovery/version checks are owned by the writer.
    pub fn new(path: impl Into<std::path::PathBuf>) -> Self {
        Self { path: path.into() }
    }
    fn cached_version(&self) -> Option<crate::SolidCraftVersion> {
        crate::verify::cached_solidcraft_version(&crate::Verification::With(self.path.clone()))
            .and_then(|line| crate::verify::solidcraft_minor(&line))
            .and_then(|minor| {
                format!("{minor}.0")
                    .parse::<crate::SolidCraftVersion>()
                    .ok()
            })
    }
}

#[cfg(not(target_family = "wasm"))]
impl SolidCraftEvaluator for CliEvaluator {
    fn supports_measured_rollbacks(&self) -> bool {
        self.cached_version()
            .is_some_and(|version| version >= crate::SolidCraftVersion::V0_52_0)
    }

    fn evaluate(&self, design: &[u8], timeout: Duration, label: &str) -> Result<Value, String> {
        let dir = crate::verify::scratch_folder(&self.path)
            .map_err(|err| format!("no scratch folder: {err}"))?;
        crate::verify::evaluate_json(&self.path, timeout, dir.path(), label, design)
    }

    fn measure(&self, design: &[u8], timeout: Duration, label: &str) -> Result<Value, String> {
        if !self
            .cached_version()
            .is_some_and(|version| version >= crate::SolidCraftVersion::V0_53_0)
        {
            return self.evaluate(design, timeout, label);
        }
        measure_within(self, design, timeout, label)
    }

    fn import_warnings(&self, step: &[u8], timeout: Duration, label: &str) -> Option<Vec<String>> {
        let dir = crate::verify::scratch_folder(&self.path).ok()?;
        crate::verify::step_warnings(&self.path, timeout, dir.path(), label, step)
    }

    fn run(
        &self,
        design: &[u8],
        commands: &[Value],
        timeout: Duration,
        label: &str,
    ) -> Result<Vec<Value>, String> {
        let deadline = dutchman_core::time::Instant::now().checked_add(timeout);
        let dir = crate::verify::scratch_folder(&self.path)
            .map_err(|err| format!("no scratch folder: {err}"))?;
        let extension = crate::verify::evaluator_extension(design);
        let input = dir.path().join(format!("history.{extension}"));
        std::fs::write(&input, design).map_err(|err| format!("cannot stage the design: {err}"))?;
        crate::verify::run_script_until(&self.path, deadline, dir.path(), label, &input, commands)
    }
}

/// The part of a check's time that its measured inspection adds to the full evaluation's.
#[cfg(not(target_family = "wasm"))]
const INSPECTION_TIME: Duration = Duration::from_secs(30);

/// Measures `design` with one inspection, and with a full evaluation only when the inspection
/// gave no usable measurement. Both starts share one deadline, so a slow first start may use
/// the time of both, and one that ran out of time is never followed by a second.
#[cfg(not(target_family = "wasm"))]
fn measure_within(
    cli: &(impl SolidCraftEvaluator + ?Sized),
    design: &[u8],
    timeout: Duration,
    label: &str,
) -> Result<Value, String> {
    let started = dutchman_core::time::Instant::now();
    let shared = timeout.saturating_add(timeout.min(INSPECTION_TIME));
    // The time of the whole check, not only what was left for its last start.
    let whole = |why: String| whole_check(why, started.elapsed());
    let command = serde_json::json!({"command":"document.inspect","params":{"measure":true}});
    let measured = match cli.run(design, &[command], shared, label) {
        Err(why) if transport_stop(&why) => return Err(whole(why)),
        result => result.ok(),
    };
    let measured = measured
        .filter(|results| results.len() == 1)
        .and_then(|mut results| results.pop())
        .filter(crate::verify::measured_evaluation);
    if let Some(result) = measured {
        return Ok(result);
    }
    let left = if timeout == Duration::MAX {
        timeout
    } else {
        shared.saturating_sub(started.elapsed())
    };
    if left.is_zero() {
        return Err(ran_out(started.elapsed()));
    }
    cli.evaluate(design, left, label).map_err(whole)
}

// Keep the existing CLI-focused tests calling the shared proof functions.
#[cfg(all(test, not(target_family = "wasm")))]
impl SolidCraftEvaluator for std::path::Path {
    fn evaluate(&self, design: &[u8], timeout: Duration, label: &str) -> Result<Value, String> {
        CliEvaluator::new(self).evaluate(design, timeout, label)
    }

    fn run(
        &self,
        design: &[u8],
        commands: &[Value],
        timeout: Duration,
        label: &str,
    ) -> Result<Vec<Value>, String> {
        CliEvaluator::new(self).run(design, commands, timeout, label)
    }
}

#[cfg(all(test, not(target_family = "wasm")))]
impl SolidCraftEvaluator for std::path::PathBuf {
    fn evaluate(&self, design: &[u8], timeout: Duration, label: &str) -> Result<Value, String> {
        self.as_path().evaluate(design, timeout, label)
    }
    fn run(
        &self,
        design: &[u8],
        commands: &[Value],
        timeout: Duration,
        label: &str,
    ) -> Result<Vec<Value>, String> {
        self.as_path().run(design, commands, timeout, label)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use super::*;
    use serde_json::json;

    #[derive(Debug)]
    struct Host;
    impl SolidCraftEvaluator for Host {
        fn evaluate(&self, _: &[u8], _: Duration, _: &str) -> Result<Value, String> {
            Ok(json!({"evaluation_failed": "host refused the design"}))
        }
        fn run(
            &self,
            _: &[u8],
            commands: &[Value],
            _: Duration,
            _: &str,
        ) -> Result<Vec<Value>, String> {
            commands
                .iter()
                .map(|command| {
                    Ok(match command["command"].as_str().unwrap() {
                        "timeline.roll_to" => json!({}),
                        "document.inspect" => json!({"bodies": [{"name": "Cube"}], "timeline": []}),
                        "model.edges" => json!({"body": "Cube", "edges": [{"name": "a|b",
                    "start": [0, 0, 0], "end": [0, 0, 10], "mid": [0, 0, 5], "length": 10, "index": 0}]}),
                        "model.faces" => json!({"faces": [{"name": "a", "area": 100,
                    "plane_normal": [1, 0, 0], "point": [0, 5, 5]}]}),
                        _ => return Err("unknown command".to_owned()),
                    })
                })
                .collect()
        }
    }

    #[test]
    fn unavailable_circle_measurements_keep_existing_edge_and_face_results() {
        let steps =
            crate::verify::replay_edges(&Host, DEFAULT_TIMEOUT, b"design", &[2, 4], true, true)
                .unwrap();
        for step in steps {
            let step = step.unwrap();
            assert_eq!(step.bodies[0].1[0].length, 10.0);
            assert!(step.bodies[0].1[0].circle.is_none());
            assert_eq!(step.faces[0][0].area, 100.0);
        }
    }

    #[test]
    fn circular_carriers_attach_to_the_requested_replay_steps() {
        #[derive(Debug)]
        struct RoundHost;
        impl SolidCraftEvaluator for RoundHost {
            fn evaluate(
                &self,
                design: &[u8],
                timeout: Duration,
                label: &str,
            ) -> Result<Value, String> {
                Host.evaluate(design, timeout, label)
            }
            fn run(
                &self,
                design: &[u8],
                commands: &[Value],
                timeout: Duration,
                label: &str,
            ) -> Result<Vec<Value>, String> {
                commands.iter().map(|command| {
                    if command["command"] == "inspect.measure" {
                        let length = std::f64::consts::TAU * 5.0;
                        Ok(json!({"items": [{"type": "edge", "round": "circle", "center": [0,0,0],
                            "axis": [0,0,1], "radius": 5, "length_mm": length, "circumference": length}]}))
                    } else {
                        Host.run(design, std::slice::from_ref(command), timeout, label)?
                            .into_iter().next().ok_or_else(|| "missing reply".to_owned())
                    }
                }).collect()
            }
        }
        let steps = crate::verify::replay_edges(
            &RoundHost,
            DEFAULT_TIMEOUT,
            b"design",
            &[2, 4],
            false,
            true,
        )
        .unwrap();
        for step in steps {
            let step = step.unwrap();
            let carrier = step.bodies[0].1[0].circle.as_ref().unwrap();
            assert_eq!(carrier.center, [0.0; 3]);
            assert_eq!(carrier.axis, [0.0, 0.0, 1.0]);
            assert_eq!(carrier.radius, 5.0);
        }
    }

    #[test]
    fn host_command_results_use_the_shared_edge_and_face_parsers() {
        let host: &dyn SolidCraftEvaluator = &Host;
        let steps =
            crate::verify::replay_edges(host, DEFAULT_TIMEOUT, b"design", &[2, 4], true, false)
                .unwrap();
        assert_eq!(steps.len(), 2);
        for step in steps {
            let step = step.unwrap();
            assert_eq!(step.bodies[0].0, "Cube");
            assert_eq!(step.bodies[0].1[0].length, 10.0);
            assert_eq!(step.faces[0][0].normal, Some([1.0, 0.0, 0.0]));
            assert_eq!(step.faces[0][0].area, 100.0);
        }
        assert!(
            matches!(crate::verify::check_import(host, DEFAULT_TIMEOUT, b"design",
            crate::verify::Expected::default()).0, crate::verify::Shown::Unchecked(why) if why.contains("host refused"))
        );
    }

    use crate::DEFAULT_TIMEOUT;
}

/// One inference candidate's counted work, shared across its evaluator calls.
#[derive(Debug)]
pub(crate) struct Budgeted {
    evaluator: std::sync::Arc<dyn SolidCraftEvaluator>,
    work: crate::work::Budget,
    budget: Duration,
    exhausted: std::sync::OnceLock<String>,
}

impl Budgeted {
    pub(crate) fn new(
        evaluator: std::sync::Arc<dyn SolidCraftEvaluator>,
        budget: Duration,
    ) -> Self {
        Self {
            evaluator,
            work: crate::work::Budget::calls(budget, "inference measurement"),
            budget,
            exhausted: std::sync::OnceLock::new(),
        }
    }

    fn remaining(&self, timeout: Duration) -> Result<Duration, String> {
        self.work.charge().inspect_err(|why| {
            let _ = self.exhausted.set(why.clone());
        })?;
        Ok(timeout.min(self.budget))
    }

    pub(crate) fn refusal(&self) -> Option<String> {
        self.exhausted.get().cloned()
    }
}

impl SolidCraftEvaluator for Budgeted {
    fn supports_measured_rollbacks(&self) -> bool {
        self.evaluator.supports_measured_rollbacks()
    }

    fn evaluate(&self, design: &[u8], timeout: Duration, label: &str) -> Result<Value, String> {
        self.evaluator
            .evaluate(design, self.remaining(timeout)?, label)
    }

    fn measure(&self, design: &[u8], timeout: Duration, label: &str) -> Result<Value, String> {
        self.evaluator
            .measure(design, self.remaining(timeout)?, label)
    }

    fn import_warnings(&self, step: &[u8], timeout: Duration, label: &str) -> Option<Vec<String>> {
        self.evaluator
            .import_warnings(step, self.remaining(timeout).ok()?, label)
    }

    fn run(
        &self,
        design: &[u8],
        commands: &[Value],
        timeout: Duration,
        label: &str,
    ) -> Result<Vec<Value>, String> {
        self.evaluator
            .run(design, commands, self.remaining(timeout)?, label)
    }
}

#[cfg(test)]
mod budget_tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    #[derive(Debug, Default)]
    struct Recording(Mutex<Vec<Duration>>, Duration);

    impl SolidCraftEvaluator for Recording {
        fn evaluate(&self, _: &[u8], timeout: Duration, _: &str) -> Result<Value, String> {
            std::thread::sleep(self.1);
            self.0.lock().unwrap().push(timeout);
            Ok(Value::Null)
        }

        fn run(
            &self,
            _: &[u8],
            _: &[Value],
            timeout: Duration,
            _: &str,
        ) -> Result<Vec<Value>, String> {
            std::thread::sleep(self.1);
            self.0.lock().unwrap().push(timeout);
            Ok(Vec::new())
        }
    }

    #[test]
    fn one_original_is_evaluated_once() {
        let host = Arc::new(Recording::default());
        let budget = Duration::from_millis(1500);
        let limited = Arc::new(Budgeted::new(host.clone(), budget));
        let shared = OneOriginal::new(limited.clone());
        for candidate in [b"a", b"b"] {
            shared.measure(candidate, budget, "original").unwrap();
            shared.measure(candidate, budget, "history").unwrap();
        }
        // The original once and each history: a kept answer costs no work.
        assert_eq!(host.0.lock().unwrap().len(), 3);
        assert_eq!(limited.refusal(), None);
    }

    #[test]
    fn engine_calls_share_counted_work_independent_of_delay() {
        for delay in [Duration::ZERO, Duration::from_millis(2)] {
            for _ in 0..4 {
                let host = Arc::new(Recording(Mutex::default(), delay));
                // 1500 ms / fixed 500 ms call cost = exactly three calls.
                let budget = Duration::from_millis(1500);
                let limited = Budgeted::new(host.clone(), budget);
                limited.evaluate(&[], budget, "original").unwrap();
                limited.measure(&[], budget, "measurements").unwrap();
                limited.run(&[], &[], budget, "distance").unwrap();
                let why = "inference measurement exhausted its work budget of 3 proof steps";
                assert_eq!(
                    limited.evaluate(&[], budget, "one too many"),
                    Err(why.to_owned())
                );
                assert_eq!(limited.refusal().as_deref(), Some(why));
                assert_eq!(*host.0.lock().unwrap(), vec![budget; 3]);
            }
        }
    }
}

/// The evaluator of one search whose candidates share an original: the first answer to a
/// measurement labeled `original` answers the later ones, whose archives differ only in the
/// candidate they carry suppressed.
#[derive(Debug)]
pub(crate) struct OneOriginal {
    evaluator: std::sync::Arc<dyn SolidCraftEvaluator>,
    original: std::sync::Mutex<Option<Value>>,
}

impl OneOriginal {
    pub(crate) fn new(evaluator: std::sync::Arc<dyn SolidCraftEvaluator>) -> Self {
        Self {
            evaluator,
            original: std::sync::Mutex::new(None),
        }
    }
}

impl SolidCraftEvaluator for OneOriginal {
    fn supports_measured_rollbacks(&self) -> bool {
        self.evaluator.supports_measured_rollbacks()
    }

    fn evaluate(&self, design: &[u8], timeout: Duration, label: &str) -> Result<Value, String> {
        self.evaluator.evaluate(design, timeout, label)
    }

    fn measure(&self, design: &[u8], timeout: Duration, label: &str) -> Result<Value, String> {
        if label != "original" {
            return self.evaluator.measure(design, timeout, label);
        }
        if let Some(kept) = self.original.lock().ok().and_then(|kept| kept.clone()) {
            return Ok(kept);
        }
        let answer = self.evaluator.measure(design, timeout, label)?;
        if let Ok(mut kept) = self.original.lock() {
            *kept = Some(answer.clone());
        }
        Ok(answer)
    }

    fn run(
        &self,
        design: &[u8],
        commands: &[Value],
        timeout: Duration,
        label: &str,
    ) -> Result<Vec<Value>, String> {
        self.evaluator.run(design, commands, timeout, label)
    }
}

/// One successful plain evaluation, scoped to the final checks of one conversion.
/// Binding the entry to this evaluator instance fixes the binary/version/options;
/// labels and timeout budgets affect diagnostics and waiting, not evaluated geometry.
#[derive(Debug)]
pub(crate) struct Reusing {
    evaluator: std::sync::Arc<dyn SolidCraftEvaluator>,
    last: std::sync::Mutex<Option<([u8; 32], Value)>>,
}

impl Reusing {
    pub(crate) fn new(evaluator: std::sync::Arc<dyn SolidCraftEvaluator>) -> Self {
        Self {
            evaluator,
            last: std::sync::Mutex::new(None),
        }
    }
    fn answer(
        &self,
        design: &[u8],
        timeout: Duration,
        label: &str,
        measured: bool,
    ) -> Result<Value, String> {
        use sha2::{Digest, Sha256};
        let hash: [u8; 32] = Sha256::digest(design).into();
        if let Ok(mut last) = self.last.lock() {
            if let Some((previous, result)) = last.as_ref() {
                if previous == &hash {
                    return Ok(result.clone());
                }
            }
            // Do not keep stale success across a failed evaluation of different bytes.
            *last = None;
        }
        let result = if measured {
            self.evaluator.measure(design, timeout, label)
        } else {
            self.evaluator.evaluate(design, timeout, label)
        }?;
        let failed_feature = result
            .get("timeline")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .any(|row| {
                row.get("error")
                    .and_then(Value::as_str)
                    .is_some_and(|why| !why.is_empty())
            });
        if result.get("evaluation_failed").is_none()
            && !failed_feature
            && crate::verify::reusable_evaluation(&result)
        {
            if let Ok(mut last) = self.last.lock() {
                // Only the body measurements and timeline diagnostics are shared.
                // Each consumer still derives its own check result and report lines.
                let fields = serde_json::json!({
                    "bodies": result.get("bodies"),
                    "timeline": result.get("timeline"),
                });
                *last = Some((hash, fields));
            }
        }
        Ok(result)
    }
}

impl SolidCraftEvaluator for Reusing {
    fn supports_measured_rollbacks(&self) -> bool {
        self.evaluator.supports_measured_rollbacks()
    }

    fn evaluate(&self, design: &[u8], timeout: Duration, label: &str) -> Result<Value, String> {
        self.answer(design, timeout, label, false)
    }

    fn measure(&self, design: &[u8], timeout: Duration, label: &str) -> Result<Value, String> {
        self.answer(design, timeout, label, true)
    }

    fn import_warnings(&self, step: &[u8], timeout: Duration, label: &str) -> Option<Vec<String>> {
        self.evaluator.import_warnings(step, timeout, label)
    }

    fn run(
        &self,
        design: &[u8],
        commands: &[Value],
        timeout: Duration,
        label: &str,
    ) -> Result<Vec<Value>, String> {
        // Engine scripts change state and are never interchangeable with evaluation.
        self.evaluator.run(design, commands, timeout, label)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod reuse_tests {
    use super::*;
    use serde_json::json;
    use std::sync::{Arc, Mutex};

    #[derive(Debug)]
    struct Recording {
        calls: Mutex<Vec<String>>,
        answer: Mutex<Result<Value, String>>,
    }
    impl SolidCraftEvaluator for Recording {
        fn evaluate(&self, _: &[u8], _: Duration, label: &str) -> Result<Value, String> {
            self.calls.lock().unwrap().push(label.to_owned());
            self.answer.lock().unwrap().clone()
        }
        fn run(&self, _: &[u8], _: &[Value], _: Duration, _: &str) -> Result<Vec<Value>, String> {
            self.calls.lock().unwrap().push("run".to_owned());
            Ok(vec![])
        }
    }
    fn host(answer: Result<Value, String>) -> Arc<Recording> {
        Arc::new(Recording {
            calls: Mutex::default(),
            answer: Mutex::new(answer),
        })
    }

    #[test]
    fn hashes_exact_archive_bytes_and_retains_all_measurements_and_warnings() {
        let answer = json!({"bodies":[{"volume_mm3":2.0,"area_mm2":3.0,"bbox":{"min":[0,0,0],"max":[1,1,2]}}],"timeline":[{"name":"Body","warning":"Synthetic warning"}]});
        let host = host(Ok(answer.clone()));
        let reuse = Reusing::new(host.clone());
        assert_eq!(
            reuse
                .evaluate(b"archive A", Duration::from_secs(1), "opening")
                .unwrap(),
            answer
        );
        assert_eq!(
            reuse
                .evaluate(b"archive A", Duration::from_secs(900), "import")
                .unwrap(),
            answer
        );
        assert_eq!(host.calls.lock().unwrap().len(), 1);
        reuse
            .evaluate(b"archive B", Duration::from_secs(1), "opening")
            .unwrap();
        assert_eq!(host.calls.lock().unwrap().len(), 2);
        reuse
            .evaluate(b"archive A", Duration::from_secs(1), "opening")
            .unwrap();
        assert_eq!(host.calls.lock().unwrap().len(), 3);
    }

    #[test]
    fn refusals_and_transport_errors_are_never_reused() {
        for answer in [
            Err("timed out".to_owned()),
            Ok(json!({"timeline": []})),
            Ok(json!({"bodies": [{"volume_mm3": "not a measurement"}], "timeline": []})),
            Ok(json!({"evaluation_failed":"Synthetic refusal"})),
            Ok(json!({"bodies":[],"timeline":[{"name":"Edit","error":"Synthetic failure"}]})),
            Ok(json!({"bodies":[],"timeline":[{"error":"Unnamed failure"}]})),
        ] {
            let host = host(answer);
            let reuse = Reusing::new(host.clone());
            for _ in 0..2 {
                let _ = reuse.evaluate(b"same bytes", Duration::from_secs(1), "opening");
            }
            assert_eq!(host.calls.lock().unwrap().len(), 2);
        }
    }

    #[test]
    fn evaluator_instances_and_conversion_scopes_do_not_share_answers_or_scripts() {
        let first = host(Ok(json!({"bodies":[],"timeline":[]})));
        let second = host(Ok(json!({"bodies":[{"volume_mm3":2}],"timeline":[]})));
        let one = Reusing::new(first.clone());
        let two = Reusing::new(second.clone());
        let timeout = Duration::from_secs(1);
        assert_ne!(
            one.evaluate(b"same", timeout, "opening").unwrap(),
            two.evaluate(b"same", timeout, "opening").unwrap()
        );
        let next_conversion = Reusing::new(first.clone());
        next_conversion
            .evaluate(b"same", timeout, "opening")
            .unwrap();
        assert_eq!(first.calls.lock().unwrap().len(), 2);
        for _ in 0..2 {
            one.run(
                b"same",
                &[json!({"command":"document.inspect"})],
                timeout,
                "script",
            )
            .unwrap();
        }
        assert_eq!(first.calls.lock().unwrap().len(), 4);
        assert_eq!(second.calls.lock().unwrap().len(), 1);
    }
}

fn transport_stop(why: &str) -> bool {
    out_of_time(why) || why.to_ascii_lowercase().contains("low on memory")
}

/// The code of a loss that says what was left unchecked because a time limit ran out.
pub(crate) const OUT_OF_TIME: &str = "verification/out-of-time";

/// How [`ran_out`] starts.
const RAN_OUT: &str = "SolidCraft ran out of time after ";

/// How [`ran_out`] ends.
const RAN_OUT_END: &str = " s; on a faster or less busy computer it may convert";

/// What a step or check says when its time limit ran out after `time`: nothing was shown about
/// the design, neither that it is right nor that it is wrong or not supported.
pub(crate) fn ran_out(time: Duration) -> String {
    format!("{RAN_OUT}{:.0}{RAN_OUT_END}", time.as_secs_f64())
}

/// Whether `why`, from this program or from a host's evaluator, says that a time limit ran out.
pub(crate) fn out_of_time(why: &str) -> bool {
    let text = why.to_ascii_lowercase();
    [
        "ran out of time",
        "timed out",
        "timeout",
        "time limit",
        "time allowed",
    ]
    .iter()
    .any(|said| text.contains(said))
}

/// `why`, or only [`ran_out`] when it says in other words that a time limit ran out: those
/// words can name a file.
pub(crate) fn in_own_words(why: String, time: Duration) -> String {
    let ours = why
        .strip_prefix(RAN_OUT)
        .and_then(|rest| rest.strip_suffix(RAN_OUT_END))
        .is_some_and(|seconds| seconds.bytes().all(|byte| byte.is_ascii_digit()));
    if ours || !out_of_time(&why) {
        why
    } else {
        ran_out(time)
    }
}

/// As [`in_own_words`], where `time` is that of a whole check with several starts.
pub(crate) fn whole_check(why: String, time: Duration) -> String {
    if out_of_time(&why) {
        ran_out(time)
    } else {
        why
    }
}

/// Geometry decisions are counted construction work, not deadline-limited verification.
/// Finishing these requests is necessary to choose the same profiles and repairs on
/// every machine. The separate saved-archive check owns time and memory limits.
#[derive(Debug)]
pub(crate) struct Proof {
    pub(crate) evaluator: std::sync::Arc<dyn SolidCraftEvaluator>,
    pub(crate) failed: std::sync::Arc<std::sync::OnceLock<String>>,
}
impl Proof {
    fn checked<T>(
        &self,
        label: &str,
        run: impl FnOnce() -> Result<T, String>,
    ) -> Result<T, String> {
        if let Some(why) = self.failed.get() {
            return Err(why.clone());
        }
        let started = dutchman_core::time::Instant::now();
        let result =
            crate::verify::construction(run).map_err(|why| in_own_words(why, started.elapsed()));
        if let Err(why) = &result {
            if transport_stop(why) || why.contains("signal: 9") {
                let _ = self.failed.set(format!(
                    "Geometry construction proof stopped at {label}: {why}"
                ));
            }
        }
        result
    }
}
impl SolidCraftEvaluator for Proof {
    fn supports_measured_rollbacks(&self) -> bool {
        self.evaluator.supports_measured_rollbacks()
    }
    fn evaluate(&self, design: &[u8], _: Duration, label: &str) -> Result<Value, String> {
        self.checked(label, || {
            self.evaluator.evaluate(design, Duration::MAX, label)
        })
    }
    fn measure(&self, design: &[u8], _: Duration, label: &str) -> Result<Value, String> {
        self.checked(label, || {
            self.evaluator.measure(design, Duration::MAX, label)
        })
    }
    fn import_warnings(&self, step: &[u8], timeout: Duration, label: &str) -> Option<Vec<String>> {
        self.evaluator.import_warnings(step, timeout, label)
    }
    fn run(
        &self,
        design: &[u8],
        commands: &[Value],
        _: Duration,
        label: &str,
    ) -> Result<Vec<Value>, String> {
        self.checked(label, || {
            self.evaluator.run(design, commands, Duration::MAX, label)
        })
    }
}

/// Counts actual evaluator calls when a proof borrows its host.
#[derive(Debug)]
pub(crate) struct Counted<'a, E: ?Sized> {
    pub(crate) evaluator: &'a E,
    pub(crate) work: &'a crate::work::Budget,
}
impl<E: SolidCraftEvaluator + ?Sized> SolidCraftEvaluator for Counted<'_, E> {
    fn supports_measured_rollbacks(&self) -> bool {
        self.evaluator.supports_measured_rollbacks()
    }
    fn evaluate(&self, design: &[u8], timeout: Duration, label: &str) -> Result<Value, String> {
        self.work.charge()?;
        self.evaluator.evaluate(design, timeout, label)
    }
    fn measure(&self, design: &[u8], timeout: Duration, label: &str) -> Result<Value, String> {
        self.work.charge()?;
        self.evaluator.measure(design, timeout, label)
    }
    fn import_warnings(&self, step: &[u8], timeout: Duration, label: &str) -> Option<Vec<String>> {
        self.work.charge().ok()?;
        self.evaluator.import_warnings(step, timeout, label)
    }
    fn run(
        &self,
        design: &[u8],
        commands: &[Value],
        timeout: Duration,
        label: &str,
    ) -> Result<Vec<Value>, String> {
        self.work.charge()?;
        self.evaluator.run(design, commands, timeout, label)
    }
}

#[cfg(all(test, not(target_family = "wasm")))]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod deadline_tests {
    use super::*;
    use serde_json::json;
    use std::sync::Mutex;

    /// A made-up SolidCraft that records its starts with the time each was given.
    #[derive(Debug)]
    struct Starts {
        seen: Mutex<Vec<(&'static str, Duration)>>,
        /// How long each start takes.
        takes: Duration,
        inspection: Result<Value, String>,
    }

    impl Starts {
        fn new(takes: Duration, inspection: Result<Value, String>) -> Self {
            Self {
                seen: Mutex::default(),
                takes,
                inspection,
            }
        }

        fn start(&self, command: &'static str, given: Duration) -> Result<(), String> {
            self.seen.lock().unwrap().push((command, given));
            std::thread::sleep(self.takes.min(given));
            if self.takes >= given {
                return Err(ran_out(given));
            }
            Ok(())
        }

        fn commands(&self) -> Vec<&'static str> {
            self.seen.lock().unwrap().iter().map(|s| s.0).collect()
        }
    }

    impl SolidCraftEvaluator for Starts {
        fn evaluate(&self, _: &[u8], given: Duration, _: &str) -> Result<Value, String> {
            self.start("eval", given)?;
            Ok(cube())
        }
        fn run(
            &self,
            _: &[u8],
            _: &[Value],
            given: Duration,
            _: &str,
        ) -> Result<Vec<Value>, String> {
            self.start("run", given)?;
            self.inspection.clone().map(|answer| vec![answer])
        }
    }

    fn cube() -> Value {
        json!({"bodies": [{"name": "Cube", "volume_mm3": 1000.0, "area_mm2": 600.0,
            "bbox": {"min": [0, 0, 0], "max": [10, 10, 10]}}], "timeline": []})
    }

    #[test]
    fn a_design_answered_at_once_is_opened_once() {
        let cli = Starts::new(Duration::ZERO, Ok(cube()));
        let answer = measure_within(&cli, b"design", Duration::from_secs(120), "opening");
        assert_eq!(answer, Ok(cube()));
        // The one start may use the time of both.
        let seen = cli.seen.lock().unwrap().clone();
        assert_eq!(seen, [("run", Duration::from_secs(150))]);
    }

    #[test]
    fn a_slow_first_start_leaves_the_second_what_is_left_of_one_deadline() {
        let takes = Duration::from_millis(50);
        let cli = Starts::new(takes, Err("synthetic refusal".to_owned()));
        let answer = measure_within(&cli, b"design", Duration::from_secs(10), "opening");
        assert_eq!(answer, Ok(cube()));
        let seen = cli.seen.lock().unwrap().clone();
        assert_eq!(cli.commands(), ["run", "eval"]);
        assert_eq!(seen[0].1, Duration::from_secs(20));
        assert!(seen[1].1 <= Duration::from_secs(20) - takes, "{seen:?}");
        assert!(seen[1].1 > Duration::from_secs(10), "{seen:?}");
    }

    #[test]
    fn a_first_start_slower_than_its_old_share_still_answers() {
        // Longer than the evaluation's own limit, within that of both starts.
        let cli = Starts::new(Duration::from_millis(600), Ok(cube()));
        let answer = measure_within(&cli, b"design", Duration::from_millis(500), "opening");
        assert_eq!(answer, Ok(cube()));
        assert_eq!(cli.commands(), ["run"]);
    }

    #[test]
    fn a_design_whose_time_ran_out_is_not_opened_again_and_says_so() {
        let cli = Starts::new(Duration::from_secs(60), Ok(cube()));
        let why =
            measure_within(&cli, b"design", Duration::from_millis(20), "opening").unwrap_err();
        assert_eq!(cli.commands(), ["run"]);
        assert!(
            why.starts_with("SolidCraft ran out of time after ")
                && why.ends_with(" s; on a faster or less busy computer it may convert"),
            "{why}"
        );
        assert!(out_of_time(&why) && transport_stop(&why));
    }

    #[test]
    fn work_without_a_deadline_stays_without_one() {
        let cli = Starts::new(Duration::ZERO, Err("synthetic refusal".to_owned()));
        measure_within(&cli, b"design", Duration::MAX, "opening").unwrap();
        let seen = cli.seen.lock().unwrap().clone();
        assert_eq!(seen, [("run", Duration::MAX), ("eval", Duration::MAX)]);
    }

    #[test]
    fn a_host_s_own_words_for_its_time_limit_are_replaced_by_ours() {
        let time = Duration::from_secs(90);
        let said = "cannot read /made-up/folder/a.sc: timed out";
        assert_eq!(in_own_words(said.to_owned(), time), ran_out(time));
        assert_eq!(whole_check(said.to_owned(), time), ran_out(time));
        let led = format!("{} (/made-up/folder/a.sc)", ran_out(time));
        assert_eq!(in_own_words(led, time), ran_out(time));
        // Said once, and never of anything else.
        assert_eq!(in_own_words(ran_out(time), Duration::ZERO), ran_out(time));
        let memory = "the computer was running low on memory";
        assert_eq!(in_own_words(memory.to_owned(), time), memory);
    }
}
