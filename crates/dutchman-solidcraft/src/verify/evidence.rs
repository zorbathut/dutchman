//! Evidence for final history comparisons. Analytic topology and surface-kind counts
//! supplement continuous measurements without rejecting periodic seams or free-form
//! patch splits. Raw counts do not prove surface equivalence or manifoldness.
use super::*;
use crate::source_params::ParameterValue;
use dutchman_core::{Model, Report};
use serde_json::json;

const MAX_ROWS: usize = 100_000;

fn skipped(reason: &str) -> Value {
    json!({"status": "not_checked", "reason": reason})
}

/// What equal counts and equal volume cannot show about a split face.
const SPLIT_LINE_NOTE: &str =
    "The position of the split line on the face is not compared; no measurement shows it.";

fn unavailable(reason: &str) -> Value {
    let mut checks = serde_json::Map::new();
    for check in [
        "body_count",
        "volume",
        "surface_area",
        "bounding_box",
        "faces",
        "edges",
        "shells",
        "merged_faces",
        "merged_edges",
        "analytic_faces",
        "closed_shell",
        "manifold",
        "centroid",
    ] {
        checks.insert(check.to_owned(), skipped(reason));
    }
    json!({"checks": checks, "bodies": []})
}

pub(crate) fn record_unavailable(report: &mut Report, part: &str, reason: &str) {
    report.record_verification_checks(json!({"part": part,
        "comparison":"final_history_against_source_geometry", "geometry":unavailable(reason),
        "parameters":[], "status":"not_checked", "reason":reason}));
}

fn measured(source: Value, written: Value, difference: f64, tolerance: f64) -> Value {
    if !difference.is_finite() || !tolerance.is_finite() || tolerance < 0.0 {
        return skipped("Measurements are not finite or ordered");
    }
    json!({"status": if within(difference, tolerance) { "pass" } else { "fail" },
        "source": source, "written": written, "difference": difference, "tolerance": tolerance})
}

fn numeric(source: Option<f64>, written: Option<f64>, tolerance: f64) -> Value {
    match source
        .zip(written)
        .filter(|(a, b)| a.is_finite() && b.is_finite())
    {
        Some((a, b)) => measured(json!(a), json!(b), (a - b).abs(), tolerance),
        None => skipped("Source or replay measurement is unavailable"),
    }
}

pub(super) fn vector(value: Option<&Value>) -> Option<[f64; 3]> {
    let array = value?.as_array()?;
    if array.len() != 3 {
        return None;
    }
    Some([
        array.first()?.as_f64()?,
        array.get(1)?.as_f64()?,
        array.get(2)?.as_f64()?,
    ])
    .filter(|v| v.iter().all(|x| x.is_finite()))
}

fn body_check(want: &Measured, got: &Measured, source: &Value, written: &Value) -> Value {
    let allowed = want.size.zip(got.size).map(|(a, b)| {
        POSITION_BOX_ALLOWANCE
            .0
            .max(POSITION_BOX_ALLOWANCE.1 * a.max(b))
    });
    let volume_tolerance =
        (VOLUME_TOLERANCE * want.volume.abs().max(got.volume.abs())).max(mesh_slack(want, got));
    let mut checks = json!({
        "volume": numeric(source.get("volume_mm3").and_then(Value::as_f64), written.get("volume_mm3").and_then(Value::as_f64), volume_tolerance),
        "surface_area": numeric(want.area.filter(|v| *v >= 0.0), got.area.filter(|v| *v >= 0.0),
            AREA_TOLERANCE * want.area.unwrap_or(0.0).abs().max(got.area.unwrap_or(0.0).abs())),
        "bounding_box": skipped("Source or replay bounds or box center is unavailable"),
        "centroid": skipped("Source or replay center of mass or box size is unavailable"),
        "closed_shell": skipped("Source or replay closure is unavailable"),
        "manifold": skipped("The evaluator does not expose a manifold check")
    }).as_object().cloned().unwrap_or_default();
    if let (Some((a, b)), Some((c, d)), Some(at), Some(to), Some(tolerance)) =
        (want.bounds, got.bounds, want.center, got.center, allowed)
    {
        if a.iter()
            .zip(b)
            .chain(c.iter().zip(d))
            .all(|(lo, hi)| *lo <= hi)
        {
            let difference = a
                .iter()
                .chain(&b)
                .zip(c.iter().chain(&d))
                .map(|(a, b)| (a - b).abs())
                .fold(0.0, f64::max)
                .max(center_distance(&at, &to));
            checks.insert(
                "bounding_box".to_owned(),
                measured(
                    json!({"min":a,"max":b}),
                    json!({"min":c,"max":d}),
                    difference,
                    tolerance,
                ),
            );
        }
    }
    if let (Some(a), Some(b), Some(tolerance)) = (
        vector(source.get("center_of_mass")),
        vector(written.get("center_of_mass")),
        allowed,
    ) {
        checks.insert(
            "centroid".to_owned(),
            measured(json!(a), json!(b), center_distance(&a, &b), tolerance),
        );
    }
    for (name, pointer) in [
        ("faces", "/kernel/faces"),
        ("edges", "/kernel/edges"),
        ("shells", "/kernel/shells"),
    ] {
        let check = match (
            source.pointer(pointer).and_then(Value::as_u64),
            written.pointer(pointer).and_then(Value::as_u64),
        ) {
            (Some(a), Some(b)) => {
                json!({"status": if a == b {"info"} else {"differs"}, "source":a, "written":b})
            }
            _ => skipped("Source or replay kernel count is unavailable"),
        };
        checks.insert(name.to_owned(), check);
    }
    // inspect.measure's top-level counts merge adjacent pieces of one surface,
    // periodic seams. Edge chains can still split differently after mirror or full-turn
    // revolve operations, so merged edges remain informational, like raw counts.
    // No geometric tolerance can safely substitute for these discrete checks:
    // missing small holes can fit inside the measuring mesh's volume allowance.
    // Free-form pieces can use different surface records on import and replay,
    // so their merged totals are not comparable. Analytic surface-kind counts
    // below still expose missing cylindrical holes in a body with free-form faces.
    let freeform = [source, written].iter().any(|body| {
        ["other", "mesh"].into_iter().any(|kind| {
            body.get("face_types")
                .and_then(|kinds| kinds.get(kind))
                .and_then(Value::as_u64)
                .is_some_and(|count| count > 0)
        })
    });
    for (name, field) in [("merged_faces", "faces"), ("merged_edges", "edges")] {
        let check = if freeform {
            skipped("Free-form or mesh surface pieces do not have comparable merged totals")
        } else {
            match (
                source.get(field).and_then(Value::as_u64),
                written.get(field).and_then(Value::as_u64),
            ) {
                (Some(a), Some(b)) => json!({
                    "status": if field == "edges" {
                        if a == b { "info" } else { "differs" }
                    } else if a == b { "pass" } else { "fail" },
                    "source": a, "written": b
                }),
                _ => skipped("Source or replay merged topology count is unavailable"),
            }
        };
        checks.insert(name.to_owned(), check);
    }
    let analytic = |body: &Value| -> Option<Value> {
        let kinds = body.get("face_types")?.as_object()?;
        if kinds
            .get("mesh")
            .and_then(Value::as_u64)
            .is_some_and(|n| n > 0)
        {
            return None;
        }
        let mut counts = serde_json::Map::new();
        for kind in ["plane", "cylinder", "cone", "sphere"] {
            let count = match kinds.get(kind) {
                Some(value) => value.as_u64()?,
                None => 0,
            };
            counts.insert(kind.to_owned(), json!(count));
        }
        Some(Value::Object(counts))
    };
    let analytic_check = match analytic(source).zip(analytic(written)) {
        Some((a, b)) => {
            // A source B-spline may describe an analytic surface. Recognition on
            // replay can increase analytic counts, but must not erase explicitly
            // analytic source faces (in particular small cylindrical holes).
            let source_freeform = source
                .pointer("/face_types/other")
                .and_then(Value::as_u64)
                .is_some_and(|n| n > 0);
            let matches = if source_freeform {
                ["plane", "cylinder", "cone", "sphere"]
                    .into_iter()
                    .all(|kind| {
                        a.get(kind)
                            .and_then(Value::as_u64)
                            .zip(b.get(kind).and_then(Value::as_u64))
                            .is_some_and(|(source, written)| written >= source)
                    })
            } else {
                a == b
            };
            json!({"status": if matches {"pass"} else {"fail"},
                "source":a, "written":b})
        }
        None => skipped("Source or replay analytic surface-kind counts are unavailable"),
    };
    checks.insert("analytic_faces".to_owned(), analytic_check);
    if let (Some(a), Some(b)) = (
        source.get("closed").and_then(Value::as_bool),
        written.get("closed").and_then(Value::as_bool),
    ) {
        checks.insert(
            "closed_shell".to_owned(),
            json!({"status": if a == b {"pass"} else {"fail"}, "source":a,"written":b}),
        );
    }
    Value::Object(checks)
}

