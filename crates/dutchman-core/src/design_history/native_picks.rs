//! Shared input-state proof for native selection operands, before reader dispatch.
use super::json::{kind, payload, text};
use serde_json::{json, Value};

pub(super) const DISAGREEMENT: &str =
    "its resolved input identity and witness disagree or do not uniquely match its input state";

/// Normalize every selection in an operation before handing it to its reader.
/// Failed proofs retain the original typed operand and its reader's refusal.
pub(super) fn normalize(operation: &Value, feature: &str, states: &[Value]) -> Value {
    let mut result = operation.clone();
    visit(&mut result, feature, states, 0, None, false);
    result
}

fn visit(
    value: &mut Value,
    feature: &str,
    states: &[Value],
    depth: usize,
    expected: Option<&str>,
    many: bool,
) {
    if depth > 64 {
        return;
    }
    if value.get("at").is_some() && value.get("picks").is_some() {
        let mut proven = false;
        let mut inputs = states.iter().filter(|s| {
            text(s, "input_of") == Some(feature)
                && value.get("at").is_some_and(|at| {
                    s.get("selection_at") == Some(at)
                        || (s.get("selection_at").is_none()
                            && super::json::at_input(at, super::json::state_input_after(s)))
                })
        });
        let state = inputs.next();
        let state = state.filter(|_| inputs.next().is_none());
        if let Some(state) = state {
            if value.get("at").is_some_and(|at| {
                state.get("selection_at") == Some(at)
                    || super::json::at_input(at, super::json::state_input_after(state))
            }) {
                if let Some(picks) = value
                    .pointer_mut("/picks/value")
                    .and_then(Value::as_array_mut)
                {
                    if !picks.is_empty() && picks.len() <= 256 {
                        proven = true;
                        let mut projected = Vec::new();
                        for pick in picks.iter_mut() {
                            if let Some(targets) = resolve_members(pick, state, expected, many) {
                                let mut resolved = pick.clone();
                                let Some(fields) = resolved.as_object_mut() else {
                                    proven = false;
                                    projected.push(pick.clone());
                                    continue;
                                };
                                fields.insert("resolved".into(), json!(targets));
                                projected.push(resolved);
                                continue;
                            } else if contradicts(pick, state, expected) {
                                if let Some(fields) = pick.as_object_mut() {
                                    fields.insert("resolution".into(), json!({"kind":"unresolved","reason":"conflicting_identities"}));
                                }
                                proven = false;
                            } else {
                                proven = false;
                            }
                            projected.push(pick.clone());
                        }
                        if projected.len() <= 256 {
                            *picks = projected;
                        } else {
                            proven = false;
                        }
                    }
                }
            }
        }
        if proven {
            if let Some(fields) = value.as_object_mut() {
                fields.remove("native");
            }
        }
        if value.pointer("/picks/kind").and_then(Value::as_str) == Some("rule")
            && value.pointer("/at/kind").and_then(Value::as_str) == Some("input")
        {
            // Rule seeds and cached results retain the rule itself. Resolve only
            // individual members; propagation and exclusions remain reader checks.
            if let Some(rule) = value.pointer_mut("/picks/value") {
                visit_rule(rule, feature, states, depth + 1, expected, many);
            }
        }
        return;
    }
    match value {
        Value::Object(fields) => {
            let cut = split_targets(fields);
            for (key, child) in fields.iter_mut() {
                let operand = match key.as_str() {
                    "targets" if cut.is_some() => cut,
                    "faces" | "face" | "start_face" | "end_face" => Some("face"),
                    "edges" | "edge" => Some("edge"),
                    "bodies" | "body" => Some("body"),
                    _ => expected,
                };
                visit(
                    child,
                    feature,
                    states,
                    depth + 1,
                    operand,
                    match key.as_str() {
                        "bodies" | "faces" | "edges" | "removed" | "targets" | "seeds" => true,
                        "body" | "face" | "edge" | "target" => false,
                        _ => many,
                    },
                );
            }
        }
        Value::Array(rows) => {
            for child in rows {
                visit(child, feature, states, depth + 1, expected, many);
            }
        }
        _ => {}
    }
}

/// What the `targets` of a split that keeps every piece are: the form of its pieces says it, so a
/// face witness on a body target proves the body that owns the face, not the face.
fn split_targets(fields: &serde_json::Map<String, Value>) -> Option<&'static str> {
    if fields.get("kind").and_then(Value::as_str) != Some("by_tools") {
        return None;
    }
    let kept = fields
        .get("kept")
        .filter(|kept| kind(kept) == Some("all"))?;
    match text(payload(kept), "form") {
        Some("bodies") => Some("body"),
        Some("faces") => Some("face"),
        _ => None,
    }
}

fn visit_rule(
    value: &mut Value,
    feature: &str,
    states: &[Value],
    depth: usize,
    expected: Option<&str>,
    many: bool,
) {
    if depth > 64 {
        return;
    }
    if let Some(rows) = value
        .as_array()
        .filter(|rows| rows.iter().all(|row| row.get("target").is_some()))
    {
        let mut selection = json!({"at":{"kind":"input"},"picks":{"kind":"named","value":rows}});
        visit(&mut selection, feature, states, depth + 1, expected, many);
        if let Some(rows) = selection.pointer("/picks/value") {
            *value = rows.clone();
        }
        return;
    }
    match value {
        Value::Object(fields) => {
            // A rule over the edges of its seeds is seeded with faces, not with edges.
            let of_edges = fields.get("rule").is_some_and(|rule| {
                kind(rule) == Some("of") && kind(payload(rule)) == Some("edge")
            });
            for (key, child) in fields.iter_mut() {
                let expected = if of_edges && key == "seeds" {
                    Some("face")
                } else {
                    expected
                };
                visit_rule(child, feature, states, depth + 1, expected, many);
            }
        }
        Value::Array(rows) => {
            for child in rows {
                visit_rule(child, feature, states, depth + 1, expected, many);
            }
        }
        _ => {}
    }
}

