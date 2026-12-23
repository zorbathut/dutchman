//! Which of the settings an Onshape hole keeps without a design field change the hole that is
//! written.

use serde_json::{Map, Value};

use super::json::records_dependencies;

const UNKNOWN: &str = "the reader left a setting of this hole unread and does not name it; not \
                       supported yet";

fn settings(feature: &Value) -> Option<&Map<String, Value>> {
    feature
        .pointer("/definition/operation/value/source_settings")
        .and_then(Value::as_object)
}

fn not_read(names: &[&str]) -> String {
    format!(
        "the reader does not read its hole setting {}; not supported yet",
        names.join(", ")
    )
}

/// Why a hole the reader marks as leaving something unstated cannot be written. `None` when
/// every setting it keeps has no effect on this hole.
pub(super) fn refusal(feature: &Value) -> Option<String> {
    let Some(settings) = settings(feature) else {
        return Some(UNKNOWN.into());
    };
    let mut named = false;
    let mut changing = Vec::new();
    for (key, setting) in settings {
        // The reader keeps the record's version and dependencies whether or not it reads them,
        // so they do not name what was left unread.
        if records_dependencies(key) {
            continue;
        }
        let Some(control) = key.strip_prefix("onshape:") else {
            continue;
        };
        if control == "asVersion" {
            continue;
        }
        named = true;
        let value = setting.pointer("/value/value");
        let harmless = match control {
            // What the dialog displays, and which record layout it is.
            "showTappedDepth" | "showThreadClass" | "isV2" => true,
            // The hole is written from its sketch plane, one way. That is the sketch start
            // (`true`). The part start (`false`) is written the same way, as the reader writes
            // `startStyle` PART: the sketch is taken to lie where the hole enters the part.
            "startFromSketch" => value.and_then(Value::as_bool).is_some(),
            "startStyle" => matches!(value.and_then(Value::as_str), Some("SKETCH" | "PART")),
            _ => false,
        };
        if !harmless {
            changing.push(control);
        }
    }
    // Without a single named setting, nothing says which one was not read.
    if !named {
        return Some(UNKNOWN.into());
    }
    (!changing.is_empty()).then(|| not_read(&changing))
}

/// The parameters a clause of an unprojected-parameter note names.
fn clause_parameters(clause: &str) -> Vec<&str> {
    // The design states the evaluated flat bottom; only the formula is not bound.
    if clause.ends_with("omits its angle formula binding") {
        return Vec::new();
    }
    if let Some(rest) = clause.strip_prefix("parameters ") {
        return rest
            .split_once(" have no projected design field")
            .map(|(names, _)| names.split(", ").collect())
            .unwrap_or_default();
    }
    clause
        .strip_prefix("parameter ")
        .and_then(|rest| rest.split(' ').next())
        .into_iter()
        .collect()
}

/// Why a hole stops when the reader's note names a setting that the hole does not keep: the
/// reader could not store its value, so nothing shows that it leaves the shape alone.
pub(crate) fn unstored_control(detail: &str, feature: &Value) -> Option<String> {
    feature.get("unstated")?;
    if feature
        .pointer("/definition/operation/kind")
        .and_then(Value::as_str)
        != Some("hole")
    {
        return None;
    }
    let settings = settings(feature)?;
    let (clauses, _) = detail.rsplit_once("; subject: ")?;
    let missing: Vec<&str> = clauses
        .split("; ")
        .flat_map(clause_parameters)
        .filter(|name| !settings.contains_key(&format!("onshape:{name}")))
        .collect();
    (!missing.is_empty()).then(|| not_read(&missing))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]
    use super::*;
    use serde_json::json;

    fn hole(extent: &str, controls: &[(&str, Value)]) -> Value {
        let settings: serde_json::Map<String, Value> = controls
            .iter()
            .map(|(name, value)| {
                let kind = if value.is_boolean() { "bool" } else { "text" };
                (
                    format!("onshape:{name}"),
                    json!({"kind": kind, "value": {"kind": "literal", "value": value}}),
                )
            })
            .collect();
        json!({"definition": {"operation": {"kind": "hole", "value": {
            "extent": {"kind": extent}, "source_settings": settings}}}})
    }

    #[test]
    fn settings_without_effect_on_this_hole_do_not_stop_it() {
        let version = ("asVersion", json!("V1"));
        let display = ("showTappedDepth", json!(true));
        for extent in ["amount", "through_all"] {
            for start in [
                ("startFromSketch", json!(true)),
                ("startFromSketch", json!(false)),
                ("startStyle", json!("SKETCH")),
                ("startStyle", json!("PART")),
            ] {
                let feature = hole(extent, &[version.clone(), display.clone(), start]);
                assert_eq!(refusal(&feature), None);
            }
        }
    }

    #[test]
    fn an_unknown_setting_or_none_at_all_stops_the_hole() {
        assert!(
            refusal(&hole("through_all", &[("tapClearance", json!(true))]))
                .unwrap()
                .contains("tapClearance")
        );
        assert_eq!(refusal(&hole("through_all", &[])), Some(UNKNOWN.to_owned()));
        let only_bookkeeping = [
            ("asVersion", json!("V1")),
            ("dependency_operation_ids", json!("F1")),
            ("dependency_feature_ids", json!("F2")),
        ];
        assert_eq!(
            refusal(&hole("amount", &only_bookkeeping)),
            Some(UNKNOWN.to_owned())
        );
    }

    #[test]
    fn a_noted_setting_that_the_hole_does_not_keep_stops_it_by_name() {
        let mut feature = hole("amount", &[("showTappedDepth", json!(true))]);
        feature["unstated"] = json!("members");
        let note =
            "parameters showTappedDepth, scope have no projected design field; subject: Bore";
        assert_eq!(unstored_control(note, &feature), Some(not_read(&["scope"])));
        let kept = "parameter showTappedDepth has no projected design field; subject: Bore";
        assert_eq!(unstored_control(kept, &feature), None);
        let formula = "parameter tipAngle keeps an evaluated flat bottom and omits its angle \
                       formula binding; subject: Bore";
        assert_eq!(unstored_control(formula, &feature), None);
        feature.as_object_mut().unwrap().remove("unstated");
        assert_eq!(unstored_control(note, &feature), None);
    }
}
