//! Internal joint port. No conversion entry point uses this reader.
use std::collections::{BTreeMap, BTreeSet};

use serde_json::{json, Value};

use crate::ir_read::{Fallback, ReadView, ScopeRead, Source};

mod mates;
mod members;

const MAX_ROWS: usize = 100_000;
const MAX_PATH: usize = 64;
/// Prefix of a connector refusal that leaves this one joint out, with the reason that follows,
/// instead of declining the scope: the joint names a component the design does not place or one
/// of another design.
const LEFT_OUT: &str = "left out: ";
const IDENTITY: [[f64; 4]; 3] = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
];

/// Return the complete ordered legacy-shaped joint rows for one definition.
/// The callback owns legacy scope selection; failed prefixes never escape.
/// This internal rollout reader does not enable design reads in conversion.
#[cfg(test)]
pub fn read(view: &ReadView, definition: &str) -> ScopeRead<Value, String> {
    read_impl(view, definition, false)
}

pub(crate) fn read_for_export(view: &ReadView, definition: &str) -> ScopeRead<Value, String> {
    read_impl(view, definition, true)
}

fn read_impl(view: &ReadView, definition: &str, export: bool) -> ScopeRead<Value, String> {
    let definition_id = definition;
    view.read_design_first(definition, |scope, record| {
        let order = crate::design_history::timeline::scoped::read(view, definition);
        if order.source != Source::Design && order.fallback != Some(Fallback::EmptyDesign) {
            if export {
                return Err("the order of the design's steps can't be read yet".to_owned());
            }
            return Err(format!(
                "joint timeline is incomplete: {:?}",
                order.fallback
            ));
        }
        let features = index(scope.design.rows("features"))?;
        let occurrences = index(scope.model.rows("occurrences"))?;
        let keys = members::Keys::new(view, scope.model.rows("product_definitions"), &occurrences);
        let configurations: Vec<&Value> = scope.design.rows("configurations").iter().collect();
        if let Some(reason) =
            crate::design_history::configuration::overridden(&configurations, record)
        {
            return Err(reason);
        }
        if record.get("active_arrangements").is_some_and(nonempty) {
            return Err("joint scope active_arrangements resolution is not supported yet".into());
        }
        let mut out = Vec::new();
        let mut mates = mates::Mates::default();
        for timeline in order.rows {
            if timeline.positions.iter().any(|position| {
                !matches!(
                    position.rollback,
                    crate::design_history::timeline::scoped::Rollback::Unstated
                        | crate::design_history::timeline::scoped::Rollback::End
                )
            }) {
                return Err("joint timeline rollback resolution is not supported yet".to_owned());
            }
            for id in timeline.members {
                if out.len() >= MAX_ROWS {
                    return Err("too many joint rows".to_owned());
                }
                let before = out.len();
                let feature = features.get(id.as_str()).copied();
                // What a mate leaves free depends on the other mates of its parts.
                if let Some(mate) = feature.filter(|row| export && mates::is_mate(&id, row)) {
                    mates.push(mate, &occurrences, &mut out);
                    continue;
                }
                let read = feature
                    .ok_or_else(|| "a joint feature is absent".to_owned())
                    .and_then(|feature| {
                        feature_rows(
                            &id,
                            feature,
                            definition_id,
                            &occurrences,
                            &keys,
                            export,
                            &mut out,
                        )
                    });
                if let Err(reason) = read {
                    if !export {
                        return Err(reason);
                    }
                    // One joint that can't be read must not take the others with it, and it is
                    // never dropped without a word: the row says why it is left out.
                    out.truncate(before);
                    if let Some(feature) = feature {
                        out.extend(unread_feature(&id, feature, &reason));
                    }
                }
                if out.len() > MAX_ROWS {
                    return Err("too many joint rows".to_owned());
                }
            }
        }
        mates.finish(&occurrences, &mut out);
        if let Some(states) = record.get("occurrences").and_then(Value::as_object) {
            if states.len() > MAX_ROWS {
                return Err("too many occurrence states".to_owned());
            }
            for (id, state) in states {
                if !occurrences.contains_key(id.as_str()) {
                    return Err("an occurrence state names an absent occurrence".to_owned());
                }
                for name in [
                    "configuration",
                    "arrangements",
                    "parameters",
                    "flexible",
                    "placement",
                ] {
                    // The poses already account for these in export. They say nothing about a joint.
                    if !export && state.get(name).is_some_and(nonempty) {
                        return Err(format!("occurrence {name} resolution is not supported yet"));
                    }
                }
                match state.get("grounded") {
                    Some(Value::Bool(true)) if grounded_to_parent(id) => (),
                    Some(Value::Bool(true)) => out.push(json!({"id":format!("{id}:ground"),
                        "suppressed":false,"operands":{"kind":"grounded","value":{
                            "connector":{"frame":IDENTITY,"operand":{"container":{
                                "kind":"occurrence","occurrence":id},"subelements":[]}},
                            "offset_frame":IDENTITY}}})),
                    None | Some(Value::Bool(false)) => (),
                    _ => return Err("occurrence grounding is not stated".to_owned()),
                }
            }
        }
        if out.len() > MAX_ROWS {
            return Err("too many joint rows".to_owned());
        }
        Ok(out)
    })
}

/// Whether an occurrence's grounding holds it where it is in the component it is in, as
/// Fusion's does. [`crate::Assembly::held`] carries that. A joint to the design would say
/// something else: it would hold a nested part back when its component moves.
pub(crate) fn grounded_to_parent(occurrence: &str) -> bool {
    occurrence.starts_with("f3d:")
}