pub(super) fn resolve_members(
    pick: &Value,
    state: &Value,
    expected: Option<&str>,
    many: bool,
) -> Option<Vec<Value>> {
    let rows = pick.get("resolved").and_then(Value::as_array);
    let Some(rows) = rows.filter(|rows| rows.len() > 1) else {
        return resolve(pick, state, expected).map(|target| vec![target]);
    };
    if !many || rows.len() > 256 {
        return None;
    }
    let expected = expected.or_else(|| rows.first().and_then(kind));
    let mut targets = Vec::new();
    for row in rows {
        let mut single = pick.clone();
        if let Some(fields) = single.as_object_mut() {
            fields.insert("resolved".into(), json!([row]));
            fields.remove("witness");
        }
        let target = resolve(&single, state, expected)?;
        // A list states each member by identity; the pick's one name cannot replace one.
        if target != *row || targets.contains(&target) {
            return None;
        }
        targets.push(target);
    }
    if pick.get("witness").is_some_and(|v| !v.is_null())
        && !targets
            .iter()
            .any(|target| witness_agrees(pick, state, target, expected) == Some(true))
    {
        return None;
    }
    Some(targets)
}

/// The kinds of target whose resolved identity and witness this step may compare.
fn comparable(pick: &Value) -> bool {
    matches!(pick.get("target").and_then(kind), Some("native" | "entity"))
        && ["context", "domain", "resolution"]
            .iter()
            .all(|key| pick.get(*key).is_none_or(Value::is_null))
}

/// `target` when the state holds it exactly once and it is the kind the operand expects.
fn held(target: &Value, state: &Value, expected: Option<&str>) -> Option<Value> {
    if expected.is_some_and(|expected| kind(target) != Some(expected)) {
        return None;
    }
    let key = match kind(target)? {
        "edge" => "edges",
        "face" => "faces",
        "body" => "bodies",
        _ => return None,
    };
    let members = state.get(key)?.as_array().filter(|v| v.len() <= 10_000)?;
    (members.iter().filter(|id| *id == payload(target)).count() == 1).then(|| target.clone())
}

/// Whether the pick is part of a sketch. A body face on the sketch's plane is not that part.
fn in_sketch(pick: &Value) -> bool {
    matches!(
        pick.pointer("/target/value/within").and_then(kind),
        Some("sketch" | "spatial_sketch")
    )
}

/// Whether every resolved identity is an input member and the witness describes another one.
/// A pick whose two sides cannot be compared does not contradict itself.
fn contradicts(pick: &Value, state: &Value, expected: Option<&str>) -> bool {
    comparable(pick)
        && pick.get("witness").is_some_and(|v| !v.is_null())
        && pick
            .get("resolved")
            .and_then(Value::as_array)
            .is_some_and(|rows| {
                !rows.is_empty()
                    && rows.len() <= 256
                    && rows.iter().all(|row| {
                        held(row, state, expected).is_some_and(|target| {
                            witness_agrees(pick, state, &target, expected) == Some(false)
                        })
                    })
            })
}

/// Whether the witness describes `target`, or `None` when the state cannot tell.
fn witness_agrees(
    pick: &Value,
    state: &Value,
    target: &Value,
    expected: Option<&str>,
) -> Option<bool> {
    let witness = pick.get("witness")?;
    let stored = match kind(target)? {
        "edge" => member_row(state, "edge_geometry", "edge", payload(target))
            .and_then(|sample| super::ops::blend_witness_compares(witness, sample)),
        "face" => member_row(state, "face_geometry", "face", payload(target))
            .and_then(|row| face_agrees(witness, row.get("surface")?)),
        _ => None,
    };
    stored.or_else(|| {
        let mut witnessed = pick.clone();
        let fields = witnessed.as_object_mut()?;
        fields.remove("resolved");
        fields.remove("native");
        fields.insert("target".into(), json!({"kind":"native","value":{}}));
        resolve(&witnessed, state, expected)
            .filter(|found| kind(found) == kind(target))
            .map(|found| found == *target)
    })
}

pub(super) fn member_row<'a>(
    state: &'a Value,
    arena: &str,
    key: &str,
    id: &Value,
) -> Option<&'a Value> {
    let mut rows = state
        .get(arena)?
        .as_array()
        .filter(|rows| rows.len() <= 10_000)?
        .iter()
        .filter(|row| row.get(key) == Some(id));
    rows.next().filter(|_| rows.next().is_none())
}

/// The witness surface, when nothing else is stated beside it.
fn only_surface(witness: &Value) -> Option<&Value> {
    let empty = |v: &Value| v.is_null() || v.as_array().is_some_and(Vec::is_empty);
    witness
        .as_object()?
        .iter()
        .all(|(key, value)| key == "surface" || empty(value))
        .then(|| witness.get("surface"))
        .flatten()
        .filter(|surface| !surface.is_null())
}

