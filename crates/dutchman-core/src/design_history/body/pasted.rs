//! Fusion's pastes of bodies. A copy is rebuilt from its source only where the stored states
//! prove that source (`StateIndex::paste`). A body pasted into another component has no source
//! in the part it lands in, so there it is a stored body. A cut body also has to leave the
//! component it came from. A copy whose source is not proven is a stored body too, where the
//! stored states still show which bodies the step made.

use std::collections::BTreeSet;

use serde_json::{json, Value};

use super::super::json::{kind, payload, text};
use super::super::Plan;

/// The option cadmpeg states where a paste takes its source bodies out of the design.
const REMOVED: &str = "f3d:source_removed";
/// The bodies such a paste moved, where its results are not in the final geometry.
const MOVED: &str = "f3d:moved_body_suffixes";

const CUT_ELSEWHERE: &str =
    "a body cut and pasted into another component is not supported yet outside that component";
/// Why a step that moves a body within one component is refused.
pub(crate) const CUT_WITHIN: &str =
    "it takes a body out of its component and puts one in, which is not supported yet; use Move in the source design";

/// The setting that carries what the whole design knows of a paste into a part of it: why the
/// bodies of a stored step stand in for a copy, or [`COPY_PLACE_OPEN`] on a copy.
pub(crate) const NOTE: &str = "dutchman:paste";
/// Says that the stored bodies of a copy cannot stand in for it, as they may be stated in the
/// coordinates of another component.
pub(crate) const COPY_PLACE_OPEN: &str = "open place";

/// What [`NOTE`] says on `operation`.
pub(in super::super) fn note(operation: &Value) -> Option<&str> {
    payload(operation)
        .get("source_settings")?
        .get(NOTE)?
        .pointer("/value/value")?
        .as_str()
}

/// Whether `row`, a copy in the history of the whole design, has no stored bodies to stand in.
pub(crate) fn place_is_open(row: &Value) -> bool {
    row.pointer("/definition/value/value/stored").is_none()
}

/// Whether the operation is Fusion's Copy/Paste Bodies.
pub(in super::super) fn is_copy(feature: &str, operation: &Value) -> bool {
    feature.starts_with("f3d:") && kind(operation) == Some("extract")
}

/// Whether the operation takes its source bodies away. A reader that doesn't say so may still
/// have a source that goes, so `false` proves nothing: the stored states can show it.
pub(crate) fn is_cut(operation: &Value) -> bool {
    let options = operation.pointer("/value/native_options");
    let option = |key: &str| options.and_then(|options| options.get(key));
    option(MOVED).is_some()
        || option(REMOVED).is_some_and(|option| {
            option.pointer("/value/value").and_then(Value::as_bool) != Some(false)
        })
}

/// The selection a paste copies or moves.
fn source(value: &Value) -> Option<&Value> {
    value
        .get("source")
        .or_else(|| value.pointer("/origin/source"))
}

fn named(selection: &Value) -> Option<&Vec<Value>> {
    selection
        .get("picks")
        .filter(|picks| kind(picks) == Some("named"))
        .and_then(|picks| payload(picks).as_array())
}

/// How many bodies a paste picks as its sources, also where a pick is not resolved. `None` when
/// the source is not read as a list of picks.
pub(in super::super) fn picked(operation: &Value) -> Option<usize> {
    source(payload(operation)).and_then(named).map(Vec::len)
}

/// The bodies a paste takes as its sources, each resolved to one.
pub(crate) fn sources(operation: &Value) -> Result<Vec<String>, String> {
    const UNRESOLVED: &str = "its source body is not resolved, which is not supported yet";
    let value = payload(operation);
    let picks = source(value)
        .filter(|source| source.pointer("/at/kind").and_then(Value::as_str) == Some("input"))
        .and_then(named)
        .ok_or(UNRESOLVED)?;
    super::check_count(picks)?;
    picks
        .iter()
        .map(|pick| {
            // The pick's context says which occurrence of the source's component it was made on. A
            // body is the same in each, and the stored states show its component and place.
            let known = ["target", "resolved", "native", "context"];
            super::super::ops::refuse_stated(pick, &known, &[])?;
            match pick
                .get("resolved")
                .and_then(Value::as_array)
                .map(Vec::as_slice)
            {
                Some([body]) if kind(body) == Some("body") => payload(body)
                    .as_str()
                    .map(str::to_owned)
                    .ok_or_else(|| UNRESOLVED.to_owned()),
                _ => Err(UNRESOLVED.to_owned()),
            }
        })
        .collect()
}

/// The reason `why` a paste is no copy, for a note on a step that was written all the same.
fn cause(why: &str) -> &str {
    if why == super::super::states::SEVERAL {
        return "it copies several bodies at once";
    }
    let cause = why
        .strip_suffix(", which is not supported yet")
        .or_else(|| why.strip_suffix("; this is not supported yet"))
        .unwrap_or(why);
    if cause.contains("not supported") {
        "its source body is not read"
    } else {
        cause
    }
}

