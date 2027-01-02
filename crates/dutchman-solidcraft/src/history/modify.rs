//! Body mirror, boolean, split and removal operations.
//!
//! They act on whole bodies named by earlier mapped features, never on faces of the final
//! body, which a later feature may already have removed or moved. A generated body selection
//! names a body by the feature that made it; a selection in the feature's own input state
//! names the one body that state holds. A generated result can also resolve through its
//! producer's single named output, or captured result identities with unique earlier mapped
//! names. In a state of several bodies, a body is named by the one earlier step that made it.
//! Native selections and ambiguous or unproven identities are refused.

use serde_json::{json, Value};

use super::sketch::{cross, dot, unit, v3};
use super::{name, Context};

/// Only resolved operands have identities in the model's arenas: plain body lists, resolved
/// bodies with one native expression, and resolved rows that each keep their native member.
fn members(selection: &Value) -> Result<Vec<&Value>, String> {
    let value = selection.get("value");
    let rows = match selection.get("kind").and_then(Value::as_str) {
        Some("bodies") => value
            .and_then(Value::as_array)
            .map(|rows| rows.iter().collect()),
        Some("resolved") => value
            .and_then(|v| v.get("bodies"))
            .and_then(Value::as_array)
            .map(|rows| rows.iter().collect()),
        Some("resolved_set") => value
            .and_then(|v| v.get("members"))
            .and_then(Value::as_array)
            .and_then(|rows| rows.iter().map(|row| row.get("body")).collect()),
        found => return Err(super::unsupported_selection("body", found)),
    };
    rows.ok_or_else(|| "its bodies are not resolved".to_owned())
}

pub(super) fn body_names(
    source: &Value,
    selection: &Value,
    ctx: &Context,
) -> Result<Vec<String>, String> {
    Ok(bodies(source, selection, ctx)?
        .into_iter()
        .map(|(_, name)| name)
        .collect())
}

/// The bodies a selection names, each as (CADIR body id when the final model keeps it, name).
fn bodies(
    source: &Value,
    selection: &Value,
    ctx: &Context,
) -> Result<Vec<(Option<String>, String)>, String> {
    match selection.get("kind").and_then(Value::as_str) {
        Some("generated") => return generated_names(source, selection, ctx),
        Some("historical") => return input_state_body(source, selection, ctx),
        _ => {}
    }
    let mut names = Vec::new();
    for value in members(selection)? {
        let id = value.as_str().ok_or("its body reference is malformed")?;
        let name = ctx
            .body_at(id, source)
            .ok_or(if ctx.removed_bodies.contains(id) {
                "it selects a body that an earlier step removed"
            } else {
                "it selects a body that an earlier feature has not named"
            })?
            .map_err(super::Unsure::selected)?;
        names.push((Some(id.to_owned()), name.to_owned()));
    }
    if names.is_empty() {
        return Err("it selects no bodies".to_owned());
    }
    Ok(names)
}

/// Captured identities resolve only through a stored result and a unique earlier name.
fn captured_names(
    selection: &Value,
    ctx: &Context,
) -> Result<Vec<(Option<String>, String)>, String> {
    let bodies = selection
        .pointer("/value/bodies")
        .and_then(Value::as_array)
        .ok_or("its generated bodies are missing")?;
    let mut names: Vec<(Option<String>, String)> = Vec::new();
    for body in bodies {
        let feature = body
            .get("feature")
            .and_then(Value::as_str)
            .filter(|id| ctx.feature_names.contains_key(*id))
            .ok_or("its body creator is missing")?;
        let local = body
            .get("local_id")
            .and_then(Value::as_str)
            .ok_or("its body result identity is missing")?;
        let owner = ctx
            .row("features", feature)
            .ok_or("its body creator is missing")?;
        let known = super::reference::body_bindings(owner)?
            .is_some_and(|bindings| bindings.iter().any(|(id, _)| id == local));
        // The Onshape reader states the bodies each feature's stored rollback transition made.
        let proven = ctx.arena("feature_result_topologies").iter().any(|state| {
            state.get("output_of").and_then(Value::as_str) == Some(feature)
                && state
                    .get("members")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .any(|member| {
                        member.get("kind").and_then(Value::as_str) == Some("body")
                            && member.get("id").and_then(Value::as_str) == Some(local)
                    })
        });
        if !known || !proven {
            return Err("its generated body is not a captured earlier feature result".into());
        }
        const NONE: &str = "its generated body has no unique earlier name";
        const SHARED: &str = "its generated body name is not unique";
        if ctx
            .named_bodies
            .iter()
            .filter(|(id, _)| id == local)
            .count()
            > 1
        {
            return Err(NONE.into());
        }
        // The identity means what it meant where its producer's result lists it.
        let name = match ctx.body_at(local, owner).ok_or(NONE)? {
            Ok(name) => name.to_owned(),
            Err(super::Unsure::Name) => return Err(SHARED.into()),
            Err(unsure @ super::Unsure::Body) => return Err(unsure.selected().into()),
        };
        if names.iter().any(|(_, known)| *known == name) {
            return Err(SHARED.into());
        }
        names.push((Some(local.to_owned()), name));
    }
    if names.is_empty() {
        return Err("it selects no generated bodies".into());
    }
    Ok(names)
}

/// Bodies named by their producer, its sole output, or proven captured result identities.
/// Results absent from the final model can use producer names without a CADIR body id.
fn generated_names(
    source: &Value,
    selection: &Value,
    ctx: &Context,
) -> Result<Vec<(Option<String>, String)>, String> {
    let refs = selection
        .pointer("/value/bodies")
        .and_then(Value::as_array)
        .filter(|refs| !refs.is_empty())
        .ok_or("its generated body selection is malformed")?;
    let mut names: Vec<(Option<String>, String)> = Vec::new();
    for body in refs {
        let (Some(feature), Some(local)) = (
            body.get("feature").and_then(Value::as_str),
            body.get("local_id").and_then(Value::as_str),
        ) else {
            return Err("its generated body reference is malformed".to_owned());
        };
        if ctx.unnamed_mirror_copies.iter().any(|id| id == feature) {
            return Err(
                "it selects a mirrored copy, and naming that copy needs SolidCraft 0.69 or newer"
                    .to_owned(),
            );
        }
        // A decoded input identity can alias an already named final body.
        // Legacy whole-body naming needs no scoped-body feature, but still
        // requires the sole-result proof below and a globally unique name.
        let named_alias = source
            .get("id")
            .and_then(Value::as_str)
            .is_some_and(|id| id.starts_with("onshape:"))
            && ctx
                .row("features", feature)
                .and_then(|producer| Some((producer, producer.get("outputs")?)))
                .and_then(|(producer, outputs)| Some((producer, outputs.as_array()?)))
                .is_some_and(|(producer, outputs)| {
                    matches!(outputs.as_slice(), [output] if output.as_str().is_some_and(|id| {
                        matches!(ctx.body_at(id, producer), Some(Ok(_)))
                    }))
                });
        let resolved = if let Some((_, name)) = ctx
            .generated_bodies
            .iter()
            .find(|((known, id), _)| known == feature && id == local)
        {
            (None, name.clone())
        } else if ctx
            .row("features", feature)
            .map(super::reference::body_bindings)
            .transpose()?
            .flatten()
            .is_some()
        {
            let selected = json!({"kind": "generated", "value": {"bodies": [body]}});
            captured_names(&selected, ctx)?
                .into_iter()
                .next()
                .ok_or("it selects no generated bodies")?
        } else if crate::VersionGate::ScopedBodies.supported(ctx.target_version) {
            sole_output_body(source, body, ctx)?
        } else {
            if !named_alias {
                return Err(
                    "it selects a body made by an earlier feature that did not name it".to_owned(),
                );
            }
            sole_output_body(source, body, ctx)?
        };
        if names.iter().any(|(_, known)| known == &resolved.1) {
            return Err("it selects one body twice".to_owned());
        }
        names.push(resolved);
    }
    Ok(names)
}

/// The body of a selection in the feature's own input state, when that state holds exactly
/// one body and the history so far has named exactly one: the two are then the same body.
/// A captured import can register final and historical ids under the same body name;
/// these aliases describe one live SolidCraft body, not two input candidates.
/// In a state with several bodies, a history slot or the one step that made a body names it.
pub(super) fn input_state_body(
    source: &Value,
    selection: &Value,
    ctx: &Context,
) -> Result<Vec<(Option<String>, String)>, String> {
    const UNSUPPORTED: &str = "a body from an earlier history state is not supported yet \
        when that state holds several bodies";
    let state = selection
        .pointer("/value/state")
        .and_then(Value::as_str)
        .and_then(|id| ctx.row("feature_input_topologies", id))
        .ok_or("its input body state is missing")?;
    let own = source.get("id").and_then(Value::as_str);
    if own.is_none() || state.get("input_of").and_then(Value::as_str) != own {
        return Err("its input body state belongs to another feature".to_owned());
    }
    let held_bodies = state
        .get("bodies")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default();
    // Exact live identities need no inferred correspondence between stored slots.
    if let Some(selected) = selection.pointer("/value/bodies").and_then(Value::as_array) {
        let direct = json!({"kind":"bodies","value":selected});
        if !selected.is_empty() && selected.iter().all(|body| held_bodies.contains(body)) {
            if let Ok(named) = bodies(source, &direct, ctx) {
                return Ok(named);
            }
            if let Some(named) = held_bodies_by_id(source, selected, ctx) {
                return Ok(named);
            }
        }
    }
    if held_bodies.len() > 1 {
        return slot_bodies(source, held_bodies, selection, ctx)
            .or_else(|| made_bodies(source, held_bodies, selection, ctx))
            .ok_or_else(|| match made_together(source, selection, ctx) {
                Some(which) => format!("{UNSUPPORTED}: {which}"),
                None => UNSUPPORTED.to_owned(),
            });
    }
    let [held] = held_bodies else {
        return Err(UNSUPPORTED.to_owned());
    };
    let [selected] = selection
        .pointer("/value/bodies")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default()
    else {
        return Err(UNSUPPORTED.to_owned());
    };
    if selected != held {
        return Err("it selects a body its input state does not hold".to_owned());
    }
    if ctx.unnamed() {
        return Err(
            "its one input body cannot be matched to a named body: an earlier feature made a body the history could not name"
                .to_owned(),
        );
    }
    let mut seen = std::collections::BTreeSet::new();
    let mut live = ctx
        .named_bodies
        .iter()
        .map(|(id, name)| (Some(id.clone()), name.clone()))
        .chain(
            ctx.generated_bodies
                .iter()
                .map(|(_, name)| (None, name.clone())),
        )
        .filter(|(_, name)| seen.insert(name.clone()));
    match (live.next(), live.next()) {
        (Some(body), None) => Ok(vec![body]),
        _ => Err("its one input body is not the one body an earlier feature named".to_owned()),
    }
}

/// The selected bodies of a several-body input state, each named by the one earlier step that
/// made it. Other bodies in the state don't matter: the step's own stored result lists the
/// picked body by the same id. `None` when a body has no such step, or more than one.
pub(super) fn made_bodies(
    source: &Value,
    held: &[Value],
    selection: &Value,
    ctx: &Context,
) -> Option<Vec<(Option<String>, String)>> {
    let selected = selection
        .pointer("/value/bodies")?
        .as_array()
        .filter(|bodies| !bodies.is_empty() && bodies.len() <= 256)?;
    let mut found: Vec<(Option<String>, String)> = Vec::new();
    for body in selected {
        if !held.contains(body) {
            return None;
        }
        let id = body.as_str()?;
        // The first of two bodies can have no name, which leaves only the second's here.
        if ctx.either_of_two(id, source) {
            return None;
        }
        let names: std::collections::BTreeSet<_> = ctx
            .generated_bodies
            .iter()
            .filter(|((_, local), _)| local == id)
            .map(|(_, name)| name)
            .collect();
        let named = match (names.len(), names.first()) {
            // A body with a name of its own was refused above because that name is shared.
            _ if ctx.named_bodies.iter().any(|(known, _)| known == id) => return None,
            (1, Some(name)) if !ctx.named_bodies.iter().any(|(_, known)| known == *name) => {
                (None, (*name).clone())
            }
            (0, _) => {
                let made = json!({"kind": "generated", "value": {"bodies": [
                    {"feature": maker(source, id, ctx)?, "local_id": id}]}});
                generated_names(source, &made, ctx)
                    .ok()?
                    .into_iter()
                    .next()?
            }
            _ => return None,
        };
        if found.iter().any(|(_, name)| name == &named.1) {
            return None;
        }
        found.push(named);
    }
    Some(found)
}

/// Whether every selected body of the feature's own input state is a copy that an earlier pattern
/// made. SolidCraft names those copies itself, so nothing here can list them. Never for an
/// Onshape feature, whose target is refused.
pub(super) fn picks_a_pattern_copy(source: &Value, selection: &Value, ctx: &Context) -> bool {
    let field = |row: &Value, key: &str| row.get(key).and_then(Value::as_str).map(str::to_owned);
    let own = field(source, "id");
    let state = selection
        .pointer("/value/state")
        .and_then(Value::as_str)
        .and_then(|id| ctx.row("feature_input_topologies", id))
        .filter(|state| own.is_some() && field(state, "input_of") == own);
    let held = state.and_then(|state| state.get("bodies")?.as_array());
    let selected = selection.pointer("/value/bodies").and_then(Value::as_array);
    let (Some(held), Some(selected)) = (held, selected) else {
        return false;
    };
    ctx.target_version >= crate::SolidCraftVersion::V0_69_0
        && !own.is_some_and(|id| id.starts_with("onshape:"))
        && (1..=MAX_HELD).contains(&selected.len())
        && selected.iter().all(|body| {
            held.contains(body)
                && body
                    .as_str()
                    .and_then(|id| maker(source, id, ctx))
                    .and_then(|step| ctx.row("features", step))
                    .is_some_and(|row| super::operation_kind(row) == Some("pattern"))
        })
}

/// Which selected body is one of several that an earlier step made at once, for the refusal:
/// nothing then says which of the step's solids it is. A body that has a name is not the one.
pub(super) fn made_together(source: &Value, selection: &Value, ctx: &Context) -> Option<String> {
    let selected = selection.pointer("/value/bodies")?.as_array()?;
    selected.iter().take(MAX_HELD).find_map(|body| {
        let body = body.as_str()?;
        if ctx.named_bodies.iter().any(|(known, _)| known == body)
            || ctx.generated_bodies.iter().any(|((_, local), _)| local == body)
        {
            return None;
        }
        let step = maker(source, body, ctx)?;
        let row = ctx.row("features", step)?;
        // The step's result also lists the bodies it only changed.
        let made: std::collections::BTreeSet<&str> = ctx
            .arena("feature_result_topologies")
            .iter()
            .filter(|state| state.get("output_of").and_then(Value::as_str) == Some(step))
            .flat_map(|state| {
                state
                    .get("members")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
            })
            .filter(|member| member.get("kind").and_then(Value::as_str) == Some("body"))
            .filter_map(|member| member.get("id").and_then(Value::as_str))
            .filter(|id| !had_body(row, id, ctx))
            .collect();
        let name = ctx.feature_names.get(step)?;
        (made.len() > 1).then(|| {
            format!(
                "it picks one of the {} bodies {name} made together, and the source does not say which is which",
                made.len()
            )
        })
    })
}

/// Whether `body` was there before the step `row` ran.
fn had_body(row: &Value, body: &str, ctx: &Context) -> bool {
    ctx.implicit_input_states(row).any(|input| {
        input
            .get("bodies")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .any(|held| held.as_str() == Some(body))
    })
}

/// Bodies of one input state that are named one by one to find the one left over.
const MAX_HELD: usize = 256;

/// The name of `body`, one of the several bodies `state` holds as the input of `source`: the
/// name its own id, its history slot or the one step that made it gives, or else the only live
/// name left once every other held body has one. `None` when two names remain possible.
pub(super) fn held_body_name(
    source: &Value,
    state: &Value,
    held: &[Value],
    body: &Value,
    ctx: &Context,
) -> Option<String> {
    let named = |body: &Value| -> Option<String> {
        let selection = json!({"kind": "historical",
            "value": {"state": state.get("id"), "bodies": [body]}});
        // The body's own id, then its history slot, then the one step that made it.
        let names = input_state_body(source, &selection, ctx)
            .ok()
            .or_else(|| slot_bodies(source, held, &selection, ctx))?;
        match names.as_slice() {
            [(_, name)] => Some(name.clone()),
            _ => None,
        }
    };
    named(body).or_else(|| remaining_name(source, held, body, &named, ctx))
}

/// The one live name that no other held body has. Every held body must be live, and every live
/// name must be of a held body, so a body the history left out or could not name proves nothing.
fn remaining_name(
    source: &Value,
    held: &[Value],
    body: &Value,
    named: &dyn Fn(&Value) -> Option<String>,
    ctx: &Context,
) -> Option<String> {
    if ctx.unnamed()
        || !ctx.unnamed_mirror_copies.is_empty()
        || held.len() > MAX_HELD
        || held.iter().filter(|other| *other == body).count() != 1
        || held.iter().any(|other| {
            other
                .as_str()
                .is_none_or(|id| ctx.unwritten_bodies.contains(id))
        })
    {
        return None;
    }
    let mut live: std::collections::BTreeSet<&str> = ctx
        .named_bodies
        .iter()
        .map(|(_, name)| name.as_str())
        .chain(ctx.generated_bodies.iter().map(|(_, name)| name.as_str()))
        .collect();
    if live.len() != held.len() {
        return None;
    }
    for other in held.iter().filter(|other| *other != body) {
        // Two held bodies of one name leave a name too many.
        if !live.remove(named(other)?.as_str()) {
            return None;
        }
    }
    let name = live.pop_first().filter(|_| live.is_empty())?;
    // What is stored about the two must not tell them apart.
    let id = body.as_str()?;
    let known = |other: &str| held.iter().any(|held| held.as_str() == Some(other));
    let mut makers: std::collections::BTreeSet<&str> = std::collections::BTreeSet::new();
    for ((step, local), _) in ctx.generated_bodies.iter().filter(|(_, own)| own == name) {
        if known(local) {
            return None;
        }
        makers.insert(step);
    }
    for (output, _) in ctx.named_bodies.iter().filter(|(_, own)| own == name) {
        if known(output) {
            return None;
        }
        let first = ctx
            .arena("features")
            .iter()
            .filter(|row| {
                row.get("outputs")
                    .and_then(Value::as_array)
                    .is_some_and(|outputs| outputs.iter().any(|out| out.as_str() == Some(output)))
            })
            .min_by_key(|row| row.get("ordinal").and_then(Value::as_u64));
        makers.extend(first.and_then(|row| row.get("id")?.as_str()));
    }
    if maker(source, id, ctx).is_some_and(|step| !makers.is_empty() && !makers.contains(step)) {
        return None;
    }
    Some(name.to_owned())
}

