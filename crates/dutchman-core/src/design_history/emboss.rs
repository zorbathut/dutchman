//! Emboss operands: a sketch profile, a depth and its direction, and one face of the feature's
//! own input topology, as the `emboss` row the history mapper reads.
//!
//! Whatever the design states beyond what the row holds is refused by name. A shift or a turn is
//! carried as the source states it; the mapper refuses the ones it cannot prove.

use serde_json::{json, Map, Value};

use super::json::{kind, payload};
use super::ops::{refuse_stated, swept_profile, Projection};
use super::parameters::Binder;
use super::sketch::Sketches;
use super::Plan;

const HORIZONTAL: &str = "f3d:emboss_horizontal_distance";
const VERTICAL: &str = "f3d:emboss_vertical_distance";
const ROTATION: &str = "f3d:emboss_rotation";

/// The source options of a placement: the option, the key the row carries it under, the
/// option's quantity, and what a reason calls it.
const PLACEMENT: [(&str, &str, &str, &str); 3] = [
    (HORIZONTAL, "offset_x", "length", "horizontal shift"),
    (VERTICAL, "offset_y", "length", "vertical shift"),
    (ROTATION, "angle", "angle", "turn"),
];

pub(super) fn project(
    op: &Value,
    feature: &str,
    plan: &Plan,
    sketches: &Sketches<'_>,
    binder: &Binder<'_>,
    topologies: &[Value],
) -> Projection {
    let mut row = operands(op, feature, topologies, binder)?;
    let (profile, dependencies) = swept_profile(op.get("profile"), feature, plan, sketches, true)?;
    row.insert("profile".into(), profile);
    Ok((json!({"kind": "emboss", "value": row}), dependencies))
}

/// Everything of the row but its profile.
fn operands(
    op: &Value,
    feature: &str,
    topologies: &[Value],
    binder: &Binder<'_>,
) -> Result<Map<String, Value>, String> {
    refuse_stated(
        op,
        &[
            "profile",
            "effect",
            "face",
            "mapping",
            "targets",
            "native_options",
            "source_settings",
        ],
        &[("direction", "a projection direction of its own")],
    )?;
    let profile = op.get("profile").ok_or("its profile is not stated")?;
    if profile.pointer("/picks/kind").and_then(Value::as_str) == Some("unread") {
        return Err("its profile was not read from the source".into());
    }
    match op.get("mapping").map(kind) {
        None | Some(Some("wrap")) => {}
        Some(Some("project")) => {
            return Err("it states a projected profile, which is not projected yet".into())
        }
        _ => return Err("how its profile maps onto the face is not established".into()),
    }
    let effect = op
        .get("effect")
        .ok_or("whether it raises or sinks its profile is not stated")?;
    let mode = match kind(effect) {
        Some("emboss") => "emboss",
        Some("engrave") => "deboss",
        Some("scribe") => {
            return Err(
                "it imprints its profile without a depth, which is not supported yet".into(),
            )
        }
        _ => {
            return Err(
                "its depth is not read, so whether it raises or sinks its profile is not known"
                    .into(),
            )
        }
    };
    let depth = payload(effect)
        .get("depth")
        .ok_or("its depth is not read")?;
    let depth = binder.number(depth)?;
    if !(depth.is_finite() && depth > 0.0) {
        return Err("its depth is not a positive length".into());
    }
    let mut row = Map::new();
    row.insert("mode".into(), json!(mode));
    row.insert("depth".into(), json!(depth));
    placement(op, feature, binder, &mut row)?;

    let mut states = topologies
        .iter()
        .filter(|state| super::implicit_input_of(state, feature));
    let state = states
        .next()
        .ok_or("an emboss requires faces from its own input topology")?;
    if states.next().is_some() {
        return Err("its historical input topology is ambiguous".into());
    }
    let face = op.get("face").ok_or("the face it embosses is not stated")?;
    if face.pointer("/picks/kind").and_then(Value::as_str) == Some("unread") {
        return Err("the face it embosses was not read from the source".into());
    }
    let face = super::dress_up::selection_ids(face, "face", state, feature)?;
    if face
        .pointer("/value/faces")
        .and_then(Value::as_array)
        .is_none_or(|faces| faces.len() != 1)
    {
        return Err("an emboss onto several faces is not supported yet".into());
    }
    row.insert("face".into(), face);
    if let Some(bodies) = target_bodies(op, feature, state)? {
        row.insert("bodies".into(), bodies);
    }
    Ok(row)
}