/// Whether a face the state could not sample lies on the witnessed surface. A surface witness
/// cannot tell that face from a sampled one beside it.
pub(super) fn unsampled_face_on(state: &Value, surface: &Value) -> bool {
    let witness = json!({ "surface": surface });
    state
        .get("unsampled_faces")
        .and_then(Value::as_array)
        .is_some_and(|rows| {
            rows.iter().any(|row| {
                row.get("surface")
                    .is_some_and(|other| face_agrees(&witness, other) == Some(true))
            })
        })
}

/// One plane can state any of its points as its origin, and either side as its normal.
/// Other surfaces compare only when both sides state the same fields.
pub(super) fn face_agrees(witness: &Value, surface: &Value) -> Option<bool> {
    let Some(stated) = only_surface(witness) else {
        return placed_on(witness, surface);
    };
    if stated == surface {
        return Some(true);
    }
    if kind(stated) != Some("plane") || kind(surface) != Some("plane") {
        return None;
    }
    let ((a, n), (b, m)) = (plane(stated)?, plane(surface)?);
    let between = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    Some(dot(n, m).abs() >= 1.0 - 1e-9 && dot(between, m).abs() <= 1e-7)
}

/// `Some(true)` when a witness of one point and one direction, and nothing else, is a point of
/// the plane with its normal, or a point of the cylinder's axis with the axis direction. The
/// contract does not say what the direction of a face is, so a mismatch is no contradiction.
fn placed_on(witness: &Value, surface: &Value) -> Option<bool> {
    let empty = |v: &Value| v.is_null() || v.as_array().is_some_and(Vec::is_empty);
    if !witness
        .as_object()?
        .iter()
        .all(|(key, value)| matches!(key.as_str(), "point" | "direction") || empty(value))
    {
        return None;
    }
    let point = vector(witness, "point")?;
    let direction = unit(vector(witness, "direction")?)?;
    let (origin, axis) = match kind(surface)? {
        "plane" => plane(surface)?,
        "cylinder" => {
            let fields = surface.get("value").unwrap_or(surface);
            (vector(fields, "origin")?, unit(vector(fields, "axis")?)?)
        }
        _ => return None,
    };
    let from = [
        point[0] - origin[0],
        point[1] - origin[1],
        point[2] - origin[2],
    ];
    let along = dot(from, axis);
    let off = if kind(surface) == Some("plane") {
        along.abs()
    } else {
        (dot(from, from) - along * along).max(0.0).sqrt()
    };
    (off <= 1e-7 && dot(direction, axis).abs() >= 1.0 - 1e-9).then_some(true)
}

pub(super) fn plane(surface: &Value) -> Option<([f64; 3], [f64; 3])> {
    let fields = surface.get("value").unwrap_or(surface);
    Some((vector(fields, "origin")?, unit(vector(fields, "normal")?)?))
}

fn vector(fields: &Value, key: &str) -> Option<[f64; 3]> {
    let row = fields.get(key)?;
    let at = |axis: &str| row.get(axis)?.as_f64().filter(|v| v.is_finite());
    Some([at("x")?, at("y")?, at("z")?])
}

