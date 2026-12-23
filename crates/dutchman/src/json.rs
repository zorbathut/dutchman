//! The machine-readable reports `--json` prints. Their field names are stable: fields are
//! added, never renamed or removed. See `docs/json.md`.

use std::collections::BTreeMap;
use std::path::Path;

use dutchman_core::{
    Check, Completeness, Error, FeatureStatus, Format, Mode, Outcome, Report, Severity, Stage,
};
use serde_json::{json, Map, Value};

/// The schema of `dutchman convert --json`.
pub const CONVERT: &str = "dutchman.convert/1";

/// The schema of `dutchman inspect --json`.
pub const INSPECT: &str = "dutchman.inspect/1";

/// The schema of `dutchman contents --json`.
pub const CONTENTS: &str = "dutchman.contents/1";

/// The schema of the bounded advisory scan.
pub const PREFLIGHT: &str = "dutchman.preflight/1";

/// The schema of `dutchman diagnose`'s report.
pub const DIAGNOSE: &str = "dutchman.diagnose/1";

/// The schema of `dutchman diagnose --narrow`'s result.
pub const NARROW: &str = "dutchman.narrow/1";

/// The schema of `dutchman diagnose --same-failure`'s result.
pub const SAME_FAILURE: &str = "dutchman.same-failure/1";

/// The schema of `dutchman diagnose --make-report`'s result.
pub const MADE_REPORT: &str = "dutchman.made-report/1";

/// The schema of an anonymous, bounded part/history trial.
pub const PART_TRIAL: &str = "dutchman.part-trial/1";

/// The schema of report consent previews and sending receipts.
pub const REPORT_SEND: &str = "dutchman.report-send/1";

/// The schema of a minimum-reproduction kit.
pub const REPRO: &str = "dutchman.repro/1";

/// The schema of `dutchman investigate`'s result.
pub const INVESTIGATE: &str = "dutchman.investigate/1";

/// Machine-readable build and capability discovery.
pub fn version() -> Value {
    json!({"version": crate::BUILD_VERSION, "commit": crate::identity::commit(),
        "report_schemas": [CONVERT, INSPECT, CONTENTS, PREFLIGHT, DIAGNOSE, NARROW, SAME_FAILURE, MADE_REPORT, PART_TRIAL, REPORT_SEND, REPRO, INVESTIGATE, crate::formats::SCHEMA, crate::batch::SCHEMA, crate::onshape::SCHEMA, "dutchman.progress/1"],
        "formats": crate::formats::json().get("formats").cloned().unwrap_or(Value::Null)})
}

/// Shareable reproduction facts; callers supply only allowlisted failure facts and fixed
/// anonymous narrowing categories, never a model, private key or raw conversion report.
pub(crate) fn repro_anonymous(
    input: &Path,
    failure: &Value,
    narrowing: Value,
    kinds: &Value,
) -> Value {
    let size_class = std::fs::metadata(input).ok().map(|m| match m.len() {
        0..=1_048_575 => "under_1_mib",
        1_048_576..=16_777_215 => "1_to_16_mib",
        16_777_216..=268_435_455 => "16_to_256_mib",
        _ => "256_mib_or_more",
    });
    json!({"schema": REPRO, "versions": {"dutchman": crate::BUILD_VERSION, "cadmpeg": crate::anon::CADMPEG_VERSION},
        "input": {"format": Format::from_path(input).map(|f| f.id()), "size_class": size_class},
        "status": if failure.is_null() { "no_failure_to_reproduce" } else { "failure" },
        "failure": failure, "narrowing": narrowing, "retained_unit_kinds": kinds})
}

/// The input file as the reports describe it.
pub fn input(path: &Path) -> Value {
    if crate::tool_library::is_library(path) {
        return crate::tool_library::input(path);
    }
    let format = Format::from_path(path);
    json!({
        "path": path.display().to_string(),
        "format": format.map(Format::id),
        "format_name": format.map(Format::name),
        "program": format.map(Format::family),
        "extension": Format::source_extension(path),
        "words": format.map(Format::words),
    })
}

/// A conversion's input capability, before its result.
pub fn status_line(report: &Value) -> Option<String> {
    let input = report.get("input")?;
    if crate::tool_library::is_report(report) {
        return Some(crate::tool_library::status_text(
            input.get("extension")?.as_str()?,
        ));
    }
    Some(format!(
        "{} .{}: {}",
        input.get("program")?.as_str()?,
        input.get("extension")?.as_str()?,
        input.get("words")?.as_str()?
    ))
}

pub const FIXTURES_URL: &str = "https://dutchmancad.xyz/fixtures/";
pub const DISCORD_URL: &str = "https://discord.gg/yTcseBEdeu";

/// One invitation for the programs whose inputs need more coverage.
pub fn fixtures_pitch<'a>(reports: impl IntoIterator<Item = &'a Value>) -> Option<String> {
    let mut programs = std::collections::BTreeSet::new();
    for report in reports {
        let input = report.get("input");
        if input.and_then(|i| i.get("format")).and_then(Value::as_str) == Some(Format::Iges.id()) {
            continue;
        }
        if report.get("ok").and_then(Value::as_bool) == Some(false)
            || matches!(
                report
                    .pointer("/verification/status")
                    .and_then(Value::as_str),
                Some("flattened" | "partial")
            )
            || report
                .pointer("/history/mapped")
                .and_then(Value::as_u64)
                .zip(report.pointer("/history/total").and_then(Value::as_u64))
                // Features that need none are mapped too, so this says the same of `rebuilt`.
                .is_some_and(|(mapped, total)| mapped < total)
        {
            programs.insert(
                input
                    .and_then(|i| i.get("program"))
                    .and_then(Value::as_str)
                    .unwrap_or("CAD programs"),
            );
        }
    }
    if programs.is_empty() {
        return None;
    }
    // Onshape test files are no longer made from recipes: an Onshape user helps most with a
    // download of one of their own designs that converts badly.
    let onshape = programs.remove("Onshape");
    let mut pitch = String::new();
    if !programs.is_empty() {
        let programs = programs.into_iter().collect::<Vec<_>>().join(", ");
        pitch.push_str(&format!("Want to help Dutchman read {programs} better? If you have {programs}, you can make a few small test files from short recipes: {FIXTURES_URL} or type /volunteer in our Discord ({DISCORD_URL}). "));
    } else if onshape {
        pitch.push_str(&format!("Want to help Dutchman read Onshape better? Download one of your own Onshape designs that converts badly with the Dutchman app and send that file to Dutchy by DM in our Discord ({DISCORD_URL}). "));
    }
    if onshape && !pitch.starts_with("Want to help Dutchman read Onshape") {
        pitch.push_str("Using Onshape? Download one of your own Onshape designs that converts badly with the Dutchman app and send that file to Dutchy by DM. ");
    }
    pitch.push_str("Got a file that converts wrong? Please drop it in a DM to Dutchy in our Discord; a STEP export of the exact same design helps too, if you have one.");
    Some(pitch)
}

/// What "unverified" means for an editable history, said next to the word in the app: not a
/// quality warning, but what was and was not checked, and how to check it. This is the advice
/// when checking was turned off.
pub const UNVERIFIED_MEANING_APP: &str = "Unverified means this history was written without SolidCraft replaying it and comparing the result with the original shape. It is not a warning that the history is wrong. To check it, turn on \"Check feature history in SolidCraft\" and use Add matching STEP with a STEP export of the same design.";

/// [`UNVERIFIED_MEANING_APP`] as the command line says it.
pub const UNVERIFIED_MEANING_CLI: &str = "Unverified means this history was written without SolidCraft replaying it and comparing the result with the original shape. It is not a warning that the history is wrong. To check it, run again without --no-verify, with a STEP export of the same design beside the file.";

/// What the report says about SolidCraft checking: `Some(false)` when it was turned off.
fn checking_on(report: &Value) -> Option<bool> {
    report.get("verify").and_then(Value::as_bool)
}

/// The explanation to print next to an editable history that was not checked, when `report`
/// has one: a history kept whole or in part whose rebuild SolidCraft did not compare with the
/// original shape. The advice follows why: `--no-verify` is named only when the report says
/// checking was turned off; when it ran, the note says what was and was not compared.
pub fn unverified_history(report: &Value, command_line: bool) -> Option<String> {
    let status = report
        .pointer("/verification/status")
        .and_then(Value::as_str);
    let unchecked = match report.get("mode").and_then(Value::as_str) {
        // An assembly whose parts were not all checked reports a partial verification.
        Some("history") => matches!(status, None | Some("unverified" | "partial")),
        Some("partial_history") => matches!(status, Some("unverified" | "partial")),
        _ => false,
    };
    if !(unchecked && report.get("ok").and_then(Value::as_bool) == Some(true)) {
        return None;
    }
    // A rebuild script from a design with no finished shape: its reason already says that
    // nothing was compared, and no STEP file beside the input would change that.
    let not_compared = report
        .pointer("/verification/reason")
        .and_then(Value::as_str)
        .is_some_and(|reason| reason.contains(dutchman_freecad::NOT_COMPARED));
    if not_compared {
        return None;
    }
    let message = match (checking_on(report), command_line) {
        (Some(false), true) => UNVERIFIED_MEANING_CLI,
        (Some(false), false) => UNVERIFIED_MEANING_APP,
        (_, command_line) => {
            let replayed = report
                .pointer("/verification/reason")
                .and_then(Value::as_str)
                .is_some_and(|reason| reason.contains("retained features replay in SolidCraft"));
            return Some(if replayed {
                kept_features_note(report)
            } else {
                let help = if command_line {
                    "A STEP export of the same design beside the file gives the check an original shape to compare with."
                } else {
                    "Use Add matching STEP with a STEP export of the same design to give the check an original shape to compare with."
                };
                let ran = if checking_on(report) == Some(true) {
                    "SolidCraft checking was on, but it did not replay this history and compare the result with the original shape."
                } else {
                    "SolidCraft did not replay this history and compare the result with the original shape."
                };
                format!("{ran} It is not a warning that the history is wrong. {help}")
            });
        }
    };
    Some(message.to_owned())
}

/// What the check says about the kept features of a history that stops early, once SolidCraft
/// has replayed them. A replay without errors does not show that they match the original.
fn kept_features_note(report: &Value) -> String {
    const REST: &str = "The rest is the imported final shape, which is not affected.";
    let builds = report
        .pointer("/history/features")
        .and_then(Value::as_array)
        .is_some_and(|features| {
            features.iter().any(|feature| {
                feature.get("status").and_then(Value::as_str) == Some("mapped")
                    && !matches!(
                        feature.get("kind").and_then(Value::as_str),
                        Some("sketch" | "spatial_sketch")
                    )
            })
        });
    // Only the check itself knows that it compared them. In an assembly it says so for one part,
    // which proves nothing about the others.
    let one_part = report
        .pointer("/history/parts")
        .and_then(Value::as_array)
        .is_none_or(Vec::is_empty);
    let says = |text: &str| {
        one_part
            && report
                .pointer("/verification/reason")
                .and_then(Value::as_str)
                .is_some_and(|reason| reason.contains(text))
    };
    let compared = says("the bodies they make match the ones");
    let finished = says("the bodies they make match the original's finished bodies");
    let found = match report.pointer("/history/unchecked").and_then(Value::as_u64) {
        // A report from an older version, which did not record it.
        None => "This report does not say whether they match the original.".to_owned(),
        Some(0) if compared => {
            "The bodies they build match the ones the original stores at that point.".to_owned()
        }
        Some(0) if finished => {
            "The bodies they build match the original's finished bodies.".to_owned()
        }
        // Features re-applied to the final body, or a base feature: nothing was compared.
        Some(0) if builds => "They were not compared with the original.".to_owned(),
        Some(0) => "They are sketches, which build no shape to compare.".to_owned(),
        Some(1) => "The position and shape of 1 of them could not be confirmed against the \
                    original, so check it before you edit it."
            .to_owned(),
        Some(n) => format!(
            "The position and shape of {n} of them could not be confirmed against the original, \
             so check them before you edit them."
        ),
    };
    format!("SolidCraft replayed the features that were kept. {found} {REST}")
}

/// How a loss reads in the default view: its plain sentence (see `dutchman_core::PLAIN_NOTES`)
/// and whether the default view shows it at all. A loss the table does not cover keeps its
/// message and stays shown.
pub fn plain_view(loss: &Value) -> dutchman_core::PlainView {
    let field = |name: &str| loss.get(name).and_then(Value::as_str).unwrap_or("");
    let severity = match field("level") {
        "Dropped" => Severity::Dropped,
        "Degraded" => Severity::Degraded,
        _ => Severity::Info,
    };
    dutchman_core::plain_view(
        severity,
        loss.get("code").and_then(Value::as_str),
        field("subject"),
        field("message"),
    )
}

/// Whether the default view shows a loss: everything except notes that change nothing the
/// person sees.
pub fn is_shown(loss: &Value) -> bool {
    plain_view(loss).shown
        && !(loss.get("level").and_then(Value::as_str) == Some("Info")
            && loss.get("subject").and_then(Value::as_str) == Some("history")
            && loss
                .get("message")
                .and_then(Value::as_str)
                .is_some_and(|m| m.starts_with("flattened: ")))
}

/// Raw codes, decoder identities and implementation terminology belong in developer details.
/// Plain rewritten summaries remain visible; named bodies and features remain ordinary losses.
/// Named bodies and features deliberately stay in the main report.
pub fn developer_detail(loss: &Value) -> bool {
    let subject = loss.get("subject").and_then(Value::as_str).unwrap_or("");
    let subject = subject.rsplit(": ").next().unwrap_or(subject);
    if subject.contains('"') {
        return false;
    }
    let code = loss.get("code").and_then(Value::as_str).unwrap_or("");
    // A repaired edge is named by its number, and the person is told of it.
    if code == "edge.check-failed" {
        return false;
    }
    let message = loss
        .get("message")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_lowercase();
    if code.contains('/')
        || subject.contains('/')
        || message
            .split(|c: char| !c.is_alphanumeric() && c != '_')
            .any(|word| matches!(word, "delta_state" | "carrier"))
    {
        return true;
    }
    let numeric = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit());
    ["face ", "edge ", "vertex ", "entity ", "face#", "edge#"]
        .iter()
        .any(|prefix| subject.strip_prefix(prefix).is_some_and(numeric))
        || (subject.contains(":model:") && subject.contains('#') && !subject.contains(' '))
}

/// Stable priority for missing and open bodies; reasons remain attached to each note.
pub fn body_priority(loss: &Value) -> u8 {
    let subject = loss
        .get("subject")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_lowercase();
    let message = loss
        .get("message")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_lowercase();
    u8::from(
        !(subject.contains("body") || subject.contains("bodies"))
            || !(loss.get("level").and_then(Value::as_str) == Some("Dropped")
                || ["open", "missing", "not written", "left out"]
                    .iter()
                    .any(|s| message.contains(s))),
    )
}

pub fn developer_details(report: &Value) -> Vec<&Value> {
    report
        .get("losses")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|loss| developer_detail(loss))
        .collect()
}

/// A report's losses as the default text view lists them: all of them with `verbose`, else
/// without the notes that change nothing.
pub fn listed_losses(report: &Value, verbose: bool) -> Vec<Value> {
    let mut losses: Vec<Value> = report
        .get("losses")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|loss| {
            verbose || (is_shown(loss) && (!developer_detail(loss) || plain_view(loss).rewritten))
        })
        .cloned()
        .collect();
    losses.sort_by_key(body_priority);
    losses
}

/// One loss of a report as the text reports print it. With `verbose` it is the raw
/// `LEVEL: SUBJECT: MESSAGE`; otherwise a note the table covers leads with its plain sentence,
/// `LEVEL: SENTENCE`, and any other has its message cut to the first sentence. Also whether it
/// was cut.
pub fn loss_line(loss: &Value, verbose: bool) -> (String, bool) {
    let field = |name: &str| loss.get(name).and_then(Value::as_str).unwrap_or("");
    if !verbose {
        let view = plain_view(loss);
        if view.rewritten {
            return (format!("{}: {}", field("level"), view.summary), true);
        }
    }
    let (message, cut) = if verbose {
        (field("message").to_owned(), false)
    } else {
        first_sentence(field("message"))
    };
    (
        format!("{}: {}: {message}", field("level"), field("subject")),
        cut,
    )
}

/// How many repaired edges the default text view names before it gives the count of the rest.
const MAX_REPAIRED_EDGE_LINES: usize = 20;

/// Compact visible losses for stderr while retaining every entry in JSON and logs.
/// Appearance binding IDs identify individual faces, not different kinds of loss.
pub fn loss_lines(losses: &[Value], verbose: bool) -> Vec<(String, bool)> {
    if verbose {
        return losses.iter().map(|loss| loss_line(loss, true)).collect();
    }
    let mut groups: BTreeMap<(String, String, String), usize> = BTreeMap::new();
    let mut rows: Vec<(&Value, String, usize)> = Vec::new();
    for loss in losses
        .iter()
        .filter(|loss| is_shown(loss) && (!developer_detail(loss) || plain_view(loss).rewritten))
    {
        let field = |name| loss.get(name).and_then(Value::as_str).unwrap_or("");
        let message = field("message");
        let view = plain_view(loss);
        let view_rewritten = view.rewritten;
        let normalized = if view.rewritten {
            view.summary
        } else if field("subject").rsplit(": ").next() == Some("appearance") {
            message
                .strip_prefix("Appearance binding ")
                .and_then(|binding| binding.split_once(" is left out: "))
                .map(|(_, reason)| format!("appearance bindings left out: {reason}"))
                .unwrap_or_else(|| message.to_owned())
        } else {
            message.to_owned()
        };
        let subject = if view_rewritten { "" } else { field("subject") };
        let key = (
            field("level").to_owned(),
            subject.to_owned(),
            normalized.clone(),
        );
        if let Some(row) = groups.get(&key).and_then(|index| rows.get_mut(*index)) {
            row.2 += 1;
        } else {
            groups.insert(key, rows.len());
            rows.push((loss, normalized, 1));
        }
    }
    // Every repaired edge has its own row; past the first ones, their number says enough here.
    let repaired =
        |loss: &Value| loss.get("code").and_then(Value::as_str) == Some("edge.check-failed");
    let mut repaired_edges = 0_usize;
    rows.retain(|(loss, _, _)| {
        repaired_edges += usize::from(repaired(loss));
        !repaired(loss) || repaired_edges <= MAX_REPAIRED_EDGE_LINES
    });
    let more = repaired_edges.saturating_sub(MAX_REPAIRED_EDGE_LINES);
    let more = (more > 0).then(|| {
        let edges = if more == 1 { "edge was" } else { "edges were" };
        (
            format!("Degraded: {more} more {edges} repaired the same way; --json lists them all"),
            true,
        )
    });
    rows.into_iter()
        .map(|(loss, message, count)| {
            if count == 1 {
                loss_line(loss, false)
            } else if plain_view(loss).rewritten {
                let level = loss.get("level").and_then(Value::as_str).unwrap_or("");
                (format!("{level}: {message} ({count} notes)"), true)
            } else {
                let mut summary = loss.clone();
                if let Some(fields) = summary.as_object_mut() {
                    let counted = if message.starts_with("appearance bindings left out: ") {
                        format!("{count} {message}")
                    } else {
                        format!("{count} notes: {message}")
                    };
                    fields.insert("message".to_owned(), json!(counted));
                }
                let (line, _) = loss_line(&summary, false);
                (line, true)
            }
        })
        .chain(more)
        .collect()
}

/// The first sentence of `text`, marked with "…" when more followed; and whether it was cut.
/// A sentence ends at ". " before a capital letter, so "e.g. so" does not end one.
pub fn first_sentence(text: &str) -> (String, bool) {
    let bytes = text.as_bytes();
    let end = text.match_indices(". ").map(|(at, _)| at).find(|at| {
        bytes
            .get(at + 2)
            .is_some_and(|next| next.is_ascii_uppercase())
    });
    match end {
        Some(at) => (format!("{} …", text.get(..=at).unwrap_or(text)), true),
        None => (text.to_owned(), false),
    }
}

/// The losses of one component of a design: the design's own, or a part file's.
#[derive(Debug, PartialEq)]
pub struct Component<'a> {
    /// The part file's name; `None` for the design itself.
    pub file: Option<String>,
    /// How many losses it has at each level: Dropped, Degraded, Info.
    pub dropped: usize,
    pub degraded: usize,
    pub info: usize,
    /// Why its feature history was not written, when it was not.
    pub flattened: Option<String>,
    /// Its losses, in the order they occurred.
    pub losses: Vec<&'a Value>,
}

/// The extensions of the files a design's components are read from.
const COMPONENT_FILES: [&str; 6] = [".ipt", ".iam", ".f3d", ".f3z", ".sldprt", ".sldasm"];

