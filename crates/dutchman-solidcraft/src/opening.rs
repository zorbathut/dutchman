//! Refuse to publish a design with a known failed timeline feature.
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{Cursor, Read, Write};

use dutchman_core::{Check, Error, FeatureStatus, Mode, Report, Severity, Stage};
use serde_json::Value;

use crate::{document, SolidCraftWriter};

impl SolidCraftWriter {
    pub(crate) fn check_opening(
        &self,
        bytes: Vec<u8>,
        report: &mut Report,
        evaluator: Option<&std::sync::Arc<dyn crate::SolidCraftEvaluator>>,
    ) -> Result<Vec<u8>, Error> {
        self.check_opening_recording(bytes, report, evaluator, true)
    }

    /// [`Self::check_opening`]; `record` is off when the caller measures each part against its
    /// source afterwards. No body without a face is written, and a design left without
    /// features by that is refused.
    pub(crate) fn check_opening_recording(
        &self,
        mut bytes: Vec<u8>,
        report: &mut Report,
        evaluator: Option<&std::sync::Arc<dyn crate::SolidCraftEvaluator>>,
        record: bool,
    ) -> Result<Vec<u8>, Error> {
        if self.memory_refusal().is_none() {
            if let Some(bare) = crate::empty_bodies::drop_bare(&bytes) {
                bare.report(report);
                bare.record_missing(report);
                bytes = bare.bytes.unwrap_or(bytes);
            }
        }
        let bytes = self.repair_opening(bytes, report, evaluator, record)?;
        crate::empty_bodies::nothing_left(&bytes, report)?;
        Ok(bytes)
    }