fn unit(v: [f64; 3]) -> Option<[f64; 3]> {
    let length = dot(v, v).sqrt();
    (length > 1e-9).then(|| v.map(|c| c / length))
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub(super) fn resolve(pick: &Value, state: &Value, expected: Option<&str>) -> Option<Value> {
    if !comparable(pick) {
        return None;
    }
    if pick.as_object().is_none_or(|fields| {
        fields.keys().any(|key| {
            !matches!(
                key.as_str(),
                "target" | "native" | "resolved" | "witness" | "context" | "domain" | "resolution"
            )
        })
    }) {
        return None;
    }
    if let Some(rows) = pick.get("resolved").filter(|v| !v.is_null()) {
        if rows.as_array().is_none_or(|rows| rows.len() != 1) {
            return None;
        }
        if let Some([target]) = rows.as_array().map(Vec::as_slice) {
            if let Some(target) = held(target, state, expected) {
                if pick.get("witness").is_some_and(|v| !v.is_null())
                    && witness_agrees(pick, state, &target, expected) != Some(true)
                {
                    return None;
                }
                return Some(target);
            }
        }
    }
    if pick.get("target").and_then(kind) != Some("native") || in_sketch(pick) {
        return None;
    }
    let mut matches = Vec::new();
    if let Some(edges) = state
        .get("edges")
        .and_then(Value::as_array)
        .filter(|v| v.len() <= 10_000)
    {
        if let Ok(id) = super::ops::resolve_blend_edge(pick, state, edges) {
            if edges
                .iter()
                .filter(|edge| edge.as_str() == Some(id))
                .count()
                == 1
            {
                matches.push(json!({"kind":"edge","value":id}));
            }
        }
    }
    if let Some(surface) = pick.get("witness").and_then(only_surface) {
        let members = state.get("faces").and_then(Value::as_array);
        if let Some(rows) = state
            .get("face_geometry")
            .and_then(Value::as_array)
            .filter(|rows| rows.len() <= 10_000 && !unsampled_face_on(state, surface))
        {
            let candidates: Vec<_> = rows
                .iter()
                .filter(|row| row.get("surface") == Some(surface))
                .filter_map(|row| row.get("face"))
                .filter(|id| {
                    members.is_some_and(|members| {
                        members.len() <= 10_000
                            && members.iter().filter(|member| *member == *id).count() == 1
                    })
                })
                .collect();
            if let [id] = candidates.as_slice() {
                matches.push(json!({"kind":"face","value":id}));
            }
        }
    }
    if expected == Some("body") {
        let owners = state
            .get("face_owners")?
            .as_array()
            .filter(|v| v.len() <= 10_000)?;
        let mut bodies = Vec::new();
        for target in &matches {
            if kind(target) == Some("face") {
                let mut owned = owners
                    .iter()
                    .filter(|row| row.get("face") == Some(payload(target)));
                let row = owned.next()?;
                if owned.next().is_some() {
                    return None;
                }
                let body = json!({"kind":"body","value":row.get("body")?});
                let body = held(&body, state, expected)?;
                if !bodies.contains(&body) {
                    bodies.push(body);
                }
            }
        }
        return match bodies.as_slice() {
            [body] => Some(body.clone()),
            _ => None,
        };
    }
    // A stale identity may be replaced only by a member of the kind it states.
    let stated = pick.pointer("/resolved/0/kind").and_then(Value::as_str);
    matches.retain(|target| {
        expected
            .or(stated)
            .is_none_or(|expected| kind(target) == Some(expected))
    });
    match matches.as_slice() {
        [target] => Some(target.clone()),
        _ => None,
    }
}

/// The Inventor codec preserves its resolved sketch-generated names as feature-scoped
/// native text in design selections. Carry the released representation to the writer,
/// which proves the producer, sketch geometry, and edge on the replayed input body.
/// Opaque native names and other codecs do not establish a generated edge.
pub(super) fn generated_edges(picks: &[&Value]) -> Option<Vec<Value>> {
    inventor_sketch_generated_edges(picks)
}

fn inventor_sketch_generated_edges(picks: &[&Value]) -> Option<Vec<Value>> {
    picks
        .iter()
        .map(|pick| {
            if ["context", "domain", "resolved", "witness"]
                .iter()
                .any(|key| pick.get(*key).is_some_and(|v| !v.is_null()))
                || pick.pointer("/target/kind")?.as_str()? != "native"
                || pick.pointer("/target/value/within/kind")?.as_str()? != "feature"
                || pick.pointer("/native/codec")?.as_str()? != "inventor"
                || pick.pointer("/native/value/kind")?.as_str()? != "text"
            {
                return None;
            }
            let producer = pick.pointer("/target/value/within/value")?.as_str()?;
            let local = pick.pointer("/native/value/value")?.as_str()?;
            let rest = local.strip_prefix("inventor:nmx:")?;
            let (family, rest) = rest.split_once(":sketch-entity:")?;
            let (entity, role) = rest.rsplit_once(":role:")?;
            if producer.trim().is_empty()
                || family.is_empty()
                || entity.is_empty()
                || !matches!(role, "2" | "10" | "18")
            {
                return None;
            }
            Some(json!({"feature":producer,"local_id":local}))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolved_targets_require_unique_input_membership_for_each_kind() {
        for (kind, members) in [("edge", "edges"), ("face", "faces"), ("body", "bodies")] {
            let mut state = json!({"input_of":"f"});
            state[members] = json!(["member"]);
            let pick =
                json!({"target":{"kind":"native"},"resolved":[{"kind":kind,"value":"member"}]});
            assert_eq!(
                resolve(&pick, &state, None),
                Some(json!({"kind":kind,"value":"member"}))
            );
            state[members] = json!(["other"]);
            assert!(resolve(&pick, &state, None).is_none());
            state[members] = json!(["member", "member"]);
            assert!(resolve(&pick, &state, None).is_none());
        }
    }

    #[test]
    fn unresolved_native_operands_and_wrong_states_remain_typed() {
        let operation = json!({"kind":"shell","value":{"thickness":2.0,"faces":{
            "at":{"kind":"input"},"picks":{"kind":"named","value":[{
            "target":{"kind":"native"},"resolved":[{"kind":"face","value":"member"}]}]}}}});
        let state = json!({"input_of":"other","faces":["member"]});
        assert_eq!(normalize(&operation, "f", &[state]), operation);
        let pick = json!({"target":{"kind":"native"}});
        assert!(resolve(&pick, &json!({}), None).is_none());
    }

    #[test]
    fn a_face_witness_is_refused_beside_an_unsampled_face_on_the_same_plane() {
        let plane = |x: f64, z: f64| {
            json!({"kind":"plane","value":{"origin":{"x":x,"y":0.0,"z":z},
                "normal":{"x":0.0,"y":0.0,"z":1.0}}})
        };
        let pick = json!({"target":{"kind":"native"},
            "resolved":[{"kind":"face","value":"unsampled"}],
            "witness":{"surface":plane(0.0, 0.0)}});
        let mut state = json!({"input_of":"f","faces":["sampled"],
            "face_geometry":[{"face":"sampled","surface":plane(0.0, 0.0)}],
            "unsampled_faces":[{"face":"unsampled","surface":plane(5.0, 0.0)}]});
        assert_eq!(resolve(&pick, &state, Some("face")), None);
        // An unsampled face elsewhere leaves the witness unique.
        state["unsampled_faces"][0]["surface"] = plane(0.0, 1.0);
        assert_eq!(
            resolve(&pick, &state, Some("face")),
            Some(json!({"kind":"face","value":"sampled"}))
        );
    }

    #[test]
    fn face_witness_must_match_exactly_one_input_member() {
        let surface = json!({"kind":"plane","value":{"origin":{"x":0.0,"y":0.0,"z":0.0},"normal":{"x":0.0,"y":0.0,"z":1.0}}});
        let pick = json!({"target":{"kind":"native"},"witness":{"surface":surface}});
        let mut state = json!({"id":"input","input_of":"f","faces":["a", "b"],"face_geometry":[{"face":"a","surface":surface}]});
        assert_eq!(
            resolve(&pick, &state, None),
            Some(json!({"kind":"face","value":"a"}))
        );
        state["face_geometry"] =
            json!([{"face":"a","surface":surface},{"face":"b","surface":surface}]);
        assert!(resolve(&pick, &state, None).is_none());
    }
}

#[cfg(test)]
mod ownership_tests {
    use super::*;

    #[test]
    fn witnessed_face_proves_only_its_unique_input_owner() {
        let surface = json!({"kind":"plane"});
        let pick = json!({"target":{"kind":"native"},"witness":{"surface":surface}});
        let mut state = json!({"id":"input","input_of":"f","faces":["face"],"bodies":["body"],
            "face_geometry":[{"face":"face","surface":surface}],
            "face_owners":[{"face":"face","body":"body"}]});
        assert_eq!(
            resolve(&pick, &state, Some("body")),
            Some(json!({"kind":"body","value":"body"}))
        );
        state["face_owners"] =
            json!([{"face":"face","body":"body"},{"face":"face","body":"other"}]);
        assert!(resolve(&pick, &state, Some("body")).is_none());
        state["face_owners"] = json!([{"face":"face","body":"other"}]);
        assert!(resolve(&pick, &state, Some("body")).is_none());
    }

    #[test]
    fn edge_witness_requires_unique_input_geometry_and_the_expected_kind() {
        let start = json!({"x":0.0,"y":0.0,"z":0.0});
        let end = json!({"x":4.0,"y":0.0,"z":0.0});
        let point = json!({"x":2.0,"y":0.0,"z":0.0});
        let direction = json!({"x":1.0,"y":0.0,"z":0.0});
        let pick = json!({"target":{"kind":"native"},"witness":{
            "endpoints":[start,end],"point":point,"direction":direction,"curves":[{"kind":"line"}]}});
        let mut state = json!({"input_of":"f","edges":["a","b"],"edge_geometry":[{
            "edge":"a","start":start,"end":end,"interior":point,"tangent":direction,"curve_kind":"line"}]});
        assert_eq!(
            resolve(&pick, &state, Some("edge")),
            Some(json!({"kind":"edge","value":"a"}))
        );
        assert!(resolve(&pick, &state, Some("face")).is_none());
        let mut duplicate = state["edge_geometry"][0].clone();
        duplicate["edge"] = json!("b");
        state["edge_geometry"]
            .as_array_mut()
            .unwrap()
            .push(duplicate);
        assert!(resolve(&pick, &state, Some("edge")).is_none());
    }
}

#[cfg(test)]
mod stored_path_tests {
    use super::*;

    #[test]
    fn stored_entity_paths_use_resolved_input_membership() {
        let pick = json!({"target":{"kind":"entity","value":{"kind":"generated","value":{
            "kind":"face","feature":"test:design:feature#1","index":0}}},
            "native":{"codec":"solidworks","value":{"kind":"integers","value":[3,7]}},
            "resolved":[{"kind":"face","value":"test:brep:face#1"}]});
        let _: cadmpeg_ir::design::selection::Picked =
            serde_json::from_value(pick.clone()).unwrap();
        let state = json!({"id":"input","input_of":"f","faces":["test:brep:face#1"]});
        assert_eq!(
            resolve(&pick, &state, Some("face")),
            Some(json!({"kind":"face","value":"test:brep:face#1"}))
        );
        assert!(resolve(&pick, &state, Some("edge")).is_none());
    }

    #[test]
    fn a_resolved_edge_cannot_override_a_disagreeing_witness() {
        let point = |x| json!({"x":x,"y":0.0,"z":0.0});
        let mut pick = json!({"target":{"kind":"native","value":{}},
            "resolved":[{"kind":"edge","value":"edge"}],"witness":{
                "endpoints":[point(0.0),point(4.0)],"point":point(2.0),
                "direction":{"x":1.0,"y":0.0,"z":0.0},"curves":[{"kind":"line"}]}});
        let state = json!({"input_of":"f","edges":["edge"],"edge_geometry":[{"edge":"edge",
            "start":point(0.0),"end":point(4.0),"interior":point(2.0),
            "tangent":{"x":1.0,"y":0.0,"z":0.0},"curve_kind":"line"}]});
        assert!(resolve(&pick, &state, Some("edge")).is_some());
        pick["witness"]["point"] = point(20.0);
        assert!(resolve(&pick, &state, Some("edge")).is_none());
        let operation = json!({"kind":"fillet","value":{"edges":{"at":{"kind":"input"},"picks":{"kind":"named","value":[pick]}}}});
        let normalized = normalize(&operation, "f", &[state]);
        assert_eq!(
            normalized.pointer("/value/edges/picks/value/0/resolution/reason"),
            Some(&json!("conflicting_identities"))
        );
    }
}

#[cfg(test)]
mod operation_tests {
    use super::*;

    #[test]
    fn resolved_operands_reach_the_shared_proof_before_each_reader() {
        for (family, field, topology, members) in [
            ("extrude", "targets", "body", "bodies"),
            ("fillet", "edges", "edge", "edges"),
            ("chamfer", "edges", "edge", "edges"),
            ("delete_faces", "faces", "face", "faces"),
            ("extrude", "target", "face", "faces"),
            ("hole", "start", "face", "faces"),
            ("split", "tools", "face", "faces"),
            ("shell", "removed", "face", "faces"),
            ("draft", "faces", "face", "faces"),
            ("transform_bodies", "bodies", "body", "bodies"),
            ("pattern", "bodies", "body", "bodies"),
            ("loft", "form", "face", "faces"),
            ("sweep", "path", "edge", "edges"),
        ] {
            let pick = json!({"target":{"kind":"native","value":{}},"native":{"codec":"synthetic"},
                "resolved":[{"kind":topology,"value":"member"}]});
            let mut operation = json!({"kind":family,"value":{}});
            operation["value"][field] =
                json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[pick]}});
            let mut state = json!({"input_of":"f"});
            state[members] = json!(["member"]);
            let normalized = normalize(&operation, "f", &[state.clone()]);
            assert_eq!(
                normalized["value"][field]["picks"]["value"][0]["resolved"][0]["kind"], topology,
                "{family}/{field}"
            );
            assert_eq!(
                normalized["value"][field]["picks"]["value"][0]["resolved"][0]["value"],
                "member"
            );
            state["input_of"] = json!("other");
            assert_eq!(normalize(&operation, "f", &[state]), operation);
        }
    }
}

