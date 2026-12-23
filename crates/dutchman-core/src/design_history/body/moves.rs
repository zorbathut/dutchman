//! Moves whose pick names no body of the step's input, settled by the stored states around it.
//! A move changes only the bodies it picks. When the states show as many bodies changed as the
//! step picks, each moved as the step states, those are the picked ones. All of them move the
//! same way, so which pick is which body does not matter.
use super::super::json::{kind, text};
use super::super::ops::stated;
use super::super::states::Touched;
use super::super::Plan;
use super::{input_picks, is_unread, motion, resolved_bodies, turned, Placement};
use serde_json::{json, Value};
use std::collections::BTreeSet;

/// Whether an operation moves bodies and one of its picks names none of the bodies of `input`.
pub(in super::super) fn needs_states(operation: &Value, input: &Value) -> bool {
    let held = input
        .get("bodies")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default();
    is_move(operation)
        && operation
            .pointer("/value/bodies/picks/value")
            .and_then(Value::as_array)
            .is_some_and(|picks| {
                picks
                    .iter()
                    .any(|pick| is_unread(pick) || absent(pick, held).is_some())
            })
}

/// Where a move puts its bodies.
pub(in super::super) fn stated_motion(operation: &Value) -> Result<Placement, String> {
    const UNREAD: &str = "the motion of its bodies is not read";
    let (translation, rotation) =
        motion(operation.pointer("/value/transformation").ok_or(UNREAD)?)?;
    let Some(rotation) = rotation else {
        return turned([0.0; 3], [0.0, 0.0, 1.0], 0.0, translation).ok_or_else(|| UNREAD.into());
    };
    let part = |key: &str| rotation.get(key).and_then(super::vector);
    part("origin")
        .zip(part("direction"))
        .zip(rotation.get("angle").and_then(Value::as_f64))
        .and_then(|((origin, direction), angle)| turned(origin, direction, angle, translation))
        .ok_or_else(|| UNREAD.into())
}

fn is_move(operation: &Value) -> bool {
    kind(operation) == Some("transform_bodies")
        && operation
            .pointer("/value/mode/kind")
            .and_then(Value::as_str)
            == Some("move")
}

/// The body a pick states, when that is all it states and none of `held` is it.
fn absent<'a>(pick: &'a Value, held: &[Value]) -> Option<&'a str> {
    if ["witness", "context", "domain"]
        .iter()
        .any(|key| pick.get(*key).is_some_and(stated))
    {
        return None;
    }
    let entity = match pick.get("resolved").and_then(Value::as_array) {
        Some(resolved) => match resolved.as_slice() {
            [entity] => entity,
            _ => return None,
        },
        None => pick.get("target")?,
    };
    text(entity, "value")
        .filter(|_| kind(entity) == Some("body"))
        .filter(|id| !held.iter().any(|body| body.as_str() == Some(*id)))
}

/// The input bodies the picks of a move mean. `touched` was only kept when the bodies it lists
/// moved as the step states.
pub(super) fn proven(
    value: &Value,
    touched: &Touched,
    feature: &str,
    plan: &Plan,
) -> Result<Vec<String>, String> {
    let (_, held, picks) = input_picks(value, feature, plan)?;
    let mut records = BTreeSet::new();
    let mut elsewhere = BTreeSet::new();
    let mut named = BTreeSet::new();
    for pick in picks {
        let new = if is_unread(pick) {
            super::super::ops::refuse_stated(pick, &["target", "native"], &[])?;
            records.insert(pick.get("native").map(Value::to_string))
        } else if let Some(id) = absent(pick, held) {
            elsewhere.insert(id)
        } else {
            let mut alone = value.clone();
            if let Some(list) = alone.pointer_mut("/picks/value") {
                *list = json!([pick]);
            }
            let found = resolved_bodies(&alone, feature, plan, false)
                .map_err(|_| "a pick beside the unread ones is not resolved either")?;
            let [body] = found.as_slice() else {
                return Err("a pick beside the unread ones does not name one body".into());
            };
            named.insert(body.clone())
        };
        if !new {
            return Err("its body selection names one body twice".into());
        }
    }
    // A moved body can go on under another id, which is then the one the pick states.
    if touched.gone.len() != touched.made.len()
        || !touched
            .made
            .iter()
            .all(|id| elsewhere.contains(id.as_str()))
    {
        return Err(
            "the stored states show a body made or removed by this move that no pick names".into(),
        );
    }
    let found: BTreeSet<&str> = touched
        .changed
        .iter()
        .chain(&touched.gone)
        .map(String::as_str)
        .collect();
    let bodies: Vec<String> = held
        .iter()
        .filter_map(Value::as_str)
        .filter(|id| found.contains(id))
        .map(str::to_owned)
        .collect();
    if bodies.len() != found.len() {
        return Err("a body the stored states show changed is not in this step's input".into());
    }
    if bodies.len() != picks.len() {
        return Err(format!(
            "the stored states show {} input bodies moved by this step where it picks {}",
            bodies.len(),
            picks.len()
        ));
    }
    if !named.iter().all(|id| found.contains(id.as_str())) {
        return Err("the stored states show no change to a body one of its picks names".into());
    }
    Ok(bodies)
}