/// The shift and turn the source states, each left out of the row when it is zero.
fn placement(
    op: &Value,
    feature: &str,
    binder: &Binder<'_>,
    row: &mut Map<String, Value>,
) -> Result<(), String> {
    let options = op.get("native_options").and_then(Value::as_object);
    if let Some(key) = options.and_then(|options| {
        options
            .keys()
            .find(|key| !PLACEMENT.iter().any(|(known, ..)| *known == key.as_str()))
    }) {
        return Err(format!(
            "it states the source option {key}, which is not established, so it is not projected yet"
        ));
    }
    // A Fusion emboss always has all three; one that is missing was not read, and is not zero.
    let required =
        feature.starts_with("f3d:") || options.is_some_and(|options| !options.is_empty());
    for (option, key, quantity, what) in PLACEMENT {
        let Some(stated) = options.and_then(|options| options.get(option)) else {
            if required {
                return Err(format!("its {what} was not read from the source"));
            }
            continue;
        };
        if kind(stated) != Some(quantity) {
            return Err(format!("its {what} is not read as a {quantity}"));
        }
        let value = match quantity {
            "angle" => binder.angle(payload(stated))?,
            _ => binder.number(payload(stated))?,
        };
        if !value.is_finite() {
            return Err(format!("its {what} is not a finite number"));
        }
        if value != 0.0 {
            row.insert(key.into(), json!(value));
        }
    }
    Ok(())
}