#[cfg(test)]
mod list_tests {
    use super::*;

    #[test]
    fn resolved_lists_expand_only_for_list_operands() {
        for (topology, arena) in [("edge", "edges"), ("face", "faces"), ("body", "bodies")] {
            let pick = json!({"target":{"kind":"native","value":{}},"resolved":[
                {"kind":topology,"value":"a"},{"kind":topology,"value":"b"}]});
            let mut state = json!({"input_of":"f"});
            state[arena] = json!(["a", "b"]);
            assert_eq!(
                resolve_members(&pick, &state, Some(topology), true),
                Some(
                    json!([
                {"kind":topology,"value":"a"},{"kind":topology,"value":"b"}])
                    .as_array()
                    .unwrap()
                    .clone()
                )
            );
            assert!(resolve_members(&pick, &state, Some(topology), false).is_none());
            state[arena] = json!(["a"]);
            assert!(resolve_members(&pick, &state, Some(topology), true).is_none());
        }
    }

    #[test]
    fn a_native_name_cannot_replace_a_list_member_the_state_lacks() {
        let name = json!({"codec":"synthetic","value":{"kind":"integers","value":[7]}});
        let pick = json!({"target":{"kind":"native","value":{}},"native":name,"resolved":[
            {"kind":"edge","value":"a"},{"kind":"edge","value":"b"}]});
        let state = json!({"input_of":"f","edges":["a","c"],"entity_names":[
            {"entity":{"kind":"edge","value":"c"},"native":name}]});
        assert!(resolve_members(&pick, &state, Some("edge"), true).is_none());
    }