/// The component a loss belongs to: the deepest part file its subject names
/// (`sub.iam: pin.ipt: …`), else the part file its message starts with
/// (`history: pin.ipt: flattened: …`), else the design itself.
fn component_of(loss: &Value) -> Option<String> {
    let field = |key: &str| loss.get(key).and_then(Value::as_str).unwrap_or("");
    let is_file = |segment: &str| {
        let lower = segment.to_lowercase();
        COMPONENT_FILES.iter().any(|ext| lower.ends_with(ext))
    };
    let subject = field("subject");
    subject
        .split(": ")
        .filter(|segment| is_file(segment))
        .last()
        .or_else(|| {
            field("message")
                .split(": ")
                .next()
                .filter(|segment| is_file(segment))
        })
        .map(str::to_owned)
}

/// A report's losses by component, every note: the design's own first, then the components
/// with the most that matters (Dropped, then Degraded), then by name.
pub fn components(report: &Value) -> Vec<Component<'_>> {
    components_of(report, true)
}

/// [`components`] without the notes the default view leaves out.
pub fn shown_components(report: &Value) -> Vec<Component<'_>> {
    components_of(report, false)
}

fn components_of(report: &Value, every_note: bool) -> Vec<Component<'_>> {
    let mut by_file: BTreeMap<Option<String>, Component<'_>> = BTreeMap::new();
    for loss in report
        .get("losses")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|loss| {
            every_note
                || (is_shown(loss) && (!developer_detail(loss) || plain_view(loss).rewritten))
        })
    {
        let file = component_of(loss);
        let component = by_file.entry(file.clone()).or_insert_with(|| Component {
            file,
            dropped: 0,
            degraded: 0,
            info: 0,
            flattened: None,
            losses: Vec::new(),
        });
        match loss.get("level").and_then(Value::as_str) {
            Some("Dropped") => component.dropped += 1,
            Some("Degraded") => component.degraded += 1,
            _ => component.info += 1,
        }
        let message = loss.get("message").and_then(Value::as_str).unwrap_or("");
        if component.flattened.is_none() {
            let flattened = match &component.file {
                Some(file) => message
                    .strip_prefix(file.as_str())
                    .and_then(|rest| rest.strip_prefix(": flattened: ")),
                None => message.strip_prefix("flattened: "),
            };
            if loss.get("subject").and_then(Value::as_str) == Some("history") {
                component.flattened = flattened.map(str::to_owned);
            }
        }
        component.losses.push(loss);
    }
    for component in by_file.values_mut() {
        component.losses.sort_by_key(|loss| body_priority(loss));
    }
    let mut out: Vec<Component<'_>> = by_file.into_values().collect();
    out.sort_by(|a, b| {
        a.file
            .is_some()
            .cmp(&b.file.is_some())
            .then_with(|| b.dropped.cmp(&a.dropped))
            .then_with(|| b.degraded.cmp(&a.degraded))
            .then_with(|| a.file.cmp(&b.file))
    });
    out
}

impl Component<'_> {
    /// Its counts in words: `history flattened (fillet is not mapped yet); 2 Dropped, 1
    /// Degraded`.
    pub fn summary(&self) -> String {
        let mut parts: Vec<String> = Vec::new();
        if let Some(reason) = &self.flattened {
            let (reason, _) = first_sentence(reason);
            parts.push(format!("history flattened ({reason})"));
        }
        let counts: Vec<String> = [
            (self.dropped, "Dropped"),
            (self.degraded, "Degraded"),
            (self.info, "Info"),
        ]
        .into_iter()
        .filter(|(n, _)| *n > 0)
        .map(|(n, level)| format!("{n} {level}"))
        .collect();
        if !counts.is_empty() {
            parts.push(counts.join(", "));
        }
        parts.join("; ")
    }
}

/// Up to this many losses are listed one by one; more are summarized by component.
pub const LISTED: usize = 12;

/// The components [`grouped_lines`] lists before saying how many more there are.
const COMPONENTS_SHOWN: usize = 15;

/// A report's losses in a few lines, by component: `the design: 2 Degraded`, then
/// `pin.ipt: history flattened (…); 1 Dropped`, most that matters first.
pub fn grouped_lines(report: &Value) -> Vec<String> {
    let components = shown_components(report);
    let total: usize = components.iter().map(|c| c.losses.len()).sum();
    let mut lines = vec![format!(
        "losses: {total} in {} component{}",
        components.len(),
        if components.len() == 1 { "" } else { "s" }
    )];
    for loss in listed_losses(report, false)
        .iter()
        .filter(|loss| body_priority(loss) == 0)
    {
        lines.push(format!("  {}", loss_line(loss, false).0));
    }
    for component in components.iter().take(COMPONENTS_SHOWN) {
        let name = component.file.as_deref().unwrap_or("the design");
        lines.push(format!("  {name}: {}", component.summary()));
    }
    if components.len() > COMPONENTS_SHOWN {
        lines.push(format!(
            "  and {} more components",
            components.len() - COMPONENTS_SHOWN
        ));
    }
    lines
}

/// The whole text report of one file, every note in full: what it became, how complete it
/// is, then every loss by component.
pub fn full_log(report: &Value, line: &str) -> String {
    let mut out = format!("{}\n{line}\n", crate::identity::header(report));
    for completeness in completeness_lines(report) {
        out.push_str(&completeness);
        out.push('\n');
    }
    for component in components(report) {
        let name = component.file.as_deref().unwrap_or("the design");
        out.push_str(&format!("\n{name}: {}\n", component.summary()));
        for loss in component
            .losses
            .into_iter()
            .filter(|loss| !developer_detail(loss))
        {
            let (line, _) = loss_line(loss, true);
            out.push_str(&format!("  {line}\n"));
        }
    }
    let count = developer_details(report).len();
    if count > 0 {
        out.push_str(&format!("Developer details ({count})\n"));
        for loss in developer_details(report) {
            let (line, _) = loss_line(loss, true);
            out.push_str(&format!("  {line}\n"));
        }
    }
    out
}

/// What the text reports say once when they cut a note short.
pub const CUT_NOTE: &str =
    "notes are summarized in plain words, repeated ones grouped and long ones shortened; --verbose prints every note in full";

/// A report of a run that stopped with `message`, at the input stage (the file, or how it
/// was asked for).
pub fn failure(schema: &str, input: Value, message: &str) -> Value {
    failure_at(schema, input, message, Stage::Input, None)
}

/// A report of a run that stopped with `error`.
pub fn error(schema: &str, input: Value, error: &Error) -> Value {
    let mut report = failure_at(
        schema,
        input,
        &error.to_string(),
        error.stage(),
        error.upstream(),
    );
    if let Some(fields) = report.get_mut("error").and_then(Value::as_object_mut) {
        fields.insert("kind".into(), json!(error.kind()));
        if let Some(cause) = error.cause() {
            fields.insert("cause".into(), json!(cause));
        }
        if let Error::Checks { facts, .. } = error {
            fields.insert("findings".into(), json!(facts.findings));
            fields.insert("curve_kinds".into(), json!(facts.curve_kinds));
        }
    }
    report
}

/// A report of a run that stopped with `message` at `stage`, in `upstream`'s code when it is
/// not Dutchman's own.
pub fn failure_at(
    schema: &str,
    input: Value,
    message: &str,
    stage: Stage,
    upstream: Option<&str>,
) -> Value {
    let mut report = json!({
        "schema": schema,
        "ok": false,
        "input": input,
        "error": {"message": message, "stage": stage.id(), "upstream": upstream},
    });
    crate::identity::add(&mut report);
    report
}

/// Makes a report that did not convert say why: a message, its stage, a kind and a reason
/// code. A child that stopped without a report, an error whose message came out empty and a
/// result with `ok` false and no error each get a named reason here, so a failure is never
/// bare. An assembly with parts left out keeps its report, and gains a `reason`.
pub fn ensure_reason(report: &mut Value) {
    if report.get("ok") == Some(&Value::Bool(true)) {
        return;
    }
    let unplaced = unplaced_message(report);
    let missing = missing_links_message(report);
    let geometry = missing_geometry_message(report);
    let edges = edge_gap_message(report);
    let code = if geometry.is_some() {
        "missing_geometry"
    } else {
        "edges_off_faces"
    };
    let geometry = [geometry, edges]
        .into_iter()
        .flatten()
        .reduce(|said, more| format!("{said} {more}"));
    let Some(fields) = report.as_object_mut() else {
        return;
    };
    let blank = |value: Option<&Value>| {
        value
            .and_then(Value::as_str)
            .is_none_or(|s| s.trim().is_empty())
    };
    if !fields.contains_key("error") {
        if let Some(why) = missing {
            // Linked components absent from the file are the cause; its sentence already
            // carries the count and what to do.
            let message = [Some(why), unplaced, geometry]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(" ");
            fields.insert(
                "reason".into(),
                json!({"stage": "project", "kind": "incomplete",
                       "code": "missing_linked_components", "message": message}),
            );
            return;
        }
        if let Some(mut message) = unplaced {
            let count = |key: &str| {
                fields
                    .get("completeness")
                    .and_then(|c| c.get(key))
                    .and_then(Value::as_u64)
            };
            if let (Some(placed), Some(placements)) = (count("placed"), count("placements")) {
                message = format!("{placed} of {placements} parts placed: {message}");
            }
            if let Some(geometry) = geometry {
                message = format!("{message} {geometry}");
            }
            fields.insert(
                "reason".into(),
                json!({"stage": "project", "kind": "incomplete", "code": "unplaced_parts",
                       "message": message}),
            );
            return;
        }
        if let Some(message) = geometry {
            fields.insert(
                "reason".into(),
                json!({"stage": "write", "kind": "incomplete", "code": code,
                       "message": message}),
            );
            return;
        }
        fields.insert("error".into(), json!({}));
    }
    if !fields.get("error").is_some_and(Value::is_object) {
        fields.insert("error".into(), json!({}));
    }
    let Some(error) = fields.get_mut("error").and_then(Value::as_object_mut) else {
        return;
    };
    let stage = error
        .get("stage")
        .and_then(Value::as_str)
        .unwrap_or("input")
        .to_owned();
    // A message that is empty, or only the label of a cause nobody filled in.
    let text = error
        .get("message")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let empty_cause = text.ends_with(':');
    if blank(error.get("message")) || empty_cause {
        let prefix = if empty_cause {
            format!("{text} ")
        } else {
            String::new()
        };
        let message = if stage == "decode" || stage == "project" {
            format!(
                "{prefix}the reader stopped at the {stage} stage and gave no reason; for an \
                 archive, a design inside it could not be read"
            )
        } else {
            format!("{prefix}the conversion stopped at the {stage} stage and gave no reason")
        };
        error.insert("message".into(), json!(message));
        error.insert("empty_reason".into(), json!(true));
    }
    if blank(error.get("stage")) {
        error.insert("stage".into(), json!(stage));
    }
    if blank(error.get("kind")) {
        error.insert("kind".into(), json!("unknown"));
    }
    if blank(error.get("code")) {
        let code = error
            .get("cause")
            .or_else(|| error.get("kind"))
            .and_then(Value::as_str)
            .unwrap_or("unknown")
            .to_owned();
        error.insert("code".into(), json!(code));
    }
}

/// The fields every successful report shares: what was (or would be) written, and the losses.
pub fn success(schema: &str, input: Value, report: &Report) -> Map<String, Value> {
    let mut out = crate::identity::fields(None);
    out.insert("schema".to_owned(), json!(schema));
    out.insert(
        "ok".to_owned(),
        json!(report.incomplete_message().is_none()),
    );
    out.insert("input".to_owned(), input);
    if let Some(note) = report.result_note() {
        out.insert("note".to_owned(), json!(note));
    }
    if let Some(details) = &report.board_model_details {
        out.extend(details.clone());
    }
    if let Some(summary) = &report.board_summary {
        out.insert("board_summary".to_owned(), json!(summary));
    }
    if let Some(mode) = &report.board_mask {
        out.insert("board_mask".to_owned(), json!(mode));
    }
    if let Some(name) = &report.board_variant {
        out.insert("board_variant".to_owned(), json!(name));
    }
    if !report.board_variants.is_empty() {
        out.insert("board_variants".to_owned(), json!(report.board_variants));
    }
    if let Some(mode) = &report.board_bodies {
        out.insert("board_bodies".to_owned(), json!(mode));
    }
    if !report.board_source_inputs.is_empty() {
        out.insert(
            "board_source_inputs".to_owned(),
            json!({
                "files": report.board_source_inputs.iter()
                    .map(|i| json!({"path": i.path, "sha256": i.sha256}))
                    .collect::<Vec<_>>(),
                "incomplete": report.board_source_inputs_incomplete,
            }),
        );
    }
    if let Some(version) = report.source_version() {
        out.insert("source_version".to_owned(), json!(version));
    }
    if let Some(up_axis) = report.up_axis().filter(|up| up.worth_stating()) {
        out.insert("up_axis".to_owned(), up_axis.json());
    }
    if let Some((requested, used)) = report.threads() {
        out.insert(
            "threads".to_owned(),
            json!({"requested": requested, "used": used}),
        );
    }
    if let Some(outcome) = report.outcome() {
        out.extend(outcome_fields(outcome));
        if !report.parts().is_empty() {
            if let Some(history) = out.get_mut("history").and_then(Value::as_object_mut) {
                history.insert("parts".to_owned(), part_fields(report.parts()));
            }
        }
    }
    if !report.verification_checks().is_empty() {
        out.insert(
            "verification_checks".to_owned(),
            json!(report.verification_checks()),
        );
    }
    if let Some(tolerances) = report.verification_tolerances() {
        out.insert("verification_tolerances".to_owned(), tolerances.clone());
    }
    if let Some((needed, available)) = report.history_check_skipped() {
        out.insert(
            "history_check_skipped".to_owned(),
            json!({
                "needed_bytes": needed,
                "available_bytes": available,
                "reason": crate::stop::history_check_message(needed, available),
            }),
        );
    }
    if let Some(message) = report.source_errors_message() {
        out.insert(
            "source_errors".to_owned(),
            json!({
                "program": "FreeCAD",
                "count": report.source_error_total(),
                "features": report.source_errors().iter().map(|error| json!({
                    "name": error.name,
                    "label": error.label,
                    "error": error.message,
                })).collect::<Vec<_>>(),
                "message": message,
            }),
        );
    }
    if let Some(completeness) = report.completeness() {
        out.insert("completeness".to_owned(), completeness_json(completeness));
    }
    if let Some((count, message)) = report.missing_links() {
        out.insert(
            "missing_linked_components".to_owned(),
            json!({"count": count, "message": message, "names": report.missing_link_names(), "designs": report.missing_link_designs().iter().map(|(name, copies)| json!({"name": name, "copies": copies})).collect::<Vec<_>>(), "design_count": report.missing_link_design_count()}),
        );
    }
    if let Some(message) = report.missing_geometry_message() {
        let parts: Vec<Value> = report
            .missing_geometry()
            .map(|part| {
                json!({
                    "name": part.name,
                    "message": part.message(),
                    "faces": part.faces,
                    "faces_missing": part.faces_missing,
                    "edges_unread": part.edges_unread,
                    "solids": part.solids,
                    "open_solids": part.open_solids,
                    "solids_without_volume": part.no_volume,
                    "preview_size_mm": part.preview_size.map(|size| size.preview.mm()),
                    "written_size_mm": part.preview_size.map(|size| size.written.mm()),
                    "preview_area_mm2": part.preview_area.map(|area| area.preview.mm2()),
                    "written_area_mm2": part.preview_area.map(|area| area.written.mm2()),
                    "stated_area_mm2": part
                        .preview_area
                        .and_then(|area| area.stated)
                        .map(|area| area.mm2()),
                    "bodies": part.bodies,
                    "bodies_missing": part.bodies_missing,
                    "missing_bodies": part.missing_bodies.iter().map(|body| json!({
                        "name": body.name,
                        "reason": body.reason.map(|reason| reason.id()),
                    })).collect::<Vec<_>>(),
                    "checked": !part.unchecked,
                    "volume_differences": part.volumes.iter().map(|volume| json!({
                        "body": volume.body,
                        "written_mm3": volume.written,
                        "source_mm3": volume.source,
                        "source": volume.from.id(),
                    })).collect::<Vec<_>>(),
                })
            })
            .collect();
        out.insert(
            "missing_geometry".to_owned(),
            json!({"message": message, "parts": parts}),
        );
    }
    if !report.edge_gaps().is_empty() {
        let bodies: Vec<Value> = report
            .edge_gaps()
            .iter()
            .map(|gap| {
                json!({
                    "name": gap.name,
                    "message": gap.message(),
                    "edges": gap.edges,
                    "largest_mm": gap.largest_mm,
                    "partial": gap.needs_a_look,
                })
            })
            .collect();
        let mut field = json!({"bodies": bodies});
        if let Some(message) = report.edge_gap_message() {
            field["message"] = json!(message);
        }
        out.insert("edge_gaps".to_owned(), field);
    }
    if let Some(reason) = report.incomplete_message() {
        out.insert(
            "verification".to_owned(),
            json!({"status": "partial", "reason": reason}),
        );
    }
    if !report.joints().is_empty() {
        out.insert("joints".to_owned(), json!(report.joints()));
    }
    if let Some((mode, c)) = report.part_positions() {
        out.insert("part_positions".to_owned(), json!({"mode":mode.name(), "total":c.total(),
            "displayed":c.displayed, "current":c.current, "first_placed":c.first_placed,
            "derived_holders":c.derived_holders, "holder_conflicts":c.holder_conflicts,
            "bound_displayed":c.displayed.saturating_sub(c.derived_holders),
            "fallbacks":{"no_current_pose":c.no_current_pose,"ambiguous":c.ambiguous,"unsupported":c.unsupported,"joints":c.joints,"bounds":c.bounds,"instances":c.instances},
            "assumed":report.placement_assumptions().iter().map(|(part, why)| json!({"part":part,"reason":why.id()})).collect::<Vec<_>>()}));
    }
    out.insert("losses".to_owned(), losses(report));
    if !report.names().is_empty() {
        out.insert("names".to_owned(), json!(report.names()));
    }
    out
}

/// How much of an assembly was placed, as the reports give it.
pub fn completeness_json(completeness: &Completeness) -> Value {
    let left_out: Vec<Value> = completeness
        .left_out
        .iter()
        .map(|group| {
            json!({
                "file": group.file,
                "reason": group.reason,
                "stage": group.stage.id(),
                "count": group.count,
            })
        })
        .collect();
    json!({
        "placed": completeness.placed,
        "placed_empty": completeness.placed_empty,
        "unplaced": completeness.unplaced,
        "placements": completeness.placements(),
        "left_out": left_out,
    })
}

/// The sentence saying a Fusion `.f3d` places components inserted from designs it doesn't
/// contain, when its completeness records them as left out.
pub fn inserted_designs_message(report: &Value) -> Option<String> {
    report
        .pointer("/completeness/left_out")?
        .as_array()?
        .iter()
        .filter_map(|cause| cause.get("reason")?.as_str())
        .find(|reason| reason.contains(" from other Fusion designs that this .f3d doesn't contain"))
        .map(str::to_owned)
}

/// The sentence saying the design places linked or inserted components the file doesn't
/// contain, when it does: from `missing_linked_components`, or for a report saved before that
/// field, from the inserted designs `completeness` left out.
pub fn missing_links_message(report: &Value) -> Option<String> {
    report
        .get("missing_linked_components")
        .filter(|field| field.get("count").and_then(Value::as_u64).unwrap_or(0) > 0)
        .and_then(|field| field.get("message")?.as_str())
        .map(str::to_owned)
        .or_else(|| inserted_designs_message(report))
}

/// Plain explanation shared by CLI and app results.
pub fn unplaced_message(report: &Value) -> Option<String> {
    let unplaced = report.pointer("/completeness/unplaced")?.as_object()?;
    let n = unplaced
        .values()
        .filter_map(Value::as_u64)
        .fold(0u64, u64::saturating_add);
    match n {
        0 => None,
        1 => {
            Some("1 part couldn't be placed (its position in the archive couldn't be read).".into())
        }
        n => Some(format!(
            "{n} parts couldn't be placed (their position in the archive couldn't be read)."
        )),
    }
}

/// What the written design lacks of the source's geometry, in words.
pub fn missing_geometry_message(report: &Value) -> Option<String> {
    report
        .pointer("/missing_geometry/message")
        .and_then(Value::as_str)
        .map(str::to_owned)
}

/// The bodies whose edges lie far off their faces, in words.
pub fn edge_gap_message(report: &Value) -> Option<String> {
    report
        .pointer("/edge_gaps/message")
        .and_then(Value::as_str)
        .map(str::to_owned)
}

/// Why a written design is incomplete: parts without a place, missing geometry, or edges far
/// off their faces.
pub fn incomplete_message(report: &Value) -> Option<String> {
    let said: Vec<String> = [
        unplaced_message(report),
        missing_geometry_message(report),
        edge_gap_message(report),
    ]
    .into_iter()
    .flatten()
    .collect();
    (!said.is_empty()).then(|| said.join(" "))
}

