//! Body picks the source states only by its own name, settled by the bodies the stored states
//! on each side of the step show changed or gone. The order of the picks proves nothing, so a
//! pick is settled only when the states leave one set of bodies, or one target and its tools.
use super::super::json::{kind, text};
use super::super::states::Touched;
use super::super::Plan;
use super::{input_picks, is_unread, resolved_bodies};
use serde_json::{json, Value};
use std::collections::BTreeSet;

/// The input bodies of a selection and, for each pick, the body it resolves to by itself.
/// `None` is a pick that states nothing but the source's own name.
struct Picked<'a> {
    held: Vec<&'a str>,
    bodies: Vec<Option<String>>,
}

/// Whether a Boolean target or a combine operand holds a pick only the source can read, so the
/// states around the step are worth reading.
pub(in super::super) fn reads_touched_bodies(operation: &Value) -> bool {
    let paths: &[&str] = if kind(operation) == Some("combine") {
        &["/value/target/picks/value", "/value/tools/picks/value"]
    } else {
        &["/value/output/boolean/targets/picks/value"]
    };
    paths.iter().any(|path| {
        operation
            .pointer(path)
            .and_then(Value::as_array)
            .is_some_and(|picks| picks.iter().any(is_unread))
    })
}

/// The bodies of `value` as the states prove them, when it is the target list of a Boolean or an
/// operand of a combine. `None` when this proof does not apply to it.
pub(super) fn proven(
    value: &Value,
    feature: &str,
    plan: &Plan,
) -> Option<Result<Vec<String>, String>> {
    let touched = plan.touched_bodies.get(feature)?;
    let operation = plan
        .features
        .get(feature)?
        .pointer("/definition/operation")?;
    let picks = value.pointer("/picks/value")?.as_array()?;
    let states = |path: &str| operation.pointer(path).and_then(Value::as_array) == Some(picks);
    let touched = touched.as_ref().map_err(Clone::clone);
    if kind(operation) == Some("transform_bodies") {
        return states("/value/bodies/picks/value").then(|| {
            touched.and_then(|touched| super::moves::proven(value, touched, feature, plan))
        });
    }
    if kind(operation) == Some("combine") {
        let target = states("/value/target/picks/value");
        if !target && !states("/value/tools/picks/value") {
            return None;
        }
        Some(
            touched
                .and_then(|touched| combine(operation, touched, feature, plan))
                .map(|(body, tools)| if target { vec![body] } else { tools }),
        )
    } else {
        states("/value/output/boolean/targets/picks/value")
            .then(|| touched.and_then(|touched| targets(value, touched, feature, plan)))
    }
}

fn picked<'a>(value: &'a Value, feature: &str, plan: &'a Plan) -> Result<Picked<'a>, String> {
    let (_, held, picks) = input_picks(value, feature, plan)?;
    let held: Vec<&str> = held.iter().filter_map(Value::as_str).collect();
    let mut names = BTreeSet::new();
    let mut seen = BTreeSet::new();
    let mut bodies = Vec::with_capacity(picks.len());
    for pick in picks {
        if is_unread(pick) {
            super::super::ops::refuse_stated(pick, &["target", "native"], &[])?;
            if !names.insert(pick.get("native").map(Value::to_string)) {
                return Err("its body selection names one body twice".into());
            }
            bodies.push(None);
            continue;
        }
        let mut alone = value.clone();
        if let Some(list) = alone.pointer_mut("/picks/value") {
            *list = json!([pick]);
        }
        let found = resolved_bodies(&alone, feature, plan, false)
            .map_err(|_| "a pick beside the unread ones is not resolved either")?;
        let [body] = found.as_slice() else {
            return Err("a pick beside the unread ones does not name one body".into());
        };
        if !seen.insert(body.clone()) {
            return Err("its body selection names one body twice".into());
        }
        bodies.push(Some(body.clone()));
    }
    Ok(Picked { held, bodies })
}

