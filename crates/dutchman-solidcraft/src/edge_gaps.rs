//! Edges that lie off their faces, as SolidCraft measures them when it reads a STEP import.
//!
//! The design opens with every face, but a body whose edges leave its faces has surfaces that
//! may be wrong there. Only SolidCraft's measured distance counts; the fit tolerance a source
//! reader states is never used.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{Cursor, Read};
use std::time::Duration;

use dutchman_core::{time::Instant, EdgeGap, Report, Severity, Stage};
use serde_json::Value;

use crate::tolerances::{EDGE_GAP_NOTE_MM, EDGE_GAP_PARTIAL_DIAGONAL, EDGE_GAP_PARTIAL_MM};
use crate::{SolidCraftEvaluator, GEOMETRY};

const COUNT: &str = " edges lie off their faces' surfaces by more than ";
const GAP: &str = " mm: their tolerances are the gaps they have (up to ";
const END: &str = " mm)";

/// One body's line.
#[derive(Clone, Debug, PartialEq)]
struct Found {
    name: String,
    edges: u64,
    largest_mm: f64,
}

/// A positive, finite number written as digits, with or without an exponent.
fn number(text: &str) -> Option<f64> {
    if !text.starts_with(|c: char| c.is_ascii_digit())
        || !text
            .chars()
            .all(|c| c.is_ascii_digit() || matches!(c, '.' | 'e' | '-' | '+'))
    {
        return None;
    }
    text.parse()
        .ok()
        .filter(|v: &f64| v.is_finite() && *v > 0.0)
}

/// What follows the opening quote of the last solid that `head`, the start of a warning,
/// begins a note about. A note starts the warning or follows "; ".
pub(crate) fn solid_label(head: &str) -> Option<&str> {
    const LABEL: &str = "solid '";
    let start = head
        .match_indices(LABEL)
        .map(|(start, _)| start)
        .filter(|start| {
            head.get(..*start)
                .is_some_and(|before| before.is_empty() || before.ends_with("; "))
        })
        .last()?;
    head.get(start.checked_add(LABEL.len())?..)
}

/// The gaps `warning` states. It may name several solids, and other notes about a solid may
/// stand before or after its gap.
fn parse(warning: &str) -> Vec<Found> {
    warning
        .match_indices(COUNT)
        .filter_map(|(at, _)| {
            let before = warning.get(..at)?;
            let digits = before.trim_end_matches(|c: char| c.is_ascii_digit()).len();
            let (head, count) = before.split_at_checked(digits)?;
            let (name, _) = solid_label(head)?.split_once("': ")?;
            let (tolerance, rest) = warning.get(at + COUNT.len()..)?.split_once(GAP)?;
            number(tolerance)?;
            let (gap, _) = rest.split_once(END)?;
            Some(Found {
                name: name.to_owned(),
                edges: count.parse().ok()?,
                largest_mm: number(gap)?,
            })
        })
        .collect()
}

/// Whether SolidCraft left lines out of `warning`: it ends "(+N more)".
fn truncated(warning: &str) -> bool {
    warning
        .strip_suffix(" more)")
        .and_then(|rest| rest.rsplit_once(" (+"))
        .is_some_and(|(_, count)| !count.is_empty() && count.chars().all(|c| c.is_ascii_digit()))
}

/// Each body's box diagonal in millimeters, the largest where several share a name.
fn diagonals(result: &Value) -> BTreeMap<String, f64> {
    let mut found = BTreeMap::new();
    for body in result
        .get("bodies")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let corner = |end: &str, axis: usize| {
            body.pointer(&format!("/bbox/{end}/{axis}"))
                .and_then(Value::as_f64)
        };
        let Some(squares) = (0..3)
            .map(|axis| Some((corner("max", axis)? - corner("min", axis)?).powi(2)))
            .sum::<Option<f64>>()
        else {
            continue;
        };
        let name = body.get("name").and_then(Value::as_str).unwrap_or("");
        let diagonal = found.entry(name.to_owned()).or_insert(0.0_f64);
        *diagonal = diagonal.max(squares.sqrt());
    }
    found
}