/// Names the parts an assembly was written without, when nothing else makes it incomplete: a
/// part file that was not supplied. The exit code stays 0, so the text has to say it.
pub fn missing_parts_message(report: &Value) -> Option<String> {
    const NAMED: usize = 5;
    if incomplete_message(report).is_some() || missing_links_message(report).is_some() {
        return None;
    }
    let groups = report.pointer("/completeness/left_out")?.as_array()?;
    let mut names: Vec<String> = Vec::new();
    let mut unnamed = 0u64;
    for group in groups {
        match group.get("file").and_then(Value::as_str) {
            Some(file) if names.iter().any(|known| known == file) => {}
            Some(file) => names.push(file.to_owned()),
            None => {
                let count = group.get("count").and_then(Value::as_u64).unwrap_or(1);
                unnamed = unnamed.saturating_add(count);
            }
        }
    }
    let total = (names.len() as u64).saturating_add(unnamed);
    if total == 0 {
        return None;
    }
    let mut text = format!("The assembly is missing {total} part{}", plural(total));
    if !names.is_empty() {
        let mut shown: Vec<String> = names.iter().take(NAMED).cloned().collect();
        let more = total.saturating_sub(shown.len() as u64);
        if more > 0 {
            shown.push(format!("{more} more"));
        }
        let listed = dutchman_core::join_list(&shown, dutchman_core::Conjunction::And);
        text.push_str(&format!(": {listed}"));
    }
    text.push('.');
    Some(text)
}

/// What a report's assembly brought across, in words, when it is of an assembly: `41
/// components, 6 joints (5 revolute, 1 rigid)`, or `18 of 20 components placed, …` when some
/// were left out.
pub fn assembly_line(report: &Value) -> Option<String> {
    let completeness = report.get("completeness")?;
    let count = |key: &str| completeness.get(key).and_then(Value::as_u64).unwrap_or(0);
    let (placed, placements) = (count("placed"), count("placements"));
    let empty = count("placed_empty");
    let mut components = if placed == placements {
        format!("{placed} component{}", plural(placed))
    } else {
        format!("{placed} of {placements} components placed")
    };
    if empty > 0 {
        components.push_str(&format!("; {empty} placed empty"));
    }
    let kinds: Vec<(String, u64)> = report
        .get("joints")
        .and_then(Value::as_object)
        .map(|joints| {
            joints
                .iter()
                .filter_map(|(kind, n)| Some((kind.clone(), n.as_u64()?)))
                .collect()
        })
        .unwrap_or_default();
    let total: u64 = kinds.iter().map(|(_, n)| n).sum();
    let joints = if total == 0 {
        "no joints".to_owned()
    } else {
        let each: Vec<String> = kinds
            .iter()
            .map(|(kind, n)| format!("{n} {kind}"))
            .collect();
        format!("{total} joint{} ({})", plural(total), each.join(", "))
    };
    let mut line = format!("{components}, {joints}");
    if let Some(message) = unplaced_message(report) {
        line.push_str(&format!(". {message}"));
    }
    Some(line)
}

fn plural(n: u64) -> &'static str {
    if n == 1 {
        ""
    } else {
        "s"
    }
}

/// The most causes [`completeness_lines`] lists.
const CAUSES_SHOWN: usize = 10;

/// A report's completeness in words, when it has one: `assembly: 18 of 20 placements placed;
/// 2 left out:`, then a line per cause, `  pin.ipt ×2: not found …`.
pub fn completeness_lines(report: &Value) -> Vec<String> {
    let Some(completeness) = report.get("completeness") else {
        // Linked components can be missing from a design whose own bodies make no assembly.
        return missing_links_message(report).into_iter().collect();
    };
    let count = |key: &str| completeness.get(key).and_then(Value::as_u64).unwrap_or(0);
    let (placed, placements) = (count("placed"), count("placements"));
    let causes: Vec<&Value> = completeness
        .get("left_out")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .collect();
    let empty = count("placed_empty");
    let summary = Completeness::summary_headline(placed, placements, empty);
    let mut lines = vec![summary];
    if let Some(message) = unplaced_message(report) {
        lines.push(message);
    }
    for cause in causes.iter().take(CAUSES_SHOWN) {
        let field = |key: &str| cause.get(key).and_then(Value::as_str);
        let times = cause.get("count").and_then(Value::as_u64).unwrap_or(1);
        let file = field("file").unwrap_or("(no file)");
        let reason = field("reason").unwrap_or("");
        // The reason usually starts with the file's name; say it once.
        let reason = reason
            .strip_prefix(file)
            .and_then(|rest| rest.strip_prefix(": "))
            .unwrap_or(reason);
        lines.push(format!("  {file} ×{times}: {reason}"));
    }
    if causes.len() > CAUSES_SHOWN {
        lines.push(format!(
            "  and {} more causes (--json lists them all)",
            causes.len() - CAUSES_SHOWN
        ));
    }
    lines
}

/// A check as a verification status and its reason.
fn check_fields(check: &Check) -> (&'static str, Option<String>) {
    let (status, reason) = check_raw(check);
    (status, reason.map(|r| dutchman_core::clean_refusal(r)))
}

fn check_raw(check: &Check) -> (&'static str, Option<&String>) {
    match check {
        Check::Partial(reason) => ("partial", Some(reason)),
        Check::Verified => ("verified", None),
        Check::Differs(reason) => ("differs", Some(reason)),
        Check::Unverified(reason) => ("unverified", Some(reason)),
        Check::Flattened(reason) => ("flattened", Some(reason)),
        Check::NotApplicable(reason) => ("not_applicable", Some(reason)),
    }
}

/// Each assembly part's history: its name, how it was checked and why, and its counts.
fn part_fields(parts: &[dutchman_core::PartHistory]) -> Value {
    parts
        .iter()
        .map(|part| {
            let (status, reason) = check_fields(&part.check);
            json!({
                "name": part.name,
                "status": status,
                "reason": reason,
                "mapped": part.mapped,
                "total": part.total,
                "rebuilt": part.rebuilt,
                "needing": part.needing,
                "reapplied": part.reapplied,
                "unchecked": part.unchecked,
            })
        })
        .collect()
}

/// How a feature's unrecorded selection was inferred: never an exact reading of the source.
fn inferred_fields(inferred: &dutchman_core::Inferred) -> Value {
    json!({
        "selection": match inferred.selection {
            dutchman_core::InferredSelection::ProfileRegion => "profile_region",
            dutchman_core::InferredSelection::Edges => "edges",
            dutchman_core::InferredSelection::ShellDirection => "shell_direction",
        },
        "candidates": inferred.candidates,
        "matches": inferred.matches,
        "measured_against": match inferred.against {
            dutchman_core::InferredAgainst::OriginalShape => "original_shape",
            dutchman_core::InferredAgainst::StoredBodies => "stored_bodies",
        },
        // Whole nanometres, as millimeters.
        "deviation_mm": inferred.deviation_nm.map(|nm| nm as f64 / 1e6),
    })
}

/// The kind and values the source states for a feature with a pick that was not read.
fn stated_fields(stated: &dutchman_core::design_history::StatedFeature) -> Value {
    let mut fields = json!({"kind": stated.kind, "values": stated.values});
    if let (true, Some(fields)) = (stated.truncated, fields.as_object_mut()) {
        fields.insert("truncated".to_owned(), json!(true));
    }
    fields
}

fn outcome_fields(outcome: &Outcome) -> Map<String, Value> {
    let (status, reason) = check_fields(&outcome.check);
    let features: Vec<Value> = outcome
        .features
        .iter()
        .map(|feature| {
            let refusal = feature
                .reason
                .as_deref()
                .and_then(dutchman_core::classify_refusal);
            let mut row = json!({
                "name": feature.name,
                "kind": feature.kind,
                "status": match feature.status {
                    FeatureStatus::Mapped => "mapped",
                    FeatureStatus::NotNeeded => "not_needed",
                    FeatureStatus::LeftOut => "left_out",
                    FeatureStatus::Blocked => "blocked",
                    FeatureStatus::Frozen => "frozen",
                },
                "reason": refusal.as_ref().map_or(feature.reason.as_deref(), |r| Some(r.text.as_str())),
                "ordinal": feature.ordinal,
                "variant": feature.variant,
                "output_ids": feature.output.ids,
                "output_match": match feature.output.method {
                    dutchman_core::OutputMatch::Emitted => "emitted",
                    dutchman_core::OutputMatch::NoOutput => "no_output",
                    dutchman_core::OutputMatch::NotWritten => "not_written",
                },
            });
            if let (false, Some(fields)) = (feature.blend_diagnostics.is_empty(), row.as_object_mut()) {
                fields.insert("blend_diagnostics".to_owned(), json!(feature.blend_diagnostics));
            }
            if let (Some(evidence), Some(fields)) = (&feature.fillet_order_evidence, row.as_object_mut()) {
                fields.insert("fillet_order_evidence".to_owned(), json!(evidence));
            }
            if let (Some(id), Some(fields)) = (&feature.source_id, row.as_object_mut()) {
                fields.insert("source_id".to_owned(), json!(id));
            }
            if let (false, Some(fields)) = (feature.selected_face_ids.is_empty(), row.as_object_mut()) {
                fields.insert("selected_face_ids".to_owned(), json!(feature.selected_face_ids));
            }
            if let (true, Some(fields)) = (feature.profile_unverified, row.as_object_mut()) {
                fields.insert("profile_unverified".to_owned(), json!(true));
            }
            if let (true, Some(fields)) = (feature.body_unchecked, row.as_object_mut()) {
                fields.insert("body_unchecked".to_owned(), json!(true));
            }
            if let (true, Some(fields)) = (feature.reapplied, row.as_object_mut()) {
                fields.insert("reapplied".to_owned(), json!(true));
            }
            if let (true, Some(fields)) = (feature.final_body, row.as_object_mut()) {
                fields.insert("final_body".to_owned(), json!(true));
            }
            if let (Some(inferred), Some(fields)) = (&feature.inferred, row.as_object_mut()) {
                fields.insert("inferred".to_owned(), inferred_fields(inferred));
            }
            if let (Some(stated), Some(fields)) = (&feature.stated, row.as_object_mut()) {
                fields.insert("stated".to_owned(), stated_fields(stated));
            }
            if let (Some(refusal), Some(fields)) = (&refusal, row.as_object_mut()) {
                fields.insert("source".into(), json!("solidcraft"));
                fields.insert("category".into(), json!(refusal.category));
                fields.insert("upstream".into(), json!(refusal.upstream));
                fields.insert("reason_raw".into(), json!(feature.reason));
            }
            row
        })
        .collect();
    let counted = |f: &&dutchman_core::FeatureOutcome| f.status != FeatureStatus::LeftOut;
    let mapped = outcome
        .features
        .iter()
        .filter(|f| matches!(f.status, FeatureStatus::Mapped | FeatureStatus::NotNeeded))
        .count();
    let total = outcome.features.iter().filter(counted).count();
    let rebuilt = outcome
        .features
        .iter()
        .filter(|f| f.status == FeatureStatus::Mapped && !f.reapplied)
        .count();
    let reapplied = outcome
        .features
        .iter()
        .filter(|f| f.status == FeatureStatus::Mapped && f.reapplied)
        .count();
    let unchecked = outcome
        .features
        .iter()
        .filter(|f| f.status == FeatureStatus::Mapped && f.body_unchecked && !f.reapplied)
        .count();
    let needing = outcome
        .features
        .iter()
        .filter(counted)
        .filter(|f| f.status != FeatureStatus::NotNeeded)
        .count();
    let mut out = Map::new();
    out.insert(
        "mode".to_owned(),
        json!(match outcome.mode {
            Mode::PartialHistory => "partial_history",
            Mode::History => "history",
            Mode::Import => "import",
        }),
    );
    out.insert(
        "verification".to_owned(),
        json!({"status": status, "reason": reason}),
    );
    let mut history = json!({"mapped": mapped, "total": total, "rebuilt": rebuilt,
        "needing": needing, "reapplied": reapplied, "unchecked": unchecked, "features": features});
    // The first feature not converted: from it on, the design is one imported body.
    if let (Mode::PartialHistory, Some(rest), Some(fields)) = (
        outcome.mode,
        dutchman_core::RestImported::of(&outcome.features),
        history.as_object_mut(),
    ) {
        fields.insert("rest_imported_from".to_owned(), json!(rest.from));
    }
    out.insert("history".to_owned(), history);
    out
}

/// A verdict's report word, and the reason it reports with the feature's own.
fn verdict_fields(feature: &dutchman_solidcraft::FeatureVerdict) -> (&'static str, Option<&str>) {
    use dutchman_solidcraft::Verdict;
    let reason = feature.outcome.reason.as_deref();
    match feature.verdict {
        Verdict::Mapped => ("mapped", reason),
        Verdict::NeedsCheck(why) => ("needs_solidcraft_check", Some(why)),
        Verdict::NotNeeded => ("not_needed", reason),
        Verdict::LeftOut => ("left_out", reason),
        Verdict::NotSupported => ("not_supported_yet", reason),
        Verdict::AfterBlocker => ("after_blocker", reason),
    }
}

/// The verdict words, in the order `features.verdicts` counts them.
pub const VERDICTS: [&str; 6] = [
    "mapped",
    "needs_solidcraft_check",
    "not_needed",
    "left_out",
    "not_supported_yet",
    "after_blocker",
];

/// The `dutchman.contents/1` report: each part's bodies, its feature timeline with what
/// Dutchman can map of each feature for `target`, and its parameters, read without converting.
/// `report` holds what reading the file lost; `assembly` is `(part files read, placements)`.
pub fn contents(
    input: &Path,
    report: &Report,
    parts: &[dutchman_solidcraft::PartVerdicts<'_>],
    target: &str,
    assembly: Option<(usize, usize)>,
) -> Value {
    use dutchman_core::contents::{self as listing, ParameterAmount};
    let mut bodies = Vec::new();
    let mut features = Vec::new();
    let mut parameters = Vec::new();
    let mut summary = Vec::new();
    let mut counts: BTreeMap<&str, usize> = VERDICTS.iter().map(|word| (*word, 0)).collect();
    for part in parts {
        let listed_bodies = listing::bodies(&part.model);
        let listed_parameters = listing::parameters(&part.model);
        let suppressed = listing::suppressed(&part.model);
        summary.push(json!({
            "name": part.part,
            "bodies": listed_bodies.len(),
            "features": part.features.len(),
            "parameters": listed_parameters.len(),
            "history_reason": part.history,
        }));
        bodies.extend(listed_bodies.into_iter().map(|body| {
            json!({"part": part.part, "name": body.name, "kind": body.kind, "hidden": body.hidden})
        }));
        for feature in &part.features {
            let (verdict, reason) = verdict_fields(feature);
            if let Some(count) = counts.get_mut(verdict) {
                *count = count.saturating_add(1);
            }
            let mut row = json!({
                "part": part.part,
                "ordinal": feature.outcome.ordinal,
                "kind": feature.outcome.kind,
                "name": feature.outcome.name,
                "variant": feature.outcome.variant,
                "suppressed": feature.outcome.ordinal.is_some_and(|o| suppressed.contains(&o)),
                "verdict": verdict,
                "reason": reason,
            });
            if let (Some(stated), Some(fields)) = (&feature.outcome.stated, row.as_object_mut()) {
                fields.insert("stated".to_owned(), stated_fields(stated));
            }
            features.push(row);
        }
        parameters.extend(listed_parameters.into_iter().map(|parameter| {
            let value = match parameter.value {
                Some(ParameterAmount::Number(number)) => json!(number),
                Some(ParameterAmount::Integer(integer)) => json!(integer),
                Some(ParameterAmount::Boolean(flag)) => json!(flag),
                Some(ParameterAmount::Text(text)) => json!(text),
                None => Value::Null,
            };
            json!({
                "part": part.part,
                "name": parameter.name,
                "value": value,
                "unit": parameter.unit,
                "expression": parameter.expression,
                "feature": parameter.feature,
            })
        }));
    }
    let mut out = Map::new();
    out.insert("schema".to_owned(), json!(CONTENTS));
    out.insert("ok".to_owned(), json!(true));
    out.insert("input".to_owned(), crate::json::input(input));
    out.insert("solidcraft_version".to_owned(), json!(target));
    out.insert("parts".to_owned(), Value::Array(summary));
    out.insert(
        "bodies".to_owned(),
        json!({"count": bodies.len(), "items": bodies}),
    );
    out.insert(
        "features".to_owned(),
        json!({"count": features.len(), "verdicts": counts, "items": features}),
    );
    out.insert(
        "parameters".to_owned(),
        json!({"count": parameters.len(), "items": parameters}),
    );
    if let Some((parts, placements)) = assembly {
        out.insert(
            "assembly".to_owned(),
            json!({"parts": parts, "placements": placements}),
        );
    }
    out.insert("losses".to_owned(), losses(report));
    Value::Object(out)
}

/// The text listing of a `dutchman.contents/1` report, one line each.
pub fn contents_lines(report: &Value) -> Vec<String> {
    let count = |n: u64, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
    let total = |field: &str| {
        report
            .pointer(&format!("/{field}/count"))
            .and_then(Value::as_u64)
            .unwrap_or(0)
    };
    let items = |field: &str| {
        report
            .pointer(&format!("/{field}/items"))
            .and_then(Value::as_array)
            .map_or(&[][..], Vec::as_slice)
    };
    let text = |row: &Value, field: &str| row.get(field).and_then(Value::as_str).map(str::to_owned);
    let part =
        |row: &Value| text(row, "part").map_or_else(String::new, |part| format!("[{part}] "));
    let named = |row: &Value| text(row, "name").unwrap_or_else(|| "(unnamed)".to_owned());
    let format = report
        .pointer("/input/format_name")
        .and_then(Value::as_str)
        .unwrap_or("design");
    let mut lines = vec![format!(
        "{format}: {}, {}, {}; what maps is for SolidCraft {}",
        count(total("bodies"), "body", "bodies"),
        count(total("features"), "feature", "features"),
        count(total("parameters"), "parameter", "parameters"),
        report
            .get("solidcraft_version")
            .and_then(Value::as_str)
            .unwrap_or("?"),
    )];
    if let Some((parts, placements)) = report
        .pointer("/assembly/parts")
        .and_then(Value::as_u64)
        .zip(
            report
                .pointer("/assembly/placements")
                .and_then(Value::as_u64),
        )
    {
        lines.push(format!(
            "assembly: {} placed, from {}",
            count(placements, "part", "parts"),
            count(parts, "part file", "part files")
        ));
    }
    if !items("bodies").is_empty() {
        lines.push("bodies:".to_owned());
    }
    for body in items("bodies") {
        let hidden = if body.get("hidden").and_then(Value::as_bool) == Some(true) {
            " (hidden)"
        } else {
            ""
        };
        lines.push(format!(
            "  {}{} \"{}\"{hidden}",
            part(body),
            text(body, "kind").unwrap_or_default(),
            named(body)
        ));
    }
    if !items("features").is_empty() {
        lines.push("features:".to_owned());
    }
    for feature in items("features") {
        let verdict = text(feature, "verdict")
            .unwrap_or_default()
            .replace('_', " ")
            .replace("solidcraft", "SolidCraft");
        let mut line = format!(
            "  {verdict:<22} {}{} \"{}\"",
            part(feature),
            text(feature, "kind").unwrap_or_default(),
            named(feature)
        );
        if feature.get("suppressed").and_then(Value::as_bool) == Some(true) {
            line.push_str(" (suppressed)");
        }
        if let Some(reason) = text(feature, "reason") {
            line.push_str(&format!(": {reason}"));
        }
        lines.push(line);
    }
    for summary in report
        .get("parts")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        if let Some(reason) = text(summary, "history_reason") {
            if summary.get("features").and_then(Value::as_u64) == Some(0) {
                lines.push(format!(
                    "{}no feature history maps: {reason}",
                    part(&json!({"part": summary.get("name")}))
                ));
            }
        }
    }
    if !items("parameters").is_empty() {
        lines.push("parameters:".to_owned());
    }
    for parameter in items("parameters") {
        let value = match parameter.get("value") {
            Some(Value::Null) | None => "no value".to_owned(),
            Some(Value::String(words)) => format!("\"{words}\""),
            Some(value) => match text(parameter, "unit") {
                Some(unit) => format!("{value} {unit}"),
                None => value.to_string(),
            },
        };
        let mut line = format!("  {}{} = {value}", part(parameter), named(parameter));
        if let Some(expression) = text(parameter, "expression").filter(|e| !e.is_empty()) {
            line.push_str(&format!(" ({expression})"));
        }
        if let Some(feature) = text(parameter, "feature") {
            line.push_str(&format!(" in \"{feature}\""));
        }
        lines.push(line);
    }
    lines
}