    #[test]
    fn a_stale_identity_is_not_replaced_by_another_kind() {
        let surface = json!({"kind":"plane"});
        let mut pick = json!({"target":{"kind":"native","value":{}},
            "resolved":[{"kind":"vertex","value":"v"}],"witness":{"surface":surface}});
        let state = json!({"input_of":"f","faces":["a"],
            "face_geometry":[{"face":"a","surface":surface}]});
        assert!(resolve(&pick, &state, None).is_none());
        pick["resolved"][0]["kind"] = json!("face");
        assert!(resolve(&pick, &state, None).is_some());
    }

    #[test]
    fn a_list_witness_must_prove_one_of_its_resolved_members() {
        let surface = json!({"kind":"plane"});
        let mut pick = json!({"target":{"kind":"entity","value":{}},"resolved":[
            {"kind":"face","value":"a"},{"kind":"face","value":"b"}],"witness":{"surface":surface}});
        let state = json!({"id":"input","input_of":"f","faces":["a","b","c"],
            "face_geometry":[{"face":"b","surface":surface}]});
        assert_eq!(
            resolve_members(&pick, &state, Some("face"), true)
                .unwrap()
                .len(),
            2
        );
        assert!(resolve_members(&pick, &state, Some("face"), false).is_none());
        pick["resolved"][1]["value"] = json!("c");
        assert!(resolve_members(&pick, &state, Some("face"), true).is_none());
    }
}

#[cfg(test)]
mod wire_tests {
    use super::*;