/// The joint rows of one feature. An error says why that feature could not be read.
fn feature_rows(
    id: &str,
    feature: &Value,
    definition_id: &str,
    occurrences: &BTreeMap<&str, &Value>,
    keys: &members::Keys,
    export: bool,
    out: &mut Vec<Value>,
) -> Result<(), String> {
    let definition = field(feature, "definition")?;
    let operation = field(definition, "operation")?;
    let operation_kind = text(operation, "kind")?;
    // Export reads mixed part and assembly timelines. Only these steps can hold parts
    // together; the history projection reads the others and reports their gaps.
    if export && !matches!(operation_kind, "joint" | "place" | "rigid_group") {
        // A suppressed joint that can't be read holds nothing, so nothing is missing. Its
        // stored state is the real one here: a configuration that overrides it never gets
        // this far.
        if operation_kind == "unresolved"
            && feature
                .pointer("/suppressed/value")
                .and_then(Value::as_bool)
                == Some(true)
        {
            return Ok(());
        }
        out.extend(unread_feature(
            id,
            feature,
            "what it holds together can't be read yet",
        ));
        return Ok(());
    }
    if export && operation_kind == "rigid_group" {
        let owner = feature.get("component").and_then(Value::as_str);
        rigid_group(
            id,
            feature,
            owner.unwrap_or(definition_id),
            occurrences,
            keys,
            out,
        )?;
        return Ok(());
    }

    for name in ["unstated", "bindings"] {
        if definition.get(name).is_some_and(nonempty) {
            return Err(if export {
                "part of what it states can't be read yet".to_owned()
            } else {
                format!("joint feature {id} has unread {name}")
            });
        }
    }
    let suppressed = match feature.get("suppressed") {
        Some(value) if value.get("kind").and_then(Value::as_str) == Some("literal") => {
            field(value, "value")?
                .as_bool()
                .ok_or("joint suppression is not a boolean")?
        }
        // An omitted suppression is the export default, as on native timeline placements.
        None if export => false,
        _ => return Err(format!("joint feature {id} suppression is not stated")),
    };
    let operation = field(definition, "operation")?;
    match text(operation, "kind")? {
        "joint" => out.push(project_or_leave_out(
            id,
            feature.get("name"),
            suppressed,
            field(operation, "value")?,
            occurrences,
            export,
        )?),
        "place" => {
            let place = field(operation, "value")?;
            let occurrence = text(place, "occurrence")?;
            if !occurrences.contains_key(occurrence) {
                return Err("a placed occurrence is absent".to_owned());
            }
            // Export uses the neutral occurrence placement, already selected by poses.
            if !export && (place.get("placement").is_some() || place.get("base").is_some()) {
                return Err("bound occurrence placement is not supported yet".to_owned());
            }
            for (number, joint) in list(place, "constraints")?.iter().enumerate() {
                out.push(project_or_leave_out(
                    &format!("{id}:constraint:{number}"),
                    feature.get("name"),
                    suppressed,
                    joint,
                    occurrences,
                    export,
                )?);
            }
        }
        // Other features may contain assembly semantics: never assume silence.
        other => {
            return Err(format!(
                "joint scope operation {other} is not supported yet"
            ))
        }
    }
    Ok(())
}

/// A joint the source states and the assembly can't hold, with the reason it reports.
fn left_out(id: &str, name: Option<&Value>, reason: &str) -> Value {
    json!({"id":id,"name":name,"frame_projection_error":reason})
}

/// One left-out row for each joint a feature that can't be read states. A step that holds no
/// parts together has none.
fn unread_feature(id: &str, feature: &Value, reason: &str) -> Vec<Value> {
    let operation = feature.pointer("/definition/operation");
    let count = |pointer: &str| {
        operation
            .and_then(|operation| operation.pointer(pointer))
            .and_then(Value::as_array)
            .map(Vec::len)
    };
    let holds = match operation
        .and_then(|operation| operation.get("kind"))
        .and_then(Value::as_str)
    {
        Some("joint") => 1,
        // A joint the decoder found and could not build.
        Some("unresolved") => {
            let family = operation
                .and_then(|operation| operation.pointer("/value/family"))
                .and_then(Value::as_str);
            usize::from(matches!(family, Some("joint" | "rigid_group")))
        }
        Some("rigid_group") => {
            count("/value/members").map_or(1, |members| members.saturating_sub(1).max(1))
        }
        Some("place") => count("/value/constraints").unwrap_or(0),
        _ => 0,
    };
    (0..holds.min(MAX_ROWS))
        .map(|number| {
            left_out(
                &format!("{id}:unread:{number}"),
                feature.get("name"),
                reason,
            )
        })
        .collect()
}

/// One left-out row for each joint of a definition whose joints could not be read at all.
pub(crate) fn unread(document: &Value, definition: &str, reason: &str) -> Vec<Value> {
    let arena = |name: &str| {
        document
            .get("design")
            .and_then(|design| design.get(name))
            .and_then(Value::as_array)
            .map_or(&[][..], Vec::as_slice)
    };
    let containers: BTreeMap<&str, &Value> = arena("containers")
        .iter()
        .filter_map(|row| Some((row.pointer("/value/id")?.as_str()?, row)))
        .collect();
    let features: BTreeMap<&str, &Value> = arena("features")
        .iter()
        .filter_map(|row| Some((row.get("id")?.as_str()?, row)))
        .collect();
    let mut open: Vec<&str> = arena("scopes")
        .iter()
        .filter(|scope| scope.get("definition").and_then(Value::as_str) == Some(definition))
        .filter_map(|scope| scope.get("roots").and_then(Value::as_array))
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    let mut seen = BTreeSet::new();
    // Parts the design holds in place are lost with its joints.
    let grounded = format!("a part held in place: {reason}");
    let mut rows: Vec<Value> = arena("scopes")
        .iter()
        .filter(|scope| scope.get("definition").and_then(Value::as_str) == Some(definition))
        .filter_map(|scope| scope.get("occurrences").and_then(Value::as_object))
        .flatten()
        .filter(|(id, state)| {
            state.get("grounded").and_then(Value::as_bool) == Some(true) && !grounded_to_parent(id)
        })
        .take(MAX_ROWS)
        .map(|(id, _)| left_out(&format!("{id}:ground"), None, &grounded))
        .collect();
    while let Some(id) = open.pop() {
        if !seen.insert(id) || seen.len() > MAX_ROWS {
            continue;
        }
        if let Some(feature) = features.get(id) {
            rows.extend(unread_feature(id, feature, reason));
            if rows.len() > MAX_ROWS {
                rows.truncate(MAX_ROWS);
                return rows;
            }
        }
        open.extend(
            containers
                .get(id)
                .and_then(|container| container.pointer("/value/members"))
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|member| member.get("value").and_then(Value::as_str)),
        );
    }
    rows
}