/// The one step before `source` whose stored result lists `body` and that did not have it
/// before.
pub(super) fn maker<'a>(source: &Value, body: &str, ctx: &Context<'a>) -> Option<&'a str> {
    let own = source.get("ordinal").and_then(Value::as_u64)?;
    let mut makers = std::collections::BTreeSet::new();
    for state in ctx.arena("feature_result_topologies") {
        let lists = state
            .get("members")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .any(|member| {
                member.get("kind").and_then(Value::as_str) == Some("body")
                    && member.get("id").and_then(Value::as_str) == Some(body)
            });
        let Some(step) = state
            .get("output_of")
            .and_then(Value::as_str)
            .filter(|_| lists)
        else {
            continue;
        };
        let Some(row) = ctx.row("features", step) else {
            continue;
        };
        let earlier = row
            .get("ordinal")
            .and_then(Value::as_u64)
            .is_some_and(|ordinal| ordinal < own);
        // A step's result also lists the bodies it only changed.
        if earlier && !had_body(row, body, ctx) {
            makers.insert(step);
        }
    }
    let first = makers.pop_first()?;
    makers.is_empty().then_some(first)
}

/// The names of bodies an input state holds under the ids their producers' results list: a body
/// a later step consumes has no other name. An id two producers list, or a name two ids share,
/// leaves the whole selection unresolved.
fn held_bodies_by_id(
    source: &Value,
    selected: &[Value],
    ctx: &Context,
) -> Option<Vec<(Option<String>, String)>> {
    let mut found: Vec<(Option<String>, String)> = Vec::new();
    for body in selected {
        let id = body.as_str()?;
        let one = if let Some(named) = ctx.body_at(id, source) {
            if ctx.named_bodies.iter().filter(|(k, _)| k == id).count() > 1 {
                return None;
            }
            (Some(id.to_owned()), named.ok()?.to_owned())
        } else {
            // The first of two bodies can have no name, which leaves only the second's here.
            if ctx.either_of_two(id, source) {
                return None;
            }
            let mut made = ctx
                .generated_bodies
                .iter()
                .filter(|((_, local), _)| local == id);
            let (_, name) = made.next()?;
            if made.next().is_some() || ctx.named_bodies.iter().any(|(_, known)| known == name) {
                return None;
            }
            (None, name.clone())
        };
        if found.iter().any(|(_, name)| *name == one.1) {
            return None;
        }
        found.push(one);
    }
    (!found.is_empty()).then_some(found)
}

/// The earlier-named bodies that the selected bodies of a several-body input state are.
/// A state body's id ends in its history slot, and the feature that first output a body
/// stores the slots it affected: a slot names the one body whose creating feature affected
/// exactly that slot. Any slot that is not held, repeated, or matched by other than one named
/// body leaves the whole selection unresolved.
pub(super) fn slot_bodies(
    source: &Value,
    held: &[Value],
    selection: &Value,
    ctx: &Context,
) -> Option<Vec<(Option<String>, String)>> {
    let own_ordinal = source.get("ordinal").and_then(Value::as_u64)?;
    let slot_of = |id: &str| id.rsplit(':').next()?.parse::<u64>().ok();
    let affected = |feature: &Value| -> Option<Vec<u64>> {
        feature
            .pointer("/source_properties/affected_bodies")?
            .as_str()?
            .split(',')
            .map(|slot| slot.trim().parse().ok())
            .collect()
    };
    let selected = selection.pointer("/value/bodies")?.as_array()?;
    let mut found: Vec<(Option<String>, String)> = Vec::new();
    for body in selected {
        if !held.contains(body) {
            return None;
        }
        let slot = slot_of(body.as_str()?)?;
        let mut matches = Vec::new();
        for (id, name) in &ctx.named_bodies {
            let creator = ctx
                .arena("features")
                .iter()
                .filter(|row| {
                    row.get("ordinal")
                        .and_then(Value::as_u64)
                        .is_some_and(|ordinal| ordinal < own_ordinal)
                        && row
                            .get("outputs")
                            .and_then(Value::as_array)
                            .is_some_and(|outputs| {
                                outputs.iter().any(|out| out.as_str() == Some(id))
                            })
                })
                .min_by_key(|row| row.get("ordinal").and_then(Value::as_u64));
            if creator.and_then(affected) == Some(vec![slot]) {
                matches.push((Some(id.clone()), name.clone()));
            }
        }
        matches.dedup_by(|a, b| a.1 == b.1);
        let [one] = matches.as_slice() else {
            return None;
        };
        if found.iter().any(|(_, name)| name == &one.1) {
            return None;
        }
        found.push(one.clone());
    }
    (!found.is_empty()).then_some(found)
}

/// A removal of selected bodies from the model.
pub(super) fn remove(
    source: &Value,
    definition: &Value,
    ctx: &mut Context,
) -> Result<Value, String> {
    match definition.get("mode").and_then(Value::as_str) {
        Some("delete_selected") => {}
        Some("keep_selected") => {
            return Err(
                "removing every body except the selected ones is not supported yet".to_owned(),
            )
        }
        _ => return Err("its removal mode is not resolved".to_owned()),
    }
    if !crate::VersionGate::RemoveBody.supported(ctx.target_version) {
        return Err(format!(
            "removing a body is written for SolidCraft 0.40 or newer (target {})",
            ctx.target_version.minor()
        ));
    }
    let bodies = body_names(
        source,
        definition.get("bodies").unwrap_or(&Value::Null),
        ctx,
    )?;
    let out = feature(source, ctx, "remove", json!({"bodies": bodies}));
    let (gone, live): (Vec<_>, Vec<_>) = std::mem::take(&mut ctx.named_bodies)
        .into_iter()
        .partition(|(_, name)| bodies.contains(name));
    ctx.named_bodies = live;
    ctx.removed_bodies
        .extend(gone.into_iter().map(|(id, _)| id));
    ctx.generated_bodies
        .retain(|(_, name)| !bodies.contains(name));
    Ok(out)
}

/// The named output of the feature that made one generated body.
fn sole_output_body(
    source: &Value,
    body: &Value,
    ctx: &Context,
) -> Result<(Option<String>, String), String> {
    let selected = json!({"kind": "generated", "value": {"bodies": [body]}});
    generated_output_bodies(source, &selected, ctx)?
        .into_iter()
        .next()
        .ok_or_else(|| "its generated body has no single named output".to_owned())
}

/// A single generated body can be identified with its producer's single named output.
/// Multi-body result order alone cannot establish that correspondence. The declared result
/// state must contain exactly that local body and belong to the mapped producer.
fn generated_output_bodies(
    source: &Value,
    selection: &Value,
    ctx: &Context,
) -> Result<Vec<(Option<String>, String)>, String> {
    let refs = selection
        .pointer("/value/bodies")
        .and_then(Value::as_array)
        .ok_or("its generated bodies are not resolved")?;
    let mut names = Vec::new();
    for body in refs {
        let producer = body
            .get("feature")
            .and_then(Value::as_str)
            .filter(|id| ctx.feature_names.contains_key(*id))
            .ok_or("its generated body has no earlier mapped producer")?;
        let local = body
            .get("local_id")
            .and_then(Value::as_str)
            .ok_or("its generated body identity is missing")?;
        let mut result = ctx
            .arena("feature_result_topologies")
            .iter()
            .filter(|row| row.get("output_of").and_then(Value::as_str) == Some(producer))
            .flat_map(|row| {
                row.get("members")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
            })
            .filter(|member| member.get("kind").and_then(Value::as_str) == Some("body"));
        if !result
            .next()
            .is_some_and(|member| member.get("id").and_then(Value::as_str) == Some(local))
            || result.next().is_some()
        {
            return Err("its generated body is not the producer's sole result body".to_owned());
        }
        let outputs = ctx
            .row("features", producer)
            .and_then(|row| row.get("outputs"))
            .and_then(Value::as_array)
            .filter(|outputs| outputs.len() == 1)
            .ok_or("its generated body has no single named output")?;
        let selected = json!({"kind": "bodies", "value": outputs});
        let resolved = bodies(source, &selected, ctx)?;
        names.extend(resolved);
    }
    if names.is_empty() {
        return Err("it selects no bodies".to_owned());
    }
    if names
        .iter()
        .collect::<std::collections::BTreeSet<_>>()
        .len()
        != names.len()
    {
        return Err("its generated selections repeat a body".to_owned());
    }
    Ok(names)
}

pub(super) fn feature(source: &Value, ctx: &mut Context, kind: &str, fields: Value) -> Value {
    let id = ctx.id();
    let mut out = serde_json::Map::new();
    out.insert("id".to_owned(), json!(id));
    out.insert(
        "name".to_owned(),
        json!(name(source)
            .map(str::to_owned)
            .unwrap_or_else(|| format!("{kind}{id}"))),
    );
    out.insert("type".to_owned(), json!(kind));
    out.insert("suppressed".to_owned(), json!(false));
    if let Value::Object(fields) = fields {
        out.extend(fields);
    }
    Value::Object(out)
}

/// Builds the stored custom plane, whose in-plane axes do not affect a reflection.
pub(super) fn plane(origin: [f64; 3], normal: [f64; 3]) -> Result<Value, String> {
    let normal = unit(normal).ok_or("its plane normal is not resolved")?;
    let away = if normal[0].abs() < 0.9 {
        [1.0, 0.0, 0.0]
    } else {
        [0.0, 1.0, 0.0]
    };
    let along = dot(away, normal);
    let x = unit([
        away[0] - along * normal[0],
        away[1] - along * normal[1],
        away[2] - along * normal[2],
    ])
    .ok_or("its plane axes are not resolved")?;
    Ok(
        json!({"type": "custom", "plane": {"origin": origin, "x_dir": x, "y_dir": cross(normal, x)}}),
    )
}

pub(super) fn combine(
    source: &Value,
    definition: &Value,
    ctx: &mut Context,
) -> Result<Value, String> {
    let named = ctx.named_bodies.clone();
    let generated = ctx.generated_bodies.clone();
    let groups = ctx.body_groups.clone();
    let released = super::body_groups::release(definition, ctx);
    let out = combine_named(source, definition, ctx);
    match &out {
        Ok(built) => {
            let id = built.get("id").and_then(Value::as_u64);
            super::body_groups::consumed_by(&released, id, ctx);
        }
        Err(_) => {
            ctx.named_bodies = named;
            ctx.generated_bodies = generated;
            ctx.body_groups = groups;
        }
    }
    out
}

fn combine_named(source: &Value, definition: &Value, ctx: &mut Context) -> Result<Value, String> {
    let operands = definition
        .get("operands")
        .ok_or("its boolean operands are missing")?;
    let target = body_names(source, operands.get("target").unwrap_or(&Value::Null), ctx)?;
    let target = match target.as_slice() {
        [target] => target.clone(),
        _ => return Err("combining several target bodies is not supported yet".to_owned()),
    };
    let operation = definition
        .get("op")
        .and_then(Value::as_str)
        .filter(|op| matches!(*op, "join" | "cut" | "intersect"))
        .ok_or("its boolean operation is not supported yet")?;
    let keep_tools = definition
        .get("keep_tools")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let selection = operands.get("tools").unwrap_or(&Value::Null);
    let tools = match body_names(source, selection, ctx) {
        Ok(names) => names,
        // A tool the step keeps stays a body of the part that made it, so it is not imported.
        Err(why) if keep_tools => return Err(why),
        Err(why) => super::base::import_tools(source, selection, ctx)?.ok_or(why)?,
    };
    if tools.contains(&target) {
        return Err(
            "it uses one body as both the target and a tool, and a body cannot be combined with itself"
                .to_owned(),
        );
    }
    let out = feature(
        source,
        ctx,
        "combine",
        json!({"target": target, "tools": tools, "operation": operation, "keep_tools": keep_tools}),
    );
    if !keep_tools {
        let used = ctx
            .named_bodies
            .iter()
            .filter(|(_, name)| tools.contains(name));
        ctx.combined_bodies.extend(used.map(|(id, _)| id.clone()));
        ctx.named_bodies.retain(|(_, name)| !tools.contains(name));
        ctx.generated_bodies
            .retain(|(_, name)| !tools.contains(name));
    }
    Ok(out)
}

/// Body seeds of a mirror pattern; feature seeds keep the existing pattern mapping.
pub(super) fn mirror(
    source: &Value,
    definition: &Value,
    ctx: &mut Context,
) -> Result<Value, String> {
    let seeds = definition
        .get("seeds")
        .and_then(Value::as_array)
        .ok_or("its mirror seeds are missing")?;
    let mut seeds_found = Vec::new();
    let mut features = Vec::new();
    for seed in seeds {
        match seed.get("kind").and_then(Value::as_str) {
            Some("bodies") => {
                seeds_found.extend(bodies(
                    source,
                    seed.get("value").unwrap_or(&Value::Null),
                    ctx,
                )?);
            }
            Some("feature") => {
                let id = seed.get("value").and_then(Value::as_str);
                let mapped = id
                    .and_then(|id| ctx.feature_names.get(id))
                    .ok_or("it mirrors a feature that did not map")?;
                // A fillet written as several, for the order its edges were picked in.
                let fillets = id.and_then(|id| ctx.pattern_features.get(id)).filter(|_| {
                    ctx.arena("features").iter().any(|feature| {
                        feature.get("id").and_then(Value::as_str) == id
                            && super::operation_kind(feature) == Some("fillet")
                    })
                });
                match fillets {
                    Some(fillets) => features.extend(fillets.iter().cloned()),
                    None => features.push(mapped.clone()),
                }
            }
            _ => {
                return Err("mirrors of faces or unresolved seeds are not supported yet".to_owned());
            }
        }
    }
    if seeds_found.is_empty() || !features.is_empty() {
        return Err("mixing body and feature mirror seeds is not supported yet".to_owned());
    }
    let pattern = definition
        .get("pattern")
        .ok_or("its mirror plane is missing")?;
    let origin =
        v3(pattern.get("plane_origin")).ok_or("its mirror plane origin is not resolved")?;
    let normal =
        v3(pattern.get("plane_normal")).ok_or("its mirror plane normal is not resolved")?;
    let plane = plane(origin, normal)?;
    let combine =
        joins_its_seeds(source, &seeds_found) || joined_in_its_states(source, &seeds_found, ctx);
    let bodies: Vec<String> = seeds_found.into_iter().map(|(_, name)| name).collect();
    // One copied body and one new output have an unambiguous correspondence. A result
    // already named before this mirror is not a new copy, and duplicate display names
    // cannot identify the copy in SolidCraft.
    let names = if crate::VersionGate::ScopedBodies.supported(ctx.target_version)
        && !combine
        && bodies.len() == 1
        && source
            .get("outputs")
            .and_then(Value::as_array)
            .is_some_and(|outputs| {
                outputs.len() == 1
                    && outputs.iter().all(|output| {
                        output.as_str().is_some_and(|id| {
                            !ctx.named_bodies.iter().any(|(known, _)| known == id)
                                && ctx
                                    .row("bodies", id)
                                    .and_then(|row| row.get("name"))
                                    .and_then(Value::as_str)
                                    .is_none_or(|name| {
                                        !ctx.named_bodies.iter().any(|(_, known)| known == name)
                                    })
                        })
                    })
            }) {
        super::extrude::body_names(source, ctx, "new_body")
    } else {
        None
    };
    let names = names.or_else(|| {
        (ctx.target_version >= crate::SolidCraftVersion::V0_69_0
            && !combine
            && bodies.len() == 1
            && source
                .get("outputs")
                .and_then(Value::as_array)
                .is_none_or(Vec::is_empty))
        .then(|| super::extrude::body_names(source, ctx, "new_body"))
        .flatten()
    });
    // Whether only the target's age keeps the copy from being named, for the step that selects it.
    if ctx.target_version < crate::SolidCraftVersion::V0_69_0
        && names.is_none()
        && !combine
        && bodies.len() == 1
        && source
            .get("outputs")
            .and_then(Value::as_array)
            .is_none_or(Vec::is_empty)
        && super::extrude::body_names(source, &mut ctx.clone(), "new_body").is_some()
    {
        if let Some(id) = source.get("id").and_then(Value::as_str) {
            ctx.unnamed_mirror_copies.push(id.to_owned());
        }
    }
    // A copy kept beside its seed is a body the history did not name.
    if names.is_none() && !combine {
        ctx.unnamed_bodies = true;
    }
    Ok(mirror_feature(source, ctx, &bodies, &plane, combine, names))
}

/// SolidCraft's mirror of `bodies` about `plane`, its copies named `names`.
fn mirror_feature(
    source: &Value,
    ctx: &mut Context,
    bodies: &[String],
    plane: &Value,
    combine: bool,
    names: Option<Vec<String>>,
) -> Value {
    let mut mapped = feature(
        source,
        ctx,
        "mirror",
        json!({"features": [], "bodies": bodies, "plane": plane, "combine": combine}),
    );
    if let (Some(names), Some(fields)) = (names, mapped.as_object_mut()) {
        fields.insert("body_names".to_owned(), json!(names));
    }
    mapped
}

/// Replaces the body named `seed` with its mirror image, named `image`, for the step named
/// `step`: a mirror, then the removal of `seed`, which SolidCraft's mirror keeps.
pub(super) fn replace_with_mirror(
    step: &str,
    ctx: &mut Context,
    seed: &str,
    image: &str,
    mirror: &dutchman_core::MirrorPlane,
) -> Result<[Value; 2], String> {
    if !crate::VersionGate::MirroredPartCopy.supported(ctx.target_version) {
        return Err(format!(
            "a mirrored part copy needs SolidCraft 0.69 or newer (target {})",
            ctx.target_version.minor()
        ));
    }
    let plane = plane(mirror.origin, mirror.normal)?;
    let seeds = [seed.to_owned()];
    let named = |what: &str| json!({"name": format!("{step} {what}")});
    let mirrored = mirror_feature(
        &named("mirror"),
        ctx,
        &seeds,
        &plane,
        false,
        Some(vec![image.to_owned()]),
    );
    let removed = feature(
        &named("unmirrored body"),
        ctx,
        "remove",
        json!({"bodies": seeds}),
    );
    Ok([mirrored, removed])
}

/// Whether a body mirror joins its copies to the bodies it mirrors: the bodies it outputs
/// are exactly its seed bodies, so it changed them instead of making new ones.
fn joins_its_seeds(source: &Value, seeds: &[(Option<String>, String)]) -> bool {
    let outputs: Vec<&str> = source
        .get("outputs")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    let Some(seeds) = seeds
        .iter()
        .map(|(id, _)| id.as_deref())
        .collect::<Option<Vec<&str>>>()
    else {
        return false;
    };
    !outputs.is_empty()
        && outputs.len() == seeds.len()
        && seeds.iter().all(|id| outputs.contains(id))
}