/// Index a saved conversion's original losses by code and stage, preserving every field.
/// This local report keeps names and paths, unlike the anonymous diagnostic schemas.
pub(crate) fn with_loss_groups(mut report: Value) -> Value {
    let mut groups: BTreeMap<(Option<String>, Option<String>), Vec<Value>> = BTreeMap::new();
    for loss in report
        .get("losses")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let field = |key| loss.get(key).and_then(Value::as_str).map(str::to_owned);
        groups
            .entry((field("code"), field("stage")))
            .or_default()
            .push(loss.clone());
    }
    let groups: Vec<Value> = groups.into_iter().map(|((code, stage), losses)| {
        json!({"code": code, "stage": stage, "count": losses.len(), "losses": losses})
    }).collect();
    if let Some(fields) = report.as_object_mut() {
        fields.insert("loss_groups".into(), json!(groups));
    }
    report
}

pub fn losses(report: &Report) -> Value {
    report
        .losses()
        .iter()
        .map(|loss| {
            let message = dutchman_core::clean_refusal(&loss.detail);
            let view = dutchman_core::plain_view(
                loss.severity,
                loss.code.as_deref(),
                &loss.subject,
                &message,
            );
            json!({
                "level": match loss.severity {
                    Severity::Info => "Info",
                    Severity::Degraded => "Degraded",
                    Severity::Dropped => "Dropped",
                },
                "code": loss.code,
                "subject": loss.subject,
                "message": message,
                "stage": loss.stage.id(),
                "upstream": loss.upstream(),
                "summary": view.summary,
                "shown_by_default": view.shown,
            })
        })
        .collect()
}

// Test helpers outside `#[test]` functions are not covered by clippy.toml's test allowances.
/// A progress event goes to stderr as one JSON line; stdout keeps its final report.
pub fn progress(input: &Path, event: dutchman_core::ProgressEvent) -> Value {
    json!({
        "schema": "dutchman.progress/1", "input": self::input(input),
        "stage": event.stage.id(), "elapsed_ms": event.elapsed_ms,
        "designs_read": event.designs_read, "designs_total": event.designs_total,
        "job": event.job.as_ref().map(|j| json!({"done": j.done, "total": j.total, "work_done": j.work_done, "work_total": j.work_total})),
        "assembly": event.assembly.as_ref().map(|a| json!({"name": a.name, "done": a.done, "total": a.total})),
        "heartbeat": event.heartbeat,
        "message": event.running_line(),
        "running": event.running.as_ref().map(|s| json!({"kind": s.kind.id(), "name": s.name, "elapsed_ms": s.elapsed_ms, "usual_ms": s.usual_ms, "limit_ms": s.limit_ms, "consequence": s.consequence,
            "feature": s.feature.as_ref().map(|f| json!({"index": f.index, "total": f.total, "name": f.name, "measured": f.measured}))})),
    })
}

pub(crate) fn parse_progress(value: &Value) -> Option<dutchman_core::ProgressEvent> {
    if value.get("schema")?.as_str()? != "dutchman.progress/1" {
        return None;
    }
    Some(dutchman_core::ProgressEvent {
        stage: dutchman_core::Stage::ALL
            .into_iter()
            .find(|stage| Some(stage.id()) == value.get("stage").and_then(Value::as_str))?,
        elapsed_ms: value.get("elapsed_ms")?.as_u64()?,
        designs_read: value.get("designs_read")?.as_u64()?,
        designs_total: value.get("designs_total")?.as_u64(),
        job: value.get("job").and_then(|j| {
            Some(Box::new(dutchman_core::WorkProgress {
                done: j.get("done")?.as_u64()?,
                total: j.get("total")?.as_u64()?,
                work_done: j.get("work_done")?.as_u64()?,
                work_total: j.get("work_total")?.as_u64()?,
            }))
        }),
        assembly: value.get("assembly").and_then(|a| {
            Some(dutchman_core::AssemblyProgress {
                name: a.get("name")?.as_str()?.to_owned(),
                done: a.get("done")?.as_u64()?,
                total: a.get("total")?.as_u64()?,
            })
        }),
        heartbeat: value.get("heartbeat")?.as_bool()?,
        running: value
            .get("running")
            .filter(|v| v.is_object())
            .and_then(|v| {
                Some(dutchman_core::RunningStep {
                    kind: dutchman_core::StepKind::ALL
                        .into_iter()
                        .find(|k| Some(k.id()) == v.get("kind").and_then(Value::as_str))?,
                    name: v.get("name").and_then(Value::as_str).map(str::to_owned),
                    elapsed_ms: v.get("elapsed_ms")?.as_u64()?,
                    usual_ms: v.get("usual_ms")?.as_u64()?,
                    limit_ms: v.get("limit_ms").and_then(Value::as_u64),
                    consequence: v
                        .get("consequence")
                        .and_then(Value::as_str)
                        .map(str::to_owned),
                    feature: v.get("feature").filter(|f| f.is_object()).and_then(|f| {
                        Some(dutchman_core::FeatureStep {
                            index: f.get("index")?.as_u64()?,
                            total: f.get("total")?.as_u64()?,
                            name: f.get("name").and_then(Value::as_str).map(str::to_owned),
                            measured: f.get("measured").and_then(Value::as_bool).unwrap_or(false),
                        })
                    }),
                })
            }),
    })
}

/// A DXF page's kept entity counts and mapping losses.
pub fn drawing_page(
    name: &str,
    path: &Path,
    entities: &BTreeMap<String, usize>,
    dimension_representation: &str,
    report: &Report,
) -> Value {
    json!({"name": name, "path": path.display().to_string(), "format": "dxf/AC1015", "units": "mm", "entities_per_layer": entities, "dimension_representation": dimension_representation, "losses": losses(report)})
}

/// The common conversion schema, with additive per-page drawing results.
pub fn drawing_success(input_path: &Path, pages: &[Value], report: &Report) -> Value {
    let mut out = success(CONVERT, input(input_path), report);
    out.insert("pages".into(), json!(pages));
    out.insert(
        "output".into(),
        json!({"path": pages.first().and_then(|p| p.get("path")), "format": "dxf/AC1015"}),
    );
    Value::Object(out)
}

/// A memory refusal, with a per-file result as well when a batch was stopped before writing.
pub fn memory_failure(
    schema: &str,
    path: &Path,
    options: &crate::ConvertOptions,
    message: &str,
) -> Value {
    let mut report = failure(CONVERT, input(path), message);
    conversion_choices(&mut report, path, options);
    if schema == crate::batch::SCHEMA {
        let single = report.clone();
        if let Some(fields) = report.as_object_mut() {
            fields.insert("schema".to_owned(), json!(schema));
            fields.insert("converted".to_owned(), json!(0));
            fields.insert("failed".to_owned(), json!(1));
            fields.insert("skipped".to_owned(), json!(0));
            fields.insert("skipped_by_extension".to_owned(), json!({}));
            fields.insert("skipped_revisions".to_owned(), json!([]));
            fields.insert("resumed".to_owned(), json!(0));
            fields.insert("results".to_owned(), json!([single]));
        }
    }
    crate::telemetry::admission(path, crate::telemetry::entry(path, options), &report);
    report
}

/// SolidCraft target and discovered release, including when verification is off.
pub(crate) fn solidcraft_info(options: &crate::ConvertOptions) -> Option<Value> {
    if options.to != crate::OutputFormat::Solidcraft {
        return None;
    }
    let found = options
        .reported_solidcraft_version()
        .and_then(|line| solidcraft_release(&line));
    let searched = found.is_none() && options.searches_for_solidcraft();
    let detection = options
        .solidcraft
        .as_ref()
        .map_or(dutchman_solidcraft::Verification::Auto, |path| {
            dutchman_solidcraft::Verification::With(path.clone())
        });
    let unreadable = options.solidcraft_version.is_none()
        && found.is_none()
        && dutchman_solidcraft::version_timed_out(&detection);
    let selected = if unreadable {
        let [major, minor, patch] = dutchman_solidcraft::WINDOW_OLDEST;
        format!("{major}.{minor}.{patch}").parse().ok()
    } else {
        options.solidcraft_version
    };
    let reason = if unreadable {
        "cli_unreadable"
    } else if options.solidcraft_version.is_some() {
        "explicit"
    } else if found.is_some() {
        "installed_or_cached"
    } else {
        "no_cli"
    };
    let mut values = solidcraft_values(selected, found);
    if let Some(fields) = values.as_object_mut() {
        fields.insert("target_reason".to_owned(), json!(reason));
    }
    if let (true, Some(fields)) = (searched, values.as_object_mut()) {
        fields.insert("search".to_owned(), options.solidcraft_search(true));
    }
    Some(values)
}

/// Normalize a discovered CLI version line for presentation.
pub fn solidcraft_release(line: &str) -> Option<String> {
    // Match the writer's accepted CLI version lines, including v prefixes and suffixes.
    let word = line.split_whitespace().last()?.trim_start_matches('v');
    let mut parts = word.split('.').map(|part| {
        part.chars()
            .take_while(char::is_ascii_digit)
            .collect::<String>()
            .parse::<u64>()
            .ok()
    });
    let major = parts.next()??;
    let minor = parts.next()??;
    let patch = parts.next().flatten().unwrap_or(0);
    Some(format!("{major}.{minor}.{patch}"))
}

/// Build SolidCraft report values from a selected target and injected installed release.
pub fn solidcraft_values(
    target: Option<dutchman_solidcraft::SolidCraftVersion>,
    found: Option<String>,
) -> Value {
    let target = target
        .or_else(|| {
            found
                .as_deref()
                .and_then(|version| version.parse().ok())
                .map(|version: dutchman_solidcraft::SolidCraftVersion| {
                    version.min(Default::default())
                })
        })
        .unwrap_or_default();
    json!({"target": target.minor(), "found": found,
        "known_newest": format!("{}.{}", dutchman_solidcraft::NEWEST_SOLIDCRAFT[0], dutchman_solidcraft::NEWEST_SOLIDCRAFT[1]),
        "status": dutchman_solidcraft::solidcraft_status(target, found.as_deref())})
}

/// The SolidCraft version line shared by single-file and batch text output. A file that
/// failed or was refused writes nothing, so it names no target.
pub fn solidcraft_line(report: &Value) -> Option<String> {
    if report.get("error").is_some_and(|error| !error.is_null()) {
        return None;
    }
    let target = report.pointer("/solidcraft/target")?.as_str()?;
    let found = report
        .pointer("/solidcraft/found")
        .and_then(Value::as_str)
        .map_or_else(
            || "none found".to_owned(),
            |version| format!("found {version}"),
        );
    Some(format!("Target SolidCraft {target} ({found})"))
}

/// SolidCraft's release download page, shared by desktop and CLI notices.
pub const SOLIDCRAFT_DOWNLOAD: &str = "https://github.com/tangency-labs/solidcraft/releases";

/// Where a person reads a report, which decides how they pick an older SolidCraft.
#[derive(Clone, Copy)]
pub enum Reader {
    CommandLine,
    Desktop,
    Web,
}

/// Which SolidCraft the written file takes, in one line: the default target's release when no
/// SolidCraft was found and none was picked; or, for a target older than 0.69, the first step
/// that 0.69 would keep editable, when a step's reason says so.
pub fn release_notice(report: &Value, reader: Reader) -> Option<String> {
    solidcraft_line(report)?;
    let target = report.pointer("/solidcraft/target")?.as_str()?;
    if report
        .pointer("/solidcraft/target_reason")
        .and_then(Value::as_str)
        == Some("no_cli")
    {
        let choose = match reader {
            Reader::CommandLine => {
                "For an older SolidCraft, add --solidcraft-version x.y.z (0.18.2 or newer)."
            }
            // One line in the desktop's results column.
            Reader::Desktop => "For an older one, change Target SolidCraft.",
            Reader::Web => {
                "For an older SolidCraft, enter it as Target SolidCraft version on the upload page."
            }
        };
        return Some(format!(
            "This file needs SolidCraft {target} or newer. {choose}"
        ));
    }
    let named = dutchman_solidcraft::SolidCraftVersion::V0_69_0;
    if report_target_version(target)? >= named {
        return None;
    }
    let needs = format!("SolidCraft {} or newer", named.minor());
    let step = report
        .pointer("/history/features")?
        .as_array()?
        .iter()
        .find(|step| {
            step.get("reason")
                .and_then(Value::as_str)
                .is_some_and(|reason| reason.contains(&needs))
        })?
        .get("name")?
        .as_str()?;
    Some(format!("{needs} would keep the step \"{step}\" editable."))
}

/// A non-blocking notice using the same report values in the CLI and desktop.
pub fn solidcraft_notice(report: &Value) -> Option<String> {
    solidcraft_notice_for(report, Reader::CommandLine)
}

/// [`solidcraft_notice`], worded for where it is read.
pub fn solidcraft_notice_for(report: &Value, reader: Reader) -> Option<String> {
    let release = release_notice(report, reader);
    match (version_notice(report), release) {
        // The step says which history a newer SolidCraft keeps; the general line adds nothing.
        (Some(_), Some(release))
            if report.pointer("/solidcraft/status").and_then(Value::as_str)
                == Some("older_loses_history") =>
        {
            Some(release)
        }
        (Some(general), Some(release)) => Some(format!("{general} {release}")),
        (general, release) => general.or(release),
    }
}

/// What is wrong, or could be better, about the installed SolidCraft.
fn version_notice(report: &Value) -> Option<String> {
    solidcraft_line(report)?;
    if report
        .pointer("/solidcraft/target_reason")
        .and_then(Value::as_str)
        == Some("cli_unreadable")
    {
        let [major, minor, patch] = dutchman_solidcraft::WINDOW_OLDEST;
        return Some(format!("Couldn't read your SolidCraft version; wrote for {major}.{minor}.{patch} so it opens in any supported SolidCraft; some history may be kept as shapes. Re-run to get the full result."));
    }
    let target = report.pointer("/solidcraft/target")?.as_str()?;
    let installed = report.pointer("/solidcraft/found")?.as_str()?;
    let [major, minor] = dutchman_solidcraft::NEWEST_SOLIDCRAFT;
    let [floor_major, floor_minor, floor_patch] = dutchman_solidcraft::OLDEST_SOLIDCRAFT;
    let range = format!("{floor_major}.{floor_minor}.{floor_patch} through {major}.{minor}.x");
    match report.pointer("/solidcraft/status")?.as_str()? {
        "newer" => Some(format!(
            "Found SolidCraft {installed}, newer than the supported range {range}. Designs are written for {target} and open fine in {installed}. If a check fails, install a newer Dutchman. You can also choose a solidcraft-cli in that range."
        )),
        "older_than_target" => dutchman_solidcraft::target_version_notice(
            report_target_version(target)?,
            report.pointer("/solidcraft/found")?.as_str()?,
        ),
        "too_old" => Some(format!("Found SolidCraft {installed}, older than the supported range {range}. Install SolidCraft in that range and choose its solidcraft-cli.")),
        "older_loses_history" => Some(format!("Designs are written for SolidCraft {target}, the version you have. A newer SolidCraft keeps more of their history.")),
        _ => None,
    }
}

/// The report states its target as a minor (`0.60`) or a full version (`0.60.1`).
fn report_target_version(target: &str) -> Option<dutchman_solidcraft::SolidCraftVersion> {
    if let Ok(version) = target.parse() {
        return Some(version);
    }
    let (major, minor) = target.split_once('.')?;
    Some(dutchman_solidcraft::SolidCraftVersion::from_minor(
        major.parse().ok()?,
        minor.parse().ok()?,
    ))
}

/// Add the pre-read estimate and choices, including Standard's actual history decision.
pub fn conversion_choices(report: &mut Value, input: &Path, options: &crate::ConvertOptions) {
    if report.get("solidcraft").is_none() {
        if let (Some(solidcraft), Some(fields)) = (solidcraft_info(options), report.as_object_mut())
        {
            fields.insert("solidcraft".to_owned(), solidcraft);
        }
    }
    crate::identity::add(report);
    let mut choices = options.choices();
    if report
        .get("losses")
        .and_then(Value::as_array)
        .is_some_and(|losses| {
            losses.iter().any(|loss| {
                loss.get("subject").and_then(Value::as_str) == Some("history")
                    && loss
                        .get("message")
                        .and_then(Value::as_str)
                        .is_some_and(|detail| detail.starts_with("feature history left out: "))
            })
        })
    {
        choices.history = false;
    }
    if let Some(fields) = report.as_object_mut() {
        fields.insert(
            "estimate".to_owned(),
            estimate(crate::choices::estimate_with_options(
                input, &choices, options,
            )),
        );
        fields.insert("choices".to_owned(), placement_choices(options, choices));
        // Beside `choices`, not in it: `choices` is the key a journal entry is reused by.
        fields.insert("verify".to_owned(), json!(!options.no_verify));
    }
}

/// The shared estimate representation; null means it could not be pre-read.
pub fn estimate(estimate: Option<crate::choices::Estimate>) -> Value {
    estimate.map_or(Value::Null, |e| {
        json!({"peak_bytes": e.peak_bytes, "seconds": e.seconds, "seconds_exact": e.seconds_exact, "band": e.band,
            "memory_band": e.memory_band, "time_band": e.time_band,
            "history_memory_uncertain": e.history_memory_uncertain})
    })
}

/// The selected placements alongside the effective retention choices.
pub fn placement_choices(
    options: &crate::ConvertOptions,
    choices: crate::choices::Choices,
) -> Value {
    let mut value = choice_values(options.preset, choices);
    if let Some(fields) = value.as_object_mut() {
        fields.insert(
            "part_positions".to_owned(),
            json!(options.effective_part_positions().name()),
        );
        fields.insert(
            "stored_placements".to_owned(),
            json!(options.effective_part_positions() == dutchman_core::PartPositions::FirstPlaced),
        );
    }
    value
}

/// The selected preset and its effective narrowed choices.
pub fn choice_values(preset: crate::choices::Preset, choices: crate::choices::Choices) -> Value {
    json!({"preset": preset.name(), "history": choices.history, "sketches": choices.sketches, "joints": choices.joints})
}

/// Output ids shared with the conversion command, independent of target installation.
pub const PREFLIGHT_TARGETS: [&str; 4] = ["sc", "fcmacro", "fcstd", "dxf"];

/// A bounded scan is advisory; unknown is never a promise of conversion success.
pub fn preflight(forecast: &crate::preflight::Forecast) -> Value {
    let mut value = serde_json::to_value(forecast).unwrap_or(Value::Null);
    if let Some(object) = value.as_object_mut() {
        object.insert("schema".to_owned(), json!(PREFLIGHT));
        object.insert("advisory".to_owned(), json!(true));
        let message = if forecast.stop_reason.is_some() {
            forecast
                .detail
                .as_deref()
                .unwrap_or(forecast.scan.reason.message())
        } else {
            forecast.scan.reason.message()
        };
        object.insert("message".to_owned(), json!(message));
    }
    value
}

/// Shared CLI/MCP result for an Onshape fetch. Never contains the supplied URL or credentials.
pub fn onshape_fetch(result: &crate::onshape::Result<crate::onshape::FetchReport>) -> Value {
    match result {
        Ok(report) => {
            json!({"schema": crate::onshape::SCHEMA, "ok": true, "output": report.output.display().to_string(),
            "notes": report.notes, "title": report.title, "assembly_step_note": report.assembly_step_note, "assembly_step": report.assembly_step.as_ref().map(|path| path.display().to_string()),
            "microversion": report.microversion, "calls": report.calls, "cache_hits": report.cache_hits})
        }
        Err(error) => {
            let mut report = json!({"schema": crate::onshape::SCHEMA, "ok": false,
            "calls": error.calls, "error": {"code": error.kind.code(), "message": error.message}});
            if let (Some(estimate), Some(object)) = (error.estimate, report.as_object_mut()) {
                object.insert("estimated_calls".into(), estimate.into());
            }
            if let (Some((call, problem)), Some(object)) = (
                error.response,
                report.get_mut("error").and_then(Value::as_object_mut),
            ) {
                object.insert("call".into(), call.label().into());
                object.insert("status".into(), json!(problem.status()));
                object.insert("problem".into(), problem.label().into());
                object.insert(
                    "body".into(),
                    json!(problem.body().map(|body| body.label())),
                );
            }
            report
        }
    }
}