    fn repair_opening(
        &self,
        mut bytes: Vec<u8>,
        report: &mut Report,
        evaluator: Option<&std::sync::Arc<dyn crate::SolidCraftEvaluator>>,
        record: bool,
    ) -> Result<Vec<u8>, Error> {
        if self.memory_refusal().is_some() {
            return Ok(bytes);
        }
        let Ok(cli) = evaluator
            .cloned()
            .map(Ok)
            .unwrap_or_else(|| self.selected_evaluator(&self.verification))
        else {
            return Ok(bytes);
        };
        let budget = self.opening_budget();
        let work = crate::work::Budget::new(64, "final opening verification");
        let mut reported_warnings = BTreeSet::new();
        let mut filled_empty = false;
        for _ in 0..64 {
            work.charge().map_err(failure)?;
            let remaining = budget;
            if self.memory_refusal().is_some() {
                unavailable(report, "the final opening check stopped for memory");
                return Ok(bytes);
            }
            let started = dutchman_core::time::Instant::now();
            let result = match cli.measure(&bytes, remaining, "opening") {
                Ok(result) => result,
                Err(why) => {
                    let why = crate::evaluator::in_own_words(why, started.elapsed());
                    unavailable(report, &why);
                    return Ok(bytes);
                }
            };
            if let Some(why) = result.get("evaluation_failed").and_then(Value::as_str) {
                let why = crate::evaluator::in_own_words(why.to_owned(), started.elapsed());
                unavailable(report, &why);
                return Ok(bytes);
            }
            let mut unnamed = None;
            let failures: Vec<_> = result
                .get("timeline")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|row| {
                    let why = row.get("error")?.as_str().filter(|why| !why.is_empty())?;
                    if row
                        .get("name")
                        .and_then(Value::as_str)
                        .is_none_or(|name| name.trim().is_empty())
                    {
                        unnamed = Some(why.to_owned());
                        return None;
                    }
                    Some((row.clone(), why.to_owned()))
                })
                .collect();
            if failures.is_empty() {
                if !filled_empty && crate::empty_bodies::any_suspect(&result) {
                    filled_empty = true;
                    if let Some(filled) = crate::empty_bodies::fill(cli.as_ref(), budget, &bytes) {
                        filled.report(report);
                        if record {
                            filled.record_missing(report);
                        }
                        if let Some(rewritten) = filled.bytes {
                            bytes = rewritten;
                            continue;
                        }
                    }
                }
                for row in result
                    .get("timeline")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                {
                    let Some(warning) = row.get("warning").and_then(Value::as_str) else {
                        continue;
                    };
                    // A successful timeline can still have lost imported geometry. Ordinary
                    // tolerance and healing notices, and intentionally open sheets, do not
                    // establish such a loss.
                    let omitted =
                        warning.contains("not imported:") || warning.contains("left out:");
                    if !omitted && !warning.contains("imported as surfaces:") {
                        continue;
                    }
                    let name = row.get("name").and_then(Value::as_str).unwrap_or("Import");
                    if reported_warnings.insert((name.to_owned(), warning.to_owned())) {
                        report.push_at(
                            Stage::SolidCraft,
                            if omitted { Severity::Dropped } else { Severity::Degraded },
                            "geometry",
                            format!("SolidCraft reported geometry loss while opening feature \"{name}\": {warning}. Check the imported geometry against a matching STEP export before using it"),
                        );
                    }
                }
                if let Some(why) = unnamed {
                    unavailable(
                        report,
                        &format!("SolidCraft did not name a failed feature: {why}"),
                    );
                }
                crate::edge_gaps::record(&result, &bytes, cli.as_ref(), budget, report);
                return Ok(bytes);
            }
            let mut archive =
                zip::ZipArchive::new(Cursor::new(bytes.as_slice())).map_err(failure)?;
            let mut doc: Value =
                serde_json::from_reader(archive.by_name("document.json").map_err(failure)?)
                    .map_err(failure)?;
            let design_name = doc
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("Design")
                .to_owned();
            let component_names: BTreeMap<_, _> = doc
                .get("components")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|component| {
                    Some((
                        component.get("id")?.as_u64()?,
                        component.get("name")?.as_str()?.to_owned(),
                    ))
                })
                .collect();
            let component_parents: BTreeMap<_, _> = doc
                .get("components")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|component| {
                    let hidden =
                        component.get("history_hidden").and_then(Value::as_bool) == Some(true);
                    if !hidden {
                        return None;
                    }
                    Some((
                        component.get("id")?.as_u64()?,
                        component.get("parent").and_then(Value::as_u64).unwrap_or(0),
                    ))
                })
                .collect();
            let features = doc
                .get_mut("features")
                .and_then(Value::as_array_mut)
                .ok_or_else(|| failure("the design has no feature list"))?;
            let blobs = repair_imports(&mut archive, features, &failures, report)?;
            if !blobs.is_empty() {
                // Later feature errors can be consequences of the failed import. Rebuild
                // the repaired source before acting on that stale list of errors.
                bytes = replace_document(archive, &doc, &blobs)?;
                continue;
            }
            let mut removed = BTreeSet::new();
            let mut unlocated = Vec::new();
            for (row, why) in failures {
                let name = row.get("name").and_then(Value::as_str).unwrap_or("?");
                let matches = |feature: &Value| {
                    if let Some(id) = row.get("id").and_then(Value::as_u64) {
                        feature.get("id").and_then(Value::as_u64) == Some(id)
                    } else {
                        feature.get("name").and_then(Value::as_str) == Some(name)
                    }
                };
                // A failure that names no feature in the written design can't be repaired
                // here; it is reported, and the design keeps its existing check result.
                let Some(at) = features.iter().position(matches) else {
                    unlocated.push(format!("\"{name}\": {why}"));
                    continue;
                };
                let failed = features.get(at).ok_or_else(|| failure("missing feature"))?;
                let component = failed.get("component").cloned();
                let part_name = component
                    .as_ref()
                    .and_then(Value::as_u64)
                    .and_then(|id| component_names.get(&id))
                    .unwrap_or(&design_name);
                let parent = component
                    .as_ref()
                    .and_then(Value::as_u64)
                    .and_then(|id| component_parents.get(&id))
                    .copied();
                let is_import = failed.get("type").and_then(Value::as_str) == Some("import");
                // The normal replay repair already keeps a source prefix. This last check
                // also covers hidden prefixes, geometry-only designs and assembly imports.
                let original = features
                    .iter()
                    .skip(at + 1)
                    .find(|feature| {
                        let same_component = feature.get("component") == component.as_ref();
                        let visible_parent = parent.is_some_and(|parent| {
                            let in_parent = feature
                                .get("component")
                                .and_then(Value::as_u64)
                                .unwrap_or(0)
                                == parent;
                            let standalone_original = parent == 0
                                && feature
                                    .get("name")
                                    .and_then(Value::as_str)
                                    .is_some_and(document::is_original_name);
                            (in_parent || standalone_original)
                                && feature.get("suppressed").and_then(Value::as_bool) != Some(true)
                        });
                        feature.get("type").and_then(Value::as_str) == Some("import")
                            && ((same_component
                                && feature
                                    .get("name")
                                    .and_then(Value::as_str)
                                    .is_some_and(document::is_original_name))
                                || (!same_component && visible_parent))
                    })
                    .and_then(|feature| feature.get("id"))
                    .and_then(Value::as_u64);
                if original.is_some() {
                    // Retain the prefix for editing without displaying its unfinished
                    // bodies on top of the final source shape in this component.
                    for feature in features.iter_mut().take(at) {
                        if feature.get("component") == component.as_ref() {
                            feature
                                .as_object_mut()
                                .ok_or_else(|| failure("a feature is not an object"))?
                                .insert("suppressed".to_owned(), Value::Bool(true));
                        }
                    }
                }
                for feature in features.iter_mut().skip(at) {
                    if feature.get("component") != component.as_ref() {
                        continue;
                    }
                    let id = feature
                        .get("id")
                        .and_then(Value::as_u64)
                        .ok_or_else(|| failure("a failed feature has no id"))?;
                    if Some(id) == original {
                        feature
                            .as_object_mut()
                            .ok_or_else(|| failure("a feature is not an object"))?
                            .insert("suppressed".to_owned(), Value::Bool(false));
                    } else {
                        removed.insert(id);
                    }
                }
                if let Some(original) = original {
                    if let Some(source) = features
                        .iter_mut()
                        .find(|feature| feature.get("id").and_then(Value::as_u64) == Some(original))
                    {
                        source
                            .as_object_mut()
                            .ok_or_else(|| failure("a feature is not an object"))?
                            .insert("suppressed".to_owned(), Value::Bool(false));
                    }
                }
                let omitted = features
                    .iter()
                    .filter(|feature| {
                        feature
                            .get("id")
                            .and_then(Value::as_u64)
                            .is_some_and(|id| removed.contains(&id))
                    })
                    .filter_map(|feature| feature.get("name").and_then(Value::as_str))
                    .map(|name| format!("\"{name}\""))
                    .collect::<Vec<_>>()
                    .join(", ");
                if !is_import
                    && original.is_none()
                    && features.iter().all(|feature| {
                        feature
                            .get("id")
                            .and_then(Value::as_u64)
                            .is_none_or(|id| removed.contains(&id))
                    })
                {
                    return Err(failure(format!("feature \"{name}\" failed: {why}; no editable history remains that can open")));
                }
                let reason = if original.is_some() {
                    format!("Feature \"{name}\" in \"{part_name}\" failed to rebuild: {why}; the final source shape is retained")
                } else if !is_import {
                    format!("Feature \"{name}\" in \"{part_name}\" failed to rebuild: {why}; left out {omitted} and retained the earlier editable history")
                } else {
                    format!("Body geometry is MISSING from \"{part_name}\": SolidCraft could not rebuild feature \"{name}\": {why}; the refused source shape was left out as a last resort")
                };
                report.push_coded(
                    if original.is_some() || !is_import {
                        Severity::Degraded
                    } else {
                        Severity::Dropped
                    },
                    name,
                    if original.is_some() || !is_import {
                        "history/rebuild-failed"
                    } else {
                        "geometry/import-failed"
                    },
                    &reason,
                );
                if let Some(outcome) = report.outcome_mut() {
                    for feature in &mut outcome.features {
                        if feature.output.ids.iter().any(|id| removed.contains(id)) {
                            feature.status = FeatureStatus::Blocked;
                            feature.reason = Some(reason.clone());
                            feature.output.ids.clear();
                            feature.output.method = dutchman_core::OutputMatch::NoOutput;
                        }
                    }
                    if outcome.mode == Mode::Import && original.is_none() {
                        outcome.check = Check::Flattened(reason);
                    } else {
                        outcome.mode = Mode::PartialHistory;
                        outcome.check = Check::Partial(reason);
                    }
                }
            }
            if removed.is_empty() {
                not_located(report, &unlocated);
                crate::edge_gaps::record(&result, &bytes, cli.as_ref(), budget, report);
                return Ok(bytes);
            }
            features.retain(|feature| {
                !feature
                    .get("id")
                    .and_then(Value::as_u64)
                    .is_some_and(|id| removed.contains(&id))
            });
            bytes = replace_document(archive, &doc, &BTreeMap::new())?;
        }
        Err(failure(work.reason()))
    }
}

