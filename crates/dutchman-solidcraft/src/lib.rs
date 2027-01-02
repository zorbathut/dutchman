//! SolidCraft adapter for Dutchman: writes the neutral model as a `.sc` design.
//!
//! When every feature of the model's history maps onto SolidCraft features, the design is
//! that history, followed by the original geometry as a suppressed import; the history is
//! checked against the original in SolidCraft's own CLI when one is available. A blocked or
//! differing history keeps its editable prefix hidden beside the visible original. Without
//! a body-building prefix, the design is what SolidCraft saves when it imports a
//! STEP file: a design container holding one component, one occurrence of it, and a
//! non-parametric `import` feature whose geometry is STEP text (cadmpeg's restatement of the
//! model). The adapter writes the container itself rather than linking SolidCraft's crates,
//! so it carries none of SolidCraft's kernel or renderer.

mod assembly;
// Advisory comparisons include native CLI snapshots; conversion checks use the evaluator.
mod balls;
mod body_owners;
#[cfg(not(target_family = "wasm"))]
pub mod compare;
mod component_mirrors;
mod container;
mod document;
pub mod drawing;
mod edge_gaps;
mod empty_bodies;
mod evaluator;
mod flexible;
mod linked;
mod linked_copy;
#[cfg(test)]
mod linked_copy_tests;
mod mesh;
mod missing;
mod opening;
mod openscad;
mod output_links;
mod places;
mod work;
mod written_verification;
#[cfg(not(target_family = "wasm"))]
pub use evaluator::CliEvaluator;
pub use evaluator::SolidCraftEvaluator;
#[cfg(not(target_family = "wasm"))]
pub use import_store::ConversionImports;
#[cfg(test)]
mod historical_profiles;
mod history;
#[cfg(not(target_family = "wasm"))]
mod import_store;
mod kept_steps;
mod onshape_rows;
mod placements;
mod preview;
mod repeats;
mod replay;
mod replays;
pub mod saved;
mod shape;
mod source_params;
mod step;
mod tolerances;
pub use tolerances::report as verification_tolerances;
#[cfg(test)]
mod testing;
mod thumbnail;
mod verdicts;
mod verify;
pub use verdicts::{FeatureVerdict, PartVerdicts, Verdict};

use std::sync::OnceLock;
use std::time::Duration;

use dutchman_core::design_history::states::measures::{DesignStates, StoredStep};
use dutchman_core::{
    Check, Error, FeatureOutcome, FeatureStatus, Mode, Model, NoSolidCause, Outcome, Report,
    Severity, SourceShape, Stage, Writer,
};
use serde_json::{json, Value};

pub use verify::{
    cached_solidcraft_version, chosen_cli, discover, find_cli, flatpak_app_of, search_report,
    solidcraft_minor, solidcraft_status, solidcraft_version, target_loses_history,
    target_version_notice, usable_cli, version_timed_out, Discovery, NoCli, Place,
    SolidCraftVersion, Verification, VersionGate, CLI_ENV, DEFAULT_SOLIDCRAFT, DEFAULT_TIMEOUT,
    NEWEST_SOLIDCRAFT, OLDEST_SOLIDCRAFT, VOLUME_TOLERANCE, WINDOW_OLDEST,
};

#[cfg(not(target_family = "wasm"))]
pub use verify::{hide_console, watch_check_memory};

use document::Live;
pub use replay::replay_script;

/// Why a part was not opened by itself. Low memory is said as such, also when the time of all
/// parts, `budget`, ran out too. The whole limit is named, not each part's own moment, so parts
/// with one reason are named together.
fn part_left_closed(low_memory: bool, budget: Duration, no_memory: &str) -> String {
    if low_memory {
        no_memory.to_owned()
    } else {
        evaluator::ran_out(budget)
    }
}

/// Debug-only fixture hook; release builds never read this variable.
#[cfg(all(debug_assertions, not(target_family = "wasm")))]
fn slow_part(name: &str) {
    if std::env::var("DUTCHMAN_TEST_SLOW_PART").ok().as_deref() == Some(name) {
        if let Some(release) = std::env::var_os("DUTCHMAN_TEST_SLOW_PART_RELEASE") {
            // Let integration tests keep the step alive until they observe a heartbeat.
            // Bound the wait even if the test process exits before releasing it.
            let started = dutchman_core::time::Instant::now();
            while !std::path::Path::new(&release).exists()
                && started.elapsed() < Duration::from_secs(60)
            {
                std::thread::sleep(Duration::from_millis(10));
            }
        } else {
            std::thread::sleep(Duration::from_secs(6));
        }
    }
}

/// The SolidCraft design format this adapter writes: the first in which an Import may name a
/// non-STEP source file whose geometry it keeps as restated STEP text. Every newer
/// SolidCraft upgrades it on open. Keep this fixed for every target, including 0.28:
/// its format 45 adds nested Browser groups, point cloud properties/filters and print
/// faces, which this writer does not use. Likewise, 0.50 saves format 69 (drawing format 8),
/// which this writer does not emit. Format 23 also keeps older targets readable.
pub const FORMAT: &str = "solidcraft/23";

/// The report subject of the lines that say what became of the history.
const HISTORY: &str = "history";
/// The code of a note that a body is shown, though the original hides it.
pub(crate) const CODE_BODY_SHOWN: &str = "history/body-shown";
/// The code of a note that a body is hidden, though the original shows it.
pub(crate) const CODE_BODY_HIDDEN: &str = "history/body-hidden";

/// The report subject of what SolidCraft shows of the written geometry.
const GEOMETRY: &str = "geometry";

/// What the report says turned history off, unless a front end names its own choice.
const IMPORT_ONLY_REASON: &str = "--import-only";

/// Legacy construction-repair allowance. Saved-archive verification now uses
/// `timeout` or the explicit `opening_timeout`, independently of construction work.
pub const OPENING_CHECK_FLOOR: Duration = Duration::from_secs(15 * 60);

/// Writes `.sc` designs.
#[derive(Clone, Debug)]
pub struct SolidCraftWriter {
    evaluator: Option<std::sync::Arc<dyn SolidCraftEvaluator>>,
    construction: bool,
    construction_failure: std::sync::Arc<OnceLock<String>>,
    /// The `opening_timeout` the caller set, for the report-only comparison of an assembly's
    /// parts, which runs while the design is constructed.
    part_check_timeout: Option<Duration>,
    threads: usize,
    #[cfg(test)]
    reuse_evaluations: bool,
    #[cfg(test)]
    prepare_hook: Option<fn(&Model)>,
    #[cfg(test)]
    prepare_available: Option<u64>,
    plan_deadline: Option<dutchman_core::time::Instant>,
    import_only: bool,
    import_only_reason: String,
    /// Whether sweeps of SolidWorks parts that turn their section become steps. SolidCraft takes
    /// long to build one, so only a flexible part, which has no other shape, gets them.
    twisted_sweeps: bool,
    sketches: bool,
    joints: bool,
    target_version: Option<SolidCraftVersion>,
    detected_version: OnceLock<SolidCraftVersion>,
    verification: Verification,
    replay: Verification,
    timeout: Duration,
    opening_timeout: Option<Duration>,
    hide_unverified: bool,
    orientation: dutchman_core::Orientation,
    /// Whether the caller rotates the written design itself and says so in the report.
    caller_orients: bool,
    /// The orientation fixed for the design being written, once its report has been read.
    stands_up: Option<bool>,
    memory_budget: Option<u64>,
    memory_skip: std::sync::Arc<OnceLock<(u64, u64)>>,
    last_opening: written_verification::LastOpening,
    /// The histories of the flexible parts rebuilt for the design being written.
    rebuilt: flexible::Rebuilt,
    replays: replays::Replays,
    #[cfg(not(target_family = "wasm"))]
    imports: import_store::WriteImports,
}

impl Default for SolidCraftWriter {
    fn default() -> Self {
        SolidCraftWriter {
            evaluator: None,
            construction: false,
            construction_failure: std::sync::Arc::new(OnceLock::new()),
            threads: 0,
            #[cfg(test)]
            reuse_evaluations: true,
            #[cfg(test)]
            prepare_hook: None,
            #[cfg(test)]
            prepare_available: None,
            plan_deadline: None,
            import_only: false,
            twisted_sweeps: false,
            import_only_reason: IMPORT_ONLY_REASON.to_owned(),
            sketches: true,
            joints: true,
            target_version: None,
            detected_version: OnceLock::new(),
            verification: Verification::Auto,
            replay: Verification::Auto,
            timeout: DEFAULT_TIMEOUT,
            opening_timeout: None,
            part_check_timeout: None,
            hide_unverified: false,
            orientation: dutchman_core::Orientation::Auto,
            caller_orients: false,
            stands_up: None,
            memory_budget: None,
            memory_skip: std::sync::Arc::new(OnceLock::new()),
            last_opening: written_verification::LastOpening::default(),
            rebuilt: flexible::Rebuilt::default(),
            replays: replays::Replays::default(),
            #[cfg(not(target_family = "wasm"))]
            imports: import_store::WriteImports::default(),
        }
    }
}

impl SolidCraftWriter {
    /// A writer that writes history when it can, checked with the SolidCraft CLI it finds.
    pub fn new() -> Self {
        SolidCraftWriter::default()
    }

    /// Supply the host evaluator for all proofs and final checks. The existing
    /// verification and replay switches still apply.
    /// Set target_version explicitly to the host's SolidCraft release.
    pub fn evaluator(mut self, evaluator: std::sync::Arc<dyn SolidCraftEvaluator>) -> Self {
        self.evaluator = Some(evaluator);
        self.detected_version = OnceLock::new();
        self
    }

    fn selected_evaluator(
        &self,
        verification: &Verification,
    ) -> Result<std::sync::Arc<dyn SolidCraftEvaluator>, NoCli> {
        // Off applies to construction proofs as well as saved-design checks, including
        // hosts supplied by the caller. Refuse before discovery or version probing.
        if matches!(verification, Verification::Off) {
            return Err(NoCli::NotFound("verification turned off".to_owned()));
        }
        if let Some(evaluator) = &self.evaluator {
            return Ok(self.guard_evaluator(evaluator.clone()));
        }
        #[cfg(not(target_family = "wasm"))]
        {
            let path = if self.construction {
                verify::construction(|| verify::usable_cli(verification))?
            } else {
                verify::usable_cli(verification)?
            };
            if let Some(found) = verify::solidcraft_version(verification) {
                if let Some(notice) = verify::target_version_notice(self.resolved_version(), &found)
                {
                    eprintln!("{notice}");
                }
            }
            let store = self.imports.store(&path);
            let mut cli = CliEvaluator::new(path);
            cli.own_store = store;
            Ok(self.guard_evaluator(std::sync::Arc::new(cli)))
        }
        #[cfg(target_family = "wasm")]
        {
            Err(NoCli::NotFound(
                if matches!(verification, Verification::Off) {
                    "verification turned off"
                } else {
                    "no SolidCraft evaluator supplied"
                }
                .to_owned(),
            ))
        }
    }

    /// This writer with a store of imported bodies that no other design uses.
    fn for_one_design(&self) -> Self {
        let mut writer = self.clone();
        #[cfg(not(target_family = "wasm"))]
        {
            writer.imports = import_store::WriteImports::default();
        }
        writer.replays = replays::Replays::default();
        writer
    }

    fn guard_evaluator(
        &self,
        host: std::sync::Arc<dyn SolidCraftEvaluator>,
    ) -> std::sync::Arc<dyn SolidCraftEvaluator> {
        if self.construction {
            std::sync::Arc::new(evaluator::Proof {
                evaluator: host,
                failed: self.construction_failure.clone(),
            })
        } else {
            host
        }
    }

    /// Share only plain evaluation answers between checks of this written design.
    /// The selected host (and therefore binary, version and evaluation options) is fixed
    /// for this scope. Replay scripts and other proofs keep their own evaluator.
    fn final_evaluator(&self) -> Option<std::sync::Arc<dyn SolidCraftEvaluator>> {
        let evaluator = self.selected_evaluator(&self.verification).ok()?;
        #[cfg(test)]
        if !self.reuse_evaluations {
            return Some(evaluator);
        }
        Some(std::sync::Arc::new(evaluator::Reusing::new(evaluator)))
    }

    /// A design of sketches alone has no source bodies to compare with. Replaying it shows
    /// whether SolidCraft rebuilds every sketch: it must run without a feature error and,
    /// like its source, build no body.
    fn check_sketches(
        &self,
        design: &[u8],
        evaluator: Option<&std::sync::Arc<dyn SolidCraftEvaluator>>,
    ) -> Check {
        const NO_BODIES: &str = "the design contains sketches and no source bodies to compare";
        let cli = match evaluator
            .cloned()
            .map(Ok)
            .unwrap_or_else(|| self.selected_evaluator(&self.verification))
        {
            Ok(cli) => cli,
            Err(why) => return Check::NotApplicable(format!("{NO_BODIES}; not replayed: {why}")),
        };
        if let Some(why) = self.memory_refusal() {
            return Check::NotApplicable(format!("{NO_BODIES}; not replayed: {why}"));
        }
        match verify::replay(cli.as_ref(), self.timeout, design) {
            (verify::Outcome::Matches, Some(bodies)) if bodies.is_empty() => Check::Verified,
            (verify::Outcome::Matches, _) => Check::Differs(
                "SolidCraft built a body from a design whose source has only sketches".to_owned(),
            ),
            (verify::Outcome::Differs(why), _) => {
                Check::Differs(format!("SolidCraft cannot replay the sketches: {why}"))
            }
            (verify::Outcome::Unverified(why), _) => Check::Unverified(why),
        }
    }

    /// Maximum simultaneous assembly part preparations (0: automatic, 1: serial).
    /// Available memory and the number of parts may reduce this limit.
    pub fn threads(mut self, threads: usize) -> Self {
        self.threads = threads;
        self
    }

    fn preparation_memory(&self) -> Option<u64> {
        #[cfg(test)]
        if let Some(available) = self.prepare_available {
            return Some(available);
        }
        dutchman_core::available_memory()
    }

    /// Target this SolidCraft release, or detect the installed CLI's version when absent.
    /// Without a known CLI version, use the newest release known at build time.
    pub fn target_version(mut self, version: Option<SolidCraftVersion>) -> Self {
        self.target_version = version;
        self
    }

    /// The release the written features must open in.
    pub fn resolved_version(&self) -> SolidCraftVersion {
        self.target_version.unwrap_or_else(|| {
            *self.detected_version.get_or_init(|| {
                if self.evaluator.is_some() {
                    SolidCraftVersion::default()
                } else {
                    if self.construction {
                        verify::construction(|| SolidCraftVersion::detected(&self.verification))
                    } else {
                        SolidCraftVersion::detected(&self.verification)
                    }
                }
            })
        })
    }

    /// Always write the geometry as one import, never the history.
    pub fn import_only(mut self, import_only: bool) -> Self {
        self.import_only = import_only;
        self
    }

    /// How the report names the choice that turned history off, in the words of the front
    /// end that offers it: `--import-only` (the command line's flag) by default.
    pub fn import_only_reason(mut self, reason: impl Into<String>) -> Self {
        self.import_only_reason = reason.into();
        self
    }

    /// Keep reference sketches, including those beside imported geometry.
    pub fn sketches(mut self, enabled: bool) -> Self {
        self.sketches = enabled;
        self
    }

    /// Keep assembly joints and their solved placements.
    pub fn joints(mut self, enabled: bool) -> Self {
        self.joints = enabled;
        self
    }

    /// How a written history is checked, and which SolidCraft CLI finds the input edges of
    /// its blends and body-edge sweep paths (see [`SolidCraftWriter::replay`]).
    pub fn verification(mut self, verification: Verification) -> Self {
        self.replay = verification.clone();
        self.verification = verification;
        self.detected_version = OnceLock::new();
        self
    }

    /// Which SolidCraft CLI replays the history to prove blend and body-edge sweep-path input edges,
    /// after [`SolidCraftWriter::verification`] has set it too. Without one
    /// ([`Verification::Off`], or none found) those selections are refused, saying why.
    pub fn replay(mut self, replay: Verification) -> Self {
        self.replay = replay;
        self
    }

    /// Whether a history that could not be checked against the original is kept hidden:
    /// the original geometry stays the visible model and the mapped history goes into a
    /// hidden "Editable history (unverified)" part, as a history that fails the check is
    /// kept. For a writer with no SolidCraft CLI at all, such as one running in a sandbox.
    pub fn hide_unverified_history(mut self, hide: bool) -> Self {
        self.hide_unverified = hide;
        self
    }

    /// Whether to orient Y-up models (such as Fusion 360 designs) to SolidCraft's Z-up
    /// coordinate system: `Some(true)` always, `Some(false)` never, `None` (the default) when
    /// the source states that the design is Y-up.
    pub fn stand_up(self, stand_up: Option<bool>) -> Self {
        self.orientation(match stand_up {
            Some(true) => dutchman_core::Orientation::StandUp,
            Some(false) => dutchman_core::Orientation::KeepAxes,
            None => dutchman_core::Orientation::Auto,
        })
    }

    /// The orientation to give the design, as a person chose it.
    pub fn orientation(mut self, orientation: dutchman_core::Orientation) -> Self {
        self.orientation = orientation;
        self.stands_up = None;
        self
    }

    /// Leaves the rotation to the caller, who turns the written design and records it in the
    /// report: the writer then neither rotates nor reports an orientation.
    pub fn caller_orients(mut self) -> Self {
        self.caller_orients = true;
        self
    }

    /// Whether the design being written is stood up. Before a report has said what the
    /// source states, only an explicit choice counts.
    pub(crate) fn should_stand_up(&self) -> bool {
        self.stands_up
            .unwrap_or(self.orientation == dutchman_core::Orientation::StandUp)
    }

    /// This writer with the orientation fixed from what `report` says the source states, and
    /// the report's note of what was done.
    fn oriented(&self, report: &mut Report) -> Self {
        if self.caller_orients {
            let mut writer = self.clone();
            writer.stands_up = Some(false);
            return writer;
        }
        let found = report
            .up_axis()
            .map(|up| up.found.clone())
            .unwrap_or_default();
        let stands_up = self.orientation.stands_up(&found);
        report.record_orientation(self.orientation, stands_up);
        if report
            .up_axis()
            .is_some_and(dutchman_core::UpAxisReport::worth_stating)
        {
            report.push_at(
                Stage::Write,
                Severity::Info,
                "orientation",
                self.orientation.sentence(&found),
            );
        }
        let mut writer = self.clone();
        writer.stands_up = Some(stands_up);
        writer
    }

    /// Additional memory estimated after reading the design. Recheck current free memory
    /// immediately before every geometry replay; a skipped check stays skipped for this design.
    pub fn history_check_memory(mut self, needed: u64, available: Option<u64>) -> Self {
        self.memory_budget = Some(needed);
        self.memory_skip = std::sync::Arc::new(OnceLock::new());
        if let Some(available) = available.filter(|free| needed > *free) {
            let _ = self.memory_skip.set((needed, available));
        }
        self
    }

    /// Bytes needed and free when replay was skipped for memory.
    pub fn history_check_skipped(&self) -> Option<(u64, u64)> {
        self.memory_skip.get().copied()
    }

    fn memory_refusal(&self) -> Option<String> {
        if self.construction {
            return None;
        }
        let needed = self.memory_budget?;
        if self.memory_skip.get().is_none() {
            let available = dutchman_core::available_memory()?;
            if needed <= available {
                return None;
            }
            let _ = self.memory_skip.set((needed, available));
        }
        self.memory_skip.get().map(|(needed, available)| {
            let why = format!(
                "History check skipped: needs about {:.1} GB, {:.1} GB free",
                *needed as f64 / 1_000_000_000.0,
                *available as f64 / 1_000_000_000.0,
            );
            why
        })
    }

    fn keep_unverified_hidden(&self) -> bool {
        self.hide_unverified || self.memory_skip.get().is_some()
    }

    /// Whether a partial history is written as its features, a Remove of the bodies they
    /// make, and the Import of the rest: when SolidCraft has the Remove feature and a replay
    /// of the features gave the bodies' names. Never a history that imports a Combine tool:
    /// a part of a history is not compared with the whole original.
    fn writes_rest_visibly(&self, history: &history::History) -> bool {
        if history.imports_a_tool() {
            return false;
        }
        history.replayed_bodies.is_some()
            && VersionGate::RemoveBody.supported(self.resolved_version())
    }

    fn keep_unverified_history_hidden(&self, history: &history::History) -> bool {
        self.keep_unverified_hidden()
            || history.short_of_bodies.is_some()
            || Self::replaces_only_when_confirmed(history)
    }

    /// Whether a history holds a step that can replace the original only where the check
    /// confirms the result.
    fn replaces_only_when_confirmed(history: &history::History) -> bool {
        history.topological_replay_required
            || history.imports_a_tool()
            || history.native_loft_replay_required
            || !history.unsided.is_empty()
    }

    /// The time available for report-only verification of the completed archive.
    /// Reaching it keeps the built file and reports incomplete verification.
    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// Override the saved-archive verification budget (otherwise `timeout`).
    /// This limits checking only; it never changes the construction work allowance.
    pub fn opening_timeout(mut self, timeout: Duration) -> Self {
        self.opening_timeout = Some(timeout);
        self
    }

    fn opening_budget(&self) -> Duration {
        self.opening_timeout
            .unwrap_or_else(|| self.timeout.max(OPENING_CHECK_FLOOR))
    }

    /// Whether `model` can be written at all: `Err` with the reason a conversion would fail
    /// with, when it has no geometry SolidCraft can import (for an assembly, when none of its
    /// parts has). Plans the STEP restatement without writing anything.
    pub fn convertible(&self, model: &Model) -> Result<(), String> {
        let recovered = step::recover_voids(model, &mut Report::default());
        let model = recovered.as_ref().unwrap_or(model);
        if model.openscad.is_some() {
            return Ok(());
        }
        if let Some(flat) = flattened_assembly(model) {
            return self.convertible(&flat);
        }
        match &model.assembly {
            Some(assembly) if assembly.placements.is_empty() && !assembly.left_out.is_empty() => {
                Err(dutchman_core::nothing_placed(&assembly.left_out).to_string())
            }
            Some(assembly) if any_part(assembly) || assembly.placements.is_empty() => Ok(()),
            // Its own sketches and the meshes it holds are still written.
            Some(_) if geometry_free_assembly(model) => {
                let version = self.resolved_version();
                if (self.sketches && !model.ir.design.sketches.is_empty())
                    || !mesh::bodies(model, version).is_empty()
                {
                    return Ok(());
                }
                assembly::left_behind(self, model, version).map_or(Ok(()), Err)
            }
            Some(_) => {
                Err("none of the assembly's parts has geometry SolidCraft can import".to_owned())
            }
            None if parameters_only(model)
                || (sketches_only(model) && !self.import_only && self.sketches) =>
            {
                Ok(())
            }
            None => step::restatable(model).map_err(|err| match err {
                Error::Encode(reason) | Error::NoGeometry(reason) | Error::Restate(reason) => {
                    reason
                }
                other => other.to_string(),
            }),
        }
    }

    /// Cooperatively stop planning at the deadline; an expired plan supplies no forecast.
    pub fn plan_until(
        &self,
        model: &Model,
        report: &mut Report,
        deadline: dutchman_core::time::Instant,
    ) -> Option<Outcome> {
        let mut bounded = self.clone();
        bounded.plan_deadline = Some(deadline);
        let outcome = bounded.plan(model, report);
        (dutchman_core::time::Instant::now() < deadline).then_some(outcome)
    }

    /// Maps history without writing output or replaying geometry.
    pub fn plan(&self, model: &Model, report: &mut Report) -> Outcome {
        let recovered = step::recover_voids(model, report);
        let model = recovered.as_ref().unwrap_or(model);
        if self.import_only {
            report.mark_history_not_asked();
        }
        if self
            .plan_deadline
            .is_some_and(|deadline| dutchman_core::time::Instant::now() >= deadline)
        {
            return empty_outcome();
        }
        if model.openscad.is_some() {
            // The script's features are mapped when it is written.
            return Outcome {
                mode: Mode::History,
                check: Check::NotApplicable(
                    "an OpenSCAD script has no source geometry to plan against".to_owned(),
                ),
                features: Vec::new(),
            };
        }
        document::report_scoped_attributes(model, report);
        if let Some(flat) = flattened_assembly(model) {
            report.push(Severity::Degraded, GEOMETRY, FLATTENED_ASSEMBLY);
            return self.plan(&flat, report);
        }
        if empty_assembly(model) {
            return empty_outcome();
        }
        if let Some(assembly) = &model.assembly {
            return assembly::plan(self, model, assembly, report);
        }
        if parameters_only(model) {
            return parameters_outcome(model);
        }
        if self.import_only {
            return Outcome {
                mode: Mode::Import,
                check: Check::NotApplicable(self.import_only_reason.clone()),
                features: Vec::new(),
            };
        }
        let mut history_report = Report::default();
        let mut mapping = if sketches_only(model) && self.sketches {
            history::map_with_sketches(model, &mut history_report, self.resolved_version(), true)
        } else {
            history::map_until(
                model,
                &mut history_report,
                self.resolved_version(),
                self.sketches,
                &report.history_losses(),
                self.plan_deadline,
                &|| self.compares_copies(),
            )
        };
        self.plan_blends(&mut mapping);
        mapping.withdraw_notes(&mut history_report);
        output_links::not_written(&mut mapping.features);
        let undecoded = no_decoded_history(&mapping.features);
        if self.sketches && sketches_only(model) {
            report.record_no_solid(no_solid_causes(model, &mapping.features));
        }
        match mapping.result {
            Ok(ref history) if history.stop.is_some() => {
                report.append(history_report);
                report.push(Severity::Degraded, HISTORY, partial_summary(history));
                Outcome {
                    mode: Mode::PartialHistory,
                    check: Check::Partial(format!(
                        "{}; prefix unverified: inspect writes nothing",
                        partial_summary(history)
                    )),
                    features: mapping.features,
                }
            }
            Ok(_) if only_stored_geometry(&mapping.features) => {
                report.append(history_report);
                Outcome {
                    mode: Mode::Import,
                    check: Check::NotApplicable(history::base::STORED_SOLID.to_owned()),
                    features: mapping.features,
                }
            }
            Ok(_) => {
                report.append(history_report);
                Outcome {
                    mode: Mode::History,
                    check: if sketches_only(model) {
                        Check::NotApplicable(
                            "the design contains sketches and no source bodies to compare"
                                .to_owned(),
                        )
                    } else {
                        Check::Unverified("not checked: inspect writes nothing".to_owned())
                    },
                    features: mapping.features,
                }
            }
            Err(reason) if mapping.features.is_empty() => {
                report.append(history_report);
                Outcome {
                    mode: Mode::Import,
                    check: unrebuilt(model, reason),
                    features: Vec::new(),
                }
            }
            Err(_) if undecoded.is_some() => {
                report.append(history_report);
                Outcome {
                    mode: Mode::Import,
                    check: Check::Flattened(undecoded.unwrap_or_default()),
                    features: mapping.features,
                }
            }
            Err(reason) => {
                report.append(history_report);
                Outcome {
                    mode: Mode::Import,
                    check: Check::Flattened(reason),
                    features: mapping.features,
                }
            }
        }
    }

    fn history_summary(&self, history: &history::History) -> String {
        let summary = format!(
            "{} of {} features rebuilt",
            history.rebuilt(),
            history.needing()
        );
        let uses_target = history.features.iter().any(|feature| {
            (feature.get("type").and_then(Value::as_str) == Some("coil")
                && feature.get("sketch").is_some())
                || feature.pointer("/hole/tip_angle").and_then(Value::as_str) == Some("180")
        });
        if uses_target {
            format!(
                "{summary}; target SolidCraft {}",
                self.resolved_version().minor()
            )
        } else {
            summary
        }
    }

    fn import_design(
        &self,
        model: &Model,
        step: &str,
        references: Option<&history::History>,
        report: &mut Report,
    ) -> Result<Vec<u8>, Error> {
        step::check_stored_solids(model, model.source_step.as_deref() != Some(step), report);
        let references = references.filter(|_| self.sketches);
        document::report_unmapped(model, references, report);
        let design = container::Container::for_model(model, step)?;
        let mut doc = document::import_design(model, design.step_blob(), self.should_stand_up());
        let looks = history::imported(model, step, report, false)?;
        document::import_looks(&mut doc, &looks);
        if let Some(references) = references {
            document::keep_sketches(&mut doc, references, model);
            let kept = references.features.len();
            let left_out = (model.ir.design.sketches.len()
                + onshape_rows::rows(model, "sketches").len())
            .saturating_sub(kept);
            if kept > 0 || left_out > 0 {
                let noun = if kept == 1 { "sketch" } else { "sketches" };
                let detail = if left_out > 0 {
                    format!("kept {kept} {noun} for reference; {left_out} left out")
                } else {
                    format!("kept {kept} {noun} for reference")
                };
                report.push(Severity::Info, "sketches", detail);
            }
        }
        design.finish(&doc)
    }

    fn history_design(
        &self,
        model: &Model,
        history: &history::History,
        step: &str,
        live: Live,
        stand_up: bool,
    ) -> Result<Vec<u8>, Error> {
        self.history_design_report(model, history, step, live, stand_up, &mut Report::default())
    }

    fn history_design_report(
        &self,
        model: &Model,
        history: &history::History,
        step: &str,
        live: Live,
        stand_up: bool,
        report: &mut Report,
    ) -> Result<Vec<u8>, Error> {
        if matches!(live, Live::Partial | Live::PartialHidden | Live::Unverified) {
            step::check_stored_solids(model, model.source_step.as_deref() != Some(step), report);
        }
        if matches!(live, Live::History | Live::Whole) {
            history::base::check_stored_solids(history, model, report);
        }
        let mut design = if live == Live::Whole {
            container::Container::empty()
        } else {
            container::Container::for_model(model, step)?
        };
        let mut history = history.clone();
        history.preserve_import_names();
        history::base::share_text(&mut history.features, &model.name);
        history::base::store(&mut history.features, &mut design)?;
        let mut doc: Value = document::history_design(
            model,
            &history,
            design.step_blob(),
            live,
            self.resolved_version(),
            stand_up,
        );
        if live == Live::Partial {
            let folded = history.folded_sketches().len();
            if folded > 0 {
                report.push(Severity::Info, HISTORY, document::folded_note(folded));
            }
        }
        if matches!(live, Live::Partial | Live::PartialHidden | Live::Unverified) {
            // Linked-root originals need explicit names even without appearance overrides.
            let namespace_original = live == Live::Partial
                && history.stop.is_some()
                && history.other_timelines
                && model
                    .ir
                    .design
                    .scopes
                    .iter()
                    .any(|scope| scope.roots.len() > 1);
            let mut looks = history::imported(model, step, report, namespace_original)?;
            // The bodies of a partial history are removed before the import, so the import
            // may keep every name; beside hidden history, its names must stay apart.
            let mut taken: history::BodyNames = if live == Live::Partial {
                history::BodyNames::default()
            } else {
                history
                    .features
                    .iter()
                    .filter_map(|feature| feature.get("body_names").and_then(Value::as_array))
                    .flatten()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect()
            };
            if live != Live::Partial {
                taken.add_defaults(history.default_bodies.keys().cloned());
            }
            if namespace_original {
                looks.namespace_import_bodies(&model.name);
            }
            looks.rename_bodies("Original geometry", &mut taken);
            document::original_looks(&mut doc, &looks);
        }
        linked::store(&mut doc, &mut design)?;
        design.finish(&doc)
    }

    /// What inspecting says of the blends, which it does not replay: refused when no
    /// SolidCraft CLI would find their edges, as writing would refuse them.
    fn plan_blends(&self, mapping: &mut history::Mapping) {
        if self.evaluator.is_none() || matches!(self.replay, Verification::Off) {
            if let Err(why) = verify::find_cli(&self.replay) {
                history::prove_blends(
                    mapping,
                    |_, _, _| Err(why.clone()),
                    |_, _| history::infer::Fit::Unknown,
                    |_, _, _, _| Ok(history::infer::Fit::Unknown),
                    |_, _, _| Ok(history::infer::Fit::Unknown),
                    |_, _| Err(why.clone()),
                    |_| None,
                );
            }
        }
    }