/// One entry per body name with a gap worth saying, largest first. A name no body has is
/// judged against the largest body, so doubt never makes a part partial.
fn judge(found: Vec<Found>, diagonals: &BTreeMap<String, f64>) -> Vec<EdgeGap> {
    let largest_body = diagonals.values().copied().reduce(f64::max);
    let mut by_name: BTreeMap<String, Found> = BTreeMap::new();
    for line in found {
        match by_name.get(&line.name) {
            Some(known) if known.largest_mm >= line.largest_mm => {}
            _ => {
                by_name.insert(line.name.clone(), line);
            }
        }
    }
    let mut gaps: Vec<EdgeGap> = by_name
        .into_values()
        .filter(|line| line.largest_mm >= EDGE_GAP_NOTE_MM)
        .map(|line| {
            let diagonal = diagonals.get(&line.name).copied().or(largest_body);
            EdgeGap {
                needs_a_look: line.largest_mm > EDGE_GAP_PARTIAL_MM
                    && diagonal.is_some_and(|d| line.largest_mm > d * EDGE_GAP_PARTIAL_DIAGONAL),
                name: line.name,
                edges: line.edges,
                largest_mm: line.largest_mm,
            }
        })
        .collect();
    gaps.sort_by(|a, b| b.largest_mm.total_cmp(&a.largest_mm));
    gaps
}

/// The STEP payloads of the import features with these ids.
fn step_blobs(design: &[u8], features: &BTreeSet<u64>) -> Option<Vec<Vec<u8>>> {
    let mut archive = zip::ZipArchive::new(Cursor::new(design)).ok()?;
    let doc: Value = serde_json::from_reader(archive.by_name("document.json").ok()?).ok()?;
    let names: BTreeSet<&str> = doc
        .get("features")?
        .as_array()?
        .iter()
        .filter(|feature| {
            feature
                .get("id")
                .and_then(Value::as_u64)
                .is_some_and(|id| features.contains(&id))
        })
        .filter_map(|feature| feature.get("step_blob")?.as_str())
        .collect();
    let blobs = names
        .into_iter()
        .map(|name| {
            let mut bytes = Vec::new();
            archive
                .by_name(name)
                .ok()?
                .take(crate::step::MAX_STEP_BYTES as u64)
                .read_to_end(&mut bytes)
                .ok()?;
            Some(bytes)
        })
        .collect();
    blobs
}

/// Records what `result`, SolidCraft's evaluation of the finished `design`, says of edges off
/// their faces. Where a feature kept only its first warnings, its STEP import is read again
/// for the full list, within `budget`.
pub(crate) fn record(
    result: &Value,
    design: &[u8],
    cli: &(impl SolidCraftEvaluator + ?Sized),
    budget: Duration,
    report: &mut Report,
) {
    let mut found = Vec::new();
    let mut cut = BTreeSet::new();
    for row in result
        .get("timeline")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let off = |key: &str| row.get(key).and_then(Value::as_bool) == Some(true);
        let Some(warning) = row.get("warning").and_then(Value::as_str) else {
            continue;
        };
        if off("suppressed") || off("rolled_back") {
            continue;
        }
        found.extend(parse(warning));
        if truncated(warning) {
            cut.extend(row.get("id").and_then(Value::as_u64));
        }
    }
    if !cut.is_empty() {
        let started = Instant::now();
        let mut stopped = false;
        for step in step_blobs(design, &cut).unwrap_or_default() {
            let remaining = budget.saturating_sub(started.elapsed());
            if remaining.is_zero() {
                stopped = true;
                break;
            }
            let warnings = cli.import_warnings(&step, remaining, "edge-gaps");
            stopped |= warnings.is_none() && started.elapsed() >= budget;
            for warning in warnings.unwrap_or_default() {
                found.extend(parse(&warning));
            }
        }
        if stopped {
            report.push_coded_at(
                Stage::SolidCraft,
                Severity::Info,
                GEOMETRY,
                crate::evaluator::OUT_OF_TIME,
                format!(
                    "not every edge off its faces is listed: {}",
                    crate::evaluator::ran_out(started.elapsed())
                ),
            );
        }
    }
    let gaps = judge(found, &diagonals(result));
    for gap in gaps.iter().filter(|gap| !gap.needs_a_look) {
        report.push_coded_at(
            Stage::SolidCraft,
            Severity::Info,
            GEOMETRY,
            "geometry/edges-off-faces",
            gap.message(),
        );
    }
    report.record_edge_gaps(gaps);
}

#[cfg(test)]
#[path = "edge_gaps_tests.rs"]
mod tests;