pub(super) fn measurements(source: &Eval, written: &Eval) -> Value {
    let head = |bodies: &[Measured]| bodies.len().min(MAX_ROWS);
    let pairs: std::collections::BTreeMap<usize, usize> = pair_bodies(
        written.bodies.get(..head(&written.bodies)).unwrap_or(&[]),
        source.bodies.get(..head(&source.bodies)).unwrap_or(&[]),
    )
    .into_iter()
    .map(|(got, want)| (want, got))
    .collect();
    let mut bodies = Vec::new();
    for (index, want) in source.bodies.iter().take(MAX_ROWS).enumerate() {
        if let Some(&paired) = pairs.get(&index) {
            if let Some(got) = written.bodies.get(paired) {
                let raw = |eval: &Eval, slot| {
                    eval.raw
                        .get("bodies")
                        .and_then(|b| b.get(slot))
                        .cloned()
                        .unwrap_or(Value::Null)
                };
                bodies.push(json!({"source_index": index, "written_index": paired,
                    "checks": body_check(want, got, &raw(source,index), &raw(written,paired))}));
            }
        } else {
            let mut checks = serde_json::Map::new();
            for check in [
                "volume",
                "surface_area",
                "bounding_box",
                "centroid",
                "faces",
                "edges",
                "shells",
                "merged_faces",
                "merged_edges",
                "analytic_faces",
                "closed_shell",
                "manifold",
            ] {
                checks.insert(check.to_owned(), skipped("No replay body to pair"));
            }
            bodies.push(
                json!({"source_index": index, "written_index":null, "status":"not_checked",
                "reason":"No replay body to pair", "checks": checks}),
            );
        }
    }
    json!({"body_count": {"status": if source.bodies.len() == written.bodies.len() {"pass"} else {"fail"},
        "source":source.bodies.len(),"written":written.bodies.len()}, "bodies": bodies})
}

/// How many more merged faces the replay has than the source because a face split keeps its
/// pieces apart. SolidCraft's merged counts join adjacent pieces of one surface on an imported
/// body, where the pieces of a split face are such neighbors, but not on a body a face split
/// made. `None` unless the bodies have the same faces, edges, and shells before merging and no
/// surface kind lost a face, so a missing hole or pocket still fails.
fn split_pieces(checks: &serde_json::Map<String, Value>) -> Option<u64> {
    let pair = |name: &str| {
        let check = checks.get(name)?;
        Some((check.get("source")?, check.get("written")?))
    };
    for name in ["faces", "edges", "shells"] {
        let (source, written) = pair(name)?;
        if source.as_u64()? != written.as_u64()? {
            return None;
        }
    }
    let (source, written) = pair("merged_faces")?;
    let pieces = written.as_u64()?.checked_sub(source.as_u64()?)?;
    // The source body must hold that many pieces that merging joined.
    let joined = pair("faces")?.0.as_u64()?.checked_sub(source.as_u64()?)?;
    let (source, written) = pair("analytic_faces")?;
    let mut added = 0_u64;
    for (kind, count) in source.as_object()? {
        let more = written.get(kind)?.as_u64()?.checked_sub(count.as_u64()?)?;
        added = added.checked_add(more)?;
    }
    (pieces > 0 && pieces <= joined && added == pieces).then_some(pieces)
}

/// Passes the merged face counts of a body that differ only by the pieces of a split face, when
/// the replayed design splits faces. `splits_faces` is asked only when such a body is found.
pub(super) fn keep_split_faces(evidence: &mut Value, splits_faces: impl FnOnce() -> bool) {
    let Some(bodies) = evidence.get_mut("bodies").and_then(Value::as_array_mut) else {
        return;
    };
    let found: Vec<_> = bodies
        .iter_mut()
        .filter_map(|body| {
            let checks = body.get_mut("checks")?.as_object_mut()?;
            let pieces = split_pieces(checks)?;
            Some((checks, pieces))
        })
        .collect();
    if found.is_empty() || !splits_faces() {
        return;
    }
    for (checks, pieces) in found {
        for name in ["merged_faces", "analytic_faces"] {
            if let Some(check) = checks.get_mut(name).and_then(Value::as_object_mut) {
                check.insert("status".to_owned(), json!("pass"));
                check.insert("split_face_pieces".to_owned(), json!(pieces));
                check.insert("note".to_owned(), json!(SPLIT_LINE_NOTE));
            }
        }
    }
}

fn quantity_kind(unit: &str) -> Option<&'static str> {
    match unit {
        "mm" | "cm" | "m" | "um" | "µm" | "in" | "inch" | "ft" | "yd" | "km" | "mil" | "nm" => {
            Some("length")
        }
        "deg" | "rad" => Some("angle"),
        "" => Some("scalar"),
        "text" => Some("text"),
        _ => None,
    }
}

fn parameter_value(value: Option<&ParameterValue>) -> Option<f64> {
    match value {
        Some(ParameterValue::Length(v)) => Some(v.get()),
        Some(ParameterValue::Angle(v)) => Some(v.get().to_degrees()),
        Some(ParameterValue::Real(v)) => Some(v.get()),
        Some(ParameterValue::Integer(v)) if v.unsigned_abs() <= 9_007_199_254_740_992 => {
            Some(*v as f64)
        }
        _ => None,
    }
}

