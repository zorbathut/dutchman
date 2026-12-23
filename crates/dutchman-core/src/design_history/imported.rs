//! SolidWorks imports have no recipe. Never replay a changed final body as their base.
use super::{
    json::kind,
    states::{StateBody, StateIndex},
    Plan,
};
use cadmpeg_ir::CadIr;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

fn is_imported(operation: &Value) -> bool {
    let native = operation.pointer("/value/kind");
    kind(operation) == Some("native")
        && native.is_some_and(|v| {
            v.as_str() == Some("sldprt:Imported")
                || (v.get("codec").and_then(Value::as_str) == Some("sldprt")
                    && v.pointer("/value/kind").and_then(Value::as_str) == Some("text")
                    && v.pointer("/value/value").and_then(Value::as_str) == Some("Imported"))
        })
}

/// Whether the operation is an imported solid the reader typed without naming its bodies.
fn is_unbound_import(id: &str, operation: &Value) -> bool {
    let Some(value) = operation.get("value") else {
        return false;
    };
    id.starts_with("sldprt:")
        && kind(operation) == Some("stored")
        && value.get("origin").and_then(kind) == Some("imported")
        && value.get("bodies").is_none_or(Value::is_null)
        && value
            .get("tessellations")
            .and_then(Value::as_array)
            .is_some_and(Vec::is_empty)
}

fn harmless(operation: &Value) -> bool {
    matches!(kind(operation), Some("sketch" | "datum"))
        || operation.pointer("/value/kind").and_then(Value::as_str) == Some("sldprt:tree_node")
}

fn adds_only(operation: &Value) -> bool {
    matches!(
        kind(operation),
        Some("extrude" | "revolve" | "sweep" | "loft" | "helical_sweep" | "primitive")
    ) && operation
        .pointer("/value/output/boolean/kind")
        .and_then(Value::as_str)
        == Some("new_body")
}

fn base(bodies: &[String], proof: &str) -> Value {
    json!({"kind":"base_feature","value":{"bodies":{"kind":"resolved","value":{"bodies":bodies,"native":proof}}}})
}

/// What the checks of an import ask of the stored states.
pub(super) trait Reads {
    fn made_by(&self, id: &str) -> Vec<StateBody>;
    fn imported_outputs(&self, id: &str) -> Option<BTreeSet<String>>;
    /// The bodies the states name as the feature's result, or that first appear after it.
    fn outputs(&self, id: &str) -> BTreeSet<String>;
    fn consumed_by(&self, id: &str) -> Vec<StateBody>;
}

impl Reads for StateIndex<'_> {
    fn made_by(&self, id: &str) -> Vec<StateBody> {
        StateIndex::made_by(self, id)
    }

    fn imported_outputs(&self, id: &str) -> Option<BTreeSet<String>> {
        StateIndex::imported_outputs(self, id)
    }

    fn outputs(&self, id: &str) -> BTreeSet<String> {
        self.named_outputs(id)
            .into_iter()
            .chain(self.final_outputs(id))
            .collect()
    }

    fn consumed_by(&self, id: &str) -> Vec<StateBody> {
        StateIndex::consumed_by(self, id)
    }
}

#[derive(Default)]
struct Answer {
    made: Vec<StateBody>,
    complete: Option<BTreeSet<String>>,
    outputs: BTreeSet<String>,
    consumed: Vec<StateBody>,
}

/// What [`Reads`] says of the features [`first`] names, read ahead of the checks.
#[derive(Default)]
pub(super) struct Answers(BTreeMap<String, Answer>);

impl Answers {
    pub(super) fn read(&mut self, plan: &Plan, states: &StateIndex<'_>, id: &str) {
        // Only the imports themselves are asked what they made.
        let (made, complete) = if imports(plan, id) {
            (states.made_by(id), states.imported_outputs(id))
        } else {
            Default::default()
        };
        let answer = Answer {
            made,
            complete,
            outputs: Reads::outputs(states, id),
            consumed: states.consumed_by(id),
        };
        self.0.insert(id.to_owned(), answer);
    }
}

impl Reads for Answers {
    fn made_by(&self, id: &str) -> Vec<StateBody> {
        self.0.get(id).map_or_else(Vec::new, |a| a.made.clone())
    }

    fn imported_outputs(&self, id: &str) -> Option<BTreeSet<String>> {
        self.0.get(id)?.complete.clone()
    }

    fn outputs(&self, id: &str) -> BTreeSet<String> {
        self.0
            .get(id)
            .map_or_else(BTreeSet::new, |a| a.outputs.clone())
    }