    /// Finds the input edges of the history's blends on SolidCraft's replay of the history
    /// written so far (two base CLI runs, plus a carrier pass for closed circles, within
    /// the timeout), or
    /// refuses them, saying why.
    fn prove_blends(
        &self,
        model: &Model,
        mapping: &mut history::Mapping,
        step: &str,
        stored: &DesignStates<'_>,
        progress: Option<&dutchman_core::Progress<'_>>,
    ) -> Result<(), Error> {
        let remaining = self.timeout;
        let work = work::Budget::calls(self.timeout, "blend proofs");
        let mut failure = None;
        let mut circles = false;
        // All containment replays share a fixed evaluator-call allowance.
        let containment = work::Budget::calls(self.timeout, "outside-cut containment");
        // Its own allowance: this check only adds a note, or finds the reading that matches.
        let reach = work::Budget::calls(self.timeout, "open-profile cut reach");
        // Blends a proof's replay put on their listed edges.
        let mut listed = Vec::new();
        let compare = |history: &mut history::History,
                       id: u64,
                       final_state: bool,
                       check: history::ResultCheck|
         -> Result<history::infer::Fit, String> {
            use history::infer::{Fit, Measure};
            let outside = check == history::ResultCheck::Outside;
            let next_cut = check == history::ResultCheck::NextCut;
            if check == history::ResultCheck::NextGroup {
                return self.next_group(model, history, id, step);
            }
            if check == history::ResultCheck::NextWitness {
                return self.next_witness(model, history, id, step);
            }
            if check == history::ResultCheck::NextStretch {
                return self.next_stretch(model, history, id, step);
            }
            if check == history::ResultCheck::NextExit {
                return self.next_exit(model, history, id, step);
            }
            if let history::ResultCheck::StepBox(stored) = check {
                return self.step_box_fit(model, history, id, step, stored);
            }
            if next_cut && final_state {
                return self.finished_fit(model, history, step, progress);
            }
            if check == history::ResultCheck::FinishedFaces {
                return self.finished_faces_fit(model, history, id, step);
            }
            let cli = self
                .selected_evaluator(&self.verification)
                .map_err(|_| "result verification is unavailable".to_owned())?;
            let second_parts = |history: &history::History| {
                self.second_parts(model, history, id, step, cli.as_ref(), &reach)
            };
            let contained = |history: &mut history::History| {
                let fit =
                    self.outside_contained(model, history, id, step, cli.clone(), &containment)?;
                if let (Fit::Matches(_), Some(at)) = (&fit, open_cut(history, id)) {
                    match second_parts(history) {
                        Ok(stops) if stops.is_empty() => {}
                        Ok(_) => note_reach(history, at, history::CUTS_SECOND_PART),
                        Err(_) => note_reach(history, at, history::REACH_UNCHECKED),
                    }
                }
                Ok(fit)
            };
            // The measured body decides where an end arc of an open profile turns straight.
            if outside {
                self.measure_region(model, history, id, step, cli.clone(), &containment)?;
            }
            // The stored boxes and centers can fit a body that keeps material beyond a
            // revolved region, so its size is always proven on the replay.
            if outside
                && history.features.iter().any(|feature| {
                    feature.get("id").and_then(Value::as_u64) == Some(id)
                        && history::is_revolved_region(feature)
                })
            {
                let fit = contained(history)?;
                let compared = final_state || history.stored_bodies.contains_key(&id);
                if matches!(fit, Fit::Matches(_)) && !compared && needs_result(history, id) {
                    let prefix = through_last(history, &[id]);
                    let prefix = prefix.as_ref().unwrap_or(history);
                    let agrees = history.stored_results.get(&id).map(|stored| {
                        self.agrees_with_result(model, prefix, step, cli.as_ref(), stored)
                    });
                    return result_proof(agrees, false, || Ok(fit));
                }
                if !matches!(fit, Fit::Matches(_)) || !compared {
                    return Ok(fit);
                }
            }
            let prefix = through_last(history, &[id]);
            let prefix = prefix.as_ref().unwrap_or(history);
            // The same history with the cut ended at the first exit from the body, when that
            // makes a difference.
            let first_exit = |history: &history::History| -> Option<history::History> {
                let at = open_cut(history, id)?;
                let stops = second_parts(history)
                    .ok()
                    .filter(|stops| !stops.is_empty())?;
                let mut other = history.clone();
                history::stop_at_first_exit(&mut other, at, &stops).ok()?;
                note_reach(&mut other, at, history::STOPS_AT_FIRST_EXIT);
                Some(other)
            };
            if !final_state && !history.stored_bodies.contains_key(&id) {
                let agrees = history.stored_results.get(&id).map(|stored| {
                    self.agrees_with_result(model, prefix, step, cli.as_ref(), stored)
                });
                return result_proof(agrees, outside, || contained(history));
            }
            let design = self
                .history_design(model, prefix, step, Live::History, false)
                .map_err(|_| "the result could not be prepared for verification".to_owned())?;
            if final_state {
                let _measuring = progress.map(|p| p.measuring());
                return match self.check_measurements(model, prefix, step, &design, progress, false)
                {
                    Ok(verify::Outcome::Matches) => Ok(Fit::Matches(Measure {
                        against: dutchman_core::InferredAgainst::OriginalShape,
                        deviation: None,
                    })),
                    Ok(verify::Outcome::Differs(why)) => {
                        let other = first_exit(history).filter(|other| {
                            let prefix = through_last(other, &[id]);
                            let prefix = prefix.as_ref().unwrap_or(other);
                            self.history_design(model, prefix, step, Live::History, false)
                                .and_then(|design| {
                                    self.check_measurements(
                                        model, prefix, step, &design, progress, false,
                                    )
                                })
                                .is_ok_and(|outcome| matches!(outcome, verify::Outcome::Matches))
                        });
                        let Some(other) = other else {
                            return Ok(Fit::Differs(why));
                        };
                        *history = other;
                        Ok(Fit::Matches(Measure {
                            against: dutchman_core::InferredAgainst::OriginalShape,
                            deviation: None,
                        }))
                    }
                    Ok(verify::Outcome::Unverified(why)) => {
                        // A recorded body outranks containment, so it must not be skipped.
                        if outside && !history.stored_bodies.contains_key(&id) {
                            contained(history)
                        } else {
                            Err(why)
                        }
                    }
                    Err(_) => {
                        Err("the final solid could not be prepared for comparison".to_owned())
                    }
                };
            }
            let stored = history
                .stored_bodies
                .get(&id)
                .ok_or("no recorded result body at this step")?;
            let (outcome, bodies) = verify::replay(cli.as_ref(), self.timeout, &design);
            match outcome {
                verify::Outcome::Matches => {}
                verify::Outcome::Differs(why) | verify::Outcome::Unverified(why) => {
                    return Err(why);
                }
            }
            if outside {
                let as_stored = |other: &history::History| {
                    let prefix = through_last(other, &[id]);
                    let prefix = prefix.as_ref().unwrap_or(other);
                    self.history_design(model, prefix, step, Live::History, false)
                        .is_ok_and(|design| {
                            let (outcome, bodies) =
                                verify::replay(cli.as_ref(), self.timeout, &design);
                            matches!(outcome, verify::Outcome::Matches)
                                && verify::outside_bodies_match(stored, bodies.as_deref()).is_ok()
                        })
                };
                let fit = verify::outside_bodies_match(stored, bodies.as_deref());
                let other = first_exit(history).filter(as_stored);
                match (fit, other) {
                    (Ok(()), None) => {}
                    // The stored centers and boxes fit both readings, so they decide nothing.
                    (Ok(()), Some(_)) => {
                        if let Some(at) = open_cut(history, id) {
                            note_reach(history, at, history::CUTS_SECOND_PART);
                        }
                    }
                    (Err(_), Some(other)) => *history = other,
                    (Err(why), None) => return Err(why),
                }
                return Ok(Fit::Matches(Measure {
                    against: dutchman_core::InferredAgainst::StoredBodies,
                    deviation: None,
                }));
            }
            if next_cut {
                return verify::stored_material_differs(stored, bodies.as_deref()).map(
                    |difference| match difference {
                        Some(why) => Fit::Differs(why),
                        None => Fit::Matches(Measure {
                            against: dutchman_core::InferredAgainst::StoredBodies,
                            deviation: None,
                        }),
                    },
                );
            }
            if verify::bodies_match(Some(stored), bodies.as_deref()) {
                Ok(Fit::Matches(Measure {
                    against: dutchman_core::InferredAgainst::StoredBodies,
                    deviation: None,
                }))
            } else {
                Err(
                    verify::bodies_differ(Some(stored), bodies.as_deref()).unwrap_or_else(|| {
                        if stored.is_empty() {
                            "no recorded result body at this step".to_owned()
                        } else if let Some(bodies) = &bodies {
                            if bodies.iter().any(|body| body.center.is_none()) {
                                "a replayed result body has no measured center".to_owned()
                            } else {
                                "a replayed result body has no measured size".to_owned()
                            }
                        } else {
                            "no replayed result bodies are available".to_owned()
                        }
                    }),
                )
            }
        };
        history::prove_blends(
            mapping,
            |history, after, faces| {
                circles |= after.iter().any(|id| {
                    history.features.iter().any(|feature| {
                        feature.get("id").and_then(Value::as_u64) == Some(*id)
                            && feature.get("type").and_then(Value::as_str) == Some("extrude")
                    })
                });
                circles |= history
                    .blends
                    .iter()
                    .any(|pending| pending.needs_circle_carriers());
                if let Some(why) = self.memory_refusal() {
                    return Err(why);
                }
                let cli = self
                    .selected_evaluator(&self.replay)
                    .map_err(|why| why.to_string())?;
                // SolidCraft evaluates a whole design when it opens it, rolled back or not, so
                // the replay gets the history only up to the last step it inspects: a slow later
                // feature would otherwise cost every proof run its full time.
                let history = &asked_history(history, after);
                let design = match self.history_design(model, history, step, Live::History, false) {
                    Ok(design) => design,
                    Err(err) => {
                        let why = err.to_string();
                        failure = Some(err);
                        return Err(why);
                    }
                };
                let _checking = progress.map(|p| {
                    p.step(
                        dutchman_core::StepKind::CheckingBlends,
                        Some(&model.name),
                        Some(remaining),
                        Some(work::TRANSPORT_STOP),
                    )
                });
                let counted = evaluator::Counted {
                    evaluator: cli.as_ref(),
                    work: &work,
                };
                self.replays.answer(&design, after, faces, circles, || {
                    verify::replay_edges(&counted, remaining, &design, after, faces, circles)
                })
            },
            |history, budget| {
                self.bounded_profile_check(model, history, step, None, true, budget, progress)
            },
            |history, id, final_state, check| {
                history::with_listed_blends(
                    history,
                    &mut listed,
                    |history, why| self.blend_listed_only(model, history, why),
                    |history| compare(history, id, final_state, check),
                )
            },
            |history, id, source| self.after_feature_fit(model, history, id, source, progress),
            |history, id| {
                if let Some(why) = self.memory_refusal() {
                    return Err(why);
                }
                let cli = self
                    .selected_evaluator(&self.replay)
                    .map_err(|why| why.to_string())?;
                let script = history
                    .features
                    .iter()
                    .find(|feature| feature.get("id").and_then(Value::as_u64) == Some(id))
                    .and_then(history::naming_script)
                    .ok_or("the mapped emboss is missing")?;
                let prefix = through_last(history, &[id]);
                let history = prefix.as_ref().unwrap_or(history);
                let design = self
                    .history_design(model, history, step, Live::History, false)
                    .map_err(|why| why.to_string())?;
                let counted = evaluator::Counted {
                    evaluator: cli.as_ref(),
                    work: &work,
                };
                let results = counted.run(&design, &script, remaining, "emboss face")?;
                history::picked_name(&results)
            },
            |feature| history::stored_result(stored, model, feature),
        );
        if let Ok(history) = &mapping.result {
            keep_listed_references(&history.features, &mut mapping.references, &listed);
            for name in listed.iter().filter(|name| {
                history.features.iter().any(|feature| {
                    feature.get("name").and_then(Value::as_str) == Some(name.as_str())
                })
            }) {
                note_listed_only(&mut mapping.notes, name);
            }
        }
        match failure {
            Some(err) => Err(err),
            None => Ok(()),
        }
    }

    /// Whether the replay of `prefix` holds exactly the bodies `stored`, which a Fusion design
    /// keeps after its last feature: as many, with the same boxes, volumes and face counts.
    fn agrees_with_result(
        &self,
        model: &Model,
        prefix: &history::History,
        step: &str,
        cli: &(impl SolidCraftEvaluator + ?Sized),
        stored: &[verify::StoredBody],
    ) -> Result<(), String> {
        let design = self
            .history_design(model, prefix, step, Live::History, false)
            .map_err(|_| "the result could not be prepared for verification".to_owned())?;
        let (outcome, bodies) = verify::replay(cli, self.timeout, &design);
        if let verify::Outcome::Differs(why) | verify::Outcome::Unverified(why) = outcome {
            return Err(why);
        }
        verify::outside_bodies_match(stored, bodies.as_deref()).map_err(|_| {
            "its result differs from the bodies the source stores at this step".to_owned()
        })?;
        match verify::profile_bodies_differ(Some(stored), bodies.as_deref()) {
            Some(why) => Err(why),
            None => Ok(()),
        }
    }

    /// Compare the replay through the feature `id` with the source's stored result after the
    /// feature `source`: the same measurements and surface comparison as at the end.
    fn after_feature_fit(
        &self,
        model: &Model,
        history: &history::History,
        id: u64,
        source: &str,
        progress: Option<&dutchman_core::Progress<'_>>,
    ) -> Result<history::infer::Fit, String> {
        use history::infer::Host as _;
        let unread =
            |why: String| format!("the source's result after this feature cannot be read: {why}");
        let state = dutchman_core::state_after(model, source)
            .map_err(unread)?
            .ok_or_else(|| history::NO_RESULT_AFTER.to_owned())?;
        let step =
            step::restate(&state, &mut Report::default()).map_err(|why| unread(why.to_string()))?;
        let prefix = through_last(history, &[id]);
        // The comparison asks for no stored step: `state` is the one being compared with.
        let stored = DesignStates::new(&state, &[], false);
        let mut measuring = Measuring {
            writer: self,
            model: &state,
            step: &step,
            progress,
            stored: &stored,
            search: None,
            rejected: None,
            refuted_copies: None,
            choices: Default::default(),
            clock: Default::default(),
        };
        Ok(measuring.extent_fit(
            prefix.as_ref().unwrap_or(history),
            history::infer::MEASURE_BUDGET,
        ))
    }

    /// Where the extended profile of the open cut `id` meets a second part of the body, read from
    /// the edges of the replayed bodies before and after the cut.
    fn second_parts(
        &self,
        model: &Model,
        history: &history::History,
        id: u64,
        step: &str,
        cli: &dyn evaluator::SolidCraftEvaluator,
        work: &work::Budget,
    ) -> Result<Vec<history::Stop>, String> {
        let missing = "the open profile cut has no input body";
        let at = open_cut(history, id).ok_or(missing)?;
        let cut = history.features.get(at).ok_or(missing)?;
        if cut.pointer("/extent/taper").is_some() {
            return Err("a drafted open profile cut has slanted walls".to_owned());
        }
        let before = at
            .checked_sub(1)
            .and_then(|before| history.features.get(before))
            .and_then(|feature| feature.get("id"))
            .and_then(Value::as_u64)
            .ok_or(missing)?;
        let mut prefix = history.clone();
        prefix.features.truncate(at.saturating_add(1));
        let design = self
            .history_design(model, &prefix, step, Live::History, false)
            .map_err(|err| err.to_string())?;
        let counted = evaluator::Counted {
            evaluator: cli,
            work,
        };
        let steps = [before, id];
        let replays = verify::replay_edges(&counted, self.timeout, &design, &steps, false, false)?;
        let mut edges = replays.into_iter().map(|replay| {
            replay.map(|replay| {
                replay
                    .bodies
                    .into_iter()
                    .flat_map(|(_, edges)| edges)
                    .collect::<Vec<_>>()
            })
        });
        let before = edges.next().ok_or(missing)??;
        let after = edges.next().ok_or(missing)??;
        let bounds = cut.get(history::OUTSIDE_BOUNDS).ok_or(missing)?;
        history::second_parts(bounds, &before, &after)
    }

    /// Compares the whole rebuilt history with the source's finished bodies. Every body needs
    /// its volume, area, box, and place on both sides, and the evaluator calls are counted.
    fn finished_fit(
        &self,
        model: &Model,
        history: &history::History,
        step: &str,
        progress: Option<&dutchman_core::Progress<'_>>,
    ) -> Result<history::infer::Fit, String> {
        use history::infer::{Fit, Measure};
        let evaluator = self
            .selected_evaluator(&self.verification)
            .map_err(|_| "result verification is unavailable".to_owned())?;
        let mut writer = self.clone();
        let bounded = std::sync::Arc::new(evaluator::Budgeted::new(evaluator, self.timeout));
        writer.evaluator = Some(bounded.clone());
        let _measuring = progress.map(|p| p.measuring());
        let design = writer
            .history_design(model, history, step, Live::History, false)
            .map_err(|_| "the result could not be prepared for verification".to_owned())?;
        let outcome = writer.check_measurements(model, history, step, &design, progress, true);
        if let Some(why) = bounded.refusal() {
            return Ok(Fit::Exhausted(why));
        }
        match outcome {
            Ok(verify::Outcome::Matches) => Ok(Fit::Matches(Measure {
                against: dutchman_core::InferredAgainst::OriginalShape,
                deviation: None,
            })),
            Ok(verify::Outcome::Differs(why)) => Ok(Fit::Differs(why)),
            Ok(verify::Outcome::Unverified(why)) => Err(why),
            Err(_) => Err("the final solid could not be prepared for comparison".to_owned()),
        }
    }
    /// Looks for the faces that the step `id` makes among the faces of the original body,
    /// as SolidCraft replays the history to that step and imports the original.
    fn finished_faces_fit(
        &self,
        model: &Model,
        history: &history::History,
        id: u64,
        step: &str,
    ) -> Result<history::infer::Fit, String> {
        use history::infer::{Fit, Measure};
        let unprepared = |_| "the result could not be prepared for verification".to_owned();
        let missing = "the step has no earlier step to compare with";
        let evaluator = self
            .selected_evaluator(&self.verification)
            .map_err(|_| "result verification is unavailable".to_owned())?;
        let before = history
            .features
            .iter()
            .position(|feature| feature.get("id").and_then(Value::as_u64) == Some(id))
            .and_then(|at| history.features.get(at.checked_sub(1)?))
            .and_then(|feature| feature.get("id").and_then(Value::as_u64))
            .ok_or(missing)?;
        let prefix = through_last(history, &[id]);
        let prefix = prefix.as_ref().unwrap_or(history);
        let design = self
            .history_design(model, prefix, step, Live::History, false)
            .map_err(unprepared)?;
        let mut replayed = verify::replay_edges(
            evaluator.as_ref(),
            self.timeout,
            &design,
            &[before, id],
            true,
            false,
        )?
        .into_iter();
        let before = replayed.next().ok_or(missing)??;
        let after = replayed.next().ok_or(missing)??;
        // The original alone: its import takes the next free id.
        let mut alone = history.clone();
        alone.features.clear();
        let original = self
            .history_design(model, &alone, step, Live::Original, false)
            .map_err(unprepared)?;
        let finished = verify::replay_edges(
            evaluator.as_ref(),
            self.timeout,
            &original,
            &[alone.next_id],
            true,
            false,
        )?
        .pop()
        .ok_or("the original body was not replayed")??;
        Ok(
            match history::late_join::walls::check(&before, &after, &finished) {
                Ok(()) => Fit::Matches(Measure {
                    against: dutchman_core::InferredAgainst::OriginalShape,
                    deviation: None,
                }),
                Err(why) => Fit::Differs(why),
            },
        )
    }

    /// Writes the parameter names the mapping offers, each only where SolidCraft's replay
    /// with it gives the bodies the replay with its number gives. Without a replay every
    /// number stays, as it does for a name not proven within the check's time.
    fn settle_names(
        &self,
        model: &Model,
        history: &mut history::History,
        step: &str,
        progress: Option<&dutchman_core::Progress<'_>>,
        report: &mut Report,
    ) {
        // How long the first replay took, and those that try names together.
        let (mut first, mut trials) = (None, Duration::ZERO);
        let kept = history::settle(history, self.timeout, |trial, timeout| {
            let started = dutchman_core::time::Instant::now();
            let replay = || {
                if self.memory_refusal().is_some() {
                    return None;
                }
                let cli = self.selected_evaluator(&self.verification).ok()?;
                let design = self
                    .history_design(model, trial, step, Live::History, false)
                    .ok()?;
                let _checking = progress.map(|p| {
                    p.step(
                        dutchman_core::StepKind::CheckingHistory,
                        Some(&model.name),
                        Some(timeout),
                        Some(work::TRANSPORT_STOP),
                    )
                });
                verify::replay(cli.as_ref(), timeout, &design).1
            };
            let bodies = replay();
            let took = started.elapsed();
            if first.is_none() {
                first = Some(took);
            } else {
                trials = trials.saturating_add(took);
            }
            (bodies, took)
        });
        if kept > 0 {
            let late = first
                .filter(|first| !first.is_zero())
                .is_some_and(|first| trials >= history::names_time(first, self.timeout));
            let why = if late {
                format!(
                    "; {}",
                    evaluator::ran_out(first.unwrap_or_default() + trials)
                )
            } else {
                String::new()
            };
            report.push(
                Severity::Info,
                HISTORY,
                format!(
                    "{kept} feature value(s) kept as numbers: not confirmed to rebuild the same \
                     with the parameter's name{why}"
                ),
            );
        }
    }

    /// Whether each cut of the step over several sketches whose last cut is `id` meets a wall
    /// that no other cut of the step removes. Each cut is replayed alone on the bodies before
    /// the step, and its volume is compared with the one all the cuts leave.
    fn next_group(
        &self,
        model: &Model,
        history: &history::History,
        id: u64,
        step: &str,
    ) -> Result<history::infer::Fit, String> {
        use history::infer::{Fit, Measure};
        let missing = "the cuts of its sketches are not in the history";
        let cuts = history.next_groups.get(&id).ok_or(missing)?;
        if cuts.len() > history::MAX_GROUP {
            return Ok(Fit::Exhausted(format!(
                "a step with more than {} cuts to the next face over several sketches is not supported yet",
                history::MAX_GROUP
            )));
        }
        let evaluator = self
            .selected_evaluator(&self.verification)
            .map_err(|_| "result verification is unavailable".to_owned())?;
        fn row_id(row: &Value) -> Option<u64> {
            row.get("id").and_then(Value::as_u64)
        }
        let mut prefix = through_last(history, &[id]).unwrap_or_else(|| history.clone());
        let rows = std::mem::take(&mut prefix.features);
        // The volume of all bodies when only the cuts in `kept` run, or the step that fails.
        let mut volume = |kept: &[u64]| -> Result<Result<f64, String>, String> {
            prefix.features = rows
                .iter()
                .filter(|row| {
                    row_id(row).is_none_or(|row| !cuts.contains(&row) || kept.contains(&row))
                })
                .cloned()
                .collect();
            let design = self
                .history_design(model, &prefix, step, Live::History, false)
                .map_err(|_| "the result could not be prepared for verification".to_owned())?;
            let (outcome, bodies) = verify::replay(evaluator.as_ref(), self.timeout, &design);
            match outcome {
                verify::Outcome::Matches => bodies
                    .and_then(|bodies| bodies.iter().map(|body| body.volume).sum::<Option<f64>>())
                    .map(Ok)
                    .ok_or_else(|| "a body has no measured volume at this step".to_owned()),
                verify::Outcome::Differs(why) => Ok(Err(why)),
                verify::Outcome::Unverified(why) => Err(why),
            }
        };
        let whole = volume(&[])??;
        let mut alone = Vec::with_capacity(cuts.len());
        for cut in cuts {
            let name = rows
                .iter()
                .find(|row| row_id(row) == Some(*cut))
                .and_then(|row| row.get("name"))
                .and_then(Value::as_str)
                .ok_or(missing)?;
            match volume(&[*cut])? {
                Ok(left) => alone.push((name.to_owned(), left)),
                Err(why) => {
                    return Ok(Fit::Differs(format!(
                        "\"{name}\" cannot be cut on its own, so nothing shows the face where it ends: {why}"
                    )))
                }
            }
        }
        let after = volume(cuts)??;
        Ok(match history::group_differs(whole, &alone, after)? {
            Some(why) => Fit::Differs(why),
            None => Fit::Matches(Measure {
                against: dutchman_core::InferredAgainst::OriginalShape,
                deviation: None,
            }),
        })
    }

    /// Whether the cuts of the step whose last cut is `id`, ended at the next face, leave the
    /// bodies they leave when they run through everything. Both are replayed from the bodies
    /// rebuilt before the step, so no later step is needed.
    fn next_witness(
        &self,
        model: &Model,
        history: &history::History,
        id: u64,
        step: &str,
    ) -> Result<history::infer::Fit, String> {
        use history::infer::{Fit, Measure};
        let cuts = history
            .next_groups
            .get(&id)
            .cloned()
            .unwrap_or_else(|| vec![id]);
        let through = through_last(history, &[id]).unwrap_or_else(|| history.clone());
        let mut next = through.clone();
        if !history::end_at_next(&mut next, &cuts) {
            return Ok(Fit::Unknown);
        }
        let evaluator = self
            .selected_evaluator(&self.verification)
            .map_err(|_| "result verification is unavailable".to_owned())?;
        let volumes =
            |prefix: &history::History| self.body_volumes(model, prefix, step, evaluator.as_ref());
        // SolidCraft refuses To Next where part of the profile has no next face.
        let ended = match volumes(&next)? {
            Ok(ended) => ended,
            Err(why) => return Ok(Fit::Differs(why)),
        };
        let whole = volumes(&through)??;
        Ok(match history::material_differs(&whole, &ended) {
            Some(why) => Fit::Differs(why),
            None => Fit::Matches(Measure {
                against: dutchman_core::InferredAgainst::OriginalShape,
                deviation: None,
            }),
        })
    }

    /// The volume of each body `prefix` rebuilds, or why one of its steps fails.
    fn body_volumes(
        &self,
        model: &Model,
        prefix: &history::History,
        step: &str,
        evaluator: &dyn evaluator::SolidCraftEvaluator,
    ) -> Result<Result<Vec<f64>, String>, String> {
        let design = self
            .history_design(model, prefix, step, Live::History, false)
            .map_err(|_| "the result could not be prepared for verification".to_owned())?;
        let (outcome, bodies) = verify::replay(evaluator, self.timeout, &design);
        match outcome {
            verify::Outcome::Matches => bodies
                .and_then(|bodies| {
                    bodies
                        .iter()
                        .map(|body| body.volume)
                        .collect::<Option<Vec<_>>>()
                })
                .map(Ok)
                .ok_or_else(|| "a body has no measured volume at this step".to_owned()),
            verify::Outcome::Differs(why) => Ok(Err(why)),
            verify::Outcome::Unverified(why) => Err(why),
        }
    }

    /// Whether the cut `id`, through everything, cuts only the first stretch of material ahead
    /// of its sketch ([`history::first_stretch_differs`]).
    fn next_stretch(
        &self,
        model: &Model,
        history: &history::History,
        id: u64,
        step: &str,
    ) -> Result<history::infer::Fit, String> {
        use history::infer::{Fit, Measure};
        let Some(&(origin, normal)) = history.next_planes.get(&id) else {
            return Ok(Fit::Unknown);
        };
        let through = through_last(history, &[id]).unwrap_or_else(|| history.clone());
        let Some(way) = cut_way(&through, id) else {
            return Ok(Fit::Unknown);
        };
        let evaluator = self
            .selected_evaluator(&self.verification)
            .map_err(|_| "result verification is unavailable".to_owned())?;
        let reach = self.reach_ahead(
            model,
            &through,
            step,
            evaluator.as_ref(),
            (origin, normal.map(|axis| axis * way)),
        )?;
        let whole = self.body_volumes(model, &through, step, evaluator.as_ref())??;
        let why = history::first_stretch_differs(&whole, reach, &mut |ahead, to_next| {
            let mut moved = through.clone();
            if !history::start_at(&mut moved, id, ahead * way, to_next) {
                return Err("the cut cannot be started away from its sketch".to_owned());
            }
            self.body_volumes(model, &moved, step, evaluator.as_ref())
        })?;
        Ok(match why {
            Some(why) => Fit::Differs(why),
            None => Fit::Matches(Measure {
                against: dutchman_core::InferredAgainst::OriginalShape,
                deviation: None,
            }),
        })
    }

    /// How far the bodies before the last feature of `through` lie ahead of a plane, given by a
    /// point and the direction of travel.
    fn reach_ahead(
        &self,
        model: &Model,
        through: &history::History,
        step: &str,
        evaluator: &dyn evaluator::SolidCraftEvaluator,
        (origin, travel): ([f64; 3], [f64; 3]),
    ) -> Result<f64, String> {
        let mut before = through.clone();
        before.features.pop();
        let bodies = self.placed_bodies(model, &before, step, evaluator)??;
        let mut reach = 0.0_f64;
        for body in bodies {
            let (Some(center), Some(lengths)) = (body.center, body.lengths) else {
                return Err("a body before the cut has no measured size".to_owned());
            };
            let mut far = 0.0;
            for (((center, length), origin), travel) in
                center.into_iter().zip(lengths).zip(origin).zip(travel)
            {
                far += (center - origin) * travel + (length * travel).abs() / 2.0;
            }
            reach = reach.max(far);
        }
        Ok(reach)
    }

    /// The bodies `prefix` rebuilds, or why one of its steps fails.
    fn placed_bodies(
        &self,
        model: &Model,
        prefix: &history::History,
        step: &str,
        evaluator: &dyn evaluator::SolidCraftEvaluator,
    ) -> Result<Result<Vec<verify::Placed>, String>, String> {
        let design = self
            .history_design(model, prefix, step, Live::History, false)
            .map_err(|_| "the result could not be prepared for verification".to_owned())?;
        let (outcome, bodies) = verify::replay(evaluator, self.timeout, &design);
        match outcome {
            verify::Outcome::Matches => bodies
                .map(Ok)
                .ok_or_else(|| "the bodies were not measured".to_owned()),
            verify::Outcome::Differs(why) | verify::Outcome::Unverified(why) => Ok(Err(why)),
        }
    }

    /// Writes the cut `id` to end at the flat face it leaves the material through, where the
    /// bodies before it show that this is the cut to the next face: both leave the same bodies.
    /// From a sketch outside the bodies, the two are compared from just past the first face.
    fn next_exit(
        &self,
        model: &Model,
        history: &mut history::History,
        id: u64,
        step: &str,
    ) -> Result<history::infer::Fit, String> {
        use history::infer::{Fit, Measure};
        let Some(&(origin, normal)) = history.next_planes.get(&id) else {
            return Ok(Fit::Unknown);
        };
        let through = through_last(history, &[id]).unwrap_or_else(|| history.clone());
        let Some(way) = cut_way(&through, id) else {
            return Ok(Fit::Unknown);
        };
        let travel = normal.map(|axis| axis * way);
        let before = through
            .features
            .len()
            .checked_sub(2)
            .and_then(|at| through.features.get(at))
            .and_then(|row| row.get("id"))
            .and_then(Value::as_u64);
        let Some(before) = before else {
            return Ok(Fit::Unknown);
        };
        let evaluator = self
            .selected_evaluator(&self.verification)
            .map_err(|_| "result verification is unavailable".to_owned())?;
        let bodies =
            |prefix: &history::History| self.placed_bodies(model, prefix, step, evaluator.as_ref());
        let mut next = through.clone();
        if !history::end_at_next(&mut next, &[id]) {
            return Ok(Fit::Unknown);
        }
        let mut reference = bodies(&next)?;
        // Set where the sketch lies outside the bodies.
        let mut start = None;
        if matches!(&reference, Err(why) if why.contains(history::STARTS_OUTSIDE)) {
            let reach =
                self.reach_ahead(model, &through, step, evaluator.as_ref(), (origin, travel))?;
            let whole = self.body_volumes(model, &through, step, evaluator.as_ref())??;
            let found = history::first_face(&whole, reach, &mut |ahead, to_next| {
                let mut moved = through.clone();
                if !history::start_at(&mut moved, id, ahead * way, to_next) {
                    return Err("the cut cannot be started away from its sketch".to_owned());
                }
                self.body_volumes(model, &moved, step, evaluator.as_ref())
            })?;
            let Some((past, _)) = found else {
                return Ok(Fit::Differs(history::NO_ENTRY.to_owned()));
            };
            next = through.clone();
            if !history::start_at(&mut next, id, past * way, true) {
                return Ok(Fit::Unknown);
            }
            start = Some(past * way);
            reference = bodies(&next)?;
            if matches!(&reference, Err(why) if why.contains(history::STARTS_OUTSIDE)) {
                return Ok(Fit::Differs(history::NO_ENTRY.to_owned()));
            }
        }
        let reference = match reference {
            Ok(bodies) => bodies,
            Err(why) => return Ok(Fit::Differs(why)),
        };
        let design = self
            .history_design(model, &next, step, Live::History, false)
            .map_err(|_| "the result could not be prepared for verification".to_owned())?;
        let mut steps = verify::replay_edges(
            evaluator.as_ref(),
            self.timeout,
            &design,
            &[before, id],
            true,
            false,
        )?
        .into_iter();
        let (Some(had), Some(left)) = (steps.next(), steps.next()) else {
            return Ok(Fit::Unknown);
        };
        let Some(point) = history::exit_point(&had?.faces, &left?.faces, travel) else {
            return Ok(Fit::Differs(history::NO_EXIT.to_owned()));
        };
        let mut ended = through.clone();
        if !history::end_to(&mut ended, id, point) {
            return Ok(Fit::Unknown);
        }
        let mut compared = ended.clone();
        if let Some(offset) = start {
            if !history::start_at(&mut compared, id, offset, false) {
                return Ok(Fit::Unknown);
            }
        }
        match bodies(&compared)? {
            Ok(bodies) if history::same_bodies(&reference, &bodies) => {}
            Ok(_) => return Ok(Fit::Differs(history::EXIT_DIFFERS.to_owned())),
            Err(why) => return Ok(Fit::Differs(why)),
        }
        // From the sketch itself the cut also takes the sliver before the start compared
        // from, and never more than the cut through everything.
        if start.is_some() {
            let total = |bodies: &[verify::Placed]| {
                bodies.iter().map(|body| body.volume).sum::<Option<f64>>()
            };
            let all = bodies(&through)??;
            let written = match bodies(&ended)? {
                Ok(bodies) => bodies,
                Err(why) => return Ok(Fit::Differs(why)),
            };
            let between = total(&all)
                .zip(total(&written))
                .zip(total(&reference))
                .is_some_and(|((all, written), reference)| {
                    let noise = reference.abs() * 1e-9;
                    all - noise <= written && written <= reference + noise
                });
            if !between {
                return Ok(Fit::Differs(history::EXIT_DIFFERS.to_owned()));
            }
        }
        if !history::end_to(history, id, point) {
            return Ok(Fit::Unknown);
        }
        Ok(Fit::Matches(Measure {
            against: dutchman_core::InferredAgainst::OriginalShape,
            deviation: None,
        }))
    }