fn parameters(model: &Model, replayed: Result<Vec<Value>, String>) -> Value {
    let (_, names) = crate::history::params::map(model, &mut Report::default());
    let rows = replayed
        .as_ref()
        .ok()
        .and_then(|rows| rows.first())
        .and_then(|row| row.get("parameters"))
        .and_then(Value::as_array);
    let oversized = rows.is_some_and(|rows| rows.len() > MAX_ROWS);
    let mut evaluated = std::collections::BTreeMap::new();
    if let Some(rows) = rows.filter(|_| !oversized) {
        for row in rows {
            if let Some(name) = row.get("name").and_then(Value::as_str) {
                evaluated.entry(name).or_insert(row);
            }
        }
    }
    let source = crate::source_params::of(model);
    source.iter().take(MAX_ROWS).map(|parameter| {
        let name = names.get(parameter.id.as_str());
        let expected = parameter_value(parameter.value.as_ref());
        let unit = match parameter.value.as_ref() {
            Some(ParameterValue::Length(_)) => Some("mm"),
            Some(ParameterValue::Angle(_)) => Some("deg"),
            Some(ParameterValue::Real(_) | ParameterValue::Integer(_)) => Some(""),
            _ => None,
        };
        let found = name.and_then(|name| evaluated.get(name.as_str()).copied());
        let written_unit = found.and_then(|row| row.get("unit")).and_then(Value::as_str);
        let kinds = unit.and_then(quantity_kind).zip(written_unit.and_then(quantity_kind));
        let check = if name.is_none() {
            skipped("Source parameter was not mapped")
        } else if name.is_some_and(|name| name != &parameter.name) {
            skipped("Source parameter was renamed in the written design")
        } else if expected.is_none() {
            skipped("A comparable numeric source value is unavailable")
        } else if oversized {
            skipped("Replay parameter count exceeds the verification limit")
        } else if rows.is_none() {
            skipped("Replay parameter values are unavailable")
        } else if let Some(row) = found {
            // The values are already evaluated in mm/degrees. Only floating point
            // serialization roundoff is allowed; body meshing allowances do not apply.
            let tolerance = expected.map_or(0.0, |v| v.abs().max(1.0) * crate::tolerances::PARAMETER_RELATIVE);
            if row.get("error").is_some_and(|v| !v.is_null()) {
                json!({"status":"fail", "source":expected, "written":row.get("value"), "reason":"Replay parameter evaluation failed"})
            } else if let Some((source_kind, written_kind)) = kinds {
                if source_kind != written_kind {
                    json!({"status":"fail", "source":expected, "written":row.get("value"),
                        "reason":format!("Replay parameter quantity kind is {written_kind}; source is {source_kind}")})
                } else {
                    numeric(expected, row.get("value").and_then(Value::as_f64), tolerance)
                }
            } else {
                skipped("Replay parameter quantity unit is unavailable or not supported yet")
            }
        } else {
            skipped("Mapped parameter is absent or renamed after replay")
        };
        json!({"source_id":parameter.id.as_str(), "name":name, "unit":unit, "written_unit":written_unit, "check":check})
    }).collect()
}

fn failed(value: &Value) -> bool {
    match value {
        Value::Object(fields) => {
            fields.get("status").and_then(Value::as_str) == Some("fail")
                || fields.iter().any(|(name, value)| {
                    !matches!(name.as_str(), "faces" | "edges" | "shells" | "merged_edges")
                        && failed(value)
                })
        }
        Value::Array(rows) => rows.iter().any(failed),
        _ => false,
    }
}