/// Native locators order as-built connectors; the member set may be sorted independently.
/// Without locators, each member is held where its occurrence places it.
/// The group is written as fixed joints from its first connector to each other one,
/// whose two frames are the definition's own frame as each member sees it where it is stored.
/// Such a joint closes only while both members keep their places relative to each other.
fn rigid_group(
    id: &str,
    feature: &Value,
    owner: &str,
    occurrences: &BTreeMap<&str, &Value>,
    keys: &members::Keys,
    out: &mut Vec<Value>,
) -> Result<(), String> {
    let definition = field(feature, "definition")?;
    let members = list(field(field(definition, "operation")?, "value")?, "members")?;
    let suppressed = feature
        .pointer("/suppressed/value")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    // The empty path is the owning definition's origin: its one occurrence, or the document.
    let mut holders = occurrences
        .iter()
        .filter(|(_, row)| row.get("prototype").and_then(Value::as_str) == Some(owner));
    let origin = match (holders.next(), holders.next()) {
        (Some((holder, _)), None) => Some(json!({"kind":"occurrence","occurrence":holder})),
        (None, _) => Some(json!({"kind":"root"})),
        _ => None,
    };
    let mut connectors = Vec::new();
    let mut unread = definition.get("unstated").is_some_and(nonempty);
    let Ordered {
        members: ordered,
        unplaced,
        ambiguous,
    } = rigid_members_in_locator_order(members, definition, owner, occurrences, keys)?;
    for member in ordered {
        let found;
        let (member, stated) = match member {
            RigidMember::Placed(member) => (member, rigid_member_frame(member, definition)?),
            RigidMember::Found(path, frame) => {
                found = path;
                (&found, Some(frame))
            }
            RigidMember::Root(frame) => {
                match origin.as_ref() {
                    Some(origin) => connectors.push(json!({"frame":frame,
                        "operand":{"container":origin,"subelements":[]}})),
                    None => unread = true,
                }
                continue;
            }
        };
        match member_connector(member, origin.as_ref(), occurrences) {
            Some(mut connector) => {
                if let Some(frame) = stated {
                    if let Some(fields) = connector.as_object_mut() {
                        fields.insert("frame".to_owned(), json!(frame));
                    }
                }
                connectors.push(connector);
            }
            None => unread = true,
        }
    }
    if unread {
        out.push(json!({"id":id,"name":feature.get("name"),
            "frame_projection_error":"a rigid group member is not placed by the design"}));
    }
    if out.len().saturating_add(unplaced).saturating_add(ambiguous) > MAX_ROWS {
        return Err("too many joint rows".to_owned());
    }
    out.extend((0..unplaced).map(|number| {
        left_out(
            &format!("{id}:unplaced:{number}"),
            feature.get("name"),
            "the design does not say which part this member of the rigid group is",
        )
    }));
    out.extend((0..ambiguous).map(|number| {
        left_out(
            &format!("{id}:ambiguous:{number}"),
            feature.get("name"),
            "more than one part matches this member of the rigid group, so it isn't held",
        )
    }));
    let Some((first, rest)) = connectors.split_first() else {
        return Ok(());
    };
    if out.len().saturating_add(rest.len()) > MAX_ROWS {
        return Err("too many joint rows".to_owned());
    }
    // Locator-backed groups assign frames to parts already built in place.
    let as_built_group = definition
        .pointer("/operation/value/native_options")
        .and_then(Value::as_object)
        .is_some_and(|options| options.keys().any(|key| key.starts_with("f3d:locator.")));
    for (number, member) in rest.iter().enumerate() {
        out.push(
            json!({"id":format!("{id}:member:{number}"),"name":feature.get("name"),
            "suppressed":suppressed,"as_built_group":as_built_group,"operands":{"kind":"pair","value":{
                "kind":{"kind":"fixed","angle":0.0,"translation_offset":[0.0,0.0,0.0]},
                "frame_sense":"aligned","connectors":[first, member]}}}),
        );
    }
    Ok(())
}

/// One member of a rigid group, in the group's own order.
enum RigidMember<'a> {
    Placed(&'a Value),
    /// A member the design names only by keys, as a member path, with the group's frame in it.
    Found(Value, [[f64; 4]; 3]),
    /// The root of the definition that owns the group, with the group's frame in it.
    Root([[f64; 4]; 3]),
}

/// How a locator names the root component of a design, rather than a part placed in it.
const ROOT_COMPONENT: &str = "00000000-0000-0000-0000-000000000000";

/// A rigid group's members in order, and how many it names that can't be told.
struct Ordered<'a> {
    members: Vec<RigidMember<'a>>,
    /// Locators that name neither a member, a part, nor the owning definition's root.
    unplaced: usize,
    /// Locators that more than one part matches.
    ambiguous: usize,
}