    /// Compares the box of all bodies after the step `id` with the box the file stores there.
    fn step_box_fit(
        &self,
        model: &Model,
        history: &history::History,
        id: u64,
        step: &str,
        stored: dutchman_core::design_history::states::measures::Corners,
    ) -> Result<history::infer::Fit, String> {
        use history::infer::{Fit, Measure};
        let prefix = through_last(history, &[id]);
        let prefix = prefix.as_ref().unwrap_or(history);
        let evaluator = self
            .selected_evaluator(&self.verification)
            .map_err(|_| "result verification is unavailable".to_owned())?;
        let design = self
            .history_design(model, prefix, step, Live::History, false)
            .map_err(|_| "the result could not be prepared for verification".to_owned())?;
        let Some(bodies) = verify::states::replay(evaluator.as_ref(), self.timeout, &design) else {
            return Ok(Fit::Unknown);
        };
        Ok(match verify::states::step_box_differs(stored, &bodies) {
            Some(why) => Fit::Differs(why),
            None => Fit::Matches(Measure {
                against: dutchman_core::InferredAgainst::OriginalShape,
                deviation: None,
            }),
        })
    }

    /// Builds the region of the open profile cut `id` again from the bodies before it, measured
    /// on SolidCraft's replay, when their size decides its outline.
    fn measure_region(
        &self,
        model: &Model,
        history: &mut history::History,
        id: u64,
        step: &str,
        cli: std::sync::Arc<dyn evaluator::SolidCraftEvaluator>,
        work: &work::Budget,
    ) -> Result<(), String> {
        let Some(at) = history.features.iter().position(|feature| {
            feature.get("id").and_then(Value::as_u64) == Some(id) && history::is_unmeasured(feature)
        }) else {
            return Ok(());
        };
        let mut prefix = history.clone();
        prefix.features.truncate(at);
        let design = self
            .history_design(model, &prefix, step, Live::History, false)
            .map_err(|_| "the result could not be prepared for verification".to_owned())?;
        let cli = evaluator::Counted {
            evaluator: cli.as_ref(),
            work,
        };
        let (outcome, bodies, _) = verify::replay_named(&cli, self.timeout, &design);
        if let verify::Outcome::Differs(why) | verify::Outcome::Unverified(why) = outcome {
            return Err(why);
        }
        let bodies = bodies.ok_or("the outside cut has no measured input body")?;
        history::rebuild_outside(history, at, &bodies)
    }

    /// Proves an estimated outside-cut region without a recorded result: the bodies before the
    /// cut, measured on SolidCraft's replay, lie inside the region, so nothing is left outside it.
    fn outside_contained(
        &self,
        model: &Model,
        history: &mut history::History,
        id: u64,
        step: &str,
        cli: std::sync::Arc<dyn evaluator::SolidCraftEvaluator>,
        work: &work::Budget,
    ) -> Result<history::infer::Fit, String> {
        let unprepared = |_| "the result could not be prepared for verification".to_owned();
        let missing = "no recorded result body at this step";
        let budget = self.timeout;
        let cli = evaluator::Counted {
            evaluator: cli.as_ref(),
            work,
        };
        let at = history
            .features
            .iter()
            .position(|feature| feature.get("id").and_then(Value::as_u64) == Some(id))
            .ok_or(missing)?;
        let cut = history.features.get(at).ok_or(missing)?;
        let several = cut.get(history::SEVERAL_RESULT).is_some();
        let Some(bounds) = cut.get(history::OUTSIDE_BOUNDS) else {
            // The last of several sweeps can cut a closed profile, which needs no region.
            return if several {
                self.replays_through(model, history, at, step, &cli, true)
            } else {
                Err(missing.to_owned())
            };
        };
        let mut prefix = history.clone();
        prefix.features.truncate(at);
        let design = self
            .history_design(model, &prefix, step, Live::History, false)
            .map_err(unprepared)?;
        let (outcome, bodies, names) = verify::replay_named(&cli, budget, &design);
        if let verify::Outcome::Differs(why) | verify::Outcome::Unverified(why) = outcome {
            return Err(why);
        }
        let proof = verify::outside_contained(
            bounds,
            cut.get(history::OUTSIDE_TARGETS),
            bodies.as_deref(),
            names.as_deref(),
        );
        match proof {
            Err(why) if why == verify::OUTSIDE_TOO_SMALL => {
                history::rebuild_outside(
                    history,
                    at,
                    bodies
                        .as_deref()
                        .ok_or("the outside cut has no measured input body")?,
                )?;
                let cut = history.features.get(at).ok_or(missing)?;
                verify::outside_contained(
                    cut.get(history::OUTSIDE_BOUNDS).ok_or(missing)?,
                    cut.get(history::OUTSIDE_TARGETS),
                    bodies.as_deref(),
                    names.as_deref(),
                )?;
            }
            other => other?,
        }
        same_open_cut_body(history, at, bodies.as_deref(), names.as_deref())?;
        self.replays_through(model, history, at, step, &cli, several)
    }

    /// Checks that SolidCraft replays the history through the feature at `at`, and with
    /// `leaves_body` that a body is left there.
    fn replays_through(
        &self,
        model: &Model,
        history: &history::History,
        at: usize,
        step: &str,
        cli: &dyn evaluator::SolidCraftEvaluator,
        leaves_body: bool,
    ) -> Result<history::infer::Fit, String> {
        let mut prefix = history.clone();
        prefix.features.truncate(at.saturating_add(1));
        let design = self
            .history_design(model, &prefix, step, Live::History, false)
            .map_err(|_| "the result could not be prepared for verification".to_owned())?;
        let (outcome, bodies) = verify::replay(cli, self.timeout, &design);
        match outcome {
            verify::Outcome::Matches
                if leaves_body && bodies.as_deref().is_none_or(<[_]>::is_empty) =>
            {
                Err("the cuts of its sketches together leave no body".to_owned())
            }
            verify::Outcome::Matches => Ok(history::infer::Fit::Matches(history::infer::Measure {
                against: dutchman_core::InferredAgainst::StoredBodies,
                deviation: None,
            })),
            verify::Outcome::Differs(why) | verify::Outcome::Unverified(why) => Err(why),
        }
    }

    /// Count evaluator calls across original, replay and surface measurements.
    #[allow(clippy::too_many_arguments)]
    fn bounded_profile_check(
        &self,
        model: &Model,
        prefix: &history::History,
        step: &str,
        stored: Option<&[verify::StoredBody]>,
        final_state: bool,
        budget: Duration,
        progress: Option<&dutchman_core::Progress<'_>>,
    ) -> history::infer::Fit {
        let Ok(evaluator) = self.selected_evaluator(&self.verification) else {
            return history::infer::Fit::Unknown;
        };
        let mut writer = self.clone();
        let bounded = std::sync::Arc::new(evaluator::Budgeted::new(evaluator, budget));
        writer.evaluator = Some(bounded.clone());
        let fit = writer.profile_check(model, prefix, step, stored, final_state, true, progress);
        bounded
            .refusal()
            .map(history::infer::Fit::Exhausted)
            .unwrap_or(fit)
    }

    /// Measure an inferred profile with the same comparison used for unconfirmed whole-sketch
    /// profiles. Unknown measurements never confirm an inference. At the final body-building
    /// feature, compare the complete replay with the source as well; with `compare`, also load
    /// the source's solid beside a one-body replay for the distance between their surfaces.
    #[allow(clippy::too_many_arguments)]
    fn profile_check(
        &self,
        model: &Model,
        prefix: &history::History,
        step: &str,
        stored: Option<&[verify::StoredBody]>,
        final_state: bool,
        compare: bool,
        progress: Option<&dutchman_core::Progress<'_>>,
    ) -> history::infer::Fit {
        use dutchman_core::InferredAgainst;
        use history::infer::{Fit, Measure};
        if self.memory_refusal().is_some() {
            return Fit::Unknown;
        }
        let Ok(cli) = self.selected_evaluator(&self.verification) else {
            return Fit::Unknown;
        };
        let _measuring = progress.map(|p| p.measuring());
        let Ok(design) = self.history_design(model, prefix, step, Live::History, false) else {
            return Fit::Unknown;
        };
        if final_state {
            return match self.check_measurements(model, prefix, step, &design, progress, compare) {
                Ok(verify::Outcome::Matches) => {
                    let one_body = solid_bodies(model) == 1 && sheet_bodies(model) == 0;
                    let deviation = if compare {
                        if !one_body {
                            return Fit::Unknown;
                        }
                        let Some(deviation) =
                            verify::deviation(cli.as_ref(), self.timeout, &design, prefix.next_id)
                                .filter(|deviation| deviation.faces.is_some())
                        else {
                            return Fit::Unknown;
                        };
                        Some(deviation)
                    } else {
                        None
                    };
                    Fit::Matches(Measure {
                        against: InferredAgainst::OriginalShape,
                        deviation,
                    })
                }
                Ok(verify::Outcome::Differs(why)) => Fit::Differs(why),
                Ok(verify::Outcome::Unverified(_)) | Err(_) => Fit::Unknown,
            };
        }
        let Some(stored) = stored.filter(|stored| !stored.is_empty()) else {
            return Fit::Unknown;
        };
        let (outcome, bodies) = verify::replay(cli.as_ref(), self.timeout, &design);
        match (outcome, bodies) {
            (verify::Outcome::Matches, Some(bodies))
                if bodies
                    .iter()
                    .all(|body| body.center.is_some() && body.size.is_some()) =>
            {
                match verify::profile_bodies_differ(Some(stored), Some(&bodies)) {
                    None => Fit::Matches(Measure {
                        against: InferredAgainst::StoredBodies,
                        deviation: None,
                    }),
                    Some(why) => Fit::Differs(why),
                }
            }
            (verify::Outcome::Differs(why), _) => Fit::Differs(why),
            _ => Fit::Unknown,
        }
    }

    /// Count the regions the written sketch has. `sketch.inspect` supplies centroids,
    /// which do not prove interior selections, so these regions cannot yet be inferred.
    fn sketch_regions(
        &self,
        model: &Model,
        prefix: &history::History,
        step: &str,
        sketch: u64,
        budget: Duration,
    ) -> Option<usize> {
        if self.memory_refusal().is_some() {
            return None;
        }
        let cli = self.selected_evaluator(&self.verification).ok()?;
        let cli = evaluator::Budgeted::new(cli, budget);
        let design = self
            .history_design(model, prefix, step, Live::History, false)
            .ok()?;
        let script = [json!({"command": "sketch.inspect", "params": {"sketch": sketch}})];
        let results = cli
            .run(&design, &script, self.timeout, "sketch regions")
            .ok()?;
        Some(results.first()?.get("profiles")?.as_array()?.len())
    }

    /// A complete history keeps a step that may fill a hole only when the final shape proves
    /// it, or the state the source stores after that step. True when the history was cut.
    fn stop_unverified_holes(
        &self,
        model: &Model,
        mapping: &mut history::Mapping,
        checked: Option<&verify::Outcome>,
        stored: &DesignStates<'_>,
        step: &str,
    ) -> bool {
        let unproven = mapping.result.as_ref().is_ok_and(|history| {
            history.stop.is_none() && history.first_unproven_holes(&Default::default()).is_some()
        });
        // A replay that differs is cut by the partial history's own check.
        if !unproven || matches!(checked, Some(verify::Outcome::Differs(_))) {
            return false;
        }
        if matches!(checked, Some(verify::Outcome::Matches))
            && mapping
                .result
                .as_ref()
                .is_ok_and(|history| self.final_shape_proves_holes(model, history, step))
        {
            return false;
        }
        if self.selected_evaluator(&self.verification).is_ok() {
            history::stored_states::measure(mapping, stored, model);
        }
        let walk = mapping
            .result
            .as_ref()
            .ok()
            .map(|history| self.state_walk(model, history, step));
        stop_unproven_holes(mapping, walk.as_ref())
    }

    /// Whether a conversion can compare a pattern's copies with the original: verification is
    /// on, and there is a SolidCraft to ask.
    pub(crate) fn compares_copies(&self) -> bool {
        self.selected_evaluator(&self.verification).is_ok()
    }

    /// The source features of the patterns written with an unknown compute option whose copies
    /// nothing bears out: neither the finished solids nor the state stored after the pattern.
    /// With each, whether its stored result may stand in: the finished check matched, or the
    /// stored states confirm every step before it that builds a body. Else the difference may
    /// be an earlier step's, which an import would cover.
    fn unproven_copies(
        &self,
        model: &Model,
        mapping: &mut history::Mapping,
        checked: Option<&verify::Outcome>,
        stored: &DesignStates<'_>,
        step: &str,
    ) -> Vec<(String, bool)> {
        let Ok(history) = &mapping.result else {
            return Vec::new();
        };
        if history.copies_unknown.is_empty()
            || history.stop.is_none()
                && matches!(checked, Some(verify::Outcome::Matches))
                && self.final_shape_proves_holes(model, history, step)
        {
            return Vec::new();
        }
        if self.selected_evaluator(&self.verification).is_ok() {
            history::stored_states::measure(mapping, stored, model);
        }
        let Ok(history) = &mapping.result else {
            return Vec::new();
        };
        let walk = self.state_walk(model, history, step);
        let matched = matches!(checked, Some(verify::Outcome::Matches));
        let steps = history::stored_states::steps(history);
        history
            .unproven_copies(&walk.holes_proven)
            .into_iter()
            .map(|feature| {
                let row = mapping
                    .features
                    .iter()
                    .position(|outcome| outcome.source_id.as_deref() == Some(feature.as_str()));
                let may_import = matched
                    || row.is_some_and(|row| {
                        steps
                            .iter()
                            .filter(|(_, earlier)| *earlier < row)
                            .all(|(_, earlier)| walk.confirmed.contains(earlier))
                    });
                (feature, may_import)
            })
            .collect()
    }

    /// Whether the finished history gives the source's solids face for face, so no hole of a
    /// sketch was filled. The ordinary check of a replay doesn't compare face counts.
    fn final_shape_proves_holes(
        &self,
        model: &Model,
        history: &history::History,
        step: &str,
    ) -> bool {
        if self.memory_refusal().is_some() {
            return false;
        }
        let Ok(cli) = self.selected_evaluator(&self.verification) else {
            return false;
        };
        let written = self.history_design(model, history, step, Live::History, false);
        let original = self.history_design(model, history, step, Live::Original, false);
        match (written, original) {
            (Ok(written), Ok(original)) => {
                verify::states::same_solids(cli.as_ref(), self.timeout, &written, &original)
            }
            _ => false,
        }
    }

    /// Takes the source's stored states for a history [`Self::partial`] is about to check.
    fn measure_states(
        &self,
        mapping: &mut history::Mapping,
        checked: Option<&verify::Outcome>,
        stored: &DesignStates<'_>,
        part: &Model,
    ) {
        let partial = matches!(checked, Some(verify::Outcome::Differs(_)))
            || mapping
                .result
                .as_ref()
                .is_ok_and(|history| history.stop.is_some());
        // Whether such a split stays depends on which states are stored, also without a check.
        let asked = || {
            mapping
                .result
                .as_ref()
                .is_ok_and(|history| !history.splits_beyond_tool.is_empty())
        };
        if partial && (asked() || self.selected_evaluator(&self.verification).is_ok()) {
            history::stored_states::measure(mapping, stored, part);
        }
    }

    /// Keeps the prefix before SolidCraft's first error or a measured geometry difference,
    /// and says which kept features nothing compared with the source. `evaluator` is the one the
    /// import check uses next, so that it can take over an evaluation of the same bytes.
    #[allow(clippy::too_many_arguments)]
    fn partial(
        &self,
        model: &Model,
        mapping: &mut history::Mapping,
        step: &str,
        why: Option<String>,
        report: &mut Report,
        progress: Option<&dutchman_core::Progress<'_>>,
        evaluator: Option<&std::sync::Arc<dyn SolidCraftEvaluator>>,
    ) -> Result<Check, Error> {
        let mut compared = Compared::default();
        // What `partial_prefix` may cut, kept while an offset cylinder still needs confirming.
        let before = mapping
            .result
            .as_ref()
            .is_ok_and(|history| history.first_offset_cylinder(&Default::default()).is_some())
            .then(|| mapping.clone());
        let mut notes = Report::default();
        let mut check = self.partial_prefix(
            model,
            mapping,
            step,
            why,
            &mut notes,
            progress,
            evaluator,
            &mut compared,
        )?;
        let unconfirmed = before.and_then(|before| {
            let history = before.result.as_ref().ok()?;
            let (row, why) = history.first_offset_cylinder(&compared.confirmed)?;
            Some((before, row, why))
        });
        if let Some((before, row, why)) = unconfirmed {
            // The history stops before it, as before such offsets were written, and the
            // steps before it are compared on their own.
            *mapping = before;
            history::shorten(mapping, row, why);
            compared = Compared::default();
            notes = Report::default();
            check = self.partial_prefix(
                model,
                mapping,
                step,
                None,
                &mut notes,
                progress,
                evaluator,
                &mut compared,
            )?;
        }
        // Each cut takes at least that step, so this ends.
        while matches!(check, Check::Partial(_))
            && (unconfirmed_offset_stop(mapping, &compared.confirmed)
                || unconfirmed_resize_stop(mapping, &compared.confirmed)
                || split_beyond_tool_stop(mapping, &compared))
        {
            compared = Compared::default();
            check = self.partial_prefix(
                model,
                mapping,
                step,
                None,
                &mut notes,
                progress,
                evaluator,
                &mut compared,
            )?;
        }
        report.append(notes);
        let Check::Partial(message) = check else {
            return Ok(check);
        };
        let unchecked = history::mark_unchecked(mapping, &compared.confirmed);
        let message = match history::mark_unchecked_corners(mapping, &compared.confirmed) {
            0 => message,
            1 => format!(
                "{message}; 1 sheet-metal corner was read as changing no shape, and its body \
                 could not be compared with the original"
            ),
            n => format!(
                "{message}; {n} sheet-metal corners were read as changing no shape, and their \
                 bodies could not be compared with the original"
            ),
        };
        let message = match history::mark_unchecked_closed_corners(mapping, &compared.confirmed) {
            0 => message,
            1 => format!(
                "{message}; 1 closed corner was written with its flanges, and its body could \
                 not be compared with the original"
            ),
            n => format!(
                "{message}; {n} closed corners were written with their flanges, and their \
                 bodies could not be compared with the original"
            ),
        };
        let message = compared.unsure.iter().fold(message, |message, why| {
            format!(
                "{message}; {why}, but the state the source stores there can lack its last changes"
            )
        });
        Ok(Check::Partial(match unchecked {
            0 if compared.finished => {
                format!("{message}; the bodies they make match the original's finished bodies")
            }
            // Said only here: a count of 0 without a comparison proves nothing.
            0 if !compared.confirmed.is_empty() => format!(
                "{message}; the bodies they make match the ones the original stores at that point"
            ),
            0 => message,
            1 => format!(
                "{message}; the position and shape of 1 rebuilt feature could not be confirmed \
                 against the original"
            ),
            n => format!(
                "{message}; the position and shape of {n} rebuilt features could not be \
                 confirmed against the original"
            ),
        }))
    }

    /// [`Self::partial_prefix_once`], keeping what the history held before a chamfer could take
    /// its side from its stored state. Where the cut falls on such a chamfer or before it, the
    /// history instead stops at the chamfer, as it did when that side was unknown, and is
    /// checked again.
    #[allow(clippy::too_many_arguments)]
    fn partial_prefix(
        &self,
        model: &Model,
        mapping: &mut history::Mapping,
        step: &str,
        why: Option<String>,
        report: &mut Report,
        progress: Option<&dutchman_core::Progress<'_>>,
        evaluator: Option<&std::sync::Arc<dyn SolidCraftEvaluator>>,
        compared: &mut Compared,
    ) -> Result<Check, Error> {
        let before = mapping
            .result
            .as_ref()
            .ok()
            .and_then(|history| {
                let stored = history.stored_side.clone()?;
                history.keeps(stored.0).then_some(stored)
            })
            .map(|stored| (stored, mapping.clone()));
        let mut notes = Report::default();
        let check = self.partial_prefix_once(
            model, mapping, step, why, &mut notes, progress, evaluator, compared,
        )?;
        if let Some(((row, reason), before)) = before {
            if !mapping.result.as_ref().is_ok_and(|kept| kept.keeps(row)) {
                *mapping = before;
                history::shorten(mapping, row, reason);
                *compared = Compared::default();
                return self.partial_prefix_once(
                    model, mapping, step, None, report, progress, evaluator, compared,
                );
            }
        }
        report.append(notes);
        Ok(check)
    }

    /// [`Self::partial`]'s check. `compared` takes the source rows whose bodies were measured
    /// against the source's: each step that matches the state stored after it, and all kept ones
    /// when every body they make matches the ones stored at that point. Replaying successfully
    /// cannot establish that a differing body is correct.
    #[allow(clippy::too_many_arguments)]
    fn partial_prefix_once(
        &self,
        model: &Model,
        mapping: &mut history::Mapping,
        step: &str,
        why: Option<String>,
        report: &mut Report,
        progress: Option<&dutchman_core::Progress<'_>>,
        evaluator: Option<&std::sync::Arc<dyn SolidCraftEvaluator>>,
        compared: &mut Compared,
    ) -> Result<Check, Error> {
        // Only the check of a whole history builds the mirror image of a twist. Neither a stored
        // state nor a matching center rules it out here. A difference that was measured with such
        // a step then says nothing about the steps that are left.
        let why = if unproven_sense_stop(mapping, why.as_deref()) {
            None
        } else {
            why
        };
        let calls = work::Budget::calls(self.timeout, "partial-prefix evaluator calls");
        let mut checkpoint_verified = false;
        let mut final_difference = None;
        // The source's own states are compared with the replay once: cutting the history
        // afterwards changes none of the steps before the cut.
        let mut walked: Option<StateWalk> = None;
        // Whether a confirmed last step was given up for the whole replay: once is enough to
        // tell whether that step was the reason.
        let mut stepped_back = false;
        // The rows kept because the bodies they leave match the original's finished ones.
        let mut finished: Option<history::Confirmed> = None;
        // Whether the kept steps end at one after which the replay holds exactly what the source
        // shows, though nothing says that the source shows every body.
        let mut shown = false;
        // Where the replay still differs after a blend took its listed edges only, and nothing
        // names the step, the history stops at that blend.
        let mut before_listed: Option<Unlisted> = None;
        if let Some(why) = why {
            let error = why
                .strip_prefix("replay differs (")
                .and_then(|s| s.strip_suffix(')'))
                .unwrap_or(&why);
            let whole = mapping.result.as_ref().is_ok_and(|h| h.stop.is_none());
            let error = &self.listed_only_reason(model, mapping, error);
            // An original that opens as an open shell is no proof against a replay.
            let open = verify::original_is_open(error);
            let identified =
                self.retry_listed_only(model, mapping, error, report, &mut before_listed)
                    || self.stop_replay(mapping, error, report);
            // An unverified pattern is represented as a replay difference so its
            // original stays visible; it is not a measured geometry mismatch.
            let measured = why.starts_with("replay differs (")
                && !open
                && !error.starts_with("the pattern instance set could not be verified:");
            if !identified && measured {
                let walk = mapping
                    .result
                    .as_ref()
                    .ok()
                    .map(|history| self.state_walk(model, history, step))
                    .unwrap_or_default();
                let stop = walk.stop.clone();
                walked = Some(walk);
                let some_bodies = mapping
                    .result
                    .as_ref()
                    .ok()
                    .filter(|_| whole && stop.is_none() && error.contains("bodies replayed, "))
                    .and_then(|history| self.some_bodies(model, history, step));
                if let Some((source, reason)) = stop {
                    report.push_coded(
                        Severity::Degraded,
                        model.name.as_str(),
                        "history/body-mismatch",
                        &reason,
                    );
                    history::shorten(mapping, source, reason);
                } else if let Some(note) = some_bodies {
                    if let Ok(history) = &mut mapping.result {
                        history.stop = Some(format!("{ALL_KEPT}{note}"));
                    }
                    compared.fewer_bodies = true;
                } else if Self::stop_after_confirmed(mapping, walked.as_ref(), &why) {
                    // The steps up to there were each compared with the source's own state.
                } else {
                    // Localize a complete replay mismatch before removing any history.
                    // Removing the first body here loses the checkpoints that can prove
                    // an earlier prefix and identify a later failing extent.
                    let stop = self
                        .selected_evaluator(&self.verification)
                        .ok()
                        .and_then(|cli| {
                            mapping.result.as_ref().ok().and_then(|history| {
                                let counted = evaluator::Counted {
                                    evaluator: cli.as_ref(),
                                    work: &calls,
                                };
                                self.checkpoint_stop(
                                    model,
                                    history,
                                    step,
                                    &counted,
                                    self.timeout,
                                    report,
                                )
                            })
                        });
                    if let Some(why) = calls.refusal() {
                        mapping.result = Err(why.clone());
                        return Ok(Check::Flattened(format!(
                            "no replayable prefix remains: {why}"
                        )));
                    }
                    if let Some(Some((source, reason))) = stop {
                        history::shorten(mapping, source, format!("{reason}; {why}"));
                        checkpoint_verified = true;
                        final_difference = Some(why);
                    } else if Self::stop_before_last(mapping, walked.as_ref(), &why) {
                        stepped_back = true;
                    } else {
                        let kept = match &mapping.result {
                            Ok(history) => self.kept_steps(model, history, step),
                            Err(_) => None,
                        };
                        match kept {
                            Some(Ok(kept)) => {
                                finished = Some(Self::keep_steps(mapping, kept, &why));
                            }
                            Some(Err(unconfirmed)) => Self::stop_geometry_difference(
                                mapping,
                                format!("{why}; no step could be confirmed: {unconfirmed}"),
                            ),
                            None => {
                                // Nothing names a step: give up edits from the end.
                                let confirmed = walked
                                    .as_ref()
                                    .map(|walk| walk.confirmed.clone())
                                    .unwrap_or_default();
                                // A step on the only body is the assumption that failed. The
                                // steps before it stay as they would without that step, marked
                                // as not compared.
                                if !only_body_stop(mapping, &confirmed) {
                                    final_difference = Some(why.clone());
                                    Self::omit_unexplained(mapping, walked.as_ref(), &why);
                                }
                            }
                        }
                    }
                }
            } else if !identified && !unconfirmed_stop(mapping, &Default::default()) {
                if let Ok(history) = &mut mapping.result {
                    history.stop = Some(if open && whole {
                        format!(
                            "{ALL_KEPT}not checked, because the original geometry does not \
                             open as a closed solid"
                        )
                    } else {
                        why
                    });
                }
            }
        }
        let cli = evaluator
            .cloned()
            .map(Ok)
            .unwrap_or_else(|| self.selected_evaluator(&self.verification));
        let _checking = progress.map(|p| {
            p.step(
                dutchman_core::StepKind::CheckingPrefix,
                Some(&model.name),
                Some(self.timeout),
                Some(work::TRANSPORT_STOP),
            )
        });
        let work = work::Budget::new(64, "partial-prefix verification");
        let shorter_prefixes = work::Budget::new(16, "shorter prefixes after a final difference");
        while let Ok(history) = &mapping.result {
            let summary = partial_summary(history);
            // The whole replay is known to differ and no checkpoint passed these edits, so
            // they stay only after a check. Without one, keep the imports and the sketches.
            let unproven = final_difference
                .clone()
                .filter(|_| !checkpoint_verified && has_body_edit(history));
            if let Some(why) = self.memory_refusal() {
                if let Some(difference) = unproven {
                    Self::stop_geometry_difference(mapping, difference);
                    continue;
                }
                if unproven_assumption_stop(mapping, walked.as_ref()) || unsided_stop(mapping, None)
                {
                    continue;
                }
                if stop_unproven_holes(mapping, walked.as_ref()) {
                    continue;
                }
                return Ok(Check::Partial(format!(
                    "{summary}; prefix unverified: {why}"
                )));
            }
            let cli = match &cli {
                Ok(cli) => cli,
                Err(why) => {
                    if unproven_assumption_stop(mapping, walked.as_ref())
                        || unsided_stop(mapping, None)
                    {
                        continue;
                    }
                    if stop_unproven_holes(mapping, walked.as_ref()) {
                        continue;
                    }
                    return Ok(Check::Partial(format!(
                        "{summary}; prefix unverified: {why}"
                    )));
                }
            };
            if let Err(why) = work.charge() {
                mapping.result = Err(why.clone());
                return Ok(Check::Flattened(format!(
                    "no replayable prefix remains: {why}"
                )));
            }
            let remaining = self.timeout;
            // SolidCraft computes an import it opens even when it is suppressed. Steps that
            // build no body have nothing to compare with the stored one, so their replay is
            // given the steps alone.
            let live = if history.builds_no_body() {
                Live::Whole
            } else {
                Live::History
            };
            let design = self.history_design(model, history, step, live, false)?;
            if let Some(why) = self.memory_refusal() {
                if let Some(difference) = unproven {
                    Self::stop_geometry_difference(mapping, difference);
                    continue;
                }
                if unproven_assumption_stop(mapping, walked.as_ref()) || unsided_stop(mapping, None)
                {
                    continue;
                }
                if stop_unproven_holes(mapping, walked.as_ref()) {
                    continue;
                }
                return Ok(Check::Partial(format!("{summary}; {why}")));
            }
            let counted = evaluator::Counted {
                evaluator: cli.as_ref(),
                work: &calls,
            };
            let (outcome, bodies, names) = verify::replay_named(&counted, remaining, &design);
            if let Some(why) = calls.refusal() {
                mapping.result = Err(why.clone());
                return Ok(Check::Flattened(format!(
                    "no replayable prefix remains: {why}"
                )));
            }
            match outcome {
                verify::Outcome::Matches => {
                    // A whole history that took listed edges here differed with them too, or
                    // the whole check would have kept it: stop at the blend SolidCraft refused.
                    if history.stop.is_none() && before_listed.is_some() {
                        self.stop_at_listed(mapping, &mut before_listed, report);
                        continue;
                    }
                    if walked.is_none() {
                        let walk = self.state_walk(model, history, step);
                        let stop = walk.stop.clone();
                        walked = Some(walk);
                        if let Some((source, reason)) = stop {
                            report.push_coded(
                                Severity::Degraded,
                                model.name.as_str(),
                                "history/body-mismatch",
                                &reason,
                            );
                            history::shorten(mapping, source, reason);
                            continue;
                        }
                    }
                    let stored = history.stored_bodies_at_end();
                    let differs = verify::bodies_differ(stored, bodies.as_deref());
                    // A whole-sketch profile of several stays only when the source's bodies
                    // at this point are known and the replay holds them.
                    let confirmed = differs.is_none() && stored.is_some() && bodies.is_some();
                    // A body without a center or box was not compared: that proves nothing.
                    let measured = confirmed
                        && stored.is_some_and(|stored| !stored.is_empty())
                        && bodies.as_ref().is_some_and(|bodies| {
                            bodies
                                .iter()
                                .all(|body| body.center.is_some() && body.size.is_some())
                        });
                    let whole = measured && verify::whole_shape_matches(stored, bodies.as_deref());
                    // The centers the source stores cannot tell a region chosen without proof
                    // from the right one when both are centered alike. The final shape can,
                    // where nothing after the prefix builds material. Where something may, it
                    // can still show that the prefix is in another place. Steps kept for their
                    // finished bodies have nothing left to compare, and what they lack is what
                    // was left out.
                    let conflict =
                        if differs.is_none() && finished.is_none() && !compared.fewer_bodies {
                            let budget = self.timeout;
                            self.prefix_conflict(model, history, step, &counted, budget)
                        } else {
                            None
                        };
                    if let Some(why) = calls.refusal() {
                        mapping.result = Err(why.clone());
                        return Ok(Check::Flattened(format!(
                            "no replayable prefix remains: {why}"
                        )));
                    }
                    // Final differences are not monotone: a later operation can repair an
                    // earlier one. Walk backwards and accept only positive evidence from the
                    // source at this endpoint. Without it, keep the imports and the sketches.
                    if let Some(why) = final_difference.as_ref().filter(|_| has_body_edit(history))
                    {
                        // A step no checkpoint passed also needs the recorded size and faces:
                        // a wrong symmetric step keeps every center.
                        shown = still_shown(history, walked.as_ref(), bodies.as_deref());
                        let matches = shown
                            || verify::bodies_match(stored, bodies.as_deref())
                                && (checkpoint_verified
                                    || verify::recorded_shape_matches(stored, bodies.as_deref()));
                        if !matches || conflict.is_some() {
                            if shorter_prefixes.charge().is_ok() {
                                Self::omit_unexplained(mapping, walked.as_ref(), why);
                            } else {
                                Self::stop_geometry_difference(mapping, why.clone());
                            }
                            continue;
                        }
                    }
                    // A Fusion design states the bodies step by step, so each step stands on
                    // its own: a later one that agrees says nothing about a region before it.
                    let rows = walked.as_ref().map(|walk| walk.confirmed.clone());
                    // Where the source states every body it has at this point and the replay
                    // holds more, a whole sketch may have built one the source doesn't have.
                    let surplus = !history.unconfirmed.is_empty()
                        && history::stored_states::steps(history)
                            .last()
                            .and_then(|(_, row)| history.stored_states.get(row))
                            .zip(bodies.as_ref())
                            .is_some_and(|(stored, bodies)| {
                                stored.complete
                                    && !stored.may_be_short
                                    && stored.bodies.len() < bodies.len()
                            });
                    if (!confirmed || surplus)
                        && unconfirmed_stop(mapping, &rows.unwrap_or_default())
                    {
                        continue;
                    }
                    // Matching centers cannot tell the two sides of a sheet apart.
                    if unsided_stop(mapping, bodies.as_deref()) {
                        continue;
                    }
                    // Stored centers can't show a filled hole: only the walk's volumes do.
                    if stop_unproven_holes(mapping, walked.as_ref()) {
                        continue;
                    }
                    let Ok(history) = &mapping.result else { break };
                    if !checkpoint_verified && (differs.is_some() || conflict.is_some()) {
                        let budget = self.timeout;
                        let stop =
                            self.checkpoint_stop(model, history, step, &counted, budget, report);
                        if let Some(why) = calls.refusal() {
                            mapping.result = Err(why.clone());
                            return Ok(Check::Flattened(format!(
                                "no replayable prefix remains: {why}"
                            )));
                        }
                        if let Some(stop) = stop {
                            checkpoint_verified = true;
                            let Some((source, mut reason)) = stop else {
                                continue;
                            };
                            // Failure to localize a checkpoint must not hide a
                            // measured difference already found in the full replay.
                            if let Some(why) = differs
                                .as_ref()
                                .filter(|_| reason.starts_with(CHECKPOINT_UNVERIFIED))
                            {
                                reason.push_str("; full replay differs: ");
                                reason.push_str(why);
                            }
                            // A checkpoint that couldn't be checked differs from nothing.
                            let code = if reason.starts_with(CHECKPOINT_UNVERIFIED) {
                                "history/checkpoint-unverified"
                            } else {
                                "history/body-mismatch"
                            };
                            report.push_coded(
                                Severity::Degraded,
                                model.name.as_str(),
                                code,
                                &reason,
                            );
                            history::shorten(mapping, source, reason);
                            continue;
                        }
                    }
                    if let Some(why) = differs.or(conflict) {
                        report.push_coded(
                            Severity::Degraded,
                            model.name.as_str(),
                            "history/body-mismatch",
                            &why,
                        );
                        let why = format!("replay differs ({why})");
                        if Self::stop_after_confirmed(mapping, walked.as_ref(), &why) {
                            continue;
                        }
                        if !stepped_back && Self::stop_before_last(mapping, walked.as_ref(), &why) {
                            stepped_back = true;
                            continue;
                        }
                        Self::stop_geometry_difference(mapping, why);
                        continue;
                    }
                    let rest = mapping
                        .features
                        .iter()
                        .find(|feature| feature.status == dutchman_core::FeatureStatus::Blocked)
                        .and_then(|feature| feature.name.clone());
                    if let Ok(history) = &mut mapping.result {
                        history.replayed_bodies = names;
                        history.rest_from = rest;
                    }
                    if let Ok(history) = &mapping.result {
                        *compared = Compared {
                            fewer_bodies: compared.fewer_bodies,
                            ..Compared::of(history, walked.as_ref(), whole)
                        };
                        if let Some(rows) = finished {
                            compared.confirmed = rows;
                            compared.finished = true;
                        }
                        if let Some(walk) = walked.as_ref().filter(|_| shown) {
                            let kept = Compared::of(history, None, true).confirmed;
                            // A step that changes nothing in the replay may make a body that the
                            // source's list lacks.
                            let proven = walk.shown.difference(&walk.idle);
                            compared
                                .confirmed
                                .extend(proven.filter(|row| kept.contains(row)));
                        }
                    }
                    if whole {
                        compared
                            .confirmed
                            .extend(history::unchanged_corners(mapping));
                    }
                    return Ok(Check::Partial(format!("{summary}; retained features replay in SolidCraft; the full history is not verified")));
                }
                verify::Outcome::Unverified(why) => {
                    // The steps' own states may still prove what the whole replay can't.
                    let own = (unproven.is_none()
                        && walked.is_none()
                        && history.first_unproven_holes(&Default::default()).is_some())
                    .then(|| self.state_walk(model, history, step));
                    if let Some(difference) = unproven {
                        Self::stop_geometry_difference(mapping, difference);
                        continue;
                    }
                    if unproven_assumption_stop(mapping, walked.as_ref())
                        || unsided_stop(mapping, None)
                    {
                        continue;
                    }
                    if stop_unproven_holes(mapping, walked.as_ref().or(own.as_ref())) {
                        continue;
                    }
                    return Ok(Check::Partial(format!(
                        "{summary}; prefix unverified: {why}"
                    )));
                }
                verify::Outcome::Differs(why) => {
                    finished = None;
                    compared.fewer_bodies = false;
                    let why = self.listed_only_reason(model, mapping, &why);
                    if !self.retry_listed_only(model, mapping, &why, report, &mut before_listed)
                        && !self.stop_replay(mapping, &why, report)
                        && !self.stop_at_listed(mapping, &mut before_listed, report)
                    {
                        mapping.result = Err(format!("cannot replay retained history: {why}"));
                        break;
                    }
                }
            }
        }
        if mapping.result.is_ok() {
            mapping.result = Err("retained history exceeded the replay repair limit".to_owned());
        }
        Ok(Check::Flattened("no replayable prefix remains".to_owned()))
    }