/// Try the lossless topology repair before dropping any named failed import.
fn repair_imports(
    archive: &mut zip::ZipArchive<Cursor<&[u8]>>,
    features: &mut [Value],
    failures: &[(Value, String)],
    report: &mut Report,
) -> Result<BTreeMap<String, Vec<u8>>, Error> {
    let mut blobs = BTreeMap::new();
    for (row, _) in failures {
        let feature = features.iter_mut().find(|feature| {
            if let Some(id) = row.get("id").and_then(Value::as_u64) {
                feature.get("id").and_then(Value::as_u64) == Some(id)
            } else {
                feature.get("name") == row.get("name")
            }
        });
        let Some(feature) =
            feature.filter(|feature| feature.get("type").and_then(Value::as_str) == Some("import"))
        else {
            continue;
        };
        let Some(path) = feature.get("step_blob").and_then(Value::as_str) else {
            continue;
        };
        let mut step = String::new();
        let mut entry = archive.by_name(path).map_err(failure)?;
        if entry.size() > crate::step::MAX_STEP_BYTES as u64 {
            continue;
        }
        entry
            .by_ref()
            .take(crate::step::MAX_STEP_BYTES as u64 + 1)
            .read_to_string(&mut step)
            .map_err(failure)?;
        let Some((repaired, count)) = crate::step::split_sheet_edges(&step) else {
            continue;
        };
        let digest: String = Sha256::digest(repaired.as_bytes())
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        let path = format!("blobs/{digest}.step");
        let name = feature
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("Import")
            .to_owned();
        feature
            .as_object_mut()
            .ok_or_else(|| failure("an import is not an object"))?
            .insert("step_blob".to_owned(), Value::String(path.clone()));
        blobs.insert(path, repaired.into_bytes());
        report.push_coded(Severity::Info, &name, "geometry/sheet-edges-split",
            format!("Feature \"{name}\": split {count} excess shared edge uses without changing the source faces, curves, or vertices; checking the repaired source shape"));
    }
    Ok(blobs)
}