/// Match native locator paths to typed members without treating the sorted set as order.
fn rigid_members_in_locator_order<'a>(
    members: &'a [Value],
    definition: &Value,
    owner: &str,
    occurrences: &BTreeMap<&str, &Value>,
    keys: &members::Keys,
) -> Result<Ordered<'a>, String> {
    let unordered = |unplaced| Ordered {
        members: members.iter().map(RigidMember::Placed).collect(),
        unplaced,
        ambiguous: 0,
    };
    let Some(options) = definition
        .pointer("/operation/value/native_options")
        .and_then(Value::as_object)
    else {
        return Ok(unordered(0));
    };
    if options.len() > MAX_ROWS {
        return Err("too many rigid group options".into());
    }
    let mut locators = BTreeMap::new();
    for (key, option) in options {
        let Some(number) = key.strip_prefix("f3d:locator.") else {
            continue;
        };
        let number = number
            .parse::<usize>()
            .map_err(|_| "a rigid group locator number is not supported yet")?;
        let text = option
            .pointer("/value/value")
            .and_then(Value::as_str)
            .ok_or("a rigid group locator is not text")?;
        let (path, numbers) = text
            .rsplit_once(": ")
            .ok_or("a rigid group locator frame is not stated")?;
        locators.insert(number, (path, numbers));
    }
    // A member that was not resolved and has no locator either is named nowhere else.
    let mut unplaced = options
        .keys()
        .filter_map(|key| key.strip_prefix("f3d:unresolved_member."))
        .filter(|number| {
            number
                .parse::<usize>()
                .ok()
                .is_none_or(|number| !locators.contains_key(&number))
        })
        .count();
    if locators.is_empty() {
        return Ok(unordered(unplaced));
    }
    // The root is an empty path, or named alone, or below the occurrence that places this definition.
    let names_root = |path: &str| {
        let mut steps = path.rsplit('/');
        let last = steps.next();
        path.is_empty()
            || last == Some(ROOT_COMPONENT)
                && match (steps.next(), steps.next()) {
                    (None, _) => true,
                    (Some(holder), None) => occurrences
                        .get(holder)
                        .and_then(|row| row.get("prototype"))
                        .and_then(Value::as_str)
                        .is_some_and(|prototype| prototype == owner),
                    _ => false,
                }
    };
    let mut by_path = Vec::new();
    for member in members {
        let path = member
            .as_array()
            .filter(|path| path.len() <= MAX_PATH)
            .ok_or("a rigid group member path is not supported yet")?;
        let ids = path
            .iter()
            .map(|step| step.pointer("/occurrence/value").and_then(Value::as_str))
            .collect::<Option<Vec<_>>>()
            .ok_or("a rigid group occurrence is not stated")?;
        by_path.push((ids.join("/"), member));
    }
    let mut waiting: BTreeMap<&str, &Value> = by_path
        .iter()
        .map(|(path, member)| (path.as_str(), *member))
        .collect();
    let mut ordered = Vec::new();
    let mut root_held = false;
    let mut ambiguous = 0_usize;
    let mut held = BTreeSet::new();
    // Members found by their keys go last, so the joints the others already have don't change.
    let mut by_keys = Vec::new();
    for (path, numbers) in locators.into_values() {
        if names_root(path) {
            // The same root may be stated by several locators, and as a member with an empty path.
            waiting.remove("");
            if !root_held {
                ordered.push(RigidMember::Root(locator_frame(numbers)?));
                root_held = true;
            }
        } else if let Some(member) = waiting.remove(path) {
            // A member already held through its keys needs no second joint.
            if held.insert(path.to_owned()) {
                ordered.push(RigidMember::Placed(member));
            }
        } else {
            match keys.find(path, owner) {
                members::Found::One(ids) => {
                    let joined = ids.join("/");
                    // A member the group also lists stays where the list has it.
                    if !waiting.contains_key(joined.as_str()) && held.insert(joined) {
                        let steps = ids
                            .iter()
                            .map(|id| json!({"occurrence":{"kind":"occurrence","value":id}}))
                            .collect();
                        by_keys.push(RigidMember::Found(
                            Value::Array(steps),
                            locator_frame(numbers)?,
                        ));
                    }
                }
                members::Found::Several => ambiguous = ambiguous.saturating_add(1),
                members::Found::Nothing => unplaced = unplaced.saturating_add(1),
            }
        }
    }
    // A member without a locator is still held where its occurrence places it.
    ordered.extend(waiting.into_values().map(RigidMember::Placed));
    ordered.extend(by_keys);
    Ok(Ordered {
        members: ordered,
        unplaced,
        ambiguous,
    })
}

/// The connector frame a native locator states, row by row.
fn locator_frame(numbers: &str) -> Result<[[f64; 4]; 3], String> {
    let mut numbers = numbers.split_whitespace();
    let mut frame = IDENTITY;
    for cell in frame.iter_mut().flatten() {
        *cell = numbers
            .next()
            .and_then(|value| value.parse::<f64>().ok())
            .filter(|value| value.is_finite())
            .ok_or("a rigid group connector frame is not finite")?;
    }
    if numbers.next().is_some() {
        return Err("a rigid group connector frame has too many coordinates".into());
    }
    Ok(frame)
}

/// Prefer the explicit as-built connector over a frame inferred from today's pose.
/// These are design operation options supplied by cadmpeg, not native file bytes.
fn rigid_member_frame(member: &Value, definition: &Value) -> Result<Option<[[f64; 4]; 3]>, String> {
    let Some(path) = member.as_array() else {
        return Ok(None);
    };
    let ids: Option<Vec<_>> = path
        .iter()
        .map(|step| step.pointer("/occurrence/value").and_then(Value::as_str))
        .collect();
    let Some(ids) = ids else { return Ok(None) };
    let path = ids.join("/");
    let Some(options) = definition
        .pointer("/operation/value/native_options")
        .and_then(Value::as_object)
    else {
        return Ok(None);
    };
    if options.len() > MAX_ROWS {
        return Err("too many rigid group options".into());
    }
    for (key, option) in options {
        if !key.starts_with("f3d:locator.") {
            continue;
        }
        let Some(text) = option.pointer("/value/value").and_then(Value::as_str) else {
            continue;
        };
        let Some((named, numbers)) = text.rsplit_once(": ") else {
            continue;
        };
        if named != path {
            continue;
        }
        return locator_frame(numbers).map(Some);
    }
    Ok(None)
}

/// One member's side of its group's joints, or `None` when the design does not say where the
/// member is.
fn member_connector(
    member: &Value,
    origin: Option<&Value>,
    occurrences: &BTreeMap<&str, &Value>,
) -> Option<Value> {
    let path = member.as_array().filter(|path| path.len() <= MAX_PATH)?;
    let mut ids = Vec::new();
    let mut placed = IDENTITY;
    for step in path {
        if step.get("configuration").is_some() {
            return None;
        }
        let id = step.pointer("/occurrence/value")?.as_str()?;
        let transform = occurrences.get(id)?.get("transform")?;
        let transform: [[f64; 4]; 3] = serde_json::from_value(transform.clone()).ok()?;
        placed = crate::placement::compose(&placed, &transform);
        ids.push(id);
    }
    let Some((top, below)) = ids.split_first() else {
        return Some(json!({"frame":IDENTITY,
            "operand":{"container":origin?,"subelements":[]}}));
    };
    // The definition frame as seen from the member at its stored placement.
    // Assembly normalization rebases nested frames into the outer container.
    let frame = crate::placement::inverse(&placed);
    Some(
        json!({"frame":frame,"operand":{"container":{"kind":"occurrence",
        "occurrence":top,"occurrence_path":below},"subelements":[]}}),
    )
}