    #[test]
    fn normalized_resolved_lists_remain_valid_design_selections() {
        for (topology, arena) in [("edge", "edges"), ("face", "faces"), ("body", "bodies")] {
            let first = format!("test:brep:{topology}#1");
            let second = format!("test:brep:{topology}#2");
            let selection = json!({"at":{"kind":"input"},"picks":{"kind":"named","value":[{
                "target":{"kind":"native","value":{}},"resolved":[
                    {"kind":topology,"value":first},{"kind":topology,"value":second}]}]}});
            let mut state = json!({"input_of":"f"});
            state[arena] = json!([first, second]);
            let mut operation = json!({"kind":"synthetic","value":{}});
            operation["value"][arena] = selection;
            let normalized = normalize(&operation, "f", &[state]);
            let selected = normalized["value"][arena].clone();
            let _: cadmpeg_ir::design::selection::OrderedSelection =
                serde_json::from_value(selected.clone()).unwrap();
            assert_eq!(selected["picks"]["value"].as_array().unwrap().len(), 1);
            assert_eq!(selected["picks"]["value"][0]["target"]["kind"], "native");
            assert_eq!(selected["picks"]["value"][0]["resolved"][0]["value"], first);
            assert_eq!(
                selected["picks"]["value"][0]["resolved"][1]["value"],
                second
            );
        }
    }
}

#[cfg(test)]
mod comparison_tests {
    use super::*;

    fn at(x: f64, y: f64, z: f64) -> Value {
        json!({"x":x,"y":y,"z":z})
    }
    fn plane_at(origin: Value, normal: Value) -> Value {
        json!({"kind":"plane","origin":origin,"normal":normal,"u_axis":at(1.0, 0.0, 0.0)})
    }
    fn operation(pick: &Value) -> Value {
        json!({"kind":"hole","value":{"positions":{"kind":"points","value":{"points":{
            "at":{"kind":"input"},"picks":{"kind":"named","value":[pick]}}}}}})
    }
    fn mark(normalized: &Value) -> Option<&Value> {
        normalized.pointer("/value/positions/value/points/picks/value/0/resolution")
    }

    #[test]
    fn a_split_target_is_proven_as_the_kind_its_pieces_have() {
        let surface = plane_at(at(0.0, 0.0, 4.0), at(0.0, 0.0, 1.0));
        let state = json!({"input_of":"split","bodies":["body"],"faces":["face"],
            "face_geometry":[{"face":"face","surface":surface}],
            "face_owners":[{"face":"face","body":"body"}]});
        for (form, kind) in [("bodies", "body"), ("faces", "face")] {
            let operation = json!({"kind":"split","value":{"mode":{"kind":"by_tools",
                "targets":{"at":{"kind":"input"},"picks":{"kind":"named","value":[{
                    "target":{"kind":"native","value":{}},"witness":{"surface":surface}}]}},
                "kept":{"kind":"all","value":{"form":form}}}}});
            let normalized = normalize(&operation, "split", std::slice::from_ref(&state));
            assert_eq!(
                normalized.pointer("/value/mode/targets/picks/value/0/resolved"),
                Some(&json!([{"kind":kind,"value":kind}])),
                "{form}"
            );
        }
    }

    #[test]
    fn a_hole_point_pick_with_resolved_and_witness_stays_untouched() {
        // A sketch point names itself. Its resolved vertex is not a member this step compares.
        let mut pick = json!({"target":{"kind":"sketch_entity","value":"test:design:sketch-entity#22"},
            "resolved":[{"kind":"vertex","value":"test:design:vertex#5"}],
            "witness":{"point":at(1.0, 2.0, 0.0),"curves":[]},
            "native":{"codec":"fusion","value":{"kind":"text","value":"pt"}}});
        let state = json!({"input_of":"hole","edges":["e"],"faces":["f"],"bodies":["b"],
            "vertices":["test:design:vertex#5"],"edge_geometry":[],"face_geometry":[],"face_owners":[]});
        for target in ["sketch_entity", "vertex", "native"] {
            pick["target"]["kind"] = json!(target);
            let operation = operation(&pick);
            assert_eq!(
                normalize(&operation, "hole", std::slice::from_ref(&state)),
                operation,
                "{target}"
            );
        }
    }

    #[test]
    fn a_pick_with_a_context_or_domain_is_not_called_a_conflict() {
        let surface = plane_at(at(0.0, 0.0, 0.0), at(0.0, 0.0, 1.0));
        let state = json!({"input_of":"hole","faces":["a"],"face_geometry":[{"face":"a",
            "surface":plane_at(at(0.0, 0.0, 9.0), at(0.0, 0.0, 1.0))}]});
        for key in ["context", "domain"] {
            let mut pick = json!({"target":{"kind":"native","value":{}},
                "resolved":[{"kind":"face","value":"a"}],"witness":{"surface":surface,"curves":[]}});
            pick[key] = json!({"kind":"synthetic"});
            let operation = operation(&pick);
            assert_eq!(
                normalize(&operation, "hole", std::slice::from_ref(&state)),
                operation,
                "{key}"
            );
        }
    }

    #[test]
    fn a_plane_witness_agrees_with_its_face_from_any_origin_and_side() {
        let pick = |surface: Value| {
            json!({"target":{"kind":"native","value":{}},"resolved":[{"kind":"face","value":"a"}],
                "witness":{"surface":surface,"curves":[]}})
        };
        let state = json!({"input_of":"hole","faces":["a","b"],"face_geometry":[
            {"face":"a","surface":plane_at(at(5.0, 5.0, 10.0), at(0.0, 0.0, 1.0))}]});
        for (origin, normal) in [
            (at(-9.9, -0.2, 10.0), at(0.0, 0.0, 1.0)),
            (at(0.0, 0.0, 10.0), at(0.0, 0.0, -1.0)),
        ] {
            assert_eq!(
                resolve(&pick(plane_at(origin, normal)), &state, Some("face")),
                Some(json!({"kind":"face","value":"a"}))
            );
        }
        for (origin, normal) in [
            (at(0.0, 0.0, 10.1), at(0.0, 0.0, 1.0)),
            (at(5.0, 5.0, 10.0), at(0.0, 1.0, 0.0)),
        ] {
            let normalized = normalize(
                &operation(&pick(plane_at(origin, normal))),
                "hole",
                std::slice::from_ref(&state),
            );
            assert_eq!(
                mark(&normalized),
                Some(&json!({"kind":"unresolved","reason":"conflicting_identities"}))
            );
        }
    }