    /// Compares the replay after each step with the bodies the source stores there, where it
    /// stores any the reader vouches for, and says where the history has to stop ([`cut`]).
    ///
    /// [`cut`]: verify::states::cut
    fn state_walk(&self, model: &Model, history: &history::History, step: &str) -> StateWalk {
        use verify::states::Agreement;
        let mut walk = StateWalk::default();
        if history.stored_states.is_empty() || self.memory_refusal().is_some() {
            return walk;
        }
        let Ok(cli) = self.selected_evaluator(&self.verification) else {
            return walk;
        };
        // Calls of its own: running out here leaves steps unknown, not the history unproven.
        let work = work::Budget::calls(self.timeout, "stored state checks");
        let cli = evaluator::Counted {
            evaluator: cli.as_ref(),
            work: &work,
        };
        let steps = history::stored_states::steps(history);
        let (agreements, holes, replays) = self.compared_states(model, history, step, &cli, &steps);
        walk.confirmed = steps
            .iter()
            .zip(&agreements)
            .filter(|(_, agreement)| matches!(agreement, Agreement::Matches { shape: true }))
            .map(|((_, row), _)| *row)
            .collect();
        walk.shown = steps
            .iter()
            .zip(&replays)
            .filter(|((_, row), replayed)| {
                let stored = history.stored_states.get(row);
                stored
                    .zip(replayed.as_deref())
                    .is_some_and(|(stored, replayed)| {
                        verify::states::shows_the_same(stored, replayed)
                    })
            })
            .map(|((_, row), _)| *row)
            .collect();
        walk.idle = steps
            .iter()
            .zip(&replays)
            .enumerate()
            .filter(|(at, (_, after))| {
                let Some(before) = at.checked_sub(1) else {
                    return false;
                };
                let before = replays.get(before).and_then(|replay| replay.as_deref());
                // Not known to change anything.
                before
                    .zip(after.as_deref())
                    .is_none_or(|(before, after)| verify::states::unchanged(before, after))
            })
            .map(|(_, ((_, row), _))| *row)
            .collect();
        walk.holes_proven = steps
            .iter()
            .enumerate()
            .filter(|(at, _)| holes.contains(at))
            .map(|(_, (_, row))| *row)
            .collect();
        let import = |at: usize| {
            steps.get(at).is_some_and(|(id, _)| {
                history.features.iter().any(|feature| {
                    feature.get("id").and_then(Value::as_u64) == Some(*id)
                        && feature.get("type").and_then(Value::as_str) == Some("import")
                })
            })
        };
        let short = |at: usize| {
            let row = steps.get(at).map(|(_, row)| row);
            row.and_then(|row| history.stored_states.get(row))
                .is_some_and(|stored| stored.may_be_short)
        };
        walk.unsure = steps
            .iter()
            .zip(&agreements)
            .enumerate()
            .filter(|(at, _)| short(*at))
            .filter_map(|(_, ((id, row), agreement))| match agreement {
                Agreement::Differs(why) => {
                    Some((*row, format!("{}: {why}", step_name(history, *id))))
                }
                _ => None,
            })
            .collect();
        let cut = verify::states::cut(&agreements, short, import);
        // The states on both sides of a step prove more than the one after it: which step went
        // wrong. An earlier difference still comes first.
        let idle = idle_boolean(history, &steps, &replays)
            .filter(|(at, _)| cut.is_none_or(|cut| *at <= cut.differs));
        if let Some((at, reason)) = idle {
            walk.stop = steps.get(at).map(|(_, row)| (*row, reason));
            return walk;
        }
        let Some(cut) = cut else {
            return walk;
        };
        let (Some((first, row)), Some((id, _)), Some(Agreement::Differs(why))) = (
            steps.get(cut.before),
            steps.get(cut.differs),
            agreements.get(cut.differs),
        ) else {
            return walk;
        };
        let mut reason = format!(
            "{}: body differs from the source after this feature: {why}",
            step_name(history, *id)
        );
        if cut.before != cut.differs {
            reason.push_str(&format!(
                "; the steps from {} on could not be checked",
                step_name(history, *first)
            ));
        }
        walk.stop = Some((*row, reason));
        walk
    }

    /// How the replay after each of `steps` compares with the state the source stores there: many
    /// to a launch where SolidCraft rolls its timeline between measurements. Where each step
    /// takes a launch, at most [`STATE_LAUNCHES`] of them are compared ([`search`]). Also the
    /// replay's bodies after each step that was measured.
    ///
    /// [`search`]: verify::states::search
    fn compared_states(
        &self,
        model: &Model,
        history: &history::History,
        step: &str,
        cli: &(impl SolidCraftEvaluator + ?Sized),
        steps: &[(u64, usize)],
    ) -> (
        Vec<verify::states::Agreement>,
        std::collections::BTreeSet<usize>,
        Vec<Option<Replay>>,
    ) {
        use verify::states::Agreement;
        let design = |last: u64| {
            let prefix = through_last(history, &[last]);
            self.history_design(
                model,
                prefix.as_ref().unwrap_or(history),
                step,
                Live::History,
                false,
            )
            .ok()
        };
        let mut agreements = vec![Agreement::Unknown; steps.len()];
        // The positions whose stored state also proves that no hole was filled.
        let mut holes = std::collections::BTreeSet::new();
        let mut replays: Vec<Option<Replay>> = vec![None; steps.len()];
        // Each step with a stored state: its position, its feature's id and the state.
        let stated: Vec<_> = steps
            .iter()
            .enumerate()
            .filter_map(|(at, (id, row))| Some((at, *id, history.stored_states.get(row)?)))
            .collect();
        let mut alone = Vec::new();
        for chunk in stated.chunks(verify::checkpoints::LIMIT) {
            if self.memory_refusal().is_some() {
                return (agreements, holes, replays);
            }
            let ids: Vec<u64> = chunk.iter().map(|(_, id, _)| *id).collect();
            let batch = ids
                .last()
                .filter(|_| cli.supports_measured_rollbacks())
                .and_then(|last| design(*last))
                .and_then(|design| verify::checkpoints::states(cli, self.timeout, &design, &ids));
            let Some(batch) = batch else {
                alone.extend_from_slice(chunk);
                continue;
            };
            for (at, id, stored) in chunk {
                if let (Some(entry), Some(bodies)) = (agreements.get_mut(*at), batch.get(id)) {
                    *entry = verify::states::compare(stored, bodies);
                    if verify::states::proves_holes(stored, bodies) {
                        holes.insert(*at);
                    }
                    if let Some(entry) = replays.get_mut(*at) {
                        *entry = Some(bodies.clone());
                    }
                }
            }
        }
        // One launch that runs out of time says how slow the design is: the rest would too.
        let expired = std::cell::Cell::new(false);
        let measure = |id: u64, stored: &StoredStep| {
            if expired.get() || self.memory_refusal().is_some() {
                return None;
            }
            let design = design(id)?;
            let started = dutchman_core::time::Instant::now();
            let bodies = verify::states::replay(cli, self.timeout, &design);
            expired.set(bodies.is_none() && started.elapsed() >= self.timeout);
            let bodies = bodies?;
            Some((verify::states::compare(stored, &bodies), bodies))
        };
        let launched = verify::states::search(
            alone.len(),
            STATE_LAUNCHES,
            |index| {
                let step = alone.get(index);
                step.is_some_and(|(_, _, stored)| stored.may_be_short)
            },
            |index| {
                let Some((at, id, stored)) = alone.get(index) else {
                    return Agreement::Unknown;
                };
                let Some((agreement, bodies)) = measure(*id, stored) else {
                    return Agreement::Unknown;
                };
                if verify::states::proves_holes(stored, &bodies) {
                    holes.insert(*at);
                }
                if let Some(entry) = replays.get_mut(*at) {
                    *entry = Some(bodies);
                }
                agreement
            },
        );
        let mut left = STATE_LAUNCHES.saturating_sub(launched.len());
        for (index, agreement) in launched {
            let entry = alone
                .get(index)
                .and_then(|(at, _, _)| agreements.get_mut(*at));
            if let Some(entry) = entry {
                *entry = agreement;
            }
        }
        // The search skips steps. A Boolean before the first difference that changes the source
        // may be where it began, which only the replays on both sides of it can tell.
        let differs = agreements
            .iter()
            .position(|agreement| matches!(agreement, Agreement::Differs(_)));
        for at in (1..=differs.unwrap_or(0)).rev() {
            if boolean_change(history, steps, at).is_none() {
                continue;
            }
            for side in [at.saturating_sub(1), at] {
                let missing = replays.get(side).is_some_and(Option::is_none);
                let Some((_, id, stored)) =
                    alone.iter().find(|(step, ..)| missing && *step == side)
                else {
                    continue;
                };
                if left == 0 {
                    return (agreements, holes, replays);
                }
                left = left.saturating_sub(1);
                let Some((agreement, bodies)) = measure(*id, stored) else {
                    continue;
                };
                if verify::states::proves_holes(stored, &bodies) {
                    holes.insert(side);
                }
                if let (Some(compared), Some(replay)) =
                    (agreements.get_mut(side), replays.get_mut(side))
                {
                    *compared = agreement;
                    *replay = Some(bodies);
                }
            }
        }
        (agreements, holes, replays)
    }

    /// Walk source checkpoints in order; never keep an edit across a missing or
    /// unverified checkpoint. It uses the endpoint comparison's tolerances, but passes a
    /// checkpoint only when every rebuilt body was measured. Named measurement errors
    /// on stored base imports leave those source bodies explicitly unchecked.
    /// Outer None means no usable checkpoints; inner None means every edit passed.
    #[allow(clippy::too_many_arguments)]
    fn checkpoint_stop(
        &self,
        model: &Model,
        history: &history::History,
        step: &str,
        cli: &(impl SolidCraftEvaluator + ?Sized),
        budget: Duration,
        report: &mut Report,
    ) -> Option<Option<(usize, String)>> {
        if history.stored_bodies.is_empty() {
            return None;
        }
        let work = work::Budget::calls(budget, "checkpoint localization");
        let counted = evaluator::Counted {
            evaluator: cli,
            work: &work,
        };
        let cli = &counted;
        let batch = self.checkpoint_batch(model, history, step, cli, budget);
        for feature in &history.features {
            if feature.get("type").and_then(Value::as_str) == Some("sketch") {
                continue;
            }
            let id = feature.get("id")?.as_u64()?;
            let source = *history.sources.get(&id)?;
            // A helper emitted ahead of the last feature of its source row is not a
            // checkpoint: the source states the bodies only after the whole feature.
            let helper = history
                .features
                .iter()
                .skip_while(|other| other.get("id").and_then(Value::as_u64) != Some(id))
                .skip(1)
                .filter(|other| other.get("type").and_then(Value::as_str) != Some("sketch"))
                .find_map(|other| history.sources.get(&other.get("id")?.as_u64()?))
                .is_some_and(|next| *next == source);
            if helper {
                continue;
            }
            let unverified = || (source, CHECKPOINT_UNVERIFIED.to_owned());
            let Some(stored) = history.stored_bodies.get(&id) else {
                return Some(Some(unverified()));
            };
            let remaining = budget;
            if self.memory_refusal().is_some() {
                return Some(Some(unverified()));
            }
            let (outcome, bodies) = if let Some(bodies) =
                batch.as_ref().and_then(|batch| batch.get(&id))
            {
                (verify::Outcome::Matches, Some(bodies.clone()))
            } else {
                let prefix = through_last(history, &[id]);
                let design = self
                    .history_design(
                        model,
                        prefix.as_ref().unwrap_or(history),
                        step,
                        Live::History,
                        false,
                    )
                    .ok()?;
                // Stored source imports remain source evidence at later checkpoints.
                // Batch answers with body errors fall back here as well.
                let names: Vec<Value> = history
                    .features
                    .iter()
                    .take_while(|earlier| earlier.get("id").and_then(Value::as_u64) != Some(id))
                    .chain(std::iter::once(feature))
                    .filter(|earlier| earlier.get("type").and_then(Value::as_str) == Some("import"))
                    .filter_map(|earlier| earlier.get("body_names").and_then(Value::as_array))
                    .flatten()
                    .cloned()
                    .collect();
                let (outcome, bodies, notes) =
                    verify::source_checkpoint(cli, remaining, &design, &names, stored);
                let unchecked = !notes.is_empty();
                for note in notes {
                    report.push_coded(
                        Severity::Degraded,
                        model.name.as_str(),
                        "history/checkpoint-body-unchecked",
                        &note,
                    );
                }
                // The source checkpoint helper compared all measured bodies and
                // accounted for the remaining centers with named source errors.
                if unchecked && matches!(outcome, verify::Outcome::Matches) {
                    continue;
                }
                (outcome, bodies)
            };
            if let Some(why) = work.refusal() {
                return Some(Some((source, format!("{CHECKPOINT_UNVERIFIED}; {why}"))));
            }
            if let verify::Outcome::Differs(why) = &outcome {
                return Some(Some((
                    source,
                    format!("body differs from the source after this feature: {why}"),
                )));
            }
            if !matches!(outcome, verify::Outcome::Matches) || bodies.is_none() {
                return Some(Some(unverified()));
            }
            // A checkpoint passes only on a positive match: a replayed body without a center
            // or box is no proof, so it stops the walk unverified.
            if let Some(why) = verify::bodies_differ(Some(stored), bodies.as_deref()) {
                return Some(Some((
                    source,
                    format!(
                        "{}: body differs from the source after this feature: {why}",
                        feature
                            .get("name")
                            .and_then(Value::as_str)
                            .unwrap_or("Unnamed step")
                    ),
                )));
            }
            if !verify::bodies_match(Some(stored), bodies.as_deref()) {
                return Some(Some(unverified()));
            }
        }
        Some(None)
    }

    /// Batch only the measured leading checkpoints, leaving the original walk responsible
    /// for missing checkpoints, mismatches, and unsupported or incomplete host answers.
    fn checkpoint_batch(
        &self,
        model: &Model,
        history: &history::History,
        step: &str,
        cli: &(impl SolidCraftEvaluator + ?Sized),
        budget: Duration,
    ) -> Option<std::collections::BTreeMap<u64, Vec<verify::Placed>>> {
        if !cli.supports_measured_rollbacks() || self.memory_refusal().is_some() {
            return None;
        }
        let budget = budget.min(Duration::from_secs(30));
        let mut ids = Vec::new();
        for feature in &history.features {
            if feature.get("type").and_then(Value::as_str) == Some("sketch") {
                continue;
            }
            let Some(id) = feature.get("id").and_then(Value::as_u64) else {
                break;
            };
            let Some(source) = history.sources.get(&id) else {
                break;
            };
            let helper = history
                .features
                .iter()
                .skip_while(|other| other.get("id").and_then(Value::as_u64) != Some(id))
                .skip(1)
                .filter(|other| other.get("type").and_then(Value::as_str) != Some("sketch"))
                .find_map(|other| history.sources.get(&other.get("id")?.as_u64()?))
                == Some(source);
            if helper {
                continue;
            }
            if !history.stored_bodies.contains_key(&id) {
                break;
            }
            ids.push(id);
            if ids.len() == verify::checkpoints::LIMIT {
                break;
            }
        }
        if ids.len() < 2 {
            return None;
        }
        let prefix = through_last(history, &[*ids.last()?]);
        let design = self
            .history_design(
                model,
                prefix.as_ref().unwrap_or(history),
                step,
                Live::History,
                false,
            )
            .ok()?;
        if self.memory_refusal().is_some() {
            return None;
        }
        verify::checkpoints::replay(cli, budget, &design, &ids)
    }

    /// Why the replay of the retained `history` cannot be the state before the source features
    /// after it: its box or material falls short of the source's final shape, though none of
    /// those features builds material. When one might, only bodies that lie
    /// wholly apart from the final shape are refused. `None` also when it cannot be measured.
    fn prefix_conflict(
        &self,
        model: &Model,
        history: &history::History,
        step: &str,
        cli: &(impl SolidCraftEvaluator + ?Sized),
        budget: Duration,
    ) -> Option<String> {
        let removes = history.unreachable_prefix();
        if removes.is_none() && !history.refutable_prefix() {
            return None;
        }
        if budget.is_zero() || self.memory_refusal().is_some() {
            return None;
        }
        // In this order an evaluator that keeps its last answer computes neither design twice:
        // the prefix was just replayed, and the import check opens the original next.
        let prefix = self
            .history_design(model, history, step, Live::History, false)
            .ok()?;
        let prefix = verify::extents(cli, budget, "prefix", &prefix)?;
        let source = self
            .history_design(model, history, step, Live::Original, false)
            .ok()?;
        let source = verify::extents(cli, budget, "original", &source)?;
        match removes {
            Some(removes) => verify::prefix_misses_source(&prefix, &source, removes),
            None => verify::prefix_apart_from_source(&prefix, &source),
        }
    }

    /// Try the next shorter source prefix through the shared partial-history mechanism.
    fn omit_last_edit(mapping: &mut history::Mapping, reason: String) {
        let source = mapping.result.as_ref().ok().and_then(|history| {
            history.features.iter().rev().find_map(|feature| {
                if feature.get("type").and_then(Value::as_str) == Some("sketch") {
                    return None;
                }
                history.sources.get(&feature.get("id")?.as_u64()?).copied()
            })
        });
        if let Some(source) = source {
            history::shorten(mapping, source, reason);
        } else {
            mapping.result = Err(reason);
        }
    }

    /// [`Self::omit_last_edit`] for a whole replay that differs (`why`) where nothing names the
    /// step. The reason says so, and which step it ends at when `walk` found that one right.
    fn omit_unexplained(mapping: &mut history::Mapping, walk: Option<&StateWalk>, why: &str) {
        let reason = format!("{why}; difference in the whole history; no step identified");
        Self::omit_last_edit(mapping, reason);
        let Ok(history) = &mut mapping.result else {
            return;
        };
        if let Some(last) = shown_at_end(history, walk) {
            let last = step_name(history, last);
            history.stop = history.stop.as_ref().map(|stop| {
                format!("{stop}; {last} is the last step that matches the bodies the source shows there")
            });
        }
    }

    /// Stops a history whose whole replay differs after the last of its steps that `walk` found
    /// to match the source's stored bodies. False when it confirmed none, or the last step.
    fn stop_after_confirmed(
        mapping: &mut history::Mapping,
        walk: Option<&StateWalk>,
        why: &str,
    ) -> bool {
        let (Some(walk), Ok(history)) = (walk, &mapping.result) else {
            return false;
        };
        let steps = history::stored_states::steps(history);
        let Some(last) = steps
            .iter()
            .rposition(|(_, row)| walk.confirmed.contains(row))
        else {
            return false;
        };
        let (Some((confirmed, _)), Some((_, row))) =
            (steps.get(last), steps.get(last.saturating_add(1)))
        else {
            return false;
        };
        let reason = format!(
            "{why}; {} is the last step that matches the bodies the source stores",
            step_name(history, *confirmed)
        );
        history::shorten(mapping, *row, reason);
        true
    }

    /// Gives up the last step of a history whose whole replay differs although `walk` confirmed
    /// that step: the whole is compared more closely. The history stops after the last confirmed
    /// step before it. False when there is none, or the last step isn't confirmed.
    fn stop_before_last(
        mapping: &mut history::Mapping,
        walk: Option<&StateWalk>,
        why: &str,
    ) -> bool {
        let (Some(walk), Ok(history)) = (walk, &mapping.result) else {
            return false;
        };
        let steps = history::stored_states::steps(history);
        let Some(((last, row), before)) = steps.split_last() else {
            return false;
        };
        if !walk.confirmed.contains(row) {
            return false;
        }
        let Some(kept) = before
            .iter()
            .rposition(|(_, row)| walk.confirmed.contains(row))
        else {
            return false;
        };
        let (Some((confirmed, _)), Some((_, row))) =
            (steps.get(kept), steps.get(kept.saturating_add(1)))
        else {
            return false;
        };
        let reason = format!(
            "{why}; {} matches the bodies the source stores, but the whole is compared more \
             closely, so the history stops after {}, the last step before it that matches",
            step_name(history, *last),
            step_name(history, *confirmed)
        );
        history::shorten(mapping, *row, reason);
        true
    }

    /// Stops a history whose whole replay differs (`difference`) before its first assumed step,
    /// and keeps only the earlier steps in `kept`. Returns the rows of those.
    fn keep_steps(
        mapping: &mut history::Mapping,
        kept: kept_steps::Kept,
        difference: &str,
    ) -> history::Confirmed {
        // No `history/body-mismatch` loss: that one says the kept features don't match.
        history::shorten(mapping, kept.source, format!("{}; {difference}", kept.why));
        history::leave_out(
            mapping,
            &kept.dropped,
            "left out because its result could not be compared with the original: a later step \
             that was left out changes the same body, or no finished body shows this step",
        );
        kept.compared
    }

    /// A final-body difference does not identify the operation that introduced it.
    /// Keep source imports before the first unconfirmed body edit, and independent
    /// sketches; a replayable but unproven edited body must not survive in the file.
    fn stop_geometry_difference(mapping: &mut history::Mapping, reason: String) {
        // The removal boundary is conservative, not evidence that this step caused
        // the final difference. Keep that distinction in every copied feature reason.
        let reason = format!("{reason}; difference in the whole history; no step identified");
        let source = mapping.result.as_ref().ok().and_then(|history| {
            history
                .features
                .iter()
                .find_map(|feature| {
                    if matches!(
                        feature.get("type").and_then(Value::as_str),
                        Some("sketch" | "import")
                    ) {
                        return None;
                    }
                    history.sources.get(&feature.get("id")?.as_u64()?).copied()
                })
                .or_else(|| {
                    history.features.iter().find_map(|feature| {
                        if feature.get("type").and_then(Value::as_str) == Some("sketch") {
                            return None;
                        }
                        history.sources.get(&feature.get("id")?.as_u64()?).copied()
                    })
                })
        });
        if let Some(source) = source {
            history::shorten(mapping, source, reason);
        } else {
            // Even a stored body must be discarded if it is itself the differing
            // result. The final import is the only confirmed geometry in this case.
            mapping.result = Err(reason);
        }
    }

    /// Keeps a blend that SolidCraft refused only for the tangent chains it added to the source's
    /// edges, blending the listed edges alone. The next replay checks it as any other step.
    fn retry_listed_only(
        &self,
        model: &Model,
        mapping: &mut history::Mapping,
        why: &str,
        report: &mut Report,
        before: &mut Option<Unlisted>,
    ) -> bool {
        let Ok(history) = &mut mapping.result else {
            return false;
        };
        let unlisted = why
            .contains("tangent_chain: false")
            .then(|| history.clone());
        let names = self.blend_listed_only(model, history, why);
        for name in &names {
            note_listed_only(report, name);
        }
        keep_listed_references(&history.features, &mut mapping.references, &names);
        if let Some(unlisted) = unlisted.filter(|_| !names.is_empty()) {
            before.get_or_insert_with(|| Unlisted {
                history: unlisted,
                why: why.to_owned(),
                names: names.clone(),
            });
        }
        !names.is_empty()
    }

    /// Gives up the listed edges [`Self::retry_listed_only`] put blends on, and stops the history
    /// at the blend SolidCraft refused, so the steps before it stay.
    fn stop_at_listed(
        &self,
        mapping: &mut history::Mapping,
        before: &mut Option<Unlisted>,
        report: &mut Report,
    ) -> bool {
        let Some(before) = before.take() else {
            return false;
        };
        for name in &before.names {
            report.withdraw(name, LISTED_ONLY);
        }
        mapping.result = Ok(before.history);
        self.stop_replay(mapping, &before.why, report)
    }

    /// `why`, naming the release it takes where [`Self::retry_listed_only`] would have repaired
    /// the refused blend on a newer target.
    fn listed_only_reason(&self, model: &Model, mapping: &history::Mapping, why: &str) -> String {
        let features = mapping
            .result
            .as_ref()
            .map_or(&[][..], |history| history.features.as_slice());
        let solid_edge = model
            .ir
            .source
            .as_ref()
            .is_some_and(|source| source.format() == "solidedge");
        listed_only_release(solid_edge, self.resolved_version(), features, why)
    }