fn nonempty(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Array(rows) => !rows.is_empty(),
        Value::Object(rows) => !rows.is_empty(),
        Value::Bool(value) => *value,
        _ => true,
    }
}
fn field<'a>(value: &'a Value, name: &str) -> Result<&'a Value, String> {
    value
        .get(name)
        .ok_or_else(|| format!("joint {name} is not stated"))
}
fn text<'a>(value: &'a Value, name: &str) -> Result<&'a str, String> {
    field(value, name)?
        .as_str()
        .ok_or_else(|| format!("joint {name} is not text"))
}
fn list<'a>(value: &'a Value, name: &str) -> Result<&'a [Value], String> {
    let rows = field(value, name)?
        .as_array()
        .ok_or_else(|| format!("joint {name} is not a list"))?;
    if rows.len() > MAX_ROWS {
        return Err(format!("too many joint {name}"));
    }
    Ok(rows)
}
fn index(rows: &[Value]) -> Result<BTreeMap<&str, &Value>, String> {
    if rows.len() > MAX_ROWS {
        return Err("too many joint input records".to_owned());
    }
    let mut index = BTreeMap::new();
    for row in rows {
        let id = text(row, "id")?;
        if index.insert(id, row).is_some() {
            return Err(format!("joint input id {id} is repeated"));
        }
    }
    Ok(index)
}
fn literal(value: &Value) -> Result<f64, String> {
    if text(value, "kind")? != "literal" {
        return Err("joint parameter binding is not supported yet".to_owned());
    }
    field(value, "value")?
        .as_f64()
        .filter(|n| n.is_finite())
        .ok_or_else(|| "joint value is not finite".to_owned())
}
fn optional_number(value: &Value, name: &str) -> Result<f64, String> {
    value.get(name).map_or(Ok(0.0), literal)
}

/// [`project`], except that a joint the design cannot place is kept as a row that states why,
/// which the assembly leaves out alone.
fn project_or_leave_out(
    id: &str,
    name: Option<&Value>,
    suppressed: bool,
    joint: &Value,
    occurrences: &BTreeMap<&str, &Value>,
    export: bool,
) -> Result<Value, String> {
    match project(id, name, suppressed, joint, occurrences, export) {
        Err(reason) if export || reason.starts_with(LEFT_OUT) => Ok(json!({"id":id,"name":name,
            "suppressed":suppressed,
            "frame_projection_error":reason.trim_start_matches(LEFT_OUT)})),
        other => other,
    }
}

fn project(
    id: &str,
    name: Option<&Value>,
    suppressed: bool,
    joint: &Value,
    occurrences: &BTreeMap<&str, &Value>,
    export: bool,
) -> Result<Value, String> {
    if export {
        return export_joint(id, name, suppressed, joint, occurrences);
    }
    for key in ["native_options", "source_settings"] {
        if joint.get(key).is_some_and(nonempty) {
            return Err(format!("joint {key} are not supported yet"));
        }
    }
    let connectors = list(joint, "connectors")?;
    let [a, b] = connectors else {
        return Err("joint needs exactly two connectors".to_owned());
    };
    let connectors = [connector(a, occurrences)?, connector(b, occurrences)?];
    let kind = field(joint, "kind")?;
    if text(kind, "kind")? != "motion" {
        return Err("joint relation is not supported yet".to_owned());
    }
    let motion = field(kind, "value")?;
    if motion.get("axes").is_some() {
        return Err("separate joint motion axes are not supported yet".to_owned());
    }
    if !list(motion, "drives")?.is_empty() {
        return Err("joint drives are not supported yet".to_owned());
    }
    let freedom = field(motion, "motion")?;
    let family = match text(freedom, "kind")? {
        "rigid" => "fixed",
        "ball" => "ball",
        "revolute" | "slider" | "cylindrical" | "planar" => {
            if text(field(freedom, "value")?, "axis")? != "z" {
                return Err("joint motion axis is not supported yet".to_owned());
            }
            text(freedom, "kind")?
        }
        _ => return Err("joint motion is not supported yet".to_owned()),
    };
    let offset = field(motion, "offset")?;
    let angle = optional_number(offset, "angle")?;
    let x = optional_number(offset, "x")?;
    let y = optional_number(offset, "y")?;
    let z = optional_number(offset, "z")?;
    if (family == "revolute" && [x, y, z].iter().any(|n| *n != 0.0))
        || (family == "slider" && angle != 0.0)
    {
        return Err("joint offset cannot be represented completely yet".to_owned());
    }
    let translation_z = if family == "slider" { 0.0 } else { z };
    let mut legacy_kind = json!({"kind":family,"angle":angle,
        "distance":z,"translation_offset":[x,y,translation_z]});
    let limits = list(motion, "limits")?;
    if !limits.is_empty() {
        let [limit] = limits else {
            return Err("several joint limits are not supported yet".to_owned());
        };
        if family != "revolute"
            || text(limit, "kind")? != "rotation"
            || text(limit, "axis")? != "z"
            || limit.get("rest").is_some()
        {
            return Err("joint limits are not supported yet".to_owned());
        }
        let bounds = field(limit, "limits")?;
        // The design counts a turn from where the frames coincide. The angle offset becomes
        // part of a frame here, so the joint turns from that offset.
        let turned = |bound: &Value| literal(bound).map(|bound| bound - angle);
        let minimum = bounds.get("min").map(turned).transpose()?;
        let maximum = bounds.get("max").map(turned).transpose()?;
        if minimum.zip(maximum).is_some_and(|(min, max)| min > max) {
            return Err("joint limits are reversed".to_owned());
        }
        legacy_kind
            .as_object_mut()
            .ok_or("joint kind is not an object")?
            .insert(
                "angular_limits".to_owned(),
                json!({"kind": match (minimum, maximum) {
                    (Some(_), Some(_)) => "range",
                    (Some(_), None) => "minimum",
                    (None, Some(_)) => "maximum",
                    (None, None) => return Err("joint limit has no bounds".to_owned()),
                }, "minimum":minimum,"maximum":maximum}),
            );
    }
    let alignment = match joint
        .get("alignment")
        .and_then(|v| v.get("kind"))
        .and_then(Value::as_str)
    {
        Some("aligned") => "aligned",
        Some("opposed") => "opposed",
        _ => return Err("joint alignment is not stated completely".to_owned()),
    };
    Ok(
        json!({"id":id,"name":name,"suppressed":suppressed,"operands":{"kind":"pair",
        "value":{"connectors":connectors,"kind":legacy_kind,"frame_sense":alignment}}}),
    )
}

