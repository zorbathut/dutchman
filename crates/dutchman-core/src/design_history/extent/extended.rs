//! The end of an extrusion that runs on past the bounds of its face.
//!
//! The input rows leave out a face when one of its edges can't be sampled. A stored circle that
//! states no ends is such an edge, so both flat faces of a plain cylinder are left out. An end
//! that runs on to the whole surface needs none of those bounds: the stored surface places it.

use serde_json::{json, Value};

use super::{at_input, input_state, kind, payload, state_input_after, StatedPlane, PINNED_PLANE};
use crate::design_history::{json::rows, ops, Plan};

/// The stored plane of the one face `selection` names by its id, where the input state of
/// `feature` holds that face but leaves it out of the faces with readable bounds. `None` for any
/// other selection, whose own reason then stands.
pub(in crate::design_history) fn stored_plane(
    selection: &Value,
    feature: &str,
    plan: &Plan,
) -> Option<Result<Value, String>> {
    if plan.input_topology_limit_exceeded {
        return None;
    }
    let states: Vec<Value> = plan
        .input_topologies_by_feature
        .get(feature)?
        .iter()
        .filter_map(|index| plan.input_topologies.get(*index))
        .map(|state| plan.whole(state).into_owned())
        .collect();
    plane_in(selection, feature, &states)
}

fn plane_in(selection: &Value, feature: &str, states: &[Value]) -> Option<Result<Value, String>> {
    ops::refuse_stated(selection, &["at", "picks"], &[]).ok()?;
    let at = selection.get("at")?;
    let picks = selection.get("picks")?;
    if kind(picks) != Some("named") {
        return None;
    }
    let [pick] = payload(picks).as_array()?.as_slice() else {
        return None;
    };
    ops::refuse_stated(pick, &["target", "resolved", "witness", "native"], &[]).ok()?;
    let target = pick.get("target")?;
    if kind(target) != Some("native") && !super::super::body::topology_target(target, "face") {
        return None;
    }
    let [face] = pick.get("resolved")?.as_array()?.as_slice() else {
        return None;
    };
    if kind(face) != Some("face") {
        return None;
    }
    let id = payload(face);
    let state = input_state(at, kind(at) == Some("pinned"), feature, states.iter()).ok()?;
    if !at_input(at, state_input_after(state)) || !left_out_once(state, id) {
        return None;
    }
    let row = rows(state, "unsampled_faces").find(|row| row.get("face") == Some(id))?;
    let surface = row.get("surface")?;
    match kind(surface)? {
        "plane" => Some(agreeing_plane(surface, pick.get("witness"))),
        curved => Some(Err(format!(
            "an extrude extended to a curved ({curved}) surface is not supported yet"
        ))),
    }
}

/// Whether the state holds the face `id` exactly once, outside the faces with readable bounds, on
/// one solid whose surfaces are stored where the model has them.
fn left_out_once(state: &Value, id: &Value) -> bool {
    let once = |key: &str| {
        rows(state, key)
            .filter(|row| row.get("face") == Some(id))
            .count()
            == 1
    };
    once("unsampled_faces")
        && once("face_owners")
        && !rows(state, "faces").any(|face| face == id)
        && rows(state, "face_owners")
            .find(|row| row.get("face") == Some(id))
            .and_then(|row| row.get("body"))
            .is_some_and(|body| rows(state, "solid_bodies").any(|solid| solid == body))
}

/// The stored plane, which every plane the pick records has to be too.
fn agreeing_plane(surface: &Value, witness: Option<&Value>) -> Result<Value, String> {
    let stored = StatedPlane::read(surface)?;
    if let Some(witness) = witness.filter(|v| !v.is_null()) {
        ops::refuse_stated(witness, &["surface", "point", "direction"], &[])?;
        let stated = |key: &str| witness.get(key).filter(|v| !v.is_null());
        let cached =
            match (stated("point"), stated("direction")) {
                (None, None) => None,
                (Some(point), Some(direction)) => {
                    Some(json!({"kind":"plane","origin":point,"normal":direction}))
                }
                _ => return Err(
                    "its extent face pick records only part of a plane, which is not supported yet"
                        .into(),
                ),
            };
        for recorded in stated("surface").into_iter().chain(cached.as_ref()) {
            if !stored.coincides(&StatedPlane::read(recorded)?) {
                return Err("its extent face does not lie on the plane its pick records".into());
            }
        }
    }
    Ok(json!({"kind": PINNED_PLANE, "plane": stored.row}))
}

#[cfg(test)]
mod tests;