    fn consumed_by(&self, id: &str) -> Vec<StateBody> {
        self.0.get(id).map_or_else(Vec::new, |a| a.consumed.clone())
    }
}

fn imports(plan: &Plan, id: &str) -> bool {
    plan.features
        .get(id)
        .and_then(|feature| feature.pointer("/definition/operation"))
        .is_some_and(|operation| is_imported(operation) || is_unbound_import(id, operation))
}

/// The place of the first import in the timeline: the checks read the states from there on.
pub(super) fn first(plan: &Plan) -> Option<usize> {
    plan.order.members.iter().position(|id| imports(plan, id))
}

pub(super) fn prepare(plan: &mut Plan, ir: &CadIr, states: &impl Reads) {
    for (ordinal, id) in plan.order.members.iter().enumerate() {
        let operation = |id: &String| {
            plan.features
                .get(id)
                .and_then(|f| f.pointer("/definition/operation"))
        };
        let Some(op) = operation(id) else { continue };
        let unbound = is_unbound_import(id, op);
        if !unbound && !is_imported(op) {
            continue;
        }
        // A step that is off or rolled back brings no body into the model, and an imported
        // solid whose bodies the states name keeps its projection.
        let off = plan
            .features
            .get(id)
            .is_none_or(|f| !matches!(super::suppressed(f), Ok(None | Some(false))))
            || plan.order.rolled_back.contains(id);
        if off || (unbound && !states.outputs(id).is_empty()) {
            continue;
        }
        // Tool evaluations and ordinal model evaluations are resolved by the shared
        // state index, including topology retained outside the final geometry.
        let captured = states.made_by(id);
        let result = if captured.len() == 1 {
            let complete = states.imported_outputs(id);
            if !complete.as_ref().is_some_and(|ids| {
                captured
                    .first()
                    .is_some_and(|body| ids == &BTreeSet::from([body.id.clone()]))
            }) {
                plan.imported.insert(id.clone(), Err(
                    "Imported body is not supported yet: mixed historical and unchanged outputs, or incomplete output inventory; every imported body must be accounted for".into()
                ));
                continue;
            }
            Ok(json!({"kind":"base_feature","value":{"bodies":{"kind":"unresolved"}}}))
        } else if captured.len() > 1 {
            Err("Imported body is not supported yet: more than one captured ordinal body is stated; a unique feature body payload or state is required".into())
        } else {
            let before_clear = plan
                .order
                .members
                .iter()
                .take(ordinal)
                .all(|id| operation(id).is_some_and(harmless));
            let later: Vec<_> = plan
                .order
                .members
                .iter()
                .skip(ordinal.saturating_add(1))
                .collect();
            let result = unchanged_final(plan, ir, states, id, &later);
            if before_clear && plan.order.scopes.len() == 1 {
                result
            } else {
                Err("Imported body is not supported yet: no feature body payload or unique body state at its ordinal; an unambiguous first solid feature in one scope is required".into())
            }
        };
        plan.imported.insert(id.clone(), result);
    }
}

// Look at all operands, not just boolean targets: a new solid can still use a
// face, edge, body or generated result of the import as its construction input.
fn strings(value: &Value, depth: usize, out: &mut BTreeSet<String>) -> bool {
    if depth > 64 {
        return false;
    }
    match value {
        Value::String(s) => {
            out.insert(s.clone());
            true
        }
        Value::Array(rows) => rows.iter().all(|v| strings(v, depth + 1, out)),
        Value::Object(fields) => fields.values().all(|v| strings(v, depth + 1, out)),
        _ => true,
    }
}

// Topology records form an identity graph. Include descendants and referenced
// edges/vertices, so face and edge picks cannot evade the body-level check.
fn entities(ir: &CadIr, body: &str) -> Result<BTreeSet<String>, String> {
    let wire =
        serde_json::to_value(&ir.geometry).map_err(|_| "body topology cannot be inspected")?;
    let mut graph: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let rows: Vec<_> = wire
        .as_object()
        .into_iter()
        .flat_map(|o| o.values())
        .filter_map(Value::as_array)
        .flatten()
        .collect();
    let ids: BTreeSet<_> = rows
        .iter()
        .filter_map(|r| r.get("id").and_then(Value::as_str))
        .collect();
    for row in &rows {
        let Some(id) = row.get("id").and_then(Value::as_str) else {
            continue;
        };
        let mut refs = BTreeSet::new();
        if !strings(row, 0, &mut refs) {
            return Err("body topology exceeds the inspection depth".into());
        }
        for target in refs
            .iter()
            .filter(|r| ids.contains(r.as_str()) && r.as_str() != id)
        {
            graph.entry(id.into()).or_default().insert(target.clone());
            graph.entry(target.clone()).or_default().insert(id.into());
        }
    }
    let mut found = BTreeSet::from([body.to_owned()]);
    let mut queue = VecDeque::from([body.to_owned()]);
    while let Some(id) = queue.pop_front() {
        for target in graph.get(&id).into_iter().flatten() {
            if found.insert(target.clone()) {
                queue.push_back(target.clone());
            }
        }
    }
    Ok(found)
}