fn failure_reason(evidence: &Value) -> String {
    let is_failure = |check: &Value| check.get("status").and_then(Value::as_str) == Some("fail");
    let values = |check: &Value| {
        let display = |key| {
            check
                .get(key)
                .filter(|value| !value.is_null())
                .map_or_else(|| "unavailable".to_owned(), Value::to_string)
        };
        let numbers = format!(
            "source {}, replay {}",
            display("source"),
            display("written")
        );
        match check.get("reason").and_then(Value::as_str) {
            Some(reason) => format!("{numbers}; {reason}"),
            None => numbers,
        }
    };
    if let Some(bodies) = evidence
        .pointer("/geometry/bodies")
        .and_then(Value::as_array)
    {
        for body in bodies {
            if let Some(checks) = body.get("checks").and_then(Value::as_object) {
                for (name, check) in checks {
                    if !matches!(name.as_str(), "faces" | "edges" | "shells" | "merged_edges")
                        && is_failure(check)
                    {
                        let index = body
                            .get("source_index")
                            .and_then(Value::as_u64)
                            .map(|v| v.saturating_add(1));
                        let label =
                            index.map_or_else(|| "a body".to_owned(), |v| format!("body {v}"));
                        return format!(
                            "{label} {} differs: {}",
                            name.replace('_', " "),
                            values(check)
                        );
                    }
                }
            }
        }
    }
    if let Some(parameters) = evidence.get("parameters").and_then(Value::as_array) {
        for parameter in parameters {
            if let Some(check) = parameter.get("check").filter(|check| is_failure(check)) {
                let name = parameter
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("unnamed");
                return format!("parameter {name} differs: {}", values(check));
            }
        }
    }
    "source comparison failed; see verification_checks for measurements".to_owned()
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn compare_report(
    cli: &(impl SolidCraftEvaluator + ?Sized),
    timeout: Duration,
    history: &[u8],
    original: &[u8],
    bodies: Expected,
    progress: Option<&dutchman_core::Progress<'_>>,
    model: &Model,
    consequence: &str,
    report: &mut Report,
) -> Outcome {
    let mut checks = unavailable("Source and replay measurements could not both be evaluated");
    let mut outcome = compare_measurements(
        cli,
        timeout,
        history,
        original,
        bodies,
        progress,
        &model.name,
        consequence,
        false,
        Some(&mut checks),
    );
    if checks.get("body_count").is_none() {
        if let Outcome::Unverified(reason) | Outcome::Differs(reason) = &outcome {
            checks = unavailable(reason);
        }
    }
    if matches!(outcome, Outcome::Matches)
        && checks.pointer("/body_count/source").and_then(Value::as_u64) == Some(0)
    {
        outcome = Outcome::Unverified("No source bodies were measured".to_owned());
    }
    let (_, names) = crate::history::params::map(model, &mut Report::default());
    let has_parameter_checks =
        crate::source_params::of(model)
            .iter()
            .take(MAX_ROWS)
            .any(|parameter| {
                names.get(parameter.id.as_str()) == Some(&parameter.name)
                    && parameter_value(parameter.value.as_ref()).is_some()
            });
    let params = if !has_parameter_checks {
        Ok(Vec::new())
    } else {
        cli.run(
            history,
            &[json!({"command":"parameters.list","params":{}})],
            timeout,
            "verification-parameters",
        )
    };
    let evidence = json!({"part": model.name, "comparison":"final_history_against_source_geometry",
        "geometry":checks, "parameters": parameters(model, params)});
    let failure = failed(&evidence).then(|| failure_reason(&evidence));
    // Open-body parsing uses an internal zero to keep the existing comparator usable.
    // That placeholder is never measured evidence: retain a real failed check, or
    // leave the comparison unverified. Feature errors and measured differences stay put.
    let unavailable_volume = evidence
        .pointer("/geometry/bodies")
        .and_then(Value::as_array)
        .is_some_and(|bodies| {
            bodies.iter().any(|body| {
                body.pointer("/checks/volume/status")
                    .and_then(Value::as_str)
                    == Some("not_checked")
            })
        });
    if unavailable_volume
        && matches!(&outcome, Outcome::Differs(reason) if reason.starts_with("a body's volume is "))
    {
        outcome = match &failure {
            Some(reason) => Outcome::Differs(reason.clone()),
            None => {
                Outcome::Unverified("No comparable volume was reported for an open body".to_owned())
            }
        };
    }
    report.record_verification_checks(evidence);
    match (outcome, failure) {
        (Outcome::Matches, Some(reason)) => Outcome::Differs(reason),
        (outcome, _) => outcome,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use super::*;
    #[cfg(not(target_family = "wasm"))]
    use dutchman_core::Writer;

    // Synthetic 10 mm cube measurements, confirmed with the evaluator. Mutations
    // model damaged written outputs; no third-party model bytes are used.
    fn cube() -> Value {
        json!({"bodies":[{"volume_mm3":1000.0,"area_mm2":600.0,
            "bbox":{"min":[0,0,0],"max":[10,10,10]},
            "center_of_mass":[5,5,5],"closed":true,
            "faces":6,"edges":12,"kernel":{"faces":6,"edges":12,"shells":1}}],"timeline":[]})
    }

    fn compare(written: Value) -> Value {
        measurements(&parse(&cube()).unwrap(), &parse(&written).unwrap())
    }

    fn status(report: &Value, check: &str) -> String {
        report["bodies"][0]["checks"][check]["status"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    #[test]
    fn cube_passes_geometric_checks_and_records_informational_counts() {
        let report = compare(cube());
        for check in [
            "volume",
            "surface_area",
            "bounding_box",
            "centroid",
            "closed_shell",
        ] {
            assert_eq!(status(&report, check), "pass", "{check}");
        }
        for check in ["faces", "edges", "shells"] {
            assert_eq!(status(&report, check), "info");
        }
        assert_eq!(status(&report, "manifold"), "not_checked");
        assert!(!failed(&report));
    }

    #[test]
    fn scaled_output_fails_volume_area_bounds_and_centroid() {
        let mut written = cube();
        written["bodies"][0]["volume_mm3"] = json!(8000);
        written["bodies"][0]["area_mm2"] = json!(2400);
        written["bodies"][0]["bbox"]["max"] = json!([20, 20, 20]);
        written["bodies"][0]["center_of_mass"] = json!([10, 10, 10]);
        let report = compare(written);
        for check in ["volume", "surface_area", "bounding_box", "centroid"] {
            assert_eq!(status(&report, check), "fail", "{check}");
        }
        assert_eq!(report["bodies"][0]["checks"]["volume"]["source"], 1000.0);
        assert_eq!(report["bodies"][0]["checks"]["volume"]["written"], 8000.0);
    }

    #[test]
    fn open_shell_and_missing_area_fail_while_counts_are_informational() {
        let mut written = cube();
        written["bodies"][0]["kernel"]["faces"] = json!(5);
        written["bodies"][0]["area_mm2"] = json!(500);
        written["bodies"][0]["closed"] = json!(false);
        written["bodies"][0]
            .as_object_mut()
            .unwrap()
            .remove("volume_mm3");
        let report = compare(written);
        for check in ["surface_area", "closed_shell"] {
            assert_eq!(status(&report, check), "fail", "{check}");
        }
        assert_eq!(status(&report, "faces"), "differs");
        assert!(failed(&report));
        assert_eq!(status(&report, "volume"), "not_checked");
        let mut written = cube();
        written["bodies"][0]["kernel"]["edges"] = json!(11);
        written["bodies"][0]["kernel"]["shells"] = json!(2);
        let report = compare(written);
        assert_eq!(status(&report, "edges"), "differs");
        assert_eq!(status(&report, "shells"), "differs");
        assert!(!failed(&report));
    }

    #[test]
    fn absent_measurements_never_become_passes() {
        let report = compare(json!({"bodies":[{"volume_mm3":1000}],"timeline":[]}));
        assert_eq!(status(&report, "volume"), "pass");
        for check in [
            "surface_area",
            "bounding_box",
            "centroid",
            "faces",
            "edges",
            "shells",
            "closed_shell",
            "manifold",
        ] {
            assert_eq!(status(&report, check), "not_checked", "{check}");
        }
        let empty = compare(json!({"bodies":[]}));
        assert_eq!(empty["body_count"]["status"], "fail");
        assert_eq!(empty["bodies"][0]["status"], "not_checked");
    }

    #[test]
    fn tolerance_boundaries_are_inclusive_and_nonfinite_values_do_not_pass() {
        assert_eq!(numeric(Some(1.0), Some(1.125), 0.125)["status"], "pass");
        assert_eq!(
            numeric(Some(1.0), Some(1.125 + f64::EPSILON), 0.125)["status"],
            "fail"
        );
        for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert_eq!(
                numeric(Some(value), Some(value), 1.0)["status"],
                "not_checked"
            );
        }
        let mut written = cube();
        written["bodies"][0]["center_of_mass"] = json!([5.009, 5, 5]);
        assert_eq!(status(&compare(written.clone()), "centroid"), "pass");
        written["bodies"][0]["center_of_mass"] = json!([5.011, 5, 5]);
        assert_eq!(status(&compare(written), "centroid"), "fail");
        let mut written = cube();
        written["bodies"][0]["area_mm2"] = json!(600.5);
        assert_eq!(status(&compare(written.clone()), "surface_area"), "pass");
        written["bodies"][0]["area_mm2"] = json!(600.7);
        assert_eq!(status(&compare(written), "surface_area"), "fail");
    }

    #[test]
    fn measured_volume_and_box_allowances_reject_values_outside_the_boundary() {
        let mut written = cube();
        written["bodies"][0]["volume_mm3"] = json!(1001.0);
        assert_eq!(status(&compare(written.clone()), "volume"), "pass");
        written["bodies"][0]["volume_mm3"] = json!(1001.1);
        assert_eq!(status(&compare(written), "volume"), "fail");
        let mut written = cube();
        written["bodies"][0]["bbox"]["min"] = json!([0.009, 0, 0]);
        written["bodies"][0]["bbox"]["max"] = json!([10.009, 10, 10]);
        assert_eq!(status(&compare(written.clone()), "bounding_box"), "pass");
        written["bodies"][0]["bbox"]["min"] = json!([0.011, 0, 0]);
        written["bodies"][0]["bbox"]["max"] = json!([10.011, 10, 10]);
        assert_eq!(status(&compare(written), "bounding_box"), "fail");
    }

    #[test]
    fn diagonal_box_shifts_keep_the_existing_position_allowance() {
        let mut written = cube();
        written["bodies"][0]["bbox"] =
            json!({"min":[0.009,0.009,0.009],"max":[10.009,10.009,10.009]});
        written["bodies"][0]["center_of_mass"] = json!([5.009, 5.009, 5.009]);
        let report = compare(written);
        assert_eq!(status(&report, "bounding_box"), "fail");
        assert_eq!(status(&report, "centroid"), "fail");
    }

    #[test]
    fn box_centers_do_not_stand_in_for_missing_centroids() {
        let mut written = cube();
        written["bodies"][0]
            .as_object_mut()
            .unwrap()
            .remove("center_of_mass");
        let report = compare(written);
        assert_eq!(status(&report, "bounding_box"), "pass");
        assert_eq!(status(&report, "centroid"), "not_checked");
    }

    #[test]
    fn evidence_pairs_reordered_bodies_by_position() {
        let mut source = cube();
        let mut shifted = source["bodies"][0].clone();
        shifted["bbox"] = json!({"min":[20,0,0],"max":[30,10,10]});
        shifted["center_of_mass"] = json!([25, 5, 5]);
        source["bodies"]
            .as_array_mut()
            .unwrap()
            .push(shifted.clone());
        let written = json!({"bodies":[shifted, source["bodies"][0]]});
        let report = measurements(&parse(&source).unwrap(), &parse(&written).unwrap());
        assert!(!failed(&report));
        assert_eq!(report["bodies"][0]["written_index"], 1);
        assert_eq!(report["bodies"][1]["written_index"], 0);
    }

    fn model() -> Model {
        use crate::testing::design::{datum, parameter, with_design};
        let model = Model {
            ir: cadmpeg_ir::examples::unit_cube().unwrap().into(),
            fidelity: None,
            name: "Cube".to_owned(),
            source_file: None,
            source_step: None,
            configuration_geometry: Default::default(),
            preview: None,
            linked_copies: Default::default(),
            merge_bodies: false,
            openscad: None,
            assembly: None,
        };
        with_design(
            model,
            vec![datum(1, "XY")],
            Vec::new(),
            vec![parameter(1, "depth", "10 mm", "length", Some(10.0), None)],
        )
    }

    /// `model` with the rows of its design parameters edited.
    fn edited(model: &mut Model, edit: impl FnOnce(&mut Vec<Value>)) {
        let mut wire = dutchman_core::ir_wire::to_value(&model.ir).unwrap();
        let rows = wire["design"]["parameters"].as_array_mut().unwrap();
        edit(rows);
        rows.sort_by_key(|row| row["id"].as_str().unwrap().to_owned());
        *model.ir = dutchman_core::ir_wire::from_str(&wire.to_string()).unwrap();
    }

    fn set_expression(row: &mut Value, expression: &str) {
        row["definition"]["value"]["value"]["tokens"][0]["value"] = json!(expression);
    }

    #[test]
    fn source_parameter_values_are_checked_after_replay() {
        let model = model();
        let params = |value| {
            Ok(vec![
                json!({"parameters":[{"name":"depth","unit":"mm","value":value,"error":null}]}),
            ])
        };
        assert_eq!(
            parameters(&model, params(10.0))[0]["check"]["status"],
            "pass"
        );
        let wrong = parameters(&model, params(11.0));
        assert_eq!(wrong[0]["check"]["status"], "fail");
        assert_eq!(wrong[0]["check"]["source"], 10.0);
        assert_eq!(wrong[0]["check"]["written"], 11.0);
        let wrong_unit = parameters(
            &model,
            Ok(vec![
                json!({"parameters":[{"name":"depth","unit":"deg","value":10}]}),
            ]),
        );
        assert_eq!(wrong_unit[0]["check"]["status"], "fail");
        let no_unit = parameters(
            &model,
            Ok(vec![json!({"parameters":[{"name":"depth","value":10}]})]),
        );
        assert_eq!(no_unit[0]["check"]["status"], "not_checked");
        assert_eq!(
            parameters(&model, params(10.0 + 4e-11))[0]["check"]["status"],
            "pass"
        );
        assert_eq!(
            parameters(&model, params(10.0 + 6e-11))[0]["check"]["status"],
            "fail"
        );
        assert_eq!(
            parameters(&model, Err("unavailable".to_owned()))[0]["check"]["status"],
            "not_checked"
        );
        assert_eq!(
            parameters(&model, Ok(vec![json!({"parameters":[]})]))[0]["check"]["status"],
            "not_checked"
        );
    }

    #[test]
    fn omitted_or_unmatched_parameters_are_not_checked() {
        for rows in [
            json!([]),
            json!([{"name":"renamed_depth","unit":"mm","value":11}]),
        ] {
            let report = parameters(&model(), Ok(vec![json!({"parameters":rows})]));
            assert_eq!(report[0]["check"]["status"], "not_checked");
            assert!(!failed(&report));
        }
        let mut model = model();
        edited(&mut model, |rows| {
            set_expression(&mut rows[0], "unsupported()");
            rows[0].as_object_mut().unwrap().remove("value");
        });
        let report = parameters(&model, Ok(vec![json!({"parameters":[]})]));
        assert_eq!(report[0]["name"], Value::Null);
        assert_eq!(report[0]["check"]["status"], "not_checked");
        assert!(!failed(&report));
    }

    #[test]
    fn oversized_parameter_lists_are_unchecked_instead_of_reported_missing() {
        let report = parameters(
            &model(),
            Ok(vec![json!({"parameters":vec![Value::Null;MAX_ROWS + 1]})]),
        );
        assert_eq!(report[0]["check"]["status"], "not_checked");
        assert!(report[0]["check"]["reason"]
            .as_str()
            .unwrap()
            .contains("limit"));
    }

    #[test]
    fn renamed_parameter_identity_is_retained_without_checking_its_value() {
        let mut model = model();
        edited(&mut model, |rows| {
            rows[0]["name"] = json!("depth value");
            rows.push(crate::testing::design::parameter(
                2,
                "angle",
                "90 deg",
                "angle",
                Some(std::f64::consts::FRAC_PI_2),
                None,
            ));
        });
        let report = parameters(
            &model,
            Ok(vec![json!({"parameters":[
            {"name":"depth_value","unit":"mm","value":11}, {"name":"angle","unit":"rad","value":90} ]})]),
        );
        assert_eq!(report[0]["source_id"], "synthetic:design:parameter#1");
        assert_eq!(report[0]["name"], "depth_value");
        assert_eq!(report[0]["check"]["status"], "not_checked");
        assert_eq!(report[1]["check"]["status"], "pass");
        assert_eq!(report[1]["check"]["source"], 90.0);
        assert!(!failed(&report));
    }

    #[derive(Debug)]
    struct Host {
        written: Value,
        parameter: f64,
    }
    impl SolidCraftEvaluator for Host {
        fn evaluate(&self, _: &[u8], _: Duration, label: &str) -> Result<Value, String> {
            if label == "original" {
                Ok(cube())
            } else {
                Ok(self.written.clone())
            }
        }
        fn run(&self, _: &[u8], _: &[Value], _: Duration, _: &str) -> Result<Vec<Value>, String> {
            Ok(vec![
                json!({"parameters":[{"name":"depth","unit":"mm","value":self.parameter}]}),
            ])
        }
    }

    #[test]
    fn parameters_without_comparable_mapped_values_do_not_request_replay() {
        #[derive(Debug)]
        struct NoParameterReplay;
        impl SolidCraftEvaluator for NoParameterReplay {
            fn evaluate(&self, _: &[u8], _: Duration, _: &str) -> Result<Value, String> {
                Ok(cube())
            }
            fn run(
                &self,
                _: &[u8],
                _: &[Value],
                _: Duration,
                label: &str,
            ) -> Result<Vec<Value>, String> {
                panic!("Unexpected replay: {label}");
            }
        }
        for (name, expression) in [
            ("depth value", "10 mm"),
            ("depth", "unsupported()"),
            ("depth", "2 + 2"),
        ] {
            let mut model = model();
            edited(&mut model, |rows| {
                rows[0]["name"] = json!(name);
                set_expression(&mut rows[0], expression);
                if name == "depth" {
                    rows[0].as_object_mut().unwrap().remove("value");
                }
            });
            let mut report = Report::default();
            let outcome = compare_report(
                &NoParameterReplay,
                DEFAULT_TIMEOUT,
                b"written",
                b"source",
                Expected {
                    solids: 1,
                    sheets: 0,
                    ..Expected::default()
                },
                None,
                &model,
                "check",
                &mut report,
            );
            assert_eq!(outcome, Outcome::Matches);
            assert_eq!(
                report.verification_checks()[0]["parameters"][0]["check"]["status"],
                "not_checked"
            );
        }
    }

    #[test]
    fn split_faces_and_other_kernel_counts_do_not_reject_matching_geometry() {
        for (count, value) in [("faces", 7), ("edges", 13), ("shells", 2)] {
            let mut written = cube();
            written["bodies"][0]["kernel"][count] = json!(value);
            let host = Host {
                written,
                parameter: 10.0,
            };
            let mut report = Report::default();
            let outcome = compare_report(
                &host,
                DEFAULT_TIMEOUT,
                b"written",
                b"source",
                Expected {
                    solids: 1,
                    sheets: 0,
                    ..Expected::default()
                },
                None,
                &model(),
                "check",
                &mut report,
            );
            assert_eq!(outcome, Outcome::Matches);
            let geometry = &report.verification_checks()[0]["geometry"];
            assert_eq!(status(geometry, count), "differs");
            assert_eq!(geometry["bodies"][0]["checks"][count]["written"], value);
            assert_eq!(status(geometry, "merged_faces"), "pass");
            assert_eq!(status(geometry, "merged_edges"), "info");
            assert!(!failed(geometry));
        }
        // Topology counts cannot reject even if a producer supplies a fail status.
        assert!(!failed(&json!({"checks":{"faces":{"status":"fail"},
            "edges":{"status":"fail"},"shells":{"status":"fail"},
            "merged_edges":{"status":"fail"}}})));
    }

    #[test]
    fn two_small_through_holes_cannot_hide_in_mesh_allowances() {
        // Synthetic 400 x 200 x 5 mm plate, with two radius-2 mm holes.
        // Removing both holes changes volume by only 0.0314%, without moving bounds.
        let plate = |holes: bool| {
            let radius: f64 = 2.0;
            let removed = 2.0 * std::f64::consts::PI * radius.powi(2) * 5.0;
            let extra_area =
                2.0 * std::f64::consts::PI * (2.0 * radius * 5.0 - 2.0 * radius.powi(2));
            json!({"bodies":[{
                "volume_mm3":400000.0 - if holes {removed} else {0.0},
                "area_mm2":166000.0 + if holes {extra_area} else {0.0},
                "bbox":{"min":[0,0,0],"max":[400,200,5]},
                "center_of_mass":[200,100,2.5],"closed":true,
                "faces":if holes {8} else {6}, "edges":if holes {16} else {12},
                "kernel":{"faces":if holes {10} else {6},"edges":if holes {24} else {12},"shells":1}
            }],"timeline":[]})
        };
        #[derive(Debug)]
        struct Plates {
            source: Value,
            written: Value,
        }
        impl SolidCraftEvaluator for Plates {
            fn evaluate(&self, _: &[u8], _: Duration, label: &str) -> Result<Value, String> {
                Ok(if label == "original" {
                    &self.source
                } else {
                    &self.written
                }
                .clone())
            }
            fn run(
                &self,
                _: &[u8],
                _: &[Value],
                _: Duration,
                _: &str,
            ) -> Result<Vec<Value>, String> {
                Ok(vec![])
            }
        }
        let host = Plates {
            source: plate(true),
            written: plate(false),
        };
        let mut report = Report::default();
        let outcome = compare_report(
            &host,
            DEFAULT_TIMEOUT,
            b"written",
            b"source",
            Expected {
                surfaced: 0,
                solids: 1,
                sheets: 0,
                single_body_regions: 1,
            },
            None,
            &model(),
            "check",
            &mut report,
        );
        assert!(
            matches!(outcome, Outcome::Differs(ref why) if why.contains("merged")),
            "{outcome:?}"
        );
        let geometry = &report.verification_checks()[0]["geometry"];
        for check in ["volume", "surface_area", "bounding_box", "centroid"] {
            assert_eq!(status(geometry, check), "pass", "{check}");
        }
        assert_eq!(status(geometry, "merged_faces"), "fail");
        assert_eq!(status(geometry, "merged_edges"), "differs");
    }

    #[test]
    fn faces_reject_but_split_edges_are_informational_and_missing_counts_are_unchecked() {
        for field in ["faces", "edges"] {
            let mut written = cube();
            written["bodies"][0][field] = json!(99);
            let geometry = compare(written);
            let expected = if field == "faces" { "fail" } else { "differs" };
            assert_eq!(status(&geometry, &format!("merged_{field}")), expected);
            assert_eq!(failed(&geometry), field == "faces");
        }
        let mut written = cube();
        for field in ["faces", "edges"] {
            written["bodies"][0].as_object_mut().unwrap().remove(field);
        }
        let geometry = compare(written);
        for check in ["merged_faces", "merged_edges"] {
            assert_eq!(status(&geometry, check), "not_checked");
        }
        assert!(!failed(&geometry));
    }

    #[test]
    fn mirror_and_full_turn_edge_splits_preserve_matching_face_evidence() {
        let mut source = cube();
        source["bodies"][0]["edges"] = json!(27);
        source["bodies"][0]["face_types"] = json!({"plane":4,"cylinder":2});
        let mut written = source.clone();
        written["bodies"][0]["edges"] = json!(18);
        let geometry = measurements(&parse(&source).unwrap(), &parse(&written).unwrap());
        assert_eq!(status(&geometry, "merged_faces"), "pass");
        assert_eq!(status(&geometry, "analytic_faces"), "pass");
        assert_eq!(status(&geometry, "merged_edges"), "differs");
        assert!(!failed(&geometry));
        // Edge evidence cannot substitute for unavailable face evidence.
        for body in [&mut source, &mut written] {
            body["bodies"][0].as_object_mut().unwrap().remove("faces");
            body["bodies"][0]
                .as_object_mut()
                .unwrap()
                .remove("face_types");
        }
        let geometry = measurements(&parse(&source).unwrap(), &parse(&written).unwrap());
        assert_eq!(status(&geometry, "merged_faces"), "not_checked");
        assert_eq!(status(&geometry, "analytic_faces"), "not_checked");
        assert!(!failed(&geometry));
    }

    /// A 30 x 20 x 8 mm block whose top face is split in two. The import merges the two pieces
    /// in its top-level counts; the replayed split keeps them apart.
    fn split_block(replayed: bool) -> Value {
        let (faces, edges) = if replayed { (7, 15) } else { (6, 12) };
        json!({"bodies":[{"volume_mm3":4800.0,"area_mm2":2000.0,
            "bbox":{"min":[0,0,0],"max":[30,20,8]},
            "center_of_mass":[15,10,4],"closed":true,
            "faces":faces,"edges":edges,"face_types":{"plane":faces},
            "kernel":{"faces":7,"edges":15,"shells":1}}],"timeline":[]})
    }

    fn compare_split(written: Value, design: &Value) -> (Outcome, Value) {
        let mut model = model();
        model.ir.design.parameters.clear();
        let host = Regions {
            source: split_block(false),
            written,
        };
        let mut report = Report::default();
        let outcome = compare_report(
            &host,
            DEFAULT_TIMEOUT,
            &serde_json::to_vec(design).unwrap(),
            b"source",
            Expected {
                solids: 1,
                ..Expected::default()
            },
            None,
            &model,
            "check",
            &mut report,
        );
        (outcome, report.verification_checks()[0]["geometry"].clone())
    }

    #[test]
    fn a_live_face_split_keeps_its_pieces_apart() {
        let design = json!({"features":[{"type":"split_face","suppressed":false}]});
        let (outcome, geometry) = compare_split(split_block(true), &design);
        assert_eq!(outcome, Outcome::Matches, "{geometry}");
        for check in ["merged_faces", "analytic_faces"] {
            assert_eq!(status(&geometry, check), "pass");
            assert_eq!(
                geometry["bodies"][0]["checks"][check]["split_face_pieces"],
                1
            );
            assert_eq!(
                geometry["bodies"][0]["checks"][check]["note"],
                SPLIT_LINE_NOTE
            );
        }
        assert_eq!(geometry["bodies"][0]["checks"]["merged_faces"]["source"], 6);
    }

    #[test]
    fn merged_faces_still_fail_without_a_live_face_split() {
        for design in [
            json!({"features":[{"type":"extrude","suppressed":false}]}),
            json!({"features":[{"type":"split_face","suppressed":true}]}),
            json!([]),
        ] {
            let (outcome, geometry) = compare_split(split_block(true), &design);
            assert!(matches!(outcome, Outcome::Differs(_)), "{outcome:?}");
            assert_eq!(status(&geometry, "merged_faces"), "fail");
        }
    }

    #[test]
    fn a_face_split_does_not_hide_other_topology_changes() {
        let design = json!({"features":[{"type":"split_face","suppressed":false}]});
        for (pointer, value) in [
            ("/kernel/faces", json!(8)),
            ("/kernel/edges", json!(16)),
            ("/kernel/shells", json!(2)),
            ("/faces", json!(5)),
            ("/faces", json!(8)),
            ("/face_types", json!({"plane":6,"cylinder":2})),
        ] {
            let mut written = split_block(true);
            *written["bodies"][0].pointer_mut(pointer).unwrap() = value;
            let (outcome, geometry) = compare_split(written, &design);
            assert!(
                matches!(outcome, Outcome::Differs(_)),
                "{pointer}: {geometry}"
            );
        }
        // Measurements that moved fail by themselves.
        let mut written = split_block(true);
        written["bodies"][0]["volume_mm3"] = json!(2400.0);
        assert!(matches!(
            compare_split(written, &design).0,
            Outcome::Differs(_)
        ));
    }

    #[test]
    fn source_splines_can_replay_as_analytic_faces() {
        for kind in ["plane", "cylinder"] {
            let mut source = cube();
            source["bodies"][0]["face_types"] = json!({"plane":2,"other":4});
            let mut written = source.clone();
            written["bodies"][0]["face_types"] = json!({"plane":2, kind:4});
            if kind == "plane" {
                written["bodies"][0]["face_types"] = json!({"plane":6});
            }
            let geometry = measurements(&parse(&source).unwrap(), &parse(&written).unwrap());
            assert_eq!(status(&geometry, "analytic_faces"), "pass");
            assert!(!failed(&geometry));
            // Recognition is directional: an analytic source still requires equality.
            let geometry = measurements(&parse(&written).unwrap(), &parse(&source).unwrap());
            assert_eq!(status(&geometry, "analytic_faces"), "fail");
        }
    }

    #[test]
    fn freeform_splits_do_not_hide_missing_analytic_hole_faces() {
        let mut source = cube();
        source["bodies"][0]["face_types"] = json!({"plane":2,"cylinder":2,"other":4});
        source["bodies"][0]["faces"] = json!(8);
        source["bodies"][0]["edges"] = json!(20);
        let mut written = source.clone();
        written["bodies"][0]["faces"] = json!(5);
        written["bodies"][0]["edges"] = json!(9);
        written["bodies"][0]["face_types"]["other"] = json!(1);
        let compare_pair =
            |written: &Value| measurements(&parse(&source).unwrap(), &parse(written).unwrap());
        let geometry = compare_pair(&written);
        assert!(!failed(&geometry));
        for check in ["merged_faces", "merged_edges"] {
            assert_eq!(status(&geometry, check), "not_checked");
        }
        assert_eq!(status(&geometry, "analytic_faces"), "pass");
        written["bodies"][0]["face_types"]["cylinder"] = json!(0);
        let geometry = compare_pair(&written);
        assert_eq!(status(&geometry, "analytic_faces"), "fail");
        assert!(failed(&geometry));
    }

    /// Fixed evaluations of the original and the rebuild, with no parameters.
    #[derive(Debug)]
    struct Regions {
        source: Value,
        written: Value,
    }
    impl SolidCraftEvaluator for Regions {
        fn evaluate(&self, _: &[u8], _: Duration, label: &str) -> Result<Value, String> {
            Ok(if label == "original" {
                &self.source
            } else {
                &self.written
            }
            .clone())
        }
        fn run(&self, _: &[u8], _: &[Value], _: Duration, _: &str) -> Result<Vec<Value>, String> {
            Err("This comparison has no parameters".to_owned())
        }
    }

    #[test]
    fn multi_region_final_comparison_rejects_a_small_missing_hole() {
        let mut first = cube()["bodies"][0].clone();
        first["faces"] = json!(6);
        first["edges"] = json!(12);
        first["face_types"] = json!({"plane":6});
        let mut second = first.clone();
        second["bbox"] = json!({"min":[30,0,0],"max":[40,10,10]});
        second["center_of_mass"] = json!([35, 5, 5]);
        let mut joined = first.clone();
        joined["volume_mm3"] = json!(2000);
        joined["area_mm2"] = json!(1200);
        joined["bbox"] = json!({"min":[0,0,0],"max":[40,10,10]});
        joined["center_of_mass"] = json!([20, 5, 5]);
        joined["faces"] = json!(12);
        joined["edges"] = json!(24);
        joined["face_types"] = json!({"plane":12});
        let mut model = model();
        model.ir.design.parameters.clear();
        for missing_hole in [false, true] {
            let mut drilled = second.clone();
            if missing_hole {
                drilled["volume_mm3"] = json!(999.9);
                drilled["area_mm2"] = json!(600.1);
                drilled["faces"] = json!(7);
                drilled["face_types"]["cylinder"] = json!(1);
            }
            let host = Regions {
                source: json!({"bodies":[first,drilled]}),
                written: json!({"bodies":[joined]}),
            };
            let mut report = Report::default();
            let outcome = compare_report(
                &host,
                DEFAULT_TIMEOUT,
                b"written",
                b"source",
                Expected {
                    solids: 1,
                    single_body_regions: 2,
                    ..Expected::default()
                },
                None,
                &model,
                "check",
                &mut report,
            );
            if missing_hole {
                assert!(
                    matches!(&outcome, Outcome::Differs(why) if why.contains("faces")),
                    "{outcome:?}"
                );
            } else {
                assert_eq!(outcome, Outcome::Matches);
            }
            let geometry = &report.verification_checks()[0]["geometry"];
            for check in ["volume", "surface_area", "bounding_box", "centroid"] {
                assert_eq!(status(geometry, check), "pass", "{geometry}");
            }
            for check in ["merged_faces", "analytic_faces"] {
                assert_eq!(
                    status(geometry, check),
                    if missing_hole { "fail" } else { "pass" }
                );
            }
        }
    }

    #[test]
    fn unmeasured_bodies_pair_with_each_other_in_the_final_comparison() {
        let mut model = model();
        model.ir.design.parameters.clear();
        let first = cube()["bodies"][0].clone();
        let mut second = first.clone();
        second["bbox"] = json!({"min":[100,0,0],"max":[110,10,10]});
        second["center_of_mass"] = json!([105, 5, 5]);
        let lost = json!({"name":"Shell","error":"nonpositive mass or volume"});
        for (written, verified) in [
            (json!([first, second, lost]), true),
            (json!([first, second, first]), false),
        ] {
            let host = Regions {
                source: json!({"bodies":[lost, first, second]}),
                written: json!({"bodies":written}),
            };
            let outcome = compare_report(
                &host,
                DEFAULT_TIMEOUT,
                b"written",
                b"source",
                Expected {
                    solids: 2,
                    sheets: 1,
                    ..Expected::default()
                },
                None,
                &model,
                "check",
                &mut Report::default(),
            );
            if verified {
                assert_eq!(outcome, Outcome::Matches);
            } else {
                assert!(matches!(outcome, Outcome::Unverified(_)), "{outcome:?}");
            }
        }
    }

    #[test]
    fn an_unmeasured_body_never_takes_the_evidence_of_an_open_sheet() {
        let mut model = model();
        model.ir.design.parameters.clear();
        // Neither has a volume, so only the error tells them apart.
        let sheet = json!({"name":"Sheet","closed":false,"volume_mm3":null,"area_mm2":100.0,
            "bbox":{"min":[0,0,0],"max":[10,10,0]}});
        let lost = json!({"name":"Shell","error":"nonpositive mass or volume"});
        let host = Regions {
            source: json!({"bodies":[lost, sheet]}),
            written: json!({"bodies":[sheet, lost]}),
        };
        let mut report = Report::default();
        let outcome = compare_report(
            &host,
            DEFAULT_TIMEOUT,
            b"written",
            b"source",
            Expected {
                sheets: 2,
                ..Expected::default()
            },
            None,
            &model,
            "check",
            &mut report,
        );
        assert_eq!(outcome, Outcome::Matches);
        let geometry = &report.verification_checks()[0]["geometry"];
        for (source, written) in [(0, 1), (1, 0)] {
            assert_eq!(geometry["bodies"][source]["source_index"], source);
            assert_eq!(
                geometry["bodies"][source]["written_index"], written,
                "{geometry}"
            );
        }
    }

    #[test]
    fn the_final_comparison_cannot_confirm_a_solid_solidcraft_cannot_measure() {
        let mut model = model();
        model.ir.design.parameters.clear();
        let host = Regions {
            source: json!({"bodies":[cube()["bodies"][0]]}),
            written: json!({"bodies":[{"name":"Body","error":"nonpositive mass or volume"}]}),
        };
        let outcome = compare_report(
            &host,
            DEFAULT_TIMEOUT,
            b"written",
            b"source",
            Expected {
                solids: 1,
                ..Expected::default()
            },
            None,
            &model,
            "check",
            &mut Report::default(),
        );
        assert!(
            matches!(&outcome, Outcome::Unverified(why) if why.starts_with("No comparable volume")),
            "{outcome:?}"
        );
    }

    #[test]
    fn final_comparison_records_evidence_and_downgrades_failed_checks() {
        for (parameter, closure, volume, differs) in [
            (10.0, true, 1000.0, false),
            (11.0, true, 1000.0, true),
            (10.0, false, 1000.0, true),
            (10.0, true, 8000.0, true),
        ] {
            let mut written = cube();
            written["bodies"][0]["closed"] = json!(closure);
            written["bodies"][0]["volume_mm3"] = json!(volume);
            let host = Host { written, parameter };
            let mut report = Report::default();
            let outcome = compare_report(
                &host,
                DEFAULT_TIMEOUT,
                b"written",
                b"source",
                Expected {
                    solids: 1,
                    sheets: 0,
                    ..Expected::default()
                },
                None,
                &model(),
                "check",
                &mut report,
            );
            assert_eq!(matches!(outcome, Outcome::Differs(_)), differs);
            assert_eq!(report.verification_checks().len(), 1);
        }
    }
    #[test]
    fn missing_open_body_volume_preserves_replay_and_checks_closure() {
        let mut written = cube();
        written["bodies"][0]["closed"] = json!(false);
        written["bodies"][0]
            .as_object_mut()
            .unwrap()
            .remove("volume_mm3");
        let host = Host {
            written,
            parameter: 10.0,
        };
        assert!(matches!(
            replay(&host, DEFAULT_TIMEOUT, b"prefix").0,
            Outcome::Matches
        ));
        let mut report = Report::default();
        let outcome = compare_report(
            &host,
            DEFAULT_TIMEOUT,
            b"written",
            b"source",
            Expected {
                solids: 1,
                sheets: 0,
                ..Expected::default()
            },
            None,
            &model(),
            "check",
            &mut report,
        );
        assert!(
            matches!(&outcome, Outcome::Differs(reason) if reason.contains("closed shell") && !reason.contains("volume"))
        );
        assert_eq!(
            status(&report.verification_checks()[0]["geometry"], "closed_shell"),
            "fail"
        );
    }

    #[test]
    fn successful_parameter_checks_do_not_upgrade_an_unavailable_geometry_check() {
        #[derive(Debug)]
        struct Unavailable;
        impl SolidCraftEvaluator for Unavailable {
            fn evaluate(&self, _: &[u8], _: Duration, _: &str) -> Result<Value, String> {
                Err("Evaluation timed out".to_owned())
            }
            fn run(
                &self,
                _: &[u8],
                _: &[Value],
                _: Duration,
                _: &str,
            ) -> Result<Vec<Value>, String> {
                Ok(vec![
                    json!({"parameters":[{"name":"depth","unit":"mm","value":10}]}),
                ])
            }
        }
        let mut report = Report::default();
        let outcome = compare_report(
            &Unavailable,
            DEFAULT_TIMEOUT,
            b"written",
            b"source",
            Expected {
                solids: 1,
                sheets: 0,
                ..Expected::default()
            },
            None,
            &model(),
            "check",
            &mut report,
        );
        assert!(matches!(outcome, Outcome::Unverified(_)));
        assert_eq!(
            report.verification_checks()[0]["geometry"]["checks"]["volume"]["status"],
            "not_checked"
        );
        assert_eq!(
            report.verification_checks()[0]["parameters"][0]["check"]["status"],
            "pass"
        );
        assert!(report.verification_checks()[0]["geometry"]["checks"]
            .get("parameters")
            .is_none());
    }

    #[cfg(not(target_family = "wasm"))]
    #[test]
    fn native_replay_rejects_two_small_missing_holes() {
        let Ok(path) = find_cli(&Verification::Auto) else {
            eprintln!("No evaluator available for native comparison");
            return;
        };
        let evaluator = crate::CliEvaluator::new(path);
        let box_command = json!({"command":"solid.box", "params":{
            "length":400,"width":200,"height":5,"body_name":"Plate"}});
        let replay = serde_json::to_vec(&json!([box_command])).unwrap();
        let source = serde_json::to_vec(&json!([
            box_command,
            {"command":"solid.cylinder","params":{"radius":2,"height":7,
                "base":[100,100,-1],"operation":"cut","targets":["Plate"]}},
            {"command":"solid.cylinder","params":{"radius":2,"height":7,
                "base":[300,100,-1],"operation":"cut","targets":["Plate"]}}
        ]))
        .unwrap();
        let mut report = Report::default();
        let outcome = compare_report(
            &evaluator,
            DEFAULT_TIMEOUT,
            &replay,
            &source,
            Expected {
                surfaced: 0,
                solids: 1,
                sheets: 0,
                single_body_regions: 1,
            },
            None,
            &model(),
            "check",
            &mut report,
        );
        assert!(
            matches!(outcome, Outcome::Differs(ref why) if why.contains("merged") || why.contains("analytic faces")),
            "{outcome:?}"
        );
        let geometry = &report.verification_checks()[0]["geometry"];
        for check in ["volume", "surface_area", "bounding_box", "centroid"] {
            assert_eq!(status(geometry, check), "pass", "{check}");
        }
        assert_eq!(status(geometry, "merged_faces"), "fail");
        assert_eq!(status(geometry, "merged_edges"), "differs");
    }

    #[cfg(not(target_family = "wasm"))]
    #[test]
    fn native_replay_checks_written_designs_and_wrong_parameters() {
        let Ok(path) = find_cli(&Verification::Auto) else {
            eprintln!("No evaluator available for native comparison");
            return;
        };
        let evaluator = crate::CliEvaluator::new(path);
        let script = |scale: f64, depth: f64| {
            serde_json::to_vec(&json!([
            {"command":"parameters.add","params":{"name":"depth","expression":format!("{depth} mm")}},
            {"command":"solid.box","params":{"length":10.0*scale,"width":10.0*scale,"height":10.0*scale}}
        ])).unwrap()
        };
        let mut source = Vec::new();
        crate::SolidCraftWriter::new()
            .verification(Verification::Off)
            .write(&model(), &mut source, &mut Report::default())
            .unwrap();
        let mut open: Vec<Value> = serde_json::from_slice(&script(1.0, 10.0)).unwrap();
        open.push(json!({"command":"face.delete","params":{"body":"Body1","faces":[[5,5,10]],"heal":false}}));
        let mut report = Report::default();
        let outcome = compare_report(
            &evaluator,
            DEFAULT_TIMEOUT,
            &serde_json::to_vec(&open).unwrap(),
            &source,
            Expected {
                solids: 1,
                sheets: 0,
                ..Expected::default()
            },
            None,
            &model(),
            "check",
            &mut report,
        );
        assert!(matches!(outcome, Outcome::Differs(_)), "{outcome:?}");
        assert_eq!(
            status(&report.verification_checks()[0]["geometry"], "faces"),
            "differs"
        );
        let geometry = &report.verification_checks()[0]["geometry"];
        assert_eq!(status(geometry, "surface_area"), "fail");
        let closure = &geometry["bodies"][0]["checks"]["closed_shell"];
        // Older evaluators expose no closure measurement. Keep that evidence
        // explicitly unchecked; the measured area still rejects this open box.
        if closure.get("source").is_some() {
            assert_eq!(closure["status"], "fail");
        } else {
            assert_eq!(closure["status"], "not_checked");
            assert_eq!(closure["reason"], "Source or replay closure is unavailable");
        }
        for (scale, depth, differs, check) in [
            (1.0, 10.0, false, "volume"),
            (2.0, 10.0, true, "volume"),
            (1.0, 11.0, true, "parameters"),
        ] {
            let mut report = Report::default();
            let outcome = compare_report(
                &evaluator,
                DEFAULT_TIMEOUT,
                &script(scale, depth),
                &source,
                Expected {
                    solids: 1,
                    sheets: 0,
                    ..Expected::default()
                },
                None,
                &model(),
                "check",
                &mut report,
            );
            assert_eq!(
                matches!(outcome, Outcome::Differs(_)),
                differs,
                "{outcome:?}"
            );
            let evidence = &report.verification_checks()[0];
            let status = if check == "parameters" {
                &evidence["parameters"][0]["check"]["status"]
            } else {
                &evidence["geometry"]["bodies"][0]["checks"][check]["status"]
            };
            assert_eq!(status, if differs { "fail" } else { "pass" });
        }
    }
}
