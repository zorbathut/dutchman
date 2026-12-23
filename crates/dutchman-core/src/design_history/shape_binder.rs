//! FreeCAD shape binders of a datum plane. The design layer states a binder as a linked copy of
//! stored geometry. A copy of a construction plane holds no solid, so the history keeps it as the
//! construction helper the mapper knows, not as a base feature that imports a body. The mapper
//! reads a `shape` binder as a plain copy of its source. A `SubShapeBinder` is one only while
//! none of its settings can move, reshape or detach the copy.

use std::collections::BTreeMap;

use serde_json::{json, Value};

use super::json::{kind, payload, text};

/// The one option a `ShapeBinder` states.
const TRACE_SUPPORT: &str = "fcstd:TraceSupport";

/// The helper row and dependency of the `stored` operation of `feature`, where it is a FreeCAD
/// binder whose one source is a datum plane. `features` are the design's features by id.
pub(super) fn project(
    stored: &Value,
    feature: &str,
    features: &BTreeMap<String, &Value>,
) -> Option<(Value, Vec<String>)> {
    // The link's fields sit beside the origin's kind.
    let origin = stored.get("origin")?;
    if !feature.starts_with("fcstd:") || kind(origin) != Some("linked") {
        return None;
    }
    let picks = origin.pointer("/source/picks")?;
    if kind(picks) != Some("named") {
        return None;
    }
    let mut sources = payload(picks).as_array()?.iter().map(source);
    let first = sources.next()??;
    if !sources.all(|other| other == Some(first)) || !is_datum_plane(features.get(first)?) {
        return None;
    }
    let options = stored.get("native_options").and_then(Value::as_object);
    let unset = |key: &str| origin.get(key).is_none_or(Value::is_null);
    // A frozen copy (`associative` false) may no longer match its source.
    let associative = origin.get("associative").and_then(Value::as_bool);
    let shape = options.is_none_or(|options| {
        options
            .iter()
            .all(|(key, option)| keeps_the_copy(key, option))
    }) && stored
        .get("source_settings")
        .and_then(Value::as_object)
        .is_none_or(|settings| settings.keys().all(|key| is_display_setting(key)))
        && associative != Some(false)
        && unset("transform")
        && unset("scale")
        && unset("state");
    let trace_support = options
        .and_then(|options| options.get(TRACE_SUPPORT))
        .is_some_and(|option| {
            option.pointer("/value/value").and_then(Value::as_bool) != Some(false)
        });
    Some((
        json!({"kind":"binder","value":{
            "sources":[{"target":{"feature":first}}],
            "construction":{
                "kind": if shape { "shape" } else { "sub_shape" },
                "trace_support": trace_support,
            },
        }}),
        vec![first.to_owned()],
    ))
}

/// Whether a binder option leaves the copy of a plane where its source is.
fn keeps_the_copy(key: &str, option: &Value) -> bool {
    let flag = || option.pointer("/value/value").and_then(Value::as_bool);
    let number = || option.pointer("/value/value").and_then(Value::as_f64);
    match key {
        // The offset settings act only on an offset, which must be zero.
        TRACE_SUPPORT
        | "fcstd:MakeFace"
        | "fcstd:Context"
        | "fcstd:OffsetFill"
        | "fcstd:OffsetOpenResult"
        | "fcstd:OffsetIntersection"
        | "fcstd:OffsetJoinType" => true,
        "fcstd:Offset" => number() == Some(0.0),
        "fcstd:Relative" => flag() == Some(true),
        "fcstd:Fuse" => flag() == Some(false),
        "fcstd:BindCopyOnChange" => number() == Some(0.0),
        // `BindMode` is stated here only for a detached copy.
        _ => false,
    }
}

/// Settings of the program's tree and loading, which change no geometry.
fn is_display_setting(key: &str) -> bool {
    matches!(key, "fcstd:ClaimChildren" | "fcstd:PartialLoad")
}

/// The feature one pick reads: a datum, a feature's result, or a sub-element within a feature.
fn source(pick: &Value) -> Option<&str> {
    let target = pick.get("target")?;
    match kind(target)? {
        "datum" => text(payload(target), "feature"),
        "feature" | "feature_result" => payload(target).as_str(),
        "native" => {
            let within = payload(target).get("within")?;
            (kind(within) == Some("feature"))
                .then(|| payload(within).as_str())
                .flatten()
        }
        _ => None,
    }
}