fn unchanged_final(
    plan: &Plan,
    ir: &CadIr,
    states: &impl Reads,
    id: &str,
    later: &[&String],
) -> Result<Value, String> {
    let refuse = |why: &str| {
        format!("Imported body is not supported yet: no feature body payload or unique body state at its ordinal; {why}")
    };
    let final_ids: BTreeSet<String> = ir
        .geometry
        .bodies
        .iter()
        .map(|b| b.id.as_str().to_owned())
        .collect();
    let own = states.outputs(id);
    if own.len() > 1 || !own.is_subset(&final_ids) {
        return Err(refuse("the imported body's final identity is ambiguous"));
    }
    let mut attributed = BTreeSet::new();
    for next in later {
        let op = plan
            .features
            .get(*next)
            .and_then(|f| f.pointer("/definition/operation"))
            .ok_or_else(|| refuse("a later operation is missing"))?;
        if harmless(op) {
            continue;
        }
        // Native Imported steps also add independent bodies, provided their
        // final outputs are uniquely attributable. Unknown natives stay refused.
        let stored = kind(op) == Some("stored")
            && op.get("value").is_some_and(super::ops::is_imported_solid);
        if !adds_only(op) && !is_imported(op) && !stored {
            return Err(refuse(
                "a later feature may modify, consume, split, or pattern the imported body",
            ));
        }
        let mut made = states.outputs(next);
        if stored {
            made.extend(
                op.pointer("/value/bodies")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .map(str::to_owned),
            );
        }
        if (made.is_empty() && own.is_empty())
            || !made.is_subset(&final_ids)
            || !made.is_disjoint(&attributed)
            || !made.is_disjoint(&own)
        {
            return Err(refuse(
                "later independent final bodies cannot be uniquely attributed",
            ));
        }
        attributed.extend(made);
    }
    let mut remaining: BTreeSet<_> = if own.is_empty() {
        final_ids.difference(&attributed).cloned().collect()
    } else {
        own.clone()
    };
    // A body the source says no step made is not the import's.
    for body in ir.design.scopes.iter().flat_map(|scope| &scope.unproduced) {
        remaining.remove(body.as_str());
    }
    if remaining.len() != 1 {
        return Err(refuse(
            "final body count and creator attribution do not identify exactly one imported body",
        ));
    }
    let body = remaining
        .first()
        .ok_or_else(|| refuse("the final imported body is missing"))?;
    let mut protected = entities(ir, body).map_err(|why| refuse(&why))?;
    protected.insert(id.to_owned());
    for next in later {
        if states
            .consumed_by(next)
            .iter()
            .any(|b| b.id == *body || b.state_of.as_deref() == Some(body.as_str()))
        {
            return Err(refuse(
                "a later state consumes or changes the imported body",
            ));
        }
    }
    for next in later {
        let feature = plan
            .features
            .get(*next)
            .ok_or_else(|| refuse("a later feature is missing"))?;
        let mut refs = BTreeSet::new();
        if !strings(feature, 0, &mut refs) || !refs.is_disjoint(&protected) {
            return Err(refuse(
                "a later feature targets or picks the imported body or its entities",
            ));
        }
        // A sketch owned by a later operation may carry the actual face/edge pick.
        for sketch in super::json::rows(plan.design, "sketches")
            .filter(|s| s.get("owner").and_then(Value::as_str) == Some(next.as_str()))
        {
            let mut refs = BTreeSet::new();
            for entity in super::json::rows(plan.design, "sketch_entities")
                .filter(|e| e.get("sketch") == sketch.get("id"))
            {
                if !strings(entity, 0, &mut refs) {
                    return Err(refuse("a later sketch entity exceeds the inspection depth"));
                }
            }
            if !strings(sketch, 0, &mut refs) || !refs.is_disjoint(&protected) {
                return Err(refuse(
                    "a later sketch picks the imported body or its entities",
                ));
            }
        }
    }
    let proof = if own.is_empty() {
        "final_count_and_creator_attribution"
    } else {
        "surviving_body_identity"
    };
    Ok(base(&remaining.into_iter().collect::<Vec<_>>(), proof))
}