    fn stop_replay(&self, mapping: &mut history::Mapping, why: &str, report: &mut Report) -> bool {
        if history::leave_out_refused_surface(mapping, why) {
            return true;
        }
        let Ok(history) = &mut mapping.result else {
            return false;
        };
        let failed = history
            .features
            .iter()
            .enumerate()
            .find(|(_, feature)| {
                feature
                    .get("name")
                    .and_then(Value::as_str)
                    .is_some_and(|name| why.starts_with(&format!("feature \"{name}\" failed:")))
            })
            .map(|(at, _)| at);
        if let Some(at) = failed {
            let source = history
                .features
                .get(at)
                .and_then(|f| f.get("id"))
                .and_then(Value::as_u64)
                .and_then(|id| history.sources.get(&id))
                .copied();
            let mut repaired = false;
            let mut dropped = 0usize;
            // A sketch with no row of its own takes the first step that uses it along.
            let mut user = None;
            // The refused feature is dropped below; a written replay keeps its command.
            // A sketch is not a command, so only the features built from one are kept.
            if let Some(feature) = history
                .features
                .get(at)
                .filter(|feature| feature.get("type").and_then(Value::as_str) != Some("sketch"))
            {
                report.record_refused_command(replay::refused_command(feature, why));
            }
            if history
                .features
                .get(at)
                .and_then(|f| f.get("type"))
                .and_then(Value::as_str)
                == Some("sketch")
            {
                // Retry the solved geometry without constraints before giving up its sketch.
                for key in ["constraints", "wire_constraints"] {
                    if let Some(constraints) = history
                        .features
                        .get_mut(at)
                        .and_then(|f| f.get_mut("sketch"))
                        .and_then(|s| s.get_mut(key))
                        .and_then(Value::as_array_mut)
                        .filter(|constraints| !constraints.is_empty())
                    {
                        dropped += constraints.len();
                        constraints.clear();
                        repaired = true;
                        if key == "wire_constraints" {
                            if let Some(sketch) = history
                                .features
                                .get_mut(at)
                                .and_then(|f| f.get_mut("sketch"))
                                .and_then(Value::as_object_mut)
                            {
                                sketch.insert("wires_joined".to_owned(), Value::Bool(false));
                            }
                        }
                    }
                }
                if repaired {
                    if let Some(sketch) = history.features.get(at) {
                        if let Some(reference) = mapping
                            .references
                            .features
                            .iter_mut()
                            .find(|f| f.get("id") == sketch.get("id"))
                        {
                            *reference = sketch.clone();
                        }
                    }
                    if let Some(feature) =
                        source.and_then(|source| mapping.features.get_mut(source))
                    {
                        feature.reason = Some(format!("{} not carried after replay failed: {why}; its solved geometry is retained", count(dropped, "constraint", "constraints")));
                    }
                } else {
                    let removed = history.features.remove(at);
                    if let Some(id) = removed.get("id").and_then(Value::as_u64) {
                        user = history
                            .features
                            .iter()
                            .find(|step| history::order::sketches(step).any(|used| used == id))
                            .and_then(|step| {
                                let row = history.sources.get(&step.get("id")?.as_u64()?)?;
                                Some((*row, step.get("name")?.as_str()?.to_owned()))
                            });
                    }
                    if let Some(marker) = history.marker.as_mut() {
                        if at < *marker {
                            *marker -= 1;
                        }
                    }
                    mapping
                        .references
                        .features
                        .retain(|feature| feature.get("id") != removed.get("id"));
                    if let Some(feature) =
                        source.and_then(|source| mapping.features.get_mut(source))
                    {
                        feature.status = FeatureStatus::Blocked;
                        feature.reason = Some(why.to_owned());
                    }
                }
            }
            if let Some(source) = source {
                history::shorten(mapping, source, why.to_owned());
            } else if let Some((source, name)) = user {
                history::shorten(
                    mapping,
                    source,
                    format!("step \"{name}\" uses a sketch that was left out: {why}"),
                );
            } else {
                let detail = if repaired {
                    format!(
                        "a sketch's {} not carried after replay failed: {why}",
                        count(dropped, "constraint", "constraints")
                    )
                } else {
                    format!("a sketch was left out: {why}")
                };
                history.stop = Some(match history.stop.take() {
                    Some(stop) => format!("{stop}; {detail}"),
                    None => detail,
                });
            }
            true
        } else {
            history.stop = Some(why.to_owned());
            false
        }
    }

    /// For a part with one body whose history stops: the history with that one step held as
    /// the body the source stores after it. Kept only when every other step maps, each later
    /// pick is proven against that body and the complete replay matches the original;
    /// otherwise the stopped history stands as it is.
    ///
    /// A history that stops at a custom feature is kept with that feature's stored body in every
    /// case, because no other form of the step exists. What the whole replay says comes back with
    /// it, or nothing when a later step stops the history again.
    fn continue_from_stored(
        &self,
        host: &mut Measuring<'_, '_>,
        stopped: &history::Mapping,
        losses: &[dutchman_core::Loss],
    ) -> Result<Option<(history::Mapping, Report, Option<verify::Outcome>)>, Error> {
        let (model, step, progress) = (host.model, host.step, host.progress);
        let whole = stopped
            .result
            .as_ref()
            .is_ok_and(|history| history.stop.is_none());
        if whole || model.assembly.is_some() {
            return Ok(None);
        }
        let custom = history::custom_freezable(model, &stopped.features, losses);
        if !custom
            && (model.source_step.is_some()
                || model.ir.geometry.bodies.len() != 1
                || !history::freezable(model, &stopped.features))
        {
            return Ok(None);
        }
        let mut notes = Report::default();
        let mut mapping = history::map_frozen(
            model,
            &mut notes,
            self.resolved_version(),
            self.sketches,
            host,
            progress,
            losses,
        );
        if let Ok(history) = &mut mapping.result {
            if let Err(why) = history::base::restate(history, model) {
                mapping.result = Err(why);
            }
        }
        self.prove_blends(model, &mut mapping, step, host.stored, progress)?;
        let Ok(history) = &mapping.result else {
            return Ok(None);
        };
        if history.frozen.is_empty() || (history.stop.is_some() && !custom) {
            return Ok(None);
        }
        if history.stop.is_some() {
            return Ok(Some((mapping, notes, None)));
        }
        let (outcome, checks) = loop {
            let Ok(history) = &mapping.result else {
                return Ok(None);
            };
            let written = self.history_design(model, history, step, Live::History, false)?;
            let mut checks = Report::default();
            let outcome = self.check(model, history, step, &written, progress, &mut checks)?;
            if let verify::Outcome::Differs(why) = &outcome {
                if history::leave_out_refused_surface(&mut mapping, why) {
                    continue;
                }
            }
            break (outcome, checks);
        };
        if outcome != verify::Outcome::Matches && !custom {
            return Ok(None);
        }
        notes.append(checks);
        Ok(Some((mapping, notes, Some(outcome))))
    }

    /// Retry retained loop subsets when the decoded face cannot replay faithfully.
    /// Every candidate must be measured against the complete original shape; a
    /// center-only match cannot distinguish a bore from an annular cut.
    fn confirm_historical_profile(
        &self,
        _model: &Model,
        _step: &str,
        _progress: Option<&dutchman_core::Progress<'_>>,
        _source_losses: &[dutchman_core::Loss],
    ) -> Option<(history::Mapping, Report)> {
        // The retained loop subsets of a decoded face are not stated in the design layer, so
        // there is no candidate to retry.
        None
    }

    /// [`Self::check_replay`] of a whole history, again without each offset surface that
    /// SolidCraft refuses. `None` when the mapping holds no history.
    fn check_whole(
        &self,
        model: &Model,
        mapping: &mut history::Mapping,
        step: &str,
        progress: Option<&dutchman_core::Progress<'_>>,
        report: &mut Report,
    ) -> Result<Option<verify::Outcome>, Error> {
        loop {
            let Ok(history) = &mut mapping.result else {
                return Ok(None);
            };
            let written = self.history_design(model, history, step, Live::History, false)?;
            // A check that is run again says nothing.
            let mut said = Report::default();
            let outcome = self.check_replay(model, history, step, &written, progress, &mut said)?;
            if let verify::Outcome::Differs(why) = &outcome {
                if history::leave_out_refused_surface(mapping, why) {
                    continue;
                }
            }
            report.append(said);
            return Ok(Some(outcome));
        }
    }

    /// [`Self::check_forms`], and for a replay short of bodies one more with the construction
    /// bodies that no step holds imported into the history. `history` takes that Import only
    /// when its comparison matches.
    #[allow(clippy::too_many_arguments)]
    fn check_replay(
        &self,
        model: &Model,
        history: &mut history::History,
        step: &str,
        written: &[u8],
        progress: Option<&dutchman_core::Progress<'_>>,
        report: &mut Report,
    ) -> Result<verify::Outcome, Error> {
        let mut first = Report::default();
        let outcome = self.check_forms(model, history, step, written, progress, &mut first)?;
        // A replay short of bodies may lack only construction bodies that no step builds. The
        // same comparison with those added decides: every design body must still match.
        if matches!(&outcome, verify::Outcome::Differs(why) if why.contains(" bodies replayed, ")) {
            if let Some((mut kept, note)) = history::base::with_construction(history, model) {
                let written = self.history_design(model, &kept, step, Live::History, false)?;
                let mut second = Report::default();
                let retried =
                    self.check_forms(model, &mut kept, step, &written, progress, &mut second)?;
                if matches!(retried, verify::Outcome::Matches) {
                    *history = kept;
                    report.append(second);
                    report.append(note);
                    return Ok(retried);
                }
            }
        }
        report.append(first);
        Ok(outcome)
    }

    /// [`Self::check`], and when a history with an Inventor loft from a polygon to a circle
    /// differs in volume from the original, a second one with the circle written as a spline
    /// ([`history::spline_loft`]). `history` takes the spline only when that replay matches;
    /// otherwise it and `report` are as after the first. The choice changes the written file, so
    /// it has no time limit of its own: a slow computer must not choose differently.
    #[allow(clippy::too_many_arguments)]
    fn check_forms(
        &self,
        model: &Model,
        history: &mut history::History,
        step: &str,
        written: &[u8],
        progress: Option<&dutchman_core::Progress<'_>>,
        report: &mut Report,
    ) -> Result<verify::Outcome, Error> {
        let mut first = Report::default();
        let outcome = self.check(model, history, step, written, progress, &mut first)?;
        // The pairing moves a volume and nothing else a check reads. Releases before this one
        // have not been measured with the spline section.
        if matches!(&outcome, verify::Outcome::Differs(why) if volume_differs(why))
            && self.resolved_version() >= SolidCraftVersion::V0_69_0
        {
            let lofts = history::spline_loft::circle_lofts(history, model);
            if let Some((splined, notes)) = history::spline_loft::as_splines(history, &lofts) {
                let written = self.history_design(model, &splined, step, Live::History, false)?;
                let mut second = Report::default();
                let retried = self.check(model, &splined, step, &written, progress, &mut second)?;
                if matches!(retried, verify::Outcome::Matches) {
                    *history = splined;
                    report.append(second);
                    report.append(notes);
                    return Ok(retried);
                }
            }
        }
        if let verify::Outcome::Differs(why) = &outcome {
            if self.retry_sheet_cuts(model, history, why, step, progress, report)? {
                return Ok(verify::Outcome::Matches);
            }
        }
        if let verify::Outcome::Differs(why) = &outcome {
            let mut why = why.clone();
            let mut listed = history.clone();
            let mut notes = Vec::new();
            loop {
                let names = self.blend_listed_only(model, &mut listed, &why);
                if names.is_empty() {
                    break;
                }
                notes.extend(names);
                let written = self.history_design(model, &listed, step, Live::History, false)?;
                let mut second = Report::default();
                match self.check(model, &listed, step, &written, progress, &mut second)? {
                    verify::Outcome::Matches => {
                        *history = listed;
                        report.append(second);
                        for name in &notes {
                            note_listed_only(report, name);
                        }
                        return Ok(verify::Outcome::Matches);
                    }
                    verify::Outcome::Differs(next) => why = next,
                    verify::Outcome::Unverified(_) => break,
                }
            }
        }
        let outcome = match outcome {
            verify::Outcome::Differs(why) => {
                let circles = !history::spline_loft::circle_lofts(history, model).is_empty();
                verify::Outcome::Differs(spline_release(self.resolved_version(), circles, why))
            }
            other => other,
        };
        report.append(first);
        Ok(outcome)
    }

    /// Builds a cut SolidCraft refuses to keep in its sheet another way
    /// ([`history::sheet_cut`]). `history` and `report` change only when the whole replay
    /// then matches the original.
    fn retry_sheet_cuts(
        &self,
        model: &Model,
        history: &mut history::History,
        why: &str,
        step: &str,
        progress: Option<&dutchman_core::Progress<'_>>,
        report: &mut Report,
    ) -> Result<bool, Error> {
        for first in history::sheet_cut::fallbacks(model, history, why) {
            let mut next = Some(first);
            let mut built = Vec::new();
            while let Some(trial) = next.take() {
                built.push((trial.cut, trial.way));
                let written =
                    self.history_design(model, &trial.history, step, Live::History, false)?;
                let mut second = Report::default();
                let outcome =
                    self.check(model, &trial.history, step, &written, progress, &mut second)?;
                match outcome {
                    verify::Outcome::Matches => {
                        *history = trial.history;
                        report.append(second);
                        for (cut, way) in &built {
                            report.push_coded(way.severity(), cut.as_str(), way.code(), way.note());
                        }
                        return Ok(true);
                    }
                    // The next cut SolidCraft refuses in the same sheet.
                    verify::Outcome::Differs(why) => {
                        next = history::sheet_cut::fallbacks(model, &trial.history, &why)
                            .into_iter()
                            .next();
                    }
                    verify::Outcome::Unverified(_) => {}
                }
            }
        }
        Ok(false)
    }

    /// [`history::blend_listed_edges`] for a Solid Edge design, which stores every edge a blend
    /// takes: the names of the blends it changed.
    fn blend_listed_only(
        &self,
        model: &Model,
        history: &mut history::History,
        why: &str,
    ) -> Vec<String> {
        let solid_edge = model
            .ir
            .source
            .as_ref()
            .is_some_and(|source| source.format() == "solidedge");
        if !solid_edge || self.resolved_version() < SolidCraftVersion::V0_69_0 {
            return Vec::new();
        }
        history::blend_listed_edges(&mut history.features, &history.sources, why)
            .into_iter()
            .filter_map(|at| history.features.get(at)?.get("name")?.as_str())
            .map(str::to_owned)
            .collect()
    }