fn is_datum_plane(feature: &Value) -> bool {
    feature
        .pointer("/definition/operation")
        .is_some_and(|operation| {
            kind(operation) == Some("datum")
                && operation
                    .pointer("/value/element/kind")
                    .and_then(Value::as_str)
                    == Some("plane")
        })
}

#[cfg(test)]
#[allow(clippy::indexing_slicing)]
mod tests {
    use super::*;

    const BINDER: &str = "fcstd:design:feature#Binder";
    const PLANE: &str = "fcstd:design:feature#Plane";

    fn source(element: &str) -> Value {
        json!({"definition":{"operation":{"kind":"datum","value":{
            "element":{"kind":element}}}}})
    }

    fn features(source: &Value) -> BTreeMap<String, &Value> {
        BTreeMap::from([(PLANE.to_owned(), source)])
    }

    fn stored(options: Value, associative: Option<bool>) -> Value {
        let mut origin = json!({"kind":"linked","source":{"at":{"kind":"input"},
            "picks":{"kind":"named","value":[{"target":{"kind":"native","value":{
                "within":{"kind":"feature","value":PLANE}}}}]}}});
        if let (Some(state), Some(fields)) = (associative, origin.as_object_mut()) {
            fields.insert("associative".into(), json!(state));
        }
        json!({"bodies":[],"origin":origin,"native_options":options,"source_settings":{}})
    }

    #[test]
    fn a_shape_binder_of_a_datum_plane_is_a_helper_that_depends_on_the_plane() {
        let (row, dependencies) = project(
            &stored(json!({}), None),
            BINDER,
            &features(&source("plane")),
        )
        .unwrap_or_default();
        assert_eq!(row["kind"], "binder");
        assert_eq!(row["value"]["construction"]["kind"], "shape");
        assert_eq!(row["value"]["construction"]["trace_support"], false);
        assert_eq!(row["value"]["sources"][0]["target"]["feature"], PLANE);
        assert_eq!(dependencies, [PLANE]);
    }

    fn option(kind: &str, value: Value) -> Value {
        json!({"kind":kind,"value":{"kind":"literal","value":value}})
    }

    fn construction(stored: &Value) -> Value {
        let plane = source("plane");
        let (row, _) = project(stored, BINDER, &features(&plane)).unwrap_or_default();
        row["value"]["construction"]["kind"].clone()
    }

    #[test]
    fn a_synchronized_sub_shape_binder_with_no_offset_is_a_plain_copy() {
        let options = json!({
            "fcstd:Relative": option("bool", json!(true)),
            "fcstd:Fuse": option("bool", json!(false)),
            "fcstd:Offset": option("length", json!(0.0)),
            "fcstd:BindCopyOnChange": option("integer", json!(0)),
        });
        assert_eq!(construction(&stored(options, Some(true))), "shape");
    }

    #[test]
    fn a_sub_shape_binder_that_may_differ_from_its_source_is_not_a_plain_copy() {
        for (key, value) in [
            ("fcstd:Relative", option("bool", json!(false))),
            ("fcstd:Fuse", option("bool", json!(true))),
            ("fcstd:Offset", option("length", json!(2.0))),
            ("fcstd:BindCopyOnChange", option("integer", json!(1))),
            ("fcstd:BindMode", option("integer", json!(2))),
            ("fcstd:Unknown", option("bool", json!(false))),
        ] {
            let mut options = serde_json::Map::new();
            options.insert(key.to_owned(), value);
            let stored = stored(Value::Object(options), Some(true));
            assert_eq!(construction(&stored), "sub_shape", "{key}");
        }
        assert_eq!(construction(&stored(json!({}), Some(false))), "sub_shape");
        let mut moved = stored(json!({}), None);
        if let Some(origin) = moved.get_mut("origin").and_then(Value::as_object_mut) {
            origin.insert("transform".into(), json!({"rows": []}));
        }
        assert_eq!(construction(&moved), "sub_shape");
    }

    #[test]
    fn other_linked_copies_are_left_as_stored_geometry() {
        let stored = stored(json!({}), None);
        assert!(project(&stored, BINDER, &features(&source("frame"))).is_none());
        assert!(project(&stored, BINDER, &BTreeMap::new()).is_none());
        assert!(project(&stored, "f3d:design:feature#1", &features(&source("plane"))).is_none());
    }
}