/// Copy our own generated payloads byte for byte, replacing the document and repaired blobs.
pub(crate) fn replace_document(
    mut archive: zip::ZipArchive<Cursor<&[u8]>>,
    doc: &Value,
    blobs: &BTreeMap<String, Vec<u8>>,
) -> Result<Vec<u8>, Error> {
    let mut output = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for index in 0..archive.len() {
        let entry = archive.by_index(index).map_err(failure)?;
        let name = entry.name().map_err(failure)?;
        if name == "document.json"
            || blobs.contains_key(name.as_ref())
            || (!blobs.is_empty() && name.starts_with("cache/"))
        {
            continue;
        }
        output.raw_copy_file(entry).map_err(failure)?;
    }
    for (name, data) in blobs {
        output
            .start_file(
                name,
                zip::write::SimpleFileOptions::default()
                    .compression_method(zip::CompressionMethod::Deflated),
            )
            .map_err(failure)?;
        output.write_all(data).map_err(failure)?;
    }
    output
        .start_file(
            "document.json",
            zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated),
        )
        .map_err(failure)?;
    output
        .write_all(&serde_json::to_vec(doc).map_err(failure)?)
        .map_err(failure)?;
    Ok(output.finish().map_err(failure)?.into_inner())
}

/// SolidCraft named failed features that the written design doesn't contain under that name.
fn not_located(report: &mut Report, failures: &[String]) {
    let why = format!(
        "SolidCraft reported failed features that could not be matched to the written design: {}",
        failures.join("; ")
    );
    report.push_at(Stage::SolidCraft, Severity::Degraded, crate::HISTORY, &why);
    if let Some(outcome) = report.outcome_mut() {
        if matches!(outcome.check, Check::Verified) {
            outcome.check = Check::Differs(why);
        }
    }
}