/// Whether the source's own states show a mirror that joined its copy to the one body there
/// was: one body before it and the same one after it, with new faces beside its own. A body the
/// final design no longer holds this way has no outputs to say so.
fn joined_in_its_states(source: &Value, seeds: &[(Option<String>, String)], ctx: &Context) -> bool {
    let joined = || -> Option<bool> {
        let id = source.get("id")?.as_str()?;
        let mut inputs = ctx.implicit_input_states(source);
        let input = inputs.next().filter(|_| inputs.next().is_none())?;
        let [held] = input.get("bodies")?.as_array()?.as_slice() else {
            return None;
        };
        let body = ctx.states()?.unique_join(id)?;
        Some(seeds.len() == 1 && held.as_str() == Some(body.as_str()))
    };
    joined() == Some(true)
}

/// The topology arenas a body's vertices are reached through.
const TOPOLOGY: [&str; 8] = [
    "regions", "shells", "faces", "loops", "coedges", "edges", "vertices", "points",
];

/// Most vertices looked at to place a body on one side of a plane.
const VERTEX_LIMIT: usize = 100_000;

/// The positions of a body's vertices, placed by the body's own transform when it has one;
/// `None` when that transform is not a 3x4 matrix, or the body's topology does not reach its
/// vertices.
fn vertices(ctx: &Context, body: &str) -> Option<Vec<[f64; 3]>> {
    let body_row = ctx.row("bodies", body)?;
    if let Some(transform) = body_row.get("transform").filter(|t| !t.is_null()) {
        let rows = transform.as_array()?;
        if rows.len() != 3
            || rows
                .iter()
                .any(|r| r.as_array().is_none_or(|r| r.len() != 4))
        {
            return None;
        }
    }
    let points = topology(ctx, body_row)
        .0
        .into_iter()
        .filter_map(|row| super::sketch::v3(row.get("position")))
        .map(|position| super::faces::placed(body_row, position))
        .collect::<Option<Vec<_>>>()?;
    (!points.is_empty()).then_some(points)
}

/// The rows of [`TOPOLOGY`] a body reaches, itself included, and whether the walk ended before
/// its limit.
fn topology<'a>(ctx: &Context<'a>, body: &'a Value) -> (Vec<&'a Value>, bool) {
    let mut seen = std::collections::BTreeSet::new();
    let mut queue = vec![body];
    let mut rows = Vec::new();
    while let Some(row) = queue.pop() {
        rows.push(row);
        let mut refs = Vec::new();
        strings(row, &mut refs);
        if let Some(id) = row.get("id").and_then(Value::as_str) {
            for (arena, parent) in [("regions", "body"), ("faces", "shell")] {
                refs.extend(
                    ctx.children(arena, parent, id)
                        .iter()
                        .filter_map(|row| row.get("id").and_then(Value::as_str)),
                );
            }
        }
        for id in refs {
            if seen.len() >= VERTEX_LIMIT || !seen.insert(id) {
                continue;
            }
            if let Some(next) = TOPOLOGY.iter().find_map(|arena| ctx.row(arena, id)) {
                queue.push(next);
            }
        }
    }
    (rows, seen.len() < VERTEX_LIMIT)
}

/// Whether every face of a body is flat and every edge straight, so that the body reaches no
/// further than its vertices. `false` when its faces are not all known.
fn flat_sided(ctx: &Context, body: &str) -> bool {
    let Some(body) = ctx.row("bodies", body) else {
        return false;
    };
    let (rows, complete) = topology(ctx, body);
    let is = |arena: &str, id: Option<&Value>, kind: &str| {
        id.and_then(Value::as_str)
            .and_then(|id| ctx.row(arena, id))
            .and_then(|row| row.pointer("/geometry/value/kind"))
            .and_then(Value::as_str)
            == Some(kind)
    };
    let mut faces = 0usize;
    for row in rows {
        let Some(id) = row.get("id").and_then(Value::as_str) else {
            return false;
        };
        if ctx.row("faces", id).is_some() {
            faces += 1;
            if !is("surfaces", row.get("surface"), "plane") {
                return false;
            }
        } else if ctx.row("edges", id).is_some()
            && !is("curves", row.pointer("/carrier/curve"), "line")
        {
            return false;
        }
    }
    complete && faces > 0
}

/// Every string inside `value`.
fn strings<'v>(value: &'v Value, out: &mut Vec<&'v str>) {
    match value {
        Value::String(s) => out.push(s),
        Value::Array(values) => values.iter().for_each(|v| strings(v, out)),
        Value::Object(fields) => fields.values().for_each(|v| strings(v, out)),
        _ => {}
    }
}

/// How far (mm) a vertex or a flat face may lie from a splitting plane and still be on it.
const ON_PLANE: f64 = 1e-6;

/// The side of a plane all `points` lie on: true where its normal points.
fn side_of(points: &[[f64; 3]], origin: [f64; 3], normal: [f64; 3]) -> Option<bool> {
    let distances: Vec<f64> = points
        .iter()
        .map(|p| {
            dot(
                [p[0] - origin[0], p[1] - origin[1], p[2] - origin[2]],
                normal,
            )
        })
        .collect();
    if distances.iter().all(|d| *d >= -ON_PLANE) && distances.iter().any(|d| *d > ON_PLANE) {
        Some(true)
    } else if distances.iter().all(|d| *d <= ON_PLANE) && distances.iter().any(|d| *d < -ON_PLANE) {
        Some(false)
    } else {
        None
    }
}

/// Which side of the plane through `origin` with `normal` a body lies on: `Some(true)` on the
/// side the normal points to, `Some(false)` on the other, `None` when it is on both or unknown.
pub(super) fn side(ctx: &Context, body: &str, origin: [f64; 3], normal: [f64; 3]) -> Option<bool> {
    side_of(&vertices(ctx, body)?, origin, normal)
}

/// The body a split works on when it exists only earlier in the timeline (a historical
/// selection of one body, or a body no earlier feature has named): imported from the history
/// body the source keeps for it. None when the selection is any other.
fn consumed_target(
    source: &Value,
    selection: &Value,
    ctx: &mut Context,
) -> Result<Option<String>, String> {
    let historical = selection.get("kind").and_then(Value::as_str) == Some("historical");
    let refs = if historical {
        selection
            .pointer("/value/bodies")
            .and_then(Value::as_array)
            .map(|ids| ids.iter().filter_map(Value::as_str).collect::<Vec<_>>())
    } else {
        members(selection)
            .ok()
            .map(|ids| ids.into_iter().filter_map(Value::as_str).collect())
    };
    let [target] = refs.as_deref().unwrap_or_default() else {
        // A native target the source does not resolve: the body this split consumed, kept by
        // the source as its history body, is still the body it works on.
        if selection.get("kind").and_then(Value::as_str) == Some("native") {
            return super::base::import_consumed(source, "", ctx);
        }
        return Ok(None);
    };
    if !historical && ctx.named_bodies.iter().any(|(known, _)| known == target) {
        return Ok(None);
    }
    super::base::import_consumed(source, target, ctx)
}

/// Partition historical input faces by an earlier datum plane, by the plane of flat input
/// faces, or by the curves of an earlier sketch swept along its normal, with the tool surface
/// extended, without removing material.
/// A single named body scopes the picks; final-body selections cannot stand in for input faces.
pub(super) fn split_face(
    source: &Value,
    definition: &Value,
    ctx: &mut Context,
    preceding: &[Value],
) -> Result<Value, String> {
    if !crate::VersionGate::SplitFaceHistory.supported(ctx.target_version) {
        return Err("splitting input faces needs SolidCraft 0.52 or newer; not supported yet on this target".to_owned());
    }
    const METHOD: &str = "splitting input faces requires a resolved surface intersection with an extended tool; other projection methods are not supported yet";
    const UNEXTENDED: &str = "\"Extend Splitting Tool\" is off for its splitting tool, so the tool cuts only where it is; splitting input faces that way is not supported yet, and neither are other projection methods";
    let extend = match definition.pointer("/method/kind").and_then(Value::as_str) {
        Some("surface_intersection") => definition
            .pointer("/method/extend")
            .and_then(Value::as_bool)
            .ok_or(METHOD)?,
        // A sketch projected along its normal is what SolidCraft sweeps, as long as the source's
        // one-way projection and SolidCraft's two-way sweep meet the face in the same place.
        Some("sketch_projection") => {
            if !crate::VersionGate::StoredResultSplit.supported(ctx.target_version) {
                return Err(format!(
                    "a projected split line needs SolidCraft 0.69 or newer (target {})",
                    ctx.target_version.minor()
                ));
            }
            let targets = definition.pointer("/targets/kind").and_then(Value::as_str);
            let flat = definition
                .pointer("/method/flat_targets")
                .and_then(Value::as_bool);
            if targets == Some("historical") && flat != Some(true) {
                return Err("projecting a sketch onto a face that is not flat is not supported yet: the source does not say whether it projects one way or both".to_owned());
            }
            false
        }
        _ => return Err(METHOD.to_owned()),
    };
    let tool = definition.get("tool").unwrap_or(&Value::Null);
    // An unextended tool cuts only where it is; that is the extended cut only for a tool of
    // closed sketch loops, which has no ends to extend.
    let tool_kind = tool.get("kind").and_then(Value::as_str);
    if !extend && tool_kind != Some("path") {
        return Err(match tool_kind {
            Some("faces" | "body") => UNEXTENDED,
            _ => METHOD,
        }
        .to_owned());
    }
    let selection = definition.get("targets").unwrap_or(&Value::Null);
    let points = match selection.get("kind").and_then(Value::as_str) {
        Some("historical") => super::face_profile::interior_points(
            source,
            selection.get("value").unwrap_or(&Value::Null),
            ctx,
        )?,
        Some("historical_partial") => {
            return Err("some split input faces are not resolved yet".to_owned())
        }
        found => return Err(super::unsupported_selection("split input face", found)),
    };
    // A split the source states with its pieces stopped the history before; every other one keeps
    // its outcome.
    let all = keeps_all(definition);
    let mut names: std::collections::BTreeSet<_> =
        ctx.named_bodies.iter().map(|(_, name)| name).collect();
    // The split changes the faces of the body, so the extrude that made it can have named it as
    // its own result only. The second of two bodies with one identity is named there too, and
    // the source does not say which of them is split.
    if all || !ctx.shared_ids.is_empty() {
        names.extend(ctx.generated_bodies.iter().map(|(_, name)| name));
    }
    let body = match names.into_iter().collect::<Vec<_>>().as_slice() {
        [name] if !ctx.unnamed() => Some((*name).clone()),
        _ if all => face_owner(source, selection.get("value"), ctx),
        _ => None,
    }
    .ok_or("its split faces are not on a unique earlier named body")?;
    let mut by_sketch = None;
    let (origin, normal) = match tool.get("kind").and_then(Value::as_str) {
        Some("plane") => plane_tool(tool, ctx, "face splitting plane")?,
        // The tool surface, extended, is the plane its flat faces lie on.
        Some("faces") => face_tool(
            source,
            tool.get("value").unwrap_or(&Value::Null),
            ctx,
            "input faces",
        )
        .map_err(|why| {
            format!("{why}; with \"Extend Splitting Tool\" on, only flat faces on one plane are supported")
        })?,
        // SolidCraft sweeps the sketch's curves along its normal; its plane is written too.
        Some("path") => {
            let found = sketch_tool(tool.get("value"), extend, ctx, preceding)?;
            let at = (found.origin, found.normal);
            by_sketch = Some(found);
            at
        }
        // The extension of a surface body is not a plane that is proven by its stored faces.
        Some("body") => return Err("splitting input faces by a surface body with \"Extend Splitting Tool\" on is not supported yet, only by one datum plane, flat faces, or sketch curves".to_owned()),
        _ => return Err("splitting input faces by tools other than one datum plane, flat faces, or sketch curves is not supported yet".to_owned()),
    };
    let plane = plane(origin, normal)?;
    let sketch = by_sketch.map(|found| match found.copy {
        Some(mut copy) => {
            let id = ctx.id();
            if let Some(fields) = copy.as_object_mut() {
                fields.insert("id".to_owned(), json!(id));
                fields.insert(
                    "name".to_owned(),
                    json!(format!("{} tool", name(source).unwrap_or("Split Face"))),
                );
            }
            ctx.extra.push(copy);
            id
        }
        None => found.feature,
    });
    let id = ctx.id();
    let mut out = json!({"id": id, "name": name(source).map(str::to_owned).unwrap_or_else(|| format!("SplitFace{id}")),
        "type": "split_face", "suppressed": false, "body": body, "faces": points, "plane": plane});
    if let (Some(sketch), Some(fields)) = (sketch, out.as_object_mut()) {
        fields.insert("sketch".to_owned(), json!(sketch));
        // Joined end to end, a closed loop cuts along itself only and an open chain is
        // extended past its ends only, as the source's extended tool surface is.
        fields.insert("loops".to_owned(), json!(true));
    }
    if let Some(name) = source_name(&body, ctx).filter(|_| all) {
        ctx.split_names.push(super::SplitName {
            feature: id,
            made: body,
            given: name,
        });
    }
    Ok(out)
}

/// The name of the one live body that holds every face `value` selects, as the split's own
/// input state states it.
fn face_owner(source: &Value, value: Option<&Value>, ctx: &Context) -> Option<String> {
    let value = value?;
    let state = value.get("state")?;
    let row = ctx.whole(ctx.row("feature_input_topologies", state.as_str()?)?);
    let owners = row.get("face_owners")?.as_array()?;
    let mut owner: Option<&Value> = None;
    for face in value.get("faces")?.as_array()? {
        let mut found = owners.iter().filter(|row| row.get("face") == Some(face));
        let (Some(row), None) = (found.next(), found.next()) else {
            return None;
        };
        let body = row.get("body")?;
        if owner.is_some_and(|known| known != body) {
            return None;
        }
        owner = Some(body);
    }
    let picked = json!({"kind": "historical", "value": {"state": state, "bodies": [owner?]}});
    body_by_id(source, &picked, ctx)
}

/// Whether the source states that a split keeps every piece.
fn keeps_all(definition: &Value) -> bool {
    definition.get("pieces").and_then(Value::as_str) == Some("all")
}

/// The source's name for a body its extrude could only number, from the final model's body of
/// the same id.
fn source_name(numbered: &str, ctx: &Context) -> Option<String> {
    let ((_, local), _) = ctx
        .generated_bodies
        .iter()
        .find(|(_, name)| name == numbered)?;
    ctx.row("bodies", local)?
        .get("name")?
        .as_str()
        .filter(|name| !name.trim().is_empty() && !ctx.body_name_taken(name))
        .map(str::to_owned)
}

/// A Split Face tool of sketch curves, as SolidCraft writes it: the sketch whose solid curves
/// are exactly the tool's, the mapped sketch itself or a copy (`copy`, without its id) with
/// every other curve construction, and the sketch plane.
struct SketchTool {
    feature: u64,
    copy: Option<Value>,
    origin: [f64; 3],
    normal: [f64; 3],
}

/// The most curves a sketch tool may have; SolidCraft joins at most as many.
const MAX_TOOL_CURVES: usize = 1000;

/// Distance (mm) within which two curve ends of a sketch tool meet.
const TOOL_ENDS_MEET: f64 = 1e-6;