    /// Maps, proves and checks `model`'s history. An extrude that names only its sketch is
    /// written with every profile of it; when the check rejects that step, the profiles it takes
    /// are measured ([`history::infer::whole_sketch`]) and the history is built again with them.
    /// A design whose check passes, and one that stops elsewhere, is built once. The measuring
    /// and the rebuilds share one [`history::infer::whole_sketch::Clock`]; when it runs out, the
    /// result so far, with its refusal, stands.
    /// `part`: the design is one part of an assembly, so a history that is nothing but stored
    /// bodies is checked too, and no stopped history is continued from a stored body.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn build_history(
        &self,
        model: &Model,
        step: &str,
        stored: &DesignStates<'_>,
        losses: &[dutchman_core::Loss],
        part: bool,
        progress: Option<&dutchman_core::Progress<'_>>,
        evaluator: Option<&std::sync::Arc<dyn SolidCraftEvaluator>>,
    ) -> Result<BuiltHistory, Error> {
        let mut host = Measuring {
            writer: self,
            model,
            step,
            progress,
            stored,
            search: None,
            rejected: None,
            refuted_copies: Some(Default::default()),
            choices: Default::default(),
            clock: Default::default(),
        };
        // Counted over every round of judging patterns, so that they share one limit.
        let mut measured: usize = 0;
        loop {
            let Some((mut built, mut rejected, mut refutable)) =
                self.build_history_once(&mut host, None, losses, part, evaluator)?
            else {
                return Err(Error::Encode("the history was not built".to_owned()));
            };
            while measured < MAX_MEASURED_SKETCHES {
                let Some(step) = rejected.take() else { break };
                measured = measured.saturating_add(1);
                if history::infer::Host::sketch_time(&mut host).is_zero() {
                    break;
                }
                let row = step.row;
                let Some((again, next, more)) =
                    self.build_history_once(&mut host, Some(step), losses, part, evaluator)?
                else {
                    break;
                };
                // The profiles matched at their own step. Unless that keeps the step in the
                // whole history too, the first result and its refusal stand.
                let keeps = again.mapping.result.is_ok()
                    && again
                        .mapping
                        .features
                        .get(row)
                        .is_some_and(|feature| feature.status == FeatureStatus::Mapped);
                if !keeps {
                    break;
                }
                (built, rejected, refutable) = (again, next, more);
            }
            // Patterns are judged only now, after every retry of an earlier step: a stored
            // result imported in their place must not cover for a step that is wrong.
            let Some(first) = refutable.iter().map(|(row, ..)| *row).min() else {
                return Ok(built);
            };
            // Every pattern this pass speaks against is refuted at once. One after a cut was
            // not compared, so it waits for the next round.
            if !host
                .refuted_copies
                .as_mut()
                .is_some_and(|judged| judged.refute(refutable))
            {
                return Ok(built);
            }
            // The next round measures again, with a time limit of its own.
            host.clock = Default::default();
            // Profiles of later steps were measured with the refuted copies in place.
            host.choices.retain(|feature, _| {
                built
                    .mapping
                    .features
                    .iter()
                    .take(first)
                    .any(|row| row.source_id.as_deref() == Some(feature.as_str()))
            });
        }
    }

    /// One pass of [`Self::build_history`], with the step whose whole sketch was rejected in it,
    /// if one was, and the patterns it speaks against ([`refutable_patterns`]). With `retry`,
    /// that step's profiles are measured first; `None` when that finds no single answer, before
    /// anything is proved or checked again.
    fn build_history_once(
        &self,
        host: &mut Measuring<'_, '_>,
        retry: Option<RejectedStep>,
        losses: &[dutchman_core::Loss],
        part: bool,
        evaluator: Option<&std::sync::Arc<dyn SolidCraftEvaluator>>,
    ) -> Result<Option<Pass>, Error> {
        let (model, step, stored, progress) = (host.model, host.step, host.stored, host.progress);
        let mut checks = Report::default();
        let wanted = retry.as_ref().map(|step| step.feature.clone());
        let linked = self.try_linked_copies(model, step, progress, stored, losses, part)?;
        let mut checked = None;
        // What the check that was accepted says, from the entry it added last.
        let mut note = None;
        let (mut mapping, mut notes) = if let linked_copy::Trial::Confirmed(confirmed) = linked {
            checked = Some(verify::Outcome::Matches);
            note = note_of(&confirmed.1);
            *confirmed
        } else {
            let mut notes = Report::default();
            host.rejected = retry;
            let mut mapping = history::map_with_source_profile_check(
                model,
                &mut notes,
                self.resolved_version(),
                self.sketches,
                host,
                progress,
                losses,
                linked.refusal(),
            );
            host.rejected = None;
            if wanted.is_some_and(|feature| !host.choices.contains_key(&feature)) {
                return Ok(None);
            }
            if let Ok(history) = &mut mapping.result {
                if let Err(why) = history::base::restate(history, model) {
                    mapping.result = Err(why);
                }
            }
            self.prove_blends(model, &mut mapping, step, host.stored, progress)?;
            // After the proofs, which replay the steps past the end too.
            if part {
                mapping.switch_off_past_end();
            }
            (mapping, notes)
        };
        if checked.is_none()
            && mapping.result.as_ref().is_ok_and(|h| h.stop.is_none())
            && (part || !only_stored_geometry(&mapping.features))
        {
            checked = self.check_whole(model, &mut mapping, step, progress, &mut checks)?;
            note = note_of(&checks);
        }
        if checked.is_none() || matches!(&checked, Some(verify::Outcome::Differs(_))) {
            if let Some((confirmed, confirmed_notes)) =
                self.confirm_historical_profile(model, step, progress, losses)
            {
                mapping = confirmed;
                notes = confirmed_notes;
                checked = Some(verify::Outcome::Matches);
                note = note_of(&notes);
            }
        }
        if !part {
            if let Some((continued, continued_notes, outcome)) =
                self.continue_from_stored(host, &mapping, losses)?
            {
                mapping = continued;
                notes = continued_notes;
                checked = outcome;
                note = note_of(&notes);
            }
        }
        let unproven = self.unproven_copies(model, &mut mapping, checked.as_ref(), stored, step);
        let adjusted = mapping
            .result
            .as_ref()
            .map(|history| history.copies_adjusted.clone())
            .unwrap_or_default();
        // Taken before the checks below cut the history.
        let written = body_rows(&mapping);
        if self.stop_unverified_holes(model, &mut mapping, checked.as_ref(), stored, step) {
            checked = None;
        }
        // Matching bodies don't prove an assumed step when the check says it could not confirm
        // them. A history that differs is judged step by step below.
        let judged = match &checked {
            Some(verify::Outcome::Matches) => !matches!(note, Some(Err(_))),
            Some(verify::Outcome::Differs(_)) => true,
            _ => false,
        };
        if !judged
            && mapping.result.as_ref().is_ok_and(|h| h.stop.is_none())
            && unproven_assumption_stop(&mut mapping, None)
        {
            checked = None;
            note = None;
        }
        self.measure_states(&mut mapping, checked.as_ref(), stored, model);
        let whole = WholeSketches::of(&mapping);
        let partial = if let Some(verify::Outcome::Differs(why)) = &checked {
            Some(self.partial(
                model,
                &mut mapping,
                step,
                Some(format!("replay differs ({why})")),
                &mut checks,
                progress,
                evaluator,
            )?)
        } else if mapping.result.as_ref().is_ok_and(|h| h.stop.is_some()) {
            Some(self.partial(
                model,
                &mut mapping,
                step,
                None,
                &mut checks,
                progress,
                evaluator,
            )?)
        } else {
            None
        };
        let rejected = whole.and_then(|whole| {
            whole.rejected(&mapping, |feature| {
                history::infer::Host::stored(host, feature).is_some()
            })
        });
        let refutable = refutable_patterns(&mapping, &written, unproven, &adjusted);
        Ok(Some((
            BuiltHistory {
                mapping,
                notes,
                checks,
                checked,
                note,
                partial,
            },
            rejected,
            refutable,
        )))
    }

    #[allow(clippy::too_many_arguments)]
    fn check(
        &self,
        model: &Model,
        history: &history::History,
        step: &str,
        written: &[u8],
        progress: Option<&dutchman_core::Progress<'_>>,
        report: &mut Report,
    ) -> Result<verify::Outcome, Error> {
        let unavailable = |reason: String, report: &mut Report| {
            verify::record_unavailable(report, &model.name, &reason);
            verify::Outcome::Unverified(reason)
        };
        if let Some(why) = self.memory_refusal() {
            return Ok(unavailable(why, report));
        }
        let cli = match self.selected_evaluator(&self.verification) {
            Ok(cli) => cli,
            Err(why) => return Ok(unavailable(why.to_string(), report)),
        };
        let original = self.history_design(model, history, step, Live::Original, false)?;
        if let Some(why) = self.memory_refusal() {
            return Ok(unavailable(why, report));
        }
        let opposite = history.opposite_twists();
        let expected = verify::Expected {
            solids: solid_bodies(model),
            sheets: sheet_bodies(model),
            single_body_regions: single_body_regions(model),
            surfaced: 0,
            uncounted: false,
            twisted: if opposite.is_some() {
                verify::Twisted::Proven {
                    read: history.twists_read_sketches(),
                }
            } else {
                verify::Twisted::No
            },
        };
        let result = verify::compare_report(
            cli.as_ref(),
            self.timeout,
            written,
            &original,
            expected,
            progress,
            model,
            work::TRANSPORT_STOP,
            report,
        );
        // Bodies that match, but that the check could not confirm, are no answer for a step that
        // needs one.
        let result = match result {
            verify::Outcome::Matches
                if history.pattern_replay_required
                    || Self::replaces_only_when_confirmed(history) =>
            {
                match note_of(report) {
                    Some(Err(why)) => verify::Outcome::Unverified(why),
                    _ => verify::Outcome::Matches,
                }
            }
            result => result,
        };
        // A section that turns the other way can make a body with the same measures. Then they
        // say nothing about an assumed sense.
        let result = match opposite {
            Some(opposite) if result == verify::Outcome::Matches => {
                let written = self.history_design(model, &opposite, step, Live::History, false)?;
                let expected = verify::Expected {
                    twisted: verify::Twisted::Compared,
                    ..expected
                };
                let other = verify::compare_with_progress(
                    cli.as_ref(),
                    self.timeout,
                    &written,
                    &original,
                    expected,
                    progress,
                    &format!("{}, twisted the other way", model.name),
                    work::TRANSPORT_STOP,
                );
                if matches!(other, verify::Outcome::Differs(_)) {
                    result
                } else {
                    verify::Outcome::Unverified(
                        "the check can't tell which way a profile turns along its path".to_owned(),
                    )
                }
            }
            _ => result,
        };
        Ok(match result {
            verify::Outcome::Unverified(why) if history.pattern_replay_required => {
                verify::Outcome::Differs(format!(
                    "the pattern instance set could not be verified: {why}"
                ))
            }
            result => result,
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn check_measurements(
        &self,
        model: &Model,
        history: &history::History,
        step: &str,
        written: &[u8],
        progress: Option<&dutchman_core::Progress<'_>>,
        complete: bool,
    ) -> Result<verify::Outcome, Error> {
        if let Some(why) = self.memory_refusal() {
            return Ok(verify::Outcome::Unverified(why));
        }
        let cli = match self.selected_evaluator(&self.verification) {
            Ok(cli) => cli,
            Err(why) => return Ok(verify::Outcome::Unverified(why.to_string())),
        };
        let original = self.history_design(model, history, step, Live::Original, false)?;
        if let Some(why) = self.memory_refusal() {
            return Ok(verify::Outcome::Unverified(why));
        }
        let compare = if complete {
            verify::compare_complete
        } else {
            verify::compare_with_progress
        };
        let result = compare(
            cli.as_ref(),
            self.timeout,
            written,
            &original,
            verify::Expected {
                solids: solid_bodies(model),
                sheets: sheet_bodies(model),
                single_body_regions: single_body_regions(model),
                surfaced: 0,
                uncounted: false,
                twisted: verify::Twisted::No,
            },
            progress,
            &model.name,
            work::TRANSPORT_STOP,
        );
        Ok(match result {
            // New inference must retain Unknown so an unmeasured candidate cannot be
            // treated as a nonmatch when proving uniqueness.
            verify::Outcome::Unverified(why) if history.pattern_replay_required && !complete => {
                verify::Outcome::Differs(format!(
                    "the pattern instance set could not be verified: {why}"
                ))
            }
            result => result,
        })
    }
}

/// The steps of one design whose profiles are measured because the source names only their
/// sketch, at most, over all rounds together: each one builds and checks the whole history
/// again.
const MAX_MEASURED_SKETCHES: usize = 16;

/// The most rebuilds of one design to judge its patterns of unknown compute option. A round
/// refutes every pattern its pass compared and did not bear out, but not those after a cut, so
/// a design can ask for one round for each pattern. The last round writes and replaces none but
/// those already refuted: the history stops at the first other one.
const MAX_PATTERN_ROUNDS: usize = 4;

/// What the passes over one design made of its patterns of unknown compute option.
#[derive(Debug, Default)]
struct JudgedPatterns {
    /// The patterns refuted, by source feature id, and whether the stored result may stand in.
    refuted: std::collections::BTreeMap<String, bool>,
    rounds: usize,
}

impl JudgedPatterns {
    /// Takes what a pass speaks against, as [`refutable_patterns`] gives it. False when there
    /// is nothing new, so no other round is due.
    fn refute(&mut self, patterns: Vec<(usize, String, bool)>) -> bool {
        let known = self.refuted.len();
        self.refuted.extend(
            patterns
                .into_iter()
                .map(|(_, feature, may_import)| (feature, may_import)),
        );
        let more = self.refuted.len() > known;
        if more {
            self.rounds = self.rounds.saturating_add(1);
        }
        more
    }

    fn copies(&self, feature: &str) -> history::infer::Copies {
        use history::infer::Copies;
        match self.refuted.get(feature) {
            Some(true) => Copies::Refuted,
            Some(false) => Copies::Unconfirmed,
            None if self.rounds >= MAX_PATTERN_ROUNDS => Copies::Limit,
            None => Copies::Compared,
        }
    }
}

/// What one pass of building a history gives: the history, the whole-sketch step to measure
/// next, and the patterns not to write again, each with its source row and whether its stored
/// result may stand in.
type Pass = (
    BuiltHistory,
    Option<RejectedStep>,
    Vec<(usize, String, bool)>,
);

/// The rows of the steps that are written and build bodies.
fn body_rows(mapping: &history::Mapping) -> Vec<usize> {
    mapping
        .features
        .iter()
        .enumerate()
        .filter(|(_, feature)| {
            feature.status == FeatureStatus::Mapped
                && !matches!(feature.kind.as_str(), "sketch" | "spatial_sketch")
        })
        .map(|(row, _)| row)
        .collect()
}

/// Which of the `unproven` patterns the checks speak against, with their rows. `written` are the
/// rows written before the checks cut the history, and `mapping` what is left. A pattern that
/// is still there must not stay one, and where the history was cut at it, its stored result may
/// stand in. Where an earlier step was cut, the difference may be that step's: the history then
/// stands as the checks left it. A pattern of `adjusted` stops the history before it unless its
/// copies are proven, whatever the checks cut: the steps before it are then checked alone.
fn refutable_patterns(
    mapping: &history::Mapping,
    written: &[usize],
    unproven: Vec<(String, bool)>,
    adjusted: &std::collections::BTreeSet<String>,
) -> Vec<(usize, String, bool)> {
    let stands = mapping.result.is_ok();
    let cut = written.iter().copied().find(|row| {
        mapping
            .features
            .get(*row)
            .is_some_and(|feature| feature.status != FeatureStatus::Mapped)
    });
    unproven
        .into_iter()
        .filter_map(|(feature, may_import)| {
            let row = written.iter().copied().find(|row| {
                mapping
                    .features
                    .get(*row)
                    .and_then(|outcome| outcome.source_id.as_deref())
                    == Some(feature.as_str())
            })?;
            let kept = mapping
                .features
                .get(row)
                .is_some_and(|outcome| outcome.status == FeatureStatus::Mapped);
            (stands && (kept || cut == Some(row)) || adjusted.contains(&feature))
                .then_some((row, feature, may_import))
        })
        .collect()
}

/// What the last comparison in `report` says about a history whose bodies match.
fn note_of(report: &Report) -> verify::sizes::Note {
    match report.verification_checks().last() {
        Some(entry) => verify::sizes::note(entry),
        None => Some(Err("not confirmed: the check was not recorded".to_owned())),
    }
}

/// A history as mapped, proved and checked, for a design or a part of an assembly.
pub(crate) struct BuiltHistory {
    pub(crate) mapping: history::Mapping,
    /// What mapping reported.
    pub(crate) notes: Report,
    /// What the checks reported.
    pub(crate) checks: Report,
    /// How the whole history compares with the original, when it maps to its end.
    pub(crate) checked: Option<verify::Outcome>,
    /// What that comparison leaves unconfirmed, or has to add, when the bodies match.
    pub(crate) note: verify::sizes::Note,
    /// What the check of a partial history found.
    pub(crate) partial: Option<Check>,
}

/// An extrude written with the whole of a sketch with several profiles, which the check
/// rejected.
#[derive(Debug)]
pub(crate) struct RejectedStep {
    /// Its source feature id.
    feature: String,
    /// Its source row.
    row: usize,
    /// The history before it, with its blends proven.
    before: history::History,
}

/// The mapped steps of a history that has whole-sketch profiles to confirm, before its check
/// cuts it.
struct WholeSketches {
    history: history::History,
    /// The rows of the steps that build bodies.
    mapped: Vec<usize>,
}

impl WholeSketches {
    /// `None` when no step of the history waits for the check.
    fn of(mapping: &history::Mapping) -> Option<Self> {
        let history = mapping.result.as_ref().ok()?;
        if history.unconfirmed.is_empty() {
            return None;
        }
        Some(Self {
            history: history.clone(),
            mapped: body_rows(mapping),
        })
    }

    /// The first step the check took away, when it is a whole-sketch one with something to
    /// compare its other readings with: a state of its own (`stored`), or the final shape.
    fn rejected(
        mut self,
        mapping: &history::Mapping,
        stored: impl FnOnce(&str) -> bool,
    ) -> Option<RejectedStep> {
        let (row, outcome) = self.mapped.iter().find_map(|row| {
            let outcome = mapping.features.get(*row)?;
            (outcome.status != FeatureStatus::Mapped).then_some((*row, outcome))
        })?;
        let first = self.history.features.iter().position(|feature| {
            feature
                .get("id")
                .and_then(Value::as_u64)
                .and_then(|id| self.history.sources.get(&id))
                == Some(&row)
        })?;
        let whole = self
            .history
            .unconfirmed
            .iter()
            .any(|id| self.history.sources.get(id) == Some(&row));
        let feature = outcome.source_id.clone()?;
        if !whole || !(self.history.last_builder == Some(row) || stored(&feature)) {
            return None;
        }
        self.history.features.truncate(first);
        Some(RejectedStep {
            feature,
            row,
            before: self.history,
        })
    }
}

/// The writer's SolidCraft measurements, as measured inference asks for them.
pub(crate) struct Measuring<'a, 'p> {
    pub(crate) writer: &'a SolidCraftWriter,
    pub(crate) model: &'a Model,
    pub(crate) step: &'a str,
    pub(crate) progress: Option<&'a dutchman_core::Progress<'p>>,
    /// The states the design stores, `model`'s own or those of the design it is a slice of.
    pub(crate) stored: &'a DesignStates<'a>,
    /// The search under way: a writer whose evaluator counts its calls and evaluates the
    /// original once, and that count.
    pub(crate) search: Option<(SolidCraftWriter, std::sync::Arc<evaluator::Budgeted>)>,
    /// The step to measure in this pass, because the check rejected its whole sketch.
    rejected: Option<RejectedStep>,
    /// What the passes so far made of the patterns whose compute option isn't known. `None`
    /// where this pass compares no copies.
    refuted_copies: Option<JudgedPatterns>,
    /// The profiles measured so far, by source feature id.
    choices: std::collections::BTreeMap<String, history::infer::whole_sketch::Choice>,
    /// The time that measuring them has left.
    clock: history::infer::whole_sketch::Clock,
}

impl history::infer::Host for Measuring<'_, '_> {
    fn copies(&self, feature: &str) -> history::infer::Copies {
        use history::infer::Copies;
        match &self.refuted_copies {
            Some(judged) if self.writer.compares_copies() => judged.copies(feature),
            _ => Copies::Unchecked,
        }
    }

    fn builds_twists(&self) -> bool {
        self.writer.twisted_sweeps
    }

    fn retry(&mut self, feature: &str) -> Option<history::infer::whole_sketch::Retry> {
        use history::infer::whole_sketch::Retry;
        if let Some(choice) = self.choices.get(feature) {
            return Some(Retry::Taken(choice.clone()));
        }
        self.rejected
            .as_ref()
            .filter(|step| step.feature == feature)
            .map(|step| Retry::Measure(Box::new(step.before.clone())))
    }

    fn sketch_time(&mut self) -> Duration {
        self.clock.left()
    }

    fn chosen(&mut self, feature: &str, choice: history::infer::whole_sketch::Choice) {
        self.choices.insert(feature.to_owned(), choice);
    }

    fn state_fit(
        &mut self,
        prefix: &history::History,
        stored: &[verify::StoredBody],
    ) -> history::infer::Fit {
        use history::infer::{Fit, Measure};
        let left = self.clock.left();
        if left.is_zero() || self.writer.memory_refusal().is_some() {
            return Fit::Unknown;
        }
        let Ok(cli) = self.writer.selected_evaluator(&self.writer.verification) else {
            return Fit::Unknown;
        };
        let _measuring = self.progress.map(|p| p.measuring());
        let Ok(design) =
            self.writer
                .history_design(self.model, prefix, self.step, Live::History, false)
        else {
            return Fit::Unknown;
        };
        match verify::replay(cli.as_ref(), self.writer.timeout.min(left), &design) {
            (verify::Outcome::Matches, Some(bodies)) => {
                match verify::same_as_stored(stored, &bodies) {
                    Some(Ok(())) => Fit::Matches(Measure {
                        against: dutchman_core::InferredAgainst::StoredBodies,
                        deviation: None,
                    }),
                    Some(Err(why)) => Fit::Differs(why),
                    None => Fit::Unknown,
                }
            }
            (verify::Outcome::Differs(why), _) => Fit::Differs(why),
            _ => Fit::Unknown,
        }
    }

    fn same_solids(&mut self, one: &history::History, other: &history::History) -> Option<bool> {
        let left = self.clock.left();
        if left.is_zero() || self.writer.memory_refusal().is_some() {
            return None;
        }
        let cli = self
            .writer
            .selected_evaluator(&self.writer.verification)
            .ok()?;
        let design = |history: &history::History| {
            self.writer
                .history_design(self.model, history, self.step, Live::History, false)
                .ok()
        };
        verify::same_solids(
            cli.as_ref(),
            self.writer.timeout.min(left),
            &design(one)?,
            &design(other)?,
        )
    }

    fn stored(&mut self, feature: &str) -> Option<Vec<verify::StoredBody>> {
        history::stored_states::exact(&self.stored.after(self.model, feature)?)
    }

    fn shown(&mut self, feature: &str) -> Option<Vec<verify::StoredBody>> {
        history::stored_states::shown(&self.stored.after(self.model, feature)?)
    }

    fn shown_alone(&mut self, feature: &str) -> Option<(String, verify::StoredBody)> {
        let step = self.stored.after(self.model, feature)?;
        let shown = history::stored_states::shown(&step)?;
        let ([row], [body]) = (step.bodies.as_slice(), shown.as_slice()) else {
            return None;
        };
        Some((row.id.clone(), *body))
    }

    fn start_search(&mut self, budget: Duration) -> bool {
        self.search = None;
        if self.writer.memory_refusal().is_some() {
            return false;
        }
        let Ok(cli) = self.writer.selected_evaluator(&self.writer.verification) else {
            return false;
        };
        let mut writer = self.writer.clone();
        writer.timeout = writer.timeout.min(budget);
        let bounded = std::sync::Arc::new(evaluator::Budgeted::new(cli, budget));
        writer.evaluator = Some(std::sync::Arc::new(evaluator::OneOriginal::new(
            bounded.clone(),
        )));
        self.search = Some((writer, bounded));
        true
    }

    fn search_fit(&mut self, prefix: &history::History) -> history::infer::Fit {
        let Some((writer, bounded)) = &self.search else {
            return history::infer::Fit::Unknown;
        };
        let fit = writer.profile_check(
            self.model,
            prefix,
            self.step,
            None,
            true,
            true,
            self.progress,
        );
        bounded
            .refusal()
            .map(history::infer::Fit::Exhausted)
            .unwrap_or(fit)
    }

    fn extent_fit(&mut self, prefix: &history::History, budget: Duration) -> history::infer::Fit {
        use history::infer::{Fit, Measure};
        let Ok(cli) = self.writer.selected_evaluator(&self.writer.verification) else {
            return Fit::Unknown;
        };
        let mut writer = self.writer.clone();
        writer.timeout = writer.timeout.min(budget);
        let bounded = std::sync::Arc::new(evaluator::Budgeted::new(cli, budget));
        writer.evaluator = Some(bounded.clone());
        let Ok(design) = writer.history_design(self.model, prefix, self.step, Live::History, false)
        else {
            return Fit::Unknown;
        };
        let outcome =
            writer.check_measurements(self.model, prefix, self.step, &design, self.progress, true);
        if let Some(why) = bounded.refusal() {
            return Fit::Exhausted(why);
        }
        match outcome {
            Ok(verify::Outcome::Matches) => {}
            Ok(verify::Outcome::Differs(why)) => return Fit::Differs(why),
            _ => return Fit::Unknown,
        }
        let remaining = budget;
        let Ok(cli) = writer.selected_evaluator(&writer.verification) else {
            return Fit::Unknown;
        };
        match verify::body_set_deviation(cli.as_ref(), remaining, &design, prefix.next_id) {
            Some(Ok(deviation)) => Fit::Matches(Measure {
                against: dutchman_core::InferredAgainst::OriginalShape,
                deviation: Some(deviation),
            }),
            Some(Err(why)) if why.contains("exhausted its work budget") => Fit::Exhausted(why),
            Some(Err(why)) => Fit::Differs(why),
            None => bounded
                .refusal()
                .map(Fit::Exhausted)
                .unwrap_or(Fit::Unknown),
        }
    }

    fn recorded_fit(&mut self, prefix: &history::History, recorded: &Model) -> history::infer::Fit {
        use history::infer::{Fit, Measure};
        let writer = self.writer;
        if writer.memory_refusal().is_some() {
            return Fit::Unknown;
        }
        let Ok(cli) = writer.selected_evaluator(&writer.verification) else {
            return Fit::Unknown;
        };
        let _measuring = self.progress.map(|p| p.measuring());
        // The recorded bodies alone, in the frame the replay is built in.
        let mut alone = prefix.clone();
        alone.features.clear();
        let designs =
            step::restate_for_imports(recorded, &mut Report::default()).and_then(|step| {
                Ok((
                    writer.history_design(recorded, &alone, &step, Live::Original, false)?,
                    writer.history_design(self.model, prefix, self.step, Live::History, false)?,
                ))
            });
        let Ok((original, replay)) = designs else {
            return Fit::Unknown;
        };
        match verify::compare_recorded(
            cli.as_ref(),
            writer.timeout,
            &replay,
            &original,
            solid_bodies(recorded),
        ) {
            verify::Outcome::Matches => Fit::Matches(Measure {
                against: dutchman_core::InferredAgainst::StoredBodies,
                deviation: None,
            }),
            verify::Outcome::Differs(why) => Fit::Differs(why),
            verify::Outcome::Unverified(_) => Fit::Unknown,
        }
    }

    fn fit(
        &mut self,
        prefix: &history::History,
        stored: Option<&[verify::StoredBody]>,
        final_state: bool,
        compare: bool,
    ) -> history::infer::Fit {
        self.writer.profile_check(
            self.model,
            prefix,
            self.step,
            stored,
            final_state,
            compare,
            self.progress,
        )
    }

    fn fit_bounded(
        &mut self,
        prefix: &history::History,
        stored: Option<&[verify::StoredBody]>,
        final_state: bool,
        budget: Duration,
    ) -> history::infer::Fit {
        self.writer.bounded_profile_check(
            self.model,
            prefix,
            self.step,
            stored,
            final_state,
            budget,
            self.progress,
        )
    }

    fn checkpoint(
        &mut self,
        records: cadmpeg_ir::document::Topology,
    ) -> Option<history::infer::Checkpoint> {
        let model = history::base::records_model(self.model, records, &self.model.name);
        let step = step::restate(&model, &mut Report::default()).ok()?;
        Some(history::infer::Checkpoint { model, step })
    }

    fn checkpoint_fit(
        &mut self,
        checkpoint: &history::infer::Checkpoint,
        prefix: &history::History,
        budget: Duration,
    ) -> history::infer::Fit {
        use history::infer::Fit;
        match self.writer.bounded_profile_check(
            &checkpoint.model,
            prefix,
            &checkpoint.step,
            None,
            true,
            budget,
            self.progress,
        ) {
            Fit::Matches(measure) => Fit::Matches(history::infer::Measure {
                against: dutchman_core::InferredAgainst::StoredBodies,
                ..measure
            }),
            other => other,
        }
    }

    fn regions(
        &mut self,
        prefix: &history::History,
        sketch: u64,
        budget: Duration,
    ) -> Option<usize> {
        self.writer
            .sketch_regions(self.model, prefix, self.step, sketch, budget)
    }
}

fn report_sketches(features: &[FeatureOutcome], report: &mut Report) {
    for feature in features.iter().filter(|f| {
        (f.kind == "sketch"
            || (f.kind == "spatial_sketch"
                && f.reason
                    .as_deref()
                    .is_some_and(|r| r.contains("not carried after replay failed"))))
            && (f.status == FeatureStatus::Blocked || f.reason.is_some())
    }) {
        report.push(
            Severity::Degraded,
            format!(
                "sketch \"{}\"",
                feature.name.as_deref().unwrap_or("Unnamed")
            ),
            if feature.status == FeatureStatus::Blocked {
                format!(
                    "sketch left out: {}",
                    feature
                        .reason
                        .as_deref()
                        .unwrap_or("its geometry is not resolved")
                )
            } else {
                feature.reason.clone().unwrap_or_default()
            },
        );
    }
}

/// Whether a replay's difference `why` is in a body's measured volume.
fn volume_differs(why: &str) -> bool {
    why.contains(" volume differs:")
        || (why.starts_with("a body's volume is ") && !why.contains("unknown"))
}

/// Notes the Inventor lofts that stay editable with a circle section
/// ([`history::spline_loft::note_circles`]). A replay that differs with nothing left out
/// flattens the whole history, so then no loft stays.
fn note_circle_lofts(
    model: &Model,
    mapping: &history::Mapping,
    checked: Option<&verify::Outcome>,
    report: &mut Report,
) {
    let Ok(history) = &mapping.result else { return };
    if history.stop.is_some() || !matches!(checked, Some(verify::Outcome::Differs(_))) {
        history::spline_loft::note_circles(history, model, report);
    }
}

/// How a design whose history is live ends: with the original geometry, unless the history
/// already is that geometry.
fn final_live(history: &history::History, model: &Model) -> Live {
    if history::base::whole(history, model) {
        Live::Whole
    } else {
        Live::History
    }
}

/// The position of the feature `id`, when it cuts with an open profile.
fn open_cut(history: &history::History, id: u64) -> Option<usize> {
    history.features.iter().position(|feature| {
        feature.get("id").and_then(Value::as_u64) == Some(id) && history::is_open_cut(feature)
    })
}

/// Refuses the proven open cut at `at` when an earlier cut of the same source step takes from
/// another body. Keeps the body of this one for the cuts of that step after it.
fn same_open_cut_body(
    history: &mut history::History,
    at: usize,
    bodies: Option<&[verify::Placed]>,
    names: Option<&[String]>,
) -> Result<(), String> {
    let row = |feature: &Value| {
        let id = feature.get("id").and_then(Value::as_u64)?;
        history.sources.get(&id).copied()
    };
    let Some((cut, bodies)) = history.features.get(at).zip(bodies) else {
        return Ok(());
    };
    let (Some(source), true) = (row(cut), history::is_open_cut(cut)) else {
        return Ok(());
    };
    let Some(body) = cut.get(history::OUTSIDE_BOUNDS).and_then(|bounds| {
        verify::CutBody::of(bounds, cut.get(history::OUTSIDE_TARGETS), bodies, names)
    }) else {
        return Ok(());
    };
    let first = history
        .features
        .iter()
        .take(at)
        .find(|feature| history::is_open_cut(feature) && row(feature) == Some(source))
        .and_then(|feature| feature.get("id").and_then(Value::as_u64));
    if let Some(first) = first {
        match history.open_cut_bodies.get(&first) {
            Some(earlier) => earlier.same(&body)?,
            // A stored state proved the first cut, which says nothing about several bodies.
            None if body == verify::CutBody::Only => {}
            None => return Err(verify::PARTS_DIFFER.to_owned()),
        }
    }
    if let Some(id) = history
        .features
        .get(at)
        .and_then(|cut| cut.get("id").and_then(Value::as_u64))
    {
        history.open_cut_bodies.insert(id, body);
    }
    Ok(())
}

/// Keeps what the report has to say about the reach of the open profile cut at `at`.
fn note_reach(history: &mut history::History, at: usize, note: &str) {
    if let Some(fields) = history.features.get_mut(at).and_then(Value::as_object_mut) {
        fields.insert(history::OUTSIDE_NOTE.to_owned(), Value::from(note));
    }
}

/// The side of its sketch the last feature of `through`, the cut `id`, runs to, along the
/// sketch normal. `None` when the last feature is not `id`.
fn cut_way(through: &history::History, id: u64) -> Option<f64> {
    let row = through.features.last()?;
    if row.get("id").and_then(Value::as_u64) != Some(id) {
        return None;
    }
    Some(
        match row.pointer("/extent/direction").and_then(Value::as_str) {
            Some("negative") => -1.0,
            _ => 1.0,
        },
    )
}

/// `history` ending at the last of its features whose id is in `after`, or `None` when that
/// is its last feature already (or none of them is in it).
fn through_last(history: &history::History, after: &[u64]) -> Option<history::History> {
    let last = history.features.iter().rposition(|feature| {
        feature
            .get("id")
            .and_then(Value::as_u64)
            .is_some_and(|id| after.contains(&id))
    })?;
    if last.saturating_add(1) >= history.features.len() {
        return None;
    }
    let mut prefix = history.clone();
    prefix.features.truncate(last.saturating_add(1));
    Some(prefix)
}

/// `history` up to the last step in `after`, for a question about those steps. The ids of what the
/// design adds to it follow its own last one, so that the later steps, which can change between
/// two proofs, don't make another design of the same steps: it would be asked about again.
fn asked_history(history: &history::History, after: &[u64]) -> history::History {
    let mut asked = through_last(history, after).unwrap_or_else(|| history.clone());
    let ids = asked
        .features
        .iter()
        .filter_map(|feature| feature.get("id")?.as_u64());
    if let Some(last) = ids.max() {
        asked.next_id = last.saturating_add(1);
    }
    asked
}

/// The most launches of SolidCraft that check one step each, where it can't check many in one.
const STATE_LAUNCHES: usize = 16;

/// The bodies of a replay rolled to one step.
type Replay = Vec<verify::states::Replayed>;

/// The first of `steps` that joins, cuts or intersects, changes nothing in the replay and changes
/// a body in the source, and why the history has to stop there: it was given the wrong body, or
/// lies in the wrong place. A step that changes nothing in the source either is right as it is.
fn idle_boolean(
    history: &history::History,
    steps: &[(u64, usize)],
    replays: &[Option<Replay>],
) -> Option<(usize, String)> {
    steps.iter().enumerate().find_map(|(at, (id, _))| {
        let (what, before, after) = boolean_change(history, steps, at)?;
        let replayed = |at: usize| replays.get(at)?.as_deref();
        let (old, new) = verify::states::idle(
            verify::states::Side {
                stored: before,
                replayed: replayed(at.checked_sub(1)?)?,
            },
            verify::states::Side {
                stored: after,
                replayed: replayed(at)?,
            },
        )?;
        let reason = format!(
            "{}: this {what} changes nothing in the rebuilt design, but in the source it changes \
             a body's volume from {old:.6} mm³ to {new:.6} mm³",
            step_name(history, *id)
        );
        Some((at, reason))
    })
}

/// What kind of Boolean step `at` of `steps` is and the states the source stores before and
/// after it, when it is one and changes a body there for certain.
fn boolean_change<'a>(
    history: &'a history::History,
    steps: &[(u64, usize)],
    at: usize,
) -> Option<(&'static str, &'a StoredStep, &'a StoredStep)> {
    let (_, row) = steps.get(at)?;
    let (_, earlier) = steps.get(at.checked_sub(1)?)?;
    let what = history.boolean_of(*row)?;
    let before = history.stored_states.get(earlier)?;
    let after = history.stored_states.get(row)?;
    verify::states::changed(before, after).next()?;
    Some((what, before, after))
}

/// What comparing a history with the source's stored states found.
#[derive(Clone, Debug, Default)]
struct StateWalk {
    /// The source row to stop before, and why, when a step differs.
    stop: Option<(usize, String)>,
    /// The source rows after which every stored body agreed in place and in shape. A step that
    /// was merely compared without conflict confirms nothing.
    confirmed: history::Confirmed,
    /// The source rows after which the replay holds exactly the bodies the source shows, whether
    /// or not it says that it shows them all.
    shown: history::Confirmed,
    /// The source rows whose step is not known to change anything in the replay.
    idle: history::Confirmed,
    /// Those of them, or others, whose stored state also proves that no hole was filled.
    holes_proven: history::Confirmed,
    /// The source rows whose step differs from a stored state that may be short of the step's
    /// last changes, and how. Such a difference confirms nothing.
    unsure: Vec<(usize, String)>,
}

/// What the check of a partial history found out about the steps it keeps.
#[derive(Debug, Default)]
struct Compared {
    /// The kept source rows whose bodies match the source's.
    confirmed: history::Confirmed,
    /// The differences found at kept steps whose stored state may be short.
    unsure: Vec<String>,
    /// Whether `confirmed` rests on the original's finished bodies, not on stored states.
    finished: bool,
    /// Whether the whole replay makes only some of the original's finished bodies, each the same
    /// as one of them. Its final shape then refutes no step and confirms none.
    fewer_bodies: bool,
}

impl Compared {
    /// What `walk` says about the steps `history` keeps. `end`: every body they make matches the
    /// ones the source stores where the history stops, which confirms all of them but those that
    /// differ from their own state.
    fn of(history: &history::History, walk: Option<&StateWalk>, end: bool) -> Self {
        // `sources` still lists the features that were cut off.
        let kept: history::Confirmed = history
            .features
            .iter()
            .filter_map(|feature| history.sources.get(&feature.get("id")?.as_u64()?).copied())
            .collect();
        let unsure: Vec<&(usize, String)> = walk
            .iter()
            .flat_map(|walk| &walk.unsure)
            .filter(|(row, _)| kept.contains(row))
            .collect();
        let confirmed = kept
            .iter()
            .filter(|row| end || walk.is_some_and(|walk| walk.confirmed.contains(row)))
            .filter(|row| unsure.iter().all(|(differs, _)| differs != *row))
            .copied()
            .collect();
        Self {
            confirmed,
            unsure: unsure.into_iter().map(|(_, why)| why.clone()).collect(),
            finished: false,
            fewer_bodies: false,
        }
    }
}

/// What a feature's result proves when only the design's own states record it. `agrees` compares
/// it with the state the design stores there, if it stores one. An outside cut has another
/// proof, `contained`, which needs no state: it decides wherever no state agrees, because a state
/// that disagrees may itself be misplaced.
fn result_proof(
    agrees: Option<Result<(), String>>,
    outside: bool,
    contained: impl FnOnce() -> Result<history::infer::Fit, String>,
) -> Result<history::infer::Fit, String> {
    match agrees {
        Some(Ok(())) => Ok(history::infer::Fit::Matches(history::infer::Measure {
            against: dutchman_core::InferredAgainst::StoredBodies,
            deviation: None,
        })),
        _ if outside => contained(),
        Some(Err(why)) => Err(why),
        None => Err("no recorded result body at this step".to_owned()),
    }
}

/// Whether the region of feature `id` stands only when the source's own result agrees.
fn needs_result(history: &history::History, id: u64) -> bool {
    history.features.iter().any(|feature| {
        feature.get("id").and_then(Value::as_u64) == Some(id)
            && history::region_needs_result(feature)
    })
}

/// The name of the feature with this id, for a reason.
fn step_name(history: &history::History, id: u64) -> &str {
    history
        .features
        .iter()
        .find(|feature| feature.get("id").and_then(Value::as_u64) == Some(id))
        .and_then(|feature| feature.get("name"))
        .and_then(Value::as_str)
        .unwrap_or("Unnamed step")
}

/// The reason a checkpoint walk stops at a feature whose checkpoint it could not check.
const CHECKPOINT_UNVERIFIED: &str = "source checkpoint could not be verified after this feature";

/// Cuts the history before its first selection needing complete replay confirmation.
/// False when it has none.
///
/// `confirmed`: see [`history::History::first_unconfirmed`].
fn unconfirmed_stop(
    mapping: &mut history::Mapping,
    confirmed: &std::collections::BTreeSet<usize>,
) -> bool {
    let Some((source, why)) = mapping
        .result
        .as_ref()
        .ok()
        .and_then(|history| history.first_unconfirmed(confirmed))
    else {
        return false;
    };
    history::shorten(mapping, source, why);
    true
}

/// Stops the history before the first step that needs confirmation, where a step took the only
/// body of its part. The steps before it are those the history would hold without that step.
fn only_body_stop(
    mapping: &mut history::Mapping,
    confirmed: &std::collections::BTreeSet<usize>,
) -> bool {
    mapping
        .result
        .as_ref()
        .is_ok_and(|history| !history.only_bodies.is_empty())
        && unconfirmed_stop(mapping, confirmed)
}

/// The last step of `history` when `walk` found that the replay after it holds exactly the bodies
/// the source shows.
fn shown_at_end(history: &history::History, walk: Option<&StateWalk>) -> Option<u64> {
    let (last, row) = *history::stored_states::steps(history).last()?;
    walk?.shown.contains(&row).then_some(last)
}

/// Whether `replayed`, measured from `history` as it is now, holds exactly the bodies the source
/// shows after its last step. [`shown_at_end`] was measured on the whole history. Cutting that
/// takes back what later steps wrote into the features kept.
fn still_shown(
    history: &history::History,
    walk: Option<&StateWalk>,
    replayed: Option<&[verify::Placed]>,
) -> bool {
    let last = shown_at_end(history, walk).and_then(|last| history.sources.get(&last));
    let stored = last
        .and_then(|row| history.stored_states.get(row))
        .and_then(history::stored_states::shown);
    stored
        .zip(replayed)
        .is_some_and(|(stored, replayed)| verify::same_as_stored(&stored, replayed) == Some(Ok(())))
}

/// Whether a retained feature changes a body, beyond sketches and imported bodies.
fn has_body_edit(history: &history::History) -> bool {
    history.features.iter().any(|feature| {
        !matches!(
            feature.get("type").and_then(Value::as_str),
            Some("sketch" | "import")
        )
    })
}

/// Cuts the history before its first feature written on an assumption ([`history::History::assumed`])
/// that no stored state, in `walk`, proves: for a history nothing else could check. False when
/// it has none.
fn unproven_assumption_stop(mapping: &mut history::Mapping, walk: Option<&StateWalk>) -> bool {
    let nothing = Default::default();
    let confirmed = walk.map_or(&nothing, |walk| &walk.confirmed);
    let Some((source, why)) = mapping
        .result
        .as_ref()
        .ok()
        .and_then(|history| history.first_assumed(confirmed))
    else {
        return false;
    };
    history::shorten(mapping, source, why);
    true
}

/// Cuts the history before its first twist whose sense is assumed, and names the `difference` that
/// the whole history had. False when it has none.
fn unproven_sense_stop(mapping: &mut history::Mapping, difference: Option<&str>) -> bool {
    let Some((source, why)) = mapping
        .result
        .as_ref()
        .ok()
        .and_then(history::History::first_assumed_sense)
    else {
        return false;
    };
    let why = match difference {
        Some(difference) => format!("{why}; {difference}"),
        None => why,
    };
    history::shorten(mapping, source, why);
    true
}

/// Shortens `mapping` before the first flat sheet whose side `replayed` does not prove.
fn unsided_stop(mapping: &mut history::Mapping, replayed: Option<&[verify::Placed]>) -> bool {
    let Some((source, why)) = mapping
        .result
        .as_ref()
        .ok()
        .and_then(|history| history.first_unproven_side(replayed))
    else {
        return false;
    };
    history::shorten(mapping, source, why);
    true
}

/// Cuts the history before its first step that may fill a hole of its sketch and that no
/// stored state, in `walk`, proves. False when it has none.
fn stop_unproven_holes(mapping: &mut history::Mapping, walk: Option<&StateWalk>) -> bool {
    let proven = walk
        .map(|walk| walk.holes_proven.clone())
        .unwrap_or_default();
    let Some((source, why)) = mapping
        .result
        .as_ref()
        .ok()
        .and_then(|history| history.first_unproven_holes(&proven))
    else {
        return false;
    };
    history::shorten(mapping, source, why);
    true
}

fn note_listed_only(report: &mut Report, name: &str) {
    report.push_coded(
        Severity::Degraded,
        name,
        "history/blend-listed-edges",
        LISTED_ONLY,
    );
}

/// Starts the stop reason of a history that keeps every step and still shows the imported
/// final shape.
const ALL_KEPT: &str = "every step is kept: ";

const LISTED_ONLY: &str = "SolidCraft could not run this blend on along the tangent edges past \
    the ones the source lists, so it blends the listed edges only";

/// The history before blends took their listed edges only, the refusal that made them, and
/// their names.
struct Unlisted {
    history: history::History,
    why: String,
    names: Vec<String>,
}

/// Copies the blends `names`, changed in `features`, to the same rows of `references`.
fn keep_listed_references(features: &[Value], references: &mut history::History, names: &[String]) {
    for changed in features.iter().filter(|feature| {
        feature
            .get("name")
            .and_then(Value::as_str)
            .is_some_and(|name| names.iter().any(|listed| listed == name))
    }) {
        if let Some(reference) = references
            .features
            .iter_mut()
            .find(|feature| feature.get("id") == changed.get("id"))
        {
            *reference = changed.clone();
        }
    }
}

/// Cuts the history before its first offset of whole cylinders that `confirmed` lacks. False
/// when it has none.
fn unconfirmed_offset_stop(
    mapping: &mut history::Mapping,
    confirmed: &std::collections::BTreeSet<usize>,
) -> bool {
    let stop = mapping
        .result
        .as_ref()
        .ok()
        .and_then(|history| history.first_offset_cylinder(confirmed));
    let Some((row, why)) = stop else {
        return false;
    };
    history::shorten(mapping, row, why);
    true
}

/// Cuts the history before its first thread that resized a face only its input state gives.
/// False when it has none.
///
/// `confirmed`: see [`history::History::first_unconfirmed`].
fn unconfirmed_resize_stop(
    mapping: &mut history::Mapping,
    confirmed: &std::collections::BTreeSet<usize>,
) -> bool {
    let Some(source) = mapping
        .result
        .as_ref()
        .ok()
        .and_then(|history| history.first_input_resize(confirmed))
    else {
        return false;
    };
    let name = mapping
        .features
        .get(source)
        .and_then(|feature| feature.name.as_deref())
        .unwrap_or("?");
    let why = format!(
        "feature \"{name}\": the thread changed the size of its face, and no comparison with \
         the original could confirm the resized body"
    );
    history::shorten(mapping, source, why);
    true
}

/// Cuts the history before its first split that cuts more than the source did and that no stored
/// body can show. False when it has none, or when every step is kept because each body they make
/// was compared with the original's finished ones.
fn split_beyond_tool_stop(mapping: &mut history::Mapping, compared: &Compared) -> bool {
    let stop = mapping
        .result
        .as_ref()
        .ok()
        .filter(|history| {
            let stop = history.stop.as_deref();
            !(compared.fewer_bodies && stop.is_some_and(|stop| stop.starts_with(ALL_KEPT)))
        })
        .and_then(|history| history.first_split_beyond_tool(&compared.confirmed));
    let Some((row, why)) = stop else {
        return false;
    };
    history::shorten(mapping, row, why);
    true
}

fn partial_summary(history: &history::History) -> String {
    if let Some(why) = history
        .stop
        .as_deref()
        .filter(|stop| stop.starts_with(ALL_KEPT))
    {
        return format!(
            "{why} ({} of {} features rebuilt); the part shows the imported final shape",
            history.rebuilt(),
            history.needing()
        );
    }
    format!(
        "history stopped at {} ({} of {} features rebuilt); the rest is the imported final shape",
        history.stop.as_deref().unwrap_or("a replay difference"),
        history.rebuilt(),
        history.needing()
    )
}

/// How many sheet bodies an assembly places, through its sub-assemblies, each as often as it
/// is placed.
fn placed_sheets(assembly: &dutchman_core::Assembly, depth: usize) -> usize {
    if depth > 64 {
        return 0;
    }
    assembly
        .placements
        .iter()
        .filter_map(|placement| assembly.parts.get(placement.part))
        .map(|part| {
            sheet_bodies(part).saturating_add(
                part.assembly
                    .as_ref()
                    .map_or(0, |inner| placed_sheets(inner, depth + 1)),
            )
        })
        .fold(0, usize::saturating_add)
}

/// How many of the model's bodies are sheets: surfaces, open by design.
fn sheet_bodies(model: &Model) -> usize {
    use cadmpeg_ir::topology::BodyKind;
    model
        .ir
        .geometry
        .bodies
        .iter()
        .filter(|body| {
            body.visible != Some(false) && matches!(body.kind, BodyKind::Sheet | BodyKind::General)
        })
        .count()
}

/// Whether the mapped timeline only retains bodies without a construction recipe.
fn only_stored_geometry(features: &[FeatureOutcome]) -> bool {
    features.iter().any(|f| f.status == FeatureStatus::Mapped)
        && features
            .iter()
            .all(|f| f.status != FeatureStatus::Mapped || f.kind == "stored_geometry")
}

/// The check of a design whose history mapped to no feature row, for `reason`. A source that
/// holds a history only in its design layer (CADIR v11) has features nothing rebuilt: that is
/// a stop, not a design without history.
fn unrebuilt(model: &Model, reason: String) -> Check {
    if design_history_to_rebuild(model) {
        Check::Flattened(reason)
    } else {
        Check::NotApplicable(reason)
    }
}

/// Whether `model` states a feature history in its design layer that the projection into
/// the mappers' rows declines as a whole: the same test `history::map_into` refuses on.
pub(crate) fn design_only_history(model: &Model) -> bool {
    !model.ir.design.features.is_empty()
        && !dutchman_core::design_history::without_design_history(&model.ir)
        && model.ir.projects_nothing()
}

/// Whether a design-only history (see [`design_only_history`]) holds anything to rebuild. A
/// layer of stored solids alone (a base body), or of joints and component inserts, builds
/// nothing a history could: that is a design without history, not a stop.
pub(crate) fn design_history_to_rebuild(model: &Model) -> bool {
    if !design_only_history(model) {
        return false;
    }
    let Ok(rows) = serde_json::to_value(&model.ir.design.features) else {
        return true;
    };
    rows.as_array().into_iter().flatten().any(|row| {
        let kind = row
            .pointer("/definition/operation/kind")
            .and_then(Value::as_str)
            .unwrap_or("");
        !(kind == "stored"
            || kind.contains("joint")
            || kind.contains("insert")
            || kind.contains("occurrence"))
    })
}

/// Why nothing of a design's history is rebuilt, when cadmpeg decodes none of its features:
/// every one it keeps (suppressed ones and those SolidCraft needs none for aside) is in its
/// native form. A feature whose kind is stated but one of whose picks was not read is decoded:
/// its own reason says why it stops. The design converts as geometry, and the history is reported `flattened` with
/// this reason: the source has one, so it is a stop, not a design without history.
fn no_decoded_history(features: &[FeatureOutcome]) -> Option<String> {
    let kept: Vec<&FeatureOutcome> = features
        .iter()
        .filter(|f| matches!(f.status, FeatureStatus::Mapped | FeatureStatus::Blocked))
        .collect();
    let native = kept
        .iter()
        .all(|f| f.status == FeatureStatus::Blocked && f.kind == "native" && f.stated.is_none());
    (!kept.is_empty() && native).then(|| {
        format!(
            "no feature history cadmpeg decodes: {}",
            if kept.len() == 1 {
                "its one feature is kept in its native form".to_owned()
            } else {
                format!("its {} features are kept in their native form", kept.len())
            }
        )
    })
}

/// Whether `model` is a part holding parameters and nothing else: no features and no
/// geometry SolidCraft can import. It is a design of parameters other designs use, written
/// as a design of parameters alone.
fn parameters_only(model: &Model) -> bool {
    model.assembly.is_none()
        && model.ir.design.sketches.is_empty()
        && !model.ir.design.parameters.is_empty()
        && model.ir.design.features.is_empty()
        && matches!(step::restatable(model), Err(Error::NoGeometry(_)))
}

/// A neutral timeline that builds sketches and no solids or surfaces needs no STEP fallback.
/// Use the STEP planner: stored sketch geometry can include a sheet whose faces have no
/// writable bounds, as well as wire bodies. Neither supplies an imported body.
fn sketches_only(model: &Model) -> bool {
    let Ok(features) = serde_json::to_value(&model.ir.design.features) else {
        return false;
    };
    let onshape_sketches = onshape_rows::rows(model, "sketches");
    let onshape_features = onshape_rows::rows(model, "features");
    model.assembly.is_none()
        && model.source_step.is_none()
        && (!model.ir.design.sketches.is_empty() || !onshape_sketches.is_empty())
        && features.as_array().into_iter().flatten().all(|feature| {
            feature
                .pointer("/suppressed/value")
                .and_then(Value::as_bool)
                == Some(true)
                || matches!(
                    feature
                        .pointer("/definition/operation/kind")
                        .and_then(Value::as_str),
                    Some(
                        "sketch"
                            | "spatial_sketch"
                            | "spreadsheet"
                            | "datum"
                            | "curve"
                            | "native"
                            | "reference_image"
                    )
                )
        })
        && onshape_features.iter().all(|feature| {
            feature.get("suppressed").and_then(Value::as_bool) == Some(true)
                || matches!(
                    feature
                        .pointer("/definition/value/kind")
                        .and_then(Value::as_str),
                    Some(
                        "sketch"
                            | "tree_node"
                            | "datum_principal_plane"
                            | "datum_plane"
                            | "datum_offset_plane"
                            | "native"
                            | "reference_image"
                    )
                )
        })
        && matches!(step::geometry_restatable(model), Err(Error::NoGeometry(_)))
}

/// Whether any part `assembly` places, at any depth, has geometry SolidCraft can import.
fn any_part(assembly: &dutchman_core::Assembly) -> bool {
    assembly.parts.iter().any(|part| match &part.assembly {
        Some(sub) => any_part(sub),
        None => step::restatable(part).is_ok(),
    })
}

/// A placement-only design may deliberately retain unavailable linked components.
fn geometry_free_assembly(model: &Model) -> bool {
    model.ir.geometry.bodies.is_empty()
        && model.assembly.as_ref().is_some_and(|assembly| {
            assembly.parts.iter().all(|part| {
                part.ir.geometry.bodies.is_empty()
                    && (part.assembly.is_none() || geometry_free_assembly(part))
            })
        })
}

/// Why a STEP file that would leave nothing to see in the design is refused.
const NO_STEP_SHAPES: &str = "no solids or surfaces were found in this STEP file. Export solid \
    bodies or surfaces from the source CAD program, then convert the new STEP file";

/// Why a STEP file is refused that names shapes of which none could be read for its parts.
const STEP_SHAPES_UNREAD: &str = "none of the shapes in this STEP file could be read, so nothing \
    would be left of the design. Export solid bodies from the source CAD program again, then \
    convert the new STEP file";

/// Whether STEP `text` names a solid, a surface body or a tessellated shape. Text that only
/// mentions one, in a name for example, counts too: SolidCraft then decides.
fn step_names_shapes(text: &str) -> bool {
    [
        "FACETED_BREP",
        "OPEN_SHELL",
        "CLOSED_SHELL",
        "SHELL_BASED_SURFACE",
        "FACE_BASED_SURFACE",
        "B_SPLINE_SURFACE",
        "ADVANCED_FACE",
        "FACE_SURFACE",
        "BOUNDED_SURFACE",
        "TRIMMED_SURFACE",
        "TESSELLATED_",
        "_SURFACE_SET",
        "_SOLID",
        "SOLID_MODEL",
        "CSG_",
    ]
    .iter()
    .any(|entity| text.contains(entity))
}

/// What the report says when an assembly is written as one part by [`flattened_assembly`].
const FLATTENED_ASSEMBLY: &str = "the assembly's placed parts hold no geometry SolidCraft can \
    import, so the design's own bodies are written as one part without component placements";

/// `model` without its assembly, when the assembly places parts but none of them has geometry
/// SolidCraft can import while the design's own bodies do: those bodies are then written as
/// one part instead of failing the conversion.
fn flattened_assembly(model: &Model) -> Option<Model> {
    let assembly = model.assembly.as_ref()?;
    if assembly.placements.is_empty() || model.ir.geometry.bodies.is_empty() || any_part(assembly) {
        return None;
    }
    // Restating reads only the design's own geometry, never its assembly.
    step::restatable(model).ok()?;
    Some(Model {
        assembly: None,
        ..model.clone()
    })
}

/// Whether `model` is an assembly that places no parts, written as an empty design.
fn empty_assembly(model: &Model) -> bool {
    model
        .assembly
        .as_ref()
        .is_some_and(|assembly| assembly.placements.is_empty())
}

/// What the report says of a part that holds sketches and no solids or surfaces.
const SKETCHES_ONLY_NOTE: &str =
    "No solid in this file. This part has only sketches; Dutchman wrote them as sketches.";

/// What makes a body in the source of a design that is written as sketches alone
/// ([`sketches_only`]): a step that is switched off or not converted, or a stored solid.
fn no_solid_causes(model: &Model, features: &[FeatureOutcome]) -> Vec<NoSolidCause> {
    use cadmpeg_ir::design::feature::FeatureOperation;
    let makes_none = |kind: &str| {
        kind.contains("sketch")
            || kind.starts_with("datum")
            || matches!(
                kind,
                "spreadsheet"
                    | "tree_node"
                    | "reference_image"
                    | "sheet_metal_rule"
                    | "cosmetic_thread"
                    | "decal"
                    | "curve"
                    | "insert_component"
                    | "component_transfer"
                    | "mirror_components"
                    | "assembly_joint"
                    | "joint"
                    | "rigid_group"
                    | "component_pattern"
                    | "place"
                    | "place_set"
            )
    };
    // A curve whose construction is not read is reported as a native step, but it is a curve.
    let curves: std::collections::BTreeSet<&str> = model
        .ir
        .design
        .features
        .iter()
        .filter(|feature| matches!(feature.definition.operation, FeatureOperation::Curve(_)))
        .map(|feature| feature.id.as_str())
        .collect();
    let curve = |feature: &FeatureOutcome| {
        let id = feature.source_id.as_deref();
        id.is_some_and(|id| curves.contains(id))
    };
    let stored = match solid_bodies(model) {
        0 => None,
        solids => Some(NoSolidCause::StoredSolids(solids)),
    };
    features
        .iter()
        .filter(|feature| !makes_none(&feature.kind) && !curve(feature))
        .filter_map(|feature| {
            let name = feature.name.as_deref().unwrap_or(&feature.kind).to_owned();
            match feature.status {
                FeatureStatus::Blocked => Some(NoSolidCause::NotConverted(name)),
                FeatureStatus::LeftOut
                    if feature.reason.as_deref() == Some(history::SUPPRESSED) =>
                {
                    Some(NoSolidCause::SwitchedOff(name))
                }
                _ => None,
            }
        })
        .chain(stored)
        .collect()
}

/// What writing an assembly that places no parts does.
fn empty_outcome() -> Outcome {
    Outcome {
        mode: Mode::Import,
        check: Check::NotApplicable("the assembly places no parts".to_owned()),
        features: Vec::new(),
    }
}

/// What writing a design of parameters alone does.
fn parameters_outcome(model: &Model) -> Outcome {
    Outcome {
        mode: Mode::Import,
        check: Check::NotApplicable(format!(
            "the design holds {} and no geometry",
            count(model.ir.design.parameters.len(), "parameter", "parameters")
        )),
        features: Vec::new(),
    }
}

/// `n` and the noun for one or for many.
fn count(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// How many of the model's bodies are solids, each of which should have a volume.
pub(crate) fn expected_bodies(model: &Model) -> verify::Expected {
    verify::Expected {
        solids: solid_bodies(model).max(single_body_regions(model)),
        sheets: sheet_bodies(model),
        single_body_regions: single_body_regions(model),
        surfaced: 0,
        uncounted: false,
        twisted: verify::Twisted::No,
    }
}

fn solid_bodies(model: &Model) -> usize {
    model
        .ir
        .geometry
        .bodies
        .iter()
        .filter(|body| body.kind == cadmpeg_ir::topology::BodyKind::Solid)
        .count()
}

/// Only one solid body gives an unambiguous owner for all imported regions.
/// Keep the ordinary per-piece comparison for mixed or multiple source bodies.
fn single_body_regions(model: &Model) -> usize {
    let geometry = &model.ir.geometry;
    match geometry.bodies.as_slice() {
        [body] if body.kind == cadmpeg_ir::topology::BodyKind::Solid => geometry
            .regions
            .iter()
            .filter(|region| region.body == body.id)
            .count(),
        _ => 0,
    }
}

impl SolidCraftWriter {
    /// Opens geometry written as an import in SolidCraft, when a SolidCraft CLI is found, and
    /// reports it as Degraded when SolidCraft shows less of it than the model holds: geometry
    /// that is wrong but opens would otherwise go unnoticed. Returns the design rewritten,
    /// when it held a body without any geometry ([`empty_bodies`]), and what SolidCraft opens.
    fn check_import(
        &self,
        model: &Model,
        design: &[u8],
        report: &mut Report,
        progress: Option<&dutchman_core::Progress<'_>>,
        evaluator: Option<&std::sync::Arc<dyn SolidCraftEvaluator>>,
    ) -> (Option<Vec<u8>>, Option<verify::Opened>) {
        let expected = expected_bodies(model);
        let mut notes = Report::default();
        let mut opened = self.check_geometry(
            design,
            expected,
            &mut notes,
            progress,
            &model.name,
            evaluator,
        );
        let filled = evaluator
            .filter(|_| opened.as_ref().is_some_and(|opened| opened.empty > 0))
            .and_then(|cli| empty_bodies::fill(cli.as_ref(), self.opening_budget(), design));
        match filled
            .as_ref()
            .and_then(|filled| Some((filled, filled.bytes.as_ref()?)))
        {
            // What was said of the empty bodies no longer holds: check the design again.
            Some((filled, bytes)) => {
                filled.report(report);
                let expected = verify::Expected {
                    surfaced: filled.surfaced_solids(),
                    ..expected
                };
                opened =
                    self.check_geometry(bytes, expected, report, progress, &model.name, evaluator);
            }
            None => {
                report.append(notes);
                if let Some(filled) = &filled {
                    filled.report(report);
                }
            }
        }
        match &opened {
            Some(opened) => missing::opened(model, opened, report),
            None => missing::unchecked(model, report),
        }
        missing::note_open_surfaces(opened.as_ref(), report);
        (filled.and_then(|filled| filled.bytes), opened)
    }

    /// What SolidCraft opens of the whole written design. The opening check of the same bytes
    /// takes this answer over, so its time counts as that of the build's opening.
    fn opened(&self, cli: &dyn SolidCraftEvaluator, design: &[u8]) -> Option<verify::Opened> {
        let started = dutchman_core::time::Instant::now();
        let opened = verify::opened(cli, self.timeout, design);
        self.last_opening.took(started.elapsed());
        opened
    }

    /// Measures an imported part again when refused bodies were left out of it: until then the
    /// failed import counted as all of its bodies.
    fn count_after_refusals(
        &self,
        model: &Model,
        design: &[u8],
        report: &mut Report,
        evaluator: Option<&std::sync::Arc<dyn SolidCraftEvaluator>>,
    ) {
        let left_out = empty_bodies::refused(report);
        let imported = report
            .outcome()
            .is_some_and(|outcome| outcome.mode == Mode::Import);
        // Another import that stays refused opens here from the store without its error.
        if left_out.is_empty()
            || !imported
            || !empty_bodies::one_import(design)
            || self.memory_refusal().is_some()
        {
            return;
        }
        if let Some(opened) = evaluator.and_then(|cli| self.opened(cli.as_ref(), design)) {
            missing::opened_without(model, &opened, &left_out, report);
            missing::note_open_surfaces(Some(&opened), report);
        }
    }

    /// Judges a part's history that SolidCraft verified. It matches the original, and the
    /// original itself may be incomplete.
    fn check_verified(
        &self,
        model: &Model,
        design: &[u8],
        report: &mut Report,
        evaluator: Option<&std::sync::Arc<dyn SolidCraftEvaluator>>,
    ) {
        if self.memory_refusal().is_some() {
            return;
        }
        if let Some(opened) = evaluator.and_then(|cli| self.opened(cli.as_ref(), design)) {
            missing::opened(model, &opened, report);
            missing::note_open_surfaces(Some(&opened), report);
            self.compare_shape(model, Some(&opened), report);
        } else {
            missing::note_open_surfaces(None, report);
            self.compare_shape(model, None, report);
        }
    }

    /// Compares the solids SolidCraft opened with what the source says of their volume. When
    /// it opened nothing although checking was asked for, and the source has something to
    /// compare with, says that nothing was compared.
    fn compare_shape(&self, model: &Model, opened: Option<&verify::Opened>, report: &mut Report) {
        let unconfirmed = match opened {
            Some(opened) => {
                shape::compare(model, opened, report);
                None
            }
            None if !matches!(self.verification, Verification::Off) => {
                let why = self.unopened("SolidCraft did not open the result");
                shape::skipped(model, report, &why);
                Some(why)
            }
            None => return,
        };
        let balls = balls::doubtful(model);
        if balls.is_empty() {
            return;
        }
        let why = unconfirmed.or_else(|| {
            let source = SourceShape::of(model, report);
            let solids = opened.map_or(&[][..], |opened| opened.solids.as_slice());
            balls::unconfirmed(&balls, source.as_ref().map_err(String::as_str), solids)
        });
        if let Some(why) = why {
            balls::record(model, balls, why, report);
        }
    }

    /// Why SolidCraft gave no answer about a design: a time limit that ran out, or `otherwise`.
    fn unopened(&self, otherwise: &str) -> String {
        self.construction_failure
            .get()
            .filter(|why| evaluator::out_of_time(why))
            .map_or_else(|| otherwise.to_owned(), Clone::clone)
    }

    /// Judges the parts of an assembly one by one: all of them when the opened design leaves
    /// a doubt, and otherwise those whose source volume its solids don't show and, when its
    /// surfaces hold too few faces, those with surface bodies. Each distinct part is opened
    /// once at most, within the time of the opening check.
    fn check_parts(
        &self,
        name: &str,
        assembly: &dutchman_core::Assembly,
        opened: Option<&verify::Opened>,
        report: &mut Report,
        evaluator: Option<&std::sync::Arc<dyn SolidCraftEvaluator>>,
    ) {
        missing::note_open_surfaces(opened, report);
        let repeats = repeats::find(assembly);
        let mut parts = Vec::new();
        repeats::leaves(assembly, &repeats, &mut Vec::new(), &mut parts);
        parts.retain(|part| !part.ir.geometry.bodies.is_empty());
        let sources: Vec<_> = parts
            .iter()
            .map(|part| SourceShape::of_part(part, report))
            .collect();
        let balls: Vec<_> = parts.iter().map(|part| balls::doubtful(part)).collect();
        let mut uncompared = shape::Uncompared::default();
        let (Some(opened), Some(cli)) = (opened, evaluator) else {
            let compares = !matches!(self.verification, Verification::Off);
            for (part, source) in parts.iter().zip(&sources) {
                missing::unchecked(part, report);
                if compares && source.is_ok() {
                    uncompared.add(
                        &part.name,
                        self.unopened("SolidCraft did not open the result"),
                    );
                }
            }
            for (part, balls) in parts.iter().zip(balls) {
                if compares && !balls.is_empty() {
                    let why = self.unopened("SolidCraft did not open the result");
                    balls::record(part, balls, why, report);
                }
            }
            uncompared.report(report);
            return;
        };
        let counts = repeats::placed(assembly, &repeats, self.joints);
        let placed: Vec<repeats::Placed> = parts
            .iter()
            .map(|&part| {
                let count = counts.get(&std::ptr::from_ref(part));
                count.copied().unwrap_or_default()
            })
            .collect();
        let totals: Vec<usize> = placed.iter().map(|placed| placed.total).collect();
        let doubt = missing::parts_in_doubt(&parts, &totals, opened, report);
        let mut settled = if doubt {
            vec![false; parts.len()]
        } else {
            let sought: Vec<_> = parts
                .iter()
                .zip(&sources)
                .zip(&placed)
                .map(|((part, source), placed)| shape::Sought {
                    source: source.as_ref().ok(),
                    placed: placed.total,
                    turned: placed.turned,
                    bodies: part.ir.geometry.bodies.len(),
                })
                .collect();
            shape::settle(&sought, &opened.solids)
        };
        // Among the solids of the assembly another one can hide a ball face on the wrong side.
        for (settled, balls) in settled.iter_mut().zip(&balls) {
            *settled &= balls.is_empty();
        }
        // Surface bodies don't show by closing that they are whole: their faces are counted
        // over the whole assembly.
        let mut surfaces_not_compared = None;
        let short =
            missing::surface_shortage(&parts, &totals, opened, report).unwrap_or_else(|why| {
                // Parts in doubt are each compared by themselves.
                surfaces_not_compared = (!doubt).then(|| why.to_owned());
                None
            });
        let surfaces = short
            .as_ref()
            .map_or_else(|| vec![false; parts.len()], |short| short.parts.clone());
        // Whether a part with surfaces, opened by itself, explains the shortage or says why not.
        let mut explained = false;
        let mut checks: Vec<_> = parts
            .iter()
            .zip(&sources)
            .zip(placed.iter().zip(&settled).zip(&surfaces))
            .map(|((&part, source), ((&placed, &settled), &surface))| {
                // The original of a partly kept history was opened when the part was prepared.
                let judged = report.parts().iter().any(|known| {
                    known.name == part.name && matches!(known.check, Check::Partial(_))
                });
                (judged, part, source, placed, settled, surface)
            })
            .collect();
        // What is only compared comes after what still has to be checked for missing geometry.
        // A part whose solid may be the one that opens without a volume comes first: the time can
        // run out before all are opened.
        checks
            .sort_by_cached_key(|check| (check.0, !missing::holds_unproven_solid(check.1, opened)));
        let started = dutchman_core::time::Instant::now();
        let budget = self
            .part_check_timeout
            .unwrap_or_else(|| self.opening_budget());
        let mut alone = Vec::new();
        let records: Vec<_> = parts.iter().map(|part| missing::record(part)).collect();
        for &(judged, part, source, placed, settled, surface) in &checks {
            let record = missing::record(part);
            let known = judged
                && report
                    .missing_geometry()
                    .any(|known| known.same_part(&record) && known.volumes.is_empty());
            let compare = source
                .as_ref()
                .ok()
                .filter(|_| placed.total > 0 && !settled && !known);
            let judge = !judged && (doubt || surface || compare.is_some());
            if surface && judged {
                explained |= report
                    .missing_geometry()
                    .any(|known| known.same_part(&record))
                    || missing::not_compared(part, report);
            }
            if !judge && compare.is_none() {
                continue;
            }
            let remaining = budget.saturating_sub(started.elapsed());
            let low_memory = self.memory_refusal().is_some();
            if remaining.is_zero() || low_memory {
                let why = |no_memory: &str| part_left_closed(low_memory, budget, no_memory);
                if judge {
                    missing::unchecked(part, report);
                    if surface {
                        surfaces_not_compared.get_or_insert_with(|| {
                            why("there was no memory left to open their parts by themselves")
                        });
                    }
                }
                if compare.is_some() {
                    uncompared.add(
                        &part.name,
                        why("there was no memory left to open it by itself"),
                    );
                }
                continue;
            }
            let mut notes = Report::default();
            let design = step::restate_for_imports(part, &mut notes)
                .and_then(|step| self.import_design(part, &step, None, &mut notes));
            match design {
                Ok(design) => {
                    let limit = self.timeout.min(remaining);
                    let mut opened = verify::opened(cli.as_ref(), limit, &design);
                    // Measure the part as it is written: without empty bodies.
                    if opened.as_ref().is_some_and(|opened| opened.empty > 0) {
                        let filled = empty_bodies::fill(cli.as_ref(), limit, &design);
                        if let Some(bytes) = filled.and_then(|filled| filled.bytes) {
                            opened = verify::opened(cli.as_ref(), limit, &bytes);
                        }
                    }
                    match opened {
                        Some(opened) => {
                            if judge {
                                let alike = records
                                    .iter()
                                    .filter(|known| known.same_part(&record))
                                    .count();
                                if alike > 1 {
                                    missing::opened_of_several(part, &opened, report);
                                } else {
                                    missing::opened(part, &opened, report);
                                }
                                if surface {
                                    explained |= report
                                        .missing_geometry()
                                        .any(|known| known.same_part(&record))
                                        || missing::not_compared(part, report);
                                }
                            }
                            if let Some(source) = compare {
                                alone.push((part, source, placed.mirrored > 0, opened));
                            }
                        }
                        None => {
                            if judge {
                                missing::unchecked(part, report);
                                if surface {
                                    surfaces_not_compared.get_or_insert_with(|| {
                                        self.unopened(
                                            "SolidCraft did not open their parts by themselves",
                                        )
                                    });
                                }
                            }
                            if compare.is_some() {
                                uncompared.add(
                                    &part.name,
                                    self.unopened("SolidCraft did not open it by itself"),
                                );
                            }
                        }
                    }
                }
                // It could not be written, so the assembly lacks it.
                Err(_) if judge => {
                    missing::left_out(part, report);
                    explained |= surface;
                }
                Err(_) => uncompared.add(&part.name, "it could not be written by itself"),
            }
        }
        missing::solids_only_in_assembly(name, &parts, &totals, opened, report);
        // After every part was judged: a part's record replaces one of the same name and counts.
        for (part, source, mirrored, opened) in &alone {
            if let Some(why) = shape::compare_part(part, opened, source, *mirrored, report) {
                uncompared.add(&part.name, why);
            }
        }
        for (((&part, source), placed), balls) in parts.iter().zip(&sources).zip(&placed).zip(balls)
        {
            if balls.is_empty() || placed.total == 0 {
                continue;
            }
            let by_itself = alone.iter().find(|(known, ..)| std::ptr::eq(*known, part));
            let why = match (source, by_itself) {
                (Ok(source), Some((.., opened))) => {
                    balls::unconfirmed(&balls, Ok(source), &opened.solids)
                }
                (Ok(_), None) => Some("SolidCraft did not open the part by itself".to_owned()),
                (Err(why), _) => Some(why.clone()),
            };
            if let Some(why) = why {
                balls::record(part, balls, why, report);
            }
        }
        for &(_, part, source, placed, ..) in &checks {
            let Err(why) = source else {
                continue;
            };
            let record = missing::record(part);
            let reported = report
                .missing_geometry()
                .any(|known| known.same_part(&record));
            // The solid of a flexible use is only written once it matched its mesh.
            let matched = dutchman_core::flexible_use(part).is_some();
            if placed.total > 0 && !reported && !matched {
                uncompared.add(&part.name, why.as_str());
            }
        }
        uncompared.report(report);
        match (surfaces_not_compared, short) {
            (Some(why), _) => missing::surfaces_not_compared(report, &why),
            (None, Some(short)) if !explained => missing::only_in_assembly(report, &short),
            _ => {}
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn check_geometry(
        &self,
        design: &[u8],
        expected: verify::Expected,
        report: &mut Report,
        progress: Option<&dutchman_core::Progress<'_>>,
        name: &str,
        evaluator: Option<&std::sync::Arc<dyn SolidCraftEvaluator>>,
    ) -> Option<verify::Opened> {
        if let Some(why) = self.memory_refusal() {
            report.push(Severity::Info, HISTORY, why);
            return None;
        }
        let cli = match evaluator
            .cloned()
            .map(Ok)
            .unwrap_or_else(|| self.selected_evaluator(&self.verification))
        {
            Ok(cli) => cli,
            // Report a CLI that was found but cannot check the design.
            Err(verify::NoCli::TooOld(why) | verify::NoCli::Blocked(why)) => {
                report.push_at(
                    Stage::SolidCraft,
                    Severity::Info,
                    GEOMETRY,
                    format!("not checked: {why}"),
                );
                return None;
            }
            Err(verify::NoCli::NotFound(_)) => return None,
        };
        if let Some(why) = self.memory_refusal() {
            report.push(Severity::Info, HISTORY, why);
            return None;
        }
        let _checking = progress.map(|p| {
            p.step(
                dutchman_core::StepKind::CheckingGeometry,
                Some(name),
                Some(self.timeout),
                Some(work::TRANSPORT_STOP),
            )
        });
        let (shown, opened) = verify::check_import(cli.as_ref(), self.timeout, design, expected);
        if expected.sheets > 0 && !matches!(shown, verify::Shown::Unchecked(_)) {
            report.push_at(
                Stage::SolidCraft,
                Severity::Info,
                GEOMETRY,
                format!(
                    "{} surface bod{} (sheets, open by design) not checked for a volume or a \
                     closed shell",
                    expected.sheets,
                    if expected.sheets == 1 { "y" } else { "ies" }
                ),
            );
        }
        match shown {
            verify::Shown::Whole => {}
            verify::Shown::Short(what) => {
                report.push_at(Stage::SolidCraft, Severity::Degraded, GEOMETRY, what);
            }
            verify::Shown::Unchecked(why) => {
                report.push_at(
                    Stage::SolidCraft,
                    Severity::Info,
                    GEOMETRY,
                    format!("not checked: {why}"),
                );
            }
        }
        opened
    }
}

impl SolidCraftWriter {
    fn write_design(
        &self,
        model: &Model,
        report: &mut Report,
        progress: Option<&dutchman_core::Progress<'_>>,
    ) -> Result<Vec<u8>, Error> {
        let recovered = step::recover_voids(model, report);
        let model = recovered.as_ref().unwrap_or(model);
        if self.import_only {
            report.mark_history_not_asked();
        }
        if let Some(document) = &model.openscad {
            let mut bytes = Vec::new();
            self.write_openscad(model, document, &mut bytes, report)?;
            return Ok(bytes);
        }
        if self.stands_up.is_none() {
            let writer = self.oriented(report);
            return writer.write_design(model, report, progress);
        }
        document::report_scoped_attributes(model, report);
        let _preparing = progress
            .filter(|_| model.assembly.is_none())
            .map(|p| p.stage_step(dutchman_core::StepKind::Preparing, Some(&model.name)));
        #[cfg(all(debug_assertions, not(target_family = "wasm")))]
        if model.assembly.is_none() {
            slow_part(&model.name);
        }
        if let Some(flat) = flattened_assembly(model) {
            report.push(Severity::Degraded, GEOMETRY, FLATTENED_ASSEMBLY);
            return self.write_design(&flat, report, progress);
        }
        report.set_threads(self.threads, 1);
        if empty_assembly(model) {
            if let Some(assembly) = model.assembly.as_ref().filter(|a| !a.left_out.is_empty()) {
                return Err(dutchman_core::nothing_placed(&assembly.left_out));
            }
            report.push(
                Severity::Info,
                GEOMETRY,
                "none: the assembly places no parts",
            );
            let bytes =
                container::Container::empty().finish(&document::parameters_design(model, &[]))?;
            report.set_outcome(empty_outcome());
            let bytes = self.with_thumbnail(bytes, report);
            return Ok(bytes);
        }
        let final_evaluator = self.final_evaluator();
        // The rebuilt solids belong to this design alone.
        let mut own = self.clone();
        own.rebuilt = flexible::Rebuilt::default();
        let flexed = flexible::rebuild(&own, model, report, progress);
        let (writer, model) = match &flexed {
            Some(flexed) => (&own, flexed),
            None => (self, model),
        };
        if let Some(assembly) = &model.assembly {
            let bytes = assembly::write(writer, model, assembly, report, progress)?;
            // The meshes of placed components are written with those. The others are in the
            // coordinates of the design itself: placing them inside the solid components would
            // apply those transforms a second time.
            let meshes = mesh::bodies(model, self.resolved_version());
            let bytes = if meshes.is_empty() {
                bytes
            } else {
                mesh::add_to_container(&bytes, model, &meshes, self.should_stand_up(), report)?
            };
            let checking = dutchman_core::time::Instant::now();
            let bytes =
                self.check_opening_recording(bytes, report, final_evaluator.as_ref(), false)?;
            // Each part is placed any number of times, so only SolidCraft's own warnings count.
            let expected = verify::Expected {
                sheets: placed_sheets(assembly, 0),
                surfaced: empty_bodies::surfaced(report),
                uncounted: true,
                twisted: verify::Twisted::No,
                ..verify::Expected::default()
            };
            let opened = self.check_geometry(
                &bytes,
                expected,
                report,
                progress,
                &model.name,
                final_evaluator.as_ref(),
            );
            // Before the parts are opened alone, so the finished design's measurement is reused.
            self.check_places(
                model,
                assembly,
                &bytes,
                report,
                final_evaluator.as_ref(),
                checking,
            );
            self.check_parts(
                &model.name,
                assembly,
                opened.as_ref(),
                report,
                final_evaluator.as_ref(),
            );
            let bytes = self.with_thumbnail(bytes, report);
            if let Some(p) = progress {
                // Keep the root design outstanding through final checks and output writing.
                p.finish_work((model.ir.design.features.len() as u64).max(1));
                p.end_assembly();
            }
            return Ok(bytes);
        }
        if mesh::only(model, self.resolved_version()) {
            let bodies = mesh::bodies(model, self.resolved_version());
            let mut doc = document::parameters_design(model, &[]);
            mesh::add_to_design(&mut doc, model, &bodies, self.should_stand_up(), report)?;
            let mut design = container::Container::empty();
            for body in &bodies {
                let (name, bytes) = mesh::blob(body);
                design.add_blob(&name, &bytes)?;
            }
            let bytes = design.finish(&doc)?;
            report.set_outcome(Outcome {
                mode: Mode::Import,
                check: Check::NotApplicable(
                    "the design holds mesh bodies, kept as they are; there is no history to replay"
                        .to_owned(),
                ),
                features: Vec::new(),
            });
            // The source may hold faces besides its mesh that the reader could not state.
            missing::written_without_step(model, report);
            let bytes = self.check_opening(bytes, report, final_evaluator.as_ref())?;
            let bytes = self.with_thumbnail(bytes, report);
            return Ok(bytes);
        }
        if parameters_only(model) {
            let (params, _) = history::params::map(model, report);
            report.push(
                Severity::Info,
                GEOMETRY,
                format!(
                    "none: the design holds {} and no geometry",
                    count(params.len(), "parameter", "parameters")
                ),
            );
            let bytes = container::Container::empty()
                .finish(&document::parameters_design(model, &params))?;
            report.set_outcome(parameters_outcome(model));
            let bytes = self.with_thumbnail(bytes, report);
            return Ok(bytes);
        }
        if sketches_only(model) {
            if self.import_only || !self.sketches {
                return Err(Error::NoGeometry("the design contains only sketches; enable sketches and editable history to convert it".to_owned()));
            }
            let mapping = history::map_with_sketches(model, report, self.resolved_version(), true);
            let history = mapping.result.map_err(Error::Encode)?;
            if let Some(reason) = history
                .stop
                .as_ref()
                .filter(|_| history.features.is_empty())
            {
                return Err(Error::NoGeometry(format!(
                    "the design contains only sketches, and none of them could be converted: {reason}"
                )));
            }
            report.push(
                Severity::Info,
                GEOMETRY,
                "the design contains sketches and no bodies",
            );
            let causes = no_solid_causes(model, &mapping.features);
            if causes.is_empty() {
                report.set_result_note(SKETCHES_ONLY_NOTE);
            }
            report.record_no_solid(causes);
            report.push(Severity::Info, HISTORY, self.history_summary(&history));
            let bytes = self.history_design_report(
                model,
                &history,
                "",
                Live::Whole,
                self.should_stand_up(),
                report,
            )?;
            report.set_outcome(Outcome {
                mode: if history.stop.is_some() {
                    Mode::PartialHistory
                } else {
                    Mode::History
                },
                check: match &history.stop {
                    Some(reason) => {
                        let replay = match self.check_sketches(&bytes, final_evaluator.as_ref()) {
                            Check::Verified => "sketches replayed without errors or bodies".to_owned(),
                            Check::Partial(why) | Check::Differs(why) | Check::Unverified(why)
                            | Check::Flattened(why) | Check::NotApplicable(why) => why,
                        };
                        Check::Partial(format!("sketches retained; source history not supported yet: {reason}; {replay}"))
                    },
                    None => self.check_sketches(&bytes, final_evaluator.as_ref()),
                },
                features: mapping.features,
            });
            let bytes = self.check_opening(bytes, report, final_evaluator.as_ref())?;
            let bytes = self.with_thumbnail(bytes, report);
            return Ok(bytes);
        }
        let step = match &model.source_step {
            // Curves and points alone would show as a design with nothing in it.
            Some(text)
                if model.ir.geometry.faces.is_empty()
                    && model.ir.design.features.is_empty()
                    && !step_names_shapes(text) =>
            {
                return Err(Error::NoGeometry(NO_STEP_SHAPES.to_owned()));
            }
            // A STEP input goes to SolidCraft as it is: restating it would only lose detail.
            Some(text) => {
                report.push(
                    Severity::Info,
                    GEOMETRY,
                    "the STEP file is passed to SolidCraft as it is",
                );
                if let Some(surfaces) = model.source_open_surfaces() {
                    report.record_open_surfaces(surfaces);
                }
                std::borrow::Cow::Borrowed(text.as_str())
            }
            None => std::borrow::Cow::Owned(step::restate_for_imports(model, report)?),
        };
        let (bytes, outcome) = if self.import_only {
            report.push(
                Severity::Info,
                HISTORY,
                format!("not written ({})", self.import_only_reason),
            );
            let outcome = Outcome {
                mode: Mode::Import,
                check: Check::NotApplicable(self.import_only_reason.clone()),
                features: Vec::new(),
            };
            let references = self.sketches.then(|| history::sketches(model, report).0);
            (
                self.import_design(model, &step, references.as_ref(), report)?,
                outcome,
            )
        } else {
            let stored = DesignStates::new(model, report.losses(), true);
            let built = self.build_history(
                model,
                &step,
                &stored,
                &report.history_losses(),
                false,
                progress,
                final_evaluator.as_ref(),
            )?;
            let BuiltHistory {
                mut mapping,
                notes: mut history_report,
                checks,
                checked,
                note,
                partial: partial_check,
            } = built;
            report.append(checks);

            note_circle_lofts(model, &mapping, checked.as_ref(), report);
            mapping.withdraw_notes(&mut history_report);
            // Last, on the history as it will be written: everything above ran on numbers.
            if let Ok(history) = &mut mapping.result {
                self.settle_names(model, history, &step, progress, report);
            }

            report.append(std::mem::take(&mut mapping.notes));
            report_sketches(&mapping.features, report);
            let flat = |reason: String| Outcome {
                mode: Mode::Import,
                check: Check::Flattened(reason),
                features: mapping.features.clone(),
            };
            let helper_notes = history::helper_notes(&history_report);
            let written = match (&mapping.result, no_decoded_history(&mapping.features)) {
                (Err(_), Some(why)) => {
                    report.append(history_report);
                    report.push(Severity::Info, HISTORY, format!("not written: {why}"));
                    let outcome = Outcome {
                        mode: Mode::Import,
                        check: Check::Flattened(why),
                        features: mapping.features.clone(),
                    };
                    (
                        self.import_design(model, &step, Some(&mapping.references), report)?,
                        outcome,
                    )
                }
                (Err(reason), None) => {
                    report.append(history_report);
                    let outcome = if mapping.features.is_empty() {
                        Outcome {
                            mode: Mode::Import,
                            check: unrebuilt(model, reason.clone()),
                            features: Vec::new(),
                        }
                    } else {
                        flat(reason.clone())
                    };
                    // A history the decoder left out is not one the design lacks.
                    let why = match &outcome.check {
                        Check::NotApplicable(_) => report.history_left_out(None),
                        _ => None,
                    };
                    let why = why.unwrap_or(reason).to_owned();
                    report.push(Severity::Info, HISTORY, format!("flattened: {why}"));
                    (
                        self.import_design(model, &step, Some(&mapping.references), report)?,
                        outcome,
                    )
                }
                (Ok(history), _) if history.stop.is_some() => {
                    report.append(history_report);
                    let check =
                        partial_check.unwrap_or_else(|| Check::Partial(partial_summary(history)));
                    if let Check::Partial(message) = &check {
                        report.push(Severity::Degraded, HISTORY, message);
                    }
                    let live = if self.writes_rest_visibly(history) {
                        Live::Partial
                    } else {
                        Live::PartialHidden
                    };
                    let written = self.history_design_report(
                        model,
                        history,
                        &step,
                        live,
                        self.should_stand_up(),
                        report,
                    )?;
                    // Check the visible original separately: hidden editable bodies also
                    // appear in SolidCraft's numerical eval result. The written design isn't
                    // the same input, so its own opening check can't take over this answer.
                    let original =
                        self.history_design(model, history, &step, Live::Original, false)?;
                    // The written design embeds the same original, which the final check
                    // rewrites the same way when it holds an empty body.
                    let (_, opened) = self.check_import(
                        model,
                        &original,
                        report,
                        progress,
                        final_evaluator.as_ref(),
                    );
                    self.compare_shape(model, opened.as_ref(), report);
                    (
                        written,
                        Outcome {
                            mode: Mode::PartialHistory,
                            check,
                            features: mapping.features.clone(),
                        },
                    )
                }
                (Ok(history), _) if !history.frozen.is_empty() => {
                    report.append(history_report);
                    // A stored body that no replay compared stays beside the original.
                    let unverified = match &checked {
                        Some(verify::Outcome::Matches) => None,
                        Some(verify::Outcome::Unverified(why) | verify::Outcome::Differs(why)) => {
                            Some(why.as_str())
                        }
                        None => Some("not checked"),
                    };
                    let live = if unverified.is_some() {
                        Live::Unverified
                    } else {
                        Live::History
                    };
                    let written = self.history_design_report(
                        model,
                        history,
                        &step,
                        live,
                        self.should_stand_up(),
                        report,
                    )?;
                    let steps = format!("\"{}\"", history.frozen.join("\", \""));
                    let steps = if history.frozen.len() == 1 {
                        format!("{steps} is a frozen shape")
                    } else {
                        format!("{steps} are frozen shapes")
                    };
                    let proof = unverified.map_or_else(
                        || "the final shape is verified against the original in SolidCraft".to_owned(),
                        |why| format!("unverified: {why}; kept hidden beside the original, which stays the visible model"),
                    );
                    let message = format!(
                        "{}; {steps}, not rebuilt, so parameters used before it no longer change the shape after it; {proof}",
                        self.history_summary(history),
                    );
                    report.push(Severity::Degraded, HISTORY, &message);
                    // The replay matched our own import, which may itself lack geometry. The
                    // source is another witness.
                    let opened = if unverified.is_none() {
                        // The written design shows the same bodies, and is opened anyway.
                        let opened = final_evaluator
                            .as_ref()
                            .and_then(|cli| self.opened(cli.as_ref(), &written));
                        match &opened {
                            Some(opened) => missing::opened(model, opened, report),
                            None => missing::unchecked(model, report),
                        }
                        missing::note_open_surfaces(opened.as_ref(), report);
                        opened
                    } else {
                        // The hidden history's bodies would hide what the original lacks.
                        let original =
                            self.history_design(model, history, &step, Live::Original, false)?;
                        self.check_import(
                            model,
                            &original,
                            report,
                            progress,
                            final_evaluator.as_ref(),
                        )
                        .1
                    };
                    self.compare_shape(model, opened.as_ref(), report);
                    let outcome = Outcome {
                        mode: Mode::PartialHistory,
                        check: Check::Partial(message),
                        features: mapping.features.clone(),
                    };
                    (written, outcome)
                }
                (Ok(history), _) if only_stored_geometry(&mapping.features) => {
                    report.append(history_report);
                    let written = self.history_design_report(
                        model,
                        history,
                        &step,
                        final_live(history, model),
                        self.should_stand_up(),
                        report,
                    )?;
                    let outcome = Outcome {
                        mode: Mode::Import,
                        check: Check::NotApplicable(history::base::STORED_SOLID.to_owned()),
                        features: mapping.features.clone(),
                    };
                    (written, outcome)
                }
                (Ok(history), _) => {
                    let written = self.history_design_report(
                        model,
                        history,
                        &step,
                        final_live(history, model),
                        self.should_stand_up(),
                        report,
                    )?;
                    let summary = self.history_summary(history);
                    let written_as = |check| Outcome {
                        mode: Mode::History,
                        check,
                        features: mapping.features.clone(),
                    };
                    match checked.unwrap_or(verify::Outcome::Unverified("not checked".to_owned())) {
                        verify::Outcome::Matches => {
                            report.append(history_report);
                            if let Some(Err(why)) = note {
                                report.push_at(
                                    Stage::SolidCraft,
                                    Severity::Degraded,
                                    HISTORY,
                                    format!("{summary}; {why}"),
                                );
                                (written, written_as(Check::Unverified(why)))
                            } else {
                                report.push(
                                    Severity::Info,
                                    HISTORY,
                                    format!(
                                        "{summary}; verified against the original in SolidCraft"
                                    ),
                                );
                                if let Some(Ok(note)) = note {
                                    report.push(Severity::Info, HISTORY, note);
                                }
                                (written, written_as(Check::Verified))
                            }
                        }
                        verify::Outcome::Unverified(why)
                            if self.keep_unverified_history_hidden(history) =>
                        {
                            let why = history.with_shortage(why);
                            report.append(history_report);
                            let message = format!(
                                "{summary}; unverified: {why}; kept hidden beside the original, which stays the visible model"
                            );
                            report.push_at(
                                Stage::SolidCraft,
                                Severity::Degraded,
                                HISTORY,
                                &message,
                            );
                            let written = self.history_design_report(
                                model,
                                history,
                                &step,
                                Live::Unverified,
                                self.should_stand_up(),
                                report,
                            )?;
                            (
                                written,
                                Outcome {
                                    mode: Mode::PartialHistory,
                                    check: Check::Unverified(why),
                                    features: mapping.features.clone(),
                                },
                            )
                        }
                        verify::Outcome::Unverified(why) => {
                            report.append(history_report);
                            report.push_at(
                                Stage::SolidCraft,
                                Severity::Info,
                                HISTORY,
                                format!("{summary}; unverified: {why}"),
                            );
                            (written, written_as(Check::Unverified(why)))
                        }
                        verify::Outcome::Differs(why) => {
                            report.append(helper_notes);
                            let reason = format!("replay differs ({why})");
                            report.push(Severity::Info, HISTORY, format!("flattened: {reason}"));
                            (
                                self.import_design(
                                    model,
                                    &step,
                                    Some(&mapping.references),
                                    report,
                                )?,
                                flat(reason),
                            )
                        }
                    }
                }
            };
            let (bytes, mut outcome) = written;
            let flattened = mapping.result.is_err() || matches!(outcome.check, Check::Flattened(_));
            if flattened {
                output_links::retain(
                    &mut outcome.features,
                    &mapping.references.features,
                    document::FEATURE,
                );
            } else if let Ok(history) = &mapping.result {
                output_links::history(&mut outcome.features, history, 0);
            }
            (bytes, outcome)
        };
        drop(step);
        let mut bytes = bytes;
        if outcome.mode == Mode::Import {
            let (filled, opened) =
                self.check_import(model, &bytes, report, progress, final_evaluator.as_ref());
            if let Some(filled) = filled {
                bytes = filled;
            }
            self.compare_shape(model, opened.as_ref(), report);
        } else if outcome.check == Check::Verified {
            self.check_verified(model, &bytes, report, final_evaluator.as_ref());
        } else if matches!(outcome.check, Check::Unverified(_)) {
            missing::unchecked(model, report);
            if !matches!(self.verification, Verification::Off) {
                shape::skipped(model, report, "the history could not be verified");
            }
        }
        state_tolerances(report, &outcome);
        report.set_outcome(outcome);
        // Mesh bodies beside the solids go in after the solids are checked: SolidCraft's
        // replay of the history holds the solids alone.
        let meshes = mesh::bodies(model, self.resolved_version());
        let bytes = if meshes.is_empty() {
            bytes
        } else {
            mesh::add_to_container(&bytes, model, &meshes, self.should_stand_up(), report)?
        };
        let bytes = self.check_opening(bytes, report, final_evaluator.as_ref())?;
        if meshes.is_empty() {
            self.count_after_refusals(model, &bytes, report, final_evaluator.as_ref());
        }
        let bytes = self.with_thumbnail(bytes, report);
        Ok(bytes)
    }
}

impl Writer for SolidCraftWriter {
    fn companion_files(&self, encoded: &[u8]) -> Result<Vec<(String, Vec<u8>)>, Error> {
        linked::companions(encoded)
    }

    fn extension(&self) -> &'static str {
        self.resolved_version().extension()
    }

    fn accepts_extension(&self, extension: &str) -> bool {
        ["sc", "solidcraft", "solvecraft"]
            .iter()
            .any(|suffix| extension.eq_ignore_ascii_case(suffix))
    }

    fn check_again(
        &self,
        model: &Model,
        written: &[u8],
        report: &mut Report,
        progress: Option<&dutchman_core::Progress<'_>>,
    ) {
        let none = written_verification::LastOpening::default();
        self.for_one_design()
            .verify_written(model, written, &none, report, progress);
    }

    fn write(
        &self,
        model: &Model,
        out: &mut dyn std::io::Write,
        report: &mut Report,
    ) -> Result<(), Error> {
        self.write_with_progress(model, out, report, None)
    }

    fn write_with_progress(
        &self,
        model: &Model,
        out: &mut dyn std::io::Write,
        report: &mut Report,
        progress: Option<&dutchman_core::Progress<'_>>,
    ) -> Result<(), Error> {
        let checker = self.for_one_design();
        let mut builder = checker.clone();
        builder.construction = true;
        // Verification settings must not change candidate/proof work or archive bytes.
        // Keep the established construction work limits; finite timeouts belong
        // only to verify_written after the archive has been completed.
        builder.timeout = DEFAULT_TIMEOUT;
        builder.part_check_timeout = self.opening_timeout;
        builder.opening_timeout = None;
        builder.construction_failure = std::sync::Arc::new(OnceLock::new());
        builder.detected_version = OnceLock::new();
        builder.memory_skip = std::sync::Arc::new(OnceLock::new());
        builder.last_opening = written_verification::LastOpening::default();
        let built = verify::construction(|| builder.write_design(model, report, progress));
        // A completed fallback archive is still useful even if a construction
        // proof was unavailable. Fail only when no archive could be built.
        let bytes = match built {
            Ok(bytes) => bytes,
            Err(error) => {
                return Err(builder
                    .construction_failure
                    .get()
                    .map_or(error, |why| Error::Encode(why.clone())))
            }
        };
        if let Some(why) = builder
            .construction_failure
            .get()
            .filter(|why| evaluator::out_of_time(why))
        {
            report.push_coded_at(
                Stage::SolidCraft,
                Severity::Info,
                "verification",
                evaluator::OUT_OF_TIME,
                format!(
                    "{why}; the steps after that were not checked, so some may be kept as \
                     finished shapes"
                ),
            );
        }
        if !self.construction {
            checker.verify_written(model, &bytes, &builder.last_opening, report, progress);
            if let Some(note) = large_design(bytes.len()) {
                report.push_coded(Severity::Degraded, "design file", LARGE_DESIGN, note);
            }
        }
        out.write_all(&bytes)
            .map_err(|err| Error::Encode(format!("cannot write the design: {err}")))
    }
}

/// The code of the note that SolidCraft opens the design only with a higher limit.
const LARGE_DESIGN: &str = "solidcraft/large-design";

/// The largest design file SolidCraft opens without a change to its settings.
const OPENS: usize = 256 << 20;

/// What to say about a design file of `bytes` when SolidCraft does not open it as it is set up at
/// first.
fn large_design(bytes: usize) -> Option<String> {
    (bytes > OPENS).then(|| {
        format!(
            "the design file is {} MB, and SolidCraft opens files of up to {} MB unless you raise \
             the limit: in Preferences > General > Largest file to open, or start SolidCraft with \
             --max-file-size (for example --max-file-size {}GB)",
            bytes.div_ceil(1 << 20),
            OPENS >> 20,
            bytes.div_ceil(1 << 30).saturating_add(1)
        )
    })
}

#[cfg(test)]
mod large_design_tests {
    use super::{large_design, OPENS};

    #[test]
    fn a_design_that_solidcraft_refuses_at_first_says_what_to_do() {
        assert_eq!(large_design(0), None);
        assert_eq!(large_design(OPENS), None);
        let note = large_design(398_804_349).unwrap_or_default();
        assert!(note.starts_with("the design file is 381 MB, and"), "{note}");
        assert!(note.contains("up to 256 MB"), "{note}");
        assert!(note.ends_with("--max-file-size 2GB)"), "{note}");
    }
}

/// Records the tolerances of a history check that ran: the history verified, partly kept, or
/// rebuilt and found to differ. Nothing is recorded when no replay was compared.
pub(crate) fn state_tolerances(report: &mut Report, outcome: &Outcome) {
    let compared = match &outcome.check {
        Check::Verified | Check::Partial(_) => true,
        Check::Flattened(reason) => reason.starts_with("replay differs ("),
        _ => false,
    };
    if outcome.mode != Mode::Import && compared {
        report.set_verification_tolerances(verification_tolerances());
    }
}

/// Mapped feature data shared with other output adapters. This is an internal workspace
/// interface, not the SolidCraft document format or a stable public API.
#[derive(Clone, Debug)]
pub struct MappedHistory {
    /// Features in timeline order, or the first reason the history cannot be rebuilt.
    pub features: Result<Vec<Value>, String>,
    /// Resolved sketch rows, also when a later feature blocks the history.
    pub sketches: Vec<Value>,
    /// One mapping result per source feature.
    pub outcomes: Vec<FeatureOutcome>,
    /// The value of each parameter the features may name, as a quantity, by parameter name.
    pub parameter_values: std::collections::BTreeMap<String, String>,
}

/// Maps history without writing a container or running SolidCraft. A history that stops early
/// is an error, so no caller can write its first steps as the whole design.
pub fn mapped_history(model: &Model, report: &mut Report) -> MappedHistory {
    let mapping = map_unreplayed(model, report);
    MappedHistory {
        features: mapping.result.and_then(|history| match history.stop {
            Some(why) => Err(why),
            None => Ok(history.features),
        }),
        sketches: mapping.references.features,
        outcomes: mapping.features,
        parameter_values: parameter_values(model, &mapping.references.params),
    }
}

/// The mapped rows of a history, told apart by whether they are all of it.
#[derive(Debug)]
pub enum HistoryPrefix {
    /// Every step is in the rows.
    Whole(Vec<Value>),
    /// The history stops early, so the rows leave out later steps and any bodies they build.
    Stopped {
        /// The features before the stop, in timeline order.
        rows: Vec<Value>,
        /// Why it stops there.
        stop: String,
    },
}

/// [`mapped_history`] for a caller that keeps the rows before a stop and says where it is.
pub struct MappedPrefix {
    /// The rows, or why there are none.
    pub history: Result<HistoryPrefix, String>,
    /// One mapping result per source feature.
    pub outcomes: Vec<FeatureOutcome>,
}

/// Maps history as [`mapped_history`] does, keeping the features before a stop. A design with
/// several modeling timelines stops where the first one's features end.
pub fn mapped_history_prefix(model: &Model, report: &mut Report) -> MappedPrefix {
    let mapping = map_unreplayed(model, report);
    MappedPrefix {
        history: mapping.result.map(|history| match history.stop {
            Some(stop) => HistoryPrefix::Stopped {
                rows: history.features,
                stop,
            },
            None => HistoryPrefix::Whole(history.features),
        }),
        outcomes: mapping.features,
    }
}

fn map_unreplayed(model: &Model, report: &mut Report) -> history::Mapping {
    let mut mapping = history::map(model, report, SolidCraftVersion::default());
    // Blends are proven only on SolidCraft's replay of the history before them.
    history::prove_blends(
        &mut mapping,
        |_, _, _| Err("only a SolidCraft design is replayed to find them".to_owned()),
        |_, _| history::infer::Fit::Unknown,
        |_, _, _, _| Ok(history::infer::Fit::Unknown),
        |_, _, _| Ok(history::infer::Fit::Unknown),
        |_, _| Err("only a SolidCraft design is replayed to name it".to_owned()),
        |_| None,
    );
    mapping.withdraw_notes(report);
    for feature in &mut mapping.features {
        feature.output = Default::default();
    }
    if let Ok(history) = &mut mapping.result {
        history::drop_names(&mut history.features);
    }
    mapping
}

/// The value of each parameter in `params` (the rows the mapped history names), as a quantity:
/// a source parameter's solved value, a literal expression as written, and a negated parameter
/// as the negation of its value.
fn parameter_values(
    model: &Model,
    params: &[serde_json::Value],
) -> std::collections::BTreeMap<String, String> {
    let mut values = history::params::values(model);
    for row in params {
        let (Some(name), Some(expr)) = (
            row.get("name").and_then(serde_json::Value::as_str),
            row.get("expr").and_then(serde_json::Value::as_str),
        ) else {
            continue;
        };
        if values.contains_key(name) {
            continue;
        }
        let expr = expr.trim();
        let value = match expr.strip_prefix('-').map(str::trim) {
            Some(negated) => {
                values
                    .get(negated)
                    .map(|value| match value.trim().strip_prefix('-') {
                        Some(positive) => positive.trim().to_owned(),
                        None => format!("-{}", value.trim()),
                    })
            }
            None if expr.starts_with(|c: char| c.is_ascii_digit() || c == '.') => {
                Some(expr.to_owned())
            }
            None => None,
        };
        if let Some(value) = value {
            values.insert(name.to_owned(), value);
        }
    }
    values
}

/// Restates geometry with the existing guarded STEP encoder, for output adapters that
/// preserve the original beside rebuilt features.
pub fn restate_step(model: &Model, report: &mut Report) -> Result<String, Error> {
    let text = step::restate(model, report)?;
    step::check_stored_solids(model, true, report);
    Ok(text)
}

/// Below 0.69 a loft to a circle whose volume differs is not retried with a spline section, so its
/// reason says which release does that.
fn spline_release(target: SolidCraftVersion, circle_lofts: bool, why: String) -> String {
    if circle_lofts && target < SolidCraftVersion::V0_69_0 && volume_differs(&why) {
        return format!(
            "{why}; on SolidCraft 0.69 or newer Dutchman also tries its circle section as a spline"
        );
    }
    why
}

/// Below 0.69 a Solid Edge blend that SolidCraft refused for its tangent chains is not retried
/// with its listed edges, so the reason it is left with says which release does that.
fn listed_only_release(
    solid_edge: bool,
    target: SolidCraftVersion,
    features: &[serde_json::Value],
    why: &str,
) -> String {
    if solid_edge
        && target < SolidCraftVersion::V0_69_0
        && !history::blend_listed_edges(&mut features.to_vec(), &Default::default(), why).is_empty()
    {
        return format!("{why}; blending only its listed edges needs SolidCraft 0.69 or newer");
    }
    why.to_owned()
}

#[cfg(test)]
mod judged_pattern_tests {
    use super::{history::infer::Copies, JudgedPatterns, MAX_PATTERN_ROUNDS};

    #[test]
    fn past_the_limit_of_rounds_no_other_pattern_is_written() {
        let mut judged = JudgedPatterns::default();
        for round in 0..MAX_PATTERN_ROUNDS {
            assert_eq!(judged.copies("later"), Copies::Compared, "{round}");
            assert!(judged.refute(vec![(round, format!("pattern {round}"), round == 0)]));
        }
        assert_eq!(judged.copies("later"), Copies::Limit);
        // What was decided stays.
        assert_eq!(judged.copies("pattern 0"), Copies::Refuted);
        assert_eq!(judged.copies("pattern 1"), Copies::Unconfirmed);
        // Nothing new asks for no other round.
        assert!(!judged.refute(vec![(0, "pattern 0".to_owned(), true)]));
        assert!(!judged.refute(Vec::new()));
    }
}

#[cfg(test)]
mod spline_release_tests {
    use super::*;

    #[test]
    fn a_loft_that_is_not_retried_names_the_release_below_0_69() {
        let older: SolidCraftVersion = "0.68.0".parse().unwrap();
        let why = "body \"A\" volume differs: 1 mm3 and 2 mm3".to_owned();
        assert!(spline_release(older, true, why.clone()).contains("0.69 or newer"));
        assert_eq!(spline_release(older, false, why.clone()), why);
        assert_eq!(
            spline_release(SolidCraftVersion::V0_69_0, true, why.clone()),
            why
        );
    }
}

#[cfg(test)]
mod listed_only_tests {
    use super::*;

    #[test]
    fn a_refused_solid_edge_blend_names_the_release_below_0_69() {
        let features = [serde_json::json!({"name": "Fillet1", "type": "fillet",
            "edges": [{}, {}]})];
        let why = "feature \"Fillet1\" failed: with it off, tangent_chain: false, only the picked \
                   edges are blended";
        let older: SolidCraftVersion = "0.68.0".parse().unwrap();
        assert!(listed_only_release(true, older, &features, why)
            .ends_with("needs SolidCraft 0.69 or newer"));
        assert_eq!(listed_only_release(false, older, &features, why), why);
        assert_eq!(
            listed_only_release(true, SolidCraftVersion::V0_69_0, &features, why),
            why
        );
    }
}

#[cfg(test)]
mod extension_tests {
    use super::*;

    #[test]
    fn target_release_selects_the_default_but_accepts_all_design_suffixes() {
        for (target, extension) in [
            ("0.18.2", "solidcraft"),
            ("0.25.0", "solidcraft"),
            ("0.25.1", "sc"),
        ] {
            let writer = SolidCraftWriter::new().target_version(Some(target.parse().unwrap()));
            assert_eq!(writer.extension(), extension);
            for suffix in ["sc", "SC", "solidcraft", "SOLVECRAFT"] {
                assert!(writer.accepts_extension(suffix));
            }
            assert!(!writer.accepts_extension("step"));
        }
        let newest = SolidCraftWriter::new().target_version(Some(SolidCraftVersion::default()));
        assert_eq!(newest.extension(), "sc");
    }
}

#[cfg(test)]
mod memory_tests {
    use super::*;

    #[test]
    fn a_post_read_skip_is_sticky_and_keeps_unverified_history_hidden() {
        let writer =
            SolidCraftWriter::new().history_check_memory(9_000_000_000, Some(2_000_000_000));
        assert_eq!(
            writer.history_check_skipped(),
            Some((9_000_000_000, 2_000_000_000))
        );
        assert_eq!(
            writer.memory_refusal().as_deref(),
            Some("History check skipped: needs about 9.0 GB, 2.0 GB free")
        );
        assert!(writer.keep_unverified_hidden());
        // Current host headroom cannot undo the decision made for this design.
        assert!(writer.memory_refusal().is_some());
    }

    #[test]
    fn a_check_rechecks_free_memory_before_replay() {
        assert!(SolidCraftWriter::new().memory_refusal().is_none());
        let writer = SolidCraftWriter::new().history_check_memory(u64::MAX, None);
        if dutchman_core::available_memory().is_some() {
            assert!(writer.memory_refusal().is_some());
            assert!(writer.history_check_skipped().is_some());
        }
        let fits = SolidCraftWriter::new().history_check_memory(0, Some(0));
        assert!(fits.memory_refusal().is_none());
        assert!(!fits.keep_unverified_hidden());
    }
}

#[cfg(test)]
mod proof_prefix_tests {
    use super::*;

    #[test]
    fn a_blend_proof_replays_only_through_its_last_step() {
        let history = history::History {
            features: (1..=4)
                .map(|id| serde_json::json!({"id": id, "type": "extrude"}))
                .collect(),
            ..history::History::default()
        };
        let ids = |history: &history::History| -> Vec<u64> {
            history
                .features
                .iter()
                .filter_map(|feature| feature.get("id").and_then(Value::as_u64))
                .collect()
        };
        assert_eq!(ids(&through_last(&history, &[1, 2]).unwrap()), [1, 2]);
        assert_eq!(ids(&through_last(&history, &[3]).unwrap()), [1, 2, 3]);
        // Already the whole history, or no step in it: nothing to trim.
        assert!(through_last(&history, &[4, 1]).is_none());
        assert!(through_last(&history, &[9]).is_none());

        // What follows the asked steps doesn't show in the question.
        let mut longer = history.clone();
        longer.next_id = 30;
        let asked = asked_history(&history, &[1, 2]);
        assert_eq!((ids(&asked), asked.next_id), (vec![1, 2], 3));
        assert_eq!(asked_history(&longer, &[1, 2]).next_id, 3);
        assert_eq!(ids(&asked_history(&longer, &[4])), ids(&history));
    }
}

#[cfg(test)]
mod mesh_only_tests {
    use super::*;

    /// A model whose only geometry is a mesh is written as a design of one mesh body.
    #[test]
    fn a_mesh_only_model_writes_its_mesh_body() {
        use cadmpeg_ir::math::Point3;
        use cadmpeg_ir::tessellation::{Tessellation, TessellationId, TessellationMesh};
        let point = |x: f64, y: f64, z: f64| Point3 { x, y, z };
        let mesh = TessellationMesh::List {
            vertices: vec![
                point(0.0, 0.0, 0.0),
                point(10.0, 0.0, 0.0),
                point(0.0, 10.0, 0.0),
                point(0.0, 0.0, 10.0),
            ],
            triangles: vec![[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]],
        };
        let mut ir = cadmpeg_ir::CadIr::empty();
        ir.model.tessellations.push(
            Tessellation::new(
                TessellationId::mint("f3d:model:tessellation#1").unwrap(),
                mesh,
                Vec::new(),
            )
            .unwrap(),
        );
        let mut model = Model {
            ir: ir.into(),
            fidelity: None,
            name: "mesh".to_owned(),
            source_file: Some("mesh.f3d".to_owned()),
            assembly: None,
            source_step: None,
            configuration_geometry: Default::default(),
            preview: None,
            linked_copies: Default::default(),
            merge_bodies: false,
            openscad: None,
        };
        let mut out = Vec::new();
        let mut report = Report::default();
        let result = SolidCraftWriter::default().write(&model, &mut out, &mut report);
        result.unwrap();
        assert!(!out.is_empty());
        assert!(report.losses().iter().any(|row| row
            .to_string()
            .contains("mesh kept as a mesh body (4 triangles)")));
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(out)).unwrap();
        let document: serde_json::Value =
            serde_json::from_reader(archive.by_name("document.json").unwrap()).unwrap();
        assert_eq!(document["features"][0]["type"], "mesh_import");
        let part = document["features"][0]["meshes"][0]["mesh_blob"]
            .as_str()
            .unwrap();
        assert!(part.starts_with("blobs/") && part.ends_with(".mesh"));
        assert!(archive.by_name(part).is_ok());
        assert_eq!(report.missing_geometry_message(), None);

        // The reader left out faces: the mesh is not the whole part.
        model.ir.set_unstated_faces(335);
        let mut report = Report::default();
        SolidCraftWriter::default()
            .write(&model, &mut Vec::new(), &mut report)
            .unwrap();
        assert_eq!(
            report.missing_geometry_message().as_deref(),
            Some("335 of 335 faces are missing from \"mesh\".")
        );
    }
}

#[cfg(test)]
mod reuse_tests;

#[cfg(test)]
mod checkpoint_tests;

#[cfg(test)]
mod partial_calls_tests;

#[cfg(test)]
mod determinism_tests;
