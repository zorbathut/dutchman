//! Fixed-plane drafts: faces of the feature's own input topology turned about their line on one
//! neutral face of that input. The faces narrow along the pull: the neutral face's outward normal,
//! or its reverse when the source flips the draft (`outward`). The source's flag already accounts
//! for a negative angle, so only the angle's size is written.

use serde_json::{json, Value};

use super::sketch::{cross, dot, number, unit, v3, V3};
use super::{face_profile, name, Context};

/// How far from 1 the cosine between the neutral face's stated plane normal and the normal of
/// its boundary's plane may be.
const PARALLEL: f64 = crate::tolerances::EDGE_DIRECTION;

/// Most face rows of an input topology looked through.
const FACE_ROWS: usize = 10_000;

pub(super) fn map(feature: &Value, definition: &Value, ctx: &mut Context) -> Result<Value, String> {
    let selection = definition
        .get("faces")
        .ok_or("its drafted faces are not given")?;
    let points = match selection.get("kind").and_then(Value::as_str) {
        Some("historical") => face_profile::interior_points(
            feature,
            selection.get("value").unwrap_or(&Value::Null),
            ctx,
        )?,
        found @ Some("native" | "unresolved") => {
            return Err(super::unsupported_selection("face", found))
        }
        Some("historical_partial") => {
            return Err("some drafted faces are not resolved yet".to_owned())
        }
        _ => {
            return Err(
                "a draft requires faces from its own input topology; final-body faces are not supported yet"
                    .to_owned(),
            )
        }
    };
    let angle = number(definition.get("angle"))
        .filter(|a| a.is_finite())
        .ok_or("its draft angle is not resolved")?;
    let angle = angle.abs();
    if angle == 0.0 || angle >= std::f64::consts::FRAC_PI_2 {
        return Err("a draft angle of 0 or of 90 degrees or more is not supported yet".to_owned());
    }
    let flipped = definition
        .get("outward")
        .and_then(Value::as_bool)
        .ok_or("its draft direction is not resolved")?;
    let anchor = definition
        .get("anchor")
        .ok_or("its neutral plane is not given")?;
    if anchor.get("kind").and_then(Value::as_str) != Some("neutral_plane") {
        return Err("only fixed-plane drafts are supported yet".to_owned());
    }
    // The sign rule below is Fusion's for a pull the neutral face implies. A stated pull
    // (another format's meaning of `outward`) or a second side would need its own rule.
    if anchor.get("pull").is_some_and(|v| !v.is_null()) {
        return Err("a draft with a pull direction of its own is not supported yet".to_owned());
    }
    if definition.get("second_side").is_some_and(|v| !v.is_null()) {
        return Err("a two-sided or symmetric draft is not supported yet".to_owned());
    }
    let plane = anchor
        .get("plane")
        .ok_or("its neutral plane is not given")?;
    if plane.get("kind").and_then(Value::as_str) != Some("historical") {
        return Err(
            "a neutral plane that is not a face of its own input is not supported yet".to_owned(),
        );
    }
    let value = plane.get("value").unwrap_or(&Value::Null);
    let face = match value
        .get("faces")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
    {
        Some([face]) => face.as_str().ok_or("its neutral face is malformed")?,
        Some([_, _, ..]) => {
            return Err(
                "a neutral plane named by more than one face is not supported yet".to_owned(),
            )
        }
        _ => return Err("its neutral face is not given".to_owned()),
    };
    // Keep the face resolution's own reason, but say which face is not flat.
    let (origin, normal) = face_profile::planar_face(feature, value, ctx).map_err(|reason| {
        if reason.contains("not planar") {
            "a neutral face that is not planar is not supported yet".to_owned()
        } else {
            reason
        }
    })?;
    let outside = outward_normal(feature, value, face, ctx)
        .ok_or("its neutral face's side is not stated by its input topology")?;
    if (dot(outside, normal).abs() - 1.0).abs() > PARALLEL {
        return Err("its neutral face's stated plane disagrees with its boundary".to_owned());
    }
    let pull = if flipped {
        [-outside[0], -outside[1], -outside[2]]
    } else {
        outside
    };
    let outputs = feature.get("outputs").cloned().unwrap_or(Value::Null);
    let names = if outputs.as_array().is_some_and(|rows| !rows.is_empty()) {
        super::modify::body_names(feature, &json!({"kind": "bodies", "value": outputs}), ctx)?
    } else {
        // A design operation need not restate its output identities. Bind the
        // target from the selected faces in its own captured input instead.
        face_bodies(
            feature,
            selection,
            ctx,
            "its selected faces are not on the body it drafts",
        )?
    };
    let [body] = names.as_slice() else {
        return Err("drafting several bodies at once is not supported yet".to_owned());
    };
    check_face_owners(feature, selection, body, ctx)?;
    // Checked last, so a draft that is not supported for another reason says so on any target.
    if !crate::VersionGate::Draft.supported(ctx.target_version) {
        return Err("drafts require SolidCraft 0.46.1 or newer; choose a newer target to keep this feature editable".to_owned());
    }
    let helper = if pull[0].abs() < 0.9 {
        [1.0, 0.0, 0.0]
    } else {
        [0.0, 1.0, 0.0]
    };
    let x =
        unit(cross(cross(pull, helper), pull)).ok_or("its neutral face's plane is degenerate")?;
    let y = cross(pull, x);
    let id = ctx.id();
    Ok(json!({"id": id,
        "name": name(feature).map(str::to_owned).unwrap_or_else(|| format!("Draft{id}")),
        "type": "draft", "suppressed": false, "body": body, "faces": points,
        "angle": format!("{} deg", angle.to_degrees()),
        "neutral": {"type": "custom", "plane": {"origin": origin, "x_dir": x, "y_dir": y}},
        "pull": pull}))
}