#[cfg(test)]
#[allow(clippy::indexing_slicing)]
mod tests {
    #[test]
    fn full_conversion_report_fields_match_documentation() {
        use dutchman_core::*;
        use std::collections::BTreeSet;

        // Synthetic facts only: exercise conditional serializer branches without a CAD
        // file, installed evaluator, network, or machine-dependent discovery.
        let mut report = Report::default();
        report.set_result_note("Synthetic conversion");
        report.board_bodies = Some("file".into());
        report.board_summary = Some("One synthetic component".into());
        report.board_mask = Some("flat".into());
        report.board_variant = Some("test".into());
        report.board_variants = vec!["test".into()];
        report.board_source_inputs = vec![BoardInput {
            path: "board.kicad_pcb".into(),
            sha256: "0".repeat(64),
        }];
        report.board_model_details = json!({
            "board_model_sources": {"embedded":1,"file":0,"project":0,"kicad":0,
                "user":0,"standard":0,"board":0,"missing":1},
            "board_missing_models":[{"designator":"R1","footprint":"test",
                "link":"test.step","fallback":"standard","partial":true}],
            "kicad_install_found":true,"kicad_version_used":"test"
        })
        .as_object()
        .cloned();
        report.record_source_version("1.2.3".into());
        report.set_threads(0, 1);
        report.record_up_axis(
            UpAxisFinding::unknown(UpAxisOrigin::None, "Synthetic unknown axis"),
            Some("Synthetic disagreement".into()),
        );
        report.record_orientation(Orientation::KeepAxes, false);
        report.skip_history_check(1024, 512);
        report.set_verification_tolerances(dutchman_solidcraft::verification_tolerances());
        report.record_verification_checks(json!({"part":"test"}));
        report.record_source_errors(
            vec![SourceError {
                name: "Feature1".into(),
                label: "Test".into(),
                message: Some("Test error".into()),
            }],
            1,
        );
        report.record_missing_links(&["linked.ipt".into()]);
        report.set_completeness(Completeness {
            placed: 1,
            placed_empty: 0,
            unplaced: BTreeMap::new(),
            left_out: vec![LeftOutGroup {
                file: Some("linked.ipt".into()),
                reason: "Not included".into(),
                stage: Stage::Project,
                count: 1,
            }],
        });
        report.set_joints(BTreeMap::from([("fixed".into(), 1)]));
        report.record_part_positions(PartPositions::Smart, PartPositionCounts::default());
        report.saw("Test");
        report.push(Severity::Info, "test", "Synthetic note");
        let mut mapped = feature("extrude", FeatureStatus::Mapped);
        mapped.source_id = Some("feature-1".into());
        mapped.selected_face_ids = vec!["face-1".into()];
        mapped.profile_unverified = true;
        mapped.body_unchecked = true;
        mapped.reapplied = true;
        mapped.final_body = true;
        mapped.inferred = Some(Inferred {
            selection: InferredSelection::ProfileRegion,
            candidates: 2,
            matches: 1,
            against: InferredAgainst::OriginalShape,
            deviation_nm: Some(1),
        });
        let mut blocked = feature("fillet", FeatureStatus::Blocked);
        blocked.reason = Some("feature \"Fillet3\" failed: not supported yet: the blend is larger than the neighbouring faces (site 387)".into());
        blocked.stated = Some(dutchman_core::design_history::StatedFeature {
            kind: "fillet".into(),
            reason: None,
            values: BTreeMap::from([("sets.0.section.size.radius".into(), json!(2.0))]),
            truncated: true,
        });
        report.set_outcome(Outcome {
            mode: Mode::PartialHistory,
            check: Check::Partial("Synthetic stop".into()),
            features: vec![mapped, blocked],
        });
        report.push_part(PartHistory {
            name: "Test".into(),
            check: Check::Verified,
            mapped: 1,
            total: 2,
            rebuilt: 0,
            needing: 2,
            reapplied: 1,
            unchecked: 0,
        });
        report.record_missing_geometry(dutchman_core::MissingGeometry {
            name: "Test".into(),
            faces_missing: 1,
            faces: 6,
            edges_unread: 1,
            open_solids: 1,
            no_volume: 1,
            preview_size: Some(dutchman_core::PreviewSize {
                preview: dutchman_core::Size::from_mm([1.0, 2.0, 4.0]),
                written: dutchman_core::Size::from_mm([1.0, 2.0, 3.0]),
            }),
            preview_area: Some(dutchman_core::PreviewArea {
                preview: dutchman_core::Area::from_mm2(28.0),
                written: dutchman_core::Area::from_mm2(22.0),
                stated: Some(dutchman_core::Area::from_mm2(28.0)),
            }),
            solids: 2,
            bodies_missing: 1,
            bodies: 3,
            unchecked: true,
            volumes: vec![dutchman_core::VolumeDifference {
                body: Some("Lid".into()),
                written: 900.0,
                source: 1000.0,
                from: dutchman_core::ShapeSource::DisplayMesh,
            }],
            missing_bodies: vec![dutchman_core::MissingBody {
                name: "Base".into(),
                reason: Some(dutchman_core::MissingReason::NotClosed),
            }],
            source_file: None,
            unprefixed: None,
        });
        report.record_edge_gaps(vec![dutchman_core::EdgeGap {
            name: "Test".into(),
            edges: 3,
            largest_mm: 0.36,
            needs_a_look: true,
        }]);
        let mut full = Value::Object(success(CONVERT, input(Path::new("test.ipt")), &report));
        full["output"] = json!({"path":"test.sc","format":"solidcraft/23"});
        full["solidcraft"] = solidcraft_values(Some(Default::default()), Some("0.69.0".into()));
        full["choices"] = placement_choices(
            &crate::ConvertOptions::default(),
            crate::ConvertOptions::default().choices(),
        );
        full["verify"] = json!(false);
        full["estimate"] = estimate(None);
        // Round-trip the actual report representation before walking its field paths.
        let serialized = serde_json::to_string(&full).expect("serialize synthetic report");
        let full: Value = serde_json::from_str(&serialized).expect("read synthetic report");
        let mut actual = BTreeSet::new();
        let mut pending = vec![(String::new(), &full)];
        while let Some((path, value)) = pending.pop() {
            if !path.is_empty() {
                actual.insert(path.clone());
            }
            // These payloads have dynamic keys or their own detailed contracts below.
            if matches!(
                path.as_str(),
                "joints"
                    | "completeness.unplaced"
                    | "history.features[].stated.values"
                    | "verification_checks"
                    | "verification_tolerances"
                    | "estimate"
            ) {
                continue;
            }
            match value {
                Value::Object(fields) => {
                    for (key, value) in fields {
                        let child = if path.is_empty() {
                            key.clone()
                        } else {
                            format!("{path}.{key}")
                        };
                        pending.push((child, value));
                    }
                }
                Value::Array(items) => {
                    for item in items {
                        if item.is_object() {
                            pending.push((format!("{path}[]"), item));
                        }
                    }
                }
                _ => {}
            }
        }
        let docs = include_str!("../../../docs/json.md");
        let inventory = docs
            .split("<!-- conversion-fields:start -->")
            .nth(1)
            .expect("conversion field inventory")
            .split("<!-- conversion-fields:end -->")
            .next()
            .expect("inventory end");
        let documented: BTreeSet<String> = inventory
            .lines()
            .filter_map(|line| line.strip_prefix("| `"))
            .map(|line| line.split('`').next().expect("field path").to_owned())
            .collect();
        let missing: Vec<_> = actual.difference(&documented).collect();
        let stale: Vec<_> = documented.difference(&actual).collect();
        assert!(missing.is_empty() && stale.is_empty(),
            "Update docs/json.md and the synthetic fixture together. Missing: {missing:?}; stale: {stale:?}");
    }

    #[test]
    fn conversion_schema_matches_docs_and_has_changelog_entry() {
        let docs = include_str!("../../../docs/json.md");
        let documented_schema = docs
            .lines()
            .find_map(|line| line.strip_prefix("Current conversion report schema: `"))
            .and_then(|line| line.strip_suffix("`."))
            .expect("docs/json.md must declare the current conversion report schema");
        assert_eq!(
            CONVERT, documented_schema,
            "Update docs/json.md with CONVERT"
        );

        let report = success(CONVERT, Value::Null, &Report::default());
        assert_eq!(report["schema"], documented_schema);
        let error = failure(CONVERT, Value::Null, "Could not read the input file.");
        assert_eq!(error["schema"], documented_schema);

        let changelog = docs
            .split_once("### Conversion schema changelog\n")
            .expect("docs/json.md must include the conversion schema changelog")
            .1
            .split("\n##")
            .next()
            .expect("schema changelog section");
        let row_prefix = format!("| `{documented_schema}` | ");
        assert!(
            changelog.lines().any(|line| {
                line.strip_prefix(&row_prefix)
                    .and_then(|changes| changes.strip_suffix('|'))
                    .is_some_and(|changes| !changes.trim().is_empty())
            }),
            "Add a changelog row for {documented_schema} in docs/json.md"
        );
    }

    #[test]
    fn edges_off_their_faces_are_partial_only_when_large() {
        let gap = |largest_mm, needs_a_look| dutchman_core::EdgeGap {
            name: "Cover".into(),
            edges: 4,
            largest_mm,
            needs_a_look,
        };
        let converted = |gap| {
            let mut report = Report::default();
            report.record_edge_gaps(vec![gap]);
            Value::Object(success(CONVERT, input(Path::new("test.ipt")), &report))
        };
        let noted = converted(gap(0.05, false));
        assert_eq!(noted["ok"], true);
        assert!(noted["edge_gaps"].get("message").is_none());
        assert!(incomplete_message(&noted).is_none());

        let mut partial = converted(gap(0.36, true));
        ensure_reason(&mut partial);
        assert_eq!(partial["ok"], false);
        assert_eq!(partial["verification"]["status"], "partial");
        assert_eq!(partial["reason"]["code"], "edges_off_faces");
        assert_eq!(
            partial["reason"]["message"],
            partial["edge_gaps"]["message"]
        );
        let text = crate::present::outcome(&partial);
        assert_eq!(text.matches("lie up to 0.36 mm off").count(), 1, "{text}");
    }

    #[test]
    fn placement_counts_accumulate_and_keep_fallbacks_separate() {
        use dutchman_core::{PartPositionCounts, PartPositions};
        let mut report = Report::default();
        report.record_part_positions(
            PartPositions::Smart,
            PartPositionCounts {
                current: 2,
                first_placed: 3,
                joints: 1,
                bounds: 2,
                ..Default::default()
            },
        );
        let mut nested = Report::default();
        nested.record_part_positions(
            PartPositions::Smart,
            PartPositionCounts {
                displayed: 3,
                derived_holders: 2,
                holder_conflicts: 1,
                first_placed: 2,
                ambiguous: 2,
                ..Default::default()
            },
        );
        report.append(nested);
        let out = success("dutchman.convert/1", Value::Null, &report);
        let counts = &out["part_positions"];
        assert_eq!(counts["mode"], "smart");
        assert_eq!(counts["total"], 10);
        assert_eq!(counts["displayed"], 3);
        assert_eq!(counts["bound_displayed"], 1);
        assert_eq!(counts["derived_holders"], 2);
        assert_eq!(counts["holder_conflicts"], 1);
        assert_eq!(counts["current"], 2);
        assert_eq!(counts["first_placed"], 5);
        assert_eq!(counts["fallbacks"]["joints"], 1);
        assert_eq!(counts["fallbacks"]["bounds"], 2);
        assert_eq!(counts["fallbacks"]["ambiguous"], 2);
    }

    use dutchman_core::FeatureOutcome;

    use super::*;

    #[test]
    fn installed_version_notices_are_pure_and_non_blocking() {
        let [major, minor] = dutchman_solidcraft::NEWEST_SOLIDCRAFT;
        let [floor_major, floor_minor, floor_patch] = dutchman_solidcraft::OLDEST_SOLIDCRAFT;
        let range = format!("{floor_major}.{floor_minor}.{floor_patch} through {major}.{minor}.x");
        let newer = format!("{major}.{}.0", minor + 1);
        let newer_notice = format!("Found SolidCraft {newer}, newer than the supported range {range}. Designs are written for 0.69 and open fine in {newer}. If a check fails, install a newer Dutchman. You can also choose a solidcraft-cli in that range.");
        let old_notice = |found| {
            format!("Found SolidCraft {found}, older than the supported range {range}. Install SolidCraft in that range and choose its solidcraft-cli.")
        };
        let old_17 = old_notice("0.17.9");
        let old_18 = old_notice("0.18.1");
        for (found, status, notice) in [
            (Some(newer.as_str()), "newer", Some(newer_notice.as_str())),
            (Some("0.59.0"), "current", None),
            (Some("0.60.0"), "current", None),
            (Some("0.61.0"), "current", None),
            (Some("0.62.0"), "current", None),
            (Some("0.63.0"), "current", None),
            (Some("0.64.0"), "current", None),
            (Some("0.65.0"), "current", None),
            (Some("0.66.0"), "current", None),
            (Some("0.67.0"), "current", None),
            (Some("0.68.0"), "current", None),
            (Some("0.69.0"), "current", None),
            (Some("0.70.0"), "current", None),
            (Some("0.17.9"), "too_old", Some(old_17.as_str())),
            (Some("0.18.1"), "too_old", Some(old_18.as_str())),
            (Some("0.50.9"), "older_loses_history", Some("Designs are written for SolidCraft 0.50, the version you have. A newer SolidCraft keeps more of their history.")),
            (Some("0.53.2"), "current", None),
            (Some("0.53.9"), "current", None),
            (Some("0.54.1"), "current", None),
            (Some("0.55.0"), "current", None),
            (Some("0.56.0"), "current", None),
            (Some("0.57.0"), "current", None),
            (Some("0.58.0"), "current", None),
            (Some("0.24.0"), "older_loses_history", Some("Designs are written for SolidCraft 0.24, the version you have. A newer SolidCraft keeps more of their history.")),
            (Some("0.25.1"), "older_loses_history", Some("Designs are written for SolidCraft 0.25, the version you have. A newer SolidCraft keeps more of their history.")),
            (Some("0.26.0"), "older_loses_history", Some("Designs are written for SolidCraft 0.26, the version you have. A newer SolidCraft keeps more of their history.")),
            (Some("0.27.1"), "older_loses_history", Some("Designs are written for SolidCraft 0.27, the version you have. A newer SolidCraft keeps more of their history.")),
            (Some("0.53.0"), "current", None),
            (Some("0.18.2"), "older_loses_history", Some("Designs are written for SolidCraft 0.18, the version you have. A newer SolidCraft keeps more of their history.")),
            (None, "none_found", None),
        ] {
            let mut report = json!({"solidcraft": solidcraft_values(None, found.map(str::to_owned))});
            assert_eq!(report["solidcraft"]["status"], status);
            assert_eq!(report["solidcraft"]["known_newest"], format!("{major}.{minor}"));
            assert_eq!(solidcraft_notice(&report).as_deref(), notice);
            report["error"] = json!({"message": "conversion failed"});
            assert!(solidcraft_notice(&report).is_none());
        }
        let report = json!({"solidcraft": solidcraft_values(Some(Default::default()), Some("0.24.0".into()))});
        assert_eq!(report["solidcraft"]["status"], "older_than_target");
        assert!(solidcraft_notice(&report)
            .unwrap()
            .contains("older than 0.69"));
    }

    #[test]
    fn cli_version_lines_are_normalized_like_the_writer() {
        for (line, version) in [
            ("solidcraft-cli 0.53.0", Some("0.53.0")),
            ("solidcraft-cli v0.26.0-beta", Some("0.26.0")),
            ("solidcraft-cli 0.25", Some("0.25.0")),
            ("not a version", None),
        ] {
            assert_eq!(solidcraft_release(line).as_deref(), version);
        }
    }

    #[test]
    fn explicit_target_is_reported_with_verification_off_and_no_cli() {
        let dir = tempfile::tempdir().unwrap();
        let options = crate::ConvertOptions {
            no_verify: true,
            solidcraft: Some(dir.path().join("missing-solidcraft-cli")),
            solidcraft_version: Some("0.25.1".parse().unwrap()),
            ..Default::default()
        };
        let mut report = json!({});
        conversion_choices(&mut report, Path::new("missing.ipt"), &options);
        assert_eq!(
            report["solidcraft"],
            json!({"target": "0.25", "found": null, "known_newest": format!("{}.{}", dutchman_solidcraft::NEWEST_SOLIDCRAFT[0], dutchman_solidcraft::NEWEST_SOLIDCRAFT[1]), "status": "none_found", "target_reason": "explicit"})
        );
    }

    #[cfg(unix)]
    #[test]
    fn explicit_unverified_target_does_not_spawn_for_writer_or_reports() {
        let dir = tempfile::tempdir().unwrap();
        let cli = dir.path().join("solidcraft-cli");
        crate::worker::spawn_retry_tests::write_script(
            &cli,
            "#!/bin/sh\ntouch \"$0.spawned\"\necho 'solidcraft-cli 0.26.0'\n",
        );
        let target = "0.25.1".parse().unwrap();
        let options = crate::ConvertOptions {
            no_verify: true,
            solidcraft: Some(cli.clone()),
            solidcraft_version: Some(target),
            ..Default::default()
        };
        let writer = dutchman_solidcraft::SolidCraftWriter::new()
            .verification(options.verification())
            .target_version(options.solidcraft_version);
        assert_eq!(writer.resolved_version(), target);
        assert_eq!(
            solidcraft_info(&options).unwrap(),
            json!({"target": "0.25", "found": null, "known_newest": format!("{}.{}", dutchman_solidcraft::NEWEST_SOLIDCRAFT[0], dutchman_solidcraft::NEWEST_SOLIDCRAFT[1]), "status": "none_found", "target_reason": "explicit"})
        );
        assert!(options.reported_solidcraft_version().is_none());
        assert!(!dir.path().join("solidcraft-cli.spawned").exists());
    }

    #[test]
    fn unreadable_cli_report_explains_the_safe_target() {
        let report = json!({"solidcraft": {
            "target": "0.54", "found": null, "target_reason": "cli_unreadable"
        }});
        let [major, minor, patch] = dutchman_solidcraft::WINDOW_OLDEST;
        let expected = format!("Couldn't read your SolidCraft version; wrote for {major}.{minor}.{patch} so it opens in any supported SolidCraft; some history may be kept as shapes. Re-run to get the full result.");
        assert_eq!(
            solidcraft_notice(&report).as_deref(),
            Some(expected.as_str())
        );
    }

    #[test]
    fn a_file_for_no_solidcraft_says_which_release_it_needs_once() {
        let report = |found: Option<&str>, reason: &str| {
            let mut solidcraft = solidcraft_values(None, found.map(str::to_owned));
            solidcraft["target_reason"] = json!(reason);
            json!({"solidcraft": solidcraft})
        };
        let [major, minor] = dutchman_solidcraft::DEFAULT_SOLIDCRAFT;
        let needs = format!("This file needs SolidCraft {major}.{minor} or newer.");
        for (reader, choose) in [
            (Reader::CommandLine, "--solidcraft-version"),
            (Reader::Desktop, "change Target SolidCraft"),
            (Reader::Web, "Target SolidCraft version"),
        ] {
            let notice = solidcraft_notice_for(&report(None, "no_cli"), reader).unwrap();
            assert_eq!(notice.matches(&needs).count(), 1, "{notice}");
            assert!(notice.contains(choose), "{notice}");
            assert!(!notice.contains('\n'), "{notice}");
        }
        for (found, reason) in [
            (Some("0.69.0"), "installed_or_cached"),
            (None, "explicit"),
            (Some("0.70.0"), "explicit"),
        ] {
            assert_eq!(
                release_notice(&report(found, reason), Reader::CommandLine),
                None
            );
        }
        // A failed conversion wrote no file.
        let mut failed = report(None, "no_cli");
        failed["error"] = json!({"message": "cannot read"});
        assert_eq!(solidcraft_notice(&failed), None);
    }

    #[test]
    fn an_older_target_names_the_first_step_069_would_keep_editable() {
        let older = |found: Option<&str>, reason: &str| {
            json!({"solidcraft": solidcraft_values(Some("0.60.0".parse().unwrap()), found.map(str::to_owned)),
                "history": {"features": [
                    {"name": "Block", "status": "mapped", "reason": null},
                    {"name": "Wall", "status": "blocked", "reason": reason},
                    {"name": "Rim", "status": "blocked",
                        "reason": "after the first blocking feature"}]}})
        };
        let reason = "no sheet; needs SolidCraft 0.69 or newer";
        let named = "SolidCraft 0.69 or newer would keep the step \"Wall\" editable.";
        assert_eq!(
            solidcraft_notice(&older(None, reason)).as_deref(),
            Some(named)
        );
        assert_eq!(
            solidcraft_notice(&older(Some("0.60.0"), reason)).as_deref(),
            Some(named)
        );
        assert_eq!(solidcraft_notice(&older(None, "not mapped yet")), None);
    }

    #[test]
    fn older_than_target_notice_reads_a_minor_target() {
        let report = json!({"solidcraft": {
            "target": "0.69", "found": "0.52.0", "status": "older_than_target"
        }});
        assert!(solidcraft_notice(&report).is_some(), "report={report}");
    }