    #[test]
    fn a_point_and_a_direction_confirm_the_face_the_source_names() {
        let plane = plane_at(at(5.0, 5.0, 10.0), at(0.0, 0.0, 1.0));
        let cylinder = json!({"kind":"cylinder","origin":at(3.0, 0.0, 0.0),
            "axis":at(0.0, 0.0, 1.0),"radius":2.0});
        let state = json!({"input_of":"hole","faces":["a","c"],"face_geometry":[
            {"face":"a","surface":plane},{"face":"c","surface":cylinder}]});
        let pick = |face: &str, point: Value, direction: Value| {
            json!({"target":{"kind":"native","value":{}},"resolved":[{"kind":"face","value":face}],
                "witness":{"point":point,"direction":direction,"curves":[]}})
        };
        for (face, point, direction) in [
            ("a", at(-2.0, 7.0, 10.0), at(0.0, 0.0, -1.0)),
            ("c", at(3.0, 0.0, 40.0), at(0.0, 0.0, 1.0)),
        ] {
            assert_eq!(
                resolve(&pick(face, point, direction), &state, Some("face")),
                Some(json!({"kind":"face","value":face}))
            );
        }
        for (face, point, direction) in [
            ("a", at(0.0, 0.0, 10.1), at(0.0, 0.0, 1.0)),
            ("a", at(0.0, 0.0, 10.0), at(1.0, 0.0, 0.0)),
            ("c", at(4.0, 0.0, 0.0), at(0.0, 0.0, 1.0)),
            ("c", at(3.0, 0.0, 0.0), at(1.0, 0.0, 0.0)),
        ] {
            let pick = pick(face, point, direction);
            assert!(resolve(&pick, &state, Some("face")).is_none());
            let operation = operation(&pick);
            assert_eq!(
                normalize(&operation, "hole", std::slice::from_ref(&state)),
                operation
            );
        }
        // Without a stated face, a point and a direction choose none.
        let mut unnamed = pick("a", at(0.0, 0.0, 10.0), at(0.0, 0.0, 1.0));
        unnamed["resolved"] = Value::Null;
        assert!(resolve(&unnamed, &state, Some("face")).is_none());
    }

    #[test]
    fn a_witness_the_state_cannot_compare_is_neither_proof_nor_conflict() {
        // Face b is a member, but the state holds no surface for it.
        let pick = json!({"target":{"kind":"native","value":{}},"resolved":[{"kind":"face","value":"b"}],
            "witness":{"surface":plane_at(at(0.0, 0.0, 0.0), at(0.0, 0.0, 1.0)),"curves":[]}});
        let state = json!({"input_of":"hole","faces":["a","b"],"face_geometry":[]});
        assert!(resolve(&pick, &state, Some("face")).is_none());
        let operation = operation(&pick);
        assert_eq!(normalize(&operation, "hole", &[state]), operation);
    }

    #[test]
    fn a_pick_in_a_sketch_is_not_the_body_face_on_its_plane() {
        let surface = plane_at(at(0.0, 0.0, 0.0), at(0.0, 0.0, 1.0));
        let state = json!({"input_of":"hole","faces":["a"],
            "face_geometry":[{"face":"a","surface":surface}]});
        let face = json!({"kind":"face","value":"a"});
        for (owner, expected) in [
            ("sketch", None),
            ("spatial_sketch", None),
            ("feature", Some(&face)),
        ] {
            let mut pick = json!({"target":{"kind":"native","value":{
                    "within":{"kind":owner,"value":"test:design:owner#1"}}},
                "witness":{"surface":surface,"curves":[]}});
            for operand in [None, Some("face")] {
                assert_eq!(
                    resolve(&pick, &state, operand).as_ref(),
                    expected,
                    "{owner}"
                );
            }
            // An identity the source states is not inferred from the plane.
            pick["resolved"] = json!([face]);
            assert_eq!(
                resolve(&pick, &state, None).as_ref(),
                Some(&face),
                "{owner}"
            );
        }
    }

    #[test]
    fn a_witness_replaces_an_identity_from_another_state() {
        // The resolved name belongs to another state; the witness matches one input face.
        let surface = plane_at(at(0.0, 0.0, 0.0), at(0.0, 0.0, 1.0));
        let pick = json!({"target":{"kind":"native","value":{}},
            "resolved":[{"kind":"face","value":"later"}],"witness":{"surface":surface,"curves":[]}});
        let mut state = json!({"input_of":"hole","faces":["a","b"],
            "face_geometry":[{"face":"a","surface":surface}]});
        assert_eq!(
            resolve(&pick, &state, Some("face")),
            Some(json!({"kind":"face","value":"a"}))
        );
        state["face_geometry"] =
            json!([{"face":"a","surface":surface},{"face":"b","surface":surface}]);
        assert!(resolve(&pick, &state, Some("face")).is_none());
    }
}