fn unavailable(report: &mut Report, why: &str) {
    let why = format!("Not verified: {why}");
    report.push_at(Stage::SolidCraft, Severity::Info, crate::HISTORY, &why);
    if let Some(outcome) = report.outcome_mut() {
        outcome.check = match &outcome.check {
            // Nothing of the history was written, or there was none: the final check not
            // running changes neither, so the stop or its absence stays what it was.
            Check::Flattened(previous) => Check::Flattened(format!("{previous}; {why}")),
            Check::NotApplicable(previous) if !previous.is_empty() => {
                Check::NotApplicable(format!("{previous}; {why}"))
            }
            Check::NotApplicable(_) => Check::NotApplicable(why),
            Check::Partial(previous) => Check::Unverified(format!("{previous}; {why}")),
            _ => Check::Unverified(why),
        };
    }
}

fn failure(why: impl std::fmt::Display) -> Error {
    Error::Encode(format!(
        "cannot write a design that fails to open in SolidCraft: {why}"
    ))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use super::*;
    use crate::SolidCraftEvaluator;
    use serde_json::json;
    use std::time::Duration;

    #[derive(Debug)]
    struct ImportWarnings(Value);

    impl SolidCraftEvaluator for ImportWarnings {
        fn evaluate(&self, _: &[u8], _: Duration, _: &str) -> Result<Value, String> {
            Ok(self.0.clone())
        }

        fn run(&self, _: &[u8], _: &[Value], _: Duration, _: &str) -> Result<Vec<Value>, String> {
            Err("No commands expected".to_owned())
        }
    }

    #[derive(Debug)]
    struct SlowOpening(Duration);
    impl SolidCraftEvaluator for SlowOpening {
        fn evaluate(&self, _: &[u8], _: Duration, _: &str) -> Result<Value, String> {
            std::thread::sleep(self.0);
            Ok(json!({"bodies":[],"timeline":[]}))
        }
        fn run(&self, _: &[u8], _: &[Value], _: Duration, _: &str) -> Result<Vec<Value>, String> {
            Err("unexpected request to synthetic evaluator".to_owned())
        }
    }

    #[test]
    fn opening_work_exhaustion_and_success_do_not_depend_on_host_speed() {
        let bytes = crate::container::Container::empty()
            .finish(&json!({"features":[]}))
            .unwrap();
        for delay in [Duration::ZERO, Duration::from_millis(2)] {
            let writer = SolidCraftWriter::new().evaluator(std::sync::Arc::new(SlowOpening(delay)));
            for _ in 0..4 {
                assert_eq!(
                    writer
                        .check_opening(bytes.clone(), &mut Report::default(), None)
                        .unwrap(),
                    bytes
                );
                let error = crate::work::with_limit("final opening verification", 0, || {
                    writer.check_opening(bytes.clone(), &mut Report::default(), None)
                })
                .unwrap_err();
                assert!(error.to_string().contains(
                    "final opening verification exhausted its work budget of 0 proof steps"
                ));
            }
        }
    }

    #[test]
    fn successful_opening_reports_imported_geometry_losses_without_rewriting_the_design() {
        for (warning, severity) in [
            (
                "solid #12: not imported: synthetic portable B-rep failure",
                Severity::Dropped,
            ),
            (
                "solid #12: left out: face #9: synthetic edge failure",
                Severity::Dropped,
            ),
            (
                "solid #12: imported as surfaces: synthetic closed-face failure",
                Severity::Degraded,
            ),
        ] {
            let row = json!({"name": "Stored shape", "error": null, "warning": warning});
            let writer = SolidCraftWriter::new().evaluator(std::sync::Arc::new(ImportWarnings(
                json!({"bodies": [], "timeline": [row.clone(), row]}),
            )));
            let bytes = crate::container::Container::empty()
                .finish(&json!({"features": [{"id": 1, "type": "import", "name": "Stored shape"}]}))
                .unwrap();
            let mut report = Report::default();
            assert_eq!(
                writer
                    .check_opening(bytes.clone(), &mut report, None)
                    .unwrap(),
                bytes
            );
            assert_eq!(report.losses().len(), 1);
            let loss = &report.losses()[0];
            assert_eq!(loss.stage, Stage::SolidCraft);
            assert_eq!(loss.upstream(), Some("solidcraft"));
            assert_eq!(loss.severity, severity);
            assert!(loss.detail.contains("Stored shape"));
            assert!(loss.detail.contains(warning));
        }
    }

    #[test]
    fn successful_opening_does_not_treat_healing_or_open_sheets_as_geometry_loss() {
        let writer = SolidCraftWriter::new().evaluator(std::sync::Arc::new(ImportWarnings(
            json!({"bodies": [], "timeline": [
                {"name": "Sheet", "error": null, "warning": "solid #12: imported as an open body (the shell is not closed)"},
                {"name": "Healed", "error": null, "warning": "solid #13: 1 faces turned over: their loops disagree with their same_sense"}
            ]}),
        )));
        let bytes = crate::container::Container::empty()
            .finish(&json!({"features": []}))
            .unwrap();
        let mut report = Report::default();
        assert_eq!(
            writer
                .check_opening(bytes.clone(), &mut report, None)
                .unwrap(),
            bytes
        );
        assert!(report.losses().is_empty());
    }

    #[test]
    fn an_opening_check_out_of_time_does_not_repeat_the_host_s_words() {
        let said = "cannot read /made-up/folder/a.sc: timed out";
        for answer in [Err(said.to_owned()), Ok(json!({"evaluation_failed": said}))] {
            let writer = SolidCraftWriter::new().evaluator(std::sync::Arc::new(Said(answer)));
            let bytes = crate::container::Container::empty()
                .finish(&json!({"features": []}))
                .unwrap();
            let mut report = Report::default();
            writer.check_opening(bytes, &mut report, None).unwrap();
            let details: Vec<_> = report.losses().iter().map(|loss| &loss.detail).collect();
            assert!(
                details
                    .iter()
                    .any(|detail| detail.contains("ran out of time"))
                    && !details.iter().any(|detail| detail.contains("made-up")),
                "{details:?}"
            );
        }
    }

    /// Gives every design the same answer.
    #[derive(Debug)]
    struct Said(Result<Value, String>);

    impl crate::SolidCraftEvaluator for Said {
        fn evaluate(&self, _: &[u8], _: Duration, _: &str) -> Result<Value, String> {
            self.0.clone()
        }
        fn run(&self, _: &[u8], _: &[Value], _: Duration, _: &str) -> Result<Vec<Value>, String> {
            Err("not used".to_owned())
        }
    }

    #[derive(Debug)]
    struct RefusedImport;

    impl crate::SolidCraftEvaluator for RefusedImport {
        fn evaluate(&self, design: &[u8], _: Duration, _: &str) -> Result<Value, String> {
            let mut archive = zip::ZipArchive::new(Cursor::new(design)).unwrap();
            let doc: Value =
                serde_json::from_reader(archive.by_name("document.json").unwrap()).unwrap();
            let errors: Vec<_> = doc["features"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|feature| feature["id"] == 1)
                .map(|feature| {
                    json!({"id": feature["id"], "name": feature["name"],
                    "error": "Synthetic STEP refusal"})
                })
                .collect();
            Ok(json!({"bodies": [], "timeline": errors}))
        }

        fn run(&self, _: &[u8], _: &[Value], _: Duration, _: &str) -> Result<Vec<Value>, String> {
            Err("No commands expected".to_owned())
        }
    }

    #[derive(Debug)]
    struct RepairableSheet;
    impl crate::SolidCraftEvaluator for RepairableSheet {
        fn evaluate(&self, design: &[u8], _: Duration, _: &str) -> Result<Value, String> {
            let mut archive = zip::ZipArchive::new(Cursor::new(design)).unwrap();
            let doc: Value =
                serde_json::from_reader(archive.by_name("document.json").unwrap()).unwrap();
            let mut step = String::new();
            archive
                .by_name(doc["features"][0]["step_blob"].as_str().unwrap())
                .unwrap()
                .read_to_string(&mut step)
                .unwrap();
            let error = step.contains("#4=ORIENTED_EDGE('',*,*,#1,.T.)");
            Ok(
                json!({"bodies": [], "timeline": if error {json!([{"id":1,"name":"Sheet","error":"a sheet touching itself along an edge"}])} else {json!([])}}),
            )
        }
        fn run(&self, _: &[u8], _: &[Value], _: Duration, _: &str) -> Result<Vec<Value>, String> {
            Err("No commands expected".to_owned())
        }
    }

    #[test]
    fn a_refused_sheet_is_repaired_and_rechecked_before_omitting_any_feature() {
        let source = "ISO-10303-21;DATA;#1=EDGE_CURVE('',#10,#11,#12,.T.);#2=ORIENTED_EDGE('',*,*,#1,.T.);#3=ORIENTED_EDGE('',*,*,#1,.F.);#4=ORIENTED_EDGE('',*,*,#1,.T.);ENDSEC;END-ISO-10303-21;";
        let container = crate::container::Container::new(source.as_bytes()).unwrap();
        let blob = container.step_blob().to_owned();
        let doc = json!({"features":[{"id":1,"type":"import","name":"Sheet","component":10,"body_names":["Sheet body"],"step_blob":blob}],"occurrences":[{"id":11,"component":10,"parent":0}]});
        let bytes = container.finish(&doc).unwrap();
        let writer = SolidCraftWriter::new().evaluator(std::sync::Arc::new(RepairableSheet));
        let mut report = Report::default();
        let bytes = writer.check_opening(bytes, &mut report, None).unwrap();
        let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
        let repaired: Value =
            serde_json::from_reader(archive.by_name("document.json").unwrap()).unwrap();
        assert_eq!(repaired["features"].as_array().unwrap().len(), 1);
        assert_eq!(repaired["features"][0]["id"], 1);
        assert_eq!(repaired["features"][0]["component"], 10);
        assert_eq!(
            repaired["features"][0]["body_names"],
            doc["features"][0]["body_names"]
        );
        assert_eq!(repaired["occurrences"], doc["occurrences"]);
        assert_ne!(
            repaired["features"][0]["step_blob"],
            doc["features"][0]["step_blob"]
        );
        assert!(report
            .losses()
            .iter()
            .any(|loss| loss.code.as_deref() == Some("geometry/sheet-edges-split")));
        assert!(!report
            .losses()
            .iter()
            .any(|loss| loss.detail.contains("MISSING")));
    }

    #[test]
    fn a_late_rebuild_failure_retains_the_prefix_and_activates_the_final_source() {
        for source_component in [10, 20, 30] {
            let bytes = crate::container::Container::empty().finish(&json!({"features": [
            {"id": 0, "name": "Stored base", "type": "import", "component": 10, "suppressed": false},
            {"id": 1, "name": "Edit", "type": "offset_faces", "component": 10, "suppressed": false},
            {"id": 2, "name": document::ORIGINAL, "type": "import", "component": source_component, "suppressed": source_component == 10}
        ], "components": [{"id": 10, "parent": if source_component == 30 { 0 } else { 20 }, "name": "Editable history (partial)", "history_hidden": true}]})).unwrap();
            let writer = SolidCraftWriter::new().evaluator(std::sync::Arc::new(RefusedImport));
            let mut report = Report::default();
            let bytes = writer.check_opening(bytes, &mut report, None).unwrap();
            let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
            let doc: Value =
                serde_json::from_reader(archive.by_name("document.json").unwrap()).unwrap();
            assert_eq!(doc["features"].as_array().unwrap().len(), 2);
            assert_eq!(doc["features"][0]["name"], "Stored base");
            assert_eq!(doc["features"][0]["suppressed"], true);
            assert_eq!(doc["features"][1]["name"], document::ORIGINAL);
            assert_eq!(doc["features"][1]["suppressed"], false);
            assert!(report.losses().iter().any(|loss| loss.code.as_deref()
                == Some("history/rebuild-failed")
                && loss.detail.contains("Edit")
                && loss.detail.contains("Synthetic STEP refusal")));
        }
    }

    #[test]
    fn a_failed_feature_before_the_rest_of_a_partial_history_keeps_the_imported_rest() {
        let bytes = crate::container::Container::empty().finish(&json!({"features": [
            {"id": 0, "name": "Stored base", "type": "import", "suppressed": false},
            {"id": 1, "name": "Edit", "type": "offset_faces", "suppressed": false},
            {"id": 2, "name": document::REMOVE, "type": "remove", "bodies": ["Body1"], "suppressed": false},
            {"id": 3, "name": document::rest_name(Some("Hole 1")), "type": "import", "suppressed": false}
        ]})).unwrap();
        let writer = SolidCraftWriter::new().evaluator(std::sync::Arc::new(RefusedImport));
        let mut report = Report::default();
        let bytes = writer.check_opening(bytes, &mut report, None).unwrap();
        let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
        let doc: Value =
            serde_json::from_reader(archive.by_name("document.json").unwrap()).unwrap();
        let features = doc["features"].as_array().unwrap();
        assert_eq!(features.len(), 2);
        assert_eq!(features[0]["name"], "Stored base");
        assert_eq!(features[0]["suppressed"], true);
        assert_eq!(features[1]["name"], "Rest of the design");
        assert_eq!(features[1]["suppressed"], false);
    }

    #[test]
    fn a_failed_edit_without_source_keeps_and_rechecks_the_earlier_history() {
        let bytes = crate::container::Container::empty()
            .finish(&json!({"features": [
                {"id":0,"name":"Base sketch","type":"sketch","component":10},
                {"id":1,"name":"Hole","type":"hole","component":10},
                {"id":2,"name":"Dependent fillet","type":"fillet","component":10}
            ]}))
            .unwrap();
        let writer = SolidCraftWriter::new().evaluator(std::sync::Arc::new(RefusedImport));
        let mut report = Report::default();
        let bytes = writer.check_opening(bytes, &mut report, None).unwrap();
        let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
        let doc: Value =
            serde_json::from_reader(archive.by_name("document.json").unwrap()).unwrap();
        assert_eq!(doc["features"].as_array().unwrap().len(), 1);
        assert_eq!(doc["features"][0]["name"], "Base sketch");
        assert_ne!(doc["features"][0]["suppressed"], true);
        assert!(report.losses().iter().any(|loss| loss.code.as_deref()
            == Some("history/rebuild-failed")
            && loss.detail.contains("Hole")
            && loss.detail.contains("Dependent fillet")
            && loss.detail.contains("Synthetic STEP refusal")
            && loss.detail.contains("earlier editable history")));
    }

    #[test]
    fn a_failed_edit_with_no_usable_prefix_is_refused() {
        let bytes = crate::container::Container::empty()
            .finish(&json!({"features": [
                {"id":1,"name":"Hole","type":"hole","component":10}
            ]}))
            .unwrap();
        let writer = SolidCraftWriter::new().evaluator(std::sync::Arc::new(RefusedImport));
        let error = writer
            .check_opening(bytes, &mut Report::default(), None)
            .unwrap_err();
        assert!(error.to_string().contains("no editable history remains"));
    }

    #[test]
    fn a_failed_import_removes_only_its_component_suffix_and_retains_other_parts() {
        let mut container = crate::container::Container::new(b"synthetic STEP payload").unwrap();
        let blob = container.step_blob().to_owned();
        container
            .add_companion("synthetic.sc", b"synthetic companion")
            .unwrap();
        let bytes = container
            .finish(&json!({"features": [
                {"id": 0, "name": "Before", "type": "sketch", "component": 10},
                {"id": 1, "name": "Body", "type": "import", "component": 10, "step_blob": blob},
                {"id": 2, "name": "Later", "type": "extrude", "component": 10},
                {"id": 3, "name": "Body", "type": "import", "component": 20, "step_blob": blob}
            ]}))
            .unwrap();
        let writer = SolidCraftWriter::new().evaluator(std::sync::Arc::new(RefusedImport));
        let mut report = Report::default();
        let bytes = writer.check_opening(bytes, &mut report, None).unwrap();
        assert_eq!(
            writer
                .check_opening(bytes.clone(), &mut report, None)
                .unwrap(),
            bytes
        );
        let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
        let doc: Value =
            serde_json::from_reader(archive.by_name("document.json").unwrap()).unwrap();
        let ids: Vec<_> = doc["features"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| f["id"].clone())
            .collect();
        assert_eq!(ids, [json!(0), json!(3)]);
        assert!(archive.by_name(&blob).is_ok());
        assert!(archive.by_name("companions/synthetic.sc").is_ok());
        assert!(report
            .losses()
            .iter()
            .any(|loss| loss.detail.contains("Body")
                && loss.detail.contains("MISSING")
                && loss.detail.contains("Synthetic STEP refusal")));
    }
}