/// The changed and gone bodies, all of which the step's input has to hold.
fn changed_or_gone<'a>(touched: &'a Touched, held: &[&str]) -> Result<BTreeSet<&'a str>, String> {
    let found: BTreeSet<&str> = touched
        .changed
        .iter()
        .chain(&touched.gone)
        .map(String::as_str)
        .collect();
    if found.iter().any(|body| !held.contains(body)) {
        return Err("a body the stored states show changed is not in this step's input".into());
    }
    Ok(found)
}

/// A step changes only its targets. Picks that are as many as the input bodies name all of them.
fn targets(
    value: &Value,
    touched: &Touched,
    feature: &str,
    plan: &Plan,
) -> Result<Vec<String>, String> {
    let picked = picked(value, feature, plan)?;
    let found = changed_or_gone(touched, &picked.held)?;
    let every = picked.bodies.len() == picked.held.len();
    if every {
        if !touched.made.is_empty() && found.is_empty() {
            return Err(
                "the stored states show a new body beside input bodies this step did not change"
                    .into(),
            );
        }
        if !picked
            .held
            .iter()
            .all(|body| touched.held.iter().any(|id| id == body))
        {
            return Err("the stored states do not hold every input body of this step".into());
        }
    } else if found.len() != picked.bodies.len() {
        return Err(format!(
            "the stored states show {} input bodies changed or consumed by this step where it picks {}",
            found.len(),
            picked.bodies.len()
        ));
    }
    let bodies: Vec<&str> = picked
        .held
        .iter()
        .copied()
        .filter(|body| every || found.contains(body))
        .collect();
    if picked
        .bodies
        .iter()
        .flatten()
        .any(|body| !bodies.contains(&body.as_str()))
    {
        return Err("the stored states show no change to a body one of its picks names".into());
    }
    Ok(bodies.into_iter().map(str::to_owned).collect())
}

/// The one target and the tools of a combine. The target is the one input body that changed and
/// stayed. Consumed tools are the bodies that went; kept tools show only as the other bodies.
fn combine(
    operation: &Value,
    touched: &Touched,
    feature: &str,
    plan: &Plan,
) -> Result<(String, Vec<String>), String> {
    let operand = |side: &str| {
        let value = operation
            .pointer(side)
            .ok_or("its combine operand is missing")?;
        picked(value, feature, plan)
    };
    let target = operand("/value/target")?;
    let tools = operand("/value/tools")?;
    let [named_target] = target.bodies.as_slice() else {
        return Err("its combine does not pick exactly one target".into());
    };
    let kept = match text(
        operation.get("value").unwrap_or(&Value::Null),
        "tools_after",
    ) {
        Some("kept") => true,
        Some("consumed") => false,
        _ => return Err("whether it keeps its tools is not stated".into()),
    };
    changed_or_gone(touched, &target.held)?;
    if !touched.made.is_empty() {
        return Err("the stored states show a new body made by this combine".into());
    }
    let body = match (named_target, touched.changed.as_slice()) {
        (Some(named), []) => named.clone(),
        (Some(named), [changed]) if named == changed => named.clone(),
        (None, [changed]) => changed.clone(),
        _ => {
            return Err(format!(
                "the stored states show {} bodies changed and kept, which does not single out its target",
                touched.changed.len()
            ))
        }
    };
    let found: Vec<String> = if kept {
        if !touched.gone.is_empty() {
            return Err("the stored states show a body consumed, though it keeps its tools".into());
        }
        target
            .held
            .iter()
            .filter(|id| **id != body)
            .map(|id| (*id).to_owned())
            .collect()
    } else {
        touched.gone.clone()
    };
    if found.len() != tools.bodies.len() || found.contains(&body) {
        return Err(format!(
            "the stored states leave {} bodies for its tools where it picks {}",
            found.len(),
            tools.bodies.len()
        ));
    }
    if tools.bodies.iter().flatten().any(|id| !found.contains(id)) {
        return Err("the stored states contradict a body one of its tool picks names".into());
    }
    Ok((body, found))
}