/// The sketch tool a Split Face path names. SolidCraft sweeps every solid curve of the sketch
/// along its normal, joined end to end: a closed chain cuts along itself, and an open chain
/// continues straight past its ends along their tangents. So the tool is mapped when its
/// curves are lines, arcs and circles of one earlier planar sketch, no three of them meet at
/// a point, and every open end is on a line, whose extension is the source's extended tool.
/// A tool the source does not extend (`extend` false) is mapped only when it has no open end.
fn sketch_tool(
    path: Option<&Value>,
    extend: bool,
    ctx: &Context,
    preceding: &[Value],
) -> Result<SketchTool, String> {
    let path = path.unwrap_or(&Value::Null);
    let what = "split face tool";
    let (sketch, picked) = match path.get("kind").and_then(Value::as_str) {
        Some("sketch") => (
            path.get("value")
                .and_then(Value::as_str)
                .ok_or_else(|| format!("its {what} sketch is not resolved"))?,
            None,
        ),
        Some("sketch_curves") => {
            let value = path.get("value").unwrap_or(&Value::Null);
            let sketch = value
                .get("sketch")
                .and_then(Value::as_str)
                .ok_or_else(|| format!("its {what} is malformed"))?;
            let curves = value
                .get("curves")
                .and_then(Value::as_array)
                .filter(|curves| !curves.is_empty())
                .ok_or_else(|| format!("its {what} is malformed"))?
                .iter()
                .map(|curve| curve.as_str().map(str::to_owned))
                .collect::<Option<std::collections::BTreeSet<String>>>()
                .ok_or_else(|| format!("its {what} is malformed"))?;
            (sketch, Some(curves))
        }
        Some("spatial_sketch_curves" | "spatial_sketch_selection") => {
            return Err(format!("a {what} in a 3D sketch is not mapped yet"))
        }
        Some("unresolved") => return Err(format!("its {what} is not resolved")),
        Some("native") => {
            return Err(format!(
                "a {what} given by a native reference is not mapped yet"
            ))
        }
        Some("edges" | "historical_edges") => {
            return Err(format!("a {what} of topological edges is not mapped yet"))
        }
        _ => {
            return Err(format!(
                "a {what} that is not a set of sketch curves is not mapped yet"
            ))
        }
    };
    let mapped = ctx
        .sketches
        .get(sketch)
        .ok_or_else(|| format!("its {what} sketch is not an earlier mapped sketch"))?;
    let entities: Vec<&Value> = ctx
        .arena("sketch_entities")
        .iter()
        .filter(|entity| entity.get("sketch").and_then(Value::as_str) == Some(sketch))
        .filter(|entity| {
            !matches!(
                entity.pointer("/geometry/kind").and_then(Value::as_str),
                None | Some("point")
            )
        })
        .collect();
    let picked: Vec<&str> = match &picked {
        // The whole sketch: its solid curves, as SolidCraft takes a sketch.
        None => entities
            .iter()
            .filter(|entity| entity.get("construction").and_then(Value::as_bool) != Some(true))
            .filter_map(|entity| entity.get("id").and_then(Value::as_str))
            .collect(),
        Some(curves) => {
            let known = |id: &str| {
                entities
                    .iter()
                    .any(|entity| entity.get("id").and_then(Value::as_str) == Some(id))
            };
            if let Some(stray) = curves.iter().find(|id| !known(id)) {
                return Err(format!(
                    "its {what} names \"{stray}\", which is not a curve of its sketch"
                ));
            }
            curves.iter().map(String::as_str).collect()
        }
    };
    if picked.is_empty() {
        return Err(format!("its {what} sketch has no curves"));
    }
    if picked.len() > MAX_TOOL_CURVES {
        return Err(format!(
            "a {what} of more than {MAX_TOOL_CURVES} curves is not supported yet"
        ));
    }
    let at = |index: Option<usize>| {
        index
            .and_then(|index| mapped.points.get(index))
            .map(|(_, at)| *at)
    };
    // Each open curve's two ends, and whether the curve there is a line.
    let mut ends: Vec<([f64; 2], bool)> = Vec::new();
    let mut ids = std::collections::BTreeSet::new();
    for entity in &picked {
        let curve = mapped
            .curve(entity)
            .ok_or_else(|| format!("its {what} uses a curve the sketch does not carry"))?;
        if !curve.pieces.is_empty() {
            return Err(format!(
                "a {what} of a curve written in pieces is not supported yet"
            ));
        }
        match curve.kind {
            "circle" | "ellipse" => {}
            "line" | "arc" => {
                let (Some(start), Some(end)) = (at(curve.start), at(curve.end)) else {
                    return Err(format!("its {what} has a curve whose ends are not placed"));
                };
                ends.push((start, curve.kind == "line"));
                ends.push((end, curve.kind == "line"));
            }
            other => {
                return Err(format!(
                    "a {what} of {} curves is not supported yet",
                    if other.is_empty() { "these" } else { other }
                ))
            }
        }
        ids.insert(curve.id.clone());
    }
    for (point, line) in &ends {
        let meeting = ends
            .iter()
            .filter(|(other, _)| (other[0] - point[0]).hypot(other[1] - point[1]) <= TOOL_ENDS_MEET)
            .count();
        if meeting > 2 {
            return Err(format!(
                "a {what} whose curves branch, three or more meeting at a point, is not supported yet"
            ));
        }
        if meeting == 1 && !extend {
            return Err(format!(
                "a {what} that is not extended and has an open end is not supported yet: SolidCraft extends open ends"
            ));
        }
        if meeting == 1 && !*line {
            return Err(format!(
                "a {what} whose open end is on an arc is not supported yet: SolidCraft extends it along its tangent"
            ));
        }
    }
    let original = preceding
        .iter()
        .find(|row| row.get("id").and_then(Value::as_u64) == Some(mapped.feature))
        .filter(|row| row.get("type").and_then(Value::as_str) == Some("sketch"))
        .ok_or_else(|| format!("its {what} sketch is not an earlier mapped sketch"))?;
    if original
        .pointer("/sketch/wires")
        .and_then(Value::as_array)
        .is_some_and(|wires| !wires.is_empty())
    {
        return Err(format!(
            "a {what} sketch with 3D curves is not supported yet"
        ));
    }
    let curves = original
        .pointer("/sketch/curves")
        .and_then(Value::as_array)
        .ok_or_else(|| format!("its {what} sketch has no curves"))?;
    let solid: std::collections::BTreeSet<String> = curves
        .iter()
        .filter(|curve| curve.get("construction").and_then(Value::as_bool) != Some(true))
        .filter_map(|curve| curve.get("id").and_then(Value::as_str).map(str::to_owned))
        .collect();
    // The sketch splits with all its solid curves: when they are not the tool's, a copy
    // keeps only the tool's solid.
    let copy = if solid == ids {
        None
    } else {
        let mut copy = original.clone();
        let rows = copy
            .pointer_mut("/sketch/curves")
            .and_then(Value::as_array_mut)
            .ok_or_else(|| format!("its {what} sketch has no curves"))?;
        for row in rows {
            let tool = row
                .get("id")
                .and_then(Value::as_str)
                .is_some_and(|id| ids.contains(id));
            if let Some(fields) = row.as_object_mut() {
                fields.insert("construction".to_owned(), json!(!tool));
            }
        }
        Some(copy)
    };
    Ok(SketchTool {
        feature: mapped.feature,
        copy,
        origin: mapped.origin,
        normal: mapped.normal,
    })
}

/// Splits one body by a plane or coplanar input faces. SolidCraft keeps the body's name for the piece
/// on the side the plane's normal points to and names the piece on the other side, so a plane
/// is turned round when the source keeps every piece and the split body, by its id or else by its
/// name, on that other side. The source's two result bodies are matched to them by the side
/// their vertices lie on. When they cannot be, neither piece keeps a source identity, so a later
/// feature selecting one is refused rather than given the wrong piece.
pub(super) fn split(
    source: &Value,
    definition: &Value,
    ctx: &mut Context,
) -> Result<Value, String> {
    // Only the measured trial, which takes this field off its copy, may map such a split.
    if definition.get("unread_options").is_some() {
        return Err(super::infer::split_refusal(definition));
    }
    let names = ctx.named_bodies.clone();
    let generated = ctx.generated_bodies.clone();
    let onshape = source
        .get("id")
        .and_then(Value::as_str)
        .is_some_and(|id| id.starts_with("onshape:"));
    let by_result =
        definition.pointer("/kept/kind").and_then(Value::as_str) == Some("stored_result");
    let mapped = if by_result {
        split_by_stored_result(source, definition, ctx)
    } else if onshape {
        super::part_split::map(source, definition, ctx)
    } else {
        split_bodies(source, definition, ctx)
    };
    if mapped.is_err() {
        ctx.named_bodies = names;
        ctx.generated_bodies = generated;
    }
    mapped
}

/// The plane of a splitting tool given as a plane, as a point on it and its unit normal: an
/// earlier datum feature, or an origin plane by its own frame. `what` names it in reasons.
fn plane_tool(tool: &Value, ctx: &Context, what: &str) -> Result<([f64; 3], [f64; 3]), String> {
    let frame = match tool.pointer("/value/frame") {
        Some(frame) => frame.clone(),
        None => tool
            .pointer("/value/plane")
            .and_then(Value::as_str)
            .and_then(|id| ctx.planes.get(id))
            .map(super::datum::value)
            .ok_or_else(|| format!("its {what} is not an earlier resolved datum plane"))?,
    };
    v3(frame.get("origin"))
        .zip(v3(frame.get("normal")).and_then(unit))
        .ok_or_else(|| format!("its {what} is not placed"))
}

/// The plane of a splitting tool given as faces, as a point on it and its unit normal. SolidCraft
/// splits by a plane, or by a face of a body it names; the source says which faces split the
/// body but not which body holds them, so only a planar face, whose surface extended is the
/// plane, is mapped. Faces that are not coplanar and selections the source does not resolve
/// to input faces are refused.
/// `split` names what the tool splits, for the messages.
fn face_tool(
    source: &Value,
    value: &Value,
    ctx: &Context,
    split: &str,
) -> Result<([f64; 3], [f64; 3]), String> {
    let found = value.get("kind").and_then(Value::as_str);
    let selection = match found {
        Some("historical") => value.get("value").unwrap_or(&Value::Null),
        Some("historical_partial") => {
            return Err(
                "some of its splitting faces are not resolved in its input topology".to_owned(),
            )
        }
        _ => return Err(super::unsupported_selection("splitting face", found)),
    };
    if !crate::VersionGate::SplitFaces.supported(ctx.target_version) {
        return Err(format!(
            "splitting by input faces needs SolidCraft 0.40 or newer (target {})",
            ctx.target_version.minor()
        ));
    }
    let several = selection
        .get("faces")
        .and_then(Value::as_array)
        .is_some_and(|faces| faces.len() > 1);
    // Several faces split as one plane when they all lie on it (the source often gives the
    // tool as the faces where the results meet).
    if several {
        let (origin, normal) = super::face_profile::coplanar_faces(source, selection, ctx)
            .map_err(|why| {
                if why.contains("not planar") {
                    format!("splitting {split} by faces that do not lie on one plane is not supported yet")
                } else {
                    why
                }
            })?;
        let normal = unit(normal).ok_or("its splitting faces are not placed")?;
        return Ok((origin, normal));
    }
    let (origin, normal) = super::face_profile::planar_face(source, selection, ctx).map_err(|why| {
        if why.contains("not planar") {
            format!("splitting {split} by a face that is not flat is not supported yet: the source does not say which body holds the face")
        } else {
            why
        }
    })?;
    let normal = unit(normal).ok_or("its splitting face is not placed")?;
    Ok((origin, normal))
}

/// The source id of the one body a selection names.
fn selected_id(selection: &Value) -> Option<&str> {
    let ids = match selection.get("kind").and_then(Value::as_str) {
        Some("historical") => selection.pointer("/value/bodies"),
        Some("bodies") => selection.get("value"),
        _ => None,
    }?;
    match ids.as_array()?.as_slice() {
        [id] => id.as_str(),
        _ => None,
    }
}

/// The name of the one body picked from the feature's own input state, when that state holds
/// several and each is one live body by its id. A body divided or merged by an earlier feature
/// leaves more bodies than names, or more names than bodies, and proves nothing.
fn body_by_id(source: &Value, selection: &Value, ctx: &Context) -> Option<String> {
    if selection.get("kind").and_then(Value::as_str) != Some("historical") || ctx.unnamed() {
        return None;
    }
    let state = ctx.row(
        "feature_input_topologies",
        selection.pointer("/value/state")?.as_str()?,
    )?;
    if state.get("input_of")?.as_str()? != source.get("id")?.as_str()? {
        return None;
    }
    let live: std::collections::BTreeSet<(&str, &str)> = ctx
        .named_bodies
        .iter()
        .map(|(id, name)| (id.as_str(), name.as_str()))
        .chain(
            ctx.generated_bodies
                .iter()
                .map(|((_, local), name)| (local.as_str(), name.as_str())),
        )
        .collect();
    let names: std::collections::BTreeSet<&str> = live.iter().map(|(_, name)| *name).collect();
    let held = state.get("bodies")?.as_array()?;
    let matched = held.len() > 1
        && live.len() == held.len()
        && names.len() == held.len()
        && live
            .iter()
            .all(|(id, _)| held.iter().any(|body| body.as_str() == Some(id)));
    let picked = selected_id(selection).filter(|_| matched)?;
    if ctx.either_of_two(picked, source) {
        return None;
    }
    live.iter()
        .find(|(id, _)| *id == picked)
        .map(|(_, name)| (*name).to_owned())
}

/// The plane a sketch of one straight line sweeps along the sketch's normal.
fn sketch_line_plane(sketch: &str, ctx: &Context) -> Result<([f64; 3], [f64; 3]), String> {
    const LINE: &str =
        "splitting a body by a sketch that is not one straight line is not supported yet";
    let mapped = ctx
        .sketches
        .get(sketch)
        .ok_or("its splitting sketch is not an earlier mapped sketch")?;
    let mut curves = ctx.arena("sketch_entities").iter().filter(|entity| {
        entity.get("sketch").and_then(Value::as_str) == Some(sketch)
            && entity.get("construction").and_then(Value::as_bool) != Some(true)
            && !matches!(
                entity.pointer("/geometry/kind").and_then(Value::as_str),
                None | Some("point")
            )
    });
    let (Some(entity), None) = (curves.next(), curves.next()) else {
        return Err(LINE.to_owned());
    };
    let curve = entity
        .get("id")
        .and_then(Value::as_str)
        .and_then(|id| mapped.curve(id))
        .filter(|curve| curve.kind == "line" && curve.pieces.is_empty())
        .ok_or(LINE)?;
    let end = |index: Option<usize>| {
        index
            .and_then(|index| mapped.points.get(index))
            .map(|(_, at)| *at)
    };
    let ([u0, v0], [u1, v1]) = end(curve.start)
        .zip(end(curve.end))
        .ok_or("its splitting line is not placed")?;
    let ([ox, oy, oz], [xx, xy, xz], [yx, yy, yz]) = (mapped.origin, mapped.x_dir, mapped.y_dir);
    let origin = [
        ox + u0 * xx + v0 * yx,
        oy + u0 * xy + v0 * yy,
        oz + u0 * xz + v0 * yz,
    ];
    let (du, dv) = (u1 - u0, v1 - v0);
    let along = [du * xx + dv * yx, du * xy + dv * yy, du * xz + dv * yz];
    let normal = unit(cross(along, mapped.normal)).ok_or("its splitting line has no length")?;
    Ok((origin, normal))
}

/// The stored id and the name of the one body a stored-result split works on: the body an
/// earlier feature named by that id, or the one body the input state and the history both hold.
/// It is never imported, because the features before it already build it.
fn stored_target(
    source: &Value,
    selection: &Value,
    ctx: &Context,
) -> Result<(String, String), String> {
    let Some([Value::String(id)]) = selection
        .pointer("/value/bodies")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
    else {
        return Err("splitting several bodies at once is not supported yet".to_owned());
    };
    if let Some(named) = ctx.body_at(id, source) {
        let name = named.map_err(super::Unsure::selected)?;
        return Ok((id.clone(), name.to_owned()));
    }
    match body_names(source, selection, ctx)?.as_slice() {
        [name] => Ok((id.clone(), name.clone())),
        _ => Err("splitting several bodies at once is not supported yet".to_owned()),
    }
}

/// Splits one body by a plane, and removes the piece the source removed. The source states the
/// body and the tool but not what it keeps, so the state after the step proves it: each piece
/// there must lie on one side of the plane with a flat face on it, and no side may hold two.
/// One piece on each side keeps both. A piece on one side only is a cut: SolidCraft's Split
/// keeps both sides, so a Remove follows it. The plane is turned so that the kept piece is on
/// the side that keeps the body's name.
fn split_by_stored_result(
    source: &Value,
    definition: &Value,
    ctx: &mut Context,
) -> Result<Value, String> {
    if !crate::VersionGate::StoredResultSplit.supported(ctx.target_version) {
        return Err(format!(
            "splitting a body whose kept pieces come from the stored result needs SolidCraft 0.69 or newer (target {})",
            ctx.target_version.minor()
        ));
    }
    let selection = definition.get("targets").unwrap_or(&Value::Null);
    let (body, target) = stored_target(source, selection, ctx)?;
    let tool = definition.get("tool").unwrap_or(&Value::Null);
    let (origin, mut normal) = match tool.get("kind").and_then(Value::as_str) {
        Some("sketch") => sketch_line_plane(
            tool.get("value")
                .and_then(Value::as_str)
                .ok_or("its splitting sketch is not resolved")?,
            ctx,
        )?,
        Some("plane") => plane_tool(tool, ctx, "splitting plane")?,
        Some("faces") => face_tool(
            source,
            tool.get("value").unwrap_or(&Value::Null),
            ctx,
            "a body",
        )?,
        _ => return Err("its splitting tool is not resolved".to_owned()),
    };
    let unproven = |why: &str| {
        format!("which pieces it keeps is not stated, and the stored result does not show it: {why}; this is not supported yet")
    };
    let pieces = source
        .get("id")
        .and_then(Value::as_str)
        .and_then(|id| ctx.states().map(|states| states.pieces_of(id, &body)))
        .ok_or_else(|| unproven("the source does not store the bodies before and after it"))?
        .map_err(|why| unproven(&why))?;
    let (mut front, mut behind) = (Vec::new(), Vec::new());
    for piece in &pieces {
        let on_plane = piece.flat_faces.iter().any(|(at, facing)| {
            let off = [at[0] - origin[0], at[1] - origin[1], at[2] - origin[2]];
            dot(off, normal).abs() <= ON_PLANE
                && unit(*facing).is_some_and(|facing| dot(facing, normal).abs() >= 1.0 - 1e-9)
        });
        if !on_plane {
            return Err(unproven("a piece has no flat face on the splitting plane"));
        }
        match side_of(&piece.vertices, origin, normal) {
            Some(true) => front.push(piece),
            Some(false) => behind.push(piece),
            None => {
                return Err(unproven(
                    "a piece does not lie on one side of the splitting plane",
                ))
            }
        }
    }
    if front.is_empty() {
        std::mem::swap(&mut front, &mut behind);
        normal = normal.map(|v| 0.0 - v);
    }
    let (kept, other) =
        match (front.as_slice(), behind.as_slice()) {
            ([kept], []) => (*kept, None),
            ([kept], [other]) => (*kept, Some(*other)),
            _ => return Err(
                "a split that leaves several pieces on one side of its plane is not supported yet"
                    .to_owned(),
            ),
        };
    let plane = plane(origin, normal)?;
    let stated = other.and_then(|other| other.name.as_deref());
    let base = stated
        .map(str::trim)
        .filter(|name| !name.is_empty() && *name != target)
        .map_or_else(|| format!("{target} (split)"), str::to_owned);
    let mut piece = base.clone();
    let mut n = 2;
    while ctx.body_name_taken(&piece) {
        piece = format!("{base} ({n})");
        n += 1;
    }
    ctx.named_bodies.retain(|(_, name)| *name != target);
    ctx.generated_bodies.retain(|(_, name)| *name != target);
    ctx.named_bodies.push((kept.id.clone(), target.clone()));
    let split = feature(
        source,
        ctx,
        "split",
        json!({"body": target, "plane": plane, "body_names": [piece]}),
    );
    if let Some(other) = other {
        ctx.named_bodies.push((other.id.clone(), piece));
        return Ok(split);
    }
    ctx.extra.push(split);
    let mut removed = feature(source, ctx, "remove", json!({"bodies": [piece]}));
    if let Some(fields) = removed.as_object_mut() {
        let label = format!("{} remove", name(source).unwrap_or("Split"));
        fields.insert("name".to_owned(), json!(label));
    }
    Ok(removed)
}