/// The bodies a stated target selection names. `None` when the source states none or leaves
/// them unread: the emboss then changes the body its face is on.
fn target_bodies(op: &Value, feature: &str, state: &Value) -> Result<Option<Value>, String> {
    let Some(targets) = op.get("targets") else {
        return Ok(None);
    };
    if kind(targets) != Some("selected") {
        return Err("an emboss on every body is not supported yet".into());
    }
    if targets.pointer("/picks/kind").and_then(Value::as_str) == Some("unread") {
        return Ok(None);
    }
    let mut selection = targets.clone();
    if let Some(fields) = selection.as_object_mut() {
        fields.remove("kind");
    }
    let bodies = super::dress_up::selection_ids(&selection, "body", state, feature)?;
    if bodies
        .get("value")
        .and_then(Value::as_array)
        .is_none_or(|bodies| bodies.len() != 1)
    {
        return Err("an emboss on several bodies is not supported yet".into());
    }
    Ok(Some(bodies))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]

    use super::*;

    const FEATURE: &str = "f3d:design:feature#7";

    fn literal(value: f64) -> Value {
        json!({"kind": "literal", "value": value})
    }

    fn design(shift: [f64; 2], turn: f64) -> Value {
        json!({
            "profile": {"at": {"kind": "input"}, "picks": {"kind": "named",
                "value": [{"target": {"kind": "sketch", "value": "sketch"}}]}},
            "effect": {"kind": "emboss", "value": {"depth": literal(1.5)}},
            "face": {"at": {"kind": "input"}, "picks": {"kind": "named",
                "value": [{"target": {"kind": "face", "value": "top"}}]}},
            "targets": {"kind": "selected", "at": {"kind": "input"}, "picks": {"kind": "unread"}},
            "native_options": {
                HORIZONTAL: {"kind": "length", "value": literal(shift[0])},
                VERTICAL: {"kind": "length", "value": literal(shift[1])},
                ROTATION: {"kind": "angle", "value": literal(turn)},
            },
            "source_settings": {},
        })
    }

    fn run(op: &Value) -> Result<Map<String, Value>, String> {
        let states = [json!({"id": "state", "input_of": FEATURE,
            "faces": ["top", "side"], "bodies": ["plate"]})];
        operands(op, FEATURE, &states, &Binder::new(&Value::Null))
    }

    fn refused(change: impl FnOnce(&mut Value)) -> String {
        let mut op = design([0.0, 0.0], 0.0);
        change(&mut op);
        run(&op).unwrap_err()
    }

    #[test]
    fn a_raised_profile_reads_its_depth_and_face() {
        let row = run(&design([0.0, 0.0], 0.0)).unwrap();
        assert_eq!(row["mode"], "emboss");
        assert_eq!(row["depth"], 1.5);
        assert_eq!(row["face"]["value"]["faces"], json!(["top"]));
        for key in ["offset_x", "offset_y", "angle", "bodies"] {
            assert!(!row.contains_key(key), "{key}");
        }
    }

    #[test]
    fn a_sunk_profile_reads_as_a_deboss() {
        let mut op = design([0.0, 0.0], 0.0);
        op["effect"] = json!({"kind": "engrave", "value": {"depth": literal(0.5)}});
        let row = run(&op).unwrap();
        assert_eq!(row["mode"], "deboss");
        assert_eq!(row["depth"], 0.5);
    }

    #[test]
    fn a_shift_and_a_turn_are_carried() {
        let row = run(&design([2.0, -3.0], 0.25)).unwrap();
        assert_eq!(row["offset_x"], 2.0);
        assert_eq!(row["offset_y"], -3.0);
        assert_eq!(row["angle"], 0.25);
    }

    #[test]
    fn an_unread_effect_is_refused() {
        let why = refused(|op| {
            op["effect"] = json!({"kind": "native", "value": "f3d:wrap_unresolved"});
        });
        assert!(why.contains("its depth is not read"), "{why}");
    }

    #[test]
    fn an_imprint_is_refused() {
        let why = refused(|op| op["effect"] = json!({"kind": "scribe"}));
        assert!(why.contains("imprints"), "{why}");
    }

    #[test]
    fn a_missing_depth_is_refused() {
        let why = refused(|op| op["effect"] = json!({"kind": "emboss", "value": {}}));
        assert_eq!(why, "its depth is not read");
    }

    #[test]
    fn a_direction_is_refused() {
        let why = refused(|op| op["direction"] = json!({"inputs": [], "after": [1]}));
        assert!(why.contains("projection direction"), "{why}");
    }

    #[test]
    fn a_projected_mapping_is_refused() {
        let why = refused(|op| op["mapping"] = json!({"kind": "project"}));
        assert!(why.contains("projected profile"), "{why}");
    }

    #[test]
    fn an_unknown_setting_is_refused() {
        let why = refused(|op| {
            op["native_options"]["f3d:emboss_chain"] =
                json!({"kind": "bool", "value": literal(1.0)});
        });
        assert!(why.contains("f3d:emboss_chain"), "{why}");
    }

    #[test]
    fn an_unread_shift_is_not_zero() {
        let why = refused(|op| {
            op["native_options"]
                .as_object_mut()
                .unwrap()
                .remove(HORIZONTAL);
        });
        assert_eq!(why, "its horizontal shift was not read from the source");
    }

    #[test]
    fn an_unread_profile_is_refused() {
        let why = refused(|op| op["profile"]["picks"] = json!({"kind": "unread"}));
        assert_eq!(why, "its profile was not read from the source");
    }

    #[test]
    fn an_unread_face_is_refused() {
        let why = refused(|op| op["face"]["picks"] = json!({"kind": "unread"}));
        assert_eq!(why, "the face it embosses was not read from the source");
    }

    #[test]
    fn several_faces_are_refused() {
        let why = refused(|op| {
            op["face"]["picks"]["value"] = json!([
                {"target": {"kind": "face", "value": "top"}},
                {"target": {"kind": "face", "value": "side"}}
            ]);
        });
        assert_eq!(why, "an emboss onto several faces is not supported yet");
    }

    #[test]
    fn every_body_is_refused() {
        let why = refused(|op| op["targets"] = json!({"kind": "all"}));
        assert_eq!(why, "an emboss on every body is not supported yet");
    }

    #[test]
    fn a_missing_input_state_is_refused() {
        let why = operands(
            &design([0.0, 0.0], 0.0),
            FEATURE,
            &[],
            &Binder::new(&Value::Null),
        )
        .unwrap_err();
        assert_eq!(why, "an emboss requires faces from its own input topology");
    }
}