fn connector(value: &Value, occurrences: &BTreeMap<&str, &Value>) -> Result<Value, String> {
    connector_impl(value, occurrences, false)
}

fn connector_impl(
    value: &Value,
    occurrences: &BTreeMap<&str, &Value>,
    export: bool,
) -> Result<Value, String> {
    if text(value, "kind")? != "frame" {
        return Err("joint connector kind is not supported yet".to_owned());
    }
    // Internally tagged Construction: fields live beside `kind`, not in `value`.
    if !export && value.get("after").is_some_and(nonempty) {
        return Err("joint connector evaluation dependencies are not supported yet".to_owned());
    }
    let resolved = field(value, "resolved")?;
    let mut matrix = [[0.0; 4]; 3];
    for (column, name) in ["x_axis", "y_axis", "z_axis", "origin"].iter().enumerate() {
        let vector = field(resolved, name)?;
        for (row, coordinate) in matrix.iter_mut().zip(["x", "y", "z"]) {
            let number = field(vector, coordinate)?
                .as_f64()
                .filter(|n| n.is_finite())
                .ok_or("joint frame is not finite")?;
            *row.get_mut(column).ok_or("joint frame column is absent")? = number;
        }
    }
    if export && value.get("after").is_some_and(nonempty) {
        let reason = "the joint connector's extra frame steps are not supported yet";
        let [step] = list(value, "after").map_err(|_| reason)? else {
            return Err(reason.into());
        };
        if step.get("kind").and_then(Value::as_str) != Some("fixed") {
            return Err(reason.into());
        }
        let fixed: [[f64; 4]; 3] =
            serde_json::from_value(field(step, "value")?.clone()).map_err(|_| reason)?;
        if !fixed.iter().zip(&matrix).all(|(a, b)| {
            a.iter().zip(b).enumerate().all(|(column, (a, b))| {
                a.is_finite() && (a - b).abs() <= if column == 3 { 1e-6 } else { 1e-9 }
            })
        }) {
            return Err("the joint connector's extra frame differs from its resolved frame".into());
        }
        // This is the same frame stated twice, not an additional transformation.
    }
    if value.get("resolved_in").is_some_and(nonempty) {
        return Err("configured joint frames are not supported yet".to_owned());
    }
    let inputs = list(value, "inputs")?;
    let [input] = inputs else {
        return Err("joint connector ownership is not stated completely".to_owned());
    };
    let reference = field(input, "reference")?;
    if text(reference, "kind")? != "picks" {
        return Err("nested joint constructions are not supported yet".to_owned());
    }
    let selection = field(reference, "value")?;
    if selection.pointer("/at/kind").and_then(Value::as_str) != Some("current") {
        return Err("joint connector requires a stored state not supported yet".to_owned());
    }
    let picks = field(selection, "picks")?;
    if text(picks, "kind")? != "named" {
        return Err("joint connector picks are unread".to_owned());
    }
    let [pick] = list(picks, "value")? else {
        return Err("joint connector has several picks".to_owned());
    };
    // An unqualified pick is in the owning definition: its frame is a root frame.
    let Some(context) = pick.get("context") else {
        return Ok(
            json!({"frame":matrix,"operand":{"container":{"kind":"root"},
            "subelements":[]}}),
        );
    };
    match text(context, "kind")? {
        "occurrence" => {}
        // Both sides can be parts of this design: the path starts at the assembly they are in.
        "in_context" => {
            return Err(format!(
                "{LEFT_OUT}its parts are named by way of the assembly they are in, which can't be read yet"
            ))
        }
        _ => return Err(format!("{LEFT_OUT}it joins a component of another design")),
    }
    let path = list(context, "value")?;
    if path.is_empty() {
        return Ok(json!({"frame": matrix, "operand": {
            "container": {"kind": "root"}, "subelements": []}}));
    }
    if path.len() > MAX_PATH {
        return Err("joint occurrence path exceeds its bounds".to_owned());
    }
    let mut ids = Vec::new();
    let mut seen = BTreeSet::new();
    // The source's own keys for the occurrences below the last one the document holds: the
    // assembly looks each of them up among the placements.
    let mut keys = Vec::new();
    for step in path {
        if step.get("configuration").is_some() {
            return Err("joint path configuration is not supported yet".to_owned());
        }
        let occurrence = field(step, "occurrence")?;
        if text(occurrence, "kind")? != "occurrence" {
            match native_key(occurrence) {
                Some(key) if export && !ids.is_empty() => {
                    keys.push(key);
                    continue;
                }
                _ => return Err(format!("{LEFT_OUT}it joins a component of another design")),
            }
        }
        if !keys.is_empty() {
            return Err(format!("{LEFT_OUT}it joins a component of another design"));
        }
        let id = text(occurrence, "value")?;
        if !export && !occurrences.contains_key(id) {
            return Err(format!(
                "{LEFT_OUT}it joins a component the design does not place"
            ));
        }
        if !seen.insert(id) {
            return Err("joint path is cyclic".to_owned());
        }
        ids.push(id);
    }
    if !export && ids.len() > 1 {
        return Err("nested joint connector frame composition is not supported yet".to_owned());
    }
    let mut connector = json!({"frame":matrix,"operand":{"container":{"kind":"occurrence",
        "occurrence":ids.first().ok_or("joint path is empty")?,
        "occurrence_path":ids.iter().skip(1).collect::<Vec<_>>()},"subelements":[]}});
    if !keys.is_empty() {
        if let Some(operand) = connector.get_mut("operand").and_then(Value::as_object_mut) {
            operand.insert("native_keys".to_owned(), json!(keys));
        }
    }
    Ok(connector)
}