fn split_bodies(source: &Value, definition: &Value, ctx: &mut Context) -> Result<Value, String> {
    let selection = definition.get("targets").unwrap_or(&Value::Null);
    let all = keeps_all(definition);
    let targets = if selection.get("kind").and_then(Value::as_str) == Some("only_body") {
        let names: std::collections::BTreeSet<_> = ctx
            .named_bodies
            .iter()
            .map(|(_, name)| name.clone())
            .chain(ctx.generated_bodies.iter().map(|(_, name)| name.clone()))
            .collect();
        if ctx.unnamed() || names.len() != 1 {
            return Err("its split target is not the only earlier named body".into());
        }
        names.into_iter().collect::<Vec<_>>()
    } else {
        match consumed_target(source, selection, ctx)? {
            Some(name) => vec![name],
            // Only for splits that stopped the history before; every other one keeps its outcome.
            None => match body_by_id(source, selection, ctx).filter(|_| all) {
                Some(name) => vec![name],
                None => body_names(source, selection, ctx)?,
            },
        }
    };
    let target = match targets.as_slice() {
        [target] => target.clone(),
        _ => return Err("splitting several bodies at once is not supported yet".to_owned()),
    };
    let given_name = source_name(&target, ctx).filter(|_| all);
    // The name the body is shown by, which an earlier split may have asked for.
    let shown = given_name
        .clone()
        .or_else(|| {
            let mut known = ctx.split_names.iter().filter(|_| all);
            known
                .find(|name| name.made == target)
                .map(|name| name.given.clone())
        })
        .unwrap_or_else(|| target.clone());
    let tool = definition.get("tool").unwrap_or(&Value::Null);
    // The source states this only for a face tool whose "Extend Splitting Tool" is on.
    let extend = definition.get("extend").and_then(Value::as_bool) == Some(true);
    let (origin, normal) = match tool.get("kind").and_then(Value::as_str) {
        Some("plane") => plane_tool(tool, ctx, "splitting plane")?,
        Some("faces") => face_tool(
            source,
            tool.get("value").unwrap_or(&Value::Null),
            ctx,
            "a body",
        )
        .map_err(|why| {
            if extend {
                format!("{why}; with \"Extend Splitting Tool\" on, only flat faces on one plane are supported; the final shape is kept")
            } else {
                why
            }
        })?,
        _ => return Err("its splitting tool is not resolved".to_owned()),
    };
    let kept_side = match definition.get("kept").filter(|v| !v.is_null()) {
        None => None,
        Some(kept) if kept.get("kind").and_then(Value::as_str) == Some("all") => None,
        Some(kept) if kept.get("kind").and_then(Value::as_str) == Some("side") => {
            if ctx.target_version < crate::SolidCraftVersion::V0_69_0 {
                return Err("keeping one split side needs SolidCraft 0.69 or newer".into());
            }
            let flag = kept
                .pointer("/value/side/value")
                .and_then(Value::as_bool)
                .filter(|_| {
                    kept.pointer("/value/side/kind").and_then(Value::as_str) == Some("literal")
                })
                .ok_or("its split kept side is not a literal Boolean")?;
            // CADIR design/ops/body.rs: true means the OTHER side of the normal.
            Some(!flag)
        }
        _ => return Err("its split kept pieces are not supported yet".into()),
    };
    let mut outputs: Vec<String> = source
        .get("outputs")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect();
    // One piece can keep the id of the body that was split, so the split did not make it. When
    // the pieces are not stated, that holds where the outputs name the other piece alone.
    let split = selected_id(selection).filter(|id| {
        (all || (kept_side.is_none() && outputs.len() == 1)) && ctx.row("bodies", id).is_some()
    });
    let made = outputs.len();
    if let Some(id) = split.filter(|id| !outputs.iter().any(|out| out == id)) {
        outputs.push(id.to_owned());
    }
    // The outputs leave out a piece that a later feature changes or consumes; the bodies of the
    // split's own result state do not.
    let changed = ctx
        .arena("feature_result_topologies")
        .iter()
        .filter(|state| {
            state.get("output_of").is_some() && state.get("output_of") == source.get("id")
        })
        .filter_map(|state| state.get("members").and_then(Value::as_array))
        .flatten()
        .filter(|member| member.get("kind").and_then(Value::as_str) == Some("body"))
        .filter_map(|member| member.get("id").and_then(Value::as_str));
    let mut results: std::collections::BTreeSet<String> = outputs
        .iter()
        .cloned()
        .chain(changed.map(str::to_owned))
        .collect();
    let pieces = if all { results.len() } else { outputs.len() };
    let sides: Vec<Option<bool>> = outputs
        .iter()
        .map(|body| side(ctx, body, origin, normal))
        .collect();
    let kept = outputs
        .iter()
        .zip(&sides)
        .find(|(_, side)| **side == Some(true));
    let cut = outputs
        .iter()
        .zip(&sides)
        .find(|(_, side)| **side == Some(false));
    // Turn the plane round when the source left the split body, or without its id the body's
    // name, behind it.
    let on = |front: bool| {
        let sides = outputs.iter().zip(&sides);
        sides.filter(move |(_, side)| **side == Some(front))
    };
    let is_split = |front: bool| on(front).any(|(body, _)| Some(body.as_str()) == split);
    let is_named = |front: bool| {
        on(front).any(|(body, _)| {
            ctx.row("bodies", body)
                .and_then(|row| row.get("name"))
                .and_then(Value::as_str)
                == Some(shown.as_str())
        })
    };
    let behind = match (is_split(true), is_split(false)) {
        (true, false) => false,
        (false, true) => true,
        _ => is_named(false) && !is_named(true),
    };
    let turned = all && behind;
    let (kept, cut, normal) = if turned {
        (cut, kept, normal.map(|v| 0.0 - v))
    } else {
        (kept, cut, normal)
    };
    let plane = plane(origin, normal)?;
    // An extended flat face cuts along its whole plane. One that is not extended cuts only as
    // far as it reaches: two unchanged pieces with flat sides, one on each side of the plane,
    // show that it cut as the plane does; otherwise SolidCraft has to confirm the result.
    let by_faces = tool.get("kind").and_then(Value::as_str) == Some("faces");
    let apart = pieces == 2
        && made == 2
        && kept.is_some()
        && cut.is_some()
        && outputs.iter().all(|body| flat_sided(ctx, body));
    let unproven = all && by_faces && !extend && !apart;
    if unproven {
        ctx.topological_replay_required = true;
    }
    // The one body the selection names, in whichever form it does.
    let picked = selected_id(selection).or_else(|| match members(selection).ok()?.as_slice() {
        [id] => id.as_str(),
        _ => None,
    });
    let beyond = unproven
        && picked
            .zip(tool.pointer("/value/value"))
            .and_then(|(body, faces)| {
                super::face_profile::plane_cuts_beyond(source, faces, body, (origin, normal), ctx)
            })
            == Some(true);
    results.extend(picked.map(str::to_owned));
    // Only one piece can be named, so which it is has to be sure.
    let base = cut
        .filter(|_| !all || pieces == 2)
        .and_then(|(body, _)| ctx.row("bodies", body))
        .and_then(|row| row.get("name"))
        .and_then(Value::as_str)
        .filter(|name| !name.trim().is_empty() && *name != target && *name != shown)
        .map_or_else(|| format!("{shown} (split)"), str::to_owned);
    let mut piece = base.clone();
    let mut n = 2;
    while ctx.body_name_taken(&piece) {
        piece = format!("{base} ({n})");
        n += 1;
    }
    let prior: Vec<String> = ctx
        .named_bodies
        .iter()
        .filter(|(_, name)| *name == target)
        .map(|(id, _)| id.clone())
        .collect();
    let prior_generated: Vec<(String, String)> = ctx
        .generated_bodies
        .iter()
        .filter(|(_, name)| *name == target)
        .map(|(id, _)| id.clone())
        .collect();
    ctx.named_bodies.retain(|(_, name)| *name != target);
    ctx.generated_bodies.retain(|(_, name)| *name != target);
    match (outputs.len(), pieces, kept, cut) {
        (2, 2, Some((kept, _)), Some((cut, _))) => {
            ctx.named_bodies.push((kept.clone(), target.clone()));
            ctx.named_bodies.push((cut.clone(), piece.clone()));
        }
        // The bodies still named are not all there are.
        _ if all => ctx.unnamed_bodies = true,
        _ => {}
    }
    let out = feature(
        source,
        ctx,
        "split",
        json!({"body": target, "plane": plane, "body_names": [piece]}),
    );
    if let Some(id) = out.get("id").and_then(Value::as_u64).filter(|_| beyond) {
        ctx.splits_beyond_tool.insert(id, results);
    }
    if let (Some(given), Some(feature)) = (given_name, out.get("id").and_then(Value::as_u64)) {
        ctx.split_names.push(super::SplitName {
            feature,
            made: target.clone(),
            given,
        });
    }
    if let Some(positive) = kept_side {
        let (keep, discard) = if positive {
            (&target, &piece)
        } else {
            (&piece, &target)
        };
        ctx.named_bodies.retain(|(_, name)| name != discard);
        ctx.generated_bodies.retain(|(_, name)| name != discard);
        // One piece is left, so it is the target: it keeps a name even when its outputs
        // do not say which side it lies on.
        if !ctx.named_bodies.iter().any(|(_, name)| name == keep) {
            match outputs.as_slice() {
                [output] => ctx.named_bodies.push((output.clone(), keep.clone())),
                _ => ctx
                    .named_bodies
                    .extend(prior.into_iter().map(|id| (id, keep.clone()))),
            }
        }
        ctx.generated_bodies
            .extend(prior_generated.into_iter().map(|id| (id, keep.clone())));
        ctx.extra.push(out);
        Ok(feature(source, ctx, "remove", json!({"bodies":[discard]})))
    } else {
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_combine_refuses_one_body_as_target_and_tool() {
        let model = json!({});
        let mut ctx = Context::testing(&model);
        ctx.named_bodies.push(("body".into(), "Block".into()));
        let body = json!({"kind": "bodies", "value": ["body"]});
        let definition = json!({"operands": {"target": body, "tools": body}, "op": "join"});
        let error = combine(&json!({}), &definition, &mut ctx).unwrap_err();
        assert!(error.contains("both the target and a tool"), "{error}");
    }

    /// The step before the Combine belongs to another component, so this part has no name for
    /// the body it made. The stored states show the Combine using that body up.
    #[test]
    fn a_tool_another_component_made_is_imported_as_the_combine_used_it() {
        use crate::testing::{cube, design_feature, designed, native_operation};
        let mut source = designed(
            cube(),
            vec![
                design_feature(1, "Before", native_operation()),
                design_feature(2, "Join", native_operation()),
            ],
            vec![],
            vec![],
        );
        let mut wire = dutchman_core::ir_wire::to_value(&source.ir).unwrap();
        let scope = wire["design"]["scopes"][0]["definition"].clone();
        let after = wire["geometry"].clone();
        let tool: Value =
            serde_json::from_str(&after.to_string().replace("f3d:brep:", "f3d:tool:")).unwrap();
        let mut before = after.clone();
        for (arena, rows) in tool.as_object().unwrap() {
            if let (Some(rows), Some(held)) = (rows.as_array(), before[arena].as_array_mut()) {
                held.extend(rows.iter().cloned());
            }
        }
        wire["design"]["evaluations"] = json!([(1, before), (2, after)].map(|(n, records)| json!({
            "id":format!("test:design:evaluation#{n}"), "scope":scope, "status":"current",
            "of":{"kind":"state","value":{"kind":"after","value":{"kind":"feature","value":format!("test:design:feature#{n}")}}},
            "content":{"base":{"kind":"empty"},"delta":{"records":records,"removed":[],"names":[],"owners":{},"members":{},"instance_bodies":[],"poses":[]}}
        })));
        *source.ir = dutchman_core::ir_wire::from_str(&wire.to_string()).unwrap();
        let id = "test:design:feature#2";
        let states = dutchman_core::design_history::states::StateIndex::new(&source.ir);
        let input = states.input_topology(id).unwrap();
        let (cube, tool) = ("f3d:brep:entity#1", "f3d:tool:entity#1");
        let row = json!({"id": id, "name": "Join", "ordinal": 2, "outputs": []});
        let operand = |body: &str| json!({"kind": "historical", "value": {"state": input["id"], "bodies": [body]}});
        let join = |tool: &str, keep: bool| {
            json!({"operands": {"target": operand(cube), "tools": operand(tool)},
                "op": "join", "keep_tools": keep})
        };
        let model = json!({"feature_input_topologies": [input.clone()]});
        let start = |model| {
            let mut ctx = Context::testing(model);
            ctx.set_source(&source);
            ctx.named_bodies.push((cube.into(), "Seed body".into()));
            ctx
        };

        let mut ctx = start(&model);
        let mapped = combine(&row, &join(tool, false), &mut ctx).unwrap();
        let [import] = ctx.extra.as_slice() else {
            panic!("{:?}", ctx.extra)
        };
        assert_eq!(import["type"], "import");
        assert!(import["_step"].as_str().unwrap().contains("ISO-10303-21"));
        assert_eq!(mapped["target"], "Seed body");
        assert_eq!(mapped["tools"], import["body_names"]);
        assert_ne!(mapped["tools"][0], mapped["target"]);
        // The report says once that the tool is a stored shape.
        let mut fields = import.as_object().unwrap().clone();
        let mut report = dutchman_core::Report::default();
        let mut note =
            || super::super::base::report_tool_import(&mut fields, "feature", &mut report);
        assert_eq!(note(), import["id"].as_u64());
        assert_eq!(note(), None);
        let [loss] = report.losses() else {
            panic!("{:?}", report.losses())
        };
        assert_eq!(loss.code.as_deref(), Some("history/combine-tool-imported"));
        // The history stays hidden until a replay confirms it, and the tool is gone after it.
        assert!(ctx.topological_replay_required);
        assert_eq!(
            ctx.named_bodies,
            vec![(cube.to_owned(), "Seed body".to_owned())]
        );

        // One body in both places is still refused, and so is a tool the step keeps.
        let error = combine(&row, &join(cube, false), &mut start(&model)).unwrap_err();
        assert!(error.contains("both the target and a tool"), "{error}");
        let mut ctx = start(&model);
        assert!(combine(&row, &join(tool, true), &mut ctx).is_err());
        assert!(ctx.extra.is_empty());

        // With a body without a name in this part, the tool could be that one.
        for mirrored in [false, true] {
            let mut ctx = start(&model);
            if mirrored {
                ctx.unnamed_mirror_copies.push("mirror".into());
            } else {
                ctx.unnamed_bodies = true;
            }
            assert!(combine(&row, &join(tool, false), &mut ctx).is_err());
            assert!(ctx.extra.is_empty());
        }

        // Bodies one step made together, taken all at once beside the other component's tool.
        let mut wide = input.clone();
        wide["bodies"] = json!([cube, tool, "g1", "g2"]);
        let step = |id: &str, ordinal: u64, kind: &str, value: Value| {
            json!({"id": id, "ordinal": ordinal, "name": id,
                "definition": {"kind": "operation", "value": {"kind": kind, "value": value}}})
        };
        let all = |tools: &[&str]| {
            json!({"operands": {"target": operand(cube), "tools":
                {"kind": "historical", "value": {"state": input["id"], "bodies": tools}}},
                "op": "join", "keep_tools": false})
        };
        let maker = step("many", 1, "extrude", json!({}));
        let grouped = json!({"feature_input_topologies": [wide], "features":
            [maker.clone(), step(id, 2, "combine", all(&["g1", "g2", tool]))]});
        let formed = |ctx: &mut Context| {
            super::super::body_groups::form(&maker, &["g1", "g2"], ctx).unwrap()
        };
        let mut ctx = start(&grouped);
        let names = formed(&mut ctx);
        let mapped = combine(&row, &all(&["g1", "g2", tool]), &mut ctx).unwrap();
        let imported = ctx.extra[0]["body_names"][0].clone();
        assert_eq!(mapped["tools"], json!([names[0], names[1], imported]));
        assert!(!names.iter().any(|name| imported == json!(name)));
        // While the group is held back, one of its bodies could be the tool.
        let mut ctx = start(&grouped);
        formed(&mut ctx);
        assert!(combine(&row, &all(&[tool]), &mut ctx).is_err());
        assert!(ctx.extra.is_empty() && ctx.unnamed());

        // A step of this part made it: importing it would leave it there twice.
        let model = json!({"feature_input_topologies": [input], "features": [
            {"id": "maker", "name": "Maker", "ordinal": 1, "outputs": [tool]}]});
        let mut ctx = start(&model);
        assert!(combine(&row, &join(tool, false), &mut ctx).is_err());
        assert!(ctx.extra.is_empty());
    }

    /// The final design holds the mirrored body under another shape, so the mirror states no
    /// outputs: only the states before and after it show one body that gained faces.
    #[test]
    fn a_mirror_joins_when_its_states_show_one_body_that_gained_faces() {
        use crate::testing::{cube, design_feature, designed, native_operation};
        for joins in [true, false] {
            let mut source = designed(
                cube(),
                vec![
                    design_feature(1, "Seed", native_operation()),
                    design_feature(2, "Mirror", native_operation()),
                ],
                vec![],
                vec![],
            );
            let mut wire = dutchman_core::ir_wire::to_value(&source.ir).unwrap();
            let scope = wire["design"]["scopes"][0]["definition"].clone();
            let before = wire["geometry"].clone();
            let mut after = before.clone();
            if joins {
                let mut face = after["faces"][0].clone();
                face["id"] = json!("synthetic:cube:face#mirrored");
                after["faces"].as_array_mut().unwrap().push(face);
            }
            wire["design"]["evaluations"] = json!([(1, before), (2, after)].map(|(n, records)| json!({
                "id":format!("test:design:evaluation#{n}"), "scope":scope, "status":"current",
                "of":{"kind":"state","value":{"kind":"after","value":{"kind":"feature","value":format!("test:design:feature#{n}")}}},
                "content":{"base":{"kind":"empty"},"delta":{"records":records,"removed":[],"names":[],"owners":{},"members":{},"instance_bodies":[],"poses":[]}}
            })));
            *source.ir = dutchman_core::ir_wire::from_str(&wire.to_string()).unwrap();
            let id = "test:design:feature#2";
            let states = dutchman_core::design_history::states::StateIndex::new(&source.ir);
            let input = states.input_topology(id).unwrap();
            let seed = json!({"kind": "historical", "value": {
                "state": input["id"], "bodies": input["bodies"]}});
            let model = json!({"feature_input_topologies": [input]});
            let mut ctx = Context::testing(&model);
            ctx.set_source(&source);
            // The seed is known only as what its extrude made.
            ctx.generated_bodies
                .push((("maker".into(), "local".into()), "Body 1".into()));
            let point = |v: [f64; 3]| json!({"x": v[0], "y": v[1], "z": v[2]});
            let definition = json!({"seeds": [{"kind": "bodies", "value": seed}],
                "pattern": {"kind": "mirror", "plane_origin": point([0.0; 3]),
                    "plane_normal": point([0.0, 1.0, 0.0])}});
            let row = json!({"id": id, "name": "Mirror", "outputs": []});
            let mapped = mirror(&row, &definition, &mut ctx).unwrap();
            assert_eq!(mapped["bodies"], json!(["Body 1"]));
            assert_eq!(mapped["combine"], json!(joins));
        }
    }

    #[test]
    fn a_split_takes_a_datum_or_an_origin_plane() {
        let model = json!({});
        let source = json!({"id": "split", "name": "Split1", "outputs": []});
        let split_by = |tool: Value, planes: &[(&str, [f64; 3])]| {
            let mut ctx = Context::testing(&model);
            ctx.named_bodies.push(("body".into(), "Block".into()));
            for (id, origin) in planes {
                ctx.planes.insert(
                    (*id).to_owned(),
                    super::super::datum::Frame {
                        origin: *origin,
                        normal: [1.0, 0.0, 0.0],
                        x: [0.0, 1.0, 0.0],
                    },
                );
            }
            let definition = json!({"targets": {"kind": "bodies", "value": ["body"]},
                "tool": {"kind": "plane", "value": tool}});
            split(&source, &definition, &mut ctx)
        };
        let datum = json!({"plane": "p"});
        let out = split_by(datum.clone(), &[("p", [15.0, 0.0, 0.0])]).unwrap();
        assert_eq!(out["body"], "Block");
        assert_eq!(out["plane"]["plane"]["origin"], json!([15.0, 0.0, 0.0]));
        assert!(split_by(datum, &[])
            .unwrap_err()
            .contains("not an earlier resolved datum plane"));
        // XZ through the origin: its normal is Y, so the written axes span X and Z.
        let point = |v: [f64; 3]| json!({"x": v[0], "y": v[1], "z": v[2]});
        let frame = json!({"frame": {"origin": point([0.0; 3]),
            "normal": point([0.0, 1.0, 0.0]), "u_axis": point([1.0, 0.0, 0.0])}});
        let out = split_by(frame, &[]).unwrap();
        let written = &out["plane"]["plane"];
        let axis = |key: &str| {
            let v = written[key].as_array().unwrap();
            [0, 1, 2].map(|i| v[i].as_f64().unwrap())
        };
        assert_eq!(axis("origin"), [0.0; 3]);
        assert_eq!(cross(axis("x_dir"), axis("y_dir")), [0.0, 1.0, 0.0]);
        assert!(split_by(json!({"frame": {}}), &[])
            .unwrap_err()
            .contains("not placed"));
    }

    #[test]
    fn the_piece_that_keeps_the_name_lies_in_front_of_the_plane() {
        let row = |id: &str, name: &str| json!({"id": id, "name": name});
        let point = |x: f64| json!({"position": {"x": x, "y": 0.0, "z": 0.0}});
        let split_body = |front: &str, behind: &str, pieces: Value, id: &str, outputs: Value| {
            // One vertex stands for each piece: 5 mm in front of the plane, 5 mm behind it.
            let mut model = json!({"bodies": [row("front", front), row("behind", behind)],
                "regions": [], "faces": [], "vertices": [], "points": []});
            for (id, x) in [("front", 20.0), ("behind", 10.0)] {
                for (n, dx) in [(0, 0.0), (1, if x > 15.0 { -5.0 } else { 5.0 })] {
                    let mut at = point(x + dx);
                    at["id"] = json!(format!("{id}-p{n}"));
                    model["points"].as_array_mut().unwrap().push(at);
                    model["vertices"]
                        .as_array_mut()
                        .unwrap()
                        .push(json!({"id": format!("{id}-v{n}"), "point": format!("{id}-p{n}")}));
                }
            }
            for (at, id) in ["front", "behind"].into_iter().enumerate() {
                model["bodies"][at]["regions"] = json!([format!("{id}-v0"), format!("{id}-v1")]);
            }
            let mut ctx = Context::testing(&model);
            ctx.named_bodies.push((id.into(), "Base".into()));
            let source = json!({"id": "split", "outputs": outputs});
            let point = |v: [f64; 3]| json!({"x": v[0], "y": v[1], "z": v[2]});
            let definition = json!({"targets": {"kind": "bodies", "value": [id]},
                "pieces": pieces,
                "tool": {"kind": "plane", "value": {"frame": {"origin": point([15.0, 0.0, 0.0]),
                    "normal": point([1.0, 0.0, 0.0]), "u_axis": point([0.0, 1.0, 0.0])}}}});
            let out = split(&source, &definition, &mut ctx).unwrap();
            let axis = |key: &str| {
                let v = out["plane"]["plane"][key].as_array().unwrap();
                [0, 1, 2].map(|i| v[i].as_f64().unwrap())
            };
            (
                cross(axis("x_dir"), axis("y_dir"))[0],
                out["body_names"][0].as_str().unwrap().to_owned(),
                ctx.named_bodies,
            )
        };
        // A split that makes two new bodies.
        let split_into = |front: &str, behind: &str, pieces: Value| {
            split_body(front, behind, pieces, "before", json!(["front", "behind"]))
        };
        let names = |rows: [(&str, &str); 2]| rows.map(|(a, b)| (a.to_owned(), b.to_owned()));
        // Fusion keeps "Base" behind the plane here, so the written plane faces that way.
        let (normal, piece, named) = split_into("Base (1)", "Base", json!("all"));
        assert_eq!((normal, piece.as_str()), (-1.0, "Base (1)"));
        assert_eq!(named, names([("behind", "Base"), ("front", "Base (1)")]));
        let (normal, piece, named) = split_into("Base", "Base (1)", json!("all"));
        assert_eq!((normal, piece.as_str()), (1.0, "Base (1)"));
        assert_eq!(named, names([("front", "Base"), ("behind", "Base (1)")]));
        // A piece that keeps the id of the split body is that body, whatever it was named here,
        // and also when the split does not count as its maker.
        for outputs in [json!(["front", "behind"]), json!(["front"])] {
            let (normal, piece, named) =
                split_body("Lid (1)", "Lid", json!("all"), "behind", outputs);
            assert_eq!((normal, piece.as_str()), (-1.0, "Lid (1)"));
            assert_eq!(named, names([("behind", "Base"), ("front", "Lid (1)")]));
        }
        // Its id outweighs its name, and alone it still turns the plane.
        let front = split_body("Lid", "Base", json!("all"), "front", json!(["behind"]));
        assert_eq!(front.0, 1.0);
        let (normal, piece, named) = split_body("Lid", "Lid", json!("all"), "behind", json!([]));
        assert_eq!((normal, piece.as_str()), (-1.0, "Base (split)"));
        assert!(named.is_empty());
        // Names that don't tell the pieces apart, and a source that states no pieces.
        assert_eq!(split_into("Base", "Base", json!("all")).0, 1.0);
        assert_eq!(split_into("Base (1)", "Base", Value::Null).0, 1.0);
    }

    #[test]
    fn three_pieces_turn_the_plane_for_the_split_body_and_name_no_piece() {
        // The plane is X = 0. Each body has two vertices on its own side.
        let split_into = |bodies: &[(&str, f64)], outputs: Value, changed: Value| {
            let mut rows = json!({"bodies": [], "vertices": [], "points": [],
                "regions": [], "faces": []});
            let mut add = |arena: &str, row: Value| {
                rows[arena].as_array_mut().unwrap().push(row);
            };
            for (id, x) in bodies {
                let vertex = |n: usize| format!("{id}-v{n}");
                add(
                    "bodies",
                    json!({"id": id, "name": format!("Name {id}"), "regions": [vertex(0), vertex(1)]}),
                );
                for (n, x) in [*x, 2.0 * x].into_iter().enumerate() {
                    let point = format!("{id}-p{n}");
                    add("vertices", json!({"id": vertex(n), "point": point}));
                    add(
                        "points",
                        json!({"id": point, "position": {"x": x, "y": 0.0, "z": 0.0}}),
                    );
                }
            }
            rows["feature_result_topologies"] = json!([{"id": "r", "output_of": "split", "members": changed},
                    {"id": "o", "output_of": "other", "members": [{"kind": "body", "id": "x"}]}]);
            let mut ctx = Context::testing(&rows);
            ctx.named_bodies.push(("base".into(), "Base".into()));
            ctx.named_bodies.push(("other".into(), "Other".into()));
            let point = |v: [f64; 3]| json!({"x": v[0], "y": v[1], "z": v[2]});
            let definition = json!({"pieces": "all",
                "targets": {"kind": "bodies", "value": ["base"]},
                "tool": {"kind": "plane", "value": {"frame": {"origin": point([0.0; 3]),
                    "normal": point([1.0, 0.0, 0.0]), "u_axis": point([0.0, 1.0, 0.0])}}}});
            let source = json!({"id": "split", "outputs": outputs});
            let out = split(&source, &definition, &mut ctx).unwrap();
            assert_eq!(out["body"], "Base");
            let axis = |key: &str| {
                let v = out["plane"]["plane"][key].as_array().unwrap();
                [0, 1, 2].map(|i| v[i].as_f64().unwrap())
            };
            (
                cross(axis("x_dir"), axis("y_dir"))[0],
                out["body_names"][0].as_str().unwrap().to_owned(),
                ctx.named_bodies.len(),
                ctx.unnamed_bodies,
            )
        };
        // The split body is not among the outputs, and lies alone or beside another piece.
        for (base, a, b, normal) in [
            (-1.0, 1.0, 2.0, -1.0),
            (1.0, -1.0, -2.0, 1.0),
            (-1.0, -2.0, 1.0, -1.0),
            (1.0, 2.0, -1.0, 1.0),
        ] {
            let bodies = [("base", base), ("a", a), ("b", b)];
            for outputs in [json!(["a", "b"]), json!(["a", "b", "base"])] {
                assert_eq!(
                    split_into(&bodies, outputs, json!([])),
                    (normal, "Base (split)".to_owned(), 1, true),
                    "{bodies:?}"
                );
            }
        }
        // The outputs hold two pieces; a third, changed later, is only in the result state.
        let two = [("base", 1.0), ("a", -1.0)];
        let outputs = || json!(["base", "a"]);
        let third = json!([{"kind": "body", "id": "c"}]);
        assert_eq!(
            split_into(&two, outputs(), third),
            (1.0, "Base (split)".to_owned(), 1, true)
        );
        // Without it, or with a state of the same two, both are named.
        for state in [json!([]), json!([{"kind": "body", "id": "a"}])] {
            assert_eq!(
                split_into(&two, outputs(), state),
                (1.0, "Name a".to_owned(), 3, false)
            );
        }
    }

    #[test]
    fn a_face_split_is_written_on_the_body_that_holds_the_faces() {
        let at = |x: f64, y: f64, z: f64| json!({"x": x, "y": y, "z": z});
        let corners = [(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)];
        // The square top face of each of two boxes: T, whose extrude could only number it, and B.
        let mut edges = Vec::new();
        for (face, z) in [("t-top", 10.0), ("b-top", 30.0)] {
            for (n, (a, b)) in corners
                .iter()
                .zip(corners.iter().cycle().skip(1))
                .enumerate()
            {
                edges.push(
                    json!({"edge": format!("{face}-{n}"), "faces": [face], "supports": [],
                    "start": at(a.0, a.1, z), "end": at(b.0, b.1, z),
                    "interior": at((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0, z),
                    "tangent": at((b.0 - a.0) / 10.0, (b.1 - a.1) / 10.0, 0.0)}),
                );
            }
        }
        let split_on = |faces: Value, owners: Value, beside: bool| {
            let model = json!({"bodies": [{"id": "t", "name": "T"}, {"id": "b", "name": "B"}],
                "feature_input_topologies": [{"id": "s", "input_of": "split",
                    "bodies": ["t", "b"], "faces": ["t-top", "b-top"],
                    "face_owners": owners, "edge_geometry": edges}]});
            let mut ctx = Context::testing(&model);
            ctx.target_version = crate::SolidCraftVersion::V0_52_0;
            let made = ("extrude".to_owned(), "t".to_owned());
            ctx.generated_bodies.push((made, "Body 1".into()));
            if beside {
                ctx.named_bodies.push(("b".into(), "B".into()));
            }
            let definition = json!({"pieces": "all",
                "method": {"kind": "surface_intersection", "extend": true},
                "targets": {"kind": "historical", "value": {"state": "s", "faces": faces}},
                "tool": {"kind": "plane", "value": {"frame": {"origin": at(5.0, 0.0, 0.0),
                    "normal": at(1.0, 0.0, 0.0), "u_axis": at(0.0, 1.0, 0.0)}}}});
            let out = split_face(&json!({"id": "split"}), &definition, &mut ctx, &[])?;
            let names: Vec<_> = ctx
                .split_names
                .iter()
                .map(|name| (name.made.clone(), name.given.clone()))
                .collect();
            Ok::<_, String>((out["body"].clone(), names))
        };
        let owners = || json!([{"face": "t-top", "body": "t"}, {"face": "b-top", "body": "b"}]);
        let numbered = || (json!("Body 1"), vec![("Body 1".to_owned(), "T".to_owned())]);
        let on_t = split_on(json!(["t-top"]), owners(), true).unwrap();
        assert_eq!(on_t, numbered());
        let on_b = split_on(json!(["b-top"]), owners(), true).unwrap();
        assert_eq!(on_b, (json!("B"), Vec::new()));
        // The only live body needs no owner.
        let alone = split_on(json!(["t-top"]), json!([]), false).unwrap();
        assert_eq!(alone, numbered());
        // Faces of two bodies, and faces no body or two bodies hold.
        let twice = json!([{"face": "t-top", "body": "t"}, {"face": "t-top", "body": "b"}]);
        for (faces, owners) in [
            (json!(["t-top", "b-top"]), owners()),
            (json!(["t-top"]), json!([])),
            (json!(["t-top"]), twice),
        ] {
            assert!(split_on(faces, owners, true)
                .unwrap_err()
                .contains("not on a unique earlier named body"));
        }
    }

    #[test]
    fn a_second_split_names_its_piece_after_the_name_the_body_is_shown_by() {
        let model = json!({"bodies": [{"id": "t"}]});
        let split_again = |pieces: Value| {
            let mut ctx = Context::testing(&model);
            ctx.named_bodies.push(("t".into(), "Body 1".into()));
            ctx.split_names.push(super::super::SplitName {
                feature: 1,
                made: "Body 1".into(),
                given: "T".into(),
            });
            let point = |v: [f64; 3]| json!({"x": v[0], "y": v[1], "z": v[2]});
            let definition = json!({"pieces": pieces,
                "targets": {"kind": "bodies", "value": ["t"]},
                "tool": {"kind": "plane", "value": {"frame": {"origin": point([0.0; 3]),
                    "normal": point([1.0, 0.0, 0.0]), "u_axis": point([0.0, 1.0, 0.0])}}}});
            let out = split(&json!({"id": "split"}), &definition, &mut ctx).unwrap();
            assert_eq!(out["body"], "Body 1");
            out["body_names"][0].clone()
        };
        assert_eq!(split_again(json!("all")), "T (split)");
        assert_eq!(split_again(Value::Null), "Body 1 (split)");
    }

    #[test]
    fn a_face_that_may_end_inside_the_body_needs_a_replay() {
        let at = |x: f64, y: f64, z: f64| json!({"x": x, "y": y, "z": z});
        // A square tool face on x = 15, and result bodies with one vertex at each of two X.
        let corners = [(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)];
        let edges: Vec<Value> = corners
            .iter()
            .zip(corners.iter().cycle().skip(1))
            .enumerate()
            .map(|(n, (a, b))| {
                json!({"edge": format!("e{n}"), "faces": ["tool"], "supports": [],
                    "start": at(15.0, a.0, a.1), "end": at(15.0, b.0, b.1),
                    "interior": at(15.0, (a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0),
                    "tangent": at(0.0, (b.0 - a.0) / 10.0, (b.1 - a.1) / 10.0)})
            })
            .collect();
        // `side` is the face and the edge each result body has beside its vertices.
        let with = |tool: &str,
                    pieces: Value,
                    behind: [f64; 2],
                    side: [&str; 2],
                    outputs: Value| {
            let geometry = |kind: &str| json!({"id": kind, "geometry": {"value": {"kind": kind}}});
            let mut model = json!({"bodies": [], "regions": [],
                "faces": [{"id": "flat", "surface": "plane"}, {"id": "round", "surface": "cylinder"}],
                "surfaces": [geometry("plane"), geometry("cylinder")],
                "edges": [{"id": "straight", "carrier": {"curve": "line"}},
                    {"id": "bent", "carrier": {"curve": "circle"}}],
                "curves": [geometry("line"), geometry("circle")],
                "vertices": [], "points": [],
                "feature_input_topologies": [{"id": "s", "input_of": "split",
                    "faces": ["tool"], "edge_geometry": edges}]});
            for (id, ends) in [("front", [15.0, 20.0]), ("behind", behind)] {
                let vertex = |n: usize| format!("{id}-v{n}");
                let add = |model: &mut Value, arena: &str, row: Value| {
                    model[arena].as_array_mut().unwrap().push(row);
                };
                add(
                    &mut model,
                    "bodies",
                    json!({"id": id, "name": id,
                        "regions": [vertex(0), vertex(1), side[0], side[1]]}),
                );
                for (n, x) in ends.into_iter().enumerate() {
                    let point = format!("{id}-p{n}");
                    add(
                        &mut model,
                        "vertices",
                        json!({"id": vertex(n), "point": point}),
                    );
                    add(
                        &mut model,
                        "points",
                        json!({"id": point, "position": at(x, 0.0, 0.0)}),
                    );
                }
            }
            let mut ctx = Context::testing(&model);
            ctx.target_version = crate::SolidCraftVersion::V0_40_0;
            ctx.named_bodies.push(("before".into(), "Base".into()));
            let tool = if tool == "faces" {
                json!({"kind": "faces", "value": {"kind": "historical",
                    "value": {"state": "s", "faces": ["tool"]}}})
            } else {
                json!({"kind": "plane", "value": {"frame": {"origin": at(15.0, 0.0, 0.0),
                    "normal": at(1.0, 0.0, 0.0), "u_axis": at(0.0, 1.0, 0.0)}}})
            };
            let definition = json!({"targets": {"kind": "bodies", "value": ["before"]},
                "pieces": pieces, "tool": tool});
            let source = json!({"id": "split", "outputs": outputs});
            let out = split(&source, &definition, &mut ctx).unwrap();
            assert_eq!(out["body"], "Base");
            ctx.topological_replay_required
        };
        let both = || json!(["front", "behind"]);
        let replay = |tool: &str, pieces: Value, behind: [f64; 2]| {
            with(tool, pieces, behind, ["flat", "straight"], both())
        };
        let apart = [10.0, 15.0];
        // This piece reaches past the face, on the other side of its plane.
        let across = [10.0, 20.0];
        assert!(!replay("faces", json!("all"), apart));
        assert!(replay("faces", json!("all"), across));
        // A curved side can cross the plane between vertices that do not, and a piece the
        // split does not count as made is not known to be as the split left it.
        for side in [
            ["round", "straight"],
            ["flat", "bent"],
            ["straight", "straight"],
        ] {
            assert!(with("faces", json!("all"), apart, side, both()), "{side:?}");
        }
        let flat = ["flat", "straight"];
        assert!(with("faces", json!("all"), apart, flat, json!(["front"])));
        assert!(!with(
            "plane",
            json!("all"),
            apart,
            ["round", "bent"],
            both()
        ));
        // A plane has no end, and a source that states no pieces keeps its outcome.
        assert!(!replay("plane", json!("all"), across));
        assert!(!replay("faces", Value::Null, across));
    }

    #[test]
    fn a_plane_cuts_beyond_its_faces_where_a_straight_edge_crosses_it_outside_them() {
        type Point = [f64; 3];
        let at = |p: Point| json!({"x": p[0], "y": p[1], "z": p[2]});
        let middle = |a: Point, b: Point| [0usize, 1, 2].map(|n| (a[n] + b[n]) / 2.0);
        let sample = |id: String, face: &str, a: Point, b: Point, mid: Point| {
            let tangent = [0usize, 1, 2].map(|n| b[n] - a[n]);
            json!({"edge": id, "faces": [face], "supports": [],
                "start": at(a), "end": at(b), "interior": at(mid), "tangent": at(tangent)})
        };
        // A rectangle on x = 15 over `y` and `z`, as boundary edges of `face`.
        let ring = |face: &str, y: [f64; 2], z: [f64; 2]| -> Vec<Value> {
            let corners = [(y[0], z[0]), (y[1], z[0]), (y[1], z[1]), (y[0], z[1])];
            (0..4)
                .map(|n| {
                    let (from, to) = (corners[n], corners[(n + 1) % 4]);
                    let (a, b) = ([15.0, from.0, from.1], [15.0, to.0, to.1]);
                    sample(format!("{face}-{}-{n}", y[0]), face, a, b, middle(a, b))
                })
                .collect()
        };
        let input = |mut edges: Vec<Value>, side: Value| {
            edges.push(side);
            json!({"id": "s", "input_of": "split", "shell_complete": true,
                "bodies": ["before", "other"], "faces": ["tool", "second", "side"],
                "face_owners": [{"face": "tool", "body": "other"},
                    {"face": "second", "body": "other"}, {"face": "side", "body": "before"}],
                "edge_geometry": edges})
        };
        let judged = |input: &Value, tools: &[&str], body: &str| {
            let model = json!({"feature_input_topologies": [input]});
            let ctx = Context::testing(&model);
            let faces = json!({"state": "s", "faces": tools});
            let plane = ([15.0, 5.0, 5.0], [1.0, 0.0, 0.0]);
            let source = json!({"id": "split"});
            super::super::face_profile::crosses_beyond(input, &source, &faces, body, plane, &ctx)
        };
        let line = |a: Point, b: Point| sample("side".into(), "side", a, b, middle(a, b));
        // An edge along X at `y`, between two X.
        let along = |y: f64, from: f64, to: f64| line([from, y, 5.0], [to, y, 5.0]);
        let tool = || ring("tool", [0.0, 10.0], [0.0, 10.0]);
        let plain = |side: Value| judged(&input(tool(), side), &["tool"], "before").unwrap();
        // Beyond the face, in either direction.
        assert!(plain(along(30.0, 10.0, 20.0)));
        assert!(plain(along(30.0, 20.0, 10.0)));
        // Ends before the plane, ends on it, lies in it, crosses the face, crosses its boundary.
        assert!(!plain(along(30.0, 10.0, 14.0)));
        assert!(!plain(along(30.0, 10.0, 15.0)));
        assert!(!plain(line([15.0, 30.0, 0.0], [15.0, 30.0, 9.0])));
        assert!(!plain(along(5.0, 10.0, 20.0)));
        assert!(!plain(along(10.0, 10.0, 20.0)));
        // A curved edge is not judged, whatever its samples look like.
        let (a, b) = ([10.0, 30.0, 5.0], [20.0, 30.0, 5.0]);
        let bent = sample("side".into(), "side", a, b, [15.0, 30.0, 10.0]);
        assert!(!plain(bent));
        let mut wavy = along(30.0, 10.0, 20.0);
        wavy["curve_kind"] = json!("nurbs");
        assert!(!plain(wavy));
        // Another body's edge says nothing.
        let mut beyond = input(tool(), along(30.0, 10.0, 20.0));
        assert_eq!(judged(&beyond, &["tool"], "other"), Some(false));
        // An edge of another body that could not be sampled hides nothing here. Its face is
        // owned but no member of the state.
        beyond["shell_complete"] = json!(false);
        let unread = json!({"face": "unread", "body": "other"});
        beyond["face_owners"].as_array_mut().unwrap().push(unread);
        assert_eq!(judged(&beyond, &["tool"], "before"), Some(true));
        // A splitting face with such an edge has no known boundary.
        beyond["faces"] = json!(["second", "side"]);
        assert_eq!(judged(&beyond, &["tool"], "before"), None);
        // A hole of the face cuts nothing.
        let holed = |y: f64| {
            let edges = [tool(), ring("tool", [4.0, 6.0], [4.0, 6.0])].concat();
            judged(&input(edges, along(y, 10.0, 20.0)), &["tool"], "before")
        };
        assert_eq!(holed(5.0), Some(true));
        assert_eq!(holed(2.0), Some(false));
        // Two coplanar faces: on either of them, and between them.
        let two = |y: f64| {
            let edges = [tool(), ring("second", [20.0, 40.0], [0.0, 10.0])].concat();
            let input = input(edges, along(y, 10.0, 20.0));
            judged(&input, &["tool", "second"], "before")
        };
        assert_eq!(two(5.0), Some(false));
        assert_eq!(two(30.0), Some(false));
        assert_eq!(two(15.0), Some(true));
    }

    /// Right before the split, edges of the cube cross the plane of the tool's face beyond it. A
    /// state from before an earlier step shows the same edges, but they may be gone by then.
    #[test]
    fn a_split_is_not_marked_from_a_state_older_than_the_step_before_it() {
        use crate::testing::{cube, design_feature, designed, native_operation};
        fn shift(value: &mut Value, key: &str) {
            match value {
                Value::Object(fields) => {
                    for (name, child) in fields {
                        if name == key && child.get("x").is_some() {
                            child["x"] = json!(child["x"].as_f64().unwrap() + 5.0);
                            child["y"] = json!(child["y"].as_f64().unwrap() + 50.0);
                        } else {
                            shift(child, key);
                        }
                    }
                }
                Value::Array(rows) => rows.iter_mut().for_each(|row| shift(row, key)),
                _ => {}
            }
        }
        let steps = ["Seed", "Tool", "Split"];
        let features = (1u32..)
            .zip(steps)
            .map(|(n, name)| design_feature(n, name, native_operation()))
            .collect();
        let source = designed(cube(), features, vec![], vec![]);
        let wire = dutchman_core::ir_wire::to_value(&source.ir).unwrap();
        // The cube, and a second one beside it whose face on x = 5 is the tool.
        let mut records = wire["geometry"].clone();
        let mut tool: Value =
            serde_json::from_str(&records.to_string().replace("f3d:brep:", "f3d:tool:")).unwrap();
        for (arena, key) in [
            ("points", "position"),
            ("surfaces", "origin"),
            ("curves", "origin"),
        ] {
            shift(&mut tool[arena], key);
        }
        for (arena, rows) in tool.as_object().unwrap() {
            if let (Some(rows), Some(held)) = (rows.as_array(), records[arena].as_array_mut()) {
                held.extend(rows.iter().cloned());
            }
        }
        let id = "test:design:feature#3";
        let body = "f3d:brep:entity#1";
        for (stored_after, kind, marked) in [
            (2, "bodies", true),
            (2, "resolved", true),
            (1, "bodies", false),
        ] {
            let mut wire = wire.clone();
            let scope = wire["design"]["scopes"][0]["definition"].clone();
            wire["design"]["evaluations"] = json!([{
                "id": "test:design:evaluation#1", "scope": scope, "status": "current",
                "of": {"kind": "state", "value": {"kind": "after", "value": {"kind": "feature",
                    "value": format!("test:design:feature#{stored_after}")}}},
                "content": {"base": {"kind": "empty"}, "delta": {"records": records.clone(),
                    "removed": [], "names": [], "owners": {}, "members": {},
                    "instance_bodies": [], "poses": []}}}]);
            let mut source = source.clone();
            *source.ir = dutchman_core::ir_wire::from_str(&wire.to_string()).unwrap();
            let states = dutchman_core::design_history::states::StateIndex::new(&source.ir);
            let input = states.input_topology(id).unwrap();
            let edges = input["edge_geometry"].as_array().unwrap();
            let on_plane = |face: &Value| {
                let mut beside = edges
                    .iter()
                    .filter(|edge| edge["faces"].as_array().unwrap().contains(face));
                beside.all(|edge| {
                    let at = |end: &str| edge[end]["x"].as_f64().unwrap();
                    (at("start") - 5.0).abs() < 1e-9 && (at("end") - 5.0).abs() < 1e-9
                })
            };
            let faces = input["faces"].as_array().unwrap();
            let face = faces.iter().find(|face| on_plane(face)).unwrap();

            let model = json!({"feature_input_topologies": [input.clone()]});
            let mut ctx = Context::testing(&model);
            ctx.set_source(&source);
            ctx.target_version = crate::SolidCraftVersion::V0_52_0;
            ctx.named_bodies.push((body.into(), "Seed body".into()));
            let picked = if kind == "resolved" {
                json!({"bodies": [body]})
            } else {
                json!([body])
            };
            let definition = json!({"pieces": "all", "targets": {"kind": kind, "value": picked},
                "tool": {"kind": "faces", "value": {"kind": "historical",
                    "value": {"state": input["id"], "faces": [face]}}}});
            let row = json!({"id": id, "name": "Split", "outputs": ["front", "behind"]});
            split(&row, &definition, &mut ctx).unwrap();
            assert_eq!(
                !ctx.splits_beyond_tool.is_empty(),
                marked,
                "state after step {stored_after}, {kind}"
            );
        }
    }

    #[test]
    fn an_extended_flat_face_splits_along_its_plane_whatever_the_pieces() {
        let at = |x: f64, y: f64, z: f64| json!({"x": x, "y": y, "z": z});
        // A square tool face on x = 15 that ends at y = 10; the pieces reach y = 30.
        let corners = [(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)];
        let edges: Vec<Value> = corners
            .iter()
            .zip(corners.iter().cycle().skip(1))
            .enumerate()
            .map(|(n, (a, b))| {
                json!({"edge": format!("e{n}"), "faces": ["tool"], "supports": [],
                    "start": at(15.0, a.0, a.1), "end": at(15.0, b.0, b.1),
                    "interior": at(15.0, (a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0),
                    "tangent": at(0.0, (b.0 - a.0) / 10.0, (b.1 - a.1) / 10.0)})
            })
            .collect();
        let geometry = |kind: &str| json!({"id": kind, "geometry": {"value": {"kind": kind}}});
        // Each result body has one face of the kind `side` and two vertices, at its X ends.
        // `lift` raises one corner of the tool face off its plane.
        let split_with = |pieces: &[(&str, [f64; 2])], side: &str, extend: bool, lift: f64| {
            let mut model = json!({"bodies": [], "regions": [], "vertices": [], "points": [],
                "faces": [{"id": "flat", "surface": "plane"}, {"id": "round", "surface": "cylinder"}],
                "surfaces": [geometry("plane"), geometry("cylinder")],
                "feature_input_topologies": [{"id": "s", "input_of": "split",
                    "faces": ["tool"], "edge_geometry": edges}]});
            for (id, ends) in pieces {
                let mut held = vec![json!(side)];
                for (n, x) in ends.iter().enumerate() {
                    let (vertex, point) = (format!("{id}-v{n}"), format!("{id}-p{n}"));
                    for (arena, row) in [
                        ("vertices", json!({"id": vertex, "point": point})),
                        (
                            "points",
                            json!({"id": point, "position": at(*x, 30.0, 0.0)}),
                        ),
                    ] {
                        model[arena].as_array_mut().unwrap().push(row);
                    }
                    held.push(json!(vertex));
                }
                let row = json!({"id": id, "name": id, "regions": held});
                model["bodies"].as_array_mut().unwrap().push(row);
            }
            if lift != 0.0 {
                let edges = &mut model["feature_input_topologies"][0]["edge_geometry"];
                edges[1]["end"]["x"] = json!(15.0 + lift);
                edges[2]["start"]["x"] = json!(15.0 + lift);
            }
            let mut ctx = Context::testing(&model);
            ctx.target_version = crate::SolidCraftVersion::V0_40_0;
            ctx.named_bodies.push(("before".into(), "Base".into()));
            let definition = json!({"pieces": "all", "extend": extend,
                "targets": {"kind": "bodies", "value": ["before"]},
                "tool": {"kind": "faces", "value": {"kind": "historical",
                    "value": {"state": "s", "faces": ["tool"]}}}});
            let outputs: Vec<&str> = pieces.iter().map(|(id, _)| *id).collect();
            let source = json!({"id": "split", "outputs": outputs});
            split(&source, &definition, &mut ctx).map(|out| {
                assert_eq!(out["plane"]["plane"]["origin"][0], json!(15.0));
                ctx.topological_replay_required
            })
        };
        // The face ends short of two plain pieces.
        let two = [("front", [15.0, 20.0]), ("behind", [10.0, 15.0])];
        assert_eq!(split_with(&two, "flat", true, 0.0), Ok(false));
        // Two posts cut off a base: three pieces.
        let posts = [
            ("left", [15.0, 20.0]),
            ("right", [15.0, 25.0]),
            ("base", [10.0, 15.0]),
        ];
        assert_eq!(split_with(&posts, "flat", true, 0.0), Ok(false));
        // A curved piece, and one the plane leaves on both sides of itself.
        assert_eq!(split_with(&two, "round", true, 0.0), Ok(false));
        let across = [("front", [15.0, 20.0]), ("behind", [10.0, 20.0])];
        assert_eq!(split_with(&across, "flat", true, 0.0), Ok(false));
        // Not extended, the face may have cut less than its plane: SolidCraft has to confirm.
        assert_eq!(split_with(&across, "flat", false, 0.0), Ok(true));
        assert_eq!(split_with(&posts, "flat", false, 0.0), Ok(true));
        // A face that is not flat has no plane to extend along.
        let why = split_with(&two, "flat", true, 2.0).unwrap_err();
        assert!(why.contains("\"Extend Splitting Tool\" on"), "{why}");
        assert!(why.contains("the final shape is kept"), "{why}");
        let off = split_with(&two, "flat", false, 2.0).unwrap_err();
        assert!(!off.contains("Extend Splitting Tool"), "{off}");
    }

    #[test]
    fn only_a_split_that_states_its_pieces_names_or_finds_a_body_anew() {
        // An extrude could only number the body, and the state before the split holds two.
        let model = json!({"bodies": [{"id": "t", "name": "T"}, {"id": "b", "name": "B"}],
            "feature_input_topologies": [
                {"id": "s", "input_of": "split", "bodies": ["t", "b"]},
                {"id": "one", "input_of": "split", "bodies": ["t"]}]});
        let point = |v: [f64; 3]| json!({"x": v[0], "y": v[1], "z": v[2]});
        let split_by = |state: &str, pieces: Value, beside: bool| {
            let mut ctx = Context::testing(&model);
            let made = ("extrude".to_owned(), "t".to_owned());
            ctx.generated_bodies.push((made, "Body 1".into()));
            if beside {
                ctx.named_bodies.push(("b".into(), "B".into()));
            }
            let definition = json!({"pieces": pieces,
                "targets": {"kind": "historical", "value": {"state": state, "bodies": ["t"]}},
                "tool": {"kind": "plane", "value": {"frame": {"origin": point([0.0; 3]),
                    "normal": point([1.0, 0.0, 0.0]), "u_axis": point([0.0, 1.0, 0.0])}}}});
            let out = split(&json!({"id": "split"}), &definition, &mut ctx)?;
            let names: Vec<_> = ctx
                .split_names
                .iter()
                .map(|name| (name.made.clone(), name.given.clone()))
                .collect();
            Ok::<_, String>((out["body"].clone(), out["body_names"][0].clone(), names))
        };
        let (body, piece, names) = split_by("s", json!("all"), true).unwrap();
        assert_eq!((body, piece), (json!("Body 1"), json!("T (split)")));
        assert_eq!(names, [("Body 1".to_owned(), "T".to_owned())]);
        // The extrude's result lists the picked body's id, so it is found by that id, but a
        // split that does not state its pieces gives it no new name.
        let (body, piece, names) = split_by("s", Value::Null, true).unwrap();
        assert_eq!((body, piece), (json!("Body 1"), json!("Body 1 (split)")));
        assert!(names.is_empty());
        let (body, piece, names) = split_by("one", Value::Null, false).unwrap();
        assert_eq!((body, piece), (json!("Body 1"), json!("Body 1 (split)")));
        assert!(names.is_empty());
    }

    #[test]
    fn a_body_of_a_state_with_several_is_picked_by_its_id() {
        let state = |bodies: Value| json!({"id": "s", "input_of": "split", "bodies": bodies});
        let pick = json!({"kind": "historical", "value": {"state": "s", "bodies": ["t"]}});
        let source = json!({"id": "split"});
        let picked = |bodies: Value, named: &[(&str, &str)], made: &[(&str, &str)]| {
            let model = json!({"feature_input_topologies": [state(bodies)]});
            let mut ctx = Context::testing(&model);
            for (id, name) in named {
                ctx.named_bodies.push(((*id).into(), (*name).into()));
            }
            for (id, name) in made {
                ctx.generated_bodies
                    .push((("extrude".into(), (*id).into()), (*name).into()));
            }
            body_by_id(&source, &pick, &ctx)
        };
        let two = || json!(["t", "b"]);
        let found = picked(two(), &[("b", "B")], &[("t", "T")]);
        assert_eq!(found.as_deref(), Some("T"));
        // An earlier cut left a third body, or a join left one body fewer than names.
        assert!(picked(json!(["t", "b", "c"]), &[("b", "B")], &[("t", "T")]).is_none());
        assert!(picked(two(), &[("b", "B"), ("c", "C")], &[("t", "T")]).is_none());
        assert!(picked(two(), &[("b", "T")], &[("t", "T")]).is_none());
    }

    #[test]
    fn a_several_body_state_resolves_a_body_by_the_one_step_that_made_it() {
        // Two blocks, a step that changes the first one, then a cut of the first one only.
        let step = |id: &str, ordinal: u64, outputs: Value| json!({"id": id, "ordinal": ordinal, "outputs": outputs});
        let made = |by: &str, bodies: &[&str]| {
            let members: Vec<Value> = bodies
                .iter()
                .map(|id| json!({"kind": "body", "id": id}))
                .collect();
            json!({"id": format!("r:{by}"), "output_of": by, "members": members})
        };
        let model = |results: Value| {
            json!({"features": [step("f:one", 1, json!(["end-one"])),
                    step("f:two", 2, json!(["end-two"])), step("f:change", 3, json!([])),
                    step("f:cut", 4, json!([]))],
                "bodies": [{"id": "end-one"}, {"id": "end-two"}],
                "feature_input_topologies": [
                    {"id": "s:change", "input_of": "f:change", "bodies": ["one", "two"]},
                    {"id": "s:cut", "input_of": "f:cut", "bodies": ["one", "two"]}],
                "feature_result_topologies": results})
        };
        let picked = |model: &Value, body: &str| {
            let mut ctx = Context::testing(model);
            for (step, body, name) in [
                ("f:one", "end-one", "Body 1"),
                ("f:two", "end-two", "Body 2"),
            ] {
                ctx.feature_names.insert(step.into(), step.into());
                ctx.named_bodies.push((body.into(), name.into()));
            }
            let selection = json!({"kind": "historical",
                "value": {"state": "s:cut", "bodies": [body], "native": "n"}});
            input_state_body(&json!({"id": "f:cut", "ordinal": 4}), &selection, &ctx)
                .map(|names| names.into_iter().map(|(_, name)| name).collect::<Vec<_>>())
        };
        // The changing step lists the body it already had, so it didn't make it.
        let known = model(json!([
            made("f:one", &["one"]),
            made("f:two", &["two"]),
            made("f:change", &["one"])
        ]));
        assert_eq!(picked(&known, "one").unwrap(), ["Body 1"]);
        assert_eq!(picked(&known, "two").unwrap(), ["Body 2"]);
        // Two possible makers, or none, prove nothing.
        let twice = model(json!([made("f:one", &["one"]), made("f:two", &["one"])]));
        assert!(picked(&twice, "one")
            .unwrap_err()
            .contains("several bodies"));
        let never = model(json!([made("f:two", &["two"])]));
        assert!(picked(&never, "one")
            .unwrap_err()
            .contains("several bodies"));
    }

    #[test]
    fn a_cut_picks_one_or_two_of_three_live_bodies_by_what_made_each() {
        let ids = ["one", "two", "three"];
        let members = |bodies: &[&str]| -> Vec<Value> {
            bodies
                .iter()
                .map(|id| json!({"kind": "body", "id": id}))
                .collect()
        };
        let picked = |results: Value, pick: &[&str]| {
            let model = json!({"features": [
                    {"id": "f:one", "ordinal": 1, "outputs": []},
                    {"id": "f:two", "ordinal": 2, "outputs": []},
                    {"id": "f:three", "ordinal": 3, "outputs": []},
                    {"id": "f:cut", "ordinal": 4, "outputs": []}],
                "feature_input_topologies": [{"id": "s", "input_of": "f:cut", "bodies": ids}],
                "feature_result_topologies": results});
            let mut ctx = Context::testing(&model);
            // Only a producer with one result body gives that body its name.
            for (step, body, name) in [
                ("f:one", "one", "Body 1"),
                ("f:two", "two", "Body 2"),
                ("f:three", "three", "Body 3"),
            ] {
                let sole = model["feature_result_topologies"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|row| {
                        row["output_of"] == step
                            && row["members"] == json!([{"kind": "body", "id": body}])
                    });
                if sole {
                    ctx.generated_bodies
                        .push(((step.into(), body.into()), name.into()));
                }
            }
            let selection = json!({"kind": "historical",
                "value": {"state": "s", "bodies": pick, "native": "n"}});
            input_state_body(&json!({"id": "f:cut", "ordinal": 4}), &selection, &ctx)
                .map(|names| names.into_iter().map(|(_, name)| name).collect::<Vec<_>>())
        };
        let result = |by: &str, bodies: &[&str]| json!({"id": format!("r:{by}"), "output_of": by, "members": members(bodies)});
        let apart = json!([
            result("f:one", &["one"]),
            result("f:two", &["two"]),
            result("f:three", &["three"])
        ]);
        assert_eq!(picked(apart.clone(), &["two"]).unwrap(), ["Body 2"]);
        assert_eq!(
            picked(apart, &["three", "one"]).unwrap(),
            ["Body 3", "Body 1"]
        );
        // One step that made two bodies does not say which of them is which.
        let pair = json!([
            result("f:one", &["one", "two"]),
            result("f:three", &["three"])
        ]);
        assert!(picked(pair, &["two"])
            .unwrap_err()
            .contains("several bodies"));
    }

    #[test]
    fn a_piece_of_a_split_is_picked_by_the_name_the_split_gave_it() {
        let model = json!({"features": [{"id": "f:split", "ordinal": 1, "outputs": []},
                {"id": "f:cut", "ordinal": 2, "outputs": []}],
            "feature_input_topologies": [
                {"id": "s", "input_of": "f:cut", "bodies": ["left", "right"]}]});
        let mut ctx = Context::testing(&model);
        for (local, name) in [("left", "Body 1"), ("right", "Body 1 (split)")] {
            ctx.generated_bodies
                .push((("f:split".into(), local.into()), name.into()));
        }
        let selection = json!({"kind": "historical",
            "value": {"state": "s", "bodies": ["right"], "native": "n"}});
        let source = json!({"id": "f:cut", "ordinal": 2});
        let names = input_state_body(&source, &selection, &ctx).unwrap();
        assert_eq!(names, vec![(None, "Body 1 (split)".to_owned())]);
    }

    #[test]
    fn a_several_body_state_resolves_a_body_by_its_history_slot() {
        let feature = |id: &str, ordinal: u64, out: &str, affected: &str| json!({"id": id, "ordinal": ordinal, "outputs": [out], "source_properties": {"affected_bodies": affected}});
        let state = json!({"id": "s", "input_of": "f:move",
            "bodies": ["s:1", "s:2"], "faces": [], "edges": [], "vertices": [], "edge_geometry": []});
        let model = json!({"features": [
            feature("f:a", 2, "a", "2"), feature("f:b", 1, "b", "1"),
            json!({"id": "f:move", "ordinal": 3, "outputs": ["a"], "source_properties": {"affected_bodies": "2"}})],
            "feature_input_topologies": [state]});
        let mut ctx = Context::testing(&model);
        ctx.named_bodies
            .extend([("a".into(), "Body A".into()), ("b".into(), "Body B".into())]);
        let pick = |slot: &str| {
            json!({"kind": "historical",
            "value": {"state": "s", "bodies": [slot], "native": "n"}})
        };
        let source = json!({"id": "f:move", "ordinal": 3});
        let got = input_state_body(&source, &pick("s:2"), &ctx).unwrap();
        assert_eq!(got, vec![(Some("a".to_owned()), "Body A".to_owned())]);
        let got = input_state_body(&source, &pick("s:1"), &ctx).unwrap();
        assert_eq!(got[0].1, "Body B");
        // A slot no earlier feature affected alone stays refused.
        let mut other = ctx.named_bodies.clone();
        other.push(("c".into(), "Body C".into()));
        ctx.named_bodies = other;
        assert!(input_state_body(&source, &pick("s:3"), &ctx).is_err());
        assert!(input_state_body(&source, &pick("s:1"), &ctx).is_ok());
    }

    #[test]
    fn a_single_historical_input_accepts_aliases_of_one_imported_body() {
        let model = json!({"feature_input_topologies": [{
            "id": "input", "input_of": "move", "bodies": ["input-body"]
        }]});
        let mut ctx = Context::testing(&model);
        // A captured base import names its final output and its historical topology
        // with the same SolidCraft body name, as import_history_body does.
        ctx.named_bodies.extend([
            ("final-body".into(), "Imported body".into()),
            ("captured-body".into(), "Imported body".into()),
        ]);
        let source = json!({"id": "move"});
        let selection = json!({"kind": "historical", "value": {
            "state": "input", "bodies": ["input-body"], "native": "retained"
        }});
        assert_eq!(
            body_names(&source, &selection, &ctx).unwrap(),
            ["Imported body"]
        );
        ctx.named_bodies
            .push(("other-body".into(), "Other body".into()));
        assert!(body_names(&source, &selection, &ctx)
            .unwrap_err()
            .contains("one body an earlier feature named"));
    }

    #[test]
    fn a_single_historical_input_is_not_the_named_body_beside_an_unnamed_one() {
        let model = json!({"feature_input_topologies": [{
            "id": "input", "input_of": "mirror", "bodies": ["input-body"]
        }]});
        let mut ctx = Context::testing(&model);
        ctx.named_bodies
            .push(("imported".into(), "Imported body".into()));
        let source = json!({"id": "mirror"});
        let selection = json!({"kind": "historical", "value": {
            "state": "input", "bodies": ["input-body"], "native": "seed"
        }});
        assert!(body_names(&source, &selection, &ctx).is_ok());
        // An earlier new body the history could not name may be the one the state holds.
        ctx.unnamed_bodies = true;
        assert!(body_names(&source, &selection, &ctx)
            .unwrap_err()
            .contains("could not name"));
        // A new body with no outputs and no stated result is such a body.
        let mut ctx = Context::testing(&model);
        let unnamed = json!({"id": "extrude", "outputs": []});
        assert!(super::super::extrude::body_names(&unnamed, &mut ctx, "new_body").is_none());
        assert!(ctx.unnamed_bodies);
        let mut ctx = Context::testing(&model);
        assert!(super::super::extrude::body_names(&unnamed, &mut ctx, "join").is_none());
        assert!(!ctx.unnamed_bodies);
    }

    #[test]
    fn removal_resolves_generated_bodies_from_both_identity_sources() {
        let model = json!({
            "features": [{"id": "producer", "outputs": ["body"]}],
            "feature_result_topologies": [{"id": "result", "output_of": "producer",
                "members": [{"kind": "body", "id": "local"}]}]
        });
        let mut ctx = Context::testing(&model);
        ctx.feature_names
            .insert("producer".into(), "Extrude".into());
        ctx.named_bodies.push(("body".into(), "Kept".into()));
        ctx.generated_bodies
            .push((("omitted".into(), "local".into()), "Omitted".into()));
        let selected = json!({"kind": "generated", "value": {"bodies": [
            {"feature": "producer", "local_id": "local"},
            {"feature": "omitted", "local_id": "local"}
        ]}});
        let removed = remove(
            &json!({"id": "remove"}),
            &json!({"mode": "delete_selected", "bodies": selected}),
            &mut ctx,
        )
        .unwrap();
        assert_eq!(removed["bodies"], json!(["Kept", "Omitted"]));
        assert!(ctx.named_bodies.is_empty());
        assert!(ctx.generated_bodies.is_empty());
    }

    #[test]
    fn selecting_a_mirrored_copy_names_the_release_below_0_69() {
        let model = json!({
            "feature_result_topologies": [{"id": "result", "output_of": "mirror",
                "members": [{"kind": "body", "id": "copy"}]}]
        });
        let definition = json!({
            "seeds": [{"kind": "bodies", "value": {"kind": "bodies", "value": ["seed"]}}],
            "pattern": {"plane_origin": {"x": 0.0, "y": 0.0, "z": 0.0},
                "plane_normal": {"x": 1.0, "y": 0.0, "z": 0.0}}
        });
        let selected = json!({"kind": "generated", "value": {"bodies": [
            {"feature": "mirror", "local_id": "copy"}]}});
        for (target, named) in [("0.68.0", false), ("0.69.0", true)] {
            let mut ctx = Context::testing(&model);
            ctx.target_version = target.parse().unwrap();
            ctx.named_bodies.push(("seed".into(), "Block".into()));
            mirror(
                &json!({"id": "mirror", "name": "Mirror"}),
                &definition,
                &mut ctx,
            )
            .unwrap();
            ctx.feature_names.insert("mirror".into(), "Mirror".into());
            let found = body_names(&json!({"id": "use"}), &selected, &ctx);
            if named {
                assert_eq!(found.unwrap(), ["Body 1"]);
            } else {
                assert!(found
                    .unwrap_err()
                    .contains("needs SolidCraft 0.69 or newer"));
            }
        }
    }
}

#[cfg(test)]
mod kept_split_tests {
    use super::*;

    fn run(ctx: &mut Context, targets: Value, kept: Value) -> Result<Value, String> {
        ctx.planes.insert(
            "datum".into(),
            super::super::datum::Frame {
                origin: [0.0; 3],
                normal: [0.0, 0.0, 1.0],
                x: [1.0, 0.0, 0.0],
            },
        );
        split(
            &json!({"id":"split","outputs":[]}),
            &json!({"targets":targets,"tool":{"kind":"plane","value":{"plane":"datum"}},"kept":kept}),
            ctx,
        )
    }

    #[test]
    fn the_kept_piece_stays_named_without_outputs() {
        for (flag, name) in [(false, "Block"), (true, "Block (split)")] {
            let model = json!({});
            let mut ctx = Context::testing(&model);
            ctx.named_bodies.push(("input".into(), "Block".into()));
            run(
                &mut ctx,
                json!({"kind":"bodies","value":["input"]}),
                json!({"kind":"side","value":{"side":{"kind":"literal","value":flag}}}),
            )
            .unwrap();
            assert_eq!(
                ctx.named_bodies,
                vec![("input".to_owned(), name.to_owned())]
            );
        }
    }

    #[test]
    fn the_only_body_must_be_the_one_named_body() {
        let only = json!({"kind":"only_body"});
        let all = json!({"kind":"all","value":{}});
        let model = json!({});
        let mut ctx = Context::testing(&model);
        ctx.named_bodies.push(("input".into(), "Block".into()));
        let out = run(&mut ctx, only.clone(), all.clone()).unwrap();
        assert_eq!(out["body"], "Block");
        for unnamed in [false, true] {
            let mut ctx = Context::testing(&model);
            ctx.named_bodies.push(("input".into(), "Block".into()));
            ctx.unnamed_bodies = unnamed;
            if !unnamed {
                ctx.named_bodies.push(("other".into(), "Plate".into()));
            }
            let why = run(&mut ctx, only.clone(), all.clone()).unwrap_err();
            assert!(why.contains("only earlier named body"), "{why}");
        }
    }

    #[test]
    fn kept_sides_follow_cadir_orientation_and_all_keeps_both() {
        for flag in [None, Some(false), Some(true)] {
            let model = json!({});
            let mut ctx = Context::testing(&model);
            ctx.named_bodies.push(("input".into(), "Block".into()));
            ctx.planes.insert(
                "datum".into(),
                super::super::datum::Frame {
                    origin: [0.0; 3],
                    normal: [0.0, 0.0, 1.0],
                    x: [1.0, 0.0, 0.0],
                },
            );
            let kept = flag.map_or_else(
                || json!({"kind":"all","value":{}}),
                |flag| json!({"kind":"side","value":{"side":{"kind":"literal","value":flag}}}),
            );
            let out = split(&json!({"id":"split","outputs":["result"]}), &json!({"targets":{"kind":"bodies","value":["input"]},"tool":{"kind":"plane","value":{"plane":"datum"}},"kept":kept}), &mut ctx).unwrap();
            match flag {
                None => {
                    assert_eq!(out["type"], "split");
                    assert!(ctx.extra.is_empty());
                }
                Some(flag) => {
                    assert_eq!(ctx.extra.last().unwrap()["type"], "split");
                    assert_eq!(out["type"], "remove");
                    assert_eq!(
                        out["bodies"],
                        if flag {
                            json!(["Block"])
                        } else {
                            json!(["Block (split)"])
                        }
                    );
                    assert_eq!(
                        ctx.named_bodies.last().unwrap().1,
                        if flag { "Block (split)" } else { "Block" }
                    );
                }
            }
        }
    }

    #[test]
    fn keeping_one_split_side_needs_069() {
        let model = json!({});
        let mut ctx = Context::testing(&model);
        ctx.target_version = "0.68.0".parse().unwrap();
        ctx.named_bodies.push(("input".into(), "Block".into()));
        ctx.planes.insert(
            "datum".into(),
            super::super::datum::Frame {
                origin: [0.0; 3],
                normal: [0.0, 0.0, 1.0],
                x: [1.0, 0.0, 0.0],
            },
        );
        let why = split(
            &json!({"id":"split","outputs":["result"]}),
            &json!({"targets":{"kind":"bodies","value":["input"]},
                "tool":{"kind":"plane","value":{"plane":"datum"}},
                "kept":{"kind":"side","value":{"side":{"kind":"literal","value":true}}}}),
            &mut ctx,
        )
        .unwrap_err();
        assert!(why.contains("needs SolidCraft 0.69 or newer"), "{why}");
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod captured_tests {
    use serde_json::json;

    use super::super::Context;
    use super::{body_by_id, captured_names, held_bodies_by_id};

    #[test]
    fn a_captured_result_that_can_mean_either_of_two_bodies_picks_neither() {
        let cube = crate::testing::cube();
        let body = cube.ir.geometry.bodies[0].id.to_string();
        let bindings = json!([{"id": body, "name": "Block"}]).to_string();
        let rows = json!({"features": [{"id": "f3d:model:feature#3", "ordinal": 3,
            "source_properties": {"historical_bodies": bindings}}],
            "feature_result_topologies": [{
                "id": "synthetic:history-result:state#0", "output_of": "f3d:model:feature#3",
                "members": [{"kind": "body", "id": body}]}]});
        let mut ctx = Context::testing(&rows);
        ctx.source = Some(&cube);
        ctx.feature_names
            .insert("f3d:model:feature#3".to_owned(), "Edit".to_owned());
        ctx.named_bodies.push((body.clone(), "Block".to_owned()));
        let selection = json!({"kind": "generated", "value": {"bodies": [
            {"feature": "f3d:model:feature#3", "local_id": body}]}});
        assert!(captured_names(&selection, &ctx).is_ok());
        ctx.shared_ids.push((body.clone(), 2));
        assert!(captured_names(&selection, &ctx).is_err());
    }

    #[test]
    fn a_state_pick_by_a_generated_name_asks_about_the_first_body() {
        let rows = json!({"features": [], "feature_input_topologies": [
            {"id": "state", "input_of": "step", "bodies": ["x", "y"]}]});
        let mut ctx = Context::testing(&rows);
        ctx.named_bodies.push(("y".to_owned(), "Other".to_owned()));
        ctx.generated_bodies
            .push((("b".to_owned(), "x".to_owned()), "Main (2)".to_owned()));
        let step = json!({"id": "step", "ordinal": 4});
        let pick = json!({"kind": "historical", "value": {"state": "state", "bodies": ["x"]}});
        let held = [json!("x")];
        assert!(held_bodies_by_id(&step, &held, &ctx).is_some());
        assert_eq!(body_by_id(&step, &pick, &ctx), Some("Main (2)".to_owned()));
        // The first of the two bodies with this identity has no name of its own.
        ctx.shared_ids.push(("x".to_owned(), 2));
        assert_eq!(held_bodies_by_id(&step, &held, &ctx), None);
        assert_eq!(body_by_id(&step, &pick, &ctx), None);
    }
}