/// The row of a step that inserts the bodies `made` as they are stored, and why it does so
/// instead of copying their source, where that is what the source design does.
fn as_stored(made: &[String], unsourced: Option<&str>) -> Value {
    let mut value = json!({"bodies":{"kind":"resolved",
        "value":{"bodies":made,"native":"design stored bodies"}}});
    if let (Some(why), Some(fields)) = (unsourced, value.as_object_mut()) {
        fields.insert("unsourced".into(), json!(why));
    }
    json!({"kind":"base_feature","value":value})
}

/// The row of a Copy/Paste Bodies: a copy in place of its source, or, in another component or
/// where the source is not proven, the bodies as they are stored. A copy names its stored bodies
/// too, for a writer that has no source body to copy.
pub(super) fn copy(value: &Value, feature: &str, plan: &Plan) -> Result<Value, String> {
    super::super::ops::refuse_stated(
        value,
        &["source", "native_options", "source_settings"],
        &[("reversed", "a reversal of its copy")],
    )?;
    let operation = plan
        .features
        .get(feature)
        .and_then(|row| row.pointer("/definition/operation"))
        .ok_or("its operation is missing")?;
    if is_cut(operation) {
        return Err(CUT_WITHIN.into());
    }
    let paste = plan
        .pastes
        .get(feature)
        .ok_or("the states around this copy are not stored")?;
    let shown = match (&paste.shown, &paste.stored) {
        (Ok(shown), _) => shown,
        (Err(why), Some(made)) => return Ok(as_stored(made, Some(cause(why)))),
        (Err(why), None) => return Err(why.clone()),
    };
    if shown.elsewhere {
        return Ok(as_stored(&shown.made, None));
    }
    let state = plan
        .input_topologies
        .iter()
        .find(|state| super::super::implicit_input_of(state, feature))
        .and_then(|state| state.get("id"))
        .ok_or("its input topology is missing")?;
    let mut row = json!({
        "bodies":{"kind":"historical","value":{"state":state,"bodies":sources(operation)?}},
        "copies":1,"translation":super::super::json::xyz([0.0; 3])});
    // A slice doesn't see the steps of other parts, so the whole design says it there.
    let stored = if plan.sliced {
        note(operation).is_none().then_some(&shown.made)
    } else {
        paste.stored.as_ref()
    };
    if let (Some(made), Some(fields)) = (stored, row.as_object_mut()) {
        fields.insert("stored".into(), json!(made));
    }
    Ok(json!({"kind":"move_body","value":row}))
}

/// Why a cut and paste of bodies stops the history of the design as a whole. In the part the
/// bodies land in, [`kept_copy`] turns it into stored bodies.
pub(in super::super) fn cut_refusal(operation: &Value, feature: &str, plan: &Plan) -> String {
    let Some(paste) = plan.pastes.get(feature) else {
        return "the states around this paste are not stored".to_owned();
    };
    match &paste.shown {
        Ok(shown) if !shown.elsewhere => CUT_WITHIN.to_owned(),
        Ok(shown) => {
            let made: BTreeSet<&str> = shown.made.iter().map(String::as_str).collect();
            let stated: BTreeSet<&str> = stated_bodies(operation).collect();
            if made == stated {
                CUT_ELSEWHERE.to_owned()
            } else {
                "the stored states show other new bodies than this paste states".to_owned()
            }
        }
        Err(reason) => reason.clone(),
    }
}

fn stated_bodies(operation: &Value) -> impl Iterator<Item = &str> {
    payload(operation)
        .get("bodies")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
}

/// What a part keeps of a pasted body's step, as the history of the whole design proves it.
pub(crate) enum KeptCopy {
    /// The bodies the step made in another component than their sources'. The part keeps them as
    /// stored bodies: it holds neither the sources nor the owners.
    Stored(Vec<String>),
    /// The bodies the step made, and why it is not proven which bodies they are copies of. The
    /// part keeps them as stored bodies and reports it.
    Unsourced(Vec<String>, String),
    /// The step as it is: it makes these bodies beside their sources.
    Copied(Vec<String>),
    /// The states of the whole design do not prove the step. Those of the part, which state no
    /// owners, must not decide otherwise.
    Unproven,
}

/// Reads what `row`, the step `feature` in the history of the whole design, says of a paste
/// of bodies. `None` for any other step.
pub(crate) fn kept_copy(feature: &str, operation: &Value, row: &Value) -> Option<KeptCopy> {
    if is_cut(operation) {
        let projected = row
            .pointer("/definition/value")
            .map_or(&Value::Null, payload);
        let proven = text(projected, "projection_reason") == Some(CUT_ELSEWHERE);
        return Some(if proven {
            KeptCopy::Stored(stated_bodies(operation).map(str::to_owned).collect())
        } else {
            KeptCopy::Unproven
        });
    }
    if !is_copy(feature, operation) {
        return None;
    }
    let listed = |rows: Option<&Value>| -> Vec<String> {
        rows.and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect()
    };
    let projected = row.pointer("/definition/value").unwrap_or(&Value::Null);
    Some(match kind(projected) {
        Some("base_feature") => {
            let made = listed(projected.pointer("/value/bodies/value/bodies"));
            match text(payload(projected), "unsourced") {
                Some(why) => KeptCopy::Unsourced(made, why.to_owned()),
                None => KeptCopy::Stored(made),
            }
        }
        Some("move_body") => KeptCopy::Copied(listed(row.get("outputs"))),
        _ => KeptCopy::Unproven,
    })
}