    #[test]
    fn solidcraft_versions_report_target_found_and_absence() {
        let target = "0.53.0".parse().unwrap();
        for (found, line) in [
            (
                Some("0.26.0".to_owned()),
                "Target SolidCraft 0.53 (found 0.26.0)",
            ),
            (
                Some("0.53.1".to_owned()),
                "Target SolidCraft 0.53 (found 0.53.1)",
            ),
            (None, "Target SolidCraft 0.53 (none found)"),
        ] {
            let report = json!({"solidcraft": solidcraft_values(Some(target), found.clone())});
            assert_eq!(report["solidcraft"]["target"], "0.53");
            assert_eq!(report["solidcraft"]["found"], json!(found));
            assert_eq!(solidcraft_line(&report).as_deref(), Some(line));
            let mut refused = report.clone();
            refused["error"] = json!({"message": "open it in SolidCraft directly"});
            assert!(solidcraft_line(&refused).is_none());
        }
        assert_eq!(
            solidcraft_values(None, Some("0.26.0".into()))["target"],
            "0.26"
        );
        assert_eq!(solidcraft_values(None, None)["target"], "0.69");
        for to in [
            crate::OutputFormat::Freecad,
            crate::OutputFormat::Fcstd,
            crate::OutputFormat::Dxf,
        ] {
            let mut report = json!({});
            conversion_choices(
                &mut report,
                Path::new("missing.ipt"),
                &crate::ConvertOptions {
                    to,
                    ..Default::default()
                },
            );
            assert!(report.get("solidcraft").is_none());
            assert!(solidcraft_line(&report).is_none());
        }
    }

    #[test]
    fn separate_estimate_bands_keep_legacy_coverage_and_unknown_time() {
        let value = estimate(Some(crate::choices::Estimate {
            peak_bytes: 33_000_000,
            seconds: 1,
            seconds_exact: 0.17,
            band: 0.6,
            memory_band: 0.55,
            time_band: None,
            history_memory_uncertain: false,
        }));
        assert_eq!(value["seconds"], json!(1));
        assert_eq!(value["seconds_exact"], json!(0.17));
        assert_eq!(value["band"], json!(0.6));
        assert_eq!(value["memory_band"], json!(0.55));
        assert!(value["time_band"].is_null());
        let timed = estimate(Some(crate::choices::Estimate {
            peak_bytes: 4_000_000_000,
            seconds: 34,
            seconds_exact: 34.0,
            band: 0.25,
            memory_band: 0.25,
            time_band: Some(0.2),
            history_memory_uncertain: false,
        }));
        assert_eq!(timed["time_band"], json!(0.2));
        assert_eq!(timed["history_memory_uncertain"], json!(false));
        assert!(estimate(None).is_null());
    }

    #[test]
    fn skipped_history_check_survives_nested_reports_without_changing_the_schema() {
        let mut member = Report::default();
        member.skip_history_check(9_450_000_000, 2_000_000_000);
        let mut nested = Report::default();
        nested.append_prefixed(member, "synthetic member");
        let mut report = Report::default();
        report.append(nested);
        let fields = success(CONVERT, serde_json::json!({}), &report);
        assert_eq!(fields["schema"], CONVERT);
        assert_eq!(fields["ok"], true);
        assert_eq!(
            fields["history_check_skipped"]["needed_bytes"],
            9_450_000_000u64
        );
        assert_eq!(
            fields["history_check_skipped"]["available_bytes"],
            2_000_000_000u64
        );
    }

    #[test]
    fn partial_history_is_distinct_from_full_verification() {
        let fields = outcome_fields(&Outcome {
            mode: Mode::PartialHistory,
            check: Check::Partial("2 of 3 features kept; retained features replay".to_owned()),
            features: Vec::new(),
        });
        assert_eq!(fields.get("mode"), Some(&json!("partial_history")));
        assert_eq!(
            fields.get("verification").and_then(|v| v.get("status")),
            Some(&json!("partial"))
        );
    }

    #[test]
    fn a_solidcraft_refusal_is_classified_and_cleaned_in_the_summary() {
        let raw = "feature \"Fillet3\" failed: not supported yet: the blend is larger than the \
                   neighbouring faces (site 387)";
        let fields = outcome_fields(&Outcome {
            mode: Mode::PartialHistory,
            check: Check::Partial(format!("history stopped at {raw} (2 of 3 features kept)")),
            features: vec![FeatureOutcome {
                source_id: None,
                selected_face_ids: Vec::new(),
                fillet_order_evidence: None,
                blend_diagnostics: Vec::new(),
                output: Default::default(),
                name: Some("Fillet3".to_owned()),
                kind: "fillet".to_owned(),
                status: FeatureStatus::Blocked,
                reason: Some(raw.to_owned()),
                ordinal: Some(3),
                variant: Some("fillet, 1 radius group".to_owned()),
                profile_unverified: false,
                body_unchecked: false,
                reapplied: false,
                final_body: false,
                inferred: None,
                stated: None,
            }],
        });
        let fields = Value::Object(fields);
        let clean = "SolidCraft refused feature \"Fillet3\": the blend is larger than the neighbouring faces";
        assert_eq!(
            fields.pointer("/verification/reason"),
            Some(&json!(format!(
                "history stopped at {clean} (2 of 3 features kept)"
            )))
        );
        let row = fields.pointer("/history/features/0").unwrap();
        assert_eq!(row["reason"], json!(clean));
        assert_eq!(row["reason_raw"], json!(raw));
        assert_eq!(row["source"], "solidcraft");
        assert_eq!(row["category"], "fillet-overflows-neighboring-face");
        assert_eq!(
            row["upstream"],
            "https://github.com/tangency-labs/solidcraft/issues/4782"
        );
    }

    #[test]
    fn the_invitation_names_programs_once_when_conversion_fails_or_history_does_not_map() {
        let below = json!({"ok": true, "input": {"program": "Fusion", "path": "secret.f3d"},
            "verification": {"status": "flattened"}, "history": {"mapped": 2, "total": 2}});
        let complete = json!({"ok": true, "input": {"program": "STEP"},
            "verification": {"status": "not_applicable"}, "history": {"mapped": 0, "total": 0}});
        assert!(fixtures_pitch([&complete]).is_none());
        let pitch = fixtures_pitch([&below, &below, &complete]).unwrap();
        assert_eq!(pitch.matches("Want to help").count(), 1);
        assert!(pitch.starts_with("Want to help Dutchman read Fusion better? If you have Fusion,"));
        assert!(
            !pitch.contains("secret")
                && !pitch.contains("read STEP")
                && !pitch.contains("have STEP")
        );
        assert!(pitch.ends_with("Got a file that converts wrong? Please drop it in a DM to Dutchy in our Discord; a STEP export of the exact same design helps too, if you have one."));
        let refused = json!({"ok": false, "input": {"program": "STEP"}});
        assert!(fixtures_pitch([&refused])
            .unwrap()
            .contains("read STEP better?"));
        let full = json!({"ok": true, "input": {"program": "Example"},
            "verification": {"status": "unverified"}, "history": {"mapped": 2, "total": 2}});
        assert!(fixtures_pitch([&full]).is_none());
        let incomplete = json!({"ok": true, "input": {"program": "Inventor"},
            "verification": {"status": "not_applicable"}, "history": {"mapped": 0, "total": 2}});
        assert!(fixtures_pitch([&incomplete])
            .unwrap()
            .contains("read Inventor better?"));
    }

    #[test]
    fn onshape_is_asked_for_its_own_designs_not_recipes() {
        let onshape = json!({"ok": true, "input": {"program": "Onshape"},
            "verification": {"status": "flattened"}, "history": {"mapped": 1, "total": 2}});
        let pitch = fixtures_pitch([&onshape]).unwrap();
        assert!(pitch.starts_with(
            "Want to help Dutchman read Onshape better? Download one of your own Onshape designs"
        ));
        assert!(!pitch.contains("recipes") && !pitch.contains("/volunteer"));
        let fusion = json!({"ok": false, "input": {"program": "Fusion"}});
        let both = fixtures_pitch([&onshape, &fusion]).unwrap();
        assert!(both.starts_with("Want to help Dutchman read Fusion better?"));
        assert!(!both.contains("read Fusion, Onshape") && !both.contains("have Fusion, Onshape"));
        assert_eq!(both.matches("Using Onshape?").count(), 1);
    }

    #[test]
    fn iges_refusals_do_not_invite_test_files_in_single_or_mixed_runs() {
        let iges = error(
            CONVERT,
            input(Path::new("design.igs")),
            &Error::NotSupportedYet {
                format: Format::Iges,
            },
        );
        let creo = error(
            CONVERT,
            input(Path::new("design.prt")),
            &Error::NotSupportedYet {
                format: Format::CreoPart,
            },
        );
        assert!(fixtures_pitch([&iges]).is_none());
        assert_eq!(fixtures_pitch([&iges, &creo]), fixtures_pitch([&creo]));
    }

    #[test]
    fn missing_inserted_designs_lead_the_report_and_every_summary() {
        let mut source = Report::default();
        source.set_completeness(Completeness {
            placed: 1,
            unplaced: [("Panel".into(), 1)].into(),
            ..Completeness::default()
        });
        source.record_missing_inserted_designs(&["Washer".into(), "Nut".into()]);
        let report = Value::Object(success(CONVERT, json!({"path":"assembly.f3d"}), &source));
        let sentence = "2 inserted components come from other Fusion designs that this .f3d \
                        doesn't contain; convert the whole export folder (or its zip) so the \
                        inserted designs come along, or export the assembly as a Fusion \
                        Archive (.f3z) from Fusion's File > Export.";
        assert!(report["verification"]["reason"]
            .as_str()
            .unwrap()
            .starts_with(sentence));
        assert_eq!(report["completeness"]["left_out"][0]["reason"], sentence);
        assert_eq!(report["missing_linked_components"]["count"], 2);
        assert!(crate::batch::line(&report).contains(sentence));
        assert!(completeness_lines(&report)
            .iter()
            .any(|line| line.contains(sentence)));
        assert!(crate::present::incomplete(&report));
        let view = crate::present::FileView::from_report(&report);
        assert_eq!(view.status_word, "Incomplete");
        assert!(view
            .outcome
            .contains("export the assembly as a Fusion Archive (.f3z)"));
    }

    #[test]
    fn missing_links_without_an_assembly_are_counted_and_never_complete() {
        // The design's own bodies make no assembly, so there is no completeness to carry
        // the missing components: the count and sentence still reach every summary.
        let mut source = Report::default();
        source.record_missing_links(&["Pin".into(), "Bracket".into()]);
        let report = Value::Object(success(CONVERT, json!({"path":"assembly.f3z"}), &source));
        let sentence = "2 linked components aren't in this file (Pin, Bracket). In Fusion, \
                        export the assembly as .f3z, or put the linked designs' .f3d files \
                        next to it";
        assert!(report.get("completeness").is_none());
        assert_eq!(
            report["missing_linked_components"],
            json!({
                "count": 2, "message": sentence, "names": ["Pin", "Bracket"],
                "designs": [{"name": "Pin", "copies": 1}, {"name": "Bracket", "copies": 1}],
                "design_count": 2
            })
        );
        assert_eq!(missing_links_message(&report).as_deref(), Some(sentence));
        assert_eq!(completeness_lines(&report), [sentence]);
        assert!(crate::present::incomplete(&report));
        let line = crate::batch::line(&report);
        assert!(line.starts_with("incomplete"), "{line}");
        assert!(line.ends_with(sentence), "{line}");
        let view = crate::present::FileView::from_report(&report);
        assert_eq!(view.status_word, "Incomplete");
        assert_eq!(
            view.outcome.matches(sentence).count(),
            1,
            "{}",
            view.outcome
        );

        let clean = Value::Object(success(
            CONVERT,
            json!({"path":"part.f3d"}),
            &Report::default(),
        ));
        assert!(clean.get("missing_linked_components").is_none());
        assert!(missing_links_message(&clean).is_none());
        assert!(!crate::present::incomplete(&clean));
        assert!(crate::batch::line(&clean).starts_with("converted"));
    }

    #[test]
    fn unproven_positions_make_reports_partial_and_summaries_plain() {
        let mut source = Report::default();
        source.set_completeness(Completeness {
            placed: 1,
            unplaced: [("Panel".into(), 2)].into(),
            ..Completeness::default()
        });
        let report = Value::Object(success(CONVERT, json!({"path":"assembly.f3z"}), &source));
        let message =
            "2 parts couldn't be placed (their position in the archive couldn't be read).";
        assert_eq!(report["verification"]["status"], "partial");
        assert_eq!(report["completeness"]["placed"], 1);
        assert_eq!(report["completeness"]["unplaced"]["Panel"], 2);
        assert_eq!(report["completeness"]["placements"], 3);
        assert!(completeness_lines(&report).contains(&message.to_owned()));
        assert!(crate::batch::line(&report).starts_with("incomplete"));
        assert!(crate::batch::line(&report).contains(message));
        let view = crate::present::FileView::from_report(&report);
        assert_eq!(view.status_word, "Incomplete");
        assert!(view.outcome.contains(message));
    }

    #[test]
    fn losses_are_grouped_by_the_part_they_belong_to() {
        let report = json!({"losses": [
            {"level": "Info", "subject": "history", "message": "flattened: the design carries no feature history"},
            {"level": "Dropped", "subject": "occurrence \"Pin:1\"", "message": "pin.ipt: not found"},
            {"level": "Info", "subject": "history", "message": "base.ipt: flattened: feature \"Fillet1\": fillet is not mapped yet"},
            {"level": "Degraded", "subject": "base.ipt: f3d/material.not-transferred", "message": "Materials were not transferred."},
            {"level": "Degraded", "subject": "sub.iam: arm.ipt: validation", "message": "a check"},
        ]});
        let components = components(&report);
        let names: Vec<Option<&str>> = components.iter().map(|c| c.file.as_deref()).collect();
        // The design first, then the parts with the most that matters: the part not found
        // carries the placement it cost.
        assert_eq!(
            names,
            [None, Some("pin.ipt"), Some("arm.ipt"), Some("base.ipt")]
        );
        assert_eq!(components[1].dropped, 1);
        assert_eq!(
            components[3].summary(),
            "history flattened (feature \"Fillet1\": fillet is not mapped yet); 1 Degraded, 1 Info"
        );
        assert_eq!(
            grouped_lines(&report),
            [
                "losses: 3 in 3 components",
                "  pin.ipt: 1 Dropped",
                "  arm.ipt: 1 Degraded",
                "  base.ipt: history flattened (feature \"Fillet1\": fillet is not mapped yet); 1 Info",
            ]
        );
        let log = full_log(&report, "converted  top.iam -> top.solidcraft");
        assert!(
            log.starts_with(&format!(
                "{}\nconverted  top.iam -> top.solidcraft\n",
                crate::identity::header(&report)
            )),
            "{log}"
        );
        assert!(log.contains("\nbase.ipt: history flattened"), "{log}");
        assert!(log.contains("  Degraded: base.ipt: f3d/material.not-transferred: Materials were not transferred.\n"), "{log}");
    }

    #[test]
    fn an_assembly_says_how_much_of_it_was_placed() {
        let completeness = Completeness {
            placed: 18,
            placed_empty: 0,
            unplaced: Default::default(),
            left_out: vec![dutchman_core::LeftOutGroup {
                file: Some("pin.ipt".to_owned()),
                reason: "pin.ipt: not found at its stored path".to_owned(),
                stage: Stage::Input,
                count: 2,
            }],
        };
        let report = json!({"completeness": completeness_json(&completeness)});
        assert_eq!(report["completeness"]["placements"], 20);
        assert_eq!(report["completeness"]["left_out"][0]["stage"], "input");
        assert_eq!(
            completeness_lines(&report),
            [
                "assembly: 18 of 20 placements placed; 2 left out:",
                "  pin.ipt ×2: not found at its stored path",
            ]
        );
        let whole = Completeness {
            placed: 3,
            placed_empty: 0,
            unplaced: Default::default(),
            left_out: Vec::new(),
        };
        assert_eq!(
            completeness_lines(&json!({"completeness": completeness_json(&whole)})),
            ["assembly: all 3 placements placed"]
        );
        assert!(completeness_lines(&json!({})).is_empty());
    }

    #[test]
    fn both_omission_reasons_share_one_total() {
        let report = json!({
            "missing_linked_components": {"count": 2, "message": "Two linked designs are missing"},
            "completeness": {"placed": 4, "placements": 9, "placed_empty": 0,
                "unplaced": {"Spacer": 3},
                "left_out": [{"file": "Plate", "count": 2, "reason": "not found"}]}
        });
        let lines = completeness_lines(&report);
        assert_eq!(lines[0], "assembly: 4 of 9 placements placed; 5 left out:");
        assert!(lines[1].starts_with("3 parts couldn't be placed"));
        assert_eq!(lines[2], "  Plate ×2: not found");
    }

    #[test]
    fn unproven_positions_do_not_report_ok_after_writing() {
        let mut report = Report::default();
        report.set_completeness(Completeness {
            unplaced: std::collections::BTreeMap::from([("Local components".to_owned(), 3)]),
            ..Completeness::default()
        });
        let fields = success("dutchman.convert/1", json!({}), &report);
        assert_eq!(fields["ok"], false);
        assert_eq!(fields["completeness"]["unplaced"]["Local components"], 3);
    }

    #[test]
    fn empty_placements_are_separate_from_geometry_and_left_out() {
        let counts = Completeness {
            placed: 67,
            placed_empty: 13,
            unplaced: Default::default(),
            left_out: vec![dutchman_core::LeftOutGroup {
                file: Some("pin.ipt".into()),
                reason: "not found".into(),
                stage: Stage::Input,
                count: 8,
            }],
        };
        let report = json!({"ok": true, "completeness": completeness_json(&counts)});
        assert_eq!(report["completeness"]["placements"], 88);
        assert_eq!(report["completeness"]["placed_empty"], 13);
        assert_eq!(counts.left_out_count(), 8);
        assert_eq!(
            completeness_lines(&report)[0],
            "assembly: 67 of 88 placements placed; 13 placed empty; 8 left out:"
        );
        assert_eq!(
            assembly_line(&report).unwrap(),
            "67 of 88 components placed; 13 placed empty, no joints"
        );
        let empty_only = json!({"completeness": {"placed": 0, "placed_empty": 2, "placements": 2, "left_out": []}});
        assert_eq!(
            completeness_lines(&empty_only),
            ["assembly: 0 of 2 placements placed; 2 placed empty"]
        );
    }

    #[test]
    fn an_unchecked_corner_is_marked_and_counts_as_no_rebuilt_step() {
        let mut corner = feature("sheet_metal_corner", FeatureStatus::NotNeeded);
        corner.body_unchecked = true;
        let outcome = outcome_fields(&Outcome {
            mode: Mode::PartialHistory,
            check: Check::Partial("Synthetic stop".into()),
            features: vec![corner],
        });
        let fields = &outcome["history"];
        assert_eq!(fields["features"][0]["body_unchecked"], json!(true));
        assert_eq!(fields["features"][0]["status"], json!("not_needed"));
        assert_eq!(fields["unchecked"], json!(0));
        assert_eq!(fields["rebuilt"], json!(0));
    }

    fn feature(kind: &str, status: FeatureStatus) -> FeatureOutcome {
        FeatureOutcome {
            source_id: None,
            selected_face_ids: Vec::new(),
            fillet_order_evidence: None,
            blend_diagnostics: Vec::new(),
            output: Default::default(),
            name: Some(format!("{kind}1")),
            kind: kind.to_owned(),
            status,
            reason: None,
            ordinal: None,
            variant: None,
            profile_unverified: false,
            body_unchecked: false,
            reapplied: false,
            final_body: false,
            inferred: None,
            stated: None,
        }
    }

    #[test]
    fn history_source_ids_are_present_only_when_available() {
        let absent = feature("extrude", FeatureStatus::Blocked);
        let mut present = absent.clone();
        present.source_id = Some("feature-a".to_owned());
        present.selected_face_ids = vec!["face-a".to_owned(), "face-b".to_owned()];
        let fields = Value::Object(outcome_fields(&Outcome {
            mode: Mode::PartialHistory,
            check: Check::Partial("face not found".to_owned()),
            features: vec![present, absent],
        }));
        assert_eq!(
            fields.pointer("/history/features/0/source_id"),
            Some(&json!("feature-a"))
        );
        assert_eq!(
            fields.pointer("/history/features/0/selected_face_ids"),
            Some(&json!(["face-a", "face-b"]))
        );
        assert!(fields.pointer("/history/features/1/source_id").is_none());
        assert!(fields
            .pointer("/history/features/1/selected_face_ids")
            .is_none());
    }

    #[test]
    fn a_feature_with_an_unread_pick_reports_the_kind_and_values_it_states() {
        let whole = feature("extrude", FeatureStatus::Mapped);
        let mut stopped = feature("native", FeatureStatus::Blocked);
        stopped.reason = Some("its edges are not resolved".to_owned());
        stopped.stated = Some(dutchman_core::design_history::StatedFeature {
            kind: "fillet".to_owned(),
            reason: stopped.reason.clone(),
            values: BTreeMap::from([
                ("sets.0.edges".to_owned(), json!("unread")),
                ("sets.0.section.size.radius".to_owned(), json!(2.0)),
            ]),
            truncated: false,
        });
        let mut cut = stopped.clone();
        if let Some(stated) = &mut cut.stated {
            stated.truncated = true;
        }
        let fields = Value::Object(outcome_fields(&Outcome {
            mode: Mode::PartialHistory,
            check: Check::Partial("stopped".to_owned()),
            features: vec![whole, stopped, cut],
        }));
        let rows = &fields["history"]["features"];
        // A feature read whole has the same fields as before.
        assert!(rows[0].get("stated").is_none());
        assert_eq!(rows[1]["kind"], "native");
        assert_eq!(rows[1]["reason"], "its edges are not resolved");
        let values = json!({"sets.0.edges": "unread", "sets.0.section.size.radius": 2.0});
        assert_eq!(
            rows[1]["stated"],
            json!({"kind": "fillet", "values": values})
        );
        assert_eq!(
            rows[2]["stated"],
            json!({"kind": "fillet", "values": values, "truncated": true})
        );
    }