/// The key a Fusion path step states for an occurrence the design doesn't hold.
fn native_key(occurrence: &Value) -> Option<&str> {
    let name = occurrence.get("value")?;
    if name.get("codec")?.as_str()? != "f3d" || name.pointer("/value/kind")?.as_str()? != "text" {
        return None;
    }
    name.pointer("/value/value")?.as_str()
}

#[cfg(test)]
pub(crate) mod tests;

// Export keeps relation families and independent bounds which the assembly
// solver's deliberately narrower rollout reader cannot consume.
fn export_joint(
    id: &str,
    name: Option<&Value>,
    suppressed: bool,
    joint: &Value,
    occurrences: &BTreeMap<&str, &Value>,
) -> Result<Value, String> {
    let native = joint.get("native_options").and_then(Value::as_object);
    let mut native_range = false;
    // The range of one freedom of several, which no other limit of the joint stands for.
    let mut freedom_range = false;
    let mut rest = false;
    let mut driven = false;
    if let Some(options) = native {
        for key in options.keys() {
            match fusion_option(key) {
                None if key == "dutchman:legacy_tangent_contact" => {}
                Some((_, "joint_mode")) => {}
                Some((_, "rest_value" | "rest_flag")) => rest = true,
                Some((
                    of_freedom,
                    "limit_first_flag"
                    | "limit_second_flag"
                    | "limit_minimum"
                    | "limit_maximum"
                    | "zero_lane_limit_minimum"
                    | "zero_lane_limit_maximum"
                    | "scope_limit_minimum"
                    | "scope_limit_maximum",
                )) => {
                    native_range = true;
                    freedom_range |= of_freedom;
                }
                Some((true, "driven_value")) => driven = true,
                _ => return Err("part of the joint's native settings can't be read yet".into()),
            }
        }
    }
    let [a, b] = list(joint, "connectors")? else {
        return Err("joint needs exactly two connectors".into());
    };
    let connectors = [
        connector_impl(a, occurrences, true)?,
        connector_impl(b, occurrences, true)?,
    ];
    let kind = field(joint, "kind")?;
    let family = text(kind, "kind")?;
    let value = kind.get("value");
    let empty = json!({});
    let value = value.unwrap_or(&empty);
    let mut legacy = json!({"kind": family});
    let mut bounds = Vec::new();
    match family {
        "motion" => {
            if value.get("axes").is_some() || !list(value, "drives")?.is_empty() {
                return Err("joint axes or drives are not supported yet".into());
            }
            let motion = field(value, "motion")?;
            let motion_kind = text(motion, "kind")?;
            if !matches!(motion_kind, "rigid" | "ball")
                && motion.pointer("/value/axis").and_then(Value::as_str) != Some("z")
            {
                return Err("joint motion axis is not supported yet".into());
            }
            let family = if motion_kind == "rigid" {
                "fixed"
            } else {
                motion_kind
            };
            let offset = field(value, "offset")?;
            let x = optional_number(offset, "x")?;
            let y = optional_number(offset, "y")?;
            let z = optional_number(offset, "z")?;
            legacy = json!({"kind":family,"angle":optional_number(offset,"angle")?,
                "distance":if matches!(family,"slider"|"cylindrical") {z} else {0.0},
                "translation_offset":[x,y,if matches!(family,"slider"|"cylindrical") {0.0} else {z}]});
            for limit in list(value, "limits")? {
                // A rest position is where the joint returns to, not how far it can move, so the
                // joint is written with its limits and without it.
                if text(limit, "axis")? != "z" {
                    return Err("joint limit axis is not supported yet".into());
                }
                let key = match text(limit, "kind")? {
                    "rotation" => "angular_limits",
                    "translation" => "linear_limits",
                    _ => return Err("joint limit kind is not supported yet".into()),
                };
                let resting = limit.get("rest").is_some();
                rest |= resting;
                match limit.get("limits") {
                    // The design counts a turn from where the frames coincide. The angle offset
                    // becomes part of a frame here, so the joint turns from that offset.
                    Some(range) => bounds.push((
                        key,
                        range,
                        if key == "angular_limits" {
                            optional_number(offset, "angle")?
                        } else {
                            0.0
                        },
                    )),
                    // Only a rest position: the joint moves freely.
                    None if resting => {}
                    None => return Err("joint limits is not stated".into()),
                }
            }
        }
        "distance" | "angle" => {
            *slot(&mut legacy, family)? = json!(optional_number(value, family)?);
            if let Some(range) = value.get("limits") {
                bounds.push((
                    if family == "distance" {
                        "linear_limits"
                    } else {
                        "angular_limits"
                    },
                    range,
                    0.0,
                ));
            }
        }
        "concentric" => *slot(&mut legacy, "kind")? = json!("axis_coincidence"),
        "coincident" => *slot(&mut legacy, "kind")? = json!("plane_coincidence"),
        "insert" => *slot(&mut legacy, "offset")? = json!(optional_number(value, "offset")?),
        "coupling" => {
            let coupling = text(field(value, "coupling")?, "kind")?;
            *slot(&mut legacy, "kind")? = json!(if coupling == "gear" {
                "gears"
            } else {
                coupling
            });
        }
        "native" => {
            if value.as_str() == Some("tangent") {
                *slot(&mut legacy, "kind")? = json!("tangent");
            } else {
                *slot(&mut legacy, "name")? = value.clone();
            }
        }
        "point_on_axis" => {
            *slot(&mut legacy, "distance")? = json!(optional_number(value, "distance")?)
        }
        "parallel" | "perpendicular" | "tangent" => {}
        _ => return Err("joint relation is not supported yet".into()),
    }
    if family == "coupling" {
        if let Some(parameters) = value.pointer("/coupling/value") {
            for key in ["ratio", "pitch", "pitch_radius"] {
                if let Some(number) = parameters.get(key) {
                    *slot(&mut legacy, key)? = json!(literal(number)?);
                }
            }
        }
    }
    if let Some(contact) = native.and_then(|options| options.get("dutchman:legacy_tangent_contact"))
    {
        *slot(&mut legacy, "contact")? = field(field(contact, "value")?, "value")?.clone();
    }
    // A joint that is written, but not with everything the file states about it.
    let mut written_notes = Vec::new();
    if legacy.get("kind").and_then(Value::as_str) != Some("fixed") {
        if freedom_range || native_range && bounds.is_empty() {
            written_notes.push(
                "it is written, but its limits are not carried over, so it can move further than in the original",
            );
        } else if native_range {
            written_notes.push(
                "it is written, but the file states a second range for its limits, which is not used",
            );
        }
        if rest {
            written_notes.push("it is written, but its rest position is not carried over");
        }
        if driven {
            written_notes.push(
                "it is written, but the expression that sets its position is not carried over, so it can move",
            );
        }
    }
    for (key, range, from) in bounds {
        let mut out = json!({});
        for (design, legacy) in [("min", "minimum"), ("max", "maximum")] {
            if let Some(number) = range.get(design) {
                *slot(&mut out, legacy)? = json!(literal(number)? - from);
            }
        }
        *slot(&mut legacy, key)? = out;
    }
    if let Some(settings) = joint.get("source_settings").and_then(Value::as_object) {
        for (key, value) in settings {
            // A rest position the design has switched off does nothing.
            if matches!(fusion_option(key), Some((_, "rest_value_disabled"))) {
                continue;
            }
            let Some(suffix) = key.strip_prefix("dutchman:") else {
                return Err("joint source_settings are not supported yet".into());
            };
            let Some((range, bound)) = suffix.rsplit_once('_') else {
                return Err("joint source setting is not supported yet".into());
            };
            if !matches!(range, "angular_limits" | "linear_limits")
                || !matches!(bound, "minimum" | "maximum")
            {
                return Err("joint source setting is not supported yet".into());
            }
            if legacy.get(range).is_none() {
                *slot(&mut legacy, range)? = json!({});
            }
            *slot(slot(&mut legacy, range)?, bound)? = json!(literal(field(value, "value")?)?);
        }
    }
    let alignment = joint
        .pointer("/alignment/kind")
        .and_then(Value::as_str)
        .unwrap_or("opposed");
    if family == "insert" {
        *slot(&mut legacy, "sense")? = json!(alignment);
    }
    let limited = ["angular_limits", "linear_limits"]
        .iter()
        .any(|range| legacy.get(range).is_some());
    let mut row = json!({"id":id,"name":name,"suppressed":suppressed,"operands":{"kind":"pair",
        "value":{"connectors":connectors,"kind":legacy,"frame_sense":alignment}}});
    if family == "motion"
        && !matches!(
            joint.pointer("/alignment/kind").and_then(Value::as_str),
            Some("aligned" | "opposed")
        )
    {
        let offset = ["x", "y", "z", "angle"].iter().any(|name| {
            value
                .get("offset")
                .and_then(|offset| optional_number(offset, name).ok())
                .is_some_and(|number| number != 0.0)
        });
        // The offset and the limits hold only for this sense, so the frames meet in it too.
        if offset || limited {
            let what = if offset { "offset" } else { "limits" };
            let sense = unstated_sense(joint, occurrences)
                .ok_or_else(|| format!("the direction of its {what} can't be read yet"))?;
            *slot(slot(slot(&mut row, "operands")?, "value")?, "frame_sense")? = json!(sense);
        }
    }
    if !written_notes.is_empty() {
        *slot(&mut row, "written_notes")? = json!(written_notes);
    }
    Ok(row)
}