/// The written names of the bodies that own the faces `selection` picks in the feature's own
/// input topology. `reason` is the refusal when the state does not say which bodies those are.
pub(super) fn face_bodies(
    feature: &Value,
    selection: &Value,
    ctx: &Context,
    reason: &str,
) -> Result<Vec<String>, String> {
    let state = selection
        .pointer("/value/state")
        .and_then(Value::as_str)
        .and_then(|id| ctx.row("feature_input_topologies", id))
        .ok_or(reason)?;
    if state.get("input_of") != feature.get("id") {
        return Err(reason.into());
    }
    let state = ctx.whole(state);
    let state: &Value = &state;
    let held = state
        .get("bodies")
        .and_then(Value::as_array)
        .ok_or(reason)?;
    let owners = state
        .get("face_owners")
        .and_then(Value::as_array)
        .filter(|rows| rows.len() <= FACE_ROWS)
        .ok_or(reason)?;
    let faces = selection
        .pointer("/value/faces")
        .and_then(Value::as_array)
        .filter(|rows| !rows.is_empty() && rows.len() <= FACE_ROWS)
        .ok_or(reason)?;
    let mut targets = Vec::new();
    for face in faces {
        let mut matches = owners.iter().filter(|row| row.get("face") == Some(face));
        let owner = matches
            .next()
            .and_then(|row| row.get("body"))
            .ok_or(reason)?;
        if matches.next().is_some() || !held.contains(owner) {
            return Err(reason.into());
        }
        if !targets.contains(owner) {
            targets.push(owner.clone());
        }
    }
    let chosen = json!({"kind":"bodies","value":targets});
    super::modify::body_names(feature, &chosen, ctx).or_else(|_| {
        let slot = json!({"value":{"bodies":targets}});
        super::modify::slot_bodies(feature, held, &slot, ctx)
            .map(|rows| rows.into_iter().map(|(_, name)| name).collect())
            .ok_or_else(|| reason.to_owned())
    })
}

/// The outward unit normal of one planar face of the feature's own input topology: its stated
/// plane normal, turned over when the face runs against its surface.
fn outward_normal(feature: &Value, value: &Value, face: &str, ctx: &Context) -> Option<V3> {
    let state_id = value.get("state").and_then(Value::as_str)?;
    let mut states = ctx
        .arena("feature_input_topologies")
        .iter()
        .filter(|state| state.get("id").and_then(Value::as_str) == Some(state_id));
    let state = states.next()?;
    if states.next().is_some() || state.get("input_of") != feature.get("id") {
        return None;
    }
    let state = ctx.whole(state);
    let state: &Value = &state;
    let rows = state.get("face_geometry")?.as_array()?;
    if rows.len() > FACE_ROWS {
        return None;
    }
    let mut rows = rows
        .iter()
        .filter(|row| row.get("face").and_then(Value::as_str) == Some(face));
    let row = rows.next()?;
    if rows.next().is_some() {
        return None;
    }
    let surface = row.get("surface")?;
    if surface.get("kind")?.as_str()? != "plane" {
        return None;
    }
    let normal = unit(v3(surface.get("normal"))?)?;
    let sign = if row.get("reversed")?.as_bool()? {
        -1.0
    } else {
        1.0
    };
    Some([normal[0] * sign, normal[1] * sign, normal[2] * sign])
}

/// Bind picks to the same written body as the command, rather than merely to its input state.
fn check_face_owners(
    feature: &Value,
    selection: &Value,
    target: &str,
    ctx: &Context,
) -> Result<(), String> {
    let reason = "its selected faces are not on the body it drafts";
    let value = selection.get("value").ok_or(reason)?;
    let state = value
        .get("state")
        .and_then(Value::as_str)
        .and_then(|id| ctx.row("feature_input_topologies", id))
        .ok_or(reason)?;
    let state = ctx.whole(state);
    let state: &Value = &state;
    let faces = value.get("faces").and_then(Value::as_array).ok_or(reason)?;
    let owners = state
        .get("face_owners")
        .and_then(Value::as_array)
        .filter(|rows| rows.len() <= FACE_ROWS)
        .ok_or(reason)?;
    let held = state
        .get("bodies")
        .and_then(Value::as_array)
        .ok_or(reason)?;
    for face in faces {
        let mut matches = owners.iter().filter(|row| row.get("face") == Some(face));
        let owner = matches
            .next()
            .and_then(|row| row.get("body"))
            .ok_or(reason)?;
        if matches.next().is_some() || !held.contains(owner) {
            return Err(reason.to_owned());
        }
        let chosen = json!({"kind": "bodies", "value": [owner]});
        let names = super::modify::body_names(feature, &chosen, ctx).ok();
        let slot = json!({"value": {"bodies": [owner]}});
        let names = names.or_else(|| {
            super::modify::slot_bodies(feature, held, &slot, ctx)
                .map(|rows| rows.into_iter().map(|(_, name)| name).collect())
        });
        if names.as_deref() != Some(&[target.to_owned()]) {
            return Err(reason.to_owned());
        }
    }
    Ok(())
}