    #[test]
    fn a_partial_history_names_the_first_feature_not_converted() {
        let mut blocked = feature("hole", FeatureStatus::Blocked);
        blocked.name = Some("Hole 1".to_owned());
        let rows = vec![feature("sketch", FeatureStatus::Mapped), blocked];
        let history = |mode| {
            let fields = outcome_fields(&Outcome {
                mode,
                check: Check::Partial("x".to_owned()),
                features: rows.clone(),
            });
            Value::Object(fields)
        };
        assert_eq!(
            history(Mode::PartialHistory).pointer("/history/rest_imported_from"),
            Some(&json!("Hole 1"))
        );
        assert_eq!(
            history(Mode::History).pointer("/history/rest_imported_from"),
            None
        );
    }

    #[test]
    fn a_note_is_cut_at_its_first_sentence() {
        let long = "the document carries no declaration, so nothing was verified. The document \
                    is read on the residual path. Agreement is consistency.";
        assert_eq!(
            first_sentence(long),
            (
                "the document carries no declaration, so nothing was verified. …".to_owned(),
                true
            )
        );
        let short = "1 record was not written to STEP: configuration=1";
        assert_eq!(first_sentence(short), (short.to_owned(), false));
        let abbreviated = "a frame, e.g. the origin. Then more";
        assert_eq!(first_sentence(abbreviated).0, "a frame, e.g. the origin. …");
    }

    #[test]
    fn stored_geometry_reports_an_import_and_an_info_message() {
        let message =
            "This part holds an imported solid; there is no feature history to bring over";
        let mut report = Report::default();
        report.push(Severity::Info, "feature \"Stored solid\"", message);
        report.set_outcome(Outcome {
            mode: Mode::Import,
            check: Check::NotApplicable(message.to_owned()),
            features: vec![feature("stored_geometry", FeatureStatus::Mapped)],
        });
        let out = Value::Object(success(CONVERT, json!({}), &report));
        assert_eq!(out["mode"], "import");
        assert_eq!(
            out["verification"],
            json!({"status": "not_applicable", "reason": message})
        );
        assert_eq!(out["history"]["mapped"], 1);
        assert_eq!(out["history"]["features"][0]["status"], "mapped");
        assert_eq!(out["losses"][0]["level"], "Info");
        assert_eq!(out["losses"][0]["message"], message);
        assert_eq!(crate::present::outcome(&out), "Geometry without history.");
    }

    #[test]
    fn an_assembly_reports_each_parts_history() {
        let mut report = Report::default();
        report.set_outcome(Outcome {
            mode: Mode::Import,
            check: Check::NotApplicable("no part's history was written".to_owned()),
            features: vec![feature("extrude", FeatureStatus::Blocked)],
        });
        report.push_part(dutchman_core::PartHistory {
            name: "Bracket".to_owned(),
            check: Check::Flattened("feature \"Extrude1\": not mapped yet".to_owned()),
            mapped: 1,
            total: 2,
            rebuilt: 1,
            needing: 2,
            reapplied: 0,
            unchecked: 0,
        });
        report.push_part(dutchman_core::PartHistory {
            name: "Rail".to_owned(),
            check: Check::NotApplicable("the design carries no feature history".to_owned()),
            mapped: 0,
            total: 0,
            rebuilt: 0,
            needing: 0,
            reapplied: 0,
            unchecked: 0,
        });
        let out = Value::Object(success(CONVERT, json!({}), &report));
        assert_eq!(
            out["history"]["parts"],
            json!([
                {"name": "Bracket", "status": "flattened", "reason": "feature \"Extrude1\": not mapped yet", "mapped": 1, "total": 2, "rebuilt": 1, "needing": 2, "reapplied": 0, "unchecked": 0},
                {"name": "Rail", "status": "not_applicable", "reason": "the design carries no feature history", "mapped": 0, "total": 0, "rebuilt": 0, "needing": 0, "reapplied": 0, "unchecked": 0},
            ])
        );
    }

    #[test]
    fn source_version_is_reported_only_when_the_file_records_it() {
        let mut report = Report::default();
        let none = Value::Object(success(CONVERT, json!({}), &report));
        assert!(none.get("source_version").is_none());
        report.record_source_version("25.2.1".to_owned());
        let some = Value::Object(success(CONVERT, json!({}), &report));
        assert_eq!(some["source_version"], "25.2.1");
    }

    #[test]
    fn a_single_part_reports_no_parts() {
        let mut report = Report::default();
        report.set_outcome(Outcome {
            mode: Mode::History,
            check: Check::Verified,
            features: vec![feature("extrude", FeatureStatus::Mapped)],
        });
        let out = Value::Object(success(CONVERT, json!({}), &report));
        assert!(out["history"].get("parts").is_none());
    }

    #[test]
    fn a_written_history_reports_its_features_and_check() {
        let mut report = Report::default();
        report.set_outcome(Outcome {
            mode: Mode::History,
            check: Check::Verified,
            features: vec![
                feature("datum_principal_plane", FeatureStatus::NotNeeded),
                feature("sketch", FeatureStatus::Mapped),
                feature("extrude", FeatureStatus::Mapped),
                feature("fillet", FeatureStatus::LeftOut),
            ],
        });
        let out = Value::Object(success(CONVERT, json!({}), &report));
        assert_eq!(out["mode"], "history");
        assert_eq!(
            out["verification"],
            json!({"status": "verified", "reason": null})
        );
        assert_eq!(out["history"]["mapped"], 3);
        assert_eq!(out["history"]["total"], 3);
        assert_eq!(out["history"]["rebuilt"], 2);
        assert_eq!(out["history"]["needing"], 2);
        assert_eq!(out["history"]["features"][3]["status"], "left_out");
        assert_eq!(out["losses"], json!([]));
    }

    #[test]
    fn verification_checks_are_additive_and_preserve_all_outcomes() {
        let mut report = Report::default();
        let plain = Value::Object(success(CONVERT, json!({}), &report));
        assert!(plain.get("verification_checks").is_none());
        let checks = json!({"part":"Cube", "geometry":{"bodies":[{"source_index":0,"written_index":0,
            "checks":{"volume":{"status":"fail","source":1000,"written":8000,"difference":7000,"tolerance":1},
                "centroid":{"status":"pass","source":[5,5,5],"written":[5,5,5],"difference":0,"tolerance":0.01},
                "manifold":{"status":"not_checked","reason":"No evaluator result"},
                "faces":{"status":"differs","source":6,"written":7},
                "edges":{"status":"info","source":12,"written":12}}}]}});
        report.record_verification_checks(checks.clone());
        let out = Value::Object(success(CONVERT, json!({}), &report));
        assert_eq!(out["schema"], plain["schema"]);
        assert_eq!(out["verification_checks"], json!([checks]));
    }

    #[test]
    fn verification_tolerances_are_reported_only_when_the_writer_states_them() {
        let mut report = Report::default();
        let plain = Value::Object(success(CONVERT, json!({}), &report));
        assert!(plain.get("verification_tolerances").is_none());
        report.set_verification_tolerances(dutchman_solidcraft::verification_tolerances());
        let out = Value::Object(success(CONVERT, json!({}), &report));
        assert_eq!(out["verification_tolerances"]["version"], 1);
        assert_eq!(
            out["verification_tolerances"]["replay"]["volume_relative"],
            dutchman_solidcraft::VOLUME_TOLERANCE
        );
        assert_eq!(
            out["verification_tolerances"]["stored_bodies"]["exact_box_min_mm"],
            0.5
        );
        // A merged part report keeps them.
        let mut whole = Report::default();
        whole.append(report);
        assert!(whole.verification_tolerances().is_some());
    }

    #[test]
    fn a_freecad_difference_uses_the_shared_verification_report() {
        let mut report = Report::default();
        report.set_outcome(Outcome {
            mode: Mode::History,
            check: Check::Differs("part 2 (Bracket): bounding box differs".to_owned()),
            features: Vec::new(),
        });
        let out = Value::Object(success(CONVERT, json!({}), &report));
        assert_eq!(
            out["verification"],
            json!({"status": "differs", "reason": "part 2 (Bracket): bounding box differs"})
        );
    }
    #[test]
    fn an_assembly_line_counts_components_and_joints() {
        let whole = json!({"completeness": {"placed": 41, "placements": 41, "left_out": []},
            "joints": {"revolute": 5, "rigid": 1}});
        assert_eq!(
            assembly_line(&whole).unwrap(),
            "41 components, 6 joints (5 revolute, 1 rigid)"
        );
        let short = json!({"completeness": {"placed": 1, "placements": 2, "left_out": [{}]}});
        assert_eq!(
            assembly_line(&short).unwrap(),
            "1 of 2 components placed, no joints"
        );
        let one = json!({"completeness": {"placed": 1, "placements": 1},
            "joints": {"slider": 1}});
        assert_eq!(
            assembly_line(&one).unwrap(),
            "1 component, 1 joint (1 slider)"
        );
        assert_eq!(assembly_line(&json!({"losses": []})), None);
    }
}

#[cfg(test)]
mod compact_loss_tests {
    use super::*;

    // Built entirely in code from cadmpeg's public synthetic cube, with no native file.
    #[test]
    fn contents_json_matches_golden() {
        use dutchman_core::{FeatureOutcome, FeatureStatus, Model};
        use dutchman_solidcraft::{FeatureVerdict, PartVerdicts, Verdict};

        let ir = cadmpeg_ir::examples::unit_cube().unwrap();
        let mut wire = dutchman_core::ir_wire::to_value(&ir).unwrap();
        wire["geometry"]["bodies"][0]["name"] = json!("Block");
        wire["geometry"]["bodies"][0]["visible"] = json!(false);
        // The parameter belongs to the design layer: a scope of the cube's product definition
        // with an empty timeline, and one length parameter of the scope.
        let definition = wire["model"]["product_definitions"][0]["id"].clone();
        wire["design"]["scopes"] = json!([{"definition": definition, "roots": ["synthetic:design:container#1"],
            "active_arrangements": [], "occurrences": {}, "current": [], "unproduced": []}]);
        wire["design"]["containers"] = json!([{"kind": "ordered", "value": {
            "id": "synthetic:design:container#1", "kind": "timeline",
            "members": [], "folders": [], "rollback": {"kind": "end"}}}]);
        wire["design"]["parameters"] = json!([{
            "id": "synthetic:design:parameter#1", "scope": definition, "position": 0,
            "native_options": {}, "source_settings": {},
            "name": "width",
            "kind": {"kind": "quantity", "value": {"length": 1, "mass": 0, "angle": 0, "time": 0}},
            "unit": [{"symbol": "mm", "power": 1}],
            "definition": {"kind": "expression", "value": {"kind": "source", "value": {
                "dialect": {"kind": "fusion"},
                "tokens": [{"kind": "text", "value": "7 mm"}], "unplaced": []}}},
            "value": {"kind": "number", "value": 7.0}
        }]);
        let model = Model {
            ir: dutchman_core::ir_wire::from_value(wire).unwrap().into(),
            fidelity: None,
            name: "Block".into(),
            source_file: None,
            source_step: None,
            configuration_geometry: Default::default(),
            preview: None,
            linked_copies: Default::default(),
            merge_bodies: false,
            openscad: None,
            assembly: None,
        };
        // Mapping is supplied explicitly: this golden protects the JSON contract,
        // independently of changes to which features the writer supports.
        let parts = [PartVerdicts {
            part: None,
            model: std::borrow::Cow::Borrowed(&model),
            history: None,
            features: vec![FeatureVerdict {
                outcome: FeatureOutcome {
                    source_id: None,
                    selected_face_ids: Vec::new(),
                    output: Default::default(),
                    name: Some("Base".into()),
                    kind: "sketch".into(),
                    status: FeatureStatus::Mapped,
                    reason: None,
                    ordinal: Some(0),
                    variant: None,
                    profile_unverified: false,
                    body_unchecked: false,
                    reapplied: false,
                    final_body: false,
                    inferred: None,
                    stated: None,
                    fillet_order_evidence: None,
                    blend_diagnostics: Vec::new(),
                },
                verdict: Verdict::Mapped,
            }],
        }];
        let value = contents(
            Path::new("synthetic.f3d"),
            &Report::default(),
            &parts,
            "0.43.0",
            None,
        );
        // Compare bytes, not Values: parsing the golden would hide field reordering.
        // Display is also the CLI's compact, single-line JSON serialization.
        let actual = format!("{value}\n");
        let golden = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/contents.json");
        if std::env::var_os("DUTCHMAN_UPDATE_GOLDEN").is_some() {
            std::fs::write(&golden, &actual).unwrap();
        }
        let expected = std::fs::read_to_string(&golden).unwrap();
        assert_eq!(actual, expected, "refresh with DUTCHMAN_UPDATE_GOLDEN=1");
    }

    #[test]
    fn contents_includes_root_and_intermediate_assembly_records_once() {
        use dutchman_core::{Assembly, Format, Model};

        fn assembly(parts: Vec<Model>) -> Assembly {
            Assembly {
                own_part: None,
                parts: parts.into(),
                definitions: Vec::new(),
                identities: Vec::new(),
                placements: Vec::new(),
                joints: Vec::new(),
                left_out: Vec::new(),
                held: Vec::new(),
                joint_notes: Vec::new(),
                stored_placements: Vec::new(),
            }
        }
        fn records(mut model: Model, keys: &[u32]) -> Model {
            let mut wire = dutchman_core::ir_wire::to_value(&model.ir).unwrap();
            let scope = "synthetic:design:product-definition#1";
            let timeline = "synthetic:design:container#1";
            let resolved = json!({"origin": {"x": 0.0, "y": 0.0, "z": 0.0},
                "normal": {"x": 0.0, "y": 0.0, "z": 1.0}, "x_axis": {"x": 1.0, "y": 0.0, "z": 0.0}});
            let features: Vec<_> = keys
                .iter()
                .map(|key| {
                    json!({"id": format!("synthetic:design:feature#{key}"), "name": format!("Plane{key}"),
                        "definition": {"operation": {"kind": "datum", "value": {
                            "element": {"kind": "plane", "value": {"inputs": [], "after": [],
                                "resolved_in": {}, "resolved": resolved}},
                            "native_options": {}, "source_settings": {}}}}})
                })
                .collect();
            let design = &mut wire["design"];
            design["scopes"] = json!([{"definition": scope, "roots": [timeline], "active_arrangements": [],
                "occurrences": {}, "current": [], "unproduced": []}]);
            design["containers"] = json!([{"kind": "ordered", "value": {"id": timeline, "kind": "timeline",
                "members": features.iter().map(|f| json!({"kind": "feature", "value": f["id"]})).collect::<Vec<_>>(),
                "folders": [], "rollback": {"kind": "end"}}}]);
            design["features"] = json!(features);
            design["parameters"] = json!(keys
                .iter()
                .map(|key| json!({
                    "id": format!("synthetic:design:parameter#{key}"), "scope": scope,
                    "name": format!("length{key}"),
                    "kind": {"kind": "quantity", "value": {"length": 1, "mass": 0, "angle": 0, "time": 0}},
                    "unit": [{"symbol": "mm", "power": 1}], "definition": {"kind": "driven"},
                    "value": {"kind": "number", "value": 7.0},
                    "native_options": {}, "source_settings": {}
                }))
                .collect::<Vec<_>>());
            *model.ir = dutchman_core::ir_wire::from_value(wire).unwrap();
            model
        }
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../dutchman-core/tests/fixtures/generated_unit_cube.f3d");
        let cube =
            dutchman_core::read(Format::FusionArchive, &path, &mut Report::default()).unwrap();
        let leaf = records(cube.clone(), &[1]);
        let mut sub = records(cube.clone(), &[1, 2]);
        sub.name = "Sub".into();
        sub.assembly = Some(assembly(vec![leaf.clone()]));
        let mut root = records(cube, &[1, 2, 3]);
        root.name = "Root".into();
        root.assembly = Some(assembly(vec![
            sub,
            Model {
                source_file: Some("other.f3d".into()),
                ..leaf
            },
        ]));
        let writer = dutchman_solidcraft::SolidCraftWriter::new();
        let parts = writer.verdicts(&root);
        let report = contents(&path, &Report::default(), &parts, "0.43.0", Some((2, 2)));
        assert_eq!(report["bodies"]["count"], 2);
        assert_eq!(report["features"]["count"], 4);
        assert_eq!(report["parameters"]["count"], 4);
        for (name, path) in [
            ("Plane2", "assembly: /Root/Sub[1]"),
            ("Plane3", "assembly: /Root"),
        ] {
            let row = report["features"]["items"]
                .as_array()
                .unwrap()
                .iter()
                .find(|row| row["name"] == name)
                .unwrap();
            assert_eq!(row["part"], path);
        }
        for (name, path) in [
            ("length2", "assembly: /Root/Sub[1]"),
            ("length3", "assembly: /Root"),
        ] {
            let row = report["parameters"]["items"]
                .as_array()
                .unwrap()
                .iter()
                .find(|row| row["name"] == name)
                .unwrap();
            assert_eq!(row["part"], path);
        }
    }

    #[test]
    fn contents_lines_list_bodies_verdicts_and_parameters() {
        let report = json!({
            "schema": CONTENTS, "ok": true,
            "input": {"format_name": "Fusion archive (.f3d)"},
            "solidcraft_version": "0.43.0",
            "parts": [{"name": null, "bodies": 1, "features": 2, "parameters": 1, "history_reason": null}],
            "bodies": {"count": 1, "items": [{"part": null, "name": "Body1", "kind": "solid", "hidden": true}]},
            "features": {"count": 2, "verdicts": {}, "items": [
                {"part": null, "ordinal": 0, "kind": "extrude", "name": "Extrude1", "variant": null,
                    "suppressed": false, "verdict": "mapped", "reason": null},
                {"part": null, "ordinal": 1, "kind": "fillet", "name": "Fillet1", "variant": null,
                    "suppressed": true, "verdict": "left_out", "reason": "suppressed in the source"}]},
            "parameters": {"count": 1, "items": [{"part": null, "name": "width", "value": 40.0,
                "unit": "mm", "expression": "40 mm", "feature": "Extrude1"}]},
            "losses": [],
        });
        assert_eq!(
            contents_lines(&report),
            [
                "Fusion archive (.f3d): 1 body, 2 features, 1 parameter; what maps is for SolidCraft 0.43.0",
                "bodies:",
                "  solid \"Body1\" (hidden)",
                "features:",
                "  mapped                 extrude \"Extrude1\"",
                "  left out               fillet \"Fillet1\" (suppressed): suppressed in the source",
                "parameters:",
                "  width = 40.0 mm (40 mm) in \"Extrude1\"",
            ]
        );
    }

    #[test]
    fn repaired_edges_past_twenty_are_counted_in_one_line() {
        let edges = |count: usize| -> Vec<Value> {
            (0..count)
                .map(|edge| {
                    json!({
                        "level": "Degraded", "code": "edge.check-failed",
                        "subject": format!("edge {edge}"),
                        "message": "its curve on face 7 missed the edge's ends by 0.8 mm and was dropped; the edge's 3D curve is used (check geometry_consistency.pcurve-mapped-through-face-surface-misses)"
                    })
                })
                .collect()
        };
        let lines = loss_lines(&edges(20), false);
        assert_eq!(lines.len(), 20);
        assert!(lines[7]
            .0
            .starts_with("Degraded: edge 7: its curve on face 7 missed the edge's ends by 0.8 mm"));
        let mut losses = edges(23);
        losses.push(json!({"level": "Info", "subject": "history", "message": "Another note."}));
        let lines = loss_lines(&losses, false);
        assert_eq!(lines.len(), 22);
        assert_eq!(lines[20].0, "Info: history: Another note.");
        assert_eq!(
            lines[21].0,
            "Degraded: 3 more edges were repaired the same way; --json lists them all"
        );
        assert!(loss_lines(&edges(21), false)[20]
            .0
            .starts_with("Degraded: 1 more edge was repaired"));
        assert_eq!(loss_lines(&losses, true).len(), 24);
    }