/// The frame sense for which cadmpeg states the offset and the limits of a joint that states no
/// sense: the one its placed parts show, else `aligned` (its losses
/// `assembly.joint-offset-assumed` and `assembly.joint-limits-assumed`).
///
/// `None` when the joint or a placement isn't in cadmpeg's own form. A guess here could put a
/// part on the wrong side of the joint without a word, so the joint is left out with a reason.
fn unstated_sense(joint: &Value, occurrences: &BTreeMap<&str, &Value>) -> Option<&'static str> {
    let joint: cadmpeg_ir::design::ops::shared::Joint =
        serde_json::from_value(joint.clone()).ok()?;
    let unread = std::cell::Cell::new(false);
    let opposed = joint.opposed(|id| {
        // An occurrence that is absent or has no placement shows no sense, as in cadmpeg.
        let transform = occurrences.get(id.as_str())?.get("transform")?;
        let transform = serde_json::from_value(transform.clone()).ok();
        unread.set(unread.get() || transform.is_none());
        transform
    });
    (!unread.get()).then_some(if opposed == Some(true) {
        "opposed"
    } else {
        "aligned"
    })
}

/// The name of a Fusion joint option, and whether it is about one freedom of several: cadmpeg
/// names the options of a joint `f3d:NAME`, and those of its freedom N `f3d:freedom_N_NAME`.
fn fusion_option(key: &str) -> Option<(bool, &str)> {
    let name = key.strip_prefix("f3d:")?;
    let freedom = name
        .strip_prefix("freedom_")
        .and_then(|rest| rest.split_once('_'))
        .filter(|(code, _)| !code.is_empty() && code.bytes().all(|byte| byte.is_ascii_digit()));
    Some(freedom.map_or((false, name), |(_, name)| (true, name)))
}

/// The value under `key` in a JSON object, inserted as null when absent.
fn slot<'a>(value: &'a mut Value, key: &str) -> Result<&'a mut Value, String> {
    value
        .as_object_mut()
        .map(|object| object.entry(key.to_owned()).or_insert(Value::Null))
        .ok_or_else(|| "joint record is not an object".to_owned())
}