    #[test]
    fn face_losses_group_by_reason_and_keep_full_verbose_details() {
        let losses = ["face#1", "face#2", "face#3"].map(|id| json!({
            "level": "Dropped", "subject": "part.f3d: appearance",
            "message": format!("Appearance binding {id} is left out: its target has no written body name or resolved planar interior point")
        }));
        let compact = loss_lines(&losses, false);
        assert_eq!(compact.len(), 1);
        assert!(compact[0].0.contains("3 appearance bindings left out"));
        assert!(compact[0].1);
        let verbose = loss_lines(&losses, true);
        assert_eq!(verbose.len(), 3);
        for (line, id) in verbose.iter().zip(["face#1", "face#2", "face#3"]) {
            assert!(line.0.contains(id));
        }
        let mut different = losses.to_vec();
        different.push(json!({"level":"Dropped", "subject":"part.f3d: appearance", "message":"Appearance binding face#4 is left out: its component has no written geometry"}));
        assert_eq!(loss_lines(&different, false).len(), 2);
        assert_eq!(
            loss_lines(&losses[..1], false)[0],
            loss_line(&losses[0], false)
        );
        let repeated = json!({"level":"Info", "subject":"history", "message":"No feature history was decoded."});
        let mut notes = vec![repeated.clone(), repeated.clone()];
        assert_eq!(loss_lines(&notes, false).len(), 1);
        assert!(loss_lines(&notes, false)[0].0.contains("2 notes:"));
        notes.push(json!({"level":"Dropped", "subject":"history", "message":"No feature history was decoded."}));
        notes.push(json!({"level":"Info", "subject":"other.f3d: history", "message":"No feature history was decoded."}));
        assert_eq!(loss_lines(&notes, false).len(), 3);
        assert_eq!(notes[0], repeated);
    }
}

#[cfg(test)]
mod running_progress_tests {
    use super::*;
    #[test]
    fn running_progress_roundtrips_and_accepts_older_workers() {
        let saved = std::sync::Mutex::new(None);
        let callback = |event| *saved.lock().unwrap() = Some(event);
        let reporter = dutchman_core::Progress::new(&callback);
        let _step = reporter.step(
            dutchman_core::StepKind::Checking,
            Some("Bracket"),
            Some(std::time::Duration::from_secs(120)),
            Some(dutchman_core::progress_words::geometry_limit()),
        );
        let event = saved.lock().unwrap().clone().unwrap();
        let mut record = progress(Path::new("assembly.iam"), event.clone());
        assert_eq!(record["schema"], "dutchman.progress/1");
        assert_eq!(parse_progress(&record), Some(event));
        record.as_object_mut().unwrap().remove("running");
        assert!(parse_progress(&record).unwrap().running.is_none());
    }

    #[test]
    fn feature_progress_roundtrips_and_older_workers_have_none() {
        let saved = std::sync::Mutex::new(None);
        let callback = |event| *saved.lock().unwrap() = Some(event);
        let reporter = dutchman_core::Progress::new(&callback);
        let _step = reporter.step(
            dutchman_core::StepKind::Preparing,
            Some("Bracket"),
            None,
            None,
        );
        let timeline = reporter.features(37);
        timeline.at(29, Some("Extrude 1"));
        let _measuring = reporter.measuring();
        let event = saved.lock().unwrap().clone().unwrap();
        let mut record = progress(Path::new("bracket.f3d"), event.clone());
        assert_eq!(
            record["running"]["feature"],
            json!({"index": 29, "total": 37, "name": "Extrude 1", "measured": true})
        );
        assert_eq!(parse_progress(&record), Some(event));
        record["running"].as_object_mut().unwrap().remove("feature");
        assert!(parse_progress(&record)
            .unwrap()
            .running
            .unwrap()
            .feature
            .is_none());
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod output_link_tests {
    use super::*;

    #[test]
    fn public_history_output_fixture_preserves_existing_fields() {
        let expected: Value =
            serde_json::from_str(include_str!("../tests/fixtures/history-output.json")).unwrap();
        for (index, (ids, method)) in [
            (vec![7], dutchman_core::OutputMatch::Emitted),
            (vec![12, 8], dutchman_core::OutputMatch::Emitted),
            (vec![], dutchman_core::OutputMatch::NoOutput),
            (vec![], dutchman_core::OutputMatch::NotWritten),
        ]
        .into_iter()
        .enumerate()
        {
            let report = Outcome {
                mode: Mode::History,
                check: Check::Unverified("not checked".into()),
                features: vec![dutchman_core::FeatureOutcome {
                    source_id: None,
                    selected_face_ids: Vec::new(),
                    fillet_order_evidence: None,
                    blend_diagnostics: Vec::new(),
                    output: dutchman_core::FeatureOutput { ids, method },
                    name: Some("Feature".into()),
                    kind: "extrude".into(),
                    status: if method == dutchman_core::OutputMatch::NoOutput {
                        FeatureStatus::Blocked
                    } else {
                        FeatureStatus::Mapped
                    },
                    reason: None,
                    ordinal: Some(0),
                    variant: None,
                    profile_unverified: false,
                    body_unchecked: false,
                    reapplied: false,
                    final_body: false,
                    inferred: None,
                    stated: None,
                }],
            };
            let mut source = Report::default();
            source.set_outcome(report);
            let schema = if method == dutchman_core::OutputMatch::NotWritten {
                INSPECT
            } else {
                CONVERT
            };
            let fields = Value::Object(success(schema, Value::Null, &source));
            for key in ["schema", "ok", "input", "mode", "verification", "history"] {
                assert_eq!(fields[key], expected[index][key]);
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod plain_note_tests {
    use super::*;

    fn note(level: &str, code: Option<&str>, subject: &str, message: &str) -> Value {
        json!({"level": level, "code": code, "subject": subject, "message": message})
    }

    fn issue_926_report() -> Value {
        json!({"ok": true, "losses": [
            note("Degraded", Some("inventor/source.kernel-history-unclosed"),
                "inventor/source.kernel-history-unclosed",
                "The kernel carrier's delta_state chain does not frame or close; features have no history states."),
            note("Degraded", Some("inventor/rse.segment-pair-untyped"),
                "inventor/rse.segment-pair-untyped",
                "Retained 1 structurally paired RSe segment without record semantics."),
            note("Info", None, "part positions",
                "0 parts placed as last shown in the original program (0 directly bound, 0 holders derived from displayed children), 0 at current poses, 0 as first placed (smart); first-placement reasons: 0 without a current pose, 0 ambiguous, 0 unsupported, 0 joint checks, 0 bounds checks, 0 inserted-design checks; 0 holder conflicts"),
            note("Info", Some("step/native.source-record-omitted"),
                "step/native.source-record-omitted",
                "67 source-native records were not represented in STEP"),
            note("Info", Some("f3d/new.thing"), "f3d/new.thing", "Words nobody has translated."),
        ]})
    }

    #[test]
    fn the_default_text_view_leads_with_plain_sentences_and_leaves_out_no_effect_notes() {
        let report = issue_926_report();
        let lines: Vec<String> = loss_lines(report["losses"].as_array().unwrap(), false)
            .into_iter()
            .map(|(line, _)| line)
            .collect();
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert!(lines[0].starts_with("Degraded: This part's feature history couldn't be read"));
        assert!(!lines[0].contains("delta_state"));
        // Unknown internal codes wait under Developer details.
        assert_eq!(listed_losses(&report, false).len(), 1);
        assert_eq!(developer_details(&report).len(), 4);
    }

    #[test]
    fn verbose_prints_every_note_raw() {
        let report = issue_926_report();
        let losses = listed_losses(&report, true);
        assert_eq!(losses.len(), 5);
        let lines: Vec<String> = loss_lines(&losses, true)
            .into_iter()
            .map(|(line, _)| line)
            .collect();
        assert!(lines[0].contains(
            "inventor/source.kernel-history-unclosed: The kernel carrier's delta_state chain"
        ));
        assert!(lines[3].contains("step/native.source-record-omitted: 67 source-native"));
    }

    #[test]
    fn the_json_report_keeps_every_note_and_adds_a_summary() {
        let mut report = Report::default();
        report.push_coded(
            Severity::Degraded,
            "inventor/source.kernel-history-unclosed",
            "inventor/source.kernel-history-unclosed",
            "The kernel carrier's delta_state chain does not frame or close",
        );
        report.push_coded(
            Severity::Info,
            "step/native.source-record-omitted",
            "step/native.source-record-omitted",
            "67 source-native records were not represented in STEP",
        );
        report.push(Severity::Info, "joints", "3 joints kept");
        let rows = losses(&report);
        let rows = rows.as_array().unwrap();
        assert_eq!(rows.len(), 3);
        // The existing fields are unchanged.
        assert_eq!(
            rows[0]["message"],
            "The kernel carrier's delta_state chain does not frame or close"
        );
        assert_eq!(rows[0]["code"], "inventor/source.kernel-history-unclosed");
        assert_eq!(rows[0]["level"], "Degraded");
        assert!(rows[0]["summary"]
            .as_str()
            .unwrap()
            .starts_with("This part's feature history couldn't be read"));
        assert_eq!(rows[0]["shown_by_default"], true);
        assert_eq!(rows[1]["shown_by_default"], false);
        // No row covers it: the summary is its own message.
        assert_eq!(rows[2]["summary"], "3 joints kept");
        assert_eq!(rows[2]["shown_by_default"], true);
    }

    #[test]
    fn many_notes_group_by_component_without_the_hidden_ones() {
        let mut list: Vec<Value> = (0..14)
            .map(|n| {
                note(
                    "Info",
                    Some("step/native.source-record-omitted"),
                    "x",
                    &format!("{n} records"),
                )
            })
            .collect();
        list.push(note(
            "Degraded",
            Some("f3d/new.thing"),
            "f3d/new.thing",
            "Words.",
        ));
        let report = json!({"ok": true, "losses": list});
        assert!(listed_losses(&report, false).is_empty());
        assert_eq!(listed_losses(&report, true).len(), 15);
        assert_eq!(grouped_lines(&report), ["losses: 0 in 0 components"]);
        assert_eq!(developer_details(&report).len(), 15);
        assert_eq!(components(&report)[0].losses.len(), 15);
    }

    #[test]
    fn an_unchecked_history_says_what_unverified_means_and_how_to_check() {
        // Checking turned off: the old advice stays.
        let off = json!({"ok": true, "mode": "history", "verify": false,
            "verification": {"status": "unverified"}});
        let app = unverified_history(&off, false).unwrap();
        assert!(app.contains("Check feature history in SolidCraft"));
        assert!(app.contains("not a warning that the history is wrong"));
        assert!(app.contains("STEP export of the same design"));
        let cli = unverified_history(&off, true).unwrap();
        assert!(cli.contains("--no-verify") && cli.contains("STEP export"));
        // With nothing to compare with, the reason says so and there is no advice to add.
        let alone = json!({"ok": true, "mode": "history", "verify": true, "verification":
            {"status": "unverified", "reason": dutchman_freecad::NOT_COMPARED}});
        assert!(unverified_history(&alone, true).is_none());
        // No status at all is unchecked too.
        let bare = json!({"ok": true, "mode": "history", "verify": false});
        assert!(unverified_history(&bare, false).is_some());
        for report in [
            json!({"ok": true, "mode": "history", "verification": {"status": "verified"}}),
            json!({"ok": true, "mode": "history", "verification": {"status": "differs"}}),
            json!({"ok": true, "mode": "import"}),
            json!({"ok": false, "mode": "history"}),
        ] {
            assert!(unverified_history(&report, false).is_none(), "{report}");
        }
    }

    #[test]
    fn a_partial_history_checked_by_solidcraft_never_says_to_drop_no_verify() {
        let partial = |reason: &str, mode: &str| {
            json!({"ok": true, "mode": mode, "verify": true,
                "verification": {"status": "partial", "reason": reason}})
        };
        // Checking on, no STEP beside the file: the kept part was not compared.
        let no_step = partial(
            "history stopped at Fillet1 (2 of 3 features rebuilt); the rest is the imported final shape; prefix unverified: no STEP export to compare with",
            "partial_history",
        );
        let cli = unverified_history(&no_step, true).unwrap();
        assert!(cli.contains("checking was on") && cli.contains("STEP export"));
        assert!(!cli.contains("--no-verify"), "{cli}");
        let app = unverified_history(&no_step, false).unwrap();
        assert!(
            app.contains("Add matching STEP") && !app.contains("turn on"),
            "{app}"
        );
        // Checking on, the kept part replayed: say what was confirmed, never more.
        let replayed = partial(
            "history stopped at Hole1 (2 of 3 features rebuilt); the rest is the imported final shape; retained features replay in SolidCraft; the full history is not verified",
            "partial_history",
        );
        let cli = unverified_history(&replayed, true).unwrap();
        assert!(cli.contains("replayed the features that were kept"));
        assert!(cli.contains("does not say whether they match"), "{cli}");
        let counted = |unchecked: u64, kind: &str| {
            let mut report = replayed.clone();
            report["history"] = json!({"unchecked": unchecked,
                "features": [{"kind": kind, "status": "mapped"}]});
            unverified_history(&report, true).unwrap()
        };
        for count in [1, 2] {
            let note = counted(count, "extrude");
            assert!(
                note.contains(&format!("{count} of them could not be confirmed"))
                    && !note.contains("match"),
                "{note}"
            );
        }
        // Nothing counted is not a match: the check has to say that it compared them.
        for kind in ["extrude", "base_feature"] {
            let note = counted(0, kind);
            assert!(
                note.contains("were not compared with the original"),
                "{note}"
            );
            assert!(!note.contains("match"), "{note}");
        }
        let mut reapplied = replayed.clone();
        reapplied["history"] = json!({"unchecked": 0, "reapplied": 1,
            "features": [{"kind": "hole", "status": "mapped", "reapplied": true}]});
        let note = unverified_history(&reapplied, true).unwrap();
        assert!(
            note.contains("were not compared") && !note.contains("match"),
            "{note}"
        );
        let mut compared = replayed.clone();
        let reason = format!(
            "{}; the bodies they make match the ones the original stores at that point",
            compared["verification"]["reason"].as_str().unwrap()
        );
        compared["verification"]["reason"] = json!(reason);
        compared["history"] = json!({"unchecked": 0,
            "features": [{"kind": "extrude", "status": "mapped"}]});
        assert!(unverified_history(&compared, true)
            .unwrap()
            .contains("match the ones the original stores"));
        let mut finished = compared.clone();
        finished["verification"]["reason"] = json!(format!(
            "{}; the bodies they make match the original's finished bodies",
            replayed["verification"]["reason"].as_str().unwrap()
        ));
        assert!(unverified_history(&finished, true)
            .unwrap()
            .contains("match the original's finished bodies"));
        compared["history"]["parts"] = json!([{"name": "Bracket"}, {"name": "Rail"}]);
        assert!(!unverified_history(&compared, true)
            .unwrap()
            .contains("match"));
        assert!(!counted(0, "sketch").contains("match"));
        assert!(
            !cli.contains("--no-verify") && !cli.contains("STEP export"),
            "{cli}"
        );
        // An assembly whose parts were not all checked.
        let assembly = partial(
            "not every part's history was checked in SolidCraft",
            "history",
        );
        let cli = unverified_history(&assembly, true).unwrap();
        assert!(
            !cli.contains("--no-verify") && cli.contains("checking was on"),
            "{cli}"
        );
        // Checking turned off keeps the old advice, partial or not.
        let mut off = no_step.clone();
        off["verify"] = json!(false);
        assert_eq!(
            unverified_history(&off, true),
            Some(UNVERIFIED_MEANING_CLI.to_owned())
        );
        assert_eq!(
            unverified_history(&off, false),
            Some(UNVERIFIED_MEANING_APP.to_owned())
        );
        // A report that does not say whether checking ran does not claim either.
        let unknown =
            json!({"ok": true, "mode": "history", "verification": {"status": "unverified"}});
        let cli = unverified_history(&unknown, true).unwrap();
        assert!(
            !cli.contains("--no-verify") && !cli.contains("was on"),
            "{cli}"
        );
    }
}

#[cfg(test)]
mod hierarchy_progress_tests {
    use super::*;
    #[test]
    fn worker_progress_preserves_hierarchy_and_accepts_older_workers() {
        let event = dutchman_core::ProgressEvent {
            stage: dutchman_core::Stage::Map,
            elapsed_ms: 100,
            designs_read: 3,
            designs_total: Some(3),
            job: Some(Box::new(dutchman_core::WorkProgress {
                done: 1,
                total: 3,
                work_done: 10,
                work_total: 31,
            })),
            assembly: Some(dutchman_core::AssemblyProgress {
                name: "Box".into(),
                done: 1,
                total: 3,
            }),
            heartbeat: false,
            running: None,
        };
        let mut value = progress(Path::new("Box.f3d"), event.clone());
        assert_eq!(parse_progress(&value), Some(event));
        let object = value.as_object_mut().unwrap();
        object.remove("job");
        object.remove("assembly");
        let old = parse_progress(&value).unwrap();
        assert!(old.job.is_none());
        assert!(old.assembly.is_none());
    }
}

#[cfg(test)]
mod integration_contract_tests {
    #[test]
    fn convert_v1_base_shape() {
        let report = super::success(
            super::CONVERT,
            serde_json::json!({"path": "synthetic.step"}),
            &dutchman_core::Report::default(),
        );
        let actual: std::collections::BTreeMap<_, _> = report
            .iter()
            .map(|(key, value)| {
                (
                    key.as_str(),
                    match value {
                        serde_json::Value::Null => "null",
                        serde_json::Value::Bool(_) => "boolean",
                        serde_json::Value::String(_) => "string",
                        serde_json::Value::Array(_) => "array",
                        serde_json::Value::Object(_) => "object",
                        serde_json::Value::Number(_) => "number",
                    },
                )
            })
            .collect();
        let expected = std::collections::BTreeMap::from([
            ("version", "string"),
            ("commit", "string"),
            ("solidcraft_target", "null"),
            ("os", "string"),
            ("arch", "string"),
            ("schema", "string"),
            ("ok", "boolean"),
            ("input", "object"),
            ("losses", "array"),
        ]);
        assert_eq!(actual, expected);
    }
}

#[cfg(test)]
mod missing_first_tests {
    use super::*;
    #[test]
    fn missing_bodies_precede_named_changes_and_ids_fold_without_changing_json() {
        let report = json!({"ok": true, "losses": [
            {"level":"Degraded", "subject":"face 42", "message":"surface changed"},
            {"level":"Degraded", "subject":"feature \"Fillet\"", "message":"radius changed"},
            {"level":"Dropped", "subject":"body \"Pin\"", "message":"no writable geometry"},
            {"level":"Degraded", "subject":"body \"Shell\"", "message":"open shell"}
        ]});
        let original = report.clone();
        let listed = listed_losses(&report, false);
        assert_eq!(listed.len(), 3);
        assert_eq!(listed[0]["subject"], "body \"Pin\"");
        assert_eq!(listed[1]["subject"], "body \"Shell\"");
        let view = crate::present::FileView::from_report(&report);
        assert_eq!(view.developer_details.len(), 1);
        assert!(view.components[0].lines[0].text.contains("Pin"));
        let log = full_log(&report, "converted");
        assert!(log.find("Pin").unwrap() < log.find("Fillet").unwrap());
        assert!(log.contains("Developer details (1)\n  Degraded: face 42: surface changed\n"));
        assert_eq!(report, original);
        assert_eq!(listed_losses(&report, true).len(), 4);
    }
    #[test]
    fn flattened_info_is_only_in_the_outcome() {
        let report = json!({"mode":"import","losses":[{"level":"Info","subject":"history","message":"flattened: the design carries no feature history"}]});
        assert!(listed_losses(&report, false).is_empty());
        assert_eq!(listed_losses(&report, true).len(), 1);
        assert!(crate::present::outcome(&report).contains("the design carries no feature history"));
    }

    #[test]
    fn raw_internal_notes_fold_at_every_severity_but_summaries_stay() {
        for level in ["Info", "Degraded", "Dropped"] {
            for (subject, message) in [
                ("inventor/source.new", "record"),
                ("history", "delta_state chain"),
                ("history", "kernel carrier"),
            ] {
                assert!(developer_detail(
                    &json!({"level":level,"subject":subject,"message":message})
                ));
            }
        }
        let report = json!({"losses":[{"level":"Degraded","code":"inventor/source.kernel-history-unclosed","subject":"history","message":"kernel carrier"}]});
        assert_eq!(listed_losses(&report, false).len(), 1);
        assert_eq!(developer_details(&report).len(), 1);
        assert!(crate::present::FileView::from_report(&report)
            .details
            .is_empty());
    }
    #[test]
    fn only_internal_changed_subjects_fold() {
        for subject in ["face 1", "edge#2", "f3d:model:face#123:0"] {
            assert!(developer_detail(
                &json!({"level":"Degraded","subject":subject})
            ));
            assert!(developer_detail(
                &json!({"level":"Dropped","subject":subject})
            ));
        }
        for subject in [
            "body \"Body 1\"",
            "feature \"face 1\"",
            "face plate",
            "history",
        ] {
            assert!(!developer_detail(
                &json!({"level":"Degraded","subject":subject})
            ));
        }
    }
}
